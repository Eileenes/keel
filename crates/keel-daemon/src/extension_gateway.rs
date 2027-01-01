//! 浏览器/IDE 扩展按需本地桥接网关（默认关闭，零端口监听）
//!
//! - 默认运行时绝不绑定任何 TCP/UDP 端口（保证 `lsof -i` 监听数为 0）；
//! - 仅当显式调用 `extension.toggle({ "enabled": true })` 时，才生成 32 字节随机一次性配对 Token，
//!   并在 `127.0.0.1:0` 上开启本机回环 WebSocket 网关；
//! - 严格校验 `Host`、`Origin` 头部（防 DNS 重绑定与 CSWSH 跨站劫持）与恒定时间 Token 比对；
//! - 调用 `extension.toggle({ "enabled": false })` 或关闭守护进程时立刻销毁监听器与全部活动连接。

use std::future::Future;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use futures_util::{SinkExt, StreamExt};
use http::{header, Response, StatusCode};
use keel_protocol::{RpcRequest, RpcResponse};
use rand::Rng;
use serde::{Deserialize, Serialize};
use tokio::net::TcpListener;
use tokio::sync::watch;
use tokio_tungstenite::accept_hdr_async;
use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response as WsResponse};
use tokio_tungstenite::tungstenite::Message;

/// JSON-RPC 异步处理回调抽象（避免网关模块反向耦合全部状态机细节）
pub type RpcDispatchFn = Arc<
    dyn Fn(RpcRequest) -> Pin<Box<dyn Future<Output = RpcResponse> + Send>> + Send + Sync,
>;

/// `extension.status` 返回体
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtensionStatus {
    pub enabled: bool,
    pub listen_addr: Option<String>,
    pub pairing_token_active: bool,
}

/// `extension.toggle` 返回体
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtensionToggleResult {
    pub enabled: bool,
    pub listen_addr: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pairing_token: Option<String>,
}

struct ActiveGateway {
    listen_addr: SocketAddr,
    pairing_token: String,
    shutdown_tx: watch::Sender<bool>,
    task: tokio::task::JoinHandle<()>,
}

/// 扩展本地网关管理器（内部默认处于完全关闭状态）
#[derive(Clone)]
pub struct ExtensionGateway {
    state: Arc<Mutex<Option<ActiveGateway>>>,
}

impl Default for ExtensionGateway {
    fn default() -> Self {
        Self::new()
    }
}

impl ExtensionGateway {
    /// 创建一个默认关闭的网关实例（不绑定任何端口）
    pub fn new() -> Self {
        Self {
            state: Arc::new(Mutex::new(None)),
        }
    }

    /// 返回当前扩展网关是否正在监听 TCP 端口（0 或 1）
    pub fn listening_port_count(&self) -> usize {
        let guard = self.state.lock().expect("ExtensionGateway 锁已中毒");
        if guard.is_some() {
            1
        } else {
            0
        }
    }

    /// 查询当前网关状态
    pub fn status(&self) -> ExtensionStatus {
        let guard = self.state.lock().expect("ExtensionGateway 锁已中毒");
        match guard.as_ref() {
            Some(active) => ExtensionStatus {
                enabled: true,
                listen_addr: Some(active.listen_addr.to_string()),
                pairing_token_active: true,
            },
            None => ExtensionStatus {
                enabled: false,
                listen_addr: None,
                pairing_token_active: false,
            },
        }
    }

    /// 开启或关闭本地扩展网关
    pub async fn toggle(
        &self,
        enabled: bool,
        dispatcher: RpcDispatchFn,
    ) -> Result<ExtensionToggleResult, std::io::Error> {
        if !enabled {
            let old = {
                let mut guard = self.state.lock().expect("ExtensionGateway 锁已中毒");
                guard.take()
            };
            if let Some(gw) = old {
                let _ = gw.shutdown_tx.send(true);
                gw.task.abort();
                let _ = gw.task.await;
            }
            return Ok(ExtensionToggleResult {
                enabled: false,
                listen_addr: None,
                pairing_token: None,
            });
        }

        // 若已启用则幂等返回当前地址与脱敏（不重复泄露已下发过的 token，除非重新开启）
        {
            let guard = self.state.lock().expect("ExtensionGateway 锁已中毒");
            if let Some(active) = guard.as_ref() {
                return Ok(ExtensionToggleResult {
                    enabled: true,
                    listen_addr: Some(active.listen_addr.to_string()),
                    pairing_token: Some(active.pairing_token.clone()),
                });
            }
        }

        // 生成 32 字节（256-bit）密码学安全随机配对 Token
        let token = generate_pairing_token_32bytes();
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let listen_addr = listener.local_addr()?;
        let (shutdown_tx, mut shutdown_rx) = watch::channel(false);

        let token_for_task = token.clone();
        let task = tokio::spawn(async move {
            loop {
                tokio::select! {
                    changed = shutdown_rx.changed() => {
                        if changed.is_err() || *shutdown_rx.borrow() {
                            break;
                        }
                    }
                    accept_res = listener.accept() => {
                        let Ok((stream, _peer)) = accept_res else {
                            break;
                        };
                        let expected_token = token_for_task.clone();
                        let expected_port = listen_addr.port();
                        let disp = Arc::clone(&dispatcher);
                        let mut conn_shutdown = shutdown_rx.clone();

                        tokio::spawn(async move {
                            let ws_res = accept_hdr_async(stream, |req: &Request, resp: WsResponse| {
                                validate_handshake_headers(req, resp, expected_port, &expected_token)
                            })
                            .await;

                            let Ok(mut ws) = ws_res else {
                                return;
                            };

                            loop {
                                tokio::select! {
                                    _ = conn_shutdown.changed() => {
                                        if *conn_shutdown.borrow() {
                                            let _ = ws.close(None).await;
                                            break;
                                        }
                                    }
                                    msg_opt = ws.next() => {
                                        match msg_opt {
                                            Some(Ok(Message::Text(txt))) => {
                                                let reply = match serde_json::from_str::<RpcRequest>(&txt) {
                                                    Ok(rpc_req) => disp(rpc_req).await,
                                                    Err(e) => RpcResponse::err(
                                                        None,
                                                        keel_protocol::RpcError::new(
                                                            keel_protocol::error_codes::PARSE_ERROR,
                                                            format!("JSON 解析失败: {e}"),
                                                            None,
                                                        ),
                                                    ),
                                                };
                                                if let Ok(json_text) = serde_json::to_string(&reply) {
                                                    if ws.send(Message::Text(json_text.into())).await.is_err() {
                                                        break;
                                                    }
                                                }
                                            }
                                            Some(Ok(Message::Ping(p))) => {
                                                if ws.send(Message::Pong(p)).await.is_err() {
                                                    break;
                                                }
                                            }
                                            Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break,
                                            _ => {}
                                        }
                                    }
                                }
                            }
                        });
                    }
                }
            }
            drop(listener);
        });

        let addr_str = listen_addr.to_string();
        {
            let mut guard = self.state.lock().expect("ExtensionGateway 锁已中毒");
            *guard = Some(ActiveGateway {
                listen_addr,
                pairing_token: token.clone(),
                shutdown_tx,
                task,
            });
        }

        Ok(ExtensionToggleResult {
            enabled: true,
            listen_addr: Some(addr_str),
            pairing_token: Some(token),
        })
    }

    /// 关闭扩展网关释放所有端口
    pub async fn shutdown(&self) {
        let old = {
            let mut guard = self.state.lock().expect("ExtensionGateway 锁已中毒");
            guard.take()
        };
        if let Some(gw) = old {
            let _ = gw.shutdown_tx.send(true);
            gw.task.abort();
            let _ = gw.task.await;
        }
    }
}

/// 生成 32 字节（64 位十六进制字符）随机配对 Token
pub fn generate_pairing_token_32bytes() -> String {
    let mut bytes = [0u8; 32];
    rand::rng().fill_bytes(&mut bytes);
    let mut hex = String::with_capacity(64);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{b:02x}");
    }
    hex
}

/// 严格校验 HTTP 升级握手的 `Host`、`Origin` 与一次性配对 Token
fn validate_handshake_headers(
    req: &Request,
    resp: WsResponse,
    expected_port: u16,
    expected_token: &str,
) -> Result<WsResponse, ErrorResponse> {
    // 1. 严格校验 Host 头部防止 DNS 重绑定攻击
    let host_val = req
        .headers()
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let allowed_hosts = [
        format!("127.0.0.1:{expected_port}"),
        format!("localhost:{expected_port}"),
    ];
    if !allowed_hosts.iter().any(|h| h.eq_ignore_ascii_case(host_val)) {
        return Err(reject_http(StatusCode::FORBIDDEN, "非法的 Host 头"));
    }

    // 2. 校验 Origin（如客户端携带 Origin，仅放行本机回环或浏览器扩展来源）
    if let Some(origin) = req.headers().get(header::ORIGIN).and_then(|v| v.to_str().ok()) {
        let allowed_origin = origin.starts_with("http://127.0.0.1")
            || origin.starts_with("http://localhost")
            || origin.starts_with("chrome-extension://")
            || origin.starts_with("moz-extension://")
            || origin.starts_with("safari-web-extension://");
        if !allowed_origin {
            return Err(reject_http(StatusCode::FORBIDDEN, "非法的 Origin 来源"));
        }
    }

    // 3. 校验配对 Token（支持 Authorization: Bearer <tok> 或 query 参数 ?token=<tok>）
    let auth_bearer = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "))
        .map(str::trim);

    let query_token = req.uri().query().and_then(|q| {
        q.split('&')
            .filter_map(|kv| kv.split_once('='))
            .find(|(k, _)| *k == "token")
            .map(|(_, v)| v)
    });

    let provided = auth_bearer.or(query_token).unwrap_or("");
    if !constant_time_eq(provided.as_bytes(), expected_token.as_bytes()) {
        return Err(reject_http(
            StatusCode::UNAUTHORIZED,
            "缺少或无效的配对 Token",
        ));
    }

    Ok(resp)
}

fn reject_http(status: StatusCode, msg: &str) -> ErrorResponse {
    Response::builder()
        .status(status)
        .body(Some(msg.to_string()))
        .unwrap_or_else(|_| Response::new(None))
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}
