// KeelDive 桌面执行臂实时控制、Set-of-Mark 屏幕抓取、Dry-Run 预览测试与审计流水面板
import { useCallback, useEffect, useState } from 'react';
import {
  AlertOctagon,
  Camera,
  CheckCircle2,
  Eye,
  History,
  MousePointerClick,
  Play,
  RefreshCw,
  ShieldAlert,
  ShieldCheck,
  Terminal,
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
  /** 来自服务端推送的最新状态覆盖 */
  statusOverride?: DiveExecutorStatus | null;
  /** 外部事件刷新令牌 */
  refreshToken?: number;
  /** 状态变更回调 */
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

  // 抓取屏幕 + Set-of-Mark 状态
  const [includeScreenshot, setIncludeScreenshot] = useState(false);
  const [observing, setObserving] = useState(false);
  const [observation, setObservation] = useState<DiveObserveResult | null>(null);

  // 轻量动作测试条状态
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
        title: '⛔ 已触发 KeelDive 急停护栏',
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
    <div className="flex h-full flex-col gap-3.5 overflow-y-auto p-4">
      {/* 区块 1：DiveExecutorStatus 状态面板 + 急停按钮 */}
      <section className="rounded-xl border border-zinc-800/90 bg-zinc-900/60 p-3.5">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex items-center gap-2">
            <MousePointerClick className="h-4 w-4 text-emerald-400" />
            <h3 className="text-xs font-semibold text-zinc-100">
              KeelDive 原生桌面执行臂状态
            </h3>
          </div>

          <div className="flex items-center gap-2">
            <button
              type="button"
              onClick={() => void loadDiveData()}
              disabled={loading}
              className="inline-flex items-center gap-1 rounded-lg border border-zinc-800 bg-zinc-950 px-2 py-1 text-[11px] text-zinc-400 transition hover:text-zinc-100 disabled:opacity-50"
            >
              <RefreshCw className={`h-3 w-3 ${loading ? 'animate-spin' : ''}`} />
              刷新
            </button>

            <button
              type="button"
              onClick={() => void handleAbortDive()}
              disabled={aborting}
              className="inline-flex items-center gap-1.5 rounded-lg border border-rose-500/60 bg-rose-500/20 px-3 py-1 text-xs font-bold text-rose-200 shadow-sm transition hover:bg-rose-500/35 disabled:opacity-50"
            >
              <AlertOctagon className="h-3.5 w-3.5 text-rose-400" />
              {aborting ? '急停中...' : '⛔ 急停 KeelDive'}
            </button>
          </div>
        </div>

        <div className="mt-3 grid grid-cols-2 gap-2 sm:grid-cols-3">
          {/* 执行端在线 */}
          <div className="rounded-lg border border-zinc-800 bg-zinc-950/70 px-2.5 py-2">
            <div className="text-[10px] text-zinc-500">UDS 执行端</div>
            <div className="mt-0.5 flex items-center gap-1.5 text-xs font-semibold">
              <span
                className={`h-2 w-2 rounded-full ${
                  status?.connected ? 'bg-emerald-400' : 'bg-zinc-500'
                }`}
              />
              <span
                className={
                  status?.connected ? 'text-emerald-300' : 'text-zinc-400'
                }
              >
                {status?.connected
                  ? `在线 (CID ${status.client_id ?? '-'})`
                  : '未连接'}
              </span>
            </div>
          </div>

          {/* 辅助功能权限 */}
          <div className="rounded-lg border border-zinc-800 bg-zinc-950/70 px-2.5 py-2">
            <div className="text-[10px] text-zinc-500">辅助功能 (AX)</div>
            <div className="mt-0.5 flex items-center gap-1 text-xs font-semibold">
              {status?.accessibility_granted ? (
                <>
                  <ShieldCheck className="h-3.5 w-3.5 text-emerald-400" />
                  <span className="text-emerald-300">已授权</span>
                </>
              ) : (
                <>
                  <ShieldAlert className="h-3.5 w-3.5 text-amber-400" />
                  <span className="text-amber-300">待授权</span>
                </>
              )}
            </div>
          </div>

          {/* 录屏权限 */}
          <div className="rounded-lg border border-zinc-800 bg-zinc-950/70 px-2.5 py-2">
            <div className="text-[10px] text-zinc-500">屏幕录制权限</div>
            <div className="mt-0.5 flex items-center gap-1 text-xs font-semibold">
              {status?.screen_recording_granted ? (
                <>
                  <Camera className="h-3.5 w-3.5 text-emerald-400" />
                  <span className="text-emerald-300">已授权</span>
                </>
              ) : (
                <>
                  <Camera className="h-3.5 w-3.5 text-amber-400" />
                  <span className="text-amber-300">仅 AX 树</span>
                </>
              )}
            </div>
          </div>

          {/* 隐私黑名单 */}
          <div className="rounded-lg border border-zinc-800 bg-zinc-950/70 px-2.5 py-2">
            <div className="text-[10px] text-zinc-500">隐私应用黑名单</div>
            <div className="mt-0.5 font-mono text-xs font-semibold text-zinc-200">
              {status?.privacy_blacklist_count ?? 0} 个受保护应用
            </div>
          </div>

          {/* 急停护栏 */}
          <div className="rounded-lg border border-zinc-800 bg-zinc-950/70 px-2.5 py-2">
            <div className="text-[10px] text-zinc-500">物理夺权急停</div>
            <div
              className={`mt-0.5 text-xs font-semibold ${
                status?.is_aborted ? 'text-rose-300' : 'text-emerald-300'
              }`}
            >
              {status?.is_aborted ? '⛔ 急停锁定中' : '● 护栏就绪'}
            </div>
          </div>

          {/* 累计真实执行次数 */}
          <div className="rounded-lg border border-zinc-800 bg-zinc-950/70 px-2.5 py-2">
            <div className="text-[10px] text-zinc-500">累计动作 / 默认模式</div>
            <div className="mt-0.5 font-mono text-xs text-zinc-200">
              {status?.recent_actions_count ?? 0} 次 ·{' '}
              {status?.dry_run_default !== false ? 'Dry-Run' : '直接执行'}
            </div>
          </div>
        </div>
      </section>

      {/* 区块 2：一键抓取当前屏幕 + Set-of-Mark UI 树 */}
      <section className="rounded-xl border border-zinc-800/90 bg-zinc-900/60 p-3.5">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex items-center gap-2">
            <Eye className="h-4 w-4 text-emerald-400" />
            <h3 className="text-xs font-semibold text-zinc-100">
              屏幕观察与 Set-of-Mark UI 树
            </h3>
          </div>

          <div className="flex items-center gap-2.5">
            <label className="inline-flex cursor-pointer items-center gap-1.5 text-[11px] text-zinc-400">
              <input
                type="checkbox"
                checked={includeScreenshot}
                onChange={(e) => setIncludeScreenshot(e.target.checked)}
                className="rounded border-zinc-700 bg-zinc-900 accent-emerald-500"
              />
              变化门控截图
            </label>

            <button
              type="button"
              disabled={observing}
              onClick={() => void handleObserveScreen()}
              className="inline-flex items-center gap-1.5 rounded-lg border border-emerald-500/45 bg-emerald-500/20 px-3 py-1.5 text-xs font-semibold text-emerald-200 transition hover:bg-emerald-500/30 disabled:opacity-50"
            >
              <Camera className="h-3.5 w-3.5" />
              {observing ? '抓取中...' : '抓取当前屏幕 + Set-of-Mark UI 树'}
            </button>
          </div>
        </div>

        {observation ? (
          <div className="mt-3 space-y-2.5">
            <div className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-emerald-500/25 bg-emerald-500/10 px-3 py-2 text-xs">
              <div>
                <span className="font-semibold text-emerald-200">
                  {observation.active_app_name}
                </span>
                <span className="ml-2 font-mono text-[11px] text-emerald-300/80">
                  {observation.active_bundle_id}
                </span>
                {observation.window_title && (
                  <div className="mt-0.5 text-[11px] text-zinc-300">
                    窗口：{observation.window_title}
                  </div>
                )}
              </div>
              <div className="text-right font-mono text-[11px] text-zinc-400">
                <div>
                  {observation.elements_count} 元素 ·{' '}
                  {Math.round(observation.screen_width)}×
                  {Math.round(observation.screen_height)}
                </div>
                {observation.privacy_redacted && (
                  <div className="text-amber-300">已脱敏隐私应用窗口</div>
                )}
              </div>
            </div>

            {observation.elements.length > 0 && (
              <div className="max-h-36 space-y-1 overflow-y-auto rounded-lg border border-zinc-800 bg-zinc-950/80 p-2">
                {observation.elements.map((el) => (
                  <button
                    key={el.mark_id}
                    type="button"
                    onClick={() => {
                      setActionKind('click_element');
                      setMarkId(String(el.mark_id));
                    }}
                    title="点击填入下方 click_element 测试目标"
                    className="flex w-full items-center justify-between gap-2 rounded px-2 py-1 text-left font-mono text-[11px] transition hover:bg-zinc-800/80"
                  >
                    <div className="flex min-w-0 items-center gap-2">
                      <span className="rounded bg-emerald-500/20 px-1.5 py-0.5 font-semibold text-emerald-300">
                        #{el.mark_id}
                      </span>
                      <span className="text-sky-300">{el.role}</span>
                      <span className="truncate text-zinc-200">
                        {el.title || el.value_preview || '（无标题元素）'}
                      </span>
                    </div>
                    <span className="shrink-0 text-[10px] text-zinc-500">
                      ({Math.round(el.frame.x)}, {Math.round(el.frame.y)})
                    </span>
                  </button>
                ))}
              </div>
            )}
          </div>
        ) : (
          <div className="mt-2.5 rounded-lg border border-dashed border-zinc-800 px-3 py-3 text-center text-[11px] text-zinc-500">
            点击上方按钮抓取当前 macOS 前台应用与编号元素树（点击元素条目可快速填入下方点击测试）
          </div>
        )}
      </section>

      {/* 区块 3：轻量动作测试条 */}
      <section className="rounded-xl border border-zinc-800/90 bg-zinc-900/60 p-3.5">
        <div className="flex items-center justify-between gap-2">
          <div className="flex items-center gap-2">
            <Terminal className="h-4 w-4 text-sky-400" />
            <h3 className="text-xs font-semibold text-zinc-100">
              轻量桌面动作测试条
            </h3>
          </div>
          <label className="inline-flex cursor-pointer items-center gap-1.5 rounded-md border border-emerald-500/30 bg-emerald-500/10 px-2 py-0.5 text-[11px] font-medium text-emerald-200">
            <input
              type="checkbox"
              checked={dryRun}
              onChange={(e) => setDryRun(e.target.checked)}
              className="rounded border-zinc-700 bg-zinc-900 accent-emerald-500"
            />
            Dry-Run 安全预览
          </label>
        </div>

        <form onSubmit={(e) => void handleExecuteTest(e)} className="mt-2.5 space-y-2">
          <div className="flex flex-wrap items-center gap-2">
            <select
              value={actionKind}
              onChange={(e) => setActionKind(e.target.value as TestActionKind)}
              className="rounded-lg border border-zinc-800 bg-zinc-950 px-2.5 py-1.5 font-mono text-xs text-zinc-100 outline-none focus:border-emerald-500/60"
            >
              <option value="focus_app">focus_app</option>
              <option value="open_url">open_url</option>
              <option value="click_element">click_element</option>
            </select>

            {actionKind === 'focus_app' && (
              <input
                type="text"
                value={appTarget}
                onChange={(e) => setAppTarget(e.target.value)}
                placeholder="应用名或 Bundle ID（如 Xcode）"
                className="min-w-[160px] flex-1 rounded-lg border border-zinc-800 bg-zinc-950 px-2.5 py-1.5 font-mono text-xs text-zinc-100 outline-none focus:border-emerald-500/60"
              />
            )}

            {actionKind === 'open_url' && (
              <input
                type="text"
                value={urlTarget}
                onChange={(e) => setUrlTarget(e.target.value)}
                placeholder="https://..."
                className="min-w-[180px] flex-1 rounded-lg border border-zinc-800 bg-zinc-950 px-2.5 py-1.5 font-mono text-xs text-zinc-100 outline-none focus:border-emerald-500/60"
              />
            )}

            {actionKind === 'click_element' && (
              <input
                type="number"
                min={1}
                value={markId}
                onChange={(e) => setMarkId(e.target.value)}
                placeholder="Set-of-Mark #ID"
                className="w-28 rounded-lg border border-zinc-800 bg-zinc-950 px-2.5 py-1.5 font-mono text-xs text-zinc-100 outline-none focus:border-emerald-500/60"
              />
            )}

            <button
              type="submit"
              disabled={executing}
              className={`inline-flex items-center gap-1.5 rounded-lg border px-3 py-1.5 text-xs font-semibold transition disabled:opacity-50 ${
                dryRun
                  ? 'border-emerald-500/40 bg-emerald-500/20 text-emerald-200 hover:bg-emerald-500/30'
                  : 'border-amber-500/45 bg-amber-500/20 text-amber-200 hover:bg-amber-500/30'
              }`}
            >
              <Play className="h-3.5 w-3.5" />
              {executing
                ? '执行中...'
                : dryRun
                  ? '预览执行 (Dry-Run)'
                  : '真实执行动作'}
            </button>
          </div>

          <input
            type="text"
            value={actionReason}
            onChange={(e) => setActionReason(e.target.value)}
            placeholder="操作审计理由（写入 dive_audit_logs）"
            className="w-full rounded-lg border border-zinc-800 bg-zinc-950 px-2.5 py-1.5 text-xs text-zinc-300 outline-none focus:border-emerald-500/60"
          />
        </form>

        {lastExecResult && (
          <div
            className={`mt-2.5 rounded-lg border px-3 py-2 text-xs ${
              lastExecResult.aborted
                ? 'border-rose-500/40 bg-rose-500/15 text-rose-200'
                : lastExecResult.dry_run
                  ? 'border-emerald-500/30 bg-emerald-500/10 text-emerald-200'
                  : 'border-sky-500/30 bg-sky-500/10 text-sky-200'
            }`}
          >
            <div className="flex items-center justify-between gap-2 font-mono text-[11px]">
              <span>
                {lastExecResult.dry_run ? 'DRY-RUN 预览' : '执行结果'} · 风险:{' '}
                {lastExecResult.risk_level.toUpperCase()}
              </span>
              <span>{lastExecResult.elapsed_ms} ms</span>
            </div>
            <div className="mt-1">{lastExecResult.message}</div>
          </div>
        )}
      </section>

      {/* 区块 4：最新 dive.audit_log 审计流水 */}
      <section className="flex min-h-[160px] flex-1 flex-col rounded-xl border border-zinc-800/90 bg-zinc-900/60 p-3.5">
        <div className="flex items-center justify-between gap-2">
          <div className="flex items-center gap-2">
            <History className="h-4 w-4 text-zinc-400" />
            <h3 className="text-xs font-semibold text-zinc-100">
              KeelDive 动作审计流水（dive.audit_log）
            </h3>
          </div>
          <span className="font-mono text-[10px] text-zinc-500">
            最新 {audits.length} 条
          </span>
        </div>

        <div className="mt-2.5 flex-1 space-y-1.5 overflow-y-auto">
          {audits.length === 0 ? (
            <div className="rounded-lg border border-dashed border-zinc-800 py-5 text-center text-xs text-zinc-500">
              暂无桌面执行审计记录
            </div>
          ) : (
            audits.map((rec) => {
              const riskCls =
                rec.risk_level === 'high'
                  ? 'border-rose-500/35 bg-rose-500/15 text-rose-300'
                  : rec.risk_level === 'medium'
                    ? 'border-amber-500/35 bg-amber-500/15 text-amber-300'
                    : 'border-emerald-500/30 bg-emerald-500/10 text-emerald-300';
              return (
                <div
                  key={rec.id}
                  className="rounded-lg border border-zinc-800/90 bg-zinc-950/75 px-3 py-2 text-xs"
                >
                  <div className="flex flex-wrap items-center justify-between gap-1.5">
                    <div className="flex items-center gap-1.5 font-mono text-[10px]">
                      <span className="rounded bg-zinc-800 px-1.5 py-0.5 text-zinc-200">
                        {rec.command}
                      </span>
                      {rec.dry_run && (
                        <span className="rounded border border-emerald-500/30 bg-emerald-500/10 px-1.5 py-0.5 text-emerald-300">
                          Dry-Run
                        </span>
                      )}
                      {rec.executed && !rec.dry_run && (
                        <span className="inline-flex items-center gap-0.5 rounded border border-sky-500/30 bg-sky-500/10 px-1.5 py-0.5 text-sky-300">
                          <CheckCircle2 className="h-2.5 w-2.5" />
                          已执行
                        </span>
                      )}
                      {rec.aborted && (
                        <span className="rounded border border-rose-500/40 bg-rose-500/15 px-1.5 py-0.5 text-rose-300">
                          已急停
                        </span>
                      )}
                      <span className={`rounded border px-1.5 py-0.5 ${riskCls}`}>
                        {rec.risk_level}
                      </span>
                    </div>
                    <span className="font-mono text-[10px] text-zinc-500">
                      {formatRelativeTime(rec.created_at)}
                    </span>
                  </div>
                  <div className="mt-1 text-[11px] leading-relaxed text-zinc-300">
                    {rec.summary}
                  </div>
                </div>
              );
            })
          )}
        </div>
      </section>
    </div>
  );
}
