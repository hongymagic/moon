# Do not let a background-only run count as keyboard or pointer evidence.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Directory,
    [Parameter(Mandatory)][ValidateSet('x64','arm64')][string]$Architecture,
    [Parameter(Mandatory)][string]$Revision
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
function Read-Report([string]$Name) {
    Get-Content -LiteralPath (Join-Path $Directory "$Name-results.json") -Raw -Encoding utf8 | ConvertFrom-Json
}
function Assert-Check([string]$Name,[string]$Check) {
    $rows = @(Read-Report $Name)
    if (@($rows | Where-Object name -eq $Check).Count -ne 1 -or
        @($rows | Where-Object { $_.passed -ne $true }).Count) {
        throw "Missing, failed or skipped foreground check in $Name. Expected $Check."
    }
}
$game = Read-Report 'game-mode'
$windows = @($game.foreground_round_trip)
if ($game.architecture -ne $Architecture -or $game.revision -ne $Revision -or
    $game.skipped -or $game.error -or $windows.Count -ne 3 -or
    !$windows[0] -or !$windows[1] -or $windows[0] -eq $windows[1] -or $windows[0] -ne $windows[2] -or
    $game.passed -notcontains 'Two separate native Alt+Tab presses take focus from game to desktop and back' -or
    $game.passed -notcontains 'The first desktop binding works after the native switch') {
    throw "Missing native $Architecture Alt+Tab round trip for $Revision."
}
if ($game.passed -notcontains 'Alt+Shift+/ opens the guide and a centered flash that clears without taking focus' -or
    $game.passed -notcontains 'Shortcut guide hides in the game and returns on the desktop') {
    throw "Missing foreground shortcut guide and overlay evidence on $Architecture at $Revision."
}
Assert-Check 'integration' 'native borderless fullscreen preserves manual state'
Assert-Check 'startup-assignment' 'foreground reopen selects workspace 10 and reveals both assigned tiles'
Assert-Check 'workspace-tools' 'desktop title-bar drag, native outline, center swap and Undo'
Assert-Check 'binding-effects' 'binding-effect fixture restores original frames on exit'
$prompt = Read-Report 'prompt-integration'
if (!$prompt.foreground_verified -or $prompt.error -or $prompt.cleanup_error -or
    $prompt.checks -notcontains 'bound F24 pairs passed to prompts and resumed in the browser') {
    throw "Missing $Architecture prompt focus or key-pair evidence."
}
$carousel = Read-Report 'carousel-integration'
if (!$carousel.passed -or !$carousel.foreground_checked) { throw 'No carousel foreground evidence.' }
foreach ($count in 1,8,32) {
    $test = @($carousel.handoff_samples.stalled | Where-Object incoming_windows -eq $count)
    if ($test.Count -ne 1 -or $test[0].clock -ne 'hook to dispatch' -or $test[0].samples_ms.Count -ne 20) {
        throw "Expected 20 keyboard reversals with $count incoming windows."
    }
}
Write-Host "Verified native $Architecture foreground input at $Revision."
