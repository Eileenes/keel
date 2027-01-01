// TriageEngine（Needs You 待处理分诊 / 安全休眠筛选）与 CommandPaletteMatcher 单元测试

import Foundation
import Testing
@testable import KeelCore

@Suite("TriageEngine 与 CommandPaletteMatcher 测试")
struct TriageAndPaletteTests {
    // MARK: - 测试数据构造辅助

    private func makeBundle(
        id: String,
        branch: String? = nil,
        status: WorktreeStatus = .active,
        state: AgentState? = nil,
        updatedAt: Int64 = 1_000,
        createdAt: Int64 = 500,
        dirtyFilesCount: Int? = nil,
        openAnnotationsCount: Int? = nil,
        listeningPorts: [UInt16] = []
    ) -> WorktreeBundle {
        let wt = Worktree(
            id: id,
            repoId: "repo-1",
            name: id,
            branch: branch ?? "keel/\(id)",
            baseRef: "main",
            worktreePath: "/tmp/keel/\(id)",
            allocatedPort: 14000,
            status: status,
            createdAt: createdAt
        )
        let session: Session? = state.map {
            Session(
                id: "sess-\(id)",
                streamId: 1,
                worktreeId: id,
                agentKind: .claude,
                transportMode: .pty,
                state: $0,
                updatedAt: updatedAt
            )
        }
        let metrics: ProcessMetrics? = listeningPorts.isEmpty ? nil : ProcessMetrics(
            sessionId: "sess-\(id)",
            worktreeId: id,
            totalRssBytes: 128 * 1024 * 1024,
            agentRssBytes: 64 * 1024 * 1024,
            mcpRssBytes: 0,
            devServerRssBytes: 64 * 1024 * 1024,
            listeningPorts: listeningPorts,
            processes: [],
            sampledAt: updatedAt
        )
        return WorktreeBundle(
            worktree: wt,
            session: session,
            metrics: metrics,
            dirtyFilesCount: dirtyFilesCount,
            openAnnotationsCount: openAnnotationsCount
        )
    }

    // MARK: - TriageEngine.rankedNeedsAttention 测试

    @Test("按优先级降序、同优先级按 updatedAt 降序再按 id 升序排列，并过滤归档工作区")
    func rankedNeedsAttentionPriorityAndFiltering() {
        let bundles: [WorktreeBundle] = [
            // 已归档工作区即使等待审批也不应出现
            makeBundle(id: "wt-archived", status: .archived, state: .waitingPermission, updatedAt: 9_999),
            // 正常工作中且无批注不应出现
            makeBundle(id: "wt-working", state: .working, updatedAt: 9_000),
            // 空闲无批注不应出现
            makeBundle(id: "wt-idle", state: .idle, dirtyFilesCount: 3, openAnnotationsCount: 0),
            // 优先级 40: 未解红笔批注
            makeBundle(id: "wt-annot", state: .idle, updatedAt: 8_000, openAnnotationsCount: 2),
            // 优先级 50: 已完成（无变更）
            makeBundle(id: "wt-done-clean", state: .done, updatedAt: 7_000, dirtyFilesCount: 0),
            // 优先级 60: 已完成且有变更
            makeBundle(id: "wt-done-dirty", state: .done, updatedAt: 6_000, dirtyFilesCount: 4),
            // 优先级 80: 错误（两个同 updatedAt，验证 id 升序稳定排序）
            makeBundle(id: "wt-err-b", state: .error, updatedAt: 5_000),
            makeBundle(id: "wt-err-a", state: .error, updatedAt: 5_000),
            // 优先级 80: 更新时间更晚的错误应排在更早之前
            makeBundle(id: "wt-err-newer", state: .error, updatedAt: 5_500),
            // 优先级 100: 等待权限审批
            makeBundle(id: "wt-perm", state: .waitingPermission, updatedAt: 1_000, openAnnotationsCount: 3),
        ]

        let ranked = TriageEngine.rankedNeedsAttention(bundles: bundles)
        #expect(ranked.map(\.bundle.worktree.id) == [
            "wt-perm",
            "wt-err-newer",
            "wt-err-a",
            "wt-err-b",
            "wt-done-dirty",
            "wt-done-clean",
            "wt-annot",
        ])
        #expect(ranked.map(\.reason) == [
            .waitingPermission,
            .error,
            .error,
            .error,
            .doneWithChanges,
            .done,
            .openAnnotations,
        ])
        #expect(ranked.map(\.priority) == [100, 80, 80, 80, 60, 50, 40])
    }

    // MARK: - TriageEngine.nextAttentionTarget 测试

    @Test("Cmd+J 循环跳转：A -> B -> C -> A，未选中时取第一条，空列表返回 nil")
    func nextAttentionTargetCycling() {
        let bundles = [
            makeBundle(id: "wt-c", state: .done, updatedAt: 3_000),
            makeBundle(id: "wt-a", state: .waitingPermission, updatedAt: 1_000),
            makeBundle(id: "wt-b", state: .error, updatedAt: 2_000),
        ]
        // 排序后顺序应为：wt-a (100) -> wt-b (80) -> wt-c (50)

        let first = TriageEngine.nextAttentionTarget(bundles: bundles, currentWorktreeId: nil)
        #expect(first?.bundle.worktree.id == "wt-a")

        let fromUnlisted = TriageEngine.nextAttentionTarget(bundles: bundles, currentWorktreeId: "wt-other")
        #expect(fromUnlisted?.bundle.worktree.id == "wt-a")

        let afterA = TriageEngine.nextAttentionTarget(bundles: bundles, currentWorktreeId: "wt-a")
        #expect(afterA?.bundle.worktree.id == "wt-b")

        let afterB = TriageEngine.nextAttentionTarget(bundles: bundles, currentWorktreeId: "wt-b")
        #expect(afterB?.bundle.worktree.id == "wt-c")

        let afterC = TriageEngine.nextAttentionTarget(bundles: bundles, currentWorktreeId: "wt-c")
        #expect(afterC?.bundle.worktree.id == "wt-a")

        // 空待处理列表返回 nil
        let noAttentionBundles = [
            makeBundle(id: "wt-w", state: .working),
            makeBundle(id: "wt-s", state: .suspended),
        ]
        #expect(TriageEngine.nextAttentionTarget(bundles: noAttentionBundles, currentWorktreeId: nil) == nil)
        #expect(TriageEngine.nextAttentionTarget(bundles: [], currentWorktreeId: "wt-a") == nil)
    }

    // MARK: - TriageEngine.idleSuspendableBundles 测试

    @Test("安全休眠筛选：保留无端口 idle/done 会话，跳过监听端口的 Dev Server 及 working/suspended/archived")
    func idleSuspendableFiltering() {
        let bundles = [
            makeBundle(id: "wt-idle-safe", state: .idle),
            makeBundle(id: "wt-done-safe", state: .done),
            makeBundle(id: "wt-idle-port", state: .idle, listeningPorts: [14001]),
            makeBundle(id: "wt-done-port", state: .done, listeningPorts: [3000, 3001]),
            makeBundle(id: "wt-working", state: .working),
            makeBundle(id: "wt-starting", state: .starting),
            makeBundle(id: "wt-perm", state: .waitingPermission),
            makeBundle(id: "wt-error", state: .error),
            makeBundle(id: "wt-suspended", state: .suspended),
            makeBundle(id: "wt-no-session", state: nil),
            makeBundle(id: "wt-archived", status: .archived, state: .idle),
        ]

        let suspendable = TriageEngine.idleSuspendableBundles(bundles: bundles)
        #expect(suspendable.map(\.worktree.id) == ["wt-idle-safe", "wt-done-safe"])
    }

    // MARK: - CommandPaletteMatcher.filter 测试

    @Test("命令面板模糊匹配：前缀、子串、子序列相关性排序，空查询保留原顺序，无匹配返回空")
    func commandPaletteFuzzyMatching() {
        let entries = [
            CommandPaletteEntry(
                id: "1",
                title: "打开工作区看板",
                subtitle: "查看全局 Agent 状态与 MCP 账单",
                category: "导航",
                keywords: ["kanban"]
            ),
            CommandPaletteEntry(
                id: "2",
                title: "Deploy Preview",
                subtitle: "部署预览环境",
                category: "系统",
                keywords: ["dp"]
            ),
            CommandPaletteEntry(
                id: "3",
                title: "Diff Review",
                subtitle: "红笔代码审阅",
                category: "导航",
                keywords: ["git"]
            ),
            CommandPaletteEntry(
                id: "4",
                title: "Show Git Diff Panel",
                subtitle: "双屏展示 Diff",
                category: "视图"
            ),
            CommandPaletteEntry(
                id: "5",
                title: "Distant File Finder",
                subtitle: "快速查找文件",
                category: "工具"
            ),
        ]

        // 1. 空查询与纯空白查询保留原顺序
        #expect(CommandPaletteMatcher.filter(entries, query: "") == entries)
        #expect(CommandPaletteMatcher.filter(entries, query: "   \t ") == entries)

        // 2. 大小写不敏感前缀匹配优先于子串匹配，子串匹配优先于子序列匹配
        // "diff": "Diff Review" (前缀) > "Show Git Diff Panel" (词边界子串) > "Distant File Finder" (子序列 D-i-f-f)
        let diffMatches = CommandPaletteMatcher.filter(entries, query: "DiFf")
        #expect(diffMatches.map(\.id) == ["3", "4", "5"])

        // 3. 子序列模糊匹配（"dprv" -> "Deploy Preview"）
        let subseqMatches = CommandPaletteMatcher.filter(entries, query: "dprv")
        #expect(subseqMatches.map(\.id) == ["2"])

        // 4. 关键词与中文子串匹配
        let zhMatches = CommandPaletteMatcher.filter(entries, query: "看板")
        #expect(zhMatches.map(\.id) == ["1"])

        // 5. 无匹配返回空数组
        let noMatches = CommandPaletteMatcher.filter(entries, query: "zzzz_not_found")
        #expect(noMatches.isEmpty)
    }
}
