# Usage

[← Back to README](../../README.en.md)

- [Basic flow](#basic-flow)
- [Keys](#keys)
- [Search](#search)
- [Image history](#image-history)
- [Invisible characters in the preview](#invisible-characters-in-the-preview)
- [What is not recorded](#what-is-not-recorded)
- [Snippets](#snippets)

## Basic flow

1. Start clp. It stays in the system tray (the menu bar on macOS).
2. Press **`Ctrl+Alt+V`** (`⌃⌥V` on macOS; configurable) to open the window.
3. Select an item and press **`Enter`**. clp pastes into the app you were just using and closes.

The tray icon opens the window on left click. A right click shows the menu: "Show / Pause recording / Open snippets.toml / Settings… / Quit".

## Keys

| Action | Windows | macOS |
|---|---|---|
| Open (default, configurable) | `Ctrl+Alt+V` | `⌃⌥V` |
| Move selection | `↑` `↓` / `Ctrl+J` `Ctrl+K` | `↑` `↓` / `⌃J` `⌃K` |
| Paste and close (disabled while composing with an IME) | `Enter` | `↩` |
| Switch tabs (History → Images → Snippets) | `Tab` | `Tab` |
| Paste with leading/trailing whitespace removed | `Shift+Enter` | `⇧↩` |
| Paste on one line (line breaks removed) | `Ctrl+Enter` | `⌃↩` |
| Paste in upper / lower case | `Ctrl+Shift+U` / `Ctrl+Shift+L` | `⌃⇧U` / `⌃⇧L` |
| Quick paste of item 1–10 (`0` is the 10th) | `Alt+digit` | `⌥digit` |
| Quick paste in the Snippets tab when the search box is empty | a digit key alone | a digit key alone |
| Toggle pin (History, Images) | `Ctrl+P` | `⌃P` |
| Delete a history item or image (`Delete` only when the search box is empty) | `Ctrl+D` / `Delete` | `⌃D` / `⌦` |
| Open `snippets.toml` (Snippets tab) | `Ctrl+E` | `⌃E` |
| Clear the search box → press again to close | `Esc` | `Esc` |

The macOS modifier symbols are `⌃` = Control, `⌥` = Option, `⇧` = Shift, `⌘` = Command.
The on-screen labels also switch automatically to match the OS.

**Every in-window key in the table can be changed in Settings → "Keys"** (you can assign several keys to one action).
To avoid clashing with typing, keys other than `Enter` `Tab` `Esc` `Delete` `↑↓` `F1`–`F12` must be combined with `Ctrl`/`Alt` (`⌃`/`⌥`/`⌘` on macOS).
You can also change the modifier for quick paste (default `Alt` / `⌥`) and whether a digit key alone pastes in the Snippets tab.

## Search

Space-separated AND search. Differences in full-width/half-width, upper/lower case and hiragana/katakana are ignored.

On Windows you can mix the following filters with words (not available on macOS yet).

| Syntax | Meaning | Example |
|---|---|---|
| `app:name` | Copied from that app (part of the name is enough; several are OR-ed) | `app:chrome` |
| `type:kind` | Kind of content: `url` `mail` `num` `path` | `type:url` |
| `date:day` | `today` `yesterday` `7d` (last 7 days) `2026-12-01` (that day) | `date:7d invoice` |
| `re:pattern` | Regular expression. Everything after `re:` is the pattern | `app:code re:^\d{3}-\d{4}$` |

- For long text whose match is far from the start, the list shows the text around the match. The preview highlights the matched words and scrolls so that a distant match is visible.
- `app:` only works for items copied after this feature was added (the source of older items is unknown).
- Regular expressions run against the text after normalizing full-width/half-width, case and hiragana/katakana. An invalid pattern matches nothing.
- Unknown kinds or dates (such as `type:xyz`) are searched as ordinary words.

## Image history

Screenshots and copied images are kept in the history too. Press `Tab` to switch to the "Images" tab: a list with thumbnails is on the left and a large preview on the right. `Enter` pastes the image as an image.

- **Search by text inside images**: clp reads the text in copied images with the OCR built into the OS, so you can find an image with the words you type in the search box. The list shows the beginning of the recognized text, and the full recognized text appears under the preview. `Shift+Enter` pastes the **recognized text** instead of the image (the other formatted pastes such as `Ctrl+Enter` work the same way). Recognition runs gradually in the background and also covers images saved earlier. On Windows it reads the OCR-capable languages you have installed (Settings → Time & language → Language & region); on macOS it reads Japanese, English and others (Japanese needs macOS 13 or later). You can turn it off under Settings → "History".
- Pinning and deleting work the same as for text.
- The maximum number of images can be changed in Settings → "History" (default 100; 0 means images are not recorded).
- Images over 30 million pixels, or over 24 MB as PNG, are not recorded.
- Images are not included in the settings export.

## Invisible characters in the preview

The preview shows line breaks (`↵`), tabs (`→`), trailing spaces (`·`), full-width spaces (`□`), zero-width characters and control characters as symbols, so you can notice the "invisible extras" in copied text.

## What is not recorded

- **Excluded apps**: in Settings → "History", register an executable name (an app name or Bundle ID on macOS) and copies from that app are not recorded. Apps you copied from recently are suggested.
- **Pausing**: toggle it from the tray menu (it resets when you restart).
- Copies carrying the "do not record" flag that **password managers** and similar apps set are not recorded either.
- **Sensitive data** (Windows): text that looks like a card number (13–19 digits that pass the checksum; numbers inside sentences are ignored), a private key (`-----BEGIN … PRIVATE KEY-----`) or an access token (GitHub, AWS, Slack, Google, Anthropic, OpenAI, Stripe, GitLab, npm formats, or a JWT) is not recorded. This is on by default and can be turned off in Settings → "History". It is not perfect, so use "Excluded apps" for other secrets.
- The **[safety filter](settings.md#safety-filter)** can also keep inappropriate text and images out of the history.

## Snippets

On the "Snippets" page of the settings screen you can add, edit, reorder, duplicate and delete snippets (saved automatically, up to 30).
You can also edit `snippets.toml` in the data folder directly.

```toml
[[snippet]]
title = "Greeting"
body = "Thank you for your continued support."

[[snippet]]
title = "Signature"
body = """
--
Your Name
"""
```

Variables you can use in the body:

| Variable | Expands to |
|---|---|
| `{date}` | `2026-11-21` |
| `{time}` | `14:05` |
| `{datetime}` | `2026-11-21 14:05` |
| `{clipboard}` | The clipboard contents at the time of pasting |
