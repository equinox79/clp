//! Windows の exe にアイコンと版情報を埋め込む
fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../src-tauri/icons/icon.ico");
        res.set("ProductName", "clp");
        res.set("FileDescription", "clp");
        res.set("CompanyName", "clp");
        if let Err(e) = res.compile() {
            println!("cargo:warning=アイコンを埋め込めませんでした: {e}");
        }
    }
}
