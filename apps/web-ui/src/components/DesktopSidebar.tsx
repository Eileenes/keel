// 桌面端左侧项目与 Worktree 树形侧边栏（借鉴 Orca / Mira 桌面 IDE 侧边栏架构）
import { useMemo, useState } from 'react';
import {
  Bot,
  ChevronDown,
  ChevronRight,
  Chrome,
  FolderGit2,
  GitBranch,
  GitCompare,
  KanbanSquare,
  Layers,
  Radar,
  Search,
  Terminal,
  Trophy,
} from 'lucide-react';
import {
  formatBytesCompact,
  formatUsd,
  getAgentKindMeta,
  getAgentStateMeta,
} from '../lib/format';
import type {
  ConflictRadarReport,
  ExtensionGatewayStatus,
  GlobalMemorySummary,
  Repo,
  ViewTab,
  WorktreeListItem,
} from '../lib/types';

interface DesktopSidebarProps {
  repos: Repo[];
  worktrees: WorktreeListItem[];
  activeTab: ViewTab;
  selectedWorktreeId: string;
  conflictReports: ConflictRadarReport[];
  memorySummary: GlobalMemorySummary | null;
  extensionStatus: ExtensionGatewayStatus;
  raceCount: number;
  pendingPermissionCount: number;
  onSelectTab: (tab: ViewTab) => void;
  onOpenWorktreeDiff: (worktreeId: string) => void;
  onFocusTerminal: (worktreeId: string, sessionId: string | null) => void;
  onOpenPairingModal: () => void;
}

export function DesktopSidebar({
  repos,
  worktrees,
  activeTab,
  selectedWorktreeId,
  conflictReports,
  memorySummary,
  extensionStatus,
  raceCount,
  pendingPermissionCount,
  onSelectTab,
  onOpenWorktreeDiff,
  onFocusTerminal,
  onOpenPairingModal,
}: DesktopSidebarProps) {
  const [filterText, setFilterText] = useState('');
  const [collapsedRepos, setCollapsedRepos] = useState<Record<string, boolean>>({});

  const activeWorktrees = useMemo(
    () => worktrees.filter((w) => w.worktree.status === 'active'),
    [worktrees],
  );

  const groupedByRepo = useMemo(() => {
    const q = filterText.trim().toLowerCase();
    return repos.map((repo) => {
      const items = activeWorktrees.filter((item) => {
        if (item.worktree.repo_id !== repo.id) return false;
        if (!q) return true;
        return (
          item.worktree.name.toLowerCase().includes(q) ||
          item.worktree.branch.toLowerCase().includes(q) ||
          repo.name.toLowerCase().includes(q)
        );
      });
      return { repo, items };
    });
  }, [repos, activeWorktrees, filterText]);

  const conflictCount = useMemo(
    () => conflictReports.reduce((acc, r) => acc + r.conflicts.length, 0),
    [conflictReports],
  );
  const dupMcpCount = memorySummary?.duplicate_mcp_groups.length ?? 0;

  return (
    <aside className="flex h-full w-[248px] shrink-0 flex-col border-r border-white/[0.065] bg-[#101216] select-none">
      {/* 顶部快速过滤框 */}
      <div className="border-b border-white/[0.05] px-3 py-2.5">
        <div className="relative">
          <Search className="pointer-events-none absolute top-1/2 left-2.5 h-3.5 w-3.5 -translate-y-1/2 text-zinc-500" />
          <input
            type="text"
            value={filterText}
            onChange={(e) => setFilterText(e.target.value)}
            placeholder="过滤项目与分支..."
            className="h-7 w-full rounded-md border border-white/[0.07] bg-[#0b0c0f] pr-2.5 pl-8 text-[11.5px] text-zinc-200 placeholder:text-zinc-600 outline-none transition focus:border-white/[0.16]"
          />
        </div>
      </div>

      {/* 项目与 Worktree 树形列表 */}
      <div className="min-h-0 flex-1 overflow-y-auto px-2 py-2">
        <div className="mb-1.5 flex items-center justify-between px-2 text-[10px] font-semibold tracking-wider text-zinc-500 uppercase">
          <span>仓库与 Worktree</span>
          <span className="font-mono text-zinc-600">{activeWorktrees.length}</span>
        </div>

        <div className="space-y-1.5">
          {groupedByRepo.map(({ repo, items }) => {
            const collapsed = Boolean(collapsedRepos[repo.id]);
            return (
              <div key={repo.id}>
                {/* 仓库折叠行 */}
                <button
                  type="button"
                  onClick={() =>
                    setCollapsedRepos((prev) => ({
                      ...prev,
                      [repo.id]: !prev[repo.id],
                    }))
                  }
                  className="flex w-full items-center justify-between gap-1.5 rounded-md px-2 py-1 text-left transition hover:bg-white/[0.04]"
                >
                  <div className="flex min-w-0 items-center gap-1.5">
                    {collapsed ? (
                      <ChevronRight className="h-3 w-3 shrink-0 text-zinc-500" />
                    ) : (
                      <ChevronDown className="h-3 w-3 shrink-0 text-zinc-500" />
                    )}
                    <FolderGit2 className="h-3.5 w-3.5 shrink-0 text-zinc-500" />
                    <span className="truncate text-[11.5px] font-semibold text-zinc-200">
                      {repo.name}
                    </span>
                  </div>
                  <span className="shrink-0 font-mono text-[10px] text-zinc-600">
                    {repo.default_branch} · {items.length}
                  </span>
                </button>

                {/* Worktree 叶子节点 */}
                {!collapsed && (
                  <div className="mt-0.5 space-y-0.5 pl-2">
                    {items.length === 0 ? (
                      <div className="px-4 py-1.5 text-[10.5px] text-zinc-600">
                        无匹配 Worktree
                      </div>
                    ) : (
                      items.map((item) => {
                        const state = item.session?.state ?? 'idle';
                        const stateMeta = getAgentStateMeta(state);
                        const kindMeta = item.session
                          ? getAgentKindMeta(item.session.agent_kind)
                          : null;
                        const rss =
                          item.metrics?.total_rss_bytes ??
                          item.session?.last_rss_bytes ??
                          0;
                        const dirty = item.dirty_files_count ?? 0;
                        const openAnn = item.open_annotations_count ?? 0;
                        const isSelected =
                          activeTab === 'diff' &&
                          selectedWorktreeId === item.worktree.id;

                        return (
                          <div
                            key={item.worktree.id}
                            onClick={() => onOpenWorktreeDiff(item.worktree.id)}
                            role="button"
                            tabIndex={0}
                            onKeyDown={(e) => {
                              if (e.key === 'Enter' || e.key === ' ') {
                                e.preventDefault();
                                onOpenWorktreeDiff(item.worktree.id);
                              }
                            }}
                            className={`group flex cursor-pointer flex-col gap-0.5 rounded-md px-2 py-1.5 transition ${
                              isSelected
                                ? 'bg-white/[0.08] text-zinc-100'
                                : 'text-zinc-300 hover:bg-white/[0.045]'
                            }`}
                          >
                            {/* 第一行：状态点 + 名称 + 内存/变更指标 */}
                            <div className="flex items-center justify-between gap-2">
                              <div className="flex min-w-0 items-center gap-2">
                                <span className="relative flex h-1.5 w-1.5 shrink-0">
                                  {stateMeta.pulse && (
                                    <span
                                      className={`keel-pulse-ring absolute inline-flex h-full w-full rounded-full ${stateMeta.dotClass}`}
                                    />
                                  )}
                                  <span
                                    className={`relative inline-flex h-1.5 w-1.5 rounded-full ${stateMeta.dotClass}`}
                                  />
                                </span>
                                <span className="truncate text-[12px] font-medium text-zinc-200">
                                  {item.worktree.name}
                                </span>
                              </div>

                              <div className="flex shrink-0 items-center gap-1.5 font-mono text-[10px]">
                                {dirty > 0 && (
                                  <span className="text-amber-400/90">±{dirty}</span>
                                )}
                                {openAnn > 0 && (
                                  <span className="text-rose-400/90">●{openAnn}</span>
                                )}
                                <span className="text-zinc-500 group-hover:hidden">
                                  {formatBytesCompact(rss)}
                                </span>
                                {/* 悬停快捷图标 */}
                                <span className="hidden items-center gap-0.5 group-hover:inline-flex">
                                  <button
                                    type="button"
                                    onClick={(e) => {
                                      e.stopPropagation();
                                      onFocusTerminal(
                                        item.worktree.id,
                                        item.session?.id ?? null,
                                      );
                                    }}
                                    title="聚焦原生终端"
                                    className="rounded p-0.5 text-zinc-400 hover:bg-white/[0.08] hover:text-zinc-100"
                                  >
                                    <Terminal className="h-3 w-3" />
                                  </button>
                                </span>
                              </div>
                            </div>

                            {/* 第二行：分支名 + 端口 + Agent + 费用 */}
                            <div className="flex items-center justify-between gap-2 pl-3.5 font-mono text-[10px] text-zinc-500">
                              <span className="flex min-w-0 items-center gap-1 truncate">
                                <GitBranch className="h-2.5 w-2.5 shrink-0 text-zinc-600" />
                                <span className="truncate">{item.worktree.branch}</span>
                              </span>
                              <span className="shrink-0 text-zinc-500">
                                {kindMeta ? kindMeta.shortLabel : ''}
                                {item.cost && item.cost.estimated_cost_usd > 0
                                  ? ` · ${formatUsd(item.cost.estimated_cost_usd)}`
                                  : ` :${item.worktree.allocated_port}`}
                              </span>
                            </div>
                          </div>
                        );
                      })
                    )}
                  </div>
                )}
              </div>
            );
          })}
        </div>
      </div>

      {/* 底部视图与诊断快捷导航区 */}
      <div className="border-t border-white/[0.06] px-2 py-2 space-y-0.5">
        <div className="mb-1 px-2 text-[10px] font-semibold tracking-wider text-zinc-500 uppercase">
          工作台模块
        </div>

        <button
          type="button"
          onClick={() => onSelectTab('kanban')}
          className={`flex w-full items-center justify-between rounded-md px-2 py-1.5 text-[11.5px] transition ${
            activeTab === 'kanban'
              ? 'bg-white/[0.08] font-medium text-zinc-100'
              : 'text-zinc-400 hover:bg-white/[0.04] hover:text-zinc-200'
          }`}
        >
          <span className="inline-flex items-center gap-2">
            <KanbanSquare className="h-3.5 w-3.5 text-zinc-400" />
            工作区看板
          </span>
          {pendingPermissionCount > 0 && (
            <span className="rounded bg-amber-500/15 px-1.5 py-0.2 font-mono text-[10px] text-amber-300">
              {pendingPermissionCount}
            </span>
          )}
        </button>

        <button
          type="button"
          onClick={() => onSelectTab('diff')}
          className={`flex w-full items-center justify-between rounded-md px-2 py-1.5 text-[11.5px] transition ${
            activeTab === 'diff'
              ? 'bg-white/[0.08] font-medium text-zinc-100'
              : 'text-zinc-400 hover:bg-white/[0.04] hover:text-zinc-200'
          }`}
        >
          <span className="inline-flex items-center gap-2">
            <GitCompare className="h-3.5 w-3.5 text-zinc-400" />
            红笔 Diff 与时光机
          </span>
        </button>

        <button
          type="button"
          onClick={() => onSelectTab('race')}
          className={`flex w-full items-center justify-between rounded-md px-2 py-1.5 text-[11.5px] transition ${
            activeTab === 'race'
              ? 'bg-white/[0.08] font-medium text-zinc-100'
              : 'text-zinc-400 hover:bg-white/[0.04] hover:text-zinc-200'
          }`}
        >
          <span className="inline-flex items-center gap-2">
            <Trophy className="h-3.5 w-3.5 text-zinc-400" />
            多 Agent 赛马
          </span>
          <span className="font-mono text-[10px] text-zinc-500">{raceCount}</span>
        </button>

        <button
          type="button"
          onClick={() => onSelectTab('agent')}
          className={`flex w-full items-center justify-between rounded-md px-2 py-1.5 text-[11.5px] transition ${
            activeTab === 'agent'
              ? 'bg-white/[0.08] font-medium text-zinc-100'
              : 'text-zinc-400 hover:bg-white/[0.04] hover:text-zinc-200'
          }`}
        >
          <span className="inline-flex items-center gap-2">
            <Bot className="h-3.5 w-3.5 text-zinc-400" />
            Personal Agent
          </span>
          <span className="h-1.5 w-1.5 rounded-full bg-emerald-400" />
        </button>

        {/* 诊断状态紧凑指示 */}
        <div className="mt-1.5 flex items-center gap-1 border-t border-white/[0.05] pt-2">
          <button
            type="button"
            onClick={() => onSelectTab('kanban')}
            title="查看跨 Worktree 冲突雷达与重复 MCP 账单"
            className="flex flex-1 items-center justify-center gap-1 rounded-md bg-white/[0.03] px-2 py-1 font-mono text-[10px] text-zinc-400 transition hover:bg-white/[0.06] hover:text-zinc-200"
          >
            <Radar
              className={`h-3 w-3 ${conflictCount > 0 ? 'text-rose-400' : 'text-zinc-500'}`}
            />
            <span>冲突 {conflictCount}</span>
          </button>

          <button
            type="button"
            onClick={() => onSelectTab('kanban')}
            title="跨 Worktree 重复 MCP 实例组数"
            className="flex flex-1 items-center justify-center gap-1 rounded-md bg-white/[0.03] px-2 py-1 font-mono text-[10px] text-zinc-400 transition hover:bg-white/[0.06] hover:text-zinc-200"
          >
            <Layers
              className={`h-3 w-3 ${dupMcpCount > 0 ? 'text-amber-400' : 'text-zinc-500'}`}
            />
            <span>MCP {dupMcpCount}</span>
          </button>

          <button
            type="button"
            onClick={onOpenPairingModal}
            title="配置 Chrome Design Mode 伴侣扩展配对网关"
            className="flex items-center justify-center rounded-md bg-white/[0.03] px-2 py-1 text-zinc-400 transition hover:bg-white/[0.06] hover:text-zinc-200"
          >
            <Chrome
              className={`h-3 w-3 ${extensionStatus.enabled ? 'text-amber-400' : 'text-zinc-500'}`}
            />
          </button>
        </div>
      </div>
    </aside>
  );
}
