<p align="center">
  <img src="docs/assets/hero-en.png" alt="clp — Light and fast clipboard history tool" width="860">
</p>

<p align="center">
  <a href="https://github.com/equinox79/clp/releases/latest"><img src="https://img.shields.io/github/v/release/equinox79/clp?label=release" alt="Latest release"></a>
  <img src="https://img.shields.io/badge/platform-Windows%20%7C%20macOS-blue" alt="Windows | macOS">
  <a href="LICENSE"><img src="https://img.shields.io/github/license/equinox79/clp" alt="MIT License"></a>
</p>

<p align="center">
  <a href="https://github.com/equinox79/clp/releases/latest"><b>Download</b></a> ·
  <a href="https://equinox79.github.io/clp/">Website (with a live demo)</a> ·
  <a href="guide/ja/usage.md">Usage (Japanese)</a>
</p>

<p align="center"><a href="README.md">日本語</a> · <b>English</b></p>

# clp

A light and fast clipboard history tool for text and images (Windows / macOS).
It records what you copy, opens with a hotkey so you can search the history, and pastes your choice straight back into the app you were using.

## Features

- **Open fast, paste fast** — `Ctrl+Alt+V` (`⌃⌥V` on macOS) opens the window, `Enter` pastes into the previous app. `Alt+digit` pastes one of the top 10 items instantly.
- **Search that handles Japanese** — Space-separated AND search. Ignores full-width/half-width, upper/lower case and hiragana/katakana.
- **Search filters** (Windows) — Combine words with `app:chrome` `type:url` `date:7d` `re:regex`. The list shows the text around the match, and the preview highlights it.
- **Image history** — Screenshots and copied images are recorded too. Pick from a thumbnail list with a large preview.
- **Search text inside images** (Windows) — Reads text in images with the built-in Windows OCR so you can find an image by what it says. `Shift+Enter` pastes the recognized text.
- **Snippets** — Up to 30, with variables such as `{date}` and `{clipboard}`.
- **Paste with formatting** — Trim whitespace, join into one line, upper/lower case.
- **See invisible characters** — The preview marks line breaks, tabs, trailing spaces, full-width spaces and more.
- **Keep out what you don't want kept** — Per-app exclusions, a pause switch, honoring password managers' "do not record" flag, automatic exclusion of card numbers, private keys and access tokens (Windows), and an optional [safety filter](guide/ja/settings.md#安全フィルター) (Japanese guide).
- **Make it yours** — 10 themes (7 light, 3 dark), frosted glass, remappable keys, 8 languages (more can be added).
- **Light, and entirely local** — Written in Rust with [GPUI](https://www.gpui.rs/) (a GPU-drawn UI), no WebView, on both Windows and macOS. History is stored in a local SQLite database and never sent anywhere. In-app updates are supported.

You can try it in your browser on the [website demo](https://equinox79.github.io/clp/).

## Install

Download the latest version from [Releases](https://github.com/equinox79/clp/releases/latest).

| OS | File |
|---|---|
| Windows | `clp_x.y.z_x64-setup.exe` (installer, no admin rights needed) or `clp.exe` (portable) |
| macOS (Apple Silicon) | `clp_x.y.z_aarch64.dmg` |

- If Windows SmartScreen warns you, choose "More info" → "Run anyway".
- On macOS, right-click → Open on first launch, then allow clp under "Privacy & Security → Accessibility".

See [Install and update](guide/ja/install.md) (Japanese) for details.

## Usage

1. Start clp. It stays in the system tray (the menu bar on macOS).
2. Press `Ctrl+Alt+V` (`⌃⌥V` on macOS) to open the window.
3. Type to filter, press `Enter` to paste. `Tab` switches between History → Images → Snippets.

## Documentation

The guides are currently available in Japanese only.

| | |
|---|---|
| [Install and update](guide/ja/install.md) | Installing on Windows / macOS, in-app updates, uninstalling |
| [Usage](guide/ja/usage.md) | All keys, search syntax, image history, snippets and variables |
| [Settings and data](guide/ja/settings.md) | Settings, safety filter, backup, adding languages, data location, privacy |
| [Troubleshooting](guide/ja/troubleshooting.md) | macOS refuses to open, paste doesn't work, warnings |
| [For developers](guide/ja/development.md) | Building, code layout, tests, release process |

## Contributing

Both the Windows and macOS versions are written in Rust + GPUI (`gpui-proto/`). Only a few parts differ per OS: hotkey, window placement, pasting (`win.rs` / `mac.rs`).

```powershell
cd gpui-proto
cargo run --release
```

Build requirements, code layout and the release flow are in the [developer guide](guide/ja/development.md). Bug reports and requests are welcome on [Issues](https://github.com/equinox79/clp/issues).

## License

[MIT License](LICENSE)

The safety filter's word list is [LDNOOBW](https://github.com/LDNOOBW/List-of-Dirty-Naughty-Obscene-and-Otherwise-Bad-Words) (CC BY 4.0), and its image model is [Marqo's image classification model](https://huggingface.co/Marqo/nsfw-image-detection-384) (Apache-2.0).
