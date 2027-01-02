// Keel macOS 原生混合桌面壳 AppDelegate
// 严格遵守“关窗保活”原则：主窗口关闭或 KeelApp 退出时，绝对不会终止后台 keel-daemon。

import AppKit
import Foundation
import KeelCore

@MainActor
public final class AppDelegate: NSObject, NSApplicationDelegate {
    private let udsClient = UdsClient()
    private let sshTunnelManager = SshTunnelManager()
    private let globalHotKeyManager = GlobalHotKeyManager()
    private var mainWindow: NSWindow?
    private var splitViewController: MainSplitViewController?

    public func applicationDidFinishLaunching(_ notification: Notification) {
        NSApp.applicationIconImage = KeelBrandIcon.appIconImage(size: 512)
        buildMainMenu()
        createAndShowMainWindow()
        globalHotKeyManager.register { [weak self] in
            self?.menuToggleFloatingBar()
        }
    }

    public func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
        // 允许关闭主窗口后保持 App 常驻 Dock，也可重新点击 Dock 图标秒级重开并 attach 后台会话
        false
    }

    public func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows flag: Bool) -> Bool {
        if !flag {
            createAndShowMainWindow()
        } else {
            mainWindow?.makeKeyAndOrderFront(nil)
        }
        return true
    }

    public func applicationWillTerminate(_ notification: Notification) {
        // 注意：此处仅断开客户端自身的 UDS 连接与 SSH 隧道，绝不杀死本机后台 keel-daemon！
        globalHotKeyManager.unregister()
        splitViewController?.stopDiveMonitoring()
        sshTunnelManager.stopTunnel()
        Task {
            await udsClient.disconnect(disableAutoReconnect: true)
        }
    }

    private func createAndShowMainWindow() {
        if let existing = mainWindow {
            existing.makeKeyAndOrderFront(nil)
            NSApp.activate(ignoringOtherApps: true)
            return
        }

        let splitVC = MainSplitViewController(udsClient: udsClient, sshTunnelManager: sshTunnelManager)
        self.splitViewController = splitVC

        let window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 1360, height: 840),
            styleMask: [.titled, .closable, .miniaturizable, .resizable],
            backing: .buffered,
            defer: false
        )
        window.title = "Keel"
        window.appearance = NSAppearance(named: .darkAqua)
        window.titlebarAppearsTransparent = true
        window.backgroundColor = NSColor(srgbRed: 0.059, green: 0.071, blue: 0.098, alpha: 1.0)
        window.minSize = NSSize(width: 960, height: 600)
        window.isReleasedWhenClosed = false
        window.center()
        window.contentViewController = splitVC
        window.makeKeyAndOrderFront(nil)

        self.mainWindow = window
        NSApp.activate(ignoringOtherApps: true)
    }

    private func buildMainMenu() {
        let mainMenu = NSMenu()

        // Keel 应用菜单
        let appMenuItem = NSMenuItem()
        mainMenu.addItem(appMenuItem)
        let appMenu = NSMenu(title: "Keel")
        appMenu.addItem(NSMenuItem(title: "关于 Keel", action: #selector(showAboutDialog), keyEquivalent: ""))
        appMenu.addItem(.separator())
        appMenu.addItem(NSMenuItem(title: "隐藏 Keel", action: #selector(NSApplication.hide(_:)), keyEquivalent: "h"))
        appMenu.addItem(.separator())
        appMenu.addItem(NSMenuItem(title: "退出 Keel（保留后台 Daemon）", action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q"))
        appMenuItem.submenu = appMenu

        // 文件菜单
        let fileMenuItem = NSMenuItem()
        mainMenu.addItem(fileMenuItem)
        let fileMenu = NSMenu(title: "文件")
        fileMenu.addItem(NSMenuItem(title: "添加 Git 仓库...", action: #selector(menuAddRepo), keyEquivalent: "o"))
        fileMenu.addItem(NSMenuItem(title: "新建 Worktree...", action: #selector(menuCreateWorktree), keyEquivalent: "n"))
        fileMenu.addItem(.separator())
        fileMenu.addItem(NSMenuItem(title: "关闭窗口（后台保活）", action: #selector(NSWindow.performClose(_:)), keyEquivalent: "w"))
        fileMenuItem.submenu = fileMenu

        // 编辑菜单（保障粘贴/复制/全选在终端与 WebView 中正常工作）
        let editMenuItem = NSMenuItem()
        mainMenu.addItem(editMenuItem)
        let editMenu = NSMenu(title: "编辑")
        editMenu.addItem(NSMenuItem(title: "剪切", action: #selector(NSText.cut(_:)), keyEquivalent: "x"))
        editMenu.addItem(NSMenuItem(title: "复制", action: #selector(NSText.copy(_:)), keyEquivalent: "c"))
        editMenu.addItem(NSMenuItem(title: "粘贴", action: #selector(NSText.paste(_:)), keyEquivalent: "v"))
        editMenu.addItem(NSMenuItem(title: "全选", action: #selector(NSText.selectAll(_:)), keyEquivalent: "a"))
        editMenuItem.submenu = editMenu

        // 视图菜单
        let viewMenuItem = NSMenuItem()
        mainMenu.addItem(viewMenuItem)
        let viewMenu = NSMenu(title: "视图")
        viewMenu.addItem(NSMenuItem(title: "打开命令面板...", action: #selector(menuOpenCommandPalette), keyEquivalent: "k"))
        viewMenu.addItem(NSMenuItem(title: "跳到下一个待处理 Agent", action: #selector(menuJumpNextAttention), keyEquivalent: "j"))
        viewMenu.addItem(.separator())
        viewMenu.addItem(NSMenuItem(title: "原生终端模式", action: #selector(menuSwitchTerminalMode), keyEquivalent: "1"))
        viewMenu.addItem(NSMenuItem(title: "Web 审阅 / 看板 / 赛马", action: #selector(menuSwitchWebMode), keyEquivalent: "2"))
        viewMenu.addItem(NSMenuItem(title: "左右双屏（终端 + Diff）", action: #selector(menuSwitchSplitMode), keyEquivalent: "3"))
        viewMenuItem.submenu = viewMenu

        // 终端菜单
        let termMenuItem = NSMenuItem()
        mainMenu.addItem(termMenuItem)
        let termMenu = NSMenu(title: "终端")
        termMenu.addItem(NSMenuItem(title: "聚焦当前终端", action: #selector(menuFocusTerminal), keyEquivalent: "t"))
        let suspendAllItem = NSMenuItem(title: "一键安全休眠所有空闲 Agent", action: #selector(menuSuspendAllIdle), keyEquivalent: "S")
        suspendAllItem.keyEquivalentModifierMask = [.command, .shift]
        termMenu.addItem(suspendAllItem)
        termMenuItem.submenu = termMenu

        // Personal Agent 与 KeelDive 菜单
        let agentMenuItem = NSMenuItem()
        mainMenu.addItem(agentMenuItem)
        let agentMenu = NSMenu(title: "助手")
        let floatingBarItem = NSMenuItem(
            title: "唤起 Personal Agent 浮动栏",
            action: #selector(menuToggleFloatingBar),
            keyEquivalent: "L"
        )
        floatingBarItem.keyEquivalentModifierMask = [.command, .shift]
        agentMenu.addItem(floatingBarItem)
        agentMenu.addItem(.separator())
        agentMenu.addItem(
            NSMenuItem(
                title: "紧急中止桌面接管 (KeelDive)",
                action: #selector(menuAbortDive),
                keyEquivalent: ""
            )
        )
        agentMenuItem.submenu = agentMenu

        // 远程主机菜单
        let remoteMenuItem = NSMenuItem()
        mainMenu.addItem(remoteMenuItem)
        let remoteMenu = NSMenu(title: "远程主机")
        let connectRemote = NSMenuItem(title: "配置 SSH 远程 Daemon 隧道...", action: #selector(menuOpenRemoteHost), keyEquivalent: "R")
        connectRemote.keyEquivalentModifierMask = [.command, .shift]
        remoteMenu.addItem(connectRemote)
        remoteMenuItem.submenu = remoteMenu

        // 窗口菜单
        let windowMenuItem = NSMenuItem()
        mainMenu.addItem(windowMenuItem)
        let windowMenu = NSMenu(title: "窗口")
        windowMenu.addItem(NSMenuItem(title: "最小化", action: #selector(NSWindow.performMiniaturize(_:)), keyEquivalent: "m"))
        windowMenu.addItem(NSMenuItem(title: "缩放", action: #selector(NSWindow.performZoom(_:)), keyEquivalent: ""))
        windowMenuItem.submenu = windowMenu

        NSApp.mainMenu = mainMenu
        NSApp.windowsMenu = windowMenu
    }

    @objc private func showAboutDialog() {
        let alert = NSAlert()
        alert.icon = KeelBrandIcon.appIconImage(size: 128)
        alert.messageText = "Keel macOS 原生混合桌面壳"
        let backend = TerminalBackendKind.current == .ghostty ? "Ghostty (libghostty-spm)" : "SwiftTerm"
        alert.informativeText = """
        • 终端引擎：\(backend)
        • 安全基线：AF_UNIX UDS + keel-ui://（0 监听端口）
        • Socket：\(KeelPaths.defaultSocketPath)
        • 守护进程：关窗独立保活
        """
        alert.runModal()
    }

    @objc private func menuAddRepo() {
        splitViewController?.promptAddRepo()
    }

    @objc private func menuCreateWorktree() {
        splitViewController?.promptCreateWorktreeForCurrentRepo()
    }

    @objc private func menuSwitchTerminalMode() {
        splitViewController?.switchDisplayMode(.terminal)
    }

    @objc private func menuSwitchWebMode() {
        splitViewController?.switchDisplayMode(.web)
    }

    @objc private func menuSwitchSplitMode() {
        splitViewController?.switchDisplayMode(.split)
    }

    @objc private func menuOpenCommandPalette() {
        splitViewController?.openCommandPalette()
    }

    @objc private func menuJumpNextAttention() {
        splitViewController?.jumpToNextAttention()
    }

    @objc private func menuSuspendAllIdle() {
        splitViewController?.suspendAllIdleSessions()
    }

    @objc private func menuFocusTerminal() {
        splitViewController?.focusActiveTerminal()
    }

    @objc private func menuOpenRemoteHost() {
        splitViewController?.openRemoteHostSheet()
    }

    @objc private func menuToggleFloatingBar() {
        if splitViewController == nil {
            createAndShowMainWindow()
        }
        splitViewController?.toggleGlobalFloatingBar()
    }

    @objc private func menuAbortDive() {
        splitViewController?.abortDiveTakeover()
    }
}
