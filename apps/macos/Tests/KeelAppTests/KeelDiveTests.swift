// KeelDive 桌面执行臂全量确定性单元测试
// 全程使用纯函数测试与协议 Mock 驱动，绝不移动真实鼠标、绝不弹出系统权限框

import CoreGraphics
import Foundation
import Testing
@testable import KeelDive

// MARK: - 确定性测试用 Mock 驱动与叠加层桩

/// 线程安全的 Mock 桌面输入驱动，精确记录所有派发动作及坐标
private final class MockDiveInputDriver: DiveInputDriver, @unchecked Sendable {
    enum RecordedCall: Equatable, Sendable {
        case click(x: Double, y: Double, clickCount: Int, button: DiveMouseButton)
        case typeText(String)
        case hotkey([String])
        case scroll(deltaX: Double, deltaY: Double, atX: Double?, atY: Double?)
        case focusApp(String)
        case openUrl(String)
    }

    private let lock = NSLock()
    private var _calls: [RecordedCall] = []

    var calls: [RecordedCall] {
        lock.withLock { _calls }
    }

    func click(x: Double, y: Double, clickCount: Int, button: DiveMouseButton) async throws {
        lock.withLock {
            _calls.append(.click(x: x, y: y, clickCount: clickCount, button: button))
        }
    }

    func typeText(_ text: String) async throws {
        lock.withLock {
            _calls.append(.typeText(text))
        }
    }

    func hotkey(_ keys: [String]) async throws {
        lock.withLock {
            _calls.append(.hotkey(keys))
        }
    }

    func scroll(deltaX: Double, deltaY: Double, atX: Double?, atY: Double?) async throws {
        lock.withLock {
            _calls.append(.scroll(deltaX: deltaX, deltaY: deltaY, atX: atX, atY: atY))
        }
    }

    func focusApp(_ appNameOrBundleId: String) async throws {
        lock.withLock {
            _calls.append(.focusApp(appNameOrBundleId))
        }
    }

    func openUrl(_ url: URL) async throws {
        lock.withLock {
            _calls.append(.openUrl(url.absoluteString))
        }
    }
}

/// 线程安全的 Mock 叠加层展示桩
@MainActor
private final class MockOverlayPresenter: DiveOverlayPresenting {
    private(set) var setOfMarkCount: Int = 0
    private(set) var dryRunLabels: [String] = []
    private(set) var hideCount: Int = 0

    func showSetOfMark(elements: [DiveUiElement], autoHideAfter: TimeInterval?) {
        setOfMarkCount += 1
    }

    func showDryRunPreview(
        targetFrame: DiveRect?,
        targetPoint: DiveRect?,
        label: String,
        autoHideAfter: TimeInterval?
    ) {
        dryRunLabels.append(label)
    }

    func hide(animated: Bool) {
        hideCount += 1
    }
}

// MARK: - 单元测试套件

@Suite("KeelDive 原生桌面执行臂测试")
struct KeelDiveTests {
    // MARK: - 测试夹具

    private func makeSampleObservation(
        activeBundleId: String = "com.apple.TextEdit",
        privacyRedacted: Bool = false,
        elements: [DiveUiElement]? = nil
    ) -> DiveObservation {
        let defaultElements = elements ?? [
            DiveUiElement(
                markId: 1,
                role: "Button",
                title: "保存",
                frame: DiveRect(x: 400, y: 160, width: 40, height: 40),
                enabled: true,
                actionable: true,
                bundleId: activeBundleId
            ),
            DiveUiElement(
                markId: 2,
                role: "Button",
                title: "删除项目",
                frame: DiveRect(x: 500, y: 160, width: 80, height: 40),
                enabled: true,
                actionable: true,
                bundleId: activeBundleId
            ),
            DiveUiElement(
                markId: 3,
                role: "TextField",
                title: "备注",
                valuePreview: "hello",
                frame: DiveRect(x: 100, y: 240, width: 200, height: 32),
                enabled: true,
                actionable: true,
                bundleId: activeBundleId
            ),
        ]

        return DiveObservation(
            observationId: "obs-test-001",
            capturedAtMs: 1_767_225_600_000,
            activeAppName: "TextEdit",
            activeBundleId: activeBundleId,
            windowTitle: "草稿.txt",
            screenWidth: 1440,
            screenHeight: 900,
            elements: defaultElements,
            screenshotPath: nil,
            frameChanged: true,
            privacyRedacted: privacyRedacted
        )
    }

    private func makeSolidImage(width: Int, height: Int, gray: UInt8) -> CGImage {
        let colorSpace = CGColorSpaceCreateDeviceGray()
        let pixels = [UInt8](repeating: gray, count: width * height)
        let provider = CGDataProvider(data: Data(pixels) as CFData)!
        return CGImage(
            width: width,
            height: height,
            bitsPerComponent: 8,
            bitsPerPixel: 8,
            bytesPerRow: width,
            space: colorSpace,
            bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.none.rawValue),
            provider: provider,
            decode: nil,
            shouldInterpolate: false,
            intent: .defaultIntent
        )!
    }

    // MARK: - 1. DiveModels 与几何钳位

    @Test("DiveRect 中心计算、边界钳位与模型 JSON 编解码往返")
    func modelsAndGeometryClamping() throws {
        let rect = DiveRect(x: 400, y: 160, width: 40, height: 40)
        #expect(rect.centerX == 420)
        #expect(rect.centerY == 180)

        let bounds = DiveRect(x: 0, y: 0, width: 1440, height: 900)
        let outOfBoundsPoint = DiveRect(x: -50, y: 1200, width: 0, height: 0).clamped(to: bounds)
        #expect(outOfBoundsPoint == DiveRect(x: 0, y: 900, width: 0, height: 0))

        let obs = makeSampleObservation()
        let encoded = try JSONEncoder().encode(obs)
        let decoded = try JSONDecoder().decode(DiveObservation.self, from: encoded)
        #expect(decoded == obs)
    }

    // MARK: - 2. DiveSafetyPolicy 风险评估与隐私黑名单

    @Test("DiveSafetyPolicy：拦截隐私黑名单、高危中英文关键词/快捷键/协议，放行安全操作")
    func safetyPolicyAssessment() {
        var policy = DiveSafetyPolicy(additionalPrivacyBundleIds: ["com.custom.vault"])
        policy.addPrivacyBundleId("com.example.secret")

        // 默认隐私黑名单应命中（大小写无关）
        #expect(policy.isPrivacyBlocked(bundleId: "com.1password.1password"))
        #expect(policy.isPrivacyBlocked(bundleId: "com.apple.Passwords"))
        #expect(policy.isPrivacyBlocked(bundleId: "com.apple.keychainaccess"))
        #expect(policy.isPrivacyBlocked(bundleId: "com.bitwarden.desktop"))
        #expect(policy.isPrivacyBlocked(bundleId: "org.keepassxc.keepassxc"))
        #expect(policy.isPrivacyBlocked(bundleId: "com.custom.vault"))
        #expect(policy.isPrivacyBlocked(bundleId: "com.example.secret"))

        // 1Password 前台窗口触发 high + requiresApproval
        let privObs = makeSampleObservation(activeBundleId: "com.1password.1password")
        let clickInPriv = DiveAction(kind: .clickElement, markId: 1, reason: "点击按钮")
        let privRisk = policy.assess(action: clickInPriv, observation: privObs)
        #expect(privRisk.level == .high)
        #expect(privRisk.requiresApproval == true)

        // 中文高危按钮“删除”与“支付”
        let normalObs = makeSampleObservation()
        let deleteBtnRisk = policy.assess(
            action: DiveAction(kind: .clickElement, markId: 2, reason: "删除按钮"),
            observation: normalObs
        )
        #expect(deleteBtnRisk.level == .high)
        #expect(deleteBtnRisk.requiresApproval == true)

        let payObs = makeSampleObservation(elements: [
            DiveUiElement(
                markId: 1,
                role: "Button",
                title: "立即支付 ¥99",
                frame: DiveRect(x: 10, y: 10, width: 100, height: 32)
            ),
            DiveUiElement(
                markId: 2,
                role: "Button",
                title: "Inspect Payload",
                frame: DiveRect(x: 10, y: 60, width: 120, height: 32)
            ),
        ])
        let payRisk = policy.assess(action: DiveAction(kind: .clickElement, markId: 1), observation: payObs)
        #expect(payRisk.level == .high)
        #expect(payRisk.requiresApproval == true)

        // "Payload" 不应误判为 "pay"
        let payloadRisk = policy.assess(action: DiveAction(kind: .clickElement, markId: 2), observation: payObs)
        #expect(payloadRisk.level == .low)
        #expect(payloadRisk.requiresApproval == false)

        // 高危命令输入（rm -rf / sudo / force push）
        let rmRisk = policy.assess(
            action: DiveAction(kind: .typeText, text: "sudo rm -rf /tmp/demo"),
            observation: normalObs
        )
        #expect(rmRisk.level == .high)
        #expect(rmRisk.requiresApproval == true)

        let forcePushRisk = policy.assess(
            action: DiveAction(kind: .typeText, text: "git force push"),
            observation: normalObs
        )
        #expect(forcePushRisk.level == .high)
        #expect(forcePushRisk.requiresApproval == true)

        // 高危快捷键（cmd+q / cmd+delete / cmd+shift+delete）
        for combo in [["cmd", "q"], ["cmd", "delete"], ["cmd", "shift", "delete"]] {
            let keyRisk = policy.assess(action: DiveAction(kind: .hotkey, keys: combo), observation: normalObs)
            #expect(keyRisk.level == .high)
            #expect(keyRisk.requiresApproval == true)
        }

        // 非 http/https URL 拦截（javascript: / file://）
        let jsUrlRisk = policy.assess(
            action: DiveAction(kind: .openUrl, url: "javascript:alert(1)"),
            observation: normalObs
        )
        #expect(jsUrlRisk.level == .high)
        #expect(jsUrlRisk.requiresApproval == true)

        let fileUrlRisk = policy.assess(
            action: DiveAction(kind: .openUrl, url: "file:///etc/passwd"),
            observation: normalObs
        )
        #expect(fileUrlRisk.level == .high)
        #expect(fileUrlRisk.requiresApproval == true)

        // 常规输入与快捷键返回 medium，不强制审批
        let normalTypeRisk = policy.assess(
            action: DiveAction(kind: .typeText, text: "你好 KeelDive"),
            observation: normalObs
        )
        #expect(normalTypeRisk.level == .medium)
        #expect(normalTypeRisk.requiresApproval == false)

        let normalCopyKeyRisk = policy.assess(
            action: DiveAction(kind: .hotkey, keys: ["cmd", "c"]),
            observation: normalObs
        )
        #expect(normalCopyKeyRisk.level == .medium)
        #expect(normalCopyKeyRisk.requiresApproval == false)

        // 安全点击、滚动、等待、聚焦与 https 跳转返回 low
        let safeClickRisk = policy.assess(
            action: DiveAction(kind: .clickElement, markId: 1),
            observation: normalObs
        )
        #expect(safeClickRisk.level == .low)
        #expect(safeClickRisk.requiresApproval == false)

        let scrollRisk = policy.assess(action: DiveAction(kind: .scroll, deltaY: -120), observation: normalObs)
        #expect(scrollRisk.level == .low)

        let httpsRisk = policy.assess(action: DiveAction(kind: .openUrl, url: "https://example.com"), observation: normalObs)
        #expect(httpsRisk.level == .low)
    }

    // MARK: - 3. AxTreeInspector.assignMarks 与 compactPromptSummary

    @Test("AxTreeInspector.assignMarks 过滤不可见/零尺寸/非交互节点并生成连续 #1..#N 与摘要")
    func axAssignMarksAndPromptSummary() {
        let rawNodes: [DiveRawAxNode] = [
            // 零尺寸节点 -> 应过滤
            DiveRawAxNode(
                role: "AXButton",
                title: "零尺寸",
                frame: DiveRect(x: 10, y: 10, width: 0, height: 30)
            ),
            // 不可见节点 -> 应过滤
            DiveRawAxNode(
                role: "AXButton",
                title: "隐藏按钮",
                frame: DiveRect(x: 10, y: 10, width: 80, height: 30),
                visible: false
            ),
            // 静态文本无交互动作 -> 应过滤
            DiveRawAxNode(
                role: "AXStaticText",
                title: "说明文字",
                frame: DiveRect(x: 20, y: 20, width: 100, height: 20)
            ),
            // 合法按钮 #1
            DiveRawAxNode(
                role: "AXButton",
                title: "保存",
                frame: DiveRect(x: 400, y: 160, width: 40, height: 40),
                bundleId: "com.apple.TextEdit"
            ),
            // 合法输入框 #2
            DiveRawAxNode(
                role: "AXTextField",
                title: "搜索",
                valuePreview: "keel",
                frame: DiveRect(x: 100, y: 50, width: 200, height: 30),
                bundleId: "com.apple.TextEdit"
            ),
            // 超出 maxElements=2 时应截断
            DiveRawAxNode(
                role: "AXLink",
                title: "更多文档",
                frame: DiveRect(x: 100, y: 100, width: 80, height: 20),
                bundleId: "com.apple.TextEdit"
            ),
        ]

        let marked = AxTreeInspector.assignMarks(rawNodes: rawNodes, maxElements: 2)
        #expect(marked.count == 2)
        #expect(marked[0].markId == 1)
        #expect(marked[0].role == "Button")
        #expect(marked[0].title == "保存")
        #expect(marked[1].markId == 2)
        #expect(marked[1].role == "TextField")
        #expect(marked[1].valuePreview == "keel")

        let obs = makeSampleObservation(elements: marked)
        let summary = obs.compactPromptSummary(maxElements: 10)
        #expect(summary.contains("#1 [Button] \"保存\" @(420, 180)"))
        #expect(summary.contains("#2 [TextField] \"搜索\" @(200, 65)"))

        let truncatedSummary = obs.compactPromptSummary(maxElements: 1)
        #expect(truncatedSummary.contains("#1 [Button] \"保存\" @(420, 180)"))
        #expect(!truncatedSummary.contains("#2 [TextField]"))
        #expect(truncatedSummary.contains("已截断"))
    }

    // MARK: - 4. FrameChangeGate 与 SetOfMarkRenderer

    @Test("FrameChangeGate：相同帧不触发变化，明显变化帧触发变化，SetOfMark 落盘 0o600")
    func frameChangeGateAndRenderer() throws {
        var gate = FrameChangeGate(threshold: 1.5)

        let darkImg = makeSolidImage(width: 64, height: 36, gray: 20)
        let sameImg = makeSolidImage(width: 64, height: 36, gray: 20)
        let brightImg = makeSolidImage(width: 64, height: 36, gray: 220)

        let first = gate.evaluate(image: darkImg)
        #expect(first.changed == true)

        let second = gate.evaluate(image: sameImg)
        #expect(second.changed == false)
        #expect(second.mad < 1.5)

        let third = gate.evaluate(image: brightImg)
        #expect(third.changed == true)
        #expect(third.mad >= 1.5)

        // 验证 SetOfMark 标注与受限 0o600 PNG 写入
        let sampleElement = DiveUiElement(
            markId: 1,
            role: "Button",
            title: "保存",
            frame: DiveRect(x: 10, y: 10, width: 30, height: 14)
        )
        let annotated = SetOfMarkRenderer.annotate(
            image: darkImg,
            elements: [sampleElement],
            screenWidth: 64,
            screenHeight: 36
        )
        #expect(annotated != nil)

        let tempDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("keel-dive-test-\(UUID().uuidString)", isDirectory: true)
        defer { try? FileManager.default.removeItem(at: tempDir) }

        let pngURL = tempDir.appendingPathComponent("obs-unit.png")
        try SetOfMarkRenderer.writePng(image: annotated!, to: pngURL)

        let attrs = try FileManager.default.attributesOfItem(atPath: pngURL.path)
        let posixPerms = (attrs[.posixPermissions] as? NSNumber)?.intValue
        #expect(posixPerms == 0o600)
    }

    // MARK: - 5. PhysicalTakeoverGuard 物理夺权与急停

    private final class TakeoverRecorder: @unchecked Sendable {
        private let lock = NSLock()
        private var items: [String] = []

        func record(_ reason: String) {
            lock.withLock {
                items.append(reason)
            }
        }

        var count: Int {
            lock.withLock { items.count }
        }
    }

    @Test("PhysicalTakeoverGuard：Esc 立即急停、微抖动不误报、大位移触发接管、reset 可复位")
    func physicalTakeoverGuardStateMachine() {
        let guardBox = PhysicalTakeoverGuard(mouseMoveThresholdPt: 18.0)
        let recorder = TakeoverRecorder()
        guardBox.setOnTakeover { reason in
            recorder.record(reason)
        }

        // 非 Esc 按键不触发急停
        #expect(guardBox.handleKeyCode(0) == false)
        #expect(guardBox.isAborted == false)

        // 微小抖动（约 7.07pt <= 18pt）不误报
        #expect(guardBox.evaluateMouseDelta(currentX: 405, currentY: 185, expectedAiX: 400, expectedAiY: 180) == false)
        #expect(guardBox.isAborted == false)

        // Esc (keyCode 53) 立刻急停并触发回调
        #expect(guardBox.handleKeyCode(53) == true)
        #expect(guardBox.isAborted == true)
        #expect(recorder.count == 1)

        // reset 后恢复正常，随后验证大位移人工移动（25pt > 18pt）触发接管急停
        guardBox.reset()
        #expect(guardBox.isAborted == false)
        #expect(guardBox.abortReason == nil)

        #expect(guardBox.evaluateMouseDelta(currentX: 425, currentY: 180, expectedAiX: 400, expectedAiY: 180) == true)
        #expect(guardBox.isAborted == true)
        #expect(recorder.count == 2)
    }

    // MARK: - 6. 键码解析与非 http/https 防护

    @Test("DiveKeyCodeMapper 与 focusApp 隐私应用拦截")
    func keyCodeMapperAndFocusAppPrivacy() {
        let cmdShiftP = DiveKeyCodeMapper.parse(keys: ["cmd+shift+p"])
        #expect(cmdShiftP != nil)
        #expect(cmdShiftP?.flags.contains(.maskCommand) == true)
        #expect(cmdShiftP?.flags.contains(.maskShift) == true)

        let unknownKey = DiveKeyCodeMapper.parse(keys: ["cmd", "nonexistent_key"])
        #expect(unknownKey == nil)

        let policy = DiveSafetyPolicy()
        let focusPriv = DiveAction(kind: .focusApp, appNameOrBundleId: "1Password", reason: "切到密码管理器")
        let focusPrivRisk = policy.assess(action: focusPriv, observation: nil)
        #expect(focusPrivRisk.level == .high)
        #expect(focusPrivRisk.requiresApproval == true)

        let focusTerminal = DiveAction(kind: .focusApp, appNameOrBundleId: "com.apple.Terminal", reason: "切到终端")
        let focusSafeRisk = policy.assess(action: focusTerminal, observation: nil)
        #expect(focusSafeRisk.level == .low)
        #expect(focusSafeRisk.requiresApproval == false)
    }

    // MARK: - 6. DiveCoordinator + MockDiveInputDriver 端到端编排测试

    @Test("DiveCoordinator：Dry-Run 仅预览解析中心点、高危未授权拦截、授权放行、急停拒绝")
    func coordinatorDryRunRiskAndAbortFlow() async {
        let mockDriver = MockDiveInputDriver()
        let overlay = await MainActor.run { MockOverlayPresenter() }
        let guardBox = PhysicalTakeoverGuard()

        let coordinator = DiveCoordinator(
            safetyPolicy: DiveSafetyPolicy(),
            takeoverGuard: guardBox,
            inputDriver: mockDriver,
            overlay: overlay,
            dryRunEnabled: true,
            permissionProvider: {
                DivePermissionStatus(accessibilityGranted: true, screenRecordingGranted: true)
            },
            screenBoundsProvider: {
                DiveRect(x: 0, y: 0, width: 1440, height: 900)
            }
        )

        let initialStatus = coordinator.status()
        #expect(initialStatus.permissions.isReady == true)
        #expect(initialStatus.dryRunEnabled == true)
        #expect(initialStatus.isAborted == false)
        #expect(initialStatus.privacyBundleCount >= 6)

        let obs = makeSampleObservation()

        // 1. Dry-Run 模式点击 #1 "保存"（frame: 400,160,40,40 -> 中心 420,180）
        // 不触发真实驱动，但准确解析出中心坐标
        let dryAction = DiveAction(kind: .clickElement, markId: 1, reason: "保存草稿")
        let dryResult = await coordinator.execute(
            action: dryAction,
            observation: obs,
            dryRun: true,
            allowHighRisk: false
        )
        #expect(dryResult.dryRun == true)
        #expect(dryResult.executed == false)
        #expect(dryResult.aborted == false)
        #expect(dryResult.risk.level == .low)
        #expect(dryResult.resolvedPoint == DiveRect(x: 420, y: 180, width: 0, height: 0))
        #expect(mockDriver.calls.isEmpty)

        // 2. 高危动作（点击 #2 "删除项目"）未授权时被拦截
        let deleteAction = DiveAction(kind: .clickElement, markId: 2, reason: "点击删除")
        let blockedResult = await coordinator.execute(
            action: deleteAction,
            observation: obs,
            dryRun: false,
            allowHighRisk: false
        )
        #expect(blockedResult.executed == false)
        #expect(blockedResult.risk.level == .high)
        #expect(blockedResult.risk.requiresApproval == true)
        #expect(mockDriver.calls.isEmpty)

        // 3. 显式授权 allowHighRisk = true 后正常执行并精确记录到驱动（中心 540, 180）
        let allowedResult = await coordinator.execute(
            action: deleteAction,
            observation: obs,
            dryRun: false,
            allowHighRisk: true
        )
        #expect(allowedResult.executed == true)
        #expect(allowedResult.aborted == false)
        #expect(allowedResult.resolvedPoint == DiveRect(x: 540, y: 180, width: 0, height: 0))
        #expect(mockDriver.calls == [.click(x: 540, y: 180, clickCount: 1, button: .left)])
        #expect(coordinator.status().recentActionCount == 1)

        // 4. 坐标超界点应严格钳位到屏幕边界内
        let outOfBoundsClick = DiveAction(kind: .clickPoint, x: 5000, y: -30, reason: "边界测试")
        let clampedResult = await coordinator.execute(
            action: outOfBoundsClick,
            observation: obs,
            dryRun: false,
            allowHighRisk: false
        )
        #expect(clampedResult.executed == true)
        #expect(clampedResult.resolvedPoint == DiveRect(x: 1440, y: 0, width: 0, height: 0))
        #expect(mockDriver.calls.last == .click(x: 1440, y: 0, clickCount: 1, button: .left))

        // 5. 触发急停后拒绝执行一切后续动作
        coordinator.abort(reason: "测试急停")
        #expect(coordinator.status().isAborted == true)

        let postAbortResult = await coordinator.execute(
            action: dryAction,
            observation: obs,
            dryRun: false,
            allowHighRisk: true
        )
        #expect(postAbortResult.executed == false)
        #expect(postAbortResult.aborted == true)
        #expect(mockDriver.calls.count == 2)
    }
}
