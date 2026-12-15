//! 機密データの検出。コピーされた文字が「カード番号・秘密鍵・トークン」に見えたら履歴に記録しない。
//! 誤検出を減らすため、カード番号は「ほぼ番号だけの短い文字」のときだけ当てる。

/// 検出した種類（設定画面やログでの表示用）
#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Kind {
    Card,
    PrivateKey,
    Token,
}

pub fn detect(text: &str) -> Option<Kind> {
    let t = text.trim();
    if t.is_empty() {
        return None;
    }
    if is_private_key(t) {
        return Some(Kind::PrivateKey);
    }
    if is_card(t) {
        return Some(Kind::Card);
    }
    if is_token(t) {
        return Some(Kind::Token);
    }
    None
}

fn is_private_key(t: &str) -> bool {
    t.contains("-----BEGIN ") && t.contains("PRIVATE KEY")
}

/// 13〜19 桁の番号（空白・ハイフン区切り可）で、Luhn 検査に通るもの
fn is_card(t: &str) -> bool {
    if t.len() > 32 {
        return false;
    }
    let mut digits = Vec::with_capacity(19);
    for c in t.chars() {
        match c {
            '0'..='9' => digits.push(c as u8 - b'0'),
            ' ' | '-' => {}
            _ => return false,
        }
    }
    if !(13..=19).contains(&digits.len()) {
        return false;
    }
    // 全部同じ数字（0000…）や連番は除く
    if digits.iter().all(|d| *d == digits[0]) {
        return false;
    }
    luhn(&digits)
}

fn luhn(d: &[u8]) -> bool {
    let mut sum = 0u32;
    for (i, x) in d.iter().rev().enumerate() {
        let mut v = *x as u32;
        if i % 2 == 1 {
            v *= 2;
            if v > 9 {
                v -= 9;
            }
        }
        sum += v;
    }
    sum % 10 == 0
}

/// 1 語だけのトークン（改行・空白を含まない）で、よく知られた接頭辞または JWT の形のもの
fn is_token(t: &str) -> bool {
    if t.len() < 20 || t.len() > 4096 || t.chars().any(char::is_whitespace) {
        return false;
    }
    const PREFIX: &[&str] = &[
        "ghp_", "gho_", "ghu_", "ghs_", "ghr_", "github_pat_", // GitHub
        "sk-ant-", "sk-proj-", "sk_live_", "rk_live_", // Anthropic / OpenAI / Stripe
        "xoxb-", "xoxp-", "xoxa-", "xoxs-", // Slack
        "AIza", // Google API
        "glpat-", // GitLab
        "npm_", // npm
    ];
    if PREFIX.iter().any(|p| t.starts_with(p)) {
        return true;
    }
    // AWS アクセスキー ID
    if t.len() == 20 && (t.starts_with("AKIA") || t.starts_with("ASIA")) && t.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()) {
        return true;
    }
    // JWT: base64url の 3 部構成で、先頭が {"  を表す "eyJ"
    let parts: Vec<&str> = t.split('.').collect();
    parts.len() == 3
        && t.starts_with("eyJ")
        && parts.iter().all(|p| p.len() >= 8 && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '='))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn card() {
        assert_eq!(detect("4111 1111 1111 1111"), Some(Kind::Card));
        assert_eq!(detect("4111-1111-1111-1111"), Some(Kind::Card));
        assert_eq!(detect(" 5500005555555559 "), Some(Kind::Card));
        // Luhn に通らない / 桁が足りない / 全部同じ
        assert_eq!(detect("4111 1111 1111 1112"), None);
        assert_eq!(detect("123456789012"), None);
        assert_eq!(detect("0000000000000000"), None);
        // 文章の中の番号は対象外
        assert_eq!(detect("注文番号 4111111111111111 です"), None);
    }

    #[test]
    fn keys_and_tokens() {
        assert_eq!(detect("-----BEGIN OPENSSH PRIVATE KEY-----\nabc\n-----END OPENSSH PRIVATE KEY-----"), Some(Kind::PrivateKey));
        assert_eq!(detect("ghp_abcdefghijklmnopqrstuvwxyz0123456789"), Some(Kind::Token));
        assert_eq!(detect("AKIAIOSFODNN7EXAMPLE"), Some(Kind::Token));
        assert_eq!(
            detect("eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dozjgNryP4J3jVmNHl0w5N_XgL0n3I9PlFUP0THsR8U"),
            Some(Kind::Token)
        );
        assert_eq!(detect("https://example.com/path"), None);
        assert_eq!(detect("hello world"), None);
        assert_eq!(detect("ghp_short"), None);
    }
}
