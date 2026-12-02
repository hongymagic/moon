# Moon

Moon is a tiling window manager for Windows 11. It arranges your windows as you open them, shows your workspaces in a bar at the top of each monitor, and draws a border around the focused window. You can move between windows with the keyboard or click a workspace in the bar.

[Get started with Moon](https://moon.hongy.dev) for a visual installation guide, interactive keyboard walkthrough and screenshots.

## Install on Windows 11

Choose the installer that matches **System type** under **Settings → System → About**. [Download x64](https://moon.hongy.dev/download) · [Download Arm64](https://moon.hongy.dev/download?arch=arm64)

1. Exit any other tiling window manager. If you're switching from Moon's per-user edition, exit Moon from the tray, close Moon Settings and uninstall Moon from **Settings → Apps → Installed apps**. Your personal configuration is kept.
2. Double-click the setup EXE, choose **Install Moon** and approve the Windows prompt. This installs the UIAccess edition in Program Files so Moon can manage apps running as administrator.
3. Choose **Open Settings** when setup finishes. If Settings needs WebView2, setup offers Microsoft's download. You can find **Moon** in Start and change its sign-in startup preference in Moon Settings.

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

**Alt + Tab** and **Alt + Shift + Tab** switch apps using the Windows task switcher. Click the crescent in the bar for your current Moon shortcuts. To stop Moon and restore your windows, press **Ctrl + Alt + Shift + F12**.

Moon remembers the last workspace for apps without a workspace rule, including after a restart. Move a window to choose where that app opens next time.

When loading an older profile, Moon skips its retired `recent-workspace` and `move-workspace` commands. Other actions you assigned to the same shortcut still run.

## Play a game

On a fullscreen game that Windows recognises, Moon gives the game its shortcuts and clears the bar, borders and tiling on that monitor. Use **Alt + Tab** to reach another app and press it again to return. Your ordinary Moon shortcuts work in the other app.

For a windowed game or a title Windows misses, open **Settings → Rules → Add game**, choose its executable and save. The tray also lets you start game mode for the last active app or end it for the current instance. [Gaming controls and examples](docs/gaming-mode.md)

## Make it yours

Open Settings to change shortcuts, workspace names and icons, gaps, or border colors. Choose **Save changes** to apply your changes. Under **General**, you can also choose whether Moon launches when you sign in.

Moon starts with ten color-coded workspace icons, a dark Mica bar, and 24-pixel inner gaps at 100% display scaling. The bar includes its own JetBrainsMono Nerd Font and icon font. Open **Workspaces → Saved setups → Moon Default** to restore the shipped appearance and layout.

You can edit the same settings as TOML in `%USERPROFILE%\.config\moon\config.toml`. For example, this sets the space between tiles to 12 pixels at 100% display scaling.

```toml
config-version = 1

[gaps]
inner = 12
```

Run `moon config path` to find the file and `moon config validate` to check it. See the [configuration reference](docs/config-reference.md), [themes and workspace setups](docs/desktop-library.md), and [CLI and IPC example](examples/README.md).

To update, run the newer setup EXE for your edition. To remove Moon, open **Settings → Apps → Installed apps → Moon → Uninstall**. Choosing **Exit** from Moon's tray menu restores managed windows. Removal keeps your personal configuration.

## Project

[Contribute or build from source](CONTRIBUTING.md) · [Report a bug](https://github.com/hongymagic/moon/issues/new/choose) · [Report a security issue](SECURITY.md)

Moon's original code, artwork and documentation use the [MIT license](LICENSE). The bundled fonts and software dependencies have their own [third-party notices](docs/third-party-notices.md).
