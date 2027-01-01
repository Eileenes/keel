// Ghostty (libghostty-spm) 纯流式终端适配器
// 严格使用 InMemoryTerminalSession 绑定 UDS 0x02/0x03/0x04 帧，绝对不 spawn 本地 shell。

import AppKit
import Foundation
import GhosttyTerminal

/// Keel 全局共享 Ghostty TerminalController（统一字体、光标与自适应深浅主题）
@MainActor
enum KeelGhosttyController {
    static let shared: TerminalController = {
        TerminalController(theme: .default) { builder in
            builder.withCursorStyle(.block)
            builder.withCursorStyleBlink(true)
            builder.withFontSize(13.5)
            builder.withWindowPaddingX(10)
            builder.withWindowPaddingY(8)
        }
    }()
}

/// Ghostty 终端表面适配器
@MainActor
public final class GhosttySurfaceAdapter: NSView, TerminalSurfaceView {
    public var view: NSView { self }
    public var onInputBytes: (@MainActor (Data) -> Void)?
    public var onResize: (@MainActor (_ cols: UInt16, _ rows: UInt16) -> Void)?
    public var onTitleChange: (@MainActor (String) -> Void)?

    private let terminalView: TerminalView
    private var session: InMemoryTerminalSession!
    private var lastGridSize: (cols: UInt16, rows: UInt16)?

    public override init(frame frameRect: NSRect) {
        self.terminalView = TerminalView(frame: frameRect)
        super.init(frame: frameRect)
        setup()
    }

    @available(*, unavailable)
    public required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    private func setup() {
        wantsLayer = true

        // 构造纯内存流式会话，禁止 Ghostty 自行 fork 本地进程
        session = InMemoryTerminalSession(
            write: { [weak self] data in
                Task { @MainActor [weak self] in
                    self?.onInputBytes?(data)
                }
            },
            resize: { [weak self] viewport in
                Task { @MainActor [weak self] in
                    guard let self else { return }
                    let cols = viewport.columns
                    let rows = viewport.rows
                    guard cols > 0, rows > 0 else { return }
                    self.lastGridSize = (cols, rows)
                    self.onResize?(cols, rows)
                }
            },
            suppressesPixelOnlyResizes: true
        )

        terminalView.translatesAutoresizingMaskIntoConstraints = false
        terminalView.controller = KeelGhosttyController.shared
        terminalView.configuration = TerminalSurfaceOptions(backend: .inMemory(session))
        terminalView.delegate = self

        addSubview(terminalView)
        NSLayoutConstraint.activate([
            terminalView.leadingAnchor.constraint(equalTo: leadingAnchor),
            terminalView.trailingAnchor.constraint(equalTo: trailingAnchor),
            terminalView.topAnchor.constraint(equalTo: topAnchor),
            terminalView.bottomAnchor.constraint(equalTo: bottomAnchor),
        ])
    }

    public override func layout() {
        super.layout()
        terminalView.fitToSize()
    }

    public func feedOutputBytes(_ data: Data) {
        guard !data.isEmpty else { return }
        session.receive(data)
    }

    public func feedReplayBytes(_ data: Data) {
        guard !data.isEmpty else { return }
        // 使用 receiveReplay 写入重连环形缓冲历史，自动抑制 DA/DSR 等终端查询应答避免污染远端 PTY
        session.receiveReplay(data)
    }

    public func resetTerminal() {
        session.discardPendingOutput()
        // 发送 RIS (Reset to Initial State) 控制序列清空屏幕并重置终端状态
        session.receive(Data("\u{1b}c".utf8))
    }

    public func focusTerminal() {
        window?.makeFirstResponder(terminalView)
    }

    public func layoutTerminal() {
        terminalView.fitToSize()
        if let size = lastGridSize {
            onResize?(size.cols, size.rows)
        }
    }
}

extension GhosttySurfaceAdapter: TerminalSurfaceTitleDelegate {
    public func terminalDidChangeTitle(_ title: String) {
        onTitleChange?(title)
    }
}
