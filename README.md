<div align="center">

<img src="docs/assets/keel-logo.png" alt="Keel Logo" width="92" height="92" />

# Keel

**A 32 MB, zero-port native macOS command center for running multiple AI coding agents in parallel — plus a vendor-agnostic Personal Bot that sees your screen and answers from your phone.**

*Persistent Rust Daemon (~10.5 MiB) · Native 120fps `libghostty` · Real Process-Tree RSS & USD Ledger · `SOUL/MEMORY` Personal Bot · Swift 6 `KeelDive` Desktop Arm*

[![CI](https://github.com/Eileenes/keel/actions/workflows/ci.yml/badge.svg)](https://github.com/Eileenes/keel/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-zinc.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/Rust-1.88%2B-orange.svg)](Cargo.toml)
[![Swift](https://img.shields.io/badge/Swift-6.2%20%7C%20macOS%2014%2B-blue.svg)](apps/macos/Package.swift)
[![Zero Ports](https://img.shields.io/badge/Default%20Listening%20Ports-0-brightgreen.svg)](#security-permissions--privacy)

**English** | [简体中文](README.zh-CN.md)

</div>

<p align="center">
  <a href="https://github.com/Eileenes/keel/blob/main/docs/assets/keel-intro.mp4">
    <img src="docs/assets/keel-demo.gif" alt="Keel 24-second product walkthrough demo" width="100%" />
  </a>
</p>

<p align="center">
  <a href="https://github.com/Eileenes/keel/blob/main/docs/assets/keel-intro.mp4"><strong>▶ Watch Full 1080p 30fps Product Intro Video (24s · MP4)</strong></a>
  &nbsp;·&nbsp;
  <a href="#quick-start-install-in-one-command">Quick Install</a>
  &nbsp;·&nbsp;
  <a href="#6-things-that-make-keel-different">What Makes Keel Different</a>
  &nbsp;·&nbsp;
  <a href="#interface-tour">Screenshots</a>
</p>

---

## What Is Keel?

If you run **Claude Code**, **Codex**, **Gemini CLI**, **OpenCode**, or **Aider** every day, you quickly hit a wall: opening 4–6 terminal tabs turns into a mess of conflicting Git edits, runaway background MCP servers eating 6 GB RAM, forgotten permission prompts, and lost state the moment you close a window.

**Keel is NOT another cloud IDE and does NOT sell an AI subscription.** It is a **native macOS desktop control center** built on a tiny Rust daemon (`~10.5 MiB`) that wraps the CLI coding agents you already pay for and adds two layers that belong together:

1. **Multi-Agent Coding Workbench** — Spins up isolated APFS Git worktrees in milliseconds, streams 120fps native `libghostty` terminals that survive closing the window, audits real process-tree RAM & Token USD costs, races multiple agents against a real test gate, and lets you review Red-Pen Diffs, Time-Travel rollback, merge locally, or ship PRs + auto-fix failing CI.
2. **Personal Agent & Native Desktop Arm (`KeelDive`)** — Press **`Option+Space`** from any macOS app (with Apple-native voice input) or message your **Telegram / Feishu** bot from your phone. Your durable `SOUL.md / MEMORY.md` coordinator can inspect your screen via native macOS Accessibility elements (`#1..#N`), orchestrate coding workers, run scheduled patrols, and report back — **with zero OpenAI lock-in and 0 listening ports**.

---

## 6 Things That Make Keel Different

Why build Keel instead of just using an Electron ADE (Orca / Mira / Conductor) or a plain terminal multiplexer (cmux / tmux)?

### 1. 32 MB Native Footprint + Window-Close Persistence + Remote Linux Offload
- **The problem**: Electron agent workspaces routinely burn **1–2 GB RAM at idle** and ship 300–500 MB bundles; plain native terminal wrappers die or disconnect when you close the app or switch machines.
- **Keel's answer**: True C/S split. `keel-daemon` (~10.5 MiB idle RSS) owns every PTY (`setsid`/PGID isolation + 2 MiB ring replay buffer), Git state, and SQLite WAL store. `Keel.app` is a **32 MB** stateless Swift 6 + `libghostty` shell — close the window anytime, reopen to instant replay, or point it at a 64 GB Linux box over `ssh -N -L`.

### 2. Real Process-Tree Memory × Duplicate MCP Audit × Live USD Ledger
- **The problem**: Every worktree secretly spawns its own Agent + MCP servers + Dev Servers, quietly burning gigabytes of RAM and dollars of tokens with zero visibility.
- **Keel's answer**: Zero-fork macOS `libproc` (Linux `/proc`) tree walks split real RAM by **Agent / MCP / DevServer**, highlight **duplicate MCP instances wasting RAM**, protect active Dev Servers during **Safe Soft-Suspend**, guarantee **PGID zero-orphan cleanup** on archive, and parse real `input / output / cache` tokens & USD costs directly from PTY streams + Hook/ACP JSON.

### 3. Verified Multi-Agent Race + Cross-Branch Conflict Radar + Zero-Pollution Time-Travel
- **The problem**: Guessing which model handles a task best wastes time; parallel branches silently edit the same file until merge hell; `git stash` / extra commits clutter history when an agent breaks working code.
- **Keel's answer**: Run 2–4 agents in parallel against one automated **`verify_cmd` gate** (`cargo test` / `pnpm test`) and compare **PASS/FAIL × Peak RSS × Token USD** side-by-side before one-click merging the winner. **Conflict Radar** flags overlapping files *before* merge, and **Checkpoints** snapshot tracked + untracked files into hidden `refs/keel/checkpoints/*` refs without ever touching `git log` or `git stash list`.

### 4. Dual-Track Personal Bot — Zero OpenAI Lock-In
- **The problem**: Most "personal agent" desktops lock you into one vendor's API or require pasting plaintext keys into config files.
- **Keel's answer**: Track 1 reuses your already-logged-in local CLIs (`claude`, `gemini`, `codex`) with **zero extra API keys**; Track 2 plugs into **Anthropic Claude**, **Google Gemini**, **local Ollama**, or custom HTTP gateways while storing **only env var names** (`api_key_env`), never plaintext secrets. Backed by plain, editable `SOUL.md` & `MEMORY.md` files.

### 5. Native Swift 6 Desktop Arm (`KeelDive`) + Zero-RAM Chrome Design Mode
- **The problem**: Coding agents go blind outside the terminal, while embedding Chromium inside an ADE costs another 500 MB+ RAM.
- **Keel's answer**: `KeelDive` (built from scratch in Swift 6, zero OpenAI/OpenDive dependency) reads macOS `AXUIElement` trees as numbered **Set-of-Mark (`#1..#N`)** targets, excludes password managers (`1Password`, `Keychain`, `Apple Passwords`, `Bitwarden`) at the `ScreenCaptureKit` layer, previews clicks via transparent **Dry-Run overlays**, and aborts immediately on **`Esc` or mouse movement**. For web UI tweaks, a zero-dependency **Chrome MV3 extension** sends exact DOM selectors + computed styles + screenshots from your regular Chrome with **zero resident RAM**.

### 6. Zero Listening Ports by Default & Zero Config Mutation
- **The problem**: Local agent tools often open unauthenticated `localhost` HTTP/WebSocket ports and overwrite `~/.claude` global settings.
- **Keel's answer**: **0 listening TCP/UDP ports by default** (`0o600` AF_UNIX socket + `keel-ui://` offline scheme + outbound Telegram Long-Polling with strict `allowed_chat_ids` whitelist). Hooks live in ephemeral `/tmp/keel-hooks-*` files and vanish on exit — **0 files touched in `~/.claude`**.

### Measured Benchmarks & Honest Positioning

| Metric | **Keel** | Typical Electron ADE |
| :--- | :---: | :---: |
| **`keel-daemon` idle RSS** | **~10.5 MiB** (12 MB binary) | 800 MB – 2 GB+ |
| **Full `Keel.app` bundle size** | **32 MB** (App + Daemon + CLI + Web UI + Ghostty) | 300 – 500 MB+ |
| **Default listening TCP/UDP ports** | **0** (`0o600` AF_UNIX + `keel-ui://`) | 1+ local ports |
| **Global config mutation (`~/.claude`)** | **0 files touched** | Mutates global config |
| **Window close / reopen** | **Agents keep running** + 2 MiB replay | Often resets / needs tmux |

| Capability | Electron ADEs (Orca / Mira / Conductor) | Native Ghostty Shells (cmux / Zentty) | Rust TUI (Herdr) | **Keel** |
| :--- | :---: | :---: | :---: | :---: |
| 120fps `libghostty` streaming terminal | No (`xterm.js`) | Yes | TUI only | **Yes** |
| Window-close persistence & Linux offload | Partial | Local-bound | Yes | **Yes (Rust Daemon + SSH UDS)** |
| Process-Tree RSS + Duplicate MCP + USD Ledger | No | No | No | **Yes** |
| Verified Race + Conflict Radar + Hidden Checkpoints | Partial | No | No | **Yes** |
| Red-Pen Diff + Local Merge / PR + CI Fix Loop | Yes | Partial | No | **Yes** |
| Vendor-Agnostic Personal Bot + 0-Port Phone Control | Partial | No | No | **Yes** |
| Native Desktop Arm (`KeelDive`) + 0-RAM Design Mode | Embedded Chromium | Embedded WebView | No | **Yes** |
| Default listening TCP/UDP ports | 1+ | Varies | 0 | **0** |
| *Trade-off: Desktop GUI platforms* | Mac / Win / Linux | macOS only | All (TUI) | **macOS 14+ GUI · Linux Daemon/CLI** |

---

## Interface Tour

Every screen shares one minimal neutral-obsidian design language: single-line project tree, grouped task list by default, 1px hairlines, and high-contrast primary actions with zero badge clutter.

### 1. Workspace Overview — Grouped Worktrees, Approvals & One-Click Creation
Create isolated worktrees (`+ 新建 Worktree`), handle tool permission prompts in one click, inspect expandable process-tree RSS / duplicate MCP waste / conflict radar, queue follow-up prompts, or archive with guaranteed PGID zero-orphan cleanup.

<p align="center">
  <img src="docs/assets/01-workspace-kanban.png" alt="Keel Minimal Workspace Overview with Grouped Worktrees, Approvals, Conflict Radar, Memory & Cost Ledger, and New Worktree button" width="100%" />
</p>

### 2. Red-Pen Diff Review, Hidden Time-Travel Checkpoints & Merge / PR / CI Loop
Click any diff line (Shift+click for ranges) to leave commit-anchored red-pen annotations and dispatch them back to the agent. Browse hidden round checkpoints (`refs/keel/checkpoints/*`) to time-travel safely, inspect branch commit history (`git.log`), merge directly back to `main` (`--squash` optional), or ship a PR and feed failing GitHub Actions logs back to the agent.

<p align="center">
  <img src="docs/assets/02-redpen-diff-checkpoints.png" alt="Keel Red-Pen Diff Review with Inline Annotations, Time-Travel Checkpoints, Local Merge, PR, and CI Checks" width="100%" />
</p>

### 3. Verified Multi-Agent Race Scorecard
Pit Claude Code, Codex, Gemini CLI, or ACP against the exact same task and automated verification gate (`cargo test`, `pnpm test`, etc.). Compare **PASS/FAIL**, execution time, peak RSS, changed lines, and exact token USD cost in a clean 1px three-column matrix — then merge the winner and auto-archive losers in one click.

<p align="center">
  <img src="docs/assets/03-race-scorecard.png" alt="Keel Verified Multi-Agent Race Scorecard comparing ACP, Claude Code, and Codex CLI" width="100%" />
</p>

### 4. Personal Agent — Conversation-First Orchestration, Dual-Track Brain & `MEMORY.md`
Borderless single-line tool traces, unified rounded composer, compact dual-track brain switcher (Local CLI zero-key, Claude, Gemini, Ollama, Custom HTTP — zero OpenAI lock-in), and a full-height live `MEMORY.md` / `SOUL.md` editor.

<p align="center">
  <img src="docs/assets/04-personal-agent-bot.png" alt="Keel Personal Agent Conversation View with Collapsible Tool Traces, Dual-Track Brain, and MEMORY.md Editor" width="100%" />
</p>

### 5. `KeelDive` Native macOS Desktop Arm
Live Accessibility & Screen Recording readiness, privacy blacklist counter, numbered AX **Set-of-Mark (`#1..#6`)** UI tree, collapsible Dry-Run action tester, `Esc` emergency abort, and persistent audit trail.

<p align="center">
  <img src="docs/assets/05-keeldive-desktop-arm.png" alt="KeelDive Native macOS Desktop Arm with AX Set-of-Mark Elements and Audit Log" width="100%" />
</p>

### 6. Zero-Port Remote Channels (Telegram & Feishu)
Clean channel inventory with on-demand `+ 添加通道` form — outbound Telegram Long-Polling with strict `allowed_chat_ids` whitelist and Feishu HMAC-SHA256 signed webhooks, storing only env var names and opening **0 listening ports**.

<p align="center">
  <img src="docs/assets/06-remote-channels.png" alt="Keel Zero-Port Remote Channels Panel for Telegram Long-Polling and Feishu Webhooks" width="100%" />
</p>

---

## Quick Start (Install in One Command)

**Prerequisites**: macOS 14+ with Xcode 26 / Swift 6.2+ (for `Keel.app`), Rust 1.88+, Node.js 22+ & pnpm 10+. *(Linux servers only need Rust 1.88+ for headless `keel-daemon` + `keel` CLI.)*

```bash
git clone https://github.com/Eileenes/keel.git
cd keel

# Build Release daemon, CLI, Web UI, macOS app, install /Applications/Keel.app & link CLI to ~/.local/bin
make install-app

# Launch Keel
open /Applications/Keel.app
```

> **Want to preview the full UI in 10 seconds without compiling Rust/Swift?**
> ```bash
> cd apps/web-ui && pnpm install && pnpm dev
> ```
> Outside `WKWebView`, Keel runs an interactive demo engine covering repo registration, worktree creation/archiving, Red-Pen Diff & local merge, Race Scorecard, Personal Agent, and `KeelDive`.

> **Switch Terminal Backend**: Defaults to `libghostty-spm`. To run with the built-in `SwiftTerm` fallback:
> ```bash
> KEEL_TERMINAL_BACKEND=swiftterm /Applications/Keel.app/Contents/MacOS/KeelApp
> ```

---

## Daily Workflows

### Multi-Agent Coding Loop
1. **Add a repo**: Click **`+`** next to `项目` in the sidebar (`⌘O`), or run `keel repo add /path/to/repo`.
2. **Create isolated Worktrees or launch a Race**: Click **`+ 新建 Worktree`** (`⌘N`) — Keel automatically runs APFS CoW dependency cloning, copies `.env`, assigns `WORKTREE_PORT`, and launches your selected CLI agent. Or switch to **赛马** → **`+ 发起赛马`** to race multiple agents against a test command.
3. **Steer & Triage**: Queue next prompts while an agent is working (**Steering Queue**), press **`⌘J`** to jump straight to waiting permissions or completed runs, and watch **Conflict Radar** for cross-branch collisions.
4. **Review, Time-Travel & Ship**: Switch to **Diff**, click line numbers to leave red-pen annotations → **`打回 Agent`** (auto-creates a hidden Checkpoint first). Roll back anytime without polluting `git log`, then click **`Commit`** → **`合并`** (local merge to `main`) or **`PR`** → **`CI`** → **`回灌失败 CI`**.
5. **Reclaim RAM cleanly**: Click **`休眠空闲`** (`⇧⌘S`) to soft-suspend idle agents while protecting active Dev Servers, or click **Archive** on any row for PGID zero-orphan process-tree cleanup.

### Personal Bot, Voice Bar & Remote Phone Control
- **Global Voice Summon**: Press **`Option+Space`** (or **`⇧⌘L`**) in any macOS app and speak with Apple-native `SFSpeechRecognizer` (zero Whisper/OpenAI dependency).
- **Configure Brain (Zero OpenAI Lock-In)**:
  ```bash
  # Track 1: Zero API keys — reuse locally installed CLI
  keel bot config --provider local_cli --cli-agent claude

  # Track 2: BYOK / Local Ollama (references env var name only — never stores plaintext keys)
  export ANTHROPIC_API_KEY="sk-ant-..."
  keel bot config --provider anthropic --model claude-sonnet-4-5 --api-key-env ANTHROPIC_API_KEY

  export GEMINI_API_KEY="AIza..."
  keel bot config --provider gemini --model gemini-2.5-pro --api-key-env GEMINI_API_KEY

  keel bot config --provider ollama --api-base http://127.0.0.1:11434 --model qwen2.5:14b
  ```
- **Control from Telegram (0 Listening Ports via Outbound Long-Polling)**:
  ```bash
  export KEEL_TG_TOKEN="123456:ABC-..."
  keel channel add my-tg --kind telegram --token-env KEEL_TG_TOKEN --chat-ids 10086001 --poll
  keel bot patrol create morning-audit \
    --prompt "Scan conflicts, duplicate MCP memory waste, and cost summary" \
    --interval 60 --notify
  ```
- **Zero-RAM Chrome Design Mode**: Load `extensions/chrome-design-mode` in `chrome://extensions`, click the bottom-left **`Design Mode`** or **`0 监听端口`** shield in Keel to open the temporary loopback gateway with a 32-byte pairing token, pick any DOM element, and toggle OFF when done to return immediately to **0 ports**.
- **Offload to a Remote Linux Machine**: Run `keel-daemon` on Linux (`bash scripts/install.sh`), then open `远程主机 → 配置 SSH 远程 Daemon 隧道 (⇧⌘R)` in Keel on your Mac.

---

## Keyboard Shortcuts

| Shortcut | Action |
| :--- | :--- |
| **`Option + Space`** / **`⇧⌘L`** | Summon Global Personal Agent Floating Bar (with Apple-native voice input) |
| **`⌘K`** | Open Floating Fuzzy Command Palette |
| **`⌘J`** | Jump to Next "Needs You" Agent (`WaitingPermission > Error > Done > Annotations`) |
| **`⇧⌘S`** | Bulk Safe-Suspend All Idle Agents (automatically skips active Dev Servers) |
| **`⌘1` / `⌘2` / `⌘3`** | Switch View: Native Terminal / Web Workbench / Split (Terminal + Diff) |
| **`⌘O` / `⌘N`** | Register Git Repository / Create Isolated Worktree |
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
        WebView["Single WKWebView (Workspace · Diff · Race · Personal Agent)"]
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
        WtEng["Worktree Engine (gix · APFS/reflink CoW · Conflict Radar · Checkpoints · Merge/PR/CI)"]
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
| **Opt-In Design Gateway** | Disabled by default (`0` ports). When explicitly toggled ON, binds `127.0.0.1:0` with a random 32-byte pairing token, constant-time comparison, and strict `Host`/`Origin` checks; closes immediately on OFF. |
| **Secrets & Config Hygiene** | Never edits `~/.claude` or global CLI configs. API keys, Telegram tokens, and Webhook secrets are stored **only as env var names** (`api_key_env`, `token_env`, `signing_secret_env`) — plaintext secrets are rejected. |
| **Git & File Guardrails** | Bare `git push --force` is rejected in code (`--force-with-lease` only). `.env` files are physically copied, never symlinked. Checkpoints live under hidden refs (`refs/keel/checkpoints/*`) and clean up on archive. |
| **`KeelDive` OS Permissions** | Accessibility, Screen Recording, and Speech are **never requested during CLI/test runs**. Privacy blacklist automatically hides 1Password, Keychain Access, Apple Passwords, and Bitwarden at the `ScreenCaptureKit` layer; `Esc` or mouse motion aborts immediately. |

Verify your live instance anytime:

```bash
make check-security
keel security-check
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

## Testing & Verification (**120 Automated Tests**)

```bash
make test                                              # Rust + Web UI + Swift + Chrome Extension
cargo clippy --workspace --all-targets -- -D warnings  # Strict Rust lint check
./build/Keel.app/Contents/MacOS/KeelApp --smoke-test   # Packaged app headless smoke test
```

| Suite | Count | Covered Invariants |
| :--- | :---: | :--- |
| **`keel-protocol` (Rust)** | **18** | 9B binary frame codec, 1,000-msg interleaved stress, >1 MiB rejection, 73 RPC methods / 16 events, ACP models |
| **`keel-daemon` unit (Rust)** | **42** | `.keel.toml`, 2 MiB ring buffer, `libproc`/`/proc` RSS & ports, ANSI-stripping Token/USD parser, Design Mode PNG checks, SHA-256/HMAC-SHA256 signing, Telegram whitelist, Personal Bot tool loop, SQLite CRUD |
| **`keel-daemon` integration (Rust)** | **19** | `0o600` UDS & 0-port audit, backpressure, APFS/reflink CoW + `.env` isolation, PGID zero-orphan cleanup, duplicate MCP audit, `--force` push block, 3-layer tracker & safe suspend, red-pen drift & dispatch, verified race & winner cleanup, Conflict Radar & auto-`--abort` sync, PR/CI loop, Steering Queue, hidden Checkpoints, Design Mode pairing, Personal Bot, Patrols & Telegram/Feishu mock servers, single-turn Bot + Dive bridge |
| **`KeelAppTests` (Swift 6)** | **36** | `FrameCodec`, `ProtocolModels`, `KeelSchemeHandler` path-traversal security, `KeelBrandIcon` vector rendering, `TriageEngine`, `CommandPaletteMatcher`, `KeelDive` safety policy / AX Set-of-Mark / `FrameChangeGate` / `PhysicalTakeoverGuard` / `DiveCoordinator` |
| **Chrome MV3 Extension (`node:test`)** | **5** | CSS selector generation, computed style filtering, HTML/XSS sanitization, JSON-RPC payload, brand icon PNG integrity |

---

## Roadmap & License

- **Roadmap**: Signed/notarized macOS `.dmg` releases, Homebrew cask (`brew install --cask keel`), daemon-level shared MCP proxy pooling, and cross-platform Linux/Windows desktop GUI.
- **License**: MIT — see [LICENSE](LICENSE).
