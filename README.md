<div align="center">

# Keel

**Lightweight, Zero-Port, Process-Tree-Aware Personal Agent & Multi-Agent Coding Workbench**

*Persistent Rust Control-Plane Daemon · Native Swift/AppKit + `libghostty` Shell · Personal Bot (`SOUL.md`/`MEMORY.md`) · Vendor-Agnostic `KeelDive` Desktop Arm*

[![License: MIT](https://img.shields.io/badge/License-MIT-emerald.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/Rust-1.85%2B-orange.svg)](Cargo.toml)
[![Swift](https://img.shields.io/badge/Swift-6.2%20%7C%20macOS%2014%2B-blue.svg)](apps/macos/Package.swift)
[![Zero Ports](https://img.shields.io/badge/Listening%20TCP%2FUDP%20Ports-0-brightgreen.svg)](#security-by-default)

**English** | [简体中文](README.zh-CN.md)

</div>

---

## Why Keel?

Running 3–6 CLI coding agents (`Claude Code`, `Codex`, ACP agents) in parallel quickly exposes two real-world failure modes in current Agent Development Environments (ADEs):

1. **Heavy Electron shells** burn **1–2 GB+ RAM** at idle, drop frames under high-throughput terminal logs, mutate `~/.claude` global configs, and open local HTTP/WebSocket ports on `localhost`.
2. **Even "lightweight" native wrappers** often only swap the shell — leaving child process trees opaque (duplicate MCP servers + runaway dev servers eating 16 GB laptops alive) and tying live agent PTYs to the desktop window lifecycle so closing the app kills your agents.

**Keel** sits at the intersection of a **persistent cross-platform Rust daemon** and a **native macOS GPU-accelerated hybrid UI**:

| Metric (Measured on Apple Silicon macOS) | Keel (Release Build) | Typical Electron ADE |
| :--- | :---: | :---: |
| **`keel-daemon` idle RSS** | **~10.5 MiB** (12 MB binary) | 800 MB – 2 GB+ |
| **Full `Keel.app` bundle size** | **30 MB** (App + Daemon + CLI + Web UI) | 300 – 500 MB+ |
| **Default listening TCP/UDP ports** | **0** (`0o600` UDS + `keel-ui://` scheme) | 1+ local HTTP/WS ports |
| **Global config pollution (`~/.claude`)** | **0 files touched** (ephemeral temp hooks) | Modifies global settings |
| **Close window / reopen** | **Agents stay alive** + instant 2 MiB replay | Often resets / requires tmux |
| **Remote Linux offload** | **Native** (SSH UDS tunnel `-L`) | Desktop-bound |

### How Keel Compares

| Capability | Electron ADEs (Orca / Conductor / Mira) | Native Ghostty Shells (cmux / Zentty) | Rust Daemon + TUI (Herdr) | **Keel** |
| :--- | :---: | :---: | :---: | :---: |
| Native 120fps `libghostty` terminal | No (`xterm.js`) | Yes | TUI only | **Yes (`InMemoryTerminalSession`)** |
| Window-close agent persistence | Partial | Usually local-bound | Yes | **Yes (Rust Daemon + 2 MiB ring replay)** |
| Graphical Red-Pen Diff, PR & CI-Fix Loop | Yes | Partial | No | **Yes (single `WKWebView`, `keel-ui://`)** |
| Cross-Worktree Conflict Radar & Safe Sync | Partial (Mira) | No | No | **Yes (Pre-merge radar + auto-`--abort`)** |
| Steering Queue & Multi-CLI Discovery | Partial (Mira) | No | No | **Yes (Auto-dispatch on Idle/Done + 7 CLIs)** |
| Zero-Pollution Round Checkpoints / Time-Travel | No | No | No | **Yes (Hidden Git refs + auto backup)** |
| `Cmd+K` Palette + `Cmd+J` Needs-You Triage | Yes | Partial | No | **Yes (Native macOS panel + Dock badge)** |
| Real Process-Tree RSS, MCP & Token/USD Ledger | No | No | No | **Yes (macOS `libproc` + streaming parser)** |
| Zero-RAM Chrome Design Mode Companion | Embedded Chromium | Embedded WebView | No | **Yes (MV3 ext + opt-in 32B token gateway)** |
| Personal Bot (`SOUL.md`/`MEMORY.md`) & Patrols | Partial (Orca Bot) | No | No | **Yes (Dual-track brain + zero-port Telegram/Feishu)** |
| Vendor-Agnostic Desktop Computer-Use (`KeelDive`) | No (OpenAI Skydive is closed) | No | No | **Yes (Swift 6 AX Set-of-Mark + ScreenCaptureKit)** |
| Automated Verification Gate in Multi-Agent Race | No | No | No | **Yes (`verify_cmd` + Cost/RSS Scorecard)** |
| Zero listening TCP/UDP ports by default | No | Varies | Yes | **Yes (`0o600` AF_UNIX only)** |

---

## Core Features

- **True C/S Separation & Instant Replay**
  `keel-daemon` exclusively owns all PTYs (isolated via `setsid` / `PGID`), Git operations, SQLite state, and agent trackers. `KeelApp` is a stateless native macOS viewer: `libghostty-spm`'s `InMemoryTerminalSession` streams raw bytes over a multiplexed binary UDS protocol (zero JSON/Base64 overhead on terminal output) and restores history silently via `receiveReplay`. Closing the window never kills running agents.
- **Process-Tree Memory Governance & Duplicate MCP Ledger**
  Uses macOS `libproc` (`proc_listallpids`, `PROC_PIDTBSDINFO`, `PROC_PIDTASKINFO`, `PROC_PIDFDSOCKETINFO`) — with Linux `/proc` fallback — to walk every worktree's full process tree at zero subprocess cost, categorizing **Agent / MCP / DevServer** RSS and active listening ports:
  - Highlights **Duplicate MCP Servers** spawned across parallel worktrees and calculates wasted RAM.
  - **Safe Soft-Suspend**: checks for active listening dev servers before suspending idle agents with `--resume` tokens (preventing accidental loss of live dev servers).
  - **PGID Zero-Orphan Cleanup**: archiving a worktree recursively terminates its entire process group so zero zombie sub-processes remain.
- **Zero-Container Worktree Isolation**
  - High-frequency reads (`status`, `log`, `HEAD`) run in pure Rust via `gix` + debounced `notify` watchers; low-frequency writes delegate to native `git` CLI to stay compatible with LFS, GPG, and user hooks.
  - Smart macOS **APFS `clonefile` CoW** matrix: sub-50ms zero-copy cloning of `node_modules` for `npm`/`yarn`/`bun`, while automatically skipping `pnpm` (preserves hardlink store), refusing to clone Python `.venv` (avoids broken absolute shebangs), and skipping Rust `target/`.
  - Physical copy of `.env` / `.env.local` (never symlinks) + automatic non-overlapping `WORKTREE_PORT` allocation.
- **Verified Multi-Agent Race & Commit-Anchored Red-Pen Diff Review**
  - Send one prompt to `Claude Code`, `Codex`, and/or `ACP` agents in parallel isolated worktrees (`compare.create_race`).
  - Run an automated **Verification Gate** (`verify_cmd` in `.keel.toml` or per-race) to produce a side-by-side scorecard: **PASS/FAIL status + logs, duration, peak RSS, files/lines changed, estimated cost**.
  - Leave inline **red-pen diff annotations** anchored to `commit_hash` (automatic drift warning if `HEAD` moves) and dispatch structured fix prompts straight back to the agent.
  - One-click **Pick Winner** merges the winning branch and PGID-cleans all losing worktrees.
- **Non-Invasive 3-Layer Agent Tracker**
  1. Isolated temporary hook directory (`/tmp/keel-hooks-<session>/`, deleted on exit — never touches `~/.claude`).
  2. Native **ACP (Agent Client Protocol)** stdio JSON-RPC adapter with interactive permission approval sheets (`Allow Once` / `Allow Always` / `Deny`).
  3. `vt100` / OSC 9, 99, 777 & prompt heuristic fallback.
- **Cross-Worktree Conflict Radar & Auto-Abort Safe Sync**
  - **Conflict Radar (`worktree.conflict_radar`)**: Pure-read scan across all active worktrees (combining committed branch diffs and live dirty files) to warn you *before* merge when two parallel agents edit the same file.
  - **Safe Base Sync (`worktree.sync_base`)**: Syncs active worktrees against `base_ref` via rebase or merge; automatically runs `--abort` and reports exact conflict files if a collision occurs — never leaving a half-broken working tree.
- **Native Attention Triage (`Cmd+K` / `Cmd+J`) & macOS Notifications**
  - Floating macOS frosted `Cmd+K` **Command Palette** with fuzzy search across worktrees, views, and actions.
  - **`Cmd+J` Needs-You Jump** cycles through agents ranked by urgency (`WaitingPermission > Error > Done with Changes > Done > Open Annotations`), backed by macOS Dock badges, background notifications, and `Cmd+Shift+S` bulk safe-suspend of idle agents.
- **End-to-End Commit, PR & CI-Failure-to-Agent Loop**
  - Commit, safe `--force-with-lease` push, and create GitHub Draft/Ready PRs directly from the Diff view, `Cmd+K` palette, or `keel pr create`.
  - Inspect GitHub PR checks (`keel pr checks`) and pipe failed CI check logs straight back into the branch's active agent session (`keel pr fix-ci`) for autonomous fixing.
- **Steering Queue & Multi-CLI Agent Aggregation**
  - **Steering Queue (`session.queue_prompt`)**: Queue follow-up instructions while an agent is `Working` without interrupting its stream; as soon as the 3-layer tracker detects `Idle` or `Done`, the daemon pops and injects the next prompt automatically (with promote/remove/clear controls in the macOS terminal bar, Web Kanban drawer, and `keel queue`).
  - **Multi-CLI Auto-Discovery (`daemon.available_agents`)**: Supports `Claude Code`, `Codex`, `Gemini CLI`, `OpenCode`, `Aider`, `ACP`, `Shell`, plus custom `.keel.toml` `[[agents.presets]]`.
- **Zero-Pollution Agent Round Checkpoints & Time-Travel**
  - Uses an isolated temp `GIT_INDEX_FILE` to snapshot tracked + untracked changes into hidden `refs/keel/checkpoints/<wt_id>/<seq>` refs — **never polluting `git log`, `git stash list`, or your real index**.
  - Automatically snapshots before red-pen dispatches, Steering Queue auto-dispatches, base syncs, and Design Mode edits; one-click **Time-Travel Restore** takes an automatic `BeforeRestore` backup first so rollbacks are always reversible.
- **Streaming Token / USD Cost Parser & Dual Ledger**
  - Strips ANSI escapes from PTY streams (plus Hook/ACP JSON) to extract real `input / output / cache` tokens and USD spend across Claude Code, Codex, Gemini CLI, and Aider, feeding directly into the **Memory × Cost Dual Ledger** and side-by-side Race Scorecard (`keel cost`).
- **Zero-RAM Chrome Design Mode Companion Extension (`extensions/chrome-design-mode/`)**
  - Instead of bundling Chromium inside Electron, load the zero-dependency Manifest V3 Chrome extension into your regular Chrome, toggle Keel's opt-in gateway ON (`127.0.0.1:<port>` + 32-byte random pairing token), click any DOM element to beam its CSS selector, computed styles, sanitized HTML, and screenshot (saved to `/tmp/keel-design-*` with 0 git pollution) straight to your agent — then toggle OFF to return immediately to **0 listening ports**.
- **Personal Bot Coordinator (`SOUL.md` / `MEMORY.md` + Dual-Track Brain + Patrols + Zero-Port Remote Channels)**
  - **Durable Identity & Memory**: Human-editable `SOUL.md` and `MEMORY.md` in `~/Library/Application Support/Keel/bot/` (plus SQLite conversation & tool trace history).
  - **Dual-Track, Zero-OpenAI-Lock-In Brain**: Run zero-key via locally installed CLIs (`claude`, `gemini`, `codex`) **or** connect Anthropic Messages API, Google Gemini API, local Ollama, OpenRouter/custom HTTP — storing only `api_key_env` variable names, never plaintext secrets.
  - **12 Built-In Coordinator Tools**: Autonomously orchestrates both **Coding Workers** (`list_repos`, `create_worktree`, `queue_prompt`, `create_race`, `scan_conflicts`, `memory_and_cost_report`, `create_checkpoint`, `suspend_idle`, `save_memory`) and the **Desktop Arm** (`dive_observe`, `dive_action`).
  - **Patrol Scheduler & Zero-Port Remote Channels**: Schedule automated patrols and interact from your phone via **Telegram Outbound Long-Polling** (strict `allowed_chat_ids` whitelist, **0 listening ports**), **Feishu/Lark HMAC-SHA256 Webhook**, or **Generic Signed Webhooks**.
- **Vendor-Agnostic Native macOS Desktop Arm (`KeelDive`) & Global Voice Floating Bar (`Option+Space`)**
  - Built from scratch in Swift 6 with **zero OpenAI dependency**: combines bounded `AXUIElement` **Set-of-Mark (`#1, #2...`)** semantic UI trees with `ScreenCaptureKit` privacy-filtered capture (automatically excluding 1Password, Keychain, Apple Passwords, Bitwarden) and `FrameChangeGate` MAD diffing so *any* model (Claude, Gemini, Ollama, or local CLI) can observe and act on macOS accurately.
  - **Triple Safety Guardrails**: Dry-Run preview ring via click-through `DiveOverlayWindow`, `PhysicalTakeoverGuard` (`Esc` or physical mouse motion immediately aborts AI control), and `DiveSafetyPolicy` high-risk approval gating + SQLite `dive_audit_logs`.
  - Press **`Option+Space`** (or `⇧⌘L`) from any app to summon the Spotlight-style floating bar with **Apple-native `SFSpeechRecognizer` voice input** (zero Whisper/OpenAI dependency).
- **Remote Linux Offload via SSH UDS Tunnel**
  Run `keel-daemon` on a 64 GB Linux workstation and connect from your MacBook over `ssh -N -L <local.sock>:<remote.sock>` using the built-in `RemoteHostSheet`.

---

## Architecture

```mermaid
flowchart TB
    subgraph macOS["KeelApp — Native macOS Hybrid Shell (Swift 6 / AppKit)"]
        Sidebar["NSOutlineView Sidebar (State · Real RSS · MCP Ledger)"]
        Terminal["TerminalSurfaceView Protocol"]
        Ghostty["GhosttySurfaceAdapter (libghostty-spm InMemoryTerminalSession)"]
        SwiftTerm["SwiftTermSurfaceAdapter (Fallback)"]
        WebView["Single WKWebView (Kanban · Red-Pen Diff · Race Scorecard)"]
        Scheme["KeelSchemeHandler (keel-ui:// Zero-Port Bundle Loader)"]
        UdsCli["UdsClient (AF_UNIX Multiplexed Binary Frame Codec)"]
        Ssh["SshTunnelManager (SSH -L Remote UDS Offload)"]

        Sidebar --> UdsCli
        Terminal --> Ghostty
        Terminal --> SwiftTerm
        Terminal --> UdsCli
        WebView --> Scheme
        WebView --> UdsCli
        Ssh -.-> UdsCli
    end

    UdsCli <-->|"0o600 Unix Domain Socket (Local)\nor SSH -L UDS Forward (Remote Linux)\n9B Frame Header: RPC(0x01) · PTY(0x02/0x03/0x04) · Heartbeat(0x05)"| UdsSrv

    subgraph Daemon["keel-daemon — Cross-Platform Rust Control Plane (~10.5 MiB RSS)"]
        UdsSrv["UDS Multiplexing Server (1 MiB Frame Cap · Backpressure)"]
        PtyMgr["PTY Manager (portable-pty · setsid/PGID · 2 MiB Ring Buffer)"]
        ProcMon["Process Monitor (macOS libproc / Linux /proc · Duplicate MCP Audit)"]
        WtEng["Worktree Engine (gix Reads · git Writes · APFS clonefile · Port Pool)"]
        Tracker["3-Layer Agent Tracker (Temp Hooks · ACP · vt100/OSC · Soft Suspend)"]
        Store["SQLite Store (WAL · commit_hash Anchored Review Annotations)"]
        Race["Race Manager (Parallel Spawn · verify_cmd Gate · Merge & Clean)"]
        ExtGw["Extension Gateway (Disabled by Default · Opt-in Pairing Token)"]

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

## Security by Default

Keel is engineered for security-conscious developers and corporate environments:

- **Zero Listening Network Ports**: Both `keel-daemon` and `KeelApp` bind **0 TCP/UDP sockets** by default. Local IPC uses a `0o600` Unix Domain Socket; the embedded `WKWebView` loads UI assets via `WKURLSchemeHandler` (`keel-ui://`) with strict path-traversal & symlink-escape protection.
- **No Global Config Mutation**: Never edits `~/.claude/settings.json` or other user-level tool configs.
- **Destructive Git Guardrails**: Bare `git push --force` is rejected in code; callers must explicitly use `--force-with-lease`.
- **1 MiB Frame Cap & Backpressure**: Oversized UDS frames are immediately dropped; slow UI consumers trigger bounded queue eviction + `event.pty_resync` rather than stalling the daemon.
- **Opt-In Extension Gateway**: Disabled by default (`0` ports). When explicitly toggled on via `extension.toggle`, binds `127.0.0.1:0` with a random 32-byte pairing token, constant-time token comparison, and strict `Host` / `Origin` checks.

Verify on your machine anytime:

```bash
make check-security
# or directly via CLI:
./target/release/keel security-check
```

---

## Quick Start

### Prerequisites

- **macOS 14+** (Apple Silicon or Intel) with **Xcode 26 / Swift 6.2+** (for `KeelApp`)
- **Rust 1.85+** (`cargo`, `rustc`) — `keel-daemon` & `keel` CLI also build on Linux
- **Node.js 20+** & **pnpm 9+** (for `apps/web-ui`)
- Optional CLI agents in `$PATH`: `claude` (Claude Code), `codex` (OpenAI Codex CLI), or any ACP-compatible agent

### Build & Package `Keel.app`

```bash
git clone https://github.com/Eileenes/keel.git
cd keel

# Build release daemon, CLI, Web UI, macOS native app, and assemble build/Keel.app
make bundle-app

# Launch the native macOS app
open build/Keel.app
```

> **Terminal Backend Fallback**: `KeelApp` uses `libghostty-spm` (`GhosttyTerminal`) by default. To switch to `SwiftTerm` for debugging or comparison:
> ```bash
> KEEL_TERMINAL_BACKEND=swiftterm ./build/Keel.app/Contents/MacOS/KeelApp
> ```

### Preview Web UI Standalone (Interactive Mock Mode)

```bash
cd apps/web-ui
pnpm install
pnpm dev
```

When opened outside `WKWebView`, the UI automatically enters an interactive demo mode so you can explore the **Workspace Kanban**, **Duplicate MCP Memory Ledger**, **Red-Pen Diff Reviewer**, and **Multi-Agent Race Scorecard** immediately.

### CLI Usage (`keel`)

```bash
# Start / inspect / audit the background daemon
./target/release/keel daemon start
./target/release/keel daemon status
./target/release/keel security-check

# Register a Git repository and spin up an isolated worktree + agent
./target/release/keel repo add /path/to/your/repo
./target/release/keel wt create <repo_id> feat-auth --agent claude --base main
./target/release/keel wt ls

# Attach directly from any terminal (Ctrl+] to detach; agent keeps running!)
./target/release/keel attach <session_id>

# Launch a multi-agent race with an automated verification gate
./target/release/keel race create <repo_id> \
  --prompt "Implement rate limiter middleware with tests" \
  --agents claude,codex \
  --verify "cargo test"
./target/release/keel race verify <race_id>
./target/release/keel race status <race_id>
./target/release/keel race pick <race_id> <winner_wt_id>

# Scan cross-worktree file collisions and safely sync base branch
./target/release/keel wt conflicts
./target/release/keel wt sync <wt_id> --strategy rebase

# Create a GitHub PR and pipe failed CI checks straight back to the agent
./target/release/keel pr create <wt_id> --draft
./target/release/keel pr checks <wt_id>
./target/release/keel pr fix-ci <wt_id>

# Discover installed CLI agents and queue follow-up steering prompts
./target/release/keel agents
./target/release/keel queue add <session_id> "Add edge-case unit tests and run clippy"
./target/release/keel queue ls <session_id>

# Zero-pollution round checkpoints & time-travel restore
./target/release/keel checkpoint create <wt_id> --label "before refactor"
./target/release/keel checkpoint ls <wt_id>
./target/release/keel checkpoint restore <checkpoint_id>

# Toggle opt-in Chrome Design Mode gateway (0 ports when off)
./target/release/keel design on
./target/release/keel design off

# Chat with your Personal Bot, inspect memory, schedule patrols, and test remote channels
./target/release/keel bot chat "Check screen state, conflicts, memory and cost summary"
./target/release/keel bot soul
./target/release/keel bot memory --append "Prefer concise Rust modules with Chinese comments"
./target/release/keel bot patrol create morning-audit --prompt "Scan conflicts and duplicate MCP waste" --interval 60 --notify
./target/release/keel channel add my-tg --kind telegram --token-env KEEL_TG_TOKEN --chat-ids 123456789 --poll

# Inspect or Dry-Run macOS desktop automation via KeelDive (0 extra ports, rides on UDS)
./target/release/keel dive status
./target/release/keel dive observe --screenshot
./target/release/keel dive run --kind focus_app --app Safari
./target/release/keel dive abort

# Inspect real process-tree RSS, duplicate MCP memory waste, and Token/USD costs
./target/release/keel memory
./target/release/keel cost

# Cleanly archive a worktree and kill its entire PGID process tree
./target/release/keel wt archive <wt_id>
```

---

## Project Configuration (`.keel.toml`)

Drop an optional `.keel.toml` in your repository root (see [`.keel.toml.example`](.keel.toml.example)):

```toml
[worktree]
base_dir = ".keel/worktrees"
auto_prune = false
cow_paths = ["node_modules"]          # macOS APFS clonefile CoW whitelist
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
```

---

## Repository Structure

```text
keel/
├── Cargo.toml                 # Rust workspace root
├── Makefile                   # Build, bundle, test, and security-check targets
├── scripts/bundle_macos.sh    # Assembles portable build/Keel.app
├── .keel.toml.example         # Example per-repository config
├── crates/
│   ├── keel-protocol/         # Shared 9B binary frame codec, JSON-RPC 2.0, ACP, domain models
│   ├── keel-daemon/           # Rust control plane (UDS, PTY, libproc, gix/APFS, tracker, SQLite, race)
│   └── keel-cli/              # Companion CLI (`keel`) with raw TTY attach & security audit
├── apps/
│   ├── macos/                 # Swift 6 / AppKit shell (`KeelCore` + `KeelDive` + `KeelApp` + `KeelAppTests`)
│   └── web-ui/                # Lightweight React 19 + TS + Vite + Tailwind v4 offline UI (Kanban · Diff · Race · Personal Agent)
└── extensions/
    └── chrome-design-mode/    # Zero-dependency MV3 Chrome companion extension + node:test suite
```

---

## Testing & Verification

```bash
# Run full test suite (Rust 79 tests + Web typecheck/build + Swift 35 tests + Chrome ext 4 tests = 118 automated tests)
make test

# Strict Rust lint check
cargo clippy --workspace --all-targets -- -D warnings

# Headless smoke test on packaged Keel.app
./build/Keel.app/Contents/MacOS/KeelApp --smoke-test
```

Test coverage includes:
- `0o600` UDS socket permissions & zero-TCP/UDP-port audit
- 1,000-message interleaved RPC + large `PTY_OUTPUT` multiplexing stress test & >1 MiB frame rejection
- APFS `clonefile` CoW `node_modules` cloning, `.env` physical isolation, and `pnpm`/`uv` lockfile safety matrix
- `PGID` zero-orphan recursive process-tree termination
- Real RSS sampling & cross-worktree Duplicate MCP grouping calculation
- Bare `git push --force` rejection guardrail
- Non-invasive 3-layer tracker (ephemeral hooks, ACP permission flow, OSC/vt100) & dev-server-guarded safe soft-suspend
- `commit_hash` anchored red-pen annotation drift detection & agent dispatch
- Multi-agent race creation, automated `verify_cmd` gate, and winner merge/cleanup
- Swift `FrameCodec`, `ProtocolModels`, and `KeelSchemeHandler` path-traversal/symlink-escape security tests

---

## License

MIT License — see [LICENSE](LICENSE).
