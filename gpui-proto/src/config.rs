//! 設定（config.toml）。形式は src-tauri/src/lib.rs の Config / Keys と同じなので、そのまま読める。
use serde::{Deserialize, Serialize};
use std::path::Path;

/// 窓内のキーバインド。各要素は "Ctrl+J" "ArrowDown" "Escape" のような保存形式
#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Keys {
    pub next: Vec<String>,
    pub prev: Vec<String>,
    pub choose: Vec<String>,
    pub switch_tab: Vec<String>,
    pub pin: Vec<String>,
    pub delete: Vec<String>,
    pub edit_snippets: Vec<String>,
    pub close: Vec<String>,
    pub paste_trim: Vec<String>,
    pub paste_oneline: Vec<String>,
    pub paste_upper: Vec<String>,
    pub paste_lower: Vec<String>,
    /// 「上から1〜10番目を即貼り付け」の修飾キー（Ctrl / Alt / Shift / Super）
    pub quick_mod: String,
    /// 定型文タブで検索欄が空のとき、数字キー単体で即貼り付けする
    pub bare_digits: bool,
}

fn v(a: &[&str]) -> Vec<String> {
    a.iter().map(|s| s.to_string()).collect()
}

impl Default for Keys {
    fn default() -> Self {
        Keys {
            next: v(&["ArrowDown", "Ctrl+J"]),
            prev: v(&["ArrowUp", "Ctrl+K"]),
            choose: v(&["Enter"]),
            switch_tab: v(&["Tab"]),
            pin: v(&["Ctrl+P"]),
            delete: v(&["Ctrl+D", "Delete"]),
            edit_snippets: v(&["Ctrl+E"]),
            close: v(&["Escape"]),
            paste_trim: v(&["Shift+Enter"]),
            paste_oneline: v(&["Ctrl+Enter"]),
            paste_upper: v(&["Ctrl+Shift+U"]),
            paste_lower: v(&["Ctrl+Shift+L"]),
            quick_mod: "Alt".into(),
            bare_digits: true,
        }
    }
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Config {
    pub hotkey: String,
    pub max_items: usize,
    pub theme: String,
    pub position: String,
    pub max_kb: usize,
    pub max_images: usize,
    pub safety: bool,
    /// カード番号・秘密鍵・トークンに見える文字を記録しない
    pub secret_filter: bool,
    /// 画像の文字を読み取って検索できるようにする（Windows 標準の OCR。画像は端末の外に出ない）
    pub ocr: bool,
    pub check_updates: bool,
    pub close_on_blur: bool,
    pub font_size: usize,
    pub shadow: bool,
    pub glass: bool,
    pub glass_transparency: usize,
    pub exclude_apps: Vec<String>,
    pub language: String,
    pub keys: Keys,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            hotkey: "Ctrl+Alt+V".into(),
            max_items: 3000,
            theme: "auto".into(),
            position: "center".into(),
            max_kb: 1024,
            max_images: 100,
            safety: false,
            secret_filter: true,
            ocr: true,
            check_updates: true,
            close_on_blur: true,
            font_size: 14,
            shadow: cfg!(target_os = "macos"),
            glass: false,
            glass_transparency: 25,
            exclude_apps: Vec::new(),
            language: "auto".into(),
            keys: Keys::default(),
        }
    }
}

impl Config {
    pub fn load(dir: &Path) -> Config {
        std::fs::read_to_string(dir.join("config.toml"))
            .ok()
            .and_then(|s| toml::from_str(&s).ok())
            .unwrap_or_default()
    }
}

/// 保存形式のキー名 → GPUI のキー名
fn gpui_key(k: &str) -> Option<String> {
    let s = match k {
        "ArrowUp" | "Up" => "up",
        "ArrowDown" | "Down" => "down",
        "ArrowLeft" | "Left" => "left",
        "ArrowRight" | "Right" => "right",
        "Enter" => "enter",
        "Tab" => "tab",
        "Escape" => "escape",
        "Backspace" => "backspace",
        "Delete" => "delete",
        "Insert" => "insert",
        "Home" => "home",
        "End" => "end",
        "PageUp" => "pageup",
        "PageDown" => "pagedown",
        "Space" => "space",
        "Backquote" => "`",
        "Minus" => "-",
        "Equal" => "=",
        "Comma" => ",",
        "Period" => ".",
        "Slash" => "/",
        "Semicolon" => ";",
        "Quote" => "'",
        "BracketLeft" => "[",
        "BracketRight" => "]",
        "Backslash" => "\\",
        _ => {
            let l = k.to_lowercase();
            let ok = (l.len() == 1 && l.chars().all(|c| c.is_ascii_alphanumeric()))
                || (l.starts_with('f') && l[1..].parse::<u8>().is_ok_and(|n| (1..=12).contains(&n)));
            return ok.then_some(l);
        }
    };
    Some(s.into())
}

/// "Ctrl+Shift+U" → "ctrl-shift-u"（GPUI の KeyBinding 用）。変換できなければ None
pub fn to_keystroke(combo: &str) -> Option<String> {
    let parts: Vec<&str> = combo.split('+').collect();
    let (key, mods) = parts.split_last()?;
    let mut out = String::new();
    for m in mods {
        out.push_str(match *m {
            "Ctrl" => "ctrl-",
            "Alt" => "alt-",
            "Shift" => "shift-",
            "Super" => if cfg!(target_os = "macos") { "cmd-" } else { "win-" },
            _ => return None,
        });
    }
    out.push_str(&gpui_key(key)?);
    Some(out)
}

/// 名前付きのキー（保存形式）。GPUI のキー名からの逆引きに使う
const NAMED: &[&str] = &[
    "ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight", "Enter", "Tab", "Escape", "Backspace", "Delete", "Insert",
    "Home", "End", "PageUp", "PageDown", "Space", "Backquote", "Minus", "Equal", "Comma", "Period", "Slash",
    "Semicolon", "Quote", "BracketLeft", "BracketRight", "Backslash",
];

/// GPUI のキー名（"a" "f5" "down"）→ 保存形式（"A" "F5" "ArrowDown"）。対応外は None
pub fn from_gpui_key(k: &str) -> Option<String> {
    if let Some(n) = NAMED.iter().find(|n| gpui_key(n).as_deref() == Some(k)) {
        return Some(n.to_string());
    }
    let ok = gpui_key(k)?;
    Some(if ok.starts_with('f') && ok.len() > 1 { ok.to_uppercase() } else { ok.to_ascii_uppercase() })
}

/// 押されたキー → 保存形式 "Ctrl+Shift+K"
pub fn combo(m: &gpui::Modifiers, key: &str) -> String {
    let mut p: Vec<&str> = vec![];
    if m.control {
        p.push("Ctrl");
    }
    if m.alt {
        p.push("Alt");
    }
    if m.shift {
        p.push("Shift");
    }
    if m.platform {
        p.push("Super");
    }
    p.push(key);
    p.join("+")
}

/// 修飾キーなしで割り当てられるキー（文字入力と衝突しないもの）
pub fn plain_ok(key: &str) -> bool {
    matches!(key, "Enter" | "Tab" | "Escape" | "Delete" | "PageUp" | "PageDown" | "ArrowUp" | "ArrowDown")
        || (key.starts_with('F') && key[1..].parse::<u8>().is_ok_and(|n| (1..=12).contains(&n)))
}

/// 保存形式 → 表示用（Windows: "Ctrl+J" / "↓" / "Esc"、macOS: "⌃J" / "↓" / "Esc"。src/platform.js と同じ表記）
pub fn label(combo: &str) -> String {
    if cfg!(target_os = "macos") {
        return combo
            .split('+')
            .map(|p| match p {
                "Ctrl" => "⌃",
                "Alt" => "⌥",
                "Shift" => "⇧",
                "Super" => "⌘",
                "ArrowUp" => "↑",
                "ArrowDown" => "↓",
                "ArrowLeft" => "←",
                "ArrowRight" => "→",
                "Enter" => "↩",
                "Tab" => "⇥",
                "Backspace" => "⌫",
                "Delete" => "⌦",
                "Escape" => "Esc",
                "PageUp" => "PgUp",
                "PageDown" => "PgDn",
                x => x,
            })
            .collect();
    }
    combo
        .split('+')
        .map(|p| match p {
            "ArrowUp" => "↑",
            "ArrowDown" => "↓",
            "ArrowLeft" => "←",
            "ArrowRight" => "→",
            "Escape" => "Esc",
            "Super" => "Win",
            "PageUp" => "PgUp",
            "PageDown" => "PgDn",
            x => x,
        })
        .collect::<Vec<_>>()
        .join("+")
}

/// 修飾キーの総称（メッセージ用。src/platform.js の modsHelp と同じ）。no_shift なら Shift を除く
pub fn mods_help(no_shift: bool) -> &'static str {
    match (cfg!(target_os = "macos"), no_shift) {
        (true, true) => "⌃ / ⌥ / ⌘",
        (true, false) => "⌃ / ⌥ / ⇧ / ⌘",
        (false, true) => "Ctrl / Alt",
        (false, false) => "Ctrl / Alt / Shift",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keystrokes() {
        assert_eq!(to_keystroke("Ctrl+Shift+U").as_deref(), Some("ctrl-shift-u"));
        assert_eq!(to_keystroke("ArrowDown").as_deref(), Some("down"));
        assert_eq!(to_keystroke("Shift+Enter").as_deref(), Some("shift-enter"));
        assert_eq!(to_keystroke("F5").as_deref(), Some("f5"));
        assert_eq!(to_keystroke("Ctrl+Bogus"), None);
        if cfg!(target_os = "macos") {
            assert_eq!(label("Ctrl+ArrowDown"), "⌃↓");
            assert_eq!(label("Ctrl+Alt+Shift+Super+V"), "⌃⌥⇧⌘V");
        } else {
            assert_eq!(label("Ctrl+ArrowDown"), "Ctrl+↓");
        }
        assert_eq!(from_gpui_key("down").as_deref(), Some("ArrowDown"));
        assert_eq!(from_gpui_key("k").as_deref(), Some("K"));
        assert_eq!(from_gpui_key("f5").as_deref(), Some("F5"));
        assert_eq!(from_gpui_key("enter").as_deref(), Some("Enter"));
        assert_eq!(from_gpui_key("shift"), None);
    }
}
