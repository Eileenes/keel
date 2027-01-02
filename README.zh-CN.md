<div align="center">

<img src="docs/assets/keel-logo.png" alt="Keel 龙骨 Logo" width="96" height="96" />

# Keel

**32 MB 整包、默认 0 端口的 macOS 原生 Personal Agent 与多 Agent 编程工作台**

*跨平台 Rust 常驻控制面 · 原生 `libghostty` 纯流式终端 · `SOUL/MEMORY` Personal Bot · 去 OpenAI 依赖 `KeelDive` 桌面执行臂*

[![CI](https://github.com/Eileenes/keel/actions/workflows/ci.yml/badge.svg)](https://github.com/Eileenes/keel/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-emerald.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/Rust-1.88%2B-orange.svg)](Cargo.toml)
[![Swift](https://img.shields.io/badge/Swift-6.2%20%7C%20macOS%2014%2B-blue.svg)](apps/macos/Package.swift)
[![Zero Ports](https://img.shields.io/badge/%E9%BB%98%E8%AE%A4%E7%9B%91%E5%90%AC%E7%AB%AF%E5%8F%A3%E6%95%B0-0-brightgreen.svg)](#安全权限与隐私模型)

[English](README.md) | **简体中文**

</div>

<p align="center">
  <img src="docs/assets/01-workspace-kanban.png" alt="Keel 工作区看板、真实内存与 Token 成本双账单、重复 MCP 审计与跨分支冲突雷达" width="100%" />
</p>

---

## 10 秒看懂 Keel 用起来是什么体验

> 在任意应用里按下 **`Option+Space`**，直接用 macOS 原生语音说一句（零 Whisper / OpenAI 依赖）：*“帮我看下浏览器里这个报错，开两个隔离分支让 Claude Code 和 Codex 赛马修掉并跑通 `cargo test`，把胜出方案的 Diff 总结给我。”*
>
> **Personal Bot** 会立刻通过 **`KeelDive`** 读取当前窗口的 Set-of-Mark 无障碍编号元素（`#1, #2...`），自动调 **Coding Workers** 在 APFS 秒级克隆的隔离 Worktree 里并行赛马，合并前用 **冲突雷达** 提前预警文件撞车，跑完自动验收门禁后让你在 **红笔 Diff** 里打批注或用 **零污染时光机** 一键回退，最后一键创建 Draft PR 并把失败 CI 日志回灌修复——全程 **0 监听端口**，关掉桌面窗口后台 Agent 依然稳稳在跑。

---

## 为什么做 Keel？

当你同时开 3～6 个命令行编程 Agent 并行干活时，现有工具普遍卡在两个痛点上：

1. **Electron 重型工作台**：空载吃掉 **1～2 GB+ 内存**，多终端高频刷屏容易掉帧，改写 `~/.claude` 全局配置，还在本机裸开 `localhost` HTTP/WebSocket 端口。
2. **只换外壳的轻量工具**：底下 5 个 Agent + 5 份重复 MCP Server + 3 个 Dev Server 依然是内存黑盒，关掉 App 窗口现场就断，而且任务一旦走出终端要操作原生桌面 App 或浏览器就束手无策。

### 实测指标（Apple Silicon macOS · Release 版）

| 指标 | **Keel** | 典型 Electron 工作台 |
| :--- | :---: | :---: |
| **`keel-daemon` 空载物理内存 (RSS)** | **~10.5 MiB**（二进制仅 12 MB） | 800 MB – 2 GB+ |
| **完整 `Keel.app` 应用包体积** | **32 MB**（App + Daemon + CLI + Web UI + Ghostty） | 300 – 500 MB+ |
| **默认监听 TCP/UDP 端口数** | **0**（`0o600` AF_UNIX + `keel-ui://` 离线加载） | 1+ 本地端口 |
| **全局配置侵入（如 `~/.claude`）** | **0 文件改动**（`/tmp/keel-hooks-*` 退出即删） | 写入用户全局配置 |
| **关闭主窗口 / 重开恢复** | **后台任务不断** + 2 MiB 静默秒回放 | 易中断或需手配 tmux |
| **远端 Linux 算力卸载** | **原生支持**（`ssh -N -L` 转发远端 UDS） | 强绑定本机 |

### 与主流方案坦诚对比

| 能力维度 | Electron ADE（Orca / Conductor / Mira） | 原生 Ghostty 壳（cmux / Zentty） | Rust Daemon + TUI（Herdr） | **Keel** |
| :--- | :---: | :---: | :---: | :---: |
| 120fps `libghostty` 纯流式终端 | 否（`xterm.js`） | 是 | 仅 TUI | **是（`InMemoryTerminalSession`）** |
| 关窗后台保活 + 远端 Linux 卸载 | 部分 | 绑定本机窗口 | 是 | **是（Rust Daemon + SSH UDS）** |
| 进程树真实 RSS + 重复 MCP + Token/USD 账单 | 否 | 否 | 否 | **是（`libproc`/`/proc` + 流式解析）** |
| 自动验收赛马 + 冲突雷达 + 零污染时光快照 | 部分 | 否 | 否 | **是（隐藏 Git ref + `verify_cmd`）** |
| 红笔行内 Diff + 一键 PR + CI 失败回灌 | 是 | 部分 | 否 | **是（单实例 `WKWebView` / `keel-ui://`）** |
| Personal Bot（`SOUL/MEMORY`）+ 零端口远程通道 | 部分（Orca Bot） | 否 | 否 | **是（双轨大脑，零 OpenAI 锁定）** |
| 去 OpenAI 桌面臂（`KeelDive`）+ 零内存 Design Mode | 内嵌 Chromium | 内嵌 WebView | 否 | **是（Swift 6 AX 编号树 + MV3 扩展）** |
| 默认监听 TCP/UDP 端口数 | 1+ | 不一 | 0 | **0（仅 `0o600` UDS）** |
| **桌面 GUI 跨平台支持** *（客观取舍）* | Mac / Win / Linux | 仅 macOS | 全平台（TUI） | **macOS 14+ 原生 GUI · Linux 无头 Daemon/CLI** |
| **分发成熟度** *（客观取舍）* | 现成安装包 | 现成安装包 | 预编译二进制 | **早期 v0.1（通过 `make` 源码一键打包）** |

---

## 四大核心支柱与界面实拍

### 1. 极轻零端口底座 & 「真实内存 × Token 成本」双维度治理
- **真 C/S 分离与关窗保活**：`keel-daemon` 独立进程组托管全部 PTY（`setsid`/PGID 隔离 + 2 MiB 环形缓冲）、Git 与 SQLite；`KeelApp` 是纯无状态展示壳，重开窗口调用 Ghostty `receiveReplay` 静默秒还原现场。
- **进程树真实 RSS & 重复 MCP 内存审计**：底层零派生调用 macOS `libproc`（Linux `/proc`）拆解 **Agent / MCP / DevServer** 各自内存与监听端口，精准算出跨 Worktree 重复拉起 MCP 浪费的 MB 数；软休眠前自动检测活跃 Dev Server 防误杀；归档时按 PGID 递归清理零孤儿进程。
- **流式 Token / USD 成本解析**：零正则剥离 PTY 颜色转义（并兼容 Hook/ACP JSON），实时提取 Claude Code / Codex / Gemini / Aider 的 `Input / Output / Cache` Token 与 USD 花费。

### 2. 多 Agent 并发工程闭环（Worktree → 赛马 → 红笔 Diff → 时光机 → PR/CI）
- **零容器秒级隔离**：纯 Rust `gix` 高频只读 + 原生 `git` 受控写（代码硬拦截裸 `git push --force`）；macOS APFS `clonefile` / Linux `reflink` 秒级克隆 `node_modules`（自动避坑 `pnpm` 硬链、Python `.venv`、Rust `target/`）；`.env` 物理独立复制 + 自动错开 `WORKTREE_PORT`。
- **跨分支冲突雷达 & 主分支安全同步**：合并前纯只读扫描同仓多分支撞车文件（`worktree.conflict_radar`）；同步基准分支遇到冲突自动 `--abort` 回滚保护现场。
- **零污染轮次快照（Checkpoint / Time-Travel）**：用独立临时 `GIT_INDEX_FILE` 将已跟踪与未跟踪改动写入隐藏引用 `refs/keel/checkpoints/<wt_id>/<seq>`（**绝不污染 `git log` 与 `git stash list`**），回滚前自动打 `BeforeRestore` 备份支持双向可逆时光机。
- **Steering Queue & 全生态 CLI**：Agent 正在干活（`Working`）时可提前排队后续指令，状态机进入 `Idle`/`Done` 自动按序注入；原生聚合 `Claude Code`、`Codex`、`Gemini CLI`、`OpenCode`、`Aider`、`ACP`、`Shell` 与 `.keel.toml` 自定义预设。
- **原生注意力收件箱**：`⌘K` 浮动命令面板、`⌘J` 紧急度跳转（`等待审批 > 出错 > 完成 > 未解批注`）、Dock 图标角标、`⇧⌘S` 一键安全休眠全部空闲 Agent。

<p align="center">
  <img src="docs/assets/02-redpen-diff-checkpoints.png" alt="红笔行内 Diff 批注、基线漂移提示、零污染时光机快照与一键 PR/CI 失败回灌条" width="100%" />
</p>
<p align="center"><em>红笔行内 Diff 审阅 · <code>commit_hash</code> 漂移提醒 · 零污染时光机快照 · 一键 Commit / 创建 PR / CI 失败日志回灌 Agent</em></p>

<p align="center">
  <img src="docs/assets/03-race-scorecard.png" alt="多 Agent 赛马成绩单：自动验收门禁 PASS/FAIL、峰值 RSS、Token 与 USD 成本对比" width="100%" />
</p>
<p align="center"><em>带自动验收门禁的多 Agent 赛马成绩单 — PASS/FAIL × 峰值 RSS × Token/USD 成本并排对比，一键合入优胜者并按 PGID 清场</em></p>

### 3. Personal Bot 总控大脑（`SOUL.md`/`MEMORY.md` + 定时巡逻 + 零端口远程通道）
- **持久身份与分层记忆**：在 `~/Library/Application Support/Keel/bot/` 维护人类可读可编辑的 `SOUL.md`（人格与红线）与 `MEMORY.md`（长期记忆），SQLite 完整留痕对话与双臂工具调用记录。
- **双轨制、完全模型中立（零 OpenAI 锁定）**：既可**免 API Key** 复用本机已装 `claude` / `gemini` / `codex` CLI，也可接入 **Anthropic Claude**、**Google Gemini**、**本地 Ollama** 或自定义 HTTP 端点；仅保存 `api_key_env` 环境变量名，绝不落盘明文密钥。
- **12 大双臂工具编排**：单轮对话自动串联 Coding Workers（建 Worktree、赛马、冲突雷达、内存/成本、快照、休眠、写记忆）与 `KeelDive` 桌面动作。
- **定时巡逻 & 手机零端口远程触达**：内置 `PatrolScheduler` 定时巡检并支持通过 **Telegram 出站长轮询**（严格 `allowed_chat_ids` 白名单，**0 监听端口**）、**飞书 HMAC-SHA256 签名 Webhook** 和 **通用 Webhook** 联动手机。

<p align="center">
  <img src="docs/assets/04-personal-agent-bot.png" alt="Personal Agent 控制台：双臂工具链轨迹、零 OpenAI 锁定双轨大脑配置与 SOUL.md/MEMORY.md 编辑器" width="100%" />
</p>
<p align="center"><em>Personal Agent 控制台 — Coding Workers + KeelDive 双臂工具链轨迹、模型中立双轨大脑切换与 <code>MEMORY.md</code> / <code>SOUL.md</code> 在线编辑</em></p>

<p align="center">
  <img src="docs/assets/06-remote-channels.png" alt="零端口远程消息通道：Telegram 出站长轮询白名单与飞书 HMAC-SHA256 签名 Webhook" width="100%" />
</p>
<p align="center"><em>零端口远程通道 — Telegram 出站长轮询（<code>allowed_chat_ids</code> 白名单防未授权控机）与飞书 HMAC-SHA256 签名推送</em></p>

### 4. 全新去 OpenAI 原生桌面执行臂（`KeelDive`）& 零内存 Chrome Design Mode
- **独立 Swift 6 `KeelDive` 模块** *（零 OpenAI 依赖）*：通过 `AXUIElement` 生成 **Set-of-Mark（`#1, #2...`）** 语义编号 UI 树，配合 `ScreenCaptureKit` 隐私黑名单剔除（系统层自动屏蔽 1Password、钥匙串、Apple Passwords、Bitwarden）与 `FrameChangeGate` 静止帧去重，让 Claude / Gemini / Ollama 或本地 CLI 都能精准操控 macOS；配齐 Dry-Run 透明预览层（`DiveOverlayWindow`）与 **`Esc`/鼠标物理夺权急停（`PhysicalTakeoverGuard`）**。
- **全局语音浮动栏（`Option+Space`）**：在任意应用一键唤起毛玻璃浮动栏，内置 **Apple 原生 `SFSpeechRecognizer`** 语音转文字（零 Whisper / OpenAI 依赖）。
- **零常驻内存 Chrome Design Mode（`extensions/chrome-design-mode/`）**：用日常 Chrome 加载零依赖 MV3 扩展，按需开启 32B 随机配对 Token 网关，点选任意网页元素即可将 CSS 选择器、计算样式、脱敏 HTML 与零污染临时截图喂给 Agent，用完关闭立刻归零端口。

<p align="center">
  <img src="docs/assets/05-keeldive-desktop-arm.png" alt="KeelDive 原生 macOS 桌面执行臂：权限状态、Set-of-Mark UI 树、Dry-Run 预览测试与审计流水" width="100%" />
</p>
<p align="center"><em>KeelDive 原生桌面执行臂 — 权限/黑名单状态、实时 Set-of-Mark 无障碍元素树（<code>#1..#N</code>）、Dry-Run 安全预览与审计流水</em></p>

---

## 完整上手教程（怎么装、怎么用）

### 第 1 步：编译与启动

**环境要求**：macOS 14+ 与 Xcode 26 / Swift 6.2+（编译 `KeelApp`）、Rust 1.88+、Node.js 22+ 与 pnpm 10+。*（Linux 远端机只需 Rust 1.88+ 即可编译运行 `keel-daemon` 与 `keel` CLI。）*

```bash
git clone https://github.com/Eileenes/keel.git
cd keel

# 一键编译 Release 控制面、CLI、Web UI、macOS 原生壳并打包 build/Keel.app（约 32 MB）
make bundle-app

# 启动 macOS 原生工作台
open build/Keel.app
```

> **不想先编译原生 App？可在浏览器里 10 秒体验完整交互界面（Mock 演示模式）**：
> ```bash
> cd apps/web-ui && pnpm install && pnpm dev
> ```
> 在普通浏览器打开后会自动启用本地仿真引擎，**看板、红笔 Diff 与时光机、赛马成绩单、Personal Agent 四大视图**全部可真实点击交互。

> **切换终端渲染后端**：默认采用 `libghostty-spm`，如需切换内置 `SwiftTerm` 兜底后端调试：
> ```bash
> KEEL_TERMINAL_BACKEND=swiftterm ./build/Keel.app/Contents/MacOS/KeelApp
> ```

---

### 第 2 步：日常多 Agent 写代码工作流

1. **添加 Git 仓库**：点击侧边栏 **`+ 仓库`**（`⌘O`），或执行 `keel repo add /path/to/repo`。
2. **创建隔离 Worktree 或发起赛马**：
   - 按 `⌘N` 新建隔离分支 Worktree，自动分配不冲突的 `WORKTREE_PORT`、APFS 克隆 `node_modules` 并独立复制 `.env`。
   - 或切到 **多 Agent 赛马评审台** → **发起新赛马**，输入统一 Prompt + 勾选多个 CLI（`Claude Code` + `Codex` + `Gemini CLI`）+ 填写验收命令（如 `cargo test` / `pnpm test`）。
3. **运行中不打断排队**：Agent 在 `Working` 时直接在终端底部 **Steering Queue 输入条** 敲下一条需求，等它变 `Idle`/`Done` 会自动按序发出。
4. **多任务零漏看**：随时按 **`⌘J`** 循环跳到下一个需要审批/刚完成的 Agent；在看板顶部看 **跨分支冲突雷达** 提前发现撞车文件。
5. **红笔审阅、时光倒流与一键出 PR**：
   - 切到 **红笔 Diff 审阅**（`⌘2` 或 `⌘3` 双屏），点击任意代码行（按住 Shift 框选多行）写红笔批注 → 点击 **打回 Agent 修复**（派发前自动打零污染快照）。
   - 如果第二轮改崩了，展开 **时光机 / 轮次快照 (Checkpoints)** 点 **回滚到此轮次** 一键还原。
   - 满意后点 **提交 Commit** → **创建 PR**（自动走安全 `--force-with-lease`）→ 若 GitHub Actions 挂了，点 **CI 检查** → **回灌 CI 失败给 Agent** 自动修绿。
6. **控内存清场**：按 **`⇧⌘S`** 一键安全休眠所有空闲且无 Dev Server 的会话；任务完成后归档 Worktree，自动按 PGID 清理零残留子进程。

---

### 第 3 步：配置和使用 Personal Agent 与 `KeelDive`

1. **选择你的双轨大脑（绝不绑定 OpenAI）**：
   - 点击侧边栏 **Agent**（或 `⌘K` 搜 Personal Agent）→ 右侧 **记忆与大脑**（也可用 `keel bot config`）。
   - **轨道 1（免 Key）**：选 `Local CLI 免 Key`，直接复用本机已登录的 `claude`、`gemini` 或 `codex`。
   - **轨道 2（多厂商 API / 本地 Ollama）**：先在终端导出环境变量，再在 Keel 里**只填环境变量名**：
     ```bash
     # 接入 Anthropic Claude
     export ANTHROPIC_API_KEY="sk-ant-..."
     ./target/release/keel bot config --provider anthropic --model claude-sonnet-4-5 --api-key-env ANTHROPIC_API_KEY

     # 接入 Google Gemini
     export GEMINI_API_KEY="AIza..."
     ./target/release/keel bot config --provider gemini --model gemini-2.5-pro --api-key-env GEMINI_API_KEY

     # 接入 100% 本地 Ollama（无需任何 Key）
     ./target/release/keel bot config --provider ollama --api-base http://127.0.0.1:11434 --model qwen2.5:14b
     ```
2. **调教你的专属人格与长期记忆**：直接在面板编辑 `SOUL.md` 和 `MEMORY.md`（实际文件在 `~/Library/Application Support/Keel/bot/`，随时可用任意编辑器打开）。
3. **随时全局呼出 + 原生语音**：在任意软件按 **`Option+Space`**（或 **`⇧⌘L`**）弹出毛玻璃浮动栏，点 **🎙** 启用 Apple 原生语音输入，一句话同时调度桌面和代码工人。
4. **桌面接管安全建议（`KeelDive`）**：
   - 首次让 AI 看屏或点击桌面时，请在 *系统设置 → 隐私与安全性* 给 `Keel.app` 授予 **辅助功能** 与 **录屏** 权限。
   - 建议保持 **Dry-Run 安全预览** 开启以先看目标绿框；任何时候按 **`Esc`** 或亲手晃动鼠标，**`PhysicalTakeoverGuard`** 会毫秒级夺回控制权。

---

### 第 4 步：手机远程联动（Telegram 零端口 / 飞书签名）

**方式 A — Telegram 双向控制（出站长轮询 · 0 监听端口）**：
```bash
# 1. 在 @BotFather 建机器人并在终端导出 Token
export KEEL_TG_TOKEN="123456:ABC-..."

# 2. 注册通道并绑定严格 chat_id 白名单（空白名单默认拒绝一切外部消息！）
./target/release/keel channel add my-tg \
  --kind telegram \
  --token-env KEEL_TG_TOKEN \
  --chat-ids 10086001 \
  --poll

# 3. 测通并挂一条定时巡逻任务（自动推送简报到手机）
./target/release/keel channel test <channel_id>
./target/release/keel bot patrol create morning-audit \
  --prompt "巡检跨分支冲突、重复 MCP 浪费内存与最新费用账单" \
  --interval 60 --notify
```

**方式 B — 飞书 / Lark 自定义机器人（HMAC-SHA256 签名）**：
```bash
export KEEL_FEISHU_URL="https://open.feishu.cn/open-apis/bot/v2/hook/..."
export KEEL_FEISHU_SECRET="你的飞书签名密钥"
./target/release/keel channel add feishu-dev \
  --kind feishu \
  --webhook-env KEEL_FEISHU_URL \
  --secret-env KEEL_FEISHU_SECRET
```

---

### 第 5 步：启用零常驻内存 Chrome Design Mode（3 步）

1. 在 Chrome 打开 `chrome://extensions` → 右上角打开 **开发者模式** → 点击 **加载已解压的扩展程序** → 选择 `keel/extensions/chrome-design-mode`。
2. 在 Keel 点击顶部 **`0 监听端口`** 绿盾（或运行 `./target/release/keel design on`），临时开启本机认证网关，将显示的 `127.0.0.1:<port>` 与 32 字节一次性配对 Token 粘贴到 Chrome 扩展弹窗。
3. 选择目标 Worktree → 点击 **拾取页面元素** → 在网页上点击要改的组件并写下修改意见即可喂给对应 Agent；用完一键关闭（`keel design off`），立刻回到 **0 监听端口**。

---

### 第 6 步：将重型多 Worktree 卸载到远端 Linux 服务器

```bash
# 1. 在 64 GB Linux 开发机上仅编译启动无头守护进程
cargo build --release -p keel-daemon -p keel-cli
./target/release/keel-daemon --socket ~/.local/share/keel/keel.sock

# 2. 在本地 MacBook 打开 Keel -> 菜单「远程主机 -> 配置 SSH 远程 Daemon 隧道 (⇧⌘R)」
#    填入 SSH 别名（如 dev-linux）和远端 socket 路径 ~/.local/share/keel/keel.sock，
#    Keel 会自动拉起 `ssh -N -L` 隧道，本地流畅跑 120fps Ghostty 与红笔 Diff！
```

---

## macOS 快捷键速查表

| 快捷键 | 功能 |
| :--- | :--- |
| **`Option + Space`** / **`⇧⌘L`** | 任意应用全局唤起 Personal Agent 语音浮动栏 |
| **`⌘K`** | 打开原生毛玻璃模糊命令面板 |
| **`⌘J`** | 循环跳到下一个「需要你」的 Agent（`等待审批 > 出错 > 完成 > 未解批注`） |
| **`⇧⌘S`** | 一键安全休眠全部空闲 Agent（自动跳过活跃 Dev Server） |
| **`⌘1` / `⌘2` / `⌘3`** | 切换视图：原生终端 / Web 工作台 / 左右双屏（终端 + Diff） |
| **`⌘O` / `⌘N`** | 添加 Git 仓库 / 新建隔离 Worktree |
| **`⌘T`** | 聚焦当前原生终端 |
| **`⇧⌘R`** | 配置远端 Linux SSH UDS 隧道 |
| **`Esc`** | 紧急中止 `KeelDive` 桌面控制 / 关闭浮动面板 |

---

## 系统架构

```mermaid
flowchart TB
    User["开发者：快捷键 · Apple 原生语音 (Option+Space) · Telegram · 飞书 · CLI"]

    subgraph macOS["KeelApp — macOS 原生混合壳 (Swift 6 / AppKit)"]
        FloatBar["GlobalFloatingBarPanel（Option+Space · SFSpeechRecognizer）"]
        Palette["CommandPalettePanel (Cmd+K) & TriageEngine (Cmd+J · Dock 角标)"]
        Sidebar["NSOutlineView 侧边栏（状态灯 · 真实 RSS · 费用 · 重复 MCP · 冲突告警）"]
        Terminal["TerminalSurfaceView（libghostty-spm InMemoryTerminalSession / SwiftTerm）"]
        WebView["单实例 WKWebView（看板 · 红笔 Diff · 赛马 · Personal Agent）"]
        Scheme["KeelSchemeHandler（keel-ui:// 零端口离线加载）"]
        Dive["KeelDive 桌面臂（AX 编号树 · ScreenCaptureKit · CGEvent · Esc 护栏）"]
        UdsCli["UdsClient（AF_UNIX 9B 二进制帧）& SshTunnelManager"]

        FloatBar --> UdsCli
        Palette --> UdsCli
        Sidebar --> UdsCli
        Terminal --> UdsCli
        WebView --> Scheme
        WebView --> UdsCli
        Dive <-->|"反向 UDS event.dive_command"| UdsCli
    end

    Chrome["Chrome MV3 Design Mode 扩展\n（零常驻浏览器内存 · 按需连接）"]
    Phone["Telegram（出站长轮询）\n飞书 / 通用 Webhook"]

    User --> FloatBar
    User --> Phone
    UdsCli <-->|"本机 0o600 AF_UNIX UDS\n或 SSH -L 远端 Linux 隧道\nRPC(0x01) · PTY(0x02/0x03/0x04) · 心跳(0x05)"| UdsSrv

    subgraph Daemon["keel-daemon — 跨平台 Rust 控制面 (~10.5 MiB 空载 RSS)"]
        UdsSrv["UDS 多路复用服务（1 MiB 帧上限 · 慢消费背压）"]
        Bot["PersonalBotEngine（SOUL/MEMORY · 12 工具 · 双轨大脑）"]
        Patrol["PatrolScheduler & ChannelBridge（SHA-256/HMAC · 0 端口长轮询）"]
        DiveBridge["DiveBridge（UDS 反向执行代理与审计日志）"]
        PtyMgr["PTY 托管中心（portable-pty · setsid/PGID · 2 MiB 环形回放）"]
        ProcMon["进程树监控（macOS libproc / Linux /proc · 重复 MCP 审计）"]
        Cost["CostTracker（零正则 ANSI 成本解析 · Token/USD 账单）"]
        WtEng["Worktree 引擎（gix · APFS/reflink CoW · 冲突雷达 · 快照 · PR/CI）"]
        Tracker["三层状态机（临时 Hook · ACP · vt100/OSC · Steering Queue）"]
        Store["SQLite WAL（Worktree · 批注 · 队列 · 快照 · 成本 · Bot）"]
        Race["赛马管理器（并行拉起 · verify_cmd 门禁 · 合入清场）"]
        ExtGw["扩展网关（默认关闭 · 按需 32B 配对 Token）"]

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
    Phone <-->|"纯出站 HTTPS（0 监听端口）"| Patrol
```

---

## 安全、权限与隐私模型

| 安全边界 | 工程保障 |
| :--- | :--- |
| **零端口暴露** | 默认运行时监听的 TCP/UDP 端口数为 **0**；本机仅走 `0o600` AF_UNIX；Web UI 走 `keel-ui://` 离线协议并拦截 `../` 与符号链接逃逸；Telegram 采用出站长轮询。 |
| **按需扩展网关** | 默认彻底关闭（0 端口）；仅在显式开启 Design Mode 时绑定 `127.0.0.1:0`，强制 32 字节随机配对 Token 恒定时间比对与 `Host`/`Origin` 校验，关闭立即释放。 |
| **零全局污染与零明文密钥** | 绝不触碰 `~/.claude`；所有模型 API Key、Telegram Token、飞书签名密钥均**仅保存环境变量名**（`api_key_env`、`token_env`、`signing_secret_env`），传入明文密钥直接报错拦截。 |
| **Git 与文件护栏** | 代码层硬拦截裸 `git push --force`（强制 `--force-with-lease`）；`.env` 物理复制严禁软链；时光快照走隐藏 ref 并在归档时自动清理。 |
| **`KeelDive` 系统权限边界** | 辅助功能、录屏、麦克风/语音权限仅在真实触发桌面控制或语音输入时按需使用，CLI 与自动化测试零弹窗；隐私黑名单在 `ScreenCaptureKit` 层直接剔除 1Password、钥匙串、Apple Passwords、Bitwarden；按 `Esc` 或移动鼠标立即夺权急停。 |

随时一键自检安全基线：

```bash
make check-security
./target/release/keel security-check
```

---

## CLI 速查与 `.keel.toml` 配置

<details>
<summary><strong>展开查看全部 <code>keel</code> 命令行参考</strong></summary>

```bash
# 守护进程、安全审计与双维度账单
keel daemon start | stop | status
keel security-check
keel memory
keel cost

# 仓库与 Worktree 隔离工作区
keel repo add <path> | ls | rm <repo_id>
keel wt create <repo_id> <name> [--agent claude|codex|gemini|opencode|aider|acp|shell|custom] [--base main]
keel wt ls | conflicts [repo_id] | sync <wt_id> [--strategy rebase|merge] | archive <wt_id>
keel attach <session_id>                  # 终端直连后台 PTY（Ctrl+] 脱离，任务不中断）

# 多 Agent 赛马与 PR / CI 交付闭环
keel race create <repo_id> --prompt "..." --agents claude,codex --verify "cargo test"
keel race status [race_id] | verify <race_id> | pick <race_id> <winner_wt_id>
keel pr create <wt_id> [--title "..."] [--draft] | checks <wt_id> | fix-ci <wt_id>

# 指令排队、生态 Agent 探测与零污染时光机
keel agents [--repo <repo_id>]
keel queue add <session_id> "<prompt>" [--now] | ls <session_id> | promote <id> | rm <id> | clear <session_id>
keel checkpoint create <wt_id> [--label "..."] | ls <wt_id> | diff <id> [--vs-working] | restore <id> | rm <id>

# Chrome Design Mode 按需配对网关
keel design status | on | off

# Personal Bot、定时巡逻、远程通道与 KeelDive 桌面臂
keel bot chat "<消息>" | history [--limit 20] | soul | memory [--show | --append "<记忆>"]
keel bot config [--provider local_cli|anthropic|gemini|ollama|custom_http|deterministic] [--model ...] [--api-key-env ...]
keel bot patrol create <名称> --prompt "..." [--interval 30] [--notify] | ls | run <id> | toggle <id> --enabled true|false | rm <id>
keel channel add <名称> --kind telegram|feishu|generic_webhook [--token-env ...] [--webhook-env ...] [--secret-env ...] [--chat-ids ...] [--poll] | ls | test <id> | rm <id>
keel dive status | observe [--screenshot] | run --kind focus_app --app Safari [--execute] | abort | audit
```

</details>

<details>
<summary><strong>展开查看项目级可选 <code>.keel.toml</code> 配置模板</strong></summary>

完整模板见 [`.keel.toml.example`](.keel.toml.example)：

```toml
[worktree]
base_dir = ".keel/worktrees"
auto_prune = false
cow_paths = ["node_modules"]          # macOS APFS clonefile / Linux reflink 克隆白名单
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

# 可选：自定义 CLI Agent 预设（由 `keel agents` 自动探测展示）
# [[agents.presets]]
# id = "my-custom-agent"
# display_name = "My Custom Agent"
# command = ["my-agent-cli", "--interactive"]
# resume_arg = "--resume"
```

</details>

---

## 仓库目录结构

```text
keel/
├── .github/workflows/ci.yml   # 三路并行 CI：Rust (Linux) · Web/扩展 · macOS 原生 (Swift 6.2)
├── Cargo.toml                 # Rust Workspace 根配置
├── Makefile                   # build-daemon / build-web / build-macos / bundle-app / test / check-security
├── scripts/bundle_macos.sh    # 组装便携 build/Keel.app（含 Info.plist 权限声明与 Ghostty 资源包）
├── .keel.toml.example         # 项目级配置模板
├── docs/assets/               # Retina 高清界面实拍截图
├── crates/
│   ├── keel-protocol/         # 9B 二进制帧协议、73 个 JSON-RPC 方法、16 类推送事件与 ACP 模型
│   ├── keel-daemon/           # Rust 控制面（UDS、PTY、libproc、gix/CoW、成本解析、Bot、巡逻、DiveBridge）
│   └── keel-cli/              # 命令行伴侣工具（`keel`）
├── apps/
│   ├── macos/                 # Swift 6 / AppKit 原生壳（`KeelCore` + `KeelDive` + `KeelApp` + `KeelAppTests`）
│   └── web-ui/                # 离线 React 19 + TS + Vite + Tailwind v4 UI（看板 · Diff · 赛马 · Personal Agent）
└── extensions/
    └── chrome-design-mode/    # 零依赖 MV3 Chrome 伴侣扩展与 `node:test` 单元测试
```

---

## 测试与验收（**118 项自动化测试**）

```bash
# 一键串联运行全部 4 套测试（Rust 79 + Web 构建 + Swift 35 + Chrome 扩展 4）
make test

# Rust 零警告严格检查
cargo clippy --workspace --all-targets -- -D warnings

# 打包后 Keel.app 无头自检
./build/Keel.app/Contents/MacOS/KeelApp --smoke-test
```

| 测试套件 | 用例数 | 核心覆盖范围 |
| :--- | :---: | :--- |
| **`keel-protocol` (Rust)** | **18** | 5 类二进制帧、1000 次交错压测、超 1 MiB 拒绝、73 方法 / 16 事件常量与全部领域/ACP 模型 |
| **`keel-daemon` 单元测试 (Rust)** | **42** | `.keel.toml` 校验、2 MiB 环形缓冲、`libproc`/`/proc` RSS 与端口、ANSI 剥离 Token/USD 解析（8 项）、PNG 魔数/体积校验、纯 Rust SHA-256 与 RFC 4231 HMAC-SHA256 飞书签名、Telegram 白名单、Personal Bot Mock 多步工具循环、SQLite CRUD |
| **`keel-daemon` 集成测试 (Rust)** | **19** | `test_01..test_19`：`0o600` UDS 与 0 端口审计、慢消费背压、APFS/reflink CoW 与 `.env` 隔离、PGID 零孤儿、真实 RSS 与重复 MCP、裸 `--force` 拦截、三层状态机与软休眠、红笔漂移回传、赛马门禁与胜者清场、冲突雷达与自动 `--abort` 同步、PR/CI 修复闭环、Steering Queue 自动派发、零污染快照时光机、Token 成本融合、Design Mode 配对、Personal Bot 记忆编排、巡逻与远程通道 Mock、Bot+Dive+控制面单轮联动 |
| **`KeelAppTests` (Swift 6)** | **35** | `FrameCodec` 半包粘包、`ProtocolModels` 跨端对齐、`KeelSchemeHandler` 路径穿越与软链逃逸拦截、`TriageEngine` & `CommandPaletteMatcher`、`KeelDive` 风险策略 / AX 编号树 / `FrameChangeGate` / `PhysicalTakeoverGuard` / `DiveCoordinator` |
| **Chrome MV3 扩展 (`node:test`)** | **4** | CSS 选择器生成、计算样式过滤、HTML/XSS 清洗截断、`design.send_context` JSON-RPC 构造 |

---

## 常见问题与路线图

- **Xcode / Swift 版本要求**：`apps/macos` 依赖 Swift 6.2（`libghostty-spm 2.2+`），请确认 `xcode-select -p` 指向 Xcode 26+。
- **终端引擎兜底**：如需在无 GPU 渲染环境调试，设置 `KEEL_TERMINAL_BACKEND=swiftterm` 即可无缝切换至 `SwiftTerm`。
- **后续路线图**：签名公证版 macOS `.dmg` 安装包、Homebrew Cask（`brew install --cask keel`）、Daemon 层共享 MCP Server 代理彻底消除重复 MCP 内存开销，以及 Linux / Windows 桌面 GUI 支持。

欢迎提交 Issue、讨论与 Pull Request！

## 开源协议

基于 [MIT License](LICENSE) 开源。
