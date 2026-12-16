# 開発者向け

[← README に戻る](../../README.md)

- [ビルド](#ビルド)
- [構成](#構成)
- [テスト](#テスト)
- [リリース手順](#リリース手順)
- [ドキュメントの構成](#ドキュメントの構成)

## ビルド

### Windows（GPUI 版）

必要なもの: Rust（MSVC ツールチェーン。版は `gpui-proto/rust-toolchain.toml` で固定）、Visual Studio Build Tools（C++）。

```powershell
cd gpui-proto
cargo build --release
```

出力: `gpui-proto\target\release\clp.exe`。データは `%APPDATA%\clp` を使います。

インストール済みの clp と並べて動かすときは `cargo run --release --features side-by-side` を使います。データを `%APPDATA%\clp-gpui` に分け（初回だけ `%APPDATA%\clp` から複製）、ホットキーが使用中なら `Ctrl+Alt+B` で呼び出します。

インストーラーは NSIS で作ります（`makensis` が必要）。

```powershell
makensis /DVERSION=0.2.2 /DEXE=gpui-proto\target\release\clp.exe /DOUT=clp_0.2.2_x64-setup.exe gpui-proto\installer\clp.nsi
```

### macOS（Tauri 版）

```sh
xcode-select --install          # Xcode コマンドラインツール
npm install
npx tauri build                 # src-tauri/target/release/bundle/ に .app と .dmg
```

- ビルドでエラーが出る場合は、`objc2` / `core-graphics` クレートのバージョン差による API 違いが原因の可能性があります。
- 再ビルドするとアクセシビリティの許可が外れることがあります。
- 配布する場合は Apple Developer への登録（年 $99）、署名、公証が必要です。自分用なら不要で、初回は右クリック →「開く」で起動します。
- 透過ウィンドウのために macOS のプライベート API（`macOSPrivateApi`）を使っているため、Mac App Store には出せません。

## 構成

Windows 版は Rust + GPUI、macOS 版は Tauri v2 + Rust + 素の HTML/JS です。履歴・定型文・言語・安全フィルターの Rust コード（`src-tauri/src/` の `store.rs` など）は、GPUI 版からも `#[path]` でそのまま使っています。履歴は SQLite に保存し、検索は全件をメモリ上で行います。データの形式は両方で同じです。

```
gpui-proto/src/       Windows 版（GPUI）
  main.rs         起動、クリップボード監視、画像の取り込み、共有状態
  popup.rs        呼び出す窓
  settings.rs     設定画面
  text_input.rs   1 行の入力欄（IME 対応）
  text_area.rs    複数行の入力欄（定型文の本文）
  tray.rs         トレイ
  updater.rs      アプリ内アップデート（latest.json と署名の確認）
  win.rs          Windows 依存部分（ホットキー、窓の位置、キー送信、自動起動）
  query.rs        検索の書き方（app: type: date: re:）の解釈と一致場所の切り出し
  secret.rs       機密データ（カード番号・秘密鍵・トークン）の判定
  ocr.rs          画像の文字の読み取り（Windows.Media.Ocr）
  config.rs, theme.rs, clip.rs  設定・配色・クリップボード
gpui-proto/installer/ NSIS インストーラー（Tauri 版と同じ場所・同じアンインストール情報に入れる）
src/                  macOS 版のフロントエンド（素の HTML/JS、ビルド工程なし）
  index.html, main.js   呼び出す窓
  settings.html         設定画面
  style.css, themes.js  見た目・テーマ
  i18n.js, locales/     表示言語（8言語の JSON）
  platform.js           OS ごとのキー表記
src-tauri/src/
  lib.rs          コマンド、トレイ、ホットキー、クリップボード監視、画像の取り込み
  store.rs        履歴ストア（SQLite + メモリ検索、画像）
  snippets.rs     定型文の読み書き・変数展開
  safety.rs       安全フィルター（単語リスト、画像分類モデル、モデルの取得）
  i18n.rs         Rust 側（トレイメニューなど）の表示言語
  platform_win.rs Windows 依存部分（前面ウィンドウ復帰、キー送信、キャレット位置、自動起動）
  platform_mac.rs macOS 依存部分（NSPasteboard、NSWorkspace、CGEvent、LaunchAgent）
src-tauri/safety/ 安全フィルターの単語リスト（LDNOOBW）
docs/             紹介ページ（GitHub Pages）
guide/            説明書（言語ごとのフォルダ）
```

OS 依存の処理は `platform_*.rs` に集約しており、同名の関数群を OS ごとに実装しています。

## テスト

```powershell
cargo test --manifest-path src-tauri/Cargo.toml
cargo test --release --manifest-path gpui-proto/Cargo.toml
```

公開中のリリースの署名を確認するテストは、ネットワークを使うので普段は動きません（`cargo test -- --ignored` で動きます）。

安全フィルターの画像モデルを使うテストは、環境変数 `CLP_TEST_MODEL` にモデルのパスを入れたときだけ動きます。

## リリース手順

`v` で始まるタグを push すると、GitHub Actions（[`.github/workflows/build.yml`](../../.github/workflows/build.yml)）が Windows 版（GPUI、NSIS インストーラー）と macOS 版（Tauri）をビルドし、Releases に自動で載せます。
最後に、両方の署名をまとめたアプリ内アップデート用の `latest.json` を作ります。署名の鍵は両方で同じです。

リリースは下書きで作り、全部のファイルがそろった最後に公開します。途中で失敗したときは下書きのまま残り、それまでの版が最新版のままです。Actions で失敗したジョブをやり直すと、続きから公開まで進みます。

### 初回だけ必要な設定（アップデート署名鍵）

アプリ内アップデートは、署名鍵で更新ファイルを検証します。

1. 鍵を作る: `npx tauri signer generate -w ~/.tauri/clp.key`
2. 公開鍵（`clp.key.pub` の中身）を `src-tauri/tauri.conf.json` の `plugins.updater.pubkey` と `gpui-proto/src/updater.rs` の `PUBKEY` に入れる（設定済み）
3. 秘密鍵とパスワードを、リポジトリの Secrets に登録する
   - `TAURI_SIGNING_PRIVATE_KEY`: `clp.key` の中身
   - `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`: 鍵のパスワード

**秘密鍵とパスワードを失うと、既にインストールされた clp は更新できなくなります。** 安全な場所にバックアップしてください。また、秘密鍵はリポジトリに含めないでください。

### 版を出す

1. `gpui-proto/Cargo.toml`、`src-tauri/tauri.conf.json`、`src-tauri/Cargo.toml` の `version` をそろえて上げる（タグと合わないと CI が止まります）
2. コミットして push する
3. タグを打って push する

```sh
git tag v0.2.2
git push origin v0.2.2
```

### 安全フィルターの画像モデル

画像モデルはアプリに同梱せず、リリース `models-v1`（プレリリース、Latest にはしない）に置いています。アプリは `safety.rs` の `MODEL_URL` から取得し、`MODEL_SHA256` で検証します。モデルを差し替えるときは、新しいタグ（`models-v2` など）で公開して、両方の定数を更新してください。既存のタグのファイルは上書きしないでください（古い版のアプリが検証に失敗します）。

## ドキュメントの構成

| 場所 | 内容 |
|---|---|
| `README.md` | 概要・導入・ドキュメントへの入口 |
| `guide/<言語>/` | 説明書（インストール、使い方、設定、トラブルシューティング、開発者向け） |
| `docs/` | 紹介ページ（GitHub Pages）。文言は `docs/lang.js` |
| `docs/assets/` | README のアイキャッチ画像と、その元の `hero.html` |

説明書を別の言語に訳すときは、`guide/ja/` をコピーして `guide/<言語コード>/`（例: `guide/en/`）を作り、`README.<言語コード>.md` を足して、各 README の先頭の言語リンクを更新します。
