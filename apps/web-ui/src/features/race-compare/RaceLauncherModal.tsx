// 发起多 Agent 并行赛马模态弹窗组件（黑曜石桌面弹窗风格）
import { useEffect, useState } from 'react';
import { Check, Flag, Rocket, X } from 'lucide-react';
import { keelBridge } from '../../lib/bridge';
import { getAgentKindMeta } from '../../lib/format';
import type { AgentKind, AvailableAgentInfo, Repo } from '../../lib/types';

interface RaceLauncherModalProps {
  open: boolean;
  repos: Repo[];
  onClose: () => void;
  onLaunch: (payload: {
    repo_id: string;
    prompt_text: string;
    base_ref: string;
    agents: AgentKind[];
    verify_cmd?: string;
  }) => Promise<void>;
}

const FALLBACK_AGENTS: AvailableAgentInfo[] = [
  {
    kind: 'claude',
    id: 'claude',
    display_name: 'Claude Code',
    binary: 'claude',
    installed: true,
    resolved_path: null,
    is_custom: false,
  },
  {
    kind: 'codex',
    id: 'codex',
    display_name: 'Codex',
    binary: 'codex',
    installed: true,
    resolved_path: null,
    is_custom: false,
  },
  {
    kind: 'gemini',
    id: 'gemini',
    display_name: 'Gemini CLI',
    binary: 'gemini',
    installed: false,
    resolved_path: null,
    is_custom: false,
  },
  {
    kind: 'opencode',
    id: 'opencode',
    display_name: 'OpenCode',
    binary: 'opencode',
    installed: false,
    resolved_path: null,
    is_custom: false,
  },
  {
    kind: 'aider',
    id: 'aider',
    display_name: 'Aider',
    binary: 'aider',
    installed: false,
    resolved_path: null,
    is_custom: false,
  },
  {
    kind: 'acp',
    id: 'acp',
    display_name: 'ACP Agent',
    binary: 'claude',
    installed: true,
    resolved_path: null,
    is_custom: false,
  },
];

export function RaceLauncherModal({
  open,
  repos,
  onClose,
  onLaunch,
}: RaceLauncherModalProps) {
  const [repoId, setRepoId] = useState(repos[0]?.id ?? '');
  const [baseRef, setBaseRef] = useState(repos[0]?.default_branch ?? 'main');
  const [promptText, setPromptText] = useState('');
  const [verifyCmd, setVerifyCmd] = useState('cargo test');
  const [availableAgents, setAvailableAgents] = useState<AvailableAgentInfo[]>(FALLBACK_AGENTS);
  const [selectedAgentIds, setSelectedAgentIds] = useState<string[]>([
    'claude',
    'codex',
    'acp',
  ]);
  const [submitting, setSubmitting] = useState(false);

  useEffect(() => {
    if (repos.length > 0 && !repos.some((r) => r.id === repoId)) {
      setRepoId(repos[0].id);
      setBaseRef(repos[0].default_branch);
    }
  }, [repos, repoId]);

  useEffect(() => {
    if (!open) return;
    let cancelled = false;
    void keelBridge
      .call<{ agents: AvailableAgentInfo[] }>('daemon.available_agents', {
        repo_id: repoId || undefined,
      })
      .then((resp) => {
        if (cancelled || !Array.isArray(resp.agents) || resp.agents.length === 0) {
          return;
        }
        const raceCandidates = resp.agents.filter((a) => a.kind !== 'shell');
        const nextList = raceCandidates.length > 0 ? raceCandidates : resp.agents;
        setAvailableAgents(nextList);
        setSelectedAgentIds((prev) => {
          const valid = prev.filter((id) => nextList.some((a) => a.id === id));
          if (valid.length > 0) return valid;
          const installedDefaults = nextList.filter((a) => a.installed).slice(0, 2).map((a) => a.id);
          return installedDefaults.length > 0 ? installedDefaults : [nextList[0].id];
        });
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [open, repoId]);

  if (!open) return null;

  const toggleAgentId = (agentId: string) => {
    setSelectedAgentIds((prev) =>
      prev.includes(agentId) ? prev.filter((k) => k !== agentId) : [...prev, agentId],
    );
  };

  const selectedAgentsList = availableAgents.filter((a) =>
    selectedAgentIds.includes(a.id),
  );

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!repoId || !promptText.trim() || selectedAgentsList.length === 0) return;
    setSubmitting(true);
    try {
      await onLaunch({
        repo_id: repoId,
        prompt_text: promptText.trim(),
        base_ref: baseRef.trim() || 'main',
        agents: selectedAgentsList.map((a) => a.kind),
        verify_cmd: verifyCmd.trim() || undefined,
      });
      setPromptText('');
      onClose();
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/65 p-4 backdrop-blur-[2px]"
      onClick={onClose}
    >
      <form
        onSubmit={(e) => void handleSubmit(e)}
        onClick={(e) => e.stopPropagation()}
        className="w-full max-w-2xl overflow-hidden rounded-xl border border-white/[0.1] bg-[#13161c] shadow-2xl"
      >
        <div className="flex items-center justify-between border-b border-white/[0.07] px-5 py-3.5">
          <div className="flex items-center gap-2">
            <Flag className="h-4 w-4 text-emerald-400" />
            <h2 className="text-sm font-semibold text-zinc-100">
              发起多 Agent 赛马比稿
            </h2>
          </div>
          <button
            type="button"
            onClick={onClose}
            className="rounded-md p-1 text-zinc-500 hover:bg-white/[0.06] hover:text-zinc-200"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        <div className="space-y-4 p-5">
          <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
            <div>
              <label className="mb-1 block text-xs font-medium text-zinc-400">
                目标仓库
              </label>
              <select
                value={repoId}
                onChange={(e) => {
                  const nextId = e.target.value;
                  setRepoId(nextId);
                  const found = repos.find((r) => r.id === nextId);
                  if (found) setBaseRef(found.default_branch);
                }}
                className="w-full rounded-md border border-white/[0.09] bg-[#0b0c0f] px-3 py-2 text-xs text-zinc-100 outline-none focus:border-white/[0.18]"
              >
                {repos.map((r) => (
                  <option key={r.id} value={r.id} className="bg-[#13161c]">
                    {r.name} ({r.root_path})
                  </option>
                ))}
              </select>
            </div>

            <div>
              <label className="mb-1 block text-xs font-medium text-zinc-400">
                公共基线分支 / Commit
              </label>
              <input
                type="text"
                value={baseRef}
                onChange={(e) => setBaseRef(e.target.value)}
                placeholder="main"
                className="w-full rounded-md border border-white/[0.09] bg-[#0b0c0f] px-3 py-2 font-mono text-xs text-zinc-100 outline-none focus:border-white/[0.18]"
              />
            </div>
          </div>

          <div>
            <div className="mb-1 flex items-center justify-between">
              <label className="text-xs font-medium text-zinc-400">
                统一开发指令 Prompt
              </label>
              <button
                type="button"
                onClick={() =>
                  setPromptText(
                    '为任务队列实现优先级调度与指数退避重试，保证并发安全并补充边界单元测试。',
                  )
                }
                className="text-[11px] text-emerald-400 hover:text-emerald-300"
              >
                填入示例任务
              </button>
            </div>
            <textarea
              required
              rows={4}
              value={promptText}
              onChange={(e) => setPromptText(e.target.value)}
              placeholder="描述本次希望多个 Agent 在隔离 Worktree 中并行实现的工程目标..."
              className="w-full rounded-md border border-white/[0.09] bg-[#0b0c0f] px-3 py-2.5 text-xs leading-relaxed text-zinc-100 placeholder:text-zinc-600 outline-none focus:border-emerald-500/50"
            />
          </div>

          <div>
            <label className="mb-1.5 block text-xs font-medium text-zinc-400">
              勾选参赛 Agent（自动探测本机 CLI 与 .keel.toml 预设）
            </label>
            <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
              {availableAgents.map((item) => {
                const active = selectedAgentIds.includes(item.id);
                const meta = getAgentKindMeta(item.kind);
                return (
                  <button
                    key={item.id}
                    type="button"
                    onClick={() => toggleAgentId(item.id)}
                    title={item.resolved_path ?? `可执行命令: ${item.binary}`}
                    className={`flex items-center justify-between rounded-lg border px-3 py-2 text-left transition ${
                      active
                        ? 'border-emerald-500/40 bg-emerald-500/[0.08]'
                        : 'border-white/[0.07] bg-[#0e1015] hover:border-white/[0.14]'
                    }`}
                  >
                    <div className="min-w-0 pr-2">
                      <div className="flex items-center gap-1.5">
                        <span className={`h-1.5 w-1.5 rounded-full ${meta.dotClass}`} />
                        <span className="text-xs font-medium text-zinc-100">
                          {item.display_name}
                        </span>
                        <span
                          className={`font-mono text-[10px] ${
                            item.installed ? 'text-emerald-400' : 'text-zinc-600'
                          }`}
                        >
                          {item.installed ? '已安装' : '未安装'}
                        </span>
                      </div>
                      <div className="mt-0.5 truncate pl-3 font-mono text-[10px] text-zinc-500">
                        {item.resolved_path ?? `CLI: ${item.binary}`}
                      </div>
                    </div>
                    <span
                      className={`flex h-4 w-4 shrink-0 items-center justify-center rounded border ${
                        active
                          ? 'border-emerald-400 bg-emerald-500/20 text-emerald-300'
                          : 'border-white/[0.12] bg-[#0b0c0f] text-transparent'
                      }`}
                    >
                      <Check className="h-3 w-3" />
                    </span>
                  </button>
                );
              })}
            </div>
          </div>

          <div>
            <label className="mb-1 block text-xs font-medium text-zinc-400">
              自动验收门禁命令（Verify Command，可选）
            </label>
            <input
              type="text"
              value={verifyCmd}
              onChange={(e) => setVerifyCmd(e.target.value)}
              placeholder="例如: cargo test 或 pnpm test（留空则跳过自动验收）"
              className="w-full rounded-md border border-white/[0.09] bg-[#0b0c0f] px-3 py-2 font-mono text-xs text-zinc-100 placeholder:text-zinc-600 outline-none focus:border-white/[0.18]"
            />
          </div>
        </div>

        <div className="flex items-center justify-between border-t border-white/[0.07] bg-[#101216] px-5 py-3">
          <span className="text-[11px] text-zinc-500">
            已选择 {selectedAgentsList.length} 路并行隔离 Worktree
          </span>
          <div className="flex items-center gap-2">
            <button
              type="button"
              onClick={onClose}
              className="rounded-md border border-white/[0.09] bg-white/[0.04] px-3.5 py-1.5 text-xs text-zinc-300 hover:bg-white/[0.08]"
            >
              取消
            </button>
            <button
              type="submit"
              disabled={
                submitting || !promptText.trim() || selectedAgentsList.length === 0
              }
              className="inline-flex items-center gap-1.5 rounded-md border border-emerald-500/45 bg-emerald-500/20 px-4 py-1.5 text-xs font-medium text-emerald-100 transition hover:bg-emerald-500/30 disabled:opacity-45"
            >
              <Rocket className="h-3.5 w-3.5" />
              {submitting ? '正在拉起 Worktree...' : '立即发车赛马'}
            </button>
          </div>
        </div>
      </form>
    </div>
  );
}
