//! Personal Bot 总控协调大脑引擎（双轨制、完全模型中立、绝不绑定 OpenAI）
//!
//! - **轨道 1（免 Key 本地 CLI 大脑）**：直接复用本机已安装的 `claude -p`、`gemini -p`、
//!   `codex exec -` 等命令行工具完成推理，无需额外配置 API Key；
//! - **轨道 2（多厂商 HTTP API / 本地模型）**：原生支持 Anthropic Messages API、
//!   Google Gemini generateContent API、Ollama (`/api/chat`) 与 OpenRouter / 自定义兼容端点；
//! - **离线兜底（`Deterministic` 意图路由器）**：无 API Key 或离线单测环境也可调度全量真实工具链。

use std::collections::BTreeSet;
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, Instant};

use keel_protocol::rpc::events;
use keel_protocol::{
    AgentKind, AgentState, BotBrainConfig, BotBrainProviderKind, BotChatResult, BotMemoryDocs,
    BotMessage, BotMessageRole, BotToolCallRecord, CheckpointTrigger, ConflictRadarReport,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use thiserror::Error;
use tokio::io::AsyncWriteExt;
use tokio::process::Command as TokioCommand;
use uuid::Uuid;

use crate::agent_tracker;
use crate::bot_memory::{BotMemoryError, BotMemoryStore};
use crate::core::{CoreError, DaemonCore};
use crate::process_monitor::now_ms;
use crate::race_manager::RaceManager;
use crate::review_store::StoreError;
use crate::worktree_engine;

/// 默认 Anthropic 模型名称
pub const DEFAULT_ANTHROPIC_MODEL: &str = "claude-sonnet-4-20250514";
/// 默认 Google Gemini 模型名称
pub const DEFAULT_GEMINI_MODEL: &str = "gemini-2.5-flash";
/// 默认 Ollama 本地模型名称
pub const DEFAULT_OLLAMA_MODEL: &str = "qwen2.5-coder";
/// 默认 CustomHttp（OpenRouter / 兼容端点）模型名称
pub const DEFAULT_CUSTOM_HTTP_MODEL: &str = "anthropic/claude-sonnet-4";

/// HTTP / CLI 大脑调用超时时间（秒）
const BRAIN_CALL_TIMEOUT_SECS: u64 = 60;
/// 历史对话上下文窗口最大条数
const HISTORY_CONTEXT_LIMIT: usize = 12;

/// Personal Bot 引擎错误类型
#[derive(Debug, Error)]
pub enum BotEngineError {
    /// 记忆或配置存取错误
    #[error("{0}")]
    Memory(#[from] BotMemoryError),

    /// SQLite 存储错误
    #[error("{0}")]
    Store(#[from] StoreError),

    /// 核心层执行错误
    #[error("{0}")]
    Core(#[from] CoreError),

    /// 请求参数不合法
    #[error("Bot 请求参数无效: {0}")]
    Invalid(String),

    /// 大脑提供方调用失败
    #[error("大脑推理调用失败: {0}")]
    Provider(String),

    /// HTTP 请求通信失败
    #[error("HTTP 请求失败: {0}")]
    Http(#[from] reqwest::Error),
}

/// 结构化工具注册表定义条目
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotToolDefinition {
    /// 工具唯一名称
    pub name: &'static str,
    /// 工具中文能力说明
    pub description: &'static str,
    /// JSON 入参提示
    pub parameters_hint: &'static str,
}

/// 大脑规划出的单次工具调用指令
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BotPlannedToolCall {
    /// 目标工具名称
    pub tool_name: String,
    /// 结构化 JSON 入参对象
    #[serde(default = "default_empty_json_object")]
    pub arguments: Value,
}

/// 解析后的单轮大脑决策步骤
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BotPlanStep {
    /// 可选思考过程
    #[serde(default)]
    pub thought: Option<String>,
    /// 本轮需并发/顺序执行的工具调用列表
    #[serde(default)]
    pub tool_calls: Vec<BotPlannedToolCall>,
    /// 工具已足够或直接完成时返回给用户的最终回复
    #[serde(default)]
    pub final_reply: Option<String>,
}

/// 内部统一的多轮提示词对话消息
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BotPromptTurn {
    /// 消息角色
    pub role: BotMessageRole,
    /// 文本正文
    pub content: String,
}

/// 本地 CLI 调用参数描述（供 Track 1 与单元测试复用）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalCliCommandSpec {
    /// 可执行文件名
    pub program: String,
    /// 命令行参数列表
    pub args: Vec<String>,
    /// 若通过标准输入传递长提示词，则存放于此
    pub stdin_prompt: Option<String>,
}

fn default_empty_json_object() -> Value {
    Value::Object(serde_json::Map::new())
}

/// 返回 Personal Bot 暴露的完整 12 个控制面与桌面执行臂工具清单
pub fn tool_definitions() -> Vec<BotToolDefinition> {
    vec![
        BotToolDefinition {
            name: "list_repos",
            description: "列出 Keel 已纳管的全部 Git 仓库及其 ID、名称、本地路径与默认分支",
            parameters_hint: "{}",
        },
        BotToolDefinition {
            name: "list_worktrees",
            description: "列出活跃 Worktree、分支、隔离端口、关联会话状态、真实 RSS 内存与实时费用",
            parameters_hint: r#"{"repo_id": "可选仓库ID", "include_archived": false}"#,
        },
        BotToolDefinition {
            name: "create_worktree",
            description: "在指定仓库创建隔离 Worktree 并启动指定 Agent（claude/codex/gemini/opencode/aider/shell）",
            parameters_hint: r#"{"repo_id": "可选(单仓库自动识别)", "name": "工作区名称", "agent_kind": "claude|codex|gemini|shell", "base_ref": "可选基准分支", "prompt": "可选初始指令"}"#,
        },
        BotToolDefinition {
            name: "queue_prompt",
            description: "向运行中的 Agent 会话 Steering Queue 排队追加指令（空闲时支持立即派发）",
            parameters_hint: r#"{"session_id": "可选会话ID", "worktree_id": "可选WorktreeID", "prompt_text": "指令正文", "dispatch_if_idle": true}"#,
        },
        BotToolDefinition {
            name: "scan_conflicts",
            description: "运行跨 Worktree 文件冲突雷达，检出被多个分支同时修改的潜在撞车文件",
            parameters_hint: r#"{"repo_id": "可选仓库ID，省略则扫描全部仓库"}"#,
        },
        BotToolDefinition {
            name: "memory_and_cost_report",
            description: "汇总 Daemon 与各 Worktree 真实进程树 RSS、重复 MCP 浪费内存与 Token/USD 成本账单",
            parameters_hint: "{}",
        },
        BotToolDefinition {
            name: "create_checkpoint",
            description: "为指定 Worktree 创建零污染轮次快照（不改 HEAD、不污染 .git/index 与 git stash）",
            parameters_hint: r#"{"worktree_id": "可选(单活跃Worktree自动识别)", "label": "可选快照标签"}"#,
        },
        BotToolDefinition {
            name: "suspend_idle",
            description: "批量安全软休眠处于 Idle/Done 且无活跃监听端口的 Agent 会话以释放内存",
            parameters_hint: r#"{"repo_id": "可选仓库ID", "force": false}"#,
        },
        BotToolDefinition {
            name: "save_memory",
            description: "将用户技术偏好、工作规范或关键结论去重追加写入长期记忆 MEMORY.md",
            parameters_hint: r#"{"entry": "要持久化记住的结论或偏好"}"#,
        },
        BotToolDefinition {
            name: "create_race",
            description: "针对同一任务发起多 Agent 并行赛马比稿（自动分配隔离 Worktree 与验收门禁）",
            parameters_hint: r#"{"repo_id": "可选(单仓库自动识别)", "prompt_text": "任务提示词", "agents": ["claude", "codex"], "verify_cmd": "可选验收命令"}"#,
        },
        BotToolDefinition {
            name: "dive_observe",
            description: "通过 KeelDive 抓取当前 macOS 前台应用、窗口标题与 Set-of-Mark 无障碍 UI 树摘要（可选变化门控抓屏）",
            parameters_hint: r#"{"include_screenshot": false, "annotate_set_of_mark": true, "max_elements": 60}"#,
        },
        BotToolDefinition {
            name: "dive_action",
            description: "通过 KeelDive 在 macOS 桌面执行 GUI 动作（默认 dry_run: true 安全预览，高危动作受 KeelDive 审批门禁保护）",
            parameters_hint: r#"{"kind": "click_element|click_point|type_text|hotkey|focus_app|open_url", "mark_id": 1, "x": 100, "y": 200, "text": "可选文本", "keys": ["cmd","c"], "app_name_or_bundle_id": "可选应用", "url": "可选https地址", "dry_run": true, "reason": "操作理由"}"#,
        },
    ]
}

/// 构造包含 `SOUL.md`、`MEMORY.md`、工具清单与统一 JSON 动作协议的系统提示词
pub fn build_bot_system_prompt(docs: &BotMemoryDocs, tools: &[BotToolDefinition]) -> String {
    let mut out = String::new();
    out.push_str("以下是你的持久身份准则（SOUL.md）：\n\n");
    out.push_str(docs.soul_md.trim());
    out.push_str("\n\n以下是用户的长期记忆（MEMORY.md）：\n\n");
    out.push_str(docs.memory_md.trim());
    out.push_str("\n\n你可以调用以下 Keel 控制面结构化工具：\n");
    for tool in tools {
        out.push_str(&format!(
            "- `{}`: {} | 参数示例: `{}`\n",
            tool.name, tool.description, tool.parameters_hint
        ));
    }
    out.push_str(
        r#"
## 响应格式协议（必须严格输出单个 JSON 对象）
当需要调用工具获取事实或执行操作时，请输出：
```json
{
  "thought": "简要说明决策理由",
  "tool_calls": [
    { "tool_name": "工具名", "arguments": {} }
  ],
  "final_reply": ""
}
```
当你已经掌握全部事实、可以给用户最终中文回复时，请输出：
```json
{
  "thought": "汇总思考",
  "tool_calls": [],
  "final_reply": "给用户的清晰中文答复"
}
```
"#,
    );
    out
}

/// 解析大脑返回的 JSON 动作块（自动兼容 markdown ```json 代码块包裹、正文夹杂 JSON 与纯文本兜底）
pub fn parse_bot_plan_response(raw_text: &str) -> BotPlanStep {
    let trimmed = raw_text.trim();
    if trimmed.is_empty() {
        return BotPlanStep {
            thought: None,
            tool_calls: Vec::new(),
            final_reply: Some(String::new()),
        };
    }

    // 1. 直接按 JSON 解析
    if let Ok(val) = serde_json::from_str::<Value>(trimmed) {
        if let Some(step) = interpret_plan_value(&val, trimmed) {
            return step;
        }
    }

    // 2. 提取 Markdown ```json ... ``` 或 ``` ... ``` 代码块内 JSON
    for candidate in extract_fenced_blocks(trimmed) {
        if let Ok(val) = serde_json::from_str::<Value>(candidate.trim()) {
            if let Some(step) = interpret_plan_value(&val, trimmed) {
                return step;
            }
        }
    }

    // 3. 从混杂自然语言前后缀中提取最外层完整 `{ ... }` 对象
    if let Some(json_slice) = extract_first_balanced_json_object(trimmed) {
        if let Ok(val) = serde_json::from_str::<Value>(json_slice) {
            if let Some(step) = interpret_plan_value(&val, trimmed) {
                return step;
            }
        }
    }

    // 4. 容错回退：模型直接回复纯文本时作为 final_reply 返回
    BotPlanStep {
        thought: None,
        tool_calls: Vec::new(),
        final_reply: Some(trimmed.to_string()),
    }
}

fn interpret_plan_value(val: &Value, fallback_raw: &str) -> Option<BotPlanStep> {
    let obj = val.as_object()?;
    let thought = obj
        .get("thought")
        .or_else(|| obj.get("reasoning"))
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let mut tool_calls = Vec::new();
    if let Some(arr) = obj.get("tool_calls").and_then(|v| v.as_array()) {
        for item in arr {
            if let Some(tc) = parse_single_tool_call(item) {
                tool_calls.push(tc);
            }
        }
    } else if let Some(single) = obj.get("tool_call") {
        if let Some(tc) = parse_single_tool_call(single) {
            tool_calls.push(tc);
        }
    }

    let final_reply = obj
        .get("final_reply")
        .or_else(|| obj.get("reply"))
        .or_else(|| obj.get("answer"))
        .or_else(|| obj.get("message"))
        .or_else(|| obj.get("content"))
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let has_plan_keys = obj.contains_key("tool_calls")
        || obj.contains_key("tool_call")
        || obj.contains_key("final_reply")
        || obj.contains_key("thought")
        || obj.contains_key("reply");

    if !has_plan_keys {
        return None;
    }

    let resolved_reply = if tool_calls.is_empty() {
        Some(
            final_reply
                .or_else(|| thought.clone())
                .unwrap_or_else(|| fallback_raw.to_string()),
        )
    } else {
        final_reply
    };

    Some(BotPlanStep {
        thought,
        tool_calls,
        final_reply: resolved_reply,
    })
}

fn parse_single_tool_call(item: &Value) -> Option<BotPlannedToolCall> {
    let obj = item.as_object()?;
    let tool_name = obj
        .get("tool_name")
        .or_else(|| obj.get("name"))
        .or_else(|| obj.get("tool"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())?
        .to_string();

    let raw_args = obj
        .get("arguments")
        .or_else(|| obj.get("args"))
        .or_else(|| obj.get("input"))
        .or_else(|| obj.get("params"))
        .cloned()
        .unwrap_or_else(default_empty_json_object);

    let arguments = match raw_args {
        Value::String(s) => serde_json::from_str::<Value>(&s)
            .unwrap_or_else(|_| default_empty_json_object()),
        Value::Null => default_empty_json_object(),
        other => other,
    };

    Some(BotPlannedToolCall {
        tool_name,
        arguments,
    })
}

fn extract_fenced_blocks(text: &str) -> Vec<&str> {
    let mut blocks = Vec::new();
    let mut search_from = 0usize;
    while let Some(rel_start) = text[search_from..].find("```") {
        let fence_start = search_from + rel_start + 3;
        let after_fence = &text[fence_start..];
        let body_offset = after_fence
            .find('\n')
            .map(|idx| idx + 1)
            .unwrap_or(0);
        let body_start = fence_start + body_offset;
        if let Some(rel_end) = text[body_start..].find("```") {
            let body_end = body_start + rel_end;
            blocks.push(&text[body_start..body_end]);
            search_from = body_end + 3;
        } else {
            break;
        }
    }
    blocks
}

fn extract_first_balanced_json_object(text: &str) -> Option<&str> {
    let start = text.find('{')?;
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;

    for (offset, ch) in text[start..].char_indices() {
        if in_string {
            if escaped {
                escaped = false;
                continue;
            }
            if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }

        match ch {
            '"' => in_string = true,
            '{' => depth += 1,
            '}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(&text[start..start + offset + 1]);
                }
            }
            _ => {}
        }
    }
    None
}

// ==================== 轨道 1：本地免 Key CLI 构造器 ====================

/// 根据配置构建本地 CLI Agent 非交互推理命令
pub fn build_local_cli_command_spec(
    agent: AgentKind,
    model: Option<&str>,
    prompt: &str,
) -> Result<LocalCliCommandSpec, BotEngineError> {
    let model_trimmed = model.map(str::trim).filter(|s| !s.is_empty());
    match agent {
        AgentKind::Claude => {
            let mut args = vec![
                "-p".to_string(),
                "--output-format".to_string(),
                "text".to_string(),
            ];
            if let Some(m) = model_trimmed {
                args.push("--model".to_string());
                args.push(m.to_string());
            }
            Ok(LocalCliCommandSpec {
                program: "claude".to_string(),
                args,
                stdin_prompt: Some(prompt.to_string()),
            })
        }
        AgentKind::Gemini => {
            let mut args = vec!["-p".to_string(), prompt.to_string()];
            if let Some(m) = model_trimmed {
                args.push("--model".to_string());
                args.push(m.to_string());
            }
            Ok(LocalCliCommandSpec {
                program: "gemini".to_string(),
                args,
                stdin_prompt: None,
            })
        }
        AgentKind::Codex => {
            let mut args = vec!["exec".to_string()];
            if let Some(m) = model_trimmed {
                args.push("--model".to_string());
                args.push(m.to_string());
            }
            args.push("-".to_string());
            Ok(LocalCliCommandSpec {
                program: "codex".to_string(),
                args,
                stdin_prompt: Some(prompt.to_string()),
            })
        }
        AgentKind::Opencode => {
            let mut args = vec!["run".to_string()];
            if let Some(m) = model_trimmed {
                args.push("--model".to_string());
                args.push(m.to_string());
            }
            args.push(prompt.to_string());
            Ok(LocalCliCommandSpec {
                program: "opencode".to_string(),
                args,
                stdin_prompt: None,
            })
        }
        AgentKind::Aider => {
            let mut args = vec![
                "--message".to_string(),
                prompt.to_string(),
                "--yes-always".to_string(),
                "--no-git".to_string(),
            ];
            if let Some(m) = model_trimmed {
                args.push("--model".to_string());
                args.push(m.to_string());
            }
            Ok(LocalCliCommandSpec {
                program: "aider".to_string(),
                args,
                stdin_prompt: None,
            })
        }
        other => Err(BotEngineError::Invalid(format!(
            "LocalCli 模式暂不支持 {other:?} 作为推理大脑，请改用 claude / gemini / codex / opencode / aider"
        ))),
    }
}

/// 将系统提示与多轮对话合并为单一无状态 CLI 提示文本
pub fn render_flat_cli_prompt(system_prompt: &str, turns: &[BotPromptTurn]) -> String {
    let mut out = String::new();
    out.push_str("[SYSTEM]\n");
    out.push_str(system_prompt.trim());
    out.push_str("\n\n[CONVERSATION]\n");
    for turn in turns {
        let label = match turn.role {
            BotMessageRole::User => "USER",
            BotMessageRole::Assistant => "ASSISTANT",
            BotMessageRole::Tool => "TOOL_OBSERVATION",
            BotMessageRole::System => "SYSTEM",
        };
        out.push_str(&format!("\n### {label}\n{}\n", turn.content.trim()));
    }
    out.push_str("\n请严格按上述 JSON 动作协议输出下一步规划或最终答复。");
    out
}

// ==================== 轨道 2：多厂商 HTTP API 纯函数构造/解析器 ====================

/// 构造 Anthropic Messages API 端点 URL
pub fn build_anthropic_url(base_url: Option<&str>) -> String {
    let base = base_url
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("https://api.anthropic.com")
        .trim_end_matches('/');
    if base.ends_with("/v1/messages") {
        base.to_string()
    } else if base.ends_with("/v1") {
        format!("{base}/messages")
    } else {
        format!("{base}/v1/messages")
    }
}

/// 构造 Anthropic `/v1/messages` 原生请求体
pub fn build_anthropic_request(
    model: &str,
    system_prompt: &str,
    turns: &[BotPromptTurn],
) -> Value {
    let messages = coalesce_two_role_messages(turns, "user", "assistant");
    json!({
        "model": model,
        "max_tokens": 2048,
        "system": system_prompt,
        "messages": messages,
    })
}

/// 解析 Anthropic Messages API 响应体中的文本块
pub fn parse_anthropic_response(body: &Value) -> Result<String, BotEngineError> {
    if let Some(err_msg) = body.pointer("/error/message").and_then(|v| v.as_str()) {
        return Err(BotEngineError::Provider(format!("Anthropic API 错误: {err_msg}")));
    }
    let Some(blocks) = body.get("content").and_then(|v| v.as_array()) else {
        return Err(BotEngineError::Provider(format!(
            "Anthropic 响应缺少 content 数组: {body}"
        )));
    };
    let mut parts = Vec::new();
    for block in blocks {
        if block.get("type").and_then(|v| v.as_str()) == Some("text") {
            if let Some(txt) = block.get("text").and_then(|v| v.as_str()) {
                parts.push(txt);
            }
        }
    }
    let joined = parts.join("\n").trim().to_string();
    if joined.is_empty() {
        return Err(BotEngineError::Provider(
            "Anthropic 响应未包含有效文本内容".to_string(),
        ));
    }
    Ok(joined)
}

/// 构造 Google Gemini `generateContent` API 端点 URL
pub fn build_gemini_url(base_url: Option<&str>, model: &str) -> String {
    let base = base_url
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("https://generativelanguage.googleapis.com")
        .trim_end_matches('/');
    if base.contains(":generateContent") {
        base.to_string()
    } else if base.ends_with("/v1beta") || base.ends_with("/v1") {
        format!("{base}/models/{model}:generateContent")
    } else {
        format!("{base}/v1beta/models/{model}:generateContent")
    }
}

/// 构造 Google Gemini `generateContent` 原生请求体
pub fn build_gemini_request(system_prompt: &str, turns: &[BotPromptTurn]) -> Value {
    let merged = coalesce_two_role_turns(turns);
    let contents: Vec<Value> = merged
        .into_iter()
        .map(|(is_assistant, content)| {
            let role = if is_assistant { "model" } else { "user" };
            json!({
                "role": role,
                "parts": [{ "text": content }],
            })
        })
        .collect();

    json!({
        "systemInstruction": {
            "parts": [{ "text": system_prompt }]
        },
        "contents": contents,
        "generationConfig": {
            "temperature": 0.2
        }
    })
}

/// 解析 Google Gemini `generateContent` 响应体
pub fn parse_gemini_response(body: &Value) -> Result<String, BotEngineError> {
    if let Some(err_msg) = body.pointer("/error/message").and_then(|v| v.as_str()) {
        return Err(BotEngineError::Provider(format!("Gemini API 错误: {err_msg}")));
    }
    let Some(parts) = body
        .pointer("/candidates/0/content/parts")
        .and_then(|v| v.as_array())
    else {
        return Err(BotEngineError::Provider(format!(
            "Gemini 响应缺少 candidates[0].content.parts: {body}"
        )));
    };
    let mut texts = Vec::new();
    for part in parts {
        if let Some(t) = part.get("text").and_then(|v| v.as_str()) {
            texts.push(t);
        }
    }
    let joined = texts.join("\n").trim().to_string();
    if joined.is_empty() {
        return Err(BotEngineError::Provider(
            "Gemini 响应未包含有效文本内容".to_string(),
        ));
    }
    Ok(joined)
}

/// 构造 Ollama `/api/chat` 端点 URL
pub fn build_ollama_url(base_url: Option<&str>) -> String {
    let base = base_url
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("http://127.0.0.1:11434")
        .trim_end_matches('/');
    if base.ends_with("/api/chat") {
        base.to_string()
    } else {
        format!("{base}/api/chat")
    }
}

/// 构造 Ollama `/api/chat` 原生请求体
pub fn build_ollama_request(
    model: &str,
    system_prompt: &str,
    turns: &[BotPromptTurn],
) -> Value {
    let mut messages = vec![json!({
        "role": "system",
        "content": system_prompt,
    })];
    for turn in turns {
        let role = match turn.role {
            BotMessageRole::Assistant => "assistant",
            BotMessageRole::System => "system",
            BotMessageRole::User | BotMessageRole::Tool => "user",
        };
        messages.push(json!({
            "role": role,
            "content": turn.content,
        }));
    }
    json!({
        "model": model,
        "stream": false,
        "messages": messages,
    })
}

/// 解析 Ollama `/api/chat` 响应体
pub fn parse_ollama_response(body: &Value) -> Result<String, BotEngineError> {
    if let Some(err_msg) = body.get("error").and_then(|v| v.as_str()) {
        return Err(BotEngineError::Provider(format!("Ollama API 错误: {err_msg}")));
    }
    let content = body
        .pointer("/message/content")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            BotEngineError::Provider(format!("Ollama 响应缺少 message.content: {body}"))
        })?;
    Ok(content.to_string())
}

/// 构造 OpenRouter / 自定义兼容 HTTP 端点 URL（`/v1/chat/completions`）
pub fn build_custom_http_url(base_url: Option<&str>) -> String {
    let base = base_url
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("https://openrouter.ai/api/v1")
        .trim_end_matches('/');
    if base.ends_with("/chat/completions") {
        base.to_string()
    } else if base.ends_with("/v1") {
        format!("{base}/chat/completions")
    } else {
        format!("{base}/v1/chat/completions")
    }
}

/// 构造通用 `/v1/chat/completions` 请求体（用于 OpenRouter / DeepSeek / Qwen / vLLM 等）
pub fn build_custom_http_request(
    model: &str,
    system_prompt: &str,
    turns: &[BotPromptTurn],
) -> Value {
    let mut messages = vec![json!({
        "role": "system",
        "content": system_prompt,
    })];
    for turn in turns {
        let role = match turn.role {
            BotMessageRole::Assistant => "assistant",
            BotMessageRole::System => "system",
            BotMessageRole::User | BotMessageRole::Tool => "user",
        };
        messages.push(json!({
            "role": role,
            "content": turn.content,
        }));
    }
    json!({
        "model": model,
        "messages": messages,
    })
}

/// 解析通用 `/v1/chat/completions` 响应体
pub fn parse_custom_http_response(body: &Value) -> Result<String, BotEngineError> {
    if let Some(err_msg) = body.pointer("/error/message").and_then(|v| v.as_str()) {
        return Err(BotEngineError::Provider(format!("CustomHttp API 错误: {err_msg}")));
    }
    let content_val = body.pointer("/choices/0/message/content");
    if let Some(s) = content_val.and_then(|v| v.as_str()) {
        let trimmed = s.trim();
        if !trimmed.is_empty() {
            return Ok(trimmed.to_string());
        }
    }
    if let Some(arr) = content_val.and_then(|v| v.as_array()) {
        let joined: String = arr
            .iter()
            .filter_map(|item| item.get("text").and_then(|v| v.as_str()))
            .collect::<Vec<_>>()
            .join("\n");
        let trimmed = joined.trim();
        if !trimmed.is_empty() {
            return Ok(trimmed.to_string());
        }
    }
    Err(BotEngineError::Provider(format!(
        "CustomHttp 响应缺少 choices[0].message.content: {body}"
    )))
}

fn coalesce_two_role_turns(turns: &[BotPromptTurn]) -> Vec<(bool, String)> {
    let mut merged: Vec<(bool, String)> = Vec::new();
    for turn in turns {
        let is_assistant = matches!(turn.role, BotMessageRole::Assistant);
        let text = turn.content.trim();
        if text.is_empty() {
            continue;
        }
        if let Some((last_is_asst, last_txt)) = merged.last_mut() {
            if *last_is_asst == is_assistant {
                last_txt.push_str("\n\n");
                last_txt.push_str(text);
                continue;
            }
        }
        merged.push((is_assistant, text.to_string()));
    }
    if merged.is_empty() {
        merged.push((false, "请协助处理当前工作台状态。".to_string()));
    } else if merged[0].0 {
        merged.insert(0, (false, "请查看以下上下文并继续协助。".to_string()));
    }
    merged
}

fn coalesce_two_role_messages(
    turns: &[BotPromptTurn],
    user_role: &str,
    assistant_role: &str,
) -> Vec<Value> {
    coalesce_two_role_turns(turns)
        .into_iter()
        .map(|(is_assistant, content)| {
            json!({
                "role": if is_assistant { assistant_role } else { user_role },
                "content": content,
            })
        })
        .collect()
}

// ==================== 离线确定性意图路由器（Deterministic） ====================

/// 基于清晰多意图识别将自然语言指令路由至 Keel 真实工具调用清单
pub fn plan_deterministic_actions(user_message: &str) -> Vec<BotPlannedToolCall> {
    let trimmed = user_message.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let lower = trimmed.to_ascii_lowercase();
    let mut planned: Vec<BotPlannedToolCall> = Vec::new();
    let mut seen_tools: BTreeSet<String> = BTreeSet::new();

    // 1. 记忆保存意图（“记一下/记住/...”）——支持复合句中精确剥离后续报告指令
    if let Some(entry) = extract_memory_entry_from_prompt(trimmed) {
        seen_tools.insert("save_memory".to_string());
        planned.push(BotPlannedToolCall {
            tool_name: "save_memory".to_string(),
            arguments: json!({ "entry": entry }),
        });
    }

    // 2. 仓库列表意图
    let wants_report = contains_any(
        &lower,
        &[
            "汇报",
            "报告",
            "巡检",
            "概览",
            "总览",
            "report",
            "overview",
            "summary",
        ],
    );
    let wants_repos = contains_any(&lower, &["仓库", "repo", "项目"]) || wants_report;
    if wants_repos && !seen_tools.contains("list_repos") {
        seen_tools.insert("list_repos".to_string());
        planned.push(BotPlannedToolCall {
            tool_name: "list_repos".to_string(),
            arguments: json!({}),
        });
    }

    // 3. Worktree / 会话列表意图
    let wants_worktrees = contains_any(
        &lower,
        &["worktree", "工作区", "会话", "session", "状态"],
    ) && !contains_any(&lower, &["新建", "创建", "建分支", "建一个"]);
    if (wants_worktrees || wants_report) && !seen_tools.contains("list_worktrees") {
        seen_tools.insert("list_worktrees".to_string());
        planned.push(BotPlannedToolCall {
            tool_name: "list_worktrees".to_string(),
            arguments: json!({}),
        });
    }

    // 4. 内存与费用报告意图
    let wants_mem_cost = contains_any(
        &lower,
        &[
            "内存",
            "rss",
            "mcp",
            "费用",
            "成本",
            "账单",
            "花费",
            "token",
            "usd",
            "cost",
            "memory",
        ],
    ) || wants_report;
    if wants_mem_cost && !seen_tools.contains("memory_and_cost_report") {
        seen_tools.insert("memory_and_cost_report".to_string());
        planned.push(BotPlannedToolCall {
            tool_name: "memory_and_cost_report".to_string(),
            arguments: json!({}),
        });
    }

    // 5. 跨 Worktree 冲突雷达意图
    let wants_conflicts = contains_any(&lower, &["冲突", "撞车", "雷达", "conflict", "radar"])
        || contains_any(&lower, &["巡检"]);
    if wants_conflicts && !seen_tools.contains("scan_conflicts") {
        seen_tools.insert("scan_conflicts".to_string());
        let repo_id = extract_prefixed_id(trimmed, "repo-");
        planned.push(BotPlannedToolCall {
            tool_name: "scan_conflicts".to_string(),
            arguments: json!({ "repo_id": repo_id }),
        });
    }

    // 6. 批量安全休眠空闲 Agent 意图
    if contains_any(
        &lower,
        &["休眠", "挂起", "suspend", "释放内存", "清理空闲"],
    ) {
        seen_tools.insert("suspend_idle".to_string());
        let repo_id = extract_prefixed_id(trimmed, "repo-");
        planned.push(BotPlannedToolCall {
            tool_name: "suspend_idle".to_string(),
            arguments: json!({ "repo_id": repo_id, "force": false }),
        });
    }

    // 7. 打零污染轮次快照意图
    if contains_any(&lower, &["快照", "checkpoint", "时光机", "打个备份"]) {
        seen_tools.insert("create_checkpoint".to_string());
        let worktree_id = extract_prefixed_id(trimmed, "wt-");
        planned.push(BotPlannedToolCall {
            tool_name: "create_checkpoint".to_string(),
            arguments: json!({
                "worktree_id": worktree_id,
                "label": "Personal Bot 自动轮次快照",
            }),
        });
    }

    // 8. 创建隔离 Worktree 意图
    let wants_create_wt = contains_any(&lower, &["新建", "创建", "建分支", "建一个", "create"])
        && contains_any(&lower, &["worktree", "分支", "工作区", "wt"]);
    if wants_create_wt {
        seen_tools.insert("create_worktree".to_string());
        let repo_id = extract_prefixed_id(trimmed, "repo-");
        let agent_kind = detect_agent_kind_in_text(&lower).unwrap_or(AgentKind::Shell);
        let name = extract_worktree_name_candidate(trimmed)
            .unwrap_or_else(|| format!("bot-{}", (now_ms() / 1000) % 100_000));
        planned.push(BotPlannedToolCall {
            tool_name: "create_worktree".to_string(),
            arguments: json!({
                "repo_id": repo_id,
                "name": name,
                "agent_kind": agent_kind,
            }),
        });
    }

    // 9. 向运行中会话排队追加指令意图
    if contains_any(&lower, &["排队", "queue", "追加指令"]) {
        seen_tools.insert("queue_prompt".to_string());
        let session_id = extract_prefixed_id(trimmed, "sess-");
        let worktree_id = extract_prefixed_id(trimmed, "wt-");
        let prompt_text = extract_quoted_or_tail(trimmed)
            .unwrap_or_else(|| trimmed.to_string());
        planned.push(BotPlannedToolCall {
            tool_name: "queue_prompt".to_string(),
            arguments: json!({
                "session_id": session_id,
                "worktree_id": worktree_id,
                "prompt_text": prompt_text,
                "dispatch_if_idle": true,
            }),
        });
    }

    // 10. 发起多 Agent 赛马意图
    if contains_any(&lower, &["赛马", "race", "比稿", "并行对比"]) {
        seen_tools.insert("create_race".to_string());
        let repo_id = extract_prefixed_id(trimmed, "repo-");
        let mut agents = detect_multiple_agent_kinds(&lower);
        if agents.is_empty() {
            agents = vec![AgentKind::Claude, AgentKind::Gemini];
        }
        let prompt_text = extract_quoted_or_tail(trimmed)
            .unwrap_or_else(|| trimmed.to_string());
        planned.push(BotPlannedToolCall {
            tool_name: "create_race".to_string(),
            arguments: json!({
                "repo_id": repo_id,
                "prompt_text": prompt_text,
                "agents": agents,
            }),
        });
    }

    // 11. KeelDive 桌面环境观测意图（看下当前屏幕 / 抓屏 / 观察界面 / UI 树）
    let wants_dive_observe = contains_any(
        &lower,
        &[
            "看下当前屏幕",
            "看看屏幕",
            "当前屏幕",
            "看屏幕",
            "抓屏",
            "截屏",
            "截图",
            "观察界面",
            "观察屏幕",
            "屏幕状态",
            "当前界面",
            "前台应用",
            "ui 树",
            "ui树",
            "无障碍",
            "dive_observe",
            "observe screen",
            "screenshot",
        ],
    );
    if wants_dive_observe && !seen_tools.contains("dive_observe") {
        seen_tools.insert("dive_observe".to_string());
        let include_screenshot = contains_any(&lower, &["抓屏", "截屏", "截图", "screenshot"]);
        planned.push(BotPlannedToolCall {
            tool_name: "dive_observe".to_string(),
            arguments: json!({
                "include_screenshot": include_screenshot,
                "annotate_set_of_mark": true,
                "max_elements": 60,
            }),
        });
    }

    // 12. KeelDive 桌面动作预览或执行意图（预览点击 / 打开网页 / 聚焦应用 / 快捷键 / 桌面输入）
    if let Some(dive_action_args) = detect_dive_action_intent(trimmed, &lower) {
        seen_tools.insert("dive_action".to_string());
        planned.push(BotPlannedToolCall {
            tool_name: "dive_action".to_string(),
            arguments: dive_action_args,
        });
    }

    // 13. 若未命中任何特定工具且非纯问候帮助，默认巡检工作台状态
    if planned.is_empty()
        && !contains_any(
            &lower,
            &["你好", "hello", "hi", "你是谁", "你能做什么", "帮助", "help"],
        )
    {
        planned.push(BotPlannedToolCall {
            tool_name: "list_repos".to_string(),
            arguments: json!({}),
        });
        planned.push(BotPlannedToolCall {
            tool_name: "list_worktrees".to_string(),
            arguments: json!({}),
        });
        planned.push(BotPlannedToolCall {
            tool_name: "memory_and_cost_report".to_string(),
            arguments: json!({}),
        });
        planned.push(BotPlannedToolCall {
            tool_name: "scan_conflicts".to_string(),
            arguments: json!({}),
        });
    }

    planned
}

fn contains_any(haystack: &str, needles: &[&str]) -> bool {
    needles.iter().any(|n| haystack.contains(n))
}

fn extract_memory_entry_from_prompt(text: &str) -> Option<String> {
    let triggers = [
        "请记住",
        "帮我记住",
        "帮我记一下",
        "记一下",
        "记住",
        "写入记忆",
        "保存记忆",
        "remember that",
        "remember",
    ];
    let clauses = text.split(['，', ',', '；', ';', '。', '\n']);
    for raw_clause in clauses {
        let clause = raw_clause.trim();
        if clause.is_empty() {
            continue;
        }
        let lower_clause = clause.to_ascii_lowercase();
        for trig in triggers {
            if let Some(pos) = lower_clause.find(trig) {
                let after = clause[pos + trig.len()..]
                    .trim_start_matches([':', '：', ' ', '，', ',']);
                // 截断同一小句内的后续串联动作词
                let cut_at = ["并帮我", "并查看", "并且", "然后", "同时", "顺便"]
                    .iter()
                    .filter_map(|sep| after.find(sep))
                    .min()
                    .unwrap_or(after.len());
                let entry = after[..cut_at].trim();
                if !entry.is_empty() {
                    return Some(entry.to_string());
                }
            }
        }
    }
    None
}

fn extract_prefixed_id(text: &str, prefix: &str) -> Option<String> {
    for token in text.split(|c: char| {
        c.is_whitespace() || matches!(c, '，' | ',' | '。' | '；' | ';' | '"' | '\'' | '`')
    }) {
        let clean = token.trim_matches(|c: char| matches!(c, '(' | ')' | '[' | ']'));
        if clean.starts_with(prefix) && clean.len() > prefix.len() {
            return Some(clean.to_string());
        }
    }
    None
}

fn detect_agent_kind_in_text(lower: &str) -> Option<AgentKind> {
    if lower.contains("claude") {
        Some(AgentKind::Claude)
    } else if lower.contains("codex") {
        Some(AgentKind::Codex)
    } else if lower.contains("gemini") {
        Some(AgentKind::Gemini)
    } else if lower.contains("opencode") {
        Some(AgentKind::Opencode)
    } else if lower.contains("aider") {
        Some(AgentKind::Aider)
    } else if lower.contains("shell") {
        Some(AgentKind::Shell)
    } else {
        None
    }
}

fn detect_multiple_agent_kinds(lower: &str) -> Vec<AgentKind> {
    let mut out = Vec::new();
    for (kw, kind) in [
        ("claude", AgentKind::Claude),
        ("codex", AgentKind::Codex),
        ("gemini", AgentKind::Gemini),
        ("opencode", AgentKind::Opencode),
        ("aider", AgentKind::Aider),
        ("shell", AgentKind::Shell),
    ] {
        if lower.contains(kw) {
            out.push(kind);
        }
    }
    out
}

fn extract_worktree_name_candidate(text: &str) -> Option<String> {
    let keywords = ["叫", "命名", "worktree", "分支", "工作区"];
    for kw in keywords {
        if let Some(pos) = text.to_ascii_lowercase().find(kw) {
            let tail = text[pos + kw.len()..].trim();
            if let Some(tok) = tail
                .split(|c: char| c.is_whitespace() || matches!(c, '，' | ',' | '。' | '：' | ':'))
                .find(|s| !s.is_empty())
            {
                let sanitized: String = tok
                    .chars()
                    .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '/'))
                    .collect();
                if !sanitized.is_empty() && !sanitized.starts_with("repo-") {
                    return Some(sanitized);
                }
            }
        }
    }
    None
}

fn extract_quoted_or_tail(text: &str) -> Option<String> {
    for (open, close) in [('"', '"'), ('「', '」'), ('`', '`')] {
        if let Some(s) = text.find(open) {
            let after = &text[s + open.len_utf8()..];
            if let Some(e) = after.find(close) {
                let inner = after[..e].trim();
                if !inner.is_empty() {
                    return Some(inner.to_string());
                }
            }
        }
    }
    None
}

fn detect_dive_action_intent(text: &str, lower: &str) -> Option<Value> {
    let explicit_execute = contains_any(
        lower,
        &["真实执行", "立即执行", "直接执行", "dry_run=false", "dry_run: false", "--execute"],
    );
    let dry_run = !explicit_execute;

    // 1. 打开网页 URL
    if let Some(url) = extract_http_url_in_text(text) {
        if contains_any(lower, &["打开", "访问", "浏览", "open_url", "open url", "网页", "链接"])
        {
            return Some(json!({
                "kind": "open_url",
                "url": url,
                "dry_run": dry_run,
                "reason": "Personal Bot 路由打开网页链接",
            }));
        }
    } else if contains_any(lower, &["打开网页", "打开链接", "open_url", "open url"]) {
        return Some(json!({
            "kind": "open_url",
            "url": "https://example.com",
            "dry_run": true,
            "reason": "Personal Bot 路由打开网页预览",
        }));
    }

    // 2. 聚焦/切换应用
    if contains_any(
        lower,
        &["聚焦应用", "切换应用", "切换到应用", "激活应用", "打开应用", "focus_app", "focus app"],
    ) {
        let app = extract_focus_app_target(text).unwrap_or_else(|| "Finder".to_string());
        return Some(json!({
            "kind": "focus_app",
            "app_name_or_bundle_id": app,
            "dry_run": dry_run,
            "reason": "Personal Bot 路由聚焦桌面应用",
        }));
    }

    // 3. 预览点击 / 点击元素 / 点击坐标
    let is_click_intent = contains_any(lower, &["预览点击", "模拟点击", "click_element", "click_point"])
        || (contains_any(lower, &["点击", "click"])
            && contains_any(lower, &["#", "mark", "按钮", "元素", "坐标", "预览", "桌面"]));
    if is_click_intent {
        if let Some(mark_id) = extract_mark_id_in_text(text) {
            return Some(json!({
                "kind": "click_element",
                "mark_id": mark_id,
                "dry_run": dry_run,
                "reason": format!("Personal Bot 路由点击元素 #{mark_id}"),
            }));
        }
        if let Some((x, y)) = extract_point_coords_in_text(text) {
            return Some(json!({
                "kind": "click_point",
                "x": x,
                "y": y,
                "dry_run": dry_run,
                "reason": format!("Personal Bot 路由点击坐标 ({x}, {y})"),
            }));
        }
        return Some(json!({
            "kind": "click_element",
            "mark_id": 1,
            "dry_run": dry_run,
            "reason": "Personal Bot 路由预览点击首个元素 #1",
        }));
    }

    // 4. 桌面文本输入
    if contains_any(lower, &["桌面输入", "type_text", "输入文本"]) {
        let content = extract_quoted_or_tail(text).unwrap_or_else(|| text.to_string());
        return Some(json!({
            "kind": "type_text",
            "text": content,
            "dry_run": dry_run,
            "reason": "Personal Bot 路由桌面输入文本",
        }));
    }

    // 5. 快捷键
    if contains_any(lower, &["快捷键", "hotkey"]) {
        let keys = extract_quoted_or_tail(text)
            .map(|s| {
                s.split(['+', ' ', ','])
                    .map(str::trim)
                    .filter(|t| !t.is_empty())
                    .map(ToOwned::to_owned)
                    .collect::<Vec<_>>()
            })
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| vec!["cmd".to_string(), "k".to_string()]);
        return Some(json!({
            "kind": "hotkey",
            "keys": keys,
            "dry_run": dry_run,
            "reason": "Personal Bot 路由触发桌面快捷键",
        }));
    }

    None
}

fn extract_http_url_in_text(text: &str) -> Option<String> {
    for raw_tok in text.split_whitespace() {
        let tok = raw_tok.trim_matches(|c: char| {
            matches!(
                c,
                '"' | '\'' | '`' | '，' | ',' | '。' | '；' | ';' | '(' | ')' | '[' | ']' | '<' | '>'
            )
        });
        if tok.starts_with("https://") || tok.starts_with("http://") {
            return Some(tok.to_string());
        }
    }
    None
}

fn extract_focus_app_target(text: &str) -> Option<String> {
    if let Some(quoted) = extract_quoted_or_tail(text) {
        return Some(quoted);
    }
    for kw in [
        "聚焦应用",
        "切换应用",
        "切换到应用",
        "激活应用",
        "打开应用",
        "focus_app",
        "focus app",
    ] {
        if let Some(pos) = text.to_ascii_lowercase().find(kw) {
            let tail = text[pos + kw.len()..].trim_start_matches([':', '：', ' ']);
            if let Some(tok) = tail
                .split(|c: char| {
                    c.is_whitespace() || matches!(c, '，' | ',' | '。' | '；' | ';')
                })
                .find(|s| !s.is_empty())
            {
                return Some(tok.to_string());
            }
        }
    }
    None
}

fn extract_mark_id_in_text(text: &str) -> Option<u32> {
    let bytes = text.as_bytes();
    for (idx, &b) in bytes.iter().enumerate() {
        if b == b'#' {
            let digits: String = text[idx + 1..]
                .chars()
                .take_while(|c| c.is_ascii_digit())
                .collect();
            if let Ok(n) = digits.parse::<u32>() {
                if n > 0 {
                    return Some(n);
                }
            }
        }
    }
    let lower = text.to_ascii_lowercase();
    if let Some(pos) = lower.find("mark") {
        let rest = lower[pos + 4..].trim_start_matches(['_', '-', ':', ' ']);
        let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        if let Ok(n) = digits.parse::<u32>() {
            if n > 0 {
                return Some(n);
            }
        }
    }
    None
}

fn extract_point_coords_in_text(text: &str) -> Option<(f64, f64)> {
    let mut nums: Vec<f64> = Vec::new();
    let mut cur = String::new();
    for ch in text.chars() {
        if ch.is_ascii_digit() || ch == '.' {
            cur.push(ch);
        } else if !cur.is_empty() {
            if let Ok(v) = cur.parse::<f64>() {
                nums.push(v);
                if nums.len() == 2 {
                    return Some((nums[0], nums[1]));
                }
            }
            cur.clear();
        }
    }
    if !cur.is_empty() {
        if let Ok(v) = cur.parse::<f64>() {
            nums.push(v);
        }
    }
    if nums.len() >= 2 {
        Some((nums[0], nums[1]))
    } else {
        None
    }
}

// ==================== PersonalBotEngine 核心编排器 ====================

/// Personal Bot 双轨大脑协调与工具调度执行器
#[derive(Clone)]
pub struct PersonalBotEngine {
    bot_memory: BotMemoryStore,
    http_client: reqwest::Client,
}

impl PersonalBotEngine {
    /// 构建 Personal Bot 引擎实例（绑定记忆存储与共享 TLS HTTP 客户端）
    pub fn new(bot_memory: BotMemoryStore) -> Self {
        let http_client = reqwest::Client::builder()
            .timeout(Duration::from_secs(BRAIN_CALL_TIMEOUT_SECS))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self {
            bot_memory,
            http_client,
        }
    }

    /// 执行一次完整的 Personal Bot 对话编排（持久化用户/助手消息 + 广播 `event.bot_message`）
    pub async fn chat(
        &self,
        core: &Arc<DaemonCore>,
        race_mgr: &Arc<RaceManager>,
        message: &str,
        source: &str,
        provider_override: Option<BotBrainProviderKind>,
        runtime_api_key: Option<&str>,
    ) -> Result<BotChatResult, BotEngineError> {
        let trimmed_msg = message.trim();
        if trimmed_msg.is_empty() {
            return Err(BotEngineError::Invalid("对话消息不能为空".to_string()));
        }
        let normalized_source = normalize_source(source);

        // 1. 初始化/加载 SOUL.md、MEMORY.md 与大脑配置
        let docs = self.bot_memory.get_memory()?;
        let mut config = self.bot_memory.get_config()?;
        if let Some(override_provider) = provider_override {
            config.provider = override_provider;
        }

        // 2. 读取历史对话（在写入本条用户消息前读取，避免重复注入当前条）
        let history = core
            .store
            .list_bot_messages(HISTORY_CONTEXT_LIMIT)
            .unwrap_or_default();

        // 3. 持久落盘并实时广播用户消息
        let user_message = BotMessage {
            id: format!("bot-msg-{}", Uuid::new_v4()),
            role: BotMessageRole::User,
            content: trimmed_msg.to_string(),
            source: normalized_source.clone(),
            tool_calls: Vec::new(),
            created_at: now_ms(),
        };
        core.store.insert_bot_message(&user_message)?;
        core.registry
            .broadcast_event(events::BOT_MESSAGE, &user_message);

        // 4. 运行双轨大脑多步工具编排（含安全降级保护）
        let (reply_text, tool_calls, provider_used) = self
            .run_orchestration_loop(
                core,
                race_mgr,
                &config,
                &docs,
                &history,
                trimmed_msg,
                runtime_api_key,
            )
            .await?;

        // 5. 持久落盘并实时广播 Personal Bot 助手回复
        let assistant_ts = now_ms().max(user_message.created_at + 1);
        let assistant_message = BotMessage {
            id: format!("bot-msg-{}", Uuid::new_v4()),
            role: BotMessageRole::Assistant,
            content: reply_text,
            source: normalized_source,
            tool_calls: tool_calls.clone(),
            created_at: assistant_ts,
        };
        core.store.insert_bot_message(&assistant_message)?;
        core.registry
            .broadcast_event(events::BOT_MESSAGE, &assistant_message);

        Ok(BotChatResult {
            user_message,
            assistant_message,
            tool_calls,
            provider_used,
        })
    }

    #[allow(clippy::too_many_arguments)]
    async fn run_orchestration_loop(
        &self,
        core: &Arc<DaemonCore>,
        race_mgr: &Arc<RaceManager>,
        config: &BotBrainConfig,
        docs: &BotMemoryDocs,
        history: &[BotMessage],
        user_message: &str,
        runtime_api_key: Option<&str>,
    ) -> Result<(String, Vec<BotToolCallRecord>, String), BotEngineError> {
        // 如果配置为 LocalCli 但本机未安装对应二进制，或配置了需 Key 的 HTTP 厂商但未设置 Key，
        // 自动安全降级至内置 Deterministic 路由器确保永远可用。
        match self.resolve_execution_mode(config, runtime_api_key) {
            ExecutionMode::Deterministic(reason) => {
                let (reply, records) = self
                    .run_deterministic(core, race_mgr, docs, user_message, reason.as_deref())
                    .await;
                let provider_label = match reason {
                    Some(r) => format!("deterministic (fallback: {r})"),
                    None => "deterministic".to_string(),
                };
                Ok((reply, records, provider_label))
            }
            ExecutionMode::Track(provider_label) => {
                let tools = tool_definitions();
                let system_prompt = build_bot_system_prompt(docs, &tools);
                let mut turns = build_initial_turns(history, user_message);
                let mut all_records = Vec::new();
                let max_steps = config.max_tool_steps.clamp(1, 20);
                let mut last_final_reply: Option<String> = None;

                for step_idx in 0..max_steps {
                    let raw = self
                        .invoke_brain_once(config, &system_prompt, &turns, runtime_api_key)
                        .await?;
                    let plan = parse_bot_plan_response(&raw);

                    if plan.tool_calls.is_empty() {
                        let reply = plan
                            .final_reply
                            .or(plan.thought)
                            .unwrap_or_else(|| raw.trim().to_string());
                        return Ok((reply, all_records, provider_label));
                    }

                    let mut step_observations = Vec::new();
                    for call in &plan.tool_calls {
                        let (record, raw_json) =
                            execute_tool_call(core, race_mgr, &call.tool_name, &call.arguments)
                                .await;
                        step_observations.push(json!({
                            "tool_name": record.tool_name,
                            "success": record.success,
                            "output_summary": record.output_summary,
                            "data": raw_json,
                        }));
                        all_records.push(record);
                    }

                    if let Some(reply) = plan.final_reply.filter(|s| !s.trim().is_empty()) {
                        last_final_reply = Some(reply);
                    }

                    turns.push(BotPromptTurn {
                        role: BotMessageRole::Assistant,
                        content: raw,
                    });

                    let obs_json = serde_json::to_string_pretty(&step_observations)
                        .unwrap_or_else(|_| "[]".to_string());
                    let next_prompt = if step_idx + 1 == max_steps {
                        format!(
                            "工具执行结果如下（已达最大工具轮次，请直接给出 `tool_calls: []` 与最终中文 `final_reply`）：\n```json\n{obs_json}\n```"
                        )
                    } else {
                        format!(
                            "工具执行结果如下，请基于实测结果决定继续调用工具或给出最终中文 `final_reply`：\n```json\n{obs_json}\n```"
                        )
                    };
                    turns.push(BotPromptTurn {
                        role: BotMessageRole::Tool,
                        content: next_prompt,
                    });
                }

                let fallback_reply = last_final_reply.unwrap_or_else(|| {
                    render_deterministic_reply(user_message, &all_records, &[], docs, None)
                });
                Ok((fallback_reply, all_records, provider_label))
            }
        }
    }

    fn resolve_execution_mode(
        &self,
        config: &BotBrainConfig,
        runtime_api_key: Option<&str>,
    ) -> ExecutionMode {
        match config.provider {
            BotBrainProviderKind::Deterministic => ExecutionMode::Deterministic(None),
            BotBrainProviderKind::LocalCli => {
                let agent = config.cli_agent.unwrap_or(AgentKind::Claude);
                let Ok(spec) = build_local_cli_command_spec(agent, config.model.as_deref(), "") else {
                    return ExecutionMode::Deterministic(Some("unsupported_cli_agent".to_string()));
                };
                if agent_tracker::find_executable_in_path(&spec.program).is_none() {
                    return ExecutionMode::Deterministic(Some(format!(
                        "local_cli_{}_not_installed",
                        spec.program
                    )));
                }
                ExecutionMode::Track(format!("local_cli:{}", spec.program))
            }
            BotBrainProviderKind::Anthropic => {
                if resolve_api_key(config, runtime_api_key, &["ANTHROPIC_API_KEY"]).is_none() {
                    return ExecutionMode::Deterministic(Some("missing_anthropic_api_key".to_string()));
                }
                ExecutionMode::Track("anthropic".to_string())
            }
            BotBrainProviderKind::Gemini => {
                if resolve_api_key(config, runtime_api_key, &["GEMINI_API_KEY", "GOOGLE_API_KEY"])
                    .is_none()
                {
                    return ExecutionMode::Deterministic(Some("missing_gemini_api_key".to_string()));
                }
                ExecutionMode::Track("gemini".to_string())
            }
            BotBrainProviderKind::Ollama => ExecutionMode::Track("ollama".to_string()),
            BotBrainProviderKind::CustomHttp => {
                if config.api_base_url.is_none()
                    && resolve_api_key(config, runtime_api_key, &["OPENROUTER_API_KEY"]).is_none()
                {
                    return ExecutionMode::Deterministic(Some("missing_custom_http_config".to_string()));
                }
                ExecutionMode::Track("custom_http".to_string())
            }
        }
    }

    async fn run_deterministic(
        &self,
        core: &Arc<DaemonCore>,
        race_mgr: &Arc<RaceManager>,
        docs: &BotMemoryDocs,
        user_message: &str,
        fallback_reason: Option<&str>,
    ) -> (String, Vec<BotToolCallRecord>) {
        let planned = plan_deterministic_actions(user_message);
        let mut records = Vec::with_capacity(planned.len());
        let mut raw_outputs = Vec::with_capacity(planned.len());

        for call in planned {
            let (rec, raw_val) =
                execute_tool_call(core, race_mgr, &call.tool_name, &call.arguments).await;
            records.push(rec);
            raw_outputs.push(raw_val);
        }

        let reply =
            render_deterministic_reply(user_message, &records, &raw_outputs, docs, fallback_reason);
        (reply, records)
    }

    async fn invoke_brain_once(
        &self,
        config: &BotBrainConfig,
        system_prompt: &str,
        turns: &[BotPromptTurn],
        runtime_api_key: Option<&str>,
    ) -> Result<String, BotEngineError> {
        match config.provider {
            BotBrainProviderKind::LocalCli => {
                let agent = config.cli_agent.unwrap_or(AgentKind::Claude);
                let flat_prompt = render_flat_cli_prompt(system_prompt, turns);
                let spec = build_local_cli_command_spec(
                    agent,
                    config.model.as_deref(),
                    &flat_prompt,
                )?;
                run_local_cli_command(&spec).await
            }
            BotBrainProviderKind::Anthropic => {
                let api_key = resolve_api_key(config, runtime_api_key, &["ANTHROPIC_API_KEY"])
                    .ok_or_else(|| {
                        BotEngineError::Provider(
                            "未检测到 Anthropic API Key，请设置 ANTHROPIC_API_KEY 或配置 api_key_env"
                                .to_string(),
                        )
                    })?;
                let model = config
                    .model
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or(DEFAULT_ANTHROPIC_MODEL);
                let url = build_anthropic_url(config.api_base_url.as_deref());
                let body = build_anthropic_request(model, system_prompt, turns);
                let resp = self
                    .http_client
                    .post(&url)
                    .header("x-api-key", api_key)
                    .header("anthropic-version", "2023-06-01")
                    .json(&body)
                    .send()
                    .await?;
                let status = resp.status();
                let resp_json: Value = resp.json().await?;
                if !status.is_success() {
                    return Err(BotEngineError::Provider(format!(
                        "Anthropic HTTP {status}: {resp_json}"
                    )));
                }
                parse_anthropic_response(&resp_json)
            }
            BotBrainProviderKind::Gemini => {
                let api_key =
                    resolve_api_key(config, runtime_api_key, &["GEMINI_API_KEY", "GOOGLE_API_KEY"])
                        .ok_or_else(|| {
                            BotEngineError::Provider(
                                "未检测到 Gemini API Key，请设置 GEMINI_API_KEY 或配置 api_key_env"
                                    .to_string(),
                            )
                        })?;
                let model = config
                    .model
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or(DEFAULT_GEMINI_MODEL);
                let url = build_gemini_url(config.api_base_url.as_deref(), model);
                let body = build_gemini_request(system_prompt, turns);
                let resp = self
                    .http_client
                    .post(&url)
                    .header("x-goog-api-key", api_key)
                    .json(&body)
                    .send()
                    .await?;
                let status = resp.status();
                let resp_json: Value = resp.json().await?;
                if !status.is_success() {
                    return Err(BotEngineError::Provider(format!(
                        "Gemini HTTP {status}: {resp_json}"
                    )));
                }
                parse_gemini_response(&resp_json)
            }
            BotBrainProviderKind::Ollama => {
                let model = config
                    .model
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or(DEFAULT_OLLAMA_MODEL);
                let url = build_ollama_url(config.api_base_url.as_deref());
                let body = build_ollama_request(model, system_prompt, turns);
                let resp = self.http_client.post(&url).json(&body).send().await?;
                let status = resp.status();
                let resp_json: Value = resp.json().await?;
                if !status.is_success() {
                    return Err(BotEngineError::Provider(format!(
                        "Ollama HTTP {status}: {resp_json}"
                    )));
                }
                parse_ollama_response(&resp_json)
            }
            BotBrainProviderKind::CustomHttp => {
                let model = config
                    .model
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or(DEFAULT_CUSTOM_HTTP_MODEL);
                let url = build_custom_http_url(config.api_base_url.as_deref());
                let body = build_custom_http_request(model, system_prompt, turns);
                let mut req = self.http_client.post(&url).json(&body);
                if let Some(api_key) =
                    resolve_api_key(config, runtime_api_key, &["OPENROUTER_API_KEY"])
                {
                    req = req.bearer_auth(api_key);
                }
                let resp = req.send().await?;
                let status = resp.status();
                let resp_json: Value = resp.json().await?;
                if !status.is_success() {
                    return Err(BotEngineError::Provider(format!(
                        "CustomHttp HTTP {status}: {resp_json}"
                    )));
                }
                parse_custom_http_response(&resp_json)
            }
            BotBrainProviderKind::Deterministic => Err(BotEngineError::Invalid(
                "Deterministic 模式不应进入远程/CLI 推理通道".to_string(),
            )),
        }
    }
}

enum ExecutionMode {
    Deterministic(Option<String>),
    Track(String),
}

fn normalize_source(source: &str) -> String {
    let trimmed = source.trim();
    if trimmed.is_empty() {
        "app".to_string()
    } else {
        trimmed.to_string()
    }
}

fn resolve_api_key(
    config: &BotBrainConfig,
    runtime_api_key: Option<&str>,
    fallback_envs: &[&str],
) -> Option<String> {
    if let Some(rt) = runtime_api_key.map(str::trim).filter(|s| !s.is_empty()) {
        return Some(rt.to_string());
    }
    if let Some(env_name) = config
        .api_key_env
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if let Ok(val) = std::env::var(env_name) {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
        return None;
    }
    for env_name in fallback_envs {
        if let Ok(val) = std::env::var(env_name) {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

fn build_initial_turns(history: &[BotMessage], user_message: &str) -> Vec<BotPromptTurn> {
    let mut turns = Vec::with_capacity(history.len() + 1);
    for msg in history {
        turns.push(BotPromptTurn {
            role: msg.role,
            content: msg.content.clone(),
        });
    }
    turns.push(BotPromptTurn {
        role: BotMessageRole::User,
        content: user_message.to_string(),
    });
    turns
}

async fn run_local_cli_command(spec: &LocalCliCommandSpec) -> Result<String, BotEngineError> {
    let mut cmd = TokioCommand::new(&spec.program);
    cmd.args(&spec.args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if spec.stdin_prompt.is_some() {
        cmd.stdin(Stdio::piped());
    } else {
        cmd.stdin(Stdio::null());
    }

    let mut child = cmd.spawn().map_err(|e| {
        BotEngineError::Provider(format!("启动本地 CLI `{}` 失败: {e}", spec.program))
    })?;

    if let Some(ref input) = spec.stdin_prompt {
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(input.as_bytes()).await;
            let _ = stdin.shutdown().await;
        }
    }

    let output = tokio::time::timeout(
        Duration::from_secs(BRAIN_CALL_TIMEOUT_SECS),
        child.wait_with_output(),
    )
    .await
    .map_err(|_| {
        BotEngineError::Provider(format!(
            "本地 CLI `{}` 推理超时（>{BRAIN_CALL_TIMEOUT_SECS}s）",
            spec.program
        ))
    })?
    .map_err(|e| BotEngineError::Provider(format!("等待本地 CLI `{}` 失败: {e}", spec.program)))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        return Err(BotEngineError::Provider(format!(
            "本地 CLI `{}` 执行失败 ({}): {}",
            spec.program,
            output.status,
            if stderr.is_empty() { stdout } else { stderr }
        )));
    }

    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if stdout.is_empty() {
        return Err(BotEngineError::Provider(format!(
            "本地 CLI `{}` 未返回任何输出",
            spec.program
        )));
    }
    Ok(stdout)
}

// ==================== 10 大结构化工具真实执行器 ====================

async fn execute_tool_call(
    core: &Arc<DaemonCore>,
    race_mgr: &Arc<RaceManager>,
    tool_name: &str,
    arguments: &Value,
) -> (BotToolCallRecord, Value) {
    let started = Instant::now();
    let args_json = serde_json::to_string(arguments).unwrap_or_else(|_| "{}".to_string());
    let outcome = dispatch_tool(core, race_mgr, tool_name, arguments).await;
    let duration_ms = started.elapsed().as_millis() as u64;

    match outcome {
        Ok((summary, raw_val)) => (
            BotToolCallRecord {
                id: format!("bot-tc-{}", Uuid::new_v4()),
                tool_name: tool_name.to_string(),
                arguments_json: args_json,
                output_summary: summary,
                success: true,
                duration_ms,
            },
            raw_val,
        ),
        Err(err_msg) => (
            BotToolCallRecord {
                id: format!("bot-tc-{}", Uuid::new_v4()),
                tool_name: tool_name.to_string(),
                arguments_json: args_json,
                output_summary: err_msg.clone(),
                success: false,
                duration_ms,
            },
            json!({ "error": err_msg }),
        ),
    }
}

async fn dispatch_tool(
    core: &Arc<DaemonCore>,
    race_mgr: &Arc<RaceManager>,
    tool_name: &str,
    arguments: &Value,
) -> Result<(String, Value), String> {
    match tool_name {
        "list_repos" => {
            let repos = core.store.list_repos().map_err(|e| e.to_string())?;
            let summary = if repos.is_empty() {
                "当前暂无已纳管仓库".to_string()
            } else {
                let names: Vec<String> = repos
                    .iter()
                    .map(|r| format!("{}({})", r.name, r.default_branch))
                    .collect();
                format!("共 {} 个已纳管仓库: {}", repos.len(), names.join(", "))
            };
            Ok((summary, json!({ "count": repos.len(), "repos": repos })))
        }
        "list_worktrees" => {
            let repo_id = arg_str(arguments, &["repo_id"]);
            let include_archived = arguments
                .get("include_archived")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let worktrees = core
                .store
                .list_worktrees(repo_id.as_deref(), include_archived)
                .map_err(|e| e.to_string())?;
            let (metrics_map, _) = core.sample_metrics_snapshot(false);

            let mut items = Vec::with_capacity(worktrees.len());
            for wt in &worktrees {
                let sess = core
                    .store
                    .get_latest_session_for_worktree(&wt.id)
                    .map_err(|e| e.to_string())?;
                let metrics = metrics_map.get(&wt.id);
                let cost = if let Some(ref s) = sess {
                    core.store
                        .get_session_cost(&s.id)
                        .map_err(|e| e.to_string())?
                } else {
                    None
                };
                items.push(json!({
                    "worktree_id": wt.id,
                    "repo_id": wt.repo_id,
                    "name": wt.name,
                    "branch": wt.branch,
                    "allocated_port": wt.allocated_port,
                    "status": wt.status,
                    "session_id": sess.as_ref().map(|s| &s.id),
                    "agent_kind": sess.as_ref().map(|s| s.agent_kind),
                    "state": sess.as_ref().map(|s| s.state),
                    "rss_bytes": metrics.map(|m| m.total_rss_bytes).or_else(|| sess.as_ref().map(|s| s.last_rss_bytes)).unwrap_or(0),
                    "listening_ports": metrics.map(|m| m.listening_ports.clone()).unwrap_or_default(),
                    "estimated_cost_usd": cost.as_ref().map(|c| c.estimated_cost_usd).unwrap_or(0.0),
                }));
            }
            let summary = format!("共 {} 个 Worktree", items.len());
            Ok((summary, json!({ "count": items.len(), "worktrees": items })))
        }
        "create_worktree" => {
            let repo_id = resolve_single_repo_id(core, arg_str(arguments, &["repo_id"]))?;
            let name = arg_str(arguments, &["name"])
                .ok_or_else(|| "create_worktree 缺少必填参数 name".to_string())?;
            let base_ref = arg_str(arguments, &["base_ref"]);
            let prompt = arg_str(arguments, &["prompt"]);
            let preset_id = arg_str(arguments, &["preset_id"]);
            let agent_kind = arguments
                .get("agent_kind")
                .and_then(|v| serde_json::from_value::<AgentKind>(v.clone()).ok())
                .unwrap_or(AgentKind::Shell);

            let (wt, sess) = core
                .create_worktree_with_preset_session(
                    &repo_id,
                    &name,
                    base_ref.as_deref(),
                    agent_kind,
                    None,
                    prompt.as_deref(),
                    None,
                    preset_id.as_deref(),
                )
                .await
                .map_err(|e| e.to_string())?;
            let summary = format!(
                "已创建 Worktree {} ({}, port={}) 并启动会话 {}",
                wt.name, wt.id, wt.allocated_port, sess.id
            );
            Ok((summary, json!({ "worktree": wt, "session": sess })))
        }
        "queue_prompt" => {
            let prompt_text = arg_str(arguments, &["prompt_text", "prompt"])
                .ok_or_else(|| "queue_prompt 缺少必填参数 prompt_text".to_string())?;
            let dispatch_if_idle = arguments
                .get("dispatch_if_idle")
                .and_then(|v| v.as_bool())
                .unwrap_or(true);

            let session_id = if let Some(sid) = arg_str(arguments, &["session_id"]) {
                sid
            } else if let Some(wid) = arg_str(arguments, &["worktree_id"]) {
                core.store
                    .get_latest_session_for_worktree(&wid)
                    .map_err(|e| e.to_string())?
                    .ok_or_else(|| format!("Worktree {wid} 没有可排队会话"))?
                    .id
            } else {
                let live = core.store.list_live_sessions().map_err(|e| e.to_string())?;
                if live.len() == 1 {
                    live[0].id.clone()
                } else {
                    return Err(format!(
                        "请指定 session_id 或 worktree_id（当前存在 {} 个活跃会话）",
                        live.len()
                    ));
                }
            };

            let (item, immediate) = core
                .enqueue_session_prompt(&session_id, &prompt_text, dispatch_if_idle)
                .await
                .map_err(|e| e.to_string())?;
            let summary = if immediate {
                format!("会话 {session_id} 当前空闲，已立即直发指令")
            } else {
                format!(
                    "已加入会话 {session_id} Steering Queue（position={}）",
                    item.position
                )
            };
            Ok((
                summary,
                json!({ "item": item, "dispatched_immediately": immediate }),
            ))
        }
        "scan_conflicts" => {
            let repo_id_opt = arg_str(arguments, &["repo_id"]);
            let mut reports: Vec<ConflictRadarReport> = Vec::new();
            if let Some(repo_id) = repo_id_opt {
                let _repo = core
                    .store
                    .get_repo(&repo_id)
                    .map_err(|e| e.to_string())?
                    .ok_or_else(|| format!("仓库 {repo_id} 不存在"))?;
                let wts = core
                    .store
                    .list_worktrees(Some(&repo_id), false)
                    .map_err(|e| e.to_string())?;
                reports.push(
                    worktree_engine::scan_conflict_radar(&repo_id, &wts)
                        .map_err(|e| e.to_string())?,
                );
            } else {
                let repos = core.store.list_repos().map_err(|e| e.to_string())?;
                let all_wts = core
                    .store
                    .list_worktrees(None, false)
                    .map_err(|e| e.to_string())?;
                for repo in repos {
                    let repo_wts: Vec<_> = all_wts
                        .iter()
                        .filter(|w| w.repo_id == repo.id)
                        .cloned()
                        .collect();
                    reports.push(
                        worktree_engine::scan_conflict_radar(&repo.id, &repo_wts)
                            .map_err(|e| e.to_string())?,
                    );
                }
            }
            let total_conflicts: usize = reports.iter().map(|r| r.conflicts.len()).sum();
            let scanned_wts: usize = reports.iter().map(|r| r.scanned_worktrees).sum();
            let summary = format!(
                "已扫描 {} 个仓库、{} 个活跃 Worktree，检出 {} 处跨分支同文件冲突",
                reports.len(),
                scanned_wts,
                total_conflicts
            );
            Ok((
                summary,
                json!({
                    "total_conflicts": total_conflicts,
                    "scanned_worktrees": scanned_wts,
                    "reports": reports,
                }),
            ))
        }
        "memory_and_cost_report" => {
            let (by_wt, mem_summary) = core.sample_metrics_snapshot(false);
            let cost_summary = core.store.get_cost_summary().map_err(|e| e.to_string())?;
            let wasted_mcp_bytes: u64 = mem_summary
                .duplicate_mcp_groups
                .iter()
                .map(|g| g.wasted_rss_bytes)
                .sum();
            let summary = format!(
                "Daemon RSS={}, 活跃 Worktree RSS={}, 重复 MCP 分组={} (可节省 {}), 累计费用=${:.4} (In={}, Out={}, Cache={})",
                format_bytes_compact(mem_summary.daemon_rss_bytes),
                format_bytes_compact(mem_summary.total_worktrees_rss_bytes),
                mem_summary.duplicate_mcp_groups.len(),
                format_bytes_compact(wasted_mcp_bytes),
                cost_summary.total_cost_usd,
                cost_summary.total_input_tokens,
                cost_summary.total_output_tokens,
                cost_summary.total_cache_read_tokens,
            );
            Ok((
                summary,
                json!({
                    "memory": mem_summary,
                    "active_worktree_metrics_count": by_wt.len(),
                    "wasted_mcp_rss_bytes": wasted_mcp_bytes,
                    "cost": cost_summary,
                }),
            ))
        }
        "create_checkpoint" => {
            let worktree_id = resolve_single_worktree_id(
                core,
                arg_str(arguments, &["worktree_id"]),
            )?;
            let label = arg_str(arguments, &["label"]);
            let cp = core
                .create_checkpoint(&worktree_id, label.as_deref(), CheckpointTrigger::Manual)
                .map_err(|e| e.to_string())?;
            let summary = format!(
                "已为 Worktree {} 创建零污染快照 #{} ({}) [{}]",
                cp.worktree_id, cp.seq, cp.label, cp.id
            );
            Ok((summary, json!({ "checkpoint": cp })))
        }
        "suspend_idle" => {
            let repo_id_filter = arg_str(arguments, &["repo_id"]);
            let force = arguments
                .get("force")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let sessions = core.store.list_live_sessions().map_err(|e| e.to_string())?;

            let mut suspended_ids = Vec::new();
            let mut blocked = Vec::new();
            let mut skipped_busy = 0usize;

            for sess in sessions {
                if let Some(ref filter_rid) = repo_id_filter {
                    let belongs = core
                        .store
                        .get_worktree(&sess.worktree_id)
                        .ok()
                        .flatten()
                        .is_some_and(|w| &w.repo_id == filter_rid);
                    if !belongs {
                        continue;
                    }
                }
                let live_state = core
                    .agent_tracker
                    .get_session_state(&sess.id)
                    .unwrap_or(sess.state);
                if live_state == AgentState::Suspended {
                    continue;
                }
                if !matches!(live_state, AgentState::Idle | AgentState::Done) {
                    skipped_busy += 1;
                    continue;
                }
                match core.agent_tracker.suspend_session(&sess.id, force) {
                    Ok(outcome) if outcome.suspended => {
                        suspended_ids.push(sess.id);
                    }
                    Ok(outcome) => {
                        blocked.push(json!({
                            "session_id": sess.id,
                            "active_ports": outcome.active_ports,
                            "reason": outcome.blocked_reason,
                        }));
                    }
                    Err(err) => {
                        blocked.push(json!({
                            "session_id": sess.id,
                            "reason": err.to_string(),
                        }));
                    }
                }
            }
            let summary = format!(
                "已安全休眠 {} 个空闲会话，跳过 {} 个运行中会话，拦截 {} 个含活跃端口会话",
                suspended_ids.len(),
                skipped_busy,
                blocked.len()
            );
            Ok((
                summary,
                json!({
                    "suspended_session_ids": suspended_ids,
                    "blocked_sessions": blocked,
                    "skipped_busy_count": skipped_busy,
                }),
            ))
        }
        "save_memory" => {
            let entry = arg_str(arguments, &["entry", "content", "note"])
                .ok_or_else(|| "save_memory 缺少必填参数 entry".to_string())?;
            let (added, msg, docs) = core
                .bot_memory
                .append_memory_entry(&entry)
                .map_err(|e| e.to_string())?;
            Ok((
                msg,
                json!({
                    "added": added,
                    "entry": entry,
                    "memory_path": core.bot_memory.memory_path().to_string_lossy(),
                    "updated_at": docs.updated_at,
                }),
            ))
        }
        "create_race" => {
            let repo_id = resolve_single_repo_id(core, arg_str(arguments, &["repo_id"]))?;
            let prompt_text = arg_str(arguments, &["prompt_text", "prompt"])
                .ok_or_else(|| "create_race 缺少必填参数 prompt_text".to_string())?;
            let base_ref = arg_str(arguments, &["base_ref"]);
            let verify_cmd = arg_str(arguments, &["verify_cmd"]);
            let agents: Vec<AgentKind> = arguments
                .get("agents")
                .and_then(|v| serde_json::from_value::<Vec<AgentKind>>(v.clone()).ok())
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| vec![AgentKind::Claude, AgentKind::Gemini]);

            let race = race_mgr
                .create_race(
                    &repo_id,
                    &prompt_text,
                    base_ref.as_deref(),
                    &agents,
                    verify_cmd.as_deref(),
                )
                .await
                .map_err(|e| e.to_string())?;
            let summary = format!(
                "已发起多 Agent 赛马 {}（共 {} 个参赛分支，基准 {}）",
                race.id,
                race.entries.len(),
                race.base_ref
            );
            Ok((summary, json!({ "race": race })))
        }
        "dive_observe" => {
            let include_screenshot = arguments
                .get("include_screenshot")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let annotate_set_of_mark = arguments
                .get("annotate_set_of_mark")
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            let max_elements = arguments
                .get("max_elements")
                .and_then(|v| v.as_u64())
                .unwrap_or(60);

            let res = core
                .dive_observe(include_screenshot, annotate_set_of_mark, max_elements, 20_000)
                .await?;
            let app = res["active_app_name"]
                .as_str()
                .or_else(|| res["activeAppName"].as_str())
                .unwrap_or("Unknown");
            let win = res["window_title"]
                .as_str()
                .or_else(|| res["windowTitle"].as_str())
                .unwrap_or("");
            let elem_count = res["elements_count"]
                .as_u64()
                .or_else(|| res["elements"].as_array().map(|a| a.len() as u64))
                .unwrap_or(0);
            let summary = if win.is_empty() {
                format!("已抓取前台应用 {app}（{elem_count} 个 Set-of-Mark UI 元素）")
            } else {
                format!("已抓取 {app}「{win}」（{elem_count} 个 Set-of-Mark UI 元素）")
            };
            Ok((summary, res))
        }
        "dive_action" => {
            let dry_run = arguments
                .get("dry_run")
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            let allow_high_risk = arguments
                .get("allow_high_risk")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);

            let action = if let Some(inner) = arguments.get("action").filter(|v| v.is_object()) {
                inner.clone()
            } else {
                let kind = arg_str(arguments, &["kind"])
                    .ok_or_else(|| "dive_action 缺少必填参数 kind".to_string())?;
                json!({
                    "kind": kind,
                    "mark_id": arguments.get("mark_id").and_then(|v| v.as_u64()),
                    "x": arguments.get("x").and_then(|v| v.as_f64()),
                    "y": arguments.get("y").and_then(|v| v.as_f64()),
                    "text": arg_str(arguments, &["text"]),
                    "keys": arguments.get("keys").cloned(),
                    "delta_x": arguments.get("delta_x").and_then(|v| v.as_f64()),
                    "delta_y": arguments.get("delta_y").and_then(|v| v.as_f64()),
                    "app_name_or_bundle_id": arg_str(arguments, &["app_name_or_bundle_id", "app"]),
                    "url": arg_str(arguments, &["url"]),
                    "wait_ms": arguments.get("wait_ms").and_then(|v| v.as_u64()),
                    "reason": arg_str(arguments, &["reason"]).unwrap_or_else(|| "Personal Bot 桌面动作调度".to_string()),
                })
            };

            let res = core
                .dive_execute(action, dry_run, allow_high_risk, 25_000)
                .await?;
            let res_dry_run = res["dry_run"]
                .as_bool()
                .or_else(|| res["dryRun"].as_bool())
                .unwrap_or(dry_run);
            let executed = res["executed"].as_bool().unwrap_or(false);
            let aborted = res["aborted"].as_bool().unwrap_or(false);
            let msg = res["message"]
                .as_str()
                .or_else(|| res["summary"].as_str())
                .unwrap_or("操作已处理");
            let prefix = if aborted {
                "已急停中止"
            } else if res_dry_run {
                "Dry-Run 安全预览"
            } else if executed {
                "已执行桌面动作"
            } else {
                "动作被安全策略拦截"
            };
            let summary = format!("{prefix}: {msg}");
            Ok((summary, res))
        }
        other => Err(format!("未注册的 Personal Bot 工具: {other}")),
    }
}

fn arg_str(arguments: &Value, keys: &[&str]) -> Option<String> {
    let obj = arguments.as_object()?;
    for k in keys {
        if let Some(s) = obj.get(*k).and_then(|v| v.as_str()) {
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

fn resolve_single_repo_id(
    core: &DaemonCore,
    explicit: Option<String>,
) -> Result<String, String> {
    if let Some(id) = explicit {
        return Ok(id);
    }
    let repos = core.store.list_repos().map_err(|e| e.to_string())?;
    match repos.len() {
        1 => Ok(repos[0].id.clone()),
        0 => Err("当前尚未注册任何 Git 仓库，请先通过 repo.add 添加仓库".to_string()),
        n => Err(format!(
            "当前已注册 {n} 个仓库，请明确指定 repo_id"
        )),
    }
}

fn resolve_single_worktree_id(
    core: &DaemonCore,
    explicit: Option<String>,
) -> Result<String, String> {
    if let Some(id) = explicit {
        return Ok(id);
    }
    let wts = core
        .store
        .list_worktrees(None, false)
        .map_err(|e| e.to_string())?;
    match wts.len() {
        1 => Ok(wts[0].id.clone()),
        0 => Err("当前没有任何活跃 Worktree".to_string()),
        n => Err(format!(
            "当前存在 {n} 个活跃 Worktree，请明确指定 worktree_id"
        )),
    }
}

fn render_deterministic_reply(
    user_message: &str,
    records: &[BotToolCallRecord],
    raw_outputs: &[Value],
    docs: &BotMemoryDocs,
    fallback_reason: Option<&str>,
) -> String {
    if records.is_empty() {
        return format!(
            "你好！我是 **Keel Personal Bot**（离线协调模式）。\n\
            - 身份与记忆目录：`{}`\n\
            - 我可直接帮你调度以下能力：查询仓库与 Worktree、统计真实进程树 RSS 与重复 MCP 浪费、汇总 Token/USD 成本账单、扫描跨分支文件冲突雷达、安全休眠空闲 Agent、打零污染轮次快照、以及读写 `MEMORY.md`。\n\
            - 你可以试试说：`记住我偏好用 Rust 写核心控制面，并帮我汇报当前仓库、内存、费用与冲突雷达状态`。",
            docs.bot_dir
        );
    }

    let mut lines = Vec::new();
    if let Some(reason) = fallback_reason {
        lines.push(format!(
            "> 提示：当前大脑配置尚未就绪（`{reason}`），已自动降级为内置离线协调路由执行真实工具链。\n"
        ));
    }
    lines.push(format!("已针对你的指令「{}」完成控制面工具调度：\n", user_message.trim()));

    for (idx, rec) in records.iter().enumerate() {
        let status_tag = if rec.success { "成功" } else { "失败" };
        let detail = raw_outputs
            .get(idx)
            .map(|raw| format_tool_detail(&rec.tool_name, raw))
            .filter(|s| !s.is_empty());

        lines.push(format!(
            "- **[{}]** `{}`（{}ms）：{}",
            status_tag, rec.tool_name, rec.duration_ms, rec.output_summary
        ));
        if let Some(extra) = detail {
            lines.push(extra);
        }
    }

    lines.join("\n")
}

fn format_tool_detail(tool_name: &str, raw: &Value) -> String {
    if tool_name == "scan_conflicts" {
        if let Some(reports) = raw.get("reports").and_then(|v| v.as_array()) {
            let mut conflict_lines = Vec::new();
            for rep in reports {
                if let Some(conflicts) = rep.get("conflicts").and_then(|v| v.as_array()) {
                    for c in conflicts {
                        let file = c["file_path"].as_str().unwrap_or("-");
                        let branches = c["branches"]
                            .as_array()
                            .map(|arr| {
                                arr.iter()
                                    .filter_map(|b| b.as_str())
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            })
                            .unwrap_or_default();
                        conflict_lines.push(format!("  - 潜在冲突文件 `{file}`（分支: {branches}）"));
                    }
                }
            }
            return conflict_lines.join("\n");
        }
    } else if tool_name == "dive_observe" {
        if let Some(summary) = raw.get("summary").and_then(|v| v.as_str()).map(str::trim) {
            if !summary.is_empty() {
                let preview: Vec<String> = summary
                    .lines()
                    .take(8)
                    .map(|l| format!("  {l}"))
                    .collect();
                return preview.join("\n");
            }
        }
    } else if tool_name == "dive_action" {
        if let Some(msg) = raw
            .get("summary")
            .or_else(|| raw.get("message"))
            .and_then(|v| v.as_str())
            .map(str::trim)
        {
            if !msg.is_empty() {
                return format!("  - KeelDive 回执：{msg}");
            }
        }
    }
    String::new()
}

fn format_bytes_compact(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = 1024.0 * 1024.0;
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    let b = bytes as f64;
    if b >= GIB {
        format!("{:.2} GiB", b / GIB)
    } else if b >= MIB {
        format!("{:.2} MiB", b / MIB)
    } else if b >= KIB {
        format!("{:.1} KiB", b / KIB)
    } else {
        format!("{bytes} B")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_bot_plan_response_formats_and_fallback() {
        // 1. 标准 JSON 动作块
        let direct = r#"{
            "thought": "先查看内存与费用账单",
            "tool_calls": [
                { "tool_name": "memory_and_cost_report", "arguments": {} }
            ],
            "final_reply": ""
        }"#;
        let step1 = parse_bot_plan_response(direct);
        assert_eq!(step1.thought.as_deref(), Some("先查看内存与费用账单"));
        assert_eq!(step1.tool_calls.len(), 1);
        assert_eq!(step1.tool_calls[0].tool_name, "memory_and_cost_report");
        assert_eq!(step1.final_reply, None);

        // 2. Markdown ```json 代码块包裹 + 前后说明文字
        let fenced = r#"好的，我来为您执行工作区检查：
```json
{
  "thought": "保存偏好并扫描冲突",
  "tool_calls": [
    { "tool_name": "save_memory", "arguments": { "entry": "默认用 cargo test 验收" } },
    { "name": "scan_conflicts", "args": "{\"repo_id\":\"repo-1\"}" }
  ]
}
```
请稍候。"#;
        let step2 = parse_bot_plan_response(fenced);
        assert_eq!(step2.tool_calls.len(), 2);
        assert_eq!(step2.tool_calls[0].tool_name, "save_memory");
        assert_eq!(
            step2.tool_calls[0].arguments["entry"],
            json!("默认用 cargo test 验收")
        );
        assert_eq!(step2.tool_calls[1].tool_name, "scan_conflicts");
        assert_eq!(step2.tool_calls[1].arguments["repo_id"], json!("repo-1"));

        // 3. 最终答复模式（无 tool_calls）
        let reply_json = r#"{"thought":"已完成","tool_calls":[],"final_reply":"当前共有 1 个活跃仓库。"}"#;
        let step3 = parse_bot_plan_response(reply_json);
        assert!(step3.tool_calls.is_empty());
        assert_eq!(step3.final_reply.as_deref(), Some("当前共有 1 个活跃仓库。"));

        // 4. 纯文本容错回退
        let plain = "目前一切正常，没有检测到冲突。";
        let step4 = parse_bot_plan_response(plain);
        assert!(step4.tool_calls.is_empty());
        assert_eq!(step4.final_reply.as_deref(), Some(plain));
    }

    #[test]
    fn test_anthropic_gemini_ollama_custom_http_builders_and_parsers() {
        let turns = vec![
            BotPromptTurn {
                role: BotMessageRole::User,
                content: "汇报当前状态".to_string(),
            },
            BotPromptTurn {
                role: BotMessageRole::Assistant,
                content: "正在查询...".to_string(),
            },
            BotPromptTurn {
                role: BotMessageRole::Tool,
                content: r#"{"repos": 1}"#.to_string(),
            },
        ];

        // 1. Anthropic Messages API
        assert_eq!(
            build_anthropic_url(None),
            "https://api.anthropic.com/v1/messages"
        );
        assert_eq!(
            build_anthropic_url(Some("https://proxy.example.com/v1/")),
            "https://proxy.example.com/v1/messages"
        );
        let anth_req = build_anthropic_request("claude-sonnet-4-20250514", "系统人格", &turns);
        assert_eq!(anth_req["model"], json!("claude-sonnet-4-20250514"));
        assert_eq!(anth_req["system"], json!("系统人格"));
        assert_eq!(anth_req["messages"].as_array().unwrap().len(), 3);
        assert_eq!(anth_req["messages"][2]["role"], json!("user"));

        let anth_resp = json!({
            "content": [
                { "type": "text", "text": "{\"tool_calls\":[],\"final_reply\":\"Anthropic 已就绪\"}" }
            ]
        });
        assert_eq!(
            parse_anthropic_response(&anth_resp).unwrap(),
            r#"{"tool_calls":[],"final_reply":"Anthropic 已就绪"}"#
        );

        // 2. Google Gemini generateContent API
        assert_eq!(
            build_gemini_url(None, "gemini-2.5-flash"),
            "https://generativelanguage.googleapis.com/v1beta/models/gemini-2.5-flash:generateContent"
        );
        let gem_req = build_gemini_request("系统人格", &turns);
        assert_eq!(
            gem_req["systemInstruction"]["parts"][0]["text"],
            json!("系统人格")
        );
        assert_eq!(gem_req["contents"][0]["role"], json!("user"));
        assert_eq!(gem_req["contents"][1]["role"], json!("model"));

        let gem_resp = json!({
            "candidates": [{
                "content": {
                    "parts": [{ "text": "Gemini 回复内容" }]
                }
            }]
        });
        assert_eq!(parse_gemini_response(&gem_resp).unwrap(), "Gemini 回复内容");

        // 3. Ollama /api/chat
        assert_eq!(build_ollama_url(None), "http://127.0.0.1:11434/api/chat");
        let ol_req = build_ollama_request("qwen2.5-coder", "系统人格", &turns);
        assert_eq!(ol_req["model"], json!("qwen2.5-coder"));
        assert_eq!(ol_req["stream"], json!(false));
        assert_eq!(ol_req["messages"][0]["role"], json!("system"));
        assert_eq!(ol_req["messages"].as_array().unwrap().len(), 4);

        let ol_resp = json!({
            "message": { "role": "assistant", "content": "Ollama 回复内容" }
        });
        assert_eq!(parse_ollama_response(&ol_resp).unwrap(), "Ollama 回复内容");

        // 4. CustomHttp (OpenRouter / 兼容端点)
        assert_eq!(
            build_custom_http_url(None),
            "https://openrouter.ai/api/v1/chat/completions"
        );
        assert_eq!(
            build_custom_http_url(Some("http://127.0.0.1:8080")),
            "http://127.0.0.1:8080/v1/chat/completions"
        );
        let cust_resp = json!({
            "choices": [{
                "message": { "content": "OpenRouter 回复内容" }
            }]
        });
        assert_eq!(
            parse_custom_http_response(&cust_resp).unwrap(),
            "OpenRouter 回复内容"
        );
    }

    #[test]
    fn test_local_cli_command_spec_and_system_prompt() {
        let claude_spec =
            build_local_cli_command_spec(AgentKind::Claude, Some("sonnet"), "hello").unwrap();
        assert_eq!(claude_spec.program, "claude");
        assert_eq!(
            claude_spec.args,
            vec!["-p", "--output-format", "text", "--model", "sonnet"]
        );
        assert_eq!(claude_spec.stdin_prompt.as_deref(), Some("hello"));

        let gemini_spec = build_local_cli_command_spec(AgentKind::Gemini, None, "hello").unwrap();
        assert_eq!(gemini_spec.program, "gemini");
        assert_eq!(gemini_spec.args, vec!["-p", "hello"]);
        assert_eq!(gemini_spec.stdin_prompt, None);

        let docs = BotMemoryDocs {
            soul_md: "# 身份\n遵循事实".to_string(),
            memory_md: "# 记忆\n- 偏好 Rust".to_string(),
            bot_dir: "/tmp/bot".to_string(),
            updated_at: 1000,
        };
        let tools = tool_definitions();
        assert_eq!(tools.len(), 12);
        let prompt = build_bot_system_prompt(&docs, &tools);
        assert!(prompt.contains("SOUL.md"));
        assert!(prompt.contains("MEMORY.md"));
        assert!(prompt.contains("memory_and_cost_report"));
        assert!(prompt.contains("save_memory"));
        assert!(prompt.contains("create_race"));
        assert!(prompt.contains("dive_observe"));
        assert!(prompt.contains("dive_action"));
    }

    #[test]
    fn test_deterministic_multi_intent_routing() {
        // 1. 复合指令：保存记忆 + 汇报仓库、内存、费用与冲突雷达
        let actions = plan_deterministic_actions(
            "记住我偏好用 Rust 写核心控制面，并帮我汇报当前仓库、内存、费用与冲突雷达状态",
        );
        let names: Vec<&str> = actions.iter().map(|a| a.tool_name.as_str()).collect();
        assert!(names.contains(&"save_memory"), "应调度 save_memory: {names:?}");
        assert!(names.contains(&"list_repos"), "应调度 list_repos: {names:?}");
        assert!(
            names.contains(&"memory_and_cost_report"),
            "应调度 memory_and_cost_report: {names:?}"
        );
        assert!(
            names.contains(&"scan_conflicts"),
            "应调度 scan_conflicts: {names:?}"
        );
        let mem_call = actions
            .iter()
            .find(|a| a.tool_name == "save_memory")
            .unwrap();
        assert_eq!(
            mem_call.arguments["entry"],
            json!("我偏好用 Rust 写核心控制面")
        );

        // 2. 休眠空闲 Agent 意图
        let suspend_actions = plan_deterministic_actions("帮我休眠空闲的 agent 释放内存");
        assert!(suspend_actions.iter().any(|a| a.tool_name == "suspend_idle"));

        // 3. 快照意图
        let cp_actions = plan_deterministic_actions("给 wt-abc123 打个快照");
        let cp = cp_actions
            .iter()
            .find(|a| a.tool_name == "create_checkpoint")
            .unwrap();
        assert_eq!(cp.arguments["worktree_id"], json!("wt-abc123"));

        // 4. 新建 worktree 意图
        let wt_actions = plan_deterministic_actions("帮我新建一个叫 feat-bot 的 claude worktree");
        let wt = wt_actions
            .iter()
            .find(|a| a.tool_name == "create_worktree")
            .unwrap();
        assert_eq!(wt.arguments["name"], json!("feat-bot"));
        assert_eq!(wt.arguments["agent_kind"], json!("claude"));

        // 5. 桌面 + 控制面双臂联动意图
        let hybrid_actions =
            plan_deterministic_actions("帮我看下当前屏幕状态并汇总当前内存和费用");
        let hybrid_names: Vec<&str> = hybrid_actions.iter().map(|a| a.tool_name.as_str()).collect();
        assert!(
            hybrid_names.contains(&"dive_observe"),
            "应调度 dive_observe: {hybrid_names:?}"
        );
        assert!(
            hybrid_names.contains(&"memory_and_cost_report"),
            "应调度 memory_and_cost_report: {hybrid_names:?}"
        );

        // 6. 桌面动作预览意图（默认 dry_run: true）
        let click_actions = plan_deterministic_actions("帮我预览点击按钮 #3");
        let click = click_actions
            .iter()
            .find(|a| a.tool_name == "dive_action")
            .unwrap();
        assert_eq!(click.arguments["kind"], json!("click_element"));
        assert_eq!(click.arguments["mark_id"], json!(3));
        assert_eq!(click.arguments["dry_run"], json!(true));

        let url_actions = plan_deterministic_actions("帮我打开网页 https://keel.dev");
        let open_url = url_actions
            .iter()
            .find(|a| a.tool_name == "dive_action")
            .unwrap();
        assert_eq!(open_url.arguments["kind"], json!("open_url"));
        assert_eq!(open_url.arguments["url"], json!("https://keel.dev"));
        assert_eq!(open_url.arguments["dry_run"], json!(true));
    }

    #[tokio::test]
    async fn test_track2_anthropic_multi_step_tool_loop_with_mock_server() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let dir = tempfile::tempdir().expect("创建临时目录失败");
        let bot_dir = dir.path().join("bot");
        let sock_path = dir.path().join("mock-bot.sock");
        let store = crate::review_store::ReviewStore::open_in_memory().unwrap();
        let core = DaemonCore::with_store_and_bot_dir(sock_path, store, 1, bot_dir.clone()).unwrap();
        let race_mgr = Arc::new(RaceManager::new(Arc::clone(&core)));

        // 启动仅服务当前单测的本地 Mock Anthropic Messages HTTP 服务端（两轮工具调用闭环）
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let turn_counter = Arc::new(AtomicUsize::new(0));
        let turn_counter_srv = Arc::clone(&turn_counter);

        let server_task = tokio::spawn(async move {
            for _ in 0..2 {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut raw_bytes = Vec::new();
                let mut tmp = [0u8; 4096];
                let mut expected_total_len: Option<usize> = None;

                loop {
                    let n = stream.read(&mut tmp).await.unwrap();
                    if n == 0 {
                        break;
                    }
                    raw_bytes.extend_from_slice(&tmp[..n]);
                    if expected_total_len.is_none() {
                        if let Some(header_end) = raw_bytes.windows(4).position(|w| w == b"\r\n\r\n") {
                            let headers_str = String::from_utf8_lossy(&raw_bytes[..header_end]);
                            let content_len = headers_str
                                .lines()
                                .find_map(|line| {
                                    let (k, v) = line.split_once(':')?;
                                    if k.trim().eq_ignore_ascii_case("content-length") {
                                        v.trim().parse::<usize>().ok()
                                    } else {
                                        None
                                    }
                                })
                                .unwrap_or(0);
                            expected_total_len = Some(header_end + 4 + content_len);
                        }
                    }
                    if let Some(total) = expected_total_len {
                        if raw_bytes.len() >= total {
                            break;
                        }
                    }
                }

                let req_raw = String::from_utf8_lossy(&raw_bytes).to_string();
                let step = turn_counter_srv.fetch_add(1, Ordering::SeqCst);

                assert!(
                    req_raw.to_ascii_lowercase().contains("x-api-key: test-mock-key"),
                    "必须携带 x-api-key 请求头"
                );
                assert!(
                    req_raw.to_ascii_lowercase().contains("anthropic-version: 2023-06-01"),
                    "必须携带 anthropic-version 请求头"
                );

                let body_json = if step == 0 {
                    json!({
                        "content": [{
                            "type": "text",
                            "text": r#"```json
{
  "thought": "先记录偏好并拉取内存成本账单",
  "tool_calls": [
    { "tool_name": "save_memory", "arguments": { "entry": "Track 2 HTTP 多步闭环验证通过" } },
    { "tool_name": "memory_and_cost_report", "arguments": {} }
  ],
  "final_reply": ""
}
```"#
                        }]
                    })
                } else {
                    assert!(
                        req_raw.contains("Daemon RSS="),
                        "第二轮请求必须携带第一轮工具实测输出: {req_raw}"
                    );
                    json!({
                        "content": [{
                            "type": "text",
                            "text": r#"{"thought":"工具数据已齐全","tool_calls":[],"final_reply":"已完成 Anthropic 双步工具编排与记忆落盘。"}"#
                        }]
                    })
                };

                let body_str = serde_json::to_string(&body_json).unwrap();
                let http_resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body_str.len(),
                    body_str
                );
                stream.write_all(http_resp.as_bytes()).await.unwrap();
                let _ = stream.shutdown().await;
            }
        });

        // 配置为 Anthropic 指向本地 Mock 端点，API Key 仅通过运行时参数传入，绝不落盘
        let cfg = BotBrainConfig {
            provider: BotBrainProviderKind::Anthropic,
            cli_agent: None,
            api_base_url: Some(format!("http://{addr}")),
            api_key_env: Some("KEEL_NON_EXISTENT_MOCK_ENV".to_string()),
            model: Some("claude-sonnet-4-20250514".to_string()),
            max_tool_steps: 4,
        };
        core.bot_memory.set_config(&cfg).unwrap();

        let res = core
            .bot_engine
            .chat(
                &core,
                &race_mgr,
                "记录一下验证结果并汇报内存账单",
                "app",
                None,
                Some("test-mock-key"),
            )
            .await
            .expect("Anthropic Mock 多步对话失败");

        server_task.await.unwrap();

        assert_eq!(res.provider_used, "anthropic");
        assert_eq!(res.tool_calls.len(), 2);
        assert_eq!(res.tool_calls[0].tool_name, "save_memory");
        assert_eq!(res.tool_calls[1].tool_name, "memory_and_cost_report");
        assert!(res.tool_calls.iter().all(|t| t.success));
        assert_eq!(
            res.assistant_message.content,
            "已完成 Anthropic 双步工具编排与记忆落盘。"
        );
        let mem_md = std::fs::read_to_string(bot_dir.join("MEMORY.md")).unwrap();
        assert!(mem_md.contains("Track 2 HTTP 多步闭环验证通过"));

        // 确认磁盘配置中绝不包含运行时传入的明文密钥
        let cfg_raw = std::fs::read_to_string(bot_dir.join("bot_config.json")).unwrap();
        assert!(!cfg_raw.contains("test-mock-key"));

        core.shutdown().await;
    }
}
