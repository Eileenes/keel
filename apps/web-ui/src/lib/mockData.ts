// 独立浏览器预览高仿真本地 Mock 数据引擎
// 当 Web UI 运行在普通浏览器（非 WKWebView keelBridge 环境）时无缝接管 JSON-RPC 2.0 调用

import type {
  AgentKind,
  AvailableAgentInfo,
  CheckpointRestoreResult,
  CheckpointTrigger,
  CiCheckItem,
  ConflictRadarReport,
  CostSummary,
  DaemonInfo,
  DesignDispatchResult,
  DispatchAnnotationsResponse,
  EnqueuePromptResult,
  ExtensionGatewayStatus,
  ExtensionGatewayToggleResult,
  FeedCiResult,
  GitDiffFile,
  GitDiffResponse,
  GlobalMemorySummary,
  KeelEventMethod,
  PermissionDecision,
  PermissionRequest,
  PermissionRespondResponse,
  PickWinnerResponse,
  PrChecksResult,
  PrCreateResult,
  QueuedPromptItem,
  RaceGroup,
  Repo,
  ReviewAnnotation,
  ReviewListResponse,
  SessionCostUsage,
  SyncStrategy,
  WorktreeCheckpoint,
  WorktreeFileConflict,
  WorktreeListItem,
  WorktreeSyncResult,
} from './types';

const MB = 1024 * 1024;
const now = Date.now();

/** 模拟本地 Daemon 完整状态机 */
class KeelMockEngine {
  private eventListener: ((method: KeelEventMethod, params: unknown) => void) | null = null;

  private daemonInfo: DaemonInfo = {
    version: '0.1.0-alpha',
    pid: 48219,
    uptime_sec: 5420,
    daemon_rss_bytes: 19 * MB,
    socket_path: '~/.keel/keel.sock',
    listening_tcp_ports: 0,
  };

  /** Chrome Design Mode 扩展网关状态（默认彻底关闭，0 监听端口） */
  private extensionGateway: {
    enabled: boolean;
    listen_addr: string | null;
    pairing_token: string | null;
  } = {
    enabled: false,
    listen_addr: null,
    pairing_token: null,
  };

  private repos: Repo[] = [
    {
      id: 'repo-keel',
      name: 'keel',
      root_path: '/Users/dev/workspace/keel',
      default_branch: 'main',
      created_at: now - 1000 * 60 * 60 * 48,
    },
    {
      id: 'repo-gateway',
      name: 'nexus-gateway',
      root_path: '/Users/dev/workspace/nexus-gateway',
      default_branch: 'main',
      created_at: now - 1000 * 60 * 60 * 96,
    },
  ];

  private worktrees: WorktreeListItem[] = [
    {
      worktree: {
        id: 'wt-auth-refactor',
        repo_id: 'repo-keel',
        name: 'feat/uds-token-guard',
        branch: 'keel/feat-uds-token-guard',
        base_ref: 'main',
        worktree_path: '/Users/dev/workspace/keel/.keel/worktrees/feat-uds-token-guard',
        allocated_port: 14010,
        status: 'active',
        created_at: now - 1000 * 60 * 42,
      },
      session: {
        id: 'sess-claude-01',
        stream_id: 101,
        worktree_id: 'wt-auth-refactor',
        agent_kind: 'claude',
        transport_mode: 'pty',
        state: 'working',
        pgid: 49100,
        resume_token: 'res_claude_881a',
        last_rss_bytes: 342 * MB,
        peak_rss_bytes: 418 * MB,
        updated_at: now - 1000 * 14,
      },
      metrics: {
        session_id: 'sess-claude-01',
        worktree_id: 'wt-auth-refactor',
        total_rss_bytes: 342 * MB,
        agent_rss_bytes: 168 * MB,
        mcp_rss_bytes: 132 * MB,
        dev_server_rss_bytes: 42 * MB,
        listening_ports: [14010],
        processes: [
          {
            pid: 49100,
            ppid: 48219,
            name: 'claude',
            command: 'claude --dangerously-skip-permissions',
            category: 'agent',
            rss_bytes: 168 * MB,
            listening_ports: [],
          },
          {
            pid: 49118,
            ppid: 49100,
            name: 'node',
            command: 'npx -y @modelcontextprotocol/server-filesystem /Users/dev/workspace/keel',
            category: 'mcp',
            rss_bytes: 94 * MB,
            listening_ports: [],
          },
          {
            pid: 49125,
            ppid: 49100,
            name: 'uvx',
            command: 'uvx mcp-server-git --repository .',
            category: 'mcp',
            rss_bytes: 38 * MB,
            listening_ports: [],
          },
          {
            pid: 49141,
            ppid: 49100,
            name: 'vite',
            command: 'vite --port 14010',
            category: 'dev_server',
            rss_bytes: 42 * MB,
            listening_ports: [14010],
          },
        ],
        sampled_at: now - 2500,
      },
    },
    {
      worktree: {
        id: 'wt-frame-codec',
        repo_id: 'repo-keel',
        name: 'perf/zero-copy-frame',
        branch: 'keel/perf-zero-copy-frame',
        base_ref: 'main',
        worktree_path: '/Users/dev/workspace/keel/.keel/worktrees/perf-zero-copy-frame',
        allocated_port: 14020,
        status: 'active',
        created_at: now - 1000 * 60 * 35,
      },
      session: {
        id: 'sess-codex-02',
        stream_id: 102,
        worktree_id: 'wt-frame-codec',
        agent_kind: 'codex',
        transport_mode: 'pty',
        state: 'working',
        pgid: 49210,
        resume_token: 'res_codex_120f',
        last_rss_bytes: 276 * MB,
        peak_rss_bytes: 312 * MB,
        updated_at: now - 1000 * 9,
      },
      metrics: {
        session_id: 'sess-codex-02',
        worktree_id: 'wt-frame-codec',
        total_rss_bytes: 276 * MB,
        agent_rss_bytes: 144 * MB,
        mcp_rss_bytes: 132 * MB,
        dev_server_rss_bytes: 0,
        listening_ports: [],
        processes: [
          {
            pid: 49210,
            ppid: 48219,
            name: 'codex',
            command: 'codex --full-auto',
            category: 'agent',
            rss_bytes: 144 * MB,
            listening_ports: [],
          },
          {
            pid: 49222,
            ppid: 49210,
            name: 'node',
            command: 'npx -y @modelcontextprotocol/server-filesystem /Users/dev/workspace/keel',
            category: 'mcp',
            rss_bytes: 94 * MB,
            listening_ports: [],
          },
          {
            pid: 49231,
            ppid: 49210,
            name: 'uvx',
            command: 'uvx mcp-server-git --repository .',
            category: 'mcp',
            rss_bytes: 38 * MB,
            listening_ports: [],
          },
        ],
        sampled_at: now - 2500,
      },
    },
    {
      worktree: {
        id: 'wt-webhook-retry',
        repo_id: 'repo-gateway',
        name: 'fix/webhook-backoff',
        branch: 'keel/fix-webhook-backoff',
        base_ref: 'main',
        worktree_path: '/Users/dev/workspace/nexus-gateway/.keel/worktrees/fix-webhook-backoff',
        allocated_port: 14030,
        status: 'active',
        created_at: now - 1000 * 60 * 28,
      },
      session: {
        id: 'sess-claude-03',
        stream_id: 103,
        worktree_id: 'wt-webhook-retry',
        agent_kind: 'claude',
        transport_mode: 'acp',
        state: 'waiting_permission',
        pgid: 49312,
        resume_token: 'res_claude_901c',
        last_rss_bytes: 318 * MB,
        peak_rss_bytes: 364 * MB,
        updated_at: now - 1000 * 52,
      },
      metrics: {
        session_id: 'sess-claude-03',
        worktree_id: 'wt-webhook-retry',
        total_rss_bytes: 318 * MB,
        agent_rss_bytes: 152 * MB,
        mcp_rss_bytes: 98 * MB,
        dev_server_rss_bytes: 68 * MB,
        listening_ports: [14030],
        processes: [
          {
            pid: 49312,
            ppid: 48219,
            name: 'claude',
            command: 'claude --output-format stream-json',
            category: 'agent',
            rss_bytes: 152 * MB,
            listening_ports: [],
          },
          {
            pid: 49330,
            ppid: 49312,
            name: 'node',
            command: 'npx -y @modelcontextprotocol/server-filesystem /Users/dev/workspace/nexus-gateway',
            category: 'mcp',
            rss_bytes: 98 * MB,
            listening_ports: [],
          },
          {
            pid: 49345,
            ppid: 49312,
            name: 'cargo',
            command: 'cargo run -- --port 14030',
            category: 'dev_server',
            rss_bytes: 68 * MB,
            listening_ports: [14030],
          },
        ],
        sampled_at: now - 2500,
      },
    },
    {
      worktree: {
        id: 'wt-rate-limiter',
        repo_id: 'repo-gateway',
        name: 'race-01/acp-limiter',
        branch: 'keel/race-01-acp-limiter',
        base_ref: 'main',
        worktree_path: '/Users/dev/workspace/nexus-gateway/.keel/worktrees/race-01-acp-limiter',
        allocated_port: 14040,
        status: 'active',
        created_at: now - 1000 * 60 * 65,
      },
      session: {
        id: 'sess-acp-04',
        stream_id: 104,
        worktree_id: 'wt-rate-limiter',
        agent_kind: 'acp',
        transport_mode: 'acp',
        state: 'done',
        pgid: 49400,
        resume_token: 'res_acp_774b',
        last_rss_bytes: 184 * MB,
        peak_rss_bytes: 295 * MB,
        updated_at: now - 1000 * 60 * 4,
      },
      metrics: {
        session_id: 'sess-acp-04',
        worktree_id: 'wt-rate-limiter',
        total_rss_bytes: 184 * MB,
        agent_rss_bytes: 92 * MB,
        mcp_rss_bytes: 92 * MB,
        dev_server_rss_bytes: 0,
        listening_ports: [],
        processes: [
          {
            pid: 49400,
            ppid: 48219,
            name: 'keel-acp-bridge',
            command: 'keel-acp-bridge --provider gemini',
            category: 'agent',
            rss_bytes: 92 * MB,
            listening_ports: [],
          },
          {
            pid: 49419,
            ppid: 49400,
            name: 'node',
            command: 'npx -y @modelcontextprotocol/server-filesystem /Users/dev/workspace/nexus-gateway',
            category: 'mcp',
            rss_bytes: 92 * MB,
            listening_ports: [],
          },
        ],
        sampled_at: now - 2500,
      },
    },
    {
      worktree: {
        id: 'wt-race-claude',
        repo_id: 'repo-gateway',
        name: 'race-01/claude-limiter',
        branch: 'keel/race-01-claude-limiter',
        base_ref: 'main',
        worktree_path: '/Users/dev/workspace/nexus-gateway/.keel/worktrees/race-01-claude-limiter',
        allocated_port: 14050,
        status: 'active',
        created_at: now - 1000 * 60 * 65,
      },
      session: {
        id: 'sess-claude-05',
        stream_id: 105,
        worktree_id: 'wt-race-claude',
        agent_kind: 'claude',
        transport_mode: 'pty',
        state: 'idle',
        pgid: 49500,
        resume_token: 'res_claude_402d',
        last_rss_bytes: 214 * MB,
        peak_rss_bytes: 380 * MB,
        updated_at: now - 1000 * 60 * 6,
      },
      metrics: {
        session_id: 'sess-claude-05',
        worktree_id: 'wt-race-claude',
        total_rss_bytes: 214 * MB,
        agent_rss_bytes: 120 * MB,
        mcp_rss_bytes: 94 * MB,
        dev_server_rss_bytes: 0,
        listening_ports: [],
        processes: [],
        sampled_at: now - 2500,
      },
    },
    {
      worktree: {
        id: 'wt-legacy-migrator',
        repo_id: 'repo-keel',
        name: 'chore/sqlite-wal-prune',
        branch: 'keel/chore-sqlite-wal-prune',
        base_ref: 'main',
        worktree_path: '/Users/dev/workspace/keel/.keel/worktrees/chore-sqlite-wal-prune',
        allocated_port: 14060,
        status: 'active',
        created_at: now - 1000 * 60 * 180,
      },
      session: {
        id: 'sess-codex-06',
        stream_id: 106,
        worktree_id: 'wt-legacy-migrator',
        agent_kind: 'codex',
        transport_mode: 'pty',
        state: 'suspended',
        pgid: 49610,
        resume_token: 'res_codex_550e',
        last_rss_bytes: 14 * MB,
        peak_rss_bytes: 268 * MB,
        updated_at: now - 1000 * 60 * 32,
      },
      metrics: {
        session_id: 'sess-codex-06',
        worktree_id: 'wt-legacy-migrator',
        total_rss_bytes: 14 * MB,
        agent_rss_bytes: 14 * MB,
        mcp_rss_bytes: 0,
        dev_server_rss_bytes: 0,
        listening_ports: [],
        processes: [],
        sampled_at: now - 2500,
      },
    },
  ];

  private pendingPermissions: PermissionRequest[] = [
    {
      request_id: 'perm-001',
      session_id: 'sess-claude-03',
      worktree_id: 'wt-webhook-retry',
      tool_name: 'bash',
      description: '运行集成测试验证 Webhook 指数退避重试与死信队列写入',
      command_preview: 'cargo test --test webhook_backoff_e2e -- --nocapture',
      created_at: now - 1000 * 50,
    },
  ];

  private diffsByWorktree: Record<string, GitDiffResponse> = {
    'wt-auth-refactor': {
      worktree_id: 'wt-auth-refactor',
      commit_hash: 'a4f83d29c10e77b3',
      files: [
        {
          path: 'crates/keel-daemon/src/uds_server.rs',
          old_path: null,
          status: 'modified',
          additions: 14,
          deletions: 4,
          is_binary: false,
          hunks: [
            {
              header: '@@ -42,10 +42,20 @@ pub async fn bind_secure_uds(path: &Path) -> Result<UnixListener> {',
              old_start: 42,
              old_lines: 10,
              new_start: 42,
              new_lines: 20,
              lines: [
                {
                  kind: 'context',
                  old_line: 42,
                  new_line: 42,
                  content: '    if path.exists() {',
                },
                {
                  kind: 'del',
                  old_line: 43,
                  new_line: null,
                  content: '        std::fs::remove_file(path)?;',
                },
                {
                  kind: 'add',
                  old_line: null,
                  new_line: 43,
                  content: '        // 仅清理僵尸 Socket，避免误删仍在运行中的 Daemon 套接字',
                },
                {
                  kind: 'add',
                  old_line: null,
                  new_line: 44,
                  content: '        ensure_stale_socket_cleanup(path).await?;',
                },
                {
                  kind: 'context',
                  old_line: 44,
                  new_line: 45,
                  content: '    }',
                },
                {
                  kind: 'context',
                  old_line: 45,
                  new_line: 46,
                  content: '    let listener = UnixListener::bind(path)?;',
                },
                {
                  kind: 'del',
                  old_line: 46,
                  new_line: null,
                  content: '    // TODO: tighten permissions',
                },
                {
                  kind: 'add',
                  old_line: null,
                  new_line: 47,
                  content: '    #[cfg(unix)]',
                },
                {
                  kind: 'add',
                  old_line: null,
                  new_line: 48,
                  content: '    {',
                },
                {
                  kind: 'add',
                  old_line: null,
                  new_line: 49,
                  content: '        use std::os::unix::fs::PermissionsExt;',
                },
                {
                  kind: 'add',
                  old_line: null,
                  new_line: 50,
                  content: '        let perms = std::fs::Permissions::from_mode(0o600);',
                },
                {
                  kind: 'add',
                  old_line: null,
                  new_line: 51,
                  content: '        std::fs::set_permissions(path, perms)?;',
                },
                {
                  kind: 'add',
                  old_line: null,
                  new_line: 52,
                  content: '    }',
                },
                {
                  kind: 'context',
                  old_line: 47,
                  new_line: 53,
                  content: '    Ok(listener)',
                },
              ],
            },
          ],
        },
        {
          path: 'crates/keel-daemon/src/auth_peer.rs',
          old_path: null,
          status: 'added',
          additions: 12,
          deletions: 0,
          is_binary: false,
          hunks: [
            {
              header: '@@ -0,0 +1,12 @@',
              old_start: 0,
              old_lines: 0,
              new_start: 1,
              new_lines: 12,
              lines: [
                {
                  kind: 'add',
                  old_line: null,
                  new_line: 1,
                  content: 'use tokio::net::UnixStream;',
                },
                {
                  kind: 'add',
                  old_line: null,
                  new_line: 2,
                  content: '',
                },
                {
                  kind: 'add',
                  old_line: null,
                  new_line: 3,
                  content: '/// 校验 UDS 对端进程 UID 是否与当前用户一致，防止同机越权连接',
                },
                {
                  kind: 'add',
                  old_line: null,
                  new_line: 4,
                  content: 'pub fn verify_peer_uid(stream: &UnixStream) -> std::io::Result<()> {',
                },
                {
                  kind: 'add',
                  old_line: null,
                  new_line: 5,
                  content: '    let cred = stream.peer_cred()?;',
                },
                {
                  kind: 'add',
                  old_line: null,
                  new_line: 6,
                  content: '    let current_uid = unsafe { libc::geteuid() };',
                },
                {
                  kind: 'add',
                  old_line: null,
                  new_line: 7,
                  content: '    if cred.uid() != current_uid {',
                },
                {
                  kind: 'add',
                  old_line: null,
                  new_line: 8,
                  content: '        return Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "UID mismatch"));',
                },
                {
                  kind: 'add',
                  old_line: null,
                  new_line: 9,
                  content: '    }',
                },
                {
                  kind: 'add',
                  old_line: null,
                  new_line: 10,
                  content: '    Ok(())',
                },
                {
                  kind: 'add',
                  old_line: null,
                  new_line: 11,
                  content: '}',
                },
              ],
            },
          ],
        },
        {
          path: 'crates/keel-daemon/Cargo.toml',
          old_path: null,
          status: 'modified',
          additions: 2,
          deletions: 0,
          is_binary: false,
          hunks: [
            {
              header: '@@ -14,3 +14,5 @@ tokio = { version = "1", features = ["full"] }',
              old_start: 14,
              old_lines: 3,
              new_start: 14,
              new_lines: 5,
              lines: [
                { kind: 'context', old_line: 14, new_line: 14, content: 'serde_json = "1"' },
                { kind: 'add', old_line: null, new_line: 15, content: 'libc = "0.2"' },
                { kind: 'add', old_line: null, new_line: 16, content: 'tracing = "0.1"' },
              ],
            },
          ],
        },
      ],
    },
    // 故意与 wt-auth-refactor 同时触碰 uds_server.rs，默认演示 1 个跨 Worktree 冲突雷达撞车文件
    'wt-frame-codec': {
      worktree_id: 'wt-frame-codec',
      commit_hash: 'b7e1209c441100aa',
      files: [
        {
          path: 'crates/keel-daemon/src/uds_server.rs',
          old_path: null,
          status: 'modified',
          additions: 9,
          deletions: 3,
          is_binary: false,
          hunks: [
            {
              header: '@@ -118,8 +118,14 @@ async fn flush_outbound_frames(writer: &mut WriteHalf<UnixStream>) {',
              old_start: 118,
              old_lines: 8,
              new_start: 118,
              new_lines: 14,
              lines: [
                { kind: 'context', old_line: 118, new_line: 118, content: '    while let Some(frame) = rx.recv().await {' },
                { kind: 'del', old_line: 119, new_line: null, content: '        let buf = frame.encode_to_vec();' },
                { kind: 'del', old_line: 120, new_line: null, content: '        writer.write_all(&buf).await?;' },
                { kind: 'add', old_line: null, new_line: 119, content: '        // 零拷贝写出帧头与共享 Bytes 载荷，避免多余内存分配' },
                { kind: 'add', old_line: null, new_line: 120, content: '        write_frame_vectored(writer, &frame).await?;' },
                { kind: 'context', old_line: 121, new_line: 121, content: '    }' },
              ],
            },
          ],
        },
      ],
    },
    'wt-rate-limiter': {
      worktree_id: 'wt-rate-limiter',
      commit_hash: 'e91b42c88d105f01',
      files: [
        {
          path: 'src/middleware/token_bucket.rs',
          old_path: null,
          status: 'modified',
          additions: 11,
          deletions: 3,
          is_binary: false,
          hunks: [
            {
              header: '@@ -28,7 +28,15 @@ impl TokenBucket {',
              old_start: 28,
              old_lines: 7,
              new_start: 28,
              new_lines: 15,
              lines: [
                { kind: 'context', old_line: 28, new_line: 28, content: '    pub fn try_acquire(&self, cost: u64) -> RateDecision {' },
                { kind: 'del', old_line: 29, new_line: null, content: '        let mut guard = self.inner.lock().unwrap();' },
                { kind: 'add', old_line: null, new_line: 29, content: '        // 使用无锁 CAS 循环避免高并发下线程切换抖动' },
                { kind: 'add', old_line: null, new_line: 30, content: '        let now_ns = self.clock.monotonic_nanos();' },
                { kind: 'add', old_line: null, new_line: 31, content: '        self.refill_atomic(now_ns);' },
                { kind: 'add', old_line: null, new_line: 32, content: '        let prev = self.tokens.fetch_sub_checked(cost);' },
                { kind: 'context', old_line: 30, new_line: 33, content: '        if prev >= cost {' },
                { kind: 'context', old_line: 31, new_line: 34, content: '            RateDecision::Allowed' },
                { kind: 'context', old_line: 32, new_line: 35, content: '        } else {' },
                { kind: 'add', old_line: null, new_line: 36, content: '            let retry_after_ms = self.estimate_wait_ms(cost - prev);' },
                { kind: 'add', old_line: null, new_line: 37, content: '            RateDecision::Limited { retry_after_ms }' },
                { kind: 'del', old_line: 33, new_line: null, content: '            RateDecision::Limited' },
                { kind: 'context', old_line: 34, new_line: 38, content: '        }' },
              ],
            },
          ],
        },
      ],
    },
  };

  private annotationsByWorktree: Record<string, ReviewAnnotation[]> = {
    'wt-auth-refactor': [
      {
        id: 'ann-101',
        worktree_id: 'wt-auth-refactor',
        commit_hash: 'a4f83d29c10e77b3',
        file_path: 'crates/keel-daemon/src/uds_server.rs',
        side: 'new',
        line_start: 47,
        line_end: 52,
        code_snippet: '    #[cfg(unix)]\n    {\n        use std::os::unix::fs::PermissionsExt;\n        let perms = std::fs::Permissions::from_mode(0o600);\n        std::fs::set_permissions(path, perms)?;\n    }',
        comment_body: 'UnixListener::bind 之后再 set_permissions 存在极短 TOCTOU 窗口，建议在 bind 前通过 umask 或先绑定临时路径 chmod 0600 再 atomic rename。',
        status: 'open',
        created_at: now - 1000 * 60 * 12,
      },
      {
        id: 'ann-102',
        worktree_id: 'wt-auth-refactor',
        commit_hash: '7c9e210000aa1122',
        file_path: 'crates/keel-daemon/src/auth_peer.rs',
        side: 'new',
        line_start: 6,
        line_end: 8,
        code_snippet: '    let current_uid = unsafe { libc::geteuid() };\n    if cred.uid() != current_uid {',
        comment_body: '尽量避免直接引入 unsafe libc::geteuid()，可使用 nix 或 rustix crate 包装的安全接口，同时补充单元测试覆盖 UID 拒绝路径。',
        status: 'open',
        created_at: now - 1000 * 60 * 26,
      },
    ],
    'wt-rate-limiter': [
      {
        id: 'ann-201',
        worktree_id: 'wt-rate-limiter',
        commit_hash: 'e91b42c88d105f01',
        file_path: 'src/middleware/token_bucket.rs',
        side: 'new',
        line_start: 31,
        line_end: 32,
        code_snippet: '        self.refill_atomic(now_ns);\n        let prev = self.tokens.fetch_sub_checked(cost);',
        comment_body: '如果 cost > capacity 需要立即返回 Rejected，否则 retry_after_ms 会无限增大。',
        status: 'open',
        created_at: now - 1000 * 60 * 8,
      },
    ],
  };

  /** Mock 各会话实测 Token 与 USD 成本台账 */
  private sessionCosts: Record<string, SessionCostUsage> = {
    'sess-claude-01': {
      session_id: 'sess-claude-01',
      worktree_id: 'wt-auth-refactor',
      agent_kind: 'claude',
      input_tokens: 18_400,
      output_tokens: 4_120,
      cache_read_tokens: 12_600,
      cache_write_tokens: 2_100,
      estimated_cost_usd: 0.142,
      model_hint: 'claude-sonnet-4-5',
      source: 'output_parser',
      updated_at: now - 1000 * 14,
    },
    'sess-codex-02': {
      session_id: 'sess-codex-02',
      worktree_id: 'wt-frame-codec',
      agent_kind: 'codex',
      input_tokens: 19_200,
      output_tokens: 4_800,
      cache_read_tokens: 0,
      cache_write_tokens: 0,
      estimated_cost_usd: 0.077,
      model_hint: 'gpt-5-codex',
      source: 'output_parser',
      updated_at: now - 1000 * 9,
    },
    'sess-claude-03': {
      session_id: 'sess-claude-03',
      worktree_id: 'wt-webhook-retry',
      agent_kind: 'claude',
      input_tokens: 14_900,
      output_tokens: 3_100,
      cache_read_tokens: 6_400,
      cache_write_tokens: 900,
      estimated_cost_usd: 0.098,
      model_hint: 'claude-sonnet-4-5',
      source: 'hook',
      updated_at: now - 1000 * 52,
    },
    'sess-acp-04': {
      session_id: 'sess-acp-04',
      worktree_id: 'wt-rate-limiter',
      agent_kind: 'acp',
      input_tokens: 16_000,
      output_tokens: 2_800,
      cache_read_tokens: 5_200,
      cache_write_tokens: 0,
      estimated_cost_usd: 0.038,
      model_hint: 'gemini-2.5-pro',
      source: 'acp',
      updated_at: now - 1000 * 60 * 4,
    },
    'sess-claude-05': {
      session_id: 'sess-claude-05',
      worktree_id: 'wt-race-claude',
      agent_kind: 'claude',
      input_tokens: 21_500,
      output_tokens: 5_400,
      cache_read_tokens: 9_200,
      cache_write_tokens: 1_800,
      estimated_cost_usd: 0.114,
      model_hint: 'claude-sonnet-4-5',
      source: 'output_parser',
      updated_at: now - 1000 * 60 * 6,
    },
    'sess-codex-race-01': {
      session_id: 'sess-codex-race-01',
      worktree_id: 'wt-webhook-retry',
      agent_kind: 'codex',
      input_tokens: 16_800,
      output_tokens: 4_100,
      cache_read_tokens: 3_200,
      cache_write_tokens: 0,
      estimated_cost_usd: 0.067,
      model_hint: 'gpt-5-codex',
      source: 'output_parser',
      updated_at: now - 1000 * 60 * 5,
    },
  };

  private races: RaceGroup[] = [
    {
      id: 'race-01',
      repo_id: 'repo-gateway',
      prompt_text: '将网关 TokenBucket 限流器改造为无锁原子实现，返回精确的 retry_after_ms，并通过并发基准测试与单元测试。',
      base_ref: 'main',
      verify_cmd: 'cargo test --package nexus-gateway -- token_bucket',
      winner_wt_id: null,
      status: 'completed',
      created_at: now - 1000 * 60 * 65,
      entries: [
        {
          race_id: 'race-01',
          worktree_id: 'wt-rate-limiter',
          session_id: 'sess-acp-04',
          agent_kind: 'acp',
          state: 'done',
          verify_status: 'passed',
          verify_output:
            'running 14 tests\ntest middleware::token_bucket::tests::concurrent_cas_burst ... ok\ntest middleware::token_bucket::tests::retry_after_precision ... ok\ntest middleware::token_bucket::tests::zero_cost_noop ... ok\n\ntest result: ok. 14 passed; 0 failed; 0 ignored; finished in 0.42s',
          duration_ms: 48200,
          peak_rss_bytes: 295 * MB,
          files_changed: 3,
          lines_added: 146,
          lines_deleted: 42,
          estimated_cost_usd: 0.038,
          input_tokens: 16_000,
          output_tokens: 2_800,
          cache_read_tokens: 5_200,
        },
        {
          race_id: 'race-01',
          worktree_id: 'wt-race-claude',
          session_id: 'sess-claude-05',
          agent_kind: 'claude',
          state: 'idle',
          verify_status: 'failed',
          verify_output:
            'running 14 tests\ntest middleware::token_bucket::tests::concurrent_cas_burst ... ok\ntest middleware::token_bucket::tests::retry_after_precision ... FAILED\n\nthread panicked at src/middleware/token_bucket.rs:94:9:\nassertion `left == right` failed: expected retry_after_ms >= 250, got 0\nnote: run with `RUST_BACKTRACE=1` environment variable to display a backtrace',
          duration_ms: 63400,
          peak_rss_bytes: 380 * MB,
          files_changed: 4,
          lines_added: 218,
          lines_deleted: 65,
          estimated_cost_usd: 0.114,
          input_tokens: 21_500,
          output_tokens: 5_400,
          cache_read_tokens: 9_200,
        },
        {
          race_id: 'race-01',
          worktree_id: 'wt-webhook-retry',
          session_id: 'sess-codex-race-01',
          agent_kind: 'codex',
          state: 'done',
          verify_status: 'passed',
          verify_output:
            'running 14 tests\ntest middleware::token_bucket::tests::concurrent_cas_burst ... ok\ntest middleware::token_bucket::tests::retry_after_precision ... ok\n\ntest result: ok. 14 passed; 0 failed; finished in 0.51s',
          duration_ms: 54900,
          peak_rss_bytes: 312 * MB,
          files_changed: 2,
          lines_added: 132,
          lines_deleted: 39,
          estimated_cost_usd: 0.067,
          input_tokens: 16_800,
          output_tokens: 4_100,
          cache_read_tokens: 3_200,
        },
      ],
    },
  ];

  /** 记录 Mock 中已同步过主分支的 Worktree 最新 HEAD */
  private syncedWorktreeHeads = new Map<string, string>();
  /** 记录 Mock 中已创建的 PR 信息 */
  private prsByWorktree = new Map<string, PrCreateResult>();
  /** 记录 Mock 中各 Worktree 的 CI 检查结果 */
  private ciChecksByWorktree = new Map<string, PrChecksResult>();
  private prSeq = 142;

  /** Mock 轮次快照列表（按 worktree_id 映射） */
  private checkpointsByWorktree: Record<string, WorktreeCheckpoint[]> = {
    'wt-auth-refactor': [
      {
        id: 'cp-mock-2',
        worktree_id: 'wt-auth-refactor',
        seq: 2,
        label: '补充 peer_cred UID 校验',
        trigger: 'before_dispatch',
        head_commit: 'a4f83d29c10e77b3',
        snapshot_oid: '2b8f91d0e442c8a1',
        snapshot_ref: 'refs/keel/checkpoints/wt-auth-refactor/2',
        files_changed: 2,
        created_at: now - 1000 * 60 * 14,
      },
      {
        id: 'cp-mock-1',
        worktree_id: 'wt-auth-refactor',
        seq: 1,
        label: 'Round 1：初版 UDS 0o600 加固',
        trigger: 'manual',
        head_commit: 'a4f83d29c10e77b3',
        snapshot_oid: '1a7c30f9910e4d22',
        snapshot_ref: 'refs/keel/checkpoints/wt-auth-refactor/1',
        files_changed: 1,
        created_at: now - 1000 * 60 * 28,
      },
    ],
  };

  /** Mock 每个快照 ID 对应的代码树 Diff 快照（相对基准提交） */
  private checkpointDiffSnapshots: Record<string, GitDiffResponse> = {
    'cp-mock-1': {
      worktree_id: 'wt-auth-refactor',
      commit_hash: '1a7c30f9910e4d22',
      files: [
        {
          path: 'crates/keel-daemon/src/uds_server.rs',
          old_path: null,
          status: 'modified',
          additions: 5,
          deletions: 2,
          is_binary: false,
          hunks: [
            {
              header: '@@ -42,7 +42,10 @@ pub async fn bind_secure_uds(path: &Path) -> Result<UnixListener> {',
              old_start: 42,
              old_lines: 7,
              new_start: 42,
              new_lines: 10,
              lines: [
                { kind: 'context', old_line: 42, new_line: 42, content: '    if path.exists() {' },
                { kind: 'del', old_line: 43, new_line: null, content: '        std::fs::remove_file(path)?;' },
                { kind: 'add', old_line: null, new_line: 43, content: '        let _ = std::fs::remove_file(path);' },
                { kind: 'context', old_line: 44, new_line: 44, content: '    }' },
                { kind: 'context', old_line: 45, new_line: 45, content: '    let listener = UnixListener::bind(path)?;' },
                { kind: 'del', old_line: 46, new_line: null, content: '    // TODO: tighten permissions' },
                { kind: 'add', old_line: null, new_line: 46, content: '    #[cfg(unix)]' },
                { kind: 'add', old_line: null, new_line: 47, content: '    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;' },
                { kind: 'context', old_line: 47, new_line: 48, content: '    Ok(listener)' },
              ],
            },
          ],
        },
      ],
    },
    'cp-mock-2': {
      worktree_id: 'wt-auth-refactor',
      commit_hash: '2b8f91d0e442c8a1',
      files: [
        {
          path: 'crates/keel-daemon/src/uds_server.rs',
          old_path: null,
          status: 'modified',
          additions: 14,
          deletions: 4,
          is_binary: false,
          hunks: [
            {
              header: '@@ -42,10 +42,20 @@ pub async fn bind_secure_uds(path: &Path) -> Result<UnixListener> {',
              old_start: 42,
              old_lines: 10,
              new_start: 42,
              new_lines: 20,
              lines: [
                { kind: 'context', old_line: 42, new_line: 42, content: '    if path.exists() {' },
                { kind: 'del', old_line: 43, new_line: null, content: '        std::fs::remove_file(path)?;' },
                { kind: 'add', old_line: null, new_line: 43, content: '        // 仅清理僵尸 Socket，避免误删仍在运行中的 Daemon 套接字' },
                { kind: 'add', old_line: null, new_line: 44, content: '        ensure_stale_socket_cleanup(path).await?;' },
                { kind: 'context', old_line: 44, new_line: 45, content: '    }' },
                { kind: 'context', old_line: 45, new_line: 46, content: '    let listener = UnixListener::bind(path)?;' },
                { kind: 'del', old_line: 46, new_line: null, content: '    // TODO: tighten permissions' },
                { kind: 'add', old_line: null, new_line: 47, content: '    #[cfg(unix)]' },
                { kind: 'add', old_line: null, new_line: 48, content: '    {' },
                { kind: 'add', old_line: null, new_line: 49, content: '        use std::os::unix::fs::PermissionsExt;' },
                { kind: 'add', old_line: null, new_line: 50, content: '        let perms = std::fs::Permissions::from_mode(0o600);' },
                { kind: 'add', old_line: null, new_line: 51, content: '        std::fs::set_permissions(path, perms)?;' },
                { kind: 'add', old_line: null, new_line: 52, content: '    }' },
                { kind: 'context', old_line: 47, new_line: 53, content: '    Ok(listener)' },
              ],
            },
          ],
        },
        {
          path: 'crates/keel-daemon/src/auth_peer.rs',
          old_path: null,
          status: 'added',
          additions: 11,
          deletions: 0,
          is_binary: false,
          hunks: [
            {
              header: '@@ -0,0 +1,11 @@',
              old_start: 0,
              old_lines: 0,
              new_start: 1,
              new_lines: 11,
              lines: [
                { kind: 'add', old_line: null, new_line: 1, content: 'use tokio::net::UnixStream;' },
                { kind: 'add', old_line: null, new_line: 2, content: '' },
                { kind: 'add', old_line: null, new_line: 3, content: 'pub fn verify_peer_uid(stream: &UnixStream) -> std::io::Result<()> {' },
                { kind: 'add', old_line: null, new_line: 4, content: '    let cred = stream.peer_cred()?;' },
                { kind: 'add', old_line: null, new_line: 5, content: '    let current_uid = unsafe { libc::geteuid() };' },
                { kind: 'add', old_line: null, new_line: 6, content: '    if cred.uid() != current_uid {' },
                { kind: 'add', old_line: null, new_line: 7, content: '        return Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "UID mismatch"));' },
                { kind: 'add', old_line: null, new_line: 8, content: '    }' },
                { kind: 'add', old_line: null, new_line: 9, content: '    Ok(())' },
                { kind: 'add', old_line: null, new_line: 10, content: '}' },
              ],
            },
          ],
        },
      ],
    },
  };

  /** 在 Mock 中记录一条零污染轮次快照并保存当前工作区 Diff 镜像 */
  private createMockCheckpoint(
    worktreeId: string,
    label: string | undefined,
    trigger: CheckpointTrigger,
  ): WorktreeCheckpoint {
    const existingList = this.checkpointsByWorktree[worktreeId] ?? [];
    const nextSeq = existingList.reduce((m, c) => Math.max(m, c.seq), 0) + 1;
    const currentDiff = structuredClone(
      this.diffsByWorktree[worktreeId] ?? {
        worktree_id: worktreeId,
        commit_hash: 'c821f09a3b44d112',
        files: [],
      },
    );
    const oid = `${Date.now().toString(16)}${nextSeq.toString(16).padStart(4, '0')}9e4b1c2a`
      .slice(-16)
      .padStart(16, '0');
    const resolvedLabel =
      label?.trim() ||
      (trigger === 'before_restore'
        ? '回滚前自动备份'
        : trigger === 'before_dispatch'
          ? `派发批注前 #${nextSeq}`
          : trigger === 'before_sync'
            ? `同步基准前 #${nextSeq}`
            : `手动快照 #${nextSeq}`);

    const cp: WorktreeCheckpoint = {
      id: `cp-${Date.now().toString(36)}-${nextSeq}`,
      worktree_id: worktreeId,
      seq: nextSeq,
      label: resolvedLabel,
      trigger,
      head_commit: currentDiff.commit_hash || 'a4f83d29c10e77b3',
      snapshot_oid: oid,
      snapshot_ref: `refs/keel/checkpoints/${worktreeId}/${nextSeq}`,
      files_changed: currentDiff.files.length,
      created_at: Date.now(),
    };

    currentDiff.commit_hash = oid;
    this.checkpointDiffSnapshots[cp.id] = currentDiff;
    this.checkpointsByWorktree[worktreeId] = [cp, ...existingList];
    this.emit('event.checkpoint_created', { checkpoint: structuredClone(cp) });
    return cp;
  }

  /** 将某个快照树与当前工作区树的文件列表进行高仿真对比 */
  private diffSnapshotAgainstWorking(
    snapshotDiff: GitDiffResponse,
    workingDiff: GitDiffResponse,
  ): GitDiffResponse {
    const snapByPath = new Map(snapshotDiff.files.map((f) => [f.path, f]));
    const workByPath = new Map(workingDiff.files.map((f) => [f.path, f]));
    const allPaths = Array.from(new Set([...snapByPath.keys(), ...workByPath.keys()])).sort();
    const diffFiles: GitDiffFile[] = [];

    for (const filePath of allPaths) {
      const snapFile = snapByPath.get(filePath);
      const workFile = workByPath.get(filePath);
      if (!snapFile && workFile) {
        diffFiles.push(structuredClone({ ...workFile, status: 'added' }));
        continue;
      }
      if (snapFile && !workFile) {
        diffFiles.push({
          path: snapFile.path,
          old_path: snapFile.old_path,
          status: 'deleted',
          additions: 0,
          deletions: snapFile.additions || 1,
          is_binary: snapFile.is_binary,
          hunks: snapFile.hunks.map((h) => ({
            ...h,
            lines: h.lines.map((l) => ({
              kind: 'del' as const,
              old_line: l.new_line ?? l.old_line,
              new_line: null,
              content: l.content,
            })),
          })),
        });
        continue;
      }
      if (snapFile && workFile && JSON.stringify(snapFile.hunks) !== JSON.stringify(workFile.hunks)) {
        const snapLines = snapFile.hunks.flatMap((h) => h.lines.filter((l) => l.kind !== 'del'));
        const workLines = workFile.hunks.flatMap((h) => h.lines.filter((l) => l.kind !== 'del'));
        const lines = [
          ...snapLines
            .filter((sl) => !workLines.some((wl) => wl.content === sl.content))
            .map((sl, idx) => ({
              kind: 'del' as const,
              old_line: idx + 1,
              new_line: null,
              content: sl.content,
            })),
          ...workLines
            .filter((wl) => !snapLines.some((sl) => sl.content === wl.content))
            .map((wl, idx) => ({
              kind: 'add' as const,
              old_line: null,
              new_line: idx + 1,
              content: wl.content,
            })),
        ];
        if (lines.length > 0) {
          const dels = lines.filter((l) => l.kind === 'del').length;
          const adds = lines.filter((l) => l.kind === 'add').length;
          diffFiles.push({
            path: filePath,
            old_path: null,
            status: 'modified',
            additions: adds,
            deletions: dels,
            is_binary: false,
            hunks: [
              {
                header: `@@ -1,${Math.max(1, dels)} +1,${Math.max(1, adds)} @@ 快照对比当前工作区`,
                old_start: 1,
                old_lines: Math.max(1, dels),
                new_start: 1,
                new_lines: Math.max(1, adds),
                lines,
              },
            ],
          });
        }
      }
    }

    return {
      worktree_id: workingDiff.worktree_id,
      commit_hash: snapshotDiff.commit_hash,
      files: diffFiles,
    };
  }

  /** Mock 生态 CLI Agent 探测数据 */
  private availableAgentsList: AvailableAgentInfo[] = [
    {
      kind: 'claude',
      id: 'claude',
      display_name: 'Claude Code',
      binary: 'claude',
      installed: true,
      resolved_path: '/opt/homebrew/bin/claude',
      is_custom: false,
    },
    {
      kind: 'codex',
      id: 'codex',
      display_name: 'Codex',
      binary: 'codex',
      installed: true,
      resolved_path: '/opt/homebrew/bin/codex',
      is_custom: false,
    },
    {
      kind: 'gemini',
      id: 'gemini',
      display_name: 'Gemini CLI',
      binary: 'gemini',
      installed: true,
      resolved_path: '/opt/homebrew/bin/gemini',
      is_custom: false,
    },
    {
      kind: 'opencode',
      id: 'opencode',
      display_name: 'OpenCode',
      binary: 'opencode',
      installed: false,
      resolved_path: null,
      is_custom: false,
    },
    {
      kind: 'aider',
      id: 'aider',
      display_name: 'Aider',
      binary: 'aider',
      installed: true,
      resolved_path: '/Users/dev/.local/bin/aider',
      is_custom: false,
    },
    {
      kind: 'acp',
      id: 'acp',
      display_name: 'ACP Agent',
      binary: 'claude',
      installed: true,
      resolved_path: '/opt/homebrew/bin/claude',
      is_custom: false,
    },
    {
      kind: 'shell',
      id: 'shell',
      display_name: 'Shell',
      binary: '/bin/zsh',
      installed: true,
      resolved_path: '/bin/zsh',
      is_custom: false,
    },
  ];

  /** Mock Steering Queue 排队指令存储（按 session_id 映射） */
  private queueBySession: Record<string, QueuedPromptItem[]> = {
    'sess-claude-01': [
      {
        id: 'q-mock-1',
        session_id: 'sess-claude-01',
        worktree_id: 'wt-auth-refactor',
        prompt_text: '补充 UID 校验失败路径的集成测试并跑通 cargo clippy',
        position: 1,
        status: 'pending',
        created_at: now - 1000 * 55,
        dispatched_at: null,
      },
      {
        id: 'q-mock-2',
        session_id: 'sess-claude-01',
        worktree_id: 'wt-auth-refactor',
        prompt_text: '检查权限位设置后创建 Draft PR 并回传链接',
        position: 2,
        status: 'pending',
        created_at: now - 1000 * 30,
        dispatched_at: null,
      },
    ],
  };

  /** 构建高仿真默认 CI 检查列表（默认包含 2 个通过 + 1 个失败，方便体验一键回灌修复） */
  private ensureMockChecks(worktreeId: string): PrChecksResult {
    const existing = this.ciChecksByWorktree.get(worktreeId);
    if (existing) {
      return structuredClone(existing);
    }

    const wtItem = this.worktrees.find((w) => w.worktree.id === worktreeId);
    const branch = wtItem?.worktree.branch ?? 'keel/feat-demo';
    const repoName =
      this.repos.find((r) => r.id === wtItem?.worktree.repo_id)?.name ?? 'keel';
    const pr = this.prsByWorktree.get(worktreeId);
    const prUrl = pr?.pr_url ?? `https://github.com/keel-dev/${repoName}/pull/142`;

    const checks: CiCheckItem[] = [
      {
        name: 'rustfmt-check',
        state: 'SUCCESS',
        bucket: 'pass',
        workflow: 'Rust CI',
        link: `https://github.com/keel-dev/${repoName}/actions/runs/9482710/job/101`,
      },
      {
        name: 'clippy-workspace',
        state: 'SUCCESS',
        bucket: 'pass',
        workflow: 'Rust CI',
        link: `https://github.com/keel-dev/${repoName}/actions/runs/9482710/job/102`,
      },
      {
        name: 'cargo-test-integration',
        state: 'FAILURE',
        bucket: 'fail',
        workflow: 'Rust CI',
        link: `https://github.com/keel-dev/${repoName}/actions/runs/9482710/job/103`,
      },
    ];

    const created: PrChecksResult = {
      worktree_id: worktreeId,
      branch,
      pr_url: prUrl,
      checks,
      failed_count: 1,
      passed_count: 2,
      pending_count: 0,
      summary: '共 3 项检查：2 通过 / 1 失败 / 0 进行中（失败项：cargo-test-integration）',
    };
    this.ciChecksByWorktree.set(worktreeId, created);
    return structuredClone(created);
  }

  /** 动态扫描同仓库活跃 Worktree 触碰的文件，生成跨分支冲突雷达报告 */
  private computeConflictRadar(targetRepoId?: string): ConflictRadarReport[] {
    const targetRepos = targetRepoId
      ? this.repos.filter((r) => r.id === targetRepoId)
      : this.repos;

    return targetRepos.map((repo) => {
      const activeWts = this.worktrees.filter(
        (item) => item.worktree.status === 'active' && item.worktree.repo_id === repo.id,
      );
      const fileTouches = new Map<string, Array<{ wtId: string; branch: string }>>();

      for (const item of activeWts) {
        const diff = this.diffsByWorktree[item.worktree.id];
        if (!diff) continue;
        const touched = new Set(diff.files.map((f) => f.path));
        for (const filePath of touched) {
          const list = fileTouches.get(filePath) ?? [];
          list.push({ wtId: item.worktree.id, branch: item.worktree.branch });
          fileTouches.set(filePath, list);
        }
      }

      const conflicts: WorktreeFileConflict[] = Array.from(fileTouches.entries())
        .filter(([, touches]) => touches.length >= 2)
        .map(([file_path, touches]) => ({
          file_path,
          worktree_ids: touches.map((t) => t.wtId),
          branches: touches.map((t) => t.branch),
        }))
        .sort((a, b) => {
          if (b.worktree_ids.length !== a.worktree_ids.length) {
            return b.worktree_ids.length - a.worktree_ids.length;
          }
          return a.file_path.localeCompare(b.file_path);
        });

      return {
        repo_id: repo.id,
        scanned_worktrees: activeWts.length,
        conflicts,
        scanned_at: Date.now(),
      };
    });
  }

  /** 注册事件回调（供 bridge.ts 接收 Mock 推送） */
  setEventSink(listener: (method: KeelEventMethod, params: unknown) => void): void {
    this.eventListener = listener;
  }

  private emit(method: KeelEventMethod, params: unknown): void {
    this.eventListener?.(method, params);
  }

  /** 动态计算全局内存与重复 MCP Server 账单 */
  private computeGlobalMemory(): GlobalMemorySummary {
    const activeItems = this.worktrees.filter((item) => item.worktree.status === 'active');
    let totalWorktreesRss = 0;

    // 统计各 MCP Server 命令签名 across active worktrees
    const mcpGroups = new Map<
      string,
      { instance_count: number; total_rss: number; worktree_ids: Set<string>; single_rss: number }
    >();

    for (const item of activeItems) {
      const isSuspended = item.session?.state === 'suspended';
      const wtRss = item.metrics?.total_rss_bytes ?? item.session?.last_rss_bytes ?? 0;
      totalWorktreesRss += wtRss;

      if (isSuspended || !item.metrics) continue;

      for (const proc of item.metrics.processes) {
        if (proc.category !== 'mcp') continue;
        // 提取标准化签名（去掉具体仓库路径尾缀以聚合同类 MCP Server）
        const signature = proc.command.startsWith('npx -y @modelcontextprotocol/server-filesystem')
          ? 'npx -y @modelcontextprotocol/server-filesystem'
          : proc.command;
        const entry = mcpGroups.get(signature) ?? {
          instance_count: 0,
          total_rss: 0,
          worktree_ids: new Set<string>(),
          single_rss: proc.rss_bytes,
        };
        entry.instance_count += 1;
        entry.total_rss += proc.rss_bytes;
        entry.worktree_ids.add(item.worktree.id);
        mcpGroups.set(signature, entry);
      }
    }

    const duplicate_mcp_groups = Array.from(mcpGroups.entries())
      .filter(([, g]) => g.instance_count > 1)
      .map(([server_signature, g]) => ({
        server_signature,
        instance_count: g.instance_count,
        total_rss_bytes: g.total_rss,
        wasted_rss_bytes: Math.max(0, g.total_rss - g.single_rss),
        worktree_ids: Array.from(g.worktree_ids),
      }))
      .sort((a, b) => b.wasted_rss_bytes - a.wasted_rss_bytes);

    return {
      daemon_rss_bytes: this.daemonInfo.daemon_rss_bytes,
      total_worktrees_rss_bytes: totalWorktreesRss,
      duplicate_mcp_groups,
      sampled_at: Date.now(),
    };
  }

  /** 计算全局 Token 与 USD 成本汇总账单 */
  private computeCostSummary(): CostSummary {
    const sessions = Object.values(this.sessionCosts).sort(
      (a, b) => b.updated_at - a.updated_at,
    );
    let totalCostUsd = 0;
    let totalInputTokens = 0;
    let totalOutputTokens = 0;
    let totalCacheReadTokens = 0;
    for (const s of sessions) {
      totalCostUsd += s.estimated_cost_usd;
      totalInputTokens += s.input_tokens;
      totalOutputTokens += s.output_tokens;
      totalCacheReadTokens += s.cache_read_tokens;
    }
    return {
      total_cost_usd: Math.round(totalCostUsd * 1_000_000) / 1_000_000,
      total_input_tokens: totalInputTokens,
      total_output_tokens: totalOutputTokens,
      total_cache_read_tokens: totalCacheReadTokens,
      sessions: structuredClone(sessions),
      sampled_at: Date.now(),
    };
  }

  /** 获取当前 Mock 待审批列表 */
  getPendingPermissions(): PermissionRequest[] {
    return [...this.pendingPermissions];
  }

  /** 统一处理 JSON-RPC 请求 */
  async handleRpc(method: string, params: Record<string, unknown> = {}): Promise<unknown> {
    // 模拟极短本地 UDS 延迟（18~45ms），体现桌面端原生响应感
    await new Promise((r) => setTimeout(r, 25));

    switch (method) {
      case 'daemon.info':
        return { ...this.daemonInfo };

      case 'daemon.available_agents': {
        const repoId = typeof params.repo_id === 'string' ? params.repo_id : undefined;
        const agents = structuredClone(this.availableAgentsList);
        if (repoId === 'repo-keel') {
          agents.push({
            kind: 'custom',
            id: 'keel-reviewer',
            display_name: 'Keel Custom Reviewer',
            binary: 'aider',
            installed: true,
            resolved_path: '/Users/dev/.local/bin/aider',
            is_custom: true,
          });
        }
        return { agents };
      }

      case 'repo.list':
        return { repos: [...this.repos] };

      case 'worktree.list': {
        const repoId = params.repo_id as string | undefined;
        const includeArchived = Boolean(params.include_archived);
        const list = this.worktrees
          .filter((item) => {
            if (repoId && item.worktree.repo_id !== repoId) return false;
            if (!includeArchived && item.worktree.status === 'archived') return false;
            return true;
          })
          .map((item) => {
            // 动态计算该 Worktree 的未提交变更文件数与未解决红笔批注数
            const clone = structuredClone(item);
            clone.dirty_files_count =
              this.diffsByWorktree[item.worktree.id]?.files.length ?? 0;
            clone.open_annotations_count = (
              this.annotationsByWorktree[item.worktree.id] ?? []
            ).filter((ann) => ann.status === 'open').length;
            clone.queued_prompts_count = item.session
              ? (this.queueBySession[item.session.id] ?? []).filter(
                  (q) => q.status === 'pending',
                ).length
              : 0;
            clone.cost = item.session
              ? structuredClone(this.sessionCosts[item.session.id] ?? null)
              : null;
            return clone;
          });
        return { worktrees: list };
      }

      case 'session.suspend': {
        const sessionId = String(params.session_id ?? '');
        const target = this.worktrees.find((w) => w.session?.id === sessionId);
        if (target?.session) {
          target.session.state = 'suspended';
          target.session.last_rss_bytes = 14 * MB;
          target.session.updated_at = Date.now();
          if (target.metrics) {
            target.metrics.total_rss_bytes = 14 * MB;
            target.metrics.agent_rss_bytes = 14 * MB;
            target.metrics.mcp_rss_bytes = 0;
            target.metrics.dev_server_rss_bytes = 0;
          }
          this.emit('event.agent_state', {
            session_id: sessionId,
            worktree_id: target.worktree.id,
            state: 'suspended',
          });
          this.emit('event.global_memory', this.computeGlobalMemory());
        }
        return { suspended: true };
      }

      case 'session.resume': {
        const sessionId = String(params.session_id ?? '');
        const target = this.worktrees.find((w) => w.session?.id === sessionId);
        if (target?.session) {
          target.session.state = 'idle';
          target.session.last_rss_bytes = 196 * MB;
          target.session.updated_at = Date.now();
          if (target.metrics) {
            target.metrics.total_rss_bytes = 196 * MB;
            target.metrics.agent_rss_bytes = 112 * MB;
            target.metrics.mcp_rss_bytes = 84 * MB;
          }
          this.emit('event.agent_state', {
            session_id: sessionId,
            worktree_id: target.worktree.id,
            state: 'idle',
          });
          this.emit('event.global_memory', this.computeGlobalMemory());
        }
        return { resumed: true };
      }

      case 'session.queue_prompt': {
        const sessionId = String(params.session_id ?? '');
        const promptText = String(params.prompt_text ?? '').trim();
        const dispatchIfIdle = Boolean(params.dispatch_if_idle);
        const target = this.worktrees.find((w) => w.session?.id === sessionId);
        if (!target?.session) {
          throw new Error(`未找到会话 ${sessionId}`);
        }
        if (!promptText) {
          throw new Error('排队指令不能为空');
        }
        const list = this.queueBySession[sessionId] ?? [];
        const pendingList = list.filter((q) => q.status === 'pending');
        const isIdleOrDone =
          target.session.state === 'idle' || target.session.state === 'done';
        const maxPos = list.reduce((m, q) => Math.max(m, q.position), 0);

        if (dispatchIfIdle && pendingList.length === 0 && isIdleOrDone) {
          const item: QueuedPromptItem = {
            id: `q-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 6)}`,
            session_id: sessionId,
            worktree_id: target.worktree.id,
            prompt_text: promptText,
            position: maxPos + 1,
            status: 'dispatched',
            created_at: Date.now(),
            dispatched_at: Date.now(),
          };
          list.push(item);
          this.queueBySession[sessionId] = list;
          target.session.state = 'working';
          target.session.updated_at = Date.now();
          this.emit('event.agent_state', {
            session_id: sessionId,
            worktree_id: target.worktree.id,
            state: 'working',
          });
          this.emit('event.queue_updated', {
            session_id: sessionId,
            worktree_id: target.worktree.id,
            pending_count: 0,
          });
          const res: EnqueuePromptResult = {
            item: structuredClone(item),
            dispatched_immediately: true,
            pending_count: 0,
          };
          return res;
        }

        const item: QueuedPromptItem = {
          id: `q-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 6)}`,
          session_id: sessionId,
          worktree_id: target.worktree.id,
          prompt_text: promptText,
          position: Math.max(0, maxPos) + 1,
          status: 'pending',
          created_at: Date.now(),
          dispatched_at: null,
        };
        list.push(item);
        this.queueBySession[sessionId] = list;
        const pendingCount = list.filter((q) => q.status === 'pending').length;
        this.emit('event.queue_updated', {
          session_id: sessionId,
          worktree_id: target.worktree.id,
          pending_count: pendingCount,
        });
        const res: EnqueuePromptResult = {
          item: structuredClone(item),
          dispatched_immediately: false,
          pending_count: pendingCount,
        };
        return res;
      }

      case 'session.list_queue': {
        const sessionId = String(params.session_id ?? '');
        const includeHistory = Boolean(params.include_history);
        const list = this.queueBySession[sessionId] ?? [];
        const sorted = [...list]
          .filter((q) => includeHistory || q.status === 'pending')
          .sort((a, b) => a.position - b.position || a.created_at - b.created_at);
        const pendingCount = list.filter((q) => q.status === 'pending').length;
        return {
          items: structuredClone(sorted),
          pending_count: pendingCount,
        };
      }

      case 'session.remove_queued_prompt': {
        const id = String(params.id ?? '');
        for (const [sid, list] of Object.entries(this.queueBySession)) {
          const item = list.find((q) => q.id === id && q.status === 'pending');
          if (item) {
            item.status = 'cancelled';
            const pendingCount = list.filter((q) => q.status === 'pending').length;
            this.emit('event.queue_updated', {
              session_id: sid,
              worktree_id: item.worktree_id,
              pending_count: pendingCount,
            });
            return { removed: true };
          }
        }
        return { removed: false };
      }

      case 'session.promote_queued_prompt': {
        const id = String(params.id ?? '');
        for (const [sid, list] of Object.entries(this.queueBySession)) {
          const item = list.find((q) => q.id === id && q.status === 'pending');
          if (item) {
            const minPos = list
              .filter((q) => q.status === 'pending')
              .reduce((m, q) => Math.min(m, q.position), 0);
            item.position = minPos - 1;
            const pendingCount = list.filter((q) => q.status === 'pending').length;
            this.emit('event.queue_updated', {
              session_id: sid,
              worktree_id: item.worktree_id,
              pending_count: pendingCount,
            });
            return { item: structuredClone(item) };
          }
        }
        throw new Error(`未找到待发送排队指令 ${id}`);
      }

      case 'session.clear_queue': {
        const sessionId = String(params.session_id ?? '');
        const list = this.queueBySession[sessionId] ?? [];
        let cleared = 0;
        let worktreeId = '';
        for (const item of list) {
          if (item.status === 'pending') {
            item.status = 'cancelled';
            cleared += 1;
            worktreeId = item.worktree_id;
          }
        }
        if (cleared > 0) {
          this.emit('event.queue_updated', {
            session_id: sessionId,
            worktree_id: worktreeId,
            pending_count: 0,
          });
        }
        return { cleared_count: cleared };
      }

      case 'git.diff': {
        const worktreeId = String(params.worktree_id ?? '');
        const existing = this.diffsByWorktree[worktreeId];
        if (existing) {
          return structuredClone(existing);
        }
        // 为赛马或无预设的 Worktree 生成兜底真实感 Diff
        const fallback: GitDiffResponse = {
          worktree_id: worktreeId,
          commit_hash: 'c821f09a3b44d112',
          files: [
            {
              path: 'src/lib.rs',
              old_path: null,
              status: 'modified',
              additions: 6,
              deletions: 2,
              is_binary: false,
              hunks: [
                {
                  header: '@@ -12,5 +12,9 @@ pub fn execute_task(ctx: &Context) -> Result<()> {',
                  old_start: 12,
                  old_lines: 5,
                  new_start: 12,
                  new_lines: 9,
                  lines: [
                    { kind: 'context', old_line: 12, new_line: 12, content: '    let started = Instant::now();' },
                    { kind: 'del', old_line: 13, new_line: null, content: '    ctx.run_blocking()?;' },
                    { kind: 'add', old_line: null, new_line: 13, content: '    // 使用隔离 PGID 保证超时或取消时整树清理' },
                    { kind: 'add', old_line: null, new_line: 14, content: '    ctx.run_with_pgid_guard().await?;' },
                    { kind: 'context', old_line: 14, new_line: 15, content: '    tracing::info!(elapsed_ms = started.elapsed().as_millis(), "done");' },
                    { kind: 'context', old_line: 15, new_line: 16, content: '    Ok(())' },
                  ],
                },
              ],
            },
          ],
        };
        return fallback;
      }

      case 'git.commit': {
        const worktreeId = String(params.worktree_id ?? '');
        const message = String(params.message ?? '').trim();
        if (!message) {
          throw new Error('Commit message 不能为空');
        }
        const commitHash = `c${Date.now().toString(16).slice(-7)}9f4a21`;
        const existingDiff = this.diffsByWorktree[worktreeId];
        if (existingDiff) {
          existingDiff.commit_hash = commitHash;
          existingDiff.files = [];
        } else {
          this.diffsByWorktree[worktreeId] = {
            worktree_id: worktreeId,
            commit_hash: commitHash,
            files: [],
          };
        }
        this.emit('event.git_changed', {
          worktree_id: worktreeId,
          commit_hash: commitHash,
        });
        return { commit_hash: commitHash };
      }

      case 'git.create_pr': {
        const worktreeId = String(params.worktree_id ?? '');
        const target = this.worktrees.find((w) => w.worktree.id === worktreeId);
        if (!target) {
          throw new Error(`未找到目标 Worktree: ${worktreeId}`);
        }
        this.createMockCheckpoint(
          worktreeId,
          `同步基准 ${target.worktree.base_ref} 前`,
          'before_sync',
        );
        const repoName =
          this.repos.find((r) => r.id === target.worktree.repo_id)?.name ?? 'keel';
        const draft = Boolean(params.draft);
        const titleInput =
          typeof params.title === 'string' ? params.title.trim() : '';
        const title = titleInput || `feat: ${target.worktree.name}`;
        const existingPr = this.prsByWorktree.get(worktreeId);
        const prUrl =
          existingPr?.pr_url ??
          `https://github.com/keel-dev/${repoName}/pull/${this.prSeq++}`;

        const prRes: PrCreateResult = {
          worktree_id: worktreeId,
          branch: target.worktree.branch,
          base_ref: target.worktree.base_ref,
          pr_url: prUrl,
          draft,
          title,
        };
        this.prsByWorktree.set(worktreeId, prRes);

        // 同步更新或预置 2 passed + 1 failed 的 CI checks 供体验一键回灌
        const checks = this.ensureMockChecks(worktreeId);
        checks.pr_url = prUrl;
        this.ciChecksByWorktree.set(worktreeId, checks);

        return structuredClone(prRes);
      }

      case 'git.pr_checks': {
        const worktreeId = String(params.worktree_id ?? '');
        const target = this.worktrees.find((w) => w.worktree.id === worktreeId);
        if (!target) {
          throw new Error(`未找到目标 Worktree: ${worktreeId}`);
        }
        this.createMockCheckpoint(
          worktreeId,
          `同步基准 ${target.worktree.base_ref} 前`,
          'before_sync',
        );
        return this.ensureMockChecks(worktreeId);
      }

      case 'git.feed_ci_to_agent': {
        const worktreeId = String(params.worktree_id ?? '');
        const target = this.worktrees.find((w) => w.worktree.id === worktreeId);
        if (!target) {
          throw new Error(`未找到目标 Worktree: ${worktreeId}`);
        }
        this.createMockCheckpoint(
          worktreeId,
          `同步基准 ${target.worktree.base_ref} 前`,
          'before_sync',
        );
        if (!target.session) {
          throw new Error(`Worktree ${worktreeId} 暂无可回灌的活跃会话`);
        }

        const customLog =
          typeof params.custom_failure_log === 'string'
            ? params.custom_failure_log.trim()
            : '';
        const customCheckNames = Array.isArray(params.failed_check_names)
          ? (params.failed_check_names as string[]).filter((s) => typeof s === 'string' && s.trim())
          : [];

        const checksRes = this.ensureMockChecks(worktreeId);
        const failedChecks =
          customCheckNames.length > 0
            ? customCheckNames
            : checksRes.checks
                .filter((c) => c.bucket === 'fail' || c.state.includes('FAIL'))
                .map((c) => c.name);

        const logExcerpt =
          customLog ||
          [
            'running 12 tests',
            'test test_08_review_annotation_baseline_drift_and_dispatch ... ok',
            'test test_12_commit_pr_guardrails_and_feed_ci_to_agent ... FAILED',
            '',
            'failures:',
            '---- test_12_commit_pr_guardrails_and_feed_ci_to_agent stdout ----',
            'thread panicked at crates/keel-daemon/src/worktree_engine.rs:1642:9:',
            'assertion failed: expected status == 200, got 500 (Token 校验未处理空字符串边界)',
          ].join('\n');

        const promptLines = [
          '## Keel CI 失败自动修复指令',
          '',
          `- 目标分支: \`${target.worktree.branch}\``,
          checksRes.pr_url ? `- 关联 PR: ${checksRes.pr_url}` : '',
          '',
          '### 失败检查项',
          ...(failedChecks.length > 0
            ? failedChecks.map((name, idx) => `${idx + 1}. \`${name}\` (state=FAILURE, bucket=fail)`)
            : ['- （基于传入 CI 失败日志回灌）']),
          '',
          '### 失败日志摘录',
          '```text',
          logExcerpt,
          '```',
          '',
          '请分析上述 CI 失败原因并在当前 Worktree 中直接修改代码，完成后运行相关测试验证通过。',
        ].filter((line) => line !== undefined);

        // 唤醒关联会话为 working 状态
        target.session.state = 'working';
        target.session.updated_at = Date.now();
        this.emit('event.agent_state', {
          session_id: target.session.id,
          worktree_id: worktreeId,
          state: 'working',
        });

        const feedRes: FeedCiResult = {
          worktree_id: worktreeId,
          session_id: target.session.id,
          failed_checks: failedChecks,
          prompt_sent: promptLines.join('\n'),
        };
        return feedRes;
      }

      case 'review.list': {
        const worktreeId = String(params.worktree_id ?? '');
        const diff = await this.handleRpc('git.diff', { worktree_id: worktreeId }) as GitDiffResponse;
        const annotations = this.annotationsByWorktree[worktreeId] ?? [];
        const resp: ReviewListResponse = {
          current_head: diff.commit_hash,
          annotations: structuredClone(annotations),
        };
        return resp;
      }

      case 'review.add_annotation': {
        const worktreeId = String(params.worktree_id ?? '');
        const annotation: ReviewAnnotation = {
          id: `ann-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 6)}`,
          worktree_id: worktreeId,
          commit_hash: String(params.commit_hash ?? 'a4f83d29c10e77b3'),
          file_path: String(params.file_path ?? ''),
          side: (params.side as ReviewAnnotation['side']) ?? 'new',
          line_start: Number(params.line_start ?? 1),
          line_end: Number(params.line_end ?? 1),
          code_snippet: String(params.code_snippet ?? ''),
          comment_body: String(params.comment_body ?? ''),
          status: 'open',
          created_at: Date.now(),
        };
        const list = this.annotationsByWorktree[worktreeId] ?? [];
        list.push(annotation);
        this.annotationsByWorktree[worktreeId] = list;
        return { annotation: structuredClone(annotation) };
      }

      case 'review.update': {
        const annId = String(params.annotation_id ?? '');
        for (const list of Object.values(this.annotationsByWorktree)) {
          const item = list.find((a) => a.id === annId);
          if (item) {
            if (typeof params.comment_body === 'string') {
              item.comment_body = params.comment_body;
            }
            if (typeof params.status === 'string') {
              item.status = params.status as ReviewAnnotation['status'];
            }
            return { annotation: structuredClone(item) };
          }
        }
        throw new Error(`未找到批注 ${annId}`);
      }

      case 'review.delete': {
        const annId = String(params.annotation_id ?? '');
        for (const [wtId, list] of Object.entries(this.annotationsByWorktree)) {
          const next = list.filter((a) => a.id !== annId);
          if (next.length !== list.length) {
            this.annotationsByWorktree[wtId] = next;
            return { deleted: true };
          }
        }
        return { deleted: false };
      }

      case 'review.dispatch_to_agent': {
        const worktreeId = String(params.worktree_id ?? '');
        const commitHash = String(params.commit_hash ?? '');
        const ids = (params.annotation_ids as string[]) ?? [];
        const list = this.annotationsByWorktree[worktreeId] ?? [];
        const selected = list.filter((a) => ids.includes(a.id));

        let headDrifted = false;
        const lines: string[] = [
          `[Keel Code Review 指令 | Worktree: ${worktreeId} | Commit: ${commitHash.slice(0, 7)}]`,
          '请按以下红笔批注逐条修改代码并确保测试通过：',
          '',
        ];

        selected.forEach((ann, idx) => {
          if (ann.commit_hash !== commitHash) {
            headDrifted = true;
          }
          ann.status = 'dispatched';
          const range =
            ann.line_start === ann.line_end
              ? `L${ann.line_start}`
              : `L${ann.line_start}-L${ann.line_end}`;
          lines.push(
            `${idx + 1}. ${ann.file_path}:${range} (${ann.side === 'new' ? '新代码' : '旧代码'})`,
          );
          if (ann.commit_hash !== commitHash) {
            lines.push(`   [注意] 原锚定基线 ${ann.commit_hash.slice(0, 7)} 已漂移，请先核对上下文代码`);
          }
          lines.push(`   意见: ${ann.comment_body}`);
          lines.push('');
        });

        // 唤醒关联会话为 working 状态
        const wtItem = this.worktrees.find((w) => w.worktree.id === worktreeId);
        if (wtItem?.session) {
          wtItem.session.state = 'working';
          wtItem.session.updated_at = Date.now();
          this.emit('event.agent_state', {
            session_id: wtItem.session.id,
            worktree_id: worktreeId,
            state: 'working',
          });
        }

        const resp: DispatchAnnotationsResponse = {
          dispatched_count: selected.length,
          prompt_sent: lines.join('\n'),
          head_drifted: headDrifted,
        };
        this.createMockCheckpoint(
          worktreeId,
          `派发 ${selected.length} 条批注前`,
          'before_dispatch',
        );
        return resp;
      }

      case 'compare.status': {
        const raceId = params.race_id as string | undefined;
        const repoId = params.repo_id as string | undefined;
        const filtered = this.races.filter((r) => {
          if (raceId && r.id !== raceId) return false;
          if (repoId && r.repo_id !== repoId) return false;
          return true;
        });
        return { races: structuredClone(filtered) };
      }

      case 'compare.create_race': {
        const repoId = String(params.repo_id ?? 'repo-keel');
        const promptText = String(params.prompt_text ?? '');
        const baseRef = String(params.base_ref ?? 'main');
        const agents = (params.agents as AgentKind[]) ?? ['claude', 'codex'];
        const verifyCmd = (params.verify_cmd as string | undefined) || null;
        const raceId = `race-${Date.now().toString(36).slice(-4)}`;

        const entries = agents.map((agent, idx) => {
          const wtId = `wt-${raceId}-${agent}-${idx}`;
          const sessId = `sess-${raceId}-${agent}-${idx}`;
          const port = 14100 + idx * 10;

          // 同步在看板中注册对应的隔离 Worktree
          this.worktrees.unshift({
            worktree: {
              id: wtId,
              repo_id: repoId,
              name: `${raceId}/${agent}`,
              branch: `keel/${raceId}-${agent}`,
              base_ref: baseRef,
              worktree_path: `/Users/dev/workspace/.keel/worktrees/${raceId}-${agent}`,
              allocated_port: port,
              status: 'active',
              created_at: Date.now(),
            },
            session: {
              id: sessId,
              stream_id: 200 + idx,
              worktree_id: wtId,
              agent_kind: agent,
              transport_mode: agent === 'acp' ? 'acp' : 'pty',
              state: 'working',
              pgid: 51000 + idx * 100,
              resume_token: null,
              last_rss_bytes: (140 + idx * 35) * MB,
              peak_rss_bytes: (180 + idx * 45) * MB,
              updated_at: Date.now(),
            },
            metrics: {
              session_id: sessId,
              worktree_id: wtId,
              total_rss_bytes: (140 + idx * 35) * MB,
              agent_rss_bytes: (110 + idx * 20) * MB,
              mcp_rss_bytes: (30 + idx * 15) * MB,
              dev_server_rss_bytes: 0,
              listening_ports: [],
              processes: [],
              sampled_at: Date.now(),
            },
          });

          return {
            race_id: raceId,
            worktree_id: wtId,
            session_id: sessId,
            agent_kind: agent,
            state: 'working' as const,
            verify_status: verifyCmd ? ('pending' as const) : ('skipped' as const),
            verify_output: null,
            duration_ms: 1200,
            peak_rss_bytes: (180 + idx * 45) * MB,
            files_changed: 0,
            lines_added: 0,
            lines_deleted: 0,
            estimated_cost_usd: null,
            input_tokens: 0,
            output_tokens: 0,
            cache_read_tokens: 0,
          };
        });

        const race: RaceGroup = {
          id: raceId,
          repo_id: repoId,
          prompt_text: promptText,
          base_ref: baseRef,
          verify_cmd: verifyCmd,
          winner_wt_id: null,
          status: 'running',
          entries,
          created_at: Date.now(),
        };

        this.races.unshift(race);

        // 模拟 1.6 秒后赛马陆续完成并自动跑门禁
        setTimeout(() => {
          const target = this.races.find((r) => r.id === raceId);
          if (!target || target.status !== 'running') return;
          target.status = 'completed';
          target.entries = target.entries.map((e, i) => {
            const passed = i !== target.entries.length - 1 || target.entries.length === 1;
            const wt = this.worktrees.find((w) => w.worktree.id === e.worktree_id);
            if (wt?.session) {
              wt.session.state = 'done';
              wt.session.updated_at = Date.now();
            }
            const costUsd = Math.round((0.032 + i * 0.029) * 1000) / 1000;
            const inTok = 8_500 + i * 4_200;
            const outTok = 2_100 + i * 1_100;
            const cacheTok = 3_400 + i * 1_500;
            const usage: SessionCostUsage = {
              session_id: e.session_id,
              worktree_id: e.worktree_id,
              agent_kind: e.agent_kind,
              input_tokens: inTok,
              output_tokens: outTok,
              cache_read_tokens: cacheTok,
              cache_write_tokens: 400,
              estimated_cost_usd: costUsd,
              model_hint:
                e.agent_kind === 'claude'
                  ? 'claude-sonnet-4-5'
                  : e.agent_kind === 'codex'
                    ? 'gpt-5-codex'
                    : null,
              source: e.agent_kind === 'acp' ? 'acp' : 'output_parser',
              updated_at: Date.now(),
            };
            this.sessionCosts[e.session_id] = usage;
            this.emit('event.cost_updated', structuredClone(usage));
            return {
              ...e,
              state: 'done',
              verify_status: target.verify_cmd ? (passed ? 'passed' : 'failed') : 'skipped',
              verify_output: target.verify_cmd
                ? passed
                  ? `执行命令: ${target.verify_cmd}\n全部测试用例通过 (18 passed, 0 failed)`
                  : `执行命令: ${target.verify_cmd}\n错误: 边界断言失败 (17 passed, 1 failed)`
                : null,
              duration_ms: 24500 + i * 9300,
              peak_rss_bytes: (240 + i * 52) * MB,
              files_changed: 2 + i,
              lines_added: 94 + i * 31,
              lines_deleted: 12 + i * 7,
              estimated_cost_usd: costUsd,
              input_tokens: inTok,
              output_tokens: outTok,
              cache_read_tokens: cacheTok,
            };
          });
          this.emit('event.race_updated', { race: structuredClone(target) });
        }, 1600);

        return { race: structuredClone(race) };
      }

      case 'compare.run_verify': {
        const raceId = String(params.race_id ?? '');
        const worktreeId = params.worktree_id as string | undefined;
        const race = this.races.find((r) => r.id === raceId);
        if (!race) throw new Error(`未找到赛马任务 ${raceId}`);

        race.entries.forEach((entry) => {
          if (!worktreeId || entry.worktree_id === worktreeId) {
            entry.verify_status = 'running';
          }
        });
        const snapshot = structuredClone(race);

        setTimeout(() => {
          const target = this.races.find((r) => r.id === raceId);
          if (!target) return;
          target.entries.forEach((entry) => {
            if (!worktreeId || entry.worktree_id === worktreeId) {
              entry.verify_status = 'passed';
              entry.verify_output = `手动重跑门禁完成 (${target.verify_cmd ?? 'cargo test'})\n退出码: 0 | 全部断言通过`;
            }
          });
          this.emit('event.race_updated', { race: structuredClone(target) });
        }, 900);

        return { race: snapshot };
      }

      case 'compare.pick_winner': {
        const raceId = String(params.race_id ?? '');
        const winnerWtId = String(params.winner_worktree_id ?? '');
        const archiveLosers = params.archive_losers !== false;
        const race = this.races.find((r) => r.id === raceId);
        if (!race) throw new Error(`未找到赛马任务 ${raceId}`);

        race.winner_wt_id = winnerWtId;
        race.status = 'completed';

        const archivedIds: string[] = [];
        if (archiveLosers) {
          for (const entry of race.entries) {
            if (entry.worktree_id !== winnerWtId) {
              archivedIds.push(entry.worktree_id);
              const wt = this.worktrees.find((w) => w.worktree.id === entry.worktree_id);
              if (wt) {
                wt.worktree.status = 'archived';
                if (wt.session) {
                  wt.session.state = 'suspended';
                  wt.session.last_rss_bytes = 0;
                }
                if (wt.metrics) {
                  wt.metrics.total_rss_bytes = 0;
                }
              }
            }
          }
        }
        this.emit('event.global_memory', this.computeGlobalMemory());

        const resp: PickWinnerResponse = {
          race: structuredClone(race),
          merged_commit: 'f3d9a81e702c4401',
          archived_worktree_ids: archivedIds,
        };
        return resp;
      }

      case 'memory.summary':
        return this.computeGlobalMemory();

      case 'cost.summary':
        return this.computeCostSummary();

      case 'worktree.conflict_radar': {
        const repoId = params.repo_id as string | undefined;
        return { reports: this.computeConflictRadar(repoId) };
      }

      case 'worktree.sync_base': {
        const worktreeId = String(params.worktree_id ?? '');
        const strategy = (params.strategy as SyncStrategy | undefined) ?? 'rebase';
        const target = this.worktrees.find((w) => w.worktree.id === worktreeId);
        if (!target) {
          throw new Error(`未找到目标 Worktree: ${worktreeId}`);
        }
        this.createMockCheckpoint(
          worktreeId,
          `同步基准 ${target.worktree.base_ref} 前`,
          'before_sync',
        );

        // wt-frame-codec 默认用于演示遇到同行冲突时自动 --abort 回滚保持工作区干净
        if (worktreeId === 'wt-frame-codec') {
          const abortCmd = strategy === 'merge' ? 'merge --abort' : 'rebase --abort';
          const res: WorktreeSyncResult = {
            worktree_id: worktreeId,
            base_ref: target.worktree.base_ref,
            strategy,
            synced: false,
            already_up_to_date: false,
            conflict_files: ['crates/keel-daemon/src/uds_server.rs'],
            new_head: this.diffsByWorktree[worktreeId]?.commit_hash ?? 'b7e1209c441100aa',
            message: `同步基准分支 ${target.worktree.base_ref} 时在 [crates/keel-daemon/src/uds_server.rs] 发生冲突，已自动执行 git ${abortCmd} 回滚保持工作区干净`,
          };
          return res;
        }

        const existingHead = this.syncedWorktreeHeads.get(worktreeId);
        if (existingHead) {
          const res: WorktreeSyncResult = {
            worktree_id: worktreeId,
            base_ref: target.worktree.base_ref,
            strategy,
            synced: true,
            already_up_to_date: true,
            conflict_files: [],
            new_head: existingHead,
            message: `当前分支 ${target.worktree.branch} 已包含基准分支 ${target.worktree.base_ref} 的最新提交，无需同步`,
          };
          return res;
        }

        const nextHead = `e8f${Date.now().toString(16).slice(-5)}9a1b2c`;
        this.syncedWorktreeHeads.set(worktreeId, nextHead);
        if (this.diffsByWorktree[worktreeId]) {
          this.diffsByWorktree[worktreeId].commit_hash = nextHead;
        }
        this.emit('event.git_changed', {
          worktree_id: worktreeId,
          commit_hash: nextHead,
        });
        const res: WorktreeSyncResult = {
          worktree_id: worktreeId,
          base_ref: target.worktree.base_ref,
          strategy,
          synced: true,
          already_up_to_date: false,
          conflict_files: [],
          new_head: nextHead,
          message: `已通过 ${strategy === 'merge' ? 'Merge' : 'Rebase'} 将分支 ${target.worktree.branch} 安全同步至 ${target.worktree.base_ref}`,
        };
        return res;
      }

      case 'permission.respond': {
        const requestId = String(params.request_id ?? '');
        const decision = String(params.decision ?? 'deny') as PermissionDecision;
        const req = this.pendingPermissions.find((p) => p.request_id === requestId);
        this.pendingPermissions = this.pendingPermissions.filter((p) => p.request_id !== requestId);
        if (req) {
          const wt = this.worktrees.find((w) => w.worktree.id === req.worktree_id);
          if (wt?.session) {
            wt.session.state = decision === 'deny' ? 'idle' : 'working';
            wt.session.updated_at = Date.now();
            this.emit('event.agent_state', {
              session_id: wt.session.id,
              worktree_id: wt.worktree.id,
              state: wt.session.state,
            });
          }
        }
        const resp: PermissionRespondResponse = { accepted: true };
        return resp;
      }

      case 'checkpoint.create': {
        const worktreeId = String(params.worktree_id ?? '');
        const label = typeof params.label === 'string' ? params.label : undefined;
        const trigger = (params.trigger as CheckpointTrigger | undefined) ?? 'manual';
        const target = this.worktrees.find((w) => w.worktree.id === worktreeId);
        if (!target) {
          throw new Error(`未找到目标 Worktree: ${worktreeId}`);
        }
        const cp = this.createMockCheckpoint(worktreeId, label, trigger);
        return { checkpoint: structuredClone(cp) };
      }

      case 'checkpoint.list': {
        const worktreeId = String(params.worktree_id ?? '');
        const list = [...(this.checkpointsByWorktree[worktreeId] ?? [])].sort(
          (a, b) => b.seq - a.seq || b.created_at - a.created_at,
        );
        return { checkpoints: structuredClone(list) };
      }

      case 'checkpoint.diff': {
        const checkpointId = String(params.checkpoint_id ?? '');
        const compareToWorking = Boolean(params.compare_to_working_tree);
        const allCheckpoints = Object.values(this.checkpointsByWorktree).flat();
        const cp = allCheckpoints.find((c) => c.id === checkpointId);
        if (!cp) {
          throw new Error(`未找到快照 ${checkpointId}`);
        }
        const snapDiff = structuredClone(
          this.checkpointDiffSnapshots[cp.id] ?? {
            worktree_id: cp.worktree_id,
            commit_hash: cp.snapshot_oid,
            files: [],
          },
        );
        if (!compareToWorking) {
          return snapDiff;
        }
        const workingDiff =
          this.diffsByWorktree[cp.worktree_id] ?? {
            worktree_id: cp.worktree_id,
            commit_hash: cp.head_commit,
            files: [],
          };
        return this.diffSnapshotAgainstWorking(snapDiff, workingDiff);
      }

      case 'checkpoint.restore': {
        const checkpointId = String(params.checkpoint_id ?? '');
        const allCheckpoints = Object.values(this.checkpointsByWorktree).flat();
        const targetCp = allCheckpoints.find((c) => c.id === checkpointId);
        if (!targetCp) {
          throw new Error(`未找到快照 ${checkpointId}`);
        }

        // 先自动生成回滚前安全备份快照
        const backupCp = this.createMockCheckpoint(
          targetCp.worktree_id,
          '回滚前自动备份',
          'before_restore',
        );

        const currentDiff =
          this.diffsByWorktree[targetCp.worktree_id] ?? {
            worktree_id: targetCp.worktree_id,
            commit_hash: targetCp.head_commit,
            files: [],
          };
        const targetSnap = structuredClone(
          this.checkpointDiffSnapshots[targetCp.id] ?? {
            worktree_id: targetCp.worktree_id,
            commit_hash: targetCp.head_commit,
            files: [],
          },
        );
        const delta = this.diffSnapshotAgainstWorking(targetSnap, currentDiff);
        const removedFiles = delta.files.filter((f) => f.status === 'added').length;
        const restoredFiles = delta.files.filter((f) => f.status !== 'added').length;

        this.diffsByWorktree[targetCp.worktree_id] = {
          worktree_id: targetCp.worktree_id,
          commit_hash: targetCp.head_commit,
          files: structuredClone(targetSnap.files),
        };
        this.emit('event.git_changed', {
          worktree_id: targetCp.worktree_id,
          commit_hash: targetCp.head_commit,
        });

        const res: CheckpointRestoreResult = {
          restored_checkpoint: structuredClone(targetCp),
          backup_checkpoint: structuredClone(backupCp),
          restored_files: restoredFiles,
          removed_files: removedFiles,
        };
        return res;
      }

      case 'checkpoint.delete': {
        const checkpointId = String(params.checkpoint_id ?? '');
        for (const [wtId, list] of Object.entries(this.checkpointsByWorktree)) {
          const next = list.filter((c) => c.id !== checkpointId);
          if (next.length !== list.length) {
            this.checkpointsByWorktree[wtId] = next;
            delete this.checkpointDiffSnapshots[checkpointId];
            return { deleted: true };
          }
        }
        return { deleted: false };
      }

      case 'extension.status': {
        const status: ExtensionGatewayStatus = {
          enabled: this.extensionGateway.enabled,
          listen_addr: this.extensionGateway.listen_addr,
          pairing_token_active: Boolean(this.extensionGateway.pairing_token),
        };
        return status;
      }

      case 'extension.toggle': {
        const enabled = Boolean(params.enabled);
        if (!enabled) {
          this.extensionGateway = {
            enabled: false,
            listen_addr: null,
            pairing_token: null,
          };
          this.daemonInfo.listening_tcp_ports = 0;
          const res: ExtensionGatewayToggleResult = {
            enabled: false,
            listen_addr: null,
          };
          return res;
        }

        if (!this.extensionGateway.enabled) {
          const port = 52100 + Math.floor(Math.random() * 4800);
          this.extensionGateway = {
            enabled: true,
            listen_addr: `127.0.0.1:${port}`,
            pairing_token: generateRandomPairingTokenHex(),
          };
          this.daemonInfo.listening_tcp_ports = 1;
        }
        const res: ExtensionGatewayToggleResult = {
          enabled: true,
          listen_addr: this.extensionGateway.listen_addr,
          pairing_token: this.extensionGateway.pairing_token,
        };
        return res;
      }

      case 'design.send_context': {
        const worktreeId = String(params.worktree_id ?? '').trim();
        const selector = String(params.selector ?? '').trim();
        if (!worktreeId || !selector) {
          throw new Error('worktree_id 与 selector 不能为空');
        }
        const target = this.worktrees.find((w) => w.worktree.id === worktreeId);
        if (!target || !target.session) {
          throw new Error(`Worktree ${worktreeId} 没有可注入的活跃会话`);
        }

        this.createMockCheckpoint(
          worktreeId,
          'Design Mode 改动前自动快照',
          'before_dispatch',
        );

        const dataUrl =
          typeof params.screenshot_data_url === 'string'
            ? params.screenshot_data_url.trim()
            : '';
        const screenshotPath = dataUrl
          ? `/tmp/keel-design-${worktreeId}/capture-${Date.now()}.png`
          : null;
        const pageUrl = String(params.page_url ?? '');
        const userNote = String(params.user_note ?? '');
        const promptSent = [
          '## Keel Chrome Design Mode 页面修改指令',
          `- 目标 Worktree: \`${worktreeId}\``,
          `- 页面 URL: ${pageUrl || '（未提供 URL）'}`,
          `- CSS 选择器: \`${selector}\``,
          screenshotPath ? `- 视口参考截图（临时隔离路径）: \`${screenshotPath}\`` : '',
          '',
          '### 用户修改要求',
          userNote || '（请优化该元素样式与交互）',
        ]
          .filter(Boolean)
          .join('\n');

        target.session.state = 'working';
        target.session.updated_at = Date.now();
        this.emit('event.agent_state', {
          session_id: target.session.id,
          worktree_id: worktreeId,
          state: 'working',
        });

        const result: DesignDispatchResult = {
          worktree_id: worktreeId,
          session_id: target.session.id,
          selector,
          screenshot_path: screenshotPath,
          prompt_sent: promptSent,
        };
        this.emit('event.design_context_received', {
          ...result,
          page_url: pageUrl,
          user_note: userNote,
          received_at: Date.now(),
        });
        return result;
      }

      default:
        throw new Error(`Mock 引擎尚未实现 RPC 方法: ${method}`);
    }
  }
}

function generateRandomPairingTokenHex(): string {
  const bytes = new Uint8Array(32);
  if (typeof globalThis.crypto?.getRandomValues === 'function') {
    globalThis.crypto.getRandomValues(bytes);
  } else {
    for (let i = 0; i < bytes.length; i += 1) {
      bytes[i] = Math.floor(Math.random() * 256);
    }
  }
  return Array.from(bytes, (b) => b.toString(16).padStart(2, '0')).join('');
}

export const mockEngine = new KeelMockEngine();
