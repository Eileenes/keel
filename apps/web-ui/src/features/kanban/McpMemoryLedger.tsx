// 内存 × 成本 × 重复 MCP 按需展开账单（纯中性炭黑极简表，默认由顶栏折叠收起）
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
  if (!summary) {
    return (
      <div className="keel-panel px-4 py-3 text-xs text-zinc-500">
        正在采样进程树内存、重复 MCP 实例与 Token 费用账单...
      </div>
    );
  }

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
  const worktreeNameMap = new Map<string, string>(
    worktrees.map((w) => [w.worktree.id, w.worktree.name]),
  );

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

  return (
    <section className="keel-panel overflow-hidden">
      {/* 汇总头 */}
      <div className="flex flex-wrap items-center justify-between gap-4 border-b border-white/[0.06] px-4 py-2.5 text-xs">
        <div className="flex flex-wrap items-center gap-x-4 gap-y-1">
          <div>
            <span className="text-zinc-500">总内存 </span>
            <span className="font-mono font-semibold text-zinc-100">
              {formatBytes(totalRss)}
            </span>
          </div>
          <span className="font-mono text-[11px] text-zinc-500">
            Daemon {formatBytes(summary.daemon_rss_bytes)} · Agent {formatBytes(agentRss)} · MCP{' '}
            {formatBytes(mcpRss)} · Dev {formatBytes(devServerRss)}
          </span>
        </div>

        <div className="flex flex-wrap items-center gap-x-4 gap-y-1 font-mono text-[11.5px]">
          <span className="font-semibold text-zinc-100">
            累计 {formatUsd(totalCostUsd)}
          </span>
          <span className="text-zinc-500">
            In {formatTokens(totalInputTokens)} · Out {formatTokens(totalOutputTokens)} · Cache{' '}
            {formatTokens(totalCacheReadTokens)}
          </span>
        </div>
      </div>

      {/* 双列明细表 */}
      <div className="grid gap-4 p-4 lg:grid-cols-2">
        <div>
          <div className="mb-2 flex items-center justify-between text-[11px] text-zinc-500">
            <span>各会话费用明细</span>
            <span className="font-mono text-zinc-600">{costSessions.length} 会话</span>
          </div>
          <div className="divide-y divide-white/[0.05] rounded-md border border-white/[0.06] bg-[#0e0e11]">
            {costSessions.map((cost) => {
              const kindMeta = getAgentKindMeta(cost.agent_kind);
              const wtName = worktreeNameMap.get(cost.worktree_id) ?? cost.worktree_id;
              return (
                <div
                  key={cost.session_id}
                  className="flex items-center justify-between gap-3 px-3 py-2 text-xs"
                >
                  <div className="min-w-0">
                    <div className="truncate font-medium text-zinc-200">{wtName}</div>
                    <div className="mt-0.5 font-mono text-[10.5px] text-zinc-500">
                      {kindMeta.shortLabel} · {getCostSourceLabel(cost.source)} · In{' '}
                      {formatTokens(cost.input_tokens)} / Out {formatTokens(cost.output_tokens)}
                    </div>
                  </div>
                  <div className="shrink-0 font-mono font-semibold text-zinc-100">
                    {formatUsd(cost.estimated_cost_usd)}
                  </div>
                </div>
              );
            })}
          </div>
        </div>

        <div>
          <div className="mb-2 flex items-center justify-between text-[11px] text-zinc-500">
            <span>重复 MCP Server 审计</span>
            {totalWastedMcp > 0 && (
              <span className="font-mono text-amber-300">
                可省 {formatBytes(totalWastedMcp)}
              </span>
            )}
          </div>
          {summary.duplicate_mcp_groups.length === 0 ? (
            <div className="rounded-md border border-white/[0.06] bg-[#0e0e11] px-3 py-4 text-center text-xs text-zinc-500">
              无重复 MCP 实例冗余
            </div>
          ) : (
            <div className="divide-y divide-white/[0.05] rounded-md border border-white/[0.06] bg-[#0e0e11]">
              {summary.duplicate_mcp_groups.map((group) => (
                <div
                  key={group.server_signature}
                  className="flex items-center justify-between gap-3 px-3 py-2 text-xs"
                >
                  <div className="min-w-0">
                    <code className="block truncate font-mono text-[11px] text-zinc-200">
                      {group.server_signature}
                    </code>
                    <div className="mt-0.5 truncate font-mono text-[10.5px] text-zinc-500">
                      {group.instance_count} 实例 ·{' '}
                      {group.worktree_ids
                        .map((wtId) => worktreeNameMap.get(wtId) ?? wtId)
                        .join(', ')}
                    </div>
                  </div>
                  <div className="shrink-0 text-right font-mono">
                    <div className="text-zinc-200">{formatBytes(group.total_rss_bytes)}</div>
                    <div className="text-[10.5px] text-amber-300/90">
                      可省 {formatBytes(group.wasted_rss_bytes)}
                    </div>
                  </div>
                </div>
              ))}
            </div>
          )}
        </div>
      </div>
    </section>
  );
}
