#!/bin/zsh
set -euo pipefail

PLIST="$HOME/Library/LaunchAgents/com.yiser.j6bridge.legacy.plist"

launchctl unload "$PLIST" 2>/dev/null || true
rm -f "$PLIST"

echo "已卸载 Yiser-J6 Bridge 开机启动。"
