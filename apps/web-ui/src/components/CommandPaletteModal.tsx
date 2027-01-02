// Web 端轻量 Cmd+K 命令面板（统一深海黑曜石风格）
import { useEffect, useMemo, useState } from 'react';
import {
  Bot,
  Chrome,
  GitBranch,
  GitCompare,
  KanbanSquare,
  Moon,
  Search,
  Trophy,
} from 'lucide-react';
import { getAgentStateMeta } from '../lib/format';
import type { ViewTab, WorktreeListItem } from '../lib/types';

interface CommandPaletteModalProps {
  open: boolean;
  worktrees: WorktreeListItem[];
  onClose: () => void;
  onSelectTab: (tab: ViewTab) => void;
  onOpenDiff: (worktreeId: string) => void;
  onSuspendAllIdle: () => void;
  onOpenPairingModal: () => void;
}

interface PaletteEntry {
  id: string;
  group: string;
  title: string;
  subtitle?: string;
  shortcut?: string;
  dotClass?: string;
  icon: 'kanban' | 'diff' | 'race' | 'agent' | 'worktree' | 'moon' | 'chrome';
  run: () => void;
}

export function CommandPaletteModal({
  open,
  worktrees,
  onClose,
  onSelectTab,
  onOpenDiff,
  onSuspendAllIdle,
  onOpenPairingModal,
}: CommandPaletteModalProps) {
  const [query, setQuery] = useState('');
  const [selectedIndex, setSelectedIndex] = useState(0);

  const entries = useMemo<PaletteEntry[]>(() => {
    const base: PaletteEntry[] = [
      {
        id: 'nav-kanban',
        group: '视图',
        title: '工作区',
        subtitle: '查看并行 Worktree、内存与成本',
        shortcut: '1',
        icon: 'kanban',
        run: () => onSelectTab('kanban'),
      },
      {
        id: 'nav-diff',
        group: '视图',
        title: 'Diff 审阅与时光机',
        subtitle: '行内批注、零污染轮次快照、Commit 与 PR',
        shortcut: '2',
        icon: 'diff',
        run: () => onSelectTab('diff'),
      },
      {
        id: 'nav-race',
        group: '视图',
        title: '多 Agent 赛马',
        subtitle: '并排比对验收门禁、耗时、峰值内存与费用',
        shortcut: '3',
        icon: 'race',
        run: () => onSelectTab('race'),
      },
      {
        id: 'nav-agent',
        group: '视图',
        title: 'Personal Agent',
        subtitle: '双轨大脑、记忆文档、KeelDive 桌面与远程通道',
        shortcut: '4',
        icon: 'agent',
        run: () => onSelectTab('agent'),
      },
      {
        id: 'act-suspend-idle',
        group: '操作',
        title: '安全休眠全部空闲 Agent',
        subtitle: '自动跳过监听端口的 Dev Server',
        shortcut: '⇧⌘S',
        icon: 'moon',
        run: onSuspendAllIdle,
      },
      {
        id: 'act-design-mode',
        group: '操作',
        title: 'Chrome Design Mode 配对',
        subtitle: '按需开启 127.0.0.1 认证网关或关闭归零',
        icon: 'chrome',
        run: onOpenPairingModal,
      },
    ];

    const wtEntries: PaletteEntry[] = worktrees
      .filter((w) => w.worktree.status === 'active')
      .map((item) => {
        const meta = getAgentStateMeta(item.session?.state ?? 'idle');
        return {
          id: `wt-${item.worktree.id}`,
          group: 'Worktree',
          title: item.worktree.name,
          subtitle: item.worktree.branch,
          dotClass: meta.dotClass,
          icon: 'worktree',
          run: () => onOpenDiff(item.worktree.id),
        };
      });

    return [...base, ...wtEntries];
  }, [worktrees, onSelectTab, onOpenDiff, onSuspendAllIdle, onOpenPairingModal]);

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    if (!q) return entries;
    return entries.filter(
      (e) =>
        e.title.toLowerCase().includes(q) ||
        (e.subtitle?.toLowerCase().includes(q) ?? false) ||
        e.group.toLowerCase().includes(q),
    );
  }, [entries, query]);

  useEffect(() => {
    if (open) {
      setQuery('');
      setSelectedIndex(0);
    }
  }, [open]);

  useEffect(() => {
    setSelectedIndex((prev) => Math.min(prev, Math.max(0, filtered.length - 1)));
  }, [filtered.length]);

  if (!open) return null;

  const renderIcon = (kind: PaletteEntry['icon']) => {
    const cls = 'h-3.5 w-3.5 shrink-0 text-[#7e8a9e]';
    switch (kind) {
      case 'kanban':
        return <KanbanSquare className={cls} />;
      case 'diff':
        return <GitCompare className={cls} />;
      case 'race':
        return <Trophy className={cls} />;
      case 'agent':
        return <Bot className={cls} />;
      case 'moon':
        return <Moon className={cls} />;
      case 'chrome':
        return <Chrome className={cls} />;
      case 'worktree':
        return <GitBranch className={cls} />;
    }
  };

  return (
    <div
      className="fixed inset-0 z-50 flex items-start justify-center bg-black/60 pt-[14vh] backdrop-blur-[2px]"
      onClick={onClose}
    >
      <div
        className="w-full max-w-lg overflow-hidden rounded-xl border border-white/[0.11] bg-[#141821] shadow-2xl"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center gap-2.5 border-b border-white/[0.07] px-3.5 py-2.5">
          <Search className="h-4 w-4 text-[#647084]" />
          <input
            type="text"
            autoFocus
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'Escape') {
                e.preventDefault();
                onClose();
              } else if (e.key === 'ArrowDown') {
                e.preventDefault();
                setSelectedIndex((i) => Math.min(filtered.length - 1, i + 1));
              } else if (e.key === 'ArrowUp') {
                e.preventDefault();
                setSelectedIndex((i) => Math.max(0, i - 1));
              } else if (e.key === 'Enter' && filtered[selectedIndex]) {
                e.preventDefault();
                filtered[selectedIndex].run();
                onClose();
              }
            }}
            placeholder="搜索命令、视图或分支..."
            className="flex-1 bg-transparent text-[13px] text-[#f1f5f9] placeholder:text-[#5b6578] outline-none"
          />
          <span className="keel-kbd">ESC</span>
        </div>

        <div className="max-h-80 overflow-y-auto py-1.5">
          {filtered.length === 0 ? (
            <div className="px-4 py-8 text-center text-xs text-[#647084]">
              未找到匹配项
            </div>
          ) : (
            filtered.map((entry, idx) => {
              const active = idx === selectedIndex;
              return (
                <button
                  key={entry.id}
                  type="button"
                  onMouseEnter={() => setSelectedIndex(idx)}
                  onClick={() => {
                    entry.run();
                    onClose();
                  }}
                  className={`flex w-full items-center justify-between gap-3 px-3.5 py-2 text-left transition ${
                    active ? 'bg-sky-500/[0.12]' : 'hover:bg-white/[0.04]'
                  }`}
                >
                  <div className="flex min-w-0 items-center gap-2.5">
                    {entry.dotClass ? (
                      <span className={`h-2 w-2 shrink-0 rounded-full ${entry.dotClass}`} />
                    ) : (
                      renderIcon(entry.icon)
                    )}
                    <div className="min-w-0">
                      <div className="truncate text-xs font-medium text-[#e6ecf5]">
                        {entry.title}
                      </div>
                      {entry.subtitle && (
                        <div className="truncate font-mono text-[10.5px] text-[#6d788b]">
                          {entry.subtitle}
                        </div>
                      )}
                    </div>
                  </div>
                  <div className="flex shrink-0 items-center gap-2">
                    <span className="text-[10.5px] text-[#586377]">{entry.group}</span>
                    {entry.shortcut && <span className="keel-kbd">{entry.shortcut}</span>}
                  </div>
                </button>
              );
            })
          )}
        </div>
      </div>
    </div>
  );
}
