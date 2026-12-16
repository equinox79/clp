# For developers

[← Back to README](../../README.en.md)

- [Building](#building)
- [Layout](#layout)
- [Tests](#tests)
- [Release process](#release-process)
- [Documentation layout](#documentation-layout)

## Building

### Windows

Requirements: Rust (MSVC toolchain; the version is pinned in `gpui-proto/rust-toolchain.toml`) and Visual Studio Build Tools (C++).

```powershell
cd gpui-proto
cargo build --release
```

Output: `gpui-proto\target\release\clp.exe`. Data is stored in `%APPDATA%\clp`.

To run alongside an installed clp, use `cargo run --release --features side-by-side`. It keeps its data in `%APPDATA%\clp-gpui` (copied from `%APPDATA%\clp` the first time) and, if the hotkey is already taken, opens with `Ctrl+Alt+B`.

The installer is built with NSIS (`makensis` is required).

```powershell
makensis /DVERSION=0.2.2 /DEXE=gpui-proto\target\release\clp.exe /DOUT=clp_0.2.2_x64-setup.exe gpui-proto\installer\clp.nsi
```

### macOS

Requirements: Xcode command line tools (`xcode-select --install`) and [rustup](https://rustup.rs/) (the version is pinned in `gpui-proto/rust-toolchain.toml`; a Homebrew Rust may not match). Full Xcode is not needed (Metal shaders are compiled at run time).

```sh
cd gpui-proto
cargo run --release                     # run as is
installer/macos.sh                      # builds a .dmg and the in-app update .app.tar.gz in target/dist/
```

Data is stored in `~/Library/Application Support/clp`. To run alongside an installed clp, use `cargo run --release --features side-by-side` (data in `~/Library/Application Support/clp-gpui`, opened with `⌃⌥B`).

- Pasting needs the Accessibility permission. If it is missing at startup, the relevant System Settings pane opens. Rebuilding can reset the permission; if so, remove clp from the list and allow it again.
- The `.app`'s Bundle ID (`local.clp.app`) and the update file format are the same as the Tauri version, so Tauri-version users can move over with the in-app update.
- Only ad-hoc signing is done. Distributing widely requires an Apple Developer account ($99/year), signing and notarization. For personal use it isn't needed; on first launch use right-click → Open.

## Layout

Both the Windows and macOS versions are Rust + GPUI. The Rust code for history, snippets, languages and the safety filter (`store.rs` and others in `src-tauri/src/`) comes from the Tauri version (v0.1.x) and is included as-is with `#[path]`. History is stored in SQLite and searched in memory over all items. The data format is the same in both.

```
gpui-proto/src/       The app itself (GPUI; shared by Windows / macOS)
  main.rs         startup, clipboard monitoring, image intake, shared state
  popup.rs        the window you open
  settings.rs     the settings screen
  text_input.rs   single-line input (IME aware)
  text_area.rs    multi-line input (snippet body)
  tray.rs         tray
  updater.rs      in-app update (latest.json and signature check)
  win.rs          Windows-specific parts (hotkey, window position, key sending, autostart)
  mac.rs          macOS-specific parts (same functions; NSPasteboard, NSWorkspace, CGEvent, LaunchAgent)
  query.rs        parses the search syntax (app: type: date: re:) and cuts out the match area
  secret.rs       detects sensitive data (card numbers, private keys, tokens)
  ocr.rs          reads text in images (ocr_win.rs: Windows.Media.Ocr / ocr_mac.rs: Vision)
  config.rs, theme.rs, clip.rs  settings, colors, clipboard
gpui-proto/installer/ clp.nsi: the Windows NSIS installer (installs to the same place and uses the same uninstall info as the Tauri version)
                      macos.sh: builds the macOS .app / .dmg / update .app.tar.gz
src/                  Frontend of the Tauri version (v0.1.x). Not distributed now (plain HTML/JS, no build step)
  index.html, main.js   the window you open
  settings.html         the settings screen
  style.css, themes.js  look and themes
  i18n.js, locales/     display languages (8 JSON files)
  platform.js           per-OS key labels
src-tauri/src/        Tauri version (v0.1.x). store.rs and others are also used by the GPUI version
  lib.rs          commands, tray, hotkey, clipboard monitoring, image intake
  store.rs        history store (SQLite + in-memory search, images)
  snippets.rs     reading/writing snippets, variable expansion
  safety.rs       safety filter (word list, image classification model, model download)
  i18n.rs         display language on the Rust side (tray menu and so on)
  platform_win.rs Windows-specific parts (restoring the foreground window, key sending, caret position, autostart)
  platform_mac.rs macOS-specific parts (NSPasteboard, NSWorkspace, CGEvent, LaunchAgent)
src-tauri/safety/ the safety filter's word list (LDNOOBW)
docs/             the website (GitHub Pages)
guide/            the guides (one folder per language)
```

OS-specific work is gathered in `platform_*.rs` (and `win.rs` / `mac.rs`), with the same set of functions implemented for each OS.

## Tests

```powershell
cargo test --manifest-path src-tauri/Cargo.toml
cargo test --release --manifest-path gpui-proto/Cargo.toml
```

The test that verifies the signature of a published release uses the network, so it normally doesn't run (run it with `cargo test -- --ignored`).

Tests that use the safety filter's image model run only when the environment variable `CLP_TEST_MODEL` holds the model's path.

## Release process

When you push a tag starting with `v`, GitHub Actions ([`.github/workflows/build.yml`](../../.github/workflows/build.yml)) builds the Windows version (NSIS installer) and the macOS version (.dmg and the update .app.tar.gz) and publishes them to Releases automatically.
At the end it creates `latest.json` for in-app updates, combining both signatures. The signing key is the same for both.

The release is created as a draft and published at the very end, once all files are in place. If something fails midway, it stays a draft and the previous version remains the latest. Re-running the failed job in Actions continues through to publishing.

### One-time setup (update signing key)

In-app updates verify the update file with a signing key.

1. Create a key: `npx tauri signer generate -w ~/.tauri/clp.key`
2. Put the public key (the contents of `clp.key.pub`) in `plugins.updater.pubkey` of `src-tauri/tauri.conf.json` and in `PUBKEY` of `gpui-proto/src/updater.rs` (already set).
3. Register the private key and its password in the repository's Secrets.
   - `TAURI_SIGNING_PRIVATE_KEY`: the contents of `clp.key`
   - `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`: the key's password

**If you lose the private key and its password, already installed copies of clp can no longer be updated.** Back them up somewhere safe. Never put the private key in the repository.

### Publishing a version

1. Raise `version` in `gpui-proto/Cargo.toml` (CI stops if it doesn't match the tag).
2. Commit and push.
3. Create the tag and push it.

```sh
git tag v0.2.2
git push origin v0.2.2
```

### The safety filter's image model

The image model is not bundled with the app; it is stored in the release `models-v1` (a pre-release, never marked Latest). The app downloads it from `MODEL_URL` in `safety.rs` and verifies it with `MODEL_SHA256`. To swap the model, publish it under a new tag (such as `models-v2`) and update both constants. Never overwrite files under an existing tag (older app versions would fail verification).

## Documentation layout

| Where | What |
|---|---|
| `README.md` / `README.en.md` | Overview, install, entry point to the docs (Japanese / English) |
| `guide/<language>/` | The guides (install, usage, settings, troubleshooting, developers) |
| `docs/` | The website (GitHub Pages). Its text is in `docs/lang.js` |
| `docs/assets/` | The README banner images and their source `hero.html` |

To translate the guides into another language, copy `guide/en/` (or `guide/ja/`) to `guide/<language code>/`, add `README.<language code>.md`, and update the language links at the top of each README.
