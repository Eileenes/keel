//! Unix Domain Socket（`0o600` 权限）多路复用服务器与慢消费者保护模块
//!
//! - 严格将监听 socket 文件权限设置为 `0o600`（`std::os::unix::fs::PermissionsExt`）；
//! - 同一 UDS 连接复用 JSON-RPC 控制帧（`0x01`）、PTY 输出流（`0x02`）、
//!   PTY 输入流（`0x03`）、窗口大小变更（`0x04`）和心跳帧（`0x05`）；
//! - 对慢消费者使用有界输出队列：当积压超限时主动丢弃队头旧 `PtyOutput` 帧并推送 `event.pty_resync`，
//!   绝不阻塞守护进程主循环或其他正常客户端；
//! - 超出 1 MiB（`MAX_FRAME_PAYLOAD_LEN`）的非法入站帧会被底层帧解码器立即拒收并断开异常连接。

use std::collections::{HashMap, HashSet, VecDeque};
use std::future::Future;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use keel_protocol::frame::{read_frame, write_frame, Frame, FrameType, MAX_FRAME_PAYLOAD_LEN};
use keel_protocol::rpc::{error_codes, events, RpcError, RpcNotification, RpcRequest, RpcResponse};
use serde::Serialize;
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::{watch, Notify};

use crate::pty_manager::PtyManager;

/// 每个客户端 PTY 输出队列的最大保留帧数（慢消费者超过此上限将丢弃最旧帧并触发 `event.pty_resync`）
pub const MAX_CLIENT_PTY_QUEUE_FRAMES: usize = 128;

/// 每个客户端控制信令/事件队列容量上限
pub const MAX_CLIENT_CONTROL_QUEUE_FRAMES: usize = 512;

/// 单帧 PTY 分片上限（512 KiB，远低于 1 MiB 协议硬上限，留足裕度）
pub const PTY_CHUNK_SPLIT_SIZE: usize = 512 * 1024;

/// RPC 处理器返回结果及可选的后置 PTY 回放订阅动作（确保响应帧严格先于历史回放帧发送）
#[derive(Debug, Clone)]
pub struct RpcDispatchOutput {
    pub response: RpcResponse,
    pub post_attach_replay: Option<(u32, Vec<u8>)>,
}

impl RpcDispatchOutput {
    /// 构造普通无附加动作的 RPC 输出
    pub fn simple(response: RpcResponse) -> Self {
        Self {
            response,
            post_attach_replay: None,
        }
    }
}

/// 带连接上下文的异步 RPC 分发回调
pub type UdsRpcDispatcher = Arc<
    dyn Fn(u64, RpcRequest) -> Pin<Box<dyn Future<Output = RpcDispatchOutput> + Send>>
        + Send
        + Sync,
>;

/// 单个连接的有界双通道发送队列（控制信令优先，PTY 输出可安全丢旧保新）
struct ClientQueueInner {
    control_queue: VecDeque<Frame>,
    pty_queue: VecDeque<Frame>,
    resync_notified_streams: HashSet<u32>,
    closed: bool,
}

/// 单个已连接 UDS 客户端状态
struct ClientHandle {
    subscribed_streams: Mutex<HashSet<u32>>,
    queue: Mutex<ClientQueueInner>,
    notify: Notify,
}

impl ClientHandle {
    fn new() -> Self {
        Self {
            subscribed_streams: Mutex::new(HashSet::new()),
            queue: Mutex::new(ClientQueueInner {
                control_queue: VecDeque::with_capacity(32),
                pty_queue: VecDeque::with_capacity(64),
                resync_notified_streams: HashSet::new(),
                closed: false,
            }),
            notify: Notify::new(),
        }
    }

    /// 在同一队列锁下先压入 `session.attach` 响应帧，再订阅 `stream_id` 并压入历史回放帧，杜绝乱序
    fn enqueue_attach_response_and_replay(
        &self,
        resp_frame: Frame,
        stream_id: u32,
        replay_bytes: &[u8],
    ) {
        {
            let mut subs = self.subscribed_streams.lock().expect("订阅集合锁已中毒");
            subs.insert(stream_id);
        }
        {
            let mut q = self.queue.lock().expect("客户端队列锁已中毒");
            if q.closed {
                return;
            }
            if q.control_queue.len() >= MAX_CLIENT_CONTROL_QUEUE_FRAMES {
                q.control_queue.pop_front();
            }
            q.control_queue.push_back(resp_frame);
            for chunk in replay_bytes.chunks(PTY_CHUNK_SPLIT_SIZE) {
                if let Ok(frame) = Frame::pty_output(stream_id, Bytes::copy_from_slice(chunk)) {
                    if q.pty_queue.len() >= MAX_CLIENT_PTY_QUEUE_FRAMES {
                        q.pty_queue.pop_front();
                    }
                    q.pty_queue.push_back(frame);
                }
            }
        }
        self.notify.notify_one();
    }

    /// 入队控制或通知帧（高优先级，不阻塞调用方）
    fn enqueue_control(&self, frame: Frame) {
        {
            let mut q = self.queue.lock().expect("客户端队列锁已中毒");
            if q.closed {
                return;
            }
            if q.control_queue.len() >= MAX_CLIENT_CONTROL_QUEUE_FRAMES {
                q.control_queue.pop_front();
            }
            q.control_queue.push_back(frame);
        }
        self.notify.notify_one();
    }

    /// 入队 PTY 输出帧；若队列满则丢弃最旧帧并补发 `event.pty_resync` 通知
    fn enqueue_pty_output(&self, stream_id: u32, frame: Frame) {
        {
            let mut q = self.queue.lock().expect("客户端队列锁已中毒");
            if q.closed {
                return;
            }
            if q.pty_queue.len() >= MAX_CLIENT_PTY_QUEUE_FRAMES {
                q.pty_queue.pop_front();
                if q.resync_notified_streams.insert(stream_id) {
                    let notif = RpcNotification::new(
                        events::PTY_RESYNC,
                        Some(serde_json::json!({
                            "stream_id": stream_id,
                            "reason": "slow_consumer_dropped_old_frames"
                        })),
                    );
                    if let Ok(resync_frame) = Frame::rpc_json(0, &notif) {
                        if q.control_queue.len() >= MAX_CLIENT_CONTROL_QUEUE_FRAMES {
                            q.control_queue.pop_front();
                        }
                        q.control_queue.push_back(resync_frame);
                    }
                }
            } else if q.pty_queue.len() < MAX_CLIENT_PTY_QUEUE_FRAMES / 2 {
                // 队列消化至半满以下时复位 resync 提示去重标记
                q.resync_notified_streams.remove(&stream_id);
            }
            q.pty_queue.push_back(frame);
        }
        self.notify.notify_one();
    }

    fn close(&self) {
        {
            let mut q = self.queue.lock().expect("客户端队列锁已中毒");
            q.closed = true;
        }
        self.notify.notify_one();
    }
}

/// 跨连接客户端注册中心，负责 `session.attach`/`detach` 订阅与全局事件广播
#[derive(Clone)]
pub struct ClientRegistry {
    next_client_id: Arc<AtomicU64>,
    clients: Arc<Mutex<HashMap<u64, Arc<ClientHandle>>>>,
}

impl Default for ClientRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl ClientRegistry {
    /// 创建新的客户端注册中心
    pub fn new() -> Self {
        Self {
            next_client_id: Arc::new(AtomicU64::new(1)),
            clients: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    fn register_client(&self) -> (u64, Arc<ClientHandle>) {
        let id = self.next_client_id.fetch_add(1, Ordering::Relaxed);
        let handle = Arc::new(ClientHandle::new());
        let mut map = self.clients.lock().expect("客户端注册表锁已中毒");
        map.insert(id, Arc::clone(&handle));
        (id, handle)
    }

    fn unregister_client(&self, client_id: u64) {
        let handle = {
            let mut map = self.clients.lock().expect("客户端注册表锁已中毒");
            map.remove(&client_id)
        };
        if let Some(h) = handle {
            h.close();
        }
    }

    /// 订阅指定 `stream_id` 的实时 PTY 输出
    pub fn subscribe_stream(&self, client_id: u64, stream_id: u32) {
        let handle = {
            let map = self.clients.lock().expect("客户端注册表锁已中毒");
            map.get(&client_id).cloned()
        };
        if let Some(h) = handle {
            let mut subs = h.subscribed_streams.lock().expect("订阅集合锁已中毒");
            subs.insert(stream_id);
        }
    }

    /// 取消订阅指定 `stream_id`
    pub fn unsubscribe_stream(&self, client_id: u64, stream_id: u32) {
        let handle = {
            let map = self.clients.lock().expect("客户端注册表锁已中毒");
            map.get(&client_id).cloned()
        };
        if let Some(h) = handle {
            let mut subs = h.subscribed_streams.lock().expect("订阅集合锁已中毒");
            subs.remove(&stream_id);
        }
    }

    /// 向特定客户端立即入队一段历史回放字节（自动按分片上限拆分，绝不超 1 MiB）
    pub fn enqueue_replay_bytes(&self, client_id: u64, stream_id: u32, data: &[u8]) {
        if data.is_empty() {
            return;
        }
        let handle = {
            let map = self.clients.lock().expect("客户端注册表锁已中毒");
            map.get(&client_id).cloned()
        };
        let Some(h) = handle else {
            return;
        };
        for chunk in data.chunks(PTY_CHUNK_SPLIT_SIZE) {
            if let Ok(frame) = Frame::pty_output(stream_id, Bytes::copy_from_slice(chunk)) {
                h.enqueue_pty_output(stream_id, frame);
            }
        }
    }

    /// 向当前订阅了 `stream_id` 的全部客户端推送实时 PTY 输出
    pub fn publish_pty_output(&self, stream_id: u32, data: &[u8]) {
        if data.is_empty() {
            return;
        }
        let targets: Vec<Arc<ClientHandle>> = {
            let map = self.clients.lock().expect("客户端注册表锁已中毒");
            map.values()
                .filter(|h| {
                    h.subscribed_streams
                        .lock()
                        .expect("订阅集合锁已中毒")
                        .contains(&stream_id)
                })
                .cloned()
                .collect()
        };

        if targets.is_empty() {
            return;
        }

        for chunk in data.chunks(PTY_CHUNK_SPLIT_SIZE) {
            let Ok(frame) = Frame::pty_output(stream_id, Bytes::copy_from_slice(chunk)) else {
                continue;
            };
            for h in &targets {
                h.enqueue_pty_output(stream_id, frame.clone());
            }
        }
    }

    /// 向所有在线 UDS 客户端广播 JSON-RPC 单向事件通知（`event.*`）
    pub fn broadcast_event<P: Serialize>(&self, event_name: &str, params: &P) {
        let Ok(params_val) = serde_json::to_value(params) else {
            return;
        };
        let notif = RpcNotification::new(event_name, Some(params_val));
        let Ok(frame) = Frame::rpc_json(0, &notif) else {
            return;
        };
        if frame.payload.len() > MAX_FRAME_PAYLOAD_LEN {
            return;
        }
        let targets: Vec<Arc<ClientHandle>> = {
            let map = self.clients.lock().expect("客户端注册表锁已中毒");
            map.values().cloned().collect()
        };
        for h in targets {
            h.enqueue_control(frame.clone());
        }
    }

    /// 向指定 `client_id` 的单个 UDS 客户端定向推送 JSON-RPC 单向事件通知（`event.*`）
    pub fn send_event_to_client<P: Serialize>(
        &self,
        client_id: u64,
        event_name: &str,
        params: &P,
    ) -> bool {
        let Ok(params_val) = serde_json::to_value(params) else {
            return false;
        };
        let notif = RpcNotification::new(event_name, Some(params_val));
        let Ok(frame) = Frame::rpc_json(0, &notif) else {
            return false;
        };
        if frame.payload.len() > MAX_FRAME_PAYLOAD_LEN {
            return false;
        }
        let target = {
            let map = self.clients.lock().expect("客户端注册表锁已中毒");
            map.get(&client_id).cloned()
        };
        let Some(h) = target else {
            return false;
        };
        h.enqueue_control(frame);
        true
    }
}

/// 客户端连接断开时的异步/同步清理回调类型
pub type UdsDisconnectCallback = Arc<dyn Fn(u64) + Send + Sync>;

/// 绑定 UDS 监听套接字并严格将权限设置为 `0o600`
pub fn bind_uds_listener(socket_path: &Path) -> Result<UnixListener, std::io::Error> {
    if let Some(parent) = socket_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
            // 尽量收紧目录权限（忽略某些临时挂载不支持）
            let _ = std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700));
        }
    }

    if socket_path.exists() {
        std::fs::remove_file(socket_path)?;
    }

    let listener = UnixListener::bind(socket_path)?;
    // 绝对安全红线：UDS socket 权限必须严格设置为 0o600
    std::fs::set_permissions(socket_path, std::fs::Permissions::from_mode(0o600))?;
    Ok(listener)
}

/// 运行 UDS 多路复用服务主循环，直至收到关闭信号
pub async fn serve_uds(
    listener: UnixListener,
    socket_path: PathBuf,
    registry: ClientRegistry,
    pty_manager: PtyManager,
    dispatcher: UdsRpcDispatcher,
    shutdown_rx: watch::Receiver<bool>,
) {
    serve_uds_with_disconnect(
        listener,
        socket_path,
        registry,
        pty_manager,
        dispatcher,
        None,
        shutdown_rx,
    )
    .await;
}

/// 运行 UDS 多路复用服务主循环（支持注册客户端断线回调以自动注销桌面执行端）
pub async fn serve_uds_with_disconnect(
    listener: UnixListener,
    socket_path: PathBuf,
    registry: ClientRegistry,
    pty_manager: PtyManager,
    dispatcher: UdsRpcDispatcher,
    on_disconnect: Option<UdsDisconnectCallback>,
    mut shutdown_rx: watch::Receiver<bool>,
) {
    loop {
        tokio::select! {
            changed = shutdown_rx.changed() => {
                if changed.is_err() || *shutdown_rx.borrow() {
                    break;
                }
            }
            accept_res = listener.accept() => {
                match accept_res {
                    Ok((stream, _addr)) => {
                        let reg = registry.clone();
                        let pty = pty_manager.clone();
                        let disp = Arc::clone(&dispatcher);
                        let disconnect_cb = on_disconnect.clone();
                        let conn_shutdown = shutdown_rx.clone();
                        tokio::spawn(async move {
                            handle_uds_connection(stream, reg, pty, disp, disconnect_cb, conn_shutdown).await;
                        });
                    }
                    Err(e) => {
                        tracing::error!("UDS accept 异常: {e}");
                        break;
                    }
                }
            }
        }
    }

    if socket_path.exists() {
        let _ = std::fs::remove_file(&socket_path);
    }
}

/// 处理单个客户端连接的并发读写多路复用
async fn handle_uds_connection(
    stream: UnixStream,
    registry: ClientRegistry,
    pty_manager: PtyManager,
    dispatcher: UdsRpcDispatcher,
    on_disconnect: Option<UdsDisconnectCallback>,
    mut shutdown_rx: watch::Receiver<bool>,
) {
    let (client_id, client_handle) = registry.register_client();
    let (mut reader, mut writer) = stream.into_split();

    // 独立异步写协程：优先发控制帧，其次发 PTY 输出帧
    let handle_for_writer = Arc::clone(&client_handle);
    let writer_task = tokio::spawn(async move {
        loop {
            let next_frame = {
                let mut q = handle_for_writer.queue.lock().expect("客户端队列锁已中毒");
                if let Some(ctrl) = q.control_queue.pop_front() {
                    Some(ctrl)
                } else if let Some(pty) = q.pty_queue.pop_front() {
                    Some(pty)
                } else if q.closed {
                    break;
                } else {
                    None
                }
            };

            if let Some(frame) = next_frame {
                if write_frame(&mut writer, &frame).await.is_err() {
                    break;
                }
            } else {
                handle_for_writer.notify.notified().await;
            }
        }
    });

    // 读协程：收包并按帧类型派发
    loop {
        let frame_opt = tokio::select! {
            changed = shutdown_rx.changed() => {
                if changed.is_err() || *shutdown_rx.borrow() {
                    break;
                }
                continue;
            }
            res = read_frame(&mut reader) => {
                match res {
                    Ok(opt) => opt,
                    Err(err) => {
                        tracing::warn!("客户端 {client_id} 帧读取/校验失败并断开: {err}");
                        break;
                    }
                }
            }
        };

        let Some(frame) = frame_opt else {
            break;
        };

        match frame.frame_type {
            FrameType::RpcJson => {
                let handle_clone = Arc::clone(&client_handle);
                let disp = Arc::clone(&dispatcher);
                match frame.parse_rpc_json::<RpcRequest>() {
                    Ok(req) => {
                        let stream_id = frame.stream_id;
                        // 对每个 RPC 请求在独立轻量 task 中执行，避免阻塞同一连接上的 PTY 键入与心跳
                        tokio::spawn(async move {
                            let out = disp(client_id, req).await;
                            if let Ok(resp_frame) = Frame::rpc_json(stream_id, &out.response) {
                                if let Some((attach_stream, replay)) = out.post_attach_replay {
                                    handle_clone.enqueue_attach_response_and_replay(
                                        resp_frame,
                                        attach_stream,
                                        &replay,
                                    );
                                } else {
                                    handle_clone.enqueue_control(resp_frame);
                                }
                            }
                        });
                    }
                    Err(e) => {
                        let err_resp = RpcResponse::err(
                            None,
                            RpcError::new(
                                error_codes::PARSE_ERROR,
                                format!("JSON-RPC 解析失败: {e}"),
                                None,
                            ),
                        );
                        if let Ok(resp_frame) = Frame::rpc_json(0, &err_resp) {
                            handle_clone.enqueue_control(resp_frame);
                        }
                    }
                }
            }
            FrameType::PtyInput => {
                let _ = pty_manager.write_input_by_stream(frame.stream_id, &frame.payload);
            }
            FrameType::PtyResize => {
                if let Ok((cols, rows)) = frame.parse_pty_resize() {
                    let _ = pty_manager.resize_by_stream(frame.stream_id, cols, rows);
                }
            }
            FrameType::Heartbeat => {
                if let Ok(ts) = frame.parse_heartbeat() {
                    client_handle.enqueue_control(Frame::heartbeat(ts));
                }
            }
            FrameType::PtyOutput => {
                // 客户端上行不应发送 PtyOutput，安全忽略
            }
        }
    }

    registry.unregister_client(client_id);
    if let Some(cb) = on_disconnect {
        cb(client_id);
    }
    writer_task.abort();
    let _ = writer_task.await;
}
