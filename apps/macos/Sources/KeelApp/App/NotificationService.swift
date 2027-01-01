// Keel macOS Dock 角标与系统本地通知服务
// 关键安全防护：所有 UNUserNotificationCenter.current() 调用均须先校验处于 .app Bundle 环境，
// 防止从裸可执行文件或 `swift test` 进程调用时触发 NSException 崩溃。

import AppKit
import Foundation
import KeelCore
import UserNotifications

@MainActor
public final class NotificationService {
    /// 仅当宿主进程位于合法 `.app` Bundle 内时才可安全访问 `UNUserNotificationCenter`
    private static var isAppBundleEnvironment: Bool {
        Bundle.main.bundleURL.pathExtension == "app"
    }

    /// 记录每个会话/工作区上次已观察并通知过的状态，防止重复刷屏
    private var lastObservedStates: [String: AgentState] = [:]
    /// 记录已发送通知的时间戳（同 key+状态 在短窗口内去重）
    private var recentNotificationKeys: [String: Date] = [:]
    private var hasRequestedAuthorization = false

    public init() {}

    /// 更新 macOS Dock 图标角标数量（数量 <= 0 时清除角标）
    public func updateDockBadge(attentionCount: Int) {
        guard let app = NSApp else { return }
        app.dockTile.badgeLabel = attentionCount > 0 ? "\(attentionCount)" : nil
    }

    /// 在 `.app` 环境下请求系统通知权限；非 `.app` 环境安全跳过
    public func requestAuthorizationIfNeeded() {
        guard Self.isAppBundleEnvironment, !hasRequestedAuthorization else { return }
        hasRequestedAuthorization = true
        UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound, .badge]) { _, _ in
            // 授权结果由系统托管，拒绝时后续投递会静默忽略
        }
    }

    /// 初始化基线状态（首次加载守护进程数据时调用，避免对历史已完成的任务误发通知）
    public func seedInitialStates(bundles: [WorktreeBundle]) {
        for bundle in bundles {
            if let session = bundle.primarySession {
                lastObservedStates[session.id] = session.state
            }
        }
    }

    /// 全量刷新后增量检测状态首次进入待处理状态并按需触发后台系统通知
    public func handleBundlesRefreshed(_ bundles: [WorktreeBundle]) {
        for bundle in bundles {
            guard bundle.worktree.status == .active, let session = bundle.primarySession else { continue }
            notifyAgentStateTransitionIfNeeded(
                worktreeId: bundle.worktree.id,
                branchName: bundle.worktree.branch,
                sessionId: session.id,
                newState: session.state
            )
        }
    }

    /// 在 Agent 状态首次迁移至 `.waitingPermission` / `.done` / `.error` 且应用在后台时发送系统通知
    public func notifyAgentStateTransitionIfNeeded(
        worktreeId: String,
        branchName: String,
        sessionId: String,
        newState: AgentState
    ) {
        let previousState = lastObservedStates[sessionId]
        lastObservedStates[sessionId] = newState

        // 仅在状态首次进入关键节点时提醒（防止同状态重复推送）
        guard previousState != newState else { return }
        guard newState == .waitingPermission || newState == .done || newState == .error else { return }

        // 仅在应用处于非激活态（后台）时发送系统通知
        guard let app = NSApp, !app.isActive else { return }

        let dedupKey = "state:\(sessionId):\(newState.rawValue)"
        guard shouldDeliverNotification(forKey: dedupKey) else { return }

        let title: String
        let body: String
        switch newState {
        case .waitingPermission:
            title = "Keel · Agent 等待权限审批"
            body = "工作区 \(branchName) 请求执行工具，请点击切回审批。"
        case .done:
            title = "Keel · Agent 已完成任务"
            body = "工作区 \(branchName) 已完成当前任务，可审阅 Diff 变更。"
        case .error:
            title = "Keel · Agent 运行异常"
            body = "工作区 \(branchName) 的会话发生错误，请及时查看。"
        default:
            return
        }

        deliverSystemNotification(identifier: "keel-\(worktreeId)-\(newState.rawValue)", title: title, body: body)
    }

    /// 收到工具权限审批请求且应用在后台时发送通知
    public func notifyPermissionRequest(_ request: PermissionRequest, branchName: String?) {
        guard let app = NSApp, !app.isActive else { return }
        let dedupKey = "perm:\(request.requestId)"
        guard shouldDeliverNotification(forKey: dedupKey) else { return }

        let workspaceLabel = branchName ?? request.worktreeId
        let title = "Keel · 权限审批（\(workspaceLabel)）"
        let body = "\(request.toolName)：\(request.description)"
        deliverSystemNotification(identifier: "keel-perm-\(request.requestId)", title: title, body: body)
    }

    private func shouldDeliverNotification(forKey key: String) -> Bool {
        let now = Date()
        if let lastTime = recentNotificationKeys[key], now.timeIntervalSince(lastTime) < 15.0 {
            return false
        }
        recentNotificationKeys[key] = now

        // 控制去重字典规模，避免长时间运行累积过多过期条目
        if recentNotificationKeys.count > 256 {
            recentNotificationKeys = recentNotificationKeys.filter { now.timeIntervalSince($0.value) < 60.0 }
        }
        return true
    }

    private func deliverSystemNotification(identifier: String, title: String, body: String) {
        guard Self.isAppBundleEnvironment else {
            // 非 `.app` 环境下安全 no-op，避免 UNUserNotificationCenter.current() 抛 NSException
            return
        }
        requestAuthorizationIfNeeded()

        let content = UNMutableNotificationContent()
        content.title = title
        content.body = body
        content.sound = .default

        let request = UNNotificationRequest(identifier: identifier, content: content, trigger: nil)
        UNUserNotificationCenter.current().add(request) { _ in }
    }
}
