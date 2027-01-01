//! 基于 `portable-pty` 的伪终端会话托管与 PGID 零孤儿进程清理模块
//!
//! - 每个会话在独立的进程组（`setsid()`，PGID = 根进程 PID）中运行；
//! - 为每个会话维护 2 MiB（`2 * 1024 * 1024` 字节）环形历史回放缓冲；
//! - 支持按 PGID 及进程树递归清理整棵进程树（含 `setsid` 脱离孙进程），返回已清理 PID 列表；
//! - 支持向指定会话写入标准输入字节（用于交互键盘输入、审阅批注回传与权限审批）。

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::io::{Read, Write};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use portable_pty::{native_pty_system, Child, CommandBuilder, MasterPty, PtySize};
use thiserror::Error;
use tokio::sync::mpsc;

use crate::process_monitor;

/// 单会话环形历史缓冲容量上限：2 MiB
pub const PTY_HISTORY_CAPACITY: usize = 2 * 1024 * 1024;

/// PTY 管理层错误
#[derive(Debug, Error)]
pub enum PtyError {
    /// 打开 PTY 或派生进程失败
    #[error("PTY 创建或启动失败: {0}")]
    Spawn(String),

    /// 未找到目标会话
    #[error("未找到活跃 PTY 会话: {0}")]
    SessionNotFound(String),

    /// 写入 PTY stdin 或调整尺寸失败
    #[error("PTY I/O 操作失败: {0}")]
    Io(#[from] std::io::Error),
}

/// 从 PTY 读线程向异步运行时派发的流事件
#[derive(Debug, Clone)]
pub enum PtyStreamEvent {
    /// 收到新的终端输出字节流
    Output {
        session_id: String,
        stream_id: u32,
        data: Bytes,
    },
    /// 子进程已退出并携带退出码
    Exited {
        session_id: String,
        stream_id: u32,
        exit_code: Option<i32>,
    },
}

/// 共享环形缓冲区类型别名
type SharedRingBuffer = Arc<Mutex<VecDeque<u8>>>;

/// 虚拟流历史映射类型别名
type VirtualHistoryMap = Arc<Mutex<HashMap<String, SharedRingBuffer>>>;

/// 单个 PTY 会话句柄
struct PtySessionEntry {
    stream_id: u32,
    pid: Option<u32>,
    pgid: Option<i32>,
    writer: Arc<Mutex<Box<dyn Write + Send>>>,
    master: Arc<Mutex<Box<dyn MasterPty + Send>>>,
    child: Arc<Mutex<Option<Box<dyn Child + Send>>>>,
    history: SharedRingBuffer,
}

/// 多会话 PTY 管理器
#[derive(Clone)]
pub struct PtyManager {
    sessions: Arc<Mutex<HashMap<String, Arc<PtySessionEntry>>>>,
    virtual_histories: VirtualHistoryMap,
    stream_to_session: Arc<Mutex<HashMap<u32, String>>>,
    event_tx: mpsc::UnboundedSender<PtyStreamEvent>,
}

impl PtyManager {
    /// 创建 PTY 管理器并返回流事件接收通道
    pub fn new() -> (Self, mpsc::UnboundedReceiver<PtyStreamEvent>) {
        let (event_tx, event_rx) = mpsc::unbounded_channel();
        (
            Self {
                sessions: Arc::new(Mutex::new(HashMap::new())),
                virtual_histories: Arc::new(Mutex::new(HashMap::new())),
                stream_to_session: Arc::new(Mutex::new(HashMap::new())),
                event_tx,
            },
            event_rx,
        )
    }

    /// 在隔离的 PTY 与独立进程组中启动会话进程
    #[allow(clippy::too_many_arguments)]
    pub fn spawn_session(
        &self,
        session_id: &str,
        stream_id: u32,
        cwd: &Path,
        command: &[String],
        env_vars: &[(String, String)],
        cols: u16,
        rows: u16,
    ) -> Result<(Option<u32>, Option<i32>), PtyError> {
        if command.is_empty() {
            return Err(PtyError::Spawn("启动命令不能为空".to_string()));
        }

        let pty_system = native_pty_system();
        let pair = pty_system
            .openpty(PtySize {
                rows: rows.max(1),
                cols: cols.max(1),
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|e| PtyError::Spawn(e.to_string()))?;

        let mut cmd = CommandBuilder::new(&command[0]);
        for arg in &command[1..] {
            cmd.arg(arg);
        }
        cmd.cwd(cwd);
        // 设定标准终端类型避免交互式 CLI 退化或报错
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        for (k, v) in env_vars {
            cmd.env(k, v);
        }

        let child = pair
            .slave
            .spawn_command(cmd)
            .map_err(|e| PtyError::Spawn(format!("执行 `{}` 失败: {e}", command[0])))?;
        // 及时释放父进程持有的 slave 句柄，确保子进程全部退出后读端可立即感知 EOF
        drop(pair.slave);

        let pid = child.process_id();
        let pgid = pair
            .master
            .process_group_leader()
            .or_else(|| pid.map(|p| p as i32));

        let mut reader = pair
            .master
            .try_clone_reader()
            .map_err(|e| PtyError::Spawn(format!("克隆 PTY 读句柄失败: {e}")))?;
        let writer = pair
            .master
            .take_writer()
            .map_err(|e| PtyError::Spawn(format!("获取 PTY 写句柄失败: {e}")))?;

        let history = Arc::new(Mutex::new(VecDeque::with_capacity(64 * 1024)));
        let child: Box<dyn Child + Send> = child;
        let child_arc = Arc::new(Mutex::new(Some(child)));

        let entry = Arc::new(PtySessionEntry {
            stream_id,
            pid,
            pgid,
            writer: Arc::new(Mutex::new(writer)),
            master: Arc::new(Mutex::new(pair.master)),
            child: Arc::clone(&child_arc),
            history: Arc::clone(&history),
        });

        {
            let mut map = self.sessions.lock().expect("PTY sessions 锁已中毒");
            map.insert(session_id.to_string(), Arc::clone(&entry));
        }
        {
            let mut s2s = self
                .stream_to_session
                .lock()
                .expect("PTY stream 映射锁已中毒");
            s2s.insert(stream_id, session_id.to_string());
        }

        // 后台线程持续读取 PTY 输出写入 2 MiB 环形缓冲并通知异步分发器
        let sid_owned = session_id.to_string();
        let event_tx = self.event_tx.clone();
        std::thread::Builder::new()
            .name(format!("pty-reader-{stream_id}"))
            .spawn(move || {
                let mut buf = [0u8; 16 * 1024];
                loop {
                    match reader.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => {
                            let chunk = &buf[..n];
                            {
                                let mut hist = history.lock().expect("PTY 历史缓冲锁已中毒");
                                append_ring_buffer(&mut hist, chunk, PTY_HISTORY_CAPACITY);
                            }
                            let _ = event_tx.send(PtyStreamEvent::Output {
                                session_id: sid_owned.clone(),
                                stream_id,
                                data: Bytes::copy_from_slice(chunk),
                            });
                        }
                        Err(err) => {
                            // EIO 在 Unix PTY slave 全部关闭时属于正常 EOF 信号
                            if err.raw_os_error() == Some(libc::EIO) {
                                break;
                            }
                            if err.kind() == std::io::ErrorKind::Interrupted {
                                continue;
                            }
                            break;
                        }
                    }
                }

                // 获取退出码并清理子进程状态防止僵尸进程残留
                let mut exit_code: Option<i32> = None;
                for _ in 0..20 {
                    let wait_res = {
                        let mut guard = child_arc.lock().expect("PTY child 锁已中毒");
                        match guard.as_mut() {
                            Some(c) => match c.try_wait() {
                                Ok(Some(status)) => Some(Some(status.exit_code() as i32)),
                                Ok(None) => None,
                                Err(_) => Some(None),
                            },
                            None => Some(None),
                        }
                    };
                    match wait_res {
                        Some(code) => {
                            exit_code = code;
                            break;
                        }
                        None => std::thread::sleep(Duration::from_millis(10)),
                    }
                }

                let _ = event_tx.send(PtyStreamEvent::Exited {
                    session_id: sid_owned,
                    stream_id,
                    exit_code,
                });
            })
            .map_err(|e| PtyError::Spawn(format!("启动 PTY 读线程失败: {e}")))?;

        Ok((pid, pgid))
    }

    /// 获取会话当前 2 MiB 环形历史回放缓冲快照（同时支持 PTY 与 ACP 虚拟流）
    pub fn snapshot_history(&self, session_id: &str) -> Vec<u8> {
        let entry = {
            let map = self.sessions.lock().expect("PTY sessions 锁已中毒");
            map.get(session_id).cloned()
        };
        if let Some(entry) = entry {
            let hist = entry.history.lock().expect("PTY 历史缓冲锁已中毒");
            return hist.iter().copied().collect();
        }
        let v_hist = {
            let map = self
                .virtual_histories
                .lock()
                .expect("虚拟历史缓冲锁已中毒");
            map.get(session_id).cloned()
        };
        if let Some(h) = v_hist {
            let hist = h.lock().expect("虚拟历史队列锁已中毒");
            return hist.iter().copied().collect();
        }
        Vec::new()
    }

    /// 向已存在的会话历史缓冲追加外部/ACP 输出（供非 PTY 传输模式复用 2MB 回放）
    pub fn push_external_history(&self, session_id: &str, bytes: &[u8]) {
        let entry = {
            let map = self.sessions.lock().expect("PTY sessions 锁已中毒");
            map.get(session_id).cloned()
        };
        if let Some(entry) = entry {
            let mut hist = entry.history.lock().expect("PTY 历史缓冲锁已中毒");
            append_ring_buffer(&mut hist, bytes, PTY_HISTORY_CAPACITY);
            return;
        }
        let v_hist = {
            let mut map = self
                .virtual_histories
                .lock()
                .expect("虚拟历史缓冲锁已中毒");
            Arc::clone(
                map.entry(session_id.to_string())
                    .or_insert_with(|| Arc::new(Mutex::new(VecDeque::with_capacity(16 * 1024)))),
            )
        };
        let mut hist = v_hist.lock().expect("虚拟历史队列锁已中毒");
        append_ring_buffer(&mut hist, bytes, PTY_HISTORY_CAPACITY);
    }

    /// 注册一条用于 2 MiB 历史回放管理的虚拟流会话（如 ACP 会话）
    pub fn register_virtual_stream(&self, session_id: &str, stream_id: u32) {
        {
            let mut map = self
                .virtual_histories
                .lock()
                .expect("虚拟历史缓冲锁已中毒");
            map.entry(session_id.to_string())
                .or_insert_with(|| Arc::new(Mutex::new(VecDeque::with_capacity(16 * 1024))));
        }
        let mut s2s = self
            .stream_to_session
            .lock()
            .expect("PTY stream 映射锁已中毒");
        s2s.insert(stream_id, session_id.to_string());
    }

    /// 查询会话当前记录的 `(pid, pgid)`
    pub fn get_pid_pgid(&self, session_id: &str) -> Option<(Option<u32>, Option<i32>)> {
        let map = self.sessions.lock().expect("PTY sessions 锁已中毒");
        map.get(session_id).map(|e| (e.pid, e.pgid))
    }

    /// 通过 `stream_id` 反查 `session_id`
    pub fn session_id_by_stream(&self, stream_id: u32) -> Option<String> {
        let s2s = self
            .stream_to_session
            .lock()
            .expect("PTY stream 映射锁已中毒");
        s2s.get(&stream_id).cloned()
    }

    /// 向指定会话 PTY stdin 写入字节数据（键盘输入或代码审阅修复指令）
    pub fn write_input(&self, session_id: &str, data: &[u8]) -> Result<(), PtyError> {
        let entry = {
            let map = self.sessions.lock().expect("PTY sessions 锁已中毒");
            map.get(session_id).cloned()
        }
        .ok_or_else(|| PtyError::SessionNotFound(session_id.to_string()))?;

        let mut writer = entry.writer.lock().expect("PTY writer 锁已中毒");
        writer.write_all(data)?;
        writer.flush()?;
        Ok(())
    }

    /// 通过 `stream_id` 写入 PTY stdin
    pub fn write_input_by_stream(&self, stream_id: u32, data: &[u8]) -> Result<(), PtyError> {
        let sid = self
            .session_id_by_stream(stream_id)
            .ok_or_else(|| PtyError::SessionNotFound(format!("stream_id={stream_id}")))?;
        self.write_input(&sid, data)
    }

    /// 调整指定会话 PTY 窗口尺寸
    pub fn resize(&self, session_id: &str, cols: u16, rows: u16) -> Result<(), PtyError> {
        let entry = {
            let map = self.sessions.lock().expect("PTY sessions 锁已中毒");
            map.get(session_id).cloned()
        }
        .ok_or_else(|| PtyError::SessionNotFound(session_id.to_string()))?;

        let master = entry.master.lock().expect("PTY master 锁已中毒");
        master
            .resize(PtySize {
                rows: rows.max(1),
                cols: cols.max(1),
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|e| PtyError::Io(std::io::Error::other(e.to_string())))
    }

    /// 通过 `stream_id` 调整 PTY 窗口尺寸
    pub fn resize_by_stream(&self, stream_id: u32, cols: u16, rows: u16) -> Result<(), PtyError> {
        let sid = self
            .session_id_by_stream(stream_id)
            .ok_or_else(|| PtyError::SessionNotFound(format!("stream_id={stream_id}")))?;
        self.resize(&sid, cols, rows)
    }

    /// 递归清理会话的整棵 PGID 进程树（确保零孤儿残留），返回已清理的 PID 列表
    pub fn kill_session_tree(&self, session_id: &str) -> Vec<u32> {
        {
            let mut vmap = self
                .virtual_histories
                .lock()
                .expect("虚拟历史缓冲锁已中毒");
            vmap.remove(session_id);
        }
        let entry = {
            let mut map = self.sessions.lock().expect("PTY sessions 锁已中毒");
            map.remove(session_id)
        };
        let Some(entry) = entry else {
            return Vec::new();
        };

        {
            let mut s2s = self
                .stream_to_session
                .lock()
                .expect("PTY stream 映射锁已中毒");
            s2s.remove(&entry.stream_id);
        }

        let killed = kill_process_tree(entry.pid, entry.pgid);

        // 回收 child 防止僵尸句柄
        if let Ok(mut child_guard) = entry.child.lock() {
            if let Some(mut child) = child_guard.take() {
                let _ = child.kill();
                let _ = child.wait();
            }
        }

        killed
    }

    /// 清理所有托管的活跃 PTY 会话进程树（Daemon 退出时调用）
    pub fn kill_all(&self) -> Vec<u32> {
        let session_ids: Vec<String> = {
            let map = self.sessions.lock().expect("PTY sessions 锁已中毒");
            map.keys().cloned().collect()
        };
        let mut all_killed = Vec::new();
        for sid in session_ids {
            all_killed.extend(self.kill_session_tree(&sid));
        }
        all_killed
    }
}

/// 按 `root_pid` 与 `pgid` 递归清理整棵进程树（先 `SIGTERM`，短暂等待后再 `SIGKILL` 兜底）
pub fn kill_process_tree(root_pid: Option<u32>, pgid: Option<i32>) -> Vec<u32> {
    let mut tracked_pids = BTreeSet::new();

    // 1. 先采集当前完整进程树 PID（含子进程、孙进程与脱离 PGID 的后代）
    for pid in process_monitor::collect_tree_pids(root_pid, pgid) {
        tracked_pids.insert(pid);
    }

    // 2. 第一阶段发送 SIGTERM（同时对 -pgid 与全部已识别 PID 发送）
    if let Some(g) = pgid {
        if g > 1 {
            unsafe {
                libc::kill(-g, libc::SIGTERM);
            }
        }
    }
    for &pid in &tracked_pids {
        if pid > 1 {
            unsafe {
                libc::kill(pid as libc::pid_t, libc::SIGTERM);
            }
        }
    }

    // 3. 轮询等待最多 250ms 让进程优雅退出
    for _ in 0..10 {
        for pid in process_monitor::collect_tree_pids(root_pid, pgid) {
            tracked_pids.insert(pid);
        }
        let any_alive = tracked_pids
            .iter()
            .any(|&pid| process_monitor::is_pid_alive(pid));
        if !any_alive {
            return tracked_pids.into_iter().collect();
        }
        std::thread::sleep(Duration::from_millis(25));
    }

    // 4. 第二阶段对仍存活的后代（含刚 fork 出的新进程）发送 SIGKILL 强制清理
    for pid in process_monitor::collect_tree_pids(root_pid, pgid) {
        tracked_pids.insert(pid);
    }
    if let Some(g) = pgid {
        if g > 1 {
            unsafe {
                libc::kill(-g, libc::SIGKILL);
            }
        }
    }
    for &pid in &tracked_pids {
        if pid > 1 {
            unsafe {
                libc::kill(pid as libc::pid_t, libc::SIGKILL);
            }
        }
    }

    // 短暂确认内核回收信号投递完成
    for _ in 0..10 {
        let any_alive = tracked_pids
            .iter()
            .any(|&pid| process_monitor::is_pid_alive(pid));
        if !any_alive {
            break;
        }
        std::thread::sleep(Duration::from_millis(15));
    }

    tracked_pids.into_iter().collect()
}

/// 向固定最大容量的环形字节队列追加数据，超出部分从头部丢弃
pub fn append_ring_buffer(buf: &mut VecDeque<u8>, data: &[u8], capacity: usize) {
    if capacity == 0 {
        return;
    }
    if data.len() >= capacity {
        buf.clear();
        buf.extend(&data[data.len() - capacity..]);
        return;
    }
    let excess = (buf.len() + data.len()).saturating_sub(capacity);
    if excess > 0 {
        buf.drain(..excess);
    }
    buf.extend(data);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_ring_buffer_2mb_cap() {
        let mut ring = VecDeque::new();
        let chunk = vec![b'A'; 1_500_000];
        append_ring_buffer(&mut ring, &chunk, PTY_HISTORY_CAPACITY);
        assert_eq!(ring.len(), 1_500_000);

        let chunk2 = vec![b'B'; 1_000_000];
        append_ring_buffer(&mut ring, &chunk2, PTY_HISTORY_CAPACITY);
        assert_eq!(ring.len(), PTY_HISTORY_CAPACITY);
        // 尾部 1_000_000 字节全为 'B'，前面保留最新的 'A'
        let tail_start = PTY_HISTORY_CAPACITY - 1_000_000;
        assert_eq!(ring[0], b'A');
        assert_eq!(ring[tail_start - 1], b'A');
        assert_eq!(ring[tail_start], b'B');
    }
}
