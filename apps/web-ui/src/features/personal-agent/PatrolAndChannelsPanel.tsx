// Personal Bot 定时巡逻任务与零端口远程通道（Telegram / 飞书 / 通用 Webhook）管理面板
import { useCallback, useEffect, useState } from 'react';
import {
  BellRing,
  CheckCircle2,
  Clock,
  Pause,
  Play,
  Plus,
  Radio,
  RefreshCw,
  Send,
  ShieldCheck,
  Trash2,
  Webhook,
  XCircle,
} from 'lucide-react';
import { keelBridge } from '../../lib/bridge';
import { formatRelativeTime } from '../../lib/format';
import type {
  BotPatrolJob,
  ChannelKind,
  ChannelTestResult,
  PatrolRunResult,
  RemoteChannelConfig,
} from '../../lib/types';

interface PatrolAndChannelsPanelProps {
  /** 控制展示区域：定时巡逻、远程通道或同时展示 */
  section?: 'patrol' | 'channels' | 'all';
  /** 外部事件触发的刷新版本号 */
  refreshToken?: number;
  /** 巡逻运行完成回调（通知父视图刷新对话流） */
  onPatrolRan?: () => void;
}

/** 校验环境变量字段是否误填了明文 URL 或密钥 */
function isUnsafeEnvFieldValue(raw: string): boolean {
  const trimmed = raw.trim();
  if (!trimmed) return false;
  return (
    /^(https?:\/\/|sk-|ghp_|xoxb-|AIza)/i.test(trimmed) ||
    trimmed.includes(':')
  );
}

function getChannelKindLabel(kind: ChannelKind): string {
  switch (kind) {
    case 'telegram':
      return 'Telegram（出站长轮询 · 0 监听端口）';
    case 'feishu':
      return '飞书（HMAC-SHA256 签名）';
    case 'generic_webhook':
      return '通用 Webhook';
  }
}

export function PatrolAndChannelsPanel({
  section = 'all',
  refreshToken = 0,
  onPatrolRan,
}: PatrolAndChannelsPanelProps) {
  const [loading, setLoading] = useState(false);
  const [patrols, setPatrols] = useState<BotPatrolJob[]>([]);
  const [channels, setChannels] = useState<RemoteChannelConfig[]>([]);

  // 巡逻表单与运行状态
  const [patrolName, setPatrolName] = useState('');
  const [patrolPrompt, setPatrolPrompt] = useState('');
  const [patrolInterval, setPatrolInterval] = useState(30);
  const [patrolEnabled, setPatrolEnabled] = useState(true);
  const [patrolNotify, setPatrolNotify] = useState(true);
  const [creatingPatrol, setCreatingPatrol] = useState(false);
  const [runningPatrolId, setRunningPatrolId] = useState<string | null>(null);

  // 远程通道表单与测试状态
  const [editingChannelId, setEditingChannelId] = useState<string | null>(null);
  const [channelName, setChannelName] = useState('');
  const [channelKind, setChannelKind] = useState<ChannelKind>('telegram');
  const [channelEnabled, setChannelEnabled] = useState(true);
  const [channelApiBaseUrl, setChannelApiBaseUrl] = useState('');
  const [channelTokenEnv, setChannelTokenEnv] = useState('KEEL_TG_BOT_TOKEN');
  const [channelWebhookUrlEnv, setChannelWebhookUrlEnv] = useState(
    'KEEL_FEISHU_WEBHOOK_URL',
  );
  const [channelSigningSecretEnv, setChannelSigningSecretEnv] = useState(
    'KEEL_FEISHU_SIGNING_SECRET',
  );
  const [channelAllowedChatIds, setChannelAllowedChatIds] = useState('');
  const [channelPollInbound, setChannelPollInbound] = useState(true);
  const [savingChannel, setSavingChannel] = useState(false);
  const [testingChannelId, setTestingChannelId] = useState<string | null>(null);
  const [testResultsById, setTestResultsById] = useState<
    Record<string, ChannelTestResult>
  >({});

  const loadAll = useCallback(async () => {
    setLoading(true);
    try {
      const [patrolResp, channelResp] = await Promise.all([
        keelBridge.call<{ patrols: BotPatrolJob[] }>('bot.patrol_list'),
        keelBridge.call<{ channels: RemoteChannelConfig[] }>('channel.list'),
      ]);
      setPatrols(patrolResp.patrols ?? []);
      setChannels(channelResp.channels ?? []);
    } catch (err) {
      keelBridge.notifyToast({
        title: '加载巡逻与远程通道配置失败',
        detail: err instanceof Error ? err.message : String(err),
        tone: 'error',
      });
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void loadAll();
  }, [loadAll, refreshToken]);

  const handleCreatePatrol = async (e: React.FormEvent) => {
    e.preventDefault();
    const name = patrolName.trim();
    const prompt = patrolPrompt.trim();
    if (!name || !prompt) {
      keelBridge.notifyToast({
        title: '请填写巡逻任务名称与指令 Prompt',
        tone: 'warning',
      });
      return;
    }

    setCreatingPatrol(true);
    try {
      await keelBridge.call<{ patrol: BotPatrolJob }>('bot.patrol_create', {
        name,
        prompt,
        interval_minutes: Math.max(1, Number(patrolInterval) || 30),
        enabled: patrolEnabled,
        notify_channels: patrolNotify,
      });
      setPatrolName('');
      setPatrolPrompt('');
      await loadAll();
      keelBridge.notifyToast({
        title: `已创建定时巡逻：${name}`,
        tone: 'success',
      });
    } catch (err) {
      keelBridge.notifyToast({
        title: '创建巡逻任务失败',
        detail: err instanceof Error ? err.message : String(err),
        tone: 'error',
      });
    } finally {
      setCreatingPatrol(false);
    }
  };

  const handleTogglePatrol = async (patrol: BotPatrolJob) => {
    try {
      await keelBridge.call<{ patrol: BotPatrolJob }>('bot.patrol_toggle', {
        patrol_id: patrol.id,
        enabled: !patrol.enabled,
      });
      await loadAll();
      keelBridge.notifyToast({
        title: !patrol.enabled
          ? `已启用巡逻：${patrol.name}`
          : `已暂停巡逻：${patrol.name}`,
        tone: 'info',
      });
    } catch (err) {
      keelBridge.notifyToast({
        title: '切换巡逻状态失败',
        detail: err instanceof Error ? err.message : String(err),
        tone: 'error',
      });
    }
  };

  const handleRunPatrolNow = async (patrol: BotPatrolJob) => {
    if (runningPatrolId) return;
    setRunningPatrolId(patrol.id);
    try {
      const res = await keelBridge.call<PatrolRunResult>('bot.patrol_run_now', {
        patrol_id: patrol.id,
      });
      await loadAll();
      onPatrolRan?.();
      keelBridge.notifyToast({
        title: `巡逻「${patrol.name}」执行完成`,
        detail: `调用 ${res.tool_calls_count} 次工具 · 推送 ${res.notified_channels} 个通道 · ${res.duration_ms} ms`,
        tone: 'success',
      });
    } catch (err) {
      keelBridge.notifyToast({
        title: '立即执行巡逻失败',
        detail: err instanceof Error ? err.message : String(err),
        tone: 'error',
      });
    } finally {
      setRunningPatrolId(null);
    }
  };

  const handleDeletePatrol = async (patrol: BotPatrolJob) => {
    try {
      await keelBridge.call('bot.patrol_delete', { patrol_id: patrol.id });
      await loadAll();
      keelBridge.notifyToast({
        title: `已删除巡逻任务：${patrol.name}`,
        tone: 'info',
      });
    } catch (err) {
      keelBridge.notifyToast({
        title: '删除巡逻任务失败',
        detail: err instanceof Error ? err.message : String(err),
        tone: 'error',
      });
    }
  };

  const resetChannelForm = () => {
    setEditingChannelId(null);
    setChannelName('');
    setChannelKind('telegram');
    setChannelEnabled(true);
    setChannelApiBaseUrl('');
    setChannelTokenEnv('KEEL_TG_BOT_TOKEN');
    setChannelWebhookUrlEnv('KEEL_FEISHU_WEBHOOK_URL');
    setChannelSigningSecretEnv('KEEL_FEISHU_SIGNING_SECRET');
    setChannelAllowedChatIds('');
    setChannelPollInbound(true);
  };

  const handleUpsertChannel = async (e: React.FormEvent) => {
    e.preventDefault();
    const name = channelName.trim();
    if (!name) {
      keelBridge.notifyToast({
        title: '请填写远程通道名称',
        tone: 'warning',
      });
      return;
    }

    const tokenEnvVal = channelKind === 'telegram' ? channelTokenEnv.trim() : '';
    const webhookEnvVal =
      channelKind !== 'telegram' ? channelWebhookUrlEnv.trim() : '';
    const secretEnvVal =
      channelKind !== 'telegram' ? channelSigningSecretEnv.trim() : '';

    for (const candidate of [tokenEnvVal, webhookEnvVal, secretEnvVal]) {
      if (isUnsafeEnvFieldValue(candidate)) {
        keelBridge.notifyToast({
          title: '安全拦截：仅允许填写环境变量名',
          detail: '请填如 KEEL_TG_BOT_TOKEN / FEISHU_WEBHOOK_URL 等环境变量名，绝不填写 URL 或明文密钥',
          tone: 'error',
        });
        return;
      }
    }

    setSavingChannel(true);
    try {
      const allowedIds = channelAllowedChatIds
        .split(/[\s,，]+/)
        .map((s) => s.trim())
        .filter(Boolean);

      await keelBridge.call('channel.upsert', {
        id: editingChannelId ?? undefined,
        name,
        kind: channelKind,
        enabled: channelEnabled,
        api_base_url: channelApiBaseUrl.trim() || null,
        token_env: tokenEnvVal || null,
        webhook_url_env: webhookEnvVal || null,
        signing_secret_env: secretEnvVal || null,
        allowed_chat_ids: channelKind === 'telegram' ? allowedIds : [],
        poll_inbound: channelKind === 'telegram' ? channelPollInbound : false,
      });

      resetChannelForm();
      await loadAll();
      keelBridge.notifyToast({
        title: `已保存远程通道：${name}`,
        detail: '凭据仅以环境变量名引用，零明文密钥落盘',
        tone: 'success',
      });
    } catch (err) {
      keelBridge.notifyToast({
        title: '保存远程通道失败',
        detail: err instanceof Error ? err.message : String(err),
        tone: 'error',
      });
    } finally {
      setSavingChannel(false);
    }
  };

  const handleTestChannel = async (channel: RemoteChannelConfig) => {
    if (testingChannelId) return;
    setTestingChannelId(channel.id);
    try {
      const res = await keelBridge.call<ChannelTestResult>('channel.test', {
        channel_id: channel.id,
      });
      setTestResultsById((prev) => ({ ...prev, [channel.id]: res }));
      keelBridge.notifyToast({
        title: res.ok
          ? `通道测试通过：${channel.name}`
          : `通道测试未通过：${channel.name}`,
        detail: res.message,
        tone: res.ok ? 'success' : 'warning',
      });
    } catch (err) {
      keelBridge.notifyToast({
        title: '测试远程通道失败',
        detail: err instanceof Error ? err.message : String(err),
        tone: 'error',
      });
    } finally {
      setTestingChannelId(null);
    }
  };

  const handleDeleteChannel = async (channel: RemoteChannelConfig) => {
    try {
      await keelBridge.call('channel.delete', { channel_id: channel.id });
      await loadAll();
      keelBridge.notifyToast({
        title: `已删除远程通道：${channel.name}`,
        tone: 'info',
      });
    } catch (err) {
      keelBridge.notifyToast({
        title: '删除远程通道失败',
        detail: err instanceof Error ? err.message : String(err),
        tone: 'error',
      });
    }
  };

  const handleEditChannel = (channel: RemoteChannelConfig) => {
    setEditingChannelId(channel.id);
    setChannelName(channel.name);
    setChannelKind(channel.kind);
    setChannelEnabled(channel.enabled);
    setChannelApiBaseUrl(channel.api_base_url ?? '');
    setChannelTokenEnv(channel.token_env ?? 'KEEL_TG_BOT_TOKEN');
    setChannelWebhookUrlEnv(
      channel.webhook_url_env ?? 'KEEL_FEISHU_WEBHOOK_URL',
    );
    setChannelSigningSecretEnv(channel.signing_secret_env ?? '');
    setChannelAllowedChatIds(channel.allowed_chat_ids.join(', '));
    setChannelPollInbound(channel.poll_inbound);
  };

  const showPatrol = section === 'all' || section === 'patrol';
  const showChannels = section === 'all' || section === 'channels';

  return (
    <div className="flex h-full flex-col gap-4 overflow-y-auto p-4">
      {/* ==================== 定时巡逻（Patrol） ==================== */}
      {showPatrol && (
        <>
          <section className="rounded-xl border border-zinc-800/90 bg-zinc-900/60 p-3.5">
            <div className="flex items-center justify-between gap-2">
              <div className="flex items-center gap-2">
                <Clock className="h-4 w-4 text-amber-400" />
                <h3 className="text-xs font-semibold text-zinc-100">
                  定时巡逻任务（{patrols.length}）
                </h3>
              </div>
              <button
                type="button"
                onClick={() => void loadAll()}
                disabled={loading}
                className="inline-flex items-center gap-1 rounded-lg border border-zinc-800 bg-zinc-950 px-2 py-1 text-[11px] text-zinc-400 transition hover:text-zinc-100 disabled:opacity-50"
              >
                <RefreshCw
                  className={`h-3 w-3 ${loading ? 'animate-spin' : ''}`}
                />
                刷新
              </button>
            </div>

            <div className="mt-3 space-y-2.5">
              {patrols.length === 0 ? (
                <div className="rounded-lg border border-dashed border-zinc-800 py-5 text-center text-xs text-zinc-500">
                  暂无定时巡逻任务，可在下方新建自动巡检任务
                </div>
              ) : (
                patrols.map((job) => {
                  const isRunning = runningPatrolId === job.id;
                  return (
                    <div
                      key={job.id}
                      className="rounded-xl border border-zinc-800 bg-zinc-950/75 p-3"
                    >
                      <div className="flex flex-wrap items-start justify-between gap-2">
                        <div className="min-w-0 flex-1">
                          <div className="flex flex-wrap items-center gap-1.5">
                            <span className="text-xs font-semibold text-zinc-100">
                              {job.name}
                            </span>
                            <span className="rounded border border-amber-500/30 bg-amber-500/10 px-1.5 py-0.5 font-mono text-[10px] text-amber-300">
                              每 {job.interval_minutes} 分钟
                            </span>
                            {job.notify_channels && (
                              <span className="inline-flex items-center gap-1 rounded border border-sky-500/30 bg-sky-500/10 px-1.5 py-0.5 text-[10px] text-sky-300">
                                <BellRing className="h-2.5 w-2.5" />
                                推送远程通道
                              </span>
                            )}
                            <span
                              className={`rounded border px-1.5 py-0.5 text-[10px] font-medium ${
                                job.enabled
                                  ? 'border-emerald-500/35 bg-emerald-500/15 text-emerald-300'
                                  : 'border-zinc-700 bg-zinc-800 text-zinc-400'
                              }`}
                            >
                              {job.enabled ? '已启用' : '已暂停'}
                            </span>
                          </div>

                          <p className="mt-1.5 text-[11px] leading-relaxed text-zinc-400">
                            {job.prompt}
                          </p>

                          {job.last_summary && (
                            <div className="mt-2 flex items-start gap-1.5 rounded-lg border border-zinc-800/80 bg-zinc-900/70 px-2.5 py-1.5 text-[11px] text-zinc-300">
                              {job.last_success === false ? (
                                <XCircle className="mt-0.5 h-3.5 w-3.5 shrink-0 text-rose-400" />
                              ) : (
                                <CheckCircle2 className="mt-0.5 h-3.5 w-3.5 shrink-0 text-emerald-400" />
                              )}
                              <div className="min-w-0 flex-1">
                                <div className="truncate">{job.last_summary}</div>
                                {job.last_run_at && (
                                  <div className="mt-0.5 font-mono text-[10px] text-zinc-500">
                                    上次运行：{formatRelativeTime(job.last_run_at)}
                                  </div>
                                )}
                              </div>
                            </div>
                          )}
                        </div>

                        <div className="flex shrink-0 items-center gap-1.5">
                          <button
                            type="button"
                            disabled={isRunning}
                            onClick={() => void handleRunPatrolNow(job)}
                            className="inline-flex items-center gap-1 rounded-lg border border-amber-500/40 bg-amber-500/20 px-2.5 py-1 text-[11px] font-semibold text-amber-200 transition hover:bg-amber-500/30 disabled:opacity-50"
                          >
                            <Play className="h-3 w-3" />
                            {isRunning ? '执行中...' : '立即运行'}
                          </button>

                          <button
                            type="button"
                            onClick={() => void handleTogglePatrol(job)}
                            title={job.enabled ? '暂停自动巡逻' : '启用自动巡逻'}
                            className="inline-flex items-center gap-1 rounded-lg border border-zinc-700 bg-zinc-900 px-2 py-1 text-[11px] text-zinc-300 transition hover:bg-zinc-800"
                          >
                            {job.enabled ? (
                              <>
                                <Pause className="h-3 w-3" />
                                暂停
                              </>
                            ) : (
                              <>
                                <Play className="h-3 w-3 text-emerald-400" />
                                启用
                              </>
                            )}
                          </button>

                          <button
                            type="button"
                            onClick={() => void handleDeletePatrol(job)}
                            title="删除巡逻任务"
                            className="rounded-lg border border-zinc-800 bg-zinc-900 p-1.5 text-zinc-400 transition hover:border-rose-500/40 hover:text-rose-300"
                          >
                            <Trash2 className="h-3 w-3" />
                          </button>
                        </div>
                      </div>
                    </div>
                  );
                })
              )}
            </div>
          </section>

          {/* 新建巡逻表单 */}
          <section className="rounded-xl border border-zinc-800/90 bg-zinc-900/60 p-3.5">
            <div className="flex items-center gap-2">
              <Plus className="h-4 w-4 text-amber-400" />
              <h3 className="text-xs font-semibold text-zinc-100">
                新建定时巡逻任务
              </h3>
            </div>

            <form
              onSubmit={(e) => void handleCreatePatrol(e)}
              className="mt-3 space-y-2.5"
            >
              <div className="grid grid-cols-3 gap-2">
                <div className="col-span-2">
                  <label className="mb-1 block text-[11px] text-zinc-400">
                    巡逻名称
                  </label>
                  <input
                    type="text"
                    value={patrolName}
                    onChange={(e) => setPatrolName(e.target.value)}
                    placeholder="例如：晚间收工冲突与费用汇报"
                    className="w-full rounded-lg border border-zinc-800 bg-zinc-950 px-2.5 py-1.5 text-xs text-zinc-100 outline-none focus:border-amber-500/60"
                  />
                </div>
                <div>
                  <label className="mb-1 block text-[11px] text-zinc-400">
                    间隔（分钟）
                  </label>
                  <input
                    type="number"
                    min={1}
                    max={1440}
                    value={patrolInterval}
                    onChange={(e) => setPatrolInterval(Number(e.target.value))}
                    className="w-full rounded-lg border border-zinc-800 bg-zinc-950 px-2.5 py-1.5 font-mono text-xs text-zinc-100 outline-none focus:border-amber-500/60"
                  />
                </div>
              </div>

              <div>
                <label className="mb-1 block text-[11px] text-zinc-400">
                  巡逻执行指令（Prompt）
                </label>
                <textarea
                  rows={2}
                  value={patrolPrompt}
                  onChange={(e) => setPatrolPrompt(e.target.value)}
                  placeholder="例如：扫描跨分支冲突雷达，汇报当前内存与 USD 费用，对无端口空闲会话提示可休眠目标。"
                  className="w-full resize-none rounded-lg border border-zinc-800 bg-zinc-950 px-2.5 py-1.5 text-xs text-zinc-100 outline-none focus:border-amber-500/60"
                />
              </div>

              <div className="flex flex-wrap items-center justify-between gap-2">
                <div className="flex items-center gap-4 text-[11px] text-zinc-300">
                  <label className="inline-flex cursor-pointer items-center gap-1.5">
                    <input
                      type="checkbox"
                      checked={patrolEnabled}
                      onChange={(e) => setPatrolEnabled(e.target.checked)}
                      className="rounded border-zinc-700 bg-zinc-900 accent-amber-500"
                    />
                    创建后立即启用
                  </label>
                  <label className="inline-flex cursor-pointer items-center gap-1.5">
                    <input
                      type="checkbox"
                      checked={patrolNotify}
                      onChange={(e) => setPatrolNotify(e.target.checked)}
                      className="rounded border-zinc-700 bg-zinc-900 accent-sky-500"
                    />
                    完成后推送至已启用远程通道
                  </label>
                </div>

                <button
                  type="submit"
                  disabled={creatingPatrol}
                  className="inline-flex items-center gap-1.5 rounded-lg border border-amber-500/45 bg-amber-500/20 px-3 py-1.5 text-xs font-semibold text-amber-200 transition hover:bg-amber-500/30 disabled:opacity-50"
                >
                  <Plus className="h-3.5 w-3.5" />
                  {creatingPatrol ? '创建中...' : '创建巡逻'}
                </button>
              </div>
            </form>
          </section>
        </>
      )}

      {/* ==================== 远程通道（Channels） ==================== */}
      {showChannels && (
        <>
          <section className="rounded-xl border border-zinc-800/90 bg-zinc-900/60 p-3.5">
            <div className="flex items-center justify-between gap-2">
              <div className="flex items-center gap-2">
                <Radio className="h-4 w-4 text-emerald-400" />
                <h3 className="text-xs font-semibold text-zinc-100">
                  零端口远程消息通道（{channels.length}）
                </h3>
              </div>
              <button
                type="button"
                onClick={() => void loadAll()}
                disabled={loading}
                className="inline-flex items-center gap-1 rounded-lg border border-zinc-800 bg-zinc-950 px-2 py-1 text-[11px] text-zinc-400 transition hover:text-zinc-100 disabled:opacity-50"
              >
                <RefreshCw
                  className={`h-3 w-3 ${loading ? 'animate-spin' : ''}`}
                />
                刷新
              </button>
            </div>

            <div className="mt-2.5 flex items-start gap-2 rounded-lg border border-emerald-500/25 bg-emerald-500/10 px-2.5 py-2 text-[11px] text-emerald-200">
              <ShieldCheck className="mt-0.5 h-3.5 w-3.5 shrink-0 text-emerald-400" />
              <span>
                全通道严格遵循 <strong>0 监听端口</strong> 安全基线：Telegram
                使用出站长轮询 + <code className="font-mono">allowed_chat_ids</code>{' '}
                白名单；飞书采用 HMAC-SHA256 签名；所有凭据仅保存环境变量名，绝不落盘明文密钥。
              </span>
            </div>

            <div className="mt-3 space-y-2.5">
              {channels.length === 0 ? (
                <div className="rounded-lg border border-dashed border-zinc-800 py-5 text-center text-xs text-zinc-500">
                  暂无远程通道，请在下方添加 Telegram / 飞书 / 通用 Webhook
                </div>
              ) : (
                channels.map((ch) => {
                  const testRes = testResultsById[ch.id];
                  const isTesting = testingChannelId === ch.id;
                  return (
                    <div
                      key={ch.id}
                      className="rounded-xl border border-zinc-800 bg-zinc-950/75 p-3"
                    >
                      <div className="flex flex-wrap items-start justify-between gap-2">
                        <div className="min-w-0 flex-1">
                          <div className="flex flex-wrap items-center gap-1.5">
                            <span className="text-xs font-semibold text-zinc-100">
                              {ch.name}
                            </span>
                            <span className="rounded border border-sky-500/30 bg-sky-500/10 px-1.5 py-0.5 text-[10px] text-sky-300">
                              {getChannelKindLabel(ch.kind)}
                            </span>
                            <span
                              className={`rounded border px-1.5 py-0.5 text-[10px] font-medium ${
                                ch.enabled
                                  ? 'border-emerald-500/35 bg-emerald-500/15 text-emerald-300'
                                  : 'border-zinc-700 bg-zinc-800 text-zinc-400'
                              }`}
                            >
                              {ch.enabled ? '已启用' : '已禁用'}
                            </span>
                          </div>

                          {/* 环境变量引用摘要（绝不展示明文密钥） */}
                          <div className="mt-2 flex flex-wrap gap-1.5 font-mono text-[10px] text-zinc-400">
                            {ch.token_env && (
                              <span className="rounded border border-zinc-800 bg-zinc-900 px-1.5 py-0.5">
                                token_env: {ch.token_env}
                              </span>
                            )}
                            {ch.webhook_url_env && (
                              <span className="rounded border border-zinc-800 bg-zinc-900 px-1.5 py-0.5">
                                webhook_url_env: {ch.webhook_url_env}
                              </span>
                            )}
                            {ch.signing_secret_env && (
                              <span className="rounded border border-zinc-800 bg-zinc-900 px-1.5 py-0.5">
                                signing_secret_env: {ch.signing_secret_env}
                              </span>
                            )}
                            {ch.kind === 'telegram' && (
                              <span className="rounded border border-emerald-500/25 bg-emerald-500/10 px-1.5 py-0.5 text-emerald-300">
                                白名单:{' '}
                                {ch.allowed_chat_ids.length > 0
                                  ? ch.allowed_chat_ids.join(', ')
                                  : '空（拒绝所有外部入站）'}
                              </span>
                            )}
                            {ch.kind === 'telegram' && (
                              <span className="rounded border border-zinc-800 bg-zinc-900 px-1.5 py-0.5">
                                poll_inbound: {ch.poll_inbound ? '开启' : '关闭'}
                              </span>
                            )}
                          </div>

                          {testRes && (
                            <div
                              className={`mt-2 flex items-center gap-1.5 rounded-lg border px-2.5 py-1.5 text-[11px] ${
                                testRes.ok
                                  ? 'border-emerald-500/35 bg-emerald-500/10 text-emerald-200'
                                  : 'border-rose-500/35 bg-rose-500/10 text-rose-200'
                              }`}
                            >
                              {testRes.ok ? (
                                <CheckCircle2 className="h-3.5 w-3.5 shrink-0 text-emerald-400" />
                              ) : (
                                <XCircle className="h-3.5 w-3.5 shrink-0 text-rose-400" />
                              )}
                              <span>
                                {testRes.message}
                                {testRes.status_code !== null
                                  ? ` (HTTP ${testRes.status_code})`
                                  : ''}
                              </span>
                            </div>
                          )}
                        </div>

                        <div className="flex shrink-0 items-center gap-1.5">
                          <button
                            type="button"
                            disabled={isTesting}
                            onClick={() => void handleTestChannel(ch)}
                            className="inline-flex items-center gap-1 rounded-lg border border-emerald-500/40 bg-emerald-500/15 px-2.5 py-1 text-[11px] font-semibold text-emerald-200 transition hover:bg-emerald-500/25 disabled:opacity-50"
                          >
                            <Send className="h-3 w-3" />
                            {isTesting ? '测试中...' : '测试连通'}
                          </button>

                          <button
                            type="button"
                            onClick={() => handleEditChannel(ch)}
                            className="rounded-lg border border-zinc-700 bg-zinc-900 px-2 py-1 text-[11px] text-zinc-300 transition hover:bg-zinc-800"
                          >
                            编辑
                          </button>

                          <button
                            type="button"
                            onClick={() => void handleDeleteChannel(ch)}
                            title="删除通道"
                            className="rounded-lg border border-zinc-800 bg-zinc-900 p-1.5 text-zinc-400 transition hover:border-rose-500/40 hover:text-rose-300"
                          >
                            <Trash2 className="h-3 w-3" />
                          </button>
                        </div>
                      </div>
                    </div>
                  );
                })
              )}
            </div>
          </section>

          {/* 新增 / 更新远程通道表单 */}
          <section className="rounded-xl border border-zinc-800/90 bg-zinc-900/60 p-3.5">
            <div className="flex items-center justify-between gap-2">
              <div className="flex items-center gap-2">
                <Webhook className="h-4 w-4 text-sky-400" />
                <h3 className="text-xs font-semibold text-zinc-100">
                  {editingChannelId ? '编辑远程通道' : '新增远程通道'}
                </h3>
              </div>
              {editingChannelId && (
                <button
                  type="button"
                  onClick={resetChannelForm}
                  className="text-[11px] text-zinc-400 hover:text-zinc-200"
                >
                  取消编辑
                </button>
              )}
            </div>

            <form
              onSubmit={(e) => void handleUpsertChannel(e)}
              className="mt-3 space-y-2.5"
            >
              <div className="grid grid-cols-2 gap-2">
                <div>
                  <label className="mb-1 block text-[11px] text-zinc-400">
                    通道名称
                  </label>
                  <input
                    type="text"
                    value={channelName}
                    onChange={(e) => setChannelName(e.target.value)}
                    placeholder="例如：个人 Telegram 助手"
                    className="w-full rounded-lg border border-zinc-800 bg-zinc-950 px-2.5 py-1.5 text-xs text-zinc-100 outline-none focus:border-emerald-500/60"
                  />
                </div>
                <div>
                  <label className="mb-1 block text-[11px] text-zinc-400">
                    通道类型
                  </label>
                  <select
                    value={channelKind}
                    onChange={(e) => {
                      const next = e.target.value as ChannelKind;
                      setChannelKind(next);
                      if (next === 'feishu') {
                        setChannelWebhookUrlEnv('KEEL_FEISHU_WEBHOOK_URL');
                        setChannelSigningSecretEnv(
                          'KEEL_FEISHU_SIGNING_SECRET',
                        );
                      } else if (next === 'generic_webhook') {
                        setChannelWebhookUrlEnv('KEEL_WEBHOOK_URL');
                        setChannelSigningSecretEnv('KEEL_WEBHOOK_SECRET');
                      }
                    }}
                    className="w-full rounded-lg border border-zinc-800 bg-zinc-950 px-2.5 py-1.5 text-xs text-zinc-100 outline-none focus:border-emerald-500/60"
                  >
                    <option value="telegram">
                      Telegram（出站长轮询 · 0 端口）
                    </option>
                    <option value="feishu">飞书（HMAC-SHA256 签名）</option>
                    <option value="generic_webhook">通用 Webhook</option>
                  </select>
                </div>
              </div>

              {channelKind === 'telegram' ? (
                <div className="grid grid-cols-2 gap-2">
                  <div>
                    <label className="mb-1 block text-[11px] text-zinc-400">
                      Bot Token 环境变量名（token_env）
                    </label>
                    <input
                      type="text"
                      value={channelTokenEnv}
                      onChange={(e) => setChannelTokenEnv(e.target.value)}
                      placeholder="KEEL_TG_BOT_TOKEN"
                      className="w-full rounded-lg border border-zinc-800 bg-zinc-950 px-2.5 py-1.5 font-mono text-xs text-zinc-100 outline-none focus:border-emerald-500/60"
                    />
                  </div>
                  <div>
                    <label className="mb-1 block text-[11px] text-zinc-400">
                      白名单 allowed_chat_ids（逗号分隔）
                    </label>
                    <input
                      type="text"
                      value={channelAllowedChatIds}
                      onChange={(e) => setChannelAllowedChatIds(e.target.value)}
                      placeholder="10086001, -100200300"
                      className="w-full rounded-lg border border-zinc-800 bg-zinc-950 px-2.5 py-1.5 font-mono text-xs text-zinc-100 outline-none focus:border-emerald-500/60"
                    />
                  </div>
                  <div className="col-span-2">
                    <label className="mb-1 block text-[11px] text-zinc-400">
                      可选 API Base URL（默认 https://api.telegram.org）
                    </label>
                    <input
                      type="text"
                      value={channelApiBaseUrl}
                      onChange={(e) => setChannelApiBaseUrl(e.target.value)}
                      placeholder="https://api.telegram.org"
                      className="w-full rounded-lg border border-zinc-800 bg-zinc-950 px-2.5 py-1.5 font-mono text-xs text-zinc-100 outline-none focus:border-emerald-500/60"
                    />
                  </div>
                </div>
              ) : (
                <div className="grid grid-cols-2 gap-2">
                  <div>
                    <label className="mb-1 block text-[11px] text-zinc-400">
                      Webhook URL 环境变量名（webhook_url_env）
                    </label>
                    <input
                      type="text"
                      value={channelWebhookUrlEnv}
                      onChange={(e) => setChannelWebhookUrlEnv(e.target.value)}
                      placeholder={
                        channelKind === 'feishu'
                          ? 'KEEL_FEISHU_WEBHOOK_URL'
                          : 'KEEL_WEBHOOK_URL'
                      }
                      className="w-full rounded-lg border border-zinc-800 bg-zinc-950 px-2.5 py-1.5 font-mono text-xs text-zinc-100 outline-none focus:border-emerald-500/60"
                    />
                  </div>
                  <div>
                    <label className="mb-1 block text-[11px] text-zinc-400">
                      签名密钥环境变量名（signing_secret_env）
                    </label>
                    <input
                      type="text"
                      value={channelSigningSecretEnv}
                      onChange={(e) =>
                        setChannelSigningSecretEnv(e.target.value)
                      }
                      placeholder={
                        channelKind === 'feishu'
                          ? 'KEEL_FEISHU_SIGNING_SECRET'
                          : '可选：KEEL_WEBHOOK_SECRET'
                      }
                      className="w-full rounded-lg border border-zinc-800 bg-zinc-950 px-2.5 py-1.5 font-mono text-xs text-zinc-100 outline-none focus:border-emerald-500/60"
                    />
                  </div>
                </div>
              )}

              <div className="flex flex-wrap items-center justify-between gap-2 pt-1">
                <div className="flex items-center gap-4 text-[11px] text-zinc-300">
                  <label className="inline-flex cursor-pointer items-center gap-1.5">
                    <input
                      type="checkbox"
                      checked={channelEnabled}
                      onChange={(e) => setChannelEnabled(e.target.checked)}
                      className="rounded border-zinc-700 bg-zinc-900 accent-emerald-500"
                    />
                    启用通道
                  </label>
                  {channelKind === 'telegram' && (
                    <label className="inline-flex cursor-pointer items-center gap-1.5">
                      <input
                        type="checkbox"
                        checked={channelPollInbound}
                        onChange={(e) => setChannelPollInbound(e.target.checked)}
                        className="rounded border-zinc-700 bg-zinc-900 accent-sky-500"
                      />
                      启用入站长轮询（getUpdates）
                    </label>
                  )}
                </div>

                <button
                  type="submit"
                  disabled={savingChannel}
                  className="inline-flex items-center gap-1.5 rounded-lg border border-emerald-500/45 bg-emerald-500/20 px-3 py-1.5 text-xs font-semibold text-emerald-200 transition hover:bg-emerald-500/30 disabled:opacity-50"
                >
                  <Plus className="h-3.5 w-3.5" />
                  {savingChannel
                    ? '保存中...'
                    : editingChannelId
                      ? '更新通道配置'
                      : '保存远程通道'}
                </button>
              </div>
            </form>
          </section>
        </>
      )}
    </div>
  );
}
