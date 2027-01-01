// 红笔 Diff 审阅主视图：左侧文件树 + 右侧统一/双栏 Diff + 行内批注 + 打回修复抽屉
import { Fragment, useCallback, useEffect, useMemo, useState } from 'react';
import {
  AlertTriangle,
  Columns2,
  FileCode2,
  GitBranch,
  MessageSquare,
  RefreshCw,
  Rows3,
  Send,
  Terminal,
} from 'lucide-react';
import { keelBridge } from '../../lib/bridge';
import { shortHash } from '../../lib/format';
import type {
  DiffSide,
  DispatchAnnotationsResponse,
  GitDiffFile,
  GitDiffLine,
  GitDiffResponse,
  ReviewAnnotation,
  ReviewListResponse,
  WorktreeListItem,
} from '../../lib/types';
import { DispatchDrawer } from './DispatchDrawer';
import {
  InlineAnnotationCard,
  InlineAnnotationComposer,
} from './InlineAnnotationBox';

interface DiffViewerProps {
  worktrees: WorktreeListItem[];
  selectedWorktreeId: string;
  onSelectWorktree: (worktreeId: string) => void;
  onFocusTerminal: (worktreeId: string, sessionId: string | null) => void;
}

interface LineSelectionAnchor {
  filePath: string;
  side: DiffSide;
  lineStart: number;
  lineEnd: number;
  anchorKey: string;
  codeSnippet: string;
}

interface SplitRow {
  left: GitDiffLine | null;
  right: GitDiffLine | null;
}

/** 将单个 Hunk 的线性 Diff 行整理为左右双栏对齐行 */
function buildSplitRows(lines: GitDiffLine[]): SplitRow[] {
  const rows: SplitRow[] = [];
  let i = 0;
  while (i < lines.length) {
    const line = lines[i];
    if (line.kind === 'context') {
      rows.push({ left: line, right: line });
      i += 1;
      continue;
    }

    // 收集连续删除块与紧随其后的连续新增块，成对并排显示
    const dels: GitDiffLine[] = [];
    while (i < lines.length && lines[i].kind === 'del') {
      dels.push(lines[i]);
      i += 1;
    }
    const adds: GitDiffLine[] = [];
    while (i < lines.length && lines[i].kind === 'add') {
      adds.push(lines[i]);
      i += 1;
    }
    const maxLen = Math.max(dels.length, adds.length);
    for (let k = 0; k < maxLen; k += 1) {
      rows.push({
        left: dels[k] ?? null,
        right: adds[k] ?? null,
      });
    }
  }
  return rows;
}

/** 提取某文件中指定侧与行号区间的代码文本快照 */
function extractSnippet(
  file: GitDiffFile | undefined,
  side: DiffSide,
  start: number,
  end: number,
): string {
  if (!file) return '';
  const low = Math.min(start, end);
  const high = Math.max(start, end);
  const collected: string[] = [];
  for (const hunk of file.hunks) {
    for (const line of hunk.lines) {
      const lineNo = side === 'new' ? line.new_line : line.old_line;
      if (lineNo !== null && lineNo >= low && lineNo <= high) {
        collected.push(line.content);
      }
    }
  }
  return collected.join('\n');
}

function getFileStatusBadge(status: string): { label: string; cls: string } {
  switch (status) {
    case 'added':
      return {
        label: 'A',
        cls: 'border-emerald-500/35 bg-emerald-500/15 text-emerald-300',
      };
    case 'deleted':
      return {
        label: 'D',
        cls: 'border-rose-500/35 bg-rose-500/15 text-rose-300',
      };
    case 'renamed':
      return {
        label: 'R',
        cls: 'border-sky-500/35 bg-sky-500/15 text-sky-300',
      };
    default:
      return {
        label: 'M',
        cls: 'border-amber-500/35 bg-amber-500/15 text-amber-300',
      };
  }
}

export function DiffViewer({
  worktrees,
  selectedWorktreeId,
  onSelectWorktree,
  onFocusTerminal,
}: DiffViewerProps) {
  const activeWorktrees = useMemo(
    () => worktrees.filter((w) => w.worktree.status === 'active'),
    [worktrees],
  );

  const currentWorktreeItem = useMemo(
    () =>
      activeWorktrees.find((w) => w.worktree.id === selectedWorktreeId) ??
      activeWorktrees[0] ??
      null,
    [activeWorktrees, selectedWorktreeId],
  );

  const effectiveWorktreeId = currentWorktreeItem?.worktree.id ?? '';

  const [diffData, setDiffData] = useState<GitDiffResponse | null>(null);
  const [annotations, setAnnotations] = useState<ReviewAnnotation[]>([]);
  const [currentHead, setCurrentHead] = useState<string>('');
  const [selectedFilePath, setSelectedFilePath] = useState<string>('');
  const [viewMode, setViewMode] = useState<'unified' | 'split'>('unified');
  const [loading, setLoading] = useState(false);
  const [selection, setSelection] = useState<LineSelectionAnchor | null>(null);
  const [savingAnnotation, setSavingAnnotation] = useState(false);
  const [drawerOpen, setDrawerOpen] = useState(false);

  const loadDiffAndReview = useCallback(async (wtId: string) => {
    if (!wtId) return;
    setLoading(true);
    try {
      const [diffResp, reviewResp] = await Promise.all([
        keelBridge.call<GitDiffResponse>('git.diff', { worktree_id: wtId }),
        keelBridge.call<ReviewListResponse>('review.list', { worktree_id: wtId }),
      ]);
      setDiffData(diffResp);
      setAnnotations(reviewResp.annotations);
      setCurrentHead(reviewResp.current_head || diffResp.commit_hash);
      setSelectedFilePath((prev) =>
        diffResp.files.some((f) => f.path === prev)
          ? prev
          : diffResp.files[0]?.path ?? '',
      );
      setSelection(null);
    } catch (err) {
      keelBridge.notifyToast({
        title: '加载 Diff 失败',
        detail: err instanceof Error ? err.message : String(err),
        tone: 'error',
      });
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    if (effectiveWorktreeId) {
      void loadDiffAndReview(effectiveWorktreeId);
    }
  }, [effectiveWorktreeId, loadDiffAndReview]);

  // 订阅 git_changed 事件以在 Agent 改完代码后实时刷新 Diff
  useEffect(() => {
    return keelBridge.subscribeEvent((method, params) => {
      if (method === 'event.git_changed') {
        const p = params as { worktree_id?: string } | undefined;
        if (p?.worktree_id === effectiveWorktreeId) {
          void loadDiffAndReview(effectiveWorktreeId);
        }
      }
    });
  }, [effectiveWorktreeId, loadDiffAndReview]);

  const currentFile = useMemo(
    () =>
      diffData?.files.find((f) => f.path === selectedFilePath) ??
      diffData?.files[0],
    [diffData, selectedFilePath],
  );

  // 按文件统计待处理批注数
  const fileAnnotationCount = useMemo(() => {
    const map = new Map<string, number>();
    for (const ann of annotations) {
      if (ann.status === 'resolved') continue;
      map.set(ann.file_path, (map.get(ann.file_path) ?? 0) + 1);
    }
    return map;
  }, [annotations]);

  const currentFileAnnotations = useMemo(
    () =>
      annotations.filter((a) => a.file_path === (currentFile?.path ?? '')),
    [annotations, currentFile],
  );

  const openAnnotationCount = useMemo(
    () =>
      annotations.filter((a) => a.status === 'open' || a.status === 'outdated')
        .length,
    [annotations],
  );

  const driftedCount = useMemo(
    () =>
      annotations.filter(
        (a) => currentHead && a.commit_hash && a.commit_hash !== currentHead,
      ).length,
    [annotations, currentHead],
  );

  /** 点击行号触发单行选中或 Shift+点击区间选中 */
  const handleSelectLine = (
    e: React.MouseEvent,
    side: DiffSide,
    lineNumber: number | null,
    anchorKey: string,
    lineContent: string,
  ) => {
    if (!currentFile || lineNumber === null) return;

    if (
      e.shiftKey &&
      selection &&
      selection.filePath === currentFile.path &&
      selection.side === side
    ) {
      const start = Math.min(selection.lineStart, lineNumber);
      const end = Math.max(selection.lineStart, lineNumber);
      const snippet = extractSnippet(currentFile, side, start, end);
      setSelection({
        filePath: currentFile.path,
        side,
        lineStart: start,
        lineEnd: end,
        anchorKey,
        codeSnippet: snippet || lineContent,
      });
      return;
    }

    setSelection({
      filePath: currentFile.path,
      side,
      lineStart: lineNumber,
      lineEnd: lineNumber,
      anchorKey,
      codeSnippet: lineContent,
    });
  };

  const handleCreateAnnotation = async (commentBody: string) => {
    if (!selection || !effectiveWorktreeId) return;
    setSavingAnnotation(true);
    try {
      const resp = await keelBridge.call<{ annotation: ReviewAnnotation }>(
        'review.add_annotation',
        {
          worktree_id: effectiveWorktreeId,
          commit_hash: currentHead,
          file_path: selection.filePath,
          side: selection.side,
          line_start: selection.lineStart,
          line_end: selection.lineEnd,
          code_snippet: selection.codeSnippet,
          comment_body: commentBody,
        },
      );
      setAnnotations((prev) => [...prev, resp.annotation]);
      setSelection(null);
    } catch (err) {
      keelBridge.notifyToast({
        title: '保存批注失败',
        detail: err instanceof Error ? err.message : String(err),
        tone: 'error',
      });
    } finally {
      setSavingAnnotation(false);
    }
  };

  const handleUpdateAnnotation = async (
    annotationId: string,
    patch: { comment_body?: string; status?: ReviewAnnotation['status'] },
  ) => {
    const resp = await keelBridge.call<{ annotation: ReviewAnnotation }>(
      'review.update',
      {
        annotation_id: annotationId,
        ...patch,
      },
    );
    setAnnotations((prev) =>
      prev.map((a) => (a.id === annotationId ? resp.annotation : a)),
    );
  };

  const handleDeleteAnnotation = async (annotationId: string) => {
    await keelBridge.call('review.delete', { annotation_id: annotationId });
    setAnnotations((prev) => prev.filter((a) => a.id !== annotationId));
  };

  const handleDispatch = async (
    annotationIds: string[],
  ): Promise<DispatchAnnotationsResponse> => {
    const res = await keelBridge.call<DispatchAnnotationsResponse>(
      'review.dispatch_to_agent',
      {
        worktree_id: effectiveWorktreeId,
        commit_hash: currentHead,
        annotation_ids: annotationIds,
      },
    );
    // 刷新批注状态为 dispatched
    const reviewResp = await keelBridge.call<ReviewListResponse>('review.list', {
      worktree_id: effectiveWorktreeId,
    });
    setAnnotations(reviewResp.annotations);
    keelBridge.notifyToast({
      title: `已派发 ${res.dispatched_count} 条红笔批注给 Agent`,
      tone: 'success',
    });
    return res;
  };

  /** 判断某批注是否应渲染在当前行下方 */
  const getAnnotationsAnchoredAt = (
    side: DiffSide,
    lineNo: number | null,
  ): ReviewAnnotation[] => {
    if (lineNo === null) return [];
    return currentFileAnnotations.filter(
      (a) => a.side === side && a.line_end === lineNo,
    );
  };

  const isLineSelected = (side: DiffSide, lineNo: number | null): boolean => {
    if (!selection || !currentFile || lineNo === null) return false;
    return (
      selection.filePath === currentFile.path &&
      selection.side === side &&
      lineNo >= selection.lineStart &&
      lineNo <= selection.lineEnd
    );
  };

  if (activeWorktrees.length === 0) {
    return (
      <div className="flex h-full items-center justify-center text-sm text-zinc-500">
        当前暂无活跃 Worktree 可供 Diff 审阅。
      </div>
    );
  }

  return (
    <div className="flex h-full flex-col overflow-hidden">
      {/* 审阅顶栏 */}
      <div className="flex flex-wrap items-center justify-between gap-3 border-b border-zinc-800/90 bg-zinc-900/60 px-5 py-2.5">
        <div className="flex flex-wrap items-center gap-2.5">
          <div className="inline-flex items-center gap-1.5 rounded-lg border border-zinc-800 bg-zinc-950/80 px-2.5 py-1 text-xs">
            <GitBranch className="h-3.5 w-3.5 text-emerald-400" />
            <span className="text-zinc-400">审阅 Worktree</span>
            <select
              value={effectiveWorktreeId}
              onChange={(e) => onSelectWorktree(e.target.value)}
              className="bg-transparent font-mono text-xs font-medium text-zinc-100 outline-none"
            >
              {activeWorktrees.map((item) => (
                <option
                  key={item.worktree.id}
                  value={item.worktree.id}
                  className="bg-zinc-900"
                >
                  {item.worktree.name} ({item.worktree.branch})
                </option>
              ))}
            </select>
          </div>

          <span className="rounded border border-zinc-800 bg-zinc-950/80 px-2 py-1 font-mono text-[11px] text-zinc-300">
            HEAD {shortHash(currentHead)}
          </span>

          {driftedCount > 0 && (
            <span className="inline-flex items-center gap-1 rounded border border-amber-500/40 bg-amber-500/12 px-2 py-1 text-[11px] text-amber-200">
              <AlertTriangle className="h-3.5 w-3.5 text-amber-400" />
              {driftedCount} 条批注基线已漂移
            </span>
          )}
        </div>

        <div className="flex items-center gap-2">
          {/* 统一 / 双栏切换 */}
          <div className="inline-flex rounded-lg border border-zinc-800 bg-zinc-950/80 p-0.5">
            <button
              type="button"
              onClick={() => setViewMode('unified')}
              className={`inline-flex items-center gap-1 rounded-md px-2.5 py-1 text-[11px] font-medium transition ${
                viewMode === 'unified'
                  ? 'bg-zinc-800 text-zinc-100'
                  : 'text-zinc-400 hover:text-zinc-200'
              }`}
            >
              <Rows3 className="h-3 w-3" />
              统一视图
            </button>
            <button
              type="button"
              onClick={() => setViewMode('split')}
              className={`inline-flex items-center gap-1 rounded-md px-2.5 py-1 text-[11px] font-medium transition ${
                viewMode === 'split'
                  ? 'bg-zinc-800 text-zinc-100'
                  : 'text-zinc-400 hover:text-zinc-200'
              }`}
            >
              <Columns2 className="h-3 w-3" />
              双栏对比
            </button>
          </div>

          <button
            type="button"
            onClick={() => void loadDiffAndReview(effectiveWorktreeId)}
            disabled={loading}
            className="inline-flex items-center gap-1 rounded-lg border border-zinc-800 bg-zinc-900/80 px-2.5 py-1.5 text-xs text-zinc-300 hover:bg-zinc-800"
          >
            <RefreshCw className={`h-3.5 w-3.5 ${loading ? 'animate-spin' : ''}`} />
            刷新
          </button>

          <button
            type="button"
            onClick={() =>
              onFocusTerminal(
                effectiveWorktreeId,
                currentWorktreeItem?.session?.id ?? null,
              )
            }
            className="inline-flex items-center gap-1.5 rounded-lg border border-zinc-800 bg-zinc-900/80 px-2.5 py-1.5 text-xs text-zinc-300 hover:bg-zinc-800"
          >
            <Terminal className="h-3.5 w-3.5 text-emerald-400" />
            终端
          </button>

          <button
            type="button"
            onClick={() => setDrawerOpen(true)}
            className="inline-flex items-center gap-1.5 rounded-lg border border-rose-500/45 bg-rose-500/20 px-3 py-1.5 text-xs font-medium text-rose-100 transition hover:bg-rose-500/30"
          >
            <Send className="h-3.5 w-3.5" />
            打回 Agent 修复
            <span className="rounded-full bg-rose-500/30 px-1.5 py-0.2 font-mono text-[10px]">
              {openAnnotationCount}
            </span>
          </button>
        </div>
      </div>

      {/* 主区域：左侧变更文件树 + 右侧代码 Diff */}
      <div className="flex min-h-0 flex-1 overflow-hidden">
        {/* 左侧变更文件列表 */}
        <aside className="flex w-72 shrink-0 flex-col border-r border-zinc-800/90 bg-zinc-950/60">
          <div className="flex items-center justify-between border-b border-zinc-800/80 px-3.5 py-2 text-[11px] font-medium text-zinc-400">
            <span>变更文件 ({diffData?.files.length ?? 0})</span>
            <span className="font-mono text-[10px] text-zinc-500">
              {annotations.length} 条批注
            </span>
          </div>
          <div className="flex-1 space-y-1 overflow-y-auto p-2">
            {(diffData?.files ?? []).map((file) => {
              const badge = getFileStatusBadge(file.status);
              const isSelected = file.path === currentFile?.path;
              const annCount = fileAnnotationCount.get(file.path) ?? 0;

              return (
                <button
                  key={file.path}
                  type="button"
                  onClick={() => {
                    setSelectedFilePath(file.path);
                    setSelection(null);
                  }}
                  className={`flex w-full items-start gap-2 rounded-lg border px-2.5 py-2 text-left transition ${
                    isSelected
                      ? 'border-zinc-700 bg-zinc-800/85 text-zinc-100'
                      : 'border-transparent text-zinc-400 hover:bg-zinc-900/80 hover:text-zinc-200'
                  }`}
                >
                  <span
                    className={`mt-0.5 shrink-0 rounded border px-1 py-0.2 font-mono text-[10px] font-semibold ${badge.cls}`}
                  >
                    {badge.label}
                  </span>
                  <div className="min-w-0 flex-1">
                    <div className="truncate font-mono text-[11px]">
                      {file.path}
                    </div>
                    <div className="mt-1 flex items-center gap-2 font-mono text-[10px]">
                      <span className="text-emerald-400">+{file.additions}</span>
                      <span className="text-rose-400">-{file.deletions}</span>
                      {annCount > 0 && (
                        <span className="inline-flex items-center gap-0.5 rounded bg-rose-500/20 px-1 text-rose-300">
                          <MessageSquare className="h-2.5 w-2.5" />
                          {annCount}
                        </span>
                      )}
                    </div>
                  </div>
                </button>
              );
            })}
          </div>
        </aside>

        {/* 右侧 Diff 代码画布 */}
        <main className="min-w-0 flex-1 overflow-auto bg-[#0b0b0e]">
          {!currentFile ? (
            <div className="flex h-full items-center justify-center text-xs text-zinc-500">
              当前分支没有检测到文件变更
            </div>
          ) : (
            <div className="pb-16">
              {/* 文件头部信息 */}
              <div className="sticky top-0 z-10 flex items-center justify-between border-b border-zinc-800/90 bg-zinc-900/95 px-4 py-2 backdrop-blur">
                <div className="flex items-center gap-2 font-mono text-xs text-zinc-200">
                  <FileCode2 className="h-4 w-4 text-zinc-400" />
                  <span>{currentFile.path}</span>
                  {currentFile.old_path && (
                    <span className="text-zinc-500">
                      ← {currentFile.old_path}
                    </span>
                  )}
                </div>
                <div className="flex items-center gap-3 font-mono text-[11px]">
                  <span className="text-emerald-400">+{currentFile.additions}</span>
                  <span className="text-rose-400">-{currentFile.deletions}</span>
                  <span className="text-zinc-500">
                    点击行号添加红笔批注（Shift 多选）
                  </span>
                </div>
              </div>

              {currentFile.is_binary ? (
                <div className="p-8 text-center text-xs text-zinc-500">
                  二进制文件变更，跳过文本 Diff 渲染。
                </div>
              ) : (
                <div className="divide-y divide-zinc-800/70">
                  {currentFile.hunks.map((hunk, hunkIdx) => (
                    <div key={`${hunk.header}-${hunkIdx}`}>
                      {/* Hunk 头部 */}
                      <div className="border-y border-zinc-800/80 bg-zinc-900/55 px-4 py-1.5 font-mono text-[11px] text-sky-300/85">
                        {hunk.header}
                      </div>

                      {viewMode === 'unified' ? (
                        <div className="font-mono text-xs leading-6">
                          {hunk.lines.map((line, lineIdx) => {
                            const side: DiffSide =
                              line.kind === 'del' ? 'old' : 'new';
                            const targetLineNo =
                              side === 'old' ? line.old_line : line.new_line;
                            const anchorKey = `u-${hunkIdx}-${lineIdx}`;
                            const selected = isLineSelected(side, targetLineNo);
                            const anchored = getAnnotationsAnchoredAt(
                              side,
                              targetLineNo,
                            );

                            const rowBg = selected
                              ? 'bg-rose-500/18'
                              : line.kind === 'add'
                                ? 'bg-emerald-500/10 hover:bg-emerald-500/16'
                                : line.kind === 'del'
                                  ? 'bg-rose-500/10 hover:bg-rose-500/16'
                                  : 'hover:bg-zinc-900/70';

                            const prefix =
                              line.kind === 'add'
                                ? '+'
                                : line.kind === 'del'
                                  ? '-'
                                  : ' ';
                            const prefixColor =
                              line.kind === 'add'
                                ? 'text-emerald-400'
                                : line.kind === 'del'
                                  ? 'text-rose-400'
                                  : 'text-zinc-600';

                            return (
                              <Fragment key={anchorKey}>
                                <div
                                  onClick={(e) =>
                                    handleSelectLine(
                                      e,
                                      side,
                                      targetLineNo,
                                      anchorKey,
                                      line.content,
                                    )
                                  }
                                  className={`group flex cursor-pointer select-text items-stretch border-l-2 ${
                                    selected
                                      ? 'border-rose-400'
                                      : anchored.length > 0
                                        ? 'border-rose-500/70'
                                        : 'border-transparent'
                                  } ${rowBg}`}
                                >
                                  <span className="w-12 shrink-0 select-none border-r border-zinc-800/70 px-2 text-right text-[11px] text-zinc-600">
                                    {line.old_line ?? ''}
                                  </span>
                                  <span className="w-12 shrink-0 select-none border-r border-zinc-800/70 px-2 text-right text-[11px] text-zinc-500">
                                    {line.new_line ?? ''}
                                  </span>
                                  <span
                                    className={`w-6 shrink-0 select-none text-center ${prefixColor}`}
                                  >
                                    {prefix}
                                  </span>
                                  <pre className="min-w-0 flex-1 whitespace-pre-wrap break-all pr-4 text-zinc-200">
                                    {line.content || ' '}
                                  </pre>
                                </div>

                                {/* 已有行内批注 */}
                                {anchored.map((ann) => (
                                  <InlineAnnotationCard
                                    key={ann.id}
                                    annotation={ann}
                                    currentHead={currentHead}
                                    onUpdate={handleUpdateAnnotation}
                                    onDelete={handleDeleteAnnotation}
                                  />
                                ))}

                                {/* 正在新建批注编辑器 */}
                                {selection &&
                                  selection.anchorKey === anchorKey && (
                                    <InlineAnnotationComposer
                                      filePath={selection.filePath}
                                      side={selection.side}
                                      lineStart={selection.lineStart}
                                      lineEnd={selection.lineEnd}
                                      codeSnippet={selection.codeSnippet}
                                      currentHead={currentHead}
                                      submitting={savingAnnotation}
                                      onSubmit={handleCreateAnnotation}
                                      onCancel={() => setSelection(null)}
                                    />
                                  )}
                              </Fragment>
                            );
                          })}
                        </div>
                      ) : (
                        /* 双栏对比模式 */
                        <div className="font-mono text-xs leading-6">
                          {buildSplitRows(hunk.lines).map((pair, rowIdx) => {
                            const left = pair.left;
                            const right = pair.right;
                            const leftKey = `sl-${hunkIdx}-${rowIdx}`;
                            const rightKey = `sr-${hunkIdx}-${rowIdx}`;

                            const leftSelected = isLineSelected(
                              'old',
                              left?.old_line ?? null,
                            );
                            const rightSelected = isLineSelected(
                              'new',
                              right?.new_line ?? null,
                            );

                            const leftAnns =
                              left && left.kind === 'del'
                                ? getAnnotationsAnchoredAt('old', left.old_line)
                                : [];
                            const rightAnns = right
                              ? getAnnotationsAnchoredAt('new', right.new_line)
                              : [];

                            return (
                              <Fragment key={`split-${hunkIdx}-${rowIdx}`}>
                                <div className="grid grid-cols-2 divide-x divide-zinc-800/80">
                                  {/* 左栏（旧版本） */}
                                  <div
                                    onClick={(e) =>
                                      left &&
                                      handleSelectLine(
                                        e,
                                        'old',
                                        left.old_line,
                                        leftKey,
                                        left.content,
                                      )
                                    }
                                    className={`flex min-w-0 cursor-pointer ${
                                      leftSelected
                                        ? 'bg-rose-500/20'
                                        : left?.kind === 'del'
                                          ? 'bg-rose-500/10 hover:bg-rose-500/16'
                                          : left
                                            ? 'hover:bg-zinc-900/60'
                                            : 'bg-zinc-950/60'
                                    }`}
                                  >
                                    <span className="w-11 shrink-0 select-none border-r border-zinc-800/70 px-1.5 text-right text-[11px] text-zinc-500">
                                      {left?.old_line ?? ''}
                                    </span>
                                    <span className="w-5 shrink-0 select-none text-center text-rose-400">
                                      {left?.kind === 'del' ? '-' : ''}
                                    </span>
                                    <pre className="min-w-0 flex-1 whitespace-pre-wrap break-all pr-2 text-zinc-300">
                                      {left ? left.content || ' ' : ''}
                                    </pre>
                                  </div>

                                  {/* 右栏（新版本） */}
                                  <div
                                    onClick={(e) =>
                                      right &&
                                      handleSelectLine(
                                        e,
                                        'new',
                                        right.new_line,
                                        rightKey,
                                        right.content,
                                      )
                                    }
                                    className={`flex min-w-0 cursor-pointer ${
                                      rightSelected
                                        ? 'bg-rose-500/20'
                                        : right?.kind === 'add'
                                          ? 'bg-emerald-500/10 hover:bg-emerald-500/16'
                                          : right
                                            ? 'hover:bg-zinc-900/60'
                                            : 'bg-zinc-950/60'
                                    }`}
                                  >
                                    <span className="w-11 shrink-0 select-none border-r border-zinc-800/70 px-1.5 text-right text-[11px] text-zinc-500">
                                      {right?.new_line ?? ''}
                                    </span>
                                    <span className="w-5 shrink-0 select-none text-center text-emerald-400">
                                      {right?.kind === 'add' ? '+' : ''}
                                    </span>
                                    <pre className="min-w-0 flex-1 whitespace-pre-wrap break-all pr-2 text-zinc-200">
                                      {right ? right.content || ' ' : ''}
                                    </pre>
                                  </div>
                                </div>

                                {[...leftAnns, ...rightAnns].map((ann) => (
                                  <InlineAnnotationCard
                                    key={ann.id}
                                    annotation={ann}
                                    currentHead={currentHead}
                                    onUpdate={handleUpdateAnnotation}
                                    onDelete={handleDeleteAnnotation}
                                  />
                                ))}

                                {selection &&
                                  (selection.anchorKey === leftKey ||
                                    selection.anchorKey === rightKey) && (
                                    <InlineAnnotationComposer
                                      filePath={selection.filePath}
                                      side={selection.side}
                                      lineStart={selection.lineStart}
                                      lineEnd={selection.lineEnd}
                                      codeSnippet={selection.codeSnippet}
                                      currentHead={currentHead}
                                      submitting={savingAnnotation}
                                      onSubmit={handleCreateAnnotation}
                                      onCancel={() => setSelection(null)}
                                    />
                                  )}
                              </Fragment>
                            );
                          })}
                        </div>
                      )}
                    </div>
                  ))}
                </div>
              )}
            </div>
          )}
        </main>
      </div>

      <DispatchDrawer
        open={drawerOpen}
        worktreeId={effectiveWorktreeId}
        worktreeName={currentWorktreeItem?.worktree.name ?? effectiveWorktreeId}
        sessionId={currentWorktreeItem?.session?.id ?? null}
        currentHead={currentHead}
        annotations={annotations}
        onClose={() => setDrawerOpen(false)}
        onDispatch={handleDispatch}
        onFocusTerminal={onFocusTerminal}
      />
    </div>
  );
}
