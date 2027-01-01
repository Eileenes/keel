// 多 Agent 赛马比稿评审台组件
import { useMemo, useState } from 'react';
import {
  Award,
  CheckCircle2,
  ChevronDown,
  ChevronRight,
  Clock,
  Coins,
  Cpu,
  FileDiff,
  Flag,
  GitBranch,
  GitCompare,
  Play,
  Plus,
  RefreshCw,
  Terminal,
  Trophy,
  XCircle,
} from 'lucide-react';
import {
  formatBytes,
  formatDuration,
  formatRelativeTime,
  formatTokens,
  formatUsd,
  getAgentKindMeta,
  getAgentStateMeta,
  getVerifyStatusMeta,
  shortHash,
} from '../../lib/format';
import type {
  AgentKind,
  PickWinnerResponse,
  RaceGroup,
  Repo,
} from '../../lib/types';
import { RaceLauncherModal } from './RaceLauncherModal';

interface RaceCompareBoardProps {
  repos: Repo[];
  races: RaceGroup[];
  selectedRaceId: string;
  loading: boolean;
  onSelectRace: (raceId: string) => void;
  onRefresh: () => void;
  onCreateRace: (payload: {
    repo_id: string;
    prompt_text: string;
    base_ref: string;
    agents: AgentKind[];
    verify_cmd?: string;
  }) => Promise<void>;
  onRunVerify: (raceId: string, worktreeId?: string) => Promise<void>;
  onPickWinner: (
    raceId: string,
    winnerWorktreeId: string,
  ) => Promise<PickWinnerResponse>;
  onOpenDiff: (worktreeId: string) => void;
  onFocusTerminal: (worktreeId: string, sessionId: string | null) => void;
}

export function RaceCompareBoard({
  repos,
  races,
  selectedRaceId,
  loading,
  onSelectRace,
  onRefresh,
  onCreateRace,
  onRunVerify,
  onPickWinner,
  onOpenDiff,
  onFocusTerminal,
}: RaceCompareBoardProps) {
  const [launcherOpen, setLauncherOpen] = useState(false);
  const [expandedLogs, setExpandedLogs] = useState<Record<string, boolean>>({});
  const [verifyingKey, setVerifyingKey] = useState<string | null>(null);
  const [pickingWtId, setPickingWtId] = useState<string | null>(null);
  const [lastPickResult, setLastPickResult] =
    useState<PickWinnerResponse | null>(null);

  const repoMap = useMemo(() => new Map(repos.map((r) => [r.id, r])), [repos]);

  const currentRace = useMemo(
    () => races.find((r) => r.id === selectedRaceId) ?? races[0] ?? null,
    [races, selectedRaceId],
  );

  // 多参赛者对比：自动找出有效费用最低与峰值内存最低的参赛者
  const { minCostUsd, minPeakRss } = useMemo(() => {
    const entries = currentRace?.entries ?? [];
    if (entries.length < 2) {
      return { minCostUsd: null as number | null, minPeakRss: null as number | null };
    }
    const validCosts = entries
      .map((e) => e.estimated_cost_usd)
      .filter((v): v is number => v !== null && v !== undefined && Number.isFinite(v) && v > 0);
    const validRss = entries
      .map((e) => e.peak_rss_bytes)
      .filter((v) => Number.isFinite(v) && v > 0);

    return {
      minCostUsd: validCosts.length >= 2 ? Math.min(...validCosts) : null,
      minPeakRss: validRss.length >= 2 ? Math.min(...validRss) : null,
    };
  }, [currentRace]);

  const handleRunVerify = async (raceId: string, worktreeId?: string) => {
    const key = worktreeId ?? `${raceId}__all`;
    setVerifyingKey(key);
    try {
      await onRunVerify(raceId, worktreeId);
    } finally {
      setVerifyingKey(null);
    }
  };

  const handlePickWinner = async (raceId: string, winnerWtId: string) => {
    setPickingWtId(winnerWtId);
    try {
      const res = await onPickWinner(raceId, winnerWtId);
      setLastPickResult(res);
    } finally {
      setPickingWtId(null);
    }
  };

  return (
    <div className="flex h-full flex-col gap-4 overflow-y-auto px-5 py-4">
      {/* 顶部赛马选择器与发车按钮 */}
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="flex flex-wrap items-center gap-2">
          <span className="inline-flex items-center gap-1.5 text-xs font-semibold text-zinc-200">
            <Flag className="h-4 w-4 text-emerald-400" />
            赛马批次
          </span>
          <div className="flex flex-wrap items-center gap-1.5">
            {races.map((race) => {
              const active = race.id === currentRace?.id;
              const hasWinner = Boolean(race.winner_wt_id);
              return (
                <button
                  key={race.id}
                  type="button"
                  onClick={() => {
                    onSelectRace(race.id);
                    setLastPickResult(null);
                  }}
                  className={`inline-flex items-center gap-1.5 rounded-lg border px-2.5 py-1.5 font-mono text-xs transition ${
                    active
                      ? 'border-emerald-500/45 bg-emerald-500/12 text-emerald-200'
                      : 'border-zinc-800 bg-zinc-900/70 text-zinc-400 hover:border-zinc-700 hover:text-zinc-200'
                  }`}
                >
                  <span>{race.id}</span>
                  {hasWinner && <Trophy className="h-3 w-3 text-amber-400" />}
                  {race.status === 'running' && (
                    <span className="h-1.5 w-1.5 rounded-full bg-emerald-400" />
                  )}
                </button>
              );
            })}
          </div>
        </div>

        <div className="flex items-center gap-2">
          <button
            type="button"
            onClick={onRefresh}
            disabled={loading}
            className="inline-flex items-center gap-1.5 rounded-lg border border-zinc-800 bg-zinc-900/80 px-3 py-1.5 text-xs text-zinc-300 hover:bg-zinc-800"
          >
            <RefreshCw className={`h-3.5 w-3.5 ${loading ? 'animate-spin' : ''}`} />
            刷新
          </button>
          <button
            type="button"
            onClick={() => setLauncherOpen(true)}
            className="inline-flex items-center gap-1.5 rounded-lg border border-emerald-500/50 bg-emerald-500/20 px-3.5 py-1.5 text-xs font-semibold text-emerald-100 transition hover:bg-emerald-500/30"
          >
            <Plus className="h-3.5 w-3.5" />
            发起新赛马
          </button>
        </div>
      </div>

      {!currentRace ? (
        <div className="flex flex-1 flex-col items-center justify-center gap-3 rounded-2xl border border-dashed border-zinc-800 p-10 text-center">
          <Trophy className="h-8 w-8 text-zinc-600" />
          <div className="text-sm text-zinc-300">尚未发起任何多 Agent 赛马比稿</div>
          <p className="max-w-md text-xs text-zinc-500">
            输入同一份任务 Prompt 并勾选多个 Agent（如 Claude + Codex + ACP），Keel 将在隔离 Worktree 中并行执行并自动跑通验收门禁。
          </p>
          <button
            type="button"
            onClick={() => setLauncherOpen(true)}
            className="mt-1 inline-flex items-center gap-1.5 rounded-lg border border-emerald-500/50 bg-emerald-500/20 px-4 py-2 text-xs font-semibold text-emerald-100 hover:bg-emerald-500/30"
          >
            <Plus className="h-3.5 w-3.5" />
            发起第一场赛马
          </button>
        </div>
      ) : (
        <>
          {/* 赛马任务摘要卡片 */}
          <section className="rounded-xl border border-zinc-800/90 bg-zinc-900/60 p-4">
            <div className="flex flex-wrap items-start justify-between gap-4">
              <div className="min-w-0 flex-1 space-y-2">
                <div className="flex flex-wrap items-center gap-2">
                  <span className="rounded border border-zinc-700 bg-zinc-800/80 px-2 py-0.5 font-mono text-[11px] text-zinc-200">
                    {repoMap.get(currentRace.repo_id)?.name ?? currentRace.repo_id}
                  </span>
                  <span className="inline-flex items-center gap-1 rounded border border-zinc-800 bg-zinc-950/70 px-2 py-0.5 font-mono text-[11px] text-zinc-300">
                    <GitBranch className="h-3 w-3 text-zinc-400" />
                    基线: {currentRace.base_ref}
                  </span>
                  {currentRace.verify_cmd && (
                    <span className="rounded border border-zinc-800 bg-zinc-950/80 px-2 py-0.5 font-mono text-[11px] text-emerald-300">
                      门禁: {currentRace.verify_cmd}
                    </span>
                  )}
                  <span className="text-[11px] text-zinc-500">
                    创建于 {formatRelativeTime(currentRace.created_at)}
                  </span>
                </div>
                <p className="text-xs leading-relaxed text-zinc-100">
                  {currentRace.prompt_text}
                </p>
              </div>

              <div className="flex shrink-0 items-center gap-2">
                {currentRace.winner_wt_id ? (
                  <span className="inline-flex items-center gap-1.5 rounded-lg border border-amber-500/40 bg-amber-500/15 px-3 py-1.5 text-xs font-semibold text-amber-200">
                    <Trophy className="h-3.5 w-3.5 text-amber-400" />
                    已选定优胜者
                  </span>
                ) : (
                  <button
                    type="button"
                    disabled={verifyingKey === `${currentRace.id}__all`}
                    onClick={() => void handleRunVerify(currentRace.id)}
                    className="inline-flex items-center gap-1.5 rounded-lg border border-zinc-700 bg-zinc-800/80 px-3 py-1.5 text-xs font-medium text-zinc-200 transition hover:bg-zinc-800 disabled:opacity-50"
                  >
                    <Play className="h-3.5 w-3.5 text-emerald-400" />
                    全组重跑验收门禁
                  </button>
                )}
              </div>
            </div>

            {lastPickResult &&
              lastPickResult.race.id === currentRace.id && (
                <div className="mt-3 flex flex-wrap items-center justify-between gap-2 rounded-lg border border-emerald-500/40 bg-emerald-950/25 px-3 py-2 text-xs text-emerald-200">
                  <span>
                    已合并优胜分支至基线，Commit:{' '}
                    <code className="font-mono font-semibold">
                      {shortHash(lastPickResult.merged_commit)}
                    </code>
                    ，并按 PGID 清理归档了{' '}
                    {lastPickResult.archived_worktree_ids.length} 个淘汰 Worktree。
                  </span>
                </div>
              )}
          </section>

          {/* 参赛者并排对比成绩单 */}
          <div className="grid grid-cols-1 gap-4 lg:grid-cols-3">
            {currentRace.entries.map((entry) => {
              const kindMeta = getAgentKindMeta(entry.agent_kind);
              const stateMeta = getAgentStateMeta(entry.state);
              const verifyMeta = getVerifyStatusMeta(entry.verify_status);
              const isWinner = currentRace.winner_wt_id === entry.worktree_id;
              const isLoser =
                Boolean(currentRace.winner_wt_id) && !isWinner;
              const logExpanded = Boolean(expandedLogs[entry.worktree_id]);
              const isVerifying =
                verifyingKey === entry.worktree_id ||
                verifyingKey === `${currentRace.id}__all` ||
                entry.verify_status === 'running';
              const isPicking = pickingWtId === entry.worktree_id;
              const isCheapest =
                minCostUsd !== null &&
                entry.estimated_cost_usd !== null &&
                entry.estimated_cost_usd !== undefined &&
                Math.abs(entry.estimated_cost_usd - minCostUsd) < 1e-9;
              const isLowestRss =
                minPeakRss !== null && entry.peak_rss_bytes === minPeakRss;
              const inTok = entry.input_tokens ?? 0;
              const outTok = entry.output_tokens ?? 0;
              const cacheTok = entry.cache_read_tokens ?? 0;

              return (
                <article
                  key={entry.worktree_id}
                  className={`flex flex-col rounded-xl border p-4 transition ${
                    isWinner
                      ? 'border-amber-500/55 bg-amber-950/15 shadow-lg shadow-amber-950/20'
                      : isLoser
                        ? 'border-zinc-800/70 bg-zinc-900/35 opacity-65'
                        : 'border-zinc-800/90 bg-zinc-900/70 hover:border-zinc-700'
                  }`}
                >
                  {/* 卡片头部：Agent + 状态呼吸灯 + 优胜标志 */}
                  <div className="flex items-start justify-between gap-2">
                    <div>
                      <div className="flex items-center gap-2">
                        <span className="relative flex h-2 w-2">
                          {stateMeta.pulse && (
                            <span
                              className={`keel-pulse-ring absolute inline-flex h-full w-full rounded-full ${stateMeta.dotClass}`}
                            />
                          )}
                          <span
                            className={`relative inline-flex h-2 w-2 rounded-full ${stateMeta.dotClass}`}
                          />
                        </span>
                        <span
                          className={`rounded border px-2 py-0.5 text-xs font-semibold ${kindMeta.badgeClass}`}
                        >
                          {kindMeta.label}
                        </span>
                        {isWinner && (
                          <span className="inline-flex items-center gap-1 rounded border border-amber-500/45 bg-amber-500/20 px-1.5 py-0.5 text-[10px] font-semibold text-amber-200">
                            <Trophy className="h-3 w-3 text-amber-400" />
                            胜出已合并
                          </span>
                        )}
                      </div>
                      <div className="mt-1.5 font-mono text-[11px] text-zinc-400">
                        {entry.worktree_id}
                      </div>
                    </div>

                    <span
                      className={`rounded border px-1.5 py-0.5 text-[10px] font-medium ${stateMeta.badgeClass}`}
                    >
                      {stateMeta.label}
                    </span>
                  </div>

                  {/* 自动验收门禁区块 */}
                  <div className="mt-3 rounded-lg border border-zinc-800/90 bg-zinc-950/65 p-2.5">
                    <div className="flex items-center justify-between gap-2">
                      <div className="flex items-center gap-1.5 text-xs">
                        {entry.verify_status === 'passed' ? (
                          <CheckCircle2 className="h-4 w-4 text-emerald-400" />
                        ) : entry.verify_status === 'failed' ? (
                          <XCircle className="h-4 w-4 text-rose-400" />
                        ) : (
                          <Clock className="h-4 w-4 text-amber-400" />
                        )}
                        <span className="text-zinc-300">自动验收门禁</span>
                      </div>
                      <span
                        className={`rounded border px-2 py-0.5 font-mono text-[10px] font-semibold ${verifyMeta.badgeClass}`}
                      >
                        {verifyMeta.shortLabel}
                      </span>
                    </div>

                    {entry.verify_output && (
                      <div className="mt-2">
                        <button
                          type="button"
                          onClick={() =>
                            setExpandedLogs((prev) => ({
                              ...prev,
                              [entry.worktree_id]: !prev[entry.worktree_id],
                            }))
                          }
                          className="inline-flex items-center gap-1 text-[11px] text-zinc-400 hover:text-zinc-200"
                        >
                          {logExpanded ? (
                            <ChevronDown className="h-3 w-3" />
                          ) : (
                            <ChevronRight className="h-3 w-3" />
                          )}
                          <span>{logExpanded ? '收起验收日志' : '展开验收日志'}</span>
                        </button>
                        {logExpanded && (
                          <pre className="mt-1.5 max-h-40 overflow-auto rounded border border-zinc-800 bg-zinc-950 p-2 font-mono text-[10px] leading-relaxed text-zinc-300">
                            {entry.verify_output}
                          </pre>
                        )}
                      </div>
                    )}
                  </div>

                  {/* 关键指标对比网格 */}
                  <div className="mt-3 grid grid-cols-2 gap-2 text-xs">
                    <div className="rounded-lg border border-zinc-800/70 bg-zinc-950/50 px-2.5 py-2">
                      <div className="flex items-center gap-1 text-[10px] text-zinc-500">
                        <Clock className="h-3 w-3" />
                        执行耗时
                      </div>
                      <div className="mt-0.5 font-mono font-semibold text-zinc-200">
                        {formatDuration(entry.duration_ms)}
                      </div>
                    </div>

                    <div
                      className={`rounded-lg border px-2.5 py-2 ${
                        isLowestRss
                          ? 'border-sky-500/45 bg-sky-950/25'
                          : 'border-zinc-800/70 bg-zinc-950/50'
                      }`}
                    >
                      <div className="flex items-center justify-between gap-1 text-[10px] text-zinc-500">
                        <span className="inline-flex items-center gap-1">
                          <Cpu className="h-3 w-3" />
                          峰值 RSS
                        </span>
                        {isLowestRss && (
                          <span className="rounded border border-sky-500/45 bg-sky-500/15 px-1 py-0.2 text-[9px] font-semibold text-sky-200">
                            最省内存
                          </span>
                        )}
                      </div>
                      <div className="mt-0.5 font-mono font-semibold text-zinc-200">
                        {formatBytes(entry.peak_rss_bytes)}
                      </div>
                    </div>

                    <div className="rounded-lg border border-zinc-800/70 bg-zinc-950/50 px-2.5 py-2">
                      <div className="flex items-center gap-1 text-[10px] text-zinc-500">
                        <FileDiff className="h-3 w-3" />
                        代码变更
                      </div>
                      <div className="mt-0.5 font-mono text-[11px]">
                        <span className="text-zinc-200">{entry.files_changed} 文件</span>
                        <span className="ml-1.5 text-emerald-400">
                          +{entry.lines_added}
                        </span>
                        <span className="ml-1 text-rose-400">
                          -{entry.lines_deleted}
                        </span>
                      </div>
                    </div>

                    <div
                      className={`rounded-lg border px-2.5 py-2 ${
                        isCheapest
                          ? 'border-emerald-500/45 bg-emerald-950/25'
                          : 'border-zinc-800/70 bg-zinc-950/50'
                      }`}
                    >
                      <div className="flex items-center justify-between gap-1 text-[10px] text-zinc-500">
                        <span className="inline-flex items-center gap-1">
                          <Coins className="h-3 w-3" />
                          USD 成本
                        </span>
                        {isCheapest && (
                          <span className="rounded border border-emerald-500/45 bg-emerald-500/15 px-1 py-0.2 text-[9px] font-semibold text-emerald-200">
                            最省费用
                          </span>
                        )}
                      </div>
                      <div className="mt-0.5 font-mono font-semibold text-emerald-300">
                        {formatUsd(entry.estimated_cost_usd)}
                      </div>
                    </div>

                    <div className="col-span-2 rounded-lg border border-zinc-800/70 bg-zinc-950/50 px-2.5 py-2">
                      <div className="text-[10px] text-zinc-500">
                        Input / Output / Cache Tokens
                      </div>
                      <div className="mt-1 flex flex-wrap items-center gap-x-3 gap-y-1 font-mono text-[11px]">
                        <span className="text-zinc-400">
                          In{' '}
                          <strong className="text-zinc-200">
                            {formatTokens(inTok)}
                          </strong>
                        </span>
                        <span className="text-zinc-400">
                          Out{' '}
                          <strong className="text-zinc-200">
                            {formatTokens(outTok)}
                          </strong>
                        </span>
                        <span className="text-zinc-400">
                          Cache{' '}
                          <strong className="text-emerald-300">
                            {formatTokens(cacheTok)}
                          </strong>
                        </span>
                      </div>
                    </div>
                  </div>

                  {/* 操作区 */}
                  <div className="mt-auto space-y-2 border-t border-zinc-800/80 pt-3">
                    <div className="grid grid-cols-3 gap-1.5">
                      <button
                        type="button"
                        disabled={isVerifying || isLoser}
                        onClick={() =>
                          void handleRunVerify(currentRace.id, entry.worktree_id)
                        }
                        className="inline-flex items-center justify-center gap-1 rounded-md border border-zinc-700/80 bg-zinc-800/70 px-2 py-1.5 text-[11px] text-zinc-200 transition hover:bg-zinc-800 disabled:opacity-40"
                      >
                        <Play className="h-3 w-3 text-emerald-400" />
                        重跑门禁
                      </button>
                      <button
                        type="button"
                        disabled={isLoser}
                        onClick={() => onOpenDiff(entry.worktree_id)}
                        className="inline-flex items-center justify-center gap-1 rounded-md border border-zinc-700/80 bg-zinc-800/70 px-2 py-1.5 text-[11px] text-zinc-200 transition hover:bg-zinc-800 disabled:opacity-40"
                      >
                        <GitCompare className="h-3 w-3 text-rose-400" />
                        查看 Diff
                      </button>
                      <button
                        type="button"
                        disabled={isLoser}
                        onClick={() =>
                          onFocusTerminal(entry.worktree_id, entry.session_id)
                        }
                        className="inline-flex items-center justify-center gap-1 rounded-md border border-zinc-700/80 bg-zinc-800/70 px-2 py-1.5 text-[11px] text-zinc-200 transition hover:bg-zinc-800 disabled:opacity-40"
                      >
                        <Terminal className="h-3 w-3 text-sky-400" />
                        终端
                      </button>
                    </div>

                    {!currentRace.winner_wt_id && (
                      <button
                        type="button"
                        disabled={isPicking || currentRace.status === 'running'}
                        onClick={() =>
                          void handlePickWinner(currentRace.id, entry.worktree_id)
                        }
                        className="inline-flex w-full items-center justify-center gap-1.5 rounded-lg border border-amber-500/45 bg-amber-500/18 px-3 py-2 text-xs font-semibold text-amber-100 transition hover:bg-amber-500/28 disabled:opacity-45"
                      >
                        <Award className="h-3.5 w-3.5 text-amber-400" />
                        {isPicking
                          ? '正在合并并清理淘汰 Worktree...'
                          : '选定优胜者（Merge 并按 PGID 清理其余 Worktree）'}
                      </button>
                    )}
                  </div>
                </article>
              );
            })}
          </div>
        </>
      )}

      <RaceLauncherModal
        open={launcherOpen}
        repos={repos}
        onClose={() => setLauncherOpen(false)}
        onLaunch={onCreateRace}
      />
    </div>
  );
}
