#!/bin/zsh
set -euo pipefail

LAUNCHD_LABEL="com.yiser.j6bridge"
PLIST_PATH="$HOME/Library/LaunchAgents/com.yiser.j6bridge.plist"
UID_NUM="$(id -u)"

echo "==> 停止并卸载开机启动项"
launchctl bootout "gui/$UID_NUM/$LAUNCHD_LABEL" >/dev/null 2>&1 || true
rm -f "$PLIST_PATH"
pkill -x yiser-j6-bridge >/dev/null 2>&1 || true

echo "已停止后台进程并移除 LaunchAgent。"
echo "App 仍保留在 /Applications/YiserJ6Bridge.app；如需删除，请手动移入废纸篓。"
echo "配置和日志保留在："
echo "  $HOME/Library/Application Support/YiserJ6Bridge/"
echo "  $HOME/Library/Logs/YiserJ6Bridge.log"
