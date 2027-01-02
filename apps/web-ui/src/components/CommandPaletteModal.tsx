// Web 端轻量 Cmd+K 命令面板（在浏览器独立预览或 Web 模式下提供 Orca/Linear 级键盘快跳体验）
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
        group: '工作台视图',
        title: '切换到工作区看板',
        subtitle: '查看所有并行 Agent Worktree、内存与费用账单',
        shortcut: '1',
        icon: 'kanban',
        run: () => onSelectTab('kanban'),
      },
      {
        id: 'nav-diff',
        group: '工作台视图',
        title: '切换到红笔 Diff 审阅与时光机',
        subtitle: '行内红笔批注、零污染轮次快照、一键 PR/CI',
        shortcut: '2',
        icon: 'diff',
        run: () => onSelectTab('diff'),
      },
      {
        id: 'nav-race',
        group: '工作台视图',
        title: '切换到多 Agent 赛马评审台',
        subtitle: '并排比对验收门禁、耗时、峰值 RSS 与 USD 成本',
        shortcut: '3',
        icon: 'race',
        run: () => onSelectTab('race'),
      },
      {
        id: 'nav-agent',
        group: '工作台视图',
        title: '打开 Personal Agent & KeelDive 控制台',
        subtitle: '双轨大脑、SOUL/MEMORY、定时巡逻、远程通道与原生桌面操作',
        shortcut: '4',
        icon: 'agent',
        run: () => onSelectTab('agent'),
      },
      {
        id: 'act-suspend-idle',
        group: '快捷操作',
        title: '安全休眠全部空闲 Agent',
        subtitle: '自动跳过监听端口的 Dev Server 并回收冗余内存',
        shortcut: '⇧⌘S',
        icon: 'moon',
        run: onSuspendAllIdle,
      },
      {
        id: 'act-design-mode',
        group: '快捷操作',
        title: '管理 Chrome Design Mode 伴侣配对网关',
        subtitle: '按需开启 127.0.0.1 认证网关或关闭回归 0 端口',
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
          group: '跳转到 Worktree Diff',
          title: item.worktree.name,
          subtitle: `${item.worktree.branch} · :${item.worktree.allocated_port}`,
          dotClass: meta.dotClass,
          icon: 'worktree',
          run: () => onOpenDiff(item.worktree.id),
        };
      });

    return [...base, ...wtEntries];
  }, [
    worktrees,
    onSelectTab,
    onOpenDiff,
    onSuspendAllIdle,
    onOpenPairingModal,
  ]);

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
    const cls = 'h-3.5 w-3.5 shrink-0 text-zinc-400';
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
        className="w-full max-w-lg overflow-hidden rounded-xl border border-white/[0.12] bg-[#14171d] shadow-2xl"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center gap-2.5 border-b border-white/[0.07] px-3.5 py-2.5">
          <Search className="h-4 w-4 text-zinc-500" />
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
            placeholder="输入命令、视图或 Worktree 分支名..."
            className="flex-1 bg-transparent text-[13px] text-zinc-100 placeholder:text-zinc-500 outline-none"
          />
          <span className="keel-kbd">ESC</span>
        </div>

        <div className="max-h-80 overflow-y-auto py-1.5">
          {filtered.length === 0 ? (
            <div className="px-4 py-8 text-center text-xs text-zinc-500">
              未找到匹配的命令或 Worktree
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
                    active ? 'bg-white/[0.08]' : 'hover:bg-white/[0.04]'
                  }`}
                >
                  <div className="flex min-w-0 items-center gap-2.5">
                    {entry.dotClass ? (
                      <span
                        className={`h-2 w-2 shrink-0 rounded-full ${entry.dotClass}`}
                      />
                    ) : (
                      renderIcon(entry.icon)
                    )}
                    <div className="min-w-0">
                      <div className="truncate text-xs font-medium text-zinc-100">
                        {entry.title}
                      </div>
                      {entry.subtitle && (
                        <div className="truncate font-mono text-[10.5px] text-zinc-500">
                          {entry.subtitle}
                        </div>
                      )}
                    </div>
                  </div>
                  <div className="flex shrink-0 items-center gap-2">
                    <span className="text-[10px] text-zinc-600">{entry.group}</span>
                    {entry.shortcut && (
                      <span className="keel-kbd">{entry.shortcut}</span>
                    )}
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
