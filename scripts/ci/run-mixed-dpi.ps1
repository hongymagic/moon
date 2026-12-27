#requires -Version 7.4
[CmdletBinding()]
param([Parameter(Mandatory)][string]$BuildDirectory, [Parameter(Mandatory)][string]$ReportPath)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
. (Join-Path $PSScriptRoot 'require-hosted-desktop.ps1')
if ($env:GITHUB_REF -ne 'refs/heads/main' -or $env:GITHUB_EVENT_NAME -ne 'push') {
    throw 'Display provisioning is restricted to a push to main.'
}
$architecture = [Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()
$packages = @{
    X64 = @{ name='x64'; sha='9238068c6288e05445381e7bfb111d71e1a554d44f5f9293d5156d181c83c066' }
    Arm64 = @{ name='ARM64'; sha='7cab01391c58219fd37d04d01114a1f9b55241c321b3b0b074ffbaa3868c2274' }
}
if (!$packages.ContainsKey($architecture) -or $architecture -ne $env:MOON_ARCH) {
    throw "Unexpected test architecture $architecture."
}
$package = $packages[$architecture]
$release = 'https://github.com/VirtualDrivers/Virtual-Display-Driver/releases/download/26.12.3'
$publisher = '69DFD3E1CBD49F039463EDFE4C0D876C1DC7FDCD3AEF08700A41355DC6C15FDB'
$root = 'C:\VirtualDisplayDriver'
$pnp = Join-Path $env:SystemRoot 'System32\pnputil.exe'
$fixture = (Resolve-Path -LiteralPath (Join-Path $BuildDirectory 'examples\mixed_dpi.exe')).ProviderPath
if ((Test-Path -LiteralPath $root) -or
    (Test-Path 'HKLM:\SOFTWARE\MikeTheTech\VirtualDisplayDriver') -or
    (Test-Path "$env:SystemRoot\System32\DriverStore\FileRepository\mttvdd.inf_*")) {
    throw 'Expected a clean single-display runner without a virtual display driver.'
}

function Install-DisplayPackage {
    $dir = (New-Item -ItemType Directory -Path (Join-Path $env:RUNNER_TEMP "vdd-$([guid]::NewGuid())")).FullName
    $archive = Join-Path $dir 'display.zip'
    Invoke-WebRequest "$release/VirtualDisplayDriver-$($package.name).Driver.Only.zip" -OutFile $archive -TimeoutSec 60
    if ((Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash -ne $package.sha) {
        throw 'Virtual display archive digest mismatch.'
    }
    Expand-Archive -LiteralPath $archive -DestinationPath $dir
    foreach ($file in 'MttVDD.dll','MttVDD.cat') {
        $signature = Get-AuthenticodeSignature -LiteralPath (Join-Path $dir $file)
        if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.GetCertHashString('SHA256') -ne $publisher) {
            throw "Unexpected $file signature ($($signature.Status))."
        }
    }
    # Windows needs publisher consent for unattended staging. Limit it to
    # the verified leaf and to the duration of this one PnPUtil invocation.
    $certificate = $signature.SignerCertificate
    $store = [Security.Cryptography.X509Certificates.X509Store]::new('TrustedPublisher','LocalMachine')
    $added = $false
    try {
        $store.Open('ReadWrite')
        if (!$store.Certificates.Contains($certificate)) {
            $store.Add($certificate)
            $added = $true
        }
        $output = & $pnp /add-driver (Join-Path $dir 'MttVDD.inf')
        $code = $LASTEXITCODE
        $output | Write-Host
        if ($code -ne 0 -or ($output -join "`n") -notmatch '\b(oem[0-9]+\.inf)\b') {
            throw "Could not stage the signed test display driver ($code)."
        }
        return $Matches[1]
    } finally {
        try { if ($added) { $store.Remove($certificate) } }
        finally { $store.Dispose() }
    }
}

function Write-DisplaySettings {
    # One EDID 1.4 monitor, 310 x 174 mm at 1920 x 1080, 60 Hz. Windows
    # selects its scale from the physical dimensions and preferred mode.
    $hex = @(
        '00ffffffffffff00 35ee0100 01000000 0124 0104'
        'a5 1f11 78 06 ee91a3544c99260f5054 000000'
        '01010101010101010101010101010101'
        '023a801871382d40582c450036ae1000001e'
        '000000fc00 4d6f6f6e20446973706c61790a'
        '000000fd00 324b1e5311010a202020202020'
        '000000100000000000000000000000000000'
        '00 00'
    ) -join ''
    $edid = [Convert]::FromHexString($hex.Replace(' ',''))
    if ($edid.Length -ne 128) { throw 'Invalid display descriptor.' }
    $edid[127] = (-($edid | Measure-Object -Sum).Sum) -band 255
    [IO.File]::WriteAllBytes("$root\user_edid.bin", $edid)
    [IO.File]::WriteAllText("$root\vdd_settings.xml", @'
<vdd_settings>
  <monitors><count>1</count></monitors>
  <gpu><friendlyname>default</friendlyname></gpu>
  <CustomEdid>true</CustomEdid>
  <resolutions><resolution>
    <width>1920</width><height>1080</height><refresh_rate>60</refresh_rate>
  </resolution></resolutions>
</vdd_settings>
'@)
}

$inf = $null
$null = New-Item -ItemType Directory -Path $root
try {
    Write-DisplaySettings
    $inf = Install-DisplayPackage
    $start = [Diagnostics.ProcessStartInfo]::new($fixture)
    $start.UseShellExecute = $false
    $start.RedirectStandardInput = $true
    $start.RedirectStandardOutput = $true
    $display = [Diagnostics.Process]::Start($start)
    try {
        $ready = $display.StandardOutput.ReadLineAsync()
        if (!$ready.Wait(75000) -or $ready.Result -ne 'ready' -or $display.HasExited) {
            & $pnp /enum-devices /class Display /drivers
            throw 'The temporary display did not become ready.'
        }
        # Display arrival can move a first-sign-in window back over the fixture.
        if ($architecture -eq 'Arm64') { & (Join-Path $PSScriptRoot 'prepare-arm-desktop.ps1') }
        & (Join-Path $PSScriptRoot '..\integration.ps1') -BuildDirectory $BuildDirectory -MixedDpiOnly -ReportPath $ReportPath
    } finally {
        try {
            $display.StandardInput.Close()
            if (!$display.WaitForExit(20000)) {
                $display.Kill()
                $display.WaitForExit()
                throw 'Timed out removing the temporary display.'
            }
            if ($display.ExitCode -ne 0) { throw "Display helper failed ($($display.ExitCode))." }
        } finally { $display.Dispose() }
    }
} catch {
    Write-Host "Mixed-DPI failure: $($_.Exception.Message)"
    if (!(Test-Path -LiteralPath $ReportPath)) {
        ConvertTo-Json -AsArray -InputObject @{
            name='display setup'; passed=$false; error=$_.Exception.Message
            revision=$env:GITHUB_SHA; architecture=$architecture
        } | Set-Content -LiteralPath $ReportPath
    }
    throw
} finally {
    try {
        if ($inf) {
            # A disconnected software device can retain a driver association.
            # Uninstall only the package staged on this clean VM, without force.
            & $pnp /delete-driver $inf /uninstall
            if ($LASTEXITCODE -ne 0) { throw "Failed to remove temporary display package $inf." }
        }
    } finally {
        foreach ($file in 'vdd_settings.xml','user_edid.bin') {
            $path = Join-Path $root $file
            if (Test-Path -LiteralPath $path) { Remove-Item -LiteralPath $path }
        }
        [IO.Directory]::Delete($root, $false)
    }
}
Write-Host 'Restored the original single-display topology and removed the driver package.'
