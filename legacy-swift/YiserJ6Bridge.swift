import AppKit
import ApplicationServices
import IOKit
import IOKit.hid

struct Action: Codable {
    var type: String?
    var key: String?
    var description: String?

    init(type: String = "key", key: String? = nil, description: String? = nil) {
        self.type = type
        self.key = key
        self.description = description
    }
}

struct BridgeConfig: Codable {
    var upButton: Action?
    var downButton: Action?
    var leftButton: Action?
    var rightButton: Action?
    var centerButton: Action?
    var key2Button: Action?
    var unknownTap: Action?
    var debug: Bool?

    static func `default`() -> BridgeConfig {
        BridgeConfig(
            upButton: Action(key: "up", description: "上翻页/上一个视频"),
            downButton: Action(key: "down", description: "下翻页/下一个视频"),
            leftButton: Action(key: "left", description: "左翻页/上一个"),
            rightButton: Action(key: "right", description: "右翻页/下一个"),
            centerButton: Action(key: "space", description: "播放/暂停"),
            key2Button: Action(key: "cmd+shift+5", description: "2号键：默认打开截图，可在 config.json 修改"),
            unknownTap: Action(key: "space", description: "未识别点击的兜底动作"),
            debug: false
        )
    }
}

final class KeySender {
    static let shared = KeySender()

    private let namedKeyCodes: [String: CGKeyCode] = [
        "up": 126, "uparrow": 126,
        "down": 125, "downarrow": 125,
        "left": 123, "leftarrow": 123,
        "right": 124, "rightarrow": 124,
        "space": 49, "spacebar": 49,
        "return": 36, "enter": 36,
        "tab": 48,
        "esc": 53, "escape": 53,
        "delete": 51, "backspace": 51,
        "forwarddelete": 117,
        "home": 115,
        "pageup": 116, "pgup": 116,
        "end": 119,
        "pagedown": 121, "pgdn": 121,
        "f1": 122, "f2": 120, "f3": 99, "f4": 118,
        "f5": 96, "f6": 97, "f7": 98, "f8": 100,
        "f9": 101, "f10": 109, "f11": 103, "f12": 111
    ]

    private let letterKeyCodes: [Character: CGKeyCode] = [
        "a": 0, "s": 1, "d": 2, "f": 3, "h": 4, "g": 5, "z": 6, "x": 7,
        "c": 8, "v": 9, "b": 11, "q": 12, "w": 13, "e": 14, "r": 15,
        "y": 16, "t": 17, "o": 31, "u": 32, "i": 34, "p": 35, "l": 37,
        "j": 38, "k": 40, "n": 45, "m": 46
    ]

    private let digitKeyCodes: [Character: CGKeyCode] = [
        "0": 29, "1": 18, "2": 19, "3": 20, "4": 21,
        "5": 23, "6": 22, "7": 26, "8": 28, "9": 25
    ]

    func parse(_ spec: String) -> (CGKeyCode, CGEventFlags, String)? {
        let parts = spec.lowercased().split(separator: "+").map { $0.trimmingCharacters(in: .whitespaces) }
        guard let base = parts.last, !base.isEmpty else { return nil }

        var flags: CGEventFlags = []
        for modifier in parts.dropLast() {
            switch modifier {
            case "cmd", "command", "⌘":
                flags.insert(.maskCommand)
            case "ctrl", "control", "⌃":
                flags.insert(.maskControl)
            case "opt", "option", "alt", "⌥":
                flags.insert(.maskAlternate)
            case "shift", "⇧":
                flags.insert(.maskShift)
            default:
                return nil
            }
        }

        if let code = namedKeyCodes[base] {
            return (code, flags, base)
        }

        if base.count == 1, let char = base.first {
            if let code = letterKeyCodes[char] ?? digitKeyCodes[char] {
                return (code, flags, base)
            }
            return (0, flags, base)
        }

        return nil
    }

    func send(_ action: Action, dryRun: Bool) -> String {
        guard let type = action.type?.lowercased(), type != "none" else {
            return "skipped (none)"
        }
        guard let spec = action.key, !spec.isEmpty else {
            return "skipped (empty key)"
        }
        guard let parsed = parse(spec) else {
            return "ERROR: unsupported key specification: \(spec)"
        }

        let (keyCode, flags, base) = parsed
        if dryRun {
            return "dry-run would send \(spec) [code=\(keyCode), flags=\(flags.rawValue)]"
        }

        guard AXIsProcessTrusted() else {
            return "ERROR: 辅助功能权限未授予，无法发送 \(spec)"
        }

        let source = CGEventSource(stateID: .hidSystemState)
        guard let down = CGEvent(keyboardEventSource: source, virtualKey: keyCode, keyDown: true),
              let up = CGEvent(keyboardEventSource: source, virtualKey: keyCode, keyDown: false) else {
            return "ERROR: cannot create event for \(spec)"
        }

        if keyCode == 0, base.count == 1, let scalar = base.first?.utf16.first {
            var chars = [UniChar](repeating: scalar, count: 1)
            down.keyboardSetUnicodeString(stringLength: chars.count, unicodeString: &chars)
            up.keyboardSetUnicodeString(stringLength: chars.count, unicodeString: &chars)
        }

        down.flags = flags
        up.flags = flags
        down.post(tap: .cghidEventTap)
        usleep(12_000)
        up.post(tap: .cghidEventTap)
        return "sent \(spec)"
    }
}

final class YiserHIDBridge {
    private let manager: IOHIDManager
    private var reportBuffer = [UInt8](repeating: 0, count: 128)
    private weak var appDelegate: AppDelegate?
    private var retryTimer: Timer?
    var lastOpenResult: IOReturn = kIOReturnSuccess

    private struct TouchState {
        var active = false
        var startX = 0
        var startY = 0
        var lastX = 0
        var lastY = 0
        var startTime = Date()
        var points = 0
    }

    private var touch = TouchState()

    init(appDelegate: AppDelegate) {
        self.appDelegate = appDelegate
        manager = IOHIDManagerCreate(kCFAllocatorDefault, IOOptionBits(kIOHIDOptionsTypeNone))
        let matching: CFDictionary = [
            kIOHIDVendorIDKey: 0x05AC,
            kIOHIDProductIDKey: 0x022C
        ] as CFDictionary
        IOHIDManagerSetDeviceMatching(manager, matching)

        let context = Unmanaged.passUnretained(self).toOpaque()
        IOHIDManagerRegisterDeviceMatchingCallback(manager, { context, _, _, device in
            Unmanaged<YiserHIDBridge>.fromOpaque(context!).takeUnretainedValue().open(device)
        }, context)
        IOHIDManagerRegisterDeviceRemovalCallback(manager, { context, _, _, _ in
            let bridge = Unmanaged<YiserHIDBridge>.fromOpaque(context!).takeUnretainedValue()
            bridge.appDelegate?.log("Yiser-J6 已断开")
        }, context)

        IOHIDManagerScheduleWithRunLoop(manager, CFRunLoopGetCurrent(), CFRunLoopMode.defaultMode.rawValue)
        lastOpenResult = IOHIDManagerOpen(manager, IOOptionBits(kIOHIDOptionsTypeNone))
        appDelegate.log("HID manager open result=\(lastOpenResult)")
        if lastOpenResult != kIOReturnSuccess {
            retryTimer = Timer.scheduledTimer(withTimeInterval: 3.0, repeats: true) { [weak self] _ in
                self?.retryOpen()
            }
        }
    }

    private func retryOpen() {
        lastOpenResult = IOHIDManagerOpen(manager, IOOptionBits(kIOHIDOptionsTypeNone))
        appDelegate?.log("重试 HID manager open result=\(lastOpenResult)")
        if lastOpenResult == kIOReturnSuccess {
            retryTimer?.invalidate()
            retryTimer = nil
        }
    }

    private func open(_ device: IOHIDDevice) {
        let name = IOHIDDeviceGetProperty(device, kIOHIDProductKey as CFString) as? String ?? "unknown"
        let result = IOHIDDeviceOpen(device, IOOptionBits(kIOHIDOptionsTypeNone))
        appDelegate?.log("已打开 \(name)，result=\(result)")

        let context = Unmanaged.passUnretained(self).toOpaque()
        IOHIDDeviceRegisterInputReportCallback(
            device,
            &reportBuffer,
            reportBuffer.count,
            YiserHIDBridge.inputReportCallback,
            context
        )
    }

    private static let inputReportCallback: IOHIDReportCallback = { context, _, _, _, reportID, report, reportLength in
        guard let context = context else { return }
        let bridge = Unmanaged<YiserHIDBridge>.fromOpaque(context).takeUnretainedValue()
        bridge.handleReport(reportID: reportID, length: reportLength, report: report)
    }

    private func handleReport(reportID: UInt32, length: CFIndex, report: UnsafeMutablePointer<UInt8>?) {
        guard let report = report, length > 0 else { return }
        let data = Array(UnsafeBufferPointer(start: report, count: length))

        if reportID == 1, data.count >= 6 {
            handleTouch(data)
            return
        }

        if appDelegate?.config.debug == true {
            let hex = data.map { String(format: "%02X", $0) }.joined(separator: " ")
            appDelegate?.log("debug report id=\(reportID) \(hex)")
        }
    }

    private func handleTouch(_ data: [UInt8]) {
        let flags = data[1]
        let tip = flags & 1
        let x = Int(data[2]) | (Int(data[3]) << 8)
        let y = Int(data[4]) | (Int(data[5]) << 8)

        if tip == 1 {
            if !touch.active {
                touch = TouchState(active: true, startX: x, startY: y, lastX: x, lastY: y, startTime: Date(), points: 1)
            } else {
                touch.lastX = x
                touch.lastY = y
                touch.points += 1
            }
            return
        }

        guard touch.active else { return }
        touch.lastX = x
        touch.lastY = y
        finalizeTouch()
    }

    private func finalizeTouch() {
        let dx = touch.lastX - touch.startX
        let dy = touch.lastY - touch.startY
        let distance = hypot(Double(dx), Double(dy))
        let duration = Date().timeIntervalSince(touch.startTime)
        let state = touch
        touch = TouchState()

        let action: Action?
        let gestureName: String

        if distance >= 120 {
            if abs(dy) >= abs(dx) {
                if dy > 0 {
                    action = appDelegate?.config.upButton
                    gestureName = "上键：手指向下滑动（上翻页）"
                } else {
                    action = appDelegate?.config.downButton
                    gestureName = "下键：手指向上滑动（下翻页）"
                }
            } else {
                if dx > 0 {
                    action = appDelegate?.config.leftButton
                    gestureName = "左键：手指向右滑动（左翻页）"
                } else {
                    action = appDelegate?.config.rightButton
                    gestureName = "右键：手指向左滑动（右翻页）"
                }
            }
        } else {
            let key2Distance = hypot(Double(state.lastX - 420), Double(state.lastY - 850))
            if key2Distance <= 180 {
                action = appDelegate?.config.key2Button
                gestureName = "2号键点击 @(\(state.lastX),\(state.lastY))"
            } else {
                action = appDelegate?.config.centerButton ?? appDelegate?.config.unknownTap
                gestureName = "中间键点击 @(\(state.lastX),\(state.lastY))"
            }
        }

        appDelegate?.log(String(format: "%@ dx=%d dy=%d dist=%.0f dur=%.2fs", gestureName, dx, dy, distance, duration))
        if let action = action {
            let result = KeySender.shared.send(action, dryRun: appDelegate?.dryRun ?? false)
            appDelegate?.log("  -> \(result)")
        }
    }
}

final class AppDelegate: NSObject, NSApplicationDelegate {
    var config = BridgeConfig.default()
    var dryRun = false
    private var bridge: YiserHIDBridge?
    private var statusItem: NSStatusItem?
    private var configURL: URL!
    private var logURL: URL!
    private var permissionItem: NSMenuItem!

    func applicationDidFinishLaunching(_ notification: Notification) {
        let arguments = CommandLine.arguments
        dryRun = arguments.contains("--dry-run")

        let fileManager = FileManager.default
        let appSupport = fileManager.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
            .appendingPathComponent("YiserJ6Bridge", isDirectory: true)
        try? fileManager.createDirectory(at: appSupport, withIntermediateDirectories: true)
        configURL = appSupport.appendingPathComponent("config.json")

        let logs = fileManager.urls(for: .libraryDirectory, in: .userDomainMask)[0]
            .appendingPathComponent("Logs", isDirectory: true)
        try? fileManager.createDirectory(at: logs, withIntermediateDirectories: true)
        logURL = logs.appendingPathComponent("YiserJ6Bridge.log")

        loadConfig()
        setupStatusItem()
        requestAccessibility()
        bridge = YiserHIDBridge(appDelegate: self)

        log("Yiser-J6 Bridge 已启动\(dryRun ? "（dry-run，不发送按键）" : "")")
        if !AXIsProcessTrusted() {
            log("警告：尚未授予辅助功能权限，能读取设备但不能发送按键。")
        }
        DispatchQueue.main.asyncAfter(deadline: .now() + 1.0) { [weak self] in
            self?.showPermissionAlertIfNeeded()
        }
    }

    func showPermissionAlertIfNeeded() {
        let accessibilityOK = AXIsProcessTrusted()
        let inputMonitoringOK = bridge?.lastOpenResult == kIOReturnSuccess
        guard !accessibilityOK || !inputMonitoringOK else { return }

        NSApp.activate(ignoringOtherApps: true)
        let alert = NSAlert()
        alert.messageText = "需要系统权限才能正常工作"
        alert.informativeText = """
        请在“系统设置 → 隐私与安全性”中允许 YiserJ6Bridge：

        1. 输入监控：用于读取 Yiser-J6 的滑动和点击报文。
        2. 辅助功能：用于把操作转换为方向键、空格等按键。

        授权后请退出并重新打开本 App。
        """
        alert.alertStyle = .warning
        alert.addButton(withTitle: "打开隐私与安全性")
        alert.addButton(withTitle: "稍后")
        if alert.runModal() == .alertFirstButtonReturn {
            openSecuritySettings()
        }
    }

    func loadConfig() {
        let decoder = JSONDecoder()
        do {
            let data = try Data(contentsOf: configURL)
            config = try decoder.decode(BridgeConfig.self, from: data)
            log("已加载配置：\(configURL.path)")
        } catch {
            config = .default()
            let encoder = JSONEncoder()
            encoder.outputFormatting = [.prettyPrinted, .sortedKeys]
            if let data = try? encoder.encode(config) {
                try? data.write(to: configURL)
            }
            log("未找到有效配置，已写入默认配置：\(configURL.path)")
        }
    }

    func setupStatusItem() {
        statusItem = NSStatusBar.system.statusItem(withLength: NSStatusItem.variableLength)
        statusItem?.button?.title = "J6"
        statusItem?.button?.toolTip = "Yiser-J6 Mac Bridge"

        let menu = NSMenu()
        let titleItem = NSMenuItem(title: "Yiser-J6 Bridge 运行中", action: nil, keyEquivalent: "")
        titleItem.isEnabled = false
        menu.addItem(titleItem)
        menu.addItem(.separator())

        permissionItem = NSMenuItem(title: "", action: #selector(openAccessibilitySettings), keyEquivalent: "")
        permissionItem.target = self
        menu.addItem(permissionItem)

        let inputItem = NSMenuItem(title: "打开输入监控设置", action: #selector(openInputMonitoringSettings), keyEquivalent: "")
        inputItem.target = self
        menu.addItem(inputItem)

        let reloadItem = NSMenuItem(title: "重新加载配置", action: #selector(reloadConfig), keyEquivalent: "r")
        reloadItem.target = self
        menu.addItem(reloadItem)

        let configItem = NSMenuItem(title: "打开配置文件", action: #selector(openConfig), keyEquivalent: "c")
        configItem.target = self
        menu.addItem(configItem)

        let logItem = NSMenuItem(title: "打开日志", action: #selector(openLog), keyEquivalent: "l")
        logItem.target = self
        menu.addItem(logItem)

        menu.addItem(.separator())
        let quitItem = NSMenuItem(title: "退出", action: #selector(quit), keyEquivalent: "q")
        quitItem.target = self
        menu.addItem(quitItem)

        statusItem?.menu = menu
        updatePermissionItem()
    }

    func requestAccessibility() {
        if !AXIsProcessTrusted() {
            let options = [kAXTrustedCheckOptionPrompt.takeUnretainedValue() as String: true] as CFDictionary
            AXIsProcessTrustedWithOptions(options)
        }
        updatePermissionItem()
    }

    func updatePermissionItem() {
        let trusted = AXIsProcessTrusted()
        permissionItem?.title = trusted ? "辅助功能权限：已授权" : "辅助功能权限：未授权，点此打开设置"
        permissionItem?.isEnabled = !trusted
    }

    @objc func reloadConfig() {
        loadConfig()
        updatePermissionItem()
    }

    @objc func openConfig() {
        NSWorkspace.shared.open(configURL)
    }

    @objc func openLog() {
        NSWorkspace.shared.open(logURL)
    }

    @objc func openAccessibilitySettings() {
        if let url = URL(string: "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility") {
            NSWorkspace.shared.open(url)
        }
    }

    @objc func openInputMonitoringSettings() {
        if let url = URL(string: "x-apple.systempreferences:com.apple.preference.security?Privacy_ListenEvent") {
            NSWorkspace.shared.open(url)
        }
    }

    @objc func openSecuritySettings() {
        if let url = URL(string: "x-apple.systempreferences:com.apple.preference.security") {
            NSWorkspace.shared.open(url)
        }
    }

    @objc func quit() {
        NSApp.terminate(nil)
    }

    func log(_ message: String) {
        let formatter = DateFormatter()
        formatter.dateFormat = "yyyy-MM-dd HH:mm:ss.SSS"
        let line = "[\(formatter.string(from: Date()))] \(message)\n"
        print(line, terminator: "")

        guard let data = line.data(using: .utf8) else { return }
        if let handle = try? FileHandle(forWritingTo: logURL) {
            handle.seekToEndOfFile()
            handle.write(data)
            try? handle.close()
        } else {
            try? data.write(to: logURL)
        }
    }
}

let app = NSApplication.shared
let delegate = AppDelegate()
app.delegate = delegate
app.setActivationPolicy(.accessory)
app.run()
