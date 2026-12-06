# Build the protected installer once. The ZIP distributes those exact bytes.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Binary,
    [Parameter(Mandatory)][string]$SettingsBinary,
    [Parameter(Mandatory)][string]$RustLibraryNotices,
    [Parameter(Mandatory)][string]$OutputDirectory,
    [Parameter(Mandatory)][ValidatePattern('\A(?:[0-9]+\.[0-9]+\.[0-9]+|[0-9]{4}\.[0-9]{2}\.[0-9]{2}-(?:0|[1-9][0-9]*))\z')][string]$Version,
    [Parameter(Mandatory)][string]$Target,
    [string]$Compiler,
    [switch]$Sign
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.IO.Compression,System.IO.Compression.FileSystem
. (Join-Path $PSScriptRoot 'package-target.ps1')
$platform = Get-MoonPackageTarget $Target
$name = "moon-$Version-windows-$($platform.arch)"
$exeName = "$name-uiaccess.exe"
$zipName = "$name.zip"
$manifestName = "$name.manifest.json"
$outputs = @($exeName, "$exeName.sha256", $zipName, "$zipName.sha256", $manifestName)
$destination = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutputDirectory)
[void][IO.Directory]::CreateDirectory($destination)
foreach ($file in $outputs) {
    if (Test-Path -LiteralPath (Join-Path $destination $file)) { throw "Package output already exists: $file" }
}
$work = [IO.Directory]::CreateDirectory((Join-Path $destination ('.moon-native-' + [guid]::NewGuid().ToString('N'))))
$published = [Collections.Generic.List[string]]::new()
try {
    if (!$Compiler) {
        $Compiler = & (Join-Path $PSScriptRoot 'get-inno-setup.ps1') -Directory (Join-Path $work.FullName 'compiler')
    }
    $inputs = @{
        Compiler=$Compiler; Binary=$Binary; SettingsBinary=$SettingsBinary; RustLibraryNotices=$RustLibraryNotices
        OutputDirectory=$work.FullName; Version=$Version; Target=$Target; Sign=$Sign; Protected=$true
    }
    $setup = & (Join-Path $PSScriptRoot 'build-user-setup.ps1') @inputs
    $size = (Get-Item -LiteralPath $setup.installer).Length
    $zipPath = Join-Path $work.FullName $zipName
    $zip = [IO.Compression.ZipFile]::Open($zipPath,[IO.Compression.ZipArchiveMode]::Create)
    try {
        $entry = $zip.CreateEntry($exeName,[IO.Compression.CompressionLevel]::NoCompression)
        $entry.LastWriteTime = [DateTimeOffset]::new(1980,1,1,0,0,0,[TimeSpan]::Zero)
        $stream = $entry.Open()
        try {
            $source = [IO.File]::OpenRead($setup.installer)
            try { $source.CopyTo($stream) } finally { $source.Dispose() }
        } finally { $stream.Dispose() }
    } finally { $zip.Dispose() }
    $zip = [IO.Compression.ZipFile]::OpenRead($zipPath)
    try {
        if ($zip.Entries.Count -ne 1 -or $zip.Entries[0].FullName -cne $exeName -or $zip.Entries[0].Length -ne $size) {
            throw 'The ZIP must contain exactly the native installer.'
        }
        $stream = $zip.Entries[0].Open()
        try { $hash = (Get-FileHash -InputStream $stream -Algorithm SHA256).Hash.ToLowerInvariant() } finally { $stream.Dispose() }
        if ($hash -cne $setup.sha256) { throw 'The archived installer differs from the standalone download.' }
    } finally { $zip.Dispose() }
    $zipHash = (Get-FileHash -LiteralPath $zipPath -Algorithm SHA256).Hash.ToLowerInvariant()
    $utf8 = [Text.UTF8Encoding]::new($false)
    [IO.File]::WriteAllText("$zipPath.sha256",($zipHash + '  ' + $zipName + [char]10),$utf8)
    $manifest = [ordered]@{
        schema_version=1; product='Moon'; version=$Version; target=$Target; kind='release'
        files=@([ordered]@{path=$exeName; bytes=$size; sha256=$hash})
    }
    $json = ($manifest | ConvertTo-Json -Depth 5).Replace("`r`n","`n") + "`n"
    [IO.File]::WriteAllText((Join-Path $work.FullName $manifestName),$json,$utf8)
    foreach ($file in $outputs) {
        $path = Join-Path $destination $file
        [IO.File]::Move((Join-Path $work.FullName $file),$path)
        $published.Add($path)
    }
} catch {
    foreach ($path in $published) {
        try { [IO.File]::Delete($path) } catch { Write-Warning "Could not remove incomplete output $path" }
    }
    throw
} finally { $work.Delete($true) }
[pscustomobject]@{
    version=$Version; target=$Target; installer=(Join-Path $destination $exeName); installer_sha256=$hash
    archive=(Join-Path $destination $zipName); manifest=(Join-Path $destination $manifestName); sha256=$zipHash
}
