<div align="center">

<img src="docs/assets/keel-logo.png" alt="Keel 龙骨 Logo" width="92" height="92" />

# Keel

**32 MB 整包、默认 0 端口的 macOS 原生多 AI 编程工作台与个人桌面总控管家**

*常驻 Rust 守护控制面 (~10.5 MiB) · 原生 120fps `libghostty` · 进程树真实内存与 USD 账单 · `SOUL/MEMORY` Personal Bot · Swift 6 `KeelDive` 桌面臂*

[![CI](https://github.com/Eileenes/keel/actions/workflows/ci.yml/badge.svg)](https://github.com/Eileenes/keel/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-zinc.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/Rust-1.88%2B-orange.svg)](Cargo.toml)
[![Swift](https://img.shields.io/badge/Swift-6.2%20%7C%20macOS%2014%2B-blue.svg)](apps/macos/Package.swift)
[![Zero Ports](https://img.shields.io/badge/%E9%BB%98%E8%AE%A4%E7%9B%91%E5%90%AC%E7%AB%AF%E5%8F%A3%E6%95%B0-0-brightgreen.svg)](#安全权限与隐私保护)

[English](README.md) | **简体中文**

</div>

<p align="center">
  <a href="https://github.com/Eileenes/keel/blob/main/docs/assets/keel-intro.mp4">
    <img src="docs/assets/keel-demo.gif" alt="Keel 24 秒产品介绍动态预览" width="100%" />
  </a>
</p>

<p align="center">
  <a href="https://github.com/Eileenes/keel/blob/main/docs/assets/keel-intro.mp4"><strong>▶ 观看完整 1080p 30fps 产品介绍视频（24 秒 · MP4）</strong></a>
  &nbsp;·&nbsp;
  <a href="#一键安装与快速上手">一键安装</a>
  &nbsp;·&nbsp;
  <a href="#为什么是-keel6-大核心差异化特色">6 大核心特色</a>
  &nbsp;·&nbsp;
  <a href="#全界面实拍图览">界面实拍</a>
</p>

---

## Keel 到底是什么？（30 秒看懂）

如果你每天都在用 **Claude Code**、**Codex**、**Gemini CLI**、**OpenCode** 或 **Aider** 写代码，一定遇过这些抓狂瞬间：同时开 4～6 个终端窗口后，分支互相踩文件、后台重复拉起一堆 MCP Server 吃掉五六个 G 内存、哪个 Agent 卡在权限确认根本看不过来，一不小心关掉窗口或者重启 App 现场全断。

**Keel 不是又一个云端 IDE，也不绑定任何一家 AI 订阅。** 它是一个跑在 macOS 上的**极轻原生桌面总控台**（整包仅 32 MB，后台 Rust 守护进程空载仅 ~10.5 MiB），把你本机已有的终端编程 Agent 统一管起来，再配上一个长在你桌面和手机里的个人 AI 管家：

1. **多 Agent 并行编程工作台**：秒级 APFS 克隆隔离 Git Worktree、120fps 原生 `libghostty` 终端（**关窗口不断任务**）、进程树真实内存与 Token 费用账单、带自动验收门禁的多 Agent 赛马、红笔行内 Diff 批注、零污染时光机快照、本地一键合入 `main` 与 PR/CI 失败回灌闭环。
2. **个人总控管家（Personal Bot）+ 原生桌面执行臂（`KeelDive`）**：在任意应用按 **`Option+Space`** 用苹果原生语音发号施令，或在外面用 **Telegram / 飞书** 手机遥控。它拥有持久化 `SOUL.md / MEMORY.md` 记忆，能通过 macOS 原生无障碍树（`#1..#N`）看懂前台屏幕，同时调度编码 Workers 与定时巡逻——**完全不依赖 OpenAI，且默认 0 监听端口**。

---

## 为什么是 Keel？（6 大核心差异化特色）

市面上已经有 Orca、Mira、Conductor 等 Electron 工作台，也有 cmux、tmux 等纯终端壳。**Keel 和它们的本质区别在哪里？**

### 1. 32 MB 原生极轻体积 + 关窗保活 + 远端 Linux 算力卸载
- **别人**：Electron 多代理工作台空载动辄吃掉 **1–2 GB+ 内存**、安装包 300–500 MB；纯本地外壳一旦关闭窗口或切机器就断线。
- **Keel**：真正的 C/S 分离架构。跨平台 Rust 守护进程 `keel-daemon`（空载 ~10.5 MiB）独立托管全部 PTY（`setsid`/PGID 隔离 + 2 MiB 环形回放缓冲）、Git 与 SQLite；`Keel.app` 整包仅 **32 MB**，关闭窗口后台 Agent 照常跑，重开瞬间无损回放；还支持一条 `ssh -N -L` 隧道把重型构建卸载到 64 GB 远端 Linux 主机，MacBook 本地依然 120fps 丝滑操控。

### 2. 真实进程树内存 × 重复 MCP 审计 × 实时 Token/USD 双账单
- **别人**：只给你看聊天流和终端，底下开了多少孤儿进程、重复拉了多少份 MCP Server、到底烧了多少钱全是黑盒。
- **Keel**：底层直接通过 macOS `libproc`（Linux `/proc`）遍历真实进程树，把内存清晰拆成 **Agent / MCP / DevServer**，自动算出跨分支重复 MCP 浪费的 MB 数；**安全软休眠**会自动避开正在监听端口的 Dev Server 防误杀；归档 Worktree 按 **PGID 彻底清场零孤儿进程**；同时零正则流式解析 Claude / Codex / Gemini / Aider 的实时 Token 与 USD 花费。

### 3. 自动验收赛马 + 跨分支冲突雷达 + 零污染时光机
- **别人**：不知道哪个模型写得更好只能盲猜；多个分支改到同一个文件直到合并才炸；Agent 改坏代码后只能手敲 `git stash` / `git reset` 弄脏提交史。
- **Keel**：同一个需求一键拉起多路 Agent 并行赛马并自动跑真实 **`verify_cmd` 验收门禁**（`cargo test` / `pnpm test`），在一体式三列矩阵里直接对比 **PASS/FAIL × 峰值内存 × 费用**，一键合入胜出者并清理淘汰分支；**冲突雷达**在合并前提前预警文件撞车；**零污染轮次快照**用隐藏 Git ref（`refs/keel/checkpoints/*`）备份含未跟踪文件的完整现场，随时双向时光倒流，**绝不污染 `git log` 和 `git stash list`**。

### 4. 双轨制、零 OpenAI 锁定的 Personal Bot（`SOUL.md` / `MEMORY.md`）
- **别人**：很多桌面管家强绑定 OpenAI 账号或 Whisper，或者把明文 API Key 写进明文配置文件。
- **Keel**：轨道一直接复用本机已登录 CLI（`claude` / `gemini` / `codex`），**无需额外 API Key**；轨道二自由接入 **Anthropic Claude**、**Google Gemini**、**本地 Ollama** 或自定义 HTTP 网关，配置里**只保存环境变量名**（如 `ANTHROPIC_API_KEY`），代码层直接拒绝任何明文密钥落盘。人格红线与长期记忆以人类可读的 `SOUL.md` / `MEMORY.md` 落盘，随时手改。

### 5. 全新 Swift 6 原生桌面臂 `KeelDive` + Apple 语音 + 零内存 Chrome Design Mode
- **别人**：终端 Agent 离开命令行就“失明”；想拾取网页样式只能往 App 里再塞一个吃 500 MB 内存的内嵌浏览器。
- **Keel**：独立编写的 Swift 6 **`KeelDive`** 引擎（零 OpenAI / OpenDive 依赖），通过 `AXUIElement` 提取带编号的 **Set-of-Mark（`#1..#N`）** 交互树，在 `ScreenCaptureKit` 底层自动黑名单屏蔽 1Password / 钥匙串 / Apple Passwords / Bitwarden，默认开启透明层 **Dry-Run 安全预演**，按 **`Esc` 或移动鼠标立刻物理夺权急停**。全局 `Option+Space` 使用苹果原生 `SFSpeechRecognizer` 语音输入；网页视觉修改通过零常驻内存的 **Chrome MV3 扩展**直接从你日常 Chrome 拾取 DOM 选择器 + 样式 + 截图。

### 6. 默认 0 监听端口安全铁律 + 0 全局配置侵入
- **别人**：在 `localhost` 开一堆未鉴权 HTTP/WS 端口，或者直接改写你的 `~/.claude` 全局配置。
- **Keel**：**默认 0 监听 TCP/UDP 端口**——本地全部走 `0o600` AF_UNIX 套接字 + `keel-ui://` 离线协议，手机 Telegram 走**出站长轮询 + 严格 `allowed_chat_ids` 白名单**，零入站暴露；所有 Claude Hooks 写在临时目录 `/tmp/keel-hooks-*` 退出即删，**绝不碰 `~/.claude` 一个字节**。

### 实测指标与客观对比

| 实测指标（Apple Silicon · Release） | **Keel** | 典型 Electron 工作台 |
| :--- | :---: | :---: |
| **`keel-daemon` 空载物理内存 (RSS)** | **~10.5 MiB**（二进制仅 12 MB） | 800 MB – 2 GB+ |
| **完整 `Keel.app` 应用包体积** | **32 MB**（App + Daemon + CLI + Web UI + Ghostty） | 300 – 500 MB+ |
| **默认监听 TCP/UDP 端口数** | **0**（`0o600` AF_UNIX + `keel-ui://`） | 1+ 本地端口 |
| **全局配置侵入（`~/.claude`）** | **0 文件改动** | 改写用户全局配置 |
| **关闭主窗口 / 重开恢复** | **后台 Agent 不断** + 2 MiB 静默秒回放 | 易中断或需手配 tmux |

| 能力维度 | Electron ADE（Orca / Mira / Conductor） | 原生 Ghostty 壳（cmux / Zentty） | Rust TUI（Herdr） | **Keel** |
| :--- | :---: | :---: | :---: | :---: |
| 120fps `libghostty` 纯流式终端 | 否（`xterm.js`） | 是 | 仅 TUI | **是** |
| 关窗后台保活 + 远端 Linux 卸载 | 部分 | 绑定本机 | 是 | **是（Rust Daemon + SSH UDS）** |
| 进程树真实 RSS + 重复 MCP + USD 账单 | 否 | 否 | 否 | **是** |
| 自动验收赛马 + 冲突雷达 + 零污染快照 | 部分 | 否 | 否 | **是** |
| 红笔行内 Diff + 本地合并 / PR + CI 回灌 | 是 | 部分 | 否 | **是** |
| 零 OpenAI 锁定 Personal Bot + 0 端口手机控 | 部分 | 否 | 否 | **是** |
| 原生桌面臂 `KeelDive` + 零内存 Design Mode | 内嵌 Chromium | 内嵌 WebView | 否 | **是** |
| 默认监听 TCP/UDP 端口数 | 1+ | 不一 | 0 | **0** |
| *客观取舍：桌面 GUI 覆盖平台* | Mac / Win / Linux | 仅 macOS | 全平台（TUI） | **macOS 14+ 原生 GUI · Linux 无头 Daemon/CLI** |

---

## 全界面实拍图览

全站采用统一纯中性炭黑极简桌面设计语言（对标 Orca / Mira 视觉克制度）：单行精简侧栏、默认分组列表工作区、`1px` 发丝线分割、高对比纯白主动作按钮，零多余标签噪音。

### 1. 极简工作区总览 — 分组列表、单行审批、一键建分支与 PGID 清场
支持直接点击 **`+ 新建 Worktree`** 创建隔离分支与 Agent，侧栏 `+` 一键注册仓库，顶部按需展开内存/成本/重复 MCP 账单与冲突雷达，每行可直达 Diff、终端、排队指令、安全同步、软休眠或 PGID 零孤儿归档。

<p align="center">
  <img src="docs/assets/01-workspace-kanban.png" alt="Keel 极简工作区总览：分组列表、单行审批、内存费用账单与新建 Worktree" width="100%" />
</p>

### 2. 红笔行内 Diff 审阅、零污染时光机与本地合并 / PR / CI 闭环
点击任意代码行（Shift 多选）留下锚定 `commit_hash` 的红笔批注并一键 **`打回 Agent`**；点击短 Hash 展开分支提交历史，顶部切换零污染轮次快照随时回滚，完工后直接 **`Commit` → `合并`**（本地合入 `main`，支持 `--squash`）或创建 **`PR`** 并将失败 CI 日志一键回灌修复。

<p align="center">
  <img src="docs/assets/02-redpen-diff-checkpoints.png" alt="Keel 红笔行内 Diff 审阅、时光机快照与一键 Commit/合并/PR/CI 闭环" width="100%" />
</p>

### 3. 带自动验收门禁的多 Agent 赛马评审台
一体式 `1px` 等分三列评审台，并排比对 Claude Code、Codex、ACP 或自定义 CLI 的门禁结果（PASS/FAIL）、耗时、峰值内存、代码改动量与真实 Token 费用，一键采纳优胜分支并自动归档清场。

<p align="center">
  <img src="docs/assets/03-race-scorecard.png" alt="Keel 多 Agent 赛马评审台：三列一体式门禁与资源费用对比" width="100%" />
</p>

### 4. Personal Agent — 对话优先总控台、双轨大脑与 `MEMORY.md` 编辑器
左侧无框单行工具调用摘要与一体式大圆角 Composer；右侧极简大脑引擎切换（Local CLI 免 Key / Claude / Gemini / Ollama，零 OpenAI 锁定）与大面积 `MEMORY.md` / `SOUL.md` 实时文档编辑器，支持一键收起检查器。

<p align="center">
  <img src="docs/assets/04-personal-agent-bot.png" alt="Keel Personal Agent 控制台：无框工具调用摘要、双轨大脑配置与长期记忆编辑器" width="100%" />
</p>

### 5. `KeelDive` 原生 macOS 桌面执行臂
实时展示 UDS 在线状态、辅助功能与录屏权限、隐私黑名单数、6 项完整 **Set-of-Mark（`#1..#6`）** 前台元素树、按需折叠的 Dry-Run 手动测试条、红色物理急停与完整审计流水。

<p align="center">
  <img src="docs/assets/05-keeldive-desktop-arm.png" alt="KeelDive 原生 macOS 桌面执行臂与 Set-of-Mark 屏幕元素树" width="100%" />
</p>

### 6. 零端口远程消息通道（Telegram 出站长轮询 & 飞书 HMAC-SHA256）
常态仅展示干净的已配置通道清单，点击右上角 **`+ 添加通道`** 按需展开表单；严格校验白名单 `allowed_chat_ids` 且仅存环境变量名，全程 **0 监听端口**。

<p align="center">
  <img src="docs/assets/06-remote-channels.png" alt="Keel 零端口远程通道：Telegram 出站长轮询与飞书 HMAC-SHA256" width="100%" />
</p>

---

## 一键安装与快速上手

**环境要求**：macOS 14+ 与 Xcode 26 / Swift 6.2+（编译 `Keel.app`）、Rust 1.88+、Node.js 22+ 与 pnpm 10+。*（Linux 远端机只需 Rust 1.88+ 即可编译运行无头 `keel-daemon` 与 `keel` CLI。）*

```bash
git clone https://github.com/Eileenes/keel.git
cd keel

# 一键编译 Release 产物、安装 /Applications/Keel.app 并将 keel CLI 软链到 ~/.local/bin
make install-app

# 启动 Keel
open /Applications/Keel.app
```

> **不想先编译原生客户端？10 秒在浏览器体验全部真实交互界面（Mock 演示模式）**：
> ```bash
> cd apps/web-ui && pnpm install && pnpm dev
> ```
> 浏览器打开即进入内置仿真引擎，**注册仓库、新建/归档 Worktree、红笔 Diff 与本地合并、多 Agent 赛马、Personal Bot 与 KeelDive** 均可直接点开实操。

> **切换终端渲染后端**：默认采用 `libghostty-spm`，如需使用内置 `SwiftTerm` 兜底后端：
> ```bash
> KEEL_TERMINAL_BACKEND=swiftterm /Applications/Keel.app/Contents/MacOS/KeelApp
> ```

---

## 日常核心用法

### 1. 多 Agent 并行写代码闭环
1. **注册仓库**：点击左侧「项目」旁的 **`+`**（`⌘O`），或执行 `keel repo add /path/to/repo`。
2. **创建隔离分支或发起赛马**：点击工作区右上 **`+ 新建 Worktree`**（`⌘N`），自动完成 APFS 秒级克隆依赖、独立复制 `.env`、分配 `WORKTREE_PORT` 并拉起选定 Agent；或切到 **赛马** → **`+ 发起赛马`** 让多个 Agent 同题竞技并自动跑测试门禁。
3. **不打断排队 & 紧急度跳转**：Agent 忙碌时用 **排队指令（Steering Queue）** 提前写好下一步；随时按 **`⌘J`** 跳到最需要你决策的会话。
4. **审阅、回滚与交付**：在 **Diff** 视图点行号打红笔批注 → **`打回 Agent`**（自动先打零污染快照）；随时回退历史轮次；验收通过后直接点 **`Commit` → `合并`** 本地合回 `main`，或点 **`PR` → `CI` → `回灌失败 CI`**。
5. **随时省内存**：点右上 **`休眠空闲`**（`⇧⌘S`）安全休眠空闲 Agent（自动保护活跃 Dev Server），或点行尾 **归档图标** 按 PGID 一键清场。

### 2. Personal Bot、全局语音与手机遥控
- **全局语音召唤**：在任意应用按 **`Option+Space`**（或 **`⇧⌘L`**），直接用苹果原生语音给管家下指令。
- **自由切换大脑（零 OpenAI 锁定）**：
  ```bash
  # 轨道一：免 API Key，直接复用本机已装 CLI
  keel bot config --provider local_cli --cli-agent claude

  # 轨道二：接入任意模型或本地 Ollama（只填环境变量名，绝不落盘明文 Key）
  export ANTHROPIC_API_KEY="sk-ant-..."
  keel bot config --provider anthropic --model claude-sonnet-4-5 --api-key-env ANTHROPIC_API_KEY

  export GEMINI_API_KEY="AIza..."
  keel bot config --provider gemini --model gemini-2.5-pro --api-key-env GEMINI_API_KEY

  keel bot config --provider ollama --api-base http://127.0.0.1:11434 --model qwen2.5:14b
  ```
- **零端口手机 Telegram 双向控制**：
  ```bash
  export KEEL_TG_TOKEN="123456:ABC-..."
  keel channel add my-tg --kind telegram --token-env KEEL_TG_TOKEN --chat-ids 10086001 --poll
  keel bot patrol create morning-audit \
    --prompt "扫描跨分支冲突、重复 MCP 内存浪费并汇报今日费用" \
    --interval 60 --notify
  ```
- **零常驻内存 Chrome Design Mode**：在 Chrome 打开 `chrome://extensions` 加载 `extensions/chrome-design-mode`，点 Keel 左下角 **`Design Mode`** 临时开启 32B 随机 Token 网关，点选页面元素发送上下文给 Agent，用完关闭瞬间回 **0 端口**。
- **卸载重型任务到远端 Linux 机**：在 Linux 机器执行 `bash scripts/install.sh` 启动 `keel-daemon`，在 Mac 上打开菜单 `远程主机 → 配置 SSH 远程 Daemon 隧道 (⇧⌘R)` 即可本地流畅操控。

---

## macOS 快捷键一览

| 快捷键 | 功能 |
| :--- | :--- |
| **`Option + Space`** / **`⇧⌘L`** | 全局唤起 Personal Agent 浮动栏（支持苹果原生语音输入） |
| **`⌘K`** | 打开全局模糊搜索命令面板 |
| **`⌘J`** | 跳转到下一个待处理 Agent（`等待审批 > 出错 > 完成 > 未解批注`） |
| **`⇧⌘S`** | 一键安全休眠全部空闲 Agent（自动保护活跃 Dev Server） |
| **`⌘1` / `⌘2` / `⌘3`** | 切换视图：原生终端 / Web 工作台 / 左右双屏（终端 + Diff） |
| **`⌘O` / `⌘N`** | 注册 Git 仓库 / 新建隔离 Worktree |
| **`⌘T`** | 聚焦当前原生终端 |
| **`⇧⌘R`** | 配置远端 Linux SSH UDS 隧道 |
| **`Esc`** | 紧急中止 `KeelDive` 桌面操控 / 关闭浮层 |

---

## 系统架构

```mermaid
flowchart TB
    User["开发者：键盘 · 苹果原生语音 (Option+Space) · Telegram · 飞书 · CLI"]

    subgraph macOS["KeelApp — macOS 原生混合壳 (Swift 6 / AppKit)"]
        FloatBar["GlobalFloatingBarPanel (Option+Space · SFSpeechRecognizer)"]
        Palette["CommandPalettePanel (Cmd+K) & TriageEngine (Cmd+J · Dock 角标)"]
        Sidebar["NSOutlineView 原生侧栏 (状态 · 真实 RSS · 费用 · MCP · 冲突预警)"]
        Terminal["TerminalSurfaceView (libghostty-spm InMemoryTerminalSession / SwiftTerm)"]
        WebView["单实例 WKWebView (工作区 · Diff · 赛马 · Personal Agent)"]
        Scheme["KeelSchemeHandler (keel-ui:// 零端口离线加载器)"]
        Dive["KeelDive 桌面执行臂 (AX Set-of-Mark · ScreenCaptureKit · CGEvent · Esc 急停)"]
        UdsCli["UdsClient (AF_UNIX 9B 二进制帧协议) & SshTunnelManager"]

        FloatBar --> UdsCli
        Palette --> UdsCli
        Sidebar --> UdsCli
        Terminal --> UdsCli
        WebView --> Scheme
        WebView --> UdsCli
        Dive <-->|"反向 UDS event.dive_command"| UdsCli
    end

    Chrome["Chrome MV3 Design Mode 扩展\n(零常驻内存 · 按需配对 WS)"]
    Phone["Telegram (出站长轮询)\n飞书 / 通用 Webhook"]

    User --> FloatBar
    User --> Phone
    UdsCli <-->|"0o600 AF_UNIX 本地套接字\n或 SSH -L 远端 Linux 隧道\nRPC(0x01) · PTY(0x02/0x03/0x04) · 心跳(0x05)"| UdsSrv

    subgraph Daemon["keel-daemon — 跨平台 Rust 常驻控制面 (~10.5 MiB RSS)"]
        UdsSrv["UDS 多路复用服务 (1 MiB 帧上限 · 慢消费背压)"]
        Bot["PersonalBotEngine (SOUL/MEMORY · 12 工具 · 双轨大脑)"]
        Patrol["PatrolScheduler & ChannelBridge (SHA-256/HMAC · 0 端口长轮询)"]
        DiveBridge["DiveBridge (UDS 桌面执行代理与审计库)"]
        PtyMgr["PTY Manager (portable-pty · setsid/PGID · 2 MiB 环形回放)"]
        ProcMon["Process Monitor (macOS libproc / Linux /proc · 重复 MCP 审计)"]
        Cost["CostTracker (零正则 ANSI 解析 · Token/USD 实时账单)"]
        WtEng["Worktree Engine (gix · APFS/reflink CoW · 冲突雷达 · 快照 · 合并/PR/CI)"]
        Tracker["三层状态机 (临时 Hooks · ACP · vt100/OSC · Steering Queue)"]
        Store["SQLite WAL 存储 (Worktrees · 批注 · 队列 · 快照 · 费用 · Bot)"]
        Race["Race Manager (并行拉起 · verify_cmd 门禁 · 胜出合并与清场)"]
        ExtGw["Extension Gateway (默认关闭 · 32B 随机配对 Token)"]

        UdsSrv --> Bot
        UdsSrv --> Patrol
        UdsSrv --> DiveBridge
        UdsSrv --> PtyMgr
        UdsSrv --> WtEng
        UdsSrv --> Tracker
        UdsSrv --> Store
        UdsSrv --> Race
        Bot --> WtEng
        Bot --> Race
        Bot --> DiveBridge
        Patrol --> Bot
        PtyMgr --> ProcMon
        PtyMgr --> Tracker
        Tracker --> Cost
    end

    Chrome -.->|"按需 127.0.0.1:0\n32B Token + Origin 校验"| ExtGw
    Phone <-->|"仅出站 HTTPS (0 监听端口)"| Patrol
```

---

## 安全、权限与隐私保护

| 安全边界 | 硬性保障 |
| :--- | :--- |
| **网络暴露面** | **默认 0 监听 TCP/UDP 端口**。本地走 `0o600` AF_UNIX；Web UI 走 `keel-ui://` 并拦截目录穿越与符号链接逃逸；Telegram 走纯出站长轮询。 |
| **按需 Design 网关** | 默认关闭（0 端口）。手动开启后仅绑 `127.0.0.1:0`，强制 32B 随机配对 Token 常量时间比对与 `Host`/`Origin` 校验，关闭即刻释放端口。 |
| **密钥与配置洁癖** | **0 文件改动 `~/.claude`**。所有 API Key、Bot Token、签名密钥仅存**环境变量名**，传入明文密钥直接拦截拒存。 |
| **Git 与文件护栏** | 代码层硬拦截裸 `git push --force`（仅允许 `--force-with-lease`）；`.env` 物理独立复制绝不软链；快照存隐藏 ref 归档即清。 |
| **`KeelDive` 系统权限** | CLI 与测试绝不弹权限框；`ScreenCaptureKit` 系统层自动剔除 1Password、钥匙串、Apple Passwords、Bitwarden；`Esc` 或鼠标移动瞬间物理夺权急停。 |

随时自检当前实例安全基线：

```bash
make check-security
keel security-check
```

---

## 命令行参考与 `.keel.toml`

<details>
<summary><strong>点击展开完整 <code>keel</code> CLI 命令列表</strong></summary>

```bash
# 守护进程与安全自检
keel daemon start | stop | status
keel security-check
keel memory
keel cost

# 仓库与隔离 Worktree
keel repo add <path> | ls | rm <repo_id>
keel wt create <repo_id> <name> [--agent claude|codex|gemini|opencode|aider|acp|shell|custom] [--base main]
keel wt ls | conflicts [repo_id] | sync <wt_id> [--strategy rebase|merge] | archive <wt_id>
keel attach <session_id>                  # 原始 TTY 附着（Ctrl+] 脱离）

# 多 Agent 赛马与 PR / CI 闭环
keel race create <repo_id> --prompt "..." --agents claude,codex --verify "cargo test"
keel race status [race_id] | verify <race_id> | pick <race_id> <winner_wt_id>
keel pr create <wt_id> [--title "..."] [--draft] | checks <wt_id> | fix-ci <wt_id>

# 排队指令、可用 Agent 与零污染快照
keel agents [--repo <repo_id>]
keel queue add <session_id> "<prompt>" [--now] | ls <session_id> | promote <id> | rm <id> | clear <session_id>
keel checkpoint create <wt_id> [--label "..."] | ls <wt_id> | diff <id> [--vs-working] | restore <id> | rm <id>

# Chrome Design Mode 网关（按需启停）
keel design status | on | off

# Personal Bot、定时巡逻、远程通道与 KeelDive
keel bot chat "<message>" | history [--limit 20] | soul | memory [--show | --append "<note>"]
keel bot config [--provider local_cli|anthropic|gemini|ollama|custom_http|deterministic] [--model ...] [--api-key-env ...]
keel bot patrol create <name> --prompt "..." [--interval 30] [--notify] | ls | run <id> | toggle <id> --enabled true|false | rm <id>
keel channel add <name> --kind telegram|feishu|generic_webhook [--token-env ...] [--webhook-env ...] [--secret-env ...] [--chat-ids ...] [--poll] | ls | test <id> | rm <id>
keel dive status | observe [--screenshot] | run --kind focus_app --app Safari [--execute] | abort | audit
```

</details>

<details>
<summary><strong>点击展开可选仓库级 <code>.keel.toml</code> 配置模板</strong></summary>

完整示例见 [`.keel.toml.example`](.keel.toml.example)：

```toml
[worktree]
base_dir = ".keel/worktrees"
auto_prune = false
cow_paths = ["node_modules"]          # macOS APFS clonefile / Linux reflink 克隆白名单
copy_files = [".env", ".env.local"]   # 物理独立复制（绝不软链）
dep_strategy = "auto"                 # auto | cow_only | disabled

[ports]
range_start = 14000
range_end = 14999
step = 10
env_var = "WORKTREE_PORT"

[verify]
command = "cargo test --workspace"    # 赛马自动验收门禁命令
timeout_sec = 120

[hooks]
post_create = ""
pre_archive = ""
pre_merge = ""

# 可选自定义 CLI Agent 预设（由 keel agents 自动发现）
# [[agents.presets]]
# id = "my-custom-agent"
# display_name = "My Custom Agent"
# command = ["my-agent-cli", "--interactive"]
# resume_arg = "--resume"
```

</details>

---

## 自动化测试与验证（**120 项自动化测试**）

```bash
make test                                              # Rust + Web UI + Swift + Chrome 扩展全量测试
cargo clippy --workspace --all-targets -- -D warnings  # Rust 零警告严格检查
./build/Keel.app/Contents/MacOS/KeelApp --smoke-test   # 成品包无头冒烟自检
```

| 测试套件 | 用例数 | 覆盖要点 |
| :--- | :---: | :--- |
| **`keel-protocol`（Rust）** | **18** | 9B 二进制帧编解码、千帧交错压测、超 1 MiB 帧拦截、73 RPC / 16 事件与 ACP 协议模型 |
| **`keel-daemon` 单元测试（Rust）** | **42** | `.keel.toml` 校验、2 MiB 环形缓冲、`libproc`/`/proc` 内存端口采样、ANSI Token/USD 解析器、Design Mode PNG 魔数校验、SHA-256/HMAC-SHA256 签名、Telegram 白名单、Personal Bot 工具环、SQLite CRUD |
| **`keel-daemon` 集成测试（Rust）** | **19** | `0o600` UDS 与 0 端口审计、慢消费背压、APFS/reflink 与 `.env` 隔离、PGID 零孤儿清场、重复 MCP 分组、`--force` 强推拦截、三层状态机与安全软休眠、红笔漂移与派发、赛马门禁与清场、冲突雷达与 `--abort` 同步、PR/CI 闭环、排队指令、隐藏轮次快照、Design Mode 配对、Personal Bot、巡逻与通道、单轮 Bot+Dive 双臂联动 |
| **`KeelAppTests`（Swift 6）** | **36** | `FrameCodec`、`ProtocolModels`、`KeelSchemeHandler` 路径穿越拦截、`KeelBrandIcon` 矢量位图自检、`TriageEngine`、`CommandPaletteMatcher`、`KeelDive` 安全策略 / AX Set-of-Mark / `FrameChangeGate` / `PhysicalTakeoverGuard` / `DiveCoordinator` |
| **Chrome MV3 扩展（`node:test`）** | **5** | CSS 唯一选择器、计算样式过滤、HTML/XSS 清洗、JSON-RPC 载荷构造、品牌图标 PNG 完整性 |

---

## 路线图与开源协议

- **路线图**：签名公证版 macOS `.dmg` 分发、Homebrew Cask（`brew install --cask keel`）、Daemon 层共享 MCP 代理池自动消除重复 MCP 内存占用、Linux/Windows 桌面 GUI。
- **许可证**：MIT License — 详见 [LICENSE](LICENSE)。
