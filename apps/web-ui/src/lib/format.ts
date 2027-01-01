// Keel 前端格式化与状态语义映射工具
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
  const digits = idx >= 3 ? 2 : idx >= 2 ? 0 : 0;
  return `${value.toFixed(digits)} ${units[idx]}`;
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

/** Agent 状态中文文案与 Tailwind 语义样式 */
export function getAgentStateMeta(state: AgentState): {
  label: string;
  dotClass: string;
  badgeClass: string;
  pulse: boolean;
} {
  switch (state) {
    case 'starting':
      return {
        label: '启动中',
        dotClass: 'bg-sky-400',
        badgeClass: 'bg-sky-500/12 text-sky-300 border-sky-500/30',
        pulse: true,
      };
    case 'working':
      return {
        label: '运行中',
        dotClass: 'bg-emerald-400',
        badgeClass: 'bg-emerald-500/12 text-emerald-300 border-emerald-500/30',
        pulse: true,
      };
    case 'waiting_permission':
      return {
        label: '等待审批',
        dotClass: 'bg-amber-400',
        badgeClass: 'bg-amber-500/15 text-amber-300 border-amber-500/35',
        pulse: true,
      };
    case 'idle':
      return {
        label: '空闲待命',
        dotClass: 'bg-zinc-400',
        badgeClass: 'bg-zinc-500/15 text-zinc-300 border-zinc-600/40',
        pulse: false,
      };
    case 'done':
      return {
        label: '已完成',
        dotClass: 'bg-emerald-400',
        badgeClass: 'bg-emerald-500/12 text-emerald-300 border-emerald-500/30',
        pulse: false,
      };
    case 'suspended':
      return {
        label: '已休眠',
        dotClass: 'bg-sky-400',
        badgeClass: 'bg-sky-500/12 text-sky-300 border-sky-500/30',
        pulse: false,
      };
    case 'error':
      return {
        label: '运行异常',
        dotClass: 'bg-rose-400',
        badgeClass: 'bg-rose-500/15 text-rose-300 border-rose-500/35',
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
        badgeClass: 'bg-emerald-500/15 text-emerald-300 border-emerald-500/35',
      };
    case 'failed':
      return {
        label: '验收失败',
        shortLabel: 'FAIL',
        badgeClass: 'bg-rose-500/15 text-rose-300 border-rose-500/35',
      };
    case 'running':
      return {
        label: '门禁执行中',
        shortLabel: 'RUNNING',
        badgeClass: 'bg-amber-500/15 text-amber-300 border-amber-500/35',
      };
    case 'pending':
      return {
        label: '等待验收',
        shortLabel: 'PENDING',
        badgeClass: 'bg-zinc-500/15 text-zinc-300 border-zinc-600/40',
      };
    case 'skipped':
      return {
        label: '已跳过',
        shortLabel: 'SKIPPED',
        badgeClass: 'bg-zinc-800 text-zinc-400 border-zinc-700',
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
        badgeClass: 'bg-rose-500/15 text-rose-300 border-rose-500/35',
      };
    case 'dispatched':
      return {
        label: '已派发 Agent',
        badgeClass: 'bg-amber-500/15 text-amber-300 border-amber-500/35',
      };
    case 'resolved':
      return {
        label: '已解决',
        badgeClass: 'bg-emerald-500/15 text-emerald-300 border-emerald-500/35',
      };
    case 'outdated':
      return {
        label: '基线已漂移',
        badgeClass: 'bg-amber-500/15 text-amber-300 border-amber-500/40',
      };
  }
}

/** Agent 品牌标识与色调 */
export function getAgentKindMeta(kind: AgentKind): {
  label: string;
  badgeClass: string;
} {
  switch (kind) {
    case 'claude':
      return {
        label: 'Claude Code',
        badgeClass: 'bg-amber-500/12 text-amber-200 border-amber-500/25',
      };
    case 'codex':
      return {
        label: 'Codex CLI',
        badgeClass: 'bg-emerald-500/12 text-emerald-200 border-emerald-500/25',
      };
    case 'gemini':
      return {
        label: 'Gemini CLI',
        badgeClass: 'bg-indigo-500/12 text-indigo-200 border-indigo-500/25',
      };
    case 'opencode':
      return {
        label: 'OpenCode',
        badgeClass: 'bg-teal-500/12 text-teal-200 border-teal-500/25',
      };
    case 'aider':
      return {
        label: 'Aider',
        badgeClass: 'bg-purple-500/12 text-purple-200 border-purple-500/25',
      };
    case 'acp':
      return {
        label: 'ACP Agent',
        badgeClass: 'bg-sky-500/12 text-sky-200 border-sky-500/25',
      };
    case 'shell':
      return {
        label: 'Shell',
        badgeClass: 'bg-zinc-700/40 text-zinc-200 border-zinc-600/50',
      };
    case 'custom':
      return {
        label: '自定义 Agent',
        badgeClass: 'bg-fuchsia-500/12 text-fuchsia-200 border-fuchsia-500/25',
      };
  }
}
