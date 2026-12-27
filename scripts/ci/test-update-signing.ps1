#Requires -Version 7.5
# validate-update-feed.ps1 supplies its throwaway key and cleans up the isolated directory.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Directory,
    [Parameter(Mandatory)][string]$Compiler,
    [Parameter(Mandatory)]$Fixture
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$mock = Join-Path $Directory 'gh.exe'
& $Compiler /nologo /warnaserror+ /optimize+ /platform:anycpu /target:exe "/out:$mock" (Join-Path $PSScriptRoot 'ProvisioningFixture.cs')
if ($LASTEXITCODE) { throw "Mock GitHub client compilation failed ($LASTEXITCODE)." }

$key = [Convert]::FromBase64String($Fixture.privateKey.Replace('-----BEGIN PRIVATE KEY-----','').Replace('-----END PRIVATE KEY-----',''))
$sealed = [Security.Cryptography.ProtectedData]::Protect($key, $null, 'CurrentUser')
$store = [IO.Directory]::CreateDirectory((Join-Path $Directory 'MoonRelease'))
[IO.File]::WriteAllBytes((Join-Path $store.FullName 'update-v1.pkcs8.dpapi'), $sealed)
[IO.File]::WriteAllText((Join-Path $Directory 'digest'), [Convert]::ToBase64String([Security.Cryptography.SHA256]::HashData($key)))

$setup = Join-Path $Directory 'provision-update-signing.ps1'
$pin = Join-Path $Directory 'update-public.pem'
Copy-Item -LiteralPath (Join-Path $PSScriptRoot '..\provision-update-signing.ps1') -Destination $setup
Copy-Item -LiteralPath (Join-Path $PSScriptRoot '..\update-public.pem') -Destination $pin

function Invoke-Fixture([string]$Mode, [string]$ExpectedFailure = '') {
    [IO.File]::WriteAllText((Join-Path $Directory 'mode'), $Mode)
    $message = ''
    $output = @()
    try {
        $output = & $setup *>&1
    } catch { $message = $_.Exception.Message }
    if ("$output $message" -match 'PRIVATE KEY') { throw 'The fixture signing key was exposed.' }
    if ($ExpectedFailure -and $message.Contains($ExpectedFailure)) { return }
    if ($ExpectedFailure -or $message) { throw "Unexpected result for $Mode. $message" }
}

$oldPath, $oldLocal = $env:PATH, $env:LOCALAPPDATA
try {
    $env:LOCALAPPDATA = $Directory
    $env:PATH = $Directory
    if ((Get-Command gh.exe -CommandType Application).Path -cne $mock) { throw 'The mock client was not selected.' }

    Invoke-Fixture wrongKey 'does not match'
    if (Test-Path -LiteralPath (Join-Path $Directory 'calls')) { throw 'The API was called before validating the public key.' }
    [IO.File]::WriteAllText($pin, $Fixture.publicKey)
    Invoke-Fixture unrestricted 'custom branch restriction'
    Invoke-Fixture tag 'Only the main branch'
    Invoke-Fixture denied 'GitHub API request failed'
    $writes = Join-Path $Directory 'writes'
    if (Test-Path -LiteralPath $writes) { throw 'A secret write was attempted before verifying deployment rules and secret names.' }
    Invoke-Fixture rejected 'GitHub rejected the update secret'
    Invoke-Fixture provision
    Invoke-Fixture repeat
    if ([IO.File]::ReadAllText($writes) -ne '..') { throw 'Unexpected attempt to overwrite the signing secret.' }
    Write-Output 'Signing key provisioning checks passed using the local GitHub fixture.'
} finally {
    $env:PATH, $env:LOCALAPPDATA = $oldPath, $oldLocal
}
