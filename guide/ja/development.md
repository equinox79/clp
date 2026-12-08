# 開発者向け

[← README に戻る](../../README.md)

- [ビルド](#ビルド)
- [構成](#構成)
- [テスト](#テスト)
- [リリース手順](#リリース手順)
- [ドキュメントの構成](#ドキュメントの構成)

## ビルド

### Windows

必要なもの: Rust（MSVC ツールチェーン）、Node.js、Visual Studio Build Tools（C++）、WebView2。

```powershell
npm install
npx tauri build --no-bundle
```

出力: `src-tauri\target\release\clp.exe`

開発時は `npx tauri dev`。

### macOS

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

Tauri v2 + Rust + 素の HTML/JS です。履歴は SQLite に保存し、検索は全件をメモリ上で行います。

```
src/                  フロントエンド（素の HTML/JS、ビルド工程なし）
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
```

安全フィルターの画像モデルを使うテストは、環境変数 `CLP_TEST_MODEL` にモデルのパスを入れたときだけ動きます。

## リリース手順

`v` で始まるタグを push すると、GitHub Actions（[`.github/workflows/build.yml`](../../.github/workflows/build.yml)）が Windows / macOS 版をビルドし、Releases に自動で載せます。
同時に、アプリ内アップデート用の `latest.json` と署名ファイルも公開されます。

### 初回だけ必要な設定（アップデート署名鍵）

アプリ内アップデートは、署名鍵で更新ファイルを検証します。

1. 鍵を作る: `npx tauri signer generate -w ~/.tauri/clp.key`
2. 公開鍵（`clp.key.pub` の中身）を `src-tauri/tauri.conf.json` の `plugins.updater.pubkey` に入れる（設定済み）
3. 秘密鍵とパスワードを、リポジトリの Secrets に登録する
   - `TAURI_SIGNING_PRIVATE_KEY`: `clp.key` の中身
   - `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`: 鍵のパスワード

**秘密鍵とパスワードを失うと、既にインストールされた clp は更新できなくなります。** 安全な場所にバックアップしてください。また、秘密鍵はリポジトリに含めないでください。

### 版を出す

1. `src-tauri/tauri.conf.json` と `src-tauri/Cargo.toml` の `version` を上げる（`latest.json` の版はここから決まります）
2. コミットして push する
3. タグを打って push する

```sh
git tag v0.2.0
git push origin v0.2.0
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
