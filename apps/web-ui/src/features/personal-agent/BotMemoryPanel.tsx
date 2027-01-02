// Personal Bot 紧凑大脑配置 + 舒展 MEMORY.md / SOUL.md 文件编辑器（去后台表单化，回归文档本质）
import { useCallback, useEffect, useState } from 'react';
import { Plus, RefreshCw, Save } from 'lucide-react';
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

const PROVIDER_OPTIONS: Array<{ kind: BotBrainProviderKind; label: string }> = [
  { kind: 'local_cli', label: 'Local CLI · 免 Key' },
  { kind: 'anthropic', label: 'Anthropic API' },
  { kind: 'gemini', label: 'Google Gemini API' },
  { kind: 'ollama', label: 'Ollama 本地模型' },
  { kind: 'custom_http', label: 'Custom HTTP 网关' },
  { kind: 'deterministic', label: 'Deterministic 离线兜底' },
];

const CLI_AGENT_OPTIONS: { value: AgentKind; label: string }[] = [
  { value: 'claude', label: 'Claude Code CLI' },
  { value: 'gemini', label: 'Gemini CLI' },
  { value: 'codex', label: 'Codex CLI' },
  { value: 'opencode', label: 'OpenCode CLI' },
  { value: 'aider', label: 'Aider CLI' },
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
        title: '已保存大脑配置',
        detail: `${saved.provider}${saved.cli_agent ? ` (${saved.cli_agent})` : ''}`,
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
        title: '已保存记忆文档',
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
        title: '已追加长期记忆',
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
    <div className="flex h-full flex-col overflow-hidden">
      {/* 上半：极紧凑大脑配置条（去掉 6 宫格大卡片堆叠，把空间还给文档） */}
      <form
        onSubmit={(e) => void handleSaveConfig(e)}
        className="shrink-0 space-y-2.5 border-b border-white/[0.065] p-4"
      >
        <div className="flex items-center justify-between">
          <span className="text-[11.5px] font-medium text-zinc-400">
            推理大脑 · 仅存环境变量名
          </span>
          <div className="flex items-center gap-1">
            <button
              type="button"
              onClick={() => void loadPanelData()}
              disabled={loading}
              className="keel-btn-ghost h-6 w-6 p-0"
              title="刷新"
            >
              <RefreshCw className={`h-3 w-3 ${loading ? 'animate-spin' : ''}`} />
            </button>
            <button
              type="submit"
              disabled={savingConfig}
              className="keel-btn-primary h-6 px-2.5 text-[11px]"
            >
              {savingConfig ? '保存中' : '应用'}
            </button>
          </div>
        </div>

        <div className="grid grid-cols-2 gap-2">
          <select
            value={provider}
            onChange={(e) => setProvider(e.target.value as BotBrainProviderKind)}
            className="keel-input w-full text-[11.5px]"
          >
            {PROVIDER_OPTIONS.map((opt) => (
              <option key={opt.kind} value={opt.kind} className="bg-[#161619]">
                {opt.label}
              </option>
            ))}
          </select>

          {provider === 'local_cli' ? (
            <select
              value={cliAgent}
              onChange={(e) => setCliAgent(e.target.value as AgentKind)}
              className="keel-input w-full text-[11.5px]"
            >
              {CLI_AGENT_OPTIONS.map((item) => (
                <option key={item.value} value={item.value} className="bg-[#161619]">
                  {item.label}
                </option>
              ))}
            </select>
          ) : (
            <input
              type="number"
              min={1}
              max={20}
              value={maxToolSteps}
              onChange={(e) => setMaxToolSteps(Number(e.target.value))}
              title="单轮最大工具步数"
              placeholder="最大步数"
              className="keel-input w-full font-mono text-[11.5px]"
            />
          )}
        </div>

        {needsHttpFields && (
          <div className="grid grid-cols-2 gap-2 pt-0.5">
            <input
              type="text"
              value={apiKeyEnv}
              onChange={(e) => setApiKeyEnv(e.target.value)}
              placeholder={
                provider === 'anthropic'
                  ? 'ANTHROPIC_API_KEY'
                  : provider === 'gemini'
                    ? 'GEMINI_API_KEY'
                    : 'API Key 环境变量名'
              }
              className={`keel-input w-full font-mono text-[11px] ${
                looksLikePlainSecret(apiKeyEnv)
                  ? '!border-rose-500/60 !text-rose-200'
                  : ''
              }`}
            />
            <input
              type="text"
              value={model}
              onChange={(e) => setModel(e.target.value)}
              placeholder="模型名称（如 claude-sonnet-4）"
              className="keel-input w-full font-mono text-[11px]"
            />
            <input
              type="text"
              value={apiBaseUrl}
              onChange={(e) => setApiBaseUrl(e.target.value)}
              placeholder="可选 API Base URL"
              className="keel-input col-span-2 w-full font-mono text-[11px]"
            />
          </div>
        )}
      </form>

      {/* 下半：占据全部剩余高度的纯净文档编辑区（MEMORY.md / SOUL.md） */}
      <section className="flex min-h-0 flex-1 flex-col bg-[#0e0e11]">
        <div className="flex h-9 shrink-0 items-center justify-between border-b border-white/[0.06] bg-[#121214] px-3">
          <div className="flex items-center gap-1">
            {(['memory', 'soul'] as const).map((tab) => {
              const active = activeDocTab === tab;
              return (
                <button
                  key={tab}
                  type="button"
                  onClick={() => setActiveDocTab(tab)}
                  className={`rounded-md px-2 py-1 font-mono text-[11px] transition ${
                    active
                      ? 'bg-white/[0.08] text-zinc-100'
                      : 'text-zinc-500 hover:text-zinc-300'
                  }`}
                >
                  {tab === 'memory' ? 'MEMORY.md' : 'SOUL.md'}
                </button>
              );
            })}
          </div>

          <div className="flex items-center gap-2">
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
              className="keel-btn-ghost h-6 px-2 text-[11px] text-zinc-300"
            >
              <Save className="h-3 w-3" />
              {savingMemory ? '保存中' : '保存'}
            </button>
          </div>
        </div>

        {activeDocTab === 'memory' && (
          <div className="flex shrink-0 items-center gap-1.5 border-b border-white/[0.05] px-3 py-1.5">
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
              placeholder="快速追加长期偏好（回车写入 MEMORY.md）..."
              className="h-6 flex-1 bg-transparent text-[11.5px] text-zinc-200 placeholder:text-zinc-600 outline-none"
            />
            <button
              type="button"
              disabled={savingMemory || !quickMemoryNote.trim()}
              onClick={() => void handleQuickAppendMemory()}
              className="keel-btn-ghost h-6 shrink-0 px-2 text-[11px]"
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
          className="min-h-0 flex-1 resize-none bg-transparent p-4 font-mono text-[11.5px] leading-[1.7] text-zinc-300 outline-none"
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
