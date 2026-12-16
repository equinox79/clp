//! アプリ内の更新。GitHub Releases の latest.json を見て、新しい版のインストーラー（macOS は .app.tar.gz）を取得し、
//! minisign の署名を確かめてから入れ替える。鍵・latest.json の形式は Tauri 版の更新と同じなので、
//! Tauri 版の利用者もそのままこの版へ更新でき、この版からも同じ仕組みで更新を続けられる。
use std::io::Read;

/// 署名確認の公開鍵（src-tauri/tauri.conf.json の plugins.updater.pubkey と同じ）
const PUBKEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IEVFMzAyQkFCRTY1REZGMTUKUldRVi8xM21xeXN3N29xYmR3VGh5UG15MXMyTmlkWXh0RHZVeGJ2eHU4OEFLV1FPWllabVNvUE0K";
const ENDPOINT: &str = "https://github.com/equinox79/clp/releases/latest/download/latest.json";

#[derive(Clone)]
pub struct Update {
    pub version: String,
    pub notes: String,
    url: String,
    signature: String,
}

/// latest.json の中で、この OS 向けの項目の名前（前にあるものを優先）
#[cfg(windows)]
const PLATFORMS: &[&str] = &["windows-x86_64", "windows-x86_64-nsis"];
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
const PLATFORMS: &[&str] = &["darwin-aarch64", "darwin-aarch64-app"];
#[cfg(all(target_os = "macos", target_arch = "x86_64"))]
const PLATFORMS: &[&str] = &["darwin-x86_64", "darwin-x86_64-app"];

pub fn current() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// "1.2.3"（先頭の v は無視）→ 比べられる形
fn ver(s: &str) -> Vec<u64> {
    s.trim().trim_start_matches('v').split(['.', '-', '+']).take(3).map(|p| p.parse().unwrap_or(0)).collect()
}

fn newer(a: &str, b: &str) -> bool {
    ver(a) > ver(b)
}

/// 新しい版があれば返す
pub fn check() -> Result<Option<Update>, String> {
    let body = ureq::get(ENDPOINT)
        .call()
        .map_err(|e| e.to_string())?
        .body_mut()
        .read_to_string()
        .map_err(|e| e.to_string())?;
    let v: serde_json::Value = serde_json::from_str(&body).map_err(|e| e.to_string())?;
    let version = v["version"].as_str().unwrap_or_default().trim_start_matches('v').to_string();
    if !newer(&version, current()) {
        return Ok(None);
    }
    let plats = &v["platforms"];
    let Some(p) = PLATFORMS.iter().map(|k| &plats[*k]).find(|p| p.is_object()) else {
        return Ok(None); // この OS 向けの版がまだ無い
    };
    let (Some(url), Some(sig)) = (p["url"].as_str(), p["signature"].as_str()) else {
        return Ok(None); // この OS 向けの版がまだ無い
    };
    Ok(Some(Update {
        version,
        notes: v["notes"].as_str().unwrap_or_default().to_string(),
        url: url.to_string(),
        signature: sig.to_string(),
    }))
}

/// base64 で包まれた minisign の文字列（Tauri の形式）をほどく
fn unwrap_b64(s: &str) -> Result<String, String> {
    use base64::Engine;
    let b = base64::engine::general_purpose::STANDARD.decode(s.trim()).map_err(|e| e.to_string())?;
    String::from_utf8(b).map_err(|e| e.to_string())
}

/// 署名が正しいか
fn verify(data: &[u8], signature_b64: &str) -> Result<(), String> {
    let pk = minisign_verify::PublicKey::decode(&unwrap_b64(PUBKEY)?).map_err(|e| e.to_string())?;
    let sig = minisign_verify::Signature::decode(&unwrap_b64(signature_b64)?).map_err(|e| e.to_string())?;
    pk.verify(data, &sig, false).map_err(|e| e.to_string())
}

/// 新しい版を取得・確認して入れ、このプロセスを終える（更新後に起動し直す）。
/// progress(取得済み, 全体) を随時呼ぶ
pub fn install(u: &Update, progress: impl Fn(u64, u64)) -> Result<(), String> {
    let data = download(u, progress)?;
    verify(&data, &u.signature).map_err(|e| format!("署名を確認できません: {e}"))?;
    apply(u, &data)
}

fn download(u: &Update, progress: impl Fn(u64, u64)) -> Result<Vec<u8>, String> {
    let mut resp = ureq::get(&u.url).call().map_err(|e| e.to_string())?;
    let total: u64 = resp
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let mut reader = resp.body_mut().as_reader();
    let mut data = Vec::with_capacity(total as usize);
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = reader.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        data.extend_from_slice(&buf[..n]);
        progress(data.len() as u64, total);
    }
    Ok(data)
}

/// Windows: インストーラーを実行する（インストーラーが更新後に起動し直す）
#[cfg(windows)]
fn apply(u: &Update, data: &[u8]) -> Result<(), String> {
    let dir = std::env::temp_dir().join("clp-update");
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join(format!("clp_{}_x64-setup.exe", u.version));
    std::fs::write(&path, data).map_err(|e| e.to_string())?;
    // /P: 進み具合だけ表示 /UPDATE: 更新として入れる /R: 入れ終わったら起動（Tauri 版の更新と同じ引数）
    std::process::Command::new(&path).args(["/P", "/UPDATE", "/R"]).spawn().map_err(|e| e.to_string())?;
    std::process::exit(0);
}

/// macOS: .app.tar.gz（中身は clp.app。Tauri の更新と同じ形）を展開して今の .app と入れ替え、起動し直す
#[cfg(target_os = "macos")]
fn apply(_u: &Update, data: &[u8]) -> Result<(), String> {
    // …/clp.app/Contents/MacOS/clp → …/clp.app
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let app = exe
        .ancestors()
        .nth(3)
        .filter(|p| p.extension().is_some_and(|e| e == "app"))
        .ok_or("アプリが .app の中にないため、更新できません")?
        .to_path_buf();
    let parent = app.parent().ok_or("更新先が見つかりません")?;
    // 同じフォルダ（同じボリューム）に展開して、名前の付け替えで入れ替える
    let work = parent.join(format!(".clp-update-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).map_err(|e| format!("{}: {e}", work.display()))?;
    let res = (|| {
        tar::Archive::new(flate2::read::GzDecoder::new(data)).unpack(&work).map_err(|e| e.to_string())?;
        let new = std::fs::read_dir(&work)
            .map_err(|e| e.to_string())?
            .flatten()
            .map(|e| e.path())
            .find(|p| p.is_dir() && p.extension().is_some_and(|e| e == "app"))
            .ok_or("更新ファイルに .app がありません")?;
        let old = work.join("old.app");
        std::fs::rename(&app, &old).map_err(|e| e.to_string())?;
        if let Err(e) = std::fs::rename(&new, &app) {
            let _ = std::fs::rename(&old, &app); // 元に戻す
            return Err(e.to_string());
        }
        Ok::<_, String>(())
    })();
    if let Err(e) = res {
        let _ = std::fs::remove_dir_all(&work);
        return Err(e);
    }
    // このプロセスが終わってから新しい版を起動し、作業用フォルダを消す
    let script = format!(
        "while kill -0 {pid} 2>/dev/null; do sleep 0.2; done; open {app}; rm -rf {work}",
        pid = std::process::id(),
        app = sh_quote(&app),
        work = sh_quote(&work),
    );
    std::process::Command::new("/bin/sh").args(["-c", &script]).spawn().map_err(|e| e.to_string())?;
    std::process::exit(0);
}

/// シェルに渡すための引用（' で囲む）
#[cfg(target_os = "macos")]
fn sh_quote(p: &std::path::Path) -> String {
    format!("'{}'", p.display().to_string().replace('\'', r"'\''"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert!(newer("0.2.0", "0.1.10"));
        assert!(newer("v0.1.11", "0.1.10"));
        assert!(!newer("0.1.10", "0.1.10"));
        assert!(!newer("0.1.9", "0.1.10"));
    }

    /// 公開中のリリース（Tauri 版が署名したもの）を、この確認方法で検証できるか。
    /// ネットワークを使うので普段は動かさない: cargo test -- --ignored
    #[test]
    #[ignore]
    fn verifies_published_release() {
        let body = ureq::get(ENDPOINT).call().unwrap().body_mut().read_to_string().unwrap();
        let v: serde_json::Value = serde_json::from_str(&body).unwrap();
        let p = &v["platforms"][PLATFORMS[0]];
        let mut resp = ureq::get(p["url"].as_str().unwrap()).call().unwrap();
        let mut data = vec![];
        resp.body_mut().as_reader().read_to_end(&mut data).unwrap();
        verify(&data, p["signature"].as_str().unwrap()).unwrap();
        // 1 バイト変えたら通らない
        data[100] ^= 1;
        assert!(verify(&data, p["signature"].as_str().unwrap()).is_err());
    }

    #[test]
    fn pubkey_decodes() {
        assert!(minisign_verify::PublicKey::decode(&unwrap_b64(PUBKEY).unwrap()).is_ok());
    }
}
