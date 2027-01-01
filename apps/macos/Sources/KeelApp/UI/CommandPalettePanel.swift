// Keel 原生毛玻璃 Cmd+K 命令面板
// 基于 NSPanel + NSVisualEffectView + NSSearchField + NSTableView，支持键盘上下选择、Enter 执行与 Esc/失焦关闭

import AppKit
import Foundation
import KeelCore

// MARK: - 命令面板行视图

@MainActor
private final class CommandPaletteCellView: NSTableCellView {
    private let categoryBadge = NSTextField(labelWithString: "")
    private let titleLabel = NSTextField(labelWithString: "")
    private let subtitleLabel = NSTextField(labelWithString: "")
    private let shortcutLabel = NSTextField(labelWithString: "")

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        setupViews()
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    private func setupViews() {
        categoryBadge.translatesAutoresizingMaskIntoConstraints = false
        categoryBadge.font = NSFont.systemFont(ofSize: 10, weight: .semibold)
        categoryBadge.textColor = .secondaryLabelColor
        categoryBadge.wantsLayer = true
        categoryBadge.layer?.backgroundColor = NSColor.controlAccentColor.withAlphaComponent(0.14).cgColor
        categoryBadge.layer?.cornerRadius = 4
        categoryBadge.setContentHuggingPriority(.required, for: .horizontal)
        categoryBadge.setContentCompressionResistancePriority(.required, for: .horizontal)

        titleLabel.translatesAutoresizingMaskIntoConstraints = false
        titleLabel.font = NSFont.systemFont(ofSize: 13, weight: .medium)
        titleLabel.lineBreakMode = .byTruncatingTail

        subtitleLabel.translatesAutoresizingMaskIntoConstraints = false
        subtitleLabel.font = NSFont.systemFont(ofSize: 11, weight: .regular)
        subtitleLabel.textColor = .secondaryLabelColor
        subtitleLabel.lineBreakMode = .byTruncatingMiddle

        shortcutLabel.translatesAutoresizingMaskIntoConstraints = false
        shortcutLabel.font = NSFont.monospacedSystemFont(ofSize: 11, weight: .medium)
        shortcutLabel.textColor = .tertiaryLabelColor
        shortcutLabel.alignment = .right
        shortcutLabel.wantsLayer = true
        shortcutLabel.layer?.backgroundColor = NSColor.separatorColor.withAlphaComponent(0.18).cgColor
        shortcutLabel.layer?.cornerRadius = 4
        shortcutLabel.setContentHuggingPriority(.required, for: .horizontal)
        shortcutLabel.setContentCompressionResistancePriority(.required, for: .horizontal)

        addSubview(categoryBadge)
        addSubview(titleLabel)
        addSubview(subtitleLabel)
        addSubview(shortcutLabel)

        NSLayoutConstraint.activate([
            categoryBadge.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 10),
            categoryBadge.topAnchor.constraint(equalTo: topAnchor, constant: 8),

            titleLabel.leadingAnchor.constraint(equalTo: categoryBadge.trailingAnchor, constant: 8),
            titleLabel.centerYAnchor.constraint(equalTo: categoryBadge.centerYAnchor),
            titleLabel.trailingAnchor.constraint(lessThanOrEqualTo: shortcutLabel.leadingAnchor, constant: -8),

            subtitleLabel.leadingAnchor.constraint(equalTo: titleLabel.leadingAnchor),
            subtitleLabel.trailingAnchor.constraint(lessThanOrEqualTo: shortcutLabel.leadingAnchor, constant: -8),
            subtitleLabel.topAnchor.constraint(equalTo: titleLabel.bottomAnchor, constant: 2),
            subtitleLabel.bottomAnchor.constraint(equalTo: bottomAnchor, constant: -6),

            shortcutLabel.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -10),
            shortcutLabel.centerYAnchor.constraint(equalTo: centerYAnchor),
        ])
    }

    func configure(entry: CommandPaletteEntry) {
        categoryBadge.stringValue = " \(entry.category) "
        titleLabel.stringValue = entry.title
        subtitleLabel.stringValue = entry.subtitle
        if let hint = entry.shortcutHint, !hint.isEmpty {
            shortcutLabel.stringValue = " \(hint) "
            shortcutLabel.isHidden = false
        } else {
            shortcutLabel.stringValue = ""
            shortcutLabel.isHidden = true
        }
    }
}

// MARK: - 原生毛玻璃浮动命令面板

@MainActor
public final class CommandPalettePanel: NSPanel {
    private let effectView = NSVisualEffectView()
    private let searchField = NSSearchField()
    private let scrollView = NSScrollView()
    private let tableView = NSTableView()
    private let emptyHintLabel = NSTextField(labelWithString: "未找到匹配的命令或工作区")
    private let footerHintLabel = NSTextField(labelWithString: "↑↓ 选择   ·   ⏎ 执行   ·   Esc 关闭")

    private var allEntries: [CommandPaletteEntry] = []
    private var filteredEntries: [CommandPaletteEntry] = []
    private var onSelectCallback: (@MainActor (String) -> Void)?
    private var isDismissing = false

    public init() {
        super.init(
            contentRect: NSRect(x: 0, y: 0, width: 620, height: 400),
            styleMask: [.borderless, .fullSizeContentView],
            backing: .buffered,
            defer: false
        )
        configurePanel()
        setupUI()
    }

    public override var canBecomeKey: Bool { true }
    public override var canBecomeMain: Bool { false }

    /// 展示命令面板并填充最新候选条目
    public func present(
        in parentWindow: NSWindow?,
        entries: [CommandPaletteEntry],
        onSelect: @escaping @MainActor (String) -> Void
    ) {
        self.allEntries = entries
        self.onSelectCallback = onSelect
        self.isDismissing = false

        searchField.stringValue = ""
        applyFilter(query: "")

        positionPanel(relativeTo: parentWindow)
        makeKeyAndOrderFront(nil)
        NSApp?.activate(ignoringOtherApps: true)
        makeFirstResponder(searchField)
    }

    /// 关闭命令面板并清理瞬态回调
    public func dismiss() {
        guard !isDismissing else { return }
        isDismissing = true
        orderOut(nil)
        onSelectCallback = nil
        isDismissing = false
    }

    public override func cancelOperation(_ sender: Any?) {
        dismiss()
    }

    private func configurePanel() {
        isFloatingPanel = true
        level = .floating
        collectionBehavior = [.transient, .moveToActiveSpace, .ignoresCycle]
        isOpaque = false
        backgroundColor = .clear
        hasShadow = true
        hidesOnDeactivate = false
        isMovableByWindowBackground = false
        delegate = self
    }

    private func setupUI() {
        effectView.translatesAutoresizingMaskIntoConstraints = false
        effectView.material = .hudWindow
        effectView.blendingMode = .behindWindow
        effectView.state = .active
        effectView.wantsLayer = true
        effectView.layer?.cornerRadius = 12
        effectView.layer?.masksToBounds = true
        effectView.layer?.borderWidth = 1
        effectView.layer?.borderColor = NSColor.separatorColor.withAlphaComponent(0.55).cgColor

        searchField.translatesAutoresizingMaskIntoConstraints = false
        searchField.placeholderString = "输入命令、分支名、Worktree 或视图关键词..."
        searchField.font = NSFont.systemFont(ofSize: 15, weight: .regular)
        searchField.focusRingType = .none
        searchField.sendsSearchStringImmediately = true
        searchField.delegate = self

        let topDivider = NSBox()
        topDivider.translatesAutoresizingMaskIntoConstraints = false
        topDivider.boxType = .separator

        let column = NSTableColumn(identifier: NSUserInterfaceItemIdentifier("CommandPaletteColumn"))
        column.title = "命令"
        tableView.addTableColumn(column)
        tableView.headerView = nil
        tableView.rowHeight = 48
        tableView.intercellSpacing = NSSize(width: 0, height: 2)
        tableView.backgroundColor = .clear
        tableView.selectionHighlightStyle = .regular
        tableView.style = .inset
        tableView.dataSource = self
        tableView.delegate = self
        tableView.target = self
        tableView.doubleAction = #selector(handleTableDoubleClick)

        scrollView.translatesAutoresizingMaskIntoConstraints = false
        scrollView.drawsBackground = false
        scrollView.hasVerticalScroller = true
        scrollView.documentView = tableView

        emptyHintLabel.translatesAutoresizingMaskIntoConstraints = false
        emptyHintLabel.font = NSFont.systemFont(ofSize: 13)
        emptyHintLabel.textColor = .tertiaryLabelColor
        emptyHintLabel.alignment = .center
        emptyHintLabel.isHidden = true

        let bottomDivider = NSBox()
        bottomDivider.translatesAutoresizingMaskIntoConstraints = false
        bottomDivider.boxType = .separator

        footerHintLabel.translatesAutoresizingMaskIntoConstraints = false
        footerHintLabel.font = NSFont.systemFont(ofSize: 11)
        footerHintLabel.textColor = .tertiaryLabelColor

        effectView.addSubview(searchField)
        effectView.addSubview(topDivider)
        effectView.addSubview(scrollView)
        effectView.addSubview(emptyHintLabel)
        effectView.addSubview(bottomDivider)
        effectView.addSubview(footerHintLabel)

        let container = NSView(frame: NSRect(x: 0, y: 0, width: 620, height: 400))
        container.addSubview(effectView)
        NSLayoutConstraint.activate([
            effectView.leadingAnchor.constraint(equalTo: container.leadingAnchor),
            effectView.trailingAnchor.constraint(equalTo: container.trailingAnchor),
            effectView.topAnchor.constraint(equalTo: container.topAnchor),
            effectView.bottomAnchor.constraint(equalTo: container.bottomAnchor),

            searchField.leadingAnchor.constraint(equalTo: effectView.leadingAnchor, constant: 14),
            searchField.trailingAnchor.constraint(equalTo: effectView.trailingAnchor, constant: -14),
            searchField.topAnchor.constraint(equalTo: effectView.topAnchor, constant: 12),
            searchField.heightAnchor.constraint(equalToConstant: 32),

            topDivider.leadingAnchor.constraint(equalTo: effectView.leadingAnchor),
            topDivider.trailingAnchor.constraint(equalTo: effectView.trailingAnchor),
            topDivider.topAnchor.constraint(equalTo: searchField.bottomAnchor, constant: 10),

            scrollView.leadingAnchor.constraint(equalTo: effectView.leadingAnchor, constant: 4),
            scrollView.trailingAnchor.constraint(equalTo: effectView.trailingAnchor, constant: -4),
            scrollView.topAnchor.constraint(equalTo: topDivider.bottomAnchor, constant: 4),
            scrollView.bottomAnchor.constraint(equalTo: bottomDivider.topAnchor, constant: -4),

            emptyHintLabel.centerXAnchor.constraint(equalTo: scrollView.centerXAnchor),
            emptyHintLabel.centerYAnchor.constraint(equalTo: scrollView.centerYAnchor),

            bottomDivider.leadingAnchor.constraint(equalTo: effectView.leadingAnchor),
            bottomDivider.trailingAnchor.constraint(equalTo: effectView.trailingAnchor),
            bottomDivider.bottomAnchor.constraint(equalTo: footerHintLabel.topAnchor, constant: -6),

            footerHintLabel.leadingAnchor.constraint(equalTo: effectView.leadingAnchor, constant: 14),
            footerHintLabel.trailingAnchor.constraint(equalTo: effectView.trailingAnchor, constant: -14),
            footerHintLabel.bottomAnchor.constraint(equalTo: effectView.bottomAnchor, constant: -7),
        ])

        self.contentView = container
    }

    private func positionPanel(relativeTo parentWindow: NSWindow?) {
        let panelSize = frame.size
        if let parentWindow {
            let parentFrame = parentWindow.frame
            let originX = parentFrame.midX - panelSize.width / 2.0
            let originY = parentFrame.maxY - panelSize.height - min(90.0, parentFrame.height * 0.14)
            setFrameOrigin(NSPoint(x: originX, y: max(parentFrame.minY + 20, originY)))
        } else if let screenFrame = NSScreen.main?.visibleFrame {
            let originX = screenFrame.midX - panelSize.width / 2.0
            let originY = screenFrame.midY - panelSize.height / 2.0 + 80
            setFrameOrigin(NSPoint(x: originX, y: originY))
        }
    }

    private func applyFilter(query: String) {
        filteredEntries = CommandPaletteMatcher.filter(allEntries, query: query)
        tableView.reloadData()
        emptyHintLabel.isHidden = !filteredEntries.isEmpty

        if !filteredEntries.isEmpty {
            tableView.selectRowIndexes(IndexSet(integer: 0), byExtendingSelection: false)
            tableView.scrollRowToVisible(0)
        }
    }

    private func moveSelection(delta: Int) {
        guard !filteredEntries.isEmpty else { return }
        let current = tableView.selectedRow
        let count = filteredEntries.count
        let nextIndex: Int
        if current < 0 {
            nextIndex = delta >= 0 ? 0 : count - 1
        } else {
            nextIndex = (current + delta + count) % count
        }
        tableView.selectRowIndexes(IndexSet(integer: nextIndex), byExtendingSelection: false)
        tableView.scrollRowToVisible(nextIndex)
    }

    private func executeSelectedEntry() {
        let row = tableView.selectedRow
        let targetIndex = row >= 0 ? row : 0
        guard filteredEntries.indices.contains(targetIndex) else { return }
        let entry = filteredEntries[targetIndex]
        let callback = onSelectCallback
        dismiss()
        callback?(entry.id)
    }

    @objc private func handleTableDoubleClick() {
        executeSelectedEntry()
    }
}

// MARK: - NSWindowDelegate & NSSearchFieldDelegate

extension CommandPalettePanel: NSWindowDelegate {
    public func windowDidResignKey(_ notification: Notification) {
        // 失焦即自动关闭浮动面板
        dismiss()
    }
}

extension CommandPalettePanel: NSSearchFieldDelegate {
    public func controlTextDidChange(_ obj: Notification) {
        applyFilter(query: searchField.stringValue)
    }

    public func control(
        _ control: NSControl,
        textView: NSTextView,
        doCommandBy commandSelector: Selector
    ) -> Bool {
        if commandSelector == #selector(NSResponder.moveUp(_:)) {
            moveSelection(delta: -1)
            return true
        }
        if commandSelector == #selector(NSResponder.moveDown(_:)) {
            moveSelection(delta: 1)
            return true
        }
        if commandSelector == #selector(NSResponder.insertNewline(_:)) {
            // 若中文输入法正处于组词态，优先交还给输入法上屏
            if textView.hasMarkedText() {
                return false
            }
            executeSelectedEntry()
            return true
        }
        if commandSelector == #selector(NSResponder.cancelOperation(_:)) {
            dismiss()
            return true
        }
        return false
    }
}

// MARK: - NSTableViewDataSource & NSTableViewDelegate

extension CommandPalettePanel: NSTableViewDataSource, NSTableViewDelegate {
    public func numberOfRows(in tableView: NSTableView) -> Int {
        filteredEntries.count
    }

    public func tableView(_ tableView: NSTableView, viewFor tableColumn: NSTableColumn?, row: Int) -> NSView? {
        guard filteredEntries.indices.contains(row) else { return nil }
        let id = NSUserInterfaceItemIdentifier("CommandPaletteCell")
        let cell = (tableView.makeView(withIdentifier: id, owner: self) as? CommandPaletteCellView)
            ?? CommandPaletteCellView()
        cell.identifier = id
        cell.configure(entry: filteredEntries[row])
        return cell
    }
}
