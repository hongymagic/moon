# Settings editing contract

The settings window edits the user's TOML overlay through
`moon_core::settings`. It does not serialize the entire effective configuration
back over personal settings. `Snapshot::load` returns the exact optional source
text, effective configuration, personal overrides, compiled defaults and editor
schema. An absent file and an empty file have different concurrency tokens.

Configurations are limited to 1 MiB, including the exact final saved bytes.
The edit protocol uses explicit paths:

```json
{"op":"set","path":["bar","height"],"value":44}
{"op":"reset","path":["bindings","alt+h"]}
{"op":"set","path":["workspaces",0,"icon"],"value":"⌂"}
```

`prepare_update(current, expected, edits)` checks exact source equality, rejects
an invalid original configuration, applies the complete batch, and validates the
result before returning any replacement text. A batch may change interdependent
values together. Errors include a stable code, readable message, path where
available, source line/column and recovery help. Configuration migration remains
an explicit CLI operation; settings never silently migrate or repair a bad file.

Tables and bindings inherit defaults by key. Other lists replace their default
list, except rules, which append personal entries to built-in rules. Rule indices
therefore refer only to `snapshot.overrides.rules`; built-in rules are displayed
separately. Editing a row of an inherited replacement list materializes that list
while preserving its other rows. Reset removes an override: resetting an entire
list restores its defaults, while resetting an optional field of an explicit row
removes that field. Removing a row requires setting the resulting list. Direct
null values require Reset; nullable properties inside complete JSON row objects
are omitted from TOML.

Edits preserve untouched formatting and comments. Workspace/monitor names and
widget IDs keep comments attached to their rows during reordering. No-op saves
retain the original bytes, and uniformly CRLF documents retain CRLF line endings.
The pinned `toml_edit` library documents limitations around dotted-key ordering
and missing final newlines; edited documents may acquire a final newline.

`moon_settings::store::Store` owns filesystem effects. Saving holds a sidecar OS
file lock shared by cooperating settings instances, reads the current source,
prepares the validated change, creates a unique temporary file in the same
directory, copies existing file metadata/streams, writes and syncs the temporary
file, then rereads the exact source before replacing the destination with a
rename. It never truncates the live configuration. Invalid changes and observed
external edits leave that file untouched. The sidecar remains on disk so waiting
processes keep locking the same file identity. Read-only files are rejected.

The final check and rename are separate OS operations: an editor that ignores
the advisory lock can race between them. A synced temporary file is not a promise
of power-loss durability for the final directory entry or every filesystem.
On Windows 11, Rust's copy operation uses CopyFileEx, retaining NTFS streams and
security properties; its rename replaces an existing destination using the
platform implementation. Unix permission bits are preserved as well.

The portable tests exercise comments, resets, inherited lists, personal rules,
nullable row fields, batch validation, conflicts, concurrent saves, temporary
cleanup and permission preservation. Browser tests exercise the bundled UI with
only its native IPC bridge simulated; they do not establish native WebView2 or
live daemon behavior. Their defaults fixture was generated from
`moon --config /dev/null config show`, without reading personal preferences.

Current official references checked on 12 November 2026:

- [toml_edit documentation](https://docs.rs/toml_edit/latest/toml_edit/) and
  [registry version metadata](https://crates.io/api/v1/crates/toml_edit): pinned
  `0.25.19+spec-1.1.0`, latest stable at the check, published 6 November 2026.
- [Rust File locking and sync](https://doc.rust-lang.org/std/fs/struct.File.html),
  [copy](https://doc.rust-lang.org/std/fs/fn.copy.html), and
  [rename](https://doc.rust-lang.org/std/fs/fn.rename.html), Rust 1.99.1.
- [Microsoft CopyFile security and attributes](https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-copyfilew).
- [Playwright fixtures](https://playwright.dev/docs/test-fixtures) and
  [retrying DOM assertions](https://playwright.dev/docs/test-assertions).

The `settings` command uses the same parser in bindings, aliases, widget clicks
and the CLI/IPC command flow. It produces a Settings control effect; the daemon
opens the companion window through its normal application-launch path. The
built-in process rule keeps `moon-settings` outside managed tiling.

## Live help and draft recovery

Use **Ctrl + F** to search Settings. **Enter** opens the first match and
**Escape** clears the search. Overview and Shortcuts use **Ctrl + F** for
their own filters. On long pages, **Jump to** takes you to a section, workspace
or bar item. **About** and [**Update**](installation.md#automatic-updates)
keep the save controls visible while you have draft changes.

Use **Alt + Shift + /**, the bar crescent, the tray menu or `moon cheatsheet`
to toggle a read-only shortcut guide. You can also choose **Show or hide guide**
under **Settings → Shortcuts** without saving your draft. The opaque guide
floats above your apps across Moon workspaces. Drag its title to move it,
use the arrows or mouse wheel to turn pages on a large keymap, and click
**×** to dismiss it. Your app keeps keyboard focus.

The guide and **Available now** in Settings follow the running daemon's
committed binding mode and pause state. The same resolver supplies the keyboard
hook. Disabled bindings and empty aliases disappear. The guide groups matching
directions and workspace numbers, with **0** for workspace 10 by default.
Remapped keys appear separately. Use Settings to search or edit individual
bindings. Live help still works if the saved configuration is invalid.

Enable **Show shortcut overlay** and save to see each Moon shortcut and
its action briefly in the center of the active display. The setting is off
by default (`shortcut-overlay = false`). The overlay displays configured keys
and action labels, including workspace and mode names. It omits unrelated
typing, command lines and window titles.

The native launcher accepts only the named `general`, `overview` and `shortcuts` pages.
It passes a typed page value to the local interface without changing navigation
or origin rules. Live help and the General workspace overview refresh when their
page opens or Settings regains focus, with an explicit Refresh action as well.
Neither requires an idle polling loop. The overview reports current workspace
counts without transmitting window titles or claiming to reconstruct past
first-launch assignments.

The dedicated **Overview** page uses a separate committed desktop catalog with
window titles, application identities and planned workspace geometry. It searches
across workspaces and supports focus, moves, float/tile, layout Undo and rules
created from a selected window. **Options → Why this window is here** shows
the original workspace and tiling decision, followed by later changes. Original
rule positions refer to the effective configuration at admission. Older sessions
may lack this history. The current matches use the window's present metadata.
Actions validate
the daemon generation, revision and window process birth before applying.
The compact General overview continues to transmit counts only.

Live thumbnails are DWM resources owned by the Settings window. Up to 32 fully
visible slots are registered on demand, released when leaving Overview or losing
foreground, and refreshed after geometry changes. Protected or unavailable
content retains its app label and geometry. App icons use bounded native icon
requests; the host releases its copied icons and bitmaps after conversion.
The daemon retains no thumbnail or WebView resources. Internal pointer dragging
works alongside the host's external-file drop restrictions; every move also has
a keyboard-accessible action.

### Jump by label

In **Overview**, type to filter the windows or leave the search blank. Press
**Tab** from the search box, then **Enter** on **Jump**. Type the label on a
tile or its matching row to focus that window. With more than 26 targets,
all labels use two letters. **Backspace** clears the first letter. **Escape**
cancels without clearing the search. Letter shortcuts work only while Jump
has focus. During Jump, labels take the place of live thumbnails.

In **Options → Swap or split tiles**, **Jump to destination** lists the
available tiles by workspace. Typing a label updates the preview. Choose
**Apply layout** to commit it. If the desktop changes, refresh Overview and
choose again.

### When a window needs more space

A window can refuse a tile because it needs more width or height. After
three matching size refusals, Moon tries one adjustment. A 720-pixel
minimum in a pair of 600-pixel tiles leaves 480 pixels for the neighbor.
Overview shows the resulting sizes. The original split proportions stay
in the layout. A live drag or a position change alone sets no minimum.

Moon restores the proportions when the app accepts a smaller frame or
lowers a minimum that Windows could confirm. For an app that does not
report its minimum, run `moon window ID tile` to retry the original
split. Use `moon query desktop` for the ID. If the windows cannot fit
together or the adjusted frame is refused, Moon floats the refusing
window. Open **Options → Why this window is here** to compare the
requested tile and the size the app used.

### Tabs in one tile

To switch between a browser and a terminal beside an editor, open the terminal's
**Options → Group with…** in Overview. Choose the browser under **Window to
group with** and select **Group windows**. Use two available tiles on the same
workspace after Apps on switch has finished. You can add another window by
choosing the selected member of the group.

Click a tab or use Left, Right, Home or End to focus a tab, then Enter or Space
to select it. Windows Alt+Tab can still select each app. Bind **Next tab** and
**Previous tab** in Shortcuts to cycle without opening Overview. Minimized
members are skipped until restored.

Drag the selected tile to move, swap or split the whole group. To separate one
window, select its tab and use **Options → Remove from group**. The last window
becomes a regular tile. Grouping and removing a member support Undo. Session
recovery keeps the group. Apps on switch can also restore a saved group when
each member matches one configured app.

From a terminal, use `moon window ID group-with OTHER_ID`, `moon tab next`,
`moon tab previous` or `moon window ID ungroup`.

### Remember a placement

Arrange the terminal beside an editor and select **Options → Remember this
placement** on the terminal. Moon saves its side and share of that split. For
a floating window, Moon saves its visible size in pixels and centers it within
the work area when it reopens. Choose **Update placement** after rearranging
or **Forget placement** to remove the preference. Neither changes the current
layout or the app's workspace history.

The saved split needs a neighboring tile on the same workspace. Use a single
window of each app. If either app is ambiguous or the neighbor is unavailable
when the app opens, Moon uses ordinary placement. A workspace assignment
rule chooses the workspace first. The saved split applies only if the neighbor
is there. Other rule commands and Apps on switch reservations take priority.
Resume Moon before saving. Protected windows, dialogs, pinned windows and
scratchpad windows cannot supply a new placement.

The file beside your config ending in `.placements-v1.json` stores app names
and split details or floating dimensions. It omits titles, paths and command
lines. The CLI actions are `moon window ID remember-placement` and
`moon window ID forget-placement`.

### Temporarily disable an app rule

In **App rules**, clear **Enabled** beside a personal rule and choose
**Save changes**. Moon skips that rule’s commands and game override.
Later matching rules still apply. The row stays editable and is checked
when you save, so you can turn it back on in place. **Discard** leaves
the running rules alone. Built-in rules remain available separately.

In a `[[rules]]` table, `enabled = false` disables that row. Omitting
`enabled` or setting it to `true` enables the rule. New windows use the
saved rules. For an existing window, **Why this window is here** keeps
its original placement. **Rules matching this window now** shows only
the rules that currently apply.

### Find a window action

In **Overview**, open **Options** on a window. Type part of an action name
in **Find an action**. Use the arrow keys and Enter, or click a result.
For **Move window**, choose the destination workspace and then confirm.
**Swap or split tiles** opens the existing placement preview.

Press Escape to clear the action search. Press it again to return to the
same window row and keep your Overview filter. If the desktop changes or
Moon can no longer confirm the window’s identity, select **Refresh windows**
and choose the window again.

### Swap and split

Drag a tile or its row handle over another tile. Drop in the center to exchange
their slots, or use the nearest outer quarter to place the source above, below,
left or right of the target. For a swap, the filled tile shows where the
dragged window will land. The hollow outline shows where the other window
will go. Wait for both destinations before releasing. An early release
cancels a swap. A split shows one destination after the previous slot closes.
Dropping on blank space in a different workspace moves the window there.
Escape cancels a drag.

For keyboard placement, open **Options → Swap or split tiles**, choose a
destination and placement, review the preview and select **Apply layout**.
For a swap across workspaces, each map uses that display's coordinates. The
description names both windows, their destinations and the frame sizes in
pixels. The `tile-drop` response includes `rect` for the source and, for
center drops, `return_rect` for the other window. Preview and commit use the
same layout calculation. Moon rechecks the desktop revision and the
identities of both windows before applying. A change
to either window can require refreshing Overview. A successful edit supports
Undo and Redo. Restore minimized windows and leave fullscreen before arranging
them. Floating windows, games and application dialogs cannot be drop targets.

Enable `tile-drag = true` under General to use a title-bar drag on the desktop.
The native outline follows the pointer over other visible tiles, including
those on a second display. Keep the pointer away from the Windows Snap edges.
Moon skips drags that resize the window, lose foreground or cannot be confirmed
as a pointer move. Native dragging requires Moon's desktop surfaces and defaults
to off.

### Layout history

In Overview, choose **Undo layout** or **Redo layout**. The commands are
`moon undo` and `moon redo`. **Ctrl + Alt + Z** still undoes a layout change.
To assign Redo, choose **Shortcuts → Add shortcut → Redo a layout change**.
These controls leave Settings draft edits alone.

Moon keeps up to 20 edits in memory and evicts the oldest first to stay within
an 8 MiB snapshot budget. One drag or held resize key counts as one edit.
Moving focus leaves history intact. Editing after Undo discards the redo
branch. A change to the managed window set, configuration, displays or
native fullscreen state clears incompatible history. Layout history never
launches or closes apps, and expires when Moon exits.

### Borrow a tile

In Overview, open **Options** on a tile from a hidden workspace and choose
**Borrow here**. The window shares the current workspace until you leave.
Its original tile is marked **Borrowed**. Choose **Return to 4** on the
current workspace to send a window back to workspace 4. Its neighbors keep
their proportions. Closing a neighbor leaves the remaining windows in place.

Only one tile can be borrowed at once. Minimized windows, floats, games,
dialogs, fullscreen windows, pins and the scratchpad are excluded. Wait
for pending app launches on either workspace to finish. Return a borrowed
tile before rearranging it or undoing a layout change. A reload or display
disconnect ends the loan. The app's remembered workspace stays the same.

Use `moon query desktop` to find IDs for `moon window ID borrow-here` and
`moon window ID return-borrowed`.

### Pins and the scratchpad

In Overview, use a window's **Options** to pin, unpin, stash, show, hide or
release it. The same actions are available through `moon window ID` followed
by `pin`, `unpin`, `scratchpad-stash`, `scratchpad-show`, `scratchpad-hide` or
`scratchpad-release`. Use `moon query desktop` for IDs. Moving or tiling a pin
removes the pin. A pin stays above ordinary Moon tiles when they gain focus
on its display. Moon leaves Windows' global always-on-top setting alone.

Only one scratchpad window is shown at once. `scratchpad toggle` hides it
or shows the next available window. Hidden windows remain searchable and
have no live thumbnail. Showing a window on a different workspace leaves
the app's remembered destination intact. Restore minimized windows before
using these actions. Games, fullscreen windows and app dialogs are excluded.

To reach one stashed window directly, open its **Options** in Overview.
Enter a **Scratchpad name** such as `Build shell` and choose **Save name**.
Then choose **Shortcuts → Add shortcut → Show or hide a named scratchpad
window** and enter the same name. The command is `scratchpad toggle Build shell`.
It hides any other scratchpad window and shows this one here. Press again
to hide it. The unnamed command still rotates through the stash.

Names are unique ignoring case. Use up to 32 letters, numbers, spaces,
hyphens or underscores. A name appears in Overview and its search results.
Use `moon window ID scratchpad-name Build shell` to set or change it, or
`moon window ID scratchpad-clear-name` to remove it. Releasing or closing
the window frees the name. A saved shortcut survives a Moon restart. Name
the window again to use it. An unavailable name reports an error and leaves
other windows alone.

Hover over a workspace button to see its layout. Once the preview opens,
move along the row to compare workspaces. The outline marks the focused
window. Tiles show app icons or initials and, when space allows, app names.
The preview uses the planned layout and omits window contents, titles and
file paths. Set `workspace-previews = false` in `[bar]` to disable it.

### Apps on switch

Open **Workspaces → Apps on switch** and choose **Capture tiled apps**.
Moon reads the running workspace with that name in tile order. Each tab
appears in the group's saved order. Borrowed windows stay in the list
for their home workspace. Moon skips floating, minimized and protected
windows. If you just renamed a
workspace, save the name first. You can also browse for executables.

Expand **Previous list** to compare paths. Remove duplicate apps or choose
different executables, then use the arrows to change the order. If Moon
cannot read an executable, browse for a local copy or remove the empty row.
**Restore previous list** brings back the list you had in the editor before
capture. **Cancel** leaves your Settings draft alone.

**Update draft** replaces only this workspace’s list. It checks the captured
paths again. **Save changes** writes them to your local configuration.
Capture reads executable names and paths. It omits command arguments,
window titles and document names. Themes and profiles exclude this list.

The equivalent top-level TOML entry for a workspace with two apps is

```toml
workspace-launch = [
  { workspace = "3", apps = ['C:\Apps\Editor.exe', 'C:\Apps\Chat.exe'] },
]
```

Use a full path on a local drive. Each entry must name an executable without
arguments, up to 259 UTF-16 units. Each workspace can list up to 12 apps and
the configuration can list up to 64. Executable names must be unique across
lists. The picker only selects a file. Select the workspace explicitly with
its keyboard shortcut, bar button or `moon workspace NAME` to run the list.
Selecting it again while apps are opening keeps the original deadline.
Startup and reload hooks, restart recovery, moving a window with follow,
and focusing a window on another workspace do not trigger a launch.

Moon matches a normal window by its process name, ignoring case and the
final `.exe`. A single eligible existing tile can move from another workspace.
An explicit conflicting routing rule takes precedence. Multiple matching
windows, minimized windows, floating windows and protected games stay in
place and suppress another launch. Choose the executable that owns the
document window. A launcher that opens a different process cannot fill its
slot. The first available configured tile takes focus when the workspace opens.

Moon uses the ordinary desktop shell, without command text or arguments.
The shell can open apps in any order. Moon reserves their tile positions
until each app arrives, fails or reaches its 15-second deadline. The
outlines are temporary and let clicks pass through. Check Moon's error
message and the executable path if a slot expires. A later explicit selection
can retry. Pause, game protection or an input desktop change cancels pending
work. An app already started by Explorer remains open.

Arrange the tiles once every listed app has one eligible window. The last
complete layout survives closing apps, exiting Moon and starting it again.
Changing the app order or membership starts a new layout. The local file
`config.app-workspaces-v1.layouts.json` beside `config.toml` stores workspace
names, process names and split geometry. It contains no window titles,
native window handles or executable paths. App paths stay in the local
configuration and are excluded from themes and profiles. To stop launching
apps, remove them from **Apps on switch** and save.

### Saving and applying changes

Theme and profile persistence and native file sharing are described in
[the desktop library](desktop-library.md). Health controls on About expose pause,
reload and confirmed restoration, with unavailable actions disabled while the
Windows session is suspended. Preset application and rule creation remain draft
changes until saved; window actions act on the desktop immediately.

**Undo** restores one draft checkpoint, including invalid input, and never writes
the saved file. Native text-field undo remains available. Saving, discarding or
reloading clears the checkpoint. The Appearance preview represents the draft;
it does not apply unsaved colors to the desktop.

After saving, a persistent status separates storage from application. A status
check compares the expected source against the file, confirms the running
configuration path, and compares the active configuration against the saved
effective configuration. Equality confirms that Moon loaded the settings, not
that every native window accepted its new placement. A stopped daemon, different
configuration, rejected reload, changed file, paused or suspended session, and
reported native error remain explicit. An older check cannot replace the status
of a newer save. **Check desktop** retries without saving again.

The live help follows Microsoft's [keyboard shortcut discovery guidance](https://learn.microsoft.com/en-us/windows/apps/develop/input/keyboard-accelerators),
checked on 15 November 2026. The existing Bun, TypeScript, Wry and Tao versions
remain pinned; this work introduces no new runtime dependency.

## Native window and material lifecycle

The Windows host retains the standard caption and snap behavior. Its WebView
is transparent over a full-client DWM main-window backdrop, with opaque CSS
fallbacks when the backdrop is unavailable or high contrast is enabled. The
host explicitly clears its background to zero-valued black: Microsoft's
extended-frame contract requires zero alpha under the frame. Leaving these
pixels uninitialized produced a visible rectangle at the initial window size
after a window manager enlarged the window; the explicit background corrected
the actual desktop capture at 1886 × 2048 pixels, with 125% monitor scaling.

A same-thread window subclass observes sent preference broadcasts as well as
resize, DPI, theme, system-color, and composition messages. It coalesces them
into the ordinary event loop before refreshing the material and fallback CSS.
It removes itself on destruction or owner drop. WebView2's existing parent
subclass continues to resize the browser controller; the material observer
does not replace its procedure or introduce an animation loop. IPC envelopes
are bounded to 4 MiB, allowing a 1 MiB source plus edits and JSON escaping;
the store independently enforces the final saved-file limit.

On 12 November 2026, `scripts/validate-settings-ui.ps1 -MoonBinary ...`
passed all eight native checks on the current SID-compatible candidate. These cover
an isolated daemon with no managed windows, loading the owned configuration,
saving while preserving comments, confirming both the UI's applied message and
the daemon's queried inner gap of 24, rejecting concurrent edits without losing
the draft, cancelling and confirming reload, opening the Appearance preview, and
saving a different configuration without changing the running daemon or revision.

The tested SHA-256 values were:

- Moon: `DBADD0C08FA4C78AA1EF567520B593B7D3F68297BD3724C641CEDB082ECBCCAE`.
- Moon Settings: `6A633A06B872765EA30AEDCBC9839F856FD3EA70BA5D855AC1BD85CCC8670E92`.

The report and Appearance screenshot are retained in
`target/sid-settings-ui/{report.json,appearance.png}`. The report records no cleanup
errors and no change to the user's configuration; its isolated daemon managed
zero windows. The ordinary live daemon resumed afterward. Earlier candidate
evidence remains in `target/polish-settings-ui` and
`target/polish-settings-ui-pre-static-ea798913`. These checks establish the current
Settings-to-normal-daemon behavior; launching Settings from the installed
UIAccess daemon and verifying its ordinary token still require the signed
installation. They do not establish a performance budget or future build's
behavior.

- [DWM frame pixels and alpha](https://learn.microsoft.com/en-us/windows/win32/dwm/customframe)
- [Frame extension and composition changes](https://learn.microsoft.com/en-us/windows/win32/api/dwmapi/nf-dwmapi-dwmextendframeintoclientarea)
- [Same-thread subclass ownership](https://learn.microsoft.com/en-us/windows/win32/api/commctrl/nf-commctrl-setwindowsubclass)
- [Mica fallbacks and content layering](https://learn.microsoft.com/en-us/windows/apps/design/style/mica)

Native theme-library checks can be run with `scripts/validate-settings-library.ps1`
using an explicit Settings binary, its SHA-256 and a fresh output directory.
The harness changes only its owned configuration/library fixture and export files.
See [desktop polish validation](desktop-polish-validation.md) for measured scope.
