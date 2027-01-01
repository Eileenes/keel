// KeelApp 可执行入口
// 支持 `--smoke-test` 无头配置与核心组件自检模式，方便 CI 与命令行快速验收。

import AppKit
import Foundation
import KeelCore

@MainActor
private func runSmokeTestAndExit() -> Never {
    let socketPath = KeelPaths.defaultSocketPath
    let backend = TerminalBackendKind.current
    let webRoot = KeelStaticResourceResolver.discoverDefaultWebRoot()
    let (daemonBin, _) = DaemonLauncher.locateDaemonBinary()
    let schemeHandler = KeelSchemeHandler()
    _ = schemeHandler

    // 验证 9 字节帧头与 1 MiB 限制常量
    let heartbeat = Frame.heartbeat(timestampMs: 1_767_225_600_123)
    let encoded = (try? FrameCodec.encode(heartbeat)) ?? Data()
    let decoded = try? FrameCodec.decodeExact(encoded)
    precondition(decoded == heartbeat, "Smoke test 帧编解码校验失败")
    precondition(FrameHeader.maxPayloadLength == 1_048_576, "Smoke test 最大帧长校验失败")

    // 验证无头自检安全：GlobalHotKeyManager 与 VoiceInputController 不得弹窗阻塞或崩溃
    let hotKeyManager = GlobalHotKeyManager()
    let registeredInSmokeTest = hotKeyManager.register {}
    precondition(!registeredInSmokeTest, "Smoke test 模式下 GlobalHotKeyManager 必须安全跳过热键注册")
    hotKeyManager.unregister()

    let voiceController = VoiceInputController()
    voiceController.stopListening()

    print("KeelApp --smoke-test 自检通过")
    print("  终端后端: \(backend.rawValue)")
    print("  UDS Socket: \(socketPath)")
    print("  Web UI 目录: \(webRoot?.path ?? "未构建（将使用 keel-ui:// 内联引导页）")")
    print("  keel-daemon: \(daemonBin ?? "未发现（等待构建后自动拉起）")")
    exit(0)
}

@MainActor
private func launchKeelApp() {
    if CommandLine.arguments.contains("--smoke-test") {
        runSmokeTestAndExit()
    }

    let app = NSApplication.shared
    app.setActivationPolicy(.regular)
    let delegate = AppDelegate()
    app.delegate = delegate
    app.run()
}

MainActor.assumeIsolated {
    launchKeelApp()
}
