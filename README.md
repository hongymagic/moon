# Moon

Moon is a tiling window manager for Windows 11. It arranges your windows as you open them, shows your workspaces in a bar at the top of each monitor, and draws a border around the focused window. You can move between windows with the keyboard or click a workspace in the bar.

[Get started with Moon](https://moon.hongy.dev) for a visual installation guide, interactive keyboard walkthrough and screenshots.

## Install on Windows 11

Choose the installer that matches **System type** under **Settings → System → About**. [Download x64](https://moon.hongy.dev/download) · [Download Arm64](https://moon.hongy.dev/download?arch=arm64)

1. Exit any other tiling window manager. For the first upgrade from a release without automatic updates, choose **Exit** in the tray menu and close Moon Settings. For the older Program Files edition, run the installer from the Windows account that installed Moon. [Updates and edition changes](docs/installation.md#existing-installations)
2. Open the setup EXE, approve the Windows prompt and choose **Install**. The native installer places the UIAccess window manager in Program Files. Moon Settings runs with ordinary permissions.
3. Choose **Open Moon** when setup finishes. You can also open **Moon** from Start. To start the Program Files edition automatically when you sign in, enable that option under **General** in Moon Settings.

For ordinary app windows on an account without administrator approval, pick the architecture-matched `-user-setup.exe`. [Releases and checksums](https://github.com/hongymagic/moon/releases/latest) · [Installation and migration guide](docs/installation.md)

## Try it

Open two ordinary app windows on the same workspace, then try these default shortcuts.

| Action | Shortcut |
| --- | --- |
| Focus a neighboring window | **Alt + arrow** |
| Move the focused window in that direction | **Alt + Shift + arrow** |
| Switch to workspace 2 | **Alt + 2** |
| Move the focused window to workspace 2 and follow it | **Alt + Shift + 2** |
| Find a window across all workspaces | **Ctrl + Alt + Space** |
| Undo your last layout change | **Ctrl + Alt + Z** |
| Show or hide the shortcut guide | **Alt + Shift + /** |

Click the crescent in the bar to keep a **shortcut guide** handy while you learn Moon. The guide floats above your apps and stays put when you switch workspaces. Drag its title to move it. Press **Alt + Shift + /** again or click **×** to close it. Edit bindings in **Settings → Shortcuts**.

For screen recordings, turn on **Settings → Shortcuts → Show shortcut overlay** and save. Each time you use a Moon shortcut, its keys and action appear briefly in the center of the active display. The overlay is off by default.

**Alt + Tab** and **Alt + Shift + Tab** switch apps using the Windows task switcher. To stop Moon and restore your windows, press **Ctrl + Alt + Shift + F12**.

Moon remembers the last workspace for apps without a workspace rule, including after a restart. Move a window to choose where that app opens next time.

### Arrange the current workspace

Use **Ctrl + Alt + Z** to step back through layout edits and `moon redo` to
reapply one. Both actions are available in **Overview** and **Shortcuts**.
[Layout history](docs/settings-editing.md#layout-history)

Use `moon balance` to give the children of each split equal space. The layout keeps
its nesting and tile order. **Ctrl + Alt + Z** reverses the edit. Use `moon focus next`
and `moon focus previous` to cycle through tiled windows in layout order, then
floating windows. The cycle wraps on the current workspace and skips minimized
windows and games. Bind these actions under **Settings → Shortcuts**.

Use `moon cycle-share width` to give the focused tile one third, half or two
thirds of its nearest horizontal split. `moon cycle-share height` does the
same vertically. Each press picks the next larger size, wrapping after two
thirds. Moon keeps the proportions of neighboring tiles and skips sizes
that would shrink one below its minimum. If Apps on switch is still opening
apps here, wait for the outlines to clear. With no eligible split, nothing
changes and **Ctrl + Alt + Z** still undoes your previous edit. Bind these
actions under **Settings → Shortcuts**.

On a wide display, set **General → Maximum width for a single tile** to a value
from 320 to 16,384 logical pixels. Moon centers a lone tile, including when
the other tiles are minimized. A second tile uses the full available area again.
The default of zero removes the limit. Floating and fullscreen windows keep
their own sizes. An optional configuration with example shortcuts follows.

```toml
single-window-max-width = 1200

[bindings]
"alt+ctrl+b" = ["balance"]
"alt+ctrl+w" = ["cycle-share width"]
"alt+ctrl+e" = ["cycle-share height"]
"alt+ctrl+n" = ["focus next"]
"alt+ctrl+p" = ["focus previous"]
```

Open **Overview** with **Ctrl + Alt + Space**. Drag a tile onto the center
of another to swap them, or onto an edge to split it. **Options → Swap or
split tiles** provides the same choices by keyboard. Enable native title-bar
dragging in **General** to use the gesture directly on your desktop.
[Placement and Undo](docs/settings-editing.md#swap-and-split)

### Keep a window handy

Hover over a workspace in the bar to see its layout and apps. Move across
the row to compare workspaces without switching. To turn previews off, go to
**Appearance → Desktop bar → Workspace previews**.

In **Overview → Options**, pin a window to keep it floating across workspaces
on its display. Unpin leaves it floating on the visible workspace. Choose
**Tile** to put it back in the layout. An app rule with the command `pin`
can pin new windows automatically.

Send a window to the scratchpad to hide it until you need it. Search for
`scratchpad` in Overview to show a particular window. The scratchpad opens
centered on the current workspace and hides when you leave that workspace.
Use `moon scratchpad show` repeatedly to rotate through stashed windows.
`moon scratchpad release` puts the shown window back into the current layout.
You can add your own shortcuts under **Settings → Shortcuts**. For example,

```toml
[bindings]
"alt+ctrl+i" = ["toggle-pin"]
"alt+ctrl+s" = ["scratchpad stash"]
"alt+ctrl+g" = ["scratchpad toggle"]
```

### Open a workspace with its apps

In **Settings → Workspaces → Apps on switch**, choose local executables and
arrange them in the order you want their tiles to appear. Save, then select
the workspace using its shortcut, the bar or `moon workspace 3`. Moon reuses
eligible windows and asks Explorer to open missing apps. An outline marks
each reserved tile. A failed launch frees its space, as does a window that
hasn't appeared within 15 seconds.

Arrange and resize the tiles once all of the apps are present. Moon remembers
the split directions, positions and proportions for the next time you open
that workspace, including after a restart. With an empty list, workspace
selection continues to switch without starting any programs.
[Matching, storage and examples](docs/settings-editing.md#apps-on-switch)

### Application dialogs

Confirmations and other application dialogs can float even when the app creates them as separate top-level windows. Moon uses Windows dialog frames, window controls and, for ambiguous windows, the presence of a separate document from the same process. A recognized standalone dialog opens at its requested size on the invoking workspace, within the monitor's work area. Moving it leaves the app's remembered document workspace intact. An explicit tiling rule or a manual tiling choice takes precedence.

1Password Quick Access and unlock panels open in the view where you invoked them. The main vault keeps its workspace assignment. Windows presents Hello and PIN prompts itself, and ordinary modal dialogs stay with their owner. Moon leaves authentication input and dismissal to the application. [1Password Quick Access](https://support.1password.com/quick-access/) · [Windows Hello in 1Password](https://support.1password.com/windows-hello/)

When loading an older profile, Moon skips its retired `recent-workspace` and `move-workspace` commands. Other actions you assigned to the same shortcut still run.

## Play a game

On a fullscreen game that Windows recognises, Moon gives the game its shortcuts and clears the bar, borders and tiling on that monitor. Use **Alt + Tab** to reach another app and press it again to return. Your ordinary Moon shortcuts work in the other app.

For a windowed game or a title Windows misses, open **Settings → Rules → Add game**, choose its executable and save. The tray also lets you start game mode for the last active app or end it for the current instance. [Gaming controls and examples](docs/gaming-mode.md)

## Make it yours

Open Settings to change shortcuts, workspace names and icons, gaps, or border colors. Choose **Save changes** to apply your changes. Under **General**, you can also choose whether Moon launches when you sign in.

Moon starts with ten color-coded workspace icons, a dark Mica bar, and 24-pixel inner gaps at 100% display scaling. The bar includes its own JetBrainsMono Nerd Font and icon font. Open **Workspaces → Saved setups → Moon Default** to restore the shipped appearance and layout.

Run `moon config path` to find your TOML file. The default is `%USERPROFILE%\.config\moon\config.toml`. If your older Program Files installation used a custom path, the upgraded app uses the same file. This example sets the space between tiles to 12 pixels at 100% display scaling.

```toml
config-version = 1

[gaps]
inner = 12
```

Run `moon config validate` to check the file. See the [configuration reference](docs/config-reference.md), [themes and workspace setups](docs/desktop-library.md), and [CLI and IPC example](examples/README.md).

Installed releases [update automatically](docs/installation.md#automatic-updates), even if you leave Moon running. Moon switches to the new version during a quiet moment and keeps your workspaces and window layout. [Try an update on a sample desktop](https://moon.hongy.dev/updates).

To remove Moon, open **Settings → Apps → Installed apps → Moon → Uninstall**. Choosing **Exit** from Moon's tray menu restores managed windows to their original positions. Minimized windows stay minimized, and apps that hid their own windows keep them hidden. Removal keeps your personal configuration.

## Diagnose a misplaced window

Open **Overview → Options** to see why Moon chose a workspace and whether it
later changed the placement. For a missing window, run `moon explain` while Moon
is running. It lists managed windows and checks other ordinary and minimized
windows for ignore rules, access restrictions and other exclusions. Its output
includes application and workspace names. Keep that output private.

Run `moon report` while the problem is visible. It prints a JSON snapshot and
replaces the most recent report for this Windows session in
`%LOCALAPPDATA%\moon\report-v1-session<N>.json`. Run `moon doctor --recent` to
summarize the saved report, even after exiting Moon. Each report compares
planned positions with native frames and visibility for up to 512 windows,
and includes up to 256 recent transactions and 64 failed operations. A check
during a workspace switch marks frames as pending. A mismatch is a point-in-time
observation and can reflect a window still moving.

Reports use numeric window IDs and workspace positions. They omit titles, app
names, paths, rule text and configuration contents. They remain on your PC.
Review the display geometry and activity before sharing. You can remove the
report file at any time. Leave Moon's recovery journal in place.

## Project

[Contribute or build from source](CONTRIBUTING.md) · [Report a bug](https://github.com/hongymagic/moon/issues/new/choose) · [Report a security issue](SECURITY.md)

Moon's original code, artwork and documentation use the [MIT license](LICENSE). The bundled fonts and software dependencies have their own [third-party notices](docs/third-party-notices.md).
