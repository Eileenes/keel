// Personal Bot 双轨大脑配置与 SOUL.md / MEMORY.md 文件式编辑器（桌面检查器极简风格）
import { useCallback, useEffect, useState } from 'react';
import {
  FileText,
  Plus,
  RefreshCw,
  Save,
  ShieldCheck,
  Sparkles,
} from 'lucide-react';
import { keelBridge } from '../../lib/bridge';
import { formatRelativeTime } from '../../lib/format';
import type {
  AgentKind,
  BotBrainConfig,
  BotBrainProviderKind,
  BotMemoryDocs,
} from '../../lib/types';

interface BotMemoryPanelProps {
  refreshToken?: number;
  onConfigSaved?: (config: BotBrainConfig) => void;
}

interface ProviderOption {
  kind: BotBrainProviderKind;
  label: string;
  tag: string;
  desc: string;
}

const PROVIDER_OPTIONS: ProviderOption[] = [
  {
    kind: 'local_cli',
    label: 'Local CLI',
    tag: '免 Key',
    desc: '直接复用本机已登录 CLI（Claude / Gemini / Codex 等），无需额外 API Key',
  },
  {
    kind: 'anthropic',
    label: 'Anthropic',
    tag: 'HTTP',
    desc: '调用 Anthropic Messages API，仅读取 api_key_env 环境变量',
  },
  {
    kind: 'gemini',
    label: 'Gemini',
    tag: 'HTTP',
    desc: '调用 Google Gemini generateContent API，无单一厂商锁定',
  },
  {
    kind: 'ollama',
    label: 'Ollama',
    tag: '本地模型',
    desc: '连接本机或局域网 Ollama，离线隐私运行',
  },
  {
    kind: 'custom_http',
    label: 'Custom HTTP',
    tag: '自定义网关',
    desc: '支持 OpenRouter 或自定义推理网关（仅存 api_key_env 变量名）',
  },
  {
    kind: 'deterministic',
    label: 'Deterministic',
    tag: '离线兜底',
    desc: '零大模型调用，纯确定性路由直接编排控制面工具链',
  },
];

const CLI_AGENT_OPTIONS: { value: AgentKind; label: string }[] = [
  { value: 'claude', label: 'Claude Code CLI (claude)' },
  { value: 'gemini', label: 'Gemini CLI (gemini)' },
  { value: 'codex', label: 'Codex CLI (codex)' },
  { value: 'opencode', label: 'OpenCode CLI (opencode)' },
  { value: 'aider', label: 'Aider CLI (aider)' },
];

function looksLikePlainSecret(value: string): boolean {
  const trimmed = value.trim();
  if (!trimmed) return false;
  return (
    /^(sk-|AIza|ghp_|xoxb-|Bearer\s|https?:\/\/)/i.test(trimmed) ||
    trimmed.includes('=')
  );
}

export function BotMemoryPanel({
  refreshToken = 0,
  onConfigSaved,
}: BotMemoryPanelProps) {
  const [loading, setLoading] = useState(false);
  const [savingConfig, setSavingConfig] = useState(false);
  const [savingMemory, setSavingMemory] = useState(false);

  const [provider, setProvider] = useState<BotBrainProviderKind>('local_cli');
  const [cliAgent, setCliAgent] = useState<AgentKind>('claude');
  const [apiBaseUrl, setApiBaseUrl] = useState('');
  const [apiKeyEnv, setApiKeyEnv] = useState('');
  const [model, setModel] = useState('');
  const [maxToolSteps, setMaxToolSteps] = useState(6);

  const [activeDocTab, setActiveDocTab] = useState<'soul' | 'memory'>('memory');
  const [soulMd, setSoulMd] = useState('');
  const [memoryMd, setMemoryMd] = useState('');
  const [botDir, setBotDir] = useState('');
  const [docsUpdatedAt, setDocsUpdatedAt] = useState<number | null>(null);
  const [docsDirty, setDocsDirty] = useState(false);
  const [quickMemoryNote, setQuickMemoryNote] = useState('');

  const loadPanelData = useCallback(async () => {
    setLoading(true);
    try {
      const [cfg, docs] = await Promise.all([
        keelBridge.call<BotBrainConfig>('bot.get_config'),
        keelBridge.call<BotMemoryDocs>('bot.get_memory'),
      ]);
      setProvider(cfg.provider);
      setCliAgent(cfg.cli_agent ?? 'claude');
      setApiBaseUrl(cfg.api_base_url ?? '');
      setApiKeyEnv(cfg.api_key_env ?? '');
      setModel(cfg.model ?? '');
      setMaxToolSteps(cfg.max_tool_steps || 6);

      setSoulMd(docs.soul_md);
      setMemoryMd(docs.memory_md);
      setBotDir(docs.bot_dir);
      setDocsUpdatedAt(docs.updated_at);
      setDocsDirty(false);
    } catch (err) {
      keelBridge.notifyToast({
        title: '加载记忆与大脑配置失败',
        detail: err instanceof Error ? err.message : String(err),
        tone: 'error',
      });
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void loadPanelData();
  }, [loadPanelData, refreshToken]);

  const handleSaveConfig = async (e: React.FormEvent) => {
    e.preventDefault();
    if (looksLikePlainSecret(apiKeyEnv)) {
      keelBridge.notifyToast({
        title: '安全拦截：请填写环境变量名而非明文密钥',
        detail: '例如填写 ANTHROPIC_API_KEY 或 GEMINI_API_KEY，严禁落盘明文 Key',
        tone: 'error',
      });
      return;
    }

    setSavingConfig(true);
    try {
      const payload: BotBrainConfig = {
        provider,
        cli_agent: provider === 'local_cli' ? cliAgent : null,
        api_base_url:
          provider !== 'local_cli' &&
          provider !== 'deterministic' &&
          apiBaseUrl.trim()
            ? apiBaseUrl.trim()
            : null,
        api_key_env:
          provider !== 'local_cli' &&
          provider !== 'deterministic' &&
          apiKeyEnv.trim()
            ? apiKeyEnv.trim()
            : null,
        model:
          provider !== 'local_cli' &&
          provider !== 'deterministic' &&
          model.trim()
            ? model.trim()
            : null,
        max_tool_steps: Math.max(1, Math.min(20, Number(maxToolSteps) || 6)),
      };

      const saved = await keelBridge.call<BotBrainConfig>(
        'bot.set_config',
        payload as unknown as Record<string, unknown>,
      );
      onConfigSaved?.(saved);
      keelBridge.notifyToast({
        title: '已保存双轨大脑配置',
        detail: `提供方: ${saved.provider}${saved.cli_agent ? ` (${saved.cli_agent})` : ''}`,
        tone: 'success',
      });
    } catch (err) {
      keelBridge.notifyToast({
        title: '保存大脑配置失败',
        detail: err instanceof Error ? err.message : String(err),
        tone: 'error',
      });
    } finally {
      setSavingConfig(false);
    }
  };

  const handleSaveMemoryDocs = async () => {
    setSavingMemory(true);
    try {
      const updated = await keelBridge.call<BotMemoryDocs>('bot.update_memory', {
        soul_md: soulMd,
        memory_md: memoryMd,
      });
      setSoulMd(updated.soul_md);
      setMemoryMd(updated.memory_md);
      setBotDir(updated.bot_dir);
      setDocsUpdatedAt(updated.updated_at);
      setDocsDirty(false);
      keelBridge.notifyToast({
        title: '已保存 SOUL.md 与 MEMORY.md',
        detail: '记忆文档已原子持久化至本地 Bot 目录',
        tone: 'success',
      });
    } catch (err) {
      keelBridge.notifyToast({
        title: '保存记忆文档失败',
        detail: err instanceof Error ? err.message : String(err),
        tone: 'error',
      });
    } finally {
      setSavingMemory(false);
    }
  };

  const handleQuickAppendMemory = async () => {
    const entry = quickMemoryNote.trim();
    if (!entry) return;
    setSavingMemory(true);
    try {
      const updated = await keelBridge.call<BotMemoryDocs>('bot.update_memory', {
        append_memory: entry,
      });
      setMemoryMd(updated.memory_md);
      setDocsUpdatedAt(updated.updated_at);
      setQuickMemoryNote('');
      setDocsDirty(false);
      keelBridge.notifyToast({
        title: '已追加长期记忆条目',
        detail: entry,
        tone: 'success',
      });
    } catch (err) {
      keelBridge.notifyToast({
        title: '追加记忆失败',
        detail: err instanceof Error ? err.message : String(err),
        tone: 'error',
      });
    } finally {
      setSavingMemory(false);
    }
  };

  const needsHttpFields =
    provider !== 'local_cli' && provider !== 'deterministic';

  return (
    <div className="flex h-full flex-col gap-4 overflow-y-auto p-4">
      {/* 区块 1：双轨大脑配置 */}
      <section className="space-y-3">
        <div className="flex items-center justify-between">
          <div>
            <h3 className="text-[12px] font-semibold text-zinc-100">
              双轨协调大脑
            </h3>
            <p className="mt-0.5 flex items-center gap-1 text-[10.5px] text-zinc-500">
              <ShieldCheck className="h-3 w-3 text-emerald-400/90" />
              模型中立 · 零 OpenAI 锁定 · 仅存环境变量名
            </p>
          </div>
          <button
            type="button"
            onClick={() => void loadPanelData()}
            disabled={loading}
            className="inline-flex h-6 w-6 items-center justify-center rounded text-zinc-500 transition hover:bg-white/[0.06] hover:text-zinc-200"
            title="刷新配置"
          >
            <RefreshCw className={`h-3 w-3 ${loading ? 'animate-spin' : ''}`} />
          </button>
        </div>

        <form onSubmit={(e) => void handleSaveConfig(e)} className="space-y-3">
          {/* 3×2 紧凑提供方切换矩阵 */}
          <div className="grid grid-cols-3 gap-1.5">
            {PROVIDER_OPTIONS.map((opt) => {
              const active = provider === opt.kind;
              return (
                <button
                  key={opt.kind}
                  type="button"
                  onClick={() => setProvider(opt.kind)}
                  title={opt.desc}
                  className={`flex flex-col items-start rounded-md border px-2.5 py-2 text-left transition ${
                    active
                      ? 'border-white/[0.2] bg-[#1a1e27] text-zinc-100'
                      : 'border-white/[0.06] bg-[#13161c] text-zinc-400 hover:border-white/[0.12] hover:text-zinc-200'
                  }`}
                >
                  <div className="flex w-full items-center justify-between gap-1">
                    <span className="truncate text-[11px] font-medium">
                      {opt.label}
                    </span>
                    <span
                      className={`h-1.5 w-1.5 shrink-0 rounded-full ${
                        active ? 'bg-emerald-400' : 'bg-transparent'
                      }`}
                    />
                  </div>
                  <span className="mt-0.5 font-mono text-[9.5px] text-zinc-500">
                    {opt.tag}
                  </span>
                </button>
              );
            })}
          </div>

          {provider === 'local_cli' && (
            <div className="grid grid-cols-3 gap-2">
              <div className="col-span-2">
                <label className="mb-1 block text-[10.5px] text-zinc-500">
                  本地 CLI Agent（免 Key）
                </label>
                <select
                  value={cliAgent}
                  onChange={(e) => setCliAgent(e.target.value as AgentKind)}
                  className="h-8 w-full rounded-md border border-white/[0.08] bg-[#0b0c0f] px-2.5 text-xs text-zinc-100 outline-none focus:border-white/[0.18]"
                >
                  {CLI_AGENT_OPTIONS.map((item) => (
                    <option key={item.value} value={item.value} className="bg-[#13161c]">
                      {item.label}
                    </option>
                  ))}
                </select>
              </div>
              <div>
                <label className="mb-1 block text-[10.5px] text-zinc-500">
                  最大工具步数
                </label>
                <input
                  type="number"
                  min={1}
                  max={20}
                  value={maxToolSteps}
                  onChange={(e) => setMaxToolSteps(Number(e.target.value))}
                  className="h-8 w-full rounded-md border border-white/[0.08] bg-[#0b0c0f] px-2.5 font-mono text-xs text-zinc-100 outline-none focus:border-white/[0.18]"
                />
              </div>
            </div>
          )}

          {needsHttpFields && (
            <div className="grid grid-cols-2 gap-2">
              <div>
                <label className="mb-1 block text-[10.5px] text-zinc-500">
                  密钥环境变量名（api_key_env）
                </label>
                <input
                  type="text"
                  value={apiKeyEnv}
                  onChange={(e) => setApiKeyEnv(e.target.value)}
                  placeholder={
                    provider === 'anthropic'
                      ? 'ANTHROPIC_API_KEY'
                      : provider === 'gemini'
                        ? 'GEMINI_API_KEY'
                        : provider === 'ollama'
                          ? '本地可留空'
                          : 'OPENROUTER_API_KEY'
                  }
                  className={`h-8 w-full rounded-md border bg-[#0b0c0f] px-2.5 font-mono text-xs outline-none ${
                    looksLikePlainSecret(apiKeyEnv)
                      ? 'border-rose-500/60 text-rose-200'
                      : 'border-white/[0.08] text-zinc-100 focus:border-white/[0.18]'
                  }`}
                />
              </div>
              <div>
                <label className="mb-1 block text-[10.5px] text-zinc-500">
                  推理模型名称（model）
                </label>
                <input
                  type="text"
                  value={model}
                  onChange={(e) => setModel(e.target.value)}
                  placeholder={
                    provider === 'anthropic'
                      ? 'claude-sonnet-4-20250514'
                      : provider === 'gemini'
                        ? 'gemini-2.5-flash'
                        : provider === 'ollama'
                          ? 'qwen2.5-coder'
                          : 'anthropic/claude-sonnet-4'
                  }
                  className="h-8 w-full rounded-md border border-white/[0.08] bg-[#0b0c0f] px-2.5 font-mono text-xs text-zinc-100 outline-none focus:border-white/[0.18]"
                />
              </div>
              <div>
                <label className="mb-1 block text-[10.5px] text-zinc-500">
                  API Base URL（可选）
                </label>
                <input
                  type="text"
                  value={apiBaseUrl}
                  onChange={(e) => setApiBaseUrl(e.target.value)}
                  placeholder={
                    provider === 'ollama' ? 'http://127.0.0.1:11434' : '留空使用默认端点'
                  }
                  className="h-8 w-full rounded-md border border-white/[0.08] bg-[#0b0c0f] px-2.5 font-mono text-xs text-zinc-100 outline-none focus:border-white/[0.18]"
                />
              </div>
              <div>
                <label className="mb-1 block text-[10.5px] text-zinc-500">
                  单轮最大工具步数
                </label>
                <input
                  type="number"
                  min={1}
                  max={20}
                  value={maxToolSteps}
                  onChange={(e) => setMaxToolSteps(Number(e.target.value))}
                  className="h-8 w-full rounded-md border border-white/[0.08] bg-[#0b0c0f] px-2.5 font-mono text-xs text-zinc-100 outline-none focus:border-white/[0.18]"
                />
              </div>
            </div>
          )}

          {provider === 'deterministic' && (
            <div className="flex items-center justify-between gap-2 rounded-md border border-white/[0.06] bg-[#13161c] px-3 py-2 text-[11px] text-zinc-400">
              <span>离线确定性路由：无需外部大模型即可编排本地工具链</span>
              <input
                type="number"
                min={1}
                max={20}
                value={maxToolSteps}
                onChange={(e) => setMaxToolSteps(Number(e.target.value))}
                className="h-6 w-12 rounded border border-white/[0.08] bg-[#0b0c0f] px-1.5 font-mono text-xs text-zinc-100"
              />
            </div>
          )}

          <div className="flex justify-end">
            <button
              type="submit"
              disabled={savingConfig}
              className="inline-flex h-7 items-center gap-1.5 rounded-md border border-white/[0.1] bg-[#1c2028] px-3 text-[11.5px] font-medium text-zinc-100 transition hover:bg-[#242934] disabled:opacity-50"
            >
              <Save className="h-3 w-3 text-emerald-400" />
              {savingConfig ? '保存中...' : '保存大脑配置'}
            </button>
          </div>
        </form>
      </section>

      <div className="h-px bg-white/[0.06]" />

      {/* 区块 2：IDE 文件标签式 SOUL.md / MEMORY.md 编辑器 */}
      <section className="flex min-h-[290px] flex-1 flex-col overflow-hidden rounded-lg border border-white/[0.07] bg-[#0d0f13]">
        <div className="flex items-center justify-between border-b border-white/[0.06] bg-[#14171d] px-2">
          <div className="flex items-center">
            <button
              type="button"
              onClick={() => setActiveDocTab('memory')}
              className={`relative inline-flex items-center gap-1.5 px-3 py-2 font-mono text-[11px] transition ${
                activeDocTab === 'memory'
                  ? 'text-zinc-100'
                  : 'text-zinc-500 hover:text-zinc-300'
              }`}
            >
              <Sparkles className="h-3 w-3 text-emerald-400/90" />
              MEMORY.md
              {activeDocTab === 'memory' && (
                <span className="absolute right-1 bottom-0 left-1 h-[2px] bg-emerald-400" />
              )}
            </button>
            <button
              type="button"
              onClick={() => setActiveDocTab('soul')}
              className={`relative inline-flex items-center gap-1.5 px-3 py-2 font-mono text-[11px] transition ${
                activeDocTab === 'soul'
                  ? 'text-zinc-100'
                  : 'text-zinc-500 hover:text-zinc-300'
              }`}
            >
              <FileText className="h-3 w-3 text-sky-400/90" />
              SOUL.md
              {activeDocTab === 'soul' && (
                <span className="absolute right-1 bottom-0 left-1 h-[2px] bg-sky-400" />
              )}
            </button>
          </div>

          <div className="flex items-center gap-2 pr-1">
            {docsDirty && (
              <span className="h-1.5 w-1.5 rounded-full bg-amber-400" title="有未保存改动" />
            )}
            <span className="hidden font-mono text-[10px] text-zinc-600 sm:inline">
              {docsUpdatedAt ? formatRelativeTime(docsUpdatedAt) : botDir || '~/.keel/bot'}
            </span>
            <button
              type="button"
              disabled={savingMemory}
              onClick={() => void handleSaveMemoryDocs()}
              className="inline-flex h-6 items-center gap-1 rounded border border-white/[0.09] bg-white/[0.04] px-2 text-[10.5px] font-medium text-zinc-200 transition hover:bg-white/[0.09] disabled:opacity-50"
            >
              <Save className="h-3 w-3 text-emerald-400" />
              {savingMemory ? '保存中' : '保存'}
            </button>
          </div>
        </div>

        {activeDocTab === 'memory' && (
          <div className="flex items-center gap-1.5 border-b border-white/[0.05] bg-[#111319] px-2.5 py-1.5">
            <input
              type="text"
              value={quickMemoryNote}
              onChange={(e) => setQuickMemoryNote(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === 'Enter') {
                  e.preventDefault();
                  void handleQuickAppendMemory();
                }
              }}
              placeholder="快速追加长期偏好或工程规范（回车写入 MEMORY.md）..."
              className="h-6 flex-1 bg-transparent text-[11.5px] text-zinc-200 placeholder:text-zinc-600 outline-none"
            />
            <button
              type="button"
              disabled={savingMemory || !quickMemoryNote.trim()}
              onClick={() => void handleQuickAppendMemory()}
              className="inline-flex h-6 shrink-0 items-center gap-1 rounded bg-white/[0.06] px-2 text-[10.5px] text-zinc-200 transition hover:bg-white/[0.1] disabled:opacity-35"
            >
              <Plus className="h-3 w-3" />
              追加
            </button>
          </div>
        )}

        <textarea
          value={activeDocTab === 'memory' ? memoryMd : soulMd}
          onChange={(e) => {
            setDocsDirty(true);
            if (activeDocTab === 'memory') {
              setMemoryMd(e.target.value);
            } else {
              setSoulMd(e.target.value);
            }
          }}
          spellCheck={false}
          className="min-h-[210px] flex-1 resize-none bg-transparent p-3 font-mono text-[11.5px] leading-relaxed text-zinc-300 outline-none"
          placeholder={
            activeDocTab === 'memory'
              ? '# MEMORY.md 长期记忆...'
              : '# SOUL.md 人格与安全准则...'
          }
        />
      </section>
    </div>
  );
}
