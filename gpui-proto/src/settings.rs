//! 設定画面。src/settings.html の GPUI 版。変更はその場で config.toml に保存し、すぐ反映する。
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui::{
    App, Bounds, ClickEvent, Context, Div, ElementId, Entity, FocusHandle, Focusable, FontWeight,
    KeyDownEvent, PathPromptOptions, PromptLevel, SharedString, Stateful, TitlebarOptions, Window,
    WindowAppearance, WindowBounds, WindowHandle, WindowKind, WindowOptions, div, prelude::*, px, rgb, size,
};
use serde::{Deserialize, Serialize};

use crate::config::{self, Config, Keys};
use crate::text_area::TextArea;
use crate::text_input::{InputEvent, TextInput};
use crate::theme::{self, Theme};
use crate::{Shared, SnipDto, clip, i18n, safety, snippets, updater, os};

/// 開いている設定窓
struct SettingsWin(WindowHandle<Settings>);
impl gpui::Global for SettingsWin {}

/// 設定窓を開く（開いていれば前に出す）。page を渡すとそのページを出す（情報ページなら更新も確認する）
pub fn open(sh: Arc<Shared>, page: Option<Page>, cx: &mut App) {
    // macOS: メニューバー常駐のアプリは、明示しないと窓が前に出ない
    #[cfg(target_os = "macos")]
    cx.activate(true);
    let go = move |this: &mut Settings, cx: &mut Context<Settings>| {
        if let Some(p) = page {
            this.set_page(p, cx);
            if p == Page::About {
                this.check_update(cx);
            }
        }
    };
    if let Some(h) = cx.try_global::<SettingsWin>().map(|w| w.0)
        && h
            .update(cx, |this, window, cx| {
                go(this, cx);
                window.activate_window();
            })
            .is_ok()
    {
        return;
    }
    let bounds = Bounds::centered(None, size(px(920.), px(700.)), cx);
    let title: SharedString = sh.tr("set.title").into();
    let task = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions { title: Some(title), ..Default::default() }),
            kind: WindowKind::Normal,
            focus: true,
            show: true,
            window_min_size: Some(size(px(760.), px(520.))),
            ..Default::default()
        },
        move |window, cx| {
            cx.new(|cx| {
                let mut s = Settings::new(sh, window, cx);
                go(&mut s, cx);
                s
            })
        },
    );
    cx.spawn(async move |cx| {
        if let Ok(h) = task.await {
            let _ = cx.update(|cx| cx.set_global(SettingsWin(h)));
        }
    })
    .detach();
}

#[derive(Clone, Copy, PartialEq)]
pub enum Page {
    General,
    Look,
    Keys,
    Snip,
    Hist,
    About,
}

const PAGES: [(Page, &str, &str); 6] = [
    (Page::General, "⚙", "nav.general"),
    (Page::Look, "🎨", "nav.look"),
    (Page::Keys, "⌨", "nav.keys"),
    (Page::Snip, "📝", "nav.snip"),
    (Page::Hist, "🗂", "nav.hist"),
    (Page::About, "ℹ", "nav.about"),
];

/// 窓の中のキー（表示順）
const ACTIONS: [&str; 12] = [
    "next", "prev", "choose", "paste_trim", "paste_oneline", "paste_upper", "paste_lower", "switch_tab", "pin",
    "delete", "edit_snippets", "close",
];

fn keys_of<'a>(k: &'a mut Keys, act: &str) -> &'a mut Vec<String> {
    match act {
        "next" => &mut k.next,
        "prev" => &mut k.prev,
        "choose" => &mut k.choose,
        "paste_trim" => &mut k.paste_trim,
        "paste_oneline" => &mut k.paste_oneline,
        "paste_upper" => &mut k.paste_upper,
        "paste_lower" => &mut k.paste_lower,
        "switch_tab" => &mut k.switch_tab,
        "pin" => &mut k.pin,
        "delete" => &mut k.delete,
        "edit_snippets" => &mut k.edit_snippets,
        _ => &mut k.close,
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Capture {
    None,
    Hotkey,
    Action(&'static str),
}

pub struct Settings {
    sh: Arc<Shared>,
    page: Page,
    focus: FocusHandle,
    os_dark: bool,
    capture: Capture,
    /// 各欄のお知らせ（文言, エラーか）
    msg: HashMap<&'static str, (String, bool)>,
    max_items: Entity<TextInput>,
    max_kb: Entity<TextInput>,
    max_images: Entity<TextInput>,
    excl_add: Entity<TextInput>,
    langs: Vec<(String, String)>,
    autostart: bool,
    clear_armed: bool,
    count: usize,
    /// 実行中の作業（モデル取得・整理など）
    busy: bool,
    /// モデル取得の進み具合（済み, 全体）
    dl: Option<Arc<(AtomicU64, AtomicU64)>>,
    /// 定型文（編集中の一覧。変更のたびに snippets.toml へ保存）。Err は書式エラー
    snips: Result<Vec<SnipDto>, String>,
    snip_idx: usize,
    snip_title: Entity<TextInput>,
    snip_body: Entity<TextArea>,
    snip_del_armed: bool,
}

impl Settings {
    fn new(sh: Arc<Shared>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let c = sh.cfg().clone();
        let num = |v: usize, cx: &mut Context<Self>| cx.new(|cx| TextInput::new("", &v.to_string(), cx).form());
        let max_items = num(c.max_items, cx);
        let max_kb = num(c.max_kb, cx);
        let max_images = num(c.max_images, cx);
        for e in [&max_items, &max_kb, &max_images] {
            cx.subscribe(e, |this, _, ev, cx| {
                if let InputEvent::Changed = ev {
                    this.apply_limits(cx);
                }
            })
            .detach();
        }
        let excl_add = cx.new(|cx| TextInput::new("KeePass.exe", "", cx).form());
        cx.subscribe(&excl_add, |this, input, ev, cx| {
            if let InputEvent::Submitted = ev {
                let s = input.read(cx).text().to_string();
                this.add_exclude(&s, cx);
                input.update(cx, |i, cx| i.set_text("", cx));
            }
        })
        .detach();
        cx.observe_window_appearance(window, |this, window, cx| {
            this.os_dark = is_dark(window.appearance());
            cx.notify();
        })
        .detach();
        let snip_title = cx.new(|cx| TextInput::new(&sh.tr("snip.ph_title"), "", cx).form());
        cx.subscribe(&snip_title, |this, input, ev, cx| {
            if let InputEvent::Changed = ev {
                let s = input.read(cx).text().to_string();
                this.edit_snip(|d| d.title = s, cx);
            }
        })
        .detach();
        let snip_body = cx.new(|cx| TextArea::new(&sh.tr("snip.ph_body"), "", cx));
        cx.subscribe(&snip_body, |this, input, ev, cx| {
            if let InputEvent::Changed = ev {
                let s = input.read(cx).text().to_string();
                this.edit_snip(|d| d.body = s, cx);
            }
        })
        .detach();
        let mut langs = vec![("auto".to_string(), sh.tr("gen.lang_auto"))];
        langs.extend(i18n::list(&sh.dir));
        let count = sh.store.lock().unwrap().count();
        Self {
            page: Page::General,
            focus: cx.focus_handle(),
            os_dark: is_dark(window.appearance()),
            capture: Capture::None,
            msg: HashMap::new(),
            max_items,
            max_kb,
            max_images,
            excl_add,
            langs,
            autostart: os::autostart_enabled(),
            clear_armed: false,
            count,
            busy: false,
            dl: None,
            snips: Ok(vec![]),
            snip_idx: 0,
            snip_title,
            snip_body,
            snip_del_armed: false,
            sh,
        }
    }

    // ---------- 定型文 ----------

    /// snippets.toml から読み直す
    fn load_snips(&mut self, cx: &mut Context<Self>) {
        let r = {
            let mut s = self.sh.snips.lock().unwrap();
            s.reload_if_changed();
            s.dto()
        };
        self.snips = r;
        let n = self.snips.as_ref().map(|v| v.len()).unwrap_or(0);
        self.select_snip(self.snip_idx.min(n.saturating_sub(1)), cx);
    }

    fn select_snip(&mut self, i: usize, cx: &mut Context<Self>) {
        self.snip_idx = i;
        self.snip_del_armed = false;
        let cur = self.snips.as_ref().ok().and_then(|v| v.get(i).cloned());
        let (title, body) = cur.map(|s| (s.title, s.body)).unwrap_or_default();
        // 読み込みで出る Changed は、内容が同じなので edit_snip で無視される
        self.snip_title.update(cx, |t, cx| t.set_text(&title, cx));
        self.snip_body.update(cx, |t, cx| t.set_text(&body, cx));
        cx.notify();
    }

    /// 選択中の定型文を変えて保存する（内容が変わらなければ何もしない）
    fn edit_snip(&mut self, f: impl FnOnce(&mut SnipDto), cx: &mut Context<Self>) {
        let Ok(list) = self.snips.as_mut() else { return };
        let Some(s) = list.get_mut(self.snip_idx) else { return };
        let before = (s.title.clone(), s.body.clone());
        f(s);
        if before != (s.title.clone(), s.body.clone()) {
            self.save_snips(cx);
        }
    }

    fn save_snips(&mut self, cx: &mut Context<Self>) {
        let Ok(list) = self.snips.as_ref() else { return };
        let pairs = list.iter().map(|s| (s.title.clone(), s.body.clone())).collect();
        let r = self.sh.snips.lock().unwrap().save(pairs);
        let m = match r {
            Ok(()) => (self.sh.tr("snip.saved"), false),
            Err(e) => (self.sh.trv("snip.fail", &[("e", &e)]), true),
        };
        self.say("snip", m.0, m.1);
        cx.notify();
    }

    /// 一覧を変える操作（追加・移動・複製・削除）。f は新しい選択位置を返す
    fn change_snips(&mut self, f: impl FnOnce(&mut Vec<SnipDto>, usize) -> Option<usize>, cx: &mut Context<Self>) {
        let Ok(list) = self.snips.as_mut() else { return };
        if let Some(i) = f(list, self.snip_idx) {
            self.save_snips(cx);
            self.select_snip(i, cx);
        }
    }

    fn say(&mut self, slot: &'static str, s: impl Into<String>, err: bool) {
        self.msg.insert(slot, (s.into(), err));
    }

    fn set_page(&mut self, p: Page, cx: &mut Context<Self>) {
        self.page = p;
        self.capture = Capture::None;
        self.clear_armed = false;
        if p == Page::Hist {
            self.count = self.sh.store.lock().unwrap().count();
        }
        if p == Page::Snip {
            self.load_snips(cx);
        }
        cx.notify();
    }

    // ---------- 一般 ----------

    fn set_hotkey(&mut self, combo: String) {
        if os::set_hotkey(&combo) {
            self.sh.update_cfg(|c| c.hotkey = combo.clone());
            *self.sh.hotkey.lock().unwrap() = combo;
            self.say("hk", self.sh.tr("common.saved"), false);
        } else {
            self.say("hk", self.sh.trv("err.hotkey", &[("e", &config::label(&combo))]), true);
        }
    }

    fn set_language(&mut self, code: String, window: &mut Window, cx: &mut Context<Self>) {
        self.sh.update_cfg(|c| c.language = code);
        self.sh.reload_dict();
        self.langs[0].1 = self.sh.tr("gen.lang_auto");
        window.set_window_title(&self.sh.tr("set.title"));
        cx.refresh_windows();
    }

    // ---------- キー ----------

    fn on_key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.capture == Capture::None {
            return;
        }
        window.prevent_default();
        cx.stop_propagation();
        let ks = &e.keystroke;
        let m = &ks.modifiers;
        let Some(key) = config::from_gpui_key(&ks.key) else {
            if !matches!(ks.key.as_str(), "control" | "alt" | "shift" | "platform" | "function") {
                let slot = if self.capture == Capture::Hotkey { "hk" } else { "keys" };
                self.say(slot, self.sh.tr("gen.badkey"), true);
                cx.notify();
            }
            return;
        };
        let has_mod = m.control || m.alt || m.shift || m.platform;
        match self.capture {
            Capture::None => {}
            Capture::Hotkey => {
                if key == "Escape" && !has_mod {
                    self.capture = Capture::None;
                    self.msg.remove("hk");
                } else if !has_mod {
                    self.say("hk", self.sh.trv("gen.needmod", &[("mods", config::mods_help(false))]), true);
                } else {
                    let c = config::combo(m, &key);
                    if os::hotkey_supported(&c) {
                        self.capture = Capture::None;
                        self.set_hotkey(c);
                    } else {
                        self.say("hk", self.sh.tr("gen.badkey"), true);
                    }
                }
            }
            Capture::Action(act) => {
                if key == "Escape" && !has_mod && act != "close" {
                    self.capture = Capture::None;
                    self.msg.remove("keys");
                } else {
                    let c = config::combo(m, &key);
                    let real_mod = m.control || m.alt || m.platform;
                    let mut keys = self.sh.cfg().keys.clone();
                    if !real_mod && !config::plain_ok(&key) {
                        self.say("keys", self.sh.trv("keys.plain", &[("mods", config::mods_help(true))]), true);
                    } else if let Some(other) = ACTIONS.iter().find(|a| keys_of(&mut keys, a).contains(&c)) {
                        let action = self.sh.tr(&format!("act.{other}"));
                        self.say(
                            "keys",
                            self.sh.trv("keys.assigned", &[("key", &config::label(&c)), ("action", &action)]),
                            true,
                        );
                    } else {
                        keys_of(&mut keys, act).push(c);
                        self.capture = Capture::None;
                        self.save_keys(keys, cx);
                    }
                }
            }
        }
        cx.notify();
    }

    fn save_keys(&mut self, keys: Keys, cx: &mut Context<Self>) {
        self.sh.update_cfg(|c| c.keys = keys);
        crate::bind_all_keys(&self.sh, cx);
        self.say("keys", self.sh.tr("common.saved"), false);
    }

    fn remove_key(&mut self, act: &str, i: usize, cx: &mut Context<Self>) {
        let mut keys = self.sh.cfg().keys.clone();
        let list = keys_of(&mut keys, act);
        if matches!(act, "choose" | "close") && list.len() <= 1 {
            self.say("keys", self.sh.tr("keys.min1"), true);
        } else if i < list.len() {
            list.remove(i);
            self.capture = Capture::None;
            self.save_keys(keys, cx);
        }
        cx.notify();
    }

    // ---------- 履歴 ----------

    fn apply_limits(&mut self, cx: &mut Context<Self>) {
        let get = |e: &Entity<TextInput>, cx: &Context<Self>| e.read(cx).text().trim().parse::<usize>().ok();
        let mi = get(&self.max_items, cx).filter(|n| (50..=100_000).contains(n));
        let mk = get(&self.max_kb, cx).filter(|n| (1..=20_000).contains(n));
        let ni = get(&self.max_images, cx).filter(|n| *n <= 1000);
        let c = self.sh.cfg().clone();
        if mi == Some(c.max_items) && mk == Some(c.max_kb) && ni == Some(c.max_images) {
            return;
        }
        self.sh.update_cfg(|c| {
            c.max_items = mi.unwrap_or(c.max_items);
            c.max_kb = mk.unwrap_or(c.max_kb);
            c.max_images = ni.unwrap_or(c.max_images);
        });
        let c = self.sh.cfg().clone();
        {
            let mut s = self.sh.store.lock().unwrap();
            s.set_max(c.max_items);
            s.set_max_images(c.max_images);
        }
        if mi.is_some() && mk.is_some() && ni.is_some() {
            self.say("lim", self.sh.tr("common.saved"), false);
        }
        self.count = self.sh.store.lock().unwrap().count();
        cx.notify();
    }

    fn add_exclude(&mut self, s: &str, cx: &mut Context<Self>) {
        let s = s.trim().to_lowercase();
        if s.is_empty() || self.sh.cfg().exclude_apps.contains(&s) {
            return;
        }
        self.sh.update_cfg(|c| c.exclude_apps.push(s));
        self.say("excl", self.sh.tr("common.saved"), false);
        cx.notify();
    }

    fn remove_exclude(&mut self, i: usize, cx: &mut Context<Self>) {
        self.sh.update_cfg(|c| {
            if i < c.exclude_apps.len() {
                c.exclude_apps.remove(i);
            }
        });
        cx.notify();
    }

    fn set_safety(&mut self, on: bool, cx: &mut Context<Self>) {
        self.sh.update_cfg(|c| c.safety = on);
        let key = match (on, self.sh.safe.model_ready()) {
            (false, _) => "safety.off_msg",
            (true, true) => "safety.on_msg",
            (true, false) => "safety.on_nomodel",
        };
        self.say("safe", self.sh.tr(key), false);
        cx.notify();
    }

    /// 時間のかかる作業を別スレッドで行い、終わったら結果を slot に出す
    fn run_job(
        &mut self,
        slot: &'static str,
        job: impl FnOnce(Arc<Shared>) -> Result<String, String> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        if self.busy {
            return;
        }
        self.busy = true;
        let res: Arc<Mutex<Option<Result<String, String>>>> = Arc::new(Mutex::new(None));
        let (r2, sh) = (res.clone(), self.sh.clone());
        std::thread::spawn(move || {
            let out = job(sh);
            *r2.lock().unwrap() = Some(out);
        });
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(150)).await;
                let done = res.lock().unwrap().take();
                let alive = this
                    .update(cx, |this, cx| {
                        if let Some(out) = &done {
                            this.busy = false;
                            this.dl = None;
                            match out {
                                Ok(s) => this.say(slot, s.clone(), false),
                                Err(e) => this.say(slot, e.clone(), true),
                            }
                        }
                        cx.notify();
                    })
                    .is_ok();
                if done.is_some() || !alive {
                    break;
                }
            }
        })
        .detach();
    }

    fn download_model(&mut self, cx: &mut Context<Self>) {
        let prog = Arc::new((AtomicU64::new(0), AtomicU64::new(0)));
        let p2 = prog.clone();
        self.say("safe", "", false);
        self.run_job(
            "safe",
            move |sh| {
                sh.safe
                    .download(|d, t| {
                        p2.0.store(d, Ordering::Relaxed);
                        p2.1.store(t, Ordering::Relaxed);
                    })
                    .map(|_| sh.tr("safety.dl_done"))
                    .map_err(|e| sh.trv("safety.err_dl", &[("e", &e)]))
            },
            cx,
        );
        self.dl = Some(prog);
    }

    fn scan(&mut self, cx: &mut Context<Self>) {
        self.say("safe", self.sh.tr("safety.scanning"), false);
        self.run_job("safe", scan_history, cx);
    }

    fn clear_history(&mut self, cx: &mut Context<Self>) {
        if !self.clear_armed {
            self.clear_armed = true;
        } else {
            let n = self.sh.store.lock().unwrap().clear_unpinned();
            self.clear_armed = false;
            self.count = self.sh.store.lock().unwrap().count();
            self.say("clr", self.sh.trv("hist.cleared", &[("n", &n.to_string())]), false);
        }
        cx.notify();
    }

    // ---------- 情報 ----------

    fn check_update(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.say("upd", self.sh.tr("about.checking"), false);
        self.run_job(
            "upd",
            |sh| match updater::check() {
                Ok(Some(u)) => {
                    crate::tray::notify_update(&u.version);
                    let msg = sh.trv("about.has", &[("v", &u.version)]);
                    *sh.update.lock().unwrap() = Some(u);
                    Ok(msg)
                }
                Ok(None) => {
                    *sh.update.lock().unwrap() = None;
                    Ok(sh.tr("about.latest"))
                }
                Err(e) => Err(sh.trv("err.update_check", &[("e", &e)])),
            },
            cx,
        );
        cx.notify();
    }

    fn install_update(&mut self, cx: &mut Context<Self>) {
        let Some(u) = self.sh.update.lock().unwrap().clone() else { return };
        let prog = Arc::new((AtomicU64::new(0), AtomicU64::new(0)));
        let p2 = prog.clone();
        self.say("upd", self.sh.tr("about.updating"), false);
        self.run_job(
            "upd",
            move |sh| {
                // 成功するとインストーラーを起動してこのプロセスは終わる
                updater::install(&u, |d, t| {
                    p2.0.store(d, Ordering::Relaxed);
                    p2.1.store(t, Ordering::Relaxed);
                })
                .map(|_| String::new())
                .map_err(|e| sh.trv("err.update_install", &[("e", &e)]))
            },
            cx,
        );
        self.dl = Some(prog);
        cx.notify();
    }

    fn export(&mut self, cx: &mut Context<Self>) {
        let home = std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_else(|| self.sh.dir.clone());
        let rx = cx.prompt_for_new_path(&home, Some("clp-settings.json"));
        let sh = self.sh.clone();
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(path))) = rx.await else { return };
            let r = export_to(&sh, &path);
            let _ = this.update(cx, |this, cx| {
                match r {
                    Ok(()) => this.say("bk", sh.trv("about.saved_to", &[("p", &path.display().to_string())]), false),
                    Err(e) => this.say("bk", e, true),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ok = window.prompt(PromptLevel::Warning, &self.sh.tr("about.import_confirm"), None, &["OK", "Cancel"], cx);
        cx.spawn(async move |this, cx| {
            if ok.await != Ok(0) {
                return;
            }
            let opts = PathPromptOptions { files: true, directories: false, multiple: false, prompt: None };
            let Ok(rx) = this.update(cx, |_, cx| cx.prompt_for_paths(opts)) else { return };
            let Ok(Ok(Some(paths))) = rx.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            let _ = this.update(cx, |this, cx| {
                match import_from(&this.sh, &path) {
                    Ok(msg) => {
                        crate::bind_all_keys(&this.sh, cx);
                        let c = this.sh.cfg().clone();
                        for (e, v) in [(&this.max_items, c.max_items), (&this.max_kb, c.max_kb), (&this.max_images, c.max_images)] {
                            e.update(cx, |i, cx| i.set_text(&v.to_string(), cx));
                        }
                        this.say("bk", msg, false);
                    }
                    Err(e) => this.say("bk", e, true),
                }
                cx.notify();
            });
        })
        .detach();
    }

    // ---------- 描画 ----------

    fn theme(&self) -> Theme {
        theme::get(&self.sh.cfg().theme, self.os_dark)
    }

    fn msg_el(&self, slot: &str, t: &Theme) -> Option<Div> {
        let (s, err) = self.msg.get(slot)?;
        if s.is_empty() {
            return None;
        }
        Some(div().text_size(px(12.)).text_color(if *err { rgb(0xe5484d) } else { rgb(t.accent) }).child(s.clone()))
    }

    fn page_general(&mut self, t: &Theme, cx: &mut Context<Self>) -> Div {
        let sh = self.sh.clone();
        let c = sh.cfg().clone();
        let rec = self.capture == Capture::Hotkey;
        let hk_text = if rec { sh.tr("gen.press") } else { config::label(&c.hotkey) };
        let actual = sh.hotkey.lock().unwrap().clone();
        let hk = div()
            .id("hk")
            .w(px(260.))
            .px(px(10.))
            .py(px(6.))
            .rounded(px(6.))
            .border_1()
            .border_color(if rec { rgb(t.accent) } else { rgb(t.line) })
            .cursor_pointer()
            .child(hk_text)
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                this.capture = if this.capture == Capture::Hotkey { Capture::None } else { Capture::Hotkey };
                if this.capture == Capture::Hotkey {
                    this.say("hk", this.sh.tr("gen.press"), false);
                }
                window.focus(&this.focus, cx);
                cx.notify();
            }));
        let pos = |id: &'static str, icon: &str, key: &str| {
            let on = c.position == id;
            seg_btn(SharedString::from(id), format!("{icon} {}", sh.tr(key)), on, t).on_click(cx.listener(
                move |this, _: &ClickEvent, _, cx| {
                    this.sh.update_cfg(|c| c.position = id.into());
                    cx.notify();
                },
            ))
        };
        let langs = div().flex().flex_wrap().gap(px(6.)).children(self.langs.iter().map(|(code, name)| {
            let code2 = code.clone();
            seg_btn(SharedString::from(format!("lang-{code}")), name.clone(), c.language == *code, t).on_click(
                cx.listener(move |this, _: &ClickEvent, window, cx| this.set_language(code2.clone(), window, cx)),
            )
        }));
        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(h1(sh.tr("gen.title")))
            .child(
                card(t)
                    .child(h3(sh.tr("gen.hk_h")))
                    .child(p(t, sh.trv("gen.hk_p", &[("mods", config::mods_help(false))])))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(10.))
                            .child(hk)
                            .child(button("hkreset", sh.tr("gen.reset"), t).on_click(cx.listener(
                                |this, _: &ClickEvent, _, cx| {
                                    this.capture = Capture::None;
                                    this.set_hotkey("Ctrl+Alt+V".into());
                                    cx.notify();
                                },
                            ))),
                    )
                    .when(actual != c.hotkey, |d| {
                        d.child(p(t, format!("（いまは {} で呼び出しています）", config::label(&actual))))
                    })
                    .children(self.msg_el("hk", t)),
            )
            .child(
                card(t)
                    .child(h3(sh.tr("gen.pos_h")))
                    .child(p(t, sh.tr("gen.pos_p")))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap(px(6.))
                            .child(pos("center", "🖥", "gen.pos_center"))
                            .child(pos("mouse", "🖱", "gen.pos_mouse"))
                            .child(pos("caret", "⌨", "gen.pos_caret")),
                    ),
            )
            .child(card(t).child(switch_row(
                "auto",
                sh.tr("gen.auto_h"),
                sh.tr("gen.auto_p"),
                self.autostart,
                t,
                cx.listener(|this, _: &ClickEvent, _, cx| {
                    os::set_autostart(!this.autostart);
                    this.autostart = os::autostart_enabled();
                    cx.notify();
                }),
            )))
            .child(card(t).child(switch_row(
                "blur",
                sh.tr("gen.blur_h"),
                sh.tr("gen.blur_p"),
                c.close_on_blur,
                t,
                cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.sh.update_cfg(|c| c.close_on_blur = !c.close_on_blur);
                    cx.notify();
                }),
            )))
            .child(
                card(t)
                    .child(h3(sh.tr("gen.lang_h")))
                    .child(p(t, strip_tags(&sh.tr("gen.lang_p"))))
                    .child(langs)
                    .child(div().flex().flex_row().child(button("opendir2", sh.tr("about.open"), t).on_click(cx.listener(
                        |this, _: &ClickEvent, _, _| os::open_folder(&this.sh.dir.join("locales")),
                    )))),
            )
    }

    fn page_look(&mut self, t: &Theme, cx: &mut Context<Self>) -> Div {
        let sh = self.sh.clone();
        let c = sh.cfg().clone();
        let themes = div().flex().flex_wrap().gap(px(10.)).children(theme::IDS.iter().map(|&id| {
            let on = c.theme == id;
            let v = theme::get(id, self.os_dark);
            let sample = if id == "auto" {
                div()
                    .h(px(56.))
                    .flex()
                    .flex_row()
                    .child(div().flex_1().bg(rgb(0xfbfbfc)))
                    .child(div().flex_1().bg(rgb(0x232326)))
            } else {
                div()
                    .h(px(56.))
                    .p(px(6.))
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .bg(rgb(v.bg))
                    .text_color(rgb(v.fg))
                    .text_size(px(11.))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(4.))
                            .child(div().size(px(7.)).rounded_full().bg(rgb(v.accent)))
                            .child("clp"),
                    )
                    .child(div().px(px(4.)).rounded(px(3.)).bg(rgb(v.sel)).child(sh.tr("theme.sample")))
            };
            div()
                .id(SharedString::from(format!("th-{id}")))
                .w(px(128.))
                .flex()
                .flex_col()
                .rounded(px(8.))
                .overflow_hidden()
                .border_2()
                .border_color(if on { rgb(t.accent) } else { rgb(t.line) })
                .cursor_pointer()
                .child(sample)
                .child(div().px(px(8.)).py(px(4.)).text_size(px(12.)).child(sh.tr(&format!("theme.{id}"))))
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.sh.update_cfg(|c| c.theme = id.into());
                    cx.refresh_windows();
                }))
        }));
        let fs = div().flex().flex_row().gap(px(6.)).children([(12, "look.fs_s"), (14, "look.fs_m"), (16, "look.fs_l"), (18, "look.fs_xl")].map(
            |(n, key)| {
                seg_btn(SharedString::from(format!("fs-{n}")), sh.tr(key), c.font_size == n, t).on_click(cx.listener(
                    move |this, _: &ClickEvent, _, cx| {
                        this.sh.update_cfg(|c| c.font_size = n);
                        cx.notify();
                    },
                ))
            },
        ));
        let step = |id: &'static str, label: &'static str, d: i32| {
            button(id, label.to_string(), t).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.sh.update_cfg(|c| {
                    c.glass_transparency = (c.glass_transparency as i32 + d).clamp(0, 80) as usize;
                });
                cx.notify();
            }))
        };
        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(h1(sh.tr("look.title")))
            .child(card(t).child(h3(sh.tr("look.theme_h"))).child(p(t, sh.tr("look.theme_p"))).child(themes))
            .child(card(t).child(h3(sh.tr("look.fs_h"))).child(p(t, sh.tr("look.fs_p"))).child(fs))
            .child(
                card(t)
                    .child(switch_row(
                        "glass",
                        sh.tr("look.glass_h"),
                        sh.tr("look.glass_p"),
                        c.glass,
                        t,
                        cx.listener(|this, _: &ClickEvent, _, cx| {
                            this.sh.update_cfg(|c| c.glass = !c.glass);
                            cx.notify();
                        }),
                    ))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(10.))
                            .when(!c.glass, |d| d.opacity(0.45))
                            .child(
                                div()
                                    .flex_1()
                                    .flex()
                                    .flex_col()
                                    .child(h3(sh.tr("look.transp_h")))
                                    .child(p(t, sh.tr("look.transp_p"))),
                            )
                            .child(step("tr-", "−", -5))
                            .child(div().w(px(44.)).flex().justify_center().child(format!("{}%", c.glass_transparency)))
                            .child(step("tr+", "＋", 5)),
                    ),
            )
    }

    fn page_keys(&mut self, t: &Theme, cx: &mut Context<Self>) -> Div {
        let sh = self.sh.clone();
        let keys = sh.cfg().keys.clone();
        let mut k2 = keys.clone();
        let rows = div().flex().flex_col().gap(px(6.)).children(ACTIONS.iter().map(|&act| {
            let list = keys_of(&mut k2, act).clone();
            let capturing = self.capture == Capture::Action(act);
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.))
                .py(px(2.))
                .child(div().w(px(220.)).flex_none().child(sh.tr(&format!("act.{act}"))))
                .children(list.iter().enumerate().map(|(i, k)| {
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .rounded(px(5.))
                        .border_1()
                        .border_color(rgb(t.line))
                        .bg(theme::alpha(t.fg, 0.04))
                        .child(div().pl(px(7.)).pr(px(3.)).py(px(1.)).text_size(px(12.)).child(config::label(k)))
                        .child(
                            div()
                                .id(ElementId::Name(format!("rm-{act}-{i}").into()))
                                .px(px(5.))
                                .text_color(rgb(t.sub))
                                .cursor_pointer()
                                .hover(|d| d.text_color(rgb(0xe5484d)))
                                .child("×")
                                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.remove_key(act, i, cx))),
                        )
                }))
                .child(
                    seg_btn(
                        ElementId::Name(format!("add-{act}").into()),
                        if capturing { sh.tr("keys.press_btn") } else { "＋".into() },
                        capturing,
                        t,
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.capture =
                            if this.capture == Capture::Action(act) { Capture::None } else { Capture::Action(act) };
                        if this.capture != Capture::None {
                            this.say("keys", this.sh.tr("keys.press_msg"), false);
                        }
                        window.focus(&this.focus, cx);
                        cx.notify();
                    })),
                )
        }));
        let qm = div().flex().flex_row().gap(px(6.)).children(["Ctrl", "Alt", "Shift", "Super"].map(|m| {
            seg_btn(SharedString::from(format!("qm-{m}")), config::label(m), keys.quick_mod == m, t).on_click(
                cx.listener(move |this, _: &ClickEvent, _, cx| {
                    let mut k = this.sh.cfg().keys.clone();
                    k.quick_mod = m.into();
                    this.save_keys(k, cx);
                    cx.notify();
                }),
            )
        }));
        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(h1(sh.tr("keys.title")))
            .child(
                card(t)
                    .child(h3(sh.tr("keys.win_h")))
                    .child(p(t, sh.tr("keys.win_p")))
                    .child(rows)
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(10.))
                            .child(button("keyreset", sh.tr("keys.reset"), t).on_click(cx.listener(
                                |this, _: &ClickEvent, _, cx| {
                                    this.capture = Capture::None;
                                    this.save_keys(Keys::default(), cx);
                                    cx.notify();
                                },
                            )))
                            .children(self.msg_el("keys", t)),
                    ),
            )
            .child(
                card(t)
                    .child(h3(sh.tr("keys.quick_h")))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(10.))
                            .child(
                                div()
                                    .flex_1()
                                    .flex()
                                    .flex_col()
                                    .child(sh.tr("keys.quick_l"))
                                    .child(p(t, sh.trv("keys.quick_s", &[("ex", &format!("{}+1", config::label(&keys.quick_mod)))]))),
                            )
                            .child(qm),
                    )
                    .child(switch_row(
                        "bare",
                        sh.tr("keys.bare"),
                        String::new(),
                        keys.bare_digits,
                        t,
                        cx.listener(|this, _: &ClickEvent, _, cx| {
                            let mut k = this.sh.cfg().keys.clone();
                            k.bare_digits = !k.bare_digits;
                            this.save_keys(k, cx);
                            cx.notify();
                        }),
                    )),
            )
    }

    fn page_snip(&mut self, t: &Theme, cx: &mut Context<Self>) -> Div {
        let sh = self.sh.clone();
        let max = snippets::MAX_SNIPPETS;
        let file_btns = div()
            .flex()
            .flex_row()
            .gap(px(8.))
            .child(button("sopen", sh.tr("snip.open"), t).on_click(cx.listener(|this, _: &ClickEvent, _, _| {
                os::open_text(&this.sh.snips.lock().unwrap().path)
            })))
            .child(button("sreload", sh.tr("snip.reload"), t).on_click(cx.listener(
                |this, _: &ClickEvent, _, cx| this.load_snips(cx),
            )));
        let list = match &self.snips {
            Err(e) => {
                return div()
                    .flex()
                    .flex_col()
                    .gap(px(14.))
                    .child(h1(sh.tr("snip.title")))
                    .child(
                        card(t)
                            .child(div().text_color(rgb(0xe5484d)).child(sh.tr("snip.err")))
                            .child(p(t, e.clone()))
                            .child(file_btns),
                    );
            }
            Ok(v) => v.clone(),
        };
        let n = list.len();
        let sel = self.snip_idx;
        let items = div().flex().flex_col().children(list.iter().enumerate().map(|(i, s)| {
            let on = i == sel;
            div()
                .id(("snip", i))
                .flex()
                .flex_row()
                .gap(px(8.))
                .px(px(10.))
                .py(px(6.))
                .rounded(px(6.))
                .cursor_pointer()
                .when(on, |d| d.bg(rgb(t.sel)))
                .when(!on, |d| d.hover(|d| d.bg(theme::alpha(t.fg, 0.05))))
                .child(
                    div()
                        .w(px(12.))
                        .flex_none()
                        .text_size(px(11.))
                        .text_color(rgb(t.sub))
                        .child(if i < 10 { ((i + 1) % 10).to_string() } else { String::new() }),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .child(if s.title.is_empty() { sh.tr("snip.untitled") } else { s.title.clone() }),
                        )
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(rgb(t.sub))
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .child(s.body.split_whitespace().collect::<Vec<_>>().join(" ")),
                        ),
                )
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.select_snip(i, cx)))
        }));
        let left = div()
            .w(px(230.))
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .id("slist")
                    .h(px(420.))
                    .overflow_y_scroll()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(rgb(t.line))
                    .p(px(4.))
                    .when(n == 0, |d| d.child(div().p(px(12.)).child(p(t, strip_tags(&sh.tr("snip.empty"))))))
                    .child(items),
            )
            .child(
                div().flex().flex_row().items_center().gap(px(8.)).child(
                    seg_btn("sadd", sh.tr("snip.add"), true, t)
                        .when(n >= max, |d| d.opacity(0.4))
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            let title = this.sh.tr("snip.new");
                            this.change_snips(
                                |l, _| {
                                    (l.len() < max).then(|| {
                                        l.push(SnipDto { title, body: String::new() });
                                        l.len() - 1
                                    })
                                },
                                cx,
                            );
                            window.focus(&this.snip_title.focus_handle(cx), cx);
                        })),
                ),
            );
        let field = |child: gpui::AnyElement| {
            div().px(px(8.)).py(px(4.)).rounded(px(6.)).border_1().border_color(rgb(t.line)).child(child)
        };
        let vars = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(6.))
            .text_size(px(12.))
            .child(div().text_color(rgb(t.sub)).child(sh.tr("snip.vars")))
            .children(["{date}", "{time}", "{datetime}", "{clipboard}"].map(|v| {
                chip(ElementId::Name(format!("var-{v}").into()), v.to_string(), "", t).on_click(cx.listener(
                    move |this, _: &ClickEvent, window, cx| {
                        this.snip_body.update(cx, |b, cx| b.insert(v, window, cx));
                    },
                ))
            }));
        let bar = div()
            .flex()
            .flex_row()
            .gap(px(8.))
            .child(button("sup", sh.tr("snip.up"), t).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                this.change_snips(
                    |l, i| {
                        (i > 0 && i < l.len()).then(|| {
                            l.swap(i, i - 1);
                            i - 1
                        })
                    },
                    cx,
                )
            })))
            .child(button("sdown", sh.tr("snip.down"), t).on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                this.change_snips(
                    |l, i| {
                        (i + 1 < l.len()).then(|| {
                            l.swap(i, i + 1);
                            i + 1
                        })
                    },
                    cx,
                )
            })))
            .child(button("sdup", sh.tr("snip.dup"), t).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                let copy = this.sh.tr("snip.copy");
                this.change_snips(
                    |l, i| {
                        let s = l.get(i).cloned().filter(|_| l.len() < max)?;
                        l.insert(i + 1, SnipDto { title: format!("{} {copy}", s.title), body: s.body });
                        Some(i + 1)
                    },
                    cx,
                )
            })))
            .child(div().flex_1())
            .child(
                danger_button(
                    "sdel",
                    if self.snip_del_armed { sh.tr("snip.del_confirm") } else { sh.tr("snip.del") },
                    self.snip_del_armed,
                )
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    if !this.snip_del_armed {
                        this.snip_del_armed = true;
                        cx.notify();
                        return;
                    }
                    this.change_snips(
                        |l, i| {
                            (i < l.len()).then(|| {
                                l.remove(i);
                                i.min(l.len().saturating_sub(1))
                            })
                        },
                        cx,
                    )
                })),
            );
        let editor = if n == 0 {
            div().flex_1()
        } else {
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(field(self.snip_title.clone().into_any_element()))
                .child(
                    div()
                        .id("sbody")
                        .h(px(300.))
                        .overflow_y_scroll()
                        .px(px(8.))
                        .py(px(6.))
                        .rounded(px(6.))
                        .border_1()
                        .border_color(rgb(t.line))
                        .font_family(theme::MONO_FONT)
                        .text_size(px(13.))
                        .child(self.snip_body.clone()),
                )
                .child(vars)
                .child(bar)
        };
        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_end()
                    .gap(px(10.))
                    .child(h1(sh.tr("snip.title")))
                    .child(p(t, format!("{n} / {max}")))
                    .child(div().flex_1())
                    .children(self.msg_el("snip", t)),
            )
            .child(div().flex().flex_row().gap(px(14.)).child(left).child(editor))
            .child(file_btns)
    }

    fn page_hist(&mut self, t: &Theme, cx: &mut Context<Self>) -> Div {
        let sh = self.sh.clone();
        let c = sh.cfg().clone();
        // 最後の行は画像の文字（OCR）の説明なので、OCR のない macOS では出さない
        let search_tips = sh.tr("searchx.p");
        let search_tips = if cfg!(windows) {
            search_tips
        } else {
            search_tips.rsplit_once('\n').map(|(a, _)| a.to_string()).unwrap_or(search_tips)
        };
        let field = |label: String, input: &Entity<TextInput>, unit: &str| {
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.))
                .child(div().flex_1().child(label))
                .child(
                    div()
                        .w(px(110.))
                        .px(px(8.))
                        .rounded(px(6.))
                        .border_1()
                        .border_color(rgb(t.line))
                        .child(input.clone()),
                )
                .child(div().w(px(28.)).child(unit.to_string()))
        };
        let items = sh.tr("hist.unit_items");
        let excl = div().flex().flex_wrap().gap(px(6.)).children(c.exclude_apps.iter().enumerate().map(|(i, a)| {
            chip(ElementId::Name(format!("ex-{i}").into()), a.clone(), "×", t)
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.remove_exclude(i, cx)))
        }));
        let recent: Vec<String> = sh.recent.lock().unwrap().iter().filter(|a| !c.exclude_apps.contains(a)).cloned().collect();
        let recent_el = if recent.is_empty() {
            div().text_size(px(12.)).text_color(rgb(t.sub)).child(sh.tr("hist.recent_none"))
        } else {
            div().flex().flex_wrap().gap(px(6.)).children(recent.into_iter().enumerate().map(|(i, a)| {
                let a2 = a.clone();
                chip(ElementId::Name(format!("rc-{i}").into()), a, "＋", t)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.add_exclude(&a2, cx)))
            }))
        };
        let ready = sh.safe.model_ready();
        let model = if ready {
            sh.tr("safety.model_ok")
        } else {
            sh.trv("safety.model_no", &[("mb", &safety::MODEL_MB.to_string())])
        };
        let progress = self.dl.as_ref().map(|d| {
            let (done, total) = (d.0.load(Ordering::Relaxed), d.1.load(Ordering::Relaxed));
            let pc = if total > 0 { done * 100 / total } else { 0 };
            sh.trv("safety.progress", &[("p", &pc.to_string())])
        });
        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(h1(sh.tr("hist.title")))
            .child(
                card(t)
                    .child(h3(sh.tr("hist.lim_h")))
                    .child(p(t, sh.tr("hist.lim_p")))
                    .child(field(sh.tr("hist.max_items"), &self.max_items, &items))
                    .child(field(sh.tr("hist.max_kb"), &self.max_kb, "KB"))
                    .child(field(sh.tr("hist.max_images"), &self.max_images, &items))
                    .children(self.msg_el("lim", t)),
            )
            .child(
                card(t)
                    .child(h3(sh.tr("hist.excl_h")))
                    .child(p(t, sh.trv("hist.excl_p", &[("hint", &sh.tr("hist.excl_hint_win"))]).replace("1行に1つ、", "")))
                    .child(excl)
                    .child(
                        div()
                            .w(px(260.))
                            .px(px(8.))
                            .rounded(px(6.))
                            .border_1()
                            .border_color(rgb(t.line))
                            .child(self.excl_add.clone()),
                    )
                    .child(div().text_size(px(12.)).child(sh.tr("hist.recent")))
                    .child(recent_el)
                    .children(self.msg_el("excl", t)),
            )
            .child(
                card(t)
                    .child(h3(sh.tr("searchx.h")))
                    .child(div().font_family(theme::MONO_FONT).text_size(px(12.)).text_color(rgb(t.sub)).child(search_tips)),
            )
            // OCR は Windows だけ（Windows 標準の OCR を使うため）
            .children({
                #[cfg(windows)]
                let ocr_card = Some({
                    let (done, total) = sh.store.lock().unwrap().ocr_progress();
                    let status = match crate::ocr::state() {
                        Some(false) => sh.tr("ocr.none"),
                        _ => sh.trv("ocr.state", &[("done", &done.to_string()), ("total", &total.to_string())]),
                    };
                    card(t)
                        .child(h3(sh.tr("ocr.h")))
                        .child(p(t, sh.tr("ocr.p")))
                        .child(switch_row(
                            "ocron",
                            sh.tr("ocr.on"),
                            String::new(),
                            c.ocr,
                            t,
                            cx.listener(|this, _: &ClickEvent, _, cx| {
                                let on = !this.sh.cfg().ocr;
                                this.sh.update_cfg(|c| c.ocr = on);
                                cx.notify();
                            }),
                        ))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(10.))
                                .child(div().flex_1().text_size(px(12.)).child(status))
                                .child(button("ocrredo", sh.tr("ocr.redo"), t).on_click(cx.listener(
                                    |this, _: &ClickEvent, _, cx| {
                                        this.sh.store.lock().unwrap().clear_ocr();
                                        cx.notify();
                                    },
                                ))),
                        )
                });
                #[cfg(not(windows))]
                let ocr_card = None::<gpui::Div>;
                ocr_card
            })
            .child(
                card(t)
                    .child(h3(sh.tr("secret.h")))
                    .child(p(t, sh.tr("secret.p")))
                    .child(switch_row(
                        "secreton",
                        sh.tr("secret.on"),
                        String::new(),
                        c.secret_filter,
                        t,
                        cx.listener(|this, _: &ClickEvent, _, cx| {
                            let on = !this.sh.cfg().secret_filter;
                            this.sh.update_cfg(|c| c.secret_filter = on);
                            cx.notify();
                        }),
                    )),
            )
            .child(
                card(t)
                    .child(h3(sh.tr("safety.h")))
                    .child(p(t, sh.tr("safety.p")))
                    .child(switch_row(
                        "safeon",
                        sh.tr("safety.on"),
                        String::new(),
                        c.safety,
                        t,
                        cx.listener(|this, _: &ClickEvent, _, cx| {
                            let on = !this.sh.cfg().safety;
                            this.set_safety(on, cx);
                        }),
                    ))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(10.))
                            .child(div().flex_1().text_size(px(12.)).child(progress.unwrap_or(model)))
                            .when(!ready && !self.busy, |d| {
                                d.child(
                                    button("safedl", sh.trv("safety.dl", &[("mb", &safety::MODEL_MB.to_string())]), t)
                                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.download_model(cx))),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap(px(8.))
                            .child(button("safewords", sh.tr("safety.words"), t).on_click(cx.listener(
                                |this, _: &ClickEvent, _, _| os::open_text(&this.sh.safe.ensure_words_file()),
                            )))
                            .when(!self.busy, |d| {
                                d.child(
                                    button("safescan", sh.tr("safety.scan"), t)
                                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.scan(cx))),
                                )
                            }),
                    )
                    .children(self.msg_el("safe", t))
                    .child(p(t, sh.tr("safety.credit"))),
            )
            .child(
                card(t)
                    .child(h3(sh.tr("hist.clear_h")))
                    .child(p(t, sh.trv("hist.clear_p", &[("n", &self.count.to_string())])))
                    .child(
                        div().flex().flex_row().items_center().gap(px(10.)).child(
                            danger_button(
                                "clear",
                                if self.clear_armed { sh.tr("hist.clear_arm") } else { sh.tr("hist.clear_btn") },
                                self.clear_armed,
                            )
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.clear_history(cx))),
                        )
                        .children(self.msg_el("clr", t)),
                    ),
            )
    }

    fn page_about(&mut self, t: &Theme, cx: &mut Context<Self>) -> Div {
        let sh = self.sh.clone();
        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(h1(sh.tr("about.title")))
            .child({
                let upd = sh.update.lock().unwrap().clone();
                let c = sh.cfg().clone();
                let progress = self.dl.as_ref().filter(|_| upd.is_some()).map(|d| {
                    let (done, total) = (d.0.load(Ordering::Relaxed), d.1.load(Ordering::Relaxed));
                    if total > 0 { format!("{}%", done * 100 / total) } else { String::new() }
                });
                card(t)
                    .child(h3(sh.tr("about.upd_h")))
                    .child(p(t, sh.trv("about.ver_p", &[("v", updater::current())])))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.))
                            .when(!self.busy, |d| {
                                d.child(
                                    button("chk", sh.tr("about.chk"), t)
                                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.check_update(cx))),
                                )
                            })
                            .when_some(upd.as_ref().filter(|_| !self.busy), |d, u| {
                                d.child(
                                    seg_btn("upd", sh.trv("about.upd_to", &[("v", &u.version)]), true, t)
                                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.install_update(cx))),
                                )
                            })
                            .children(progress.map(|s| p(t, s))),
                    )
                    .children(self.msg_el("upd", t))
                    .when_some(upd.filter(|u| !u.notes.is_empty()), |d, u| {
                        d.child(
                            div()
                                .id("notes")
                                .max_h(px(140.))
                                .overflow_y_scroll()
                                .text_size(px(12.))
                                .text_color(rgb(t.sub))
                                .child(u.notes),
                        )
                    })
                    .child(switch_row(
                        "autochk",
                        sh.tr("about.autochk"),
                        String::new(),
                        c.check_updates,
                        t,
                        cx.listener(|this, _: &ClickEvent, _, cx| {
                            this.sh.update_cfg(|c| c.check_updates = !c.check_updates);
                            cx.notify();
                        }),
                    ))
            })
            .child(
                card(t)
                    .child(h3(sh.tr("about.bk_h")))
                    .child(p(t, sh.tr("about.bk_p")))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap(px(8.))
                            .child(
                                button("exp", sh.tr("about.export"), t)
                                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.export(cx))),
                            )
                            .child(
                                button("imp", sh.tr("about.import"), t)
                                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.import(window, cx))),
                            ),
                    )
                    .children(self.msg_el("bk", t)),
            )
            .child(
                card(t)
                    .child(h3(sh.tr("about.dir_h")))
                    .child(p(t, sh.dir.display().to_string()))
                    .child(div().flex().flex_row().child(button("opendir", sh.tr("about.open"), t).on_click(cx.listener(
                        |this, _: &ClickEvent, _, _| os::open_folder(&this.sh.dir),
                    )))),
            )
    }
}

impl Render for Settings {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme();
        let nav = div()
            .w(px(190.))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .gap(px(2.))
            .p(px(10.))
            .border_r_1()
            .border_color(rgb(t.line))
            .bg(theme::alpha(t.fg, 0.03))
            .children(PAGES.iter().map(|&(pg, icon, key)| {
                let on = self.page == pg;
                div()
                    .id(SharedString::from(key))
                    .px(px(12.))
                    .py(px(7.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .when(on, |d| d.bg(rgb(t.sel)).font_weight(FontWeight::SEMIBOLD))
                    .when(!on, |d| d.hover(|d| d.bg(theme::alpha(t.fg, 0.05))))
                    .child(format!("{icon}  {}", self.sh.tr(key)))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.set_page(pg, cx)))
            }));
        let page = match self.page {
            Page::General => self.page_general(&t, cx),
            Page::Look => self.page_look(&t, cx),
            Page::Keys => self.page_keys(&t, cx),
            Page::Snip => self.page_snip(&t, cx),
            Page::Hist => self.page_hist(&t, cx),
            Page::About => self.page_about(&t, cx),
        };
        div()
            .key_context("Settings")
            .track_focus(&self.focus)
            .capture_key_down(cx.listener(Self::on_key))
            .size_full()
            .flex()
            .flex_row()
            .bg(rgb(t.bg))
            .text_color(rgb(t.fg))
            .text_size(px(13.))
            .font_family(theme::UI_FONT)
            .child(nav)
            .child(
                div()
                    .id("content")
                    .flex_1()
                    .h_full()
                    .overflow_y_scroll()
                    .child(div().p(px(24.)).max_w(px(760.)).child(page)),
            )
    }
}

impl Focusable for Settings {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

// ---------- 部品 ----------

fn h1(s: String) -> Div {
    div().text_size(px(20.)).font_weight(FontWeight::BOLD).child(s)
}

fn h3(s: String) -> Div {
    div().text_size(px(14.)).font_weight(FontWeight::SEMIBOLD).child(s)
}

fn p(t: &Theme, s: String) -> Div {
    div().text_size(px(12.)).text_color(rgb(t.sub)).child(s)
}

fn card(t: &Theme) -> Div {
    div().flex().flex_col().gap(px(8.)).p(px(16.)).rounded(px(10.)).border_1().border_color(rgb(t.line))
}

fn button(id: impl Into<ElementId>, label: String, t: &Theme) -> Stateful<Div> {
    div()
        .id(id.into())
        .flex_none()
        .px(px(12.))
        .py(px(5.))
        .rounded(px(6.))
        .border_1()
        .border_color(rgb(t.line))
        .bg(theme::alpha(t.fg, 0.04))
        .cursor_pointer()
        .hover(|d| d.bg(theme::alpha(t.fg, 0.09)))
        .child(label)
}

fn danger_button(id: &'static str, label: String, armed: bool) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .px(px(12.))
        .py(px(5.))
        .rounded(px(6.))
        .border_1()
        .border_color(rgb(0xe5484d))
        .text_color(if armed { rgb(0xffffff) } else { rgb(0xe5484d) })
        .when(armed, |d| d.bg(rgb(0xe5484d)))
        .cursor_pointer()
        .child(label)
}

/// 選択肢のボタン（選ばれているものは強調）
fn seg_btn(id: impl Into<ElementId>, label: String, on: bool, t: &Theme) -> Stateful<Div> {
    div()
        .id(id.into())
        .flex_none()
        .px(px(12.))
        .py(px(5.))
        .rounded(px(6.))
        .border_1()
        .cursor_pointer()
        .when(on, |d| d.bg(rgb(t.accent)).border_color(rgb(t.accent)).text_color(rgb(t.accent_fg)))
        .when(!on, |d| d.border_color(rgb(t.line)).hover(|d| d.bg(theme::alpha(t.fg, 0.06))))
        .child(label)
}

/// 外す（×）・足す（＋）ボタン付きの小さな札
fn chip(id: ElementId, label: String, mark: &'static str, t: &Theme) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.))
        .px(px(8.))
        .py(px(2.))
        .rounded(px(5.))
        .border_1()
        .border_color(rgb(t.line))
        .bg(theme::alpha(t.fg, 0.04))
        .text_size(px(12.))
        .cursor_pointer()
        .hover(|d| d.border_color(rgb(t.accent)))
        .child(label)
        .child(div().text_color(rgb(t.sub)).child(mark))
}

fn switch_row(
    id: &'static str,
    title: String,
    desc: String,
    on: bool,
    t: &Theme,
    click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Div {
    let knob = div().size(px(16.)).rounded_full().bg(rgb(0xffffff));
    let sw = div()
        .id(id)
        .flex_none()
        .w(px(36.))
        .h(px(20.))
        .p(px(2.))
        .rounded_full()
        .flex()
        .flex_row()
        .when(on, |d| d.bg(rgb(t.accent)).justify_end())
        .when(!on, |d| d.bg(theme::alpha(t.sub, 0.5)).justify_start())
        .cursor_pointer()
        .child(knob)
        .on_click(click);
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(12.))
        .child(
            div()
                .flex_1()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(title)
                .when(!desc.is_empty(), |d| d.child(p(t, desc))),
        )
        .child(sw)
}

fn is_dark(a: WindowAppearance) -> bool {
    matches!(a, WindowAppearance::Dark | WindowAppearance::VibrantDark)
}

/// 訳文の <b> <code> <br> などを取り除く
fn strip_tags(s: &str) -> String {
    let s = s.replace("<br>", " ");
    let mut out = String::new();
    let mut in_tag = false;
    for ch in s.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out
}

/// 保存済みの履歴（ピン留め以外）を調べ、不適切なものを削除する
fn scan_history(sh: Arc<Shared>) -> Result<String, String> {
    let (texts, imgs) = {
        let s = sh.store.lock().unwrap();
        (s.unpinned_texts(), s.unpinned_image_ids())
    };
    if !imgs.is_empty() && !sh.safe.model_ready() {
        return Err(sh.tr("safety.err_nomodel"));
    }
    let mut n = 0;
    for (id, t) in texts {
        if sh.safe.text_flagged(&t) {
            sh.store.lock().unwrap().delete(id);
            n += 1;
        }
    }
    for id in imgs {
        let png = sh.store.lock().unwrap().get_image(id);
        let Some((w, h, rgba)) = png.as_deref().and_then(clip::decode_png) else { continue };
        if !matches!(sh.safe.image_verdict(w, h, &rgba), safety::Verdict::Ok) {
            sh.store.lock().unwrap().delete_image(id);
            n += 1;
        }
    }
    Ok(sh.trv("safety.scan_done", &[("n", &n.to_string())]))
}

// ---------- 設定のバックアップ（本家の Bundle と同じ形式） ----------

#[derive(Serialize, Deserialize)]
struct BundleCfg {
    hotkey: String,
    theme: String,
    position: String,
    max_items: usize,
    max_kb: usize,
    #[serde(default)]
    keys: Keys,
    #[serde(default = "default_true")]
    close_on_blur: bool,
    #[serde(default = "default_font")]
    font_size: usize,
    #[serde(default)]
    shadow: bool,
    #[serde(default)]
    glass: bool,
    #[serde(default = "default_glass_transparency")]
    glass_transparency: usize,
    #[serde(default)]
    exclude_apps: Vec<String>,
}

fn default_true() -> bool {
    true
}
fn default_font() -> usize {
    14
}
fn default_glass_transparency() -> usize {
    25
}

#[derive(Serialize, Deserialize)]
struct SnipJson {
    title: String,
    body: String,
}

#[derive(Serialize, Deserialize)]
struct Bundle {
    version: u32,
    config: BundleCfg,
    snippets: Vec<SnipJson>,
}

fn export_to(sh: &Shared, path: &Path) -> Result<(), String> {
    let snippets = sh
        .snips
        .lock()
        .unwrap()
        .dto()
        .map_err(|e| sh.trv("err.export_snip", &[("e", &e)]))?
        .into_iter()
        .map(|s: SnipDto| SnipJson { title: s.title, body: s.body })
        .collect();
    let c: Config = sh.cfg().clone();
    let b = Bundle {
        version: 1,
        config: BundleCfg {
            hotkey: c.hotkey,
            theme: c.theme,
            position: c.position,
            max_items: c.max_items,
            max_kb: c.max_kb,
            keys: c.keys,
            close_on_blur: c.close_on_blur,
            font_size: c.font_size,
            shadow: c.shadow,
            glass: c.glass,
            glass_transparency: c.glass_transparency,
            exclude_apps: c.exclude_apps,
        },
        snippets,
    };
    let json = serde_json::to_string_pretty(&b).map_err(|e| e.to_string())?;
    std::fs::write(path, json).map_err(|e| e.to_string())
}

fn import_from(sh: &Shared, path: &Path) -> Result<String, String> {
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let b: Bundle = serde_json::from_str(&text).map_err(|e| sh.trv("err.import_bad", &[("e", &e.to_string())]))?;
    if b.version > 1 {
        return Err(sh.tr("err.import_newer"));
    }
    if b.snippets.len() > snippets::MAX_SNIPPETS {
        return Err(sh.trv("err.import_max", &[("n", &snippets::MAX_SNIPPETS.to_string())]));
    }
    let k = &b.config.keys;
    if k.choose.is_empty() {
        return Err(sh.trv("err.import_keys", &[("e", &sh.tr("err.keys_choose"))]));
    }
    if k.close.is_empty() {
        return Err(sh.trv("err.import_keys", &[("e", &sh.tr("err.keys_close"))]));
    }
    if !matches!(k.quick_mod.as_str(), "Ctrl" | "Alt" | "Shift" | "Super") {
        return Err(sh.trv("err.import_keys", &[("e", &sh.tr("err.keys_mod"))]));
    }
    let n = b.snippets.len();
    sh.snips.lock().unwrap().save(b.snippets.into_iter().map(|s| (s.title, s.body)).collect())?;
    let c = b.config;
    let hotkey = c.hotkey.clone();
    sh.update_cfg(|x| {
        x.theme = c.theme;
        if matches!(c.position.as_str(), "center" | "mouse" | "caret") {
            x.position = c.position;
        }
        x.max_items = c.max_items.clamp(50, 100_000);
        x.max_kb = c.max_kb.clamp(1, 20_000);
        x.close_on_blur = c.close_on_blur;
        x.font_size = c.font_size.clamp(11, 24);
        x.shadow = c.shadow;
        x.glass = c.glass;
        x.glass_transparency = c.glass_transparency.min(80);
        let mut ex: Vec<String> = vec![];
        for s in c.exclude_apps {
            let s = s.trim().to_lowercase();
            if !s.is_empty() && !ex.contains(&s) {
                ex.push(s);
            }
        }
        x.exclude_apps = ex;
        x.keys = c.keys;
    });
    sh.store.lock().unwrap().set_max(sh.cfg().max_items);
    let mut msg = sh.trv("import.ok", &[("n", &n.to_string())]);
    if hotkey != sh.cfg().hotkey {
        if os::set_hotkey(&hotkey) {
            sh.update_cfg(|x| x.hotkey = hotkey.clone());
            *sh.hotkey.lock().unwrap() = hotkey;
        } else {
            msg += &sh.trv("import.hk_fail", &[("k", &hotkey), ("e", "")]);
        }
    }
    Ok(msg)
}
