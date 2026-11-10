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
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

const TAIL_BYTES: u64 = 256 * 1024;
const JSONL_MAX_AGE_SECS: u64 = 30 * 60;
const CODEX_MAX_AGE_SECS: u64 = 10 * 60;

#[derive(Debug, Clone, PartialEq)]
pub struct SessionView {
    pub provider: Provider,
    pub session_id: String,
    pub name: String,
    pub cwd: String,
    pub status: UserStatus,
    pub evidence: String,
    pub pid: Option<u32>,
    pub updated_ms: i64,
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
                updated_ms: 0,
            })
        })
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Liveness {
    Alive,
    Dead,
    Unknown,
}

/// 进程存活 + 状态分类。规则：
/// - 活着：用注册表状态
/// - 已死：不判 Ended（可能只是 CLI 退出），一律 Unknown
/// - 无法确认：Unknown
fn classify(liveness: Liveness, kind: &str, status: UserStatus) -> (UserStatus, &'static str) {
    match liveness {
        Liveness::Alive => match status {
            UserStatus::Unknown => (UserStatus::Unknown, "进程存活，但注册表状态未知"),
            _ => (status, "official: registry + process verified"),
        },
        Liveness::Dead => {
            if kind.eq_ignore_ascii_case("background") {
                (UserStatus::Unknown, "后台任务进程已退出，完成状态未知")
            } else {
                (UserStatus::Unknown, "进程已退出，未见明确结束事件")
            }
        }
        Liveness::Unknown => (UserStatus::Unknown, "无法确认进程身份，保留 Unknown"),
    }
}

#[cfg(windows)]
fn process_liveness(pid: u32, expected_start: Option<u64>) -> Liveness {
    use windows::Win32::Foundation::{CloseHandle, FILETIME};
    use windows::Win32::System::Threading::{
        GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    unsafe {
        match OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
            Ok(h) if !h.is_invalid() => {
                let mut created = FILETIME::default();
                let mut exit = FILETIME::default();
                let mut kernel = FILETIME::default();
                let mut user = FILETIME::default();
                let ok =
                    GetProcessTimes(h, &mut created, &mut exit, &mut kernel, &mut user).is_ok();
                let _ = CloseHandle(h);
                if !ok {
                    return Liveness::Unknown;
                }
                let actual = ((created.dwHighDateTime as u64) << 32) | created.dwLowDateTime as u64;
                if let Some(expected) = expected_start {
                    if expected > 0 && actual != expected {
                        return Liveness::Dead; // PID 已被复用
                    }
                }
                Liveness::Alive
            }
            Err(e) => {
                if (e.code().0 & 0xFFFF) == 87 {
                    Liveness::Dead // ERROR_INVALID_PARAMETER：进程不存在
                } else {
                    Liveness::Unknown
                }
            }
            _ => Liveness::Unknown,
        }
    }
}

#[cfg(not(windows))]
fn process_liveness(_pid: u32, _expected: Option<u64>) -> Liveness {
    Liveness::Unknown
}

/// 读取 Claude 官方的每进程注册表 `~/.claude/sessions/<pid>.json`
/// （c9watch session/detector.rs 同款来源）。不启动任何子进程。
/// 存活校验：PID + 进程创建时间（procStart），防止 PID 复用。
pub fn query_claude_registry() -> Vec<SessionView> {
    let home = std::env::var("USERPROFILE").unwrap_or_default();
    let dir = PathBuf::from(home).join(".claude/sessions");
    query_registry_at(&dir)
}

fn query_registry_at(dir: &Path) -> Vec<SessionView> {
    let Ok(entries) = std::fs::read_dir(dir) else {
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
        let pid = v
            .get("pid")
            .and_then(|x| x.as_u64())
            .map(|x| x as u32)
            .unwrap_or(0);
        let expected_start = v
            .get("procStart")
            .and_then(|x| x.as_str())
            .and_then(|s| s.parse::<u64>().ok());
        let kind = v
            .get("kind")
            .and_then(|x| x.as_str())
            .unwrap_or("interactive");
        let updated = v.get("updatedAt").and_then(|x| x.as_i64()).unwrap_or(0);

        let liveness = if pid == 0 {
            Liveness::Unknown
        } else {
            process_liveness(pid, expected_start)
        };

        // 已死且注册表也很久没更新 → 清理；活着则不管多久都保留
        if liveness == Liveness::Dead && updated > 0 && now_ms - updated > 10 * 60 * 1000 {
            continue;
        }
        if liveness == Liveness::Unknown && updated > 0 && now_ms - updated > 10 * 60 * 1000 {
            continue;
        }

        let registry_status = map_official_status(
            v.get("status").and_then(|x| x.as_str()).unwrap_or(""),
            v.get("waitingFor").and_then(|x| x.as_str()),
        );
        let (status, evidence) = classify(liveness, kind, registry_status);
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
            evidence: evidence.into(),
            pid: if pid == 0 { None } else { Some(pid) },
            updated_ms: updated,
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
    codex_open: std::collections::HashSet<String>,
    updated: HashMap<String, i64>,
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
            codex_open: std::collections::HashSet::new(),
            updated: HashMap::new(),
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
                if v.updated_ms > 0 {
                    self.updated.insert(v.session_id.clone(), v.updated_ms);
                }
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
                    updated_ms: self
                        .updated
                        .get(&s.identity.session_id)
                        .copied()
                        .unwrap_or(0),
                }
            })
            .collect();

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
            _ => {
                // Unknown：先把回合建立起来，再发证据过期，避免旧的绿/黄状态残留
                let _ = self
                    .collector
                    .ingest(&ev(EventKind::RunStarted, "run", EventSource::Hook));
                let _ =
                    self.collector
                        .ingest(&ev(EventKind::PromptSubmitted, "p", EventSource::Hook));
                let _ = self.collector.ingest(&ev(
                    EventKind::EvidenceExpired,
                    "expired",
                    EventSource::Hook,
                ));
            }
        }
    }

    fn discover_jsonl(&mut self) {
        let codex_alive = codex_process_alive();
        let codex_names = load_codex_names();
        self.files.clear();
        let home = std::env::var("USERPROFILE").unwrap_or_default();
        let roots = [(
            PathBuf::from(&home).join(".claude/projects"),
            Provider::Claude,
        )];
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

        // Codex：只读 state_5.sqlite 的 threads 索引（权威元数据），不扫历史目录
        if codex_alive {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0);
            let children: std::collections::HashSet<String> = std::collections::HashSet::new();
            let mut shown = 0usize;
            let threads = query_codex_threads();
            let mut included = 0usize;
            let mut deferred: Vec<&CodexThread> = Vec::new();
            for t in &threads {
                if children.contains(&t.id) {
                    continue;
                }
                if !t.rollout_path.exists() {
                    continue;
                }
                let window_min = std::env::var("LAMA_WINDOW_MIN")
                    .ok()
                    .and_then(|s| s.parse::<i64>().ok())
                    .unwrap_or(30);
                let recent = now - t.updated_ms <= window_min * 60 * 1000;
                let hot = std::fs::metadata(&t.rollout_path)
                    .ok()
                    .and_then(|m| m.modified().ok())
                    .and_then(|x| x.elapsed().ok())
                    .map(|d| d.as_secs() < 10 * 60)
                    .unwrap_or(false);
                if recent || hot {
                    if included >= 8 {
                        break;
                    }
                    add_codex_thread(&mut self.meta, &mut self.files, &mut self.updated, t);
                    included += 1;
                } else {
                    deferred.push(t);
                }
            }
            // 长任务兜底：对未进入近期窗口的会话做一次生命周期检查，Working 仍保留。
            // 结果按文件签名缓存，后续扫描几乎无成本。
            for t in deferred.into_iter().take(8) {
                if included >= 8 {
                    break;
                }
                if classify_rollout(&t.rollout_path) == CodexLifecycle::Working {
                    add_codex_thread(&mut self.meta, &mut self.files, &mut self.updated, t);
                    included += 1;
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
            if let Ok(mut hf) = open_shared(path) {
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
        if first_read && provider == Provider::Codex {
            let base_id = SessionIdentity {
                provider,
                device_id: "local".into(),
                config_root: "default".into(),
                session_id: session.clone(),
            };
            // 先建立会话（Unknown），再按生命周期事件升级状态
            let mut run = AgentEvent::new(
                base_id.clone(),
                EventKind::RunStarted,
                EventSource::Transcript,
            );
            run.run_id = Some("log-run".into());
            run.turn_id = None;
            run.observation_id = format!("jsonl:{}:bootstrap-run", session);
            let _ = self.collector.ingest(&run);
            // 从 rollout 尾部判定当前回合状态：task_started / task_complete / turn_aborted
            let lifecycle = classify_rollout(path);
            if lifecycle != CodexLifecycle::Unknown {
                let mut prompt = AgentEvent::new(
                    base_id.clone(),
                    EventKind::PromptSubmitted,
                    EventSource::Transcript,
                );
                prompt.run_id = Some("log-run".into());
                prompt.turn_id = Some("log-turn".into());
                prompt.observation_id = format!("jsonl:{}:bootstrap-prompt", session);
                let _ = self.collector.ingest(&prompt);
                self.codex_open.insert(session.clone());
                if matches!(
                    lifecycle,
                    CodexLifecycle::Completed | CodexLifecycle::Aborted
                ) {
                    let mut end =
                        AgentEvent::new(base_id, EventKind::TurnFinished, EventSource::Transcript);
                    end.run_id = Some("log-run".into());
                    end.turn_id = Some("log-turn".into());
                    end.observation_id = format!("jsonl:{}:bootstrap-end", session);
                    let _ = self.collector.ingest(&end);
                    self.codex_open.remove(&session);
                }
            }
        }
        if !self.cursors.contains_key(path) {
            self.cursors.insert(
                path.to_path_buf(),
                Cursor {
                    offset: len.saturating_sub(if provider == Provider::Codex {
                        4 * 1024 * 1024
                    } else {
                        TAIL_BYTES
                    }),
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
        let Ok(mut f) = open_shared(path) else {
            eprintln!("[tail-open-fail] {}", path.display());
            return;
        };
        if f.seek(SeekFrom::Start(offset)).is_err() {
            return;
        }
        let mut buf = Vec::new();
        if f.take(if provider == Provider::Codex {
            4 * 1024 * 1024
        } else {
            TAIL_BYTES
        })
        .read_to_end(&mut buf)
        .is_err()
        {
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

        if provider == Provider::Codex {
            eprintln!(
                "[codex-read] {} bytes={} head={}",
                session,
                data.len(),
                String::from_utf8_lossy(&data[..data.len().min(160)])
            );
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
            "task_complete" | "turn_aborted" => ev.kind = EventKind::TurnFinished,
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

#[derive(Clone)]
pub struct CodexThread {
    pub id: String,
    pub rollout_path: PathBuf,
    pub cwd: String,
    pub title: String,
    pub updated_ms: i64,
}

fn add_codex_thread(
    meta: &mut HashMap<String, (String, String, Option<u32>)>,
    files: &mut Vec<(PathBuf, Provider)>,
    updated: &mut HashMap<String, i64>,
    t: &CodexThread,
) {
    let stem = t
        .rollout_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("codex")
        .to_string();
    let cwd = t.cwd.trim_start_matches("\\\\?\\").to_string();
    updated.insert(stem.clone(), t.updated_ms);
    meta.insert(stem, (t.title.clone(), cwd, None));
    files.push((t.rollout_path.clone(), Provider::Codex));
}
/// 只读 `~/.codex/state_5.sqlite` 的 threads 表（官方本地索引）。
/// 打开时使用 READ_ONLY + query_only，绝不写库。
pub fn query_codex_threads() -> Vec<CodexThread> {
    use rusqlite::{Connection, OpenFlags};
    let home = std::env::var("USERPROFILE").unwrap_or_default();
    let db = PathBuf::from(home).join(".codex/state_5.sqlite");
    let Ok(conn) = Connection::open_with_flags(
        &db,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    ) else {
        return Vec::new();
    };
    let _ = conn.pragma_update(None, "query_only", true);
    let Ok(mut stmt) = conn.prepare(
        "select id, coalesce(rollout_path,''), coalesce(cwd,''), coalesce(nullif(title,''), name, ''), \
         cast(coalesce(updated_at_ms,0) as integer) from threads where archived = 0 \
         and coalesce(thread_source,'') <> 'subagent' and agent_role is null \
         order by updated_at_ms desc limit 30",
    ) else {
        return Vec::new();
    };
    let rows = stmt.query_map([], |r| {
        Ok(CodexThread {
            id: r.get(0)?,
            rollout_path: PathBuf::from(r.get::<_, String>(1)?),
            cwd: r.get(2)?,
            title: r.get(3)?,
            updated_ms: r.get::<_, i64>(4).unwrap_or(0),
        })
    });
    match rows {
        Ok(it) => it.filter_map(|x| x.ok()).collect(),
        Err(_) => Vec::new(),
    }
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CodexLifecycle {
    Working,
    Completed,
    Aborted,
    Unknown,
}

/// 从 rollout 尾部按 64KB → 512KB → 4MB 逐级放大，找最近一条生命周期事件。
/// 找不到就 Unknown——绝不把“没看到”当成 idle。
pub fn classify_rollout(path: &Path) -> CodexLifecycle {
    use std::sync::Mutex;
    static CACHE: Mutex<
        Option<std::collections::HashMap<std::path::PathBuf, (u64, u64, CodexLifecycle)>>,
    > = Mutex::new(None);
    let sig = std::fs::metadata(path)
        .ok()
        .map(|m| {
            (
                m.len(),
                m.modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_millis() as u64)
                    .unwrap_or(0),
            )
        })
        .unwrap_or((0, 0));
    if let Ok(g) = CACHE.lock() {
        if let Some(map) = g.as_ref() {
            if let Some((len, mtime, state)) = map.get(path) {
                if *len == sig.0 && *mtime == sig.1 {
                    return *state;
                }
            }
        }
    }
    let state = classify_rollout_inner(path);
    if let Ok(mut g) = CACHE.lock() {
        g.get_or_insert_with(std::collections::HashMap::new)
            .insert(path.to_path_buf(), (sig.0, sig.1, state));
    }
    state
}

fn classify_rollout_inner(path: &Path) -> CodexLifecycle {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut f) = open_shared(path) else {
        return CodexLifecycle::Unknown;
    };
    let Ok(size) = f.metadata().map(|m| m.len()) else {
        return CodexLifecycle::Unknown;
    };
    for window in [64 * 1024u64, 512 * 1024, 4 * 1024 * 1024] {
        let len = window.min(size);
        if len == 0 {
            break;
        }
        if f.seek(SeekFrom::Start(size - len)).is_err() {
            return CodexLifecycle::Unknown;
        }
        let mut buf = vec![0u8; len as usize];
        if f.read_exact(&mut buf).is_err() {
            return CodexLifecycle::Unknown;
        }
        let text = String::from_utf8_lossy(&buf);
        for line in text.lines().rev() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else {
                continue;
            };
            if v.get("type").and_then(|x| x.as_str()) != Some("event_msg") {
                continue;
            }
            match v
                .get("payload")
                .and_then(|p| p.get("type"))
                .and_then(|x| x.as_str())
                .unwrap_or("")
            {
                "task_started" => return CodexLifecycle::Working,
                "task_complete" => return CodexLifecycle::Completed,
                "turn_aborted" => return CodexLifecycle::Aborted,
                _ => {}
            }
        }
        if len >= size {
            break;
        }
    }
    CodexLifecycle::Unknown
}
/// Codex 会独占打开正在写入的 rollout；必须用共享读写方式打开，否则读不到活跃会话。
fn open_shared(path: &Path) -> std::io::Result<std::fs::File> {
    std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0x0000_0007) // READ | WRITE | DELETE
        .open(path)
}
fn query_codex_child_ids() -> std::collections::HashSet<String> {
    use rusqlite::{Connection, OpenFlags};
    let home = std::env::var("USERPROFILE").unwrap_or_default();
    let db = PathBuf::from(home).join(".codex/state_5.sqlite");
    let mut out = std::collections::HashSet::new();
    if let Ok(conn) = Connection::open_with_flags(
        db,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    ) {
        if let Ok(mut stmt) = conn.prepare("select child_thread_id from thread_spawn_edges") {
            if let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(0)) {
                for id in rows.flatten() {
                    out.insert(id);
                }
            }
        }
    }
    out
}

fn id_from_stem(stem: &str) -> Option<String> {
    let parts: Vec<&str> = stem.split('-').collect();
    if parts.len() >= 5 {
        Some(parts[parts.len() - 5..].join("-"))
    } else {
        None
    }
}

/// 读取 `~/.codex/session_index.jsonl` 的 thread_name（官方索引）
fn load_codex_names() -> std::collections::HashMap<String, String> {
    let home = std::env::var("USERPROFILE").unwrap_or_default();
    let path = PathBuf::from(home).join(".codex/session_index.jsonl");
    let mut out = std::collections::HashMap::new();
    if let Ok(text) = std::fs::read_to_string(path) {
        for line in text.lines() {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(line) {
                if let (Some(id), Some(name)) = (
                    v.get("id").and_then(|x| x.as_str()),
                    v.get("thread_name").and_then(|x| x.as_str()),
                ) {
                    out.insert(id.to_string(), name.to_string());
                }
            }
        }
    }
    out
}

/// 是否有 Codex 进程在运行（codex.exe / codex app-server 均为此名）
#[cfg(windows)]
fn codex_process_alive() -> bool {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return false;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut found = false;
        if Process32FirstW(snap, &mut entry).is_ok() {
            loop {
                let end = entry
                    .szExeFile
                    .iter()
                    .position(|c| *c == 0)
                    .unwrap_or(entry.szExeFile.len());
                let name = String::from_utf16_lossy(&entry.szExeFile[..end]);
                if name.eq_ignore_ascii_case("codex.exe") {
                    found = true;
                    break;
                }
                if Process32NextW(snap, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
        found
    }
}

#[cfg(not(windows))]
fn codex_process_alive() -> bool {
    false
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
    fn rollout_lifecycle_classification() {
        let dir = std::env::temp_dir().join(format!("as-life-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let write = |name: &str, typ: &str| {
            let p = dir.join(name);
            let line = format!(
                "{{\"type\":\"event_msg\",\"payload\":{{\"type\":\"{typ}\",\"turn_id\":\"t\"}}}}\n"
            );
            std::fs::write(&p, line).unwrap();
            p
        };
        assert_eq!(
            classify_rollout(&write("a.jsonl", "task_started")),
            CodexLifecycle::Working
        );
        assert_eq!(
            classify_rollout(&write("b.jsonl", "task_complete")),
            CodexLifecycle::Completed
        );
        assert_eq!(
            classify_rollout(&write("c.jsonl", "turn_aborted")),
            CodexLifecycle::Aborted
        );
        let none = dir.join("d.jsonl");
        std::fs::write(&none, "{\"type\":\"response_item\"}\n").unwrap();
        assert_eq!(classify_rollout(&none), CodexLifecycle::Unknown);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn threads_query_smoke() {
        let t = query_codex_threads();
        eprintln!("[threads] count={}", t.len());
        for x in t.iter().take(8) {
            eprintln!(
                "  {} {} {}",
                &x.id[..8.min(x.id.len())],
                x.updated_ms,
                x.title
            );
        }
    }

    #[test]
    fn unknown_json_is_empty() {
        assert!(parse_claude_agents("not json").is_empty());
    }

    #[test]
    fn registry_dead_pid_is_unknown() {
        let dir = std::env::temp_dir().join(format!("as-reg-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let json = format!(
            r#"{{"pid":999999,"sessionId":"dead-1","cwd":"D:\\x","kind":"interactive","status":"busy","updatedAt":{now}}}"#
        );
        std::fs::write(dir.join("999999.json"), json).unwrap();
        let views = query_registry_at(&dir);
        assert_eq!(views.len(), 1);
        assert_eq!(views[0].status, UserStatus::Unknown);
        assert!(views[0].evidence.contains("进程已退出"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn registry_pid_reuse_is_unknown() {
        let dir = std::env::temp_dir().join(format!("as-reg-reuse-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let json = format!(
            r#"{{"pid":{},"sessionId":"reuse-1","cwd":"D:\\x","kind":"interactive","status":"busy","procStart":"1","updatedAt":{now}}}"#,
            std::process::id()
        );
        std::fs::write(dir.join("reuse.json"), json).unwrap();
        let views = query_registry_at(&dir);
        assert_eq!(views.len(), 1);
        assert_eq!(views[0].status, UserStatus::Unknown);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn liveness_classification() {
        assert_eq!(
            classify(Liveness::Alive, "interactive", UserStatus::Working).0,
            UserStatus::Working
        );
        assert_eq!(
            classify(Liveness::Dead, "interactive", UserStatus::Working).0,
            UserStatus::Unknown
        );
        assert!(classify(Liveness::Dead, "background", UserStatus::Working)
            .1
            .contains("后台"));
        assert_eq!(
            classify(Liveness::Unknown, "interactive", UserStatus::Idle).0,
            UserStatus::Unknown
        );
    }

    #[test]
    fn status_never_defaults_to_idle() {
        // 空状态必须是 Unknown，不能因为“没事件”就灰
        assert_eq!(map_official_status("", None), UserStatus::Unknown);
    }
}
