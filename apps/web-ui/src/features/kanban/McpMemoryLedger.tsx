// 真实物理内存 × Token 成本双维度账单条（默认单行极简收起态，点击展开精密明细表）
import { useState } from 'react';
import {
  ChevronDown,
  ChevronRight,
  Coins,
  Cpu,
  Layers,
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
  // 默认收起为单行高密度指标条，将主视口完整让位给 Worktree 工作区
  const [expanded, setExpanded] = useState(false);

  if (!summary) {
    return (
      <div className="flex h-10 items-center rounded-lg border border-white/[0.065] bg-[#12151b] px-3.5 text-[11.5px] text-zinc-500">
        正在采样进程树 RSS、MCP 实例与 Token 成本账单...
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
  const safeTotal = Math.max(totalRss, 1);
  const pctDaemon = (summary.daemon_rss_bytes / safeTotal) * 100;
  const pctAgent = (agentRss / safeTotal) * 100;
  const pctMcp = (mcpRss / safeTotal) * 100;
  const pctDev = (devServerRss / safeTotal) * 100;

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

  const hasDetailSection =
    summary.duplicate_mcp_groups.length > 0 || costSessions.length > 0;
  const safeTotalUsd = Math.max(totalCostUsd, 1e-6);

  return (
    <section className="overflow-hidden rounded-lg border border-white/[0.065] bg-[#12151b]">
      {/* 单行精密指标条 */}
      <div className="flex items-center justify-between gap-3 px-3.5 py-2">
        <div className="flex min-w-0 flex-wrap items-center gap-x-3.5 gap-y-1 text-[11.5px]">
          {/* 物理内存 + 迷你占比条 */}
          <div className="flex shrink-0 items-center gap-2">
            <Cpu className="h-3.5 w-3.5 text-zinc-500" />
            <span className="text-zinc-400">总 RSS</span>
            <span className="font-mono font-semibold text-zinc-100">
              {formatBytes(totalRss)}
            </span>
            <div
              className="hidden h-1.5 w-20 overflow-hidden rounded-full bg-white/[0.07] sm:flex"
              title={`Daemon ${formatBytes(summary.daemon_rss_bytes)} · Agent ${formatBytes(agentRss)} · MCP ${formatBytes(mcpRss)} · Dev ${formatBytes(devServerRss)}`}
            >
              <div style={{ width: `${pctDaemon}%` }} className="bg-zinc-400" />
              <div style={{ width: `${pctAgent}%` }} className="bg-emerald-400/90" />
              <div style={{ width: `${pctMcp}%` }} className="bg-amber-400/90" />
              <div style={{ width: `${pctDev}%` }} className="bg-sky-400/90" />
            </div>
            <span className="hidden font-mono text-[10.5px] text-zinc-500 2xl:inline">
              Agent {formatBytes(agentRss)} · MCP {formatBytes(mcpRss)} · Dev{' '}
              {formatBytes(devServerRss)}
            </span>
          </div>

          <span className="h-3.5 w-px shrink-0 bg-white/[0.08]" />

          {/* 实时费用与 Token 汇总 */}
          <div className="flex shrink-0 items-center gap-2">
            <Coins className="h-3.5 w-3.5 text-emerald-400/90" />
            <span className="text-zinc-400">总花费</span>
            <span className="font-mono font-semibold text-zinc-100">
              {formatUsd(totalCostUsd)}
            </span>
            <span className="hidden font-mono text-[10.5px] text-zinc-500 lg:inline">
              In {formatTokens(totalInputTokens)} · Out{' '}
              {formatTokens(totalOutputTokens)} · Cache{' '}
              <span className="text-emerald-400/80">
                {formatTokens(totalCacheReadTokens)}
              </span>
            </span>
          </div>

          {/* 重复 MCP 精简告警 */}
          {summary.duplicate_mcp_groups.length > 0 && (
            <>
              <span className="h-3.5 w-px shrink-0 bg-white/[0.08]" />
              <div className="flex shrink-0 items-center gap-1.5 text-[11px] text-amber-300/90">
                <Layers className="h-3.5 w-3.5 text-amber-400" />
                <span>
                  {summary.duplicate_mcp_groups.length} 组重复 MCP · 可省{' '}
                  <strong className="font-mono">{formatBytes(totalWastedMcp)}</strong>
                </span>
              </div>
            </>
          )}
        </div>

        {hasDetailSection && (
          <button
            type="button"
            onClick={() => setExpanded((prev) => !prev)}
            className="inline-flex shrink-0 items-center gap-1 whitespace-nowrap rounded-md px-2 py-1 text-[11px] text-zinc-400 transition hover:bg-white/[0.05] hover:text-zinc-200"
          >
            <span>{expanded ? '收起明细' : '账单明细'}</span>
            {expanded ? (
              <ChevronDown className="h-3.5 w-3.5" />
            ) : (
              <ChevronRight className="h-3.5 w-3.5" />
            )}
          </button>
        )}
      </div>

      {/* 展开明细：双列紧凑表格（Worktree 成本明细 + 重复 MCP 审计） */}
      {expanded && hasDetailSection && (
        <div className="grid gap-4 border-t border-white/[0.06] bg-[#0e1015] px-4 py-3 lg:grid-cols-2">
          {costSessions.length > 0 && (
            <div>
              <div className="mb-2 flex items-center justify-between text-[11px] font-medium text-zinc-400">
                <span>各会话 Token 与 USD 成本拆分</span>
                <span className="font-mono text-[10px] text-zinc-600">
                  {costSessions.length} 计费会话
                </span>
              </div>
              <div className="divide-y divide-white/[0.05] rounded-md border border-white/[0.06] bg-[#12151b]">
                {costSessions.map((cost) => {
                  const kindMeta = getAgentKindMeta(cost.agent_kind);
                  const wtName =
                    worktreeNameMap.get(cost.worktree_id) ?? cost.worktree_id;
                  const sharePct =
                    totalCostUsd > 0
                      ? Math.min(
                          100,
                          Math.round((cost.estimated_cost_usd / safeTotalUsd) * 100),
                        )
                      : 0;
                  return (
                    <div
                      key={cost.session_id}
                      className="flex items-center justify-between gap-3 px-3 py-2 text-[11.5px]"
                    >
                      <div className="min-w-0 flex-1">
                        <div className="flex items-center gap-2">
                          <span
                            className={`h-1.5 w-1.5 shrink-0 rounded-full ${kindMeta.dotClass}`}
                          />
                          <span className="truncate font-medium text-zinc-200">
                            {wtName}
                          </span>
                          <span className="font-mono text-[10px] text-zinc-500">
                            {kindMeta.shortLabel} · {getCostSourceLabel(cost.source)}
                          </span>
                        </div>
                        <div className="mt-0.5 pl-3.5 font-mono text-[10px] text-zinc-500">
                          In {formatTokens(cost.input_tokens)} · Out{' '}
                          {formatTokens(cost.output_tokens)} · Cache{' '}
                          {formatTokens(cost.cache_read_tokens)}
                        </div>
                      </div>
                      <div className="shrink-0 text-right font-mono">
                        <div className="text-xs font-semibold text-zinc-100">
                          {formatUsd(cost.estimated_cost_usd)}
                        </div>
                        <div className="text-[10px] text-zinc-500">{sharePct}%</div>
                      </div>
                    </div>
                  );
                })}
              </div>
            </div>
          )}

          {summary.duplicate_mcp_groups.length > 0 && (
            <div>
              <div className="mb-2 flex items-center justify-between text-[11px] font-medium text-zinc-400">
                <span>跨 Worktree 重复 MCP Server 实例审计</span>
                <span className="font-mono text-[10px] text-amber-400/90">
                  可节省 {formatBytes(totalWastedMcp)}
                </span>
              </div>
              <div className="divide-y divide-white/[0.05] rounded-md border border-white/[0.06] bg-[#12151b]">
                {summary.duplicate_mcp_groups.map((group) => (
                  <div
                    key={group.server_signature}
                    className="flex items-center justify-between gap-3 px-3 py-2 text-[11.5px]"
                  >
                    <div className="min-w-0 flex-1">
                      <code className="block truncate font-mono text-[11px] text-zinc-200">
                        {group.server_signature}
                      </code>
                      <div className="mt-0.5 flex flex-wrap items-center gap-1.5 font-mono text-[10px] text-zinc-500">
                        <span className="text-zinc-400">
                          {group.instance_count} 实例
                        </span>
                        <span>·</span>
                        <span>
                          {group.worktree_ids
                            .map((wtId) => worktreeNameMap.get(wtId) ?? wtId)
                            .join(', ')}
                        </span>
                      </div>
                    </div>
                    <div className="shrink-0 text-right font-mono">
                      <div className="text-xs text-zinc-200">
                        {formatBytes(group.total_rss_bytes)}
                      </div>
                      <div className="text-[10px] text-amber-400/90">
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
