# Integration fixture for an elevated, disposable Windows machine.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Installer,
    [Parameter(Mandatory)][string]$Binary,
    [Parameter(Mandatory)][string]$SettingsBinary,
    [switch]$StartupDisabled
)
. (Join-Path $PSScriptRoot 'install-common.ps1')
if (!(Test-MoonAdministrator)) { throw 'The migration fixture requires an elevated disposable Windows machine.' }
$installer = (Get-Item -LiteralPath $Installer).FullName
$install = Get-MoonInstallDirectory
$daemon = Join-Path $install 'moon.exe'
$owner = [Security.Principal.WindowsIdentity]::GetCurrent().User.Value
$taskName = 'moon-' + $owner
$task = Get-ScheduledTask -TaskPath '\' -TaskName $taskName -ErrorAction SilentlyContinue
$preferences = 'HKCU:\Software\MoonWM\Preferences'
$userShortcut = Join-Path ([Environment]::GetFolderPath('Programs')) 'Moon.lnk'
$sharedShortcut = Join-Path ([Environment]::GetFolderPath('CommonPrograms')) 'Moon.lnk'
$machineRegistration = 'HKLM:\SOFTWARE\MoonWM\MachineInstall'
$environment = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey('Environment')
$before = Read-MoonPathValue $environment
$pathChange = Get-MoonPathAddition $before $install $null
if ($task -or !$pathChange.changed -or (Get-Process -Name moon,moon-settings -ErrorAction SilentlyContinue)) {
    throw 'The migration fixture requires a clean Windows account and machine.'
}
foreach ($path in $install,$preferences,$userShortcut,$sharedShortcut,$machineRegistration,'HKCU:\Software\MoonWM\UserInstall','HKLM:\SOFTWARE\MoonWM\LocalSigning') {
    if (Test-Path -LiteralPath $path) { throw "The migration fixture would conflict with $path." }
}
$id = [guid]::NewGuid().ToString('N')
$work = [IO.Directory]::CreateDirectory((Join-Path ([IO.Path]::GetTempPath()) ('Moon migration ' + $id)))
$config = Join-Path $work.FullName 'custom config.toml'
$configText = "config-version = 1`r`n"
[IO.File]::WriteAllText($config,$configText)
$files = @('moon.exe','moon-settings.exe','uninstall.ps1','setup.ps1','install-common.ps1')
$state = [pscustomobject]@{
    version=1; install_id=$id; owner_sid=$owner; task_name=$taskName
    handover_id=[guid]::NewGuid().ToString('N'); files=$files; shell=$null; user_path=$pathChange.ownership
    config_path=$config; installed_at=[DateTime]::UtcNow.ToString('o'); active_certificate=''; certificate_thumbprints=@()
}
$oldUninstall = Join-Path 'HKCU:\' (Get-MoonShellPaths $state).registry

function Invoke-FixtureSetup([string]$Exe,[string]$Log,[switch]$Reject) {
    $logPath = Join-Path $work.FullName ($Log + '.log')
    $flags = '/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /SP- ' + (ConvertTo-MoonArgument ("/LOG=$logPath"))
    $p = Start-Process -FilePath $Exe -ArgumentList $flags -WindowStyle Hidden -Wait -PassThru
    try {
        if (($p.ExitCode -ne 0) -ne [bool]$Reject) {
            throw "Unexpected exit code $($p.ExitCode) from $Log. $([IO.File]::ReadAllText($logPath))"
        }
    } finally { $p.Dispose() }
}

function Assert-LegacyIntact {
    if ((Get-FileHash $daemon).Hash -ne $oldHash -or
        (Get-MoonTaskEnabled $state $daemon) -ne (!$StartupDisabled) -or
        !(Test-Path $oldUninstall) -or
        [IO.File]::ReadAllText($config) -cne $configText -or
        (Read-MoonPathValue $environment).value -cne $pathChange.after.value) {
        throw 'Failed migration changed the original installation.'
    }
}

$finished = $false
try {
    [void][IO.Directory]::CreateDirectory($install)
    Protect-MoonDirectory $install
    $keyName = 'Moon-Migration-QA-' + $id
    $cert = New-SelfSignedCertificate -Subject "CN=moon code signing $id" -Container $keyName -Type CodeSigningCert -CertStoreLocation Cert:\LocalMachine\My `
        -Provider 'Microsoft Software Key Storage Provider' -KeyAlgorithm RSA -KeyLength 3072 -HashAlgorithm SHA256 -KeyExportPolicy NonExportable -KeyUsage DigitalSignature
    $state.active_certificate = $cert.Thumbprint
    $state.certificate_thumbprints = @($cert.Thumbprint)
    if (![Security.Cryptography.CngKey]::Exists($keyName,[Security.Cryptography.CngProvider]::MicrosoftSoftwareKeyStorageProvider,[Security.Cryptography.CngKeyOpenOptions]::MachineKey)) {
        throw 'The legacy fixture did not create the machine-local signing key.'
    }
    $public = Join-Path $work.FullName 'old.cer'
    Export-Certificate -Cert $cert -FilePath $public | Out-Null
    foreach ($store in 'Root','TrustedPublisher') {
        Import-Certificate -FilePath $public -CertStoreLocation "Cert:\LocalMachine\$store" | Out-Null
    }
    foreach ($file in $files) {
        $source = switch ($file) {
            'moon.exe' { $Binary }
            'moon-settings.exe' { $SettingsBinary }
            default { Join-Path $PSScriptRoot $file }
        }
        $path = Join-Path $install $file
        Copy-Item -LiteralPath $source -Destination $path
        $acl = Get-Acl -LiteralPath $path
        $acl.SetOwner([Security.Principal.SecurityIdentifier]::new('S-1-5-32-544'))
        Set-Acl -LiteralPath $path -AclObject $acl
        if ((Set-AuthenticodeSignature -FilePath $path -Certificate $cert -HashAlgorithm SHA256).Status -ne 'Valid') {
            throw "Could not sign the v1 fixture $file."
        }
    }
    $cert.Dispose()
    $oldHash = (Get-FileHash $daemon).Hash
    $action = New-MoonTaskAction $daemon (Get-MoonLaunchArguments $state)
    $trigger = New-ScheduledTaskTrigger -AtLogOn -User $owner
    $principal = New-ScheduledTaskPrincipal -UserId $owner -LogonType Interactive -RunLevel Limited
    $options = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -ExecutionTimeLimit ([TimeSpan]::Zero) -MultipleInstances IgnoreNew -Disable:$StartupDisabled
    Register-ScheduledTask -TaskName $taskName -Description "moon installation $id; owner $owner" -Action $action -Trigger $trigger -Principal $principal -Settings $options | Out-Null
    $security = Get-MoonTaskSecurity $state $daemon
    Set-MoonTaskSecurity $state $daemon (Get-MoonStartupTaskSecurity $security $owner)
    $legacyShell = Join-Path $env:SystemRoot 'System32\WindowsPowerShell\v1.0\powershell.exe'
    $remove = (@($legacyShell,'-NoProfile','-ExecutionPolicy','Bypass','-WindowStyle','Hidden','-File',(Join-Path $install 'uninstall.ps1'),'-Interactive') | ForEach-Object { ConvertTo-MoonArgument $_ }) -join ' '
    $shellPlan = New-MoonShellPlan $install $state (Get-Item $daemon).VersionInfo.ProductVersion (Get-MoonLaunchArguments $state -Settings) $remove
    $state.shell = $shellPlan.ownership
    Write-MoonInstallState $install $state
    Publish-MoonShellPlan $shellPlan $state
    Set-MoonPathChange $environment $pathChange

    $legacyLock = Enter-MoonInstallLock
    try {
        Invoke-FixtureSetup $installer 'reject-active-v1-installer' -Reject
        Assert-LegacyIntact
    } finally { Exit-MoonInstallLock $legacyLock }

    # A changed personal shortcut must survive a rejected upgrade.
    $linkBytes = [IO.File]::ReadAllBytes($userShortcut)
    [IO.File]::WriteAllBytes($userShortcut,($linkBytes + [byte]1))
    Invoke-FixtureSetup $installer 'reject-changed-shortcut' -Reject
    Assert-LegacyIntact
    if ((Get-Item $userShortcut).Length -ne $linkBytes.Length + 1) { throw 'Setup replaced the edited shortcut.' }
    [IO.File]::WriteAllBytes($userShortcut,$linkBytes)

    # Block creation of an Inno destination after the ownership preflight. The
    # aborted copy must restore both signed v1 executables and its task state.
    $obstruction = Join-Path $install 'licenses'
    [IO.File]::WriteAllText($obstruction,'fixture')
    Set-Acl -LiteralPath $obstruction -AclObject (Get-Acl -LiteralPath $daemon)
    Invoke-FixtureSetup $installer 'rollback' -Reject
    if ([IO.File]::ReadAllText((Join-Path $work.FullName 'rollback.log')) -notlike '*Moon setup helper: legacy-prepare*') {
        throw 'The rollback fixture did not reach migration preparation.'
    }
    Assert-LegacyIntact
    [IO.File]::Delete($obstruction)
    # Explorer or another reader can keep a shortcut open across the copy.
    # Checksums remain readable, but retiring this file must wait for a retry.
    $reader = [IO.File]::Open($userShortcut,[IO.FileMode]::Open,[IO.FileAccess]::Read,[IO.FileShare]::Read)
    try {
        Invoke-FixtureSetup $installer 'deferred-cleanup' -Reject
        if (!(Test-Path $machineRegistration) -or !(Test-Path (Join-Path $install 'unins000.exe')) -or
            (Get-FileHash $daemon).Hash -eq $oldHash -or
            (Get-ScheduledTask -TaskPath '\' -TaskName $taskName -ErrorAction SilentlyContinue) -or
            !(Test-Path 'HKLM:\Software\MoonWM\LegacyMigration') -or !(Test-Path $userShortcut)) {
            throw 'A post-commit cleanup failure did not retain the native install and its migration checkpoint.'
        }
    } finally { $reader.Dispose() }
    $settingsPath = Join-Path $install 'moon-settings.exe'
    $committedDaemon = (Get-FileHash -LiteralPath $daemon).Hash
    $committedSettings = (Get-FileHash -LiteralPath $settingsPath).Hash
    $committedSigner = (Get-AuthenticodeSignature -LiteralPath $daemon).SignerCertificate.Thumbprint
    # This file is processed after the daemon. Force a replacement and hold it
    # open so the repair fails after installing a newly signed candidate.
    $license = Join-Path $install 'licenses\LICENSE'
    $licenseBytes = [IO.File]::ReadAllBytes($license)
    [IO.File]::WriteAllText($license,'migration fixture holds this file')
    $reader = [IO.File]::Open($license,[IO.FileMode]::Open,[IO.FileAccess]::Read,[IO.FileShare]::Read)
    try { Invoke-FixtureSetup $installer 'failed-native-repair' -Reject }
    finally {
        $reader.Dispose()
        [IO.File]::WriteAllBytes($license,$licenseBytes)
    }
    $repairLog = [IO.File]::ReadAllText((Join-Path $work.FullName 'failed-native-repair.log'))
    # Inno 7.1.1 logs completion for each destination before the next file.
    if ($repairLog -notmatch '(?is)Dest filename: [^\r\n]*\\moon\.exe\s*\r?\n(?:(?!Dest filename:).)*Successfully installed the file\.' -or
        $repairLog -notlike '*Moon setup helper: legacy-rollback*') {
        throw 'The failure did not exercise replacement of the previously committed daemon and rollback.'
    }
    $restoredSigner = Get-AuthenticodeSignature -LiteralPath $daemon
    if ((Get-FileHash -LiteralPath $daemon).Hash -ne $committedDaemon -or
        (Get-FileHash -LiteralPath $settingsPath).Hash -ne $committedSettings -or
        $restoredSigner.Status -ne 'Valid' -or $restoredSigner.SignerCertificate.Thumbprint -ne $committedSigner -or
        !(Test-Path "Cert:\LocalMachine\Root\$committedSigner") -or !(Test-Path $machineRegistration) -or
        !(Test-Path 'HKLM:\Software\MoonWM\LegacyMigration')) {
        throw 'A failed native repair did not restore the committed binaries, trust and pending migration.'
    }
    Invoke-FixtureSetup $installer 'resume-cleanup'
    if (!(Test-Path $machineRegistration) -or !(Test-Path $sharedShortcut) -or (Test-Path 'HKLM:\Software\MoonWM\LegacyMigration') -or
        (Test-Path $userShortcut) -or (Test-Path $oldUninstall) -or
        (Get-ScheduledTask -TaskPath '\' -TaskName $taskName -ErrorAction SilentlyContinue) -or
        (Get-AuthenticodeSignature $daemon).Status -ne 'Valid') {
        throw 'Migration did not complete native registration or retire the v1 desktop integration.'
    }
    foreach ($name in 'installation.json','.migration-v1','setup.ps1','uninstall.ps1','install-common.ps1') {
        if (Test-Path (Join-Path $install $name)) { throw "Migration retained v1 file $name." }
    }
    foreach ($store in 'Root','TrustedPublisher','My') {
        if (Test-Path "Cert:\LocalMachine\$store\$($state.active_certificate)") { throw "Migration retained the v1 certificate in $store." }
    }
    if ([Security.Cryptography.CngKey]::Exists($keyName,[Security.Cryptography.CngProvider]::MicrosoftSoftwareKeyStorageProvider,[Security.Cryptography.CngKeyOpenOptions]::MachineKey)) {
        throw 'The v1 signing key survived migration.'
    }
    if ((Get-ItemPropertyValue $preferences -Name LaunchConfig) -cne $config -or
        (Get-ItemPropertyValue $preferences -Name LaunchOnStartup) -ne [int](!$StartupDisabled) -or
        [IO.File]::ReadAllText($config) -cne $configText -or
        (Read-MoonPathValue $environment | ConvertTo-Json -Compress) -cne ($before | ConvertTo-Json -Compress)) {
        throw 'Migration did not preserve the legacy configuration, startup preference or user PATH.'
    }
    Invoke-FixtureSetup (Join-Path $install 'unins000.exe') 'uninstall'
    if ((Test-Path $machineRegistration) -or (Test-Path $sharedShortcut) -or [IO.File]::ReadAllText($config) -cne $configText) {
        throw 'Native removal did not preserve the migrated personal configuration.'
    }
    $finished = $true
    "Verified native migration, rollback and removal with legacy sign-in enabled=$(!$StartupDisabled)."
} finally {
    $environment.Dispose()
    if ($finished) {
        # This test runs in a clean account and owns only these two preferences.
        Remove-ItemProperty -LiteralPath $preferences -Name LaunchConfig,LaunchOnStartup
        $work.Delete($true)
    } else { Write-Warning "Retained the disposable migration fixture and setup logs in $($work.FullName)." }
}
