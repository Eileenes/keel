// Keel 全局 Spotlight 风格 Personal Agent 浮动栏（Option+Space / ⇧⌘L）
// 基于居中毛玻璃 NSPanel + 自然语言输入 + Apple 原生语音输入 + Dry-Run 开关 + 急停 Dive (Esc)
// 实时呈现 Personal Bot 回复以及本轮调用的 Coding Workers / KeelDive 工具链步骤胶囊。

import AppKit
import Foundation
import KeelCore

/// 居中毛玻璃 Spotlight 风格全局 Personal Agent 浮动控制面板
@MainActor
public final class GlobalFloatingBarPanel: NSPanel {
    private let effectView = NSVisualEffectView()

    // 顶部控制条
    private let brandLogoView = NSImageView(image: KeelBrandIcon.tileImage(size: 18))
    private let titleBadge = NSTextField(labelWithString: "Keel Personal Agent")
    private let diveStatusPill = NSTextField(labelWithString: "Dive 就绪")
    private let dryRunSwitch = NSButton(checkboxWithTitle: "Dry-Run 预览", target: nil, action: nil)
    private let voiceButton = NSButton(title: "🎙 语音", target: nil, action: nil)
    private let abortDiveButton = NSButton(title: "⛔ 急停 Dive (Esc)", target: nil, action: nil)

    // 自然语言输入区
    private let promptField = NSTextField()
    private let sendButton = NSButton(title: "发送", target: nil, action: nil)
    private let spinner = NSProgressIndicator()

    // 工具链步骤胶囊与回复区
    private let noticeLabel = NSTextField(wrappingLabelWithString: "")
    private let toolsScrollView = NSScrollView()
    private let toolsStackView = NSStackView()
    private let replyScrollView = NSScrollView()
    private let replyTextView = NSTextView()
    private let footerHintLabel = NSTextField(
        labelWithString: "⌥Space 全局唤起   ·   ⏎ 发送指令   ·   🎙 Apple 原生语音   ·   ⛔ 急停 / Esc 关闭"
    )

    private let voiceController = VoiceInputController()
    private var isSending = false
    private var currentDiveStatus: DiveExecutorStatus?
    private var isDismissing = false

    /// 向 Daemon 发送自然语言指令的异步处理器（由 MainSplitViewController 注入）
    public var onSendPrompt: (@MainActor (String) async throws -> BotChatResult)?
    /// Dry-Run 安全开关切换回调
    public var onDryRunChanged: (@MainActor (Bool) -> Void)?
    /// 急停 KeelDive 回调
    public var onAbortDive: (@MainActor () -> Void)?

    public init() {
        super.init(
            contentRect: NSRect(x: 0, y: 0, width: 700, height: 420),
            styleMask: [.borderless, .fullSizeContentView],
            backing: .buffered,
            defer: false
        )
        configurePanel()
        setupUI()
        wireVoiceController()
    }

    public override var canBecomeKey: Bool { true }
    public override var canBecomeMain: Bool { false }

    /// 切换浮动栏显示与隐藏
    public func toggleVisibility() {
        if isVisible {
            dismissPanel()
        } else {
            presentCentered()
        }
    }

    /// 在当前活跃屏幕中央偏上位置唤起 Spotlight 浮动栏并聚焦输入框
    public func presentCentered() {
        guard !GlobalHotKeyManager.isHeadlessOrTestEnvironment() else { return }
        isDismissing = false
        positionAtActiveScreenCenter()
        makeKeyAndOrderFront(nil)
        NSApp?.activate(ignoringOtherApps: true)
        makeFirstResponder(promptField)
    }

    /// 关闭浮动栏并安全停止正在进行的语音识别
    public func dismissPanel() {
        guard !isDismissing else { return }
        isDismissing = true
        voiceController.stopListening()
        orderOut(nil)
        isDismissing = false
    }

    /// 同步最新的 KeelDive 执行端权限、急停与 Dry-Run 默认状态
    public func updateDiveStatus(_ status: DiveExecutorStatus) {
        currentDiveStatus = status
        dryRunSwitch.state = status.dryRunDefault ? .on : .off
        if status.isAborted {
            diveStatusPill.stringValue = " ⛔ Dive 已急停 "
            diveStatusPill.textColor = .systemRed
            diveStatusPill.layer?.backgroundColor = NSColor.systemRed.withAlphaComponent(0.18).cgColor
        } else if !status.accessibilityGranted {
            diveStatusPill.stringValue = " Dive 待授权辅助功能 "
            diveStatusPill.textColor = .systemOrange
            diveStatusPill.layer?.backgroundColor = NSColor.systemOrange.withAlphaComponent(0.16).cgColor
        } else {
            diveStatusPill.stringValue = status.dryRunDefault ? " ● Dive 就绪 (Dry-Run) " : " ● Dive 就绪 "
            diveStatusPill.textColor = .systemGreen
            diveStatusPill.layer?.backgroundColor = NSColor.systemGreen.withAlphaComponent(0.16).cgColor
        }
    }

    /// 同步更新 Dry-Run 开关状态
    public func setDryRunEnabled(_ enabled: Bool) {
        dryRunSwitch.state = enabled ? .on : .off
        if let st = currentDiveStatus {
            let updated = DiveExecutorStatus(
                connected: st.connected,
                clientId: st.clientId,
                accessibilityGranted: st.accessibilityGranted,
                screenRecordingGranted: st.screenRecordingGranted,
                dryRunDefault: enabled,
                isAborted: st.isAborted,
                privacyBlacklistCount: st.privacyBlacklistCount,
                recentActionsCount: st.recentActionsCount,
                updatedAt: st.updatedAt
            )
            updateDiveStatus(updated)
        }
    }

    /// 在面板中展示急停确认反馈
    public func showAbortFeedback(_ message: String) {
        noticeLabel.textColor = .systemRed
        noticeLabel.stringValue = message
        noticeLabel.isHidden = false
    }

    public override func cancelOperation(_ sender: Any?) {
        // 若 Dive 当前处于激活运行或急停操作语境，按 Esc 先急停再收起面板
        if currentDiveStatus?.isAborted == false {
            onAbortDive?()
        }
        dismissPanel()
    }

    // MARK: - 界面布局

    private func configurePanel() {
        isFloatingPanel = true
        level = .floating
        collectionBehavior = [.transient, .moveToActiveSpace, .ignoresCycle]
        isOpaque = false
        backgroundColor = .clear
        hasShadow = true
        hidesOnDeactivate = false
        isMovableByWindowBackground = true
        delegate = self
    }

    private func setupUI() {
        effectView.translatesAutoresizingMaskIntoConstraints = false
        effectView.material = .hudWindow
        effectView.blendingMode = .behindWindow
        effectView.state = .active
        effectView.wantsLayer = true
        effectView.layer?.cornerRadius = 14
        effectView.layer?.masksToBounds = true
        effectView.layer?.borderWidth = 1
        effectView.layer?.borderColor = NSColor.separatorColor.withAlphaComponent(0.55).cgColor

        // 顶部状态控制条
        brandLogoView.translatesAutoresizingMaskIntoConstraints = false
        brandLogoView.imageScaling = .scaleProportionallyUpOrDown

        titleBadge.translatesAutoresizingMaskIntoConstraints = false
        titleBadge.font = NSFont.systemFont(ofSize: 12.5, weight: .bold)

        diveStatusPill.translatesAutoresizingMaskIntoConstraints = false
        diveStatusPill.font = NSFont.systemFont(ofSize: 11, weight: .semibold)
        diveStatusPill.textColor = .systemGreen
        diveStatusPill.wantsLayer = true
        diveStatusPill.layer?.backgroundColor = NSColor.systemGreen.withAlphaComponent(0.16).cgColor
        diveStatusPill.layer?.cornerRadius = 6

        dryRunSwitch.translatesAutoresizingMaskIntoConstraints = false
        dryRunSwitch.controlSize = .small
        dryRunSwitch.font = NSFont.systemFont(ofSize: 11.5, weight: .medium)
        dryRunSwitch.state = .on
        dryRunSwitch.toolTip = "开启时 KeelDive 桌面操作仅展示坐标与视觉预览，不触发真实键鼠"
        dryRunSwitch.target = self
        dryRunSwitch.action = #selector(handleDryRunToggle)

        voiceButton.translatesAutoresizingMaskIntoConstraints = false
        voiceButton.bezelStyle = .rounded
        voiceButton.controlSize = .small
        voiceButton.font = NSFont.systemFont(ofSize: 11.5, weight: .medium)
        voiceButton.toolTip = "使用 Apple 原生中文语音识别输入指令（零第三方上传）"
        voiceButton.target = self
        voiceButton.action = #selector(handleVoiceClick)

        abortDiveButton.translatesAutoresizingMaskIntoConstraints = false
        abortDiveButton.bezelStyle = .rounded
        abortDiveButton.controlSize = .small
        abortDiveButton.contentTintColor = .systemRed
        abortDiveButton.font = NSFont.systemFont(ofSize: 11.5, weight: .semibold)
        abortDiveButton.toolTip = "立即中止 KeelDive 桌面接管并隐藏视觉叠加层 (Esc)"
        abortDiveButton.target = self
        abortDiveButton.action = #selector(handleAbortClick)

        // 自然语言输入框与发送按钮
        promptField.translatesAutoresizingMaskIntoConstraints = false
        promptField.placeholderString = "对 Personal Bot 下达指令（例：帮我看下当前屏幕状态并汇总当前内存和费用）..."
        promptField.font = NSFont.systemFont(ofSize: 14.5, weight: .regular)
        promptField.focusRingType = .none
        promptField.delegate = self

        sendButton.translatesAutoresizingMaskIntoConstraints = false
        sendButton.bezelStyle = .rounded
        sendButton.keyEquivalent = "\r"
        sendButton.target = self
        sendButton.action = #selector(handleSendClick)

        spinner.translatesAutoresizingMaskIntoConstraints = false
        spinner.style = .spinning
        spinner.controlSize = .small
        spinner.isDisplayedWhenStopped = false

        let topDivider = NSBox()
        topDivider.translatesAutoresizingMaskIntoConstraints = false
        topDivider.boxType = .separator

        noticeLabel.translatesAutoresizingMaskIntoConstraints = false
        noticeLabel.font = NSFont.systemFont(ofSize: 11.5, weight: .medium)
        noticeLabel.textColor = .secondaryLabelColor
        noticeLabel.isHidden = true

        // 工具链步骤胶囊横向滚动栏
        toolsStackView.translatesAutoresizingMaskIntoConstraints = false
        toolsStackView.orientation = .horizontal
        toolsStackView.alignment = .centerY
        toolsStackView.spacing = 6

        let toolsDocView = NSView(frame: NSRect(x: 0, y: 0, width: 660, height: 28))
        toolsDocView.translatesAutoresizingMaskIntoConstraints = false
        toolsDocView.addSubview(toolsStackView)
        NSLayoutConstraint.activate([
            toolsStackView.leadingAnchor.constraint(equalTo: toolsDocView.leadingAnchor),
            toolsStackView.trailingAnchor.constraint(equalTo: toolsDocView.trailingAnchor),
            toolsStackView.topAnchor.constraint(equalTo: toolsDocView.topAnchor),
            toolsStackView.bottomAnchor.constraint(equalTo: toolsDocView.bottomAnchor),
            toolsDocView.heightAnchor.constraint(equalToConstant: 28),
        ])

        toolsScrollView.translatesAutoresizingMaskIntoConstraints = false
        toolsScrollView.drawsBackground = false
        toolsScrollView.hasHorizontalScroller = true
        toolsScrollView.hasVerticalScroller = false
        toolsScrollView.autohidesScrollers = true
        toolsScrollView.documentView = toolsDocView
        toolsScrollView.isHidden = true

        // Personal Bot 实时回复文本区
        replyTextView.isEditable = false
        replyTextView.isSelectable = true
        replyTextView.drawsBackground = false
        replyTextView.font = NSFont.systemFont(ofSize: 13, weight: .regular)
        replyTextView.textColor = .labelColor
        replyTextView.textContainerInset = NSSize(width: 6, height: 8)
        replyTextView.string = "你好！我是 Keel Personal Bot。你可以同时让我协调 Coding Workers（仓库、内存、费用、冲突雷达、赛马）与 KeelDive 桌面执行臂（观测屏幕、Set-of-Mark 点击、打开网页）。"

        replyScrollView.translatesAutoresizingMaskIntoConstraints = false
        replyScrollView.drawsBackground = false
        replyScrollView.hasVerticalScroller = true
        replyScrollView.borderType = .noBorder
        replyScrollView.documentView = replyTextView

        let bottomDivider = NSBox()
        bottomDivider.translatesAutoresizingMaskIntoConstraints = false
        bottomDivider.boxType = .separator

        footerHintLabel.translatesAutoresizingMaskIntoConstraints = false
        footerHintLabel.font = NSFont.systemFont(ofSize: 11)
        footerHintLabel.textColor = .tertiaryLabelColor

        effectView.addSubview(brandLogoView)
        effectView.addSubview(titleBadge)
        effectView.addSubview(diveStatusPill)
        effectView.addSubview(dryRunSwitch)
        effectView.addSubview(voiceButton)
        effectView.addSubview(abortDiveButton)
        effectView.addSubview(promptField)
        effectView.addSubview(spinner)
        effectView.addSubview(sendButton)
        effectView.addSubview(topDivider)
        effectView.addSubview(noticeLabel)
        effectView.addSubview(toolsScrollView)
        effectView.addSubview(replyScrollView)
        effectView.addSubview(bottomDivider)
        effectView.addSubview(footerHintLabel)

        let container = NSView(frame: NSRect(x: 0, y: 0, width: 700, height: 420))
        container.addSubview(effectView)

        NSLayoutConstraint.activate([
            effectView.leadingAnchor.constraint(equalTo: container.leadingAnchor),
            effectView.trailingAnchor.constraint(equalTo: container.trailingAnchor),
            effectView.topAnchor.constraint(equalTo: container.topAnchor),
            effectView.bottomAnchor.constraint(equalTo: container.bottomAnchor),

            brandLogoView.leadingAnchor.constraint(equalTo: effectView.leadingAnchor, constant: 16),
            brandLogoView.topAnchor.constraint(equalTo: effectView.topAnchor, constant: 11),
            brandLogoView.widthAnchor.constraint(equalToConstant: 18),
            brandLogoView.heightAnchor.constraint(equalToConstant: 18),

            titleBadge.leadingAnchor.constraint(equalTo: brandLogoView.trailingAnchor, constant: 7),
            titleBadge.centerYAnchor.constraint(equalTo: brandLogoView.centerYAnchor),

            diveStatusPill.leadingAnchor.constraint(equalTo: titleBadge.trailingAnchor, constant: 8),
            diveStatusPill.centerYAnchor.constraint(equalTo: titleBadge.centerYAnchor),

            abortDiveButton.trailingAnchor.constraint(equalTo: effectView.trailingAnchor, constant: -16),
            abortDiveButton.centerYAnchor.constraint(equalTo: titleBadge.centerYAnchor),

            voiceButton.trailingAnchor.constraint(equalTo: abortDiveButton.leadingAnchor, constant: -8),
            voiceButton.centerYAnchor.constraint(equalTo: titleBadge.centerYAnchor),

            dryRunSwitch.trailingAnchor.constraint(equalTo: voiceButton.leadingAnchor, constant: -10),
            dryRunSwitch.centerYAnchor.constraint(equalTo: titleBadge.centerYAnchor),

            promptField.leadingAnchor.constraint(equalTo: effectView.leadingAnchor, constant: 16),
            promptField.topAnchor.constraint(equalTo: titleBadge.bottomAnchor, constant: 10),
            promptField.heightAnchor.constraint(equalToConstant: 30),

            spinner.leadingAnchor.constraint(equalTo: promptField.trailingAnchor, constant: 8),
            spinner.centerYAnchor.constraint(equalTo: promptField.centerYAnchor),

            sendButton.leadingAnchor.constraint(equalTo: spinner.trailingAnchor, constant: 6),
            sendButton.trailingAnchor.constraint(equalTo: effectView.trailingAnchor, constant: -16),
            sendButton.centerYAnchor.constraint(equalTo: promptField.centerYAnchor),
            sendButton.widthAnchor.constraint(equalToConstant: 64),

            topDivider.leadingAnchor.constraint(equalTo: effectView.leadingAnchor),
            topDivider.trailingAnchor.constraint(equalTo: effectView.trailingAnchor),
            topDivider.topAnchor.constraint(equalTo: promptField.bottomAnchor, constant: 10),

            noticeLabel.leadingAnchor.constraint(equalTo: effectView.leadingAnchor, constant: 16),
            noticeLabel.trailingAnchor.constraint(equalTo: effectView.trailingAnchor, constant: -16),
            noticeLabel.topAnchor.constraint(equalTo: topDivider.bottomAnchor, constant: 6),

            toolsScrollView.leadingAnchor.constraint(equalTo: effectView.leadingAnchor, constant: 16),
            toolsScrollView.trailingAnchor.constraint(equalTo: effectView.trailingAnchor, constant: -16),
            toolsScrollView.topAnchor.constraint(equalTo: noticeLabel.bottomAnchor, constant: 4),
            toolsScrollView.heightAnchor.constraint(equalToConstant: 30),

            replyScrollView.leadingAnchor.constraint(equalTo: effectView.leadingAnchor, constant: 12),
            replyScrollView.trailingAnchor.constraint(equalTo: effectView.trailingAnchor, constant: -12),
            replyScrollView.topAnchor.constraint(equalTo: toolsScrollView.bottomAnchor, constant: 4),
            replyScrollView.bottomAnchor.constraint(equalTo: bottomDivider.topAnchor, constant: -6),

            bottomDivider.leadingAnchor.constraint(equalTo: effectView.leadingAnchor),
            bottomDivider.trailingAnchor.constraint(equalTo: effectView.trailingAnchor),
            bottomDivider.bottomAnchor.constraint(equalTo: footerHintLabel.topAnchor, constant: -6),

            footerHintLabel.leadingAnchor.constraint(equalTo: effectView.leadingAnchor, constant: 16),
            footerHintLabel.trailingAnchor.constraint(equalTo: effectView.trailingAnchor, constant: -16),
            footerHintLabel.bottomAnchor.constraint(equalTo: effectView.bottomAnchor, constant: -8),
        ])

        self.contentView = container
    }

    private func wireVoiceController() {
        voiceController.onStateChanged = { [weak self] state in
            guard let self else { return }
            switch state {
            case .listening:
                self.voiceButton.title = "⏹ 停止语音"
                self.voiceButton.contentTintColor = .systemRed
            case .requestingPermission:
                self.voiceButton.title = "⏳ 授权中"
                self.voiceButton.contentTintColor = .systemOrange
            case .idle:
                self.voiceButton.title = "🎙 语音"
                self.voiceButton.contentTintColor = nil
            case .unavailable:
                self.voiceButton.title = "🎙 语音"
                self.voiceButton.contentTintColor = .secondaryLabelColor
            }
        }

        voiceController.onTranscriptUpdate = { [weak self] transcript, _ in
            guard let self else { return }
            self.promptField.stringValue = transcript
        }

        voiceController.onNoticeMessage = { [weak self] msg in
            guard let self else { return }
            self.noticeLabel.textColor = .secondaryLabelColor
            self.noticeLabel.stringValue = msg
            self.noticeLabel.isHidden = false
        }
    }

    private func positionAtActiveScreenCenter() {
        let screen = NSScreen.main ?? NSScreen.screens.first
        let visibleFrame = screen?.visibleFrame ?? NSRect(x: 0, y: 0, width: 1440, height: 900)
        let panelSize = frame.size
        let originX = visibleFrame.midX - panelSize.width / 2.0
        let originY = visibleFrame.midY - panelSize.height / 2.0 + min(80.0, visibleFrame.height * 0.08)
        setFrameOrigin(NSPoint(x: originX, y: max(visibleFrame.minY + 24, originY)))
    }

    private func submitPrompt() {
        let text = promptField.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty, !isSending else { return }

        voiceController.stopListening()
        guard let onSendPrompt else { return }

        isSending = true
        sendButton.isEnabled = false
        spinner.startAnimation(nil)
        noticeLabel.textColor = .secondaryLabelColor
        noticeLabel.stringValue = "Personal Bot 正在编排 Coding Workers 与 KeelDive 工具链..."
        noticeLabel.isHidden = false

        Task { @MainActor [weak self] in
            guard let self else { return }
            defer {
                self.isSending = false
                self.sendButton.isEnabled = true
                self.spinner.stopAnimation(nil)
            }
            do {
                let result = try await onSendPrompt(text)
                self.renderChatResult(result)
            } catch {
                self.noticeLabel.textColor = .systemRed
                self.noticeLabel.stringValue = "调度失败：\(error.localizedDescription)"
                self.noticeLabel.isHidden = false
            }
        }
    }

    private func renderChatResult(_ result: BotChatResult) {
        noticeLabel.textColor = .systemGreen
        noticeLabel.stringValue = "已完成调度（引擎：\(result.providerUsed) · 工具调用 \(result.toolCalls.count) 次）"
        noticeLabel.isHidden = false

        rebuildToolCapsules(result.toolCalls)
        replyTextView.string = result.assistantMessage.content
        replyTextView.scrollToBeginningOfDocument(nil)
    }

    private func rebuildToolCapsules(_ calls: [BotToolCallRecord]) {
        toolsStackView.arrangedSubviews.forEach {
            toolsStackView.removeArrangedSubview($0)
            $0.removeFromSuperview()
        }

        guard !calls.isEmpty else {
            toolsScrollView.isHidden = true
            return
        }

        toolsScrollView.isHidden = false
        for call in calls {
            let isDiveTool = call.toolName.hasPrefix("dive_")
            let armTag = isDiveTool ? "KeelDive" : "Coding"
            let icon = call.success ? "✓" : "✗"
            let pill = NSTextField(
                labelWithString: " \(icon) [\(armTag)] \(call.toolName) · \(call.durationMs)ms "
            )
            pill.font = NSFont.monospacedSystemFont(ofSize: 11, weight: .semibold)
            pill.wantsLayer = true
            pill.layer?.cornerRadius = 6
            if !call.success {
                pill.textColor = .systemRed
                pill.layer?.backgroundColor = NSColor.systemRed.withAlphaComponent(0.16).cgColor
            } else if isDiveTool {
                pill.textColor = .systemOrange
                pill.layer?.backgroundColor = NSColor.systemOrange.withAlphaComponent(0.16).cgColor
            } else {
                pill.textColor = .systemTeal
                pill.layer?.backgroundColor = NSColor.systemTeal.withAlphaComponent(0.16).cgColor
            }
            pill.toolTip = call.outputSummary
            pill.setContentHuggingPriority(.required, for: .horizontal)
            toolsStackView.addArrangedSubview(pill)
        }
    }

    // MARK: - 交互事件

    @objc private func handleDryRunToggle() {
        let enabled = dryRunSwitch.state == .on
        setDryRunEnabled(enabled)
        onDryRunChanged?(enabled)
    }

    @objc private func handleVoiceClick() {
        voiceController.toggleListening()
    }

    @objc private func handleAbortClick() {
        onAbortDive?()
        showAbortFeedback("⛔ 已触发 KeelDive 急停，所有桌面动作已立即停止。")
    }

    @objc private func handleSendClick() {
        submitPrompt()
    }
}

// MARK: - NSWindowDelegate & NSTextFieldDelegate

extension GlobalFloatingBarPanel: NSWindowDelegate {
    public func windowDidResignKey(_ notification: Notification) {
        // 当不处于语音识别或审批弹窗期间，失焦自动收起浮动栏
        if !isSending && voiceController.state != .listening {
            dismissPanel()
        }
    }
}

extension GlobalFloatingBarPanel: NSTextFieldDelegate {
    public func control(
        _ control: NSControl,
        textView: NSTextView,
        doCommandBy commandSelector: Selector
    ) -> Bool {
        if commandSelector == #selector(NSResponder.insertNewline(_:)) {
            if textView.hasMarkedText() {
                return false
            }
            submitPrompt()
            return true
        }
        if commandSelector == #selector(NSResponder.cancelOperation(_:)) {
            cancelOperation(nil)
            return true
        }
        return false
    }
}
