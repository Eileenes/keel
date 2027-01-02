// Diff 审阅与时光机主视图（对标 Orca 纯中性炭黑 + 白底黑字主按钮，零多余视觉杂音）
import { Fragment, useCallback, useEffect, useMemo, useState } from 'react';
import {
  Camera,
  CheckCircle2,
  Clock3,
  Columns2,
  ExternalLink,
  GitCommitHorizontal,
  GitMerge,
  GitPullRequest,
  History,
  RefreshCw,
  RotateCcw,
  Rows3,
  Send,
  ShieldAlert,
  Terminal,
  Trash2,
  X,
  XCircle,
} from 'lucide-react';
import { keelBridge } from '../../lib/bridge';
import { formatRelativeTime, shortHash } from '../../lib/format';
import type {
  CheckpointRestoreResult,
  DiffSide,
  DispatchAnnotationsResponse,
  FeedCiResult,
  GitCommitResult,
  GitDiffFile,
  GitDiffLine,
  GitDiffResponse,
  GitLogCommit,
  GitMergeResult,
  PrChecksResult,
  PrCreateResult,
  ReviewAnnotation,
  ReviewListResponse,
  WorktreeCheckpoint,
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
      rows.push({ left: dels[k] ?? null, right: adds[k] ?? null });
    }
  }
  return rows;
}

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
      return { label: 'A', cls: 'text-emerald-400' };
    case 'deleted':
      return { label: 'D', cls: 'text-rose-400' };
    case 'renamed':
      return { label: 'R', cls: 'text-zinc-300' };
    default:
      return { label: 'M', cls: 'text-amber-400' };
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

  const [checkpoints, setCheckpoints] = useState<WorktreeCheckpoint[]>([]);
  const [selectedCheckpointId, setSelectedCheckpointId] = useState<string | null>(null);
  const [checkpointCompareMode, setCheckpointCompareMode] = useState<'vs_working' | 'vs_base'>(
    'vs_working',
  );
  const [checkpointDiffData, setCheckpointDiffData] = useState<GitDiffResponse | null>(null);
  const [loadingCheckpointDiff, setLoadingCheckpointDiff] = useState(false);
  const [checkpointLabelInputOpen, setCheckpointLabelInputOpen] = useState(false);
  const [checkpointLabelInput, setCheckpointLabelInput] = useState('');
  const [creatingCheckpoint, setCreatingCheckpoint] = useState(false);
  const [restoreConfirmTarget, setRestoreConfirmTarget] = useState<WorktreeCheckpoint | null>(
    null,
  );
  const [restoringCheckpoint, setRestoringCheckpoint] = useState(false);

  const [commitModalOpen, setCommitModalOpen] = useState(false);
  const [commitMessage, setCommitMessage] = useState('');
  const [commitStageAll, setCommitStageAll] = useState(true);
  const [committing, setCommitting] = useState(false);

  const [prModalOpen, setPrModalOpen] = useState(false);
  const [prTitle, setPrTitle] = useState('');
  const [prBody, setPrBody] = useState('');
  const [prDraft, setPrDraft] = useState(false);
  const [prPushFirst, setPrPushFirst] = useState(true);
  const [creatingPr, setCreatingPr] = useState(false);
  const [createdPr, setCreatedPr] = useState<PrCreateResult | null>(null);

  const [checkingCi, setCheckingCi] = useState(false);
  const [prChecks, setPrChecks] = useState<PrChecksResult | null>(null);
  const [ciPanelOpen, setCiPanelOpen] = useState(false);
  const [feedingCi, setFeedingCi] = useState(false);

  const [mergeModalOpen, setMergeModalOpen] = useState(false);
  const [mergeSquash, setMergeSquash] = useState(false);
  const [mergingToBase, setMergingToBase] = useState(false);

  const [logPanelOpen, setLogPanelOpen] = useState(false);
  const [loadingLog, setLoadingLog] = useState(false);
  const [commitsLog, setCommitsLog] = useState<GitLogCommit[]>([]);

  const loadCheckpoints = useCallback(async (wtId: string) => {
    if (!wtId) return;
    try {
      const resp = await keelBridge.call<{ checkpoints: WorktreeCheckpoint[] }>(
        'checkpoint.list',
        { worktree_id: wtId },
      );
      setCheckpoints(resp.checkpoints);
    } catch {
      // 忽略临时读取异常
    }
  }, []);

  const loadDiffAndReview = useCallback(async (wtId: string) => {
    if (!wtId) return;
    setLoading(true);
    try {
      const [diffResp, reviewResp, cpResp] = await Promise.all([
        keelBridge.call<GitDiffResponse>('git.diff', { worktree_id: wtId }),
        keelBridge.call<ReviewListResponse>('review.list', { worktree_id: wtId }),
        keelBridge
          .call<{ checkpoints: WorktreeCheckpoint[] }>('checkpoint.list', {
            worktree_id: wtId,
          })
          .catch(() => ({ checkpoints: [] as WorktreeCheckpoint[] })),
      ]);
      setDiffData(diffResp);
      setAnnotations(reviewResp.annotations);
      setCheckpoints(cpResp.checkpoints);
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
    setCommitModalOpen(false);
    setCommitMessage('');
    setPrModalOpen(false);
    setCreatedPr(null);
    setPrChecks(null);
    setCiPanelOpen(false);
    setMergeModalOpen(false);
    setLogPanelOpen(false);
    setCommitsLog([]);
    setSelectedCheckpointId(null);
    setCheckpointDiffData(null);
    setCheckpointLabelInputOpen(false);
    setCheckpointLabelInput('');
    setRestoreConfirmTarget(null);
    if (effectiveWorktreeId) {
      void loadDiffAndReview(effectiveWorktreeId);
    }
  }, [effectiveWorktreeId, loadDiffAndReview]);

  useEffect(() => {
    return keelBridge.subscribeEvent((method, params) => {
      if (method === 'event.git_changed') {
        const p = params as { worktree_id?: string } | undefined;
        if (p?.worktree_id === effectiveWorktreeId) {
          void loadDiffAndReview(effectiveWorktreeId);
        }
      } else if (method === 'event.checkpoint_created') {
        const p = params as
          | { checkpoint?: WorktreeCheckpoint; worktree_id?: string }
          | undefined;
        const cpWtId = p?.checkpoint?.worktree_id ?? p?.worktree_id;
        if (cpWtId === effectiveWorktreeId) {
          void loadCheckpoints(effectiveWorktreeId);
        }
      }
    });
  }, [effectiveWorktreeId, loadDiffAndReview, loadCheckpoints]);

  useEffect(() => {
    if (!selectedCheckpointId) {
      setCheckpointDiffData(null);
      return;
    }
    let cancelled = false;
    setLoadingCheckpointDiff(true);
    setSelection(null);
    void keelBridge
      .call<GitDiffResponse>('checkpoint.diff', {
        checkpoint_id: selectedCheckpointId,
        compare_to_working_tree: checkpointCompareMode === 'vs_working',
      })
      .then((resp) => {
        if (cancelled) return;
        setCheckpointDiffData(resp);
        setSelectedFilePath((prev) =>
          resp.files.some((f) => f.path === prev)
            ? prev
            : resp.files[0]?.path ?? '',
        );
      })
      .catch((err) => {
        if (cancelled) return;
        keelBridge.notifyToast({
          title: '加载快照 Diff 失败',
          detail: err instanceof Error ? err.message : String(err),
          tone: 'error',
        });
      })
      .finally(() => {
        if (!cancelled) setLoadingCheckpointDiff(false);
      });
    return () => {
      cancelled = true;
    };
  }, [selectedCheckpointId, checkpointCompareMode]);

  const selectedCheckpoint = useMemo(
    () => checkpoints.find((c) => c.id === selectedCheckpointId) ?? null,
    [checkpoints, selectedCheckpointId],
  );

  const activeDiffData = selectedCheckpoint ? checkpointDiffData : diffData;
  const currentFile = useMemo(
    () =>
      activeDiffData?.files.find((f) => f.path === selectedFilePath) ??
      activeDiffData?.files[0],
    [activeDiffData, selectedFilePath],
  );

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
      selectedCheckpoint
        ? []
        : annotations.filter((a) => a.file_path === (currentFile?.path ?? '')),
    [annotations, currentFile, selectedCheckpoint],
  );

  const openAnnotationCount = useMemo(
    () =>
      annotations.filter((a) => a.status === 'open' || a.status === 'outdated')
        .length,
    [annotations],
  );

  const handleSelectLine = (
    e: React.MouseEvent,
    side: DiffSide,
    lineNumber: number | null,
    anchorKey: string,
    lineContent: string,
  ) => {
    if (selectedCheckpoint || !currentFile || lineNumber === null) return;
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
      { annotation_id: annotationId, ...patch },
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
    const [reviewResp] = await Promise.all([
      keelBridge.call<ReviewListResponse>('review.list', {
        worktree_id: effectiveWorktreeId,
      }),
      loadCheckpoints(effectiveWorktreeId),
    ]);
    setAnnotations(reviewResp.annotations);
    keelBridge.notifyToast({
      title: `已派发 ${res.dispatched_count} 条批注给 Agent`,
      tone: 'success',
    });
    return res;
  };

  const handleCreateCheckpoint = async (e?: React.FormEvent) => {
    e?.preventDefault();
    if (!effectiveWorktreeId || creatingCheckpoint) return;
    setCreatingCheckpoint(true);
    try {
      const label = checkpointLabelInput.trim() || undefined;
      const resp = await keelBridge.call<{ checkpoint: WorktreeCheckpoint }>(
        'checkpoint.create',
        { worktree_id: effectiveWorktreeId, label },
      );
      setCheckpointLabelInput('');
      setCheckpointLabelInputOpen(false);
      await loadCheckpoints(effectiveWorktreeId);
      keelBridge.notifyToast({
        title: `已创建零污染快照 #${resp.checkpoint.seq}`,
        detail: resp.checkpoint.label,
        tone: 'success',
      });
    } catch (err) {
      keelBridge.notifyToast({
        title: '创建快照失败',
        detail: err instanceof Error ? err.message : String(err),
        tone: 'error',
      });
    } finally {
      setCreatingCheckpoint(false);
    }
  };

  const handleConfirmRestoreCheckpoint = async () => {
    if (!restoreConfirmTarget || restoringCheckpoint) return;
    setRestoringCheckpoint(true);
    try {
      const res = await keelBridge.call<CheckpointRestoreResult>(
        'checkpoint.restore',
        { checkpoint_id: restoreConfirmTarget.id },
      );
      setRestoreConfirmTarget(null);
      setSelectedCheckpointId(null);
      setCheckpointDiffData(null);
      await loadDiffAndReview(effectiveWorktreeId);
      keelBridge.notifyToast({
        title: `已回滚至快照 #${res.restored_checkpoint.seq}`,
        detail: res.backup_checkpoint
          ? `已自动生成备份 #${res.backup_checkpoint.seq}`
          : undefined,
        tone: 'success',
      });
    } catch (err) {
      keelBridge.notifyToast({
        title: '时光倒流回滚失败',
        detail: err instanceof Error ? err.message : String(err),
        tone: 'error',
      });
    } finally {
      setRestoringCheckpoint(false);
    }
  };

  const handleDeleteCheckpoint = async (cp: WorktreeCheckpoint) => {
    try {
      await keelBridge.call('checkpoint.delete', { checkpoint_id: cp.id });
      if (selectedCheckpointId === cp.id) {
        setSelectedCheckpointId(null);
        setCheckpointDiffData(null);
      }
      await loadCheckpoints(effectiveWorktreeId);
    } catch (err) {
      keelBridge.notifyToast({
        title: '删除快照失败',
        detail: err instanceof Error ? err.message : String(err),
        tone: 'error',
      });
    }
  };

  const handleSubmitCommit = async (e: React.FormEvent) => {
    e.preventDefault();
    const msg = commitMessage.trim();
    if (!effectiveWorktreeId || !msg) return;
    setCommitting(true);
    try {
      const res = await keelBridge.call<GitCommitResult>('git.commit', {
        worktree_id: effectiveWorktreeId,
        message: msg,
        stage_all: commitStageAll,
      });
      setCommitModalOpen(false);
      setCommitMessage('');
      await loadDiffAndReview(effectiveWorktreeId);
      keelBridge.notifyToast({
        title: '已提交 Commit',
        detail: `${shortHash(res.commit_hash)} · ${msg}`,
        tone: 'success',
      });
    } catch (err) {
      keelBridge.notifyToast({
        title: '提交 Commit 失败',
        detail: err instanceof Error ? err.message : String(err),
        tone: 'error',
      });
    } finally {
      setCommitting(false);
    }
  };

  const handleOpenPrModal = () => {
    const wtName = currentWorktreeItem?.worktree.name ?? '';
    setPrTitle((prev) => prev || (wtName ? `feat: ${wtName}` : ''));
    setPrModalOpen(true);
  };

  const handleSubmitCreatePr = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!effectiveWorktreeId) return;
    setCreatingPr(true);
    try {
      const res = await keelBridge.call<PrCreateResult>('git.create_pr', {
        worktree_id: effectiveWorktreeId,
        title: prTitle.trim() || undefined,
        body: prBody.trim() || undefined,
        draft: prDraft,
        push_first: prPushFirst,
      });
      setCreatedPr(res);
      setPrModalOpen(false);
      keelBridge.notifyToast({
        title: res.draft ? '已创建 Draft PR' : '已创建 GitHub PR',
        detail: res.pr_url,
        tone: 'success',
      });
    } catch (err) {
      keelBridge.notifyToast({
        title: '创建 PR 失败',
        detail: err instanceof Error ? err.message : String(err),
        tone: 'error',
      });
    } finally {
      setCreatingPr(false);
    }
  };

  const handleCheckPrCi = async (togglePanel = true) => {
    if (!effectiveWorktreeId) return;
    setCheckingCi(true);
    try {
      const res = await keelBridge.call<PrChecksResult>('git.pr_checks', {
        worktree_id: effectiveWorktreeId,
      });
      setPrChecks(res);
      if (togglePanel) {
        setCiPanelOpen((prev) => (prChecks === null ? true : !prev));
      } else {
        setCiPanelOpen(true);
      }
    } catch (err) {
      keelBridge.notifyToast({
        title: '查询 CI 检查失败',
        detail: err instanceof Error ? err.message : String(err),
        tone: 'error',
      });
    } finally {
      setCheckingCi(false);
    }
  };

  const handleFeedCiToAgent = async () => {
    if (!effectiveWorktreeId) return;
    setFeedingCi(true);
    try {
      const res = await keelBridge.call<FeedCiResult>('git.feed_ci_to_agent', {
        worktree_id: effectiveWorktreeId,
      });
      keelBridge.notifyToast({
        title: '已将 CI 失败日志回灌给 Agent',
        detail:
          res.failed_checks.length > 0
            ? res.failed_checks.join(', ')
            : res.session_id,
        tone: 'success',
      });
    } catch (err) {
      keelBridge.notifyToast({
        title: '回灌 CI 失败日志失败',
        detail: err instanceof Error ? err.message : String(err),
        tone: 'error',
      });
    } finally {
      setFeedingCi(false);
    }
  };

  const handleToggleCommitLog = async () => {
    const nextOpen = !logPanelOpen;
    setLogPanelOpen(nextOpen);
    if (!nextOpen || !effectiveWorktreeId) return;
    setLoadingLog(true);
    try {
      const res = await keelBridge.call<{ commits: GitLogCommit[] }>('git.log', {
        worktree_id: effectiveWorktreeId,
        limit: 15,
      });
      setCommitsLog(res.commits ?? []);
    } catch (err) {
      keelBridge.notifyToast({
        title: '读取分支提交历史失败',
        detail: err instanceof Error ? err.message : String(err),
        tone: 'error',
      });
    } finally {
      setLoadingLog(false);
    }
  };

  const handleConfirmMergeToBase = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!effectiveWorktreeId || mergingToBase) return;
    setMergingToBase(true);
    try {
      const res = await keelBridge.call<GitMergeResult>('git.merge_to_base', {
        worktree_id: effectiveWorktreeId,
        squash: mergeSquash,
      });
      setMergeModalOpen(false);
      await loadDiffAndReview(effectiveWorktreeId);
      keelBridge.notifyToast({
        title: `已合入基准分支 ${res.target_branch}`,
        detail: `提交 ${shortHash(res.commit_hash)}${mergeSquash ? ' (Squash)' : ''}`,
        tone: 'success',
      });
    } catch (err) {
      keelBridge.notifyToast({
        title: '合入基准分支失败',
        detail: err instanceof Error ? err.message : String(err),
        tone: 'error',
      });
    } finally {
      setMergingToBase(false);
    }
  };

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
      <div className="flex h-full items-center justify-center text-xs text-zinc-500">
        当前暂无活跃 Worktree 可供审阅
      </div>
    );
  }

  return (
    <div className="flex h-full flex-col overflow-hidden bg-[#0d0d0f]">
      {/* 极简 38px 视图顶栏 */}
      <div className="flex h-[38px] shrink-0 items-center justify-between gap-2 border-b border-white/[0.065] bg-[#121214] px-4">
        <div className="flex min-w-0 items-center gap-2.5">
          <select
            value={effectiveWorktreeId}
            onChange={(e) => onSelectWorktree(e.target.value)}
            className="keel-input h-7 max-w-[260px] truncate font-mono text-[11.5px]"
          >
            {activeWorktrees.map((item) => (
              <option
                key={item.worktree.id}
                value={item.worktree.id}
                className="bg-[#161619]"
              >
                {item.worktree.name}
              </option>
            ))}
          </select>

          <button
            type="button"
            onClick={() => void handleToggleCommitLog()}
            title="点击查看分支提交历史 (git.log)"
            className={`hidden rounded px-1.5 py-0.5 font-mono text-[11px] transition md:inline-flex ${
              logPanelOpen
                ? 'bg-white/[0.08] text-zinc-200'
                : 'text-zinc-500 hover:bg-white/[0.05] hover:text-zinc-200'
            }`}
          >
            {shortHash(currentHead)}
          </button>
        </div>

        <div className="flex shrink-0 items-center gap-1">
          <div className="keel-seg">
            <button
              type="button"
              onClick={() => setViewMode('unified')}
              className={`keel-seg-btn ${viewMode === 'unified' ? 'keel-seg-btn-active' : ''}`}
            >
              <Rows3 className="h-3 w-3" />
              统一
            </button>
            <button
              type="button"
              onClick={() => setViewMode('split')}
              className={`keel-seg-btn ${viewMode === 'split' ? 'keel-seg-btn-active' : ''}`}
            >
              <Columns2 className="h-3 w-3" />
              双栏
            </button>
          </div>

          <button
            type="button"
            onClick={() => setCommitModalOpen(true)}
            className="keel-btn-ghost h-7 text-[11.5px]"
          >
            <GitCommitHorizontal className="h-3.5 w-3.5" />
            Commit
          </button>

          <button
            type="button"
            onClick={() => setMergeModalOpen(true)}
            title={`本地合入基准分支 ${currentWorktreeItem?.worktree.base_ref ?? 'main'}`}
            className="keel-btn-ghost h-7 text-[11.5px]"
          >
            <GitMerge className="h-3.5 w-3.5" />
            合并
          </button>

          <button
            type="button"
            onClick={handleOpenPrModal}
            className="keel-btn-ghost h-7 text-[11.5px]"
          >
            <GitPullRequest className="h-3.5 w-3.5" />
            PR
          </button>

          {createdPr && (
            <a
              href={createdPr.pr_url}
              target="_blank"
              rel="noreferrer"
              className="keel-btn-ghost h-7 font-mono text-[11px] text-zinc-200"
            >
              <span>打开 PR</span>
              <ExternalLink className="h-3 w-3" />
            </a>
          )}

          <button
            type="button"
            onClick={() => void handleCheckPrCi(true)}
            disabled={checkingCi}
            className="keel-btn-ghost h-7 text-[11.5px]"
          >
            <RefreshCw className={`h-3 w-3 ${checkingCi ? 'animate-spin' : ''}`} />
            <span>CI</span>
            {prChecks && (
              <span className="font-mono text-[10.5px]">
                {prChecks.passed_count}/{prChecks.checks.length}
              </span>
            )}
          </button>

          {prChecks && prChecks.failed_count > 0 && (
            <button
              type="button"
              onClick={() => void handleFeedCiToAgent()}
              disabled={feedingCi}
              className="keel-btn-danger h-7 text-[11.5px]"
            >
              <ShieldAlert className="h-3.5 w-3.5" />
              {feedingCi ? '回灌中...' : '回灌失败 CI'}
            </button>
          )}

          <button
            type="button"
            onClick={() =>
              onFocusTerminal(
                effectiveWorktreeId,
                currentWorktreeItem?.session?.id ?? null,
              )
            }
            title="聚焦终端"
            className="keel-btn-ghost h-7 w-7 p-0"
          >
            <Terminal className="h-3.5 w-3.5" />
          </button>

          <button
            type="button"
            onClick={() => void loadDiffAndReview(effectiveWorktreeId)}
            disabled={loading}
            title="刷新 Diff"
            className="keel-btn-ghost h-7 w-7 p-0"
          >
            <RefreshCw className={`h-3.5 w-3.5 ${loading ? 'animate-spin' : ''}`} />
          </button>

          {/* 唯一高对比纯白底黑字主按钮 */}
          <button
            type="button"
            onClick={() => setDrawerOpen(true)}
            className="keel-btn-primary ml-1 h-7 px-2.5 text-[11.5px]"
          >
            <Send className="h-3 w-3" />
            <span>
              打回 Agent{openAnnotationCount > 0 ? ` (${openAnnotationCount})` : ''}
            </span>
          </button>
        </div>
      </div>

      {/* 可展开的分支提交历史面板 */}
      {logPanelOpen && (
        <div className="border-b border-white/[0.065] bg-[#101013] px-4 py-2.5">
          <div className="flex items-center justify-between text-xs">
            <span className="font-medium text-zinc-200">
              分支提交历史（{currentWorktreeItem?.worktree.branch}）
            </span>
            <button
              type="button"
              onClick={() => setLogPanelOpen(false)}
              className="keel-btn-ghost h-6 w-6 p-0"
            >
              <X className="h-3.5 w-3.5" />
            </button>
          </div>
          {loadingLog ? (
            <div className="mt-2 text-[11px] text-zinc-500">正在加载提交记录...</div>
          ) : commitsLog.length === 0 ? (
            <div className="mt-2 text-[11px] text-zinc-500">暂无提交记录</div>
          ) : (
            <div className="mt-2 max-h-40 divide-y divide-white/[0.05] overflow-y-auto rounded-md border border-white/[0.06] bg-[#0d0d0f]">
              {commitsLog.map((c) => (
                <div
                  key={c.hash}
                  className="flex items-center justify-between gap-3 px-3 py-1.5 text-[11.5px]"
                >
                  <div className="flex min-w-0 items-center gap-2.5">
                    <span className="shrink-0 font-mono text-[11px] text-zinc-400">
                      {c.short_hash}
                    </span>
                    <span className="truncate text-zinc-200">{c.message}</span>
                  </div>
                  <span className="shrink-0 font-mono text-[10.5px] text-zinc-500">
                    {c.author} · {formatRelativeTime(c.timestamp * 1000)}
                  </span>
                </div>
              ))}
            </div>
          )}
        </div>
      )}

      {/* 可展开的 CI 检查条 */}
      {ciPanelOpen && prChecks && (
        <div className="border-b border-white/[0.065] bg-[#101013] px-4 py-2.5">
          <div className="flex items-center justify-between gap-2 text-xs">
            <span className="font-medium text-zinc-200">{prChecks.summary}</span>
            <button
              type="button"
              onClick={() => setCiPanelOpen(false)}
              className="keel-btn-ghost h-6 w-6 p-0"
            >
              <X className="h-3.5 w-3.5" />
            </button>
          </div>
          {prChecks.checks.length > 0 && (
            <div className="mt-2 grid grid-cols-1 gap-1.5 sm:grid-cols-3">
              {prChecks.checks.map((item, idx) => {
                const isFail =
                  item.bucket.toLowerCase() === 'fail' ||
                  item.state.toUpperCase().includes('FAIL');
                const isPass =
                  !isFail &&
                  (item.bucket.toLowerCase() === 'pass' ||
                    item.state.toUpperCase() === 'SUCCESS');
                return (
                  <div
                    key={`${item.name}-${idx}`}
                    className="keel-surface flex items-center gap-2 px-2.5 py-1.5 text-xs"
                  >
                    {isFail ? (
                      <XCircle className="h-3.5 w-3.5 shrink-0 text-rose-400" />
                    ) : isPass ? (
                      <CheckCircle2 className="h-3.5 w-3.5 shrink-0 text-emerald-400" />
                    ) : (
                      <Clock3 className="h-3.5 w-3.5 shrink-0 text-amber-400" />
                    )}
                    <span className="truncate font-mono text-[11px] text-zinc-200">
                      {item.name}
                    </span>
                  </div>
                );
              })}
            </div>
          )}
        </div>
      )}

      {/* 极简时光机快照条 */}
      <section className="flex h-8 shrink-0 items-center justify-between gap-2 border-b border-white/[0.06] bg-[#0f0f12] px-4">
        <div className="flex min-w-0 flex-1 items-center gap-1 overflow-x-auto text-[11.5px]">
          <History className="mr-1 h-3.5 w-3.5 shrink-0 text-zinc-500" />

          <button
            type="button"
            onClick={() => setSelectedCheckpointId(null)}
            className={`shrink-0 rounded-md px-2 py-0.5 transition ${
              selectedCheckpointId === null
                ? 'bg-white/[0.1] font-medium text-zinc-100'
                : 'text-zinc-500 hover:bg-white/[0.05] hover:text-zinc-200'
            }`}
          >
            当前工作区
          </button>

          {checkpoints.map((cp) => {
            const isSelected = selectedCheckpointId === cp.id;
            return (
              <div
                key={cp.id}
                className={`group inline-flex shrink-0 items-center rounded-md pr-0.5 transition ${
                  isSelected
                    ? 'bg-white/[0.1] text-zinc-100'
                    : 'text-zinc-500 hover:bg-white/[0.05] hover:text-zinc-200'
                }`}
              >
                <button
                  type="button"
                  onClick={() =>
                    setSelectedCheckpointId((prev) => (prev === cp.id ? null : cp.id))
                  }
                  title={`${cp.snapshot_ref} · ${formatRelativeTime(cp.created_at)}`}
                  className="inline-flex items-center gap-1.5 px-2 py-0.5 text-left"
                >
                  <span className="font-mono text-[11px] opacity-75">#{cp.seq}</span>
                  <span className="max-w-[160px] truncate">{cp.label}</span>
                </button>
                <button
                  type="button"
                  onClick={() => void handleDeleteCheckpoint(cp)}
                  title={`删除快照 #${cp.seq}`}
                  className="rounded p-0.5 text-zinc-600 opacity-0 transition hover:text-rose-300 group-hover:opacity-100"
                >
                  <Trash2 className="h-2.5 w-2.5" />
                </button>
              </div>
            );
          })}
        </div>

        <div className="flex shrink-0 items-center gap-1.5">
          {selectedCheckpoint && (
            <>
              <div className="keel-seg">
                <button
                  type="button"
                  onClick={() => setCheckpointCompareMode('vs_working')}
                  className={`keel-seg-btn h-[20px] px-2 text-[10.5px] ${
                    checkpointCompareMode === 'vs_working' ? 'keel-seg-btn-active' : ''
                  }`}
                >
                  vs 工作区
                </button>
                <button
                  type="button"
                  onClick={() => setCheckpointCompareMode('vs_base')}
                  className={`keel-seg-btn h-[20px] px-2 text-[10.5px] ${
                    checkpointCompareMode === 'vs_base' ? 'keel-seg-btn-active' : ''
                  }`}
                >
                  vs 基线
                </button>
              </div>
              <button
                type="button"
                onClick={() => setRestoreConfirmTarget(selectedCheckpoint)}
                disabled={restoringCheckpoint}
                className="keel-btn-secondary h-[22px] px-2 text-[11px]"
              >
                <RotateCcw className="h-3 w-3" />
                回滚 #{selectedCheckpoint.seq}
              </button>
            </>
          )}

          {checkpointLabelInputOpen ? (
            <form
              onSubmit={(e) => void handleCreateCheckpoint(e)}
              className="flex items-center gap-1"
            >
              <input
                type="text"
                autoFocus
                value={checkpointLabelInput}
                onChange={(e) => setCheckpointLabelInput(e.target.value)}
                placeholder="快照标签..."
                className="keel-input h-[22px] w-36 text-[11px]"
              />
              <button
                type="submit"
                disabled={creatingCheckpoint}
                className="keel-btn-primary h-[22px] px-2 text-[11px]"
              >
                保存
              </button>
              <button
                type="button"
                onClick={() => {
                  setCheckpointLabelInputOpen(false);
                  setCheckpointLabelInput('');
                }}
                className="keel-btn-ghost h-6 w-6 p-0"
              >
                <X className="h-3 w-3" />
              </button>
            </form>
          ) : (
            <button
              type="button"
              onClick={() => setCheckpointLabelInputOpen(true)}
              className="keel-btn-ghost h-[22px] px-2 text-[11px]"
            >
              <Camera className="h-3 w-3" />
              打快照
            </button>
          )}
        </div>
      </section>

      {/* 主区域：左侧纯净变更文件树 + 右侧代码 Diff 画布 */}
      <div className="flex min-h-0 flex-1 overflow-hidden">
        <aside className="flex w-[224px] shrink-0 flex-col border-r border-white/[0.065] bg-[#121214]">
          <div className="flex items-center justify-between border-b border-white/[0.055] px-3 py-2 text-[11px] text-zinc-500">
            <span>
              {selectedCheckpoint
                ? `快照 #${selectedCheckpoint.seq}`
                : `变更文件 (${activeDiffData?.files.length ?? 0})`}
            </span>
          </div>

          <div className="flex-1 space-y-0.5 overflow-y-auto p-1.5">
            {(activeDiffData?.files ?? []).map((file) => {
              const badge = getFileStatusBadge(file.status);
              const isSelected = file.path === currentFile?.path;
              const annCount = selectedCheckpoint
                ? 0
                : fileAnnotationCount.get(file.path) ?? 0;
              const lastSlash = file.path.lastIndexOf('/');
              const dirPart = lastSlash > 0 ? file.path.slice(0, lastSlash) : '';
              const fileName = lastSlash >= 0 ? file.path.slice(lastSlash + 1) : file.path;

              return (
                <button
                  key={file.path}
                  type="button"
                  onClick={() => {
                    setSelectedFilePath(file.path);
                    setSelection(null);
                  }}
                  className={`flex w-full items-start gap-2 rounded-md px-2 py-1.5 text-left transition ${
                    isSelected
                      ? 'bg-white/[0.085] text-white'
                      : 'text-zinc-400 hover:bg-white/[0.04] hover:text-zinc-200'
                  }`}
                >
                  <span className={`mt-0.5 shrink-0 font-mono text-[10.5px] font-bold ${badge.cls}`}>
                    {badge.label}
                  </span>
                  <div className="min-w-0 flex-1">
                    <div className="flex items-center justify-between gap-1.5">
                      <span className="truncate font-mono text-[11.5px] font-medium">
                        {fileName}
                      </span>
                      {annCount > 0 && (
                        <span
                          className="h-1.5 w-1.5 shrink-0 rounded-full bg-rose-400"
                          title={`${annCount} 条批注`}
                        />
                      )}
                    </div>
                    <div className="mt-0.5 flex items-center justify-between gap-1 font-mono text-[10px]">
                      <span className="truncate text-zinc-600">{dirPart || './'}</span>
                      <span className="shrink-0 space-x-1">
                        <span className="text-emerald-400/85">+{file.additions}</span>
                        <span className="text-rose-400/85">-{file.deletions}</span>
                      </span>
                    </div>
                  </div>
                </button>
              );
            })}
          </div>
        </aside>

        {/* 右侧代码 Diff 画布 */}
        <main className="min-w-0 flex-1 overflow-auto bg-[#0d0d0f]">
          {!currentFile ? (
            <div className="flex h-full items-center justify-center text-xs text-zinc-500">
              {selectedCheckpoint
                ? loadingCheckpointDiff
                  ? '正在对比轮次快照差异...'
                  : '该快照与目标基线无文件差异'
                : '当前分支没有文件变更'}
            </div>
          ) : (
            <div className="pb-16">
              <div className="sticky top-0 z-10 flex items-center justify-between border-b border-white/[0.06] bg-[#121214]/95 px-4 py-2 backdrop-blur">
                <span className="font-mono text-[12px] text-zinc-200">
                  {currentFile.path}
                </span>
                <div className="flex items-center gap-3 font-mono text-[11px]">
                  <span className="text-emerald-400">+{currentFile.additions}</span>
                  <span className="text-rose-400">-{currentFile.deletions}</span>
                  <span className="hidden font-sans text-zinc-600 sm:inline">
                    {selectedCheckpoint
                      ? `历史快照只读预览 (#${selectedCheckpoint.seq})`
                      : '点击行号可添加批注'}
                  </span>
                </div>
              </div>

              {currentFile.is_binary ? (
                <div className="p-8 text-center text-xs text-zinc-500">
                  二进制文件变更
                </div>
              ) : (
                <div>
                  {currentFile.hunks.map((hunk, hunkIdx) => (
                    <div key={`${hunk.header}-${hunkIdx}`}>
                      <div className="border-y border-white/[0.05] bg-[#141417] px-4 py-1 font-mono text-[11px] text-zinc-400">
                        {hunk.header}
                      </div>

                      {viewMode === 'unified' ? (
                        <div className="font-mono text-[12px] leading-[22px]">
                          {hunk.lines.map((line, lineIdx) => {
                            const side: DiffSide = line.kind === 'del' ? 'old' : 'new';
                            const targetLineNo =
                              side === 'old' ? line.old_line : line.new_line;
                            const anchorKey = `u-${hunkIdx}-${lineIdx}`;
                            const selected = isLineSelected(side, targetLineNo);
                            const anchored = getAnnotationsAnchoredAt(side, targetLineNo);

                            const rowBg = selected
                              ? 'bg-white/[0.09]'
                              : line.kind === 'add'
                                ? 'bg-emerald-500/[0.075] hover:bg-emerald-500/[0.12]'
                                : line.kind === 'del'
                                  ? 'bg-rose-500/[0.08] hover:bg-rose-500/[0.13]'
                                  : 'hover:bg-white/[0.025]';

                            const prefix =
                              line.kind === 'add' ? '+' : line.kind === 'del' ? '-' : ' ';
                            const prefixColor =
                              line.kind === 'add'
                                ? 'text-emerald-400'
                                : line.kind === 'del'
                                  ? 'text-rose-400'
                                  : 'text-zinc-700';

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
                                      ? 'border-zinc-200'
                                      : anchored.length > 0
                                        ? 'border-rose-400/75'
                                        : 'border-transparent'
                                  } ${rowBg}`}
                                >
                                  <span className="w-11 shrink-0 select-none border-r border-white/[0.045] px-2 text-right text-[11px] text-zinc-600">
                                    {line.old_line ?? ''}
                                  </span>
                                  <span className="w-11 shrink-0 select-none border-r border-white/[0.045] px-2 text-right text-[11px] text-zinc-500">
                                    {line.new_line ?? ''}
                                  </span>
                                  <span className={`w-6 shrink-0 select-none text-center ${prefixColor}`}>
                                    {prefix}
                                  </span>
                                  <pre className="min-w-0 flex-1 whitespace-pre-wrap break-all pr-4 text-zinc-200">
                                    {line.content || ' '}
                                  </pre>
                                </div>

                                {anchored.map((ann) => (
                                  <InlineAnnotationCard
                                    key={ann.id}
                                    annotation={ann}
                                    currentHead={currentHead}
                                    onUpdate={handleUpdateAnnotation}
                                    onDelete={handleDeleteAnnotation}
                                  />
                                ))}

                                {selection && selection.anchorKey === anchorKey && (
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
                        <div className="font-mono text-[12px] leading-[22px]">
                          {buildSplitRows(hunk.lines).map((pair, rowIdx) => {
                            const left = pair.left;
                            const right = pair.right;
                            const leftKey = `sl-${hunkIdx}-${rowIdx}`;
                            const rightKey = `sr-${hunkIdx}-${rowIdx}`;
                            const leftSelected = isLineSelected('old', left?.old_line ?? null);
                            const rightSelected = isLineSelected('new', right?.new_line ?? null);
                            const leftAnns =
                              left && left.kind === 'del'
                                ? getAnnotationsAnchoredAt('old', left.old_line)
                                : [];
                            const rightAnns = right
                              ? getAnnotationsAnchoredAt('new', right.new_line)
                              : [];

                            return (
                              <Fragment key={`split-${hunkIdx}-${rowIdx}`}>
                                <div className="grid grid-cols-2 divide-x divide-white/[0.06]">
                                  <div
                                    onClick={(e) =>
                                      left &&
                                      handleSelectLine(e, 'old', left.old_line, leftKey, left.content)
                                    }
                                    className={`flex min-w-0 cursor-pointer ${
                                      leftSelected
                                        ? 'bg-white/[0.09]'
                                        : left?.kind === 'del'
                                          ? 'bg-rose-500/[0.08]'
                                          : left
                                            ? 'hover:bg-white/[0.025]'
                                            : 'bg-[#101013]'
                                    }`}
                                  >
                                    <span className="w-10 shrink-0 select-none border-r border-white/[0.045] px-1.5 text-right text-[11px] text-zinc-600">
                                      {left?.old_line ?? ''}
                                    </span>
                                    <span className="w-5 shrink-0 select-none text-center text-rose-400">
                                      {left?.kind === 'del' ? '-' : ''}
                                    </span>
                                    <pre className="min-w-0 flex-1 whitespace-pre-wrap break-all pr-2 text-zinc-300">
                                      {left ? left.content || ' ' : ''}
                                    </pre>
                                  </div>

                                  <div
                                    onClick={(e) =>
                                      right &&
                                      handleSelectLine(e, 'new', right.new_line, rightKey, right.content)
                                    }
                                    className={`flex min-w-0 cursor-pointer ${
                                      rightSelected
                                        ? 'bg-white/[0.09]'
                                        : right?.kind === 'add'
                                          ? 'bg-emerald-500/[0.075]'
                                          : right
                                            ? 'hover:bg-white/[0.025]'
                                            : 'bg-[#101013]'
                                    }`}
                                  >
                                    <span className="w-10 shrink-0 select-none border-r border-white/[0.045] px-1.5 text-right text-[11px] text-zinc-500">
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

      {/* Commit 弹窗 */}
      {commitModalOpen && (
        <div
          className="fixed inset-0 z-50 flex items-center justify-center bg-black/65 p-4 backdrop-blur-[2px]"
          onClick={() => setCommitModalOpen(false)}
        >
          <form
            onSubmit={(e) => void handleSubmitCommit(e)}
            onClick={(e) => e.stopPropagation()}
            className="w-full max-w-md rounded-xl border border-white/[0.1] bg-[#161619] p-5 shadow-2xl"
          >
            <div className="flex items-center justify-between">
              <span className="text-sm font-semibold text-zinc-100">
                提交 Commit（{currentWorktreeItem?.worktree.branch}）
              </span>
              <button
                type="button"
                onClick={() => setCommitModalOpen(false)}
                className="keel-btn-ghost h-7 w-7 p-0"
              >
                <X className="h-4 w-4" />
              </button>
            </div>
            <div className="mt-4 space-y-3">
              <input
                type="text"
                autoFocus
                required
                value={commitMessage}
                onChange={(e) => setCommitMessage(e.target.value)}
                placeholder="输入 Commit Message..."
                className="keel-input w-full"
              />
              <label className="flex items-center gap-2 text-xs text-zinc-400">
                <input
                  type="checkbox"
                  checked={commitStageAll}
                  onChange={(e) => setCommitStageAll(e.target.checked)}
                  className="accent-zinc-200"
                />
                暂存所有未跟踪与工作区改动（git add -A）
              </label>
            </div>
            <div className="mt-5 flex justify-end gap-2">
              <button
                type="button"
                onClick={() => setCommitModalOpen(false)}
                className="keel-btn-secondary"
              >
                取消
              </button>
              <button
                type="submit"
                disabled={committing || !commitMessage.trim()}
                className="keel-btn-primary"
              >
                {committing ? '提交中...' : '确认提交'}
              </button>
            </div>
          </form>
        </div>
      )}

      {/* PR 弹窗 */}
      {prModalOpen && (
        <div
          className="fixed inset-0 z-50 flex items-center justify-center bg-black/65 p-4 backdrop-blur-[2px]"
          onClick={() => setPrModalOpen(false)}
        >
          <form
            onSubmit={(e) => void handleSubmitCreatePr(e)}
            onClick={(e) => e.stopPropagation()}
            className="w-full max-w-lg rounded-xl border border-white/[0.1] bg-[#161619] p-5 shadow-2xl"
          >
            <div className="flex items-center justify-between">
              <span className="text-sm font-semibold text-zinc-100">
                创建 GitHub Pull Request
              </span>
              <button
                type="button"
                onClick={() => setPrModalOpen(false)}
                className="keel-btn-ghost h-7 w-7 p-0"
              >
                <X className="h-4 w-4" />
              </button>
            </div>
            <p className="mt-1 font-mono text-[11px] text-zinc-500">
              {currentWorktreeItem?.worktree.branch} → {currentWorktreeItem?.worktree.base_ref}
            </p>
            <div className="mt-4 space-y-3">
              <input
                type="text"
                autoFocus
                value={prTitle}
                onChange={(e) => setPrTitle(e.target.value)}
                placeholder="PR 标题（留空取最近一次提交）"
                className="keel-input w-full"
              />
              <textarea
                rows={4}
                value={prBody}
                onChange={(e) => setPrBody(e.target.value)}
                placeholder="PR 说明（可选）"
                className="keel-textarea w-full"
              />
              <div className="flex flex-col gap-2 text-xs text-zinc-400">
                <label className="flex items-center gap-2">
                  <input
                    type="checkbox"
                    checked={prDraft}
                    onChange={(e) => setPrDraft(e.target.checked)}
                    className="accent-zinc-200"
                  />
                  以 Draft 草稿 PR 创建
                </label>
                <label className="flex items-center gap-2">
                  <input
                    type="checkbox"
                    checked={prPushFirst}
                    onChange={(e) => setPrPushFirst(e.target.checked)}
                    className="accent-zinc-200"
                  />
                  先安全推送分支（--force-with-lease）
                </label>
              </div>
            </div>
            <div className="mt-5 flex justify-end gap-2">
              <button
                type="button"
                onClick={() => setPrModalOpen(false)}
                className="keel-btn-secondary"
              >
                取消
              </button>
              <button type="submit" disabled={creatingPr} className="keel-btn-primary">
                {creatingPr ? '创建中...' : '创建 PR'}
              </button>
            </div>
          </form>
        </div>
      )}

      {/* 本地一键合入基准分支弹窗 */}
      {mergeModalOpen && (
        <div
          className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-4 backdrop-blur-[2px]"
          onClick={() => setMergeModalOpen(false)}
        >
          <form
            onSubmit={(e) => void handleConfirmMergeToBase(e)}
            onClick={(e) => e.stopPropagation()}
            className="w-full max-w-md rounded-xl border border-white/[0.1] bg-[#161619] p-5 shadow-2xl"
          >
            <div className="flex items-center justify-between">
              <span className="text-sm font-semibold text-zinc-100">
                本地合入基准分支
              </span>
              <button
                type="button"
                onClick={() => setMergeModalOpen(false)}
                className="keel-btn-ghost h-7 w-7 p-0"
              >
                <X className="h-4 w-4" />
              </button>
            </div>
            <p className="mt-2 font-mono text-[11.5px] text-zinc-400">
              {currentWorktreeItem?.worktree.branch} →{' '}
              {currentWorktreeItem?.worktree.base_ref ?? 'main'}
            </p>
            <p className="mt-2 text-xs leading-relaxed text-zinc-500">
              将当前 Worktree 分支直接安全合入本地基准分支，无需先推远端或走 GitHub PR。
            </p>
            <label className="mt-4 flex cursor-pointer items-center gap-2 text-xs text-zinc-300">
              <input
                type="checkbox"
                checked={mergeSquash}
                onChange={(e) => setMergeSquash(e.target.checked)}
                className="accent-zinc-200"
              />
              压缩为单条提交合并（git merge --squash）
            </label>
            <div className="mt-5 flex justify-end gap-2">
              <button
                type="button"
                onClick={() => setMergeModalOpen(false)}
                className="keel-btn-secondary"
              >
                取消
              </button>
              <button
                type="submit"
                disabled={mergingToBase}
                className="keel-btn-primary"
              >
                {mergingToBase ? '正在合并...' : '确认合并'}
              </button>
            </div>
          </form>
        </div>
      )}

      {/* 时光倒流确认弹窗 */}
      {restoreConfirmTarget && (
        <div
          className="fixed inset-0 z-50 flex items-center justify-center bg-black/65 p-4 backdrop-blur-[2px]"
          onClick={() => setRestoreConfirmTarget(null)}
        >
          <div
            onClick={(e) => e.stopPropagation()}
            className="w-full max-w-md rounded-xl border border-white/[0.1] bg-[#161619] p-5 shadow-2xl"
          >
            <div className="flex items-center justify-between">
              <span className="text-sm font-semibold text-zinc-100">
                确认回滚到快照 #{restoreConfirmTarget.seq}
              </span>
              <button
                type="button"
                onClick={() => setRestoreConfirmTarget(null)}
                className="keel-btn-ghost h-7 w-7 p-0"
              >
                <X className="h-4 w-4" />
              </button>
            </div>
            <div className="mt-3 rounded-md border border-white/[0.07] bg-[#0e0e11] px-3 py-2 text-xs text-zinc-200">
              #{restoreConfirmTarget.seq} · {restoreConfirmTarget.label}
            </div>
            <p className="mt-3 text-xs leading-relaxed text-zinc-400">
              回滚前会自动生成一份「回滚前备份」快照支持双向恢复，不会改动 git log 或误删 .gitignore 目录。
            </p>
            <div className="mt-5 flex justify-end gap-2">
              <button
                type="button"
                onClick={() => setRestoreConfirmTarget(null)}
                className="keel-btn-secondary"
              >
                取消
              </button>
              <button
                type="button"
                onClick={() => void handleConfirmRestoreCheckpoint()}
                disabled={restoringCheckpoint}
                className="keel-btn-primary"
              >
                {restoringCheckpoint ? '正在回滚...' : '确认回滚'}
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
