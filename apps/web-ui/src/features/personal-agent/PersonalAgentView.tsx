// Personal Agent 桌面级双栏控制台（对标 Orca / Mira：对话优先 + 无框折叠工具摘要 + 圆形白底发送 Composer + 可折叠检查器）
import { useCallback, useEffect, useRef, useState } from 'react';
import {
  ArrowUp,
  Check,
  ChevronDown,
  ChevronRight,
  PanelRight,
  RefreshCw,
  Trash2,
  X,
} from 'lucide-react';
import { KeelLogo } from '../../components/KeelLogo';
import { keelBridge } from '../../lib/bridge';
import { formatRelativeTime } from '../../lib/format';
import type {
  BotBrainConfig,
  BotChatResult,
  BotMessage,
  BotToolCallRecord,
  DiveExecutorStatus,
} from '../../lib/types';
import { BotMemoryPanel } from './BotMemoryPanel';
import { DiveControlPanel } from './DiveControlPanel';
import { PatrolAndChannelsPanel } from './PatrolAndChannelsPanel';

interface PersonalAgentViewProps {
  eventVersion?: number;
  latestDiveStatus?: DiveExecutorStatus | null;
  onWorkspaceMutated?: () => void;
}

type AgentControlTab = 'memory' | 'dive' | 'patrol' | 'channels';

const QUICK_PROMPTS: string[] = [
  '看屏幕状态并汇报内存与费用',
  '扫描跨分支冲突雷达',
  '安全休眠所有空闲 Agent',
];

function getSourceLabel(source: string): string {
  switch (source) {
    case 'floating_bar':
      return '浮动栏';
    case 'telegram':
      return 'Telegram';
    case 'feishu':
      return '飞书';
    case 'patrol':
      return '巡逻';
    case 'cli':
      return 'CLI';
    case 'webhook':
      return 'Webhook';
    default:
      return '应用';
  }
}

function getBrainSummary(cfg: BotBrainConfig): string {
  if (cfg.provider === 'local_cli') {
    const cli = cfg.cli_agent ? cfg.cli_agent.toUpperCase() : 'CLI';
    return `${cli} CLI`;
  }
  if (cfg.model) {
    return `${cfg.provider} · ${cfg.model}`;
  }
  return cfg.provider;
}

/** 对标 Orca / Mira 的无框极简工具调用行（常态单行低噪灰字，点击展开参数与详情） */
function ToolCallRow({ record }: { record: BotToolCallRecord }) {
  const [expanded, setExpanded] = useState(false);

  return (
    <div className="text-[11.5px]">
      <button
        type="button"
        onClick={() => setExpanded((prev) => !prev)}
        className="group flex max-w-full items-center gap-1.5 rounded-md py-0.5 text-left text-zinc-500 transition hover:text-zinc-200"
      >
        {record.success ? (
          <Check className="h-3 w-3 shrink-0 text-emerald-400/80" />
        ) : (
          <X className="h-3 w-3 shrink-0 text-rose-400" />
        )}
        <span className="shrink-0 font-mono text-zinc-400 group-hover:text-zinc-100">
          {record.tool_name}
        </span>
        {!expanded && (
          <span className="truncate text-zinc-500">
            · {record.output_summary}
          </span>
        )}
        <span className="shrink-0 font-mono text-[10.5px] text-zinc-600 tabular-nums">
          {record.duration_ms}ms
        </span>
        {expanded ? (
          <ChevronDown className="h-3 w-3 shrink-0 text-zinc-600" />
        ) : (
          <ChevronRight className="h-3 w-3 shrink-0 text-zinc-600" />
        )}
      </button>

      {expanded && (
        <div className="mt-1 mb-1.5 ml-4 space-y-1 border-l border-white/[0.08] pl-3 text-[11px]">
          <div className="font-mono text-[10px] text-zinc-500">
            参数：{record.arguments_json || '{}'}
          </div>
          <div className="whitespace-pre-wrap leading-relaxed text-zinc-300">
            {record.output_summary}
          </div>
        </div>
      )}
    </div>
  );
}

export function PersonalAgentView({
  eventVersion = 0,
  latestDiveStatus = null,
  onWorkspaceMutated,
}: PersonalAgentViewProps) {
  const [rightTab, setRightTab] = useState<AgentControlTab>('memory');
  const [inspectorOpen, setInspectorOpen] = useState(true);
  const [messages, setMessages] = useState<BotMessage[]>([]);
  const [brainConfig, setBrainConfig] = useState<BotBrainConfig | null>(null);
  const [loadingHistory, setLoadingHistory] = useState(false);
  const [sending, setSending] = useState(false);
  const [clearing, setClearing] = useState(false);
  const [inputText, setInputText] = useState('');
  const [panelRefreshToken, setPanelRefreshToken] = useState(0);

  const feedEndRef = useRef<HTMLDivElement | null>(null);

  const loadChatState = useCallback(async () => {
    setLoadingHistory(true);
    try {
      const [histResp, cfgResp] = await Promise.all([
        keelBridge.call<{ messages: BotMessage[] }>('bot.history', { limit: 80 }),
        keelBridge.call<BotBrainConfig>('bot.get_config'),
      ]);
      setMessages(histResp.messages ?? []);
      setBrainConfig(cfgResp);
    } catch (err) {
      keelBridge.notifyToast({
        title: '加载 Personal Bot 对话流失败',
        detail: err instanceof Error ? err.message : String(err),
        tone: 'error',
      });
    } finally {
      setLoadingHistory(false);
    }
  }, []);

  useEffect(() => {
    void loadChatState();
  }, [loadChatState, eventVersion]);

  useEffect(() => {
    if (eventVersion > 0) {
      setPanelRefreshToken((t) => t + 1);
    }
  }, [eventVersion]);

  useEffect(() => {
    feedEndRef.current?.scrollIntoView({ behavior: 'smooth' });
  }, [messages.length]);

  const sendPrompt = async (rawText: string) => {
    const trimmed = rawText.trim();
    if (!trimmed || sending) return;

    setSending(true);
    setInputText('');
    try {
      const res = await keelBridge.call<BotChatResult>('bot.chat', {
        message: trimmed,
        source: 'app',
      });
      await loadChatState();
      setPanelRefreshToken((t) => t + 1);
      if (
        res.tool_calls.some((tc) =>
          [
            'suspend_idle',
            'create_worktree',
            'create_race',
            'queue_prompt',
            'create_checkpoint',
          ].includes(tc.tool_name),
        )
      ) {
        onWorkspaceMutated?.();
      }
    } catch (err) {
      setInputText(trimmed);
      keelBridge.notifyToast({
        title: '发送指令给 Personal Bot 失败',
        detail: err instanceof Error ? err.message : String(err),
        tone: 'error',
      });
    } finally {
      setSending(false);
    }
  };

  const handleClearHistory = async () => {
    if (clearing || messages.length === 0) return;
    setClearing(true);
    try {
      const res = await keelBridge.call<{ cleared_count: number }>(
        'bot.clear_history',
      );
      setMessages([]);
      keelBridge.notifyToast({
        title: `已清空 ${res.cleared_count} 条历史对话`,
        tone: 'info',
      });
    } catch (err) {
      keelBridge.notifyToast({
        title: '清空历史失败',
        detail: err instanceof Error ? err.message : String(err),
        tone: 'error',
      });
    } finally {
      setClearing(false);
    }
  };

  return (
    <div className="flex h-full min-h-0 min-w-0 flex-col overflow-hidden bg-[#0d0d0f] lg:flex-row">
      {/* 左侧主栏：对话绝对主角（对标 Orca / Mira 无框对话流 + 大圆角 Composer） */}
      <section className="flex min-h-0 min-w-0 flex-1 flex-col overflow-hidden border-b border-white/[0.065] lg:border-r lg:border-b-0">
        {/* 极简 38px 顶栏 */}
        <div className="flex h-[38px] shrink-0 items-center justify-between gap-2 border-b border-white/[0.065] bg-[#121214] px-4">
          <div className="flex min-w-0 items-center gap-2">
            <span className="h-1.5 w-1.5 shrink-0 rounded-full bg-emerald-400" />
            <span className="text-[12.5px] font-semibold text-zinc-100">
              Personal Bot
            </span>
            {brainConfig && (
              <span className="truncate font-mono text-[11px] text-zinc-500">
                · {getBrainSummary(brainConfig)}
              </span>
            )}
          </div>

          <div className="flex items-center gap-0.5">
            <button
              type="button"
              onClick={() => void loadChatState()}
              disabled={loadingHistory}
              title="刷新对话记录"
              className="keel-btn-ghost h-7 w-7 p-0"
            >
              <RefreshCw className={`h-3.5 w-3.5 ${loadingHistory ? 'animate-spin' : ''}`} />
            </button>
            <button
              type="button"
              onClick={() => void handleClearHistory()}
              disabled={clearing || messages.length === 0}
              title="清空对话记录"
              className="keel-btn-ghost h-7 px-2 text-[11.5px] hover:text-rose-300"
            >
              <Trash2 className="h-3 w-3" />
              清空
            </button>
            <button
              type="button"
              onClick={() => setInspectorOpen((v) => !v)}
              title={inspectorOpen ? '收起右侧面板' : '展开右侧面板'}
              className={`keel-btn-ghost h-7 w-7 p-0 ${
                inspectorOpen ? 'text-zinc-200' : 'text-zinc-500'
              }`}
            >
              <PanelRight className="h-3.5 w-3.5" />
            </button>
          </div>
        </div>

        {/* 舒展留白的对话历史流 */}
        <div className="min-h-0 flex-1 overflow-y-auto px-6 py-6">
          <div className="mx-auto max-w-2xl space-y-6">
            {messages.length === 0 ? (
              <div className="flex flex-col items-center justify-center py-20 text-center">
                <KeelLogo variant="tile" size={40} />
                <div className="mt-3 text-sm font-medium text-zinc-200">
                  向 Personal Bot 下达跨仓库或桌面协同指令
                </div>
                <p className="mt-1 max-w-md text-xs leading-relaxed text-zinc-500">
                  查看内存与费用、扫描跨分支冲突、休眠空闲会话，或通过 KeelDive 观测屏幕并安全预览桌面操作。
                </p>
              </div>
            ) : (
              messages.map((msg) => {
                const isUser = msg.role === 'user';
                const sourceLabel = getSourceLabel(msg.source);

                if (isUser) {
                  return (
                    <div key={msg.id} className="flex flex-col items-end">
                      <div className="max-w-[82%] rounded-2xl bg-[#1f1f24] px-4 py-2.5 text-[13px] leading-relaxed text-zinc-100">
                        <div className="whitespace-pre-wrap">{msg.content}</div>
                      </div>
                      <div className="mt-1 pr-1 font-mono text-[10px] text-zinc-600">
                        {sourceLabel} · {formatRelativeTime(msg.created_at)}
                      </div>
                    </div>
                  );
                }

                return (
                  <div key={msg.id} className="flex items-start gap-3">
                    <div className="mt-0.5 flex h-6 w-6 shrink-0 items-center justify-center rounded-md border border-white/[0.08] bg-[#161619]">
                      <KeelLogo variant="mark" size={14} />
                    </div>
                    <div className="min-w-0 flex-1 space-y-2">
                      <div className="flex items-center gap-2 text-[11px]">
                        <span className="font-medium text-zinc-200">Personal Bot</span>
                        <span className="font-mono text-[10px] text-zinc-600">
                          {sourceLabel !== '应用' ? `${sourceLabel} · ` : ''}
                          {formatRelativeTime(msg.created_at)}
                        </span>
                      </div>

                      {msg.tool_calls && msg.tool_calls.length > 0 && (
                        <div className="space-y-0.5">
                          {msg.tool_calls.map((tc) => (
                            <ToolCallRow key={tc.id} record={tc} />
                          ))}
                        </div>
                      )}

                      <div className="whitespace-pre-wrap text-[13px] leading-[1.7] text-zinc-200">
                        {msg.content}
                      </div>
                    </div>
                  </div>
                );
              })
            )}
            <div ref={feedEndRef} />
          </div>
        </div>

        {/* 底部统一大圆角 Composer（对标 Orca / Mira：无外部悬浮杂盒，纯白底黑箭头圆钮） */}
        <div className="shrink-0 px-6 pb-5 pt-2">
          <div className="mx-auto max-w-2xl rounded-xl border border-white/[0.1] bg-[#161619] transition focus-within:border-white/[0.22]">
            <textarea
              rows={2}
              value={inputText}
              onChange={(e) => setInputText(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === 'Enter' && !e.shiftKey) {
                  e.preventDefault();
                  void sendPrompt(inputText);
                }
              }}
              disabled={sending}
              placeholder="输入指令，例如「检查内存和费用」「扫描冲突」「看前台屏幕」..."
              className="w-full resize-none bg-transparent px-3.5 pt-3 pb-1 text-[13px] text-zinc-100 placeholder:text-zinc-600 outline-none disabled:opacity-60"
            />

            <div className="flex items-center justify-between gap-2 px-3 pb-2.5 pt-1">
              <div className="flex min-w-0 flex-wrap items-center gap-1">
                {QUICK_PROMPTS.map((chip) => (
                  <button
                    key={chip}
                    type="button"
                    disabled={sending}
                    onClick={() => void sendPrompt(chip)}
                    className="rounded-md px-2 py-1 text-[11px] text-zinc-500 transition hover:bg-white/[0.05] hover:text-zinc-200 disabled:opacity-40"
                  >
                    {chip}
                  </button>
                ))}
              </div>

              <button
                type="button"
                disabled={sending || !inputText.trim()}
                onClick={() => void sendPrompt(inputText)}
                title="发送指令 (Enter)"
                className="inline-flex h-7 w-7 shrink-0 items-center justify-center rounded-full bg-[#f4f4f5] text-[#09090b] transition hover:bg-white disabled:bg-white/[0.08] disabled:text-zinc-600"
              >
                <ArrowUp className="h-4 w-4" />
              </button>
            </div>
          </div>
        </div>
      </section>

      {/* 右侧紧凑可折叠上下文面板 */}
      {inspectorOpen && (
        <aside className="flex min-h-0 min-w-0 w-full shrink-0 flex-col overflow-hidden bg-[#121214] lg:w-[392px] xl:w-[416px]">
          <div className="flex h-[38px] shrink-0 items-center border-b border-white/[0.065] px-2">
            {[
              { id: 'memory' as const, label: '大脑与记忆' },
              { id: 'dive' as const, label: 'KeelDive' },
              { id: 'patrol' as const, label: '巡逻' },
              { id: 'channels' as const, label: '通道' },
            ].map((tab) => {
              const active = rightTab === tab.id;
              return (
                <button
                  key={tab.id}
                  type="button"
                  onClick={() => setRightTab(tab.id)}
                  className={`relative inline-flex h-full flex-1 items-center justify-center whitespace-nowrap px-2 text-[11.5px] font-medium transition ${
                    active ? 'text-zinc-100' : 'text-zinc-500 hover:text-zinc-300'
                  }`}
                >
                  <span>{tab.label}</span>
                  {active && (
                    <span className="absolute right-3 bottom-0 left-3 h-[2px] rounded-full bg-zinc-200" />
                  )}
                </button>
              );
            })}
          </div>

          <div className="min-h-0 flex-1 overflow-hidden">
            {rightTab === 'memory' && (
              <BotMemoryPanel
                refreshToken={panelRefreshToken}
                onConfigSaved={(cfg) => setBrainConfig(cfg)}
              />
            )}

            {rightTab === 'dive' && (
              <DiveControlPanel
                statusOverride={latestDiveStatus}
                refreshToken={panelRefreshToken}
              />
            )}

            {rightTab === 'patrol' && (
              <PatrolAndChannelsPanel
                section="patrol"
                refreshToken={panelRefreshToken}
                onPatrolRan={() => {
                  void loadChatState();
                  onWorkspaceMutated?.();
                }}
              />
            )}

            {rightTab === 'channels' && (
              <PatrolAndChannelsPanel
                section="channels"
                refreshToken={panelRefreshToken}
              />
            )}
          </div>
        </aside>
      )}
    </div>
  );
}
