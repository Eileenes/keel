// Keel 主工作区左右分栏控制器
// 左侧：原生 NSOutlineView 侧边栏（仓库、Worktree、进程树 RSS、0 端口绿盾与重复 MCP 胶囊）
// 右侧：支持「原生终端」「Web 审阅/看板/赛马」「左右双屏 终端+Diff」三种模式一键切换

import AppKit
import Foundation
import KeelCore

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

    // 业务状态缓存
    private var repos: [Repo] = []
    private var bundles: [WorktreeBundle] = []
    private var conflictReports: [ConflictRadarReport] = []
    private var selectedWorktreeId: String?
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
        notificationService.requestAuthorizationIfNeeded()
        startUdsAndBootstrap()
    }

    // MARK: - 对外菜单/快捷键操作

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
        sidebarVC.onRefreshRequested = { [weak self] in
            Task { @MainActor [weak self] in
                await self?.refreshAllFromDaemon()
            }
        }
        sidebarVC.onJumpNextAttention = { [weak self] in
            self?.jumpToNextAttention()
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
                }
            }
        }
    }

    private func refreshAllFromDaemon() async {
        do {
            async let reposTask = udsClient.listRepos()
            async let bundlesTask = udsClient.listWorktrees()
            async let summaryTask = udsClient.memorySummary()
            async let radarTask = udsClient.conflictRadar()

            let fetchedRepos = try await reposTask
            let fetchedBundles = try await bundlesTask
            self.repos = fetchedRepos
            self.bundles = fetchedBundles
            sidebarVC.updateData(repos: fetchedRepos, bundles: fetchedBundles)
            updateAttentionIndicators()

            if !hasSeededNotificationStates {
                hasSeededNotificationStates = true
                notificationService.seedInitialStates(bundles: fetchedBundles)
            } else {
                notificationService.handleBundlesRefreshed(fetchedBundles)
            }

            if let summary = try? await summaryTask {
                sidebarVC.updateMemorySummary(summary)
            }
            if let reports = try? await radarTask {
                self.conflictReports = reports
                sidebarVC.updateConflictReports(reports)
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
                            dirtyFilesCount: old.dirtyFilesCount,
                            openAnnotationsCount: old.openAnnotationsCount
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
                        dirtyFilesCount: old.dirtyFilesCount,
                        openAnnotationsCount: old.openAnnotationsCount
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
                        dirtyFilesCount: old.dirtyFilesCount,
                        openAnnotationsCount: old.openAnnotationsCount
                    )
                    sidebarVC.updateData(repos: repos, bundles: bundles)
                }
                updateAttentionIndicators()
            }

        default:
            break
        }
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

    private func spawnAgent(worktreeId: String, kind: AgentKind, prompt: String?) {
        Task { @MainActor [weak self] in
            guard let self else { return }
            do {
                _ = try await self.udsClient.spawnSession(worktreeId: worktreeId, agentKind: kind, prompt: prompt)
                await self.refreshAllFromDaemon()
                self.sidebarVC.selectWorktree(id: worktreeId)
                if let bundle = self.bundles.first(where: { $0.worktree.id == worktreeId }) {
                    self.selectAndAttachWorktree(bundle)
                }
            } catch {
                self.presentErrorAlert(title: "启动 \(kind.displayName) 失败", error: error)
            }
        }
    }

    private func promptStartRace(repo: Repo, initialBundle: WorktreeBundle?) {
        let alert = NSAlert()
        alert.messageText = "发起多模型赛马对比（\(repo.name)）"
        alert.informativeText = "Keel 将并行创建隔离 Worktree 分支并下发同一 Prompt，完成后自动运行验收门禁。"
        alert.addButton(withTitle: "开始赛马")
        alert.addButton(withTitle: "取消")

        let stack = NSStackView()
        stack.orientation = .vertical
        stack.spacing = 8
        stack.frame = NSRect(x: 0, y: 0, width: 380, height: 112)

        let promptField = NSTextField(frame: NSRect(x: 0, y: 0, width: 380, height: 24))
        promptField.placeholderString = "统一任务 Prompt（必填）"
        let baseField = NSTextField(frame: NSRect(x: 0, y: 0, width: 380, height: 24))
        baseField.stringValue = initialBundle?.worktree.branch ?? repo.defaultBranch
        baseField.placeholderString = "基准引用（如 main）"
        let verifyField = NSTextField(frame: NSRect(x: 0, y: 0, width: 380, height: 24))
        verifyField.placeholderString = "自动验收命令（可选，例如 cargo test）"

        let claudeCheck = NSButton(checkboxWithTitle: "Claude Code", target: nil, action: nil)
        claudeCheck.state = .on
        let codexCheck = NSButton(checkboxWithTitle: "Codex", target: nil, action: nil)
        codexCheck.state = .on
        let acpCheck = NSButton(checkboxWithTitle: "ACP Agent", target: nil, action: nil)

        let checkRow = NSStackView(views: [claudeCheck, codexCheck, acpCheck])
        checkRow.orientation = .horizontal
        checkRow.spacing = 12

        stack.addArrangedSubview(promptField)
        stack.addArrangedSubview(baseField)
        stack.addArrangedSubview(verifyField)
        stack.addArrangedSubview(checkRow)
        alert.accessoryView = stack

        guard let window = view.window else { return }
        alert.beginSheetModal(for: window) { [weak self] response in
            guard response == .alertFirstButtonReturn else { return }
            let promptText = promptField.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !promptText.isEmpty else { return }
            let baseRef = baseField.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
            let verifyCmd = verifyField.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)

            var agents: [JSONValue] = []
            if claudeCheck.state == .on { agents.append(.string(AgentKind.claude.rawValue)) }
            if codexCheck.state == .on { agents.append(.string(AgentKind.codex.rawValue)) }
            if acpCheck.state == .on { agents.append(.string(AgentKind.acp.rawValue)) }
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
    private let webContainer = NSView()
    private let splitView = NSSplitView()
    private let splitLeftPane = NSView()
    private let splitRightPane = NSView()

    // 未启动会话时的快捷引导面板
    private let emptyTerminalPlaceholder = NSView()
    private let agentPopup = NSPopUpButton()
    private let quickPromptField = NSTextField()
    private let launchAgentButton = NSButton(title: "启动 Agent 会话", target: nil, action: nil)

    private var activeSurface: (any TerminalSurfaceView)?
    private weak var webBridgeController: WebBridgeController?
    private(set) var currentMode: WorkspaceDisplayMode = .terminal

    var onRetryConnect: (() -> Void)?
    var onSpawnRequested: ((AgentKind, String?) -> Void)?
    var onToggleSuspendRequested: (() -> Void)?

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
        webContainer.translatesAutoresizingMaskIntoConstraints = false
        splitView.translatesAutoresizingMaskIntoConstraints = false
        splitView.isVertical = true
        splitView.dividerStyle = .thin
        splitLeftPane.translatesAutoresizingMaskIntoConstraints = false
        splitRightPane.translatesAutoresizingMaskIntoConstraints = false
        splitView.addArrangedSubview(splitLeftPane)
        splitView.addArrangedSubview(splitRightPane)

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
        for kind in AgentKind.allCases {
            agentPopup.addItem(withTitle: kind.displayName)
            agentPopup.lastItem?.representedObject = kind.rawValue
        }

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
            agentPopup.widthAnchor.constraint(equalToConstant: 140),

            quickPromptField.leadingAnchor.constraint(equalTo: agentPopup.trailingAnchor, constant: 10),
            quickPromptField.trailingAnchor.constraint(equalTo: hintTitle.trailingAnchor),
            quickPromptField.centerYAnchor.constraint(equalTo: agentPopup.centerYAnchor),

            launchAgentButton.trailingAnchor.constraint(equalTo: hintTitle.trailingAnchor),
            launchAgentButton.topAnchor.constraint(equalTo: quickPromptField.bottomAnchor, constant: 16),
            launchAgentButton.bottomAnchor.constraint(equalTo: card.bottomAnchor, constant: -20),
        ])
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
        metaLabel.stringValue = "WORKTREE_PORT :\(bundle.worktree.allocatedPort)  |  \(agentText) (\(stateText))  |  RSS \(formatBytesMB(rssBytes))"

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

        if let surface = activeSurface {
            pin(surface.view, inside: host)
            surface.layoutTerminal()
        } else {
            pin(emptyTerminalPlaceholder, inside: host)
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
        let raw = (agentPopup.selectedItem?.representedObject as? String) ?? AgentKind.claude.rawValue
        let kind = AgentKind(rawValue: raw) ?? .claude
        let prompt = quickPromptField.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
        onSpawnRequested?(kind, prompt.isEmpty ? nil : prompt)
    }
}
