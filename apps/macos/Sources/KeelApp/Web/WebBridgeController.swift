// WKWebView 零端口桥接控制器
// 注册自定义 keel-ui:// Scheme 与 window.webkit.messageHandlers.keelBridge，
// 将 Web UI 的 JSON-RPC 请求透明转发至 UdsClient，并将响应及服务端 Push 事件通过 window.__keelReceive(...) 回传。

import AppKit
import Foundation
import KeelCore
import WebKit

/// 打破 WKUserContentController 对 ScriptMessageHandler 的强引用循环
@MainActor
private final class WeakScriptMessageHandler: NSObject, WKScriptMessageHandler {
    private weak var target: WebBridgeController?

    init(target: WebBridgeController) {
        self.target = target
        super.init()
    }

    func userContentController(
        _ userContentController: WKUserContentController,
        didReceive message: WKScriptMessage
    ) {
        target?.handleScriptMessage(message)
    }
}

/// 单实例 WKWebView 混合页面控制器（承载 Diff 红笔审阅、看板、MCP 账单与赛马对比界面）
@MainActor
public final class WebBridgeController: NSViewController {
    private let udsClient: UdsClient
    private let schemeHandler: KeelSchemeHandler
    private(set) var webView: WKWebView!
    private var isPageLoaded = false
    private var pendingRoutePayload: JSONValue?

    /// 拦截 `ui.focus_terminal` 回调，通知原生壳切换到指定 Worktree/会话终端
    public var onFocusTerminalRequest: (@MainActor (_ worktreeId: String?, _ sessionId: String?, _ streamId: UInt32?) -> Void)?

    public init(udsClient: UdsClient, schemeHandler: KeelSchemeHandler = KeelSchemeHandler()) {
        self.udsClient = udsClient
        self.schemeHandler = schemeHandler
        super.init(nibName: nil, bundle: nil)
    }

    @available(*, unavailable)
    public required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    public override func loadView() {
        let config = WKWebViewConfiguration()
        config.setURLSchemeHandler(schemeHandler, forURLScheme: KeelStaticResourceResolver.scheme)

        let userContent = WKUserContentController()
        userContent.add(WeakScriptMessageHandler(target: self), name: "keelBridge")

        // 注入标准桥接脚本：提供 window.__keelReceive 默认分发与 window.keelBridge 辅助封装
        let bootstrapScript = WKUserScript(
            source: Self.bridgeBootstrapJS,
            injectionTime: .atDocumentStart,
            forMainFrameOnly: true
        )
        userContent.addUserScript(bootstrapScript)
        config.userContentController = userContent
        config.preferences.setValue(true, forKey: "developerExtrasEnabled")

        let webView = WKWebView(frame: .zero, configuration: config)
        webView.navigationDelegate = self
        webView.setValue(false, forKey: "drawsBackground")
        webView.underPageBackgroundColor = NSColor(srgbRed: 0.043, green: 0.047, blue: 0.059, alpha: 1.0)
        self.webView = webView
        self.view = webView
    }

    public override func viewDidLoad() {
        super.viewDidLoad()
        loadInitialRoute()
    }

    /// 加载初始 `keel-ui://app/?embed=1` 页面（告知 Web UI 当前处于原生壳嵌入模式，避免双重侧边栏）
    public func loadInitialRoute(path: String = "/?embed=1") {
        let normalized = path.hasPrefix("/") ? path : "/\(path)"
        if let url = URL(string: "keel-ui://app\(normalized)") {
            webView.load(URLRequest(url: url))
        }
    }

    /// 导航到指定前端视图（与 Web UI `NativeNavigateMessage` 契约严格一致：`kanban` / `diff` / `race`）
    public func navigateTo(view: String, worktreeId: String? = nil, raceId: String? = nil) {
        var payloadObj: [String: JSONValue] = [
            "type": .string("navigate"),
            "view": .string(view),
        ]
        if let worktreeId {
            payloadObj["worktree_id"] = .string(worktreeId)
        }
        if let raceId {
            payloadObj["race_id"] = .string(raceId)
        }
        let payload = JSONValue.object(payloadObj)
        if isPageLoaded {
            deliverJsonToWeb(payload)
        } else {
            pendingRoutePayload = payload
        }
    }

    /// 将 Daemon 主动推送的 `event.*` 事件转发到 Web UI（通过 `window.__keelReceive(...)`）
    public func forwardServerEvent(_ notification: RpcNotification) {
        guard isPageLoaded else { return }
        pushNotificationToWeb(notification)
    }

    /// 处理 JS 端通过 `window.webkit.messageHandlers.keelBridge.postMessage(...)` 发来的 JSON-RPC 请求
    fileprivate func handleScriptMessage(_ message: WKScriptMessage) {
        guard let bodyData = extractMessageData(from: message.body) else {
            return
        }

        guard let rawJson = try? JSONDecoder().decode(JSONValue.self, from: bodyData),
              case .object(let obj) = rawJson,
              let method = obj["method"]?.stringValue
        else {
            return
        }

        let rpcId = obj["id"]
        let params = obj["params"]

        // 拦截原生外壳专属 UI 控制方法
        if method == "ui.focus_terminal" {
            let worktreeId = params?.objectValue?["worktree_id"]?.stringValue
            let sessionId = params?.objectValue?["session_id"]?.stringValue
            let streamId = params?.objectValue?["stream_id"]?.int64Value.flatMap { UInt32(exactly: $0) }
            onFocusTerminalRequest?(worktreeId, sessionId, streamId)
            if let rpcId {
                sendRpcResultToWeb(id: rpcId, result: .object(["focused": .bool(true)]))
            }
            return
        }

        // 透明转发给 UdsClient
        Task { @MainActor [weak self] in
            guard let self else { return }
            do {
                let result = try await self.udsClient.call(method: method, params: params)
                if let rpcId {
                    self.sendRpcResultToWeb(id: rpcId, result: result)
                }
            } catch let rpcError as RpcError {
                if let rpcId {
                    self.sendRpcErrorToWeb(id: rpcId, code: rpcError.code, message: rpcError.message, data: rpcError.data)
                }
            } catch {
                if let rpcId {
                    self.sendRpcErrorToWeb(
                        id: rpcId,
                        code: RpcConstants.ErrorCode.internalError,
                        message: error.localizedDescription,
                        data: nil
                    )
                }
            }
        }
    }

    private func extractMessageData(from body: Any) -> Data? {
        if let str = body as? String {
            return Data(str.utf8)
        }
        if JSONSerialization.isValidJSONObject(body),
           let data = try? JSONSerialization.data(withJSONObject: body)
        {
            return data
        }
        return nil
    }

    private func sendRpcResultToWeb(id: JSONValue, result: JSONValue) {
        let payload: JSONValue = .object([
            "jsonrpc": .string(RpcConstants.version),
            "id": id,
            "result": result,
        ])
        deliverJsonToWeb(payload)
    }

    private func sendRpcErrorToWeb(id: JSONValue, code: Int32, message: String, data: JSONValue?) {
        var errObj: [String: JSONValue] = [
            "code": .integer(Int64(code)),
            "message": .string(message),
        ]
        if let data {
            errObj["data"] = data
        }
        let payload: JSONValue = .object([
            "jsonrpc": .string(RpcConstants.version),
            "id": id,
            "error": .object(errObj),
        ])
        deliverJsonToWeb(payload)
    }

    private func pushNotificationToWeb(_ notification: RpcNotification) {
        guard let encoded = try? JSONEncoder().encode(notification),
              let jsonText = String(data: encoded, encoding: .utf8)
        else { return }
        evaluateReceiveScript(jsonText: jsonText)
    }

    private func deliverJsonToWeb(_ value: JSONValue) {
        guard let encoded = try? JSONEncoder().encode(value),
              let jsonText = String(data: encoded, encoding: .utf8)
        else { return }
        evaluateReceiveScript(jsonText: jsonText)
    }

    private func evaluateReceiveScript(jsonText: String) {
        // jsonText 为合法 JSON 对象，直接作为 JS 对象字面量传入 __keelReceive 避免双重转义问题
        let script = "if (typeof window.__keelReceive === 'function') { window.__keelReceive(\(jsonText)); }"
        webView.evaluateJavaScript(script, completionHandler: nil)
    }

    private static let bridgeBootstrapJS = """
    (function() {
      if (window.__keelBridgeInitialized) return;
      window.__keelBridgeInitialized = true;
      const pending = new Map();
      const listeners = new Set();
      let seq = 1;

      if (typeof window.__keelReceive !== 'function') {
        window.__keelReceive = function(msg) {
          if (msg && msg.id !== undefined && msg.id !== null && pending.has(msg.id)) {
            const entry = pending.get(msg.id);
            pending.delete(msg.id);
            if (msg.error) {
              entry.reject(msg.error);
            } else {
              entry.resolve(msg.result);
            }
            return;
          }
          for (const fn of listeners) {
            try { fn(msg); } catch (_) {}
          }
          window.dispatchEvent(new CustomEvent('keel:message', { detail: msg }));
        };
      }

      window.keelBridge = {
        call: function(method, params) {
          return new Promise(function(resolve, reject) {
            const id = 'web-' + (seq++);
            pending.set(id, { resolve: resolve, reject: reject });
            window.webkit.messageHandlers.keelBridge.postMessage({
              jsonrpc: '2.0',
              id: id,
              method: method,
              params: params || null
            });
          });
        },
        onEvent: function(cb) {
          listeners.add(cb);
          return function() { listeners.delete(cb); };
        }
      };
    })();
    """
}

extension WebBridgeController: WKNavigationDelegate {
    public func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        isPageLoaded = true
        if let pending = pendingRoutePayload {
            pendingRoutePayload = nil
            deliverJsonToWeb(pending)
        }
    }

    public func webView(
        _ webView: WKWebView,
        decidePolicyFor navigationAction: WKNavigationAction,
        decisionHandler: @escaping @MainActor @Sendable (WKNavigationActionPolicy) -> Void
    ) {
        guard let url = navigationAction.request.url else {
            decisionHandler(.cancel)
            return
        }
        // 安全限制：仅允许加载 keel-ui:// 内部页面，外部 http(s) 链接交由系统浏览器打开
        if url.scheme?.lowercased() == KeelStaticResourceResolver.scheme {
            decisionHandler(.allow)
        } else if url.scheme?.lowercased() == "https" || url.scheme?.lowercased() == "http" {
            NSWorkspace.shared.open(url)
            decisionHandler(.cancel)
        } else {
            decisionHandler(.cancel)
        }
    }
}
