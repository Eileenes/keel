//! 零端口远程消息通道桥接模块（Telegram 长轮询 + 飞书/Lark HMAC-SHA256 + 通用 JSON Webhook）
//!
//! 安全基线：
//! - 全程仅发起出站 HTTP/HTTPS 请求，守护进程自身监听端口数严格为 **0**；
//! - Telegram 双向对话采用出站 `getUpdates` 长轮询，并强制校验 `allowed_chat_ids` 白名单
//!   （白名单为空时拒绝一切外部 `chat_id`）；
//! - 所有密钥/Token/Webhook URL 仅允许以环境变量名形式保存在配置中，绝不明文落盘或回传。

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::join_all;
use keel_protocol::rpc::events;
use keel_protocol::{ChannelKind, ChannelTestResult, RemoteChannelConfig};
use serde_json::{json, Value};
use uuid::Uuid;

use crate::core::DaemonCore;
use crate::process_monitor::now_ms;
use crate::review_store::ReviewStore;

/// 出站 HTTP 请求默认超时（秒）
const OUTBOUND_HTTP_TIMEOUT_SECS: u64 = 15;
/// Telegram 长轮询 `timeout=15` 对应的客户端请求超时（秒）
const TELEGRAM_POLL_CLIENT_TIMEOUT_SECS: u64 = 25;
/// Telegram `getUpdates` 服务端挂起秒数
pub const TELEGRAM_LONG_POLL_TIMEOUT_SECS: u64 = 15;

/// 单条解析后的 Telegram 入站消息更新
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TelegramInboundUpdate {
    /// Telegram 更新递增 ID（用于计算下一次 `offset = update_id + 1`）
    pub update_id: i64,
    /// 会话 `chat_id` 字符串表示（兼容正负整数与字符串）
    pub chat_id: String,
    /// 消息文本内容（非文本消息如贴纸/图片为 `None`）
    pub text: Option<String>,
    /// 可选发送者用户名
    pub sender_username: Option<String>,
}

/// 单次 Telegram 长轮询批次处理统计
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TelegramPollBatchResult {
    /// 下一次轮询应传入的 `offset`（若本次无更新则为 `None`）
    pub next_offset: Option<i64>,
    /// 通过白名单并成功触发 Bot 对话回复的消息数
    pub processed_count: usize,
    /// 因不在 `allowed_chat_ids` 白名单内而被严格拦截丢弃的消息数
    pub rejected_count: usize,
}

/// 零端口远程通道桥接器
#[derive(Clone)]
pub struct ChannelBridge {
    http_client: reqwest::Client,
}

impl Default for ChannelBridge {
    fn default() -> Self {
        Self::new()
    }
}

impl ChannelBridge {
    /// 初始化远程通道桥接器（仅创建出站 HTTP 客户端，不绑定任何端口）
    pub fn new() -> Self {
        let http_client = reqwest::Client::builder()
            .timeout(Duration::from_secs(TELEGRAM_POLL_CLIENT_TIMEOUT_SECS))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self { http_client }
    }

    /// 测试指定远程通道的出站连通性（发送一条测试提示消息并校验对端响应）
    pub async fn test_channel(&self, channel: &RemoteChannelConfig) -> ChannelTestResult {
        let title = format!("[Keel] 通道连通性测试 · {}", channel.name);
        let body = format!(
            "Keel 零端口远程通道 `{}`（id={}）连通性验证成功。",
            channel.name, channel.id
        );
        self.send_via_channel(channel, "channel.test", &title, &body)
            .await
    }

    /// 向全部已启用的通道并发推送巡逻简报或告警，单通道失败绝不阻塞其他通道，返回成功送达数
    pub async fn notify_all_enabled(
        &self,
        store: &ReviewStore,
        title: &str,
        body: &str,
    ) -> usize {
        let channels = match store.list_channels() {
            Ok(list) => list,
            Err(err) => {
                tracing::warn!("读取远程通道配置失败，跳过推送: {err}");
                return 0;
            }
        };

        let enabled_channels: Vec<RemoteChannelConfig> =
            channels.into_iter().filter(|c| c.enabled).collect();
        if enabled_channels.is_empty() {
            return 0;
        }

        let tasks = enabled_channels.into_iter().map(|ch| {
            let bridge = self.clone();
            let title_owned = title.to_string();
            let body_owned = body.to_string();
            async move {
                let res = bridge
                    .send_via_channel(&ch, "patrol.completed", &title_owned, &body_owned)
                    .await;
                if !res.ok {
                    tracing::warn!(
                        channel_id = %ch.id,
                        channel_name = %ch.name,
                        kind = ?ch.kind,
                        status = ?res.status_code,
                        "远程通道推送失败（不阻塞其余通道）: {}",
                        res.message
                    );
                }
                res.ok
            }
        });

        join_all(tasks)
            .await
            .into_iter()
            .filter(|ok| *ok)
            .count()
    }

    /// 执行一次 Telegram 出站长轮询（`GET /bot<token>/getUpdates?offset=...&timeout=15`）
    ///
    /// 安全约束：
    /// - 严格校验 `chat.id` 必须在 `channel.allowed_chat_ids` 白名单中；
    /// - 若白名单为空或 `chat.id` 不在白名单内，一律丢弃并记录日志，绝不交给 Personal Bot；
    /// - 通过白名单的文本消息喂给 `core.bot_chat(text, "telegram")`，并将回复通过 `sendMessage`
    ///   发回原 `chat_id`，同时广播 `events::CHANNEL_MESSAGE`。
    pub async fn poll_telegram_once(
        &self,
        core: &Arc<DaemonCore>,
        channel: &RemoteChannelConfig,
        offset: Option<i64>,
    ) -> Result<TelegramPollBatchResult, String> {
        if channel.kind != ChannelKind::Telegram {
            return Err(format!("通道 `{}` 不是 Telegram 类型", channel.id));
        }
        if !channel.enabled {
            return Ok(TelegramPollBatchResult::default());
        }

        let token = resolve_required_env(channel.token_env.as_deref(), "token_env")?;
        let base = resolve_telegram_base_url(channel.api_base_url.as_deref());
        let url = match offset {
            Some(off) => format!(
                "{base}/bot{token}/getUpdates?offset={off}&timeout={TELEGRAM_LONG_POLL_TIMEOUT_SECS}"
            ),
            None => format!("{base}/bot{token}/getUpdates?timeout={TELEGRAM_LONG_POLL_TIMEOUT_SECS}"),
        };

        let resp = self
            .http_client
            .get(&url)
            .timeout(Duration::from_secs(TELEGRAM_POLL_CLIENT_TIMEOUT_SECS))
            .send()
            .await
            .map_err(|e| format!("Telegram getUpdates 请求失败: {e}"))?;
        let status = resp.status();
        let body: Value = resp
            .json()
            .await
            .map_err(|e| format!("解析 Telegram getUpdates 响应失败 (HTTP {status}): {e}"))?;
        if !status.is_success() {
            return Err(format!("Telegram getUpdates 返回 HTTP {status}: {body}"));
        }

        let updates = parse_telegram_updates(&body)?;
        let mut batch = TelegramPollBatchResult::default();

        for upd in updates {
            let candidate_next = upd.update_id.saturating_add(1);
            batch.next_offset = Some(
                batch
                    .next_offset
                    .map_or(candidate_next, |cur| cur.max(candidate_next)),
            );

            if !is_telegram_chat_allowed(&channel.allowed_chat_ids, &upd.chat_id) {
                batch.rejected_count += 1;
                tracing::warn!(
                    channel_id = %channel.id,
                    chat_id = %upd.chat_id,
                    username = ?upd.sender_username,
                    "拒绝未在 allowed_chat_ids 白名单内的 Telegram 消息"
                );
                continue;
            }

            let Some(ref inbound_text) = upd.text else {
                continue;
            };
            let trimmed = inbound_text.trim();
            if trimmed.is_empty() {
                continue;
            }

            match core.bot_chat(trimmed, "telegram").await {
                Ok(chat_res) => {
                    let reply_text = chat_res.assistant_message.content.clone();
                    if let Err((code, err_msg)) = self
                        .send_telegram_message(&base, &token, &upd.chat_id, &reply_text)
                        .await
                    {
                        tracing::warn!(
                            channel_id = %channel.id,
                            chat_id = %upd.chat_id,
                            status = ?code,
                            "Telegram 回复 sendMessage 失败: {err_msg}"
                        );
                        continue;
                    }

                    core.registry.broadcast_event(
                        events::CHANNEL_MESSAGE,
                        &json!({
                            "channel_id": channel.id,
                            "channel_name": channel.name,
                            "kind": channel.kind,
                            "chat_id": upd.chat_id,
                            "inbound_text": trimmed,
                            "reply_text": reply_text,
                            "tool_calls_count": chat_res.tool_calls.len(),
                            "timestamp_ms": now_ms(),
                        }),
                    );
                    batch.processed_count += 1;
                }
                Err(err) => {
                    tracing::warn!(
                        channel_id = %channel.id,
                        chat_id = %upd.chat_id,
                        "Personal Bot 处理 Telegram 消息失败: {err}"
                    );
                    let err_reply = format!("Keel Personal Bot 处理请求失败: {err}");
                    let _ = self
                        .send_telegram_message(&base, &token, &upd.chat_id, &err_reply)
                        .await;
                }
            }
        }

        Ok(batch)
    }

    async fn send_via_channel(
        &self,
        channel: &RemoteChannelConfig,
        event: &str,
        title: &str,
        body: &str,
    ) -> ChannelTestResult {
        match channel.kind {
            ChannelKind::Feishu => self.send_feishu(channel, title, body).await,
            ChannelKind::GenericWebhook => self.send_generic_webhook(channel, event, title, body).await,
            ChannelKind::Telegram => self.send_telegram_to_allowed(channel, title, body).await,
        }
    }

    async fn send_feishu(
        &self,
        channel: &RemoteChannelConfig,
        title: &str,
        body: &str,
    ) -> ChannelTestResult {
        let target_url = match resolve_webhook_target_url(channel, "飞书") {
            Ok(u) => u,
            Err(msg) => {
                return ChannelTestResult {
                    channel_id: channel.id.clone(),
                    kind: channel.kind,
                    ok: false,
                    status_code: None,
                    message: msg,
                };
            }
        };

        let secret_opt = match resolve_optional_env(
            channel.signing_secret_env.as_deref(),
            "signing_secret_env",
        ) {
            Ok(s) => s,
            Err(msg) => {
                return ChannelTestResult {
                    channel_id: channel.id.clone(),
                    kind: channel.kind,
                    ok: false,
                    status_code: None,
                    message: msg,
                };
            }
        };

        let timestamp_sec = now_ms() / 1000;
        let payload = build_feishu_payload(title, body, timestamp_sec, secret_opt.as_deref());

        let resp = match self
            .http_client
            .post(&target_url)
            .timeout(Duration::from_secs(OUTBOUND_HTTP_TIMEOUT_SECS))
            .json(&payload)
            .send()
            .await
        {
            Ok(r) => r,
            Err(err) => {
                return ChannelTestResult {
                    channel_id: channel.id.clone(),
                    kind: channel.kind,
                    ok: false,
                    status_code: None,
                    message: format!("发送飞书 Webhook 请求失败: {err}"),
                };
            }
        };

        let status = resp.status().as_u16();
        let resp_text = resp.text().await.unwrap_or_default();
        let feishu_err = serde_json::from_str::<Value>(&resp_text)
            .ok()
            .and_then(|v| {
                let code = v
                    .get("code")
                    .or_else(|| v.get("StatusCode"))
                    .and_then(|c| c.as_i64())
                    .unwrap_or(0);
                if code != 0 {
                    let msg = v
                        .get("msg")
                        .or_else(|| v.get("StatusMessage"))
                        .and_then(|m| m.as_str())
                        .unwrap_or("飞书返回非零错误码");
                    Some(format!("code={code}: {msg}"))
                } else {
                    None
                }
            });

        let ok = (200..300).contains(&status) && feishu_err.is_none();
        let message = if ok {
            "飞书 Webhook 推送成功".to_string()
        } else if let Some(err_detail) = feishu_err {
            format!("飞书 Webhook 返回失败 ({err_detail})")
        } else {
            format!("飞书 Webhook 返回 HTTP {status}: {resp_text}")
        };

        ChannelTestResult {
            channel_id: channel.id.clone(),
            kind: channel.kind,
            ok,
            status_code: Some(status),
            message,
        }
    }

    async fn send_generic_webhook(
        &self,
        channel: &RemoteChannelConfig,
        event: &str,
        title: &str,
        body: &str,
    ) -> ChannelTestResult {
        let target_url = match resolve_webhook_target_url(channel, "通用 Webhook") {
            Ok(u) => u,
            Err(msg) => {
                return ChannelTestResult {
                    channel_id: channel.id.clone(),
                    kind: channel.kind,
                    ok: false,
                    status_code: None,
                    message: msg,
                };
            }
        };

        let secret_opt = match resolve_optional_env(
            channel.signing_secret_env.as_deref(),
            "signing_secret_env",
        ) {
            Ok(s) => s,
            Err(msg) => {
                return ChannelTestResult {
                    channel_id: channel.id.clone(),
                    kind: channel.kind,
                    ok: false,
                    status_code: None,
                    message: msg,
                };
            }
        };

        let payload = build_generic_webhook_payload(event, title, body, now_ms());
        let body_bytes = match serde_json::to_vec(&payload) {
            Ok(b) => b,
            Err(err) => {
                return ChannelTestResult {
                    channel_id: channel.id.clone(),
                    kind: channel.kind,
                    ok: false,
                    status_code: None,
                    message: format!("序列化 Webhook JSON 失败: {err}"),
                };
            }
        };

        let mut req = self
            .http_client
            .post(&target_url)
            .timeout(Duration::from_secs(OUTBOUND_HTTP_TIMEOUT_SECS))
            .header("Content-Type", "application/json")
            .body(body_bytes.clone());

        if let Some(ref secret) = secret_opt {
            let sig = compute_generic_webhook_signature(secret, &body_bytes);
            req = req.header("X-Keel-Signature", sig);
        }

        let resp = match req.send().await {
            Ok(r) => r,
            Err(err) => {
                return ChannelTestResult {
                    channel_id: channel.id.clone(),
                    kind: channel.kind,
                    ok: false,
                    status_code: None,
                    message: format!("发送通用 Webhook 请求失败: {err}"),
                };
            }
        };

        let status = resp.status().as_u16();
        let resp_text = resp.text().await.unwrap_or_default();
        let ok = (200..300).contains(&status);
        let message = if ok {
            "通用 Webhook 推送成功".to_string()
        } else {
            format!("通用 Webhook 返回 HTTP {status}: {resp_text}")
        };

        ChannelTestResult {
            channel_id: channel.id.clone(),
            kind: channel.kind,
            ok,
            status_code: Some(status),
            message,
        }
    }

    async fn send_telegram_to_allowed(
        &self,
        channel: &RemoteChannelConfig,
        title: &str,
        body: &str,
    ) -> ChannelTestResult {
        let token = match resolve_required_env(channel.token_env.as_deref(), "token_env") {
            Ok(t) => t,
            Err(msg) => {
                return ChannelTestResult {
                    channel_id: channel.id.clone(),
                    kind: channel.kind,
                    ok: false,
                    status_code: None,
                    message: msg,
                };
            }
        };

        let allowed: Vec<String> = channel
            .allowed_chat_ids
            .iter()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned)
            .collect();
        if allowed.is_empty() {
            return ChannelTestResult {
                channel_id: channel.id.clone(),
                kind: channel.kind,
                ok: false,
                status_code: None,
                message: "Telegram allowed_chat_ids 白名单为空，拒绝向外部会话发送消息"
                    .to_string(),
            };
        }

        let base = resolve_telegram_base_url(channel.api_base_url.as_deref());
        let text = if title.trim().is_empty() {
            body.to_string()
        } else {
            format!("{title}\n\n{body}")
        };

        let mut last_status: Option<u16> = None;
        let mut success_count = 0usize;
        let mut errors = Vec::new();

        for chat_id in &allowed {
            match self
                .send_telegram_message(&base, &token, chat_id, &text)
                .await
            {
                Ok(code) => {
                    last_status = Some(code);
                    success_count += 1;
                }
                Err((code, err_msg)) => {
                    if code.is_some() {
                        last_status = code;
                    }
                    errors.push(format!("chat_id={chat_id}: {err_msg}"));
                }
            }
        }

        let ok = errors.is_empty() && success_count == allowed.len();
        let message = if ok {
            format!("Telegram sendMessage 已送达 {success_count} 个白名单会话")
        } else {
            format!("Telegram 发送部分或全部失败: {}", errors.join("; "))
        };

        ChannelTestResult {
            channel_id: channel.id.clone(),
            kind: channel.kind,
            ok,
            status_code: last_status,
            message,
        }
    }

    async fn send_telegram_message(
        &self,
        base_url: &str,
        token: &str,
        chat_id: &str,
        text: &str,
    ) -> Result<u16, (Option<u16>, String)> {
        let url = format!("{base_url}/bot{token}/sendMessage");
        let payload = json!({
            "chat_id": chat_id,
            "text": text,
        });
        let resp = self
            .http_client
            .post(&url)
            .timeout(Duration::from_secs(OUTBOUND_HTTP_TIMEOUT_SECS))
            .json(&payload)
            .send()
            .await
            .map_err(|e| (None, format!("HTTP 请求失败: {e}")))?;

        let status = resp.status().as_u16();
        let resp_text = resp.text().await.unwrap_or_default();
        if !(200..300).contains(&status) {
            return Err((Some(status), format!("HTTP {status}: {resp_text}")));
        }
        if let Ok(v) = serde_json::from_str::<Value>(&resp_text) {
            if v.get("ok").and_then(|b| b.as_bool()) == Some(false) {
                let desc = v
                    .get("description")
                    .and_then(|d| d.as_str())
                    .unwrap_or("Telegram ok=false");
                return Err((Some(status), desc.to_string()));
            }
        }
        Ok(status)
    }
}

// ==================== 校验、构造与加密签名纯函数 ====================

/// 校验并规范化远程通道配置（严禁将明文密钥或 URL 写入 `*_env` 环境变量名字段）
pub fn validate_and_normalize_channel(cfg: &mut RemoteChannelConfig) -> Result<(), String> {
    cfg.id = cfg.id.trim().to_string();
    if cfg.id.is_empty() {
        cfg.id = format!("chan-{}", Uuid::new_v4());
    }

    cfg.name = cfg.name.trim().to_string();
    if cfg.name.is_empty() {
        return Err("通道名称不能为空".to_string());
    }

    cfg.api_base_url = cfg
        .api_base_url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);
    if let Some(ref url) = cfg.api_base_url {
        let lower = url.to_ascii_lowercase();
        if !lower.starts_with("http://") && !lower.starts_with("https://") {
            return Err(format!(
                "api_base_url 必须以 http:// 或 https:// 开头，实际收到: {url}"
            ));
        }
    }

    cfg.token_env = normalize_env_field(cfg.token_env.as_deref(), "token_env")?;
    cfg.webhook_url_env = normalize_env_field(cfg.webhook_url_env.as_deref(), "webhook_url_env")?;
    cfg.signing_secret_env =
        normalize_env_field(cfg.signing_secret_env.as_deref(), "signing_secret_env")?;

    // 去重并清洗 allowed_chat_ids
    let mut seen = BTreeSet::new();
    let mut cleaned_ids = Vec::new();
    for raw in &cfg.allowed_chat_ids {
        let trimmed = raw.trim();
        if !trimmed.is_empty() && seen.insert(trimmed.to_string()) {
            cleaned_ids.push(trimmed.to_string());
        }
    }
    cfg.allowed_chat_ids = cleaned_ids;

    if cfg.kind != ChannelKind::Telegram {
        cfg.poll_inbound = false;
    }

    Ok(())
}

fn normalize_env_field(raw: Option<&str>, field_name: &str) -> Result<Option<String>, String> {
    let Some(trimmed) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    if !is_valid_env_var_name(trimmed) {
        return Err(format!(
            "{field_name} 只能填写环境变量名（字母或下划线开头，仅含字母/数字/下划线），严禁直接填入明文密钥或 URL: {trimmed}"
        ));
    }
    Ok(Some(trimmed.to_string()))
}

/// 判断字符串是否为合法环境变量名（拦截明文密钥、Token 或 URL 误填）
pub fn is_valid_env_var_name(name: &str) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == '_') {
        return false;
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn resolve_required_env(env_name_opt: Option<&str>, field_name: &str) -> Result<String, String> {
    resolve_optional_env(env_name_opt, field_name)?
        .ok_or_else(|| format!("通道缺少 `{field_name}` 配置"))
}

fn resolve_optional_env(
    env_name_opt: Option<&str>,
    field_name: &str,
) -> Result<Option<String>, String> {
    let Some(env_name) = env_name_opt.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    let val = std::env::var(env_name)
        .map_err(|_| format!("环境变量 `{env_name}` ({field_name}) 未设置"))?;
    let trimmed = val.trim();
    if trimmed.is_empty() {
        return Err(format!("环境变量 `{env_name}` ({field_name}) 不能为空"));
    }
    Ok(Some(trimmed.to_string()))
}

fn resolve_webhook_target_url(
    channel: &RemoteChannelConfig,
    kind_label: &str,
) -> Result<String, String> {
    if let Some(url) = resolve_optional_env(channel.webhook_url_env.as_deref(), "webhook_url_env")?
    {
        return Ok(url);
    }
    if let Some(base) = channel
        .api_base_url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return Ok(base.to_string());
    }
    Err(format!(
        "{kind_label}通道 `{}` 缺少 webhook_url_env 或 api_base_url 配置",
        channel.name
    ))
}

fn resolve_telegram_base_url(api_base_url: Option<&str>) -> String {
    api_base_url
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("https://api.telegram.org")
        .trim_end_matches('/')
        .to_string()
}

/// 严格校验 Telegram `chat.id` 是否位于 `allowed_chat_ids` 白名单中（白名单为空时拒绝所有人）
pub fn is_telegram_chat_allowed(allowed_chat_ids: &[String], chat_id: &str) -> bool {
    let candidate = chat_id.trim();
    if candidate.is_empty() {
        return false;
    }
    allowed_chat_ids
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .any(|allowed| allowed == candidate)
}

/// 计算飞书/Lark 自定义机器人标准签名：`Base64(HMAC-SHA256(key = "{timestamp_sec}\n{secret}", msg = ""))`
pub fn compute_feishu_sign(timestamp_sec: i64, secret: &str) -> String {
    let key = format!("{timestamp_sec}\n{secret}");
    let mac = hmac_sha256(key.as_bytes(), b"");
    base64_encode(&mac)
}

/// 计算通用 JSON Webhook 的 `X-Keel-Signature` 头部签名（`sha256=<hex>`）
pub fn compute_generic_webhook_signature(secret: &str, body: &[u8]) -> String {
    let mac = hmac_sha256(secret.as_bytes(), body);
    format!("sha256={}", hex_encode(&mac))
}

/// 构造飞书/Lark 自定义机器人 JSON 请求载荷（存在签名密钥时附带 `timestamp` 与 `sign`）
pub fn build_feishu_payload(
    title: &str,
    body: &str,
    timestamp_sec: i64,
    secret: Option<&str>,
) -> Value {
    let text = if title.trim().is_empty() {
        body.to_string()
    } else {
        format!("{title}\n\n{body}")
    };

    let mut payload = json!({
        "msg_type": "text",
        "content": {
            "text": text
        }
    });

    if let Some(sec) = secret.map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(obj) = payload.as_object_mut() {
            obj.insert("timestamp".to_string(), json!(timestamp_sec.to_string()));
            obj.insert(
                "sign".to_string(),
                json!(compute_feishu_sign(timestamp_sec, sec)),
            );
        }
    }

    payload
}

/// 构造通用 JSON Webhook 标准载荷：`{ "event", "title", "body", "timestamp_ms" }`
pub fn build_generic_webhook_payload(
    event: &str,
    title: &str,
    body: &str,
    timestamp_ms: i64,
) -> Value {
    json!({
        "event": event,
        "title": title,
        "body": body,
        "timestamp_ms": timestamp_ms,
    })
}

/// 解析 Telegram `getUpdates` API 返回的 JSON 更新列表
pub fn parse_telegram_updates(body: &Value) -> Result<Vec<TelegramInboundUpdate>, String> {
    if body.get("ok").and_then(|v| v.as_bool()) == Some(false) {
        let desc = body
            .get("description")
            .and_then(|v| v.as_str())
            .unwrap_or("Telegram API 返回 ok=false");
        return Err(desc.to_string());
    }

    let Some(arr) = body.get("result").and_then(|v| v.as_array()) else {
        return Err(format!("Telegram getUpdates 响应缺少 result 数组: {body}"));
    };

    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let Some(update_id) = item.get("update_id").and_then(|v| v.as_i64()) else {
            continue;
        };
        let Some(msg) = item.get("message") else {
            continue;
        };
        let Some(chat_val) = msg.pointer("/chat/id") else {
            continue;
        };
        let chat_id = match chat_val {
            Value::Number(n) => n.to_string(),
            Value::String(s) => s.trim().to_string(),
            _ => continue,
        };
        if chat_id.is_empty() {
            continue;
        }
        let text = msg
            .get("text")
            .and_then(|v| v.as_str())
            .map(ToOwned::to_owned);
        let sender_username = msg
            .pointer("/from/username")
            .and_then(|v| v.as_str())
            .map(ToOwned::to_owned);

        out.push(TelegramInboundUpdate {
            update_id,
            chat_id,
            text,
            sender_username,
        });
    }

    Ok(out)
}

// ==================== 紧凑纯 Rust SHA-256 / HMAC-SHA256 / Base64 / Hex 实现 ====================

/// FIPS 180-4 标准 SHA-256 常量表
const SHA256_K: [u32; 64] = [
    0x428a_2f98, 0x7137_4491, 0xb5c0_fbcf, 0xe9b5_dba5, 0x3956_c25b, 0x59f1_11f1, 0x923f_82a4,
    0xab1c_5ed5, 0xd807_aa98, 0x1283_5b01, 0x2431_85be, 0x550c_7dc3, 0x72be_5d74, 0x80de_b1fe,
    0x9bdc_06a7, 0xc19b_f174, 0xe49b_69c1, 0xefbe_4786, 0x0fc1_9dc6, 0x240c_a1cc, 0x2de9_2c6f,
    0x4a74_84aa, 0x5cb0_a9dc, 0x76f9_88da, 0x983e_5152, 0xa831_c66d, 0xb003_27c8, 0xbf59_7fc7,
    0xc6e0_0bf3, 0xd5a7_9147, 0x06ca_6351, 0x1429_2967, 0x27b7_0a85, 0x2e1b_2138, 0x4d2c_6dfc,
    0x5338_0d13, 0x650a_7354, 0x766a_0abb, 0x81c2_c92e, 0x9272_2c85, 0xa2bf_e8a1, 0xa81a_664b,
    0xc24b_8b70, 0xc76c_51a3, 0xd192_e819, 0xd699_0624, 0xf40e_3585, 0x106a_a070, 0x19a4_c116,
    0x1e37_6c08, 0x2748_774c, 0x34b0_bcb5, 0x391c_0cb3, 0x4ed8_aa4a, 0x5b9c_ca4f, 0x682e_6ff3,
    0x748f_82ee, 0x78a5_636f, 0x84c8_7814, 0x8cc7_0208, 0x90be_fffa, 0xa450_6ceb, 0xbef9_a3f7,
    0xc671_78f2,
];

/// 计算任意字节切片的标准 SHA-256 摘要
pub fn sha256(data: &[u8]) -> [u8; 32] {
    let mut state: [u32; 8] = [
        0x6a09_e667,
        0xbb67_ae85,
        0x3c6e_f372,
        0xa54f_f53a,
        0x510e_527f,
        0x9b05_688c,
        0x1f83_d9ab,
        0x5be0_cd19,
    ];

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut padded = Vec::with_capacity(data.len() + 72);
    padded.extend_from_slice(data);
    padded.push(0x80);
    while (padded.len() + 8) % 64 != 0 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    for block in padded.chunks_exact(64) {
        let mut w = [0u32; 64];
        for (i, chunk) in block.chunks_exact(4).enumerate() {
            w[i] = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = state;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(SHA256_K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        state[0] = state[0].wrapping_add(a);
        state[1] = state[1].wrapping_add(b);
        state[2] = state[2].wrapping_add(c);
        state[3] = state[3].wrapping_add(d);
        state[4] = state[4].wrapping_add(e);
        state[5] = state[5].wrapping_add(f);
        state[6] = state[6].wrapping_add(g);
        state[7] = state[7].wrapping_add(h);
    }

    let mut digest = [0u8; 32];
    for (i, word) in state.iter().enumerate() {
        digest[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    digest
}

/// 计算 RFC 2104 标准 HMAC-SHA256 消息认证码
pub fn hmac_sha256(key: &[u8], data: &[u8]) -> [u8; 32] {
    const BLOCK_SIZE: usize = 64;
    let mut k0 = [0u8; BLOCK_SIZE];
    if key.len() > BLOCK_SIZE {
        let hashed = sha256(key);
        k0[..32].copy_from_slice(&hashed);
    } else {
        k0[..key.len()].copy_from_slice(key);
    }

    let mut inner_buf = Vec::with_capacity(BLOCK_SIZE + data.len());
    for byte in k0 {
        inner_buf.push(byte ^ 0x36);
    }
    inner_buf.extend_from_slice(data);
    let inner_hash = sha256(&inner_buf);

    let mut outer_buf = [0u8; BLOCK_SIZE + 32];
    for (i, byte) in k0.iter().enumerate() {
        outer_buf[i] = byte ^ 0x5c;
    }
    outer_buf[BLOCK_SIZE..].copy_from_slice(&inner_hash);
    sha256(&outer_buf)
}

/// 标准 Base64 编码
pub fn base64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0];
        let b1 = chunk.get(1).copied().unwrap_or(0);
        let b2 = chunk.get(2).copied().unwrap_or(0);
        out.push(TABLE[(b0 >> 2) as usize] as char);
        out.push(TABLE[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[(((b1 & 0x0f) << 2) | (b2 >> 6)) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(b2 & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

/// 小写十六进制编码
pub fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_sha256_and_rfc4231_hmac_vectors() {
        // FIPS 180-4 SHA-256("abc") 标准向量
        assert_eq!(
            hex_encode(&sha256(b"abc")),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );

        // RFC 4231 Test Case 1
        assert_eq!(
            hex_encode(&hmac_sha256(&[0x0b; 20], b"Hi There")),
            "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7"
        );

        // RFC 4231 Test Case 2
        assert_eq!(
            hex_encode(&hmac_sha256(b"Jefe", b"what do ya want for nothing?")),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );

        // RFC 4231 Test Case 3
        assert_eq!(
            hex_encode(&hmac_sha256(&[0xaa; 20], &[0xdd; 50])),
            "773ea91e36800e46854db8ebd09181a72959098b3ef8c122d9635514ced565fe"
        );

        // RFC 4231 Test Case 6（超过 64 字节块大小密钥）
        assert_eq!(
            hex_encode(&hmac_sha256(
                &[0xaa; 131],
                b"Test Using Larger Than Block-Size Key - Hash Key First"
            )),
            "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54"
        );
    }

    #[test]
    fn test_feishu_sign_and_payload() {
        // 校验飞书标准签名：Base64(HMAC-SHA256(key = "{ts}\n{secret}", msg = ""))
        let ts = 1_599_360_473;
        let secret = "demo";
        let sign = compute_feishu_sign(ts, secret);
        assert_eq!(sign, "l1N0gAcBjdwBvGm1xMjOF0XSyaLRpR7tuO5dHfhAYc8=");

        // 带密钥构造载荷应包含 timestamp、sign、msg_type 与 content.text
        let signed_payload = build_feishu_payload("巡逻简报", "一切正常", ts, Some(secret));
        assert_eq!(signed_payload["timestamp"], "1599360473");
        assert_eq!(
            signed_payload["sign"],
            "l1N0gAcBjdwBvGm1xMjOF0XSyaLRpR7tuO5dHfhAYc8="
        );
        assert_eq!(signed_payload["msg_type"], "text");
        assert_eq!(signed_payload["content"]["text"], "巡逻简报\n\n一切正常");

        // 无密钥时不附加 timestamp 与 sign
        let unsigned_payload = build_feishu_payload("巡逻简报", "无签名", ts, None);
        assert!(unsigned_payload.get("timestamp").is_none());
        assert!(unsigned_payload.get("sign").is_none());
    }

    #[test]
    fn test_generic_webhook_payload_and_signature() {
        let payload = build_generic_webhook_payload(
            "patrol.completed",
            "定时巡逻完成",
            "0 冲突",
            1_767_225_900_000,
        );
        assert_eq!(payload["event"], "patrol.completed");
        assert_eq!(payload["title"], "定时巡逻完成");
        assert_eq!(payload["body"], "0 冲突");
        assert_eq!(payload["timestamp_ms"], 1_767_225_900_000_i64);

        let body_bytes = serde_json::to_vec(&payload).unwrap();
        let sig = compute_generic_webhook_signature("my-secret", &body_bytes);
        assert!(sig.starts_with("sha256="));
        assert_eq!(sig.len(), "sha256=".len() + 64);
    }

    #[test]
    fn test_telegram_strict_allowed_chat_ids_whitelist() {
        // 1. 空白名单必须拒绝一切外部 chat_id（防未授权控机）
        let empty: Vec<String> = Vec::new();
        assert!(!is_telegram_chat_allowed(&empty, "10001"));
        assert!(!is_telegram_chat_allowed(&empty, "0"));
        assert!(!is_telegram_chat_allowed(&["   ".to_string(), "".to_string()], "10001"));

        // 2. 仅允许精确匹配的白名单 chat_id
        let allowed = vec!["10001".to_string(), "-100200300".to_string()];
        assert!(is_telegram_chat_allowed(&allowed, "10001"));
        assert!(is_telegram_chat_allowed(&allowed, " 10001 "));
        assert!(is_telegram_chat_allowed(&allowed, "-100200300"));
        assert!(!is_telegram_chat_allowed(&allowed, "99999"));
        assert!(!is_telegram_chat_allowed(&allowed, "100010"));
        assert!(!is_telegram_chat_allowed(&allowed, ""));
    }

    #[test]
    fn test_parse_telegram_updates_json() {
        let raw = json!({
            "ok": true,
            "result": [
                {
                    "update_id": 501,
                    "message": {
                        "message_id": 11,
                        "from": { "id": 10001, "username": "alice" },
                        "chat": { "id": 10001, "type": "private" },
                        "text": "汇报当前内存与费用"
                    }
                },
                {
                    "update_id": 502,
                    "message": {
                        "message_id": 12,
                        "chat": { "id": "-100999888", "type": "supergroup" },
                        "text": "扫描冲突"
                    }
                },
                {
                    "update_id": 503,
                    "message": {
                        "message_id": 13,
                        "chat": { "id": 99999, "type": "private" }
                    }
                }
            ]
        });

        let updates = parse_telegram_updates(&raw).expect("解析 getUpdates 失败");
        assert_eq!(updates.len(), 3);
        assert_eq!(updates[0].update_id, 501);
        assert_eq!(updates[0].chat_id, "10001");
        assert_eq!(updates[0].text.as_deref(), Some("汇报当前内存与费用"));
        assert_eq!(updates[0].sender_username.as_deref(), Some("alice"));

        assert_eq!(updates[1].update_id, 502);
        assert_eq!(updates[1].chat_id, "-100999888");
        assert_eq!(updates[1].text.as_deref(), Some("扫描冲突"));

        assert_eq!(updates[2].update_id, 503);
        assert_eq!(updates[2].chat_id, "99999");
        assert_eq!(updates[2].text, None);

        // ok=false 时返回错误
        let err_raw = json!({ "ok": false, "description": "Unauthorized" });
        assert!(parse_telegram_updates(&err_raw).is_err());
    }

    #[test]
    fn test_validate_channel_rejects_plaintext_credentials() {
        // token_env 填入明文 Telegram Bot Token（含冒号/短横线）必须被拒绝
        let mut bad_token = RemoteChannelConfig {
            id: String::new(),
            name: "TG".to_string(),
            kind: ChannelKind::Telegram,
            enabled: true,
            api_base_url: None,
            token_env: Some("123456:ABC-DEF1234ghIkl".to_string()),
            webhook_url_env: None,
            signing_secret_env: None,
            allowed_chat_ids: vec!["10001".to_string()],
            poll_inbound: true,
            created_at: 0,
        };
        assert!(validate_and_normalize_channel(&mut bad_token).is_err());

        // webhook_url_env 填入明文 URL 必须被拒绝
        let mut bad_webhook = RemoteChannelConfig {
            id: String::new(),
            name: "Feishu".to_string(),
            kind: ChannelKind::Feishu,
            enabled: true,
            api_base_url: None,
            token_env: None,
            webhook_url_env: Some("https://open.feishu.cn/open-apis/bot/v2/hook/secret".to_string()),
            signing_secret_env: None,
            allowed_chat_ids: Vec::new(),
            poll_inbound: false,
            created_at: 0,
        };
        assert!(validate_and_normalize_channel(&mut bad_webhook).is_err());

        // 合法配置规范化：去重 allowed_chat_ids、生成 chan- 前缀 ID、非 Telegram 强制关闭 poll_inbound
        let mut valid_feishu = RemoteChannelConfig {
            id: String::new(),
            name: " 飞书群 ".to_string(),
            kind: ChannelKind::Feishu,
            enabled: true,
            api_base_url: Some("https://open.feishu.cn/hook".to_string()),
            token_env: None,
            webhook_url_env: Some("FEISHU_WEBHOOK_URL".to_string()),
            signing_secret_env: Some("FEISHU_SIGN_SECRET".to_string()),
            allowed_chat_ids: vec!["a".to_string(), " a ".to_string()],
            poll_inbound: true,
            created_at: 1000,
        };
        validate_and_normalize_channel(&mut valid_feishu).expect("合法配置应当通过");
        assert!(valid_feishu.id.starts_with("chan-"));
        assert_eq!(valid_feishu.name, "飞书群");
        assert_eq!(valid_feishu.allowed_chat_ids, vec!["a"]);
        assert!(!valid_feishu.poll_inbound);
    }
}
