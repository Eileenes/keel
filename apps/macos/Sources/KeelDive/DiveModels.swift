// KeelDive 模型中立桌面执行臂核心数据模型
// 完全独立于任何特定厂商或模型协议，支持任意 LLM / VLM / CLI 通过 Set-of-Mark 语义操控 macOS

import Foundation

// MARK: - 几何与界面元素模型

/// 屏幕坐标系矩形区域（左上角为原点，单位为逻辑点 pt）
public struct DiveRect: Codable, Sendable, Equatable, Hashable {
    public let x: Double
    public let y: Double
    public let width: Double
    public let height: Double

    public init(x: Double, y: Double, width: Double, height: Double) {
        self.x = x
        self.y = y
        self.width = width
        self.height = height
    }

    /// 矩形中心 X 坐标
    public var centerX: Double {
        x + width / 2.0
    }

    /// 矩形中心 Y 坐标
    public var centerY: Double {
        y + height / 2.0
    }

    /// 将当前矩形或点钳位到指定屏幕边界内，确保不越界
    public func clamped(to bounds: DiveRect) -> DiveRect {
        let maxW = max(0.0, bounds.width)
        let maxH = max(0.0, bounds.height)
        let safeW = min(max(0.0, width), maxW)
        let safeH = min(max(0.0, height), maxH)

        let minAllowedX = bounds.x
        let maxAllowedX = bounds.x + maxW - safeW
        let minAllowedY = bounds.y
        let maxAllowedY = bounds.y + maxH - safeH

        let clampedX = min(max(x, minAllowedX), maxAllowedX)
        let clampedY = min(max(y, minAllowedY), maxAllowedY)
        return DiveRect(x: clampedX, y: clampedY, width: safeW, height: safeH)
    }

    /// 判断给定坐标点是否落入当前矩形区域内部
    public func contains(x px: Double, y py: Double) -> Bool {
        px >= x && px <= (x + width) && py >= y && py <= (y + height)
    }
}

/// 经 Set-of-Mark 编号的可交互无障碍界面元素
public struct DiveUiElement: Codable, Sendable, Equatable, Hashable {
    /// 连续分配的 Set-of-Mark 语义编号（从 1 开始）
    public let markId: Int
    /// 控件角色（例如 Button、TextField、Link 等）
    public let role: String
    /// 控件展示标题或辅助标签
    public let title: String
    /// 可选的控件当前值预览（已做截断与敏感字段脱敏）
    public let valuePreview: String?
    /// 控件在全局屏幕坐标系中的边界矩形
    public let frame: DiveRect
    /// 控件是否处于可用状态
    public let enabled: Bool
    /// 控件是否具备可交互语义
    public let actionable: Bool
    /// 控件所属应用的 Bundle Identifier
    public let bundleId: String

    public init(
        markId: Int,
        role: String,
        title: String,
        valuePreview: String? = nil,
        frame: DiveRect,
        enabled: Bool = true,
        actionable: Bool = true,
        bundleId: String = ""
    ) {
        self.markId = markId
        self.role = role
        self.title = title
        self.valuePreview = valuePreview
        self.frame = frame
        self.enabled = enabled
        self.actionable = actionable
        self.bundleId = bundleId
    }
}

/// 单次桌面环境观测快照（结构化语义树 + 可选变化门控截图）
public struct DiveObservation: Codable, Sendable, Equatable {
    public let observationId: String
    public let capturedAtMs: Int64
    public let activeAppName: String
    public let activeBundleId: String
    public let windowTitle: String
    public let screenWidth: Double
    public let screenHeight: Double
    public let elements: [DiveUiElement]
    public let screenshotPath: String?
    public let frameChanged: Bool
    public let privacyRedacted: Bool

    public init(
        observationId: String,
        capturedAtMs: Int64,
        activeAppName: String,
        activeBundleId: String,
        windowTitle: String,
        screenWidth: Double,
        screenHeight: Double,
        elements: [DiveUiElement],
        screenshotPath: String? = nil,
        frameChanged: Bool = true,
        privacyRedacted: Bool = false
    ) {
        self.observationId = observationId
        self.capturedAtMs = capturedAtMs
        self.activeAppName = activeAppName
        self.activeBundleId = activeBundleId
        self.windowTitle = windowTitle
        self.screenWidth = screenWidth
        self.screenHeight = screenHeight
        self.elements = elements
        self.screenshotPath = screenshotPath
        self.frameChanged = frameChanged
        self.privacyRedacted = privacyRedacted
    }

    /// 生成面向任意 LLM / VLM / CLI 的极简结构化语义文本表
    /// 示例行：`#1 [Button] "保存" @(420, 180)`
    public func compactPromptSummary(maxElements: Int = 60) -> String {
        var lines: [String] = []
        let safeLimit = max(0, maxElements)
        let escapedWindow = Self.sanitizeInlineText(windowTitle)
        let escapedApp = Self.sanitizeInlineText(activeAppName)

        lines.append(
            "[KeelDive Observation id=\(observationId)] " +
            "App: \(escapedApp) (\(activeBundleId)) | " +
            "Window: \"\(escapedWindow)\" | " +
            "Screen: \(Int(screenWidth.rounded()))x\(Int(screenHeight.rounded())) | " +
            "FrameChanged: \(frameChanged) | " +
            "PrivacyRedacted: \(privacyRedacted)"
        )

        if let screenshotPath, !screenshotPath.isEmpty {
            lines.append("Screenshot: \(screenshotPath)")
        }

        if privacyRedacted {
            lines.append("Elements: [隐私保护已脱敏，禁止读取敏感窗口控件]")
            return lines.joined(separator: "\n")
        }

        if elements.isEmpty || safeLimit == 0 {
            lines.append("Elements (0): (无可交互元素)")
            return lines.joined(separator: "\n")
        }

        let visibleElements = elements.prefix(safeLimit)
        lines.append("Elements (\(elements.count)):")
        for element in visibleElements {
            let cleanTitle = Self.sanitizeInlineText(element.title)
            let cx = Int(element.frame.centerX.rounded())
            let cy = Int(element.frame.centerY.rounded())
            var row = "#\(element.markId) [\(element.role)] \"\(cleanTitle)\" @(\(cx), \(cy))"
            if let preview = element.valuePreview, !preview.isEmpty {
                row += " val=\"\(Self.sanitizeInlineText(preview))\""
            }
            if !element.enabled {
                row += " [disabled]"
            }
            lines.append(row)
        }

        if elements.count > safeLimit {
            lines.append("... (共 \(elements.count) 个元素，已截断显示前 \(safeLimit) 个)")
        }

        return lines.joined(separator: "\n")
    }

    private static func sanitizeInlineText(_ text: String) -> String {
        text
            .replacingOccurrences(of: "\r\n", with: " ")
            .replacingOccurrences(of: "\n", with: " ")
            .replacingOccurrences(of: "\"", with: "'")
            .trimmingCharacters(in: .whitespacesAndNewlines)
    }
}

// MARK: - 动作与风险评估模型

/// 桌面执行动作类型
public enum DiveActionKind: String, Codable, Sendable, Equatable, CaseIterable {
    case clickElement
    case clickPoint
    case doubleClick
    case rightClick
    case typeText
    case hotkey
    case scroll
    case focusApp
    case openUrl
    case wait
}

/// 待执行的桌面动作指令
public struct DiveAction: Codable, Sendable, Equatable {
    public let kind: DiveActionKind
    public let markId: Int?
    public let x: Double?
    public let y: Double?
    public let text: String?
    public let keys: [String]?
    public let deltaX: Double?
    public let deltaY: Double?
    public let appNameOrBundleId: String?
    public let url: String?
    public let waitMs: UInt64?
    public let reason: String

    public init(
        kind: DiveActionKind,
        markId: Int? = nil,
        x: Double? = nil,
        y: Double? = nil,
        text: String? = nil,
        keys: [String]? = nil,
        deltaX: Double? = nil,
        deltaY: Double? = nil,
        appNameOrBundleId: String? = nil,
        url: String? = nil,
        waitMs: UInt64? = nil,
        reason: String = ""
    ) {
        self.kind = kind
        self.markId = markId
        self.x = x
        self.y = y
        self.text = text
        self.keys = keys
        self.deltaX = deltaX
        self.deltaY = deltaY
        self.appNameOrBundleId = appNameOrBundleId
        self.url = url
        self.waitMs = waitMs
        self.reason = reason
    }
}

/// 动作安全风险等级
public enum DiveRiskLevel: String, Codable, Sendable, Equatable, Comparable, CaseIterable {
    case low
    case medium
    case high

    private var rank: Int {
        switch self {
        case .low: return 0
        case .medium: return 1
        case .high: return 2
        }
    }

    public static func < (lhs: DiveRiskLevel, rhs: DiveRiskLevel) -> Bool {
        lhs.rank < rhs.rank
    }
}

/// 风险评估结果
public struct DiveRiskAssessment: Codable, Sendable, Equatable {
    public let level: DiveRiskLevel
    public let requiresApproval: Bool
    public let reasons: [String]

    public init(level: DiveRiskLevel, requiresApproval: Bool, reasons: [String]) {
        self.level = level
        self.requiresApproval = requiresApproval
        self.reasons = reasons
    }
}

/// 单步执行结果回执
public struct DiveExecutionResult: Codable, Sendable, Equatable {
    public let action: DiveAction
    public let dryRun: Bool
    public let executed: Bool
    public let aborted: Bool
    public let risk: DiveRiskAssessment
    public let resolvedPoint: DiveRect?
    public let message: String
    public let elapsedMs: Int64

    public init(
        action: DiveAction,
        dryRun: Bool,
        executed: Bool,
        aborted: Bool,
        risk: DiveRiskAssessment,
        resolvedPoint: DiveRect?,
        message: String,
        elapsedMs: Int64
    ) {
        self.action = action
        self.dryRun = dryRun
        self.executed = executed
        self.aborted = aborted
        self.risk = risk
        self.resolvedPoint = resolvedPoint
        self.message = message
        self.elapsedMs = elapsedMs
    }
}

// MARK: - 权限与运行时状态模型

/// macOS 桌面操控权限状态（无弹窗查询）
public struct DivePermissionStatus: Codable, Sendable, Equatable {
    public let accessibilityGranted: Bool
    public let screenRecordingGranted: Bool

    public var isReady: Bool {
        accessibilityGranted && screenRecordingGranted
    }

    public init(accessibilityGranted: Bool, screenRecordingGranted: Bool) {
        self.accessibilityGranted = accessibilityGranted
        self.screenRecordingGranted = screenRecordingGranted
    }
}

/// KeelDive 运行时状态快照
public struct DiveRuntimeStatus: Codable, Sendable, Equatable {
    public let permissions: DivePermissionStatus
    public let isRunning: Bool
    public let isAborted: Bool
    public let dryRunEnabled: Bool
    public let privacyBundleCount: Int
    public let recentActionCount: Int

    public init(
        permissions: DivePermissionStatus,
        isRunning: Bool,
        isAborted: Bool,
        dryRunEnabled: Bool,
        privacyBundleCount: Int,
        recentActionCount: Int
    ) {
        self.permissions = permissions
        self.isRunning = isRunning
        self.isAborted = isAborted
        self.dryRunEnabled = dryRunEnabled
        self.privacyBundleCount = privacyBundleCount
        self.recentActionCount = recentActionCount
    }
}
