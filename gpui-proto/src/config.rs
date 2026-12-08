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

/// 保存形式 → 表示用（Windows: "Ctrl+J" / "↓" / "Esc"）
pub fn label(combo: &str) -> String {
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
        assert_eq!(label("Ctrl+ArrowDown"), "Ctrl+↓");
    }
}
