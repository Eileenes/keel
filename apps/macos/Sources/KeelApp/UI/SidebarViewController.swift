// Keel 原生 NSOutlineView 侧边栏控制器
// 展示：Daemon RSS、0 端口绿盾徽章、重复 MCP 警告胶囊、按仓库分组的 Worktree 列表、
// 分支/WORKTREE_PORT/Agent 状态呼吸灯/真实进程树 RSS 进度条，以及悬停/点击进程树 Popover 与右键菜单。

import AppKit
import Foundation
import KeelCore

// MARK: - 侧边栏稳定引用节点模型

/// 侧边栏仓库分组节点（引用类型以维持 NSOutlineView 展开与选中状态稳定性）
@MainActor
private final class SidebarRepoNode: NSObject {
    var repo: Repo
    var worktrees: [SidebarWorktreeNode]

    init(repo: Repo, worktrees: [SidebarWorktreeNode]) {
        self.repo = repo
        self.worktrees = worktrees
    }
}

/// 侧边栏 Worktree 叶子节点
@MainActor
private final class SidebarWorktreeNode: NSObject {
    var bundle: WorktreeBundle

    init(bundle: WorktreeBundle) {
        self.bundle = bundle
    }
}

// MARK: - 进程树 RSS 拆解 Popover

@MainActor
private final class ProcessTreePopoverViewController: NSViewController {
    private let bundle: WorktreeBundle

    init(bundle: WorktreeBundle) {
        self.bundle = bundle
        super.init(nibName: nil, bundle: nil)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    override func loadView() {
        let root = NSView(frame: NSRect(x: 0, y: 0, width: 420, height: 270))

        let title = NSTextField(labelWithString: "进程树内存拆解 · \(bundle.worktree.branch)")
        title.translatesAutoresizingMaskIntoConstraints = false
        title.font = NSFont.systemFont(ofSize: 13, weight: .semibold)

        let metrics = bundle.metrics
        let totalBytes = metrics?.totalRssBytes ?? bundle.primarySession?.lastRssBytes ?? 0
        let agentBytes = metrics?.agentRssBytes ?? 0
        let mcpBytes = metrics?.mcpRssBytes ?? 0
        let devBytes = metrics?.devServerRssBytes ?? 0
        let ports = metrics?.listeningPorts ?? []
        let portsText = ports.isEmpty
            ? "分配端口 :\(bundle.worktree.allocatedPort)（未监听）"
            : "监听端口: " + ports.map { ":\($0)" }.joined(separator: ", ")

        let costSuffix: String
        if let cost = bundle.cost, cost.estimatedCostUsd > 0 || cost.inputTokens > 0 || cost.outputTokens > 0 {
            costSuffix = "\n费用: \(formatCostUsd(cost.estimatedCostUsd))（In \(formatTokensCompact(cost.inputTokens)) · Out \(formatTokensCompact(cost.outputTokens)) · Cache \(formatTokensCompact(cost.cacheReadTokens))）"
        } else {
            costSuffix = ""
        }

        let summaryText = """
        总常驻内存: \(formatBytesMB(totalBytes))   |   \(portsText)
        Agent: \(formatBytesMB(agentBytes))   ·   MCP: \(formatBytesMB(mcpBytes))   ·   Dev Server: \(formatBytesMB(devBytes))\(costSuffix)
        """
        let summaryLabel = NSTextField(wrappingLabelWithString: summaryText)
        summaryLabel.translatesAutoresizingMaskIntoConstraints = false
        summaryLabel.font = NSFont.monospacedDigitSystemFont(ofSize: 11.5, weight: .regular)
        summaryLabel.textColor = .secondaryLabelColor

        let scrollView = NSScrollView()
        scrollView.translatesAutoresizingMaskIntoConstraints = false
        scrollView.hasVerticalScroller = true
        scrollView.borderType = .bezelBorder

        let stack = NSStackView()
        stack.translatesAutoresizingMaskIntoConstraints = false
        stack.orientation = .vertical
        stack.alignment = .leading
        stack.spacing = 6
        stack.edgeInsets = NSEdgeInsets(top: 8, left: 8, bottom: 8, right: 8)

        let processes = metrics?.processes ?? []
        if processes.isEmpty {
            let emptyLabel = NSTextField(labelWithString: "暂无进程树采样明细（会话未运行或尚未采样）。")
            emptyLabel.font = NSFont.systemFont(ofSize: 11.5)
            emptyLabel.textColor = .tertiaryLabelColor
            stack.addArrangedSubview(emptyLabel)
        } else {
            for proc in processes {
                let row = makeProcessRow(proc)
                stack.addArrangedSubview(row)
                row.widthAnchor.constraint(equalTo: stack.widthAnchor, constant: -16).isActive = true
            }
        }

        let clipWrapper = NSView(frame: NSRect(x: 0, y: 0, width: 380, height: 180))
        clipWrapper.translatesAutoresizingMaskIntoConstraints = false
        clipWrapper.addSubview(stack)
        NSLayoutConstraint.activate([
            stack.leadingAnchor.constraint(equalTo: clipWrapper.leadingAnchor),
            stack.trailingAnchor.constraint(equalTo: clipWrapper.trailingAnchor),
            stack.topAnchor.constraint(equalTo: clipWrapper.topAnchor),
            stack.bottomAnchor.constraint(lessThanOrEqualTo: clipWrapper.bottomAnchor),
            clipWrapper.widthAnchor.constraint(equalToConstant: 380),
        ])
        scrollView.documentView = clipWrapper

        root.addSubview(title)
        root.addSubview(summaryLabel)
        root.addSubview(scrollView)

        NSLayoutConstraint.activate([
            title.leadingAnchor.constraint(equalTo: root.leadingAnchor, constant: 14),
            title.trailingAnchor.constraint(equalTo: root.trailingAnchor, constant: -14),
            title.topAnchor.constraint(equalTo: root.topAnchor, constant: 12),

            summaryLabel.leadingAnchor.constraint(equalTo: title.leadingAnchor),
            summaryLabel.trailingAnchor.constraint(equalTo: title.trailingAnchor),
            summaryLabel.topAnchor.constraint(equalTo: title.bottomAnchor, constant: 6),

            scrollView.leadingAnchor.constraint(equalTo: title.leadingAnchor),
            scrollView.trailingAnchor.constraint(equalTo: title.trailingAnchor),
            scrollView.topAnchor.constraint(equalTo: summaryLabel.bottomAnchor, constant: 10),
            scrollView.bottomAnchor.constraint(equalTo: root.bottomAnchor, constant: -12),
        ])

        self.view = root
    }

    private func makeProcessRow(_ node: ProcessTreeNode) -> NSView {
        let container = NSView()
        container.translatesAutoresizingMaskIntoConstraints = false

        let catLabel = NSTextField(labelWithString: categoryTitle(node.category))
        catLabel.translatesAutoresizingMaskIntoConstraints = false
        catLabel.font = NSFont.systemFont(ofSize: 10.5, weight: .semibold)
        catLabel.textColor = categoryColor(node.category)

        let nameLabel = NSTextField(labelWithString: "\(node.name) (PID \(node.pid))")
        nameLabel.translatesAutoresizingMaskIntoConstraints = false
        nameLabel.font = NSFont.systemFont(ofSize: 11.5, weight: .medium)
        nameLabel.lineBreakMode = .byTruncatingMiddle

        let rssLabel = NSTextField(labelWithString: formatBytesMB(node.rssBytes))
        rssLabel.translatesAutoresizingMaskIntoConstraints = false
        rssLabel.font = NSFont.monospacedDigitSystemFont(ofSize: 11, weight: .medium)
        rssLabel.alignment = .right

        let cmdLabel = NSTextField(labelWithString: node.command)
        cmdLabel.translatesAutoresizingMaskIntoConstraints = false
        cmdLabel.font = NSFont.monospacedSystemFont(ofSize: 10.5, weight: .regular)
        cmdLabel.textColor = .tertiaryLabelColor
        cmdLabel.lineBreakMode = .byTruncatingMiddle

        container.addSubview(catLabel)
        container.addSubview(nameLabel)
        container.addSubview(rssLabel)
        container.addSubview(cmdLabel)

        NSLayoutConstraint.activate([
            catLabel.leadingAnchor.constraint(equalTo: container.leadingAnchor),
            catLabel.topAnchor.constraint(equalTo: container.topAnchor),
            catLabel.widthAnchor.constraint(equalToConstant: 64),

            nameLabel.leadingAnchor.constraint(equalTo: catLabel.trailingAnchor, constant: 6),
            nameLabel.centerYAnchor.constraint(equalTo: catLabel.centerYAnchor),
            nameLabel.trailingAnchor.constraint(lessThanOrEqualTo: rssLabel.leadingAnchor, constant: -6),

            rssLabel.trailingAnchor.constraint(equalTo: container.trailingAnchor),
            rssLabel.centerYAnchor.constraint(equalTo: catLabel.centerYAnchor),
            rssLabel.widthAnchor.constraint(greaterThanOrEqualToConstant: 60),

            cmdLabel.leadingAnchor.constraint(equalTo: nameLabel.leadingAnchor),
            cmdLabel.trailingAnchor.constraint(equalTo: container.trailingAnchor),
            cmdLabel.topAnchor.constraint(equalTo: catLabel.bottomAnchor, constant: 2),
            cmdLabel.bottomAnchor.constraint(equalTo: container.bottomAnchor),
        ])

        return container
    }

    private func categoryTitle(_ cat: ProcessCategory) -> String {
        switch cat {
        case .agent: return "[Agent]"
        case .mcp: return "[MCP]"
        case .devServer: return "[Server]"
        case .other: return "[Other]"
        }
    }

    private func categoryColor(_ cat: ProcessCategory) -> NSColor {
        switch cat {
        case .agent: return .systemBlue
        case .mcp: return .systemOrange
        case .devServer: return .systemGreen
        case .other: return .secondaryLabelColor
        }
    }
}

// MARK: - 仓库分组行视图

@MainActor
private final class RepoSidebarCellView: NSTableCellView {
    private let iconView = NSImageView()
    private let nameLabel = NSTextField(labelWithString: "")
    private let branchBadge = NSTextField(labelWithString: "")
    private let addButton = NSButton()
    private var onCreateWorktree: (() -> Void)?

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        setup()
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    private func setup() {
        iconView.translatesAutoresizingMaskIntoConstraints = false
        iconView.image = NSImage(systemSymbolName: "folder.fill", accessibilityDescription: "仓库")
        iconView.contentTintColor = .secondaryLabelColor

        nameLabel.translatesAutoresizingMaskIntoConstraints = false
        nameLabel.font = NSFont.systemFont(ofSize: 12, weight: .semibold)
        nameLabel.lineBreakMode = .byTruncatingTail

        branchBadge.translatesAutoresizingMaskIntoConstraints = false
        branchBadge.font = NSFont.monospacedSystemFont(ofSize: 10, weight: .regular)
        branchBadge.textColor = .tertiaryLabelColor

        addButton.translatesAutoresizingMaskIntoConstraints = false
        addButton.bezelStyle = .inline
        addButton.isBordered = false
        addButton.image = NSImage(systemSymbolName: "plus.circle", accessibilityDescription: "新建 Worktree")
        addButton.toolTip = "在此仓库新建 Worktree"
        addButton.target = self
        addButton.action = #selector(handleAdd)

        addSubview(iconView)
        addSubview(nameLabel)
        addSubview(branchBadge)
        addSubview(addButton)

        NSLayoutConstraint.activate([
            iconView.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 4),
            iconView.centerYAnchor.constraint(equalTo: centerYAnchor),
            iconView.widthAnchor.constraint(equalToConstant: 14),
            iconView.heightAnchor.constraint(equalToConstant: 14),

            nameLabel.leadingAnchor.constraint(equalTo: iconView.trailingAnchor, constant: 6),
            nameLabel.centerYAnchor.constraint(equalTo: centerYAnchor),

            branchBadge.leadingAnchor.constraint(equalTo: nameLabel.trailingAnchor, constant: 6),
            branchBadge.centerYAnchor.constraint(equalTo: centerYAnchor),
            branchBadge.trailingAnchor.constraint(lessThanOrEqualTo: addButton.leadingAnchor, constant: -6),

            addButton.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -4),
            addButton.centerYAnchor.constraint(equalTo: centerYAnchor),
            addButton.widthAnchor.constraint(equalToConstant: 20),
            addButton.heightAnchor.constraint(equalToConstant: 20),
        ])
    }

    func configure(repo: Repo, onCreateWorktree: @escaping () -> Void) {
        nameLabel.stringValue = repo.name
        branchBadge.stringValue = repo.defaultBranch
        self.onCreateWorktree = onCreateWorktree
    }

    @objc private func handleAdd() {
        onCreateWorktree?()
    }
}

// MARK: - Worktree 行视图（含呼吸灯、端口徽章与真实进程树 RSS 进度条）

@MainActor
private final class WorktreeSidebarCellView: NSTableCellView {
    private let statusDot = NSView()
    private let branchLabel = NSTextField(labelWithString: "")
    private let portPill = NSTextField(labelWithString: "")
    private let stateLabel = NSTextField(labelWithString: "")

    private let bottomRowStack = NSStackView()
    /// 未提交脏文件数徽章（`±N`）
    private let dirtyBadge = NSTextField(labelWithString: "")
    /// 未解红笔批注数徽章（`💬N`）
    private let annotationBadge = NSTextField(labelWithString: "")
    /// Steering Queue 待发送指令数迷你角标（`⏳N`）
    private let queueBadge = NSTextField(labelWithString: "")
    /// 实时 USD 成本徽章（有费用时显示）
    private let costBadge = NSTextField(labelWithString: "")
    private let rssHoverContainer = NSView()
    private let rssBarBg = NSView()
    private let rssBarFill = NSView()
    private var rssFillWidthConstraint: NSLayoutConstraint!
    private let rssButton = NSButton(title: "0 MB", target: nil, action: nil)

    private var currentBundle: WorktreeBundle?
    private var onInspectRss: ((WorktreeBundle, NSView) -> Void)?
    private var hoverTimer: DispatchWorkItem?
    private var trackingArea: NSTrackingArea?

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        setup()
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    private func setup() {
        statusDot.translatesAutoresizingMaskIntoConstraints = false
        statusDot.wantsLayer = true
        statusDot.layer?.cornerRadius = 4.5

        branchLabel.translatesAutoresizingMaskIntoConstraints = false
        branchLabel.font = NSFont.systemFont(ofSize: 12.5, weight: .medium)
        branchLabel.lineBreakMode = .byTruncatingMiddle

        portPill.translatesAutoresizingMaskIntoConstraints = false
        portPill.font = NSFont.monospacedDigitSystemFont(ofSize: 10, weight: .medium)
        portPill.textColor = .secondaryLabelColor
        portPill.wantsLayer = true
        portPill.layer?.backgroundColor = NSColor.controlAccentColor.withAlphaComponent(0.12).cgColor
        portPill.layer?.cornerRadius = 4

        stateLabel.translatesAutoresizingMaskIntoConstraints = false
        stateLabel.font = NSFont.systemFont(ofSize: 10.5, weight: .regular)
        stateLabel.textColor = .secondaryLabelColor
        stateLabel.alignment = .right

        bottomRowStack.translatesAutoresizingMaskIntoConstraints = false
        bottomRowStack.orientation = .horizontal
        bottomRowStack.alignment = .centerY
        bottomRowStack.spacing = 5
        bottomRowStack.detachesHiddenViews = true

        dirtyBadge.translatesAutoresizingMaskIntoConstraints = false
        dirtyBadge.font = NSFont.monospacedDigitSystemFont(ofSize: 10, weight: .semibold)
        dirtyBadge.textColor = .systemOrange
        dirtyBadge.wantsLayer = true
        dirtyBadge.layer?.backgroundColor = NSColor.systemOrange.withAlphaComponent(0.16).cgColor
        dirtyBadge.layer?.cornerRadius = 4
        dirtyBadge.isHidden = true
        dirtyBadge.setContentHuggingPriority(.required, for: .horizontal)
        dirtyBadge.setContentCompressionResistancePriority(.required, for: .horizontal)

        annotationBadge.translatesAutoresizingMaskIntoConstraints = false
        annotationBadge.font = NSFont.monospacedDigitSystemFont(ofSize: 10, weight: .semibold)
        annotationBadge.textColor = .systemPink
        annotationBadge.wantsLayer = true
        annotationBadge.layer?.backgroundColor = NSColor.systemPink.withAlphaComponent(0.16).cgColor
        annotationBadge.layer?.cornerRadius = 4
        annotationBadge.isHidden = true
        annotationBadge.setContentHuggingPriority(.required, for: .horizontal)
        annotationBadge.setContentCompressionResistancePriority(.required, for: .horizontal)

        queueBadge.translatesAutoresizingMaskIntoConstraints = false
        queueBadge.font = NSFont.monospacedDigitSystemFont(ofSize: 10, weight: .semibold)
        queueBadge.textColor = .systemTeal
        queueBadge.wantsLayer = true
        queueBadge.layer?.backgroundColor = NSColor.systemTeal.withAlphaComponent(0.16).cgColor
        queueBadge.layer?.cornerRadius = 4
        queueBadge.isHidden = true
        queueBadge.setContentHuggingPriority(.required, for: .horizontal)
        queueBadge.setContentCompressionResistancePriority(.required, for: .horizontal)

        costBadge.translatesAutoresizingMaskIntoConstraints = false
        costBadge.font = NSFont.monospacedDigitSystemFont(ofSize: 10, weight: .semibold)
        costBadge.textColor = .systemEmeraldColorCompat
        costBadge.wantsLayer = true
        costBadge.layer?.backgroundColor = NSColor.systemGreen.withAlphaComponent(0.15).cgColor
        costBadge.layer?.cornerRadius = 4
        costBadge.isHidden = true
        costBadge.setContentHuggingPriority(.required, for: .horizontal)
        costBadge.setContentCompressionResistancePriority(.required, for: .horizontal)

        rssHoverContainer.translatesAutoresizingMaskIntoConstraints = false
        rssHoverContainer.setContentHuggingPriority(.defaultLow, for: .horizontal)

        rssBarBg.translatesAutoresizingMaskIntoConstraints = false
        rssBarBg.wantsLayer = true
        rssBarBg.layer?.backgroundColor = NSColor.separatorColor.withAlphaComponent(0.35).cgColor
        rssBarBg.layer?.cornerRadius = 2.5

        rssBarFill.translatesAutoresizingMaskIntoConstraints = false
        rssBarFill.wantsLayer = true
        rssBarFill.layer?.cornerRadius = 2.5

        rssBarBg.addSubview(rssBarFill)
        rssFillWidthConstraint = rssBarFill.widthAnchor.constraint(equalToConstant: 0)
        rssFillWidthConstraint.priority = .defaultHigh

        rssButton.translatesAutoresizingMaskIntoConstraints = false
        rssButton.isBordered = false
        rssButton.font = NSFont.monospacedDigitSystemFont(ofSize: 10.5, weight: .medium)
        rssButton.contentTintColor = .secondaryLabelColor
        rssButton.target = self
        rssButton.action = #selector(handleRssClick)
        rssButton.toolTip = "点击或悬停查看真实进程树 RSS 拆解"

        rssHoverContainer.addSubview(rssBarBg)
        rssHoverContainer.addSubview(rssButton)

        bottomRowStack.addArrangedSubview(dirtyBadge)
        bottomRowStack.addArrangedSubview(annotationBadge)
        bottomRowStack.addArrangedSubview(queueBadge)
        bottomRowStack.addArrangedSubview(costBadge)
        bottomRowStack.addArrangedSubview(rssHoverContainer)

        addSubview(statusDot)
        addSubview(branchLabel)
        addSubview(portPill)
        addSubview(stateLabel)
        addSubview(bottomRowStack)

        NSLayoutConstraint.activate([
            statusDot.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 6),
            statusDot.topAnchor.constraint(equalTo: topAnchor, constant: 10),
            statusDot.widthAnchor.constraint(equalToConstant: 9),
            statusDot.heightAnchor.constraint(equalToConstant: 9),

            branchLabel.leadingAnchor.constraint(equalTo: statusDot.trailingAnchor, constant: 7),
            branchLabel.centerYAnchor.constraint(equalTo: statusDot.centerYAnchor),

            portPill.leadingAnchor.constraint(equalTo: branchLabel.trailingAnchor, constant: 6),
            portPill.centerYAnchor.constraint(equalTo: statusDot.centerYAnchor),
            portPill.trailingAnchor.constraint(lessThanOrEqualTo: stateLabel.leadingAnchor, constant: -6),

            stateLabel.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -6),
            stateLabel.centerYAnchor.constraint(equalTo: statusDot.centerYAnchor),
            stateLabel.widthAnchor.constraint(greaterThanOrEqualToConstant: 42),

            bottomRowStack.leadingAnchor.constraint(equalTo: branchLabel.leadingAnchor),
            bottomRowStack.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -6),
            bottomRowStack.topAnchor.constraint(equalTo: branchLabel.bottomAnchor, constant: 5),
            bottomRowStack.bottomAnchor.constraint(equalTo: bottomAnchor, constant: -6),

            rssHoverContainer.heightAnchor.constraint(equalTo: bottomRowStack.heightAnchor),

            rssBarBg.leadingAnchor.constraint(equalTo: rssHoverContainer.leadingAnchor),
            rssBarBg.centerYAnchor.constraint(equalTo: rssHoverContainer.centerYAnchor),
            rssBarBg.heightAnchor.constraint(equalToConstant: 5),
            rssBarBg.widthAnchor.constraint(greaterThanOrEqualToConstant: 24),
            rssBarBg.trailingAnchor.constraint(equalTo: rssButton.leadingAnchor, constant: -6),

            rssBarFill.leadingAnchor.constraint(equalTo: rssBarBg.leadingAnchor),
            rssBarFill.topAnchor.constraint(equalTo: rssBarBg.topAnchor),
            rssBarFill.bottomAnchor.constraint(equalTo: rssBarBg.bottomAnchor),
            rssBarFill.widthAnchor.constraint(lessThanOrEqualTo: rssBarBg.widthAnchor),
            rssFillWidthConstraint,

            rssButton.trailingAnchor.constraint(equalTo: rssHoverContainer.trailingAnchor),
            rssButton.centerYAnchor.constraint(equalTo: rssHoverContainer.centerYAnchor),
            rssButton.widthAnchor.constraint(greaterThanOrEqualToConstant: 48),
        ])

        branchLabel.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        portPill.setContentCompressionResistancePriority(.required, for: .horizontal)
        stateLabel.setContentCompressionResistancePriority(.required, for: .horizontal)
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let existing = trackingArea {
            rssHoverContainer.removeTrackingArea(existing)
        }
        let area = NSTrackingArea(
            rect: .zero,
            options: [.mouseEnteredAndExited, .activeInActiveApp, .inVisibleRect],
            owner: self,
            userInfo: nil
        )
        rssHoverContainer.addTrackingArea(area)
        trackingArea = area
    }

    override func mouseEntered(with event: NSEvent) {
        super.mouseEntered(with: event)
        hoverTimer?.cancel()
        let work = DispatchWorkItem { [weak self] in
            guard let self, let bundle = self.currentBundle else { return }
            self.onInspectRss?(bundle, self.rssButton)
        }
        hoverTimer = work
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.32, execute: work)
    }

    override func mouseExited(with event: NSEvent) {
        super.mouseExited(with: event)
        hoverTimer?.cancel()
        hoverTimer = nil
    }

    func configure(
        bundle: WorktreeBundle,
        maxBudgetBytes: UInt64 = 1_073_741_824,
        onInspectRss: @escaping (WorktreeBundle, NSView) -> Void
    ) {
        self.currentBundle = bundle
        self.onInspectRss = onInspectRss

        branchLabel.stringValue = bundle.worktree.branch
        portPill.stringValue = " :\(bundle.worktree.allocatedPort) "

        let dirtyCount = bundle.dirtyFilesCount ?? 0
        if dirtyCount > 0 {
            dirtyBadge.stringValue = " ±\(dirtyCount) "
            dirtyBadge.toolTip = "\(dirtyCount) 个未提交变更文件"
            dirtyBadge.isHidden = false
        } else {
            dirtyBadge.isHidden = true
        }

        let openAnnotationsCount = bundle.openAnnotationsCount ?? 0
        if openAnnotationsCount > 0 {
            annotationBadge.stringValue = " 💬\(openAnnotationsCount) "
            annotationBadge.toolTip = "\(openAnnotationsCount) 条待处理红笔批注"
            annotationBadge.isHidden = false
        } else {
            annotationBadge.isHidden = true
        }

        let queuedPromptsCount = bundle.queuedPromptsCount ?? 0
        if queuedPromptsCount > 0 {
            queueBadge.stringValue = " ⏳\(queuedPromptsCount) "
            queueBadge.toolTip = "\(queuedPromptsCount) 条 Steering Queue 排队指令"
            queueBadge.isHidden = false
        } else {
            queueBadge.isHidden = true
        }

        if let cost = bundle.cost, cost.estimatedCostUsd > 0 || cost.inputTokens > 0 || cost.outputTokens > 0 {
            costBadge.stringValue = " \(formatCostUsd(cost.estimatedCostUsd)) "
            costBadge.toolTip = "实测花费 \(String(format: "$%.4f", cost.estimatedCostUsd)) · In \(formatTokensCompact(cost.inputTokens)) / Out \(formatTokensCompact(cost.outputTokens)) / Cache \(formatTokensCompact(cost.cacheReadTokens))"
            costBadge.isHidden = false
        } else {
            costBadge.isHidden = true
        }

        let session = bundle.primarySession
        let state = session?.state
        stateLabel.stringValue = state?.displayName ?? "待启动"

        let dotColor = colorForAgentState(state)
        statusDot.layer?.backgroundColor = dotColor.cgColor
        applyBreathingAnimation(active: state == .working || state == .waitingPermission || state == .starting)

        let totalRss = bundle.metrics?.totalRssBytes ?? session?.lastRssBytes ?? 0
        rssButton.title = formatBytesMB(totalRss)

        let ratio = min(1.0, max(0.04, Double(totalRss) / Double(max(1, maxBudgetBytes))))
        let fillColor: NSColor
        if totalRss >= 768 * 1024 * 1024 {
            fillColor = .systemRed
        } else if totalRss >= 384 * 1024 * 1024 {
            fillColor = .systemOrange
        } else if totalRss > 0 {
            fillColor = .systemGreen
        } else {
            fillColor = .tertiaryLabelColor
        }
        rssBarFill.layer?.backgroundColor = fillColor.cgColor

        let barTotalWidth = max(60.0, rssBarBg.bounds.width > 10 ? rssBarBg.bounds.width : 110.0)
        rssFillWidthConstraint.constant = totalRss == 0 ? 4.0 : CGFloat(ratio) * barTotalWidth
    }

    @objc private func handleRssClick() {
        hoverTimer?.cancel()
        guard let currentBundle else { return }
        onInspectRss?(currentBundle, rssButton)
    }

    private func colorForAgentState(_ state: AgentState?) -> NSColor {
        switch state {
        case .working, .starting:
            return .systemGreen
        case .waitingPermission:
            return .systemOrange
        case .idle, .done:
            return .systemTeal
        case .suspended:
            return .systemPurple
        case .error:
            return .systemRed
        case nil:
            return .tertiaryLabelColor
        }
    }

    private func applyBreathingAnimation(active: Bool) {
        statusDot.layer?.removeAnimation(forKey: "keel.breathing")
        guard active else {
            statusDot.layer?.opacity = 1.0
            return
        }
        let anim = CABasicAnimation(keyPath: "opacity")
        anim.fromValue = 1.0
        anim.toValue = 0.28
        anim.duration = 0.9
        anim.autoreverses = true
        anim.repeatCount = .infinity
        statusDot.layer?.add(anim, forKey: "keel.breathing")
    }
}

/// 右键菜单动态 Agent 启动载荷封装
@MainActor
private final class SpawnAgentMenuPayload: NSObject {
    let bundle: WorktreeBundle
    let agent: AvailableAgentInfo

    init(bundle: WorktreeBundle, agent: AvailableAgentInfo) {
        self.bundle = bundle
        self.agent = agent
    }
}

// MARK: - 侧边栏主控制器

@MainActor
public final class SidebarViewController: NSViewController {
    // 顶部状态栏视图
    private let zeroPortBadgeButton = NSButton(title: "0 端口", target: nil, action: nil)
    private let totalCostPillButton = NSButton(title: "费用: $0.00", target: nil, action: nil)
    private let daemonRssLabel = NSTextField(labelWithString: "Daemon: -- MB")
    private let connectionStatusLabel = NSTextField(labelWithString: "本机 UDS")
    private let duplicateMcpButton = NSButton(title: "", target: nil, action: nil)
    private let conflictRadarButton = NSButton(title: "", target: nil, action: nil)
    private let attentionPillButton = NSButton(title: "", target: nil, action: nil)

    private let addRepoButton = NSButton(title: "+ 仓库", target: nil, action: nil)
    private let remoteHostButton = NSButton(title: "远程主机", target: nil, action: nil)
    private let agentConsoleButton = NSButton(title: "Agent", target: nil, action: nil)
    private let refreshButton = NSButton(title: "刷新", target: nil, action: nil)

    private let outlineView = NSOutlineView()
    private let scrollView = NSScrollView()
    private let contextMenu = NSMenu()

    // 数据源状态
    private var repoNodes: [SidebarRepoNode] = []
    private var repos: [Repo] = []
    private var bundles: [WorktreeBundle] = []
    private var memorySummary: GlobalMemorySummary?
    private var costBySessionId: [String: SessionCostUsage] = [:]
    private var conflictReports: [ConflictRadarReport] = []
    private var availableAgents: [AvailableAgentInfo] = []
    private var activeSocketPath: String = KeelPaths.defaultSocketPath
    private var activeRemoteHost: String?
    private var extensionGatewayEnabled: Bool = false
    private var extensionGatewayAddr: String?
    private weak var activePopover: NSPopover?

    // 交互回调
    public var onSelectWorktree: (@MainActor (WorktreeBundle) -> Void)?
    public var onAddRepo: (@MainActor () -> Void)?
    public var onRemoveRepo: (@MainActor (Repo) -> Void)?
    public var onCreateWorktree: (@MainActor (Repo) -> Void)?
    public var onSpawnAgent: (@MainActor (WorktreeBundle, AgentKind) -> Void)?
    public var onSpawnAvailableAgent: (@MainActor (WorktreeBundle, AvailableAgentInfo) -> Void)?
    public var onStartRace: (@MainActor (Repo, WorktreeBundle?) -> Void)?
    public var onSuspendSession: (@MainActor (WorktreeBundle) -> Void)?
    public var onResumeSession: (@MainActor (WorktreeBundle) -> Void)?
    public var onArchiveWorktree: (@MainActor (WorktreeBundle) -> Void)?
    public var onOpenDiffReview: (@MainActor (WorktreeBundle) -> Void)?
    public var onCreateCheckpoint: (@MainActor (WorktreeBundle) -> Void)?
    public var onSyncWorktreeBase: (@MainActor (WorktreeBundle, SyncStrategy) -> Void)?
    public var onOpenConflictRadar: (@MainActor () -> Void)?
    public var onOpenMcpBilling: (@MainActor () -> Void)?
    public var onOpenRemoteHostSheet: (@MainActor () -> Void)?
    public var onOpenExtensionPairing: (@MainActor () -> Void)?
    public var onToggleExtensionGateway: (@MainActor (Bool) -> Void)?
    public var onRefreshRequested: (@MainActor () -> Void)?
    public var onJumpNextAttention: (@MainActor () -> Void)?
    public var onOpenPersonalAgent: (@MainActor () -> Void)?

    public override func loadView() {
        let root = NSVisualEffectView(frame: NSRect(x: 0, y: 0, width: 280, height: 680))
        root.material = .sidebar
        root.blendingMode = .behindWindow
        root.state = .followsWindowActiveState

        // 顶部品牌与安全徽章
        let headerContainer = NSView()
        headerContainer.translatesAutoresizingMaskIntoConstraints = false

        let brandLogoView = NSImageView(image: KeelBrandIcon.tileImage(size: 20))
        brandLogoView.translatesAutoresizingMaskIntoConstraints = false
        brandLogoView.imageScaling = .scaleProportionallyUpOrDown

        let brandLabel = NSTextField(labelWithString: "Keel")
        brandLabel.translatesAutoresizingMaskIntoConstraints = false
        brandLabel.font = NSFont.systemFont(ofSize: 15, weight: .bold)

        zeroPortBadgeButton.translatesAutoresizingMaskIntoConstraints = false
        zeroPortBadgeButton.image = NSImage(systemSymbolName: "lock.shield.fill", accessibilityDescription: "零端口")
        zeroPortBadgeButton.imagePosition = .imageLeading
        zeroPortBadgeButton.bezelStyle = .rounded
        zeroPortBadgeButton.controlSize = .small
        zeroPortBadgeButton.contentTintColor = .systemGreen
        zeroPortBadgeButton.font = NSFont.systemFont(ofSize: 11, weight: .semibold)
        zeroPortBadgeButton.target = self
        zeroPortBadgeButton.action = #selector(handleZeroPortBadgeClick)
        zeroPortBadgeButton.toolTip = "点击核验 0 监听端口与 AF_UNIX UDS 安全状态"

        totalCostPillButton.translatesAutoresizingMaskIntoConstraints = false
        totalCostPillButton.bezelStyle = .recessed
        totalCostPillButton.controlSize = .small
        totalCostPillButton.wantsLayer = true
        totalCostPillButton.layer?.backgroundColor = NSColor.systemGreen.withAlphaComponent(0.14).cgColor
        totalCostPillButton.layer?.cornerRadius = 9
        totalCostPillButton.contentTintColor = .systemGreen
        totalCostPillButton.font = NSFont.monospacedDigitSystemFont(ofSize: 10.5, weight: .semibold)
        totalCostPillButton.target = self
        totalCostPillButton.action = #selector(handleTotalCostClick)
        totalCostPillButton.toolTip = "实时累计 Token / USD 成本，点击打开双维度账单"

        daemonRssLabel.translatesAutoresizingMaskIntoConstraints = false
        daemonRssLabel.font = NSFont.monospacedDigitSystemFont(ofSize: 11, weight: .medium)
        daemonRssLabel.textColor = .secondaryLabelColor

        connectionStatusLabel.translatesAutoresizingMaskIntoConstraints = false
        connectionStatusLabel.font = NSFont.systemFont(ofSize: 11, weight: .regular)
        connectionStatusLabel.textColor = .tertiaryLabelColor
        connectionStatusLabel.alignment = .right
        connectionStatusLabel.lineBreakMode = .byTruncatingMiddle

        duplicateMcpButton.translatesAutoresizingMaskIntoConstraints = false
        duplicateMcpButton.isHidden = true
        duplicateMcpButton.bezelStyle = .recessed
        duplicateMcpButton.controlSize = .small
        duplicateMcpButton.contentTintColor = .systemOrange
        duplicateMcpButton.font = NSFont.systemFont(ofSize: 11, weight: .semibold)
        duplicateMcpButton.target = self
        duplicateMcpButton.action = #selector(handleDuplicateMcpClick)
        duplicateMcpButton.toolTip = "发现重复运行的 MCP Server，点击打开看板账单"

        conflictRadarButton.translatesAutoresizingMaskIntoConstraints = false
        conflictRadarButton.isHidden = true
        conflictRadarButton.bezelStyle = .recessed
        conflictRadarButton.controlSize = .small
        conflictRadarButton.wantsLayer = true
        conflictRadarButton.layer?.backgroundColor = NSColor.systemRed.withAlphaComponent(0.16).cgColor
        conflictRadarButton.layer?.cornerRadius = 10
        conflictRadarButton.contentTintColor = .systemRed
        conflictRadarButton.font = NSFont.systemFont(ofSize: 11.5, weight: .semibold)
        conflictRadarButton.target = self
        conflictRadarButton.action = #selector(handleConflictRadarClick)
        conflictRadarButton.toolTip = "检测到跨 Worktree 同文件撞车，点击在看板中查看冲突雷达"

        attentionPillButton.translatesAutoresizingMaskIntoConstraints = false
        attentionPillButton.isHidden = true
        attentionPillButton.bezelStyle = .recessed
        attentionPillButton.controlSize = .small
        attentionPillButton.wantsLayer = true
        attentionPillButton.layer?.backgroundColor = NSColor.systemOrange.withAlphaComponent(0.18).cgColor
        attentionPillButton.layer?.cornerRadius = 10
        attentionPillButton.contentTintColor = .systemOrange
        attentionPillButton.font = NSFont.systemFont(ofSize: 11.5, weight: .semibold)
        attentionPillButton.target = self
        attentionPillButton.action = #selector(handleAttentionPillClick)
        attentionPillButton.toolTip = "跳转到下一个需要处理的 Agent 工作区 (⌘J)"

        addRepoButton.translatesAutoresizingMaskIntoConstraints = false
        addRepoButton.bezelStyle = .rounded
        addRepoButton.controlSize = .small
        addRepoButton.target = self
        addRepoButton.action = #selector(handleAddRepoClick)

        remoteHostButton.translatesAutoresizingMaskIntoConstraints = false
        remoteHostButton.bezelStyle = .rounded
        remoteHostButton.controlSize = .small
        remoteHostButton.target = self
        remoteHostButton.action = #selector(handleRemoteHostClick)

        agentConsoleButton.translatesAutoresizingMaskIntoConstraints = false
        agentConsoleButton.bezelStyle = .rounded
        agentConsoleButton.controlSize = .small
        agentConsoleButton.image = NSImage(systemSymbolName: "sparkles", accessibilityDescription: "Personal Agent")
        agentConsoleButton.imagePosition = .imageLeading
        agentConsoleButton.toolTip = "打开 Personal Agent 控制台（记忆 / 巡逻 / 远程通道 / Dive）"
        agentConsoleButton.target = self
        agentConsoleButton.action = #selector(handleAgentConsoleClick)

        refreshButton.translatesAutoresizingMaskIntoConstraints = false
        refreshButton.bezelStyle = .rounded
        refreshButton.controlSize = .small
        refreshButton.image = NSImage(systemSymbolName: "arrow.clockwise", accessibilityDescription: "刷新")
        refreshButton.title = ""
        refreshButton.toolTip = "刷新仓库与 Worktree 状态"
        refreshButton.target = self
        refreshButton.action = #selector(handleRefreshClick)

        let actionRow = NSStackView(views: [addRepoButton, remoteHostButton, agentConsoleButton, refreshButton])
        actionRow.translatesAutoresizingMaskIntoConstraints = false
        actionRow.orientation = .horizontal
        actionRow.spacing = 6
        actionRow.distribution = .fillProportionally

        let headerActionsStack = NSStackView(views: [conflictRadarButton, attentionPillButton, duplicateMcpButton, actionRow])
        headerActionsStack.translatesAutoresizingMaskIntoConstraints = false
        headerActionsStack.orientation = .vertical
        headerActionsStack.alignment = .leading
        headerActionsStack.spacing = 6
        headerActionsStack.detachesHiddenViews = true

        headerContainer.addSubview(brandLogoView)
        headerContainer.addSubview(brandLabel)
        headerContainer.addSubview(totalCostPillButton)
        headerContainer.addSubview(zeroPortBadgeButton)
        headerContainer.addSubview(daemonRssLabel)
        headerContainer.addSubview(connectionStatusLabel)
        headerContainer.addSubview(headerActionsStack)

        let divider = NSBox()
        divider.translatesAutoresizingMaskIntoConstraints = false
        divider.boxType = .separator

        // NSOutlineView 配置
        let column = NSTableColumn(identifier: NSUserInterfaceItemIdentifier("WorktreeColumn"))
        column.title = "工作区"
        outlineView.addTableColumn(column)
        outlineView.outlineTableColumn = column
        outlineView.headerView = nil
        outlineView.style = .sourceList
        outlineView.rowSizeStyle = .custom
        outlineView.floatsGroupRows = false
        outlineView.dataSource = self
        outlineView.delegate = self

        contextMenu.delegate = self
        outlineView.menu = contextMenu

        scrollView.translatesAutoresizingMaskIntoConstraints = false
        scrollView.drawsBackground = false
        scrollView.hasVerticalScroller = true
        scrollView.documentView = outlineView

        root.addSubview(headerContainer)
        root.addSubview(divider)
        root.addSubview(scrollView)

        NSLayoutConstraint.activate([
            headerContainer.leadingAnchor.constraint(equalTo: root.leadingAnchor, constant: 12),
            headerContainer.trailingAnchor.constraint(equalTo: root.trailingAnchor, constant: -12),
            headerContainer.topAnchor.constraint(equalTo: root.topAnchor, constant: 12),

            brandLogoView.leadingAnchor.constraint(equalTo: headerContainer.leadingAnchor),
            brandLogoView.topAnchor.constraint(equalTo: headerContainer.topAnchor),
            brandLogoView.widthAnchor.constraint(equalToConstant: 20),
            brandLogoView.heightAnchor.constraint(equalToConstant: 20),

            brandLabel.leadingAnchor.constraint(equalTo: brandLogoView.trailingAnchor, constant: 6),
            brandLabel.centerYAnchor.constraint(equalTo: brandLogoView.centerYAnchor),

            zeroPortBadgeButton.trailingAnchor.constraint(equalTo: headerContainer.trailingAnchor),
            zeroPortBadgeButton.centerYAnchor.constraint(equalTo: brandLabel.centerYAnchor),

            totalCostPillButton.trailingAnchor.constraint(equalTo: zeroPortBadgeButton.leadingAnchor, constant: -6),
            totalCostPillButton.centerYAnchor.constraint(equalTo: brandLabel.centerYAnchor),
            totalCostPillButton.leadingAnchor.constraint(greaterThanOrEqualTo: brandLabel.trailingAnchor, constant: 6),

            daemonRssLabel.leadingAnchor.constraint(equalTo: headerContainer.leadingAnchor),
            daemonRssLabel.topAnchor.constraint(equalTo: brandLabel.bottomAnchor, constant: 8),

            connectionStatusLabel.trailingAnchor.constraint(equalTo: headerContainer.trailingAnchor),
            connectionStatusLabel.centerYAnchor.constraint(equalTo: daemonRssLabel.centerYAnchor),
            connectionStatusLabel.leadingAnchor.constraint(greaterThanOrEqualTo: daemonRssLabel.trailingAnchor, constant: 6),

            headerActionsStack.leadingAnchor.constraint(equalTo: headerContainer.leadingAnchor),
            headerActionsStack.trailingAnchor.constraint(equalTo: headerContainer.trailingAnchor),
            headerActionsStack.topAnchor.constraint(equalTo: daemonRssLabel.bottomAnchor, constant: 8),
            headerActionsStack.bottomAnchor.constraint(equalTo: headerContainer.bottomAnchor),

            conflictRadarButton.widthAnchor.constraint(equalTo: headerActionsStack.widthAnchor),
            attentionPillButton.widthAnchor.constraint(equalTo: headerActionsStack.widthAnchor),
            duplicateMcpButton.widthAnchor.constraint(equalTo: headerActionsStack.widthAnchor),
            actionRow.widthAnchor.constraint(equalTo: headerActionsStack.widthAnchor),

            divider.leadingAnchor.constraint(equalTo: root.leadingAnchor),
            divider.trailingAnchor.constraint(equalTo: root.trailingAnchor),
            divider.topAnchor.constraint(equalTo: headerContainer.bottomAnchor, constant: 10),

            scrollView.leadingAnchor.constraint(equalTo: root.leadingAnchor),
            scrollView.trailingAnchor.constraint(equalTo: root.trailingAnchor),
            scrollView.topAnchor.constraint(equalTo: divider.bottomAnchor),
            scrollView.bottomAnchor.constraint(equalTo: root.bottomAnchor),
        ])

        self.view = root
    }

    // MARK: - 状态更新方法

    public func updateData(repos: [Repo], bundles: [WorktreeBundle]) {
        let selectedWorktreeId = selectedBundle()?.worktree.id
        self.repos = repos
        self.bundles = bundles
        for b in bundles {
            if let cost = b.cost {
                costBySessionId[cost.sessionId] = cost
            }
        }
        refreshTotalCostPill()
        rebuildTree(preservingSelectionFor: selectedWorktreeId)
    }

    public func updateProcessMetrics(_ metrics: ProcessMetrics) {
        if let idx = bundles.firstIndex(where: { $0.worktree.id == metrics.worktreeId }) {
            let old = bundles[idx]
            bundles[idx] = WorktreeBundle(
                worktree: old.worktree,
                session: old.session,
                sessions: old.sessions,
                metrics: metrics,
                cost: old.cost,
                dirtyFilesCount: old.dirtyFilesCount,
                openAnnotationsCount: old.openAnnotationsCount,
                queuedPromptsCount: old.queuedPromptsCount
            )
            updateWorktreeNodeInPlace(worktreeId: metrics.worktreeId, with: bundles[idx])
        }
    }

    public func updateAgentState(_ event: AgentStateEvent) {
        if let idx = bundles.firstIndex(where: { $0.worktree.id == event.worktreeId }) {
            let old = bundles[idx]
            var updatedSession = old.primarySession
            if let s = updatedSession {
                updatedSession = Session(
                    id: s.id,
                    streamId: event.streamId ?? s.streamId,
                    worktreeId: s.worktreeId,
                    agentKind: s.agentKind,
                    transportMode: s.transportMode,
                    state: event.state,
                    pgid: s.pgid,
                    resumeToken: s.resumeToken,
                    lastRssBytes: s.lastRssBytes,
                    peakRssBytes: s.peakRssBytes,
                    updatedAt: event.updatedAt ?? s.updatedAt
                )
            }
            bundles[idx] = WorktreeBundle(
                worktree: old.worktree,
                session: updatedSession,
                sessions: old.sessions,
                metrics: old.metrics,
                cost: old.cost,
                dirtyFilesCount: old.dirtyFilesCount,
                openAnnotationsCount: old.openAnnotationsCount,
                queuedPromptsCount: old.queuedPromptsCount
            )
            updateWorktreeNodeInPlace(worktreeId: event.worktreeId, with: bundles[idx])
        }
    }

    /// 实时刷新指定 Worktree 的 `⏳N` 排队指令角标
    public func updateQueuedPromptsCount(worktreeId: String, count: Int) {
        if let idx = bundles.firstIndex(where: { $0.worktree.id == worktreeId }) {
            let old = bundles[idx]
            bundles[idx] = WorktreeBundle(
                worktree: old.worktree,
                session: old.session,
                sessions: old.sessions,
                metrics: old.metrics,
                cost: old.cost,
                dirtyFilesCount: old.dirtyFilesCount,
                openAnnotationsCount: old.openAnnotationsCount,
                queuedPromptsCount: count
            )
            updateWorktreeNodeInPlace(worktreeId: worktreeId, with: bundles[idx])
        }
    }

    /// 根据 `cost.summary` 整体刷新全局与各 Worktree 成本账单
    public func updateCostSummary(_ summary: CostSummary) {
        var nextMap: [String: SessionCostUsage] = [:]
        for item in summary.sessions {
            nextMap[item.sessionId] = item
        }
        self.costBySessionId = nextMap
        totalCostPillButton.title = "费用: \(formatCostUsd(summary.totalCostUsd))"
        totalCostPillButton.toolTip = """
        累计费用: \(String(format: "$%.4f", summary.totalCostUsd))
        总 Input: \(formatTokensCompact(summary.totalInputTokens)) · Output: \(formatTokensCompact(summary.totalOutputTokens)) · Cache: \(formatTokensCompact(summary.totalCacheReadTokens))
        点击查看双维度账单
        """

        for idx in bundles.indices {
            let old = bundles[idx]
            if let sid = old.primarySession?.id, let cost = nextMap[sid], cost != old.cost {
                bundles[idx] = WorktreeBundle(
                    worktree: old.worktree,
                    session: old.session,
                    sessions: old.sessions,
                    metrics: old.metrics,
                    cost: cost,
                    dirtyFilesCount: old.dirtyFilesCount,
                    openAnnotationsCount: old.openAnnotationsCount,
                    queuedPromptsCount: old.queuedPromptsCount
                )
                updateWorktreeNodeInPlace(worktreeId: old.worktree.id, with: bundles[idx])
            }
        }
    }

    /// 收到 `event.cost_updated` 时实时局部刷新对应 Worktree 徽章与顶部总花费胶囊
    public func updateSessionCost(_ usage: SessionCostUsage) {
        costBySessionId[usage.sessionId] = usage
        refreshTotalCostPill()

        if let idx = bundles.firstIndex(where: { $0.worktree.id == usage.worktreeId || $0.primarySession?.id == usage.sessionId }) {
            let old = bundles[idx]
            bundles[idx] = WorktreeBundle(
                worktree: old.worktree,
                session: old.session,
                sessions: old.sessions,
                metrics: old.metrics,
                cost: usage,
                dirtyFilesCount: old.dirtyFilesCount,
                openAnnotationsCount: old.openAnnotationsCount,
                queuedPromptsCount: old.queuedPromptsCount
            )
            updateWorktreeNodeInPlace(worktreeId: old.worktree.id, with: bundles[idx])
        }
    }

    private func refreshTotalCostPill() {
        let totalUsd = costBySessionId.values.reduce(0.0) { $0 + $1.estimatedCostUsd }
        let totalIn = costBySessionId.values.reduce(UInt64(0)) { $0 + $1.inputTokens }
        let totalOut = costBySessionId.values.reduce(UInt64(0)) { $0 + $1.outputTokens }
        let totalCache = costBySessionId.values.reduce(UInt64(0)) { $0 + $1.cacheReadTokens }
        totalCostPillButton.title = "费用: \(formatCostUsd(totalUsd))"
        totalCostPillButton.toolTip = """
        累计费用: \(String(format: "$%.4f", totalUsd))
        总 Input: \(formatTokensCompact(totalIn)) · Output: \(formatTokensCompact(totalOut)) · Cache: \(formatTokensCompact(totalCache))
        点击查看双维度账单
        """
    }

    /// 更新当前探测到的可用生态 Agent 列表（供右键菜单动态渲染）
    public func updateAvailableAgents(_ agents: [AvailableAgentInfo]) {
        self.availableAgents = agents
    }

    /// 更新顶部「⚡ 冲突雷达 (N 文件)」告警胶囊（无冲突时自动隐藏）
    public func updateConflictReports(_ reports: [ConflictRadarReport]) {
        self.conflictReports = reports
        let allConflicts = reports.flatMap(\.conflicts)
        if allConflicts.isEmpty {
            conflictRadarButton.title = ""
            conflictRadarButton.isHidden = true
            conflictRadarButton.toolTip = "跨 Worktree 冲突雷达：未发现撞车文件"
        } else {
            conflictRadarButton.title = "⚡ 冲突雷达 (\(allConflicts.count) 文件)"
            conflictRadarButton.isHidden = false
            let preview = allConflicts.prefix(3).map(\.filePath).joined(separator: ", ")
            conflictRadarButton.toolTip = "检测到 \(allConflicts.count) 个撞车文件（\(preview)），点击跳转看板查看冲突雷达"
        }
    }

    /// 更新顶部「🔔 待处理 (N) · ⌘J」胶囊按钮（数量为 0 时自动隐藏）
    public func updateAttentionCount(_ count: Int) {
        if count > 0 {
            attentionPillButton.title = "🔔 待处理 (\(count)) · ⌘J"
            attentionPillButton.isHidden = false
        } else {
            attentionPillButton.title = ""
            attentionPillButton.isHidden = true
        }
    }

    public func updateMemorySummary(_ summary: GlobalMemorySummary) {
        self.memorySummary = summary
        daemonRssLabel.stringValue = "Daemon: \(formatBytesMB(summary.daemonRssBytes))"

        let groups = summary.duplicateMcpGroups
        if groups.isEmpty {
            duplicateMcpButton.isHidden = true
            duplicateMcpButton.title = ""
        } else {
            let wastedBytes = groups.reduce(UInt64(0)) { $0 + $1.wastedRssBytes }
            duplicateMcpButton.title = "⚠ 重复 MCP (\(groups.count)组 · 可省 \(formatBytesMB(wastedBytes)))"
            duplicateMcpButton.isHidden = false
        }
    }

    /// 更新顶部安全徽章状态（默认绿盾 0 端口，开启 Design Mode 时显示琥珀色 1 临时端口）
    public func updateExtensionGatewayState(enabled: Bool, listenAddr: String?) {
        self.extensionGatewayEnabled = enabled
        self.extensionGatewayAddr = listenAddr
        if enabled {
            zeroPortBadgeButton.title = "1 临时端口"
            zeroPortBadgeButton.image = NSImage(
                systemSymbolName: "bolt.shield.fill",
                accessibilityDescription: "Design Mode 临时端口"
            )
            zeroPortBadgeButton.contentTintColor = .systemOrange
            let addrDesc = listenAddr ?? "127.0.0.1"
            zeroPortBadgeButton.toolTip = "Chrome Design Mode 网关已临时开启 (\(addrDesc))，点击打开配对管理或关闭"
        } else {
            zeroPortBadgeButton.title = "0 端口"
            zeroPortBadgeButton.image = NSImage(
                systemSymbolName: "lock.shield.fill",
                accessibilityDescription: "零端口"
            )
            zeroPortBadgeButton.contentTintColor = .systemGreen
            zeroPortBadgeButton.toolTip = "0 监听端口安全模式，点击查看安全状态或配对 Chrome Design Mode"
        }
    }

    public func updateConnectionStatus(state: UdsConnectionState, socketPath: String, remoteHost: String?) {
        self.activeSocketPath = socketPath
        self.activeRemoteHost = remoteHost
        switch state {
        case .connected:
            if let remoteHost, !remoteHost.isEmpty {
                connectionStatusLabel.stringValue = "SSH: \(remoteHost)"
                connectionStatusLabel.textColor = .systemBlue
            } else {
                connectionStatusLabel.stringValue = "本机 UDS"
                connectionStatusLabel.textColor = .systemGreen
            }
        case .connecting:
            connectionStatusLabel.stringValue = "连接中..."
            connectionStatusLabel.textColor = .systemOrange
        case .reconnecting(let attempt, _):
            connectionStatusLabel.stringValue = "重连 #\(attempt)"
            connectionStatusLabel.textColor = .systemOrange
        case .disconnected:
            connectionStatusLabel.stringValue = "未连接"
            connectionStatusLabel.textColor = .systemRed
        }
    }

    public func selectWorktree(id: String) {
        for repoNode in repoNodes {
            for wtNode in repoNode.worktrees where wtNode.bundle.worktree.id == id {
                outlineView.expandItem(repoNode)
                let row = outlineView.row(forItem: wtNode)
                if row >= 0 {
                    outlineView.selectRowIndexes(IndexSet(integer: row), byExtendingSelection: false)
                }
                return
            }
        }
    }

    public func selectedBundle() -> WorktreeBundle? {
        let row = outlineView.selectedRow
        guard row >= 0, let wtNode = outlineView.item(atRow: row) as? SidebarWorktreeNode else {
            return nil
        }
        return wtNode.bundle
    }

    // MARK: - 树构建与增量刷新

    private func rebuildTree(preservingSelectionFor worktreeId: String?) {
        let grouped = Dictionary(grouping: bundles, by: { $0.worktree.repoId })
        var newNodes: [SidebarRepoNode] = repos.map { repo in
            let wtList = (grouped[repo.id] ?? [])
                .filter { $0.worktree.status == .active }
                .sorted { $0.worktree.createdAt < $1.worktree.createdAt }
                .map { SidebarWorktreeNode(bundle: $0) }
            return SidebarRepoNode(repo: repo, worktrees: wtList)
        }

        // 兜底：若有未匹配到 repos 列表的孤立 worktree，自动挂到合成节点下
        let knownRepoIds = Set(repos.map(\.id))
        let orphanRepoIds = Set(bundles.map(\.worktree.repoId)).subtracting(knownRepoIds)
        for orphanRepoId in orphanRepoIds.sorted() {
            let wtList = (grouped[orphanRepoId] ?? []).map { SidebarWorktreeNode(bundle: $0) }
            let synthRepo = Repo(
                id: orphanRepoId,
                name: orphanRepoId,
                rootPath: wtList.first?.bundle.worktree.worktreePath ?? "",
                defaultBranch: wtList.first?.bundle.worktree.baseRef ?? "main",
                createdAt: 0
            )
            newNodes.append(SidebarRepoNode(repo: synthRepo, worktrees: wtList))
        }

        repoNodes = newNodes
        outlineView.reloadData()
        for node in repoNodes {
            outlineView.expandItem(node)
        }

        if let worktreeId {
            selectWorktree(id: worktreeId)
        }
    }

    private func updateWorktreeNodeInPlace(worktreeId: String, with updatedBundle: WorktreeBundle) {
        for repoNode in repoNodes {
            if let wtNode = repoNode.worktrees.first(where: { $0.bundle.worktree.id == worktreeId }) {
                wtNode.bundle = updatedBundle
                let row = outlineView.row(forItem: wtNode)
                if row >= 0 {
                    outlineView.reloadData(forRowIndexes: IndexSet(integer: row), columnIndexes: IndexSet(integer: 0))
                }
                return
            }
        }
    }

    private func showProcessTreePopover(for bundle: WorktreeBundle, relativeTo anchorView: NSView) {
        activePopover?.close()
        let popover = NSPopover()
        popover.behavior = .transient
        popover.animates = true
        popover.contentViewController = ProcessTreePopoverViewController(bundle: bundle)
        popover.show(relativeTo: anchorView.bounds, of: anchorView, preferredEdge: .maxX)
        activePopover = popover
    }

    // MARK: - 顶部按钮事件

    @objc private func handleZeroPortBadgeClick() {
        let menu = NSMenu()
        let statusTitle = extensionGatewayEnabled
            ? "Design Mode 已开启 · \(extensionGatewayAddr ?? "127.0.0.1") (1 临时端口)"
            : "零端口安全模式生效中（0 监听 TCP/UDP 端口）"
        let statusItem = NSMenuItem(title: statusTitle, action: nil, keyEquivalent: "")
        statusItem.isEnabled = false
        menu.addItem(statusItem)
        menu.addItem(.separator())

        let pairingItem = NSMenuItem(
            title: "Chrome Design Mode 配对管理...",
            action: #selector(menuOpenExtensionPairing),
            keyEquivalent: ""
        )
        pairingItem.target = self
        menu.addItem(pairingItem)

        if extensionGatewayEnabled {
            let closeItem = NSMenuItem(
                title: "立即关闭网关（回归 0 端口绿盾）",
                action: #selector(menuDisableExtensionGateway),
                keyEquivalent: ""
            )
            closeItem.target = self
            menu.addItem(closeItem)
        }

        let detailsItem = NSMenuItem(
            title: "查看 UDS 安全基线详情",
            action: #selector(menuShowZeroPortPopover),
            keyEquivalent: ""
        )
        detailsItem.target = self
        menu.addItem(detailsItem)

        menu.popUp(
            positioning: nil,
            at: NSPoint(x: 0, y: zeroPortBadgeButton.bounds.height + 4),
            in: zeroPortBadgeButton
        )
    }

    @objc private func menuOpenExtensionPairing() {
        onOpenExtensionPairing?()
    }

    @objc private func menuDisableExtensionGateway() {
        onToggleExtensionGateway?(false)
    }

    @objc private func menuShowZeroPortPopover() {
        activePopover?.close()
        let vc = NSViewController()
        let container = NSView(frame: NSRect(x: 0, y: 0, width: 340, height: 155))
        let modeDesc = activeRemoteHost.map { "远程 SSH UDS 隧道 (\($0))" } ?? "本机 AF_UNIX Socket"
        let portLine = extensionGatewayEnabled
            ? "1（Design Mode 临时回环端口 \(extensionGatewayAddr ?? "")）"
            : "0"
        let info = """
        Keel 零端口安全架构状态
        • 监听 TCP/UDP 端口数：\(portLine)
        • 通信信道：\(modeDesc)
        • Socket 路径：\(activeSocketPath)
        • Web UI 加载：keel-ui:// 内存静态协议
        """
        let label = NSTextField(wrappingLabelWithString: info)
        label.translatesAutoresizingMaskIntoConstraints = false
        label.font = NSFont.systemFont(ofSize: 12)
        container.addSubview(label)
        NSLayoutConstraint.activate([
            label.leadingAnchor.constraint(equalTo: container.leadingAnchor, constant: 14),
            label.trailingAnchor.constraint(equalTo: container.trailingAnchor, constant: -14),
            label.topAnchor.constraint(equalTo: container.topAnchor, constant: 14),
            label.bottomAnchor.constraint(equalTo: container.bottomAnchor, constant: -14),
        ])
        vc.view = container

        let popover = NSPopover()
        popover.behavior = .transient
        popover.contentViewController = vc
        popover.show(relativeTo: zeroPortBadgeButton.bounds, of: zeroPortBadgeButton, preferredEdge: .maxY)
        activePopover = popover
    }

    @objc private func handleDuplicateMcpClick() {
        onOpenMcpBilling?()
    }

    @objc private func handleTotalCostClick() {
        onOpenMcpBilling?()
    }

    @objc private func handleConflictRadarClick() {
        onOpenConflictRadar?()
    }

    @objc private func handleAttentionPillClick() {
        onJumpNextAttention?()
    }

    @objc private func handleAddRepoClick() {
        onAddRepo?()
    }

    @objc private func handleRemoteHostClick() {
        onOpenRemoteHostSheet?()
    }

    @objc private func handleAgentConsoleClick() {
        onOpenPersonalAgent?()
    }

    @objc private func handleRefreshClick() {
        onRefreshRequested?()
    }

    // MARK: - 右键菜单动作

    @objc private func menuCreateWorktree(_ sender: NSMenuItem) {
        guard let repo = sender.representedObject as? Repo else { return }
        onCreateWorktree?(repo)
    }

    @objc private func menuRemoveRepo(_ sender: NSMenuItem) {
        guard let repo = sender.representedObject as? Repo else { return }
        onRemoveRepo?(repo)
    }

    @objc private func menuStartRace(_ sender: NSMenuItem) {
        if let wtNode = sender.representedObject as? SidebarWorktreeNode {
            if let repo = repoNodes.first(where: { $0.repo.id == wtNode.bundle.worktree.repoId })?.repo {
                onStartRace?(repo, wtNode.bundle)
            }
        } else if let repo = sender.representedObject as? Repo {
            onStartRace?(repo, nil)
        }
    }

    @objc private func menuSpawnDynamicAgent(_ sender: NSMenuItem) {
        guard let payload = sender.representedObject as? SpawnAgentMenuPayload else { return }
        if let handler = onSpawnAvailableAgent {
            handler(payload.bundle, payload.agent)
        } else {
            onSpawnAgent?(payload.bundle, payload.agent.kind)
        }
    }

    @objc private func menuSpawnClaude(_ sender: NSMenuItem) {
        guard let bundle = sender.representedObject as? WorktreeBundle else { return }
        onSpawnAgent?(bundle, .claude)
    }

    @objc private func menuSpawnCodex(_ sender: NSMenuItem) {
        guard let bundle = sender.representedObject as? WorktreeBundle else { return }
        onSpawnAgent?(bundle, .codex)
    }

    @objc private func menuSpawnAcp(_ sender: NSMenuItem) {
        guard let bundle = sender.representedObject as? WorktreeBundle else { return }
        onSpawnAgent?(bundle, .acp)
    }

    @objc private func menuSpawnShell(_ sender: NSMenuItem) {
        guard let bundle = sender.representedObject as? WorktreeBundle else { return }
        onSpawnAgent?(bundle, .shell)
    }

    @objc private func menuSuspendSession(_ sender: NSMenuItem) {
        guard let bundle = sender.representedObject as? WorktreeBundle else { return }
        onSuspendSession?(bundle)
    }

    @objc private func menuResumeSession(_ sender: NSMenuItem) {
        guard let bundle = sender.representedObject as? WorktreeBundle else { return }
        onResumeSession?(bundle)
    }

    @objc private func menuOpenDiffReview(_ sender: NSMenuItem) {
        guard let bundle = sender.representedObject as? WorktreeBundle else { return }
        onOpenDiffReview?(bundle)
    }

    @objc private func menuCreateCheckpoint(_ sender: NSMenuItem) {
        guard let bundle = sender.representedObject as? WorktreeBundle else { return }
        onCreateCheckpoint?(bundle)
    }

    @objc private func menuSyncWorktreeBase(_ sender: NSMenuItem) {
        guard let bundle = sender.representedObject as? WorktreeBundle else { return }
        onSyncWorktreeBase?(bundle, .rebase)
    }

    @objc private func menuArchiveWorktree(_ sender: NSMenuItem) {
        guard let bundle = sender.representedObject as? WorktreeBundle else { return }
        onArchiveWorktree?(bundle)
    }
}

// MARK: - NSOutlineViewDataSource & Delegate

extension SidebarViewController: NSOutlineViewDataSource, NSOutlineViewDelegate {
    public func outlineView(_ outlineView: NSOutlineView, numberOfChildrenOfItem item: Any?) -> Int {
        if item == nil {
            return repoNodes.count
        }
        if let repoNode = item as? SidebarRepoNode {
            return repoNode.worktrees.count
        }
        return 0
    }

    public func outlineView(_ outlineView: NSOutlineView, child index: Int, ofItem item: Any?) -> Any {
        if item == nil {
            return repoNodes[index]
        }
        if let repoNode = item as? SidebarRepoNode {
            return repoNode.worktrees[index]
        }
        return NSObject()
    }

    public func outlineView(_ outlineView: NSOutlineView, isItemExpandable item: Any) -> Bool {
        item is SidebarRepoNode
    }

    public func outlineView(_ outlineView: NSOutlineView, heightOfRowByItem item: Any) -> CGFloat {
        if item is SidebarRepoNode {
            return 26
        }
        return 52
    }

    public func outlineView(_ outlineView: NSOutlineView, viewFor tableColumn: NSTableColumn?, item: Any) -> NSView? {
        if let repoNode = item as? SidebarRepoNode {
            let id = NSUserInterfaceItemIdentifier("RepoCell")
            let cell = (outlineView.makeView(withIdentifier: id, owner: self) as? RepoSidebarCellView)
                ?? RepoSidebarCellView()
            cell.identifier = id
            cell.configure(repo: repoNode.repo) { [weak self] in
                self?.onCreateWorktree?(repoNode.repo)
            }
            return cell
        }

        if let wtNode = item as? SidebarWorktreeNode {
            let id = NSUserInterfaceItemIdentifier("WorktreeCell")
            let cell = (outlineView.makeView(withIdentifier: id, owner: self) as? WorktreeSidebarCellView)
                ?? WorktreeSidebarCellView()
            cell.identifier = id
            cell.configure(bundle: wtNode.bundle) { [weak self] bundle, anchor in
                self?.showProcessTreePopover(for: bundle, relativeTo: anchor)
            }
            return cell
        }
        return nil
    }

    public func outlineViewSelectionDidChange(_ notification: Notification) {
        if let bundle = selectedBundle() {
            onSelectWorktree?(bundle)
        }
    }
}

// MARK: - NSMenuDelegate（Worktree / Repo 右键菜单）

extension SidebarViewController: NSMenuDelegate {
    public func menuNeedsUpdate(_ menu: NSMenu) {
        menu.removeAllItems()
        let clickedRow = outlineView.clickedRow
        guard clickedRow >= 0, let item = outlineView.item(atRow: clickedRow) else {
            return
        }

        if let repoNode = item as? SidebarRepoNode {
            let createItem = NSMenuItem(title: "新建 Worktree...", action: #selector(menuCreateWorktree(_:)), keyEquivalent: "")
            createItem.target = self
            createItem.representedObject = repoNode.repo
            menu.addItem(createItem)

            let raceItem = NSMenuItem(title: "发起多模型赛马对比...", action: #selector(menuStartRace(_:)), keyEquivalent: "")
            raceItem.target = self
            raceItem.representedObject = repoNode.repo
            menu.addItem(raceItem)

            menu.addItem(.separator())

            let removeItem = NSMenuItem(title: "移除仓库", action: #selector(menuRemoveRepo(_:)), keyEquivalent: "")
            removeItem.target = self
            removeItem.representedObject = repoNode.repo
            menu.addItem(removeItem)
            return
        }

        if let wtNode = item as? SidebarWorktreeNode {
            let bundle = wtNode.bundle
            if let repo = repoNodes.first(where: { $0.repo.id == bundle.worktree.repoId })?.repo {
                let createItem = NSMenuItem(title: "新建 Worktree...", action: #selector(menuCreateWorktree(_:)), keyEquivalent: "")
                createItem.target = self
                createItem.representedObject = repo
                menu.addItem(createItem)
            }

            let spawnSubmenu = NSMenu()
            if !availableAgents.isEmpty {
                for agent in availableAgents {
                    let statusTag = agent.installed ? "已安装" : "未探测"
                    let customTag = agent.isCustom ? " · 预设" : ""
                    let title = "启动 \(agent.displayName) (\(statusTag)\(customTag))"
                    let subItem = NSMenuItem(title: title, action: #selector(menuSpawnDynamicAgent(_:)), keyEquivalent: "")
                    subItem.target = self
                    subItem.representedObject = SpawnAgentMenuPayload(bundle: bundle, agent: agent)
                    spawnSubmenu.addItem(subItem)
                }
            } else {
                for kind in AgentKind.allCases where kind != .custom {
                    let subItem = NSMenuItem(
                        title: "启动 \(kind.displayName)",
                        action: #selector(menuSpawnDynamicAgent(_:)),
                        keyEquivalent: ""
                    )
                    subItem.target = self
                    subItem.representedObject = SpawnAgentMenuPayload(
                        bundle: bundle,
                        agent: AvailableAgentInfo(
                            kind: kind,
                            id: kind.rawValue,
                            displayName: kind.displayName,
                            binary: kind.rawValue,
                            installed: kind == .shell
                        )
                    )
                    spawnSubmenu.addItem(subItem)
                }
            }
            let spawnRoot = NSMenuItem(title: "启动 Agent 会话", action: nil, keyEquivalent: "")
            spawnRoot.submenu = spawnSubmenu
            menu.addItem(spawnRoot)

            let raceItem = NSMenuItem(title: "发起多模型赛马对比...", action: #selector(menuStartRace(_:)), keyEquivalent: "")
            raceItem.target = self
            raceItem.representedObject = wtNode
            menu.addItem(raceItem)

            menu.addItem(.separator())

            if bundle.primarySession?.state == .suspended {
                let resumeItem = NSMenuItem(title: "唤醒恢复会话", action: #selector(menuResumeSession(_:)), keyEquivalent: "")
                resumeItem.target = self
                resumeItem.representedObject = bundle
                menu.addItem(resumeItem)
            } else if bundle.primarySession != nil {
                let suspendItem = NSMenuItem(title: "安全软休眠 (SIGSTOP)", action: #selector(menuSuspendSession(_:)), keyEquivalent: "")
                suspendItem.target = self
                suspendItem.representedObject = bundle
                menu.addItem(suspendItem)
            }

            let diffItem = NSMenuItem(title: "跳红笔 Diff 审阅", action: #selector(menuOpenDiffReview(_:)), keyEquivalent: "")
            diffItem.target = self
            diffItem.representedObject = bundle
            menu.addItem(diffItem)

            let checkpointItem = NSMenuItem(
                title: "创建当前分支时光快照（Checkpoint）",
                action: #selector(menuCreateCheckpoint(_:)),
                keyEquivalent: ""
            )
            checkpointItem.target = self
            checkpointItem.representedObject = bundle
            menu.addItem(checkpointItem)

            let syncItem = NSMenuItem(title: "同步基准分支（Rebase）", action: #selector(menuSyncWorktreeBase(_:)), keyEquivalent: "")
            syncItem.target = self
            syncItem.representedObject = bundle
            menu.addItem(syncItem)

            menu.addItem(.separator())

            let archiveItem = NSMenuItem(title: "归档并清理进程树 (PGID)", action: #selector(menuArchiveWorktree(_:)), keyEquivalent: "")
            archiveItem.target = self
            archiveItem.representedObject = bundle
            menu.addItem(archiveItem)
        }
    }
}

private extension NSColor {
    static var systemEmeraldColorCompat: NSColor {
        .systemGreen
    }
}
