// Personal Bot 双轨大脑配置与 SOUL.md / MEMORY.md 分页 Markdown 编辑器
import { useCallback, useEffect, useState } from 'react';
import {
  Brain,
  CheckCircle2,
  Cpu,
  FileText,
  KeyRound,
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
  /** 外部事件触发的刷新版本号（如对话调用 save_memory 后自动同步最新 MEMORY.md） */
  refreshToken?: number;
  /** 大脑配置保存成功回调 */
  onConfigSaved?: (config: BotBrainConfig) => void;
}

interface ProviderOption {
  kind: BotBrainProviderKind;
  label: string;
  badge: string;
  desc: string;
}

const PROVIDER_OPTIONS: ProviderOption[] = [
  {
    kind: 'local_cli',
    label: 'Local CLI 免 Key',
    badge: '轨道 1 · 零密钥',
    desc: '直接复用本机已登录的 CLI Agent（Claude / Gemini / Codex 等），无需额外配置 API Key',
  },
  {
    kind: 'anthropic',
    label: 'Anthropic Claude',
    badge: '轨道 2 · HTTP',
    desc: '调用 Anthropic Messages API（/v1/messages），仅读取环境变量中的密钥',
  },
  {
    kind: 'gemini',
    label: 'Google Gemini',
    badge: '轨道 2 · HTTP',
    desc: '调用 Google Gemini generateContent API，无单一厂商锁定',
  },
  {
    kind: 'ollama',
    label: 'Ollama 本地',
    badge: '轨道 2 · 本地模型',
    desc: '连接本机或局域网 Ollama（/api/chat），离线隐私运行',
  },
  {
    kind: 'custom_http',
    label: 'Custom HTTP',
    badge: '轨道 2 · 兼容网关',
    desc: '支持 OpenRouter 或自定义兼容推理网关（仅存 api_key_env 环境变量名）',
  },
  {
    kind: 'deterministic',
    label: 'Deterministic 离线',
    badge: '离线兜底',
    desc: '零外部大模型调用，基于确定性意图路由器直接编排 Keel 控制面工具链',
  },
];

const CLI_AGENT_OPTIONS: { value: AgentKind; label: string }[] = [
  { value: 'claude', label: 'Claude Code CLI (claude)' },
  { value: 'gemini', label: 'Gemini CLI (gemini)' },
  { value: 'codex', label: 'Codex CLI (codex)' },
  { value: 'opencode', label: 'OpenCode CLI (opencode)' },
  { value: 'aider', label: 'Aider CLI (aider)' },
];

/** 校验环境变量名字段是否误填了明文密钥或 URL */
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

  // 双轨大脑表单状态
  const [provider, setProvider] = useState<BotBrainProviderKind>('local_cli');
  const [cliAgent, setCliAgent] = useState<AgentKind>('claude');
  const [apiBaseUrl, setApiBaseUrl] = useState('');
  const [apiKeyEnv, setApiKeyEnv] = useState('');
  const [model, setModel] = useState('');
  const [maxToolSteps, setMaxToolSteps] = useState(6);

  // SOUL.md / MEMORY.md 文档编辑器状态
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
        detail: `当前提供方: ${saved.provider}${saved.cli_agent ? ` (${saved.cli_agent})` : ''}`,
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
      {/* 区块 1：双轨大脑配置表单 */}
      <section className="rounded-xl border border-zinc-800/90 bg-zinc-900/60 p-3.5">
        <div className="flex items-center justify-between gap-2">
          <div className="flex items-center gap-2">
            <Brain className="h-4 w-4 text-sky-400" />
            <h3 className="text-xs font-semibold tracking-wide text-zinc-100">
              双轨大脑配置（模型中立 · 零 OpenAI 锁定）
            </h3>
          </div>
          <button
            type="button"
            onClick={() => void loadPanelData()}
            disabled={loading}
            className="inline-flex items-center gap-1 rounded-lg border border-zinc-800 bg-zinc-950 px-2 py-1 text-[11px] text-zinc-400 transition hover:text-zinc-100 disabled:opacity-50"
          >
            <RefreshCw className={`h-3 w-3 ${loading ? 'animate-spin' : ''}`} />
            刷新
          </button>
        </div>

        {/* 安全提示条：强调绝不落盘明文密钥 */}
        <div className="mt-2.5 flex items-start gap-2 rounded-lg border border-emerald-500/25 bg-emerald-500/10 px-2.5 py-2 text-[11px] text-emerald-200">
          <ShieldCheck className="mt-0.5 h-3.5 w-3.5 shrink-0 text-emerald-400" />
          <span>
            安全基线：支持免 Key 本地 CLI 或多厂商端点；配置仅保存{' '}
            <code className="rounded bg-emerald-950/80 px-1 font-mono text-[10px]">
              api_key_env
            </code>{' '}
            环境变量名，绝不落盘明文 API Key。
          </span>
        </div>

        <form onSubmit={(e) => void handleSaveConfig(e)} className="mt-3 space-y-3">
          {/* 6 种 Provider 切换网格 */}
          <div className="grid grid-cols-2 gap-1.5">
            {PROVIDER_OPTIONS.map((opt) => {
              const active = provider === opt.kind;
              return (
                <button
                  key={opt.kind}
                  type="button"
                  onClick={() => setProvider(opt.kind)}
                  title={opt.desc}
                  className={`flex flex-col items-start rounded-lg border px-2.5 py-2 text-left transition ${
                    active
                      ? 'border-sky-500/50 bg-sky-500/15 text-zinc-100'
                      : 'border-zinc-800 bg-zinc-950/70 text-zinc-400 hover:border-zinc-700 hover:text-zinc-200'
                  }`}
                >
                  <div className="flex w-full items-center justify-between gap-1">
                    <span className="text-[11px] font-semibold">
                      {opt.label}
                    </span>
                    {active && (
                      <CheckCircle2 className="h-3 w-3 shrink-0 text-sky-400" />
                    )}
                  </div>
                  <span className="mt-0.5 font-mono text-[10px] text-zinc-500">
                    {opt.badge}
                  </span>
                </button>
              );
            })}
          </div>

          {/* 轨道 1：Local CLI Agent 选择 */}
          {provider === 'local_cli' && (
            <div className="grid grid-cols-2 gap-2.5">
              <div>
                <label className="mb-1 block text-[11px] text-zinc-400">
                  本地 CLI Agent（免 Key）
                </label>
                <select
                  value={cliAgent}
                  onChange={(e) => setCliAgent(e.target.value as AgentKind)}
                  className="w-full rounded-lg border border-zinc-800 bg-zinc-950 px-2.5 py-1.5 text-xs text-zinc-100 outline-none focus:border-sky-500/60"
                >
                  {CLI_AGENT_OPTIONS.map((item) => (
                    <option key={item.value} value={item.value}>
                      {item.label}
                    </option>
                  ))}
                </select>
              </div>
              <div>
                <label className="mb-1 block text-[11px] text-zinc-400">
                  单轮最大工具步数
                </label>
                <input
                  type="number"
                  min={1}
                  max={20}
                  value={maxToolSteps}
                  onChange={(e) => setMaxToolSteps(Number(e.target.value))}
                  className="w-full rounded-lg border border-zinc-800 bg-zinc-950 px-2.5 py-1.5 font-mono text-xs text-zinc-100 outline-none focus:border-sky-500/60"
                />
              </div>
            </div>
          )}

          {/* 轨道 2：多厂商 HTTP / 本地模型配置 */}
          {needsHttpFields && (
            <div className="grid grid-cols-2 gap-2.5">
              <div>
                <label className="mb-1 flex items-center gap-1 text-[11px] text-zinc-400">
                  <KeyRound className="h-3 w-3 text-amber-400" />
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
                  className={`w-full rounded-lg border bg-zinc-950 px-2.5 py-1.5 font-mono text-xs outline-none ${
                    looksLikePlainSecret(apiKeyEnv)
                      ? 'border-rose-500/70 text-rose-200'
                      : 'border-zinc-800 text-zinc-100 focus:border-sky-500/60'
                  }`}
                />
              </div>
              <div>
                <label className="mb-1 flex items-center gap-1 text-[11px] text-zinc-400">
                  <Cpu className="h-3 w-3 text-sky-400" />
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
                  className="w-full rounded-lg border border-zinc-800 bg-zinc-950 px-2.5 py-1.5 font-mono text-xs text-zinc-100 outline-none focus:border-sky-500/60"
                />
              </div>
              <div>
                <label className="mb-1 block text-[11px] text-zinc-400">
                  API Base URL（可选）
                </label>
                <input
                  type="text"
                  value={apiBaseUrl}
                  onChange={(e) => setApiBaseUrl(e.target.value)}
                  placeholder={
                    provider === 'ollama'
                      ? 'http://127.0.0.1:11434'
                      : '留空使用官方默认端点'
                  }
                  className="w-full rounded-lg border border-zinc-800 bg-zinc-950 px-2.5 py-1.5 font-mono text-xs text-zinc-100 outline-none focus:border-sky-500/60"
                />
              </div>
              <div>
                <label className="mb-1 block text-[11px] text-zinc-400">
                  单轮最大工具步数
                </label>
                <input
                  type="number"
                  min={1}
                  max={20}
                  value={maxToolSteps}
                  onChange={(e) => setMaxToolSteps(Number(e.target.value))}
                  className="w-full rounded-lg border border-zinc-800 bg-zinc-950 px-2.5 py-1.5 font-mono text-xs text-zinc-100 outline-none focus:border-sky-500/60"
                />
              </div>
            </div>
          )}

          {provider === 'deterministic' && (
            <div className="flex items-center justify-between gap-3 rounded-lg border border-zinc-800 bg-zinc-950/70 px-3 py-2 text-[11px] text-zinc-400">
              <span>已启用离线确定性路由：直接通过关键词与规则触发真实控制面工具。</span>
              <div className="flex items-center gap-1.5">
                <span>步数上限</span>
                <input
                  type="number"
                  min={1}
                  max={20}
                  value={maxToolSteps}
                  onChange={(e) => setMaxToolSteps(Number(e.target.value))}
                  className="w-14 rounded border border-zinc-800 bg-zinc-900 px-1.5 py-0.5 font-mono text-xs text-zinc-100"
                />
              </div>
            </div>
          )}

          <div className="flex justify-end">
            <button
              type="submit"
              disabled={savingConfig}
              className="inline-flex items-center gap-1.5 rounded-lg border border-sky-500/40 bg-sky-500/20 px-3 py-1.5 text-xs font-semibold text-sky-200 transition hover:bg-sky-500/30 disabled:opacity-50"
            >
              <Save className="h-3.5 w-3.5" />
              {savingConfig ? '保存中...' : '保存大脑配置'}
            </button>
          </div>
        </form>
      </section>

      {/* 区块 2：SOUL.md 与 MEMORY.md 分页 Markdown 编辑器 */}
      <section className="flex min-h-[300px] flex-1 flex-col rounded-xl border border-zinc-800/90 bg-zinc-900/60 p-3.5">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex items-center gap-1.5 rounded-lg border border-zinc-800 bg-zinc-950 p-0.5">
            <button
              type="button"
              onClick={() => setActiveDocTab('memory')}
              className={`inline-flex items-center gap-1.5 rounded-md px-2.5 py-1 text-xs font-medium transition ${
                activeDocTab === 'memory'
                  ? 'bg-zinc-800 text-emerald-300'
                  : 'text-zinc-400 hover:text-zinc-200'
              }`}
            >
              <Sparkles className="h-3.5 w-3.5" />
              MEMORY.md（长期记忆）
            </button>
            <button
              type="button"
              onClick={() => setActiveDocTab('soul')}
              className={`inline-flex items-center gap-1.5 rounded-md px-2.5 py-1 text-xs font-medium transition ${
                activeDocTab === 'soul'
                  ? 'bg-zinc-800 text-sky-300'
                  : 'text-zinc-400 hover:text-zinc-200'
              }`}
            >
              <FileText className="h-3.5 w-3.5" />
              SOUL.md（人格与红线）
            </button>
          </div>

          <div className="flex items-center gap-2">
            {docsDirty && (
              <span className="rounded bg-amber-500/15 px-1.5 py-0.5 text-[10px] font-medium text-amber-300">
                未保存改动
              </span>
            )}
            <button
              type="button"
              disabled={savingMemory}
              onClick={() => void handleSaveMemoryDocs()}
              className="inline-flex items-center gap-1.5 rounded-lg border border-emerald-500/40 bg-emerald-500/20 px-2.5 py-1 text-xs font-semibold text-emerald-200 transition hover:bg-emerald-500/30 disabled:opacity-50"
            >
              <Save className="h-3.5 w-3.5" />
              {savingMemory ? '保存中...' : '一键保存文档'}
            </button>
          </div>
        </div>

        <div className="mt-2 flex flex-wrap items-center justify-between gap-2 font-mono text-[10px] text-zinc-500">
          <span className="truncate" title={botDir}>
            存储目录: {botDir || '~/.keel/bot'}
          </span>
          <span>
            {docsUpdatedAt ? `更新于 ${formatRelativeTime(docsUpdatedAt)}` : ''}
          </span>
        </div>

        {/* 快速追加一条长期记忆 */}
        {activeDocTab === 'memory' && (
          <div className="mt-2 flex items-center gap-2">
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
              placeholder="快速追加一条长期偏好或工程规范（回车直接写入 MEMORY.md）..."
              className="flex-1 rounded-lg border border-zinc-800 bg-zinc-950 px-2.5 py-1.5 text-xs text-zinc-100 placeholder:text-zinc-600 outline-none focus:border-emerald-500/60"
            />
            <button
              type="button"
              disabled={savingMemory || !quickMemoryNote.trim()}
              onClick={() => void handleQuickAppendMemory()}
              className="inline-flex shrink-0 items-center gap-1 rounded-lg border border-zinc-700 bg-zinc-800 px-2.5 py-1.5 text-xs font-medium text-zinc-200 transition hover:bg-zinc-700 disabled:opacity-40"
            >
              <Plus className="h-3.5 w-3.5" />
              追加条目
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
          className="mt-2.5 min-h-[210px] flex-1 resize-none rounded-lg border border-zinc-800 bg-zinc-950/90 p-3 font-mono text-xs leading-relaxed text-zinc-200 outline-none focus:border-emerald-500/50"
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
