# Build-host only. Pin the exact unsigned daemon this copy of the helper can sign.
[CmdletBinding()]
param([Parameter(Mandatory)][string]$Output, [Parameter(Mandatory)][string]$Binary)
$ErrorActionPreference = 'Stop'
$compiler = Join-Path ([Environment]::GetFolderPath('Windows')) 'Microsoft.NET\Framework64\v4.0.30319\csc.exe'
$digest = (Get-FileHash -LiteralPath $Binary -Algorithm SHA256).Hash
$source = Join-Path $PSScriptRoot 'native-signing\MoonTrust.cs'
$security = Join-Path $PSScriptRoot 'native-signing\InstallationSecurity.cs'
$migration = Join-Path $PSScriptRoot 'native-signing\LegacyMigration.cs'
$pin = Join-Path ([IO.Path]::GetTempPath()) ('moon-pin-' + [guid]::NewGuid().ToString('N') + '.cs')
try {
    [IO.File]::WriteAllText($pin, 'internal static class Payload { internal const string Sha256 = "' + $digest + '"; }')
    & $compiler /nologo /warnaserror+ /optimize+ /platform:anycpu /target:exe /reference:Microsoft.CSharp.dll /reference:System.Runtime.Serialization.dll "/out:$Output" $source $security $migration $pin
    if ($LASTEXITCODE) { throw "MoonTrust compilation failed ($LASTEXITCODE)." }
} finally {
    [IO.File]::Delete($pin)
}
