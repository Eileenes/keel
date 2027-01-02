// 多 Agent 赛马比稿评审台组件（Orca/Mira 桌面 IDE 精密规格表风格）
import { useMemo, useState } from 'react';
import {
  Award,
  CheckCircle2,
  ChevronDown,
  ChevronRight,
  Clock,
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
    <div className="flex h-full flex-col overflow-hidden bg-[#0b0c0f]">
      {/* 顶部 40px 单行赛马批次栏 */}
      <div className="flex h-10 shrink-0 items-center justify-between gap-3 border-b border-white/[0.065] bg-[#101216] px-4">
        <div className="flex min-w-0 items-center gap-2 overflow-x-auto">
          <Flag className="h-3.5 w-3.5 shrink-0 text-emerald-400/90" />
          <span className="shrink-0 text-[11.5px] font-medium text-zinc-400">
            赛马批次
          </span>
          <div className="flex items-center gap-1">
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
                  className={`inline-flex shrink-0 items-center gap-1.5 rounded-md px-2.5 py-1 font-mono text-[11px] transition ${
                    active
                      ? 'bg-[#1c2028] font-medium text-zinc-100 ring-1 ring-white/[0.08]'
                      : 'text-zinc-500 hover:bg-white/[0.05] hover:text-zinc-200'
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

        <div className="flex shrink-0 items-center gap-1.5">
          {currentRace && !currentRace.winner_wt_id && (
            <button
              type="button"
              disabled={verifyingKey === `${currentRace.id}__all`}
              onClick={() => void handleRunVerify(currentRace.id)}
              className="inline-flex h-7 items-center gap-1 rounded-md border border-white/[0.08] bg-white/[0.03] px-2.5 text-[11px] text-zinc-300 transition hover:bg-white/[0.07] hover:text-white disabled:opacity-50"
            >
              <Play className="h-3 w-3 text-emerald-400" />
              全组重跑门禁
            </button>
          )}
          <button
            type="button"
            onClick={onRefresh}
            disabled={loading}
            className="inline-flex h-7 w-7 items-center justify-center rounded-md text-zinc-400 transition hover:bg-white/[0.06] hover:text-zinc-100"
            title="刷新赛马状态"
          >
            <RefreshCw className={`h-3.5 w-3.5 ${loading ? 'animate-spin' : ''}`} />
          </button>
          <button
            type="button"
            onClick={() => setLauncherOpen(true)}
            className="inline-flex h-7 items-center gap-1 rounded-md border border-emerald-500/40 bg-emerald-500/18 px-3 text-[11.5px] font-medium text-emerald-100 transition hover:bg-emerald-500/28"
          >
            <Plus className="h-3.5 w-3.5" />
            发起新赛马
          </button>
        </div>
      </div>

      <div className="min-h-0 flex-1 overflow-y-auto px-4 py-4">
        {!currentRace ? (
          <div className="flex h-full flex-col items-center justify-center gap-3 rounded-lg border border-dashed border-white/[0.08] p-10 text-center">
            <Trophy className="h-8 w-8 text-zinc-600" />
            <div className="text-sm font-medium text-zinc-300">
              尚未发起任何多 Agent 赛马比稿
            </div>
            <p className="max-w-md text-xs text-zinc-500">
              输入同一份任务 Prompt 并勾选多个 Agent（如 Claude + Codex + Gemini），Keel 将在隔离 Worktree 中并行执行并自动跑通验收门禁。
            </p>
            <button
              type="button"
              onClick={() => setLauncherOpen(true)}
              className="mt-1 inline-flex items-center gap-1.5 rounded-md border border-emerald-500/40 bg-emerald-500/18 px-4 py-2 text-xs font-medium text-emerald-100 hover:bg-emerald-500/28"
            >
              <Plus className="h-3.5 w-3.5" />
              发起第一场赛马
            </button>
          </div>
        ) : (
          <div className="space-y-4">
            {/* 紧凑任务规格说明条 */}
            <section className="rounded-lg border border-white/[0.065] bg-[#12151b] px-4 py-3">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <div className="flex flex-wrap items-center gap-2 font-mono text-[11px]">
                  <span className="rounded bg-white/[0.06] px-2 py-0.5 text-zinc-200">
                    {repoMap.get(currentRace.repo_id)?.name ?? currentRace.repo_id}
                  </span>
                  <span className="inline-flex items-center gap-1 text-zinc-400">
                    <GitBranch className="h-3 w-3 text-zinc-500" />
                    {currentRace.base_ref}
                  </span>
                  {currentRace.verify_cmd && (
                    <>
                      <span className="text-zinc-700">·</span>
                      <code className="rounded bg-[#0b0c0f] px-2 py-0.5 text-emerald-300/90 ring-1 ring-white/[0.06]">
                        $ {currentRace.verify_cmd}
                      </code>
                    </>
                  )}
                  <span className="text-zinc-700">·</span>
                  <span className="text-zinc-500">
                    {formatRelativeTime(currentRace.created_at)}
                  </span>
                </div>

                {currentRace.winner_wt_id && (
                  <span className="inline-flex items-center gap-1 rounded bg-amber-500/[0.12] px-2 py-0.5 text-[11px] font-medium text-amber-300">
                    <Trophy className="h-3 w-3" />
                    已选定优胜方案
                  </span>
                )}
              </div>

              <p className="mt-2 text-[12.5px] leading-relaxed text-zinc-200">
                {currentRace.prompt_text}
              </p>

              {lastPickResult && lastPickResult.race.id === currentRace.id && (
                <div className="mt-2.5 rounded-md border border-emerald-500/25 bg-emerald-500/[0.08] px-3 py-1.5 text-xs text-emerald-200">
                  已合并优胜分支至基线，Commit:{' '}
                  <code className="font-mono font-semibold">
                    {shortHash(lastPickResult.merged_commit)}
                  </code>
                  ，并按 PGID 清理归档了 {lastPickResult.archived_worktree_ids.length} 个淘汰 Worktree。
                </div>
              )}
            </section>

            {/* 参赛者并排精密成绩单 */}
            <div className="grid grid-cols-1 gap-3.5 lg:grid-cols-3">
              {currentRace.entries.map((entry) => {
                const kindMeta = getAgentKindMeta(entry.agent_kind);
                const stateMeta = getAgentStateMeta(entry.state);
                const verifyMeta = getVerifyStatusMeta(entry.verify_status);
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
                    className={`flex flex-col overflow-hidden rounded-lg border transition ${
                      isWinner
                        ? 'border-amber-500/40 bg-[#15181e]'
                        : isLoser
                          ? 'border-white/[0.05] bg-[#12141a]/70 opacity-65'
                          : 'border-white/[0.065] bg-[#14171d] hover:border-white/[0.13]'
                    }`}
                  >
                    {/* 顶部细微色条（仅优胜者或通过门禁时显示 2px 精致识别线） */}
                    <div
                      className={`h-[2px] w-full ${
                        isWinner
                          ? 'bg-amber-400'
                          : entry.verify_status === 'passed'
                            ? 'bg-emerald-400/70'
                            : entry.verify_status === 'failed'
                              ? 'bg-rose-400/70'
                              : 'bg-white/[0.06]'
                      }`}
                    />

                    {/* 卡片头部 */}
                    <div className="flex items-start justify-between gap-2 px-4 pt-3.5 pb-3">
                      <div className="min-w-0">
                        <div className="flex items-center gap-2">
                          <span className="relative flex h-2 w-2 shrink-0">
                            {stateMeta.pulse && (
                              <span
                                className={`keel-pulse-ring absolute inline-flex h-full w-full rounded-full ${stateMeta.dotClass}`}
                              />
                            )}
                            <span
                              className={`relative inline-flex h-2 w-2 rounded-full ${stateMeta.dotClass}`}
                            />
                          </span>
                          <span className="text-[13px] font-semibold text-zinc-100">
                            {kindMeta.label}
                          </span>
                          {isWinner && (
                            <span className="inline-flex items-center gap-1 rounded bg-amber-500/15 px-1.5 py-0.5 text-[10px] font-medium text-amber-300">
                              <Trophy className="h-2.5 w-2.5" />
                              胜出
                            </span>
                          )}
                        </div>
                        <div className="mt-0.5 pl-4 font-mono text-[10.5px] text-zinc-500">
                          {entry.worktree_id}
                        </div>
                      </div>

                      <span className={`text-[11px] font-medium ${stateMeta.textClass}`}>
                        {stateMeta.label}
                      </span>
                    </div>

                    {/* 精密规格键值表（去嵌套盒化） */}
                    <div className="divide-y divide-white/[0.055] border-y border-white/[0.06] bg-[#101216]/70 px-4 text-xs">
                      {/* 验收门禁行 */}
                      <div className="py-2.5">
                        <div className="flex items-center justify-between gap-2">
                          <span className="inline-flex items-center gap-1.5 text-zinc-400">
                            {entry.verify_status === 'passed' ? (
                              <CheckCircle2 className="h-3.5 w-3.5 text-emerald-400" />
                            ) : entry.verify_status === 'failed' ? (
                              <XCircle className="h-3.5 w-3.5 text-rose-400" />
                            ) : (
                              <Clock className="h-3.5 w-3.5 text-amber-400" />
                            )}
                            验收门禁
                          </span>
                          <span
                            className={`rounded border px-1.5 py-0.5 font-mono text-[10px] font-semibold ${verifyMeta.badgeClass}`}
                          >
                            {verifyMeta.shortLabel}
                          </span>
                        </div>

                        {entry.verify_output && (
                          <div className="mt-1.5">
                            <button
                              type="button"
                              onClick={() =>
                                setExpandedLogs((prev) => ({
                                  ...prev,
                                  [entry.worktree_id]: !prev[entry.worktree_id],
                                }))
                              }
                              className="inline-flex items-center gap-1 text-[11px] text-zinc-500 hover:text-zinc-200"
                            >
                              {logExpanded ? (
                                <ChevronDown className="h-3 w-3" />
                              ) : (
                                <ChevronRight className="h-3 w-3" />
                              )}
                              <span>{logExpanded ? '收起门禁输出' : '查看门禁输出'}</span>
                            </button>
                            {logExpanded && (
                              <pre className="mt-1.5 max-h-36 overflow-auto rounded border border-white/[0.06] bg-[#0b0c0f] p-2 font-mono text-[10px] leading-relaxed text-zinc-300">
                                {entry.verify_output}
                              </pre>
                            )}
                          </div>
                        )}
                      </div>

                      {/* 耗时 */}
                      <div className="flex items-center justify-between py-2">
                        <span className="text-zinc-500">执行耗时</span>
                        <span className="font-mono font-medium text-zinc-200">
                          {formatDuration(entry.duration_ms)}
                        </span>
                      </div>

                      {/* 峰值 RSS */}
                      <div className="flex items-center justify-between py-2">
                        <span className="text-zinc-500">峰值内存 RSS</span>
                        <div className="flex items-center gap-1.5 font-mono">
                          {isLowestRss && (
                            <span className="rounded bg-sky-500/[0.12] px-1.5 py-0.5 text-[9.5px] font-medium text-sky-300">
                              最省内存
                            </span>
                          )}
                          <span className="font-medium text-zinc-200">
                            {formatBytes(entry.peak_rss_bytes)}
                          </span>
                        </div>
                      </div>

                      {/* 代码变更 */}
                      <div className="flex items-center justify-between py-2">
                        <span className="text-zinc-500">变更规模</span>
                        <span className="font-mono text-[11.5px]">
                          <span className="text-zinc-300">{entry.files_changed} 文件</span>
                          <span className="ml-2 text-emerald-400">+{entry.lines_added}</span>
                          <span className="ml-1 text-rose-400">-{entry.lines_deleted}</span>
                        </span>
                      </div>

                      {/* USD 费用与 Token */}
                      <div className="py-2">
                        <div className="flex items-center justify-between">
                          <span className="text-zinc-500">估算成本</span>
                          <div className="flex items-center gap-1.5 font-mono">
                            {isCheapest && (
                              <span className="rounded bg-emerald-500/[0.12] px-1.5 py-0.5 text-[9.5px] font-medium text-emerald-300">
                                最省费用
                              </span>
                            )}
                            <span className="font-semibold text-emerald-300">
                              {formatUsd(entry.estimated_cost_usd)}
                            </span>
                          </div>
                        </div>
                        <div className="mt-1 flex items-center justify-end gap-2.5 font-mono text-[10px] text-zinc-500">
                          <span>In {formatTokens(inTok)}</span>
                          <span>Out {formatTokens(outTok)}</span>
                          <span>Cache {formatTokens(cacheTok)}</span>
                        </div>
                      </div>
                    </div>

                    {/* 底部操作区 */}
                    <div className="mt-auto space-y-2 p-3.5">
                      <div className="grid grid-cols-3 gap-1">
                        <button
                          type="button"
                          disabled={isVerifying || isLoser}
                          onClick={() =>
                            void handleRunVerify(currentRace.id, entry.worktree_id)
                          }
                          className="inline-flex items-center justify-center gap-1 rounded-md px-2 py-1.5 text-[11px] text-zinc-300 transition hover:bg-white/[0.06] hover:text-white disabled:opacity-35"
                        >
                          <Play className="h-3 w-3 text-zinc-400" />
                          重跑
                        </button>
                        <button
                          type="button"
                          disabled={isLoser}
                          onClick={() => onOpenDiff(entry.worktree_id)}
                          className="inline-flex items-center justify-center gap-1 rounded-md px-2 py-1.5 text-[11px] text-zinc-300 transition hover:bg-white/[0.06] hover:text-white disabled:opacity-35"
                        >
                          <GitCompare className="h-3 w-3 text-zinc-400" />
                          Diff
                        </button>
                        <button
                          type="button"
                          disabled={isLoser}
                          onClick={() =>
                            onFocusTerminal(entry.worktree_id, entry.session_id)
                          }
                          className="inline-flex items-center justify-center gap-1 rounded-md px-2 py-1.5 text-[11px] text-zinc-300 transition hover:bg-white/[0.06] hover:text-white disabled:opacity-35"
                        >
                          <Terminal className="h-3 w-3 text-zinc-400" />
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
                          className={`inline-flex w-full items-center justify-center gap-1.5 rounded-md border px-3 py-1.5 text-[11.5px] font-medium transition disabled:opacity-45 ${
                            entry.verify_status === 'passed'
                              ? 'border-emerald-500/35 bg-emerald-500/15 text-emerald-100 hover:bg-emerald-500/25'
                              : 'border-white/[0.1] bg-white/[0.04] text-zinc-200 hover:bg-white/[0.08]'
                          }`}
                        >
                          <Award className="h-3.5 w-3.5" />
                          {isPicking
                            ? '正在合并并归档...'
                            : '采纳此方案并清理其余 Worktree'}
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
