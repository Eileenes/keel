//! Keel Daemon 核心能力全栈自动化集成测试（覆盖全部 13 项必跑验收场景）

use std::collections::BTreeSet;
use std::fs;
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use futures_util::{SinkExt, StreamExt};
use keel_daemon::agent_tracker::AgentTracker;
use keel_daemon::channel_bridge::{compute_feishu_sign, compute_generic_webhook_signature};
use keel_daemon::core::DaemonCore;
use keel_daemon::process_monitor;
use keel_daemon::race_manager::RaceManager;
use keel_daemon::review_store::ReviewStore;
use keel_daemon::rpc_handler::build_uds_dispatcher;
use keel_daemon::start_daemon_instance;
use keel_daemon::start_daemon_instance_with_bot_dir;
use keel_daemon::uds_server::{bind_uds_listener, serve_uds};
use keel_protocol::frame::{read_frame, write_frame, Frame, FrameType, HEADER_LEN, MAX_FRAME_PAYLOAD_LEN};
use keel_protocol::rpc::{methods, RpcId, RpcRequest, RpcResponse};
use keel_protocol::{
    AgentKind, AgentState, AnnotationStatus, AvailableAgentInfo, BotBrainConfig,
    BotBrainProviderKind, BotChatResult, BotMemoryDocs, BotMessage, BotMessageRole,
    BotPatrolJob, ChannelKind, ChannelTestResult, CheckpointRestoreResult, CheckpointTrigger,
    ConflictRadarReport, CostSummary, DesignDispatchResult, DiffSide, DiveAuditRecord,
    DiveCommandEnvelope, DiveCommandKind, DiveExecutorStatus, FeedCiResult, GitDiffResponse,
    PatrolRunResult, QueuedPromptItem, QueuedPromptStatus, RaceGroup, RaceStatus,
    RemoteChannelConfig, SessionCostUsage, SyncStrategy, VerifyStatus, WorktreeCheckpoint,
    WorktreeSyncResult,
};
use serde_json::{json, Value};
use tempfile::tempdir;
use tokio::io::{split, AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;
use tokio::sync::{watch, Mutex as TokioMutex};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::Message;

/// 初始化一个带有初始提交的本地临时 Git 仓库
fn init_test_git_repo(dir: &Path) {
    let run = |args: &[&str]| {
        let out = Command::new("git")
            .args(args)
            .current_dir(dir)
            .output()
            .expect("执行 git 初始化命令失败");
        assert!(
            out.status.success(),
            "git {:?} 失败: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
    };

    run(&["init", "-b", "main"]);
    run(&["config", "user.name", "Keel Tester"]);
    run(&["config", "user.email", "tester@keel.local"]);
    fs::write(dir.join("README.md"), "# Keel Test Repo\nline2\nline3\n").expect("写入 README 失败");
    run(&["add", "README.md"]);
    run(&["commit", "-m", "initial commit"]);
}

/// 发起单次 JSON-RPC 请求并读取匹配 ID 的响应（同时收集期间到达的通知）
async fn rpc_call_on_stream(
    reader: &mut tokio::io::ReadHalf<UnixStream>,
    writer: &mut tokio::io::WriteHalf<UnixStream>,
    id: i64,
    method: &str,
    params: Option<Value>,
) -> Value {
    let req = RpcRequest::new(RpcId::Number(id), method, params);
    let frame = Frame::rpc_json(0, &req).expect("构造 RpcJson 帧失败");
    write_frame(writer, &frame).await.expect("写入 RPC 帧失败");

    loop {
        let f = read_frame(reader)
            .await
            .expect("读取 UDS 帧失败")
            .expect("对端提前关闭 UDS 连接");
        if f.frame_type == FrameType::RpcJson {
            if let Ok(resp) = f.parse_rpc_json::<RpcResponse>() {
                if resp.id == Some(RpcId::Number(id)) {
                    assert!(
                        resp.error.is_none(),
                        "RPC `{method}` 返回错误: {:?}",
                        resp.error
                    );
                    return resp.result.unwrap_or(Value::Null);
                }
            }
        }
    }
}

/// 预期失败的 RPC 请求辅助方法
async fn rpc_call_expect_err(
    socket_path: &Path,
    method: &str,
    params: Option<Value>,
) -> keel_protocol::RpcError {
    let stream = UnixStream::connect(socket_path).await.expect("连接 UDS 失败");
    let (mut reader, mut writer) = split(stream);
    let req = RpcRequest::new(RpcId::Number(999), method, params);
    let frame = Frame::rpc_json(0, &req).expect("构造请求失败");
    write_frame(&mut writer, &frame).await.expect("发送请求失败");

    loop {
        let f = read_frame(&mut reader)
            .await
            .expect("读帧失败")
            .expect("提前断开");
        if f.frame_type == FrameType::RpcJson {
            if let Ok(resp) = f.parse_rpc_json::<RpcResponse>() {
                if resp.id == Some(RpcId::Number(999)) {
                    return resp.error.expect("期望返回 RPC 错误但成功了");
                }
            }
        }
    }
}

async fn rpc_call_once(socket_path: &Path, method: &str, params: Option<Value>) -> Value {
    let stream = UnixStream::connect(socket_path).await.expect("连接 UDS 失败");
    let (mut reader, mut writer) = split(stream);
    rpc_call_on_stream(&mut reader, &mut writer, 1, method, params).await
}

// =========================================================================
// 测试 1：UDS 权限严格为 0o600 测试 + 默认零 TCP/UDP 监听
// =========================================================================
#[tokio::test]
async fn test_01_uds_permissions_0o600_and_zero_tcp_ports() {
    let dir = tempdir().expect("创建临时目录失败");
    let sock_path = dir.path().join("keel-test.sock");
    let db_path = dir.path().join("keel-test.db");

    let inst =
        start_daemon_instance(sock_path.clone(), &db_path, 2000).expect("启动守护进程实例失败");

    let meta = fs::metadata(&sock_path).expect("读取 UDS 元数据失败");
    let mode = meta.permissions().mode() & 0o777;
    assert_eq!(mode, 0o600, "UDS socket 权限必须严格为 0o600，实际为 0o{mode:o}");

    let ping = rpc_call_once(&sock_path, methods::DAEMON_PING, None).await;
    assert_eq!(ping["pong"], Value::Bool(true));

    let info = rpc_call_once(&sock_path, methods::DAEMON_INFO, None).await;
    assert_eq!(info["listening_tcp_ports"], json!(0));
    assert_eq!(info["version"], json!("0.1.0"));

    inst.shutdown().await;
    assert!(!sock_path.exists(), "退出后应当清理 socket 文件");
}

// =========================================================================
// 测试 2：UDS 多路复用端到端压测（RPC + PTY 并发 + 慢消费者 resync + 超 1MiB 帧拒绝）
// =========================================================================
#[tokio::test]
async fn test_02_uds_multiplex_stress_slow_consumer_and_oversize_reject() {
    let dir = tempdir().expect("创建临时目录失败");
    let repo_dir = dir.path().join("repo");
    fs::create_dir_all(&repo_dir).unwrap();
    init_test_git_repo(&repo_dir);

    let sock_path = dir.path().join("mux.sock");
    let db_path = dir.path().join("mux.db");
    let inst = start_daemon_instance(sock_path.clone(), &db_path, 2000).expect("启动实例失败");
    let core = Arc::clone(&inst.core);

    let repo_res = rpc_call_once(
        &sock_path,
        methods::REPO_ADD,
        Some(json!({ "root_path": repo_dir.to_string_lossy() })),
    )
    .await;
    let repo_id = repo_res["repo"]["id"].as_str().unwrap().to_string();

    // 创建工作树并运行回显脚本
    let wt_res = rpc_call_once(
        &sock_path,
        methods::WORKTREE_CREATE,
        Some(json!({
            "repo_id": repo_id,
            "name": "mux-wt",
            "agent_kind": "shell",
            "command": ["sh", "-c", "while IFS= read -r line; do echo \"ECHO:$line\"; [ \"$line\" = \"QUIT\" ] && break; done"]
        })),
    )
    .await;
    let wt_id = wt_res["worktree"]["id"].as_str().unwrap().to_string();
    let sess_id = wt_res["session"]["id"].as_str().unwrap().to_string();

    // 主连接执行 attach + 并发收发 RPC、PtyInput、PtyResize、Heartbeat
    let stream = UnixStream::connect(&sock_path).await.unwrap();
    let (mut reader, mut writer) = split(stream);
    let attach_res = rpc_call_on_stream(
        &mut reader,
        &mut writer,
        10,
        methods::SESSION_ATTACH,
        Some(json!({ "session_id": sess_id })),
    )
    .await;
    let stream_id = attach_res["stream_id"].as_u64().unwrap() as u32;

    // 并行注入多条 PTY 输入、尺寸调整与心跳，同时并发发送 40 个 RPC 请求
    let mut expected_rpc_ids = BTreeSet::new();
    for seq in 100..140i64 {
        expected_rpc_ids.insert(seq);
        let req = RpcRequest::new(RpcId::Number(seq), methods::DAEMON_PING, None);
        write_frame(&mut writer, &Frame::rpc_json(0, &req).unwrap())
            .await
            .unwrap();
        write_frame(
            &mut writer,
            &Frame::pty_resize(stream_id, 100 + (seq as u16 % 20), 40),
        )
        .await
        .unwrap();
        write_frame(
            &mut writer,
            &Frame::pty_input(stream_id, Bytes::from(format!("msg-{seq}\n"))).unwrap(),
        )
        .await
        .unwrap();
    }
    write_frame(&mut writer, &Frame::heartbeat(987654321))
        .await
        .unwrap();

    let mut received_rpc_ids = BTreeSet::new();
    let mut pty_text = String::new();
    let mut got_heartbeat = false;

    let deadline = tokio::time::Instant::now() + Duration::from_secs(6);
    while (received_rpc_ids.len() < expected_rpc_ids.len()
        || !got_heartbeat
        || !pty_text.contains("ECHO:msg-139"))
        && tokio::time::Instant::now() < deadline
    {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if let Ok(Ok(Some(f))) = tokio::time::timeout(remaining, read_frame(&mut reader)).await {
            match f.frame_type {
                FrameType::RpcJson => {
                    if let Ok(resp) = f.parse_rpc_json::<RpcResponse>() {
                        if let Some(RpcId::Number(n)) = resp.id {
                            received_rpc_ids.insert(n);
                        }
                    }
                }
                FrameType::PtyOutput if f.stream_id == stream_id => {
                    pty_text.push_str(&String::from_utf8_lossy(&f.payload));
                }
                FrameType::Heartbeat if f.parse_heartbeat().ok() == Some(987654321) => {
                    got_heartbeat = true;
                }
                _ => {}
            }
        }
    }

    assert_eq!(received_rpc_ids, expected_rpc_ids, "并发 RPC 响应必须全部精准到达");
    assert!(got_heartbeat, "必须收到匹配的 Heartbeat 回包");
    assert!(pty_text.contains("ECHO:msg-100"));
    assert!(pty_text.contains("ECHO:msg-139"));

    // 慢消费者保护测试：另建一个连接 attach 后不读取，持续向流推送 200 次大输出触发有界丢旧 + event.pty_resync
    let slow_stream = UnixStream::connect(&sock_path).await.unwrap();
    let (mut slow_reader, mut slow_writer) = split(slow_stream);
    let _ = rpc_call_on_stream(
        &mut slow_reader,
        &mut slow_writer,
        201,
        methods::SESSION_ATTACH,
        Some(json!({ "session_id": sess_id })),
    )
    .await;

    for idx in 0..220u32 {
        core.registry
            .publish_pty_output(stream_id, format!("FLOOD-BLOCK-{idx}\n").as_bytes());
    }

    // 慢消费者开始读取时，控制队列中必须包含 event.pty_resync 通知
    let mut got_resync = false;
    let slow_deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    while tokio::time::Instant::now() < slow_deadline && !got_resync {
        if let Ok(Ok(Some(f))) =
            tokio::time::timeout(Duration::from_millis(200), read_frame(&mut slow_reader)).await
        {
            if f.frame_type == FrameType::RpcJson {
                let txt = String::from_utf8_lossy(&f.payload);
                if txt.contains("event.pty_resync") {
                    got_resync = true;
                }
            }
        }
    }
    assert!(got_resync, "慢消费者队列溢出必须收到 event.pty_resync 通知");

    // 恶意超 1 MiB 帧头拒绝测试
    let mut bad_stream = UnixStream::connect(&sock_path).await.unwrap();
    let mut bad_hdr = [0u8; HEADER_LEN];
    bad_hdr[0] = FrameType::PtyInput as u8;
    bad_hdr[1..5].copy_from_slice(&stream_id.to_be_bytes());
    bad_hdr[5..9].copy_from_slice(&((MAX_FRAME_PAYLOAD_LEN + 1) as u32).to_be_bytes());
    bad_stream.write_all(&bad_hdr).await.unwrap();
    bad_stream.flush().await.unwrap();

    // 服务端必须迅速断开该恶意连接（读到 EOF 或错误）
    let mut probe_buf = [0u8; 16];
    let read_res = tokio::time::timeout(
        Duration::from_secs(2),
        tokio::io::AsyncReadExt::read(&mut bad_stream, &mut probe_buf),
    )
    .await
    .expect("等待断开超 1MiB 连接超时");
    assert!(
        matches!(read_res, Ok(0) | Err(_)),
        "超 1 MiB 非法帧应当立即断开连接"
    );

    // 清理并关闭
    let _ = rpc_call_once(
        &sock_path,
        methods::WORKTREE_ARCHIVE,
        Some(json!({ "worktree_id": wt_id })),
    )
    .await;
    inst.shutdown().await;
}

// =========================================================================
// 测试 3：APFS clonefile CoW + .env 独立复制不污染主仓 + pnpm/uv 避坑策略
// =========================================================================
#[tokio::test]
async fn test_03_apfs_cow_node_modules_env_isolation_and_lockfile_matrix() {
    let dir = tempdir().expect("创建临时目录失败");
    let sock_path = dir.path().join("cow.sock");
    let db_path = dir.path().join("cow.db");
    let inst =
        start_daemon_instance(sock_path.clone(), &db_path, 2000).expect("启动实例失败");

    // 场景 A：package-lock.json + node_modules + .env/.env.local
    let repo_a = dir.path().join("repo_npm");
    fs::create_dir_all(repo_a.join("node_modules/demo-pkg")).unwrap();
    fs::write(repo_a.join("package-lock.json"), "{}").unwrap();
    fs::write(
        repo_a.join("node_modules/demo-pkg/index.js"),
        "module.exports = 42;\n",
    )
    .unwrap();
    fs::write(repo_a.join(".env"), "SECRET=main_repo_value\n").unwrap();
    fs::write(repo_a.join(".env.local"), "LOCAL_KEY=main_local\n").unwrap();
    init_test_git_repo(&repo_a);

    let ra = rpc_call_once(
        &sock_path,
        methods::REPO_ADD,
        Some(json!({ "root_path": repo_a.to_string_lossy() })),
    )
    .await;
    let ra_id = ra["repo"]["id"].as_str().unwrap().to_string();
    let wt_a_res = rpc_call_once(
        &sock_path,
        methods::WORKTREE_CREATE,
        Some(json!({ "repo_id": ra_id, "name": "wt-npm" })),
    )
    .await;
    let wt_a_id = wt_a_res["worktree"]["id"].as_str().unwrap().to_string();
    let wt_a_path = PathBuf::from(wt_a_res["worktree"]["worktree_path"].as_str().unwrap());

    assert!(
        wt_a_path.join("node_modules/demo-pkg/index.js").exists(),
        "npm 工程应当通过 clonefile 克隆 node_modules"
    );

    // 验证 .env 是物理独立副本而非 symlink，修改后绝不污染主仓
    let wt_env = wt_a_path.join(".env");
    let wt_env_local = wt_a_path.join(".env.local");
    assert!(wt_env.exists() && wt_env_local.exists());
    assert!(
        !fs::symlink_metadata(&wt_env).unwrap().file_type().is_symlink(),
        ".env 严禁使用 symlink"
    );
    fs::write(&wt_env, "SECRET=mutated_in_worktree\n").unwrap();
    assert_eq!(
        fs::read_to_string(repo_a.join(".env")).unwrap(),
        "SECRET=main_repo_value\n",
        "修改 Worktree .env 绝不可污染主仓 .env"
    );

    // 场景 B：pnpm-lock.yaml -> 自动跳过 node_modules CoW
    let repo_b = dir.path().join("repo_pnpm");
    fs::create_dir_all(repo_b.join("node_modules/pnpm-pkg")).unwrap();
    fs::write(repo_b.join("pnpm-lock.yaml"), "lockfileVersion: '9.0'\n").unwrap();
    fs::write(repo_b.join("node_modules/pnpm-pkg/index.js"), "ok\n").unwrap();
    init_test_git_repo(&repo_b);

    let rb = rpc_call_once(
        &sock_path,
        methods::REPO_ADD,
        Some(json!({ "root_path": repo_b.to_string_lossy() })),
    )
    .await;
    let rb_id = rb["repo"]["id"].as_str().unwrap().to_string();
    let wt_b_res = rpc_call_once(
        &sock_path,
        methods::WORKTREE_CREATE,
        Some(json!({ "repo_id": rb_id, "name": "wt-pnpm" })),
    )
    .await;
    let wt_b_id = wt_b_res["worktree"]["id"].as_str().unwrap().to_string();
    let wt_b_path = PathBuf::from(wt_b_res["worktree"]["worktree_path"].as_str().unwrap());
    assert!(
        !wt_b_path.join("node_modules").exists(),
        "检测到 pnpm-lock.yaml 必须跳过 node_modules CoW"
    );

    // 场景 C：uv.lock -> 即使 .keel.toml 配了 .venv 也必须严禁克隆 .venv
    let repo_c = dir.path().join("repo_uv");
    fs::create_dir_all(repo_c.join(".venv/bin")).unwrap();
    fs::write(repo_c.join("uv.lock"), "version = 1\n").unwrap();
    fs::write(repo_c.join(".venv/bin/python"), "#!/bin/sh\n").unwrap();
    fs::write(
        repo_c.join(".keel.toml"),
        "[worktree]\ncow_paths = [\"node_modules\", \".venv\"]\n",
    )
    .unwrap();
    init_test_git_repo(&repo_c);

    let rc = rpc_call_once(
        &sock_path,
        methods::REPO_ADD,
        Some(json!({ "root_path": repo_c.to_string_lossy() })),
    )
    .await;
    let rc_id = rc["repo"]["id"].as_str().unwrap().to_string();
    let wt_c_res = rpc_call_once(
        &sock_path,
        methods::WORKTREE_CREATE,
        Some(json!({ "repo_id": rc_id, "name": "wt-uv" })),
    )
    .await;
    let wt_c_id = wt_c_res["worktree"]["id"].as_str().unwrap().to_string();
    let wt_c_path = PathBuf::from(wt_c_res["worktree"]["worktree_path"].as_str().unwrap());
    assert!(
        !wt_c_path.join(".venv").exists(),
        "检测到 uv.lock 必须严禁克隆 .venv"
    );

    for wid in [wt_a_id, wt_b_id, wt_c_id] {
        let _ = rpc_call_once(
            &sock_path,
            methods::WORKTREE_ARCHIVE,
            Some(json!({ "worktree_id": wid })),
        )
        .await;
    }
    inst.shutdown().await;
}

// =========================================================================
// 测试 4：PGID 零孤儿进程清理测试
// =========================================================================
#[tokio::test]
async fn test_04_pgid_zero_orphan_cleanup() {
    let dir = tempdir().expect("创建临时目录失败");
    let repo_dir = dir.path().join("repo");
    fs::create_dir_all(&repo_dir).unwrap();
    init_test_git_repo(&repo_dir);

    let sock_path = dir.path().join("pgid.sock");
    let db_path = dir.path().join("pgid.db");
    let inst =
        start_daemon_instance(sock_path.clone(), &db_path, 2000).expect("启动实例失败");

    let repo_res = rpc_call_once(
        &sock_path,
        methods::REPO_ADD,
        Some(json!({ "root_path": repo_dir.to_string_lossy() })),
    )
    .await;
    let repo_id = repo_res["repo"]["id"].as_str().unwrap().to_string();

    let pid_file = dir.path().join("child.pid");
    let cmd_str = format!(
        "sleep 60 & echo $! > {}; wait",
        pid_file.to_string_lossy()
    );
    let wt_res = rpc_call_once(
        &sock_path,
        methods::WORKTREE_CREATE,
        Some(json!({
            "repo_id": repo_id,
            "name": "wt-orphan",
            "agent_kind": "shell",
            "command": ["sh", "-c", cmd_str],
        })),
    )
    .await;
    let wt_id = wt_res["worktree"]["id"].as_str().unwrap().to_string();
    let parent_pgid = wt_res["session"]["pgid"].as_i64().unwrap() as u32;

    // 等待子进程 PID 文件写入完成
    let mut child_pid = 0u32;
    for _ in 0..40 {
        if let Ok(content) = fs::read_to_string(&pid_file) {
            if let Ok(p) = content.trim().parse::<u32>() {
                child_pid = p;
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(child_pid > 0, "未能获取到 fork 后台子进程 PID");
    assert!(process_monitor::is_pid_alive(parent_pgid), "父进程应处于存活状态");
    assert!(process_monitor::is_pid_alive(child_pid), "后台子进程应处于存活状态");

    // 触发 worktree.archive 并开启 force_kill_pgid
    let arch_res = rpc_call_once(
        &sock_path,
        methods::WORKTREE_ARCHIVE,
        Some(json!({ "worktree_id": wt_id, "force_kill_pgid": true })),
    )
    .await;
    assert_eq!(arch_res["archived"], json!(true));

    let killed_pids: Vec<u32> = arch_res["killed_pids"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_u64().unwrap() as u32)
        .collect();
    assert!(
        killed_pids.contains(&parent_pgid) && killed_pids.contains(&child_pid),
        "killed_pids {killed_pids:?} 应当同时包含父进程 {parent_pgid} 与子进程 {child_pid}"
    );

    // 再次通过系统进程监控断言父子进程均彻底消失
    assert!(
        !process_monitor::is_pid_alive(parent_pgid),
        "父进程必须已被彻底清理"
    );
    assert!(
        !process_monitor::is_pid_alive(child_pid),
        "后台孙子进程必须零孤儿清理完毕"
    );

    inst.shutdown().await;
}

// =========================================================================
// 测试 5：真实 RSS 内存采集 + 重复 MCP 分组计算测试
// =========================================================================
#[tokio::test]
async fn test_05_real_rss_sampling_and_duplicate_mcp_grouping() {
    let dir = tempdir().expect("创建临时目录失败");
    let repo_dir = dir.path().join("repo");
    fs::create_dir_all(&repo_dir).unwrap();
    init_test_git_repo(&repo_dir);

    let sock_path = dir.path().join("mem.sock");
    let db_path = dir.path().join("mem.db");
    let inst =
        start_daemon_instance(sock_path.clone(), &db_path, 2000).expect("启动实例失败");

    let repo_res = rpc_call_once(
        &sock_path,
        methods::REPO_ADD,
        Some(json!({ "root_path": repo_dir.to_string_lossy() })),
    )
    .await;
    let repo_id = repo_res["repo"]["id"].as_str().unwrap().to_string();

    // 在两个不同 Worktree 中各拉起一个带 `mcp` 标识且真实触碰 24 MiB 物理内存的子进程
    let py_script = "import sys,time; open(sys.argv[1],'w').write('1'); b = bytearray(24 * 1024 * 1024); b[::4096] = b'A' * (len(b) // 4096); print('MCP_READY', flush=True); time.sleep(30)";
    let flag1 = dir.path().join("r1");
    let flag2 = dir.path().join("r2");

    let mut wt_ids = Vec::new();
    for (name, flag) in [("wt-mcp-1", &flag1), ("wt-mcp-2", &flag2)] {
        let cmd = vec![
            "python3".to_string(),
            "-c".to_string(),
            py_script.to_string(),
            flag.to_string_lossy().into_owned(),
            "--mcp-server".to_string(),
            "playwright-mcp".to_string(),
        ];
        let res = rpc_call_once(
            &sock_path,
            methods::WORKTREE_CREATE,
            Some(json!({
                "repo_id": repo_id,
                "name": name,
                "agent_kind": "shell",
                "command": cmd,
            })),
        )
        .await;
        wt_ids.push(res["worktree"]["id"].as_str().unwrap().to_string());
    }

    // 等待两个 python3 子进程真实完成物理页分配
    for flag in [&flag1, &flag2] {
        for _ in 0..50 {
            if flag.exists() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(80)).await;
        }
    }
    tokio::time::sleep(Duration::from_millis(300)).await;

    let summary = rpc_call_once(&sock_path, methods::MEMORY_SUMMARY, None).await;
    let daemon_rss = summary["daemon_rss_bytes"].as_u64().unwrap();
    let total_wt_rss = summary["total_worktrees_rss_bytes"].as_u64().unwrap();
    assert!(daemon_rss > 0, "Daemon RSS 必须大于 0");
    assert!(
        total_wt_rss >= 40 * 1024 * 1024,
        "两个各自触碰 24 MiB 页的 MCP 子进程真实总 RSS 应 >= 40 MiB，实际为 {total_wt_rss}"
    );

    let groups = summary["duplicate_mcp_groups"].as_array().unwrap();
    let dup = groups
        .iter()
        .find(|g| {
            g["server_signature"]
                .as_str()
                .unwrap_or("")
                .contains("playwright-mcp")
        })
        .expect("应当检测到 playwright-mcp 重复分组");

    let count = dup["instance_count"].as_u64().unwrap();
    let total_rss = dup["total_rss_bytes"].as_u64().unwrap();
    let wasted = dup["wasted_rss_bytes"].as_u64().unwrap();
    assert_eq!(count, 2);
    assert!(total_rss >= 40 * 1024 * 1024);
    assert_eq!(wasted, total_rss - total_rss / 2);

    for wid in wt_ids {
        let _ = rpc_call_once(
            &sock_path,
            methods::WORKTREE_ARCHIVE,
            Some(json!({ "worktree_id": wid })),
        )
        .await;
    }
    inst.shutdown().await;
}

// =========================================================================
// 测试 6：Git 护栏测试（裸 force=true 必拦截，force_with_lease=true 放行）+ diff/status/log
// =========================================================================
#[tokio::test]
async fn test_06_git_guardrail_force_push_and_diff_status() {
    let dir = tempdir().expect("创建临时目录失败");
    let bare_remote = dir.path().join("remote.git");
    Command::new("git")
        .args(["init", "--bare", &bare_remote.to_string_lossy()])
        .output()
        .unwrap();

    let repo_dir = dir.path().join("repo");
    fs::create_dir_all(&repo_dir).unwrap();
    init_test_git_repo(&repo_dir);
    Command::new("git")
        .args([
            "-C",
            &repo_dir.to_string_lossy(),
            "remote",
            "add",
            "origin",
            &bare_remote.to_string_lossy(),
        ])
        .output()
        .unwrap();
    Command::new("git")
        .args(["-C", &repo_dir.to_string_lossy(), "push", "-u", "origin", "main"])
        .output()
        .unwrap();

    let sock_path = dir.path().join("git.sock");
    let db_path = dir.path().join("git.db");
    let inst =
        start_daemon_instance(sock_path.clone(), &db_path, 2000).expect("启动实例失败");

    let repo_res = rpc_call_once(
        &sock_path,
        methods::REPO_ADD,
        Some(json!({ "root_path": repo_dir.to_string_lossy() })),
    )
    .await;
    let repo_id = repo_res["repo"]["id"].as_str().unwrap().to_string();

    let wt_res = rpc_call_once(
        &sock_path,
        methods::WORKTREE_CREATE,
        Some(json!({ "repo_id": repo_id, "name": "wt-push" })),
    )
    .await;
    let wt_id = wt_res["worktree"]["id"].as_str().unwrap().to_string();
    let wt_path = PathBuf::from(wt_res["worktree"]["worktree_path"].as_str().unwrap());

    // 修改 README.md 并新增未跟踪文件检查 git.status / git.diff
    fs::write(wt_path.join("README.md"), "# Keel Test Repo\nline2-edited\nline3\nline4\n").unwrap();
    fs::write(wt_path.join("new_file.txt"), "hello diff\n").unwrap();

    let status_res = rpc_call_once(
        &sock_path,
        methods::GIT_STATUS,
        Some(json!({ "worktree_id": wt_id })),
    )
    .await;
    let files = status_res["files"].as_array().unwrap();
    assert!(files.iter().any(|f| f["path"] == "README.md" && f["status_code"] == "M"));
    assert!(files.iter().any(|f| f["path"] == "new_file.txt" && f["status_code"] == "??"));

    let diff_res = rpc_call_once(
        &sock_path,
        methods::GIT_DIFF,
        Some(json!({ "worktree_id": wt_id })),
    )
    .await;
    let diff_files = diff_res["files"].as_array().unwrap();
    assert!(diff_files.iter().any(|f| f["path"] == "README.md" && f["additions"].as_u64() == Some(2)));
    assert!(diff_files.iter().any(|f| f["path"] == "new_file.txt" && f["status"] == "added"));

    // 提交并查询 git.log
    let commit_res = rpc_call_once(
        &sock_path,
        methods::GIT_COMMIT,
        Some(json!({ "worktree_id": wt_id, "message": "feat: update files", "stage_all": true })),
    )
    .await;
    assert!(!commit_res["commit_hash"].as_str().unwrap().is_empty());

    let log_res = rpc_call_once(
        &sock_path,
        methods::GIT_LOG,
        Some(json!({ "worktree_id": wt_id, "limit": 5 })),
    )
    .await;
    assert_eq!(log_res["commits"][0]["message"], json!("feat: update files"));

    // 裸 force = true 必须被硬编码拦截报错
    let err = rpc_call_expect_err(
        &sock_path,
        methods::GIT_PUSH,
        Some(json!({
            "worktree_id": wt_id,
            "remote": "origin",
            "force": true,
            "force_with_lease": false,
        })),
    )
    .await;
    assert!(
        err.message.contains("force_with_lease"),
        "拦截错误应当提示改用 force_with_lease，实际: {}",
        err.message
    );

    // 启用 force_with_lease = true 必须放行并成功推向本地 bare remote
    let push_res = rpc_call_once(
        &sock_path,
        methods::GIT_PUSH,
        Some(json!({
            "worktree_id": wt_id,
            "remote": "origin",
            "force": true,
            "force_with_lease": true,
        })),
    )
    .await;
    assert_eq!(push_res["pushed"], json!(true));

    let _ = rpc_call_once(
        &sock_path,
        methods::WORKTREE_ARCHIVE,
        Some(json!({ "worktree_id": wt_id })),
    )
    .await;
    inst.shutdown().await;
}

// =========================================================================
// 测试 7：无侵入三层状态机测试（临时 Hook / $HOME/.claude 零改动 / OSC / ACP / 软休眠）
// =========================================================================
#[tokio::test]
async fn test_07_three_layer_tracker_hooks_osc_acp_and_safe_suspend() {
    let dir = tempdir().expect("创建临时目录失败");
    let repo_dir = dir.path().join("repo");
    fs::create_dir_all(&repo_dir).unwrap();
    init_test_git_repo(&repo_dir);

    // 记录 ~/.claude 修改快照，确认全过程零接触
    let claude_dir = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap()
        .join(".claude");
    let claude_existed_before = claude_dir.exists();
    let claude_mtime_before = fs::metadata(&claude_dir)
        .ok()
        .and_then(|m| m.modified().ok());

    let sock_path = dir.path().join("tracker.sock");
    let db_path = dir.path().join("tracker.db");
    let inst =
        start_daemon_instance(sock_path.clone(), &db_path, 2000).expect("启动实例失败");

    // 订阅广播事件流
    let ev_stream = UnixStream::connect(&sock_path).await.unwrap();
    let (mut ev_reader, _ev_writer) = split(ev_stream);

    let repo_res = rpc_call_once(
        &sock_path,
        methods::REPO_ADD,
        Some(json!({ "root_path": repo_dir.to_string_lossy() })),
    )
    .await;
    let repo_id = repo_res["repo"]["id"].as_str().unwrap().to_string();

    // --- 子测 A：第 1 层临时 Hook 目录 + 第 3 层 OSC 9 权限请求 + 软休眠端口拦截 ---
    let wt_pty = rpc_call_once(
        &sock_path,
        methods::WORKTREE_CREATE,
        Some(json!({
            "repo_id": repo_id,
            "name": "wt-pty-layers",
            "agent_kind": "shell",
            "command": ["sh", "-c", "python3 -c \"import socket,sys,time; s=socket.socket(); s.bind(('127.0.0.1',0)); s.listen(1); sys.stdout.write('\\x1b]9;Permission required to edit file\\x07'); sys.stdout.flush(); ans=sys.stdin.readline().strip(); print('GOT:'+ans, flush=True); time.sleep(30)\""],
        })),
    )
    .await;
    let wt_pty_id = wt_pty["worktree"]["id"].as_str().unwrap().to_string();
    let sess_pty_id = wt_pty["session"]["id"].as_str().unwrap().to_string();

    let hook_dir = PathBuf::from(format!("/tmp/keel-hooks-{sess_pty_id}"));
    assert!(hook_dir.exists(), "应当创建隔离临时 Hook 目录 {hook_dir:?}");
    assert!(hook_dir.join("keel-hook.sh").exists());

    // 等待第 3 层 OSC 9 触发 event.permission_requested
    let mut perm_req_id = None;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while tokio::time::Instant::now() < deadline && perm_req_id.is_none() {
        if let Ok(Ok(Some(f))) =
            tokio::time::timeout(Duration::from_millis(200), read_frame(&mut ev_reader)).await
        {
            if f.frame_type == FrameType::RpcJson {
                let v: Value = serde_json::from_slice(&f.payload).unwrap_or(Value::Null);
                if v["method"] == "event.permission_requested"
                    && v["params"]["session_id"] == json!(sess_pty_id)
                {
                    perm_req_id = v["params"]["request_id"].as_str().map(ToOwned::to_owned);
                }
            }
        }
    }
    let req_id_pty = perm_req_id.expect("OSC 9 应当触发 event.permission_requested");

    // 响应权限允许后，验证 PTY 收到 'y'
    let resp_ok = rpc_call_once(
        &sock_path,
        methods::PERMISSION_RESPOND,
        Some(json!({ "request_id": req_id_pty, "decision": "allow_once" })),
    )
    .await;
    assert_eq!(resp_ok["accepted"], json!(true));

    // 通过第 1 层写入 events.jsonl 验证触发 Idle
    fs::write(
        hook_dir.join("events.jsonl"),
        "{\"event\":\"Stop\",\"payload\":\"done turn\"}\n",
    )
    .unwrap();
    tokio::time::sleep(Duration::from_millis(450)).await;

    // 该子进程绑定了活跃监听 TCP 端口，未传 force=true 时 suspend 必须被拦截拒绝
    let susp_blocked = rpc_call_once(
        &sock_path,
        methods::SESSION_SUSPEND,
        Some(json!({ "session_id": sess_pty_id, "force": false })),
    )
    .await;
    assert_eq!(susp_blocked["suspended"], json!(false));
    assert!(!susp_blocked["active_ports"].as_array().unwrap().is_empty());

    // 强制休眠 force=true 成功释放进程并产生 resume_token
    let susp_forced = rpc_call_once(
        &sock_path,
        methods::SESSION_SUSPEND,
        Some(json!({ "session_id": sess_pty_id, "force": true })),
    )
    .await;
    assert_eq!(susp_forced["suspended"], json!(true));
    assert!(!susp_forced["resume_token"].as_str().unwrap().is_empty());

    // 恢复会话
    let resumed = rpc_call_once(
        &sock_path,
        methods::SESSION_RESUME,
        Some(json!({ "session_id": sess_pty_id })),
    )
    .await;
    assert_ne!(resumed["session"]["state"], json!("suspended"));

    // --- 子测 B：第 2 层 ACP stdio JSON-RPC 双向协议与权限审批流转 ---
    let acp_script_path = dir.path().join("mock_acp.py");
    fs::write(
        &acp_script_path,
        r#"import sys, json

def send(obj):
    sys.stdout.write(json.dumps(obj) + "\n")
    sys.stdout.flush()

for line in sys.stdin:
    line = line.strip()
    if not line:
        continue
    msg = json.loads(line)
    method = msg.get("method")
    if method == "initialize":
        send({"jsonrpc": "2.0", "id": msg["id"], "result": {"protocolVersion": 1}})
    elif method == "session/new":
        send({"jsonrpc": "2.0", "id": msg["id"], "result": {"sessionId": "acp-s-1"}})
    elif method == "session/prompt":
        send({"jsonrpc": "2.0", "method": "session/update", "params": {
            "sessionId": "acp-s-1",
            "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "Analyzing..."}}
        }})
        send({"jsonrpc": "2.0", "id": 9001, "method": "session/request_permission", "params": {
            "sessionId": "acp-s-1",
            "toolCall": {"toolCallId": "tc-1", "title": "bash"},
            "options": [
                {"optionId": "opt-allow", "name": "Allow once", "kind": "allow_once"},
                {"optionId": "opt-deny", "name": "Deny", "kind": "reject_once"}
            ]
        }})
        # 等待权限响应
        resp_line = sys.stdin.readline()
        resp = json.loads(resp_line)
        outcome = resp["result"]["outcome"]
        send({"jsonrpc": "2.0", "method": "session/update", "params": {
            "sessionId": "acp-s-1",
            "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": f"OUTCOME:{outcome['outcome']}:{outcome.get('option_id','')}"}}
        }})
        send({"jsonrpc": "2.0", "id": msg["id"], "result": {"stopReason": "end_turn"}})
"#,
    )
    .unwrap();

    let wt_acp = rpc_call_once(
        &sock_path,
        methods::WORKTREE_CREATE,
        Some(json!({
            "repo_id": repo_id,
            "name": "wt-acp",
            "agent_kind": "acp",
            "command": ["python3", "-u", acp_script_path.to_string_lossy()],
            "prompt": "do something",
        })),
    )
    .await;
    let wt_acp_id = wt_acp["worktree"]["id"].as_str().unwrap().to_string();
    let sess_acp_id = wt_acp["session"]["id"].as_str().unwrap().to_string();

    // 等待 ACP 发送 session/request_permission
    let mut acp_perm_id = None;
    let acp_deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while tokio::time::Instant::now() < acp_deadline && acp_perm_id.is_none() {
        if let Ok(Ok(Some(f))) =
            tokio::time::timeout(Duration::from_millis(200), read_frame(&mut ev_reader)).await
        {
            if f.frame_type == FrameType::RpcJson {
                let v: Value = serde_json::from_slice(&f.payload).unwrap_or(Value::Null);
                if v["method"] == "event.permission_requested"
                    && v["params"]["session_id"] == json!(sess_acp_id)
                {
                    acp_perm_id = v["params"]["request_id"].as_str().map(ToOwned::to_owned);
                }
            }
        }
    }
    let acp_req_id = acp_perm_id.expect("ACP 应当触发 event.permission_requested");

    let acp_perm_res = rpc_call_once(
        &sock_path,
        methods::PERMISSION_RESPOND,
        Some(json!({ "request_id": acp_req_id, "decision": "allow_once" })),
    )
    .await;
    assert_eq!(acp_perm_res["accepted"], json!(true));

    // 通过 session.attach 校验 ACP 回放缓冲收到 OUTCOME:selected:opt-allow
    tokio::time::sleep(Duration::from_millis(400)).await;
    let acp_stream = UnixStream::connect(&sock_path).await.unwrap();
    let (mut acp_r, mut acp_w) = split(acp_stream);
    let att = rpc_call_on_stream(
        &mut acp_r,
        &mut acp_w,
        1,
        methods::SESSION_ATTACH,
        Some(json!({ "session_id": sess_acp_id })),
    )
    .await;
    let acp_stream_id = att["stream_id"].as_u64().unwrap() as u32;
    let mut acp_out = String::new();
    let out_deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    while tokio::time::Instant::now() < out_deadline && !acp_out.contains("OUTCOME:selected:opt-allow") {
        if let Ok(Ok(Some(f))) =
            tokio::time::timeout(Duration::from_millis(150), read_frame(&mut acp_r)).await
        {
            if f.frame_type == FrameType::PtyOutput && f.stream_id == acp_stream_id {
                acp_out.push_str(&String::from_utf8_lossy(&f.payload));
            }
        }
    }
    assert!(
        acp_out.contains("OUTCOME:selected:opt-allow"),
        "ACP 子进程应当收到精确选项决策，实际输出: {acp_out}"
    );

    // 归档清理后断言临时 Hook 目录被全部删除，且 ~/.claude 绝对未被修改
    for wid in [wt_pty_id, wt_acp_id] {
        let _ = rpc_call_once(
            &sock_path,
            methods::WORKTREE_ARCHIVE,
            Some(json!({ "worktree_id": wid })),
        )
        .await;
    }
    assert!(!hook_dir.exists(), "归档后必须自动删除 /tmp/keel-hooks-<id>");
    assert_eq!(
        claude_dir.exists(),
        claude_existed_before,
        "严禁新增或删除用户全局 ~/.claude"
    );
    if claude_existed_before {
        let mtime_after = fs::metadata(&claude_dir).ok().and_then(|m| m.modified().ok());
        assert_eq!(mtime_after, claude_mtime_before, "严禁修改用户全局 ~/.claude");
    }

    inst.shutdown().await;
}

// =========================================================================
// 测试 8：红笔批注 commit_hash 基线漂移检测与回传测试
// =========================================================================
#[tokio::test]
async fn test_08_review_annotation_baseline_drift_and_dispatch() {
    let dir = tempdir().expect("创建临时目录失败");
    let repo_dir = dir.path().join("repo");
    fs::create_dir_all(&repo_dir).unwrap();
    init_test_git_repo(&repo_dir);

    let sock_path = dir.path().join("review.sock");
    let db_path = dir.path().join("review.db");
    let inst =
        start_daemon_instance(sock_path.clone(), &db_path, 2000).expect("启动实例失败");

    let repo_res = rpc_call_once(
        &sock_path,
        methods::REPO_ADD,
        Some(json!({ "root_path": repo_dir.to_string_lossy() })),
    )
    .await;
    let repo_id = repo_res["repo"]["id"].as_str().unwrap().to_string();

    let captured_path = dir.path().join("captured_prompt.txt");
    let wt_res = rpc_call_once(
        &sock_path,
        methods::WORKTREE_CREATE,
        Some(json!({
            "repo_id": repo_id,
            "name": "wt-review",
            "agent_kind": "shell",
            "command": ["sh", "-c", format!("cat >> {}; sleep 1", captured_path.to_string_lossy())],
        })),
    )
    .await;
    let wt_id = wt_res["worktree"]["id"].as_str().unwrap().to_string();
    let wt_path = PathBuf::from(wt_res["worktree"]["worktree_path"].as_str().unwrap());

    let head1 = keel_daemon::worktree_engine::current_head_hash(&wt_path);
    let add_res = rpc_call_once(
        &sock_path,
        methods::REVIEW_ADD_ANNOTATION,
        Some(json!({
            "worktree_id": wt_id,
            "commit_hash": head1,
            "file_path": "README.md",
            "side": DiffSide::New,
            "line_start": 2,
            "line_end": 3,
            "code_snippet": "line2\nline3",
            "comment_body": "请将这段描述改为更清晰的实现说明",
        })),
    )
    .await;
    let ann_id = add_res["annotation"]["id"].as_str().unwrap().to_string();
    assert_eq!(add_res["annotation"]["status"], json!("open"));

    // 未漂移前 list 返回 open
    let list1 = rpc_call_once(
        &sock_path,
        methods::REVIEW_LIST,
        Some(json!({ "worktree_id": wt_id })),
    )
    .await;
    assert_eq!(list1["current_head"], json!(head1));
    assert_eq!(list1["annotations"][0]["status"], json!("open"));

    // 修改 Worktree 内文件后，worktree.list 必须准确返回 dirty_files_count >= 1 与 open_annotations_count == 1
    fs::write(wt_path.join("README.md"), "# Updated\n").unwrap();
    let wt_list_dirty = rpc_call_once(
        &sock_path,
        methods::WORKTREE_LIST,
        Some(json!({ "repo_id": repo_id })),
    )
    .await;
    let wt_item = wt_list_dirty["worktrees"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["worktree"]["id"] == json!(wt_id))
        .expect("worktree.list 应当包含目标 worktree");
    assert!(
        wt_item["dirty_files_count"].as_u64().unwrap() >= 1,
        "修改文件后 dirty_files_count 应 >= 1，实际: {:?}",
        wt_item["dirty_files_count"]
    );
    assert_eq!(
        wt_item["open_annotations_count"],
        json!(1),
        "存在 1 条 open 红笔批注时 open_annotations_count 应为 1"
    );

    // 执行新提交导致 HEAD 漂移
    let commit_res = rpc_call_once(
        &sock_path,
        methods::GIT_COMMIT,
        Some(json!({ "worktree_id": wt_id, "message": "drift head", "stage_all": true })),
    )
    .await;
    let head2 = commit_res["commit_hash"].as_str().unwrap().to_string();
    assert_ne!(head1, head2);

    // 漂移后 list 检测出基线变化并标记 outdated
    let list2 = rpc_call_once(
        &sock_path,
        methods::REVIEW_LIST,
        Some(json!({ "worktree_id": wt_id })),
    )
    .await;
    assert_eq!(list2["current_head"], json!(head2));
    assert_eq!(list2["annotations"][0]["status"], json!("outdated"));

    // 提交且批注过期后，worktree.list 返回 dirty_files_count == 0 与 open_annotations_count == 0
    let wt_list_clean = rpc_call_once(
        &sock_path,
        methods::WORKTREE_LIST,
        Some(json!({ "repo_id": repo_id })),
    )
    .await;
    let wt_item_clean = wt_list_clean["worktrees"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["worktree"]["id"] == json!(wt_id))
        .unwrap();
    assert_eq!(wt_item_clean["dirty_files_count"], json!(0));
    assert_eq!(wt_item_clean["open_annotations_count"], json!(0));

    // 派发给 Agent 时必须返回 head_drifted=true 并写入会话 PTY stdin
    let disp_res = rpc_call_once(
        &sock_path,
        methods::REVIEW_DISPATCH_TO_AGENT,
        Some(json!({
            "worktree_id": wt_id,
            "commit_hash": head1,
            "annotation_ids": [ann_id],
        })),
    )
    .await;
    assert_eq!(disp_res["dispatched_count"], json!(1));
    assert_eq!(disp_res["head_drifted"], json!(true));
    let prompt_sent = disp_res["prompt_sent"].as_str().unwrap();
    assert!(prompt_sent.contains("README.md"));
    assert!(prompt_sent.contains("L2-L3"));
    assert!(prompt_sent.contains("请将这段描述改为更清晰的实现说明"));

    // 校验批注状态更新为 dispatched，且 stdin 实际收到文本
    let list3 = rpc_call_once(
        &sock_path,
        methods::REVIEW_LIST,
        Some(json!({ "worktree_id": wt_id })),
    )
    .await;
    assert_eq!(list3["annotations"][0]["status"], json!("dispatched"));

    let mut received_in_pty = String::new();
    for _ in 0..30 {
        if let Ok(content) = fs::read_to_string(&captured_path) {
            if content.contains("README.md") {
                received_in_pty = content;
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(
        received_in_pty.contains("请将这段描述改为更清晰的实现说明"),
        "Agent 会话 PTY stdin 必须实际收到审阅修复指令"
    );

    // 验证 review.update 与 review.delete
    let updated = rpc_call_once(
        &sock_path,
        methods::REVIEW_UPDATE,
        Some(json!({ "id": ann_id, "status": AnnotationStatus::Resolved })),
    )
    .await;
    assert_eq!(updated["annotation"]["status"], json!("resolved"));

    let deleted = rpc_call_once(
        &sock_path,
        methods::REVIEW_DELETE,
        Some(json!({ "id": ann_id })),
    )
    .await;
    assert_eq!(deleted["deleted"], json!(true));

    let _ = rpc_call_once(
        &sock_path,
        methods::WORKTREE_ARCHIVE,
        Some(json!({ "worktree_id": wt_id })),
    )
    .await;
    inst.shutdown().await;
}

// =========================================================================
// 测试 9：赛马比稿 + 自动验收门禁（passed / failed 分支 + pick_winner）集成测试
// =========================================================================
#[tokio::test]
async fn test_09_compare_race_verify_and_pick_winner() {
    let dir = tempdir().expect("创建临时目录失败");
    let repo_dir = dir.path().join("repo");
    fs::create_dir_all(&repo_dir).unwrap();
    init_test_git_repo(&repo_dir);

    let sock_path = dir.path().join("race.sock");
    let db_path = dir.path().join("race.db");
    let inst =
        start_daemon_instance(sock_path.clone(), &db_path, 2000).expect("启动实例失败");

    let repo_res = rpc_call_once(
        &sock_path,
        methods::REPO_ADD,
        Some(json!({ "root_path": repo_dir.to_string_lossy() })),
    )
    .await;
    let repo_id = repo_res["repo"]["id"].as_str().unwrap().to_string();

    // 发起双 Shell 参赛赛马，验收命令要求存在合格产物 `solution.txt` 且内容为 OK
    let race_res = rpc_call_once(
        &sock_path,
        methods::COMPARE_CREATE_RACE,
        Some(json!({
            "repo_id": repo_id,
            "prompt_text": "echo 'race started'",
            "agents": [AgentKind::Shell, AgentKind::Shell],
            "verify_cmd": "grep -q '^OK$' solution.txt",
        })),
    )
    .await;
    let race_id = race_res["race"]["id"].as_str().unwrap().to_string();
    let entries = race_res["race"]["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 2);
    let wt1_id = entries[0]["worktree_id"].as_str().unwrap().to_string();
    let wt2_id = entries[1]["worktree_id"].as_str().unwrap().to_string();

    // 查询两个参赛 Worktree 的路径，使 wt1 产出合格文件而 wt2 产出不合格文件
    let wt_list = rpc_call_once(
        &sock_path,
        methods::WORKTREE_LIST,
        Some(json!({ "repo_id": repo_id })),
    )
    .await;
    let find_wt_path = |target_id: &str| -> PathBuf {
        let item = wt_list["worktrees"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["worktree"]["id"] == json!(target_id))
            .unwrap();
        PathBuf::from(item["worktree"]["worktree_path"].as_str().unwrap())
    };
    let wt1_path = find_wt_path(&wt1_id);
    let wt2_path = find_wt_path(&wt2_id);

    fs::write(wt1_path.join("solution.txt"), "OK\n").unwrap();
    fs::write(wt2_path.join("solution.txt"), "WRONG\n").unwrap();

    // 运行自动验收门禁
    let verify_res = rpc_call_once(
        &sock_path,
        methods::COMPARE_RUN_VERIFY,
        Some(json!({ "race_id": race_id })),
    )
    .await;
    let verified_entries = verify_res["race"]["entries"].as_array().unwrap();
    let e1 = verified_entries
        .iter()
        .find(|e| e["worktree_id"] == json!(wt1_id))
        .unwrap();
    let e2 = verified_entries
        .iter()
        .find(|e| e["worktree_id"] == json!(wt2_id))
        .unwrap();

    assert_eq!(
        serde_json::from_value::<VerifyStatus>(e1["verify_status"].clone()).unwrap(),
        VerifyStatus::Passed
    );
    assert_eq!(
        serde_json::from_value::<VerifyStatus>(e2["verify_status"].clone()).unwrap(),
        VerifyStatus::Failed
    );
    assert!(e1["files_changed"].as_u64().unwrap() >= 1);

    // 选定 wt1 为优胜分支并归档落败分支 wt2
    let pick_res = rpc_call_once(
        &sock_path,
        methods::COMPARE_PICK_WINNER,
        Some(json!({
            "race_id": race_id,
            "winner_worktree_id": wt1_id,
            "archive_losers": true,
        })),
    )
    .await;

    assert_eq!(
        serde_json::from_value::<RaceStatus>(pick_res["race"]["status"].clone()).unwrap(),
        RaceStatus::Completed
    );
    assert_eq!(pick_res["race"]["winner_wt_id"], json!(wt1_id));
    assert!(!pick_res["merged_commit"].as_str().unwrap().is_empty());
    assert_eq!(pick_res["archived_worktree_ids"], json!([wt2_id]));

    // 验证主仓库 main 分支已包含胜者文件，且落败 Worktree 物理目录已清理
    assert_eq!(
        fs::read_to_string(repo_dir.join("solution.txt")).unwrap(),
        "OK\n"
    );
    assert!(!wt2_path.exists(), "落败 Worktree 应当已被归档删除");

    // 清理胜者 worktree
    let _ = rpc_call_once(
        &sock_path,
        methods::WORKTREE_ARCHIVE,
        Some(json!({ "worktree_id": wt1_id })),
    )
    .await;
    inst.shutdown().await;
}

// =========================================================================
// 测试 10：Extension Gateway 默认零端口监听 + 随机配对 Token 测试
// =========================================================================
#[tokio::test]
async fn test_10_extension_gateway_default_off_and_pairing_token() {
    let dir = tempdir().expect("创建临时目录失败");
    let sock_path = dir.path().join("ext.sock");
    let db_path = dir.path().join("ext.db");
    let inst =
        start_daemon_instance(sock_path.clone(), &db_path, 2000).expect("启动实例失败");

    // 1. 默认关闭，零监听端口
    let st0 = rpc_call_once(&sock_path, methods::EXTENSION_STATUS, None).await;
    assert_eq!(st0["enabled"], json!(false));
    assert_eq!(st0["listen_addr"], Value::Null);
    assert_eq!(st0["pairing_token_active"], json!(false));

    // 2. 显式开启网关，获取回环地址与 64 hex 随机 Token（32 字节）
    let toggle_on = rpc_call_once(
        &sock_path,
        methods::EXTENSION_TOGGLE,
        Some(json!({ "enabled": true })),
    )
    .await;
    assert_eq!(toggle_on["enabled"], json!(true));
    let addr = toggle_on["listen_addr"].as_str().unwrap().to_string();
    let token = toggle_on["pairing_token"].as_str().unwrap().to_string();
    assert!(addr.starts_with("127.0.0.1:"));
    assert_eq!(token.len(), 64, "32 字节随机配对 Token 应编码为 64 个十六进制字符");

    let info_on = rpc_call_once(&sock_path, methods::DAEMON_INFO, None).await;
    assert_eq!(info_on["listening_tcp_ports"], json!(1));

    // 3. 验证无 Token 或错误 Token 连接被严格拒绝
    let bad_url = format!("ws://{addr}/?token=wrong-token");
    assert!(
        tokio_tungstenite::connect_async(bad_url).await.is_err(),
        "无效配对 Token 应当被拒绝连接"
    );

    // 4. 校验错误 Origin 被拒绝
    let mut bad_origin_req = format!("ws://{addr}/?token={token}")
        .into_client_request()
        .unwrap();
    bad_origin_req
        .headers_mut()
        .insert("Origin", "https://evil.example.com".parse().unwrap());
    assert!(
        tokio_tungstenite::connect_async(bad_origin_req).await.is_err(),
        "非本机/非扩展 Origin 应当被拒绝"
    );

    // 5. 正确 Bearer Token + 合法 Origin 成功建立 WebSocket 连接并执行 RPC
    let mut ok_req = format!("ws://{addr}/").into_client_request().unwrap();
    ok_req
        .headers_mut()
        .insert("Authorization", format!("Bearer {token}").parse().unwrap());
    ok_req
        .headers_mut()
        .insert("Origin", "chrome-extension://abcdef".parse().unwrap());

    let (mut ws, _) = tokio_tungstenite::connect_async(ok_req)
        .await
        .expect("合法 Token 的扩展网关握手失败");
    let ping_req = RpcRequest::new(RpcId::Number(77), methods::DAEMON_PING, None);
    ws.send(Message::Text(serde_json::to_string(&ping_req).unwrap().into()))
        .await
        .unwrap();

    let reply_msg = tokio::time::timeout(Duration::from_secs(2), ws.next())
        .await
        .expect("等待 WS RPC 响应超时")
        .unwrap()
        .unwrap();
    let reply_txt = reply_msg.into_text().unwrap();
    let reply: RpcResponse = serde_json::from_str(&reply_txt).unwrap();
    assert_eq!(reply.id, Some(RpcId::Number(77)));
    assert_eq!(reply.result.unwrap()["pong"], json!(true));
    let _ = ws.close(None).await;

    // 6. 关闭网关，监听器必须立刻释放，port 恢复 0 监听
    let toggle_off = rpc_call_once(
        &sock_path,
        methods::EXTENSION_TOGGLE,
        Some(json!({ "enabled": false })),
    )
    .await;
    assert_eq!(toggle_off["enabled"], json!(false));
    assert_eq!(toggle_off["listen_addr"], Value::Null);

    let info_off = rpc_call_once(&sock_path, methods::DAEMON_INFO, None).await;
    assert_eq!(info_off["listening_tcp_ports"], json!(0));

    // 关闭后原网关应当已释放端口且不再接受原 Token 握手（即使内核瞬间将同临时端口复用给并发测试也不会通过鉴权）
    let mut still_reachable_by_old_token = true;
    for _ in 0..10 {
        if tokio::net::TcpStream::connect(&addr).await.is_err() {
            still_reachable_by_old_token = false;
            break;
        }
        let mut retry_req = format!("ws://{addr}/").into_client_request().unwrap();
        retry_req
            .headers_mut()
            .insert("Authorization", format!("Bearer {token}").parse().unwrap());
        retry_req
            .headers_mut()
            .insert("Origin", "chrome-extension://abcdef".parse().unwrap());
        if tokio_tungstenite::connect_async(retry_req).await.is_err() {
            still_reachable_by_old_token = false;
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(
        !still_reachable_by_old_token,
        "关闭网关后不应再监听原端口或接受旧 Token 握手 {addr}"
    );

    inst.shutdown().await;
}

// =========================================================================
// 测试 11：跨 Worktree 冲突雷达与主分支安全同步（含自动 --abort 回滚）测试
// =========================================================================
#[tokio::test]
async fn test_11_conflict_radar_and_safe_sync_base() {
    let dir = tempdir().expect("创建临时目录失败");
    let repo_dir = dir.path().join("repo");
    fs::create_dir_all(&repo_dir).unwrap();
    init_test_git_repo(&repo_dir);

    // 在 main 分支预先放置一个共享文件 `shared.rs`，便于构造同行冲突场景
    fs::write(
        repo_dir.join("shared.rs"),
        "pub fn shared_value() -> &'static str {\n    \"base\"\n}\n",
    )
    .unwrap();
    let run_main_git = |args: &[&str]| {
        let out = Command::new("git")
            .args(args)
            .current_dir(&repo_dir)
            .output()
            .expect("在主仓库执行 git 失败");
        assert!(
            out.status.success(),
            "主仓库 git {:?} 失败: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
    };
    run_main_git(&["add", "shared.rs"]);
    run_main_git(&["commit", "-m", "add shared.rs"]);

    let sock_path = dir.path().join("radar-sync.sock");
    let db_path = dir.path().join("radar-sync.db");
    let inst =
        start_daemon_instance(sock_path.clone(), &db_path, 2000).expect("启动实例失败");

    let repo_res = rpc_call_once(
        &sock_path,
        methods::REPO_ADD,
        Some(json!({ "root_path": repo_dir.to_string_lossy() })),
    )
    .await;
    let repo_id = repo_res["repo"]["id"].as_str().unwrap().to_string();

    // 创建两个活跃 Worktree：wt-a 与 wt-b
    let wt_a_res = rpc_call_once(
        &sock_path,
        methods::WORKTREE_CREATE,
        Some(json!({
            "repo_id": repo_id,
            "name": "wt-radar-a",
            "agent_kind": "shell",
            "command": ["sh", "-c", "sleep 2"],
        })),
    )
    .await;
    let wt_a_id = wt_a_res["worktree"]["id"].as_str().unwrap().to_string();
    let wt_a_path = PathBuf::from(wt_a_res["worktree"]["worktree_path"].as_str().unwrap());

    let wt_b_res = rpc_call_once(
        &sock_path,
        methods::WORKTREE_CREATE,
        Some(json!({
            "repo_id": repo_id,
            "name": "wt-radar-b",
            "agent_kind": "shell",
            "command": ["sh", "-c", "sleep 2"],
        })),
    )
    .await;
    let wt_b_id = wt_b_res["worktree"]["id"].as_str().unwrap().to_string();
    let wt_b_path = PathBuf::from(wt_b_res["worktree"]["worktree_path"].as_str().unwrap());

    // 1) wt-a 修改 shared.rs 并提交；wt-b 修改同一文件 shared.rs 但保留为未提交改动
    fs::write(
        wt_a_path.join("shared.rs"),
        "pub fn shared_value() -> &'static str {\n    \"branch-a\"\n}\n",
    )
    .unwrap();
    let _ = rpc_call_once(
        &sock_path,
        methods::GIT_COMMIT,
        Some(json!({
            "worktree_id": wt_a_id,
            "message": "wt-a modify shared.rs",
            "stage_all": true,
        })),
    )
    .await;

    fs::write(
        wt_b_path.join("shared.rs"),
        "pub fn shared_value() -> &'static str {\n    \"branch-b-dirty\"\n}\n",
    )
    .unwrap();

    // 调用 worktree.conflict_radar，断言精确检出 shared.rs
    let radar_res = rpc_call_once(
        &sock_path,
        methods::WORKTREE_CONFLICT_RADAR,
        Some(json!({ "repo_id": repo_id })),
    )
    .await;
    let reports: Vec<ConflictRadarReport> =
        serde_json::from_value(radar_res["reports"].clone()).expect("解析 ConflictRadarReport 失败");
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].repo_id, repo_id);
    assert_eq!(reports[0].scanned_worktrees, 2);
    let shared_conflict = reports[0]
        .conflicts
        .iter()
        .find(|c| c.file_path == "shared.rs")
        .expect("冲突雷达应当检出被两路工作区同时修改的 shared.rs");
    assert!(shared_conflict.worktree_ids.contains(&wt_a_id));
    assert!(shared_conflict.worktree_ids.contains(&wt_b_id));
    assert_eq!(shared_conflict.branches.len(), 2);

    // 验证存在未提交改动的 wt-b 同步会被安全拒绝，且保留其未提交代码
    let dirty_sync_val = rpc_call_once(
        &sock_path,
        methods::WORKTREE_SYNC_BASE,
        Some(json!({ "worktree_id": wt_b_id, "strategy": SyncStrategy::Rebase })),
    )
    .await;
    let dirty_sync: WorktreeSyncResult = serde_json::from_value(dirty_sync_val).unwrap();
    assert!(!dirty_sync.synced);
    assert!(fs::read_to_string(wt_b_path.join("shared.rs"))
        .unwrap()
        .contains("branch-b-dirty"));

    // 2) main 前进一个无冲突提交 -> wt-a sync_base(rebase) 成功同步；再次调用返回 already_up_to_date
    fs::write(repo_dir.join("upstream.txt"), "from main\n").unwrap();
    run_main_git(&["add", "upstream.txt"]);
    run_main_git(&["commit", "-m", "main add upstream.txt"]);

    let sync_ok_val = rpc_call_once(
        &sock_path,
        methods::WORKTREE_SYNC_BASE,
        Some(json!({ "worktree_id": wt_a_id, "strategy": SyncStrategy::Rebase })),
    )
    .await;
    let sync_ok: WorktreeSyncResult = serde_json::from_value(sync_ok_val).unwrap();
    assert!(sync_ok.synced, "无冲突同步应当成功: {:?}", sync_ok);
    assert!(!sync_ok.already_up_to_date);
    assert!(sync_ok.conflict_files.is_empty());
    assert!(!sync_ok.new_head.is_empty());
    assert_eq!(
        fs::read_to_string(wt_a_path.join("upstream.txt")).unwrap(),
        "from main\n"
    );

    // 再次调用应返回 already_up_to_date == true
    let sync_noop_val = rpc_call_once(
        &sock_path,
        methods::WORKTREE_SYNC_BASE,
        Some(json!({ "worktree_id": wt_a_id, "strategy": SyncStrategy::Rebase })),
    )
    .await;
    let sync_noop: WorktreeSyncResult = serde_json::from_value(sync_noop_val).unwrap();
    assert!(sync_noop.synced);
    assert!(sync_noop.already_up_to_date);

    // 3) main 前进一个与 wt-a 同行冲突的提交 -> sync_base 失败并返回冲突文件，且自动 --abort 回滚保持干净
    fs::write(
        repo_dir.join("shared.rs"),
        "pub fn shared_value() -> &'static str {\n    \"main-conflict\"\n}\n",
    )
    .unwrap();
    run_main_git(&["add", "shared.rs"]);
    run_main_git(&["commit", "-m", "main conflicting change on shared.rs"]);

    let head_before_conflict = keel_daemon::worktree_engine::current_head_hash(&wt_a_path);
    let sync_conflict_val = rpc_call_once(
        &sock_path,
        methods::WORKTREE_SYNC_BASE,
        Some(json!({ "worktree_id": wt_a_id, "strategy": SyncStrategy::Rebase })),
    )
    .await;
    let sync_conflict: WorktreeSyncResult = serde_json::from_value(sync_conflict_val).unwrap();
    assert!(!sync_conflict.synced, "冲突时 synced 必须为 false");
    assert!(!sync_conflict.already_up_to_date);
    assert!(
        sync_conflict.conflict_files.contains(&"shared.rs".to_string()),
        "conflict_files 应包含 shared.rs，实际: {:?}",
        sync_conflict.conflict_files
    );
    assert_eq!(
        keel_daemon::worktree_engine::current_head_hash(&wt_a_path),
        head_before_conflict,
        "冲突自动回滚后 HEAD 必须还原为同步前"
    );

    // 验证 git.status 干净无冲突残留，且文件内容未被冲突标记污染
    let status_after = rpc_call_once(
        &sock_path,
        methods::GIT_STATUS,
        Some(json!({ "worktree_id": wt_a_id })),
    )
    .await;
    assert_eq!(
        status_after["files"].as_array().unwrap().len(),
        0,
        "自动 rebase --abort 后 git.status 必须保持完全干净: {:?}",
        status_after
    );
    assert!(fs::read_to_string(wt_a_path.join("shared.rs"))
        .unwrap()
        .contains("branch-a"));

    // 同步验证 merge 策略同样会在冲突时自动 merge --abort 回滚保持干净
    let sync_merge_conflict_val = rpc_call_once(
        &sock_path,
        methods::WORKTREE_SYNC_BASE,
        Some(json!({ "worktree_id": wt_a_id, "strategy": SyncStrategy::Merge })),
    )
    .await;
    let sync_merge_conflict: WorktreeSyncResult =
        serde_json::from_value(sync_merge_conflict_val).unwrap();
    assert!(!sync_merge_conflict.synced);
    assert!(sync_merge_conflict
        .conflict_files
        .contains(&"shared.rs".to_string()));
    let status_after_merge = rpc_call_once(
        &sock_path,
        methods::GIT_STATUS,
        Some(json!({ "worktree_id": wt_a_id })),
    )
    .await;
    assert_eq!(
        status_after_merge["files"].as_array().unwrap().len(),
        0,
        "自动 merge --abort 后 git.status 也必须完全干净"
    );

    for wid in [wt_a_id, wt_b_id] {
        let _ = rpc_call_once(
            &sock_path,
            methods::WORKTREE_ARCHIVE,
            Some(json!({ "worktree_id": wid })),
        )
        .await;
    }
    inst.shutdown().await;
}

// =========================================================================
// 测试 12：一键 Commit / 创建 PR 安全护栏与 CI 失败日志回灌 Agent 集成测试
// =========================================================================
#[tokio::test]
async fn test_12_commit_pr_guardrails_and_feed_ci_to_agent() {
    let dir = tempdir().expect("创建临时目录失败");
    let repo_dir = dir.path().join("repo");
    fs::create_dir_all(&repo_dir).unwrap();
    init_test_git_repo(&repo_dir);

    let sock_path = dir.path().join("pr-ci.sock");
    let db_path = dir.path().join("pr-ci.db");
    let inst =
        start_daemon_instance(sock_path.clone(), &db_path, 2000).expect("启动实例失败");

    let repo_res = rpc_call_once(
        &sock_path,
        methods::REPO_ADD,
        Some(json!({ "root_path": repo_dir.to_string_lossy() })),
    )
    .await;
    let repo_id = repo_res["repo"]["id"].as_str().unwrap().to_string();

    // 启动 Shell 会话模拟 Agent 接收标准输入，并将写入 PTY 的指令落盘以便精确断言
    let captured_path = dir.path().join("captured_ci_prompt.txt");
    let wt_res = rpc_call_once(
        &sock_path,
        methods::WORKTREE_CREATE,
        Some(json!({
            "repo_id": repo_id,
            "name": "wt-pr-ci",
            "agent_kind": "shell",
            "command": ["sh", "-c", format!("cat >> {}; sleep 1", captured_path.to_string_lossy())],
        })),
    )
    .await;
    let wt_id = wt_res["worktree"]["id"].as_str().unwrap().to_string();
    let sess_id = wt_res["session"]["id"].as_str().unwrap().to_string();
    let wt_path = PathBuf::from(wt_res["worktree"]["worktree_path"].as_str().unwrap());

    // 1) 在 Worktree 修改文件并调用 git.commit 成功生成提交
    fs::write(wt_path.join("ci_fix.rs"), "pub fn broken() -> i32 { 42 }\n").unwrap();
    let commit_res = rpc_call_once(
        &sock_path,
        methods::GIT_COMMIT,
        Some(json!({
            "worktree_id": wt_id,
            "message": "feat: add ci_fix module",
            "stage_all": true,
        })),
    )
    .await;
    let commit_hash = commit_res["commit_hash"].as_str().unwrap_or("");
    assert!(!commit_hash.is_empty(), "git.commit 应当返回有效的 commit_hash");

    let status_after_commit = rpc_call_once(
        &sock_path,
        methods::GIT_STATUS,
        Some(json!({ "worktree_id": wt_id })),
    )
    .await;
    assert_eq!(
        status_after_commit["files"].as_array().unwrap().len(),
        0,
        "提交后工作区应当保持干净"
    );

    // 2) 调用 git.feed_ci_to_agent（带模拟失败日志与失败 check 名称）
    let sim_log = "error[E0308]: mismatched types\n  --> src/lib.rs:18:5\n中文CI失败日志定位测试";
    let feed_val = rpc_call_once(
        &sock_path,
        methods::GIT_FEED_CI_TO_AGENT,
        Some(json!({
            "worktree_id": wt_id,
            "custom_failure_log": sim_log,
            "failed_check_names": ["cargo-test", "clippy-lint"],
        })),
    )
    .await;
    let feed_res: FeedCiResult =
        serde_json::from_value(feed_val).expect("反序列化 FeedCiResult 失败");
    assert_eq!(feed_res.worktree_id, wt_id);
    assert_eq!(feed_res.session_id, sess_id);
    assert_eq!(
        feed_res.failed_checks,
        vec!["cargo-test".to_string(), "clippy-lint".to_string()]
    );
    assert!(feed_res.prompt_sent.contains("cargo-test"));
    assert!(feed_res.prompt_sent.contains("clippy-lint"));
    assert!(feed_res.prompt_sent.contains("error[E0308]"));
    assert!(feed_res.prompt_sent.contains("中文CI失败日志定位测试"));

    // 验证模拟 Agent 的 PTY stdin 真实收到了该注入指令
    let mut received_in_pty = String::new();
    for _ in 0..30 {
        if let Ok(content) = fs::read_to_string(&captured_path) {
            if content.contains("中文CI失败日志定位测试") {
                received_in_pty = content;
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(
        received_in_pty.contains("cargo-test")
            && received_in_pty.contains("error[E0308]")
            && received_in_pty.contains("中文CI失败日志定位测试"),
        "Agent 会话 PTY stdin 必须真实收到 CI 修复指令，实际内容: {received_in_pty}"
    );

    // 3) 在无远端仓库上调用 git.create_pr（push_first: true）断言返回清晰可读错误而非 panic
    let pr_err = rpc_call_expect_err(
        &sock_path,
        methods::GIT_CREATE_PR,
        Some(json!({
            "worktree_id": wt_id,
            "title": "feat: test pr without remote",
            "draft": true,
            "push_first": true,
        })),
    )
    .await;
    assert!(
        !pr_err.message.trim().is_empty()
            && (pr_err.message.contains("推送") || pr_err.message.contains("失败")),
        "无远端调用 git.create_pr 应返回清晰中文报错，实际: {}",
        pr_err.message
    );

    // 确认错误路径未影响 Daemon 稳定性
    let ping = rpc_call_once(&sock_path, methods::DAEMON_PING, None).await;
    assert_eq!(ping["pong"], json!(true));

    let _ = rpc_call_once(
        &sock_path,
        methods::WORKTREE_ARCHIVE,
        Some(json!({ "worktree_id": wt_id })),
    )
    .await;
    inst.shutdown().await;
}

// =========================================================================
// 测试 13：Steering Queue 运行中指令排队闭环与全生态 Agent 自动探测集成测试
// =========================================================================
#[tokio::test]
async fn test_13_steering_queue_and_available_agents() {
    let dir = tempdir().expect("创建临时目录失败");
    let repo_dir = dir.path().join("repo");
    fs::create_dir_all(&repo_dir).unwrap();
    init_test_git_repo(&repo_dir);

    // 写入包含自定义 Agent 预设的 .keel.toml
    fs::write(
        repo_dir.join(".keel.toml"),
        r#"
[[agents.presets]]
id = "my-custom-sh"
display_name = "自定义 Shell Agent"
command = ["/bin/sh"]
resume_arg = "--resume"
"#,
    )
    .unwrap();
    let add_out = Command::new("git")
        .args(["add", ".keel.toml"])
        .current_dir(&repo_dir)
        .output()
        .unwrap();
    assert!(add_out.status.success());
    let commit_out = Command::new("git")
        .args(["commit", "-m", "add custom agent preset"])
        .current_dir(&repo_dir)
        .output()
        .unwrap();
    assert!(commit_out.status.success());

    let sock_path = dir.path().join("steering-queue.sock");
    let db_path = dir.path().join("steering-queue.db");
    let inst =
        start_daemon_instance(sock_path.clone(), &db_path, 2000).expect("启动实例失败");
    let core = Arc::clone(&inst.core);

    // 订阅全局事件流，用于断言 event.queue_updated 推送
    let ev_stream = UnixStream::connect(&sock_path).await.unwrap();
    let (mut ev_reader, _ev_writer) = split(ev_stream);

    let repo_res = rpc_call_once(
        &sock_path,
        methods::REPO_ADD,
        Some(json!({ "root_path": repo_dir.to_string_lossy() })),
    )
    .await;
    let repo_id = repo_res["repo"]["id"].as_str().unwrap().to_string();

    // 1) 调用 daemon.available_agents 验证全生态 Agent 与自定义预设探测
    let avail_res = rpc_call_once(
        &sock_path,
        methods::DAEMON_AVAILABLE_AGENTS,
        Some(json!({ "repo_id": repo_id })),
    )
    .await;
    let agents: Vec<AvailableAgentInfo> =
        serde_json::from_value(avail_res["agents"].clone()).expect("解析 AvailableAgentInfo 失败");
    let ids: Vec<&str> = agents.iter().map(|a| a.id.as_str()).collect();
    for expected_id in [
        "claude",
        "codex",
        "gemini",
        "opencode",
        "aider",
        "acp",
        "shell",
        "my-custom-sh",
    ] {
        assert!(
            ids.contains(&expected_id),
            "daemon.available_agents 应包含 {expected_id}，实际: {ids:?}"
        );
    }
    let shell_info = agents.iter().find(|a| a.id == "shell").unwrap();
    assert!(shell_info.installed, "本机 Shell 必须探测为已安装");
    assert!(shell_info.resolved_path.is_some());
    let custom_info = agents.iter().find(|a| a.id == "my-custom-sh").unwrap();
    assert!(custom_info.is_custom);
    assert_eq!(custom_info.kind, AgentKind::Custom);
    assert!(custom_info.installed, "自定义预设 /bin/sh 应探测为已安装");

    // 2) 启动 shell 会话并将其置于 Working 状态，连续入队 3 条指令 (A, B, C)
    let wt_res = rpc_call_once(
        &sock_path,
        methods::WORKTREE_CREATE,
        Some(json!({
            "repo_id": repo_id,
            "name": "wt-steering-queue",
            "agent_kind": "shell",
            "command": ["sh", "-c", "while IFS= read -r line; do echo \"PTY_RECV:$line\"; done"],
            "prompt": "BOOT_WORKING",
        })),
    )
    .await;
    let wt_id = wt_res["worktree"]["id"].as_str().unwrap().to_string();
    let sess_id = wt_res["session"]["id"].as_str().unwrap().to_string();

    // 确认会话处于 Working 状态
    let sess_db = core.store.get_session(&sess_id).unwrap().unwrap();
    assert_eq!(sess_db.state, AgentState::Working);

    let q_a = rpc_call_once(
        &sock_path,
        methods::SESSION_QUEUE_PROMPT,
        Some(json!({
            "session_id": sess_id,
            "prompt_text": "STEER_PROMPT_A",
            "dispatch_if_idle": true,
        })),
    )
    .await;
    assert_eq!(q_a["dispatched_immediately"], json!(false));
    let id_a = q_a["item"]["id"].as_str().unwrap().to_string();

    let q_b = rpc_call_once(
        &sock_path,
        methods::SESSION_QUEUE_PROMPT,
        Some(json!({
            "session_id": sess_id,
            "prompt_text": "STEER_PROMPT_B",
        })),
    )
    .await;
    let id_b = q_b["item"]["id"].as_str().unwrap().to_string();

    let q_c = rpc_call_once(
        &sock_path,
        methods::SESSION_QUEUE_PROMPT,
        Some(json!({
            "session_id": sess_id,
            "prompt_text": "STEER_PROMPT_C",
        })),
    )
    .await;
    let id_c = q_c["item"]["id"].as_str().unwrap().to_string();
    assert_eq!(q_c["pending_count"], json!(3));

    let list_1 = rpc_call_once(
        &sock_path,
        methods::SESSION_LIST_QUEUE,
        Some(json!({ "session_id": sess_id })),
    )
    .await;
    let items_1: Vec<QueuedPromptItem> = serde_json::from_value(list_1["items"].clone()).unwrap();
    let prompts_1: Vec<&str> = items_1.iter().map(|i| i.prompt_text.as_str()).collect();
    assert_eq!(
        prompts_1,
        vec!["STEER_PROMPT_A", "STEER_PROMPT_B", "STEER_PROMPT_C"]
    );

    // 验证 worktree.list 附带 queued_prompts_count == 3
    let wt_list = rpc_call_once(
        &sock_path,
        methods::WORKTREE_LIST,
        Some(json!({ "repo_id": repo_id })),
    )
    .await;
    let wt_item = wt_list["worktrees"]
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["worktree"]["id"] == json!(wt_id))
        .unwrap();
    assert_eq!(wt_item["queued_prompts_count"], json!(3));

    // 3) 置顶 C 为 [C, A, B]，移除 B 后剩余 [C, A]
    let promote_res = rpc_call_once(
        &sock_path,
        methods::SESSION_PROMOTE_QUEUED_PROMPT,
        Some(json!({ "id": id_c })),
    )
    .await;
    let promoted: QueuedPromptItem = serde_json::from_value(promote_res["item"].clone()).unwrap();
    assert_eq!(promoted.id, id_c);

    let list_2 = rpc_call_once(
        &sock_path,
        methods::SESSION_LIST_QUEUE,
        Some(json!({ "session_id": sess_id })),
    )
    .await;
    let items_2: Vec<QueuedPromptItem> = serde_json::from_value(list_2["items"].clone()).unwrap();
    let prompts_2: Vec<&str> = items_2.iter().map(|i| i.prompt_text.as_str()).collect();
    assert_eq!(
        prompts_2,
        vec!["STEER_PROMPT_C", "STEER_PROMPT_A", "STEER_PROMPT_B"]
    );

    let rm_res = rpc_call_once(
        &sock_path,
        methods::SESSION_REMOVE_QUEUED_PROMPT,
        Some(json!({ "id": id_b })),
    )
    .await;
    assert_eq!(rm_res["removed"], json!(true));

    let list_3 = rpc_call_once(
        &sock_path,
        methods::SESSION_LIST_QUEUE,
        Some(json!({ "session_id": sess_id })),
    )
    .await;
    let items_3: Vec<QueuedPromptItem> = serde_json::from_value(list_3["items"].clone()).unwrap();
    let prompts_3: Vec<&str> = items_3.iter().map(|i| i.prompt_text.as_str()).collect();
    assert_eq!(prompts_3, vec!["STEER_PROMPT_C", "STEER_PROMPT_A"]);

    // 清理触发前的历史广播，确保接下来捕获得到 Stop 后的自动派发事件
    while let Ok(Ok(Some(_))) =
        tokio::time::timeout(Duration::from_millis(20), read_frame(&mut ev_reader)).await
    {}

    // 4) 模拟隔离 Hook 触发 Stop 事件 -> 断言 Daemon 自动弹出 C 并真实写入 PTY stdin
    let hook_dir = PathBuf::from(format!("/tmp/keel-hooks-{sess_id}"));
    fs::write(
        hook_dir.join("events.jsonl"),
        "{\"event\":\"Stop\",\"payload\":\"turn done\"}\n",
    )
    .unwrap();

    // 等待 PTY 输出中收到 C，且剩余队列仅剩 [A]
    let mut saw_c_in_pty = false;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while tokio::time::Instant::now() < deadline {
        let history =
            String::from_utf8_lossy(&core.pty_manager.snapshot_history(&sess_id)).into_owned();
        if history.contains("PTY_RECV:STEER_PROMPT_C") {
            saw_c_in_pty = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(
        saw_c_in_pty,
        "Daemon 自动弹出 C 后 PTY 输出应收到 PTY_RECV:STEER_PROMPT_C"
    );

    // 确认自动派发后收到 event.queue_updated (pending_count == 1)
    let mut saw_queue_updated = false;
    let ev_deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    while tokio::time::Instant::now() < ev_deadline {
        if let Ok(Ok(Some(f))) =
            tokio::time::timeout(Duration::from_millis(120), read_frame(&mut ev_reader)).await
        {
            if f.frame_type == FrameType::RpcJson {
                let v: Value = serde_json::from_slice(&f.payload).unwrap_or(Value::Null);
                if v["method"] == "event.queue_updated"
                    && v["params"]["session_id"] == json!(sess_id)
                    && v["params"]["pending_count"] == json!(1)
                {
                    saw_queue_updated = true;
                    break;
                }
            }
        } else {
            break;
        }
    }
    assert!(
        saw_queue_updated,
        "应当收到自动弹出后的 event.queue_updated (pending_count=1) 推送事件"
    );

    let list_4 = rpc_call_once(
        &sock_path,
        methods::SESSION_LIST_QUEUE,
        Some(json!({ "session_id": sess_id, "include_history": false })),
    )
    .await;
    let items_4: Vec<QueuedPromptItem> = serde_json::from_value(list_4["items"].clone()).unwrap();
    assert_eq!(items_4.len(), 1);
    assert_eq!(items_4[0].id, id_a);
    assert_eq!(items_4[0].prompt_text, "STEER_PROMPT_A");

    let list_hist = rpc_call_once(
        &sock_path,
        methods::SESSION_LIST_QUEUE,
        Some(json!({ "session_id": sess_id, "include_history": true })),
    )
    .await;
    let hist_items: Vec<QueuedPromptItem> =
        serde_json::from_value(list_hist["items"].clone()).unwrap();
    let dispatched_c = hist_items.iter().find(|i| i.id == id_c).unwrap();
    assert_eq!(dispatched_c.status, QueuedPromptStatus::Dispatched);
    assert!(dispatched_c.dispatched_at.is_some());

    // 5) 测试 session.clear_queue 清空剩余队列并返回 cleared_count == 1
    let clear_res = rpc_call_once(
        &sock_path,
        methods::SESSION_CLEAR_QUEUE,
        Some(json!({ "session_id": sess_id })),
    )
    .await;
    assert_eq!(clear_res["cleared_count"], json!(1));

    let list_5 = rpc_call_once(
        &sock_path,
        methods::SESSION_LIST_QUEUE,
        Some(json!({ "session_id": sess_id })),
    )
    .await;
    assert_eq!(list_5["pending_count"], json!(0));
    assert!(list_5["items"].as_array().unwrap().is_empty());

    let _ = rpc_call_once(
        &sock_path,
        methods::WORKTREE_ARCHIVE,
        Some(json!({ "worktree_id": wt_id })),
    )
    .await;
    inst.shutdown().await;
}

// =========================================================================
// 测试 14：零污染 Agent 轮次快照（Checkpoint / Time-Travel）与双向回滚测试
// =========================================================================
#[tokio::test]
async fn test_14_zero_pollution_checkpoints_and_time_travel() {
    let dir = tempdir().expect("创建临时目录失败");
    let repo_dir = dir.path().join("repo");
    fs::create_dir_all(&repo_dir).unwrap();
    init_test_git_repo(&repo_dir);

    // 写入初始 app.rs 与 .gitignore（忽略 .env、node_modules/、target/）
    fs::write(repo_dir.join(".gitignore"), ".env\nnode_modules/\ntarget/\n").unwrap();
    fs::write(repo_dir.join("app.rs"), "pub fn version() -> u32 { 0 }\n").unwrap();
    let run_repo_git = |args: &[&str]| {
        let out = Command::new("git")
            .args(args)
            .current_dir(&repo_dir)
            .output()
            .expect("执行仓库 git 命令失败");
        assert!(
            out.status.success(),
            "git {:?} 失败: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };
    run_repo_git(&["add", ".gitignore", "app.rs"]);
    run_repo_git(&["commit", "-m", "add app.rs and gitignore"]);
    let initial_log = run_repo_git(&["log", "--oneline"]);

    let sock_path = dir.path().join("checkpoint.sock");
    let db_path = dir.path().join("checkpoint.db");
    let inst =
        start_daemon_instance(sock_path.clone(), &db_path, 2000).expect("启动实例失败");

    // 订阅事件流验证 event.checkpoint_created 推送
    let ev_stream = UnixStream::connect(&sock_path).await.unwrap();
    let (mut ev_reader, _ev_writer) = split(ev_stream);

    let repo_res = rpc_call_once(
        &sock_path,
        methods::REPO_ADD,
        Some(json!({ "root_path": repo_dir.to_string_lossy() })),
    )
    .await;
    let repo_id = repo_res["repo"]["id"].as_str().unwrap().to_string();

    let wt_res = rpc_call_once(
        &sock_path,
        methods::WORKTREE_CREATE,
        Some(json!({
            "repo_id": repo_id,
            "name": "wt-checkpoint",
            "agent_kind": "shell",
            "command": ["sh", "-c", "while IFS= read -r line; do echo \"PTY:$line\"; done"],
            "prompt": "BOOT_WORKING",
        })),
    )
    .await;
    let wt_id = wt_res["worktree"]["id"].as_str().unwrap().to_string();
    let sess_id = wt_res["session"]["id"].as_str().unwrap().to_string();
    let wt_path = PathBuf::from(wt_res["worktree"]["worktree_path"].as_str().unwrap());

    let run_wt_git = |args: &[&str]| {
        let out = Command::new("git")
            .args(args)
            .current_dir(&wt_path)
            .output()
            .expect("执行 Worktree git 命令失败");
        assert!(
            out.status.success(),
            "wt git {:?} 失败: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };

    // 在 Worktree 中创建 .gitignore 忽略的 .env 与 node_modules 依赖，验证绝对保留且不进快照
    fs::write(wt_path.join(".env"), "API_SECRET=do_not_touch\n").unwrap();
    fs::create_dir_all(wt_path.join("node_modules/demo")).unwrap();
    fs::write(
        wt_path.join("node_modules/demo/index.js"),
        "module.exports = 'keep-me';\n",
    )
    .unwrap();

    // 1) Round 1：修改 tracked 文件 app.rs + 新建 untracked 文件 round1_note.txt，调用 checkpoint.create 生成快照 #1
    fs::write(wt_path.join("app.rs"), "pub fn version() -> u32 { 1 }\n").unwrap();
    fs::write(wt_path.join("round1_note.txt"), "round 1 verified note\n").unwrap();

    let cp1_val = rpc_call_once(
        &sock_path,
        methods::CHECKPOINT_CREATE,
        Some(json!({
            "worktree_id": wt_id,
            "label": "Round 1 完成",
        })),
    )
    .await;
    let cp1: WorktreeCheckpoint =
        serde_json::from_value(cp1_val["checkpoint"].clone()).expect("解析 cp1 失败");
    assert_eq!(cp1.seq, 1);
    assert_eq!(cp1.trigger, CheckpointTrigger::Manual);
    assert_eq!(cp1.label, "Round 1 完成");
    assert_eq!(cp1.snapshot_ref, format!("refs/keel/checkpoints/{wt_id}/1"));
    assert_eq!(cp1.files_changed, 2);

    // 验证收到 event.checkpoint_created 推送
    let mut saw_cp_event = false;
    let ev_deadline = tokio::time::Instant::now() + Duration::from_secs(2);
    while tokio::time::Instant::now() < ev_deadline {
        if let Ok(Ok(Some(f))) =
            tokio::time::timeout(Duration::from_millis(120), read_frame(&mut ev_reader)).await
        {
            if f.frame_type == FrameType::RpcJson {
                let v: Value = serde_json::from_slice(&f.payload).unwrap_or(Value::Null);
                if v["method"] == "event.checkpoint_created"
                    && v["params"]["checkpoint"]["id"] == json!(cp1.id)
                {
                    saw_cp_event = true;
                    break;
                }
            }
        } else {
            break;
        }
    }
    assert!(saw_cp_event, "创建快照后应广播 event.checkpoint_created 事件");

    // 确认快照树中包含 round1_note.txt，但绝不包含被 .gitignore 忽略的 .env 与 node_modules
    let cp1_tree_files = run_wt_git(&["ls-tree", "-r", "--name-only", &cp1.snapshot_oid]);
    assert!(cp1_tree_files.contains("app.rs"));
    assert!(cp1_tree_files.contains("round1_note.txt"));
    assert!(!cp1_tree_files.contains(".env"));
    assert!(!cp1_tree_files.contains("node_modules"));

    // 2) 零污染断言：git log 无新增提交、git stash list 为空、真实暂存区完全干净、.env 完好无损
    assert_eq!(
        run_wt_git(&["log", "--oneline"]),
        initial_log,
        "创建快照严禁向分支产生 git log 提交"
    );
    assert!(
        run_wt_git(&["stash", "list"]).is_empty(),
        "创建快照严禁向 git stash list 写入任何条目"
    );
    assert!(
        run_wt_git(&["diff", "--cached", "--name-only"]).is_empty(),
        "创建快照严禁污染用户真实 .git/index 暂存区"
    );
    assert_eq!(
        fs::read_to_string(wt_path.join(".env")).unwrap(),
        "API_SECRET=do_not_touch\n"
    );

    // 验证快照 relative base diff (compare_to_working_tree: false)
    let cp1_base_diff_val = rpc_call_once(
        &sock_path,
        methods::CHECKPOINT_DIFF,
        Some(json!({ "checkpoint_id": cp1.id, "compare_to_working_tree": false })),
    )
    .await;
    let cp1_base_diff: GitDiffResponse = serde_json::from_value(cp1_base_diff_val).unwrap();
    assert!(cp1_base_diff.files.iter().any(|f| f.path == "app.rs"));
    assert!(cp1_base_diff.files.iter().any(|f| f.path == "round1_note.txt"));

    // 3) Round 2：把 app.rs 改崩并新建 untracked 文件 broken_round2.txt 与嵌套目录文件，验证 checkpoint.diff(vs_working)
    fs::write(
        wt_path.join("app.rs"),
        "pub fn version() -> u32 { panic!(\"round 2 broken\") }\n",
    )
    .unwrap();
    fs::write(wt_path.join("broken_round2.txt"), "broken artifact\n").unwrap();
    fs::create_dir_all(wt_path.join("nested/broken_dir")).unwrap();
    fs::write(wt_path.join("nested/broken_dir/tmp.txt"), "nested broken\n").unwrap();

    let vs_working_val = rpc_call_once(
        &sock_path,
        methods::CHECKPOINT_DIFF,
        Some(json!({
            "checkpoint_id": cp1.id,
            "compare_to_working_tree": true,
        })),
    )
    .await;
    let vs_working: GitDiffResponse = serde_json::from_value(vs_working_val).unwrap();
    let app_diff = vs_working
        .files
        .iter()
        .find(|f| f.path == "app.rs")
        .expect("vs_working Diff 应包含 app.rs");
    assert_eq!(app_diff.status, "modified");
    assert!(vs_working
        .files
        .iter()
        .any(|f| f.path == "broken_round2.txt" && f.status == "added"));
    assert!(vs_working
        .files
        .iter()
        .any(|f| f.path == "nested/broken_dir/tmp.txt" && f.status == "added"));
    assert!(
        !vs_working.files.iter().any(|f| f.path == "round1_note.txt"),
        "未改动的 round1_note.txt 不应出现在 Round 1 vs 当前工作区差异中"
    );

    // 4) 调用 checkpoint.restore(#1)：断言自动生成 BeforeRestore 备份快照 #2，Round 1 精准还原且忽略文件完好
    let restore1_val = rpc_call_once(
        &sock_path,
        methods::CHECKPOINT_RESTORE,
        Some(json!({ "checkpoint_id": cp1.id })),
    )
    .await;
    let restore1: CheckpointRestoreResult = serde_json::from_value(restore1_val).unwrap();
    assert_eq!(restore1.restored_checkpoint.id, cp1.id);
    assert!(restore1.restored_files >= 1);
    assert_eq!(restore1.removed_files, 2);

    let cp2_backup = restore1
        .backup_checkpoint
        .expect("回滚前必须自动生成 BeforeRestore 安全备份快照");
    assert_eq!(cp2_backup.seq, 2);
    assert_eq!(cp2_backup.trigger, CheckpointTrigger::BeforeRestore);

    assert_eq!(
        fs::read_to_string(wt_path.join("app.rs")).unwrap(),
        "pub fn version() -> u32 { 1 }\n",
        "app.rs 必须精确还原为 Round 1 内容"
    );
    assert_eq!(
        fs::read_to_string(wt_path.join("round1_note.txt")).unwrap(),
        "round 1 verified note\n",
        "round1_note.txt 必须完整保留"
    );
    assert!(
        !wt_path.join("broken_round2.txt").exists(),
        "Round 2 新增的 broken_round2.txt 必须被干净清除"
    );
    assert!(
        !wt_path.join("nested").exists(),
        "删除多余文件后变空的目录 nested 应被干净回收"
    );
    assert_eq!(
        fs::read_to_string(wt_path.join(".env")).unwrap(),
        "API_SECRET=do_not_touch\n",
        ".gitignore 忽略的 .env 必须完好无损"
    );
    assert_eq!(
        fs::read_to_string(wt_path.join("node_modules/demo/index.js")).unwrap(),
        "module.exports = 'keep-me';\n",
        ".gitignore 忽略的 node_modules 必须完好无损"
    );
    assert_eq!(run_wt_git(&["log", "--oneline"]), initial_log);
    assert!(run_wt_git(&["stash", "list"]).is_empty());
    assert!(run_wt_git(&["diff", "--cached", "--name-only"]).is_empty());

    // 5) 双向时光机验证：从备份快照 #2 回滚回 Round 2 状态
    let restore2_val = rpc_call_once(
        &sock_path,
        methods::CHECKPOINT_RESTORE,
        Some(json!({ "checkpoint_id": cp2_backup.id })),
    )
    .await;
    let restore2: CheckpointRestoreResult = serde_json::from_value(restore2_val).unwrap();
    let cp3_backup = restore2.backup_checkpoint.expect("二次回滚也应自动生成备份快照 #3");
    assert_eq!(cp3_backup.seq, 3);
    assert_eq!(cp3_backup.trigger, CheckpointTrigger::BeforeRestore);
    assert_eq!(
        fs::read_to_string(wt_path.join("app.rs")).unwrap(),
        "pub fn version() -> u32 { panic!(\"round 2 broken\") }\n"
    );
    assert_eq!(
        fs::read_to_string(wt_path.join("broken_round2.txt")).unwrap(),
        "broken artifact\n"
    );
    assert_eq!(
        fs::read_to_string(wt_path.join("nested/broken_dir/tmp.txt")).unwrap(),
        "nested broken\n"
    );

    // 验证 checkpoint.list 按 seq DESC 倒序返回 [#3, #2, #1]
    let list_val = rpc_call_once(
        &sock_path,
        methods::CHECKPOINT_LIST,
        Some(json!({ "worktree_id": wt_id })),
    )
    .await;
    let listed: Vec<WorktreeCheckpoint> =
        serde_json::from_value(list_val["checkpoints"].clone()).unwrap();
    let seqs: Vec<u32> = listed.iter().map(|c| c.seq).collect();
    assert_eq!(seqs, vec![3, 2, 1]);

    // 测试自动触发点：派发红笔批注前自动生成 BeforeDispatch 快照 #4，同步基准前自动生成 BeforeSync 快照 #5
    let ann_val = rpc_call_once(
        &sock_path,
        methods::REVIEW_ADD_ANNOTATION,
        Some(json!({
            "worktree_id": wt_id,
            "commit_hash": cp1.head_commit,
            "file_path": "app.rs",
            "side": "new",
            "line_start": 1,
            "line_end": 1,
            "code_snippet": "pub fn version() -> u32 { panic!(\"round 2 broken\") }",
            "comment_body": "修复 panic 并返回版本号 2",
        })),
    )
    .await;
    let ann_id = ann_val["annotation"]["id"].as_str().unwrap().to_string();
    let _ = rpc_call_once(
        &sock_path,
        methods::REVIEW_DISPATCH_TO_AGENT,
        Some(json!({
            "worktree_id": wt_id,
            "commit_hash": cp1.head_commit,
            "annotation_ids": [ann_id],
        })),
    )
    .await;
    let _ = rpc_call_once(
        &sock_path,
        methods::WORKTREE_SYNC_BASE,
        Some(json!({ "worktree_id": wt_id, "strategy": SyncStrategy::Rebase })),
    )
    .await;

    let list_auto_val = rpc_call_once(
        &sock_path,
        methods::CHECKPOINT_LIST,
        Some(json!({ "worktree_id": wt_id })),
    )
    .await;
    let listed_auto: Vec<WorktreeCheckpoint> =
        serde_json::from_value(list_auto_val["checkpoints"].clone()).unwrap();
    assert!(
        listed_auto
            .iter()
            .any(|c| c.trigger == CheckpointTrigger::BeforeDispatch),
        "review.dispatch_to_agent 应自动生成 BeforeDispatch 快照"
    );
    assert!(
        listed_auto
            .iter()
            .any(|c| c.trigger == CheckpointTrigger::BeforeSync),
        "worktree.sync_base 应自动生成 BeforeSync 快照"
    );

    // 验证 Steering Queue 自动派发前自动生成 BeforeQueueDispatch 快照
    let _ = rpc_call_once(
        &sock_path,
        methods::SESSION_QUEUE_PROMPT,
        Some(json!({
            "session_id": sess_id,
            "prompt_text": "AUTO_CP_QUEUED_TASK",
            "dispatch_if_idle": false,
        })),
    )
    .await;
    let hook_dir = PathBuf::from(format!("/tmp/keel-hooks-{sess_id}"));
    fs::write(
        hook_dir.join("events.jsonl"),
        "{\"event\":\"Stop\",\"payload\":\"turn done\"}\n",
    )
    .unwrap();
    let mut saw_before_queue_cp = false;
    let q_deadline = tokio::time::Instant::now() + Duration::from_secs(4);
    while tokio::time::Instant::now() < q_deadline {
        let q_list_val = rpc_call_once(
            &sock_path,
            methods::CHECKPOINT_LIST,
            Some(json!({ "worktree_id": wt_id })),
        )
        .await;
        let cps: Vec<WorktreeCheckpoint> =
            serde_json::from_value(q_list_val["checkpoints"].clone()).unwrap();
        if cps
            .iter()
            .any(|c| c.trigger == CheckpointTrigger::BeforeQueueDispatch)
        {
            saw_before_queue_cp = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(80)).await;
    }
    assert!(
        saw_before_queue_cp,
        "Steering Queue 自动派发指令前应自动生成 BeforeQueueDispatch 快照"
    );

    // 测试删除单条快照记录及其隐藏引用
    let del_val = rpc_call_once(
        &sock_path,
        methods::CHECKPOINT_DELETE,
        Some(json!({ "checkpoint_id": cp3_backup.id })),
    )
    .await;
    assert_eq!(del_val["deleted"], json!(true));
    let remaining_refs = run_repo_git(&["for-each-ref", &format!("refs/keel/checkpoints/{wt_id}")]);
    assert!(!remaining_refs.contains(&format!("refs/keel/checkpoints/{wt_id}/3")));
    assert!(remaining_refs.contains(&format!("refs/keel/checkpoints/{wt_id}/1")));

    // 6) 归档 Worktree 后验证 refs/keel/checkpoints/<wt_id> 全部清除无残留
    let arch_val = rpc_call_once(
        &sock_path,
        methods::WORKTREE_ARCHIVE,
        Some(json!({ "worktree_id": wt_id })),
    )
    .await;
    assert_eq!(arch_val["archived"], json!(true));

    let refs_after_archive =
        run_repo_git(&["for-each-ref", &format!("refs/keel/checkpoints/{wt_id}")]);
    assert!(
        refs_after_archive.is_empty(),
        "归档 Worktree 后 refs/keel/checkpoints/{wt_id} 必须全部清除无残留，实际: {refs_after_archive}"
    );

    inst.shutdown().await;
}

// =========================================================================
// 测试 15：真实 Token / USD 成本实时解析器、SQLite 持久化与赛马账单联动测试
// =========================================================================
#[tokio::test]
async fn test_15_real_token_cost_parser_and_race_ledger() {
    let dir = tempdir().expect("创建临时目录失败");
    let repo_dir = dir.path().join("repo");
    fs::create_dir_all(&repo_dir).unwrap();
    init_test_git_repo(&repo_dir);

    let sock_path = dir.path().join("cost-ledger.sock");
    let db_path = dir.path().join("cost-ledger.db");
    let inst =
        start_daemon_instance(sock_path.clone(), &db_path, 2000).expect("启动实例失败");

    // 订阅事件流捕获 event.cost_updated 实时推送
    let ev_stream = UnixStream::connect(&sock_path).await.unwrap();
    let (mut ev_reader, _ev_writer) = split(ev_stream);

    let repo_res = rpc_call_once(
        &sock_path,
        methods::REPO_ADD,
        Some(json!({ "root_path": repo_dir.to_string_lossy() })),
    )
    .await;
    let repo_id = repo_res["repo"]["id"].as_str().unwrap().to_string();

    // 准备外部脚本以避免 PTY 回显命令文本提前触发关键字匹配
    let emit_script = dir.path().join("emit_cost_output.sh");
    fs::write(
        &emit_script,
        r#"#!/usr/bin/env sh
case "$(pwd)" in
  *-1-shell)
    printf '\033[32minput: 12.4k\033[0m, \033[33moutput: 3.2k\033[0m, cache read: 8.1k, \033[1mTotal cost: $0.185\033[0m\n'
    ;;
  *)
    printf '\033[36mtokens used: 24,000\033[0m\n'
    ;;
esac
sleep 0.2
"#,
    )
    .unwrap();
    fs::set_permissions(&emit_script, fs::Permissions::from_mode(0o755)).unwrap();

    // 创建双参赛者赛马：参赛者 1 输出带 ANSI 的 Claude Code 统计行，参赛者 2 输出 Codex 统计行
    let race_res = rpc_call_once(
        &sock_path,
        methods::COMPARE_CREATE_RACE,
        Some(json!({
            "repo_id": repo_id,
            "prompt_text": format!("sh {}", emit_script.to_string_lossy()),
            "agents": [AgentKind::Shell, AgentKind::Shell],
        })),
    )
    .await;
    let race: RaceGroup =
        serde_json::from_value(race_res["race"].clone()).expect("解析 RaceGroup 失败");
    assert_eq!(race.entries.len(), 2);
    let wt1_id = race.entries[0].worktree_id.clone();
    let wt2_id = race.entries[1].worktree_id.clone();
    let sess1_id = race.entries[0].session_id.clone();
    let sess2_id = race.entries[1].session_id.clone();

    // 等待两路会话都推送出 event.cost_updated 且包含最终成本
    let mut cost_events: std::collections::HashMap<String, SessionCostUsage> =
        std::collections::HashMap::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(6);
    while tokio::time::Instant::now() < deadline {
        let s1_ready = cost_events
            .get(&sess1_id)
            .is_some_and(|u| u.input_tokens == 12_400 && (u.estimated_cost_usd - 0.185).abs() < 1e-6);
        let s2_ready = cost_events
            .get(&sess2_id)
            .is_some_and(|u| u.input_tokens + u.output_tokens == 24_000 && u.estimated_cost_usd > 0.0);
        if s1_ready && s2_ready {
            break;
        }
        if let Ok(Ok(Some(f))) =
            tokio::time::timeout(Duration::from_millis(150), read_frame(&mut ev_reader)).await
        {
            if f.frame_type == FrameType::RpcJson {
                let v: Value = serde_json::from_slice(&f.payload).unwrap_or(Value::Null);
                if v["method"] == "event.cost_updated" {
                    if let Ok(usage) = serde_json::from_value::<SessionCostUsage>(v["params"].clone()) {
                        cost_events.insert(usage.session_id.clone(), usage);
                    }
                }
            }
        }
    }

    assert!(
        cost_events.contains_key(&sess1_id),
        "应当收到会话 1 的 event.cost_updated 实时推送"
    );
    assert!(
        cost_events.contains_key(&sess2_id),
        "应当收到会话 2 的 event.cost_updated 实时推送"
    );

    // 2) 断言 cost.summary 准确汇总两路 Token 与总 USD 成本
    let summary_val = rpc_call_once(&sock_path, methods::COST_SUMMARY, None).await;
    let summary: CostSummary =
        serde_json::from_value(summary_val).expect("解析 CostSummary 失败");
    assert_eq!(summary.sessions.len(), 2);
    assert_eq!(summary.total_cache_read_tokens, 8_100);
    assert_eq!(
        summary.total_input_tokens + summary.total_output_tokens,
        12_400 + 3_200 + 24_000,
        "cost.summary 应精确汇总两路输入与输出 Token"
    );
    let s2_cost = cost_events[&sess2_id].estimated_cost_usd;
    assert!(s2_cost > 0.0);
    assert!(
        (summary.total_cost_usd - (0.185 + s2_cost)).abs() < 1e-5,
        "总 USD 成本应为两路之和，实际: {}",
        summary.total_cost_usd
    );

    // 3) 断言 worktree.list 每项都携带对应 cost
    let wt_list = rpc_call_once(
        &sock_path,
        methods::WORKTREE_LIST,
        Some(json!({ "repo_id": repo_id })),
    )
    .await;
    let wt_items = wt_list["worktrees"].as_array().unwrap();
    let item1 = wt_items
        .iter()
        .find(|i| i["worktree"]["id"] == json!(wt1_id))
        .unwrap();
    let item2 = wt_items
        .iter()
        .find(|i| i["worktree"]["id"] == json!(wt2_id))
        .unwrap();

    let cost1: SessionCostUsage = serde_json::from_value(item1["cost"].clone())
        .expect("worktree.list 第一项应携带 cost");
    let cost2: SessionCostUsage = serde_json::from_value(item2["cost"].clone())
        .expect("worktree.list 第二项应携带 cost");
    assert_eq!(cost1.input_tokens, 12_400);
    assert_eq!(cost1.output_tokens, 3_200);
    assert_eq!(cost1.cache_read_tokens, 8_100);
    assert!((cost1.estimated_cost_usd - 0.185).abs() < 1e-6);
    assert_eq!(cost2.input_tokens + cost2.output_tokens, 24_000);
    assert!(cost2.estimated_cost_usd > 0.0);

    // 4) 断言 compare.status 里的 RaceEntry 自动融合真实解析出的 Token 与 USD 成本
    let status_val = rpc_call_once(
        &sock_path,
        methods::COMPARE_STATUS,
        Some(json!({ "race_id": race.id })),
    )
    .await;
    let races: Vec<RaceGroup> =
        serde_json::from_value(status_val["races"].clone()).expect("解析 compare.status 失败");
    assert_eq!(races.len(), 1);
    let e1 = races[0]
        .entries
        .iter()
        .find(|e| e.worktree_id == wt1_id)
        .unwrap();
    let e2 = races[0]
        .entries
        .iter()
        .find(|e| e.worktree_id == wt2_id)
        .unwrap();

    assert_eq!(e1.input_tokens, 12_400);
    assert_eq!(e1.output_tokens, 3_200);
    assert_eq!(e1.cache_read_tokens, 8_100);
    assert!((e1.estimated_cost_usd.unwrap() - 0.185).abs() < 1e-6);

    assert_eq!(e2.input_tokens + e2.output_tokens, 24_000);
    assert!(e2.input_tokens > 0 && e2.output_tokens > 0);
    assert!(e2.estimated_cost_usd.unwrap() > 0.0);

    for wid in [wt1_id, wt2_id] {
        let _ = rpc_call_once(
            &sock_path,
            methods::WORKTREE_ARCHIVE,
            Some(json!({ "worktree_id": wid })),
        )
        .await;
    }
    inst.shutdown().await;
}

// =========================================================================
// 测试 16：Chrome Design Mode 按需网关配对、零仓库污染截图、PTY 注入与回零验证
// =========================================================================
#[tokio::test]
async fn test_16_design_mode_gateway_pairing_and_dispatch() {
    let dir = tempdir().expect("创建临时目录失败");
    let repo_dir = dir.path().join("repo");
    fs::create_dir_all(&repo_dir).unwrap();
    init_test_git_repo(&repo_dir);

    let sock_path = dir.path().join("design-mode.sock");
    let db_path = dir.path().join("design-mode.db");
    let inst =
        start_daemon_instance(sock_path.clone(), &db_path, 2000).expect("启动实例失败");

    // 1) 默认启动 extension.status 为 disabled，且监听 TCP 端口数为 0
    let st0 = rpc_call_once(&sock_path, methods::EXTENSION_STATUS, None).await;
    assert_eq!(st0["enabled"], json!(false));
    assert_eq!(st0["listen_addr"], Value::Null);
    assert_eq!(st0["pairing_token_active"], json!(false));

    let info0 = rpc_call_once(&sock_path, methods::DAEMON_INFO, None).await;
    assert_eq!(info0["listening_tcp_ports"], json!(0));

    // 注册仓库并创建带 PTY 输入捕获的 Worktree 会话
    let repo_res = rpc_call_once(
        &sock_path,
        methods::REPO_ADD,
        Some(json!({ "root_path": repo_dir.to_string_lossy() })),
    )
    .await;
    let repo_id = repo_res["repo"]["id"].as_str().unwrap().to_string();

    let captured_path = dir.path().join("design_prompt_captured.txt");
    let wt_res = rpc_call_once(
        &sock_path,
        methods::WORKTREE_CREATE,
        Some(json!({
            "repo_id": repo_id,
            "name": "wt-design-mode",
            "agent_kind": "shell",
            "command": ["sh", "-c", format!("cat >> {}; sleep 3", captured_path.to_string_lossy())],
        })),
    )
    .await;
    let wt_id = wt_res["worktree"]["id"].as_str().unwrap().to_string();
    let sess_id = wt_res["session"]["id"].as_str().unwrap().to_string();

    // 订阅 UDS 广播事件流以验证 event.design_context_received 推送
    let ev_stream = UnixStream::connect(&sock_path).await.unwrap();
    let (mut ev_reader, _ev_writer) = split(ev_stream);

    // 2) 开启按需网关并校验 listen_addr 与 64 位 hex 随机配对 Token
    let toggle_on = rpc_call_once(
        &sock_path,
        methods::EXTENSION_TOGGLE,
        Some(json!({ "enabled": true })),
    )
    .await;
    assert_eq!(toggle_on["enabled"], json!(true));
    let listen_addr = toggle_on["listen_addr"].as_str().unwrap().to_string();
    let pairing_token = toggle_on["pairing_token"].as_str().unwrap().to_string();
    assert!(listen_addr.starts_with("127.0.0.1:"));
    assert_eq!(pairing_token.len(), 64);
    assert!(pairing_token.chars().all(|c| c.is_ascii_hexdigit()));

    let info_on = rpc_call_once(&sock_path, methods::DAEMON_INFO, None).await;
    assert_eq!(info_on["listening_tcp_ports"], json!(1));

    // 3) 模拟真实 Chrome 扩展握手校验：非法 Origin 必被拒绝
    let mut evil_req = format!("ws://{listen_addr}/?token={pairing_token}")
        .into_client_request()
        .unwrap();
    evil_req
        .headers_mut()
        .insert("Origin", "https://evil.attacker.example".parse().unwrap());
    assert!(
        tokio_tungstenite::connect_async(evil_req).await.is_err(),
        "非法 Origin 必须被 ExtensionGateway 拒绝"
    );

    // 合法 chrome-extension:// Origin + ?token= 成功连接
    let mut ok_req = format!("ws://{listen_addr}/?token={pairing_token}")
        .into_client_request()
        .unwrap();
    ok_req
        .headers_mut()
        .insert("Origin", "chrome-extension://keeltestext123".parse().unwrap());
    let (mut ws, _) = tokio_tungstenite::connect_async(ok_req)
        .await
        .expect("合法 chrome-extension Origin 握手失败");

    // 3a) 通过网关调用 worktree.list 验证目标 Worktree 可见
    let list_req = RpcRequest::new(
        RpcId::Number(101),
        methods::WORKTREE_LIST,
        Some(json!({ "include_archived": false })),
    );
    ws.send(Message::Text(serde_json::to_string(&list_req).unwrap().into()))
        .await
        .unwrap();
    let list_msg = tokio::time::timeout(Duration::from_secs(2), ws.next())
        .await
        .expect("等待 WS worktree.list 响应超时")
        .unwrap()
        .unwrap();
    let list_resp: RpcResponse = serde_json::from_str(&list_msg.into_text().unwrap()).unwrap();
    assert_eq!(list_resp.id, Some(RpcId::Number(101)));
    assert!(list_resp.error.is_none());
    let ws_worktrees = list_resp.result.unwrap()["worktrees"]
        .as_array()
        .unwrap()
        .clone();
    assert!(
        ws_worktrees.iter().any(|w| w["worktree"]["id"] == json!(wt_id)),
        "通过 ExtensionGateway 查询 worktree.list 应当包含 {wt_id}"
    );

    // 3b) 通过网关调用 design.send_context（携带 1x1 合法 PNG base64、选择器、样式与中文意见）
    let valid_1x1_png_data_url = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";
    let user_note = "请把提交按钮改成祖母绿圆角并增加加载中禁用态";
    let design_req = RpcRequest::new(
        RpcId::Number(102),
        methods::DESIGN_SEND_CONTEXT,
        Some(json!({
            "worktree_id": wt_id,
            "page_url": "http://127.0.0.1:14010/checkout",
            "selector": "#submit-btn",
            "tag_name": "button",
            "text_preview": "确认支付",
            "rect": { "x": 420.0, "y": 512.5, "width": 160.0, "height": 44.0 },
            "computed_styles": {
                "background-color": "rgb(39, 39, 42)",
                "border-radius": "6px",
                "display": "inline-flex"
            },
            "html_snippet": "<button id=\"submit-btn\" class=\"btn\">确认支付</button>",
            "screenshot_data_url": valid_1x1_png_data_url,
            "user_note": user_note
        })),
    );
    ws.send(Message::Text(serde_json::to_string(&design_req).unwrap().into()))
        .await
        .unwrap();

    let design_msg = tokio::time::timeout(Duration::from_secs(5), ws.next())
        .await
        .expect("等待 WS design.send_context 响应超时")
        .unwrap()
        .unwrap();
    let design_resp: RpcResponse =
        serde_json::from_str(&design_msg.into_text().unwrap()).unwrap();
    assert_eq!(design_resp.id, Some(RpcId::Number(102)));
    assert!(
        design_resp.error.is_none(),
        "design.send_context 不应失败: {:?}",
        design_resp.error
    );

    let dispatch_res: DesignDispatchResult =
        serde_json::from_value(design_resp.result.unwrap()).expect("解析 DesignDispatchResult 失败");
    assert_eq!(dispatch_res.worktree_id, wt_id);
    assert_eq!(dispatch_res.session_id, sess_id);
    assert_eq!(dispatch_res.selector, "#submit-btn");

    // 验证截图保存在 /tmp/keel-design-... 且具备 PNG 魔数
    let shot_path_str = dispatch_res
        .screenshot_path
        .as_ref()
        .expect("携带 screenshot_data_url 时应当返回 screenshot_path");
    assert!(
        shot_path_str.starts_with("/tmp/keel-design-"),
        "截图必须隔离在 /tmp/keel-design-...，实际: {shot_path_str}"
    );
    let shot_path = PathBuf::from(shot_path_str);
    assert!(shot_path.exists(), "临时截图文件必须真实存在");
    let shot_bytes = fs::read(&shot_path).unwrap();
    assert_eq!(&shot_bytes[..8], b"\x89PNG\r\n\x1a\n");

    // 验证目标 Git 工作区保持 0 脏文件（零仓库污染）
    let git_st = rpc_call_once(
        &sock_path,
        methods::GIT_STATUS,
        Some(json!({ "worktree_id": wt_id })),
    )
    .await;
    assert!(
        git_st["files"].as_array().unwrap().is_empty(),
        "Design Mode 截图绝不能写入 Git 工作区污染 git.status，实际: {:?}",
        git_st["files"]
    );

    // 验证自动创建了改动前快照
    let cps_val = rpc_call_once(
        &sock_path,
        methods::CHECKPOINT_LIST,
        Some(json!({ "worktree_id": wt_id })),
    )
    .await;
    let cps: Vec<WorktreeCheckpoint> =
        serde_json::from_value(cps_val["checkpoints"].clone()).unwrap();
    assert!(
        cps.iter()
            .any(|c| c.trigger == CheckpointTrigger::BeforeDispatch && c.label.contains("Design Mode")),
        "design.send_context 应当静默创建 BeforeDispatch 快照"
    );

    // 验证目标 Agent PTY 真实收到了结构化 Design Mode 修改指令
    let mut captured_text = String::new();
    let pty_deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    while tokio::time::Instant::now() < pty_deadline {
        if let Ok(txt) = fs::read_to_string(&captured_path) {
            captured_text = txt;
            if captured_text.contains(user_note) && captured_text.contains(shot_path_str) {
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(60)).await;
    }
    assert!(
        captured_text.contains("Keel Chrome Design Mode"),
        "PTY stdin 应收到结构化 Design Mode 提示词，实际: {captured_text}"
    );
    assert!(captured_text.contains("http://127.0.0.1:14010/checkout"));
    assert!(captured_text.contains("#submit-btn"));
    assert!(captured_text.contains(shot_path_str));
    assert!(captured_text.contains(user_note));

    // 验证 UDS 订阅客户端收到 event.design_context_received 实时推送
    let mut saw_design_event = false;
    let ev_deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    while tokio::time::Instant::now() < ev_deadline {
        if let Ok(Ok(Some(f))) =
            tokio::time::timeout(Duration::from_millis(150), read_frame(&mut ev_reader)).await
        {
            if f.frame_type == FrameType::RpcJson {
                let v: Value = serde_json::from_slice(&f.payload).unwrap_or(Value::Null);
                if v["method"] == "event.design_context_received"
                    && v["params"]["worktree_id"] == json!(wt_id)
                    && v["params"]["selector"] == json!("#submit-btn")
                {
                    saw_design_event = true;
                    break;
                }
            }
        }
    }
    assert!(
        saw_design_event,
        "UDS 订阅客户端必须收到 event.design_context_received 推送"
    );

    let _ = ws.close(None).await;

    // 4) 关闭网关后立即恢复 0 监听端口状态并拒绝原端口 TCP 连接
    let toggle_off = rpc_call_once(
        &sock_path,
        methods::EXTENSION_TOGGLE,
        Some(json!({ "enabled": false })),
    )
    .await;
    assert_eq!(toggle_off["enabled"], json!(false));
    assert_eq!(toggle_off["listen_addr"], Value::Null);

    let st_off = rpc_call_once(&sock_path, methods::EXTENSION_STATUS, None).await;
    assert_eq!(st_off["enabled"], json!(false));

    let info_off = rpc_call_once(&sock_path, methods::DAEMON_INFO, None).await;
    assert_eq!(info_off["listening_tcp_ports"], json!(0));
    // 关闭网关后原端口应当已释放且不再接受旧 Token 握手（防并发测试瞬时复用同临时端口误报）
    let mut still_reachable_by_old_token = true;
    for _ in 0..10 {
        if tokio::net::TcpStream::connect(&listen_addr).await.is_err() {
            still_reachable_by_old_token = false;
            break;
        }
        let mut retry_req = format!("ws://{listen_addr}/?token={pairing_token}")
            .into_client_request()
            .unwrap();
        retry_req
            .headers_mut()
            .insert("Origin", "chrome-extension://keeltestext123".parse().unwrap());
        if tokio_tungstenite::connect_async(retry_req).await.is_err() {
            still_reachable_by_old_token = false;
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(
        !still_reachable_by_old_token,
        "关闭网关后端口 {listen_addr} 必须已释放或拒绝旧 Token 握手"
    );

    // 清理临时截图目录与 Worktree
    if let Some(parent) = shot_path.parent() {
        let _ = fs::remove_dir_all(parent);
    }
    let _ = rpc_call_once(
        &sock_path,
        methods::WORKTREE_ARCHIVE,
        Some(json!({ "worktree_id": wt_id })),
    )
    .await;
    inst.shutdown().await;
}

// =========================================================================
// 测试 17：Personal Bot 持久身份/记忆、双轨配置与离线多工具编排集成测试
// =========================================================================
#[tokio::test]
async fn test_17_personal_bot_memory_and_tool_orchestration() {
    let claude_dir = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp"))
        .join(".claude");
    let claude_existed_before = claude_dir.exists();
    let claude_mtime_before = fs::metadata(&claude_dir).ok().and_then(|m| m.modified().ok());

    let dir = tempdir().expect("创建临时目录失败");
    let repo_dir = dir.path().join("repo");
    fs::create_dir_all(&repo_dir).unwrap();
    init_test_git_repo(&repo_dir);

    let bot_dir = dir.path().join("isolated-bot");
    let sock_path = dir.path().join("bot.sock");
    let db_path = dir.path().join("bot.db");
    let inst = start_daemon_instance_with_bot_dir(
        sock_path.clone(),
        &db_path,
        2000,
        Some(bot_dir.clone()),
    )
    .expect("启动带隔离 bot_dir 的守护进程失败");

    // 1) 首次调用 bot.get_memory 自动生成 SOUL.md 与 MEMORY.md（延迟初始化）
    assert!(!bot_dir.join("SOUL.md").exists());
    let mem_val = rpc_call_once(&sock_path, methods::BOT_GET_MEMORY, None).await;
    let mem_docs: BotMemoryDocs =
        serde_json::from_value(mem_val).expect("解析 BotMemoryDocs 失败");
    assert_eq!(mem_docs.bot_dir, bot_dir.to_string_lossy());
    assert!(bot_dir.join("SOUL.md").exists());
    assert!(bot_dir.join("MEMORY.md").exists());
    assert!(mem_docs.soul_md.contains("Keel Personal Bot"));
    assert!(mem_docs.soul_md.contains("安全红线"));
    assert!(mem_docs.memory_md.contains("长期记忆"));

    // 调用 bot.update_memory 更新 SOUL.md 后持久化生效
    let custom_soul = format!(
        "{}\n## 团队附加约定\n- 所有核心控制面模块必须严格使用 UTF-8 中文注释\n",
        mem_docs.soul_md
    );
    let updated_mem_val = rpc_call_once(
        &sock_path,
        methods::BOT_UPDATE_MEMORY,
        Some(json!({ "soul_md": custom_soul })),
    )
    .await;
    let updated_mem: BotMemoryDocs = serde_json::from_value(updated_mem_val).unwrap();
    assert!(updated_mem.soul_md.contains("团队附加约定"));
    let soul_on_disk = fs::read_to_string(bot_dir.join("SOUL.md")).unwrap();
    assert!(soul_on_disk.contains("团队附加约定"));

    // 2) 验证多厂商配置持久化往返（Anthropic / Gemini / Ollama / LocalCli / Deterministic）
    let configs_to_verify = [
        BotBrainConfig {
            provider: BotBrainProviderKind::Anthropic,
            cli_agent: None,
            api_base_url: Some("https://api.anthropic.com".to_string()),
            api_key_env: Some("ANTHROPIC_API_KEY".to_string()),
            model: Some("claude-sonnet-4-20250514".to_string()),
            max_tool_steps: 6,
        },
        BotBrainConfig {
            provider: BotBrainProviderKind::Gemini,
            cli_agent: None,
            api_base_url: Some("https://generativelanguage.googleapis.com".to_string()),
            api_key_env: Some("GEMINI_API_KEY".to_string()),
            model: Some("gemini-2.5-flash".to_string()),
            max_tool_steps: 6,
        },
        BotBrainConfig {
            provider: BotBrainProviderKind::Ollama,
            cli_agent: None,
            api_base_url: Some("http://127.0.0.1:11434".to_string()),
            api_key_env: None,
            model: Some("qwen2.5-coder".to_string()),
            max_tool_steps: 4,
        },
        BotBrainConfig {
            provider: BotBrainProviderKind::LocalCli,
            cli_agent: Some(AgentKind::Claude),
            api_base_url: None,
            api_key_env: None,
            model: None,
            max_tool_steps: 6,
        },
        BotBrainConfig {
            provider: BotBrainProviderKind::Deterministic,
            cli_agent: Some(AgentKind::Claude),
            api_base_url: None,
            api_key_env: None,
            model: None,
            max_tool_steps: 6,
        },
    ];
    for cfg in &configs_to_verify {
        let set_val = rpc_call_once(
            &sock_path,
            methods::BOT_SET_CONFIG,
            Some(serde_json::to_value(cfg).unwrap()),
        )
        .await;
        let saved: BotBrainConfig = serde_json::from_value(set_val).unwrap();
        assert_eq!(&saved, cfg);

        let get_val = rpc_call_once(&sock_path, methods::BOT_GET_CONFIG, None).await;
        let loaded: BotBrainConfig = serde_json::from_value(get_val).unwrap();
        assert_eq!(&loaded, cfg);
    }

    // 准备真实仓库与两个触碰同一文件的 Worktree，让冲突雷达与内存费用报告有真实数据
    let repo_res = rpc_call_once(
        &sock_path,
        methods::REPO_ADD,
        Some(json!({ "root_path": repo_dir.to_string_lossy() })),
    )
    .await;
    let repo_id = repo_res["repo"]["id"].as_str().unwrap().to_string();

    let wt1 = rpc_call_once(
        &sock_path,
        methods::WORKTREE_CREATE,
        Some(json!({
            "repo_id": repo_id,
            "name": "bot-wt-1",
            "agent_kind": "shell",
            "command": ["sh", "-c", "sleep 5"],
        })),
    )
    .await;
    let wt1_id = wt1["worktree"]["id"].as_str().unwrap().to_string();
    let wt1_path = PathBuf::from(wt1["worktree"]["worktree_path"].as_str().unwrap());

    let wt2 = rpc_call_once(
        &sock_path,
        methods::WORKTREE_CREATE,
        Some(json!({
            "repo_id": repo_id,
            "name": "bot-wt-2",
            "agent_kind": "shell",
            "command": ["sh", "-c", "sleep 5"],
        })),
    )
    .await;
    let wt2_id = wt2["worktree"]["id"].as_str().unwrap().to_string();
    let wt2_path = PathBuf::from(wt2["worktree"]["worktree_path"].as_str().unwrap());

    // 两个 Worktree 同时修改 README.md，触发真实跨分支冲突雷达检出
    fs::write(wt1_path.join("README.md"), "# 修改分支 1\n").unwrap();
    fs::write(wt2_path.join("README.md"), "# 修改分支 2\n").unwrap();

    // 订阅事件流捕获 event.bot_message 推送
    let ev_stream = UnixStream::connect(&sock_path).await.unwrap();
    let (mut ev_reader, _ev_writer) = split(ev_stream);

    // 3) 向 bot.chat 发送复合指令 -> 自动触发 save_memory + memory_and_cost_report + scan_conflicts
    let prompt = "记住我偏好用 Rust 写核心控制面，并帮我汇报当前仓库、内存、费用与冲突雷达状态";
    let chat_val = rpc_call_once(
        &sock_path,
        methods::BOT_CHAT,
        Some(json!({
            "message": prompt,
            "source": "cli",
        })),
    )
    .await;
    let chat_res: BotChatResult =
        serde_json::from_value(chat_val).expect("解析 BotChatResult 失败");
    assert_eq!(chat_res.provider_used, "deterministic");
    assert_eq!(chat_res.user_message.role, BotMessageRole::User);
    assert_eq!(chat_res.user_message.source, "cli");
    assert_eq!(chat_res.assistant_message.role, BotMessageRole::Assistant);

    let tool_names: Vec<&str> = chat_res
        .tool_calls
        .iter()
        .map(|tc| tc.tool_name.as_str())
        .collect();
    assert!(
        tool_names.contains(&"save_memory"),
        "应当自动调度 save_memory: {tool_names:?}"
    );
    assert!(
        tool_names.contains(&"memory_and_cost_report"),
        "应当自动调度 memory_and_cost_report: {tool_names:?}"
    );
    assert!(
        tool_names.contains(&"scan_conflicts"),
        "应当自动调度 scan_conflicts: {tool_names:?}"
    );
    assert!(
        chat_res.tool_calls.iter().all(|tc| tc.success),
        "全部控制面工具均应执行成功: {:?}",
        chat_res.tool_calls
    );
    assert!(
        chat_res.assistant_message.content.contains("README.md"),
        "助手回复应当包含真实冲突雷达检测出的 README.md，实际: {}",
        chat_res.assistant_message.content
    );

    // 验证 MEMORY.md 已真实持久化写入偏好记忆
    let memory_on_disk = fs::read_to_string(bot_dir.join("MEMORY.md")).unwrap();
    assert!(
        memory_on_disk.contains("偏好用 Rust 写核心控制面"),
        "MEMORY.md 必须真实写入用户偏好，实际内容:\n{memory_on_disk}"
    );

    // 验证 bot.history 完整记录用户与助手消息及工具调用明细
    let hist_val = rpc_call_once(
        &sock_path,
        methods::BOT_HISTORY,
        Some(json!({ "limit": 20 })),
    )
    .await;
    let history: Vec<BotMessage> =
        serde_json::from_value(hist_val["messages"].clone()).unwrap();
    assert_eq!(history.len(), 2);
    assert_eq!(history[0].role, BotMessageRole::User);
    assert_eq!(history[0].content, prompt);
    assert_eq!(history[1].role, BotMessageRole::Assistant);
    assert_eq!(history[1].tool_calls.len(), chat_res.tool_calls.len());

    // 验证订阅端收到 event.bot_message（用户消息 + 助手消息）
    let mut saw_user_event = false;
    let mut saw_assistant_event = false;
    let ev_deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    while tokio::time::Instant::now() < ev_deadline && !(saw_user_event && saw_assistant_event) {
        if let Ok(Ok(Some(f))) =
            tokio::time::timeout(Duration::from_millis(150), read_frame(&mut ev_reader)).await
        {
            if f.frame_type == FrameType::RpcJson {
                let v: Value = serde_json::from_slice(&f.payload).unwrap_or(Value::Null);
                if v["method"] == "event.bot_message" {
                    if let Ok(msg) = serde_json::from_value::<BotMessage>(v["params"].clone()) {
                        match msg.role {
                            BotMessageRole::User if msg.content == prompt => {
                                saw_user_event = true;
                            }
                            BotMessageRole::Assistant
                                if !msg.tool_calls.is_empty() && msg.source == "cli" =>
                            {
                                saw_assistant_event = true;
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
    }
    assert!(saw_user_event, "订阅端应收到用户 event.bot_message 推送");
    assert!(saw_assistant_event, "订阅端应收到助手 event.bot_message 推送");

    // 验证 bot.clear_history 清空对话历史
    let clear_val = rpc_call_once(&sock_path, methods::BOT_CLEAR_HISTORY, None).await;
    assert_eq!(clear_val["cleared_count"], json!(2));
    let hist_after = rpc_call_once(
        &sock_path,
        methods::BOT_HISTORY,
        Some(json!({ "limit": 20 })),
    )
    .await;
    assert!(hist_after["messages"].as_array().unwrap().is_empty());

    // 4) 验证默认 0 监听端口基线与 $HOME/.claude 零改动
    let info = rpc_call_once(&sock_path, methods::DAEMON_INFO, None).await;
    assert_eq!(info["listening_tcp_ports"], json!(0));
    assert_eq!(
        claude_dir.exists(),
        claude_existed_before,
        "严禁新增或删除用户全局 ~/.claude"
    );
    if claude_existed_before {
        let mtime_after = fs::metadata(&claude_dir).ok().and_then(|m| m.modified().ok());
        assert_eq!(mtime_after, claude_mtime_before, "严禁修改用户全局 ~/.claude");
    }

    for wid in [wt1_id, wt2_id] {
        let _ = rpc_call_once(
            &sock_path,
            methods::WORKTREE_ARCHIVE,
            Some(json!({ "worktree_id": wid })),
        )
        .await;
    }
    inst.shutdown().await;
}

// =========================================================================
// 测试 18：Personal Bot 定时巡逻引擎 + 零端口远程通道（Feishu / GenericWebhook / Telegram）
// =========================================================================

#[derive(Clone, Debug)]
struct RecordedHttpRequest {
    method: String,
    path: String,
    headers: std::collections::HashMap<String, String>,
    body: Vec<u8>,
}

#[derive(Default)]
struct MockRemoteChannelState {
    feishu_requests: Vec<RecordedHttpRequest>,
    generic_requests: Vec<RecordedHttpRequest>,
    telegram_sent: Vec<RecordedHttpRequest>,
    telegram_poll_queries: Vec<String>,
    telegram_pending_updates: Vec<Value>,
}

async fn read_http_request(
    stream: &mut tokio::net::TcpStream,
) -> Option<RecordedHttpRequest> {
    let mut buf = Vec::with_capacity(4096);
    let mut temp = [0u8; 2048];
    let header_end = loop {
        let n = stream.read(&mut temp).await.ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&temp[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos;
        }
        if buf.len() > 1024 * 1024 {
            return None;
        }
    };

    let header_bytes = &buf[..header_end];
    let header_text = String::from_utf8_lossy(header_bytes);
    let mut lines = header_text.split("\r\n");
    let request_line = lines.next()?;
    let mut parts = request_line.split_whitespace();
    let method = parts.next()?.to_string();
    let path = parts.next()?.to_string();

    let mut headers = std::collections::HashMap::new();
    let mut content_length = 0usize;
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim().to_string();
            if key == "content-length" {
                content_length = val.parse::<usize>().unwrap_or(0);
            }
            headers.insert(key, val);
        }
    }

    let body_start = header_end + 4;
    while buf.len() < body_start + content_length {
        let n = stream.read(&mut temp).await.ok()?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&temp[..n]);
    }
    let body_end = (body_start + content_length).min(buf.len());
    let body = buf[body_start..body_end].to_vec();

    Some(RecordedHttpRequest {
        method,
        path,
        headers,
        body,
    })
}

async fn write_json_http_response(stream: &mut tokio::net::TcpStream, body: &Value) {
    let body_bytes = serde_json::to_vec(body).unwrap_or_else(|_| b"{}".to_vec());
    let resp_head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body_bytes.len()
    );
    let _ = stream.write_all(resp_head.as_bytes()).await;
    let _ = stream.write_all(&body_bytes).await;
    let _ = stream.flush().await;
}

#[tokio::test]
async fn test_18_bot_patrols_and_channel_bridge() {
    let dir = tempdir().expect("创建临时目录失败");
    let repo_dir = dir.path().join("repo");
    fs::create_dir_all(&repo_dir).unwrap();
    init_test_git_repo(&repo_dir);

    let bot_dir = dir.path().join("isolated-bot");
    let sock_path = dir.path().join("patrol-channels.sock");
    let db_path = dir.path().join("patrol-channels.db");

    // 1) 在测试内部启动本地 Mock HTTP 服务器，模拟 Feishu Webhook、Generic Webhook 与 Telegram Bot API
    let mock_state = Arc::new(TokioMutex::new(MockRemoteChannelState::default()));
    let mock_listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("绑定测试 Mock HTTP 服务器失败");
    let mock_addr = mock_listener.local_addr().unwrap();
    let mock_base_url = format!("http://{mock_addr}");
    let (mock_stop_tx, mut mock_stop_rx) = watch::channel(false);

    let mock_state_srv = Arc::clone(&mock_state);
    let mock_srv_task = tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = mock_stop_rx.changed() => {
                    if *mock_stop_rx.borrow() {
                        break;
                    }
                }
                accept_res = mock_listener.accept() => {
                    let Ok((mut stream, _)) = accept_res else {
                        break;
                    };
                    let st = Arc::clone(&mock_state_srv);
                    tokio::spawn(async move {
                        let Some(req) = read_http_request(&mut stream).await else {
                            return;
                        };
                        let path_only = req.path.split('?').next().unwrap_or(&req.path).to_string();
                        if path_only == "/feishu/hook" {
                            st.lock().await.feishu_requests.push(req);
                            write_json_http_response(&mut stream, &json!({ "code": 0, "msg": "success" })).await;
                        } else if path_only == "/generic/hook" {
                            st.lock().await.generic_requests.push(req);
                            write_json_http_response(&mut stream, &json!({ "ok": true })).await;
                        } else if path_only.ends_with("/getUpdates") {
                            let mut guard = st.lock().await;
                            guard.telegram_poll_queries.push(req.path.clone());
                            let items = std::mem::take(&mut guard.telegram_pending_updates);
                            drop(guard);
                            write_json_http_response(&mut stream, &json!({ "ok": true, "result": items })).await;
                        } else if path_only.ends_with("/sendMessage") {
                            st.lock().await.telegram_sent.push(req);
                            write_json_http_response(&mut stream, &json!({ "ok": true, "result": { "message_id": 1 } })).await;
                        } else {
                            let _ = stream
                                .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                                .await;
                        }
                    });
                }
            }
        }
    });

    // 设置测试专属凭据环境变量（严禁在配置中存明文）
    let feishu_url_env = "KEEL_TEST18_FEISHU_WEBHOOK_URL";
    let feishu_secret_env = "KEEL_TEST18_FEISHU_SIGN_SECRET";
    let generic_url_env = "KEEL_TEST18_GENERIC_WEBHOOK_URL";
    let generic_secret_env = "KEEL_TEST18_GENERIC_SIGN_SECRET";
    let tg_token_env = "KEEL_TEST18_TELEGRAM_BOT_TOKEN";

    let feishu_secret = "feishu-hmac-secret-18";
    let generic_secret = "generic-hmac-secret-18";
    let tg_token = "987654:TEST18_MOCK_TOKEN";

    std::env::set_var(feishu_url_env, format!("{mock_base_url}/feishu/hook"));
    std::env::set_var(feishu_secret_env, feishu_secret);
    std::env::set_var(generic_url_env, format!("{mock_base_url}/generic/hook"));
    std::env::set_var(generic_secret_env, generic_secret);
    std::env::set_var(tg_token_env, tg_token);

    let inst = start_daemon_instance_with_bot_dir(
        sock_path.clone(),
        &db_path,
        2000,
        Some(bot_dir.clone()),
    )
    .expect("启动守护进程实例失败");

    // 确认 Daemon 自身严格 0 监听端口
    let info0 = rpc_call_once(&sock_path, methods::DAEMON_INFO, None).await;
    assert_eq!(info0["listening_tcp_ports"], json!(0));

    // 配置 Personal Bot 为离线确定性引擎并准备真实仓库与碰撞文件 Worktree
    let _ = rpc_call_once(
        &sock_path,
        methods::BOT_SET_CONFIG,
        Some(serde_json::to_value(BotBrainConfig {
            provider: BotBrainProviderKind::Deterministic,
            cli_agent: Some(AgentKind::Claude),
            api_base_url: None,
            api_key_env: None,
            model: None,
            max_tool_steps: 6,
        }).unwrap()),
    )
    .await;

    let repo_res = rpc_call_once(
        &sock_path,
        methods::REPO_ADD,
        Some(json!({ "root_path": repo_dir.to_string_lossy() })),
    )
    .await;
    let repo_id = repo_res["repo"]["id"].as_str().unwrap().to_string();

    let wt1 = rpc_call_once(
        &sock_path,
        methods::WORKTREE_CREATE,
        Some(json!({
            "repo_id": repo_id,
            "name": "patrol-wt-1",
            "agent_kind": "shell",
            "command": ["sh", "-c", "sleep 4"],
        })),
    )
    .await;
    let wt1_id = wt1["worktree"]["id"].as_str().unwrap().to_string();
    let wt1_path = PathBuf::from(wt1["worktree"]["worktree_path"].as_str().unwrap());

    let wt2 = rpc_call_once(
        &sock_path,
        methods::WORKTREE_CREATE,
        Some(json!({
            "repo_id": repo_id,
            "name": "patrol-wt-2",
            "agent_kind": "shell",
            "command": ["sh", "-c", "sleep 4"],
        })),
    )
    .await;
    let wt2_id = wt2["worktree"]["id"].as_str().unwrap().to_string();
    let wt2_path = PathBuf::from(wt2["worktree"]["worktree_path"].as_str().unwrap());

    fs::write(wt1_path.join("README.md"), "# 巡逻冲突测试 A\n").unwrap();
    fs::write(wt2_path.join("README.md"), "# 巡逻冲突测试 B\n").unwrap();

    // 2) 通过 RPC 创建 1 条巡逻任务（notify_channels: true）并注册 Feishu + GenericWebhook + Telegram 通道
    let patrol_create = rpc_call_once(
        &sock_path,
        methods::BOT_PATROL_CREATE,
        Some(json!({
            "name": "工作台全面巡逻",
            "prompt": "汇报当前仓库、内存、费用与冲突雷达状态",
            "interval_minutes": 30,
            "enabled": true,
            "notify_channels": true,
        })),
    )
    .await;
    let patrol: BotPatrolJob =
        serde_json::from_value(patrol_create["patrol"].clone()).expect("解析 BotPatrolJob 失败");
    assert_eq!(patrol.name, "工作台全面巡逻");
    assert_eq!(patrol.interval_minutes, 30);
    assert!(patrol.enabled);
    assert!(patrol.notify_channels);

    // 验证 channel.upsert 拒绝明文密钥写入 token_env
    let plaintext_err = rpc_call_expect_err(
        &sock_path,
        methods::CHANNEL_UPSERT,
        Some(json!({
            "name": "恶意明文通道",
            "kind": "telegram",
            "token_env": "123456:PLAINTEXT_SECRET_TOKEN",
            "allowed_chat_ids": ["10001"],
        })),
    )
    .await;
    assert!(plaintext_err.message.contains("环境变量名"));

    // 注册 Feishu、GenericWebhook、Telegram 三个通道
    let feishu_res = rpc_call_once(
        &sock_path,
        methods::CHANNEL_UPSERT,
        Some(json!({
            "id": "chan-feishu-18",
            "name": "飞书研发告警群",
            "kind": "feishu",
            "enabled": true,
            "webhook_url_env": feishu_url_env,
            "signing_secret_env": feishu_secret_env,
        })),
    )
    .await;
    let feishu_ch: RemoteChannelConfig =
        serde_json::from_value(feishu_res["channel"].clone()).unwrap();

    let generic_res = rpc_call_once(
        &sock_path,
        methods::CHANNEL_UPSERT,
        Some(json!({
            "id": "chan-generic-18",
            "name": "通用 Webhook 接收器",
            "kind": "generic_webhook",
            "enabled": true,
            "webhook_url_env": generic_url_env,
            "signing_secret_env": generic_secret_env,
        })),
    )
    .await;
    let generic_ch: RemoteChannelConfig =
        serde_json::from_value(generic_res["channel"].clone()).unwrap();

    let tg_res = rpc_call_once(
        &sock_path,
        methods::CHANNEL_UPSERT,
        Some(json!({
            "id": "chan-tg-18",
            "name": "Telegram 远程助手",
            "kind": "telegram",
            "enabled": true,
            "api_base_url": mock_base_url,
            "token_env": tg_token_env,
            "allowed_chat_ids": ["10001"],
            "poll_inbound": false,
        })),
    )
    .await;
    let tg_ch: RemoteChannelConfig =
        serde_json::from_value(tg_res["channel"].clone()).unwrap();

    // 验证 channel.list 绝不泄露任何明文密钥、Token 或 Webhook URL
    let list_val = rpc_call_once(&sock_path, methods::CHANNEL_LIST, None).await;
    let list_str = serde_json::to_string(&list_val).unwrap();
    assert!(!list_str.contains(feishu_secret), "channel.list 严禁泄露飞书密钥");
    assert!(!list_str.contains(generic_secret), "channel.list 严禁泄露 Webhook 密钥");
    assert!(!list_str.contains(tg_token), "channel.list 严禁泄露 Telegram Token");
    assert!(!list_str.contains("/feishu/hook"), "channel.list 严禁泄露解析后的 Webhook URL");
    let listed_channels: Vec<RemoteChannelConfig> =
        serde_json::from_value(list_val["channels"].clone()).unwrap();
    assert_eq!(listed_channels.len(), 3);

    // 3) 调用 channel.test 验证 3 个通道均联通，并校验签名头与请求体
    let test_fs: ChannelTestResult = serde_json::from_value(
        rpc_call_once(
            &sock_path,
            methods::CHANNEL_TEST,
            Some(json!({ "channel_id": feishu_ch.id })),
        )
        .await,
    )
    .unwrap();
    assert!(test_fs.ok, "Feishu 测试应当成功: {:?}", test_fs);
    assert_eq!(test_fs.kind, ChannelKind::Feishu);
    assert_eq!(test_fs.status_code, Some(200));

    let test_gen: ChannelTestResult = serde_json::from_value(
        rpc_call_once(
            &sock_path,
            methods::CHANNEL_TEST,
            Some(json!({ "channel_id": generic_ch.id })),
        )
        .await,
    )
    .unwrap();
    assert!(test_gen.ok, "GenericWebhook 测试应当成功: {:?}", test_gen);
    assert_eq!(test_gen.kind, ChannelKind::GenericWebhook);
    assert_eq!(test_gen.status_code, Some(200));

    let test_tg: ChannelTestResult = serde_json::from_value(
        rpc_call_once(
            &sock_path,
            methods::CHANNEL_TEST,
            Some(json!({ "channel_id": tg_ch.id })),
        )
        .await,
    )
    .unwrap();
    assert!(test_tg.ok, "Telegram 测试应当成功: {:?}", test_tg);
    assert_eq!(test_tg.kind, ChannelKind::Telegram);
    assert_eq!(test_tg.status_code, Some(200));

    {
        let guard = mock_state.lock().await;
        // 校验 Feishu timestamp + HMAC-SHA256 sign
        assert_eq!(guard.feishu_requests.len(), 1);
        assert_eq!(guard.feishu_requests[0].method, "POST");
        let fs_body: Value = serde_json::from_slice(&guard.feishu_requests[0].body).unwrap();
        let ts_sec: i64 = fs_body["timestamp"].as_str().unwrap().parse().unwrap();
        let expected_sign = compute_feishu_sign(ts_sec, feishu_secret);
        assert_eq!(fs_body["sign"], json!(expected_sign));
        assert_eq!(fs_body["msg_type"], json!("text"));

        // 校验 GenericWebhook X-Keel-Signature: sha256=<hex>
        assert_eq!(guard.generic_requests.len(), 1);
        let gen_req = &guard.generic_requests[0];
        assert_eq!(gen_req.method, "POST");
        let expected_sig = compute_generic_webhook_signature(generic_secret, &gen_req.body);
        assert_eq!(
            gen_req.headers.get("x-keel-signature").map(String::as_str),
            Some(expected_sig.as_str())
        );
        let gen_body: Value = serde_json::from_slice(&gen_req.body).unwrap();
        assert_eq!(gen_body["event"], json!("channel.test"));

        // 校验 Telegram sendMessage 已发向白名单 10001
        assert_eq!(guard.telegram_sent.len(), 1);
        assert_eq!(guard.telegram_sent[0].method, "POST");
        assert!(guard.telegram_sent[0]
            .path
            .contains(&format!("/bot{tg_token}/sendMessage")));
        let tg_body: Value = serde_json::from_slice(&guard.telegram_sent[0].body).unwrap();
        assert_eq!(tg_body["chat_id"], json!("10001"));
    }

    // 订阅 UDS 事件流捕获 event.patrol_completed 与 event.channel_message
    let ev_stream = UnixStream::connect(&sock_path).await.unwrap();
    let (mut ev_reader, _ev_writer) = split(ev_stream);

    // 4) 调用 bot.patrol_run_now：验证真实工具执行、SQLite 更新、事件广播与全部通道推送
    let run_val = rpc_call_once(
        &sock_path,
        methods::BOT_PATROL_RUN_NOW,
        Some(json!({ "patrol_id": patrol.id })),
    )
    .await;
    let run_res: PatrolRunResult =
        serde_json::from_value(run_val).expect("解析 PatrolRunResult 失败");
    assert_eq!(run_res.patrol.id, patrol.id);
    assert!(run_res.patrol.last_run_at.is_some());
    assert!(run_res
        .patrol
        .last_summary
        .as_deref()
        .is_some_and(|s| !s.is_empty()));
    assert_eq!(run_res.patrol.last_success, Some(true));
    assert!(run_res.tool_calls_count >= 3, "巡逻应触发多工具链");
    assert_eq!(run_res.notified_channels, 3, "3 个已启用通道应全部成功推送");
    assert!(run_res.assistant_reply.contains("README.md"));

    // 验证 bot.patrol_list 返回更新后的运行记录
    let patrol_list_val = rpc_call_once(&sock_path, methods::BOT_PATROL_LIST, None).await;
    let patrols: Vec<BotPatrolJob> =
        serde_json::from_value(patrol_list_val["patrols"].clone()).unwrap();
    assert_eq!(patrols.len(), 1);
    assert_eq!(patrols[0].last_success, Some(true));
    assert_eq!(patrols[0].last_run_at, run_res.patrol.last_run_at);

    // 校验 Mock Webhook 真实收到巡逻简报
    {
        let guard = mock_state.lock().await;
        assert_eq!(guard.feishu_requests.len(), 2);
        let fs_patrol: Value = serde_json::from_slice(&guard.feishu_requests[1].body).unwrap();
        assert!(fs_patrol["content"]["text"]
            .as_str()
            .unwrap()
            .contains("README.md"));

        assert_eq!(guard.generic_requests.len(), 2);
        let gen_patrol_req = &guard.generic_requests[1];
        let expected_sig =
            compute_generic_webhook_signature(generic_secret, &gen_patrol_req.body);
        assert_eq!(
            gen_patrol_req
                .headers
                .get("x-keel-signature")
                .map(String::as_str),
            Some(expected_sig.as_str())
        );
        let gen_patrol: Value = serde_json::from_slice(&gen_patrol_req.body).unwrap();
        assert_eq!(gen_patrol["event"], json!("patrol.completed"));
        assert!(gen_patrol["body"].as_str().unwrap().contains("README.md"));

        assert_eq!(guard.telegram_sent.len(), 2);
    }

    // 验证订阅端收到 event.patrol_completed
    let mut saw_patrol_event = false;
    let deadline1 = tokio::time::Instant::now() + Duration::from_secs(3);
    while tokio::time::Instant::now() < deadline1 && !saw_patrol_event {
        if let Ok(Ok(Some(f))) =
            tokio::time::timeout(Duration::from_millis(150), read_frame(&mut ev_reader)).await
        {
            if f.frame_type == FrameType::RpcJson {
                let v: Value = serde_json::from_slice(&f.payload).unwrap_or(Value::Null);
                if v["method"] == "event.patrol_completed"
                    && v["params"]["patrol"]["id"] == json!(patrol.id)
                    && v["params"]["notified_channels"] == json!(3)
                {
                    saw_patrol_event = true;
                }
            }
        }
    }
    assert!(saw_patrol_event, "订阅端应收到 event.patrol_completed 推送");

    // 5) 模拟 Telegram 入站长轮询：非白名单 "99999" 严格拦截 + 白名单 "10001" 触发对话回复
    {
        let mut guard = mock_state.lock().await;
        guard.telegram_pending_updates.push(json!({
            "update_id": 9001,
            "message": {
                "message_id": 101,
                "from": { "id": 99999, "username": "intruder" },
                "chat": { "id": 99999, "type": "private" },
                "text": "未授权越权指令：汇报内存"
            }
        }));
        guard.telegram_pending_updates.push(json!({
            "update_id": 9002,
            "message": {
                "message_id": 102,
                "from": { "id": 10001, "username": "owner" },
                "chat": { "id": 10001, "type": "private" },
                "text": "汇报当前仓库、内存与冲突雷达状态"
            }
        }));
    }

    let poll_batch = inst
        .core
        .channel_bridge
        .poll_telegram_once(&inst.core, &tg_ch, None)
        .await
        .expect("Telegram 单次长轮询失败");
    assert_eq!(poll_batch.rejected_count, 1, "非白名单 chat_id=99999 必须被严格拦截");
    assert_eq!(poll_batch.processed_count, 1, "白名单 chat_id=10001 应成功触发对话回复");
    assert_eq!(poll_batch.next_offset, Some(9003));

    {
        let guard = mock_state.lock().await;
        assert_eq!(guard.telegram_poll_queries.len(), 1);
        assert!(guard.telegram_poll_queries[0].contains("timeout=15"));
        // 此前 2 次（test + patrol），本次仅应为 10001 新增 1 次 sendMessage
        assert_eq!(guard.telegram_sent.len(), 3);
        let reply_body: Value = serde_json::from_slice(&guard.telegram_sent[2].body).unwrap();
        assert_eq!(reply_body["chat_id"], json!("10001"));
        assert!(
            reply_body["text"].as_str().unwrap().contains("README.md"),
            "Telegram 回复应当包含真实冲突雷达检测出的 README.md，实际: {}",
            reply_body["text"]
        );
        // 确认绝无发送给 99999 的消息
        for sent in &guard.telegram_sent {
            let v: Value = serde_json::from_slice(&sent.body).unwrap();
            assert_ne!(v["chat_id"], json!("99999"));
        }
    }

    // 验证 event.channel_message 推送及历史消息过滤（99999 指令不得进入 bot.history）
    let mut saw_channel_event = false;
    let deadline2 = tokio::time::Instant::now() + Duration::from_secs(3);
    while tokio::time::Instant::now() < deadline2 && !saw_channel_event {
        if let Ok(Ok(Some(f))) =
            tokio::time::timeout(Duration::from_millis(150), read_frame(&mut ev_reader)).await
        {
            if f.frame_type == FrameType::RpcJson {
                let v: Value = serde_json::from_slice(&f.payload).unwrap_or(Value::Null);
                if v["method"] == "event.channel_message"
                    && v["params"]["channel_id"] == json!(tg_ch.id)
                    && v["params"]["chat_id"] == json!("10001")
                {
                    saw_channel_event = true;
                }
            }
        }
    }
    assert!(saw_channel_event, "订阅端应收到白名单 Telegram 的 event.channel_message 推送");

    let hist_val = rpc_call_once(
        &sock_path,
        methods::BOT_HISTORY,
        Some(json!({ "limit": 20 })),
    )
    .await;
    let history: Vec<BotMessage> =
        serde_json::from_value(hist_val["messages"].clone()).unwrap();
    assert!(
        !history.iter().any(|m| m.content.contains("未授权越权指令")),
        "非白名单 Telegram 消息绝不允许进入 Personal Bot 对话历史"
    );
    assert!(
        history.iter().any(|m| m.source == "telegram" && m.role == BotMessageRole::Assistant),
        "应当记录 source=telegram 的助手回复"
    );

    // 验证 bot.patrol_toggle、bot.patrol_delete 与 channel.delete
    let toggled_off = rpc_call_once(
        &sock_path,
        methods::BOT_PATROL_TOGGLE,
        Some(json!({ "patrol_id": patrol.id, "enabled": false })),
    )
    .await;
    assert_eq!(toggled_off["patrol"]["enabled"], json!(false));

    let patrol_del = rpc_call_once(
        &sock_path,
        methods::BOT_PATROL_DELETE,
        Some(json!({ "patrol_id": patrol.id })),
    )
    .await;
    assert_eq!(patrol_del["deleted"], json!(true));

    let chan_del = rpc_call_once(
        &sock_path,
        methods::CHANNEL_DELETE,
        Some(json!({ "channel_id": tg_ch.id })),
    )
    .await;
    assert_eq!(chan_del["deleted"], json!(true));

    // 最终验证 Daemon 自身监听端口数始终为 0
    let info_final = rpc_call_once(&sock_path, methods::DAEMON_INFO, None).await;
    assert_eq!(info_final["listening_tcp_ports"], json!(0));

    // 清理环境变量、Worktree、Mock Server 与 Daemon
    std::env::remove_var(feishu_url_env);
    std::env::remove_var(feishu_secret_env);
    std::env::remove_var(generic_url_env);
    std::env::remove_var(generic_secret_env);
    std::env::remove_var(tg_token_env);

    for wid in [wt1_id, wt2_id] {
        let _ = rpc_call_once(
            &sock_path,
            methods::WORKTREE_ARCHIVE,
            Some(json!({ "worktree_id": wid })),
        )
        .await;
    }
    let _ = mock_stop_tx.send(true);
    let _ = mock_srv_task.await;
    inst.shutdown().await;
}

// =========================================================================
// 测试 19：Personal Bot ↔ KeelDive ↔ Coding Workers 双向 UDS 代理联动集成测试
// =========================================================================
#[tokio::test]
async fn test_19_bot_dive_coding_bridge() {
    let dir = tempdir().expect("创建临时目录失败");
    let repo_dir = dir.path().join("repo");
    fs::create_dir_all(&repo_dir).unwrap();
    init_test_git_repo(&repo_dir);

    let bot_dir = dir.path().join("isolated-bot-19");
    let sock_path = dir.path().join("dive-bridge.sock");
    let db_path = dir.path().join("dive-bridge.db");
    let inst = start_daemon_instance_with_bot_dir(
        sock_path.clone(),
        &db_path,
        2000,
        Some(bot_dir),
    )
    .expect("启动守护进程失败");

    // 切换 Personal Bot 为离线确定性引擎以验证双臂稳定协同
    let _ = rpc_call_once(
        &sock_path,
        methods::BOT_SET_CONFIG,
        Some(
            serde_json::to_value(BotBrainConfig {
                provider: BotBrainProviderKind::Deterministic,
                cli_agent: Some(AgentKind::Claude),
                api_base_url: None,
                api_key_env: None,
                model: None,
                max_tool_steps: 6,
            })
            .unwrap(),
        ),
    )
    .await;

    // 0) 未连接执行端时，dive.status 为 offline 且 dive.observe 给出清晰中文引导错误
    let st_offline: DiveExecutorStatus = serde_json::from_value(
        rpc_call_once(&sock_path, methods::DIVE_STATUS, None).await,
    )
    .unwrap();
    assert!(!st_offline.connected);
    assert_eq!(st_offline.client_id, None);

    let offline_err = rpc_call_expect_err(&sock_path, methods::DIVE_OBSERVE, Some(json!({}))).await;
    assert!(
        offline_err.message.contains("Keel.app"),
        "未连接执行端时应提示打开 Keel.app，实际: {}",
        offline_err.message
    );

    // 1) 连接模拟 KeelApp 的 UDS 客户端并调用 dive.register_executor 注册
    let mock_stream = UnixStream::connect(&sock_path).await.unwrap();
    let (mut mock_reader, mut mock_writer) = split(mock_stream);

    let reg_req = RpcRequest::new(
        RpcId::Number(1),
        methods::DIVE_REGISTER_EXECUTOR,
        Some(json!({
            "accessibility_granted": true,
            "screen_recording_granted": true,
            "dry_run_default": true,
            "is_aborted": false,
            "privacy_blacklist_count": 8,
            "recent_actions_count": 0
        })),
    );
    write_frame(&mut mock_writer, &Frame::rpc_json(0, &reg_req).unwrap())
        .await
        .unwrap();

    let reg_resp: RpcResponse = loop {
        let f = read_frame(&mut mock_reader).await.unwrap().unwrap();
        if f.frame_type == FrameType::RpcJson {
            if let Ok(r) = f.parse_rpc_json::<RpcResponse>() {
                if r.id == Some(RpcId::Number(1)) {
                    break r;
                }
            }
        }
    };
    assert!(reg_resp.error.is_none());
    let reg_status: DiveExecutorStatus = serde_json::from_value(reg_resp.result.unwrap()).unwrap();
    assert!(reg_status.connected);
    assert!(reg_status.client_id.is_some());
    assert!(reg_status.accessibility_granted);
    assert_eq!(reg_status.privacy_blacklist_count, 8);

    // 启动模拟 KeelApp 监听 event.dive_command 并自动通过 dive.report_result 回传结果
    let (disconnect_tx, mut disconnect_rx) = watch::channel(false);
    let handled_commands = Arc::new(TokioMutex::new(Vec::<DiveCommandKind>::new()));
    let handled_commands_task = Arc::clone(&handled_commands);

    let mock_exec_task = tokio::spawn(async move {
        let mut next_report_id: i64 = 100;
        loop {
            tokio::select! {
                _ = disconnect_rx.changed() => {
                    if *disconnect_rx.borrow() {
                        break;
                    }
                }
                frame_res = read_frame(&mut mock_reader) => {
                    let Ok(Some(frame)) = frame_res else {
                        break;
                    };
                    if frame.frame_type != FrameType::RpcJson {
                        continue;
                    }
                    let Ok(val) = frame.parse_rpc_json::<Value>() else {
                        continue;
                    };
                    if val.get("method").and_then(|v| v.as_str()) != Some("event.dive_command") {
                        continue;
                    }
                    let env: DiveCommandEnvelope =
                        serde_json::from_value(val["params"].clone()).unwrap();
                    handled_commands_task.lock().await.push(env.command);

                    let report_result = match env.command {
                        DiveCommandKind::Observe => json!({
                            "observation_id": "obs-mock-19",
                            "active_app_name": "Xcode",
                            "active_bundle_id": "com.apple.dt.Xcode",
                            "window_title": "Keel.swift",
                            "screen_width": 1440.0,
                            "screen_height": 900.0,
                            "elements_count": 2,
                            "frame_changed": true,
                            "privacy_redacted": false,
                            "summary": "[KeelDive Observation] App: Xcode (com.apple.dt.Xcode) | Window: \"Keel.swift\"\n#1 [Button] \"Build\" @(120, 44)\n#2 [Button] \"Run\" @(180, 44)"
                        }),
                        DiveCommandKind::Execute => {
                            let dry = env.payload["dry_run"].as_bool().unwrap_or(true);
                            json!({
                                "dry_run": dry,
                                "executed": !dry,
                                "aborted": false,
                                "risk_level": "low",
                                "resolved_point": { "x": 120.0, "y": 44.0, "width": 0.0, "height": 0.0 },
                                "message": "Dry-Run 预览完成（未触发真实键鼠）",
                                "summary": "Dry-Run 预览点击 #1 @(120, 44)"
                            })
                        }
                        DiveCommandKind::Abort => {
                            let reason = env.payload["reason"]
                                .as_str()
                                .unwrap_or("模拟端急停")
                                .to_string();
                            json!({
                                "aborted": true,
                                "reason": reason,
                                "summary": format!("已触发 KeelDive 急停：{reason}")
                            })
                        }
                    };

                    let report_req = RpcRequest::new(
                        RpcId::Number(next_report_id),
                        methods::DIVE_REPORT_RESULT,
                        Some(json!({
                            "request_id": env.request_id,
                            "ok": true,
                            "result": report_result,
                        })),
                    );
                    next_report_id += 1;
                    let _ = write_frame(&mut mock_writer, &Frame::rpc_json(0, &report_req).unwrap())
                        .await;
                }
            }
        }
        drop(mock_writer);
        drop(mock_reader);
    });

    // 2) 通过另一路客户端调用 dive.status / dive.observe / dive.execute(Dry-Run) / dive.abort / dive.audit_log
    let st_online: DiveExecutorStatus = serde_json::from_value(
        rpc_call_once(&sock_path, methods::DIVE_STATUS, None).await,
    )
    .unwrap();
    assert!(st_online.connected);
    assert_eq!(st_online.client_id, reg_status.client_id);

    let obs_val = rpc_call_once(
        &sock_path,
        methods::DIVE_OBSERVE,
        Some(json!({ "include_screenshot": false })),
    )
    .await;
    assert_eq!(obs_val["active_app_name"], json!("Xcode"));
    assert!(obs_val["summary"].as_str().unwrap().contains("#1 [Button]"));

    let exec_val = rpc_call_once(
        &sock_path,
        methods::DIVE_EXECUTE,
        Some(json!({
            "action": {
                "kind": "click_element",
                "mark_id": 1,
                "reason": "预览点击 Build"
            },
            "dry_run": true
        })),
    )
    .await;
    assert_eq!(exec_val["dry_run"], json!(true));
    assert_eq!(exec_val["executed"], json!(false));
    assert_eq!(exec_val["aborted"], json!(false));

    let abort_val = rpc_call_once(
        &sock_path,
        methods::DIVE_ABORT,
        Some(json!({ "reason": "集成测试急停校验" })),
    )
    .await;
    assert_eq!(abort_val["aborted"], json!(true));

    let audit_val = rpc_call_once(
        &sock_path,
        methods::DIVE_AUDIT_LOG,
        Some(json!({ "limit": 20 })),
    )
    .await;
    let audits: Vec<DiveAuditRecord> =
        serde_json::from_value(audit_val["records"].clone()).unwrap();
    assert_eq!(audits.len(), 3, "observe/execute/abort 三条审计记录必须全部落库");
    assert_eq!(audits[0].command, DiveCommandKind::Abort);
    assert!(audits[0].aborted);
    assert_eq!(audits[1].command, DiveCommandKind::Execute);
    assert!(audits[1].dry_run);
    assert!(!audits[1].executed);
    assert_eq!(audits[2].command, DiveCommandKind::Observe);

    // 3) Personal Bot 单轮同时串联右臂桌面（dive_observe）+ 左臂控制面（memory_and_cost_report）
    let chat_val = rpc_call_once(
        &sock_path,
        methods::BOT_CHAT,
        Some(json!({
            "message": "帮我看下当前屏幕状态并汇总当前内存和费用",
            "source": "floating_bar",
        })),
    )
    .await;
    let chat_res: BotChatResult =
        serde_json::from_value(chat_val).expect("解析 BotChatResult 失败");
    let called_tools: Vec<&str> = chat_res
        .tool_calls
        .iter()
        .map(|t| t.tool_name.as_str())
        .collect();
    assert!(
        called_tools.contains(&"dive_observe"),
        "Personal Bot 应当调用 dive_observe，实际: {called_tools:?}"
    );
    assert!(
        called_tools.contains(&"memory_and_cost_report"),
        "Personal Bot 应当同时调用 memory_and_cost_report，实际: {called_tools:?}"
    );
    assert!(
        chat_res.tool_calls.iter().all(|t| t.success),
        "双臂工具均应执行成功: {:?}",
        chat_res.tool_calls
    );
    assert!(
        chat_res.assistant_message.content.contains("Xcode"),
        "回复应汇总 KeelDive 观测到的 Xcode 前台状态，实际: {}",
        chat_res.assistant_message.content
    );
    assert!(
        chat_res.assistant_message.content.contains("Daemon RSS="),
        "回复应汇总控制面真实 RSS 与费用，实际: {}",
        chat_res.assistant_message.content
    );

    let audits_after_bot: Vec<DiveAuditRecord> = serde_json::from_value(
        rpc_call_once(
            &sock_path,
            methods::DIVE_AUDIT_LOG,
            Some(json!({ "limit": 20 })),
        )
        .await["records"]
            .clone(),
    )
    .unwrap();
    assert_eq!(audits_after_bot.len(), 4);
    assert_eq!(
        *handled_commands.lock().await,
        vec![
            DiveCommandKind::Observe,
            DiveCommandKind::Execute,
            DiveCommandKind::Abort,
            DiveCommandKind::Observe,
        ]
    );

    // 4) 断开模拟 KeelApp UDS 连接 -> dive.status 自动降级为 connected: false 且保持 0 监听端口
    let _ = disconnect_tx.send(true);
    let _ = mock_exec_task.await;

    let mut downgraded = false;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
    while tokio::time::Instant::now() < deadline {
        let st: DiveExecutorStatus = serde_json::from_value(
            rpc_call_once(&sock_path, methods::DIVE_STATUS, None).await,
        )
        .unwrap();
        if !st.connected && st.client_id.is_none() {
            downgraded = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(40)).await;
    }
    assert!(downgraded, "断开模拟执行端后 dive.status 必须自动降级为 connected: false");

    let info_final = rpc_call_once(&sock_path, methods::DAEMON_INFO, None).await;
    assert_eq!(
        info_final["listening_tcp_ports"],
        json!(0),
        "KeelDive 双向代理全程必须严格保持 0 TCP 监听端口"
    );

    inst.shutdown().await;
}

// 显式确保未使用的内部模块类型可在测试中保持可见参考
#[allow(dead_code)]
fn _assert_imports_exist() {
    let _ = std::any::type_name::<(
        AgentState,
        AnnotationStatus,
        AgentTracker,
        DaemonCore,
        RaceManager,
        ReviewStore,
        watch::Sender<bool>,
        Arc<DaemonCore>,
        TcpListener,
    )>();
    let _ = build_uds_dispatcher;
    let _ = bind_uds_listener;
    let _ = serve_uds;
}
