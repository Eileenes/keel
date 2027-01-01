// Keel Web UI 核心类型定义
// 严格对齐 crates/keel-protocol/src/models.rs 与 crates/keel-protocol/src/rpc.rs

/** 支持托管的编程 Agent 类型 */
export type AgentKind =
  | 'claude'
  | 'codex'
  | 'gemini'
  | 'opencode'
  | 'aider'
  | 'acp'
  | 'shell'
  | 'custom';

/** 本机自动探测到的可用生态 CLI Agent 与自定义预设 */
export interface AvailableAgentInfo {
  kind: AgentKind;
  id: string;
  display_name: string;
  binary: string;
  installed: boolean;
  resolved_path: string | null;
  is_custom: boolean;
}

/** Steering Queue 排队指令状态 */
export type QueuedPromptStatus = 'pending' | 'dispatched' | 'cancelled';

/** Steering Queue 单条排队指令条目 */
export interface QueuedPromptItem {
  id: string;
  session_id: string;
  worktree_id: string;
  prompt_text: string;
  position: number;
  status: QueuedPromptStatus;
  created_at: number;
  dispatched_at: number | null;
}

/** session.queue_prompt 返回体 */
export interface EnqueuePromptResult {
  item: QueuedPromptItem;
  dispatched_immediately: boolean;
  pending_count: number;
}

/** Agent 会话底层传输模式 */
export type TransportMode = 'pty' | 'acp';

/** Agent 运行时生命周期状态 */
export type AgentState =
  | 'starting'
  | 'working'
  | 'waiting_permission'
  | 'idle'
  | 'done'
  | 'suspended'
  | 'error';

/** 已注册的 Git 仓库元数据 */
export interface Repo {
  id: string;
  name: string;
  root_path: string;
  default_branch: string;
  created_at: number;
}

/** Worktree 生命周期状态 */
export type WorktreeStatus = 'active' | 'archived';

/** 隔离的 Git Worktree 实例及其端口分配信息 */
export interface Worktree {
  id: string;
  repo_id: string;
  name: string;
  branch: string;
  base_ref: string;
  worktree_path: string;
  allocated_port: number;
  status: WorktreeStatus;
  created_at: number;
}

/** 与 Worktree 绑定的 Agent 会话记录 */
export interface Session {
  id: string;
  stream_id: number;
  worktree_id: string;
  agent_kind: AgentKind;
  transport_mode: TransportMode;
  state: AgentState;
  pgid: number | null;
  resume_token: string | null;
  last_rss_bytes: number;
  peak_rss_bytes: number;
  updated_at: number;
}

/** 进程树节点分类（用于资源画像与 MCP 重复检测） */
export type ProcessCategory = 'agent' | 'mcp' | 'dev_server' | 'other';

/** 单个进程树节点采样指标 */
export interface ProcessTreeNode {
  pid: number;
  ppid: number;
  name: string;
  command: string;
  category: ProcessCategory;
  rss_bytes: number;
  listening_ports: number[];
}

/** 跨 Worktree 重复拉起的 MCP Server 统计分组 */
export interface McpDuplicateGroup {
  server_signature: string;
  instance_count: number;
  total_rss_bytes: number;
  wasted_rss_bytes: number;
  worktree_ids: string[];
}

/** 单个会话及 Worktree 的进程与内存实时指标 */
export interface ProcessMetrics {
  session_id: string;
  worktree_id: string;
  total_rss_bytes: number;
  agent_rss_bytes: number;
  mcp_rss_bytes: number;
  dev_server_rss_bytes: number;
  listening_ports: number[];
  processes: ProcessTreeNode[];
  sampled_at: number;
}

/** 真实 Token 与 USD 费用数据来源 */
export type CostSource = 'output_parser' | 'hook' | 'acp' | 'estimated';

/** 单个会话的实时 Token 用量与 USD 成本账单 */
export interface SessionCostUsage {
  session_id: string;
  worktree_id: string;
  agent_kind: AgentKind;
  input_tokens: number;
  output_tokens: number;
  cache_read_tokens: number;
  cache_write_tokens: number;
  estimated_cost_usd: number;
  model_hint: string | null;
  source: CostSource;
  updated_at: number;
}

/** 全局 Token 用量与 USD 成本汇总账单 */
export interface CostSummary {
  total_cost_usd: number;
  total_input_tokens: number;
  total_output_tokens: number;
  total_cache_read_tokens: number;
  sessions: SessionCostUsage[];
  sampled_at: number;
}

/** 全局内存概览汇总（含重复 MCP 检测） */
export interface GlobalMemorySummary {
  daemon_rss_bytes: number;
  total_worktrees_rss_bytes: number;
  duplicate_mcp_groups: McpDuplicateGroup[];
  sampled_at: number;
}

/** Diff 批注所在的代码侧（旧版本 / 新版本） */
export type DiffSide = 'old' | 'new';

/** 代码审阅批注流转状态 */
export type AnnotationStatus = 'open' | 'dispatched' | 'resolved' | 'outdated';

/** 绑定在具体文件行号上的代码审阅批注 */
export interface ReviewAnnotation {
  id: string;
  worktree_id: string;
  commit_hash: string;
  file_path: string;
  side: DiffSide;
  line_start: number;
  line_end: number;
  code_snippet: string;
  comment_body: string;
  status: AnnotationStatus;
  created_at: number;
}

/** 单个文件的 Git 状态摘要 */
export interface GitFileStatus {
  path: string;
  status_code: string;
  staged: boolean;
  additions: number;
  deletions: number;
}

/** Diff 区块内单行变更类型 */
export type GitDiffLineKind = 'context' | 'add' | 'del';

/** Diff 区块中的单行内容 */
export interface GitDiffLine {
  kind: GitDiffLineKind;
  old_line: number | null;
  new_line: number | null;
  content: string;
}

/** Diff 中的单个 Hunk 区块 */
export interface GitDiffHunk {
  header: string;
  old_start: number;
  old_lines: number;
  new_start: number;
  new_lines: number;
  lines: GitDiffLine[];
}

/** 单个文件的完整 Diff 结构 */
export interface GitDiffFile {
  path: string;
  old_path: string | null;
  status: string;
  additions: number;
  deletions: number;
  is_binary: boolean;
  hunks: GitDiffHunk[];
}

/** git.diff RPC 方法返回体 */
export interface GitDiffResponse {
  worktree_id: string;
  commit_hash: string;
  files: GitDiffFile[];
}

/** 自动验收门禁执行状态 */
export type VerifyStatus = 'pending' | 'running' | 'passed' | 'failed' | 'skipped';

/** 多模型赛马对比分组状态 */
export type RaceStatus = 'running' | 'completed' | 'cancelled';

/** 赛马对比中单个参赛 Agent 的实时状态与指标 */
export interface RaceEntry {
  race_id: string;
  worktree_id: string;
  session_id: string;
  agent_kind: AgentKind;
  state: AgentState;
  verify_status: VerifyStatus;
  verify_output: string | null;
  duration_ms: number;
  peak_rss_bytes: number;
  files_changed: number;
  lines_added: number;
  lines_deleted: number;
  estimated_cost_usd: number | null;
  input_tokens: number;
  output_tokens: number;
  cache_read_tokens: number;
}

/** 多模型并行赛马（Compare Race）任务组 */
export interface RaceGroup {
  id: string;
  repo_id: string;
  prompt_text: string;
  base_ref: string;
  verify_cmd: string | null;
  winner_wt_id: string | null;
  status: RaceStatus;
  entries: RaceEntry[];
  created_at: number;
}

/** Agent 工具调用权限审批请求 */
export interface PermissionRequest {
  request_id: string;
  session_id: string;
  worktree_id: string;
  tool_name: string;
  description: string;
  command_preview: string | null;
  created_at: number;
}

/** 用户对权限请求的审批决策 */
export type PermissionDecision = 'allow_once' | 'allow_always' | 'deny';

/** daemon.info 返回体 */
export interface DaemonInfo {
  version: string;
  pid: number;
  uptime_sec: number;
  daemon_rss_bytes: number;
  socket_path: string;
  listening_tcp_ports: number | number[];
}

/** worktree.list 返回的聚合项 */
export interface WorktreeListItem {
  worktree: Worktree;
  session: Session | null;
  metrics: ProcessMetrics | null;
  /** 当前会话实时 Token 与 USD 成本（未采集到时为 null/undefined） */
  cost?: SessionCostUsage | null;
  /** 工作区未提交变更文件数 */
  dirty_files_count?: number;
  /** 待处理的红笔批注数量 */
  open_annotations_count?: number;
  /** 待发送的 Steering Queue 排队指令数量 */
  queued_prompts_count?: number;
}

/** review.list 返回体 */
export interface ReviewListResponse {
  current_head: string;
  annotations: ReviewAnnotation[];
}

/** review.dispatch_to_agent 返回体 */
export interface DispatchAnnotationsResponse {
  dispatched_count: number;
  prompt_sent: string;
  head_drifted: boolean;
}

/** compare.pick_winner 返回体 */
export interface PickWinnerResponse {
  race: RaceGroup;
  merged_commit: string;
  archived_worktree_ids: string[];
}

/** permission.respond 返回体 */
export interface PermissionRespondResponse {
  accepted: boolean;
}

/** 跨 Worktree 同一文件撞车冲突明细 */
export interface WorktreeFileConflict {
  file_path: string;
  worktree_ids: string[];
  branches: string[];
}

/** 单个仓库的跨 Worktree 冲突雷达扫描报告 */
export interface ConflictRadarReport {
  repo_id: string;
  scanned_worktrees: number;
  conflicts: WorktreeFileConflict[];
  scanned_at: number;
}

/** Worktree 同步基准分支所采用的 Git 合并策略 */
export type SyncStrategy = 'rebase' | 'merge';

/** worktree.sync_base 安全同步操作结果 */
export interface WorktreeSyncResult {
  worktree_id: string;
  base_ref: string;
  strategy: SyncStrategy;
  synced: boolean;
  already_up_to_date: boolean;
  conflict_files: string[];
  new_head: string;
  message: string;
}

/** git.commit 返回体 */
export interface GitCommitResult {
  commit_hash: string;
}

/** git.create_pr 创建 GitHub PR 返回体 */
export interface PrCreateResult {
  worktree_id: string;
  branch: string;
  base_ref: string;
  pr_url: string;
  draft: boolean;
  title: string;
}

/** 单个 GitHub PR CI 检查项状态 */
export interface CiCheckItem {
  name: string;
  state: string;
  bucket: string;
  workflow: string | null;
  link: string | null;
}

/** git.pr_checks 查询 PR CI 检查状态返回体 */
export interface PrChecksResult {
  worktree_id: string;
  branch: string;
  pr_url: string | null;
  checks: CiCheckItem[];
  failed_count: number;
  passed_count: number;
  pending_count: number;
  summary: string;
}

/** git.feed_ci_to_agent 回灌 CI 失败日志给 Agent 修复返回体 */
export interface FeedCiResult {
  worktree_id: string;
  session_id: string;
  failed_checks: string[];
  prompt_sent: string;
}

/** 轮次快照触发来源 */
export type CheckpointTrigger =
  | 'manual'
  | 'before_dispatch'
  | 'before_queue_dispatch'
  | 'agent_done'
  | 'before_sync'
  | 'before_restore';

/** Worktree 零污染轮次快照记录 */
export interface WorktreeCheckpoint {
  id: string;
  worktree_id: string;
  seq: number;
  label: string;
  trigger: CheckpointTrigger;
  head_commit: string;
  snapshot_oid: string;
  snapshot_ref: string;
  files_changed: number;
  created_at: number;
}

/** checkpoint.restore 时光倒流回滚结果 */
export interface CheckpointRestoreResult {
  restored_checkpoint: WorktreeCheckpoint;
  backup_checkpoint: WorktreeCheckpoint | null;
  restored_files: number;
  removed_files: number;
}

/** Chrome Design Mode 扩展网关状态（extension.status） */
export interface ExtensionGatewayStatus {
  enabled: boolean;
  listen_addr: string | null;
  pairing_token_active: boolean;
}

/** extension.toggle 按需启停本地扩展网关返回体 */
export interface ExtensionGatewayToggleResult {
  enabled: boolean;
  listen_addr: string | null;
  pairing_token?: string | null;
}

/** Chrome Design Mode 选中元素的视口矩形尺寸与位置 */
export interface DesignElementRect {
  x: number;
  y: number;
  width: number;
  height: number;
}

/** Chrome Design Mode 回传给 Coding Agent 的页面元素上下文载荷 */
export interface DesignContextPayload {
  worktree_id: string;
  page_url: string;
  selector: string;
  tag_name: string;
  text_preview: string;
  rect: DesignElementRect | null;
  computed_styles: Record<string, string>;
  html_snippet: string;
  screenshot_data_url: string | null;
  user_note: string;
}

/** design.send_context RPC 注入返回体 */
export interface DesignDispatchResult {
  worktree_id: string;
  session_id: string;
  selector: string;
  screenshot_path: string | null;
  prompt_sent: string;
}

/** 前端主导航视图标识 */
export type ViewTab = 'kanban' | 'diff' | 'race';

/** 原生 Swift 壳下发的页面导航消息 */
export interface NativeNavigateMessage {
  type: 'navigate';
  view: ViewTab;
  worktree_id?: string;
  race_id?: string;
}

/** 服务端推送事件名（与 rpc.rs::events 对齐） */
export type KeelEventMethod =
  | 'event.agent_state'
  | 'event.process_metrics'
  | 'event.global_memory'
  | 'event.git_changed'
  | 'event.permission_requested'
  | 'event.pty_resync'
  | 'event.race_updated'
  | 'event.queue_updated'
  | 'event.checkpoint_created'
  | 'event.cost_updated'
  | 'event.design_context_received';

/** JSON-RPC 2.0 错误对象 */
export interface RpcErrorPayload {
  code: number;
  message: string;
  data?: unknown;
}
