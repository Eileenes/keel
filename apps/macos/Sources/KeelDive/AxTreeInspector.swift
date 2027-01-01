// KeelDive 无障碍树（AXUIElement）有界遍历器与 Set-of-Mark 语义编号引擎
// 提取纯函数 assignMarks(rawNodes:maxElements:) 以确保无头/无辅助功能授权下的 100% 确定性测试

import AppKit
import ApplicationServices
import Foundation

// MARK: - 原始无障碍节点与快照模型

/// 从系统 AXUIElement 树采集（或测试注入）的原始节点描述
public struct DiveRawAxNode: Codable, Sendable, Equatable, Hashable {
    public let role: String
    public let subrole: String?
    public let title: String
    public let valuePreview: String?
    public let frame: DiveRect
    public let enabled: Bool
    public let visible: Bool
    public let actions: [String]
    public let bundleId: String

    public init(
        role: String,
        subrole: String? = nil,
        title: String,
        valuePreview: String? = nil,
        frame: DiveRect,
        enabled: Bool = true,
        visible: Bool = true,
        actions: [String] = [],
        bundleId: String = ""
    ) {
        self.role = role
        self.subrole = subrole
        self.title = title
        self.valuePreview = valuePreview
        self.frame = frame
        self.enabled = enabled
        self.visible = visible
        self.actions = actions
        self.bundleId = bundleId
    }
}

/// 单次前台应用无障碍树探测结果
public struct AxTreeSnapshot: Sendable, Equatable {
    public let activeAppName: String
    public let activeBundleId: String
    public let windowTitle: String
    public let elements: [DiveUiElement]
    public let privacyRedacted: Bool

    public init(
        activeAppName: String,
        activeBundleId: String,
        windowTitle: String,
        elements: [DiveUiElement],
        privacyRedacted: Bool
    ) {
        self.activeAppName = activeAppName
        self.activeBundleId = activeBundleId
        self.windowTitle = windowTitle
        self.elements = elements
        self.privacyRedacted = privacyRedacted
    }
}

// MARK: - AXUIElement 遍历器

/// 基于 macOS Accessibility API 的有界 BFS 遍历与 Set-of-Mark 标注器
public struct AxTreeInspector: Sendable {
    /// 默认最大遍历深度
    public static let defaultMaxDepth = 8
    /// 默认最大可交互元素数量上限
    public static let defaultMaxElements = 120

    public let maxDepth: Int
    public let maxElements: Int

    public init(
        maxDepth: Int = AxTreeInspector.defaultMaxDepth,
        maxElements: Int = AxTreeInspector.defaultMaxElements
    ) {
        self.maxDepth = max(1, maxDepth)
        self.maxElements = max(0, maxElements)
    }

    // MARK: - 可交互控件角色表

    /// 视为可交互控件的规范化角色名（已剥离 AX 前缀并小写）
    private static let interactiveNormalizedRoles: Set<String> = [
        "button",
        "popupbutton",
        "menubutton",
        "toolbarbutton",
        "textfield",
        "textarea",
        "searchfield",
        "combobox",
        "securetextfield",
        "link",
        "menuitem",
        "menubaritem",
        "tab",
        "tabbutton",
        "checkbox",
        "radiobutton",
        "switch",
        "toggle",
        "row",
        "cell",
        "slider",
        "incrementor",
        "disclosuretriangle",
    ]

    /// 可交互子角色名（小写）
    private static let interactiveNormalizedSubroles: Set<String> = [
        "tabbutton",
        "closebutton",
        "minimizebutton",
        "zoombutton",
        "fullscreenbutton",
        "searchfield",
        "switch",
    ]

    /// 纯容器角色（除非显式声明可交互动作否则过滤）
    private static let pureContainerNormalizedRoles: Set<String> = [
        "window",
        "application",
        "scrollarea",
        "splitgroup",
        "splitter",
        "toolbar",
        "layoutarea",
        "webarea",
        "scrollbar",
    ]

    /// 表示支持交互的 AX Action 名称
    private static let interactiveAxActions: Set<String> = [
        "axpress",
        "axconfirm",
        "axshowmenu",
        "axincrement",
        "axdecrement",
        "axpick",
    ]

    // MARK: - 纯函数 Set-of-Mark 过滤与编号

    /// 对原始无障碍节点列表执行纯函数过滤并分配连续 Set-of-Mark 编号（`#1, #2, #3...`）
    /// - 过滤不可见（`visible == false`）、零尺寸或非法几何矩形节点
    /// - 过滤不可交互的静态文本/布局容器节点
    /// - 按 `maxElements` 上限截断
    public static func assignMarks(
        rawNodes: [DiveRawAxNode],
        maxElements: Int = AxTreeInspector.defaultMaxElements
    ) -> [DiveUiElement] {
        guard maxElements > 0 else { return [] }

        var marked: [DiveUiElement] = []
        marked.reserveCapacity(min(rawNodes.count, maxElements))

        for node in rawNodes {
            guard marked.count < maxElements else { break }
            guard node.visible else { continue }
            guard isValidNonZeroFrame(node.frame) else { continue }
            guard isActionableNode(node) else { continue }

            let displayRole = normalizeDisplayRole(node.role)
            let cleanTitle = node.title
                .replacingOccurrences(of: "\r\n", with: " ")
                .replacingOccurrences(of: "\n", with: " ")
                .trimmingCharacters(in: .whitespacesAndNewlines)
            let preview = sanitizeValuePreview(node.valuePreview, normalizedRole: displayRole.lowercased())

            let element = DiveUiElement(
                markId: marked.count + 1,
                role: displayRole,
                title: cleanTitle,
                valuePreview: preview,
                frame: node.frame,
                enabled: node.enabled,
                actionable: true,
                bundleId: node.bundleId
            )
            marked.append(element)
        }

        return marked
    }

    /// 探测当前前台应用的有界无障碍树（未授权辅助功能时安全返回空元素列表，绝不弹窗阻塞）
    public func inspectFrontmost(safetyPolicy: DiveSafetyPolicy) -> AxTreeSnapshot {
        let frontApp = NSWorkspace.shared.frontmostApplication
        let appName = frontApp?.localizedName ?? "Unknown"
        let bundleId = frontApp?.bundleIdentifier ?? ""

        // 若前台应用命中隐私黑名单，立即停止探测并脱敏返回
        if !bundleId.isEmpty && safetyPolicy.isPrivacyBlocked(bundleId: bundleId) {
            return AxTreeSnapshot(
                activeAppName: appName,
                activeBundleId: bundleId,
                windowTitle: "[隐私保护已脱敏]",
                elements: [],
                privacyRedacted: true
            )
        }

        // 未授予辅助功能权限时安全降级，绝不触发系统授权弹窗
        guard AXIsProcessTrusted(), let pid = frontApp?.processIdentifier else {
            return AxTreeSnapshot(
                activeAppName: appName,
                activeBundleId: bundleId,
                windowTitle: "",
                elements: [],
                privacyRedacted: false
            )
        }

        let appElement = AXUIElementCreateApplication(pid)
        let rootWindow = resolveFocusedWindow(for: appElement)
        let windowTitle = rootWindow.flatMap { copyStringAttribute($0, attribute: kAXTitleAttribute) } ?? ""
        let startNode = rootWindow ?? appElement

        let rawNodes = traverseBFS(
            root: startNode,
            bundleId: bundleId,
            maxDepth: maxDepth,
            candidateLimit: max(maxElements * 2, maxElements)
        )
        let marked = Self.assignMarks(rawNodes: rawNodes, maxElements: maxElements)

        return AxTreeSnapshot(
            activeAppName: appName,
            activeBundleId: bundleId,
            windowTitle: windowTitle,
            elements: marked,
            privacyRedacted: false
        )
    }

    // MARK: - 纯辅助判断

    private static func isValidNonZeroFrame(_ frame: DiveRect) -> Bool {
        frame.x.isFinite &&
        frame.y.isFinite &&
        frame.width.isFinite &&
        frame.height.isFinite &&
        frame.width > 0.5 &&
        frame.height > 0.5
    }

    private static func stripAxPrefix(_ role: String) -> String {
        let trimmed = role.trimmingCharacters(in: .whitespacesAndNewlines)
        if trimmed.hasPrefix("AX") && trimmed.count > 2 {
            return String(trimmed.dropFirst(2))
        }
        if trimmed.lowercased().hasPrefix("ax") && trimmed.count > 2 {
            return String(trimmed.dropFirst(2))
        }
        return trimmed
    }

    private static func normalizeDisplayRole(_ role: String) -> String {
        let stripped = stripAxPrefix(role)
        return stripped.isEmpty ? "Element" : stripped
    }

    private static func isActionableNode(_ node: DiveRawAxNode) -> Bool {
        let normRole = stripAxPrefix(node.role).lowercased()
        if Self.pureContainerNormalizedRoles.contains(normRole) {
            return false
        }
        if Self.interactiveNormalizedRoles.contains(normRole) {
            return true
        }
        if let subrole = node.subrole {
            let normSub = stripAxPrefix(subrole).lowercased()
            if Self.interactiveNormalizedSubroles.contains(normSub) {
                return true
            }
        }
        // 对于带有明确交互 Action 的非静态容器节点（如 ARIA 按钮），也予以保留
        let hasAction = node.actions.contains { Self.interactiveAxActions.contains($0.lowercased()) }
        if hasAction && (!node.title.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || node.valuePreview != nil) {
            return true
        }
        return false
    }

    private static func sanitizeValuePreview(_ raw: String?, normalizedRole: String) -> String? {
        guard let raw else { return nil }
        let cleaned = raw
            .replacingOccurrences(of: "\r\n", with: " ")
            .replacingOccurrences(of: "\n", with: " ")
            .trimmingCharacters(in: .whitespacesAndNewlines)
        guard !cleaned.isEmpty else { return nil }
        // 密码框输入值强制掩码，防止凭据泄露给模型
        if normalizedRole == "securetextfield" {
            return "***"
        }
        if cleaned.count <= 80 {
            return cleaned
        }
        return String(cleaned.prefix(80)) + "..."
    }

    // MARK: - 实时 AXUIElement BFS 遍历实现

    private final class AxElementBox: Hashable {
        let element: AXUIElement

        init(_ element: AXUIElement) {
            self.element = element
        }

        static func == (lhs: AxElementBox, rhs: AxElementBox) -> Bool {
            CFEqual(lhs.element, rhs.element)
        }

        func hash(into hasher: inout Hasher) {
            hasher.combine(CFHash(element))
        }
    }

    private func resolveFocusedWindow(for appElement: AXUIElement) -> AXUIElement? {
        if let focused: AXUIElement = copyAttributeValue(appElement, attribute: kAXFocusedWindowAttribute) {
            return focused
        }
        if let windows: [AXUIElement] = copyAttributeValue(appElement, attribute: kAXWindowsAttribute) {
            return windows.first
        }
        return nil
    }

    private func traverseBFS(
        root: AXUIElement,
        bundleId: String,
        maxDepth: Int,
        candidateLimit: Int
    ) -> [DiveRawAxNode] {
        var collected: [DiveRawAxNode] = []
        var visited: Set<AxElementBox> = []
        var queue: [(element: AXUIElement, depth: Int)] = [(root, 0)]
        var head = 0

        while head < queue.count && collected.count < candidateLimit {
            let current = queue[head]
            head += 1

            let box = AxElementBox(current.element)
            if visited.contains(box) {
                continue
            }
            visited.insert(box)

            if current.depth > 0, let rawNode = extractRawNode(from: current.element, bundleId: bundleId) {
                collected.append(rawNode)
            }

            guard current.depth < maxDepth else { continue }

            let children = copyChildren(of: current.element)
            for child in children {
                queue.append((child, current.depth + 1))
            }
        }

        return collected
    }

    private func extractRawNode(from element: AXUIElement, bundleId: String) -> DiveRawAxNode? {
        guard let role = copyStringAttribute(element, attribute: kAXRoleAttribute) else {
            return nil
        }

        let subrole = copyStringAttribute(element, attribute: kAXSubroleAttribute)
        let title = copyStringAttribute(element, attribute: kAXTitleAttribute)
            ?? copyStringAttribute(element, attribute: kAXDescriptionAttribute)
            ?? copyStringAttribute(element, attribute: "AXPlaceholderValue")
            ?? ""
        let valuePreview = copyValuePreview(element)
        let frame = copyFrame(element) ?? DiveRect(x: 0, y: 0, width: 0, height: 0)
        let enabled = copyBoolAttribute(element, attribute: kAXEnabledAttribute) ?? true
        let hidden = copyBoolAttribute(element, attribute: "AXHidden") ?? false
        let actions = copyActionNames(element)

        return DiveRawAxNode(
            role: role,
            subrole: subrole,
            title: title,
            valuePreview: valuePreview,
            frame: frame,
            enabled: enabled,
            visible: !hidden,
            actions: actions,
            bundleId: bundleId
        )
    }

    private func copyChildren(of element: AXUIElement) -> [AXUIElement] {
        if let visibleChildren: [AXUIElement] = copyAttributeValue(element, attribute: kAXVisibleChildrenAttribute),
           !visibleChildren.isEmpty
        {
            return visibleChildren
        }
        return copyAttributeValue(element, attribute: kAXChildrenAttribute) ?? []
    }

    private func copyAttributeValue<T>(_ element: AXUIElement, attribute: String) -> T? {
        var value: CFTypeRef?
        let err = AXUIElementCopyAttributeValue(element, attribute as CFString, &value)
        guard err == .success, let value else { return nil }
        return value as? T
    }

    private func copyStringAttribute(_ element: AXUIElement, attribute: String) -> String? {
        var value: CFTypeRef?
        let err = AXUIElementCopyAttributeValue(element, attribute as CFString, &value)
        guard err == .success, let str = value as? String else { return nil }
        return str
    }

    private func copyBoolAttribute(_ element: AXUIElement, attribute: String) -> Bool? {
        var value: CFTypeRef?
        let err = AXUIElementCopyAttributeValue(element, attribute as CFString, &value)
        guard err == .success, let num = value as? NSNumber else { return nil }
        return num.boolValue
    }

    private func copyValuePreview(_ element: AXUIElement) -> String? {
        var value: CFTypeRef?
        let err = AXUIElementCopyAttributeValue(element, kAXValueAttribute as CFString, &value)
        guard err == .success, let value else { return nil }
        if let str = value as? String {
            return str
        }
        if let num = value as? NSNumber {
            return num.stringValue
        }
        return nil
    }

    private func copyFrame(_ element: AXUIElement) -> DiveRect? {
        var posRef: CFTypeRef?
        var sizeRef: CFTypeRef?
        guard AXUIElementCopyAttributeValue(element, kAXPositionAttribute as CFString, &posRef) == .success,
              AXUIElementCopyAttributeValue(element, kAXSizeAttribute as CFString, &sizeRef) == .success,
              let posRef,
              let sizeRef,
              CFGetTypeID(posRef) == AXValueGetTypeID(),
              CFGetTypeID(sizeRef) == AXValueGetTypeID()
        else {
            return nil
        }

        let posVal = unsafeDowncast(posRef, to: AXValue.self)
        let sizeVal = unsafeDowncast(sizeRef, to: AXValue.self)
        var point = CGPoint.zero
        var size = CGSize.zero
        guard AXValueGetValue(posVal, .cgPoint, &point),
              AXValueGetValue(sizeVal, .cgSize, &size)
        else {
            return nil
        }
        return DiveRect(x: point.x, y: point.y, width: size.width, height: size.height)
    }

    private func copyActionNames(_ element: AXUIElement) -> [String] {
        var namesRef: CFArray?
        let err = AXUIElementCopyActionNames(element, &namesRef)
        guard err == .success, let names = namesRef as? [String] else {
            return []
        }
        return names
    }
}
