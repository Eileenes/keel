// 工作区主视图：极简 40px 统一工具条 + 单条高优审批栏 + 清爽零堆叠标签的看板 / 列表双视图
import { useCallback, useEffect, useMemo, useState } from 'react';
import {
  AlertTriangle,
  ArrowUp,
  Check,
  ChevronDown,
  ChevronRight,
  GitCompare,
  GitMerge,
  LayoutGrid,
  List,
  ListOrdered,
  Pause,
  Play,
  Radar,
  RefreshCw,
  Search,
  Send,
  ShieldAlert,
  Terminal,
  Trash2,
  X,
} from 'lucide-react';
import { keelBridge } from '../../lib/bridge';
import {
  formatBytes,
  formatRelativeTime,
  formatUsd,
  getAgentKindMeta,
  getAgentStateMeta,
} from '../../lib/format';
import type {
  AgentState,
  ConflictRadarReport,
  CostSummary,
  EnqueuePromptResult,
  GlobalMemorySummary,
  PermissionDecision,
  PermissionRequest,
  QueuedPromptItem,
  Repo,
  SyncStrategy,
  WorktreeFileConflict,
  WorktreeListItem,
} from '../../lib/types';
import { McpMemoryLedger } from './McpMemoryLedger';

interface WorkspaceBoardProps {
  repos: Repo[];
  worktrees: WorktreeListItem[];
  memorySummary: GlobalMemorySummary | null;
  costSummary: CostSummary | null;
  conflictReports: ConflictRadarReport[];
  pendingPermissions: PermissionRequest[];
  loading: boolean;
  queueVersion?: number;
  onRefresh: () => void;
  onSuspendSession: (sessionId: string) => Promise<void>;
  onResumeSession: (sessionId: string) => Promise<void>;
  onSyncWorktreeBase: (worktreeId: string, strategy?: SyncStrategy) => Promise<void>;
  onRespondPermission: (
    requestId: string,
    decision: PermissionDecision,
  ) => Promise<void>;
  onOpenDiff: (worktreeId: string) => void;
  onFocusTerminal: (worktreeId: string, sessionId: string | null) => void;
}

interface KanbanColumnDef {
  id: 'working' | 'waiting' | 'review' | 'suspended';
  title: string;
  dotClass: string;
  states: AgentState[];
}

const KANBAN_COLUMNS: KanbanColumnDef[] = [
  { id: 'working', title: '进行中', dotClass: 'bg-emerald-400', states: ['working', 'starting'] },
  { id: 'waiting', title: '等待审批', dotClass: 'bg-amber-400', states: ['waiting_permission'] },
  { id: 'review', title: '待审阅', dotClass: 'bg-slate-400', states: ['done', 'idle', 'error'] },
  { id: 'suspended', title: '已休眠', dotClass: 'bg-sky-400', states: ['suspended'] },
];

export function WorkspaceBoard({
  repos,
  worktrees,
  memorySummary,
  costSummary,
  conflictReports,
  pendingPermissions,
  loading,
  queueVersion = 0,
  onRefresh,
  onSuspendSession,
  onResumeSession,
  onSyncWorktreeBase,
  onRespondPermission,
  onOpenDiff,
  onFocusTerminal,
}: WorkspaceBoardProps) {
  const [viewMode, setViewMode] = useState<'board' | 'list'>('board');
  const [selectedRepoId, setSelectedRepoId] = useState<string>('all');
  const [searchText, setSearchText] = useState('');
  const [ledgerOpen, setLedgerOpen] = useState(false);
  const [conflictsOpen, setConflictsOpen] = useState(false);
  const [busySessionId, setBusySessionId] = useState<string | null>(null);
  const [busySyncWtId, setBusySyncWtId] = useState<string | null>(null);
  const [busyPermissionId, setBusyPermissionId] = useState<string | null>(null);
  const [expandedProcessWt, setExpandedProcessWt] = useState<Record<string, boolean>>({});
  const [expandedQueueSession, setExpandedQueueSession] = useState<Record<string, boolean>>({});
  const [queueItemsBySession, setQueueItemsBySession] = useState<
    Record<string, QueuedPromptItem[]>
  >({});
  const [queueDraftBySession, setQueueDraftBySession] = useState<Record<string, string>>({});
  const [busyQueueSessionId, setBusyQueueSessionId] = useState<string | null>(null);

  const loadSessionQueue = useCallback(async (sessionId: string) => {
    try {
      const resp = await keelBridge.call<{ items: QueuedPromptItem[] }>('session.list_queue', {
        session_id: sessionId,
        include_history: false,
      });
      setQueueItemsBySession((prev) => ({ ...prev, [sessionId]: resp.items }));
    } catch (err) {
      keelBridge.notifyToast({
        title: '加载 Steering Queue 失败',
        detail: err instanceof Error ? err.message : String(err),
        tone: 'error',
      });
    }
  }, []);

  useEffect(() => {
    const openSessionIds = Object.entries(expandedQueueSession)
      .filter(([, isOpen]) => isOpen)
      .map(([sid]) => sid);
    for (const sid of openSessionIds) {
      void loadSessionQueue(sid);
    }
  }, [queueVersion, expandedQueueSession, loadSessionQueue]);

  const handleToggleQueueDrawer = (sessionId: string) => {
    const nextOpen = !expandedQueueSession[sessionId];
    setExpandedQueueSession((prev) => ({ ...prev, [sessionId]: nextOpen }));
    if (nextOpen) void loadSessionQueue(sessionId);
  };

  const handleEnqueuePrompt = async (sessionId: string) => {
    const text = (queueDraftBySession[sessionId] ?? '').trim();
    if (!text) return;
    setBusyQueueSessionId(sessionId);
    try {
      const res = await keelBridge.call<EnqueuePromptResult>('session.queue_prompt', {
        session_id: sessionId,
        prompt_text: text,
        dispatch_if_idle: true,
      });
      setQueueDraftBySession((prev) => ({ ...prev, [sessionId]: '' }));
      await loadSessionQueue(sessionId);
      onRefresh();
      keelBridge.notifyToast({
        title: res.dispatched_immediately ? '会话空闲，已立即发送指令' : '已加入 Steering Queue',
        detail: res.dispatched_immediately ? text : `当前排队共 ${res.pending_count} 条`,
        tone: res.dispatched_immediately ? 'success' : 'info',
      });
    } catch (err) {
      keelBridge.notifyToast({
        title: '排队指令提交失败',
        detail: err instanceof Error ? err.message : String(err),
        tone: 'error',
      });
    } finally {
      setBusyQueueSessionId(null);
    }
  };

  const handlePromoteQueueItem = async (sessionId: string, itemId: string) => {
    setBusyQueueSessionId(sessionId);
    try {
      await keelBridge.call('session.promote_queued_prompt', { id: itemId });
      await loadSessionQueue(sessionId);
    } finally {
      setBusyQueueSessionId(null);
    }
  };

  const handleRemoveQueueItem = async (sessionId: string, itemId: string) => {
    setBusyQueueSessionId(sessionId);
    try {
      await keelBridge.call('session.remove_queued_prompt', { id: itemId });
      await loadSessionQueue(sessionId);
      onRefresh();
    } finally {
      setBusyQueueSessionId(null);
    }
  };

  const handleClearQueue = async (sessionId: string) => {
    setBusyQueueSessionId(sessionId);
    try {
      await keelBridge.call('session.clear_queue', { session_id: sessionId });
      await loadSessionQueue(sessionId);
      onRefresh();
    } finally {
      setBusyQueueSessionId(null);
    }
  };

  const repoMap = useMemo(() => new Map(repos.map((r) => [r.id, r])), [repos]);
  const worktreeMap = useMemo(
    () => new Map(worktrees.map((w) => [w.worktree.id, w])),
    [worktrees],
  );

  const filteredWorktrees = useMemo(() => {
    const q = searchText.trim().toLowerCase();
    return worktrees.filter((item) => {
      if (item.worktree.status !== 'active') return false;
      if (selectedRepoId !== 'all' && item.worktree.repo_id !== selectedRepoId) {
        return false;
      }
      if (!q) return true;
      return (
        item.worktree.name.toLowerCase().includes(q) ||
        item.worktree.branch.toLowerCase().includes(q) ||
        (item.session?.agent_kind.toLowerCase().includes(q) ?? false)
      );
    });
  }, [worktrees, selectedRepoId, searchText]);

  const radarItems = useMemo(() => {
    const relevant =
      selectedRepoId === 'all'
        ? conflictReports
        : conflictReports.filter((r) => r.repo_id === selectedRepoId);
    const items: Array<{ repoId: string; conflict: WorktreeFileConflict }> = [];
    for (const report of relevant) {
      for (const conflict of report.conflicts) {
        items.push({ repoId: report.repo_id, conflict });
      }
    }
    return items;
  }, [conflictReports, selectedRepoId]);

  const totalRss =
    (memorySummary?.daemon_rss_bytes ?? 0) +
    (memorySummary?.total_worktrees_rss_bytes ?? 0);
  const totalCostUsd = costSummary?.total_cost_usd ?? 0;
  const dupMcpCount = memorySummary?.duplicate_mcp_groups.length ?? 0;

  const handleToggleSuspend = async (item: WorktreeListItem) => {
    if (!item.session) return;
    setBusySessionId(item.session.id);
    try {
      if (item.session.state === 'suspended') {
        await onResumeSession(item.session.id);
      } else {
        await onSuspendSession(item.session.id);
      }
    } finally {
      setBusySessionId(null);
    }
  };

  const handleSyncBase = async (worktreeId: string) => {
    setBusySyncWtId(worktreeId);
    try {
      await onSyncWorktreeBase(worktreeId, 'rebase');
    } finally {
      setBusySyncWtId(null);
    }
  };

  const handlePermissionDecision = async (
    reqId: string,
    decision: PermissionDecision,
  ) => {
    setBusyPermissionId(reqId);
    try {
      await onRespondPermission(reqId, decision);
    } finally {
      setBusyPermissionId(null);
    }
  };

  return (
    <div className="flex h-full flex-col overflow-hidden bg-[#0b0d12]">
      {/* 统一 40px 视图顶栏：筛选、资源账单触发、冲突入口、视图切换全部整合在一行 */}
      <div className="flex h-10 shrink-0 items-center justify-between gap-3 border-b border-white/[0.065] bg-[#0f1219] px-4">
        <div className="flex min-w-0 items-center gap-2">
          <select
            value={selectedRepoId}
            onChange={(e) => setSelectedRepoId(e.target.value)}
            className="keel-input w-auto pr-7 font-medium"
          >
            <option value="all" className="bg-[#141821]">
              全部仓库 ({repos.length})
            </option>
            {repos.map((repo) => (
              <option key={repo.id} value={repo.id} className="bg-[#141821]">
                {repo.name}
              </option>
            ))}
          </select>

          <div className="relative">
            <Search className="pointer-events-none absolute top-1/2 left-2.5 h-3.5 w-3.5 -translate-y-1/2 text-[#5b6578]" />
            <input
              type="text"
              value={searchText}
              onChange={(e) => setSearchText(e.target.value)}
              placeholder="过滤分支或 Agent..."
              className="keel-input w-52 pl-8"
            />
          </div>
        </div>

        <div className="flex shrink-0 items-center gap-2">
          {radarItems.length > 0 && (
            <button
              type="button"
              onClick={() => setConflictsOpen((v) => !v)}
              className={`keel-btn-ghost text-[11.5px] ${
                conflictsOpen ? 'bg-white/[0.07] text-rose-300' : 'text-rose-300/90'
              }`}
              title="查看跨 Worktree 文件撞车详情"
            >
              <Radar className="h-3.5 w-3.5" />
              <span>{radarItems.length} 处冲突</span>
            </button>
          )}

          <button
            type="button"
            onClick={() => setLedgerOpen((v) => !v)}
            className={`keel-btn-ghost font-mono text-[11.5px] ${
              ledgerOpen ? 'bg-white/[0.07] text-[#f1f5f9]' : 'text-[#8f9bb0]'
            }`}
            title="展开/收起内存、重复 MCP 与 Token 费用账单"
          >
            <span>{formatBytes(totalRss)}</span>
            <span className="text-[#465063]">·</span>
            <span>{formatUsd(totalCostUsd)}</span>
            {dupMcpCount > 0 && (
              <>
                <span className="text-[#465063]">·</span>
                <span className="text-amber-300/90">MCP×{dupMcpCount}</span>
              </>
            )}
            {ledgerOpen ? (
              <ChevronDown className="h-3 w-3" />
            ) : (
              <ChevronRight className="h-3 w-3" />
            )}
          </button>

          <div className="keel-seg">
            <button
              type="button"
              onClick={() => setViewMode('board')}
              className={`keel-seg-btn ${viewMode === 'board' ? 'keel-seg-btn-active' : ''}`}
            >
              <LayoutGrid className="h-3 w-3" />
              看板
            </button>
            <button
              type="button"
              onClick={() => setViewMode('list')}
              className={`keel-seg-btn ${viewMode === 'list' ? 'keel-seg-btn-active' : ''}`}
            >
              <List className="h-3 w-3" />
              列表
            </button>
          </div>

          <button
            type="button"
            onClick={onRefresh}
            disabled={loading}
            title="刷新工作区"
            className="keel-btn-ghost h-[28px] w-[28px] p-0"
          >
            <RefreshCw className={`h-3.5 w-3.5 ${loading ? 'animate-spin' : ''}`} />
          </button>
        </div>
      </div>

      {/* 主画布内容区 */}
      <div className="flex min-h-0 flex-1 flex-col gap-3.5 overflow-y-auto p-4">
        {/* 按需展开的账单与冲突明细面板（默认收起，保证主视图极致清爽） */}
        {ledgerOpen && (
          <McpMemoryLedger
            summary={memorySummary}
            costSummary={costSummary}
            worktrees={worktrees}
          />
        )}

        {conflictsOpen && radarItems.length > 0 && (
          <div className="keel-panel divide-y divide-white/[0.06] overflow-hidden">
            {radarItems.map(({ repoId, conflict }) => {
              const repo = repoMap.get(repoId);
              const firstWtId = conflict.worktree_ids[0];
              return (
                <div
                  key={`${repoId}:${conflict.file_path}`}
                  className="flex flex-wrap items-center justify-between gap-3 px-4 py-2.5 text-xs"
                >
                  <div className="min-w-0 flex-1">
                    <div className="flex items-center gap-2">
                      <span className="h-1.5 w-1.5 rounded-full bg-rose-400" />
                      <code className="truncate font-mono font-medium text-[#f1f5f9]">
                        {conflict.file_path}
                      </code>
                      {repo && (
                        <span className="font-mono text-[11px] text-[#647084]">
                          {repo.name}
                        </span>
                      )}
                    </div>
                    <div className="mt-1 pl-3.5 font-mono text-[11px] text-[#7e8a9e]">
                      重叠分支：{conflict.branches.join('  ↔  ')}
                    </div>
                  </div>
                  {firstWtId && (
                    <button
                      type="button"
                      onClick={() => onOpenDiff(firstWtId)}
                      className="keel-btn-secondary h-[26px] text-[11.5px]"
                    >
                      查看 Diff
                    </button>
                  )}
                </div>
              );
            })}
          </div>
        )}

        {/* 仅在存在真实待人工确认权限请求时显示单行操作提示 */}
        {pendingPermissions.map((req) => {
          const wt = worktreeMap.get(req.worktree_id)?.worktree;
          const isBusy = busyPermissionId === req.request_id;
          return (
            <div
              key={req.request_id}
              className="keel-surface flex flex-wrap items-center justify-between gap-3 border-l-2 border-l-amber-400 px-3.5 py-2.5"
            >
              <div className="flex min-w-0 flex-1 flex-wrap items-center gap-x-2.5 gap-y-1 text-xs">
                <ShieldAlert className="h-3.5 w-3.5 shrink-0 text-amber-400" />
                <span className="font-medium text-[#f1f5f9]">
                  {wt?.name ?? req.worktree_id}
                </span>
                <span className="text-[#8f9bb0]">请求执行</span>
                <code className="max-w-md truncate font-mono text-[11.5px] text-amber-200/95">
                  {req.command_preview || req.tool_name}
                </code>
              </div>

              <div className="flex shrink-0 items-center gap-1.5">
                <button
                  type="button"
                  disabled={isBusy}
                  onClick={() => handlePermissionDecision(req.request_id, 'allow_once')}
                  className="keel-btn-primary h-[26px] px-2.5 text-[11.5px]"
                >
                  <Check className="h-3 w-3" />
                  允许一次
                </button>
                <button
                  type="button"
                  disabled={isBusy}
                  onClick={() => handlePermissionDecision(req.request_id, 'allow_always')}
                  className="keel-btn-secondary h-[26px] px-2.5 text-[11.5px]"
                >
                  始终允许
                </button>
                <button
                  type="button"
                  disabled={isBusy}
                  onClick={() => handlePermissionDecision(req.request_id, 'deny')}
                  className="keel-btn-ghost h-[26px] px-2 text-[11.5px] hover:text-rose-300"
                >
                  <X className="h-3 w-3" />
                  拒绝
                </button>
              </div>
            </div>
          );
        })}

        {/* 主体工作区：清爽四列看板 或 紧凑列表 */}
        {viewMode === 'list' ? (
          <div className="keel-panel overflow-hidden">
            <div className="grid grid-cols-[minmax(220px,1.6fr)_130px_110px_100px_170px] items-center gap-3 border-b border-white/[0.06] px-4 py-2.5 text-[11px] font-medium text-[#6d788b]">
              <span>Worktree</span>
              <span>Agent · 状态</span>
              <span className="text-right">内存</span>
              <span className="text-right">花费</span>
              <span className="text-right">操作</span>
            </div>
            <div className="divide-y divide-white/[0.05]">
              {filteredWorktrees.map((item) => {
                const { worktree, session, metrics } = item;
                const repo = repoMap.get(worktree.repo_id);
                const state = session?.state ?? 'idle';
                const stateMeta = getAgentStateMeta(state);
                const kindMeta = session ? getAgentKindMeta(session.agent_kind) : null;
                const totalRss = metrics?.total_rss_bytes ?? session?.last_rss_bytes ?? 0;
                const isSuspended = state === 'suspended';
                const isBusy = session ? busySessionId === session.id : false;

                return (
                  <div
                    key={worktree.id}
                    className="grid grid-cols-[minmax(220px,1.6fr)_130px_110px_100px_170px] items-center gap-3 px-4 py-2.5 text-xs transition hover:bg-white/[0.025]"
                  >
                    <div className="min-w-0">
                      <div className="flex items-center gap-2">
                        <span className={`h-2 w-2 shrink-0 rounded-full ${stateMeta.dotClass}`} />
                        <span className="truncate font-medium text-[#f1f5f9]">
                          {worktree.name}
                        </span>
                      </div>
                      <div className="mt-0.5 truncate pl-4 font-mono text-[11px] text-[#647084]">
                        {repo ? `${repo.name} · ` : ''}
                        {worktree.branch}
                      </div>
                    </div>

                    <div className="text-[11.5px] text-[#9aa5b6]">
                      <span>{kindMeta?.shortLabel ?? 'Shell'}</span>
                      <span className="mx-1 text-[#465063]">·</span>
                      <span className={stateMeta.textClass}>{stateMeta.label}</span>
                    </div>

                    <div className="text-right font-mono text-[#cbd5e1]">
                      {formatBytes(totalRss)}
                    </div>

                    <div className="text-right font-mono text-[#9aa5b6]">
                      {item.cost && item.cost.estimated_cost_usd > 0
                        ? formatUsd(item.cost.estimated_cost_usd)
                        : '—'}
                    </div>

                    <div className="flex items-center justify-end gap-1">
                      <button
                        type="button"
                        onClick={() => onOpenDiff(worktree.id)}
                        className="keel-btn-ghost h-[26px] px-2 text-[11.5px]"
                      >
                        Diff
                      </button>
                      <button
                        type="button"
                        onClick={() => onFocusTerminal(worktree.id, session?.id ?? null)}
                        className="keel-btn-ghost h-[26px] px-2 text-[11.5px]"
                      >
                        终端
                      </button>
                      {session && (
                        <button
                          type="button"
                          disabled={isBusy}
                          onClick={() => void handleToggleSuspend(item)}
                          className="keel-btn-ghost h-[26px] px-2 text-[11.5px]"
                        >
                          {isSuspended ? '唤醒' : '休眠'}
                        </button>
                      )}
                    </div>
                  </div>
                );
              })}
            </div>
          </div>
        ) : (
          <div className="grid min-h-0 flex-1 grid-cols-1 gap-3.5 lg:grid-cols-2 xl:grid-cols-4">
            {KANBAN_COLUMNS.map((col) => {
              const items = filteredWorktrees.filter((item) => {
                const st: AgentState = item.session?.state ?? 'idle';
                return col.states.includes(st);
              });

              return (
                <div
                  key={col.id}
                  className="keel-panel flex min-h-[300px] flex-col"
                >
                  {/* 极简列标题 */}
                  <div className="flex items-center justify-between border-b border-white/[0.055] px-3.5 py-2.5">
                    <div className="flex items-center gap-2">
                      <span className={`h-2 w-2 rounded-full ${col.dotClass}`} />
                      <span className="text-[12.5px] font-semibold text-[#dce4f0]">
                        {col.title}
                      </span>
                    </div>
                    <span className="font-mono text-[11px] text-[#5b6578]">
                      {items.length}
                    </span>
                  </div>

                  {/* 清爽无杂音的 Worktree 卡片列表 */}
                  <div className="flex-1 space-y-2.5 overflow-y-auto p-2.5">
                    {items.length === 0 ? (
                      <div className="flex h-24 items-center justify-center rounded-md border border-dashed border-white/[0.06] text-[11.5px] text-[#525d70]">
                        暂无 Worktree
                      </div>
                    ) : (
                      items.map((item) => {
                        const { worktree, session, metrics } = item;
                        const repo = repoMap.get(worktree.repo_id);
                        const state = session?.state ?? 'idle';
                        const stateMeta = getAgentStateMeta(state);
                        const kindMeta = session
                          ? getAgentKindMeta(session.agent_kind)
                          : null;
                        const totalRss =
                          metrics?.total_rss_bytes ?? session?.last_rss_bytes ?? 0;
                        const agentRss = metrics?.agent_rss_bytes ?? totalRss;
                        const mcpRss = metrics?.mcp_rss_bytes ?? 0;
                        const devRss = metrics?.dev_server_rss_bytes ?? 0;
                        const safeRss = Math.max(totalRss, 1);
                        const isSuspended = state === 'suspended';
                        const isBusy = session ? busySessionId === session.id : false;
                        const isSyncing = busySyncWtId === worktree.id;
                        const showProcs = Boolean(expandedProcessWt[worktree.id]);
                        const procCount = metrics?.processes.length ?? 0;
                        const dirtyCount = item.dirty_files_count ?? 0;
                        const openAnnCount = item.open_annotations_count ?? 0;
                        const queuedCount = item.queued_prompts_count ?? 0;
                        const queueOpen = session
                          ? Boolean(expandedQueueSession[session.id])
                          : false;
                        const queueItems = session
                          ? (queueItemsBySession[session.id] ?? [])
                          : [];
                        const queueDraft = session
                          ? (queueDraftBySession[session.id] ?? '')
                          : '';
                        const isQueueBusy = session
                          ? busyQueueSessionId === session.id
                          : false;

                        return (
                          <article
                            key={worktree.id}
                            className={`group keel-surface p-3.5 transition hover:border-white/[0.14] ${
                              state === 'waiting_permission'
                                ? 'border-amber-400/30'
                                : isSuspended
                                  ? 'opacity-75 hover:opacity-100'
                                  : ''
                            }`}
                          >
                            {/* 第 1 行：状态点 + 标题 + 费用（纯文字排布，零多余小胶囊） */}
                            <div className="flex items-center justify-between gap-2">
                              <div className="flex min-w-0 items-center gap-2">
                                <span className="relative flex h-2 w-2 shrink-0">
                                  {stateMeta.pulse && (
                                    <span
                                      className={`keel-pulse-ring absolute inline-flex h-full w-full rounded-full ${stateMeta.dotClass}`}
                                    />
                                  )}
                                  <span
                                    className={`relative inline-flex h-2 w-2 rounded-full ${stateMeta.dotClass}`}
                                  />
                                </span>
                                <h3 className="truncate text-[13px] font-semibold text-[#f1f5f9]">
                                  {worktree.name}
                                </h3>
                              </div>

                              {item.cost && item.cost.estimated_cost_usd > 0 ? (
                                <span className="shrink-0 font-mono text-[11px] text-[#8f9bb0]">
                                  {formatUsd(item.cost.estimated_cost_usd)}
                                </span>
                              ) : (
                                <span className={`shrink-0 text-[11px] ${stateMeta.textClass}`}>
                                  {stateMeta.label}
                                </span>
                              )}
                            </div>

                            {/* 第 2 行：一行极简纯文本副标题（仓库 · Agent · 端口，零灰色方块盒） */}
                            <div className="mt-1.5 truncate font-mono text-[11px] text-[#6d788b]">
                              {[
                                repo?.name,
                                kindMeta?.shortLabel,
                                `:${worktree.allocated_port}`,
                              ]
                                .filter(Boolean)
                                .join(' · ')}
                            </div>

                            {/* 第 3 行：精简内存与变更摘要（点击可展开进程树 / 跳转 Diff / 打开队列） */}
                            <div className="mt-3.5">
                              <div className="flex items-center justify-between gap-2 text-[11px]">
                                <button
                                  type="button"
                                  disabled={procCount === 0}
                                  onClick={() =>
                                    setExpandedProcessWt((prev) => ({
                                      ...prev,
                                      [worktree.id]: !prev[worktree.id],
                                    }))
                                  }
                                  className="inline-flex items-center gap-1 font-mono text-[#b8c4d6] transition hover:text-white disabled:cursor-default"
                                >
                                  <span>{formatBytes(totalRss)}</span>
                                  {procCount > 0 && (
                                    <span className="text-[#5b6578]">
                                      ({procCount} 进程)
                                    </span>
                                  )}
                                </button>

                                <div className="flex items-center gap-2 font-mono text-[10.5px] text-[#6d788b]">
                                  {dirtyCount > 0 && (
                                    <button
                                      type="button"
                                      onClick={() => onOpenDiff(worktree.id)}
                                      className="text-[#9aa5b6] transition hover:text-sky-300"
                                    >
                                      {dirtyCount} 处改动
                                    </button>
                                  )}
                                  {openAnnCount > 0 && (
                                    <button
                                      type="button"
                                      onClick={() => onOpenDiff(worktree.id)}
                                      className="text-rose-300/90 transition hover:text-rose-200"
                                    >
                                      {openAnnCount} 批注
                                    </button>
                                  )}
                                  {dirtyCount === 0 && openAnnCount === 0 && session && (
                                    <span>{formatRelativeTime(session.updated_at)}</span>
                                  )}
                                </div>
                              </div>

                              <div className="mt-1.5 flex h-[3px] w-full overflow-hidden rounded-full bg-white/[0.06]">
                                <div
                                  style={{ width: `${(agentRss / safeRss) * 100}%` }}
                                  className="bg-sky-400/85"
                                />
                                <div
                                  style={{ width: `${(mcpRss / safeRss) * 100}%` }}
                                  className="bg-amber-400/80"
                                />
                                <div
                                  style={{ width: `${(devRss / safeRss) * 100}%` }}
                                  className="bg-emerald-400/75"
                                />
                              </div>

                              {showProcs && metrics && metrics.processes.length > 0 && (
                                <div className="mt-2 space-y-1 rounded-md bg-[#0c0f15] p-2">
                                  {metrics.processes.map((proc) => (
                                    <div
                                      key={proc.pid}
                                      className="flex items-center justify-between gap-2 font-mono text-[10.5px]"
                                    >
                                      <span className="truncate text-[#8f9bb0]">
                                        {proc.name}
                                      </span>
                                      <span className="shrink-0 text-[#cbd5e1]">
                                        {formatBytes(proc.rss_bytes)}
                                      </span>
                                    </div>
                                  ))}
                                </div>
                              )}
                            </div>

                            {state === 'error' && (
                              <div className="mt-2.5 flex items-center gap-1.5 text-[11px] text-rose-300">
                                <AlertTriangle className="h-3.5 w-3.5 shrink-0" />
                                <span>进程异常退出，请查看终端</span>
                              </div>
                            )}

                            {/* Steering Queue 迷你队列抽屉 */}
                            {session && queueOpen && (
                              <div className="mt-3 rounded-md border border-white/[0.08] bg-[#0c0f15] p-2.5">
                                <div className="flex items-center justify-between text-[11px] text-[#9aa5b6]">
                                  <span>排队指令 ({queueItems.length})</span>
                                  {queueItems.length > 0 && (
                                    <button
                                      type="button"
                                      disabled={isQueueBusy}
                                      onClick={() => void handleClearQueue(session.id)}
                                      className="text-[10.5px] text-[#6d788b] hover:text-rose-300"
                                    >
                                      清空
                                    </button>
                                  )}
                                </div>

                                <form
                                  onSubmit={(e) => {
                                    e.preventDefault();
                                    void handleEnqueuePrompt(session.id);
                                  }}
                                  className="mt-2 flex items-center gap-1.5"
                                >
                                  <input
                                    type="text"
                                    value={queueDraft}
                                    onChange={(e) =>
                                      setQueueDraftBySession((prev) => ({
                                        ...prev,
                                        [session.id]: e.target.value,
                                      }))
                                    }
                                    placeholder="输入下一条排队指令..."
                                    className="keel-input h-[26px] min-w-0 flex-1 text-[11px]"
                                  />
                                  <button
                                    type="submit"
                                    disabled={isQueueBusy || !queueDraft.trim()}
                                    className="keel-btn-primary h-[26px] px-2 text-[11px]"
                                  >
                                    <Send className="h-3 w-3" />
                                  </button>
                                </form>

                                {queueItems.length > 0 && (
                                  <div className="mt-2 space-y-1">
                                    {queueItems.map((qItem, idx) => (
                                      <div
                                        key={qItem.id}
                                        className="flex items-start justify-between gap-2 rounded bg-[#141821] px-2 py-1.5 text-[11px]"
                                      >
                                        <span className="min-w-0 flex-1 break-words text-[#dce4f0]">
                                          {qItem.prompt_text}
                                        </span>
                                        <div className="flex shrink-0 items-center gap-0.5">
                                          <button
                                            type="button"
                                            disabled={isQueueBusy || idx === 0}
                                            onClick={() =>
                                              void handlePromoteQueueItem(session.id, qItem.id)
                                            }
                                            className="rounded p-0.5 text-[#6d788b] hover:text-sky-300 disabled:opacity-30"
                                          >
                                            <ArrowUp className="h-3 w-3" />
                                          </button>
                                          <button
                                            type="button"
                                            disabled={isQueueBusy}
                                            onClick={() =>
                                              void handleRemoveQueueItem(session.id, qItem.id)
                                            }
                                            className="rounded p-0.5 text-[#6d788b] hover:text-rose-300 disabled:opacity-30"
                                          >
                                            <Trash2 className="h-3 w-3" />
                                          </button>
                                        </div>
                                      </div>
                                    ))}
                                  </div>
                                )}
                              </div>
                            )}

                            {/* 第 4 行：统一极简操作栏 */}
                            <div className="mt-3 flex items-center justify-between border-t border-white/[0.055] pt-2.5">
                              <div className="flex items-center gap-1">
                                <button
                                  type="button"
                                  onClick={() => onOpenDiff(worktree.id)}
                                  className="keel-btn-ghost h-[26px] px-2 text-[11.5px] text-[#cbd5e1]"
                                >
                                  <GitCompare className="h-3 w-3" />
                                  Diff
                                </button>
                                <button
                                  type="button"
                                  onClick={() =>
                                    onFocusTerminal(worktree.id, session?.id ?? null)
                                  }
                                  className="keel-btn-ghost h-[26px] px-2 text-[11.5px] text-[#cbd5e1]"
                                >
                                  <Terminal className="h-3 w-3" />
                                  终端
                                </button>
                              </div>

                              <div className="flex items-center gap-0.5">
                                {session && (
                                  <button
                                    type="button"
                                    onClick={() => handleToggleQueueDrawer(session.id)}
                                    title="Steering Queue 排队指令"
                                    className={`keel-btn-ghost h-[26px] px-1.5 text-[11px] ${
                                      queuedCount > 0 ? 'text-sky-300' : ''
                                    }`}
                                  >
                                    <ListOrdered className="h-3 w-3" />
                                    {queuedCount > 0 && (
                                      <span className="font-mono">{queuedCount}</span>
                                    )}
                                  </button>
                                )}
                                <button
                                  type="button"
                                  disabled={isSyncing}
                                  onClick={() => void handleSyncBase(worktree.id)}
                                  title={`安全同步基准分支 ${worktree.base_ref}`}
                                  className="keel-btn-ghost h-[26px] w-[26px] p-0"
                                >
                                  <GitMerge
                                    className={`h-3 w-3 ${
                                      isSyncing ? 'animate-pulse text-sky-400' : ''
                                    }`}
                                  />
                                </button>
                                {session && (
                                  <button
                                    type="button"
                                    disabled={isBusy}
                                    onClick={() => handleToggleSuspend(item)}
                                    title={isSuspended ? '唤醒会话' : '软休眠释放内存'}
                                    className={`keel-btn-ghost h-[26px] w-[26px] p-0 ${
                                      isSuspended ? 'text-sky-300' : ''
                                    }`}
                                  >
                                    {isSuspended ? (
                                      <Play className="h-3 w-3" />
                                    ) : (
                                      <Pause className="h-3 w-3" />
                                    )}
                                  </button>
                                )}
                              </div>
                            </div>
                          </article>
                        );
                      })
                    )}
                  </div>
                </div>
              );
            })}
          </div>
        )}
      </div>
    </div>
  );
}
