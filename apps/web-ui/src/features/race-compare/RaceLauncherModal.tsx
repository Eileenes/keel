// 发起多 Agent 并行赛马模态弹窗组件
import { useEffect, useState } from 'react';
import { Check, Flag, Rocket, X } from 'lucide-react';
import { getAgentKindMeta } from '../../lib/format';
import type { AgentKind, Repo } from '../../lib/types';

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

const SELECTABLE_AGENTS: { kind: AgentKind; desc: string }[] = [
  { kind: 'claude', desc: 'Claude Code CLI · PTY 终端流' },
  { kind: 'codex', desc: 'OpenAI Codex CLI · PTY 终端流' },
  { kind: 'acp', desc: '通用 ACP Agent · 结构化事件流' },
  { kind: 'shell', desc: '原生交互式 Shell Worktree' },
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
  const [selectedAgents, setSelectedAgents] = useState<AgentKind[]>([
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

  if (!open) return null;

  const toggleAgent = (kind: AgentKind) => {
    setSelectedAgents((prev) =>
      prev.includes(kind) ? prev.filter((k) => k !== kind) : [...prev, kind],
    );
  };

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!repoId || !promptText.trim() || selectedAgents.length === 0) return;
    setSubmitting(true);
    try {
      await onLaunch({
        repo_id: repoId,
        prompt_text: promptText.trim(),
        base_ref: baseRef.trim() || 'main',
        agents: selectedAgents,
        verify_cmd: verifyCmd.trim() || undefined,
      });
      setPromptText('');
      onClose();
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/65 p-4 backdrop-blur-[2px]">
      <form
        onSubmit={(e) => void handleSubmit(e)}
        className="w-full max-w-2xl overflow-hidden rounded-2xl border border-zinc-800 bg-zinc-950 shadow-2xl"
      >
        <div className="flex items-center justify-between border-b border-zinc-800 px-5 py-3.5">
          <div className="flex items-center gap-2">
            <Flag className="h-4 w-4 text-emerald-400" />
            <h2 className="text-sm font-semibold text-zinc-100">
              发起多 Agent 赛马比稿（Compare Race）
            </h2>
          </div>
          <button
            type="button"
            onClick={onClose}
            className="rounded-lg p-1 text-zinc-400 hover:bg-zinc-800 hover:text-zinc-100"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        <div className="space-y-4 p-5">
          {/* 仓库与基准分支 */}
          <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
            <div>
              <label className="mb-1 block text-xs font-medium text-zinc-300">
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
                className="w-full rounded-lg border border-zinc-800 bg-zinc-900 px-3 py-2 text-xs text-zinc-100 outline-none focus:border-zinc-600"
              >
                {repos.map((r) => (
                  <option key={r.id} value={r.id}>
                    {r.name} ({r.root_path})
                  </option>
                ))}
              </select>
            </div>

            <div>
              <label className="mb-1 block text-xs font-medium text-zinc-300">
                公共基线分支 / Commit
              </label>
              <input
                type="text"
                value={baseRef}
                onChange={(e) => setBaseRef(e.target.value)}
                placeholder="main"
                className="w-full rounded-lg border border-zinc-800 bg-zinc-900 px-3 py-2 font-mono text-xs text-zinc-100 outline-none focus:border-zinc-600"
              />
            </div>
          </div>

          {/* 统一开发 Prompt */}
          <div>
            <div className="mb-1 flex items-center justify-between">
              <label className="text-xs font-medium text-zinc-300">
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
              className="w-full rounded-xl border border-zinc-800 bg-zinc-900 px-3 py-2.5 text-xs leading-relaxed text-zinc-100 placeholder-zinc-500 outline-none focus:border-emerald-500/60"
            />
          </div>

          {/* 参赛 Agent 选择 */}
          <div>
            <label className="mb-1.5 block text-xs font-medium text-zinc-300">
              勾选参赛 Agent（每个 Agent 将分配独立 Worktree 与隔离 WORKTREE_PORT）
            </label>
            <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
              {SELECTABLE_AGENTS.map((item) => {
                const active = selectedAgents.includes(item.kind);
                const meta = getAgentKindMeta(item.kind);
                return (
                  <button
                    key={item.kind}
                    type="button"
                    onClick={() => toggleAgent(item.kind)}
                    className={`flex items-center justify-between rounded-xl border px-3 py-2.5 text-left transition ${
                      active
                        ? 'border-emerald-500/45 bg-emerald-950/25'
                        : 'border-zinc-800 bg-zinc-900/60 hover:border-zinc-700'
                    }`}
                  >
                    <div>
                      <span
                        className={`inline-block rounded border px-1.5 py-0.5 text-[10px] font-medium ${meta.badgeClass}`}
                      >
                        {meta.label}
                      </span>
                      <div className="mt-1 text-[11px] text-zinc-400">
                        {item.desc}
                      </div>
                    </div>
                    <span
                      className={`flex h-5 w-5 items-center justify-center rounded-md border ${
                        active
                          ? 'border-emerald-500 bg-emerald-500/20 text-emerald-300'
                          : 'border-zinc-700 bg-zinc-950 text-transparent'
                      }`}
                    >
                      <Check className="h-3.5 w-3.5" />
                    </span>
                  </button>
                );
              })}
            </div>
          </div>

          {/* 自动验收门禁命令 */}
          <div>
            <label className="mb-1 block text-xs font-medium text-zinc-300">
              自动验收门禁命令（Verify Command，可选）
            </label>
            <input
              type="text"
              value={verifyCmd}
              onChange={(e) => setVerifyCmd(e.target.value)}
              placeholder="例如: cargo test 或 pnpm test（留空则跳过自动验收）"
              className="w-full rounded-lg border border-zinc-800 bg-zinc-900 px-3 py-2 font-mono text-xs text-zinc-100 placeholder-zinc-500 outline-none focus:border-zinc-600"
            />
          </div>
        </div>

        <div className="flex items-center justify-between border-t border-zinc-800 bg-zinc-900/50 px-5 py-3.5">
          <span className="text-[11px] text-zinc-400">
            已选择 {selectedAgents.length} 路并行隔离 Worktree
          </span>
          <div className="flex items-center gap-2">
            <button
              type="button"
              onClick={onClose}
              className="rounded-lg border border-zinc-700 bg-zinc-900 px-3.5 py-1.5 text-xs text-zinc-300 hover:bg-zinc-800"
            >
              取消
            </button>
            <button
              type="submit"
              disabled={
                submitting || !promptText.trim() || selectedAgents.length === 0
              }
              className="inline-flex items-center gap-1.5 rounded-lg border border-emerald-500/50 bg-emerald-500/20 px-4 py-1.5 text-xs font-semibold text-emerald-100 transition hover:bg-emerald-500/30 disabled:opacity-45"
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
