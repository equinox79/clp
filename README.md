<p align="center">
  <img src="docs/assets/hero-ja.png" alt="clp — 軽快なクリップボード履歴ツール" width="860">
</p>

<p align="center">
  <a href="https://github.com/equinox79/clp/releases/latest"><img src="https://img.shields.io/github/v/release/equinox79/clp?label=release" alt="最新版"></a>
  <img src="https://img.shields.io/badge/platform-Windows%20%7C%20macOS-blue" alt="Windows | macOS">
  <a href="LICENSE"><img src="https://img.shields.io/github/license/equinox79/clp" alt="MIT License"></a>
</p>

<p align="center">
  <a href="https://github.com/equinox79/clp/releases/latest"><b>ダウンロード</b></a> ·
  <a href="https://equinox79.github.io/clp/">紹介ページ（デモあり）</a> ·
  <a href="guide/ja/usage.md">使い方</a>
</p>

<p align="center"><b>日本語</b> · <a href="README.en.md">English</a></p>

# clp

テキストと画像に対応した、軽快なクリップボード履歴ツールです（Windows / macOS）。
コピーしたものを自動で記録し、ホットキーで呼び出した窓で検索して、そのまま前のアプリへ貼り付けます。

## できること

- **すぐ呼び出して、すぐ貼る** — `Ctrl+Alt+V`（macOS は `⌃⌥V`）で窓を開き、`Enter` で直前のアプリへ貼り付け。`Alt+数字` で上から10件を即貼り付け。
- **日本語に強い検索** — スペース区切りの AND 検索。全角/半角、大文字/小文字、ひらがな/カタカナを区別しません。
- **絞り込み検索**（Windows） — `app:chrome` `type:url` `date:7d` `re:正規表現` を語と組み合わせられます。一覧には一致した周辺の文字が出て、プレビューでも強調されます。
- **画像の履歴** — スクリーンショットや画像のコピーも記録。サムネイル付きの一覧と大きなプレビューで選べます。
- **画像の中の文字を検索**（Windows） — Windows 標準の OCR で画像の文字を読み取り、書いてある文字で画像を探せます。`Shift+Enter` で読み取った文字を貼り付け。
- **定型文** — 最大30個。`{date}` `{clipboard}` などの変数も使えます。
- **整えて貼る** — 前後の空白を除く、1行にまとめる、大文字/小文字にする。
- **見えない文字が見える** — プレビューで改行・タブ・行末の空白・全角空白などを記号で表示。
- **残したくないものは残さない** — 除外するアプリ、記録の一時停止、パスワードマネージャーのコピー除外、カード番号・秘密鍵・トークンの自動除外（Windows）、任意の[安全フィルター](guide/ja/settings.md#安全フィルター)。
- **好みに合わせて** — テーマ（ライト7種・ダーク3種）、すりガラス、キー割り当ての変更、8言語（追加も可能）。
- **軽くて、手元だけで完結** — Rust + [GPUI](https://www.gpui.rs/)（GPU で描く UI）で、WebView を使いません（Windows / macOS とも）。履歴は端末内の SQLite に保存し、外部へは送りません。アプリ内アップデートに対応。

実際の動きは[紹介ページのデモ](https://equinox79.github.io/clp/)でブラウザから試せます。

## インストール

[Releases](https://github.com/equinox79/clp/releases/latest) から最新版をダウンロードします。

| OS | ファイル |
|---|---|
| Windows | `clp_x.y.z_x64-setup.exe`（インストーラ・管理者権限不要）または `clp.exe`（単体版） |
| macOS（Apple Silicon） | `clp_x.y.z_aarch64.dmg` |

- Windows で SmartScreen の警告が出たら「詳細情報」→「実行」。
- macOS は初回に右クリック →「開く」で起動し、「プライバシーとセキュリティ → アクセシビリティ」で clp を許可します。

詳しくは [インストールとアップデート](guide/ja/install.md) を見てください。

## 使い方

1. clp を起動すると、タスクトレイ（macOS はメニューバー）に常駐します。
2. `Ctrl+Alt+V`（macOS は `⌃⌥V`）で窓を開きます。
3. 文字を打って絞り込み、`Enter` で貼り付けます。`Tab` で 履歴 → 画像 → 定型文 を切り替えます。

## ドキュメント

| | |
|---|---|
| [インストールとアップデート](guide/ja/install.md) | Windows / macOS への導入、アプリ内アップデート、アンインストール |
| [使い方](guide/ja/usage.md) | キー操作の一覧、検索、画像履歴、定型文と変数 |
| [設定とデータ](guide/ja/settings.md) | 設定項目、安全フィルター、バックアップ、言語の追加、データの場所、プライバシー |
| [トラブルシューティング](guide/ja/troubleshooting.md) | macOS で開けない、貼り付けできない、警告が出る など |
| [開発者向け](guide/ja/development.md) | ビルド、コードの構成、テスト、リリース手順 |

## 開発に参加する

Windows 版・macOS 版とも Rust + GPUI（`gpui-proto/`）で作っています。OS ごとに違うのはホットキー・窓の位置・貼り付けなどの一部だけ（`win.rs` / `mac.rs`）です。

```powershell
cd gpui-proto
cargo run --release
```

ビルドに必要なもの、コードの構成、リリースの流れは [開発者向け](guide/ja/development.md) にまとめています。不具合や要望は [Issues](https://github.com/equinox79/clp/issues) へどうぞ。

## ライセンス

[MIT License](LICENSE)

安全フィルターの単語リストは [LDNOOBW](https://github.com/LDNOOBW/List-of-Dirty-Naughty-Obscene-and-Otherwise-Bad-Words)（CC BY 4.0）、画像モデルは [Marqo の画像分類モデル](https://huggingface.co/Marqo/nsfw-image-detection-384)（Apache-2.0）を使っています。
