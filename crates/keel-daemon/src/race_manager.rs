//! 多模型赛马比稿与自动验收门禁编排模块（`RaceManager`）
//!
//! - `create_race`: 为每个参赛 `AgentKind` 创建隔离 Worktree 与独立会话，并统一下发任务提示词；
//! - `run_verify`: 在指定或全部参赛 Worktree 中并发执行验收命令（带超时与 PGID 清理），
//!   采集验收结果、耗时、diff 变更统计及峰值内存并实时推送 `event.race_updated`；
//! - `pick_winner`: 执行 `pre_merge` 钩子、将优胜分支合入基准分支并清理归档其余落败分支。

use std::path::Path;
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures_util::future::join_all;
use keel_protocol::rpc::events;
use keel_protocol::{
    AgentKind, RaceEntry, RaceGroup, RaceStatus, VerifyStatus, DEFAULT_VERIFY_TIMEOUT_SEC,
};
use tokio::process::Command;
use uuid::Uuid;

use crate::config;
use crate::core::{CoreError, DaemonCore};
use crate::process_monitor::{self, now_ms};
use crate::pty_manager::kill_process_tree;
use crate::worktree_engine;

/// 单条验收输出的最大保留字节数（防止构建大日志撑爆 JSON-RPC 帧）
const MAX_VERIFY_OUTPUT_BYTES: usize = 16 * 1024;

/// 多模型赛马编排器
#[derive(Clone)]
pub struct RaceManager {
    core: Arc<DaemonCore>,
}

impl RaceManager {
    /// 构造赛马管理器
    pub fn new(core: Arc<DaemonCore>) -> Self {
        Self { core }
    }

    /// 创建多模型并行赛马任务，为每个参赛 Agent 创建隔离 Worktree + Session 并下发提示词
    pub async fn create_race(
        &self,
        repo_id: &str,
        prompt_text: &str,
        base_ref: Option<&str>,
        agents: &[AgentKind],
        verify_cmd: Option<&str>,
    ) -> Result<RaceGroup, CoreError> {
        if agents.is_empty() {
            return Err(CoreError::Invalid(
                "compare.create_race 的 agents 列表不能为空".to_string(),
            ));
        }
        let repo = self
            .core
            .store
            .get_repo(repo_id)?
            .ok_or_else(|| CoreError::NotFound(format!("仓库 {repo_id}")))?;
        let cfg = config::load_repo_config(Path::new(&repo.root_path))?;

        let effective_base = base_ref
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned)
            .or_else(|| cfg.worktree.default_base.clone())
            .unwrap_or_else(|| repo.default_branch.clone());

        let race_id = format!("race-{}", Uuid::new_v4());
        let short_race = &race_id[5..13.min(race_id.len())];
        let mut entries = Vec::with_capacity(agents.len());

        for (idx, &agent_kind) in agents.iter().enumerate() {
            let kind_tag = serde_json::to_value(agent_kind)
                .ok()
                .and_then(|v| v.as_str().map(ToOwned::to_owned))
                .unwrap_or_else(|| "agent".to_string());
            let wt_name = format!("race-{short_race}-{}-{kind_tag}", idx + 1);
            let branch_name = format!("keel/race-{short_race}-{}-{kind_tag}", idx + 1);

            let (wt, session) = self
                .core
                .create_worktree_with_session(
                    repo_id,
                    &wt_name,
                    Some(&effective_base),
                    agent_kind,
                    None,
                    Some(prompt_text),
                    Some(&branch_name),
                )
                .await?;

            entries.push(RaceEntry {
                race_id: race_id.clone(),
                worktree_id: wt.id,
                session_id: session.id,
                agent_kind,
                state: session.state,
                verify_status: VerifyStatus::Pending,
                verify_output: None,
                duration_ms: 0,
                peak_rss_bytes: session.peak_rss_bytes,
                files_changed: 0,
                lines_added: 0,
                lines_deleted: 0,
                estimated_cost_usd: None,
                input_tokens: 0,
                output_tokens: 0,
                cache_read_tokens: 0,
            });
        }

        let race = RaceGroup {
            id: race_id,
            repo_id: repo_id.to_string(),
            prompt_text: prompt_text.to_string(),
            base_ref: effective_base,
            verify_cmd: verify_cmd
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(ToOwned::to_owned),
            winner_wt_id: None,
            status: RaceStatus::Running,
            entries,
            created_at: now_ms(),
        };

        self.core.store.insert_race(&race)?;
        self.core.registry.broadcast_event(events::RACE_UPDATED, &race);
        Ok(race)
    }

    /// 查询赛马状态列表
    pub fn status(
        &self,
        race_id: Option<&str>,
        repo_id: Option<&str>,
    ) -> Result<Vec<RaceGroup>, CoreError> {
        let mut races = self.core.store.list_races(race_id, repo_id)?;
        // 动态刷新各条目最新 Diff 统计和 Session 峰值内存
        for race in &mut races {
            for entry in &mut race.entries {
                if let Ok(Some(sess)) = self.core.store.get_session(&entry.session_id) {
                    entry.state = sess.state;
                    entry.peak_rss_bytes = entry.peak_rss_bytes.max(sess.peak_rss_bytes);
                }
                if let Ok(Some(cost)) = self.core.store.get_session_cost(&entry.session_id) {
                    entry.input_tokens = entry.input_tokens.max(cost.input_tokens);
                    entry.output_tokens = entry.output_tokens.max(cost.output_tokens);
                    entry.cache_read_tokens = entry.cache_read_tokens.max(cost.cache_read_tokens);
                    let prev_usd = entry.estimated_cost_usd.unwrap_or(0.0);
                    if cost.estimated_cost_usd > 0.0 && cost.estimated_cost_usd >= prev_usd {
                        entry.estimated_cost_usd = Some(cost.estimated_cost_usd);
                    }
                }
                if let Ok(Some(wt)) = self.core.store.get_worktree(&entry.worktree_id) {
                    let (fc, la, ld) = worktree_engine::git_diff_stats(
                        Path::new(&wt.worktree_path),
                        Some(&race.base_ref),
                    );
                    entry.files_changed = fc;
                    entry.lines_added = la;
                    entry.lines_deleted = ld;
                }
            }
        }
        Ok(races)
    }

    /// 对指定或全部参赛 Worktree 并发执行自动验收命令
    pub async fn run_verify(
        &self,
        race_id: &str,
        target_worktree_id: Option<&str>,
    ) -> Result<RaceGroup, CoreError> {
        let race = self
            .core
            .store
            .get_race(race_id)?
            .ok_or_else(|| CoreError::NotFound(format!("赛马组 {race_id}")))?;
        let repo = self
            .core
            .store
            .get_repo(&race.repo_id)?
            .ok_or_else(|| CoreError::NotFound(format!("仓库 {}", race.repo_id)))?;
        let cfg = config::load_repo_config(Path::new(&repo.root_path))?;

        let effective_cmd = race
            .verify_cmd
            .clone()
            .or_else(|| cfg.verify.command.clone());
        let timeout_sec = if cfg.verify.timeout_sec == 0 {
            DEFAULT_VERIFY_TIMEOUT_SEC
        } else {
            cfg.verify.timeout_sec
        };

        let targets: Vec<RaceEntry> = race
            .entries
            .iter()
            .filter(|e| {
                target_worktree_id
                    .map(|tid| tid == e.worktree_id)
                    .unwrap_or(true)
            })
            .cloned()
            .collect();

        if targets.is_empty() {
            return Err(CoreError::NotFound(format!(
                "赛马 {race_id} 中未找到匹配参赛 Worktree"
            )));
        }

        // 先广播各目标条目进入 Running 状态
        if effective_cmd.is_some() {
            for mut e in targets.clone() {
                e.verify_status = VerifyStatus::Running;
                let _ = self.core.store.update_race_entry(&e);
            }
            if let Ok(Some(running_race)) = self.core.store.get_race(race_id) {
                self.core
                    .registry
                    .broadcast_event(events::RACE_UPDATED, &running_race);
            }
        }

        // 并发运行所有目标 Worktree 的验收门禁
        let tasks = targets.into_iter().map(|entry| {
            let core = Arc::clone(&self.core);
            let cmd_opt = effective_cmd.clone();
            let base_ref = race.base_ref.clone();
            let env_var = cfg.ports.env_var.clone();
            async move {
                verify_single_entry(core, entry, cmd_opt, timeout_sec, &base_ref, &env_var).await
            }
        });
        let updated_entries = join_all(tasks).await;

        for updated in updated_entries {
            self.core.store.update_race_entry(&updated)?;
        }

        let final_race = self
            .core
            .store
            .get_race(race_id)?
            .ok_or_else(|| CoreError::NotFound(format!("赛马组 {race_id}")))?;
        self.core
            .registry
            .broadcast_event(events::RACE_UPDATED, &final_race);
        Ok(final_race)
    }

    /// 选定优胜分支合入基准分支，并按需归档清理全部落败参赛 Worktree
    pub fn pick_winner(
        &self,
        race_id: &str,
        winner_worktree_id: &str,
        archive_losers: bool,
    ) -> Result<(RaceGroup, String, Vec<String>), CoreError> {
        let race = self
            .core
            .store
            .get_race(race_id)?
            .ok_or_else(|| CoreError::NotFound(format!("赛马组 {race_id}")))?;

        if !race
            .entries
            .iter()
            .any(|e| e.worktree_id == winner_worktree_id)
        {
            return Err(CoreError::NotFound(format!(
                "Worktree {winner_worktree_id} 不属于赛马组 {race_id}"
            )));
        }

        let repo = self
            .core
            .store
            .get_repo(&race.repo_id)?
            .ok_or_else(|| CoreError::NotFound(format!("仓库 {}", race.repo_id)))?;
        let winner_wt = self
            .core
            .store
            .get_worktree(winner_worktree_id)?
            .ok_or_else(|| CoreError::NotFound(format!("Worktree {winner_worktree_id}")))?;
        let cfg = config::load_repo_config(Path::new(&repo.root_path))?;

        // 执行合并前钩子（如配置了 hooks.pre_merge）
        if let Some(ref pre_merge) = cfg.hooks.pre_merge {
            worktree_engine::run_lifecycle_hook(
                pre_merge,
                Path::new(&winner_wt.worktree_path),
                &cfg,
                winner_wt.allocated_port,
                &winner_wt.id,
            )?;
        }

        // 结束优胜 Worktree 的会话进程（防止后续合并/文件锁冲突），保留工作树以完成合并
        for entry in &race.entries {
            if entry.worktree_id == winner_worktree_id {
                let _ = self.core.agent_tracker.terminate_and_cleanup(&entry.session_id);
            }
        }

        let merged_commit = worktree_engine::git_merge_to_base(
            Path::new(&repo.root_path),
            Path::new(&winner_wt.worktree_path),
            &winner_wt.branch,
            &race.base_ref,
            false,
        )?;

        let mut archived_worktree_ids = Vec::new();
        if archive_losers {
            for entry in &race.entries {
                if entry.worktree_id != winner_worktree_id {
                    if let Ok((true, _)) =
                        self.core.archive_worktree(&entry.worktree_id, true, true)
                    {
                        archived_worktree_ids.push(entry.worktree_id.clone());
                    }
                }
            }
        }

        self.core
            .store
            .update_race_winner(race_id, winner_worktree_id, RaceStatus::Completed)?;

        let updated_race = self
            .core
            .store
            .get_race(race_id)?
            .ok_or_else(|| CoreError::NotFound(format!("赛马组 {race_id}")))?;
        self.core
            .registry
            .broadcast_event(events::RACE_UPDATED, &updated_race);

        Ok((updated_race, merged_commit, archived_worktree_ids))
    }
}

async fn verify_single_entry(
    core: Arc<DaemonCore>,
    mut entry: RaceEntry,
    cmd_opt: Option<String>,
    timeout_sec: u64,
    base_ref: &str,
    port_env_var: &str,
) -> RaceEntry {
    let wt_opt = core.store.get_worktree(&entry.worktree_id).ok().flatten();
    let Some(wt) = wt_opt else {
        entry.verify_status = VerifyStatus::Failed;
        entry.verify_output = Some("Worktree 不存在".to_string());
        return entry;
    };

    // 实时同步当前会话状态、峰值内存与 git diff 统计
    if let Ok(Some(sess)) = core.store.get_session(&entry.session_id) {
        entry.state = sess.state;
        let (pid_opt, pgid_opt) = core
            .agent_tracker
            .get_pid_pgid_with_db_fallback(&sess.id, sess.pgid);
        let live_rss = if pid_opt.is_some() || pgid_opt.is_some() {
            process_monitor::sample_session_metrics(
                &sess.id,
                &wt.id,
                pid_opt,
                pgid_opt,
            )
            .total_rss_bytes
        } else {
            0
        };
        entry.peak_rss_bytes = entry
            .peak_rss_bytes
            .max(sess.peak_rss_bytes)
            .max(live_rss);
    }

    if let Ok(Some(cost)) = core.store.get_session_cost(&entry.session_id) {
        entry.input_tokens = entry.input_tokens.max(cost.input_tokens);
        entry.output_tokens = entry.output_tokens.max(cost.output_tokens);
        entry.cache_read_tokens = entry.cache_read_tokens.max(cost.cache_read_tokens);
        let prev_usd = entry.estimated_cost_usd.unwrap_or(0.0);
        if cost.estimated_cost_usd > 0.0 && cost.estimated_cost_usd >= prev_usd {
            entry.estimated_cost_usd = Some(cost.estimated_cost_usd);
        }
    }

    let wt_path = Path::new(&wt.worktree_path);
    let (fc, la, ld) = worktree_engine::git_diff_stats(wt_path, Some(base_ref));
    entry.files_changed = fc;
    entry.lines_added = la;
    entry.lines_deleted = ld;

    let Some(cmd_str) = cmd_opt else {
        entry.verify_status = VerifyStatus::Skipped;
        entry.verify_output = Some("未配置验收命令，已跳过".to_string());
        entry.duration_ms = 0;
        return entry;
    };

    let start = Instant::now();
    let mut cmd = Command::new("sh");
    cmd.args(["-c", &cmd_str])
        .current_dir(wt_path)
        .env(port_env_var, wt.allocated_port.to_string())
        .env("KEEL_WORKTREE_ID", &wt.id)
        .env("KEEL_RACE_ID", &entry.race_id)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    unsafe {
        cmd.pre_exec(|| {
            if libc::setsid() == -1 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }

    match cmd.spawn() {
        Ok(child) => {
            let child_pid = child.id();
            let child_pgid = child_pid.map(|p| p as i32);
            let wait_fut = child.wait_with_output();
            match tokio::time::timeout(Duration::from_secs(timeout_sec), wait_fut).await {
                Ok(Ok(out)) => {
                    entry.duration_ms = start.elapsed().as_millis() as u64;
                    let mut combined = String::new();
                    let stdout_s = String::from_utf8_lossy(&out.stdout);
                    let stderr_s = String::from_utf8_lossy(&out.stderr);
                    if !stdout_s.is_empty() {
                        combined.push_str(&stdout_s);
                    }
                    if !stderr_s.is_empty() {
                        if !combined.is_empty() {
                            combined.push('\n');
                        }
                        combined.push_str(&stderr_s);
                    }
                    entry.verify_output = Some(truncate_utf8(&combined, MAX_VERIFY_OUTPUT_BYTES));
                    entry.verify_status = if out.status.success() {
                        VerifyStatus::Passed
                    } else {
                        VerifyStatus::Failed
                    };
                }
                Ok(Err(e)) => {
                    entry.duration_ms = start.elapsed().as_millis() as u64;
                    entry.verify_status = VerifyStatus::Failed;
                    entry.verify_output = Some(format!("执行验收命令出错: {e}"));
                }
                Err(_) => {
                    entry.duration_ms = start.elapsed().as_millis() as u64;
                    let _ = kill_process_tree(child_pid, child_pgid);
                    entry.verify_status = VerifyStatus::Failed;
                    entry.verify_output = Some(format!(
                        "验收命令执行超时（限制 {timeout_sec} 秒），已终止进程树"
                    ));
                }
            }
        }
        Err(e) => {
            entry.duration_ms = start.elapsed().as_millis() as u64;
            entry.verify_status = VerifyStatus::Failed;
            entry.verify_output = Some(format!("启动验收命令失败: {e}"));
        }
    }

    entry
}

fn truncate_utf8(s: &str, max_bytes: usize) -> String {
    if s.len() <= max_bytes {
        return s.to_string();
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}...[已截断]", &s[..end])
}
