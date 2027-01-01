//! Keel 核心领域模型与配置文件数据结构
//!
//! 本模块中的所有数据结构均实现 `Serialize`、`Deserialize`、`Clone`、`Debug` 与 `PartialEq`，
//! 供 Daemon、CLI、macOS 原生客户端与 Web UI 共享使用。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// 支持托管的编程 Agent 类型
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentKind {
    /// Claude Code CLI
    Claude,
    /// OpenAI Codex CLI
    Codex,
    /// Google Gemini CLI
    Gemini,
    /// OpenCode CLI
    Opencode,
    /// Aider CLI
    Aider,
    /// 遵循 Agent Client Protocol 的通用结构化 Agent
    Acp,
    /// 原生交互式 Shell 终端
    Shell,
    /// 来自 `.keel.toml` 的自定义预设 Agent
    Custom,
}

/// Agent 会话底层传输模式
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransportMode {
    /// 伪终端字节流模式
    Pty,
    /// 结构化 JSON-RPC (ACP) 模式
    Acp,
}

/// Agent 运行时生命周期状态
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentState {
    /// 进程或会话正在初始化
    Starting,
    /// 正在执行推理、编辑或工具调用
    Working,
    /// 等待用户审批权限请求
    WaitingPermission,
    /// 空闲等待下一条指令
    Idle,
    /// 任务已完成
    Done,
    /// 已通过 SIGSTOP 或持久化挂起以节省内存
    Suspended,
    /// 运行出错
    Error,
}

/// 已注册的 Git 仓库元数据
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Repo {
    /// 仓库唯一标识
    pub id: String,
    /// 仓库展示名称
    pub name: String,
    /// 仓库本地根目录绝对路径
    pub root_path: String,
    /// 默认基准分支名（如 `main`）
    pub default_branch: String,
    /// 创建时间（Unix 毫秒时间戳）
    pub created_at: i64,
}

/// Worktree 生命周期状态
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorktreeStatus {
    /// 活跃使用中
    Active,
    /// 已归档清理
    Archived,
}

/// 隔离的 Git Worktree 实例及其端口分配信息
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Worktree {
    /// Worktree 唯一标识
    pub id: String,
    /// 所属仓库 ID
    pub repo_id: String,
    /// Worktree 名称
    pub name: String,
    /// 关联 Git 分支名
    pub branch: String,
    /// 派生时的基准引用（如 `main` 或 commit hash）
    pub base_ref: String,
    /// Worktree 本地目录绝对路径
    pub worktree_path: String,
    /// 自动分配的隔离开发服务器端口号
    pub allocated_port: u16,
    /// 当前状态
    pub status: WorktreeStatus,
    /// 创建时间（Unix 毫秒时间戳）
    pub created_at: i64,
}

/// 跨 Worktree 同一文件撞车冲突明细
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorktreeFileConflict {
    /// 被多个活跃 Worktree 同时触碰的相对文件路径
    pub file_path: String,
    /// 涉及冲突的 Worktree ID 列表
    pub worktree_ids: Vec<String>,
    /// 涉及冲突的 Git 分支名称列表（与 `worktree_ids` 对应）
    pub branches: Vec<String>,
}

/// 单个仓库的跨 Worktree 冲突雷达扫描报告
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConflictRadarReport {
    /// 所属仓库 ID
    pub repo_id: String,
    /// 实际扫描的活跃 Worktree 数量
    pub scanned_worktrees: usize,
    /// 按冲突 Worktree 数量降序 + 路径升序排列的文件冲突列表
    pub conflicts: Vec<WorktreeFileConflict>,
    /// 扫描完成时间戳（Unix 毫秒）
    pub scanned_at: i64,
}

/// Worktree 同步基准分支所采用的 Git 合并策略
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncStrategy {
    /// 基于基准分支变基重放提交（默认）
    #[default]
    Rebase,
    /// 直接合并基准分支到当前分支
    Merge,
}

/// `worktree.sync_base` 安全同步操作结果
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorktreeSyncResult {
    /// 目标 Worktree ID
    pub worktree_id: String,
    /// 同步对齐的基准引用（如 `main`）
    pub base_ref: String,
    /// 本次采用的同步策略
    pub strategy: SyncStrategy,
    /// 是否已完成同步（未提交阻塞或冲突回滚时为 `false`）
    pub synced: bool,
    /// 当前分支是否已包含基准分支最新提交（无需变更）
    pub already_up_to_date: bool,
    /// 若发生冲突并已自动回滚，此处列出冲突文件路径清单
    pub conflict_files: Vec<String>,
    /// 操作完成后的当前 `HEAD` Commit Hash
    pub new_head: String,
    /// 面向用户与日志的可读状态说明
    pub message: String,
}

/// `git.create_pr` 创建 GitHub Pull Request 返回结果
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrCreateResult {
    /// 目标 Worktree ID
    pub worktree_id: String,
    /// 源分支名称
    pub branch: String,
    /// 目标基准分支引用
    pub base_ref: String,
    /// 创建成功后的 PR 链接 URL
    pub pr_url: String,
    /// 是否为草稿 PR（Draft）
    pub draft: bool,
    /// PR 标题
    pub title: String,
}

/// 单个 GitHub PR CI 检查项状态
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CiCheckItem {
    /// 检查项名称
    pub name: String,
    /// 原始检查状态（如 `SUCCESS`、`FAILURE`、`PENDING`）
    pub state: String,
    /// 归类状态桶（如 `pass`、`fail`、`pending`、`skipping`、`cancel`）
    pub bucket: String,
    /// 所属 Workflow 名称（可选）
    pub workflow: Option<String>,
    /// 检查详情链接（可选）
    pub link: Option<String>,
}

/// `git.pr_checks` 查询 GitHub PR CI 检查结果
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrChecksResult {
    /// 目标 Worktree ID
    pub worktree_id: String,
    /// 关联分支名称
    pub branch: String,
    /// 关联 PR 链接（若尚无 PR 则为 `None`）
    pub pr_url: Option<String>,
    /// 各 CI 检查项列表
    pub checks: Vec<CiCheckItem>,
    /// 失败检查项数量
    pub failed_count: usize,
    /// 通过检查项数量
    pub passed_count: usize,
    /// 进行中检查项数量
    pub pending_count: usize,
    /// 可读状态摘要
    pub summary: String,
}

/// `git.feed_ci_to_agent` 回灌 CI 失败日志给 Agent 修复的结果
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FeedCiResult {
    /// 目标 Worktree ID
    pub worktree_id: String,
    /// 接收指令的 Agent 会话 ID
    pub session_id: String,
    /// 本次回灌涉及的失败检查项名称列表
    pub failed_checks: Vec<String>,
    /// 实际写入会话输入的完整结构化修复提示词
    pub prompt_sent: String,
}

/// 与 Worktree 绑定的 Agent 会话记录
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    /// 会话唯一标识
    pub id: String,
    /// 多路复用二进制帧流 ID
    pub stream_id: u32,
    /// 关联的 Worktree ID
    pub worktree_id: String,
    /// Agent 类型
    pub agent_kind: AgentKind,
    /// 传输模式
    pub transport_mode: TransportMode,
    /// 当前会话状态
    pub state: AgentState,
    /// 进程组 ID（用于整树信号管理、休眠与清理）
    pub pgid: Option<i32>,
    /// 断线重连或恢复会话使用的令牌
    pub resume_token: Option<String>,
    /// 最近一次采样常驻内存（字节）
    pub last_rss_bytes: u64,
    /// 历史峰值常驻内存（字节）
    pub peak_rss_bytes: u64,
    /// 最近更新时间（Unix 毫秒时间戳）
    pub updated_at: i64,
}

/// 进程树节点分类（用于资源画像与 MCP 重复检测）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProcessCategory {
    /// 主 Agent 进程
    Agent,
    /// MCP 工具服务子进程
    Mcp,
    /// 本地开发服务器或构建监听器
    DevServer,
    /// 其他辅助进程
    Other,
}

/// 单个进程树节点采样指标
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessTreeNode {
    /// 进程 PID
    pub pid: u32,
    /// 父进程 PPID
    pub ppid: u32,
    /// 进程名称
    pub name: String,
    /// 完整命令行字符串
    pub command: String,
    /// 进程分类
    pub category: ProcessCategory,
    /// 常驻内存大小（字节）
    pub rss_bytes: u64,
    /// 该进程当前监听的端口列表
    pub listening_ports: Vec<u16>,
}

/// 跨 Worktree 重复拉起的 MCP Server 统计分组
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpDuplicateGroup {
    /// 用于识别同类 MCP Server 的签名（如命令与关键参数摘要）
    pub server_signature: String,
    /// 当前同时运行的重复实例数量
    pub instance_count: usize,
    /// 所有重复实例占用的总 RSS（字节）
    pub total_rss_bytes: u64,
    /// 若合并为单实例理论上可节省的冗余 RSS（字节）
    pub wasted_rss_bytes: u64,
    /// 涉及的 Worktree ID 列表
    pub worktree_ids: Vec<String>,
}

/// 单个会话及 Worktree 的进程与内存实时指标
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessMetrics {
    /// 会话 ID
    pub session_id: String,
    /// Worktree ID
    pub worktree_id: String,
    /// 该会话进程树总 RSS（字节）
    pub total_rss_bytes: u64,
    /// Agent 主进程 RSS（字节）
    pub agent_rss_bytes: u64,
    /// MCP 子进程汇总 RSS（字节）
    pub mcp_rss_bytes: u64,
    /// 开发服务器汇总 RSS（字节）
    pub dev_server_rss_bytes: u64,
    /// 进程树中所有监听端口列表
    pub listening_ports: Vec<u16>,
    /// 完整进程树节点明细
    pub processes: Vec<ProcessTreeNode>,
    /// 采样时间戳（Unix 毫秒）
    pub sampled_at: i64,
}

/// 全局内存概览汇总（含重复 MCP 检测）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GlobalMemorySummary {
    /// Keel Daemon 自身 RSS（字节）
    pub daemon_rss_bytes: u64,
    /// 所有活跃 Worktree 进程树累计 RSS（字节）
    pub total_worktrees_rss_bytes: u64,
    /// 检测到的重复 MCP Server 分组列表
    pub duplicate_mcp_groups: Vec<McpDuplicateGroup>,
    /// 采样时间戳（Unix 毫秒）
    pub sampled_at: i64,
}

/// Diff 批注所在的代码侧（旧版本 / 新版本）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiffSide {
    /// 变更前（左侧）
    Old,
    /// 变更后（右侧）
    New,
}

/// 代码审阅批注流转状态
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnnotationStatus {
    /// 待处理批注
    Open,
    /// 已派发给 Agent 修复
    Dispatched,
    /// 已被修改解决
    Resolved,
    /// 代码位置已过期失效
    Outdated,
}

/// 绑定在具体文件行号上的代码审阅批注
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewAnnotation {
    /// 批注唯一标识
    pub id: String,
    /// 所属 Worktree ID
    pub worktree_id: String,
    /// 关联的基准或当前 Commit Hash
    pub commit_hash: String,
    /// 文件相对路径
    pub file_path: String,
    /// 批注归属侧（Old / New）
    pub side: DiffSide,
    /// 起始行号（从 1 开始）
    pub line_start: u32,
    /// 结束行号（闭区间）
    pub line_end: u32,
    /// 批注关联的代码片段快照
    pub code_snippet: String,
    /// 审阅意见正文
    pub comment_body: String,
    /// 当前状态
    pub status: AnnotationStatus,
    /// 创建时间（Unix 毫秒时间戳）
    pub created_at: i64,
}

/// 单个文件的 Git 状态摘要
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitFileStatus {
    /// 文件相对路径
    pub path: String,
    /// Git 简短状态码（如 `"M"`, `"A"`, `"D"`, `"??"`）
    pub status_code: String,
    /// 是否已暂存
    pub staged: bool,
    /// 新增行数
    pub additions: u32,
    /// 删除行数
    pub deletions: u32,
}

/// Diff 区块内单行变更类型
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GitDiffLineKind {
    /// 上下文未变更行
    Context,
    /// 新增行
    Add,
    /// 删除行
    Del,
}

/// Diff 区块中的单行内容
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitDiffLine {
    /// 行类型（`"context" | "add" | "del"`）
    pub kind: GitDiffLineKind,
    /// 旧文件行号（新增行时为 `None`）
    pub old_line: Option<u32>,
    /// 新文件行号（删除行时为 `None`）
    pub new_line: Option<u32>,
    /// 该行文本内容（不含前缀 `+/-`）
    pub content: String,
}

/// Diff 中的单个 Hunk 区块
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitDiffHunk {
    /// Hunk 头部标识（如 `@@ -10,5 +10,7 @@`）
    pub header: String,
    /// 旧文件起始行
    pub old_start: u32,
    /// 旧文件涵盖行数
    pub old_lines: u32,
    /// 新文件起始行
    pub new_start: u32,
    /// 新文件涵盖行数
    pub new_lines: u32,
    /// 逐行 Diff 数据
    pub lines: Vec<GitDiffLine>,
}

/// 单个文件的完整 Diff 结构
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitDiffFile {
    /// 当前文件路径
    pub path: String,
    /// 重命名前的旧路径（如有）
    pub old_path: Option<String>,
    /// 文件变更状态（如 `"modified"`, `"added"`, `"deleted"`, `"renamed"`）
    pub status: String,
    /// 新增总行数
    pub additions: u32,
    /// 删除总行数
    pub deletions: u32,
    /// 是否为二进制文件
    pub is_binary: bool,
    /// Hunk 列表
    pub hunks: Vec<GitDiffHunk>,
}

/// `git.diff` RPC 方法返回体
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitDiffResponse {
    /// 所属 Worktree ID
    pub worktree_id: String,
    /// 对应 Commit Hash
    pub commit_hash: String,
    /// 文件 Diff 列表
    pub files: Vec<GitDiffFile>,
}

/// 自动验收门禁执行状态
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VerifyStatus {
    /// 尚未执行
    Pending,
    /// 正在运行验收命令
    Running,
    /// 验收命令退出码为 0（通过）
    Passed,
    /// 验收命令失败或超时
    Failed,
    /// 未配置验收命令，已跳过
    Skipped,
}

/// 多模型赛马对比分组状态
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RaceStatus {
    /// 赛马正在并行执行
    Running,
    /// 赛马已全部结束或已选出胜者
    Completed,
    /// 赛马已取消
    Cancelled,
}

/// 真实 Token 与 USD 费用数据来源
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CostSource {
    /// 从 Agent CLI PTY 终端文本流实时解析
    OutputParser,
    /// 从隔离临时 Hook `events.jsonl` 采集
    Hook,
    /// 从 ACP JSON-RPC 结构化消息提取
    Acp,
    /// 基于 Token 数量与内置模型单价表估算
    Estimated,
}

/// 单个会话的实时 Token 用量与 USD 成本账单
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionCostUsage {
    /// 会话唯一标识
    pub session_id: String,
    /// 所属 Worktree ID
    pub worktree_id: String,
    /// Agent 类型
    pub agent_kind: AgentKind,
    /// 累计输入 Token 数
    pub input_tokens: u64,
    /// 累计输出 Token 数
    pub output_tokens: u64,
    /// 累计缓存读取 Token 数
    pub cache_read_tokens: u64,
    /// 累计缓存写入 Token 数
    pub cache_write_tokens: u64,
    /// 实测或按内置单价表估算的总费用（美元）
    pub estimated_cost_usd: f64,
    /// 识别到的模型名称提示（可选）
    pub model_hint: Option<String>,
    /// 成本数据来源
    pub source: CostSource,
    /// 最近一次更新时间戳（Unix 毫秒）
    pub updated_at: i64,
}

/// 全局 Token 用量与 USD 成本汇总账单
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CostSummary {
    /// 全局累计总费用（美元）
    pub total_cost_usd: f64,
    /// 全局累计输入 Token 数
    pub total_input_tokens: u64,
    /// 全局累计输出 Token 数
    pub total_output_tokens: u64,
    /// 全局累计缓存读取 Token 数
    pub total_cache_read_tokens: u64,
    /// 各会话成本明细列表
    pub sessions: Vec<SessionCostUsage>,
    /// 汇总采样时间戳（Unix 毫秒）
    pub sampled_at: i64,
}

/// 赛马对比中单个参赛 Agent 的实时状态与指标
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RaceEntry {
    /// 所属赛马分组 ID
    pub race_id: String,
    /// 隔离运行的 Worktree ID
    pub worktree_id: String,
    /// 对应的会话 ID
    pub session_id: String,
    /// 参赛 Agent 类型
    pub agent_kind: AgentKind,
    /// Agent 当前状态
    pub state: AgentState,
    /// 自动验收状态
    pub verify_status: VerifyStatus,
    /// 验收命令标准输出/错误摘要
    pub verify_output: Option<String>,
    /// 执行耗时（毫秒）
    pub duration_ms: u64,
    /// 峰值常驻内存（字节）
    pub peak_rss_bytes: u64,
    /// 修改的文件数
    pub files_changed: u32,
    /// 新增代码行数
    pub lines_added: u32,
    /// 删除代码行数
    pub lines_deleted: u32,
    /// 估算费用（美元，可选）
    pub estimated_cost_usd: Option<f64>,
    /// 累计输入 Token 数（默认 0，兼容旧版本数据）
    #[serde(default)]
    pub input_tokens: u64,
    /// 累计输出 Token 数（默认 0，兼容旧版本数据）
    #[serde(default)]
    pub output_tokens: u64,
    /// 累计缓存读取 Token 数（默认 0，兼容旧版本数据）
    #[serde(default)]
    pub cache_read_tokens: u64,
}

/// 多模型并行赛马（Compare Race）任务组
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RaceGroup {
    /// 赛马分组 ID
    pub id: String,
    /// 所属仓库 ID
    pub repo_id: String,
    /// 下发给所有参赛 Agent 的统一任务提示词
    pub prompt_text: String,
    /// 所有分支共同的基准 Git 引用
    pub base_ref: String,
    /// 本次赛马指定的自动验收命令（覆盖默认配置）
    pub verify_cmd: Option<String>,
    /// 最终胜出的 Worktree ID
    pub winner_wt_id: Option<String>,
    /// 赛马整体状态
    pub status: RaceStatus,
    /// 各参赛节点条目
    pub entries: Vec<RaceEntry>,
    /// 创建时间（Unix 毫秒时间戳）
    pub created_at: i64,
}

/// Agent 工具调用权限审批请求
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PermissionRequest {
    /// 权限请求唯一 ID
    pub request_id: String,
    /// 发起请求的会话 ID
    pub session_id: String,
    /// 所属 Worktree ID
    pub worktree_id: String,
    /// 请求的工具名称（如 `bash`, `write_file`）
    pub tool_name: String,
    /// 权限操作可读描述
    pub description: String,
    /// 待执行命令或变更预览（如有）
    pub command_preview: Option<String>,
    /// 创建时间（Unix 毫秒时间戳）
    pub created_at: i64,
}

/// 用户对权限请求的审批决策
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionDecision {
    /// 仅本次允许
    AllowOnce,
    /// 本会话/规则永久允许
    AllowAlways,
    /// 拒绝执行
    Deny,
}

/// `.keel.toml` 中 `[worktree]` 配置段
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WorktreeConfig {
    /// Worktree 默认存放目录（相对仓库根目录或绝对路径）
    pub base_dir: String,
    /// 自动清理已归档 Worktree
    pub auto_prune: bool,
    /// 默认基准分支名
    pub default_base: Option<String>,
    /// macOS APFS 走 clonefile 秒级零增量克隆的目录白名单
    pub cow_paths: Vec<String>,
    /// 独立复制副本的文件列表（严禁软链防污染主仓）
    pub copy_files: Vec<String>,
    /// 依赖隔离策略：`"auto"` | `"cow_only"` | `"disabled"`
    pub dep_strategy: String,
}

impl Default for WorktreeConfig {
    fn default() -> Self {
        Self {
            base_dir: ".keel/worktrees".to_string(),
            auto_prune: false,
            default_base: None,
            cow_paths: vec!["node_modules".to_string()],
            copy_files: vec![".env".to_string(), ".env.local".to_string()],
            dep_strategy: "auto".to_string(),
        }
    }
}

/// `.keel.toml` 中 `[ports]` 配置段
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PortsConfig {
    /// 隔离端口池起始端口号
    pub range_start: u16,
    /// 隔离端口池结束端口号
    pub range_end: u16,
    /// 端口步长（默认 10）
    pub step: u16,
    /// 注入给子进程的环境变量名（默认 `WORKTREE_PORT`）
    pub env_var: String,
}

impl Default for PortsConfig {
    fn default() -> Self {
        Self {
            range_start: 14000,
            range_end: 14999,
            step: 10,
            env_var: "WORKTREE_PORT".to_string(),
        }
    }
}

/// 默认验收超时秒数（120 秒）
pub const DEFAULT_VERIFY_TIMEOUT_SEC: u64 = 120;

fn default_verify_timeout_sec() -> u64 {
    DEFAULT_VERIFY_TIMEOUT_SEC
}

/// `.keel.toml` 中 `[verify]` 自动验收门禁配置段
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct VerifyConfig {
    /// 自动验收执行命令（如 `"cargo test"` 或 `"pnpm test"`）
    pub command: Option<String>,
    /// 验收命令超时时间（秒），默认 120
    #[serde(default = "default_verify_timeout_sec")]
    pub timeout_sec: u64,
}

impl Default for VerifyConfig {
    fn default() -> Self {
        Self {
            command: None,
            timeout_sec: DEFAULT_VERIFY_TIMEOUT_SEC,
        }
    }
}

/// `.keel.toml` 中 `[hooks]` 生命周期钩子配置段
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct HooksConfig {
    /// Worktree 创建完成后执行的命令
    pub post_create: Option<String>,
    /// Worktree 归档前执行的清理命令
    pub pre_archive: Option<String>,
    /// 赛马选出胜者并合并前执行的钩子命令
    pub pre_merge: Option<String>,
}

/// `.keel.toml` 中自定义的 CLI Agent 预设条目
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomAgentPreset {
    /// 自定义预设唯一标识（如 `"my-aider"`）
    pub id: String,
    /// 展示名称（如 `"Aider (Sonnet)"`）
    pub display_name: String,
    /// 启动命令及参数列表
    pub command: Vec<String>,
    /// 可选的会话恢复命令行参数名（如 `"--resume"`）
    #[serde(default)]
    pub resume_arg: Option<String>,
}

/// `.keel.toml` 中 `[agents]` 自定义 Agent 配置段
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct AgentsConfig {
    /// 自定义预设列表
    pub presets: Vec<CustomAgentPreset>,
}

/// 本机已探测到的编程 Agent CLI 与自定义预设信息
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AvailableAgentInfo {
    /// 所属 Agent 协议分类
    pub kind: AgentKind,
    /// 唯一标识（内置为 `claude`/`codex` 等，自定义为 `preset.id`）
    pub id: String,
    /// 前端展示名称
    pub display_name: String,
    /// 可执行文件名或路径
    pub binary: String,
    /// 本机 `$PATH` 中是否检测到可执行文件
    pub installed: bool,
    /// 解析出的可执行绝对路径（未安装时为 `None`）
    pub resolved_path: Option<String>,
    /// 是否来自 `.keel.toml` 自定义预设
    pub is_custom: bool,
}

/// Steering Queue 中单条排队指令的状态
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QueuedPromptStatus {
    /// 等待会话空闲后自动派发
    Pending,
    /// 已自动或立即派发给 Agent 执行
    Dispatched,
    /// 已被用户取消或清空
    Cancelled,
}

/// Steering Queue 排队指令项
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueuedPromptItem {
    /// 排队项唯一 ID
    pub id: String,
    /// 目标会话 ID
    pub session_id: String,
    /// 所属 Worktree ID
    pub worktree_id: String,
    /// 待发送指令文本
    pub prompt_text: String,
    /// 队列排序序号（越小越靠前，置顶操作设为当前最小 position - 1）
    pub position: i64,
    /// 当前排队状态
    pub status: QueuedPromptStatus,
    /// 入队时间（Unix 毫秒时间戳）
    pub created_at: i64,
    /// 实际派发时间（Unix 毫秒时间戳，未派发时为 `None`）
    pub dispatched_at: Option<i64>,
}

/// 对应项目根目录 `.keel.toml` 的完整工作台配置
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct KeelConfig {
    /// Worktree 管理配置
    pub worktree: WorktreeConfig,
    /// 端口隔离池配置
    pub ports: PortsConfig,
    /// 自动验收门禁配置
    pub verify: VerifyConfig,
    /// 生命周期钩子配置
    pub hooks: HooksConfig,
    /// 自定义 Agent 预设配置
    #[serde(default)]
    pub agents: AgentsConfig,
}

/// 轮次快照触发来源
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckpointTrigger {
    /// 用户手动创建的轮次快照
    Manual,
    /// 派发红笔代码审阅批注前自动快照
    BeforeDispatch,
    /// Steering Queue 自动派发下一条排队指令前自动快照
    BeforeQueueDispatch,
    /// Agent 单轮任务完成后快照
    AgentDone,
    /// Worktree 执行基准同步前自动快照
    BeforeSync,
    /// 执行时光倒流回滚前自动生成的安全备份快照
    BeforeRestore,
}

/// Worktree 零污染轮次快照记录
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorktreeCheckpoint {
    /// 快照唯一标识
    pub id: String,
    /// 所属 Worktree ID
    pub worktree_id: String,
    /// 同一 Worktree 内单调递增的轮次序号（从 1 开始）
    pub seq: u32,
    /// 快照可读标签描述
    pub label: String,
    /// 快照触发来源
    pub trigger: CheckpointTrigger,
    /// 快照基准父提交 `HEAD` Commit Hash
    pub head_commit: String,
    /// 快照对应的隐藏 Git Commit 对象 OID
    pub snapshot_oid: String,
    /// 隐藏 Git 引用名称（`refs/keel/checkpoints/<wt_id>/<seq>`）
    pub snapshot_ref: String,
    /// 相对父提交变更的文件数量
    pub files_changed: u32,
    /// 创建时间（Unix 毫秒时间戳）
    pub created_at: i64,
}

/// `checkpoint.restore` 时光倒流回滚操作结果
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckpointRestoreResult {
    /// 已还原到的目标快照记录
    pub restored_checkpoint: WorktreeCheckpoint,
    /// 回滚前自动生成的工作区安全备份快照（`BeforeRestore`）
    pub backup_checkpoint: Option<WorktreeCheckpoint>,
    /// 从目标快照恢复写入的文件数量
    pub restored_files: usize,
    /// 清理删除目标快照中不存在的多余未忽略文件数量
    pub removed_files: usize,
}

/// Chrome Design Mode 选中元素的视口矩形尺寸与位置
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DesignElementRect {
    /// 相对视口左上角的 X 坐标（像素）
    pub x: f64,
    /// 相对视口左上角的 Y 坐标（像素）
    pub y: f64,
    /// 元素渲染宽度（像素）
    pub width: f64,
    /// 元素渲染高度（像素）
    pub height: f64,
}

/// Chrome Design Mode 回传给本地 Coding Agent 的页面元素上下文载荷
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DesignContextPayload {
    /// 目标 Worktree 唯一标识
    pub worktree_id: String,
    /// 所在网页完整 URL
    #[serde(default)]
    pub page_url: String,
    /// 目标元素稳定 CSS 选择器
    pub selector: String,
    /// 元素标签名（如 `button`、`div`）
    #[serde(default)]
    pub tag_name: String,
    /// 元素内部文本摘要预览
    #[serde(default)]
    pub text_preview: String,
    /// 元素在视口中的矩形坐标与尺寸（可选）
    #[serde(default)]
    pub rect: Option<DesignElementRect>,
    /// 过滤降噪后的关键计算样式映射表
    #[serde(default)]
    pub computed_styles: BTreeMap<String, String>,
    /// 已清理脚本与内联事件后的 HTML 片段
    #[serde(default)]
    pub html_snippet: String,
    /// 可选的视口 PNG 截图 Data URL（`data:image/png;base64,...`）
    #[serde(default)]
    pub screenshot_data_url: Option<String>,
    /// 用户补充的自然语言修改要求
    #[serde(default)]
    pub user_note: String,
}

/// `design.send_context` RPC 返回结果
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesignDispatchResult {
    /// 目标 Worktree ID
    pub worktree_id: String,
    /// 接收指令的 Agent 会话 ID
    pub session_id: String,
    /// 目标元素 CSS 选择器
    pub selector: String,
    /// 隔离保存的临时截图本地路径（`/tmp/keel-design-...`，无截图时为 `None`）
    pub screenshot_path: Option<String>,
    /// 实际注入目标会话的结构化提示词正文
    pub prompt_sent: String,
}

// ==================== Personal Bot 持久身份、记忆与总控大脑模型 ====================

/// Personal Bot 大脑推理提供方类型（双轨制、完全模型中立，绝不绑定 OpenAI）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BotBrainProviderKind {
    /// 轨道 1：免 Key 直接调用本机已安装的 CLI Agent（如 `claude -p` / `gemini -p` / `codex`）
    LocalCli,
    /// 轨道 2：Anthropic Messages API（`/v1/messages`）
    Anthropic,
    /// 轨道 2：Google Gemini generateContent API（`/v1beta/models/<model>:generateContent`）
    Gemini,
    /// 轨道 2：本地 Ollama 对话端点（`/api/chat`）
    Ollama,
    /// 轨道 2：OpenRouter 或任意自定义兼容 HTTP 对话端点（`/v1/chat/completions`）
    CustomHttp,
    /// 离线确定性意图路由兜底（无 API Key / 离线单测环境也可完整编排工具链）
    Deterministic,
}

/// Personal Bot 大脑配置（绝不在配置明文落盘敏感 API Key，通过 `api_key_env` 读环境变量）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BotBrainConfig {
    /// 当前启用的大脑提供方类型
    pub provider: BotBrainProviderKind,
    /// 当 `provider == LocalCli` 时使用的本地 CLI Agent 类型（默认 `Claude`）
    pub cli_agent: Option<AgentKind>,
    /// 可选 HTTP API 基础地址（如自定义 Ollama、OpenRouter 或私有网关地址）
    pub api_base_url: Option<String>,
    /// 读取 API Key 的环境变量名（如 `ANTHROPIC_API_KEY`、`GEMINI_API_KEY`），绝不存明文密钥
    pub api_key_env: Option<String>,
    /// 可选指定推理模型名称
    pub model: Option<String>,
    /// 单轮对话允许执行的最大工具编排步数（默认 6）
    pub max_tool_steps: u32,
}

impl Default for BotBrainConfig {
    fn default() -> Self {
        Self {
            provider: BotBrainProviderKind::LocalCli,
            cli_agent: Some(AgentKind::Claude),
            api_base_url: None,
            api_key_env: None,
            model: None,
            max_tool_steps: 6,
        }
    }
}

/// Personal Bot 持久身份与分层记忆文档（`SOUL.md` + `MEMORY.md`）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotMemoryDocs {
    /// 个人助手人格、工作原则与安全红线文档内容（`SOUL.md`）
    pub soul_md: String,
    /// 长期记忆条目文档内容（`MEMORY.md`）
    pub memory_md: String,
    /// 当前生效的 Bot 记忆文件存储目录路径
    pub bot_dir: String,
    /// 最近更新时间戳（Unix 毫秒）
    pub updated_at: i64,
}

/// Personal Bot 对话消息角色
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BotMessageRole {
    /// 用户指令
    User,
    /// Personal Bot 助手回复
    Assistant,
    /// 工具执行结果记录
    Tool,
    /// 系统提示或事件消息
    System,
}

/// Personal Bot 单次工具调用执行明细记录
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotToolCallRecord {
    /// 本次工具调用唯一标识
    pub id: String,
    /// 工具名称（如 `memory_and_cost_report`、`save_memory`）
    pub tool_name: String,
    /// 结构化入参 JSON 字符串
    pub arguments_json: String,
    /// 工具执行结果摘要
    pub output_summary: String,
    /// 工具调用是否成功
    pub success: bool,
    /// 工具执行耗时（毫秒）
    pub duration_ms: u64,
}

/// Personal Bot 单条持久对话消息
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotMessage {
    /// 消息唯一标识
    pub id: String,
    /// 消息发送角色
    pub role: BotMessageRole,
    /// 消息文本正文
    pub content: String,
    /// 消息来源通道：`"app" | "cli" | "floating_bar" | "patrol" | "telegram" | "feishu" | "webhook"`
    pub source: String,
    /// 本条消息触发并完成的工具调用列表
    #[serde(default)]
    pub tool_calls: Vec<BotToolCallRecord>,
    /// 创建时间戳（Unix 毫秒）
    pub created_at: i64,
}

/// `bot.chat` RPC 返回结果
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotChatResult {
    /// 本轮用户消息记录
    pub user_message: BotMessage,
    /// 本轮 Personal Bot 助手回复记录
    pub assistant_message: BotMessage,
    /// 本轮编排执行的全部工具调用记录
    pub tool_calls: Vec<BotToolCallRecord>,
    /// 实际执行本轮推理的大脑提供方标识（含降级说明）
    pub provider_used: String,
}

// ==================== Personal Bot 定时巡逻与零端口远程消息通道模型 ====================

/// Personal Bot 定时巡逻任务配置与最近一次执行状态
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotPatrolJob {
    /// 巡逻任务唯一标识
    pub id: String,
    /// 巡逻任务名称（如 `"晨间仓库巡检"`）
    pub name: String,
    /// 到期后自动喂给 Personal Bot 执行的自然语言指令
    pub prompt: String,
    /// 巡逻间隔分钟数（最小 1 分钟）
    pub interval_minutes: u32,
    /// 是否启用定时自动触发
    pub enabled: bool,
    /// 巡逻完成后是否将简报推送至全部已启用的远程通道
    pub notify_channels: bool,
    /// 最近一次执行完成时间（Unix 毫秒时间戳）
    #[serde(default)]
    pub last_run_at: Option<i64>,
    /// 最近一次执行结果摘要
    #[serde(default)]
    pub last_summary: Option<String>,
    /// 最近一次执行是否成功
    #[serde(default)]
    pub last_success: Option<bool>,
    /// 任务创建时间戳（Unix 毫秒）
    pub created_at: i64,
}

/// 单次巡逻任务执行结果（`bot.patrol_run_now` 与 `event.patrol_completed` 载荷）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PatrolRunResult {
    /// 更新运行状态后的巡逻任务对象
    pub patrol: BotPatrolJob,
    /// Personal Bot 本轮生成的完整答复文本
    pub assistant_reply: String,
    /// 本轮调度的控制面工具次数
    pub tool_calls_count: usize,
    /// 本轮成功推送的远程通道数量
    pub notified_channels: usize,
    /// 本轮巡逻总耗时（毫秒）
    pub duration_ms: u64,
}

/// 零端口远程消息通道类型
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChannelKind {
    /// Telegram Bot（出站 `sendMessage` + 零端口长轮询 `getUpdates`）
    Telegram,
    /// 飞书 / Lark 自定义机器人（纯出站 HTTPS POST + HMAC-SHA256 签名）
    Feishu,
    /// 通用 JSON Webhook（纯出站 HTTPS POST + 可选 `X-Keel-Signature`）
    GenericWebhook,
}

/// 远程消息通道配置（严禁存放明文密钥，凭据仅保存环境变量名）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteChannelConfig {
    /// 通道唯一标识
    pub id: String,
    /// 通道展示名称
    pub name: String,
    /// 通道协议类型
    pub kind: ChannelKind,
    /// 是否启用该通道
    pub enabled: bool,
    /// 可选 API 基础地址或测试用自定义目标地址（默认 Telegram 为 `https://api.telegram.org`）
    #[serde(default)]
    pub api_base_url: Option<String>,
    /// 读取 Bot Token 的环境变量名（如 `TELEGRAM_BOT_TOKEN`）
    #[serde(default)]
    pub token_env: Option<String>,
    /// 读取 Webhook URL 的环境变量名（如 `FEISHU_WEBHOOK_URL`）
    #[serde(default)]
    pub webhook_url_env: Option<String>,
    /// 读取签名密钥的环境变量名（如 `FEISHU_SIGNING_SECRET`）
    #[serde(default)]
    pub signing_secret_env: Option<String>,
    /// Telegram 允许双向对话的 `chat_id` 白名单（为空时拒绝一切外部会话）
    #[serde(default)]
    pub allowed_chat_ids: Vec<String>,
    /// 是否启用入站长轮询（仅 Telegram 支持）
    #[serde(default)]
    pub poll_inbound: bool,
    /// 创建时间戳（Unix 毫秒）
    pub created_at: i64,
}

/// 远程通道连通性测试结果（`channel.test`）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelTestResult {
    /// 被测试的通道 ID
    pub channel_id: String,
    /// 通道类型
    pub kind: ChannelKind,
    /// 测试是否通过
    pub ok: bool,
    /// 对端返回 HTTP 状态码（网络层失败时为 `None`）
    pub status_code: Option<u16>,
    /// 测试结果中文说明
    pub message: String,
}

// ==================== KeelDive 桌面执行臂跨端桥接模型 ====================

/// macOS `KeelDive` 执行端连接与权限状态（`dive.status` / `dive.register_executor`）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiveExecutorStatus {
    /// macOS `Keel.app` 执行端当前是否通过 UDS 在线注册
    pub connected: bool,
    /// 当前已注册执行端在 UDS Server 内的连接 ID
    pub client_id: Option<u64>,
    /// macOS 辅助功能（Accessibility）权限是否已授予
    pub accessibility_granted: bool,
    /// macOS 屏幕录制（Screen Recording）权限是否已授予
    pub screen_recording_granted: bool,
    /// 默认是否以 Dry-Run 安全预览模式执行动作
    pub dry_run_default: bool,
    /// 物理夺权护栏或用户急停当前是否处于激活状态
    pub is_aborted: bool,
    /// 已生效的隐私保护应用黑名单条数
    pub privacy_blacklist_count: usize,
    /// 累计已执行的真实桌面动作次数
    pub recent_actions_count: u64,
    /// 状态最近更新时间戳（Unix 毫秒）
    pub updated_at: i64,
}

/// 通过 UDS 下发给 macOS `KeelDive` 执行端的指令类型
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiveCommandKind {
    /// 抓取当前前台应用无障碍树与 Set-of-Mark（可选变化门控截图）
    Observe,
    /// 执行或 Dry-Run 预览单步桌面 GUI 动作
    Execute,
    /// 立即触发物理夺权护栏急停
    Abort,
}

/// 通过 `event.dive_command` 推送给已注册 `Keel.app` 的指令信封
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DiveCommandEnvelope {
    /// 本次跨端代理请求唯一关联 ID（回传 `dive.report_result` 时原样携带）
    pub request_id: String,
    /// 指令类型（`observe` / `execute` / `abort`）
    pub command: DiveCommandKind,
    /// 结构化指令载荷 JSON
    #[serde(default)]
    pub payload: serde_json::Value,
    /// 指令超时毫秒数
    pub timeout_ms: u64,
}

/// 持久化落库至 SQLite `dive_audit_logs` 的桌面动作审计记录
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiveAuditRecord {
    /// 审计记录唯一标识
    pub id: String,
    /// 对应的跨端指令请求 ID
    pub request_id: String,
    /// 指令类型
    pub command: DiveCommandKind,
    /// 操作摘要说明（不含敏感隐私窗口内容）
    pub summary: String,
    /// 是否为 Dry-Run 安全预览模式
    pub dry_run: bool,
    /// 是否真实执行了桌面动作
    pub executed: bool,
    /// 是否因物理夺权/急停中止
    pub aborted: bool,
    /// 风险评估等级（`low` / `medium` / `high`）
    pub risk_level: String,
    /// 审计记录创建时间戳（Unix 毫秒）
    pub created_at: i64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_keel_config_defaults_and_partial_toml() {
        // 空配置文件应返回完整默认值，且 verify.timeout_sec 默认为 120
        let empty_cfg: KeelConfig = toml::from_str("").expect("解析空 TOML 失败");
        assert_eq!(empty_cfg.verify.command, None);
        assert_eq!(empty_cfg.verify.timeout_sec, 120);
        assert_eq!(empty_cfg.ports.range_start, 14000);
        assert_eq!(empty_cfg.ports.env_var, "WORKTREE_PORT");
        assert_eq!(empty_cfg.worktree.dep_strategy, "auto");
        assert_eq!(empty_cfg.worktree.cow_paths, vec!["node_modules".to_string()]);

        // 部分配置应正确覆盖指定字段并保留其余默认值
        let raw_toml = r#"
[worktree]
base_dir = ".worktrees"
auto_prune = true

[ports]
range_start = 18000
range_end = 18100

[verify]
command = "cargo test --workspace"

[hooks]
post_create = "pnpm install"
"#;
        let parsed: KeelConfig = toml::from_str(raw_toml).expect("解析部分 TOML 失败");
        assert_eq!(parsed.worktree.base_dir, ".worktrees");
        assert!(parsed.worktree.auto_prune);
        assert_eq!(parsed.ports.range_start, 18000);
        assert_eq!(parsed.ports.range_end, 18100);
        assert_eq!(
            parsed.verify.command.as_deref(),
            Some("cargo test --workspace")
        );
        assert_eq!(parsed.verify.timeout_sec, 120);
        assert_eq!(parsed.hooks.post_create.as_deref(), Some("pnpm install"));
        assert_eq!(parsed.hooks.pre_archive, None);

        // 验证反向序列化后再反序列化完全一致
        let serialized = toml::to_string(&parsed).expect("序列化 KeelConfig 失败");
        let reparsed: KeelConfig = toml::from_str(&serialized).expect("反序列化 KeelConfig 失败");
        assert_eq!(parsed, reparsed);
    }

    #[test]
    fn test_domain_models_json_roundtrip() {
        let diff_resp = GitDiffResponse {
            worktree_id: "wt-1".to_string(),
            commit_hash: "abc1234".to_string(),
            files: vec![GitDiffFile {
                path: "src/main.rs".to_string(),
                old_path: None,
                status: "modified".to_string(),
                additions: 1,
                deletions: 1,
                is_binary: false,
                hunks: vec![GitDiffHunk {
                    header: "@@ -1,3 +1,3 @@".to_string(),
                    old_start: 1,
                    old_lines: 3,
                    new_start: 1,
                    new_lines: 3,
                    lines: vec![
                        GitDiffLine {
                            kind: GitDiffLineKind::Context,
                            old_line: Some(1),
                            new_line: Some(1),
                            content: "fn main() {".to_string(),
                        },
                        GitDiffLine {
                            kind: GitDiffLineKind::Del,
                            old_line: Some(2),
                            new_line: None,
                            content: "    println!(\"old\");".to_string(),
                        },
                        GitDiffLine {
                            kind: GitDiffLineKind::Add,
                            old_line: None,
                            new_line: Some(2),
                            content: "    println!(\"new\");".to_string(),
                        },
                    ],
                }],
            }],
        };

        let json = serde_json::to_string(&diff_resp).expect("序列化 GitDiffResponse 失败");
        assert!(json.contains("\"kind\":\"context\""));
        assert!(json.contains("\"kind\":\"del\""));
        assert!(json.contains("\"kind\":\"add\""));
        let decoded: GitDiffResponse =
            serde_json::from_str(&json).expect("反序列化 GitDiffResponse 失败");
        assert_eq!(decoded, diff_resp);

        let race = RaceGroup {
            id: "race-1".to_string(),
            repo_id: "repo-1".to_string(),
            prompt_text: "实现帧解码器".to_string(),
            base_ref: "main".to_string(),
            verify_cmd: Some("cargo test".to_string()),
            winner_wt_id: None,
            status: RaceStatus::Running,
            entries: vec![RaceEntry {
                race_id: "race-1".to_string(),
                worktree_id: "wt-1".to_string(),
                session_id: "sess-1".to_string(),
                agent_kind: AgentKind::Claude,
                state: AgentState::Working,
                verify_status: VerifyStatus::Pending,
                verify_output: None,
                duration_ms: 1500,
                peak_rss_bytes: 128 * 1024 * 1024,
                files_changed: 2,
                lines_added: 120,
                lines_deleted: 10,
                estimated_cost_usd: Some(0.042),
                input_tokens: 12_400,
                output_tokens: 3_200,
                cache_read_tokens: 8_100,
            }],
            created_at: 1_767_225_600_000,
        };
        let race_json = serde_json::to_string(&race).expect("序列化 RaceGroup 失败");
        let race_decoded: RaceGroup =
            serde_json::from_str(&race_json).expect("反序列化 RaceGroup 失败");
        assert_eq!(race_decoded, race);
    }

    #[test]
    fn test_conflict_radar_and_sync_base_roundtrip() {
        let report = ConflictRadarReport {
            repo_id: "repo-1".to_string(),
            scanned_worktrees: 3,
            conflicts: vec![WorktreeFileConflict {
                file_path: "crates/keel-daemon/src/rpc_handler.rs".to_string(),
                worktree_ids: vec!["wt-a".to_string(), "wt-b".to_string()],
                branches: vec!["keel/feat-a".to_string(), "keel/feat-b".to_string()],
            }],
            scanned_at: 1_767_225_600_123,
        };
        let report_json =
            serde_json::to_string(&report).expect("序列化 ConflictRadarReport 失败");
        let report_decoded: ConflictRadarReport =
            serde_json::from_str(&report_json).expect("反序列化 ConflictRadarReport 失败");
        assert_eq!(report_decoded, report);

        let sync_res = WorktreeSyncResult {
            worktree_id: "wt-a".to_string(),
            base_ref: "main".to_string(),
            strategy: SyncStrategy::Rebase,
            synced: false,
            already_up_to_date: false,
            conflict_files: vec!["src/shared.rs".to_string()],
            new_head: "deadbeef1234".to_string(),
            message: "检测到冲突并已自动回滚".to_string(),
        };
        let sync_json =
            serde_json::to_string(&sync_res).expect("序列化 WorktreeSyncResult 失败");
        assert!(sync_json.contains("\"strategy\":\"rebase\""));
        let sync_decoded: WorktreeSyncResult =
            serde_json::from_str(&sync_json).expect("反序列化 WorktreeSyncResult 失败");
        assert_eq!(sync_decoded, sync_res);

        let merge_strategy_json =
            serde_json::to_string(&SyncStrategy::Merge).expect("序列化 SyncStrategy 失败");
        assert_eq!(merge_strategy_json, "\"merge\"");
        let merge_decoded: SyncStrategy =
            serde_json::from_str(&merge_strategy_json).expect("反序列化 SyncStrategy 失败");
        assert_eq!(merge_decoded, SyncStrategy::Merge);
    }

    #[test]
    fn test_pr_and_ci_models_roundtrip() {
        let pr_res = PrCreateResult {
            worktree_id: "wt-pr-1".to_string(),
            branch: "keel/feat-pr".to_string(),
            base_ref: "main".to_string(),
            pr_url: "https://github.com/keel-dev/keel/pull/42".to_string(),
            draft: true,
            title: "feat: 支持一键创建 GitHub PR".to_string(),
        };
        let pr_json = serde_json::to_string(&pr_res).expect("序列化 PrCreateResult 失败");
        let pr_decoded: PrCreateResult =
            serde_json::from_str(&pr_json).expect("反序列化 PrCreateResult 失败");
        assert_eq!(pr_decoded, pr_res);

        let checks_res = PrChecksResult {
            worktree_id: "wt-pr-1".to_string(),
            branch: "keel/feat-pr".to_string(),
            pr_url: Some("https://github.com/keel-dev/keel/pull/42".to_string()),
            checks: vec![
                CiCheckItem {
                    name: "cargo-fmt".to_string(),
                    state: "SUCCESS".to_string(),
                    bucket: "pass".to_string(),
                    workflow: Some("CI".to_string()),
                    link: Some("https://github.com/keel-dev/keel/actions/runs/1".to_string()),
                },
                CiCheckItem {
                    name: "cargo-test".to_string(),
                    state: "FAILURE".to_string(),
                    bucket: "fail".to_string(),
                    workflow: Some("CI".to_string()),
                    link: None,
                },
            ],
            failed_count: 1,
            passed_count: 1,
            pending_count: 0,
            summary: "共 2 项检查：1 通过 / 1 失败 / 0 进行中".to_string(),
        };
        let checks_json =
            serde_json::to_string(&checks_res).expect("序列化 PrChecksResult 失败");
        let checks_decoded: PrChecksResult =
            serde_json::from_str(&checks_json).expect("反序列化 PrChecksResult 失败");
        assert_eq!(checks_decoded, checks_res);

        let feed_res = FeedCiResult {
            worktree_id: "wt-pr-1".to_string(),
            session_id: "sess-1".to_string(),
            failed_checks: vec!["cargo-test".to_string()],
            prompt_sent: "请修复失败检查项 cargo-test".to_string(),
        };
        let feed_json = serde_json::to_string(&feed_res).expect("序列化 FeedCiResult 失败");
        let feed_decoded: FeedCiResult =
            serde_json::from_str(&feed_json).expect("反序列化 FeedCiResult 失败");
        assert_eq!(feed_decoded, feed_res);
    }

    #[test]
    fn test_ecosystem_agents_config_and_steering_queue_models() {
        // 验证新增 AgentKind 变体的 snake_case 序列化与反序列化
        for (kind, expected_json) in [
            (AgentKind::Gemini, "\"gemini\""),
            (AgentKind::Opencode, "\"opencode\""),
            (AgentKind::Aider, "\"aider\""),
            (AgentKind::Custom, "\"custom\""),
        ] {
            let encoded = serde_json::to_string(&kind).expect("序列化 AgentKind 失败");
            assert_eq!(encoded, expected_json);
            let decoded: AgentKind =
                serde_json::from_str(&encoded).expect("反序列化 AgentKind 失败");
            assert_eq!(decoded, kind);
        }

        // 验证 .keel.toml 自定义预设解析与老配置向后兼容
        let legacy_cfg: KeelConfig = toml::from_str(
            r#"
[worktree]
base_dir = ".keel/wt"
"#,
        )
        .expect("老版本 .keel.toml 必须保持完全兼容");
        assert!(legacy_cfg.agents.presets.is_empty());

        let custom_cfg: KeelConfig = toml::from_str(
            r#"
[[agents.presets]]
id = "my-aider"
display_name = "Aider (Claude)"
command = ["aider", "--model", "claude-sonnet"]
resume_arg = "--restore"
"#,
        )
        .expect("解析 [[agents.presets]] 失败");
        assert_eq!(custom_cfg.agents.presets.len(), 1);
        assert_eq!(custom_cfg.agents.presets[0].id, "my-aider");
        assert_eq!(custom_cfg.agents.presets[0].display_name, "Aider (Claude)");
        assert_eq!(
            custom_cfg.agents.presets[0].command,
            vec![
                "aider".to_string(),
                "--model".to_string(),
                "claude-sonnet".to_string()
            ]
        );
        assert_eq!(
            custom_cfg.agents.presets[0].resume_arg.as_deref(),
            Some("--restore")
        );

        // 验证 AvailableAgentInfo 与 QueuedPromptItem 往返序列化
        let agent_info = AvailableAgentInfo {
            kind: AgentKind::Gemini,
            id: "gemini".to_string(),
            display_name: "Gemini CLI".to_string(),
            binary: "gemini".to_string(),
            installed: true,
            resolved_path: Some("/usr/local/bin/gemini".to_string()),
            is_custom: false,
        };
        let agent_json =
            serde_json::to_string(&agent_info).expect("序列化 AvailableAgentInfo 失败");
        let agent_back: AvailableAgentInfo =
            serde_json::from_str(&agent_json).expect("反序列化 AvailableAgentInfo 失败");
        assert_eq!(agent_back, agent_info);

        let queue_item = QueuedPromptItem {
            id: "q-1".to_string(),
            session_id: "sess-1".to_string(),
            worktree_id: "wt-1".to_string(),
            prompt_text: "请补充单元测试并修复 clippy 告警".to_string(),
            position: 1,
            status: QueuedPromptStatus::Pending,
            created_at: 1_767_225_600_500,
            dispatched_at: None,
        };
        let queue_json =
            serde_json::to_string(&queue_item).expect("序列化 QueuedPromptItem 失败");
        assert!(queue_json.contains("\"status\":\"pending\""));
        let queue_back: QueuedPromptItem =
            serde_json::from_str(&queue_json).expect("反序列化 QueuedPromptItem 失败");
        assert_eq!(queue_back, queue_item);
    }

    #[test]
    fn test_checkpoint_models_roundtrip() {
        for (trigger, expected_json) in [
            (CheckpointTrigger::Manual, "\"manual\""),
            (CheckpointTrigger::BeforeDispatch, "\"before_dispatch\""),
            (
                CheckpointTrigger::BeforeQueueDispatch,
                "\"before_queue_dispatch\"",
            ),
            (CheckpointTrigger::AgentDone, "\"agent_done\""),
            (CheckpointTrigger::BeforeSync, "\"before_sync\""),
            (CheckpointTrigger::BeforeRestore, "\"before_restore\""),
        ] {
            let encoded = serde_json::to_string(&trigger).expect("序列化 CheckpointTrigger 失败");
            assert_eq!(encoded, expected_json);
            let decoded: CheckpointTrigger =
                serde_json::from_str(&encoded).expect("反序列化 CheckpointTrigger 失败");
            assert_eq!(decoded, trigger);
        }

        let cp1 = WorktreeCheckpoint {
            id: "cp-1".to_string(),
            worktree_id: "wt-1".to_string(),
            seq: 1,
            label: "Round 1 完成".to_string(),
            trigger: CheckpointTrigger::Manual,
            head_commit: "1111111111111111111111111111111111111111".to_string(),
            snapshot_oid: "2222222222222222222222222222222222222222".to_string(),
            snapshot_ref: "refs/keel/checkpoints/wt-1/1".to_string(),
            files_changed: 3,
            created_at: 1_767_225_601_000,
        };
        let cp_json = serde_json::to_string(&cp1).expect("序列化 WorktreeCheckpoint 失败");
        assert!(cp_json.contains("\"trigger\":\"manual\""));
        let cp_back: WorktreeCheckpoint =
            serde_json::from_str(&cp_json).expect("反序列化 WorktreeCheckpoint 失败");
        assert_eq!(cp_back, cp1);

        let backup = WorktreeCheckpoint {
            id: "cp-2".to_string(),
            worktree_id: "wt-1".to_string(),
            seq: 2,
            label: "回滚前自动备份".to_string(),
            trigger: CheckpointTrigger::BeforeRestore,
            head_commit: "1111111111111111111111111111111111111111".to_string(),
            snapshot_oid: "3333333333333333333333333333333333333333".to_string(),
            snapshot_ref: "refs/keel/checkpoints/wt-1/2".to_string(),
            files_changed: 4,
            created_at: 1_767_225_602_000,
        };

        let restore_res = CheckpointRestoreResult {
            restored_checkpoint: cp1,
            backup_checkpoint: Some(backup),
            restored_files: 2,
            removed_files: 1,
        };
        let restore_json =
            serde_json::to_string(&restore_res).expect("序列化 CheckpointRestoreResult 失败");
        assert!(restore_json.contains("\"trigger\":\"before_restore\""));
        let restore_back: CheckpointRestoreResult =
            serde_json::from_str(&restore_json).expect("反序列化 CheckpointRestoreResult 失败");
        assert_eq!(restore_back, restore_res);
    }

    #[test]
    fn test_cost_models_and_race_entry_backward_compat() {
        for (src, expected_json) in [
            (CostSource::OutputParser, "\"output_parser\""),
            (CostSource::Hook, "\"hook\""),
            (CostSource::Acp, "\"acp\""),
            (CostSource::Estimated, "\"estimated\""),
        ] {
            let encoded = serde_json::to_string(&src).expect("序列化 CostSource 失败");
            assert_eq!(encoded, expected_json);
            let decoded: CostSource =
                serde_json::from_str(&encoded).expect("反序列化 CostSource 失败");
            assert_eq!(decoded, src);
        }

        let usage = SessionCostUsage {
            session_id: "sess-cost-1".to_string(),
            worktree_id: "wt-cost-1".to_string(),
            agent_kind: AgentKind::Claude,
            input_tokens: 12_400,
            output_tokens: 3_200,
            cache_read_tokens: 8_100,
            cache_write_tokens: 1_500,
            estimated_cost_usd: 0.142,
            model_hint: Some("claude-sonnet-4-5".to_string()),
            source: CostSource::OutputParser,
            updated_at: 1_767_225_609_000,
        };
        let usage_json = serde_json::to_string(&usage).expect("序列化 SessionCostUsage 失败");
        assert!(usage_json.contains("\"source\":\"output_parser\""));
        let usage_back: SessionCostUsage =
            serde_json::from_str(&usage_json).expect("反序列化 SessionCostUsage 失败");
        assert_eq!(usage_back, usage);

        let summary = CostSummary {
            total_cost_usd: 0.142,
            total_input_tokens: 12_400,
            total_output_tokens: 3_200,
            total_cache_read_tokens: 8_100,
            sessions: vec![usage.clone()],
            sampled_at: 1_767_225_609_500,
        };
        let summary_json = serde_json::to_string(&summary).expect("序列化 CostSummary 失败");
        let summary_back: CostSummary =
            serde_json::from_str(&summary_json).expect("反序列化 CostSummary 失败");
        assert_eq!(summary_back, summary);

        // 验证旧版本 RaceEntry JSON（不含 input_tokens / output_tokens / cache_read_tokens）仍可向后兼容反序列化
        let legacy_entry_json = r#"{
            "race_id": "race-legacy",
            "worktree_id": "wt-legacy",
            "session_id": "sess-legacy",
            "agent_kind": "codex",
            "state": "done",
            "verify_status": "passed",
            "verify_output": null,
            "duration_ms": 2000,
            "peak_rss_bytes": 1024,
            "files_changed": 1,
            "lines_added": 10,
            "lines_deleted": 2,
            "estimated_cost_usd": 0.05
        }"#;
        let legacy_entry: RaceEntry =
            serde_json::from_str(legacy_entry_json).expect("旧格式 RaceEntry 应向后兼容反序列化");
        assert_eq!(legacy_entry.input_tokens, 0);
        assert_eq!(legacy_entry.output_tokens, 0);
        assert_eq!(legacy_entry.cache_read_tokens, 0);
        assert_eq!(legacy_entry.estimated_cost_usd, Some(0.05));
    }

    #[test]
    fn test_design_mode_models_roundtrip() {
        let mut styles = BTreeMap::new();
        styles.insert("background-color".to_string(), "rgb(16, 185, 129)".to_string());
        styles.insert("border-radius".to_string(), "8px".to_string());
        styles.insert("display".to_string(), "inline-flex".to_string());

        let payload = DesignContextPayload {
            worktree_id: "wt-design-1".to_string(),
            page_url: "http://127.0.0.1:14010/dashboard".to_string(),
            selector: "#submit-btn".to_string(),
            tag_name: "button".to_string(),
            text_preview: "立即提交".to_string(),
            rect: Some(DesignElementRect {
                x: 120.5,
                y: 340.0,
                width: 148.0,
                height: 40.0,
            }),
            computed_styles: styles,
            html_snippet: "<button id=\"submit-btn\">立即提交</button>".to_string(),
            screenshot_data_url: Some("data:image/png;base64,iVBORw0KGgo=".to_string()),
            user_note: "请调整按钮为祖母绿渐变并增加禁用态 loading 动画".to_string(),
        };

        let payload_json =
            serde_json::to_string(&payload).expect("序列化 DesignContextPayload 失败");
        let payload_back: DesignContextPayload =
            serde_json::from_str(&payload_json).expect("反序列化 DesignContextPayload 失败");
        assert_eq!(payload_back, payload);

        // 验证可选字段省略时的默认兼容性
        let minimal_json = r#"{
            "worktree_id": "wt-design-2",
            "selector": ".hero-card"
        }"#;
        let minimal: DesignContextPayload =
            serde_json::from_str(minimal_json).expect("反序列化最小 DesignContextPayload 失败");
        assert_eq!(minimal.worktree_id, "wt-design-2");
        assert_eq!(minimal.selector, ".hero-card");
        assert_eq!(minimal.rect, None);
        assert!(minimal.computed_styles.is_empty());
        assert_eq!(minimal.screenshot_data_url, None);

        let result = DesignDispatchResult {
            worktree_id: "wt-design-1".to_string(),
            session_id: "sess-design-1".to_string(),
            selector: "#submit-btn".to_string(),
            screenshot_path: Some("/tmp/keel-design-wt-design-1/capture-1767225600000.png".to_string()),
            prompt_sent: "## Keel Chrome Design Mode 页面修改指令\n...".to_string(),
        };
        let res_json =
            serde_json::to_string(&result).expect("序列化 DesignDispatchResult 失败");
        let res_back: DesignDispatchResult =
            serde_json::from_str(&res_json).expect("反序列化 DesignDispatchResult 失败");
        assert_eq!(res_back, result);
    }

    #[test]
    fn test_personal_bot_models_roundtrip_and_defaults() {
        // 1. 验证 BotBrainProviderKind 蛇形序列化往返
        for (kind, expected_json) in [
            (BotBrainProviderKind::LocalCli, "\"local_cli\""),
            (BotBrainProviderKind::Anthropic, "\"anthropic\""),
            (BotBrainProviderKind::Gemini, "\"gemini\""),
            (BotBrainProviderKind::Ollama, "\"ollama\""),
            (BotBrainProviderKind::CustomHttp, "\"custom_http\""),
            (BotBrainProviderKind::Deterministic, "\"deterministic\""),
        ] {
            let encoded =
                serde_json::to_string(&kind).expect("序列化 BotBrainProviderKind 失败");
            assert_eq!(encoded, expected_json);
            let decoded: BotBrainProviderKind =
                serde_json::from_str(&encoded).expect("反序列化 BotBrainProviderKind 失败");
            assert_eq!(decoded, kind);
        }

        // 2. 验证 BotBrainConfig 默认值及部分字段反序列化兼容性
        let default_cfg = BotBrainConfig::default();
        assert_eq!(default_cfg.provider, BotBrainProviderKind::LocalCli);
        assert_eq!(default_cfg.cli_agent, Some(AgentKind::Claude));
        assert_eq!(default_cfg.api_base_url, None);
        assert_eq!(default_cfg.api_key_env, None);
        assert_eq!(default_cfg.model, None);
        assert_eq!(default_cfg.max_tool_steps, 6);

        let partial_cfg: BotBrainConfig =
            serde_json::from_str(r#"{"provider":"anthropic","api_key_env":"ANTHROPIC_API_KEY"}"#)
                .expect("反序列化部分 BotBrainConfig 失败");
        assert_eq!(partial_cfg.provider, BotBrainProviderKind::Anthropic);
        assert_eq!(
            partial_cfg.api_key_env.as_deref(),
            Some("ANTHROPIC_API_KEY")
        );
        assert_eq!(partial_cfg.max_tool_steps, 6);

        let cfg_json = serde_json::to_string(&partial_cfg).expect("序列化 BotBrainConfig 失败");
        let cfg_back: BotBrainConfig =
            serde_json::from_str(&cfg_json).expect("反序列化 BotBrainConfig 失败");
        assert_eq!(cfg_back, partial_cfg);

        // 3. 验证 BotMemoryDocs 往返
        let docs = BotMemoryDocs {
            soul_md: "# SOUL\n以事实工具为先".to_string(),
            memory_md: "# MEMORY\n- 偏好 Rust".to_string(),
            bot_dir: "/tmp/keel-bot-test".to_string(),
            updated_at: 1_767_225_700_000,
        };
        let docs_json = serde_json::to_string(&docs).expect("序列化 BotMemoryDocs 失败");
        let docs_back: BotMemoryDocs =
            serde_json::from_str(&docs_json).expect("反序列化 BotMemoryDocs 失败");
        assert_eq!(docs_back, docs);

        // 4. 验证 BotMessageRole、BotToolCallRecord、BotMessage 与 BotChatResult 往返
        for (role, expected_json) in [
            (BotMessageRole::User, "\"user\""),
            (BotMessageRole::Assistant, "\"assistant\""),
            (BotMessageRole::Tool, "\"tool\""),
            (BotMessageRole::System, "\"system\""),
        ] {
            let encoded = serde_json::to_string(&role).expect("序列化 BotMessageRole 失败");
            assert_eq!(encoded, expected_json);
            let decoded: BotMessageRole =
                serde_json::from_str(&encoded).expect("反序列化 BotMessageRole 失败");
            assert_eq!(decoded, role);
        }

        let tool_call = BotToolCallRecord {
            id: "tc-1".to_string(),
            tool_name: "memory_and_cost_report".to_string(),
            arguments_json: "{}".to_string(),
            output_summary: "Daemon RSS 18.2 MiB, Total Cost $0.14".to_string(),
            success: true,
            duration_ms: 12,
        };
        let user_msg = BotMessage {
            id: "msg-u-1".to_string(),
            role: BotMessageRole::User,
            content: "汇报当前内存与费用".to_string(),
            source: "cli".to_string(),
            tool_calls: Vec::new(),
            created_at: 1_767_225_701_000,
        };
        let assistant_msg = BotMessage {
            id: "msg-a-1".to_string(),
            role: BotMessageRole::Assistant,
            content: "已完成巡检：当前 Daemon RSS 18.2 MiB，累计费用 $0.14。".to_string(),
            source: "cli".to_string(),
            tool_calls: vec![tool_call.clone()],
            created_at: 1_767_225_701_050,
        };
        let chat_res = BotChatResult {
            user_message: user_msg,
            assistant_message: assistant_msg,
            tool_calls: vec![tool_call],
            provider_used: "deterministic".to_string(),
        };

        let chat_json = serde_json::to_string(&chat_res).expect("序列化 BotChatResult 失败");
        assert!(chat_json.contains("\"role\":\"user\""));
        assert!(chat_json.contains("\"role\":\"assistant\""));
        let chat_back: BotChatResult =
            serde_json::from_str(&chat_json).expect("反序列化 BotChatResult 失败");
        assert_eq!(chat_back, chat_res);
    }

    #[test]
    fn test_patrol_and_remote_channel_models_roundtrip() {
        // 1. 验证 ChannelKind 蛇形序列化往返
        for (kind, expected_json) in [
            (ChannelKind::Telegram, "\"telegram\""),
            (ChannelKind::Feishu, "\"feishu\""),
            (ChannelKind::GenericWebhook, "\"generic_webhook\""),
        ] {
            let encoded = serde_json::to_string(&kind).expect("序列化 ChannelKind 失败");
            assert_eq!(encoded, expected_json);
            let decoded: ChannelKind =
                serde_json::from_str(&encoded).expect("反序列化 ChannelKind 失败");
            assert_eq!(decoded, kind);
        }

        // 2. 验证 BotPatrolJob 与 PatrolRunResult 往返
        let patrol = BotPatrolJob {
            id: "patrol-1".to_string(),
            name: "工作台每半小时巡检".to_string(),
            prompt: "汇报仓库、内存、费用与冲突雷达状态".to_string(),
            interval_minutes: 30,
            enabled: true,
            notify_channels: true,
            last_run_at: Some(1_767_225_800_000),
            last_summary: Some("已巡检 2 个仓库，0 冲突".to_string()),
            last_success: Some(true),
            created_at: 1_767_225_700_000,
        };
        let run_res = PatrolRunResult {
            patrol: patrol.clone(),
            assistant_reply: "巡检完成，一切正常。".to_string(),
            tool_calls_count: 3,
            notified_channels: 2,
            duration_ms: 42,
        };
        let run_json = serde_json::to_string(&run_res).expect("序列化 PatrolRunResult 失败");
        let run_back: PatrolRunResult =
            serde_json::from_str(&run_json).expect("反序列化 PatrolRunResult 失败");
        assert_eq!(run_back, run_res);

        // 3. 验证 RemoteChannelConfig 与 ChannelTestResult 往返
        let channel = RemoteChannelConfig {
            id: "chan-tg-1".to_string(),
            name: "我的 Telegram 机器人".to_string(),
            kind: ChannelKind::Telegram,
            enabled: true,
            api_base_url: Some("https://api.telegram.org".to_string()),
            token_env: Some("KEEL_TG_BOT_TOKEN".to_string()),
            webhook_url_env: None,
            signing_secret_env: None,
            allowed_chat_ids: vec!["10001".to_string(), "-100200300".to_string()],
            poll_inbound: true,
            created_at: 1_767_225_710_000,
        };
        let chan_json =
            serde_json::to_string(&channel).expect("序列化 RemoteChannelConfig 失败");
        assert!(chan_json.contains("\"kind\":\"telegram\""));
        let chan_back: RemoteChannelConfig =
            serde_json::from_str(&chan_json).expect("反序列化 RemoteChannelConfig 失败");
        assert_eq!(chan_back, channel);

        let test_res = ChannelTestResult {
            channel_id: "chan-tg-1".to_string(),
            kind: ChannelKind::Telegram,
            ok: true,
            status_code: Some(200),
            message: "Telegram 通道联通测试成功".to_string(),
        };
        let test_json =
            serde_json::to_string(&test_res).expect("序列化 ChannelTestResult 失败");
        let test_back: ChannelTestResult =
            serde_json::from_str(&test_json).expect("反序列化 ChannelTestResult 失败");
        assert_eq!(test_back, test_res);
    }

    #[test]
    fn test_dive_bridge_models_roundtrip() {
        for (kind, expected_json) in [
            (DiveCommandKind::Observe, "\"observe\""),
            (DiveCommandKind::Execute, "\"execute\""),
            (DiveCommandKind::Abort, "\"abort\""),
        ] {
            let encoded = serde_json::to_string(&kind).expect("序列化 DiveCommandKind 失败");
            assert_eq!(encoded, expected_json);
            let decoded: DiveCommandKind =
                serde_json::from_str(&encoded).expect("反序列化 DiveCommandKind 失败");
            assert_eq!(decoded, kind);
        }

        let status = DiveExecutorStatus {
            connected: true,
            client_id: Some(7),
            accessibility_granted: true,
            screen_recording_granted: false,
            dry_run_default: true,
            is_aborted: false,
            privacy_blacklist_count: 8,
            recent_actions_count: 3,
            updated_at: 1_767_225_900_000,
        };
        let status_json =
            serde_json::to_string(&status).expect("序列化 DiveExecutorStatus 失败");
        let status_back: DiveExecutorStatus =
            serde_json::from_str(&status_json).expect("反序列化 DiveExecutorStatus 失败");
        assert_eq!(status_back, status);

        let envelope = DiveCommandEnvelope {
            request_id: "dive-req-1".to_string(),
            command: DiveCommandKind::Execute,
            payload: serde_json::json!({
                "action": { "kind": "click_element", "mark_id": 1, "reason": "预览保存" },
                "dry_run": true
            }),
            timeout_ms: 15_000,
        };
        let env_json =
            serde_json::to_string(&envelope).expect("序列化 DiveCommandEnvelope 失败");
        assert!(env_json.contains("\"command\":\"execute\""));
        let env_back: DiveCommandEnvelope =
            serde_json::from_str(&env_json).expect("反序列化 DiveCommandEnvelope 失败");
        assert_eq!(env_back, envelope);

        let audit = DiveAuditRecord {
            id: "dive-audit-1".to_string(),
            request_id: "dive-req-1".to_string(),
            command: DiveCommandKind::Execute,
            summary: "Dry-Run 预览点击 #1 @(420, 180)".to_string(),
            dry_run: true,
            executed: false,
            aborted: false,
            risk_level: "low".to_string(),
            created_at: 1_767_225_901_000,
        };
        let audit_json =
            serde_json::to_string(&audit).expect("序列化 DiveAuditRecord 失败");
        let audit_back: DiveAuditRecord =
            serde_json::from_str(&audit_json).expect("反序列化 DiveAuditRecord 失败");
        assert_eq!(audit_back, audit);
    }
}
