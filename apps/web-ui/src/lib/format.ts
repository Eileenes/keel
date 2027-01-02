// Keel 前端格式化与克制语义映射工具（Mira/Orca 桌面 IDE 低饱和度配色体系）
import type {
  AgentKind,
  AgentState,
  AnnotationStatus,
  CostSource,
  VerifyStatus,
} from './types';

/** 格式化字节数为人类可读的 B / KB / MB / GB */
export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) {
    return '0 MB';
  }
  const units = ['B', 'KB', 'MB', 'GB', 'TB'];
  let idx = 0;
  let value = bytes;
  while (value >= 1024 && idx < units.length - 1) {
    value /= 1024;
    idx += 1;
  }
  const digits = idx >= 3 ? 2 : 0;
  return `${value.toFixed(digits)} ${units[idx]}`;
}

/** 格式化为更紧凑的侧边栏字节串（例如 312M / 1.33G） */
export function formatBytesCompact(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) {
    return '0M';
  }
  if (bytes >= 1024 * 1024 * 1024) {
    return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)}G`;
  }
  if (bytes >= 1024 * 1024) {
    return `${Math.round(bytes / (1024 * 1024))}M`;
  }
  return `${Math.round(bytes / 1024)}K`;
}

/** 格式化毫秒耗时（ms / s / m） */
export function formatDuration(ms: number): string {
  if (!Number.isFinite(ms) || ms < 0) {
    return '0 ms';
  }
  if (ms < 1000) {
    return `${Math.round(ms)} ms`;
  }
  const sec = ms / 1000;
  if (sec < 60) {
    return `${sec.toFixed(1)}s`;
  }
  const minutes = Math.floor(sec / 60);
  const remSec = Math.round(sec % 60);
  return `${minutes}m ${remSec}s`;
}

/** 格式化守护进程运行时长（秒） */
export function formatUptime(seconds: number): string {
  if (!Number.isFinite(seconds) || seconds < 0) {
    return '0s';
  }
  if (seconds < 60) {
    return `${Math.floor(seconds)}s`;
  }
  const mins = Math.floor(seconds / 60);
  if (mins < 60) {
    return `${mins}m`;
  }
  const hours = Math.floor(mins / 60);
  const remMins = mins % 60;
  return `${hours}h ${remMins}m`;
}

/** 格式化 Unix 毫秒时间戳为中文相对时间 */
export function formatRelativeTime(tsMs: number): string {
  const diff = Math.max(0, Date.now() - tsMs);
  const sec = Math.floor(diff / 1000);
  if (sec < 10) return '刚刚';
  if (sec < 60) return `${sec} 秒前`;
  const min = Math.floor(sec / 60);
  if (min < 60) return `${min} 分钟前`;
  const hr = Math.floor(min / 60);
  if (hr < 24) return `${hr} 小时前`;
  const days = Math.floor(hr / 24);
  return `${days} 天前`;
}

/** 格式化 Token 数为紧凑可读串（例如 `12.4k`、`1.20m`、`850`） */
export function formatTokens(n: number | null | undefined): string {
  if (n === null || n === undefined || !Number.isFinite(n) || n <= 0) {
    return '0';
  }
  if (n >= 1_000_000) {
    return `${(n / 1_000_000).toFixed(2)}m`;
  }
  if (n >= 1_000) {
    return `${(n / 1_000).toFixed(1).replace(/\.0$/, '')}k`;
  }
  return `${Math.round(n)}`;
}

/** 格式化美元成本（例如 `$0.185`、`$1.42`、`$0.00`） */
export function formatUsd(v: number | null | undefined): string {
  if (v === null || v === undefined || !Number.isFinite(v)) {
    return '—';
  }
  if (v <= 0) {
    return '$0.00';
  }
  if (v < 1) {
    return `$${v.toFixed(3)}`;
  }
  return `$${v.toFixed(2)}`;
}

/** 格式化估算美元费用（向后兼容别名） */
export function formatCostUsd(cost: number | null | undefined): string {
  return formatUsd(cost);
}

/** 成本数据来源中文标签 */
export function getCostSourceLabel(source: CostSource): string {
  switch (source) {
    case 'output_parser':
      return '终端解析';
    case 'hook':
      return 'Hook';
    case 'acp':
      return 'ACP';
    case 'estimated':
      return '单价估算';
  }
}

/** 截取短 Commit Hash */
export function shortHash(hash: string): string {
  return hash ? hash.slice(0, 7) : 'HEAD';
}

/** 提取监听端口总数（兼容 number 与 number[] 返回格式） */
export function countListeningPorts(ports: number | number[] | undefined): number {
  if (Array.isArray(ports)) {
    return ports.length;
  }
  return typeof ports === 'number' ? ports : 0;
}

/** Agent 状态中文文案与克制语义样式（色彩主要聚焦在状态圆点，胶囊保持低饱和度） */
export function getAgentStateMeta(state: AgentState): {
  label: string;
  dotClass: string;
  badgeClass: string;
  textClass: string;
  pulse: boolean;
} {
  switch (state) {
    case 'starting':
      return {
        label: '启动中',
        dotClass: 'bg-sky-400',
        badgeClass: 'bg-sky-500/[0.08] text-sky-300 border-sky-500/20',
        textClass: 'text-sky-300/90',
        pulse: true,
      };
    case 'working':
      return {
        label: '运行中',
        dotClass: 'bg-emerald-400',
        badgeClass: 'bg-emerald-500/[0.08] text-emerald-300 border-emerald-500/20',
        textClass: 'text-emerald-300/90',
        pulse: true,
      };
    case 'waiting_permission':
      return {
        label: '待审批',
        dotClass: 'bg-amber-400',
        badgeClass: 'bg-amber-500/[0.10] text-amber-300 border-amber-500/25',
        textClass: 'text-amber-300',
        pulse: true,
      };
    case 'idle':
      return {
        label: '空闲',
        dotClass: 'bg-zinc-500',
        badgeClass: 'bg-white/[0.04] text-zinc-400 border-white/[0.08]',
        textClass: 'text-zinc-400',
        pulse: false,
      };
    case 'done':
      return {
        label: '已完成',
        dotClass: 'bg-emerald-400/80',
        badgeClass: 'bg-white/[0.04] text-zinc-300 border-white/[0.08]',
        textClass: 'text-zinc-300',
        pulse: false,
      };
    case 'suspended':
      return {
        label: '已休眠',
        dotClass: 'bg-sky-400/70',
        badgeClass: 'bg-white/[0.04] text-sky-300/80 border-white/[0.07]',
        textClass: 'text-sky-300/80',
        pulse: false,
      };
    case 'error':
      return {
        label: '异常',
        dotClass: 'bg-rose-400',
        badgeClass: 'bg-rose-500/[0.10] text-rose-300 border-rose-500/25',
        textClass: 'text-rose-300',
        pulse: false,
      };
  }
}

/** 自动验收门禁状态中文文案与语义样式 */
export function getVerifyStatusMeta(status: VerifyStatus): {
  label: string;
  shortLabel: string;
  badgeClass: string;
} {
  switch (status) {
    case 'passed':
      return {
        label: '验收通过',
        shortLabel: 'PASS',
        badgeClass: 'bg-emerald-500/[0.10] text-emerald-300 border-emerald-500/25',
      };
    case 'failed':
      return {
        label: '验收失败',
        shortLabel: 'FAIL',
        badgeClass: 'bg-rose-500/[0.10] text-rose-300 border-rose-500/25',
      };
    case 'running':
      return {
        label: '执行中',
        shortLabel: 'RUNNING',
        badgeClass: 'bg-amber-500/[0.10] text-amber-300 border-amber-500/25',
      };
    case 'pending':
      return {
        label: '等待验收',
        shortLabel: 'PENDING',
        badgeClass: 'bg-white/[0.04] text-zinc-400 border-white/[0.08]',
      };
    case 'skipped':
      return {
        label: '已跳过',
        shortLabel: 'SKIPPED',
        badgeClass: 'bg-white/[0.03] text-zinc-500 border-white/[0.06]',
      };
  }
}

/** 红笔批注流转状态中文文案与样式 */
export function getAnnotationStatusMeta(status: AnnotationStatus): {
  label: string;
  badgeClass: string;
} {
  switch (status) {
    case 'open':
      return {
        label: '待修复',
        badgeClass: 'bg-rose-500/[0.10] text-rose-300 border-rose-500/25',
      };
    case 'dispatched':
      return {
        label: '已派发',
        badgeClass: 'bg-amber-500/[0.10] text-amber-300 border-amber-500/25',
      };
    case 'resolved':
      return {
        label: '已解决',
        badgeClass: 'bg-emerald-500/[0.10] text-emerald-300 border-emerald-500/25',
      };
    case 'outdated':
      return {
        label: '基线漂移',
        badgeClass: 'bg-amber-500/[0.10] text-amber-300 border-amber-500/25',
      };
  }
}

/** Agent 品牌标识（采用桌面 IDE 极简中性胶囊 + 细微点缀色，杜绝彩虹标签污染） */
export function getAgentKindMeta(kind: AgentKind): {
  label: string;
  shortLabel: string;
  dotClass: string;
  badgeClass: string;
} {
  switch (kind) {
    case 'claude':
      return {
        label: 'Claude Code',
        shortLabel: 'Claude',
        dotClass: 'bg-amber-400/80',
        badgeClass: 'bg-white/[0.045] text-zinc-200 border-white/[0.08]',
      };
    case 'codex':
      return {
        label: 'Codex CLI',
        shortLabel: 'Codex',
        dotClass: 'bg-emerald-400/80',
        badgeClass: 'bg-white/[0.045] text-zinc-200 border-white/[0.08]',
      };
    case 'gemini':
      return {
        label: 'Gemini CLI',
        shortLabel: 'Gemini',
        dotClass: 'bg-sky-400/80',
        badgeClass: 'bg-white/[0.045] text-zinc-200 border-white/[0.08]',
      };
    case 'opencode':
      return {
        label: 'OpenCode',
        shortLabel: 'OpenCode',
        dotClass: 'bg-teal-400/80',
        badgeClass: 'bg-white/[0.045] text-zinc-200 border-white/[0.08]',
      };
    case 'aider':
      return {
        label: 'Aider',
        shortLabel: 'Aider',
        dotClass: 'bg-violet-400/80',
        badgeClass: 'bg-white/[0.045] text-zinc-200 border-white/[0.08]',
      };
    case 'acp':
      return {
        label: 'ACP Agent',
        shortLabel: 'ACP',
        dotClass: 'bg-indigo-400/80',
        badgeClass: 'bg-white/[0.045] text-zinc-200 border-white/[0.08]',
      };
    case 'shell':
      return {
        label: 'Shell',
        shortLabel: 'Shell',
        dotClass: 'bg-zinc-400',
        badgeClass: 'bg-white/[0.04] text-zinc-300 border-white/[0.07]',
      };
    case 'custom':
      return {
        label: '自定义 Agent',
        shortLabel: 'Custom',
        dotClass: 'bg-fuchsia-400/80',
        badgeClass: 'bg-white/[0.045] text-zinc-200 border-white/[0.08]',
      };
  }
}
