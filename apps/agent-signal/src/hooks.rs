//! Hook 安装 / 卸载（非破坏式）。
//!
//! 规则（手册 §9.1）：
//!   · 只追加带 agent-signal 标识的 command，不动其它 hook
//!   · 写前备份原文件（.agent-signal.bak）
//!   · 先写临时文件再原子替换
//!   · 卸载只删自己的条目，匹配不到就保留

use serde_json::{json, Value};
use std::path::{Path, PathBuf};

pub const MARKER: &str = "agent-signal-hook";

const CLAUDE_EVENTS: &[&str] = &[
    "SessionStart",
    "UserPromptSubmit",
    "PreToolUse",
    "PostToolUse",
    "PostToolUseFailure",
    "PermissionRequest",
    "Notification",
    "Stop",
    "SubagentStart",
    "SubagentStop",
    "SessionEnd",
];

const CODEX_EVENTS: &[&str] = &[
    "SessionStart",
    "SessionEnd",
    "UserPromptSubmit",
    "PreToolUse",
    "PostToolUse",
    "PermissionRequest",
    "Stop",
    "Interrupt",
    "SubagentStart",
    "SubagentStop",
];

pub struct Installer {
    pub claude: PathBuf,
    pub codex: PathBuf,
    pub exe: String,
}

impl Installer {
    pub fn new() -> Self {
        let home = std::env::var("USERPROFILE").unwrap_or_default();
        let exe = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join("agent-signal-hook.exe")))
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "%LOCALAPPDATA%\\AgentSignal\\agent-signal-hook.exe".into());
        Self {
            claude: PathBuf::from(&home).join(".claude/settings.json"),
            codex: PathBuf::from(&home).join(".codex/hooks.json"),
            exe,
        }
    }

    pub fn preview(&self) -> String {
        let c = read_json(&self.claude);
        let x = read_json(&self.codex);
        format!(
            "Claude: {}\n  hooks 现有事件: {}\n  AgentSignal 条目: {}\nCodex:  {}\n  hooks 现有事件: {}\n  AgentSignal 条目: {}",
            self.claude.display(),
            event_count(&c),
            own_count(&c),
            self.codex.display(),
            event_count(&x),
            own_count(&x)
        )
    }

    pub fn install(&self) -> Result<String, String> {
        let mut c = read_json(&self.claude);
        merge(&mut c, CLAUDE_EVENTS, &self.exe);
        write_json(&self.claude, &c)?;

        let mut x = read_json(&self.codex);
        merge(&mut x, CODEX_EVENTS, &self.exe);
        write_json(&self.codex, &x)?;

        Ok(format!(
            "已安装：Claude {} 个事件、Codex {} 个事件。备份为 *.agent-signal.bak",
            CLAUDE_EVENTS.len(),
            CODEX_EVENTS.len()
        ))
    }

    pub fn uninstall(&self) -> Result<String, String> {
        let mut c = read_json(&self.claude);
        let removed_c = strip(&mut c);
        write_json(&self.claude, &c)?;

        let mut x = read_json(&self.codex);
        let removed_x = strip(&mut x);
        write_json(&self.codex, &x)?;

        Ok(format!("已移除 AgentSignal 条目：Claude {removed_c} 个、Codex {removed_x} 个（其它 hook 未动）"))
    }
}

fn read_json(path: &Path) -> Value {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_else(|| json!({ "hooks": {} }))
}

fn write_json(path: &Path, v: &Value) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    if path.exists() {
        let bak = path.with_extension("agent-signal.bak");
        std::fs::copy(path, &bak).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension("agent-signal.tmp");
    let text = serde_json::to_string_pretty(v).map_err(|e| e.to_string())?;
    std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
}

fn merge(root: &mut Value, events: &[&str], exe: &str) {
    let hooks = root
        .as_object_mut()
        .unwrap()
        .entry("hooks")
        .or_insert_with(|| json!({}));
    let hooks = hooks.as_object_mut().unwrap();
    for ev in events {
        let arr = hooks.entry(*ev).or_insert_with(|| json!([]));
        let list = arr.as_array_mut().unwrap();
        let exists = list.iter().any(|entry| entry_has_ours(entry, exe));
        if !exists {
            list.push(json!({
                "hooks": [{
                    "type": "command",
                    "command": format!("\"{}\"", exe),
                    "_agent_signal": true
                }]
            }));
        }
    }
}

fn entry_has_ours(entry: &Value, _exe: &str) -> bool {
    entry
        .get("hooks")
        .and_then(|h| h.as_array())
        .map(|a| {
            a.iter().any(|h| {
                h.get("command")
                    .and_then(|c| c.as_str())
                    .map(|c| c.contains(MARKER) || c.contains("agent-signal-hook"))
                    .unwrap_or(false)
            })
        })
        .unwrap_or(false)
}

fn strip(root: &mut Value) -> usize {
    let Some(hooks) = root.get_mut("hooks").and_then(|h| h.as_object_mut()) else {
        return 0;
    };
    let mut removed = 0;
    for (_ev, arr) in hooks.iter_mut() {
        if let Some(list) = arr.as_array_mut() {
            let before = list.len();
            list.retain(|entry| !entry_has_ours(entry, ""));
            removed += before - list.len();
        }
    }
    removed
}

fn event_count(v: &Value) -> usize {
    v.get("hooks")
        .and_then(|h| h.as_object())
        .map(|o| o.len())
        .unwrap_or(0)
}

fn own_count(v: &Value) -> usize {
    v.get("hooks")
        .and_then(|h| h.as_object())
        .map(|o| {
            o.values()
                .filter_map(|a| a.as_array())
                .map(|a| a.iter().filter(|e| entry_has_ours(e, "")).count())
                .sum()
        })
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("as-hooks-{}-{}", std::process::id(), name))
    }

    #[test]
    fn install_and_uninstall_preserve_other_hooks() {
        let dir = tmp("preserve");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let claude = dir.join("settings.json");
        std::fs::write(
            &claude,
            r#"{"hooks":{"Stop":[{"hooks":[{"type":"command","command":"other.exe"}]}]}}"#,
        )
        .unwrap();
        let inst = Installer {
            claude: claude.clone(),
            codex: dir.join("hooks.json"),
            exe: "C:\\AgentSignal\\agent-signal-hook.exe".into(),
        };
        inst.install().unwrap();
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&claude).unwrap()).unwrap();
        assert!(own_count(&v) >= 1);
        assert!(std::fs::read_to_string(&claude)
            .unwrap()
            .contains("other.exe"));

        inst.uninstall().unwrap();
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&claude).unwrap()).unwrap();
        assert_eq!(own_count(&v), 0);
        assert!(std::fs::read_to_string(&claude)
            .unwrap()
            .contains("other.exe"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn install_twice_is_idempotent() {
        let dir = tmp("idem");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let inst = Installer {
            claude: dir.join("settings.json"),
            codex: dir.join("hooks.json"),
            exe: "x\\agent-signal-hook.exe".into(),
        };
        inst.install().unwrap();
        inst.install().unwrap();
        let v: Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join("settings.json")).unwrap())
                .unwrap();
        // 每个事件最多一个自己的条目
        let n = own_count(&v);
        assert_eq!(n, CLAUDE_EVENTS.len());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
