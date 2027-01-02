# Windows integration validation

## Workspace tools

Run the focused daemon checks on a disposable desktop with a release build.
Use an explicit report path to keep the ordinary desktop suite's evidence.

```powershell
./scripts/integration.ps1 -BuildDirectory ./target/x86_64-pc-windows-msvc/release -WorkspaceToolsOnly -ReportPath "$PWD/target/workspace-tools-results.json"
cargo test --locked -p moon-settings --bin moon-settings native::webview_test::loads_bundled_settings_and_validates_draft -- --ignored --exact
```

The daemon manages four owned test windows. The script checks cycling,
balance, report redaction, placement history, swap and split previews, stale
requests, tab selection, Undo, the width cap, pins and scratchpad visibility.
It leaves a tab parked until exit. On exit it
compares all four original frames and checks for leftover cloaks and a
recovery journal. Only the GitHub-hosted Windows jobs send pointer input for
the title-bar drag. Inspect the drag result in `workspace-tools-results.json`
separately from the [game keyboard result](gaming-mode.md#verification).

The regular integration run groups two surviving helpers before the watchdog
test. Check the original frames after the forced exit and after resuming and
exiting normally. In the game test, look for the separate grouped Alt+Tab
round trip while both windows are ordinary tiles. A skipped foreground
fixture gives no evidence for this path.

The Settings test runs the embedded frontend in a hidden WebView2 window
with a temporary profile. Local runs default to a private desktop. Both
disposable Windows runners use their existing desktop because WebView2
rejected the parent window handle on a second desktop on
[Server 2025 x64](https://github.com/hongymagic/moon/actions/runs/52037629594/job/160898689943)
and [Windows 11 Arm64](https://github.com/hongymagic/moon/actions/runs/52051930054/job/160944782699).
The test checks native file dialog options,
supplies a synthetic file selection, then validates the edited draft. It
doesn't open an interactive file picker. The scoped daemon disables app
launching, so use the private launch and reservation tests below for that
path.

### Workspace hover previews

```powershell
cargo test --locked -p moon-win --lib -- workspace_hover surfaces::workspace_preview::tests:: --test-threads=1
```

The private desktop fixture sends mouse messages to the bar and verifies
that it waits for the first Windows hover notification. It checks the gap
between buttons, popup reuse, dismissal, click handling and focus. Pixel
tests render synthetic layouts offscreen at 100%, 125%, 150%, 175% and 200%
scaling. They check theme changes, contrast, app icons, dense layouts and
label privacy. These tests do not move the pointer or capture the desktop.

### Shortcut guide and overlay

Run the private desktop and rendering checks together to exercise teardown
and reuse of Windows accessibility settings across apartments.

```powershell
cargo test --locked -p moon-win --lib -- platform::recovery_tests::workspace_tools:: surfaces::shortcuts::tests:: surfaces::tests::preferences_survive surfaces::tests::workspace_glyph_pixels --test-threads=1
```

The fixture dispatches mouse messages directly to the guide. It checks
dragging, paging, dismissal, native styles and activation, workspace changes,
blocked desktops, repeat timing and reduced motion. The pixel test renders
offscreen at 100%, 125%, 150% and 200% scaling. Neither test injects keyboard
or pointer input. On the disposable Windows runners, the [foreground
fixture](../scripts/game-mode-integration.ps1) presses **Alt + Shift + /**,
checks the centered overlay and guide separately, waits for the flash to
clear, then checks that the guide yields to the game and returns on the
desktop. For a visual check, enable the overlay, move a tiled window and try both
**Alt + L** and **Alt + →**. Verify the overlay identifies each binding,
the app keeps focus when opening the guide and the guide survives a workspace
switch. Ordinary typing should produce no overlay.

### First hosted run

At [`76c22b4`](https://github.com/hongymagic/moon/actions/runs/52037629594)
both native runners restored all four original frames, including the pinned
and stashed windows. Both verified restart, forced termination recovery and
the app-hidden and minimized siblings at shutdown. x64 recorded the desktop
drag and the two separate Alt+Tab presses. Arm64 lacked foreground activation,
so its desktop drag and keyboard checks were skipped. The private WebView2
test passed on Arm64 and failed on Server 2025 x64 as described above.

### Earlier local run

The following results cover code revision `7052ded` on the review branch.
The later integration history on this page describes other revisions.

| Check | Observed result |
|---|---|
| Portable Rust on x86-64 Linux | `just check` passed. The 230 tests included reverse launch order, failed and expired slots, duplicate selection, Undo, session changes, persistence, excluded windows, and malformed saved layouts. Dependency policy and audit passed. |
| Embedded Settings | `just settings-test` passed 102 Chromium tests. Regenerating the embedded files and configuration and protocol references left the checkout clean. The browser tests simulate the host bridge. |
| Windows x64 | Debug build and all-target Clippy passed. A selected native run passed 29 moon-win, 17 moon, 6 moon-settings and 33 moon-core tests. These overlap with portable coverage. |
| Windows Arm64 | Cross-built the debug workspace and passed all-target Clippy. No Arm64 runtime or input test ran. |

The x64 [private-desktop tests](../crates/moon-win/src/platform/recovery_tests/workspace_tools.rs)
created four ordinary windows on a disposable, non-input desktop. Three
participated in placement tests. The fourth kept its original frame. The
checks covered centering, reflow, balance, cycling, diagnostics, swap and
split outlines, Undo, hover previews, pinning, the scratchpad and launch
reservations. The launch fixture assigned synthetic process names to real
windows and submitted the deadline event directly. Windows arriving in
reverse order filled the planned rectangles. The remaining two expanded
when the missing app's slot expired.

Fixture cleanup called Moon's native restoration routine. All three managed
frames returned to their original positions and sizes. All four windows
were visible and the active window was unchanged. To repeat these tests on
Windows, run

```powershell
cargo test --locked -p moon-win --lib platform::recovery_tests::workspace_tools:: -- --test-threads=1
```

An additional local x64 check used a temporary windowless executable in a
directory with spaces. The production Explorer launch function rejected a
missing file and honored cancellation immediately before dispatch. An
allowed launch produced one child with no arguments, elevation or UIAccess.
The foreground window stayed unchanged. The helper and its temporary files
were removed after the check.

The session already had a running Moon installation. The full desktop
suite's process guard prevented running another daemon there. The private
fixture verifies restoration at teardown. Live daemon exit, restart and
watchdog recovery remain unverified on this revision, as do foreground
keyboard input, physical pointer drags, Windows Snap, cross-DPI hardware,
the WebView2 host and the native file picker. Neither architecture has
[foreground game-switching evidence](gaming-mode.md#verification) for this
revision. Use the disposable desktop suite below for those checks.

## Application dialogs

On a disposable Windows desktop, run `scripts/prompt-integration.ps1` with the release build directory and a JSON report path. The fixture opens two resizable documents from one process, then opens and dismisses fixed-size and layered dialogs. It checks native frame bounds, tiled document positions, workspace history, owner enablement and, on interactive runners, foreground focus.

Dia 1.10.0.609's visible quit confirmation used window style `0x14C80000` and extended style `0x00000108`. It was a fixed, topmost WinUI window with no native owner. The browser document shared its window class and process, remained enabled and had ordinary document controls (`0x14CF0000` / `0x00000100`). The fixture exercises these exact styles, then lets the confirmation resize itself after opening. Both document tiles should keep their positions throughout.

The fixture also covers layered variants of the Windows App SDK dialog presenter. On a private desktop, the SDK library bundled with Dia produced `0x04C80000` / `0x00080108` for a hidden, layered, topmost dialog. The owner-backed fixture omits the topmost bit. Both retain the native caption style when the presenter suppresses its title bar. [Windows App SDK dialog presenter](https://learn.microsoft.com/en-us/windows/windows-app-sdk/api/winrt/microsoft.ui.windowing.overlappedpresenter.createfordialog)

## Desktop integration

Validated on 12 November 2026 on the user's Windows 11 machine, from WSL,
using the native MSVC release build and four real `testwin` windows. Earlier
runs ran beside GlazeWM with `testwin` explicitly ignored; the final run had
GlazeWM stopped. It managed no other applications.

Run `just integration` to reproduce the scenario. On a Windows build machine:

```powershell
./scripts/integration.ps1 -BuildDirectory ./target/x86_64-pc-windows-msvc/release
```

Both Windows jobs require interactive foreground input. On older Arm64
images, the runner first dismisses the image's
[first-sign-in overlays](https://github.com/actions/runner-images/issues/14069).
`scripts/ci/test-foreground-results.ps1` checks the architecture, revision,
game switch, drag, prompts, startup assignments, binding effects and carousel
results. The keyboard hook tests also exercise a second keyboard layout and
verify that the unhooked control switches layouts. Use `-AllowBackgroundDesktop`
only for a partial local run. A skipped foreground check fails the hosted job.

The script writes `target/integration-results.json` when `-BuildDirectory` is
used. Process logs are retained in the printed temporary directory. The recorded
local run is also copied to `target/integration-results.json` and
`target/integration-logs/`. Each run keeps its own evidence directory so an old
failure cannot be confused with a later pass. Evidence includes executable
SHA-256 hashes, OS version and UTC timestamps. Build outputs and machine-specific evidence are
intentionally excluded from source control.

## Passed native scenarios

| Scenario | Evidence checked |
|---|---|
| Background launch | The launcher exits, both redirected output streams close, and its independent child reports ready. The configuration path contains spaces. |
| Four windows tile | DWM visible-frame rectangles equal committed placements within one physical pixel. |
| Standalone extension | `examples/workspace-state.ps1` queries all ten workspaces using the documented named pipe and NDJSON protocol, without invoking the moon CLI. A close request with the wrong expected focus is rejected, preserving all four native HWNDs and the managed set. |
| Minimize and restore | A minimized window stops receiving placement effects, retains its persistent tree slot, and returns to tiling after restore. |
| Focus, move, resize and direction | Commands complete and their resulting native rectangles match the committed layout. |
| Float and fullscreen | State transitions and native rectangles agree, including return to tiling. |
| Native borderless fullscreen | A helper becomes captionless and covers its monitor; moon detects it without setting the manual fullscreen flag, then returns to tiling when its normal style is restored. |
| Workspace move and back-and-forth | Move-and-follow shows one destination window and hides three source windows; returning shows the three source windows. Hidden windows are checked through DWM cloak state or the documented parking fallback. |
| Live reload | An unknown field reports an error and leaves the previous configuration active; a valid inner-gap change applies without restarting. |
| Restart | A new process adopts the journal with identical workspace trees, active workspaces, focus and target rectangles. |
| Close | Closing the sole destination window removes it from state and reflows the surviving windows. |
| Forced termination | The watchdog restores every surviving window to its original visible frame and clears the recovery journal within one second. |
| Background resume | `start --background --resume` adopts a saved journal with identical trees, focus and target rectangles, then restores original frames on clean exit. |
| Startup failure | A deliberately conflicting named pipe makes resumed startup fail before the main loop. An inherited recovery journal restores an owned window parked offscreen and is removed after successful recovery. |

All fourteen passed again on the current normal release candidate
`1A7F502085F9CD067C18975E76E454E75F60F28FC75C809E1541DA86F33FC5CF`,
on 12 November 2026, including the desktop-fullscreen and held-key fixes. Full
results and matching executable hashes are retained in
`target/revised-release-20261112/`. The test closes
only its own helper process and daemon; recovery runs in its cleanup path even
after an assertion failure.

A later candidate's rerun stopped at the native fullscreen scenario because an
elevated Settings window retained foreground. The owned helper had the correct
borderless monitor bounds, but was not the actual foreground window; moon
correctly did not classify it as foreground fullscreen. That failed run remains
under `target/integration-regressions/elevated-foreground`. The harness now checks
native foreground separately after its focus command and before fullscreen
mutation. The owned elevated window was subsequently closed by its verified GlazeWM
container identity, and the complete current-candidate rerun above passed.

The focused `-GuardOnly` run also passed on 12 November using candidate
`DC3B2A25CEEA758939C8EA07387AE6440BB817F780A502784C82C54DA7096594`.
It exercised actual named-pipe command rejection with a different live managed
HWND as `expected_focus`, checked the error response and independently verified
that no native helper or managed entry disappeared. Its three-case result and
raw response are retained in `target/guard-results.json` and the associated
integration evidence directory. This shorter mode exits through the same
recovery and owned-process cleanup as the full suite.

The focused `-StartupAssignmentOnly` run passed all four checks on 12 November
with normal candidate
`DBADD0C08FA4C78AA1EF567520B593B7D3F68297BD3724C641CEDB082ECBCCAE`.
It opens four windows before starting Moon, applies separate title rules that
assign them to workspaces 1, 2 and 10, and checks the loaded configuration and
each window's identity and membership. It then visits all three destinations,
checks actual visible frames and hidden-window cloak state, and verifies original
frame restoration on exit. Evidence is retained in
`target/startup-assignment-native-results.json` and its integration log directory.
The core regression also covers three enumeration orders and four initial
foreground choices; the complete core suite passes 71 tests.

```powershell
./scripts/integration.ps1 -BuildDirectory <normal-build-directory> -StartupAssignmentOnly
```

The fixture now also hides a workspace 10 window, selects workspace 1 and
reopens the same window. A background show should leave only the workspace 1
tile visible. An activated show should select 10, reveal both tiles there and
focus the reopened window. The fixture checks native frames and visibility
before exiting Moon and checking restoration. With `-AllowBackgroundDesktop`,
it records a skip if Windows denies the initial foreground request.

The personal desktop was checked independently: Arc appeared on workspace 1,
Windows Terminal on 2, and ChatGPT/Claude on 10, with exact native frames on each
visit. These results verify the current startup behavior. The earlier observation
of only two managed windows lacks window identities and admission-state evidence,
so it does not establish a cause for the reported first-start failure.

## Focused binding effects

`-BindingEffectsOnly` reuses four owned helper windows on one monitor. It checks
both horizontal and vertical neighbor focus and slot exchanges; deferred split
direction through a subsequent owned insertion; manual fullscreen and exact tile
restoration; pause preserving a manual move across maintenance and resume restoring
the tile; all ten move-and-follow destinations and workspace selections; and all
four original HWNDs surviving normal exit with their original visible frames.
Before/after state and native frames are retained in `binding-effects.json`.

```powershell
./scripts/integration.ps1 -BuildDirectory <normal-build-directory> -BindingEffectsOnly -ReportPath <new-report-path>
```

This mode requires other managers to be stopped and uses the isolated fixture
configuration with hooks and surfaces disabled. It covers CLI/IPC command effects.
Read `binding-effects-results.json` for command results and `keyboard-hooks.log`
for the separate native routing tests.

## Mixed-DPI displays

Each push to main runs a separate, disposable GitHub-hosted job per architecture.
The job stages the signed [Virtual Display Driver 26.12.3](https://github.com/VirtualDrivers/Virtual-Display-Driver/releases/tag/26.12.3)
after checking the archive SHA-256, catalog, library and signer. It temporarily
trusts the verified publisher leaf for staging, then opens a handle-scoped
software display. The driver is confined to this job and never ships with Moon.
The job removes the device and driver after the test.

Read `mixed-dpi-results.json` in `mixed-dpi-x64-results` and
`mixed-dpi-arm64-results`. Windows must expose two different effective scales.
The fixture verifies the actual window DPI, centered width, split preview and
both directions of a title-bar drag. It measures the outline thickness before
release, both swapped frames, the untouched siblings and Undo. It also moves
a focused window between monitors and checks the pointer position in physical
pixels on each. On exit all four windows must
recover their original DPI, visibility and bounds within one physical pixel,
with no journal left behind. This exercises Windows display topology and DWM
with a virtual second monitor. Physical panel and cable behavior requires
separate hardware testing.

## Defects found and verified during integration

- The pipe server disconnected immediately after a buffered response write,
  discarding unread bytes for slower clients. The server now waits for client
  closure with a bounded, cancellable read. The standalone extension and a
  Windows regression test using a delayed 128 KiB response verify delivery.
- Stale foreground notifications could switch back to the previous workspace
  after a move-and-follow command. Foreground events are now checked against the
  current native foreground window before reduction. The workspace scenario
  passes with this check.
- The PowerShell harness now starts native clients with explicit redirected
  streams, handles JSON arrays consistently in Windows PowerShell 5.1, and
  identifies helper windows by class rather than counting a console window. Native geometry assertions explicitly select per-monitor DPI v2 so PowerShell cannot scale physical pixel requests a second time.
- Background children inherited unused copies of the launcher's redirected
  streams, so callers waiting for EOF hung after the launcher had exited. Internal
  process creation now clears inheritance on the original standard handles before
  Rust creates the selected child streams. The background scenario waits for both
  process exit and stream closure.
- A terminated process with another open handle still exposed its creation time.
  Treating that identity match as proof of liveness made crash recovery refuse
  to run. Process matching now checks the process handle's signaled state before
  comparing creation time; the repeated forced-kill scenario passes.
- A resumed process could claim its journal before its replacement watchdog
  existed, then fail during hook, pipe or graphics startup. A recovery guard now
  covers startup errors while the instance lock remains held, and the watchdog
  starts before ownership is saved. A real pipe-collision failure verifies that
  inherited parked windows are restored.
- Moving checkpoint writes off the message loop exposed Windows file-sharing
  collisions with observers reading the journal. Readers now allow atomic
  replacement, and replacement retries only sharing/access failures for a
  bounded interval. A failed restart handoff terminates its waiting successor
  before normal recovery. The failed run is retained separately in
  `target/integration-regressions/journal-sharing/`; the corrected candidate
  passed every scenario, including exact restart state.

The current writer keeps one active write and at most one pending latest
snapshot. Original-window changes pass a durable barrier before native effects;
explicit restart flushes the complete latest state. Shutdown joins the writer
before restoring windows or removing the journal. The integration fixture waits
for its asynchronous checkpoint to match the queried world before copying it.

## Core and parser checks

The Linux-native core suite passed 52 tests after the parity and guarded-command checks,
including 100,000 randomized command sequences that assert membership, focus,
positive in-bounds rectangles and non-overlap. Tests cover configuration merging,
strict unknown-field rejection, comment-preserving migration, alias-cycle
rejection, stock rules, workspace changes, display removal, suspension and
restart serialization. The parity audit also checks per-monitor and per-workspace
overrides at 125% scaling, original dialog sizes, explicit monitor changes during
reload, every default binding, provider-pill snapshots, custom widget output,
partial editor schemas, light/system palette behavior and independent native-fullscreen suppression.

A read-only comparison of the live GlazeWM configuration found **46 active
chords**, all present in moon's 52 defaults, with **zero normalized command
mismatches**. Equivalent aliases and GlazeWM's two-command move-then-focus
sequence were compared with moon's single move-and-follow command. Moon adds
four directional monitor-move chords, pause and the cheat sheet. This checks
configuration parity; the separate live-hook acceptance remains explicit in
the acceptance ledger.

Sixteen ordinary Windows-native regression tests pass. They cover hotkey mapping
and rejection, exact internal-mask identification, modifier release, bounded IPC,
terminated-process liveness, atomic-replacement sharing conflicts, cached COM
apartment lifetime, border-atlas coverage and native border process ownership.
The sharing tests verify retry success after a reader closes and preservation of
the original bytes when the conflict persists.

Four separately invoked interactive checks pass: 22 modified/plain triggers
across initial held modifiers and ten renewals; 256 triggers across 128 complete
burst chords; exact routing for all 52 default chords; and key-pair ownership
through modifier changes, repetition, installation and renewal. Consumed chords
preserve the helper's current input language and do not leak trigger or character
messages. Intentionally forwarded keys retain normal Windows behavior. These
checks execute no daemon command effects; see [platform evidence](validation-platform.md).

Nine portable CLI/journal tests pass. Five exercise the background writer's
durable barrier, coalescing, write-error propagation, worker-panic wakeup and
shutdown ordering, including proof that a queued snapshot cannot write after
the writer has joined.

Criterion measured reducer plus layout for 50 windows at **22.59–22.93 µs**
(30 samples, one-second warm-up and two-second measurement), below the plan's
100 µs budget on this WSL host. This is a core benchmark, not a claim about full
native key-to-placement latency.

The protocol fuzzer completed **1,610,171 runs in 31 seconds** and the
configuration fuzzer completed **6,845 runs in 31 seconds**, without a failure.
The repository contains both targets and a pinned nightly CI job. Fuzzing is
bounded evidence, not proof for every possible input.

## Remaining time-dependent acceptance

This run does not establish seven days of daily-driver stability, a clean
Hyper-V first-run result, mixed-DPI multi-monitor visual review, RDP behavior,
or every row of the plan's physical resilience matrix. Those acceptance checks
must retain their actual measured status. In particular, a short integration
run is not the required week-long soak.
