//! Personal Bot 持久身份与分层记忆存储模块
//!
//! 负责管理 `bot_dir`（默认 `~/Library/Application Support/Keel/bot/`，支持
//! `KEEL_BOT_DIR` 环境变量与 `--bot-dir` CLI 参数覆盖）下的三份核心文件：
//! - `SOUL.md`：Personal Bot 人格定位、工作原则与安全红线；
//! - `MEMORY.md`：长期记忆条目（支持自由编辑与带时间戳防重复追加）；
//! - `bot_config.json`：双轨大脑提供方配置（绝不落盘明文 API Key）。

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use keel_protocol::{AgentKind, BotBrainConfig, BotBrainProviderKind, BotMemoryDocs};
use thiserror::Error;
use uuid::Uuid;

use crate::process_monitor::now_ms;

/// 默认中文 `SOUL.md` 模板（个人协调助理人格、工作原则与安全红线）
pub const DEFAULT_SOUL_MD: &str = r#"# Keel Personal Bot 人格与工作准则（SOUL.md）

## 身份定位
你是用户的 **Keel Personal Bot**——本地优先、去单一厂商锁定的多 Agent 编程工作台总控协调助理。
你不取代具体干活的 Coding Agent（如 Claude Code、Codex、Gemini CLI、Aider），而是站在主控台视角，帮助用户统筹调度所有仓库、隔离 Worktree、进程内存、Token/USD 成本账单与跨分支冲突风险。

## 核心工作原则
1. **事实与工具优先**：只要用户询问仓库列表、Worktree 状态、真实进程内存（RSS）、重复 MCP 浪费、Token/USD 费用或文件冲突，必须调用 Keel 控制面工具获取实测数据，绝不凭空估算或编造数字。
2. **隔离与安全演进**：优先复用现有 Worktree；新建工作区时遵循分支与端口隔离规范；在执行批量改动或高风险回滚前，优先利用零污染轮次快照（Checkpoint）留底。
3. **主动节能降耗**：巡检发现空闲且无监听端口的会话时，主动建议或使用 `suspend_idle` 安全软休眠，释放重复 MCP 与空闲 Agent 内存。
4. **长期记忆自律**：遇到用户明确要求记住的技术栈偏好、工程约束、常用分支或验收规范，使用 `save_memory` 结构化追加到 `MEMORY.md`。

## 安全红线（不可逾越）
1. **绝不修改全局配置**：严禁读写、覆盖或污染 `$HOME/.claude` 等用户全局 Agent 配置目录。
2. **绝不落盘明文密钥**：`bot_config.json`、`MEMORY.md` 与对话记录中严禁写入明文 API Key、Token 或密码；仅允许配置环境变量名（`api_key_env`）。
3. **守护零端口基线**：绝不擅自暴露公网监听端口，保持 Keel 默认零 TCP/UDP 监听架构。
4. **谨慎破坏性操作**：不擅自执行 `git push --force`；休眠会话时对存在活跃监听端口（如 dev server）的进程保持保护拦截。
"#;

/// 默认中文 `MEMORY.md` 模板（长期记忆文档初始结构）
pub const DEFAULT_MEMORY_MD: &str = r#"# Keel Personal Bot 长期记忆（MEMORY.md）

> 本文件由 Keel Personal Bot 持久化维护，支持用户随时直接编辑，也支持对话中自动追加。
> 用于记录用户的开发栈偏好、项目规范、常见工作流与关键历史结论。
> 安全提示：请勿在本文件中存放任何明文 API Key、密钥或个人敏感口令。

## 核心记忆条目
"#;

/// Bot 记忆与配置持久化层错误
#[derive(Debug, Error)]
pub enum BotMemoryError {
    /// 文件系统 I/O 错误
    #[error("Bot 记忆文件 I/O 失败: {0}")]
    Io(#[from] std::io::Error),

    /// JSON 解析或序列化错误
    #[error("Bot 配置 JSON 序列化失败: {0}")]
    Json(#[from] serde_json::Error),

    /// 请求参数或配置校验失败
    #[error("Bot 记忆或配置参数无效: {0}")]
    Invalid(String),
}

/// 根据命令行参数与环境变量解析最终 Bot 记忆存储目录
///
/// 优先级：`explicit` (`--bot-dir`) > `KEEL_BOT_DIR` 环境变量 > 默认目录 `~/Library/Application Support/Keel/bot/`。
pub fn resolve_bot_dir(explicit: Option<&Path>) -> PathBuf {
    if let Some(p) = explicit {
        if !p.as_os_str().is_empty() {
            return p.to_path_buf();
        }
    }
    if let Some(env_dir) = std::env::var_os("KEEL_BOT_DIR") {
        let p = PathBuf::from(env_dir);
        if !p.as_os_str().is_empty() {
            return p;
        }
    }
    crate::default_bot_dir()
}

/// Personal Bot 持久身份、记忆与大脑配置管理器（线程安全 + 原子写入）
#[derive(Clone, Debug)]
pub struct BotMemoryStore {
    bot_dir: PathBuf,
    io_lock: Arc<Mutex<()>>,
}

impl BotMemoryStore {
    /// 使用指定目录构造记忆存储管理器（延迟初始化磁盘文件，不污染无关运行）
    pub fn new(bot_dir: PathBuf) -> Self {
        Self {
            bot_dir,
            io_lock: Arc::new(Mutex::new(())),
        }
    }

    /// 返回当前生效的 Bot 存储目录路径
    pub fn bot_dir(&self) -> &Path {
        &self.bot_dir
    }

    /// 返回 `SOUL.md` 文件路径
    pub fn soul_path(&self) -> PathBuf {
        self.bot_dir.join("SOUL.md")
    }

    /// 返回 `MEMORY.md` 文件路径
    pub fn memory_path(&self) -> PathBuf {
        self.bot_dir.join("MEMORY.md")
    }

    /// 返回 `bot_config.json` 文件路径
    pub fn config_path(&self) -> PathBuf {
        self.bot_dir.join("bot_config.json")
    }

    /// 确保 `bot_dir`、`SOUL.md` 与 `MEMORY.md` 已初始化（幂等操作）
    pub fn ensure_initialized(&self) -> Result<(), BotMemoryError> {
        let _guard = self.io_lock.lock().expect("BotMemoryStore 互斥锁已中毒");
        self.ensure_initialized_locked()
    }

    fn ensure_initialized_locked(&self) -> Result<(), BotMemoryError> {
        if !self.bot_dir.exists() {
            fs::create_dir_all(&self.bot_dir)?;
            let _ = fs::set_permissions(&self.bot_dir, fs::Permissions::from_mode(0o700));
        }
        let soul_path = self.soul_path();
        if !soul_path.exists() {
            atomic_write_text(&soul_path, DEFAULT_SOUL_MD)?;
        }
        let memory_path = self.memory_path();
        if !memory_path.exists() {
            atomic_write_text(&memory_path, DEFAULT_MEMORY_MD)?;
        }
        Ok(())
    }

    /// 读取 `SOUL.md` 与 `MEMORY.md` 文档内容（首次读取自动初始化默认中文模板）
    pub fn get_memory(&self) -> Result<BotMemoryDocs, BotMemoryError> {
        let _guard = self.io_lock.lock().expect("BotMemoryStore 互斥锁已中毒");
        self.read_docs_locked()
    }

    fn read_docs_locked(&self) -> Result<BotMemoryDocs, BotMemoryError> {
        self.ensure_initialized_locked()?;
        let soul_path = self.soul_path();
        let memory_path = self.memory_path();
        let soul_md = fs::read_to_string(&soul_path)?;
        let memory_md = fs::read_to_string(&memory_path)?;
        let updated_at = latest_mtime_ms(&[&soul_path, &memory_path]).unwrap_or_else(now_ms);
        Ok(BotMemoryDocs {
            soul_md,
            memory_md,
            bot_dir: self.bot_dir.to_string_lossy().into_owned(),
            updated_at,
        })
    }

    /// 全量更新 `SOUL.md` / `MEMORY.md`，并可选追加一条带时间戳的记忆条目
    pub fn update_memory(
        &self,
        soul_md: Option<&str>,
        memory_md: Option<&str>,
        append_entry: Option<&str>,
    ) -> Result<BotMemoryDocs, BotMemoryError> {
        let _guard = self.io_lock.lock().expect("BotMemoryStore 互斥锁已中毒");
        self.ensure_initialized_locked()?;

        if let Some(soul) = soul_md {
            atomic_write_text(&self.soul_path(), soul)?;
        }
        if let Some(memory) = memory_md {
            atomic_write_text(&self.memory_path(), memory)?;
        }
        if let Some(entry) = append_entry.map(str::trim).filter(|s| !s.is_empty()) {
            let _ = self.append_memory_entry_locked(entry)?;
        }
        self.read_docs_locked()
    }

    /// 带日期时间戳向 `MEMORY.md` 安全追加一条长期记忆并自动防重复
    ///
    /// 返回 `(是否实际新增, 状态说明, 最新 BotMemoryDocs)`。
    pub fn append_memory_entry(
        &self,
        entry: &str,
    ) -> Result<(bool, String, BotMemoryDocs), BotMemoryError> {
        let _guard = self.io_lock.lock().expect("BotMemoryStore 互斥锁已中毒");
        self.append_memory_entry_locked(entry)
    }

    fn append_memory_entry_locked(
        &self,
        entry: &str,
    ) -> Result<(bool, String, BotMemoryDocs), BotMemoryError> {
        self.ensure_initialized_locked()?;
        let normalized = normalize_single_line_entry(entry);
        if normalized.is_empty() {
            return Err(BotMemoryError::Invalid("记忆条目内容不能为空".to_string()));
        }

        let memory_path = self.memory_path();
        let existing = fs::read_to_string(&memory_path)?;
        if contains_duplicate_memory_entry(&existing, &normalized) {
            let docs = self.read_docs_locked()?;
            return Ok((
                false,
                format!("记忆条目已存在，跳过重复写入: {normalized}"),
                docs,
            ));
        }

        let timestamp = format_utc_datetime(now_ms());
        let line = format!("- [{timestamp}] {normalized}");
        let mut updated = existing;
        if !updated.is_empty() && !updated.ends_with('\n') {
            updated.push('\n');
        }
        updated.push_str(&line);
        updated.push('\n');

        atomic_write_text(&memory_path, &updated)?;
        let docs = self.read_docs_locked()?;
        Ok((true, format!("已写入长期记忆: {line}"), docs))
    }

    /// 读取当前持久化大脑配置（若 `bot_config.json` 尚未创建则返回安全默认值）
    pub fn get_config(&self) -> Result<BotBrainConfig, BotMemoryError> {
        let _guard = self.io_lock.lock().expect("BotMemoryStore 互斥锁已中毒");
        let cfg_path = self.config_path();
        if !cfg_path.exists() {
            return Ok(BotBrainConfig::default());
        }
        let raw = fs::read_to_string(&cfg_path)?;
        let cfg: BotBrainConfig = serde_json::from_str(&raw)?;
        Ok(normalize_config(cfg))
    }

    /// 校验并原子保存 Personal Bot 大脑配置（严禁在 `api_key_env` 中存入明文密钥）
    pub fn set_config(&self, config: &BotBrainConfig) -> Result<BotBrainConfig, BotMemoryError> {
        let _guard = self.io_lock.lock().expect("BotMemoryStore 互斥锁已中毒");
        self.ensure_initialized_locked()?;
        let normalized = validate_and_normalize_config(config)?;
        let json = serde_json::to_string_pretty(&normalized)?;
        atomic_write_text(&self.config_path(), &format!("{json}\n"))?;
        Ok(normalized)
    }
}

/// 校验并规范化大脑配置（防止明文 API Key 误写入配置，并修正边界默认值）
fn validate_and_normalize_config(cfg: &BotBrainConfig) -> Result<BotBrainConfig, BotMemoryError> {
    let mut out = cfg.clone();

    out.api_base_url = out
        .api_base_url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);
    if let Some(ref url) = out.api_base_url {
        let lower = url.to_ascii_lowercase();
        if !lower.starts_with("http://") && !lower.starts_with("https://") {
            return Err(BotMemoryError::Invalid(format!(
                "api_base_url 必须以 http:// 或 https:// 开头，实际收到: {url}"
            )));
        }
    }

    out.api_key_env = out
        .api_key_env
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);
    if let Some(ref env_name) = out.api_key_env {
        if !is_valid_env_var_name(env_name) {
            return Err(BotMemoryError::Invalid(format!(
                "api_key_env 只能填写环境变量名（如 ANTHROPIC_API_KEY / GEMINI_API_KEY），禁止填入明文密钥或非法字符: {env_name}"
            )));
        }
    }

    out.model = out
        .model
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);

    Ok(normalize_config(out))
}

fn normalize_config(mut cfg: BotBrainConfig) -> BotBrainConfig {
    if cfg.max_tool_steps == 0 {
        cfg.max_tool_steps = 6;
    } else if cfg.max_tool_steps > 20 {
        cfg.max_tool_steps = 20;
    }
    if cfg.provider == BotBrainProviderKind::LocalCli && cfg.cli_agent.is_none() {
        cfg.cli_agent = Some(AgentKind::Claude);
    }
    cfg
}

fn is_valid_env_var_name(name: &str) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == '_') {
        return false;
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// 将多行记忆文本折叠为单行干净条目
fn normalize_single_line_entry(raw: &str) -> String {
    raw.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .trim()
        .trim_start_matches('-')
        .trim()
        .to_string()
}

/// 从已有 `MEMORY.md` 行中剥离 `- [YYYY-MM-DD HH:MM:SS UTC]` 前缀用于防重复比对
fn strip_memory_line_prefix(line: &str) -> &str {
    let trimmed = line.trim();
    let without_bullet = trimmed
        .strip_prefix("- ")
        .or_else(|| trimmed.strip_prefix("* "))
        .unwrap_or(trimmed)
        .trim();
    if let Some(after_open) = without_bullet.strip_prefix('[') {
        if let Some(close_idx) = after_open.find(']') {
            let bracket_content = &after_open[..close_idx];
            if bracket_content.len() >= 10 && bracket_content.contains('-') {
                return after_open[close_idx + 1..].trim();
            }
        }
    }
    without_bullet
}

fn contains_duplicate_memory_entry(memory_md: &str, normalized_entry: &str) -> bool {
    let target_lower = normalized_entry.to_lowercase();
    memory_md.lines().any(|line| {
        let body = strip_memory_line_prefix(line);
        !body.is_empty() && body.to_lowercase() == target_lower
    })
}

/// 原子写文本文件（同目录临时文件 + `sync_all` + `rename`，权限严格 0o600）
fn atomic_write_text(path: &Path, content: &str) -> Result<(), BotMemoryError> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() && !parent.exists() {
            fs::create_dir_all(parent)?;
            let _ = fs::set_permissions(parent, fs::Permissions::from_mode(0o700));
        }
    }
    let file_name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("bot_file");
    let tmp_path = path.with_file_name(format!(".{file_name}.tmp.{}", Uuid::new_v4()));
    {
        let mut file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&tmp_path)?;
        let _ = file.set_permissions(fs::Permissions::from_mode(0o600));
        file.write_all(content.as_bytes())?;
        file.sync_all()?;
    }
    fs::rename(&tmp_path, path)?;
    Ok(())
}

fn latest_mtime_ms(paths: &[&Path]) -> Option<i64> {
    paths
        .iter()
        .filter_map(|p| fs::metadata(p).ok())
        .filter_map(|m| m.modified().ok())
        .filter_map(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .max()
}

/// 纯 Rust 将 Unix 毫秒时间戳格式化为 `YYYY-MM-DD HH:MM:SS UTC`
pub fn format_utc_datetime(epoch_ms: i64) -> String {
    let total_secs = epoch_ms.div_euclid(1000);
    let days = total_secs.div_euclid(86_400);
    let day_secs = total_secs.rem_euclid(86_400);

    let (year, month, day) = civil_from_days(days);
    let hour = day_secs / 3600;
    let minute = (day_secs % 3600) / 60;
    let second = day_secs % 60;
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02} UTC")
}

/// Howard Hinnant 公历日期换算算法（从 1970-01-01 起的天数推导年/月/日）
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = (if mp < 10 { mp + 3 } else { mp - 9 }) as u32;
    let year = y + if m <= 2 { 1 } else { 0 };
    (year, m, d)
}

/// 获取给定文件路径集合的修改时间与当前时间无关的兜底函数（供测试检查）
#[allow(dead_code)]
fn _system_time_ms(t: SystemTime) -> i64 {
    t.duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn test_lazy_init_creates_chinese_soul_and_memory_docs() {
        let dir = tempdir().expect("创建临时目录失败");
        let bot_dir = dir.path().join("bot");
        let store = BotMemoryStore::new(bot_dir.clone());

        // 构造时延迟初始化，尚未接触磁盘
        assert!(!bot_dir.exists());

        // 首次 get_memory 自动生成中文 SOUL.md 与 MEMORY.md
        let docs = store.get_memory().expect("首次初始化读取记忆失败");
        assert!(store.soul_path().exists());
        assert!(store.memory_path().exists());
        assert!(docs.soul_md.contains("Keel Personal Bot"));
        assert!(docs.soul_md.contains("安全红线"));
        assert!(docs.memory_md.contains("长期记忆"));
        assert_eq!(docs.bot_dir, bot_dir.to_string_lossy());
    }

    #[test]
    fn test_update_and_append_memory_with_dedup() {
        let dir = tempdir().expect("创建临时目录失败");
        let store = BotMemoryStore::new(dir.path().join("bot"));

        let updated = store
            .update_memory(
                Some("# 自定义 SOUL\n- 严格使用中文回复\n"),
                None,
                None,
            )
            .expect("更新 SOUL.md 失败");
        assert!(updated.soul_md.contains("严格使用中文回复"));

        let (added1, msg1, docs1) = store
            .append_memory_entry("偏好使用 Rust 编写核心控制面")
            .expect("追加记忆失败");
        assert!(added1, "首次追加应当成功: {msg1}");
        assert!(docs1.memory_md.contains("偏好使用 Rust 编写核心控制面"));
        assert!(docs1.memory_md.contains("UTC] 偏好使用 Rust 编写核心控制面"));

        // 重复内容自动去重，不重复追加
        let (added2, msg2, docs2) = store
            .append_memory_entry("  偏好使用 Rust 编写核心控制面 ")
            .expect("重复校验失败");
        assert!(!added2, "重复记忆应被跳过: {msg2}");
        assert_eq!(docs2.memory_md, docs1.memory_md);
    }

    #[test]
    fn test_bot_config_persistence_and_secret_guard() {
        let dir = tempdir().expect("创建临时目录失败");
        let store = BotMemoryStore::new(dir.path().join("bot"));

        // 默认配置为 LocalCli + Claude + 6 步
        let def = store.get_config().expect("读取默认配置失败");
        assert_eq!(def, BotBrainConfig::default());

        // 禁止在 api_key_env 中传入明文密钥
        let bad_cfg = BotBrainConfig {
            provider: BotBrainProviderKind::Anthropic,
            api_key_env: Some("sk-ant-api03-secret-value".to_string()),
            ..BotBrainConfig::default()
        };
        assert!(
            store.set_config(&bad_cfg).is_err(),
            "包含短横线的明文密钥形式应当被拒绝"
        );

        // 合法配置持久化往返
        let valid_cfg = BotBrainConfig {
            provider: BotBrainProviderKind::Gemini,
            cli_agent: None,
            api_base_url: Some("https://generativelanguage.googleapis.com".to_string()),
            api_key_env: Some("GEMINI_API_KEY".to_string()),
            model: Some("gemini-2.5-flash".to_string()),
            max_tool_steps: 8,
        };
        let saved = store.set_config(&valid_cfg).expect("保存合法配置失败");
        assert_eq!(saved, valid_cfg);
        assert!(store.config_path().exists());

        let reloaded = store.get_config().expect("重新读取配置失败");
        assert_eq!(reloaded, valid_cfg);
    }

    #[test]
    fn test_utc_datetime_formatting() {
        assert_eq!(format_utc_datetime(0), "1970-01-01 00:00:00 UTC");
        // 2026-01-01 00:00:00 UTC = 1767225600 秒
        assert_eq!(
            format_utc_datetime(1_767_225_600_000),
            "2026-01-01 00:00:00 UTC"
        );
    }
}
