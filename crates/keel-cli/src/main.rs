//! Keel 命令行客户端（`keel`）
//!
//! 通过 Unix Domain Socket 二进制多路复用帧协议与 `keel-daemon` 通信，
//! 提供守护进程管理、仓库/Worktree 管理、原生 PTY 终端附着、
//! 多模型赛马比稿、真实内存账单与安全基线检查等全部命令。

use std::fs::Permissions;
use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use bytes::Bytes;
use clap::{Args, Parser, Subcommand, ValueEnum};
use crossterm::terminal::{disable_raw_mode, enable_raw_mode};
use keel_protocol::frame::{read_frame, write_frame, Frame, FrameType};
use keel_protocol::rpc::{methods, RpcId, RpcRequest, RpcResponse};
use keel_protocol::{
    AgentKind, AvailableAgentInfo, BotBrainConfig, BotBrainProviderKind, BotChatResult,
    BotMemoryDocs, BotMessage, BotMessageRole, BotPatrolJob, ChannelKind, ChannelTestResult,
    CheckpointRestoreResult, CheckpointTrigger, ConflictRadarReport, CostSource, CostSummary,
    DiveAuditRecord, DiveCommandKind, DiveExecutorStatus, FeedCiResult, GitDiffLineKind,
    GitDiffResponse, PatrolRunResult, PrChecksResult, PrCreateResult, QueuedPromptItem,
    RemoteChannelConfig, SyncStrategy, WorktreeCheckpoint, WorktreeSyncResult,
};
use serde_json::{json, Value};
use tokio::io::{split, ReadHalf, WriteHalf};
use tokio::net::UnixStream;
use tokio::sync::mpsc;

/// 默认 Keel 数据目录（与 `keel-daemon` 保持严格一致）
fn default_keel_dir() -> PathBuf {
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

fn default_socket_path() -> PathBuf {
    default_keel_dir().join("keel.sock")
}

fn default_db_path() -> PathBuf {
    default_keel_dir().join("keel.db")
}

fn pid_lock_path_for_socket(socket_path: &Path) -> PathBuf {
    PathBuf::from(format!("{}.pid", socket_path.display()))
}

#[derive(Debug, Parser)]
#[command(name = "keel", version, about = "Keel 多 Agent 编程工作台命令行工具")]
struct Cli {
    /// 指定连接的 Unix Domain Socket 路径
    #[arg(long, global = true, env = "KEEL_SOCKET_PATH")]
    socket: Option<PathBuf>,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// 管理 keel-daemon 守护进程（start / stop / status）
    Daemon {
        #[command(subcommand)]
        action: DaemonAction,
    },
    /// 管理已注册 Git 仓库（add / ls / rm）
    Repo {
        #[command(subcommand)]
        action: RepoAction,
    },
    /// 管理隔离 Worktree（ls / create / archive / conflicts / sync）
    Wt {
        #[command(subcommand)]
        action: WtAction,
    },
    /// 管理 GitHub PR 与 CI 失败回灌闭环（create / checks / fix-ci）
    Pr {
        #[command(subcommand)]
        action: PrAction,
    },
    /// 实时附着到指定会话的 PTY 交互终端（按 Ctrl+] 脱离）
    Attach {
        /// 目标会话 ID
        session_id: String,
    },
    /// 多模型并行赛马比稿与自动验收（create / status / verify / pick）
    Race {
        #[command(subcommand)]
        action: RaceAction,
    },
    /// 探测并展示本机可用生态 CLI Agent 与 .keel.toml 自定义预设
    Agents {
        /// 可选按仓库 ID 读取 .keel.toml 自定义预设
        #[arg(long)]
        repo: Option<String>,
    },
    /// 管理运行中会话的 Steering Queue 排队指令（add / ls / promote / rm / clear）
    Queue {
        #[command(subcommand)]
        action: QueueAction,
    },
    /// 管理 Worktree 零污染轮次快照与时光倒流回滚（create / ls / diff / restore / rm）
    #[command(alias = "cp")]
    Checkpoint {
        #[command(subcommand)]
        action: CheckpointAction,
    },
    /// 管理按需启停的 Chrome Design Mode 本地网关（status / on / off）
    Design {
        #[command(subcommand)]
        action: DesignAction,
    },
    /// Personal Bot 持久身份记忆、大脑配置、协调对话与定时巡逻（chat / history / memory / soul / config / patrol）
    Bot {
        #[command(subcommand)]
        action: BotAction,
    },
    /// 管理零端口远程消息通道（add / ls / test / rm）
    Channel {
        #[command(subcommand)]
        action: ChannelAction,
    },
    /// 通过 UDS 代理操控 macOS KeelDive 桌面执行臂（status / observe / run / abort / audit）
    Dive {
        #[command(subcommand)]
        action: DiveAction,
    },
    /// 查看 Daemon、各 Worktree 真实 RSS 与重复 MCP 浪费内存账单
    Memory,
    /// 查看全局与各会话实时 Token 用量及 USD 成本账单
    Cost,
    /// 安全基线检查（UDS 0o600 权限与 0 监听端口验证）
    SecurityCheck,
}

#[derive(Debug, Subcommand)]
enum DaemonAction {
    /// 启动守护进程
    Start {
        /// 数据库存储路径
        #[arg(long, env = "KEEL_DB_PATH")]
        db: Option<PathBuf>,
        /// 在前台阻塞运行
        #[arg(long)]
        foreground: bool,
        /// 指定 keel-daemon 可执行文件路径
        #[arg(long)]
        daemon_bin: Option<PathBuf>,
    },
    /// 优雅停止运行中的守护进程
    Stop,
    /// 查看守护进程运行状态
    Status,
}

#[derive(Debug, Subcommand)]
enum RepoAction {
    /// 注册本地 Git 仓库
    Add {
        /// 仓库根目录路径
        path: PathBuf,
        /// 可选展示名称
        #[arg(long)]
        name: Option<String>,
    },
    /// 列出已注册仓库
    Ls,
    /// 移除已注册仓库
    Rm {
        /// 仓库 ID
        id: String,
    },
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum CliAgentKind {
    Claude,
    Codex,
    Gemini,
    Opencode,
    Aider,
    Acp,
    Shell,
    Custom,
}

impl From<CliAgentKind> for AgentKind {
    fn from(value: CliAgentKind) -> Self {
        match value {
            CliAgentKind::Claude => AgentKind::Claude,
            CliAgentKind::Codex => AgentKind::Codex,
            CliAgentKind::Gemini => AgentKind::Gemini,
            CliAgentKind::Opencode => AgentKind::Opencode,
            CliAgentKind::Aider => AgentKind::Aider,
            CliAgentKind::Acp => AgentKind::Acp,
            CliAgentKind::Shell => AgentKind::Shell,
            CliAgentKind::Custom => AgentKind::Custom,
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum CliSyncStrategy {
    Rebase,
    Merge,
}

impl From<CliSyncStrategy> for SyncStrategy {
    fn from(value: CliSyncStrategy) -> Self {
        match value {
            CliSyncStrategy::Rebase => SyncStrategy::Rebase,
            CliSyncStrategy::Merge => SyncStrategy::Merge,
        }
    }
}

#[derive(Debug, Subcommand)]
enum WtAction {
    /// 列出 Worktree 与关联会话状态
    Ls {
        /// 仅筛选指定仓库 ID
        #[arg(long)]
        repo: Option<String>,
        /// 包含已归档 Worktree
        #[arg(long)]
        all: bool,
    },
    /// 创建新隔离 Worktree 并启动会话
    Create {
        /// 所属仓库 ID
        repo_id: String,
        /// Worktree 名称
        name: String,
        /// 指定 Agent 类型
        #[arg(long, value_enum, default_value_t = CliAgentKind::Shell)]
        agent: CliAgentKind,
        /// 基准 Git 引用（如 main）
        #[arg(long)]
        base: Option<String>,
        /// 启动后自动注入的初始提示词
        #[arg(long)]
        prompt: Option<String>,
        /// 使用 `--agent custom` 时可选指定 `.keel.toml` 预设 ID
        #[arg(long)]
        preset: Option<String>,
    },
    /// 归档清理 Worktree（默认清理 PGID 整棵进程树）
    Archive {
        /// Worktree ID
        wt_id: String,
        /// 保留进程不强杀 PGID
        #[arg(long)]
        keep_pgid: bool,
        /// 同时删除关联分支
        #[arg(long)]
        delete_branch: bool,
    },
    /// 扫描跨 Worktree 同文件修改冲突雷达
    Conflicts {
        /// 可选按仓库 ID 筛选
        repo_id: Option<String>,
    },
    /// 将 Worktree 安全同步至基准分支（冲突时自动 --abort 回滚保持干净）
    Sync {
        /// Worktree ID
        wt_id: String,
        /// 同步策略（rebase 或 merge）
        #[arg(long, value_enum, default_value_t = CliSyncStrategy::Rebase)]
        strategy: CliSyncStrategy,
    },
}

#[derive(Debug, Subcommand)]
enum PrAction {
    /// 一键安全推送分支并创建 GitHub Pull Request
    Create {
        /// 目标 Worktree ID
        wt_id: String,
        /// PR 标题（省略时自动使用最近提交标题或分支名）
        #[arg(long)]
        title: Option<String>,
        /// PR 正文说明（省略时自动根据变更文件生成）
        #[arg(long)]
        body: Option<String>,
        /// 以 Draft 草稿状态创建 PR
        #[arg(long)]
        draft: bool,
        /// 跳过安全推送（默认先执行 git push --force-with-lease）
        #[arg(long)]
        no_push: bool,
    },
    /// 查询关联 PR 的 GitHub Actions / CI 检查状态
    Checks {
        /// 目标 Worktree ID
        wt_id: String,
    },
    /// 将 CI 失败日志回灌给当前 Worktree 活跃 Agent 自动修复
    #[command(name = "fix-ci")]
    FixCi {
        /// 目标 Worktree ID
        wt_id: String,
        /// 可选自定义 CI 失败日志文本（省略时自动通过 gh 拉取）
        #[arg(long)]
        log: Option<String>,
    },
}

#[derive(Debug, Subcommand)]
enum RaceAction {
    /// 发起多模型赛马对比
    Create(RaceCreateArgs),
    /// 查询赛马状态
    Status {
        /// 可选赛马 ID
        race_id: Option<String>,
        /// 可选按仓库 ID 过滤
        #[arg(long)]
        repo: Option<String>,
    },
    /// 对赛马参赛分支执行自动验收门禁
    Verify {
        /// 赛马 ID
        race_id: String,
        /// 可选仅验收指定 Worktree
        #[arg(long)]
        wt: Option<String>,
    },
    /// 选定优胜分支合入基准并归档其余落败分支
    Pick {
        /// 赛马 ID
        race_id: String,
        /// 优胜 Worktree ID
        wt_id: String,
        /// 保留落败 Worktree 不自动归档
        #[arg(long)]
        keep_losers: bool,
    },
}

#[derive(Debug, Args)]
struct RaceCreateArgs {
    /// 仓库 ID
    repo_id: String,
    /// 统一下发给各参赛 Agent 的提示词
    #[arg(long)]
    prompt: String,
    /// 逗号分隔参赛 Agent 列表（如 claude,codex,gemini,opencode,aider）
    #[arg(long, value_delimiter = ',', value_enum, required = true)]
    agents: Vec<CliAgentKind>,
    /// 基准分支名
    #[arg(long)]
    base: Option<String>,
    /// 自动验收命令
    #[arg(long)]
    verify: Option<String>,
}

#[derive(Debug, Subcommand)]
enum QueueAction {
    /// 将新指令加入会话排队队列（传 `--now` 时若空闲立即派发）
    Add {
        /// 目标会话 ID
        session_id: String,
        /// 提示词文本
        prompt: String,
        /// 若会话当前空闲/已完成且队列为空，立即直发执行
        #[arg(long)]
        now: bool,
    },
    /// 查看指定会话的排队指令列表
    Ls {
        /// 目标会话 ID
        session_id: String,
        /// 包含已派发与已取消的历史记录
        #[arg(long)]
        history: bool,
    },
    /// 将指定排队项置顶为下一条优先执行
    Promote {
        /// 排队项 ID
        item_id: String,
    },
    /// 从队列中移除指定排队项
    Rm {
        /// 排队项 ID
        item_id: String,
    },
    /// 清空指定会话全部待发送排队指令
    Clear {
        /// 目标会话 ID
        session_id: String,
    },
}

#[derive(Debug, Subcommand)]
enum CheckpointAction {
    /// 为指定 Worktree 创建零污染轮次快照（不污染 .git/index、git log 与 git stash）
    Create {
        /// 目标 Worktree ID
        wt_id: String,
        /// 可选快照标签描述
        #[arg(long)]
        label: Option<String>,
    },
    /// 列出指定 Worktree 的全部轮次快照
    Ls {
        /// 目标 Worktree ID
        wt_id: String,
    },
    /// 查看指定快照的代码差异（默认对比基准提交，加 --vs-working 对比当前工作区）
    Diff {
        /// 目标快照 ID
        checkpoint_id: String,
        /// 对比快照与当前工作区实时文件差异
        #[arg(long = "vs-working")]
        vs_working: bool,
    },
    /// 时光倒流回滚工作区到指定快照（回滚前自动创建备份快照，不改分支提交历史）
    Restore {
        /// 目标快照 ID
        checkpoint_id: String,
    },
    /// 删除指定快照记录及其隐藏 Git 引用
    Rm {
        /// 目标快照 ID
        checkpoint_id: String,
    },
}

#[derive(Debug, Subcommand)]
enum DesignAction {
    /// 查看 Chrome Design Mode 扩展网关当前状态与监听端口数
    Status,
    /// 临时开启 Chrome Design Mode 本地网关（绑定 127.0.0.1:0 并生成 32B 配对 Token）
    On,
    /// 关闭 Chrome Design Mode 本地网关并立即释放端口回归 0 监听
    Off,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum CliBotProvider {
    #[value(name = "local_cli", alias = "local-cli")]
    LocalCli,
    Anthropic,
    Gemini,
    Ollama,
    #[value(name = "custom_http", alias = "custom-http")]
    CustomHttp,
    Deterministic,
}

impl From<CliBotProvider> for BotBrainProviderKind {
    fn from(value: CliBotProvider) -> Self {
        match value {
            CliBotProvider::LocalCli => BotBrainProviderKind::LocalCli,
            CliBotProvider::Anthropic => BotBrainProviderKind::Anthropic,
            CliBotProvider::Gemini => BotBrainProviderKind::Gemini,
            CliBotProvider::Ollama => BotBrainProviderKind::Ollama,
            CliBotProvider::CustomHttp => BotBrainProviderKind::CustomHttp,
            CliBotProvider::Deterministic => BotBrainProviderKind::Deterministic,
        }
    }
}

#[derive(Debug, Subcommand)]
enum BotAction {
    /// 向 Personal Bot 发送自然语言指令并打印工具链与回复
    Chat {
        /// 对话指令文本
        message: String,
        /// 指定消息来源通道（默认 cli）
        #[arg(long, default_value = "cli")]
        source: String,
    },
    /// 查看 Personal Bot 对话历史（可配合 --clear 清空）
    History {
        /// 返回最近消息条数上限
        #[arg(long, default_value_t = 20)]
        limit: usize,
        /// 清空全部历史消息
        #[arg(long)]
        clear: bool,
    },
    /// 查看或追加长期记忆（MEMORY.md）
    Memory {
        /// 展示 MEMORY.md 全文内容（默认行为）
        #[arg(long)]
        show: bool,
        /// 带时间戳去重追加一条长期记忆条目
        #[arg(long)]
        append: Option<String>,
    },
    /// 打印当前 SOUL.md 身份准则与存储路径
    Soul,
    /// 查看或更新 Personal Bot 双轨大脑配置（不传入任何参数时仅查看）
    Config {
        /// 大脑提供方类型
        #[arg(long, value_enum)]
        provider: Option<CliBotProvider>,
        /// 指定推理模型名称（传空字符串清空）
        #[arg(long)]
        model: Option<String>,
        /// 指定 HTTP API 基础地址（传空字符串清空）
        #[arg(long)]
        api_base: Option<String>,
        /// 指定读取 API Key 的环境变量名（严禁填明文 Key）
        #[arg(long)]
        api_key_env: Option<String>,
        /// 当 provider=local_cli 时指定本地 CLI Agent 类型
        #[arg(long, value_enum)]
        cli_agent: Option<CliAgentKind>,
        /// 单轮最大工具步数
        #[arg(long)]
        max_tool_steps: Option<u32>,
    },
    /// 管理 Personal Bot 定时巡逻任务（create / ls / run / toggle / rm）
    Patrol {
        #[command(subcommand)]
        action: PatrolAction,
    },
}

#[derive(Debug, Subcommand)]
enum PatrolAction {
    /// 创建一条定时巡逻任务
    Create {
        /// 巡逻任务名称
        name: String,
        /// 巡逻执行时发送给 Personal Bot 的自然语言指令
        #[arg(long)]
        prompt: String,
        /// 巡逻间隔（分钟，默认 30）
        #[arg(long, default_value_t = 30)]
        interval: u32,
        /// 巡逻完成后是否将简报推送至所有已启用的远程通道
        #[arg(long)]
        notify: bool,
    },
    /// 列出全部定时巡逻任务
    Ls,
    /// 立即手动执行一次指定巡逻任务
    Run {
        /// 巡逻任务 ID
        id: String,
    },
    /// 启用或暂停指定定时巡逻任务
    Toggle {
        /// 巡逻任务 ID
        id: String,
        /// 是否启用（true / false）
        #[arg(long, action = clap::ArgAction::Set)]
        enabled: bool,
    },
    /// 删除指定定时巡逻任务
    Rm {
        /// 巡逻任务 ID
        id: String,
    },
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum CliChannelKind {
    Telegram,
    Feishu,
    #[value(name = "generic_webhook", alias = "generic-webhook")]
    GenericWebhook,
}

impl From<CliChannelKind> for ChannelKind {
    fn from(value: CliChannelKind) -> Self {
        match value {
            CliChannelKind::Telegram => ChannelKind::Telegram,
            CliChannelKind::Feishu => ChannelKind::Feishu,
            CliChannelKind::GenericWebhook => ChannelKind::GenericWebhook,
        }
    }
}

#[derive(Debug, Subcommand)]
enum ChannelAction {
    /// 新增或更新远程消息通道（仅保存环境变量名，绝不存储明文密钥）
    Add {
        /// 通道展示名称
        name: String,
        /// 通道协议类型（telegram | feishu | generic_webhook）
        #[arg(long, value_enum)]
        kind: CliChannelKind,
        /// 可选显式通道 ID（传入已有 ID 可幂等更新）
        #[arg(long)]
        id: Option<String>,
        /// 可选 API 基础地址或自定义测试目标 URL
        #[arg(long = "api-base")]
        api_base: Option<String>,
        /// 读取 Bot Token 的环境变量名
        #[arg(long = "token-env")]
        token_env: Option<String>,
        /// 读取 Webhook URL 的环境变量名
        #[arg(long = "webhook-env")]
        webhook_env: Option<String>,
        /// 读取签名密钥的环境变量名
        #[arg(long = "secret-env")]
        secret_env: Option<String>,
        /// 逗号分隔 Telegram 允许双向对话的 chat_id 白名单
        #[arg(long = "chat-ids", value_delimiter = ',')]
        chat_ids: Vec<String>,
        /// 启用 Telegram 零端口出站长轮询（getUpdates）
        #[arg(long)]
        poll: bool,
        /// 添加时暂不启用通道
        #[arg(long)]
        disabled: bool,
    },
    /// 列出全部已配置远程通道（仅展示环境变量名，绝无明文密钥）
    Ls,
    /// 测试指定远程通道出站连通性
    Test {
        /// 通道 ID
        id: String,
    },
    /// 删除指定远程通道
    Rm {
        /// 通道 ID
        id: String,
    },
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum CliDiveActionKind {
    #[value(name = "click_element", alias = "click-element")]
    ClickElement,
    #[value(name = "click_point", alias = "click-point")]
    ClickPoint,
    #[value(name = "double_click", alias = "double-click")]
    DoubleClick,
    #[value(name = "right_click", alias = "right-click")]
    RightClick,
    #[value(name = "type_text", alias = "type-text")]
    TypeText,
    Hotkey,
    Scroll,
    #[value(name = "focus_app", alias = "focus-app")]
    FocusApp,
    #[value(name = "open_url", alias = "open-url")]
    OpenUrl,
    Wait,
}

impl CliDiveActionKind {
    fn as_str(self) -> &'static str {
        match self {
            CliDiveActionKind::ClickElement => "click_element",
            CliDiveActionKind::ClickPoint => "click_point",
            CliDiveActionKind::DoubleClick => "double_click",
            CliDiveActionKind::RightClick => "right_click",
            CliDiveActionKind::TypeText => "type_text",
            CliDiveActionKind::Hotkey => "hotkey",
            CliDiveActionKind::Scroll => "scroll",
            CliDiveActionKind::FocusApp => "focus_app",
            CliDiveActionKind::OpenUrl => "open_url",
            CliDiveActionKind::Wait => "wait",
        }
    }
}

#[derive(Debug, Subcommand)]
enum DiveAction {
    /// 查询 macOS KeelDive 执行端在线状态、权限就绪度与急停状态
    Status,
    /// 抓取当前 macOS 前台应用与 Set-of-Mark 无障碍 UI 树摘要（加 --screenshot 附带变化门控截图）
    Observe {
        /// 同时执行变化门控抓屏并落盘 0o600 Set-of-Mark 标注图
        #[arg(long)]
        screenshot: bool,
        /// 返回元素的最大条数（默认 60）
        #[arg(long, default_value_t = 60)]
        max_elements: u64,
    },
    /// 在 macOS 桌面执行单步动作（默认 Dry-Run 安全预览，显式传入 --execute 才真执行）
    Run {
        /// 桌面动作类型
        #[arg(long, value_enum)]
        kind: CliDiveActionKind,
        /// 目标 Set-of-Mark 元素编号（从 1 开始）
        #[arg(long)]
        mark: Option<u64>,
        /// 目标屏幕 X 坐标（逻辑点 pt）
        #[arg(long)]
        x: Option<f64>,
        /// 目标屏幕 Y 坐标（逻辑点 pt）
        #[arg(long)]
        y: Option<f64>,
        /// 待输入文本（用于 type_text）
        #[arg(long)]
        text: Option<String>,
        /// 快捷键组合（逗号分隔，例如 cmd,c）
        #[arg(long, value_delimiter = ',')]
        keys: Vec<String>,
        /// 目标应用名称或 Bundle ID（用于 focus_app）
        #[arg(long)]
        app: Option<String>,
        /// 目标网页链接（用于 open_url，仅允许 http/https）
        #[arg(long)]
        url: Option<String>,
        /// 操作意图说明
        #[arg(long)]
        reason: Option<String>,
        /// 显式关闭 Dry-Run 预览并真实执行键鼠动作
        #[arg(long)]
        execute: bool,
        /// 显式放行高危动作（仍受桌面端审批门禁保护）
        #[arg(long)]
        allow_high_risk: bool,
    },
    /// 立即触发 macOS KeelDive 物理夺权急停
    Abort {
        /// 急停原因说明
        #[arg(long)]
        reason: Option<String>,
    },
    /// 查看持久化落库的 KeelDive 桌面操作审计日志
    Audit {
        /// 返回最近审计记录条数上限（默认 20）
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
}

/// 终端 Raw Mode 守护结构体，确保任何路径退出都能恢复原始终端状态
struct RawModeGuard;

impl RawModeGuard {
    fn enter() -> Result<Self, std::io::Error> {
        enable_raw_mode()?;
        Ok(Self)
    }
}

impl Drop for RawModeGuard {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
    }
}

#[tokio::main]
async fn main() {
    let cli = Cli::parse();
    let socket_path = cli.socket.unwrap_or_else(default_socket_path);

    if let Err(err) = run_cli(cli.command, &socket_path).await {
        eprintln!("错误: {err}");
        std::process::exit(1);
    }
}

async fn run_cli(command: Commands, socket_path: &Path) -> Result<(), String> {
    match command {
        Commands::Daemon { action } => match action {
            DaemonAction::Start {
                db,
                foreground,
                daemon_bin,
            } => cmd_daemon_start(socket_path, db.as_deref(), foreground, daemon_bin.as_deref()).await,
            DaemonAction::Stop => cmd_daemon_stop(socket_path).await,
            DaemonAction::Status => cmd_daemon_status(socket_path).await,
        },
        Commands::Repo { action } => match action {
            RepoAction::Add { path, name } => {
                let abs = std::fs::canonicalize(&path).unwrap_or(path);
                let res = rpc_call(
                    socket_path,
                    methods::REPO_ADD,
                    Some(json!({
                        "root_path": abs.to_string_lossy(),
                        "name": name,
                    })),
                )
                .await?;
                let repo = &res["repo"];
                println!(
                    "已注册仓库: id={} name={} default_branch={} path={}",
                    repo["id"].as_str().unwrap_or(""),
                    repo["name"].as_str().unwrap_or(""),
                    repo["default_branch"].as_str().unwrap_or(""),
                    repo["root_path"].as_str().unwrap_or("")
                );
                Ok(())
            }
            RepoAction::Ls => {
                let res = rpc_call(socket_path, methods::REPO_LIST, None).await?;
                let repos = res["repos"].as_array().cloned().unwrap_or_default();
                if repos.is_empty() {
                    println!("暂无已注册仓库。");
                    return Ok(());
                }
                println!("{:<42} {:<20} {:<12} 根目录", "ID", "名称", "默认分支");
                for r in repos {
                    println!(
                        "{:<42} {:<20} {:<12} {}",
                        r["id"].as_str().unwrap_or("-"),
                        r["name"].as_str().unwrap_or("-"),
                        r["default_branch"].as_str().unwrap_or("-"),
                        r["root_path"].as_str().unwrap_or("-")
                    );
                }
                Ok(())
            }
            RepoAction::Rm { id } => {
                let res = rpc_call(
                    socket_path,
                    methods::REPO_REMOVE,
                    Some(json!({ "repo_id": id })),
                )
                .await?;
                println!(
                    "移除结果: {}",
                    if res["removed"].as_bool().unwrap_or(false) {
                        "已删除"
                    } else {
                        "未找到对应仓库"
                    }
                );
                Ok(())
            }
        },
        Commands::Wt { action } => match action {
            WtAction::Ls { repo, all } => {
                let res = rpc_call(
                    socket_path,
                    methods::WORKTREE_LIST,
                    Some(json!({
                        "repo_id": repo,
                        "include_archived": all,
                    })),
                )
                .await?;
                let items = res["worktrees"].as_array().cloned().unwrap_or_default();
                if items.is_empty() {
                    println!("暂无符合条件的 Worktree。");
                    return Ok(());
                }
                println!(
                    "{:<40} {:<16} {:<8} {:<10} {:<42} {:<16} RSS",
                    "WT_ID", "名称", "端口", "状态", "SESSION_ID", "AGENT状态"
                );
                for item in items {
                    let wt = &item["worktree"];
                    let sess = &item["session"];
                    let metrics = &item["metrics"];
                    let rss_bytes = metrics["total_rss_bytes"]
                        .as_u64()
                        .or_else(|| sess["last_rss_bytes"].as_u64())
                        .unwrap_or(0);
                    println!(
                        "{:<40} {:<16} {:<8} {:<10} {:<42} {:<16} {}",
                        wt["id"].as_str().unwrap_or("-"),
                        wt["name"].as_str().unwrap_or("-"),
                        wt["allocated_port"].as_u64().unwrap_or(0),
                        wt["status"].as_str().unwrap_or("-"),
                        sess["id"].as_str().unwrap_or("-"),
                        sess["state"].as_str().unwrap_or("-"),
                        format_bytes(rss_bytes),
                    );
                }
                Ok(())
            }
            WtAction::Create {
                repo_id,
                name,
                agent,
                base,
                prompt,
                preset,
            } => {
                let agent_kind: AgentKind = agent.into();
                let res = rpc_call(
                    socket_path,
                    methods::WORKTREE_CREATE,
                    Some(json!({
                        "repo_id": repo_id,
                        "name": name,
                        "base_ref": base,
                        "agent_kind": agent_kind,
                        "prompt": prompt,
                        "preset_id": preset,
                    })),
                )
                .await?;
                let wt = &res["worktree"];
                let sess = &res["session"];
                println!(
                    "已创建 Worktree:\n  wt_id      : {}\n  branch     : {}\n  path       : {}\n  port       : {}\n  session_id : {}\n  stream_id  : {}",
                    wt["id"].as_str().unwrap_or("-"),
                    wt["branch"].as_str().unwrap_or("-"),
                    wt["worktree_path"].as_str().unwrap_or("-"),
                    wt["allocated_port"].as_u64().unwrap_or(0),
                    sess["id"].as_str().unwrap_or("-"),
                    sess["stream_id"].as_u64().unwrap_or(0),
                );
                Ok(())
            }
            WtAction::Archive {
                wt_id,
                keep_pgid,
                delete_branch,
            } => {
                let res = rpc_call(
                    socket_path,
                    methods::WORKTREE_ARCHIVE,
                    Some(json!({
                        "worktree_id": wt_id,
                        "force_kill_pgid": !keep_pgid,
                        "delete_branch": delete_branch,
                    })),
                )
                .await?;
                let killed = res["killed_pids"]
                    .as_array()
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|v| v.as_u64())
                            .map(|p| p.to_string())
                            .collect::<Vec<_>>()
                            .join(", ")
                    })
                    .unwrap_or_default();
                println!(
                    "归档完成 (archived={})，已清理 PID: [{}]",
                    res["archived"].as_bool().unwrap_or(false),
                    killed
                );
                Ok(())
            }
            WtAction::Conflicts { repo_id } => {
                let params = repo_id.map(|id| json!({ "repo_id": id }));
                let res = rpc_call(socket_path, methods::WORKTREE_CONFLICT_RADAR, params).await?;
                let reports: Vec<ConflictRadarReport> =
                    serde_json::from_value(res["reports"].clone())
                        .map_err(|e| format!("解析冲突雷达报告失败: {e}"))?;
                if reports.is_empty() {
                    println!("暂无已注册仓库可供扫描。");
                    return Ok(());
                }
                for report in reports {
                    println!(
                        "=== 冲突雷达 | 仓库: {} | 已扫描活跃 Worktree: {} ===",
                        report.repo_id, report.scanned_worktrees
                    );
                    if report.conflicts.is_empty() {
                        println!("  [安全] 未检测到跨 Worktree 同文件撞车。");
                    } else {
                        for conflict in report.conflicts {
                            println!(
                                "  [冲突预警] {} ({} 个 Worktree)",
                                conflict.file_path,
                                conflict.worktree_ids.len()
                            );
                            for (wt_id, branch) in
                                conflict.worktree_ids.iter().zip(conflict.branches.iter())
                            {
                                println!("    - 分支: {branch} (wt_id={wt_id})");
                            }
                        }
                    }
                }
                Ok(())
            }
            WtAction::Sync { wt_id, strategy } => {
                let sync_strategy: SyncStrategy = strategy.into();
                let res = rpc_call(
                    socket_path,
                    methods::WORKTREE_SYNC_BASE,
                    Some(json!({
                        "worktree_id": wt_id,
                        "strategy": sync_strategy,
                    })),
                )
                .await?;
                let sync_res: WorktreeSyncResult = serde_json::from_value(res)
                    .map_err(|e| format!("解析同步结果失败: {e}"))?;
                let strategy_name = match sync_res.strategy {
                    SyncStrategy::Rebase => "rebase",
                    SyncStrategy::Merge => "merge",
                };
                if sync_res.synced {
                    if sync_res.already_up_to_date {
                        println!(
                            "[已是最新] wt={} base={} strategy={} head={}\n  {}",
                            sync_res.worktree_id,
                            sync_res.base_ref,
                            strategy_name,
                            sync_res.new_head,
                            sync_res.message
                        );
                    } else {
                        println!(
                            "[同步成功] wt={} base={} strategy={} new_head={}\n  {}",
                            sync_res.worktree_id,
                            sync_res.base_ref,
                            strategy_name,
                            sync_res.new_head,
                            sync_res.message
                        );
                    }
                } else {
                    println!(
                        "[未完成/已回滚] wt={} base={} strategy={} head={}\n  {}",
                        sync_res.worktree_id,
                        sync_res.base_ref,
                        strategy_name,
                        sync_res.new_head,
                        sync_res.message
                    );
                    if !sync_res.conflict_files.is_empty() {
                        println!("  冲突文件清单（工作区已自动 --abort 回滚保持干净）:");
                        for f in &sync_res.conflict_files {
                            println!("    - {f}");
                        }
                    }
                }
                Ok(())
            }
        },
        Commands::Pr { action } => match action {
            PrAction::Create {
                wt_id,
                title,
                body,
                draft,
                no_push,
            } => {
                let res = rpc_call(
                    socket_path,
                    methods::GIT_CREATE_PR,
                    Some(json!({
                        "worktree_id": wt_id,
                        "title": title,
                        "body": body,
                        "draft": draft,
                        "push_first": !no_push,
                    })),
                )
                .await?;
                let pr: PrCreateResult =
                    serde_json::from_value(res).map_err(|e| format!("解析 PR 结果失败: {e}"))?;
                println!(
                    "已创建{} GitHub PR:\n  url    : {}\n  title  : {}\n  branch : {} -> {}\n  wt_id  : {}",
                    if pr.draft { " Draft" } else { "" },
                    pr.pr_url,
                    pr.title,
                    pr.branch,
                    pr.base_ref,
                    pr.worktree_id
                );
                Ok(())
            }
            PrAction::Checks { wt_id } => {
                let res = rpc_call(
                    socket_path,
                    methods::GIT_PR_CHECKS,
                    Some(json!({ "worktree_id": wt_id })),
                )
                .await?;
                let checks_res: PrChecksResult = serde_json::from_value(res)
                    .map_err(|e| format!("解析 CI 检查结果失败: {e}"))?;
                println!(
                    "=== CI 检查状态 | wt={} | 分支={} ===",
                    checks_res.worktree_id, checks_res.branch
                );
                if let Some(url) = &checks_res.pr_url {
                    println!("  PR 链接 : {url}");
                }
                println!("  摘要    : {}", checks_res.summary);
                if !checks_res.checks.is_empty() {
                    println!("  明细    :");
                    for c in &checks_res.checks {
                        let wf = c
                            .workflow
                            .as_deref()
                            .map(|w| format!(" [{w}]"))
                            .unwrap_or_default();
                        let link = c
                            .link
                            .as_deref()
                            .map(|l| format!(" -> {l}"))
                            .unwrap_or_default();
                        println!(
                            "    - {} | state={} | bucket={}{}{}",
                            c.name, c.state, c.bucket, wf, link
                        );
                    }
                }
                Ok(())
            }
            PrAction::FixCi { wt_id, log } => {
                let res = rpc_call(
                    socket_path,
                    methods::GIT_FEED_CI_TO_AGENT,
                    Some(json!({
                        "worktree_id": wt_id,
                        "custom_failure_log": log,
                    })),
                )
                .await?;
                let feed: FeedCiResult = serde_json::from_value(res)
                    .map_err(|e| format!("解析回灌结果失败: {e}"))?;
                println!(
                    "已将 CI 失败日志回灌给 Agent:\n  wt_id         : {}\n  session_id    : {}\n  failed_checks : {:?}",
                    feed.worktree_id, feed.session_id, feed.failed_checks
                );
                println!("--- 已注入修复提示词 ---\n{}", feed.prompt_sent);
                Ok(())
            }
        },
        Commands::Attach { session_id } => cmd_attach(socket_path, &session_id).await,
        Commands::Race { action } => match action {
            RaceAction::Create(args) => {
                let agents: Vec<AgentKind> = args.agents.into_iter().map(Into::into).collect();
                let res = rpc_call(
                    socket_path,
                    methods::COMPARE_CREATE_RACE,
                    Some(json!({
                        "repo_id": args.repo_id,
                        "prompt_text": args.prompt,
                        "base_ref": args.base,
                        "agents": agents,
                        "verify_cmd": args.verify,
                    })),
                )
                .await?;
                print_race(&res["race"]);
                Ok(())
            }
            RaceAction::Status { race_id, repo } => {
                let res = rpc_call(
                    socket_path,
                    methods::COMPARE_STATUS,
                    Some(json!({
                        "race_id": race_id,
                        "repo_id": repo,
                    })),
                )
                .await?;
                let races = res["races"].as_array().cloned().unwrap_or_default();
                if races.is_empty() {
                    println!("暂无赛马记录。");
                    return Ok(());
                }
                for r in races {
                    print_race(&r);
                    println!();
                }
                Ok(())
            }
            RaceAction::Verify { race_id, wt } => {
                let res = rpc_call(
                    socket_path,
                    methods::COMPARE_RUN_VERIFY,
                    Some(json!({
                        "race_id": race_id,
                        "worktree_id": wt,
                    })),
                )
                .await?;
                print_race(&res["race"]);
                Ok(())
            }
            RaceAction::Pick {
                race_id,
                wt_id,
                keep_losers,
            } => {
                let res = rpc_call(
                    socket_path,
                    methods::COMPARE_PICK_WINNER,
                    Some(json!({
                        "race_id": race_id,
                        "winner_worktree_id": wt_id,
                        "archive_losers": !keep_losers,
                    })),
                )
                .await?;
                println!(
                    "已合并优胜分支! merged_commit={}, 已归档落败 Worktree: {:?}",
                    res["merged_commit"].as_str().unwrap_or("-"),
                    res["archived_worktree_ids"]
                );
                print_race(&res["race"]);
                Ok(())
            }
        },
        Commands::Agents { repo } => {
            let params = repo.map(|id| json!({ "repo_id": id }));
            let res = rpc_call(socket_path, methods::DAEMON_AVAILABLE_AGENTS, params).await?;
            let agents: Vec<AvailableAgentInfo> =
                serde_json::from_value(res["agents"].clone())
                    .map_err(|e| format!("解析可用 Agent 列表失败: {e}"))?;
            if agents.is_empty() {
                println!("未探测到任何 Agent。");
                return Ok(());
            }
            println!(
                "{:<16} {:<10} {:<20} {:<10} {:<8} 路径",
                "ID", "类型", "展示名称", "安装状态", "来源"
            );
            for a in agents {
                let kind_str = serde_json::to_value(a.kind)
                    .ok()
                    .and_then(|v| v.as_str().map(ToOwned::to_owned))
                    .unwrap_or_else(|| "-".to_string());
                let status_str = if a.installed { "已安装" } else { "未安装" };
                let source_str = if a.is_custom { "预设" } else { "内置" };
                let path_str = a.resolved_path.as_deref().unwrap_or("-");
                println!(
                    "{:<16} {:<10} {:<20} {:<10} {:<8} {}",
                    a.id, kind_str, a.display_name, status_str, source_str, path_str
                );
            }
            Ok(())
        }
        Commands::Queue { action } => match action {
            QueueAction::Add {
                session_id,
                prompt,
                now,
            } => {
                let res = rpc_call(
                    socket_path,
                    methods::SESSION_QUEUE_PROMPT,
                    Some(json!({
                        "session_id": session_id,
                        "prompt_text": prompt,
                        "dispatch_if_idle": now,
                    })),
                )
                .await?;
                let item: QueuedPromptItem = serde_json::from_value(res["item"].clone())
                    .map_err(|e| format!("解析排队项失败: {e}"))?;
                let immediate = res["dispatched_immediately"].as_bool().unwrap_or(false);
                let pending_count = res["pending_count"].as_u64().unwrap_or(0);
                if immediate {
                    println!(
                        "会话当前空闲，已立即派发指令 (id={}, pending_count={})",
                        item.id, pending_count
                    );
                } else {
                    println!(
                        "已入队 Steering Queue (id={}, position={}, pending_count={}): {}",
                        item.id, item.position, pending_count, item.prompt_text
                    );
                }
                Ok(())
            }
            QueueAction::Ls {
                session_id,
                history,
            } => {
                let res = rpc_call(
                    socket_path,
                    methods::SESSION_LIST_QUEUE,
                    Some(json!({
                        "session_id": session_id,
                        "include_history": history,
                    })),
                )
                .await?;
                let items: Vec<QueuedPromptItem> = serde_json::from_value(res["items"].clone())
                    .map_err(|e| format!("解析排队列表失败: {e}"))?;
                let pending_count = res["pending_count"].as_u64().unwrap_or(0);
                println!("=== Steering Queue | session={session_id} | 待发送: {pending_count} ===");
                if items.is_empty() {
                    println!("  （队列为空）");
                    return Ok(());
                }
                println!("{:<40} {:<8} {:<12} 指令内容", "ID", "序号", "状态");
                for item in items {
                    let st = serde_json::to_value(item.status)
                        .ok()
                        .and_then(|v| v.as_str().map(ToOwned::to_owned))
                        .unwrap_or_else(|| "-".to_string());
                    println!(
                        "{:<40} {:<8} {:<12} {}",
                        item.id, item.position, st, item.prompt_text
                    );
                }
                Ok(())
            }
            QueueAction::Promote { item_id } => {
                let res = rpc_call(
                    socket_path,
                    methods::SESSION_PROMOTE_QUEUED_PROMPT,
                    Some(json!({ "id": item_id })),
                )
                .await?;
                let item: QueuedPromptItem = serde_json::from_value(res["item"].clone())
                    .map_err(|e| format!("解析置顶结果失败: {e}"))?;
                println!(
                    "已置顶指令 id={} (new_position={}): {}",
                    item.id, item.position, item.prompt_text
                );
                Ok(())
            }
            QueueAction::Rm { item_id } => {
                let res = rpc_call(
                    socket_path,
                    methods::SESSION_REMOVE_QUEUED_PROMPT,
                    Some(json!({ "id": item_id })),
                )
                .await?;
                let removed = res["removed"].as_bool().unwrap_or(false);
                println!(
                    "移除结果: {}",
                    if removed { "已从队列取消" } else { "未找到待发送排队项" }
                );
                Ok(())
            }
            QueueAction::Clear { session_id } => {
                let res = rpc_call(
                    socket_path,
                    methods::SESSION_CLEAR_QUEUE,
                    Some(json!({ "session_id": session_id })),
                )
                .await?;
                println!(
                    "已清空会话 {session_id} 队列，清理条数: {}",
                    res["cleared_count"].as_u64().unwrap_or(0)
                );
                Ok(())
            }
        },
        Commands::Checkpoint { action } => match action {
            CheckpointAction::Create { wt_id, label } => {
                let res = rpc_call(
                    socket_path,
                    methods::CHECKPOINT_CREATE,
                    Some(json!({
                        "worktree_id": wt_id,
                        "label": label,
                    })),
                )
                .await?;
                let cp: WorktreeCheckpoint = serde_json::from_value(res["checkpoint"].clone())
                    .map_err(|e| format!("解析快照结果失败: {e}"))?;
                println!(
                    "已创建零污染轮次快照 #{}:\n  id            : {}\n  worktree_id   : {}\n  label         : {}\n  trigger       : {}\n  files_changed : {}\n  snapshot_oid  : {}\n  snapshot_ref  : {}",
                    cp.seq,
                    cp.id,
                    cp.worktree_id,
                    cp.label,
                    checkpoint_trigger_label(cp.trigger),
                    cp.files_changed,
                    cp.snapshot_oid,
                    cp.snapshot_ref
                );
                Ok(())
            }
            CheckpointAction::Ls { wt_id } => {
                let res = rpc_call(
                    socket_path,
                    methods::CHECKPOINT_LIST,
                    Some(json!({ "worktree_id": wt_id })),
                )
                .await?;
                let checkpoints: Vec<WorktreeCheckpoint> =
                    serde_json::from_value(res["checkpoints"].clone())
                        .map_err(|e| format!("解析快照列表失败: {e}"))?;
                if checkpoints.is_empty() {
                    println!("Worktree {wt_id} 暂无轮次快照。");
                    return Ok(());
                }
                println!(
                    "{:<40} {:<6} {:<16} {:<8} {:<12} 标签",
                    "CHECKPOINT_ID", "轮次", "触发来源", "改动数", "SNAPSHOT_OID"
                );
                for cp in checkpoints {
                    let short_oid: String = cp.snapshot_oid.chars().take(10).collect();
                    println!(
                        "{:<40} #{:<5} {:<16} {:<8} {:<12} {}",
                        cp.id,
                        cp.seq,
                        checkpoint_trigger_label(cp.trigger),
                        cp.files_changed,
                        short_oid,
                        cp.label
                    );
                }
                Ok(())
            }
            CheckpointAction::Diff {
                checkpoint_id,
                vs_working,
            } => {
                let res = rpc_call(
                    socket_path,
                    methods::CHECKPOINT_DIFF,
                    Some(json!({
                        "checkpoint_id": checkpoint_id,
                        "compare_to_working_tree": vs_working,
                    })),
                )
                .await?;
                let diff: GitDiffResponse = serde_json::from_value(res)
                    .map_err(|e| format!("解析快照 Diff 失败: {e}"))?;
                let mode_desc = if vs_working {
                    "快照 vs 当前工作区"
                } else {
                    "快照 vs 基准提交"
                };
                println!(
                    "=== 快照差异 ({}) | wt={} | oid={} | 文件数={} ===",
                    mode_desc,
                    diff.worktree_id,
                    diff.commit_hash.chars().take(10).collect::<String>(),
                    diff.files.len()
                );
                if diff.files.is_empty() {
                    println!("  （无文件差异）");
                    return Ok(());
                }
                for file in diff.files {
                    println!(
                        "\n--- {} [{}] (+{} / -{}) ---",
                        file.path, file.status, file.additions, file.deletions
                    );
                    if file.is_binary {
                        println!("  [二进制文件]");
                        continue;
                    }
                    for hunk in file.hunks {
                        println!("{}", hunk.header);
                        for line in hunk.lines {
                            let prefix = match line.kind {
                                GitDiffLineKind::Context => ' ',
                                GitDiffLineKind::Add => '+',
                                GitDiffLineKind::Del => '-',
                            };
                            println!("{prefix}{}", line.content);
                        }
                    }
                }
                Ok(())
            }
            CheckpointAction::Restore { checkpoint_id } => {
                let res = rpc_call(
                    socket_path,
                    methods::CHECKPOINT_RESTORE,
                    Some(json!({ "checkpoint_id": checkpoint_id })),
                )
                .await?;
                let restore: CheckpointRestoreResult = serde_json::from_value(res)
                    .map_err(|e| format!("解析快照回滚结果失败: {e}"))?;
                println!(
                    "时光倒流回滚完成:\n  已还原至轮次 : #{} ({}) [{}]\n  恢复文件数   : {}\n  清理多余文件 : {}",
                    restore.restored_checkpoint.seq,
                    restore.restored_checkpoint.label,
                    restore.restored_checkpoint.id,
                    restore.restored_files,
                    restore.removed_files
                );
                if let Some(backup) = restore.backup_checkpoint {
                    println!(
                        "  回滚前备份   : #{} ({}) [{}]",
                        backup.seq, backup.label, backup.id
                    );
                }
                Ok(())
            }
            CheckpointAction::Rm { checkpoint_id } => {
                let res = rpc_call(
                    socket_path,
                    methods::CHECKPOINT_DELETE,
                    Some(json!({ "checkpoint_id": checkpoint_id })),
                )
                .await?;
                let deleted = res["deleted"].as_bool().unwrap_or(false);
                println!(
                    "删除结果: {}",
                    if deleted {
                        "已删除快照记录与隐藏 Git 引用"
                    } else {
                        "未找到指定快照"
                    }
                );
                Ok(())
            }
        },
        Commands::Design { action } => match action {
            DesignAction::Status => cmd_design_status(socket_path).await,
            DesignAction::On => cmd_design_on(socket_path).await,
            DesignAction::Off => cmd_design_off(socket_path).await,
        },
        Commands::Bot { action } => cmd_bot(socket_path, action).await,
        Commands::Channel { action } => cmd_channel(socket_path, action).await,
        Commands::Dive { action } => cmd_dive(socket_path, action).await,
        Commands::Memory => cmd_memory(socket_path).await,
        Commands::Cost => cmd_cost(socket_path).await,
        Commands::SecurityCheck => cmd_security_check(socket_path).await,
    }
}

async fn cmd_daemon_start(
    socket_path: &Path,
    db_opt: Option<&Path>,
    foreground: bool,
    daemon_bin_opt: Option<&Path>,
) -> Result<(), String> {
    // 若已在运行直接提示返回
    if rpc_call(socket_path, methods::DAEMON_PING, None)
        .await
        .is_ok()
    {
        println!("Keel Daemon 已在运行（socket: {}）", socket_path.display());
        return Ok(());
    }

    let db_path = db_opt.map(Path::to_path_buf).unwrap_or_else(default_db_path);
    let daemon_bin = resolve_daemon_binary(daemon_bin_opt);

    if foreground {
        let status = Command::new(&daemon_bin)
            .arg("--socket")
            .arg(socket_path)
            .arg("--db")
            .arg(&db_path)
            .status()
            .map_err(|e| format!("启动 `{}` 失败: {e}", daemon_bin.display()))?;
        if !status.success() {
            return Err(format!("keel-daemon 异常退出: {status}"));
        }
        return Ok(());
    }

    if let Some(parent) = socket_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("创建目录 `{}` 失败: {e}", parent.display()))?;
        }
    }
    let log_path = PathBuf::from(format!("{}.log", socket_path.display()));
    let log_file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)
        .map_err(|e| format!("打开日志文件 `{}` 失败: {e}", log_path.display()))?;
    let log_err = log_file
        .try_clone()
        .map_err(|e| format!("克隆日志句柄失败: {e}"))?;

    let mut cmd = Command::new(&daemon_bin);
    cmd.arg("--socket")
        .arg(socket_path)
        .arg("--db")
        .arg(&db_path)
        .stdin(Stdio::null())
        .stdout(Stdio::from(log_file))
        .stderr(Stdio::from(log_err));

    let child = cmd
        .spawn()
        .map_err(|e| format!("后台启动 `{}` 失败: {e}", daemon_bin.display()))?;

    // 轮询等待 socket 就绪（最多 5 秒）
    for _ in 0..50 {
        if socket_path.exists()
            && rpc_call(socket_path, methods::DAEMON_PING, None)
                .await
                .is_ok()
        {
            println!(
                "Keel Daemon 已后台启动 (pid={}, socket={})",
                child.id(),
                socket_path.display()
            );
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    Err(format!(
        "keel-daemon 启动超时，请查看日志: {}",
        log_path.display()
    ))
}

async fn cmd_daemon_stop(socket_path: &Path) -> Result<(), String> {
    let pid_path = pid_lock_path_for_socket(socket_path);
    let pid: libc::pid_t = if pid_path.exists() {
        let raw = std::fs::read_to_string(&pid_path)
            .map_err(|e| format!("读取 PID 锁文件 `{}` 失败: {e}", pid_path.display()))?;
        raw.trim()
            .parse()
            .map_err(|_| format!("PID 锁文件内容无效: {raw}"))?
    } else if let Ok(info) = rpc_call(socket_path, methods::DAEMON_INFO, None).await {
        info["pid"]
            .as_i64()
            .ok_or_else(|| "无法从 daemon.info 获取 PID".to_string())? as libc::pid_t
    } else {
        println!("未发现正在运行的 Keel Daemon。");
        return Ok(());
    };

    let rc = unsafe { libc::kill(pid, libc::SIGTERM) };
    if rc != 0 {
        return Err(format!(
            "向 PID {pid} 发送 SIGTERM 失败: {}",
            std::io::Error::last_os_error()
        ));
    }

    for _ in 0..50 {
        if !socket_path.exists() && unsafe { libc::kill(pid, 0) } != 0 {
            println!("Keel Daemon (PID={pid}) 已停止。");
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    Err(format!("等待 Keel Daemon (PID={pid}) 退出超时"))
}

async fn cmd_daemon_status(socket_path: &Path) -> Result<(), String> {
    let _ping = rpc_call(socket_path, methods::DAEMON_PING, None).await?;
    let info = rpc_call(socket_path, methods::DAEMON_INFO, None).await?;
    println!("Keel Daemon 运行中:");
    println!("  版本            : {}", info["version"].as_str().unwrap_or("-"));
    println!("  PID             : {}", info["pid"].as_u64().unwrap_or(0));
    println!("  运行时长        : {}s", info["uptime_sec"].as_u64().unwrap_or(0));
    println!(
        "  Daemon RSS      : {}",
        format_bytes(info["daemon_rss_bytes"].as_u64().unwrap_or(0))
    );
    println!(
        "  Socket 路径     : {}",
        info["socket_path"].as_str().unwrap_or("-")
    );
    println!(
        "  TCP 监听端口数  : {}",
        info["listening_tcp_ports"].as_u64().unwrap_or(0)
    );
    Ok(())
}

async fn cmd_attach(socket_path: &Path, session_id: &str) -> Result<(), String> {
    let stream = UnixStream::connect(socket_path)
        .await
        .map_err(|e| format!("连接 UDS `{}` 失败: {e}", socket_path.display()))?;
    let (mut reader, mut writer) = split(stream);

    // 1. 发送 session.attach 并读取精确匹配的 RPC 响应
    let attach_req = RpcRequest::new(
        RpcId::Number(1),
        methods::SESSION_ATTACH,
        Some(json!({ "session_id": session_id })),
    );
    let attach_frame =
        Frame::rpc_json(0, &attach_req).map_err(|e| format!("构造 attach 请求失败: {e}"))?;
    write_frame(&mut writer, &attach_frame)
        .await
        .map_err(|e| format!("发送 attach 请求失败: {e}"))?;

    let mut pre_pty_chunks: Vec<Vec<u8>> = Vec::new();
    let stream_id: u32 = loop {
        let frame = read_frame(&mut reader)
            .await
            .map_err(|e| format!("读取 attach 响应失败: {e}"))?
            .ok_or_else(|| "Daemon 意外断开连接".to_string())?;
        match frame.frame_type {
            FrameType::RpcJson => {
                if let Ok(resp) = frame.parse_rpc_json::<RpcResponse>() {
                    if resp.id == Some(RpcId::Number(1)) {
                        if let Some(err) = resp.error {
                            return Err(format!("attach 失败 ({}): {}", err.code, err.message));
                        }
                        let result = resp.result.unwrap_or(Value::Null);
                        let sid = result["stream_id"]
                            .as_u64()
                            .ok_or_else(|| "attach 响应缺少 stream_id".to_string())?;
                        break sid as u32;
                    }
                }
            }
            FrameType::PtyOutput => {
                pre_pty_chunks.push(frame.payload.to_vec());
            }
            _ => {}
        }
    };

    // 2. 进入终端 Raw Mode，并在 RAII 退出时自动恢复
    let _raw_guard = RawModeGuard::enter().map_err(|e| format!("进入终端 raw mode 失败: {e}"))?;

    // 先输出任何提前到达的缓冲
    {
        let mut stdout = std::io::stdout().lock();
        for c in pre_pty_chunks {
            let _ = stdout.write_all(&c);
        }
        let _ = stdout.flush();
    }

    // 发送初始终端窗口尺寸
    if let Ok((cols, rows)) = crossterm::terminal::size() {
        let resize_frame = Frame::pty_resize(stream_id, cols, rows);
        let _ = write_frame(&mut writer, &resize_frame).await;
    }

    // 启动阻塞式 stdin 读线程，检测 Ctrl+] (0x1d) 脱离
    let (stdin_tx, mut stdin_rx) = mpsc::unbounded_channel::<Vec<u8>>();
    std::thread::spawn(move || {
        let mut stdin = std::io::stdin().lock();
        let mut buf = [0u8; 1024];
        loop {
            match stdin.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    if stdin_tx.send(buf[..n].to_vec()).is_err() {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
    });

    #[cfg(unix)]
    let mut sigwinch =
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::window_change())
            .map_err(|e| format!("监听 SIGWINCH 失败: {e}"))?;
    let mut hb_interval = tokio::time::interval(Duration::from_secs(15));

    let mut detached_by_user = false;
    loop {
        tokio::select! {
            res = read_frame(&mut reader) => {
                match res {
                    Ok(Some(frame)) => {
                        match frame.frame_type {
                            FrameType::PtyOutput if frame.stream_id == stream_id => {
                                let mut stdout = std::io::stdout().lock();
                                let _ = stdout.write_all(&frame.payload);
                                let _ = stdout.flush();
                            }
                            FrameType::RpcJson => {
                                // 若收到服务端事件如 pty_resync 或退出通知，可视需要处理
                                if let Ok(val) = frame.parse_rpc_json::<Value>() {
                                    if val.get("method").and_then(|m| m.as_str()) == Some("event.agent_state") {
                                        let st = val.pointer("/params/state").and_then(|v| v.as_str()).unwrap_or("");
                                        let sid = val.pointer("/params/session_id").and_then(|v| v.as_str()).unwrap_or("");
                                        if sid == session_id && (st == "done" || st == "error") {
                                            // 会话进程已自然结束，稍微等待输出刷完即可退出
                                        }
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                    Ok(None) | Err(_) => break,
                }
            }
            maybe_bytes = stdin_rx.recv() => {
                let Some(bytes) = maybe_bytes else {
                    break;
                };
                // 0x1d 为 Ctrl+] 脱离热键
                if let Some(pos) = bytes.iter().position(|&b| b == 0x1d) {
                    if pos > 0 {
                        if let Ok(in_frame) = Frame::pty_input(stream_id, Bytes::copy_from_slice(&bytes[..pos])) {
                            let _ = write_frame(&mut writer, &in_frame).await;
                        }
                    }
                    detached_by_user = true;
                    break;
                }
                if let Ok(in_frame) = Frame::pty_input(stream_id, Bytes::from(bytes)) {
                    if write_frame(&mut writer, &in_frame).await.is_err() {
                        break;
                    }
                }
            }
            _ = sigwinch.recv() => {
                if let Ok((cols, rows)) = crossterm::terminal::size() {
                    let resize_frame = Frame::pty_resize(stream_id, cols, rows);
                    let _ = write_frame(&mut writer, &resize_frame).await;
                }
            }
            _ = hb_interval.tick() => {
                let ts = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_millis() as u64;
                let _ = write_frame(&mut writer, &Frame::heartbeat(ts)).await;
            }
        }
    }

    if detached_by_user {
        let detach_req = RpcRequest::new(
            RpcId::Number(2),
            methods::SESSION_DETACH,
            Some(json!({ "session_id": session_id })),
        );
        if let Ok(f) = Frame::rpc_json(0, &detach_req) {
            let _ = write_frame(&mut writer, &f).await;
        }
    }

    drop(_raw_guard);
    if detached_by_user {
        println!("\r\n[keel] 已脱离会话 {session_id}（进程仍在后台运行）。");
    }
    Ok(())
}

async fn cmd_design_status(socket_path: &Path) -> Result<(), String> {
    let ext = rpc_call(socket_path, methods::EXTENSION_STATUS, None).await?;
    let info = rpc_call(socket_path, methods::DAEMON_INFO, None).await?;
    let enabled = ext["enabled"].as_bool().unwrap_or(false);
    let listen_addr = ext["listen_addr"].as_str().unwrap_or("-");
    let token_active = ext["pairing_token_active"].as_bool().unwrap_or(false);
    let ports = info["listening_tcp_ports"].as_u64().unwrap_or(0);

    println!("=== Chrome Design Mode 扩展网关状态 ===");
    println!(
        "  网关状态        : {}",
        if enabled {
            "已临时开启（Design Mode）"
        } else {
            "已关闭（默认零端口安全模式）"
        }
    );
    println!("  监听地址        : {listen_addr}");
    println!(
        "  配对 Token      : {}",
        if token_active { "已激活（32 字节随机）" } else { "未生成" }
    );
    println!("  TCP 监听端口数  : {ports}");
    Ok(())
}

async fn cmd_design_on(socket_path: &Path) -> Result<(), String> {
    let res = rpc_call(
        socket_path,
        methods::EXTENSION_TOGGLE,
        Some(json!({ "enabled": true })),
    )
    .await?;
    let info = rpc_call(socket_path, methods::DAEMON_INFO, None).await?;

    let addr = res["listen_addr"].as_str().unwrap_or("-");
    let token = res["pairing_token"].as_str().unwrap_or("-");
    let ports = info["listening_tcp_ports"].as_u64().unwrap_or(0);

    println!("=== Chrome Design Mode 本地网关已开启 ===");
    println!("  监听地址 (Host) : {addr}");
    println!("  一次性配对 Token: {token}");
    println!("  当前 TCP 端口数 : {ports}（仅限 127.0.0.1 回环 + Host/Origin 校验）");
    println!();
    println!("Chrome 扩展加载与配对步骤:");
    println!("  1. 在 Chrome 地址栏打开 chrome://extensions 并启用右上角「开发者模式」；");
    println!("  2. 点击「加载已解压的扩展程序」，选择仓库目录下的:");
    println!("     extensions/chrome-design-mode");
    println!("  3. 点击扩展图标，填入监听地址 `{addr}` 与上方 64 位配对 Token 即可拾取页面元素；");
    println!("  4. 使用完毕后请执行 `keel design off` 立即释放端口回归 0 监听。");
    Ok(())
}

async fn cmd_design_off(socket_path: &Path) -> Result<(), String> {
    let res = rpc_call(
        socket_path,
        methods::EXTENSION_TOGGLE,
        Some(json!({ "enabled": false })),
    )
    .await?;
    let info = rpc_call(socket_path, methods::DAEMON_INFO, None).await?;
    let enabled = res["enabled"].as_bool().unwrap_or(false);
    let ports = info["listening_tcp_ports"].as_u64().unwrap_or(1);

    if enabled || ports != 0 {
        return Err(format!(
            "关闭扩展网关后端口未归零 (enabled={enabled}, listening_tcp_ports={ports})"
        ));
    }

    println!("=== Chrome Design Mode 本地网关已关闭 ===");
    println!("  监听端口已释放，当前 listening_tcp_ports = 0（已回归默认零端口状态）。");
    Ok(())
}

async fn cmd_bot(socket_path: &Path, action: BotAction) -> Result<(), String> {
    match action {
        BotAction::Chat { message, source } => {
            let res = rpc_call(
                socket_path,
                methods::BOT_CHAT,
                Some(json!({
                    "message": message,
                    "source": source,
                })),
            )
            .await?;
            let chat: BotChatResult =
                serde_json::from_value(res).map_err(|e| format!("解析 BotChatResult 失败: {e}"))?;
            println!("=== Keel Personal Bot ({}) ===", chat.provider_used);
            if !chat.tool_calls.is_empty() {
                println!("--- 已调度控制面工具 ({}) ---", chat.tool_calls.len());
                for tc in &chat.tool_calls {
                    let st = if tc.success { "成功" } else { "失败" };
                    println!(
                        "  • [{}] {} ({}ms): {}",
                        st, tc.tool_name, tc.duration_ms, tc.output_summary
                    );
                }
                println!();
            }
            println!("{}", chat.assistant_message.content);
            Ok(())
        }
        BotAction::History { limit, clear } => {
            if clear {
                let res = rpc_call(socket_path, methods::BOT_CLEAR_HISTORY, None).await?;
                println!(
                    "已清空 Personal Bot 历史消息，删除条数: {}",
                    res["cleared_count"].as_u64().unwrap_or(0)
                );
                return Ok(());
            }
            let res = rpc_call(
                socket_path,
                methods::BOT_HISTORY,
                Some(json!({ "limit": limit })),
            )
            .await?;
            let messages: Vec<BotMessage> = serde_json::from_value(res["messages"].clone())
                .map_err(|e| format!("解析对话历史失败: {e}"))?;
            if messages.is_empty() {
                println!("暂无 Personal Bot 对话历史。");
                return Ok(());
            }
            println!("=== Personal Bot 对话历史（最近 {} 条）===", messages.len());
            for msg in messages {
                let role_label = match msg.role {
                    BotMessageRole::User => "USER",
                    BotMessageRole::Assistant => "BOT",
                    BotMessageRole::Tool => "TOOL",
                    BotMessageRole::System => "SYSTEM",
                };
                println!("\n[{role_label} | source={}] {}", msg.source, msg.content);
                if !msg.tool_calls.is_empty() {
                    let names: Vec<&str> = msg
                        .tool_calls
                        .iter()
                        .map(|t| t.tool_name.as_str())
                        .collect();
                    println!("  └─ 调用工具: {}", names.join(", "));
                }
            }
            Ok(())
        }
        BotAction::Memory { show: _, append } => {
            if let Some(note) = append {
                let res = rpc_call(
                    socket_path,
                    methods::BOT_UPDATE_MEMORY,
                    Some(json!({ "append_memory": note })),
                )
                .await?;
                let docs: BotMemoryDocs = serde_json::from_value(res)
                    .map_err(|e| format!("解析 BotMemoryDocs 失败: {e}"))?;
                println!(
                    "已追加长期记忆至 {}/MEMORY.md:\n\n{}",
                    docs.bot_dir, docs.memory_md
                );
            } else {
                let res = rpc_call(socket_path, methods::BOT_GET_MEMORY, None).await?;
                let docs: BotMemoryDocs = serde_json::from_value(res)
                    .map_err(|e| format!("解析 BotMemoryDocs 失败: {e}"))?;
                println!("=== MEMORY.md ({}/MEMORY.md) ===\n", docs.bot_dir);
                println!("{}", docs.memory_md);
            }
            Ok(())
        }
        BotAction::Soul => {
            let res = rpc_call(socket_path, methods::BOT_GET_MEMORY, None).await?;
            let docs: BotMemoryDocs = serde_json::from_value(res)
                .map_err(|e| format!("解析 BotMemoryDocs 失败: {e}"))?;
            println!("=== SOUL.md ({}/SOUL.md) ===\n", docs.bot_dir);
            println!("{}", docs.soul_md);
            Ok(())
        }
        BotAction::Config {
            provider,
            model,
            api_base,
            api_key_env,
            cli_agent,
            max_tool_steps,
        } => {
            let has_updates = provider.is_some()
                || model.is_some()
                || api_base.is_some()
                || api_key_env.is_some()
                || cli_agent.is_some()
                || max_tool_steps.is_some();

            let cur_val = rpc_call(socket_path, methods::BOT_GET_CONFIG, None).await?;
            let mut cfg: BotBrainConfig = serde_json::from_value(cur_val)
                .map_err(|e| format!("解析 BotBrainConfig 失败: {e}"))?;

            if has_updates {
                if let Some(p) = provider {
                    cfg.provider = p.into();
                }
                if let Some(a) = cli_agent {
                    cfg.cli_agent = Some(a.into());
                }
                if let Some(m) = model {
                    cfg.model = if m.trim().is_empty() { None } else { Some(m) };
                }
                if let Some(b) = api_base {
                    cfg.api_base_url = if b.trim().is_empty() { None } else { Some(b) };
                }
                if let Some(k) = api_key_env {
                    cfg.api_key_env = if k.trim().is_empty() { None } else { Some(k) };
                }
                if let Some(steps) = max_tool_steps {
                    cfg.max_tool_steps = steps;
                }
                let saved_val = rpc_call(
                    socket_path,
                    methods::BOT_SET_CONFIG,
                    Some(serde_json::to_value(&cfg).map_err(|e| e.to_string())?),
                )
                .await?;
                cfg = serde_json::from_value(saved_val)
                    .map_err(|e| format!("解析更新后的 BotBrainConfig 失败: {e}"))?;
                println!("Personal Bot 大脑配置已更新:");
            } else {
                println!("Personal Bot 当前大脑配置:");
            }
            print_bot_config(&cfg);
            Ok(())
        }
        BotAction::Patrol { action } => cmd_patrol(socket_path, action).await,
    }
}

async fn cmd_patrol(socket_path: &Path, action: PatrolAction) -> Result<(), String> {
    match action {
        PatrolAction::Create {
            name,
            prompt,
            interval,
            notify,
        } => {
            let res = rpc_call(
                socket_path,
                methods::BOT_PATROL_CREATE,
                Some(json!({
                    "name": name,
                    "prompt": prompt,
                    "interval_minutes": interval,
                    "enabled": true,
                    "notify_channels": notify,
                })),
            )
            .await?;
            let patrol: BotPatrolJob = serde_json::from_value(res["patrol"].clone())
                .map_err(|e| format!("解析 BotPatrolJob 失败: {e}"))?;
            println!(
                "已创建定时巡逻任务:\n  id               : {}\n  name             : {}\n  interval_minutes : {}\n  enabled          : {}\n  notify_channels  : {}\n  prompt           : {}",
                patrol.id,
                patrol.name,
                patrol.interval_minutes,
                patrol.enabled,
                patrol.notify_channels,
                patrol.prompt
            );
            Ok(())
        }
        PatrolAction::Ls => {
            let res = rpc_call(socket_path, methods::BOT_PATROL_LIST, None).await?;
            let patrols: Vec<BotPatrolJob> = serde_json::from_value(res["patrols"].clone())
                .map_err(|e| format!("解析巡逻列表失败: {e}"))?;
            if patrols.is_empty() {
                println!("暂无定时巡逻任务。");
                return Ok(());
            }
            println!(
                "{:<40} {:<18} {:<8} {:<8} {:<8} {:<10} 最近摘要",
                "PATROL_ID", "名称", "间隔(m)", "启用", "推送", "上次结果"
            );
            for p in patrols {
                let status = match p.last_success {
                    Some(true) => "成功",
                    Some(false) => "失败",
                    None => "未执行",
                };
                println!(
                    "{:<40} {:<18} {:<8} {:<8} {:<8} {:<10} {}",
                    p.id,
                    p.name,
                    p.interval_minutes,
                    if p.enabled { "是" } else { "否" },
                    if p.notify_channels { "是" } else { "否" },
                    status,
                    p.last_summary.as_deref().unwrap_or("-"),
                );
            }
            Ok(())
        }
        PatrolAction::Run { id } => {
            let res = rpc_call(
                socket_path,
                methods::BOT_PATROL_RUN_NOW,
                Some(json!({ "patrol_id": id })),
            )
            .await?;
            let run: PatrolRunResult = serde_json::from_value(res)
                .map_err(|e| format!("解析 PatrolRunResult 失败: {e}"))?;
            println!(
                "=== 巡逻任务执行完成: {} ({}) ===",
                run.patrol.name, run.patrol.id
            );
            println!("  执行成功       : {}", run.patrol.last_success.unwrap_or(false));
            println!("  调度工具次数   : {}", run.tool_calls_count);
            println!("  已推送通道数   : {}", run.notified_channels);
            println!("  耗时           : {}ms", run.duration_ms);
            println!("\n{}", run.assistant_reply);
            Ok(())
        }
        PatrolAction::Toggle { id, enabled } => {
            let res = rpc_call(
                socket_path,
                methods::BOT_PATROL_TOGGLE,
                Some(json!({
                    "patrol_id": id,
                    "enabled": enabled,
                })),
            )
            .await?;
            let patrol: BotPatrolJob = serde_json::from_value(res["patrol"].clone())
                .map_err(|e| format!("解析 BotPatrolJob 失败: {e}"))?;
            println!(
                "巡逻任务 `{}` ({}) 已更新为: {}",
                patrol.name,
                patrol.id,
                if patrol.enabled { "已启用" } else { "已暂停" }
            );
            Ok(())
        }
        PatrolAction::Rm { id } => {
            let res = rpc_call(
                socket_path,
                methods::BOT_PATROL_DELETE,
                Some(json!({ "patrol_id": id })),
            )
            .await?;
            println!(
                "删除结果: {}",
                if res["deleted"].as_bool().unwrap_or(false) {
                    "已删除巡逻任务"
                } else {
                    "未找到指定巡逻任务"
                }
            );
            Ok(())
        }
    }
}

async fn cmd_channel(socket_path: &Path, action: ChannelAction) -> Result<(), String> {
    match action {
        ChannelAction::Add {
            name,
            kind,
            id,
            api_base,
            token_env,
            webhook_env,
            secret_env,
            chat_ids,
            poll,
            disabled,
        } => {
            let channel_kind: ChannelKind = kind.into();
            let res = rpc_call(
                socket_path,
                methods::CHANNEL_UPSERT,
                Some(json!({
                    "id": id,
                    "name": name,
                    "kind": channel_kind,
                    "enabled": !disabled,
                    "api_base_url": api_base,
                    "token_env": token_env,
                    "webhook_url_env": webhook_env,
                    "signing_secret_env": secret_env,
                    "allowed_chat_ids": chat_ids,
                    "poll_inbound": poll,
                })),
            )
            .await?;
            let ch: RemoteChannelConfig = serde_json::from_value(res["channel"].clone())
                .map_err(|e| format!("解析 RemoteChannelConfig 失败: {e}"))?;
            println!(
                "已保存零端口远程通道:\n  id                 : {}\n  name               : {}\n  kind               : {}\n  enabled            : {}\n  poll_inbound       : {}\n  token_env          : {}\n  webhook_url_env    : {}\n  signing_secret_env : {}\n  allowed_chat_ids   : {:?}",
                ch.id,
                ch.name,
                channel_kind_label(ch.kind),
                ch.enabled,
                ch.poll_inbound,
                ch.token_env.as_deref().unwrap_or("-"),
                ch.webhook_url_env.as_deref().unwrap_or("-"),
                ch.signing_secret_env.as_deref().unwrap_or("-"),
                ch.allowed_chat_ids
            );
            Ok(())
        }
        ChannelAction::Ls => {
            let res = rpc_call(socket_path, methods::CHANNEL_LIST, None).await?;
            let channels: Vec<RemoteChannelConfig> =
                serde_json::from_value(res["channels"].clone())
                    .map_err(|e| format!("解析远程通道列表失败: {e}"))?;
            if channels.is_empty() {
                println!("暂无已配置的远程消息通道。");
                return Ok(());
            }
            println!(
                "{:<40} {:<18} {:<16} {:<6} {:<8} {:<20} 白名单",
                "CHANNEL_ID", "名称", "类型", "启用", "轮询", "凭据环境变量"
            );
            for ch in channels {
                let env_ref = ch
                    .token_env
                    .as_deref()
                    .or(ch.webhook_url_env.as_deref())
                    .unwrap_or("-");
                println!(
                    "{:<40} {:<18} {:<16} {:<6} {:<8} {:<20} {:?}",
                    ch.id,
                    ch.name,
                    channel_kind_label(ch.kind),
                    if ch.enabled { "是" } else { "否" },
                    if ch.poll_inbound { "是" } else { "否" },
                    env_ref,
                    ch.allowed_chat_ids
                );
            }
            Ok(())
        }
        ChannelAction::Test { id } => {
            let res = rpc_call(
                socket_path,
                methods::CHANNEL_TEST,
                Some(json!({ "channel_id": id })),
            )
            .await?;
            let test: ChannelTestResult = serde_json::from_value(res)
                .map_err(|e| format!("解析 ChannelTestResult 失败: {e}"))?;
            println!(
                "通道连通性测试 [{} | {}]:\n  ok          : {}\n  status_code : {}\n  message     : {}",
                test.channel_id,
                channel_kind_label(test.kind),
                test.ok,
                test.status_code
                    .map(|c| c.to_string())
                    .unwrap_or_else(|| "-".to_string()),
                test.message
            );
            if !test.ok {
                return Err(format!("通道测试未通过: {}", test.message));
            }
            Ok(())
        }
        ChannelAction::Rm { id } => {
            let res = rpc_call(
                socket_path,
                methods::CHANNEL_DELETE,
                Some(json!({ "channel_id": id })),
            )
            .await?;
            println!(
                "删除结果: {}",
                if res["deleted"].as_bool().unwrap_or(false) {
                    "已删除远程通道"
                } else {
                    "未找到指定远程通道"
                }
            );
            Ok(())
        }
    }
}

fn channel_kind_label(kind: ChannelKind) -> &'static str {
    match kind {
        ChannelKind::Telegram => "telegram",
        ChannelKind::Feishu => "feishu",
        ChannelKind::GenericWebhook => "generic_webhook",
    }
}

async fn cmd_dive(socket_path: &Path, action: DiveAction) -> Result<(), String> {
    match action {
        DiveAction::Status => {
            let res = rpc_call(socket_path, methods::DIVE_STATUS, None).await?;
            let st: DiveExecutorStatus = serde_json::from_value(res)
                .map_err(|e| format!("解析 DiveExecutorStatus 失败: {e}"))?;
            println!("=== KeelDive 桌面执行臂状态 ===");
            println!(
                "  执行端连接状态   : {}",
                if st.connected {
                    format!("已连接 (client_id={})", st.client_id.unwrap_or(0))
                } else {
                    "未连接（请打开 Keel.app 桌面端）".to_string()
                }
            );
            println!(
                "  辅助功能权限     : {}",
                if st.accessibility_granted { "已授权" } else { "未授权" }
            );
            println!(
                "  屏幕录制权限     : {}",
                if st.screen_recording_granted { "已授权" } else { "未授权" }
            );
            println!(
                "  默认 Dry-Run     : {}",
                if st.dry_run_default { "开启（安全预览）" } else { "关闭" }
            );
            println!(
                "  急停护栏状态     : {}",
                if st.is_aborted { "已触发急停" } else { "正常守卫中" }
            );
            println!("  隐私应用黑名单数 : {}", st.privacy_blacklist_count);
            println!("  累计执行动作数   : {}", st.recent_actions_count);
            Ok(())
        }
        DiveAction::Observe {
            screenshot,
            max_elements,
        } => {
            let res = rpc_call(
                socket_path,
                methods::DIVE_OBSERVE,
                Some(json!({
                    "include_screenshot": screenshot,
                    "annotate_set_of_mark": true,
                    "max_elements": max_elements,
                })),
            )
            .await?;
            if let Some(summary) = res["summary"].as_str().filter(|s| !s.trim().is_empty()) {
                println!("{summary}");
            } else {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&res).unwrap_or_else(|_| res.to_string())
                );
            }
            Ok(())
        }
        DiveAction::Run {
            kind,
            mark,
            x,
            y,
            text,
            keys,
            app,
            url,
            reason,
            execute,
            allow_high_risk,
        } => {
            let dry_run = !execute;
            let keys_val = if keys.is_empty() {
                Value::Null
            } else {
                json!(keys)
            };
            let action_payload = json!({
                "kind": kind.as_str(),
                "mark_id": mark,
                "x": x,
                "y": y,
                "text": text,
                "keys": keys_val,
                "app_name_or_bundle_id": app,
                "url": url,
                "reason": reason.unwrap_or_else(|| format!("keel dive run --kind {}", kind.as_str())),
            });
            let res = rpc_call(
                socket_path,
                methods::DIVE_EXECUTE,
                Some(json!({
                    "action": action_payload,
                    "dry_run": dry_run,
                    "allow_high_risk": allow_high_risk,
                })),
            )
            .await?;
            let res_dry_run = res["dry_run"]
                .as_bool()
                .or_else(|| res["dryRun"].as_bool())
                .unwrap_or(dry_run);
            let executed = res["executed"].as_bool().unwrap_or(false);
            let aborted = res["aborted"].as_bool().unwrap_or(false);
            let risk = res["risk_level"]
                .as_str()
                .or_else(|| res.pointer("/risk/level").and_then(|v| v.as_str()))
                .unwrap_or("low");
            let msg = res["message"]
                .as_str()
                .or_else(|| res["summary"].as_str())
                .unwrap_or("已完成");
            println!("=== KeelDive 动作执行回执 ===");
            println!("  动作类型  : {}", kind.as_str());
            println!("  Dry-Run   : {res_dry_run}");
            println!("  已执行    : {executed}");
            println!("  已急停    : {aborted}");
            println!("  风险等级  : {risk}");
            println!("  结果说明  : {msg}");
            if let Some(pt) = res.get("resolved_point").filter(|v| !v.is_null()) {
                println!(
                    "  解析坐标  : ({}, {})",
                    pt["x"].as_f64().unwrap_or(0.0),
                    pt["y"].as_f64().unwrap_or(0.0)
                );
            }
            Ok(())
        }
        DiveAction::Abort { reason } => {
            let res = rpc_call(
                socket_path,
                methods::DIVE_ABORT,
                Some(json!({ "reason": reason })),
            )
            .await?;
            println!(
                "KeelDive 急停已触发: {}",
                res["summary"]
                    .as_str()
                    .or_else(|| res["reason"].as_str())
                    .unwrap_or("aborted")
            );
            Ok(())
        }
        DiveAction::Audit { limit } => {
            let res = rpc_call(
                socket_path,
                methods::DIVE_AUDIT_LOG,
                Some(json!({ "limit": limit })),
            )
            .await?;
            let records: Vec<DiveAuditRecord> = serde_json::from_value(res["records"].clone())
                .map_err(|e| format!("解析 Dive 审计日志失败: {e}"))?;
            if records.is_empty() {
                println!("暂无 KeelDive 桌面操作审计记录。");
                return Ok(());
            }
            println!(
                "{:<38} {:<9} {:<8} {:<6} {:<6} {:<8} 摘要",
                "AUDIT_ID", "指令", "DRY_RUN", "执行", "急停", "风险"
            );
            for rec in records {
                let cmd_str = match rec.command {
                    DiveCommandKind::Observe => "observe",
                    DiveCommandKind::Execute => "execute",
                    DiveCommandKind::Abort => "abort",
                };
                println!(
                    "{:<38} {:<9} {:<8} {:<6} {:<6} {:<8} {}",
                    rec.id,
                    cmd_str,
                    if rec.dry_run { "是" } else { "否" },
                    if rec.executed { "是" } else { "否" },
                    if rec.aborted { "是" } else { "否" },
                    rec.risk_level,
                    rec.summary
                );
            }
            Ok(())
        }
    }
}

fn print_bot_config(cfg: &BotBrainConfig) {
    let provider_str = serde_json::to_value(cfg.provider)
        .ok()
        .and_then(|v| v.as_str().map(ToOwned::to_owned))
        .unwrap_or_else(|| "-".to_string());
    let cli_str = cfg
        .cli_agent
        .and_then(|a| serde_json::to_value(a).ok())
        .and_then(|v| v.as_str().map(ToOwned::to_owned))
        .unwrap_or_else(|| "-".to_string());
    println!("  provider       : {provider_str}");
    println!("  cli_agent      : {cli_str}");
    println!(
        "  model          : {}",
        cfg.model.as_deref().unwrap_or("(默认)")
    );
    println!(
        "  api_base_url   : {}",
        cfg.api_base_url.as_deref().unwrap_or("(默认)")
    );
    println!(
        "  api_key_env    : {}",
        cfg.api_key_env.as_deref().unwrap_or("(未设置)")
    );
    println!("  max_tool_steps : {}", cfg.max_tool_steps);
}

async fn cmd_memory(socket_path: &Path) -> Result<(), String> {
    let info = rpc_call(socket_path, methods::DAEMON_INFO, None).await?;
    let wt_res = rpc_call(
        socket_path,
        methods::WORKTREE_LIST,
        Some(json!({ "include_archived": false })),
    )
    .await?;
    let summary = rpc_call(socket_path, methods::MEMORY_SUMMARY, None).await?;

    println!("=== Keel 全局内存与重复 MCP 账单 ===");
    println!(
        "Daemon (PID={}) 真实 RSS : {}",
        info["pid"].as_u64().unwrap_or(0),
        format_bytes(summary["daemon_rss_bytes"].as_u64().unwrap_or(0))
    );
    println!(
        "活跃 Worktree 合计 RSS   : {}",
        format_bytes(summary["total_worktrees_rss_bytes"].as_u64().unwrap_or(0))
    );

    let items = wt_res["worktrees"].as_array().cloned().unwrap_or_default();
    if !items.is_empty() {
        println!("\n--- 各 Worktree 进程树内存明细 ---");
        for item in items {
            let wt = &item["worktree"];
            let m = &item["metrics"];
            let total = m["total_rss_bytes"].as_u64().unwrap_or(0);
            let agent = m["agent_rss_bytes"].as_u64().unwrap_or(0);
            let mcp = m["mcp_rss_bytes"].as_u64().unwrap_or(0);
            let dev = m["dev_server_rss_bytes"].as_u64().unwrap_or(0);
            let ports = m["listening_ports"].as_array().cloned().unwrap_or_default();
            let port_list: Vec<String> = ports
                .iter()
                .filter_map(|p| p.as_u64().map(|n| n.to_string()))
                .collect();
            println!(
                "• {} ({}) | 总计: {} [Agent: {}, MCP: {}, DevServer: {}] | 监听端口: [{}]",
                wt["name"].as_str().unwrap_or("-"),
                wt["id"].as_str().unwrap_or("-"),
                format_bytes(total),
                format_bytes(agent),
                format_bytes(mcp),
                format_bytes(dev),
                port_list.join(", ")
            );
        }
    }

    let dup_groups = summary["duplicate_mcp_groups"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    println!("\n--- 重复 MCP Server 浪费内存审计 ---");
    if dup_groups.is_empty() {
        println!("未检测到跨 Worktree 重复拉起的 MCP Server。");
    } else {
        for g in dup_groups {
            println!(
                "• 签名: {}\n  实例数: {} | 总占用: {} | 可节省浪费: {} | 涉及 Worktrees: {:?}",
                g["server_signature"].as_str().unwrap_or("-"),
                g["instance_count"].as_u64().unwrap_or(0),
                format_bytes(g["total_rss_bytes"].as_u64().unwrap_or(0)),
                format_bytes(g["wasted_rss_bytes"].as_u64().unwrap_or(0)),
                g["worktree_ids"],
            );
        }
    }

    Ok(())
}

async fn cmd_cost(socket_path: &Path) -> Result<(), String> {
    let res = rpc_call(socket_path, methods::COST_SUMMARY, None).await?;
    let summary: CostSummary =
        serde_json::from_value(res).map_err(|e| format!("解析 CostSummary 失败: {e}"))?;

    println!("=== Keel 真实 Token 用量与 USD 成本账单 ===");
    println!("全局总费用 (USD)   : {}", format_usd(summary.total_cost_usd));
    println!(
        "总 Input Tokens    : {} ({})",
        summary.total_input_tokens,
        format_tokens(summary.total_input_tokens)
    );
    println!(
        "总 Output Tokens   : {} ({})",
        summary.total_output_tokens,
        format_tokens(summary.total_output_tokens)
    );
    println!(
        "总 Cache Read      : {} ({})",
        summary.total_cache_read_tokens,
        format_tokens(summary.total_cache_read_tokens)
    );

    if summary.sessions.is_empty() {
        println!("\n暂无已采集到的会话 Token / 费用记录。");
        return Ok(());
    }

    println!(
        "\n{:<38} {:<10} {:<18} {:<9} {:<9} {:<9} {:<10} {:<10}",
        "SESSION_ID", "AGENT", "模型", "INPUT", "OUTPUT", "CACHE_R", "费用(USD)", "来源"
    );
    for s in &summary.sessions {
        let agent_str = serde_json::to_value(s.agent_kind)
            .ok()
            .and_then(|v| v.as_str().map(ToOwned::to_owned))
            .unwrap_or_else(|| "-".to_string());
        let model_str = s.model_hint.as_deref().unwrap_or("-");
        println!(
            "{:<38} {:<10} {:<18} {:<9} {:<9} {:<9} {:<10} {:<10}",
            s.session_id,
            agent_str,
            model_str,
            format_tokens(s.input_tokens),
            format_tokens(s.output_tokens),
            format_tokens(s.cache_read_tokens),
            format_usd(s.estimated_cost_usd),
            cost_source_label(s.source),
        );
    }
    Ok(())
}

async fn cmd_security_check(socket_path: &Path) -> Result<(), String> {
    println!("==> 正在执行 Keel 安全基线检查...");
    let mut violations = Vec::new();

    // 1. 检查 UDS socket 文件权限必须严格为 0o600
    if !socket_path.exists() {
        violations.push(format!(
            "UDS socket `{}` 不存在（请先启动 keel-daemon 或检查 --socket 参数）",
            socket_path.display()
        ));
    } else {
        let meta = std::fs::metadata(socket_path)
            .map_err(|e| format!("读取 socket 元数据失败: {e}"))?;
        let mode = Permissions::from_mode(meta.permissions().mode()).mode() & 0o777;
        if mode != 0o600 {
            violations.push(format!(
                "UDS socket `{}` 权限为 0o{:o}，违反严格 0o600 要求！",
                socket_path.display(),
                mode
            ));
        } else {
            println!("  [通过] UDS socket `{}` 权限严格为 0o600", socket_path.display());
        }
    }

    // 2. 通过 RPC 查询 daemon.info 与 extension.status
    let info = rpc_call(socket_path, methods::DAEMON_INFO, None).await?;
    let ext = rpc_call(socket_path, methods::EXTENSION_STATUS, None).await?;

    let reported_ports = info["listening_tcp_ports"].as_u64().unwrap_or(1);
    let ext_enabled = ext["enabled"].as_bool().unwrap_or(true);
    let daemon_pid = info["pid"].as_u64().unwrap_or(0);

    if reported_ports != 0 || ext_enabled {
        violations.push(format!(
            "Daemon 报告存在活跃 TCP 监听端口 (listening_tcp_ports={reported_ports}, extension_enabled={ext_enabled})"
        ));
    } else {
        println!("  [通过] Extension Gateway 默认关闭，daemon.info 报告监听端口数为 0");
    }

    // 3. 通过系统工具/内核级检查核实 daemon PID 真实 0 监听端口
    if daemon_pid > 0 {
        let lsof_out = Command::new("lsof")
            .args([
                "-nP",
                "-a",
                "-p",
                &daemon_pid.to_string(),
                "-iTCP",
                "-sTCP:LISTEN",
            ])
            .output();
        if let Ok(out) = lsof_out {
            let stdout_s = String::from_utf8_lossy(&out.stdout);
            let listen_lines: Vec<&str> = stdout_s.lines().skip(1).filter(|l| !l.trim().is_empty()).collect();
            if !listen_lines.is_empty() {
                violations.push(format!(
                    "lsof 检测到 PID {daemon_pid} 存在真实 TCP 监听端口:\n{}",
                    listen_lines.join("\n")
                ));
            } else {
                println!("  [通过] lsof 实测 keel-daemon (PID={daemon_pid}) 监听端口数为 0");
            }
        }
    }

    if !violations.is_empty() {
        return Err(format!("安全基线检查未通过:\n  - {}", violations.join("\n  - ")));
    }

    println!("==> 安全检查全部通过！");
    Ok(())
}

/// 通过单次 UDS 连接发起 JSON-RPC 2.0 请求并等待对应 ID 响应
async fn rpc_call(
    socket_path: &Path,
    method: &str,
    params: Option<Value>,
) -> Result<Value, String> {
    let mut stream = UnixStream::connect(socket_path)
        .await
        .map_err(|e| format!("无法连接 UDS `{}`: {e}", socket_path.display()))?;

    let req = RpcRequest::new(RpcId::Number(1), method, params);
    let frame =
        Frame::rpc_json(0, &req).map_err(|e| format!("构造 RPC 请求帧失败: {e}"))?;
    write_frame(&mut stream, &frame)
        .await
        .map_err(|e| format!("发送 RPC 请求失败: {e}"))?;

    loop {
        let reply_frame = read_frame(&mut stream)
            .await
            .map_err(|e| format!("读取 RPC 响应失败: {e}"))?
            .ok_or_else(|| "服务端在返回响应前关闭了连接".to_string())?;

        if reply_frame.frame_type != FrameType::RpcJson {
            continue;
        }
        let Ok(resp) = reply_frame.parse_rpc_json::<RpcResponse>() else {
            continue;
        };
        if resp.id != Some(RpcId::Number(1)) {
            continue;
        }
        if let Some(err) = resp.error {
            return Err(format!("RPC 错误 ({}): {}", err.code, err.message));
        }
        return Ok(resp.result.unwrap_or(Value::Null));
    }
}

fn resolve_daemon_binary(explicit: Option<&Path>) -> PathBuf {
    if let Some(p) = explicit {
        return p.to_path_buf();
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let sibling = dir.join("keel-daemon");
            if sibling.exists() {
                return sibling;
            }
        }
    }
    PathBuf::from("keel-daemon")
}

fn print_race(race: &Value) {
    println!(
        "赛马组: {} | 状态: {} | 基准: {} | 胜者: {}",
        race["id"].as_str().unwrap_or("-"),
        race["status"].as_str().unwrap_or("-"),
        race["base_ref"].as_str().unwrap_or("-"),
        race["winner_wt_id"].as_str().unwrap_or("-")
    );
    if let Some(entries) = race["entries"].as_array() {
        for e in entries {
            let in_tok = e["input_tokens"].as_u64().unwrap_or(0);
            let out_tok = e["output_tokens"].as_u64().unwrap_or(0);
            let cache_tok = e["cache_read_tokens"].as_u64().unwrap_or(0);
            let cost_str = e["estimated_cost_usd"]
                .as_f64()
                .map(format_usd)
                .unwrap_or_else(|| "-".to_string());
            println!(
                "  • wt={} agent={} state={} verify={} duration={}ms peak_rss={} tokens=(in={}, out={}, cache={}) cost={} diff=(+{} / -{}, files={})",
                e["worktree_id"].as_str().unwrap_or("-"),
                e["agent_kind"].as_str().unwrap_or("-"),
                e["state"].as_str().unwrap_or("-"),
                e["verify_status"].as_str().unwrap_or("-"),
                e["duration_ms"].as_u64().unwrap_or(0),
                format_bytes(e["peak_rss_bytes"].as_u64().unwrap_or(0)),
                format_tokens(in_tok),
                format_tokens(out_tok),
                format_tokens(cache_tok),
                cost_str,
                e["lines_added"].as_u64().unwrap_or(0),
                e["lines_deleted"].as_u64().unwrap_or(0),
                e["files_changed"].as_u64().unwrap_or(0),
            );
        }
    }
}

fn cost_source_label(source: CostSource) -> &'static str {
    match source {
        CostSource::OutputParser => "输出解析",
        CostSource::Hook => "Hook",
        CostSource::Acp => "ACP",
        CostSource::Estimated => "估算",
    }
}

fn format_tokens(tokens: u64) -> String {
    if tokens >= 1_000_000 {
        format!("{:.2}m", tokens as f64 / 1_000_000.0)
    } else if tokens >= 1_000 {
        format!("{:.1}k", tokens as f64 / 1_000.0)
    } else {
        tokens.to_string()
    }
}

fn format_usd(usd: f64) -> String {
    if !usd.is_finite() || usd <= 0.0 {
        "$0.00".to_string()
    } else if usd < 1.0 {
        format!("${usd:.3}")
    } else {
        format!("${usd:.2}")
    }
}

fn checkpoint_trigger_label(trigger: CheckpointTrigger) -> &'static str {
    match trigger {
        CheckpointTrigger::Manual => "手动",
        CheckpointTrigger::BeforeDispatch => "派发批注前",
        CheckpointTrigger::BeforeQueueDispatch => "排队派发前",
        CheckpointTrigger::AgentDone => "Agent 完成后",
        CheckpointTrigger::BeforeSync => "同步基准前",
        CheckpointTrigger::BeforeRestore => "回滚前备份",
    }
}

fn format_bytes(bytes: u64) -> String {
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

// 显式保留异步读写半部类型引用以备流分片扩展
#[allow(dead_code)]
type _StreamHalves = (ReadHalf<UnixStream>, WriteHalf<UnixStream>);
