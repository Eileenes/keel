// SwiftTerm 降级纯流式终端适配器
// 通过环境变量 KEEL_TERMINAL_BACKEND=swiftterm 启用；严格仅使用 SwiftTerm.TerminalView 字节喂入模式，不启动本地进程。

import AppKit
import Foundation
import SwiftTerm

/// SwiftTerm 高可靠降级终端适配器
@MainActor
public final class SwiftTermSurfaceAdapter: NSView, TerminalSurfaceView {
    public var view: NSView { self }
    public var onInputBytes: (@MainActor (Data) -> Void)?
    public var onResize: (@MainActor (_ cols: UInt16, _ rows: UInt16) -> Void)?
    public var onTitleChange: (@MainActor (String) -> Void)?

    private let terminalView: TerminalView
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
        terminalView.translatesAutoresizingMaskIntoConstraints = false
        terminalView.font = NSFont.monospacedSystemFont(ofSize: 13, weight: .regular)
        terminalView.nativeBackgroundColor = NSColor(calibratedRed: 0.13, green: 0.13, blue: 0.14, alpha: 1.0)
        terminalView.nativeForegroundColor = NSColor(calibratedRed: 0.85, green: 0.86, blue: 0.88, alpha: 1.0)
        terminalView.terminalDelegate = self

        addSubview(terminalView)
        NSLayoutConstraint.activate([
            terminalView.leadingAnchor.constraint(equalTo: leadingAnchor),
            terminalView.trailingAnchor.constraint(equalTo: trailingAnchor),
            terminalView.topAnchor.constraint(equalTo: topAnchor),
            terminalView.bottomAnchor.constraint(equalTo: bottomAnchor),
        ])
    }

    public func feedOutputBytes(_ data: Data) {
        guard !data.isEmpty else { return }
        let bytes = [UInt8](data)
        terminalView.feed(byteArray: bytes[...])
    }

    public func feedReplayBytes(_ data: Data) {
        guard !data.isEmpty else { return }
        terminalView.resetToInitialState()
        let bytes = [UInt8](data)
        terminalView.feed(byteArray: bytes[...])
    }

    public func resetTerminal() {
        terminalView.resetToInitialState()
    }

    public func focusTerminal() {
        window?.makeFirstResponder(terminalView)
    }

    public func layoutTerminal() {
        terminalView.needsLayout = true
        terminalView.layoutSubtreeIfNeeded()
        if let size = lastGridSize {
            onResize?(size.cols, size.rows)
        }
    }
}

extension SwiftTermSurfaceAdapter: TerminalViewDelegate {
    public func sizeChanged(source: TerminalView, newCols: Int, newRows: Int) {
        let cols = UInt16(clamping: max(1, newCols))
        let rows = UInt16(clamping: max(1, newRows))
        lastGridSize = (cols, rows)
        onResize?(cols, rows)
    }

    public func setTerminalTitle(source: TerminalView, title: String) {
        onTitleChange?(title)
    }

    public func hostCurrentDirectoryUpdate(source: TerminalView, directory: String?) {
        // 远端 PTY 工作目录提示由 Daemon 状态管理，此处无需额外处理
    }

    public func send(source: TerminalView, data: ArraySlice<UInt8>) {
        guard !data.isEmpty else { return }
        onInputBytes?(Data(data))
    }

    public func scrolled(source: TerminalView, position: Double) {
        // 滚动位置由 SwiftTerm 内部维护
    }

    public func rangeChanged(source: TerminalView, startY: Int, endY: Int) {
        // 无需额外处理
    }
}
