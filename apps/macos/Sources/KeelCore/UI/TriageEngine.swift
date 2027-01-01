// Keel 待处理收件箱分诊引擎（Needs You）与命令面板模糊匹配引擎
// 纯 Foundation 实现，供 KeelApp 与 KeelAppTests 共享复用

import Foundation

// MARK: - 待处理工作区（Needs You）优先级模型

/// 需要用户介入关注的原因分类
public enum AttentionReason: String, Codable, Hashable, Sendable, CaseIterable {
    /// Agent 正在等待工具调用权限审批
    case waitingPermission
    /// Agent 运行异常出错
    case error
    /// Agent 已完成任务且工作区存在未提交变更，等待 Diff 审阅
    case doneWithChanges
    /// Agent 已完成任务（无未提交变更）
    case done
    /// 工作区存在尚未解决的代码红笔批注
    case openAnnotations

    /// 固定分诊优先级分数（数值越高越紧急）
    public var priority: Int {
        switch self {
        case .waitingPermission: return 100
        case .error: return 80
        case .doneWithChanges: return 60
        case .done: return 50
        case .openAnnotations: return 40
        }
    }

    /// 中文展示标签
    public var displayLabel: String {
        switch self {
        case .waitingPermission: return "待审批"
        case .error: return "运行异常"
        case .doneWithChanges: return "待审变更"
        case .done: return "已完成"
        case .openAnnotations: return "红笔批注"
        }
    }
}

/// 单条待处理工作区条目
public struct AttentionItem: Hashable, Sendable, Identifiable {
    public let bundle: WorktreeBundle
    public let reason: AttentionReason
    public let priority: Int
    public let summary: String

    public var id: String { bundle.worktree.id }

    public init(bundle: WorktreeBundle, reason: AttentionReason, priority: Int, summary: String) {
        self.bundle = bundle
        self.reason = reason
        self.priority = priority
        self.summary = summary
    }
}

/// 工作区待处理分诊与安全休眠筛选引擎
public enum TriageEngine {
    /// 计算并排序所有需要用户关注的活跃工作区
    /// - 仅包含 `status == .active` 的工作区
    /// - 优先级：`waitingPermission (100) > error (80) > doneWithChanges (60) > done (50) > openAnnotations (40)`
    /// - 同优先级按 `updatedAt` 降序，再按 `worktree.id` 升序稳定排序
    public static func rankedNeedsAttention(bundles: [WorktreeBundle]) -> [AttentionItem] {
        var items: [AttentionItem] = []
        items.reserveCapacity(bundles.count)

        for bundle in bundles {
            guard bundle.worktree.status == .active else { continue }
            guard let item = evaluateAttention(for: bundle) else { continue }
            items.append(item)
        }

        return items.sorted { lhs, rhs in
            if lhs.priority != rhs.priority {
                return lhs.priority > rhs.priority
            }
            let lhsUpdated = lhs.bundle.primarySession?.updatedAt ?? lhs.bundle.worktree.createdAt
            let rhsUpdated = rhs.bundle.primarySession?.updatedAt ?? rhs.bundle.worktree.createdAt
            if lhsUpdated != rhsUpdated {
                return lhsUpdated > rhsUpdated
            }
            return lhs.bundle.worktree.id < rhs.bundle.worktree.id
        }
    }

    /// 极速跳转到下一个待处理工作区
    /// - 若当前选中工作区就在待处理列表中，则循环返回下一条；否则返回最高优先级的第一条
    public static func nextAttentionTarget(
        bundles: [WorktreeBundle],
        currentWorktreeId: String?
    ) -> AttentionItem? {
        let ranked = rankedNeedsAttention(bundles: bundles)
        guard !ranked.isEmpty else { return nil }

        if let currentWorktreeId,
           let currentIndex = ranked.firstIndex(where: { $0.bundle.worktree.id == currentWorktreeId })
        {
            let nextIndex = (currentIndex + 1) % ranked.count
            return ranked[nextIndex]
        }
        return ranked.first
    }

    /// 筛选可安全软休眠的空闲工作区
    /// - 仅包含 `status == .active`、会话状态为 `.idle` 或 `.done`、且无监听端口的 Dev Server 的工作区
    public static func idleSuspendableBundles(bundles: [WorktreeBundle]) -> [WorktreeBundle] {
        bundles.filter { bundle in
            guard bundle.worktree.status == .active else { return false }
            guard let state = bundle.primarySession?.state else { return false }
            guard state == .idle || state == .done else { return false }
            return bundle.metrics?.listeningPorts.isEmpty ?? true
        }
    }

    /// 评估单个活跃工作区的最高优先级待处理原因
    private static func evaluateAttention(for bundle: WorktreeBundle) -> AttentionItem? {
        let state = bundle.primarySession?.state
        let dirtyCount = bundle.dirtyFilesCount ?? 0
        let openAnnotations = bundle.openAnnotationsCount ?? 0

        if state == .waitingPermission {
            return AttentionItem(
                bundle: bundle,
                reason: .waitingPermission,
                priority: AttentionReason.waitingPermission.priority,
                summary: "等待工具调用权限审批"
            )
        }
        if state == .error {
            return AttentionItem(
                bundle: bundle,
                reason: .error,
                priority: AttentionReason.error.priority,
                summary: "Agent 会话异常中断，需要排查"
            )
        }
        if state == .done {
            if dirtyCount > 0 {
                return AttentionItem(
                    bundle: bundle,
                    reason: .doneWithChanges,
                    priority: AttentionReason.doneWithChanges.priority,
                    summary: "任务已完成 · \(dirtyCount) 个未提交变更待审"
                )
            }
            return AttentionItem(
                bundle: bundle,
                reason: .done,
                priority: AttentionReason.done.priority,
                summary: "任务已完成"
            )
        }
        if openAnnotations > 0 {
            return AttentionItem(
                bundle: bundle,
                reason: .openAnnotations,
                priority: AttentionReason.openAnnotations.priority,
                summary: "\(openAnnotations) 条待处理红笔批注"
            )
        }
        return nil
    }
}

// MARK: - 命令面板条目与模糊匹配器

/// `Cmd+K` 命令面板单条命令描述
public struct CommandPaletteEntry: Hashable, Sendable, Identifiable {
    public let id: String
    public let title: String
    public let subtitle: String
    public let category: String
    public let shortcutHint: String?
    public let keywords: [String]

    public init(
        id: String,
        title: String,
        subtitle: String,
        category: String,
        shortcutHint: String? = nil,
        keywords: [String] = []
    ) {
        self.id = id
        self.title = title
        self.subtitle = subtitle
        self.category = category
        self.shortcutHint = shortcutHint
        self.keywords = keywords
    }
}

/// 命令面板大小写不敏感模糊匹配器（支持前缀、子串与子序列匹配及相关性打分）
public enum CommandPaletteMatcher {
    /// 根据查询词过滤并按相关性降序排序命令条目；空查询保留原始顺序
    public static func filter(_ entries: [CommandPaletteEntry], query: String) -> [CommandPaletteEntry] {
        let trimmed = query.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else {
            return entries
        }

        let tokens = trimmed
            .lowercased()
            .split(whereSeparator: { $0.isWhitespace })
            .map(String.init)
        guard !tokens.isEmpty else {
            return entries
        }

        var scored: [(entry: CommandPaletteEntry, score: Int, originalIndex: Int)] = []
        scored.reserveCapacity(entries.count)

        for (index, entry) in entries.enumerated() {
            if let totalScore = scoreEntry(entry, tokens: tokens, fullQuery: trimmed.lowercased()) {
                scored.append((entry, totalScore, index))
            }
        }

        return scored
            .sorted { lhs, rhs in
                if lhs.score != rhs.score {
                    return lhs.score > rhs.score
                }
                return lhs.originalIndex < rhs.originalIndex
            }
            .map(\.entry)
    }

    private static func scoreEntry(
        _ entry: CommandPaletteEntry,
        tokens: [String],
        fullQuery: String
    ) -> Int? {
        // 先尝试整串匹配得分作为额外加分，同时要求所有分词均能命中任意字段
        var totalScore = 0

        for token in tokens {
            guard let tokenBest = bestFieldScore(for: entry, query: token) else {
                return nil
            }
            totalScore += tokenBest
        }

        if tokens.count > 1, let fullBonus = bestFieldScore(for: entry, query: fullQuery) {
            totalScore += fullBonus / 2
        }

        return totalScore
    }

    private static func bestFieldScore(for entry: CommandPaletteEntry, query: String) -> Int? {
        var best: Int?

        func consider(_ candidateScore: Int?) {
            guard let candidateScore else { return }
            if let current = best {
                best = max(current, candidateScore)
            } else {
                best = candidateScore
            }
        }

        // 标题权重最高，其次关键词、副标题、分类
        consider(matchScore(text: entry.title, query: query, weightBonus: 300))
        for keyword in entry.keywords {
            consider(matchScore(text: keyword, query: query, weightBonus: 180))
        }
        consider(matchScore(text: entry.subtitle, query: query, weightBonus: 100))
        consider(matchScore(text: entry.category, query: query, weightBonus: 40))

        return best
    }

    /// 计算单个文本字段与查询词的匹配得分（不匹配返回 nil）
    private static func matchScore(text: String, query: String, weightBonus: Int) -> Int? {
        let source = text.lowercased()
        guard !source.isEmpty, !query.isEmpty else { return nil }

        // 1. 完全相等
        if source == query {
            return 1000 + weightBonus
        }

        // 2. 前缀匹配
        if source.hasPrefix(query) {
            let lengthPenalty = min(60, max(0, source.count - query.count))
            return 800 + weightBonus - lengthPenalty
        }

        // 3. 子串匹配（词边界命中有额外加分）
        if let range = source.range(of: query) {
            let offset = source.distance(from: source.startIndex, to: range.lowerBound)
            let isWordBoundary: Bool
            if range.lowerBound == source.startIndex {
                isWordBoundary = true
            } else {
                let prevIndex = source.index(before: range.lowerBound)
                let prevChar = source[prevIndex]
                isWordBoundary = prevChar.isWhitespace || "-_/:.()[]".contains(prevChar)
            }
            let boundaryBonus = isWordBoundary ? 90 : 0
            let positionPenalty = min(80, offset * 2)
            return 500 + weightBonus + boundaryBonus - positionPenalty
        }

        // 4. 子序列模糊匹配（查询字符按序出现在源文本中）
        if let subseqScore = subsequenceScore(source: source, query: query) {
            return 200 + weightBonus + subseqScore
        }

        return nil
    }

    private static func subsequenceScore(source: String, query: String) -> Int? {
        let sourceChars = Array(source)
        let queryChars = Array(query)
        guard queryChars.count <= sourceChars.count else { return nil }

        var qIdx = 0
        var lastMatchIdx = -1
        var consecutiveCount = 0
        var firstMatchIdx = -1

        for (sIdx, ch) in sourceChars.enumerated() {
            if ch == queryChars[qIdx] {
                if firstMatchIdx == -1 {
                    firstMatchIdx = sIdx
                }
                if lastMatchIdx >= 0 && sIdx == lastMatchIdx + 1 {
                    consecutiveCount += 1
                }
                lastMatchIdx = sIdx
                qIdx += 1
                if qIdx == queryChars.count {
                    break
                }
            }
        }

        guard qIdx == queryChars.count else { return nil }

        let span = lastMatchIdx - firstMatchIdx + 1
        let compactness = max(0, 60 - max(0, span - queryChars.count) * 3)
        let consecutiveBonus = consecutiveCount * 15
        let startPenalty = min(40, firstMatchIdx)
        return compactness + consecutiveBonus - startPenalty
    }
}
