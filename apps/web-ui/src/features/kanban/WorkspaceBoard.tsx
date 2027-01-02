// 工作区视图：极简单行指标条 + 紧凑审批/冲突条 + 看板/列表双视图切换 + 桌面级 Worktree 卡片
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
  LayoutGrid,
  List,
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
  dotClass: string;
  states: AgentState[];
}

const KANBAN_COLUMNS: KanbanColumnDef[] = [
  {
    id: 'working',
    title: '进行中',
    dotClass: 'bg-emerald-400',
    states: ['working', 'starting'],
  },
  {
    id: 'waiting',
    title: '等待审批',
    dotClass: 'bg-amber-400',
    states: ['waiting_permission'],
  },
  {
    id: 'review',
    title: '待审阅',
    dotClass: 'bg-zinc-400',
    states: ['done', 'idle', 'error'],
  },
  {
    id: 'suspended',
    title: '已休眠',
    dotClass: 'bg-sky-400',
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
  const [viewMode, setViewMode] = useState<'board' | 'list'>('board');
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
    <div className="flex h-full flex-col gap-3 overflow-y-auto px-4 py-3.5">
      {/* 顶部紧凑单行通知带：仅在存在权限审批或文件撞车时出现，保持克制高度 */}
      {(pendingPermissions.length > 0 || radarSummary.items.length > 0) && (
        <div className="space-y-1.5">
          {pendingPermissions.map((req) => {
            const wt = worktreeMap.get(req.worktree_id)?.worktree;
            const isBusy = busyPermissionId === req.request_id;
            return (
              <div
                key={req.request_id}
                className="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-white/[0.07] border-l-2 border-l-amber-400 bg-[#14171d] px-3.5 py-2"
              >
                <div className="flex min-w-0 flex-1 flex-wrap items-center gap-x-2.5 gap-y-1 text-xs">
                  <span className="inline-flex items-center gap-1.5 font-medium text-amber-300">
                    <ShieldAlert className="h-3.5 w-3.5" />
                    待审批
                  </span>
                  <span className="font-mono text-[11px] text-zinc-200">
                    {req.tool_name}
                  </span>
                  {wt && (
                    <span className="rounded bg-white/[0.05] px-1.5 py-0.5 font-mono text-[10.5px] text-zinc-300">
                      {wt.name}
                    </span>
                  )}
                  <span className="truncate text-[11.5px] text-zinc-400">
                    {req.description}
                  </span>
                  {req.command_preview && (
                    <code className="max-w-xs truncate rounded bg-[#0b0c0f] px-2 py-0.5 font-mono text-[10.5px] text-amber-200/90 ring-1 ring-white/[0.06]">
                      $ {req.command_preview}
                    </code>
                  )}
                </div>

                <div className="flex shrink-0 items-center gap-1.5">
                  <button
                    type="button"
                    disabled={isBusy}
                    onClick={() => handlePermissionDecision(req.request_id, 'allow_once')}
                    className="inline-flex items-center gap-1 rounded-md border border-emerald-500/35 bg-emerald-500/15 px-2.5 py-1 text-[11px] font-medium text-emerald-200 transition hover:bg-emerald-500/25 disabled:opacity-50"
                  >
                    <Check className="h-3 w-3" />
                    允许一次
                  </button>
                  <button
                    type="button"
                    disabled={isBusy}
                    onClick={() => handlePermissionDecision(req.request_id, 'allow_always')}
                    className="inline-flex items-center gap-1 rounded-md border border-white/[0.09] bg-white/[0.04] px-2.5 py-1 text-[11px] font-medium text-zinc-200 transition hover:bg-white/[0.08] disabled:opacity-50"
                  >
                    始终允许
                  </button>
                  <button
                    type="button"
                    disabled={isBusy}
                    onClick={() => handlePermissionDecision(req.request_id, 'deny')}
                    className="inline-flex items-center gap-1 rounded-md border border-white/[0.08] bg-transparent px-2 py-1 text-[11px] text-zinc-400 transition hover:border-rose-500/35 hover:bg-rose-500/12 hover:text-rose-200 disabled:opacity-50"
                  >
                    <X className="h-3 w-3" />
                    拒绝
                  </button>
                </div>
              </div>
            );
          })}

          {radarSummary.items.map(({ repoId, conflict }) => {
            const repo = repoMap.get(repoId);
            const firstWtId = conflict.worktree_ids[0];
            return (
              <div
                key={`${repoId}:${conflict.file_path}`}
                className="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-white/[0.07] border-l-2 border-l-rose-400 bg-[#14171d] px-3.5 py-1.5"
              >
                <div className="flex min-w-0 flex-1 flex-wrap items-center gap-2 text-xs">
                  <span className="inline-flex items-center gap-1.5 font-medium text-rose-300">
                    <Radar className="h-3.5 w-3.5" />
                    跨分支撞车
                  </span>
                  {repo && (
                    <span className="font-mono text-[10.5px] text-zinc-500">
                      {repo.name}
                    </span>
                  )}
                  <code className="truncate font-mono text-[11.5px] font-medium text-zinc-100">
                    {conflict.file_path}
                  </code>
                  <div className="flex flex-wrap items-center gap-1">
                    {conflict.worktree_ids.map((wtId, idx) => {
                      const branch = conflict.branches[idx] ?? wtId;
                      return (
                        <button
                          key={wtId}
                          type="button"
                          onClick={() => onOpenDiff(wtId)}
                          className="inline-flex items-center gap-1 rounded bg-white/[0.05] px-1.5 py-0.5 font-mono text-[10px] text-zinc-300 transition hover:bg-white/[0.1] hover:text-white"
                        >
                          <GitBranch className="h-2.5 w-2.5 text-zinc-500" />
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
                    className="inline-flex shrink-0 items-center gap-1 rounded-md border border-white/[0.09] bg-white/[0.04] px-2.5 py-1 text-[11px] font-medium text-zinc-200 transition hover:bg-white/[0.08]"
                  >
                    <GitCompare className="h-3 w-3 text-rose-400" />
                    查看 Diff
                  </button>
                )}
              </div>
            );
          })}
        </div>
      )}

      {/* 单行收起态全局物理内存 × Token 成本双维度指标条 */}
      <McpMemoryLedger
        summary={memorySummary}
        costSummary={costSummary}
        worktrees={worktrees}
      />

      {/* 极简过滤与视图模式工具条 */}
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex flex-wrap items-center gap-2">
          <div className="inline-flex h-7 items-center gap-1.5 rounded-md border border-white/[0.07] bg-[#12151b] px-2.5 text-[11.5px] text-zinc-400">
            <FolderGit2 className="h-3.5 w-3.5 text-zinc-500" />
            <select
              value={selectedRepoId}
              onChange={(e) => setSelectedRepoId(e.target.value)}
              className="bg-transparent font-medium text-zinc-200 outline-none"
            >
              <option value="all" className="bg-[#12151b]">
                全部仓库 ({repos.length})
              </option>
              {repos.map((repo) => (
                <option key={repo.id} value={repo.id} className="bg-[#12151b]">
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
              className="h-7 w-56 rounded-md border border-white/[0.07] bg-[#12151b] pr-3 pl-8 text-[11.5px] text-zinc-100 placeholder:text-zinc-600 outline-none transition focus:border-white/[0.16]"
            />
          </div>

          <span className="font-mono text-[11px] text-zinc-500">
            {filteredWorktrees.length} 活跃 Worktree
          </span>
        </div>

        <div className="flex items-center gap-2">
          {/* 看板 / 列表双模式切换（类 Orca 列表视图与卡片视图） */}
          <div className="inline-flex rounded-md border border-white/[0.07] bg-[#101216] p-0.5">
            <button
              type="button"
              onClick={() => setViewMode('board')}
              className={`inline-flex items-center gap-1 rounded px-2 py-0.5 text-[11px] font-medium transition ${
                viewMode === 'board'
                  ? 'bg-[#1c2028] text-zinc-100'
                  : 'text-zinc-500 hover:text-zinc-300'
              }`}
            >
              <LayoutGrid className="h-3 w-3" />
              看板
            </button>
            <button
              type="button"
              onClick={() => setViewMode('list')}
              className={`inline-flex items-center gap-1 rounded px-2 py-0.5 text-[11px] font-medium transition ${
                viewMode === 'list'
                  ? 'bg-[#1c2028] text-zinc-100'
                  : 'text-zinc-500 hover:text-zinc-300'
              }`}
            >
              <List className="h-3 w-3" />
              列表
            </button>
          </div>

          <button
            type="button"
            onClick={onRefresh}
            disabled={loading}
            className="inline-flex h-7 items-center gap-1.5 rounded-md border border-white/[0.07] bg-[#12151b] px-2.5 text-[11.5px] text-zinc-300 transition hover:border-white/[0.14] hover:text-zinc-100 disabled:opacity-50"
          >
            <RefreshCw className={`h-3 w-3 ${loading ? 'animate-spin' : ''}`} />
            刷新
          </button>
        </div>
      </div>

      {/* 主区域：四列桌面看板 或 高密度 IDE 列表 */}
      {viewMode === 'list' ? (
        <div className="overflow-hidden rounded-lg border border-white/[0.065] bg-[#12151b]">
          <div className="grid grid-cols-[minmax(200px,1.5fr)_130px_110px_110px_100px_190px] items-center gap-3 border-b border-white/[0.06] bg-[#101216] px-4 py-2 text-[10.5px] font-semibold tracking-wider text-zinc-500 uppercase">
            <span>Worktree / 分支</span>
            <span>Agent / 状态</span>
            <span>变更与队列</span>
            <span className="text-right">物理 RSS</span>
            <span className="text-right">累计花费</span>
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
              const dirty = item.dirty_files_count ?? 0;
              const openAnn = item.open_annotations_count ?? 0;
              const queued = item.queued_prompts_count ?? 0;

              return (
                <div
                  key={worktree.id}
                  className="grid grid-cols-[minmax(200px,1.5fr)_130px_110px_110px_100px_190px] items-center gap-3 px-4 py-2.5 text-xs transition hover:bg-white/[0.025]"
                >
                  <div className="min-w-0">
                    <div className="flex items-center gap-2">
                      <span className={`h-2 w-2 shrink-0 rounded-full ${stateMeta.dotClass}`} />
                      <span className="truncate font-medium text-zinc-100">{worktree.name}</span>
                      {repo && (
                        <span className="shrink-0 font-mono text-[10px] text-zinc-500">
                          {repo.name}
                        </span>
                      )}
                    </div>
                    <div className="mt-0.5 flex items-center gap-1.5 pl-4 font-mono text-[10.5px] text-zinc-500">
                      <span className="truncate">{worktree.branch}</span>
                      <span>· :{worktree.allocated_port}</span>
                    </div>
                  </div>

                  <div className="min-w-0">
                    <div className="text-[11.5px] text-zinc-200">
                      {kindMeta?.shortLabel ?? 'Shell'}
                    </div>
                    <div className={`text-[10.5px] ${stateMeta.textClass}`}>
                      {stateMeta.label}
                    </div>
                  </div>

                  <div className="flex items-center gap-2 font-mono text-[11px]">
                    {dirty > 0 && <span className="text-amber-300/90">±{dirty}</span>}
                    {openAnn > 0 && <span className="text-rose-300/90">💬{openAnn}</span>}
                    {queued > 0 && <span className="text-teal-300/90">⏳{queued}</span>}
                    {dirty === 0 && openAnn === 0 && queued === 0 && (
                      <span className="text-zinc-600">—</span>
                    )}
                  </div>

                  <div className="text-right font-mono text-[11.5px] text-zinc-200">
                    {formatBytes(totalRss)}
                  </div>

                  <div className="text-right font-mono text-[11.5px] text-zinc-300">
                    {item.cost && item.cost.estimated_cost_usd > 0
                      ? formatUsd(item.cost.estimated_cost_usd)
                      : '—'}
                  </div>

                  <div className="flex items-center justify-end gap-1">
                    <button
                      type="button"
                      onClick={() => onOpenDiff(worktree.id)}
                      className="rounded px-2 py-1 text-[11px] text-zinc-300 transition hover:bg-white/[0.07] hover:text-white"
                    >
                      Diff
                    </button>
                    <button
                      type="button"
                      onClick={() => onFocusTerminal(worktree.id, session?.id ?? null)}
                      className="rounded px-2 py-1 text-[11px] text-zinc-300 transition hover:bg-white/[0.07] hover:text-white"
                    >
                      终端
                    </button>
                    {session && (
                      <button
                        type="button"
                        disabled={isBusy}
                        onClick={() => void handleToggleSuspend(item)}
                        className="rounded px-2 py-1 text-[11px] text-zinc-400 transition hover:bg-white/[0.07] hover:text-sky-300 disabled:opacity-40"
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
        <div className="grid min-h-0 flex-1 grid-cols-1 gap-3 lg:grid-cols-2 xl:grid-cols-4">
          {KANBAN_COLUMNS.map((col) => {
            const items = filteredWorktrees.filter((item) => {
              const st: AgentState = item.session?.state ?? 'idle';
              return col.states.includes(st);
            });

            return (
              <div
                key={col.id}
                className="flex min-h-[280px] flex-col rounded-lg border border-white/[0.06] bg-[#101216]"
              >
                {/* 极简列头 */}
                <div className="flex items-center justify-between border-b border-white/[0.055] px-3 py-2">
                  <div className="flex items-center gap-2">
                    <span className={`h-2 w-2 rounded-full ${col.dotClass}`} />
                    <span className="text-[12px] font-semibold text-zinc-200">
                      {col.title}
                    </span>
                  </div>
                  <span className="font-mono text-[11px] text-zinc-500">
                    {items.length}
                  </span>
                </div>

                {/* 卡片列表 */}
                <div className="flex-1 space-y-2 overflow-y-auto p-2">
                  {items.length === 0 ? (
                    <div className="flex h-20 items-center justify-center rounded-md border border-dashed border-white/[0.06] text-[11px] text-zinc-600">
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
                          className={`group rounded-lg border p-3 transition ${
                            state === 'waiting_permission'
                              ? 'border-amber-500/30 bg-[#15181e]'
                              : isSuspended
                                ? 'border-white/[0.05] bg-[#13161c]/75 opacity-80 hover:opacity-100'
                                : 'border-white/[0.065] bg-[#15181e] hover:border-white/[0.13]'
                          }`}
                        >
                          {/* 第 1 行：状态呼吸点 + Worktree 名称 + 状态文案 */}
                          <div className="flex items-start justify-between gap-2">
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
                              <h3 className="truncate text-[12.5px] font-semibold text-zinc-100">
                                {worktree.name}
                              </h3>
                            </div>
                            <span className={`shrink-0 text-[10.5px] font-medium ${stateMeta.textClass}`}>
                              {stateMeta.label}
                            </span>
                          </div>

                          {/* 第 2 行：单行分支与技术元数据（低噪音等宽排布） */}
                          <div className="mt-1.5 flex items-center justify-between gap-2 font-mono text-[10.5px] text-zinc-500">
                            <span className="flex min-w-0 items-center gap-1 truncate">
                              <GitBranch className="h-3 w-3 shrink-0 text-zinc-600" />
                              <span className="truncate text-zinc-400">{worktree.branch}</span>
                            </span>
                            <span className="shrink-0 text-zinc-600">:{worktree.allocated_port}</span>
                          </div>

                          {/* 第 3 行：精简元标签行（仓库 / Agent / 脏文件 / 批注 / 队列 / 费用） */}
                          <div className="mt-2.5 flex flex-wrap items-center gap-1.5 text-[10.5px]">
                            {repo && (
                              <span className="rounded bg-white/[0.04] px-1.5 py-0.5 text-zinc-400">
                                {repo.name}
                              </span>
                            )}
                            {kindMeta && session && (
                              <span className="inline-flex items-center gap-1 rounded bg-white/[0.04] px-1.5 py-0.5 text-zinc-300">
                                <span className={`h-1.5 w-1.5 rounded-full ${kindMeta.dotClass}`} />
                                {kindMeta.shortLabel}
                              </span>
                            )}
                            {dirtyFilesCount > 0 && (
                              <button
                                type="button"
                                onClick={() => onOpenDiff(worktree.id)}
                                title={`${dirtyFilesCount} 个未提交变更文件`}
                                className="inline-flex items-center gap-0.5 rounded bg-amber-500/[0.1] px-1.5 py-0.5 font-mono text-[10px] text-amber-300 transition hover:bg-amber-500/[0.18]"
                              >
                                <FileCode2 className="h-2.5 w-2.5" />
                                ±{dirtyFilesCount}
                              </button>
                            )}
                            {openAnnotationsCount > 0 && (
                              <button
                                type="button"
                                onClick={() => onOpenDiff(worktree.id)}
                                title={`${openAnnotationsCount} 条待处理红笔批注`}
                                className="inline-flex items-center gap-0.5 rounded bg-rose-500/[0.12] px-1.5 py-0.5 font-mono text-[10px] text-rose-300 transition hover:bg-rose-500/[0.2]"
                              >
                                <MessageSquare className="h-2.5 w-2.5" />
                                {openAnnotationsCount}
                              </button>
                            )}
                            {session && (
                              <button
                                type="button"
                                onClick={() => handleToggleQueueDrawer(session.id)}
                                title="展开/收起 Steering Queue 排队指令"
                                className={`inline-flex items-center gap-0.5 rounded px-1.5 py-0.5 font-mono text-[10px] transition ${
                                  queuedPromptsCount > 0
                                    ? 'bg-teal-500/[0.12] text-teal-300 hover:bg-teal-500/[0.2]'
                                    : 'bg-white/[0.04] text-zinc-500 hover:bg-white/[0.07] hover:text-zinc-300'
                                }`}
                              >
                                <ListOrdered className="h-2.5 w-2.5" />
                                {queuedPromptsCount > 0 ? queuedPromptsCount : '队列'}
                              </button>
                            )}
                            {item.cost &&
                              (item.cost.estimated_cost_usd > 0 ||
                                item.cost.input_tokens > 0 ||
                                item.cost.output_tokens > 0) && (
                                <span
                                  title={`In ${formatTokens(item.cost.input_tokens)} · Out ${formatTokens(item.cost.output_tokens)} · Cache ${formatTokens(item.cost.cache_read_tokens)}`}
                                  className="ml-auto font-mono text-[10.5px] font-medium text-emerald-300/90"
                                >
                                  {formatUsd(item.cost.estimated_cost_usd)}
                                </span>
                              )}
                          </div>

                          {/* 第 4 行：超薄进程树 RSS 指示条（去盒子化，融入卡片质感） */}
                          <div className="mt-3">
                            <div className="flex items-center justify-between font-mono text-[10.5px]">
                              <button
                                type="button"
                                disabled={procCount === 0}
                                onClick={() =>
                                  setExpandedProcessWt((prev) => ({
                                    ...prev,
                                    [worktree.id]: !prev[worktree.id],
                                  }))
                                }
                                className="inline-flex items-center gap-0.5 text-zinc-500 transition hover:text-zinc-300 disabled:cursor-default"
                              >
                                {procCount > 0 &&
                                  (showProcs ? (
                                    <ChevronDown className="h-3 w-3" />
                                  ) : (
                                    <ChevronRight className="h-3 w-3" />
                                  ))}
                                <span>{procCount > 0 ? `${procCount} 进程` : 'RSS'}</span>
                              </button>
                              <span className="text-zinc-300">
                                {formatBytes(totalRss)}
                                <span className="ml-1.5 text-[10px] text-zinc-600">
                                  {session ? formatRelativeTime(session.updated_at) : ''}
                                </span>
                              </span>
                            </div>

                            <div className="mt-1 flex h-1 w-full overflow-hidden rounded-full bg-white/[0.06]">
                              <div
                                style={{ width: `${(agentRss / safeRss) * 100}%` }}
                                className="bg-emerald-400/80"
                                title={`Agent: ${formatBytes(agentRss)}`}
                              />
                              <div
                                style={{ width: `${(mcpRss / safeRss) * 100}%` }}
                                className="bg-amber-400/80"
                                title={`MCP: ${formatBytes(mcpRss)}`}
                              />
                              <div
                                style={{ width: `${(devRss / safeRss) * 100}%` }}
                                className="bg-sky-400/80"
                                title={`Dev Server: ${formatBytes(devRss)}`}
                              />
                            </div>

                            {showProcs && metrics && metrics.processes.length > 0 && (
                              <div className="mt-2 space-y-1 rounded-md bg-[#0e1015] p-2">
                                {metrics.processes.map((proc) => (
                                  <div
                                    key={proc.pid}
                                    className="flex items-center justify-between gap-2 font-mono text-[10px]"
                                  >
                                    <span className="truncate text-zinc-400">
                                      <span className="text-zinc-600">[{proc.category}]</span>{' '}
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
                            <div className="mt-2 flex items-center gap-1.5 rounded-md bg-rose-500/[0.1] px-2 py-1 text-[11px] text-rose-300">
                              <AlertTriangle className="h-3.5 w-3.5 shrink-0" />
                              <span>进程异常退出，请检查终端日志</span>
                            </div>
                          )}

                          {/* 内联 Steering Queue 迷你队列抽屉 */}
                          {session && queueOpen && (
                            <div className="mt-2.5 rounded-md border border-white/[0.08] bg-[#0d0f13] p-2.5">
                              <div className="flex items-center justify-between gap-2">
                                <span className="inline-flex items-center gap-1 text-[11px] font-medium text-teal-300">
                                  <ListOrdered className="h-3 w-3" />
                                  Steering Queue ({queueItems.length})
                                </span>
                                {queueItems.length > 0 && (
                                  <button
                                    type="button"
                                    disabled={isQueueBusy}
                                    onClick={() => void handleClearQueue(session.id)}
                                    className="text-[10px] text-zinc-500 transition hover:text-rose-300 disabled:opacity-40"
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
                                  className="min-w-0 flex-1 rounded border border-white/[0.08] bg-[#14171d] px-2 py-1 text-[11px] text-zinc-100 placeholder:text-zinc-600 outline-none focus:border-teal-500/45"
                                />
                                <button
                                  type="submit"
                                  disabled={isQueueBusy || !queueDraft.trim()}
                                  className="inline-flex shrink-0 items-center gap-1 rounded border border-teal-500/35 bg-teal-500/15 px-2 py-1 text-[10px] font-medium text-teal-200 transition hover:bg-teal-500/25 disabled:opacity-40"
                                >
                                  <Send className="h-2.5 w-2.5" />
                                  排队
                                </button>
                              </form>

                              <div className="mt-2 space-y-1">
                                {queueItems.length === 0 ? (
                                  <div className="py-1.5 text-center text-[10px] text-zinc-600">
                                    暂无待发送排队指令
                                  </div>
                                ) : (
                                  queueItems.map((qItem, idx) => (
                                    <div
                                      key={qItem.id}
                                      className="flex items-start justify-between gap-2 rounded bg-[#14171d] px-2 py-1.5"
                                    >
                                      <div className="min-w-0 flex-1 text-[11px] leading-snug text-zinc-200">
                                        <span className="mr-1.5 font-mono text-[10px] text-teal-400">
                                          #{idx + 1}
                                        </span>
                                        <span className="break-words">{qItem.prompt_text}</span>
                                      </div>
                                      <div className="flex shrink-0 items-center gap-0.5">
                                        <button
                                          type="button"
                                          disabled={isQueueBusy || idx === 0}
                                          onClick={() =>
                                            void handlePromoteQueueItem(session.id, qItem.id)
                                          }
                                          title="置顶优先执行"
                                          className="rounded p-1 text-zinc-500 transition hover:bg-white/[0.06] hover:text-teal-300 disabled:opacity-30"
                                        >
                                          <ArrowUp className="h-3 w-3" />
                                        </button>
                                        <button
                                          type="button"
                                          disabled={isQueueBusy}
                                          onClick={() =>
                                            void handleRemoveQueueItem(session.id, qItem.id)
                                          }
                                          title="删除"
                                          className="rounded p-1 text-zinc-500 transition hover:bg-white/[0.06] hover:text-rose-300 disabled:opacity-30"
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

                          {/* 第 5 行：极简无框操作条（发丝顶线分隔） */}
                          <div className="mt-3 flex items-center justify-between gap-1 border-t border-white/[0.055] pt-2">
                            <div className="flex items-center gap-1">
                              <button
                                type="button"
                                onClick={() => onOpenDiff(worktree.id)}
                                className="inline-flex items-center gap-1 rounded px-2 py-1 text-[11px] font-medium text-zinc-300 transition hover:bg-white/[0.07] hover:text-white"
                              >
                                <GitCompare className="h-3 w-3 text-zinc-400" />
                                Diff
                              </button>
                              <button
                                type="button"
                                onClick={() =>
                                  onFocusTerminal(worktree.id, session?.id ?? null)
                                }
                                className="inline-flex items-center gap-1 rounded px-2 py-1 text-[11px] font-medium text-zinc-300 transition hover:bg-white/[0.07] hover:text-white"
                              >
                                <Terminal className="h-3 w-3 text-zinc-400" />
                                终端
                              </button>
                            </div>

                            <div className="flex items-center gap-0.5">
                              <button
                                type="button"
                                disabled={isSyncing}
                                onClick={() => void handleSyncBase(worktree.id)}
                                title={`安全同步基准分支 ${worktree.base_ref}（遇冲突自动 --abort）`}
                                className="inline-flex items-center gap-1 rounded px-1.5 py-1 text-[10.5px] text-zinc-400 transition hover:bg-white/[0.07] hover:text-zinc-200 disabled:opacity-40"
                              >
                                <GitMerge
                                  className={`h-3 w-3 ${isSyncing ? 'animate-pulse text-emerald-400' : ''}`}
                                />
                                <span>{isSyncing ? '同步中' : '同步'}</span>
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
                                  className={`inline-flex items-center gap-1 rounded px-1.5 py-1 text-[10.5px] transition disabled:opacity-40 ${
                                    isSuspended
                                      ? 'text-sky-300 hover:bg-sky-500/15'
                                      : 'text-zinc-400 hover:bg-white/[0.07] hover:text-zinc-200'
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
  );
}
