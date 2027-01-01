// Personal Agent 完整可视化控制面板（左侧总控对话编排流 + 右侧 4 Tab 控制面板）
import { useCallback, useEffect, useRef, useState } from 'react';
import {
  Bot,
  Brain,
  CheckCircle2,
  ChevronDown,
  ChevronRight,
  Clock,
  Cpu,
  Monitor,
  Radio,
  RefreshCw,
  Send,
  Sparkles,
  Trash2,
  Wrench,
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
  /** 来自 App 层的服务端实时事件版本号（bot_message / patrol_completed / channel_message） */
  eventVersion?: number;
  /** 最新推送的 KeelDive 状态 */
  latestDiveStatus?: DiveExecutorStatus | null;
  /** 当聊天工具链可能修改了工作区状态（如休眠/创建 Worktree/巡逻）时通知外层刷新 */
  onWorkspaceMutated?: () => void;
}

type AgentControlTab = 'memory' | 'dive' | 'patrol' | 'channels';

const QUICK_PROMPTS: string[] = [
  '看屏幕状态并汇报内存与费用',
  '扫描跨分支冲突雷达',
  '安全休眠所有空闲 Agent',
  '记住我偏好 Rust + Swift 极简架构',
];

/** 区分 KeelDive 桌面工具与 Coding Workers 控制面工具 */
function isDiveToolName(toolName: string): boolean {
  return toolName === 'dive_observe' || toolName === 'dive_action';
}

/** 渲染消息来源徽章 */
function getSourceBadgeMeta(source: string): {
  label: string;
  badgeClass: string;
} {
  switch (source) {
    case 'floating_bar':
      return {
        label: '浮动栏',
        badgeClass: 'border-sky-500/35 bg-sky-500/15 text-sky-300',
      };
    case 'telegram':
      return {
        label: 'Telegram',
        badgeClass: 'border-emerald-500/35 bg-emerald-500/15 text-emerald-300',
      };
    case 'feishu':
      return {
        label: '飞书',
        badgeClass: 'border-amber-500/35 bg-amber-500/15 text-amber-300',
      };
    case 'patrol':
      return {
        label: '巡逻',
        badgeClass: 'border-amber-500/35 bg-amber-500/15 text-amber-300',
      };
    case 'cli':
      return {
        label: 'CLI',
        badgeClass: 'border-zinc-600/60 bg-zinc-800 text-zinc-300',
      };
    case 'webhook':
      return {
        label: 'Webhook',
        badgeClass: 'border-zinc-600/60 bg-zinc-800 text-zinc-300',
      };
    default:
      return {
        label: '应用',
        badgeClass: 'border-zinc-700 bg-zinc-900 text-zinc-300',
      };
  }
}

/** 可展开的双臂工具调用卡片 */
function ToolCallCard({ record }: { record: BotToolCallRecord }) {
  const [expanded, setExpanded] = useState(false);
  const isDive = isDiveToolName(record.tool_name);

  return (
    <div
      className={`rounded-lg border text-xs transition ${
        isDive
          ? 'border-emerald-500/30 bg-emerald-950/25'
          : 'border-sky-500/30 bg-sky-950/25'
      }`}
    >
      <button
        type="button"
        onClick={() => setExpanded((prev) => !prev)}
        className="flex w-full items-center justify-between gap-2 px-2.5 py-1.5 text-left"
      >
        <div className="flex min-w-0 items-center gap-1.5">
          {expanded ? (
            <ChevronDown className="h-3.5 w-3.5 shrink-0 text-zinc-400" />
          ) : (
            <ChevronRight className="h-3.5 w-3.5 shrink-0 text-zinc-400" />
          )}
          <span
            className={`shrink-0 rounded px-1.5 py-0.2 font-mono text-[10px] font-semibold ${
              isDive
                ? 'bg-emerald-500/20 text-emerald-300'
                : 'bg-sky-500/20 text-sky-300'
            }`}
          >
            {isDive ? 'KeelDive' : 'Coding Workers'}
          </span>
          <span className="truncate font-mono text-[11px] font-semibold text-zinc-100">
            {record.tool_name}
          </span>
        </div>

        <div className="flex shrink-0 items-center gap-2 font-mono text-[10px]">
          <span className="text-zinc-500">{record.duration_ms} ms</span>
          {record.success ? (
            <CheckCircle2 className="h-3.5 w-3.5 text-emerald-400" />
          ) : (
            <XCircle className="h-3.5 w-3.5 text-rose-400" />
          )}
        </div>
      </button>

      {/* 折叠状态下展示一行摘要，展开后展示完整入参与输出 */}
      {!expanded ? (
        <div className="truncate border-t border-zinc-800/60 px-2.5 py-1 text-[11px] text-zinc-400">
          {record.output_summary}
        </div>
      ) : (
        <div className="space-y-1.5 border-t border-zinc-800/70 px-2.5 py-2 text-[11px]">
          <div>
            <div className="font-mono text-[10px] text-zinc-500">入参摘要:</div>
            <pre className="mt-0.5 overflow-x-auto rounded bg-zinc-950/90 p-2 font-mono text-[10px] text-zinc-300">
              {record.arguments_json || '{}'}
            </pre>
          </div>
          <div>
            <div className="font-mono text-[10px] text-zinc-500">执行输出:</div>
            <div className="mt-0.5 whitespace-pre-wrap rounded bg-zinc-950/90 p-2 text-zinc-200">
              {record.output_summary}
            </div>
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
    <div className="flex h-full min-h-0 flex-col bg-[#09090b] lg:flex-row">
      {/* 左侧栏：Personal Bot 总控对话编排流 */}
      <section className="flex min-h-0 flex-1 flex-col border-b border-zinc-800/90 lg:border-r lg:border-b-0">
        {/* 顶部栏 */}
        <div className="flex shrink-0 flex-wrap items-center justify-between gap-2 border-b border-zinc-800/90 bg-zinc-950/75 px-4 py-2.5">
          <div className="flex items-center gap-2.5">
            <div className="flex h-7 w-7 items-center justify-center rounded-lg border border-emerald-500/35 bg-emerald-500/15 text-emerald-300">
              <Bot className="h-4 w-4" />
            </div>
            <div>
              <div className="flex items-center gap-2">
                <span className="text-xs font-semibold text-zinc-100">
                  Personal Bot 总控对话流
                </span>
                {brainConfig && (
                  <span className="inline-flex items-center gap-1 rounded border border-sky-500/30 bg-sky-500/10 px-1.5 py-0.5 font-mono text-[10px] text-sky-300">
                    <Cpu className="h-2.5 w-2.5" />
                    {brainConfig.provider}
                    {brainConfig.cli_agent ? ` · ${brainConfig.cli_agent}` : ''}
                  </span>
                )}
              </div>
              <div className="text-[11px] text-zinc-500">
                双臂调度：Coding Workers 控制面 + KeelDive 原生桌面执行臂
              </div>
            </div>
          </div>

          <div className="flex items-center gap-2">
            <button
              type="button"
              onClick={() => void loadChatState()}
              disabled={loadingHistory}
              className="inline-flex items-center gap-1 rounded-lg border border-zinc-800 bg-zinc-900 px-2.5 py-1 text-[11px] text-zinc-300 transition hover:bg-zinc-800 disabled:opacity-50"
            >
              <RefreshCw
                className={`h-3 w-3 ${loadingHistory ? 'animate-spin' : ''}`}
              />
              刷新
            </button>
            <button
              type="button"
              onClick={() => void handleClearHistory()}
              disabled={clearing || messages.length === 0}
              className="inline-flex items-center gap-1 rounded-lg border border-zinc-800 bg-zinc-900 px-2.5 py-1 text-[11px] text-zinc-300 transition hover:border-rose-500/40 hover:text-rose-200 disabled:opacity-40"
            >
              <Trash2 className="h-3 w-3" />
              清空记录
            </button>
          </div>
        </div>

        {/* 对话历史消息列表 */}
        <div className="min-h-0 flex-1 space-y-3 overflow-y-auto px-4 py-4">
          {messages.length === 0 ? (
            <div className="flex h-full flex-col items-center justify-center rounded-xl border border-dashed border-zinc-800 p-8 text-center">
              <Sparkles className="h-7 w-7 text-emerald-400/70" />
              <div className="mt-2 text-sm font-medium text-zinc-200">
                向 Personal Bot 下达跨仓库或桌面协同指令
              </div>
              <p className="mt-1 max-w-md text-xs leading-relaxed text-zinc-500">
                可查看实时进程内存与费用、扫描跨分支冲突雷达、安全休眠空闲
                Agent，或通过 KeelDive 观测屏幕与安全预览桌面操作。
              </p>
            </div>
          ) : (
            messages.map((msg) => {
              const isUser = msg.role === 'user';
              const srcMeta = getSourceBadgeMeta(msg.source);

              return (
                <div
                  key={msg.id}
                  className={`flex flex-col ${
                    isUser ? 'items-end' : 'items-start'
                  }`}
                >
                  <div
                    className={`max-w-[90%] rounded-xl border px-3.5 py-2.5 text-xs ${
                      isUser
                        ? 'border-sky-500/35 bg-sky-500/12 text-zinc-100'
                        : 'border-zinc-800 bg-zinc-900/80 text-zinc-100'
                    }`}
                  >
                    {/* 角色 + 来源徽章 + 时间 */}
                    <div className="mb-1.5 flex items-center gap-2 text-[10px]">
                      <span
                        className={`font-semibold ${
                          isUser ? 'text-sky-300' : 'text-emerald-300'
                        }`}
                      >
                        {isUser ? '你' : 'Personal Bot'}
                      </span>
                      <span
                        className={`rounded border px-1.5 py-0.2 font-medium ${srcMeta.badgeClass}`}
                      >
                        {srcMeta.label}
                      </span>
                      <span className="font-mono text-zinc-500">
                        {formatRelativeTime(msg.created_at)}
                      </span>
                    </div>

                    {/* 消息正文 */}
                    <div className="whitespace-pre-wrap leading-relaxed text-zinc-200">
                      {msg.content}
                    </div>

                    {/* 可展开的双臂工具调用卡片 */}
                    {msg.tool_calls && msg.tool_calls.length > 0 && (
                      <div className="mt-2.5 space-y-1.5 border-t border-zinc-800/80 pt-2">
                        <div className="flex items-center gap-1 font-mono text-[10px] text-zinc-400">
                          <Wrench className="h-3 w-3 text-zinc-500" />
                          <span>
                            本轮调度 {msg.tool_calls.length} 个控制面工具（点击展开详情）
                          </span>
                        </div>
                        {msg.tool_calls.map((tc) => (
                          <ToolCallCard key={tc.id} record={tc} />
                        ))}
                      </div>
                    )}
                  </div>
                </div>
              );
            })
          )}
          <div ref={feedEndRef} />
        </div>

        {/* 快捷一键提示词芯片 + 底部输入框 */}
        <div className="shrink-0 border-t border-zinc-800/90 bg-zinc-950/90 px-4 py-3">
          <div className="mb-2.5 flex flex-wrap gap-1.5">
            {QUICK_PROMPTS.map((chip) => (
              <button
                key={chip}
                type="button"
                disabled={sending}
                onClick={() => void sendPrompt(chip)}
                className="inline-flex items-center gap-1 rounded-full border border-zinc-800 bg-zinc-900 px-2.5 py-1 text-[11px] text-zinc-300 transition hover:border-emerald-500/45 hover:bg-emerald-500/10 hover:text-emerald-200 disabled:opacity-40"
              >
                <Sparkles className="h-3 w-3 text-emerald-400" />
                {chip}
              </button>
            ))}
          </div>

          <div className="flex items-end gap-2">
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
              placeholder="输入自然语言指令（Enter 发送，Shift+Enter 换行）..."
              className="min-h-[54px] flex-1 resize-none rounded-xl border border-zinc-800 bg-zinc-900 px-3 py-2 text-xs text-zinc-100 placeholder:text-zinc-500 outline-none focus:border-emerald-500/60 disabled:opacity-60"
            />
            <button
              type="button"
              disabled={sending || !inputText.trim()}
              onClick={() => void sendPrompt(inputText)}
              className="inline-flex h-[54px] shrink-0 items-center gap-1.5 rounded-xl border border-emerald-500/45 bg-emerald-500/20 px-4 text-xs font-semibold text-emerald-200 transition hover:bg-emerald-500/30 disabled:opacity-40"
            >
              <Send className="h-3.5 w-3.5" />
              {sending ? '编排中...' : '发送'}
            </button>
          </div>
        </div>
      </section>

      {/* 右侧栏：4 Tab 控制面板（记忆与大脑 / KeelDive / 定时巡逻 / 远程通道） */}
      <aside className="flex min-h-0 w-full flex-col bg-zinc-950/60 lg:w-[48%] lg:max-w-[660px] lg:min-w-[420px]">
        <div className="flex shrink-0 items-center gap-1 border-b border-zinc-800/90 bg-zinc-950/90 px-3 py-2">
          <button
            type="button"
            onClick={() => setRightTab('memory')}
            className={`inline-flex items-center gap-1.5 rounded-lg px-2.5 py-1.5 text-xs font-medium transition ${
              rightTab === 'memory'
                ? 'bg-zinc-800 text-sky-300 shadow-sm'
                : 'text-zinc-400 hover:text-zinc-200'
            }`}
          >
            <Brain className="h-3.5 w-3.5" />
            记忆与大脑
          </button>

          <button
            type="button"
            onClick={() => setRightTab('dive')}
            className={`inline-flex items-center gap-1.5 rounded-lg px-2.5 py-1.5 text-xs font-medium transition ${
              rightTab === 'dive'
                ? 'bg-zinc-800 text-emerald-300 shadow-sm'
                : 'text-zinc-400 hover:text-zinc-200'
            }`}
          >
            <Monitor className="h-3.5 w-3.5" />
            KeelDive 桌面
          </button>

          <button
            type="button"
            onClick={() => setRightTab('patrol')}
            className={`inline-flex items-center gap-1.5 rounded-lg px-2.5 py-1.5 text-xs font-medium transition ${
              rightTab === 'patrol'
                ? 'bg-zinc-800 text-amber-300 shadow-sm'
                : 'text-zinc-400 hover:text-zinc-200'
            }`}
          >
            <Clock className="h-3.5 w-3.5" />
            定时巡逻
          </button>

          <button
            type="button"
            onClick={() => setRightTab('channels')}
            className={`inline-flex items-center gap-1.5 rounded-lg px-2.5 py-1.5 text-xs font-medium transition ${
              rightTab === 'channels'
                ? 'bg-zinc-800 text-emerald-300 shadow-sm'
                : 'text-zinc-400 hover:text-zinc-200'
            }`}
          >
            <Radio className="h-3.5 w-3.5" />
            远程通道
          </button>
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
