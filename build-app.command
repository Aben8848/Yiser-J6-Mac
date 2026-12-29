#!/bin/zsh
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")" && pwd)"
cd "$ROOT_DIR"

if ! command -v cargo >/dev/null 2>&1 && [ -f "$HOME/.cargo/env" ]; then
  # shellcheck disable=SC1091
  source "$HOME/.cargo/env"
fi

export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$HOME/Library/Caches/YiserJ6Bridge/target}"

echo "==> 编译 Rust release 版本（原生 AppKit 菜单栏界面）"
cargo build --release

APP_DIR="$ROOT_DIR/dist/YiserJ6Bridge.app"
ZIP_PATH="$ROOT_DIR/dist/YiserJ6Bridge.zip"

echo "==> 组装后台 App 包"
rm -rf "$APP_DIR"
mkdir -p "$APP_DIR/Contents/MacOS" "$APP_DIR/Contents/Resources"
cp "$CARGO_TARGET_DIR/release/yiser-j6-bridge" "$APP_DIR/Contents/MacOS/yiser-j6-bridge"
cp "$ROOT_DIR/packaging/Info.plist" "$APP_DIR/Contents/Info.plist"
cp "$ROOT_DIR/packaging/AppIcon.icns" "$APP_DIR/Contents/Resources/AppIcon.icns"
cp "$ROOT_DIR/packaging/settings-icon.png" "$APP_DIR/Contents/Resources/settings-icon.png"
cp "$ROOT_DIR/packaging/status-icon.png" "$APP_DIR/Contents/Resources/status-icon.png"
cp "$ROOT_DIR/packaging/config.conf.example" "$APP_DIR/Contents/Resources/config.conf.example"
printf 'APPL????' > "$APP_DIR/Contents/PkgInfo"
chmod 755 "$APP_DIR/Contents/MacOS/yiser-j6-bridge"

echo "==> 使用本机 ad-hoc 签名（TCC 权限按 Bundle ID 记录）"
codesign --force --sign - --identifier com.yiser.j6bridge "$APP_DIR"
codesign --verify --deep --strict "$APP_DIR"

echo "==> 生成 zip"
rm -f "$ZIP_PATH"
ditto -c -k --keepParent "$APP_DIR" "$ZIP_PATH"

if [ "${KEEP_BUILD_CACHE:-0}" != "1" ]; then
  echo "==> 清理 Rust 编译缓存（设置 KEEP_BUILD_CACHE=1 可保留增量缓存）"
  cargo clean
fi

echo ""
echo "构建完成："
echo "  App: $APP_DIR"
echo "  Zip: $ZIP_PATH"
echo "  二进制大小: $(ls -lh "$APP_DIR/Contents/MacOS/yiser-j6-bridge" | awk '{print $5}')"
