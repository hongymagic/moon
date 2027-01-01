# Two real packages, a throwaway signing key and an offline GitHub release.
# Only the hosted desktop may install packages or touch the registered task.
[CmdletBinding(DefaultParameterSetName='Desktop')]
param(
    [Parameter(Mandatory,ParameterSetName='Desktop')][string]$Binary,
    [Parameter(Mandatory,ParameterSetName='Desktop')][string]$SettingsBinary,
    [Parameter(Mandatory,ParameterSetName='Desktop')][string]$TestWindow,
    [Parameter(Mandatory,ParameterSetName='Offline')][string]$FixtureBuildRoot,
    [Parameter(Mandatory,ParameterSetName='Offline')][switch]$PackageOnly,
    [switch]$Protected,
    [Parameter(Mandatory)][string]$Compiler,
    [Parameter(Mandatory)][string]$RustLibraryNotices,
    [Parameter(Mandatory)][string]$Target
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'install-common.ps1')
. (Join-Path $PSScriptRoot 'package-target.ps1')
. (Join-Path $PSScriptRoot 'validate-setup-updates.ps1')
$root = Split-Path -Parent $PSScriptRoot
$arch = (Get-MoonPackageTarget $Target).arch
$scope = if ($Protected) { 'Machine' } else { 'User' }
$editionName = if ($Protected) { 'uiaccess' } else { 'user-setup' }
$registration = if ($Protected) { 'HKLM:\Software\MoonWM\MachineInstall' } else { 'HKCU:\Software\MoonWM\UserInstall' }
$task = if ($Protected) { 'MoonWM.Update.Machine' } else { 'MoonWM.Update.' + [Security.Principal.WindowsIdentity]::GetCurrent().User.Value }
$demand = 'MoonWM.UpdateNow.Machine'
$programFiles = Join-Path ([Environment]::GetFolderPath('ProgramFiles')) 'Moon'
if (!$PackageOnly) {
    . (Join-Path $PSScriptRoot 'ci/require-hosted-desktop.ps1')
    if ((Test-Path -LiteralPath 'HKCU:\Software\MoonWM\UserInstall') -or (Test-Path -LiteralPath 'HKLM:\Software\MoonWM\MachineInstall') -or
        ($Protected -and (!(Test-MoonAdministrator) -or (Test-Path -LiteralPath $programFiles))) -or
        (Get-ScheduledTask -TaskName $task,$demand -ErrorAction SilentlyContinue)) {
        throw 'Live update checks require an unoccupied disposable desktop.'
    }
}
if ($env:MOON_UPDATE_SIGNING_KEY) { throw 'Run offline fixtures without production signing credentials.' }

function Invoke-FixtureSetup([string]$File, [string[]]$Extra) {
    $options = @('/VERYSILENT','/SUPPRESSMSGBOXES','/NORESTART','/SP-') + $Extra
    $line = ($options | ForEach-Object { ConvertTo-MoonArgument $_ }) -join ' '
    $process = Start-Process -FilePath $File -ArgumentList $line -WindowStyle Hidden -Wait -PassThru
    try { if ($process.ExitCode) { throw "Setup failed ($($process.ExitCode))." } }
    finally { $process.Dispose() }
}

function New-Fixture([string]$Version, [string]$Sequence, [string]$Commit, [string]$Destination) {
    $env:MOON_UPDATE_SEQUENCE = $Sequence
    $env:MOON_UPDATE_COMMIT = $Commit
    $env:MOON_RELEASE_VERSION = $Version
    if ($PackageOnly) {
        $Binary = Join-Path $FixtureBuildRoot "$Version\moon.exe"
        $SettingsBinary = Join-Path $FixtureBuildRoot "$Version\moon-settings.exe"
    } else {
        $features = @()
        if ($Protected) { $features = @('--features','moon/uiaccess') }
        cargo build --locked --release --target $Target -p moon -p moon-settings @features
        if ($LASTEXITCODE) { throw "Fixture build failed ($LASTEXITCODE)." }
    }
    $package = & (Join-Path $source 'scripts\build-user-setup.ps1') -Compiler $Compiler -Target $Target -Binary $Binary -SettingsBinary $SettingsBinary -RustLibraryNotices $RustLibraryNotices -OutputDirectory $Destination -Version $Version -Protected:$Protected
    if ((Get-Item -LiteralPath $package.installer).VersionInfo.ProductVersion.TrimEnd() -cne $Version) {
        throw 'Unexpected setup version.'
    }
    return $package.installer
}

function Test-UpdateRoute([bool]$FromSettings) {
    Invoke-FixtureSetup $initial @("/DIR=$install")
    $definition = Get-ScheduledTask -TaskName $task
    $runLevel = if ($Protected) { 'Highest' } else { 'Limited' }
    if ($definition.Actions.Execute -ine (Join-Path $install 'MoonUpdate.exe') -or $definition.Actions.Arguments -cne 'check' -or
        $definition.Principal.RunLevel -ne $runLevel -or $definition.Triggers.Repetition.Interval -ne 'PT15M') {
        throw 'Incorrect update task.'
    }
    $offline = [IO.Directory]::CreateDirectory((Join-Path $install '.feed'))
    Copy-Item -LiteralPath $next,$metadata -Destination $offline.FullName
    $daemon = Join-Path $install 'moon.exe'
    $parameters = @{ MoonPath=$daemon; ReportPath=(Join-Path $root 'target\live-update-results.json') }
    if ($Protected) {
        $parameters = @{ MoonPath=$client; ProtectedCompanion=$daemon; ReportPath=(Join-Path $root 'target\live-update-machine-results.json') }
        $firstSigner = (Get-AuthenticodeSignature -LiteralPath $daemon).SignerCertificate.Thumbprint
        Assert-MoonInstallTask $install
        if (!$FromSettings) {
            # Model an older install with only its original automatic task.
            Unregister-ScheduledTask -TaskName $demand -Confirm:$false
        }
    }
    if ($FromSettings) {
        $parameters.ReportPath = Join-Path $root "target\integration-logs\settings-update-$scope.json"
        Set-ItemProperty -LiteralPath $registration -Name UpdateNext -Value ([DateTime]::UtcNow.AddMinutes(30).Ticks.ToString())
        Set-ItemProperty -LiteralPath $registration -Name UpdateStatus -Value 'current'
    }
    & (Join-Path $PSScriptRoot 'integration.ps1') @parameters -TestwinPath $TestWindow -LiveUpdateVersion $targetVersion -UpdateFromSettings:$FromSettings

    $health = Get-ItemPropertyValue -LiteralPath 'HKCU:\Software\MoonWM\UpdateHealth' -Name $scope
    if ($health -cne ($targetVersion + ':confirmed')) { throw 'The replacement daemon did not report a healthy startup.' }
    Assert-MoonInstallTask $install -Absent:(!$Protected)
    Start-ScheduledTask -TaskName $task
    $deadline = [DateTime]::UtcNow.AddSeconds(30)
    do {
        Start-Sleep -Milliseconds 250
        if ([DateTime]::UtcNow -gt $deadline) { throw 'The updater did not finalize its trial.' }
    } while ((Test-Path -LiteralPath "$registration\LiveUpgrade") -or (Test-Path -LiteralPath "$install\.moon-previous") -or
             (Test-Path -Path "$install\.moon-update-*") -or (Get-ScheduledTask -TaskName $task).State -eq 'Running')
    foreach ($name in 'moon.exe','moon-settings.exe') {
        if ((Get-Item -LiteralPath (Join-Path $install $name)).VersionInfo.ProductVersion -cne $targetVersion) {
            throw "Incorrect version after updating $name."
        }
    }
    if ($Protected) {
        $signature = Get-AuthenticodeSignature -LiteralPath $daemon
        if ($signature.Status -ne 'Valid' -or (Test-Path -LiteralPath "Cert:\LocalMachine\Root\$firstSigner")) {
            throw 'The previous signer was retained or the replacement UIAccess signature is invalid.'
        }
    }
    $offline.Delete($true)
    Invoke-FixtureSetup $uninstaller @()
    if ((Test-Path -LiteralPath $registration) -or (Test-Path -LiteralPath $install) -or
        (Get-ScheduledTask -TaskName $task,$demand -ErrorAction SilentlyContinue)) {
        throw 'The updated uninstall left a task, registration or files behind.'
    }
}

$original = @($env:MOON_RELEASE_VERSION,$env:MOON_UPDATE_SEQUENCE,$env:MOON_UPDATE_COMMIT)
$work = [IO.Directory]::CreateDirectory((Join-Path ([IO.Path]::GetTempPath()) ('Moon update QA ' + [guid]::NewGuid().ToString('N'))))
$source = Join-Path $work.FullName 'source'
$feed = Join-Path $work.FullName 'feed'
$install = if ($Protected) { $programFiles } else { Join-Path $work.FullName 'Moon' }
$uninstaller = Join-Path $install 'unins000.exe'
$targetVersion = '2026.01.02-0'
$key = [Security.Cryptography.RSA]::Create(3072)
try {
    foreach ($relative in 'scripts','crates\moon-win\assets','docs') {
        $destination = Join-Path $source $relative
        [void][IO.Directory]::CreateDirectory($destination)
        if ($relative -eq 'docs') {
            Copy-Item -Path (Join-Path $root 'docs\*.md') -Destination $destination
        } else {
            Copy-Item -Path (Join-Path $root "$relative\*") -Destination $destination -Recurse -Force
        }
    }
    Copy-Item -LiteralPath (Join-Path $root 'LICENSE') -Destination $source
    Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'ci\FixtureTransport.cs') -Destination (Join-Path $source 'scripts\update\Transport.cs') -Force
    $publicKey = Join-Path $source 'scripts\update-public.pem'
    [IO.File]::WriteAllText($publicKey, $key.ExportSubjectPublicKeyInfoPem())
    if (!$PackageOnly -and $Protected) {
        $client = Join-Path $work.FullName 'moon.exe'
        Copy-Item -LiteralPath $Binary -Destination $client
    }
    $initial = New-Fixture '2026.01.01-0' '1' ('a'*40) $work.FullName
    $next = New-Fixture $targetVersion '2' ('b'*40) $feed
    # The publisher requires the complete release matrix. Only the native user
    # installer may be selected. Selecting a sentinel can never pass verification.
    foreach ($cpu in 'x64','arm64') {
        foreach ($edition in 'user-setup','uiaccess') {
            if ($cpu -eq $arch -and $edition -eq $editionName) { continue }
            [IO.File]::WriteAllText((Join-Path $feed "moon-$targetVersion-windows-$cpu-$edition.exe"), 'unavailable')
        }
    }
    try {
        $env:MOON_UPDATE_SIGNING_KEY = $key.ExportPkcs8PrivateKeyPem()
        & bun (Join-Path $PSScriptRoot 'update-feed.ts') --dir $feed --version $targetVersion --sequence 2 --commit ('b'*40) --public-key $publicKey
        if ($LASTEXITCODE) { throw "Fixture feed signing failed ($LASTEXITCODE)." }
    } finally { $env:MOON_UPDATE_SIGNING_KEY = $null }
    $metadata = Join-Path $feed 'moon-update-v1.json'
    Write-Host "Built and signed two-version $arch $scope update fixture."
    if ($PackageOnly) { return }

    Test-UpdateRoute -FromSettings $false
    Test-UpdateRoute -FromSettings $true
} finally {
    $key.Dispose()
    $env:MOON_RELEASE_VERSION,$env:MOON_UPDATE_SEQUENCE,$env:MOON_UPDATE_COMMIT = $original
    if ($PSCmdlet.ParameterSetName -eq 'Desktop' -and (Test-Path -LiteralPath $uninstaller)) { Invoke-FixtureSetup $uninstaller @() }
    $work.Delete($true)
}
