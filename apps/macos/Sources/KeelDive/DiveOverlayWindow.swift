// KeelDive 透明屏幕叠加层窗口（Set-of-Mark 视觉提示 + Dry-Run 脉冲预览浮条）
// 严格设置 ignoresMouseEvents = true 与 level = .statusBar，绝不拦截人类鼠标点击，并在结束/急停时自动淡出

import AppKit
import Foundation

// MARK: - 叠加层展示协议（便于无头测试安全隔离）

/// 屏幕叠加层展示抽象接口
@MainActor
public protocol DiveOverlayPresenting: AnyObject, Sendable {
    /// 显示 Set-of-Mark 编号框
    func showSetOfMark(elements: [DiveUiElement], autoHideAfter: TimeInterval?)
    /// 显示 Dry-Run 目标脉冲圈与动作说明浮条
    func showDryRunPreview(
        targetFrame: DiveRect?,
        targetPoint: DiveRect?,
        label: String,
        autoHideAfter: TimeInterval?
    )
    /// 隐藏叠加层
    func hide(animated: Bool)
}

// MARK: - 叠加层透明画布视图

@MainActor
private final class DiveOverlayCanvasView: NSView {
    var elements: [DiveUiElement] = [] {
        didSet { needsDisplay = true }
    }
    var previewFrame: DiveRect? {
        didSet { updatePulseLayer() }
    }
    var previewPoint: DiveRect? {
        didSet { updatePulseLayer() }
    }
    var previewLabel: String? {
        didSet { needsDisplay = true }
    }

    private var pulseLayer: CAShapeLayer?

    override var isFlipped: Bool { true }

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        wantsLayer = true
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    override func draw(_ dirtyRect: NSRect) {
        super.draw(dirtyRect)
        guard let ctx = NSGraphicsContext.current?.cgContext else { return }

        // 绘制 Set-of-Mark 编号框
        let markStroke = NSColor(calibratedRed: 16.0 / 255.0, green: 185.0 / 255.0, blue: 129.0 / 255.0, alpha: 0.9)
        let markFill = NSColor(calibratedRed: 5.0 / 255.0, green: 150.0 / 255.0, blue: 105.0 / 255.0, alpha: 0.92)

        for element in elements {
            let localRect = convertAxRectToViewRect(element.frame)
            ctx.saveGState()
            markStroke.setStroke()
            let boxPath = NSBezierPath(roundedRect: localRect, xRadius: 4, yRadius: 4)
            boxPath.lineWidth = 1.5
            boxPath.stroke()

            let tag = "#\(element.markId)" as NSString
            let attrs: [NSAttributedString.Key: Any] = [
                .font: NSFont.monospacedSystemFont(ofSize: 11, weight: .bold),
                .foregroundColor: NSColor.white,
            ]
            let textSize = tag.size(withAttributes: attrs)
            let pillRect = NSRect(
                x: max(2, localRect.minX),
                y: max(2, localRect.minY - textSize.height - 4),
                width: textSize.width + 10,
                height: textSize.height + 4
            )
            markFill.setFill()
            NSBezierPath(roundedRect: pillRect, xRadius: 4, yRadius: 4).fill()
            tag.draw(
                at: NSPoint(x: pillRect.minX + 5, y: pillRect.minY + 2),
                withAttributes: attrs
            )
            ctx.restoreGState()
        }

        // 绘制 Dry-Run 目标高亮框与动作说明浮条
        if let targetFrame = previewFrame {
            let localFrame = convertAxRectToViewRect(targetFrame)
            NSColor.systemAmberFallback.setStroke()
            let path = NSBezierPath(roundedRect: localFrame, xRadius: 6, yRadius: 6)
            path.lineWidth = 2.5
            path.stroke()
        }

        if let label = previewLabel, !label.isEmpty {
            let bannerText = "Dry-Run 预览：\(label)" as NSString
            let attrs: [NSAttributedString.Key: Any] = [
                .font: NSFont.systemFont(ofSize: 13, weight: .semibold),
                .foregroundColor: NSColor.white,
            ]
            let textSize = bannerText.size(withAttributes: attrs)
            let anchorX = previewPoint?.centerX ?? previewFrame?.centerX ?? (bounds.width / 2.0)
            let anchorY = (previewPoint?.centerY ?? previewFrame?.y ?? 80.0) - 44.0

            let bannerW = min(bounds.width - 32, textSize.width + 24)
            let bannerH = textSize.height + 14
            let bannerX = min(max(16, anchorX - bannerW / 2.0), bounds.width - bannerW - 16)
            let bannerY = min(max(24, anchorY), bounds.height - bannerH - 24)
            let bannerRect = NSRect(x: bannerX, y: bannerY, width: bannerW, height: bannerH)

            NSColor(calibratedWhite: 0.08, alpha: 0.88).setFill()
            NSBezierPath(roundedRect: bannerRect, xRadius: 8, yRadius: 8).fill()
            NSColor(calibratedRed: 16.0 / 255.0, green: 185.0 / 255.0, blue: 129.0 / 255.0, alpha: 0.95).setStroke()
            let border = NSBezierPath(roundedRect: bannerRect, xRadius: 8, yRadius: 8)
            border.lineWidth = 1.5
            border.stroke()

            bannerText.draw(
                at: NSPoint(x: bannerRect.minX + 12, y: bannerRect.minY + 7),
                withAttributes: attrs
            )
        }
    }

    private func convertAxRectToViewRect(_ rect: DiveRect) -> NSRect {
        let origin = window?.frame.origin ?? .zero
        let screenHeight = NSScreen.screens.first?.frame.height ?? bounds.height
        // AX 全局左上角坐标已对应 isFlipped = true 视图，仅需扣除当前窗口左上角偏移
        let windowTopY = screenHeight - (origin.y + bounds.height)
        return NSRect(
            x: rect.x - origin.x,
            y: rect.y - windowTopY,
            width: rect.width,
            height: rect.height
        )
    }

    private func updatePulseLayer() {
        pulseLayer?.removeFromSuperlayer()
        pulseLayer = nil
        needsDisplay = true

        guard let point = previewPoint else { return }
        let localPt = convertAxRectToViewRect(
            DiveRect(x: point.centerX - 18, y: point.centerY - 18, width: 36, height: 36)
        )

        let shape = CAShapeLayer()
        shape.frame = localPt
        shape.path = CGPath(ellipseIn: CGRect(origin: .zero, size: localPt.size), transform: nil)
        shape.fillColor = NSColor(calibratedRed: 16.0 / 255.0, green: 185.0 / 255.0, blue: 129.0 / 255.0, alpha: 0.22).cgColor
        shape.strokeColor = NSColor(calibratedRed: 16.0 / 255.0, green: 185.0 / 255.0, blue: 129.0 / 255.0, alpha: 0.95).cgColor
        shape.lineWidth = 2.5

        let scaleAnim = CABasicAnimation(keyPath: "transform.scale")
        scaleAnim.fromValue = 0.85
        scaleAnim.toValue = 1.35
        scaleAnim.duration = 0.75
        scaleAnim.autoreverses = true
        scaleAnim.repeatCount = .infinity
        shape.add(scaleAnim, forKey: "keelDivePulse")

        layer?.addSublayer(shape)
        pulseLayer = shape
    }
}

private extension NSColor {
    static var systemAmberFallback: NSColor {
        NSColor(calibratedRed: 245.0 / 255.0, green: 158.0 / 255.0, blue: 11.0 / 255.0, alpha: 0.95)
    }
}

// MARK: - 主窗口控制器

/// 无边框全屏透明、鼠标穿透的 Set-of-Mark 与 Dry-Run 视觉反馈叠加窗口
@MainActor
public final class DiveOverlayWindow: DiveOverlayPresenting {
    private var window: NSWindow?
    private var canvasView: DiveOverlayCanvasView?
    private var autoHideTask: Task<Void, Never>?

    public init() {}

    /// 在全屏透明叠加层上展示 Set-of-Mark 元素框
    public func showSetOfMark(elements: [DiveUiElement], autoHideAfter: TimeInterval? = 2.5) {
        guard let (win, canvas) = ensureWindowIfGuiAvailable() else { return }
        autoHideTask?.cancel()
        canvas.elements = elements
        canvas.previewFrame = nil
        canvas.previewPoint = nil
        canvas.previewLabel = nil
        presentWindow(win)
        scheduleAutoHide(after: autoHideAfter)
    }

    /// 在全屏透明叠加层上展示 Dry-Run 预览目标脉冲圈与动作说明浮条
    public func showDryRunPreview(
        targetFrame: DiveRect?,
        targetPoint: DiveRect?,
        label: String,
        autoHideAfter: TimeInterval? = 2.0
    ) {
        guard let (win, canvas) = ensureWindowIfGuiAvailable() else { return }
        autoHideTask?.cancel()
        canvas.previewFrame = targetFrame
        canvas.previewPoint = targetPoint
        canvas.previewLabel = label
        presentWindow(win)
        scheduleAutoHide(after: autoHideAfter)
    }

    /// 隐藏叠加层（支持淡出动画）
    public func hide(animated: Bool = true) {
        autoHideTask?.cancel()
        autoHideTask = nil
        guard let win = window else { return }

        if !animated {
            clearCanvas()
            win.orderOut(nil)
            win.alphaValue = 1.0
            return
        }

        NSAnimationContext.runAnimationGroup { ctx in
            ctx.duration = 0.2
            win.animator().alphaValue = 0.0
        } completionHandler: { [weak self] in
            Task { @MainActor [weak self] in
                guard let self else { return }
                self.clearCanvas()
                self.window?.orderOut(nil)
                self.window?.alphaValue = 1.0
            }
        }
    }

    private func ensureWindowIfGuiAvailable() -> (NSWindow, DiveOverlayCanvasView)? {
        guard let screen = NSScreen.main ?? NSScreen.screens.first else {
            return nil
        }
        if let win = window, let canvas = canvasView {
            win.setFrame(screen.frame, display: false)
            return (win, canvas)
        }

        let win = NSWindow(
            contentRect: screen.frame,
            styleMask: [.borderless],
            backing: .buffered,
            defer: false,
            screen: screen
        )
        win.isOpaque = false
        win.backgroundColor = .clear
        win.hasShadow = false
        win.ignoresMouseEvents = true
        win.level = .statusBar
        win.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .ignoresCycle, .transient]
        win.isReleasedWhenClosed = false

        let canvas = DiveOverlayCanvasView(frame: NSRect(origin: .zero, size: screen.frame.size))
        canvas.autoresizingMask = [.width, .height]
        win.contentView = canvas

        self.window = win
        self.canvasView = canvas
        return (win, canvas)
    }

    private func presentWindow(_ win: NSWindow) {
        win.alphaValue = 1.0
        win.orderFrontRegardless()
    }

    private func clearCanvas() {
        canvasView?.elements = []
        canvasView?.previewFrame = nil
        canvasView?.previewPoint = nil
        canvasView?.previewLabel = nil
    }

    private func scheduleAutoHide(after seconds: TimeInterval?) {
        guard let seconds, seconds > 0 else { return }
        autoHideTask = Task { @MainActor [weak self] in
            let nanos = UInt64(seconds * 1_000_000_000)
            try? await Task.sleep(nanoseconds: nanos)
            guard !Task.isCancelled else { return }
            self?.hide(animated: true)
        }
    }
}
