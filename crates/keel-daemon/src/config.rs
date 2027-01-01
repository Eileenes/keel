//! Keel 项目级配置加载与校验模块
//!
//! 负责读取项目根目录下的 `.keel.toml` 配置文件；
//! 若文件不存在则安全回退至协议层定义的默认配置 `KeelConfig`。

use std::path::Path;

use keel_protocol::KeelConfig;
use thiserror::Error;

/// 配置读取与校验错误
#[derive(Debug, Error)]
pub enum ConfigError {
    /// 读取配置文件 I/O 失败
    #[error("读取 .keel.toml 失败: {0}")]
    Io(#[from] std::io::Error),

    /// 解析 TOML 格式失败
    #[error("解析 .keel.toml 失败: {0}")]
    Toml(#[from] toml::de::Error),

    /// 配置参数值不合法
    #[error("配置校验失败: {0}")]
    Invalid(String),
}

/// 从指定仓库根目录加载 `.keel.toml` 配置
///
/// 当 `.keel.toml` 不存在时返回安全的默认 `KeelConfig`。
pub fn load_repo_config(repo_root: &Path) -> Result<KeelConfig, ConfigError> {
    let config_path = repo_root.join(".keel.toml");
    if !config_path.exists() {
        return Ok(KeelConfig::default());
    }

    let raw = std::fs::read_to_string(&config_path)?;
    let cfg: KeelConfig = toml::from_str(&raw)?;
    validate_config(&cfg)?;
    Ok(cfg)
}

/// 校验配置关键约束，防止端口步长或范围非法导致死循环
pub fn validate_config(cfg: &KeelConfig) -> Result<(), ConfigError> {
    if cfg.ports.step == 0 {
        return Err(ConfigError::Invalid(
            "ports.step 不能为 0，必须至少为 1".to_string(),
        ));
    }
    if cfg.ports.range_start > cfg.ports.range_end {
        return Err(ConfigError::Invalid(format!(
            "ports.range_start ({}) 不能大于 ports.range_end ({})",
            cfg.ports.range_start, cfg.ports.range_end
        )));
    }
    if cfg.ports.env_var.trim().is_empty() {
        return Err(ConfigError::Invalid(
            "ports.env_var 不能为空".to_string(),
        ));
    }
    match cfg.worktree.dep_strategy.as_str() {
        "auto" | "cow_only" | "disabled" => {}
        other => {
            return Err(ConfigError::Invalid(format!(
                "不支持的 worktree.dep_strategy 值 '{other}'，仅支持 auto / cow_only / disabled"
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn test_missing_config_falls_back_to_default() {
        let dir = tempdir().expect("创建临时目录失败");
        let cfg = load_repo_config(dir.path()).expect("加载默认配置失败");
        assert_eq!(cfg, KeelConfig::default());
    }

    #[test]
    fn test_custom_config_and_validation() {
        let dir = tempdir().expect("创建临时目录失败");
        std::fs::write(
            dir.path().join(".keel.toml"),
            r#"
[worktree]
base_dir = ".wt"
dep_strategy = "cow_only"

[ports]
range_start = 15000
range_end = 15050
step = 5

[verify]
command = "echo ok"
timeout_sec = 30
"#,
        )
        .expect("写入配置失败");

        let cfg = load_repo_config(dir.path()).expect("加载自定义配置失败");
        assert_eq!(cfg.worktree.base_dir, ".wt");
        assert_eq!(cfg.worktree.dep_strategy, "cow_only");
        assert_eq!(cfg.ports.range_start, 15000);
        assert_eq!(cfg.ports.step, 5);
        assert_eq!(cfg.verify.command.as_deref(), Some("echo ok"));
        assert_eq!(cfg.verify.timeout_sec, 30);

        // 非法步长校验
        std::fs::write(
            dir.path().join(".keel.toml"),
            "[ports]\nstep = 0\n",
        )
        .expect("写入非法配置失败");
        assert!(load_repo_config(dir.path()).is_err());
    }
}
