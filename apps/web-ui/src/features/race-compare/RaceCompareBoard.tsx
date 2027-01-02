// 多 Agent 赛马评审台（对标 Mira 1px 细线等分网格 + Orca 纯白主按钮，极简去框）
import { useMemo, useState } from 'react';
import {
  CheckCircle2,
  ChevronDown,
  ChevronRight,
  Clock,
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
    <div className="flex h-full flex-col overflow-hidden bg-[#0d0d0f]">
      {/* 极简 38px 视图顶栏 */}
      <div className="flex h-[38px] shrink-0 items-center justify-between gap-3 border-b border-white/[0.065] bg-[#121214] px-4">
        <div className="flex min-w-0 items-center gap-2 overflow-x-auto">
          <div className="keel-seg">
            {races.map((race) => (
              <button
                key={race.id}
                type="button"
                onClick={() => {
                  onSelectRace(race.id);
                  setLastPickResult(null);
                }}
                className={`keel-seg-btn font-mono ${
                  race.id === currentRace?.id ? 'keel-seg-btn-active' : ''
                }`}
              >
                <span>{race.id}</span>
                {race.winner_wt_id && <Trophy className="h-3 w-3 text-amber-400" />}
              </button>
            ))}
          </div>
        </div>

        <div className="flex shrink-0 items-center gap-1.5">
          {currentRace && !currentRace.winner_wt_id && (
            <button
              type="button"
              disabled={verifyingKey === `${currentRace.id}__all`}
              onClick={() => void handleRunVerify(currentRace.id)}
              className="keel-btn-ghost h-7 text-[11.5px]"
            >
              <Play className="h-3 w-3" />
              全组重跑门禁
            </button>
          )}
          <button
            type="button"
            onClick={onRefresh}
            disabled={loading}
            title="刷新"
            className="keel-btn-ghost h-7 w-7 p-0"
          >
            <RefreshCw className={`h-3.5 w-3.5 ${loading ? 'animate-spin' : ''}`} />
          </button>
          <button
            type="button"
            onClick={() => setLauncherOpen(true)}
            className="keel-btn-primary h-7 px-2.5 text-[11.5px]"
          >
            <Plus className="h-3.5 w-3.5" />
            发起赛马
          </button>
        </div>
      </div>

      <div className="min-h-0 flex-1 overflow-y-auto px-6 py-5">
        {!currentRace ? (
          <div className="mx-auto flex h-full max-w-3xl flex-col items-center justify-center gap-3 rounded-lg border border-dashed border-white/[0.08] p-10 text-center">
            <Trophy className="h-7 w-7 text-zinc-600" />
            <div className="text-sm font-medium text-zinc-200">尚未发起多 Agent 赛马</div>
            <p className="max-w-md text-xs text-zinc-500">
              输入同一份开发任务，让多个 Agent 在隔离 Worktree 中并行实现并自动运行验收门禁。
            </p>
            <button
              type="button"
              onClick={() => setLauncherOpen(true)}
              className="keel-btn-primary mt-1"
            >
              <Plus className="h-3.5 w-3.5" />
              发起第一场赛马
            </button>
          </div>
        ) : (
          <div className="mx-auto max-w-6xl space-y-5">
            {/* 无框极简任务标题区（去重边框盒，留白舒展） */}
            <section className="px-1">
              <div className="flex flex-wrap items-center justify-between gap-2 font-mono text-[11px] text-zinc-500">
                <div className="flex flex-wrap items-center gap-2">
                  <span className="font-sans font-medium text-zinc-200">
                    {repoMap.get(currentRace.repo_id)?.name ?? currentRace.repo_id}
                  </span>
                  <span>·</span>
                  <span>{currentRace.base_ref}</span>
                  {currentRace.verify_cmd && (
                    <>
                      <span>·</span>
                      <code className="text-zinc-300">$ {currentRace.verify_cmd}</code>
                    </>
                  )}
                </div>
                <span>{formatRelativeTime(currentRace.created_at)}</span>
              </div>

              <p className="mt-2 text-[14px] font-medium leading-relaxed text-zinc-100">
                {currentRace.prompt_text}
              </p>

              {lastPickResult && lastPickResult.race.id === currentRace.id && (
                <div className="mt-2 text-xs text-emerald-400">
                  已合并优胜分支（{shortHash(lastPickResult.merged_commit)}）并归档{' '}
                  {lastPickResult.archived_worktree_ids.length} 个淘汰 Worktree。
                </div>
              )}
            </section>

            {/* 对标 Mira 1px 细线等分矩阵：一体式三列比稿台 */}
            <div className="grid grid-cols-1 divide-y divide-white/[0.065] overflow-hidden rounded-lg border border-white/[0.075] bg-[#121214] lg:grid-cols-3 lg:divide-x lg:divide-y-0">
              {currentRace.entries.map((entry) => {
                const kindMeta = getAgentKindMeta(entry.agent_kind);
                const isWinner = currentRace.winner_wt_id === entry.worktree_id;
                const isLoser = Boolean(currentRace.winner_wt_id) && !isWinner;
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
                    className={`flex flex-col p-5 transition ${
                      isLoser ? 'opacity-55' : ''
                    }`}
                  >
                    {/* 栏顶：Agent 名 + 单一门禁状态 */}
                    <div className="flex items-start justify-between gap-2 pb-4">
                      <div className="min-w-0">
                        <div className="flex items-center gap-2">
                          <h3 className="text-[14px] font-semibold text-zinc-100">
                            {kindMeta.label}
                          </h3>
                          {isWinner && <Trophy className="h-3.5 w-3.5 text-amber-400" />}
                        </div>
                        <div className="mt-0.5 font-mono text-[11px] text-zinc-500">
                          {entry.worktree_id}
                        </div>
                      </div>

                      <div className="flex items-center gap-1.5 font-mono text-[11.5px] font-medium">
                        {entry.verify_status === 'passed' ? (
                          <>
                            <CheckCircle2 className="h-3.5 w-3.5 text-emerald-400" />
                            <span className="text-emerald-300">PASS</span>
                          </>
                        ) : entry.verify_status === 'failed' ? (
                          <>
                            <XCircle className="h-3.5 w-3.5 text-rose-400" />
                            <span className="text-rose-300">FAIL</span>
                          </>
                        ) : (
                          <>
                            <Clock className="h-3.5 w-3.5 text-amber-400" />
                            <span className="text-amber-300">运行中</span>
                          </>
                        )}
                      </div>
                    </div>

                    {/* 极简键值对指标表 */}
                    <div className="divide-y divide-white/[0.05] border-y border-white/[0.06] text-xs">
                      <div className="flex items-center justify-between py-2.5">
                        <span className="text-zinc-500">执行耗时</span>
                        <span className="font-mono text-zinc-200">
                          {formatDuration(entry.duration_ms)}
                        </span>
                      </div>

                      <div className="flex items-center justify-between py-2.5">
                        <span className="text-zinc-500">峰值内存</span>
                        <span
                          className={`font-mono ${
                            isLowestRss ? 'font-semibold text-white' : 'text-zinc-300'
                          }`}
                        >
                          {formatBytes(entry.peak_rss_bytes)}
                        </span>
                      </div>

                      <div className="flex items-center justify-between py-2.5">
                        <span className="text-zinc-500">代码变更</span>
                        <span className="font-mono">
                          <span className="text-zinc-400">{entry.files_changed} 文件</span>
                          <span className="ml-2 text-emerald-400">+{entry.lines_added}</span>
                          <span className="ml-1 text-rose-400">-{entry.lines_deleted}</span>
                        </span>
                      </div>

                      <div className="py-2.5">
                        <div className="flex items-center justify-between">
                          <span className="text-zinc-500">累计费用</span>
                          <span
                            className={`font-mono ${
                              isCheapest ? 'font-semibold text-white' : 'text-zinc-300'
                            }`}
                          >
                            {formatUsd(entry.estimated_cost_usd)}
                          </span>
                        </div>
                        <div className="mt-1 text-right font-mono text-[10.5px] text-zinc-600">
                          In {formatTokens(inTok)} · Out {formatTokens(outTok)} · Cache{' '}
                          {formatTokens(cacheTok)}
                        </div>
                      </div>

                      {entry.verify_output && (
                        <div className="py-2.5">
                          <button
                            type="button"
                            onClick={() =>
                              setExpandedLogs((prev) => ({
                                ...prev,
                                [entry.worktree_id]: !prev[entry.worktree_id],
                              }))
                            }
                            className="inline-flex items-center gap-1 text-[11.5px] text-zinc-500 transition hover:text-zinc-200"
                          >
                            {logExpanded ? (
                              <ChevronDown className="h-3 w-3" />
                            ) : (
                              <ChevronRight className="h-3 w-3" />
                            )}
                            <span>{logExpanded ? '收起门禁日志' : '查看门禁日志'}</span>
                          </button>
                          {logExpanded && (
                            <pre className="mt-2 max-h-36 overflow-auto rounded-md border border-white/[0.06] bg-[#0e0e11] p-2.5 font-mono text-[10.5px] leading-relaxed text-zinc-300">
                              {entry.verify_output}
                            </pre>
                          )}
                        </div>
                      )}
                    </div>

                    {/* 底部操作：辅助动作幽灵化，通过方案用高对比白底黑字采纳 */}
                    <div className="mt-auto space-y-2.5 pt-4">
                      <div className="flex items-center justify-between">
                        <button
                          type="button"
                          disabled={isVerifying || isLoser}
                          onClick={() =>
                            void handleRunVerify(currentRace.id, entry.worktree_id)
                          }
                          className="keel-btn-ghost h-7 px-2 text-[11.5px]"
                        >
                          <Play className="h-3 w-3" />
                          重跑
                        </button>
                        <button
                          type="button"
                          disabled={isLoser}
                          onClick={() => onOpenDiff(entry.worktree_id)}
                          className="keel-btn-ghost h-7 px-2 text-[11.5px]"
                        >
                          <GitCompare className="h-3 w-3" />
                          Diff
                        </button>
                        <button
                          type="button"
                          disabled={isLoser}
                          onClick={() =>
                            onFocusTerminal(entry.worktree_id, entry.session_id)
                          }
                          className="keel-btn-ghost h-7 px-2 text-[11.5px]"
                        >
                          <Terminal className="h-3 w-3" />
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
                          className={
                            entry.verify_status === 'passed'
                              ? 'keel-btn-primary w-full'
                              : 'keel-btn-secondary w-full'
                          }
                        >
                          {isPicking ? '正在合并并归档...' : '采纳此方案'}
                        </button>
                      )}
                    </div>
                  </article>
                );
              })}
            </div>
          </div>
        )}
      </div>

      <RaceLauncherModal
        open={launcherOpen}
        repos={repos}
        onClose={() => setLauncherOpen(false)}
        onLaunch={onCreateRace}
      />
    </div>
  );
}
