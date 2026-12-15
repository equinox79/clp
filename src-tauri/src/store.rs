// Tauri 版（macOS）は、アプリ別の絞り込みと OCR を使わない。GPUI 版（Windows）と共有しているので許可しておく
#![allow(dead_code)]

use rusqlite::{params, Connection};
use serde::Serialize;
use std::path::Path;
use unicode_normalization::UnicodeNormalization;

pub const PREVIEW_CHARS: usize = 200;
pub const NORM_CHARS: usize = 2000;
pub const LIMIT: usize = 50;

#[derive(Serialize, Clone)]
pub struct Row {
    pub id: i64,
    pub label: String,
    pub preview: String,
    pub pinned: bool,
    pub ts: i64,
    /// 画像の小さなサムネイル（data URL）。画像タブの一覧用
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thumb: Option<String>,
}

/// 検索用正規化: NFKC（全角半角）+ 小文字 + カタカナ→ひらがな
pub fn normalize(s: &str) -> String {
    s.nfkc()
        .flat_map(|c| c.to_lowercase())
        .map(|c| {
            let u = c as u32;
            if (0x30A1..=0x30F6).contains(&u) {
                char::from_u32(u - 0x60).unwrap_or(c)
            } else {
                c
            }
        })
        .collect()
}

pub fn fnv(s: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

pub fn make_preview(s: &str) -> String {
    let mut out = String::new();
    let mut prev_nl = false;
    for c in s.trim_start().chars() {
        if out.chars().count() >= PREVIEW_CHARS {
            break;
        }
        match c {
            '\r' => {}
            '\n' => {
                if !prev_nl {
                    out.push('⏎');
                }
                prev_nl = true;
            }
            '\t' => {
                out.push(' ');
                prev_nl = false;
            }
            _ => {
                out.push(c);
                prev_nl = false;
            }
        }
    }
    out
}

pub fn terms(query: &str) -> Vec<String> {
    normalize(query)
        .split_whitespace()
        .map(|s| s.to_string())
        .collect()
}

struct Item {
    id: i64,
    preview: String,
    norm: String,
    pinned: bool,
    last_used: i64,
    /// コピー元アプリの実行ファイル名（小文字）。以前の版で保存したものは空
    app: String,
}

/// `Store::search_with` に渡す、1件分の検索用の情報
pub struct Probe<'a> {
    /// 先頭 NORM_CHARS 文字を正規化したもの（NFKC・小文字・ひらがな）
    pub norm: &'a str,
    pub app: &'a str,
    pub last_used: i64,
}

/// 画像履歴の1件（PNG 本体は DB にあり、メモリには持たない）
struct ImgItem {
    id: i64,
    w: i64,
    h: i64,
    bytes: i64,
    pinned: bool,
    last_used: i64,
    thumb: Option<String>,
    /// OCR で読み取った文字を検索用に正規化したもの（読み取り前・文字なしは空）
    ocr_norm: String,
    /// 一覧に出す、OCR 文字の先頭の一部
    ocr_preview: String,
    /// OCR を実行済みか（文字が見つからなかった画像も true）
    ocr_done: bool,
}

pub struct Store {
    conn: Connection,
    items: Vec<Item>,
    imgs: Vec<ImgItem>,
    max_items: usize,
    max_images: usize,
}

fn data_url(png: &[u8]) -> String {
    use base64::Engine;
    format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(png))
}

pub fn fnv_bytes(b: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for x in b {
        h ^= *x as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

impl Store {
    pub fn open(path: &Path, max_items: usize, max_images: usize) -> rusqlite::Result<Store> {
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             CREATE TABLE IF NOT EXISTS items(
                id INTEGER PRIMARY KEY,
                hash INTEGER NOT NULL UNIQUE,
                text TEXT NOT NULL,
                pinned INTEGER NOT NULL DEFAULT 0,
                created_at INTEGER NOT NULL,
                last_used_at INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS images(
                id INTEGER PRIMARY KEY,
                hash INTEGER NOT NULL UNIQUE,
                png BLOB NOT NULL,
                w INTEGER NOT NULL,
                h INTEGER NOT NULL,
                pinned INTEGER NOT NULL DEFAULT 0,
                last_used_at INTEGER NOT NULL,
                thumb BLOB
             );",
        )?;
        // 以前の版のDBには thumb 列がない
        let _ = conn.execute("ALTER TABLE images ADD COLUMN thumb BLOB", []);
        let _ = conn.execute("ALTER TABLE items ADD COLUMN app TEXT NOT NULL DEFAULT ''", []);
        // OCR の結果。NULL は「まだ読み取っていない」、空文字は「読み取ったが文字なし」
        let _ = conn.execute("ALTER TABLE images ADD COLUMN ocr TEXT", []);
        let mut imgs = Vec::new();
        {
            let mut st = conn.prepare(
                "SELECT id, w, h, length(png), pinned, last_used_at, thumb, substr(ocr,1,?1), ocr IS NOT NULL FROM images",
            )?;
            let rows = st.query_map(params![NORM_CHARS as i64], |r| {
                let ocr: Option<String> = r.get(7)?;
                let ocr = ocr.unwrap_or_default();
                Ok(ImgItem {
                    id: r.get(0)?,
                    w: r.get(1)?,
                    h: r.get(2)?,
                    bytes: r.get(3)?,
                    pinned: r.get::<_, i64>(4)? != 0,
                    last_used: r.get(5)?,
                    thumb: r.get::<_, Option<Vec<u8>>>(6)?.map(|b| data_url(&b)),
                    ocr_norm: normalize(&ocr),
                    ocr_preview: make_preview(&ocr),
                    ocr_done: r.get::<_, i64>(8)? != 0,
                })
            })?;
            for r in rows {
                imgs.push(r?);
            }
        }
        let mut items = Vec::new();
        {
            let mut st = conn.prepare(
                "SELECT id, substr(text,1,?1), pinned, last_used_at, app FROM items",
            )?;
            let rows = st.query_map(params![NORM_CHARS as i64], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, String>(4)?,
                ))
            })?;
            for r in rows {
                let (id, head, pinned, last_used, app) = r?;
                items.push(Item {
                    id,
                    preview: make_preview(&head),
                    norm: normalize(&head),
                    pinned: pinned != 0,
                    last_used,
                    app,
                });
            }
        }
        let mut s = Store { conn, items, imgs, max_items, max_images };
        s.sort();
        s.prune_images();
        Ok(s)
    }

    fn sort(&mut self) {
        self.items
            .sort_by(|a, b| b.pinned.cmp(&a.pinned).then(b.last_used.cmp(&a.last_used)));
        self.imgs
            .sort_by(|a, b| b.pinned.cmp(&a.pinned).then(b.last_used.cmp(&a.last_used)));
    }

    // ---------- 画像 ----------

    pub fn insert_image(&mut self, hash: u64, png: &[u8], w: usize, h: usize, thumb: Option<&[u8]>) {
        let hash = hash as i64;
        let now = now_ms();
        let existing: Option<i64> = self
            .conn
            .query_row("SELECT id FROM images WHERE hash=?1", params![hash], |r| r.get(0))
            .ok();
        if let Some(id) = existing {
            self.touch_image(id);
            return;
        }
        if self
            .conn
            .execute(
                "INSERT INTO images(hash,png,w,h,pinned,last_used_at,thumb) VALUES(?1,?2,?3,?4,0,?5,?6)",
                params![hash, png, w as i64, h as i64, now, thumb],
            )
            .is_err()
        {
            return;
        }
        self.imgs.push(ImgItem {
            id: self.conn.last_insert_rowid(),
            w: w as i64,
            h: h as i64,
            bytes: png.len() as i64,
            pinned: false,
            last_used: now,
            thumb: thumb.map(data_url),
            ocr_norm: String::new(),
            ocr_preview: String::new(),
            ocr_done: false,
        });
        self.sort();
        self.prune_images();
    }

    /// OCR をまだ実行していない画像
    pub fn images_without_ocr(&self) -> Vec<i64> {
        self.imgs.iter().filter(|i| !i.ocr_done).map(|i| i.id).collect()
    }

    /// OCR 済みの画像数と、画像の総数
    pub fn ocr_progress(&self) -> (usize, usize) {
        (self.imgs.iter().filter(|i| i.ocr_done).count(), self.imgs.len())
    }

    /// OCR の結果を保存する（文字がなければ空文字。「実行済み」の印にもなる）
    pub fn set_ocr(&mut self, id: i64, text: &str) {
        let _ = self.conn.execute("UPDATE images SET ocr=?1 WHERE id=?2", params![text, id]);
        if let Some(it) = self.imgs.iter_mut().find(|i| i.id == id) {
            let head: String = text.chars().take(NORM_CHARS).collect();
            it.ocr_norm = normalize(&head);
            it.ocr_preview = make_preview(&head);
            it.ocr_done = true;
        }
    }

    /// OCR の結果を消して、未実行に戻す（OCR をオフにしたとき・やり直すとき）
    pub fn clear_ocr(&mut self) {
        let _ = self.conn.execute("UPDATE images SET ocr=NULL", []);
        for it in &mut self.imgs {
            it.ocr_norm.clear();
            it.ocr_preview.clear();
            it.ocr_done = false;
        }
    }

    pub fn get_ocr(&self, id: i64) -> Option<String> {
        self.conn
            .query_row("SELECT ocr FROM images WHERE id=?1", params![id], |r| r.get::<_, Option<String>>(0))
            .ok()
            .flatten()
            .filter(|s| !s.is_empty())
    }

    /// 画像を OCR の文字で検索する（語はすべて含む）。空の語なら全件
    pub fn search_images(&self, terms: &[String]) -> Vec<Row> {
        self.imgs
            .iter()
            .filter(|i| terms.iter().all(|t| i.ocr_norm.contains(t.as_str())))
            .take(LIMIT)
            .map(|i| self.img_row(i))
            .collect()
    }

    fn img_row(&self, i: &ImgItem) -> Row {
        Row {
            id: i.id,
            label: String::new(),
            // 文字が読めた画像は、その先頭を一覧に出す
            preview: if i.ocr_preview.is_empty() {
                format!("{} × {}  ·  {} KB", i.w, i.h, (i.bytes + 1023) / 1024)
            } else {
                i.ocr_preview.clone()
            },
            pinned: i.pinned,
            ts: i.last_used,
            thumb: i.thumb.clone(),
        }
    }

    /// サムネイルがまだない画像（以前の版で保存したもの）
    pub fn images_without_thumb(&self) -> Vec<i64> {
        self.imgs.iter().filter(|i| i.thumb.is_none()).map(|i| i.id).collect()
    }

    pub fn set_thumb(&mut self, id: i64, thumb: &[u8]) {
        let _ = self.conn.execute("UPDATE images SET thumb=?1 WHERE id=?2", params![thumb, id]);
        if let Some(it) = self.imgs.iter_mut().find(|i| i.id == id) {
            it.thumb = Some(data_url(thumb));
        }
    }

    pub fn set_max_images(&mut self, n: usize) {
        self.max_images = n;
        self.prune_images();
    }

    fn prune_images(&mut self) {
        let unpinned = self.imgs.iter().filter(|i| !i.pinned).count();
        if unpinned <= self.max_images {
            return;
        }
        let victims: Vec<i64> = self
            .imgs
            .iter()
            .rev()
            .filter(|i| !i.pinned)
            .take(unpinned - self.max_images)
            .map(|i| i.id)
            .collect();
        for id in victims {
            self.delete_image(id);
        }
    }

    pub fn touch_image(&mut self, id: i64) {
        let now = now_ms();
        let _ = self.conn.execute("UPDATE images SET last_used_at=?1 WHERE id=?2", params![now, id]);
        if let Some(it) = self.imgs.iter_mut().find(|i| i.id == id) {
            it.last_used = now;
        }
        self.sort();
    }

    pub fn toggle_pin_image(&mut self, id: i64) {
        if let Some(it) = self.imgs.iter_mut().find(|i| i.id == id) {
            it.pinned = !it.pinned;
            let _ = self
                .conn
                .execute("UPDATE images SET pinned=?1 WHERE id=?2", params![it.pinned as i64, id]);
        }
        self.sort();
    }

    pub fn delete_image(&mut self, id: i64) {
        let _ = self.conn.execute("DELETE FROM images WHERE id=?1", params![id]);
        self.imgs.retain(|i| i.id != id);
    }

    /// 安全フィルターの再チェック用（ピン留め以外）
    pub fn unpinned_texts(&self) -> Vec<(i64, String)> {
        let Ok(mut st) = self.conn.prepare("SELECT id, text FROM items WHERE pinned=0") else { return vec![] };
        st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .map(|rows| rows.flatten().collect())
            .unwrap_or_default()
    }

    pub fn unpinned_image_ids(&self) -> Vec<i64> {
        self.imgs.iter().filter(|i| !i.pinned).map(|i| i.id).collect()
    }

    pub fn get_image(&self, id: i64) -> Option<Vec<u8>> {
        self.conn
            .query_row("SELECT png FROM images WHERE id=?1", params![id], |r| r.get(0))
            .ok()
    }

    /// 画像タブの一覧（検索語は使わない）。preview は「幅×高さ · サイズ」
    pub fn images(&self) -> Vec<Row> {
        self.search_images(&[])
    }

    pub fn insert(&mut self, text: &str) {
        self.insert_from(text, "");
    }

    /// `app` はコピー元アプリの実行ファイル名（分からなければ空）。同じ内容を再コピーしたときは新しい方で上書き
    pub fn insert_from(&mut self, text: &str, app: &str) {
        let app = app.to_lowercase();
        let hash = fnv(text) as i64;
        let now = now_ms();
        let existing: Option<i64> = self
            .conn
            .query_row("SELECT id FROM items WHERE hash=?1", params![hash], |r| r.get(0))
            .ok();
        if let Some(id) = existing {
            if !app.is_empty() {
                let _ = self.conn.execute("UPDATE items SET app=?1 WHERE id=?2", params![app, id]);
                if let Some(it) = self.items.iter_mut().find(|i| i.id == id) {
                    it.app = app;
                }
            }
            self.touch(id);
            return;
        }
        if self
            .conn
            .execute(
                "INSERT INTO items(hash,text,pinned,created_at,last_used_at,app) VALUES(?1,?2,0,?3,?3,?4)",
                params![hash, text, now, app],
            )
            .is_err()
        {
            return;
        }
        let id = self.conn.last_insert_rowid();
        let head: String = text.chars().take(NORM_CHARS).collect();
        self.items.push(Item {
            id,
            preview: make_preview(&head),
            norm: normalize(&head),
            pinned: false,
            last_used: now,
            app,
        });
        self.sort();
        self.prune();
    }

    pub fn set_max(&mut self, n: usize) {
        self.max_items = n;
        self.prune();
    }

    pub fn count(&self) -> usize {
        self.items.len()
    }

    /// ピン留め以外を全削除し、削除件数を返す
    pub fn clear_unpinned(&mut self) -> usize {
        let n = self.items.iter().filter(|i| !i.pinned).count()
            + self.imgs.iter().filter(|i| !i.pinned).count();
        let _ = self.conn.execute("DELETE FROM items WHERE pinned=0", []);
        let _ = self.conn.execute("DELETE FROM images WHERE pinned=0", []);
        self.items.retain(|i| i.pinned);
        self.imgs.retain(|i| i.pinned);
        n
    }

    fn prune(&mut self) {
        let unpinned = self.items.iter().filter(|i| !i.pinned).count();
        if unpinned <= self.max_items {
            return;
        }
        let excess = unpinned - self.max_items;
        let victims: Vec<i64> = self
            .items
            .iter()
            .rev()
            .filter(|i| !i.pinned)
            .take(excess)
            .map(|i| i.id)
            .collect();
        for id in victims {
            self.delete(id);
        }
    }

    pub fn touch(&mut self, id: i64) {
        let now = now_ms();
        let _ = self
            .conn
            .execute("UPDATE items SET last_used_at=?1 WHERE id=?2", params![now, id]);
        if let Some(it) = self.items.iter_mut().find(|i| i.id == id) {
            it.last_used = now;
        }
        self.sort();
    }

    pub fn toggle_pin(&mut self, id: i64) {
        if let Some(it) = self.items.iter_mut().find(|i| i.id == id) {
            it.pinned = !it.pinned;
            let _ = self.conn.execute(
                "UPDATE items SET pinned=?1 WHERE id=?2",
                params![it.pinned as i64, id],
            );
        }
        self.sort();
    }

    pub fn delete(&mut self, id: i64) {
        let _ = self.conn.execute("DELETE FROM items WHERE id=?1", params![id]);
        self.items.retain(|i| i.id != id);
    }

    /// 先頭 NORM_CHARS 文字だけ（検索の一致位置の表示用。長い文章を丸ごと読まない）
    pub fn head(&self, id: i64) -> Option<String> {
        self.conn
            .query_row("SELECT substr(text,1,?1) FROM items WHERE id=?2", params![NORM_CHARS as i64, id], |r| r.get(0))
            .ok()
    }

    pub fn get_text(&self, id: i64) -> Option<String> {
        self.conn
            .query_row("SELECT text FROM items WHERE id=?1", params![id], |r| r.get(0))
            .ok()
    }

    pub fn search(&self, query: &str) -> Vec<Row> {
        let ts = terms(query);
        self.search_with(|p| ts.iter().all(|t| p.norm.contains(t.as_str())))
    }

    /// 条件を自由に決められる検索（正規表現・アプリ・種類・日付の絞り込み用）
    pub fn search_with(&self, pred: impl Fn(&Probe) -> bool) -> Vec<Row> {
        self.items
            .iter()
            .filter(|i| pred(&Probe { norm: &i.norm, app: &i.app, last_used: i.last_used }))
            .take(LIMIT)
            .map(|i| Row {
                id: i.id,
                label: String::new(),
                preview: i.preview.clone(),
                pinned: i.pinned,
                ts: i.last_used,
                thumb: None,
            })
            .collect()
    }
}
