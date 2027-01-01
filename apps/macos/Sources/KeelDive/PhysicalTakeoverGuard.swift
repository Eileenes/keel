// KeelDive 物理夺权护栏（Esc 急停 + 人工鼠标位移检测）
// 线程安全状态机，在任何 AI 操作动作执行前后实时守卫，保障人类随时可夺回控制权

import AppKit
import Carbon.HIToolbox
import CoreGraphics
import Foundation

/// 线程安全的物理夺权紧急刹停状态机
public final class PhysicalTakeoverGuard: @unchecked Sendable {
    /// 默认人工鼠标位移触发阈值（逻辑点 pt）
    public static let defaultMouseMoveThresholdPt: Double = 18.0
    /// macOS Esc 键虚拟键码（kVK_Escape）
    public static let escapeKeyCode: UInt16 = UInt16(kVK_Escape)

    private let lock = NSLock()
    public let mouseMoveThresholdPt: Double

    private var _isAborted: Bool = false
    private var _abortReason: String?
    private var _expectedAiPosition: (x: Double, y: Double)?
    private var _onTakeover: (@Sendable (String) -> Void)?

    // 全局/本地输入事件监听器句柄（受 mainActor 生命周期管理）
    private nonisolated(unsafe) var globalMonitorToken: Any?
    private nonisolated(unsafe) var localMonitorToken: Any?

    public init(
        mouseMoveThresholdPt: Double = PhysicalTakeoverGuard.defaultMouseMoveThresholdPt,
        onTakeover: (@Sendable (String) -> Void)? = nil
    ) {
        self.mouseMoveThresholdPt = max(1.0, mouseMoveThresholdPt)
        self._onTakeover = onTakeover
    }

    deinit {
        stopMonitoringSyncIfNeeded()
    }

    /// 当前是否已处于急停状态
    public var isAborted: Bool {
        lock.withLock { _isAborted }
    }

    /// 最近一次触发急停的原因描述
    public var abortReason: String? {
        lock.withLock { _abortReason }
    }

    /// 当前记录的预期 AI 指针目标坐标
    public var expectedAiPosition: (x: Double, y: Double)? {
        lock.withLock { _expectedAiPosition }
    }

    /// 注册或更新夺权急停回调
    public func setOnTakeover(_ handler: (@Sendable (String) -> Void)?) {
        lock.withLock {
            _onTakeover = handler
        }
    }

    /// 记录 AI 即将操作的目标指针坐标，用于后续比对人工物理位移
    public func setExpectedAiPosition(x: Double, y: Double) {
        lock.withLock {
            _expectedAiPosition = (x, y)
        }
    }

    /// 清除预期 AI 指针坐标
    public func clearExpectedAiPosition() {
        lock.withLock {
            _expectedAiPosition = nil
        }
    }

    /// 评估当前物理鼠标坐标与预期 AI 坐标之间的欧氏距离位移
    /// - 当位移严格超过 `mouseMoveThresholdPt`（默认 18pt）时立即置位急停并返回 `true`
    /// - 微小抖动（<= 阈值）不触发误报，返回 `false`
    @discardableResult
    public func evaluateMouseDelta(
        currentX: Double,
        currentY: Double,
        expectedAiX: Double,
        expectedAiY: Double
    ) -> Bool {
        let delta = hypot(currentX - expectedAiX, currentY - expectedAiY)
        guard delta > mouseMoveThresholdPt else {
            return false
        }
        let reason = String(
            format: "检测到人工鼠标接管（位移 %.1fpt > %.1fpt）",
            delta,
            mouseMoveThresholdPt
        )
        triggerAbort(reason: reason)
        return true
    }

    /// 处理键盘按键虚拟键码；当监测到 `Esc` 键（keyCode == 53）时立刻触发急停并返回 `true`
    @discardableResult
    public func handleKeyCode(_ keyCode: UInt16) -> Bool {
        guard keyCode == Self.escapeKeyCode else {
            return false
        }
        triggerAbort(reason: "检测到用户按下 Esc 急停")
        return true
    }

    /// 手动或外部事件触发紧急刹停（幂等：仅在首次从未急停转为急停时回调 onTakeover）
    public func triggerAbort(reason: String) {
        let callback: (@Sendable (String) -> Void)? = lock.withLock {
            let wasAborted = _isAborted
            _isAborted = true
            if _abortReason == nil || !wasAborted {
                _abortReason = reason
            }
            return wasAborted ? nil : _onTakeover
        }
        callback?(reason)
    }

    /// 复位急停状态与预期指针坐标，允许开始新一轮自动化任务
    public func reset() {
        lock.withLock {
            _isAborted = false
            _abortReason = nil
            _expectedAiPosition = nil
        }
    }

    /// 启动系统全局/本地输入监听（应在交互式 App 运行期调用，单元测试无需调用）
    @MainActor
    public func startMonitoring() {
        guard globalMonitorToken == nil, localMonitorToken == nil else { return }

        let mask: NSEvent.EventTypeMask = [
            .keyDown,
            .mouseMoved,
            .leftMouseDragged,
            .rightMouseDragged,
        ]

        globalMonitorToken = NSEvent.addGlobalMonitorForEvents(matching: mask) { [weak self] event in
            self?.processLiveEvent(event)
        }

        localMonitorToken = NSEvent.addLocalMonitorForEvents(matching: mask) { [weak self] event in
            self?.processLiveEvent(event)
            return event
        }
    }

    /// 停止输入事件监听
    @MainActor
    public func stopMonitoring() {
        if let token = globalMonitorToken {
            NSEvent.removeMonitor(token)
            globalMonitorToken = nil
        }
        if let token = localMonitorToken {
            NSEvent.removeMonitor(token)
            localMonitorToken = nil
        }
    }

    private func stopMonitoringSyncIfNeeded() {
        let global = globalMonitorToken
        let local = localMonitorToken
        globalMonitorToken = nil
        localMonitorToken = nil
        if global != nil || local != nil {
            Task { @MainActor in
                if let global { NSEvent.removeMonitor(global) }
                if let local { NSEvent.removeMonitor(local) }
            }
        }
    }

    private func processLiveEvent(_ event: NSEvent) {
        if event.type == .keyDown {
            _ = handleKeyCode(event.keyCode)
            return
        }

        // 忽略由 KeelDive 自身 CGEvent 合成并标记魔数的鼠标事件
        if let cgEvent = event.cgEvent,
           cgEvent.getIntegerValueField(.eventSourceUserData) == DiveSyntheticEventMarker.magic
        {
            return
        }

        guard let expected = expectedAiPosition else {
            return
        }

        if let cgLocation = event.cgEvent?.location {
            _ = evaluateMouseDelta(
                currentX: cgLocation.x,
                currentY: cgLocation.y,
                expectedAiX: expected.x,
                expectedAiY: expected.y
            )
        }
    }
}

/// KeelDive 合成键鼠事件的 `eventSourceUserData` 标记常量
public enum DiveSyntheticEventMarker {
    /// "KEEL" ASCII 十六进制标识，用于区分 AI 合成事件与人类真实物理操作
    public static let magic: Int64 = 0x4B45_454C
}
