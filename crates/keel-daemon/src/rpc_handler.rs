//! JSON-RPC 2.0 全部 73 个控制面与桌面代理方法的分发路由与参数/响应精确契约实现

use std::path::Path;
use std::sync::Arc;

use keel_protocol::rpc::{
    error_codes, events, methods, JSONRPC_VERSION, RpcError, RpcRequest, RpcResponse,
};
use keel_protocol::{
    AgentKind, AnnotationStatus, BotBrainConfig, BotBrainProviderKind, BotPatrolJob, ChannelKind,
    CheckpointTrigger, CiCheckItem, ConflictRadarReport, DesignContextPayload,
    DesignDispatchResult, DiffSide, DiveExecutorStatus, FeedCiResult, PermissionDecision,
    ProcessMetrics, RemoteChannelConfig, ReviewAnnotation, Session, SessionCostUsage,
    SyncStrategy, Worktree, WorktreeStatus,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::bot_engine::BotEngineError;
use crate::bot_memory::BotMemoryError;
use crate::channel_bridge;
use crate::config;
use crate::core::{CoreError, DaemonCore};
use crate::design_bridge;
use crate::extension_gateway::RpcDispatchFn;
use crate::patrol_scheduler::PatrolScheduler;
use crate::process_monitor::{self, now_ms};
use crate::race_manager::RaceManager;
use crate::review_store::build_review_dispatch_prompt;
use crate::uds_server::{RpcDispatchOutput, UdsRpcDispatcher};
use crate::worktree_engine::{self, WorktreeError};

/// 构造用于 UDS 服务的异步 RPC 分发器
pub fn build_uds_dispatcher(core: Arc<DaemonCore>, race_mgr: Arc<RaceManager>) -> UdsRpcDispatcher {
    Arc::new(move |client_id: u64, req: RpcRequest| {
        let c = Arc::clone(&core);
        let r = Arc::clone(&race_mgr);
        Box::pin(async move { dispatch_rpc(&c, &r, Some(client_id), req).await })
    })
}

/// 构造用于 Extension WebSocket 网关的 RPC 分发器
pub fn build_gateway_dispatcher(core: Arc<DaemonCore>, race_mgr: Arc<RaceManager>) -> RpcDispatchFn {
    Arc::new(move |req: RpcRequest| {
        let c = Arc::clone(&core);
        let r = Arc::clone(&race_mgr);
        Box::pin(async move { dispatch_rpc(&c, &r, None, req).await.response })
    })
}

/// 核心 JSON-RPC 2.0 请求路由入口
pub async fn dispatch_rpc(
    core: &Arc<DaemonCore>,
    race_mgr: &Arc<RaceManager>,
    client_id: Option<u64>,
    req: RpcRequest,
) -> RpcDispatchOutput {
    if req.jsonrpc != JSONRPC_VERSION {
        return RpcDispatchOutput::simple(RpcResponse::err(
            Some(req.id),
            RpcError::new(
                error_codes::INVALID_REQUEST,
                format!("jsonrpc 版本必须为 \"2.0\"，实际收到 \"{}\"", req.jsonrpc),
                None,
            ),
        ));
    }

    let id = req.id.clone();
    let params = req.params.clone().unwrap_or(Value::Null);

    match handle_method(core, race_mgr, client_id, &req.method, params).await {
        Ok((result_val, post_attach)) => RpcDispatchOutput {
            response: RpcResponse::ok(id, result_val),
            post_attach_replay: post_attach,
        },
        Err(err) => RpcDispatchOutput::simple(RpcResponse::err(Some(id), err)),
    }
}

async fn handle_method(
    core: &Arc<DaemonCore>,
    race_mgr: &Arc<RaceManager>,
    client_id: Option<u64>,
    method: &str,
    params: Value,
) -> Result<(Value, Option<(u32, Vec<u8>)>), RpcError> {
    match method {
        // ==================== 守护进程元信息 ====================
        methods::DAEMON_PING => {
            let res = serde_json::json!({
                "pong": true,
                "timestamp_ms": now_ms(),
            });
            Ok((res, None))
        }
        methods::DAEMON_INFO => {
            let res = serde_json::json!({
                "version": env!("CARGO_PKG_VERSION"),
                "pid": std::process::id(),
                "uptime_sec": core.started_at.elapsed().as_secs(),
                "daemon_rss_bytes": process_monitor::self_rss_bytes(),
                "socket_path": core.socket_path.to_string_lossy(),
                "listening_tcp_ports": core.extension_gateway.listening_port_count(),
            });
            Ok((res, None))
        }
        methods::DAEMON_AVAILABLE_AGENTS => {
            #[derive(Deserialize, Default)]
            #[serde(default)]
            struct Params {
                repo_id: Option<String>,
            }
            let p: Params = parse_optional_params(params)?;
            let agents = core
                .available_agents(p.repo_id.as_deref())
                .map_err(core_err_to_rpc)?;
            Ok((serde_json::json!({ "agents": agents }), None))
        }

        // ==================== 仓库管理 ====================
        methods::REPO_ADD => {
            #[derive(Deserialize)]
            struct Params {
                root_path: String,
                #[serde(default)]
                name: Option<String>,
            }
            let p: Params = parse_params(params)?;
            let repo = core
                .add_repo(&p.root_path, p.name.as_deref())
                .map_err(core_err_to_rpc)?;
            Ok((serde_json::json!({ "repo": repo }), None))
        }
        methods::REPO_LIST => {
            let repos = core.store.list_repos().map_err(|e| internal_err(e.to_string()))?;
            Ok((serde_json::json!({ "repos": repos }), None))
        }
        methods::REPO_REMOVE => {
            #[derive(Deserialize)]
            struct Params {
                repo_id: String,
            }
            let p: Params = parse_params(params)?;
            // 移除前先归档并清理该仓库下全部活跃 worktree 与会话进程树
            if let Ok(wts) = core.store.list_worktrees(Some(&p.repo_id), false) {
                for wt in wts {
                    let _ = core.archive_worktree(&wt.id, true, false);
                }
            }
            let removed = core
                .store
                .delete_repo(&p.repo_id)
                .map_err(|e| internal_err(e.to_string()))?;
            Ok((serde_json::json!({ "removed": removed }), None))
        }

        // ==================== Worktree 管理 ====================
        methods::WORKTREE_LIST => {
            #[derive(Deserialize, Default)]
            #[serde(default)]
            struct Params {
                repo_id: Option<String>,
                include_archived: bool,
            }
            let p: Params = parse_optional_params(params)?;
            let worktrees = core
                .store
                .list_worktrees(p.repo_id.as_deref(), p.include_archived)
                .map_err(|e| internal_err(e.to_string()))?;
            let (metrics_map, _) = core.sample_metrics_snapshot(false);

            #[derive(Serialize)]
            struct WorktreeListItem {
                worktree: Worktree,
                session: Option<Session>,
                metrics: Option<ProcessMetrics>,
                /// 当前会话实时 Token 与 USD 成本（若尚未采样到则为 `None`）
                cost: Option<SessionCostUsage>,
                /// 当前工作区未提交变更文件数（仅活跃且目录存在时统计，失败回退为 0）
                dirty_files_count: u32,
                /// 当前处于 open 状态的红笔批注数
                open_annotations_count: u32,
                /// 当前会话处于待发送状态的 Steering Queue 排队指令数
                queued_prompts_count: u32,
            }
            let mut items = Vec::with_capacity(worktrees.len());
            for wt in worktrees {
                let session = core
                    .store
                    .get_latest_session_for_worktree(&wt.id)
                    .map_err(|e| internal_err(e.to_string()))?;
                let metrics = metrics_map.get(&wt.id).cloned();
                let cost = if let Some(ref sess) = session {
                    core.store
                        .get_session_cost(&sess.id)
                        .map_err(|e| internal_err(e.to_string()))?
                } else {
                    None
                };
                let dirty_files_count = if wt.status == WorktreeStatus::Active
                    && Path::new(&wt.worktree_path).exists()
                {
                    worktree_engine::git_status(&wt.id, Path::new(&wt.worktree_path))
                        .map(|st| st.files.len() as u32)
                        .unwrap_or(0)
                } else {
                    0
                };
                let open_annotations_count = core
                    .store
                    .count_open_annotations(&wt.id)
                    .map_err(|e| internal_err(e.to_string()))?;
                let queued_prompts_count = if let Some(ref sess) = session {
                    core.store
                        .count_pending_queue(&sess.id)
                        .map_err(|e| internal_err(e.to_string()))? as u32
                } else {
                    0
                };
                items.push(WorktreeListItem {
                    worktree: wt,
                    session,
                    metrics,
                    cost,
                    dirty_files_count,
                    open_annotations_count,
                    queued_prompts_count,
                });
            }
            Ok((serde_json::json!({ "worktrees": items }), None))
        }
        methods::WORKTREE_CREATE => {
            #[derive(Deserialize)]
            struct Params {
                repo_id: String,
                name: String,
                #[serde(default)]
                base_ref: Option<String>,
                #[serde(default)]
                agent_kind: Option<AgentKind>,
                #[serde(default)]
                command: Option<Vec<String>>,
                #[serde(default)]
                prompt: Option<String>,
                #[serde(default)]
                preset_id: Option<String>,
            }
            let p: Params = parse_params(params)?;
            let kind = p.agent_kind.unwrap_or(AgentKind::Shell);
            let (worktree, session) = core
                .create_worktree_with_preset_session(
                    &p.repo_id,
                    &p.name,
                    p.base_ref.as_deref(),
                    kind,
                    p.command.as_deref(),
                    p.prompt.as_deref(),
                    None,
                    p.preset_id.as_deref(),
                )
                .await
                .map_err(core_err_to_rpc)?;
            Ok((
                serde_json::json!({ "worktree": worktree, "session": session }),
                None,
            ))
        }
        methods::WORKTREE_ARCHIVE => {
            #[derive(Deserialize)]
            struct Params {
                worktree_id: String,
                #[serde(default)]
                force_kill_pgid: Option<bool>,
                #[serde(default)]
                delete_branch: Option<bool>,
            }
            let p: Params = parse_params(params)?;
            let (archived, killed_pids) = core
                .archive_worktree(
                    &p.worktree_id,
                    p.force_kill_pgid.unwrap_or(true),
                    p.delete_branch.unwrap_or(false),
                )
                .map_err(core_err_to_rpc)?;
            Ok((
                serde_json::json!({ "archived": archived, "killed_pids": killed_pids }),
                None,
            ))
        }
        methods::WORKTREE_CONFLICT_RADAR => {
            #[derive(Deserialize, Default)]
            #[serde(default)]
            struct Params {
                repo_id: Option<String>,
            }
            let p: Params = parse_optional_params(params)?;
            let mut reports: Vec<ConflictRadarReport> = Vec::new();
            if let Some(repo_id) = p.repo_id {
                let _repo = core
                    .store
                    .get_repo(&repo_id)
                    .map_err(|e| internal_err(e.to_string()))?
                    .ok_or_else(|| not_found_err(format!("仓库 {repo_id}")))?;
                let wts = core
                    .store
                    .list_worktrees(Some(&repo_id), false)
                    .map_err(|e| internal_err(e.to_string()))?;
                let report =
                    worktree_engine::scan_conflict_radar(&repo_id, &wts).map_err(wt_err_to_rpc)?;
                reports.push(report);
            } else {
                let repos = core
                    .store
                    .list_repos()
                    .map_err(|e| internal_err(e.to_string()))?;
                let all_wts = core
                    .store
                    .list_worktrees(None, false)
                    .map_err(|e| internal_err(e.to_string()))?;
                for repo in repos {
                    let repo_wts: Vec<Worktree> = all_wts
                        .iter()
                        .filter(|wt| wt.repo_id == repo.id)
                        .cloned()
                        .collect();
                    let report = worktree_engine::scan_conflict_radar(&repo.id, &repo_wts)
                        .map_err(wt_err_to_rpc)?;
                    reports.push(report);
                }
            }
            Ok((serde_json::json!({ "reports": reports }), None))
        }
        methods::WORKTREE_SYNC_BASE => {
            #[derive(Deserialize)]
            struct Params {
                worktree_id: String,
                #[serde(default)]
                strategy: Option<SyncStrategy>,
            }
            let p: Params = parse_params(params)?;
            let wt = load_worktree(core, &p.worktree_id)?;
            let strategy = p.strategy.unwrap_or(SyncStrategy::Rebase);

            // 执行同步基准分支前自动打零污染快照（静默容错，不阻断主流程）
            let sync_cp_label = format!("同步基准 {} 前", wt.base_ref);
            if let Err(err) = core.create_checkpoint(
                &wt.id,
                Some(&sync_cp_label),
                CheckpointTrigger::BeforeSync,
            ) {
                tracing::warn!(
                    "同步基准分支前自动打快照失败（不阻断主流程，wt={}）: {err}",
                    wt.id
                );
            }

            let sync_res = worktree_engine::sync_worktree_with_base(&wt, strategy)
                .map_err(wt_err_to_rpc)?;
            if sync_res.synced && !sync_res.already_up_to_date {
                core.registry.broadcast_event(
                    events::GIT_CHANGED,
                    &serde_json::json!({
                        "worktree_id": wt.id,
                        "commit_hash": sync_res.new_head,
                    }),
                );
            }
            Ok((
                serde_json::to_value(sync_res).map_err(|e| internal_err(e.to_string()))?,
                None,
            ))
        }

        // ==================== 会话生命周期与流挂载 ====================
        methods::SESSION_SPAWN => {
            #[derive(Deserialize)]
            struct Params {
                worktree_id: String,
                agent_kind: AgentKind,
                #[serde(default)]
                command: Option<Vec<String>>,
                #[serde(default)]
                prompt: Option<String>,
                #[serde(default)]
                preset_id: Option<String>,
            }
            let p: Params = parse_params(params)?;
            let wt = core
                .store
                .get_worktree(&p.worktree_id)
                .map_err(|e| internal_err(e.to_string()))?
                .ok_or_else(|| not_found_err(format!("Worktree {}", p.worktree_id)))?;
            let repo = core
                .store
                .get_repo(&wt.repo_id)
                .map_err(|e| internal_err(e.to_string()))?
                .ok_or_else(|| not_found_err(format!("仓库 {}", wt.repo_id)))?;
            let cfg = config::load_repo_config(Path::new(&repo.root_path))
                .map_err(|e| invalid_params_err(e.to_string()))?;

            let session = core
                .spawn_session_for_worktree_with_preset(
                    &wt,
                    &cfg,
                    p.agent_kind,
                    p.command.as_deref(),
                    p.prompt.as_deref(),
                    p.preset_id.as_deref(),
                )
                .await
                .map_err(core_err_to_rpc)?;
            Ok((serde_json::json!({ "session": session }), None))
        }
        methods::SESSION_ATTACH => {
            #[derive(Deserialize)]
            struct Params {
                session_id: String,
            }
            let p: Params = parse_params(params)?;
            let session = core
                .store
                .get_session(&p.session_id)
                .map_err(|e| internal_err(e.to_string()))?
                .ok_or_else(|| not_found_err(format!("会话 {}", p.session_id)))?;
            let replay = core.pty_manager.snapshot_history(&p.session_id);
            let replay_bytes = replay.len();
            let stream_id = session.stream_id;

            let post_attach = if client_id.is_some() {
                Some((stream_id, replay))
            } else {
                None
            };

            Ok((
                serde_json::json!({
                    "session": session,
                    "stream_id": stream_id,
                    "replay_bytes": replay_bytes,
                }),
                post_attach,
            ))
        }
        methods::SESSION_DETACH => {
            #[derive(Deserialize)]
            struct Params {
                session_id: String,
            }
            let p: Params = parse_params(params)?;
            let session = core
                .store
                .get_session(&p.session_id)
                .map_err(|e| internal_err(e.to_string()))?
                .ok_or_else(|| not_found_err(format!("会话 {}", p.session_id)))?;
            if let Some(cid) = client_id {
                core.registry.unsubscribe_stream(cid, session.stream_id);
            }
            Ok((serde_json::json!({ "detached": true }), None))
        }
        methods::SESSION_SUSPEND => {
            #[derive(Deserialize)]
            struct Params {
                session_id: String,
                #[serde(default)]
                force: bool,
            }
            let p: Params = parse_params(params)?;
            let outcome = core
                .agent_tracker
                .suspend_session(&p.session_id, p.force)
                .map_err(|e| core_err_to_rpc(CoreError::Tracker(e)))?;

            let mut obj = serde_json::Map::new();
            obj.insert("suspended".to_string(), Value::Bool(outcome.suspended));
            if let Some(reason) = outcome.blocked_reason {
                obj.insert("blocked_reason".to_string(), Value::String(reason));
            }
            obj.insert(
                "active_ports".to_string(),
                serde_json::to_value(outcome.active_ports).unwrap_or(Value::Array(vec![])),
            );
            if let Some(tok) = outcome.resume_token {
                obj.insert("resume_token".to_string(), Value::String(tok));
            }
            Ok((Value::Object(obj), None))
        }
        methods::SESSION_RESUME => {
            #[derive(Deserialize)]
            struct Params {
                session_id: String,
            }
            let p: Params = parse_params(params)?;
            core.agent_tracker
                .resume_session(&p.session_id)
                .await
                .map_err(|e| core_err_to_rpc(CoreError::Tracker(e)))?;
            let session = core
                .store
                .get_session(&p.session_id)
                .map_err(|e| internal_err(e.to_string()))?
                .ok_or_else(|| not_found_err(format!("会话 {}", p.session_id)))?;
            Ok((serde_json::json!({ "session": session }), None))
        }

        // ==================== Steering Queue 运行中指令排队 ====================
        methods::SESSION_QUEUE_PROMPT => {
            #[derive(Deserialize)]
            struct Params {
                session_id: String,
                prompt_text: String,
                #[serde(default)]
                dispatch_if_idle: bool,
            }
            let p: Params = parse_params(params)?;
            let (item, dispatched_immediately) = core
                .enqueue_session_prompt(&p.session_id, &p.prompt_text, p.dispatch_if_idle)
                .await
                .map_err(core_err_to_rpc)?;
            let pending_count = core
                .store
                .count_pending_queue(&p.session_id)
                .map_err(|e| internal_err(e.to_string()))?;
            Ok((
                serde_json::json!({
                    "item": item,
                    "dispatched_immediately": dispatched_immediately,
                    "pending_count": pending_count,
                }),
                None,
            ))
        }
        methods::SESSION_LIST_QUEUE => {
            #[derive(Deserialize)]
            struct Params {
                session_id: String,
                #[serde(default)]
                include_history: bool,
            }
            let p: Params = parse_params(params)?;
            let _session = core
                .store
                .get_session(&p.session_id)
                .map_err(|e| internal_err(e.to_string()))?
                .ok_or_else(|| not_found_err(format!("会话 {}", p.session_id)))?;
            let items = core
                .store
                .list_queued_prompts(&p.session_id, p.include_history)
                .map_err(|e| internal_err(e.to_string()))?;
            let pending_count = core
                .store
                .count_pending_queue(&p.session_id)
                .map_err(|e| internal_err(e.to_string()))?;
            Ok((
                serde_json::json!({
                    "items": items,
                    "pending_count": pending_count,
                }),
                None,
            ))
        }
        methods::SESSION_REMOVE_QUEUED_PROMPT => {
            #[derive(Deserialize)]
            struct Params {
                id: String,
            }
            let p: Params = parse_params(params)?;
            let existing = core
                .store
                .get_queued_prompt(&p.id)
                .map_err(|e| internal_err(e.to_string()))?;
            let removed = core
                .store
                .remove_queued_prompt(&p.id)
                .map_err(|e| internal_err(e.to_string()))?;
            if removed {
                if let Some(item) = existing {
                    let pending_count = core
                        .store
                        .count_pending_queue(&item.session_id)
                        .unwrap_or(0);
                    core.broadcast_queue_updated(&item.session_id, &item.worktree_id, pending_count);
                }
            }
            Ok((serde_json::json!({ "removed": removed }), None))
        }
        methods::SESSION_PROMOTE_QUEUED_PROMPT => {
            #[derive(Deserialize)]
            struct Params {
                id: String,
            }
            let p: Params = parse_params(params)?;
            let item = core
                .store
                .promote_queued_prompt(&p.id)
                .map_err(|e| match e {
                    crate::review_store::StoreError::NotFound(m) => not_found_err(m),
                    other => internal_err(other.to_string()),
                })?;
            let pending_count = core
                .store
                .count_pending_queue(&item.session_id)
                .unwrap_or(0);
            core.broadcast_queue_updated(&item.session_id, &item.worktree_id, pending_count);
            Ok((serde_json::json!({ "item": item }), None))
        }
        methods::SESSION_CLEAR_QUEUE => {
            #[derive(Deserialize)]
            struct Params {
                session_id: String,
            }
            let p: Params = parse_params(params)?;
            let session = core
                .store
                .get_session(&p.session_id)
                .map_err(|e| internal_err(e.to_string()))?
                .ok_or_else(|| not_found_err(format!("会话 {}", p.session_id)))?;
            let cleared_count = core
                .store
                .clear_pending_queue(&p.session_id)
                .map_err(|e| internal_err(e.to_string()))?;
            if cleared_count > 0 {
                core.broadcast_queue_updated(&session.id, &session.worktree_id, 0);
            }
            Ok((serde_json::json!({ "cleared_count": cleared_count }), None))
        }

        // ==================== Git 操作 ====================
        methods::GIT_STATUS => {
            #[derive(Deserialize)]
            struct Params {
                worktree_id: String,
            }
            let p: Params = parse_params(params)?;
            let wt = load_worktree(core, &p.worktree_id)?;
            let status = worktree_engine::git_status(&wt.id, Path::new(&wt.worktree_path))
                .map_err(wt_err_to_rpc)?;
            Ok((
                serde_json::to_value(status).map_err(|e| internal_err(e.to_string()))?,
                None,
            ))
        }
        methods::GIT_DIFF => {
            #[derive(Deserialize)]
            struct Params {
                worktree_id: String,
                #[serde(default)]
                base_ref: Option<String>,
            }
            let p: Params = parse_params(params)?;
            let wt = load_worktree(core, &p.worktree_id)?;
            let diff = worktree_engine::git_diff(
                &wt.id,
                Path::new(&wt.worktree_path),
                p.base_ref.as_deref(),
            )
            .map_err(wt_err_to_rpc)?;
            Ok((
                serde_json::to_value(diff).map_err(|e| internal_err(e.to_string()))?,
                None,
            ))
        }
        methods::GIT_LOG => {
            #[derive(Deserialize)]
            struct Params {
                worktree_id: String,
                #[serde(default)]
                limit: Option<u32>,
            }
            let p: Params = parse_params(params)?;
            let wt = load_worktree(core, &p.worktree_id)?;
            let commits = worktree_engine::git_log(
                Path::new(&wt.worktree_path),
                p.limit.unwrap_or(50),
            )
            .map_err(wt_err_to_rpc)?;
            Ok((serde_json::json!({ "commits": commits }), None))
        }
        methods::GIT_COMMIT => {
            #[derive(Deserialize)]
            struct Params {
                worktree_id: String,
                message: String,
                #[serde(default)]
                stage_all: bool,
            }
            let p: Params = parse_params(params)?;
            let wt = load_worktree(core, &p.worktree_id)?;
            let commit_hash = worktree_engine::git_commit(
                Path::new(&wt.worktree_path),
                &p.message,
                p.stage_all,
            )
            .map_err(wt_err_to_rpc)?;
            Ok((serde_json::json!({ "commit_hash": commit_hash }), None))
        }
        methods::GIT_MERGE_TO_BASE => {
            #[derive(Deserialize)]
            struct Params {
                worktree_id: String,
                #[serde(default)]
                squash: bool,
            }
            let p: Params = parse_params(params)?;
            let wt = load_worktree(core, &p.worktree_id)?;
            let repo = core
                .store
                .get_repo(&wt.repo_id)
                .map_err(|e| internal_err(e.to_string()))?
                .ok_or_else(|| not_found_err(format!("仓库 {}", wt.repo_id)))?;
            let commit_hash = worktree_engine::git_merge_to_base(
                Path::new(&repo.root_path),
                Path::new(&wt.worktree_path),
                &wt.branch,
                &wt.base_ref,
                p.squash,
            )
            .map_err(wt_err_to_rpc)?;
            Ok((
                serde_json::json!({
                    "merged": true,
                    "target_branch": wt.base_ref,
                    "commit_hash": commit_hash,
                }),
                None,
            ))
        }
        methods::GIT_PUSH => {
            #[derive(Deserialize)]
            struct Params {
                worktree_id: String,
                #[serde(default)]
                remote: Option<String>,
                #[serde(default)]
                force: bool,
                #[serde(default)]
                force_with_lease: bool,
            }
            let p: Params = parse_params(params)?;
            let wt = load_worktree(core, &p.worktree_id)?;
            let remote = p.remote.as_deref().unwrap_or("origin");
            worktree_engine::git_push(
                Path::new(&wt.worktree_path),
                remote,
                &wt.branch,
                p.force,
                p.force_with_lease,
            )
            .map_err(wt_err_to_rpc)?;
            Ok((
                serde_json::json!({
                    "pushed": true,
                    "remote": remote,
                    "branch": wt.branch,
                }),
                None,
            ))
        }
        methods::GIT_CREATE_PR => {
            #[derive(Deserialize)]
            struct Params {
                worktree_id: String,
                #[serde(default)]
                title: Option<String>,
                #[serde(default)]
                body: Option<String>,
                #[serde(default)]
                draft: Option<bool>,
                #[serde(default)]
                push_first: Option<bool>,
                #[serde(default)]
                remote: Option<String>,
            }
            let p: Params = parse_params(params)?;
            let wt = load_worktree(core, &p.worktree_id)?;
            let remote = p
                .remote
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("origin");
            let pr_res = worktree_engine::create_pull_request(
                &wt,
                p.title.as_deref(),
                p.body.as_deref(),
                p.draft.unwrap_or(false),
                p.push_first.unwrap_or(true),
                remote,
            )
            .map_err(wt_err_to_rpc)?;
            Ok((
                serde_json::to_value(pr_res).map_err(|e| internal_err(e.to_string()))?,
                None,
            ))
        }
        methods::GIT_PR_CHECKS => {
            #[derive(Deserialize)]
            struct Params {
                worktree_id: String,
            }
            let p: Params = parse_params(params)?;
            let wt = load_worktree(core, &p.worktree_id)?;
            let checks_res = worktree_engine::fetch_pr_checks(&wt).map_err(wt_err_to_rpc)?;
            Ok((
                serde_json::to_value(checks_res).map_err(|e| internal_err(e.to_string()))?,
                None,
            ))
        }
        methods::GIT_FEED_CI_TO_AGENT => {
            #[derive(Deserialize)]
            struct Params {
                worktree_id: String,
                #[serde(default)]
                custom_failure_log: Option<String>,
                #[serde(default)]
                failed_check_names: Option<Vec<String>>,
            }
            let p: Params = parse_params(params)?;
            let wt = load_worktree(core, &p.worktree_id)?;
            let session = core
                .store
                .get_latest_session_for_worktree(&p.worktree_id)
                .map_err(|e| internal_err(e.to_string()))?
                .ok_or_else(|| {
                    not_found_err(format!(
                        "Worktree {} 没有可回灌的活跃会话",
                        p.worktree_id
                    ))
                })?;

            let custom_log = p
                .custom_failure_log
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty());

            let (pr_url, failed_items, log_excerpt) = if let Some(raw_log) = custom_log {
                let items: Vec<CiCheckItem> = p
                    .failed_check_names
                    .unwrap_or_default()
                    .into_iter()
                    .map(|name| name.trim().to_string())
                    .filter(|name| !name.is_empty())
                    .map(|name| CiCheckItem {
                        name,
                        state: "FAILURE".to_string(),
                        bucket: "fail".to_string(),
                        workflow: None,
                        link: None,
                    })
                    .collect();
                (None, items, raw_log.to_string())
            } else {
                let checks_res = worktree_engine::fetch_pr_checks(&wt).map_err(wt_err_to_rpc)?;
                let mut items: Vec<CiCheckItem> = checks_res
                    .checks
                    .into_iter()
                    .filter(worktree_engine::is_ci_check_failed)
                    .collect();
                if items.is_empty() {
                    if let Some(names) = p.failed_check_names {
                        items = names
                            .into_iter()
                            .map(|name| name.trim().to_string())
                            .filter(|name| !name.is_empty())
                            .map(|name| CiCheckItem {
                                name,
                                state: "FAILURE".to_string(),
                                bucket: "fail".to_string(),
                                workflow: None,
                                link: None,
                            })
                            .collect();
                    }
                }
                if items.is_empty() {
                    let msg = if checks_res.pr_url.is_none() {
                        format!(
                            "分支 `{}` 尚未关联 GitHub PR 且未提供 custom_failure_log，无法拉取 CI 失败日志",
                            wt.branch
                        )
                    } else {
                        "当前 PR 未检测到失败的 CI 检查项；如需手动回灌本地日志请传入 custom_failure_log"
                            .to_string()
                    };
                    return Err(invalid_params_err(msg));
                }
                let excerpt = worktree_engine::fetch_failed_ci_log(&wt, 4000);
                (checks_res.pr_url, items, excerpt)
            };

            let prompt_sent = worktree_engine::build_ci_fix_prompt(
                &wt.branch,
                pr_url.as_deref(),
                &failed_items,
                &log_excerpt,
            );

            // 复用与 review.dispatch_to_agent 一致的 Agent 会话输入注入路径
            core.agent_tracker
                .dispatch_prompt(&session.id, &prompt_sent)
                .await
                .map_err(|e| core_err_to_rpc(CoreError::Tracker(e)))?;

            let failed_checks: Vec<String> =
                failed_items.into_iter().map(|item| item.name).collect();
            let feed_res = FeedCiResult {
                worktree_id: wt.id,
                session_id: session.id,
                failed_checks,
                prompt_sent,
            };
            Ok((
                serde_json::to_value(feed_res).map_err(|e| internal_err(e.to_string()))?,
                None,
            ))
        }

        // ==================== 红笔代码审阅批注 ====================
        methods::REVIEW_ADD_ANNOTATION => {
            #[derive(Deserialize)]
            struct Params {
                worktree_id: String,
                commit_hash: String,
                file_path: String,
                side: DiffSide,
                line_start: u32,
                line_end: u32,
                code_snippet: String,
                comment_body: String,
            }
            let p: Params = parse_params(params)?;
            let _wt = load_worktree(core, &p.worktree_id)?;
            let ann = ReviewAnnotation {
                id: format!("ann-{}", Uuid::new_v4()),
                worktree_id: p.worktree_id,
                commit_hash: p.commit_hash,
                file_path: p.file_path,
                side: p.side,
                line_start: p.line_start,
                line_end: p.line_end,
                code_snippet: p.code_snippet,
                comment_body: p.comment_body,
                status: AnnotationStatus::Open,
                created_at: now_ms(),
            };
            core.store
                .insert_annotation(&ann)
                .map_err(|e| internal_err(e.to_string()))?;
            Ok((serde_json::json!({ "annotation": ann }), None))
        }
        methods::REVIEW_LIST => {
            #[derive(Deserialize)]
            struct Params {
                worktree_id: String,
            }
            let p: Params = parse_params(params)?;
            let wt = load_worktree(core, &p.worktree_id)?;
            let current_head = worktree_engine::current_head_hash(Path::new(&wt.worktree_path));
            let annotations = core
                .store
                .list_annotations_with_drift(&p.worktree_id, &current_head)
                .map_err(|e| internal_err(e.to_string()))?;
            Ok((
                serde_json::json!({
                    "current_head": current_head,
                    "annotations": annotations,
                }),
                None,
            ))
        }
        methods::REVIEW_UPDATE => {
            #[derive(Deserialize)]
            struct Params {
                id: String,
                #[serde(default)]
                comment_body: Option<String>,
                #[serde(default)]
                status: Option<AnnotationStatus>,
            }
            let p: Params = parse_params(params)?;
            let annotation = core
                .store
                .update_annotation(&p.id, p.comment_body.as_deref(), p.status)
                .map_err(|e| match e {
                    crate::review_store::StoreError::NotFound(m) => not_found_err(m),
                    other => internal_err(other.to_string()),
                })?;
            Ok((serde_json::json!({ "annotation": annotation }), None))
        }
        methods::REVIEW_DELETE => {
            #[derive(Deserialize)]
            struct Params {
                id: String,
            }
            let p: Params = parse_params(params)?;
            let deleted = core
                .store
                .delete_annotation(&p.id)
                .map_err(|e| internal_err(e.to_string()))?;
            Ok((serde_json::json!({ "deleted": deleted }), None))
        }
        methods::REVIEW_DISPATCH_TO_AGENT => {
            #[derive(Deserialize)]
            struct Params {
                worktree_id: String,
                commit_hash: String,
                annotation_ids: Vec<String>,
            }
            let p: Params = parse_params(params)?;
            let wt = load_worktree(core, &p.worktree_id)?;
            let current_head = worktree_engine::current_head_hash(Path::new(&wt.worktree_path));

            let mut selected = Vec::with_capacity(p.annotation_ids.len());
            for aid in &p.annotation_ids {
                let ann = core
                    .store
                    .get_annotation(aid)
                    .map_err(|e| internal_err(e.to_string()))?
                    .ok_or_else(|| not_found_err(format!("批注 {aid}")))?;
                if ann.worktree_id != p.worktree_id {
                    return Err(invalid_params_err(format!(
                        "批注 {aid} 不属于 Worktree {}",
                        p.worktree_id
                    )));
                }
                selected.push(ann);
            }
            if selected.is_empty() {
                return Err(invalid_params_err("annotation_ids 不能为空".to_string()));
            }

            let session = core
                .store
                .get_latest_session_for_worktree(&p.worktree_id)
                .map_err(|e| internal_err(e.to_string()))?
                .ok_or_else(|| {
                    not_found_err(format!(
                        "Worktree {} 没有可派发的活跃会话",
                        p.worktree_id
                    ))
                })?;

            let (prompt_sent, head_drifted) =
                build_review_dispatch_prompt(&current_head, &p.commit_hash, &selected);

            // 派发红笔批注前自动打零污染快照（静默容错，不阻断批注派发主流程）
            let dispatch_cp_label = format!("派发 {} 条批注前", selected.len());
            if let Err(err) = core.create_checkpoint(
                &wt.id,
                Some(&dispatch_cp_label),
                CheckpointTrigger::BeforeDispatch,
            ) {
                tracing::warn!(
                    "派发红笔批注前自动打快照失败（不阻断主流程，wt={}）: {err}",
                    wt.id
                );
            }

            core.agent_tracker
                .dispatch_prompt(&session.id, &prompt_sent)
                .await
                .map_err(|e| core_err_to_rpc(CoreError::Tracker(e)))?;

            let dispatched_count = core
                .store
                .mark_annotations_dispatched(&p.annotation_ids)
                .map_err(|e| internal_err(e.to_string()))?;

            Ok((
                serde_json::json!({
                    "dispatched_count": dispatched_count,
                    "prompt_sent": prompt_sent,
                    "head_drifted": head_drifted,
                }),
                None,
            ))
        }

        // ==================== 多模型赛马对比与验收门禁 ====================
        methods::COMPARE_CREATE_RACE => {
            #[derive(Deserialize)]
            struct Params {
                repo_id: String,
                prompt_text: String,
                #[serde(default)]
                base_ref: Option<String>,
                agents: Vec<AgentKind>,
                #[serde(default)]
                verify_cmd: Option<String>,
            }
            let p: Params = parse_params(params)?;
            let race = race_mgr
                .create_race(
                    &p.repo_id,
                    &p.prompt_text,
                    p.base_ref.as_deref(),
                    &p.agents,
                    p.verify_cmd.as_deref(),
                )
                .await
                .map_err(core_err_to_rpc)?;
            Ok((serde_json::json!({ "race": race }), None))
        }
        methods::COMPARE_STATUS => {
            #[derive(Deserialize, Default)]
            #[serde(default)]
            struct Params {
                race_id: Option<String>,
                repo_id: Option<String>,
            }
            let p: Params = parse_optional_params(params)?;
            let races = race_mgr
                .status(p.race_id.as_deref(), p.repo_id.as_deref())
                .map_err(core_err_to_rpc)?;
            Ok((serde_json::json!({ "races": races }), None))
        }
        methods::COMPARE_RUN_VERIFY => {
            #[derive(Deserialize)]
            struct Params {
                race_id: String,
                #[serde(default)]
                worktree_id: Option<String>,
            }
            let p: Params = parse_params(params)?;
            let race = race_mgr
                .run_verify(&p.race_id, p.worktree_id.as_deref())
                .await
                .map_err(core_err_to_rpc)?;
            Ok((serde_json::json!({ "race": race }), None))
        }
        methods::COMPARE_PICK_WINNER => {
            #[derive(Deserialize)]
            struct Params {
                race_id: String,
                winner_worktree_id: String,
                #[serde(default)]
                archive_losers: Option<bool>,
            }
            let p: Params = parse_params(params)?;
            let (race, merged_commit, archived_worktree_ids) = race_mgr
                .pick_winner(
                    &p.race_id,
                    &p.winner_worktree_id,
                    p.archive_losers.unwrap_or(true),
                )
                .map_err(core_err_to_rpc)?;
            Ok((
                serde_json::json!({
                    "race": race,
                    "merged_commit": merged_commit,
                    "archived_worktree_ids": archived_worktree_ids,
                }),
                None,
            ))
        }

        // ==================== 权限审批、全局内存与扩展网关 ====================
        methods::PERMISSION_RESPOND => {
            #[derive(Deserialize)]
            struct Params {
                request_id: String,
                decision: PermissionDecision,
            }
            let p: Params = parse_params(params)?;
            let accepted = core
                .agent_tracker
                .respond_permission(&p.request_id, p.decision)
                .await
                .map_err(|e| core_err_to_rpc(CoreError::Tracker(e)))?;
            Ok((serde_json::json!({ "accepted": accepted }), None))
        }
        methods::MEMORY_SUMMARY => {
            let (_, summary) = core.sample_metrics_snapshot(false);
            Ok((
                serde_json::to_value(summary).map_err(|e| internal_err(e.to_string()))?,
                None,
            ))
        }
        methods::COST_SUMMARY => {
            let summary = core
                .store
                .get_cost_summary()
                .map_err(|e| internal_err(e.to_string()))?;
            Ok((
                serde_json::to_value(summary).map_err(|e| internal_err(e.to_string()))?,
                None,
            ))
        }
        methods::EXTENSION_STATUS => {
            let st = core.extension_gateway.status();
            Ok((
                serde_json::to_value(st).map_err(|e| internal_err(e.to_string()))?,
                None,
            ))
        }
        methods::EXTENSION_TOGGLE => {
            #[derive(Deserialize)]
            struct Params {
                enabled: bool,
            }
            let p: Params = parse_params(params)?;
            let gw_dispatcher = build_gateway_dispatcher(Arc::clone(core), Arc::clone(race_mgr));
            let res = core
                .extension_gateway
                .toggle(p.enabled, gw_dispatcher)
                .await
                .map_err(|e| internal_err(e.to_string()))?;
            Ok((
                serde_json::to_value(res).map_err(|e| internal_err(e.to_string()))?,
                None,
            ))
        }

        // ==================== Chrome Design Mode 上下文注入 ====================
        methods::DESIGN_SEND_CONTEXT => {
            let payload: DesignContextPayload = parse_params(params)?;
            if payload.worktree_id.trim().is_empty() {
                return Err(invalid_params_err("worktree_id 不能为空".to_string()));
            }
            if payload.selector.trim().is_empty() {
                return Err(invalid_params_err("selector 不能为空".to_string()));
            }

            let wt = load_worktree(core, &payload.worktree_id)?;
            let session = core
                .store
                .get_latest_session_for_worktree(&wt.id)
                .map_err(|e| internal_err(e.to_string()))?
                .ok_or_else(|| {
                    not_found_err(format!("Worktree {} 没有可注入的活跃会话", wt.id))
                })?;

            if core.agent_tracker.is_process_exited(&session.id) {
                return Err(invalid_params_err(format!(
                    "Worktree {} 的会话 {} 已退出，请先启动或重启会话",
                    wt.id, session.id
                )));
            }

            // 改动前静默创建零污染轮次快照（失败仅记日志，不阻断主流程）
            if let Err(err) = core.create_checkpoint(
                &wt.id,
                Some("Design Mode 改动前自动快照"),
                CheckpointTrigger::BeforeDispatch,
            ) {
                tracing::warn!(
                    "Design Mode 改动前自动打快照失败（不阻断主流程，wt={}）: {err}",
                    wt.id
                );
            }

            // 若携带视口截图，严格校验后隔离落盘至 /tmp/keel-design-<wt_id>/
            let screenshot_path = match payload
                .screenshot_data_url
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                Some(data_url) => {
                    let saved = design_bridge::save_design_screenshot(&wt.id, data_url)
                        .map_err(invalid_params_err)?;
                    Some(saved)
                }
                None => None,
            };

            let prompt_sent =
                design_bridge::build_design_prompt(&payload, screenshot_path.as_deref());

            core.agent_tracker
                .dispatch_prompt(&session.id, &prompt_sent)
                .await
                .map_err(|e| core_err_to_rpc(CoreError::Tracker(e)))?;

            let result = DesignDispatchResult {
                worktree_id: wt.id.clone(),
                session_id: session.id.clone(),
                selector: payload.selector.clone(),
                screenshot_path: screenshot_path
                    .as_ref()
                    .map(|p| p.to_string_lossy().into_owned()),
                prompt_sent,
            };

            core.registry.broadcast_event(
                events::DESIGN_CONTEXT_RECEIVED,
                &serde_json::json!({
                    "worktree_id": result.worktree_id,
                    "session_id": result.session_id,
                    "selector": result.selector,
                    "page_url": payload.page_url,
                    "tag_name": payload.tag_name,
                    "user_note": payload.user_note,
                    "screenshot_path": result.screenshot_path,
                    "prompt_sent": result.prompt_sent,
                    "received_at": now_ms(),
                }),
            );

            Ok((
                serde_json::to_value(result).map_err(|e| internal_err(e.to_string()))?,
                None,
            ))
        }

        // ==================== 零污染轮次快照与时光倒流回滚 ====================
        methods::CHECKPOINT_CREATE => {
            #[derive(Deserialize)]
            struct Params {
                worktree_id: String,
                #[serde(default)]
                label: Option<String>,
                #[serde(default)]
                trigger: Option<CheckpointTrigger>,
            }
            let p: Params = parse_params(params)?;
            let trigger = p.trigger.unwrap_or(CheckpointTrigger::Manual);
            let checkpoint = core
                .create_checkpoint(&p.worktree_id, p.label.as_deref(), trigger)
                .map_err(core_err_to_rpc)?;
            Ok((serde_json::json!({ "checkpoint": checkpoint }), None))
        }
        methods::CHECKPOINT_LIST => {
            #[derive(Deserialize)]
            struct Params {
                worktree_id: String,
            }
            let p: Params = parse_params(params)?;
            let _wt = load_worktree(core, &p.worktree_id)?;
            let checkpoints = core
                .store
                .list_checkpoints(&p.worktree_id)
                .map_err(|e| internal_err(e.to_string()))?;
            Ok((serde_json::json!({ "checkpoints": checkpoints }), None))
        }
        methods::CHECKPOINT_DIFF => {
            #[derive(Deserialize)]
            struct Params {
                checkpoint_id: String,
                #[serde(default)]
                compare_to_working_tree: bool,
            }
            let p: Params = parse_params(params)?;
            let cp = core
                .store
                .get_checkpoint(&p.checkpoint_id)
                .map_err(|e| internal_err(e.to_string()))?
                .ok_or_else(|| not_found_err(format!("快照 {}", p.checkpoint_id)))?;
            let wt = load_worktree(core, &cp.worktree_id)?;
            let diff = worktree_engine::diff_checkpoint(
                &wt,
                &cp.snapshot_oid,
                p.compare_to_working_tree,
            )
            .map_err(wt_err_to_rpc)?;
            Ok((
                serde_json::to_value(diff).map_err(|e| internal_err(e.to_string()))?,
                None,
            ))
        }
        methods::CHECKPOINT_RESTORE => {
            #[derive(Deserialize)]
            struct Params {
                checkpoint_id: String,
            }
            let p: Params = parse_params(params)?;
            let result = core
                .restore_checkpoint(&p.checkpoint_id)
                .map_err(core_err_to_rpc)?;
            Ok((
                serde_json::to_value(result).map_err(|e| internal_err(e.to_string()))?,
                None,
            ))
        }
        methods::CHECKPOINT_DELETE => {
            #[derive(Deserialize)]
            struct Params {
                checkpoint_id: String,
            }
            let p: Params = parse_params(params)?;
            let deleted = core
                .delete_checkpoint(&p.checkpoint_id)
                .map_err(core_err_to_rpc)?;
            Ok((serde_json::json!({ "deleted": deleted }), None))
        }

        // ==================== Personal Bot 持久身份、分层记忆与总控大脑 ====================
        methods::BOT_CHAT => {
            #[derive(Deserialize)]
            struct Params {
                message: String,
                #[serde(default)]
                source: Option<String>,
                #[serde(default)]
                provider_override: Option<BotBrainProviderKind>,
                #[serde(default)]
                runtime_api_key: Option<String>,
            }
            let p: Params = parse_params(params)?;
            let result = core
                .bot_engine
                .chat(
                    core,
                    race_mgr,
                    &p.message,
                    p.source.as_deref().unwrap_or("app"),
                    p.provider_override,
                    p.runtime_api_key.as_deref(),
                )
                .await
                .map_err(bot_engine_err_to_rpc)?;
            Ok((
                serde_json::to_value(result).map_err(|e| internal_err(e.to_string()))?,
                None,
            ))
        }
        methods::BOT_HISTORY => {
            #[derive(Deserialize, Default)]
            #[serde(default)]
            struct Params {
                limit: Option<usize>,
            }
            let p: Params = parse_optional_params(params)?;
            let messages = core
                .store
                .list_bot_messages(p.limit.unwrap_or(50))
                .map_err(|e| internal_err(e.to_string()))?;
            Ok((serde_json::json!({ "messages": messages }), None))
        }
        methods::BOT_CLEAR_HISTORY => {
            let cleared_count = core
                .store
                .clear_bot_messages()
                .map_err(|e| internal_err(e.to_string()))?;
            Ok((serde_json::json!({ "cleared_count": cleared_count }), None))
        }
        methods::BOT_GET_MEMORY => {
            let docs = core
                .bot_memory
                .get_memory()
                .map_err(bot_memory_err_to_rpc)?;
            Ok((
                serde_json::to_value(docs).map_err(|e| internal_err(e.to_string()))?,
                None,
            ))
        }
        methods::BOT_UPDATE_MEMORY => {
            #[derive(Deserialize, Default)]
            #[serde(default)]
            struct Params {
                soul_md: Option<String>,
                memory_md: Option<String>,
                #[serde(alias = "append_entry")]
                append_memory: Option<String>,
            }
            let p: Params = parse_optional_params(params)?;
            let docs = core
                .bot_memory
                .update_memory(
                    p.soul_md.as_deref(),
                    p.memory_md.as_deref(),
                    p.append_memory.as_deref(),
                )
                .map_err(bot_memory_err_to_rpc)?;
            Ok((
                serde_json::to_value(docs).map_err(|e| internal_err(e.to_string()))?,
                None,
            ))
        }
        methods::BOT_GET_CONFIG => {
            let cfg = core
                .bot_memory
                .get_config()
                .map_err(bot_memory_err_to_rpc)?;
            Ok((
                serde_json::to_value(cfg).map_err(|e| internal_err(e.to_string()))?,
                None,
            ))
        }
        methods::BOT_SET_CONFIG => {
            let cfg_val = match params.get("config") {
                Some(inner) if !inner.is_null() => inner.clone(),
                _ => params,
            };
            let cfg: BotBrainConfig = parse_params(cfg_val)?;
            let saved = core
                .bot_memory
                .set_config(&cfg)
                .map_err(bot_memory_err_to_rpc)?;
            Ok((
                serde_json::to_value(saved).map_err(|e| internal_err(e.to_string()))?,
                None,
            ))
        }

        // ==================== Personal Bot 定时巡逻与零端口远程通道 ====================
        methods::BOT_PATROL_CREATE => {
            #[derive(Deserialize)]
            struct Params {
                name: String,
                prompt: String,
                #[serde(default = "default_patrol_interval_minutes")]
                interval_minutes: u32,
                #[serde(default = "default_true")]
                enabled: bool,
                #[serde(default = "default_true")]
                notify_channels: bool,
            }
            let p: Params = parse_params(params)?;
            let name = p.name.trim().to_string();
            let prompt = p.prompt.trim().to_string();
            if name.is_empty() {
                return Err(invalid_params_err("巡逻任务名称不能为空".to_string()));
            }
            if prompt.is_empty() {
                return Err(invalid_params_err("巡逻提示词不能为空".to_string()));
            }
            if p.interval_minutes == 0 {
                return Err(invalid_params_err(
                    "巡逻间隔 interval_minutes 必须大于等于 1 分钟".to_string(),
                ));
            }
            let patrol = BotPatrolJob {
                id: format!("patrol-{}", Uuid::new_v4()),
                name,
                prompt,
                interval_minutes: p.interval_minutes,
                enabled: p.enabled,
                notify_channels: p.notify_channels,
                last_run_at: None,
                last_summary: None,
                last_success: None,
                created_at: now_ms(),
            };
            core.store
                .insert_patrol(&patrol)
                .map_err(|e| internal_err(e.to_string()))?;
            Ok((serde_json::json!({ "patrol": patrol }), None))
        }
        methods::BOT_PATROL_LIST => {
            let patrols = core
                .store
                .list_patrols()
                .map_err(|e| internal_err(e.to_string()))?;
            Ok((serde_json::json!({ "patrols": patrols }), None))
        }
        methods::BOT_PATROL_TOGGLE => {
            #[derive(Deserialize)]
            struct Params {
                #[serde(alias = "id")]
                patrol_id: String,
                enabled: bool,
            }
            let p: Params = parse_params(params)?;
            let patrol = core
                .store
                .toggle_patrol(&p.patrol_id, p.enabled)
                .map_err(|e| internal_err(e.to_string()))?
                .ok_or_else(|| not_found_err(format!("巡逻任务 {}", p.patrol_id)))?;
            Ok((serde_json::json!({ "patrol": patrol }), None))
        }
        methods::BOT_PATROL_RUN_NOW => {
            #[derive(Deserialize)]
            struct Params {
                #[serde(alias = "id")]
                patrol_id: String,
            }
            let p: Params = parse_params(params)?;
            let result = PatrolScheduler::run_patrol_now(core, &p.patrol_id)
                .await
                .map_err(core_err_to_rpc)?;
            Ok((
                serde_json::to_value(result).map_err(|e| internal_err(e.to_string()))?,
                None,
            ))
        }
        methods::BOT_PATROL_DELETE => {
            #[derive(Deserialize)]
            struct Params {
                #[serde(alias = "id")]
                patrol_id: String,
            }
            let p: Params = parse_params(params)?;
            let deleted = core
                .store
                .delete_patrol(&p.patrol_id)
                .map_err(|e| internal_err(e.to_string()))?;
            Ok((serde_json::json!({ "deleted": deleted }), None))
        }
        methods::CHANNEL_UPSERT => {
            #[derive(Deserialize)]
            struct Params {
                #[serde(default)]
                id: Option<String>,
                name: String,
                kind: ChannelKind,
                #[serde(default = "default_true")]
                enabled: bool,
                #[serde(default)]
                api_base_url: Option<String>,
                #[serde(default, alias = "bot_token_env")]
                token_env: Option<String>,
                #[serde(default)]
                webhook_url_env: Option<String>,
                #[serde(default)]
                signing_secret_env: Option<String>,
                #[serde(default)]
                allowed_chat_ids: Vec<String>,
                #[serde(default)]
                poll_inbound: bool,
            }
            let raw_val = match params.get("channel") {
                Some(inner) if !inner.is_null() => inner.clone(),
                _ => params,
            };
            let p: Params = parse_params(raw_val)?;
            let existing_created_at = if let Some(ref cid) = p.id {
                core.store
                    .get_channel(cid.trim())
                    .map_err(|e| internal_err(e.to_string()))?
                    .map(|c| c.created_at)
            } else {
                None
            };
            let mut channel = RemoteChannelConfig {
                id: p.id.unwrap_or_default(),
                name: p.name,
                kind: p.kind,
                enabled: p.enabled,
                api_base_url: p.api_base_url,
                token_env: p.token_env,
                webhook_url_env: p.webhook_url_env,
                signing_secret_env: p.signing_secret_env,
                allowed_chat_ids: p.allowed_chat_ids,
                poll_inbound: p.poll_inbound,
                created_at: existing_created_at.unwrap_or_else(now_ms),
            };
            channel_bridge::validate_and_normalize_channel(&mut channel)
                .map_err(invalid_params_err)?;
            core.store
                .upsert_channel(&channel)
                .map_err(|e| internal_err(e.to_string()))?;
            core.notify_channels_changed();
            Ok((serde_json::json!({ "channel": channel }), None))
        }
        methods::CHANNEL_LIST => {
            let channels = core
                .store
                .list_channels()
                .map_err(|e| internal_err(e.to_string()))?;
            Ok((serde_json::json!({ "channels": channels }), None))
        }
        methods::CHANNEL_DELETE => {
            #[derive(Deserialize)]
            struct Params {
                #[serde(alias = "id")]
                channel_id: String,
            }
            let p: Params = parse_params(params)?;
            let deleted = core
                .store
                .delete_channel(&p.channel_id)
                .map_err(|e| internal_err(e.to_string()))?;
            if deleted {
                core.notify_channels_changed();
            }
            Ok((serde_json::json!({ "deleted": deleted }), None))
        }
        methods::CHANNEL_TEST => {
            #[derive(Deserialize)]
            struct Params {
                #[serde(alias = "id")]
                channel_id: String,
            }
            let p: Params = parse_params(params)?;
            let channel = core
                .store
                .get_channel(&p.channel_id)
                .map_err(|e| internal_err(e.to_string()))?
                .ok_or_else(|| not_found_err(format!("远程通道 {}", p.channel_id)))?;
            let result = core.channel_bridge.test_channel(&channel).await;
            Ok((
                serde_json::to_value(result).map_err(|e| internal_err(e.to_string()))?,
                None,
            ))
        }

        // ==================== KeelDive 桌面执行臂双向 UDS 代理 ====================
        methods::DIVE_REGISTER_EXECUTOR => {
            let cid = client_id.ok_or_else(|| {
                invalid_params_err("仅允许本机 AF_UNIX UDS 客户端注册为 KeelDive 执行端".to_string())
            })?;
            #[derive(Deserialize, Default)]
            #[serde(default)]
            struct Params {
                accessibility_granted: bool,
                screen_recording_granted: bool,
                dry_run_default: bool,
                is_aborted: bool,
                privacy_blacklist_count: usize,
                recent_actions_count: u64,
            }
            let p: Params = parse_optional_params(params)?;
            let registered = core.dive_bridge.register_executor(
                cid,
                DiveExecutorStatus {
                    connected: true,
                    client_id: Some(cid),
                    accessibility_granted: p.accessibility_granted,
                    screen_recording_granted: p.screen_recording_granted,
                    dry_run_default: p.dry_run_default,
                    is_aborted: p.is_aborted,
                    privacy_blacklist_count: p.privacy_blacklist_count,
                    recent_actions_count: p.recent_actions_count,
                    updated_at: now_ms(),
                },
            );
            core.registry
                .broadcast_event(events::DIVE_STATUS_UPDATED, &registered);
            Ok((
                serde_json::to_value(registered).map_err(|e| internal_err(e.to_string()))?,
                None,
            ))
        }
        methods::DIVE_STATUS => {
            let st = core.dive_bridge.status();
            Ok((
                serde_json::to_value(st).map_err(|e| internal_err(e.to_string()))?,
                None,
            ))
        }
        methods::DIVE_OBSERVE => {
            #[derive(Deserialize, Default)]
            #[serde(default)]
            struct Params {
                include_screenshot: Option<bool>,
                annotate_set_of_mark: Option<bool>,
                max_elements: Option<u64>,
                timeout_ms: Option<u64>,
            }
            let p: Params = parse_optional_params(params)?;
            let res = core
                .dive_observe(
                    p.include_screenshot.unwrap_or(false),
                    p.annotate_set_of_mark.unwrap_or(true),
                    p.max_elements.unwrap_or(60),
                    p.timeout_ms.unwrap_or(20_000),
                )
                .await
                .map_err(invalid_params_err)?;
            Ok((res, None))
        }
        methods::DIVE_EXECUTE => {
            #[derive(Deserialize, Default)]
            #[serde(default)]
            struct Params {
                action: Option<Value>,
                kind: Option<String>,
                mark_id: Option<u64>,
                x: Option<f64>,
                y: Option<f64>,
                text: Option<String>,
                keys: Option<Value>,
                delta_x: Option<f64>,
                delta_y: Option<f64>,
                app_name_or_bundle_id: Option<String>,
                app: Option<String>,
                url: Option<String>,
                wait_ms: Option<u64>,
                reason: Option<String>,
                dry_run: Option<bool>,
                allow_high_risk: Option<bool>,
                timeout_ms: Option<u64>,
            }
            let p: Params = parse_params(params)?;
            let action = if let Some(act) = p.action.filter(|v| v.is_object()) {
                act
            } else if let Some(kind) = p.kind {
                serde_json::json!({
                    "kind": kind,
                    "mark_id": p.mark_id,
                    "x": p.x,
                    "y": p.y,
                    "text": p.text,
                    "keys": p.keys,
                    "delta_x": p.delta_x,
                    "delta_y": p.delta_y,
                    "app_name_or_bundle_id": p.app_name_or_bundle_id.or(p.app),
                    "url": p.url,
                    "wait_ms": p.wait_ms,
                    "reason": p.reason.unwrap_or_else(|| "RPC dive.execute 调用".to_string()),
                })
            } else {
                return Err(invalid_params_err(
                    "dive.execute 必须提供 action 对象或 kind 参数".to_string(),
                ));
            };

            let dry_run = p.dry_run.unwrap_or(true);
            let allow_high_risk = p.allow_high_risk.unwrap_or(false);
            let res = core
                .dive_execute(action, dry_run, allow_high_risk, p.timeout_ms.unwrap_or(25_000))
                .await
                .map_err(invalid_params_err)?;
            Ok((res, None))
        }
        methods::DIVE_ABORT => {
            #[derive(Deserialize, Default)]
            #[serde(default)]
            struct Params {
                reason: Option<String>,
                timeout_ms: Option<u64>,
            }
            let p: Params = parse_optional_params(params)?;
            let res = core
                .dive_abort(p.reason.as_deref(), p.timeout_ms.unwrap_or(10_000))
                .await
                .map_err(invalid_params_err)?;
            Ok((res, None))
        }
        methods::DIVE_REPORT_RESULT => {
            #[derive(Deserialize)]
            struct Params {
                request_id: String,
                ok: bool,
                #[serde(default)]
                result: Option<Value>,
                #[serde(default)]
                error: Option<String>,
                #[serde(default)]
                status: Option<DiveExecutorStatus>,
            }
            let p: Params = parse_params(params)?;
            if let (Some(cid), Some(st)) = (client_id, p.status) {
                if let Some(updated) = core.dive_bridge.update_status_if_client(cid, st) {
                    core.registry
                        .broadcast_event(events::DIVE_STATUS_UPDATED, &updated);
                }
            }
            let payload = if p.ok {
                p.result.unwrap_or(Value::Null)
            } else {
                match p.error {
                    Some(err) => Value::String(err),
                    None => p.result.unwrap_or(Value::Null),
                }
            };
            let accepted = core
                .dive_bridge
                .complete_request(&p.request_id, p.ok, payload);
            Ok((serde_json::json!({ "accepted": accepted }), None))
        }
        methods::DIVE_AUDIT_LOG => {
            #[derive(Deserialize, Default)]
            #[serde(default)]
            struct Params {
                limit: Option<usize>,
            }
            let p: Params = parse_optional_params(params)?;
            let records = core
                .store
                .list_dive_audits(p.limit.unwrap_or(20))
                .map_err(|e| internal_err(e.to_string()))?;
            Ok((serde_json::json!({ "records": records }), None))
        }

        other => Err(RpcError::new(
            error_codes::METHOD_NOT_FOUND,
            format!("未注册的 RPC 方法: {other}"),
            None,
        )),
    }
}

fn default_true() -> bool {
    true
}

fn default_patrol_interval_minutes() -> u32 {
    30
}

fn load_worktree(core: &DaemonCore, worktree_id: &str) -> Result<Worktree, RpcError> {
    core.store
        .get_worktree(worktree_id)
        .map_err(|e| internal_err(e.to_string()))?
        .ok_or_else(|| not_found_err(format!("Worktree {worktree_id}")))
}

fn parse_params<T: for<'de> Deserialize<'de>>(params: Value) -> Result<T, RpcError> {
    serde_json::from_value(params)
        .map_err(|e| invalid_params_err(format!("请求参数格式错误: {e}")))
}

fn parse_optional_params<T: for<'de> Deserialize<'de> + Default>(
    params: Value,
) -> Result<T, RpcError> {
    if params.is_null() {
        return Ok(T::default());
    }
    serde_json::from_value(params)
        .map_err(|e| invalid_params_err(format!("请求参数格式错误: {e}")))
}

fn invalid_params_err(msg: String) -> RpcError {
    RpcError::new(error_codes::INVALID_PARAMS, msg, None)
}

fn not_found_err(msg: String) -> RpcError {
    RpcError::new(error_codes::INVALID_PARAMS, format!("未找到目标: {msg}"), None)
}

fn internal_err(msg: String) -> RpcError {
    RpcError::new(error_codes::INTERNAL_ERROR, msg, None)
}

fn wt_err_to_rpc(err: WorktreeError) -> RpcError {
    match err {
        WorktreeError::ForcePushBlocked => RpcError::new(
            error_codes::INVALID_PARAMS,
            WorktreeError::ForcePushBlocked.to_string(),
            None,
        ),
        WorktreeError::InvalidRepo { .. } | WorktreeError::PortExhausted { .. } => {
            RpcError::new(error_codes::INVALID_PARAMS, err.to_string(), None)
        }
        other => RpcError::new(error_codes::INTERNAL_ERROR, other.to_string(), None),
    }
}

fn core_err_to_rpc(err: CoreError) -> RpcError {
    match err {
        CoreError::NotFound(m) => not_found_err(m),
        CoreError::Invalid(m) => invalid_params_err(m),
        CoreError::Config(e) => invalid_params_err(e.to_string()),
        CoreError::Worktree(e) => wt_err_to_rpc(e),
        CoreError::Tracker(crate::agent_tracker::TrackerError::SessionNotFound(s))
        | CoreError::Tracker(crate::agent_tracker::TrackerError::PermissionNotFound(s)) => {
            not_found_err(s)
        }
        other => internal_err(other.to_string()),
    }
}

fn bot_memory_err_to_rpc(err: BotMemoryError) -> RpcError {
    match err {
        BotMemoryError::Invalid(m) => invalid_params_err(m),
        other => internal_err(other.to_string()),
    }
}

fn bot_engine_err_to_rpc(err: BotEngineError) -> RpcError {
    match err {
        BotEngineError::Invalid(m) => invalid_params_err(m),
        BotEngineError::Memory(e) => bot_memory_err_to_rpc(e),
        BotEngineError::Core(e) => core_err_to_rpc(e),
        other => internal_err(other.to_string()),
    }
}
