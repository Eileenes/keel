//! 无侵入三层 Agent 状态机、ACP 协议双向适配器与安全软休眠模块
//!
//! - **第 1 层（隔离 Hook）**：在 `/tmp/keel-hooks-<session_id>/` 创建独立临时目录并注入 `KEEL_HOOK_DIR`，
//!   绝不读写或修改 `$HOME/.claude` 等用户全局配置，会话销毁或守护进程退出时自动清理。
//! - **第 2 层（ACP JSON-RPC）**：原生处理 `initialize` -> `session/new` -> `session/prompt` 握手，
//!   实时解析 `session/update` 与 `session/request_permission` 并透传人工审批决策。
//! - **第 3 层（PTY / VT100）**：结合 `vt100::Parser` `Callbacks` 捕获 OSC 9/99/777 序列、
//!   屏幕权限提示文本识别、输出静默窗口及进程退出码，驱动精确生命周期状态迁移。

use std::collections::HashMap;
use std::fs::OpenOptions;
use std::io::{BufRead, BufReader, Seek, SeekFrom};
use std::num::NonZeroU16;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bytes::Bytes;
use keel_protocol::acp::{
    AcpClientCapabilities, AcpClientInfo, AcpContentBlock, AcpPermissionOption, InitializeParams,
    PermissionOutcome, RequestPermissionParams, RequestPermissionResult, SessionNewParams,
    SessionPromptParams, SessionUpdateNotification,
};
use keel_protocol::{
    AgentKind, AgentState, AvailableAgentInfo, CostSource, KeelConfig, PermissionDecision,
    PermissionRequest, RpcId, RpcRequest, RpcResponse, SessionCostUsage, TransportMode,
};
use serde_json::Value;
use thiserror::Error;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader as TokioBufReader};
use tokio::process::{ChildStdin, Command as TokioCommand};
use tokio::sync::{mpsc, Mutex as TokioMutex};
use uuid::Uuid;

use crate::cost_tracker::SessionCostParser;
use crate::process_monitor::{self, now_ms};
use crate::pty_manager::{kill_process_tree, PtyManager};
use crate::review_store::ReviewStore;

/// 会话软休眠结果描述
#[derive(Debug, Clone)]
pub struct SuspendOutcome {
    pub suspended: bool,
    pub blocked_reason: Option<String>,
    pub active_ports: Vec<u16>,
    pub resume_token: Option<String>,
}

/// 第 3 层输出静默回落为 `Idle` 的默认窗口（毫秒）
pub const SILENCE_TO_IDLE_MS: u64 = 3000;

/// Agent 追踪器错误
#[derive(Debug, Error)]
pub enum TrackerError {
    /// 未找到会话
    #[error("未找到会话: {0}")]
    SessionNotFound(String),

    /// 未找到权限请求
    #[error("未找到挂起的权限审批请求: {0}")]
    PermissionNotFound(String),

    /// ACP 进程通信错误
    #[error("ACP 子进程通信失败: {0}")]
    Acp(String),

    /// I/O 错误
    #[error("I/O 操作失败: {0}")]
    Io(#[from] std::io::Error),
}

/// 内部事件通知（由 Tracker 转发给 UDS 广播循环）
#[derive(Debug, Clone)]
pub enum TrackerEvent {
    /// 会话状态发生变更 -> 推送 `event.agent_state`
    AgentStateChanged {
        session_id: String,
        worktree_id: String,
        state: AgentState,
    },
    /// 请求用户审批工具调用 -> 推送 `event.permission_requested`
    PermissionRequested(PermissionRequest),
    /// 产生新的可读输出字节（例如 ACP 消息块需要推送到附着流）
    StreamOutput {
        session_id: String,
        stream_id: u32,
        data: Bytes,
    },
    /// 会话 Token 用量或 USD 费用发生更新 -> 落盘并推送 `event.cost_updated`
    CostUpdated(SessionCostUsage),
}

/// 挂起的权限审批上下文
#[derive(Debug, Clone)]
enum PendingPermissionTarget {
    /// 来自 PTY 第 1 / 第 3 层的交互式提示
    Pty {
        session_id: String,
    },
    /// 来自 ACP 第 2 层的结构化 JSON-RPC 请求
    Acp {
        session_id: String,
        acp_rpc_id: RpcId,
        options: Vec<AcpPermissionOption>,
    },
}

/// 每个会话在内存中的运行时追踪状态
struct TrackedSession {
    worktree_id: String,
    transport_mode: TransportMode,
    command: Vec<String>,
    env_vars: Vec<(String, String)>,
    state: AgentState,
    hook_dir: PathBuf,
    hook_read_offset: u64,
    last_output_at: Instant,
    has_seen_meaningful_output: bool,
    last_permission_prompt_sig: Option<String>,
    suspending: bool,
    exited: bool,
    vt_parser: vt100::Parser<OscCollector>,
    osc_queue: Arc<Mutex<Vec<OscNotification>>>,
    acp_handle: Option<Arc<AcpRuntimeHandle>>,
    cost_parser: SessionCostParser,
}

/// ACP 子进程双向运行句柄
struct AcpRuntimeHandle {
    stdin: Arc<TokioMutex<ChildStdin>>,
    pid: u32,
    pgid: i32,
    next_rpc_id: Arc<Mutex<i64>>,
    acp_session_id: Arc<Mutex<Option<String>>>,
    pending_prompts: Arc<Mutex<Vec<String>>>,
}

/// 捕获的终端 OSC 序列消息
#[derive(Debug, Clone)]
struct OscNotification {
    code: String,
    message: String,
}

/// 绑定在 `vt100::Parser` 上的 OSC 事件收集回调
struct OscCollector {
    queue: Arc<Mutex<Vec<OscNotification>>>,
}

impl vt100::Callbacks for OscCollector {
    fn set_window_title(&mut self, _: &mut vt100::Screen, _title: &[u8]) {}

    fn unhandled_osc(&mut self, _: &mut vt100::Screen, params: &[&[u8]]) {
        if params.is_empty() {
            return;
        }
        let code = String::from_utf8_lossy(params[0]).to_string();
        if code == "9" || code == "99" || code == "777" {
            let msg_parts: Vec<String> = params[1..]
                .iter()
                .map(|p| String::from_utf8_lossy(p).into_owned())
                .filter(|s| !s.is_empty())
                .collect();
            let message = msg_parts.join(" ");
            if let Ok(mut q) = self.queue.lock() {
                q.push(OscNotification { code, message });
            }
        }
    }
}

/// 无侵入三层 Agent 状态追踪管理器
#[derive(Clone)]
pub struct AgentTracker {
    sessions: Arc<Mutex<HashMap<String, TrackedSession>>>,
    pending_permissions: Arc<Mutex<HashMap<String, PendingPermissionTarget>>>,
    store: ReviewStore,
    pty_manager: PtyManager,
    event_tx: mpsc::UnboundedSender<TrackerEvent>,
}

impl AgentTracker {
    /// 构建追踪器并返回发往 UDS 广播层的异步事件接收端
    pub fn new(
        store: ReviewStore,
        pty_manager: PtyManager,
    ) -> (Self, mpsc::UnboundedReceiver<TrackerEvent>) {
        let (event_tx, event_rx) = mpsc::unbounded_channel();
        let tracker = Self {
            sessions: Arc::new(Mutex::new(HashMap::new())),
            pending_permissions: Arc::new(Mutex::new(HashMap::new())),
            store,
            pty_manager,
            event_tx,
        };
        tracker.spawn_background_monitors();
        (tracker, event_rx)
    }

    /// 启动后台 Hook 文件增量监听与第 3 层输出静默检测协程
    fn spawn_background_monitors(&self) {
        let this = self.clone();
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_millis(200));
            loop {
                interval.tick().await;
                this.poll_hook_files();
                this.check_silence_timeouts();
            }
        });
    }

    /// 解析默认启动命令（向后兼容接口）
    pub fn resolve_default_command(
        agent_kind: AgentKind,
        custom_command: Option<&[String]>,
        resume_token: Option<&str>,
    ) -> Vec<String> {
        Self::resolve_command_with_config(agent_kind, custom_command, resume_token, None, None)
    }

    /// 结合 `.keel.toml` 自定义预设解析 Agent 启动命令
    pub fn resolve_command_with_config(
        agent_kind: AgentKind,
        custom_command: Option<&[String]>,
        resume_token: Option<&str>,
        repo_config: Option<&KeelConfig>,
        preset_id: Option<&str>,
    ) -> Vec<String> {
        if let Some(cmd) = custom_command {
            if !cmd.is_empty() {
                return cmd.to_vec();
            }
        }
        match agent_kind {
            AgentKind::Claude => {
                if let Some(tok) = resume_token {
                    vec!["claude".to_string(), "--resume".to_string(), tok.to_string()]
                } else {
                    vec!["claude".to_string()]
                }
            }
            AgentKind::Codex => vec!["codex".to_string()],
            AgentKind::Gemini => vec!["gemini".to_string()],
            AgentKind::Opencode => vec!["opencode".to_string()],
            AgentKind::Aider => vec!["aider".to_string()],
            AgentKind::Acp => vec!["claude".to_string(), "--acp".to_string()],
            AgentKind::Shell => {
                let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".to_string());
                vec![shell]
            }
            AgentKind::Custom => {
                if let Some(cfg) = repo_config {
                    let matched = preset_id
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .and_then(|pid| cfg.agents.presets.iter().find(|p| p.id == pid))
                        .or_else(|| cfg.agents.presets.first());
                    if let Some(preset) = matched {
                        if !preset.command.is_empty() {
                            let mut cmd = preset.command.clone();
                            if let (Some(tok), Some(arg)) =
                                (resume_token, preset.resume_arg.as_deref())
                            {
                                let trimmed_arg = arg.trim();
                                if !trimmed_arg.is_empty() {
                                    cmd.push(trimmed_arg.to_string());
                                    cmd.push(tok.to_string());
                                }
                            }
                            return cmd;
                        }
                    }
                }
                Vec::new()
            }
        }
    }

    /// 探测本机 `$PATH` 中已安装的生态 CLI Agent 及 `.keel.toml` 自定义预设
    pub fn detect_available_agents(repo_config: Option<&KeelConfig>) -> Vec<AvailableAgentInfo> {
        detect_available_agents(repo_config)
    }

    /// 查询内存追踪器中会话当前的实时状态
    pub fn get_session_state(&self, session_id: &str) -> Option<AgentState> {
        let map = self.sessions.lock().expect("Tracker sessions 锁已中毒");
        map.get(session_id).map(|s| s.state)
    }

    /// 判断会话底层子进程是否已经真实退出（用于避免向已退出进程写 PTY stdin）
    pub fn is_process_exited(&self, session_id: &str) -> bool {
        let map = self.sessions.lock().expect("Tracker sessions 锁已中毒");
        map.get(session_id).map(|s| s.exited).unwrap_or(true)
    }

    /// 为指定会话创建隔离临时 Hook 目录 `/tmp/keel-hooks-<session_id>/`（绝不接触 `$HOME/.claude`）
    pub fn create_isolated_hook_dir(session_id: &str) -> Result<PathBuf, std::io::Error> {
        let dir = PathBuf::from(format!("/tmp/keel-hooks-{session_id}"));
        std::fs::create_dir_all(&dir)?;
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))?;

        // 写入自包含桥接脚本，供显式支持读取 KEEL_HOOK_DIR 的命令行把事件写入 events.jsonl
        let hook_script = dir.join("keel-hook.sh");
        let script_body = r#"#!/usr/bin/env sh
set -eu
EVENT_NAME="${1:-Notification}"
HOOK_DIR="${KEEL_HOOK_DIR:-$(dirname "$0")}"
PAYLOAD=$(cat 2>/dev/null || true)
printf '{"event":"%s","payload":"%s"}\n' "$EVENT_NAME" "$(printf '%s' "$PAYLOAD" | tr '\n"' '  ')" >> "${HOOK_DIR}/events.jsonl"
"#;
        std::fs::write(&hook_script, script_body)?;
        std::fs::set_permissions(&hook_script, std::fs::Permissions::from_mode(0o700))?;

        // 初始化空的 events.jsonl
        let events_file = dir.join("events.jsonl");
        if !events_file.exists() {
            std::fs::write(&events_file, b"")?;
            std::fs::set_permissions(&events_file, std::fs::Permissions::from_mode(0o600))?;
        }
        Ok(dir)
    }

    /// 删除指定会话的临时 Hook 目录
    pub fn cleanup_hook_dir(session_id: &str) {
        let dir = PathBuf::from(format!("/tmp/keel-hooks-{session_id}"));
        if dir.exists() {
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// 清理所有已注册会话的临时 Hook 目录（Daemon 优雅退出时调用）
    pub fn cleanup_all_hook_dirs(&self) {
        let sids: Vec<String> = {
            let map = self.sessions.lock().expect("Tracker sessions 锁已中毒");
            map.keys().cloned().collect()
        };
        for sid in sids {
            Self::cleanup_hook_dir(&sid);
        }
    }

    /// 启动并注册一个新的 Agent 会话（支持 PTY 或 ACP 模式）
    #[allow(clippy::too_many_arguments)]
    pub async fn start_session(
        &self,
        session_id: &str,
        worktree_id: &str,
        stream_id: u32,
        agent_kind: AgentKind,
        worktree_path: &Path,
        command: Vec<String>,
        mut env_vars: Vec<(String, String)>,
        initial_prompt: Option<String>,
    ) -> Result<Option<i32>, TrackerError> {
        let hook_dir = Self::create_isolated_hook_dir(session_id)?;
        env_vars.push((
            "KEEL_HOOK_DIR".to_string(),
            hook_dir.to_string_lossy().into_owned(),
        ));
        env_vars.push(("KEEL_SESSION_ID".to_string(), session_id.to_string()));
        env_vars.push(("KEEL_WORKTREE_ID".to_string(), worktree_id.to_string()));

        let transport_mode = match agent_kind {
            AgentKind::Acp => TransportMode::Acp,
            _ => TransportMode::Pty,
        };

        let osc_queue = Arc::new(Mutex::new(Vec::new()));
        let vt_parser = vt100::Parser::new_with_callbacks(
            NonZeroU16::new(24).expect("24 非零"),
            NonZeroU16::new(120).expect("120 非零"),
            1000,
            OscCollector {
                queue: Arc::clone(&osc_queue),
            },
        );

        let mut tracked = TrackedSession {
            worktree_id: worktree_id.to_string(),
            transport_mode,
            command: command.clone(),
            env_vars: env_vars.clone(),
            state: AgentState::Starting,
            hook_dir,
            hook_read_offset: 0,
            last_output_at: Instant::now(),
            has_seen_meaningful_output: false,
            last_permission_prompt_sig: None,
            suspending: false,
            exited: false,
            vt_parser,
            osc_queue,
            acp_handle: None,
            cost_parser: SessionCostParser::new(session_id, worktree_id, agent_kind),
        };

        let pgid = match transport_mode {
            TransportMode::Pty => {
                let (_pid, pgid) = self
                    .pty_manager
                    .spawn_session(session_id, stream_id, worktree_path, &command, &env_vars, 120, 24)
                    .map_err(|e| TrackerError::Io(std::io::Error::other(e.to_string())))?;

                {
                    let mut map = self.sessions.lock().expect("Tracker sessions 锁已中毒");
                    map.insert(session_id.to_string(), tracked);
                }

                // 如带有初始提示词，立即写入 PTY stdin（带换行符）
                if let Some(prompt) = initial_prompt {
                    let mut bytes = prompt.into_bytes();
                    if !bytes.ends_with(b"\n") {
                        bytes.push(b'\n');
                    }
                    let _ = self.pty_manager.write_input(session_id, &bytes);
                    self.transition_state(session_id, AgentState::Working);
                }
                pgid
            }
            TransportMode::Acp => {
                self.pty_manager.register_virtual_stream(session_id, stream_id);
                let acp_handle = self
                    .spawn_acp_process(
                        session_id,
                        worktree_id,
                        stream_id,
                        worktree_path,
                        &command,
                        &env_vars,
                        initial_prompt,
                    )
                    .await?;
                let pgid = acp_handle.pgid;
                tracked.acp_handle = Some(acp_handle);
                let mut map = self.sessions.lock().expect("Tracker sessions 锁已中毒");
                map.insert(session_id.to_string(), tracked);
                Some(pgid)
            }
        };

        let current_state = self
            .get_session_state(session_id)
            .unwrap_or(AgentState::Starting);
        let _ = self.store.update_session_state(
            session_id,
            current_state,
            pgid,
            now_ms(),
        );
        Ok(pgid)
    }

    /// 供第 2 层 ACP 模式启动子进程并开启 JSON-RPC 双向握手与流式接收协程
    #[allow(clippy::too_many_arguments)]
    async fn spawn_acp_process(
        &self,
        session_id: &str,
        _worktree_id: &str,
        stream_id: u32,
        worktree_path: &Path,
        command: &[String],
        env_vars: &[(String, String)],
        initial_prompt: Option<String>,
    ) -> Result<Arc<AcpRuntimeHandle>, TrackerError> {
        if command.is_empty() {
            return Err(TrackerError::Acp("ACP 启动命令不能为空".to_string()));
        }

        let mut cmd = TokioCommand::new(&command[0]);
        for arg in &command[1..] {
            cmd.arg(arg);
        }
        cmd.current_dir(worktree_path);
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for (k, v) in env_vars {
            cmd.env(k, v);
        }

        // 设置独立会话与进程组（setsid），保障 PGID 零孤儿清理
        unsafe {
            cmd.pre_exec(|| {
                if libc::setsid() == -1 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }

        let mut child = cmd
            .spawn()
            .map_err(|e| TrackerError::Acp(format!("启动 ACP 进程 `{}` 失败: {e}", command[0])))?;
        let pid = child.id().unwrap_or(0);
        let pgid = pid as i32;

        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| TrackerError::Acp("无法接管 ACP stdin".to_string()))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| TrackerError::Acp("无法接管 ACP stdout".to_string()))?;
        let stderr = child.stderr.take();

        let pending_prompts = Arc::new(Mutex::new(
            initial_prompt.into_iter().collect::<Vec<String>>(),
        ));
        let handle = Arc::new(AcpRuntimeHandle {
            stdin: Arc::new(TokioMutex::new(stdin)),
            pid,
            pgid,
            next_rpc_id: Arc::new(Mutex::new(3)),
            acp_session_id: Arc::new(Mutex::new(None)),
            pending_prompts,
        });

        // 发送第一步 `initialize`
        let init_req = RpcRequest::new(
            RpcId::Number(1),
            "initialize",
            Some(
                serde_json::to_value(InitializeParams {
                    protocol_version: 1,
                    client_info: Some(AcpClientInfo {
                        name: "keel".to_string(),
                        version: "0.1.0".to_string(),
                    }),
                    client_capabilities: Some(AcpClientCapabilities {
                        fs: Some(serde_json::json!({ "readTextFile": true, "writeTextFile": true })),
                        terminal: Some(true),
                    }),
                })
                .map_err(|e| TrackerError::Acp(e.to_string()))?,
            ),
        );
        send_acp_json(&handle.stdin, &init_req).await?;

        // 异步读取 stderr 并写入虚流日志
        if let Some(err_stream) = stderr {
            let tracker_err = self.clone();
            let sid_err = session_id.to_string();
            tokio::spawn(async move {
                let mut reader = TokioBufReader::new(err_stream).lines();
                while let Ok(Some(line)) = reader.next_line().await {
                    let msg = format!("[acp stderr] {line}\r\n");
                    let _ = tracker_err.event_tx.send(TrackerEvent::StreamOutput {
                        session_id: sid_err.clone(),
                        stream_id,
                        data: Bytes::from(msg),
                    });
                }
            });
        }

        // 异步处理 ACP stdout JSON-RPC 消息流与子进程退出
        let tracker = self.clone();
        let sid = session_id.to_string();
        let wt_path_str = worktree_path.to_string_lossy().into_owned();
        let handle_for_task = Arc::clone(&handle);
        tokio::spawn(async move {
            let mut lines = TokioBufReader::new(stdout).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                if let Err(e) = tracker
                    .handle_acp_line(&sid, stream_id, &wt_path_str, &handle_for_task, trimmed)
                    .await
                {
                    tracing::warn!("处理 ACP 消息失败 (session={sid}): {e}");
                }
            }

            let exit_code = match child.wait().await {
                Ok(status) => status.code(),
                Err(_) => None,
            };
            tracker.on_process_exited(&sid, exit_code);
        });

        Ok(handle)
    }

    /// 处理单行来自 ACP 子进程 stdout 的 JSON-RPC 消息
    async fn handle_acp_line(
        &self,
        session_id: &str,
        stream_id: u32,
        worktree_path: &str,
        handle: &Arc<AcpRuntimeHandle>,
        raw_line: &str,
    ) -> Result<(), TrackerError> {
        let val: Value = serde_json::from_str(raw_line)
            .map_err(|e| TrackerError::Acp(format!("非 JSON 输出 `{raw_line}`: {e}")))?;

        // 第 2 层 ACP 结构化 Token / Cost 实时提取
        let acp_cost_update = {
            let mut map = self.sessions.lock().expect("Tracker sessions 锁已中毒");
            map.get_mut(session_id)
                .and_then(|sess| sess.cost_parser.feed_structured_json_with_source(&val, CostSource::Acp))
        };
        if let Some(usage) = acp_cost_update {
            let _ = self.event_tx.send(TrackerEvent::CostUpdated(usage));
        }

        // 情况 A：子进程请求或通知（包含 `method` 字段）
        if let Some(method) = val.get("method").and_then(|v| v.as_str()) {
            let params = val.get("params").cloned().unwrap_or(Value::Null);

            if method == "session/update" {
                let notif: SessionUpdateNotification = serde_json::from_value(params)
                    .map_err(|e| TrackerError::Acp(format!("解析 session/update 失败: {e}")))?;
                let update_kind = notif
                    .update
                    .get("sessionUpdate")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");

                if let Some(text) = notif
                    .update
                    .pointer("/content/text")
                    .and_then(|v| v.as_str())
                {
                    let formatted = text.to_string();
                    let _ = self.event_tx.send(TrackerEvent::StreamOutput {
                        session_id: session_id.to_string(),
                        stream_id,
                        data: Bytes::from(formatted),
                    });
                }

                match update_kind {
                    "turn_end" | "completed" | "idle" => {
                        self.transition_state(session_id, AgentState::Idle);
                    }
                    _ => {
                        self.transition_state(session_id, AgentState::Working);
                    }
                }
                return Ok(());
            }

            if method == "session/request_permission" {
                let req_id_val = val.get("id").cloned().unwrap_or(Value::Null);
                let acp_rpc_id: RpcId = serde_json::from_value(req_id_val)
                    .map_err(|e| TrackerError::Acp(format!("解析权限请求 RPC id 失败: {e}")))?;
                let req_params: RequestPermissionParams = serde_json::from_value(params)
                    .map_err(|e| TrackerError::Acp(format!("解析权限请求参数失败: {e}")))?;

                let tool_name = req_params
                    .tool_call
                    .get("title")
                    .or_else(|| req_params.tool_call.get("toolName"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("tool_call")
                    .to_string();
                let command_preview = req_params
                    .tool_call
                    .get("rawInput")
                    .or_else(|| req_params.tool_call.get("command"))
                    .map(|v| v.to_string());

                self.emit_permission_request(
                    session_id,
                    tool_name,
                    format!("ACP Agent 请求执行权限 (session={session_id})"),
                    command_preview,
                    PendingPermissionTarget::Acp {
                        session_id: session_id.to_string(),
                        acp_rpc_id,
                        options: req_params.options,
                    },
                );
                return Ok(());
            }
            return Ok(());
        }

        // 情况 B：对 Keel 所发请求的响应（包含 `id` 与 `result`）
        if let Some(id_val) = val.get("id") {
            let id_num = id_val.as_i64().unwrap_or(0);
            if id_num == 1 {
                // `initialize` 成功，紧接着发 `session/new`
                let new_req = RpcRequest::new(
                    RpcId::Number(2),
                    "session/new",
                    Some(
                        serde_json::to_value(SessionNewParams {
                            cwd: worktree_path.to_string(),
                            mcp_servers: Vec::new(),
                        })
                        .map_err(|e| TrackerError::Acp(e.to_string()))?,
                    ),
                );
                send_acp_json(&handle.stdin, &new_req).await?;
                return Ok(());
            }
            if id_num == 2 {
                // `session/new` 成功，保存 acp_session_id 并派发待发送 prompt
                let result_val = val.get("result").cloned().unwrap_or(Value::Null);
                let acp_sess_id = result_val
                    .get("sessionId")
                    .or_else(|| result_val.get("session_id"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("acp-session-1")
                    .to_string();
                {
                    let mut guard = handle
                        .acp_session_id
                        .lock()
                        .expect("acp_session_id 锁已中毒");
                    *guard = Some(acp_sess_id.clone());
                }

                let queued: Vec<String> = {
                    let mut q = handle
                        .pending_prompts
                        .lock()
                        .expect("pending_prompts 锁已中毒");
                    std::mem::take(&mut *q)
                };
                if queued.is_empty() {
                    self.transition_state(session_id, AgentState::Idle);
                } else {
                    for p in queued {
                        self.send_acp_prompt_internal(session_id, handle, &acp_sess_id, &p)
                            .await?;
                    }
                }
                return Ok(());
            }

            // 对 `session/prompt` 等后续调用的完成响应
            if val.get("error").is_some() {
                self.transition_state(session_id, AgentState::Error);
            } else {
                self.transition_state(session_id, AgentState::Idle);
            }
        }

        Ok(())
    }

    async fn send_acp_prompt_internal(
        &self,
        session_id: &str,
        handle: &Arc<AcpRuntimeHandle>,
        acp_session_id: &str,
        prompt: &str,
    ) -> Result<(), TrackerError> {
        let req_id = {
            let mut n = handle.next_rpc_id.lock().expect("next_rpc_id 锁已中毒");
            let cur = *n;
            *n += 1;
            cur
        };
        let req = RpcRequest::new(
            RpcId::Number(req_id),
            "session/prompt",
            Some(
                serde_json::to_value(SessionPromptParams {
                    session_id: acp_session_id.to_string(),
                    prompt: vec![AcpContentBlock::Text {
                        text: prompt.to_string(),
                    }],
                })
                .map_err(|e| TrackerError::Acp(e.to_string()))?,
            ),
        );
        send_acp_json(&handle.stdin, &req).await?;
        self.transition_state(session_id, AgentState::Working);
        Ok(())
    }

    /// 向任意活跃会话（PTY 或 ACP）投递文本提示词/批注修复指令
    pub async fn dispatch_prompt(&self, session_id: &str, prompt: &str) -> Result<(), TrackerError> {
        let (mode, acp_opt) = {
            let map = self.sessions.lock().expect("Tracker sessions 锁已中毒");
            let sess = map
                .get(session_id)
                .ok_or_else(|| TrackerError::SessionNotFound(session_id.to_string()))?;
            (sess.transport_mode, sess.acp_handle.clone())
        };

        match mode {
            TransportMode::Pty => {
                let mut bytes = prompt.as_bytes().to_vec();
                if !bytes.ends_with(b"\n") {
                    bytes.push(b'\n');
                }
                self.pty_manager
                    .write_input(session_id, &bytes)
                    .map_err(|e| TrackerError::Io(std::io::Error::other(e.to_string())))?;
                self.transition_state(session_id, AgentState::Working);
                Ok(())
            }
            TransportMode::Acp => {
                let handle = acp_opt.ok_or_else(|| {
                    TrackerError::Acp(format!("ACP 会话 {session_id} 尚未建立运行句柄"))
                })?;
                let acp_sid_opt = {
                    handle
                        .acp_session_id
                        .lock()
                        .expect("acp_session_id 锁已中毒")
                        .clone()
                };
                if let Some(acp_sid) = acp_sid_opt {
                    self.send_acp_prompt_internal(session_id, &handle, &acp_sid, prompt)
                        .await?;
                } else {
                    let mut q = handle
                        .pending_prompts
                        .lock()
                        .expect("pending_prompts 锁已中毒");
                    q.push(prompt.to_string());
                }
                Ok(())
            }
        }
    }

    /// 第 3 层入口：投喂一段 PTY 输出字节，更新 `vt100` 屏幕、识别 OSC 9/99/777 与权限提示
    pub fn on_pty_output(&self, session_id: &str, data: &[u8]) {
        enum Action {
            None,
            SetState(AgentState),
            Permission {
                tool_name: String,
                description: String,
                preview: Option<String>,
            },
        }

        let (action, cost_update) = {
            let mut map = self.sessions.lock().expect("Tracker sessions 锁已中毒");
            let Some(sess) = map.get_mut(session_id) else {
                return;
            };
            sess.last_output_at = Instant::now();
            sess.vt_parser.process(data);
            let cost_update = sess.cost_parser.feed_pty_bytes(data);

            // 1. 优先消费本次触发的 OSC 9/99/777 通知
            let osc_events: Vec<OscNotification> = {
                if let Ok(mut q) = sess.osc_queue.lock() {
                    std::mem::take(&mut *q)
                } else {
                    Vec::new()
                }
            };

            let mut decided = Action::None;
            for ev in osc_events {
                let lower = ev.message.to_ascii_lowercase();
                if is_permission_like(&lower) {
                    decided = Action::Permission {
                        tool_name: format!("osc_{}", ev.code),
                        description: ev.message.clone(),
                        preview: Some(ev.message),
                    };
                    break;
                } else if !ev.message.trim().is_empty() {
                    decided = Action::SetState(AgentState::Idle);
                }
            }

            // 2. 若 OSC 未决定状态，结合可见屏幕最后几行判断权限请求或工作活动
            if matches!(decided, Action::None) {
                let screen_text = sess.vt_parser.screen().contents();
                let tail_lines: Vec<&str> = screen_text
                    .lines()
                    .map(str::trim)
                    .filter(|l| !l.is_empty())
                    .rev()
                    .take(4)
                    .collect();
                let tail_joined = tail_lines
                    .iter()
                    .rev()
                    .copied()
                    .collect::<Vec<_>>()
                    .join("\n");
                let tail_lower = tail_joined.to_ascii_lowercase();

                if !tail_lower.is_empty() && is_permission_prompt_tail(&tail_lower) {
                    let sig = Some(tail_joined.clone());
                    if sess.last_permission_prompt_sig != sig {
                        sess.last_permission_prompt_sig = sig;
                        decided = Action::Permission {
                            tool_name: "pty_prompt".to_string(),
                            description: "检测到终端交互式权限审批提示".to_string(),
                            preview: Some(tail_joined),
                        };
                    }
                } else if !data.iter().all(|b| b.is_ascii_whitespace()) {
                    sess.has_seen_meaningful_output = true;
                    if matches!(sess.state, AgentState::Starting | AgentState::Idle) {
                        decided = Action::SetState(AgentState::Working);
                    }
                }
            }

            (decided, cost_update)
        };

        if let Some(usage) = cost_update {
            let _ = self.event_tx.send(TrackerEvent::CostUpdated(usage));
        }

        match action {
            Action::None => {}
            Action::SetState(st) => self.transition_state(session_id, st),
            Action::Permission {
                tool_name,
                description,
                preview,
            } => {
                self.emit_permission_request(
                    session_id,
                    tool_name,
                    description,
                    preview,
                    PendingPermissionTarget::Pty {
                        session_id: session_id.to_string(),
                    },
                );
            }
        }
    }

    /// 处理进程退出事件（仅当不是主动休眠引起时切换至 `Done` 或 `Error`）
    pub fn on_process_exited(&self, session_id: &str, exit_code: Option<i32>) {
        let (is_suspending, flushed_cost) = {
            let mut map = self.sessions.lock().expect("Tracker sessions 锁已中毒");
            if let Some(s) = map.get_mut(session_id) {
                s.exited = true;
                let flushed = s.cost_parser.flush_pending();
                (s.suspending, flushed)
            } else {
                (false, None)
            }
        };
        if let Some(usage) = flushed_cost {
            let _ = self.event_tx.send(TrackerEvent::CostUpdated(usage));
        }
        if is_suspending {
            return;
        }
        let target_state = match exit_code {
            Some(0) | None => AgentState::Done,
            Some(_) => AgentState::Error,
        };
        self.transition_state(session_id, target_state);
    }

    /// 响应挂起的权限审批请求（`permission.respond`）
    pub async fn respond_permission(
        &self,
        request_id: &str,
        decision: PermissionDecision,
    ) -> Result<bool, TrackerError> {
        let target = {
            let mut perms = self
                .pending_permissions
                .lock()
                .expect("pending_permissions 锁已中毒");
            perms.remove(request_id)
        }
        .ok_or_else(|| TrackerError::PermissionNotFound(request_id.to_string()))?;

        match target {
            PendingPermissionTarget::Pty { session_id } => {
                let input = match decision {
                    PermissionDecision::AllowOnce | PermissionDecision::AllowAlways => b"y\n",
                    PermissionDecision::Deny => b"n\n",
                };
                self.pty_manager
                    .write_input(&session_id, input)
                    .map_err(|e| TrackerError::Io(std::io::Error::other(e.to_string())))?;
                self.transition_state(&session_id, AgentState::Working);
            }
            PendingPermissionTarget::Acp {
                session_id,
                acp_rpc_id,
                options,
            } => {
                let acp_handle = {
                    let map = self.sessions.lock().expect("Tracker sessions 锁已中毒");
                    map.get(&session_id).and_then(|s| s.acp_handle.clone())
                }
                .ok_or_else(|| TrackerError::Acp(format!("ACP 会话 {session_id} 已退出")))?;

                let outcome = match decision {
                    PermissionDecision::AllowOnce => {
                        if let Some(opt) = options
                            .iter()
                            .find(|o| o.kind == "allow_once")
                            .or_else(|| options.iter().find(|o| o.kind.starts_with("allow")))
                            .or_else(|| options.first())
                        {
                            PermissionOutcome::Selected {
                                option_id: opt.option_id.clone(),
                            }
                        } else {
                            PermissionOutcome::Cancelled
                        }
                    }
                    PermissionDecision::AllowAlways => {
                        if let Some(opt) = options
                            .iter()
                            .find(|o| o.kind == "allow_always")
                            .or_else(|| options.iter().find(|o| o.kind.starts_with("allow")))
                            .or_else(|| options.first())
                        {
                            PermissionOutcome::Selected {
                                option_id: opt.option_id.clone(),
                            }
                        } else {
                            PermissionOutcome::Cancelled
                        }
                    }
                    PermissionDecision::Deny => {
                        if let Some(opt) = options
                            .iter()
                            .find(|o| o.kind == "reject_once" || o.kind.starts_with("reject"))
                        {
                            PermissionOutcome::Selected {
                                option_id: opt.option_id.clone(),
                            }
                        } else {
                            PermissionOutcome::Cancelled
                        }
                    }
                };

                let result_val = serde_json::to_value(RequestPermissionResult { outcome })
                    .map_err(|e| TrackerError::Acp(e.to_string()))?;
                let resp = RpcResponse::ok(acp_rpc_id, result_val);
                send_acp_json(&acp_handle.stdin, &resp).await?;
                self.transition_state(&session_id, AgentState::Working);
            }
        }

        Ok(true)
    }

    /// 安全软休眠（`session.suspend`）：先检查活跃监听端口，阻断未强制休眠的 dev server 会话
    pub fn suspend_session(
        &self,
        session_id: &str,
        force: bool,
    ) -> Result<SuspendOutcome, TrackerError> {
        let session = self
            .store
            .get_session(session_id)
            .map_err(|e| TrackerError::Io(std::io::Error::other(e.to_string())))?
            .ok_or_else(|| TrackerError::SessionNotFound(session_id.to_string()))?;

        let (pid_opt, pgid_opt) = self.get_pid_pgid_with_db_fallback(session_id, session.pgid);
        let active_ports = process_monitor::detect_active_listening_ports(pid_opt, pgid_opt);

        if !active_ports.is_empty() && !force {
            let reason = format!(
                "检测到会话进程树存在活跃监听端口 {:?}（疑似运行中的开发服务器），已拦截休眠；如需强制休眠请传 force=true",
                active_ports
            );
            return Ok(SuspendOutcome {
                suspended: false,
                blocked_reason: Some(reason),
                active_ports,
                resume_token: None,
            });
        }

        // 标记正在主动休眠，防止退出读线程误把状态改成 Done
        if let Ok(mut map) = self.sessions.lock() {
            if let Some(s) = map.get_mut(session_id) {
                s.suspending = true;
            }
        }

        let resume_token = session
            .resume_token
            .unwrap_or_else(|| format!("keel-resume-{}", Uuid::new_v4()));

        // 清理进程树释放真实内存
        let killed = self.pty_manager.kill_session_tree(session_id);
        if killed.is_empty() && (pid_opt.is_some() || pgid_opt.is_some()) {
            let _ = kill_process_tree(pid_opt, pgid_opt);
        }

        if let Ok(mut map) = self.sessions.lock() {
            if let Some(s) = map.get_mut(session_id) {
                s.state = AgentState::Suspended;
                s.acp_handle = None;
            }
        }
        let _ = self
            .store
            .update_session_suspended(session_id, &resume_token, now_ms());
        let _ = self
            .store
            .sync_session_state_to_race(session_id, AgentState::Suspended);
        let _ = self.event_tx.send(TrackerEvent::AgentStateChanged {
            session_id: session_id.to_string(),
            worktree_id: session.worktree_id,
            state: AgentState::Suspended,
        });

        Ok(SuspendOutcome {
            suspended: true,
            blocked_reason: None,
            active_ports,
            resume_token: Some(resume_token),
        })
    }

    /// 唤醒已休眠会话（`session.resume`）
    pub async fn resume_session(&self, session_id: &str) -> Result<Option<i32>, TrackerError> {
        let session = self
            .store
            .get_session(session_id)
            .map_err(|e| TrackerError::Io(std::io::Error::other(e.to_string())))?
            .ok_or_else(|| TrackerError::SessionNotFound(session_id.to_string()))?;

        let wt = self
            .store
            .get_worktree(&session.worktree_id)
            .map_err(|e| TrackerError::Io(std::io::Error::other(e.to_string())))?
            .ok_or_else(|| TrackerError::SessionNotFound(session_id.to_string()))?;

        let (prev_cmd, prev_env) = {
            let map = self.sessions.lock().expect("Tracker sessions 锁已中毒");
            if let Some(tracked) = map.get(session_id) {
                (Some(tracked.command.clone()), tracked.env_vars.clone())
            } else {
                (None, Vec::new())
            }
        };

        let command = Self::resolve_default_command(
            session.agent_kind,
            prev_cmd.as_deref(),
            session.resume_token.as_deref(),
        );
        let mut env_vars = prev_env;
        if let Some(ref tok) = session.resume_token {
            env_vars.push(("KEEL_RESUME_TOKEN".to_string(), tok.clone()));
        }

        let pgid = self
            .start_session(
                session_id,
                &session.worktree_id,
                session.stream_id,
                session.agent_kind,
                Path::new(&wt.worktree_path),
                command,
                env_vars,
                None,
            )
            .await?;

        self.transition_state(session_id, AgentState::Idle);
        let _ = self
            .store
            .update_session_resumed(session_id, AgentState::Idle, pgid, now_ms());

        Ok(pgid)
    }

    /// 终止并彻底清理会话（包含进程树与 `/tmp/keel-hooks-<session_id>/`）
    pub fn terminate_and_cleanup(&self, session_id: &str) -> Vec<u32> {
        let (pid_opt, pgid_opt) = {
            let db_pgid = self
                .store
                .get_session(session_id)
                .ok()
                .flatten()
                .and_then(|s| s.pgid);
            self.get_pid_pgid_with_db_fallback(session_id, db_pgid)
        };

        let mut killed = self.pty_manager.kill_session_tree(session_id);
        if killed.is_empty() && (pid_opt.is_some() || pgid_opt.is_some()) {
            killed = kill_process_tree(pid_opt, pgid_opt);
        }

        if let Ok(mut map) = self.sessions.lock() {
            map.remove(session_id);
        }
        Self::cleanup_hook_dir(session_id);
        let _ = self
            .store
            .update_session_state(session_id, AgentState::Done, None, now_ms());
        killed
    }

    /// 查询会话当前 `(pid, pgid)`（结合 PtyManager / ACP 句柄与数据库回退）
    pub fn get_pid_pgid_with_db_fallback(
        &self,
        session_id: &str,
        db_pgid: Option<i32>,
    ) -> (Option<u32>, Option<i32>) {
        if let Some((pid, pgid)) = self.pty_manager.get_pid_pgid(session_id) {
            return (pid, pgid.or(db_pgid));
        }
        if let Ok(map) = self.sessions.lock() {
            if let Some(sess) = map.get(session_id) {
                if let Some(ref acp) = sess.acp_handle {
                    return (Some(acp.pid), Some(acp.pgid));
                }
            }
        }
        (db_pgid.map(|g| g as u32), db_pgid)
    }

    /// 第 1 层轮询：读取每个会话 `/tmp/keel-hooks-<session_id>/events.jsonl` 的新增事件行
    pub fn poll_hook_files(&self) {
        let mut updates: Vec<(String, Vec<String>)> = Vec::new();
        {
            let mut map = self.sessions.lock().expect("Tracker sessions 锁已中毒");
            for (sid, sess) in map.iter_mut() {
                let path = sess.hook_dir.join("events.jsonl");
                let Ok(mut file) = OpenOptions::new().read(true).open(&path) else {
                    continue;
                };
                let Ok(meta) = file.metadata() else {
                    continue;
                };
                if meta.len() <= sess.hook_read_offset {
                    continue;
                }
                if file.seek(SeekFrom::Start(sess.hook_read_offset)).is_err() {
                    continue;
                }
                let mut reader = BufReader::new(file);
                let mut lines = Vec::new();
                let mut line_buf = String::new();
                loop {
                    line_buf.clear();
                    match reader.read_line(&mut line_buf) {
                        Ok(0) => break,
                        Ok(n) => {
                            sess.hook_read_offset += n as u64;
                            let trimmed = line_buf.trim().to_string();
                            if !trimmed.is_empty() {
                                lines.push(trimmed);
                            }
                        }
                        Err(_) => break,
                    }
                }
                if !lines.is_empty() {
                    updates.push((sid.clone(), lines));
                }
            }
        }

        for (sid, lines) in updates {
            for line in lines {
                self.process_hook_event_line(&sid, &line);
            }
        }
    }

    fn process_hook_event_line(&self, session_id: &str, line: &str) {
        let Ok(val) = serde_json::from_str::<Value>(line) else {
            return;
        };

        // 第 1 层隔离 Hook 结构化 Token / Cost 实时提取
        let hook_cost_update = {
            let mut map = self.sessions.lock().expect("Tracker sessions 锁已中毒");
            map.get_mut(session_id)
                .and_then(|sess| sess.cost_parser.feed_structured_json_with_source(&val, CostSource::Hook))
        };
        if let Some(usage) = hook_cost_update {
            let _ = self.event_tx.send(TrackerEvent::CostUpdated(usage));
        }

        let ev_name = val
            .get("event")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let payload = val
            .get("payload")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();

        if ev_name.contains("permission")
            || (ev_name.contains("notification") && is_permission_like(&payload.to_ascii_lowercase()))
        {
            self.emit_permission_request(
                session_id,
                "hook_permission".to_string(),
                if payload.is_empty() {
                    "Hook 触发权限审批请求".to_string()
                } else {
                    payload.clone()
                },
                Some(payload),
                PendingPermissionTarget::Pty {
                    session_id: session_id.to_string(),
                },
            );
        } else if ev_name.contains("pretooluse") || ev_name.contains("working") {
            self.transition_state(session_id, AgentState::Working);
        } else if ev_name.contains("stop")
            || ev_name.contains("idle")
            || ev_name.contains("notification")
        {
            self.transition_state(session_id, AgentState::Idle);
        } else if ev_name.contains("error") {
            self.transition_state(session_id, AgentState::Error);
        } else if ev_name.contains("done") {
            self.transition_state(session_id, AgentState::Done);
        }
    }

    /// 第 3 层静默超时检测：长时间无输出将 `Working` 状态优雅回落至 `Idle`，并冲刷残留未换行成本统计
    fn check_silence_timeouts(&self) {
        let (to_idle, stale_costs): (Vec<String>, Vec<SessionCostUsage>) = {
            let mut map = self.sessions.lock().expect("Tracker sessions 锁已中毒");
            let now = Instant::now();
            let mut idle_sids = Vec::new();
            let mut costs = Vec::new();

            for (sid, s) in map.iter_mut() {
                if let Some(usage) = s.cost_parser.flush_if_stale() {
                    costs.push(usage);
                }
                if s.transport_mode == TransportMode::Pty
                    && s.state == AgentState::Working
                    && now.duration_since(s.last_output_at)
                        >= Duration::from_millis(SILENCE_TO_IDLE_MS)
                {
                    idle_sids.push(sid.clone());
                }
            }
            (idle_sids, costs)
        };

        for usage in stale_costs {
            let _ = self.event_tx.send(TrackerEvent::CostUpdated(usage));
        }
        for sid in to_idle {
            self.transition_state(&sid, AgentState::Idle);
        }
    }

    /// 原子切换会话状态、落盘 SQLite 并派发 `event.agent_state`
    pub fn transition_state(&self, session_id: &str, new_state: AgentState) {
        let changed = {
            let mut map = self.sessions.lock().expect("Tracker sessions 锁已中毒");
            let Some(sess) = map.get_mut(session_id) else {
                return;
            };
            if sess.state == new_state {
                return;
            }
            sess.state = new_state;
            if new_state != AgentState::WaitingPermission {
                sess.last_permission_prompt_sig = None;
            }
            (sess.worktree_id.clone(), new_state)
        };

        let _ = self
            .store
            .update_session_state(session_id, changed.1, None, now_ms());
        let _ = self.store.sync_session_state_to_race(session_id, changed.1);
        let _ = self.event_tx.send(TrackerEvent::AgentStateChanged {
            session_id: session_id.to_string(),
            worktree_id: changed.0,
            state: changed.1,
        });
    }

    fn emit_permission_request(
        &self,
        session_id: &str,
        tool_name: String,
        description: String,
        command_preview: Option<String>,
        target: PendingPermissionTarget,
    ) {
        let worktree_id = {
            let map = self.sessions.lock().expect("Tracker sessions 锁已中毒");
            map.get(session_id)
                .map(|s| s.worktree_id.clone())
                .unwrap_or_default()
        };
        let request_id = format!("perm-{}", Uuid::new_v4());
        {
            let mut perms = self
                .pending_permissions
                .lock()
                .expect("pending_permissions 锁已中毒");
            perms.insert(request_id.clone(), target);
        }

        self.transition_state(session_id, AgentState::WaitingPermission);

        let req = PermissionRequest {
            request_id,
            session_id: session_id.to_string(),
            worktree_id,
            tool_name,
            description,
            command_preview,
            created_at: now_ms(),
        };
        let _ = self.event_tx.send(TrackerEvent::PermissionRequested(req));
    }
}

async fn send_acp_json<T: serde::Serialize>(
    stdin: &Arc<TokioMutex<ChildStdin>>,
    msg: &T,
) -> Result<(), TrackerError> {
    let mut line = serde_json::to_vec(msg).map_err(|e| TrackerError::Acp(e.to_string()))?;
    line.push(b'\n');
    let mut guard = stdin.lock().await;
    guard.write_all(&line).await?;
    guard.flush().await?;
    Ok(())
}

fn is_permission_like(lower: &str) -> bool {
    [
        "permission",
        "approve",
        "allow once",
        "allow always",
        "waiting for approval",
        "confirm",
        "授权",
        "审批",
    ]
    .iter()
    .any(|kw| lower.contains(kw))
}

fn is_permission_prompt_tail(lower: &str) -> bool {
    is_permission_like(lower)
        || lower.contains("[y/n]")
        || lower.contains("(y/n)")
        || lower.contains("[y/n/a]")
}

/// 探测本机 `$PATH` 中已安装的编程 Agent CLI 与 `.keel.toml` 自定义预设
pub fn detect_available_agents(repo_config: Option<&KeelConfig>) -> Vec<AvailableAgentInfo> {
    let shell_bin = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".to_string());
    let mut list = Vec::with_capacity(8);

    // 内置生态 CLI Agent（按展示优先级依次探测）
    let builtin_specs: [(AgentKind, &str, &str, &str); 5] = [
        (AgentKind::Claude, "claude", "Claude Code", "claude"),
        (AgentKind::Codex, "codex", "Codex", "codex"),
        (AgentKind::Gemini, "gemini", "Gemini CLI", "gemini"),
        (AgentKind::Opencode, "opencode", "OpenCode", "opencode"),
        (AgentKind::Aider, "aider", "Aider", "aider"),
    ];
    for (kind, id, display_name, binary) in builtin_specs {
        let resolved_path = find_executable_in_path(binary);
        list.push(AvailableAgentInfo {
            kind,
            id: id.to_string(),
            display_name: display_name.to_string(),
            binary: binary.to_string(),
            installed: resolved_path.is_some(),
            resolved_path,
            is_custom: false,
        });
    }

    // ACP 结构化协议代理（优先匹配 claude --acp，若独立提供 acp 二进制亦可探测）
    let acp_resolved = find_executable_in_path("claude").or_else(|| find_executable_in_path("acp"));
    let acp_binary = if find_executable_in_path("acp").is_some()
        && find_executable_in_path("claude").is_none()
    {
        "acp"
    } else {
        "claude"
    };
    list.push(AvailableAgentInfo {
        kind: AgentKind::Acp,
        id: "acp".to_string(),
        display_name: "ACP Agent".to_string(),
        binary: acp_binary.to_string(),
        installed: acp_resolved.is_some(),
        resolved_path: acp_resolved,
        is_custom: false,
    });

    // 原生 Shell 终端
    let shell_resolved =
        find_executable_in_path(&shell_bin).or_else(|| find_executable_in_path("/bin/sh"));
    list.push(AvailableAgentInfo {
        kind: AgentKind::Shell,
        id: "shell".to_string(),
        display_name: "Shell".to_string(),
        binary: shell_bin,
        installed: shell_resolved.is_some(),
        resolved_path: shell_resolved,
        is_custom: false,
    });

    // `.keel.toml` 中配置的自定义 Agent 预设
    if let Some(cfg) = repo_config {
        for preset in &cfg.agents.presets {
            let binary = preset.command.first().cloned().unwrap_or_default();
            let resolved_path = find_executable_in_path(&binary);
            list.push(AvailableAgentInfo {
                kind: AgentKind::Custom,
                id: preset.id.clone(),
                display_name: preset.display_name.clone(),
                binary,
                installed: resolved_path.is_some(),
                resolved_path,
                is_custom: true,
            });
        }
    }

    list
}

/// 在 `$PATH`（或直接路径）中查找具有可执行权限的常规文件并返回绝对路径
pub fn find_executable_in_path(binary: &str) -> Option<String> {
    let trimmed = binary.trim();
    if trimmed.is_empty() {
        return None;
    }

    if trimmed.contains('/') {
        let path = Path::new(trimmed);
        if is_executable_file(path) {
            return Some(to_absolute_path_string(path));
        }
        return None;
    }

    let path_env = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_env) {
        let candidate = dir.join(trimmed);
        if is_executable_file(&candidate) {
            return Some(to_absolute_path_string(&candidate));
        }
    }
    None
}

fn is_executable_file(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    (meta.permissions().mode() & 0o111) != 0
}

fn to_absolute_path_string(path: &Path) -> String {
    if path.is_absolute() {
        path.to_string_lossy().into_owned()
    } else if let Ok(cwd) = std::env::current_dir() {
        cwd.join(path).to_string_lossy().into_owned()
    } else {
        path.to_string_lossy().into_owned()
    }
}
