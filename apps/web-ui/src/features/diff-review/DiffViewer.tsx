// 红笔 Diff 审阅主视图：左侧文件树 + 右侧统一/双栏 Diff + 行内批注 + 打回修复抽屉
import { Fragment, useCallback, useEffect, useMemo, useState } from 'react';
import {
  AlertTriangle,
  Camera,
  CheckCircle2,
  ChevronDown,
  ChevronRight,
  Clock3,
  Columns2,
  ExternalLink,
  FileCode2,
  GitBranch,
  GitCommitHorizontal,
  GitPullRequest,
  History,
  MessageSquare,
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
  CheckpointTrigger,
  DiffSide,
  DispatchAnnotationsResponse,
  FeedCiResult,
  GitCommitResult,
  GitDiffFile,
  GitDiffLine,
  GitDiffResponse,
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

function getCheckpointTriggerMeta(trigger: CheckpointTrigger): {
  label: string;
  cls: string;
} {
  switch (trigger) {
    case 'manual':
      return {
        label: '手动',
        cls: 'border-emerald-500/35 bg-emerald-500/12 text-emerald-300',
      };
    case 'before_dispatch':
      return {
        label: '派发批注前',
        cls: 'border-rose-500/35 bg-rose-500/12 text-rose-300',
      };
    case 'before_queue_dispatch':
      return {
        label: '排队派发前',
        cls: 'border-teal-500/35 bg-teal-500/12 text-teal-300',
      };
    case 'agent_done':
      return {
        label: '轮次完成',
        cls: 'border-sky-500/35 bg-sky-500/12 text-sky-300',
      };
    case 'before_sync':
      return {
        label: '同步基准前',
        cls: 'border-indigo-500/35 bg-indigo-500/12 text-indigo-300',
      };
    case 'before_restore':
      return {
        label: '回滚前备份',
        cls: 'border-amber-500/40 bg-amber-500/15 text-amber-200',
      };
  }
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

  // 轮次快照（时光机）状态
  const [checkpoints, setCheckpoints] = useState<WorktreeCheckpoint[]>([]);
  const [timelineExpanded, setTimelineExpanded] = useState(true);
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

  // 交付与 CI 闭环状态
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

  const loadCheckpoints = useCallback(async (wtId: string) => {
    if (!wtId) return;
    try {
      const resp = await keelBridge.call<{ checkpoints: WorktreeCheckpoint[] }>(
        'checkpoint.list',
        { worktree_id: wtId },
      );
      setCheckpoints(resp.checkpoints);
    } catch {
      // 静默忽略旧版不支持或临时读取失败，避免干扰主审阅流程
    }
  }, []);

  const loadDiffAndReview = useCallback(
    async (wtId: string) => {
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
    },
    [],
  );

  useEffect(() => {
    setCommitModalOpen(false);
    setCommitMessage('');
    setPrModalOpen(false);
    setCreatedPr(null);
    setPrChecks(null);
    setCiPanelOpen(false);
    setSelectedCheckpointId(null);
    setCheckpointDiffData(null);
    setCheckpointLabelInputOpen(false);
    setCheckpointLabelInput('');
    setRestoreConfirmTarget(null);
    if (effectiveWorktreeId) {
      void loadDiffAndReview(effectiveWorktreeId);
    }
  }, [effectiveWorktreeId, loadDiffAndReview]);

  // 订阅 git_changed 与 checkpoint_created 事件以实时刷新 Diff 与快照时间线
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

  // 选中特定轮次快照时加载该快照 Diff（支持 vs 当前工作区 或 vs 基准提交）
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
        if (!cancelled) {
          setLoadingCheckpointDiff(false);
        }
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

  const driftedCount = useMemo(
    () =>
      annotations.filter(
        (a) => currentHead && a.commit_hash && a.commit_hash !== currentHead,
      ).length,
    [annotations, currentHead],
  );

  /** 点击行号触发单行选中或 Shift+点击区间选中（预览历史快照时为只读模式） */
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
    // 刷新批注状态为 dispatched 与自动打的 BeforeDispatch 快照
    const [reviewResp] = await Promise.all([
      keelBridge.call<ReviewListResponse>('review.list', {
        worktree_id: effectiveWorktreeId,
      }),
      loadCheckpoints(effectiveWorktreeId),
    ]);
    setAnnotations(reviewResp.annotations);
    keelBridge.notifyToast({
      title: `已派发 ${res.dispatched_count} 条红笔批注给 Agent`,
      tone: 'success',
    });
    return res;
  };

  /** 手动创建零污染轮次快照 */
  const handleCreateCheckpoint = async (e?: React.FormEvent) => {
    e?.preventDefault();
    if (!effectiveWorktreeId || creatingCheckpoint) return;
    setCreatingCheckpoint(true);
    try {
      const label = checkpointLabelInput.trim() || undefined;
      const resp = await keelBridge.call<{ checkpoint: WorktreeCheckpoint }>(
        'checkpoint.create',
        {
          worktree_id: effectiveWorktreeId,
          label,
        },
      );
      setCheckpointLabelInput('');
      setCheckpointLabelInputOpen(false);
      await loadCheckpoints(effectiveWorktreeId);
      keelBridge.notifyToast({
        title: `已创建零污染快照 #${resp.checkpoint.seq}`,
        detail: `${resp.checkpoint.label} · ${resp.checkpoint.files_changed} 个改动文件`,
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

  /** 确认执行时光倒流回滚（自动生成回滚前备份快照并刷新 Diff 与时间线） */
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
        title: `已时光倒流回滚至 #${res.restored_checkpoint.seq}（${res.restored_checkpoint.label}）`,
        detail: res.backup_checkpoint
          ? `已自动备份 #${res.backup_checkpoint.seq} · 恢复 ${res.restored_files} 个文件，清理 ${res.removed_files} 个多余文件`
          : `恢复 ${res.restored_files} 个文件，清理 ${res.removed_files} 个多余文件`,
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

  /** 删除指定轮次快照 */
  const handleDeleteCheckpoint = async (cp: WorktreeCheckpoint) => {
    try {
      await keelBridge.call('checkpoint.delete', { checkpoint_id: cp.id });
      if (selectedCheckpointId === cp.id) {
        setSelectedCheckpointId(null);
        setCheckpointDiffData(null);
      }
      await loadCheckpoints(effectiveWorktreeId);
      keelBridge.notifyToast({
        title: `已删除快照 #${cp.seq}`,
        detail: cp.label,
        tone: 'info',
      });
    } catch (err) {
      keelBridge.notifyToast({
        title: '删除快照失败',
        detail: err instanceof Error ? err.message : String(err),
        tone: 'error',
      });
    }
  };

  /** 提交当前 Worktree 更改 */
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
        detail: `HEAD ${shortHash(res.commit_hash)} · ${msg}`,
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

  /** 打开创建 PR 弹窗并预填标题 */
  const handleOpenPrModal = () => {
    const wtName = currentWorktreeItem?.worktree.name ?? '';
    setPrTitle((prev) => prev || (wtName ? `feat: ${wtName}` : ''));
    setPrModalOpen(true);
  };

  /** 一键安全推送并创建 GitHub PR */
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
        title: res.draft ? '已创建 GitHub Draft PR' : '已创建 GitHub PR',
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

  /** 查询当前分支 PR 的 CI 检查状态 */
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

  /** 一键将 CI 失败日志回灌给当前 Agent 修复 */
  const handleFeedCiToAgent = async () => {
    if (!effectiveWorktreeId) return;
    setFeedingCi(true);
    try {
      const res = await keelBridge.call<FeedCiResult>('git.feed_ci_to_agent', {
        worktree_id: effectiveWorktreeId,
      });
      keelBridge.notifyToast({
        title: '已将 CI 失败日志回灌给 Agent 自动修复',
        detail:
          res.failed_checks.length > 0
            ? `失败检查项: ${res.failed_checks.join(', ')}`
            : `目标会话: ${res.session_id}`,
        tone: 'success',
      });
    } catch (err) {
      keelBridge.notifyToast({
        title: '回灌 CI 失败给 Agent 失败',
        detail: err instanceof Error ? err.message : String(err),
        tone: 'error',
      });
    } finally {
      setFeedingCi(false);
    }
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

          {/* 交付与 CI 闭环操作条 */}
          <div className="flex flex-wrap items-center gap-1.5 border-l border-zinc-800 pl-2">
            <button
              type="button"
              onClick={() => setCommitModalOpen(true)}
              className="inline-flex items-center gap-1 rounded-lg border border-zinc-700/90 bg-zinc-900/90 px-2.5 py-1.5 text-xs font-medium text-zinc-200 transition hover:bg-zinc-800"
            >
              <GitCommitHorizontal className="h-3.5 w-3.5 text-emerald-400" />
              提交 Commit
            </button>

            <button
              type="button"
              onClick={handleOpenPrModal}
              className="inline-flex items-center gap-1 rounded-lg border border-sky-500/40 bg-sky-500/15 px-2.5 py-1.5 text-xs font-medium text-sky-200 transition hover:bg-sky-500/25"
            >
              <GitPullRequest className="h-3.5 w-3.5 text-sky-400" />
              创建 PR
            </button>

            {createdPr && (
              <a
                href={createdPr.pr_url}
                target="_blank"
                rel="noreferrer"
                className="inline-flex items-center gap-1 rounded-lg border border-emerald-500/35 bg-emerald-500/12 px-2 py-1.5 font-mono text-[11px] text-emerald-200 transition hover:bg-emerald-500/20"
                title={createdPr.pr_url}
              >
                <span>{createdPr.draft ? 'Draft PR' : 'PR'}</span>
                <ExternalLink className="h-3 w-3" />
              </a>
            )}

            <button
              type="button"
              onClick={() => void handleCheckPrCi(true)}
              disabled={checkingCi}
              className={`inline-flex items-center gap-1.5 rounded-lg border px-2.5 py-1.5 text-xs font-medium transition ${
                prChecks && prChecks.failed_count > 0
                  ? 'border-rose-500/45 bg-rose-500/15 text-rose-200 hover:bg-rose-500/25'
                  : prChecks && prChecks.passed_count > 0 && prChecks.pending_count === 0
                    ? 'border-emerald-500/40 bg-emerald-500/12 text-emerald-200 hover:bg-emerald-500/20'
                    : 'border-zinc-700/90 bg-zinc-900/90 text-zinc-200 hover:bg-zinc-800'
              }`}
              title="查询 GitHub PR CI 检查项状态"
            >
              <RefreshCw className={`h-3 w-3 ${checkingCi ? 'animate-spin' : ''}`} />
              CI 检查
              {prChecks && (
                <span className="inline-flex items-center gap-1 font-mono text-[10px]">
                  <span className="text-emerald-300">✓{prChecks.passed_count}</span>
                  {prChecks.failed_count > 0 && (
                    <span className="text-rose-300">✗{prChecks.failed_count}</span>
                  )}
                  {prChecks.pending_count > 0 && (
                    <span className="text-amber-300">⋯{prChecks.pending_count}</span>
                  )}
                </span>
              )}
            </button>

            {prChecks && prChecks.failed_count > 0 && (
              <button
                type="button"
                onClick={() => void handleFeedCiToAgent()}
                disabled={feedingCi}
                className="inline-flex items-center gap-1.5 rounded-lg border border-rose-500/70 bg-rose-600/30 px-3 py-1.5 text-xs font-semibold text-rose-100 shadow-sm shadow-rose-950/50 transition hover:bg-rose-600/45 disabled:opacity-50"
              >
                <ShieldAlert className="h-3.5 w-3.5 text-rose-300" />
                {feedingCi ? '回灌中...' : '回灌 CI 失败给 Agent'}
              </button>
            )}
          </div>
        </div>
      </div>

      {/* 可展开的 CI 检查明细条 */}
      {ciPanelOpen && prChecks && (
        <div className="border-b border-zinc-800/90 bg-zinc-950/90 px-5 py-3">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex flex-wrap items-center gap-2.5 text-xs">
              <span className="font-medium text-zinc-200">{prChecks.summary}</span>
              {prChecks.pr_url && (
                <a
                  href={prChecks.pr_url}
                  target="_blank"
                  rel="noreferrer"
                  className="inline-flex items-center gap-1 font-mono text-[11px] text-sky-300 hover:underline"
                >
                  {prChecks.pr_url}
                  <ExternalLink className="h-3 w-3" />
                </a>
              )}
            </div>
            <div className="flex items-center gap-2">
              <button
                type="button"
                onClick={() => void handleCheckPrCi(false)}
                disabled={checkingCi}
                className="inline-flex items-center gap-1 rounded border border-zinc-800 bg-zinc-900 px-2 py-1 text-[11px] text-zinc-300 hover:bg-zinc-800"
              >
                <RefreshCw className={`h-3 w-3 ${checkingCi ? 'animate-spin' : ''}`} />
                重新检查
              </button>
              <button
                type="button"
                onClick={() => setCiPanelOpen(false)}
                className="rounded p-1 text-zinc-400 hover:bg-zinc-800 hover:text-zinc-200"
                title="收起 CI 检查面板"
              >
                <X className="h-3.5 w-3.5" />
              </button>
            </div>
          </div>

          {prChecks.checks.length > 0 && (
            <div className="mt-2.5 grid grid-cols-1 gap-1.5 sm:grid-cols-2 lg:grid-cols-3">
              {prChecks.checks.map((item, idx) => {
                const bucketLower = item.bucket.toLowerCase();
                const isFail =
                  bucketLower === 'fail' ||
                  item.state.toUpperCase().includes('FAIL') ||
                  item.state.toUpperCase().includes('ERROR');
                const isPass =
                  !isFail &&
                  (bucketLower === 'pass' ||
                    item.state.toUpperCase().includes('PASS') ||
                    item.state.toUpperCase() === 'SUCCESS');

                return (
                  <div
                    key={`${item.name}-${idx}`}
                    className={`flex items-center justify-between gap-2 rounded-lg border px-2.5 py-1.5 text-xs ${
                      isFail
                        ? 'border-rose-500/40 bg-rose-950/30 text-rose-100'
                        : isPass
                          ? 'border-emerald-500/30 bg-emerald-950/20 text-emerald-100'
                          : 'border-amber-500/30 bg-amber-950/20 text-amber-100'
                    }`}
                  >
                    <div className="flex min-w-0 items-center gap-2">
                      {isFail ? (
                        <XCircle className="h-3.5 w-3.5 shrink-0 text-rose-400" />
                      ) : isPass ? (
                        <CheckCircle2 className="h-3.5 w-3.5 shrink-0 text-emerald-400" />
                      ) : (
                        <Clock3 className="h-3.5 w-3.5 shrink-0 text-amber-400" />
                      )}
                      <div className="min-w-0">
                        <div className="truncate font-mono text-[11px] font-medium">
                          {item.name}
                        </div>
                        <div className="truncate text-[10px] opacity-75">
                          {item.workflow ? `${item.workflow} · ` : ''}
                          {item.state}
                        </div>
                      </div>
                    </div>
                    {item.link && (
                      <a
                        href={item.link}
                        target="_blank"
                        rel="noreferrer"
                        className="shrink-0 rounded p-1 text-zinc-300 hover:bg-white/10"
                        title="打开检查详情"
                      >
                        <ExternalLink className="h-3 w-3" />
                      </a>
                    )}
                  </div>
                );
              })}
            </div>
          )}
        </div>
      )}

      {/* 紧凑可折叠「时光机 / 轮次快照 (Checkpoints)」时间线条 */}
      <section className="border-b border-zinc-800/90 bg-zinc-950/85 px-5 py-2">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <button
            type="button"
            onClick={() => setTimelineExpanded((v) => !v)}
            className="inline-flex items-center gap-1.5 text-xs font-medium text-zinc-200 hover:text-white"
          >
            {timelineExpanded ? (
              <ChevronDown className="h-3.5 w-3.5 text-zinc-400" />
            ) : (
              <ChevronRight className="h-3.5 w-3.5 text-zinc-400" />
            )}
            <History className="h-3.5 w-3.5 text-emerald-400" />
            <span>时光机 / 轮次快照 (Checkpoints)</span>
            <span className="rounded-full border border-zinc-800 bg-zinc-900 px-1.5 py-0.2 font-mono text-[10px] text-zinc-400">
              {checkpoints.length}
            </span>
            {selectedCheckpoint && (
              <span className="ml-1 rounded border border-amber-500/40 bg-amber-500/15 px-1.5 py-0.2 font-mono text-[10px] text-amber-200">
                正在对比 #{selectedCheckpoint.seq} ·{' '}
                {checkpointCompareMode === 'vs_working' ? 'vs 当前工作区' : 'vs 基准提交'}
              </span>
            )}
          </button>

          <div className="flex flex-wrap items-center gap-1.5">
            {selectedCheckpoint && (
              <>
                <div className="inline-flex rounded-lg border border-zinc-800 bg-zinc-900/90 p-0.5">
                  <button
                    type="button"
                    onClick={() => setCheckpointCompareMode('vs_working')}
                    className={`rounded-md px-2 py-0.5 text-[11px] transition ${
                      checkpointCompareMode === 'vs_working'
                        ? 'bg-zinc-800 font-medium text-zinc-100'
                        : 'text-zinc-400 hover:text-zinc-200'
                    }`}
                  >
                    vs 当前工作区
                  </button>
                  <button
                    type="button"
                    onClick={() => setCheckpointCompareMode('vs_base')}
                    className={`rounded-md px-2 py-0.5 text-[11px] transition ${
                      checkpointCompareMode === 'vs_base'
                        ? 'bg-zinc-800 font-medium text-zinc-100'
                        : 'text-zinc-400 hover:text-zinc-200'
                    }`}
                  >
                    vs 基准提交
                  </button>
                </div>

                <button
                  type="button"
                  onClick={() => setSelectedCheckpointId(null)}
                  className="rounded-lg border border-zinc-700 bg-zinc-900 px-2.5 py-1 text-[11px] text-zinc-200 hover:bg-zinc-800"
                >
                  返回当前实时 Diff
                </button>

                <button
                  type="button"
                  onClick={() => setRestoreConfirmTarget(selectedCheckpoint)}
                  disabled={restoringCheckpoint}
                  className="inline-flex items-center gap-1 rounded-lg border border-amber-500/50 bg-amber-500/20 px-2.5 py-1 text-[11px] font-semibold text-amber-100 transition hover:bg-amber-500/30 disabled:opacity-50"
                >
                  <RotateCcw className="h-3 w-3 text-amber-300" />
                  回滚到此轮次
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
                  placeholder="快照标签（可选，回车确认）"
                  className="w-48 rounded-lg border border-zinc-700 bg-zinc-900 px-2 py-1 text-[11px] text-zinc-100 outline-none focus:border-emerald-500/60"
                />
                <button
                  type="submit"
                  disabled={creatingCheckpoint}
                  className="rounded-lg border border-emerald-500/50 bg-emerald-500/20 px-2.5 py-1 text-[11px] font-medium text-emerald-100 hover:bg-emerald-500/30 disabled:opacity-50"
                >
                  {creatingCheckpoint ? '保存中...' : '保存'}
                </button>
                <button
                  type="button"
                  onClick={() => {
                    setCheckpointLabelInputOpen(false);
                    setCheckpointLabelInput('');
                  }}
                  className="rounded p-1 text-zinc-400 hover:bg-zinc-800 hover:text-zinc-200"
                >
                  <X className="h-3 w-3" />
                </button>
              </form>
            ) : (
              <button
                type="button"
                onClick={() => setCheckpointLabelInputOpen(true)}
                className="inline-flex items-center gap-1 rounded-lg border border-emerald-500/40 bg-emerald-500/12 px-2.5 py-1 text-[11px] font-medium text-emerald-200 transition hover:bg-emerald-500/22"
              >
                <Camera className="h-3 w-3 text-emerald-400" />
                手动打快照
              </button>
            )}
          </div>
        </div>

        {timelineExpanded && (
          <div className="mt-2 flex items-center gap-1.5 overflow-x-auto pb-1">
            {/* 当前实时 Diff 胶囊 */}
            <button
              type="button"
              onClick={() => setSelectedCheckpointId(null)}
              className={`inline-flex shrink-0 items-center gap-1.5 rounded-lg border px-2.5 py-1 text-[11px] transition ${
                selectedCheckpointId === null
                  ? 'border-emerald-500/55 bg-emerald-500/18 font-medium text-emerald-100'
                  : 'border-zinc-800 bg-zinc-900/75 text-zinc-300 hover:border-zinc-700 hover:bg-zinc-900'
              }`}
            >
              <span className="h-1.5 w-1.5 rounded-full bg-emerald-400" />
              <span>当前实时 Diff</span>
              <span className="font-mono text-[10px] text-zinc-400">
                {diffData?.files.length ?? 0} 文件
              </span>
            </button>

            {checkpoints.length === 0 ? (
              <span className="px-2 text-[11px] text-zinc-500">
                暂无历史快照（派发批注、同步基准或点击「手动打快照」将自动生成零污染快照）
              </span>
            ) : (
              checkpoints.map((cp) => {
                const isSelected = selectedCheckpointId === cp.id;
                const triggerMeta = getCheckpointTriggerMeta(cp.trigger);
                return (
                  <div
                    key={cp.id}
                    className={`group inline-flex shrink-0 items-center gap-1 rounded-lg border pr-1 transition ${
                      isSelected
                        ? 'border-amber-500/60 bg-amber-500/16 text-amber-100'
                        : 'border-zinc-800 bg-zinc-900/75 text-zinc-300 hover:border-zinc-700 hover:bg-zinc-900'
                    }`}
                  >
                    <button
                      type="button"
                      onClick={() =>
                        setSelectedCheckpointId((prev) =>
                          prev === cp.id ? null : cp.id,
                        )
                      }
                      title={`${cp.snapshot_ref} (${shortHash(cp.snapshot_oid)}) · ${formatRelativeTime(cp.created_at)}`}
                      className="inline-flex items-center gap-1.5 px-2.5 py-1 text-left text-[11px]"
                    >
                      <span className="font-mono font-semibold text-zinc-100">
                        #{cp.seq}
                      </span>
                      <span className="max-w-[160px] truncate">{cp.label}</span>
                      <span
                        className={`rounded border px-1 py-0.2 text-[10px] ${triggerMeta.cls}`}
                      >
                        {triggerMeta.label}
                      </span>
                      <span className="font-mono text-[10px] text-zinc-400">
                        {cp.files_changed} 文件
                      </span>
                    </button>
                    <button
                      type="button"
                      onClick={() => void handleDeleteCheckpoint(cp)}
                      title={`删除快照 #${cp.seq}`}
                      className="rounded p-0.5 text-zinc-500 opacity-0 transition hover:bg-zinc-800 hover:text-rose-300 group-hover:opacity-100"
                    >
                      <Trash2 className="h-3 w-3" />
                    </button>
                  </div>
                );
              })
            )}
          </div>
        )}
      </section>

      {/* 主区域：左侧变更文件树 + 右侧代码 Diff */}
      <div className="flex min-h-0 flex-1 overflow-hidden">
        {/* 左侧变更文件列表 */}
        <aside className="flex w-72 shrink-0 flex-col border-r border-zinc-800/90 bg-zinc-950/60">
          <div className="flex items-center justify-between border-b border-zinc-800/80 px-3.5 py-2 text-[11px] font-medium text-zinc-400">
            <span>
              {selectedCheckpoint
                ? `快照 #${selectedCheckpoint.seq} 差异 (${activeDiffData?.files.length ?? 0})`
                : `变更文件 (${activeDiffData?.files.length ?? 0})`}
            </span>
            <span className="font-mono text-[10px] text-zinc-500">
              {selectedCheckpoint
                ? loadingCheckpointDiff
                  ? '对比中...'
                  : shortHash(selectedCheckpoint.snapshot_oid)
                : `${annotations.length} 条批注`}
            </span>
          </div>
          <div className="flex-1 space-y-1 overflow-y-auto p-2">
            {(activeDiffData?.files ?? []).map((file) => {
              const badge = getFileStatusBadge(file.status);
              const isSelected = file.path === currentFile?.path;
              const annCount = selectedCheckpoint
                ? 0
                : fileAnnotationCount.get(file.path) ?? 0;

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
              {selectedCheckpoint
                ? loadingCheckpointDiff
                  ? '正在对比轮次快照差异...'
                  : checkpointCompareMode === 'vs_working'
                    ? `快照 #${selectedCheckpoint.seq} 与当前工作区完全一致，无文件差异`
                    : `快照 #${selectedCheckpoint.seq} 相对基准提交暂无改动`
                : '当前分支没有检测到文件变更'}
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
                    {selectedCheckpoint
                      ? `历史快照对比只读预览（#${selectedCheckpoint.seq}）`
                      : '点击行号添加红笔批注（Shift 多选）'}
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

      {/* 提交 Commit 轻量化弹窗 */}
      {commitModalOpen && (
        <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4 backdrop-blur-[2px]">
          <form
            onSubmit={(e) => void handleSubmitCommit(e)}
            className="w-full max-w-md rounded-2xl border border-zinc-800 bg-zinc-950 p-5 shadow-2xl"
          >
            <div className="flex items-center justify-between">
              <div className="flex items-center gap-2 text-sm font-semibold text-zinc-100">
                <GitCommitHorizontal className="h-4 w-4 text-emerald-400" />
                提交 Commit（{currentWorktreeItem?.worktree.branch}）
              </div>
              <button
                type="button"
                onClick={() => setCommitModalOpen(false)}
                className="rounded-lg p-1 text-zinc-400 hover:bg-zinc-800 hover:text-zinc-200"
              >
                <X className="h-4 w-4" />
              </button>
            </div>

            <div className="mt-4 space-y-3">
              <div>
                <label className="mb-1.5 block text-xs text-zinc-400">
                  Commit Message
                </label>
                <input
                  type="text"
                  autoFocus
                  required
                  value={commitMessage}
                  onChange={(e) => setCommitMessage(e.target.value)}
                  placeholder="例如：feat: 完善 UDS 权限校验与单元测试"
                  className="w-full rounded-xl border border-zinc-800 bg-zinc-900 px-3 py-2 text-xs text-zinc-100 outline-none focus:border-emerald-500/60"
                />
              </div>

              <label className="flex items-center gap-2 text-xs text-zinc-300">
                <input
                  type="checkbox"
                  checked={commitStageAll}
                  onChange={(e) => setCommitStageAll(e.target.checked)}
                  className="h-3.5 w-3.5 rounded border-zinc-700 bg-zinc-900 accent-emerald-500"
                />
                暂存所有未跟踪与工作区改动（<code className="font-mono text-[11px]">git add -A</code>）
              </label>
            </div>

            <div className="mt-5 flex justify-end gap-2">
              <button
                type="button"
                onClick={() => setCommitModalOpen(false)}
                className="rounded-lg border border-zinc-700 bg-zinc-900 px-3.5 py-1.5 text-xs text-zinc-300 hover:bg-zinc-800"
              >
                取消
              </button>
              <button
                type="submit"
                disabled={committing || !commitMessage.trim()}
                className="inline-flex items-center gap-1.5 rounded-lg border border-emerald-500/50 bg-emerald-500/20 px-4 py-1.5 text-xs font-semibold text-emerald-100 hover:bg-emerald-500/30 disabled:opacity-50"
              >
                <GitCommitHorizontal className="h-3.5 w-3.5" />
                {committing ? '提交中...' : '确认提交'}
              </button>
            </div>
          </form>
        </div>
      )}

      {/* 创建 GitHub PR 轻量化弹窗 */}
      {prModalOpen && (
        <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-4 backdrop-blur-[2px]">
          <form
            onSubmit={(e) => void handleSubmitCreatePr(e)}
            className="w-full max-w-lg rounded-2xl border border-zinc-800 bg-zinc-950 p-5 shadow-2xl"
          >
            <div className="flex items-center justify-between">
              <div className="flex items-center gap-2 text-sm font-semibold text-zinc-100">
                <GitPullRequest className="h-4 w-4 text-sky-400" />
                创建 GitHub Pull Request
              </div>
              <button
                type="button"
                onClick={() => setPrModalOpen(false)}
                className="rounded-lg p-1 text-zinc-400 hover:bg-zinc-800 hover:text-zinc-200"
              >
                <X className="h-4 w-4" />
              </button>
            </div>

            <p className="mt-1 font-mono text-[11px] text-zinc-400">
              {currentWorktreeItem?.worktree.branch} →{' '}
              {currentWorktreeItem?.worktree.base_ref}
            </p>

            <div className="mt-4 space-y-3">
              <div>
                <label className="mb-1.5 block text-xs text-zinc-400">
                  PR 标题
                </label>
                <input
                  type="text"
                  autoFocus
                  value={prTitle}
                  onChange={(e) => setPrTitle(e.target.value)}
                  placeholder="留空将自动取最近一次提交标题"
                  className="w-full rounded-xl border border-zinc-800 bg-zinc-900 px-3 py-2 text-xs text-zinc-100 outline-none focus:border-sky-500/60"
                />
              </div>

              <div>
                <label className="mb-1.5 block text-xs text-zinc-400">
                  PR 说明（可选）
                </label>
                <textarea
                  rows={4}
                  value={prBody}
                  onChange={(e) => setPrBody(e.target.value)}
                  placeholder="留空将根据本分支变更文件自动生成 Markdown 描述..."
                  className="w-full rounded-xl border border-zinc-800 bg-zinc-900 px-3 py-2 text-xs text-zinc-100 outline-none focus:border-sky-500/60"
                />
              </div>

              <div className="flex flex-col gap-2 pt-1">
                <label className="flex items-center gap-2 text-xs text-zinc-300">
                  <input
                    type="checkbox"
                    checked={prDraft}
                    onChange={(e) => setPrDraft(e.target.checked)}
                    className="h-3.5 w-3.5 rounded border-zinc-700 bg-zinc-900 accent-sky-500"
                  />
                  以 Draft 草稿 PR 创建
                </label>

                <label className="flex items-center gap-2 text-xs text-zinc-300">
                  <input
                    type="checkbox"
                    checked={prPushFirst}
                    onChange={(e) => setPrPushFirst(e.target.checked)}
                    className="h-3.5 w-3.5 rounded border-zinc-700 bg-zinc-900 accent-sky-500"
                  />
                  创建前先安全推送分支（仅使用{' '}
                  <code className="font-mono text-[11px]">--force-with-lease</code>）
                </label>
              </div>
            </div>

            <div className="mt-5 flex justify-end gap-2">
              <button
                type="button"
                onClick={() => setPrModalOpen(false)}
                className="rounded-lg border border-zinc-700 bg-zinc-900 px-3.5 py-1.5 text-xs text-zinc-300 hover:bg-zinc-800"
              >
                取消
              </button>
              <button
                type="submit"
                disabled={creatingPr}
                className="inline-flex items-center gap-1.5 rounded-lg border border-sky-500/50 bg-sky-500/20 px-4 py-1.5 text-xs font-semibold text-sky-100 hover:bg-sky-500/30 disabled:opacity-50"
              >
                <GitPullRequest className="h-3.5 w-3.5" />
                {creatingPr ? '创建中...' : '创建 PR'}
              </button>
            </div>
          </form>
        </div>
      )}

      {/* 时光倒流回滚二次确认弹窗 */}
      {restoreConfirmTarget && (
        <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/65 p-4 backdrop-blur-[2px]">
          <div className="w-full max-w-md rounded-2xl border border-amber-500/35 bg-zinc-950 p-5 shadow-2xl">
            <div className="flex items-center justify-between">
              <div className="flex items-center gap-2 text-sm font-semibold text-zinc-100">
                <RotateCcw className="h-4 w-4 text-amber-400" />
                确认时光倒流回滚到轮次 #{restoreConfirmTarget.seq}
              </div>
              <button
                type="button"
                onClick={() => setRestoreConfirmTarget(null)}
                className="rounded-lg p-1 text-zinc-400 hover:bg-zinc-800 hover:text-zinc-200"
              >
                <X className="h-4 w-4" />
              </button>
            </div>

            <div className="mt-3 rounded-xl border border-zinc-800 bg-zinc-900/75 px-3 py-2.5 text-xs">
              <div className="font-medium text-zinc-100">
                #{restoreConfirmTarget.seq} · {restoreConfirmTarget.label}
              </div>
              <div className="mt-1 font-mono text-[11px] text-zinc-400">
                {restoreConfirmTarget.snapshot_ref} ·{' '}
                {shortHash(restoreConfirmTarget.snapshot_oid)}
              </div>
            </div>

            <ul className="mt-3 space-y-1.5 text-xs text-zinc-300">
              <li>
                • 回滚前将<strong className="text-amber-200">自动先打一份「回滚前自动备份」快照</strong>，可随时双向恢复当前进度；
              </li>
              <li>
                • 精准还原该轮次的已修改与未跟踪文件，并清理此后多余文件；
              </li>
              <li>
                • 绝不误删 <code className="font-mono text-[11px]">.gitignore</code> 忽略目录（如 <code className="font-mono text-[11px]">node_modules</code> / <code className="font-mono text-[11px]">.env</code>），且不改动分支 <code className="font-mono text-[11px]">git log</code>。
              </li>
            </ul>

            <div className="mt-5 flex justify-end gap-2">
              <button
                type="button"
                onClick={() => setRestoreConfirmTarget(null)}
                className="rounded-lg border border-zinc-700 bg-zinc-900 px-3.5 py-1.5 text-xs text-zinc-300 hover:bg-zinc-800"
              >
                取消
              </button>
              <button
                type="button"
                onClick={() => void handleConfirmRestoreCheckpoint()}
                disabled={restoringCheckpoint}
                className="inline-flex items-center gap-1.5 rounded-lg border border-amber-500/55 bg-amber-500/20 px-4 py-1.5 text-xs font-semibold text-amber-100 hover:bg-amber-500/30 disabled:opacity-50"
              >
                <RotateCcw className="h-3.5 w-3.5" />
                {restoringCheckpoint ? '正在回滚...' : '确认回滚到此轮次'}
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
