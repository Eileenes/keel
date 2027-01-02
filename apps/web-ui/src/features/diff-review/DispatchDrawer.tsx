// 红笔批注汇总与一键打回 Agent 修复抽屉（统一深海黑曜石设计系统）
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

  const promptPreview = useMemo(() => {
    if (selectedAnnotations.length === 0) {
      return '请先勾选至少一条批注，此处将自动生成派发给 Agent 的结构化修改指令。';
    }
    const lines: string[] = [
      `[Keel Code Review 指令 | Worktree: ${worktreeName} | HEAD: ${shortHash(currentHead)}]`,
      `请按以下 ${selectedAnnotations.length} 条批注逐条修改代码并验证测试通过：`,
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
        lines.push(`   锚定片段: ${ann.code_snippet.split('\n')[0]}`);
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
    <div
      className="fixed inset-0 z-40 flex justify-end bg-black/60 backdrop-blur-[2px]"
      onClick={onClose}
    >
      <aside
        className="flex h-full w-full max-w-xl flex-col border-l border-white/[0.09] bg-[#141821] shadow-2xl"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center justify-between border-b border-white/[0.07] px-5 py-3.5">
          <div>
            <h2 className="text-sm font-semibold text-[#f1f5f9]">
              打回 Agent 修复
            </h2>
            <p className="mt-0.5 font-mono text-[11px] text-[#6d788b]">
              {worktreeName} · {shortHash(currentHead)}
            </p>
          </div>
          <button type="button" onClick={onClose} className="keel-btn-ghost h-7 w-7 p-0">
            <X className="h-4 w-4" />
          </button>
        </div>

        <div className="flex-1 space-y-4 overflow-y-auto p-5">
          {hasDriftedSelected && (
            <div className="keel-panel flex items-start gap-2.5 border-l-2 border-l-amber-400 px-3.5 py-2.5 text-xs">
              <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0 text-amber-400" />
              <div className="text-[#cbd5e1]">
                部分批注基线与当前 HEAD 不一致，派发指令会自动附带上下文漂移提醒。
              </div>
            </div>
          )}

          <div>
            <div className="mb-2 flex items-center justify-between text-xs">
              <span className="font-medium text-[#cbd5e1]">
                批注清单 ({selectedIds.length} / {annotations.length})
              </span>
              {annotations.length > 0 && (
                <button
                  type="button"
                  onClick={toggleAll}
                  className="text-[11px] text-[#7e8a9e] hover:text-[#f1f5f9]"
                >
                  {selectedIds.length === annotations.length ? '取消全选' : '全选'}
                </button>
              )}
            </div>

            {annotations.length === 0 ? (
              <div className="rounded-lg border border-dashed border-white/[0.08] p-6 text-center text-xs text-[#647084]">
                当前 Worktree 暂无批注
              </div>
            ) : (
              <div className="divide-y divide-white/[0.05] overflow-hidden rounded-lg border border-white/[0.07] bg-[#0c0f15]">
                {annotations.map((ann) => {
                  const checked = selectedIds.includes(ann.id);
                  const statusMeta = getAnnotationStatusMeta(ann.status);
                  const range =
                    ann.line_start === ann.line_end
                      ? `L${ann.line_start}`
                      : `L${ann.line_start}-L${ann.line_end}`;

                  return (
                    <button
                      key={ann.id}
                      type="button"
                      onClick={() => toggleId(ann.id)}
                      className={`flex w-full items-start gap-2.5 px-3 py-2.5 text-left transition ${
                        checked ? 'bg-sky-500/[0.08]' : 'hover:bg-white/[0.03]'
                      }`}
                    >
                      <span className="mt-0.5 text-sky-400">
                        {checked ? (
                          <CheckSquare className="h-4 w-4" />
                        ) : (
                          <Square className="h-4 w-4 text-[#4f596b]" />
                        )}
                      </span>
                      <div className="min-w-0 flex-1">
                        <div className="flex items-center justify-between gap-2 font-mono text-[11px]">
                          <code className="truncate text-[#dce4f0]">
                            {ann.file_path}:{range}
                          </code>
                          <span className="shrink-0 font-sans text-[10.5px] text-[#7e8a9e]">
                            {statusMeta.label}
                          </span>
                        </div>
                        <p className="mt-1 line-clamp-2 text-xs text-[#8f9bb0]">
                          {ann.comment_body}
                        </p>
                      </div>
                    </button>
                  );
                })}
              </div>
            )}
          </div>

          <div>
            <div className="mb-1.5 text-xs font-medium text-[#cbd5e1]">
              修改指令预览
            </div>
            <pre className="max-h-56 overflow-auto rounded-lg border border-white/[0.07] bg-[#0c0f15] p-3 font-mono text-[11px] leading-relaxed text-[#b8c4d6]">
              {promptPreview}
            </pre>
          </div>

          {dispatchResult && (
            <div className="keel-panel flex items-center justify-between gap-2 border-l-2 border-l-emerald-400 px-3.5 py-2.5 text-xs text-[#dce4f0]">
              <span>已派发 {dispatchResult.dispatched_count} 条批注至 Agent 会话</span>
              <button
                type="button"
                onClick={() => onFocusTerminal(worktreeId, sessionId)}
                className="keel-btn-secondary h-[26px] text-[11px]"
              >
                <Terminal className="h-3 w-3" />
                查看终端
              </button>
            </div>
          )}
        </div>

        <div className="flex items-center justify-between gap-3 border-t border-white/[0.07] bg-[#0f1219] px-5 py-3">
          <button type="button" onClick={onClose} className="keel-btn-secondary">
            关闭
          </button>
          <button
            type="button"
            disabled={submitting || selectedIds.length === 0}
            onClick={() => void handleDispatch()}
            className="keel-btn-primary"
          >
            <Send className="h-3.5 w-3.5" />
            {submitting ? '正在派发...' : `派发给 Agent (${selectedIds.length})`}
          </button>
        </div>
      </aside>
    </div>
  );
}
