// 红笔批注汇总与一键打回 Agent 修复抽屉
import { useEffect, useMemo, useState } from 'react';
import {
  AlertTriangle,
  CheckSquare,
  Send,
  Square,
  Terminal,
  X,
} from 'lucide-react';
import { getAnnotationStatusMeta, shortHash } from '../../lib/format';
import type {
  DispatchAnnotationsResponse,
  ReviewAnnotation,
} from '../../lib/types';

interface DispatchDrawerProps {
  open: boolean;
  worktreeId: string;
  worktreeName: string;
  sessionId: string | null;
  currentHead: string;
  annotations: ReviewAnnotation[];
  onClose: () => void;
  onDispatch: (annotationIds: string[]) => Promise<DispatchAnnotationsResponse>;
  onFocusTerminal: (worktreeId: string, sessionId: string | null) => void;
}

export function DispatchDrawer({
  open,
  worktreeId,
  worktreeName,
  sessionId,
  currentHead,
  annotations,
  onClose,
  onDispatch,
  onFocusTerminal,
}: DispatchDrawerProps) {
  const [selectedIds, setSelectedIds] = useState<string[]>([]);
  const [submitting, setSubmitting] = useState(false);
  const [dispatchResult, setDispatchResult] =
    useState<DispatchAnnotationsResponse | null>(null);

  // 默认勾选所有尚未解决的批注
  useEffect(() => {
    const defaultSelected = annotations
      .filter((a) => a.status === 'open' || a.status === 'outdated')
      .map((a) => a.id);
    setSelectedIds(defaultSelected);
  }, [annotations, worktreeId]);

  const selectedAnnotations = useMemo(
    () => annotations.filter((a) => selectedIds.includes(a.id)),
    [annotations, selectedIds],
  );

  const hasDriftedSelected = useMemo(
    () =>
      selectedAnnotations.some(
        (a) => currentHead && a.commit_hash && a.commit_hash !== currentHead,
      ),
    [selectedAnnotations, currentHead],
  );

  // 实时构建将发送给 Agent 的结构化指令预览
  const promptPreview = useMemo(() => {
    if (selectedAnnotations.length === 0) {
      return '请先勾选至少一条红笔批注，此处将实时生成派发给 Agent 的结构化修改指令。';
    }
    const lines: string[] = [
      `[Keel Code Review 指令 | Worktree: ${worktreeName} | HEAD: ${shortHash(currentHead)}]`,
      `请按以下 ${selectedAnnotations.length} 条红笔批注逐条修改代码并验证测试通过：`,
      '',
    ];
    selectedAnnotations.forEach((ann, idx) => {
      const range =
        ann.line_start === ann.line_end
          ? `L${ann.line_start}`
          : `L${ann.line_start}-L${ann.line_end}`;
      lines.push(
        `${idx + 1}. ${ann.file_path}:${range} (${ann.side === 'new' ? '新代码' : '旧代码'})`,
      );
      if (currentHead && ann.commit_hash !== currentHead) {
        lines.push(
          `   [基线漂移提醒] 批注基于 ${shortHash(ann.commit_hash)}，当前 HEAD 为 ${shortHash(currentHead)}`,
        );
      }
      lines.push(`   意见: ${ann.comment_body}`);
      if (ann.code_snippet) {
        const snippetFirstLine = ann.code_snippet.split('\n')[0];
        lines.push(`   锚定片段: ${snippetFirstLine}`);
      }
      lines.push('');
    });
    return lines.join('\n');
  }, [selectedAnnotations, worktreeName, currentHead]);

  if (!open) return null;

  const toggleId = (id: string) => {
    setSelectedIds((prev) =>
      prev.includes(id) ? prev.filter((x) => x !== id) : [...prev, id],
    );
  };

  const toggleAll = () => {
    if (selectedIds.length === annotations.length) {
      setSelectedIds([]);
    } else {
      setSelectedIds(annotations.map((a) => a.id));
    }
  };

  const handleDispatch = async () => {
    if (selectedIds.length === 0) return;
    setSubmitting(true);
    try {
      const res = await onDispatch(selectedIds);
      setDispatchResult(res);
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <div className="fixed inset-0 z-40 flex justify-end bg-black/55 backdrop-blur-[2px]">
      <aside className="flex h-full w-full max-w-xl flex-col border-l border-zinc-800 bg-zinc-950 shadow-2xl">
        {/* 抽屉头部 */}
        <div className="flex items-center justify-between border-b border-zinc-800 px-5 py-3.5">
          <div>
            <h2 className="text-sm font-semibold text-zinc-100">
              汇总打回 Agent 修复
            </h2>
            <p className="mt-0.5 font-mono text-[11px] text-zinc-400">
              Worktree: {worktreeName} · HEAD {shortHash(currentHead)}
            </p>
          </div>
          <button
            type="button"
            onClick={onClose}
            className="rounded-lg p-1.5 text-zinc-400 hover:bg-zinc-800 hover:text-zinc-100"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        {/* 抽屉内容区 */}
        <div className="flex-1 space-y-4 overflow-y-auto p-5">
          {hasDriftedSelected && (
            <div className="flex items-start gap-2 rounded-xl border border-amber-500/40 bg-amber-950/30 px-3.5 py-2.5 text-xs text-amber-200">
              <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0 text-amber-400" />
              <div>
                <div className="font-medium">检测到选中批注存在基线漂移</div>
                <p className="mt-0.5 text-[11px] text-amber-200/80">
                  部分批注创建时的 Commit 与当前 HEAD 不一致，派发指令会自动附带基线漂移提示，提醒 Agent 核对行号上下文。
                </p>
              </div>
            </div>
          )}

          {/* 批注选择列表 */}
          <div>
            <div className="mb-2 flex items-center justify-between">
              <span className="text-xs font-medium text-zinc-300">
                批注清单 ({selectedIds.length} / {annotations.length} 已选)
              </span>
              {annotations.length > 0 && (
                <button
                  type="button"
                  onClick={toggleAll}
                  className="text-[11px] text-zinc-400 hover:text-zinc-200"
                >
                  {selectedIds.length === annotations.length ? '取消全选' : '全选全部'}
                </button>
              )}
            </div>

            {annotations.length === 0 ? (
              <div className="rounded-xl border border-dashed border-zinc-800 p-6 text-center text-xs text-zinc-500">
                当前 Worktree 暂无红笔批注，请先在左侧代码行点击添加批注。
              </div>
            ) : (
              <div className="space-y-2">
                {annotations.map((ann) => {
                  const checked = selectedIds.includes(ann.id);
                  const statusMeta = getAnnotationStatusMeta(ann.status);
                  const drifted =
                    currentHead &&
                    ann.commit_hash &&
                    ann.commit_hash !== currentHead;
                  const range =
                    ann.line_start === ann.line_end
                      ? `L${ann.line_start}`
                      : `L${ann.line_start}-L${ann.line_end}`;

                  return (
                    <button
                      key={ann.id}
                      type="button"
                      onClick={() => toggleId(ann.id)}
                      className={`flex w-full items-start gap-2.5 rounded-xl border p-3 text-left transition ${
                        checked
                          ? 'border-rose-500/45 bg-rose-950/20'
                          : 'border-zinc-800 bg-zinc-900/50 hover:border-zinc-700'
                      }`}
                    >
                      <span className="mt-0.5 text-rose-400">
                        {checked ? (
                          <CheckSquare className="h-4 w-4" />
                        ) : (
                          <Square className="h-4 w-4 text-zinc-600" />
                        )}
                      </span>
                      <div className="min-w-0 flex-1">
                        <div className="flex flex-wrap items-center gap-1.5">
                          <code className="truncate font-mono text-[11px] text-zinc-200">
                            {ann.file_path}:{range}
                          </code>
                          <span
                            className={`rounded border px-1.5 py-0.5 text-[10px] ${statusMeta.badgeClass}`}
                          >
                            {statusMeta.label}
                          </span>
                          {drifted && (
                            <span className="rounded border border-amber-500/35 bg-amber-500/15 px-1.5 py-0.5 text-[10px] text-amber-300">
                              Outdated
                            </span>
                          )}
                        </div>
                        <p className="mt-1 line-clamp-2 text-xs text-zinc-300">
                          {ann.comment_body}
                        </p>
                      </div>
                    </button>
                  );
                })}
              </div>
            )}
          </div>

          {/* 指令预览 */}
          <div>
            <div className="mb-1.5 text-xs font-medium text-zinc-300">
              将发送给 Agent 的结构化修改指令预览
            </div>
            <pre className="max-h-56 overflow-auto rounded-xl border border-zinc-800 bg-zinc-900/80 p-3 font-mono text-[11px] leading-relaxed text-zinc-300">
              {promptPreview}
            </pre>
          </div>

          {/* 派发成功反馈 */}
          {dispatchResult && (
            <div className="rounded-xl border border-emerald-500/40 bg-emerald-950/25 p-3 text-xs text-emerald-200">
              <div className="flex items-center justify-between">
                <span className="font-semibold">
                  已成功打回 {dispatchResult.dispatched_count} 条批注至 Agent 会话
                </span>
                <button
                  type="button"
                  onClick={() => onFocusTerminal(worktreeId, sessionId)}
                  className="inline-flex items-center gap-1 rounded border border-emerald-500/40 bg-emerald-500/15 px-2 py-0.5 text-[11px] text-emerald-200 hover:bg-emerald-500/25"
                >
                  <Terminal className="h-3 w-3" />
                  切到终端查看
                </button>
              </div>
              {dispatchResult.head_drifted && (
                <p className="mt-1 text-[11px] text-amber-300">
                  注：服务端检测到部分批注存在基线漂移（head_drifted = true）。
                </p>
              )}
            </div>
          )}
        </div>

        {/* 底部操作栏 */}
        <div className="flex items-center justify-between gap-3 border-t border-zinc-800 bg-zinc-900/50 px-5 py-3.5">
          <button
            type="button"
            onClick={onClose}
            className="rounded-lg border border-zinc-700 bg-zinc-900 px-3.5 py-2 text-xs text-zinc-300 hover:bg-zinc-800"
          >
            关闭
          </button>
          <button
            type="button"
            disabled={submitting || selectedIds.length === 0}
            onClick={() => void handleDispatch()}
            className="inline-flex items-center gap-2 rounded-lg border border-rose-500/50 bg-rose-500/25 px-4 py-2 text-xs font-semibold text-rose-100 transition hover:bg-rose-500/35 disabled:opacity-45"
          >
            <Send className="h-3.5 w-3.5" />
            {submitting
              ? '正在派发指令...'
              : `一键打回 Agent 修复 (${selectedIds.length})`}
          </button>
        </div>
      </aside>
    </div>
  );
}
