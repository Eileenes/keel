<div align="center">

<img src="docs/assets/keel-logo.png" alt="Keel Logo" width="96" height="96" />

# Keel

**The ~32 MB, Zero-Port Native macOS Personal Agent & Multi-Agent Coding Workbench.**

*Persistent Rust Daemon · Native `libghostty` Streaming Shell · `SOUL/MEMORY` Personal Bot · Vendor-Agnostic `KeelDive` Desktop Arm*

[![CI](https://github.com/Eileenes/keel/actions/workflows/ci.yml/badge.svg)](https://github.com/Eileenes/keel/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-emerald.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/Rust-1.88%2B-orange.svg)](Cargo.toml)
[![Swift](https://img.shields.io/badge/Swift-6.2%20%7C%20macOS%2014%2B-blue.svg)](apps/macos/Package.swift)
[![Zero Ports](https://img.shields.io/badge/Default%20Listening%20Ports-0-brightgreen.svg)](#security-permissions--privacy)

**English** | [简体中文](README.zh-CN.md)

</div>

<p align="center">
  <img src="docs/assets/01-workspace-kanban.png" alt="Keel Workspace Kanban, Dual Memory x Token Cost Ledger, Duplicate MCP Audit, and Cross-Worktree Conflict Radar" width="100%" />
</p>

---

## What It Feels Like to Use Keel

> Press **`Option+Space`** from any app and speak (using Apple-native speech, zero Whisper/OpenAI dependency): *"Check the error on my browser screen, spin up Claude Code and Codex in parallel worktrees to fix it with `cargo test`, and summarize the winning diff."*
>
> **Personal Bot** uses **`KeelDive`** to inspect the active window via numbered Accessibility elements (`#1, #2...`), dispatches **Coding Workers** into APFS-cloned isolated worktrees, warns you before merge if two branches touch the same file (**Conflict Radar**), runs your automated verification gate, lets you leave commit-anchored **Red-Pen Diff annotations** or **Time-Travel rollback** without touching `git log`, and ships a Draft PR — all while keeping **0 listening TCP/UDP ports** and letting you close the window without killing a single background agent.

---

## Why Keel?

Running 3–6 CLI coding agents in parallel exposes two real-world failure modes in current tools:

1. **Electron ADEs** burn **1–2 GB+ RAM** at idle, stutter under fast terminal logs, mutate `~/.claude` global configs, and open `localhost` HTTP/WS ports.
2. **Simple native wrappers** only swap the shell — leaving duplicate MCP servers and runaway dev servers opaque, tying PTY lifetimes to the GUI window, and going blind the moment a task leaves the terminal for a native macOS app.

### Measured Benchmarks (Apple Silicon macOS, Release Build)

| Metric | **Keel** | Typical Electron ADE |
| :--- | :---: | :---: |
| **`keel-daemon` idle RSS** | **~10.5 MiB** (12 MB binary) | 800 MB – 2 GB+ |
| **Full `Keel.app` bundle size** | **32 MB** (App + Daemon + CLI + Web UI + Ghostty) | 300 – 500 MB+ |
| **Default listening TCP/UDP ports** | **0** (`0o600` AF_UNIX + `keel-ui://` scheme) | 1+ local ports |
| **Global config mutation (`~/.claude`)** | **0 files touched** (ephemeral `/tmp/keel-hooks-*`) | Edits global config |
| **Close window / reopen** | **Agents keep running** + 2 MiB silent replay | Often resets / needs tmux |
| **Remote Linux offload** | **Native** (`ssh -N -L` remote UDS tunnel) | Desktop-bound |

### Honest Positioning vs. Alternatives

| Dimension | Electron ADEs (Orca / Conductor / Mira) | Native Ghostty Shells (cmux / Zentty) | Rust Daemon + TUI (Herdr) | **Keel** |
| :--- | :---: | :---: | :---: | :---: |
| 120fps `libghostty` streaming terminal | No (`xterm.js`) | Yes | TUI only | **Yes (`InMemoryTerminalSession`)** |
| Window-close persistence & Linux offload | Partial | Local-bound | Yes | **Yes (Rust Daemon + SSH UDS)** |
| Real Process-Tree RSS, Duplicate MCP & USD Ledger | No | No | No | **Yes (`libproc` / `/proc` + parser)** |
| Verified Race, Conflict Radar & Time-Travel Checkpoints | Partial | No | No | **Yes (Hidden Git refs + `verify_cmd`)** |
| Red-Pen Diff, PR Creation & CI-Failure-to-Agent Loop | Yes | Partial | No | **Yes (Single `WKWebView`, `keel-ui://`)** |
| Personal Bot (`SOUL/MEMORY`) + Zero-Port Telegram/Feishu | Partial (Orca Bot) | No | No | **Yes (Dual-track, zero OpenAI lock-in)** |
| Native Desktop Arm (`KeelDive`) & Zero-RAM Design Mode | Embedded Chromium | Embedded WebView | No | **Yes (Swift 6 AX Set-of-Mark + MV3 ext)** |
| Default listening TCP/UDP ports | 1+ | Varies | 0 | **0 (`0o600` UDS only)** |
| **Desktop GUI platform coverage** *(trade-off)* | macOS / Win / Linux | macOS only | All (TUI) | **macOS 14+ GUI · Linux headless Daemon/CLI** |
| **Distribution maturity** *(trade-off)* | Packaged installers | Packaged installers | Prebuilt binary | **Early v0.1 (build from source via `make`)** |

---

## Core Capabilities at a Glance

### 1. Zero-Port Core & Memory × Cost Governance
- **True C/S Separation**: `keel-daemon` owns all PTYs (`setsid`/PGID isolation + 2 MiB ring replay buffer), Git state, and SQLite persistence. `KeelApp` is a stateless viewer streaming raw bytes into `libghostty-spm`'s `InMemoryTerminalSession` (`receiveReplay` on reconnect).
- **Real Process-Tree RSS & Duplicate MCP Ledger**: Zero-fork macOS `libproc` (Linux `/proc`) tree walk splits RAM by **Agent / MCP / DevServer**, quantifies wasted memory from duplicate MCP servers across worktrees, guards **Safe Soft-Suspend** against killing active dev servers, and guarantees **PGID zero-orphan cleanup** on archive.
- **Streaming Token / USD Cost Parser**: Strips ANSI escapes from PTY streams (plus Hook/ACP JSON) to track real `input / output / cache` tokens and USD costs across Claude Code, Codex, Gemini CLI, and Aider.

### 2. Multi-Agent Coding Loop (Worktree → Race → Diff → Checkpoints → PR/CI)
- **Zero-Container APFS Worktrees**: Pure-Rust `gix` reads + native `git` writes (hard-blocking bare `git push --force`), macOS APFS `clonefile` CoW (`npm/yarn/bun` sub-50ms clone; smart skip for `pnpm` hardlinks, Python `.venv`, Rust `target/`), physical `.env` copies, and automatic `WORKTREE_PORT` allocation.
- **Cross-Worktree Conflict Radar & Auto-Abort Safe Sync**: Detects overlapping edits across active worktrees *before* merge (`worktree.conflict_radar`), and syncs `base_ref` with automatic `git rebase/merge --abort` rollback on collision.
- **Zero-Pollution Round Checkpoints & Time-Travel**: Snapshots tracked + untracked changes via an isolated temp `GIT_INDEX_FILE` into hidden `refs/keel/checkpoints/<wt_id>/<seq>` refs (**never pollutes `git log` or `git stash list`**), with reversible `BeforeRestore` backups.
- **Steering Queue & Multi-CLI Discovery**: Queue follow-up prompts while an agent is `Working` — auto-dispatched the moment it turns `Idle`/`Done`. Supports `Claude Code`, `Codex`, `Gemini CLI`, `OpenCode`, `Aider`, `ACP`, `Shell`, and custom `.keel.toml` presets.
- **Native Attention Triage**: `Cmd+K` floating command palette, `Cmd+J` urgency jump (`WaitingPermission > Error > Done > Annotations`), Dock badge, and `Cmd+Shift+S` bulk idle safe-suspend.

<p align="center">
  <img src="docs/assets/02-redpen-diff-checkpoints.png" alt="Red-Pen Inline Diff Annotations, Baseline Drift Warning, Checkpoints Time-Travel, and PR/CI Failure Feedback Bar" width="100%" />
</p>
<p align="center"><em>Red-Pen Inline Diff Review · <code>commit_hash</code> Drift Warning · Zero-Pollution Checkpoints · One-Click Commit/PR & CI-Failure-to-Agent Loop</em></p>

<p align="center">
  <img src="docs/assets/03-race-scorecard.png" alt="Multi-Agent Race Scorecard comparing Verify Gate PASS/FAIL, Peak RSS, Tokens, and USD Cost" width="100%" />
</p>
<p align="center"><em>Verified Multi-Agent Race Scorecard — Side-by-side Automated Verify Gate × Peak RSS × Token/USD Cost with One-Click Winner Merge & PGID Cleanup</em></p>

### 3. Personal Bot Coordinator (`SOUL.md` / `MEMORY.md`, Patrols & Remote Channels)
- **Durable Identity & Layered Memory**: Editable `SOUL.md` and `MEMORY.md` under `~/Library/Application Support/Keel/bot/`, backed by SQLite message & tool-call traces.
- **Dual-Track, Zero-OpenAI-Lock-In Brain**: Use locally installed CLIs (`claude`, `gemini`, `codex`) with **zero API keys**, OR connect **Anthropic Claude**, **Google Gemini**, **local Ollama**, or custom HTTP endpoints (saving only `api_key_env` variable names, never plaintext keys).
- **12 Built-In Dual-Arm Tools**: Orchestrates Coding Workers and `KeelDive` desktop actions in a single turn.
- **Patrol Scheduler & Zero-Port Remote Channels**: Automated recurring patrols + phone control via **Telegram Outbound Long-Polling** (strict `allowed_chat_ids` whitelist, **0 listening ports**), **Feishu/Lark HMAC-SHA256 Webhook**, and **Generic Signed Webhooks**.

<p align="center">
  <img src="docs/assets/04-personal-agent-bot.png" alt="Personal Agent Dashboard with Dual-Arm Tool Trace, Vendor-Agnostic Dual-Track Brain Config, and SOUL.md/MEMORY.md Editor" width="100%" />
</p>
<p align="center"><em>Personal Agent Dashboard — Dual-Arm Coding + KeelDive Tool Trace, Zero-OpenAI-Lock-In Brain Switcher, and Live <code>MEMORY.md</code> / <code>SOUL.md</code> Editor</em></p>

<p align="center">
  <img src="docs/assets/06-remote-channels.png" alt="Zero-Port Remote Channels Panel with Telegram Outbound Long-Polling Whitelist and Feishu HMAC-SHA256 Webhook" width="100%" />
</p>
<p align="center"><em>Zero-Port Remote Channels — Outbound Telegram Long-Polling (<code>allowed_chat_ids</code> Whitelist) & Feishu HMAC-SHA256 Signed Webhooks</em></p>

### 4. Vendor-Agnostic Native Desktop Arm (`KeelDive`) & Zero-RAM Chrome Design Mode
- **Brand-New Swift 6 `KeelDive` Engine** *(zero OpenAI dependency)*: Combines bounded `AXUIElement` **Set-of-Mark (`#1, #2...`)** UI trees + `ScreenCaptureKit` privacy-excluded capture (auto-hides 1Password, Keychain, Apple Passwords, Bitwarden) + `FrameChangeGate` MAD diffing + `CGEvent` Unicode executor + click-through `DiveOverlayWindow` Dry-Run previews + **`Esc`/mouse `PhysicalTakeoverGuard`**.
- **Global Voice Floating Bar (`Option+Space`)**: Summon Personal Bot from any macOS app with **Apple-native `SFSpeechRecognizer`** voice input (zero Whisper/OpenAI dependency).
- **Zero-RAM Chrome Design Mode (`extensions/chrome-design-mode/`)**: Load the zero-dependency MV3 Chrome extension into your regular Chrome, toggle Keel's opt-in gateway ON (32B random pairing token), click any DOM element to send CSS selector + computed styles + sanitized HTML + temp PNG screenshot to your agent, then toggle OFF back to **0 ports**.

<p align="center">
  <img src="docs/assets/05-keeldive-desktop-arm.png" alt="KeelDive Native macOS Desktop Arm with AX Set-of-Mark Elements, Dry-Run Preview Controls, and Audit Log" width="100%" />
</p>
<p align="center"><em>KeelDive Native Desktop Arm — Live Permission Status, Privacy Blacklist, AX Set-of-Mark Tree (<code>#1..#N</code>), Dry-Run Testing, and Audit Log</em></p>

---

## Step-by-Step User Guide

### Step 1: Build & Launch

**Prerequisites**: macOS 14+ with Xcode 26 / Swift 6.2+ (for `KeelApp`), Rust 1.88+, Node.js 22+ & pnpm 10+. *(Linux users only need Rust 1.88+ to run `keel-daemon` + `keel` CLI.)*

```bash
git clone https://github.com/Eileenes/keel.git
cd keel

# Build release daemon, CLI, Web UI, macOS app, and assemble build/Keel.app (~32 MB)
make bundle-app

# Launch the native macOS workbench
open build/Keel.app
```

> **Try the full UI in any browser first (Zero Setup Mock Mode)**:
> ```bash
> cd apps/web-ui && pnpm install && pnpm dev
> ```
> Outside `WKWebView`, Keel automatically runs an interactive demo engine across all 4 views (**Kanban**, **Red-Pen Diff**, **Race Scorecard**, and **Personal Agent**).

> **Switch Terminal Renderer**: Defaults to `libghostty-spm`. To run with the built-in `SwiftTerm` fallback:
> ```bash
> KEEL_TERMINAL_BACKEND=swiftterm ./build/Keel.app/Contents/MacOS/KeelApp
> ```

---

### Step 2: Daily Multi-Agent Coding Workflow

1. **Add a Git repository**: Click **`+ 仓库`** (`⌘O`) in the sidebar (or run `keel repo add /path/to/repo`).
2. **Spin up isolated Worktrees or a Multi-Agent Race**:
   - Press `⌘N` to create a worktree with automatic `WORKTREE_PORT`, APFS-cloned `node_modules`, and physical `.env` copy.
   - Or open **多 Agent 赛马评审台** → **发起新赛马**, enter one prompt + select multiple CLIs (`Claude Code` + `Codex` + `Gemini CLI`) + a verification command (`cargo test` / `pnpm test`).
3. **Steer without interrupting**: While an agent is `Working`, type follow-up instructions into the bottom **Steering Queue** bar — Keel auto-dispatches them in order once the agent hits `Idle`/`Done`.
4. **Stay on top of 5–10 parallel agents**: Press **`⌘J`** to cycle through agents that need you (`WaitingPermission > Error > Done`), or check the **Conflict Radar** banner if two branches edit the same file.
5. **Review, Time-Travel, and Ship**:
   - Switch to **红笔 Diff 审阅** (`⌘2` / `⌘3` split): click any diff line (Shift+click for ranges) to leave red-pen annotations → click **打回 Agent 修复** (Keel auto-takes a zero-pollution Checkpoint first!).
   - If a follow-up edit breaks working code, open **时光机 / 轮次快照 (Checkpoints)** and click **回滚到此轮次**.
   - Click **提交 Commit** → **创建 PR** (uses safe `--force-with-lease`) → if GitHub Actions fails, click **CI 检查** → **回灌 CI 失败给 Agent**.
6. **Keep RAM low**: Click **休眠空闲** (`⇧⌘S`) to safely soft-suspend idle agents (active dev servers are automatically protected), or archive completed worktrees for guaranteed PGID zero-orphan cleanup.

---

### Step 3: Using Personal Agent & `KeelDive`

1. **Configure your Brain (Dual-Track, Zero OpenAI Lock-In)**:
   - Open the **Personal Agent** tab → **记忆与大脑** (or `keel bot config`).
   - **Track 1 (Zero Key)**: Select `Local CLI 免 Key` and pick your installed `claude`, `gemini`, or `codex` CLI.
   - **Track 2 (BYOK / Local Model)**: Export an environment variable in your shell before starting `keel-daemon`, then reference **only the variable name** in Keel:
     ```bash
     # Example: Anthropic Claude
     export ANTHROPIC_API_KEY="sk-ant-..."
     ./target/release/keel bot config --provider anthropic --model claude-sonnet-4-5 --api-key-env ANTHROPIC_API_KEY

     # Example: Google Gemini
     export GEMINI_API_KEY="AIza..."
     ./target/release/keel bot config --provider gemini --model gemini-2.5-pro --api-key-env GEMINI_API_KEY

     # Example: 100% Local Ollama (no key needed)
     ./target/release/keel bot config --provider ollama --api-base http://127.0.0.1:11434 --model qwen2.5:14b
     ```
2. **Customize Personality & Memory**: Edit `SOUL.md` (rules/style) and `MEMORY.md` (long-term facts) directly in the UI or at `~/Library/Application Support/Keel/bot/`.
3. **Summon from Anywhere**: Press **`Option+Space`** (or **`⇧⌘L`**) in any macOS app to open the floating bar, click **🎙** for Apple-native voice input, and issue cross-app + coding instructions.
4. **Desktop Control Safety (`KeelDive`)**:
   - First-time desktop use requires granting **Accessibility** and **Screen Recording** to `Keel.app` in *System Settings → Privacy & Security*.
   - Keep **Dry-Run 安全预览** enabled to preview target bounding boxes before real clicks; press **`Esc`** or move your mouse physically at any instant to trigger **`PhysicalTakeoverGuard`** emergency abort.

---

### Step 4: Remote Control from Your Phone (Zero Listening Ports)

**Option A — Telegram Bidirectional Control (0 Listening Ports via Long-Polling)**:
```bash
# 1. Create a bot via @BotFather and export its token in your shell
export KEEL_TG_TOKEN="123456:ABC-..."

# 2. Register with a STRICT chat_id whitelist (empty whitelist rejects everyone!)
./target/release/keel channel add my-tg \
  --kind telegram \
  --token-env KEEL_TG_TOKEN \
  --chat-ids 10086001 \
  --poll

# 3. Test connectivity and create a scheduled patrol
./target/release/keel channel test <channel_id>
./target/release/keel bot patrol create morning-audit \
  --prompt "Scan conflicts, duplicate MCP memory waste, and cost summary" \
  --interval 60 --notify
```

**Option B — Feishu / Lark Custom Bot Webhook (HMAC-SHA256 Signed)**:
```bash
export KEEL_FEISHU_URL="https://open.feishu.cn/open-apis/bot/v2/hook/..."
export KEEL_FEISHU_SECRET="your-signing-secret"
./target/release/keel channel add feishu-dev \
  --kind feishu \
  --webhook-env KEEL_FEISHU_URL \
  --secret-env KEEL_FEISHU_SECRET
```

---

### Step 5: Zero-RAM Chrome Design Mode (3 Steps)

1. Open `chrome://extensions` in Google Chrome → enable **Developer Mode** → click **Load unpacked** → select `keel/extensions/chrome-design-mode`.
2. In Keel, click the top **`0 监听端口`** shield (or run `./target/release/keel design on`) to turn ON the temporary loopback gateway and copy its `127.0.0.1:<port>` + 32-byte pairing token into the Chrome extension popup.
3. Pick a target Worktree, click **拾取页面元素**, click any UI element on your page, enter your visual edit instruction, and send. When finished, toggle OFF (`keel design off`) to immediately return to **0 listening ports**.

---

### Step 6: Offload Heavy Worktrees to a Remote Linux Machine

```bash
# 1. On your 64 GB Linux workstation: build & start keel-daemon (no GUI needed)
cargo build --release -p keel-daemon -p keel-cli
./target/release/keel-daemon --socket ~/.local/share/keel/keel.sock

# 2. On your MacBook: open Keel -> menu "远程主机 -> 配置 SSH 远程 Daemon 隧道 (⇧⌘R)"
#    Enter your SSH alias (e.g. dev-linux) and remote socket path ~/.local/share/keel/keel.sock.
#    Keel manages `ssh -N -L` automatically and streams 120fps Ghostty + Diffs locally!
```

---

## macOS Keyboard Shortcuts

| Shortcut | Action |
| :--- | :--- |
| **`Option + Space`** / **`⇧⌘L`** | Summon Global Personal Agent Floating Bar (from any app, with Apple voice input) |
| **`⌘K`** | Open Floating Fuzzy Command Palette |
| **`⌘J`** | Jump to Next "Needs You" Agent (`WaitingPermission > Error > Done > Annotations`) |
| **`⇧⌘S`** | Bulk Safe-Suspend All Idle Agents (skips active Dev Servers) |
| **`⌘1` / `⌘2` / `⌘3`** | Switch View: Native Terminal / Web Workbench / Split (Terminal + Diff) |
| **`⌘O` / `⌘N`** | Add Git Repository / Create Isolated Worktree |
| **`⌘T`** | Focus Active Native Terminal |
| **`⇧⌘R`** | Configure Remote Linux SSH UDS Tunnel |
| **`Esc`** | Emergency Abort `KeelDive` Desktop Control / Dismiss Floating Panels |

---

## System Architecture

```mermaid
flowchart TB
    User["Developer: Keyboard · Apple Voice (Option+Space) · Telegram · Feishu · CLI"]

    subgraph macOS["KeelApp — Native macOS Hybrid Shell (Swift 6 / AppKit)"]
        FloatBar["GlobalFloatingBarPanel (Option+Space · SFSpeechRecognizer)"]
        Palette["CommandPalettePanel (Cmd+K) & TriageEngine (Cmd+J · Dock Badge)"]
        Sidebar["NSOutlineView Sidebar (State · Real RSS · Cost · MCP · Conflict Alerts)"]
        Terminal["TerminalSurfaceView (libghostty-spm InMemoryTerminalSession / SwiftTerm)"]
        WebView["Single WKWebView (Kanban · Red-Pen Diff · Race · Personal Agent)"]
        Scheme["KeelSchemeHandler (keel-ui:// Zero-Port Offline Loader)"]
        Dive["KeelDive Desktop Arm (AX Set-of-Mark · ScreenCaptureKit · CGEvent · Esc Guard)"]
        UdsCli["UdsClient (AF_UNIX 9B Binary Frame Codec) & SshTunnelManager"]

        FloatBar --> UdsCli
        Palette --> UdsCli
        Sidebar --> UdsCli
        Terminal --> UdsCli
        WebView --> Scheme
        WebView --> UdsCli
        Dive <-->|"Reverse UDS event.dive_command"| UdsCli
    end

    Chrome["Chrome MV3 Design Mode Extension\n(Zero Resident RAM · Opt-in WS)"]
    Phone["Telegram (Outbound Long-Poll)\nFeishu / Generic Webhook"]

    User --> FloatBar
    User --> Phone
    UdsCli <-->|"0o600 AF_UNIX Local UDS\nor SSH -L Remote Linux Tunnel\nRPC(0x01) · PTY(0x02/0x03/0x04) · Heartbeat(0x05)"| UdsSrv

    subgraph Daemon["keel-daemon — Cross-Platform Rust Control Plane (~10.5 MiB RSS)"]
        UdsSrv["UDS Multiplexing Server (1 MiB Cap · Backpressure)"]
        Bot["PersonalBotEngine (SOUL/MEMORY · 12 Tools · Dual-Track Brain)"]
        Patrol["PatrolScheduler & ChannelBridge (SHA-256/HMAC · 0-Port Long-Poll)"]
        DiveBridge["DiveBridge (UDS Executor Proxy & Audit Logs)"]
        PtyMgr["PTY Manager (portable-pty · setsid/PGID · 2 MiB Ring Replay)"]
        ProcMon["Process Monitor (macOS libproc / Linux /proc · Duplicate MCP Audit)"]
        Cost["CostTracker (Zero-Regex ANSI Parser · Token/USD Ledger)"]
        WtEng["Worktree Engine (gix · APFS/reflink CoW · Conflict Radar · Checkpoints · PR/CI)"]
        Tracker["3-Layer Tracker (Temp Hooks · ACP · vt100/OSC · Steering Queue)"]
        Store["SQLite WAL Store (Worktrees · Annotations · Queue · Checkpoints · Costs · Bot)"]
        Race["Race Manager (Parallel Spawn · verify_cmd Gate · Merge & Clean)"]
        ExtGw["Extension Gateway (OFF by Default · 32B Pairing Token)"]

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

    Chrome -.->|"Opt-in 127.0.0.1:0\n32B Token + Origin Check"| ExtGw
    Phone <-->|"Outbound HTTPS Only (0 Ports)"| Patrol
```

---

## Security, Permissions & Privacy

| Boundary | Guarantee |
| :--- | :--- |
| **Network Exposure** | **0 listening TCP/UDP ports by default**. Local IPC uses `0o600` AF_UNIX; Web UI loads via `keel-ui://` with path-traversal & symlink-escape checks; Telegram uses outbound Long-Polling. |
| **Opt-In Design Gateway** | Disabled by default (`0` ports). When explicitly toggled ON, binds `127.0.0.1:0` with a random 32-byte pairing token, constant-time comparison, and strict `Host`/`Origin` enforcement; closes immediately on OFF. |
| **Secrets & Config Hygiene** | Never edits `~/.claude` or global CLI configs. API keys, Telegram tokens, and Webhook secrets are referenced **only by env var name** (`api_key_env`, `token_env`, `signing_secret_env`) — rejected if plaintext secrets are passed. |
| **Git & File Guardrails** | Bare `git push --force` is rejected in code (must use `--force-with-lease`). `.env` files are physically copied, never symlinked. Checkpoints use hidden refs (`refs/keel/checkpoints/*`) and clean up on archive. |
| **`KeelDive` OS Permissions** | Accessibility, Screen Recording, and Microphone/Speech are **never requested during CLI/test runs** and are only used when you invoke desktop automation or voice input. Privacy blacklist automatically excludes 1Password, Keychain Access, Apple Passwords, and Bitwarden at the `ScreenCaptureKit` layer; `Esc` or mouse motion aborts immediately. |

Audit your live instance anytime:

```bash
make check-security
./target/release/keel security-check
```

---

## CLI Reference & `.keel.toml`

<details>
<summary><strong>Click to expand full <code>keel</code> CLI command reference</strong></summary>

```bash
# Daemon & Security
keel daemon start | stop | status
keel security-check
keel memory
keel cost

# Repositories & Worktrees
keel repo add <path> | ls | rm <repo_id>
keel wt create <repo_id> <name> [--agent claude|codex|gemini|opencode|aider|acp|shell|custom] [--base main]
keel wt ls | conflicts [repo_id] | sync <wt_id> [--strategy rebase|merge] | archive <wt_id>
keel attach <session_id>                  # Raw TTY attach over UDS (Ctrl+] to detach)

# Multi-Agent Race & PR / CI Loop
keel race create <repo_id> --prompt "..." --agents claude,codex --verify "cargo test"
keel race status [race_id] | verify <race_id> | pick <race_id> <winner_wt_id>
keel pr create <wt_id> [--title "..."] [--draft] | checks <wt_id> | fix-ci <wt_id>

# Steering Queue, Agents & Zero-Pollution Checkpoints
keel agents [--repo <repo_id>]
keel queue add <session_id> "<prompt>" [--now] | ls <session_id> | promote <id> | rm <id> | clear <session_id>
keel checkpoint create <wt_id> [--label "..."] | ls <wt_id> | diff <id> [--vs-working] | restore <id> | rm <id>

# Chrome Design Mode Gateway (Opt-In)
keel design status | on | off

# Personal Bot, Patrols, Remote Channels & KeelDive
keel bot chat "<message>" | history [--limit 20] | soul | memory [--show | --append "<note>"]
keel bot config [--provider local_cli|anthropic|gemini|ollama|custom_http|deterministic] [--model ...] [--api-key-env ...]
keel bot patrol create <name> --prompt "..." [--interval 30] [--notify] | ls | run <id> | toggle <id> --enabled true|false | rm <id>
keel channel add <name> --kind telegram|feishu|generic_webhook [--token-env ...] [--webhook-env ...] [--secret-env ...] [--chat-ids ...] [--poll] | ls | test <id> | rm <id>
keel dive status | observe [--screenshot] | run --kind focus_app --app Safari [--execute] | abort | audit
```

</details>

<details>
<summary><strong>Click to expand optional per-repository <code>.keel.toml</code> configuration</strong></summary>

See [`.keel.toml.example`](.keel.toml.example) for a copy-ready template:

```toml
[worktree]
base_dir = ".keel/worktrees"
auto_prune = false
cow_paths = ["node_modules"]          # macOS APFS clonefile / Linux reflink whitelist
copy_files = [".env", ".env.local"]   # Physical isolated copies (never symlinks)
dep_strategy = "auto"                 # auto | cow_only | disabled

[ports]
range_start = 14000
range_end = 14999
step = 10
env_var = "WORKTREE_PORT"

[verify]
command = "cargo test --workspace"    # Automated verification gate for races
timeout_sec = 120

[hooks]
post_create = ""
pre_archive = ""
pre_merge = ""

# Optional custom CLI agent presets discovered by `keel agents`
# [[agents.presets]]
# id = "my-custom-agent"
# display_name = "My Custom Agent"
# command = ["my-agent-cli", "--interactive"]
# resume_arg = "--resume"
```

</details>

---

## Repository Structure

```text
keel/
├── .github/workflows/ci.yml   # 3-job CI: Rust (Linux) · Web/Extension · macOS Native (Swift 6.2)
├── Cargo.toml                 # Rust workspace root
├── Makefile                   # build-daemon, build-web, build-macos, bundle-app, test, check-security
├── scripts/bundle_macos.sh    # Assembles portable build/Keel.app (with Info.plist & Ghostty bundle)
├── .keel.toml.example         # Per-repository config template
├── docs/assets/               # Retina UI screenshots
├── crates/
│   ├── keel-protocol/         # Shared 9B binary frame codec, 73 JSON-RPC methods, 16 events, ACP models
│   ├── keel-daemon/           # Rust control plane (UDS, PTY, libproc, gix/CoW, CostTracker, Bot, Patrols, DiveBridge)
│   └── keel-cli/              # Companion CLI (`keel`)
├── apps/
│   ├── macos/                 # Swift 6 / AppKit shell (`KeelCore` + `KeelDive` + `KeelApp` + `KeelAppTests`)
│   └── web-ui/                # Offline React 19 + TS + Vite + Tailwind v4 UI (Kanban · Diff · Race · Personal Agent)
└── extensions/
    └── chrome-design-mode/    # Zero-dependency MV3 Chrome companion extension + node:test suite
```

---

## Testing & Verification (**118 Automated Tests**)

```bash
# Run all 4 test suites in one command
make test

# Strict Rust lint check
cargo clippy --workspace --all-targets -- -D warnings

# Headless smoke test on packaged Keel.app
./build/Keel.app/Contents/MacOS/KeelApp --smoke-test
```

| Suite | Count | Covered Invariants |
| :--- | :---: | :--- |
| **`keel-protocol` (Rust)** | **18** | 5 binary frame types, 1,000-msg interleaved stress, >1 MiB frame rejection, 73 RPC methods / 16 events, all domain & ACP models |
| **`keel-daemon` unit (Rust)** | **42** | `.keel.toml` validation, 2 MiB ring buffer, `libproc`/`/proc` RSS & ports, ANSI-stripping Token/USD parser (8 tests), PNG magic/size Design Mode bridge, SHA-256 / RFC 4231 HMAC-SHA256 Feishu/Webhook signing, Telegram whitelist, Personal Bot multi-step mock HTTP loop, SQLite CRUD |
| **`keel-daemon` integration (Rust)** | **19** | `test_01..test_19`: `0o600` UDS & 0-port audit, slow-consumer backpressure, APFS/reflink CoW + `.env` isolation, PGID zero-orphan cleanup, real RSS & Duplicate MCP grouping, `--force` push block, 3-layer tracker & safe soft-suspend, red-pen drift & dispatch, verified race & winner cleanup, Conflict Radar & auto-`--abort` sync, PR/CI fix loop, Steering Queue auto-dispatch, zero-pollution Checkpoints & Time-Travel, Token/USD race fusion, Design Mode WS pairing, Personal Bot memory & tools, Patrols & Telegram/Feishu mock servers, Bot + Dive + Control-Plane single-turn bridge |
| **`KeelAppTests` (Swift 6)** | **35** | `FrameCodec` partial/coalesced frames, `ProtocolModels` parity, `KeelSchemeHandler` path-traversal/symlink-escape security, `TriageEngine` & `CommandPaletteMatcher`, `KeelDive` safety policy / AX Set-of-Mark / `FrameChangeGate` / `PhysicalTakeoverGuard` / `DiveCoordinator` |
| **Chrome MV3 Extension (`node:test`)** | **4** | CSS selector generation, computed style filtering, HTML/XSS sanitization, JSON-RPC `design.send_context` payload |

---

## Troubleshooting & Roadmap

- **Xcode / Swift version**: `apps/macos` uses Swift 6.2 (`libghostty-spm 2.2+`). Ensure `xcode-select -p` points to Xcode 26+.
- **Terminal fallback**: If testing without Ghostty GPU rendering, run with `KEEL_TERMINAL_BACKEND=swiftterm`.
- **Roadmap**: Signed/notarized macOS `.dmg` releases, Homebrew cask (`brew install --cask keel`), shared daemon-level MCP proxy pooling to eliminate duplicate MCP RAM automatically, and cross-platform Linux/Windows desktop GUI.

Contributions, issues, and PRs are warmly welcome!

## License

MIT License — see [LICENSE](LICENSE).
