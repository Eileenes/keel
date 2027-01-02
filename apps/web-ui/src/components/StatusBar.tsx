// 底部 26px 极简桌面状态栏（仅保留 4 项核心实时读数，零多余徽章噪音）
import { Chrome, ShieldAlert, ShieldCheck } from 'lucide-react';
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
  onOpenPairingModal: () => void;
  onJumpTelemetry: () => void;
}

export function StatusBar({
  daemonInfo,
  memorySummary,
  costSummary,
  extensionStatus,
  listeningCount,
  onOpenPairingModal,
  onJumpTelemetry,
}: StatusBarProps) {
  const daemonRss =
    memorySummary?.daemon_rss_bytes ?? daemonInfo?.daemon_rss_bytes ?? 0;
  const totalRss =
    daemonRss + (memorySummary?.total_worktrees_rss_bytes ?? 0);

  return (
    <footer className="flex h-[26px] shrink-0 items-center justify-between gap-4 border-t border-white/[0.065] bg-[#0f1219] px-3.5 font-mono text-[10.5px] text-[#6d788b] select-none">
      {/* 左侧：零端口安全状态 + UDS 路径 */}
      <div className="flex min-w-0 items-center gap-3">
        <button
          type="button"
          onClick={onOpenPairingModal}
          className={`inline-flex items-center gap-1.5 transition hover:text-[#e6ecf5] ${
            extensionStatus.enabled
              ? 'text-amber-300'
              : listeningCount === 0
                ? 'text-emerald-400/90'
                : 'text-rose-400'
          }`}
          title={
            extensionStatus.enabled
              ? `Design Mode 网关运行中 (${extensionStatus.listen_addr ?? '127.0.0.1'})，点击管理配对或关闭`
              : daemonInfo
                ? `UDS: ${daemonInfo.socket_path} | PID ${daemonInfo.pid} | 运行 ${formatUptime(daemonInfo.uptime_sec)}`
                : '零端口本地 UDS 安全模式'
          }
        >
          {extensionStatus.enabled ? (
            <>
              <Chrome className="h-3 w-3" />
              <span>Design Mode 临时端口</span>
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

        <span className="hidden truncate text-[#4f596b] md:inline">
          {daemonInfo?.socket_path ?? '~/.keel/keel.sock'}
        </span>
      </div>

      {/* 右侧：Daemon 内存 · 总内存 · 累计花费 */}
      <div className="flex shrink-0 items-center gap-3.5">
        <button
          type="button"
          onClick={onJumpTelemetry}
          className="transition hover:text-[#dce4f0]"
          title="查看内存与成本明细"
        >
          Daemon {formatBytes(daemonRss)}
        </button>
        <span className="text-[#364052]">·</span>
        <button
          type="button"
          onClick={onJumpTelemetry}
          className="transition hover:text-[#dce4f0]"
        >
          总内存 {formatBytes(totalRss)}
        </button>
        <span className="text-[#364052]">·</span>
        <button
          type="button"
          onClick={onJumpTelemetry}
          className="text-[#b8c4d6] transition hover:text-white"
          title={
            costSummary
              ? `In ${formatTokens(costSummary.total_input_tokens)} · Out ${formatTokens(costSummary.total_output_tokens)} · Cache ${formatTokens(costSummary.total_cache_read_tokens)}`
              : '实时 Token / USD 成本'
          }
        >
          {formatUsd(costSummary?.total_cost_usd ?? 0)}
        </button>
      </div>
    </footer>
  );
}
