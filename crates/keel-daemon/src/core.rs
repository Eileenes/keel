//! Keel 守护进程核心协调上下文（`DaemonCore`）
//!
//! 统一编排 `ReviewStore`、`PtyManager`、`AgentTracker`、`WorktreeWatcher`、
//! `ClientRegistry` 与 `ExtensionGateway`，并负责将内部流事件与状态变更
//! 实时广播到所有在线 UDS 客户端。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Instant;

use keel_protocol::rpc::events;
use keel_protocol::{
    AgentKind, AgentState, AvailableAgentInfo, BotChatResult, CheckpointRestoreResult,
    CheckpointTrigger, DiveAuditRecord, DiveCommandKind, GlobalMemorySummary, KeelConfig,
    ProcessMetrics, QueuedPromptItem, Repo, Session, TransportMode, Worktree, WorktreeCheckpoint,
    WorktreeStatus,
};
use serde_json::{json, Value};
use thiserror::Error;
use tokio::sync::{watch, Mutex as TokioMutex, Notify};
use uuid::Uuid;

use crate::agent_tracker::{self, AgentTracker, TrackerError, TrackerEvent};
use crate::bot_engine::{BotEngineError, PersonalBotEngine};
use crate::bot_memory::{self, BotMemoryStore};
use crate::channel_bridge::ChannelBridge;
use crate::config::{self, ConfigError};
use crate::dive_bridge::DiveBridge;
use crate::extension_gateway::ExtensionGateway;
use crate::process_monitor::{self, now_ms};
use crate::pty_manager::{kill_process_tree, PtyManager, PtyStreamEvent};
use crate::race_manager::RaceManager;
use crate::review_store::{ReviewStore, StoreError};
use crate::uds_server::ClientRegistry;
use crate::worktree_engine::{self, WorktreeError, WorktreeWatcher};

/// 核心服务层统一错误
#[derive(Debug, Error)]
pub enum CoreError {
    /// 存储层错误
    #[error("{0}")]
    Store(#[from] StoreError),

    /// 配置错误
    #[error("{0}")]
    Config(#[from] ConfigError),

    /// Worktree / Git 错误
    #[error("{0}")]
    Worktree(#[from] WorktreeError),

    /// Agent 追踪或启动错误
    #[error("{0}")]
    Tracker(#[from] TrackerError),

    /// 找不到目标实体
    #[error("资源不存在: {0}")]
    NotFound(String),

    /// 非法请求参数或状态冲突
    #[error("操作无效: {0}")]
    Invalid(String),
}

/// 守护进程共享核心运行时状态
#[derive(Clone)]
pub struct DaemonCore {
    pub started_at: Instant,
    pub socket_path: PathBuf,
    pub store: ReviewStore,
    pub pty_manager: PtyManager,
    pub agent_tracker: AgentTracker,
    pub watcher: Arc<WorktreeWatcher>,
    pub registry: ClientRegistry,
    pub extension_gateway: ExtensionGateway,
    pub bot_memory: BotMemoryStore,
    pub bot_engine: PersonalBotEngine,
    pub channel_bridge: ChannelBridge,
    pub dive_bridge: DiveBridge,
    next_stream_id: Arc<AtomicU32>,
    queue_dispatch_lock: Arc<TokioMutex<()>>,
    checkpoint_lock: Arc<std::sync::Mutex<()>>,
    shutdown_tx: watch::Sender<bool>,
    channel_sync_notify: Arc<Notify>,
}

impl DaemonCore {
    /// 初始化守护进程核心上下文并启动内部事件转发循环
    pub fn new(socket_path: PathBuf, db_path: &Path) -> Result<Arc<Self>, CoreError> {
        let bot_dir = bot_memory::resolve_bot_dir(None);
        Self::new_with_bot_dir(socket_path, db_path, bot_dir)
    }

    /// 使用显式指定的 `bot_dir` 初始化守护进程核心上下文（用于 `--bot-dir` 与隔离测试）
    pub fn new_with_bot_dir(
        socket_path: PathBuf,
        db_path: &Path,
        bot_dir: PathBuf,
    ) -> Result<Arc<Self>, CoreError> {
        let store = ReviewStore::open(db_path)?;
        let initial_stream_id = store.max_stream_id()?.saturating_add(1).max(1);
        Self::with_store_and_bot_dir(socket_path, store, initial_stream_id, bot_dir)
    }

    /// 使用指定的 `ReviewStore`（例如内存数据库用于测试）构造核心上下文
    pub fn with_store(
        socket_path: PathBuf,
        store: ReviewStore,
        initial_stream_id: u32,
    ) -> Result<Arc<Self>, CoreError> {
        let bot_dir = bot_memory::resolve_bot_dir(None);
        Self::with_store_and_bot_dir(socket_path, store, initial_stream_id, bot_dir)
    }

    /// 使用指定的 `ReviewStore` 与 `bot_dir` 构造核心上下文
    pub fn with_store_and_bot_dir(
        socket_path: PathBuf,
        store: ReviewStore,
        initial_stream_id: u32,
        bot_dir: PathBuf,
    ) -> Result<Arc<Self>, CoreError> {
        let (pty_manager, mut pty_rx) = PtyManager::new();
        let (agent_tracker, mut tracker_rx) =
            AgentTracker::new(store.clone(), pty_manager.clone());
        let (watcher, mut watch_rx) = WorktreeWatcher::new()?;
        let registry = ClientRegistry::new();
        let extension_gateway = ExtensionGateway::new();
        let bot_memory = BotMemoryStore::new(bot_dir);
        let bot_engine = PersonalBotEngine::new(bot_memory.clone());
        let channel_bridge = ChannelBridge::new();
        let dive_bridge = DiveBridge::new();
        let (shutdown_tx, _) = watch::channel(false);
        let channel_sync_notify = Arc::new(Notify::new());

        // 若重启后仍有库中记录的活跃 worktree，恢复文件变更监听
        if let Ok(active_wts) = store.list_worktrees(None, false) {
            for wt in active_wts {
                let p = Path::new(&wt.worktree_path);
                if p.exists() {
                    watcher.watch(p, &wt.id);
                }
            }
        }

        let core = Arc::new(Self {
            started_at: Instant::now(),
            socket_path,
            store,
            pty_manager,
            agent_tracker,
            watcher,
            registry,
            extension_gateway,
            bot_memory,
            bot_engine,
            channel_bridge,
            dive_bridge,
            next_stream_id: Arc::new(AtomicU32::new(initial_stream_id.max(1))),
            queue_dispatch_lock: Arc::new(TokioMutex::new(())),
            checkpoint_lock: Arc::new(std::sync::Mutex::new(())),
            shutdown_tx,
            channel_sync_notify,
        });

        // 桥接 1：PTY 输出字节 & 退出事件 -> AgentTracker + ClientRegistry
        let core_pty = Arc::clone(&core);
        tokio::spawn(async move {
            while let Some(ev) = pty_rx.recv().await {
                match ev {
                    PtyStreamEvent::Output {
                        session_id,
                        stream_id,
                        data,
                    } => {
                        core_pty.agent_tracker.on_pty_output(&session_id, &data);
                        core_pty.registry.publish_pty_output(stream_id, &data);
                    }
                    PtyStreamEvent::Exited {
                        session_id,
                        stream_id: _,
                        exit_code,
                    } => {
                        core_pty
                            .agent_tracker
                            .on_process_exited(&session_id, exit_code);
                    }
                }
            }
        });

        // 桥接 2：AgentTracker 状态变化 / 权限请求 / ACP 输出 -> ClientRegistry
        let core_trk = Arc::clone(&core);
        tokio::spawn(async move {
            while let Some(ev) = tracker_rx.recv().await {
                match ev {
                    TrackerEvent::AgentStateChanged {
                        session_id,
                        worktree_id,
                        state,
                    } => {
                        core_trk.registry.broadcast_event(
                            events::AGENT_STATE,
                            &serde_json::json!({
                                "session_id": session_id,
                                "worktree_id": worktree_id,
                                "state": state,
                            }),
                        );
                        // 当会话转入 Idle 或 Done 时，异步检查 Steering Queue 自动派发下一条排队指令
                        if matches!(state, AgentState::Idle | AgentState::Done) {
                            let core_queue = Arc::clone(&core_trk);
                            tokio::spawn(async move {
                                core_queue
                                    .try_dispatch_next_queued_prompt(&session_id, &worktree_id)
                                    .await;
                            });
                        }
                    }
                    TrackerEvent::PermissionRequested(req) => {
                        core_trk
                            .registry
                            .broadcast_event(events::PERMISSION_REQUESTED, &req);
                    }
                    TrackerEvent::StreamOutput {
                        session_id,
                        stream_id,
                        data,
                    } => {
                        core_trk
                            .pty_manager
                            .push_external_history(&session_id, &data);
                        core_trk.registry.publish_pty_output(stream_id, &data);
                    }
                    TrackerEvent::CostUpdated(usage) => {
                        let sid = usage.session_id.clone();
                        let _ = core_trk.store.upsert_session_cost(&usage);
                        let canonical = core_trk
                            .store
                            .get_session_cost(&sid)
                            .ok()
                            .flatten()
                            .unwrap_or(usage);
                        core_trk
                            .registry
                            .broadcast_event(events::COST_UPDATED, &canonical);
                    }
                }
            }
        });

        // 桥接 3：WorktreeWatcher 防抖文件变动 -> event.git_changed
        let core_watch = Arc::clone(&core);
        tokio::spawn(async move {
            while let Some((worktree_id, commit_hash)) = watch_rx.recv().await {
                core_watch.registry.broadcast_event(
                    events::GIT_CHANGED,
                    &serde_json::json!({
                        "worktree_id": worktree_id,
                        "commit_hash": commit_hash,
                    }),
                );
            }
        });

        Ok(core)
    }

    /// 分配单调递增的 PTY 多路复用 `stream_id`（始终为正整数）
    pub fn allocate_stream_id(&self) -> u32 {
        self.next_stream_id.fetch_add(1, Ordering::Relaxed)
    }

    /// 注册仓库（若同路径已存在则返回现有记录）
    pub fn add_repo(&self, root_path: &str, name: Option<&str>) -> Result<Repo, CoreError> {
        let (canonical_path, default_branch) =
            worktree_engine::verify_git_repo(Path::new(root_path))?;
        let canonical_str = canonical_path.to_string_lossy().into_owned();

        if let Some(existing) = self.store.get_repo_by_path(&canonical_str)? {
            return Ok(existing);
        }

        let resolved_name = name
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| {
                canonical_path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("repo")
                    .to_string()
            });

        let repo = Repo {
            id: format!("repo-{}", Uuid::new_v4()),
            name: resolved_name,
            root_path: canonical_str,
            default_branch,
            created_at: now_ms(),
        };
        self.store.insert_repo(&repo)?;
        Ok(repo)
    }

    /// 创建隔离 Worktree 并启动绑定的初始 Agent 会话
    #[allow(clippy::too_many_arguments)]
    pub async fn create_worktree_with_session(
        &self,
        repo_id: &str,
        name: &str,
        base_ref: Option<&str>,
        agent_kind: AgentKind,
        command: Option<&[String]>,
        prompt: Option<&str>,
        branch_override: Option<&str>,
    ) -> Result<(Worktree, Session), CoreError> {
        self.create_worktree_with_preset_session(
            repo_id,
            name,
            base_ref,
            agent_kind,
            command,
            prompt,
            branch_override,
            None,
        )
        .await
    }

    /// 创建隔离 Worktree 并启动绑定的初始 Agent 会话（支持指定 `.keel.toml` 预设 ID）
    #[allow(clippy::too_many_arguments)]
    pub async fn create_worktree_with_preset_session(
        &self,
        repo_id: &str,
        name: &str,
        base_ref: Option<&str>,
        agent_kind: AgentKind,
        command: Option<&[String]>,
        prompt: Option<&str>,
        branch_override: Option<&str>,
        preset_id: Option<&str>,
    ) -> Result<(Worktree, Session), CoreError> {
        let repo = self
            .store
            .get_repo(repo_id)?
            .ok_or_else(|| CoreError::NotFound(format!("仓库 {repo_id}")))?;
        let repo_root = Path::new(&repo.root_path);
        let cfg = config::load_repo_config(repo_root)?;

        let effective_base = base_ref
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned)
            .or_else(|| cfg.worktree.default_base.clone())
            .unwrap_or_else(|| repo.default_branch.clone());

        let wt_id = format!("wt-{}", Uuid::new_v4());
        let db_used_ports = self.store.list_active_allocated_ports()?;
        let allocated_port = worktree_engine::allocate_isolated_port(&cfg.ports, &db_used_ports)?;

        let branch_name = branch_override
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| format!("keel/{}", sanitize_branch_segment(name)));

        let wt_path = worktree_engine::create_worktree(
            repo_root,
            &cfg,
            name,
            &branch_name,
            &effective_base,
            allocated_port,
            &wt_id,
        )?;

        let wt = Worktree {
            id: wt_id,
            repo_id: repo_id.to_string(),
            name: name.to_string(),
            branch: branch_name,
            base_ref: effective_base,
            worktree_path: wt_path.to_string_lossy().into_owned(),
            allocated_port,
            status: WorktreeStatus::Active,
            created_at: now_ms(),
        };
        self.store.insert_worktree(&wt)?;
        self.watcher.watch(&wt_path, &wt.id);

        let session = self
            .spawn_session_for_worktree_with_preset(&wt, &cfg, agent_kind, command, prompt, preset_id)
            .await?;

        Ok((wt, session))
    }

    /// 探测本机可用的生态 CLI Agent 与 `.keel.toml` 自定义预设
    pub fn available_agents(&self, repo_id: Option<&str>) -> Result<Vec<AvailableAgentInfo>, CoreError> {
        let cfg_opt = if let Some(rid) = repo_id.map(str::trim).filter(|s| !s.is_empty()) {
            let repo = self
                .store
                .get_repo(rid)?
                .ok_or_else(|| CoreError::NotFound(format!("仓库 {rid}")))?;
            Some(config::load_repo_config(Path::new(&repo.root_path))?)
        } else {
            None
        };
        Ok(agent_tracker::detect_available_agents(cfg_opt.as_ref()))
    }

    /// 广播 `event.queue_updated` 事件给所有在线 UDS 客户端
    pub fn broadcast_queue_updated(&self, session_id: &str, worktree_id: &str, pending_count: usize) {
        self.registry.broadcast_event(
            events::QUEUE_UPDATED,
            &serde_json::json!({
                "session_id": session_id,
                "worktree_id": worktree_id,
                "pending_count": pending_count,
            }),
        );
    }

    /// 将指令加入会话 Steering Queue；若 `dispatch_if_idle == true` 且满足条件则立即直发
    pub async fn enqueue_session_prompt(
        &self,
        session_id: &str,
        prompt_text: &str,
        dispatch_if_idle: bool,
    ) -> Result<(QueuedPromptItem, bool), CoreError> {
        if prompt_text.trim().is_empty() {
            return Err(CoreError::Invalid("排队指令内容不能为空".to_string()));
        }

        let _guard = self.queue_dispatch_lock.lock().await;
        let session = self
            .store
            .get_session(session_id)?
            .ok_or_else(|| CoreError::NotFound(format!("会话 {session_id}")))?;
        let live_state = self
            .agent_tracker
            .get_session_state(session_id)
            .unwrap_or(session.state);
        let pending_count = self.store.count_pending_queue(session_id)?;

        // 仅当队列当前为空、会话处于 Idle/Done 且底层进程仍存活时，允许立即派发
        if dispatch_if_idle
            && pending_count == 0
            && matches!(live_state, AgentState::Idle | AgentState::Done)
            && !self.agent_tracker.is_process_exited(session_id)
        {
            match self
                .agent_tracker
                .dispatch_prompt(session_id, prompt_text)
                .await
            {
                Ok(()) => {
                    let item = self.store.insert_dispatched_prompt(
                        session_id,
                        &session.worktree_id,
                        prompt_text,
                    )?;
                    self.broadcast_queue_updated(session_id, &session.worktree_id, 0);
                    return Ok((item, true));
                }
                Err(err) => {
                    tracing::warn!(
                        "即时派发排队指令失败，已自动回落为入队等待 (session={session_id}): {err}"
                    );
                }
            }
        }

        let item = self
            .store
            .enqueue_prompt(session_id, &session.worktree_id, prompt_text)?;
        let new_pending = self.store.count_pending_queue(session_id)?;
        self.broadcast_queue_updated(session_id, &session.worktree_id, new_pending);
        Ok((item, false))
    }

    /// 当会话变为 `Idle` 或 `Done` 时自动弹出下一条排队指令并注入底层会话
    pub async fn try_dispatch_next_queued_prompt(&self, session_id: &str, worktree_id: &str) {
        let _guard = self.queue_dispatch_lock.lock().await;
        let Some(live_state) = self.agent_tracker.get_session_state(session_id) else {
            return;
        };
        if !matches!(live_state, AgentState::Idle | AgentState::Done)
            || self.agent_tracker.is_process_exited(session_id)
        {
            return;
        }

        let next_item = match self.store.pop_next_pending_prompt(session_id) {
            Ok(Some(item)) => item,
            Ok(None) => return,
            Err(err) => {
                tracing::warn!("读取 Steering Queue 下一条指令失败 (session={session_id}): {err}");
                return;
            }
        };

        // Steering Queue 自动派发前静默打快照（零污染、失败不阻断排队派发主流程）
        let prompt_preview: String = next_item.prompt_text.chars().take(24).collect();
        let cp_label = format!("排队指令派发前: {prompt_preview}");
        if let Err(err) = self.create_checkpoint(
            worktree_id,
            Some(&cp_label),
            CheckpointTrigger::BeforeQueueDispatch,
        ) {
            tracing::warn!(
                "Steering Queue 派发前自动打快照失败（不阻断主流程，wt={worktree_id}）: {err}"
            );
        }

        if let Err(err) = self
            .agent_tracker
            .dispatch_prompt(session_id, &next_item.prompt_text)
            .await
        {
            tracing::warn!(
                "自动派发 Steering Queue 指令失败，已回滚为 pending (session={session_id}, item={}): {err}",
                next_item.id
            );
            let _ = self.store.restore_pending_prompt(&next_item.id);
            return;
        }

        let remaining = self.store.count_pending_queue(session_id).unwrap_or(0);
        self.broadcast_queue_updated(session_id, worktree_id, remaining);
    }

    /// 在指定 Worktree 中派生并绑定新的 Agent 会话
    pub async fn spawn_session_for_worktree(
        &self,
        wt: &Worktree,
        cfg: &KeelConfig,
        agent_kind: AgentKind,
        command: Option<&[String]>,
        prompt: Option<&str>,
    ) -> Result<Session, CoreError> {
        self.spawn_session_for_worktree_with_preset(wt, cfg, agent_kind, command, prompt, None)
            .await
    }

    /// 在指定 Worktree 中派生并绑定新的 Agent 会话（支持指定 `.keel.toml` 预设 ID）
    pub async fn spawn_session_for_worktree_with_preset(
        &self,
        wt: &Worktree,
        cfg: &KeelConfig,
        agent_kind: AgentKind,
        command: Option<&[String]>,
        prompt: Option<&str>,
        preset_id: Option<&str>,
    ) -> Result<Session, CoreError> {
        let resolved_cmd = AgentTracker::resolve_command_with_config(
            agent_kind,
            command,
            None,
            Some(cfg),
            preset_id,
        );
        if resolved_cmd.is_empty() {
            return Err(CoreError::Invalid(
                "使用 custom Agent 时必须传入 command 或在 .keel.toml 中配置 [[agents.presets]]"
                    .to_string(),
            ));
        }

        let session_id = format!("sess-{}", Uuid::new_v4());
        let stream_id = self.allocate_stream_id();
        let transport_mode = match agent_kind {
            AgentKind::Acp => TransportMode::Acp,
            _ => TransportMode::Pty,
        };

        let mut session = Session {
            id: session_id.clone(),
            stream_id,
            worktree_id: wt.id.clone(),
            agent_kind,
            transport_mode,
            state: AgentState::Starting,
            pgid: None,
            resume_token: None,
            last_rss_bytes: 0,
            peak_rss_bytes: 0,
            updated_at: now_ms(),
        };
        self.store.insert_session(&session)?;

        let env_vars = vec![
            (cfg.ports.env_var.clone(), wt.allocated_port.to_string()),
            (
                "KEEL_SOCKET_PATH".to_string(),
                self.socket_path.to_string_lossy().into_owned(),
            ),
        ];

        let pgid = self
            .agent_tracker
            .start_session(
                &session_id,
                &wt.id,
                stream_id,
                agent_kind,
                Path::new(&wt.worktree_path),
                resolved_cmd,
                env_vars,
                prompt.map(ToOwned::to_owned),
            )
            .await?;

        session.pgid = pgid;
        session.updated_at = now_ms();
        Ok(self.store.get_session(&session_id)?.unwrap_or(session))
    }

    /// 归档 Worktree（清理 PGID 整棵进程树、临时 Hook 目录、文件监听并删除工作树）
    pub fn archive_worktree(
        &self,
        worktree_id: &str,
        force_kill_pgid: bool,
        delete_branch: bool,
    ) -> Result<(bool, Vec<u32>), CoreError> {
        let wt = self
            .store
            .get_worktree(worktree_id)?
            .ok_or_else(|| CoreError::NotFound(format!("Worktree {worktree_id}")))?;
        let repo = self
            .store
            .get_repo(&wt.repo_id)?
            .ok_or_else(|| CoreError::NotFound(format!("仓库 {}", wt.repo_id)))?;
        let cfg = config::load_repo_config(Path::new(&repo.root_path))?;

        let mut killed_pids = Vec::new();
        if force_kill_pgid {
            let live_sessions = self.store.list_live_sessions()?;
            for sess in live_sessions {
                if sess.worktree_id == worktree_id {
                    let mut killed = self.agent_tracker.terminate_and_cleanup(&sess.id);
                    if killed.is_empty() && sess.pgid.is_some() {
                        killed = kill_process_tree(sess.pgid.map(|g| g as u32), sess.pgid);
                    }
                    killed_pids.extend(killed);
                }
            }
        }

        self.watcher.unwatch(Path::new(&wt.worktree_path));
        worktree_engine::remove_worktree(
            Path::new(&repo.root_path),
            Path::new(&wt.worktree_path),
            &wt.branch,
            &cfg,
            wt.allocated_port,
            &wt.id,
            delete_branch,
        )?;

        if let Err(err) =
            worktree_engine::prune_worktree_checkpoint_refs(Path::new(&repo.root_path), worktree_id)
        {
            tracing::warn!("归档 Worktree 时清理快照引用失败 (wt={worktree_id}): {err}");
        }

        self.store
            .update_worktree_status(worktree_id, WorktreeStatus::Archived)?;

        Ok((true, killed_pids))
    }

    // ==================== 零污染 Agent 轮次快照（Checkpoint / Time-Travel） ====================

    /// 为指定 Worktree 创建零污染轮次快照并写入 SQLite 与隐藏 Git 引用
    pub fn create_checkpoint(
        &self,
        worktree_id: &str,
        label: Option<&str>,
        trigger: CheckpointTrigger,
    ) -> Result<WorktreeCheckpoint, CoreError> {
        let _guard = self.checkpoint_lock.lock().expect("checkpoint_lock 锁已中毒");
        let wt = self
            .store
            .get_worktree(worktree_id)?
            .ok_or_else(|| CoreError::NotFound(format!("Worktree {worktree_id}")))?;

        let seq = self.store.next_checkpoint_seq(worktree_id)?;
        let resolved_label = label
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| match trigger {
                CheckpointTrigger::Manual => format!("手动快照 #{seq}"),
                CheckpointTrigger::BeforeDispatch => format!("派发批注前 #{seq}"),
                CheckpointTrigger::BeforeQueueDispatch => format!("排队派发前 #{seq}"),
                CheckpointTrigger::AgentDone => format!("Agent 轮次完成 #{seq}"),
                CheckpointTrigger::BeforeSync => format!("同步基准前 #{seq}"),
                CheckpointTrigger::BeforeRestore => "回滚前自动备份".to_string(),
            });

        let (head_commit, snapshot_oid, snapshot_ref, files_changed) =
            worktree_engine::create_zero_pollution_checkpoint(&wt, seq, &resolved_label)?;

        let checkpoint = WorktreeCheckpoint {
            id: format!("cp-{}", Uuid::new_v4()),
            worktree_id: wt.id.clone(),
            seq,
            label: resolved_label,
            trigger,
            head_commit,
            snapshot_oid,
            snapshot_ref,
            files_changed,
            created_at: now_ms(),
        };
        self.store.insert_checkpoint(&checkpoint)?;

        self.registry.broadcast_event(
            events::CHECKPOINT_CREATED,
            &serde_json::json!({ "checkpoint": &checkpoint }),
        );
        Ok(checkpoint)
    }

    /// 安全时光倒流回滚到指定快照（回滚前先自动创建 `BeforeRestore` 备份快照，绝不动 `HEAD` 与真实 `.git/index`）
    pub fn restore_checkpoint(
        &self,
        checkpoint_id: &str,
    ) -> Result<CheckpointRestoreResult, CoreError> {
        let target = self
            .store
            .get_checkpoint(checkpoint_id)?
            .ok_or_else(|| CoreError::NotFound(format!("快照 {checkpoint_id}")))?;
        let wt = self
            .store
            .get_worktree(&target.worktree_id)?
            .ok_or_else(|| CoreError::NotFound(format!("Worktree {}", target.worktree_id)))?;

        // 回滚前必先自动生成安全备份快照，支持随时双向时光机恢复
        let backup_checkpoint = self.create_checkpoint(
            &wt.id,
            Some("回滚前自动备份"),
            CheckpointTrigger::BeforeRestore,
        )?;

        let (restored_files, removed_files) =
            worktree_engine::restore_zero_pollution_checkpoint(&wt, &target.snapshot_oid)?;

        let current_head = worktree_engine::current_head_hash(Path::new(&wt.worktree_path));
        self.registry.broadcast_event(
            events::GIT_CHANGED,
            &serde_json::json!({
                "worktree_id": wt.id,
                "commit_hash": current_head,
            }),
        );

        Ok(CheckpointRestoreResult {
            restored_checkpoint: target,
            backup_checkpoint: Some(backup_checkpoint),
            restored_files,
            removed_files,
        })
    }

    /// 删除指定快照记录及其对应的隐藏 Git 引用
    pub fn delete_checkpoint(&self, checkpoint_id: &str) -> Result<bool, CoreError> {
        let Some(cp) = self.store.get_checkpoint(checkpoint_id)? else {
            return Ok(false);
        };

        if let Some(wt) = self.store.get_worktree(&cp.worktree_id)? {
            let wt_path = Path::new(&wt.worktree_path);
            if wt_path.exists() {
                worktree_engine::delete_checkpoint_ref(wt_path, &cp.snapshot_ref)?;
            } else if let Some(repo) = self.store.get_repo(&wt.repo_id)? {
                worktree_engine::delete_checkpoint_ref(
                    Path::new(&repo.root_path),
                    &cp.snapshot_ref,
                )?;
            }
        }

        Ok(self.store.delete_checkpoint(checkpoint_id)?)
    }

    /// 执行一次全量进程树内存与重复 MCP 采样，并按需广播事件
    pub fn sample_metrics_snapshot(&self, broadcast: bool) -> (HashMap<String, ProcessMetrics>, GlobalMemorySummary) {
        let snapshot = process_monitor::list_all_basic_processes();
        let sessions = self.store.list_live_sessions().unwrap_or_default();

        let mut by_worktree: HashMap<String, ProcessMetrics> = HashMap::new();
        let mut all_metrics = Vec::new();

        for sess in sessions {
            if sess.state == AgentState::Suspended {
                continue;
            }
            let (pid_opt, pgid_opt) = self
                .agent_tracker
                .get_pid_pgid_with_db_fallback(&sess.id, sess.pgid);
            if pid_opt.is_none() && pgid_opt.is_none() {
                continue;
            }

            let metrics = process_monitor::sample_session_metrics_with_snapshot(
                &snapshot,
                &sess.id,
                &sess.worktree_id,
                pid_opt,
                pgid_opt,
            );
            let _ = self
                .store
                .update_session_rss(&sess.id, metrics.total_rss_bytes, metrics.sampled_at);

            if broadcast {
                self.registry
                    .broadcast_event(events::PROCESS_METRICS, &metrics);
            }
            by_worktree.insert(sess.worktree_id.clone(), metrics.clone());
            all_metrics.push(metrics);
        }

        let summary = process_monitor::compute_global_memory_summary(&all_metrics);
        if broadcast {
            self.registry
                .broadcast_event(events::GLOBAL_MEMORY, &summary);
        }

        (by_worktree, summary)
    }

    /// 订阅守护进程优雅停机通知信号
    pub fn subscribe_shutdown(&self) -> watch::Receiver<bool> {
        self.shutdown_tx.subscribe()
    }

    /// 获取远程通道配置变更通知器（供后台 Telegram 长轮询对账使用）
    pub fn channel_sync_notifier(&self) -> Arc<Notify> {
        Arc::clone(&self.channel_sync_notify)
    }

    /// 通知后台任务远程通道配置已更新
    pub fn notify_channels_changed(&self) {
        self.channel_sync_notify.notify_waiters();
    }

    /// 通过 Personal Bot 总控大脑执行单轮对话（供巡逻调度器与远程消息通道复用）
    pub async fn bot_chat(
        self: &Arc<Self>,
        message: &str,
        source: &str,
    ) -> Result<BotChatResult, BotEngineError> {
        let race_mgr = Arc::new(RaceManager::new(Arc::clone(self)));
        self.bot_engine
            .chat(self, &race_mgr, message, source, None, None)
            .await
    }

    /// 优雅关闭 Daemon 所有后台资源（后台巡逻与长轮询、扩展网关、全部会话进程树、临时 Hook 目录）
    pub async fn shutdown(&self) {
        let _ = self.shutdown_tx.send(true);
        self.channel_sync_notify.notify_waiters();
        self.extension_gateway.shutdown().await;
        let live_sessions = self.store.list_live_sessions().unwrap_or_default();
        for sess in live_sessions {
            let _ = self.agent_tracker.terminate_and_cleanup(&sess.id);
        }
        let _ = self.pty_manager.kill_all();
        self.agent_tracker.cleanup_all_hook_dirs();
    }

    /// 当 UDS 客户端断开连接时调用：自动注销在线的 KeelDive 执行端并广播状态更新
    pub fn on_uds_client_disconnected(&self, client_id: u64) {
        if let Some(offline_status) = self.dive_bridge.unregister_if_client(client_id) {
            self.registry
                .broadcast_event(events::DIVE_STATUS_UPDATED, &offline_status);
        }
    }

    /// 通过 UDS 代理向已连接的 KeelDive 执行端发送 `observe` 指令并写入审计日志
    pub async fn dive_observe(
        &self,
        include_screenshot: bool,
        annotate_set_of_mark: bool,
        max_elements: u64,
        timeout_ms: u64,
    ) -> Result<Value, String> {
        let payload = json!({
            "include_screenshot": include_screenshot,
            "annotate_set_of_mark": annotate_set_of_mark,
            "max_elements": max_elements,
        });
        match self
            .dive_bridge
            .send_command_and_wait(&self.registry, DiveCommandKind::Observe, payload, timeout_ms)
            .await
        {
            Ok((request_id, res)) => {
                let summary = summarize_dive_observe_result(&res);
                let _ = self.store.insert_dive_audit(&DiveAuditRecord {
                    id: format!("dive-audit-{}", Uuid::new_v4()),
                    request_id,
                    command: DiveCommandKind::Observe,
                    summary,
                    dry_run: false,
                    executed: true,
                    aborted: false,
                    risk_level: "low".to_string(),
                    created_at: now_ms(),
                });
                Ok(res)
            }
            Err(err) => {
                if err.dispatched {
                    let _ = self.store.insert_dive_audit(&DiveAuditRecord {
                        id: format!("dive-audit-{}", Uuid::new_v4()),
                        request_id: err.request_id.unwrap_or_default(),
                        command: DiveCommandKind::Observe,
                        summary: err.message.clone(),
                        dry_run: false,
                        executed: false,
                        aborted: false,
                        risk_level: "low".to_string(),
                        created_at: now_ms(),
                    });
                }
                Err(err.message)
            }
        }
    }

    /// 通过 UDS 代理向已连接的 KeelDive 执行端发送 `execute` 指令并写入审计日志
    pub async fn dive_execute(
        &self,
        action: Value,
        dry_run: bool,
        allow_high_risk: bool,
        timeout_ms: u64,
    ) -> Result<Value, String> {
        let payload = json!({
            "action": action,
            "dry_run": dry_run,
            "allow_high_risk": allow_high_risk,
        });
        match self
            .dive_bridge
            .send_command_and_wait(&self.registry, DiveCommandKind::Execute, payload, timeout_ms)
            .await
        {
            Ok((request_id, res)) => {
                let res_dry_run = res["dry_run"]
                    .as_bool()
                    .or_else(|| res["dryRun"].as_bool())
                    .unwrap_or(dry_run);
                let executed = res["executed"].as_bool().unwrap_or(false);
                let aborted = res["aborted"].as_bool().unwrap_or(false);
                let risk_level = res["risk_level"]
                    .as_str()
                    .or_else(|| res.pointer("/risk/level").and_then(|v| v.as_str()))
                    .unwrap_or("low")
                    .to_string();
                let summary = res["summary"]
                    .as_str()
                    .or_else(|| res["message"].as_str())
                    .map(|s| truncate_chars(s.trim(), 320))
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| {
                        if res_dry_run {
                            "Dry-Run 桌面动作预览完成".to_string()
                        } else if executed {
                            "桌面动作真实执行完成".to_string()
                        } else if aborted {
                            "桌面动作因急停中止".to_string()
                        } else {
                            "桌面动作未执行".to_string()
                        }
                    });

                let _ = self.store.insert_dive_audit(&DiveAuditRecord {
                    id: format!("dive-audit-{}", Uuid::new_v4()),
                    request_id,
                    command: DiveCommandKind::Execute,
                    summary,
                    dry_run: res_dry_run,
                    executed,
                    aborted,
                    risk_level,
                    created_at: now_ms(),
                });
                Ok(res)
            }
            Err(err) => {
                if err.dispatched {
                    let _ = self.store.insert_dive_audit(&DiveAuditRecord {
                        id: format!("dive-audit-{}", Uuid::new_v4()),
                        request_id: err.request_id.unwrap_or_default(),
                        command: DiveCommandKind::Execute,
                        summary: err.message.clone(),
                        dry_run,
                        executed: false,
                        aborted: false,
                        risk_level: "unknown".to_string(),
                        created_at: now_ms(),
                    });
                }
                Err(err.message)
            }
        }
    }

    /// 通过 UDS 代理向已连接的 KeelDive 执行端发送 `abort` 急停指令并写入审计日志
    pub async fn dive_abort(
        &self,
        reason: Option<&str>,
        timeout_ms: u64,
    ) -> Result<Value, String> {
        let effective_reason = reason
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("用户或总控端主动触发 KeelDive 急停");
        let payload = json!({ "reason": effective_reason });

        match self
            .dive_bridge
            .send_command_and_wait(&self.registry, DiveCommandKind::Abort, payload, timeout_ms)
            .await
        {
            Ok((request_id, res)) => {
                if let Some(updated_status) = self.dive_bridge.mark_aborted() {
                    self.registry
                        .broadcast_event(events::DIVE_STATUS_UPDATED, &updated_status);
                }
                let summary = res["summary"]
                    .as_str()
                    .or_else(|| res["message"].as_str())
                    .map(|s| truncate_chars(s.trim(), 320))
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| format!("已触发 KeelDive 急停：{effective_reason}"));
                let _ = self.store.insert_dive_audit(&DiveAuditRecord {
                    id: format!("dive-audit-{}", Uuid::new_v4()),
                    request_id,
                    command: DiveCommandKind::Abort,
                    summary,
                    dry_run: false,
                    executed: false,
                    aborted: true,
                    risk_level: "low".to_string(),
                    created_at: now_ms(),
                });
                Ok(res)
            }
            Err(err) => {
                if err.dispatched {
                    let _ = self.store.insert_dive_audit(&DiveAuditRecord {
                        id: format!("dive-audit-{}", Uuid::new_v4()),
                        request_id: err.request_id.unwrap_or_default(),
                        command: DiveCommandKind::Abort,
                        summary: err.message.clone(),
                        dry_run: false,
                        executed: false,
                        aborted: false,
                        risk_level: "low".to_string(),
                        created_at: now_ms(),
                    });
                }
                Err(err.message)
            }
        }
    }
}

fn summarize_dive_observe_result(res: &Value) -> String {
    if let Some(summary) = res["summary"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
        return truncate_chars(summary.lines().next().unwrap_or(summary), 320);
    }
    let app = res["active_app_name"]
        .as_str()
        .or_else(|| res["activeAppName"].as_str())
        .unwrap_or("Unknown");
    let win = res["window_title"]
        .as_str()
        .or_else(|| res["windowTitle"].as_str())
        .unwrap_or("");
    let count = res["elements_count"]
        .as_u64()
        .or_else(|| res["elements"].as_array().map(|a| a.len() as u64))
        .unwrap_or(0);
    if win.is_empty() {
        format!("已观测前台应用 {app}（{count} 个可交互元素）")
    } else {
        format!("已观测 {app}「{win}」（{count} 个可交互元素）")
    }
}

fn truncate_chars(input: &str, max_chars: usize) -> String {
    let total = input.chars().count();
    if total <= max_chars {
        return input.to_string();
    }
    let prefix: String = input.chars().take(max_chars).collect();
    format!("{prefix}...")
}

fn sanitize_branch_segment(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '/' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches(|c| c == '-' || c == '/');
    if trimmed.is_empty() {
        "worktree".to_string()
    } else {
        trimmed.to_string()
    }
}
