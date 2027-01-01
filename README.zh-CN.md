<div align="center">

# Keel

**极轻、零端口、进程树可观测的 Personal Agent 与多 Agent 编程工作台**

*跨平台 Rust 常驻控制面 · macOS 原生 Swift/AppKit + `libghostty` 外壳 · Personal Bot 记忆大脑 · 去 OpenAI 依赖的 `KeelDive` 桌面执行臂*

[![License: MIT](https://img.shields.io/badge/License-MIT-emerald.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/Rust-1.85%2B-orange.svg)](Cargo.toml)
[![Swift](https://img.shields.io/badge/Swift-6.2%20%7C%20macOS%2014%2B-blue.svg)](apps/macos/Package.swift)
[![Zero Ports](https://img.shields.io/badge/%E9%BB%98%E8%AE%A4%E7%9B%91%E5%90%AC%E7%AB%AF%E5%8F%A3%E6%95%B0-0-brightgreen.svg)](#默认安全红线)

[English](README.md) | **简体中文**

</div>

---

## 为什么做 Keel？

当你同时开 3～6 个命令行编程 Agent（`Claude Code`、`Codex`、ACP Agent）并行干活时，现有的多 Agent 工作台（ADE）普遍存在两类痛点：

1. **Electron 重型壳子吃爆资源**：空载动辄占掉 **1～2 GB+ 内存**，多终端高频刷屏容易掉帧，部分工具还会改写 `~/.claude` 全局配置，或者在 `localhost` 裸开 HTTP/WebSocket 端口带来跨站安全隐患。
2. **只换原生外壳治标不治本**：不少轻量替代品只换了前端壳，但底下 5 个 Agent + 5 份重复拉起的 MCP Server + 3 个开发服务器依然是个“内存黑盒”；而且 PTY 生命周期绑定在桌面窗口上，一关 App 后台任务就断，也无法把重型 Worktree 无缝卸载到远端 Linux 服务器。

**Keel** 站在 **「跨平台常驻 Rust 控制面」** 与 **「macOS 原生 GPU 混合体验」** 的交叉点上：

| 实测指标（Apple Silicon macOS Release 版） | Keel | 典型 Electron 工作台 |
| :--- | :---: | :---: |
| **`keel-daemon` 空载物理内存 (RSS)** | **~10.5 MiB**（二进制仅 12 MB） | 800 MB – 2 GB+ |
| **完整 `Keel.app` 应用包体积** | **30 MB**（含 App + Daemon + CLI + Web UI） | 300 – 500 MB+ |
| **默认监听 TCP/UDP 端口数** | **0**（`0o600` UDS + `keel-ui://` 内存加载） | 1+ 本地 HTTP/WS 端口 |
| **修改全局配置（如 `~/.claude`）** | **0 侵入**（临时隔离 Hook 目录，退出即删） | 写入用户全局配置 |
| **关闭主窗口 / 重开恢复** | **后台任务不断** + 2 MiB 环形缓冲秒还原 | 容易中断或需手动套 tmux |
| **远端 Linux 算力卸载** | **原生支持**（SSH `-L` 转发远端 UDS） | 强绑定本机 |

### 与主流方案定位对比

| 能力维度 | 重型 Electron ADE（Orca / Conductor / Mira） | 原生 Ghostty 终端（cmux / Zentty） | 纯 Rust Daemon + TUI（Herdr） | **Keel** |
| :--- | :---: | :---: | :---: | :---: |
| 120fps 原生 `libghostty` 终端 | 否（`xterm.js`） | 是 | 仅 TUI | **是（`InMemoryTerminalSession`）** |
| 关窗后台保活与断线秒恢复 | 部分 | 通常绑定本机窗口 | 是 | **是（Rust Daemon + 2 MiB 回放）** |
| 图形化红笔 Diff、一键 PR 与 CI 回灌 | 是 | 部分 | 否 | **是（单实例 `WKWebView` / `keel-ui://`）** |
| 跨 Worktree 冲突雷达 & 主分支安全同步 | 部分（Mira） | 否 | 否 | **是（合并前撞车预警 + 自动 `--abort`）** |
| 运行中指令排队（Steering Queue）与多 CLI 聚合 | 部分（Mira） | 否 | 否 | **是（Idle/Done 自动派发 + 7 类 CLI）** |
| 零污染 Agent 轮次快照（Checkpoint / 时光回滚） | 否 | 否 | 否 | **是（隐藏 Git ref + 回滚前自动备份）** |
| `Cmd+K` 命令面板 + `Cmd+J` 待处理跳转 | 是 | 部分 | 否 | **是（原生浮动面板 + Dock 角标通知）** |
| 进程树真实 RSS、重复 MCP & Token/USD 成本账单 | 否 | 否 | 否 | **是（macOS `libproc` + 流式成本解析）** |
| 零常驻内存 Chrome Design Mode 伴侣扩展 | 内嵌 Chromium | 内嵌 WebView | 否 | **是（MV3 扩展 + 按需 32B Token 网关）** |
| Personal Bot 持久记忆（`SOUL`/`MEMORY`）与巡逻 | 部分（Orca Bot） | 否 | 否 | **是（双轨大脑 + 零端口 Telegram/飞书）** |
| 去 OpenAI 依赖原生桌面接管（`KeelDive`） | 否（Skydive 闭源） | 否 | 否 | **是（Swift 6 AX 编号树 + ScreenCaptureKit）** |
| 赛马自动验收门禁（`verify_cmd` 成绩单） | 否 | 否 | 否 | **是（自动跑测 + 成本/内存对比）** |
| 默认零监听 TCP/UDP 端口 | 否 | 不一 | 是 | **是（严格 `0o600` AF_UNIX）** |

---

## 核心特性

- **真正的 C/S 分离与关窗保活**
  `keel-daemon` 独立进程组独占托管全部 PTY（`setsid` / `PGID` 隔离）、Git 状态机与 SQLite 数据库。`KeelApp` 只是纯展示客户端：通过 `libghostty-spm` 的 `InMemoryTerminalSession` 走多路复用二进制帧直通原始字节流（绝不经过 JSON/Base64 编解码），重开窗口时调用 `receiveReplay` 静默秒还原 2 MiB 终端现场。
- **进程树真实内存治理 + 重复 MCP Server 浪费账单**
  底层直接调用 macOS `libproc`（Linux 自动切换 `/proc`）零子进程开销遍历每个 Worktree 的整棵进程树，精确拆解 **Agent / MCP / DevServer** 各自物理内存（RSS）与监听端口：
  - 自动发现跨多个 Worktree **重复拉起的同类 MCP Server**，量化可节省的冗余内存。
  - **带安全守卫的软休眠**：休眠前自动检测进程树是否存在监听端口的 Dev Server（防止误杀本地服务现场），无冲突时记录 `--resume` 令牌优雅释放内存。
  - **按 PGID 零孤儿清场**：归档 Worktree 时按进程组递归终止父子进程，绝不留僵尸子进程。
- **零容器秒级 Worktree 隔离**
  - **Git 读写分离**：高频只读（`status` / `log` / `HEAD`）走纯 Rust `gix` + `notify` 防抖监听；低频写操作走原生 `git` CLI，完整兼容 LFS、GPG 与用户自定义 Hook。
  - **macOS APFS `clonefile` 智能避坑矩阵**：`npm`/`yarn`/`bun` 毫秒级零增量克隆 `node_modules`；遇到 `pnpm-lock.yaml` 自动跳过保护硬链 store；遇到 `uv.lock`/`pyproject.toml` 严禁克隆 `.venv` 避免绝对路径 shebang 失效；Rust 默认跳过 `target/`。
  - `.env` / `.env.local` 采用物理独立复制（绝不软链污染主仓），并自动分配互不冲突的 `WORKTREE_PORT`。
- **带自动验收门禁的多 Agent 赛马 & `commit_hash` 锚定红笔审阅**
  - 一条 Prompt 同时拉起 `Claude Code`、`Codex`、`ACP` 多个隔离 Worktree 并发赛马（`compare.create_race`）。
  - 自动执行 `.keel.toml` 或自定义 `verify_cmd` 验收门禁，生成并排成绩单：**验收 PASS/FAIL 与日志、耗时、峰值 RSS 内存、修改文件数、增删行数、估算成本**。
  - 在 Diff 视图行内点击/框选留下**红笔批注**（强绑定 `commit_hash`，若 HEAD 变化自动告警防行号漂移），一键拼接结构化修改清单打回 Agent 修复。
  - 一键**选定优胜者**：自动合入基准分支，并按 PGID 彻底归档清理其余落败分支。
- **无侵入三层 Agent 状态机**
  1. 隔离态临时 Hook 目录（`/tmp/keel-hooks-<session>/`，退出自动销毁，绝不触碰 `~/.claude`）；
  2. 原生 **ACP（Agent Client Protocol）** stdio JSON-RPC 适配与可视化权限审批弹窗（允许一次 / 始终允许 / 拒绝）；
  3. `vt100` / OSC 9/99/777 与提示词启发式兜底。
- **跨 Worktree 冲突雷达 & 主分支安全同步**
  - **冲突雷达（`worktree.conflict_radar`）**：纯只读扫描同一仓库全部活跃 Worktree（已提交分支改动 + 工作区实时脏文件），在合并前提前亮起跨分支文件撞车预警。
  - **安全主分支同步（`worktree.sync_base`）**：支持 Rebase / Merge 将最新 `base_ref` 同步到活跃 Worktree；一旦遇到冲突自动执行 `--abort` 回滚并精准汇报冲突文件，绝不破坏现场。
- **原生注意力收件箱（`Cmd+K` / `Cmd+J`）与 macOS 系统通知**
  - 原生毛玻璃浮动 `Cmd+K` **全局命令面板**，支持中英文模糊搜索切换分支、视图与高频操作。
  - **`Cmd+J` 极速跳转**按紧急度自动循环切换「需要你」的 Agent（`等待审批 > 出错 > 含改动完成 > 完成 > 含未解批注`），联动 Dock 图标角标、后台桌面通知与 `⇧⌘S` 一键安全休眠全部空闲 Agent。
- **一键 Commit / GitHub PR 与 CI 失败回灌闭环**
  - 在 Diff 视图、`Cmd+K` 面板或 `keel pr create` 直接提交、安全 `--force-with-lease` 推送并创建 Draft/正式 PR。
  - 拉取 PR 的 GitHub Actions 检查状态（`keel pr checks`），一键把失败 CI 日志结构化回灌给对应分支的活跃 Agent 自动修复（`keel pr fix-ci`）。
- **运行中指令排队队列（Steering Queue）与全生态 CLI 聚合**
  - **Steering Queue（`session.queue_prompt`）**：Agent 正在推理（`Working`）时可直接向队列追加后续指令而不打断现场；状态机检测到进入 `Idle` 或 `Done` 后自动按序弹出并注入，支持在 macOS 终端底部条、Web 看板卡片与 `keel queue` 中置顶、删除与清空。
  - **全生态 CLI 自动探测（`daemon.available_agents`）**：原生聚合 `Claude Code`、`Codex`、`Gemini CLI`、`OpenCode`、`Aider`、`ACP`、`Shell` 以及 `.keel.toml` 自定义 `[[agents.presets]]`。
- **零污染 Agent 轮次快照（Checkpoint / 时光倒流回滚）**
  - 使用独立临时 `GIT_INDEX_FILE` 将已跟踪与未跟踪改动写入隐藏引用 `refs/keel/checkpoints/<wt_id>/<seq>`——**绝不污染 `git log`、`git stash list` 或真实暂存区**。
  - 在红笔批注派发、Steering Queue 自动派发、基准同步与 Design Mode 修改前自动打快照；一键时光倒流回滚前会自动生成 `BeforeRestore` 备份快照，支持双向可逆回退。
- **真实 Token / USD 成本流式解析与双维度账单**
  - 零正则开销剥离 PTY 输出中的 ANSI 颜色转义（并兼容 Hook/ACP JSON），实时提取 Claude Code / Codex / Gemini / Aider 的 `Input / Output / Cache` Token 与 USD 花费，直通「真实内存 × Token 成本」双维度账单与赛马成绩单（`keel cost`）。
- **零常驻浏览器内存 Chrome Design Mode 伴侣扩展（`extensions/chrome-design-mode/`）**
  - 不在桌面壳里塞 Chromium：在日常 Chrome 加载零依赖 Manifest V3 伴侣扩展，仅在需要可视化调 UI 时按需开启扩展网关（`127.0.0.1:<port>` + 32 字节随机配对 Token），点击任意页面元素即可把 CSS 选择器、计算样式、脱敏 HTML 与视口截图（落盘 `/tmp/keel-design-*` 零仓库污染）喂给对应 Agent；用完一键关闭立即回归 **0 监听端口**。
- **Personal Bot 总控大脑（`SOUL.md`/`MEMORY.md` + 双轨制模型 + 定时巡逻 + 零端口远程通道）**
  - **持久身份与分层记忆**：在 `~/Library/Application Support/Keel/bot/` 自动维护人类可读可编辑的 `SOUL.md` 与 `MEMORY.md`，并在 SQLite 完整记录对话与双臂工具调用轨迹。
  - **双轨制、完全模型中立（绝不绑定 OpenAI）**：既可免 Key 复用本机已装 CLI（`claude` / `gemini` / `codex`），也可按需接入 Anthropic Messages API、Google Gemini API、本地 Ollama 或自定义 HTTP 端点，仅保存环境变量名 `api_key_env`，绝不落盘明文密钥。
  - **12 大双臂工具编排**：同一轮对话中自动协同 **Coding Workers**（建 Worktree、排队指令、发起赛马、冲突雷达、内存与费用报告、打快照、安全休眠、写记忆）与 **KeelDive 桌面臂**（观察屏幕与执行 GUI 动作）。
  - **定时巡逻与零端口远程触达**：内置 `PatrolScheduler` 定时巡检；支持 **Telegram 出站长轮询**（严格 `allowed_chat_ids` 白名单，**0 监听端口**）、**飞书 HMAC-SHA256 签名 Webhook** 与 **通用 Webhook** 双向联动。
- **全新去 OpenAI 依赖原生桌面执行臂（`KeelDive`）与全局语音浮动栏（`Option+Space`）**
  - 独立 Swift 6 严格并发模块：结合有界 `AXUIElement` **Set-of-Mark（`#1, #2...`）语义编号 UI 树**与 `ScreenCaptureKit` 隐私剔除抓屏（自动屏蔽 1Password、钥匙串、Apple Passwords、Bitwarden）及 `FrameChangeGate` 静止帧去重，让 Claude / Gemini / 本地 Ollama 或本机 CLI 都能精准读屏与操作 macOS。
  - **三重刹车护栏**：鼠标穿透透明全屏 `DiveOverlayWindow`（Dry-Run 预览目标脉冲圈）、`PhysicalTakeoverGuard`（按 `Esc` 或人工移动鼠标瞬间夺权急停）与 `DiveSafetyPolicy` 高危动作审批门禁 + SQLite 审计日志。
  - 任意应用按 **`Option+Space`**（或 `⇧⌘L`）全局唤起毛玻璃浮动栏，内置 **Apple 原生 `SFSpeechRecognizer` 语音转文字**（零 Whisper / OpenAI 依赖）。
- **远端 Linux 算力卸载**
  内置 `SshTunnelManager` 与原生远端主机配置弹窗，通过 `ssh -N -L <本地.sock>:<远端.sock>` 将重型多 Worktree 任务卸载到高配 Linux 开发机，本地 MacBook 保持冰凉安静。

---

## 系统架构

```mermaid
flowchart TB
    subgraph macOS["KeelApp — macOS 原生混合壳 (Swift 6 / AppKit)"]
        Sidebar["原生 NSOutlineView 侧边栏（状态灯 · 真实 RSS · 重复 MCP 告警）"]
        Terminal["TerminalSurfaceView 纯流式统一协议"]
        Ghostty["GhosttySurfaceAdapter（libghostty-spm InMemoryTerminalSession）"]
        SwiftTerm["SwiftTermSurfaceAdapter（降级兜底）"]
        WebView["单实例 WKWebView（工作区看板 · 红笔 Diff · 赛马评审台）"]
        Scheme["KeelSchemeHandler（keel-ui:// 零端口离线加载）"]
        UdsCli["UdsClient（AF_UNIX 多路复用二进制帧客户端）"]
        Ssh["SshTunnelManager（SSH -L 远端 Linux UDS 隧道）"]

        Sidebar --> UdsCli
        Terminal --> Ghostty
        Terminal --> SwiftTerm
        Terminal --> UdsCli
        WebView --> Scheme
        WebView --> UdsCli
        Ssh -.-> UdsCli
    end

    UdsCli <-->|"本机 0o600 Unix Domain Socket\n或 SSH -L 远端转发 UDS\n9B 帧头: RPC(0x01) · PTY(0x02/0x03/0x04) · 心跳(0x05)"| UdsSrv

    subgraph Daemon["keel-daemon — 跨平台 Rust 控制面 (~10.5 MiB 空载 RSS)"]
        UdsSrv["UDS 多路复用服务（1 MiB 帧上限 · 慢消费背压保护）"]
        PtyMgr["PTY 托管中心（portable-pty · setsid/PGID · 2 MiB 环形缓冲）"]
        ProcMon["进程树监控（macOS libproc / Linux /proc · 重复 MCP 审计）"]
        WtEng["Worktree 引擎（gix 只读 · git 写 · APFS clonefile · 端口池）"]
        Tracker["无侵入三层状态机（临时 Hook · ACP · vt100/OSC · 安全软休眠）"]
        Store["SQLite 存储（WAL · commit_hash 锚定红笔批注）"]
        Race["赛马管理器（并行拉起 · verify_cmd 自动门禁 · 合入清场）"]
        ExtGw["扩展网关（默认关闭 · 按需开启随机 32B 配对 Token）"]

        UdsSrv --> PtyMgr
        UdsSrv --> WtEng
        UdsSrv --> Tracker
        UdsSrv --> Store
        UdsSrv --> Race
        UdsSrv --> ExtGw
        PtyMgr --> ProcMon
        PtyMgr --> Tracker
    end
```

---

## 默认安全红线

- **零监听网络端口**：默认运行时 `keel-daemon` 与 `KeelApp` 监听的 TCP/UDP 端口数为 **0**；本机通信仅通过 `0o600` 权限 UDS；`WKWebView` 走自定义 `keel-ui://` scheme，内置严格路径穿越（`../`、`%2e%2e`）与符号链接逃逸拦截。
- **零全局配置污染**：绝不修改 `~/.claude/settings.json` 等用户全局文件。
- **危险 Git 操作硬拦截**：代码层面拒绝裸 `git push --force`，强制要求 `--force-with-lease`。
- **帧上限与反压防护**：单帧硬上限 `1 MiB`，超限立即断开防 OOM；慢消费者自动丢弃旧块并补发 `event.pty_resync`，绝不拖垮 Daemon。
- **按需扩展网关**：默认彻底关闭；仅在显式调用 `extension.toggle` 后才在 `127.0.0.1:0` 临时启停，并生成 32 字节随机配对 Token + 恒定时间比对 + 严格 `Host`/`Origin` 校验。

随时执行一键安全审计：

```bash
make check-security
# 或直接通过 CLI 检查：
./target/release/keel security-check
```

---

## 快速开始

### 环境要求

- **macOS 14+** + **Xcode 26 / Swift 6.2+**（编译 `KeelApp`）
- **Rust 1.85+**（`keel-daemon` 与 `keel` CLI 同时支持 Linux 远端部署）
- **Node.js 20+** 与 **pnpm 9+**（构建 `apps/web-ui`）
- 可选安装 `claude`（Claude Code）、`codex`（OpenAI Codex CLI）或任意 ACP 兼容 Agent

### 一键编译并打包 `Keel.app`

```bash
git clone https://github.com/Eileenes/keel.git
cd keel

# 编译 Release 版 Rust 控制面、CLI、Web UI、macOS 原生壳并组装 build/Keel.app
make bundle-app

# 启动原生 macOS 应用
open build/Keel.app
```

> **终端引擎切换**：默认使用 `libghostty-spm`（`GhosttyTerminal`），如需切换至 `SwiftTerm` 降级后端调试：
> ```bash
> KEEL_TERMINAL_BACKEND=swiftterm ./build/Keel.app/Contents/MacOS/KeelApp
> ```

### 浏览器独立预览 Web 审阅与赛马界面（Mock 演示模式）

```bash
cd apps/web-ui
pnpm install
pnpm dev
```

在普通浏览器打开时会自动进入全交互演示模式，可直接体验 **工作区看板、重复 MCP 内存账单、红笔行内 Diff 批注与多 Agent 赛马成绩单**。

### 命令行伴侣工具（`keel`）

```bash
# 启动 / 查看守护进程状态 / 安全基线审计
./target/release/keel daemon start
./target/release/keel daemon status
./target/release/keel security-check

# 注册仓库并创建隔离 Worktree 与 Agent 会话
./target/release/keel repo add /path/to/your/repo
./target/release/keel wt create <repo_id> feat-auth --agent claude --base main
./target/release/keel wt ls

# 从任意终端直接 Attach 到后台会话（按 Ctrl+] 脱离，后台任务继续运行）
./target/release/keel attach <session_id>

# 发起带自动验收门禁的多 Agent 并行赛马
./target/release/keel race create <repo_id> \
  --prompt "实现限流中间件并补全单元测试" \
  --agents claude,codex \
  --verify "cargo test"
./target/release/keel race verify <race_id>
./target/release/keel race status <race_id>
./target/release/keel race pick <race_id> <winner_wt_id>

# 扫描跨分支文件撞车冲突 & 安全同步基准分支（冲突自动 --abort 回滚）
./target/release/keel wt conflicts
./target/release/keel wt sync <wt_id> --strategy rebase

# 一键创建 GitHub PR 并把失败 CI 日志回灌给 Agent 自动修复
./target/release/keel pr create <wt_id> --draft
./target/release/keel pr checks <wt_id>
./target/release/keel pr fix-ci <wt_id>

# 探测本机已装 CLI Agent & 向运行中的会话排队追加指令
./target/release/keel agents
./target/release/keel queue add <session_id> "补齐边界单元测试并运行 clippy"
./target/release/keel queue ls <session_id>

# 零污染 Agent 轮次快照与一键时光倒流回滚
./target/release/keel checkpoint create <wt_id> --label "重构前快照"
./target/release/keel checkpoint ls <wt_id>
./target/release/keel checkpoint restore <checkpoint_id>

# 按需启停 Chrome Design Mode 配对网关（关闭立即归零端口）
./target/release/keel design on
./target/release/keel design off

# 与 Personal Bot 对话、编辑长期记忆、配置定时巡逻与零端口远程通道
./target/release/keel bot chat "看下当前屏幕状态，并汇总冲突雷达、内存与费用账单"
./target/release/keel bot soul
./target/release/keel bot memory --append "偏好简洁的 Rust + Swift 极简架构与中文注释"
./target/release/keel bot patrol create morning-audit --prompt "巡检跨分支冲突与重复 MCP 内存浪费" --interval 60 --notify
./target/release/keel channel add my-tg --kind telegram --token-env KEEL_TG_TOKEN --chat-ids 123456789 --poll

# 通过 KeelDive 观察与 Dry-Run 操控 macOS 桌面（复用 UDS，零新增端口）
./target/release/keel dive status
./target/release/keel dive observe --screenshot
./target/release/keel dive run --kind focus_app --app Safari
./target/release/keel dive abort

# 查看全局真实进程树 RSS、重复 MCP 内存账单与 Token/USD 成本账单
./target/release/keel memory
./target/release/keel cost

# 归档 Worktree 并按 PGID 彻底清理整棵进程树
./target/release/keel wt archive <wt_id>
```

---

## 项目级配置（`.keel.toml`）

可在目标仓库根目录放置可选的 `.keel.toml`（完整模板见 [`.keel.toml.example`](.keel.toml.example)）：

```toml
[worktree]
base_dir = ".keel/worktrees"
auto_prune = false
cow_paths = ["node_modules"]          # macOS APFS clonefile 零增量克隆白名单
copy_files = [".env", ".env.local"]   # 独立物理复制（严禁软链防污染主仓）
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
```

---

## 测试与验收

```bash
# 一键运行全量测试（Rust 79 项 + Web 类型检查/构建 + Swift 35 项 + Chrome 扩展 4 项，共 118 项自动化测试）
make test

# Rust 严格静态检查
cargo clippy --workspace --all-targets -- -D warnings

# 对打包后的 Keel.app 执行无头自检
./build/Keel.app/Contents/MacOS/KeelApp --smoke-test
```

---

## 开源协议

基于 [MIT License](LICENSE) 开源。
