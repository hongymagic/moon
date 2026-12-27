# Exercise the shipping machine installer on a clean, already elevated CI runner.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Installer,
    [Parameter(Mandatory)][string]$Binary,
    [Parameter(Mandatory)][string]$SettingsBinary,
    [switch]$Signed
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'install-common.ps1')
. (Join-Path $PSScriptRoot 'validate-setup-updates.ps1')
if (!(Test-MoonAdministrator)) { throw 'Run the protected installer test on an elevated, clean Windows runner.' }
$setup = (Get-Item -LiteralPath $Installer).FullName
$version = (Get-Item -LiteralPath $Binary).VersionInfo.ProductVersion
$hash = (Get-FileHash -LiteralPath $setup -Algorithm SHA256).Hash.ToLowerInvariant()
if ([IO.File]::ReadAllText($setup + '.sha256').TrimEnd() -cne ($hash + '  ' + [IO.Path]::GetFileName($setup)) -or
    [Diagnostics.FileVersionInfo]::GetVersionInfo($setup).ProductVersion.TrimEnd() -cne $version) { throw 'Incorrect installer identity or checksum.' }

$install = Join-Path ([Environment]::GetFolderPath('ProgramFiles')) 'Moon'
$daemon = Join-Path $install 'moon.exe'
$settings = Join-Path $install 'moon-settings.exe'
$uninstaller = Join-Path $install 'unins000.exe'
$shortcut = Join-Path ([Environment]::GetFolderPath('CommonPrograms')) 'Moon.lnk'
$appKey = 'HKLM:\Software\MoonWM\MachineInstall'
$trustKey = 'HKLM:\Software\MoonWM\LocalSigning'
$uninstallKey = 'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\MoonWM.Machine_is1'
$environment = 'SYSTEM\CurrentControlSet\Control\Session Manager\Environment'
function Get-SystemPath {
    $key = [Microsoft.Win32.Registry]::LocalMachine.OpenSubKey($environment)
    try { $key.GetValue('Path',$null,[Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames) }
    finally { $key.Dispose() }
}
function Get-StartupCommand {
    $key = [Microsoft.Win32.Registry]::LocalMachine.OpenSubKey('Software\Microsoft\Windows\CurrentVersion\Run')
    if ($key) { try { $key.GetValue('Moon Window Manager') } finally { $key.Dispose() } }
}
$originalPath = Get-SystemPath
foreach ($item in $install,$shortcut,$appKey,$trustKey,$uninstallKey,'HKCU:\Software\MoonWM\UserInstall') {
    if (Test-Path -LiteralPath $item) { throw "The runner already contains Moon state at $item." }
}
if ($null -ne (Get-StartupCommand)) { throw 'The runner already has a Moon sign-in command.' }
$work = [IO.Directory]::CreateDirectory((Join-Path ([IO.Path]::GetTempPath()) ('Moon machine setup ' + [guid]::NewGuid().ToString('N'))))
function Invoke-Setup([string]$Exe, [string]$Log, [string[]]$Extra = @(), [switch]$MustReject) {
    $flags = @('/VERYSILENT','/SUPPRESSMSGBOXES','/NORESTART','/SP-',"/LOG=$($work.FullName)\$Log.log") + $Extra
    $line = ($flags | ForEach-Object { ConvertTo-MoonArgument $_ }) -join ' '
    $process = Start-Process -FilePath $Exe -ArgumentList $line -WindowStyle Hidden -Wait -PassThru
    try {
        if (($process.ExitCode -ne 0) -ne [bool]$MustReject) {
            $details = [IO.File]::ReadAllText((Join-Path $work.FullName ($Log + '.log')))
            throw "Unexpected $Log result ($($process.ExitCode)). $details"
        }
    } finally { $process.Dispose() }
}
$ownedCertificates = @()
$passed = $false
$note = Join-Path $install ('test-' + [guid]::NewGuid().ToString('N') + '.txt')
try {
    Assert-MoonSetupUpdates $install $appKey $version -Protected -Absent
    Invoke-Setup $setup 'reject-new' @('/MOONUPDATE') -MustReject
    if (Test-Path -LiteralPath $appKey) { throw 'Automatic update created a machine installation.' }
    $other = Join-Path $work.FullName 'alternate'
    Invoke-Setup $setup 'reject-directory' @("/DIR=$other") -MustReject
    if (Test-Path -LiteralPath $other) { throw 'The protected installer accepted an alternate directory.' }
    # Check the ordinary fresh path, then model a loss of power between copying
    # the first file and writing the finished installation registration.
    Invoke-Setup $setup 'fresh'
    Invoke-Setup $uninstaller 'remove-fresh'
    [void][IO.Directory]::CreateDirectory($install)
    [IO.File]::WriteAllText($note, 'retain')
    Invoke-Setup $setup 'reject-unowned-directory' -MustReject
    [void](New-Item -Path $appKey -Force)
    [void](New-ItemProperty -LiteralPath $appKey -Name PreparingDirectory -Value $install -PropertyType String)
    foreach ($phase in 'install','upgrade') {
        Invoke-Setup $setup $phase
        Assert-MoonSetupUpdates $install $appKey $version -Protected
        Invoke-Setup $setup "reject-replay-$phase" @('/MOONUPDATE') -MustReject
        if ((Get-ItemPropertyValue -LiteralPath $appKey -Name Directory) -ine $install -or
            (Get-Item -LiteralPath $appKey).GetValue('PreparingDirectory') -or
            !(Test-Path -LiteralPath $shortcut) -or !(Test-Path -LiteralPath $uninstallKey) -or
            (Get-StartupCommand) -ine ('"' + $settings + '" --startup-if-enabled') -or
            @((Get-SystemPath) -split ';' | Where-Object {$_ -ieq $install}).Count -ne 1) {
            throw "Incomplete machine registration on $phase."
        }
        $scripts = @(Get-ChildItem -LiteralPath $install -File -Recurse | Where-Object Extension -in '.ps1','.cmd','.bat')
        if ($scripts.Count) { throw 'The protected installer shipped shell scripts.' }
        foreach ($file in $daemon,$settings) {
            $manifest = [xml][MoonInstallNative]::Manifest($file)
            $level = $manifest.SelectSingleNode("//*[local-name()='requestedExecutionLevel']")
            $uiAccess = if ($file -eq $daemon) { 'true' } else { 'false' }
            if (!$level -or $level.level -ne 'asInvoker' -or $level.uiAccess -ne $uiAccess -or
                [Diagnostics.FileVersionInfo]::GetVersionInfo($file).ProductVersion -cne $version) {
                throw "Wrong installed identity or permissions for $file."
            }
        }
        $signature = Get-AuthenticodeSignature -LiteralPath $daemon
        if ($signature.Status -ne 'Valid') { throw "Windows rejected the installed UIAccess signature: $($signature.StatusMessage)" }
        if ($Signed) {
            foreach ($file in $setup,$daemon,$settings,$uninstaller,(Join-Path $install 'MoonTrust.exe'),(Join-Path $install 'MoonUpdate.exe')) {
                $publisher = Get-AuthenticodeSignature -LiteralPath $file
                if ($publisher.Status -ne 'Valid' -or !$publisher.TimeStamperCertificate) { throw "Invalid publisher signature on $file." }
            }
        } else {
            $thumbprint = $signature.SignerCertificate.Thumbprint
            if (!(Test-Path -LiteralPath "Cert:\LocalMachine\Root\$thumbprint")) { throw 'Local UIAccess trust is missing.' }
            if ((Get-FileHash -LiteralPath $settings).Hash -cne (Get-FileHash -LiteralPath $SettingsBinary).Hash) { throw 'Wrong Settings executable.' }
            foreach ($previous in $ownedCertificates) {
                if ($previous -ine $thumbprint -and (Test-Path -LiteralPath "Cert:\LocalMachine\Root\$previous")) { throw 'Upgrade retained a retired signing certificate.' }
            }
            $ownedCertificates += $thumbprint
        }
    }
    $journalDir = Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'moon'
    $createdDir = ![IO.Directory]::Exists($journalDir)
    [void][IO.Directory]::CreateDirectory($journalDir)
    $journal = Join-Path $journalDir ('journal-v1-session' + [Diagnostics.Process]::GetCurrentProcess().SessionId + '.json')
    # The fixture must never overwrite a real recovery record.
    [IO.File]::Open($journal, [IO.FileMode]::CreateNew).Dispose()
    try {
        Invoke-Setup $uninstaller 'protect-recovery-record' -MustReject
        if (!(Test-Path -LiteralPath $uninstaller) -or (Get-AuthenticodeSignature -LiteralPath $daemon).Status -ne 'Valid') {
            throw 'A blocked uninstall changed the installed applications or signing trust.'
        }
    } finally {
        [IO.File]::Delete($journal)
        if ($createdDir -and ![IO.Directory]::GetFileSystemEntries($journalDir).Length) { [IO.Directory]::Delete($journalDir, $false) }
    }
    Invoke-Setup $uninstaller 'uninstall'
    Assert-MoonSetupUpdates $install $appKey $version -Protected -Absent
    foreach ($item in $shortcut,$appKey,$trustKey,$uninstallKey,$daemon,$settings,$uninstaller,(Join-Path $install 'MoonTrust.exe')) {
        if (Test-Path -LiteralPath $item) { throw "Machine uninstall left $item." }
    }
    foreach ($thumbprint in $ownedCertificates) {
        if (Test-Path -LiteralPath "Cert:\LocalMachine\Root\$thumbprint") { throw 'Removal left an installation signing certificate.' }
    }
    if ($null -ne (Get-StartupCommand) -or (Get-SystemPath) -cne $originalPath -or
        [IO.File]::ReadAllText($note) -cne 'retain') { throw 'Removal did not preserve unrelated files and PATH or clear sign-in.' }
    $passed = $true
    Write-Output "Verified protected install, upgrade, permissions, trust and uninstall for Moon $version."
} finally {
    if (Test-Path -LiteralPath $uninstaller) { Invoke-Setup $uninstaller 'cleanup' }
    if ([IO.File]::Exists($note)) { [IO.File]::Delete($note) }
    if ([IO.Directory]::Exists($install) -and ![IO.Directory]::GetFileSystemEntries($install).Length) {
        [IO.Directory]::Delete($install, $false)
    }
    if ($passed) { $work.Delete($true) } else { Write-Warning "Installer logs are in $($work.FullName)." }
}
