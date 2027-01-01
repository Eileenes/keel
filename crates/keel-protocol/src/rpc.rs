//! JSON-RPC 2.0 基础信令结构、方法名常量与服务端 Push 事件常量

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// JSON-RPC 2.0 协议版本固定字符串
pub const JSONRPC_VERSION: &str = "2.0";

/// JSON-RPC 2.0 标准及 Keel 扩展错误码常量
pub mod error_codes {
    /// 非法 JSON 文本
    pub const PARSE_ERROR: i32 = -32700;
    /// 请求对象结构不符合 JSON-RPC 2.0 规范
    pub const INVALID_REQUEST: i32 = -32600;
    /// 未找到指定的 RPC 方法
    pub const METHOD_NOT_FOUND: i32 = -32601;
    /// 方法参数无效
    pub const INVALID_PARAMS: i32 = -32602;
    /// 守护进程内部错误
    pub const INTERNAL_ERROR: i32 = -32603;
}

/// Keel JSON-RPC 2.0 全部方法名常量
pub mod methods {
    // 守护进程探活、元信息与可用 Agent 探测
    pub const DAEMON_PING: &str = "daemon.ping";
    pub const DAEMON_INFO: &str = "daemon.info";
    pub const DAEMON_AVAILABLE_AGENTS: &str = "daemon.available_agents";

    // 仓库注册管理
    pub const REPO_ADD: &str = "repo.add";
    pub const REPO_LIST: &str = "repo.list";
    pub const REPO_REMOVE: &str = "repo.remove";

    // Worktree 隔离工作区管理
    pub const WORKTREE_LIST: &str = "worktree.list";
    pub const WORKTREE_CREATE: &str = "worktree.create";
    pub const WORKTREE_ARCHIVE: &str = "worktree.archive";
    pub const WORKTREE_CONFLICT_RADAR: &str = "worktree.conflict_radar";
    pub const WORKTREE_SYNC_BASE: &str = "worktree.sync_base";

    // Agent 会话生命周期、PTY 流挂载与 Steering Queue 排队指令
    pub const SESSION_SPAWN: &str = "session.spawn";
    pub const SESSION_ATTACH: &str = "session.attach";
    pub const SESSION_DETACH: &str = "session.detach";
    pub const SESSION_SUSPEND: &str = "session.suspend";
    pub const SESSION_RESUME: &str = "session.resume";
    pub const SESSION_QUEUE_PROMPT: &str = "session.queue_prompt";
    pub const SESSION_LIST_QUEUE: &str = "session.list_queue";
    pub const SESSION_REMOVE_QUEUED_PROMPT: &str = "session.remove_queued_prompt";
    pub const SESSION_PROMOTE_QUEUED_PROMPT: &str = "session.promote_queued_prompt";
    pub const SESSION_CLEAR_QUEUE: &str = "session.clear_queue";

    // Git 操作与差异查看
    pub const GIT_STATUS: &str = "git.status";
    pub const GIT_DIFF: &str = "git.diff";
    pub const GIT_LOG: &str = "git.log";
    pub const GIT_COMMIT: &str = "git.commit";
    pub const GIT_MERGE_TO_BASE: &str = "git.merge_to_base";
    pub const GIT_PUSH: &str = "git.push";
    pub const GIT_CREATE_PR: &str = "git.create_pr";
    pub const GIT_PR_CHECKS: &str = "git.pr_checks";
    pub const GIT_FEED_CI_TO_AGENT: &str = "git.feed_ci_to_agent";

    // 行内代码审阅批注与一键派发修复
    pub const REVIEW_ADD_ANNOTATION: &str = "review.add_annotation";
    pub const REVIEW_LIST: &str = "review.list";
    pub const REVIEW_UPDATE: &str = "review.update";
    pub const REVIEW_DELETE: &str = "review.delete";
    pub const REVIEW_DISPATCH_TO_AGENT: &str = "review.dispatch_to_agent";

    // 多模型赛马对比与验收门禁
    pub const COMPARE_CREATE_RACE: &str = "compare.create_race";
    pub const COMPARE_STATUS: &str = "compare.status";
    pub const COMPARE_RUN_VERIFY: &str = "compare.run_verify";
    pub const COMPARE_PICK_WINNER: &str = "compare.pick_winner";

    // Agent 权限审批响应
    pub const PERMISSION_RESPOND: &str = "permission.respond";

    // 全局内存与重复 MCP 检测汇总
    pub const MEMORY_SUMMARY: &str = "memory.summary";

    // 真实 Token 与 USD 成本实时汇总账单
    pub const COST_SUMMARY: &str = "cost.summary";

    // 扩展（如共享 MCP 或辅助插件）状态与开关
    pub const EXTENSION_STATUS: &str = "extension.status";
    pub const EXTENSION_TOGGLE: &str = "extension.toggle";

    // Chrome Design Mode 上下文回传
    pub const DESIGN_SEND_CONTEXT: &str = "design.send_context";

    // 零污染 Agent 轮次快照（Checkpoint / Time-Travel）
    pub const CHECKPOINT_CREATE: &str = "checkpoint.create";
    pub const CHECKPOINT_LIST: &str = "checkpoint.list";
    pub const CHECKPOINT_DIFF: &str = "checkpoint.diff";
    pub const CHECKPOINT_RESTORE: &str = "checkpoint.restore";
    pub const CHECKPOINT_DELETE: &str = "checkpoint.delete";

    // Personal Bot 持久身份、分层记忆与总控大脑协调
    pub const BOT_CHAT: &str = "bot.chat";
    pub const BOT_HISTORY: &str = "bot.history";
    pub const BOT_CLEAR_HISTORY: &str = "bot.clear_history";
    pub const BOT_GET_MEMORY: &str = "bot.get_memory";
    pub const BOT_UPDATE_MEMORY: &str = "bot.update_memory";
    pub const BOT_GET_CONFIG: &str = "bot.get_config";
    pub const BOT_SET_CONFIG: &str = "bot.set_config";

    // Personal Bot 定时巡逻引擎与零端口远程消息通道
    pub const BOT_PATROL_CREATE: &str = "bot.patrol_create";
    pub const BOT_PATROL_LIST: &str = "bot.patrol_list";
    pub const BOT_PATROL_TOGGLE: &str = "bot.patrol_toggle";
    pub const BOT_PATROL_RUN_NOW: &str = "bot.patrol_run_now";
    pub const BOT_PATROL_DELETE: &str = "bot.patrol_delete";
    pub const CHANNEL_UPSERT: &str = "channel.upsert";
    pub const CHANNEL_LIST: &str = "channel.list";
    pub const CHANNEL_DELETE: &str = "channel.delete";
    pub const CHANNEL_TEST: &str = "channel.test";

    // KeelDive 桌面执行臂双向 UDS 代理
    pub const DIVE_REGISTER_EXECUTOR: &str = "dive.register_executor";
    pub const DIVE_STATUS: &str = "dive.status";
    pub const DIVE_OBSERVE: &str = "dive.observe";
    pub const DIVE_EXECUTE: &str = "dive.execute";
    pub const DIVE_ABORT: &str = "dive.abort";
    pub const DIVE_REPORT_RESULT: &str = "dive.report_result";
    pub const DIVE_AUDIT_LOG: &str = "dive.audit_log";
}

/// Keel 服务端主动向客户端推送的事件通知常量
pub mod events {
    /// Agent 会话状态变更推送
    pub const AGENT_STATE: &str = "event.agent_state";
    /// 单个会话/Worktree 进程树与 RSS 指标采样推送
    pub const PROCESS_METRICS: &str = "event.process_metrics";
    /// 全局内存汇总与重复 MCP 告警推送
    pub const GLOBAL_MEMORY: &str = "event.global_memory";
    /// Worktree 文件或 Git 状态变更推送
    pub const GIT_CHANGED: &str = "event.git_changed";
    /// Agent 发起工具调用权限审批请求推送
    pub const PERMISSION_REQUESTED: &str = "event.permission_requested";
    /// 客户端重连时推送 PTY 环形缓冲区重同步快照
    pub const PTY_RESYNC: &str = "event.pty_resync";
    /// 赛马对比实时进度与验收结果推送
    pub const RACE_UPDATED: &str = "event.race_updated";
    /// 会话 Steering Queue 排队指令变更推送
    pub const QUEUE_UPDATED: &str = "event.queue_updated";
    /// 轮次快照创建完成推送
    pub const CHECKPOINT_CREATED: &str = "event.checkpoint_created";
    /// 会话 Token 用量或 USD 费用更新推送
    pub const COST_UPDATED: &str = "event.cost_updated";
    /// Chrome Design Mode 选中元素上下文回传通知
    pub const DESIGN_CONTEXT_RECEIVED: &str = "event.design_context_received";
    /// Personal Bot 新增对话消息推送
    pub const BOT_MESSAGE: &str = "event.bot_message";
    /// Personal Bot 定时巡逻执行完成推送
    pub const PATROL_COMPLETED: &str = "event.patrol_completed";
    /// 零端口远程通道入站与回复交互推送
    pub const CHANNEL_MESSAGE: &str = "event.channel_message";
    /// 守护进程向已注册 macOS KeelDive 执行端派发桌面指令推送
    pub const DIVE_COMMAND: &str = "event.dive_command";
    /// macOS KeelDive 执行端在线状态或权限变更广播推送
    pub const DIVE_STATUS_UPDATED: &str = "event.dive_status_updated";
}

/// JSON-RPC 2.0 请求/响应关联 ID（支持整数或字符串）
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(untagged)]
pub enum RpcId {
    /// 整数类型 ID
    Number(i64),
    /// 字符串类型 ID
    String(String),
}

/// JSON-RPC 2.0 请求体
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RpcRequest {
    /// 固定为 `"2.0"`
    pub jsonrpc: String,
    /// 请求唯一 ID
    pub id: RpcId,
    /// 调用方法名称
    pub method: String,
    /// 可选结构化参数
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub params: Option<Value>,
}

impl RpcRequest {
    /// 构造标准 JSON-RPC 2.0 请求
    pub fn new(id: RpcId, method: impl Into<String>, params: Option<Value>) -> Self {
        Self {
            jsonrpc: JSONRPC_VERSION.to_string(),
            id,
            method: method.into(),
            params,
        }
    }
}

/// JSON-RPC 2.0 错误详情对象
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RpcError {
    /// 错误码
    pub code: i32,
    /// 简短错误描述
    pub message: String,
    /// 可选附加诊断信息
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

impl RpcError {
    /// 构造错误对象
    pub fn new(code: i32, message: impl Into<String>, data: Option<Value>) -> Self {
        Self {
            code,
            message: message.into(),
            data,
        }
    }
}

/// JSON-RPC 2.0 响应体（`result` 与 `error` 互斥）
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RpcResponse {
    /// 固定为 `"2.0"`
    pub jsonrpc: String,
    /// 对应的请求 ID（解析失败无法识别 ID 时可为 `None`）
    pub id: Option<RpcId>,
    /// 成功返回结果
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    /// 失败错误信息
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<RpcError>,
}

impl RpcResponse {
    /// 构造成功响应
    pub fn ok(id: RpcId, result: Value) -> Self {
        Self {
            jsonrpc: JSONRPC_VERSION.to_string(),
            id: Some(id),
            result: Some(result),
            error: None,
        }
    }

    /// 构造失败响应
    pub fn err(id: Option<RpcId>, error: RpcError) -> Self {
        Self {
            jsonrpc: JSONRPC_VERSION.to_string(),
            id,
            result: None,
            error: Some(error),
        }
    }
}

/// JSON-RPC 2.0 单向推送通知（无 `id` 字段）
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RpcNotification {
    /// 固定为 `"2.0"`
    pub jsonrpc: String,
    /// 通知事件名称（通常为 `events::*`）
    pub method: String,
    /// 可选事件载荷
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub params: Option<Value>,
}

impl RpcNotification {
    /// 构造单向通知消息
    pub fn new(method: impl Into<String>, params: Option<Value>) -> Self {
        Self {
            jsonrpc: JSONRPC_VERSION.to_string(),
            method: method.into(),
            params,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_rpc_request_response_notification_roundtrip() {
        let req = RpcRequest::new(
            RpcId::String("req-1".to_string()),
            methods::WORKTREE_CREATE,
            Some(serde_json::json!({
                "repo_id": "repo-1",
                "name": "feat-auth"
            })),
        );
        let req_json = serde_json::to_string(&req).expect("序列化 RpcRequest 失败");
        let req_back: RpcRequest = serde_json::from_str(&req_json).expect("反序列化 RpcRequest 失败");
        assert_eq!(req, req_back);

        let ok_resp = RpcResponse::ok(
            RpcId::Number(10),
            serde_json::json!({ "status": "ok" }),
        );
        let ok_json = serde_json::to_string(&ok_resp).expect("序列化成功 RpcResponse 失败");
        assert!(!ok_json.contains("\"error\""));
        let ok_back: RpcResponse = serde_json::from_str(&ok_json).expect("反序列化 RpcResponse 失败");
        assert_eq!(ok_resp, ok_back);

        let err_resp = RpcResponse::err(
            Some(RpcId::Number(11)),
            RpcError::new(error_codes::METHOD_NOT_FOUND, "未知方法", None),
        );
        let err_json = serde_json::to_string(&err_resp).expect("序列化错误 RpcResponse 失败");
        assert!(!err_json.contains("\"result\""));
        let err_back: RpcResponse = serde_json::from_str(&err_json).expect("反序列化 RpcResponse 失败");
        assert_eq!(err_resp, err_back);

        let notif = RpcNotification::new(
            events::PERMISSION_REQUESTED,
            Some(serde_json::json!({ "request_id": "perm-99" })),
        );
        let notif_json = serde_json::to_string(&notif).expect("序列化 RpcNotification 失败");
        assert!(!notif_json.contains("\"id\""));
        let notif_back: RpcNotification =
            serde_json::from_str(&notif_json).expect("反序列化 RpcNotification 失败");
        assert_eq!(notif, notif_back);
    }

    #[test]
    fn test_all_method_and_event_constants() {
        // 核对全部方法名与事件名非空且遵循命名规范
        let all_methods = [
            methods::DAEMON_PING,
            methods::DAEMON_INFO,
            methods::DAEMON_AVAILABLE_AGENTS,
            methods::REPO_ADD,
            methods::REPO_LIST,
            methods::REPO_REMOVE,
            methods::WORKTREE_LIST,
            methods::WORKTREE_CREATE,
            methods::WORKTREE_ARCHIVE,
            methods::WORKTREE_CONFLICT_RADAR,
            methods::WORKTREE_SYNC_BASE,
            methods::SESSION_SPAWN,
            methods::SESSION_ATTACH,
            methods::SESSION_DETACH,
            methods::SESSION_SUSPEND,
            methods::SESSION_RESUME,
            methods::SESSION_QUEUE_PROMPT,
            methods::SESSION_LIST_QUEUE,
            methods::SESSION_REMOVE_QUEUED_PROMPT,
            methods::SESSION_PROMOTE_QUEUED_PROMPT,
            methods::SESSION_CLEAR_QUEUE,
            methods::GIT_STATUS,
            methods::GIT_DIFF,
            methods::GIT_LOG,
            methods::GIT_COMMIT,
            methods::GIT_MERGE_TO_BASE,
            methods::GIT_PUSH,
            methods::GIT_CREATE_PR,
            methods::GIT_PR_CHECKS,
            methods::GIT_FEED_CI_TO_AGENT,
            methods::REVIEW_ADD_ANNOTATION,
            methods::REVIEW_LIST,
            methods::REVIEW_UPDATE,
            methods::REVIEW_DELETE,
            methods::REVIEW_DISPATCH_TO_AGENT,
            methods::COMPARE_CREATE_RACE,
            methods::COMPARE_STATUS,
            methods::COMPARE_RUN_VERIFY,
            methods::COMPARE_PICK_WINNER,
            methods::PERMISSION_RESPOND,
            methods::MEMORY_SUMMARY,
            methods::COST_SUMMARY,
            methods::EXTENSION_STATUS,
            methods::EXTENSION_TOGGLE,
            methods::DESIGN_SEND_CONTEXT,
            methods::CHECKPOINT_CREATE,
            methods::CHECKPOINT_LIST,
            methods::CHECKPOINT_DIFF,
            methods::CHECKPOINT_RESTORE,
            methods::CHECKPOINT_DELETE,
            methods::BOT_CHAT,
            methods::BOT_HISTORY,
            methods::BOT_CLEAR_HISTORY,
            methods::BOT_GET_MEMORY,
            methods::BOT_UPDATE_MEMORY,
            methods::BOT_GET_CONFIG,
            methods::BOT_SET_CONFIG,
            methods::BOT_PATROL_CREATE,
            methods::BOT_PATROL_LIST,
            methods::BOT_PATROL_TOGGLE,
            methods::BOT_PATROL_RUN_NOW,
            methods::BOT_PATROL_DELETE,
            methods::CHANNEL_UPSERT,
            methods::CHANNEL_LIST,
            methods::CHANNEL_DELETE,
            methods::CHANNEL_TEST,
            methods::DIVE_REGISTER_EXECUTOR,
            methods::DIVE_STATUS,
            methods::DIVE_OBSERVE,
            methods::DIVE_EXECUTE,
            methods::DIVE_ABORT,
            methods::DIVE_REPORT_RESULT,
            methods::DIVE_AUDIT_LOG,
        ];
        assert_eq!(all_methods.len(), 73);
        for m in all_methods {
            assert!(m.contains('.'));
        }

        let all_events = [
            events::AGENT_STATE,
            events::PROCESS_METRICS,
            events::GLOBAL_MEMORY,
            events::GIT_CHANGED,
            events::PERMISSION_REQUESTED,
            events::PTY_RESYNC,
            events::RACE_UPDATED,
            events::QUEUE_UPDATED,
            events::CHECKPOINT_CREATED,
            events::COST_UPDATED,
            events::DESIGN_CONTEXT_RECEIVED,
            events::BOT_MESSAGE,
            events::PATROL_COMPLETED,
            events::CHANNEL_MESSAGE,
            events::DIVE_COMMAND,
            events::DIVE_STATUS_UPDATED,
        ];
        assert_eq!(all_events.len(), 16);
        for e in all_events {
            assert!(e.starts_with("event."));
        }
    }
}
