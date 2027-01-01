// KeelDive ScreenCaptureKit 按需抓屏、像素变化门控与 Set-of-Mark 截图标注器
// 自动在系统合成器层级排除隐私黑名单窗口，并将标注图写入受限临时目录（0o600）

import AppKit
import CoreGraphics
import CoreText
import Foundation
import ImageIO
import ScreenCaptureKit

// MARK: - 分块变化门控（纯值类型）

/// 轻量级 32×18 灰度采样变化门控器，避免静止画面重复送入多模态模型浪费 Token
public struct FrameChangeGate: Sendable, Equatable {
    public static let defaultGridWidth = 32
    public static let defaultGridHeight = 18
    public static let defaultThreshold = 1.5

    public let gridWidth: Int
    public let gridHeight: Int
    public let threshold: Double
    public private(set) var previousLumaGrid: [UInt8]?

    public init(
        gridWidth: Int = FrameChangeGate.defaultGridWidth,
        gridHeight: Int = FrameChangeGate.defaultGridHeight,
        threshold: Double = FrameChangeGate.defaultThreshold
    ) {
        self.gridWidth = max(1, gridWidth)
        self.gridHeight = max(1, gridHeight)
        self.threshold = max(0.0, threshold)
        self.previousLumaGrid = nil
    }

    /// 计算两组灰度采样网格之间的平均绝对差异（MAD）
    public static func meanAbsoluteDifference(lhs: [UInt8], rhs: [UInt8]) -> Double {
        guard !lhs.isEmpty, lhs.count == rhs.count else {
            return 255.0
        }
        var totalDiff = 0
        for index in 0..<lhs.count {
            totalDiff += abs(Int(lhs[index]) - Int(rhs[index]))
        }
        return Double(totalDiff) / Double(lhs.count)
    }

    /// 将任意 CGImage 下采样为指定尺寸的 8-bit 灰度采样网格
    public static func downsampleToGrayscaleGrid(
        image: CGImage,
        width: Int = FrameChangeGate.defaultGridWidth,
        height: Int = FrameChangeGate.defaultGridHeight
    ) -> [UInt8]? {
        guard width > 0, height > 0 else { return nil }
        let colorSpace = CGColorSpaceCreateDeviceGray()
        var buffer = [UInt8](repeating: 0, count: width * height)
        let ok = buffer.withUnsafeMutableBytes { rawPtr -> Bool in
            guard let baseAddress = rawPtr.baseAddress else { return false }
            guard let context = CGContext(
                data: baseAddress,
                width: width,
                height: height,
                bitsPerComponent: 8,
                bytesPerRow: width,
                space: colorSpace,
                bitmapInfo: CGImageAlphaInfo.none.rawValue
            ) else {
                return false
            }
            context.interpolationQuality = .low
            context.draw(image, in: CGRect(x: 0, y: 0, width: width, height: height))
            return true
        }
        return ok ? buffer : nil
    }

    /// 基于预先采样的灰度网格评估当前帧是否发生显著视觉变化
    public mutating func evaluate(grid: [UInt8]) -> (changed: Bool, mad: Double) {
        guard let previous = previousLumaGrid else {
            previousLumaGrid = grid
            return (true, 255.0)
        }
        let mad = Self.meanAbsoluteDifference(lhs: previous, rhs: grid)
        let changed = mad >= threshold
        if changed {
            previousLumaGrid = grid
        }
        return (changed, mad)
    }

    /// 直接对 CGImage 下采样并评估帧变化
    public mutating func evaluate(image: CGImage) -> (changed: Bool, mad: Double) {
        guard let grid = Self.downsampleToGrayscaleGrid(
            image: image,
            width: gridWidth,
            height: gridHeight
        ) else {
            return (true, 255.0)
        }
        return evaluate(grid: grid)
    }

    /// 重置门控基线，使下一次抓屏必定视为变化帧
    public mutating func reset() {
        previousLumaGrid = nil
    }
}

// MARK: - Set-of-Mark 高对比度祖母绿标注渲染器

/// 在抓屏图像上绘制高对比度祖母绿 Set-of-Mark 编号框与标签
public enum SetOfMarkRenderer {
    /// 默认截图落盘目录（位于 `/tmp/keel-dive`，零 Git 仓库污染）
    public static var defaultOutputDirectory: URL {
        URL(fileURLWithPath: "/tmp/keel-dive", isDirectory: true)
    }

    /// 在给定 CGImage 上绘制 `#1, #2...` 祖母绿交互元素高亮框与编号标签
    public static func annotate(
        image: CGImage,
        elements: [DiveUiElement],
        screenWidth: Double,
        screenHeight: Double
    ) -> CGImage? {
        let pixelWidth = image.width
        let pixelHeight = image.height
        guard pixelWidth > 0, pixelHeight > 0 else { return nil }

        let colorSpace = CGColorSpaceCreateDeviceRGB()
        let bitmapInfo = CGImageAlphaInfo.premultipliedLast.rawValue
        guard let ctx = CGContext(
            data: nil,
            width: pixelWidth,
            height: pixelHeight,
            bitsPerComponent: 8,
            bytesPerRow: 0,
            space: colorSpace,
            bitmapInfo: bitmapInfo
        ) else {
            return nil
        }

        // 绘制原始抓屏图像作为底图
        ctx.draw(image, in: CGRect(x: 0, y: 0, width: pixelWidth, height: pixelHeight))

        guard !elements.isEmpty else {
            return ctx.makeImage()
        }

        let safeScreenW = max(1.0, screenWidth)
        let safeScreenH = max(1.0, screenHeight)
        let scaleX = CGFloat(pixelWidth) / CGFloat(safeScreenW)
        let scaleY = CGFloat(pixelHeight) / CGFloat(safeScreenH)
        let scale = max(1.0, min(scaleX, scaleY))

        // 高对比度祖母绿配色方案
        let strokeColor = CGColor(red: 16.0 / 255.0, green: 185.0 / 255.0, blue: 129.0 / 255.0, alpha: 0.95)
        let badgeBgColor = CGColor(red: 5.0 / 255.0, green: 150.0 / 255.0, blue: 105.0 / 255.0, alpha: 0.96)
        let badgeBorderColor = CGColor(red: 236.0 / 255.0, green: 253.0 / 255.0, blue: 245.0 / 255.0, alpha: 0.95)
        let textColor = NSColor.white
        let font = CTFontCreateWithName("Menlo-Bold" as CFString, 12.0 * scale, nil)

        for element in elements {
            let bw = CGFloat(element.frame.width) * scaleX
            let bh = CGFloat(element.frame.height) * scaleY
            let bx = CGFloat(element.frame.x) * scaleX
            // 将 AX 左上角坐标系转换为 CGContext 左下角坐标系
            let by = CGFloat(pixelHeight) - (CGFloat(element.frame.y) * scaleY + bh)
            let boxRect = CGRect(x: bx, y: by, width: bw, height: bh)

            // 绘制元素高亮外框
            ctx.saveGState()
            ctx.setStrokeColor(strokeColor)
            ctx.setLineWidth(2.0 * scale)
            ctx.stroke(boxRect)
            ctx.restoreGState()

            // 构建编号标签文本（例如 "#1"）
            let label = "#\(element.markId)"
            let attrs: [NSAttributedString.Key: Any] = [
                .font: font,
                .foregroundColor: textColor,
            ]
            let attrStr = NSAttributedString(string: label, attributes: attrs)
            let line = CTLineCreateWithAttributedString(attrStr)
            let bounds = CTLineGetBoundsWithOptions(line, .useOpticalBounds)

            let padX = 5.0 * scale
            let padY = 3.0 * scale
            let pillW = ceil(bounds.width) + padX * 2.0
            let pillH = ceil(bounds.height) + padY * 2.0

            // 标签贴靠在元素左上角外侧（靠近边界时自动钳位到画面内）
            let rawPillX = bx
            let rawPillY = by + bh - pillH * 0.35
            let pillX = min(max(2.0 * scale, rawPillX), CGFloat(pixelWidth) - pillW - 2.0 * scale)
            let pillY = min(max(2.0 * scale, rawPillY), CGFloat(pixelHeight) - pillH - 2.0 * scale)
            let pillRect = CGRect(x: pillX, y: pillY, width: pillW, height: pillH)
            let pillPath = CGPath(
                roundedRect: pillRect,
                cornerWidth: 4.0 * scale,
                cornerHeight: 4.0 * scale,
                transform: nil
            )

            ctx.saveGState()
            ctx.addPath(pillPath)
            ctx.setFillColor(badgeBgColor)
            ctx.fillPath()

            ctx.addPath(pillPath)
            ctx.setStrokeColor(badgeBorderColor)
            ctx.setLineWidth(1.0 * scale)
            ctx.strokePath()

            ctx.textMatrix = .identity
            ctx.textPosition = CGPoint(
                x: pillX + padX - bounds.origin.x,
                y: pillY + padY - bounds.origin.y
            )
            CTLineDraw(line, ctx)
            ctx.restoreGState()
        }

        return ctx.makeImage()
    }

    /// 便捷重载：自动按图片尺寸估算逻辑屏幕坐标进行标注
    public static func annotate(image: CGImage, elements: [DiveUiElement]) -> CGImage? {
        annotate(
            image: image,
            elements: elements,
            screenWidth: Double(image.width),
            screenHeight: Double(image.height)
        )
    }

    /// 将 CGImage 编码为 PNG 并以 `0o600` 权限写入指定路径
    public static func writePng(image: CGImage, to fileURL: URL) throws {
        let dirURL = fileURL.deletingLastPathComponent()
        try FileManager.default.createDirectory(
            at: dirURL,
            withIntermediateDirectories: true,
            attributes: [.posixPermissions: 0o700]
        )

        let mutableData = NSMutableData()
        guard let dest = CGImageDestinationCreateWithData(
            mutableData,
            "public.png" as CFString,
            1,
            nil
        ) else {
            throw NSError(
                domain: "KeelDive.ScreenObserver",
                code: -1,
                userInfo: [NSLocalizedDescriptionKey: "无法创建 PNG 图像编码器"]
            )
        }
        CGImageDestinationAddImage(dest, image, nil)
        guard CGImageDestinationFinalize(dest) else {
            throw NSError(
                domain: "KeelDive.ScreenObserver",
                code: -2,
                userInfo: [NSLocalizedDescriptionKey: "PNG 图像编码落盘失败"]
            )
        }

        let created = FileManager.default.createFile(
            atPath: fileURL.path,
            contents: mutableData as Data,
            attributes: [.posixPermissions: 0o600]
        )
        if !created {
            throw NSError(
                domain: "KeelDive.ScreenObserver",
                code: -3,
                userInfo: [NSLocalizedDescriptionKey: "无法写入受限权限 PNG 文件：\(fileURL.path)"]
            )
        }
        try FileManager.default.setAttributes([.posixPermissions: 0o600], ofItemAtPath: fileURL.path)
    }
}

// MARK: - ScreenCaptureKit 按需抓屏观测器

/// 基于 macOS 14+ ScreenCaptureKit 的按需抓屏与变化门控观测器
public actor ScreenObserver {
    public struct CaptureOutcome: Sendable, Equatable {
        public let screenshotPath: String?
        public let frameChanged: Bool

        public init(screenshotPath: String?, frameChanged: Bool) {
            self.screenshotPath = screenshotPath
            self.frameChanged = frameChanged
        }
    }

    private var changeGate: FrameChangeGate
    private let outputDirectory: URL

    public init(
        changeGate: FrameChangeGate = FrameChangeGate(),
        outputDirectory: URL = SetOfMarkRenderer.defaultOutputDirectory
    ) {
        self.changeGate = changeGate
        self.outputDirectory = outputDirectory
    }

    /// 重置变化门控基线
    public func resetChangeGate() {
        changeGate.reset()
    }

    /// 执行一次按需抓屏：系统级剔除隐私黑名单应用 -> 变化门控 -> 可选 Set-of-Mark 标注 -> `0o600` 落盘
    public func capture(
        observationId: String,
        elements: [DiveUiElement],
        annotateSetOfMark: Bool,
        screenWidth: Double,
        screenHeight: Double,
        safetyPolicy: DiveSafetyPolicy
    ) async -> CaptureOutcome {
        // 无屏幕录制权限时安全返回，避免触发系统阻塞弹窗
        guard CGPreflightScreenCaptureAccess() else {
            return CaptureOutcome(screenshotPath: nil, frameChanged: false)
        }

        guard let rawImage = await captureDisplayExcludingPrivacyApps(safetyPolicy: safetyPolicy) else {
            return CaptureOutcome(screenshotPath: nil, frameChanged: false)
        }

        let gateResult = changeGate.evaluate(image: rawImage)
        guard gateResult.changed else {
            return CaptureOutcome(screenshotPath: nil, frameChanged: false)
        }

        let finalImage: CGImage
        if annotateSetOfMark, !elements.isEmpty,
           let annotated = SetOfMarkRenderer.annotate(
               image: rawImage,
               elements: elements,
               screenWidth: screenWidth,
               screenHeight: screenHeight
           )
        {
            finalImage = annotated
        } else {
            finalImage = rawImage
        }

        let safeId = observationId.replacingOccurrences(of: "/", with: "_")
        let targetURL = outputDirectory.appendingPathComponent("obs-\(safeId).png")
        do {
            try SetOfMarkRenderer.writePng(image: finalImage, to: targetURL)
            return CaptureOutcome(screenshotPath: targetURL.path, frameChanged: true)
        } catch {
            return CaptureOutcome(screenshotPath: nil, frameChanged: true)
        }
    }

    private func captureDisplayExcludingPrivacyApps(safetyPolicy: DiveSafetyPolicy) async -> CGImage? {
        do {
            let content = try await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: true)
            let mainDisplayId = CGMainDisplayID()
            guard let display = content.displays.first(where: { $0.displayID == mainDisplayId }) ?? content.displays.first else {
                return nil
            }

            // 在系统窗口合成层级直接排除所有隐私黑名单应用，不让敏感内容出现在截图中
            let excludedApps = content.applications.filter { app in
                safetyPolicy.isPrivacyBlocked(bundleId: app.bundleIdentifier)
            }
            let filter = SCContentFilter(
                display: display,
                excludingApplications: excludedApps,
                exceptingWindows: []
            )

            let config = SCStreamConfiguration()
            config.width = display.width
            config.height = display.height
            config.showsCursor = false
            config.scalesToFit = true

            return try await SCScreenshotManager.captureImage(contentFilter: filter, configuration: config)
        } catch {
            return nil
        }
    }
}
