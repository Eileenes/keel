//! Personal Bot 定时巡逻调度引擎与 Telegram 零端口长轮询任务管理器
//!
//! - `run_patrol_now(core, patrol_id)`：立即执行单次巡逻（调用 `core.bot_chat`、更新 SQLite
//!   执行历史、按需并发推送全量启用通道并广播 `event.patrol_completed`）；
//! - 后台定时巡逻扫描循环（每 15 秒扫描到期且启用的巡逻任务并自动触发）；
//! - 后台 Telegram 零端口长轮询管理器（按通道配置动态启停 `getUpdates` 长轮询任务，
//!   在 Daemon 关闭时优雅取消所有后台任务）。

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use keel_protocol::rpc::events;
use keel_protocol::{BotPatrolJob, ChannelKind, PatrolRunResult, RemoteChannelConfig};
use tokio::sync::{watch, Mutex as TokioMutex};
use tokio::task::JoinHandle;

use crate::core::{CoreError, DaemonCore};
use crate::process_monitor::now_ms;

/// 后台巡逻扫描周期（秒）
const PATROL_SCAN_INTERVAL_SECS: u64 = 15;
/// 远程通道配置与 Telegram 长轮询协程对账周期（秒）
const CHANNEL_RECONCILE_INTERVAL_SECS: u64 = 3;
/// Telegram 长轮询出错后的退避重试间隔（秒）
const TELEGRAM_POLL_ERROR_BACKOFF_SECS: u64 = 3;
/// `last_summary` 字段保留的最大 Unicode 字符数
const MAX_PATROL_SUMMARY_CHARS: usize = 240;

/// 后台巡逻与远程长轮询调度句柄（用于 Daemon 优雅停机）
pub struct PatrolSchedulerHandle {
    patrol_task: JoinHandle<()>,
    telegram_task: JoinHandle<()>,
}

impl PatrolSchedulerHandle {
    /// 等待后台调度与长轮询协程优雅退出
    pub async fn shutdown(self) {
        let _ = self.patrol_task.await;
        let _ = self.telegram_task.await;
    }
}

/// Personal Bot 定时巡逻调度器
pub struct PatrolScheduler;

impl PatrolScheduler {
    /// 立即执行指定巡逻任务一次，持久化执行记录、推送启用的远程通道并广播 `event.patrol_completed`
    pub async fn run_patrol_now(
        core: &Arc<DaemonCore>,
        patrol_id: &str,
    ) -> Result<PatrolRunResult, CoreError> {
        let patrol = core
            .store
            .get_patrol(patrol_id)?
            .ok_or_else(|| CoreError::NotFound(format!("巡逻任务 {patrol_id}")))?;

        let started = Instant::now();
        let (assistant_reply, tool_calls_count, success) =
            match core.bot_chat(&patrol.prompt, "patrol").await {
                Ok(chat_res) => (
                    chat_res.assistant_message.content,
                    chat_res.tool_calls.len(),
                    true,
                ),
                Err(err) => {
                    tracing::warn!(
                        patrol_id = %patrol.id,
                        patrol_name = %patrol.name,
                        "巡逻任务执行失败: {err}"
                    );
                    (format!("巡逻任务执行失败: {err}"), 0, false)
                }
            };

        let duration_ms = started.elapsed().as_millis() as u64;
        let run_at = now_ms();
        let summary = summarize_patrol_reply(&assistant_reply);

        let updated_patrol = core
            .store
            .record_patrol_run(&patrol.id, run_at, &summary, success)?
            .unwrap_or(patrol);

        let notified_channels = if updated_patrol.notify_channels {
            let title = if success {
                format!("[Keel 巡逻简报] {}", updated_patrol.name)
            } else {
                format!("[Keel 巡逻告警] {}", updated_patrol.name)
            };
            core.channel_bridge
                .notify_all_enabled(&core.store, &title, &assistant_reply)
                .await
        } else {
            0
        };

        let result = PatrolRunResult {
            patrol: updated_patrol,
            assistant_reply,
            tool_calls_count,
            notified_channels,
            duration_ms,
        };

        core.registry
            .broadcast_event(events::PATROL_COMPLETED, &result);

        Ok(result)
    }

    /// 启动后台巡逻扫描循环与 Telegram 零端口长轮询管理循环
    pub fn spawn(core: Arc<DaemonCore>) -> PatrolSchedulerHandle {
        let patrol_task = spawn_patrol_loop(Arc::clone(&core));
        let telegram_task = spawn_telegram_poll_manager(core);
        PatrolSchedulerHandle {
            patrol_task,
            telegram_task,
        }
    }
}

fn spawn_patrol_loop(core: Arc<DaemonCore>) -> JoinHandle<()> {
    let mut shutdown_rx = core.subscribe_shutdown();
    let in_flight = Arc::new(TokioMutex::new(HashSet::<String>::new()));

    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(PATROL_SCAN_INTERVAL_SECS));
        loop {
            tokio::select! {
                changed = shutdown_rx.changed() => {
                    if changed.is_err() || *shutdown_rx.borrow() {
                        break;
                    }
                }
                _ = ticker.tick() => {
                    if *shutdown_rx.borrow() {
                        break;
                    }
                    let patrols = match core.store.list_patrols() {
                        Ok(list) => list,
                        Err(err) => {
                            tracing::warn!("定时扫描巡逻任务列表失败: {err}");
                            continue;
                        }
                    };
                    let now = now_ms();
                    for job in patrols {
                        if !is_patrol_due(&job, now) {
                            continue;
                        }
                        {
                            let mut guard = in_flight.lock().await;
                            if !guard.insert(job.id.clone()) {
                                continue;
                            }
                        }
                        let core_run = Arc::clone(&core);
                        let in_flight_run = Arc::clone(&in_flight);
                        let job_id = job.id.clone();
                        tokio::spawn(async move {
                            if let Err(err) = PatrolScheduler::run_patrol_now(&core_run, &job_id).await {
                                tracing::warn!(patrol_id = %job_id, "后台触发巡逻任务异常: {err}");
                            }
                            let mut guard = in_flight_run.lock().await;
                            guard.remove(&job_id);
                        });
                    }
                }
            }
        }
    })
}

struct ActiveTelegramPoller {
    config: RemoteChannelConfig,
    stop_tx: watch::Sender<bool>,
    handle: JoinHandle<()>,
}

fn spawn_telegram_poll_manager(core: Arc<DaemonCore>) -> JoinHandle<()> {
    let mut shutdown_rx = core.subscribe_shutdown();
    let sync_notify = core.channel_sync_notifier();

    tokio::spawn(async move {
        let mut active_pollers: HashMap<String, ActiveTelegramPoller> = HashMap::new();
        let mut ticker =
            tokio::time::interval(Duration::from_secs(CHANNEL_RECONCILE_INTERVAL_SECS));

        loop {
            reconcile_telegram_pollers(&core, &mut active_pollers, &shutdown_rx).await;

            tokio::select! {
                changed = shutdown_rx.changed() => {
                    if changed.is_err() || *shutdown_rx.borrow() {
                        break;
                    }
                }
                _ = sync_notify.notified() => {}
                _ = ticker.tick() => {}
            }

            if *shutdown_rx.borrow() {
                break;
            }
        }

        // Daemon 关闭时优雅停止全部 Telegram 长轮询任务
        for (_, poller) in active_pollers.drain() {
            let _ = poller.stop_tx.send(true);
            poller.handle.abort();
            let _ = poller.handle.await;
        }
    })
}

async fn reconcile_telegram_pollers(
    core: &Arc<DaemonCore>,
    active_pollers: &mut HashMap<String, ActiveTelegramPoller>,
    global_shutdown: &watch::Receiver<bool>,
) {
    if *global_shutdown.borrow() {
        return;
    }

    let channels = match core.store.list_channels() {
        Ok(list) => list,
        Err(err) => {
            tracing::warn!("读取远程通道列表以对账 Telegram 长轮询失败: {err}");
            return;
        }
    };

    let desired: HashMap<String, RemoteChannelConfig> = channels
        .into_iter()
        .filter(|c| c.kind == ChannelKind::Telegram && c.enabled && c.poll_inbound)
        .map(|c| (c.id.clone(), c))
        .collect();

    // 停掉已被删除、禁用或配置变更的旧轮询器
    let to_stop: Vec<String> = active_pollers
        .iter()
        .filter_map(|(id, existing)| match desired.get(id) {
            Some(new_cfg) if new_cfg == &existing.config => None,
            _ => Some(id.clone()),
        })
        .collect();

    for id in to_stop {
        if let Some(old) = active_pollers.remove(&id) {
            let _ = old.stop_tx.send(true);
            old.handle.abort();
            let _ = old.handle.await;
        }
    }

    // 启动新增或已更新配置的 Telegram 通道长轮询协程
    for (id, cfg) in desired {
        if active_pollers.contains_key(&id) {
            continue;
        }
        let (stop_tx, stop_rx) = watch::channel(false);
        let handle = spawn_single_telegram_poller(
            Arc::clone(core),
            cfg.clone(),
            stop_rx,
            global_shutdown.clone(),
        );
        active_pollers.insert(
            id,
            ActiveTelegramPoller {
                config: cfg,
                stop_tx,
                handle,
            },
        );
    }
}

fn spawn_single_telegram_poller(
    core: Arc<DaemonCore>,
    channel: RemoteChannelConfig,
    mut stop_rx: watch::Receiver<bool>,
    mut global_shutdown: watch::Receiver<bool>,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        let mut offset: Option<i64> = None;
        loop {
            if *stop_rx.borrow() || *global_shutdown.borrow() {
                break;
            }

            let poll_fut = core
                .channel_bridge
                .poll_telegram_once(&core, &channel, offset);

            tokio::select! {
                _ = stop_rx.changed() => {
                    if *stop_rx.borrow() {
                        break;
                    }
                }
                _ = global_shutdown.changed() => {
                    if *global_shutdown.borrow() {
                        break;
                    }
                }
                res = poll_fut => {
                    match res {
                        Ok(batch) => {
                            if let Some(next_off) = batch.next_offset {
                                offset = Some(next_off);
                            }
                        }
                        Err(err) => {
                            tracing::debug!(
                                channel_id = %channel.id,
                                "Telegram 长轮询单次拉取失败，将退避重试: {err}"
                            );
                            tokio::select! {
                                _ = stop_rx.changed() => break,
                                _ = global_shutdown.changed() => break,
                                _ = tokio::time::sleep(Duration::from_secs(TELEGRAM_POLL_ERROR_BACKOFF_SECS)) => {}
                            }
                        }
                    }
                }
            }
        }
    })
}

/// 判断给定巡逻任务在当前毫秒时间戳 `now_ms` 下是否已到期
pub fn is_patrol_due(job: &BotPatrolJob, now_ms: i64) -> bool {
    if !job.enabled {
        return false;
    }
    let interval_ms = (job.interval_minutes.max(1) as i64).saturating_mul(60_000);
    let anchor = job.last_run_at.unwrap_or(job.created_at);
    now_ms.saturating_sub(anchor) >= interval_ms
}

/// 将 Personal Bot 巡逻长回复安全折叠为单行 UTF-8 摘要
pub fn summarize_patrol_reply(reply: &str) -> String {
    let single_line = reply
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    match single_line.char_indices().nth(MAX_PATROL_SUMMARY_CHARS) {
        Some((byte_idx, _)) => format!("{}...", &single_line[..byte_idx]),
        None => single_line,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_is_patrol_due_logic() {
        let mut job = BotPatrolJob {
            id: "p-1".to_string(),
            name: "半小时巡检".to_string(),
            prompt: "巡检".to_string(),
            interval_minutes: 30,
            enabled: true,
            notify_channels: true,
            last_run_at: None,
            last_summary: None,
            last_success: None,
            created_at: 1_000_000,
        };

        let thirty_min_ms = 30 * 60_000;
        // 刚创建未满 30 分钟：未到期
        assert!(!is_patrol_due(&job, 1_000_000 + thirty_min_ms - 1));
        // 恰好满 30 分钟：到期
        assert!(is_patrol_due(&job, 1_000_000 + thirty_min_ms));

        // 已有 last_run_at 时以 last_run_at 为基准
        job.last_run_at = Some(5_000_000);
        assert!(!is_patrol_due(&job, 5_000_000 + thirty_min_ms - 500));
        assert!(is_patrol_due(&job, 5_000_000 + thirty_min_ms));

        // 禁用任务永不到期
        job.enabled = false;
        assert!(!is_patrol_due(&job, 5_000_000 + thirty_min_ms * 10));
    }

    #[test]
    fn test_summarize_patrol_reply_utf8_safe() {
        let long_text = format!("第一行巡检结果\n{}", "测".repeat(300));
        let summary = summarize_patrol_reply(&long_text);
        assert!(summary.ends_with("..."));
        let prefix = summary.strip_suffix("...").unwrap();
        assert_eq!(prefix.chars().count(), MAX_PATROL_SUMMARY_CHARS);
    }
}
