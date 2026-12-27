# Cross-check the real Bun publisher and .NET Framework verifier without installing Moon.
[CmdletBinding()]
param()
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$work = [IO.Directory]::CreateDirectory((Join-Path ([IO.Path]::GetTempPath()) ('Moon feed ' + [guid]::NewGuid().ToString('N'))))
try {
    $compiler = Join-Path ([Environment]::GetFolderPath('Windows')) 'Microsoft.NET\Framework64\v4.0.30319\csc.exe'
    $probe = Join-Path $work.FullName 'FeedTests.exe'
    & $compiler /nologo /warnaserror+ /optimize+ /platform:anycpu /target:exe /reference:System.Runtime.Serialization.dll "/out:$probe" (Join-Path $PSScriptRoot 'update\Feed.cs') (Join-Path $PSScriptRoot 'update\Transport.cs') (Join-Path $PSScriptRoot 'update\FeedTests.cs')
    if ($LASTEXITCODE) { throw "Update verifier test compilation failed ($LASTEXITCODE)." }

    $generate = @'
const { privateKey, publicKey } = require('node:crypto').generateKeyPairSync('rsa', { modulusLength: 3072 });
console.log(JSON.stringify({
  privateKey: privateKey.export({ type: 'pkcs8', format: 'pem' }),
  publicKey: publicKey.export({ type: 'spki', format: 'pem' }),
  modulus: Buffer.from(publicKey.export({ format: 'jwk' }).n, 'base64url').toString('base64')
}));
'@
    $pair = & bun -e $generate | ConvertFrom-Json
    if ($LASTEXITCODE) { throw "Key generation failed ($LASTEXITCODE)." }
    $keyPath = Join-Path $work.FullName 'fixture.pem'
    [IO.File]::WriteAllText($keyPath, $pair.publicKey)
    $version = '2026.12.06-0'
    foreach ($arch in 'x64','arm64') {
        foreach ($edition in 'uiaccess','user-setup') {
            $name = "moon-$version-windows-$arch-$edition.exe"
            [IO.File]::WriteAllText((Join-Path $work.FullName $name), $name)
        }
    }
    $helper = Join-Path $work.FullName 'MoonUpdate.exe'
    $sources = @('update\Feed.cs','update\MoonUpdate.cs','update\TrialHealth.cs','update\Schedule.cs',
                 'native-signing\InstallationSecurity.cs','native-signing\LiveUpgrade.cs',
                 'ci\FixtureTransport.cs','ci\UpdateCheckTests.cs') | ForEach-Object { Join-Path $PSScriptRoot $_ }
    & $compiler /nologo /warnaserror+ /optimize+ /platform:anycpu /target:exe /main:UpdateCheckTests /reference:System.Runtime.Serialization.dll /reference:Microsoft.CSharp.dll "/out:$helper" @sources
    if ($LASTEXITCODE) { throw "Update controller test compilation failed ($LASTEXITCODE)." }
    $asset = Join-Path $work.FullName "moon-$version-windows-x64-user-setup.exe"
    Copy-Item -LiteralPath $helper -Destination $asset -Force
    $previous = $env:MOON_UPDATE_SIGNING_KEY
    try {
        $env:MOON_UPDATE_SIGNING_KEY = $pair.privateKey
        & bun (Join-Path $PSScriptRoot 'update-feed.ts') --dir $work.FullName --version $version --sequence 43 --commit 28b200f139a2333e3b1fac0d8733b927108cd8c2 --public-key $keyPath
        if ($LASTEXITCODE) { throw "Update feed generation failed ($LASTEXITCODE)." }
    } finally {
        $env:MOON_UPDATE_SIGNING_KEY = $previous
    }
    $feed = [IO.File]::ReadAllText((Join-Path $work.FullName 'moon-update-v1.json')) | ConvertFrom-Json
    [IO.File]::WriteAllBytes((Join-Path $work.FullName 'payload.json'), [Convert]::FromBase64String($feed.payload))
    & $probe $work.FullName $pair.modulus
    if ($LASTEXITCODE) { throw "Update verification checks failed ($LASTEXITCODE)." }
    $offline = [IO.Directory]::CreateDirectory((Join-Path $work.FullName '.feed'))
    Copy-Item -LiteralPath $asset,(Join-Path $work.FullName 'moon-update-v1.json') -Destination $offline.FullName
    & $helper $pair.modulus
    if ($LASTEXITCODE) { throw "Update controller checks failed ($LASTEXITCODE)." }
    & (Join-Path $PSScriptRoot 'ci\test-update-signing.ps1') -Directory $work.FullName -Compiler $compiler -Fixture $pair
} finally {
    $work.Delete($true)
}
