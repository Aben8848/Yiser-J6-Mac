import Foundation
import IOKit
import IOKit.hid

final class YiserMonitor {
    private let manager: IOHIDManager
    private var reportBuffer = [UInt8](repeating: 0, count: 128)
    private let start = Date()

    init() {
        manager = IOHIDManagerCreate(kCFAllocatorDefault, IOOptionBits(kIOHIDOptionsTypeNone))
        let matching: CFDictionary = [
            kIOHIDVendorIDKey: 0x05AC,
            kIOHIDProductIDKey: 0x022C
        ] as CFDictionary
        IOHIDManagerSetDeviceMatching(manager, matching)

        let context = Unmanaged.passUnretained(self).toOpaque()
        IOHIDManagerRegisterDeviceMatchingCallback(manager, { ctx, result, sender, device in
            Unmanaged<YiserMonitor>.fromOpaque(ctx!).takeUnretainedValue().open(device)
        }, context)
        IOHIDManagerScheduleWithRunLoop(manager, CFRunLoopGetCurrent(), CFRunLoopMode.defaultMode.rawValue)
        let openResult = IOHIDManagerOpen(manager, IOOptionBits(kIOHIDOptionsTypeNone))
        print(String(format: "%.3f MANAGER_OPEN result=%d", Date().timeIntervalSince(self.start), openResult))
        fflush(stdout)
    }

    func open(_ device: IOHIDDevice) {
        if let name = IOHIDDeviceGetProperty(device, kIOHIDProductKey as CFString) as? String {
            print(String(format: "%.3f DEVICE_MATCHED product=%@", Date().timeIntervalSince(start), name))
        }
        let openResult = IOHIDDeviceOpen(device, IOOptionBits(kIOHIDOptionsTypeNone))
        print(String(format: "%.3f DEVICE_OPEN result=%d", Date().timeIntervalSince(start), openResult))
        fflush(stdout)

        let context = Unmanaged.passUnretained(self).toOpaque()
        IOHIDDeviceRegisterInputReportCallback(
            device,
            &reportBuffer,
            reportBuffer.count,
            YiserMonitor.inputReportCallback,
            context
        )
    }

    private func handleReport(reportID: UInt32, reportLength: CFIndex, report: UnsafeMutablePointer<UInt8>?) {
        guard let report = report, reportLength > 0 else { return }
        let bytes = UnsafeBufferPointer(start: report, count: reportLength)
        let data = Array(bytes)
        let hex = data.map { String(format: "%02X", $0) }.joined(separator: " ")
        var detail = ""
        if reportID == 1 && data.count >= 6 {
            let flags = data[1]
            let contact = (flags >> 4) & 0x0F
            let x = Int(data[2]) | (Int(data[3]) << 8)
            let y = Int(data[4]) | (Int(data[5]) << 8)
            detail = String(format: " touch tip=%d inRange=%d contact=%d x=%d y=%d", flags & 1, (flags >> 1) & 1, contact, x, y)
        } else if reportID == 3 && data.count >= 4 {
            var bits: [Int] = []
            for byteIndex in 1...3 {
                for bit in 0..<8 where (data[byteIndex] & (1 << bit)) != 0 {
                    bits.append((byteIndex - 1) * 8 + bit)
                }
            }
            detail = " consumerBits=" + bits.map(String.init).joined(separator: ",")
        } else if (reportID == 2 || reportID == 5) && data.count >= 3 {
            let usage = Int(data[1]) | (Int(data[2]) << 8)
            detail = String(format: " consumerUsage=0x%04X", usage)
        } else if reportID == 4 && data.count >= 8 {
            let keys = data[3...].filter { $0 != 0 }.map { String(format: "0x%02X", $0) }
            detail = " keyboard mod=0x\(String(format: "%02X", data[1])) keys=\(keys.joined(separator: ","))"
        }
        print(String(format: "%.3f REPORT id=%d len=%d data=%@%@", Date().timeIntervalSince(start), reportID, reportLength, hex, detail))
        fflush(stdout)
    }

    private static let inputReportCallback: IOHIDReportCallback = { context, result, sender, reportType, reportID, report, reportLength in
        guard let context = context else { return }
        let monitor = Unmanaged<YiserMonitor>.fromOpaque(context).takeUnretainedValue()
        monitor.handleReport(reportID: reportID, reportLength: reportLength, report: report)
    }
}

let monitor = YiserMonitor()
RunLoop.main.run(until: Date(timeIntervalSinceNow: 240))
