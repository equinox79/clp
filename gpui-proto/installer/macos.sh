#!/bin/bash
# macOS 版を組み立てる: clp.app、アプリ内の更新用の clp_aarch64.app.tar.gz、配布用の clp_<版>_aarch64.dmg。
# .app の中身・Bundle ID・tar.gz の形は Tauri 版と同じ（Tauri 版の利用者もアプリ内の更新でそのまま移れる）。
# 使い方: gpui-proto/installer/macos.sh [出力先フォルダ（既定: gpui-proto/target/dist）]
# 署名はアドホック（ad-hoc）だけ。Apple の公証はしていない
set -euo pipefail
cd "$(dirname "$0")/.."

ARCH=$(uname -m)
[ "$ARCH" = arm64 ] && ARCH=aarch64
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
OUT=${1:-target/dist}
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)

cargo build --release

WORK=target/bundle
APP="$WORK/clp.app"
rm -rf "$WORK" && mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp target/release/clp "$APP/Contents/MacOS/clp"
cp ../src-tauri/icons/icon.icns "$APP/Contents/Resources/icon.icns"

cat > "$APP/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key><string>English</string>
  <key>CFBundleName</key><string>clp</string>
  <key>CFBundleDisplayName</key><string>clp</string>
  <key>CFBundleIdentifier</key><string>local.clp.app</string>
  <key>CFBundleExecutable</key><string>clp</string>
  <key>CFBundleIconFile</key><string>icon.icns</string>
  <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>CFBundleVersion</key><string>$VERSION</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <!-- メニューバーにだけ常駐する（Dock に出さない） -->
  <key>LSUIElement</key><true/>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
EOF

codesign --force --sign - "$APP"

# アプリ内の更新用（中身は clp.app。latest.json の darwin-aarch64 から指す）
# macOS の tar は拡張属性を ._clp.app のような別ファイルにして混ぜる。更新のときに .app と取り違えるので、入れない
COPYFILE_DISABLE=1 tar --no-xattrs --no-mac-metadata -czf "$OUT/clp_${ARCH}.app.tar.gz" -C "$WORK" clp.app

# 配布用の dmg（clp.app と「アプリケーション」へのリンク）
DMG_SRC="$WORK/dmg"
mkdir -p "$DMG_SRC"
cp -R "$APP" "$DMG_SRC/"
ln -s /Applications "$DMG_SRC/Applications"
rm -f "$OUT/clp_${VERSION}_${ARCH}.dmg"
hdiutil create -volname clp -srcfolder "$DMG_SRC" -ov -format UDZO "$OUT/clp_${VERSION}_${ARCH}.dmg" >/dev/null

echo "作成:"
ls -l "$OUT"
