// Keel 自定义 WKURLSchemeHandler (`keel-ui://`)
// 严格遵循零端口安全原则：直接从本地磁盘/App Bundle 内存读取静态前端资产喂给 WKWebView，绝不启动任何本地 HTTP Server。

import Foundation
import WebKit

/// 静态资源解析错误
public enum SchemeResourceError: Error, Equatable, Sendable, LocalizedError {
    /// 请求 URL Scheme 不是 keel-ui
    case invalidScheme(String?)
    /// 检测到目录穿越攻击（如 `..` 或越界符号链接）
    case pathTraversalRejected(String)
    /// 未配置或未找到前端构建目录
    case webRootUnavailable
    /// 目标文件不存在
    case notFound(String)

    public var errorDescription: String? {
        switch self {
        case .invalidScheme(let scheme):
            return "非法的 URL Scheme: \(scheme ?? "nil")，期望 keel-ui"
        case .pathTraversalRejected(let path):
            return "安全策略已拦截路径穿越请求: \(path)"
        case .webRootUnavailable:
            return "未找到 Web UI 静态资源目录"
        case .notFound(let path):
            return "静态资源不存在: \(path)"
        }
    }
}

/// 解析后的静态资源载荷
public struct ResolvedWebResource: Equatable, Sendable {
    public let data: Data
    public let mimeType: String
    public let fileURL: URL
    public let isSpaFallback: Bool

    public init(data: Data, mimeType: String, fileURL: URL, isSpaFallback: Bool) {
        self.data = data
        self.mimeType = mimeType
        self.fileURL = fileURL
        self.isSpaFallback = isSpaFallback
    }
}

/// 独立可测的 `keel-ui://` 静态资源安全解析器
public struct KeelStaticResourceResolver: Sendable {
    public static let scheme = "keel-ui"

    /// 常见静态资源后缀（缺失时应返回 404，而非回退到 index.html）
    private static let explicitAssetExtensions: Set<String> = [
        "js", "mjs", "cjs", "css", "svg", "png", "jpg", "jpeg", "gif", "webp", "ico",
        "woff", "woff2", "ttf", "otf", "eot", "json", "map", "wasm", "txt", "xml",
    ]

    public let rootDirectory: URL?

    public init(rootDirectory: URL? = nil) {
        if let rootDirectory {
            self.rootDirectory = rootDirectory.standardizedFileURL.resolvingSymlinksInPath()
        } else {
            self.rootDirectory = Self.discoverDefaultWebRoot()
        }
    }

    /// 按优先级定位 Web UI 静态产物目录：
    /// 1. 环境变量 `KEEL_DEV_WEB_DIR`
    /// 2. `Bundle.main/Contents/Resources/web-ui`
    /// 3. 开发态向上查找 `apps/web-ui/dist`
    public static func discoverDefaultWebRoot(
        environment: [String: String] = ProcessInfo.processInfo.environment,
        bundleResourceURL: URL? = Bundle.main.resourceURL,
        currentDirectoryPath: String = FileManager.default.currentDirectoryPath
    ) -> URL? {
        let fm = FileManager.default
        var candidates: [URL] = []

        if let devDir = environment["KEEL_DEV_WEB_DIR"]?.trimmingCharacters(in: .whitespacesAndNewlines),
           !devDir.isEmpty
        {
            candidates.append(URL(fileURLWithPath: (devDir as NSString).expandingTildeInPath, isDirectory: true))
        }

        if let resURL = bundleResourceURL {
            candidates.append(resURL.appendingPathComponent("web-ui", isDirectory: true))
        }

        var searchRoots: [URL] = [
            URL(fileURLWithPath: currentDirectoryPath, isDirectory: true),
            Bundle.main.bundleURL.deletingLastPathComponent(),
        ]
        if let execURL = Bundle.main.executableURL {
            searchRoots.append(execURL.deletingLastPathComponent())
        }

        for start in searchRoots {
            var cursor = start.standardizedFileURL
            for _ in 0..<8 {
                candidates.append(cursor.appendingPathComponent("apps/web-ui/dist", isDirectory: true))
                let parent = cursor.deletingLastPathComponent()
                if parent.path == cursor.path { break }
                cursor = parent
            }
        }

        for dir in candidates {
            var isDir: ObjCBool = false
            if fm.fileExists(atPath: dir.path, isDirectory: &isDir), isDir.boolValue {
                return dir.standardizedFileURL.resolvingSymlinksInPath()
            }
        }
        return nil
    }

    /// 根据文件扩展名返回准确的 MIME Type
    public static func mimeType(forPathExtension ext: String) -> String {
        switch ext.lowercased() {
        case "html", "htm":
            return "text/html; charset=utf-8"
        case "js", "mjs", "cjs":
            return "application/javascript; charset=utf-8"
        case "css":
            return "text/css; charset=utf-8"
        case "svg":
            return "image/svg+xml"
        case "png":
            return "image/png"
        case "jpg", "jpeg":
            return "image/jpeg"
        case "webp":
            return "image/webp"
        case "gif":
            return "image/gif"
        case "ico":
            return "image/x-icon"
        case "woff":
            return "font/woff"
        case "woff2":
            return "font/woff2"
        case "ttf":
            return "font/ttf"
        case "json", "map":
            return "application/json; charset=utf-8"
        case "wasm":
            return "application/wasm"
        case "txt":
            return "text/plain; charset=utf-8"
        default:
            return "application/octet-stream"
        }
    }

    /// 安全校验路径并从静态根目录读取文件（含 SPA `index.html` 路由回退）
    public func resolve(url: URL) throws -> ResolvedWebResource {
        guard url.scheme?.lowercased() == Self.scheme else {
            throw SchemeResourceError.invalidScheme(url.scheme)
        }

        // 在任何 URL 归一化之前，拦截原始串或解码串中的 `..`、反斜杠或空字节路径穿越特征
        try validateRawPathSafety(url: url)

        guard let rootDir = rootDirectory else {
            throw SchemeResourceError.webRootUnavailable
        }

        let canonicalRoot = rootDir.standardizedFileURL.resolvingSymlinksInPath()
        let canonicalRootPath = canonicalRoot.path
        let rootPrefix = canonicalRootPath.hasSuffix("/") ? canonicalRootPath : canonicalRootPath + "/"

        // 剥离开头斜杠，如 "/assets/app.js" -> "assets/app.js"
        let rawPath = url.path
        let trimmed = rawPath.trimmingCharacters(in: CharacterSet(charactersIn: "/"))

        let fm = FileManager.default
        if trimmed.isEmpty {
            let indexURL = canonicalRoot.appendingPathComponent("index.html").resolvingSymlinksInPath()
            guard indexURL.path.hasPrefix(rootPrefix) else {
                throw SchemeResourceError.pathTraversalRejected(url.absoluteString)
            }
            guard let data = try? Data(contentsOf: indexURL) else {
                throw SchemeResourceError.notFound("index.html")
            }
            return ResolvedWebResource(
                data: data,
                mimeType: Self.mimeType(forPathExtension: "html"),
                fileURL: indexURL,
                isSpaFallback: false
            )
        }

        // 逐段拼接并校验，确保没有任何 ".." 或空片段
        let segments = trimmed.split(separator: "/", omittingEmptySubsequences: true).map(String.init)
        for seg in segments {
            if seg == "." || seg == ".." || seg.contains("\\") || seg.contains("\0") {
                throw SchemeResourceError.pathTraversalRejected(url.absoluteString)
            }
        }

        var candidate = canonicalRoot
        for seg in segments {
            candidate.appendPathComponent(seg)
        }
        let resolvedCandidate = candidate.standardizedFileURL.resolvingSymlinksInPath()

        // 严格防符号链接逃逸根目录
        guard resolvedCandidate.path.hasPrefix(rootPrefix) else {
            throw SchemeResourceError.pathTraversalRejected(url.absoluteString)
        }

        var isDir: ObjCBool = false
        if fm.fileExists(atPath: resolvedCandidate.path, isDirectory: &isDir), !isDir.boolValue {
            let data = try Data(contentsOf: resolvedCandidate)
            let mime = Self.mimeType(forPathExtension: resolvedCandidate.pathExtension)
            return ResolvedWebResource(data: data, mimeType: mime, fileURL: resolvedCandidate, isSpaFallback: false)
        }

        // 若是显式资源扩展名（如缺失的 .js/.css/.png），直接报 404，不回退到 HTML
        let ext = resolvedCandidate.pathExtension.lowercased()
        if !ext.isEmpty && Self.explicitAssetExtensions.contains(ext) {
            throw SchemeResourceError.notFound(trimmed)
        }

        // SPA 前端路由回退到 index.html
        let indexURL = canonicalRoot.appendingPathComponent("index.html").resolvingSymlinksInPath()
        guard indexURL.path.hasPrefix(rootPrefix) else {
            throw SchemeResourceError.pathTraversalRejected(url.absoluteString)
        }
        guard fm.fileExists(atPath: indexURL.path), let indexData = try? Data(contentsOf: indexURL) else {
            throw SchemeResourceError.notFound(trimmed)
        }
        return ResolvedWebResource(
            data: indexData,
            mimeType: Self.mimeType(forPathExtension: "html"),
            fileURL: indexURL,
            isSpaFallback: true
        )
    }

    private func validateRawPathSafety(url: URL) throws {
        let raw = url.absoluteString
        let decoded = raw.removingPercentEncoding ?? raw
        let doubleDecoded = decoded.removingPercentEncoding ?? decoded

        for candidate in [raw, decoded, doubleDecoded] {
            if candidate.contains("\0") || candidate.contains("\\") {
                throw SchemeResourceError.pathTraversalRejected(raw)
            }
            // 提取 scheme://host 之后的路径部分检查是否出现 ".." 片段
            let pathPart: String
            if let schemeRange = candidate.range(of: "://") {
                let afterScheme = candidate[schemeRange.upperBound...]
                if let slashIdx = afterScheme.firstIndex(of: "/") {
                    pathPart = String(afterScheme[slashIdx...])
                } else {
                    pathPart = ""
                }
            } else {
                pathPart = candidate
            }
            let rawSegments = pathPart.split(separator: "?")[0]
                .split(separator: "#")[0]
                .split(separator: "/")
            if rawSegments.contains("..") {
                throw SchemeResourceError.pathTraversalRejected(raw)
            }
        }
    }
}

/// WKWebView 自定义 `keel-ui://` URL Scheme 处理器
@MainActor
public final class KeelSchemeHandler: NSObject, WKURLSchemeHandler {
    private let resolver: KeelStaticResourceResolver

    public init(rootDirectory: URL? = nil) {
        self.resolver = KeelStaticResourceResolver(rootDirectory: rootDirectory)
        super.init()
    }

    public init(resolver: KeelStaticResourceResolver) {
        self.resolver = resolver
        super.init()
    }

    /// 对外暴露资源解析方法以便测试与诊断
    public func resolveResource(for url: URL) throws -> ResolvedWebResource {
        try resolver.resolve(url: url)
    }

    public func webView(_ webView: WKWebView, start urlSchemeTask: any WKURLSchemeTask) {
        guard let url = urlSchemeTask.request.url else {
            urlSchemeTask.didFailWithError(SchemeResourceError.notFound("empty-url"))
            return
        }

        do {
            let resource = try resolver.resolve(url: url)
            respond(
                task: urlSchemeTask,
                url: url,
                statusCode: 200,
                mimeType: resource.mimeType,
                data: resource.data
            )
        } catch SchemeResourceError.pathTraversalRejected {
            let body = Data("403 Forbidden: Path traversal rejected".utf8)
            respond(
                task: urlSchemeTask,
                url: url,
                statusCode: 403,
                mimeType: "text/plain; charset=utf-8",
                data: body
            )
        } catch SchemeResourceError.webRootUnavailable {
            // 当本地尚无 Web 构建产物时提供友好内联引导页，保证原生混合壳可用
            let html = Self.offlineFallbackHTML
            respond(
                task: urlSchemeTask,
                url: url,
                statusCode: 200,
                mimeType: "text/html; charset=utf-8",
                data: Data(html.utf8)
            )
        } catch {
            let body = Data("404 Not Found: \(error.localizedDescription)".utf8)
            respond(
                task: urlSchemeTask,
                url: url,
                statusCode: 404,
                mimeType: "text/plain; charset=utf-8",
                data: body
            )
        }
    }

    public func webView(_ webView: WKWebView, stop urlSchemeTask: any WKURLSchemeTask) {
        // 本地静态读取同步完成，无需额外取消逻辑
    }

    private func respond(
        task: any WKURLSchemeTask,
        url: URL,
        statusCode: Int,
        mimeType: String,
        data: Data
    ) {
        let headers: [String: String] = [
            "Content-Type": mimeType,
            "Content-Length": "\(data.count)",
            "Cache-Control": "no-cache",
            "X-Content-Type-Options": "nosniff",
        ]
        if let response = HTTPURLResponse(
            url: url,
            statusCode: statusCode,
            httpVersion: "HTTP/1.1",
            headerFields: headers
        ) {
            task.didReceive(response)
            task.didReceive(data)
            task.didFinish()
        } else {
            task.didFailWithError(SchemeResourceError.notFound(url.absoluteString))
        }
    }

    private static let offlineFallbackHTML = """
    <!DOCTYPE html>
    <html lang="zh-CN">
    <head>
      <meta charset="UTF-8" />
      <title>Keel Web UI 离线引导</title>
      <style>
        body {
          margin: 0; font-family: -apple-system, BlinkMacSystemFont, "SF Pro Text", sans-serif;
          background: #0b0d12; color: #e6ecf5; display: flex; align-items: center;
          justify-content: center; height: 100vh;
        }
        .card {
          max-width: 520px; padding: 28px 32px; border-radius: 10px;
          background: #141821; border: 1px solid rgba(255,255,255,0.08); box-shadow: 0 16px 40px rgba(0,0,0,0.45);
        }
        h2 { margin: 0 0 12px; font-size: 17px; color: #f8fafc; }
        p { margin: 8px 0; font-size: 13px; line-height: 1.65; color: #8f9bb0; }
        code {
          display: inline-block; padding: 2px 6px; border-radius: 4px;
          background: #0c0f15; color: #7dd3fc; font-family: ui-monospace, Menlo, monospace;
        }
        .meta {
          font-size: 12px; color: #7dd3fc; font-family: ui-monospace, Menlo, monospace;
        }
      </style>
    </head>
    <body>
      <div class="card">
        <div style="display:flex;align-items:center;gap:10px;margin-bottom:14px;">
          <svg width="28" height="28" viewBox="0 0 512 512" fill="none" xmlns="http://www.w3.org/2000/svg">
            <rect width="512" height="512" rx="116" fill="#0f1522"/>
            <rect x="4" y="4" width="504" height="504" rx="112" stroke="rgba(148,184,230,0.22)" stroke-width="8"/>
            <path d="M 238 74 C 168 142 114 228 88 334 L 154 362 C 174 288 204 226 238 178 Z" fill="#dce4ef"/>
            <path d="M 274 74 C 344 142 398 228 424 334 L 358 362 C 338 288 308 226 274 178 Z" fill="#38bdf8"/>
            <path d="M 256 208 L 292 292 L 256 442 L 220 292 Z" fill="#2563eb"/>
            <path d="M 256 208 L 256 442 L 220 292 Z" fill="#ffffff" fill-opacity="0.28"/>
          </svg>
          <div class="meta">keel-ui:// · 0 监听端口</div>
        </div>
        <h2>Web UI 静态产物尚未构建</h2>
        <p>当前未在 Bundle 或 <code>apps/web-ui/dist</code> 找到前端构建产物。</p>
        <p>请在项目根目录运行 <code>make build-web</code>，或设置环境变量 <code>KEEL_DEV_WEB_DIR</code> 后刷新界面。</p>
      </div>
    </body>
    </html>
    """
}
