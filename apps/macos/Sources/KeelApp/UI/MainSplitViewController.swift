// Keel 主工作区左右分栏控制器
// 左侧：原生 NSOutlineView 侧边栏（仓库、Worktree、进程树 RSS、0 端口绿盾与重复 MCP 胶囊）
// 右侧：支持「原生终端」「Web 审阅/看板/赛马」「左右双屏 终端+Diff」三种模式一键切换

import AppKit
import Foundation
import KeelCore
import KeelDive

/// 右侧工作区展示模式
public enum WorkspaceDisplayMode: Int, Sendable {
    case terminal = 0
    case web = 1
    case split = 2
}

/// 主窗口分栏控制器
@MainActor
public final class MainSplitViewController: NSSplitViewController {
    private let udsClient: UdsClient
    private let sshTunnelManager: SshTunnelManager
    private let sidebarVC = SidebarViewController()
    private let workspaceVC = WorkspaceContainerViewController()
    private let webBridgeController: WebBridgeController
    private let commandPalette = CommandPalettePanel()
    private let notificationService = NotificationService()
    private let diveOverlayWindow = DiveOverlayWindow()
    private lazy var diveCoordinator = DiveCoordinator(
        overlay: diveOverlayWindow,
        dryRunEnabled: true
    )
    private let floatingBarPanel = GlobalFloatingBarPanel()

    // 业务状态缓存
    private var repos: [Repo] = []
    private var bundles: [WorktreeBundle] = []
    private var conflictReports: [ConflictRadarReport] = []
    private var availableAgents: [AvailableAgentInfo] = []
    private var availableAgentsByRepo: [String: [AvailableAgentInfo]] = [:]
    private var selectedWorktreeId: String?
    private var extensionGatewayEnabled = false
    private var extensionGatewayListenAddr: String?
    private var extensionGatewayPairingToken: String?
    private var surfacesByStreamId: [UInt32: any TerminalSurfaceView] = [:]
    /// 记录每个流尚待消费的历史回放字节数，用于精确边界切片路由至 `feedReplayBytes`
    private var remainingReplayBytesByStream: [UInt32: Int] = [:]
    private var hasSeededNotificationStates = false

    // 权限审批弹窗排队队列（防并发叠加）
    private var permissionQueue: [PermissionRequest] = []
    private var isShowingPermissionSheet = false
    private var daemonPollTask: Task<Void, Never>?

    public init(udsClient: UdsClient, sshTunnelManager: SshTunnelManager) {
        self.udsClient = udsClient
        self.sshTunnelManager = sshTunnelManager
        self.webBridgeController = WebBridgeController(udsClient: udsClient)
        super.init(nibName: nil, bundle: nil)
    }

    @available(*, unavailable)
    public required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    deinit {
        daemonPollTask?.cancel()
    }

    public override func viewDidLoad() {
        super.viewDidLoad()

        let sidebarItem = NSSplitViewItem(sidebarWithViewController: sidebarVC)
        sidebarItem.minimumThickness = 250
        sidebarItem.maximumThickness = 380
        sidebarItem.canCollapse = true

        let workspaceItem = NSSplitViewItem(viewController: workspaceVC)
        workspaceItem.minimumThickness = 520

        addSplitViewItem(sidebarItem)
        addSplitViewItem(workspaceItem)

        workspaceVC.attachWebBridgeController(webBridgeController)
        wireCallbacks()
        wireFloatingBarCallbacks()
        if !GlobalHotKeyManager.isHeadlessOrTestEnvironment() {
            diveCoordinator.takeoverGuard.startMonitoring()
        }
        syncFloatingBarDiveStatus()
        notificationService.requestAuthorizationIfNeeded()
        startUdsAndBootstrap()
    }

    // MARK: - 对外菜单/快捷键操作

    /// 切换全局 Spotlight 风格 Personal Agent 浮动栏（Option+Space / ⇧⌘L）
    public func toggleGlobalFloatingBar() {
        syncFloatingBarDiveStatus()
        floatingBarPanel.toggleVisibility()
    }

    /// 打开全局 Personal Agent 浮动栏
    public func openGlobalFloatingBar() {
        syncFloatingBarDiveStatus()
        floatingBarPanel.presentCentered()
    }

    /// 紧急中止 KeelDive 桌面接管并同步 Daemon 状态
    public func abortDiveTakeover(reason: String = "用户主动触发 KeelDive 紧急中止") {
        diveCoordinator.abort(reason: reason)
        syncFloatingBarDiveStatus()
        floatingBarPanel.showAbortFeedback("⛔ \(reason)")
        Task { @MainActor [weak self] in
            await self?.registerDiveExecutor()
        }
    }

    /// 停止 KeelDive 物理夺权全局监听（退出前清理）
    public func stopDiveMonitoring() {
        diveCoordinator.takeoverGuard.stopMonitoring()
    }

    public func switchDisplayMode(_ mode: WorkspaceDisplayMode) {
        workspaceVC.setDisplayMode(mode)
    }

    public func promptAddRepo() {
        let panel = NSOpenPanel()
        panel.title = "选择要添加到 Keel 的 Git 仓库根目录"
        panel.canChooseDirectories = true
        panel.canChooseFiles = false
        panel.allowsMultipleSelection = false
        panel.prompt = "添加仓库"

        guard let window = view.window else { return }
        panel.beginSheetModal(for: window) { [weak self] response in
            guard response == .OK, let url = panel.url else { return }
            Task { @MainActor [weak self] in
                guard let self else { return }
                do {
                    _ = try await self.udsClient.addRepo(rootPath: url.path)
                    await self.refreshAllFromDaemon()
                } catch {
                    self.presentErrorAlert(title: "添加仓库失败", error: error)
                }
            }
        }
    }

    public func promptCreateWorktreeForCurrentRepo() {
        let targetRepo: Repo?
        if let selectedWt = bundles.first(where: { $0.worktree.id == selectedWorktreeId }),
           let matchedRepo = repos.first(where: { $0.id == selectedWt.worktree.repoId })
        {
            targetRepo = matchedRepo
        } else {
            targetRepo = repos.first
        }

        guard let repo = targetRepo else {
            promptAddRepo()
            return
        }
        promptCreateWorktree(for: repo)
    }

    public func openRemoteHostSheet() {
        let sheet = RemoteHostSheetController(
            currentTunnelState: sshTunnelManager.state,
            onConnectRemote: { [weak self] sshHost, remoteSock in
                guard let self else { return }
                let localTunnelSock = try await self.sshTunnelManager.startTunnel(
                    sshHost: sshHost,
                    remoteSocketPath: remoteSock
                )
                try await self.udsClient.switchSocketPath(localTunnelSock)
                await self.refreshAllFromDaemon()
            },
            onSwitchToLocal: { [weak self] in
                guard let self else { return }
                self.sshTunnelManager.stopTunnel()
                let localPath = KeelPaths.defaultSocketPath
                _ = try? await DaemonLauncher.ensureRunning(socketPath: localPath)
                try? await self.udsClient.switchSocketPath(localPath)
                await self.refreshAllFromDaemon()
            }
        )
        presentAsSheet(sheet)
    }

    /// 打开 Chrome Design Mode 原生配对管理弹窗（按需启停网关与复制配对 Token）
    public func openExtensionPairingSheet() {
        Task { @MainActor [weak self] in
            guard let self else { return }
            if let st = try? await self.udsClient.extensionStatus() {
                self.extensionGatewayEnabled = st.enabled
                self.extensionGatewayListenAddr = st.listenAddr
                if !st.enabled {
                    self.extensionGatewayPairingToken = nil
                } else if self.extensionGatewayPairingToken == nil,
                          let toggled = try? await self.udsClient.toggleExtensionGateway(enabled: true)
                {
                    self.extensionGatewayListenAddr = toggled.listenAddr
                    self.extensionGatewayPairingToken = toggled.pairingToken
                }
                self.sidebarVC.updateExtensionGatewayState(
                    enabled: st.enabled,
                    listenAddr: self.extensionGatewayListenAddr
                )
            }

            let sheet = ExtensionPairingSheetController(
                initialEnabled: self.extensionGatewayEnabled,
                initialListenAddr: self.extensionGatewayListenAddr,
                initialPairingToken: self.extensionGatewayPairingToken,
                onToggleGateway: { [weak self] enable in
                    guard let self else {
                        return ExtensionGatewayToggleResult(enabled: false, listenAddr: nil, pairingToken: nil)
                    }
                    let result = try await self.udsClient.toggleExtensionGateway(enabled: enable)
                    self.extensionGatewayEnabled = result.enabled
                    self.extensionGatewayListenAddr = result.listenAddr
                    self.extensionGatewayPairingToken = result.enabled ? result.pairingToken : nil
                    self.sidebarVC.updateExtensionGatewayState(
                        enabled: result.enabled,
                        listenAddr: result.listenAddr
                    )
                    return result
                }
            )
            self.presentAsSheet(sheet)
        }
    }

    public func focusActiveTerminal() {
        workspaceVC.focusTerminal()
    }

    /// 打开原生毛玻璃 `Cmd+K` 命令面板
    public func openCommandPalette() {
        let entries = buildCommandPaletteEntries()
        commandPalette.present(in: view.window, entries: entries) { [weak self] selectedId in
            self?.executePaletteCommand(id: selectedId)
        }
    }

    /// `Cmd+J` 极速跳转到下一个待处理（Needs You）工作区
    public func jumpToNextAttention() {
        guard let target = TriageEngine.nextAttentionTarget(
            bundles: bundles,
            currentWorktreeId: selectedWorktreeId
        ) else {
            let alert = NSAlert()
            alert.alertStyle = .informational
            alert.messageText = "暂无待处理的 Agent 工作区"
            alert.informativeText = "当前所有活跃工作区均未等待权限审批、异常或待审变更。"
            if let window = view.window {
                alert.beginSheetModal(for: window)
            } else {
                alert.runModal()
            }
            return
        }

        focusAttentionTarget(target)
    }

    /// `Shift+Cmd+S` 一键安全休眠所有空闲且无监听端口的 Agent 会话
    public func suspendAllIdleSessions() {
        let idleOrDoneActive = bundles.filter { bundle in
            guard bundle.worktree.status == .active,
                  let state = bundle.primarySession?.state
            else { return false }
            return state == .idle || state == .done
        }

        let safeTargets = TriageEngine.idleSuspendableBundles(bundles: bundles)
        let skippedLocally = max(0, idleOrDoneActive.count - safeTargets.count)

        guard !safeTargets.isEmpty else {
            let alert = NSAlert()
            alert.alertStyle = .informational
            if skippedLocally > 0 {
                alert.messageText = "未休眠任何会话（已安全跳过监听端口服务）"
                alert.informativeText = "检测到 \(skippedLocally) 个空闲/已完成会话正在运行监听端口的 Dev Server，已自动跳过以避免中断本地调试。"
            } else {
                alert.messageText = "没有可安全休眠的空闲 Agent"
                alert.informativeText = "仅支持对处于「空闲」或「已完成」且无监听端口的活跃工作区执行一键安全休眠。"
            }
            if let window = view.window {
                alert.beginSheetModal(for: window)
            } else {
                alert.runModal()
            }
            return
        }

        Task { @MainActor [weak self] in
            guard let self else { return }
            var suspendedCount = 0
            var blockedByPortCount = skippedLocally
            var failedCount = 0

            for bundle in safeTargets {
                guard let session = bundle.primarySession else { continue }
                do {
                    let result = try await self.udsClient.suspendSession(sessionId: session.id, force: false)
                    if result.suspended {
                        suspendedCount += 1
                    } else {
                        blockedByPortCount += 1
                    }
                } catch {
                    failedCount += 1
                }
            }

            await self.refreshAllFromDaemon()

            let alert = NSAlert()
            alert.alertStyle = failedCount > 0 ? .warning : .informational
            alert.messageText = "一键安全休眠完成：已休眠 \(suspendedCount) 个会话"
            var details: [String] = []
            if blockedByPortCount > 0 {
                details.append("已安全跳过 \(blockedByPortCount) 个正在监听端口的 Dev Server 会话")
            }
            if failedCount > 0 {
                details.append("\(failedCount) 个会话休眠请求失败")
            }
            if details.isEmpty {
                details.append("所有无监听端口的空闲会话均已软休眠并释放内存。")
            }
            alert.informativeText = details.joined(separator: "\n")
            if let window = self.view.window {
                alert.beginSheetModal(for: window, completionHandler: nil)
            } else {
                alert.runModal()
            }
        }
    }

    // MARK: - 回调绑定与数据流连接

    private func wireCallbacks() {
        udsClient.setPtyOutputHandler { [weak self] streamId, data in
            Task { @MainActor [weak self] in
                self?.handleIncomingPtyOutput(streamId: streamId, data: data)
            }
        }

        udsClient.setEventHandler { [weak self] notification in
            Task { @MainActor [weak self] in
                self?.handleServerNotification(notification)
            }
        }

        udsClient.setConnectionStateHandler { [weak self] state in
            Task { @MainActor [weak self] in
                guard let self else { return }
                let path = self.udsClient.currentSocketPath()
                let remoteHost: String?
                if case .connected(let host, _, _) = self.sshTunnelManager.state {
                    remoteHost = host
                } else {
                    remoteHost = nil
                }
                self.sidebarVC.updateConnectionStatus(state: state, socketPath: path, remoteHost: remoteHost)
                self.workspaceVC.updateDaemonConnectionBanner(state: state)
                if case .connected = state {
                    await self.registerDiveExecutor()
                    await self.refreshAllFromDaemon()
                }
            }
        }

        // 侧边栏交互回调
        sidebarVC.onSelectWorktree = { [weak self] bundle in
            self?.selectAndAttachWorktree(bundle)
        }
        sidebarVC.onAddRepo = { [weak self] in
            self?.promptAddRepo()
        }
        sidebarVC.onRemoveRepo = { [weak self] repo in
            self?.removeRepo(repo)
        }
        sidebarVC.onCreateWorktree = { [weak self] repo in
            self?.promptCreateWorktree(for: repo)
        }
        sidebarVC.onSpawnAgent = { [weak self] bundle, kind in
            self?.promptOrSpawnAgent(bundle: bundle, kind: kind)
        }
        sidebarVC.onSpawnAvailableAgent = { [weak self] bundle, agent in
            self?.promptOrSpawnAvailableAgent(bundle: bundle, agent: agent)
        }
        sidebarVC.onStartRace = { [weak self] repo, bundle in
            self?.promptStartRace(repo: repo, initialBundle: bundle)
        }
        sidebarVC.onSuspendSession = { [weak self] bundle in
            self?.suspendWorktreeSession(bundle)
        }
        sidebarVC.onResumeSession = { [weak self] bundle in
            self?.resumeWorktreeSession(bundle)
        }
        sidebarVC.onArchiveWorktree = { [weak self] bundle in
            self?.archiveWorktree(bundle)
        }
        sidebarVC.onOpenDiffReview = { [weak self] bundle in
            self?.openDiffReview(for: bundle)
        }
        sidebarVC.onCreateCheckpoint = { [weak self] bundle in
            self?.promptCreateCheckpoint(for: bundle)
        }
        sidebarVC.onSyncWorktreeBase = { [weak self] bundle, strategy in
            self?.syncWorktreeBase(bundle, strategy: strategy)
        }
        sidebarVC.onOpenConflictRadar = { [weak self] in
            self?.workspaceVC.setDisplayMode(.web)
            self?.webBridgeController.navigateTo(view: "kanban", worktreeId: nil)
        }
        sidebarVC.onOpenMcpBilling = { [weak self] in
            self?.workspaceVC.setDisplayMode(.web)
            self?.webBridgeController.navigateTo(view: "kanban", worktreeId: nil)
        }
        sidebarVC.onOpenRemoteHostSheet = { [weak self] in
            self?.openRemoteHostSheet()
        }
        sidebarVC.onOpenExtensionPairing = { [weak self] in
            self?.openExtensionPairingSheet()
        }
        sidebarVC.onToggleExtensionGateway = { [weak self] enable in
            guard let self else { return }
            Task { @MainActor [weak self] in
                guard let self else { return }
                do {
                    let result = try await self.udsClient.toggleExtensionGateway(enabled: enable)
                    self.extensionGatewayEnabled = result.enabled
                    self.extensionGatewayListenAddr = result.listenAddr
                    self.extensionGatewayPairingToken = result.enabled ? result.pairingToken : nil
                    self.sidebarVC.updateExtensionGatewayState(
                        enabled: result.enabled,
                        listenAddr: result.listenAddr
                    )
                } catch {
                    self.presentErrorAlert(title: "切换 Design Mode 网关状态失败", error: error)
                }
            }
        }
        sidebarVC.onRefreshRequested = { [weak self] in
            Task { @MainActor [weak self] in
                await self?.refreshAllFromDaemon()
            }
        }
        sidebarVC.onJumpNextAttention = { [weak self] in
            self?.jumpToNextAttention()
        }
        sidebarVC.onOpenPersonalAgent = { [weak self] in
            self?.workspaceVC.setDisplayMode(.web)
            self?.webBridgeController.navigateTo(view: "agent", worktreeId: nil)
        }

        // WebBridge 请求聚焦某个原生终端
        webBridgeController.onFocusTerminalRequest = { [weak self] worktreeId, sessionId, streamId in
            self?.handleWebFocusTerminal(worktreeId: worktreeId, sessionId: sessionId, streamId: streamId)
        }

        // 右侧工具栏快捷操作
        workspaceVC.onRetryConnect = { [weak self] in
            self?.startUdsAndBootstrap()
        }
        workspaceVC.onSpawnRequested = { [weak self] agentKind, prompt in
            guard let self, let wtId = self.selectedWorktreeId,
                  let bundle = self.bundles.first(where: { $0.worktree.id == wtId })
            else { return }
            self.spawnAgent(worktreeId: bundle.worktree.id, kind: agentKind, prompt: prompt)
        }
        workspaceVC.onSpawnAvailableRequested = { [weak self] agent, prompt in
            guard let self, let wtId = self.selectedWorktreeId,
                  let bundle = self.bundles.first(where: { $0.worktree.id == wtId })
            else { return }
            self.spawnAvailableAgent(worktreeId: bundle.worktree.id, agent: agent, prompt: prompt)
        }
        workspaceVC.onQueuePromptRequested = { [weak self] sessionId, promptText in
            guard let self else { return }
            Task { @MainActor [weak self] in
                guard let self else { return }
                do {
                    let res = try await self.udsClient.queuePrompt(
                        sessionId: sessionId,
                        promptText: promptText,
                        dispatchIfIdle: true
                    )
                    self.applyLocalQueueCountUpdate(sessionId: sessionId, pendingCount: res.pendingCount)
                    await self.workspaceVC.reloadPopoverQueueIfOpen(for: sessionId)
                } catch {
                    self.presentErrorAlert(title: "排队指令提交失败", error: error)
                }
            }
        }
        workspaceVC.onFetchQueueRequested = { [weak self] sessionId in
            guard let self else { return [] }
            return try await self.udsClient.listQueue(sessionId: sessionId, includeHistory: false)
        }
        workspaceVC.onPromoteQueuedPrompt = { [weak self] itemId, sessionId in
            guard let self else { return }
            do {
                _ = try await self.udsClient.promoteQueuedPrompt(id: itemId)
                await self.workspaceVC.reloadPopoverQueueIfOpen(for: sessionId)
            } catch {
                self.presentErrorAlert(title: "置顶排队指令失败", error: error)
            }
        }
        workspaceVC.onRemoveQueuedPrompt = { [weak self] itemId, sessionId in
            guard let self else { return }
            do {
                _ = try await self.udsClient.removeQueuedPrompt(id: itemId)
                let items = try await self.udsClient.listQueue(sessionId: sessionId, includeHistory: false)
                self.applyLocalQueueCountUpdate(sessionId: sessionId, pendingCount: items.count)
                await self.workspaceVC.reloadPopoverQueueIfOpen(for: sessionId, preloaded: items)
            } catch {
                self.presentErrorAlert(title: "移除排队指令失败", error: error)
            }
        }
        workspaceVC.onClearQueueRequested = { [weak self] sessionId in
            guard let self else { return }
            do {
                _ = try await self.udsClient.clearQueue(sessionId: sessionId)
                self.applyLocalQueueCountUpdate(sessionId: sessionId, pendingCount: 0)
                await self.workspaceVC.reloadPopoverQueueIfOpen(for: sessionId, preloaded: [])
            } catch {
                self.presentErrorAlert(title: "清空排队指令失败", error: error)
            }
        }
        workspaceVC.onToggleSuspendRequested = { [weak self] in
            guard let self, let wtId = self.selectedWorktreeId,
                  let bundle = self.bundles.first(where: { $0.worktree.id == wtId })
            else { return }
            if bundle.primarySession?.state == .suspended {
                self.resumeWorktreeSession(bundle)
            } else {
                self.suspendWorktreeSession(bundle)
            }
        }
    }

    private func startUdsAndBootstrap() {
        let socketPath = KeelPaths.defaultSocketPath
        workspaceVC.updateDaemonConnectionBanner(state: .connecting)

        Task { @MainActor [weak self] in
            guard let self else { return }
            do {
                try await DaemonLauncher.ensureRunning(socketPath: socketPath, timeoutSeconds: 4.0)
                try await self.udsClient.connect(autoReconnect: true)
                await self.refreshAllFromDaemon()
                self.startPeriodicSummaryPolling()
            } catch {
                self.workspaceVC.updateDaemonConnectionBanner(
                    state: .reconnecting(attempt: 1, reason: error.localizedDescription)
                )
                // 即使当前尚未检测到 daemon，仍保持 UDS 客户端后台按退避尝试连接
                try? await self.udsClient.connect(autoReconnect: true)
            }
        }
    }

    private func startPeriodicSummaryPolling() {
        daemonPollTask?.cancel()
        daemonPollTask = Task { @MainActor [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(8))
                guard !Task.isCancelled, let self else { break }
                if case .connected = self.udsClient.connectionState() {
                    if let summary = try? await self.udsClient.memorySummary() {
                        self.sidebarVC.updateMemorySummary(summary)
                    }
                    if let costSummary = try? await self.udsClient.costSummary() {
                        self.sidebarVC.updateCostSummary(costSummary)
                    }
                }
            }
        }
    }

    private func refreshAllFromDaemon() async {
        do {
            async let reposTask = udsClient.listRepos()
            async let bundlesTask = udsClient.listWorktrees()
            async let summaryTask = udsClient.memorySummary()
            async let costTask = udsClient.costSummary()
            async let radarTask = udsClient.conflictRadar()

            let fetchedRepos = try await reposTask
            let fetchedBundles = try await bundlesTask
            self.repos = fetchedRepos
            self.bundles = fetchedBundles
            sidebarVC.updateData(repos: fetchedRepos, bundles: fetchedBundles)
            updateAttentionIndicators()

            let activeRepoId: String?
            if let currentId = selectedWorktreeId,
               let matchedWt = fetchedBundles.first(where: { $0.worktree.id == currentId })
            {
                activeRepoId = matchedWt.worktree.repoId
            } else {
                activeRepoId = fetchedRepos.first?.id
            }

            if let detectedAgents = try? await udsClient.availableAgents(repoId: activeRepoId) {
                self.availableAgents = detectedAgents
                if let activeRepoId {
                    self.availableAgentsByRepo[activeRepoId] = detectedAgents
                }
                sidebarVC.updateAvailableAgents(detectedAgents)
                workspaceVC.updateAvailableAgents(detectedAgents)
            }

            if !hasSeededNotificationStates {
                hasSeededNotificationStates = true
                notificationService.seedInitialStates(bundles: fetchedBundles)
            } else {
                notificationService.handleBundlesRefreshed(fetchedBundles)
            }

            if let summary = try? await summaryTask {
                sidebarVC.updateMemorySummary(summary)
            }
            if let costSummary = try? await costTask {
                sidebarVC.updateCostSummary(costSummary)
            }
            if let reports = try? await radarTask {
                self.conflictReports = reports
                sidebarVC.updateConflictReports(reports)
            }
            if let extStatus = try? await udsClient.extensionStatus() {
                self.extensionGatewayEnabled = extStatus.enabled
                self.extensionGatewayListenAddr = extStatus.listenAddr
                if !extStatus.enabled {
                    self.extensionGatewayPairingToken = nil
                }
                sidebarVC.updateExtensionGatewayState(
                    enabled: extStatus.enabled,
                    listenAddr: extStatus.listenAddr
                )
            }

            if let currentId = selectedWorktreeId,
               let currentBundle = fetchedBundles.first(where: { $0.worktree.id == currentId })
            {
                workspaceVC.updateSelectedBundle(currentBundle)
            } else if let firstBundle = fetchedBundles.first(where: { $0.worktree.status == .active }) {
                sidebarVC.selectWorktree(id: firstBundle.worktree.id)
                selectAndAttachWorktree(firstBundle)
            }
        } catch {
            // 守护进程尚未就绪时不弹阻断窗，保持顶部状态条提示即可
        }
    }

    // MARK: - PTY 多路复用流与终端视图绑定

    private func surfaceForStream(_ streamId: UInt32) -> any TerminalSurfaceView {
        if let existing = surfacesByStreamId[streamId] {
            return existing
        }
        let surface = TerminalSurfaceFactory.makeSurface()
        surface.onInputBytes = { [weak self] data in
            self?.udsClient.sendPtyInput(streamId: streamId, data: data)
        }
        surface.onResize = { [weak self] cols, rows in
            self?.udsClient.sendPtyResize(streamId: streamId, cols: cols, rows: rows)
        }
        surfacesByStreamId[streamId] = surface
        return surface
    }

    private func selectAndAttachWorktree(_ bundle: WorktreeBundle) {
        selectedWorktreeId = bundle.worktree.id
        workspaceVC.updateSelectedBundle(bundle)

        guard let session = bundle.primarySession else {
            workspaceVC.showTerminalSurface(nil)
            return
        }

        let surface = surfaceForStream(session.streamId)
        workspaceVC.showTerminalSurface(surface)
        surface.focusTerminal()

        Task { @MainActor [weak self] in
            guard let self else { return }
            do {
                let attachResult = try await self.udsClient.attachSession(sessionId: session.id)
                // 优先处理内嵌 Base64 历史快照；否则记录服务端即将随二进制流下发的精确回放字节数
                if let replayData = attachResult.decodedReplayData, !replayData.isEmpty {
                    surface.feedReplayBytes(replayData)
                } else if attachResult.replayBytes > 0 {
                    self.remainingReplayBytesByStream[attachResult.streamId] = attachResult.replayBytes
                } else {
                    self.remainingReplayBytesByStream.removeValue(forKey: attachResult.streamId)
                }
                surface.layoutTerminal()
            } catch {
                // attach 失败可能由于会话已结束，界面上保留最后输出
            }
        }
    }

    private func handleIncomingPtyOutput(streamId: UInt32, data: Data) {
        let surface = surfaceForStream(streamId)
        // 若当前流仍存在未消费完的 attach 历史回放字节，按精确字节边界切片分别投喂
        if let remaining = remainingReplayBytesByStream[streamId], remaining > 0 {
            let replayCount = min(remaining, data.count)
            let replaySlice = data.prefix(replayCount)
            if !replaySlice.isEmpty {
                surface.feedReplayBytes(Data(replaySlice))
            }
            let newRemaining = remaining - replayCount
            if newRemaining > 0 {
                remainingReplayBytesByStream[streamId] = newRemaining
            } else {
                remainingReplayBytesByStream.removeValue(forKey: streamId)
            }
            if data.count > replayCount {
                let liveSlice = data.dropFirst(replayCount)
                surface.feedOutputBytes(Data(liveSlice))
            }
            return
        }
        surface.feedOutputBytes(data)
    }

    // MARK: - 服务端事件分发

    private func handleServerNotification(_ notification: RpcNotification) {
        webBridgeController.forwardServerEvent(notification)

        switch notification.method {
        case RpcConstants.Event.agentState:
            if let event = try? notification.params?.decode(AgentStateEvent.self) {
                sidebarVC.updateAgentState(event)
                if let idx = bundles.firstIndex(where: { $0.worktree.id == event.worktreeId }) {
                    let old = bundles[idx]
                    if let s = old.primarySession {
                        let newSession = Session(
                            id: s.id,
                            streamId: event.streamId ?? s.streamId,
                            worktreeId: s.worktreeId,
                            agentKind: s.agentKind,
                            transportMode: s.transportMode,
                            state: event.state,
                            pgid: s.pgid,
                            resumeToken: s.resumeToken,
                            lastRssBytes: s.lastRssBytes,
                            peakRssBytes: s.peakRssBytes,
                            updatedAt: event.updatedAt ?? s.updatedAt
                        )
                        bundles[idx] = WorktreeBundle(
                            worktree: old.worktree,
                            session: newSession,
                            sessions: old.sessions,
                            metrics: old.metrics,
                            cost: old.cost,
                            dirtyFilesCount: old.dirtyFilesCount,
                            openAnnotationsCount: old.openAnnotationsCount,
                            queuedPromptsCount: old.queuedPromptsCount
                        )
                        if selectedWorktreeId == event.worktreeId {
                            workspaceVC.updateSelectedBundle(bundles[idx])
                        }
                        notificationService.notifyAgentStateTransitionIfNeeded(
                            worktreeId: old.worktree.id,
                            branchName: old.worktree.branch,
                            sessionId: s.id,
                            newState: event.state
                        )
                    }
                }
                updateAttentionIndicators()
            }

        case RpcConstants.Event.processMetrics:
            if let metrics = try? notification.params?.decode(ProcessMetrics.self) {
                sidebarVC.updateProcessMetrics(metrics)
                if let idx = bundles.firstIndex(where: { $0.worktree.id == metrics.worktreeId }) {
                    let old = bundles[idx]
                    bundles[idx] = WorktreeBundle(
                        worktree: old.worktree,
                        session: old.session,
                        sessions: old.sessions,
                        metrics: metrics,
                        cost: old.cost,
                        dirtyFilesCount: old.dirtyFilesCount,
                        openAnnotationsCount: old.openAnnotationsCount,
                        queuedPromptsCount: old.queuedPromptsCount
                    )
                    if selectedWorktreeId == metrics.worktreeId {
                        workspaceVC.updateSelectedBundle(bundles[idx])
                    }
                }
            }

        case RpcConstants.Event.globalMemory:
            if let summary = try? notification.params?.decode(GlobalMemorySummary.self) {
                sidebarVC.updateMemorySummary(summary)
            }

        case RpcConstants.Event.gitChanged:
            Task { @MainActor [weak self] in
                guard let self else { return }
                if let reports = try? await self.udsClient.conflictRadar() {
                    self.conflictReports = reports
                    self.sidebarVC.updateConflictReports(reports)
                }
            }

        case RpcConstants.Event.ptyResync:
            if let resync = try? notification.params?.decode(PtyResyncEvent.self),
               let data = resync.decodedData
            {
                let surface = surfaceForStream(resync.streamId)
                surface.feedReplayBytes(data)
            }

        case RpcConstants.Event.permissionRequested:
            if let req = try? notification.params?.decode(PermissionRequest.self) {
                enqueuePermissionRequest(req)
                let matchedBundle = bundles.first(where: { $0.worktree.id == req.worktreeId })
                notificationService.notifyPermissionRequest(req, branchName: matchedBundle?.worktree.branch)
                if let idx = bundles.firstIndex(where: { $0.worktree.id == req.worktreeId }),
                   let s = bundles[idx].primarySession,
                   s.state != .waitingPermission
                {
                    let old = bundles[idx]
                    let updatedSession = Session(
                        id: s.id,
                        streamId: s.streamId,
                        worktreeId: s.worktreeId,
                        agentKind: s.agentKind,
                        transportMode: s.transportMode,
                        state: .waitingPermission,
                        pgid: s.pgid,
                        resumeToken: s.resumeToken,
                        lastRssBytes: s.lastRssBytes,
                        peakRssBytes: s.peakRssBytes,
                        updatedAt: req.createdAt
                    )
                    bundles[idx] = WorktreeBundle(
                        worktree: old.worktree,
                        session: updatedSession,
                        sessions: old.sessions,
                        metrics: old.metrics,
                        cost: old.cost,
                        dirtyFilesCount: old.dirtyFilesCount,
                        openAnnotationsCount: old.openAnnotationsCount,
                        queuedPromptsCount: old.queuedPromptsCount
                    )
                    sidebarVC.updateData(repos: repos, bundles: bundles)
                }
                updateAttentionIndicators()
            }

        case RpcConstants.Event.queueUpdated:
            if let event = try? notification.params?.decode(QueueUpdatedEvent.self) {
                applyLocalQueueCountUpdate(sessionId: event.sessionId, pendingCount: event.pendingCount)
                Task { @MainActor [weak self] in
                    await self?.workspaceVC.reloadPopoverQueueIfOpen(for: event.sessionId)
                }
            }

        case RpcConstants.Event.costUpdated:
            if let usage = try? notification.params?.decode(SessionCostUsage.self) {
                sidebarVC.updateSessionCost(usage)
                if let idx = bundles.firstIndex(where: {
                    $0.worktree.id == usage.worktreeId || $0.primarySession?.id == usage.sessionId
                }) {
                    let old = bundles[idx]
                    bundles[idx] = WorktreeBundle(
                        worktree: old.worktree,
                        session: old.session,
                        sessions: old.sessions,
                        metrics: old.metrics,
                        cost: usage,
                        dirtyFilesCount: old.dirtyFilesCount,
                        openAnnotationsCount: old.openAnnotationsCount,
                        queuedPromptsCount: old.queuedPromptsCount
                    )
                    if selectedWorktreeId == old.worktree.id {
                        workspaceVC.updateSelectedBundle(bundles[idx])
                    }
                }
            }

        case RpcConstants.Event.diveCommand:
            if let envelope = try? notification.params?.decode(DiveCommandEnvelope.self) {
                Task { @MainActor [weak self] in
                    await self?.handleIncomingDiveCommand(envelope)
                }
            }

        case RpcConstants.Event.diveStatusUpdated:
            if let st = try? notification.params?.decode(DiveExecutorStatus.self) {
                floatingBarPanel.updateDiveStatus(st)
            }

        default:
            break
        }
    }

    private func applyLocalQueueCountUpdate(sessionId: String, pendingCount: Int) {
        if let idx = bundles.firstIndex(where: { $0.primarySession?.id == sessionId }) {
            let old = bundles[idx]
            bundles[idx] = WorktreeBundle(
                worktree: old.worktree,
                session: old.session,
                sessions: old.sessions,
                metrics: old.metrics,
                cost: old.cost,
                dirtyFilesCount: old.dirtyFilesCount,
                openAnnotationsCount: old.openAnnotationsCount,
                queuedPromptsCount: pendingCount
            )
            sidebarVC.updateQueuedPromptsCount(worktreeId: old.worktree.id, count: pendingCount)
            if selectedWorktreeId == old.worktree.id {
                workspaceVC.updateSelectedBundle(bundles[idx])
            }
        }
        workspaceVC.updateQueueCount(pendingCount, sessionId: sessionId)
    }

    private func enqueuePermissionRequest(_ request: PermissionRequest) {
        permissionQueue.append(request)
        presentNextPermissionIfNeeded()
    }

    private func presentNextPermissionIfNeeded() {
        guard !isShowingPermissionSheet, !permissionQueue.isEmpty else { return }
        let next = permissionQueue.removeFirst()
        isShowingPermissionSheet = true

        let sheet = PermissionAlertSheetController(request: next) { [weak self] decision in
            guard let self else { return }
            self.isShowingPermissionSheet = false
            Task { @MainActor [weak self] in
                guard let self else { return }
                try? await self.udsClient.respondPermission(requestId: next.requestId, decision: decision)
                await self.refreshAllFromDaemon()
                self.presentNextPermissionIfNeeded()
            }
        }
        presentAsSheet(sheet)
    }

    private func handleWebFocusTerminal(worktreeId: String?, sessionId: String?, streamId: UInt32?) {
        if let worktreeId, let bundle = bundles.first(where: { $0.worktree.id == worktreeId }) {
            sidebarVC.selectWorktree(id: worktreeId)
            selectAndAttachWorktree(bundle)
        } else if let sessionId, let bundle = bundles.first(where: { $0.primarySession?.id == sessionId }) {
            sidebarVC.selectWorktree(id: bundle.worktree.id)
            selectAndAttachWorktree(bundle)
        } else if let streamId {
            let surface = surfaceForStream(streamId)
            workspaceVC.showTerminalSurface(surface)
        }
        if workspaceVC.currentMode == .web {
            workspaceVC.setDisplayMode(.split)
        }
        workspaceVC.focusTerminal()
    }

    // MARK: - 仓库 / Worktree / 会话 / 赛马业务操作

    private func removeRepo(_ repo: Repo) {
        Task { @MainActor [weak self] in
            guard let self else { return }
            do {
                _ = try await self.udsClient.call(
                    method: RpcConstants.Method.repoRemove,
                    params: .object(["repo_id": .string(repo.id)])
                )
                await self.refreshAllFromDaemon()
            } catch {
                self.presentErrorAlert(title: "移除仓库失败", error: error)
            }
        }
    }

    private func promptCreateWorktree(for repo: Repo) {
        let alert = NSAlert()
        alert.messageText = "在 \(repo.name) 新建隔离 Worktree"
        alert.informativeText = "Keel 将自动创建 Git 分支、分配独立 WORKTREE_PORT，并在 APFS 上秒级克隆依赖目录。"
        alert.addButton(withTitle: "创建并打开")
        alert.addButton(withTitle: "取消")

        let stack = NSStackView()
        stack.orientation = .vertical
        stack.spacing = 8
        stack.frame = NSRect(x: 0, y: 0, width: 320, height: 58)

        let nameField = NSTextField(frame: NSRect(x: 0, y: 0, width: 320, height: 24))
        nameField.placeholderString = "Worktree 名称（例如 feat-auth）"
        let baseField = NSTextField(frame: NSRect(x: 0, y: 0, width: 320, height: 24))
        baseField.placeholderString = "基准分支（默认 \(repo.defaultBranch)）"
        baseField.stringValue = repo.defaultBranch

        stack.addArrangedSubview(nameField)
        stack.addArrangedSubview(baseField)
        alert.accessoryView = stack

        guard let window = view.window else { return }
        alert.beginSheetModal(for: window) { [weak self] response in
            guard response == .alertFirstButtonReturn else { return }
            let name = nameField.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
            let base = baseField.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !name.isEmpty else { return }

            Task { @MainActor [weak self] in
                guard let self else { return }
                do {
                    let wt = try await self.udsClient.createWorktree(
                        repoId: repo.id,
                        name: name,
                        baseRef: base.isEmpty ? nil : base
                    )
                    await self.refreshAllFromDaemon()
                    self.sidebarVC.selectWorktree(id: wt.id)
                    if let createdBundle = self.bundles.first(where: { $0.worktree.id == wt.id }) {
                        self.selectAndAttachWorktree(createdBundle)
                    }
                } catch {
                    self.presentErrorAlert(title: "创建 Worktree 失败", error: error)
                }
            }
        }
    }

    private func promptOrSpawnAvailableAgent(bundle: WorktreeBundle, agent: AvailableAgentInfo) {
        if agent.kind == .shell {
            spawnAvailableAgent(worktreeId: bundle.worktree.id, agent: agent, prompt: nil)
            return
        }

        let alert = NSAlert()
        alert.messageText = "在 \(bundle.worktree.branch) 启动 \(agent.displayName)"
        alert.informativeText = agent.installed
            ? "可执行文件：\(agent.resolvedPath ?? agent.binary)\n输入初始任务提示词（可留空直接进入交互终端）："
            : "提示：当前未在 $PATH 探测到 `\(agent.binary)`，仍可尝试输入初始提示词或直接启动。"
        alert.addButton(withTitle: "启动会话")
        alert.addButton(withTitle: "取消")

        let promptField = NSTextField(frame: NSRect(x: 0, y: 0, width: 360, height: 24))
        promptField.placeholderString = "例如：排查并发死锁并补齐单元测试"
        alert.accessoryView = promptField

        guard let window = view.window else { return }
        alert.beginSheetModal(for: window) { [weak self] response in
            guard response == .alertFirstButtonReturn else { return }
            let prompt = promptField.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
            self?.spawnAvailableAgent(
                worktreeId: bundle.worktree.id,
                agent: agent,
                prompt: prompt.isEmpty ? nil : prompt
            )
        }
    }

    private func spawnAvailableAgent(worktreeId: String, agent: AvailableAgentInfo, prompt: String?) {
        let presetId = agent.isCustom ? agent.id : nil
        spawnAgent(worktreeId: worktreeId, kind: agent.kind, prompt: prompt, presetId: presetId, displayNameOverride: agent.displayName)
    }

    private func promptOrSpawnAgent(bundle: WorktreeBundle, kind: AgentKind) {
        if kind == .shell {
            spawnAgent(worktreeId: bundle.worktree.id, kind: .shell, prompt: nil)
            return
        }

        let alert = NSAlert()
        alert.messageText = "在 \(bundle.worktree.branch) 启动 \(kind.displayName)"
        alert.informativeText = "输入初始任务提示词（可留空直接进入交互终端）："
        alert.addButton(withTitle: "启动会话")
        alert.addButton(withTitle: "取消")

        let promptField = NSTextField(frame: NSRect(x: 0, y: 0, width: 360, height: 24))
        promptField.placeholderString = "例如：排查并发死锁并补齐单元测试"
        alert.accessoryView = promptField

        guard let window = view.window else { return }
        alert.beginSheetModal(for: window) { [weak self] response in
            guard response == .alertFirstButtonReturn else { return }
            let prompt = promptField.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
            self?.spawnAgent(
                worktreeId: bundle.worktree.id,
                kind: kind,
                prompt: prompt.isEmpty ? nil : prompt
            )
        }
    }

    private func spawnAgent(
        worktreeId: String,
        kind: AgentKind,
        prompt: String?,
        presetId: String? = nil,
        displayNameOverride: String? = nil
    ) {
        let label = displayNameOverride ?? kind.displayName
        Task { @MainActor [weak self] in
            guard let self else { return }
            do {
                _ = try await self.udsClient.spawnSession(
                    worktreeId: worktreeId,
                    agentKind: kind,
                    prompt: prompt,
                    presetId: presetId
                )
                await self.refreshAllFromDaemon()
                self.sidebarVC.selectWorktree(id: worktreeId)
                if let bundle = self.bundles.first(where: { $0.worktree.id == worktreeId }) {
                    self.selectAndAttachWorktree(bundle)
                }
            } catch {
                self.presentErrorAlert(title: "启动 \(label) 失败", error: error)
            }
        }
    }

    private func promptStartRace(repo: Repo, initialBundle: WorktreeBundle?) {
        Task { @MainActor [weak self] in
            guard let self else { return }
            let detectedAgents: [AvailableAgentInfo]
            if let fetched = try? await self.udsClient.availableAgents(repoId: repo.id) {
                self.availableAgentsByRepo[repo.id] = fetched
                detectedAgents = fetched
            } else if let cached = self.availableAgentsByRepo[repo.id] {
                detectedAgents = cached
            } else if !self.availableAgents.isEmpty {
                detectedAgents = self.availableAgents
            } else {
                detectedAgents = AgentKind.allCases
                    .filter { $0 != .custom }
                    .map {
                        AvailableAgentInfo(
                            kind: $0,
                            id: $0.rawValue,
                            displayName: $0.displayName,
                            binary: $0.rawValue,
                            installed: $0 == .shell
                        )
                    }
            }
            self.presentStartRaceSheet(repo: repo, initialBundle: initialBundle, availableAgents: detectedAgents)
        }
    }

    private func presentStartRaceSheet(
        repo: Repo,
        initialBundle: WorktreeBundle?,
        availableAgents: [AvailableAgentInfo]
    ) {
        let alert = NSAlert()
        alert.messageText = "发起多模型赛马对比（\(repo.name)）"
        alert.informativeText = "Keel 将并行创建隔离 Worktree 分支并下发同一 Prompt，完成后自动运行验收门禁。"
        alert.addButton(withTitle: "开始赛马")
        alert.addButton(withTitle: "取消")

        let candidateAgents = availableAgents.filter { $0.kind != .shell }
        let displayAgents = candidateAgents.isEmpty ? availableAgents : candidateAgents

        let rowCount = max(1, (displayAgents.count + 1) / 2)
        let gridHeight = CGFloat(rowCount * 24)

        let stack = NSStackView()
        stack.orientation = .vertical
        stack.spacing = 8
        stack.frame = NSRect(x: 0, y: 0, width: 420, height: 96 + gridHeight)

        let promptField = NSTextField(frame: NSRect(x: 0, y: 0, width: 420, height: 24))
        promptField.placeholderString = "统一任务 Prompt（必填）"
        let baseField = NSTextField(frame: NSRect(x: 0, y: 0, width: 420, height: 24))
        baseField.stringValue = initialBundle?.worktree.branch ?? repo.defaultBranch
        baseField.placeholderString = "基准引用（如 main）"
        let verifyField = NSTextField(frame: NSRect(x: 0, y: 0, width: 420, height: 24))
        verifyField.placeholderString = "自动验收命令（可选，例如 cargo test）"

        var checkEntries: [(button: NSButton, agent: AvailableAgentInfo)] = []
        let checksContainer = NSStackView()
        checksContainer.orientation = .vertical
        checksContainer.alignment = .leading
        checksContainer.spacing = 4

        for pairStart in stride(from: 0, to: displayAgents.count, by: 2) {
            let row = NSStackView()
            row.orientation = .horizontal
            row.spacing = 14
            for idx in pairStart..<min(pairStart + 2, displayAgents.count) {
                let agent = displayAgents[idx]
                let statusHint = agent.installed ? "已安装" : "未探测"
                let btn = NSButton(checkboxWithTitle: "\(agent.displayName) (\(statusHint))", target: nil, action: nil)
                if agent.kind == .claude || agent.kind == .codex {
                    btn.state = .on
                }
                btn.toolTip = agent.resolvedPath ?? "可执行命令: \(agent.binary)"
                checkEntries.append((btn, agent))
                row.addArrangedSubview(btn)
            }
            checksContainer.addArrangedSubview(row)
        }

        stack.addArrangedSubview(promptField)
        stack.addArrangedSubview(baseField)
        stack.addArrangedSubview(verifyField)
        stack.addArrangedSubview(checksContainer)
        alert.accessoryView = stack

        guard let window = view.window else { return }
        alert.beginSheetModal(for: window) { [weak self] response in
            guard response == .alertFirstButtonReturn else { return }
            let promptText = promptField.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !promptText.isEmpty else { return }
            let baseRef = baseField.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
            let verifyCmd = verifyField.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)

            var agents: [JSONValue] = []
            for entry in checkEntries where entry.button.state == .on {
                agents.append(.string(entry.agent.kind.rawValue))
            }
            guard !agents.isEmpty else { return }

            var params: [String: JSONValue] = [
                "repo_id": .string(repo.id),
                "prompt_text": .string(promptText),
                "base_ref": .string(baseRef.isEmpty ? repo.defaultBranch : baseRef),
                "agents": .array(agents),
            ]
            if !verifyCmd.isEmpty {
                params["verify_cmd"] = .string(verifyCmd)
            }

            Task { @MainActor [weak self] in
                guard let self else { return }
                do {
                    _ = try await self.udsClient.call(
                        method: RpcConstants.Method.compareCreateRace,
                        params: .object(params)
                    )
                    await self.refreshAllFromDaemon()
                    self.workspaceVC.setDisplayMode(.web)
                    self.webBridgeController.navigateTo(view: "race", worktreeId: nil)
                } catch {
                    self.presentErrorAlert(title: "发起赛马对比失败", error: error)
                }
            }
        }
    }

    private func suspendWorktreeSession(_ bundle: WorktreeBundle, force: Bool = false) {
        guard let session = bundle.primarySession else { return }
        Task { @MainActor [weak self] in
            guard let self else { return }
            do {
                let result = try await self.udsClient.suspendSession(sessionId: session.id, force: force)
                if result.suspended {
                    await self.refreshAllFromDaemon()
                    return
                }
                self.presentSuspendBlockedAlert(bundle: bundle, result: result)
            } catch {
                self.presentErrorAlert(title: "安全软休眠失败", error: error)
            }
        }
    }

    /// 当存在监听中的 Dev Server 等端口导致软休眠被拦截时，弹出原生强确认对话框
    private func presentSuspendBlockedAlert(bundle: WorktreeBundle, result: SuspendSessionResult) {
        let alert = NSAlert()
        alert.alertStyle = .warning
        alert.messageText = "安全软休眠已拦截（\(bundle.worktree.branch)）"

        let portsDesc = result.activePorts.isEmpty
            ? ""
            : "监听中的端口：" + result.activePorts.map { ":\($0)" }.joined(separator: ", ")
        let reason = result.blockedReason?.trimmingCharacters(in: .whitespacesAndNewlines)
        if let reason, !reason.isEmpty {
            alert.informativeText = portsDesc.isEmpty ? reason : "\(reason)\n\n\(portsDesc)"
        } else if !portsDesc.isEmpty {
            alert.informativeText = "检测到会话进程树正在监听开发服务器端口（\(portsDesc)），直接休眠可能使本地调试请求挂死。确认要强制休眠吗？"
        } else {
            alert.informativeText = "检测到会话存在活跃后台服务，已安全拦截休眠。确认要强制休眠吗？"
        }

        alert.addButton(withTitle: "强制休眠（Force）")
        alert.addButton(withTitle: "取消")

        guard let window = view.window else {
            if alert.runModal() == .alertFirstButtonReturn {
                suspendWorktreeSession(bundle, force: true)
            }
            return
        }

        alert.beginSheetModal(for: window) { [weak self] response in
            guard response == .alertFirstButtonReturn else { return }
            self?.suspendWorktreeSession(bundle, force: true)
        }
    }

    private func resumeWorktreeSession(_ bundle: WorktreeBundle) {
        guard let session = bundle.primarySession else { return }
        Task { @MainActor [weak self] in
            guard let self else { return }
            do {
                try await self.udsClient.resumeSession(sessionId: session.id)
                await self.refreshAllFromDaemon()
                self.selectAndAttachWorktree(bundle)
            } catch {
                self.presentErrorAlert(title: "唤醒恢复会话失败", error: error)
            }
        }
    }

    private func openDiffReview(for bundle: WorktreeBundle) {
        sidebarVC.selectWorktree(id: bundle.worktree.id)
        selectAndAttachWorktree(bundle)
        if workspaceVC.currentMode == .terminal {
            workspaceVC.setDisplayMode(.split)
        }
        webBridgeController.navigateTo(view: "diff", worktreeId: bundle.worktree.id)
    }

    /// 执行同步基准分支并在冲突时清晰展示已自动回滚的文件清单
    private func syncWorktreeBase(_ bundle: WorktreeBundle, strategy: SyncStrategy = .rebase) {
        Task { @MainActor [weak self] in
            guard let self else { return }
            do {
                let result = try await self.udsClient.syncWorktreeBase(
                    worktreeId: bundle.worktree.id,
                    strategy: strategy
                )
                await self.refreshAllFromDaemon()
                self.presentSyncBaseFeedback(bundle: bundle, result: result)
            } catch {
                self.presentErrorAlert(title: "同步基准分支失败", error: error)
            }
        }
    }

    private func presentSyncBaseFeedback(bundle: WorktreeBundle, result: WorktreeSyncResult) {
        let alert = NSAlert()
        if result.synced {
            alert.alertStyle = .informational
            if result.alreadyUpToDate {
                alert.messageText = "已是最新（\(bundle.worktree.branch)）"
                alert.informativeText = "\(result.message)\n当前 HEAD：\(String(result.newHead.prefix(7)))"
            } else {
                alert.messageText = "已同步基准分支 \(result.baseRef)"
                alert.informativeText = "\(result.message)\n最新 HEAD：\(String(result.newHead.prefix(7)))"
            }
        } else {
            alert.alertStyle = .warning
            if !result.conflictFiles.isEmpty {
                alert.messageText = "检测到冲突，已自动回滚保持工作区干净"
                let fileLines = result.conflictFiles.map { "• \($0)" }.joined(separator: "\n")
                alert.informativeText = "\(result.message)\n\n冲突文件清单：\n\(fileLines)"
            } else {
                alert.messageText = "未执行同步（\(bundle.worktree.branch)）"
                alert.informativeText = result.message
            }
        }
        if let window = view.window {
            alert.beginSheetModal(for: window, completionHandler: nil)
        } else {
            alert.runModal()
        }
    }

    /// 手动扫描跨 Worktree 冲突雷达并展示实时报告
    private func scanConflictRadarFromPalette() {
        Task { @MainActor [weak self] in
            guard let self else { return }
            do {
                let reports = try await self.udsClient.conflictRadar()
                self.conflictReports = reports
                self.sidebarVC.updateConflictReports(reports)

                let allConflicts = reports.flatMap(\.conflicts)
                let scannedTotal = reports.reduce(0) { $0 + $1.scannedWorktrees }
                let alert = NSAlert()
                if allConflicts.isEmpty {
                    alert.alertStyle = .informational
                    alert.messageText = "跨 Worktree 冲突雷达：安全"
                    alert.informativeText = "已扫描 \(scannedTotal) 个活跃 Worktree，暂未发现多分支同时修改同一文件。"
                    alert.addButton(withTitle: "好的")
                    if let window = self.view.window {
                        alert.beginSheetModal(for: window, completionHandler: nil)
                    } else {
                        alert.runModal()
                    }
                } else {
                    alert.alertStyle = .warning
                    alert.messageText = "发现 \(allConflicts.count) 个跨 Worktree 同文件冲突预警"
                    let lines = allConflicts.prefix(8).map { conflict in
                        "• \(conflict.filePath)  ←  \(conflict.branches.joined(separator: " / "))"
                    }
                    alert.informativeText = lines.joined(separator: "\n")
                    alert.addButton(withTitle: "前往看板查看")
                    alert.addButton(withTitle: "关闭")
                    let handleModal: (NSApplication.ModalResponse) -> Void = { [weak self] resp in
                        guard resp == .alertFirstButtonReturn else { return }
                        self?.workspaceVC.setDisplayMode(.web)
                        self?.webBridgeController.navigateTo(view: "kanban", worktreeId: nil)
                    }
                    if let window = self.view.window {
                        alert.beginSheetModal(for: window, completionHandler: handleModal)
                    } else {
                        handleModal(alert.runModal())
                    }
                }
            } catch {
                self.presentErrorAlert(title: "扫描冲突雷达失败", error: error)
            }
        }
    }

    private func archiveWorktree(_ bundle: WorktreeBundle) {
        let alert = NSAlert()
        alert.messageText = "归档并清理 Worktree（\(bundle.worktree.branch)）？"
        alert.informativeText = "将向整个进程组 (PGID) 发送清理信号，回收隔离端口 :\(bundle.worktree.allocatedPort) 并归档该工作区。"
        alert.addButton(withTitle: "确认归档")
        alert.addButton(withTitle: "取消")

        guard let window = view.window else { return }
        alert.beginSheetModal(for: window) { [weak self] response in
            guard response == .alertFirstButtonReturn else { return }
            Task { @MainActor [weak self] in
                guard let self else { return }
                do {
                    if let sid = bundle.primarySession?.streamId {
                        self.surfacesByStreamId.removeValue(forKey: sid)
                        self.remainingReplayBytesByStream.removeValue(forKey: sid)
                    }
                    try await self.udsClient.archiveWorktree(worktreeId: bundle.worktree.id)
                    if self.selectedWorktreeId == bundle.worktree.id {
                        self.selectedWorktreeId = nil
                        self.workspaceVC.showTerminalSurface(nil)
                    }
                    await self.refreshAllFromDaemon()
                } catch {
                    self.presentErrorAlert(title: "归档 Worktree 失败", error: error)
                }
            }
        }
    }

    // MARK: - 待处理分诊、命令面板与批量休眠辅助

    private func updateAttentionIndicators() {
        let attentionItems = TriageEngine.rankedNeedsAttention(bundles: bundles)
        sidebarVC.updateAttentionCount(attentionItems.count)
        notificationService.updateDockBadge(attentionCount: attentionItems.count)
    }

    private func focusAttentionTarget(_ item: AttentionItem) {
        let bundle = item.bundle
        sidebarVC.selectWorktree(id: bundle.worktree.id)
        selectAndAttachWorktree(bundle)

        switch item.reason {
        case .doneWithChanges, .openAnnotations:
            if workspaceVC.currentMode == .terminal {
                workspaceVC.setDisplayMode(.split)
            }
            webBridgeController.navigateTo(view: "diff", worktreeId: bundle.worktree.id)
        case .waitingPermission, .error, .done:
            if workspaceVC.currentMode == .web {
                workspaceVC.setDisplayMode(.split)
            }
            workspaceVC.focusTerminal()
        }
    }

    private func buildCommandPaletteEntries() -> [CommandPaletteEntry] {
        var entries: [CommandPaletteEntry] = []

        let attentionItems = TriageEngine.rankedNeedsAttention(bundles: bundles)
        if let first = attentionItems.first {
            entries.append(
                CommandPaletteEntry(
                    id: "action:jump-next-attention",
                    title: "跳到下一个待处理 Agent（\(attentionItems.count) 项）",
                    subtitle: "优先：\(first.bundle.worktree.branch) · \(first.summary)",
                    category: "待处理",
                    shortcutHint: "⌘J",
                    keywords: ["needs you", "triage", "attention", "next", "待处理", "跳转"]
                )
            )
        }

        for item in attentionItems {
            let agentName = item.bundle.primarySession?.agentKind.displayName ?? "工作区"
            entries.append(
                CommandPaletteEntry(
                    id: "attention:\(item.bundle.worktree.id)",
                    title: "[\(item.reason.displayLabel)] \(item.bundle.worktree.branch)",
                    subtitle: "\(agentName) · \(item.summary)",
                    category: "待处理",
                    keywords: [item.bundle.worktree.name, item.bundle.worktree.branch, item.reason.displayLabel, "attention"]
                )
            )
        }

        let suspendableCount = TriageEngine.idleSuspendableBundles(bundles: bundles).count
        entries.append(
            CommandPaletteEntry(
                id: "action:suspend-all-idle",
                title: "一键安全休眠所有空闲 Agent",
                subtitle: suspendableCount > 0
                    ? "当前有 \(suspendableCount) 个无监听端口的空闲/已完成会话可安全休眠"
                    : "自动跳过运行着 Dev Server 监听端口的会话",
                category: "节能",
                shortcutHint: "⇧⌘S",
                keywords: ["suspend", "sleep", "idle", "sigstop", "休眠", "空闲", "内存"]
            )
        )

        let totalConflictFiles = conflictReports.reduce(0) { $0 + $1.conflicts.count }
        entries.append(
            CommandPaletteEntry(
                id: "action:scan-conflict-radar",
                title: "扫描跨 Worktree 冲突雷达",
                subtitle: totalConflictFiles > 0
                    ? "当前检测到 \(totalConflictFiles) 个跨分支同文件撞车预警"
                    : "检查同仓库多分支是否修改了相同文件",
                category: "协同",
                keywords: ["conflict", "radar", "collision", "冲突", "雷达", "撞车"]
            )
        )

        let selectedBundle = bundles.first(where: { $0.worktree.id == selectedWorktreeId && $0.worktree.status == .active })
        entries.append(
            CommandPaletteEntry(
                id: "action:create-checkpoint",
                title: "创建当前分支时光快照（Checkpoint）",
                subtitle: selectedBundle.map { "为 \($0.worktree.branch) 创建零污染轮次快照（不改 git log / stash）" }
                    ?? "请先选择一个活跃 Worktree",
                category: "时光机",
                keywords: ["checkpoint", "snapshot", "time travel", "快照", "时光", "回滚"]
            )
        )
        entries.append(
            CommandPaletteEntry(
                id: "action:sync-current-base",
                title: "同步当前分支基准（Rebase）",
                subtitle: selectedBundle.map { "将 \($0.worktree.branch) 安全变基同步至 \($0.worktree.baseRef)（冲突自动回滚）" }
                    ?? "请先选择需要同步的活跃 Worktree",
                category: "Git",
                keywords: ["sync", "rebase", "base", "同步", "基准", "主分支"]
            )
        )
        entries.append(
            CommandPaletteEntry(
                id: "action:create-draft-pr",
                title: "创建当前分支 GitHub PR（Draft）",
                subtitle: selectedBundle.map { "安全推送 \($0.worktree.branch) 并创建指向 \($0.worktree.baseRef) 的草稿 PR" }
                    ?? "请先选择需要创建 PR 的活跃 Worktree",
                category: "交付",
                keywords: ["pr", "pull request", "draft", "github", "创建", "草稿"]
            )
        )
        entries.append(
            CommandPaletteEntry(
                id: "action:check-pr-ci",
                title: "查询当前分支 CI 检查状态",
                subtitle: selectedBundle.map { "检查 \($0.worktree.branch) 关联 PR 的 GitHub Actions 检查状态" }
                    ?? "请先选择一个活跃 Worktree",
                category: "CI",
                keywords: ["ci", "checks", "gh", "actions", "检查", "状态"]
            )
        )
        entries.append(
            CommandPaletteEntry(
                id: "action:feed-ci-to-agent",
                title: "拉取 CI 失败并回灌给当前 Agent 修复",
                subtitle: selectedBundle.map { "提取 \($0.worktree.branch) 失败日志并自动注入当前会话终端" }
                    ?? "请先选择一个活跃 Worktree",
                category: "CI",
                keywords: ["ci", "fix", "feed", "agent", "失败", "回灌", "修复"]
            )
        )

        entries.append(contentsOf: [
            CommandPaletteEntry(
                id: "mode:terminal",
                title: "切换到原生终端模式",
                subtitle: "全屏聚焦当前 Worktree 的原生终端流",
                category: "视图",
                shortcutHint: "⌘1",
                keywords: ["terminal", "ghostty", "pty", "终端"]
            ),
            CommandPaletteEntry(
                id: "mode:web",
                title: "切换到 Web 审阅 / 看板 / 赛马",
                subtitle: "全屏查看看板、红笔 Diff 审阅与多模型赛马",
                category: "视图",
                shortcutHint: "⌘2",
                keywords: ["web", "kanban", "diff", "race", "看板", "审阅", "赛马"]
            ),
            CommandPaletteEntry(
                id: "mode:split",
                title: "切换到左右双屏（终端 + Diff）",
                subtitle: "左侧原生终端，右侧实时红笔 Diff 与看板",
                category: "视图",
                shortcutHint: "⌘3",
                keywords: ["split", "diff", "双屏"]
            ),
            CommandPaletteEntry(
                id: "web:kanban",
                title: "打开工作区看板",
                subtitle: "查看全局 Agent 状态列、权限请求与 MCP 重复账单",
                category: "导航",
                keywords: ["kanban", "mcp", "看板"]
            ),
            CommandPaletteEntry(
                id: "web:diff",
                title: "打开红笔 Diff 审阅",
                subtitle: "查看当前 Worktree 的 Git 变更与行级批注",
                category: "导航",
                keywords: ["diff", "review", "annotation", "审阅", "批注"]
            ),
            CommandPaletteEntry(
                id: "web:race",
                title: "打开多 Agent 赛马评审台",
                subtitle: "对比多模型并行结果并选择优胜分支合并",
                category: "导航",
                keywords: ["race", "compare", "赛马", "对比"]
            ),
            CommandPaletteEntry(
                id: "web:agent",
                title: "打开 Personal Agent 控制台（记忆 / 巡逻 / 远程通道 / Dive）",
                subtitle: "查看总控对话流、SOUL/MEMORY 记忆编辑、双轨大脑、定时巡逻与 KeelDive 审计",
                category: "Personal Bot",
                keywords: ["agent", "bot", "personal", "soul", "memory", "patrol", "channel", "telegram", "feishu", "dive", "控制台", "记忆", "巡逻", "通道"]
            ),
            CommandPaletteEntry(
                id: "action:create-worktree",
                title: "新建隔离 Worktree...",
                subtitle: "创建 Git 分支、分配独立 WORKTREE_PORT 并克隆依赖",
                category: "工作区",
                shortcutHint: "⌘N",
                keywords: ["worktree", "branch", "new", "新建"]
            ),
            CommandPaletteEntry(
                id: "action:add-repo",
                title: "添加 Git 仓库...",
                subtitle: "将本地 Git 仓库纳入 Keel 托管",
                category: "工作区",
                shortcutHint: "⌘O",
                keywords: ["repo", "git", "add", "仓库"]
            ),
            CommandPaletteEntry(
                id: "action:focus-terminal",
                title: "聚焦当前终端",
                subtitle: "将键盘焦点切回当前选中的终端面板",
                category: "终端",
                shortcutHint: "⌘T",
                keywords: ["focus", "terminal", "聚焦"]
            ),
            CommandPaletteEntry(
                id: "action:remote-host",
                title: "配置 SSH 远程 Daemon 隧道...",
                subtitle: "通过 AF_UNIX over SSH 挂载远端服务器上的 keel-daemon",
                category: "连接",
                shortcutHint: "⇧⌘R",
                keywords: ["ssh", "remote", "tunnel", "远程"]
            ),
            CommandPaletteEntry(
                id: "action:extension-pairing",
                title: "Chrome Design Mode 配对管理...",
                subtitle: extensionGatewayEnabled
                    ? "当前已开启 (\(extensionGatewayListenAddr ?? "127.0.0.1"))，查看配对 Token 或关闭回零"
                    : "按需临时开启 127.0.0.1 认证网关并生成 32B 随机配对 Token",
                category: "扩展",
                keywords: ["chrome", "design", "mode", "extension", "pairing", "token", "配对", "浏览器"]
            ),
            CommandPaletteEntry(
                id: "action:toggle-floating-bar",
                title: "唤起全局语音浮动栏（Option+Space）",
                subtitle: "打开居中毛玻璃 Spotlight 控制面板，支持语音输入并联动 Coding Workers 与 KeelDive",
                category: "Personal Bot",
                shortcutHint: "⌥Space",
                keywords: ["bot", "personal", "agent", "floating", "dive", "voice", "option", "space", "浮动栏", "语音"]
            ),
            CommandPaletteEntry(
                id: "action:abort-dive",
                title: "紧急中止桌面接管 (KeelDive)",
                subtitle: "立即激活物理夺权急停标志并隐藏 Set-of-Mark 视觉叠加层",
                category: "KeelDive",
                keywords: ["dive", "abort", "stop", "esc", "急停", "中止", "桌面"]
            ),
            CommandPaletteEntry(
                id: "action:refresh",
                title: "刷新仓库与 Worktree 状态",
                subtitle: "立即向 keel-daemon 同步最新状态与进程树内存",
                category: "系统",
                keywords: ["refresh", "sync", "刷新"]
            ),
        ])

        for bundle in bundles where bundle.worktree.status == .active {
            let stateText = bundle.primarySession?.state.displayName ?? "待启动"
            let rssBytes = bundle.metrics?.totalRssBytes ?? bundle.primarySession?.lastRssBytes ?? 0
            entries.append(
                CommandPaletteEntry(
                    id: "worktree:\(bundle.worktree.id)",
                    title: "切换到 \(bundle.worktree.branch)",
                    subtitle: "\(bundle.worktree.name) · :\(bundle.worktree.allocatedPort) · \(stateText) · \(formatBytesMB(rssBytes))",
                    category: "Worktree",
                    keywords: [bundle.worktree.name, bundle.worktree.branch, String(bundle.worktree.allocatedPort)]
                )
            )
        }

        return entries
    }

    private func executePaletteCommand(id: String) {
        if id == "action:jump-next-attention" {
            jumpToNextAttention()
            return
        }
        if id == "action:suspend-all-idle" {
            suspendAllIdleSessions()
            return
        }
        if id == "action:scan-conflict-radar" {
            scanConflictRadarFromPalette()
            return
        }
        if id == "action:create-checkpoint" {
            if let bundle = requireSelectedActiveBundle(actionName: "创建当前分支时光快照（Checkpoint）") {
                promptCreateCheckpoint(for: bundle)
            }
            return
        }
        if id == "action:sync-current-base" {
            if let bundle = requireSelectedActiveBundle(actionName: "同步基准分支") {
                syncWorktreeBase(bundle, strategy: .rebase)
            }
            return
        }
        if id == "action:create-draft-pr" {
            if let bundle = requireSelectedActiveBundle(actionName: "创建 GitHub PR（Draft）") {
                createDraftPullRequest(for: bundle)
            }
            return
        }
        if id == "action:check-pr-ci" {
            if let bundle = requireSelectedActiveBundle(actionName: "查询 CI 检查状态") {
                inspectPrChecks(for: bundle)
            }
            return
        }
        if id == "action:feed-ci-to-agent" {
            if let bundle = requireSelectedActiveBundle(actionName: "回灌 CI 失败给 Agent 修复") {
                feedCiFailureToAgent(for: bundle)
            }
            return
        }
        if id == "mode:terminal" {
            switchDisplayMode(.terminal)
            return
        }
        if id == "mode:web" {
            switchDisplayMode(.web)
            return
        }
        if id == "mode:split" {
            switchDisplayMode(.split)
            return
        }
        if id == "web:kanban" {
            switchDisplayMode(.web)
            webBridgeController.navigateTo(view: "kanban", worktreeId: nil)
            return
        }
        if id == "web:diff" {
            if workspaceVC.currentMode == .terminal {
                switchDisplayMode(.split)
            }
            webBridgeController.navigateTo(view: "diff", worktreeId: selectedWorktreeId)
            return
        }
        if id == "web:race" {
            switchDisplayMode(.web)
            webBridgeController.navigateTo(view: "race", worktreeId: nil)
            return
        }
        if id == "web:agent" {
            switchDisplayMode(.web)
            webBridgeController.navigateTo(view: "agent", worktreeId: nil)
            return
        }
        if id == "action:create-worktree" {
            promptCreateWorktreeForCurrentRepo()
            return
        }
        if id == "action:add-repo" {
            promptAddRepo()
            return
        }
        if id == "action:focus-terminal" {
            focusActiveTerminal()
            return
        }
        if id == "action:remote-host" {
            openRemoteHostSheet()
            return
        }
        if id == "action:extension-pairing" {
            openExtensionPairingSheet()
            return
        }
        if id == "action:toggle-floating-bar" {
            toggleGlobalFloatingBar()
            return
        }
        if id == "action:abort-dive" {
            abortDiveTakeover()
            return
        }
        if id == "action:refresh" {
            Task { @MainActor [weak self] in
                await self?.refreshAllFromDaemon()
            }
            return
        }
        if id.hasPrefix("attention:") {
            let wtId = String(id.dropFirst("attention:".count))
            let items = TriageEngine.rankedNeedsAttention(bundles: bundles)
            if let matched = items.first(where: { $0.bundle.worktree.id == wtId }) {
                focusAttentionTarget(matched)
            }
            return
        }
        if id.hasPrefix("worktree:") {
            let wtId = String(id.dropFirst("worktree:".count))
            if let bundle = bundles.first(where: { $0.worktree.id == wtId }) {
                sidebarVC.selectWorktree(id: wtId)
                selectAndAttachWorktree(bundle)
            }
        }
    }

    private func requireSelectedActiveBundle(actionName: String) -> WorktreeBundle? {
        if let wtId = selectedWorktreeId,
           let bundle = bundles.first(where: { $0.worktree.id == wtId && $0.worktree.status == .active })
        {
            return bundle
        }
        let alert = NSAlert()
        alert.alertStyle = .informational
        alert.messageText = "请先选择一个活跃 Worktree"
        alert.informativeText = "在左侧边栏选中目标 Worktree 后再执行「\(actionName)」。"
        if let window = view.window {
            alert.beginSheetModal(for: window, completionHandler: nil)
        } else {
            alert.runModal()
        }
        return nil
    }

    private func createDraftPullRequest(for bundle: WorktreeBundle) {
        Task { @MainActor [weak self] in
            guard let self else { return }
            do {
                let result = try await self.udsClient.createPullRequest(
                    worktreeId: bundle.worktree.id,
                    draft: true,
                    pushFirst: true
                )
                await self.refreshAllFromDaemon()

                let alert = NSAlert()
                alert.alertStyle = .informational
                alert.messageText = result.draft ? "已创建 GitHub Draft PR" : "已创建 GitHub PR"
                alert.informativeText = "标题：\(result.title)\n分支：\(result.branch) → \(result.baseRef)\n链接：\(result.prUrl)"
                alert.addButton(withTitle: "在浏览器打开 PR")
                alert.addButton(withTitle: "关闭")

                let handleResp: (NSApplication.ModalResponse) -> Void = { resp in
                    guard resp == .alertFirstButtonReturn, let url = URL(string: result.prUrl) else { return }
                    NSWorkspace.shared.open(url)
                }
                if let window = self.view.window {
                    alert.beginSheetModal(for: window, completionHandler: handleResp)
                } else {
                    handleResp(alert.runModal())
                }
            } catch {
                self.presentErrorAlert(title: "创建 GitHub PR 失败", error: error)
            }
        }
    }

    private func inspectPrChecks(for bundle: WorktreeBundle) {
        Task { @MainActor [weak self] in
            guard let self else { return }
            do {
                let result = try await self.udsClient.prChecks(worktreeId: bundle.worktree.id)
                let alert = NSAlert()
                alert.alertStyle = result.failedCount > 0 ? .warning : .informational
                alert.messageText = "CI 检查状态（\(bundle.worktree.branch)）"

                var lines: [String] = [result.summary]
                if let prUrl = result.prUrl {
                    lines.append("PR：\(prUrl)")
                }
                if !result.checks.isEmpty {
                    lines.append("")
                    for item in result.checks.prefix(10) {
                        let bucketLower = item.bucket.lowercased()
                        let icon = bucketLower == "fail" ? "✗" : (bucketLower == "pass" ? "✓" : "⋯")
                        lines.append("\(icon) \(item.name) [\(item.state)]")
                    }
                }
                alert.informativeText = lines.joined(separator: "\n")

                if result.failedCount > 0 {
                    alert.addButton(withTitle: "回灌 CI 失败给 Agent")
                    alert.addButton(withTitle: "关闭")
                    let handleResp: (NSApplication.ModalResponse) -> Void = { [weak self] resp in
                        guard resp == .alertFirstButtonReturn else { return }
                        self?.feedCiFailureToAgent(for: bundle)
                    }
                    if let window = self.view.window {
                        alert.beginSheetModal(for: window, completionHandler: handleResp)
                    } else {
                        handleResp(alert.runModal())
                    }
                } else {
                    alert.addButton(withTitle: "好的")
                    if let window = self.view.window {
                        alert.beginSheetModal(for: window, completionHandler: nil)
                    } else {
                        alert.runModal()
                    }
                }
            } catch {
                self.presentErrorAlert(title: "查询 CI 检查状态失败", error: error)
            }
        }
    }

    private func feedCiFailureToAgent(for bundle: WorktreeBundle) {
        Task { @MainActor [weak self] in
            guard let self else { return }
            do {
                let result = try await self.udsClient.feedCiToAgent(worktreeId: bundle.worktree.id)
                if self.workspaceVC.currentMode == .web {
                    self.workspaceVC.setDisplayMode(.split)
                }
                self.workspaceVC.focusTerminal()
                await self.refreshAllFromDaemon()

                let alert = NSAlert()
                alert.alertStyle = .informational
                alert.messageText = "已将 CI 失败日志回灌给 Agent"
                let checksDesc = result.failedChecks.isEmpty
                    ? "已注入结构化 CI 修复指令"
                    : "失败检查项：\(result.failedChecks.joined(separator: ", "))"
                alert.informativeText = "\(checksDesc)\n目标会话：\(result.sessionId)\n指令已写入终端输入，Agent 正在定位并修复问题。"
                if let window = self.view.window {
                    alert.beginSheetModal(for: window, completionHandler: nil)
                } else {
                    alert.runModal()
                }
            } catch {
                self.presentErrorAlert(title: "回灌 CI 失败给 Agent 失败", error: error)
            }
        }
    }

    /// 弹出轻量化快照标签输入框并在指定 Worktree 创建零污染时光快照
    private func promptCreateCheckpoint(for bundle: WorktreeBundle) {
        let alert = NSAlert()
        alert.alertStyle = .informational
        alert.messageText = "创建当前分支时光快照（\(bundle.worktree.branch)）"
        alert.informativeText = "通过独立临时索引写入隐藏引用 refs/keel/checkpoints/...，不会污染分支提交历史、暂存区或 git stash。"
        alert.addButton(withTitle: "创建快照")
        alert.addButton(withTitle: "取消")

        let labelField = NSTextField(frame: NSRect(x: 0, y: 0, width: 340, height: 24))
        labelField.placeholderString = "快照标签（可选，例如：Round 1 验证通过）"
        alert.accessoryView = labelField

        let executeCreate: (NSApplication.ModalResponse) -> Void = { [weak self] response in
            guard response == .alertFirstButtonReturn else { return }
            let rawLabel = labelField.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
            let labelOpt = rawLabel.isEmpty ? nil : rawLabel

            Task { @MainActor [weak self] in
                guard let self else { return }
                do {
                    let cp = try await self.udsClient.createCheckpoint(
                        worktreeId: bundle.worktree.id,
                        label: labelOpt
                    )
                    let doneAlert = NSAlert()
                    doneAlert.alertStyle = .informational
                    doneAlert.messageText = "已创建时光快照 #\(cp.seq)（\(cp.label)）"
                    doneAlert.informativeText = "改动文件数：\(cp.filesChanged)\n引用：\(cp.snapshotRef)\n可在「红笔 Diff 审阅」视图顶部的时光机时间线中对比或一键回滚。"
                    doneAlert.addButton(withTitle: "打开时光机时间线")
                    doneAlert.addButton(withTitle: "完成")

                    let handleDone: (NSApplication.ModalResponse) -> Void = { [weak self] resp in
                        guard resp == .alertFirstButtonReturn else { return }
                        self?.openDiffReview(for: bundle)
                    }
                    if let window = self.view.window {
                        doneAlert.beginSheetModal(for: window, completionHandler: handleDone)
                    } else {
                        handleDone(doneAlert.runModal())
                    }
                } catch {
                    self.presentErrorAlert(title: "创建时光快照失败", error: error)
                }
            }
        }

        if let window = view.window {
            alert.beginSheetModal(for: window, completionHandler: executeCreate)
        } else {
            executeCreate(alert.runModal())
        }
    }

    private func presentErrorAlert(title: String, error: Error) {
        let alert = NSAlert()
        alert.alertStyle = .warning
        alert.messageText = title
        alert.informativeText = error.localizedDescription
        if let window = view.window {
            alert.beginSheetModal(for: window)
        } else {
            alert.runModal()
        }
    }

    // MARK: - KeelDive 双向 UDS 执行端与 Personal Agent 浮动栏联动

    private func wireFloatingBarCallbacks() {
        floatingBarPanel.onSendPrompt = { [weak self] prompt in
            guard let self else {
                throw UdsClientError.notConnected
            }
            return try await self.udsClient.botChat(message: prompt, source: "floating_bar")
        }

        floatingBarPanel.onDryRunChanged = { [weak self] enabled in
            guard let self else { return }
            self.diveCoordinator.setDryRunEnabled(enabled)
            self.syncFloatingBarDiveStatus()
            Task { @MainActor [weak self] in
                await self?.registerDiveExecutor()
            }
        }

        floatingBarPanel.onAbortDive = { [weak self] in
            self?.abortDiveTakeover(reason: "用户在 Personal Agent 浮动栏点击急停")
        }
    }

    private func syncFloatingBarDiveStatus() {
        let st = diveCoordinator.status()
        let executorStatus = DiveExecutorStatus(
            connected: true,
            clientId: nil,
            accessibilityGranted: st.permissions.accessibilityGranted,
            screenRecordingGranted: st.permissions.screenRecordingGranted,
            dryRunDefault: st.dryRunEnabled,
            isAborted: st.isAborted,
            privacyBlacklistCount: st.privacyBundleCount,
            recentActionsCount: UInt64(st.recentActionCount),
            updatedAt: Int64((Date().timeIntervalSince1970 * 1000.0).rounded())
        )
        floatingBarPanel.updateDiveStatus(executorStatus)
    }

    /// 向 Daemon 注册本机为在线 KeelDive 执行端并刷新权限快照
    private func registerDiveExecutor() async {
        let st = diveCoordinator.status()
        syncFloatingBarDiveStatus()
        if let serverStatus = try? await udsClient.diveRegisterExecutor(
            accessibilityGranted: st.permissions.accessibilityGranted,
            screenRecordingGranted: st.permissions.screenRecordingGranted,
            dryRunDefault: st.dryRunEnabled,
            isAborted: st.isAborted,
            privacyBlacklistCount: st.privacyBundleCount,
            recentActionsCount: UInt64(st.recentActionCount)
        ) {
            floatingBarPanel.updateDiveStatus(serverStatus)
        }
    }

    /// 处理来自 Daemon 的 `event.dive_command` 并通过 `dive.report_result` 回传执行回执
    private func handleIncomingDiveCommand(_ envelope: DiveCommandEnvelope) async {
        switch envelope.command {
        case .observe:
            let obj = envelope.payload.objectValue ?? [:]
            let includeScreenshot = obj["include_screenshot"]?.boolValue
                ?? obj["includeScreenshot"]?.boolValue
                ?? false
            let annotate = obj["annotate_set_of_mark"]?.boolValue
                ?? obj["annotateSetOfMark"]?.boolValue
                ?? true
            let maxElements = Int(
                obj["max_elements"]?.int64Value
                    ?? obj["maxElements"]?.int64Value
                    ?? 60
            )

            let obs = await diveCoordinator.observe(
                includeScreenshot: includeScreenshot,
                annotateSetOfMark: annotate
            )
            let summaryText = obs.compactPromptSummary(maxElements: maxElements)
            let elementValues: [JSONValue] = obs.elements.prefix(max(0, maxElements)).map { elem in
                var dict: [String: JSONValue] = [
                    "mark_id": .integer(Int64(elem.markId)),
                    "role": .string(elem.role),
                    "title": .string(elem.title),
                    "frame": .object([
                        "x": .double(elem.frame.x),
                        "y": .double(elem.frame.y),
                        "width": .double(elem.frame.width),
                        "height": .double(elem.frame.height),
                    ]),
                    "enabled": .bool(elem.enabled),
                    "actionable": .bool(elem.actionable),
                    "bundle_id": .string(elem.bundleId),
                ]
                if let preview = elem.valuePreview {
                    dict["value_preview"] = .string(preview)
                }
                return .object(dict)
            }

            var resObj: [String: JSONValue] = [
                "observation_id": .string(obs.observationId),
                "captured_at_ms": .integer(obs.capturedAtMs),
                "active_app_name": .string(obs.activeAppName),
                "active_bundle_id": .string(obs.activeBundleId),
                "window_title": .string(obs.windowTitle),
                "screen_width": .double(obs.screenWidth),
                "screen_height": .double(obs.screenHeight),
                "elements_count": .integer(Int64(obs.elements.count)),
                "elements": .array(elementValues),
                "frame_changed": .bool(obs.frameChanged),
                "privacy_redacted": .bool(obs.privacyRedacted),
                "summary": .string(summaryText),
            ]
            if let shotPath = obs.screenshotPath {
                resObj["screenshot_path"] = .string(shotPath)
            }
            _ = try? await udsClient.diveReportResult(
                requestId: envelope.requestId,
                ok: true,
                result: .object(resObj)
            )

        case .execute:
            let obj = envelope.payload.objectValue ?? [:]
            let actionMap = obj["action"]?.objectValue ?? obj
            guard let action = parseDiveAction(from: actionMap) else {
                _ = try? await udsClient.diveReportResult(
                    requestId: envelope.requestId,
                    ok: false,
                    error: "无法解析 KeelDive 桌面动作指令（缺少合法 kind 或目标参数）"
                )
                return
            }

            let dryRun = obj["dry_run"]?.boolValue
                ?? obj["dryRun"]?.boolValue
                ?? diveCoordinator.status().dryRunEnabled
            let allowHighRisk = obj["allow_high_risk"]?.boolValue
                ?? obj["allowHighRisk"]?.boolValue
                ?? false

            var execResult = await diveCoordinator.execute(
                action: action,
                observation: nil,
                dryRun: dryRun,
                allowHighRisk: allowHighRisk
            )

            // 高危动作安全审批门禁：弹出原生确认框由用户授权后才允许真正执行
            if !dryRun && !execResult.executed && !execResult.aborted && execResult.risk.requiresApproval && !allowHighRisk {
                let approved = presentDiveHighRiskApprovalAlert(action: action, assessment: execResult.risk)
                if approved {
                    execResult = await diveCoordinator.execute(
                        action: action,
                        observation: nil,
                        dryRun: false,
                        allowHighRisk: true
                    )
                } else {
                    execResult = DiveExecutionResult(
                        action: execResult.action,
                        dryRun: false,
                        executed: false,
                        aborted: false,
                        risk: execResult.risk,
                        resolvedPoint: execResult.resolvedPoint,
                        message: "用户拒绝授权该高危桌面动作（已安全拦截）",
                        elapsedMs: execResult.elapsedMs
                    )
                }
            }

            var resObj: [String: JSONValue] = [
                "dry_run": .bool(execResult.dryRun),
                "executed": .bool(execResult.executed),
                "aborted": .bool(execResult.aborted),
                "risk_level": .string(execResult.risk.level.rawValue),
                "requires_approval": .bool(execResult.risk.requiresApproval),
                "risk_reasons": .array(execResult.risk.reasons.map { .string($0) }),
                "message": .string(execResult.message),
                "summary": .string(execResult.message),
                "elapsed_ms": .integer(execResult.elapsedMs),
            ]
            if let pt = execResult.resolvedPoint {
                resObj["resolved_point"] = .object([
                    "x": .double(pt.x),
                    "y": .double(pt.y),
                    "width": .double(pt.width),
                    "height": .double(pt.height),
                ])
            }

            _ = try? await udsClient.diveReportResult(
                requestId: envelope.requestId,
                ok: true,
                result: .object(resObj)
            )
            await registerDiveExecutor()

        case .abort:
            let obj = envelope.payload.objectValue ?? [:]
            let reason = obj["reason"]?.stringValue ?? "远程指令触发 KeelDive 急停"
            diveCoordinator.abort(reason: reason)
            syncFloatingBarDiveStatus()
            floatingBarPanel.showAbortFeedback("⛔ \(reason)")
            _ = try? await udsClient.diveReportResult(
                requestId: envelope.requestId,
                ok: true,
                result: .object([
                    "aborted": .bool(true),
                    "reason": .string(reason),
                    "summary": .string("已触发 KeelDive 急停：\(reason)"),
                ])
            )
            await registerDiveExecutor()
        }
    }

    private func presentDiveHighRiskApprovalAlert(
        action: DiveAction,
        assessment: DiveRiskAssessment
    ) -> Bool {
        let alert = NSAlert()
        alert.alertStyle = .warning
        alert.messageText = "KeelDive 高危桌面动作审批"
        let reasonsText = assessment.reasons.isEmpty
            ? "命中高危安全规则"
            : assessment.reasons.joined(separator: "；")
        let detail = action.reason.isEmpty ? action.kind.rawValue : action.reason
        alert.informativeText = """
        待执行动作：\(action.kind.rawValue)（\(detail)）
        风险等级：\(assessment.level.rawValue.uppercased())
        拦截原因：\(reasonsText)

        确认允许 KeelDive 执行此真实桌面操作吗？
        """
        alert.addButton(withTitle: "允许执行")
        alert.addButton(withTitle: "拒绝")
        NSApp?.activate(ignoringOtherApps: true)
        return alert.runModal() == .alertFirstButtonReturn
    }

    private func parseDiveAction(from map: [String: JSONValue]) -> DiveAction? {
        guard let rawKind = map["kind"]?.stringValue?
            .trimmingCharacters(in: .whitespacesAndNewlines),
              let kind = parseDiveActionKind(rawKind)
        else {
            return nil
        }

        let markId = (map["mark_id"]?.int64Value ?? map["markId"]?.int64Value).map { Int($0) }
        let x = numericValue(map["x"])
        let y = numericValue(map["y"])
        let text = map["text"]?.stringValue
        let keys = map["keys"]?.arrayValue?.compactMap(\.stringValue)
        let deltaX = numericValue(map["delta_x"] ?? map["deltaX"])
        let deltaY = numericValue(map["delta_y"] ?? map["deltaY"])
        let app = map["app_name_or_bundle_id"]?.stringValue
            ?? map["appNameOrBundleId"]?.stringValue
            ?? map["app"]?.stringValue
        let url = map["url"]?.stringValue
        let waitMs = (map["wait_ms"]?.int64Value ?? map["waitMs"]?.int64Value).map { UInt64(max(0, $0)) }
        let reason = map["reason"]?.stringValue ?? ""

        return DiveAction(
            kind: kind,
            markId: markId,
            x: x,
            y: y,
            text: text,
            keys: keys,
            deltaX: deltaX,
            deltaY: deltaY,
            appNameOrBundleId: app,
            url: url,
            waitMs: waitMs,
            reason: reason
        )
    }

    private func parseDiveActionKind(_ raw: String) -> DiveActionKind? {
        if let direct = DiveActionKind(rawValue: raw) {
            return direct
        }
        switch raw.lowercased() {
        case "click_element", "clickelement": return .clickElement
        case "click_point", "clickpoint": return .clickPoint
        case "double_click", "doubleclick": return .doubleClick
        case "right_click", "rightclick": return .rightClick
        case "type_text", "typetext": return .typeText
        case "hotkey": return .hotkey
        case "scroll": return .scroll
        case "focus_app", "focusapp": return .focusApp
        case "open_url", "openurl": return .openUrl
        case "wait": return .wait
        default: return nil
        }
    }

    private func numericValue(_ value: JSONValue?) -> Double? {
        guard let value else { return nil }
        switch value {
        case .double(let d): return d
        case .integer(let i): return Double(i)
        default: return nil
        }
    }
}

// MARK: - Chrome Design Mode 原生配对管理对话框

@MainActor
private final class ExtensionPairingSheetController: NSViewController {
    private var enabled: Bool
    private var listenAddr: String?
    private var pairingToken: String?
    private let onToggleGateway: @MainActor (Bool) async throws -> ExtensionGatewayToggleResult

    private let statusBadgeLabel = NSTextField(labelWithString: "")
    private let addrField = NSTextField()
    private let tokenField = NSTextField()
    private let copyAddrButton = NSButton(title: "复制地址", target: nil, action: nil)
    private let copyTokenButton = NSButton(title: "复制 Token", target: nil, action: nil)
    private let copyPairButton = NSButton(title: "一键复制配对信息", target: nil, action: nil)
    private let toggleButton = NSButton(title: "", target: nil, action: nil)
    private let closeButton = NSButton(title: "关闭", target: nil, action: nil)
    private let feedbackLabel = NSTextField(wrappingLabelWithString: "")
    private let spinner = NSProgressIndicator()

    init(
        initialEnabled: Bool,
        initialListenAddr: String?,
        initialPairingToken: String?,
        onToggleGateway: @escaping @MainActor (Bool) async throws -> ExtensionGatewayToggleResult
    ) {
        self.enabled = initialEnabled
        self.listenAddr = initialListenAddr
        self.pairingToken = initialPairingToken
        self.onToggleGateway = onToggleGateway
        super.init(nibName: nil, bundle: nil)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    override func loadView() {
        let root = NSView(frame: NSRect(x: 0, y: 0, width: 540, height: 325))

        let titleLabel = NSTextField(labelWithString: "Chrome Design Mode 配对管理")
        titleLabel.translatesAutoresizingMaskIntoConstraints = false
        titleLabel.font = NSFont.systemFont(ofSize: 15, weight: .semibold)

        let subtitleLabel = NSTextField(
            wrappingLabelWithString: "默认完全关闭（0 监听端口）。按需开启后将在 127.0.0.1 随机端口提供短期 WebSocket 桥接，并严格校验 Host、Origin 与 32 字节一次性配对 Token。"
        )
        subtitleLabel.translatesAutoresizingMaskIntoConstraints = false
        subtitleLabel.font = NSFont.systemFont(ofSize: 12)
        subtitleLabel.textColor = .secondaryLabelColor

        statusBadgeLabel.translatesAutoresizingMaskIntoConstraints = false
        statusBadgeLabel.font = NSFont.systemFont(ofSize: 12, weight: .semibold)

        let addrTitle = NSTextField(labelWithString: "监听地址:")
        addrTitle.translatesAutoresizingMaskIntoConstraints = false
        addrTitle.font = NSFont.systemFont(ofSize: 12, weight: .medium)

        addrField.translatesAutoresizingMaskIntoConstraints = false
        addrField.isEditable = false
        addrField.isSelectable = true
        addrField.font = NSFont.monospacedSystemFont(ofSize: 12, weight: .regular)
        addrField.placeholderString = "未开启（当前 0 监听端口）"

        copyAddrButton.translatesAutoresizingMaskIntoConstraints = false
        copyAddrButton.bezelStyle = .rounded
        copyAddrButton.controlSize = .small
        copyAddrButton.target = self
        copyAddrButton.action = #selector(handleCopyAddr)

        let tokenTitle = NSTextField(labelWithString: "配对 Token:")
        tokenTitle.translatesAutoresizingMaskIntoConstraints = false
        tokenTitle.font = NSFont.systemFont(ofSize: 12, weight: .medium)

        tokenField.translatesAutoresizingMaskIntoConstraints = false
        tokenField.isEditable = false
        tokenField.isSelectable = true
        tokenField.font = NSFont.monospacedSystemFont(ofSize: 11.5, weight: .regular)
        tokenField.placeholderString = "开启网关后自动生成 64 位随机 Hex Token"

        copyTokenButton.translatesAutoresizingMaskIntoConstraints = false
        copyTokenButton.bezelStyle = .rounded
        copyTokenButton.controlSize = .small
        copyTokenButton.target = self
        copyTokenButton.action = #selector(handleCopyToken)

        let guideLabel = NSTextField(
            wrappingLabelWithString: "Chrome 加载目录：打开 chrome://extensions → 启用「开发者模式」→ 加载已解压的扩展程序 → 选择 extensions/chrome-design-mode"
        )
        guideLabel.translatesAutoresizingMaskIntoConstraints = false
        guideLabel.font = NSFont.systemFont(ofSize: 11.5)
        guideLabel.textColor = .tertiaryLabelColor

        spinner.translatesAutoresizingMaskIntoConstraints = false
        spinner.style = .spinning
        spinner.controlSize = .small
        spinner.isDisplayedWhenStopped = false

        feedbackLabel.translatesAutoresizingMaskIntoConstraints = false
        feedbackLabel.font = NSFont.systemFont(ofSize: 11.5)
        feedbackLabel.textColor = .secondaryLabelColor

        copyPairButton.translatesAutoresizingMaskIntoConstraints = false
        copyPairButton.bezelStyle = .rounded
        copyPairButton.target = self
        copyPairButton.action = #selector(handleCopyPairingBundle)

        toggleButton.translatesAutoresizingMaskIntoConstraints = false
        toggleButton.bezelStyle = .rounded
        toggleButton.target = self
        toggleButton.action = #selector(handleToggleGateway)

        closeButton.translatesAutoresizingMaskIntoConstraints = false
        closeButton.bezelStyle = .rounded
        closeButton.keyEquivalent = "\u{1b}"
        closeButton.target = self
        closeButton.action = #selector(handleClose)

        root.addSubview(titleLabel)
        root.addSubview(subtitleLabel)
        root.addSubview(statusBadgeLabel)
        root.addSubview(addrTitle)
        root.addSubview(addrField)
        root.addSubview(copyAddrButton)
        root.addSubview(tokenTitle)
        root.addSubview(tokenField)
        root.addSubview(copyTokenButton)
        root.addSubview(guideLabel)
        root.addSubview(spinner)
        root.addSubview(feedbackLabel)
        root.addSubview(copyPairButton)
        root.addSubview(toggleButton)
        root.addSubview(closeButton)

        NSLayoutConstraint.activate([
            titleLabel.leadingAnchor.constraint(equalTo: root.leadingAnchor, constant: 20),
            titleLabel.topAnchor.constraint(equalTo: root.topAnchor, constant: 20),

            statusBadgeLabel.trailingAnchor.constraint(equalTo: root.trailingAnchor, constant: -20),
            statusBadgeLabel.centerYAnchor.constraint(equalTo: titleLabel.centerYAnchor),

            subtitleLabel.leadingAnchor.constraint(equalTo: titleLabel.leadingAnchor),
            subtitleLabel.trailingAnchor.constraint(equalTo: root.trailingAnchor, constant: -20),
            subtitleLabel.topAnchor.constraint(equalTo: titleLabel.bottomAnchor, constant: 8),

            addrTitle.leadingAnchor.constraint(equalTo: titleLabel.leadingAnchor),
            addrTitle.topAnchor.constraint(equalTo: subtitleLabel.bottomAnchor, constant: 18),
            addrTitle.widthAnchor.constraint(equalToConstant: 78),

            addrField.leadingAnchor.constraint(equalTo: addrTitle.trailingAnchor, constant: 8),
            addrField.centerYAnchor.constraint(equalTo: addrTitle.centerYAnchor),

            copyAddrButton.leadingAnchor.constraint(equalTo: addrField.trailingAnchor, constant: 8),
            copyAddrButton.trailingAnchor.constraint(equalTo: root.trailingAnchor, constant: -20),
            copyAddrButton.centerYAnchor.constraint(equalTo: addrTitle.centerYAnchor),
            copyAddrButton.widthAnchor.constraint(equalToConstant: 86),

            tokenTitle.leadingAnchor.constraint(equalTo: titleLabel.leadingAnchor),
            tokenTitle.topAnchor.constraint(equalTo: addrTitle.bottomAnchor, constant: 14),
            tokenTitle.widthAnchor.constraint(equalToConstant: 78),

            tokenField.leadingAnchor.constraint(equalTo: tokenTitle.trailingAnchor, constant: 8),
            tokenField.centerYAnchor.constraint(equalTo: tokenTitle.centerYAnchor),

            copyTokenButton.leadingAnchor.constraint(equalTo: tokenField.trailingAnchor, constant: 8),
            copyTokenButton.trailingAnchor.constraint(equalTo: root.trailingAnchor, constant: -20),
            copyTokenButton.centerYAnchor.constraint(equalTo: tokenTitle.centerYAnchor),
            copyTokenButton.widthAnchor.constraint(equalToConstant: 86),

            guideLabel.leadingAnchor.constraint(equalTo: titleLabel.leadingAnchor),
            guideLabel.trailingAnchor.constraint(equalTo: root.trailingAnchor, constant: -20),
            guideLabel.topAnchor.constraint(equalTo: tokenTitle.bottomAnchor, constant: 16),

            spinner.leadingAnchor.constraint(equalTo: titleLabel.leadingAnchor),
            spinner.topAnchor.constraint(equalTo: guideLabel.bottomAnchor, constant: 14),

            feedbackLabel.leadingAnchor.constraint(equalTo: spinner.trailingAnchor, constant: 8),
            feedbackLabel.trailingAnchor.constraint(equalTo: root.trailingAnchor, constant: -20),
            feedbackLabel.centerYAnchor.constraint(equalTo: spinner.centerYAnchor),

            copyPairButton.leadingAnchor.constraint(equalTo: titleLabel.leadingAnchor),
            copyPairButton.bottomAnchor.constraint(equalTo: root.bottomAnchor, constant: -18),
            copyPairButton.topAnchor.constraint(greaterThanOrEqualTo: feedbackLabel.bottomAnchor, constant: 14),

            closeButton.trailingAnchor.constraint(equalTo: root.trailingAnchor, constant: -20),
            closeButton.centerYAnchor.constraint(equalTo: copyPairButton.centerYAnchor),

            toggleButton.trailingAnchor.constraint(equalTo: closeButton.leadingAnchor, constant: -10),
            toggleButton.centerYAnchor.constraint(equalTo: copyPairButton.centerYAnchor),
        ])

        self.view = root
        refreshUiState()
    }

    private func refreshUiState() {
        if enabled {
            statusBadgeLabel.stringValue = "● Design Mode · 1 临时端口"
            statusBadgeLabel.textColor = .systemOrange
            addrField.stringValue = listenAddr ?? ""
            tokenField.stringValue = pairingToken ?? ""
            toggleButton.title = "关闭网关（回归 0 端口）"
            toggleButton.contentTintColor = .systemRed
            let hasInfo = !(listenAddr ?? "").isEmpty && !(pairingToken ?? "").isEmpty
            copyAddrButton.isEnabled = !(listenAddr ?? "").isEmpty
            copyTokenButton.isEnabled = !(pairingToken ?? "").isEmpty
            copyPairButton.isEnabled = hasInfo
        } else {
            statusBadgeLabel.stringValue = "● 零端口安全模式 (0 端口)"
            statusBadgeLabel.textColor = .systemGreen
            addrField.stringValue = ""
            tokenField.stringValue = ""
            toggleButton.title = "开启扩展网关"
            toggleButton.contentTintColor = nil
            copyAddrButton.isEnabled = false
            copyTokenButton.isEnabled = false
            copyPairButton.isEnabled = false
        }
    }

    private func copyToPasteboard(_ text: String, notice: String) {
        let pb = NSPasteboard.general
        pb.clearContents()
        pb.setString(text, forType: .string)
        feedbackLabel.textColor = .systemGreen
        feedbackLabel.stringValue = notice
    }

    @objc private func handleCopyAddr() {
        guard let addr = listenAddr, !addr.isEmpty else { return }
        copyToPasteboard(addr, notice: "已复制监听地址 \(addr)")
    }

    @objc private func handleCopyToken() {
        guard let token = pairingToken, !token.isEmpty else { return }
        copyToPasteboard(token, notice: "已复制 64 位配对 Token")
    }

    @objc private func handleCopyPairingBundle() {
        guard let addr = listenAddr, !addr.isEmpty,
              let token = pairingToken, !token.isEmpty
        else { return }
        let bundleText = "监听地址: \(addr)\n配对 Token: \(token)"
        copyToPasteboard(bundleText, notice: "已复制完整配对地址与 Token")
    }

    @objc private func handleToggleGateway() {
        let targetEnabled = !enabled
        toggleButton.isEnabled = false
        spinner.startAnimation(nil)
        feedbackLabel.textColor = .secondaryLabelColor
        feedbackLabel.stringValue = targetEnabled ? "正在绑定 127.0.0.1 随机端口..." : "正在关闭网关并释放端口..."

        Task { @MainActor [weak self] in
            guard let self else { return }
            defer {
                self.spinner.stopAnimation(nil)
                self.toggleButton.isEnabled = true
            }
            do {
                let res = try await self.onToggleGateway(targetEnabled)
                self.enabled = res.enabled
                self.listenAddr = res.listenAddr
                self.pairingToken = res.enabled ? res.pairingToken : nil
                self.refreshUiState()
                self.feedbackLabel.textColor = res.enabled ? .systemOrange : .systemGreen
                self.feedbackLabel.stringValue = res.enabled
                    ? "网关已开启（\(res.listenAddr ?? "-")），用完请及时关闭回归 0 端口。"
                    : "网关已关闭，已恢复 0 监听端口绿盾安全状态。"
            } catch {
                self.feedbackLabel.textColor = .systemRed
                self.feedbackLabel.stringValue = "操作失败：\(error.localizedDescription)"
            }
        }
    }

    @objc private func handleClose() {
        if let sheetWindow = view.window, let parent = sheetWindow.sheetParent {
            parent.endSheet(sheetWindow)
        } else {
            dismiss(nil)
        }
    }
}

// MARK: - Steering Queue 队列详情 Popover

@MainActor
private final class SteeringQueuePopoverViewController: NSViewController {
    private let sessionId: String
    private var items: [QueuedPromptItem]
    private let stackView = NSStackView()
    private let countLabel = NSTextField(labelWithString: "")
    private let clearButton = NSButton(title: "清空队列", target: nil, action: nil)

    var onPromote: ((String) -> Void)?
    var onRemove: ((String) -> Void)?
    var onClear: (() -> Void)?

    init(sessionId: String, items: [QueuedPromptItem]) {
        self.sessionId = sessionId
        self.items = items
        super.init(nibName: nil, bundle: nil)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    override func loadView() {
        let root = NSView(frame: NSRect(x: 0, y: 0, width: 420, height: 280))

        let titleLabel = NSTextField(labelWithString: "Steering Queue · 运行中排队指令")
        titleLabel.translatesAutoresizingMaskIntoConstraints = false
        titleLabel.font = NSFont.systemFont(ofSize: 13, weight: .semibold)

        countLabel.translatesAutoresizingMaskIntoConstraints = false
        countLabel.font = NSFont.monospacedDigitSystemFont(ofSize: 11, weight: .regular)
        countLabel.textColor = .secondaryLabelColor

        clearButton.translatesAutoresizingMaskIntoConstraints = false
        clearButton.bezelStyle = .rounded
        clearButton.controlSize = .small
        clearButton.target = self
        clearButton.action = #selector(handleClearClick)

        let scrollView = NSScrollView()
        scrollView.translatesAutoresizingMaskIntoConstraints = false
        scrollView.hasVerticalScroller = true
        scrollView.borderType = .bezelBorder

        stackView.translatesAutoresizingMaskIntoConstraints = false
        stackView.orientation = .vertical
        stackView.alignment = .leading
        stackView.spacing = 6
        stackView.edgeInsets = NSEdgeInsets(top: 8, left: 8, bottom: 8, right: 8)

        let docView = NSView(frame: NSRect(x: 0, y: 0, width: 380, height: 180))
        docView.translatesAutoresizingMaskIntoConstraints = false
        docView.addSubview(stackView)
        NSLayoutConstraint.activate([
            stackView.leadingAnchor.constraint(equalTo: docView.leadingAnchor),
            stackView.trailingAnchor.constraint(equalTo: docView.trailingAnchor),
            stackView.topAnchor.constraint(equalTo: docView.topAnchor),
            stackView.bottomAnchor.constraint(lessThanOrEqualTo: docView.bottomAnchor),
            docView.widthAnchor.constraint(equalToConstant: 384),
        ])
        scrollView.documentView = docView

        root.addSubview(titleLabel)
        root.addSubview(countLabel)
        root.addSubview(clearButton)
        root.addSubview(scrollView)

        NSLayoutConstraint.activate([
            titleLabel.leadingAnchor.constraint(equalTo: root.leadingAnchor, constant: 14),
            titleLabel.topAnchor.constraint(equalTo: root.topAnchor, constant: 12),

            clearButton.trailingAnchor.constraint(equalTo: root.trailingAnchor, constant: -14),
            clearButton.centerYAnchor.constraint(equalTo: titleLabel.centerYAnchor),

            countLabel.leadingAnchor.constraint(equalTo: titleLabel.leadingAnchor),
            countLabel.trailingAnchor.constraint(equalTo: clearButton.trailingAnchor),
            countLabel.topAnchor.constraint(equalTo: titleLabel.bottomAnchor, constant: 4),

            scrollView.leadingAnchor.constraint(equalTo: titleLabel.leadingAnchor),
            scrollView.trailingAnchor.constraint(equalTo: clearButton.trailingAnchor),
            scrollView.topAnchor.constraint(equalTo: countLabel.bottomAnchor, constant: 10),
            scrollView.bottomAnchor.constraint(equalTo: root.bottomAnchor, constant: -12),
        ])

        self.view = root
        rebuildRows()
    }

    func reload(items: [QueuedPromptItem]) {
        self.items = items
        rebuildRows()
    }

    private func rebuildRows() {
        stackView.arrangedSubviews.forEach {
            stackView.removeArrangedSubview($0)
            $0.removeFromSuperview()
        }

        countLabel.stringValue = "会话 \(sessionId) · 待发送 \(items.count) 条（Agent 空闲或完成后自动依次注入）"
        clearButton.isEnabled = !items.isEmpty

        if items.isEmpty {
            let emptyLabel = NSTextField(labelWithString: "当前队列为空，可在终端底部输入指令按回车排队。")
            emptyLabel.font = NSFont.systemFont(ofSize: 11.5)
            emptyLabel.textColor = .tertiaryLabelColor
            stackView.addArrangedSubview(emptyLabel)
            return
        }

        for (index, item) in items.enumerated() {
            let row = NSView()
            row.translatesAutoresizingMaskIntoConstraints = false
            row.wantsLayer = true
            row.layer?.backgroundColor = NSColor.controlBackgroundColor.withAlphaComponent(0.45).cgColor
            row.layer?.cornerRadius = 6

            let indexLabel = NSTextField(labelWithString: "#\(index + 1)")
            indexLabel.translatesAutoresizingMaskIntoConstraints = false
            indexLabel.font = NSFont.monospacedDigitSystemFont(ofSize: 11, weight: .semibold)
            indexLabel.textColor = index == 0 ? .systemTeal : .secondaryLabelColor

            let promptLabel = NSTextField(wrappingLabelWithString: item.promptText)
            promptLabel.translatesAutoresizingMaskIntoConstraints = false
            promptLabel.font = NSFont.systemFont(ofSize: 11.5)
            promptLabel.maximumNumberOfLines = 3
            promptLabel.lineBreakMode = .byTruncatingTail
            promptLabel.toolTip = item.promptText

            let promoteBtn = QueueItemActionButton(title: "置顶", itemId: item.id, target: self, action: #selector(handlePromoteClick(_:)))
            promoteBtn.bezelStyle = .rounded
            promoteBtn.controlSize = .mini
            promoteBtn.isEnabled = index > 0

            let removeBtn = QueueItemActionButton(title: "删除", itemId: item.id, target: self, action: #selector(handleRemoveClick(_:)))
            removeBtn.bezelStyle = .rounded
            removeBtn.controlSize = .mini
            removeBtn.contentTintColor = .systemRed

            row.addSubview(indexLabel)
            row.addSubview(promptLabel)
            row.addSubview(promoteBtn)
            row.addSubview(removeBtn)

            NSLayoutConstraint.activate([
                indexLabel.leadingAnchor.constraint(equalTo: row.leadingAnchor, constant: 8),
                indexLabel.topAnchor.constraint(equalTo: row.topAnchor, constant: 8),
                indexLabel.widthAnchor.constraint(equalToConstant: 26),

                promptLabel.leadingAnchor.constraint(equalTo: indexLabel.trailingAnchor, constant: 6),
                promptLabel.topAnchor.constraint(equalTo: row.topAnchor, constant: 7),
                promptLabel.bottomAnchor.constraint(equalTo: row.bottomAnchor, constant: -7),
                promptLabel.trailingAnchor.constraint(lessThanOrEqualTo: promoteBtn.leadingAnchor, constant: -8),

                removeBtn.trailingAnchor.constraint(equalTo: row.trailingAnchor, constant: -8),
                removeBtn.centerYAnchor.constraint(equalTo: row.centerYAnchor),

                promoteBtn.trailingAnchor.constraint(equalTo: removeBtn.leadingAnchor, constant: -4),
                promoteBtn.centerYAnchor.constraint(equalTo: row.centerYAnchor),
            ])

            stackView.addArrangedSubview(row)
            row.widthAnchor.constraint(equalTo: stackView.widthAnchor, constant: -16).isActive = true
        }
    }

    @objc private func handlePromoteClick(_ sender: QueueItemActionButton) {
        onPromote?(sender.itemId)
    }

    @objc private func handleRemoveClick(_ sender: QueueItemActionButton) {
        onRemove?(sender.itemId)
    }

    @objc private func handleClearClick() {
        onClear?()
    }
}

@MainActor
private final class QueueItemActionButton: NSButton {
    let itemId: String

    init(title: String, itemId: String, target: AnyObject?, action: Selector?) {
        self.itemId = itemId
        super.init(frame: .zero)
        self.title = title
        self.target = target
        self.action = action
        self.translatesAutoresizingMaskIntoConstraints = false
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }
}

// MARK: - 右侧多模式工作区容器控制器

@MainActor
private final class WorkspaceContainerViewController: NSViewController {
    private let topBar = NSView()
    private let titleLabel = NSTextField(labelWithString: "未选择 Worktree")
    private let metaLabel = NSTextField(labelWithString: "请在左侧选择或添加 Git 仓库")
    private let modeSegmented = NSSegmentedControl(
        labels: ["原生终端", "Web 审阅/看板/赛马", "双屏 终端+Diff"],
        trackingMode: .selectOne,
        target: nil,
        action: nil
    )
    private let suspendToggleButton = NSButton(title: "休眠", target: nil, action: nil)

    // 守护进程离线提示条
    private let daemonBanner = NSView()
    private let daemonBannerLabel = NSTextField(labelWithString: "")
    private let retryButton = NSButton(title: "重试连接", target: nil, action: nil)

    // 主内容切换区
    private let contentHost = NSView()
    private let terminalContainer = NSView()
    private let terminalPaneWrapper = NSView()
    private let terminalSurfaceSlot = NSView()
    private let webContainer = NSView()
    private let splitView = NSSplitView()
    private let splitLeftPane = NSView()
    private let splitRightPane = NSView()

    // 底部 Steering Queue 极简紧凑输入条
    private let steeringBar = NSView()
    private let steeringInputField = NSTextField()
    private let steeringSendButton = NSButton(title: "排队/发送", target: nil, action: nil)
    private let steeringQueueButton = NSButton(title: "队列 (0)", target: nil, action: nil)
    private weak var activeQueuePopover: NSPopover?
    private weak var activeQueuePopoverVC: SteeringQueuePopoverViewController?
    private var activeQueuePopoverSessionId: String?

    // 未启动会话时的快捷引导面板
    private let emptyTerminalPlaceholder = NSView()
    private let agentPopup = NSPopUpButton()
    private let quickPromptField = NSTextField()
    private let launchAgentButton = NSButton(title: "启动 Agent 会话", target: nil, action: nil)

    private var availableAgents: [AvailableAgentInfo] = []
    private var currentSessionId: String?
    private var currentQueueCount: Int = 0
    private var activeSurface: (any TerminalSurfaceView)?
    private weak var webBridgeController: WebBridgeController?
    private(set) var currentMode: WorkspaceDisplayMode = .terminal

    var onRetryConnect: (() -> Void)?
    var onSpawnRequested: ((AgentKind, String?) -> Void)?
    var onSpawnAvailableRequested: ((AvailableAgentInfo, String?) -> Void)?
    var onToggleSuspendRequested: (() -> Void)?
    var onQueuePromptRequested: ((String, String) -> Void)?
    var onFetchQueueRequested: ((String) async throws -> [QueuedPromptItem])?
    var onPromoteQueuedPrompt: ((String, String) async -> Void)?
    var onRemoveQueuedPrompt: ((String, String) async -> Void)?
    var onClearQueueRequested: ((String) async -> Void)?

    override func loadView() {
        let root = NSView(frame: NSRect(x: 0, y: 0, width: 920, height: 680))

        // 顶部工具栏
        topBar.translatesAutoresizingMaskIntoConstraints = false
        titleLabel.translatesAutoresizingMaskIntoConstraints = false
        titleLabel.font = NSFont.systemFont(ofSize: 13.5, weight: .semibold)

        metaLabel.translatesAutoresizingMaskIntoConstraints = false
        metaLabel.font = NSFont.monospacedDigitSystemFont(ofSize: 11.5, weight: .regular)
        metaLabel.textColor = .secondaryLabelColor

        modeSegmented.translatesAutoresizingMaskIntoConstraints = false
        modeSegmented.selectedSegment = 0
        modeSegmented.target = self
        modeSegmented.action = #selector(handleModeChanged)

        suspendToggleButton.translatesAutoresizingMaskIntoConstraints = false
        suspendToggleButton.bezelStyle = .rounded
        suspendToggleButton.controlSize = .small
        suspendToggleButton.isHidden = true
        suspendToggleButton.target = self
        suspendToggleButton.action = #selector(handleSuspendToggle)

        topBar.addSubview(titleLabel)
        topBar.addSubview(metaLabel)
        topBar.addSubview(suspendToggleButton)
        topBar.addSubview(modeSegmented)

        // Daemon 离线横幅
        daemonBanner.translatesAutoresizingMaskIntoConstraints = false
        daemonBanner.wantsLayer = true
        daemonBanner.layer?.backgroundColor = NSColor.systemOrange.withAlphaComponent(0.14).cgColor
        daemonBanner.isHidden = true

        daemonBannerLabel.translatesAutoresizingMaskIntoConstraints = false
        daemonBannerLabel.font = NSFont.systemFont(ofSize: 12)
        daemonBannerLabel.textColor = .systemOrange

        retryButton.translatesAutoresizingMaskIntoConstraints = false
        retryButton.bezelStyle = .rounded
        retryButton.controlSize = .small
        retryButton.target = self
        retryButton.action = #selector(handleRetryClick)

        daemonBanner.addSubview(daemonBannerLabel)
        daemonBanner.addSubview(retryButton)

        let topDivider = NSBox()
        topDivider.translatesAutoresizingMaskIntoConstraints = false
        topDivider.boxType = .separator

        contentHost.translatesAutoresizingMaskIntoConstraints = false
        terminalContainer.translatesAutoresizingMaskIntoConstraints = false
        terminalPaneWrapper.translatesAutoresizingMaskIntoConstraints = false
        terminalSurfaceSlot.translatesAutoresizingMaskIntoConstraints = false
        webContainer.translatesAutoresizingMaskIntoConstraints = false
        splitView.translatesAutoresizingMaskIntoConstraints = false
        splitView.isVertical = true
        splitView.dividerStyle = .thin
        splitLeftPane.translatesAutoresizingMaskIntoConstraints = false
        splitRightPane.translatesAutoresizingMaskIntoConstraints = false
        splitView.addArrangedSubview(splitLeftPane)
        splitView.addArrangedSubview(splitRightPane)

        setupSteeringQueueBar()
        setupEmptyTerminalPlaceholder()

        root.addSubview(topBar)
        root.addSubview(daemonBanner)
        root.addSubview(topDivider)
        root.addSubview(contentHost)

        let bannerHeightZero = daemonBanner.heightAnchor.constraint(equalToConstant: 0)
        bannerHeightZero.priority = .defaultHigh

        NSLayoutConstraint.activate([
            topBar.leadingAnchor.constraint(equalTo: root.leadingAnchor, constant: 16),
            topBar.trailingAnchor.constraint(equalTo: root.trailingAnchor, constant: -16),
            topBar.topAnchor.constraint(equalTo: root.topAnchor, constant: 10),
            topBar.heightAnchor.constraint(equalToConstant: 36),

            titleLabel.leadingAnchor.constraint(equalTo: topBar.leadingAnchor),
            titleLabel.topAnchor.constraint(equalTo: topBar.topAnchor),

            metaLabel.leadingAnchor.constraint(equalTo: topBar.leadingAnchor),
            metaLabel.topAnchor.constraint(equalTo: titleLabel.bottomAnchor, constant: 2),

            modeSegmented.trailingAnchor.constraint(equalTo: topBar.trailingAnchor),
            modeSegmented.centerYAnchor.constraint(equalTo: topBar.centerYAnchor),

            suspendToggleButton.trailingAnchor.constraint(equalTo: modeSegmented.leadingAnchor, constant: -10),
            suspendToggleButton.centerYAnchor.constraint(equalTo: topBar.centerYAnchor),

            daemonBanner.leadingAnchor.constraint(equalTo: root.leadingAnchor),
            daemonBanner.trailingAnchor.constraint(equalTo: root.trailingAnchor),
            daemonBanner.topAnchor.constraint(equalTo: topBar.bottomAnchor, constant: 8),

            daemonBannerLabel.leadingAnchor.constraint(equalTo: daemonBanner.leadingAnchor, constant: 16),
            daemonBannerLabel.centerYAnchor.constraint(equalTo: daemonBanner.centerYAnchor),
            daemonBannerLabel.trailingAnchor.constraint(lessThanOrEqualTo: retryButton.leadingAnchor, constant: -12),

            retryButton.trailingAnchor.constraint(equalTo: daemonBanner.trailingAnchor, constant: -16),
            retryButton.centerYAnchor.constraint(equalTo: daemonBanner.centerYAnchor),

            topDivider.leadingAnchor.constraint(equalTo: root.leadingAnchor),
            topDivider.trailingAnchor.constraint(equalTo: root.trailingAnchor),
            topDivider.topAnchor.constraint(equalTo: daemonBanner.bottomAnchor),

            contentHost.leadingAnchor.constraint(equalTo: root.leadingAnchor),
            contentHost.trailingAnchor.constraint(equalTo: root.trailingAnchor),
            contentHost.topAnchor.constraint(equalTo: topDivider.bottomAnchor),
            contentHost.bottomAnchor.constraint(equalTo: root.bottomAnchor),
        ])

        self.view = root
        applyModeLayout()
    }

    private func setupEmptyTerminalPlaceholder() {
        emptyTerminalPlaceholder.translatesAutoresizingMaskIntoConstraints = false

        let card = NSView()
        card.translatesAutoresizingMaskIntoConstraints = false
        card.wantsLayer = true
        card.layer?.backgroundColor = NSColor.controlBackgroundColor.withAlphaComponent(0.6).cgColor
        card.layer?.cornerRadius = 12

        let hintTitle = NSTextField(labelWithString: "准备在隔离 Worktree 中启动编码 Agent")
        hintTitle.translatesAutoresizingMaskIntoConstraints = false
        hintTitle.font = NSFont.systemFont(ofSize: 15, weight: .semibold)

        let backendName = TerminalBackendKind.current == .ghostty ? "Ghostty GPU 渲染" : "SwiftTerm 兼容渲染"
        let hintSub = NSTextField(
            wrappingLabelWithString: "当前终端引擎：\(backendName)（纯 UDS 流式模式）。选择 Agent 并输入提示词即可启动。"
        )
        hintSub.translatesAutoresizingMaskIntoConstraints = false
        hintSub.font = NSFont.systemFont(ofSize: 12)
        hintSub.textColor = .secondaryLabelColor

        agentPopup.translatesAutoresizingMaskIntoConstraints = false
        rebuildAgentPopupItems()

        quickPromptField.translatesAutoresizingMaskIntoConstraints = false
        quickPromptField.placeholderString = "可选：输入下发给 Agent 的初始任务 Prompt..."

        launchAgentButton.translatesAutoresizingMaskIntoConstraints = false
        launchAgentButton.bezelStyle = .rounded
        launchAgentButton.target = self
        launchAgentButton.action = #selector(handleLaunchAgentClick)

        card.addSubview(hintTitle)
        card.addSubview(hintSub)
        card.addSubview(agentPopup)
        card.addSubview(quickPromptField)
        card.addSubview(launchAgentButton)

        emptyTerminalPlaceholder.addSubview(card)

        NSLayoutConstraint.activate([
            card.centerXAnchor.constraint(equalTo: emptyTerminalPlaceholder.centerXAnchor),
            card.centerYAnchor.constraint(equalTo: emptyTerminalPlaceholder.centerYAnchor),
            card.widthAnchor.constraint(equalToConstant: 480),

            hintTitle.leadingAnchor.constraint(equalTo: card.leadingAnchor, constant: 22),
            hintTitle.trailingAnchor.constraint(equalTo: card.trailingAnchor, constant: -22),
            hintTitle.topAnchor.constraint(equalTo: card.topAnchor, constant: 20),

            hintSub.leadingAnchor.constraint(equalTo: hintTitle.leadingAnchor),
            hintSub.trailingAnchor.constraint(equalTo: hintTitle.trailingAnchor),
            hintSub.topAnchor.constraint(equalTo: hintTitle.bottomAnchor, constant: 6),

            agentPopup.leadingAnchor.constraint(equalTo: hintTitle.leadingAnchor),
            agentPopup.topAnchor.constraint(equalTo: hintSub.bottomAnchor, constant: 16),
            agentPopup.widthAnchor.constraint(equalToConstant: 185),

            quickPromptField.leadingAnchor.constraint(equalTo: agentPopup.trailingAnchor, constant: 10),
            quickPromptField.trailingAnchor.constraint(equalTo: hintTitle.trailingAnchor),
            quickPromptField.centerYAnchor.constraint(equalTo: agentPopup.centerYAnchor),

            launchAgentButton.trailingAnchor.constraint(equalTo: hintTitle.trailingAnchor),
            launchAgentButton.topAnchor.constraint(equalTo: quickPromptField.bottomAnchor, constant: 16),
            launchAgentButton.bottomAnchor.constraint(equalTo: card.bottomAnchor, constant: -20),
        ])
    }

    private func setupSteeringQueueBar() {
        steeringBar.translatesAutoresizingMaskIntoConstraints = false
        steeringBar.wantsLayer = true
        steeringBar.layer?.backgroundColor = NSColor.windowBackgroundColor.withAlphaComponent(0.95).cgColor

        let divider = NSBox()
        divider.translatesAutoresizingMaskIntoConstraints = false
        divider.boxType = .separator

        steeringInputField.translatesAutoresizingMaskIntoConstraints = false
        steeringInputField.placeholderString = "输入下一条指令并回车（运行中自动排队，空闲时直接发送）..."
        steeringInputField.font = NSFont.systemFont(ofSize: 12)
        steeringInputField.target = self
        steeringInputField.action = #selector(handleSteeringSubmit)
        steeringInputField.isEnabled = false

        steeringSendButton.translatesAutoresizingMaskIntoConstraints = false
        steeringSendButton.bezelStyle = .rounded
        steeringSendButton.controlSize = .small
        steeringSendButton.target = self
        steeringSendButton.action = #selector(handleSteeringSubmit)
        steeringSendButton.isEnabled = false

        steeringQueueButton.translatesAutoresizingMaskIntoConstraints = false
        steeringQueueButton.bezelStyle = .rounded
        steeringQueueButton.controlSize = .small
        steeringQueueButton.target = self
        steeringQueueButton.action = #selector(handleShowQueuePopover)
        steeringQueueButton.isEnabled = false
        steeringQueueButton.toolTip = "查看、置顶、删除或清空当前会话的 Steering Queue 排队指令"

        steeringBar.addSubview(divider)
        steeringBar.addSubview(steeringInputField)
        steeringBar.addSubview(steeringSendButton)
        steeringBar.addSubview(steeringQueueButton)

        terminalPaneWrapper.addSubview(terminalSurfaceSlot)
        terminalPaneWrapper.addSubview(steeringBar)

        NSLayoutConstraint.activate([
            terminalSurfaceSlot.leadingAnchor.constraint(equalTo: terminalPaneWrapper.leadingAnchor),
            terminalSurfaceSlot.trailingAnchor.constraint(equalTo: terminalPaneWrapper.trailingAnchor),
            terminalSurfaceSlot.topAnchor.constraint(equalTo: terminalPaneWrapper.topAnchor),
            terminalSurfaceSlot.bottomAnchor.constraint(equalTo: steeringBar.topAnchor),

            steeringBar.leadingAnchor.constraint(equalTo: terminalPaneWrapper.leadingAnchor),
            steeringBar.trailingAnchor.constraint(equalTo: terminalPaneWrapper.trailingAnchor),
            steeringBar.bottomAnchor.constraint(equalTo: terminalPaneWrapper.bottomAnchor),
            steeringBar.heightAnchor.constraint(equalToConstant: 38),

            divider.leadingAnchor.constraint(equalTo: steeringBar.leadingAnchor),
            divider.trailingAnchor.constraint(equalTo: steeringBar.trailingAnchor),
            divider.topAnchor.constraint(equalTo: steeringBar.topAnchor),

            steeringInputField.leadingAnchor.constraint(equalTo: steeringBar.leadingAnchor, constant: 10),
            steeringInputField.centerYAnchor.constraint(equalTo: steeringBar.centerYAnchor, constant: 1),

            steeringSendButton.leadingAnchor.constraint(equalTo: steeringInputField.trailingAnchor, constant: 8),
            steeringSendButton.centerYAnchor.constraint(equalTo: steeringInputField.centerYAnchor),

            steeringQueueButton.leadingAnchor.constraint(equalTo: steeringSendButton.trailingAnchor, constant: 6),
            steeringQueueButton.trailingAnchor.constraint(equalTo: steeringBar.trailingAnchor, constant: -10),
            steeringQueueButton.centerYAnchor.constraint(equalTo: steeringInputField.centerYAnchor),
        ])
    }

    func updateAvailableAgents(_ agents: [AvailableAgentInfo]) {
        self.availableAgents = agents
        rebuildAgentPopupItems()
    }

    private func rebuildAgentPopupItems() {
        let prevSelectedId = (agentPopup.selectedItem?.representedObject as? AvailableAgentInfo)?.id
            ?? (agentPopup.selectedItem?.representedObject as? String)
        agentPopup.removeAllItems()

        let source: [AvailableAgentInfo] = availableAgents.isEmpty
            ? AgentKind.allCases.filter { $0 != .custom }.map {
                AvailableAgentInfo(
                    kind: $0,
                    id: $0.rawValue,
                    displayName: $0.displayName,
                    binary: $0.rawValue,
                    installed: $0 == .shell
                )
            }
            : availableAgents

        for agent in source {
            let tag = agent.installed ? "已安装" : "未探测"
            agentPopup.addItem(withTitle: "\(agent.displayName) (\(tag))")
            agentPopup.lastItem?.representedObject = agent
            agentPopup.lastItem?.toolTip = agent.resolvedPath ?? agent.binary
        }

        if let prevSelectedId,
           let matched = agentPopup.itemArray.first(where: {
               ($0.representedObject as? AvailableAgentInfo)?.id == prevSelectedId
           })
        {
            agentPopup.select(matched)
        }
    }

    func updateQueueCount(_ count: Int, sessionId: String) {
        guard currentSessionId == sessionId else { return }
        currentQueueCount = max(0, count)
        refreshSteeringBarAppearance()
    }

    func reloadPopoverQueueIfOpen(for sessionId: String, preloaded: [QueuedPromptItem]? = nil) async {
        guard let popover = activeQueuePopover, popover.isShown,
              activeQueuePopoverSessionId == sessionId,
              let popoverVC = activeQueuePopoverVC
        else { return }
        if let preloaded {
            popoverVC.reload(items: preloaded)
            return
        }
        if let items = try? await onFetchQueueRequested?(sessionId) {
            popoverVC.reload(items: items)
        }
    }

    private func refreshSteeringBarAppearance() {
        let hasSession = currentSessionId != nil
        steeringInputField.isEnabled = hasSession
        steeringSendButton.isEnabled = hasSession
        steeringQueueButton.isEnabled = hasSession
        steeringQueueButton.title = "队列 (\(currentQueueCount))"
        steeringQueueButton.contentTintColor = currentQueueCount > 0 ? .systemTeal : .labelColor
    }

    func attachWebBridgeController(_ controller: WebBridgeController) {
        self.webBridgeController = controller
        addChild(controller)
        applyModeLayout()
    }

    func setDisplayMode(_ mode: WorkspaceDisplayMode) {
        currentMode = mode
        modeSegmented.selectedSegment = mode.rawValue
        applyModeLayout()
    }

    func showTerminalSurface(_ surface: (any TerminalSurfaceView)?) {
        if let prev = activeSurface, prev.view.superview != nil {
            prev.view.removeFromSuperview()
        }
        activeSurface = surface
        attachActiveTerminalView()
    }

    func focusTerminal() {
        activeSurface?.focusTerminal()
    }

    func updateSelectedBundle(_ bundle: WorktreeBundle) {
        titleLabel.stringValue = "\(bundle.worktree.name)  ·  \(bundle.worktree.branch)"
        let session = bundle.primarySession
        let rssBytes = bundle.metrics?.totalRssBytes ?? session?.lastRssBytes ?? 0
        let stateText = session?.state.displayName ?? "无活动会话"
        let agentText = session?.agentKind.displayName ?? "未分配"
        let costSegment = bundle.cost.flatMap { cost in
            (cost.estimatedCostUsd > 0 || cost.inputTokens > 0 || cost.outputTokens > 0)
                ? "  |  费用 \(formatCostUsd(cost.estimatedCostUsd))"
                : nil
        } ?? ""
        metaLabel.stringValue = "WORKTREE_PORT :\(bundle.worktree.allocatedPort)  |  \(agentText) (\(stateText))  |  RSS \(formatBytesMB(rssBytes))\(costSegment)"

        currentSessionId = session?.id
        currentQueueCount = bundle.queuedPromptsCount ?? 0
        refreshSteeringBarAppearance()

        if let session {
            suspendToggleButton.isHidden = false
            suspendToggleButton.title = session.state == .suspended ? "唤醒会话" : "软休眠"
        } else {
            suspendToggleButton.isHidden = true
        }
    }

    func updateDaemonConnectionBanner(state: UdsConnectionState) {
        switch state {
        case .connected:
            daemonBanner.isHidden = true
            daemonBanner.constraints.first { $0.firstAttribute == .height }?.isActive = false
        case .connecting:
            daemonBanner.isHidden = false
            daemonBannerLabel.stringValue = "正在连接 keel-daemon（UDS）..."
            retryButton.isHidden = true
        case .reconnecting(let attempt, let reason):
            daemonBanner.isHidden = false
            daemonBannerLabel.stringValue = "未连接到 keel-daemon（第 \(attempt) 次重连中）：\(reason)"
            retryButton.isHidden = false
        case .disconnected:
            daemonBanner.isHidden = false
            daemonBannerLabel.stringValue = "与 keel-daemon 断开连接，请确认守护进程可用或点击重试。"
            retryButton.isHidden = false
        }
    }

    private func applyModeLayout() {
        contentHost.subviews.forEach { $0.removeFromSuperview() }
        terminalContainer.subviews.forEach { $0.removeFromSuperview() }
        webContainer.subviews.forEach { $0.removeFromSuperview() }
        splitLeftPane.subviews.forEach { $0.removeFromSuperview() }
        splitRightPane.subviews.forEach { $0.removeFromSuperview() }

        switch currentMode {
        case .terminal:
            pin(terminalContainer, inside: contentHost)
            attachActiveTerminalView(into: terminalContainer)

        case .web:
            pin(webContainer, inside: contentHost)
            if let webView = webBridgeController?.view {
                pin(webView, inside: webContainer)
            }

        case .split:
            pin(splitView, inside: contentHost)
            attachActiveTerminalView(into: splitLeftPane)
            if let webView = webBridgeController?.view {
                pin(webView, inside: splitRightPane)
            }
            if splitView.bounds.width > 100 {
                splitView.setPosition(splitView.bounds.width * 0.5, ofDividerAt: 0)
            }
        }
    }

    private func attachActiveTerminalView(into targetHost: NSView? = nil) {
        let host: NSView
        if let targetHost {
            host = targetHost
        } else {
            switch currentMode {
            case .terminal: host = terminalContainer
            case .split: host = splitLeftPane
            case .web: return
            }
        }
        host.subviews.forEach { $0.removeFromSuperview() }
        pin(terminalPaneWrapper, inside: host)

        terminalSurfaceSlot.subviews.forEach { $0.removeFromSuperview() }
        if let surface = activeSurface {
            pin(surface.view, inside: terminalSurfaceSlot)
            surface.layoutTerminal()
        } else {
            pin(emptyTerminalPlaceholder, inside: terminalSurfaceSlot)
        }
    }

    private func pin(_ child: NSView, inside parent: NSView) {
        child.translatesAutoresizingMaskIntoConstraints = false
        parent.addSubview(child)
        NSLayoutConstraint.activate([
            child.leadingAnchor.constraint(equalTo: parent.leadingAnchor),
            child.trailingAnchor.constraint(equalTo: parent.trailingAnchor),
            child.topAnchor.constraint(equalTo: parent.topAnchor),
            child.bottomAnchor.constraint(equalTo: parent.bottomAnchor),
        ])
    }

    @objc private func handleModeChanged() {
        guard let mode = WorkspaceDisplayMode(rawValue: modeSegmented.selectedSegment) else { return }
        currentMode = mode
        applyModeLayout()
    }

    @objc private func handleRetryClick() {
        onRetryConnect?()
    }

    @objc private func handleSuspendToggle() {
        onToggleSuspendRequested?()
    }

    @objc private func handleLaunchAgentClick() {
        let prompt = quickPromptField.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
        let promptOpt = prompt.isEmpty ? nil : prompt
        if let agent = agentPopup.selectedItem?.representedObject as? AvailableAgentInfo {
            if let onSpawnAvailableRequested {
                onSpawnAvailableRequested(agent, promptOpt)
            } else {
                onSpawnRequested?(agent.kind, promptOpt)
            }
            return
        }
        let raw = (agentPopup.selectedItem?.representedObject as? String) ?? AgentKind.claude.rawValue
        let kind = AgentKind(rawValue: raw) ?? .claude
        onSpawnRequested?(kind, promptOpt)
    }

    @objc private func handleSteeringSubmit() {
        guard let sessionId = currentSessionId else { return }
        let text = steeringInputField.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else { return }
        steeringInputField.stringValue = ""
        onQueuePromptRequested?(sessionId, text)
    }

    @objc private func handleShowQueuePopover() {
        guard let sessionId = currentSessionId else { return }
        activeQueuePopover?.close()

        Task { @MainActor [weak self] in
            guard let self else { return }
            let items = (try? await self.onFetchQueueRequested?(sessionId)) ?? []
            self.updateQueueCount(items.count, sessionId: sessionId)

            let vc = SteeringQueuePopoverViewController(sessionId: sessionId, items: items)
            vc.onPromote = { [weak self] itemId in
                Task { @MainActor [weak self] in
                    await self?.onPromoteQueuedPrompt?(itemId, sessionId)
                }
            }
            vc.onRemove = { [weak self] itemId in
                Task { @MainActor [weak self] in
                    await self?.onRemoveQueuedPrompt?(itemId, sessionId)
                }
            }
            vc.onClear = { [weak self] in
                Task { @MainActor [weak self] in
                    await self?.onClearQueueRequested?(sessionId)
                }
            }

            let popover = NSPopover()
            popover.behavior = .transient
            popover.animates = true
            popover.contentViewController = vc
            popover.show(relativeTo: self.steeringQueueButton.bounds, of: self.steeringQueueButton, preferredEdge: .maxY)

            self.activeQueuePopover = popover
            self.activeQueuePopoverVC = vc
            self.activeQueuePopoverSessionId = sessionId
        }
    }
}
