//! KeelDive 桌面执行臂双向 UDS 代理桥接模块
//!
//! - 严格复用既有 `0o600` AF_UNIX UDS 通道，零新增监听端口；
//! - 维护当前在线注册的 macOS `Keel.app` 执行端（`executor_client_id` 与 `DiveExecutorStatus`）；
//! - 通过 `event.dive_command` 下发桌面观察/执行/急停信封，并基于 `oneshot` 等待 `dive.report_result` 回传；
//! - 当无执行端在线时返回清晰中文引导错误；当客户端掉线时自动注销并立即失败唤醒全部挂起请求。

use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use keel_protocol::rpc::events;
use keel_protocol::{DiveCommandEnvelope, DiveCommandKind, DiveExecutorStatus};
use serde_json::Value;
use tokio::sync::oneshot;
use uuid::Uuid;

use crate::process_monitor::now_ms;
use crate::uds_server::ClientRegistry;

/// 默认单次 KeelDive 指令等待超时（毫秒）
pub const DEFAULT_DIVE_COMMAND_TIMEOUT_MS: u64 = 20_000;

/// 跨端桌面指令代理调用错误（区分是否已向执行端实际派发，便于审计落库）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiveBridgeError {
    /// 已派发时携带对应的跨端请求 ID
    pub request_id: Option<String>,
    /// 是否已真实通过 UDS 派发给执行端
    pub dispatched: bool,
    /// 面向用户与调用方的清晰中文错误说明
    pub message: String,
}

impl fmt::Display for DiveBridgeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for DiveBridgeError {}

struct DiveBridgeState {
    executor_client_id: Option<u64>,
    status: DiveExecutorStatus,
    pending_requests: HashMap<String, oneshot::Sender<Result<Value, String>>>,
}

impl DiveBridgeState {
    fn default_offline_status() -> DiveExecutorStatus {
        DiveExecutorStatus {
            connected: false,
            client_id: None,
            accessibility_granted: false,
            screen_recording_granted: false,
            dry_run_default: true,
            is_aborted: false,
            privacy_blacklist_count: 0,
            recent_actions_count: 0,
            updated_at: now_ms(),
        }
    }
}

/// KeelDive 执行端注册表与双向 UDS RPC 请求-回执协调器
#[derive(Clone)]
pub struct DiveBridge {
    inner: Arc<Mutex<DiveBridgeState>>,
}

impl Default for DiveBridge {
    fn default() -> Self {
        Self::new()
    }
}

impl DiveBridge {
    /// 创建新的 KeelDive 双向代理桥接器
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(DiveBridgeState {
                executor_client_id: None,
                status: DiveBridgeState::default_offline_status(),
                pending_requests: HashMap::new(),
            })),
        }
    }

    /// 获取当前已注册的 macOS 执行端 UDS 客户端 ID
    pub fn executor_client_id(&self) -> Option<u64> {
        let guard = self.inner.lock().expect("DiveBridge 互斥锁已中毒");
        guard.executor_client_id
    }

    /// 获取当前 KeelDive 执行端最新连接与权限状态快照
    pub fn status(&self) -> DiveExecutorStatus {
        let guard = self.inner.lock().expect("DiveBridge 互斥锁已中毒");
        guard.status.clone()
    }

    /// 注册或刷新 macOS `Keel.app` 执行端在线状态
    ///
    /// 若此前由另一条 UDS 连接托管且尚未断开，则会安全失败唤醒旧连接的挂起请求后再切换注册。
    pub fn register_executor(
        &self,
        client_id: u64,
        mut status: DiveExecutorStatus,
    ) -> DiveExecutorStatus {
        status.connected = true;
        status.client_id = Some(client_id);
        if status.updated_at <= 0 {
            status.updated_at = now_ms();
        }

        let stale_senders: Vec<oneshot::Sender<Result<Value, String>>> = {
            let mut guard = self.inner.lock().expect("DiveBridge 互斥锁已中毒");
            let changed_client = guard
                .executor_client_id
                .is_some_and(|prev_id| prev_id != client_id);
            guard.executor_client_id = Some(client_id);
            guard.status = status.clone();
            if changed_client {
                guard.pending_requests.drain().map(|(_, tx)| tx).collect()
            } else {
                Vec::new()
            }
        };

        for tx in stale_senders {
            let _ = tx.send(Err(
                "KeelDive 桌面执行端已切换至新的 UDS 会话，旧挂起指令已终止。".to_string(),
            ));
        }

        status
    }

    /// 当已注册的执行端回传结果时顺带更新其运行状态
    pub fn update_status_if_client(
        &self,
        client_id: u64,
        mut status: DiveExecutorStatus,
    ) -> Option<DiveExecutorStatus> {
        let mut guard = self.inner.lock().expect("DiveBridge 互斥锁已中毒");
        if guard.executor_client_id != Some(client_id) {
            return None;
        }
        status.connected = true;
        status.client_id = Some(client_id);
        status.updated_at = now_ms();
        guard.status = status.clone();
        Some(status)
    }

    /// 标记当前已连接执行端处于急停状态（用于 `dive.abort` 完成后同步快照）
    pub fn mark_aborted(&self) -> Option<DiveExecutorStatus> {
        let mut guard = self.inner.lock().expect("DiveBridge 互斥锁已中毒");
        if !guard.status.connected {
            return None;
        }
        guard.status.is_aborted = true;
        guard.status.updated_at = now_ms();
        Some(guard.status.clone())
    }

    /// 当指定 `client_id` 断开 UDS 连接时自动注销执行端，并立即失败唤醒全部挂起请求
    pub fn unregister_if_client(&self, client_id: u64) -> Option<DiveExecutorStatus> {
        let (offline_status, pending_senders) = {
            let mut guard = self.inner.lock().expect("DiveBridge 互斥锁已中毒");
            if guard.executor_client_id != Some(client_id) {
                return None;
            }
            guard.executor_client_id = None;
            guard.status.connected = false;
            guard.status.client_id = None;
            guard.status.updated_at = now_ms();
            let senders: Vec<_> = guard.pending_requests.drain().map(|(_, tx)| tx).collect();
            (guard.status.clone(), senders)
        };

        for tx in pending_senders {
            let _ = tx.send(Err(
                "Keel.app 桌面执行端 UDS 连接已断开，挂起指令已中止。".to_string(),
            ));
        }

        Some(offline_status)
    }

    /// 向已注册的 macOS 执行端推送 `event.dive_command` 并阻塞等待 `dive.report_result` 回传
    pub async fn send_command_and_wait(
        &self,
        uds_broadcaster: &ClientRegistry,
        command: DiveCommandKind,
        payload: Value,
        timeout_ms: u64,
    ) -> Result<(String, Value), DiveBridgeError> {
        let effective_timeout_ms = if timeout_ms == 0 {
            DEFAULT_DIVE_COMMAND_TIMEOUT_MS
        } else {
            timeout_ms.clamp(100, 180_000)
        };
        let request_id = format!("dive-req-{}", Uuid::new_v4());

        let (client_id, rx) = {
            let mut guard = self.inner.lock().expect("DiveBridge 互斥锁已中毒");
            let Some(cid) = guard.executor_client_id.filter(|_| guard.status.connected) else {
                return Err(DiveBridgeError {
                    request_id: None,
                    dispatched: false,
                    message: "当前未检测到在线的 macOS KeelDive 执行端，请先打开 Keel.app 桌面端。"
                        .to_string(),
                });
            };
            let (tx, rx) = oneshot::channel();
            guard.pending_requests.insert(request_id.clone(), tx);
            (cid, rx)
        };

        let envelope = DiveCommandEnvelope {
            request_id: request_id.clone(),
            command,
            payload,
            timeout_ms: effective_timeout_ms,
        };

        if !uds_broadcaster.send_event_to_client(client_id, events::DIVE_COMMAND, &envelope) {
            let mut guard = self.inner.lock().expect("DiveBridge 互斥锁已中毒");
            guard.pending_requests.remove(&request_id);
            return Err(DiveBridgeError {
                request_id: None,
                dispatched: false,
                message: "Keel.app 桌面执行端当前不可达或已断开，请确认 Keel.app 正在运行。".to_string(),
            });
        }

        match tokio::time::timeout(Duration::from_millis(effective_timeout_ms), rx).await {
            Ok(Ok(Ok(result_val))) => Ok((request_id, result_val)),
            Ok(Ok(Err(err_msg))) => Err(DiveBridgeError {
                request_id: Some(request_id),
                dispatched: true,
                message: err_msg,
            }),
            Ok(Err(_recv_closed)) => {
                let mut guard = self.inner.lock().expect("DiveBridge 互斥锁已中毒");
                guard.pending_requests.remove(&request_id);
                Err(DiveBridgeError {
                    request_id: Some(request_id),
                    dispatched: true,
                    message: "KeelDive 执行回执通道已关闭，指令未完成。".to_string(),
                })
            }
            Err(_elapsed) => {
                let mut guard = self.inner.lock().expect("DiveBridge 互斥锁已中毒");
                guard.pending_requests.remove(&request_id);
                Err(DiveBridgeError {
                    request_id: Some(request_id),
                    dispatched: true,
                    message: format!(
                        "等待 Keel.app 桌面端执行 {:?} 超时（>{}ms）",
                        command, effective_timeout_ms
                    ),
                })
            }
        }
    }

    /// 完成挂起的桌面执行请求并唤醒对应等待协程（供 `dive.report_result` RPC 调用）
    pub fn complete_request(&self, request_id: &str, ok: bool, result_or_error: Value) -> bool {
        let tx_opt = {
            let mut guard = self.inner.lock().expect("DiveBridge 互斥锁已中毒");
            guard.pending_requests.remove(request_id)
        };
        let Some(tx) = tx_opt else {
            return false;
        };

        let outcome = if ok {
            Ok(result_or_error)
        } else {
            let err_text = match result_or_error {
                Value::String(s) => s,
                Value::Null => String::new(),
                other => other.to_string(),
            };
            let trimmed = err_text.trim();
            Err(if trimmed.is_empty() {
                "KeelDive 桌面执行端返回失败（未提供详细错误说明）".to_string()
            } else {
                trimmed.to_string()
            })
        };
        tx.send(outcome).is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[tokio::test]
    async fn test_dive_bridge_offline_and_disconnect_wakeup() {
        let bridge = DiveBridge::new();
        let registry = ClientRegistry::new();

        // 1. 未注册执行端时，应返回清晰的中文引导错误
        let err = bridge
            .send_command_and_wait(&registry, DiveCommandKind::Observe, json!({}), 1000)
            .await
            .expect_err("无执行端时应返回错误");
        assert!(!err.dispatched);
        assert!(err.message.contains("Keel.app"));

        // 2. 注册执行端后，在不存在实际 socket 句柄时会快速返回不可达错误且不泄漏 pending_requests
        let registered = bridge.register_executor(
            42,
            DiveExecutorStatus {
                connected: false,
                client_id: None,
                accessibility_granted: true,
                screen_recording_granted: true,
                dry_run_default: true,
                is_aborted: false,
                privacy_blacklist_count: 8,
                recent_actions_count: 0,
                updated_at: 0,
            },
        );
        assert!(registered.connected);
        assert_eq!(registered.client_id, Some(42));
        assert_eq!(bridge.executor_client_id(), Some(42));

        // 3. 模拟直接写入 pending 请求并在断线时自动失败唤醒
        let (tx, rx) = oneshot::channel();
        {
            let mut guard = bridge.inner.lock().unwrap();
            guard.pending_requests.insert("req-pending-1".to_string(), tx);
        }

        // 其他无关客户端断线不应注销 42
        assert!(bridge.unregister_if_client(999).is_none());
        assert_eq!(bridge.executor_client_id(), Some(42));

        // 客户端 42 断线应自动注销并唤醒挂起请求
        let offline = bridge
            .unregister_if_client(42)
            .expect("客户端 42 断线应返回降级状态");
        assert!(!offline.connected);
        assert_eq!(offline.client_id, None);
        assert!(!bridge.status().connected);

        let woken = rx.await.expect("挂起请求应被立即唤醒");
        assert!(woken.is_err());
        assert!(woken.unwrap_err().contains("断开"));

        // 4. complete_request 正确完成指定请求并拒绝未知 ID
        let (tx2, rx2) = oneshot::channel();
        {
            let mut guard = bridge.inner.lock().unwrap();
            guard.pending_requests.insert("req-ok-2".to_string(), tx2);
        }
        assert!(!bridge.complete_request("req-missing", true, json!({})));
        assert!(bridge.complete_request("req-ok-2", true, json!({ "executed": true })));
        let res2 = rx2.await.unwrap().unwrap();
        assert_eq!(res2["executed"], json!(true));
    }
}
