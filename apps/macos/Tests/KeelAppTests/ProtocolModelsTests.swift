// 协议模型与 JSON-RPC 2.0 编解码测试
// 核对与 Rust crates/keel-protocol/src/models.rs 和 rpc.rs 的 snake_case 字段及枚举标签完全一致

import Foundation
import Testing
@testable import KeelCore

@Suite("ProtocolModels 领域模型与 JSON-RPC 契约测试")
struct ProtocolModelsTests {
    @Test("JSON-RPC 请求、成功/失败响应与单向推送通知编解码对齐")
    func rpcStructuresRoundtrip() throws {
        let req = RpcRequest(
            id: .string("req-1"),
            method: RpcConstants.Method.worktreeCreate,
            params: .object([
                "repo_id": .string("repo-1"),
                "name": .string("feat-auth"),
            ])
        )
        let reqData = try JSONEncoder().encode(req)
        let reqDecoded = try JSONDecoder().decode(RpcRequest.self, from: reqData)
        #expect(reqDecoded == req)

        // 验证无 error 字段的成功响应与 Rust skip_serializing_if 行为一致
        let okResp = RpcResponse.ok(id: .number(10), result: .object(["status": .string("ok")]))
        let okData = try JSONEncoder().encode(okResp)
        let okStr = String(decoding: okData, as: UTF8.self)
        #expect(!okStr.contains("\"error\""))
        let okMsg = try IncomingRpcMessage.decode(from: okData)
        #expect(okMsg == .response(okResp))

        // 验证无 result 字段的失败响应
        let errResp = RpcResponse.err(
            id: .number(11),
            error: RpcError(code: RpcConstants.ErrorCode.methodNotFound, message: "未知方法")
        )
        let errData = try JSONEncoder().encode(errResp)
        let errStr = String(decoding: errData, as: UTF8.self)
        #expect(!errStr.contains("\"result\""))
        #expect(try IncomingRpcMessage.decode(from: errData) == .response(errResp))

        // 验证无 id 字段的 Notification 被识别为 .notification
        let notif = RpcNotification(
            method: RpcConstants.Event.permissionRequested,
            params: .object(["request_id": .string("perm-99")])
        )
        let notifData = try JSONEncoder().encode(notif)
        let notifStr = String(decoding: notifData, as: UTF8.self)
        #expect(!notifStr.contains("\"id\""))
        #expect(try IncomingRpcMessage.decode(from: notifData) == .notification(notif))
    }

    @Test("RpcId 拒绝布尔值并正确区分整数与字符串")
    func rpcIdUntaggedValidation() throws {
        let numId = try JSONDecoder().decode(RpcId.self, from: Data("123".utf8))
        #expect(numId == .number(123))

        let strId = try JSONDecoder().decode(RpcId.self, from: Data("\"abc-1\"".utf8))
        #expect(strId == .string("abc-1"))

        #expect(throws: (any Error).self) {
            _ = try JSONDecoder().decode(RpcId.self, from: Data("true".utf8))
        }
    }

    @Test("GlobalMemorySummary 与 McpDuplicateGroup 蛇形命名 JSON 往返")
    func globalMemorySummaryAndMcpDuplicateGroup() throws {
        let rawJson = """
        {
          "daemon_rss_bytes": 18874368,
          "total_worktrees_rss_bytes": 1610612736,
          "duplicate_mcp_groups": [
            {
              "server_signature": "npx @modelcontextprotocol/server-filesystem",
              "instance_count": 4,
              "total_rss_bytes": 536870912,
              "wasted_rss_bytes": 402653184,
              "worktree_ids": ["wt-1", "wt-2", "wt-3", "wt-4"]
            }
          ],
          "sampled_at": 1767225600123
        }
        """

        let summary = try JSONDecoder().decode(GlobalMemorySummary.self, from: Data(rawJson.utf8))
        #expect(summary.daemonRssBytes == 18_874_368)
        #expect(summary.totalWorktreesRssBytes == 1_610_612_736)
        #expect(summary.duplicateMcpGroups.count == 1)
        #expect(summary.duplicateMcpGroups[0].instanceCount == 4)
        #expect(summary.duplicateMcpGroups[0].wastedRssBytes == 402_653_184)
        #expect(summary.duplicateMcpGroups[0].worktreeIds == ["wt-1", "wt-2", "wt-3", "wt-4"])

        let reencoded = try JSONEncoder().encode(summary)
        let reparsed = try JSONDecoder().decode(GlobalMemorySummary.self, from: reencoded)
        #expect(reparsed == summary)
    }

    @Test("WorktreeBundle、ProcessMetrics 与 PermissionRequest 全字段解码")
    func worktreeBundleAndMetrics() throws {
        let rawJson = """
        {
          "worktree": {
            "id": "wt-auth",
            "repo_id": "repo-keel",
            "name": "feat-auth",
            "branch": "keel/feat-auth",
            "base_ref": "main",
            "worktree_path": "/tmp/keel/.keel/worktrees/feat-auth",
            "allocated_port": 14010,
            "status": "active",
            "created_at": 1767225600000
          },
          "session": {
            "id": "sess-1",
            "stream_id": 3,
            "worktree_id": "wt-auth",
            "agent_kind": "claude",
            "transport_mode": "pty",
            "state": "waiting_permission",
            "pgid": 43210,
            "resume_token": "tok-xyz",
            "last_rss_bytes": 268435456,
            "peak_rss_bytes": 335544320,
            "updated_at": 1767225605000
          },
          "metrics": {
            "session_id": "sess-1",
            "worktree_id": "wt-auth",
            "total_rss_bytes": 536870912,
            "agent_rss_bytes": 268435456,
            "mcp_rss_bytes": 134217728,
            "dev_server_rss_bytes": 134217728,
            "listening_ports": [14010],
            "processes": [
              {
                "pid": 43210,
                "ppid": 1,
                "name": "claude",
                "command": "claude --dangerously-skip-permissions",
                "category": "agent",
                "rss_bytes": 268435456,
                "listening_ports": []
              },
              {
                "pid": 43215,
                "ppid": 43210,
                "name": "node",
                "command": "node server.js",
                "category": "dev_server",
                "rss_bytes": 134217728,
                "listening_ports": [14010]
              }
            ],
            "sampled_at": 1767225605000
          }
        }
        """

        let bundle = try JSONDecoder().decode(WorktreeBundle.self, from: Data(rawJson.utf8))
        #expect(bundle.worktree.allocatedPort == 14010)
        #expect(bundle.worktree.status == .active)
        #expect(bundle.primarySession?.agentKind == .claude)
        #expect(bundle.primarySession?.state == .waitingPermission)
        #expect(bundle.primarySession?.streamId == 3)
        #expect(bundle.metrics?.processes.count == 2)
        #expect(bundle.metrics?.processes[1].category == .devServer)
        #expect(bundle.metrics?.processes[1].listeningPorts == [14010])
    }

    @Test("核对 RPC 方法与事件常量表数量和命名规范")
    func rpcConstantsIntegrity() {
        let allMethods = [
            RpcConstants.Method.daemonPing,
            RpcConstants.Method.daemonInfo,
            RpcConstants.Method.daemonAvailableAgents,
            RpcConstants.Method.repoAdd,
            RpcConstants.Method.repoList,
            RpcConstants.Method.repoRemove,
            RpcConstants.Method.worktreeList,
            RpcConstants.Method.worktreeCreate,
            RpcConstants.Method.worktreeArchive,
            RpcConstants.Method.worktreeConflictRadar,
            RpcConstants.Method.worktreeSyncBase,
            RpcConstants.Method.sessionSpawn,
            RpcConstants.Method.sessionAttach,
            RpcConstants.Method.sessionDetach,
            RpcConstants.Method.sessionSuspend,
            RpcConstants.Method.sessionResume,
            RpcConstants.Method.sessionQueuePrompt,
            RpcConstants.Method.sessionListQueue,
            RpcConstants.Method.sessionRemoveQueuedPrompt,
            RpcConstants.Method.sessionPromoteQueuedPrompt,
            RpcConstants.Method.sessionClearQueue,
            RpcConstants.Method.gitStatus,
            RpcConstants.Method.gitDiff,
            RpcConstants.Method.gitLog,
            RpcConstants.Method.gitCommit,
            RpcConstants.Method.gitMergeToBase,
            RpcConstants.Method.gitPush,
            RpcConstants.Method.gitCreatePr,
            RpcConstants.Method.gitPrChecks,
            RpcConstants.Method.gitFeedCiToAgent,
            RpcConstants.Method.reviewAddAnnotation,
            RpcConstants.Method.reviewList,
            RpcConstants.Method.reviewUpdate,
            RpcConstants.Method.reviewDelete,
            RpcConstants.Method.reviewDispatchToAgent,
            RpcConstants.Method.compareCreateRace,
            RpcConstants.Method.compareStatus,
            RpcConstants.Method.compareRunVerify,
            RpcConstants.Method.comparePickWinner,
            RpcConstants.Method.permissionRespond,
            RpcConstants.Method.memorySummary,
            RpcConstants.Method.costSummary,
            RpcConstants.Method.extensionStatus,
            RpcConstants.Method.extensionToggle,
            RpcConstants.Method.designSendContext,
            RpcConstants.Method.checkpointCreate,
            RpcConstants.Method.checkpointList,
            RpcConstants.Method.checkpointDiff,
            RpcConstants.Method.checkpointRestore,
            RpcConstants.Method.checkpointDelete,
            RpcConstants.Method.botChat,
            RpcConstants.Method.botHistory,
            RpcConstants.Method.botClearHistory,
            RpcConstants.Method.botGetMemory,
            RpcConstants.Method.botUpdateMemory,
            RpcConstants.Method.botGetConfig,
            RpcConstants.Method.botSetConfig,
            RpcConstants.Method.botPatrolCreate,
            RpcConstants.Method.botPatrolList,
            RpcConstants.Method.botPatrolToggle,
            RpcConstants.Method.botPatrolRunNow,
            RpcConstants.Method.botPatrolDelete,
            RpcConstants.Method.channelUpsert,
            RpcConstants.Method.channelList,
            RpcConstants.Method.channelDelete,
            RpcConstants.Method.channelTest,
            RpcConstants.Method.diveRegisterExecutor,
            RpcConstants.Method.diveStatus,
            RpcConstants.Method.diveObserve,
            RpcConstants.Method.diveExecute,
            RpcConstants.Method.diveAbort,
            RpcConstants.Method.diveReportResult,
            RpcConstants.Method.diveAuditLog,
        ];
        #expect(allMethods.count == 73)
        #expect(Set(allMethods).count == 73)

        let allEvents = [
            RpcConstants.Event.agentState,
            RpcConstants.Event.processMetrics,
            RpcConstants.Event.globalMemory,
            RpcConstants.Event.gitChanged,
            RpcConstants.Event.permissionRequested,
            RpcConstants.Event.ptyResync,
            RpcConstants.Event.raceUpdated,
            RpcConstants.Event.queueUpdated,
            RpcConstants.Event.checkpointCreated,
            RpcConstants.Event.costUpdated,
            RpcConstants.Event.designContextReceived,
            RpcConstants.Event.botMessage,
            RpcConstants.Event.patrolCompleted,
            RpcConstants.Event.channelMessage,
            RpcConstants.Event.diveCommand,
            RpcConstants.Event.diveStatusUpdated,
        ]
        #expect(allEvents.count == 16)
        #expect(allEvents.allSatisfy { $0.hasPrefix("event.") })
    }

    @Test("DaemonInfo 与 PtyResyncEvent 多形态字段兼容解码")
    func daemonInfoAndPtyResyncCompatibility() throws {
        let webFormatInfo = """
        {
          "version": "0.1.0",
          "pid": 9527,
          "uptime_sec": 3600,
          "daemon_rss_bytes": 19922944,
          "socket_path": "/Users/test/Library/Application Support/Keel/keel.sock",
          "listening_tcp_ports": 0
        }
        """
        let info = try JSONDecoder().decode(DaemonInfo.self, from: Data(webFormatInfo.utf8))
        #expect(info.pid == 9527)
        #expect(info.uptimeSec == 3600)
        #expect(info.daemonRssBytes == 19_922_944)
        #expect(info.listeningTcpPorts == .integer(0))

        // uds_server.rs 慢消费者提示格式（无 session_id，仅 stream_id 与 reason）
        let slowConsumerResync = """
        {
          "stream_id": 5,
          "reason": "slow_consumer_dropped_old_frames"
        }
        """
        let ev1 = try JSONDecoder().decode(PtyResyncEvent.self, from: Data(slowConsumerResync.utf8))
        #expect(ev1.streamId == 5)
        #expect(ev1.sessionId == nil)
        #expect(ev1.decodedData == nil)

        // Base64 重放快照格式
        let b64 = Data("hello replay".utf8).base64EncodedString()
        let snapshotResync = """
        {
          "session_id": "sess-1",
          "stream_id": 5,
          "data_base64": "\(b64)"
        }
        """
        let ev2 = try JSONDecoder().decode(PtyResyncEvent.self, from: Data(snapshotResync.utf8))
        #expect(ev2.sessionId == "sess-1")
        #expect(ev2.decodedData == Data("hello replay".utf8))
    }

    @Test("SuspendSessionResult 正常休眠与端口阻断场景解码")
    func suspendSessionResultDecoding() throws {
        // 正常休眠场景
        let okJson = """
        {
          "suspended": true,
          "active_ports": [],
          "resume_token": "tok-resume-01"
        }
        """
        let okRes = try JSONDecoder().decode(SuspendSessionResult.self, from: Data(okJson.utf8))
        #expect(okRes.suspended == true)
        #expect(okRes.blockedReason == nil)
        #expect(okRes.activePorts.isEmpty)
        #expect(okRes.resumeToken == "tok-resume-01")

        // 端口阻断场景
        let blockedJson = """
        {
          "suspended": false,
          "blocked_reason": "检测到会话进程树存在活跃监听端口 [3000, 14010]",
          "active_ports": [3000, 14010]
        }
        """
        let blockedRes = try JSONDecoder().decode(SuspendSessionResult.self, from: Data(blockedJson.utf8))
        #expect(blockedRes.suspended == false)
        #expect(blockedRes.blockedReason?.contains("3000") == true)
        #expect(blockedRes.activePorts == [3000, 14010])
        #expect(blockedRes.resumeToken == nil)
    }

    @Test("AttachSessionResult 兼容 replay_bytes 与可选 replay_base64")
    func attachSessionResultDecoding() throws {
        let standardJson = """
        {
          "session": {
            "id": "sess-9",
            "stream_id": 12,
            "worktree_id": "wt-9",
            "agent_kind": "shell",
            "transport_mode": "pty",
            "state": "working",
            "last_rss_bytes": 1024,
            "peak_rss_bytes": 2048,
            "updated_at": 1767225605000
          },
          "stream_id": 12,
          "replay_bytes": 4096
        }
        """
        let standard = try JSONDecoder().decode(AttachSessionResult.self, from: Data(standardJson.utf8))
        #expect(standard.session?.id == "sess-9")
        #expect(standard.streamId == 12)
        #expect(standard.replayBytes == 4096)
        #expect(standard.decodedReplayData == nil)

        let b64 = Data("replay-frame-data".utf8).base64EncodedString()
        let inlineJson = """
        {
          "stream_id": 15,
          "replay_bytes": 17,
          "replay_base64": "\(b64)"
        }
        """
        let inline = try JSONDecoder().decode(AttachSessionResult.self, from: Data(inlineJson.utf8))
        #expect(inline.session == nil)
        #expect(inline.streamId == 15)
        #expect(inline.replayBytes == 17)
        #expect(inline.decodedReplayData == Data("replay-frame-data".utf8))
    }

    @Test("WorktreeBundle 准确解码 dirty_files_count 与 open_annotations_count")
    func worktreeBundleCountsDecoding() throws {
        let json = """
        {
          "worktree": {
            "id": "wt-dirty",
            "repo_id": "repo-1",
            "name": "feat-counts",
            "branch": "keel/feat-counts",
            "base_ref": "main",
            "worktree_path": "/tmp/keel/.keel/worktrees/feat-counts",
            "allocated_port": 14020,
            "status": "active",
            "created_at": 1767225600000
          },
          "session": null,
          "metrics": null,
          "dirty_files_count": 5,
          "open_annotations_count": 2
        }
        """
        let bundle = try JSONDecoder().decode(WorktreeBundle.self, from: Data(json.utf8))
        #expect(bundle.dirtyFilesCount == 5)
        #expect(bundle.openAnnotationsCount == 2)
    }

    @Test("ConflictRadarReport 与 WorktreeSyncResult 编解码往返对齐")
    func conflictRadarAndSyncResultRoundtrip() throws {
        let radarJson = """
        {
          "repo_id": "repo-keel",
          "scanned_worktrees": 3,
          "conflicts": [
            {
              "file_path": "crates/keel-daemon/src/rpc_handler.rs",
              "worktree_ids": ["wt-1", "wt-2"],
              "branches": ["keel/feat-a", "keel/feat-b"]
            }
          ],
          "scanned_at": 1767225600999
        }
        """
        let report = try JSONDecoder().decode(ConflictRadarReport.self, from: Data(radarJson.utf8))
        #expect(report.repoId == "repo-keel")
        #expect(report.scannedWorktrees == 3)
        #expect(report.conflicts.count == 1)
        #expect(report.conflicts[0].filePath == "crates/keel-daemon/src/rpc_handler.rs")
        #expect(report.conflicts[0].worktreeIds == ["wt-1", "wt-2"])
        #expect(report.conflicts[0].branches == ["keel/feat-a", "keel/feat-b"])

        let reportReencoded = try JSONEncoder().encode(report)
        let reportReparsed = try JSONDecoder().decode(ConflictRadarReport.self, from: reportReencoded)
        #expect(reportReparsed == report)

        let syncJson = """
        {
          "worktree_id": "wt-1",
          "base_ref": "main",
          "strategy": "rebase",
          "synced": false,
          "already_up_to_date": false,
          "conflict_files": ["shared.rs"],
          "new_head": "abc1234",
          "message": "检测到冲突并已自动回滚"
        }
        """
        let syncResult = try JSONDecoder().decode(WorktreeSyncResult.self, from: Data(syncJson.utf8))
        #expect(syncResult.worktreeId == "wt-1")
        #expect(syncResult.baseRef == "main")
        #expect(syncResult.strategy == .rebase)
        #expect(syncResult.synced == false)
        #expect(syncResult.alreadyUpToDate == false)
        #expect(syncResult.conflictFiles == ["shared.rs"])
        #expect(syncResult.newHead == "abc1234")

        let syncReencoded = try JSONEncoder().encode(syncResult)
        let syncReparsed = try JSONDecoder().decode(WorktreeSyncResult.self, from: syncReencoded)
        #expect(syncReparsed == syncResult)
    }

    @Test("PrCreateResult、PrChecksResult 与 FeedCiResult 编解码往返对齐")
    func prAndCiModelsRoundtrip() throws {
        let prJson = """
        {
          "worktree_id": "wt-pr-1",
          "branch": "keel/feat-pr",
          "base_ref": "main",
          "pr_url": "https://github.com/keel-dev/keel/pull/42",
          "draft": true,
          "title": "feat: 支持一键创建 Draft PR"
        }
        """
        let prRes = try JSONDecoder().decode(PrCreateResult.self, from: Data(prJson.utf8))
        #expect(prRes.worktreeId == "wt-pr-1")
        #expect(prRes.branch == "keel/feat-pr")
        #expect(prRes.baseRef == "main")
        #expect(prRes.prUrl == "https://github.com/keel-dev/keel/pull/42")
        #expect(prRes.draft == true)
        #expect(prRes.title == "feat: 支持一键创建 Draft PR")

        let prReencoded = try JSONEncoder().encode(prRes)
        let prReparsed = try JSONDecoder().decode(PrCreateResult.self, from: prReencoded)
        #expect(prReparsed == prRes)

        let checksJson = """
        {
          "worktree_id": "wt-pr-1",
          "branch": "keel/feat-pr",
          "pr_url": "https://github.com/keel-dev/keel/pull/42",
          "checks": [
            {
              "name": "cargo-fmt",
              "state": "SUCCESS",
              "bucket": "pass",
              "workflow": "CI",
              "link": "https://github.com/keel-dev/keel/actions/runs/1"
            },
            {
              "name": "cargo-test",
              "state": "FAILURE",
              "bucket": "fail",
              "workflow": "CI",
              "link": null
            }
          ],
          "failed_count": 1,
          "passed_count": 1,
          "pending_count": 0,
          "summary": "共 2 项检查：1 通过 / 1 失败 / 0 进行中"
        }
        """
        let checksRes = try JSONDecoder().decode(PrChecksResult.self, from: Data(checksJson.utf8))
        #expect(checksRes.worktreeId == "wt-pr-1")
        #expect(checksRes.checks.count == 2)
        #expect(checksRes.failedCount == 1)
        #expect(checksRes.passedCount == 1)
        #expect(checksRes.pendingCount == 0)
        #expect(checksRes.checks[1].link == nil)

        let checksReencoded = try JSONEncoder().encode(checksRes)
        let checksReparsed = try JSONDecoder().decode(PrChecksResult.self, from: checksReencoded)
        #expect(checksReparsed == checksRes)

        let feedJson = """
        {
          "worktree_id": "wt-pr-1",
          "session_id": "sess-1",
          "failed_checks": ["cargo-test"],
          "prompt_sent": "## Keel CI 失败自动修复指令\\n请修复 cargo-test"
        }
        """
        let feedRes = try JSONDecoder().decode(FeedCiResult.self, from: Data(feedJson.utf8))
        #expect(feedRes.worktreeId == "wt-pr-1")
        #expect(feedRes.sessionId == "sess-1")
        #expect(feedRes.failedChecks == ["cargo-test"])

        let feedReencoded = try JSONEncoder().encode(feedRes)
        let feedReparsed = try JSONDecoder().decode(FeedCiResult.self, from: feedReencoded)
        #expect(feedReparsed == feedRes)
    }

    @Test("AvailableAgentInfo、QueuedPromptItem、EnqueuePromptResult 与新增 AgentKind 编解码对齐")
    func ecosystemAgentsAndSteeringQueueRoundtrip() throws {
        // 核对新增 AgentKind 变体与 Rust snake_case 对齐
        for (kind, raw) in [
            (AgentKind.gemini, "\"gemini\""),
            (AgentKind.opencode, "\"opencode\""),
            (AgentKind.aider, "\"aider\""),
            (AgentKind.custom, "\"custom\""),
        ] {
            let encoded = try JSONEncoder().encode(kind)
            #expect(String(decoding: encoded, as: UTF8.self) == raw)
            let decoded = try JSONDecoder().decode(AgentKind.self, from: Data(raw.utf8))
            #expect(decoded == kind)
        }

        let availJson = """
        {
          "kind": "gemini",
          "id": "gemini",
          "display_name": "Gemini CLI",
          "binary": "gemini",
          "installed": true,
          "resolved_path": "/opt/homebrew/bin/gemini",
          "is_custom": false
        }
        """
        let avail = try JSONDecoder().decode(AvailableAgentInfo.self, from: Data(availJson.utf8))
        #expect(avail.kind == .gemini)
        #expect(avail.displayName == "Gemini CLI")
        #expect(avail.installed == true)
        #expect(avail.resolvedPath == "/opt/homebrew/bin/gemini")
        #expect(avail.isCustom == false)

        let enqueueJson = """
        {
          "item": {
            "id": "q-101",
            "session_id": "sess-1",
            "worktree_id": "wt-1",
            "prompt_text": "运行全部测试并清理告警",
            "position": 1,
            "status": "pending",
            "created_at": 1767225600500,
            "dispatched_at": null
          },
          "dispatched_immediately": false,
          "pending_count": 2
        }
        """
        let enqueueRes = try JSONDecoder().decode(EnqueuePromptResult.self, from: Data(enqueueJson.utf8))
        #expect(enqueueRes.item.id == "q-101")
        #expect(enqueueRes.item.status == .pending)
        #expect(enqueueRes.item.dispatchedAt == nil)
        #expect(enqueueRes.dispatchedImmediately == false)
        #expect(enqueueRes.pendingCount == 2)

        let reencoded = try JSONEncoder().encode(enqueueRes)
        let reparsed = try JSONDecoder().decode(EnqueuePromptResult.self, from: reencoded)
        #expect(reparsed == enqueueRes)

        let bundleWithQueueJson = """
        {
          "worktree": {
            "id": "wt-q",
            "repo_id": "repo-1",
            "name": "feat-queue",
            "branch": "keel/feat-queue",
            "base_ref": "main",
            "worktree_path": "/tmp/keel/.keel/worktrees/feat-queue",
            "allocated_port": 14030,
            "status": "active",
            "created_at": 1767225600000
          },
          "queued_prompts_count": 3
        }
        """
        let bundle = try JSONDecoder().decode(WorktreeBundle.self, from: Data(bundleWithQueueJson.utf8))
        #expect(bundle.queuedPromptsCount == 3)
    }

    @Test("WorktreeCheckpoint 与 CheckpointRestoreResult 蛇形字段及触发枚举编解码对齐")
    func checkpointModelsRoundtrip() throws {
        for (trigger, raw) in [
            (CheckpointTrigger.manual, "\"manual\""),
            (CheckpointTrigger.beforeDispatch, "\"before_dispatch\""),
            (CheckpointTrigger.beforeQueueDispatch, "\"before_queue_dispatch\""),
            (CheckpointTrigger.agentDone, "\"agent_done\""),
            (CheckpointTrigger.beforeSync, "\"before_sync\""),
            (CheckpointTrigger.beforeRestore, "\"before_restore\""),
        ] {
            let encoded = try JSONEncoder().encode(trigger)
            #expect(String(decoding: encoded, as: UTF8.self) == raw)
            let decoded = try JSONDecoder().decode(CheckpointTrigger.self, from: Data(raw.utf8))
            #expect(decoded == trigger)
        }

        let restoreJson = """
        {
          "restored_checkpoint": {
            "id": "cp-1",
            "worktree_id": "wt-1",
            "seq": 1,
            "label": "Round 1 完成",
            "trigger": "before_dispatch",
            "head_commit": "aaaa1111bbbb2222cccc3333dddd4444eeee5555",
            "snapshot_oid": "1111aaaa2222bbbb3333cccc4444dddd5555eeee",
            "snapshot_ref": "refs/keel/checkpoints/wt-1/1",
            "files_changed": 3,
            "created_at": 1767225610000
          },
          "backup_checkpoint": {
            "id": "cp-2",
            "worktree_id": "wt-1",
            "seq": 2,
            "label": "回滚前自动备份",
            "trigger": "before_restore",
            "head_commit": "aaaa1111bbbb2222cccc3333dddd4444eeee5555",
            "snapshot_oid": "9999aaaa8888bbbb7777cccc6666dddd5555eeee",
            "snapshot_ref": "refs/keel/checkpoints/wt-1/2",
            "files_changed": 4,
            "created_at": 1767225620000
          },
          "restored_files": 2,
          "removed_files": 1
        }
        """

        let restoreRes = try JSONDecoder().decode(CheckpointRestoreResult.self, from: Data(restoreJson.utf8))
        #expect(restoreRes.restoredCheckpoint.id == "cp-1")
        #expect(restoreRes.restoredCheckpoint.seq == 1)
        #expect(restoreRes.restoredCheckpoint.trigger == .beforeDispatch)
        #expect(restoreRes.restoredCheckpoint.snapshotRef == "refs/keel/checkpoints/wt-1/1")
        #expect(restoreRes.backupCheckpoint?.id == "cp-2")
        #expect(restoreRes.backupCheckpoint?.seq == 2)
        #expect(restoreRes.backupCheckpoint?.trigger == .beforeRestore)
        #expect(restoreRes.restoredFiles == 2)
        #expect(restoreRes.removedFiles == 1)

        let reencoded = try JSONEncoder().encode(restoreRes)
        let reparsed = try JSONDecoder().decode(CheckpointRestoreResult.self, from: reencoded)
        #expect(reparsed == restoreRes)
    }

    @Test("SessionCostUsage、CostSummary、WorktreeBundle.cost 与 CostSource 编解码往返对齐")
    func costUsageAndSummaryRoundtrip() throws {
        for (src, raw) in [
            (CostSource.outputParser, "\"output_parser\""),
            (CostSource.hook, "\"hook\""),
            (CostSource.acp, "\"acp\""),
            (CostSource.estimated, "\"estimated\""),
        ] {
            let encoded = try JSONEncoder().encode(src)
            #expect(String(decoding: encoded, as: UTF8.self) == raw)
            let decoded = try JSONDecoder().decode(CostSource.self, from: Data(raw.utf8))
            #expect(decoded == src)
        }

        let summaryJson = """
        {
          "total_cost_usd": 0.2618,
          "total_input_tokens": 31600,
          "total_output_tokens": 8000,
          "total_cache_read_tokens": 8100,
          "sessions": [
            {
              "session_id": "sess-claude-1",
              "worktree_id": "wt-claude-1",
              "agent_kind": "claude",
              "input_tokens": 12400,
              "output_tokens": 3200,
              "cache_read_tokens": 8100,
              "cache_write_tokens": 1500,
              "estimated_cost_usd": 0.185,
              "model_hint": "claude-sonnet-4-5",
              "source": "output_parser",
              "updated_at": 1767225630000
            }
          ],
          "sampled_at": 1767225631000
        }
        """

        let summary = try JSONDecoder().decode(CostSummary.self, from: Data(summaryJson.utf8))
        #expect(summary.totalCostUsd == 0.2618)
        #expect(summary.totalInputTokens == 31_600)
        #expect(summary.totalOutputTokens == 8_000)
        #expect(summary.totalCacheReadTokens == 8_100)
        #expect(summary.sessions.count == 1)
        #expect(summary.sessions[0].source == .outputParser)
        #expect(summary.sessions[0].modelHint == "claude-sonnet-4-5")

        let reencoded = try JSONEncoder().encode(summary)
        let reparsed = try JSONDecoder().decode(CostSummary.self, from: reencoded)
        #expect(reparsed == summary)

        let bundleWithCostJson = """
        {
          "worktree": {
            "id": "wt-cost-1",
            "repo_id": "repo-1",
            "name": "feat-cost",
            "branch": "keel/feat-cost",
            "base_ref": "main",
            "worktree_path": "/tmp/keel/.keel/worktrees/feat-cost",
            "allocated_port": 14040,
            "status": "active",
            "created_at": 1767225600000
          },
          "cost": {
            "session_id": "sess-claude-1",
            "worktree_id": "wt-cost-1",
            "agent_kind": "claude",
            "input_tokens": 12400,
            "output_tokens": 3200,
            "cache_read_tokens": 8100,
            "cache_write_tokens": 1500,
            "estimated_cost_usd": 0.185,
            "model_hint": "claude-sonnet-4-5",
            "source": "output_parser",
            "updated_at": 1767225630000
          }
        }
        """
        let bundle = try JSONDecoder().decode(WorktreeBundle.self, from: Data(bundleWithCostJson.utf8))
        #expect(bundle.cost?.estimatedCostUsd == 0.185)
        #expect(bundle.cost?.inputTokens == 12_400)
        #expect(bundle.cost?.source == .outputParser)
    }

    @Test("ExtensionGatewayToggleResult、ExtensionGatewayStatus 与 DesignDispatchResult 编解码往返对齐")
    func designModeAndExtensionGatewayRoundtrip() throws {
        let statusJson = """
        {
          "enabled": false,
          "listen_addr": null,
          "pairing_token_active": false
        }
        """
        let status = try JSONDecoder().decode(ExtensionGatewayStatus.self, from: Data(statusJson.utf8))
        #expect(status.enabled == false)
        #expect(status.listenAddr == nil)
        #expect(status.pairingTokenActive == false)

        let toggleJson = """
        {
          "enabled": true,
          "listen_addr": "127.0.0.1:52144",
          "pairing_token": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
        }
        """
        let toggle = try JSONDecoder().decode(ExtensionGatewayToggleResult.self, from: Data(toggleJson.utf8))
        #expect(toggle.enabled == true)
        #expect(toggle.listenAddr == "127.0.0.1:52144")
        #expect(toggle.pairingToken?.count == 64)

        let toggleReencoded = try JSONEncoder().encode(toggle)
        let toggleReparsed = try JSONDecoder().decode(ExtensionGatewayToggleResult.self, from: toggleReencoded)
        #expect(toggleReparsed == toggle)

        let payload = DesignContextPayload(
            worktreeId: "wt-design-1",
            pageUrl: "http://127.0.0.1:14010/checkout",
            selector: "#submit-btn",
            tagName: "button",
            textPreview: "立即提交",
            rect: DesignElementRect(x: 120.5, y: 340.0, width: 148.0, height: 40.0),
            computedStyles: ["border-radius": "8px", "display": "inline-flex"],
            htmlSnippet: "<button id=\"submit-btn\">立即提交</button>",
            screenshotDataUrl: "data:image/png;base64,iVBORw0KGgo=",
            userNote: "改成祖母绿圆角"
        )
        let payloadData = try JSONEncoder().encode(payload)
        let payloadDecoded = try JSONDecoder().decode(DesignContextPayload.self, from: payloadData)
        #expect(payloadDecoded == payload)

        let dispatchJson = """
        {
          "worktree_id": "wt-design-1",
          "session_id": "sess-design-1",
          "selector": "#submit-btn",
          "screenshot_path": "/tmp/keel-design-wt-design-1/capture-1767225630000.png",
          "prompt_sent": "## Keel Chrome Design Mode 页面修改指令"
        }
        """
        let dispatchRes = try JSONDecoder().decode(DesignDispatchResult.self, from: Data(dispatchJson.utf8))
        #expect(dispatchRes.worktreeId == "wt-design-1")
        #expect(dispatchRes.sessionId == "sess-design-1")
        #expect(dispatchRes.selector == "#submit-btn")
        #expect(dispatchRes.screenshotPath == "/tmp/keel-design-wt-design-1/capture-1767225630000.png")

        let dispatchReencoded = try JSONEncoder().encode(dispatchRes)
        let dispatchReparsed = try JSONDecoder().decode(DesignDispatchResult.self, from: dispatchReencoded)
        #expect(dispatchReparsed == dispatchRes)
    }

    @Test("BotPatrolJob、PatrolRunResult、RemoteChannelConfig 与 ChannelTestResult 编解码往返")
    func patrolAndRemoteChannelModelsRoundtrip() throws {
        let patrolJson = """
        {
          "patrol": {
            "id": "patrol-1",
            "name": "工作台巡检",
            "prompt": "汇报当前仓库与冲突",
            "interval_minutes": 30,
            "enabled": true,
            "notify_channels": true,
            "last_run_at": 1767225800000,
            "last_summary": "0 冲突",
            "last_success": true,
            "created_at": 1767225700000
          },
          "assistant_reply": "巡检完成。",
          "tool_calls_count": 3,
          "notified_channels": 2,
          "duration_ms": 25
        }
        """
        let runRes = try JSONDecoder().decode(PatrolRunResult.self, from: Data(patrolJson.utf8))
        #expect(runRes.patrol.id == "patrol-1")
        #expect(runRes.patrol.intervalMinutes == 30)
        #expect(runRes.toolCallsCount == 3)
        #expect(runRes.notifiedChannels == 2)

        let channelJson = """
        {
          "id": "chan-1",
          "name": "Telegram 主控",
          "kind": "telegram",
          "enabled": true,
          "api_base_url": "https://api.telegram.org",
          "token_env": "TELEGRAM_BOT_TOKEN",
          "webhook_url_env": null,
          "signing_secret_env": null,
          "allowed_chat_ids": ["10001"],
          "poll_inbound": true,
          "created_at": 1767225710000
        }
        """
        let channel = try JSONDecoder().decode(RemoteChannelConfig.self, from: Data(channelJson.utf8))
        #expect(channel.kind == .telegram)
        #expect(channel.allowedChatIds == ["10001"])
        #expect(channel.pollInbound == true)

        let testJson = """
        {
          "channel_id": "chan-1",
          "kind": "generic_webhook",
          "ok": true,
          "status_code": 200,
          "message": "推送成功"
        }
        """
        let testRes = try JSONDecoder().decode(ChannelTestResult.self, from: Data(testJson.utf8))
        #expect(testRes.kind == .genericWebhook)
        #expect(testRes.ok == true)
        #expect(testRes.statusCode == 200)
    }

    @Test("DiveCommandEnvelope、DiveExecutorStatus、DiveAuditRecord 与 BotChatResult 编解码往返")
    func diveBridgeAndBotChatModelsRoundtrip() throws {
        let statusJson = """
        {
          "connected": true,
          "client_id": 12,
          "accessibility_granted": true,
          "screen_recording_granted": false,
          "dry_run_default": true,
          "is_aborted": false,
          "privacy_blacklist_count": 8,
          "recent_actions_count": 3,
          "updated_at": 1767225900000
        }
        """
        let status = try JSONDecoder().decode(DiveExecutorStatus.self, from: Data(statusJson.utf8))
        #expect(status.connected == true)
        #expect(status.clientId == 12)
        #expect(status.accessibilityGranted == true)
        #expect(status.screenRecordingGranted == false)
        #expect(status.dryRunDefault == true)
        #expect(status.privacyBlacklistCount == 8)
        #expect(status.recentActionsCount == 3)
        let statusBack = try JSONDecoder().decode(DiveExecutorStatus.self, from: JSONEncoder().encode(status))
        #expect(statusBack == status)

        let envJson = """
        {
          "request_id": "dive-req-88",
          "command": "execute",
          "payload": {
            "action": { "kind": "click_element", "mark_id": 1 },
            "dry_run": true
          },
          "timeout_ms": 20000
        }
        """
        let env = try JSONDecoder().decode(DiveCommandEnvelope.self, from: Data(envJson.utf8))
        #expect(env.requestId == "dive-req-88")
        #expect(env.command == .execute)
        #expect(env.payload.objectValue?["dry_run"] == .bool(true))
        #expect(env.timeoutMs == 20_000)
        let envBack = try JSONDecoder().decode(DiveCommandEnvelope.self, from: JSONEncoder().encode(env))
        #expect(envBack == env)

        let auditJson = """
        {
          "id": "dive-audit-1",
          "request_id": "dive-req-88",
          "command": "observe",
          "summary": "已抓取 Xcode 前台窗口",
          "dry_run": false,
          "executed": true,
          "aborted": false,
          "risk_level": "low",
          "created_at": 1767225901000
        }
        """
        let audit = try JSONDecoder().decode(DiveAuditRecord.self, from: Data(auditJson.utf8))
        #expect(audit.command == .observe)
        #expect(audit.executed == true)
        let auditBack = try JSONDecoder().decode(DiveAuditRecord.self, from: JSONEncoder().encode(audit))
        #expect(auditBack == audit)

        let chatJson = """
        {
          "user_message": {
            "id": "msg-u-1",
            "role": "user",
            "content": "帮我看下当前屏幕状态并汇总当前内存和费用",
            "source": "floating_bar",
            "tool_calls": [],
            "created_at": 1767225910000
          },
          "assistant_message": {
            "id": "msg-a-1",
            "role": "assistant",
            "content": "已完成桌面与控制面双臂巡检。",
            "source": "floating_bar",
            "tool_calls": [
              {
                "id": "tc-1",
                "tool_name": "dive_observe",
                "arguments_json": "{}",
                "output_summary": "已抓取 Xcode",
                "success": true,
                "duration_ms": 18
              }
            ],
            "created_at": 1767225910100
          },
          "tool_calls": [
            {
              "id": "tc-1",
              "tool_name": "dive_observe",
              "arguments_json": "{}",
              "output_summary": "已抓取 Xcode",
              "success": true,
              "duration_ms": 18
            },
            {
              "id": "tc-2",
              "tool_name": "memory_and_cost_report",
              "arguments_json": "{}",
              "output_summary": "Daemon RSS=18.2 MiB",
              "success": true,
              "duration_ms": 6
            }
          ],
          "provider_used": "deterministic"
        }
        """
        let chat = try JSONDecoder().decode(BotChatResult.self, from: Data(chatJson.utf8))
        #expect(chat.userMessage.source == "floating_bar")
        #expect(chat.toolCalls.count == 2)
        #expect(chat.toolCalls[0].toolName == "dive_observe")
        #expect(chat.toolCalls[1].toolName == "memory_and_cost_report")
        #expect(chat.providerUsed == "deterministic")
        let chatBack = try JSONDecoder().decode(BotChatResult.self, from: JSONEncoder().encode(chat))
        #expect(chatBack == chat)
    }
}
