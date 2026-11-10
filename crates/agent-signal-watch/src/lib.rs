//! B 模式真实监控：官方只读接口 + 本地 JSONL + 进程存活。
//!
//! 证据优先级（同一会话）：
//!   1. 官方接口 `claude agents --json --all`（Claude）
//!   2. 本地 transcript（Claude / Codex）
//!   3. 进程存活（只用于“是否可能还在”，不能证明状态）
//!
//! 规则：没有明确结束证据就不判 Idle；证据不足保持 Unknown。

use agent_signal_collector::Collector;
use agent_signal_core::{
    AgentEvent, EventKind, EventSource, Outcome, Provider, SessionIdentity, UserStatus,
};
use serde::Deserialize;
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::Command;

const TAIL_BYTES: u64 = 256 * 1024;
const JSONL_MAX_AGE_SECS: u64 = 30 * 60;
const CODEX_MAX_AGE_SECS: u64 = 6 * 60 * 60;

#[derive(Debug, Clone, PartialEq)]
pub struct SessionView {
    pub provider: Provider,
    pub session_id: String,
    pub name: String,
    pub cwd: String,
    pub status: UserStatus,
    pub evidence: String,
    pub pid: Option<u32>,
}

#[derive(Debug, Deserialize)]
struct RawAgent {
    #[serde(default)]
    pid: Option<u32>,
    #[serde(default)]
    cwd: Option<String>,
    #[serde(default)]
    sessionId: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    waitingFor: Option<String>,
}

/// 官方状态 → 用户状态。未知字符串一律 Unknown（不猜）。
pub fn map_official_status(status: &str, waiting_for: Option<&str>) -> UserStatus {
    let s = status.to_ascii_lowercase();
    let w = waiting_for.unwrap_or("").to_ascii_lowercase();
    if w.contains("permission") || s == "waiting" || s == "waiting_user" {
        return UserStatus::WaitingUser;
    }
    match s.as_str() {
        "busy" | "working" | "running" | "active" => UserStatus::Working,
        "idle" | "done" | "completed" | "ready" => UserStatus::Idle,
        "failed" | "error" => UserStatus::Failed,
        "ended" | "exited" => UserStatus::Ended,
        _ => UserStatus::Unknown,
    }
}

pub fn parse_claude_agents(json: &str) -> Vec<SessionView> {
    let Ok(list) = serde_json::from_str::<Vec<RawAgent>>(json) else {
        return Vec::new();
    };
    list.into_iter()
        .filter_map(|a| {
            let session_id = a.sessionId?;
            let status =
                map_official_status(a.status.as_deref().unwrap_or(""), a.waitingFor.as_deref());
            Some(SessionView {
                provider: Provider::Claude,
                session_id,
                name: a.name.unwrap_or_else(|| "Claude".into()),
                cwd: a.cwd.unwrap_or_default(),
                status,
                evidence: "official: claude agents".into(),
                pid: a.pid,
            })
        })
        .collect()
}

/// 读取 Claude 官方的每进程注册表 `~/.claude/sessions/<pid>.json`
/// （c9watch 的 session/detector.rs 也用这个作为会话身份的权威来源）。
/// 返回近 10 分钟仍更新的条目；不启动任何子进程。
pub fn query_claude_registry() -> Vec<SessionView> {
    let home = std::env::var("USERPROFILE").unwrap_or_default();
    let dir = PathBuf::from(home).join(".claude/sessions");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    let mut out = Vec::new();
    for e in entries.flatten() {
        let p = e.path();
        if p.extension().and_then(|s| s.to_str()) != Some("json") {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&p) else {
            continue;
        };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else {
            continue;
        };
        let Some(session_id) = v.get("sessionId").and_then(|x| x.as_str()) else {
            continue;
        };
        let updated = v.get("updatedAt").and_then(|x| x.as_i64()).unwrap_or(0);
        if updated > 0 && now_ms - updated > 10 * 60 * 1000 {
            continue;
        }
        let status = map_official_status(
            v.get("status").and_then(|x| x.as_str()).unwrap_or(""),
            v.get("waitingFor").and_then(|x| x.as_str()),
        );
        out.push(SessionView {
            provider: Provider::Claude,
            session_id: session_id.to_string(),
            name: v
                .get("name")
                .and_then(|x| x.as_str())
                .unwrap_or("Claude")
                .to_string(),
            cwd: v
                .get("cwd")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string(),
            status,
            evidence: "official: ~/.claude/sessions registry".into(),
            pid: v.get("pid").and_then(|x| x.as_u64()).map(|x| x as u32),
        });
    }
    out
}
/// 运行官方只读接口；失败返回 None（保留上一轮结果，不猜）
pub fn query_claude_agents() -> Option<Vec<SessionView>> {
    // npm 安装的是 claude.cmd/ps1，需要经 cmd /C 调用
    let out = Command::new("cmd")
        .args(["/C", "claude", "agents", "--json", "--all"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    Some(parse_claude_agents(&text))
}

// ---------------------------------------------------------------- JSONL 游标

struct Cursor {
    offset: u64,
    pending: Vec<u8>, // 未完成的半行
    session: String,
    provider: Provider,
}

pub struct Watcher {
    collector: Collector,
    cursors: HashMap<PathBuf, Cursor>,
    files: Vec<(PathBuf, Provider)>,
    last_scan: std::time::Instant,
    meta: HashMap<String, (String, String, Option<u32>)>, // session -> (name, cwd, pid)
    official_ids: std::collections::HashSet<String>,
    official_status: HashMap<String, UserStatus>,
    seq: u64,
    last_official_ok: bool,
}

impl Watcher {
    pub fn new() -> Self {
        Self {
            collector: Collector::new(),
            cursors: HashMap::new(),
            files: Vec::new(),
            last_scan: std::time::Instant::now() - std::time::Duration::from_secs(120),
            meta: HashMap::new(),
            official_ids: std::collections::HashSet::new(),
            official_status: HashMap::new(),
            seq: 0,
            last_official_ok: false,
        }
    }

    /// Hook 事件入口（B+）：原始 JSON → provider 映射 → Collector
    pub fn ingest_hook(&mut self, raw: &str) -> bool {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(raw) else {
            return false;
        };
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        let ev = provider_claude::map_hook(&v, "local", "default", now)
            .or_else(|| provider_codex::map_hook(&v, "local", "default", now));
        match ev {
            Some(e) => {
                if let Some(name) = v.get("cwd").and_then(|x| x.as_str()).map(|c| {
                    std::path::Path::new(c)
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("Agent")
                        .to_string()
                }) {
                    self.meta.insert(
                        e.identity.session_id.clone(),
                        (
                            name,
                            v.get("cwd").and_then(|x| x.as_str()).unwrap_or("").into(),
                            None,
                        ),
                    );
                }
                let _ = self.collector.ingest(&e);
                true
            }
            None => false,
        }
    }
    /// 一次轮询：官方接口 → JSONL → 合并快照
    pub fn poll(&mut self) -> Vec<SessionView> {
        let mut official = query_claude_registry();
        if official.is_empty() {
            official = query_claude_agents().unwrap_or_default();
        }
        let official = Some(official);
        let mut official_ids: std::collections::HashSet<String> = std::collections::HashSet::new();
        if let Some(list) = &official {
            for v in list {
                official_ids.insert(v.session_id.clone());
            }
            self.last_official_ok = true;
            for v in list.iter().cloned() {
                self.meta
                    .insert(v.session_id.clone(), (v.name.clone(), v.cwd.clone(), v.pid));
                self.push_official(v);
            }
        } else {
            self.last_official_ok = false;
        }

        if self.last_scan.elapsed().as_secs() >= 60 {
            self.last_scan = std::time::Instant::now();
            self.discover_jsonl();
        }
        eprintln!(
            "[scan] files={} (claude={}, codex={})",
            self.files.len(),
            self.files
                .iter()
                .filter(|(_, p)| *p == Provider::Claude)
                .count(),
            self.files
                .iter()
                .filter(|(_, p)| *p == Provider::Codex)
                .count()
        );
        for (p, prov) in self.files.clone() {
            self.tail_file(&p, prov);
        }

        let mut out: Vec<SessionView> = self
            .collector
            .sessions()
            .into_iter()
            .filter(|s| {
                // 官方接口可用时，只展示官方列出的 Claude 会话；
                // 纯日志里的旧 Claude 会话不再冒出来。
                if s.identity.provider == Provider::Claude && self.last_official_ok {
                    official_ids.contains(&s.identity.session_id)
                } else {
                    true
                }
            })
            .map(|s| {
                let (name, cwd, pid) = self
                    .meta
                    .get(&s.identity.session_id)
                    .cloned()
                    .unwrap_or_else(|| ("Agent".into(), String::new(), None));
                SessionView {
                    provider: s.identity.provider,
                    session_id: s.identity.session_id.clone(),
                    name,
                    cwd,
                    status: s.status,
                    evidence: s.reason,
                    pid,
                }
            })
            .collect();

        // 日志静默 >10 分钟：Working 不再成立，降级为 Unknown（不猜 Idle）
        for v in out.iter_mut() {
            if v.status != UserStatus::Working {
                continue;
            }
            let path = self
                .files
                .iter()
                .find(|(p, _)| {
                    p.file_stem().and_then(|s| s.to_str()) == Some(v.session_id.as_str())
                })
                .map(|(p, _)| p.clone());
            if let Some(path) = path {
                if let Ok(md) = std::fs::metadata(&path) {
                    let quiet = md
                        .modified()
                        .ok()
                        .and_then(|t| t.elapsed().ok())
                        .map(|d| d.as_secs() > 600)
                        .unwrap_or(false);
                    if quiet {
                        v.status = UserStatus::Unknown;
                        v.evidence = "日志已静默超过 10 分钟，无法确认".into();
                    }
                }
            }
        }

        out.sort_by(|a, b| a.session_id.cmp(&b.session_id));
        out
    }

    fn push_official(&mut self, v: SessionView) {
        // Step 2：状态未变化就不重复发事件，避免 turn 每 2 秒被重置
        if let Some(prev) = self.official_status.get(&v.session_id) {
            if *prev == v.status {
                return;
            }
        }
        self.official_status.insert(v.session_id.clone(), v.status);

        let id = SessionIdentity {
            provider: v.provider,
            device_id: "local".into(),
            config_root: "default".into(),
            session_id: v.session_id.clone(),
        };
        self.seq += 1;
        let turn = format!("official-{}", v.session_id);
        let run = "official-run";
        let ev = |kind: EventKind, tag: &str, source: EventSource| AgentEvent {
            schema_version: agent_signal_core::SCHEMA_VERSION,
            identity: id.clone(),
            run_id: Some(run.into()),
            turn_id: Some(turn.clone()),
            agent_id: None,
            parent_agent_id: None,
            tool_call_id: None,
            permission_request_id: None,
            source_event_id: None,
            occurred_at_ms: None,
            received_at_ms: 0,
            kind,
            outcome: None,
            source,
            observation_id: format!("official:{}:{}:{}", v.session_id, self.seq, tag),
        };
        match v.status {
            UserStatus::Working => {
                let _ = self
                    .collector
                    .ingest(&ev(EventKind::RunStarted, "run", EventSource::Hook));
                let _ =
                    self.collector
                        .ingest(&ev(EventKind::PromptSubmitted, "p", EventSource::Hook));
                let _ = self.collector.ingest(&ev(
                    EventKind::ToolStarted {
                        tool_call_id: "official-busy".into(),
                    },
                    "t",
                    EventSource::Hook,
                ));
            }
            UserStatus::Idle => {
                let _ = self
                    .collector
                    .ingest(&ev(EventKind::RunStarted, "run", EventSource::Hook));
                let _ =
                    self.collector
                        .ingest(&ev(EventKind::PromptSubmitted, "p", EventSource::Hook));
                let _ = self.collector.ingest(&ev(
                    EventKind::TurnFinished,
                    "fin",
                    EventSource::Transcript,
                ));
            }
            UserStatus::WaitingUser => {
                let _ = self
                    .collector
                    .ingest(&ev(EventKind::RunStarted, "run", EventSource::Hook));
                let _ =
                    self.collector
                        .ingest(&ev(EventKind::PromptSubmitted, "p", EventSource::Hook));
                let _ = self.collector.ingest(&ev(
                    EventKind::PermissionRequested {
                        request_id: "official".into(),
                    },
                    "pr",
                    EventSource::Hook,
                ));
                let _ = self.collector.ingest(&ev(
                    EventKind::PermissionConfirmed {
                        request_id: "official".into(),
                    },
                    "pc",
                    EventSource::Hook,
                ));
            }
            UserStatus::Failed => {
                let _ = self
                    .collector
                    .ingest(&ev(EventKind::RunStarted, "run", EventSource::Hook));
                let _ =
                    self.collector
                        .ingest(&ev(EventKind::PromptSubmitted, "p", EventSource::Hook));
                let _ = self.collector.ingest(&ev(
                    EventKind::TurnFailed {
                        reason: "official: failed".into(),
                    },
                    "fail",
                    EventSource::Hook,
                ));
            }
            _ => {}
        }
    }

    fn discover_jsonl(&mut self) {
        self.files.clear();
        let home = std::env::var("USERPROFILE").unwrap_or_default();
        let roots = [
            (
                PathBuf::from(&home).join(".claude/projects"),
                Provider::Claude,
            ),
            (
                PathBuf::from(&home).join(".codex/sessions"),
                Provider::Codex,
            ),
        ];
        for (root, provider) in roots {
            let mut stack = vec![root];
            while let Some(dir) = stack.pop() {
                let Ok(entries) = std::fs::read_dir(&dir) else {
                    continue;
                };
                for e in entries.flatten() {
                    let p = e.path();
                    if p.is_dir() {
                        stack.push(p);
                        continue;
                    }
                    if p.extension().and_then(|s| s.to_str()) != Some("jsonl") {
                        continue;
                    }
                    let Ok(md) = e.metadata() else { continue };
                    let max_age = if provider == Provider::Codex {
                        CODEX_MAX_AGE_SECS
                    } else {
                        JSONL_MAX_AGE_SECS
                    };
                    let fresh = md
                        .modified()
                        .ok()
                        .and_then(|t| t.elapsed().ok())
                        .map(|d| d.as_secs() <= max_age)
                        .unwrap_or(false);
                    if !fresh {
                        continue;
                    }
                    self.files.push((p.clone(), provider));
                    if provider == Provider::Codex {
                        if let Ok(mut hf) = std::fs::File::open(&p) {
                            let mut head = vec![0u8; 65536];
                            if let Ok(n) = hf.read(&mut head) {
                                let text = String::from_utf8_lossy(&head[..n]);
                                if let Some(line) = text.lines().next() {
                                    if let Ok(v) = serde_json::from_str::<serde_json::Value>(line) {
                                        if let Some(cwd) = v
                                            .get("payload")
                                            .and_then(|x| x.get("cwd"))
                                            .and_then(|x| x.as_str())
                                        {
                                            let stem = p
                                                .file_stem()
                                                .and_then(|s| s.to_str())
                                                .unwrap_or("codex")
                                                .to_string();
                                            let name = std::path::Path::new(cwd)
                                                .file_name()
                                                .and_then(|s| s.to_str())
                                                .unwrap_or("Codex")
                                                .to_string();
                                            self.meta.insert(stem, (name, cwd.to_string(), None));
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    fn tail_file(&mut self, path: &Path, provider: Provider) {
        let Ok(md) = std::fs::metadata(path) else {
            return;
        };
        let len = md.len();
        let session = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("unknown")
            .to_string();

        let first_read = !self.cursors.contains_key(path);
        if first_read {
            // 读文件头 16KB，拿 session_meta 里的 cwd（Codex）
            if let Ok(mut hf) = std::fs::File::open(path) {
                let mut head = vec![0u8; 16 * 1024];
                if let Ok(n) = hf.read(&mut head) {
                    let text = String::from_utf8_lossy(&head[..n]);
                    for line in text.lines() {
                        if let Ok(v) = serde_json::from_str::<serde_json::Value>(line) {
                            let _ = self.map_line(provider, &session, &v);
                        }
                    }
                }
            }
        }
        if !self.cursors.contains_key(path) {
            self.cursors.insert(
                path.to_path_buf(),
                Cursor {
                    offset: len.saturating_sub(TAIL_BYTES),
                    pending: Vec::new(),
                    session: session.clone(),
                    provider,
                },
            );
        }
        let (mut offset, pending) = {
            let c = self.cursors.get(path).unwrap();
            (c.offset, c.pending.clone())
        };
        if len < offset {
            offset = 0;
        }
        if len == offset {
            return;
        }
        let Ok(mut f) = std::fs::File::open(path) else {
            return;
        };
        if f.seek(SeekFrom::Start(offset)).is_err() {
            return;
        }
        let mut buf = Vec::new();
        if f.take(TAIL_BYTES).read_to_end(&mut buf).is_err() {
            return;
        }
        let mut data = pending;
        data.extend_from_slice(&buf);
        if first_read {
            let id = SessionIdentity {
                provider,
                device_id: "local".into(),
                config_root: "default".into(),
                session_id: session.clone(),
            };
            self.seq += 1;
            let mut run =
                AgentEvent::new(id.clone(), EventKind::RunStarted, EventSource::Transcript);
            run.run_id = Some("log-run".into());
            run.turn_id = None;
            run.observation_id = format!("jsonl:{}:bootstrap-run", session);
            let _ = self.collector.ingest(&run);
        }

        let mut consumed = 0usize;
        for line in data.split_inclusive(|b| *b == b'\n') {
            if !line.ends_with(b"\n") {
                break;
            }
            consumed += line.len();
            let text = String::from_utf8_lossy(line);
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(text.trim_end()) {
                if let Some(ev) = self.map_line(provider, &session, &v) {
                    let _ = self.collector.ingest(&ev);
                }
            }
        }
        let rest = if consumed < data.len() {
            data[consumed..].to_vec()
        } else {
            Vec::new()
        };
        if let Some(c) = self.cursors.get_mut(path) {
            c.offset = offset + consumed as u64;
            c.pending = rest;
        }
    }
    fn map_line(
        &mut self,
        provider: Provider,
        session: &str,
        v: &serde_json::Value,
    ) -> Option<AgentEvent> {
        // Codex 的 session_meta 提供 cwd，用它作为项目名
        if v.get("type").and_then(|x| x.as_str()) == Some("session_meta") {
            if let Some(cwd) = v
                .get("payload")
                .and_then(|p| p.get("cwd"))
                .and_then(|x| x.as_str())
            {
                let name = std::path::Path::new(cwd)
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("Codex")
                    .to_string();
                self.meta
                    .insert(session.to_string(), (name, cwd.to_string(), None));
                eprintln!("[meta-hit] {}", cwd);
            }
            return None;
        }
        let id = SessionIdentity {
            provider,
            device_id: "local".into(),
            config_root: "default".into(),
            session_id: session.into(),
        };
        let mut ev = AgentEvent::new(id, EventKind::Heartbeat, EventSource::Transcript);
        ev.run_id = Some("log-run".into());
        ev.turn_id = Some("log-turn".into());
        self.seq += 1;
        ev.observation_id = format!("jsonl:{session}:{}", self.seq);
        ev.received_at_ms = 0;

        match provider {
            Provider::Claude => map_claude(v, &mut ev)?,
            Provider::Codex => map_codex(v, &mut ev)?,
        }
        Some(ev)
    }
}

fn map_claude(v: &serde_json::Value, ev: &mut AgentEvent) -> Option<()> {
    let ty = v.get("type")?.as_str()?;
    match ty {
        "user" => {
            let content = v.get("message")?.get("content")?;
            if let Some(arr) = content.as_array() {
                if let Some(item) = arr
                    .iter()
                    .find(|x| x.get("type").and_then(|t| t.as_str()) == Some("tool_result"))
                {
                    let is_err = item
                        .get("is_error")
                        .and_then(|x| x.as_bool())
                        .unwrap_or(false);
                    ev.kind = EventKind::ToolFinished {
                        tool_call_id: item
                            .get("tool_use_id")
                            .and_then(|x| x.as_str())
                            .unwrap_or_default()
                            .to_string(),
                        outcome: if is_err {
                            Outcome::Failure
                        } else {
                            Outcome::Success
                        },
                    };
                    return Some(());
                }
            }
            ev.kind = EventKind::PromptSubmitted;
            Some(())
        }
        "assistant" => {
            let msg = v.get("message")?;
            let arr = msg.get("content")?.as_array()?;
            if let Some(call) = arr
                .iter()
                .find(|x| x.get("type").and_then(|t| t.as_str()) == Some("tool_use"))
            {
                ev.kind = EventKind::ToolStarted {
                    tool_call_id: call
                        .get("id")
                        .and_then(|x| x.as_str())
                        .unwrap_or_default()
                        .to_string(),
                };
                return Some(());
            }
            if msg.get("stop_reason").and_then(|x| x.as_str()) == Some("end_turn") {
                ev.kind = EventKind::TurnFinished;
                return Some(());
            }
            None
        }
        _ => None,
    }
}

fn map_codex(v: &serde_json::Value, ev: &mut AgentEvent) -> Option<()> {
    let ty = v.get("type")?.as_str()?;
    let payload = v.get("payload")?;
    match ty {
        "event_msg" => match payload.get("type")?.as_str()? {
            "user_message" => ev.kind = EventKind::PromptSubmitted,
            "task_complete" => ev.kind = EventKind::TurnFinished,
            _ => return None,
        },
        "response_item" => match payload.get("type")?.as_str()? {
            "function_call" | "custom_tool_call" => {
                ev.kind = EventKind::ToolStarted {
                    tool_call_id: payload
                        .get("call_id")
                        .and_then(|x| x.as_str())
                        .unwrap_or_default()
                        .to_string(),
                }
            }
            "function_call_output" | "custom_tool_call_output" => {
                ev.kind = EventKind::ToolFinished {
                    tool_call_id: payload
                        .get("call_id")
                        .and_then(|x| x.as_str())
                        .unwrap_or_default()
                        .to_string(),
                    outcome: Outcome::Success,
                }
            }
            _ => return None,
        },
        _ => return None,
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn official_status_mapping() {
        assert_eq!(map_official_status("busy", None), UserStatus::Working);
        assert_eq!(map_official_status("idle", None), UserStatus::Idle);
        assert_eq!(
            map_official_status("waiting", Some("permission prompt")),
            UserStatus::WaitingUser
        );
        assert_eq!(
            map_official_status("something-new", None),
            UserStatus::Unknown
        );
    }

    #[test]
    fn parse_official_payload() {
        let json = r#"[{"pid":1,"cwd":"D:\\x","sessionId":"s1","name":"n","status":"idle"}]"#;
        let v = parse_claude_agents(json);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].status, UserStatus::Idle);
        assert_eq!(v[0].session_id, "s1");
    }

    #[test]
    fn unknown_json_is_empty() {
        assert!(parse_claude_agents("not json").is_empty());
    }

    #[test]
    fn status_never_defaults_to_idle() {
        // 空状态必须是 Unknown，不能因为“没事件”就灰
        assert_eq!(map_official_status("", None), UserStatus::Unknown);
    }
}
