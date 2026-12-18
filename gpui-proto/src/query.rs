//! 履歴の検索式。ふつうの語（空白区切りで AND）に加えて、次の絞り込みを混ぜられる。
//!   app:chrome       コピー元アプリ名に含まれる（複数書くと OR）
//!   type:url|mail|num|path   内容の種類
//!   date:today|yesterday|7d|2026-12-01   日付（7d は直近7日、日付はその日）
//!   re:パターン        正規表現（その後ろ全部がパターン。大文字小文字は区別しない）
//! 語・正規表現は、保存時と同じ正規化（全角半角・大文字小文字・カタカナ）をした本文に対して調べる。
use crate::store::{Probe, normalize};
use chrono::{Duration, Local, NaiveDate, TimeZone};
use regex::{Regex, RegexBuilder};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Url,
    Mail,
    Num,
    Path,
}

pub struct Query {
    terms: Vec<String>,
    apps: Vec<String>,
    kind: Option<Kind>,
    /// [since, until) をミリ秒で
    since: Option<i64>,
    until: Option<i64>,
    /// Some(None) は「書き方が不正な正規表現」（何にも一致しない）
    re: Option<Option<Regex>>,
}

/// 一覧やプレビューで強調する一致。語（正規化済み）と、re: の正規表現
#[derive(Clone, Default)]
pub struct Marks {
    pub terms: Vec<String>,
    pub re: Option<Regex>,
}

impl Marks {
    pub fn is_empty(&self) -> bool {
        self.terms.iter().all(|t| t.is_empty()) && self.re.is_none()
    }

    /// 正規化した本文の中で一致するバイト範囲（重なることがある）。長さ 0 の一致（`^` など）は数えない
    pub fn ranges(&self, norm: &str) -> Vec<std::ops::Range<usize>> {
        let mut out = vec![];
        for t in self.terms.iter().filter(|t| !t.is_empty()) {
            out.extend(norm.match_indices(t.as_str()).map(|(p, _)| p..p + t.len()));
        }
        if let Some(re) = &self.re {
            out.extend(re.find_iter(norm).filter(|m| !m.is_empty()).map(|m| m.range()));
        }
        out
    }
}

fn day_start(d: NaiveDate) -> Option<i64> {
    let dt = d.and_hms_opt(0, 0, 0)?;
    Some(Local.from_local_datetime(&dt).earliest()?.timestamp_millis())
}

/// 正規表現の中身を保存時の正規化に合わせる（カタカナ→ひらがな・ASCII の小文字）。`\D` のような指定は触らない
fn norm_pattern(p: &str) -> String {
    let mut out = String::new();
    let mut esc = false;
    for c in p.chars() {
        if esc {
            out.push(c);
            esc = false;
        } else if c == '\\' {
            out.push(c);
            esc = true;
        } else if (0x30A1..=0x30F6).contains(&(c as u32)) {
            out.push(char::from_u32(c as u32 - 0x60).unwrap_or(c));
        } else {
            out.push(c.to_ascii_lowercase());
        }
    }
    out
}

fn parse_kind(v: &str) -> Option<Kind> {
    Some(match v {
        "url" | "link" => Kind::Url,
        "mail" | "email" => Kind::Mail,
        "num" | "number" => Kind::Num,
        "path" | "file" => Kind::Path,
        _ => return None,
    })
}

/// date: の値 → (since, until)
fn parse_date(v: &str) -> Option<(Option<i64>, Option<i64>)> {
    let today = Local::now().date_naive();
    match v {
        "today" => return Some((day_start(today), None)),
        "yesterday" => return Some((day_start(today - Duration::days(1)), day_start(today))),
        _ => {}
    }
    if let Some(n) = v.strip_suffix('d').and_then(|n| n.parse::<i64>().ok()).filter(|n| (1..=3650).contains(n)) {
        return Some((Some((Local::now() - Duration::days(n)).timestamp_millis()), None));
    }
    let d = NaiveDate::parse_from_str(v, "%Y-%m-%d").ok()?;
    Some((day_start(d), day_start(d + Duration::days(1))))
}

pub fn parse(q: &str) -> Query {
    let mut out = Query { terms: vec![], apps: vec![], kind: None, since: None, until: None, re: None };
    let mut rest = q.trim_start();
    while !rest.is_empty() {
        // re: は残り全部をパターンとして使う
        if let Some(p) = rest.strip_prefix("re:") {
            let p = p.trim();
            if !p.is_empty() {
                out.re = Some(RegexBuilder::new(&norm_pattern(p)).case_insensitive(true).size_limit(1 << 20).build().ok());
            }
            break;
        }
        let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        let tok = &rest[..end];
        rest = rest[end..].trim_start();
        let low = tok.to_lowercase();
        if let Some(v) = low.strip_prefix("app:").filter(|v| !v.is_empty()) {
            out.apps.push(v.to_string());
        } else if let Some(k) = low.strip_prefix("type:").and_then(parse_kind) {
            out.kind = Some(k);
        } else if let Some((s, u)) = low.strip_prefix("date:").and_then(parse_date) {
            out.since = s;
            out.until = u;
        } else {
            out.terms.extend(normalize(tok).split_whitespace().map(str::to_string));
        }
    }
    out
}

fn kind_of(norm: &str) -> Option<Kind> {
    let t = norm.trim();
    if t.is_empty() {
        return None;
    }
    // 1 行 1 URL の一覧も url として扱う
    if t.lines().count() > 1 && t.lines().all(|l| l.trim().starts_with("http")) {
        return Some(Kind::Url);
    }
    let one = !t.contains(char::is_whitespace);
    if one && (t.starts_with("http://") || t.starts_with("https://") || t.starts_with("www.")) {
        return Some(Kind::Url);
    }
    if one && t.matches('@').count() == 1 && t.rsplit('@').next().is_some_and(|d| d.contains('.') && !d.ends_with('.')) && !t.starts_with('@') {
        return Some(Kind::Mail);
    }
    if t.chars().all(|c| c.is_ascii_digit() || matches!(c, ',' | '.' | '-' | '+' | ' ' | '/' | ':')) && t.chars().any(|c| c.is_ascii_digit()) {
        return Some(Kind::Num);
    }
    let b = t.as_bytes();
    if (b.len() > 2 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/')) || t.starts_with("\\\\") {
        return Some(Kind::Path);
    }
    None
}

impl Query {
    /// 一覧やプレビューで一致箇所を見せるための、語と正規表現
    pub fn marks(&self) -> Marks {
        Marks { terms: self.terms.clone(), re: self.re.clone().flatten() }
    }

    /// 絞り込みも正規表現もない、空の検索か（テスト用）
    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.terms.is_empty() && self.apps.is_empty() && self.kind.is_none() && self.since.is_none() && self.re.is_none()
    }

    pub fn matches(&self, p: &Probe) -> bool {
        if !self.terms.iter().all(|t| p.norm.contains(t.as_str())) {
            return false;
        }
        if !self.apps.is_empty() && !self.apps.iter().any(|a| p.app.contains(a.as_str())) {
            return false;
        }
        if self.since.is_some_and(|s| p.last_used < s) || self.until.is_some_and(|u| p.last_used >= u) {
            return false;
        }
        if let Some(k) = self.kind {
            if kind_of(p.norm) != Some(k) {
                return false;
            }
        }
        match &self.re {
            Some(Some(re)) => re.is_match(p.norm),
            Some(None) => false,
            None => true,
        }
    }
}

/// 一致した語が行の先頭から遠いとき、一致箇所の少し手前から始まる表示用の文字を作る（先頭付近なら None）。
/// `head` は本文の先頭部分。語・正規表現は正規化した本文で探し、元の文字の位置に戻す
pub fn snippet(head: &str, marks: &Marks) -> Option<String> {
    const LEAD: usize = 12; // 一致の手前に残す文字数
    let mut norm = String::new();
    let mut origin: Vec<usize> = Vec::new(); // 正規化した本文の各バイト → 元の文字の番号
    let mut buf = [0u8; 4];
    for (i, c) in head.chars().enumerate() {
        let n = normalize(c.encode_utf8(&mut buf));
        origin.extend(std::iter::repeat(i).take(n.len()));
        norm.push_str(&n);
    }
    let pos = marks.ranges(&norm).into_iter().map(|r| r.start).min()?;
    let at = *origin.get(pos)?;
    if at <= LEAD {
        return None;
    }
    let rest: String = head.chars().skip(at - LEAD).collect();
    Some(format!("…{}", crate::store::make_preview(&rest)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn probe<'a>(norm: &'a str, app: &'a str, last_used: i64) -> Probe<'a> {
        Probe { norm, app, last_used }
    }
    fn words(w: &[&str]) -> Marks {
        Marks { terms: w.iter().map(|s| s.to_string()).collect(), re: None }
    }
    fn now() -> i64 {
        Local::now().timestamp_millis()
    }

    #[test]
    fn plain_terms_and() {
        let q = parse("foo ＢＡＲ");
        assert!(q.matches(&probe("xx foo yy bar", "", 0)));
        assert!(!q.matches(&probe("foo only", "", 0)));
        assert!(parse("").is_empty());
        assert!(!parse("a").is_empty());
    }

    #[test]
    fn app_filter() {
        let q = parse("app:chrome app:code hello");
        assert!(q.matches(&probe("hello", "chrome.exe", 0)));
        assert!(q.matches(&probe("hello", "code.exe", 0)));
        assert!(!q.matches(&probe("hello", "notepad.exe", 0)));
        assert!(!q.matches(&probe("hello", "", 0))); // 保存時にアプリ不明だったものは当てない
        assert!(!q.matches(&probe("bye", "chrome.exe", 0)));
    }

    #[test]
    fn kinds() {
        let u = parse("type:url");
        assert!(u.matches(&probe("https://example.com/a?b=1", "", 0)));
        assert!(u.matches(&probe("http://a.example\nhttp://b.example", "", 0)));
        assert!(!u.matches(&probe("see https://example.com", "", 0)));
        let m = parse("type:mail");
        assert!(m.matches(&probe("a.b@example.co.jp", "", 0)));
        assert!(!m.matches(&probe("not an@email", "", 0)));
        let n = parse("type:num");
        assert!(n.matches(&probe("1,234.50", "", 0)));
        assert!(n.matches(&probe("03-1234-5678", "", 0)));
        assert!(!n.matches(&probe("12abc", "", 0)));
        let p = parse("type:path");
        assert!(p.matches(&probe("c:\\users\\jun\\a.txt", "", 0)));
        assert!(p.matches(&probe("\\\\server\\share", "", 0)));
        assert!(!p.matches(&probe("hello", "", 0)));
        // 知らない種類はふつうの語として扱う
        assert!(parse("type:xyz").matches(&probe("type:xyz", "", 0)));
    }

    #[test]
    fn dates() {
        let q = parse("date:today");
        assert!(q.matches(&probe("x", "", now())));
        assert!(!q.matches(&probe("x", "", now() - 2 * 86_400_000)));
        let w = parse("date:7d");
        assert!(w.matches(&probe("x", "", now() - 3 * 86_400_000)));
        assert!(!w.matches(&probe("x", "", now() - 9 * 86_400_000)));
        let y = parse("date:yesterday");
        assert!(!y.matches(&probe("x", "", now())));
        let d = parse("date:2020-01-02");
        let t = day_start(NaiveDate::from_ymd_opt(2020, 1, 2).unwrap()).unwrap();
        assert!(d.matches(&probe("x", "", t + 1000)));
        assert!(!d.matches(&probe("x", "", t - 1000)));
        assert!(!d.matches(&probe("x", "", t + 86_400_000 + 1000)));
    }

    #[test]
    fn regex() {
        let q = parse("re:^\\d{3}-\\d{4}$");
        assert!(q.matches(&probe("123-4567", "", 0)));
        assert!(!q.matches(&probe("1234-567", "", 0)));
        // 大文字小文字・カタカナは保存時の正規化に合わせる
        assert!(parse("re:HELLO").matches(&probe("hello", "", 0)));
        assert!(parse("re:ヒラ").matches(&probe("ひら", "", 0)));
        // 絞り込みと組み合わせ。re: は残り全部
        let c = parse("app:chrome re:a b");
        assert!(c.matches(&probe("xa by", "chrome.exe", 0)));
        assert!(!c.matches(&probe("xa by", "code.exe", 0)));
        // 書き方が不正な正規表現は何にも一致しない
        let bad = parse("re:(");
        assert!(!bad.matches(&probe("(", "", 0)));
        assert!(!bad.is_empty());
        // 途中の 're:' は語
        assert!(parse("pre:fix").matches(&probe("pre:fix", "", 0)));
    }

    fn temp_db(name: &str) -> std::path::PathBuf {
        let p = std::env::temp_dir().join(format!("clp-test-{name}-{}.db", std::process::id()));
        for ext in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{ext}", p.display()));
        }
        p
    }

    #[test]
    fn store_remembers_app_and_filters() {
        let path = temp_db("app");
        let mut s = crate::store::Store::open(&path, 100, 10).unwrap();
        s.insert_from("Hello from Chrome", "Chrome.EXE");
        s.insert_from("https://example.com", "code.exe");
        s.insert("old item without app");
        let q = parse("app:chrome hello");
        assert_eq!(s.search_with(|p| q.matches(p)).len(), 1);
        let q = parse("type:url");
        assert_eq!(s.search_with(|p| q.matches(p)).len(), 1);
        let q = parse("date:today");
        assert_eq!(s.search_with(|p| q.matches(p)).len(), 3);
        // 開き直しても、アプリ名は残る
        drop(s);
        let s = crate::store::Store::open(&path, 100, 10).unwrap();
        let q = parse("app:code");
        assert_eq!(s.search_with(|p| q.matches(p)).len(), 1);
        // 同じ内容を別のアプリで再コピーすると、アプリ名は新しい方になる
        drop(s);
        let mut s = crate::store::Store::open(&path, 100, 10).unwrap();
        s.insert_from("https://example.com", "firefox.exe");
        let q = parse("app:firefox");
        assert_eq!(s.search_with(|p| q.matches(p)).len(), 1);
        assert_eq!(s.count(), 3);
    }

    #[test]
    fn old_database_gets_new_columns() {
        let path = temp_db("migrate");
        {
            // 以前の版と同じ形（app / ocr 列なし）で作る
            let c = rusqlite::Connection::open(&path).unwrap();
            c.execute_batch(
                "CREATE TABLE items(id INTEGER PRIMARY KEY, hash INTEGER NOT NULL UNIQUE, text TEXT NOT NULL, pinned INTEGER NOT NULL DEFAULT 0, created_at INTEGER NOT NULL, last_used_at INTEGER NOT NULL);
                 CREATE TABLE images(id INTEGER PRIMARY KEY, hash INTEGER NOT NULL UNIQUE, png BLOB NOT NULL, w INTEGER NOT NULL, h INTEGER NOT NULL, pinned INTEGER NOT NULL DEFAULT 0, last_used_at INTEGER NOT NULL, thumb BLOB);
                 INSERT INTO items VALUES(1, 1, 'legacy text', 0, 1, 1);
                 INSERT INTO images VALUES(1, 1, x'89504e47', 10, 10, 0, 1, NULL);",
            )
            .unwrap();
        }
        let mut s = crate::store::Store::open(&path, 100, 10).unwrap();
        assert_eq!(s.search("legacy").len(), 1);
        assert_eq!(s.images_without_ocr(), vec![1]);
        assert_eq!(s.ocr_progress(), (0, 1));
        s.set_ocr(1, "請求書 No. 12345");
        assert_eq!(s.ocr_progress(), (1, 1));
        assert!(s.images_without_ocr().is_empty());
        // 全角・カタカナ・大文字小文字の違いを越えて検索できる
        assert_eq!(s.search_images(&crate::store::terms("ｎｏ 12345")).len(), 1);
        assert_eq!(s.search_images(&crate::store::terms("存在しない")).len(), 0);
        assert_eq!(s.search_images(&[]).len(), 1);
        assert_eq!(s.get_ocr(1).as_deref(), Some("請求書 No. 12345"));
        // 一覧には読み取った文字が出る
        assert!(s.images()[0].preview.starts_with("請求書"));
        // 文字がなかった画像は「実行済み」で、一覧は大きさの表示のまま
        s.set_ocr(1, "");
        assert!(s.images_without_ocr().is_empty());
        assert!(s.images()[0].preview.contains("10 × 10"));
        assert_eq!(s.get_ocr(1), None);
        // 開き直しても残る / やり直しで未実行に戻る
        drop(s);
        let mut s = crate::store::Store::open(&path, 100, 10).unwrap();
        assert!(s.images_without_ocr().is_empty());
        s.clear_ocr();
        assert_eq!(s.images_without_ocr(), vec![1]);
    }

    #[test]
    fn snippet_shows_match_area() {
        let long = format!("{}確認{}", "あ".repeat(60), "い".repeat(60));
        let s = snippet(&long, &words(&["確認"])).unwrap();
        assert!(s.starts_with('…') && s.contains("確認"));
        assert!(s.chars().count() < 120);
        // 先頭付近の一致は、そのまま（None）
        assert_eq!(snippet("確認してください", &words(&["確認"])), None);
        // 全角・大文字小文字の違いを越えて探し、元の文字で返す
        let t = format!("{}ＦＯＯ bar", "x".repeat(40));
        let s = snippet(&t, &words(&["foo"])).unwrap();
        assert!(s.contains("ＦＯＯ"));
        // 一致がなければ None。改行は ⏎ に
        assert_eq!(snippet("abc", &words(&["zzz"])), None);
        let m = format!("{}\nx\ny z", "a".repeat(30));
        assert!(snippet(&m, &words(&["y"])).unwrap().contains('⏎'));
        // 正規表現の一致も、その手前から見せる
        let r = snippet(&format!("{}id=98765", "あ".repeat(30)), &parse(r"re:id=\d+").marks()).unwrap();
        assert!(r.starts_with('…') && r.contains("id=98765"));
    }
}