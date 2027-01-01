// Keel 全局快捷键管理器（基于 Carbon RegisterEventHotKey）
// 默认注册 Option+Space 在任意桌面应用中全局唤起 Personal Agent 浮动栏；
// 在无头环境、swift test 或 --smoke-test 模式下安全跳过，绝不弹窗阻塞或崩溃。

import AppKit
import Carbon.HIToolbox
import Foundation

/// 基于 Carbon Event Manager 的全局热键管理器
@MainActor
public final class GlobalHotKeyManager {
    /// "KEEL" 四字节 Carbon 热键签名标识
    private static let hotKeySignature: OSType = 0x4B45_454C
    private static let hotKeyIdentifier: UInt32 = 1

    private nonisolated(unsafe) var hotKeyRef: EventHotKeyRef?
    private nonisolated(unsafe) var eventHandlerRef: EventHandlerRef?
    private var onTriggerCallback: (@MainActor @Sendable () -> Void)?

    public init() {}

    deinit {
        if let ref = hotKeyRef {
            UnregisterEventHotKey(ref)
            hotKeyRef = nil
        }
        if let handler = eventHandlerRef {
            RemoveEventHandler(handler)
            eventHandlerRef = nil
        }
    }

    /// 判断当前是否处于无头 / 自检 / 单元测试环境
    public static func isHeadlessOrTestEnvironment() -> Bool {
        if CommandLine.arguments.contains("--smoke-test") {
            return true
        }
        let env = ProcessInfo.processInfo.environment
        if env["XCTestConfigurationFilePath"] != nil || env["SWIFTPM_TESTING"] != nil {
            return true
        }
        if NSClassFromString("XCTestCase") != nil {
            return true
        }
        let processName = ProcessInfo.processInfo.processName
        if Bundle.main.bundlePath.hasSuffix(".xctest")
            || processName.contains("PackageTests")
            || processName.contains("testing-helper")
        {
            return true
        }
        return false
    }

    /// 注册全局快捷键（默认 `Option+Space`），返回是否成功激活
    @discardableResult
    public func register(
        keyCode: UInt32 = UInt32(kVK_Space),
        modifiers: UInt32 = UInt32(optionKey),
        onTrigger: @escaping @MainActor @Sendable () -> Void
    ) -> Bool {
        guard !Self.isHeadlessOrTestEnvironment() else {
            return false
        }

        unregister()
        self.onTriggerCallback = onTrigger

        var eventSpec = EventTypeSpec(
            eventClass: OSType(kEventClassKeyboard),
            eventKind: UInt32(kEventHotKeyPressed)
        )

        let selfPtr = Unmanaged.passUnretained(self).toOpaque()
        var installedHandler: EventHandlerRef?
        let installStatus = InstallEventHandler(
            GetApplicationEventTarget(),
            Self.carbonHotKeyHandler,
            1,
            &eventSpec,
            selfPtr,
            &installedHandler
        )
        guard installStatus == noErr, let handler = installedHandler else {
            self.onTriggerCallback = nil
            return false
        }
        self.eventHandlerRef = handler

        let hotKeyID = EventHotKeyID(
            signature: Self.hotKeySignature,
            id: Self.hotKeyIdentifier
        )
        var registeredRef: EventHotKeyRef?
        let regStatus = RegisterEventHotKey(
            keyCode,
            modifiers,
            hotKeyID,
            GetApplicationEventTarget(),
            0,
            &registeredRef
        )
        guard regStatus == noErr, let hkRef = registeredRef else {
            RemoveEventHandler(handler)
            self.eventHandlerRef = nil
            self.onTriggerCallback = nil
            return false
        }

        self.hotKeyRef = hkRef
        return true
    }

    /// 注销已注册的全局快捷键并释放 Carbon 事件句柄
    public func unregister() {
        if let ref = hotKeyRef {
            UnregisterEventHotKey(ref)
            hotKeyRef = nil
        }
        if let handler = eventHandlerRef {
            RemoveEventHandler(handler)
            eventHandlerRef = nil
        }
        onTriggerCallback = nil
    }

    fileprivate func handleHotKeyTriggered() {
        onTriggerCallback?()
    }

    private static let carbonHotKeyHandler: EventHandlerUPP = { _, eventRef, userData in
        guard let eventRef, let userData else {
            return OSStatus(eventNotHandledErr)
        }
        var hotKeyID = EventHotKeyID()
        let status = GetEventParameter(
            eventRef,
            EventParamName(kEventParamDirectObject),
            EventParamType(typeEventHotKeyID),
            nil,
            MemoryLayout<EventHotKeyID>.size,
            nil,
            &hotKeyID
        )
        guard status == noErr,
              hotKeyID.signature == GlobalHotKeyManager.hotKeySignature,
              hotKeyID.id == GlobalHotKeyManager.hotKeyIdentifier
        else {
            return OSStatus(eventNotHandledErr)
        }

        let box = Unmanaged<GlobalHotKeyManager>.fromOpaque(userData).takeUnretainedValue()
        Task { @MainActor in
            box.handleHotKeyTriggered()
        }
        return noErr
    }
}
