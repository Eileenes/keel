// Keel macOS 原生矢量品牌图标生成器
// 优先加载 App Bundle 内的 Keel.icns；开发态或内联界面则通过 CoreGraphics 绘制完全同源的 45° 龙骨水翼几何矢量图标。

import AppKit
import Foundation

@MainActor
public enum KeelBrandIcon {
    /// 加载 macOS 应用主图标（优先使用 Bundle 内的 Keel.icns，缺失时无缝回退矢量绘制版）
    public static func appIconImage(size: CGFloat = 512) -> NSImage {
        if let icnsURL = Bundle.main.url(forResource: "Keel", withExtension: "icns"),
           let loaded = NSImage(contentsOf: icnsURL)
        {
            loaded.size = NSSize(width: size, height: size)
            return loaded
        }
        return tileImage(size: size)
    }

    /// 渲染带黑曜石圆角玻璃底座的 Keel 品牌图标（适配 Dock、关于窗、侧边栏与全局浮动栏）
    public static func tileImage(size: CGFloat = 24) -> NSImage {
        let clamped = max(12, size)
        let image = NSImage(size: NSSize(width: clamped, height: clamped), flipped: false) { rect in
            guard let ctx = NSGraphicsContext.current?.cgContext else { return false }
            let s = rect.width / 512.0
            ctx.saveGState()
            ctx.scaleBy(x: s, y: s)

            // 1. 圆角黑曜石底座裁剪
            let tileRect = CGRect(x: 0, y: 0, width: 512, height: 512)
            let tilePath = CGPath(roundedRect: tileRect, cornerWidth: 116, cornerHeight: 116, transform: nil)
            ctx.saveGState()
            ctx.addPath(tilePath)
            ctx.clip()

            let colorSpace = CGColorSpaceCreateDeviceRGB()
            if let bgGrad = CGGradient(
                colorsSpace: colorSpace,
                colors: [
                    NSColor(srgbRed: 0.114, green: 0.141, blue: 0.196, alpha: 1).cgColor,
                    NSColor(srgbRed: 0.067, green: 0.082, blue: 0.114, alpha: 1).cgColor,
                    NSColor(srgbRed: 0.031, green: 0.039, blue: 0.059, alpha: 1).cgColor,
                ] as CFArray,
                locations: [0.0, 0.5, 1.0]
            ) {
                // AppKit 非翻转坐标系：y=512 为顶部，y=0 为底部
                ctx.drawLinearGradient(
                    bgGrad,
                    start: CGPoint(x: 40, y: 512),
                    end: CGPoint(x: 472, y: 0),
                    options: []
                )
            }

            // 内部翠绿龙骨径向柔光
            if let glowGrad = CGGradient(
                colorsSpace: colorSpace,
                colors: [
                    NSColor(srgbRed: 0.063, green: 0.725, blue: 0.506, alpha: 0.34).cgColor,
                    NSColor(srgbRed: 0.020, green: 0.588, blue: 0.412, alpha: 0.12).cgColor,
                    NSColor(srgbRed: 0.020, green: 0.588, blue: 0.412, alpha: 0.0).cgColor,
                ] as CFArray,
                locations: [0.0, 0.55, 1.0]
            ) {
                ctx.drawRadialGradient(
                    glowGrad,
                    startCenter: CGPoint(x: 278, y: 256),
                    startRadius: 0,
                    endCenter: CGPoint(x: 278, y: 256),
                    endRadius: 230,
                    options: []
                )
            }
            ctx.restoreGState()

            // 2. 玻璃内描边
            let rimPath = CGPath(
                roundedRect: CGRect(x: 5, y: 5, width: 502, height: 502),
                cornerWidth: 111,
                cornerHeight: 111,
                transform: nil
            )
            ctx.setStrokeColor(NSColor(srgbRed: 1, green: 1, blue: 1, alpha: 0.18).cgColor)
            ctx.setLineWidth(10)
            ctx.addPath(rimPath)
            ctx.strokePath()

            // 3. 绘制同源 45° 龙骨水翼几何 K 标识（坐标系 y 轴翻转自 SVG 512-y）
            drawKeelGeometry(in: ctx, colorSpace: colorSpace, fullBleed: false)

            ctx.restoreGState()
            return true
        }
        image.isTemplate = false
        return image
    }

    /// 渲染无背景的纯透明几何龙骨 K 标识
    public static func markImage(size: CGFloat = 18) -> NSImage {
        let clamped = max(12, size)
        let image = NSImage(size: NSSize(width: clamped, height: clamped), flipped: false) { rect in
            guard let ctx = NSGraphicsContext.current?.cgContext else { return false }
            let s = rect.width / 512.0
            ctx.saveGState()
            ctx.scaleBy(x: s, y: s)
            drawKeelGeometry(in: ctx, colorSpace: CGColorSpaceCreateDeviceRGB(), fullBleed: true)
            ctx.restoreGState()
            return true
        }
        image.isTemplate = false
        return image
    }

    /// 绘制与 assets/brand/*.svg 严格坐标对齐的龙骨主脊 + 翡翠双水翼
    private static func drawKeelGeometry(
        in ctx: CGContext,
        colorSpace: CGColorSpace,
        fullBleed: Bool
    ) {
        func pt(_ x: CGFloat, _ svgY: CGFloat) -> CGPoint {
            CGPoint(x: x, y: 512.0 - svgY)
        }

        // 左侧龙骨主脊（铂银渐变）
        let spine = CGMutablePath()
        if fullBleed {
            spine.move(to: pt(88, 82))
            spine.addLine(to: pt(160, 56))
            spine.addLine(to: pt(160, 434))
            spine.addLine(to: pt(88, 458))
        } else {
            spine.move(to: pt(116, 112))
            spine.addLine(to: pt(176, 90))
            spine.addLine(to: pt(176, 402))
            spine.addLine(to: pt(116, 422))
        }
        spine.closeSubpath()

        fillPath(
            spine,
            in: ctx,
            colorSpace: colorSpace,
            colors: [
                NSColor(srgbRed: 1.0, green: 1.0, blue: 1.0, alpha: 1).cgColor,
                NSColor(srgbRed: 0.886, green: 0.910, blue: 0.941, alpha: 1).cgColor,
                NSColor(srgbRed: 0.624, green: 0.690, blue: 0.761, alpha: 1).cgColor,
            ],
            start: pt(120, 80),
            end: pt(180, 430)
        )

        // 右上掠翼帆刃（薄荷翡翠渐变）
        let upper = CGMutablePath()
        if fullBleed {
            upper.move(to: pt(196, 220))
            upper.addLine(to: pt(358, 58))
            upper.addLine(to: pt(420, 58))
            upper.addLine(to: pt(420, 96))
            upper.addLine(to: pt(256, 260))
            upper.addLine(to: pt(196, 260))
        } else {
            upper.move(to: pt(206, 226))
            upper.addLine(to: pt(340, 92))
            upper.addLine(to: pt(392, 92))
            upper.addLine(to: pt(392, 124))
            upper.addLine(to: pt(256, 260))
            upper.addLine(to: pt(206, 260))
        }
        upper.closeSubpath()

        fillPath(
            upper,
            in: ctx,
            colorSpace: colorSpace,
            colors: [
                NSColor(srgbRed: 0.655, green: 0.953, blue: 0.816, alpha: 1).cgColor,
                NSColor(srgbRed: 0.204, green: 0.827, blue: 0.600, alpha: 1).cgColor,
                NSColor(srgbRed: 0.063, green: 0.725, blue: 0.506, alpha: 1).cgColor,
            ],
            start: pt(396, 92),
            end: pt(206, 262)
        )

        // 右下水翼龙骨刃（深海青翠渐变）
        let lower = CGMutablePath()
        if fullBleed {
            lower.move(to: pt(264, 292))
            lower.addLine(to: pt(318, 238))
            lower.addLine(to: pt(426, 454))
            lower.addLine(to: pt(344, 454))
        } else {
            lower.move(to: pt(264, 286))
            lower.addLine(to: pt(308, 242))
            lower.addLine(to: pt(396, 418))
            lower.addLine(to: pt(328, 418))
        }
        lower.closeSubpath()

        fillPath(
            lower,
            in: ctx,
            colorSpace: colorSpace,
            colors: [
                NSColor(srgbRed: 0.204, green: 0.827, blue: 0.600, alpha: 1).cgColor,
                NSColor(srgbRed: 0.063, green: 0.725, blue: 0.506, alpha: 1).cgColor,
                NSColor(srgbRed: 0.016, green: 0.471, blue: 0.341, alpha: 1).cgColor,
            ],
            start: pt(274, 242),
            end: pt(400, 420)
        )
    }

    private static func fillPath(
        _ path: CGPath,
        in ctx: CGContext,
        colorSpace: CGColorSpace,
        colors: [CGColor],
        start: CGPoint,
        end: CGPoint
    ) {
        ctx.saveGState()
        ctx.addPath(path)
        ctx.clip()
        if let gradient = CGGradient(
            colorsSpace: colorSpace,
            colors: colors as CFArray,
            locations: [0.0, 0.5, 1.0]
        ) {
            ctx.drawLinearGradient(gradient, start: start, end: end, options: [.drawsBeforeStartLocation, .drawsAfterEndLocation])
        }
        ctx.restoreGState()
    }
}
