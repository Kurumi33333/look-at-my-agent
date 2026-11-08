//! 配置 Schema / 默认值 / 原子写入 / revision 乐观锁。
//! 真实写入逻辑由 Rust 负责，前端只提交 patch 并等待回包。

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AppConfig {
    pub schema_version: u32,
    pub revision: u64,
    pub general: General,
    pub taskbar: Taskbar,
    pub monitoring: Monitoring,
    pub privacy: Privacy,
    pub notifications: Notifications,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct General {
    pub language: String,
    pub theme: String,
    pub launch_at_login: bool,
    pub close_to_tray: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Taskbar {
    pub mode: String, // auto | tray | overlay_experimental
    pub max_visible: u8,
    pub compact: bool,
    pub show_provider_label: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Monitoring {
    pub enabled_providers: Vec<String>,
    pub poll_interval_ms: u64,
    pub freshness_policy: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Privacy {
    pub redact_secrets: bool,
    pub history_retention_days: u16,
    pub diagnostics_enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Notifications {
    pub turn_done: bool,
    pub permission_wait: bool,
    pub turn_failed: bool,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            revision: 1,
            general: General {
                language: "zh-CN".into(),
                theme: "system".into(),
                launch_at_login: false,
                close_to_tray: true,
            },
            taskbar: Taskbar {
                mode: "auto".into(),
                max_visible: 5,
                compact: false,
                show_provider_label: true,
            },
            monitoring: Monitoring {
                enabled_providers: vec![],
                poll_interval_ms: 45_000,
                freshness_policy: "conservative".into(),
            },
            privacy: Privacy {
                redact_secrets: true,
                history_retention_days: 7,
                diagnostics_enabled: false,
            },
            notifications: Notifications {
                turn_done: false,
                permission_wait: false,
                turn_failed: false,
            },
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("json: {0}")]
    Json(#[from] serde_json::Error),
    #[error("revision 冲突：期望 {expected}，实际 {actual}")]
    RevisionConflict { expected: u64, actual: u64 },
}

pub fn default_path() -> PathBuf {
    let base = std::env::var("LOCALAPPDATA").unwrap_or_else(|_| ".".into());
    PathBuf::from(base).join("AgentSignal").join("config.json")
}

pub fn load_or_default(path: &Path) -> Result<AppConfig, ConfigError> {
    if !path.exists() {
        return Ok(AppConfig::default());
    }
    let text = std::fs::read_to_string(path)?;
    Ok(serde_json::from_str(&text)?)
}

/// 先写临时文件再原子替换；失败保留旧配置。
pub fn save_atomic(path: &Path, cfg: &AppConfig) -> Result<(), ConfigError> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    let text = serde_json::to_string_pretty(cfg)?;
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

/// 带 revision 校验的写入
pub fn patch_with_revision(
    path: &Path,
    expected: u64,
    mut next: AppConfig,
) -> Result<AppConfig, ConfigError> {
    let cur = load_or_default(path)?;
    if cur.revision != expected {
        return Err(ConfigError::RevisionConflict {
            expected,
            actual: cur.revision,
        });
    }
    next.revision = cur.revision + 1;
    save_atomic(path, &next)?;
    Ok(next)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_safe() {
        let c = AppConfig::default();
        assert!(!c.general.launch_at_login);
        assert!(c.general.close_to_tray);
        assert!(c.privacy.redact_secrets);
        assert!(!c.notifications.turn_done);
        assert_eq!(c.taskbar.mode, "auto");
    }

    #[test]
    fn revision_conflict_detected() {
        let dir = std::env::temp_dir().join(format!("as-cfg-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.json");
        let mut c = AppConfig::default();
        c.revision = 3;
        save_atomic(&path, &c).unwrap();
        let err = patch_with_revision(&path, 2, AppConfig::default()).unwrap_err();
        assert!(matches!(err, ConfigError::RevisionConflict { .. }));
        let ok = patch_with_revision(&path, 3, AppConfig::default()).unwrap();
        assert_eq!(ok.revision, 4);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
