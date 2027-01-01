//! ACP（Agent Client Protocol）JSON-RPC 协议数据结构
//!
//! 用于与支持结构化双向通信的编程 Agent（如兼容 ACP 的 Agent 子进程）交换初始化、
//! 会话创建、提示词下发、流式增量更新与权限审批消息。

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// 客户端标识信息
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AcpClientInfo {
    /// 客户端名称
    pub name: String,
    /// 客户端版本号
    pub version: String,
}

/// 客户端能力声明
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AcpClientCapabilities {
    /// 是否支持读写本地文件回调
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fs: Option<Value>,
    /// 是否支持接管终端运行回调
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminal: Option<bool>,
}

/// ACP `initialize` 请求参数
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InitializeParams {
    /// ACP 协议主版本号
    pub protocol_version: u32,
    /// 客户端信息
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_info: Option<AcpClientInfo>,
    /// 客户端声明的能力集合
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_capabilities: Option<AcpClientCapabilities>,
}

/// ACP Agent 元信息
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AcpAgentInfo {
    /// Agent 名称
    pub name: String,
    /// Agent 版本号
    pub version: String,
}

/// ACP `initialize` 响应结果
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InitializeResult {
    /// 协商确认的协议版本号
    pub protocol_version: u32,
    /// Agent 基本信息
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_info: Option<AcpAgentInfo>,
    /// Agent 支持的能力集（如 promptCapabilities / loadSession 等）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_capabilities: Option<Value>,
    /// Agent 支持的认证方式列表
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth_methods: Option<Vec<Value>>,
}

/// ACP `session/new` 请求参数
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionNewParams {
    /// 会话绑定的工作目录绝对路径（通常为隔离的 Worktree 路径）
    pub cwd: String,
    /// 可选附加给 Agent 的 MCP Server 列表
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mcp_servers: Vec<Value>,
}

/// ACP `session/new` 响应结果
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionNewResult {
    /// 新建的 ACP 会话 ID
    pub session_id: String,
    /// 会话可用模式信息（可选）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modes: Option<Value>,
}

/// 提示词内容块（文本、资源引用等）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AcpContentBlock {
    /// 纯文本提示词片段
    Text {
        /// 文本内容
        text: String,
    },
    /// 外部文件或上下文资源引用
    Resource {
        /// 资源 URI
        uri: String,
        /// 可选 MIME 类型
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mime_type: Option<String>,
        /// 可选内联文本内容
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
    },
}

/// ACP `session/prompt` 请求参数
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionPromptParams {
    /// 目标会话 ID
    pub session_id: String,
    /// 结构化提示词内容块数组
    pub prompt: Vec<AcpContentBlock>,
}

/// ACP `session/update` 服务端推送通知参数
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionUpdateNotification {
    /// 所属会话 ID
    pub session_id: String,
    /// 更新载荷（如 `agent_message_chunk`, `tool_call`, `tool_call_update`, `plan` 等）
    pub update: Value,
}

/// 权限审批可选项描述
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AcpPermissionOption {
    /// 选项唯一标识
    pub option_id: String,
    /// 展示给用户的选项名称
    pub name: String,
    /// 选项语义类别（如 `allow_once`, `allow_always`, `reject_once`, `reject_always`）
    pub kind: String,
}

/// ACP `session/request_permission` 请求参数
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RequestPermissionParams {
    /// 发起审批请求的会话 ID
    pub session_id: String,
    /// 关联的待执行工具调用描述对象
    pub tool_call: Value,
    /// 可供用户选择的审批选项列表
    pub options: Vec<AcpPermissionOption>,
}

/// ACP `session/request_permission` 审批结果载荷
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum PermissionOutcome {
    /// 用户选中了某个具体审批选项
    Selected {
        /// 选中的 `option_id`
        option_id: String,
    },
    /// 用户取消或中止了审批交互
    Cancelled,
}

/// ACP `session/request_permission` 响应结果
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RequestPermissionResult {
    /// 审批决策结果
    pub outcome: PermissionOutcome,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_acp_structures_roundtrip() {
        let init_params = InitializeParams {
            protocol_version: 1,
            client_info: Some(AcpClientInfo {
                name: "keel".to_string(),
                version: "0.1.0".to_string(),
            }),
            client_capabilities: Some(AcpClientCapabilities {
                fs: Some(serde_json::json!({ "readTextFile": true })),
                terminal: Some(true),
            }),
        };
        let init_json = serde_json::to_string(&init_params).expect("序列化 InitializeParams 失败");
        let init_back: InitializeParams =
            serde_json::from_str(&init_json).expect("反序列化 InitializeParams 失败");
        assert_eq!(init_params, init_back);

        let init_res = InitializeResult {
            protocol_version: 1,
            agent_info: Some(AcpAgentInfo {
                name: "demo-acp-agent".to_string(),
                version: "1.2.0".to_string(),
            }),
            agent_capabilities: Some(serde_json::json!({ "loadSession": true })),
            auth_methods: None,
        };
        let init_res_json =
            serde_json::to_string(&init_res).expect("序列化 InitializeResult 失败");
        let init_res_back: InitializeResult =
            serde_json::from_str(&init_res_json).expect("反序列化 InitializeResult 失败");
        assert_eq!(init_res, init_res_back);

        let new_params = SessionNewParams {
            cwd: "/tmp/wt-1".to_string(),
            mcp_servers: vec![],
        };
        let new_json = serde_json::to_string(&new_params).expect("序列化 SessionNewParams 失败");
        let new_back: SessionNewParams =
            serde_json::from_str(&new_json).expect("反序列化 SessionNewParams 失败");
        assert_eq!(new_params, new_back);

        let new_res = SessionNewResult {
            session_id: "acp-sess-1".to_string(),
            modes: None,
        };
        let new_res_json = serde_json::to_string(&new_res).expect("序列化 SessionNewResult 失败");
        let new_res_back: SessionNewResult =
            serde_json::from_str(&new_res_json).expect("反序列化 SessionNewResult 失败");
        assert_eq!(new_res, new_res_back);

        let prompt_params = SessionPromptParams {
            session_id: "acp-sess-1".to_string(),
            prompt: vec![
                AcpContentBlock::Text {
                    text: "请修复单元测试".to_string(),
                },
                AcpContentBlock::Resource {
                    uri: "file:///tmp/wt-1/src/lib.rs".to_string(),
                    mime_type: Some("text/x-rust".to_string()),
                    text: None,
                },
            ],
        };
        let prompt_json =
            serde_json::to_string(&prompt_params).expect("序列化 SessionPromptParams 失败");
        let prompt_back: SessionPromptParams =
            serde_json::from_str(&prompt_json).expect("反序列化 SessionPromptParams 失败");
        assert_eq!(prompt_params, prompt_back);

        let update = SessionUpdateNotification {
            session_id: "acp-sess-1".to_string(),
            update: serde_json::json!({
                "sessionUpdate": "agent_message_chunk",
                "content": { "type": "text", "text": "正在分析..." }
            }),
        };
        let update_json =
            serde_json::to_string(&update).expect("序列化 SessionUpdateNotification 失败");
        let update_back: SessionUpdateNotification =
            serde_json::from_str(&update_json).expect("反序列化 SessionUpdateNotification 失败");
        assert_eq!(update, update_back);

        let perm_req = RequestPermissionParams {
            session_id: "acp-sess-1".to_string(),
            tool_call: serde_json::json!({
                "toolCallId": "tc-1",
                "title": "Run cargo test"
            }),
            options: vec![
                AcpPermissionOption {
                    option_id: "allow".to_string(),
                    name: "Allow once".to_string(),
                    kind: "allow_once".to_string(),
                },
                AcpPermissionOption {
                    option_id: "deny".to_string(),
                    name: "Deny".to_string(),
                    kind: "reject_once".to_string(),
                },
            ],
        };
        let perm_req_json =
            serde_json::to_string(&perm_req).expect("序列化 RequestPermissionParams 失败");
        let perm_req_back: RequestPermissionParams =
            serde_json::from_str(&perm_req_json).expect("反序列化 RequestPermissionParams 失败");
        assert_eq!(perm_req, perm_req_back);

        let perm_res = RequestPermissionResult {
            outcome: PermissionOutcome::Selected {
                option_id: "allow".to_string(),
            },
        };
        let perm_res_json =
            serde_json::to_string(&perm_res).expect("序列化 RequestPermissionResult 失败");
        let perm_res_back: RequestPermissionResult =
            serde_json::from_str(&perm_res_json).expect("反序列化 RequestPermissionResult 失败");
        assert_eq!(perm_res, perm_res_back);
    }
}
