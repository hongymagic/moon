# Exercise the shipping installer on a clean Windows account. Silent setup skips
# launching the window manager. An existing Moon installation is never replaced.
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
$installer = (Get-Item -LiteralPath $Installer).FullName
$version = (Get-Item -LiteralPath $Binary).VersionInfo.ProductVersion
$manifest = [xml][MoonInstallNative]::Manifest($installer)
$level = $manifest.SelectSingleNode("//*[local-name()='requestedExecutionLevel']")
if (!$level -or $level.level -ne 'asInvoker' -or $level.GetAttribute('uiAccess') -eq 'true' -or
    [Diagnostics.FileVersionInfo]::GetVersionInfo($installer).ProductVersion.TrimEnd() -cne $version) {
    throw 'Unexpected per-user installer permissions or release version.'
}
$sum = (Get-FileHash -LiteralPath $installer -Algorithm SHA256).Hash.ToLowerInvariant()
if ([IO.File]::ReadAllText($installer + '.sha256').TrimEnd() -cne ($sum + '  ' + [IO.Path]::GetFileName($installer))) { throw 'Incorrect setup checksum.' }
$appKey = 'HKCU:\Software\MoonWM\UserInstall'
$uninstallKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\MoonWM.User_is1'
$runKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
$runName = 'Moon Window Manager'
$shortcut = Join-Path ([Environment]::GetFolderPath('Programs')) 'Moon.lnk'
function Get-SignInCommand {
    $key = Get-Item -LiteralPath $runKey -ErrorAction SilentlyContinue
    if ($key) { try { $key.GetValue($runName) } finally { $key.Dispose() } }
}
if ((Test-Path -LiteralPath $appKey) -or (Test-Path -LiteralPath $uninstallKey) -or (Test-Path -LiteralPath $shortcut) -or
    $null -ne (Get-SignInCommand) -or
    (Test-Path -LiteralPath (Join-Path (Get-MoonInstallDirectory) 'installation.json'))) { throw 'Installer smoke tests require a clean Windows account.' }
$work = [IO.Directory]::CreateDirectory((Join-Path ([IO.Path]::GetTempPath()) ('Moon Setup QA ' + [guid]::NewGuid().ToString('N'))))
$install = Join-Path $work.FullName ('Moon ' + [char]0x03A9)
$uninstaller = Join-Path $install 'unins000.exe'
function Read-UserPath {
    $environment = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment')
    if ($environment) {
        try { $environment.GetValue('Path',$null,[Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames) }
        finally { $environment.Dispose() }
    }
}
$originalPath = Read-UserPath
$arguments = @('/VERYSILENT','/SUPPRESSMSGBOXES','/NORESTART','/SP-')
function Invoke-Setup([string]$Exe,[string[]]$Extra,[switch]$MustReject) {
    $line = (@($arguments + $Extra) | ForEach-Object { ConvertTo-MoonArgument $_ }) -join ' '
    $process = Start-Process -FilePath $Exe -ArgumentList $line -WindowStyle Hidden -Wait -PassThru
    try { if (($process.ExitCode -ne 0) -ne [bool]$MustReject) { throw "$Exe exited with $($process.ExitCode)." } } finally { $process.Dispose() }
}
try {
    Assert-MoonSetupUpdates $install $appKey $version -Absent
    Invoke-Setup $installer @("/DIR=$install",'/MOONUPDATE',"/LOG=$($work.FullName)\reject-new.log") -MustReject
    if (Test-Path -LiteralPath $appKey) { throw 'Automatic update created a new installation.' }
    Invoke-Setup $installer @("/DIR=$install", "/LOG=$($work.FullName)\install.log")
    Assert-MoonSetupUpdates $install $appKey $version
    Invoke-Setup $installer @('/MOONUPDATE',"/LOG=$($work.FullName)\reject-replay.log") -MustReject
    if ((Get-ItemPropertyValue -LiteralPath $appKey -Name Directory) -ne $install -or
        !(Test-Path -LiteralPath $uninstallKey) -or !(Test-Path -LiteralPath $shortcut) -or
        (Get-SignInCommand) -cne ('"' + $install + '\moon-settings.exe" --start-moon')) {
        throw 'Setup did not register Moon in the current account.'
    }
    $unexpected = @(Get-ChildItem -LiteralPath $install -File -Recurse | Where-Object Extension -in '.ps1','.cmd','.bat')
    if ($unexpected.Count -ne 0) { throw 'The per-user installer shipped shell scripts.' }
    foreach ($notice in 'rust-licenses.md','rust-copyrights.md','webview2-notices.md','third-party-notices.md','JetBrainsMono-OFL.txt','Symbols-LICENSE.txt','Symbols-NOTICES.txt') {
        if (!(Test-Path -LiteralPath (Join-Path $install "licenses/$notice") -PathType Leaf)) {
            throw "Missing installed dependency notice: $notice"
        }
    }
    foreach ($inputPath in @($Binary,$SettingsBinary)) {
        $path = Join-Path $install ([IO.Path]::GetFileName($inputPath))
        if (!$Signed -and (Get-FileHash -LiteralPath $path).Hash -cne (Get-FileHash -LiteralPath $inputPath).Hash) { throw "Wrong installed executable: $path" }
        $manifest = [xml][MoonInstallNative]::Manifest($path)
        $level = $manifest.SelectSingleNode("//*[local-name()='requestedExecutionLevel']")
        if ($level.level -ne 'asInvoker' -or $level.uiAccess -ne 'false') { throw "Wrong installed permissions: $path" }
    }
    if ($Signed) {
        foreach ($path in @($installer,$uninstaller,(Join-Path $install 'MoonUpdate.exe'),(Join-Path $install 'moon.exe'),(Join-Path $install 'moon-settings.exe'))) {
            $signature = Get-AuthenticodeSignature -LiteralPath $path
            if ($signature.Status -ne 'Valid' -or !$signature.TimeStamperCertificate) { throw "Missing valid publisher signature or timestamp: $path" }
        }
    }
    if ((& (Join-Path $install 'moon.exe') --version) -cne "moon $version" -or $LASTEXITCODE) { throw 'The installed CLI did not report the release version.' }
    $other = Join-Path $install 'user-note.txt'
    [IO.File]::WriteAllText($other,'retain')
    Remove-ItemProperty -LiteralPath $runKey -Name $runName
    if ([int]$env:MOON_UPDATE_SEQUENCE -gt 1) {
        # Model the previous release in this disposable account. The test uses
        # Windows' own versioned binaries only as files. Neither is launched.
        $fixture = Join-Path ([Environment]::SystemDirectory) 'where.exe'
        $previous = (Get-Item -LiteralPath $fixture).VersionInfo.ProductVersion
        $oldSequence = ([int]$env:MOON_UPDATE_SEQUENCE - 1).ToString()
        $hashes = @{}
        foreach ($name in 'moon.exe','moon-settings.exe') {
            $file = Join-Path $install $name
            $hashes[$name] = (Get-FileHash -LiteralPath $file).Hash
            [IO.File]::Copy($fixture,$file,$true)
        }
        Set-ItemProperty -LiteralPath $appKey -Name UpdateVersion -Value $previous
        Set-ItemProperty -LiteralPath $appKey -Name UpdateSequence -Value $oldSequence
        Set-ItemProperty -LiteralPath $appKey -Name UpdateFloor -Value $oldSequence
        Set-ItemProperty -LiteralPath $appKey -Name UpdateCommit -Value ('0' * 40)
        Invoke-Setup $installer @('/MOONUPDATE',"/LOG=$($work.FullName)\live.log")
        if ((Get-ItemPropertyValue -LiteralPath $appKey -Name PendingUpdate) -cne $version) {
            throw 'Automatic upgrade did not publish the trial release.'
        }
        foreach ($name in $hashes.Keys) {
            if ((Get-FileHash -LiteralPath (Join-Path $install $name)).Hash -cne $hashes[$name] -or
                (Get-FileHash -LiteralPath (Join-Path $install ".moon-previous\$name")).Hash -cne (Get-FileHash -LiteralPath $fixture).Hash) {
                throw "Wrong live or fallback image for $name."
            }
        }
        Invoke-Setup $installer @('/MOONUPDATE',"/LOG=$($work.FullName)\reject-pending.log") -MustReject
    }
    Invoke-Setup $installer @("/DIR=$install", "/LOG=$($work.FullName)\upgrade.log")
    Assert-MoonSetupUpdates $install $appKey $version
    if ($null -ne (Get-SignInCommand) -or
        @((Read-UserPath) -split ';' | Where-Object {$_ -eq $install}).Count -ne 1) { throw 'Upgrade reset sign-in or duplicated the user PATH entry.' }
    Invoke-Setup $uninstaller @("/LOG=$($work.FullName)\uninstall.log")
    Assert-MoonSetupUpdates $install $appKey $version -Absent
    if ((Test-Path -LiteralPath $appKey) -or (Test-Path -LiteralPath $uninstallKey) -or (Test-Path -LiteralPath $shortcut) -or
        (Test-Path -LiteralPath (Join-Path $install 'moon.exe')) -or (Test-Path -LiteralPath (Join-Path $install 'moon-settings.exe')) -or
        [string](Read-UserPath) -cne [string]$originalPath -or [IO.File]::ReadAllText($other) -cne 'retain') { throw 'Uninstall did not preserve the user files and PATH or remove the owned installation.' }
    Write-Output "Verified per-user install, upgrade, uninstall and CLI for Moon $version."
} finally {
    if (Test-Path -LiteralPath $uninstaller) { Invoke-Setup $uninstaller @() }
    $work.Delete($true)
}
