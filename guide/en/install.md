# Install and update

[← Back to README](../../README.en.md)

- [Windows](#windows)
- [macOS](#macos)
- [Updating](#updating)
- [Uninstalling](#uninstalling)

## Windows

Download the latest version from [Releases](https://github.com/equinox79/clp/releases/latest).

| File | What it is |
|---|---|
| `clp_x.y.z_x64-setup.exe` | Installer. Installs for the current user only; no admin rights needed |
| `clp.exe` | Portable build, no installation. Put it in any folder and run it |

If SmartScreen warns you on first launch, choose "More info" → "Run anyway" (the app is not code-signed).

Since v0.2.0 the Windows version draws its UI differently (it moved from a WebView to GPUI, which draws on the GPU). WebView2 is no longer needed, and idle memory use is about 30 MB. From v0.1.x you can move over with the in-app update. Your history, settings and snippets are carried over.

## macOS

Download `clp_x.y.z_aarch64.dmg` from Releases, open it, and drag `clp.app` into Applications.
On first launch, right-click → Open, then allow clp under "Privacy & Security → Accessibility".

If macOS says the app "is damaged and can't be opened", see [Troubleshooting](troubleshooting.md#macos-clp-is-damaged-and-cant-be-opened).

### Notes for macOS

- **Accessibility permission**: needed for automatic pasting (sending Cmd+V). System Settings opens on first launch; allow clp under "Privacy & Security → Accessibility". The permission can be reset when you rebuild the app.
- **No Dock icon.** clp lives in the menu bar (tray).
- **Hotkey**: the default is `⌃⌥V` (Control+Option+V). The settings screen shows it with the symbols `⌘` `⌥` `⌃` `⇧`.
- **Quick paste**: `⌥digit` (Option+digit).
- **Showing the window near the text cursor is not supported** (the mouse position is used instead).
- **Start at login** uses `~/Library/LaunchAgents/local.clp.app.plist`.
- Data is stored in `~/Library/Application Support/clp/`.

Development is done mainly on Windows. If you hit a Mac-specific problem, please report it in [Issues](https://github.com/equinox79/clp/issues).

## Updating

### In-app update (installer version / macOS)

When a new version is published on GitHub Releases, you can update from inside the app with one click.

- Settings → "About" → "Check for updates" → "Update now". It is also available from the tray menu item "Check for updates…".
- Shortly after launch, clp checks for a new version in the background (you can turn this off in settings). If there is one, the tray icon's tooltip says so.
- The downloaded update is installed only after its signature is verified, and the app restarts automatically when it finishes.

**The portable build (`clp.exe`) is not covered by in-app updates** (updating would install a separate installer version). Update the portable build manually as described below.

### Updating manually

1. Right-click the tray icon → "Quit" to exit clp.
2. Install the new version.
   - **Installer version**: just run the new installer (it installs over the old one).
   - **Portable (`clp.exe`)**: replace the old `clp.exe` with the new one.
   - **macOS**: copy the new `clp.app` over the old one in Applications. If the Accessibility permission was reset, allow it again.
3. Start clp.

Your history, settings and snippets live in the [data folder](settings.md#where-data-is-stored), separate from the app, so updating does not delete them. To be safe, make a backup before updating: Settings → "About" → "Export".

If "Start at login" is on, **moving `clp.exe` to another location breaks the auto-start**. Launch it from the new location and toggle the switch off and on again in settings.

## Uninstalling

- **Installer version**: uninstall from Windows "Settings → Apps".
- **Portable**: just delete `clp.exe`.
- **macOS**: move `clp.app` to the Trash.

To remove your data completely, also delete the [data folder](settings.md#where-data-is-stored).
