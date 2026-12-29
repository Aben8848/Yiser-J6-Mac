# Yiser-J6 Mac Bridge

把 Yiser-J6 蓝牙指环在 macOS 上发出的触屏滑动/点击，转换为 Mac 的方向键、空格和自定义快捷键。

## 已确认的问题

Yiser-J6 在 macOS 上会被识别为 `BLE HID Keyboard`，但它的方向键、中间键和 2 号键主要发送的是 **HID Digitizer 触屏坐标报文**，不是标准方向键：

- 上键：手指向下滑动的触屏手势
- 下键：手指向上滑动的触屏手势
- 左键：手指向右滑动的触屏手势
- 右键：手指向左滑动的触屏手势
- 中间键：屏幕中央点击
- 2 号键：屏幕右下方点击
- 1 号键：标准“音量减”消费码

Windows/Android/iOS 可以把这些触屏手势解释成翻页、滑动或拍照；macOS 不把这类 Digitizer 报文当作鼠标/触控板操作，因此会出现“已连接但不能用”。

## 安装和启动

1. 打开 `YiserJ6Bridge.app`。
2. 首次启动时，在“系统设置 → 隐私与安全性”中允许：
   - **输入监控**：读取指环报文。
   - **辅助功能**：发送方向键、空格等按键。
3. 授权后退出 App（菜单栏右侧 `J6` → 退出），再重新打开。
4. 确认菜单栏出现 `J6`，日志中出现 `已打开 Yiser-J6，result=0`。

如果系统没有弹出授权窗口，可点菜单栏 `J6` 中的：

- “打开输入监控设置”
- “打开辅助功能设置”

## 默认按键映射

| 指环操作 | Mac 动作 |
|---|---|
| 上键 | `↑` |
| 下键 | `↓` |
| 左键 | `←` |
| 右键 | `→` |
| 中间键 | `空格`，通常是播放/暂停 |
| 2 号键 | `⌘⇧5`，打开截图 |
| 1 号键 | 系统音量减（设备本身发送标准音量码） |

在视频网页、浏览器、PDF、图片查看器等支持方向键或空格的应用中可直接使用。不同 App 对方向键的定义不同：例如视频网站可能用上下键切换视频，PDF/文档可能需要 PageUp/PageDown。

## 修改映射

点击菜单栏 `J6` → “打开配置文件”，编辑：

`~/Library/Application Support/YiserJ6Bridge/config.json`

保存后点击 `J6` → “重新加载配置”。

示例：把上下键改成 PageUp/PageDown：

```json
{
  "upButton": { "type": "key", "key": "pageup" },
  "downButton": { "type": "key", "key": "pagedown" },
  "leftButton": { "type": "key", "key": "left" },
  "rightButton": { "type": "key", "key": "right" },
  "centerButton": { "type": "key", "key": "space" },
  "key2Button": { "type": "key", "key": "none" }
}
```

支持的常用键名：

- 方向键：`up`、`down`、`left`、`right`
- 翻页：`pageup`、`pagedown`、`home`、`end`
- 其他：`space`、`return`、`tab`、`esc`、`delete`
- 组合键：`cmd+shift+5`、`cmd+option+p`、`ctrl+alt+left`

修饰键可写 `cmd`/`command`、`option`/`alt`、`ctrl`/`control`、`shift`。

## 开机自动启动

双击 `install-login-item.command`。它会创建：

`~/Library/LaunchAgents/com.yiser.j6bridge.legacy.plist`

如需取消，双击 `uninstall-login-item.command`。

## 日志和诊断

日志文件：

`~/Library/Logs/YiserJ6Bridge.log`

菜单栏 `J6` → “打开日志”可直接查看。

如果需要查看原始 HID 报文，可在终端运行：

```bash
swift YiserJ6-Diagnostic.swift
```

然后按指环按键；脚本会打印 report ID、触屏坐标和消费码。

## 限制

- 本工具只在本机处理 Yiser-J6 的 HID 报文，不联网、不上传按键内容。
- 手机专用的“点赞”“短视频拍摄”等功能依赖具体 App 和 iOS/Android 触屏坐标；在 Mac 上只能转换为该 App 支持的键盘快捷键或自定义快捷键。
- 1 号键发送的是系统音量减，macOS 会直接处理；本工具默认不拦截它。
- 如果 macOS 升级后授权失效，需要重新在“输入监控”和“辅助功能”中授权，必要时删除旧条目后重新打开 App。
