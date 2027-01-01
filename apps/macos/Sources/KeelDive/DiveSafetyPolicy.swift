// KeelDive 安全策略、隐私应用黑名单与无阻塞权限检测
// 在任何键鼠指令落盘或执行前完成隐私隔离与高危操作拦截

import ApplicationServices
import CoreGraphics
import Foundation

// MARK: - 权限状态实时检测

public extension DivePermissionStatus {
    /// 非阻塞查询辅助功能（Accessibility）与屏幕录制权限状态，绝不弹出系统授权提示框
    static func current() -> DivePermissionStatus {
        DivePermissionStatus(
            accessibilityGranted: AXIsProcessTrusted(),
            screenRecordingGranted: CGPreflightScreenCaptureAccess()
        )
    }
}

// MARK: - 安全策略与风险评估引擎

/// KeelDive 动作安全策略与隐私保护规则引擎
public struct DiveSafetyPolicy: Sendable, Equatable {
    /// 内置默认隐私保护应用 Bundle ID 黑名单（小写归一化存储）
    public static let defaultPrivacyBundleIds: Set<String> = [
        "com.1password.1password",
        "com.agilebits.onepassword7",
        "com.apple.keychainaccess",
        "com.apple.passwords",
        "com.bitwarden.desktop",
        "org.keepassxc.keepassxc",
        "com.lastpass.lastpass",
        "com.dashlane.dashlane",
    ]

    /// 常见隐私应用的本地化显示名称（用于 focusApp 按名称匹配时的额外防护）
    private static let defaultPrivacyAppNames: Set<String> = [
        "1password",
        "1password 7",
        "keychain access",
        "钥匙串访问",
        "passwords",
        "密码",
        "bitwarden",
        "keepassxc",
        "lastpass",
        "dashlane",
    ]

    /// 需要进行整词 / CamelCase / 分隔符分词匹配的高危英文关键词
    private static let highRiskAsciiTokens: [String] = [
        "delete",
        "remove",
        "pay",
        "payment",
        "checkout",
        "transfer",
        "send",
        "publish",
        "merge",
        "sudo",
    ]

    /// 需要进行子串精确匹配的中英文及命令行高危片段
    private static let highRiskSubstrings: [String] = [
        "删除",
        "清空",
        "支付",
        "付款",
        "转账",
        "发送",
        "发布",
        "force push",
        "push --force",
        "push -f",
        "rm -rf",
        "rm -fr",
    ]

    /// 允许的外部跳转 URL 协议白名单
    private static let allowedUrlSchemes: Set<String> = ["http", "https"]

    /// 当前生效的隐私应用黑名单（小写归一化）
    public private(set) var privacyBundleIds: Set<String>

    /// 用户追加的高危关键词列表（小写归一化）
    public private(set) var additionalHighRiskKeywords: [String]

    public init(
        additionalPrivacyBundleIds: [String] = [],
        additionalHighRiskKeywords: [String] = []
    ) {
        var merged = Self.defaultPrivacyBundleIds
        for id in additionalPrivacyBundleIds {
            let trimmed = id.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
            if !trimmed.isEmpty {
                merged.insert(trimmed)
            }
        }
        self.privacyBundleIds = merged
        self.additionalHighRiskKeywords = additionalHighRiskKeywords
            .map { $0.trimmingCharacters(in: .whitespacesAndNewlines).lowercased() }
            .filter { !$0.isEmpty }
    }

    /// 动态追加隐私拦截应用 Bundle ID
    public mutating func addPrivacyBundleId(_ bundleId: String) {
        let normalized = bundleId.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        if !normalized.isEmpty {
            privacyBundleIds.insert(normalized)
        }
    }

    /// 判断给定 Bundle ID 是否命中隐私黑名单
    public func isPrivacyBlocked(bundleId: String) -> Bool {
        let normalized = bundleId.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        guard !normalized.isEmpty else { return false }
        return privacyBundleIds.contains(normalized)
    }

    /// 判断应用名称或 Bundle ID 是否命中隐私黑名单
    public func isPrivacyBlocked(appNameOrBundleId: String) -> Bool {
        let normalized = appNameOrBundleId.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        guard !normalized.isEmpty else { return false }
        return privacyBundleIds.contains(normalized) || Self.defaultPrivacyAppNames.contains(normalized)
    }

    /// 评估指定动作在当前观测上下文中的安全风险等级
    public func assess(action: DiveAction, observation: DiveObservation?) -> DiveRiskAssessment {
        var highestLevel: DiveRiskLevel = .low
        var reasons: [String] = []

        func elevate(to level: DiveRiskLevel, reason: String) {
            if level > highestLevel {
                highestLevel = level
            }
            if !reasons.contains(reason) {
                reasons.append(reason)
            }
        }

        // 1. 隐私应用黑名单检查（前台窗口、观测脱敏状态、目标控件所属应用、目标切换应用）
        if let activeBundleId = observation?.activeBundleId, isPrivacyBlocked(bundleId: activeBundleId) {
            elevate(to: .high, reason: "前台应用命中隐私黑名单（\(activeBundleId)）")
        }
        if observation?.privacyRedacted == true {
            elevate(to: .high, reason: "当前桌面观测处于隐私脱敏保护状态")
        }

        let targetElement = resolveTargetElement(action: action, observation: observation)
        if let elementBundleId = targetElement?.bundleId, isPrivacyBlocked(bundleId: elementBundleId) {
            elevate(to: .high, reason: "目标元素所属应用命中隐私黑名单（\(elementBundleId)）")
        }
        if action.kind == .focusApp, let appTarget = action.appNameOrBundleId, isPrivacyBlocked(appNameOrBundleId: appTarget) {
            elevate(to: .high, reason: "目标切换应用命中隐私黑名单（\(appTarget)）")
        }

        // 2. 目标元素文本与输入文本的高危关键词检查
        let textCandidates: [String?] = [
            targetElement?.title,
            targetElement?.valuePreview,
            action.text,
        ]
        var matchedKeywords: [String] = []
        for candidate in textCandidates {
            guard let candidate, !candidate.isEmpty else { continue }
            for kw in detectHighRiskKeywords(in: candidate) where !matchedKeywords.contains(kw) {
                matchedKeywords.append(kw)
            }
        }
        if !matchedKeywords.isEmpty {
            elevate(
                to: .high,
                reason: "命中高危操作关键词：\(matchedKeywords.joined(separator: ", "))"
            )
        }

        // 3. 高危快捷键检查（cmd+delete、cmd+q、cmd+shift+delete）
        if action.kind == .hotkey {
            let normalizedKeys = normalizeHotkeyTokens(action.keys ?? [])
            if normalizedKeys.contains("cmd") && normalizedKeys.contains("q") {
                elevate(to: .high, reason: "命中高危退出快捷键（cmd+q）")
            }
            if normalizedKeys.contains("cmd") && normalizedKeys.contains("shift") && normalizedKeys.contains("delete") {
                elevate(to: .high, reason: "命中高危永久清空快捷键（cmd+shift+delete）")
            } else if normalizedKeys.contains("cmd") && normalizedKeys.contains("delete") {
                elevate(to: .high, reason: "命中高危删除快捷键（cmd+delete）")
            }
        }

        // 4. URL 协议安全检查（仅允许 http / https）
        if action.kind == .openUrl {
            let rawUrl = (action.url ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
            if let parsed = URL(string: rawUrl), let scheme = parsed.scheme?.lowercased(), Self.allowedUrlSchemes.contains(scheme) {
                // 安全的 http/https 跳转保持 low 风险
            } else {
                elevate(to: .high, reason: "拦截非 http/https 协议或无效 URL：\(rawUrl)")
            }
        }

        // 5. 若未命中任何高危规则，则按动作基础类型定级
        if highestLevel < .high {
            switch action.kind {
            case .typeText, .hotkey:
                elevate(to: .medium, reason: "常规文字输入或快捷键操作")
            case .clickElement, .clickPoint, .doubleClick, .rightClick, .scroll, .focusApp, .openUrl, .wait:
                if reasons.isEmpty {
                    reasons.append("只读或常规低风险操作")
                }
            }
        }

        return DiveRiskAssessment(
            level: highestLevel,
            requiresApproval: highestLevel == .high,
            reasons: reasons
        )
    }

    // MARK: - 内部辅助方法

    private func resolveTargetElement(action: DiveAction, observation: DiveObservation?) -> DiveUiElement? {
        guard let elements = observation?.elements, !elements.isEmpty else { return nil }
        if let markId = action.markId {
            return elements.first(where: { $0.markId == markId })
        }
        if let x = action.x, let y = action.y {
            return elements.first(where: { $0.frame.contains(x: x, y: y) })
        }
        return nil
    }

    /// 识别文本中的高危关键词（兼顾中文子串、命令行片段与英文分词/驼峰词边界）
    private func detectHighRiskKeywords(in text: String) -> [String] {
        let lowercased = text.lowercased()
        let collapsedWhitespace = lowercased
            .components(separatedBy: .whitespacesAndNewlines)
            .filter { !$0.isEmpty }
            .joined(separator: " ")

        var matches: [String] = []

        // 检查中文及多词命令子串
        for pattern in Self.highRiskSubstrings where collapsedWhitespace.contains(pattern) {
            if !matches.contains(pattern) {
                matches.append(pattern)
            }
        }

        // 检查用户追加的高危关键词
        for custom in additionalHighRiskKeywords where collapsedWhitespace.contains(custom) {
            if !matches.contains(custom) {
                matches.append(custom)
            }
        }

        // 对英文标识符做驼峰拆分与非字母数字分词，避免 "payload" 误命中 "pay"
        let asciiTokens = tokenizeAsciiIdentifiers(text)
        for token in Self.highRiskAsciiTokens where asciiTokens.contains(token) {
            if !matches.contains(token) {
                matches.append(token)
            }
        }

        return matches
    }

    private func tokenizeAsciiIdentifiers(_ text: String) -> Set<String> {
        var tokens: Set<String> = []
        var current = ""

        func flush() {
            if !current.isEmpty {
                tokens.insert(current.lowercased())
                current.removeAll(keepingCapacity: true)
            }
        }

        for scalar in text.unicodeScalars {
            if CharacterSet.alphanumerics.contains(scalar), scalar.isASCII {
                let ch = Character(scalar)
                // 驼峰边界切分（例如 DeleteAll -> delete, all）
                if ch.isUppercase, let last = current.last, last.isLowercase {
                    flush()
                }
                current.append(ch)
            } else {
                flush()
            }
        }
        flush()
        return tokens
    }

    private func normalizeHotkeyTokens(_ keys: [String]) -> Set<String> {
        var normalized: Set<String> = []
        for raw in keys {
            let parts = raw.split(separator: "+").map { String($0) }
            for part in parts {
                let cleaned = part.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
                guard !cleaned.isEmpty else { continue }
                switch cleaned {
                case "command", "cmd", "meta", "super", "⌘":
                    normalized.insert("cmd")
                case "shift", "⇧":
                    normalized.insert("shift")
                case "option", "opt", "alt", "⌥":
                    normalized.insert("opt")
                case "control", "ctrl", "⌃":
                    normalized.insert("ctrl")
                case "delete", "backspace", "del", "forwarddelete", "⌫", "⌦":
                    normalized.insert("delete")
                default:
                    normalized.insert(cleaned)
                }
            }
        }
        return normalized
    }
}
