// Personal Agent 桌面级双栏控制台（统一深海黑曜石 + 深海蓝品牌视觉，零冗余标签）
import { useCallback, useEffect, useRef, useState } from 'react';
import {
  ArrowUp,
  Brain,
  CheckCircle2,
  ChevronDown,
  ChevronRight,
  Clock,
  Monitor,
  Radio,
  RefreshCw,
  Trash2,
  XCircle,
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

function isDiveToolName(toolName: string): boolean {
  return toolName === 'dive_observe' || toolName === 'dive_action';
}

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

/** 极简内联工具调用折叠行（无多余类别标签框，点击展开参数与摘要） */
function ToolCallRow({ record }: { record: BotToolCallRecord }) {
  const [expanded, setExpanded] = useState(false);
  const isDive = isDiveToolName(record.tool_name);

  return (
    <div className="overflow-hidden rounded-[7px] border border-white/[0.065] bg-[#141821]">
      <button
        type="button"
        onClick={() => setExpanded((prev) => !prev)}
        className="flex w-full items-center justify-between gap-2 px-2.5 py-1.5 text-left transition hover:bg-white/[0.03]"
      >
        <div className="flex min-w-0 items-center gap-2">
          {expanded ? (
            <ChevronDown className="h-3 w-3 shrink-0 text-slate-500" />
          ) : (
            <ChevronRight className="h-3 w-3 shrink-0 text-slate-500" />
          )}
          <span
            className={`h-1.5 w-1.5 shrink-0 rounded-full ${
              isDive ? 'bg-sky-400' : 'bg-slate-400'
            }`}
          />
          <span className="shrink-0 font-mono text-[11px] font-medium text-slate-200">
            {record.tool_name}
          </span>
          {!expanded && (
            <span className="hidden truncate text-[11px] text-slate-500 sm:inline">
              — {record.output_summary}
            </span>
          )}
        </div>

        <div className="flex shrink-0 items-center gap-2 font-mono text-[10px] tabular-nums">
          <span className="text-slate-600">{record.duration_ms}ms</span>
          {record.success ? (
            <CheckCircle2 className="h-3 w-3 text-emerald-400" />
          ) : (
            <XCircle className="h-3 w-3 text-rose-400" />
          )}
        </div>
      </button>

      {expanded && (
        <div className="space-y-1.5 border-t border-white/[0.055] bg-[#0c0f15] px-3 py-2 text-[11px]">
          <div className="font-mono text-[10px] text-slate-500">
            参数：{record.arguments_json || '{}'}
          </div>
          <div className="whitespace-pre-wrap leading-relaxed text-slate-300">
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
    <div className="flex h-full min-h-0 min-w-0 flex-col overflow-hidden bg-[#0b0d12] lg:flex-row">
      {/* 左侧主栏：清爽编辑感总控对话流 */}
      <section className="flex min-h-0 min-w-0 flex-1 flex-col overflow-hidden border-b border-white/[0.065] lg:border-r lg:border-b-0">
        {/* 统一 40px 视图顶栏 */}
        <div className="flex h-10 shrink-0 items-center justify-between gap-2 border-b border-white/[0.065] bg-[#0f1219] px-4">
          <div className="flex min-w-0 items-center gap-2">
            <span className="h-2 w-2 shrink-0 rounded-full bg-emerald-400" />
            <span className="text-[12.5px] font-semibold text-slate-100">
              Personal Bot
            </span>
            {brainConfig && (
              <span className="truncate font-mono text-[11px] text-slate-500">
                · {getBrainSummary(brainConfig)}
              </span>
            )}
          </div>

          <div className="flex items-center gap-1">
            <button
              type="button"
              onClick={() => void loadChatState()}
              disabled={loadingHistory}
              title="刷新对话记录"
              className="keel-btn-ghost h-7 w-7 px-0"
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
          </div>
        </div>

        {/* 对话历史区：干净留白、无冗余来源框 */}
        <div className="min-h-0 flex-1 space-y-6 overflow-y-auto px-5 py-5">
          {messages.length === 0 ? (
            <div className="flex h-full flex-col items-center justify-center p-8 text-center">
              <KeelLogo variant="tile" size={44} />
              <div className="mt-3 text-sm font-medium text-slate-200">
                向 Personal Bot 下达跨仓库或桌面协同指令
              </div>
              <p className="mt-1 max-w-md text-xs leading-relaxed text-slate-500">
                查看实时进程内存与费用、扫描跨分支冲突雷达、安全休眠空闲 Agent，或通过 KeelDive 观测屏幕并安全预览桌面操作。
              </p>
            </div>
          ) : (
            messages.map((msg) => {
              const isUser = msg.role === 'user';
              const sourceLabel = getSourceLabel(msg.source);

              if (isUser) {
                return (
                  <div key={msg.id} className="flex flex-col items-end">
                    <div className="max-w-[85%] rounded-lg border border-white/[0.08] bg-[#161c28] px-3.5 py-2.5 text-[12.5px] leading-relaxed text-slate-100">
                      <div className="whitespace-pre-wrap">{msg.content}</div>
                    </div>
                    <div className="mt-1 font-mono text-[10px] text-slate-600">
                      {sourceLabel} · {formatRelativeTime(msg.created_at)}
                    </div>
                  </div>
                );
              }

              return (
                <div key={msg.id} className="flex items-start gap-3">
                  <div className="mt-0.5 flex h-6 w-6 shrink-0 items-center justify-center rounded-md border border-white/[0.08] bg-[#141821]">
                    <KeelLogo variant="mark" size={15} />
                  </div>
                  <div className="min-w-0 flex-1 space-y-2.5">
                    <div className="flex items-center gap-2 text-[11px]">
                      <span className="font-semibold text-slate-200">Personal Bot</span>
                      <span className="font-mono text-[10px] text-slate-500">
                        {sourceLabel !== '应用' ? `${sourceLabel} · ` : ''}
                        {formatRelativeTime(msg.created_at)}
                      </span>
                    </div>

                    {msg.tool_calls && msg.tool_calls.length > 0 && (
                      <div className="space-y-1.5">
                        {msg.tool_calls.map((tc) => (
                          <ToolCallRow key={tc.id} record={tc} />
                        ))}
                      </div>
                    )}

                    <div className="whitespace-pre-wrap text-[12.5px] leading-[1.68] text-slate-200">
                      {msg.content}
                    </div>
                  </div>
                </div>
              );
            })
          )}
          <div ref={feedEndRef} />
        </div>

        {/* 底部统一悬浮输入工作盒 */}
        <div className="shrink-0 border-t border-white/[0.065] bg-[#0f1219] px-4 py-3">
          <div className="mb-2 flex flex-wrap gap-1.5">
            {QUICK_PROMPTS.map((chip) => (
              <button
                key={chip}
                type="button"
                disabled={sending}
                onClick={() => void sendPrompt(chip)}
                className="inline-flex h-6 items-center rounded-md border border-white/[0.07] bg-[#141821] px-2.5 text-[11px] text-slate-400 transition hover:border-white/[0.15] hover:text-slate-100 disabled:opacity-40"
              >
                {chip}
              </button>
            ))}
          </div>

          <div className="relative rounded-lg border border-white/[0.09] bg-[#0c0f15] transition focus-within:border-sky-400/50">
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
              placeholder="输入自然语言指令，例如「检查内存和费用」「扫描冲突」「看前台屏幕」..."
              className="w-full resize-none bg-transparent py-2.5 pr-12 pl-3 text-[12.5px] text-slate-100 placeholder:text-slate-600 outline-none disabled:opacity-60"
            />
            <button
              type="button"
              disabled={sending || !inputText.trim()}
              onClick={() => void sendPrompt(inputText)}
              title="发送指令 (Enter)"
              className="absolute right-2 bottom-2 inline-flex h-7 w-7 items-center justify-center rounded-md bg-[#2563eb] text-white transition hover:bg-[#3b82f6] disabled:bg-white/[0.06] disabled:text-slate-600"
            >
              <ArrowUp className="h-4 w-4" />
            </button>
          </div>
        </div>
      </section>

      {/* 右侧检查器面板：固定宽度防止 1440px 下裁切，4-Tab 统一深海蓝下划线 */}
      <aside className="flex min-h-0 min-w-0 w-full shrink-0 flex-col overflow-hidden bg-[#0f1219] lg:w-[440px] xl:w-[460px]">
        <div className="flex h-10 shrink-0 items-center justify-between gap-0.5 border-b border-white/[0.065] px-2">
          {[
            { id: 'memory' as const, label: '记忆与大脑', icon: Brain },
            { id: 'dive' as const, label: 'KeelDive 桌面', icon: Monitor },
            { id: 'patrol' as const, label: '定时巡逻', icon: Clock },
            { id: 'channels' as const, label: '远程通道', icon: Radio },
          ].map((tab) => {
            const Icon = tab.icon;
            const active = rightTab === tab.id;
            return (
              <button
                key={tab.id}
                type="button"
                onClick={() => setRightTab(tab.id)}
                className={`relative inline-flex h-full flex-1 items-center justify-center gap-1 whitespace-nowrap px-1.5 text-[11px] font-medium transition ${
                  active ? 'text-slate-100' : 'text-slate-500 hover:text-slate-300'
                }`}
              >
                <Icon
                  className={`h-3.5 w-3.5 shrink-0 ${
                    active ? 'text-sky-400' : 'opacity-70'
                  }`}
                />
                <span>{tab.label}</span>
                {active && (
                  <span className="absolute right-2 bottom-0 left-2 h-[2px] rounded-full bg-sky-400" />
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
    </div>
  );
}
