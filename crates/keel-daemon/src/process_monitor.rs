//! 零子进程开销的系统进程树遍历、真实物理内存（RSS）采集、活跃监听端口探测与 MCP 重复检测模块
//!
//! - macOS 平台通过 `libc` 直接调用 `proc_listallpids`、`proc_pidinfo`（`PROC_PIDTBSDINFO` / `PROC_PIDTASKINFO` / `PROC_PIDLISTFDS`）、
//!   `proc_pidfdinfo`（`PROC_PIDFDSOCKETINFO`）以及 `sysctl(KERN_PROCARGS2)` 实现，全程不派生 `ps` / `lsof` 子进程。
//! - Linux 平台通过读取 `/proc` 虚拟文件系统实现兼容支持。

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};

use keel_protocol::{
    GlobalMemorySummary, McpDuplicateGroup, ProcessCategory, ProcessMetrics, ProcessTreeNode,
};

/// 当前时间（Unix 毫秒时间戳）
pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

/// 单个进程基础信息快照
#[derive(Debug, Clone)]
pub struct RawProcBasic {
    pub pid: u32,
    pub ppid: u32,
    pub pgid: i32,
    pub name: String,
}

/// 获取当前进程（Daemon 自身）真实物理常驻内存（RSS，字节）
pub fn self_rss_bytes() -> u64 {
    let pid = std::process::id();
    pid_rss_bytes(pid).unwrap_or(0)
}

/// 获取单个进程的真实 RSS（字节）
pub fn pid_rss_bytes(pid: u32) -> Option<u64> {
    platform::pid_rss_bytes(pid)
}

/// 采集所有进程的轻量基础树（仅 PID/PPID/PGID/名称，极低开销）
pub fn list_all_basic_processes() -> Vec<RawProcBasic> {
    platform::list_all_basic_processes()
}

/// 检查指定 PID 是否仍在系统中存活（排除僵尸进程或已退出进程）
pub fn is_pid_alive(pid: u32) -> bool {
    platform::is_pid_alive(pid)
}

/// 收集指定根进程或进程组 PGID 下的全部活跃子孙进程 PID（广度优先遍历 + PGID 匹配并集）
///
/// 即使孙进程自行调用了 `setsid()` 脱离原 PGID，只要位于父子关系树内也能被完整追踪。
pub fn collect_tree_pids(root_pid: Option<u32>, pgid: Option<i32>) -> Vec<u32> {
    let all = list_all_basic_processes();
    collect_tree_pids_from_snapshot(&all, root_pid, pgid)
}

/// 基于进程快照收集归属同一会话树的全部 PID
pub fn collect_tree_pids_from_snapshot(
    all: &[RawProcBasic],
    root_pid: Option<u32>,
    pgid: Option<i32>,
) -> Vec<u32> {
    let mut children_map: HashMap<u32, Vec<u32>> = HashMap::new();
    let mut known_pids = BTreeSet::new();

    for proc_info in all {
        known_pids.insert(proc_info.pid);
        children_map
            .entry(proc_info.ppid)
            .or_default()
            .push(proc_info.pid);
    }

    let mut seeds = VecDeque::new();
    let mut visited = BTreeSet::new();

    if let Some(rpid) = root_pid {
        if known_pids.contains(&rpid) && visited.insert(rpid) {
            seeds.push_back(rpid);
        }
    }
    if let Some(target_pgid) = pgid {
        if target_pgid > 0 {
            for p in all {
                if p.pgid == target_pgid && visited.insert(p.pid) {
                    seeds.push_back(p.pid);
                }
            }
        }
    }

    while let Some(pid) = seeds.pop_front() {
        if let Some(children) = children_map.get(&pid) {
            for &child in children {
                if visited.insert(child) {
                    seeds.push_back(child);
                }
            }
        }
    }

    visited.into_iter().collect()
}

/// 对单个会话的进程树执行深度采样，生成 `ProcessMetrics`
pub fn sample_session_metrics(
    session_id: &str,
    worktree_id: &str,
    root_pid: Option<u32>,
    pgid: Option<i32>,
) -> ProcessMetrics {
    let all = list_all_basic_processes();
    sample_session_metrics_with_snapshot(&all, session_id, worktree_id, root_pid, pgid)
}

/// 复用全量进程快照采样单个会话的进程树指标（适合定时批量采样减少系统调用）
pub fn sample_session_metrics_with_snapshot(
    all: &[RawProcBasic],
    session_id: &str,
    worktree_id: &str,
    root_pid: Option<u32>,
    pgid: Option<i32>,
) -> ProcessMetrics {
    let pids = collect_tree_pids_from_snapshot(all, root_pid, pgid);
    let basic_map: HashMap<u32, &RawProcBasic> = all.iter().map(|p| (p.pid, p)).collect();

    let mut nodes = Vec::with_capacity(pids.len());
    let mut total_rss_bytes = 0u64;
    let mut agent_rss_bytes = 0u64;
    let mut mcp_rss_bytes = 0u64;
    let mut dev_server_rss_bytes = 0u64;
    let mut all_ports = BTreeSet::new();

    for pid in pids {
        let Some(basic) = basic_map.get(&pid) else {
            continue;
        };
        let rss_bytes = platform::pid_rss_bytes(pid).unwrap_or(0);
        let command = platform::pid_cmdline(pid).unwrap_or_else(|| basic.name.clone());
        let listening_ports = platform::pid_listening_tcp_ports(pid);
        for &port in &listening_ports {
            all_ports.insert(port);
        }

        let category = classify_process(&basic.name, &command, &listening_ports);
        total_rss_bytes = total_rss_bytes.saturating_add(rss_bytes);
        match category {
            ProcessCategory::Agent => agent_rss_bytes = agent_rss_bytes.saturating_add(rss_bytes),
            ProcessCategory::Mcp => mcp_rss_bytes = mcp_rss_bytes.saturating_add(rss_bytes),
            ProcessCategory::DevServer => {
                dev_server_rss_bytes = dev_server_rss_bytes.saturating_add(rss_bytes)
            }
            ProcessCategory::Other => {}
        }

        nodes.push(ProcessTreeNode {
            pid,
            ppid: basic.ppid,
            name: basic.name.clone(),
            command,
            category,
            rss_bytes,
            listening_ports,
        });
    }

    ProcessMetrics {
        session_id: session_id.to_string(),
        worktree_id: worktree_id.to_string(),
        total_rss_bytes,
        agent_rss_bytes,
        mcp_rss_bytes,
        dev_server_rss_bytes,
        listening_ports: all_ports.into_iter().collect(),
        processes: nodes,
        sampled_at: now_ms(),
    }
}

/// 仅查询进程树当前监听的 TCP 端口列表（供休眠安全检测调用）
pub fn detect_active_listening_ports(root_pid: Option<u32>, pgid: Option<i32>) -> Vec<u16> {
    let pids = collect_tree_pids(root_pid, pgid);
    let mut ports = BTreeSet::new();
    for pid in pids {
        for p in platform::pid_listening_tcp_ports(pid) {
            ports.insert(p);
        }
    }
    ports.into_iter().collect()
}

/// 将进程按名称、命令行与监听端口自动归类为 Agent / Mcp / DevServer / Other
pub fn classify_process(name: &str, command: &str, listening_ports: &[u16]) -> ProcessCategory {
    let lower_name = name.to_ascii_lowercase();
    let lower_cmd = command.to_ascii_lowercase();

    // 优先识别 MCP 工具服务子进程（命令行含 mcp / modelcontextprotocol）
    if lower_cmd.contains("modelcontextprotocol")
        || lower_cmd.contains("playwright-mcp")
        || contains_word_like(&lower_cmd, "mcp")
        || contains_word_like(&lower_name, "mcp")
    {
        return ProcessCategory::Mcp;
    }

    // 识别主 Agent 进程
    for agent_kw in ["claude", "codex", "opencode", "aider"] {
        if contains_word_like(&lower_name, agent_kw) || contains_word_like(&lower_cmd, agent_kw) {
            return ProcessCategory::Agent;
        }
    }

    // 存在活跃监听端口或常见开发服务器关键字归类为 DevServer
    if !listening_ports.is_empty() {
        return ProcessCategory::DevServer;
    }
    for dev_kw in [
        "vite",
        "next-server",
        "webpack",
        "uvicorn",
        "cargo-watch",
        "turbopack",
        "http.server",
    ] {
        if lower_cmd.contains(dev_kw) || lower_name.contains(dev_kw) {
            return ProcessCategory::DevServer;
        }
    }

    ProcessCategory::Other
}

/// 判断文本中是否包含独立词法或路径片段形式的关键字（避免普通词子串误判）
fn contains_word_like(text: &str, kw: &str) -> bool {
    text.split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-')
        .any(|tok| tok == kw || tok.starts_with(&format!("{kw}-")) || tok.ends_with(&format!("-{kw}")))
}

/// 提取 MCP 进程的规范化签名，用于在多个 Worktree 之间聚合同类重复实例
pub fn normalize_mcp_signature(command: &str, name: &str) -> String {
    let raw = command.trim();
    if raw.is_empty() {
        return name.trim().to_string();
    }
    let tokens: Vec<&str> = raw.split_whitespace().collect();
    if tokens.is_empty() {
        return name.trim().to_string();
    }

    let mut normalized = Vec::with_capacity(tokens.len());
    for (idx, tok) in tokens.iter().enumerate() {
        if idx == 0 {
            // 可执行文件取 basename（避免不同前缀路径导致无法聚合）
            let base = std::path::Path::new(tok)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(tok);
            normalized.push(base.to_string());
        } else if tok.contains("node_modules/") {
            // 保留 node_modules/ 后的稳定包路径
            if let Some(pos) = tok.find("node_modules/") {
                normalized.push(tok[pos..].to_string());
            } else {
                normalized.push((*tok).to_string());
            }
        } else if tok.starts_with('/') && !tok.contains("mcp") && idx >= 1 {
            // 归一化绝对路径参数（如不同 worktree 目录或临时标记路径），保留脚本文件名
            let p = std::path::Path::new(tok);
            let is_script = p
                .extension()
                .and_then(|e| e.to_str())
                .map(|ext| matches!(ext, "js" | "mjs" | "cjs" | "ts" | "py" | "sh"))
                .unwrap_or(false);
            if is_script {
                let base = p.file_name().and_then(|s| s.to_str()).unwrap_or(tok);
                normalized.push(base.to_string());
            } else {
                normalized.push("<path>".to_string());
            }
        } else if tok.starts_with('/') {
            let base = std::path::Path::new(tok)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(tok);
            normalized.push(base.to_string());
        } else {
            normalized.push((*tok).to_string());
        }
    }
    normalized.join(" ")
}

/// 基于全部活跃会话的实时 `ProcessMetrics` 汇总全局内存并检测重复 MCP Server
pub fn compute_global_memory_summary(all_metrics: &[ProcessMetrics]) -> GlobalMemorySummary {
    let daemon_rss_bytes = self_rss_bytes();
    let total_worktrees_rss_bytes: u64 = all_metrics
        .iter()
        .map(|m| m.total_rss_bytes)
        .fold(0u64, |acc, x| acc.saturating_add(x));

    // 按规范化签名聚合全部活跃 Worktree 中的 MCP 进程实例
    struct Acc {
        count: usize,
        total_rss: u64,
        worktree_ids: BTreeSet<String>,
    }
    let mut groups: BTreeMap<String, Acc> = BTreeMap::new();

    for metrics in all_metrics {
        for proc_node in &metrics.processes {
            if proc_node.category != ProcessCategory::Mcp {
                continue;
            }
            let sig = normalize_mcp_signature(&proc_node.command, &proc_node.name);
            let entry = groups.entry(sig).or_insert_with(|| Acc {
                count: 0,
                total_rss: 0,
                worktree_ids: BTreeSet::new(),
            });
            entry.count += 1;
            entry.total_rss = entry.total_rss.saturating_add(proc_node.rss_bytes);
            entry.worktree_ids.insert(metrics.worktree_id.clone());
        }
    }

    let duplicate_mcp_groups = groups
        .into_iter()
        .filter(|(_, acc)| acc.count >= 2)
        .map(|(sig, acc)| {
            let wasted = acc
                .total_rss
                .saturating_sub(acc.total_rss / (acc.count as u64));
            McpDuplicateGroup {
                server_signature: sig,
                instance_count: acc.count,
                total_rss_bytes: acc.total_rss,
                wasted_rss_bytes: wasted,
                worktree_ids: acc.worktree_ids.into_iter().collect(),
            }
        })
        .collect();

    GlobalMemorySummary {
        daemon_rss_bytes,
        total_worktrees_rss_bytes,
        duplicate_mcp_groups,
        sampled_at: now_ms(),
    }
}

/// 获取本机当前已监听的 TCP 端口集合（用于端口分配冲突避让，零子进程开销）
pub fn list_all_listening_tcp_ports() -> BTreeSet<u16> {
    let mut ports = BTreeSet::new();
    for p in list_all_basic_processes() {
        for port in platform::pid_listening_tcp_ports(p.pid) {
            ports.insert(port);
        }
    }
    ports
}

// ==================== 平台底层系统调用实现 ====================

#[cfg(target_os = "macos")]
mod platform {
    use super::RawProcBasic;
    use std::collections::BTreeSet;
    use std::ffi::CStr;
    use std::mem::size_of;

    const PROC_PIDLISTFDS: libc::c_int = 1;
    const PROC_PIDTBSDINFO: libc::c_int = 3;
    const PROC_PIDTASKINFO: libc::c_int = 4;
    const PROC_PIDFDSOCKETINFO: libc::c_int = 3;
    const PROX_FDTYPE_SOCKET: u32 = 2;
    const SOCKINFO_TCP: i32 = 2;
    const TSI_S_LISTEN: i32 = 1;

    /// 与 macOS `<sys/proc_info.h>` 中的 `struct proc_bsdinfo` 字节级精确对齐
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct ProcBsdInfo {
        pbi_flags: u32,
        pbi_status: u32,
        pbi_xstatus: u32,
        pbi_pid: u32,
        pbi_ppid: u32,
        pbi_uid: u32,
        pbi_gid: u32,
        pbi_ruid: u32,
        pbi_rgid: u32,
        pbi_svuid: u32,
        pbi_svgid: u32,
        rfu_1: u32,
        pbi_comm: [u8; 16],
        pbi_name: [u8; 32],
        pbi_nfiles: u32,
        pbi_pgid: u32,
        pbi_pjobc: u32,
        e_tdev: u32,
        e_tpgid: u32,
        pbi_nice: i32,
        pbi_start_tvsec: u64,
        pbi_start_tvusec: u64,
    }

    /// 与 macOS `<sys/proc_info.h>` 中的 `struct proc_taskinfo` 字节级精确对齐
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct ProcTaskInfo {
        pti_virtual_size: u64,
        pti_resident_size: u64,
        pti_total_user: u64,
        pti_total_system: u64,
        pti_threads_user: u64,
        pti_threads_system: u64,
        pti_policy: i32,
        pti_faults: i32,
        pti_pageins: i32,
        pti_cow_faults: i32,
        pti_messages_sent: i32,
        pti_messages_received: i32,
        pti_syscalls_mach: i32,
        pti_syscalls_unix: i32,
        pti_csw: i32,
        pti_threadnum: i32,
        pti_numrunning: i32,
        pti_priority: i32,
    }

    /// 与 macOS `<sys/proc_info.h>` 中的 `struct proc_fdinfo` 对齐
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct ProcFdInfo {
        proc_fd: i32,
        proc_fdtype: u32,
    }

    // 编译期校验与 macOS SDK 头文件的结构体尺寸一致
    const _: () = assert!(size_of::<ProcBsdInfo>() == 136);
    const _: () = assert!(size_of::<ProcTaskInfo>() == 96);
    const _: () = assert!(size_of::<ProcFdInfo>() == 8);

    /// `struct socket_fdinfo` 固定 792 字节及其关键字段偏移（来自 SDK 验证）
    const SOCKET_FDINFO_SIZE: usize = 792;
    const OFF_SOI_KIND: usize = 256;
    const OFF_INSI_LPORT: usize = 268;
    const OFF_TCPSI_STATE: usize = 344;

    extern "C" {
        fn proc_listallpids(buffer: *mut libc::c_void, buffersize: libc::c_int) -> libc::c_int;
        fn proc_pidinfo(
            pid: libc::c_int,
            flavor: libc::c_int,
            arg: u64,
            buffer: *mut libc::c_void,
            buffersize: libc::c_int,
        ) -> libc::c_int;
        fn proc_pidfdinfo(
            pid: libc::c_int,
            fd: libc::c_int,
            flavor: libc::c_int,
            buffer: *mut libc::c_void,
            buffersize: libc::c_int,
        ) -> libc::c_int;
    }

    fn read_c_bytes(bytes: &[u8]) -> String {
        let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
        String::from_utf8_lossy(&bytes[..end]).trim().to_string()
    }

    fn read_bsd_info(pid: u32) -> Option<ProcBsdInfo> {
        let mut info: ProcBsdInfo = unsafe { std::mem::zeroed() };
        let ret = unsafe {
            proc_pidinfo(
                pid as libc::c_int,
                PROC_PIDTBSDINFO,
                0,
                (&mut info as *mut ProcBsdInfo).cast::<libc::c_void>(),
                size_of::<ProcBsdInfo>() as libc::c_int,
            )
        };
        if ret == size_of::<ProcBsdInfo>() as libc::c_int {
            Some(info)
        } else {
            None
        }
    }

    pub fn is_pid_alive(pid: u32) -> bool {
        if pid == 0 {
            return false;
        }
        // `pbi_status == 5` 表示 macOS SZOMB（僵尸状态）
        if let Some(info) = read_bsd_info(pid) {
            return info.pbi_status != 5;
        }
        false
    }

    pub fn list_all_basic_processes() -> Vec<RawProcBasic> {
        let cap_bytes = unsafe { proc_listallpids(std::ptr::null_mut(), 0) };
        if cap_bytes <= 0 {
            return Vec::new();
        }
        // 多预留一些槽位避免并发新增进程截断
        let count_hint = (cap_bytes as usize) / size_of::<libc::pid_t>() + 64;
        let mut pids = vec![0 as libc::pid_t; count_hint];
        let actual_bytes = unsafe {
            proc_listallpids(
                pids.as_mut_ptr().cast::<libc::c_void>(),
                (pids.len() * size_of::<libc::pid_t>()) as libc::c_int,
            )
        };
        if actual_bytes <= 0 {
            return Vec::new();
        }
        let actual_count =
            ((actual_bytes as usize) / size_of::<libc::pid_t>()).min(pids.len());

        let mut result = Vec::with_capacity(actual_count);
        for &raw_pid in &pids[..actual_count] {
            if raw_pid <= 0 {
                continue;
            }
            let pid = raw_pid as u32;
            if let Some(bsd) = read_bsd_info(pid) {
                // 跳过僵尸进程
                if bsd.pbi_status == 5 {
                    continue;
                }
                let long_name = read_c_bytes(&bsd.pbi_name);
                let comm = read_c_bytes(&bsd.pbi_comm);
                let name = if !long_name.is_empty() {
                    long_name
                } else {
                    comm
                };
                result.push(RawProcBasic {
                    pid,
                    ppid: bsd.pbi_ppid,
                    pgid: bsd.pbi_pgid as i32,
                    name,
                });
            }
        }
        result
    }

    pub fn pid_rss_bytes(pid: u32) -> Option<u64> {
        let mut info: ProcTaskInfo = unsafe { std::mem::zeroed() };
        let ret = unsafe {
            proc_pidinfo(
                pid as libc::c_int,
                PROC_PIDTASKINFO,
                0,
                (&mut info as *mut ProcTaskInfo).cast::<libc::c_void>(),
                size_of::<ProcTaskInfo>() as libc::c_int,
            )
        };
        if ret == size_of::<ProcTaskInfo>() as libc::c_int {
            Some(info.pti_resident_size)
        } else {
            None
        }
    }

    /// 零子进程开销读取目标进程命令行参数（通过 `sysctl(CTL_KERN, KERN_PROCARGS2)`）
    pub fn pid_cmdline(pid: u32) -> Option<String> {
        let mut argmax: libc::c_int = 0;
        let mut size = size_of::<libc::c_int>();
        let mut mib_max = [libc::CTL_KERN, libc::KERN_ARGMAX];
        if unsafe {
            libc::sysctl(
                mib_max.as_mut_ptr(),
                2,
                (&mut argmax as *mut libc::c_int).cast::<libc::c_void>(),
                &mut size,
                std::ptr::null_mut(),
                0,
            )
        } != 0
            || argmax <= 0
        {
            argmax = 262_144;
        }

        let mut buf_len = argmax as usize;
        let mut buf = vec![0u8; buf_len];
        let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid as libc::c_int];
        let rc = unsafe {
            libc::sysctl(
                mib.as_mut_ptr(),
                3,
                buf.as_mut_ptr().cast::<libc::c_void>(),
                &mut buf_len,
                std::ptr::null_mut(),
                0,
            )
        };
        if rc != 0 || buf_len < size_of::<libc::c_int>() {
            return None;
        }
        buf.truncate(buf_len);

        let argc = i32::from_ne_bytes([buf[0], buf[1], buf[2], buf[3]]).max(0) as usize;
        let mut pos = size_of::<libc::c_int>();

        // 跳过 exec_path 与随后的填充 NUL 字节
        while pos < buf.len() && buf[pos] != 0 {
            pos += 1;
        }
        while pos < buf.len() && buf[pos] == 0 {
            pos += 1;
        }

        let mut args = Vec::with_capacity(argc.min(32));
        for _ in 0..argc {
            if pos >= buf.len() {
                break;
            }
            let slice = &buf[pos..];
            let nul_rel = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
            if let Ok(cstr) = CStr::from_bytes_with_nul(&slice[..=(nul_rel.min(slice.len().saturating_sub(1)))]) {
                let s = cstr.to_string_lossy();
                if !s.is_empty() {
                    args.push(s.into_owned());
                }
            } else {
                let s = String::from_utf8_lossy(&slice[..nul_rel]);
                if !s.is_empty() {
                    args.push(s.into_owned());
                }
            }
            pos += nul_rel + 1;
        }

        if args.is_empty() {
            None
        } else {
            Some(args.join(" "))
        }
    }

    /// 零子进程开销探测进程当前处于 `LISTEN` 状态的 TCP 端口号
    pub fn pid_listening_tcp_ports(pid: u32) -> Vec<u16> {
        let cap_bytes = unsafe {
            proc_pidinfo(
                pid as libc::c_int,
                PROC_PIDLISTFDS,
                0,
                std::ptr::null_mut(),
                0,
            )
        };
        if cap_bytes <= 0 {
            return Vec::new();
        }
        let fd_count = (cap_bytes as usize) / size_of::<ProcFdInfo>() + 8;
        let mut fds = vec![
            ProcFdInfo {
                proc_fd: 0,
                proc_fdtype: 0
            };
            fd_count
        ];
        let actual_bytes = unsafe {
            proc_pidinfo(
                pid as libc::c_int,
                PROC_PIDLISTFDS,
                0,
                fds.as_mut_ptr().cast::<libc::c_void>(),
                (fds.len() * size_of::<ProcFdInfo>()) as libc::c_int,
            )
        };
        if actual_bytes <= 0 {
            return Vec::new();
        }
        let actual_count =
            ((actual_bytes as usize) / size_of::<ProcFdInfo>()).min(fds.len());

        let mut ports = BTreeSet::new();
        let mut sock_buf = [0u8; SOCKET_FDINFO_SIZE];

        for fd_info in &fds[..actual_count] {
            if fd_info.proc_fdtype != PROX_FDTYPE_SOCKET {
                continue;
            }
            sock_buf.fill(0);
            let r = unsafe {
                proc_pidfdinfo(
                    pid as libc::c_int,
                    fd_info.proc_fd,
                    PROC_PIDFDSOCKETINFO,
                    sock_buf.as_mut_ptr().cast::<libc::c_void>(),
                    SOCKET_FDINFO_SIZE as libc::c_int,
                )
            };
            if r as usize != SOCKET_FDINFO_SIZE {
                continue;
            }

            let soi_kind = i32::from_ne_bytes([
                sock_buf[OFF_SOI_KIND],
                sock_buf[OFF_SOI_KIND + 1],
                sock_buf[OFF_SOI_KIND + 2],
                sock_buf[OFF_SOI_KIND + 3],
            ]);
            if soi_kind != SOCKINFO_TCP {
                continue;
            }

            let tcpsi_state = i32::from_ne_bytes([
                sock_buf[OFF_TCPSI_STATE],
                sock_buf[OFF_TCPSI_STATE + 1],
                sock_buf[OFF_TCPSI_STATE + 2],
                sock_buf[OFF_TCPSI_STATE + 3],
            ]);
            if tcpsi_state != TSI_S_LISTEN {
                continue;
            }

            let raw_lport = i32::from_ne_bytes([
                sock_buf[OFF_INSI_LPORT],
                sock_buf[OFF_INSI_LPORT + 1],
                sock_buf[OFF_INSI_LPORT + 2],
                sock_buf[OFF_INSI_LPORT + 3],
            ]);
            let port = u16::from_be(raw_lport as u16);
            if port > 0 {
                ports.insert(port);
            }
        }

        ports.into_iter().collect()
    }
}

#[cfg(not(target_os = "macos"))]
mod platform {
    use super::RawProcBasic;
    use std::collections::{BTreeSet, HashMap};
    use std::fs;

    pub fn is_pid_alive(pid: u32) -> bool {
        if pid == 0 {
            return false;
        }
        let stat_path = format!("/proc/{pid}/stat");
        if let Ok(content) = fs::read_to_string(stat_path) {
            if let Some(rparen) = content.rfind(')') {
                let rest = content[rparen + 1..].trim_start();
                if let Some(state_ch) = rest.chars().next() {
                    return state_ch != 'Z';
                }
            }
            return true;
        }
        false
    }

    pub fn list_all_basic_processes() -> Vec<RawProcBasic> {
        let Ok(entries) = fs::read_dir("/proc") else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for entry in entries.flatten() {
            let fname = entry.file_name();
            let Ok(pid) = fname.to_string_lossy().parse::<u32>() else {
                continue;
            };
            let Ok(stat) = fs::read_to_string(format!("/proc/{pid}/stat")) else {
                continue;
            };
            let Some(lparen) = stat.find('(') else {
                continue;
            };
            let Some(rparen) = stat.rfind(')') else {
                continue;
            };
            let name = stat[lparen + 1..rparen].to_string();
            let fields: Vec<&str> = stat[rparen + 1..].split_whitespace().collect();
            if fields.len() < 3 {
                continue;
            }
            if fields[0] == "Z" {
                continue;
            }
            let ppid = fields[1].parse::<u32>().unwrap_or(0);
            let pgid = fields[2].parse::<i32>().unwrap_or(0);
            out.push(RawProcBasic {
                pid,
                ppid,
                pgid,
                name,
            });
        }
        out
    }

    pub fn pid_rss_bytes(pid: u32) -> Option<u64> {
        let status = fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
        for line in status.lines() {
            if let Some(rest) = line.strip_prefix("VmRSS:") {
                let kb: u64 = rest.split_whitespace().next()?.parse().ok()?;
                return Some(kb * 1024);
            }
        }
        None
    }

    pub fn pid_cmdline(pid: u32) -> Option<String> {
        let raw = fs::read(format!("/proc/{pid}/cmdline")).ok()?;
        if raw.is_empty() {
            return None;
        }
        let parts: Vec<String> = raw
            .split(|&b| b == 0)
            .filter(|s| !s.is_empty())
            .map(|s| String::from_utf8_lossy(s).into_owned())
            .collect();
        if parts.is_empty() {
            None
        } else {
            Some(parts.join(" "))
        }
    }

    pub fn pid_listening_tcp_ports(pid: u32) -> Vec<u16> {
        let mut inode_to_port = HashMap::new();
        for proc_net in ["/proc/net/tcp", "/proc/net/tcp6"] {
            if let Ok(text) = fs::read_to_string(proc_net) {
                for line in text.lines().skip(1) {
                    let cols: Vec<&str> = line.split_whitespace().collect();
                    if cols.len() < 10 {
                        continue;
                    }
                    // Linux TCP_LISTEN 状态为 "0A"
                    if cols[3] != "0A" {
                        continue;
                    }
                    if let Some((_, hex_port)) = cols[1].split_once(':') {
                        if let Ok(port) = u16::from_str_radix(hex_port, 16) {
                            if let Ok(inode) = cols[9].parse::<u64>() {
                                inode_to_port.insert(inode, port);
                            }
                        }
                    }
                }
            }
        }

        let mut ports = BTreeSet::new();
        if let Ok(fds) = fs::read_dir(format!("/proc/{pid}/fd")) {
            for fd in fds.flatten() {
                if let Ok(link) = fs::read_link(fd.path()) {
                    let s = link.to_string_lossy();
                    if let Some(inner) = s.strip_prefix("socket:[").and_then(|v| v.strip_suffix(']')) {
                        if let Ok(inode) = inner.parse::<u64>() {
                            if let Some(&port) = inode_to_port.get(&inode) {
                                ports.insert(port);
                            }
                        }
                    }
                }
            }
        }
        ports.into_iter().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn test_detect_self_listening_port_and_rss() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("绑定测试端口失败");
        let port = listener.local_addr().expect("读取本地地址失败").port();
        let pid = std::process::id();

        let rss = pid_rss_bytes(pid).expect("读取自身 RSS 失败");
        assert!(rss > 0, "自身 RSS 应当大于 0");

        let ports = platform::pid_listening_tcp_ports(pid);
        assert!(
            ports.contains(&port),
            "未能从系统调用检测到本进程监听端口 {port}，实际检测列表: {ports:?}"
        );
        drop(listener);
    }
}
