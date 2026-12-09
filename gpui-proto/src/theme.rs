//! 配色。src/themes.js と同じ値。"auto" は OS のライト/ダークに従う
use gpui::{Rgba, rgb};

#[derive(Clone, Copy)]
pub struct Theme {
    pub bg: u32,
    pub fg: u32,
    pub sub: u32,
    pub line: u32,
    pub sel: u32,
    pub mark: u32,
    pub accent: u32,
    pub accent_fg: u32,
}

const LIGHT: Theme = Theme { bg: 0xfbfbfc, fg: 0x1d1d1f, sub: 0x6e6e73, line: 0xe2e2e6, sel: 0xe6efff, mark: 0xffe58a, accent: 0x2f6df6, accent_fg: 0xffffff };
const DARK: Theme = Theme { bg: 0x232326, fg: 0xececee, sub: 0xb4b4bd, line: 0x38383d, sel: 0x2f3d5c, mark: 0x6b5a12, accent: 0x6c9bff, accent_fg: 0x10131a };

/// 設定画面に並べる順（src/themes.js と同じ）
pub const IDS: &[&str] =
    &["auto", "light", "dark", "nord", "solarized-light", "dracula", "mint", "sky", "lavender", "paper", "sakura"];

pub fn get(id: &str, os_dark: bool) -> Theme {
    match id {
        "light" => LIGHT,
        "dark" => DARK,
        "nord" => Theme { bg: 0x2e3440, fg: 0xeceff4, sub: 0xaab5cc, line: 0x3b4252, sel: 0x434c5e, mark: 0x5e5a3a, accent: 0x88c0d0, accent_fg: 0x2e3440 },
        "solarized-light" => Theme { bg: 0xfdf6e3, fg: 0x586e75, sub: 0x93a1a1, line: 0xeee8d5, sel: 0xeee8d5, mark: 0xf2dc8a, accent: 0x268bd2, accent_fg: 0xffffff },
        "dracula" => Theme { bg: 0x282a36, fg: 0xf8f8f2, sub: 0xaeb2d0, line: 0x44475a, sel: 0x44475a, mark: 0x6b5a2a, accent: 0xbd93f9, accent_fg: 0x282a36 },
        "mint" => Theme { bg: 0xf4fbf7, fg: 0x1f3a2e, sub: 0x6f9382, line: 0xd5ebe0, sel: 0xd9f3e6, mark: 0xc8efa8, accent: 0x2fa36b, accent_fg: 0xffffff },
        "sky" => Theme { bg: 0xf3f9fe, fg: 0x1c3447, sub: 0x6f90a8, line: 0xd6e7f4, sel: 0xdcecfa, mark: 0xffe9a8, accent: 0x1e88e5, accent_fg: 0xffffff },
        "lavender" => Theme { bg: 0xf8f6fe, fg: 0x33294d, sub: 0x8b80ab, line: 0xe4def4, sel: 0xe9e2fb, mark: 0xf6dcff, accent: 0x7c5cd6, accent_fg: 0xffffff },
        "paper" => Theme { bg: 0xfaf5ea, fg: 0x3b3226, sub: 0x9a8c78, line: 0xe9dfc9, sel: 0xf0e4c8, mark: 0xffdf8a, accent: 0xb5651d, accent_fg: 0xffffff },
        "sakura" => Theme { bg: 0xfff7f9, fg: 0x4a2f3a, sub: 0xa07a8a, line: 0xf3dbe3, sel: 0xffe3ec, mark: 0xffd0dc, accent: 0xe5588a, accent_fg: 0xffffff },
        _ => if os_dark { DARK } else { LIGHT },
    }
}

/// 不透明度 a（0〜1）を掛けた色。すりガラスのとき背景を透かすのに使う
pub fn alpha(c: u32, a: f32) -> Rgba {
    let mut x = rgb(c);
    x.a = a;
    x
}

/// 画面の文字の書体（macOS はシステムの書体。日本語は OS が補う）
pub const UI_FONT: &str = if cfg!(target_os = "macos") { ".SystemUIFont" } else { "Yu Gothic UI" };
/// 等幅の書体（プレビューなど）
pub const MONO_FONT: &str = if cfg!(target_os = "macos") { "Menlo" } else { "Cascadia Mono" };
