# Compile release identity and the public verification key into the noninteractive task.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Output,
    [Parameter(Mandatory)][ValidateSet('x64','arm64')][string]$Architecture,
    [Parameter(Mandatory)][ValidatePattern('\A[0-9]+[.][0-9]+[.][0-9]+(-[0-9]+)?\z')][string]$Version,
    [switch]$Protected
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$compiler = Join-Path ([Environment]::GetFolderPath('Windows')) 'Microsoft.NET\Framework64\v4.0.30319\csc.exe'
$sequence = $env:MOON_UPDATE_SEQUENCE
$commit = $env:MOON_UPDATE_COMMIT
if (!$sequence -and !$commit) { $sequence = '0'; $commit = '' }
elseif ($sequence -cnotmatch '\A[1-9][0-9]{0,9}\z' -or [long]$sequence -gt [int]::MaxValue -or
        $commit -cnotmatch '\A[0-9a-f]{40}\z' -or $Version -cnotmatch '\A[0-9]{4}\.[0-9]{2}\.[0-9]{2}-[0-9]+\z') {
    throw 'Incomplete or invalid Moon update release identity.'
}
# SubjectPublicKeyInfo for RSA-3072 with public exponent 65537. Windows PowerShell
# 5.1 lacks ImportFromPem. Require this exact DER envelope before slicing the modulus.
$pem = [IO.File]::ReadAllText((Join-Path $PSScriptRoot 'update-public.pem')).Trim()
$der = [Convert]::FromBase64String($pem.Replace('-----BEGIN PUBLIC KEY-----','').Replace('-----END PUBLIC KEY-----',''))
if ($der.Length -ne 422 -or [BitConverter]::ToString($der,0,33).Replace('-','') -cne '308201A2300D06092A864886F70D01010105000382018F003082018A0282018100' -or
    [BitConverter]::ToString($der,417,5) -cne '02-03-01-00-01' -or $der[33] -lt 128) { throw 'Expected an RSA-3072 public key.' }
$modulus = [Convert]::ToBase64String($der,33,384)
$pin = Join-Path ([IO.Path]::GetTempPath()) ('moon-update-' + [guid]::NewGuid().ToString('N') + '.cs')
try {
    [IO.File]::WriteAllText($pin, @"
internal static class UpdateBuild {
    internal static readonly string Sequence = "$sequence";
    internal static readonly string Commit = "$commit";
    internal static readonly string Architecture = "$Architecture";
    internal static readonly string Version = "$Version";
    internal static readonly bool Protected = $($Protected.IsPresent.ToString().ToLowerInvariant());
    internal const string Modulus = "$modulus";
}
"@)
    $sources = @('native-signing\InstallationSecurity.cs','native-signing\LiveUpgrade.cs',
                 'update\Feed.cs','update\MoonUpdate.cs','update\Schedule.cs','update\Transport.cs','update\TrialHealth.cs') |
        ForEach-Object { Join-Path $PSScriptRoot $_ }
    & $compiler /nologo /warnaserror+ /optimize+ /platform:anycpu /target:winexe /reference:Microsoft.CSharp.dll /reference:System.Runtime.Serialization.dll "/out:$Output" @sources $pin
    if ($LASTEXITCODE) { throw "MoonUpdate compilation failed ($LASTEXITCODE)." }
} finally { [IO.File]::Delete($pin) }
