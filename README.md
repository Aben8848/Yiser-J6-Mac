# Yiser-J6 Mac Bridge（Rust 后台版）

将 **Yiser-J6 蓝牙指环遥控器 / 懒人指环** 的触屏手势和按键转换为 macOS 键盘事件。1.2.1 默认以低内存程序坞后台 App 运行；右键程序坞图标可打开设置、切换开机启动或完全退出，也可在设置中切换为顶部菜单栏图标。设置窗口按需启动为独立进程，关闭后立即退出。

![Yiser-J6 黑色指环](docs/images/device-black.png)

## 设备介绍

Yiser-J6 是一款佩戴在手指上的蓝牙遥控器，外形为指环式控制器，正面包含方向触控区、中间播放/暂停键、1 号电源键和 2 号自定义键，顶部为 Type-C 充电口，并带有 LED 指示灯。

![Yiser-J6 按键说明](docs/images/device-labels.png)

官方图标注的主要功能包括：

| 操作区 | 官方常见功能 | 本项目在 macOS 上的处理 |
|---|---|---|
| 上 / 下 / 左 / 右 | 翻页、音量、切歌等；部分长按为系统/固件功能 | 识别滑动方向，映射为方向键或任意快捷键 |
| 中间键 | 播放/暂停、双击点赞、长按音乐控制 | 短按/双击可自定义；长按尽量保留设备原生行为 |
| 1 号 / 电源键 | 拍照录像、长按开关机 | 短按可自定义；长按保留设备/系统开关机行为 |
| 2 号键 | 短视频拍摄、自定义按键 | 可映射为截图、空格、组合键等 |
| Type-C 口 | 充电 | 本软件不占用充电口，也不依赖有线连接 |

> 不同批次固件的长按、双击和蓝牙 HID 报告可能略有差异。本项目已针对当前实测设备 `Yiser-J6` 适配；若更换固件版本后报文变化，可开启调试日志进一步适配。

![Yiser-J6 正面](docs/images/device-front.png)

![Yiser-J6 白色款](docs/images/device-white.png)

### 为什么 macOS 上“能连接但不能用”？

该设备在 macOS 上主要发送 **HID Digitizer 触屏坐标**，而不是标准键盘方向键；电源键等还会使用 Consumer Control 位图报告。macOS 可能把它识别为触屏/遥控设备，因此蓝牙显示已连接，但普通键盘映射软件无法直接收到方向键。

本程序直接读取原始 HID Report，将滑动坐标和按键报文转换为 `CGEventPost` 键盘事件，并以非独占方式打开设备，避免拦截固件和系统的原生长按行为。

技术识别信息（已省略蓝牙 MAC 地址）：

- 设备名：`Yiser-J6`
- 厂商字符串：`zhuhai_jieli`
- USB Vendor ID：`0x05AC`（十进制 `1452`）
- USB Product ID：`0x022C`（十进制 `556`）
- 主要 HID Report：
  - Report ID 1：Digitizer 坐标；
  - Report ID 2 / 5：Consumer 16-bit；
  - Report ID 3：Consumer 24-bit 位图，电源键当前按其中的位图位解析；
  - Report ID 4：标准键盘报告。

更详细的报文、阈值和手势判定见 [docs/DEVICE.md](docs/DEVICE.md)。

## 设置界面

![Yiser-J6 Bridge 设置窗口](docs/images/settings-window.png)

设置窗口支持 7 个操作区的单击/双击配置、方案导入导出、开机启动、调试日志、常驻位置切换和系统权限快捷入口。

## 已验证手势

| 指环操作 | 实际手势 | 默认动作 |
|---|---|---|
| 上键 | 手指向下滑动 | `↑` |
| 下键 | 手指向上滑动 | `↓` |
| 左键 | 手指向右滑动 | `←` |
| 右键 | 手指向左滑动 | `→` |
| 中间键 | 短按/点击 | `Space` |
| 1 号 / 电源键 | 短按释放 | 默认禁用，可自定义；长按保留设备/系统开关机行为 |
| 2 号键 | 右下角点击 | `⌘ + Shift + 5`（截图） |

> 上、下、左、右、中间、1 号/电源、2 号共 7 个按键/操作区均支持“单击”和“双击”两套动作。方向键的“单击”对应一次滑动，“双击”对应 360ms 内连续两次同向滑动。
>
> 该设备在 macOS 上主要发送 Digitizer 触屏坐标，而不是标准方向键；电源键使用 Consumer 位图 Report。本程序直接读取原始 HID Report，再转换为系统键盘事件，并且以非独占方式打开设备，不拦截固件和系统的原生长按行为。

## 系统要求

- macOS 11.0 或更高版本
- Apple Silicon（当前构建为 `arm64`）
- 蓝牙已连接 Yiser-J6
- 需授权：
  1. **输入监控**：读取 HID 原始报文；
  2. **辅助功能**：通过 `CGEventPost` 发送键盘事件。

## 快速开始

### 0. 配对蓝牙指环

1. 给 Yiser-J6 充电并开机，按设备说明书进入蓝牙配对模式。
2. 打开 macOS **系统设置 → 蓝牙**，在设备列表中找到 `Yiser-J6` 并连接。
3. 连接成功后，设备指示灯状态以说明书为准；保持指环与 Mac 在同一蓝牙范围内。
4. 如果之前连接过但状态异常，可在蓝牙列表中选择“忽略此设备”，重新配对一次。

### 1. 安装 App

优先使用发布包中的 `YiserJ6Bridge.zip`：

1. 解压后将 `YiserJ6Bridge.app` 拖入 `/Applications`。
2. 双击 `安装并设置开机启动.command`，或在终端执行：

```bash
cd /Applications  # 或解压目录
./安装并设置开机启动.command
```

如果是从源码构建，可先执行 `./build-app.command`，再运行安装脚本。

### 2. 授权

首次启动后，在 **系统设置 → 隐私与安全性** 中允许：

- **输入监控**：读取 Yiser-J6 的原始 HID 报文；
- **辅助功能**：向当前应用发送方向键、空格和组合键。

授权后重启后台服务：

```bash
launchctl kickstart -k gui/$(id -u)/com.yiser.j6bridge
```

### 3. 打开设置并配置

- 默认模式：右键程序坞中的 Yiser-J6 Bridge 图标，选择 **打开设置…**。
- 菜单栏模式：点击顶部菜单栏的指环图标，选择 **打开设置…**。
- 点击某个快捷键按钮后，按下要绑定的键或组合键；按 `Delete` 禁用，按 `Esc` 取消。
- 每个操作区都有“单击”和“双击”两列。双击判定窗口为 **360ms**：启用双击后，第一次单击会短暂等待，以便判断是否为双击；禁用双击时单击立即触发。
- 配置会自动保存，后台进程约 1 秒内热重载。

### 4. 测试

- 打开“文本编辑”“备忘录”或浏览器页面，点击输入区域获得焦点。
- 滑动方向键测试翻页/方向移动；按中间键测试空格；按 2 号键测试 `⌘ + Shift + 5` 截图。
- 若要验证全局快捷键，可先测试 `⌘ + Shift + 5`，能弹出截图工具栏说明事件发送链路正常。

### 5. 备份和迁移

在设置窗口点击 **导出方案**，保存 JSON 文件；在另一台 Mac 上点击 **导入方案** 即可恢复。导入前会校验全部快捷键，非法方案不会覆盖当前配置。

### 6. 退出或卸载

- 完全退出：右键程序坞图标或点击菜单栏菜单中的 **完全退出**。
- 取消开机启动：在设置中关闭“登录 macOS 后自动启动”，或运行 `卸载开机启动.command`。
- 卸载 App：退出后将 `/Applications/YiserJ6Bridge.app` 拖到废纸篓；配置和日志默认保留在 `~/Library` 下，需要彻底清理时可手动删除。

### 从源码构建

双击项目根目录的 `build-app.command`，或在终端执行：

```bash
./build-app.command
```

产物：

```text
dist/YiserJ6Bridge.app
dist/YiserJ6Bridge.zip
```

构建脚本会进行本机 ad-hoc 签名，并在打包成功后清理 Rust 编译缓存。安装与开机启动请使用上面的“安装 App”步骤；卸载开机启动可运行 `卸载开机启动.command`。

## 配置

配置文件路径：

```text
~/Library/Application Support/YiserJ6Bridge/config.conf
```

首次运行会自动生成。示例：

```ini
up = up
up_double = none
down = down
down_double = none
left = left
left_double = none
right = right
right_double = none
center = space
center_double = none
power = none
power_double = none
key2 = cmd+shift+5
key2_double = none
enabled = true
debug = false
menu_bar_icon = false
```

`menu_bar_icon = false` 使用低内存程序坞图标；改为 `true` 后显示顶部菜单栏图标。

旧版配置缺少 `*_double` 和 `power` 字段时会自动补全；双击和电源键单击默认禁用，避免改变原有使用习惯。

支持的动作：

```text
up down left right space return tab esc delete
home end pageup pagedown
f1 ... f12
```

支持组合键：

```ini
key2 = cmd+shift+5
center = cmd+option+p
left = ctrl+alt+left
```

不需要的按键可设置为：

```ini
key2 = none
```

配置文件保存后约 1 秒内自动重载，也可以发送 `SIGHUP`：

```bash
pkill -HUP -x yiser-j6-bridge
```

## 按键方案备份

在设置窗口点击 **导出方案**，会生成类似 `YiserJ6-按键方案.json` 的备份文件；在另一台 Mac 上点击 **导入方案** 即可恢复。导入前会校验每个快捷键，非法方案不会覆盖当前配置。也可以使用命令行备份：

```bash
yiser-j6-bridge --export-scheme "$HOME/Desktop/YiserJ6-方案.json"
yiser-j6-bridge --import-scheme "$HOME/Desktop/YiserJ6-方案.json"
```

```json
{
  "app": "Yiser-J6 Bridge",
  "version": 1,
  "mappings": {
    "up": "up",
    "up_double": "none",
    "down": "down",
    "down_double": "none",
    "left": "left",
    "left_double": "none",
    "right": "right",
    "right_double": "none",
    "center": "space",
    "center_double": "none",
    "power": "none",
    "power_double": "none",
    "key2": "cmd+shift+5",
    "key2_double": "none"
  },
  "settings": {
    "enabled": true,
    "debug": false,
    "menu_bar_icon": false,
    "launch_at_login": true
  }
}
```

## 日志与排障

日志文件：

```text
~/Library/Logs/YiserJ6Bridge.log
```

LaunchAgent 的标准输出/错误：

```text
~/Library/Logs/YiserJ6Bridge.launchd.out.log
~/Library/Logs/YiserJ6Bridge.launchd.err.log
```

常见情况：

- 日志出现 `HID manager open result=-536870174` 或 `打开 Yiser-J6，result=-536870174`：先在“输入监控”中授权；1.1.1 起会持续重试枚举和打开设备，通常授权后无需重启，若仍未恢复再执行 `launchctl kickstart -k gui/$(id -u)/com.yiser.j6bridge`。
- 日志出现“尚未授予辅助功能权限”：在“辅助功能”中授权；`AXIsProcessTrusted` 会动态读取，通常无需重启，若按键仍不发送再重启服务。
- 授权后仍无反应：删除对应权限条目，将 `/Applications/YiserJ6Bridge.app` 拖入“输入监控”和“辅助功能”列表，再重启服务。
- 重新构建并替换 App 后，TCC 可能要求重新授权；这是 ad-hoc 签名和系统权限机制导致的。若系统设置中出现多个 `YiserJ6Bridge`，只保留 `/Applications/YiserJ6Bridge.app` 对应的条目。
- 若在企业微信、浏览器等应用中按方向键或空格没有可见变化，请先点击文本框/列表区域使其获得焦点；`cmd+shift+5` 是全局快捷键，可用于验证事件是否送达系统。
- 若系统中同时运行旧 Swift 版，请先退出旧版，避免两个进程同时读取 HID。Rust 版已有单实例锁，但旧版不受该锁管理。

## 资源占用

1.2.1 起采用“常驻核心 + 按需设置进程”的结构，仍为纯 Rust + macOS 系统框架实现，没有 Electron、Tauri、WebView 或 async runtime：

- release 可执行文件约 **462 KB**；
- 仅链接 CoreFoundation、IOKit、CoreGraphics、ApplicationServices、AppKit、Foundation 等系统框架；
- 空闲 CPU 为 **0.0%**；
- 默认使用**程序坞图标**：常驻进程的 `footprint` 实测约 **12 MB**；右键程序坞图标可打开设置或完全退出；
- 设置窗口在独立进程中打开，窗口打开时约 **54–58 MB**，关闭窗口后设置进程立即退出，内存全部归还；
- 如必须显示顶部菜单栏图标，可在设置中切换为“菜单栏”。macOS 26/27 的 `NSStatusItem` 会初始化 AppKit/Metal 状态栏窗口，实测常驻 `footprint` 约 **41 MB**，这是系统界面框架成本，不是 HID 或按键逻辑泄漏；
- 不做轮询式键盘扫描，HID 事件由独立线程的 RunLoop 接收；管理器或设备打开失败时会持续重试，并在管理器恢复后主动枚举设备。

配置保存后，常驻进程通过配置文件修改时间自动热重载，不需要重启服务。

## 开发与验证

```bash
cargo build --release
cargo test --release
cargo run -- --dry-run
cargo run -- --show-settings
```

`--dry-run` 会识别手势并记录 `would send ...`，但不会发送真实按键；`--show-settings` 启动时直接打开设置窗口，便于调试。

构建缓存默认放在：

```text
~/Library/Caches/YiserJ6Bridge/target
```

这样同步盘项目目录中不会产生大量 `target/` 文件。`build-app.command` 在 App 打包和签名成功后会自动执行 `cargo clean`，避免多次构建积累近 1GB 编译中间文件；如果需要频繁增量编译，可保留缓存：

```bash
KEEP_BUILD_CACHE=1 ./build-app.command
```

直接执行 `cargo build --release` 不会自动清理。如需改回项目内缓存：

```bash
CARGO_TARGET_DIR=./target cargo build --release
```

通过现成的 `YiserJ6Bridge.zip` 或安装脚本安装时，不会生成 Rust 编译缓存；只有从源码重新构建才会产生。

## 目录说明

```text
src/main.rs                  Rust 后台核心：HID、手势、配置、事件发送、信号与 RunLoop
src/ui.rs                    原生 AppKit 程序坞/菜单栏、设置窗口、快捷键捕获和方案导入导出
packaging/AppIcon.icns       由指环截图生成的 macOS 图标
packaging/Info.plist         App 元数据；运行时按设置切换程序坞/菜单栏激活策略
build-app.command            构建、签名、生成 zip
安装并设置开机启动.command    安装到 /Applications 并注册 LaunchAgent
卸载开机启动.command          停止并移除 LaunchAgent
legacy-swift/                已验证的 Swift/AppKit 旧版，保留作行为对照
archive/                     旧 Swift 版 zip 备份
dist/                        构建产物
```

## 隐私说明

程序只在本机读取 HID 输入并发送键盘事件，不包含网络代码，不上传设备信息、按键记录或日志。
