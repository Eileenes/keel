//! Keel 核心守护进程与控制面库

pub mod agent_tracker;
pub mod bot_engine;
pub mod bot_memory;
pub mod channel_bridge;
pub mod config;
pub mod core;
pub mod cost_tracker;
pub mod design_bridge;
pub mod dive_bridge;
pub mod extension_gateway;
pub mod patrol_scheduler;
pub mod process_monitor;
pub mod pty_manager;
pub mod race_manager;
pub mod review_store;
pub mod rpc_handler;
pub mod uds_server;
pub mod worktree_engine;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::watch;

use crate::core::{CoreError, DaemonCore};
use crate::patrol_scheduler::PatrolScheduler;
use crate::race_manager::RaceManager;
use crate::rpc_handler::build_uds_dispatcher;
use crate::uds_server::{bind_uds_listener, serve_uds_with_disconnect, UdsDisconnectCallback};

/// 获取 Keel 默认数据目录（`~/Library/Application Support/Keel`）
pub fn default_keel_dir() -> PathBuf {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp"));
    #[cfg(target_os = "macos")]
    {
        home.join("Library")
            .join("Application Support")
            .join("Keel")
    }
    #[cfg(not(target_os = "macos"))]
    {
        home.join(".local").join("share").join("keel")
    }
}

/// 默认 Unix Domain Socket 路径
pub fn default_socket_path() -> PathBuf {
    default_keel_dir().join("keel.sock")
}

/// 默认 SQLite 数据库路径
pub fn default_db_path() -> PathBuf {
    default_keel_dir().join("keel.db")
}

/// 默认 Personal Bot 身份与分层记忆目录（`~/Library/Application Support/Keel/bot`）
pub fn default_bot_dir() -> PathBuf {
    default_keel_dir().join("bot")
}

/// 根据 socket 路径推导关联的 PID 锁文件路径
pub fn pid_lock_path_for_socket(socket_path: &std::path::Path) -> PathBuf {
    PathBuf::from(format!("{}.pid", socket_path.display()))
}

/// 运行中的守护进程实例句柄
pub struct DaemonInstanceHandle {
    pub core: Arc<DaemonCore>,
    pub race_mgr: Arc<RaceManager>,
    pub shutdown_tx: watch::Sender<bool>,
    pub main_task: tokio::task::JoinHandle<()>,
}

impl DaemonInstanceHandle {
    /// 发送优雅停止信号并等待后台清理完成
    pub async fn shutdown(self) {
        let _ = self.shutdown_tx.send(true);
        let _ = self.main_task.await;
    }
}

/// 启动完整的 Keel Daemon 控制面实例（返回 `DaemonInstanceHandle`）
pub fn start_daemon_instance(
    socket_path: PathBuf,
    db_path: &std::path::Path,
    sample_interval_ms: u64,
) -> Result<DaemonInstanceHandle, CoreError> {
    start_daemon_instance_with_bot_dir(socket_path, db_path, sample_interval_ms, None)
}

/// 启动完整的 Keel Daemon 控制面实例（支持显式指定 Personal Bot 记忆目录以实现测试隔离）
pub fn start_daemon_instance_with_bot_dir(
    socket_path: PathBuf,
    db_path: &std::path::Path,
    sample_interval_ms: u64,
    bot_dir: Option<PathBuf>,
) -> Result<DaemonInstanceHandle, CoreError> {
    let listener = bind_uds_listener(&socket_path).map_err(|e| {
        CoreError::Worktree(crate::worktree_engine::WorktreeError::Io(e))
    })?;
    let resolved_bot_dir = crate::bot_memory::resolve_bot_dir(bot_dir.as_deref());
    let core = DaemonCore::new_with_bot_dir(socket_path.clone(), db_path, resolved_bot_dir)?;
    let race_mgr = Arc::new(RaceManager::new(Arc::clone(&core)));
    let dispatcher = build_uds_dispatcher(Arc::clone(&core), Arc::clone(&race_mgr));

    let (shutdown_tx, shutdown_rx) = watch::channel(false);

    // 定时采样进程树 RSS 与重复 MCP 指标任务（每 2 秒触发一次）
    let core_sample = Arc::clone(&core);
    let mut sample_shutdown = shutdown_rx.clone();
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_millis(sample_interval_ms.max(200)));
        loop {
            tokio::select! {
                _ = sample_shutdown.changed() => {
                    if *sample_shutdown.borrow() {
                        break;
                    }
                }
                _ = ticker.tick() => {
                    let c = Arc::clone(&core_sample);
                    let _ = tokio::task::spawn_blocking(move || {
                        c.sample_metrics_snapshot(true);
                    })
                    .await;
                }
            }
        }
    });

    let patrol_scheduler = PatrolScheduler::spawn(Arc::clone(&core));

    let registry = core.registry.clone();
    let pty_mgr = core.pty_manager.clone();
    let core_for_disconnect = Arc::clone(&core);
    let on_disconnect: UdsDisconnectCallback = Arc::new(move |client_id| {
        core_for_disconnect.on_uds_client_disconnected(client_id);
    });
    let core_for_shutdown = Arc::clone(&core);
    let main_task = tokio::spawn(async move {
        serve_uds_with_disconnect(
            listener,
            socket_path,
            registry,
            pty_mgr,
            dispatcher,
            Some(on_disconnect),
            shutdown_rx,
        )
        .await;
        core_for_shutdown.shutdown().await;
        patrol_scheduler.shutdown().await;
    });

    Ok(DaemonInstanceHandle {
        core,
        race_mgr,
        shutdown_tx,
        main_task,
    })
}
