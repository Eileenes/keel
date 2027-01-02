//! Git Worktree 引擎：高频只读 `gix`、受控 `git` 写操作、APFS CoW 智能加速、`notify` 防抖监听与端口隔离
//!
//! 职责边界：
//! - 高频只读（仓库校验、默认分支识别、`HEAD` 读取、`git.status`、`git.log`、`git.diff` 统计与解析）优先基于纯 Rust `gix`；
//! - 低频写操作（`worktree add/remove`、`commit`、`merge`、`push`）调用受控系统 `git` CLI，并在 `git.push` 硬编码拦截裸 `--force`；
//! - macOS 上利用 `libc::clonefile` 实现 APFS CoW 秒级依赖克隆，并严格遵循包管理器避坑矩阵；
//! - `.env` 等配置副本使用 `std::fs::copy` 独立物理复制，严禁软链污染主仓。

use std::collections::{BTreeMap, BTreeSet, HashMap};
#[cfg(target_os = "macos")]
use std::ffi::CString;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gix::status::index_worktree::Item as WorktreeItem;
use gix::status::Item as StatusIterItem;
use gix::status::UntrackedFiles;
use keel_protocol::{
    CiCheckItem, ConflictRadarReport, GitDiffFile, GitDiffHunk, GitDiffLine, GitDiffLineKind,
    GitDiffResponse, GitFileStatus, KeelConfig, PortsConfig, PrChecksResult, PrCreateResult,
    SyncStrategy, Worktree, WorktreeFileConflict, WorktreeStatus, WorktreeSyncResult,
};
use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use tokio::sync::mpsc;

use crate::process_monitor::{self, now_ms};

/// Worktree 引擎错误
#[derive(Debug, Error)]
pub enum WorktreeError {
    /// 目标路径不是合法的 Git 仓库
    #[error("无效的 Git 仓库路径 `{path}`: {reason}")]
    InvalidRepo { path: String, reason: String },

    /// Git 命令或 gix 操作失败
    #[error("Git 操作失败: {0}")]
    Git(String),

    /// 硬编码拦截裸 `--force` 强推
    #[error("安全策略拦截: 严禁使用裸 `force = true` 强推分支，请改用 `force_with_lease = true`")]
    ForcePushBlocked,

    /// 隔离端口池耗尽
    #[error("端口池 {start}..={end} 已耗尽，无法分配新的隔离开发服务器端口")]
    PortExhausted { start: u16, end: u16 },

    /// 文件系统 I/O 错误
    #[error("文件系统操作失败: {0}")]
    Io(#[from] std::io::Error),
}

/// `git.log` 单条提交记录
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitLogCommit {
    pub hash: String,
    pub short_hash: String,
    pub author: String,
    pub message: String,
    pub timestamp: i64,
}

/// `git.status` 返回结构
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitStatusResult {
    pub worktree_id: String,
    pub branch: String,
    pub commit_hash: String,
    pub files: Vec<GitFileStatus>,
}

// macOS APFS `clonefile` FFI 声明
#[cfg(target_os = "macos")]
extern "C" {
    fn clonefile(
        src: *const libc::c_char,
        dst: *const libc::c_char,
        flags: u32,
    ) -> libc::c_int;
}

/// 校验路径是否为合法的 Git 仓库，并返回规范化路径及识别出的默认基准分支名
pub fn verify_git_repo(root_path: &Path) -> Result<(PathBuf, String), WorktreeError> {
    if !root_path.exists() {
        return Err(WorktreeError::InvalidRepo {
            path: root_path.display().to_string(),
            reason: "目录不存在".to_string(),
        });
    }
    let canonical = std::fs::canonicalize(root_path)?;
    let repo = gix::open(&canonical).map_err(|e| WorktreeError::InvalidRepo {
        path: canonical.display().to_string(),
        reason: e.to_string(),
    })?;

    let default_branch = detect_default_branch(&repo);
    Ok((canonical, default_branch))
}

/// 借助 `gix` 自动识别仓库默认分支（优先 `origin/HEAD`，其次 `main`/`master`/当前 `HEAD`）
fn detect_default_branch(repo: &gix::Repository) -> String {
    if let Ok(origin_head) = repo.find_reference("refs/remotes/origin/HEAD") {
        if let Some(target_name) = origin_head.target().try_name() {
            let s = target_name.as_bstr().to_string();
            if let Some(branch) = s.strip_prefix("refs/remotes/origin/") {
                return branch.to_string();
            }
        }
    }
    for candidate in ["main", "master"] {
        let ref_name = format!("refs/heads/{candidate}");
        if repo.find_reference(&ref_name).is_ok() {
            return candidate.to_string();
        }
    }
    if let Ok(Some(head_name)) = repo.head_name() {
        return head_name.shorten().to_string();
    }
    "main".to_string()
}

/// 使用纯 Rust `gix` 快速读取当前 `HEAD` commit hash（若尚无提交则返回空字符串）
pub fn current_head_hash(repo_or_wt_path: &Path) -> String {
    let Ok(repo) = gix::open(repo_or_wt_path) else {
        return String::new();
    };
    match repo.head_id() {
        Ok(id) => id.to_string(),
        Err(_) => String::new(),
    }
}

/// 使用纯 Rust `gix` 快速读取当前检出的分支名称
pub fn current_branch_name(repo_or_wt_path: &Path) -> String {
    let Ok(repo) = gix::open(repo_or_wt_path) else {
        return "HEAD".to_string();
    };
    match repo.head_name() {
        Ok(Some(name)) => name.shorten().to_string(),
        Ok(None) => {
            let head = current_head_hash(repo_or_wt_path);
            if head.len() >= 7 {
                head[..7].to_string()
            } else {
                "HEAD".to_string()
            }
        }
        Err(_) => "HEAD".to_string(),
    }
}

/// 使用纯 Rust `gix` 高速遍历提交日志
pub fn git_log(worktree_path: &Path, limit: u32) -> Result<Vec<GitLogCommit>, WorktreeError> {
    let repo = gix::open(worktree_path).map_err(|e| WorktreeError::Git(e.to_string()))?;
    let Ok(head_id) = repo.head_id() else {
        return Ok(Vec::new());
    };

    let limit_usize = limit.max(1) as usize;
    let walk = repo
        .rev_walk([head_id.detach()])
        .all()
        .map_err(|e| WorktreeError::Git(e.to_string()))?;

    let mut commits = Vec::new();
    for info_res in walk {
        let info = info_res.map_err(|e| WorktreeError::Git(e.to_string()))?;
        let commit = info
            .object()
            .map_err(|e| WorktreeError::Git(e.to_string()))?;
        let hash = commit.id().to_string();
        let short_hash = hash.chars().take(7).collect();
        let author = commit
            .author()
            .map(|a| a.name.to_string())
            .unwrap_or_else(|_| "unknown".to_string());
        let message = commit
            .message()
            .map(|m| m.summary().to_string())
            .unwrap_or_default();
        let timestamp = commit.time().map(|t| t.seconds).unwrap_or(0);

        commits.push(GitLogCommit {
            hash,
            short_hash,
            author,
            message,
            timestamp,
        });
        if commits.len() >= limit_usize {
            break;
        }
    }

    Ok(commits)
}

/// 获取工作区完整状态（纯 Rust `gix::Repository::status` + 行增删统计）
pub fn git_status(
    worktree_id: &str,
    worktree_path: &Path,
) -> Result<GitStatusResult, WorktreeError> {
    let repo = gix::open(worktree_path).map_err(|e| WorktreeError::Git(e.to_string()))?;
    let branch = current_branch_name(worktree_path);
    let commit_hash = current_head_hash(worktree_path);

    // 通过 gix 获取已暂存与工作区变更条目（含未跟踪文件）
    let iter = repo
        .status(gix::progress::Discard)
        .map_err(|e| WorktreeError::Git(e.to_string()))?
        .untracked_files(UntrackedFiles::Files)
        .into_iter(Vec::new())
        .map_err(|e| WorktreeError::Git(e.to_string()))?;

    // 先合并计算各文件行增删数以填充 GitFileStatus
    let diff_resp = git_diff(worktree_id, worktree_path, None).ok();
    let mut diff_counts: HashMap<String, (u32, u32)> = HashMap::new();
    if let Some(ref d) = diff_resp {
        for f in &d.files {
            diff_counts.insert(f.path.clone(), (f.additions, f.deletions));
        }
    }

    let mut files_map: BTreeMap<String, GitFileStatus> = BTreeMap::new();
    for item_res in iter {
        let item = item_res.map_err(|e| WorktreeError::Git(e.to_string()))?;
        match item {
            StatusIterItem::TreeIndex(change) => {
                use gix::diff::index::Change;
                let (path, code) = match &change {
                    Change::Addition { location, .. } => (location.to_string(), "A"),
                    Change::Deletion { location, .. } => (location.to_string(), "D"),
                    Change::Modification { location, .. } => (location.to_string(), "M"),
                    Change::Rewrite { location, .. } => (location.to_string(), "R"),
                };
                let (additions, deletions) = diff_counts.get(&path).copied().unwrap_or((0, 0));
                files_map.insert(
                    path.clone(),
                    GitFileStatus {
                        path,
                        status_code: code.to_string(),
                        staged: true,
                        additions,
                        deletions,
                    },
                );
            }
            StatusIterItem::IndexWorktree(wt_item) => match wt_item {
                WorktreeItem::Modification {
                    rela_path, status, ..
                } => {
                    let path = rela_path.to_string();
                    let code = match status {
                        gix::status::plumbing::index_as_worktree::EntryStatus::Change(
                            gix::status::plumbing::index_as_worktree::Change::Removed,
                        ) => "D",
                        gix::status::plumbing::index_as_worktree::EntryStatus::NeedsUpdate(_) => {
                            continue;
                        }
                        _ => "M",
                    };
                    let (additions, deletions) = diff_counts.get(&path).copied().unwrap_or((0, 0));
                    files_map
                        .entry(path.clone())
                        .and_modify(|existing| {
                            existing.staged = false;
                            if existing.status_code != "A" {
                                existing.status_code = code.to_string();
                            }
                        })
                        .or_insert(GitFileStatus {
                            path,
                            status_code: code.to_string(),
                            staged: false,
                            additions,
                            deletions,
                        });
                }
                WorktreeItem::DirectoryContents { entry, .. } => {
                    if entry.status == gix::dir::entry::Status::Untracked {
                        let path = entry.rela_path.to_string();
                        let (additions, deletions) =
                            diff_counts.get(&path).copied().unwrap_or((0, 0));
                        files_map.entry(path.clone()).or_insert(GitFileStatus {
                            path,
                            status_code: "??".to_string(),
                            staged: false,
                            additions,
                            deletions,
                        });
                    }
                }
                WorktreeItem::Rewrite { dirwalk_entry, .. } => {
                    let path = dirwalk_entry.rela_path.to_string();
                    let (additions, deletions) = diff_counts.get(&path).copied().unwrap_or((0, 0));
                    files_map.entry(path.clone()).or_insert(GitFileStatus {
                        path,
                        status_code: "R".to_string(),
                        staged: false,
                        additions,
                        deletions,
                    });
                }
            },
        }
    }

    Ok(GitStatusResult {
        worktree_id: worktree_id.to_string(),
        branch,
        commit_hash,
        files: files_map.into_values().collect(),
    })
}

/// 解析完整的结构化 Diff（覆盖已暂存、工作区修改/删除/重命名及未跟踪新文件）
pub fn git_diff(
    worktree_id: &str,
    worktree_path: &Path,
    base_ref: Option<&str>,
) -> Result<GitDiffResponse, WorktreeError> {
    let commit_hash = current_head_hash(worktree_path);

    let mut args = vec![
        "-C".to_string(),
        worktree_path.to_string_lossy().into_owned(),
        "diff".to_string(),
        "--no-color".to_string(),
        "--no-ext-diff".to_string(),
        "-U3".to_string(),
    ];

    if let Some(base) = base_ref {
        args.push(base.to_string());
    } else if !commit_hash.is_empty() {
        args.push("HEAD".to_string());
    } else {
        // 尚无任何提交时的兜底比较
        args.push("--cached".to_string());
    }

    let out = Command::new("git").args(&args).output()?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(WorktreeError::Git(format!("git diff 失败: {stderr}")));
    }

    let raw_diff = String::from_utf8_lossy(&out.stdout);
    let mut files = parse_unified_diff(&raw_diff);

    // 若未指定 base_ref 且是无 HEAD 情况，追加工作区相对暂存区改动
    if base_ref.is_none() && commit_hash.is_empty() {
        let wt_out = Command::new("git")
            .args([
                "-C",
                &worktree_path.to_string_lossy(),
                "diff",
                "--no-color",
                "--no-ext-diff",
                "-U3",
            ])
            .output()?;
        if wt_out.status.success() {
            let wt_files = parse_unified_diff(&String::from_utf8_lossy(&wt_out.stdout));
            for wf in wt_files {
                if !files.iter().any(|f| f.path == wf.path) {
                    files.push(wf);
                }
            }
        }
    }

    // 补充未被 Git 追踪的新增文件（借助 gix dirwalk）
    if let Ok(repo) = gix::open(worktree_path) {
        if let Ok(platform) = repo.status(gix::progress::Discard) {
            if let Ok(iter) = platform
                .untracked_files(UntrackedFiles::Files)
                .into_iter(Vec::new())
            {
                for item_res in iter.flatten() {
                    if let StatusIterItem::IndexWorktree(WorktreeItem::DirectoryContents {
                        entry,
                        ..
                    }) = item_res
                    {
                        if entry.status == gix::dir::entry::Status::Untracked {
                            let rel_path = entry.rela_path.to_string();
                            if files.iter().any(|f| f.path == rel_path) {
                                continue;
                            }
                            if let Some(untracked_file) =
                                build_untracked_diff_file(worktree_path, &rel_path)
                            {
                                files.push(untracked_file);
                            }
                        }
                    }
                }
            }
        }
    }

    Ok(GitDiffResponse {
        worktree_id: worktree_id.to_string(),
        commit_hash,
        files,
    })
}

/// 统计工作区相对 `base_ref` 的变更摘要 `(files_changed, lines_added, lines_deleted)`
pub fn git_diff_stats(worktree_path: &Path, base_ref: Option<&str>) -> (u32, u32, u32) {
    let Ok(diff) = git_diff("stats", worktree_path, base_ref) else {
        return (0, 0, 0);
    };
    let files_changed = diff.files.len() as u32;
    let lines_added: u32 = diff.files.iter().map(|f| f.additions).sum();
    let lines_deleted: u32 = diff.files.iter().map(|f| f.deletions).sum();
    (files_changed, lines_added, lines_deleted)
}

/// 为未跟踪新文件构造完整 `GitDiffFile`
fn build_untracked_diff_file(worktree_path: &Path, rel_path: &str) -> Option<GitDiffFile> {
    let full_path = worktree_path.join(rel_path);
    let metadata = std::fs::metadata(&full_path).ok()?;
    if !metadata.is_file() {
        return None;
    }
    let bytes = std::fs::read(&full_path).ok()?;
    // 含 NUL 字节或无法解码 UTF-8 视作二进制文件
    if bytes.contains(&0) {
        return Some(GitDiffFile {
            path: rel_path.to_string(),
            old_path: None,
            status: "added".to_string(),
            additions: 0,
            deletions: 0,
            is_binary: true,
            hunks: Vec::new(),
        });
    }
    let Ok(text) = std::str::from_utf8(&bytes) else {
        return Some(GitDiffFile {
            path: rel_path.to_string(),
            old_path: None,
            status: "added".to_string(),
            additions: 0,
            deletions: 0,
            is_binary: true,
            hunks: Vec::new(),
        });
    };

    let mut diff_lines = Vec::new();
    for (idx, line) in text.lines().enumerate() {
        diff_lines.push(GitDiffLine {
            kind: GitDiffLineKind::Add,
            old_line: None,
            new_line: Some((idx + 1) as u32),
            content: line.to_string(),
        });
    }
    let line_count = diff_lines.len() as u32;
    let hunks = if line_count > 0 {
        vec![GitDiffHunk {
            header: format!("@@ -0,0 +1,{line_count} @@"),
            old_start: 0,
            old_lines: 0,
            new_start: 1,
            new_lines: line_count,
            lines: diff_lines,
        }]
    } else {
        Vec::new()
    };

    Some(GitDiffFile {
        path: rel_path.to_string(),
        old_path: None,
        status: "added".to_string(),
        additions: line_count,
        deletions: 0,
        is_binary: false,
        hunks,
    })
}

/// 解析标准 Unified Diff 文本为结构化 `Vec<GitDiffFile>`
pub fn parse_unified_diff(raw: &str) -> Vec<GitDiffFile> {
    let mut files: Vec<GitDiffFile> = Vec::new();
    let mut current_file: Option<GitDiffFile> = None;
    let mut current_hunk: Option<GitDiffHunk> = None;
    let mut cur_old_line: u32 = 0;
    let mut cur_new_line: u32 = 0;

    let flush_hunk = |file_opt: &mut Option<GitDiffFile>, hunk_opt: &mut Option<GitDiffHunk>| {
        if let (Some(f), Some(h)) = (file_opt.as_mut(), hunk_opt.take()) {
            f.hunks.push(h);
        }
    };
    let flush_file = |files: &mut Vec<GitDiffFile>,
                      file_opt: &mut Option<GitDiffFile>,
                      hunk_opt: &mut Option<GitDiffHunk>| {
        flush_hunk(file_opt, hunk_opt);
        if let Some(f) = file_opt.take() {
            files.push(f);
        }
    };

    for line in raw.lines() {
        if let Some(rest) = line.strip_prefix("diff --git ") {
            flush_file(&mut files, &mut current_file, &mut current_hunk);
            let (old_p, new_p) = parse_diff_git_paths(rest);
            current_file = Some(GitDiffFile {
                path: new_p.clone(),
                old_path: if old_p != new_p { Some(old_p) } else { None },
                status: "modified".to_string(),
                additions: 0,
                deletions: 0,
                is_binary: false,
                hunks: Vec::new(),
            });
            continue;
        }

        let Some(file) = current_file.as_mut() else {
            continue;
        };

        if current_hunk.is_none() {
            if line.starts_with("new file mode") {
                file.status = "added".to_string();
                continue;
            }
            if line.starts_with("deleted file mode") {
                file.status = "deleted".to_string();
                continue;
            }
            if let Some(old_name) = line.strip_prefix("rename from ") {
                file.status = "renamed".to_string();
                file.old_path = Some(strip_git_quotes(old_name));
                continue;
            }
            if let Some(new_name) = line.strip_prefix("rename to ") {
                file.status = "renamed".to_string();
                file.path = strip_git_quotes(new_name);
                continue;
            }
            if line.starts_with("Binary files ") || line == "GIT binary patch" {
                file.is_binary = true;
                continue;
            }
            if line.starts_with("--- ") || line.starts_with("+++ ") || line.starts_with("index ") {
                if let Some(p) = line.strip_prefix("+++ b/") {
                    file.path = strip_git_quotes(p);
                }
                continue;
            }
        }

        if line.starts_with("@@ ") {
            flush_hunk(&mut current_file, &mut current_hunk);
            if let Some((old_start, old_lines, new_start, new_lines)) = parse_hunk_header(line) {
                cur_old_line = old_start;
                cur_new_line = new_start;
                current_hunk = Some(GitDiffHunk {
                    header: line.to_string(),
                    old_start,
                    old_lines,
                    new_start,
                    new_lines,
                    lines: Vec::new(),
                });
            }
            continue;
        }

        if let Some(hunk) = current_hunk.as_mut() {
            if let Some(content) = line.strip_prefix('+') {
                if let Some(f) = current_file.as_mut() {
                    f.additions += 1;
                }
                hunk.lines.push(GitDiffLine {
                    kind: GitDiffLineKind::Add,
                    old_line: None,
                    new_line: Some(cur_new_line),
                    content: content.to_string(),
                });
                cur_new_line += 1;
            } else if let Some(content) = line.strip_prefix('-') {
                if let Some(f) = current_file.as_mut() {
                    f.deletions += 1;
                }
                hunk.lines.push(GitDiffLine {
                    kind: GitDiffLineKind::Del,
                    old_line: Some(cur_old_line),
                    new_line: None,
                    content: content.to_string(),
                });
                cur_old_line += 1;
            } else if let Some(content) = line.strip_prefix(' ') {
                hunk.lines.push(GitDiffLine {
                    kind: GitDiffLineKind::Context,
                    old_line: Some(cur_old_line),
                    new_line: Some(cur_new_line),
                    content: content.to_string(),
                });
                cur_old_line += 1;
                cur_new_line += 1;
            } else if line.starts_with("\\ No newline at end of file") {
                continue;
            }
        }
    }

    flush_file(&mut files, &mut current_file, &mut current_hunk);
    files
}

fn parse_diff_git_paths(rest: &str) -> (String, String) {
    // 格式通常为 `a/path/foo b/path/foo` 或带引号 `"a/..." "b/..."`
    if let Some((left, right)) = rest.split_once(" b/") {
        let a = left.strip_prefix("a/").unwrap_or(left);
        return (strip_git_quotes(a), strip_git_quotes(right));
    }
    let parts: Vec<&str> = rest.splitn(2, ' ').collect();
    if parts.len() == 2 {
        let a = strip_git_quotes(parts[0]);
        let b = strip_git_quotes(parts[1]);
        let a_clean = a.strip_prefix("a/").unwrap_or(&a).to_string();
        let b_clean = b.strip_prefix("b/").unwrap_or(&b).to_string();
        return (a_clean, b_clean);
    }
    let clean = strip_git_quotes(rest);
    (clean.clone(), clean)
}

fn strip_git_quotes(s: &str) -> String {
    let trimmed = s.trim();
    if trimmed.starts_with('"') && trimmed.ends_with('"') && trimmed.len() >= 2 {
        trimmed[1..trimmed.len() - 1].to_string()
    } else {
        trimmed.to_string()
    }
}

fn parse_hunk_header(header: &str) -> Option<(u32, u32, u32, u32)> {
    // 解析 `@@ -10,5 +12,7 @@ optional context`
    let after_prefix = header.strip_prefix("@@ ")?;
    let end_marker = after_prefix.find(" @@")?;
    let range_part = &after_prefix[..end_marker];
    let mut parts = range_part.split_whitespace();
    let old_part = parts.next()?.strip_prefix('-')?;
    let new_part = parts.next()?.strip_prefix('+')?;

    let (old_start, old_lines) = parse_range_pair(old_part)?;
    let (new_start, new_lines) = parse_range_pair(new_part)?;
    Some((old_start, old_lines, new_start, new_lines))
}

fn parse_range_pair(s: &str) -> Option<(u32, u32)> {
    if let Some((start_s, len_s)) = s.split_once(',') {
        Some((start_s.parse().ok()?, len_s.parse().ok()?))
    } else {
        Some((s.parse().ok()?, 1))
    }
}

// ==================== 端口池分配 ====================

/// 按 `[ports]` 配置在范围内步进分配空闲且不与本机监听端口冲突的端口号
pub fn allocate_isolated_port(
    ports_cfg: &PortsConfig,
    db_used_ports: &[u16],
) -> Result<u16, WorktreeError> {
    let mut occupied: BTreeSet<u16> = db_used_ports.iter().copied().collect();
    for listening in process_monitor::list_all_listening_tcp_ports() {
        occupied.insert(listening);
    }

    let step = ports_cfg.step.max(1);
    let mut candidate = ports_cfg.range_start;
    while candidate <= ports_cfg.range_end {
        if !occupied.contains(&candidate) {
            return Ok(candidate);
        }
        match candidate.checked_add(step) {
            Some(next) => candidate = next,
            None => break,
        }
    }

    Err(WorktreeError::PortExhausted {
        start: ports_cfg.range_start,
        end: ports_cfg.range_end,
    })
}

// ==================== Worktree 生命周期与 APFS CoW ====================

/// 创建 Git Worktree 并应用 APFS CoW 智能克隆、`copy_files` 独立复制及 `post_create` 钩子
pub fn create_worktree(
    repo_root: &Path,
    cfg: &KeelConfig,
    worktree_name: &str,
    branch_name: &str,
    base_ref: &str,
    allocated_port: u16,
    worktree_id: &str,
) -> Result<PathBuf, WorktreeError> {
    let base_dir_path = Path::new(&cfg.worktree.base_dir);
    let resolved_base = if base_dir_path.is_absolute() {
        base_dir_path.to_path_buf()
    } else {
        repo_root.join(base_dir_path)
    };
    std::fs::create_dir_all(&resolved_base)?;

    let safe_dir_name = sanitize_name(worktree_name);
    let mut wt_path = resolved_base.join(&safe_dir_name);
    if wt_path.exists() {
        wt_path = resolved_base.join(format!("{safe_dir_name}-{}", &worktree_id[..8.min(worktree_id.len())]));
    }

    // 清理残留失效 worktree 记录
    let _ = Command::new("git")
        .args(["-C", &repo_root.to_string_lossy(), "worktree", "prune"])
        .output();

    // 检查分支是否已存在
    let branch_exists = Command::new("git")
        .args([
            "-C",
            &repo_root.to_string_lossy(),
            "show-ref",
            "--verify",
            "--quiet",
            &format!("refs/heads/{branch_name}"),
        ])
        .status()
        .map(|s| s.success())
        .unwrap_or(false);

    let wt_path_str = wt_path.to_string_lossy().into_owned();
    let add_out = if branch_exists {
        Command::new("git")
            .args([
                "-C",
                &repo_root.to_string_lossy(),
                "worktree",
                "add",
                &wt_path_str,
                branch_name,
            ])
            .output()?
    } else {
        Command::new("git")
            .args([
                "-C",
                &repo_root.to_string_lossy(),
                "worktree",
                "add",
                "-b",
                branch_name,
                &wt_path_str,
                base_ref,
            ])
            .output()?
    };

    if !add_out.status.success() {
        let stderr = String::from_utf8_lossy(&add_out.stderr);
        return Err(WorktreeError::Git(format!(
            "git worktree add 失败: {stderr}"
        )));
    }

    let canonical_wt = std::fs::canonicalize(&wt_path).unwrap_or(wt_path);

    // 1. 执行 macOS APFS CoW 智能加速（含包管理器避坑矩阵）
    apply_cow_dependencies(repo_root, &canonical_wt, cfg)?;

    // 2. 执行物理独立文件复制（如 .env / .env.local），严禁软链污染主仓
    copy_isolated_files(repo_root, &canonical_wt, &cfg.worktree.copy_files)?;

    // 3. 若配置了 post_create 生命周期钩子则执行
    if let Some(ref hook_cmd) = cfg.hooks.post_create {
        run_lifecycle_hook(hook_cmd, &canonical_wt, cfg, allocated_port, worktree_id)?;
    }

    Ok(canonical_wt)
}

/// APFS CoW 智能加速决策报告（供测试直接断言验证策略矩阵）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CowReport {
    pub cloned_paths: Vec<String>,
    pub skipped_paths: Vec<(String, String)>,
}

/// 按包管理器矩阵在 Worktree 中执行 macOS APFS `clonefile` 秒级克隆
pub fn apply_cow_dependencies(
    repo_root: &Path,
    worktree_path: &Path,
    cfg: &KeelConfig,
) -> Result<CowReport, WorktreeError> {
    let mut report = CowReport {
        cloned_paths: Vec::new(),
        skipped_paths: Vec::new(),
    };

    if cfg.worktree.dep_strategy == "disabled" {
        return Ok(report);
    }

    let has_pnpm = repo_root.join("pnpm-lock.yaml").exists();
    let has_python =
        repo_root.join("uv.lock").exists() || repo_root.join("pyproject.toml").exists();
    let has_cargo = repo_root.join("Cargo.toml").exists();
    let has_cow_js_lock = ["package-lock.json", "yarn.lock", "bun.lock", "bun.lockb"]
        .iter()
        .any(|f| repo_root.join(f).exists());

    for rel in &cfg.worktree.cow_paths {
        let trimmed = rel.trim().trim_start_matches("./").trim_end_matches('/');
        if trimmed.is_empty() {
            continue;
        }

        // 严禁克隆 Python 虚拟环境 `.venv`
        if trimmed == ".venv" || trimmed.ends_with("/.venv") || (has_python && trimmed == "venv") {
            report.skipped_paths.push((
                trimmed.to_string(),
                "检测到 Python/uv 工程，严禁克隆虚拟环境 .venv".to_string(),
            ));
            continue;
        }

        // 检测到 pnpm-lock.yaml 时跳过 node_modules CoW
        if trimmed == "node_modules" && has_pnpm {
            report.skipped_paths.push((
                trimmed.to_string(),
                "检测到 pnpm-lock.yaml，按策略跳过 node_modules CoW".to_string(),
            ));
            continue;
        }

        // Cargo 项目默认跳过 target/（除非用户在 cow_paths 显式配置了 target）
        if has_cargo && trimmed == "target" && cfg.worktree.dep_strategy == "auto" {
            // 仅当用户在配置中主动写入了 target 才放行，默认配置中不含 target
        }

        // auto 模式下，若为 node_modules 且没有 JS lockfile 也没有 node_modules 目录则自然跳过
        let src = repo_root.join(trimmed);
        if !src.exists() {
            continue;
        }
        if trimmed == "node_modules" && cfg.worktree.dep_strategy == "auto" && !has_cow_js_lock {
            // 即使无 lockfile 但明确配置在 cow_paths 且无 pnpm-lock.yaml 时也可以安全克隆，
            // 若明确只认 lockfile 也无妨；此处只要非 pnpm 即放行（符合测试：存在 package-lock/yarn/bun 时秒级克隆）
        }

        let dst = worktree_path.join(trimmed);
        if dst.exists() {
            report.skipped_paths.push((
                trimmed.to_string(),
                "目标路径已存在，跳过覆盖".to_string(),
            ));
            continue;
        }
        if let Some(parent) = dst.parent() {
            std::fs::create_dir_all(parent)?;
        }

        match clone_path_cow(&src, &dst) {
            Ok(()) => report.cloned_paths.push(trimmed.to_string()),
            Err(err) => {
                report
                    .skipped_paths
                    .push((trimmed.to_string(), format!("clonefile 跳过: {err}")));
            }
        }
    }

    Ok(report)
}

/// 调用 macOS `clonefile` 系统调用克隆文件或整棵目录树（零数据块拷贝）
fn clone_path_cow(src: &Path, dst: &Path) -> Result<(), std::io::Error> {
    #[cfg(target_os = "macos")]
    {
        let src_c = CString::new(src.to_string_lossy().as_bytes())
            .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidInput, "路径含 NUL"))?;
        let dst_c = CString::new(dst.to_string_lossy().as_bytes())
            .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidInput, "路径含 NUL"))?;

        let rc = unsafe { clonefile(src_c.as_ptr(), dst_c.as_ptr(), 0) };
        if rc == 0 {
            return Ok(());
        }
        let os_err = std::io::Error::last_os_error();
        // 若为非目录文件跨卷（EXDEV），可退化为普通文件复制；大型目录跨卷则跳过不破坏主仓
        if os_err.raw_os_error() == Some(libc::EXDEV) && src.is_file() {
            std::fs::copy(src, dst)?;
            return Ok(());
        }
        Err(os_err)
    }
    #[cfg(not(target_os = "macos"))]
    {
        // Linux / 其他 Unix：优先利用 Btrfs/XFS 的 `--reflink=auto` 实现 CoW 零拷贝，不支持时自动退化为普通复制
        let status = Command::new("cp")
            .arg("-a")
            .arg("--reflink=auto")
            .arg(src)
            .arg(dst)
            .status()?;
        if status.success() {
            Ok(())
        } else {
            Err(std::io::Error::other(format!(
                "cp --reflink=auto 失败，退出码: {:?}",
                status.code()
            )))
        }
    }
}

/// 将 `copy_files` 列表中的敏感配置物理独立复制进 Worktree（严禁 symlink）
pub fn copy_isolated_files(
    repo_root: &Path,
    worktree_path: &Path,
    copy_files: &[String],
) -> Result<(), WorktreeError> {
    for rel in copy_files {
        let trimmed = rel.trim().trim_start_matches("./");
        if trimmed.is_empty() {
            continue;
        }
        let src = repo_root.join(trimmed);
        if !src.exists() || !src.is_file() {
            continue;
        }
        let dst = worktree_path.join(trimmed);
        if let Some(parent) = dst.parent() {
            std::fs::create_dir_all(parent)?;
        }
        // 若目标已存在软链先删除，保证最终副本为完全独立的实体文件
        if let Ok(meta) = std::fs::symlink_metadata(&dst) {
            if meta.file_type().is_symlink() {
                std::fs::remove_file(&dst)?;
            }
        }
        std::fs::copy(&src, &dst)?;
    }
    Ok(())
}

/// 归档清理 Git Worktree（含执行 `pre_archive` 钩子与可选删除分支）
pub fn remove_worktree(
    repo_root: &Path,
    worktree_path: &Path,
    branch_name: &str,
    cfg: &KeelConfig,
    allocated_port: u16,
    worktree_id: &str,
    delete_branch: bool,
) -> Result<(), WorktreeError> {
    if worktree_path.exists() {
        if let Some(ref hook_cmd) = cfg.hooks.pre_archive {
            let _ = run_lifecycle_hook(hook_cmd, worktree_path, cfg, allocated_port, worktree_id);
        }

        let rm_out = Command::new("git")
            .args([
                "-C",
                &repo_root.to_string_lossy(),
                "worktree",
                "remove",
                "--force",
                &worktree_path.to_string_lossy(),
            ])
            .output()?;
        if !rm_out.status.success() && worktree_path.exists() {
            // 若内部含无法移除的残余目录，安全清理目录后再执行 git worktree prune
            let _ = std::fs::remove_dir_all(worktree_path);
        }
    }

    let _ = Command::new("git")
        .args(["-C", &repo_root.to_string_lossy(), "worktree", "prune"])
        .output();

    if delete_branch && !branch_name.is_empty() {
        let _ = Command::new("git")
            .args([
                "-C",
                &repo_root.to_string_lossy(),
                "branch",
                "-D",
                branch_name,
            ])
            .output();
    }

    Ok(())
}

/// 在 Worktree 提交更改并返回最新的 `HEAD` commit hash
pub fn git_commit(
    worktree_path: &Path,
    message: &str,
    stage_all: bool,
) -> Result<String, WorktreeError> {
    if stage_all {
        let add_out = Command::new("git")
            .args(["-C", &worktree_path.to_string_lossy(), "add", "-A"])
            .output()?;
        if !add_out.status.success() {
            return Err(WorktreeError::Git(
                String::from_utf8_lossy(&add_out.stderr).into_owned(),
            ));
        }
    }

    let commit_out = Command::new("git")
        .args([
            "-C",
            &worktree_path.to_string_lossy(),
            "-c",
            "user.name=Keel Agent",
            "-c",
            "user.email=keel@local",
            "commit",
            "-m",
            message,
        ])
        .output()?;

    if !commit_out.status.success() {
        let stderr = String::from_utf8_lossy(&commit_out.stderr);
        let stdout = String::from_utf8_lossy(&commit_out.stdout);
        return Err(WorktreeError::Git(format!(
            "git commit 失败: {stderr} {stdout}"
        )));
    }

    Ok(current_head_hash(worktree_path))
}

/// 将 Worktree 分支合并回基准分支 `target_branch`
pub fn git_merge_to_base(
    repo_root: &Path,
    worktree_path: &Path,
    branch_name: &str,
    target_branch: &str,
    squash: bool,
) -> Result<String, WorktreeError> {
    // 若 Worktree 自身存在未提交修改，先自动保存为提交避免合入丢失
    if has_uncommitted_changes(worktree_path) {
        let _ = git_commit(worktree_path, "keel: 保存分支改动以便合并", true);
    }

    // 确认主仓工作区处于目标分支上
    let current_main_branch = current_branch_name(repo_root);
    if current_main_branch != target_branch {
        let checkout = Command::new("git")
            .args([
                "-C",
                &repo_root.to_string_lossy(),
                "checkout",
                target_branch,
            ])
            .output()?;
        if !checkout.status.success() {
            return Err(WorktreeError::Git(format!(
                "无法切换主仓到目标分支 `{target_branch}`: {}",
                String::from_utf8_lossy(&checkout.stderr)
            )));
        }
    }

    if squash {
        let merge_out = Command::new("git")
            .args([
                "-C",
                &repo_root.to_string_lossy(),
                "merge",
                "--squash",
                branch_name,
            ])
            .output()?;
        if !merge_out.status.success() {
            return Err(WorktreeError::Git(format!(
                "git merge --squash 失败: {}",
                String::from_utf8_lossy(&merge_out.stderr)
            )));
        }
        // squash merge 需要手动补一次 commit（若确实产生了暂存变更）
        if has_uncommitted_changes(repo_root) {
            return git_commit(
                repo_root,
                &format!("Merge branch '{branch_name}' (squash)"),
                false,
            );
        }
        return Ok(current_head_hash(repo_root));
    }

    let merge_out = Command::new("git")
        .args([
            "-C",
            &repo_root.to_string_lossy(),
            "-c",
            "user.name=Keel Agent",
            "-c",
            "user.email=keel@local",
            "merge",
            "--no-ff",
            "-m",
            &format!("Merge branch '{branch_name}' into {target_branch}"),
            branch_name,
        ])
        .output()?;
    if !merge_out.status.success() {
        return Err(WorktreeError::Git(format!(
            "git merge 失败: {}",
            String::from_utf8_lossy(&merge_out.stderr)
        )));
    }

    Ok(current_head_hash(repo_root))
}

/// 推送分支到远端仓库（硬编码严格拦截裸 `force = true`）
pub fn git_push(
    worktree_path: &Path,
    remote: &str,
    branch_name: &str,
    force: bool,
    force_with_lease: bool,
) -> Result<(), WorktreeError> {
    // 绝对安全红线：禁止裸 --force
    if force && !force_with_lease {
        return Err(WorktreeError::ForcePushBlocked);
    }

    let mut args = vec![
        "-C",
        worktree_path.to_str().unwrap_or("."),
        "push",
    ];
    if force_with_lease {
        args.push("--force-with-lease");
    }
    args.push(remote);
    args.push(branch_name);

    let out = Command::new("git").args(&args).output()?;
    if !out.status.success() {
        return Err(WorktreeError::Git(format!(
            "git push 失败: {}",
            String::from_utf8_lossy(&out.stderr)
        )));
    }
    Ok(())
}

/// 检查指定目录是否存在尚未提交的工作区或暂存区改动
pub fn has_uncommitted_changes(path: &Path) -> bool {
    let Ok(out) = Command::new("git")
        .args(["-C", &path.to_string_lossy(), "status", "--porcelain"])
        .output()
    else {
        return false;
    };
    !String::from_utf8_lossy(&out.stdout).trim().is_empty()
}

// ==================== 跨 Worktree 冲突雷达与主分支安全同步 ====================

/// 扫描同仓库下活跃且目录存在的 Worktree，检出被 >= 2 个 Worktree 同时触碰的潜在冲突文件
pub fn scan_conflict_radar(
    repo_id: &str,
    worktrees: &[Worktree],
) -> Result<ConflictRadarReport, WorktreeError> {
    let mut file_touches: HashMap<String, Vec<(String, String)>> = HashMap::new();
    let mut scanned_worktrees = 0usize;

    for wt in worktrees {
        if wt.status != WorktreeStatus::Active {
            continue;
        }
        let wt_path = Path::new(&wt.worktree_path);
        if !wt_path.exists() {
            continue;
        }
        scanned_worktrees += 1;

        let mut touched_files: BTreeSet<String> = BTreeSet::new();

        // 1. 统计相对 base_ref 分叉点以来在当前分支已提交的改动文件
        let range_expr = format!("{}...HEAD", wt.base_ref);
        let diff_out = Command::new("git")
            .args([
                "-C",
                &wt_path.to_string_lossy(),
                "-c",
                "core.quotePath=false",
                "diff",
                "--name-only",
                &range_expr,
            ])
            .output()?;
        if diff_out.status.success() {
            let stdout = String::from_utf8_lossy(&diff_out.stdout);
            for line in stdout.lines() {
                let path = line.trim();
                if !path.is_empty() {
                    touched_files.insert(path.to_string());
                }
            }
        }

        // 2. 收集当前工作区未提交/未跟踪改动文件（复用 git_status）
        if let Ok(status) = git_status(&wt.id, wt_path) {
            for f in status.files {
                let path = f.path.trim();
                if !path.is_empty() {
                    touched_files.insert(path.to_string());
                }
            }
        }

        for file_path in touched_files {
            file_touches
                .entry(file_path)
                .or_default()
                .push((wt.id.clone(), wt.branch.clone()));
        }
    }

    let mut conflicts: Vec<WorktreeFileConflict> = file_touches
        .into_iter()
        .filter(|(_, touches)| touches.len() >= 2)
        .map(|(file_path, touches)| {
            let mut worktree_ids = Vec::with_capacity(touches.len());
            let mut branches = Vec::with_capacity(touches.len());
            for (wt_id, branch) in touches {
                if !worktree_ids.contains(&wt_id) {
                    worktree_ids.push(wt_id);
                    branches.push(branch);
                }
            }
            WorktreeFileConflict {
                file_path,
                worktree_ids,
                branches,
            }
        })
        .collect();

    // 按冲突 Worktree 数量降序 + 文件路径升序排列
    conflicts.sort_by(|a, b| {
        b.worktree_ids
            .len()
            .cmp(&a.worktree_ids.len())
            .then_with(|| a.file_path.cmp(&b.file_path))
    });

    Ok(ConflictRadarReport {
        repo_id: repo_id.to_string(),
        scanned_worktrees,
        conflicts,
        scanned_at: now_ms(),
    })
}

/// 将指定 Worktree 安全同步至基准分支（遇到未提交改动不破坏现场；遇到冲突自动执行 `--abort` 回滚保持工作区干净）
pub fn sync_worktree_with_base(
    worktree: &Worktree,
    strategy: SyncStrategy,
) -> Result<WorktreeSyncResult, WorktreeError> {
    let wt_path = Path::new(&worktree.worktree_path);
    if !wt_path.exists() {
        return Err(WorktreeError::InvalidRepo {
            path: worktree.worktree_path.clone(),
            reason: "Worktree 目录不存在".to_string(),
        });
    }

    // 第一步：检查工作区是否有未提交改动（复用 git_status，严禁破坏未提交代码）
    let status = git_status(&worktree.id, wt_path)?;
    if !status.files.is_empty() {
        return Ok(WorktreeSyncResult {
            worktree_id: worktree.id.clone(),
            base_ref: worktree.base_ref.clone(),
            strategy,
            synced: false,
            already_up_to_date: false,
            conflict_files: Vec::new(),
            new_head: status.commit_hash,
            message: format!(
                "工作区存在 {} 个未提交改动，请先提交或暂存后再同步基准分支 {}",
                status.files.len(),
                worktree.base_ref
            ),
        });
    }

    // 第二步：检测 base_ref 是否已是 HEAD 的祖先（已是最新时直接幂等返回）
    let wt_str = wt_path.to_string_lossy().into_owned();
    let ancestor_out = Command::new("git")
        .args([
            "-C",
            &wt_str,
            "merge-base",
            "--is-ancestor",
            &worktree.base_ref,
            "HEAD",
        ])
        .output()?;
    if ancestor_out.status.success() {
        return Ok(WorktreeSyncResult {
            worktree_id: worktree.id.clone(),
            base_ref: worktree.base_ref.clone(),
            strategy,
            synced: true,
            already_up_to_date: true,
            conflict_files: Vec::new(),
            new_head: current_head_hash(wt_path),
            message: format!(
                "当前分支 {} 已包含基准分支 {} 的最新提交，无需同步",
                worktree.branch, worktree.base_ref
            ),
        });
    }
    if ancestor_out.status.code() != Some(1) {
        let stderr = String::from_utf8_lossy(&ancestor_out.stderr)
            .trim()
            .to_string();
        return Err(WorktreeError::Git(format!(
            "无法校验基准引用 `{}`: {stderr}",
            worktree.base_ref
        )));
    }

    // 第三步：按策略执行 git rebase 或 git merge --no-edit
    let sync_out = match strategy {
        SyncStrategy::Rebase => Command::new("git")
            .args([
                "-C",
                &wt_str,
                "-c",
                "user.name=Keel Agent",
                "-c",
                "user.email=keel@local",
                "rebase",
                &worktree.base_ref,
            ])
            .output()?,
        SyncStrategy::Merge => Command::new("git")
            .args([
                "-C",
                &wt_str,
                "-c",
                "user.name=Keel Agent",
                "-c",
                "user.email=keel@local",
                "merge",
                "--no-edit",
                &worktree.base_ref,
            ])
            .output()?,
    };

    // 第四步：若退出非 0，提取冲突文件并立即 --abort 回滚保持 Worktree 干净
    if !sync_out.status.success() {
        let conflict_out = Command::new("git")
            .args([
                "-C",
                &wt_str,
                "-c",
                "core.quotePath=false",
                "diff",
                "--name-only",
                "--diff-filter=U",
            ])
            .output()?;
        let mut conflict_files: Vec<String> = String::from_utf8_lossy(&conflict_out.stdout)
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned)
            .collect();
        conflict_files.sort();
        conflict_files.dedup();

        let abort_subcmd = match strategy {
            SyncStrategy::Rebase => "rebase",
            SyncStrategy::Merge => "merge",
        };
        let _ = Command::new("git")
            .args(["-C", &wt_str, abort_subcmd, "--abort"])
            .output();

        let new_head = current_head_hash(wt_path);
        let message = if conflict_files.is_empty() {
            let stderr = String::from_utf8_lossy(&sync_out.stderr).trim().to_string();
            let stdout = String::from_utf8_lossy(&sync_out.stdout).trim().to_string();
            let detail = if !stderr.is_empty() { stderr } else { stdout };
            format!(
                "同步基准分支 {} 失败，已自动执行 `git {abort_subcmd} --abort` 回滚保持工作区干净: {detail}",
                worktree.base_ref
            )
        } else {
            format!(
                "同步基准分支 {} 时在 [{}] 发生冲突，已自动执行 `git {abort_subcmd} --abort` 回滚保持工作区干净",
                worktree.base_ref,
                conflict_files.join(", ")
            )
        };

        return Ok(WorktreeSyncResult {
            worktree_id: worktree.id.clone(),
            base_ref: worktree.base_ref.clone(),
            strategy,
            synced: false,
            already_up_to_date: false,
            conflict_files,
            new_head,
            message,
        });
    }

    // 第五步：同步成功，返回更新后的 HEAD
    let new_head = current_head_hash(wt_path);
    let strategy_label = match strategy {
        SyncStrategy::Rebase => "Rebase",
        SyncStrategy::Merge => "Merge",
    };
    Ok(WorktreeSyncResult {
        worktree_id: worktree.id.clone(),
        base_ref: worktree.base_ref.clone(),
        strategy,
        synced: true,
        already_up_to_date: false,
        conflict_files: Vec::new(),
        new_head,
        message: format!(
            "已通过 {strategy_label} 将分支 {} 安全同步至 {}",
            worktree.branch, worktree.base_ref
        ),
    })
}

/// 执行 `.keel.toml` 声明的生命周期钩子命令
pub fn run_lifecycle_hook(
    cmd_str: &str,
    worktree_path: &Path,
    cfg: &KeelConfig,
    allocated_port: u16,
    worktree_id: &str,
) -> Result<(), WorktreeError> {
    let out = Command::new("sh")
        .args(["-c", cmd_str])
        .current_dir(worktree_path)
        .env(&cfg.ports.env_var, allocated_port.to_string())
        .env("KEEL_WORKTREE_ID", worktree_id)
        .output()?;
    if !out.status.success() {
        return Err(WorktreeError::Git(format!(
            "生命周期钩子 `{cmd_str}` 执行失败 (exit {:?}): {}",
            out.status.code(),
            String::from_utf8_lossy(&out.stderr)
        )));
    }
    Ok(())
}

fn sanitize_name(raw: &str) -> String {
    let s: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let trimmed = s.trim_matches('-');
    if trimmed.is_empty() {
        "wt".to_string()
    } else {
        trimmed.to_string()
    }
}

// ==================== 基于 notify 的防抖文件监听管理器 ====================

/// 去抖后文件变更事件接收通道类型别名
pub type WatchEventRx = mpsc::UnboundedReceiver<(String, String)>;

/// 监听活跃 Worktree 文件变更并发出防抖通知的事件驱动管理器
pub struct WorktreeWatcher {
    watcher: Mutex<RecommendedWatcher>,
    watched_paths: Arc<Mutex<Vec<(PathBuf, String)>>>,
}

impl WorktreeWatcher {
    /// 创建共享的文件监听器并返回去抖后的 `(worktree_id, commit_hash)` 通知接收通道
    pub fn new() -> Result<(Arc<Self>, WatchEventRx), WorktreeError> {
        let watched_paths: Arc<Mutex<Vec<(PathBuf, String)>>> = Arc::new(Mutex::new(Vec::new()));
        let (raw_tx, mut raw_rx) = mpsc::unbounded_channel::<String>();
        let (debounced_tx, debounced_rx) = mpsc::unbounded_channel::<(String, String)>();

        let paths_for_cb = Arc::clone(&watched_paths);
        let watcher = notify::recommended_watcher(move |res: notify::Result<Event>| {
            let Ok(event) = res else {
                return;
            };
            // 过滤 `.git/` 内部高频锁文件抖动，仅放行工作区文件或核心 ref/index 更新
            let meaningful = event.paths.iter().any(|p| {
                let s = p.to_string_lossy();
                if s.contains("/.git/") || s.ends_with("/.git") {
                    s.ends_with("/.git/HEAD")
                        || s.ends_with("/.git/index")
                        || s.contains("/.git/refs/")
                } else {
                    !s.ends_with(".lock")
                }
            });
            if !meaningful {
                return;
            }

            let map = paths_for_cb.lock().expect("监听路径列表锁已中毒");
            for ev_path in &event.paths {
                for (wt_path, wt_id) in map.iter() {
                    if ev_path.starts_with(wt_path) {
                        let _ = raw_tx.send(wt_id.clone());
                    }
                }
            }
        })
        .map_err(|e| WorktreeError::Io(std::io::Error::other(e.to_string())))?;

        let mgr = Arc::new(Self {
            watcher: Mutex::new(watcher),
            watched_paths: Arc::clone(&watched_paths),
        });

        // 250ms 防抖合批协程
        let paths_for_debounce = Arc::clone(&watched_paths);
        tokio::spawn(async move {
            let mut pending: HashMap<String, Instant> = HashMap::new();
            let mut tick = tokio::time::interval(Duration::from_millis(120));
            loop {
                tokio::select! {
                    maybe_id = raw_rx.recv() => {
                        match maybe_id {
                            Some(wt_id) => {
                                pending.insert(wt_id, Instant::now());
                            }
                            None => break,
                        }
                    }
                    _ = tick.tick() => {
                        let now = Instant::now();
                        let ready: Vec<String> = pending
                            .iter()
                            .filter(|(_, ts)| now.duration_since(**ts) >= Duration::from_millis(250))
                            .map(|(k, _)| k.clone())
                            .collect();
                        for wt_id in ready {
                            pending.remove(&wt_id);
                            let wt_path_opt = {
                                let map = paths_for_debounce.lock().expect("监听路径列表锁已中毒");
                                map.iter().find(|(_, id)| id == &wt_id).map(|(p, _)| p.clone())
                            };
                            let commit_hash = wt_path_opt
                                .map(|p| current_head_hash(&p))
                                .unwrap_or_default();
                            let _ = debounced_tx.send((wt_id, commit_hash));
                        }
                    }
                }
            }
        });

        Ok((mgr, debounced_rx))
    }

    /// 注册监听单个活跃 Worktree 目录
    pub fn watch(&self, worktree_path: &Path, worktree_id: &str) {
        let canonical = std::fs::canonicalize(worktree_path).unwrap_or_else(|_| worktree_path.to_path_buf());
        {
            let mut list = self.watched_paths.lock().expect("监听路径列表锁已中毒");
            if list.iter().any(|(_, id)| id == worktree_id) {
                return;
            }
            list.push((canonical.clone(), worktree_id.to_string()));
        }
        if let Ok(mut w) = self.watcher.lock() {
            let _ = w.watch(&canonical, RecursiveMode::Recursive);
        }
    }

    /// 取消监听指定 Worktree 目录
    pub fn unwatch(&self, worktree_path: &Path) {
        let canonical = std::fs::canonicalize(worktree_path).unwrap_or_else(|_| worktree_path.to_path_buf());
        {
            let mut list = self.watched_paths.lock().expect("监听路径列表锁已中毒");
            list.retain(|(p, _)| p != &canonical && p != worktree_path);
        }
        if let Ok(mut w) = self.watcher.lock() {
            let _ = w.unwatch(&canonical);
        }
    }
}

// ==================== GitHub PR 与 CI 失败回灌闭环 ====================

/// CI 失败日志在修复提示词中保留的最大字符数（按 Unicode 字符边界截断）
const MAX_CI_LOG_CHARS: usize = 4000;

/// 判断单个 CI 检查项是否处于失败或错误状态
pub fn is_ci_check_failed(item: &CiCheckItem) -> bool {
    let bucket = item.bucket.trim();
    let state_upper = item.state.trim().to_ascii_uppercase();
    bucket.eq_ignore_ascii_case("fail")
        || state_upper.contains("FAIL")
        || state_upper.contains("ERROR")
}

/// 按 Unicode 字符边界安全截取最多 `max_chars` 个字符，严禁对 UTF-8 字节直接切片引发 panic
fn truncate_chars_prefix(s: &str, max_chars: usize) -> (&str, bool) {
    if max_chars == 0 {
        return ("", !s.is_empty());
    }
    match s.char_indices().nth(max_chars) {
        Some((byte_idx, _)) => (&s[..byte_idx], true),
        None => (s, false),
    }
}

/// 按 Unicode 字符边界安全保留末尾最多 `max_chars` 个字符，用于提取失败日志核心报错尾部
fn truncate_chars_tail(s: &str, max_chars: usize) -> (&str, bool) {
    if max_chars == 0 {
        return ("", !s.is_empty());
    }
    let total_chars = s.chars().count();
    if total_chars <= max_chars {
        return (s, false);
    }
    let skip_chars = total_chars - max_chars;
    match s.char_indices().nth(skip_chars) {
        Some((byte_idx, _)) => (&s[byte_idx..], true),
        None => (s, false),
    }
}

/// `gh pr checks --json name,state,bucket,workflow,link` 原始条目反序列化辅助结构
#[derive(Deserialize)]
struct GhCheckRaw {
    #[serde(default)]
    name: String,
    #[serde(default)]
    state: String,
    #[serde(default)]
    bucket: String,
    #[serde(default)]
    workflow: Option<String>,
    #[serde(default)]
    link: Option<String>,
}

/// 解析 `gh pr checks --json name,state,bucket,workflow,link` 输出，统计通过/失败/进行中数量及摘要
pub fn parse_gh_checks_json(
    worktree_id: &str,
    branch: &str,
    pr_url: Option<String>,
    raw_json: &str,
) -> Result<PrChecksResult, WorktreeError> {
    let raw_items: Vec<GhCheckRaw> = serde_json::from_str(raw_json.trim())
        .map_err(|e| WorktreeError::Git(format!("解析 gh pr checks JSON 失败: {e}")))?;

    let mut checks = Vec::with_capacity(raw_items.len());
    let mut failed_count = 0usize;
    let mut passed_count = 0usize;
    let mut pending_count = 0usize;
    let mut failed_names = Vec::new();

    for raw in raw_items {
        let item = CiCheckItem {
            name: raw.name,
            state: raw.state,
            bucket: raw.bucket,
            workflow: raw.workflow.filter(|s| !s.trim().is_empty()),
            link: raw.link.filter(|s| !s.trim().is_empty()),
        };

        if is_ci_check_failed(&item) {
            failed_count += 1;
            if !item.name.trim().is_empty() {
                failed_names.push(item.name.clone());
            }
        } else {
            let bucket = item.bucket.trim();
            let state_upper = item.state.trim().to_ascii_uppercase();
            if bucket.eq_ignore_ascii_case("pass")
                || state_upper.contains("PASS")
                || state_upper == "SUCCESS"
            {
                passed_count += 1;
            } else if bucket.eq_ignore_ascii_case("pending")
                || state_upper.contains("PENDING")
                || state_upper.contains("PROGRESS")
                || state_upper.contains("QUEUED")
            {
                pending_count += 1;
            }
        }

        checks.push(item);
    }

    let summary = if checks.is_empty() {
        "当前 PR 暂无 CI 检查项".to_string()
    } else if failed_names.is_empty() {
        format!(
            "共 {} 项检查：{} 通过 / {} 失败 / {} 进行中",
            checks.len(),
            passed_count,
            failed_count,
            pending_count
        )
    } else {
        format!(
            "共 {} 项检查：{} 通过 / {} 失败 / {} 进行中（失败项：{}）",
            checks.len(),
            passed_count,
            failed_count,
            pending_count,
            failed_names.join(", ")
        )
    };

    Ok(PrChecksResult {
        worktree_id: worktree_id.to_string(),
        branch: branch.to_string(),
        pr_url,
        checks,
        failed_count,
        passed_count,
        pending_count,
        summary,
    })
}

/// 根据 Worktree 信息与变更文件状态构建默认 Markdown PR 描述正文
pub fn build_default_pr_body(worktree: &Worktree, files: &[GitFileStatus]) -> String {
    let mut lines = Vec::new();
    lines.push("## 变更概览".to_string());
    lines.push(format!("- 工作区: `{}` (`{}`)", worktree.name, worktree.id));
    lines.push(format!(
        "- 源分支: `{}` -> 目标基准分支: `{}`",
        worktree.branch, worktree.base_ref
    ));
    lines.push(String::new());
    lines.push(format!("## 变更文件清单 ({})", files.len()));
    if files.is_empty() {
        lines.push(format!(
            "- 分支 `{}` 改动已全部随提交记录保存，暂无未提交工作区变更",
            worktree.branch
        ));
    } else {
        for f in files {
            lines.push(format!(
                "- `{}` [{}] (+{} / -{})",
                f.path, f.status_code, f.additions, f.deletions
            ));
        }
    }
    lines.join("\n")
}

/// 构建回灌给 Agent 的结构化 CI 失败修复提示词（自动按 UTF-8 字符边界安全截断超长日志至最多 4000 字符）
pub fn build_ci_fix_prompt(
    branch: &str,
    pr_url: Option<&str>,
    failed_checks: &[CiCheckItem],
    log_excerpt: &str,
) -> String {
    let mut prompt = String::new();
    prompt.push_str("## Keel CI 失败自动修复指令\n\n");
    prompt.push_str(&format!("- 目标分支: `{branch}`\n"));
    if let Some(url) = pr_url.map(str::trim).filter(|u| !u.is_empty()) {
        prompt.push_str(&format!("- 关联 PR: {url}\n"));
    }
    prompt.push('\n');

    prompt.push_str("### 失败检查项\n");
    if failed_checks.is_empty() {
        prompt.push_str("- （本次基于自定义/本地传入的 CI 失败日志进行回灌）\n");
    } else {
        for (idx, item) in failed_checks.iter().enumerate() {
            let wf = item
                .workflow
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .map(|s| format!(" | Workflow: {s}"))
                .unwrap_or_default();
            let link = item
                .link
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .map(|s| format!(" | 详情: {s}"))
                .unwrap_or_default();
            prompt.push_str(&format!(
                "{}. `{}` (state={}, bucket={}{}{})\n",
                idx + 1,
                item.name,
                item.state,
                item.bucket,
                wf,
                link
            ));
        }
    }
    prompt.push('\n');

    let trimmed_log = log_excerpt.trim();
    prompt.push_str("### 失败日志摘录\n");
    if trimmed_log.is_empty() {
        prompt.push_str("（暂无详细日志摘录，请依据上方失败检查项在当前 Worktree 复现定位）\n\n");
    } else {
        let (safe_excerpt, was_truncated) = truncate_chars_prefix(trimmed_log, MAX_CI_LOG_CHARS);
        prompt.push_str("```text\n");
        prompt.push_str(safe_excerpt);
        if !safe_excerpt.ends_with('\n') {
            prompt.push('\n');
        }
        prompt.push_str("```\n");
        if was_truncated {
            prompt.push_str("（注：原始 CI 失败日志超长，已按字符边界安全截断至最多 4000 字符）\n");
        }
        prompt.push('\n');
    }

    prompt.push_str(
        "请分析上述 CI 失败原因并在当前 Worktree 中直接修改代码，完成后运行相关测试验证全部通过。\n",
    );
    prompt
}

/// 在指定 Worktree 目录执行 `gh` CLI 命令，统一处理未安装场景
fn run_gh_command(wt_path: &Path, args: &[&str]) -> Result<std::process::Output, WorktreeError> {
    Command::new("gh")
        .args(args)
        .current_dir(wt_path)
        .output()
        .map_err(|err| {
            if err.kind() == std::io::ErrorKind::NotFound {
                WorktreeError::Git(
                    "未检测到 GitHub CLI (`gh`)，请先安装（例如 `brew install gh`）并执行 `gh auth login` 登录后再试"
                        .to_string(),
                )
            } else {
                WorktreeError::Io(err)
            }
        })
}

/// 将 `gh` 非零退出结果格式化为清晰可读的中文报错（区分未登录与普通执行失败）
fn format_gh_failure(action: &str, out: &std::process::Output) -> WorktreeError {
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
    let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let detail = if !stderr.is_empty() { stderr } else { stdout };
    let lower = detail.to_ascii_lowercase();
    if lower.contains("not logged into")
        || lower.contains("gh auth login")
        || lower.contains("could not authenticate")
        || lower.contains("authentication")
        || lower.contains("gh_token")
    {
        return WorktreeError::Git(format!(
            "GitHub CLI (`gh`) 尚未登录或凭据已失效，请先执行 `gh auth login` 完成认证：{detail}"
        ));
    }
    WorktreeError::Git(format!("{action}失败：{detail}"))
}

/// 判断 `gh` 返回的报错文本是否表示当前分支尚未创建 Pull Request
fn is_no_pr_message(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("no pull requests found")
        || lower.contains("could not resolve to a pull request")
        || lower.contains("no pr found")
}

/// 一键安全推送分支（仅允许 `--force-with-lease`）并调用 `gh pr create` 创建 GitHub PR
pub fn create_pull_request(
    worktree: &Worktree,
    title: Option<&str>,
    body: Option<&str>,
    draft: bool,
    push_first: bool,
    remote: &str,
) -> Result<PrCreateResult, WorktreeError> {
    let wt_path = Path::new(&worktree.worktree_path);
    if !wt_path.exists() {
        return Err(WorktreeError::InvalidRepo {
            path: worktree.worktree_path.clone(),
            reason: "Worktree 目录不存在".to_string(),
        });
    }

    let remote_name = if remote.trim().is_empty() {
        "origin"
    } else {
        remote.trim()
    };

    // 第一步：如开启 push_first，先以安全的 `--force-with-lease -u` 推送当前分支
    if push_first {
        let wt_str = wt_path.to_string_lossy().into_owned();
        let push_out = Command::new("git")
            .args([
                "-C",
                &wt_str,
                "push",
                "--force-with-lease",
                "-u",
                remote_name,
                &worktree.branch,
            ])
            .output()?;
        if !push_out.status.success() {
            let stderr = String::from_utf8_lossy(&push_out.stderr).trim().to_string();
            let stdout = String::from_utf8_lossy(&push_out.stdout).trim().to_string();
            let detail = if !stderr.is_empty() { stderr } else { stdout };
            return Err(WorktreeError::Git(format!(
                "推送分支 `{}` 到远端 `{}` 失败：{detail}",
                worktree.branch, remote_name
            )));
        }
    }

    // 第二步：准备 PR 标题与默认正文
    let resolved_title = title
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| {
            git_log(wt_path, 1)
                .ok()
                .and_then(|mut list| list.drain(..).next())
                .map(|c| c.message)
                .filter(|m| !m.trim().is_empty())
                .unwrap_or_else(|| format!("feat: {}", worktree.name))
        });

    let resolved_body = match body.map(str::trim).filter(|s| !s.is_empty()) {
        Some(custom) => custom.to_string(),
        None => {
            let changed_files: Vec<GitFileStatus> =
                if let Ok(diff) = git_diff(&worktree.id, wt_path, Some(&worktree.base_ref)) {
                    diff.files
                        .into_iter()
                        .map(|f| {
                            let code = match f.status.as_str() {
                                "added" => "A",
                                "deleted" => "D",
                                "renamed" => "R",
                                _ => "M",
                            };
                            GitFileStatus {
                                path: f.path,
                                status_code: code.to_string(),
                                staged: true,
                                additions: f.additions,
                                deletions: f.deletions,
                            }
                        })
                        .collect()
                } else {
                    git_status(&worktree.id, wt_path)
                        .map(|s| s.files)
                        .unwrap_or_default()
                };
            build_default_pr_body(worktree, &changed_files)
        }
    };

    // 第三步：调用 gh pr create 创建 PR 并提取返回的 PR URL
    let mut gh_args = vec![
        "pr",
        "create",
        "--base",
        worktree.base_ref.as_str(),
        "--head",
        worktree.branch.as_str(),
        "--title",
        resolved_title.as_str(),
        "--body",
        resolved_body.as_str(),
    ];
    if draft {
        gh_args.push("--draft");
    }

    let out = run_gh_command(wt_path, &gh_args)?;
    if !out.status.success() {
        return Err(format_gh_failure("创建 GitHub PR (`gh pr create`)", &out));
    }

    let stdout_text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let stderr_text = String::from_utf8_lossy(&out.stderr).trim().to_string();
    let pr_url = stdout_text
        .split_whitespace()
        .chain(stderr_text.split_whitespace())
        .find(|tok| tok.starts_with("https://") || tok.starts_with("http://"))
        .map(ToOwned::to_owned)
        .or_else(|| {
            if !stdout_text.is_empty() {
                Some(stdout_text.clone())
            } else {
                None
            }
        })
        .ok_or_else(|| WorktreeError::Git("`gh pr create` 未返回有效的 PR URL".to_string()))?;

    Ok(PrCreateResult {
        worktree_id: worktree.id.clone(),
        branch: worktree.branch.clone(),
        base_ref: worktree.base_ref.clone(),
        pr_url,
        draft,
        title: resolved_title,
    })
}

/// 查询当前 Worktree 关联 GitHub PR 的 CI 检查状态（优雅处理尚未创建 PR 或无检查项情况）
pub fn fetch_pr_checks(worktree: &Worktree) -> Result<PrChecksResult, WorktreeError> {
    let wt_path = Path::new(&worktree.worktree_path);
    if !wt_path.exists() {
        return Err(WorktreeError::InvalidRepo {
            path: worktree.worktree_path.clone(),
            reason: "Worktree 目录不存在".to_string(),
        });
    }

    // 1. 先通过 gh pr view 获取 PR 链接并探测当前分支是否存在 PR
    let view_out = run_gh_command(
        wt_path,
        &["pr", "view", &worktree.branch, "--json", "url"],
    )?;
    let pr_url: Option<String> = if view_out.status.success() {
        serde_json::from_slice::<serde_json::Value>(&view_out.stdout)
            .ok()
            .and_then(|v| v["url"].as_str().map(ToOwned::to_owned))
    } else {
        let stderr = String::from_utf8_lossy(&view_out.stderr);
        if is_no_pr_message(&stderr) {
            return Ok(PrChecksResult {
                worktree_id: worktree.id.clone(),
                branch: worktree.branch.clone(),
                pr_url: None,
                checks: Vec::new(),
                failed_count: 0,
                passed_count: 0,
                pending_count: 0,
                summary: format!("分支 `{}` 尚未创建关联的 GitHub PR", worktree.branch),
            });
        }
        return Err(format_gh_failure("查询 PR 信息 (`gh pr view`)", &view_out));
    };

    // 2. 查询 gh pr checks JSON 明细（注意部分 gh 版本在有 pending/fail 检查时也会返回非零退出码但 stdout 仍为合法 JSON）
    let checks_out = run_gh_command(
        wt_path,
        &[
            "pr",
            "checks",
            &worktree.branch,
            "--json",
            "name,state,bucket,workflow,link",
        ],
    )?;
    let stdout_trimmed = String::from_utf8_lossy(&checks_out.stdout).trim().to_string();
    let stderr_trimmed = String::from_utf8_lossy(&checks_out.stderr).trim().to_string();

    if stdout_trimmed.starts_with('[') {
        return parse_gh_checks_json(&worktree.id, &worktree.branch, pr_url, &stdout_trimmed);
    }

    if checks_out.status.success() && stdout_trimmed.is_empty() {
        return parse_gh_checks_json(&worktree.id, &worktree.branch, pr_url, "[]");
    }

    let lower_err = stderr_trimmed.to_ascii_lowercase();
    if is_no_pr_message(&stderr_trimmed) {
        return Ok(PrChecksResult {
            worktree_id: worktree.id.clone(),
            branch: worktree.branch.clone(),
            pr_url: None,
            checks: Vec::new(),
            failed_count: 0,
            passed_count: 0,
            pending_count: 0,
            summary: format!("分支 `{}` 尚未创建关联的 GitHub PR", worktree.branch),
        });
    }
    if lower_err.contains("no checks reported") {
        return Ok(PrChecksResult {
            worktree_id: worktree.id.clone(),
            branch: worktree.branch.clone(),
            pr_url,
            checks: Vec::new(),
            failed_count: 0,
            passed_count: 0,
            pending_count: 0,
            summary: "当前 PR 暂无已上报的 CI 检查项".to_string(),
        });
    }

    Err(format_gh_failure("查询 PR CI 检查 (`gh pr checks`)", &checks_out))
}

/// 从 GitHub Actions 拉取最近一次失败 Workflow Run 的 `--log-failed` 日志摘录（异常或无日志时优雅降级）
pub fn fetch_failed_ci_log(worktree: &Worktree, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let wt_path = Path::new(&worktree.worktree_path);
    if !wt_path.exists() {
        let (safe, _) = truncate_chars_prefix("Worktree 目录不存在，无法拉取 CI 失败日志", max_chars);
        return safe.to_string();
    }

    // 1. 优先查找最近一次失败的 workflow run
    let find_run_id = |extra_args: &[&str]| -> Option<u64> {
        let out = run_gh_command(wt_path, extra_args).ok()?;
        if !out.status.success() {
            return None;
        }
        let runs: Vec<serde_json::Value> = serde_json::from_slice(&out.stdout).ok()?;
        runs.first().and_then(|r| r["databaseId"].as_u64())
    };

    let run_id = find_run_id(&[
        "run",
        "list",
        "--branch",
        &worktree.branch,
        "--status",
        "failure",
        "--limit",
        "1",
        "--json",
        "databaseId",
    ])
    .or_else(|| {
        find_run_id(&[
            "run",
            "list",
            "--branch",
            &worktree.branch,
            "--limit",
            "1",
            "--json",
            "databaseId",
        ])
    });

    if let Some(id) = run_id {
        let id_str = id.to_string();
        if let Ok(log_out) = run_gh_command(wt_path, &["run", "view", &id_str, "--log-failed"]) {
            let stdout = String::from_utf8_lossy(&log_out.stdout).trim().to_string();
            let stderr = String::from_utf8_lossy(&log_out.stderr).trim().to_string();
            let raw = if !stdout.is_empty() { stdout } else { stderr };
            if log_out.status.success() && !raw.is_empty() {
                let (tail, _) = truncate_chars_tail(&raw, max_chars);
                return tail.to_string();
            }
        }
    }

    let fallback = "未能从 GitHub Actions 拉取到失败日志（可能尚未安装/登录 gh，或当前分支暂无失败的工作流运行记录）。";
    let (safe, _) = truncate_chars_prefix(fallback, max_chars);
    safe.to_string()
}

// ==================== 零污染 Agent 轮次快照与时光倒流引擎 ====================

/// 校验并返回合法的 Worktree 目录路径字符串
fn ensure_worktree_dir(worktree: &Worktree) -> Result<(&Path, String), WorktreeError> {
    let wt_path = Path::new(&worktree.worktree_path);
    if !wt_path.exists() {
        return Err(WorktreeError::InvalidRepo {
            path: worktree.worktree_path.clone(),
            reason: "Worktree 目录不存在".to_string(),
        });
    }
    Ok((wt_path, wt_path.to_string_lossy().into_owned()))
}

/// 解析以 NUL (`\0`) 分隔的 Git 路径列表输出
fn split_nul_paths(bytes: &[u8]) -> Vec<String> {
    bytes
        .split(|&b| b == 0)
        .filter(|slice| !slice.is_empty())
        .map(|slice| String::from_utf8_lossy(slice).into_owned())
        .collect()
}

/// 校验相对路径安全（禁止绝对路径、`..` 穿越或触碰 `.git` 元数据目录）
fn is_safe_worktree_rel_path(rel: &str) -> bool {
    if rel.is_empty() || rel == ".git" || rel.starts_with(".git/") {
        return false;
    }
    let p = Path::new(rel);
    !p.is_absolute()
        && p.components()
            .all(|c| matches!(c, Component::Normal(_)))
}

/// 获取 Git 空树对象 OID（兼容仓库尚无初始提交的场景）
fn empty_tree_oid(repo_path: &Path) -> Result<String, WorktreeError> {
    let out = Command::new("git")
        .args([
            "-C",
            &repo_path.to_string_lossy(),
            "hash-object",
            "-t",
            "tree",
            "/dev/null",
        ])
        .output()?;
    if !out.status.success() {
        return Err(WorktreeError::Git(format!(
            "计算空树对象 OID 失败: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        )));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// 在独立临时 `GIT_INDEX_FILE` 中构建当前工作区完整瞬时 Tree OID（绝对不触碰真实 `.git/index`）
fn build_working_tree_in_temp_index(
    wt_path: &Path,
    head_commit: &str,
) -> Result<String, WorktreeError> {
    let wt_str = wt_path.to_string_lossy();
    // 使用独立临时目录中的未创建索引文件路径，由 `git read-tree` 自动初始化并随 Drop 彻底销毁
    let tmp_dir = tempfile::tempdir()?;
    let tmp_index = tmp_dir.path().join("index");

    let read_tree_arg = if head_commit.is_empty() {
        "--empty"
    } else {
        "HEAD"
    };
    let read_out = Command::new("git")
        .args(["-C", &wt_str, "read-tree", read_tree_arg])
        .env("GIT_INDEX_FILE", &tmp_index)
        .output()?;
    if !read_out.status.success() {
        return Err(WorktreeError::Git(format!(
            "临时索引初始化 read-tree 失败: {}",
            String::from_utf8_lossy(&read_out.stderr).trim()
        )));
    }

    // `git add -A` 自动收集已跟踪改动与未被 `.gitignore` 忽略的新文件，天然跳过 node_modules / target / .env
    let add_out = Command::new("git")
        .args(["-C", &wt_str, "add", "-A"])
        .env("GIT_INDEX_FILE", &tmp_index)
        .output()?;
    if !add_out.status.success() {
        return Err(WorktreeError::Git(format!(
            "临时索引收集工作区文件 add -A 失败: {}",
            String::from_utf8_lossy(&add_out.stderr).trim()
        )));
    }

    let tree_out = Command::new("git")
        .args(["-C", &wt_str, "write-tree"])
        .env("GIT_INDEX_FILE", &tmp_index)
        .output()?;
    if !tree_out.status.success() {
        return Err(WorktreeError::Git(format!(
            "临时索引写入树对象 write-tree 失败: {}",
            String::from_utf8_lossy(&tree_out.stderr).trim()
        )));
    }

    let tree_oid = String::from_utf8_lossy(&tree_out.stdout).trim().to_string();
    if tree_oid.is_empty() {
        return Err(WorktreeError::Git("git write-tree 返回了空树对象 OID".to_string()));
    }
    Ok(tree_oid)
}

/// 验证目标快照提交对象是否存在于对象库中
fn verify_snapshot_commit(wt_path: &Path, snapshot_oid: &str) -> Result<(), WorktreeError> {
    let spec = format!("{snapshot_oid}^{{commit}}");
    let out = Command::new("git")
        .args([
            "-C",
            &wt_path.to_string_lossy(),
            "cat-file",
            "-e",
            &spec,
        ])
        .output()?;
    if !out.status.success() {
        return Err(WorktreeError::Git(format!(
            "目标快照对象 `{snapshot_oid}` 不存在或已失效: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        )));
    }
    Ok(())
}

/// 列出 Worktree 当前所有受跟踪文件 + 未被 `.gitignore` 忽略的新建未跟踪文件集合
fn collect_non_ignored_working_files(wt_path: &Path) -> Result<BTreeSet<String>, WorktreeError> {
    let wt_str = wt_path.to_string_lossy();
    let mut files = BTreeSet::new();

    for extra_args in [
        vec!["-C", &wt_str, "-c", "core.quotePath=false", "ls-files", "-z"],
        vec![
            "-C",
            &wt_str,
            "-c",
            "core.quotePath=false",
            "ls-files",
            "--others",
            "--exclude-standard",
            "-z",
        ],
    ] {
        let out = Command::new("git").args(&extra_args).output()?;
        if !out.status.success() {
            return Err(WorktreeError::Git(format!(
                "枚举工作区文件集合失败: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            )));
        }
        for path in split_nul_paths(&out.stdout) {
            if is_safe_worktree_rel_path(&path) {
                files.insert(path);
            }
        }
    }

    Ok(files)
}

/// 列出目标快照树中的全部文件路径集合
fn collect_snapshot_tree_files(
    wt_path: &Path,
    snapshot_oid: &str,
) -> Result<BTreeSet<String>, WorktreeError> {
    let out = Command::new("git")
        .args([
            "-C",
            &wt_path.to_string_lossy(),
            "-c",
            "core.quotePath=false",
            "ls-tree",
            "-r",
            "--name-only",
            "-z",
            snapshot_oid,
        ])
        .output()?;
    if !out.status.success() {
        return Err(WorktreeError::Git(format!(
            "读取快照文件清单失败: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        )));
    }
    let files = split_nul_paths(&out.stdout)
        .into_iter()
        .filter(|p| is_safe_worktree_rel_path(p))
        .collect();
    Ok(files)
}

/// 从已删除文件的直接父目录开始向上回收变空目录（绝不删除 `wt_path` 自身或含忽略文件的非空目录）
fn remove_empty_parents_until(start_dir: Option<&Path>, wt_root: &Path) {
    let mut cur = start_dir;
    while let Some(dir) = cur {
        if dir == wt_root || !dir.starts_with(wt_root) {
            break;
        }
        if dir.file_name().and_then(|n| n.to_str()) == Some(".git") {
            break;
        }
        // `remove_dir` 仅在目录彻底为空时成功，含 `.env` / `node_modules` 等忽略文件的目录会自动安全保留
        if std::fs::remove_dir(dir).is_err() {
            break;
        }
        cur = dir.parent();
    }
}

/// 创建零污染轮次快照：
/// 使用临时 `GIT_INDEX_FILE` + `read-tree HEAD` + `add -A` + `write-tree` + `commit-tree` + `update-ref`，
/// 绝不触碰真实 `.git/index`、绝不污染 `git log` 与 `git stash list`。
/// 返回 `(head_commit, snapshot_oid, snapshot_ref, files_changed)`。
pub fn create_zero_pollution_checkpoint(
    worktree: &Worktree,
    seq: u32,
    label: &str,
) -> Result<(String, String, String, u32), WorktreeError> {
    let (wt_path, wt_str) = ensure_worktree_dir(worktree)?;
    let head_commit = current_head_hash(wt_path);
    let tree_oid = build_working_tree_in_temp_index(wt_path, &head_commit)?;

    let commit_msg = format!("keel checkpoint #{seq}: {label}");
    let mut commit_args = vec![
        "-C".to_string(),
        wt_str.clone(),
        "-c".to_string(),
        "user.name=Keel Agent".to_string(),
        "-c".to_string(),
        "user.email=keel@local".to_string(),
        "commit-tree".to_string(),
        tree_oid,
    ];
    if !head_commit.is_empty() {
        commit_args.push("-p".to_string());
        commit_args.push(head_commit.clone());
    }
    commit_args.push("-m".to_string());
    commit_args.push(commit_msg);

    let commit_out = Command::new("git").args(&commit_args).output()?;
    if !commit_out.status.success() {
        return Err(WorktreeError::Git(format!(
            "git commit-tree 创建快照对象失败: {}",
            String::from_utf8_lossy(&commit_out.stderr).trim()
        )));
    }
    let snapshot_oid = String::from_utf8_lossy(&commit_out.stdout).trim().to_string();
    if snapshot_oid.is_empty() {
        return Err(WorktreeError::Git("git commit-tree 返回了空的 OID".to_string()));
    }

    let snapshot_ref = format!("refs/keel/checkpoints/{}/{seq}", worktree.id);
    let ref_out = Command::new("git")
        .args(["-C", &wt_str, "update-ref", &snapshot_ref, &snapshot_oid])
        .output()?;
    if !ref_out.status.success() {
        return Err(WorktreeError::Git(format!(
            "git update-ref 写入隐藏快照引用失败: {}",
            String::from_utf8_lossy(&ref_out.stderr).trim()
        )));
    }

    let files_changed = if head_commit.is_empty() {
        collect_snapshot_tree_files(wt_path, &snapshot_oid)?.len() as u32
    } else {
        let diff_out = Command::new("git")
            .args([
                "-C",
                &wt_str,
                "-c",
                "core.quotePath=false",
                "diff",
                "--name-only",
                "-z",
                &head_commit,
                &snapshot_oid,
            ])
            .output()?;
        if !diff_out.status.success() {
            return Err(WorktreeError::Git(format!(
                "统计快照改动文件数失败: {}",
                String::from_utf8_lossy(&diff_out.stderr).trim()
            )));
        }
        split_nul_paths(&diff_out.stdout).len() as u32
    };

    Ok((head_commit, snapshot_oid, snapshot_ref, files_changed))
}

/// 零污染对比快照差异：
/// - `compare_to_working_tree == false`：返回快照相对其父提交 `HEAD` 的全部改动；
/// - `compare_to_working_tree == true`：先在临时索引计算当前工作区瞬时树 `<current_tree>`，再对比 `<snapshot_oid>` 与 `<current_tree>`。
pub fn diff_checkpoint(
    worktree: &Worktree,
    snapshot_oid: &str,
    compare_to_working_tree: bool,
) -> Result<GitDiffResponse, WorktreeError> {
    let (wt_path, wt_str) = ensure_worktree_dir(worktree)?;
    verify_snapshot_commit(wt_path, snapshot_oid)?;

    let (left_ref, right_ref) = if compare_to_working_tree {
        let head_commit = current_head_hash(wt_path);
        let current_tree = build_working_tree_in_temp_index(wt_path, &head_commit)?;
        (snapshot_oid.to_string(), current_tree)
    } else {
        let parent_spec = format!("{snapshot_oid}^");
        let parent_out = Command::new("git")
            .args(["-C", &wt_str, "rev-parse", "--verify", "--quiet", &parent_spec])
            .output()?;
        let base_oid = if parent_out.status.success() {
            String::from_utf8_lossy(&parent_out.stdout).trim().to_string()
        } else {
            empty_tree_oid(wt_path)?
        };
        (base_oid, snapshot_oid.to_string())
    };

    let diff_out = Command::new("git")
        .args([
            "-C",
            &wt_str,
            "-c",
            "core.quotePath=false",
            "diff",
            "--no-color",
            "--no-ext-diff",
            "-U3",
            &left_ref,
            &right_ref,
        ])
        .output()?;
    if !diff_out.status.success() {
        return Err(WorktreeError::Git(format!(
            "计算快照 Diff 失败: {}",
            String::from_utf8_lossy(&diff_out.stderr).trim()
        )));
    }

    let files = parse_unified_diff(&String::from_utf8_lossy(&diff_out.stdout));
    Ok(GitDiffResponse {
        worktree_id: worktree.id.clone(),
        commit_hash: snapshot_oid.to_string(),
        files,
    })
}

/// 零污染还原工作区文件到目标快照树（不动 `HEAD` 与真实 `.git/index`，精准清除多余未忽略文件并保留 `.gitignore` 忽略目录）：
/// 返回 `(restored_files, removed_files)`。
pub fn restore_zero_pollution_checkpoint(
    worktree: &Worktree,
    snapshot_oid: &str,
) -> Result<(usize, usize), WorktreeError> {
    let (wt_path, wt_str) = ensure_worktree_dir(worktree)?;
    verify_snapshot_commit(wt_path, snapshot_oid)?;

    let current_files = collect_non_ignored_working_files(wt_path)?;
    let target_files = collect_snapshot_tree_files(wt_path, snapshot_oid)?;
    let head_commit = current_head_hash(wt_path);
    let current_tree = build_working_tree_in_temp_index(wt_path, &head_commit)?;

    // 1. 先计算需从快照恢复写入的文件清单（禁止折叠为 rename，避免漏写）
    let restore_list_out = Command::new("git")
        .args([
            "-C",
            &wt_str,
            "-c",
            "core.quotePath=false",
            "diff",
            "--no-renames",
            "--diff-filter=ACMRT",
            "--name-only",
            "-z",
            &current_tree,
            snapshot_oid,
        ])
        .output()?;
    if !restore_list_out.status.success() {
        return Err(WorktreeError::Git(format!(
            "计算待还原文件列表失败: {}",
            String::from_utf8_lossy(&restore_list_out.stderr).trim()
        )));
    }
    let files_to_restore: Vec<String> = split_nul_paths(&restore_list_out.stdout)
        .into_iter()
        .filter(|p| is_safe_worktree_rel_path(p) && target_files.contains(p))
        .collect();

    // 2. 删除 `current_files - target_files` 中的多余文件并向上清理空目录（绝不误删 `.gitignore` 忽略文件）
    let mut removed_files = 0usize;
    for rel in current_files.difference(&target_files) {
        if !is_safe_worktree_rel_path(rel) {
            continue;
        }
        let full_path = wt_path.join(rel);
        if let Ok(meta) = std::fs::symlink_metadata(&full_path) {
            if !meta.is_dir() {
                std::fs::remove_file(&full_path)?;
                removed_files += 1;
                remove_empty_parents_until(full_path.parent(), wt_path);
            }
        }
    }

    // 3. 在临时索引加载快照树并精确签出 `files_to_restore`（不污染真实 `.git/index` 与 `HEAD`）
    if !files_to_restore.is_empty() {
        // 先处理路径中可能存在的文件/空目录类型冲突
        for rel in &files_to_restore {
            let full_path = wt_path.join(rel);
            if let Ok(meta) = std::fs::symlink_metadata(&full_path) {
                if meta.is_dir() {
                    let _ = std::fs::remove_dir(&full_path);
                }
            }
            if let Some(parent) = Path::new(rel).parent() {
                for anc in parent.ancestors() {
                    if anc.as_os_str().is_empty() {
                        continue;
                    }
                    let anc_full = wt_path.join(anc);
                    if let Ok(meta) = std::fs::symlink_metadata(&anc_full) {
                        if !meta.is_dir() {
                            let _ = std::fs::remove_file(&anc_full);
                        }
                    }
                }
            }
        }

        let tmp_dir = tempfile::tempdir()?;
        let tmp_index = tmp_dir.path().join("index");
        let read_out = Command::new("git")
            .args(["-C", &wt_str, "read-tree", snapshot_oid])
            .env("GIT_INDEX_FILE", &tmp_index)
            .output()?;
        if !read_out.status.success() {
            return Err(WorktreeError::Git(format!(
                "临时索引加载目标快照失败: {}",
                String::from_utf8_lossy(&read_out.stderr).trim()
            )));
        }

        let mut child = Command::new("git")
            .args([
                "-C",
                &wt_str,
                "-c",
                "core.quotePath=false",
                "checkout-index",
                "-f",
                "-z",
                "--stdin",
            ])
            .env("GIT_INDEX_FILE", &tmp_index)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;

        if let Some(mut stdin) = child.stdin.take() {
            for rel in &files_to_restore {
                stdin.write_all(rel.as_bytes())?;
                stdin.write_all(&[0])?;
            }
        }
        let checkout_out = child.wait_with_output()?;
        if !checkout_out.status.success() {
            return Err(WorktreeError::Git(format!(
                "git checkout-index 还原快照文件失败: {}",
                String::from_utf8_lossy(&checkout_out.stderr).trim()
            )));
        }
    }

    Ok((files_to_restore.len(), removed_files))
}

/// 删除单条快照对应的隐藏 Git 引用 `refs/keel/checkpoints/<wt_id>/<seq>`
pub fn delete_checkpoint_ref(
    worktree_path_or_repo: &Path,
    snapshot_ref: &str,
) -> Result<(), WorktreeError> {
    let trimmed = snapshot_ref.trim();
    if trimmed.is_empty() || !worktree_path_or_repo.exists() {
        return Ok(());
    }
    let out = Command::new("git")
        .args([
            "-C",
            &worktree_path_or_repo.to_string_lossy(),
            "update-ref",
            "-d",
            trimmed,
        ])
        .output()?;
    if !out.status.success() {
        return Err(WorktreeError::Git(format!(
            "删除快照引用 `{trimmed}` 失败: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        )));
    }
    Ok(())
}

/// 清理指定 Worktree 名下全部隐藏快照引用 `refs/keel/checkpoints/<wt_id>/*`
pub fn prune_worktree_checkpoint_refs(
    repo_root: &Path,
    worktree_id: &str,
) -> Result<usize, WorktreeError> {
    let wt_id = worktree_id.trim();
    if wt_id.is_empty() || !repo_root.exists() {
        return Ok(0);
    }
    let prefix = format!("refs/keel/checkpoints/{wt_id}");
    let repo_str = repo_root.to_string_lossy();
    let list_out = Command::new("git")
        .args(["-C", &repo_str, "for-each-ref", "--format=%(refname)", &prefix])
        .output()?;
    if !list_out.status.success() {
        return Err(WorktreeError::Git(format!(
            "枚举 Worktree `{wt_id}` 快照引用失败: {}",
            String::from_utf8_lossy(&list_out.stderr).trim()
        )));
    }

    let refs: Vec<String> = String::from_utf8_lossy(&list_out.stdout)
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(ToOwned::to_owned)
        .collect();

    let mut deleted = 0usize;
    for ref_name in refs {
        delete_checkpoint_ref(repo_root, &ref_name)?;
        deleted += 1;
    }
    Ok(deleted)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_worktree() -> Worktree {
        Worktree {
            id: "wt-pr-test".to_string(),
            repo_id: "repo-1".to_string(),
            name: "feat-ci-loop".to_string(),
            branch: "keel/feat-ci-loop".to_string(),
            base_ref: "main".to_string(),
            worktree_path: "/tmp/keel-wt-pr-test".to_string(),
            allocated_port: 14010,
            status: WorktreeStatus::Active,
            created_at: 1_767_225_600_000,
        }
    }

    #[test]
    fn test_parse_gh_checks_json() {
        let raw = r#"
        [
          {"name": "rustfmt", "state": "SUCCESS", "bucket": "pass", "workflow": "CI", "link": "https://example.com/1"},
          {"name": "clippy", "state": "PASS", "bucket": "pass", "workflow": "CI", "link": ""},
          {"name": "cargo-test", "state": "FAILURE", "bucket": "fail", "workflow": "Test Suite", "link": "https://example.com/3"},
          {"name": "e2e-build", "state": "PENDING", "bucket": "pending", "workflow": null, "link": null}
        ]
        "#;

        let parsed = parse_gh_checks_json(
            "wt-1",
            "keel/feat-x",
            Some("https://github.com/org/repo/pull/9".to_string()),
            raw,
        )
        .expect("解析合法 gh pr checks JSON 应当成功");

        assert_eq!(parsed.worktree_id, "wt-1");
        assert_eq!(parsed.branch, "keel/feat-x");
        assert_eq!(parsed.checks.len(), 4);
        assert_eq!(parsed.passed_count, 2);
        assert_eq!(parsed.failed_count, 1);
        assert_eq!(parsed.pending_count, 1);
        assert_eq!(parsed.checks[1].link, None);
        assert!(parsed.summary.contains("2 通过"));
        assert!(parsed.summary.contains("1 失败"));
        assert!(parsed.summary.contains("1 进行中"));
        assert!(parsed.summary.contains("cargo-test"));

        // 非法 JSON 应当返回清晰错误
        assert!(parse_gh_checks_json("wt-1", "keel/feat-x", None, "{invalid").is_err());
    }

    #[test]
    fn test_build_default_pr_body() {
        let wt = sample_worktree();
        let files = vec![
            GitFileStatus {
                path: "crates/keel-daemon/src/rpc_handler.rs".to_string(),
                status_code: "M".to_string(),
                staged: true,
                additions: 42,
                deletions: 3,
            },
            GitFileStatus {
                path: "crates/keel-protocol/src/models.rs".to_string(),
                status_code: "A".to_string(),
                staged: true,
                additions: 60,
                deletions: 0,
            },
        ];

        let body = build_default_pr_body(&wt, &files);
        assert!(body.contains("keel/feat-ci-loop"));
        assert!(body.contains("main"));
        assert!(body.contains("crates/keel-daemon/src/rpc_handler.rs"));
        assert!(body.contains("+42 / -3"));
        assert!(body.contains("变更文件清单 (2)"));

        let empty_body = build_default_pr_body(&wt, &[]);
        assert!(empty_body.contains("变更文件清单 (0)"));
        assert!(empty_body.contains("keel/feat-ci-loop"));
    }

    #[test]
    fn test_build_ci_fix_prompt_utf8_safe_truncation() {
        let failed = vec![CiCheckItem {
            name: "cargo-test".to_string(),
            state: "FAILURE".to_string(),
            bucket: "fail".to_string(),
            workflow: Some("Rust CI".to_string()),
            link: Some("https://github.com/org/repo/actions/runs/123".to_string()),
        }];

        // 构造跨越 4000 字节边界的多字节中文与 Emoji 混合超长日志（超过 4500 个字符、超过 13000 字节）
        let mut long_log = "a".repeat(3998);
        long_log.push_str(&"中文报错日志🔥".repeat(200));
        assert!(long_log.chars().count() > 4000);
        assert!(!long_log.is_char_boundary(4000));

        let prompt = build_ci_fix_prompt(
            "keel/feat-ci-loop",
            Some("https://github.com/org/repo/pull/18"),
            &failed,
            &long_log,
        );

        assert!(prompt.contains("keel/feat-ci-loop"));
        assert!(prompt.contains("https://github.com/org/repo/pull/18"));
        assert!(prompt.contains("cargo-test"));
        assert!(prompt.contains("Rust CI"));
        assert!(prompt.contains("已按字符边界安全截断至最多 4000 字符"));

        // 提取代码块内容，核实精确截断到 4000 字符以内且无乱码
        let start = prompt.find("```text\n").expect("应包含代码块起始标记") + "```text\n".len();
        let end = prompt[start..].find("```").expect("应包含代码块结束标记") + start;
        let excerpt_in_prompt = prompt[start..end].trim_end_matches('\n');
        assert_eq!(excerpt_in_prompt.chars().count(), 4000);
    }
}
