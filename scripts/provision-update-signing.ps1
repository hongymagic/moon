#Requires -Version 7.5
# Run on the signing workstation as the Windows user who sealed the PKCS#8 key.
# GitHub has no create-only secret API. Keep this the sole writer during setup.
using namespace System.Security.Cryptography

[CmdletBinding()]
param()

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
if (-not $IsWindows) { throw 'Update signing provisioning requires Windows DPAPI.' }

$repo = 'hongymagic/moon'
$environmentName = 'moon-updates'
$secretName = 'MOON_UPDATE_SIGNING_KEY'
$environments = "/repos/$repo/environments"
$environment = "$environments/$environmentName"
$policies = "$environment/deployment-branch-policies"
$gh = (Get-Command gh.exe -CommandType Application | Select-Object -First 1).Path

function Invoke-ReleaseApi {
    $json = & $gh api --hostname github.com -H 'X-GitHub-Api-Version: 2026-03-10' @args
    if ($LASTEXITCODE) { throw "GitHub API request failed ($LASTEXITCODE)." }
    $json | ConvertFrom-Json -NoEnumerate
}

function Get-ReleaseItems([string]$Endpoint, [string]$Field) {
    $pages = Invoke-ReleaseApi $Endpoint --paginate --slurp
    if ($pages.Count -eq 0) { throw "Missing GitHub response for $Endpoint." }
    $items = @($pages | ForEach-Object { $_.$Field })
    if ($items.Count -ne $pages[0].total_count) { throw "Incomplete GitHub response for $Endpoint." }
    $items
}

function Confirm-ReleasePolicy {
    $config = Invoke-ReleaseApi $environment
    if ($config.name -cne $environmentName -or
        $null -eq $config.deployment_branch_policy -or
        $config.deployment_branch_policy.custom_branch_policies -isnot [bool] -or
        -not $config.deployment_branch_policy.custom_branch_policies -or
        $config.deployment_branch_policy.protected_branches -ne $false -or
        @($config.protection_rules | Where-Object type -ne 'branch_policy').Count) {
        throw 'Expected a custom branch restriction with no manual deployment gates in moon-updates.'
    }
    $rules = @(Get-ReleaseItems $policies branch_policies)
    if ($rules.Count -eq 0) {
        # Also recover a run interrupted between creating the environment and adding its rule.
        $null = Invoke-ReleaseApi $policies -X POST -f name=main -f type=branch
        $rules = @(Get-ReleaseItems $policies branch_policies)
    }
    if ($rules.Count -ne 1 -or $rules[0].type -cne 'branch' -or $rules[0].name -cne 'main') {
        throw 'Only the main branch may deploy to moon-updates.'
    }
}

function Test-ReleaseSecret {
    $names = @(Get-ReleaseItems "$environment/secrets" secrets | ForEach-Object name)
    $names -contains $secretName
}

function Set-ReleaseSecret([byte[]]$KeyBytes) {
    # Feed gh through an anonymous pipe. Keep the key out of argv, the
    # environment, temporary files and logs, including native error streams.
    $start = [Diagnostics.ProcessStartInfo]::new($gh)
    $start.UseShellExecute = $false
    $start.CreateNoWindow = $true
    $start.RedirectStandardInput = $true
    $start.StandardInputEncoding = [Text.UTF8Encoding]::new($false)
    $start.RedirectStandardOutput = $true
    $start.RedirectStandardError = $true
    $start.Environment['GH_PROMPT_DISABLED'] = '1'
    foreach ($arg in 'secret','set',$secretName,'--repo',"github.com/$repo",'--env',$environmentName) {
        $start.ArgumentList.Add($arg)
    }
    $child = [Diagnostics.Process]::Start($start)
    try {
        $stdout = $child.StandardOutput.BaseStream.CopyToAsync([IO.Stream]::Null)
        $stderr = $child.StandardError.BaseStream.CopyToAsync([IO.Stream]::Null)
        $pem = [PemEncoding]::Write('PRIVATE KEY', $KeyBytes)
        try {
            $child.StandardInput.Write($pem)
            $child.StandardInput.Close()
        } finally { [Array]::Clear($pem) }
        if (-not $child.WaitForExit(60000)) { throw 'Timed out provisioning the update secret.' }
        [Threading.Tasks.Task]::WaitAll($stdout, $stderr)
        if ($child.ExitCode) { throw "GitHub rejected the update secret ($($child.ExitCode))." }
    } finally {
        if (-not $child.HasExited) { $child.Kill($true) }
        $child.Dispose()
    }
}

$path = Join-Path $env:LOCALAPPDATA 'MoonRelease\update-v1.pkcs8.dpapi'
# Holding an exclusive read handle also prevents conflicting local provisioning runs.
$file = [IO.File]::Open($path, 'Open', 'Read', 'None')
try {
    $sealed = [byte[]]::new($file.Length)
    $file.ReadExactly($sealed, 0, $sealed.Length)
    $der = [ProtectedData]::Unprotect($sealed, $null, [DataProtectionScope]::CurrentUser)
    try {
        $key = [RSA]::Create()
        try {
            $read = 0
            $key.ImportPkcs8PrivateKey($der, [ref]$read)
            $pin = [IO.File]::ReadAllText((Join-Path $PSScriptRoot 'update-public.pem')).Trim().ReplaceLineEndings()
            if ($read -ne $der.Length -or $key.KeySize -ne 3072 -or
                $key.ExportSubjectPublicKeyInfoPem().ReplaceLineEndings() -cne $pin) {
                throw 'The local signing key does not match the Moon update public key.'
            }
        } finally { $key.Dispose() }

        $existing = @(Get-ReleaseItems $environments environments | Where-Object name -eq $environmentName)
        if (-not $existing.Count) {
            $null = Invoke-ReleaseApi $environment -X PUT -F 'deployment_branch_policy[protected_branches]=false' -F 'deployment_branch_policy[custom_branch_policies]=true'
        }
        Confirm-ReleasePolicy
        if (Test-ReleaseSecret) {
            Write-Output 'The moon-updates signing secret already exists. It was left unchanged.'
            return
        }
        Set-ReleaseSecret $der
        if (-not (Test-ReleaseSecret)) { throw 'GitHub did not confirm the update secret.' }
        Write-Output 'Provisioned the moon-updates signing secret for main.'
    } finally { [Array]::Clear($der) }
} finally { $file.Dispose() }
