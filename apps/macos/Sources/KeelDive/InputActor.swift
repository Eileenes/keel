// KeelDive 键鼠输入驱动抽象与 CGEvent 真实执行器
// 通过 DiveInputDriver 协议解耦真实硬件输入，支持无头测试注入 MockDiveInputDriver

import AppKit
import Carbon.HIToolbox
import CoreGraphics
import Foundation

// MARK: - 鼠标按键与错误定义

/// 鼠标按键类型
public enum DiveMouseButton: String, Codable, Sendable, Equatable {
    case left
    case right
}

/// 桌面输入执行错误
public enum DiveInputError: Error, LocalizedError, Sendable, Equatable {
    case aborted(String)
    case missingTarget(String)
    case invalidUrlScheme(String)
    case unsupportedHotkey(String)
    case appNotFound(String)
    case eventCreationFailed(String)

    public var errorDescription: String? {
        switch self {
        case .aborted(let reason):
            return "物理夺权护栏已触发急停：\(reason)"
        case .missingTarget(let detail):
            return "缺少有效执行目标：\(detail)"
        case .invalidUrlScheme(let url):
            return "禁止打开非 http/https 协议 URL：\(url)"
        case .unsupportedHotkey(let key):
            return "不支持的快捷键组合：\(key)"
        case .appNotFound(let target):
            return "未找到运行中的目标应用：\(target)"
        case .eventCreationFailed(let detail):
            return "创建系统输入事件失败：\(detail)"
        }
    }
}

// MARK: - 驱动抽象协议

/// 桌面键鼠及应用级动作执行驱动协议（支持 Mock 替换）
public protocol DiveInputDriver: Sendable {
    func click(x: Double, y: Double, clickCount: Int, button: DiveMouseButton) async throws
    func typeText(_ text: String) async throws
    func hotkey(_ keys: [String]) async throws
    func scroll(deltaX: Double, deltaY: Double, atX: Double?, atY: Double?) async throws
    func focusApp(_ appNameOrBundleId: String) async throws
    func openUrl(_ url: URL) async throws
}

// MARK: - 键码映射辅助器

/// macOS Carbon 虚拟键码映射辅助器
public enum DiveKeyCodeMapper {
    private static let modifierAliases: [String: CGEventFlags] = [
        "cmd": .maskCommand,
        "command": .maskCommand,
        "meta": .maskCommand,
        "super": .maskCommand,
        "⌘": .maskCommand,
        "shift": .maskShift,
        "⇧": .maskShift,
        "opt": .maskAlternate,
        "option": .maskAlternate,
        "alt": .maskAlternate,
        "⌥": .maskAlternate,
        "ctrl": .maskControl,
        "control": .maskControl,
        "⌃": .maskControl,
        "fn": .maskSecondaryFn,
    ]

    private static let keyCodeTable: [String: CGKeyCode] = [
        "a": CGKeyCode(kVK_ANSI_A),
        "b": CGKeyCode(kVK_ANSI_B),
        "c": CGKeyCode(kVK_ANSI_C),
        "d": CGKeyCode(kVK_ANSI_D),
        "e": CGKeyCode(kVK_ANSI_E),
        "f": CGKeyCode(kVK_ANSI_F),
        "g": CGKeyCode(kVK_ANSI_G),
        "h": CGKeyCode(kVK_ANSI_H),
        "i": CGKeyCode(kVK_ANSI_I),
        "j": CGKeyCode(kVK_ANSI_J),
        "k": CGKeyCode(kVK_ANSI_K),
        "l": CGKeyCode(kVK_ANSI_L),
        "m": CGKeyCode(kVK_ANSI_M),
        "n": CGKeyCode(kVK_ANSI_N),
        "o": CGKeyCode(kVK_ANSI_O),
        "p": CGKeyCode(kVK_ANSI_P),
        "q": CGKeyCode(kVK_ANSI_Q),
        "r": CGKeyCode(kVK_ANSI_R),
        "s": CGKeyCode(kVK_ANSI_S),
        "t": CGKeyCode(kVK_ANSI_T),
        "u": CGKeyCode(kVK_ANSI_U),
        "v": CGKeyCode(kVK_ANSI_V),
        "w": CGKeyCode(kVK_ANSI_W),
        "x": CGKeyCode(kVK_ANSI_X),
        "y": CGKeyCode(kVK_ANSI_Y),
        "z": CGKeyCode(kVK_ANSI_Z),
        "0": CGKeyCode(kVK_ANSI_0),
        "1": CGKeyCode(kVK_ANSI_1),
        "2": CGKeyCode(kVK_ANSI_2),
        "3": CGKeyCode(kVK_ANSI_3),
        "4": CGKeyCode(kVK_ANSI_4),
        "5": CGKeyCode(kVK_ANSI_5),
        "6": CGKeyCode(kVK_ANSI_6),
        "7": CGKeyCode(kVK_ANSI_7),
        "8": CGKeyCode(kVK_ANSI_8),
        "9": CGKeyCode(kVK_ANSI_9),
        "return": CGKeyCode(kVK_Return),
        "enter": CGKeyCode(kVK_Return),
        "tab": CGKeyCode(kVK_Tab),
        "space": CGKeyCode(kVK_Space),
        "esc": CGKeyCode(kVK_Escape),
        "escape": CGKeyCode(kVK_Escape),
        "delete": CGKeyCode(kVK_Delete),
        "backspace": CGKeyCode(kVK_Delete),
        "forwarddelete": CGKeyCode(kVK_ForwardDelete),
        "del": CGKeyCode(kVK_ForwardDelete),
        "left": CGKeyCode(kVK_LeftArrow),
        "right": CGKeyCode(kVK_RightArrow),
        "up": CGKeyCode(kVK_UpArrow),
        "down": CGKeyCode(kVK_DownArrow),
        "home": CGKeyCode(kVK_Home),
        "end": CGKeyCode(kVK_End),
        "pageup": CGKeyCode(kVK_PageUp),
        "pagedown": CGKeyCode(kVK_PageDown),
        "f1": CGKeyCode(kVK_F1),
        "f2": CGKeyCode(kVK_F2),
        "f3": CGKeyCode(kVK_F3),
        "f4": CGKeyCode(kVK_F4),
        "f5": CGKeyCode(kVK_F5),
        "f6": CGKeyCode(kVK_F6),
        "f7": CGKeyCode(kVK_F7),
        "f8": CGKeyCode(kVK_F8),
        "f9": CGKeyCode(kVK_F9),
        "f10": CGKeyCode(kVK_F10),
        "f11": CGKeyCode(kVK_F11),
        "f12": CGKeyCode(kVK_F12),
        "-": CGKeyCode(kVK_ANSI_Minus),
        "=": CGKeyCode(kVK_ANSI_Equal),
        "plus": CGKeyCode(kVK_ANSI_Equal),
        "[": CGKeyCode(kVK_ANSI_LeftBracket),
        "]": CGKeyCode(kVK_ANSI_RightBracket),
        ";": CGKeyCode(kVK_ANSI_Semicolon),
        "'": CGKeyCode(kVK_ANSI_Quote),
        ",": CGKeyCode(kVK_ANSI_Comma),
        ".": CGKeyCode(kVK_ANSI_Period),
        "/": CGKeyCode(kVK_ANSI_Slash),
        "\\": CGKeyCode(kVK_ANSI_Backslash),
        "`": CGKeyCode(kVK_ANSI_Grave),
    ]

    /// 解析快捷键列表，拆解为修饰键标志位与主键虚拟键码
    public static func parse(keys: [String]) -> (flags: CGEventFlags, keyCode: CGKeyCode)? {
        var flags: CGEventFlags = []
        var primaryKey: CGKeyCode?

        for raw in keys {
            let parts = raw == "+" ? ["plus"] : raw.split(separator: "+").map { String($0) }
            for part in parts {
                let token = part.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
                guard !token.isEmpty else { continue }
                if let modFlag = modifierAliases[token] {
                    flags.insert(modFlag)
                } else if let code = keyCodeTable[token] {
                    primaryKey = code
                } else {
                    return nil
                }
            }
        }

        guard let keyCode = primaryKey else {
            return nil
        }
        return (flags, keyCode)
    }
}

// MARK: - 真实 macOS CGEvent 输入驱动

/// 基于 CoreGraphics `CGEvent` 与 `NSWorkspace` 的真实 macOS 键鼠驱动
public struct CGEventInputDriver: DiveInputDriver {
    public init() {}

    public func click(x: Double, y: Double, clickCount: Int, button: DiveMouseButton) async throws {
        let point = CGPoint(x: x, y: y)
        let count = max(1, clickCount)
        guard let source = CGEventSource(stateID: .hidSystemState) else {
            throw DiveInputError.eventCreationFailed("无法初始化 CGEventSource")
        }

        // 先移动指针到目标点并标记 KeelDive 合成魔数，防止误触发人工鼠标夺权
        guard let moveEvent = CGEvent(
            mouseEventSource: source,
            mouseType: .mouseMoved,
            mouseCursorPosition: point,
            mouseButton: .left
        ) else {
            throw DiveInputError.eventCreationFailed("无法创建鼠标移动事件")
        }
        markSynthetic(moveEvent)
        moveEvent.post(tap: .cghidEventTap)

        let downType: CGEventType = button == .right ? .rightMouseDown : .leftMouseDown
        let upType: CGEventType = button == .right ? .rightMouseUp : .leftMouseUp
        let cgButton: CGMouseButton = button == .right ? .right : .left

        for clickIndex in 1...count {
            guard let down = CGEvent(
                mouseEventSource: source,
                mouseType: downType,
                mouseCursorPosition: point,
                mouseButton: cgButton
            ),
            let up = CGEvent(
                mouseEventSource: source,
                mouseType: upType,
                mouseCursorPosition: point,
                mouseButton: cgButton
            ) else {
                throw DiveInputError.eventCreationFailed("无法创建鼠标点击事件")
            }

            down.setIntegerValueField(.mouseEventClickState, value: Int64(clickIndex))
            up.setIntegerValueField(.mouseEventClickState, value: Int64(clickIndex))
            markSynthetic(down)
            markSynthetic(up)

            down.post(tap: .cghidEventTap)
            up.post(tap: .cghidEventTap)
        }
    }

    public func typeText(_ text: String) async throws {
        guard !text.isEmpty else { return }
        guard let source = CGEventSource(stateID: .hidSystemState) else {
            throw DiveInputError.eventCreationFailed("无法初始化 CGEventSource")
        }

        // 使用 UTF-16 分块配合 CGEventKeyboardSetUnicodeString，完整支持中文与 Emoji
        let units = Array(text.utf16)
        var offset = 0
        let maxChunkUnits = 16

        while offset < units.count {
            var end = min(offset + maxChunkUnits, units.count)
            // 避免在 UTF-16 代理对中间切断导致乱码
            if end < units.count && UTF16.isLeadSurrogate(units[end - 1]) {
                end -= 1
                if end == offset {
                    end = min(offset + 2, units.count)
                }
            }
            var slice = Array(units[offset..<end])
            offset = end

            guard let down = CGEvent(keyboardEventSource: source, virtualKey: 0, keyDown: true),
                  let up = CGEvent(keyboardEventSource: source, virtualKey: 0, keyDown: false)
            else {
                throw DiveInputError.eventCreationFailed("无法创建 Unicode 键盘输入事件")
            }

            down.keyboardSetUnicodeString(stringLength: slice.count, unicodeString: &slice)
            up.keyboardSetUnicodeString(stringLength: slice.count, unicodeString: &slice)
            markSynthetic(down)
            markSynthetic(up)

            down.post(tap: .cghidEventTap)
            up.post(tap: .cghidEventTap)
        }
    }

    public func hotkey(_ keys: [String]) async throws {
        guard let parsed = DiveKeyCodeMapper.parse(keys: keys) else {
            throw DiveInputError.unsupportedHotkey(keys.joined(separator: "+"))
        }
        guard let source = CGEventSource(stateID: .hidSystemState) else {
            throw DiveInputError.eventCreationFailed("无法初始化 CGEventSource")
        }

        guard let down = CGEvent(keyboardEventSource: source, virtualKey: parsed.keyCode, keyDown: true),
              let up = CGEvent(keyboardEventSource: source, virtualKey: parsed.keyCode, keyDown: false)
        else {
            throw DiveInputError.eventCreationFailed("无法创建快捷键事件")
        }

        down.flags = parsed.flags
        up.flags = parsed.flags
        markSynthetic(down)
        markSynthetic(up)

        down.post(tap: .cghidEventTap)
        up.post(tap: .cghidEventTap)
    }

    public func scroll(deltaX: Double, deltaY: Double, atX: Double?, atY: Double?) async throws {
        guard let source = CGEventSource(stateID: .hidSystemState) else {
            throw DiveInputError.eventCreationFailed("无法初始化 CGEventSource")
        }

        if let x = atX, let y = atY,
           let moveEvent = CGEvent(
               mouseEventSource: source,
               mouseType: .mouseMoved,
               mouseCursorPosition: CGPoint(x: x, y: y),
               mouseButton: .left
           )
        {
            markSynthetic(moveEvent)
            moveEvent.post(tap: .cghidEventTap)
        }

        guard let scrollEvent = CGEvent(
            scrollWheelEvent2Source: source,
            units: .pixel,
            wheelCount: 2,
            wheel1: Int32(deltaY.rounded()),
            wheel2: Int32(deltaX.rounded()),
            wheel3: 0
        ) else {
            throw DiveInputError.eventCreationFailed("无法创建滚轮事件")
        }

        markSynthetic(scrollEvent)
        scrollEvent.post(tap: .cghidEventTap)
    }

    public func focusApp(_ appNameOrBundleId: String) async throws {
        let target = appNameOrBundleId.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !target.isEmpty else {
            throw DiveInputError.appNotFound(appNameOrBundleId)
        }

        let found = await MainActor.run { () -> Bool in
            let apps = NSWorkspace.shared.runningApplications
            guard let app = apps.first(where: { candidate in
                if let bid = candidate.bundleIdentifier,
                   bid.caseInsensitiveCompare(target) == .orderedSame
                {
                    return true
                }
                if let name = candidate.localizedName,
                   name.caseInsensitiveCompare(target) == .orderedSame
                {
                    return true
                }
                return false
            }) else {
                return false
            }
            app.unhide()
            return app.activate()
        }

        if !found {
            throw DiveInputError.appNotFound(target)
        }
    }

    public func openUrl(_ url: URL) async throws {
        guard let scheme = url.scheme?.lowercased(), scheme == "http" || scheme == "https" else {
            throw DiveInputError.invalidUrlScheme(url.absoluteString)
        }
        let opened = await MainActor.run {
            NSWorkspace.shared.open(url)
        }
        if !opened {
            throw DiveInputError.eventCreationFailed("系统未能打开链接：\(url.absoluteString)")
        }
    }

    private func markSynthetic(_ event: CGEvent) {
        event.setIntegerValueField(.eventSourceUserData, value: DiveSyntheticEventMarker.magic)
    }
}

// MARK: - 坐标钳位与急停守卫执行器

/// 将语义动作转化为受屏幕边界钳位与物理夺权护栏保护的输入执行器
public struct InputActor: Sendable {
    public let driver: any DiveInputDriver
    public let takeoverGuard: PhysicalTakeoverGuard

    public init(driver: any DiveInputDriver, takeoverGuard: PhysicalTakeoverGuard) {
        self.driver = driver
        self.takeoverGuard = takeoverGuard
    }

    /// 在屏幕边界与物理夺权护栏保护下执行单步动作，返回经过钳位解析后的目标坐标矩形
    public func perform(
        action: DiveAction,
        resolvedPoint: DiveRect?,
        screenBounds: DiveRect
    ) async throws -> DiveRect? {
        try ensureNotAborted()

        switch action.kind {
        case .clickElement, .clickPoint, .doubleClick, .rightClick:
            let rawPoint: DiveRect
            if let resolvedPoint {
                rawPoint = DiveRect(
                    x: resolvedPoint.centerX,
                    y: resolvedPoint.centerY,
                    width: 0,
                    height: 0
                )
            } else if let x = action.x, let y = action.y {
                rawPoint = DiveRect(x: x, y: y, width: 0, height: 0)
            } else {
                throw DiveInputError.missingTarget("点击操作需要有效的 markId 或 (x, y) 坐标")
            }

            let clamped = rawPoint.clamped(to: screenBounds)
            takeoverGuard.setExpectedAiPosition(x: clamped.x, y: clamped.y)
            try ensureNotAborted()

            let clickCount = action.kind == .doubleClick ? 2 : 1
            let button: DiveMouseButton = action.kind == .rightClick ? .right : .left
            try await driver.click(
                x: clamped.x,
                y: clamped.y,
                clickCount: clickCount,
                button: button
            )
            return clamped

        case .typeText:
            guard let text = action.text else {
                throw DiveInputError.missingTarget("typeText 动作缺少 text 字段")
            }
            try ensureNotAborted()
            try await driver.typeText(text)
            return nil

        case .hotkey:
            guard let keys = action.keys, !keys.isEmpty else {
                throw DiveInputError.missingTarget("hotkey 动作缺少 keys 数组")
            }
            try ensureNotAborted()
            try await driver.hotkey(keys)
            return nil

        case .scroll:
            let clampedTarget: DiveRect?
            if let x = action.x, let y = action.y {
                let pt = DiveRect(x: x, y: y, width: 0, height: 0).clamped(to: screenBounds)
                takeoverGuard.setExpectedAiPosition(x: pt.x, y: pt.y)
                clampedTarget = pt
            } else {
                clampedTarget = nil
            }
            try ensureNotAborted()
            try await driver.scroll(
                deltaX: action.deltaX ?? 0.0,
                deltaY: action.deltaY ?? 0.0,
                atX: clampedTarget?.x,
                atY: clampedTarget?.y
            )
            return clampedTarget

        case .focusApp:
            guard let app = action.appNameOrBundleId, !app.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else {
                throw DiveInputError.missingTarget("focusApp 动作缺少 appNameOrBundleId")
            }
            try ensureNotAborted()
            try await driver.focusApp(app)
            return nil

        case .openUrl:
            let raw = (action.url ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
            guard let url = URL(string: raw),
                  let scheme = url.scheme?.lowercased(),
                  scheme == "http" || scheme == "https"
            else {
                throw DiveInputError.invalidUrlScheme(raw)
            }
            try ensureNotAborted()
            try await driver.openUrl(url)
            return nil

        case .wait:
            let totalMs = min(action.waitMs ?? 250, 30_000)
            var remainingMs = totalMs
            let sliceMs: UInt64 = 50
            while remainingMs > 0 {
                try ensureNotAborted()
                let step = min(remainingMs, sliceMs)
                try await Task.sleep(nanoseconds: step * 1_000_000)
                remainingMs -= step
            }
            try ensureNotAborted()
            return nil
        }
    }

    private func ensureNotAborted() throws {
        if takeoverGuard.isAborted {
            throw DiveInputError.aborted(takeoverGuard.abortReason ?? "物理夺权急停已激活")
        }
    }
}
