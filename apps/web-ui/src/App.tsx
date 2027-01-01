// Keel Web UI 主应用容器：顶部导航栏、安全/内存实时徽章、全局事件订阅与三视图路由
import { useCallback, useEffect, useMemo, useState } from 'react';
import {
  Activity,
  BellRing,
  Coins,
  Cpu,
  GitCompare,
  KanbanSquare,
  Layers,
  Moon,
  ShieldCheck,
  Trophy,
} from 'lucide-react';
import { DiffViewer } from './features/diff-review/DiffViewer';
import { WorkspaceBoard } from './features/kanban/WorkspaceBoard';
import { RaceCompareBoard } from './features/race-compare/RaceCompareBoard';
import { keelBridge, type UiToastMessage } from './lib/bridge';
import {
  countListeningPorts,
  formatBytes,
  formatTokens,
  formatUptime,
  formatUsd,
} from './lib/format';
import type {
  AgentKind,
  AgentState,
  ConflictRadarReport,
  CostSummary,
  DaemonInfo,
  GlobalMemorySummary,
  PermissionDecision,
  PermissionRequest,
  PickWinnerResponse,
  ProcessMetrics,
  RaceGroup,
  Repo,
  SessionCostUsage,
  SyncStrategy,
  ViewTab,
  WorktreeListItem,
  WorktreeSyncResult,
} from './lib/types';

export function App() {
  const [activeTab, setActiveTab] = useState<ViewTab>('kanban');
  const [daemonInfo, setDaemonInfo] = useState<DaemonInfo | null>(null);
  const [repos, setRepos] = useState<Repo[]>([]);
  const [worktrees, setWorktrees] = useState<WorktreeListItem[]>([]);
  const [memorySummary, setMemorySummary] = useState<GlobalMemorySummary | null>(null);
  const [costSummary, setCostSummary] = useState<CostSummary | null>(null);
  const [conflictReports, setConflictReports] = useState<ConflictRadarReport[]>([]);
  const [races, setRaces] = useState<RaceGroup[]>([]);
  const [pendingPermissions, setPendingPermissions] = useState<PermissionRequest[]>(
    () => keelBridge.getInitialPendingPermissions(),
  );

  const [selectedDiffWorktreeId, setSelectedDiffWorktreeId] = useState<string>('');
  const [selectedRaceId, setSelectedRaceId] = useState<string>('');
  const [loadingBoard, setLoadingBoard] = useState(false);
  const [loadingRaces, setLoadingRaces] = useState(false);
  const [suspendingIdle, setSuspendingIdle] = useState(false);
  const [queueVersion, setQueueVersion] = useState(0);
  const [toasts, setToasts] = useState<UiToastMessage[]>([]);

  const loadWorkspaceSnapshot = useCallback(async () => {
    setLoadingBoard(true);
    try {
      const [info, repoResp, wtResp, memResp, costResp, radarResp] = await Promise.all([
        keelBridge.call<DaemonInfo>('daemon.info'),
        keelBridge.call<{ repos: Repo[] }>('repo.list'),
        keelBridge.call<{ worktrees: WorktreeListItem[] }>('worktree.list', {
          include_archived: false,
        }),
        keelBridge.call<GlobalMemorySummary>('memory.summary'),
        keelBridge.call<CostSummary>('cost.summary'),
        keelBridge.call<{ reports: ConflictRadarReport[] }>('worktree.conflict_radar'),
      ]);
      setDaemonInfo(info);
      setRepos(repoResp.repos);
      setWorktrees(wtResp.worktrees);
      setMemorySummary(memResp);
      setCostSummary(costResp);
      setConflictReports(radarResp.reports);
      setSelectedDiffWorktreeId((prev) =>
        wtResp.worktrees.some((w) => w.worktree.id === prev)
          ? prev
          : wtResp.worktrees[0]?.worktree.id ?? '',
      );
    } catch (err) {
      keelBridge.notifyToast({
        title: '加载工作区状态失败',
        detail: err instanceof Error ? err.message : String(err),
        tone: 'error',
      });
    } finally {
      setLoadingBoard(false);
    }
  }, []);

  const loadRacesSnapshot = useCallback(async () => {
    setLoadingRaces(true);
    try {
      const resp = await keelBridge.call<{ races: RaceGroup[] }>('compare.status');
      setRaces(resp.races);
      setSelectedRaceId((prev) =>
        resp.races.some((r) => r.id === prev) ? prev : resp.races[0]?.id ?? '',
      );
    } catch (err) {
      keelBridge.notifyToast({
        title: '加载赛马数据失败',
        detail: err instanceof Error ? err.message : String(err),
        tone: 'error',
      });
    } finally {
      setLoadingRaces(false);
    }
  }, []);

  useEffect(() => {
    void loadWorkspaceSnapshot();
    void loadRacesSnapshot();
  }, [loadWorkspaceSnapshot, loadRacesSnapshot]);

  // 订阅 Toast 通知
  useEffect(() => {
    return keelBridge.subscribeToast((toast) => {
      setToasts((prev) => [...prev.slice(-3), toast]);
      window.setTimeout(() => {
        setToasts((prev) => prev.filter((t) => t.id !== toast.id));
      }, 3600);
    });
  }, []);

  // 订阅来自原生 Swift 壳的导航事件
  useEffect(() => {
    return keelBridge.subscribeNavigate((msg) => {
      setActiveTab(msg.view);
      if (msg.worktree_id) {
        setSelectedDiffWorktreeId(msg.worktree_id);
      }
      if (msg.race_id) {
        setSelectedRaceId(msg.race_id);
      }
    });
  }, []);

  // 订阅 Daemon 服务端实时 Push 事件
  useEffect(() => {
    return keelBridge.subscribeEvent((method, params) => {
      if (!params || typeof params !== 'object') return;
      const p = params as Record<string, unknown>;

      switch (method) {
        case 'event.agent_state': {
          const sessionId = String(p.session_id ?? '');
          const nextState = p.state as AgentState | undefined;
          if (!sessionId || !nextState) return;
          setWorktrees((prev) =>
            prev.map((item) =>
              item.session?.id === sessionId
                ? {
                    ...item,
                    session: {
                      ...item.session,
                      state: nextState,
                      updated_at: Date.now(),
                    },
                  }
                : item,
            ),
          );
          break;
        }
        case 'event.process_metrics': {
          const metrics = params as ProcessMetrics;
          setWorktrees((prev) =>
            prev.map((item) =>
              item.worktree.id === metrics.worktree_id
                ? { ...item, metrics }
                : item,
            ),
          );
          break;
        }
        case 'event.global_memory': {
          setMemorySummary(params as GlobalMemorySummary);
          break;
        }
        case 'event.git_changed': {
          void keelBridge
            .call<{ reports: ConflictRadarReport[] }>('worktree.conflict_radar')
            .then((resp) => setConflictReports(resp.reports))
            .catch(() => {});
          break;
        }
        case 'event.permission_requested': {
          const req = params as PermissionRequest;
          setPendingPermissions((prev) =>
            prev.some((x) => x.request_id === req.request_id)
              ? prev
              : [req, ...prev],
          );
          break;
        }
        case 'event.race_updated': {
          const updatedRace = (p.race as RaceGroup | undefined) ?? (params as RaceGroup);
          if (updatedRace?.id) {
            setRaces((prev) => {
              const exists = prev.some((r) => r.id === updatedRace.id);
              return exists
                ? prev.map((r) => (r.id === updatedRace.id ? updatedRace : r))
                : [updatedRace, ...prev];
            });
          }
          break;
        }
        case 'event.queue_updated': {
          const sessionId = String(p.session_id ?? '');
          const pendingCount = Number(p.pending_count ?? 0);
          if (sessionId) {
            setWorktrees((prev) =>
              prev.map((item) =>
                item.session?.id === sessionId
                  ? { ...item, queued_prompts_count: pendingCount }
                  : item,
              ),
            );
            setQueueVersion((v) => v + 1);
          }
          break;
        }
        case 'event.cost_updated': {
          const usage = params as SessionCostUsage;
          if (!usage?.session_id) break;
          setWorktrees((prev) =>
            prev.map((item) =>
              item.session?.id === usage.session_id ||
              item.worktree.id === usage.worktree_id
                ? { ...item, cost: usage }
                : item,
            ),
          );
          setCostSummary((prev) => {
            const existing = prev?.sessions ?? [];
            const nextSessions = existing.some((s) => s.session_id === usage.session_id)
              ? existing.map((s) => (s.session_id === usage.session_id ? usage : s))
              : [usage, ...existing];
            let totalUsd = 0;
            let totalIn = 0;
            let totalOut = 0;
            let totalCache = 0;
            for (const s of nextSessions) {
              totalUsd += s.estimated_cost_usd;
              totalIn += s.input_tokens;
              totalOut += s.output_tokens;
              totalCache += s.cache_read_tokens;
            }
            return {
              total_cost_usd: Math.round(totalUsd * 1_000_000) / 1_000_000,
              total_input_tokens: totalIn,
              total_output_tokens: totalOut,
              total_cache_read_tokens: totalCache,
              sessions: nextSessions,
              sampled_at: Date.now(),
            };
          });
          break;
        }
      }
    });
  }, []);

  const handleSuspendSession = async (sessionId: string) => {
    await keelBridge.call('session.suspend', { session_id: sessionId });
    await loadWorkspaceSnapshot();
    keelBridge.notifyToast({ title: '已软休眠会话并回收子进程内存', tone: 'info' });
  };

  const handleResumeSession = async (sessionId: string) => {
    await keelBridge.call('session.resume', { session_id: sessionId });
    await loadWorkspaceSnapshot();
    keelBridge.notifyToast({ title: '已唤醒 Agent 会话', tone: 'success' });
  };

  const handleSyncWorktreeBase = async (
    worktreeId: string,
    strategy: SyncStrategy = 'rebase',
  ) => {
    try {
      const res = await keelBridge.call<WorktreeSyncResult>('worktree.sync_base', {
        worktree_id: worktreeId,
        strategy,
      });
      await loadWorkspaceSnapshot();
      if (res.synced) {
        if (res.already_up_to_date) {
          keelBridge.notifyToast({
            title: `分支已是最新（${res.base_ref}）`,
            detail: res.message,
            tone: 'info',
          });
        } else {
          keelBridge.notifyToast({
            title: `已安全同步至 ${res.base_ref}`,
            detail: `新 HEAD: ${res.new_head.slice(0, 7)}`,
            tone: 'success',
          });
        }
      } else if (res.conflict_files.length > 0) {
        keelBridge.notifyToast({
          title: '检测到冲突，已自动回滚保持工作区干净',
          detail: `冲突文件: ${res.conflict_files.join(', ')}`,
          tone: 'warning',
        });
      } else {
        keelBridge.notifyToast({
          title: '未执行基准同步',
          detail: res.message,
          tone: 'warning',
        });
      }
    } catch (err) {
      keelBridge.notifyToast({
        title: '同步基准分支失败',
        detail: err instanceof Error ? err.message : String(err),
        tone: 'error',
      });
    }
  };

  const handleRespondPermission = async (
    requestId: string,
    decision: PermissionDecision,
  ) => {
    const resp = await keelBridge.call<{ accepted: boolean }>('permission.respond', {
      request_id: requestId,
      decision,
    });
    if (resp.accepted) {
      setPendingPermissions((prev) =>
        prev.filter((r) => r.request_id !== requestId),
      );
      await loadWorkspaceSnapshot();
      keelBridge.notifyToast({
        title: decision === 'deny' ? '已拒绝工具权限请求' : '已批准权限请求',
        tone: decision === 'deny' ? 'warning' : 'success',
      });
    }
  };

  const handleCreateRace = async (payload: {
    repo_id: string;
    prompt_text: string;
    base_ref: string;
    agents: AgentKind[];
    verify_cmd?: string;
  }) => {
    const resp = await keelBridge.call<{ race: RaceGroup }>('compare.create_race', payload);
    setRaces((prev) => [resp.race, ...prev]);
    setSelectedRaceId(resp.race.id);
    await loadWorkspaceSnapshot();
    keelBridge.notifyToast({
      title: `已发起赛马 ${resp.race.id}`,
      detail: `${payload.agents.length} 路并行 Worktree 正在执行`,
      tone: 'success',
    });
  };

  const handleRunVerify = async (raceId: string, worktreeId?: string) => {
    const resp = await keelBridge.call<{ race: RaceGroup }>('compare.run_verify', {
      race_id: raceId,
      worktree_id: worktreeId,
    });
    setRaces((prev) => prev.map((r) => (r.id === raceId ? resp.race : r)));
  };

  const handlePickWinner = async (
    raceId: string,
    winnerWorktreeId: string,
  ): Promise<PickWinnerResponse> => {
    const resp = await keelBridge.call<PickWinnerResponse>('compare.pick_winner', {
      race_id: raceId,
      winner_worktree_id: winnerWorktreeId,
      archive_losers: true,
    });
    setRaces((prev) => prev.map((r) => (r.id === raceId ? resp.race : r)));
    await loadWorkspaceSnapshot();
    keelBridge.notifyToast({
      title: '已合并优胜分支并归档其余 Worktree',
      tone: 'success',
    });
    return resp;
  };

  const handleOpenDiff = (worktreeId: string) => {
    setSelectedDiffWorktreeId(worktreeId);
    setActiveTab('diff');
  };

  const handleFocusTerminal = (worktreeId: string, sessionId: string | null) => {
    keelBridge.focusTerminal(worktreeId, sessionId);
  };

  const listeningCount = countListeningPorts(daemonInfo?.listening_tcp_ports);
  const daemonRss =
    memorySummary?.daemon_rss_bytes ?? daemonInfo?.daemon_rss_bytes ?? 0;
  const dupMcpCount = memorySummary?.duplicate_mcp_groups.length ?? 0;

  // 统计「待处理」队列（waiting_permission > error > done）
  const attentionItems = useMemo(() => {
    const priorityOf = (state: AgentState): number => {
      if (state === 'waiting_permission') return 100;
      if (state === 'error') return 80;
      if (state === 'done') return 50;
      return 0;
    };

    return worktrees
      .filter((item) => {
        if (item.worktree.status !== 'active') return false;
        const state = item.session?.state;
        return state === 'waiting_permission' || state === 'error' || state === 'done';
      })
      .sort((a, b) => {
        const pa = priorityOf(a.session!.state);
        const pb = priorityOf(b.session!.state);
        if (pa !== pb) return pb - pa;
        return (b.session?.updated_at ?? 0) - (a.session?.updated_at ?? 0);
      });
  }, [worktrees]);

  // 安全可休眠会话（idle 或 done 且无监听端口）
  const idleSuspendSummary = useMemo(() => {
    const candidates = worktrees.filter(
      (item) =>
        item.worktree.status === 'active' &&
        item.session !== null &&
        (item.session.state === 'idle' || item.session.state === 'done'),
    );
    const safeTargets = candidates.filter(
      (item) => (item.metrics?.listening_ports.length ?? 0) === 0,
    );
    return {
      safeTargets,
      skippedPortCount: candidates.length - safeTargets.length,
    };
  }, [worktrees]);

  const handleJumpAttention = () => {
    const top = attentionItems[0];
    if (top?.session?.state === 'done') {
      setSelectedDiffWorktreeId(top.worktree.id);
      setActiveTab('diff');
      return;
    }
    setActiveTab('kanban');
  };

  const handleSuspendAllIdle = async () => {
    if (suspendingIdle) return;
    const { safeTargets, skippedPortCount } = idleSuspendSummary;
    if (safeTargets.length === 0) {
      keelBridge.notifyToast({
        title:
          skippedPortCount > 0
            ? '未休眠任何会话（已跳过监听端口的 Dev Server）'
            : '暂无可安全休眠的空闲会话',
        detail:
          skippedPortCount > 0
            ? `已保护 ${skippedPortCount} 个存在监听端口的会话`
            : undefined,
        tone: 'info',
      });
      return;
    }

    setSuspendingIdle(true);
    let suspendedCount = 0;
    let blockedCount = skippedPortCount;
    let failedCount = 0;

    try {
      for (const item of safeTargets) {
        if (!item.session) continue;
        try {
          const res = await keelBridge.call<{ suspended?: boolean }>(
            'session.suspend',
            { session_id: item.session.id, force: false },
          );
          if (res.suspended === false) {
            blockedCount += 1;
          } else {
            suspendedCount += 1;
          }
        } catch {
          failedCount += 1;
        }
      }
      await loadWorkspaceSnapshot();
      keelBridge.notifyToast({
        title: `已安全休眠 ${suspendedCount} 个空闲会话`,
        detail:
          blockedCount > 0
            ? `已跳过 ${blockedCount} 个监听端口的 Dev Server 会话${failedCount > 0 ? ` · ${failedCount} 个失败` : ''}`
            : failedCount > 0
              ? `${failedCount} 个会话休眠失败`
              : undefined,
        tone: failedCount > 0 ? 'warning' : 'success',
      });
    } finally {
      setSuspendingIdle(false);
    }
  };

  return (
    <div className="flex h-screen flex-col overflow-hidden bg-[#09090b] text-zinc-100">
      {/* 顶部紧凑工业风导航栏 */}
      <header className="flex shrink-0 flex-wrap items-center justify-between gap-3 border-b border-zinc-800/90 bg-zinc-950/90 px-5 py-2.5 backdrop-blur">
        <div className="flex items-center gap-4">
          {/* Keel 品牌标识 */}
          <div className="flex items-center gap-2">
            <div className="flex h-7 w-7 items-center justify-center rounded-lg border border-emerald-500/40 bg-emerald-500/15 font-mono text-xs font-bold text-emerald-300">
              K
            </div>
            <div>
              <div className="flex items-center gap-1.5">
                <span className="text-sm font-semibold tracking-tight text-zinc-100">
                  Keel
                </span>
                {daemonInfo && (
                  <span className="font-mono text-[10px] text-zinc-500">
                    v{daemonInfo.version}
                  </span>
                )}
              </div>
            </div>
          </div>

          {/* 三个核心视图 Tab */}
          <nav className="flex items-center rounded-xl border border-zinc-800/90 bg-zinc-900/70 p-0.5">
            <button
              type="button"
              onClick={() => setActiveTab('kanban')}
              className={`inline-flex items-center gap-1.5 rounded-lg px-3 py-1.5 text-xs font-medium transition ${
                activeTab === 'kanban'
                  ? 'bg-zinc-800 text-zinc-100 shadow-sm'
                  : 'text-zinc-400 hover:text-zinc-200'
              }`}
            >
              <KanbanSquare className="h-3.5 w-3.5 text-emerald-400" />
              工作区看板
              {pendingPermissions.length > 0 && (
                <span className="rounded-full bg-amber-500/25 px-1.5 py-0.2 font-mono text-[10px] text-amber-300">
                  {pendingPermissions.length}
                </span>
              )}
            </button>

            <button
              type="button"
              onClick={() => setActiveTab('diff')}
              className={`inline-flex items-center gap-1.5 rounded-lg px-3 py-1.5 text-xs font-medium transition ${
                activeTab === 'diff'
                  ? 'bg-zinc-800 text-zinc-100 shadow-sm'
                  : 'text-zinc-400 hover:text-zinc-200'
              }`}
            >
              <GitCompare className="h-3.5 w-3.5 text-rose-400" />
              红笔 Diff 审阅
            </button>

            <button
              type="button"
              onClick={() => setActiveTab('race')}
              className={`inline-flex items-center gap-1.5 rounded-lg px-3 py-1.5 text-xs font-medium transition ${
                activeTab === 'race'
                  ? 'bg-zinc-800 text-zinc-100 shadow-sm'
                  : 'text-zinc-400 hover:text-zinc-200'
              }`}
            >
              <Trophy className="h-3.5 w-3.5 text-amber-400" />
              多 Agent 赛马评审台
            </button>
          </nav>
        </div>

        {/* 右侧：待处理队列 + 一键休眠空闲 + 演示模式徽章 + 实时安全与内存徽章 */}
        <div className="flex flex-wrap items-center gap-2">
          {/* 待处理 (N) 徽章按钮 */}
          <button
            type="button"
            onClick={handleJumpAttention}
            className={`inline-flex items-center gap-1.5 rounded-lg border px-2.5 py-1 text-[11px] font-medium transition ${
              attentionItems.length > 0
                ? 'border-amber-500/45 bg-amber-500/15 text-amber-200 hover:bg-amber-500/25'
                : 'border-zinc-800 bg-zinc-900/90 text-zinc-400 hover:text-zinc-200'
            }`}
            title="查看待审批 / 异常 / 已完成待审的工作区"
          >
            <BellRing
              className={`h-3.5 w-3.5 ${
                attentionItems.length > 0 ? 'text-amber-400' : 'text-zinc-500'
              }`}
            />
            待处理 ({attentionItems.length})
          </button>

          {/* 一键安全休眠空闲按钮 */}
          <button
            type="button"
            onClick={() => void handleSuspendAllIdle()}
            disabled={suspendingIdle}
            className="inline-flex items-center gap-1.5 rounded-lg border border-sky-500/35 bg-sky-500/10 px-2.5 py-1 text-[11px] font-medium text-sky-200 transition hover:bg-sky-500/20 disabled:opacity-50"
            title="批量软休眠无监听端口的 idle / done 会话并释放内存"
          >
            <Moon className="h-3.5 w-3.5 text-sky-400" />
            {suspendingIdle ? '休眠中...' : '休眠空闲'}
          </button>

          {keelBridge.isMockMode && (
            <span
              className="inline-flex items-center gap-1.5 rounded-lg border border-sky-500/30 bg-sky-500/10 px-2.5 py-1 text-[11px] text-sky-200"
              title="当前未检测到 WKWebView 原生桥接，已自动启用可交互本地 Mock 引擎"
            >
              <Activity className="h-3 w-3 text-sky-400" />
              演示模式（Mock）
            </span>
          )}

          {/* 0 监听端口安全徽章 */}
          <span
            className={`inline-flex items-center gap-1.5 rounded-lg border px-2.5 py-1 font-mono text-[11px] ${
              listeningCount === 0
                ? 'border-emerald-500/30 bg-emerald-500/10 text-emerald-300'
                : 'border-rose-500/40 bg-rose-500/15 text-rose-300'
            }`}
            title={
              daemonInfo
                ? `UDS: ${daemonInfo.socket_path} | PID ${daemonInfo.pid} | 运行 ${formatUptime(daemonInfo.uptime_sec)}`
                : 'UDS 零监听端口安全模式'
            }
          >
            <ShieldCheck className="h-3.5 w-3.5" />
            {listeningCount} 监听端口
          </span>

          {/* Daemon RSS */}
          <span className="inline-flex items-center gap-1.5 rounded-lg border border-zinc-800 bg-zinc-900/90 px-2.5 py-1 font-mono text-[11px] text-zinc-300">
            <Cpu className="h-3.5 w-3.5 text-zinc-400" />
            Daemon RSS {formatBytes(daemonRss)}
          </span>

          {/* 全局实时 USD 费用胶囊 */}
          <button
            type="button"
            onClick={() => setActiveTab('kanban')}
            className="inline-flex items-center gap-1.5 rounded-lg border border-emerald-500/35 bg-emerald-500/10 px-2.5 py-1 font-mono text-[11px] text-emerald-200 transition hover:bg-emerald-500/20"
            title={
              costSummary
                ? `累计费用 ${formatUsd(costSummary.total_cost_usd)} | In ${formatTokens(costSummary.total_input_tokens)} · Out ${formatTokens(costSummary.total_output_tokens)} · Cache ${formatTokens(costSummary.total_cache_read_tokens)}`
                : '实时 Token / USD 成本账单'
            }
          >
            <Coins className="h-3.5 w-3.5 text-emerald-400" />
            总费用 {formatUsd(costSummary?.total_cost_usd ?? 0)}
          </button>

          {/* 重复 MCP 告警数 */}
          <button
            type="button"
            onClick={() => setActiveTab('kanban')}
            className={`inline-flex items-center gap-1.5 rounded-lg border px-2.5 py-1 font-mono text-[11px] transition ${
              dupMcpCount > 0
                ? 'border-amber-500/35 bg-amber-500/12 text-amber-200 hover:bg-amber-500/20'
                : 'border-zinc-800 bg-zinc-900/90 text-zinc-400'
            }`}
            title="跨 Worktree 重复拉起的 MCP Server 组数"
          >
            <Layers className="h-3.5 w-3.5" />
            重复 MCP {dupMcpCount}
          </button>
        </div>
      </header>

      {/* 主视图区域 */}
      <main className="min-h-0 flex-1 overflow-hidden">
        {activeTab === 'kanban' && (
          <WorkspaceBoard
            repos={repos}
            worktrees={worktrees}
            memorySummary={memorySummary}
            costSummary={costSummary}
            conflictReports={conflictReports}
            pendingPermissions={pendingPermissions}
            loading={loadingBoard}
            queueVersion={queueVersion}
            onRefresh={() => void loadWorkspaceSnapshot()}
            onSuspendSession={handleSuspendSession}
            onResumeSession={handleResumeSession}
            onSyncWorktreeBase={handleSyncWorktreeBase}
            onRespondPermission={handleRespondPermission}
            onOpenDiff={handleOpenDiff}
            onFocusTerminal={handleFocusTerminal}
          />
        )}

        {activeTab === 'diff' && (
          <DiffViewer
            worktrees={worktrees}
            selectedWorktreeId={selectedDiffWorktreeId}
            onSelectWorktree={setSelectedDiffWorktreeId}
            onFocusTerminal={handleFocusTerminal}
          />
        )}

        {activeTab === 'race' && (
          <RaceCompareBoard
            repos={repos}
            races={races}
            selectedRaceId={selectedRaceId}
            loading={loadingRaces}
            onSelectRace={setSelectedRaceId}
            onRefresh={() => void loadRacesSnapshot()}
            onCreateRace={handleCreateRace}
            onRunVerify={handleRunVerify}
            onPickWinner={handlePickWinner}
            onOpenDiff={handleOpenDiff}
            onFocusTerminal={handleFocusTerminal}
          />
        )}
      </main>

      {/* 右下角轻量 Toast 通知 */}
      {toasts.length > 0 && (
        <div className="pointer-events-none fixed right-4 bottom-4 z-50 flex flex-col gap-2">
          {toasts.map((toast) => {
            const cls =
              toast.tone === 'success'
                ? 'border-emerald-500/40 bg-emerald-950/90 text-emerald-100'
                : toast.tone === 'warning'
                  ? 'border-amber-500/40 bg-amber-950/90 text-amber-100'
                  : toast.tone === 'error'
                    ? 'border-rose-500/40 bg-rose-950/90 text-rose-100'
                    : 'border-zinc-700 bg-zinc-900/95 text-zinc-100';
            return (
              <div
                key={toast.id}
                className={`max-w-xs rounded-xl border px-3.5 py-2.5 text-xs shadow-xl backdrop-blur ${cls}`}
              >
                <div className="font-medium">{toast.title}</div>
                {toast.detail && (
                  <div className="mt-0.5 font-mono text-[11px] opacity-80">
                    {toast.detail}
                  </div>
                )}
              </div>
            );
          })}
        </div>
      )}
    </div>
  );
}

export default App;
