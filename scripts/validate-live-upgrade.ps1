# Use private executables and a process-local replacement for HKCU. This test
# never invokes Setup, registers a task, or launches the real window manager.
[CmdletBinding()]
param()
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$compiler = Join-Path ([Environment]::GetFolderPath('Windows')) 'Microsoft.NET\Framework64\v4.0.30319\csc.exe'
$work = [IO.Directory]::CreateDirectory((Join-Path ([IO.Path]::GetTempPath()) ('Moon live test ' + [guid]::NewGuid().ToString('N'))))
try {
    $sources = 'LiveUpgrade.cs','InstallationSecurity.cs','LiveUpgradeTests.cs' | ForEach-Object { Join-Path $PSScriptRoot "native-signing\$_" }
    $sources += Join-Path $PSScriptRoot 'update\TrialHealth.cs'
    $sources += Join-Path $PSScriptRoot 'update\Schedule.cs'
    foreach ($release in 'First','Next','Third') {
        & $compiler /nologo /warnaserror+ /platform:anycpu /target:exe /reference:Microsoft.CSharp.dll "/define:$release" "/out:$($work.FullName)\$release.exe" @sources
        if ($LASTEXITCODE) { throw "Live update fixture compilation failed ($LASTEXITCODE)." }
    }
    & (Join-Path $work.FullName 'Next.exe')
    if ($LASTEXITCODE) { throw "Live update validation failed ($LASTEXITCODE)." }
} finally {
    $work.Delete($true)
}
