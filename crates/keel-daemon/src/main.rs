//! Keel 守护进程启动入口
//!
//! 职责：
//! - 解析 `--socket`（`$KEEL_SOCKET_PATH`）与 `--db`（`$KEEL_DB_PATH`）路径参数；
//! - 创建排他 `flock` PID 锁文件防止重复启动覆盖正在工作的 UDS；
//! - 启动 UDS 多路复用服务与定时 2 秒进程树 RSS 采样推送；
//! - 捕获 `SIGTERM` / `SIGINT` 信号优雅退出并彻底清理进程树、临时 Hook 目录与 socket/PID 文件。

use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};

use clap::Parser;
use keel_daemon::{
    default_db_path, default_socket_path, pid_lock_path_for_socket,
    start_daemon_instance_with_bot_dir,
};
use tracing_subscriber::EnvFilter;

#[derive(Debug, Parser)]
#[command(name = "keel-daemon", version, about = "Keel 多 Agent 工作台控制面守护进程")]
struct DaemonArgs {
    /// Unix Domain Socket 监听路径
    #[arg(long, env = "KEEL_SOCKET_PATH")]
    socket: Option<PathBuf>,

    /// SQLite 状态库文件路径
    #[arg(long, env = "KEEL_DB_PATH")]
    db: Option<PathBuf>,

    /// Personal Bot 持久身份与记忆文件存储目录（默认 ~/Library/Application Support/Keel/bot/）
    #[arg(long, env = "KEEL_BOT_DIR")]
    bot_dir: Option<PathBuf>,

    /// 进程树 RSS 内存采样周期（毫秒），默认 2000 毫秒
    #[arg(long, default_value_t = 2000)]
    sample_interval_ms: u64,
}

/// PID 排他文件锁守卫，Drop 时自动清理锁文件
struct PidLockGuard {
    path: PathBuf,
    _file: File,
}

impl PidLockGuard {
    fn acquire(path: &Path) -> Result<Self, String> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| format!("创建 PID 锁父目录失败: {e}"))?;
            }
        }
        let mut file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(path)
            .map_err(|e| format!("打开 PID 锁文件 `{}` 失败: {e}", path.display()))?;

        let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
        if rc != 0 {
            let mut existing = String::new();
            let _ = file.read_to_string(&mut existing);
            return Err(format!(
                "Keel Daemon 已在运行中（PID={}，锁文件: {}）",
                existing.trim(),
                path.display()
            ));
        }

        file.set_len(0)
            .map_err(|e| format!("清空 PID 锁文件失败: {e}"))?;
        file.seek(SeekFrom::Start(0))
            .map_err(|e| format!("定位 PID 锁文件失败: {e}"))?;
        writeln!(file, "{}", std::process::id())
            .map_err(|e| format!("写入 PID 失败: {e}"))?;
        file.flush()
            .map_err(|e| format!("刷盘 PID 锁文件失败: {e}"))?;

        Ok(Self {
            path: path.to_path_buf(),
            _file: file,
        })
    }
}

impl Drop for PidLockGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

#[tokio::main]
async fn main() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt().with_env_filter(filter).init();

    let args = DaemonArgs::parse();
    let socket_path = args.socket.unwrap_or_else(default_socket_path);
    let db_path = args.db.unwrap_or_else(default_db_path);
    let pid_path = pid_lock_path_for_socket(&socket_path);

    let _pid_guard = match PidLockGuard::acquire(&pid_path) {
        Ok(g) => g,
        Err(msg) => {
            eprintln!("启动失败: {msg}");
            std::process::exit(1);
        }
    };

    tracing::info!(
        pid = std::process::id(),
        socket = %socket_path.display(),
        db = %db_path.display(),
        "Keel Daemon 正在启动（默认零 TCP/UDP 监听）"
    );

    let handle = match start_daemon_instance_with_bot_dir(
        socket_path.clone(),
        &db_path,
        args.sample_interval_ms,
        args.bot_dir,
    ) {
            Ok(h) => h,
            Err(e) => {
                eprintln!("Keel Daemon 初始化失败: {e}");
                std::process::exit(1);
            }
        };

    // 等待 SIGINT / SIGTERM 触发优雅停机
    wait_for_shutdown_signal().await;
    tracing::info!("收到停止信号，正在清理活跃会话进程树、临时 Hook 目录与 UDS...");

    handle.shutdown().await;
    if socket_path.exists() {
        let _ = std::fs::remove_file(&socket_path);
    }
    tracing::info!("Keel Daemon 已安全退出");
}

async fn wait_for_shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };

    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut sigterm) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            sigterm.recv().await;
        } else {
            std::future::pending::<()>().await;
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {}
        _ = terminate => {}
    }
}
