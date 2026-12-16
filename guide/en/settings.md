# Settings and data

[← Back to README](../../README.en.md)

- [Settings screen](#settings-screen)
- [Safety filter](#safety-filter)
- [Settings backup](#settings-backup-export--import)
- [Languages](#languages)
- [Where data is stored](#where-data-is-stored)
- [Privacy](#privacy)

## Settings screen

Open it from "Settings…" in the tray menu.

- **General**: hotkey, window position (screen center / mouse position / near the text cursor), whether to close when focus is lost, start at login, language
- **Appearance**: theme (auto, 7 light, 3 dark), font size (small, standard, large, extra large), window shadow (macOS only; on by default), frosted glass (blurs what is behind the window; macOS: vibrancy / Windows: Acrylic) and its opacity (0–80%, default 25%)
- **Keys**: assignment of in-window keys ([Keys](usage.md#keys))
- **Snippets**: the editor
- **History**: maximum number of items (default 3000), maximum size of one item (default 1024 KB), maximum number of images (default 100; 0 means none), excluded apps, search tips, reading text in images (OCR, Windows), excluding sensitive data (Windows), the safety filter, and deleting all history (pinned items are kept)
- **About**: version, checking for updates, settings export / import

"Near the text cursor" falls back to the mouse position in apps that don't expose the cursor position (Chrome, VS Code and so on).

## Safety filter

A feature that keeps inappropriate text and images out of the history. It is **off by default**; turn it on in Settings → "History". All checks happen on this device, and nothing is sent anywhere.

- **Text**: text that matches the bundled word list is not recorded. Words made only of letters and digits match only as whole words (`ass` does not match `class`). To add words, use "Edit extra words…" in settings and write one word per line in `safety_words.txt`.
- **Images**: checked with a small classification model (about 23 MB). The model is not bundled; you download it with a button in settings (until you do, images are not recorded while the filter is on).
- "Clean up current history" deletes matching items from the history you already saved (except pinned ones).
- The checks are not perfect. They can miss things and can wrongly exclude harmless ones.

The word list is [LDNOOBW](https://github.com/LDNOOBW/List-of-Dirty-Naughty-Obscene-and-Otherwise-Bad-Words) (CC BY 4.0, [`src-tauri/safety/LICENSE-LDNOOBW.txt`](../../src-tauri/safety/LICENSE-LDNOOBW.txt)), and the image model is [Marqo's image classification model](https://huggingface.co/Marqo/nsfw-image-detection-384) (Apache-2.0) converted to ONNX.

## Settings backup (export / import)

From "About" in the settings screen you can write the hotkey, theme, window position, history limits and snippets into a single JSON file (`clp-settings.json`) and load it on another PC. The contents of your history are not included, since they may contain secrets.

## Languages

Choose the display language in Settings → "General" → "Language" (the default follows the OS). Bundled: English / 日本語 / 简体中文 / 繁體中文 / 한국어 / Español / Français / Deutsch.

You can add a language. Create a `locales` folder in the data folder and put `<language code>.json` (for example `pt-BR.json`) in it; it then appears in the language list.

- The format is JSON of the form `{ "key": "text" }`. Use [`src/locales/en.json`](../../src/locales/en.json) as a model for the keys and their meaning.
- If you write `"_name": "Português"` at the top, the list shows that name.
- Keys you don't translate are shown in English. A file with the same code as a bundled language overrides that language's text.
- Placeholders such as `{n}` `{v}` `{e}` inside the text are replaced at runtime, so leave them as they are.
- After you change the setting, everything, including the tray menu, switches immediately.

You can add languages to the website (`docs/`) in the same way in [`docs/lang.js`](../../docs/lang.js).

## Where data is stored

- Windows: `%APPDATA%\clp\`
- macOS: `~/Library/Application Support/clp/`

| File | Contents |
|---|---|
| `history.db` | History (SQLite) |
| `snippets.toml` | Snippets |
| `config.toml` | Settings |
| `locales/` | Language files you added (if you made any) |
| `safety_words.txt` | Extra words for the safety filter (if you made it) |
| `models/` | The safety filter's image model (if you downloaded it) |

## Privacy

- Copies carrying the "do not record" flag set by password managers and similar apps are not saved.
- History is stored in **plain text** in `history.db`. If you copied something confidential, delete it from the window or the settings screen.
- clp makes no network connections except the update check (which you can turn off in settings) and the download of the safety filter's image model (only when you press the button). The contents of your history are never sent anywhere.
