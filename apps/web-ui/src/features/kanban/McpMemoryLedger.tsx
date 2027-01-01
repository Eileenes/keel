// 全局真实内存与重复 MCP Server 账单横幅组件
import { useState } from 'react';
import {
  ChevronDown,
  ChevronRight,
  Cpu,
  Layers,
  ServerCrash,
  Sparkles,
} from 'lucide-react';
import { formatBytes } from '../../lib/format';
import type { GlobalMemorySummary, WorktreeListItem } from '../../lib/types';

interface McpMemoryLedgerProps {
  summary: GlobalMemorySummary | null;
  worktrees: WorktreeListItem[];
}

export function McpMemoryLedger({ summary, worktrees }: McpMemoryLedgerProps) {
  const [expanded, setExpanded] = useState(true);

  if (!summary) {
    return (
      <div className="rounded-xl border border-zinc-800/80 bg-zinc-900/50 px-4 py-3 text-xs text-zinc-500">
        正在采样进程树 RSS 与 MCP 实例账单...
      </div>
    );
  }

  // 汇总各分类 RSS（Agent / MCP / DevServer）
  let agentRss = 0;
  let mcpRss = 0;
  let devServerRss = 0;
  for (const item of worktrees) {
    if (item.worktree.status !== 'active') continue;
    if (item.metrics) {
      agentRss += item.metrics.agent_rss_bytes;
      mcpRss += item.metrics.mcp_rss_bytes;
      devServerRss += item.metrics.dev_server_rss_bytes;
    } else if (item.session) {
      agentRss += item.session.last_rss_bytes;
    }
  }

  const totalRss = summary.daemon_rss_bytes + summary.total_worktrees_rss_bytes;
  const totalWastedMcp = summary.duplicate_mcp_groups.reduce(
    (acc, g) => acc + g.wasted_rss_bytes,
    0,
  );
  const safeTotal = Math.max(totalRss, 1);
  const pctDaemon = (summary.daemon_rss_bytes / safeTotal) * 100;
  const pctAgent = (agentRss / safeTotal) * 100;
  const pctMcp = (mcpRss / safeTotal) * 100;
  const pctDev = (devServerRss / safeTotal) * 100;

  const worktreeNameMap = new Map<string, string>(
    worktrees.map((w) => [w.worktree.id, w.worktree.name]),
  );

  return (
    <section className="rounded-xl border border-zinc-800/90 bg-zinc-900/60 backdrop-blur-sm">
      <div className="flex flex-wrap items-center justify-between gap-4 px-4 py-3">
        <div className="flex items-center gap-3">
          <div className="flex h-8 w-8 items-center justify-center rounded-lg border border-zinc-700/70 bg-zinc-800/80 text-zinc-200">
            <Cpu className="h-4 w-4 text-emerald-400" />
          </div>
          <div>
            <div className="flex items-center gap-2">
              <h2 className="text-xs font-semibold tracking-wide text-zinc-100">
                全局物理内存与 MCP 重复账单
              </h2>
              <span className="rounded border border-zinc-700/80 bg-zinc-800/80 px-1.5 py-0.5 font-mono text-[10px] text-zinc-300">
                总计 {formatBytes(totalRss)}
              </span>
            </div>
            <div className="mt-1 flex flex-wrap items-center gap-x-4 gap-y-1 text-[11px] text-zinc-400">
              <span className="inline-flex items-center gap-1.5">
                <span className="h-2 w-2 rounded-full bg-zinc-400" />
                Daemon RSS:{' '}
                <strong className="font-mono text-zinc-200">
                  {formatBytes(summary.daemon_rss_bytes)}
                </strong>
              </span>
              <span className="inline-flex items-center gap-1.5">
                <span className="h-2 w-2 rounded-full bg-emerald-400" />
                Agent 主进程:{' '}
                <strong className="font-mono text-zinc-200">{formatBytes(agentRss)}</strong>
              </span>
              <span className="inline-flex items-center gap-1.5">
                <span className="h-2 w-2 rounded-full bg-amber-400" />
                MCP 子进程:{' '}
                <strong className="font-mono text-zinc-200">{formatBytes(mcpRss)}</strong>
              </span>
              <span className="inline-flex items-center gap-1.5">
                <span className="h-2 w-2 rounded-full bg-sky-400" />
                Dev Server:{' '}
                <strong className="font-mono text-zinc-200">{formatBytes(devServerRss)}</strong>
              </span>
            </div>
          </div>
        </div>

        <div className="flex items-center gap-3">
          {summary.duplicate_mcp_groups.length > 0 ? (
            <div className="flex items-center gap-2 rounded-lg border border-amber-500/30 bg-amber-500/10 px-3 py-1.5 text-xs">
              <ServerCrash className="h-3.5 w-3.5 text-amber-400" />
              <span className="text-amber-200">
                发现 {summary.duplicate_mcp_groups.length} 组重复 MCP Server，可节省{' '}
                <strong className="font-mono text-amber-300">
                  {formatBytes(totalWastedMcp)}
                </strong>
              </span>
            </div>
          ) : (
            <div className="flex items-center gap-1.5 rounded-lg border border-emerald-500/25 bg-emerald-500/10 px-2.5 py-1 text-xs text-emerald-300">
              <Sparkles className="h-3.5 w-3.5" />
              <span>无重复 MCP 冗余实例</span>
            </div>
          )}

          {summary.duplicate_mcp_groups.length > 0 && (
            <button
              type="button"
              onClick={() => setExpanded((prev) => !prev)}
              className="inline-flex items-center gap-1 rounded-md border border-zinc-700/80 bg-zinc-800/70 px-2.5 py-1 text-xs text-zinc-300 transition hover:border-zinc-600 hover:bg-zinc-800 hover:text-zinc-100"
            >
              {expanded ? (
                <>
                  <span>收起账单</span>
                  <ChevronDown className="h-3.5 w-3.5" />
                </>
              ) : (
                <>
                  <span>展开账单</span>
                  <ChevronRight className="h-3.5 w-3.5" />
                </>
              )}
            </button>
          )}
        </div>
      </div>

      {/* 全局堆叠占比条 */}
      <div className="px-4 pb-3">
        <div className="flex h-1.5 w-full overflow-hidden rounded-full bg-zinc-800">
          <div
            style={{ width: `${pctDaemon}%` }}
            className="bg-zinc-400 transition-all duration-300"
            title={`Daemon RSS: ${formatBytes(summary.daemon_rss_bytes)}`}
          />
          <div
            style={{ width: `${pctAgent}%` }}
            className="bg-emerald-500 transition-all duration-300"
            title={`Agent RSS: ${formatBytes(agentRss)}`}
          />
          <div
            style={{ width: `${pctMcp}%` }}
            className="bg-amber-400 transition-all duration-300"
            title={`MCP RSS: ${formatBytes(mcpRss)}`}
          />
          <div
            style={{ width: `${pctDev}%` }}
            className="bg-sky-400 transition-all duration-300"
            title={`Dev Server RSS: ${formatBytes(devServerRss)}`}
          />
        </div>
      </div>

      {/* 重复 MCP Server 实例明细列表 */}
      {expanded && summary.duplicate_mcp_groups.length > 0 && (
        <div className="border-t border-zinc-800/80 bg-zinc-950/40 px-4 py-2.5">
          <div className="grid gap-2 md:grid-cols-2">
            {summary.duplicate_mcp_groups.map((group) => (
              <div
                key={group.server_signature}
                className="flex items-center justify-between gap-3 rounded-lg border border-zinc-800 bg-zinc-900/70 px-3 py-2"
              >
                <div className="min-w-0 flex-1">
                  <div className="flex items-center gap-2">
                    <Layers className="h-3.5 w-3.5 shrink-0 text-amber-400" />
                    <code className="truncate font-mono text-[11px] text-zinc-200">
                      {group.server_signature}
                    </code>
                  </div>
                  <div className="mt-1 flex flex-wrap items-center gap-1.5 text-[10px] text-zinc-400">
                    <span className="rounded bg-zinc-800 px-1.5 py-0.5 font-mono text-zinc-300">
                      {group.instance_count} 实例并行
                    </span>
                    {group.worktree_ids.map((wtId) => (
                      <span
                        key={wtId}
                        className="rounded border border-zinc-800 bg-zinc-950/70 px-1.5 py-0.5 font-mono text-zinc-400"
                      >
                        {worktreeNameMap.get(wtId) ?? wtId}
                      </span>
                    ))}
                  </div>
                </div>
                <div className="shrink-0 text-right">
                  <div className="font-mono text-xs text-zinc-300">
                    {formatBytes(group.total_rss_bytes)}
                  </div>
                  <div className="font-mono text-[10px] text-amber-400">
                    可省 {formatBytes(group.wasted_rss_bytes)}
                  </div>
                </div>
              </div>
            ))}
          </div>
        </div>
      )}
    </section>
  );
}
