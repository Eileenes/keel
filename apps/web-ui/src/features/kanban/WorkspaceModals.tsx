// 工作区核心弹窗：注册仓库（repo.add）、创建隔离 Worktree（worktree.create）与归档清场（worktree.archive）
import { useEffect, useState } from 'react';
import { Archive, Check, FolderGit2, GitBranch, X } from 'lucide-react';
import { keelBridge } from '../../lib/bridge';
import type {
  AgentKind,
  AvailableAgentInfo,
  Repo,
  WorktreeListItem,
} from '../../lib/types';

const FALLBACK_AGENTS: AvailableAgentInfo[] = [
  { kind: 'claude', id: 'claude', display_name: 'Claude Code', binary: 'claude', installed: true, resolved_path: null, is_custom: false },
  { kind: 'codex', id: 'codex', display_name: 'Codex CLI', binary: 'codex', installed: true, resolved_path: null, is_custom: false },
  { kind: 'gemini', id: 'gemini', display_name: 'Gemini CLI', binary: 'gemini', installed: false, resolved_path: null, is_custom: false },
  { kind: 'opencode', id: 'opencode', display_name: 'OpenCode', binary: 'opencode', installed: false, resolved_path: null, is_custom: false },
  { kind: 'aider', id: 'aider', display_name: 'Aider', binary: 'aider', installed: false, resolved_path: null, is_custom: false },
  { kind: 'acp', id: 'acp', display_name: 'ACP Agent', binary: 'claude', installed: true, resolved_path: null, is_custom: false },
  { kind: 'shell', id: 'shell', display_name: '原生 Shell', binary: 'zsh', installed: true, resolved_path: null, is_custom: false },
];

interface AddRepoModalProps {
  open: boolean;
  onClose: () => void;
  onSubmit: (payload: { root_path: string; name?: string }) => Promise<void>;
}

/** 注册本地 Git 仓库弹窗 */
export function AddRepoModal({ open, onClose, onSubmit }: AddRepoModalProps) {
  const [rootPath, setRootPath] = useState('');
  const [name, setName] = useState('');
  const [submitting, setSubmitting] = useState(false);

  useEffect(() => {
    if (open) {
      setRootPath('');
      setName('');
    }
  }, [open]);

  if (!open) return null;

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    const trimmedPath = rootPath.trim();
    if (!trimmedPath || submitting) return;
    setSubmitting(true);
    try {
      await onSubmit({
        root_path: trimmedPath,
        name: name.trim() || undefined,
      });
      onClose();
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-4 backdrop-blur-[2px]"
      onClick={onClose}
    >
      <form
        onSubmit={(e) => void handleSubmit(e)}
        onClick={(e) => e.stopPropagation()}
        className="w-full max-w-md overflow-hidden rounded-xl border border-white/[0.1] bg-[#161619] shadow-2xl"
      >
        <div className="flex items-center justify-between border-b border-white/[0.07] px-5 py-3.5">
          <div className="flex items-center gap-2">
            <FolderGit2 className="h-4 w-4 text-zinc-400" />
            <h2 className="text-sm font-semibold text-zinc-100">注册 Git 仓库</h2>
          </div>
          <button type="button" onClick={onClose} className="keel-btn-ghost h-7 w-7 p-0">
            <X className="h-4 w-4" />
          </button>
        </div>

        <div className="space-y-3.5 p-5">
          <div>
            <label className="mb-1 block text-xs text-zinc-400">本地仓库路径</label>
            <input
              type="text"
              autoFocus
              required
              value={rootPath}
              onChange={(e) => setRootPath(e.target.value)}
              placeholder="/Users/you/code/my-project"
              className="keel-input w-full font-mono"
            />
          </div>

          <div>
            <label className="mb-1 block text-xs text-zinc-400">展示名称（可选）</label>
            <input
              type="text"
              value={name}
              onChange={(e) => setName(e.target.value)}
              placeholder="默认取目录名"
              className="keel-input w-full"
            />
          </div>
        </div>

        <div className="flex items-center justify-end gap-2 border-t border-white/[0.07] bg-[#121214] px-5 py-3">
          <button type="button" onClick={onClose} className="keel-btn-secondary">
            取消
          </button>
          <button
            type="submit"
            disabled={submitting || !rootPath.trim()}
            className="keel-btn-primary"
          >
            {submitting ? '注册中...' : '添加仓库'}
          </button>
        </div>
      </form>
    </div>
  );
}

interface CreateWorktreeModalProps {
  open: boolean;
  repos: Repo[];
  initialRepoId?: string;
  onClose: () => void;
  onSubmit: (payload: {
    repo_id: string;
    name: string;
    base_ref?: string;
    agent_kind: AgentKind;
    prompt?: string;
    preset_id?: string;
  }) => Promise<void>;
}

/** 创建隔离 Worktree 并启动对应 CLI Agent 弹窗 */
export function CreateWorktreeModal({
  open,
  repos,
  initialRepoId,
  onClose,
  onSubmit,
}: CreateWorktreeModalProps) {
  const [repoId, setRepoId] = useState(initialRepoId || repos[0]?.id || '');
  const [name, setName] = useState('');
  const [baseRef, setBaseRef] = useState('main');
  const [prompt, setPrompt] = useState('');
  const [availableAgents, setAvailableAgents] =
    useState<AvailableAgentInfo[]>(FALLBACK_AGENTS);
  const [selectedAgentId, setSelectedAgentId] = useState<string>('claude');
  const [submitting, setSubmitting] = useState(false);

  useEffect(() => {
    if (!open) return;
    const nextRepoId =
      initialRepoId && repos.some((r) => r.id === initialRepoId)
        ? initialRepoId
        : repos[0]?.id ?? '';
    setRepoId(nextRepoId);
    const repo = repos.find((r) => r.id === nextRepoId);
    setBaseRef(repo?.default_branch ?? 'main');
    setName('');
    setPrompt('');
  }, [open, initialRepoId, repos]);

  useEffect(() => {
    if (!open) return;
    let cancelled = false;
    void keelBridge
      .call<{ agents: AvailableAgentInfo[] }>('daemon.available_agents', {
        repo_id: repoId || undefined,
      })
      .then((resp) => {
        if (cancelled || !Array.isArray(resp.agents) || resp.agents.length === 0) return;
        setAvailableAgents(resp.agents);
        setSelectedAgentId((prev) =>
          resp.agents.some((a) => a.id === prev)
            ? prev
            : (resp.agents.find((a) => a.installed)?.id ?? resp.agents[0].id),
        );
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [open, repoId]);

  if (!open) return null;

  const chosenAgent =
    availableAgents.find((a) => a.id === selectedAgentId) ?? availableAgents[0];

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    const trimmedName = name.trim();
    if (!repoId || !trimmedName || !chosenAgent || submitting) return;
    setSubmitting(true);
    try {
      await onSubmit({
        repo_id: repoId,
        name: trimmedName,
        base_ref: baseRef.trim() || undefined,
        agent_kind: chosenAgent.kind,
        prompt: prompt.trim() || undefined,
        preset_id: chosenAgent.is_custom ? chosenAgent.id : undefined,
      });
      onClose();
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-4 backdrop-blur-[2px]"
      onClick={onClose}
    >
      <form
        onSubmit={(e) => void handleSubmit(e)}
        onClick={(e) => e.stopPropagation()}
        className="w-full max-w-lg overflow-hidden rounded-xl border border-white/[0.1] bg-[#161619] shadow-2xl"
      >
        <div className="flex items-center justify-between border-b border-white/[0.07] px-5 py-3.5">
          <div className="flex items-center gap-2">
            <GitBranch className="h-4 w-4 text-zinc-400" />
            <h2 className="text-sm font-semibold text-zinc-100">新建隔离 Worktree</h2>
          </div>
          <button type="button" onClick={onClose} className="keel-btn-ghost h-7 w-7 p-0">
            <X className="h-4 w-4" />
          </button>
        </div>

        <div className="space-y-4 p-5">
          <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
            <div>
              <label className="mb-1 block text-xs text-zinc-500">所属仓库</label>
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
                  <option key={r.id} value={r.id} className="bg-[#161619]">
                    {r.name}
                  </option>
                ))}
              </select>
            </div>

            <div>
              <label className="mb-1 block text-xs text-zinc-500">基准分支</label>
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
            <label className="mb-1 block text-xs text-zinc-500">任务分支名</label>
            <input
              type="text"
              autoFocus
              required
              value={name}
              onChange={(e) => setName(e.target.value)}
              placeholder="例如：feat/oauth-refresh 或 fix/memory-leak"
              className="keel-input w-full font-mono"
            />
          </div>

          <div>
            <label className="mb-1.5 block text-xs text-zinc-500">启动 Agent</label>
            <div className="grid grid-cols-2 gap-1.5 sm:grid-cols-3">
              {availableAgents.map((item) => {
                const active = item.id === selectedAgentId;
                return (
                  <button
                    key={item.id}
                    type="button"
                    onClick={() => setSelectedAgentId(item.id)}
                    className={`flex items-center justify-between rounded-md border px-2.5 py-2 text-left transition ${
                      active
                        ? 'border-white/[0.25] bg-white/[0.08] text-zinc-100'
                        : 'border-white/[0.07] bg-[#0e0e11] text-zinc-400 hover:border-white/[0.14]'
                    }`}
                  >
                    <div className="min-w-0 pr-1.5">
                      <div className="truncate text-xs font-medium">{item.display_name}</div>
                      <div className="font-mono text-[10px] text-zinc-600">
                        {item.installed ? '已就绪' : '未探测'}
                      </div>
                    </div>
                    {active && <Check className="h-3.5 w-3.5 shrink-0 text-zinc-100" />}
                  </button>
                );
              })}
            </div>
          </div>

          <div>
            <label className="mb-1 block text-xs text-zinc-500">
              初始任务指令（可选，创建后自动注入终端）
            </label>
            <textarea
              rows={3}
              value={prompt}
              onChange={(e) => setPrompt(e.target.value)}
              placeholder="描述希望 Agent 开始执行的首条任务..."
              className="keel-textarea w-full"
            />
          </div>
        </div>

        <div className="flex items-center justify-between border-t border-white/[0.07] bg-[#121214] px-5 py-3">
          <span className="text-[11px] text-zinc-500">
            自动 APFS 克隆依赖 · 独立端口 · 物理复制 .env
          </span>
          <div className="flex items-center gap-2">
            <button type="button" onClick={onClose} className="keel-btn-secondary">
              取消
            </button>
            <button
              type="submit"
              disabled={submitting || !repoId || !name.trim()}
              className="keel-btn-primary"
            >
              {submitting ? '创建中...' : '创建并启动'}
            </button>
          </div>
        </div>
      </form>
    </div>
  );
}

interface ArchiveWorktreeModalProps {
  target: WorktreeListItem | null;
  onClose: () => void;
  onConfirm: (payload: {
    worktree_id: string;
    force_kill_pgid: boolean;
    delete_branch: boolean;
  }) => Promise<void>;
}

/** 归档 Worktree 与 PGID 零孤儿清场确认弹窗 */
export function ArchiveWorktreeModal({
  target,
  onClose,
  onConfirm,
}: ArchiveWorktreeModalProps) {
  const [forceKillPgid, setForceKillPgid] = useState(true);
  const [deleteBranch, setDeleteBranch] = useState(false);
  const [submitting, setSubmitting] = useState(false);

  useEffect(() => {
    if (target) {
      setForceKillPgid(true);
      setDeleteBranch(false);
    }
  }, [target]);

  if (!target) return null;

  const handleConfirm = async () => {
    setSubmitting(true);
    try {
      await onConfirm({
        worktree_id: target.worktree.id,
        force_kill_pgid: forceKillPgid,
        delete_branch: deleteBranch,
      });
      onClose();
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-4 backdrop-blur-[2px]"
      onClick={onClose}
    >
      <div
        onClick={(e) => e.stopPropagation()}
        className="w-full max-w-md overflow-hidden rounded-xl border border-white/[0.1] bg-[#161619] p-5 shadow-2xl"
      >
        <div className="flex items-center justify-between">
          <div className="flex items-center gap-2">
            <Archive className="h-4 w-4 text-zinc-400" />
            <h2 className="text-sm font-semibold text-zinc-100">
              归档 {target.worktree.name}
            </h2>
          </div>
          <button type="button" onClick={onClose} className="keel-btn-ghost h-7 w-7 p-0">
            <X className="h-4 w-4" />
          </button>
        </div>

        <p className="mt-2 text-xs leading-relaxed text-zinc-400">
          将移除独立工作目录 <code className="font-mono text-zinc-300">{target.worktree.branch}</code> 并回收其占用的全部子进程内存。
        </p>

        <div className="mt-4 space-y-2 text-xs text-zinc-300">
          <label className="flex cursor-pointer items-center gap-2">
            <input
              type="checkbox"
              checked={forceKillPgid}
              onChange={(e) => setForceKillPgid(e.target.checked)}
              className="accent-zinc-200"
            />
            按 PGID 彻底回收整棵进程树（零孤儿 MCP / Dev Server）
          </label>
          <label className="flex cursor-pointer items-center gap-2 text-zinc-400">
            <input
              type="checkbox"
              checked={deleteBranch}
              onChange={(e) => setDeleteBranch(e.target.checked)}
              className="accent-zinc-200"
            />
            同时删除本地 Git 分支
          </label>
        </div>

        <div className="mt-5 flex justify-end gap-2">
          <button type="button" onClick={onClose} className="keel-btn-secondary">
            取消
          </button>
          <button
            type="button"
            disabled={submitting}
            onClick={() => void handleConfirm()}
            className="keel-btn-danger"
          >
            {submitting ? '正在清理...' : '确认归档'}
          </button>
        </div>
      </div>
    </div>
  );
}
