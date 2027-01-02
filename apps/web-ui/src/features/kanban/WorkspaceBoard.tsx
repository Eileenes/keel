// 工作区主视图（对标 Orca / Linear 极简分组列表优先 + 可选精简看板，去除重复搜索与彩色进度条）
import { useCallback, useEffect, useMemo, useState } from 'react';
import {
  AlertTriangle,
  Archive,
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
  Plus,
  Radar,
  RefreshCw,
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
  onOpenCreateWorktree: (repoId?: string) => void;
  onRequestArchiveWorktree: (item: WorktreeListItem) => void;
}

interface StatusGroupDef {
  id: 'waiting' | 'working' | 'review' | 'suspended';
  title: string;
  dotClass: string;
  states: AgentState[];
}

const STATUS_GROUPS: StatusGroupDef[] = [
  { id: 'waiting', title: '等待审批', dotClass: 'bg-amber-400', states: ['waiting_permission'] },
  { id: 'working', title: '进行中', dotClass: 'bg-emerald-400', states: ['working', 'starting'] },
  { id: 'review', title: '待审阅', dotClass: 'bg-zinc-400', states: ['done', 'idle', 'error'] },
  { id: 'suspended', title: '已休眠', dotClass: 'bg-zinc-600', states: ['suspended'] },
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
  onOpenCreateWorktree,
  onRequestArchiveWorktree,
}: WorkspaceBoardProps) {
  // 默认采用 Linear / Orca 风格的极简分组列表视图，一目了然且无空洞大竖框
  const [viewMode, setViewMode] = useState<'list' | 'board'>('list');
  const [selectedRepoId, setSelectedRepoId] = useState<string>('all');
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
    return worktrees.filter((item) => {
      if (item.worktree.status !== 'active') return false;
      if (selectedRepoId !== 'all' && item.worktree.repo_id !== selectedRepoId) {
        return false;
      }
      return true;
    });
  }, [worktrees, selectedRepoId]);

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

  /** 渲染可按需展开的进程树或排队指令面板（列表与看板共用） */
  const renderExpandables = (item: WorktreeListItem) => {
    const { worktree, session, metrics } = item;
    const showProcs = Boolean(expandedProcessWt[worktree.id]);
    const queueOpen = session ? Boolean(expandedQueueSession[session.id]) : false;
    if (!showProcs && !queueOpen) return null;

    const queueItems = session ? (queueItemsBySession[session.id] ?? []) : [];
    const queueDraft = session ? (queueDraftBySession[session.id] ?? '') : '';
    const isQueueBusy = session ? busyQueueSessionId === session.id : false;

    return (
      <div className="mt-2.5 space-y-2 border-t border-white/[0.05] pt-2.5">
        {showProcs && metrics && metrics.processes.length > 0 && (
          <div className="space-y-1 rounded-md bg-[#0e0e11] px-3 py-2">
            {metrics.processes.map((proc) => (
              <div
                key={proc.pid}
                className="flex items-center justify-between gap-2 font-mono text-[11px]"
              >
                <span className="truncate text-zinc-400">{proc.name}</span>
                <span className="shrink-0 text-zinc-300">
                  {formatBytes(proc.rss_bytes)}
                </span>
              </div>
            ))}
          </div>
        )}

        {session && queueOpen && (
          <div className="rounded-md border border-white/[0.07] bg-[#0e0e11] p-2.5">
            <div className="flex items-center justify-between text-[11px] text-zinc-400">
              <span>排队指令 ({queueItems.length})</span>
              {queueItems.length > 0 && (
                <button
                  type="button"
                  disabled={isQueueBusy}
                  onClick={() => void handleClearQueue(session.id)}
                  className="text-[10.5px] text-zinc-500 hover:text-rose-300"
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
                    className="flex items-start justify-between gap-2 rounded bg-[#161619] px-2.5 py-1.5 text-[11px]"
                  >
                    <span className="min-w-0 flex-1 break-words text-zinc-200">
                      {qItem.prompt_text}
                    </span>
                    <div className="flex shrink-0 items-center gap-0.5">
                      <button
                        type="button"
                        disabled={isQueueBusy || idx === 0}
                        onClick={() =>
                          void handlePromoteQueueItem(session.id, qItem.id)
                        }
                        className="rounded p-0.5 text-zinc-500 hover:text-zinc-100 disabled:opacity-30"
                      >
                        <ArrowUp className="h-3 w-3" />
                      </button>
                      <button
                        type="button"
                        disabled={isQueueBusy}
                        onClick={() =>
                          void handleRemoveQueueItem(session.id, qItem.id)
                        }
                        className="rounded p-0.5 text-zinc-500 hover:text-rose-300 disabled:opacity-30"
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
      </div>
    );
  };

  return (
    <div className="flex h-full flex-col overflow-hidden bg-[#0d0d0f]">
      {/* 极简 38px 视图栏：去除重复搜索框，只留仓库切换、按需账单/冲突触发与列表看板切换 */}
      <div className="flex h-[38px] shrink-0 items-center justify-between gap-3 border-b border-white/[0.065] bg-[#121214] px-4">
        <div className="flex min-w-0 items-center gap-2.5">
          <select
            value={selectedRepoId}
            onChange={(e) => setSelectedRepoId(e.target.value)}
            className="keel-input h-7 w-auto pr-7 text-[11.5px] font-medium"
          >
            <option value="all" className="bg-[#161619]">
              全部仓库 ({repos.length})
            </option>
            {repos.map((repo) => (
              <option key={repo.id} value={repo.id} className="bg-[#161619]">
                {repo.name}
              </option>
            ))}
          </select>

          <span className="font-mono text-[11px] text-zinc-500">
            {filteredWorktrees.length} 个工作区
          </span>
        </div>

        <div className="flex shrink-0 items-center gap-1.5">
          {radarItems.length > 0 && (
            <button
              type="button"
              onClick={() => setConflictsOpen((v) => !v)}
              className={`keel-btn-ghost h-7 text-[11.5px] ${
                conflictsOpen ? 'bg-white/[0.07] text-rose-300' : 'text-rose-300/85'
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
            className={`keel-btn-ghost h-7 font-mono text-[11px] ${
              ledgerOpen ? 'bg-white/[0.07] text-zinc-100' : 'text-zinc-400'
            }`}
            title="展开/收起内存、重复 MCP 与 Token 费用账单"
          >
            <span>{formatBytes(totalRss)}</span>
            <span className="text-zinc-600">·</span>
            <span>{formatUsd(totalCostUsd)}</span>
            {dupMcpCount > 0 && (
              <>
                <span className="text-zinc-600">·</span>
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
              onClick={() => setViewMode('list')}
              className={`keel-seg-btn ${viewMode === 'list' ? 'keel-seg-btn-active' : ''}`}
            >
              <List className="h-3 w-3" />
              列表
            </button>
            <button
              type="button"
              onClick={() => setViewMode('board')}
              className={`keel-seg-btn ${viewMode === 'board' ? 'keel-seg-btn-active' : ''}`}
            >
              <LayoutGrid className="h-3 w-3" />
              看板
            </button>
          </div>

          <button
            type="button"
            onClick={onRefresh}
            disabled={loading}
            title="刷新工作区"
            className="keel-btn-ghost h-7 w-7 p-0"
          >
            <RefreshCw className={`h-3.5 w-3.5 ${loading ? 'animate-spin' : ''}`} />
          </button>

          <button
            type="button"
            onClick={() =>
              onOpenCreateWorktree(
                selectedRepoId === 'all' ? undefined : selectedRepoId,
              )
            }
            disabled={repos.length === 0}
            className="keel-btn-primary h-7 px-2.5 text-[11.5px]"
          >
            <Plus className="h-3.5 w-3.5" />
            新建 Worktree
          </button>
        </div>
      </div>

      {/* 主内容画布：留白舒展，无层层嵌套盒模型 */}
      <div className="min-h-0 flex-1 overflow-y-auto px-6 py-5">
        <div className="mx-auto flex max-w-6xl flex-col gap-5">
          {/* 按需展开的账单与冲突明细 */}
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
                        <code className="truncate font-mono font-medium text-zinc-100">
                          {conflict.file_path}
                        </code>
                        {repo && (
                          <span className="font-mono text-[11px] text-zinc-500">
                            {repo.name}
                          </span>
                        )}
                      </div>
                      <div className="mt-1 pl-3.5 font-mono text-[11px] text-zinc-500">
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

          {/* 人工确认权限条（仅待审批时出现，采用纯白底黑字最高优先级主按钮） */}
          {pendingPermissions.map((req) => {
            const wt = worktreeMap.get(req.worktree_id)?.worktree;
            const isBusy = busyPermissionId === req.request_id;
            return (
              <div
                key={req.request_id}
                className="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-white/[0.08] border-l-2 border-l-amber-400 bg-[#161619] px-4 py-2.5"
              >
                <div className="flex min-w-0 flex-1 flex-wrap items-center gap-x-2.5 gap-y-1 text-xs">
                  <ShieldAlert className="h-3.5 w-3.5 shrink-0 text-amber-400" />
                  <span className="font-medium text-zinc-100">
                    {wt?.name ?? req.worktree_id}
                  </span>
                  <span className="text-zinc-500">请求执行</span>
                  <code className="max-w-lg truncate font-mono text-[11.5px] text-zinc-200">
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

          {/* 模式一（默认）：Linear / Orca 极简分组列表视图 */}
          {viewMode === 'list' ? (
            <div className="space-y-5">
              {STATUS_GROUPS.map((group) => {
                const items = filteredWorktrees.filter((item) =>
                  group.states.includes(item.session?.state ?? 'idle'),
                );
                if (items.length === 0) return null;

                return (
                  <section key={group.id}>
                    <div className="mb-1.5 flex items-center gap-2 px-1">
                      <span className={`h-1.5 w-1.5 rounded-full ${group.dotClass}`} />
                      <h2 className="text-[11.5px] font-medium text-zinc-400">
                        {group.title}
                      </h2>
                      <span className="font-mono text-[11px] text-zinc-600">
                        {items.length}
                      </span>
                    </div>

                    <div className="divide-y divide-white/[0.055] overflow-hidden rounded-lg border border-white/[0.07] bg-[#121214]">
                      {items.map((item) => {
                        const { worktree, session, metrics } = item;
                        const repo = repoMap.get(worktree.repo_id);
                        const state = session?.state ?? 'idle';
                        const stateMeta = getAgentStateMeta(state);
                        const kindMeta = session
                          ? getAgentKindMeta(session.agent_kind)
                          : null;
                        const rss =
                          metrics?.total_rss_bytes ?? session?.last_rss_bytes ?? 0;
                        const procCount = metrics?.processes.length ?? 0;
                        const dirtyCount = item.dirty_files_count ?? 0;
                        const openAnnCount = item.open_annotations_count ?? 0;
                        const queuedCount = item.queued_prompts_count ?? 0;
                        const isSuspended = state === 'suspended';
                        const isBusy = session ? busySessionId === session.id : false;
                        const isSyncing = busySyncWtId === worktree.id;

                        return (
                          <div
                            key={worktree.id}
                            className={`group px-4 py-2.5 transition hover:bg-white/[0.025] ${
                              isSuspended ? 'opacity-70 hover:opacity-100' : ''
                            }`}
                          >
                            <div className="flex items-center justify-between gap-4">
                              {/* 左侧：状态点 + 分支名 + 极简元信息 */}
                              <div className="flex min-w-0 flex-1 items-center gap-3">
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

                                <button
                                  type="button"
                                  onClick={() => onOpenDiff(worktree.id)}
                                  className="truncate text-left text-[13px] font-medium text-zinc-100 transition hover:text-white"
                                >
                                  {worktree.name}
                                </button>

                                <span className="hidden truncate font-mono text-[11px] text-zinc-500 sm:inline">
                                  {[
                                    repo?.name,
                                    kindMeta?.shortLabel,
                                    `:${worktree.allocated_port}`,
                                  ]
                                    .filter(Boolean)
                                    .join(' · ')}
                                </span>

                                {state === 'error' && (
                                  <span className="inline-flex items-center gap-1 text-[11px] text-rose-400">
                                    <AlertTriangle className="h-3 w-3" />
                                    异常退出
                                  </span>
                                )}
                              </div>

                              {/* 中右：变动 / 内存 / 费用 / 紧凑操作 */}
                              <div className="flex shrink-0 items-center gap-4 text-[11.5px]">
                                <div className="hidden items-center gap-2.5 font-mono text-[11px] md:flex">
                                  {dirtyCount > 0 && (
                                    <button
                                      type="button"
                                      onClick={() => onOpenDiff(worktree.id)}
                                      className="text-zinc-400 transition hover:text-zinc-100"
                                    >
                                      {dirtyCount} 改动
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
                                </div>

                                <button
                                  type="button"
                                  disabled={procCount === 0}
                                  onClick={() =>
                                    setExpandedProcessWt((prev) => ({
                                      ...prev,
                                      [worktree.id]: !prev[worktree.id],
                                    }))
                                  }
                                  title="点击展开子进程内存"
                                  className="w-[70px] text-right font-mono text-[11.5px] text-zinc-400 transition hover:text-zinc-100 disabled:cursor-default"
                                >
                                  {formatBytes(rss)}
                                </button>

                                <span className="w-[68px] whitespace-nowrap text-right font-mono text-[11.5px] text-zinc-500">
                                  {item.cost && item.cost.estimated_cost_usd > 0
                                    ? formatUsd(item.cost.estimated_cost_usd)
                                    : session
                                      ? formatRelativeTime(session.updated_at)
                                      : '—'}
                                </span>

                                <div className="flex items-center gap-0.5">
                                  <button
                                    type="button"
                                    onClick={() => onOpenDiff(worktree.id)}
                                    className="keel-btn-ghost h-7 px-2 text-[11.5px]"
                                  >
                                    Diff
                                  </button>
                                  <button
                                    type="button"
                                    onClick={() =>
                                      onFocusTerminal(worktree.id, session?.id ?? null)
                                    }
                                    className="keel-btn-ghost h-7 px-2 text-[11.5px]"
                                  >
                                    终端
                                  </button>
                                  {session && (
                                    <button
                                      type="button"
                                      onClick={() => handleToggleQueueDrawer(session.id)}
                                      title="Steering Queue 排队指令"
                                      className={`keel-btn-ghost h-7 px-1.5 text-[11px] ${
                                        queuedCount > 0 ? 'text-zinc-200' : ''
                                      }`}
                                    >
                                      <ListOrdered className="h-3.5 w-3.5" />
                                      {queuedCount > 0 && (
                                        <span className="font-mono">{queuedCount}</span>
                                      )}
                                    </button>
                                  )}
                                  <button
                                    type="button"
                                    disabled={isSyncing}
                                    onClick={() => void handleSyncBase(worktree.id)}
                                    title={`同步基准分支 ${worktree.base_ref}`}
                                    className="keel-btn-ghost h-7 w-7 p-0"
                                  >
                                    <GitMerge
                                      className={`h-3.5 w-3.5 ${
                                        isSyncing ? 'animate-pulse text-zinc-100' : ''
                                      }`}
                                    />
                                  </button>
                                  {session && (
                                    <button
                                      type="button"
                                      disabled={isBusy}
                                      onClick={() => void handleToggleSuspend(item)}
                                      title={isSuspended ? '唤醒会话' : '软休眠释放内存'}
                                      className="keel-btn-ghost h-7 w-7 p-0"
                                    >
                                      {isSuspended ? (
                                        <Play className="h-3.5 w-3.5" />
                                      ) : (
                                        <Pause className="h-3.5 w-3.5" />
                                      )}
                                    </button>
                                  )}
                                  <button
                                    type="button"
                                    onClick={() => onRequestArchiveWorktree(item)}
                                    title="归档并清理 PGID 进程树"
                                    className="keel-btn-ghost h-7 w-7 p-0 hover:text-rose-300"
                                  >
                                    <Archive className="h-3.5 w-3.5" />
                                  </button>
                                </div>
                              </div>
                            </div>

                            {renderExpandables(item)}
                          </div>
                        );
                      })}
                    </div>
                  </section>
                );
              })}

              {filteredWorktrees.length === 0 && (
                <div className="rounded-lg border border-dashed border-white/[0.08] py-16 text-center text-xs text-zinc-500">
                  当前筛选条件下暂无活跃 Worktree
                </div>
              )}
            </div>
          ) : (
            /* 模式二：极简去噪四列看板（无彩色进度条、无堆叠标签） */
            <div className="grid grid-cols-1 gap-3.5 lg:grid-cols-2 xl:grid-cols-4">
              {STATUS_GROUPS.map((col) => {
                const items = filteredWorktrees.filter((item) =>
                  col.states.includes(item.session?.state ?? 'idle'),
                );
                return (
                  <div key={col.id} className="flex flex-col gap-2">
                    <div className="flex items-center justify-between px-1 py-1">
                      <div className="flex items-center gap-2">
                        <span className={`h-1.5 w-1.5 rounded-full ${col.dotClass}`} />
                        <span className="text-[12px] font-medium text-zinc-300">
                          {col.title}
                        </span>
                      </div>
                      <span className="font-mono text-[11px] text-zinc-600">
                        {items.length}
                      </span>
                    </div>

                    <div className="space-y-2">
                      {items.length === 0 ? (
                        <div className="rounded-lg border border-dashed border-white/[0.06] py-8 text-center text-[11.5px] text-zinc-600">
                          空
                        </div>
                      ) : (
                        items.map((item) => {
                          const { worktree, session, metrics } = item;
                          const repo = repoMap.get(worktree.repo_id);
                          const state = session?.state ?? 'idle';
                          const kindMeta = session
                            ? getAgentKindMeta(session.agent_kind)
                            : null;
                          const rss =
                            metrics?.total_rss_bytes ?? session?.last_rss_bytes ?? 0;
                          const isSuspended = state === 'suspended';
                          const isBusy = session ? busySessionId === session.id : false;

                          return (
                            <article
                              key={worktree.id}
                              className={`keel-surface p-3.5 transition hover:border-white/[0.15] ${
                                isSuspended ? 'opacity-70 hover:opacity-100' : ''
                              }`}
                            >
                              <div className="flex items-center justify-between gap-2">
                                <h3 className="truncate text-[13px] font-medium text-zinc-100">
                                  {worktree.name}
                                </h3>
                                <span className="shrink-0 font-mono text-[11px] text-zinc-500">
                                  {item.cost && item.cost.estimated_cost_usd > 0
                                    ? formatUsd(item.cost.estimated_cost_usd)
                                    : formatBytes(rss)}
                                </span>
                              </div>

                              <div className="mt-1 truncate font-mono text-[11px] text-zinc-500">
                                {[repo?.name, kindMeta?.shortLabel, formatBytes(rss)]
                                  .filter(Boolean)
                                  .join(' · ')}
                              </div>

                              {renderExpandables(item)}

                              <div className="mt-3 flex items-center justify-between border-t border-white/[0.055] pt-2">
                                <div className="flex items-center gap-1">
                                  <button
                                    type="button"
                                    onClick={() => onOpenDiff(worktree.id)}
                                    className="keel-btn-ghost h-6 px-2 text-[11px]"
                                  >
                                    <GitCompare className="h-3 w-3" />
                                    Diff
                                  </button>
                                  <button
                                    type="button"
                                    onClick={() =>
                                      onFocusTerminal(worktree.id, session?.id ?? null)
                                    }
                                    className="keel-btn-ghost h-6 px-2 text-[11px]"
                                  >
                                    <Terminal className="h-3 w-3" />
                                    终端
                                  </button>
                                </div>

                                {session && (
                                  <button
                                    type="button"
                                    disabled={isBusy}
                                    onClick={() => void handleToggleSuspend(item)}
                                    className="keel-btn-ghost h-6 w-6 p-0"
                                    title={isSuspended ? '唤醒' : '休眠'}
                                  >
                                    {isSuspended ? (
                                      <Play className="h-3 w-3" />
                                    ) : (
                                      <Pause className="h-3 w-3" />
                                    )}
                                  </button>
                                )}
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
    </div>
  );
}
