// 底部 26px 桌面 IDE 精密状态栏（承接全局安全、RSS、重复 MCP 与 USD 成本，解放顶部工具栏）
import {
  Chrome,
  Coins,
  Cpu,
  Layers,
  Radar,
  ShieldAlert,
  ShieldCheck,
} from 'lucide-react';
import {
  formatBytes,
  formatTokens,
  formatUptime,
  formatUsd,
} from '../lib/format';
import type {
  CostSummary,
  DaemonInfo,
  ExtensionGatewayStatus,
  GlobalMemorySummary,
} from '../lib/types';

interface StatusBarProps {
  daemonInfo: DaemonInfo | null;
  memorySummary: GlobalMemorySummary | null;
  costSummary: CostSummary | null;
  extensionStatus: ExtensionGatewayStatus;
  listeningCount: number;
  conflictCount: number;
  isMockMode: boolean;
  onOpenPairingModal: () => void;
  onJumpTelemetry: () => void;
}

export function StatusBar({
  daemonInfo,
  memorySummary,
  costSummary,
  extensionStatus,
  listeningCount,
  conflictCount,
  isMockMode,
  onOpenPairingModal,
  onJumpTelemetry,
}: StatusBarProps) {
  const daemonRss =
    memorySummary?.daemon_rss_bytes ?? daemonInfo?.daemon_rss_bytes ?? 0;
  const totalRss =
    daemonRss + (memorySummary?.total_worktrees_rss_bytes ?? 0);
  const dupMcpCount = memorySummary?.duplicate_mcp_groups.length ?? 0;
  const wastedMcpBytes =
    memorySummary?.duplicate_mcp_groups.reduce(
      (acc, g) => acc + g.wasted_rss_bytes,
      0,
    ) ?? 0;

  return (
    <footer className="flex h-[26px] shrink-0 items-center justify-between gap-4 border-t border-white/[0.065] bg-[#101216] px-3 font-mono text-[10.5px] text-zinc-400 select-none">
      {/* 左侧：零端口安全状态 + UDS Socket + 冲突计数 */}
      <div className="flex min-w-0 items-center gap-3">
        <button
          type="button"
          onClick={onOpenPairingModal}
          className={`inline-flex items-center gap-1.5 rounded px-1.5 py-0.5 transition hover:bg-white/[0.06] ${
            extensionStatus.enabled
              ? 'text-amber-300'
              : listeningCount === 0
                ? 'text-emerald-400'
                : 'text-rose-400'
          }`}
          title={
            extensionStatus.enabled
              ? `Design Mode 网关运行中 (${extensionStatus.listen_addr ?? '127.0.0.1'})，点击管理配对或关闭回零`
              : daemonInfo
                ? `UDS: ${daemonInfo.socket_path} | PID ${daemonInfo.pid} | 运行 ${formatUptime(daemonInfo.uptime_sec)} | 点击配置 Chrome Design Mode`
                : 'UDS 零监听端口安全模式（点击配置 Chrome Design Mode）'
          }
        >
          {extensionStatus.enabled ? (
            <>
              <Chrome className="h-3 w-3" />
              <span>Design Mode · {Math.max(1, listeningCount)} 临时端口</span>
            </>
          ) : listeningCount === 0 ? (
            <>
              <ShieldCheck className="h-3 w-3" />
              <span>0 监听端口</span>
            </>
          ) : (
            <>
              <ShieldAlert className="h-3 w-3" />
              <span>{listeningCount} 监听端口</span>
            </>
          )}
        </button>

        <span className="hidden truncate text-zinc-600 md:inline">
          {daemonInfo?.socket_path ?? '~/.keel/keel.sock'}
        </span>

        {conflictCount > 0 && (
          <button
            type="button"
            onClick={onJumpTelemetry}
            className="inline-flex items-center gap-1 rounded px-1.5 py-0.5 text-rose-300/90 transition hover:bg-white/[0.06]"
          >
            <Radar className="h-3 w-3 text-rose-400" />
            <span>{conflictCount} 文件撞车</span>
          </button>
        )}
      </div>

      {/* 右侧：Daemon RSS + 总 RSS + 重复 MCP + 实时 USD 费用 + 模式标签 */}
      <div className="flex shrink-0 items-center gap-3">
        <button
          type="button"
          onClick={onJumpTelemetry}
          className="inline-flex items-center gap-1.5 rounded px-1.5 py-0.5 text-zinc-400 transition hover:bg-white/[0.06] hover:text-zinc-200"
          title="查看真实进程树 RSS 与 MCP 账单"
        >
          <Cpu className="h-3 w-3 text-zinc-500" />
          <span>Daemon {formatBytes(daemonRss)}</span>
          <span className="text-zinc-600">·</span>
          <span>总 RSS {formatBytes(totalRss)}</span>
        </button>

        {dupMcpCount > 0 && (
          <button
            type="button"
            onClick={onJumpTelemetry}
            className="hidden items-center gap-1 rounded px-1.5 py-0.5 text-amber-300/90 transition hover:bg-white/[0.06] sm:inline-flex"
            title="跨 Worktree 重复拉起的 MCP Server 实例"
          >
            <Layers className="h-3 w-3 text-amber-400" />
            <span>
              重复 MCP {dupMcpCount}（可省 {formatBytes(wastedMcpBytes)}）
            </span>
          </button>
        )}

        <button
          type="button"
          onClick={onJumpTelemetry}
          className="inline-flex items-center gap-1 rounded px-1.5 py-0.5 text-zinc-200 transition hover:bg-white/[0.06]"
          title={
            costSummary
              ? `累计费用 ${formatUsd(costSummary.total_cost_usd)} | In ${formatTokens(costSummary.total_input_tokens)} · Out ${formatTokens(costSummary.total_output_tokens)} · Cache ${formatTokens(costSummary.total_cache_read_tokens)}`
              : '实时 Token / USD 成本账单'
          }
        >
          <Coins className="h-3 w-3 text-emerald-400/90" />
          <span>{formatUsd(costSummary?.total_cost_usd ?? 0)}</span>
        </button>

        {isMockMode && (
          <span className="rounded bg-white/[0.05] px-1.5 py-0.5 text-[10px] text-zinc-500">
            Mock
          </span>
        )}
      </div>
    </footer>
  );
}
