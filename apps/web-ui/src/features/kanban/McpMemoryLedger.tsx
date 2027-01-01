// 真实物理内存 × Token 成本双维度账单横幅组件
import { useState } from 'react';
import {
  ChevronDown,
  ChevronRight,
  Coins,
  Cpu,
  Layers,
  ServerCrash,
  Sparkles,
} from 'lucide-react';
import {
  formatBytes,
  formatTokens,
  formatUsd,
  getAgentKindMeta,
  getCostSourceLabel,
} from '../../lib/format';
import type {
  CostSummary,
  GlobalMemorySummary,
  WorktreeListItem,
} from '../../lib/types';

interface McpMemoryLedgerProps {
  summary: GlobalMemorySummary | null;
  costSummary: CostSummary | null;
  worktrees: WorktreeListItem[];
}

export function McpMemoryLedger({
  summary,
  costSummary,
  worktrees,
}: McpMemoryLedgerProps) {
  const [expanded, setExpanded] = useState(true);

  if (!summary) {
    return (
      <div className="rounded-xl border border-zinc-800/80 bg-zinc-900/50 px-4 py-3 text-xs text-zinc-500">
        正在采样进程树 RSS、MCP 实例与 Token 成本账单...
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

  // 汇总成本数据（若 costSummary 尚未到达，从 worktrees[].cost 兜底聚合）
  const costSessions =
    costSummary?.sessions ??
    worktrees
      .map((w) => w.cost)
      .filter((c): c is NonNullable<typeof c> => Boolean(c));
  const totalCostUsd =
    costSummary?.total_cost_usd ??
    costSessions.reduce((acc, s) => acc + s.estimated_cost_usd, 0);
  const totalInputTokens =
    costSummary?.total_input_tokens ??
    costSessions.reduce((acc, s) => acc + s.input_tokens, 0);
  const totalOutputTokens =
    costSummary?.total_output_tokens ??
    costSessions.reduce((acc, s) => acc + s.output_tokens, 0);
  const totalCacheReadTokens =
    costSummary?.total_cache_read_tokens ??
    costSessions.reduce((acc, s) => acc + s.cache_read_tokens, 0);

  const hasDetailSection =
    summary.duplicate_mcp_groups.length > 0 || costSessions.length > 0;
  const safeTotalUsd = Math.max(totalCostUsd, 1e-6);

  return (
    <section className="rounded-xl border border-zinc-800/90 bg-zinc-900/60 backdrop-blur-sm">
      <div className="flex flex-wrap items-center justify-between gap-4 px-4 py-3">
        <div className="flex items-center gap-3">
          <div className="flex h-8 w-8 items-center justify-center rounded-lg border border-zinc-700/70 bg-zinc-800/80 text-zinc-200">
            <Cpu className="h-4 w-4 text-emerald-400" />
          </div>
          <div>
            <div className="flex flex-wrap items-center gap-2">
              <h2 className="text-xs font-semibold tracking-wide text-zinc-100">
                真实内存 × Token 成本双维度账单
              </h2>
              <span className="rounded border border-zinc-700/80 bg-zinc-800/80 px-1.5 py-0.5 font-mono text-[10px] text-zinc-300">
                物理内存 {formatBytes(totalRss)}
              </span>
              <span className="inline-flex items-center gap-1 rounded border border-emerald-500/35 bg-emerald-500/12 px-1.5 py-0.5 font-mono text-[10px] font-semibold text-emerald-200">
                <Coins className="h-3 w-3 text-emerald-400" />
                总花费 {formatUsd(totalCostUsd)}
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

            <div className="mt-1 flex flex-wrap items-center gap-x-4 gap-y-1 text-[11px] text-zinc-400">
              <span>
                Input Tokens:{' '}
                <strong className="font-mono text-zinc-200">
                  {formatTokens(totalInputTokens)}
                </strong>
              </span>
              <span>
                Output Tokens:{' '}
                <strong className="font-mono text-zinc-200">
                  {formatTokens(totalOutputTokens)}
                </strong>
              </span>
              <span>
                Cache Read:{' '}
                <strong className="font-mono text-emerald-300">
                  {formatTokens(totalCacheReadTokens)}
                </strong>
              </span>
              <span>
                计费会话:{' '}
                <strong className="font-mono text-zinc-200">
                  {costSessions.length}
                </strong>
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

          {hasDetailSection && (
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

      {/* 全局物理内存堆叠占比条 */}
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

      {/* 展开明细：各 Worktree Token / USD 成本拆分 + 重复 MCP Server 实例明细 */}
      {expanded && hasDetailSection && (
        <div className="space-y-3 border-t border-zinc-800/80 bg-zinc-950/40 px-4 py-3">
          {costSessions.length > 0 && (
            <div className="space-y-2">
              <div className="flex items-center justify-between text-[11px] font-medium text-zinc-400">
                <span className="inline-flex items-center gap-1.5 text-zinc-300">
                  <Coins className="h-3.5 w-3.5 text-emerald-400" />
                  各 Worktree / 会话 Token 与 USD 成本拆分
                </span>
                <span className="font-mono text-[10px] text-zinc-500">
                  按会话实时单调累计
                </span>
              </div>
              <div className="grid gap-2 md:grid-cols-2 xl:grid-cols-3">
                {costSessions.map((cost) => {
                  const kindMeta = getAgentKindMeta(cost.agent_kind);
                  const wtName =
                    worktreeNameMap.get(cost.worktree_id) ?? cost.worktree_id;
                  const sharePct =
                    totalCostUsd > 0
                      ? Math.min(100, Math.round((cost.estimated_cost_usd / safeTotalUsd) * 100))
                      : 0;
                  return (
                    <div
                      key={cost.session_id}
                      className="rounded-lg border border-zinc-800 bg-zinc-900/75 px-3 py-2"
                    >
                      <div className="flex items-center justify-between gap-2">
                        <div className="min-w-0 flex-1">
                          <div className="flex items-center gap-1.5">
                            <span className="truncate text-xs font-medium text-zinc-200">
                              {wtName}
                            </span>
                            <span
                              className={`shrink-0 rounded border px-1.5 py-0.2 text-[10px] font-medium ${kindMeta.badgeClass}`}
                            >
                              {kindMeta.label}
                            </span>
                          </div>
                          <div className="mt-0.5 flex flex-wrap items-center gap-1.5 font-mono text-[10px] text-zinc-500">
                            <span>{getCostSourceLabel(cost.source)}</span>
                            {cost.model_hint && (
                              <span className="truncate text-zinc-400">
                                · {cost.model_hint}
                              </span>
                            )}
                          </div>
                        </div>
                        <div className="shrink-0 text-right">
                          <div className="font-mono text-xs font-semibold text-emerald-300">
                            {formatUsd(cost.estimated_cost_usd)}
                          </div>
                          <div className="font-mono text-[10px] text-zinc-500">
                            {sharePct}%
                          </div>
                        </div>
                      </div>

                      <div className="mt-2 grid grid-cols-3 gap-1.5 font-mono text-[10px]">
                        <div className="rounded bg-zinc-950/75 px-1.5 py-1 text-zinc-400">
                          In{' '}
                          <span className="font-semibold text-zinc-200">
                            {formatTokens(cost.input_tokens)}
                          </span>
                        </div>
                        <div className="rounded bg-zinc-950/75 px-1.5 py-1 text-zinc-400">
                          Out{' '}
                          <span className="font-semibold text-zinc-200">
                            {formatTokens(cost.output_tokens)}
                          </span>
                        </div>
                        <div className="rounded bg-zinc-950/75 px-1.5 py-1 text-zinc-400">
                          Cache{' '}
                          <span className="font-semibold text-emerald-300">
                            {formatTokens(cost.cache_read_tokens)}
                          </span>
                        </div>
                      </div>
                    </div>
                  );
                })}
              </div>
            </div>
          )}

          {summary.duplicate_mcp_groups.length > 0 && (
            <div className="space-y-2">
              <div className="flex items-center gap-1.5 text-[11px] font-medium text-amber-300">
                <Layers className="h-3.5 w-3.5" />
                跨 Worktree 重复 MCP Server 实例审计
              </div>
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
        </div>
      )}
    </section>
  );
}
