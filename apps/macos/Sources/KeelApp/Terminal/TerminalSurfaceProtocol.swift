// 统一终端视图抽象协议与后端工厂
// 默认使用 Ghostty (libghostty-spm) GPU 加速纯流式渲染；
// 可通过环境变量 KEEL_TERMINAL_BACKEND=swiftterm 无缝切换至 SwiftTerm 降级适配器。

import AppKit
import Foundation

/// 原生终端视图统一协议（纯字节流模式，严禁在本地终端内直接 spawn shell）
@MainActor
public protocol TerminalSurfaceView: AnyObject {
    /// 承载渲染的 AppKit 视图
    var view: NSView { get }
    /// 用户键盘输入或粘贴产生的原始字节回调（透传至 UDS `0x03 PtyInput`）
    var onInputBytes: (@MainActor (Data) -> Void)? { get set }
    /// 终端网格尺寸变化回调（透传至 UDS `0x04 PtyResize`）
    var onResize: (@MainActor (_ cols: UInt16, _ rows: UInt16) -> Void)? { get set }
    /// 终端标题更新回调
    var onTitleChange: (@MainActor (String) -> Void)? { get set }

    /// 喂入实时 PTY 输出字节（`0x02 PtyOutput`）
    func feedOutputBytes(_ data: Data)
    /// 喂入断线重连历史环形缓冲字节（Ghostty 使用 receiveReplay 抑制查询应答）
    func feedReplayBytes(_ data: Data)
    /// 重置终端屏幕与状态
    func resetTerminal()
    /// 聚焦键盘输入焦点到此终端
    func focusTerminal()
    /// 布局变化后同步适配终端尺寸
    func layoutTerminal()
}

/// 终端渲染后端类型
public enum TerminalBackendKind: String, Sendable {
    case ghostty
    case swiftterm

    /// 从环境变量 `KEEL_TERMINAL_BACKEND` 读取当前选定后端
    public static var current: TerminalBackendKind {
        let raw = ProcessInfo.processInfo.environment["KEEL_TERMINAL_BACKEND"]?
            .trimmingCharacters(in: .whitespacesAndNewlines)
            .lowercased()
        if raw == "swiftterm" {
            return .swiftterm
        }
        return .ghostty
    }
}

/// 终端视图后端工厂
@MainActor
public enum TerminalSurfaceFactory {
    public static func makeSurface(backend: TerminalBackendKind = .current) -> any TerminalSurfaceView {
        switch backend {
        case .ghostty:
            return GhosttySurfaceAdapter()
        case .swiftterm:
            return SwiftTermSurfaceAdapter()
        }
    }
}
