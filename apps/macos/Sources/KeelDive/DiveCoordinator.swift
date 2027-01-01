// KeelDive 核心编排协调器
// 串联无障碍观测、ScreenCaptureKit 变化门控抓屏、安全风险评估、物理夺权护栏、输入执行与视觉叠加层

import AppKit
import Foundation

/// KeelDive 桌面执行臂核心编排控制器
public final class DiveCoordinator: @unchecked Sendable {
    private let stateLock = NSLock()

    public let safetyPolicy: DiveSafetyPolicy
    public let axInspector: AxTreeInspector
    public let screenObserver: ScreenObserver
    public let takeoverGuard: PhysicalTakeoverGuard
    public let inputActor: InputActor

    private let overlayPresenter: (any DiveOverlayPresenting)?
    private let permissionProvider: @Sendable () -> DivePermissionStatus
    private let screenBoundsProvider: @Sendable () async -> DiveRect

    private var _isRunning: Bool = false
    private var _dryRunEnabled: Bool
    private var _recentActionCount: Int = 0
    private var _lastObservation: DiveObservation?

    public init(
        safetyPolicy: DiveSafetyPolicy = DiveSafetyPolicy(),
        axInspector: AxTreeInspector = AxTreeInspector(),
        screenObserver: ScreenObserver = ScreenObserver(),
        takeoverGuard: PhysicalTakeoverGuard = PhysicalTakeoverGuard(),
        inputDriver: any DiveInputDriver = CGEventInputDriver(),
        overlay: (any DiveOverlayPresenting)? = nil,
        dryRunEnabled: Bool = false,
        permissionProvider: (@Sendable () -> DivePermissionStatus)? = nil,
        screenBoundsProvider: (@Sendable () async -> DiveRect)? = nil
    ) {
        self.safetyPolicy = safetyPolicy
        self.axInspector = axInspector
        self.screenObserver = screenObserver
        self.takeoverGuard = takeoverGuard
        self.inputActor = InputActor(driver: inputDriver, takeoverGuard: takeoverGuard)
        self.overlayPresenter = overlay
        self._dryRunEnabled = dryRunEnabled
        self.permissionProvider = permissionProvider ?? { DivePermissionStatus.current() }
        self.screenBoundsProvider = screenBoundsProvider ?? {
            await MainActor.run {
                if let frame = (NSScreen.main ?? NSScreen.screens.first)?.frame {
                    return DiveRect(x: 0, y: 0, width: frame.width, height: frame.height)
                }
                return DiveRect(x: 0, y: 0, width: 1440, height: 900)
            }
        }

        // 发生物理夺权或 Esc 急停时自动隐藏屏幕叠加层
        self.takeoverGuard.setOnTakeover { [weak self] _ in
            self?.hideOverlayAsync()
        }
    }

    // MARK: - 状态查询与配置

    /// 查询当前 KeelDive 权限就绪度、运行状态、Dry-Run 开关与统计计数
    public func status() -> DiveRuntimeStatus {
        let permissions = permissionProvider()
        return stateLock.withLock {
            DiveRuntimeStatus(
                permissions: permissions,
                isRunning: _isRunning,
                isAborted: takeoverGuard.isAborted,
                dryRunEnabled: _dryRunEnabled,
                privacyBundleCount: safetyPolicy.privacyBundleIds.count,
                recentActionCount: _recentActionCount
            )
        }
    }

    /// 切换默认 Dry-Run 状态标志
    public func setDryRunEnabled(_ enabled: Bool) {
        stateLock.withLock {
            _dryRunEnabled = enabled
        }
    }

    /// 复位急停状态标志，允许继续执行新一轮桌面动作
    public func resetAbort() {
        takeoverGuard.reset()
    }

    // MARK: - 环境观测（AX 语义树 + 变化门控抓屏）

    /// 执行一次桌面环境观测，生成模型中立的 Set-of-Mark 元素表与可选变化门控截图
    public func observe(
        includeScreenshot: Bool = true,
        annotateSetOfMark: Bool = true
    ) async -> DiveObservation {
        let snapshot = axInspector.inspectFrontmost(safetyPolicy: safetyPolicy)
        let screenBounds = await screenBoundsProvider()
        let observationId = UUID().uuidString.lowercased()
        let nowMs = Int64((Date().timeIntervalSince1970 * 1000.0).rounded())

        var screenshotPath: String?
        var frameChanged = false

        if includeScreenshot {
            let outcome = await screenObserver.capture(
                observationId: observationId,
                elements: snapshot.elements,
                annotateSetOfMark: annotateSetOfMark,
                screenWidth: screenBounds.width,
                screenHeight: screenBounds.height,
                safetyPolicy: safetyPolicy
            )
            screenshotPath = outcome.screenshotPath
            frameChanged = outcome.frameChanged
        }

        if annotateSetOfMark && !snapshot.elements.isEmpty && !snapshot.privacyRedacted {
            await showSetOfMarkOverlay(elements: snapshot.elements)
        }

        let observation = DiveObservation(
            observationId: observationId,
            capturedAtMs: nowMs,
            activeAppName: snapshot.activeAppName,
            activeBundleId: snapshot.activeBundleId,
            windowTitle: snapshot.windowTitle,
            screenWidth: screenBounds.width,
            screenHeight: screenBounds.height,
            elements: snapshot.elements,
            screenshotPath: screenshotPath,
            frameChanged: frameChanged,
            privacyRedacted: snapshot.privacyRedacted
        )

        stateLock.withLock {
            _lastObservation = observation
        }
        return observation
    }

    // MARK: - 动作安全门禁与执行

    /// 执行单步桌面操作：支持 `markId` 自动坐标解析、风险评估门禁、Dry-Run 预览与物理夺权急停校验
    public func execute(
        action: DiveAction,
        observation: DiveObservation? = nil,
        dryRun: Bool = false,
        allowHighRisk: Bool = false
    ) async -> DiveExecutionResult {
        let startClock = ContinuousClock.now
        let effectiveObservation = observation ?? stateLock.withLock { _lastObservation }
        let screenBounds = await resolveScreenBounds(from: effectiveObservation)

        // 1. 解析目标要素与中心坐标
        let resolution = resolveTargetGeometry(
            action: action,
            observation: effectiveObservation,
            screenBounds: screenBounds
        )
        let risk = safetyPolicy.assess(action: action, observation: effectiveObservation)

        // 2. 复核物理夺权护栏：若已急停，立即拒绝一切真实或预览动作
        if takeoverGuard.isAborted {
            hideOverlayAsync()
            let reason = takeoverGuard.abortReason ?? "物理夺权护栏已触发急停"
            return DiveExecutionResult(
                action: action,
                dryRun: dryRun,
                executed: false,
                aborted: true,
                risk: risk,
                resolvedPoint: resolution.point,
                message: "已急停拒绝执行：\(reason)",
                elapsedMs: elapsedMilliseconds(since: startClock)
            )
        }

        // 3. 若指定了 markId 但在观测中找不到对应元素，及时返回错误
        if let markId = action.markId, resolution.element == nil {
            return DiveExecutionResult(
                action: action,
                dryRun: dryRun,
                executed: false,
                aborted: false,
                risk: risk,
                resolvedPoint: nil,
                message: "未在当前观测中找到编号 #\(markId) 的可交互元素",
                elapsedMs: elapsedMilliseconds(since: startClock)
            )
        }

        // 4. Dry-Run 模式：仅展示视觉预览浮条与计算解析坐标，绝不触发真实键鼠输入
        if dryRun {
            let previewLabel = action.reason.isEmpty ? action.kind.rawValue : action.reason
            await showDryRunOverlay(
                targetFrame: resolution.element?.frame,
                targetPoint: resolution.point,
                label: previewLabel
            )
            return DiveExecutionResult(
                action: action,
                dryRun: true,
                executed: false,
                aborted: false,
                risk: risk,
                resolvedPoint: resolution.point,
                message: "Dry-Run 预览完成（未触发真实键鼠）",
                elapsedMs: elapsedMilliseconds(since: startClock)
            )
        }

        // 5. 高危操作安全门禁：未获显式授权时拦截
        if risk.requiresApproval && !allowHighRisk {
            return DiveExecutionResult(
                action: action,
                dryRun: false,
                executed: false,
                aborted: false,
                risk: risk,
                resolvedPoint: resolution.point,
                message: "高危操作未获授权，已拦截：\(risk.reasons.joined(separator: "；"))",
                elapsedMs: elapsedMilliseconds(since: startClock)
            )
        }

        // 6. 执行真实输入动作前再次复核急停状态
        if takeoverGuard.isAborted {
            hideOverlayAsync()
            let reason = takeoverGuard.abortReason ?? "物理夺权护栏已触发急停"
            return DiveExecutionResult(
                action: action,
                dryRun: false,
                executed: false,
                aborted: true,
                risk: risk,
                resolvedPoint: resolution.point,
                message: "已急停拒绝执行：\(reason)",
                elapsedMs: elapsedMilliseconds(since: startClock)
            )
        }

        stateLock.withLock { _isRunning = true }
        defer {
            stateLock.withLock { _isRunning = false }
        }

        do {
            let finalPoint = try await inputActor.perform(
                action: action,
                resolvedPoint: resolution.point,
                screenBounds: screenBounds
            )
            stateLock.withLock {
                _recentActionCount += 1
            }
            hideOverlayAsync()
            return DiveExecutionResult(
                action: action,
                dryRun: false,
                executed: true,
                aborted: false,
                risk: risk,
                resolvedPoint: finalPoint ?? resolution.point,
                message: "执行成功",
                elapsedMs: elapsedMilliseconds(since: startClock)
            )
        } catch let inputError as DiveInputError {
            if case .aborted(let abortMsg) = inputError {
                hideOverlayAsync()
                return DiveExecutionResult(
                    action: action,
                    dryRun: false,
                    executed: false,
                    aborted: true,
                    risk: risk,
                    resolvedPoint: resolution.point,
                    message: "执行中断：\(abortMsg)",
                    elapsedMs: elapsedMilliseconds(since: startClock)
                )
            }
            return DiveExecutionResult(
                action: action,
                dryRun: false,
                executed: false,
                aborted: false,
                risk: risk,
                resolvedPoint: resolution.point,
                message: inputError.localizedDescription,
                elapsedMs: elapsedMilliseconds(since: startClock)
            )
        } catch {
            return DiveExecutionResult(
                action: action,
                dryRun: false,
                executed: false,
                aborted: false,
                risk: risk,
                resolvedPoint: resolution.point,
                message: error.localizedDescription,
                elapsedMs: elapsedMilliseconds(since: startClock)
            )
        }
    }

    // MARK: - 紧急刹停

    /// 立即触发急停标志并隐藏屏幕视觉叠加层
    public func abort(reason: String = "用户主动触发急停") {
        takeoverGuard.triggerAbort(reason: reason)
        stateLock.withLock {
            _isRunning = false
        }
        hideOverlayAsync()
    }

    // MARK: - 内部几何解析与叠加层调度

    private func resolveScreenBounds(from observation: DiveObservation?) async -> DiveRect {
        if let obs = observation, obs.screenWidth > 0, obs.screenHeight > 0 {
            return DiveRect(x: 0, y: 0, width: obs.screenWidth, height: obs.screenHeight)
        }
        return await screenBoundsProvider()
    }

    private func resolveTargetGeometry(
        action: DiveAction,
        observation: DiveObservation?,
        screenBounds: DiveRect
    ) -> (element: DiveUiElement?, point: DiveRect?) {
        if let markId = action.markId {
            guard let element = observation?.elements.first(where: { $0.markId == markId }) else {
                return (nil, nil)
            }
            let center = DiveRect(
                x: element.frame.centerX,
                y: element.frame.centerY,
                width: 0,
                height: 0
            ).clamped(to: screenBounds)
            return (element, center)
        }

        if let x = action.x, let y = action.y {
            let point = DiveRect(x: x, y: y, width: 0, height: 0).clamped(to: screenBounds)
            let hitElement = observation?.elements.first(where: { $0.frame.contains(x: point.x, y: point.y) })
            return (hitElement, point)
        }

        return (nil, nil)
    }

    private func showSetOfMarkOverlay(elements: [DiveUiElement]) async {
        guard let presenter = overlayPresenter else { return }
        await MainActor.run {
            presenter.showSetOfMark(elements: elements, autoHideAfter: 2.5)
        }
    }

    private func showDryRunOverlay(targetFrame: DiveRect?, targetPoint: DiveRect?, label: String) async {
        guard let presenter = overlayPresenter else { return }
        await MainActor.run {
            presenter.showDryRunPreview(
                targetFrame: targetFrame,
                targetPoint: targetPoint,
                label: label,
                autoHideAfter: 2.0
            )
        }
    }

    private func hideOverlayAsync() {
        guard let presenter = overlayPresenter else { return }
        Task { @MainActor in
            presenter.hide(animated: true)
        }
    }

    private func elapsedMilliseconds(since start: ContinuousClock.Instant) -> Int64 {
        let duration = ContinuousClock.now - start
        let millis = Double(duration.components.seconds) * 1000.0 +
            Double(duration.components.attoseconds) / 1_000_000_000_000_000.0
        return max(0, Int64(millis.rounded()))
    }
}
