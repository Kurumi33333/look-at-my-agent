//! 只读 JSONL 观察器（方案 B）：直接 tail Claude / Codex 的本地 transcript，不装 Hook。
//!
//! 边界：
//!   · 只读，不写、不改、不锁文件
//!   · 只读每个文件尾部 256KB，按行解析；半行丢弃
//!   · 事件类型保守映射；无法识别的行忽略（不猜状态）
//!   · 每个会话一个 Reducer（由 Collector 负责）

use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;

use agent_signal_collector::Collector;
use agent_signal_core::{AgentEvent, EventKind, EventSource, Outcome, Provider, SessionIdentity};
use serde_json::Value;

const TAIL_BYTES: u64 = 256 * 1024;

#[derive(Default)]
pub struct Watcher {
    /// 文件 -> 已读字节偏移
    offsets: HashMap<PathBuf, u64>,
    /// 文件 -> 当前 turn id
    turns: HashMap<PathBuf, String>,
}

#[derive(Debug, Clone)]
pub struct Snapshot {
    pub provider: Provider,
    pub project: String,
    pub session: String,
    pub status: agent_signal_core::UserStatus,
    pub evidence: String,
    pub age_secs: u64,
}

fn home() -> PathBuf {
    PathBuf::from(std::env::var("USERPROFILE").unwrap_or_else(|_| ".".into()))
}

fn recent_files(root: PathBuf, pattern: &str, limit: usize) -> Vec<PathBuf> {
    let mut out: Vec<(PathBuf, std::time::SystemTime)> = Vec::new();
    let mut stack = vec![root];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().and_then(|s| s.to_str()) == Some("jsonl") && pattern.is_empty()
            {
                if let Ok(md) = e.metadata() {
                    if let Ok(t) = md.modified() {
                        out.push((p, t));
                    }
                }
            }
        }
    }
    out.sort_by(|a, b| b.1.cmp(&a.1));
    out.into_iter().take(limit).map(|(p, _)| p).collect()
}

fn s(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(|x| x.as_str()).map(|x| x.to_string())
}

impl Watcher {
    pub fn new() -> Self {
        Self::default()
    }

    /// 扫描最近会话并投递事件；返回是否有新事件
    pub fn poll(&mut self, collector: &mut Collector) -> bool {
        let mut any = false;
        for file in recent_files(home().join(".claude/projects"), "", 2) {
            any |= self.poll_file(&file, Provider::Claude, "claude", collector);
        }
        for file in recent_files(home().join(".codex/sessions"), "", 2) {
            any |= self.poll_file(&file, Provider::Codex, "codex", collector);
        }
        any
    }

    fn poll_file(
        &mut self,
        path: &PathBuf,
        provider: Provider,
        kind: &str,
        collector: &mut Collector,
    ) -> bool {
        let Ok(meta) = std::fs::metadata(path) else {
            return false;
        };
        let len = meta.len();
        let start = self.offsets.get(path).copied().unwrap_or_else(|| {
            // 首读：只看尾部
            len.saturating_sub(TAIL_BYTES)
        });
        if len <= start {
            return false;
        }
        let Ok(mut f) = File::open(path) else {
            return false;
        };
        if f.seek(SeekFrom::Start(start)).is_err() {
            return false;
        }
        let first_read = !self.offsets.contains_key(path);
        let mut buf = Vec::new();
        if f.take(TAIL_BYTES).read_to_end(&mut buf).is_err() {
            return false;
        }
        let text = String::from_utf8_lossy(&buf);
        let mut consumed = 0usize;
        let session_id = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("unknown")
            .to_string();
        let project = path
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str())
            .unwrap_or("session")
            .to_string();

        if first_read {
            // 首次读尾部时先建立 turn 上下文，避免从半截日志开始导致事件被拒
            let id = SessionIdentity {
                provider,
                device_id: "local".into(),
                config_root: "default".into(),
                session_id: session_id.clone(),
            };
            let mut start =
                AgentEvent::new(id.clone(), EventKind::RunStarted, EventSource::Transcript)
                    .with_run("live")
                    .with_turn("live")
                    .with_observation(&format!("{kind}:{session_id}:bootstrap-run"));
            start.received_at_ms = 0;
            let _ = collector.ingest(&start);
            let mut prompt =
                AgentEvent::new(id, EventKind::PromptSubmitted, EventSource::Transcript)
                    .with_run("live")
                    .with_turn("live")
                    .with_observation(&format!("{kind}:{session_id}:bootstrap-prompt"));
            prompt.received_at_ms = 0;
            let _ = collector.ingest(&prompt);
        }

        for (idx, line) in text.split_inclusive('\n').enumerate() {
            if !line.ends_with('\n') {
                break; // 半行，下次再读
            }
            consumed += line.len();
            let Ok(v) = serde_json::from_str::<Value>(line.trim_end()) else {
                continue;
            };
            let ev = self.map_line(&v, provider, kind, &session_id, path, idx);
            if let Some(ev) = ev {
                let _ = collector.ingest(&ev);
            }
        }
        // 只推进到整行处
        let abs = start + consumed as u64;
        self.offsets.insert(path.clone(), abs.min(len));
        consumed > 0
    }

    fn map_line(
        &mut self,
        v: &Value,
        provider: Provider,
        kind: &str,
        session: &str,
        path: &PathBuf,
        idx: usize,
    ) -> Option<AgentEvent> {
        let identity = SessionIdentity {
            provider,
            device_id: "local".into(),
            config_root: "default".into(),
            session_id: session.into(),
        };
        let mut ev = AgentEvent::new(identity, EventKind::Heartbeat, EventSource::Transcript);
        ev.received_at_ms = 0;
        ev.observation_id = format!(
            "{kind}:{session}:{idx}:{}",
            v.get("uuid").and_then(|x| x.as_str()).unwrap_or("")
        );

        let turn = self
            .turns
            .entry(path.clone())
            .or_insert_with(|| "live".to_string())
            .clone();

        match kind {
            "claude" => self.map_claude(v, &mut ev, &turn),
            _ => self.map_codex(v, &mut ev, &turn),
        }?;
        Some(ev)
    }

    fn map_claude(&self, v: &Value, ev: &mut AgentEvent, turn: &str) -> Option<()> {
        let ty = v.get("type").and_then(|x| x.as_str())?;
        let msg = v.get("message");
        match ty {
            "user" => {
                let content = msg?.get("content")?;
                if let Some(arr) = content.as_array() {
                    if let Some(item) = arr
                        .iter()
                        .find(|x| x.get("type").and_then(|t| t.as_str()) == Some("tool_result"))
                    {
                        ev.kind = EventKind::ToolFinished {
                            tool_call_id: s(item, "tool_use_id").unwrap_or_default(),
                            outcome: if item
                                .get("is_error")
                                .and_then(|x| x.as_bool())
                                .unwrap_or(false)
                            {
                                Outcome::Failure
                            } else {
                                Outcome::Success
                            },
                        };
                        ev.turn_id = Some(turn.into());
                        return Some(());
                    }
                    ev.kind = EventKind::PromptSubmitted;
                } else {
                    ev.kind = EventKind::PromptSubmitted;
                }
                ev.turn_id = Some(turn.into());
                Some(())
            }
            "assistant" => {
                let content = msg?.get("content")?.as_array()?;
                if let Some(call) = content
                    .iter()
                    .find(|x| x.get("type").and_then(|t| t.as_str()) == Some("tool_use"))
                {
                    ev.kind = EventKind::ToolStarted {
                        tool_call_id: s(call, "id").unwrap_or_default(),
                    };
                    ev.turn_id = Some(turn.into());
                    return Some(());
                }
                if msg?.get("stop_reason").and_then(|x| x.as_str()) == Some("end_turn") {
                    ev.kind = EventKind::TurnFinished;
                    ev.turn_id = Some(turn.into());
                    return Some(());
                }
                return None;
            }
            "system" if v.get("subtype").and_then(|x| x.as_str()) == Some("stop_hook_summary") => {
                ev.kind = EventKind::StopObserved;
                ev.turn_id = Some(turn.into());
                Some(())
            }
            _ => None,
        }
    }

    fn map_codex(&self, v: &Value, ev: &mut AgentEvent, turn: &str) -> Option<()> {
        let ty = v.get("type")?.as_str()?;
        let payload = v.get("payload")?;
        match ty {
            "event_msg" => {
                let pty = payload.get("type")?.as_str()?;
                match pty {
                    "user_message" => ev.kind = EventKind::PromptSubmitted,
                    "task_complete" => ev.kind = EventKind::TurnFinished,
                    _ => return None,
                }
            }
            "response_item" => {
                let pty = payload.get("type")?.as_str()?;
                match pty {
                    "function_call" => {
                        ev.kind = EventKind::ToolStarted {
                            tool_call_id: s(payload, "call_id").unwrap_or_default(),
                        }
                    }
                    "function_call_output" => {
                        ev.kind = EventKind::ToolFinished {
                            tool_call_id: s(payload, "call_id").unwrap_or_default(),
                            outcome: Outcome::Success,
                        }
                    }
                    _ => return None,
                }
            }
            _ => return None,
        }
        ev.turn_id = Some(turn.into());
        Some(())
    }
}
