// Keel macOS 原生矢量品牌图标生成器
// 优先加载 App Bundle 内的 Keel.icns；开发态或内联界面则通过 CoreGraphics 绘制与 assets/brand/*.svg 同源的「破浪船首与深潜龙骨」几何矢量图标。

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

    /// 渲染带深海黑曜石圆角玻璃底座的 Keel 品牌图标（适配 Dock、关于窗、侧边栏与全局浮动栏）
    public static func tileImage(size: CGFloat = 24) -> NSImage {
        let clamped = max(12, size)
        let image = NSImage(size: NSSize(width: clamped, height: clamped), flipped: false) { rect in
            guard let ctx = NSGraphicsContext.current?.cgContext else { return false }
            let s = rect.width / 512.0
            ctx.saveGState()
            ctx.scaleBy(x: s, y: s)

            // 1. 圆角深海黑曜石底座裁剪
            let tileRect = CGRect(x: 0, y: 0, width: 512, height: 512)
            let tilePath = CGPath(roundedRect: tileRect, cornerWidth: 116, cornerHeight: 116, transform: nil)
            ctx.saveGState()
            ctx.addPath(tilePath)
            ctx.clip()

            let colorSpace = CGColorSpaceCreateDeviceRGB()
            if let bgGrad = CGGradient(
                colorsSpace: colorSpace,
                colors: [
                    NSColor(srgbRed: 0.106, green: 0.141, blue: 0.212, alpha: 1).cgColor, // #1b2436
                    NSColor(srgbRed: 0.059, green: 0.082, blue: 0.133, alpha: 1).cgColor, // #0f1522
                    NSColor(srgbRed: 0.027, green: 0.039, blue: 0.067, alpha: 1).cgColor, // #070a11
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

            // 内部深海蓝径向柔光（与 keel-icon-tile.svg oceanGlow 坐标对齐：svg y=240 -> AppKit y=272）
            if let glowGrad = CGGradient(
                colorsSpace: colorSpace,
                colors: [
                    NSColor(srgbRed: 0.220, green: 0.741, blue: 0.973, alpha: 0.32).cgColor, // #38bdf8
                    NSColor(srgbRed: 0.145, green: 0.388, blue: 0.922, alpha: 0.12).cgColor, // #2563eb
                    NSColor(srgbRed: 0.114, green: 0.306, blue: 0.847, alpha: 0.0).cgColor,  // #1d4ed8
                ] as CFArray,
                locations: [0.0, 0.55, 1.0]
            ) {
                ctx.drawRadialGradient(
                    glowGrad,
                    startCenter: CGPoint(x: 256, y: 272),
                    startRadius: 0,
                    endCenter: CGPoint(x: 256, y: 272),
                    endRadius: 230,
                    options: []
                )
            }
            ctx.restoreGState()

            // 2. 玻璃高光内描边
            let rimPath = CGPath(
                roundedRect: CGRect(x: 4, y: 4, width: 504, height: 504),
                cornerWidth: 112,
                cornerHeight: 112,
                transform: nil
            )
            ctx.setStrokeColor(NSColor(srgbRed: 0.580, green: 0.761, blue: 0.953, alpha: 0.22).cgColor)
            ctx.setLineWidth(8)
            ctx.addPath(rimPath)
            ctx.strokePath()

            // 3. 绘制同源「破浪船首与深潜龙骨」对称几何徽标（坐标系 y 轴翻转自 SVG 512-y）
            drawKeelGeometry(in: ctx, colorSpace: colorSpace, fullBleed: false)

            ctx.restoreGState()
            return true
        }
        image.isTemplate = false
        return image
    }

    /// 渲染无背景的纯透明「破浪船首与深潜龙骨」几何徽标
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

    /// 绘制与 assets/brand/keel-icon-tile.svg 和 keel-mark.svg 严格贝塞尔坐标对齐的双舷船首与深潜龙骨刃
    private static func drawKeelGeometry(
        in ctx: CGContext,
        colorSpace: CGColorSpace,
        fullBleed: Bool
    ) {
        func pt(_ x: CGFloat, _ svgY: CGFloat) -> CGPoint {
            CGPoint(x: x, y: 512.0 - svgY)
        }

        // 左舷破浪翼（钛银渐变 #ffffff -> #dce4ef -> #8b9cb3）
        let leftHull = CGMutablePath()
        if fullBleed {
            leftHull.move(to: pt(236, 48))
            leftHull.addCurve(to: pt(62, 346), control1: pt(154, 126), control2: pt(92, 224))
            leftHull.addLine(to: pt(138, 378))
            leftHull.addCurve(to: pt(236, 166), control1: pt(162, 292), control2: pt(196, 220))
        } else {
            leftHull.move(to: pt(238, 74))
            leftHull.addCurve(to: pt(88, 334), control1: pt(168, 142), control2: pt(114, 228))
            leftHull.addLine(to: pt(154, 362))
            leftHull.addCurve(to: pt(238, 178), control1: pt(174, 288), control2: pt(204, 226))
        }
        leftHull.closeSubpath()

        fillPath(
            leftHull,
            in: ctx,
            colorSpace: colorSpace,
            colors: [
                NSColor(srgbRed: 1.0, green: 1.0, blue: 1.0, alpha: 1).cgColor,       // #ffffff
                NSColor(srgbRed: 0.863, green: 0.894, blue: 0.937, alpha: 1).cgColor, // #dce4ef
                NSColor(srgbRed: 0.545, green: 0.612, blue: 0.702, alpha: 1).cgColor, // #8b9cb3
            ],
            locations: [0.0, 0.52, 1.0],
            start: fullBleed ? pt(60, 48) : pt(88, 78),
            end: fullBleed ? pt(226, 390) : pt(232, 370)
        )

        // 右舷破浪翼（深海天蓝渐变 #bae6fd -> #38bdf8 -> #1d4ed8）
        let rightHull = CGMutablePath()
        if fullBleed {
            rightHull.move(to: pt(276, 48))
            rightHull.addCurve(to: pt(450, 346), control1: pt(358, 126), control2: pt(420, 224))
            rightHull.addLine(to: pt(374, 378))
            rightHull.addCurve(to: pt(276, 166), control1: pt(350, 292), control2: pt(316, 220))
        } else {
            rightHull.move(to: pt(274, 74))
            rightHull.addCurve(to: pt(424, 334), control1: pt(344, 142), control2: pt(398, 228))
            rightHull.addLine(to: pt(358, 362))
            rightHull.addCurve(to: pt(274, 178), control1: pt(338, 288), control2: pt(308, 226))
        }
        rightHull.closeSubpath()

        fillPath(
            rightHull,
            in: ctx,
            colorSpace: colorSpace,
            colors: [
                NSColor(srgbRed: 0.729, green: 0.902, blue: 0.992, alpha: 1).cgColor, // #bae6fd
                NSColor(srgbRed: 0.220, green: 0.741, blue: 0.973, alpha: 1).cgColor, // #38bdf8
                NSColor(srgbRed: 0.114, green: 0.306, blue: 0.847, alpha: 1).cgColor, // #1d4ed8
            ],
            locations: [0.0, 0.40, 1.0],
            start: fullBleed ? pt(452, 48) : pt(424, 78),
            end: fullBleed ? pt(286, 390) : pt(280, 370)
        )

        // 中央深潜龙骨刀锋（#e0f2fe -> #38bdf8 -> #1e40af）
        let keelFin = CGMutablePath()
        let keelHighlight = CGMutablePath()
        if fullBleed {
            keelFin.move(to: pt(256, 200))
            keelFin.addLine(to: pt(298, 296))
            keelFin.addLine(to: pt(256, 466))
            keelFin.addLine(to: pt(214, 296))

            keelHighlight.move(to: pt(256, 200))
            keelHighlight.addLine(to: pt(256, 466))
            keelHighlight.addLine(to: pt(214, 296))
        } else {
            keelFin.move(to: pt(256, 208))
            keelFin.addLine(to: pt(292, 292))
            keelFin.addLine(to: pt(256, 442))
            keelFin.addLine(to: pt(220, 292))

            keelHighlight.move(to: pt(256, 208))
            keelHighlight.addLine(to: pt(256, 442))
            keelHighlight.addLine(to: pt(220, 292))
        }
        keelFin.closeSubpath()
        keelHighlight.closeSubpath()

        fillPath(
            keelFin,
            in: ctx,
            colorSpace: colorSpace,
            colors: [
                NSColor(srgbRed: 0.878, green: 0.949, blue: 0.996, alpha: 1).cgColor, // #e0f2fe
                NSColor(srgbRed: 0.220, green: 0.741, blue: 0.973, alpha: 1).cgColor, // #38bdf8
                NSColor(srgbRed: 0.118, green: 0.251, blue: 0.686, alpha: 1).cgColor, // #1e40af
            ],
            locations: [0.0, 0.40, 1.0],
            start: fullBleed ? pt(256, 196) : pt(256, 210),
            end: fullBleed ? pt(256, 466) : pt(256, 444)
        )

        // 龙骨左侧立体受光切面
        ctx.saveGState()
        ctx.setFillColor(NSColor(srgbRed: 1, green: 1, blue: 1, alpha: 0.28).cgColor)
        ctx.addPath(keelHighlight)
        ctx.fillPath()
        ctx.restoreGState()
    }

    private static func fillPath(
        _ path: CGPath,
        in ctx: CGContext,
        colorSpace: CGColorSpace,
        colors: [CGColor],
        locations: [CGFloat],
        start: CGPoint,
        end: CGPoint
    ) {
        ctx.saveGState()
        ctx.addPath(path)
        ctx.clip()
        if let gradient = CGGradient(
            colorsSpace: colorSpace,
            colors: colors as CFArray,
            locations: locations
        ) {
            ctx.drawLinearGradient(
                gradient,
                start: start,
                end: end,
                options: [.drawsBeforeStartLocation, .drawsAfterEndLocation]
            )
        }
        ctx.restoreGState()
    }
}
