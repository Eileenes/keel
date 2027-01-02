// 发起多 Agent 赛马弹窗（统一深海黑曜石设计系统）
import { useEffect, useState } from 'react';
import { Check, Rocket, X } from 'lucide-react';
import { keelBridge } from '../../lib/bridge';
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
  { kind: 'claude', id: 'claude', display_name: 'Claude Code', binary: 'claude', installed: true, resolved_path: null, is_custom: false },
  { kind: 'codex', id: 'codex', display_name: 'Codex', binary: 'codex', installed: true, resolved_path: null, is_custom: false },
  { kind: 'gemini', id: 'gemini', display_name: 'Gemini CLI', binary: 'gemini', installed: false, resolved_path: null, is_custom: false },
  { kind: 'opencode', id: 'opencode', display_name: 'OpenCode', binary: 'opencode', installed: false, resolved_path: null, is_custom: false },
  { kind: 'aider', id: 'aider', display_name: 'Aider', binary: 'aider', installed: false, resolved_path: null, is_custom: false },
  { kind: 'acp', id: 'acp', display_name: 'ACP Agent', binary: 'claude', installed: true, resolved_path: null, is_custom: false },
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
  const [selectedAgentIds, setSelectedAgentIds] = useState<string[]>(['claude', 'codex', 'acp']);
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
        if (cancelled || !Array.isArray(resp.agents) || resp.agents.length === 0) return;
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

  const selectedAgentsList = availableAgents.filter((a) => selectedAgentIds.includes(a.id));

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
        className="w-full max-w-2xl overflow-hidden rounded-xl border border-white/[0.1] bg-[#141821] shadow-2xl"
      >
        <div className="flex items-center justify-between border-b border-white/[0.07] px-5 py-3.5">
          <h2 className="text-sm font-semibold text-[#f1f5f9]">发起多 Agent 赛马</h2>
          <button type="button" onClick={onClose} className="keel-btn-ghost h-7 w-7 p-0">
            <X className="h-4 w-4" />
          </button>
        </div>

        <div className="space-y-4 p-5">
          <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
            <div>
              <label className="mb-1 block text-xs text-[#7e8a9e]">目标仓库</label>
              <select
                value={repoId}
                onChange={(e) => {
                  const nextId = e.target.value;
                  setRepoId(nextId);
                  const found = repos.find((r) => r.id === nextId);
                  if (found) setBaseRef(found.default_branch);
                }}
                className="keel-input w-full"
              >
                {repos.map((r) => (
                  <option key={r.id} value={r.id} className="bg-[#141821]">
                    {r.name}
                  </option>
                ))}
              </select>
            </div>
            <div>
              <label className="mb-1 block text-xs text-[#7e8a9e]">公共基线</label>
              <input
                type="text"
                value={baseRef}
                onChange={(e) => setBaseRef(e.target.value)}
                placeholder="main"
                className="keel-input w-full font-mono"
              />
            </div>
          </div>

          <div>
            <div className="mb-1 flex items-center justify-between">
              <label className="text-xs text-[#7e8a9e]">统一开发指令</label>
              <button
                type="button"
                onClick={() =>
                  setPromptText('为任务队列实现优先级调度与指数退避重试，并补充并发单元测试。')
                }
                className="text-[11px] text-sky-400 hover:text-sky-300"
              >
                填入示例
              </button>
            </div>
            <textarea
              required
              rows={4}
              value={promptText}
              onChange={(e) => setPromptText(e.target.value)}
              placeholder="描述本次希望多个 Agent 并行实现的工程目标..."
              className="keel-textarea w-full leading-relaxed"
            />
          </div>

          <div>
            <label className="mb-1.5 block text-xs text-[#7e8a9e]">参赛 Agent</label>
            <div className="grid grid-cols-2 gap-2 sm:grid-cols-3">
              {availableAgents.map((item) => {
                const active = selectedAgentIds.includes(item.id);
                return (
                  <button
                    key={item.id}
                    type="button"
                    onClick={() => toggleAgentId(item.id)}
                    className={`flex items-center justify-between rounded-md border px-3 py-2 text-left transition ${
                      active
                        ? 'border-sky-400/50 bg-sky-500/[0.1] text-[#f1f5f9]'
                        : 'border-white/[0.07] bg-[#0c0f15] text-[#9aa5b6] hover:border-white/[0.14]'
                    }`}
                  >
                    <div className="min-w-0 pr-2">
                      <div className="truncate text-xs font-medium">{item.display_name}</div>
                      <div className="font-mono text-[10px] text-[#5b6578]">
                        {item.installed ? '已安装' : '未探测'}
                      </div>
                    </div>
                    <span
                      className={`flex h-4 w-4 shrink-0 items-center justify-center rounded border ${
                        active
                          ? 'border-sky-400 bg-sky-500/20 text-sky-300'
                          : 'border-white/[0.12] text-transparent'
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
            <label className="mb-1 block text-xs text-[#7e8a9e]">自动验收命令（可选）</label>
            <input
              type="text"
              value={verifyCmd}
              onChange={(e) => setVerifyCmd(e.target.value)}
              placeholder="cargo test 或 pnpm test"
              className="keel-input w-full font-mono"
            />
          </div>
        </div>

        <div className="flex items-center justify-between border-t border-white/[0.07] bg-[#0f1219] px-5 py-3">
          <span className="text-xs text-[#6d788b]">
            已选 {selectedAgentsList.length} 路并行 Worktree
          </span>
          <div className="flex items-center gap-2">
            <button type="button" onClick={onClose} className="keel-btn-secondary">
              取消
            </button>
            <button
              type="submit"
              disabled={submitting || !promptText.trim() || selectedAgentsList.length === 0}
              className="keel-btn-primary"
            >
              <Rocket className="h-3.5 w-3.5" />
              {submitting ? '正在拉起...' : '立即发车'}
            </button>
          </div>
        </div>
      </form>
    </div>
  );
}
