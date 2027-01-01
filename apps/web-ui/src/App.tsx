// Keel Web UI 主应用容器：顶部导航栏、安全/内存实时徽章、全局事件订阅与四视图路由
import { useCallback, useEffect, useMemo, useState } from 'react';
import {
  Activity,
  BellRing,
  Bot,
  Check,
  Chrome,
  Coins,
  Copy,
  Cpu,
  GitCompare,
  KanbanSquare,
  Layers,
  Moon,
  Power,
  ShieldAlert,
  ShieldCheck,
  Trophy,
  X,
} from 'lucide-react';
import { DiffViewer } from './features/diff-review/DiffViewer';
import { WorkspaceBoard } from './features/kanban/WorkspaceBoard';
import { PersonalAgentView } from './features/personal-agent/PersonalAgentView';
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
  BotMessage,
  ChannelMessageEvent,
  ConflictRadarReport,
  CostSummary,
  DaemonInfo,
  DiveExecutorStatus,
  ExtensionGatewayStatus,
  ExtensionGatewayToggleResult,
  GlobalMemorySummary,
  PatrolRunResult,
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
  const [agentEventVersion, setAgentEventVersion] = useState(0);
  const [latestDiveStatus, setLatestDiveStatus] =
    useState<DiveExecutorStatus | null>(null);
  const [toasts, setToasts] = useState<UiToastMessage[]>([]);

  // Chrome Design Mode 按需网关状态与配对面板
  const [extensionStatus, setExtensionStatus] = useState<ExtensionGatewayStatus>({
    enabled: false,
    listen_addr: null,
    pairing_token_active: false,
  });
  const [extensionPairingToken, setExtensionPairingToken] = useState<string | null>(null);
  const [pairingModalOpen, setPairingModalOpen] = useState(false);
  const [togglingExtension, setTogglingExtension] = useState(false);
  const [copiedKey, setCopiedKey] = useState<'addr' | 'token' | 'all' | null>(null);

  const loadWorkspaceSnapshot = useCallback(async () => {
    setLoadingBoard(true);
    try {
      const [info, repoResp, wtResp, memResp, costResp, radarResp, extResp] =
        await Promise.all([
          keelBridge.call<DaemonInfo>('daemon.info'),
          keelBridge.call<{ repos: Repo[] }>('repo.list'),
          keelBridge.call<{ worktrees: WorktreeListItem[] }>('worktree.list', {
            include_archived: false,
          }),
          keelBridge.call<GlobalMemorySummary>('memory.summary'),
          keelBridge.call<CostSummary>('cost.summary'),
          keelBridge.call<{ reports: ConflictRadarReport[] }>(
            'worktree.conflict_radar',
          ),
          keelBridge.call<ExtensionGatewayStatus>('extension.status'),
        ]);
      setDaemonInfo(info);
      setRepos(repoResp.repos);
      setWorktrees(wtResp.worktrees);
      setMemorySummary(memResp);
      setCostSummary(costResp);
      setConflictReports(radarResp.reports);
      setExtensionStatus(extResp);
      if (!extResp.enabled) {
        setExtensionPairingToken(null);
      }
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
        case 'event.design_context_received': {
          const selector = String(p.selector ?? '');
          const wtId = String(p.worktree_id ?? '');
          keelBridge.notifyToast({
            title: '已注入 Chrome Design Mode 页面上下文',
            detail: `${selector}${wtId ? ` → ${wtId}` : ''}`,
            tone: 'success',
          });
          break;
        }
        case 'event.bot_message': {
          const botMsg = params as BotMessage;
          setAgentEventVersion((v) => v + 1);
          if (botMsg.role === 'assistant') {
            const sourceLabel =
              botMsg.source === 'floating_bar'
                ? '浮动栏'
                : botMsg.source === 'telegram'
                  ? 'Telegram'
                  : botMsg.source === 'feishu'
                    ? '飞书'
                    : botMsg.source === 'patrol'
                      ? '定时巡逻'
                      : botMsg.source === 'cli'
                        ? 'CLI'
                        : '应用';
            const preview = botMsg.content.split('\n')[0]?.slice(0, 48) ?? '';
            keelBridge.notifyToast({
              title: `Personal Bot 新回复（${sourceLabel}）`,
              detail: preview || undefined,
              tone: 'info',
            });
          }
          break;
        }
        case 'event.patrol_completed': {
          const patrolRes = params as PatrolRunResult;
          setAgentEventVersion((v) => v + 1);
          keelBridge.notifyToast({
            title: `定时巡逻完成：${patrolRes.patrol?.name ?? '巡检任务'}`,
            detail: `调用 ${patrolRes.tool_calls_count ?? 0} 个工具 · 通知 ${patrolRes.notified_channels ?? 0} 个通道`,
            tone: 'success',
          });
          break;
        }
        case 'event.channel_message': {
          const chanEvent = params as ChannelMessageEvent;
          setAgentEventVersion((v) => v + 1);
          keelBridge.notifyToast({
            title: `远程通道消息：${chanEvent.channel_name || chanEvent.kind}`,
            detail: chanEvent.inbound_text?.slice(0, 48) || undefined,
            tone: 'info',
          });
          break;
        }
        case 'event.dive_status_updated': {
          const diveSt = params as DiveExecutorStatus;
          setLatestDiveStatus(diveSt);
          setAgentEventVersion((v) => v + 1);
          keelBridge.notifyToast({
            title: diveSt.is_aborted
              ? '⛔ KeelDive 已进入急停锁定状态'
              : diveSt.connected
                ? 'KeelDive 桌面执行端状态已更新'
                : 'KeelDive 桌面执行端已离线',
            detail: `AX ${diveSt.accessibility_granted ? '已授权' : '未授权'} · 隐私黑名单 ${diveSt.privacy_blacklist_count} 项`,
            tone: diveSt.is_aborted ? 'error' : diveSt.connected ? 'success' : 'warning',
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

  const handleOpenPairingModal = async () => {
    setPairingModalOpen(true);
    try {
      const st = await keelBridge.call<ExtensionGatewayStatus>('extension.status');
      setExtensionStatus(st);
      if (st.enabled && !extensionPairingToken) {
        const res = await keelBridge.call<ExtensionGatewayToggleResult>('extension.toggle', {
          enabled: true,
        });
        setExtensionStatus({
          enabled: res.enabled,
          listen_addr: res.listen_addr,
          pairing_token_active: Boolean(res.pairing_token),
        });
        setExtensionPairingToken(res.pairing_token ?? null);
      } else if (!st.enabled) {
        setExtensionPairingToken(null);
      }
    } catch {
      // 打开弹窗时忽略后台探测异常，保留界面手动重试
    }
  };

  const handleToggleExtensionGateway = async (enabled: boolean) => {
    if (togglingExtension) return;
    setTogglingExtension(true);
    try {
      const res = await keelBridge.call<ExtensionGatewayToggleResult>('extension.toggle', {
        enabled,
      });
      setExtensionStatus({
        enabled: res.enabled,
        listen_addr: res.listen_addr,
        pairing_token_active: res.enabled && Boolean(res.pairing_token),
      });
      setExtensionPairingToken(res.enabled ? (res.pairing_token ?? null) : null);

      const info = await keelBridge.call<DaemonInfo>('daemon.info');
      setDaemonInfo(info);

      keelBridge.notifyToast({
        title: res.enabled
          ? 'Chrome Design Mode 网关已临时开启'
          : 'Chrome Design Mode 网关已关闭（回归 0 端口）',
        detail: res.enabled ? res.listen_addr ?? undefined : undefined,
        tone: res.enabled ? 'warning' : 'success',
      });
    } catch (err) {
      keelBridge.notifyToast({
        title: '切换 Design Mode 网关失败',
        detail: err instanceof Error ? err.message : String(err),
        tone: 'error',
      });
    } finally {
      setTogglingExtension(false);
    }
  };

  const handleCopyPairingText = async (
    kind: 'addr' | 'token' | 'all',
    text: string,
  ) => {
    if (!text) return;
    try {
      await navigator.clipboard.writeText(text);
      setCopiedKey(kind);
      window.setTimeout(() => {
        setCopiedKey((prev) => (prev === kind ? null : prev));
      }, 1800);
    } catch {
      keelBridge.notifyToast({
        title: '剪贴板写入受限，请手动选中复制',
        tone: 'warning',
      });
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

          {/* 四个核心视图 Tab */}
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

            <button
              type="button"
              onClick={() => setActiveTab('agent')}
              className={`inline-flex items-center gap-1.5 rounded-lg px-3 py-1.5 text-xs font-medium transition ${
                activeTab === 'agent'
                  ? 'bg-zinc-800 text-zinc-100 shadow-sm'
                  : 'text-zinc-400 hover:text-zinc-200'
              }`}
            >
              <Bot className="h-3.5 w-3.5 text-sky-400" />
              Personal Agent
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

          {/* 0 监听端口 / Design Mode 临时端口安全徽章按钮 */}
          <button
            type="button"
            onClick={() => void handleOpenPairingModal()}
            className={`inline-flex items-center gap-1.5 rounded-lg border px-2.5 py-1 font-mono text-[11px] transition ${
              extensionStatus.enabled
                ? 'border-amber-500/45 bg-amber-500/15 text-amber-200 hover:bg-amber-500/25'
                : listeningCount === 0
                  ? 'border-emerald-500/30 bg-emerald-500/10 text-emerald-300 hover:bg-emerald-500/20'
                  : 'border-rose-500/40 bg-rose-500/15 text-rose-300 hover:bg-rose-500/25'
            }`}
            title={
              extensionStatus.enabled
                ? `Design Mode 网关运行中 (${extensionStatus.listen_addr ?? '127.0.0.1'})，点击管理配对或关闭回零`
                : daemonInfo
                  ? `UDS: ${daemonInfo.socket_path} | PID ${daemonInfo.pid} | 运行 ${formatUptime(daemonInfo.uptime_sec)} | 点击开启 Chrome Design Mode 配对`
                  : 'UDS 零监听端口安全模式（点击配置 Chrome Design Mode）'
            }
          >
            {extensionStatus.enabled ? (
              <>
                <Chrome className="h-3.5 w-3.5 text-amber-300" />
                Design Mode · {Math.max(1, listeningCount)} 临时端口
              </>
            ) : listeningCount === 0 ? (
              <>
                <ShieldCheck className="h-3.5 w-3.5" />
                0 监听端口
              </>
            ) : (
              <>
                <ShieldAlert className="h-3.5 w-3.5" />
                {listeningCount} 监听端口
              </>
            )}
          </button>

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

        {activeTab === 'agent' && (
          <PersonalAgentView
            eventVersion={agentEventVersion}
            latestDiveStatus={latestDiveStatus}
            onWorkspaceMutated={() => void loadWorkspaceSnapshot()}
          />
        )}
      </main>

      {/* Chrome Design Mode 配对面板模态框 */}
      {pairingModalOpen && (
        <div
          className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-4 backdrop-blur-sm"
          onClick={() => setPairingModalOpen(false)}
        >
          <div
            className="w-full max-w-lg rounded-2xl border border-zinc-800 bg-zinc-950 p-5 text-zinc-100 shadow-2xl"
            onClick={(e) => e.stopPropagation()}
          >
            <div className="flex items-start justify-between gap-3">
              <div className="flex items-center gap-2.5">
                <div
                  className={`flex h-9 w-9 items-center justify-center rounded-xl border ${
                    extensionStatus.enabled
                      ? 'border-amber-500/40 bg-amber-500/15 text-amber-300'
                      : 'border-emerald-500/35 bg-emerald-500/12 text-emerald-300'
                  }`}
                >
                  <Chrome className="h-4.5 w-4.5" />
                </div>
                <div>
                  <h2 className="text-sm font-semibold text-zinc-100">
                    Chrome Design Mode 配对面板
                  </h2>
                  <p className="mt-0.5 text-[11px] text-zinc-400">
                    零常驻浏览器内存 · 按需临时开放 127.0.0.1 认证网关
                  </p>
                </div>
              </div>

              <button
                type="button"
                onClick={() => setPairingModalOpen(false)}
                className="rounded-lg p-1 text-zinc-400 transition hover:bg-zinc-800 hover:text-zinc-100"
                aria-label="关闭配对面板"
              >
                <X className="h-4 w-4" />
              </button>
            </div>

            <div className="mt-4 flex items-center justify-between rounded-xl border border-zinc-800/90 bg-zinc-900/70 px-3.5 py-2.5">
              <div className="flex items-center gap-2 text-xs">
                <span
                  className={`h-2 w-2 rounded-full ${
                    extensionStatus.enabled ? 'bg-amber-400' : 'bg-emerald-400'
                  }`}
                />
                <span className="font-medium text-zinc-200">
                  {extensionStatus.enabled
                    ? `网关已临时开启（${Math.max(1, listeningCount)} 监听端口）`
                    : '零端口安全模式（0 监听端口）'}
                </span>
              </div>

              <button
                type="button"
                disabled={togglingExtension}
                onClick={() =>
                  void handleToggleExtensionGateway(!extensionStatus.enabled)
                }
                className={`inline-flex items-center gap-1.5 rounded-lg border px-3 py-1.5 text-xs font-semibold transition disabled:opacity-50 ${
                  extensionStatus.enabled
                    ? 'border-rose-500/40 bg-rose-500/15 text-rose-200 hover:bg-rose-500/25'
                    : 'border-emerald-500/40 bg-emerald-500/20 text-emerald-200 hover:bg-emerald-500/30'
                }`}
              >
                <Power className="h-3.5 w-3.5" />
                {togglingExtension
                  ? '切换中...'
                  : extensionStatus.enabled
                    ? '关闭并回归 0 端口'
                    : '开启网关并生成配对 Token'}
              </button>
            </div>

            <div className="mt-3.5 space-y-2.5">
              <div>
                <div className="mb-1 flex items-center justify-between text-[11px] text-zinc-400">
                  <span>网关监听地址（127.0.0.1 回环 + Host/Origin 严格校验）</span>
                </div>
                <div className="flex items-center gap-2">
                  <input
                    type="text"
                    readOnly
                    value={extensionStatus.listen_addr ?? '未开启（当前 0 监听端口）'}
                    className="w-full rounded-lg border border-zinc-800 bg-zinc-900 px-3 py-1.5 font-mono text-xs text-zinc-200 outline-none"
                  />
                  <button
                    type="button"
                    disabled={!extensionStatus.listen_addr}
                    onClick={() =>
                      void handleCopyPairingText(
                        'addr',
                        extensionStatus.listen_addr ?? '',
                      )
                    }
                    className="inline-flex shrink-0 items-center gap-1 rounded-lg border border-zinc-700 bg-zinc-900 px-2.5 py-1.5 text-[11px] font-medium text-zinc-200 transition hover:bg-zinc-800 disabled:opacity-40"
                  >
                    {copiedKey === 'addr' ? (
                      <Check className="h-3.5 w-3.5 text-emerald-400" />
                    ) : (
                      <Copy className="h-3.5 w-3.5" />
                    )}
                    复制地址
                  </button>
                </div>
              </div>

              <div>
                <div className="mb-1 flex items-center justify-between text-[11px] text-zinc-400">
                  <span>一次性 32B 随机配对 Token（64 位 Hex）</span>
                </div>
                <div className="flex items-center gap-2">
                  <input
                    type="text"
                    readOnly
                    value={
                      extensionStatus.enabled
                        ? (extensionPairingToken ?? '正在同步配对 Token...')
                        : '开启网关后自动生成'
                    }
                    className="w-full rounded-lg border border-zinc-800 bg-zinc-900 px-3 py-1.5 font-mono text-xs text-emerald-300 outline-none"
                  />
                  <button
                    type="button"
                    disabled={!extensionPairingToken}
                    onClick={() =>
                      void handleCopyPairingText(
                        'token',
                        extensionPairingToken ?? '',
                      )
                    }
                    className="inline-flex shrink-0 items-center gap-1 rounded-lg border border-zinc-700 bg-zinc-900 px-2.5 py-1.5 text-[11px] font-medium text-zinc-200 transition hover:bg-zinc-800 disabled:opacity-40"
                  >
                    {copiedKey === 'token' ? (
                      <Check className="h-3.5 w-3.5 text-emerald-400" />
                    ) : (
                      <Copy className="h-3.5 w-3.5" />
                    )}
                    复制 Token
                  </button>
                </div>
              </div>
            </div>

            <div className="mt-3.5 rounded-xl border border-zinc-800/80 bg-zinc-900/50 p-3 text-[11px] leading-relaxed text-zinc-400">
              <div className="font-medium text-zinc-300">Chrome 伴侣扩展加载指引：</div>
              <div className="mt-1">
                1. 打开 <code className="rounded bg-zinc-800 px-1 py-0.5 text-zinc-200">chrome://extensions</code> 并启用「开发者模式」；
              </div>
              <div>
                2. 点击「加载已解压的扩展程序」，选择项目目录{' '}
                <code className="rounded bg-zinc-800 px-1 py-0.5 text-emerald-300">
                  extensions/chrome-design-mode
                </code>
                ；
              </div>
              <div>
                3. 填入上方监听地址与 Token 后即可拾取元素并发送上下文（截图自动隔离保存于{' '}
                <code className="rounded bg-zinc-800 px-1 py-0.5 text-zinc-200">/tmp/keel-design-*</code>
                ，用完一键关闭即可恢复 0 端口）。
              </div>
            </div>

            <div className="mt-4 flex items-center justify-between">
              <button
                type="button"
                disabled={!extensionStatus.listen_addr || !extensionPairingToken}
                onClick={() =>
                  void handleCopyPairingText(
                    'all',
                    `监听地址: ${extensionStatus.listen_addr ?? ''}\n配对 Token: ${extensionPairingToken ?? ''}`,
                  )
                }
                className="inline-flex items-center gap-1.5 rounded-lg border border-zinc-700 bg-zinc-900 px-3 py-1.5 text-xs font-medium text-zinc-200 transition hover:bg-zinc-800 disabled:opacity-40"
              >
                {copiedKey === 'all' ? (
                  <Check className="h-3.5 w-3.5 text-emerald-400" />
                ) : (
                  <Copy className="h-3.5 w-3.5" />
                )}
                {copiedKey === 'all' ? '已复制完整配对信息' : '一键复制配对信息'}
              </button>

              <button
                type="button"
                onClick={() => setPairingModalOpen(false)}
                className="rounded-lg border border-zinc-700 bg-zinc-800 px-3.5 py-1.5 text-xs font-medium text-zinc-100 transition hover:bg-zinc-700"
              >
                完成
              </button>
            </div>
          </div>
        </div>
      )}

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
