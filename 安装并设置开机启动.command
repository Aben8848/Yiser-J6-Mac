#!/bin/zsh
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")" && pwd)"
APP_SRC="$ROOT_DIR/dist/YiserJ6Bridge.app"
APP_DST="/Applications/YiserJ6Bridge.app"
LAUNCH_AGENTS_DIR="$HOME/Library/LaunchAgents"
PLIST_PATH="$LAUNCH_AGENTS_DIR/com.yiser.j6bridge.plist"
LAUNCHD_LABEL="com.yiser.j6bridge"
UID_NUM="$(id -u)"

if [ ! -d "$APP_SRC" ]; then
  echo "未找到 App，先执行构建……"
  "$ROOT_DIR/build-app.command"
fi

echo "==> 停止正在运行的旧版本"
pkill -TERM -x yiser-j6-bridge >/dev/null 2>&1 || true
sleep 1

echo "==> 安装到 /Applications"
rm -rf "$APP_DST"
ditto "$APP_SRC" "$APP_DST"
codesign --force --sign - --identifier com.yiser.j6bridge "$APP_DST"
codesign --verify --deep --strict "$APP_DST"

# 兼容用户把 App 移动到 /Applications/System 等自管理目录的情况：
# 同步更新当前常见副本，避免旧版本继续占用单实例锁。
for extra_app in "/Applications/System/YiserJ6Bridge.app"; do
  if [ -d "$extra_app" ]; then
    echo "==> 同步更新已有副本：$extra_app"
    rm -rf "$extra_app"
    ditto "$APP_DST" "$extra_app"
  fi
done

mkdir -p "$LAUNCH_AGENTS_DIR" "$HOME/Library/Logs" "$HOME/Library/Application Support/YiserJ6Bridge"

cat > "$PLIST_PATH" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>$LAUNCHD_LABEL</string>
    <key>ProgramArguments</key>
    <array>
        <string>$APP_DST/Contents/MacOS/yiser-j6-bridge</string>
    </array>
    <key>RunAtLoad</key>
    <true/>
    <key>KeepAlive</key>
    <dict>
        <key>SuccessfulExit</key>
        <false/>
    </dict>
    <key>ThrottleInterval</key>
    <integer>10</integer>
    <key>ProcessType</key>
    <string>Background</string>
    <key>LimitLoadToSessionType</key>
    <string>Aqua</string>
    <key>StandardOutPath</key>
    <string>$HOME/Library/Logs/YiserJ6Bridge.launchd.out.log</string>
    <key>StandardErrorPath</key>
    <string>$HOME/Library/Logs/YiserJ6Bridge.launchd.err.log</string>
</dict>
</plist>
EOF

echo "==> 注册 LaunchAgent（登录后自动后台运行）"
launchctl bootout "gui/$UID_NUM/$LAUNCHD_LABEL" >/dev/null 2>&1 || true
launchctl bootout "gui/$UID_NUM" "$PLIST_PATH" >/dev/null 2>&1 || true
sleep 1
launchctl enable "gui/$UID_NUM/$LAUNCHD_LABEL" >/dev/null 2>&1 || true

bootstrap_ok=0
for attempt in 1 2 3; do
  if launchctl bootstrap "gui/$UID_NUM" "$PLIST_PATH" 2>/tmp/yiser-launchctl-bootstrap.err; then
    bootstrap_ok=1
    break
  fi
  echo "第 ${attempt} 次注册未完成，等待后重试……"
  sleep 2
  launchctl bootout "gui/$UID_NUM/$LAUNCHD_LABEL" >/dev/null 2>&1 || true
  sleep 1
done

if [ "$bootstrap_ok" -ne 1 ]; then
  cat /tmp/yiser-launchctl-bootstrap.err >&2
  echo "LaunchAgent 注册失败；可重新运行本脚本，或稍后手动执行 launchctl bootstrap。" >&2
  exit 1
fi

launchctl kickstart -k "gui/$UID_NUM/$LAUNCHD_LABEL"

sleep 1
echo ""
echo "==> 当前状态"
launchctl print "gui/$UID_NUM/$LAUNCHD_LABEL" 2>/dev/null | sed -n '1,35p' || true

echo ""
echo "==> 权限设置（必须授权一次）"
echo "1. 系统设置 → 隐私与安全性 → 输入监控：允许 YiserJ6Bridge"
echo "2. 系统设置 → 隐私与安全性 → 辅助功能：允许 YiserJ6Bridge"
echo "3. 授权后可运行：launchctl kickstart -k gui/$UID_NUM/$LAUNCHD_LABEL"
echo ""
echo "日志：$HOME/Library/Logs/YiserJ6Bridge.log"
echo "配置：$HOME/Library/Application Support/YiserJ6Bridge/config.conf"

open "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility" || true
