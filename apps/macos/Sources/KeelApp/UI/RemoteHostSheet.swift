// M4 远程 Linux 主机 SSH UDS 隧道配置弹窗
// 通过 SshTunnelManager 建立 `ssh -N -L <local_sock>:<remote_sock> <ssh_host>` 零端口隧道并切换 UdsClient。

import AppKit
import Foundation
import KeelCore

/// 远程主机配置弹窗控制器
@MainActor
public final class RemoteHostSheetController: NSViewController {
    private static let lastHostKey = "keel.remote.lastSshHost"
    private static let lastRemoteSocketKey = "keel.remote.lastSocketPath"

    private let currentTunnelState: SshTunnelState
    private let onConnectRemote: @MainActor (_ sshHost: String, _ remoteSocketPath: String) async throws -> Void
    private let onSwitchToLocal: @MainActor () async -> Void

    private let hostField = NSTextField()
    private let remoteSocketField = NSTextField()
    private let statusLabel = NSTextField(wrappingLabelWithString: "")
    private let spinner = NSProgressIndicator()
    private let connectButton = NSButton(title: "建立 SSH 隧道并连接", target: nil, action: nil)
    private let localButton = NSButton(title: "切回本机 Daemon", target: nil, action: nil)
    private let cancelButton = NSButton(title: "取消", target: nil, action: nil)

    public init(
        currentTunnelState: SshTunnelState,
        onConnectRemote: @escaping @MainActor (_ sshHost: String, _ remoteSocketPath: String) async throws -> Void,
        onSwitchToLocal: @escaping @MainActor () async -> Void
    ) {
        self.currentTunnelState = currentTunnelState
        self.onConnectRemote = onConnectRemote
        self.onSwitchToLocal = onSwitchToLocal
        super.init(nibName: nil, bundle: nil)
    }

    @available(*, unavailable)
    public required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    public override func loadView() {
        let root = NSView(frame: NSRect(x: 0, y: 0, width: 490, height: 270))

        let titleLabel = NSTextField(labelWithString: "连接远程 Linux keel-daemon（SSH UDS 隧道）")
        titleLabel.translatesAutoresizingMaskIntoConstraints = false
        titleLabel.font = NSFont.systemFont(ofSize: 15, weight: .semibold)

        let subtitleLabel = NSTextField(
            wrappingLabelWithString: "使用 ssh -N -o ExitOnForwardFailure=yes -L 转发远端 Unix Domain Socket，全程 0 监听端口。"
        )
        subtitleLabel.translatesAutoresizingMaskIntoConstraints = false
        subtitleLabel.font = NSFont.systemFont(ofSize: 12)
        subtitleLabel.textColor = .secondaryLabelColor

        let hostTitle = NSTextField(labelWithString: "SSH Host 别名:")
        hostTitle.translatesAutoresizingMaskIntoConstraints = false
        hostTitle.font = NSFont.systemFont(ofSize: 12.5, weight: .medium)

        hostField.translatesAutoresizingMaskIntoConstraints = false
        hostField.placeholderString = "例如 dev-linux 或 ubuntu@10.0.0.12"
        hostField.stringValue = UserDefaults.standard.string(forKey: Self.lastHostKey) ?? ""

        let sockTitle = NSTextField(labelWithString: "远端 Socket 路径:")
        sockTitle.translatesAutoresizingMaskIntoConstraints = false
        sockTitle.font = NSFont.systemFont(ofSize: 12.5, weight: .medium)

        remoteSocketField.translatesAutoresizingMaskIntoConstraints = false
        remoteSocketField.placeholderString = "~/.keel/keel.sock 或 /run/user/1000/keel.sock"
        remoteSocketField.stringValue = UserDefaults.standard.string(forKey: Self.lastRemoteSocketKey)
            ?? "/run/user/1000/keel.sock"

        spinner.translatesAutoresizingMaskIntoConstraints = false
        spinner.style = .spinning
        spinner.controlSize = .small
        spinner.isDisplayedWhenStopped = false

        statusLabel.translatesAutoresizingMaskIntoConstraints = false
        statusLabel.font = NSFont.systemFont(ofSize: 12)
        applyInitialStatusText()

        localButton.translatesAutoresizingMaskIntoConstraints = false
        localButton.target = self
        localButton.action = #selector(handleSwitchToLocal)
        if case .disconnected = currentTunnelState {
            localButton.isEnabled = false
        }

        cancelButton.translatesAutoresizingMaskIntoConstraints = false
        cancelButton.target = self
        cancelButton.action = #selector(handleCancel)
        cancelButton.keyEquivalent = "\u{1b}"

        connectButton.translatesAutoresizingMaskIntoConstraints = false
        connectButton.target = self
        connectButton.action = #selector(handleConnect)
        connectButton.bezelStyle = .rounded
        connectButton.keyEquivalent = "\r"

        root.addSubview(titleLabel)
        root.addSubview(subtitleLabel)
        root.addSubview(hostTitle)
        root.addSubview(hostField)
        root.addSubview(sockTitle)
        root.addSubview(remoteSocketField)
        root.addSubview(spinner)
        root.addSubview(statusLabel)
        root.addSubview(localButton)
        root.addSubview(cancelButton)
        root.addSubview(connectButton)

        NSLayoutConstraint.activate([
            titleLabel.leadingAnchor.constraint(equalTo: root.leadingAnchor, constant: 20),
            titleLabel.trailingAnchor.constraint(equalTo: root.trailingAnchor, constant: -20),
            titleLabel.topAnchor.constraint(equalTo: root.topAnchor, constant: 20),

            subtitleLabel.leadingAnchor.constraint(equalTo: titleLabel.leadingAnchor),
            subtitleLabel.trailingAnchor.constraint(equalTo: titleLabel.trailingAnchor),
            subtitleLabel.topAnchor.constraint(equalTo: titleLabel.bottomAnchor, constant: 6),

            hostTitle.leadingAnchor.constraint(equalTo: titleLabel.leadingAnchor),
            hostTitle.topAnchor.constraint(equalTo: subtitleLabel.bottomAnchor, constant: 18),
            hostTitle.widthAnchor.constraint(equalToConstant: 118),

            hostField.leadingAnchor.constraint(equalTo: hostTitle.trailingAnchor, constant: 8),
            hostField.trailingAnchor.constraint(equalTo: root.trailingAnchor, constant: -20),
            hostField.centerYAnchor.constraint(equalTo: hostTitle.centerYAnchor),

            sockTitle.leadingAnchor.constraint(equalTo: titleLabel.leadingAnchor),
            sockTitle.topAnchor.constraint(equalTo: hostTitle.bottomAnchor, constant: 16),
            sockTitle.widthAnchor.constraint(equalToConstant: 118),

            remoteSocketField.leadingAnchor.constraint(equalTo: sockTitle.trailingAnchor, constant: 8),
            remoteSocketField.trailingAnchor.constraint(equalTo: root.trailingAnchor, constant: -20),
            remoteSocketField.centerYAnchor.constraint(equalTo: sockTitle.centerYAnchor),

            spinner.leadingAnchor.constraint(equalTo: titleLabel.leadingAnchor),
            spinner.topAnchor.constraint(equalTo: sockTitle.bottomAnchor, constant: 18),

            statusLabel.leadingAnchor.constraint(equalTo: spinner.trailingAnchor, constant: 8),
            statusLabel.trailingAnchor.constraint(equalTo: root.trailingAnchor, constant: -20),
            statusLabel.centerYAnchor.constraint(equalTo: spinner.centerYAnchor),

            localButton.leadingAnchor.constraint(equalTo: root.leadingAnchor, constant: 20),
            localButton.bottomAnchor.constraint(equalTo: root.bottomAnchor, constant: -18),
            localButton.topAnchor.constraint(greaterThanOrEqualTo: statusLabel.bottomAnchor, constant: 16),

            connectButton.trailingAnchor.constraint(equalTo: root.trailingAnchor, constant: -20),
            connectButton.centerYAnchor.constraint(equalTo: localButton.centerYAnchor),

            cancelButton.trailingAnchor.constraint(equalTo: connectButton.leadingAnchor, constant: -10),
            cancelButton.centerYAnchor.constraint(equalTo: localButton.centerYAnchor),
        ])

        self.view = root
    }

    private func applyInitialStatusText() {
        switch currentTunnelState {
        case .disconnected:
            statusLabel.textColor = .secondaryLabelColor
            statusLabel.stringValue = "当前状态：本机 UDS 模式"
        case .connecting(let host):
            statusLabel.textColor = .systemOrange
            statusLabel.stringValue = "正在连接远程主机 \(host)..."
        case .connected(let host, let remote, _):
            statusLabel.textColor = .systemGreen
            statusLabel.stringValue = "已连接远程主机 \(host)（\(remote)）"
            hostField.stringValue = host
            remoteSocketField.stringValue = remote
        case .failed(let reason):
            statusLabel.textColor = .systemRed
            statusLabel.stringValue = "上次连接失败：\(reason)"
        }
    }

    @objc private func handleCancel() {
        closeSheet()
    }

    @objc private func handleSwitchToLocal() {
        setBusy(true, message: "正在切回本机 Daemon...", color: .secondaryLabelColor)
        Task { @MainActor [weak self] in
            guard let self else { return }
            await self.onSwitchToLocal()
            self.closeSheet()
        }
    }

    @objc private func handleConnect() {
        let host = hostField.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
        let remoteSock = remoteSocketField.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !host.isEmpty, !remoteSock.isEmpty else {
            statusLabel.textColor = .systemRed
            statusLabel.stringValue = "请填写 SSH Host 别名与远端 Socket 路径。"
            return
        }

        UserDefaults.standard.set(host, forKey: Self.lastHostKey)
        UserDefaults.standard.set(remoteSock, forKey: Self.lastRemoteSocketKey)

        setBusy(true, message: "正在建立 SSH UDS 隧道至 \(host)...", color: .secondaryLabelColor)
        Task { @MainActor [weak self] in
            guard let self else { return }
            do {
                try await self.onConnectRemote(host, remoteSock)
                self.closeSheet()
            } catch {
                self.setBusy(false, message: "隧道建立失败：\(error.localizedDescription)", color: .systemRed)
            }
        }
    }

    private func setBusy(_ busy: Bool, message: String, color: NSColor) {
        connectButton.isEnabled = !busy
        localButton.isEnabled = !busy
        hostField.isEnabled = !busy
        remoteSocketField.isEnabled = !busy
        statusLabel.textColor = color
        statusLabel.stringValue = message
        if busy {
            spinner.startAnimation(nil)
        } else {
            spinner.stopAnimation(nil)
        }
    }

    private func closeSheet() {
        if let sheetWindow = view.window, let parent = sheetWindow.sheetParent {
            parent.endSheet(sheetWindow)
        } else {
            dismiss(nil)
        }
    }
}
