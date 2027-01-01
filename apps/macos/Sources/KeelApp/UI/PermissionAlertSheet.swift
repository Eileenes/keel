// Agent 工具调用原生快捷审批 Sheet
// 收到 event.permission_requested 推送时弹出，展示工具名、操作描述与命令预览，提供「允许一次」「始终允许」「拒绝」。

import AppKit
import Foundation
import KeelCore

/// 原生权限审批弹窗控制器
@MainActor
public final class PermissionAlertSheetController: NSViewController {
    private let request: PermissionRequest
    private let onDecision: @MainActor (PermissionDecision) -> Void

    public init(
        request: PermissionRequest,
        onDecision: @escaping @MainActor (PermissionDecision) -> Void
    ) {
        self.request = request
        self.onDecision = onDecision
        super.init(nibName: nil, bundle: nil)
    }

    @available(*, unavailable)
    public required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    public override func loadView() {
        let root = NSView(frame: NSRect(x: 0, y: 0, width: 520, height: 280))

        // 顶部图标与标题
        let iconView = NSImageView()
        iconView.translatesAutoresizingMaskIntoConstraints = false
        iconView.image = NSImage(
            systemSymbolName: "exclamationmark.shield.fill",
            accessibilityDescription: "权限审批"
        )
        iconView.contentTintColor = .systemOrange
        iconView.symbolConfiguration = NSImage.SymbolConfiguration(pointSize: 28, weight: .semibold)

        let titleLabel = NSTextField(labelWithString: "Agent 请求工具执行权限")
        titleLabel.translatesAutoresizingMaskIntoConstraints = false
        titleLabel.font = NSFont.systemFont(ofSize: 15, weight: .semibold)

        let toolBadge = NSTextField(labelWithString: " 工具: \(request.toolName) ")
        toolBadge.translatesAutoresizingMaskIntoConstraints = false
        toolBadge.font = NSFont.monospacedSystemFont(ofSize: 11.5, weight: .medium)
        toolBadge.textColor = .systemOrange
        toolBadge.wantsLayer = true
        toolBadge.layer?.backgroundColor = NSColor.systemOrange.withAlphaComponent(0.14).cgColor
        toolBadge.layer?.cornerRadius = 5

        let metaLabel = NSTextField(
            labelWithString: "Worktree: \(request.worktreeId)   会话: \(request.sessionId)"
        )
        metaLabel.translatesAutoresizingMaskIntoConstraints = false
        metaLabel.font = NSFont.systemFont(ofSize: 11.5)
        metaLabel.textColor = .secondaryLabelColor

        let descLabel = NSTextField(wrappingLabelWithString: request.description)
        descLabel.translatesAutoresizingMaskIntoConstraints = false
        descLabel.font = NSFont.systemFont(ofSize: 13)
        descLabel.textColor = .labelColor

        // 命令预览区
        let scrollView = NSScrollView()
        scrollView.translatesAutoresizingMaskIntoConstraints = false
        scrollView.hasVerticalScroller = true
        scrollView.borderType = .bezelBorder

        let previewTextView = NSTextView()
        previewTextView.isEditable = false
        previewTextView.isSelectable = true
        previewTextView.font = NSFont.monospacedSystemFont(ofSize: 12, weight: .regular)
        previewTextView.backgroundColor = NSColor.textBackgroundColor
        previewTextView.textColor = NSColor.labelColor
        previewTextView.string = request.commandPreview ?? "（无附加命令预览）"
        scrollView.documentView = previewTextView

        // 底部按钮行
        let denyBtn = NSButton(title: "拒绝", target: self, action: #selector(handleDeny))
        denyBtn.translatesAutoresizingMaskIntoConstraints = false
        denyBtn.keyEquivalent = "\u{1b}"

        let allowAlwaysBtn = NSButton(title: "始终允许", target: self, action: #selector(handleAllowAlways))
        allowAlwaysBtn.translatesAutoresizingMaskIntoConstraints = false

        let allowOnceBtn = NSButton(title: "允许一次", target: self, action: #selector(handleAllowOnce))
        allowOnceBtn.translatesAutoresizingMaskIntoConstraints = false
        allowOnceBtn.bezelStyle = .rounded
        allowOnceBtn.keyEquivalent = "\r"

        root.addSubview(iconView)
        root.addSubview(titleLabel)
        root.addSubview(toolBadge)
        root.addSubview(metaLabel)
        root.addSubview(descLabel)
        root.addSubview(scrollView)
        root.addSubview(denyBtn)
        root.addSubview(allowAlwaysBtn)
        root.addSubview(allowOnceBtn)

        NSLayoutConstraint.activate([
            iconView.leadingAnchor.constraint(equalTo: root.leadingAnchor, constant: 20),
            iconView.topAnchor.constraint(equalTo: root.topAnchor, constant: 20),
            iconView.widthAnchor.constraint(equalToConstant: 34),
            iconView.heightAnchor.constraint(equalToConstant: 34),

            titleLabel.leadingAnchor.constraint(equalTo: iconView.trailingAnchor, constant: 12),
            titleLabel.topAnchor.constraint(equalTo: iconView.topAnchor),

            toolBadge.leadingAnchor.constraint(equalTo: titleLabel.trailingAnchor, constant: 10),
            toolBadge.centerYAnchor.constraint(equalTo: titleLabel.centerYAnchor),

            metaLabel.leadingAnchor.constraint(equalTo: titleLabel.leadingAnchor),
            metaLabel.topAnchor.constraint(equalTo: titleLabel.bottomAnchor, constant: 3),

            descLabel.leadingAnchor.constraint(equalTo: root.leadingAnchor, constant: 20),
            descLabel.trailingAnchor.constraint(equalTo: root.trailingAnchor, constant: -20),
            descLabel.topAnchor.constraint(equalTo: iconView.bottomAnchor, constant: 14),

            scrollView.leadingAnchor.constraint(equalTo: root.leadingAnchor, constant: 20),
            scrollView.trailingAnchor.constraint(equalTo: root.trailingAnchor, constant: -20),
            scrollView.topAnchor.constraint(equalTo: descLabel.bottomAnchor, constant: 12),
            scrollView.heightAnchor.constraint(greaterThanOrEqualToConstant: 96),

            denyBtn.leadingAnchor.constraint(equalTo: root.leadingAnchor, constant: 20),
            denyBtn.topAnchor.constraint(equalTo: scrollView.bottomAnchor, constant: 16),
            denyBtn.bottomAnchor.constraint(equalTo: root.bottomAnchor, constant: -18),

            allowOnceBtn.trailingAnchor.constraint(equalTo: root.trailingAnchor, constant: -20),
            allowOnceBtn.centerYAnchor.constraint(equalTo: denyBtn.centerYAnchor),

            allowAlwaysBtn.trailingAnchor.constraint(equalTo: allowOnceBtn.leadingAnchor, constant: -10),
            allowAlwaysBtn.centerYAnchor.constraint(equalTo: denyBtn.centerYAnchor),
        ])

        self.view = root
    }

    @objc private func handleAllowOnce() {
        closeAndFinish(with: .allowOnce)
    }

    @objc private func handleAllowAlways() {
        closeAndFinish(with: .allowAlways)
    }

    @objc private func handleDeny() {
        closeAndFinish(with: .deny)
    }

    private func closeAndFinish(with decision: PermissionDecision) {
        if let sheetWindow = view.window, let parent = sheetWindow.sheetParent {
            parent.endSheet(sheetWindow)
        } else {
            dismiss(nil)
        }
        onDecision(decision)
    }
}
