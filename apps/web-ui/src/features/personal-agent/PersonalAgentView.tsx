// Personal Agent 桌面级双栏控制台（左侧无边框编排对话流 + 右侧 4-Tab 桌面检查器）
import { useCallback, useEffect, useRef, useState } from 'react';
import {
  ArrowUp,
  Bot,
  Brain,
  CheckCircle2,
  ChevronDown,
  ChevronRight,
  Clock,
  Monitor,
  Radio,
  RefreshCw,
  Sparkles,
  Trash2,
  XCircle,
} from 'lucide-react';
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
  '记住我偏好 Rust + Swift 极简架构',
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

/** 极简内联工具调用折叠条（Cursor / Linear 风格，去除重边框噪音） */
function ToolCallRow({ record }: { record: BotToolCallRecord }) {
  const [expanded, setExpanded] = useState(false);
  const isDive = isDiveToolName(record.tool_name);

  return (
    <div className="overflow-hidden rounded-md border border-white/[0.065] bg-[#12151b]">
      <button
        type="button"
        onClick={() => setExpanded((prev) => !prev)}
        className="flex w-full items-center justify-between gap-2 px-2.5 py-1.5 text-left transition hover:bg-white/[0.03]"
      >
        <div className="flex min-w-0 items-center gap-2">
          {expanded ? (
            <ChevronDown className="h-3 w-3 shrink-0 text-zinc-500" />
          ) : (
            <ChevronRight className="h-3 w-3 shrink-0 text-zinc-500" />
          )}
          <span
            className={`h-1.5 w-1.5 shrink-0 rounded-full ${
              isDive ? 'bg-emerald-400' : 'bg-sky-400'
            }`}
          />
          <span className="shrink-0 font-mono text-[10px] text-zinc-500">
            {isDive ? 'KeelDive' : 'Worker'}
          </span>
          <span className="truncate font-mono text-[11px] font-medium text-zinc-200">
            {record.tool_name}
          </span>
          {!expanded && (
            <span className="hidden truncate text-[11px] text-zinc-500 sm:inline">
              — {record.output_summary}
            </span>
          )}
        </div>

        <div className="flex shrink-0 items-center gap-2 font-mono text-[10px]">
          <span className="text-zinc-600">{record.duration_ms}ms</span>
          {record.success ? (
            <CheckCircle2 className="h-3 w-3 text-emerald-400" />
          ) : (
            <XCircle className="h-3 w-3 text-rose-400" />
          )}
        </div>
      </button>

      {expanded && (
        <div className="space-y-1.5 border-t border-white/[0.055] bg-[#0d0f13] px-3 py-2 text-[11px]">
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
    <div className="flex h-full min-h-0 min-w-0 flex-col overflow-hidden bg-[#0b0c0f] lg:flex-row">
      {/* 左侧主栏：无边框编辑感总控对话流 */}
      <section className="flex min-h-0 min-w-0 flex-1 flex-col overflow-hidden border-b border-white/[0.065] lg:border-r lg:border-b-0">
        {/* 顶部 40px 栏 */}
        <div className="flex h-10 shrink-0 items-center justify-between gap-2 border-b border-white/[0.065] bg-[#101216] px-4">
          <div className="flex min-w-0 items-center gap-2">
            <span className="h-2 w-2 rounded-full bg-emerald-400" />
            <span className="text-[12.5px] font-semibold text-zinc-100">
              Personal Bot
            </span>
            {brainConfig && (
              <span className="rounded bg-white/[0.05] px-1.5 py-0.5 font-mono text-[10.5px] text-zinc-400">
                {brainConfig.provider}
                {brainConfig.cli_agent ? ` · ${brainConfig.cli_agent}` : ''}
              </span>
            )}
            <span className="hidden text-[11px] text-zinc-500 xl:inline">
              双臂编排（Coding Workers + KeelDive）
            </span>
          </div>

          <div className="flex items-center gap-1">
            <button
              type="button"
              onClick={() => void loadChatState()}
              disabled={loadingHistory}
              title="刷新对话记录"
              className="inline-flex h-7 w-7 items-center justify-center rounded-md text-zinc-400 transition hover:bg-white/[0.06] hover:text-zinc-100 disabled:opacity-50"
            >
              <RefreshCw className={`h-3.5 w-3.5 ${loadingHistory ? 'animate-spin' : ''}`} />
            </button>
            <button
              type="button"
              onClick={() => void handleClearHistory()}
              disabled={clearing || messages.length === 0}
              title="清空对话记录"
              className="inline-flex h-7 items-center gap-1 rounded-md px-2 text-[11px] text-zinc-400 transition hover:bg-white/[0.06] hover:text-rose-300 disabled:opacity-35"
            >
              <Trash2 className="h-3 w-3" />
              清空
            </button>
          </div>
        </div>

        {/* 对话历史区（Cursor / Linear 风格：清爽留白、去除花哨彩色气泡） */}
        <div className="min-h-0 flex-1 space-y-5 overflow-y-auto px-5 py-5">
          {messages.length === 0 ? (
            <div className="flex h-full flex-col items-center justify-center p-8 text-center">
              <div className="flex h-10 w-10 items-center justify-center rounded-xl border border-white/[0.08] bg-[#14171d] text-emerald-400">
                <Bot className="h-5 w-5" />
              </div>
              <div className="mt-3 text-sm font-medium text-zinc-200">
                向 Personal Bot 下达跨仓库或桌面协同指令
              </div>
              <p className="mt-1 max-w-md text-xs leading-relaxed text-zinc-500">
                查看实时进程内存与费用、扫描跨分支冲突雷达、安全休眠空闲 Agent，或通过 KeelDive 观测屏幕与安全预览桌面操作。
              </p>
            </div>
          ) : (
            messages.map((msg) => {
              const isUser = msg.role === 'user';
              const sourceLabel = getSourceLabel(msg.source);

              if (isUser) {
                return (
                  <div key={msg.id} className="flex flex-col items-end">
                    <div className="max-w-[85%] rounded-lg border border-white/[0.08] bg-[#171b23] px-3.5 py-2.5 text-[12.5px] leading-relaxed text-zinc-100">
                      <div className="whitespace-pre-wrap">{msg.content}</div>
                    </div>
                    <div className="mt-1 flex items-center gap-1.5 font-mono text-[10px] text-zinc-600">
                      <span>{sourceLabel}</span>
                      <span>·</span>
                      <span>{formatRelativeTime(msg.created_at)}</span>
                    </div>
                  </div>
                );
              }

              return (
                <div key={msg.id} className="flex items-start gap-3">
                  <div className="mt-0.5 flex h-6 w-6 shrink-0 items-center justify-center rounded-md border border-white/[0.08] bg-[#14171d] text-emerald-400">
                    <Bot className="h-3.5 w-3.5" />
                  </div>
                  <div className="min-w-0 flex-1 space-y-2.5">
                    <div className="flex items-center gap-2 text-[11px]">
                      <span className="font-semibold text-zinc-200">Personal Bot</span>
                      <span className="rounded bg-white/[0.05] px-1.5 py-0.2 font-mono text-[10px] text-zinc-500">
                        {sourceLabel}
                      </span>
                      <span className="font-mono text-[10px] text-zinc-600">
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

                    <div className="whitespace-pre-wrap text-[12.5px] leading-[1.65] text-zinc-200">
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
        <div className="shrink-0 border-t border-white/[0.06] bg-[#0e1015] px-4 py-3">
          <div className="mb-2 flex flex-wrap gap-1.5">
            {QUICK_PROMPTS.map((chip) => (
              <button
                key={chip}
                type="button"
                disabled={sending}
                onClick={() => void sendPrompt(chip)}
                className="inline-flex items-center gap-1 rounded-md border border-white/[0.07] bg-[#14171d] px-2 py-1 text-[11px] text-zinc-400 transition hover:border-white/[0.15] hover:text-zinc-100 disabled:opacity-40"
              >
                <Sparkles className="h-2.5 w-2.5 text-zinc-500" />
                {chip}
              </button>
            ))}
          </div>

          <div className="relative rounded-lg border border-white/[0.09] bg-[#14171d] transition focus-within:border-white/[0.2]">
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
              className="w-full resize-none bg-transparent py-2.5 pr-12 pl-3 text-[12.5px] text-zinc-100 placeholder:text-zinc-600 outline-none disabled:opacity-60"
            />
            <button
              type="button"
              disabled={sending || !inputText.trim()}
              onClick={() => void sendPrompt(inputText)}
              title="发送指令 (Enter)"
              className="absolute right-2 bottom-2 inline-flex h-7 w-7 items-center justify-center rounded-md bg-emerald-500/85 text-[#090c0a] transition hover:bg-emerald-400 disabled:bg-white/[0.06] disabled:text-zinc-600"
            >
              <ArrowUp className="h-4 w-4" />
            </button>
          </div>
        </div>
      </section>

      {/* 右侧检查器面板：4-Tab 下划线式桌面切换栏 */}
      <aside className="flex min-h-0 min-w-0 w-full shrink-0 flex-col overflow-hidden bg-[#101216] lg:w-[440px] xl:w-[480px]">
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
                  active ? 'text-zinc-100' : 'text-zinc-500 hover:text-zinc-300'
                }`}
              >
                <Icon className="h-3.5 w-3.5 shrink-0 opacity-80" />
                <span>{tab.label}</span>
                {active && (
                  <span className="absolute right-1.5 bottom-0 left-1.5 h-[2px] rounded-full bg-emerald-400" />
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
