// KeelSchemeHandler 安全解析与静态资源测试
// 校验目录穿越拦截（../, %2e%2e, 符号链接越界）、MIME Type 映射与 SPA 路由回退 index.html

import Foundation
import Testing
@testable import KeelCore

@Suite("KeelSchemeHandler 零端口静态资源安全测试")
struct SchemeHandlerTests {
    private func makeTempWebRoot() throws -> URL {
        let base = FileManager.default.temporaryDirectory
            .appendingPathComponent("keel-scheme-test-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: base, withIntermediateDirectories: true)
        let assets = base.appendingPathComponent("assets", isDirectory: true)
        try FileManager.default.createDirectory(at: assets, withIntermediateDirectories: true)

        try Data("<!doctype html><html><body>Keel UI</body></html>".utf8)
            .write(to: base.appendingPathComponent("index.html"))
        try Data("console.log('keel');".utf8)
            .write(to: assets.appendingPathComponent("main.js"))
        try Data("body { color: #fff; }".utf8)
            .write(to: assets.appendingPathComponent("style.css"))
        try Data("<svg></svg>".utf8)
            .write(to: assets.appendingPathComponent("logo.svg"))
        try Data([0x89, 0x50, 0x4E, 0x47])
            .write(to: assets.appendingPathComponent("icon.png"))
        try Data([0x77, 0x4F, 0x46, 0x32])
            .write(to: assets.appendingPathComponent("font.woff2"))
        try Data("{\"ok\":true}".utf8)
            .write(to: assets.appendingPathComponent("manifest.json"))

        return base
    }

    @Test("正常静态资源加载与 MIME Type 精确映射")
    func validResourcesAndMimeTypes() throws {
        let root = try makeTempWebRoot()
        defer { try? FileManager.default.removeItem(at: root) }

        let resolver = KeelStaticResourceResolver(rootDirectory: root)

        let rootIndex = try resolver.resolve(url: URL(string: "keel-ui://app/")!)
        #expect(rootIndex.mimeType == "text/html; charset=utf-8")
        #expect(!rootIndex.isSpaFallback)
        #expect(String(decoding: rootIndex.data, as: UTF8.self).contains("Keel UI"))

        let embeddedIndex = try resolver.resolve(url: URL(string: "keel-ui://app/?embed=1")!)
        #expect(embeddedIndex.mimeType == "text/html; charset=utf-8")
        #expect(!embeddedIndex.isSpaFallback)
        #expect(String(decoding: embeddedIndex.data, as: UTF8.self).contains("Keel UI"))

        let js = try resolver.resolve(url: URL(string: "keel-ui://app/assets/main.js")!)
        #expect(js.mimeType == "application/javascript; charset=utf-8")
        #expect(!js.isSpaFallback)

        let css = try resolver.resolve(url: URL(string: "keel-ui://app/assets/style.css")!)
        #expect(css.mimeType == "text/css; charset=utf-8")

        let svg = try resolver.resolve(url: URL(string: "keel-ui://app/assets/logo.svg")!)
        #expect(svg.mimeType == "image/svg+xml")

        let png = try resolver.resolve(url: URL(string: "keel-ui://app/assets/icon.png")!)
        #expect(png.mimeType == "image/png")

        let woff2 = try resolver.resolve(url: URL(string: "keel-ui://app/assets/font.woff2")!)
        #expect(woff2.mimeType == "font/woff2")

        let json = try resolver.resolve(url: URL(string: "keel-ui://app/assets/manifest.json")!)
        #expect(json.mimeType == "application/json; charset=utf-8")
    }

    @Test("SPA 前端路由自动回退 index.html，缺失静态资产后缀返回 404")
    func spaFallbackAndMissingExplicitAsset() throws {
        let root = try makeTempWebRoot()
        defer { try? FileManager.default.removeItem(at: root) }

        let resolver = KeelStaticResourceResolver(rootDirectory: root)

        // 无扩展名的前端路由（如 /review/wt-1）应回退 index.html
        let spaRoute = try resolver.resolve(url: URL(string: "keel-ui://app/review/wt-1")!)
        #expect(spaRoute.isSpaFallback)
        #expect(spaRoute.mimeType == "text/html; charset=utf-8")
        #expect(String(decoding: spaRoute.data, as: UTF8.self).contains("Keel UI"))

        // 显式缺失的 .js 资源不得回退 HTML
        #expect(throws: SchemeResourceError.notFound("assets/missing.js")) {
            _ = try resolver.resolve(url: URL(string: "keel-ui://app/assets/missing.js")!)
        }
    }

    @Test("严格拦截 ../ 路径穿越、URL 编码穿越与符号链接逃逸")
    func pathTraversalProtection() throws {
        let root = try makeTempWebRoot()
        defer { try? FileManager.default.removeItem(at: root) }

        // 在 root 外部创建一个敏感测试文件以及一个指向外部的符号链接
        let secretFile = FileManager.default.temporaryDirectory
            .appendingPathComponent("keel-outside-secret-\(UUID().uuidString).txt")
        try Data("TOP_SECRET".utf8).write(to: secretFile)
        defer { try? FileManager.default.removeItem(at: secretFile) }

        let symlinkPath = root.appendingPathComponent("escape.txt")
        try FileManager.default.createSymbolicLink(at: symlinkPath, withDestinationURL: secretFile)

        let resolver = KeelStaticResourceResolver(rootDirectory: root)

        let attackURLs = [
            "keel-ui://app/../../etc/passwd",
            "keel-ui://app/assets/../../etc/passwd",
            "keel-ui://app/%2e%2e/%2e%2e/etc/passwd",
            "keel-ui://app/%252e%252e/etc/passwd",
            "keel-ui://app/escape.txt",
        ]

        for raw in attackURLs {
            let url = URL(string: raw)!
            do {
                _ = try resolver.resolve(url: url)
                Issue.record("预期拦截恶意路径穿越请求，但竟放行了: \(raw)")
            } catch SchemeResourceError.pathTraversalRejected {
                // 预期拦截成功
            } catch {
                Issue.record("拦截错误类型不符合预期 (\(raw)): \(error)")
            }
        }

        // 非 keel-ui scheme 也必须拒绝
        #expect(throws: SchemeResourceError.invalidScheme("http")) {
            _ = try resolver.resolve(url: URL(string: "http://app/index.html")!)
        }
    }

    @MainActor
    @Test("KeelBrandIcon 矢量图标在各尺寸下正确渲染非空位图")
    func brandIconVectorRendering() throws {
        let tile = KeelBrandIcon.tileImage(size: 64)
        #expect(tile.size.width == 64)
        #expect(tile.size.height == 64)
        #expect(tile.tiffRepresentation != nil)

        let mark = KeelBrandIcon.markImage(size: 24)
        #expect(mark.size.width == 24)
        #expect(mark.size.height == 24)
        #expect(mark.tiffRepresentation != nil)

        let appIcon = KeelBrandIcon.appIconImage(size: 128)
        #expect(appIcon.size.width == 128)
        #expect(appIcon.tiffRepresentation != nil)
    }
}
