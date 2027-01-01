// 红笔批注创建、编辑与展示内联卡片组件
import { useState } from 'react';
import {
  AlertTriangle,
  CheckCircle2,
  Edit3,
  MessageSquarePlus,
  Trash2,
  X,
} from 'lucide-react';
import {
  formatRelativeTime,
  getAnnotationStatusMeta,
  shortHash,
} from '../../lib/format';
import type { DiffSide, ReviewAnnotation } from '../../lib/types';

interface InlineAnnotationCreateProps {
  filePath: string;
  side: DiffSide;
  lineStart: number;
  lineEnd: number;
  codeSnippet: string;
  currentHead: string;
  submitting: boolean;
  onSubmit: (commentBody: string) => Promise<void>;
  onCancel: () => void;
}

/** 行内新建红笔批注编辑器 */
export function InlineAnnotationComposer({
  filePath,
  side,
  lineStart,
  lineEnd,
  codeSnippet,
  currentHead,
  submitting,
  onSubmit,
  onCancel,
}: InlineAnnotationCreateProps) {
  const [body, setBody] = useState('');

  const lineLabel = lineStart === lineEnd ? `L${lineStart}` : `L${lineStart}-L${lineEnd}`;

  const handleSave = async () => {
    const trimmed = body.trim();
    if (!trimmed) return;
    await onSubmit(trimmed);
  };

  return (
    <div className="my-2 ml-4 mr-3 rounded-xl border border-rose-500/45 bg-zinc-950/95 p-3 shadow-lg shadow-rose-950/20">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex items-center gap-2 text-xs">
          <MessageSquarePlus className="h-3.5 w-3.5 text-rose-400" />
          <span className="font-semibold text-rose-200">新建红笔批注</span>
          <span className="rounded bg-zinc-900 px-1.5 py-0.5 font-mono text-[11px] text-zinc-300">
            {filePath}:{lineLabel}
          </span>
          <span className="rounded border border-zinc-800 bg-zinc-900 px-1.5 py-0.5 font-mono text-[10px] text-zinc-400">
            {side === 'new' ? '新版本 (New)' : '旧版本 (Old)'} · {shortHash(currentHead)}
          </span>
        </div>
        <button
          type="button"
          onClick={onCancel}
          className="rounded p-1 text-zinc-500 hover:bg-zinc-800 hover:text-zinc-200"
          title="取消"
        >
          <X className="h-3.5 w-3.5" />
        </button>
      </div>

      {/* 锚定代码片段预览 */}
      {codeSnippet && (
        <pre className="mt-2 max-h-28 overflow-auto rounded-lg border border-zinc-800/90 bg-zinc-900/70 px-2.5 py-1.5 font-mono text-[11px] leading-relaxed text-zinc-300">
          {codeSnippet}
        </pre>
      )}

      <textarea
        value={body}
        onChange={(e) => setBody(e.target.value)}
        rows={3}
        autoFocus
        placeholder="输入修改要求、边界检查建议或需要重构的逻辑（支持 Command+Enter 提交）..."
        onKeyDown={(e) => {
          if ((e.metaKey || e.ctrlKey) && e.key === 'Enter') {
            e.preventDefault();
            void handleSave();
          }
        }}
        className="mt-2 w-full rounded-lg border border-zinc-800 bg-zinc-900/90 px-3 py-2 text-xs text-zinc-100 placeholder-zinc-500 outline-none transition focus:border-rose-500/60"
      />

      <div className="mt-2 flex items-center justify-between gap-2">
        <span className="text-[11px] text-zinc-500">
          提示：点击行号可单行批注，按住 Shift 点击另一行可选中多行区间
        </span>
        <div className="flex items-center gap-2">
          <button
            type="button"
            onClick={onCancel}
            className="rounded-lg border border-zinc-800 bg-zinc-900 px-3 py-1 text-xs text-zinc-300 hover:bg-zinc-800"
          >
            取消
          </button>
          <button
            type="button"
            disabled={submitting || !body.trim()}
            onClick={() => void handleSave()}
            className="rounded-lg border border-rose-500/50 bg-rose-500/20 px-3 py-1 text-xs font-medium text-rose-100 transition hover:bg-rose-500/30 disabled:opacity-45"
          >
            {submitting ? '保存中...' : '添加红笔批注'}
          </button>
        </div>
      </div>
    </div>
  );
}

interface InlineAnnotationCardProps {
  annotation: ReviewAnnotation;
  currentHead: string;
  onUpdate: (
    annotationId: string,
    patch: { comment_body?: string; status?: ReviewAnnotation['status'] },
  ) => Promise<void>;
  onDelete: (annotationId: string) => Promise<void>;
}

/** 已保存的行内红笔批注卡片 */
export function InlineAnnotationCard({
  annotation,
  currentHead,
  onUpdate,
  onDelete,
}: InlineAnnotationCardProps) {
  const [editing, setEditing] = useState(false);
  const [draft, setDraft] = useState(annotation.comment_body);
  const [busy, setBusy] = useState(false);

  const isHeadDrifted = Boolean(
    currentHead && annotation.commit_hash && annotation.commit_hash !== currentHead,
  );
  const statusMeta = getAnnotationStatusMeta(annotation.status);
  const lineLabel =
    annotation.line_start === annotation.line_end
      ? `L${annotation.line_start}`
      : `L${annotation.line_start}-L${annotation.line_end}`;

  const handleSaveEdit = async () => {
    const trimmed = draft.trim();
    if (!trimmed) return;
    setBusy(true);
    try {
      await onUpdate(annotation.id, { comment_body: trimmed });
      setEditing(false);
    } finally {
      setBusy(false);
    }
  };

  const handleToggleResolved = async () => {
    setBusy(true);
    try {
      await onUpdate(annotation.id, {
        status: annotation.status === 'resolved' ? 'open' : 'resolved',
      });
    } finally {
      setBusy(false);
    }
  };

  const handleDelete = async () => {
    setBusy(true);
    try {
      await onDelete(annotation.id);
    } finally {
      setBusy(false);
    }
  };

  return (
    <div
      className={`my-2 ml-4 mr-3 rounded-xl border p-3 transition ${
        isHeadDrifted
          ? 'border-amber-500/45 bg-amber-950/20'
          : annotation.status === 'resolved'
            ? 'border-emerald-500/25 bg-zinc-900/60 opacity-80'
            : 'border-rose-500/40 bg-rose-950/20'
      }`}
    >
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex flex-wrap items-center gap-2">
          <span
            className={`rounded border px-1.5 py-0.5 text-[10px] font-medium ${statusMeta.badgeClass}`}
          >
            {statusMeta.label}
          </span>
          <span className="rounded bg-zinc-900 px-1.5 py-0.5 font-mono text-[11px] text-zinc-300">
            {lineLabel} · {annotation.side === 'new' ? 'New' : 'Old'}
          </span>
          <span className="text-[11px] text-zinc-500">
            {formatRelativeTime(annotation.created_at)}
          </span>
          {isHeadDrifted && (
            <span
              className="inline-flex items-center gap-1 rounded border border-amber-500/40 bg-amber-500/15 px-1.5 py-0.5 text-[10px] font-medium text-amber-200"
              title={`批注创建于 ${annotation.commit_hash}，当前 HEAD 为 ${currentHead}`}
            >
              <AlertTriangle className="h-3 w-3 text-amber-400" />
              基线已漂移 (Outdated · {shortHash(annotation.commit_hash)} →{' '}
              {shortHash(currentHead)})
            </span>
          )}
        </div>

        <div className="flex items-center gap-1">
          <button
            type="button"
            disabled={busy}
            onClick={() => void handleToggleResolved()}
            title={annotation.status === 'resolved' ? '重新打开' : '标记已解决'}
            className="inline-flex items-center gap-1 rounded px-2 py-1 text-[11px] text-zinc-300 transition hover:bg-zinc-800 hover:text-emerald-300 disabled:opacity-45"
          >
            <CheckCircle2 className="h-3.5 w-3.5" />
            <span>{annotation.status === 'resolved' ? '重开' : '已解决'}</span>
          </button>
          <button
            type="button"
            disabled={busy}
            onClick={() => {
              setDraft(annotation.comment_body);
              setEditing((v) => !v);
            }}
            title="编辑批注"
            className="rounded p-1 text-zinc-400 transition hover:bg-zinc-800 hover:text-zinc-100 disabled:opacity-45"
          >
            <Edit3 className="h-3.5 w-3.5" />
          </button>
          <button
            type="button"
            disabled={busy}
            onClick={() => void handleDelete()}
            title="删除批注"
            className="rounded p-1 text-zinc-400 transition hover:bg-zinc-800 hover:text-rose-300 disabled:opacity-45"
          >
            <Trash2 className="h-3.5 w-3.5" />
          </button>
        </div>
      </div>

      {editing ? (
        <div className="mt-2 space-y-2">
          <textarea
            value={draft}
            onChange={(e) => setDraft(e.target.value)}
            rows={2}
            className="w-full rounded-lg border border-zinc-700 bg-zinc-900 px-2.5 py-1.5 text-xs text-zinc-100 outline-none focus:border-rose-500/60"
          />
          <div className="flex justify-end gap-2">
            <button
              type="button"
              onClick={() => setEditing(false)}
              className="rounded border border-zinc-800 px-2.5 py-1 text-[11px] text-zinc-400 hover:bg-zinc-800"
            >
              取消
            </button>
            <button
              type="button"
              disabled={busy || !draft.trim()}
              onClick={() => void handleSaveEdit()}
              className="rounded border border-rose-500/40 bg-rose-500/20 px-2.5 py-1 text-[11px] font-medium text-rose-100 hover:bg-rose-500/30 disabled:opacity-45"
            >
              保存修改
            </button>
          </div>
        </div>
      ) : (
        <p className="mt-2 whitespace-pre-wrap text-xs leading-relaxed text-zinc-100">
          {annotation.comment_body}
        </p>
      )}
    </div>
  );
}
