// KeelDive 原生 macOS 桌面执行臂面板（纯中性炭黑极简布局 + 白底黑字抓屏主钮 + 按需测试折叠）
import { useCallback, useEffect, useState } from 'react';
import {
  AlertOctagon,
  Camera,
  Check,
  ChevronDown,
  ChevronRight,
  Play,
  RefreshCw,
} from 'lucide-react';
import { keelBridge } from '../../lib/bridge';
import { formatRelativeTime } from '../../lib/format';
import type {
  DiveAuditRecord,
  DiveExecuteResult,
  DiveExecutorStatus,
  DiveObserveResult,
} from '../../lib/types';

interface DiveControlPanelProps {
  statusOverride?: DiveExecutorStatus | null;
  refreshToken?: number;
  onStatusChanged?: (status: DiveExecutorStatus) => void;
}

type TestActionKind = 'focus_app' | 'open_url' | 'click_element';

export function DiveControlPanel({
  statusOverride,
  refreshToken = 0,
  onStatusChanged,
}: DiveControlPanelProps) {
  const [status, setStatus] = useState<DiveExecutorStatus | null>(
    statusOverride ?? null,
  );
  const [audits, setAudits] = useState<DiveAuditRecord[]>([]);
  const [loading, setLoading] = useState(false);

  const [includeScreenshot, setIncludeScreenshot] = useState(false);
  const [observing, setObserving] = useState(false);
  const [observation, setObservation] = useState<DiveObserveResult | null>(null);

  const [actionTesterOpen, setActionTesterOpen] = useState(false);
  const [actionKind, setActionKind] = useState<TestActionKind>('focus_app');
  const [appTarget, setAppTarget] = useState('Xcode');
  const [urlTarget, setUrlTarget] = useState('https://github.com');
  const [markId, setMarkId] = useState('1');
  const [actionReason, setActionReason] = useState('控制台测试桌面动作');
  const [dryRun, setDryRun] = useState(true);
  const [executing, setExecuting] = useState(false);
  const [aborting, setAborting] = useState(false);
  const [lastExecResult, setLastExecResult] =
    useState<DiveExecuteResult | null>(null);

  const loadDiveData = useCallback(async () => {
    setLoading(true);
    try {
      const [st, auditResp] = await Promise.all([
        keelBridge.call<DiveExecutorStatus>('dive.status'),
        keelBridge.call<{ records: DiveAuditRecord[] }>('dive.audit_log', {
          limit: 25,
        }),
      ]);
      setStatus(st);
      setAudits(auditResp.records ?? []);
      onStatusChanged?.(st);
    } catch (err) {
      keelBridge.notifyToast({
        title: '加载 KeelDive 状态失败',
        detail: err instanceof Error ? err.message : String(err),
        tone: 'error',
      });
    } finally {
      setLoading(false);
    }
  }, [onStatusChanged]);

  useEffect(() => {
    void loadDiveData();
  }, [loadDiveData, refreshToken]);

  useEffect(() => {
    if (statusOverride) {
      setStatus(statusOverride);
    }
  }, [statusOverride]);

  const handleObserveScreen = async () => {
    if (observing) return;
    setObserving(true);
    try {
      const res = await keelBridge.call<DiveObserveResult>('dive.observe', {
        include_screenshot: includeScreenshot,
        annotate_set_of_mark: true,
        max_elements: 60,
      });
      setObservation(res);
      await loadDiveData();
      keelBridge.notifyToast({
        title: `已抓取前台窗口：${res.active_app_name}`,
        detail: `识别 ${res.elements_count} 个 Set-of-Mark 元素`,
        tone: 'success',
      });
    } catch (err) {
      keelBridge.notifyToast({
        title: '抓取屏幕 UI 树失败',
        detail: err instanceof Error ? err.message : String(err),
        tone: 'error',
      });
    } finally {
      setObserving(false);
    }
  };

  const handleExecuteTest = async (e: React.FormEvent) => {
    e.preventDefault();
    if (executing) return;
    setExecuting(true);
    try {
      const actionPayload: Record<string, unknown> = {
        kind: actionKind,
        reason: actionReason.trim() || '控制台测试动作',
      };
      if (actionKind === 'focus_app') {
        actionPayload.app_name_or_bundle_id = appTarget.trim() || 'Xcode';
      } else if (actionKind === 'open_url') {
        actionPayload.url = urlTarget.trim() || 'https://github.com';
      } else if (actionKind === 'click_element') {
        actionPayload.mark_id = Math.max(1, Number(markId) || 1);
      }

      const res = await keelBridge.call<DiveExecuteResult>('dive.execute', {
        action: actionPayload,
        dry_run: dryRun,
        allow_high_risk: false,
      });
      setLastExecResult(res);
      await loadDiveData();
      keelBridge.notifyToast({
        title: res.dry_run
          ? 'Dry-Run 安全预览完成'
          : res.executed
            ? '桌面动作已真实执行'
            : '桌面动作未执行',
        detail: res.message,
        tone: res.aborted ? 'error' : res.executed ? 'success' : 'info',
      });
    } catch (err) {
      keelBridge.notifyToast({
        title: '执行 KeelDive 测试动作失败',
        detail: err instanceof Error ? err.message : String(err),
        tone: 'error',
      });
    } finally {
      setExecuting(false);
    }
  };

  const handleAbortDive = async () => {
    if (aborting) return;
    setAborting(true);
    try {
      const res = await keelBridge.call<{ summary?: string; reason?: string }>(
        'dive.abort',
        { reason: '用户在 Personal Agent 控制台触发急停 KeelDive' },
      );
      await loadDiveData();
      keelBridge.notifyToast({
        title: '已触发 KeelDive 急停护栏',
        detail: res.summary ?? res.reason ?? '物理夺权急停已激活',
        tone: 'error',
      });
    } catch (err) {
      keelBridge.notifyToast({
        title: '触发急停失败',
        detail: err instanceof Error ? err.message : String(err),
        tone: 'error',
      });
    } finally {
      setAborting(false);
    }
  };

  return (
    <div className="flex h-full flex-col gap-4 overflow-y-auto p-4">
      {/* 区块 1：状态摘要 + 急停护栏 */}
      <section className="space-y-2.5">
        <div className="flex items-center justify-between gap-2">
          <div className="flex items-center gap-2">
            <span
              className={`h-1.5 w-1.5 rounded-full ${
                status?.is_aborted
                  ? 'bg-rose-400'
                  : status?.connected
                    ? 'bg-emerald-400'
                    : 'bg-zinc-600'
              }`}
            />
            <span className="text-[12px] font-medium text-zinc-200">
              桌面执行臂
            </span>
          </div>

          <div className="flex items-center gap-1">
            <button
              type="button"
              onClick={() => void loadDiveData()}
              disabled={loading}
              className="keel-btn-ghost h-7 w-7 p-0"
              title="刷新状态"
            >
              <RefreshCw className={`h-3 w-3 ${loading ? 'animate-spin' : ''}`} />
            </button>
            <button
              type="button"
              onClick={() => void handleAbortDive()}
              disabled={aborting}
              className="keel-btn-danger h-7 px-2.5 text-[11px]"
            >
              <AlertOctagon className="h-3 w-3" />
              {aborting ? '急停中...' : '急停'}
            </button>
          </div>
        </div>

        {/* 极简 3×2 发丝线遥测格 */}
        <div className="grid grid-cols-3 divide-x divide-y divide-white/[0.06] overflow-hidden rounded-lg border border-white/[0.07] bg-[#161619] text-[11px]">
          <div className="px-2.5 py-2">
            <div className="text-[10px] text-zinc-500">UDS 执行端</div>
            <div className="mt-0.5 font-mono text-zinc-200 tabular-nums">
              {status?.connected ? `在线 #${status.client_id ?? '-'}` : '离线'}
            </div>
          </div>
          <div className="px-2.5 py-2">
            <div className="text-[10px] text-zinc-500">辅助功能</div>
            <div
              className={`mt-0.5 ${
                status?.accessibility_granted ? 'text-emerald-400' : 'text-amber-300'
              }`}
            >
              {status?.accessibility_granted ? '已授权' : '待授权'}
            </div>
          </div>
          <div className="px-2.5 py-2">
            <div className="text-[10px] text-zinc-500">屏幕录制</div>
            <div
              className={`mt-0.5 ${
                status?.screen_recording_granted ? 'text-emerald-400' : 'text-zinc-400'
              }`}
            >
              {status?.screen_recording_granted ? '已授权' : '仅 AX 树'}
            </div>
          </div>
          <div className="px-2.5 py-2">
            <div className="text-[10px] text-zinc-500">隐私黑名单</div>
            <div className="mt-0.5 font-mono text-zinc-200 tabular-nums">
              {status?.privacy_blacklist_count ?? 0} 项
            </div>
          </div>
          <div className="px-2.5 py-2">
            <div className="text-[10px] text-zinc-500">物理夺权</div>
            <div
              className={`mt-0.5 ${
                status?.is_aborted ? 'text-rose-400' : 'text-emerald-400'
              }`}
            >
              {status?.is_aborted ? '急停锁定' : '就绪'}
            </div>
          </div>
          <div className="px-2.5 py-2">
            <div className="text-[10px] text-zinc-500">默认模式</div>
            <div className="mt-0.5 font-mono text-zinc-200">
              {status?.dry_run_default !== false ? 'Dry-Run' : '直接执行'}
            </div>
          </div>
        </div>
      </section>

      {/* 区块 2：屏幕观察与 Set-of-Mark */}
      <section className="space-y-2">
        <div className="flex items-center justify-between gap-2">
          <span className="text-[12px] font-medium text-zinc-200">
            Set-of-Mark 屏幕树
          </span>
          <div className="flex items-center gap-2">
            <label className="inline-flex cursor-pointer items-center gap-1 text-[11px] text-zinc-500">
              <input
                type="checkbox"
                checked={includeScreenshot}
                onChange={(e) => setIncludeScreenshot(e.target.checked)}
                className="accent-zinc-200"
              />
              截图
            </label>
            <button
              type="button"
              disabled={observing}
              onClick={() => void handleObserveScreen()}
              className="keel-btn-primary h-7 px-2.5 text-[11px]"
            >
              <Camera className="h-3 w-3" />
              {observing ? '抓取中...' : '抓取当前屏幕 + UI 树'}
            </button>
          </div>
        </div>

        {observation ? (
          <div className="overflow-hidden rounded-lg border border-white/[0.07] bg-[#0e0e11]">
            <div className="flex items-center justify-between gap-2 border-b border-white/[0.06] bg-[#161619] px-3 py-1.5 text-[11px]">
              <div className="min-w-0 truncate">
                <span className="font-medium text-zinc-100">
                  {observation.active_app_name}
                </span>
                <span className="ml-2 font-mono text-[10px] text-zinc-500">
                  {observation.window_title || observation.active_bundle_id}
                </span>
              </div>
              <span className="shrink-0 font-mono text-[10px] text-zinc-500 tabular-nums">
                {observation.elements_count} 元素
              </span>
            </div>

            {observation.elements.length > 0 && (
              <div className="max-h-[196px] divide-y divide-white/[0.045] overflow-y-auto font-mono text-[11px]">
                {observation.elements.map((el) => (
                  <button
                    key={el.mark_id}
                    type="button"
                    onClick={() => {
                      setActionKind('click_element');
                      setMarkId(String(el.mark_id));
                      setActionTesterOpen(true);
                    }}
                    title="点击填入下方测试目标"
                    className="flex w-full items-center justify-between gap-2 px-3 py-1.5 text-left transition hover:bg-white/[0.04]"
                  >
                    <div className="flex min-w-0 items-center gap-2">
                      <span className="w-6 shrink-0 font-semibold text-zinc-200 tabular-nums">
                        #{el.mark_id}
                      </span>
                      <span className="shrink-0 text-zinc-500">{el.role}</span>
                      <span className="truncate font-sans text-zinc-300">
                        {el.title || el.value_preview || '（无标题）'}
                      </span>
                    </div>
                    <span className="shrink-0 text-[10px] text-zinc-600 tabular-nums">
                      ({Math.round(el.frame.x)}, {Math.round(el.frame.y)})
                    </span>
                  </button>
                ))}
              </div>
            )}
          </div>
        ) : (
          <div className="rounded-lg border border-dashed border-white/[0.08] py-4 text-center text-[11px] text-zinc-500">
            点击抓取按钮获取当前前台应用与可交互元素树
          </div>
        )}
      </section>

      {/* 区块 3：按需展开的动作测试条（常态单行折叠，不占空间） */}
      <section className="border-t border-white/[0.06] pt-3">
        <button
          type="button"
          onClick={() => setActionTesterOpen((v) => !v)}
          className="flex w-full items-center justify-between text-[12px] font-medium text-zinc-400 transition hover:text-zinc-100"
        >
          <span className="inline-flex items-center gap-1.5">
            {actionTesterOpen ? (
              <ChevronDown className="h-3.5 w-3.5" />
            ) : (
              <ChevronRight className="h-3.5 w-3.5" />
            )}
            <span>手动测试桌面动作（Dry-Run 优先）</span>
          </span>
        </button>

        {actionTesterOpen && (
          <form onSubmit={(e) => void handleExecuteTest(e)} className="mt-2.5 space-y-2">
            <div className="flex items-center gap-1.5">
              <select
                value={actionKind}
                onChange={(e) => setActionKind(e.target.value as TestActionKind)}
                className="keel-input font-mono text-[11px]"
              >
                <option value="focus_app" className="bg-[#161619]">focus_app</option>
                <option value="open_url" className="bg-[#161619]">open_url</option>
                <option value="click_element" className="bg-[#161619]">click_element</option>
              </select>

              {actionKind === 'focus_app' && (
                <input
                  type="text"
                  value={appTarget}
                  onChange={(e) => setAppTarget(e.target.value)}
                  placeholder="应用名或 Bundle ID"
                  className="keel-input min-w-0 flex-1 font-mono text-[11px]"
                />
              )}

              {actionKind === 'open_url' && (
                <input
                  type="text"
                  value={urlTarget}
                  onChange={(e) => setUrlTarget(e.target.value)}
                  placeholder="https://..."
                  className="keel-input min-w-0 flex-1 font-mono text-[11px]"
                />
              )}

              {actionKind === 'click_element' && (
                <input
                  type="number"
                  min={1}
                  value={markId}
                  onChange={(e) => setMarkId(e.target.value)}
                  placeholder="#ID"
                  className="keel-input w-20 font-mono text-[11px]"
                />
              )}

              <button
                type="submit"
                disabled={executing}
                className={
                  dryRun
                    ? 'keel-btn-secondary shrink-0 px-2.5 text-[11px]'
                    : 'keel-btn-primary shrink-0 px-2.5 text-[11px]'
                }
              >
                <Play className="h-3 w-3" />
                {executing ? '...' : dryRun ? '预览' : '执行'}
              </button>
            </div>

            <div className="flex items-center justify-between gap-2">
              <input
                type="text"
                value={actionReason}
                onChange={(e) => setActionReason(e.target.value)}
                placeholder="操作理由（写入审计）"
                className="keel-input h-7 min-w-0 flex-1 text-[11px]"
              />
              <label className="inline-flex shrink-0 cursor-pointer items-center gap-1.5 text-[11px] text-zinc-400">
                <input
                  type="checkbox"
                  checked={dryRun}
                  onChange={(e) => setDryRun(e.target.checked)}
                  className="accent-zinc-200"
                />
                Dry-Run
              </label>
            </div>

            {lastExecResult && (
              <div className="rounded-md border border-white/[0.07] bg-[#161619] px-3 py-2 text-[11px] text-zinc-300">
                <div className="flex items-center justify-between font-mono text-[10px] text-zinc-500">
                  <span>
                    {lastExecResult.dry_run ? 'DRY-RUN' : 'EXECUTED'} ·{' '}
                    {lastExecResult.risk_level.toUpperCase()}
                  </span>
                  <span>{lastExecResult.elapsed_ms}ms</span>
                </div>
                <div className="mt-0.5">{lastExecResult.message}</div>
              </div>
            )}
          </form>
        )}
      </section>

      {/* 区块 4：干净的审计时间线 */}
      <section className="flex min-h-[140px] flex-1 flex-col border-t border-white/[0.06] pt-3">
        <div className="mb-2 flex items-center justify-between">
          <span className="text-[12px] font-medium text-zinc-200">
            审计流水
          </span>
          <span className="font-mono text-[10.5px] text-zinc-600 tabular-nums">
            {audits.length} 条
          </span>
        </div>

        <div className="flex-1 divide-y divide-white/[0.05] overflow-y-auto rounded-lg border border-white/[0.07] bg-[#0e0e11]">
          {audits.length === 0 ? (
            <div className="py-6 text-center text-xs text-zinc-600">
              暂无桌面执行记录
            </div>
          ) : (
            audits.map((rec) => (
              <div key={rec.id} className="px-3 py-2 text-xs">
                <div className="flex items-center justify-between gap-2 font-mono text-[10.5px]">
                  <div className="flex min-w-0 items-center gap-1.5 truncate">
                    <span className="font-medium text-zinc-200">{rec.command}</span>
                    {rec.dry_run && <span className="text-zinc-500">· Dry-Run</span>}
                    {rec.executed && !rec.dry_run && (
                      <span className="inline-flex items-center gap-0.5 text-emerald-400">
                        · <Check className="h-2.5 w-2.5" />
                        已执行
                      </span>
                    )}
                    {rec.aborted && <span className="text-rose-400">· 已急停</span>}
                  </div>
                  <span className="shrink-0 text-[10px] text-zinc-600">
                    {formatRelativeTime(rec.created_at)}
                  </span>
                </div>
                <div className="mt-0.5 text-[11px] text-zinc-400">{rec.summary}</div>
              </div>
            ))
          )}
        </div>
      </section>
    </div>
  );
}
