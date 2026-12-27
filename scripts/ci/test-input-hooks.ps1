# Exercise layout-sensitive chords on an otherwise unused runner. A second
# layout is needed to prove the unhooked Alt+Shift control actually switches.
[CmdletBinding()]
param([Parameter(Mandatory)][string]$BuildDirectory)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
. (Join-Path $PSScriptRoot 'require-hosted-desktop.ps1')
Add-Type -Namespace MoonCI -Name InputLayouts -MemberDefinition @'
    [DllImport("user32.dll")]
    public static extern int GetKeyboardLayoutList(int count, IntPtr layouts);
    [DllImport("user32.dll")]
    public static extern IntPtr GetKeyboardLayout(uint thread);
    [DllImport("input.dll", ExactSpelling=true, CharSet=CharSet.Unicode)]
    public static extern bool InstallLayoutOrTip(string layout,uint flags);
'@
$env:MOON_TESTWIN_PATH = (Resolve-Path -LiteralPath (Join-Path $BuildDirectory 'testwin.exe')).ProviderPath
$additional = $null
try {
    if ([MoonCI.InputLayouts]::GetKeyboardLayoutList(0,[IntPtr]::Zero) -lt 2) {
        $lang = [MoonCI.InputLayouts]::GetKeyboardLayout(0).ToInt64() -band 0xffff
        $layout = if ($lang -eq 0x809) { '0409:00000409' } else { '0809:00000809' }
        if (![MoonCI.InputLayouts]::InstallLayoutOrTip($layout,0)) { throw 'Could not enable the second keyboard layout.' }
        $additional = $layout
    }
    $cases = @(
        'hooks::tests::held_alt_shift_renewal_preserves_hkl_and_plain_trigger'
        'hooks::tests::contiguous_alt_shift_chords_preserve_hkl'
        'hooks::tests::every_default_chord_routes_exact_commands_without_native_actions'
        'hooks::tests::key_pairs_keep_their_initial_owner_through_repeats_and_renewal'
    )
    $output = cargo test --locked --target $env:WINDOWS_TARGET -p moon-win --lib -- --ignored --exact --test-threads=1 --nocapture @cases |
        Tee-Object -FilePath ./target/keyboard-hooks.log
    $output | Write-Host
    if ($LASTEXITCODE -or !($output -match '^test result: ok\. 4 passed; 0 failed;')) {
        throw 'Expected all four native keyboard hook regressions to run and pass.'
    }
} finally {
    if ($additional -and ![MoonCI.InputLayouts]::InstallLayoutOrTip($additional,1)) {
        throw 'Failed to remove the temporary runner keyboard layout.'
    }
}
