# Package filenames, PE machine values and manifests for the supported Rust targets.
function Get-MoonPackageTarget([string]$Target) {
    switch -CaseSensitive ($Target) {
        'x86_64-pc-windows-msvc' {
            [pscustomobject]@{arch='x64';machine=0x8664;manifest='amd64';setupPlatform='x64';setupAssembly='Amd64';setupManifest='amd64'}
        }
        'aarch64-pc-windows-msvc' {
            # AnyCPU runs on the x64 build host and can use the native Arm64 .NET Framework.
            [pscustomobject]@{arch='arm64';machine=0xaa64;manifest='arm64';setupPlatform='anycpu';setupAssembly='MSIL';setupManifest='*'}
        }
        default { throw "Unsupported Moon package target: $Target" }
    }
}
