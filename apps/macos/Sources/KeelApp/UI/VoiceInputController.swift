// Keel Apple 原生语音输入控制器（AVFoundation + SFSpeechRecognizer）
// 100% 采用 macOS 原生语音识别框架（zh-CN），零 OpenAI / 第三方 API 依赖；
// 无头/测试模式或权限不足时安全退避并返回温和中文提示，绝不弹窗阻塞或崩溃。

@preconcurrency import AVFoundation
import Foundation
@preconcurrency import Speech

/// 线程安全的音频缓冲区投喂桥接器（隔离 CoreAudio 实时渲染线程与 MainActor）
private final class SpeechAudioBufferSink: @unchecked Sendable {
    private let lock = NSLock()
    private var request: SFSpeechAudioBufferRecognitionRequest?

    func bind(_ newRequest: SFSpeechAudioBufferRecognitionRequest?) {
        lock.withLock {
            request = newRequest
        }
    }

    func append(_ buffer: AVAudioPCMBuffer) {
        let req = lock.withLock { request }
        req?.append(buffer)
    }

    func finishAndClear() {
        let req = lock.withLock { () -> SFSpeechAudioBufferRecognitionRequest? in
            let current = request
            request = nil
            return current
        }
        req?.endAudio()
    }
}

/// 基于 `AVAudioEngine` 与 `SFSpeechRecognizer` 的切换/按住说话控制器
@MainActor
public final class VoiceInputController {
    /// 当前语音识别会话状态
    public enum State: Equatable, Sendable {
        case idle
        case requestingPermission
        case listening
        case unavailable(String)
    }

    private let localeIdentifier: String
    private let bufferSink = SpeechAudioBufferSink()

    private nonisolated(unsafe) var audioEngine: AVAudioEngine?
    private var speechRecognizer: SFSpeechRecognizer?
    private var recognitionRequest: SFSpeechAudioBufferRecognitionRequest?
    private var recognitionTask: SFSpeechRecognitionTask?
    private var activeSessionToken: UUID?

    public private(set) var state: State = .idle {
        didSet {
            if state != oldValue {
                onStateChanged?(state)
            }
        }
    }

    /// 状态变更回调
    public var onStateChanged: (@MainActor (State) -> Void)?
    /// 识别文本更新回调（参数：当前识别全文，是否最终结束）
    public var onTranscriptUpdate: (@MainActor (String, Bool) -> Void)?
    /// 温和中文错误/权限提示回调
    public var onNoticeMessage: (@MainActor (String) -> Void)?

    public init(localeIdentifier: String = "zh-CN") {
        self.localeIdentifier = localeIdentifier
    }

    deinit {
        bufferSink.finishAndClear()
        if let engine = audioEngine, engine.isRunning {
            engine.stop()
            engine.inputNode.removeTap(onBus: 0)
        }
    }

    /// 切换开始/停止语音输入
    public func toggleListening() {
        switch state {
        case .listening, .requestingPermission:
            stopListening()
        case .idle, .unavailable:
            Task { @MainActor [weak self] in
                await self?.startListening()
            }
        }
    }

    /// 主动开始本地/原生语音识别（零第三方 API、零 OpenAI 依赖）
    public func startListening() async {
        // 无头 / smoke-test / 单元测试环境中安全跳过系统麦克风与语音权限弹窗
        if GlobalHotKeyManager.isHeadlessOrTestEnvironment() {
            let msg = "无头或测试环境下已跳过麦克风语音权限请求。"
            state = .unavailable(msg)
            onNoticeMessage?(msg)
            return
        }

        if state == .listening || state == .requestingPermission {
            return
        }

        state = .requestingPermission

        // 1. 检查语音识别权限
        let speechAllowed = await ensureSpeechAuthorization()
        guard speechAllowed else {
            let msg = "语音识别权限未开启，请在「系统设置 → 隐私与安全性 → 语音识别」中允许 Keel。"
            state = .unavailable(msg)
            onNoticeMessage?(msg)
            return
        }

        // 2. 检查麦克风录制权限
        let micAllowed = await ensureMicrophoneAuthorization()
        guard micAllowed else {
            let msg = "麦克风权限未开启，请在「系统设置 → 隐私与安全性 → 麦克风」中允许 Keel。"
            state = .unavailable(msg)
            onNoticeMessage?(msg)
            return
        }

        // 3. 初始化 Apple 原生 zh-CN 语音识别器
        let recognizer = SFSpeechRecognizer(locale: Locale(identifier: localeIdentifier))
            ?? SFSpeechRecognizer()
        guard let recognizer else {
            let msg = "当前系统不支持 \(localeIdentifier) 原生语音识别。"
            state = .unavailable(msg)
            onNoticeMessage?(msg)
            return
        }
        guard recognizer.isAvailable else {
            let msg = "Apple 语音识别服务暂不可用，请检查系统听写设置。"
            state = .unavailable(msg)
            onNoticeMessage?(msg)
            return
        }
        self.speechRecognizer = recognizer

        // 4. 校验音频输入设备格式，避免无麦克风硬件时安装 Tap 崩溃
        let engine = AVAudioEngine()
        let inputNode = engine.inputNode
        let format = inputNode.outputFormat(forBus: 0)
        guard format.channelCount > 0, format.sampleRate > 0 else {
            let msg = "未检测到可用麦克风输入设备，请先连接或选择音频输入设备。"
            state = .unavailable(msg)
            onNoticeMessage?(msg)
            return
        }

        let request = SFSpeechAudioBufferRecognitionRequest()
        request.shouldReportPartialResults = true
        // 若当前设备与语言已就绪端侧离线听写能力，优先提示端侧识别（不强制拦截未下载离线包的设备）
        if #available(macOS 14.0, *) {
            request.addsPunctuation = true
        }

        let sessionToken = UUID()
        self.activeSessionToken = sessionToken
        self.audioEngine = engine
        self.recognitionRequest = request
        self.bufferSink.bind(request)

        let sink = self.bufferSink
        inputNode.removeTap(onBus: 0)
        inputNode.installTap(onBus: 0, bufferSize: 1024, format: format) { buffer, _ in
            sink.append(buffer)
        }

        engine.prepare()
        do {
            try engine.start()
        } catch {
            cleanupAudioPipeline(cancelTask: true)
            let msg = "无法启动音频采集引擎：\(error.localizedDescription)"
            state = .unavailable(msg)
            onNoticeMessage?(msg)
            return
        }

        state = .listening
        onNoticeMessage?("正在聆听中文/英文语音指令（再次点击或按发送结束）...")

        self.recognitionTask = recognizer.recognitionTask(with: request) { [weak self] result, error in
            let text = result?.bestTranscription.formattedString
            let isFinal = result?.isFinal ?? false
            let errorDesc = error?.localizedDescription

            Task { @MainActor [weak self] in
                guard let self, self.activeSessionToken == sessionToken else { return }
                if let text, !text.isEmpty {
                    self.onTranscriptUpdate?(text, isFinal)
                }
                if isFinal {
                    self.stopListening()
                } else if let errorDesc {
                    let wasListening = (self.state == .listening)
                    self.cleanupAudioPipeline(cancelTask: false)
                    self.state = .idle
                    if wasListening {
                        self.onNoticeMessage?("语音识别已结束：\(errorDesc)")
                    }
                }
            }
        }
    }

    /// 停止语音采集与识别并恢复空闲状态
    public func stopListening() {
        guard state == .listening || state == .requestingPermission || audioEngine != nil else {
            return
        }
        cleanupAudioPipeline(cancelTask: true)
        state = .idle
    }

    // MARK: - 权限与管线清理

    private func cleanupAudioPipeline(cancelTask: Bool) {
        activeSessionToken = nil
        bufferSink.finishAndClear()

        if let engine = audioEngine {
            if engine.isRunning {
                engine.stop()
            }
            engine.inputNode.removeTap(onBus: 0)
            audioEngine = nil
        }

        recognitionRequest = nil
        if cancelTask {
            recognitionTask?.cancel()
        } else {
            recognitionTask?.finish()
        }
        recognitionTask = nil
    }

    private func ensureSpeechAuthorization() async -> Bool {
        let current = SFSpeechRecognizer.authorizationStatus()
        switch current {
        case .authorized:
            return true
        case .denied, .restricted:
            return false
        case .notDetermined:
            let grantedStatus = await withCheckedContinuation { continuation in
                SFSpeechRecognizer.requestAuthorization { status in
                    continuation.resume(returning: status)
                }
            }
            return grantedStatus == .authorized
        @unknown default:
            return false
        }
    }

    private func ensureMicrophoneAuthorization() async -> Bool {
        let current = AVCaptureDevice.authorizationStatus(for: .audio)
        switch current {
        case .authorized:
            return true
        case .denied, .restricted:
            return false
        case .notDetermined:
            return await withCheckedContinuation { continuation in
                AVCaptureDevice.requestAccess(for: .audio) { granted in
                    continuation.resume(returning: granted)
                }
            }
        @unknown default:
            return false
        }
    }
}
