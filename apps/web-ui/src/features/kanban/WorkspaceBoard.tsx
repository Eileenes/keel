// 工作区看板视图：全局内存账单 + 权限审批高优横幅 + 四列 Agent Worktree 状态看板 + Steering Queue 迷你队列抽屉
import { useCallback, useEffect, useMemo, useState } from 'react';
import {
  AlertTriangle,
  ArrowUp,
  Check,
  ChevronDown,
  ChevronRight,
  FileCode2,
  FolderGit2,
  GitBranch,
  GitCompare,
  GitMerge,
  ListOrdered,
  MessageSquare,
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
  Zap,
} from 'lucide-react';
import { keelBridge } from '../../lib/bridge';
import {
  formatBytes,
  formatRelativeTime,
  formatTokens,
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
  subtitle: string;
  accentClass: string;
  states: AgentState[];
}

const KANBAN_COLUMNS: KanbanColumnDef[] = [
  {
    id: 'working',
    title: '进行中',
    subtitle: 'Working / Starting',
    accentClass: 'border-emerald-500/40 text-emerald-300',
    states: ['working', 'starting'],
  },
  {
    id: 'waiting',
    title: '等待审批',
    subtitle: 'WaitingPermission',
    accentClass: 'border-amber-500/40 text-amber-300',
    states: ['waiting_permission'],
  },
  {
    id: 'review',
    title: '待审阅',
    subtitle: 'Done / Idle',
    accentClass: 'border-zinc-600/60 text-zinc-200',
    states: ['done', 'idle', 'error'],
  },
  {
    id: 'suspended',
    title: '已休眠',
    subtitle: 'Suspended',
    accentClass: 'border-sky-500/40 text-sky-300',
    states: ['suspended'],
  },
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
  const [selectedRepoId, setSelectedRepoId] = useState<string>('all');
  const [searchText, setSearchText] = useState('');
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

  // 收到服务端 event.queue_updated 时刷新已展开卡片的队列明细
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
    if (nextOpen) {
      void loadSessionQueue(sessionId);
    }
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
        detail: res.dispatched_immediately
          ? text
          : `当前待发送队列共 ${res.pending_count} 条`,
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

  const repoMap = useMemo(
    () => new Map(repos.map((r) => [r.id, r])),
    [repos],
  );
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

  // 根据仓库筛选器聚合当前视图的跨 Worktree 冲突雷达明细
  const radarSummary = useMemo(() => {
    const relevant =
      selectedRepoId === 'all'
        ? conflictReports
        : conflictReports.filter((r) => r.repo_id === selectedRepoId);
    const scannedWorktrees = relevant.reduce((sum, r) => sum + r.scanned_worktrees, 0);
    const items: Array<{ repoId: string; conflict: WorktreeFileConflict }> = [];
    for (const report of relevant) {
      for (const conflict of report.conflicts) {
        items.push({ repoId: report.repo_id, conflict });
      }
    }
    return { scannedWorktrees, items };
  }, [conflictReports, selectedRepoId]);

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
    <div className="flex h-full flex-col gap-4 overflow-y-auto px-5 py-4">
      {/* 高优权限审批横幅：收到 event.permission_requested 或等待审批时置顶显示 */}
      {pendingPermissions.length > 0 && (
        <div className="space-y-2">
          {pendingPermissions.map((req) => {
            const wt = worktreeMap.get(req.worktree_id)?.worktree;
            const isBusy = busyPermissionId === req.request_id;
            return (
              <div
                key={req.request_id}
                className="rounded-xl border border-amber-500/45 bg-amber-950/35 px-4 py-3 shadow-lg shadow-amber-950/20"
              >
                <div className="flex flex-wrap items-start justify-between gap-4">
                  <div className="min-w-0 flex-1 space-y-1.5">
                    <div className="flex flex-wrap items-center gap-2">
                      <span className="inline-flex items-center gap-1.5 rounded-md border border-amber-500/40 bg-amber-500/15 px-2 py-0.5 text-[11px] font-semibold text-amber-200">
                        <ShieldAlert className="h-3.5 w-3.5 text-amber-400" />
                        高优权限审批请求
                      </span>
                      <span className="font-mono text-xs text-amber-100">
                        工具: {req.tool_name}
                      </span>
                      {wt && (
                        <span className="rounded bg-zinc-900/90 px-2 py-0.5 font-mono text-[11px] text-zinc-300">
                          Worktree: {wt.name}
                        </span>
                      )}
                      <span className="text-[11px] text-zinc-400">
                        {formatRelativeTime(req.created_at)}
                      </span>
                    </div>
                    <p className="text-xs text-zinc-200">{req.description}</p>
                    {req.command_preview && (
                      <pre className="overflow-x-auto rounded-lg border border-zinc-800 bg-zinc-950/90 px-3 py-2 font-mono text-[11px] text-amber-200">
                        $ {req.command_preview}
                      </pre>
                    )}
                  </div>

                  <div className="flex shrink-0 items-center gap-2">
                    <button
                      type="button"
                      disabled={isBusy}
                      onClick={() => handlePermissionDecision(req.request_id, 'allow_once')}
                      className="inline-flex items-center gap-1.5 rounded-lg border border-emerald-500/40 bg-emerald-500/15 px-3 py-1.5 text-xs font-medium text-emerald-200 transition hover:bg-emerald-500/25 disabled:opacity-50"
                    >
                      <Check className="h-3.5 w-3.5" />
                      允许一次
                    </button>
                    <button
                      type="button"
                      disabled={isBusy}
                      onClick={() => handlePermissionDecision(req.request_id, 'allow_always')}
                      className="inline-flex items-center gap-1.5 rounded-lg border border-sky-500/40 bg-sky-500/15 px-3 py-1.5 text-xs font-medium text-sky-200 transition hover:bg-sky-500/25 disabled:opacity-50"
                    >
                      <Check className="h-3.5 w-3.5" />
                      始终允许
                    </button>
                    <button
                      type="button"
                      disabled={isBusy}
                      onClick={() => handlePermissionDecision(req.request_id, 'deny')}
                      className="inline-flex items-center gap-1.5 rounded-lg border border-rose-500/40 bg-rose-500/15 px-3 py-1.5 text-xs font-medium text-rose-200 transition hover:bg-rose-500/25 disabled:opacity-50"
                    >
                      <X className="h-3.5 w-3.5" />
                      拒绝
                    </button>
                  </div>
                </div>
              </div>
            );
          })}
        </div>
      )}

      {/* 全局真实内存 × Token 成本双维度账单横幅 */}
      <McpMemoryLedger
        summary={memorySummary}
        costSummary={costSummary}
        worktrees={worktrees}
      />

      {/* 跨 Worktree 冲突雷达预警卡片 */}
      <section
        className={`rounded-xl border backdrop-blur-sm ${
          radarSummary.items.length > 0
            ? 'border-rose-500/35 bg-rose-950/20'
            : 'border-zinc-800/80 bg-zinc-900/50'
        }`}
      >
        <div className="flex flex-wrap items-center justify-between gap-3 px-4 py-2.5">
          <div className="flex items-center gap-2.5">
            <div
              className={`flex h-7 w-7 items-center justify-center rounded-lg border ${
                radarSummary.items.length > 0
                  ? 'border-rose-500/40 bg-rose-500/15 text-rose-300'
                  : 'border-zinc-700/70 bg-zinc-800/80 text-emerald-400'
              }`}
            >
              <Radar className="h-3.5 w-3.5" />
            </div>
            <div>
              <div className="flex flex-wrap items-center gap-2">
                <h2 className="text-xs font-semibold tracking-wide text-zinc-100">
                  跨 Worktree 冲突雷达
                </h2>
                <span className="rounded border border-zinc-700/80 bg-zinc-800/80 px-1.5 py-0.5 font-mono text-[10px] text-zinc-300">
                  已扫描 {radarSummary.scannedWorktrees} 个活跃 Worktree
                </span>
                {radarSummary.items.length > 0 ? (
                  <span className="inline-flex items-center gap-1 rounded border border-rose-500/40 bg-rose-500/15 px-1.5 py-0.5 font-mono text-[10px] font-semibold text-rose-200">
                    <Zap className="h-3 w-3 text-rose-400" />
                    {radarSummary.items.length} 个文件撞车
                  </span>
                ) : (
                  <span className="rounded border border-emerald-500/25 bg-emerald-500/10 px-1.5 py-0.5 text-[10px] text-emerald-300">
                    无跨分支同文件撞车
                  </span>
                )}
              </div>
            </div>
          </div>
        </div>

        {radarSummary.items.length > 0 && (
          <div className="space-y-2 border-t border-rose-500/20 bg-zinc-950/45 px-4 py-2.5">
            {radarSummary.items.map(({ repoId, conflict }) => {
              const repo = repoMap.get(repoId);
              const firstWtId = conflict.worktree_ids[0];
              return (
                <div
                  key={`${repoId}:${conflict.file_path}`}
                  className="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-zinc-800/90 bg-zinc-900/75 px-3 py-2"
                >
                  <div className="min-w-0 flex-1 space-y-1">
                    <div className="flex flex-wrap items-center gap-2">
                      {repo && (
                        <span className="rounded border border-zinc-800 bg-zinc-950 px-1.5 py-0.5 text-[10px] text-zinc-400">
                          {repo.name}
                        </span>
                      )}
                      <code className="truncate font-mono text-xs font-medium text-rose-100">
                        {conflict.file_path}
                      </code>
                    </div>
                    <div className="flex flex-wrap items-center gap-1.5">
                      {conflict.worktree_ids.map((wtId, idx) => {
                        const branch = conflict.branches[idx] ?? wtId;
                        return (
                          <button
                            key={wtId}
                            type="button"
                            onClick={() => onOpenDiff(wtId)}
                            title={`点击打开分支 ${branch} 的 Diff 审阅`}
                            className="inline-flex items-center gap-1 rounded border border-amber-500/35 bg-amber-500/10 px-2 py-0.5 font-mono text-[10px] text-amber-200 transition hover:border-amber-400/60 hover:bg-amber-500/20"
                          >
                            <GitBranch className="h-2.5 w-2.5" />
                            {branch}
                          </button>
                        );
                      })}
                    </div>
                  </div>
                  {firstWtId && (
                    <button
                      type="button"
                      onClick={() => onOpenDiff(firstWtId)}
                      className="inline-flex shrink-0 items-center gap-1.5 rounded-lg border border-rose-500/35 bg-rose-500/15 px-2.5 py-1 text-[11px] font-medium text-rose-100 transition hover:border-rose-400/60 hover:bg-rose-500/25"
                    >
                      <GitCompare className="h-3 w-3 text-rose-300" />
                      点开 Diff
                    </button>
                  )}
                </div>
              );
            })}
          </div>
        )}
      </section>

      {/* 筛选与工具栏 */}
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="flex flex-wrap items-center gap-2">
          <div className="inline-flex items-center gap-1.5 rounded-lg border border-zinc-800 bg-zinc-900/70 px-2.5 py-1.5 text-xs text-zinc-400">
            <FolderGit2 className="h-3.5 w-3.5 text-zinc-400" />
            <span>仓库</span>
            <select
              value={selectedRepoId}
              onChange={(e) => setSelectedRepoId(e.target.value)}
              className="bg-transparent font-medium text-zinc-100 outline-none"
            >
              <option value="all" className="bg-zinc-900">
                全部仓库 ({repos.length})
              </option>
              {repos.map((repo) => (
                <option key={repo.id} value={repo.id} className="bg-zinc-900">
                  {repo.name}
                </option>
              ))}
            </select>
          </div>

          <div className="relative">
            <Search className="pointer-events-none absolute top-1/2 left-2.5 h-3.5 w-3.5 -translate-y-1/2 text-zinc-500" />
            <input
              type="text"
              value={searchText}
              onChange={(e) => setSearchText(e.target.value)}
              placeholder="过滤 Worktree / 分支 / Agent..."
              className="w-64 rounded-lg border border-zinc-800 bg-zinc-900/70 py-1.5 pr-3 pl-8 text-xs text-zinc-100 placeholder-zinc-500 outline-none transition focus:border-zinc-600"
            />
          </div>
        </div>

        <button
          type="button"
          onClick={onRefresh}
          disabled={loading}
          className="inline-flex items-center gap-1.5 rounded-lg border border-zinc-800 bg-zinc-900/80 px-3 py-1.5 text-xs text-zinc-300 transition hover:border-zinc-700 hover:bg-zinc-800 hover:text-zinc-100 disabled:opacity-50"
        >
          <RefreshCw className={`h-3.5 w-3.5 ${loading ? 'animate-spin' : ''}`} />
          刷新状态
        </button>
      </div>

      {/* 四列看板 */}
      <div className="grid min-h-0 flex-1 grid-cols-1 gap-4 lg:grid-cols-2 xl:grid-cols-4">
        {KANBAN_COLUMNS.map((col) => {
          const items = filteredWorktrees.filter((item) => {
            const st: AgentState = item.session?.state ?? 'idle';
            return col.states.includes(st);
          });

          return (
            <div
              key={col.id}
              className="flex min-h-[260px] flex-col rounded-xl border border-zinc-800/80 bg-zinc-900/35"
            >
              {/* 列标题 */}
              <div className="flex items-center justify-between border-b border-zinc-800/80 px-3.5 py-2.5">
                <div className="flex items-center gap-2">
                  <span
                    className={`border-l-2 pl-2 text-xs font-semibold ${col.accentClass}`}
                  >
                    {col.title}
                  </span>
                  <span className="font-mono text-[10px] text-zinc-500">
                    {col.subtitle}
                  </span>
                </div>
                <span className="rounded-full bg-zinc-800/90 px-2 py-0.5 font-mono text-[11px] text-zinc-300">
                  {items.length}
                </span>
              </div>

              {/* 卡片列表 */}
              <div className="flex-1 space-y-2.5 overflow-y-auto p-2.5">
                {items.length === 0 ? (
                  <div className="flex h-24 items-center justify-center rounded-lg border border-dashed border-zinc-800/80 text-[11px] text-zinc-600">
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
                    const dirtyFilesCount = item.dirty_files_count ?? 0;
                    const openAnnotationsCount = item.open_annotations_count ?? 0;
                    const queuedPromptsCount = item.queued_prompts_count ?? 0;
                    const queueOpen = session ? Boolean(expandedQueueSession[session.id]) : false;
                    const queueItems = session ? (queueItemsBySession[session.id] ?? []) : [];
                    const queueDraft = session ? (queueDraftBySession[session.id] ?? '') : '';
                    const isQueueBusy = session ? busyQueueSessionId === session.id : false;

                    return (
                      <article
                        key={worktree.id}
                        className={`group rounded-xl border p-3 transition ${
                          state === 'waiting_permission'
                            ? 'border-amber-500/40 bg-zinc-900/90'
                            : isSuspended
                              ? 'border-sky-500/20 bg-zinc-900/45 opacity-85 hover:opacity-100'
                              : 'border-zinc-800/90 bg-zinc-900/75 hover:border-zinc-700'
                        }`}
                      >
                        {/* 头部：状态呼吸灯 + 名称 + 仓库 */}
                        <div className="flex items-start justify-between gap-2">
                          <div className="min-w-0 flex-1">
                            <div className="flex items-center gap-2">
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
                              <h3 className="truncate text-xs font-semibold text-zinc-100">
                                {worktree.name}
                              </h3>
                            </div>
                            <div className="mt-1 flex items-center gap-1.5 font-mono text-[11px] text-zinc-400">
                              <GitBranch className="h-3 w-3 shrink-0 text-zinc-500" />
                              <span className="truncate">{worktree.branch}</span>
                            </div>
                          </div>

                          <span
                            className={`shrink-0 rounded border px-1.5 py-0.5 text-[10px] font-medium ${stateMeta.badgeClass}`}
                          >
                            {stateMeta.label}
                          </span>
                        </div>

                        {/* 元数据标签：仓库 / Agent / 隔离端口 */}
                        <div className="mt-2.5 flex flex-wrap items-center gap-1.5">
                          {repo && (
                            <span className="rounded border border-zinc-800 bg-zinc-950/70 px-1.5 py-0.5 text-[10px] text-zinc-400">
                              {repo.name}
                            </span>
                          )}
                          {kindMeta && session && (
                            <span
                              className={`rounded border px-1.5 py-0.5 text-[10px] font-medium ${kindMeta.badgeClass}`}
                            >
                              {kindMeta.label} · {session.transport_mode.toUpperCase()}
                            </span>
                          )}
                          <span
                            className="rounded border border-zinc-800 bg-zinc-950/80 px-1.5 py-0.5 font-mono text-[10px] text-zinc-300"
                            title="分配给该 Worktree 的隔离 WORKTREE_PORT"
                          >
                            :{worktree.allocated_port}
                          </span>
                          {/* 变更文件数与未解红笔批注数徽章，点击直接跳转对应分支 Diff 审阅视图 */}
                          {dirtyFilesCount > 0 && (
                            <button
                              type="button"
                              onClick={() => onOpenDiff(worktree.id)}
                              title={`${dirtyFilesCount} 个未提交变更文件，点击进入 Diff 审阅`}
                              className="inline-flex items-center gap-1 rounded border border-amber-500/35 bg-amber-500/12 px-1.5 py-0.5 font-mono text-[10px] font-medium text-amber-200 transition hover:border-amber-400/60 hover:bg-amber-500/20"
                            >
                              <FileCode2 className="h-2.5 w-2.5" />
                              ±{dirtyFilesCount}
                            </button>
                          )}
                          {openAnnotationsCount > 0 && (
                            <button
                              type="button"
                              onClick={() => onOpenDiff(worktree.id)}
                              title={`${openAnnotationsCount} 条待处理红笔批注，点击进入 Diff 审阅`}
                              className="inline-flex items-center gap-1 rounded border border-rose-500/35 bg-rose-500/12 px-1.5 py-0.5 font-mono text-[10px] font-medium text-rose-200 transition hover:border-rose-400/60 hover:bg-rose-500/20"
                            >
                              <MessageSquare className="h-2.5 w-2.5" />
                              {openAnnotationsCount}
                            </button>
                          )}
                          {session && (
                            <button
                              type="button"
                              onClick={() => handleToggleQueueDrawer(session.id)}
                              title="展开/收起 Steering Queue 排队指令抽屉"
                              className={`inline-flex items-center gap-1 rounded border px-1.5 py-0.5 font-mono text-[10px] font-medium transition ${
                                queuedPromptsCount > 0
                                  ? 'border-teal-500/45 bg-teal-500/15 text-teal-200 hover:bg-teal-500/25'
                                  : 'border-zinc-700/80 bg-zinc-900/80 text-zinc-400 hover:border-zinc-600 hover:text-zinc-200'
                              }`}
                            >
                              <ListOrdered className="h-2.5 w-2.5" />
                              {queuedPromptsCount > 0 ? `⏳${queuedPromptsCount}` : '队列'}
                            </button>
                          )}
                          {item.cost &&
                            (item.cost.estimated_cost_usd > 0 ||
                              item.cost.input_tokens > 0 ||
                              item.cost.output_tokens > 0) && (
                              <span
                                title={`In ${formatTokens(item.cost.input_tokens)} · Out ${formatTokens(item.cost.output_tokens)} · Cache ${formatTokens(item.cost.cache_read_tokens)}`}
                                className="rounded border border-emerald-500/30 bg-emerald-500/10 px-1.5 py-0.5 font-mono text-[10px] font-medium text-emerald-200"
                              >
                                {formatUsd(item.cost.estimated_cost_usd)}
                              </span>
                            )}
                        </div>

                        {/* 实时进程树 RSS 条 */}
                        <div className="mt-3 rounded-lg border border-zinc-800/80 bg-zinc-950/55 p-2">
                          <div className="flex items-center justify-between text-[11px]">
                            <span className="text-zinc-400">实时进程树 RSS</span>
                            <span className="font-mono font-semibold text-zinc-200">
                              {formatBytes(totalRss)}
                            </span>
                          </div>
                          <div className="mt-1.5 flex h-1.5 w-full overflow-hidden rounded-full bg-zinc-800">
                            <div
                              style={{ width: `${(agentRss / safeRss) * 100}%` }}
                              className="bg-emerald-500"
                              title={`Agent: ${formatBytes(agentRss)}`}
                            />
                            <div
                              style={{ width: `${(mcpRss / safeRss) * 100}%` }}
                              className="bg-amber-400"
                              title={`MCP: ${formatBytes(mcpRss)}`}
                            />
                            <div
                              style={{ width: `${(devRss / safeRss) * 100}%` }}
                              className="bg-sky-400"
                              title={`Dev Server: ${formatBytes(devRss)}`}
                            />
                          </div>
                          <div className="mt-1.5 flex items-center justify-between text-[10px] text-zinc-500">
                            <span>
                              {session
                                ? `更新于 ${formatRelativeTime(session.updated_at)}`
                                : '无活跃会话'}
                            </span>
                            {procCount > 0 && (
                              <button
                                type="button"
                                onClick={() =>
                                  setExpandedProcessWt((prev) => ({
                                    ...prev,
                                    [worktree.id]: !prev[worktree.id],
                                  }))
                                }
                                className="inline-flex items-center gap-0.5 text-zinc-400 hover:text-zinc-200"
                              >
                                {showProcs ? (
                                  <ChevronDown className="h-3 w-3" />
                                ) : (
                                  <ChevronRight className="h-3 w-3" />
                                )}
                                <span>{procCount} 进程</span>
                              </button>
                            )}
                          </div>

                          {showProcs && metrics && metrics.processes.length > 0 && (
                            <div className="mt-2 space-y-1 border-t border-zinc-800/80 pt-1.5">
                              {metrics.processes.map((proc) => (
                                <div
                                  key={proc.pid}
                                  className="flex items-center justify-between gap-2 font-mono text-[10px]"
                                >
                                  <span className="truncate text-zinc-400">
                                    <span className="text-zinc-500">[{proc.category}]</span>{' '}
                                    {proc.name}
                                  </span>
                                  <span className="shrink-0 text-zinc-300">
                                    {formatBytes(proc.rss_bytes)}
                                  </span>
                                </div>
                              ))}
                            </div>
                          )}
                        </div>

                        {state === 'error' && (
                          <div className="mt-2 flex items-center gap-1.5 rounded border border-rose-500/30 bg-rose-500/10 px-2 py-1 text-[11px] text-rose-300">
                            <AlertTriangle className="h-3.5 w-3.5 shrink-0" />
                            <span>进程异常退出，请检查终端日志</span>
                          </div>
                        )}

                        {/* 内联 Steering Queue 迷你队列抽屉 */}
                        {session && queueOpen && (
                          <div className="mt-2.5 rounded-lg border border-teal-500/30 bg-zinc-950/85 p-2.5">
                            <div className="flex items-center justify-between gap-2">
                              <span className="inline-flex items-center gap-1 text-[11px] font-semibold text-teal-200">
                                <ListOrdered className="h-3 w-3 text-teal-400" />
                                Steering Queue ({queueItems.length})
                              </span>
                              {queueItems.length > 0 && (
                                <button
                                  type="button"
                                  disabled={isQueueBusy}
                                  onClick={() => void handleClearQueue(session.id)}
                                  className="text-[10px] text-zinc-400 transition hover:text-rose-300 disabled:opacity-40"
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
                                placeholder="排队下一条指令..."
                                className="min-w-0 flex-1 rounded-md border border-zinc-800 bg-zinc-900 px-2 py-1 text-[11px] text-zinc-100 placeholder-zinc-500 outline-none focus:border-teal-500/50"
                              />
                              <button
                                type="submit"
                                disabled={isQueueBusy || !queueDraft.trim()}
                                title="运行中入队，空闲时立即发送"
                                className="inline-flex shrink-0 items-center gap-1 rounded-md border border-teal-500/40 bg-teal-500/15 px-2 py-1 text-[10px] font-medium text-teal-200 transition hover:bg-teal-500/25 disabled:opacity-40"
                              >
                                <Send className="h-2.5 w-2.5" />
                                排队
                              </button>
                            </form>

                            <div className="mt-2 space-y-1.5">
                              {queueItems.length === 0 ? (
                                <div className="rounded border border-dashed border-zinc-800 px-2 py-1.5 text-center text-[10px] text-zinc-500">
                                  暂无待发送排队指令
                                </div>
                              ) : (
                                queueItems.map((qItem, idx) => (
                                  <div
                                    key={qItem.id}
                                    className="flex items-start justify-between gap-2 rounded-md border border-zinc-800/90 bg-zinc-900/70 px-2 py-1.5"
                                  >
                                    <div className="min-w-0 flex-1 text-[11px] leading-snug text-zinc-200">
                                      <span className="mr-1.5 font-mono text-[10px] text-teal-400">
                                        #{idx + 1}
                                      </span>
                                      <span className="break-words">{qItem.prompt_text}</span>
                                    </div>
                                    <div className="flex shrink-0 items-center gap-1">
                                      <button
                                        type="button"
                                        disabled={isQueueBusy || idx === 0}
                                        onClick={() =>
                                          void handlePromoteQueueItem(session.id, qItem.id)
                                        }
                                        title="置顶为下一条优先执行"
                                        className="rounded p-1 text-zinc-400 transition hover:bg-zinc-800 hover:text-teal-300 disabled:opacity-30"
                                      >
                                        <ArrowUp className="h-3 w-3" />
                                      </button>
                                      <button
                                        type="button"
                                        disabled={isQueueBusy}
                                        onClick={() =>
                                          void handleRemoveQueueItem(session.id, qItem.id)
                                        }
                                        title="从队列删除"
                                        className="rounded p-1 text-zinc-400 transition hover:bg-zinc-800 hover:text-rose-300 disabled:opacity-30"
                                      >
                                        <Trash2 className="h-3 w-3" />
                                      </button>
                                    </div>
                                  </div>
                                ))
                              )}
                            </div>
                          </div>
                        )}

                        {/* 卡片操作区 */}
                        <div className="mt-3 flex flex-wrap items-center gap-1.5 border-t border-zinc-800/70 pt-2.5">
                          <button
                            type="button"
                            onClick={() => onOpenDiff(worktree.id)}
                            className="inline-flex flex-1 items-center justify-center gap-1 rounded-md border border-zinc-700/80 bg-zinc-800/65 px-2 py-1 text-[11px] font-medium text-zinc-200 transition hover:border-zinc-600 hover:bg-zinc-800"
                          >
                            <GitCompare className="h-3 w-3 text-rose-400" />
                            Diff 审阅
                          </button>
                          <button
                            type="button"
                            onClick={() =>
                              onFocusTerminal(worktree.id, session?.id ?? null)
                            }
                            className="inline-flex flex-1 items-center justify-center gap-1 rounded-md border border-zinc-700/80 bg-zinc-800/65 px-2 py-1 text-[11px] font-medium text-zinc-200 transition hover:border-zinc-600 hover:bg-zinc-800"
                          >
                            <Terminal className="h-3 w-3 text-emerald-400" />
                            终端
                          </button>
                          <button
                            type="button"
                            disabled={isSyncing}
                            onClick={() => void handleSyncBase(worktree.id)}
                            title={`安全同步基准分支 ${worktree.base_ref}（遇到冲突自动 --abort 回滚）`}
                            className="inline-flex items-center justify-center gap-1 rounded-md border border-zinc-700/80 bg-zinc-800/65 px-2 py-1 text-[11px] font-medium text-zinc-200 transition hover:border-emerald-500/40 hover:text-emerald-200 disabled:opacity-50"
                          >
                            <GitMerge
                              className={`h-3 w-3 text-emerald-400 ${isSyncing ? 'animate-pulse' : ''}`}
                            />
                            {isSyncing ? '同步中...' : '同步主分支'}
                          </button>
                          {session && (
                            <button
                              type="button"
                              disabled={isBusy}
                              onClick={() => handleToggleSuspend(item)}
                              title={
                                isSuspended
                                  ? '唤醒已休眠会话'
                                  : 'SIGSTOP 软休眠并释放冗余内存'
                              }
                              className={`inline-flex items-center justify-center gap-1 rounded-md border px-2 py-1 text-[11px] font-medium transition disabled:opacity-50 ${
                                isSuspended
                                  ? 'border-sky-500/35 bg-sky-500/15 text-sky-200 hover:bg-sky-500/25'
                                  : 'border-zinc-700/80 bg-zinc-800/65 text-zinc-300 hover:border-sky-500/35 hover:text-sky-200'
                              }`}
                            >
                              {isSuspended ? (
                                <>
                                  <Play className="h-3 w-3" />
                                  唤醒
                                </>
                              ) : (
                                <>
                                  <Pause className="h-3 w-3" />
                                  休眠
                                </>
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
    </div>
  );
}
