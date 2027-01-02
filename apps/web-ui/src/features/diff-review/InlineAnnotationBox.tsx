// 红笔批注创建与展示内联卡片（统一深海黑曜石设计元素，去除花哨边框与多余胶囊）
import { useState } from 'react';
import {
  AlertTriangle,
  CheckCircle2,
  Edit3,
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
    <div className="keel-surface my-2 mr-4 ml-6 border-l-2 border-l-sky-400 p-3.5 shadow-lg">
      <div className="flex items-center justify-between gap-2 text-xs">
        <div className="flex items-center gap-2 font-mono text-[11px]">
          <span className="font-sans font-semibold text-[#f1f5f9]">新建批注</span>
          <span className="text-[#8f9bb0]">
            {filePath}:{lineLabel}
          </span>
          <span className="text-[#5b6578]">
            {side === 'new' ? 'New' : 'Old'} · {shortHash(currentHead)}
          </span>
        </div>
        <button
          type="button"
          onClick={onCancel}
          className="keel-btn-ghost h-6 w-6 p-0"
          title="取消"
        >
          <X className="h-3.5 w-3.5" />
        </button>
      </div>

      {codeSnippet && (
        <pre className="mt-2 max-h-24 overflow-auto rounded-md border border-white/[0.06] bg-[#0c0f15] px-2.5 py-1.5 font-mono text-[11px] leading-relaxed text-[#8f9bb0]">
          {codeSnippet}
        </pre>
      )}

      <textarea
        value={body}
        onChange={(e) => setBody(e.target.value)}
        rows={3}
        autoFocus
        placeholder="输入修改建议或重构要求（⌘+Enter 提交）..."
        onKeyDown={(e) => {
          if ((e.metaKey || e.ctrlKey) && e.key === 'Enter') {
            e.preventDefault();
            void handleSave();
          }
        }}
        className="keel-textarea mt-2 w-full"
      />

      <div className="mt-2.5 flex items-center justify-between gap-2">
        <span className="text-[11px] text-[#5b6578]">
          点击行号可单行批注，Shift+点击可选中多行
        </span>
        <div className="flex items-center gap-2">
          <button
            type="button"
            onClick={onCancel}
            className="keel-btn-secondary h-[28px]"
          >
            取消
          </button>
          <button
            type="button"
            disabled={submitting || !body.trim()}
            onClick={() => void handleSave()}
            className="keel-btn-primary h-[28px]"
          >
            {submitting ? '保存中...' : '添加批注'}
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

  const accentBorder = isHeadDrifted
    ? 'border-l-amber-400'
    : annotation.status === 'resolved'
      ? 'border-l-emerald-400/70 opacity-75'
      : 'border-l-rose-400';

  return (
    <div
      className={`keel-surface my-2 mr-4 ml-6 border-l-2 px-3.5 py-2.5 transition ${accentBorder}`}
    >
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex flex-wrap items-center gap-2 font-mono text-[11px]">
          <span
            className={`font-sans font-medium ${
              annotation.status === 'resolved'
                ? 'text-emerald-400'
                : isHeadDrifted
                  ? 'text-amber-300'
                  : 'text-rose-300'
            }`}
          >
            {statusMeta.label}
          </span>
          <span className="text-[#465063]">·</span>
          <span className="text-[#8f9bb0]">{lineLabel}</span>
          <span className="text-[#465063]">·</span>
          <span className="font-sans text-[#647084]">
            {formatRelativeTime(annotation.created_at)}
          </span>
          {isHeadDrifted && (
            <span
              className="inline-flex items-center gap-1 font-sans text-[11px] text-amber-300"
              title={`批注创建于 ${annotation.commit_hash}，当前 HEAD 为 ${currentHead}`}
            >
              <AlertTriangle className="h-3 w-3" />
              基线漂移
            </span>
          )}
        </div>

        <div className="flex items-center gap-0.5">
          <button
            type="button"
            disabled={busy}
            onClick={() => void handleToggleResolved()}
            className="keel-btn-ghost h-6 px-2 text-[11px]"
          >
            <CheckCircle2 className="h-3 w-3" />
            <span>{annotation.status === 'resolved' ? '重开' : '已解决'}</span>
          </button>
          <button
            type="button"
            disabled={busy}
            onClick={() => {
              setDraft(annotation.comment_body);
              setEditing((v) => !v);
            }}
            title="编辑"
            className="keel-btn-ghost h-6 w-6 p-0"
          >
            <Edit3 className="h-3 w-3" />
          </button>
          <button
            type="button"
            disabled={busy}
            onClick={() => void handleDelete()}
            title="删除"
            className="keel-btn-ghost h-6 w-6 p-0 hover:text-rose-300"
          >
            <Trash2 className="h-3 w-3" />
          </button>
        </div>
      </div>

      {editing ? (
        <div className="mt-2 space-y-2">
          <textarea
            value={draft}
            onChange={(e) => setDraft(e.target.value)}
            rows={2}
            className="keel-textarea w-full"
          />
          <div className="flex justify-end gap-2">
            <button
              type="button"
              onClick={() => setEditing(false)}
              className="keel-btn-secondary h-[26px] text-[11px]"
            >
              取消
            </button>
            <button
              type="button"
              disabled={busy || !draft.trim()}
              onClick={() => void handleSaveEdit()}
              className="keel-btn-primary h-[26px] text-[11px]"
            >
              保存
            </button>
          </div>
        </div>
      ) : (
        <p className="mt-1.5 whitespace-pre-wrap font-sans text-[12.5px] leading-relaxed text-[#dce4f0]">
          {annotation.comment_body}
        </p>
      )}
    </div>
  );
}
