#!/bin/zsh
set -euo pipefail

DIR="$(cd "$(dirname "$0")" && pwd)"
PLIST="$HOME/Library/LaunchAgents/com.yiser.j6bridge.legacy.plist"
EXECUTABLE="$DIR/YiserJ6Bridge.app/Contents/MacOS/YiserJ6Bridge"

mkdir -p "$HOME/Library/LaunchAgents"

cat > "$PLIST" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>com.yiser.j6bridge.legacy</string>
    <key>ProgramArguments</key>
    <array>
        <string>$EXECUTABLE</string>
    </array>
    <key>RunAtLoad</key>
    <true/>
    <key>KeepAlive</key>
    <false/>
    <key>StandardOutPath</key>
    <string>$HOME/Library/Logs/YiserJ6Bridge.launchd.log</string>
    <key>StandardErrorPath</key>
    <string>$HOME/Library/Logs/YiserJ6Bridge.launchd.log</string>
</dict>
</plist>
EOF

launchctl unload "$PLIST" 2>/dev/null || true
launchctl load "$PLIST"

echo "已安装开机启动：$PLIST"
echo "如首次运行，请在系统设置中授予输入监控和辅助功能权限。"
