//! SQLite 持久化存储层（`rusqlite` bundled + WAL 模式）
//!
//! 管理核心持久化表：`repos`、`worktrees`、`sessions`、`session_costs`、
//! `review_annotations`、`race_groups`、`race_entries`、`prompt_queue`、`worktree_checkpoints`、
//! `bot_messages`、`bot_patrols` 与 `remote_channels`，
//! 并提供代码审阅批注的基线漂移检测、Steering Queue 指令排队持久化、零污染轮次快照记录、实时成本账单、定时巡逻任务与远程通道管理能力。

use std::collections::HashSet;
use std::path::Path;
use std::sync::{Arc, Mutex};

use keel_protocol::{
    AgentKind, AgentState, AnnotationStatus, BotMessage, BotMessageRole, BotPatrolJob,
    BotToolCallRecord, ChannelKind, CheckpointTrigger, CostSource, CostSummary, DiffSide,
    DiveAuditRecord, DiveCommandKind, QueuedPromptItem, QueuedPromptStatus, RaceEntry, RaceGroup,
    RaceStatus, RemoteChannelConfig, Repo, ReviewAnnotation, Session, SessionCostUsage,
    TransportMode, VerifyStatus, Worktree, WorktreeCheckpoint, WorktreeStatus,
};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{de::DeserializeOwned, Serialize};
use thiserror::Error;
use uuid::Uuid;

use crate::process_monitor::now_ms;

/// 存储层错误定义
#[derive(Debug, Error)]
pub enum StoreError {
    /// SQLite 底层错误
    #[error("SQLite 操作失败: {0}")]
    Sqlite(#[from] rusqlite::Error),

    /// JSON 枚举序列化错误
    #[error("枚举序列化失败: {0}")]
    Json(#[from] serde_json::Error),

    /// 记录未找到
    #[error("未找到目标记录: {0}")]
    NotFound(String),

    /// I/O 错误（如创建数据库父目录失败）
    #[error("文件系统错误: {0}")]
    Io(#[from] std::io::Error),
}

/// 线程安全的 SQLite 状态存储封装
#[derive(Clone)]
pub struct ReviewStore {
    conn: Arc<Mutex<Connection>>,
}

impl ReviewStore {
    /// 打开或创建 SQLite 数据库并初始化表结构（开启 WAL 与外键约束）
    pub fn open(db_path: &Path) -> Result<Self, StoreError> {
        if let Some(parent) = db_path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let conn = Connection::open(db_path)?;
        let store = Self {
            conn: Arc::new(Mutex::new(conn)),
        };
        store.init_schema()?;
        Ok(store)
    }

    /// 打开内存数据库（主要用于单元测试）
    pub fn open_in_memory() -> Result<Self, StoreError> {
        let conn = Connection::open_in_memory()?;
        let store = Self {
            conn: Arc::new(Mutex::new(conn)),
        };
        store.init_schema()?;
        Ok(store)
    }

    /// 初始化 WAL 模式、外键约束及 9 张核心数据表（向后兼容已有数据库）
    fn init_schema(&self) -> Result<(), StoreError> {
        let conn = self.conn.lock().expect("SQLite 互斥锁已中毒");
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;

        conn.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS repos (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                root_path TEXT NOT NULL UNIQUE,
                default_branch TEXT NOT NULL,
                created_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS worktrees (
                id TEXT PRIMARY KEY,
                repo_id TEXT NOT NULL REFERENCES repos(id) ON DELETE CASCADE,
                name TEXT NOT NULL,
                branch TEXT NOT NULL,
                base_ref TEXT NOT NULL,
                worktree_path TEXT NOT NULL,
                allocated_port INTEGER NOT NULL,
                status TEXT NOT NULL,
                created_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS sessions (
                id TEXT PRIMARY KEY,
                stream_id INTEGER NOT NULL,
                worktree_id TEXT NOT NULL REFERENCES worktrees(id) ON DELETE CASCADE,
                agent_kind TEXT NOT NULL,
                transport_mode TEXT NOT NULL,
                state TEXT NOT NULL,
                pgid INTEGER,
                resume_token TEXT,
                last_rss_bytes INTEGER NOT NULL DEFAULT 0,
                peak_rss_bytes INTEGER NOT NULL DEFAULT 0,
                updated_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS session_costs (
                session_id TEXT PRIMARY KEY REFERENCES sessions(id) ON DELETE CASCADE,
                worktree_id TEXT NOT NULL REFERENCES worktrees(id) ON DELETE CASCADE,
                agent_kind TEXT NOT NULL,
                input_tokens INTEGER NOT NULL DEFAULT 0,
                output_tokens INTEGER NOT NULL DEFAULT 0,
                cache_read_tokens INTEGER NOT NULL DEFAULT 0,
                cache_write_tokens INTEGER NOT NULL DEFAULT 0,
                estimated_cost_usd REAL NOT NULL DEFAULT 0.0,
                model_hint TEXT,
                source TEXT NOT NULL,
                updated_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS review_annotations (
                id TEXT PRIMARY KEY,
                worktree_id TEXT NOT NULL REFERENCES worktrees(id) ON DELETE CASCADE,
                commit_hash TEXT NOT NULL,
                file_path TEXT NOT NULL,
                side TEXT NOT NULL,
                line_start INTEGER NOT NULL,
                line_end INTEGER NOT NULL,
                code_snippet TEXT NOT NULL,
                comment_body TEXT NOT NULL,
                status TEXT NOT NULL,
                created_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS race_groups (
                id TEXT PRIMARY KEY,
                repo_id TEXT NOT NULL REFERENCES repos(id) ON DELETE CASCADE,
                prompt_text TEXT NOT NULL,
                base_ref TEXT NOT NULL,
                verify_cmd TEXT,
                winner_wt_id TEXT,
                status TEXT NOT NULL,
                created_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS race_entries (
                race_id TEXT NOT NULL REFERENCES race_groups(id) ON DELETE CASCADE,
                worktree_id TEXT NOT NULL REFERENCES worktrees(id) ON DELETE CASCADE,
                session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
                agent_kind TEXT NOT NULL,
                state TEXT NOT NULL,
                verify_status TEXT NOT NULL,
                verify_output TEXT,
                duration_ms INTEGER NOT NULL DEFAULT 0,
                peak_rss_bytes INTEGER NOT NULL DEFAULT 0,
                files_changed INTEGER NOT NULL DEFAULT 0,
                lines_added INTEGER NOT NULL DEFAULT 0,
                lines_deleted INTEGER NOT NULL DEFAULT 0,
                estimated_cost_usd REAL,
                input_tokens INTEGER NOT NULL DEFAULT 0,
                output_tokens INTEGER NOT NULL DEFAULT 0,
                cache_read_tokens INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (race_id, worktree_id)
            );

            CREATE TABLE IF NOT EXISTS prompt_queue (
                id TEXT PRIMARY KEY,
                session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
                worktree_id TEXT NOT NULL REFERENCES worktrees(id) ON DELETE CASCADE,
                prompt_text TEXT NOT NULL,
                position INTEGER NOT NULL,
                status TEXT NOT NULL,
                created_at INTEGER NOT NULL,
                dispatched_at INTEGER
            );

            CREATE TABLE IF NOT EXISTS worktree_checkpoints (
                id TEXT PRIMARY KEY,
                worktree_id TEXT NOT NULL REFERENCES worktrees(id) ON DELETE CASCADE,
                seq INTEGER NOT NULL,
                label TEXT NOT NULL,
                trigger TEXT NOT NULL,
                head_commit TEXT NOT NULL,
                snapshot_oid TEXT NOT NULL,
                snapshot_ref TEXT NOT NULL,
                files_changed INTEGER NOT NULL DEFAULT 0,
                created_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS bot_messages (
                id TEXT PRIMARY KEY,
                role TEXT NOT NULL,
                content TEXT NOT NULL,
                source TEXT NOT NULL,
                tool_calls_json TEXT NOT NULL DEFAULT '[]',
                created_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS bot_patrols (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                prompt TEXT NOT NULL,
                interval_minutes INTEGER NOT NULL,
                enabled INTEGER NOT NULL DEFAULT 1,
                notify_channels INTEGER NOT NULL DEFAULT 1,
                last_run_at INTEGER,
                last_summary TEXT,
                last_success INTEGER,
                created_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS remote_channels (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                kind TEXT NOT NULL,
                enabled INTEGER NOT NULL DEFAULT 1,
                api_base_url TEXT,
                token_env TEXT,
                webhook_url_env TEXT,
                signing_secret_env TEXT,
                allowed_chat_ids_json TEXT NOT NULL DEFAULT '[]',
                poll_inbound INTEGER NOT NULL DEFAULT 0,
                created_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS dive_audit_logs (
                id TEXT PRIMARY KEY,
                request_id TEXT NOT NULL,
                command TEXT NOT NULL,
                summary TEXT NOT NULL,
                dry_run INTEGER NOT NULL DEFAULT 0,
                executed INTEGER NOT NULL DEFAULT 0,
                aborted INTEGER NOT NULL DEFAULT 0,
                risk_level TEXT NOT NULL,
                created_at INTEGER NOT NULL
            );

            CREATE INDEX IF NOT EXISTS idx_worktrees_repo ON worktrees(repo_id);
            CREATE INDEX IF NOT EXISTS idx_sessions_worktree ON sessions(worktree_id);
            CREATE INDEX IF NOT EXISTS idx_session_costs_worktree ON session_costs(worktree_id);
            CREATE INDEX IF NOT EXISTS idx_annotations_worktree ON review_annotations(worktree_id);
            CREATE INDEX IF NOT EXISTS idx_race_groups_repo ON race_groups(repo_id);
            CREATE INDEX IF NOT EXISTS idx_prompt_queue_session_status_pos ON prompt_queue(session_id, status, position);
            CREATE INDEX IF NOT EXISTS idx_checkpoints_worktree_seq ON worktree_checkpoints(worktree_id, seq DESC);
            CREATE INDEX IF NOT EXISTS idx_bot_messages_created ON bot_messages(created_at DESC);
            CREATE INDEX IF NOT EXISTS idx_bot_patrols_created ON bot_patrols(created_at ASC);
            CREATE INDEX IF NOT EXISTS idx_remote_channels_created ON remote_channels(created_at ASC);
            CREATE INDEX IF NOT EXISTS idx_dive_audit_logs_created ON dive_audit_logs(created_at DESC);
            "#,
        )?;

        // 向后兼容旧版 SQLite 数据库：幂等检查并补齐 race_entries Token 统计列
        ensure_table_columns(
            &conn,
            "race_entries",
            &[
                ("input_tokens", "INTEGER NOT NULL DEFAULT 0"),
                ("output_tokens", "INTEGER NOT NULL DEFAULT 0"),
                ("cache_read_tokens", "INTEGER NOT NULL DEFAULT 0"),
            ],
        )?;
        Ok(())
    }

    // ==================== 仓库 CRUD ====================

    /// 插入或按 root_path 幂等返回仓库记录
    pub fn insert_repo(&self, repo: &Repo) -> Result<(), StoreError> {
        let conn = self.conn.lock().expect("SQLite 互斥锁已中毒");
        conn.execute(
            "INSERT INTO repos (id, name, root_path, default_branch, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                repo.id,
                repo.name,
                repo.root_path,
                repo.default_branch,
                repo.created_at
            ],
        )?;
        Ok(())
    }

    /// 根据 ID 获取仓库
    pub fn get_repo(&self, repo_id: &str) -> Result<Option<Repo>, StoreError> {
        let conn = self.conn.lock().expect("SQLite 互斥锁已中毒");
        let repo = conn
            .query_row(
                "SELECT id, name, root_path, default_branch, created_at FROM repos WHERE id = ?1",
                params![repo_id],
                |row| {
                    Ok(Repo {
                        id: row.get(0)?,
                        name: row.get(1)?,
                        root_path: row.get(2)?,
                        default_branch: row.get(3)?,
                        created_at: row.get(4)?,
                    })
                },
            )
            .optional()?;
        Ok(repo)
    }

    /// 根据本地绝对路径查找已注册仓库
    pub fn get_repo_by_path(&self, root_path: &str) -> Result<Option<Repo>, StoreError> {
        let conn = self.conn.lock().expect("SQLite 互斥锁已中毒");
        let repo = conn
            .query_row(
                "SELECT id, name, root_path, default_branch, created_at FROM repos WHERE root_path = ?1",
                params![root_path],
                |row| {
                    Ok(Repo {
                        id: row.get(0)?,
                        name: row.get(1)?,
                        root_path: row.get(2)?,
                        default_branch: row.get(3)?,
                        created_at: row.get(4)?,
                    })
                },
            )
            .optional()?;
        Ok(repo)
    }

    /// 列出全部已注册仓库
    pub fn list_repos(&self) -> Result<Vec<Repo>, StoreError> {
        let conn = self.conn.lock().expect("SQLite 互斥锁已中毒");
        let mut stmt = conn.prepare(
            "SELECT id, name, root_path, default_branch, created_at FROM repos ORDER BY created_at ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(Repo {
                id: row.get(0)?,
                name: row.get(1)?,
                root_path: row.get(2)?,
                default_branch: row.get(3)?,
                created_at: row.get(4)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// 删除仓库记录（级联删除关联记录）
    pub fn delete_repo(&self, repo_id: &str) -> Result<bool, StoreError> {
        let conn = self.conn.lock().expect("SQLite 互斥锁已中毒");
        let affected = conn.execute("DELETE FROM repos WHERE id = ?1", params![repo_id])?;
        Ok(affected > 0)
    }

    // ==================== Worktree CRUD ====================

    /// 插入 Worktree 记录
    pub fn insert_worktree(&self, wt: &Worktree) -> Result<(), StoreError> {
        let status_str = enum_to_db(&wt.status)?;
        let conn = self.conn.lock().expect("SQLite 互斥锁已中毒");
        conn.execute(
            "INSERT INTO worktrees (id, repo_id, name, branch, base_ref, worktree_path, allocated_port, status, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                wt.id,
                wt.repo_id,
                wt.name,
                wt.branch,
                wt.base_ref,
                wt.worktree_path,
                wt.allocated_port as i64,
                status_str,
                wt.created_at
            ],
        )?;
        Ok(())
    }

    /// 查询单个 Worktree
    pub fn get_worktree(&self, worktree_id: &str) -> Result<Option<Worktree>, StoreError> {
        let conn = self.conn.lock().expect("SQLite 互斥锁已中毒");
        let row_opt = conn
            .query_row(
                "SELECT id, repo_id, name, branch, base_ref, worktree_path, allocated_port, status, created_at
                 FROM worktrees WHERE id = ?1",
                params![worktree_id],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, String>(4)?,
                        row.get::<_, String>(5)?,
                        row.get::<_, i64>(6)?,
                        row.get::<_, String>(7)?,
                        row.get::<_, i64>(8)?,
                    ))
                },
            )
            .optional()?;
        row_opt.map(row_to_worktree).transpose()
    }

    /// 列出 Worktree（可按 `repo_id` 和是否包含已归档筛选）
    pub fn list_worktrees(
        &self,
        repo_id: Option<&str>,
        include_archived: bool,
    ) -> Result<Vec<Worktree>, StoreError> {
        let conn = self.conn.lock().expect("SQLite 互斥锁已中毒");
        let mut sql = String::from(
            "SELECT id, repo_id, name, branch, base_ref, worktree_path, allocated_port, status, created_at
             FROM worktrees WHERE 1=1",
        );
        let mut raw_rows = Vec::new();
        if let Some(rid) = repo_id {
            sql.push_str(" AND repo_id = ?1");
            if !include_archived {
                sql.push_str(" AND status = 'active'");
            }
            sql.push_str(" ORDER BY created_at ASC");
            let mut stmt = conn.prepare(&sql)?;
            let mapped = stmt.query_map(params![rid], extract_worktree_tuple)?;
            for item in mapped {
                raw_rows.push(item?);
            }
        } else {
            if !include_archived {
                sql.push_str(" AND status = 'active'");
            }
            sql.push_str(" ORDER BY created_at ASC");
            let mut stmt = conn.prepare(&sql)?;
            let mapped = stmt.query_map([], extract_worktree_tuple)?;
            for item in mapped {
                raw_rows.push(item?);
            }
        }
        raw_rows.into_iter().map(row_to_worktree).collect()
    }

    /// 更新 Worktree 状态
    pub fn update_worktree_status(
        &self,
        worktree_id: &str,
        status: WorktreeStatus,
    ) -> Result<(), StoreError> {
        let status_str = enum_to_db(&status)?;
        let conn = self.conn.lock().expect("SQLite 互斥锁已中毒");
        conn.execute(
            "UPDATE worktrees SET status = ?1 WHERE id = ?2",
            params![status_str, worktree_id],
        )?;
        Ok(())
    }

    /// 查询所有活跃 Worktree 当前占用的隔离端口号
    pub fn list_active_allocated_ports(&self) -> Result<Vec<u16>, StoreError> {
        let conn = self.conn.lock().expect("SQLite 互斥锁已中毒");
        let mut stmt =
            conn.prepare("SELECT allocated_port FROM worktrees WHERE status = 'active'")?;
        let rows = stmt.query_map([], |row| row.get::<_, i64>(0))?;
        let mut ports = Vec::new();
        for p in rows {
            ports.push(p? as u16);
        }
        Ok(ports)
    }

    // ==================== Session CRUD ====================

    /// 获取历史最大 `stream_id`，用于重启后安全分配递增流 ID
    pub fn max_stream_id(&self) -> Result<u32, StoreError> {
        let conn = self.conn.lock().expect("SQLite 互斥锁已中毒");
        let max_id: Option<i64> =
            conn.query_row("SELECT MAX(stream_id) FROM sessions", [], |row| row.get(0))?;
        Ok(max_id.unwrap_or(0).max(0) as u32)
    }

    /// 插入新会话
    pub fn insert_session(&self, session: &Session) -> Result<(), StoreError> {
        let agent_str = enum_to_db(&session.agent_kind)?;
        let transport_str = enum_to_db(&session.transport_mode)?;
        let state_str = enum_to_db(&session.state)?;
        let conn = self.conn.lock().expect("SQLite 互斥锁已中毒");
        conn.execute(
            "INSERT INTO sessions (id, stream_id, worktree_id, agent_kind, transport_mode, state, pgid, resume_token, last_rss_bytes, peak_rss_bytes, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                session.id,
                session.stream_id as i64,
                session.worktree_id,
                agent_str,
                transport_str,
                state_str,
                session.pgid.map(|v| v as i64),
                session.resume_token,
                session.last_rss_bytes as i64,
                session.peak_rss_bytes as i64,
                session.updated_at
            ],
        )?;
        Ok(())
    }

    /// 按会话 ID 读取会话
    pub fn get_session(&self, session_id: &str) -> Result<Option<Session>, StoreError> {
        let conn = self.conn.lock().expect("SQLite 互斥锁已中毒");
        let row_opt = conn
            .query_row(
                "SELECT id, stream_id, worktree_id, agent_kind, transport_mode, state, pgid, resume_token, last_rss_bytes, peak_rss_bytes, updated_at
                 FROM sessions WHERE id = ?1",
                params![session_id],
                extract_session_tuple,
            )
            .optional()?;
        row_opt.map(row_to_session).transpose()
    }

    /// 获取 Worktree 关联的最新会话
    pub fn get_latest_session_for_worktree(
        &self,
        worktree_id: &str,
    ) -> Result<Option<Session>, StoreError> {
        let conn = self.conn.lock().expect("SQLite 互斥锁已中毒");
        let row_opt = conn
            .query_row(
                "SELECT id, stream_id, worktree_id, agent_kind, transport_mode, state, pgid, resume_token, last_rss_bytes, peak_rss_bytes, updated_at
                 FROM sessions WHERE worktree_id = ?1 ORDER BY updated_at DESC, stream_id DESC LIMIT 1",
                params![worktree_id],
                extract_session_tuple,
            )
            .optional()?;
        row_opt.map(row_to_session).transpose()
    }

    /// 按 `stream_id` 查询会话
    pub fn get_session_by_stream_id(&self, stream_id: u32) -> Result<Option<Session>, StoreError> {
        let conn = self.conn.lock().expect("SQLite 互斥锁已中毒");
        let row_opt = conn
            .query_row(
                "SELECT id, stream_id, worktree_id, agent_kind, transport_mode, state, pgid, resume_token, last_rss_bytes, peak_rss_bytes, updated_at
                 FROM sessions WHERE stream_id = ?1 ORDER BY updated_at DESC LIMIT 1",
                params![stream_id as i64],
                extract_session_tuple,
            )
            .optional()?;
        row_opt.map(row_to_session).transpose()
    }

    /// 列出全部非 `Done` 状态的活跃/挂起会话
    pub fn list_live_sessions(&self) -> Result<Vec<Session>, StoreError> {
        let conn = self.conn.lock().expect("SQLite 互斥锁已中毒");
        let mut stmt = conn.prepare(
            "SELECT id, stream_id, worktree_id, agent_kind, transport_mode, state, pgid, resume_token, last_rss_bytes, peak_rss_bytes, updated_at
             FROM sessions WHERE state != 'done' ORDER BY updated_at DESC",
        )?;
        let rows = stmt.query_map([], extract_session_tuple)?;
        let mut out = Vec::new();
        for item in rows {
            out.push(row_to_session(item?)?);
        }
        Ok(out)
    }

    /// 更新会话状态、PGID 与更新时间
    pub fn update_session_state(
        &self,
        session_id: &str,
        state: AgentState,
        pgid: Option<i32>,
        updated_at: i64,
    ) -> Result<(), StoreError> {
        let state_str = enum_to_db(&state)?;
        let conn = self.conn.lock().expect("SQLite 互斥锁已中毒");
        conn.execute(
            "UPDATE sessions SET state = ?1, pgid = COALESCE(?2, pgid), updated_at = ?3 WHERE id = ?4",
            params![state_str, pgid.map(|v| v as i64), updated_at, session_id],
        )?;
        Ok(())
    }

    /// 更新会话挂起状态与恢复令牌，并清空当前 PGID
    pub fn update_session_suspended(
        &self,
        session_id: &str,
        resume_token: &str,
        updated_at: i64,
    ) -> Result<(), StoreError> {
        let state_str = enum_to_db(&AgentState::Suspended)?;
        let conn = self.conn.lock().expect("SQLite 互斥锁已中毒");
        conn.execute(
            "UPDATE sessions SET state = ?1, pgid = NULL, resume_token = ?2, last_rss_bytes = 0, updated_at = ?3 WHERE id = ?4",
            params![state_str, resume_token, updated_at, session_id],
        )?;
        Ok(())
    }

    /// 更新会话进程树 PGID 与恢复后状态
    pub fn update_session_resumed(
        &self,
        session_id: &str,
        state: AgentState,
        pgid: Option<i32>,
        updated_at: i64,
    ) -> Result<(), StoreError> {
        let state_str = enum_to_db(&state)?;
        let conn = self.conn.lock().expect("SQLite 互斥锁已中毒");
        conn.execute(
            "UPDATE sessions SET state = ?1, pgid = ?2, updated_at = ?3 WHERE id = ?4",
            params![state_str, pgid.map(|v| v as i64), updated_at, session_id],
        )?;
        Ok(())
    }

    /// 刷新会话实时 RSS 与历史峰值 RSS
    pub fn update_session_rss(
        &self,
        session_id: &str,
        last_rss_bytes: u64,
        updated_at: i64,
    ) -> Result<(), StoreError> {
        let conn = self.conn.lock().expect("SQLite 互斥锁已中毒");
        conn.execute(
            "UPDATE sessions
             SET last_rss_bytes = ?1,
                 peak_rss_bytes = MAX(peak_rss_bytes, ?1),
                 updated_at = ?2
             WHERE id = ?3",
            params![last_rss_bytes as i64, updated_at, session_id],
        )?;
        // 同步刷新关联赛马记录的峰值内存
        conn.execute(
            "UPDATE race_entries
             SET peak_rss_bytes = MAX(peak_rss_bytes, ?1)
             WHERE session_id = ?2",
            params![last_rss_bytes as i64, session_id],
        )?;
        Ok(())
    }

    // ==================== 代码审阅批注 CRUD & 漂移检测 ====================

    /// 添加行内审阅批注
    pub fn insert_annotation(&self, ann: &ReviewAnnotation) -> Result<(), StoreError> {
        let side_str = enum_to_db(&ann.side)?;
        let status_str = enum_to_db(&ann.status)?;
        let conn = self.conn.lock().expect("SQLite 互斥锁已中毒");
        conn.execute(
            "INSERT INTO review_annotations
             (id, worktree_id, commit_hash, file_path, side, line_start, line_end, code_snippet, comment_body, status, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                ann.id,
                ann.worktree_id,
                ann.commit_hash,
                ann.file_path,
                side_str,
                ann.line_start as i64,
                ann.line_end as i64,
                ann.code_snippet,
                ann.comment_body,
                status_str,
                ann.created_at
            ],
        )?;
        Ok(())
    }

    /// 按 ID 查询单条批注
    pub fn get_annotation(&self, id: &str) -> Result<Option<ReviewAnnotation>, StoreError> {
        let conn = self.conn.lock().expect("SQLite 互斥锁已中毒");
        let row_opt = conn
            .query_row(
                "SELECT id, worktree_id, commit_hash, file_path, side, line_start, line_end, code_snippet, comment_body, status, created_at
                 FROM review_annotations WHERE id = ?1",
                params![id],
                extract_annotation_tuple,
            )
            .optional()?;
        row_opt.map(row_to_annotation).transpose()
    }

    /// 列出 Worktree 下的批注，并根据当前 `current_head` 自动识别基线漂移（将过期的 `open` 批注标记为 `outdated`）
    pub fn list_annotations_with_drift(
        &self,
        worktree_id: &str,
        current_head: &str,
    ) -> Result<Vec<ReviewAnnotation>, StoreError> {
        let conn = self.conn.lock().expect("SQLite 互斥锁已中毒");
        if !current_head.is_empty() {
            let outdated_str = enum_to_db(&AnnotationStatus::Outdated)?;
            let open_str = enum_to_db(&AnnotationStatus::Open)?;
            conn.execute(
                "UPDATE review_annotations
                 SET status = ?1
                 WHERE worktree_id = ?2 AND status = ?3 AND commit_hash != ?4",
                params![outdated_str, worktree_id, open_str, current_head],
            )?;
        }

        let mut stmt = conn.prepare(
            "SELECT id, worktree_id, commit_hash, file_path, side, line_start, line_end, code_snippet, comment_body, status, created_at
             FROM review_annotations WHERE worktree_id = ?1 ORDER BY created_at ASC",
        )?;
        let rows = stmt.query_map(params![worktree_id], extract_annotation_tuple)?;
        let mut out = Vec::new();
        for item in rows {
            out.push(row_to_annotation(item?)?);
        }
        Ok(out)
    }

    /// 统计指定 Worktree 下处于待处理（`status = 'open'`）状态的红笔批注数量
    pub fn count_open_annotations(&self, worktree_id: &str) -> Result<u32, StoreError> {
        let open_str = enum_to_db(&AnnotationStatus::Open)?;
        let conn = self.conn.lock().expect("SQLite 互斥锁已中毒");
        let count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM review_annotations WHERE worktree_id = ?1 AND status = ?2",
            params![worktree_id, open_str],
            |row| row.get(0),
        )?;
        Ok(count.max(0) as u32)
    }

    /// 更新批注正文或状态
    pub fn update_annotation(
        &self,
        id: &str,
        comment_body: Option<&str>,
        status: Option<AnnotationStatus>,
    ) -> Result<ReviewAnnotation, StoreError> {
        let existing = self
            .get_annotation(id)?
            .ok_or_else(|| StoreError::NotFound(format!("批注 {id}")))?;
        let new_body = comment_body.unwrap_or(&existing.comment_body);
        let new_status = status.unwrap_or(existing.status);
        let status_str = enum_to_db(&new_status)?;

        {
            let conn = self.conn.lock().expect("SQLite 互斥锁已中毒");
            conn.execute(
                "UPDATE review_annotations SET comment_body = ?1, status = ?2 WHERE id = ?3",
                params![new_body, status_str, id],
            )?;
        }
        self.get_annotation(id)?
            .ok_or_else(|| StoreError::NotFound(format!("批注 {id}")))
    }

    /// 删除单条批注
    pub fn delete_annotation(&self, id: &str) -> Result<bool, StoreError> {
        let conn = self.conn.lock().expect("SQLite 互斥锁已中毒");
        let affected = conn.execute("DELETE FROM review_annotations WHERE id = ?1", params![id])?;
        Ok(affected > 0)
    }

    /// 将多条批注批量更新为 `dispatched` 状态
    pub fn mark_annotations_dispatched(&self, ids: &[String]) -> Result<usize, StoreError> {
        let dispatched_str = enum_to_db(&AnnotationStatus::Dispatched)?;
        let conn = self.conn.lock().expect("SQLite 互斥锁已中毒");
        let mut count = 0;
        for id in ids {
            count += conn.execute(
                "UPDATE review_annotations SET status = ?1 WHERE id = ?2",
                params![dispatched_str, id],
            )?;
        }
        Ok(count)
    }

    // ==================== 赛马比稿 CRUD ====================

    /// 插入赛马任务组及其全部参赛分支条目
    pub fn insert_race(&self, race: &RaceGroup) -> Result<(), StoreError> {
        let status_str = enum_to_db(&race.status)?;
        let mut conn = self.conn.lock().expect("SQLite 互斥锁已中毒");
        let tx = conn.transaction()?;
        tx.execute(
            "INSERT INTO race_groups (id, repo_id, prompt_text, base_ref, verify_cmd, winner_wt_id, status, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                race.id,
                race.repo_id,
                race.prompt_text,
                race.base_ref,
                race.verify_cmd,
                race.winner_wt_id,
                status_str,
                race.created_at
            ],
        )?;
        for entry in &race.entries {
            let agent_str = enum_to_db(&entry.agent_kind)?;
            let state_str = enum_to_db(&entry.state)?;
            let verify_str = enum_to_db(&entry.verify_status)?;
            tx.execute(
                "INSERT INTO race_entries
                 (race_id, worktree_id, session_id, agent_kind, state, verify_status, verify_output, duration_ms, peak_rss_bytes, files_changed, lines_added, lines_deleted, estimated_cost_usd, input_tokens, output_tokens, cache_read_tokens)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)",
                params![
                    entry.race_id,
                    entry.worktree_id,
                    entry.session_id,
                    agent_str,
                    state_str,
                    verify_str,
                    entry.verify_output,
                    entry.duration_ms as i64,
                    entry.peak_rss_bytes as i64,
                    entry.files_changed as i64,
                    entry.lines_added as i64,
                    entry.lines_deleted as i64,
                    entry.estimated_cost_usd,
                    entry.input_tokens as i64,
                    entry.output_tokens as i64,
                    entry.cache_read_tokens as i64
                ],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// 读取单个赛马组及其下属参赛条目
    pub fn get_race(&self, race_id: &str) -> Result<Option<RaceGroup>, StoreError> {
        let mut races = self.list_races(Some(race_id), None)?;
        Ok(races.pop())
    }

    /// 查询赛马组列表（可按 `race_id` 或 `repo_id` 筛选）
    pub fn list_races(
        &self,
        race_id: Option<&str>,
        repo_id: Option<&str>,
    ) -> Result<Vec<RaceGroup>, StoreError> {
        let conn = self.conn.lock().expect("SQLite 互斥锁已中毒");
        let mut raw_groups = Vec::new();
        match (race_id, repo_id) {
            (Some(rid), _) => {
                let mut stmt = conn.prepare(
                    "SELECT id, repo_id, prompt_text, base_ref, verify_cmd, winner_wt_id, status, created_at
                     FROM race_groups WHERE id = ?1 ORDER BY created_at DESC",
                )?;
                let rows = stmt.query_map(params![rid], extract_race_group_tuple)?;
                for r in rows {
                    raw_groups.push(r?);
                }
            }
            (None, Some(repoid)) => {
                let mut stmt = conn.prepare(
                    "SELECT id, repo_id, prompt_text, base_ref, verify_cmd, winner_wt_id, status, created_at
                     FROM race_groups WHERE repo_id = ?1 ORDER BY created_at DESC",
                )?;
                let rows = stmt.query_map(params![repoid], extract_race_group_tuple)?;
                for r in rows {
                    raw_groups.push(r?);
                }
            }
            (None, None) => {
                let mut stmt = conn.prepare(
                    "SELECT id, repo_id, prompt_text, base_ref, verify_cmd, winner_wt_id, status, created_at
                     FROM race_groups ORDER BY created_at DESC",
                )?;
                let rows = stmt.query_map([], extract_race_group_tuple)?;
                for r in rows {
                    raw_groups.push(r?);
                }
            }
        }

        let mut result = Vec::with_capacity(raw_groups.len());
        for (id, repo_id, prompt_text, base_ref, verify_cmd, winner_wt_id, status_s, created_at) in
            raw_groups
        {
            let status: RaceStatus = db_to_enum(&status_s)?;
            let mut stmt = conn.prepare(
                "SELECT re.race_id, re.worktree_id, re.session_id, re.agent_kind, re.state,
                        re.verify_status, re.verify_output, re.duration_ms, re.peak_rss_bytes,
                        re.files_changed, re.lines_added, re.lines_deleted,
                        CASE
                            WHEN re.estimated_cost_usd IS NULL AND sc.session_id IS NULL THEN NULL
                            WHEN re.estimated_cost_usd IS NULL AND (sc.estimated_cost_usd <= 0.0 AND sc.input_tokens = 0 AND sc.output_tokens = 0 AND sc.cache_read_tokens = 0) THEN NULL
                            WHEN sc.session_id IS NOT NULL AND sc.estimated_cost_usd >= COALESCE(re.estimated_cost_usd, 0.0) THEN sc.estimated_cost_usd
                            ELSE re.estimated_cost_usd
                        END AS merged_cost_usd,
                        MAX(COALESCE(re.input_tokens, 0), COALESCE(sc.input_tokens, 0)) AS merged_input_tokens,
                        MAX(COALESCE(re.output_tokens, 0), COALESCE(sc.output_tokens, 0)) AS merged_output_tokens,
                        MAX(COALESCE(re.cache_read_tokens, 0), COALESCE(sc.cache_read_tokens, 0)) AS merged_cache_read_tokens
                 FROM race_entries re
                 LEFT JOIN session_costs sc ON sc.session_id = re.session_id
                 WHERE re.race_id = ?1",
            )?;
            let entry_rows = stmt.query_map(params![&id], extract_race_entry_tuple)?;
            let mut entries = Vec::new();
            for er in entry_rows {
                entries.push(row_to_race_entry(er?)?);
            }
            result.push(RaceGroup {
                id,
                repo_id,
                prompt_text,
                base_ref,
                verify_cmd,
                winner_wt_id,
                status,
                entries,
                created_at,
            });
        }
        Ok(result)
    }

    /// 更新指定赛马参赛条目的验证状态、输出、耗时与 diff 统计
    pub fn update_race_entry(&self, entry: &RaceEntry) -> Result<(), StoreError> {
        let state_str = enum_to_db(&entry.state)?;
        let verify_str = enum_to_db(&entry.verify_status)?;
        let conn = self.conn.lock().expect("SQLite 互斥锁已中毒");
        conn.execute(
            "UPDATE race_entries
             SET state = ?1,
                 verify_status = ?2,
                 verify_output = ?3,
                 duration_ms = ?4,
                 peak_rss_bytes = MAX(peak_rss_bytes, ?5),
                 files_changed = ?6,
                 lines_added = ?7,
                 lines_deleted = ?8,
                 estimated_cost_usd = ?9,
                 input_tokens = MAX(input_tokens, ?10),
                 output_tokens = MAX(output_tokens, ?11),
                 cache_read_tokens = MAX(cache_read_tokens, ?12)
             WHERE race_id = ?13 AND worktree_id = ?14",
            params![
                state_str,
                verify_str,
                entry.verify_output,
                entry.duration_ms as i64,
                entry.peak_rss_bytes as i64,
                entry.files_changed as i64,
                entry.lines_added as i64,
                entry.lines_deleted as i64,
                entry.estimated_cost_usd,
                entry.input_tokens as i64,
                entry.output_tokens as i64,
                entry.cache_read_tokens as i64,
                entry.race_id,
                entry.worktree_id
            ],
        )?;
        Ok(())
    }

    /// 同步会话状态变化到关联赛马条目（如存在）
    pub fn sync_session_state_to_race(
        &self,
        session_id: &str,
        state: AgentState,
    ) -> Result<(), StoreError> {
        let state_str = enum_to_db(&state)?;
        let conn = self.conn.lock().expect("SQLite 互斥锁已中毒");
        conn.execute(
            "UPDATE race_entries SET state = ?1 WHERE session_id = ?2",
            params![state_str, session_id],
        )?;
        Ok(())
    }

    /// 选定赛马优胜分支并结束赛马
    pub fn update_race_winner(
        &self,
        race_id: &str,
        winner_wt_id: &str,
        status: RaceStatus,
    ) -> Result<(), StoreError> {
        let status_str = enum_to_db(&status)?;
        let conn = self.conn.lock().expect("SQLite 互斥锁已中毒");
        conn.execute(
            "UPDATE race_groups SET winner_wt_id = ?1, status = ?2 WHERE id = ?3",
            params![winner_wt_id, status_str, race_id],
        )?;
        Ok(())
    }

    // ==================== Steering Queue 排队指令 CRUD ====================

    /// 将一条指令追加到目标会话的排队队列末尾（自动分配递增 `position`）
    pub fn enqueue_prompt(
        &self,
        session_id: &str,
        worktree_id: &str,
        prompt_text: &str,
    ) -> Result<QueuedPromptItem, StoreError> {
        self.insert_prompt_with_status(
            session_id,
            worktree_id,
            prompt_text,
            QueuedPromptStatus::Pending,
            None,
        )
    }

    /// 记录一条立即派发执行的指令为 `dispatched` 状态（用于空闲会话直发审计）
    pub fn insert_dispatched_prompt(
        &self,
        session_id: &str,
        worktree_id: &str,
        prompt_text: &str,
    ) -> Result<QueuedPromptItem, StoreError> {
        let ts = now_ms();
        self.insert_prompt_with_status(
            session_id,
            worktree_id,
            prompt_text,
            QueuedPromptStatus::Dispatched,
            Some(ts),
        )
    }

    fn insert_prompt_with_status(
        &self,
        session_id: &str,
        worktree_id: &str,
        prompt_text: &str,
        status: QueuedPromptStatus,
        dispatched_at: Option<i64>,
    ) -> Result<QueuedPromptItem, StoreError> {
        let status_str = enum_to_db(&status)?;
        let mut conn = self.conn.lock().expect("SQLite 互斥锁已中毒");
        let tx = conn.transaction()?;
        let max_pos: i64 = tx.query_row(
            "SELECT COALESCE(MAX(position), 0) FROM prompt_queue WHERE session_id = ?1",
            params![session_id],
            |row| row.get(0),
        )?;
        let position = max_pos.max(0) + 1;
        let created_at = dispatched_at.unwrap_or_else(now_ms);
        let item = QueuedPromptItem {
            id: format!("q-{}", Uuid::new_v4()),
            session_id: session_id.to_string(),
            worktree_id: worktree_id.to_string(),
            prompt_text: prompt_text.to_string(),
            position,
            status,
            created_at,
            dispatched_at,
        };
        tx.execute(
            "INSERT INTO prompt_queue (id, session_id, worktree_id, prompt_text, position, status, created_at, dispatched_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                item.id,
                item.session_id,
                item.worktree_id,
                item.prompt_text,
                item.position,
                status_str,
                item.created_at,
                item.dispatched_at
            ],
        )?;
        tx.commit()?;
        Ok(item)
    }

    /// 按 ID 查询单条排队指令
    pub fn get_queued_prompt(&self, id: &str) -> Result<Option<QueuedPromptItem>, StoreError> {
        let conn = self.conn.lock().expect("SQLite 互斥锁已中毒");
        let row_opt = conn
            .query_row(
                "SELECT id, session_id, worktree_id, prompt_text, position, status, created_at, dispatched_at
                 FROM prompt_queue WHERE id = ?1",
                params![id],
                extract_queued_prompt_tuple,
            )
            .optional()?;
        row_opt.map(row_to_queued_prompt).transpose()
    }

    /// 列出会话的排队指令（按 `position` 升序；`include_history=true` 时包含已派发与已取消记录）
    pub fn list_queued_prompts(
        &self,
        session_id: &str,
        include_history: bool,
    ) -> Result<Vec<QueuedPromptItem>, StoreError> {
        let pending_str = enum_to_db(&QueuedPromptStatus::Pending)?;
        let conn = self.conn.lock().expect("SQLite 互斥锁已中毒");
        let mut raw_rows = Vec::new();
        if include_history {
            let mut stmt = conn.prepare(
                "SELECT id, session_id, worktree_id, prompt_text, position, status, created_at, dispatched_at
                 FROM prompt_queue
                 WHERE session_id = ?1
                 ORDER BY CASE WHEN status = ?2 THEN 0 ELSE 1 END ASC, position ASC, created_at ASC",
            )?;
            let mapped = stmt.query_map(params![session_id, pending_str], extract_queued_prompt_tuple)?;
            for item in mapped {
                raw_rows.push(item?);
            }
        } else {
            let mut stmt = conn.prepare(
                "SELECT id, session_id, worktree_id, prompt_text, position, status, created_at, dispatched_at
                 FROM prompt_queue
                 WHERE session_id = ?1 AND status = ?2
                 ORDER BY position ASC, created_at ASC",
            )?;
            let mapped = stmt.query_map(params![session_id, pending_str], extract_queued_prompt_tuple)?;
            for item in mapped {
                raw_rows.push(item?);
            }
        }
        raw_rows.into_iter().map(row_to_queued_prompt).collect()
    }

    /// 原子弹出会话队列中下一条 `pending` 指令，并标记为 `dispatched` 与记录 `dispatched_at`
    pub fn pop_next_pending_prompt(
        &self,
        session_id: &str,
    ) -> Result<Option<QueuedPromptItem>, StoreError> {
        let pending_str = enum_to_db(&QueuedPromptStatus::Pending)?;
        let dispatched_str = enum_to_db(&QueuedPromptStatus::Dispatched)?;
        let mut conn = self.conn.lock().expect("SQLite 互斥锁已中毒");
        let tx = conn.transaction()?;

        let next_opt = tx
            .query_row(
                "SELECT id, session_id, worktree_id, prompt_text, position, status, created_at, dispatched_at
                 FROM prompt_queue
                 WHERE session_id = ?1 AND status = ?2
                 ORDER BY position ASC, created_at ASC
                 LIMIT 1",
                params![session_id, pending_str],
                extract_queued_prompt_tuple,
            )
            .optional()?;

        let Some(row) = next_opt else {
            return Ok(None);
        };
        let mut item = row_to_queued_prompt(row)?;
        let ts = now_ms();
        let updated = tx.execute(
            "UPDATE prompt_queue SET status = ?1, dispatched_at = ?2 WHERE id = ?3 AND status = ?4",
            params![dispatched_str, ts, item.id, pending_str],
        )?;
        if updated == 0 {
            return Ok(None);
        }
        tx.commit()?;
        item.status = QueuedPromptStatus::Dispatched;
        item.dispatched_at = Some(ts);
        Ok(Some(item))
    }

    /// 若自动派发写入底层会话失败，将已弹出的指令安全回滚为 `pending` 避免丢失
    pub fn restore_pending_prompt(&self, id: &str) -> Result<(), StoreError> {
        let pending_str = enum_to_db(&QueuedPromptStatus::Pending)?;
        let conn = self.conn.lock().expect("SQLite 互斥锁已中毒");
        conn.execute(
            "UPDATE prompt_queue SET status = ?1, dispatched_at = NULL WHERE id = ?2",
            params![pending_str, id],
        )?;
        Ok(())
    }

    /// 从队列中取消移除指定 `pending` 指令（标记为 `cancelled`）
    pub fn remove_queued_prompt(&self, id: &str) -> Result<bool, StoreError> {
        let pending_str = enum_to_db(&QueuedPromptStatus::Pending)?;
        let cancelled_str = enum_to_db(&QueuedPromptStatus::Cancelled)?;
        let conn = self.conn.lock().expect("SQLite 互斥锁已中毒");
        let affected = conn.execute(
            "UPDATE prompt_queue SET status = ?1 WHERE id = ?2 AND status = ?3",
            params![cancelled_str, id, pending_str],
        )?;
        Ok(affected > 0)
    }

    /// 将指定 `pending` 指令置顶为队列第一顺位（设为当前最小 `position - 1`）
    pub fn promote_queued_prompt(&self, id: &str) -> Result<QueuedPromptItem, StoreError> {
        let pending_str = enum_to_db(&QueuedPromptStatus::Pending)?;
        let mut conn = self.conn.lock().expect("SQLite 互斥锁已中毒");
        let tx = conn.transaction()?;

        let row_opt = tx
            .query_row(
                "SELECT id, session_id, worktree_id, prompt_text, position, status, created_at, dispatched_at
                 FROM prompt_queue WHERE id = ?1",
                params![id],
                extract_queued_prompt_tuple,
            )
            .optional()?;

        let Some(row) = row_opt else {
            return Err(StoreError::NotFound(format!("排队指令 {id}")));
        };
        let mut item = row_to_queued_prompt(row)?;
        if item.status != QueuedPromptStatus::Pending {
            return Err(StoreError::NotFound(format!("待发送排队指令 {id}")));
        }

        let min_pos: i64 = tx.query_row(
            "SELECT COALESCE(MIN(position), 0) FROM prompt_queue WHERE session_id = ?1 AND status = ?2",
            params![item.session_id, pending_str],
            |row| row.get(0),
        )?;
        let new_pos = min_pos - 1;
        tx.execute(
            "UPDATE prompt_queue SET position = ?1 WHERE id = ?2",
            params![new_pos, item.id],
        )?;
        tx.commit()?;
        item.position = new_pos;
        Ok(item)
    }

    /// 清空指定会话全部待发送指令，返回被清理条数
    pub fn clear_pending_queue(&self, session_id: &str) -> Result<usize, StoreError> {
        let pending_str = enum_to_db(&QueuedPromptStatus::Pending)?;
        let cancelled_str = enum_to_db(&QueuedPromptStatus::Cancelled)?;
        let conn = self.conn.lock().expect("SQLite 互斥锁已中毒");
        let affected = conn.execute(
            "UPDATE prompt_queue SET status = ?1 WHERE session_id = ?2 AND status = ?3",
            params![cancelled_str, session_id, pending_str],
        )?;
        Ok(affected)
    }

    /// 统计指定会话当前处于 `pending` 状态的排队指令数量
    pub fn count_pending_queue(&self, session_id: &str) -> Result<usize, StoreError> {
        let pending_str = enum_to_db(&QueuedPromptStatus::Pending)?;
        let conn = self.conn.lock().expect("SQLite 互斥锁已中毒");
        let count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM prompt_queue WHERE session_id = ?1 AND status = ?2",
            params![session_id, pending_str],
            |row| row.get(0),
        )?;
        Ok(count.max(0) as usize)
    }

    // ==================== Worktree 轮次快照 CRUD ====================

    /// 获取指定 Worktree 下一个单调递增的快照轮次序号（从 1 开始）
    pub fn next_checkpoint_seq(&self, worktree_id: &str) -> Result<u32, StoreError> {
        let conn = self.conn.lock().expect("SQLite 互斥锁已中毒");
        let max_seq: i64 = conn.query_row(
            "SELECT COALESCE(MAX(seq), 0) FROM worktree_checkpoints WHERE worktree_id = ?1",
            params![worktree_id],
            |row| row.get(0),
        )?;
        Ok((max_seq.max(0) as u32).saturating_add(1))
    }

    /// 插入一条新的 Worktree 轮次快照元数据记录
    pub fn insert_checkpoint(&self, cp: &WorktreeCheckpoint) -> Result<(), StoreError> {
        let trigger_str = enum_to_db(&cp.trigger)?;
        let conn = self.conn.lock().expect("SQLite 互斥锁已中毒");
        conn.execute(
            "INSERT INTO worktree_checkpoints
             (id, worktree_id, seq, label, trigger, head_commit, snapshot_oid, snapshot_ref, files_changed, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                cp.id,
                cp.worktree_id,
                cp.seq as i64,
                cp.label,
                trigger_str,
                cp.head_commit,
                cp.snapshot_oid,
                cp.snapshot_ref,
                cp.files_changed as i64,
                cp.created_at
            ],
        )?;
        Ok(())
    }

    /// 按快照 ID 查询单条快照记录
    pub fn get_checkpoint(&self, id: &str) -> Result<Option<WorktreeCheckpoint>, StoreError> {
        let conn = self.conn.lock().expect("SQLite 互斥锁已中毒");
        let row_opt = conn
            .query_row(
                "SELECT id, worktree_id, seq, label, trigger, head_commit, snapshot_oid, snapshot_ref, files_changed, created_at
                 FROM worktree_checkpoints WHERE id = ?1",
                params![id],
                extract_checkpoint_tuple,
            )
            .optional()?;
        row_opt.map(row_to_checkpoint).transpose()
    }

    /// 列出指定 Worktree 的全部快照（按 `seq DESC` 倒序返回，最新快照在前）
    pub fn list_checkpoints(&self, worktree_id: &str) -> Result<Vec<WorktreeCheckpoint>, StoreError> {
        let conn = self.conn.lock().expect("SQLite 互斥锁已中毒");
        let mut stmt = conn.prepare(
            "SELECT id, worktree_id, seq, label, trigger, head_commit, snapshot_oid, snapshot_ref, files_changed, created_at
             FROM worktree_checkpoints
             WHERE worktree_id = ?1
             ORDER BY seq DESC, created_at DESC",
        )?;
        let rows = stmt.query_map(params![worktree_id], extract_checkpoint_tuple)?;
        let mut out = Vec::new();
        for item in rows {
            out.push(row_to_checkpoint(item?)?);
        }
        Ok(out)
    }

    /// 按快照 ID 删除快照记录
    pub fn delete_checkpoint(&self, id: &str) -> Result<bool, StoreError> {
        let conn = self.conn.lock().expect("SQLite 互斥锁已中毒");
        let affected = conn.execute("DELETE FROM worktree_checkpoints WHERE id = ?1", params![id])?;
        Ok(affected > 0)
    }

    /// 统计指定 Worktree 当前保存的快照总数
    pub fn count_checkpoints(&self, worktree_id: &str) -> Result<u32, StoreError> {
        let conn = self.conn.lock().expect("SQLite 互斥锁已中毒");
        let count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM worktree_checkpoints WHERE worktree_id = ?1",
            params![worktree_id],
            |row| row.get(0),
        )?;
        Ok(count.max(0) as u32)
    }

    // ==================== 会话 Token / USD 实时成本账单 CRUD ====================

    /// 幂等写入或单调更新指定会话的 Token 用量与费用记录
    pub fn upsert_session_cost(&self, usage: &SessionCostUsage) -> Result<(), StoreError> {
        let agent_str = enum_to_db(&usage.agent_kind)?;
        let source_str = enum_to_db(&usage.source)?;
        let conn = self.conn.lock().expect("SQLite 互斥锁已中毒");
        conn.execute(
            "INSERT INTO session_costs
             (session_id, worktree_id, agent_kind, input_tokens, output_tokens, cache_read_tokens, cache_write_tokens, estimated_cost_usd, model_hint, source, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
             ON CONFLICT(session_id) DO UPDATE SET
                 input_tokens = MAX(session_costs.input_tokens, excluded.input_tokens),
                 output_tokens = MAX(session_costs.output_tokens, excluded.output_tokens),
                 cache_read_tokens = MAX(session_costs.cache_read_tokens, excluded.cache_read_tokens),
                 cache_write_tokens = MAX(session_costs.cache_write_tokens, excluded.cache_write_tokens),
                 estimated_cost_usd = MAX(session_costs.estimated_cost_usd, excluded.estimated_cost_usd),
                 model_hint = COALESCE(excluded.model_hint, session_costs.model_hint),
                 source = excluded.source,
                 updated_at = MAX(session_costs.updated_at, excluded.updated_at)",
            params![
                usage.session_id,
                usage.worktree_id,
                agent_str,
                usage.input_tokens as i64,
                usage.output_tokens as i64,
                usage.cache_read_tokens as i64,
                usage.cache_write_tokens as i64,
                usage.estimated_cost_usd,
                usage.model_hint,
                source_str,
                usage.updated_at,
            ],
        )?;
        Ok(())
    }

    /// 按会话 ID 查询成本记录
    pub fn get_session_cost(&self, session_id: &str) -> Result<Option<SessionCostUsage>, StoreError> {
        let conn = self.conn.lock().expect("SQLite 互斥锁已中毒");
        let row_opt = conn
            .query_row(
                "SELECT session_id, worktree_id, agent_kind, input_tokens, output_tokens,
                        cache_read_tokens, cache_write_tokens, estimated_cost_usd,
                        model_hint, source, updated_at
                 FROM session_costs WHERE session_id = ?1",
                params![session_id],
                extract_session_cost_tuple,
            )
            .optional()?;
        row_opt.map(row_to_session_cost).transpose()
    }

    /// 列出全部已采集的会话成本明细（按最近更新时间倒序）
    pub fn list_session_costs(&self) -> Result<Vec<SessionCostUsage>, StoreError> {
        let conn = self.conn.lock().expect("SQLite 互斥锁已中毒");
        let mut stmt = conn.prepare(
            "SELECT session_id, worktree_id, agent_kind, input_tokens, output_tokens,
                    cache_read_tokens, cache_write_tokens, estimated_cost_usd,
                    model_hint, source, updated_at
             FROM session_costs
             ORDER BY updated_at DESC, session_id ASC",
        )?;
        let rows = stmt.query_map([], extract_session_cost_tuple)?;
        let mut out = Vec::new();
        for item in rows {
            out.push(row_to_session_cost(item?)?);
        }
        Ok(out)
    }

    /// 汇总全局 Token 与 USD 成本账单
    pub fn get_cost_summary(&self) -> Result<CostSummary, StoreError> {
        let sessions = self.list_session_costs()?;
        let mut total_cost_usd = 0.0_f64;
        let mut total_input_tokens = 0_u64;
        let mut total_output_tokens = 0_u64;
        let mut total_cache_read_tokens = 0_u64;

        for s in &sessions {
            total_cost_usd += s.estimated_cost_usd;
            total_input_tokens = total_input_tokens.saturating_add(s.input_tokens);
            total_output_tokens = total_output_tokens.saturating_add(s.output_tokens);
            total_cache_read_tokens = total_cache_read_tokens.saturating_add(s.cache_read_tokens);
        }
        let rounded_usd = (total_cost_usd * 1_000_000.0).round() / 1_000_000.0;

        Ok(CostSummary {
            total_cost_usd: rounded_usd,
            total_input_tokens,
            total_output_tokens,
            total_cache_read_tokens,
            sessions,
            sampled_at: now_ms(),
        })
    }

    // ==================== Personal Bot 对话历史持久化 CRUD ====================

    /// 插入一条 Personal Bot 对话消息（含工具调用明细快照）
    pub fn insert_bot_message(&self, msg: &BotMessage) -> Result<(), StoreError> {
        let role_str = enum_to_db(&msg.role)?;
        let tool_calls_json = serde_json::to_string(&msg.tool_calls)?;
        let conn = self.conn.lock().expect("SQLite 互斥锁已中毒");
        conn.execute(
            "INSERT INTO bot_messages (id, role, content, source, tool_calls_json, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                msg.id,
                role_str,
                msg.content,
                msg.source,
                tool_calls_json,
                msg.created_at,
            ],
        )?;
        Ok(())
    }

    /// 按时间正序返回最近 `limit` 条 Personal Bot 对话历史
    pub fn list_bot_messages(&self, limit: usize) -> Result<Vec<BotMessage>, StoreError> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let capped_limit = limit.min(1000) as i64;
        let conn = self.conn.lock().expect("SQLite 互斥锁已中毒");
        let mut stmt = conn.prepare(
            "SELECT id, role, content, source, tool_calls_json, created_at
             FROM (
                 SELECT id, role, content, source, tool_calls_json, created_at, rowid AS seq
                 FROM bot_messages
                 ORDER BY created_at DESC, rowid DESC
                 LIMIT ?1
             )
             ORDER BY created_at ASC, seq ASC",
        )?;
        let rows = stmt.query_map(params![capped_limit], extract_bot_message_tuple)?;
        let mut out = Vec::new();
        for item in rows {
            out.push(row_to_bot_message(item?)?);
        }
        Ok(out)
    }

    /// 清空全部 Personal Bot 对话历史，返回被删除消息条数
    pub fn clear_bot_messages(&self) -> Result<usize, StoreError> {
        let conn = self.conn.lock().expect("SQLite 互斥锁已中毒");
        let affected = conn.execute("DELETE FROM bot_messages", [])?;
        Ok(affected)
    }

    // ==================== Personal Bot 定时巡逻 CRUD ====================

    /// 新增定时巡逻任务
    pub fn insert_patrol(&self, patrol: &BotPatrolJob) -> Result<(), StoreError> {
        let conn = self.conn.lock().expect("SQLite 互斥锁已中毒");
        conn.execute(
            "INSERT INTO bot_patrols (
                id, name, prompt, interval_minutes, enabled, notify_channels,
                last_run_at, last_summary, last_success, created_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                patrol.id,
                patrol.name,
                patrol.prompt,
                patrol.interval_minutes as i64,
                i64::from(patrol.enabled),
                i64::from(patrol.notify_channels),
                patrol.last_run_at,
                patrol.last_summary,
                patrol.last_success.map(i64::from),
                patrol.created_at,
            ],
        )?;
        Ok(())
    }

    /// 按 ID 查询单条定时巡逻任务
    pub fn get_patrol(&self, patrol_id: &str) -> Result<Option<BotPatrolJob>, StoreError> {
        let conn = self.conn.lock().expect("SQLite 互斥锁已中毒");
        let row_opt = conn
            .query_row(
                "SELECT id, name, prompt, interval_minutes, enabled, notify_channels,
                        last_run_at, last_summary, last_success, created_at
                 FROM bot_patrols WHERE id = ?1",
                params![patrol_id],
                extract_patrol_tuple,
            )
            .optional()?;
        Ok(row_opt.map(row_to_patrol))
    }

    /// 按创建时间正序列出全部定时巡逻任务
    pub fn list_patrols(&self) -> Result<Vec<BotPatrolJob>, StoreError> {
        let conn = self.conn.lock().expect("SQLite 互斥锁已中毒");
        let mut stmt = conn.prepare(
            "SELECT id, name, prompt, interval_minutes, enabled, notify_channels,
                    last_run_at, last_summary, last_success, created_at
             FROM bot_patrols ORDER BY created_at ASC, rowid ASC",
        )?;
        let rows = stmt.query_map([], extract_patrol_tuple)?;
        let mut out = Vec::new();
        for item in rows {
            out.push(row_to_patrol(item?));
        }
        Ok(out)
    }

    /// 启停指定巡逻任务，返回更新后的任务记录
    pub fn toggle_patrol(
        &self,
        patrol_id: &str,
        enabled: bool,
    ) -> Result<Option<BotPatrolJob>, StoreError> {
        let conn = self.conn.lock().expect("SQLite 互斥锁已中毒");
        let affected = conn.execute(
            "UPDATE bot_patrols SET enabled = ?1 WHERE id = ?2",
            params![i64::from(enabled), patrol_id],
        )?;
        if affected == 0 {
            return Ok(None);
        }
        let row_opt = conn
            .query_row(
                "SELECT id, name, prompt, interval_minutes, enabled, notify_channels,
                        last_run_at, last_summary, last_success, created_at
                 FROM bot_patrols WHERE id = ?1",
                params![patrol_id],
                extract_patrol_tuple,
            )
            .optional()?;
        Ok(row_opt.map(row_to_patrol))
    }

    /// 记录一次巡逻执行的时间、摘要与成功状态
    pub fn record_patrol_run(
        &self,
        patrol_id: &str,
        run_at: i64,
        summary: &str,
        success: bool,
    ) -> Result<Option<BotPatrolJob>, StoreError> {
        let conn = self.conn.lock().expect("SQLite 互斥锁已中毒");
        let affected = conn.execute(
            "UPDATE bot_patrols
             SET last_run_at = ?1, last_summary = ?2, last_success = ?3
             WHERE id = ?4",
            params![run_at, summary, i64::from(success), patrol_id],
        )?;
        if affected == 0 {
            return Ok(None);
        }
        let row_opt = conn
            .query_row(
                "SELECT id, name, prompt, interval_minutes, enabled, notify_channels,
                        last_run_at, last_summary, last_success, created_at
                 FROM bot_patrols WHERE id = ?1",
                params![patrol_id],
                extract_patrol_tuple,
            )
            .optional()?;
        Ok(row_opt.map(row_to_patrol))
    }

    /// 删除定时巡逻任务
    pub fn delete_patrol(&self, patrol_id: &str) -> Result<bool, StoreError> {
        let conn = self.conn.lock().expect("SQLite 互斥锁已中毒");
        let affected = conn.execute("DELETE FROM bot_patrols WHERE id = ?1", params![patrol_id])?;
        Ok(affected > 0)
    }

    // ==================== 零端口远程消息通道 CRUD ====================

    /// 插入或按 ID 幂等更新远程消息通道配置
    pub fn upsert_channel(&self, channel: &RemoteChannelConfig) -> Result<(), StoreError> {
        let kind_str = enum_to_db(&channel.kind)?;
        let chat_ids_json = serde_json::to_string(&channel.allowed_chat_ids)?;
        let conn = self.conn.lock().expect("SQLite 互斥锁已中毒");
        conn.execute(
            "INSERT INTO remote_channels (
                id, name, kind, enabled, api_base_url, token_env,
                webhook_url_env, signing_secret_env, allowed_chat_ids_json,
                poll_inbound, created_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
             ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                kind = excluded.kind,
                enabled = excluded.enabled,
                api_base_url = excluded.api_base_url,
                token_env = excluded.token_env,
                webhook_url_env = excluded.webhook_url_env,
                signing_secret_env = excluded.signing_secret_env,
                allowed_chat_ids_json = excluded.allowed_chat_ids_json,
                poll_inbound = excluded.poll_inbound",
            params![
                channel.id,
                channel.name,
                kind_str,
                i64::from(channel.enabled),
                channel.api_base_url,
                channel.token_env,
                channel.webhook_url_env,
                channel.signing_secret_env,
                chat_ids_json,
                i64::from(channel.poll_inbound),
                channel.created_at,
            ],
        )?;
        Ok(())
    }

    /// 按 ID 获取单个远程通道配置
    pub fn get_channel(&self, channel_id: &str) -> Result<Option<RemoteChannelConfig>, StoreError> {
        let conn = self.conn.lock().expect("SQLite 互斥锁已中毒");
        let row_opt = conn
            .query_row(
                "SELECT id, name, kind, enabled, api_base_url, token_env,
                        webhook_url_env, signing_secret_env, allowed_chat_ids_json,
                        poll_inbound, created_at
                 FROM remote_channels WHERE id = ?1",
                params![channel_id],
                extract_channel_tuple,
            )
            .optional()?;
        row_opt.map(row_to_channel).transpose()
    }

    /// 按创建时间正序列出全部远程通道配置
    pub fn list_channels(&self) -> Result<Vec<RemoteChannelConfig>, StoreError> {
        let conn = self.conn.lock().expect("SQLite 互斥锁已中毒");
        let mut stmt = conn.prepare(
            "SELECT id, name, kind, enabled, api_base_url, token_env,
                    webhook_url_env, signing_secret_env, allowed_chat_ids_json,
                    poll_inbound, created_at
             FROM remote_channels ORDER BY created_at ASC, rowid ASC",
        )?;
        let rows = stmt.query_map([], extract_channel_tuple)?;
        let mut out = Vec::new();
        for item in rows {
            out.push(row_to_channel(item?)?);
        }
        Ok(out)
    }

    /// 删除指定远程通道配置
    pub fn delete_channel(&self, channel_id: &str) -> Result<bool, StoreError> {
        let conn = self.conn.lock().expect("SQLite 互斥锁已中毒");
        let affected = conn.execute(
            "DELETE FROM remote_channels WHERE id = ?1",
            params![channel_id],
        )?;
        Ok(affected > 0)
    }

    // ==================== KeelDive 桌面执行审计日志 CRUD ====================

    /// 写入一条 KeelDive 跨端操作审计日志
    pub fn insert_dive_audit(&self, record: &DiveAuditRecord) -> Result<(), StoreError> {
        let cmd_str = enum_to_db(&record.command)?;
        let conn = self.conn.lock().expect("SQLite 互斥锁已中毒");
        conn.execute(
            "INSERT INTO dive_audit_logs (
                id, request_id, command, summary, dry_run, executed, aborted, risk_level, created_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                record.id,
                record.request_id,
                cmd_str,
                record.summary,
                i64::from(record.dry_run),
                i64::from(record.executed),
                i64::from(record.aborted),
                record.risk_level,
                record.created_at,
            ],
        )?;
        Ok(())
    }

    /// 按时间倒序列出最近 `limit` 条 KeelDive 桌面操作审计日志
    pub fn list_dive_audits(&self, limit: usize) -> Result<Vec<DiveAuditRecord>, StoreError> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let capped_limit = limit.min(1000) as i64;
        let conn = self.conn.lock().expect("SQLite 互斥锁已中毒");
        let mut stmt = conn.prepare(
            "SELECT id, request_id, command, summary, dry_run, executed, aborted, risk_level, created_at
             FROM dive_audit_logs
             ORDER BY created_at DESC, rowid DESC
             LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![capped_limit], extract_dive_audit_tuple)?;
        let mut out = Vec::new();
        for item in rows {
            out.push(row_to_dive_audit(item?)?);
        }
        Ok(out)
    }
}

/// 拼接发送给 Agent 的结构化代码审阅修复指令，并返回是否检测到基线漂移
pub fn build_review_dispatch_prompt(
    current_head: &str,
    requested_commit_hash: &str,
    annotations: &[ReviewAnnotation],
) -> (String, bool) {
    let head_drifted = requested_commit_hash != current_head
        || annotations
            .iter()
            .any(|ann| ann.commit_hash != current_head);

    let mut prompt = String::new();
    prompt.push_str("## Keel 代码审阅批注修复指令\n\n");
    if head_drifted {
        prompt.push_str(&format!(
            "⚠️ 注意：当前 HEAD (`{current_head}`) 与批注基线提交 (`{requested_commit_hash}`) 存在漂移，请核对最新上下文行号后再修改。\n\n"
        ));
    } else {
        prompt.push_str(&format!("基线提交: `{current_head}`\n\n"));
    }

    for (idx, ann) in annotations.iter().enumerate() {
        let side_label = match ann.side {
            DiffSide::Old => "旧代码侧 (old)",
            DiffSide::New => "新代码侧 (new)",
        };
        let drift_tag = if ann.commit_hash != current_head {
            format!(" [基线漂移: 批注于 {}]", ann.commit_hash)
        } else {
            String::new()
        };
        prompt.push_str(&format!(
            "### 批注 #{}: `{}` (L{}-L{}, {}){}\n",
            idx + 1,
            ann.file_path,
            ann.line_start,
            ann.line_end,
            side_label,
            drift_tag
        ));
        if !ann.code_snippet.trim().is_empty() {
            prompt.push_str("```text\n");
            prompt.push_str(ann.code_snippet.trim_end());
            prompt.push_str("\n```\n");
        }
        prompt.push_str(&format!("**审阅意见**: {}\n\n", ann.comment_body));
    }

    prompt.push_str("请逐条核对以上审阅批注并在当前 Worktree 中完成代码修改与验证。\n");
    (prompt, head_drifted)
}

// ==================== 内部辅助序列化与行映射函数 ====================

fn enum_to_db<T: Serialize>(value: &T) -> Result<String, StoreError> {
    let val = serde_json::to_value(value)?;
    Ok(val
        .as_str()
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| val.to_string()))
}

fn db_to_enum<T: DeserializeOwned>(raw: &str) -> Result<T, StoreError> {
    Ok(serde_json::from_value(serde_json::Value::String(
        raw.to_string(),
    ))?)
}

type WorktreeTuple = (
    String,
    String,
    String,
    String,
    String,
    String,
    i64,
    String,
    i64,
);

fn extract_worktree_tuple(row: &rusqlite::Row<'_>) -> rusqlite::Result<WorktreeTuple> {
    Ok((
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        row.get(3)?,
        row.get(4)?,
        row.get(5)?,
        row.get(6)?,
        row.get(7)?,
        row.get(8)?,
    ))
}

fn row_to_worktree(t: WorktreeTuple) -> Result<Worktree, StoreError> {
    Ok(Worktree {
        id: t.0,
        repo_id: t.1,
        name: t.2,
        branch: t.3,
        base_ref: t.4,
        worktree_path: t.5,
        allocated_port: t.6 as u16,
        status: db_to_enum(&t.7)?,
        created_at: t.8,
    })
}

type SessionTuple = (
    String,
    i64,
    String,
    String,
    String,
    String,
    Option<i64>,
    Option<String>,
    i64,
    i64,
    i64,
);

fn extract_session_tuple(row: &rusqlite::Row<'_>) -> rusqlite::Result<SessionTuple> {
    Ok((
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        row.get(3)?,
        row.get(4)?,
        row.get(5)?,
        row.get(6)?,
        row.get(7)?,
        row.get(8)?,
        row.get(9)?,
        row.get(10)?,
    ))
}

fn row_to_session(t: SessionTuple) -> Result<Session, StoreError> {
    Ok(Session {
        id: t.0,
        stream_id: t.1 as u32,
        worktree_id: t.2,
        agent_kind: db_to_enum::<AgentKind>(&t.3)?,
        transport_mode: db_to_enum::<TransportMode>(&t.4)?,
        state: db_to_enum::<AgentState>(&t.5)?,
        pgid: t.6.map(|v| v as i32),
        resume_token: t.7,
        last_rss_bytes: t.8.max(0) as u64,
        peak_rss_bytes: t.9.max(0) as u64,
        updated_at: t.10,
    })
}

type AnnotationTuple = (
    String,
    String,
    String,
    String,
    String,
    i64,
    i64,
    String,
    String,
    String,
    i64,
);

fn extract_annotation_tuple(row: &rusqlite::Row<'_>) -> rusqlite::Result<AnnotationTuple> {
    Ok((
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        row.get(3)?,
        row.get(4)?,
        row.get(5)?,
        row.get(6)?,
        row.get(7)?,
        row.get(8)?,
        row.get(9)?,
        row.get(10)?,
    ))
}

fn row_to_annotation(t: AnnotationTuple) -> Result<ReviewAnnotation, StoreError> {
    Ok(ReviewAnnotation {
        id: t.0,
        worktree_id: t.1,
        commit_hash: t.2,
        file_path: t.3,
        side: db_to_enum::<DiffSide>(&t.4)?,
        line_start: t.5.max(0) as u32,
        line_end: t.6.max(0) as u32,
        code_snippet: t.7,
        comment_body: t.8,
        status: db_to_enum::<AnnotationStatus>(&t.9)?,
        created_at: t.10,
    })
}

type RaceGroupTuple = (
    String,
    String,
    String,
    String,
    Option<String>,
    Option<String>,
    String,
    i64,
);

fn extract_race_group_tuple(row: &rusqlite::Row<'_>) -> rusqlite::Result<RaceGroupTuple> {
    Ok((
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        row.get(3)?,
        row.get(4)?,
        row.get(5)?,
        row.get(6)?,
        row.get(7)?,
    ))
}

type RaceEntryTuple = (
    String,
    String,
    String,
    String,
    String,
    String,
    Option<String>,
    i64,
    i64,
    i64,
    i64,
    i64,
    Option<f64>,
    i64,
    i64,
    i64,
);

fn extract_race_entry_tuple(row: &rusqlite::Row<'_>) -> rusqlite::Result<RaceEntryTuple> {
    Ok((
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        row.get(3)?,
        row.get(4)?,
        row.get(5)?,
        row.get(6)?,
        row.get(7)?,
        row.get(8)?,
        row.get(9)?,
        row.get(10)?,
        row.get(11)?,
        row.get(12)?,
        row.get(13)?,
        row.get(14)?,
        row.get(15)?,
    ))
}

fn row_to_race_entry(t: RaceEntryTuple) -> Result<RaceEntry, StoreError> {
    Ok(RaceEntry {
        race_id: t.0,
        worktree_id: t.1,
        session_id: t.2,
        agent_kind: db_to_enum::<AgentKind>(&t.3)?,
        state: db_to_enum::<AgentState>(&t.4)?,
        verify_status: db_to_enum::<VerifyStatus>(&t.5)?,
        verify_output: t.6,
        duration_ms: t.7.max(0) as u64,
        peak_rss_bytes: t.8.max(0) as u64,
        files_changed: t.9.max(0) as u32,
        lines_added: t.10.max(0) as u32,
        lines_deleted: t.11.max(0) as u32,
        estimated_cost_usd: t.12,
        input_tokens: t.13.max(0) as u64,
        output_tokens: t.14.max(0) as u64,
        cache_read_tokens: t.15.max(0) as u64,
    })
}

type SessionCostTuple = (
    String,
    String,
    String,
    i64,
    i64,
    i64,
    i64,
    f64,
    Option<String>,
    String,
    i64,
);

fn extract_session_cost_tuple(row: &rusqlite::Row<'_>) -> rusqlite::Result<SessionCostTuple> {
    Ok((
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        row.get(3)?,
        row.get(4)?,
        row.get(5)?,
        row.get(6)?,
        row.get(7)?,
        row.get(8)?,
        row.get(9)?,
        row.get(10)?,
    ))
}

fn row_to_session_cost(t: SessionCostTuple) -> Result<SessionCostUsage, StoreError> {
    Ok(SessionCostUsage {
        session_id: t.0,
        worktree_id: t.1,
        agent_kind: db_to_enum::<AgentKind>(&t.2)?,
        input_tokens: t.3.max(0) as u64,
        output_tokens: t.4.max(0) as u64,
        cache_read_tokens: t.5.max(0) as u64,
        cache_write_tokens: t.6.max(0) as u64,
        estimated_cost_usd: t.7,
        model_hint: t.8,
        source: db_to_enum::<CostSource>(&t.9)?,
        updated_at: t.10,
    })
}

/// 幂等补齐已有 SQLite 表的扩展列（确保兼容旧版本持久化库）
fn ensure_table_columns(
    conn: &Connection,
    table_name: &str,
    columns: &[(&str, &str)],
) -> Result<(), StoreError> {
    let mut existing = HashSet::new();
    let pragma_sql = format!("PRAGMA table_info({table_name})");
    let mut stmt = conn.prepare(&pragma_sql)?;
    let rows = stmt.query_map([], |row| row.get::<_, String>(1))?;
    for col in rows {
        existing.insert(col?);
    }
    for (name, definition) in columns {
        if !existing.contains(*name) {
            let alter_sql = format!("ALTER TABLE {table_name} ADD COLUMN {name} {definition}");
            conn.execute(&alter_sql, [])?;
        }
    }
    Ok(())
}

type QueuedPromptTuple = (
    String,
    String,
    String,
    String,
    i64,
    String,
    i64,
    Option<i64>,
);

fn extract_queued_prompt_tuple(row: &rusqlite::Row<'_>) -> rusqlite::Result<QueuedPromptTuple> {
    Ok((
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        row.get(3)?,
        row.get(4)?,
        row.get(5)?,
        row.get(6)?,
        row.get(7)?,
    ))
}

fn row_to_queued_prompt(t: QueuedPromptTuple) -> Result<QueuedPromptItem, StoreError> {
    Ok(QueuedPromptItem {
        id: t.0,
        session_id: t.1,
        worktree_id: t.2,
        prompt_text: t.3,
        position: t.4,
        status: db_to_enum::<QueuedPromptStatus>(&t.5)?,
        created_at: t.6,
        dispatched_at: t.7,
    })
}

type CheckpointTuple = (
    String,
    String,
    i64,
    String,
    String,
    String,
    String,
    String,
    i64,
    i64,
);

fn extract_checkpoint_tuple(row: &rusqlite::Row<'_>) -> rusqlite::Result<CheckpointTuple> {
    Ok((
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        row.get(3)?,
        row.get(4)?,
        row.get(5)?,
        row.get(6)?,
        row.get(7)?,
        row.get(8)?,
        row.get(9)?,
    ))
}

fn row_to_checkpoint(t: CheckpointTuple) -> Result<WorktreeCheckpoint, StoreError> {
    Ok(WorktreeCheckpoint {
        id: t.0,
        worktree_id: t.1,
        seq: t.2.max(0) as u32,
        label: t.3,
        trigger: db_to_enum::<CheckpointTrigger>(&t.4)?,
        head_commit: t.5,
        snapshot_oid: t.6,
        snapshot_ref: t.7,
        files_changed: t.8.max(0) as u32,
        created_at: t.9,
    })
}

type BotMessageTuple = (String, String, String, String, String, i64);

fn extract_bot_message_tuple(row: &rusqlite::Row<'_>) -> rusqlite::Result<BotMessageTuple> {
    Ok((
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        row.get(3)?,
        row.get(4)?,
        row.get(5)?,
    ))
}

fn row_to_bot_message(t: BotMessageTuple) -> Result<BotMessage, StoreError> {
    let tool_calls: Vec<BotToolCallRecord> = if t.4.trim().is_empty() {
        Vec::new()
    } else {
        serde_json::from_str(&t.4)?
    };
    Ok(BotMessage {
        id: t.0,
        role: db_to_enum::<BotMessageRole>(&t.1)?,
        content: t.2,
        source: t.3,
        tool_calls,
        created_at: t.5,
    })
}

type PatrolTuple = (
    String,
    String,
    String,
    i64,
    i64,
    i64,
    Option<i64>,
    Option<String>,
    Option<i64>,
    i64,
);

fn extract_patrol_tuple(row: &rusqlite::Row<'_>) -> rusqlite::Result<PatrolTuple> {
    Ok((
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        row.get(3)?,
        row.get(4)?,
        row.get(5)?,
        row.get(6)?,
        row.get(7)?,
        row.get(8)?,
        row.get(9)?,
    ))
}

fn row_to_patrol(t: PatrolTuple) -> BotPatrolJob {
    BotPatrolJob {
        id: t.0,
        name: t.1,
        prompt: t.2,
        interval_minutes: t.3.max(1) as u32,
        enabled: t.4 != 0,
        notify_channels: t.5 != 0,
        last_run_at: t.6,
        last_summary: t.7,
        last_success: t.8.map(|v| v != 0),
        created_at: t.9,
    }
}

type ChannelTuple = (
    String,
    String,
    String,
    i64,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    String,
    i64,
    i64,
);

fn extract_channel_tuple(row: &rusqlite::Row<'_>) -> rusqlite::Result<ChannelTuple> {
    Ok((
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        row.get(3)?,
        row.get(4)?,
        row.get(5)?,
        row.get(6)?,
        row.get(7)?,
        row.get(8)?,
        row.get(9)?,
        row.get(10)?,
    ))
}

fn row_to_channel(t: ChannelTuple) -> Result<RemoteChannelConfig, StoreError> {
    let allowed_chat_ids: Vec<String> = if t.8.trim().is_empty() {
        Vec::new()
    } else {
        serde_json::from_str(&t.8)?
    };
    Ok(RemoteChannelConfig {
        id: t.0,
        name: t.1,
        kind: db_to_enum::<ChannelKind>(&t.2)?,
        enabled: t.3 != 0,
        api_base_url: t.4,
        token_env: t.5,
        webhook_url_env: t.6,
        signing_secret_env: t.7,
        allowed_chat_ids,
        poll_inbound: t.9 != 0,
        created_at: t.10,
    })
}

type DiveAuditTuple = (
    String,
    String,
    String,
    String,
    i64,
    i64,
    i64,
    String,
    i64,
);

fn extract_dive_audit_tuple(row: &rusqlite::Row<'_>) -> rusqlite::Result<DiveAuditTuple> {
    Ok((
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        row.get(3)?,
        row.get(4)?,
        row.get(5)?,
        row.get(6)?,
        row.get(7)?,
        row.get(8)?,
    ))
}

fn row_to_dive_audit(t: DiveAuditTuple) -> Result<DiveAuditRecord, StoreError> {
    Ok(DiveAuditRecord {
        id: t.0,
        request_id: t.1,
        command: db_to_enum::<DiveCommandKind>(&t.2)?,
        summary: t.3,
        dry_run: t.4 != 0,
        executed: t.5 != 0,
        aborted: t.6 != 0,
        risk_level: t.7,
        created_at: t.8,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_worktree_checkpoints_store_crud_and_cascade() {
        let store = ReviewStore::open_in_memory().expect("初始化内存库失败");
        let repo = Repo {
            id: "repo-cp".to_string(),
            name: "keel".to_string(),
            root_path: "/tmp/keel-repo-cp".to_string(),
            default_branch: "main".to_string(),
            created_at: 1000,
        };
        store.insert_repo(&repo).expect("插入 Repo 失败");

        let wt = Worktree {
            id: "wt-cp".to_string(),
            repo_id: repo.id.clone(),
            name: "feat-cp".to_string(),
            branch: "keel/feat-cp".to_string(),
            base_ref: "main".to_string(),
            worktree_path: "/tmp/keel-wt-cp".to_string(),
            allocated_port: 14010,
            status: WorktreeStatus::Active,
            created_at: 1001,
        };
        store.insert_worktree(&wt).expect("插入 Worktree 失败");

        assert_eq!(store.next_checkpoint_seq(&wt.id).unwrap(), 1);
        assert_eq!(store.count_checkpoints(&wt.id).unwrap(), 0);

        let cp1 = WorktreeCheckpoint {
            id: "cp-1".to_string(),
            worktree_id: wt.id.clone(),
            seq: store.next_checkpoint_seq(&wt.id).unwrap(),
            label: "Round 1".to_string(),
            trigger: CheckpointTrigger::Manual,
            head_commit: "head1".to_string(),
            snapshot_oid: "oid1".to_string(),
            snapshot_ref: "refs/keel/checkpoints/wt-cp/1".to_string(),
            files_changed: 2,
            created_at: 2000,
        };
        store.insert_checkpoint(&cp1).expect("插入快照 1 失败");

        assert_eq!(store.next_checkpoint_seq(&wt.id).unwrap(), 2);
        let cp2 = WorktreeCheckpoint {
            id: "cp-2".to_string(),
            worktree_id: wt.id.clone(),
            seq: store.next_checkpoint_seq(&wt.id).unwrap(),
            label: "派发前备份".to_string(),
            trigger: CheckpointTrigger::BeforeDispatch,
            head_commit: "head1".to_string(),
            snapshot_oid: "oid2".to_string(),
            snapshot_ref: "refs/keel/checkpoints/wt-cp/2".to_string(),
            files_changed: 3,
            created_at: 3000,
        };
        store.insert_checkpoint(&cp2).expect("插入快照 2 失败");

        assert_eq!(store.count_checkpoints(&wt.id).unwrap(), 2);
        assert_eq!(store.get_checkpoint("cp-1").unwrap(), Some(cp1.clone()));

        // 按 seq DESC 倒序排列
        let list = store.list_checkpoints(&wt.id).unwrap();
        assert_eq!(list, vec![cp2.clone(), cp1.clone()]);

        // 删除单条记录后 next_checkpoint_seq 仍保持单调递增
        assert!(store.delete_checkpoint("cp-2").unwrap());
        assert!(!store.delete_checkpoint("cp-2").unwrap());
        assert_eq!(store.count_checkpoints(&wt.id).unwrap(), 1);
        assert_eq!(store.next_checkpoint_seq(&wt.id).unwrap(), 2);

        // 删除仓库触发 ON DELETE CASCADE 级联清理快照记录
        assert!(store.delete_repo(&repo.id).unwrap());
        assert_eq!(store.count_checkpoints(&wt.id).unwrap(), 0);
        assert_eq!(store.get_checkpoint("cp-1").unwrap(), None);
    }

    #[test]
    fn test_session_costs_crud_race_fusion_and_cascade() {
        let store = ReviewStore::open_in_memory().expect("初始化内存库失败");
        let repo = Repo {
            id: "repo-cost".to_string(),
            name: "keel".to_string(),
            root_path: "/tmp/keel-repo-cost".to_string(),
            default_branch: "main".to_string(),
            created_at: 1000,
        };
        store.insert_repo(&repo).unwrap();

        let wt = Worktree {
            id: "wt-cost".to_string(),
            repo_id: repo.id.clone(),
            name: "feat-cost".to_string(),
            branch: "keel/feat-cost".to_string(),
            base_ref: "main".to_string(),
            worktree_path: "/tmp/keel-wt-cost".to_string(),
            allocated_port: 14020,
            status: WorktreeStatus::Active,
            created_at: 1001,
        };
        store.insert_worktree(&wt).unwrap();

        let sess = Session {
            id: "sess-cost".to_string(),
            stream_id: 1,
            worktree_id: wt.id.clone(),
            agent_kind: AgentKind::Claude,
            transport_mode: TransportMode::Pty,
            state: AgentState::Working,
            pgid: Some(1234),
            resume_token: None,
            last_rss_bytes: 0,
            peak_rss_bytes: 0,
            updated_at: 1002,
        };
        store.insert_session(&sess).unwrap();

        let race = RaceGroup {
            id: "race-cost".to_string(),
            repo_id: repo.id.clone(),
            prompt_text: "测试成本融合".to_string(),
            base_ref: "main".to_string(),
            verify_cmd: None,
            winner_wt_id: None,
            status: RaceStatus::Running,
            entries: vec![RaceEntry {
                race_id: "race-cost".to_string(),
                worktree_id: wt.id.clone(),
                session_id: sess.id.clone(),
                agent_kind: AgentKind::Claude,
                state: AgentState::Working,
                verify_status: VerifyStatus::Pending,
                verify_output: None,
                duration_ms: 0,
                peak_rss_bytes: 0,
                files_changed: 0,
                lines_added: 0,
                lines_deleted: 0,
                estimated_cost_usd: None,
                input_tokens: 0,
                output_tokens: 0,
                cache_read_tokens: 0,
            }],
            created_at: 1003,
        };
        store.insert_race(&race).unwrap();

        // 插入会话成本后，查询 race 应自动融合实测值
        let cost = SessionCostUsage {
            session_id: sess.id.clone(),
            worktree_id: wt.id.clone(),
            agent_kind: AgentKind::Claude,
            input_tokens: 12_400,
            output_tokens: 3_200,
            cache_read_tokens: 8_100,
            cache_write_tokens: 1_500,
            estimated_cost_usd: 0.185,
            model_hint: Some("claude-sonnet-4-5".to_string()),
            source: CostSource::OutputParser,
            updated_at: 2000,
        };
        store.upsert_session_cost(&cost).unwrap();

        assert_eq!(store.get_session_cost(&sess.id).unwrap(), Some(cost.clone()));
        assert_eq!(store.list_session_costs().unwrap().len(), 1);
        let summary = store.get_cost_summary().unwrap();
        assert!((summary.total_cost_usd - 0.185).abs() < 1e-6);
        assert_eq!(summary.total_input_tokens, 12_400);
        assert_eq!(summary.total_output_tokens, 3_200);
        assert_eq!(summary.total_cache_read_tokens, 8_100);

        let loaded_race = store.get_race("race-cost").unwrap().unwrap();
        assert_eq!(loaded_race.entries[0].input_tokens, 12_400);
        assert_eq!(loaded_race.entries[0].output_tokens, 3_200);
        assert_eq!(loaded_race.entries[0].cache_read_tokens, 8_100);
        assert_eq!(loaded_race.entries[0].estimated_cost_usd, Some(0.185));

        // 级联删除仓库后 session_costs 自动清理
        assert!(store.delete_repo(&repo.id).unwrap());
        assert!(store.list_session_costs().unwrap().is_empty());
    }

    #[test]
    fn test_bot_messages_crud_and_chronological_order() {
        let store = ReviewStore::open_in_memory().expect("初始化内存库失败");
        assert!(store.list_bot_messages(20).unwrap().is_empty());

        let m1 = BotMessage {
            id: "bm-1".to_string(),
            role: BotMessageRole::User,
            content: "第一条问题".to_string(),
            source: "cli".to_string(),
            tool_calls: Vec::new(),
            created_at: 1000,
        };
        let m2 = BotMessage {
            id: "bm-2".to_string(),
            role: BotMessageRole::Assistant,
            content: "第一条回复".to_string(),
            source: "cli".to_string(),
            tool_calls: vec![BotToolCallRecord {
                id: "tc-1".to_string(),
                tool_name: "list_repos".to_string(),
                arguments_json: "{}".to_string(),
                output_summary: "共 0 个仓库".to_string(),
                success: true,
                duration_ms: 3,
            }],
            created_at: 1000, // 同一毫秒插入验证 rowid 保序
        };
        let m3 = BotMessage {
            id: "bm-3".to_string(),
            role: BotMessageRole::User,
            content: "第二条问题".to_string(),
            source: "app".to_string(),
            tool_calls: Vec::new(),
            created_at: 2000,
        };

        store.insert_bot_message(&m1).unwrap();
        store.insert_bot_message(&m2).unwrap();
        store.insert_bot_message(&m3).unwrap();

        let all = store.list_bot_messages(10).unwrap();
        assert_eq!(all, vec![m1.clone(), m2.clone(), m3.clone()]);

        // limit=2 返回最近两条且保持时间正序
        let recent2 = store.list_bot_messages(2).unwrap();
        assert_eq!(recent2, vec![m2, m3]);

        // 清空历史
        let cleared = store.clear_bot_messages().unwrap();
        assert_eq!(cleared, 3);
        assert!(store.list_bot_messages(10).unwrap().is_empty());
    }

    #[test]
    fn test_bot_patrols_and_remote_channels_crud() {
        let store = ReviewStore::open_in_memory().expect("初始化内存库失败");
        assert!(store.list_patrols().unwrap().is_empty());
        assert!(store.list_channels().unwrap().is_empty());

        // 1. 测试 bot_patrols 完整 CRUD
        let p1 = BotPatrolJob {
            id: "patrol-1".to_string(),
            name: "仓库状态巡逻".to_string(),
            prompt: "汇报当前工作台状态".to_string(),
            interval_minutes: 30,
            enabled: true,
            notify_channels: true,
            last_run_at: None,
            last_summary: None,
            last_success: None,
            created_at: 1000,
        };
        let p2 = BotPatrolJob {
            id: "patrol-2".to_string(),
            name: "冲突雷达检查".to_string(),
            prompt: "扫描跨分支冲突".to_string(),
            interval_minutes: 15,
            enabled: false,
            notify_channels: false,
            last_run_at: None,
            last_summary: None,
            last_success: None,
            created_at: 2000,
        };
        store.insert_patrol(&p1).unwrap();
        store.insert_patrol(&p2).unwrap();

        assert_eq!(store.get_patrol("patrol-1").unwrap(), Some(p1.clone()));
        assert_eq!(store.list_patrols().unwrap(), vec![p1, p2]);

        let toggled = store.toggle_patrol("patrol-1", false).unwrap().unwrap();
        assert!(!toggled.enabled);
        assert!(store.toggle_patrol("missing", true).unwrap().is_none());

        let recorded = store
            .record_patrol_run("patrol-1", 5000, "0 冲突，一切正常", true)
            .unwrap()
            .unwrap();
        assert_eq!(recorded.last_run_at, Some(5000));
        assert_eq!(recorded.last_summary.as_deref(), Some("0 冲突，一切正常"));
        assert_eq!(recorded.last_success, Some(true));

        assert!(store.delete_patrol("patrol-2").unwrap());
        assert!(!store.delete_patrol("patrol-2").unwrap());
        assert_eq!(store.list_patrols().unwrap().len(), 1);

        // 2. 测试 remote_channels 完整 CRUD 与 upsert 幂等更新
        let ch1 = RemoteChannelConfig {
            id: "chan-tg".to_string(),
            name: "Telegram 主控".to_string(),
            kind: ChannelKind::Telegram,
            enabled: true,
            api_base_url: Some("https://api.telegram.org".to_string()),
            token_env: Some("TG_TOKEN".to_string()),
            webhook_url_env: None,
            signing_secret_env: None,
            allowed_chat_ids: vec!["10001".to_string()],
            poll_inbound: true,
            created_at: 3000,
        };
        let ch2 = RemoteChannelConfig {
            id: "chan-fs".to_string(),
            name: "飞书告警群".to_string(),
            kind: ChannelKind::Feishu,
            enabled: true,
            api_base_url: None,
            token_env: None,
            webhook_url_env: Some("FEISHU_WEBHOOK_URL".to_string()),
            signing_secret_env: Some("FEISHU_SECRET".to_string()),
            allowed_chat_ids: Vec::new(),
            poll_inbound: false,
            created_at: 4000,
        };
        store.upsert_channel(&ch1).unwrap();
        store.upsert_channel(&ch2).unwrap();

        assert_eq!(store.get_channel("chan-tg").unwrap(), Some(ch1.clone()));
        assert_eq!(store.list_channels().unwrap(), vec![ch1.clone(), ch2.clone()]);

        // Upsert 覆盖更新现有记录并保留 created_at
        let mut ch1_updated = ch1;
        ch1_updated.name = "Telegram 更新后".to_string();
        ch1_updated.allowed_chat_ids = vec!["10001".to_string(), "10002".to_string()];
        ch1_updated.poll_inbound = false;
        store.upsert_channel(&ch1_updated).unwrap();
        let loaded = store.get_channel("chan-tg").unwrap().unwrap();
        assert_eq!(loaded.name, "Telegram 更新后");
        assert_eq!(loaded.allowed_chat_ids, vec!["10001", "10002"]);
        assert!(!loaded.poll_inbound);
        assert_eq!(loaded.created_at, 3000);

        assert!(store.delete_channel("chan-fs").unwrap());
        assert!(!store.delete_channel("chan-fs").unwrap());
        assert_eq!(store.list_channels().unwrap().len(), 1);
    }

    #[test]
    fn test_dive_audit_logs_crud() {
        let store = ReviewStore::open_in_memory().expect("初始化内存库失败");
        assert!(store.list_dive_audits(10).unwrap().is_empty());

        let r1 = DiveAuditRecord {
            id: "audit-1".to_string(),
            request_id: "req-1".to_string(),
            command: DiveCommandKind::Observe,
            summary: "观测 Xcode 前台窗口".to_string(),
            dry_run: false,
            executed: true,
            aborted: false,
            risk_level: "low".to_string(),
            created_at: 1000,
        };
        let r2 = DiveAuditRecord {
            id: "audit-2".to_string(),
            request_id: "req-2".to_string(),
            command: DiveCommandKind::Execute,
            summary: "Dry-Run 预览点击 #1".to_string(),
            dry_run: true,
            executed: false,
            aborted: false,
            risk_level: "low".to_string(),
            created_at: 2000,
        };
        let r3 = DiveAuditRecord {
            id: "audit-3".to_string(),
            request_id: "req-3".to_string(),
            command: DiveCommandKind::Abort,
            summary: "用户触发急停".to_string(),
            dry_run: false,
            executed: false,
            aborted: true,
            risk_level: "low".to_string(),
            created_at: 2000,
        };

        store.insert_dive_audit(&r1).unwrap();
        store.insert_dive_audit(&r2).unwrap();
        store.insert_dive_audit(&r3).unwrap();

        let all = store.list_dive_audits(10).unwrap();
        assert_eq!(all, vec![r3.clone(), r2.clone(), r1]);

        let top2 = store.list_dive_audits(2).unwrap();
        assert_eq!(top2, vec![r3, r2]);
        assert!(store.list_dive_audits(0).unwrap().is_empty());
    }
}
