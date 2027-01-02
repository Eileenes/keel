// 极简桌面左侧导航（对标 Orca：顶部搜索 + 助手直达 + 单行精简项目 Worktree 树，去除冗余二级路径重复）
import { useMemo, useState } from 'react';
import {
  ChevronDown,
  ChevronRight,
  Chrome,
  FolderGit2,
  Plus,
  Search,
  Terminal,
} from 'lucide-react';
import { KeelLogo } from './KeelLogo';
import {
  formatBytesCompact,
  getAgentStateMeta,
} from '../lib/format';
import type {
  ExtensionGatewayStatus,
  Repo,
  ViewTab,
  WorktreeListItem,
} from '../lib/types';

interface DesktopSidebarProps {
  repos: Repo[];
  worktrees: WorktreeListItem[];
  activeTab: ViewTab;
  selectedWorktreeId: string;
  extensionStatus: ExtensionGatewayStatus;
  onOpenAgent: () => void;
  onOpenWorktreeDiff: (worktreeId: string) => void;
  onFocusTerminal: (worktreeId: string, sessionId: string | null) => void;
  onOpenAddRepo: () => void;
  onOpenCreateWorktree: (repoId?: string) => void;
  onOpenPairingModal: () => void;
}

export function DesktopSidebar({
  repos,
  worktrees,
  activeTab,
  selectedWorktreeId,
  extensionStatus,
  onOpenAgent,
  onOpenWorktreeDiff,
  onFocusTerminal,
  onOpenAddRepo,
  onOpenCreateWorktree,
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

  return (
    <aside className="flex h-full w-[224px] shrink-0 flex-col border-r border-white/[0.065] bg-[#121214] select-none">
      {/* 顶部简洁搜索框 */}
      <div className="px-2.5 pt-2.5 pb-2">
        <div className="relative">
          <Search className="pointer-events-none absolute top-1/2 left-2.5 h-3.5 w-3.5 -translate-y-1/2 text-zinc-600" />
          <input
            type="text"
            value={filterText}
            onChange={(e) => setFilterText(e.target.value)}
            placeholder="搜索分支或仓库..."
            className="keel-input h-7 w-full pl-8 text-[11.5px]"
          />
        </div>
      </div>

      {/* 导航主列表：Bots（助手） + Projects（单行 Worktree 树） */}
      <div className="min-h-0 flex-1 overflow-y-auto px-2 py-1">
        {/* 分组 1：Personal Bot 直达（对齐 Orca 侧栏 Bots 结构） */}
        <div className="mb-3">
          <div className="mb-1 px-2 text-[10.5px] font-medium text-zinc-500">
            助手
          </div>
          <button
            type="button"
            onClick={onOpenAgent}
            className={`flex w-full items-center justify-between gap-2 rounded-md px-2 py-1.5 text-left transition ${
              activeTab === 'agent'
                ? 'bg-white/[0.08] text-zinc-100'
                : 'text-zinc-300 hover:bg-white/[0.045]'
            }`}
          >
            <div className="flex min-w-0 items-center gap-2">
              <KeelLogo variant="mark" size={14} className="shrink-0" />
              <span className="truncate text-[12px] font-medium">
                Personal Bot
              </span>
            </div>
            <span className="h-1.5 w-1.5 shrink-0 rounded-full bg-emerald-400" />
          </button>
        </div>

        {/* 分组 2：项目与单行 Worktree 树 */}
        <div className="mb-1 flex items-center justify-between px-2 text-[10.5px] font-medium text-zinc-500">
          <span>项目</span>
          <div className="flex items-center gap-1.5">
            <span className="font-mono text-zinc-600">{activeWorktrees.length}</span>
            <button
              type="button"
              onClick={onOpenAddRepo}
              title="注册 Git 仓库 (⌘O)"
              className="inline-flex h-4 w-4 items-center justify-center rounded text-zinc-500 transition hover:bg-white/[0.08] hover:text-zinc-100"
            >
              <Plus className="h-3 w-3" />
            </button>
          </div>
        </div>

        <div className="space-y-2">
          {groupedByRepo.map(({ repo, items }) => {
            const collapsed = Boolean(collapsedRepos[repo.id]);
            return (
              <div key={repo.id}>
                <div className="group flex w-full items-center justify-between gap-1 rounded-md px-1.5 py-1 transition hover:bg-white/[0.04]">
                  <button
                    type="button"
                    onClick={() =>
                      setCollapsedRepos((prev) => ({
                        ...prev,
                        [repo.id]: !prev[repo.id],
                      }))
                    }
                    className="flex min-w-0 flex-1 items-center gap-1.5 text-left"
                  >
                    {collapsed ? (
                      <ChevronRight className="h-3 w-3 shrink-0 text-zinc-600" />
                    ) : (
                      <ChevronDown className="h-3 w-3 shrink-0 text-zinc-600" />
                    )}
                    <FolderGit2 className="h-3.5 w-3.5 shrink-0 text-zinc-500" />
                    <span className="truncate text-[12px] font-medium text-zinc-200">
                      {repo.name}
                    </span>
                  </button>
                  <span className="shrink-0 font-mono text-[10.5px] text-zinc-600 group-hover:hidden">
                    {items.length}
                  </span>
                  <button
                    type="button"
                    onClick={() => onOpenCreateWorktree(repo.id)}
                    title={`在 ${repo.name} 中新建 Worktree`}
                    className="hidden h-4 w-4 shrink-0 items-center justify-center rounded text-zinc-400 transition hover:bg-white/[0.1] hover:text-white group-hover:inline-flex"
                  >
                    <Plus className="h-3 w-3" />
                  </button>
                </div>

                {!collapsed && (
                  <div className="mt-0.5 space-y-0.5 pl-2">
                    {items.length === 0 ? (
                      <div className="px-4 py-1 text-[11px] text-zinc-600">
                        无匹配分支
                      </div>
                    ) : (
                      items.map((item) => {
                        const state = item.session?.state ?? 'idle';
                        const stateMeta = getAgentStateMeta(state);
                        const rss =
                          item.metrics?.total_rss_bytes ??
                          item.session?.last_rss_bytes ??
                          0;
                        const isSelected =
                          activeTab === 'diff' &&
                          selectedWorktreeId === item.worktree.id;

                        return (
                          <div
                            key={item.worktree.id}
                            onClick={() => onOpenWorktreeDiff(item.worktree.id)}
                            role="button"
                            tabIndex={0}
                            title={item.worktree.branch}
                            onKeyDown={(e) => {
                              if (e.key === 'Enter' || e.key === ' ') {
                                e.preventDefault();
                                onOpenWorktreeDiff(item.worktree.id);
                              }
                            }}
                            className={`group flex h-[30px] cursor-pointer items-center justify-between gap-2 rounded-md px-2 transition ${
                              isSelected
                                ? 'bg-white/[0.085] text-white'
                                : 'text-zinc-300 hover:bg-white/[0.045]'
                            }`}
                          >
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
                              <span className="truncate text-[12px]">
                                {item.worktree.name}
                              </span>
                            </div>

                            <span className="shrink-0 font-mono text-[10.5px] text-zinc-600 group-hover:hidden">
                              {formatBytesCompact(rss)}
                            </span>
                            <button
                              type="button"
                              onClick={(e) => {
                                e.stopPropagation();
                                onFocusTerminal(
                                  item.worktree.id,
                                  item.session?.id ?? null,
                                );
                              }}
                              title="打开终端"
                              className="hidden rounded p-0.5 text-zinc-400 hover:bg-white/[0.08] hover:text-white group-hover:inline-flex"
                            >
                              <Terminal className="h-3 w-3" />
                            </button>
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

      {/* 底部极简配对入口 */}
      <div className="border-t border-white/[0.06] px-2 py-1.5">
        <button
          type="button"
          onClick={onOpenPairingModal}
          className="flex w-full items-center justify-between rounded-md px-2 py-1.5 text-[11.5px] text-zinc-500 transition hover:bg-white/[0.045] hover:text-zinc-200"
        >
          <span className="inline-flex items-center gap-2">
            <Chrome
              className={`h-3.5 w-3.5 ${
                extensionStatus.enabled ? 'text-amber-400' : 'text-zinc-500'
              }`}
            />
            <span>Design Mode</span>
          </span>
          <span
            className={`h-1.5 w-1.5 rounded-full ${
              extensionStatus.enabled ? 'bg-amber-400' : 'bg-emerald-400/70'
            }`}
          />
        </button>
      </div>
    </aside>
  );
}
