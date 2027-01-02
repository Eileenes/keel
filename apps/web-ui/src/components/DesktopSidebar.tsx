// 极简桌面左侧项目与 Worktree 树（去除重复导航与多余诊断小标签，保持清爽呼吸感）
import { useMemo, useState } from 'react';
import {
  ChevronDown,
  ChevronRight,
  Chrome,
  FolderGit2,
  Search,
  Terminal,
} from 'lucide-react';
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
  onOpenWorktreeDiff: (worktreeId: string) => void;
  onFocusTerminal: (worktreeId: string, sessionId: string | null) => void;
  onOpenPairingModal: () => void;
}

export function DesktopSidebar({
  repos,
  worktrees,
  activeTab,
  selectedWorktreeId,
  extensionStatus,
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

  return (
    <aside className="flex h-full w-[240px] shrink-0 flex-col border-r border-white/[0.065] bg-[#0f1219] select-none">
      {/* 顶部简洁搜索框 */}
      <div className="px-3 pt-3 pb-2">
        <div className="relative">
          <Search className="pointer-events-none absolute top-1/2 left-2.5 h-3.5 w-3.5 -translate-y-1/2 text-[#5b6578]" />
          <input
            type="text"
            value={filterText}
            onChange={(e) => setFilterText(e.target.value)}
            placeholder="搜索项目或分支..."
            className="keel-input w-full pl-8"
          />
        </div>
      </div>

      {/* 纯净的仓库与 Worktree 树 */}
      <div className="min-h-0 flex-1 overflow-y-auto px-2 py-1">
        <div className="mb-1.5 flex items-center justify-between px-2 text-[10.5px] font-medium text-[#647084]">
          <span>工作区</span>
          <span className="font-mono text-[#525d70]">{activeWorktrees.length}</span>
        </div>

        <div className="space-y-2.5">
          {groupedByRepo.map(({ repo, items }) => {
            const collapsed = Boolean(collapsedRepos[repo.id]);
            return (
              <div key={repo.id}>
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
                      <ChevronRight className="h-3 w-3 shrink-0 text-[#5b6578]" />
                    ) : (
                      <ChevronDown className="h-3 w-3 shrink-0 text-[#5b6578]" />
                    )}
                    <FolderGit2 className="h-3.5 w-3.5 shrink-0 text-[#6c788e]" />
                    <span className="truncate text-[12px] font-semibold text-[#dce4f0]">
                      {repo.name}
                    </span>
                  </div>
                  <span className="shrink-0 font-mono text-[10.5px] text-[#525d70]">
                    {items.length}
                  </span>
                </button>

                {!collapsed && (
                  <div className="mt-0.5 space-y-0.5 pl-2">
                    {items.length === 0 ? (
                      <div className="px-4 py-1.5 text-[11px] text-[#525d70]">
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
                            onKeyDown={(e) => {
                              if (e.key === 'Enter' || e.key === ' ') {
                                e.preventDefault();
                                onOpenWorktreeDiff(item.worktree.id);
                              }
                            }}
                            className={`group flex cursor-pointer flex-col gap-0.5 rounded-md px-2 py-1.5 transition ${
                              isSelected
                                ? 'bg-sky-500/[0.12] text-white'
                                : 'text-[#c8d2e2] hover:bg-white/[0.045]'
                            }`}
                          >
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
                                <span className="truncate text-[12px] font-medium">
                                  {item.worktree.name}
                                </span>
                              </div>

                              <span className="shrink-0 font-mono text-[10.5px] text-[#5e6a7e] group-hover:hidden">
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
                                className="hidden rounded p-0.5 text-[#8f9bb0] hover:bg-white/[0.08] hover:text-white group-hover:inline-flex"
                              >
                                <Terminal className="h-3 w-3" />
                              </button>
                            </div>

                            <div className="truncate pl-3.5 font-mono text-[10.5px] text-[#586377]">
                              {item.worktree.branch}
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

      {/* 底部单一极简配对入口 */}
      <div className="border-t border-white/[0.06] px-2.5 py-2">
        <button
          type="button"
          onClick={onOpenPairingModal}
          className="flex w-full items-center justify-between rounded-md px-2 py-1.5 text-[11.5px] text-[#8592a6] transition hover:bg-white/[0.05] hover:text-[#e6ecf5]"
        >
          <span className="inline-flex items-center gap-2">
            <Chrome
              className={`h-3.5 w-3.5 ${
                extensionStatus.enabled ? 'text-amber-400' : 'text-[#647084]'
              }`}
            />
            <span>Chrome Design Mode</span>
          </span>
          <span
            className={`h-1.5 w-1.5 rounded-full ${
              extensionStatus.enabled ? 'bg-amber-400' : 'bg-emerald-400/80'
            }`}
          />
        </button>
      </div>
    </aside>
  );
}
