//! AgentSignal 核心：统一事件协议 v1 + 单线程状态机（Reducer）
//!
//! 设计铁律（见 docs/state-invariants.md）：
//!   1. 隔离：事件必须绑定到当前 session / run / turn，否则不得改主状态。
//!   2. 因果：旧 turn / 旧 run 的事件不得覆盖新状态。
//!   3. 并发：按 tool_call_id 管理并发工具，单个工具完成 ≠ 回合完成。
//!   4. 等待：权限队列独立，必须拿到对应 resolved 才清除。
//!   5. 结束与重启：resume 产生新 run epoch，回放不得重复弹出历史失败。
//!   6. 失联：强证据表示活动中但进程消失 → 可配置新鲜度 → 过期转 Unknown。
//!   7. 失败优先级：Failed 直到新回合开始才解除；中断不冒充失败。

use serde::{Deserialize, Serialize};
use std::collections::HashSet;

pub const SCHEMA_VERSION: u16 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Provider {
    Claude,
    Codex,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum EventSource {
    Hook,
    Transcript,
    Process,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Outcome {
    Success,
    Failure,
    Cancelled,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum EventKind {
    SessionStarted,
    RunStarted,
    RunResumed,
    PromptSubmitted,
    ModelStarted,
    ModelFinished,
    ToolStarted {
        tool_call_id: String,
    },
    ToolFinished {
        tool_call_id: String,
        outcome: Outcome,
    },
    /// 仅是"可能有人在等"的候选，不直接染色
    PermissionRequested {
        request_id: String,
    },
    /// 已确认确实在等待人工
    PermissionConfirmed {
        request_id: String,
    },
    PermissionResolved {
        request_id: String,
    },
    AssistantText,
    /// 只有可确认的 transcript 完成记录才能生成
    TurnFinished,
    /// 明确的回合级终止失败（如 Claude StopFailure）
    TurnFailed {
        reason: String,
    },
    Interrupted,
    SessionEnded,
    SubagentStarted {
        agent_id: String,
    },
    SubagentFinished {
        agent_id: String,
    },
    /// Stop Hook：只是"可能结束"的证据
    StopObserved,
    Heartbeat,
    EvidenceExpired,
}

/// 会话身份主键（不含 PID；PID 不能当全局唯一身份）
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SessionIdentity {
    pub provider: Provider,
    pub device_id: String,
    pub config_root: String,
    pub session_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentEvent {
    pub schema_version: u16,
    pub identity: SessionIdentity,
    /// resume 之后的运行实例
    pub run_id: Option<String>,
    pub turn_id: Option<String>,
    pub agent_id: Option<String>,
    pub parent_agent_id: Option<String>,
    pub tool_call_id: Option<String>,
    pub permission_request_id: Option<String>,
    pub source_event_id: Option<String>,
    pub occurred_at_ms: Option<i64>,
    pub received_at_ms: i64,
    pub kind: EventKind,
    pub outcome: Option<Outcome>,
    pub source: EventSource,
    /// 去重指纹（Hook 无稳定 ID 时生成）；与事件 ID 不是一回事
    pub observation_id: String,
}

impl AgentEvent {
    pub fn new(identity: SessionIdentity, kind: EventKind, source: EventSource) -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            identity,
            run_id: None,
            turn_id: None,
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
            observation_id: String::new(),
        }
    }

    pub fn with_run(mut self, run: &str) -> Self {
        self.run_id = Some(run.to_string());
        self
    }
    pub fn with_turn(mut self, turn: &str) -> Self {
        self.turn_id = Some(turn.to_string());
        self
    }
    pub fn with_observation(mut self, id: &str) -> Self {
        self.observation_id = id.to_string();
        self
    }
    pub fn at(mut self, ms: i64) -> Self {
        self.received_at_ms = ms;
        self
    }
}

/// 用户可见状态（灯色语义）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum UserStatus {
    Working,
    WaitingUser,
    Failed,
    Idle,
    Ended,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApplyResult {
    Applied,
    OtherSession,
    OldRun,
    NewRunWithoutStart,
    Duplicate,
    OldTurn,
    UntrustedTurn,
    MissingTurn,
    WeakEvidence,
    TerminalBarrier,
    Ignored,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StateSnapshot {
    pub identity: SessionIdentity,
    pub status: UserStatus,
    pub run_epoch: u32,
    pub turn_epoch: u32,
    pub active_tools: Vec<String>,
    pub pending_permissions: Vec<String>,
    pub reason: String,
}

pub struct SessionReducer {
    identity: SessionIdentity,
    status: UserStatus,
    run_epoch: u32,
    turn_epoch: u32,
    active_run: Option<String>,
    active_turn: Option<String>,
    active_tools: HashSet<String>,
    pending_permissions: HashSet<String>,
    permission_candidates: HashSet<String>,
    seen: HashSet<(EventSource, String)>,
    terminal_barrier: bool,
    reason: String,
}

impl SessionReducer {
    pub fn new(identity: SessionIdentity) -> Self {
        Self {
            identity,
            status: UserStatus::Unknown,
            run_epoch: 0,
            turn_epoch: 0,
            active_run: None,
            active_turn: None,
            active_tools: HashSet::new(),
            pending_permissions: HashSet::new(),
            permission_candidates: HashSet::new(),
            seen: HashSet::new(),
            terminal_barrier: false,
            reason: "尚无证据".into(),
        }
    }

    pub fn snapshot(&self) -> StateSnapshot {
        let mut tools: Vec<String> = self.active_tools.iter().cloned().collect();
        tools.sort();
        let mut perms: Vec<String> = self.pending_permissions.iter().cloned().collect();
        perms.sort();
        StateSnapshot {
            identity: self.identity.clone(),
            status: self.status,
            run_epoch: self.run_epoch,
            turn_epoch: self.turn_epoch,
            active_tools: tools,
            pending_permissions: perms,
            reason: self.reason.clone(),
        }
    }

    pub fn status(&self) -> UserStatus {
        self.status
    }

    /// 唯一入口：所有状态变更都必须经过这里
    pub fn apply(&mut self, event: &AgentEvent) -> ApplyResult {
        // 1) 会话隔离
        if event.identity != self.identity {
            return ApplyResult::OtherSession;
        }
        // 2) 去重（事件 ID 与指纹分离；空指纹一律视为重复，避免无主事件污染）
        if event.observation_id.is_empty() {
            return ApplyResult::Duplicate;
        }
        if self
            .seen
            .contains(&(event.source, event.observation_id.clone()))
        {
            return ApplyResult::Duplicate;
        }

        // 3) run epoch
        if let Some(run) = &event.run_id {
            match &self.active_run {
                Some(cur) if cur == run => {}
                Some(_) if matches!(event.kind, EventKind::RunStarted) => {
                    self.run_epoch += 1;
                    self.active_run = Some(run.clone());
                    self.turn_epoch = 0;
                    self.active_turn = None;
                    self.active_tools.clear();
                    self.pending_permissions.clear();
                    self.permission_candidates.clear();
                    self.terminal_barrier = false;
                    self.mark_seen(event);
                    self.status = UserStatus::Working;
                    self.reason = "新运行实例（resume/fork）".into();
                    return ApplyResult::Applied;
                }
                Some(_) => return ApplyResult::NewRunWithoutStart,
                None => {
                    // 首次观测到的 run：可以接纳（此时没有任何历史状态可被污染）；
                    // 之后切换到**另一个** run 才要求必须先 RunStarted。
                    self.run_epoch += 1;
                    self.active_run = Some(run.clone());
                }
            }
        }

        // 4) turn epoch
        if let Some(turn) = &event.turn_id {
            match &self.active_turn {
                Some(cur) if cur == turn => {}
                _ if matches!(event.kind, EventKind::PromptSubmitted) => {
                    self.turn_epoch += 1;
                    self.active_turn = Some(turn.clone());
                    self.active_tools.clear();
                    self.pending_permissions.clear();
                    self.permission_candidates.clear();
                    self.terminal_barrier = false;
                    self.status = UserStatus::Working;
                    self.reason = "本轮已提交，等待工作证据".into();
                    self.mark_seen(event);
                    return ApplyResult::Applied;
                }
                Some(_) => return ApplyResult::UntrustedTurn,
                None => return ApplyResult::UntrustedTurn,
            }
        } else if !matches!(
            event.kind,
            EventKind::SessionStarted | EventKind::SessionEnded | EventKind::Heartbeat
        ) && self.active_turn.is_none()
        {
            // 回合内事件但没有 turn 标识
            return ApplyResult::MissingTurn;
        }

        // 5) 终止屏障：Failed 之后只允许新回合开始
        if self.terminal_barrier {
            return ApplyResult::TerminalBarrier;
        }

        // 6) 按事件类型推进
        let result = match &event.kind {
            EventKind::SessionStarted | EventKind::RunStarted | EventKind::RunResumed => {
                self.status = UserStatus::Working;
                self.reason = "会话/运行开始".into();
                ApplyResult::Applied
            }
            EventKind::PromptSubmitted => {
                self.turn_epoch += 1;
                self.active_turn = event.turn_id.clone();
                self.status = UserStatus::Working;
                self.reason = "本轮已提交".into();
                ApplyResult::Applied
            }
            EventKind::ModelStarted | EventKind::ModelFinished | EventKind::AssistantText => {
                if self.status != UserStatus::WaitingUser {
                    self.status = UserStatus::Working;
                    self.reason = "模型活动".into();
                }
                ApplyResult::Applied
            }
            EventKind::ToolStarted { tool_call_id } => {
                self.active_tools.insert(tool_call_id.clone());
                if self.status != UserStatus::WaitingUser {
                    self.status = UserStatus::Working;
                    self.reason = "工具执行中".into();
                }
                ApplyResult::Applied
            }
            EventKind::ToolFinished {
                tool_call_id,
                outcome,
            } => {
                self.active_tools.remove(tool_call_id);
                // 工具局部失败 ≠ 红灯
                if *outcome == Outcome::Failure {
                    self.reason = "工具局部失败（不代表回合失败）".into();
                }
                ApplyResult::Applied
            }
            EventKind::PermissionRequested { request_id } => {
                // 仅记录候选，不染色
                self.permission_candidates.insert(request_id.clone());
                self.reason = "检测到权限请求候选，等待确认".into();
                ApplyResult::Applied
            }
            EventKind::PermissionConfirmed { request_id } => {
                if !self.permission_candidates.contains(request_id) {
                    return ApplyResult::Ignored;
                }
                self.pending_permissions.insert(request_id.clone());
                self.status = UserStatus::WaitingUser;
                self.reason = "已确认等待人工处理".into();
                ApplyResult::Applied
            }
            EventKind::PermissionResolved { request_id } => {
                self.pending_permissions.remove(request_id);
                self.permission_candidates.remove(request_id);
                if self.pending_permissions.is_empty() && self.status == UserStatus::WaitingUser {
                    // 解除后不猜测结果，交还未知，等后续证据
                    self.status = UserStatus::Unknown;
                    self.reason = "权限已解除，等待后续证据".into();
                }
                ApplyResult::Applied
            }
            EventKind::TurnFinished => {
                if event.source != EventSource::Transcript {
                    return ApplyResult::WeakEvidence;
                }
                self.status = UserStatus::Idle;
                self.reason = "回合已明确结束".into();
                self.active_tools.clear();
                ApplyResult::Applied
            }
            EventKind::TurnFailed { reason } => {
                self.status = UserStatus::Failed;
                self.reason = format!("回合终止失败：{reason}");
                self.terminal_barrier = true;
                ApplyResult::Applied
            }
            EventKind::Interrupted => {
                self.status = UserStatus::Unknown;
                self.reason = "回合被中断（不视为失败）".into();
                ApplyResult::Applied
            }
            EventKind::SessionEnded => {
                if event.source == EventSource::Process {
                    return ApplyResult::WeakEvidence;
                }
                self.status = UserStatus::Ended;
                self.reason = "会话已结束".into();
                ApplyResult::Applied
            }
            EventKind::SubagentStarted { agent_id } => {
                self.reason = format!("子 Agent 启动：{agent_id}");
                ApplyResult::Applied
            }
            EventKind::SubagentFinished { agent_id } => {
                self.reason = format!("子 Agent 结束：{agent_id}");
                ApplyResult::Applied
            }
            EventKind::StopObserved => {
                // 只是尝试结束的证据，不足以判 Idle
                self.status = UserStatus::Unknown;
                self.reason = "观察到 Stop，但未确认最终结束".into();
                ApplyResult::Applied
            }
            EventKind::Heartbeat => ApplyResult::Applied,
            EventKind::EvidenceExpired => {
                self.status = UserStatus::Unknown;
                self.reason = "证据过期".into();
                ApplyResult::Applied
            }
        };

        self.mark_seen(event);
        result
    }

    fn mark_seen(&mut self, event: &AgentEvent) {
        self.seen
            .insert((event.source, event.observation_id.clone()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(session: &str) -> SessionIdentity {
        SessionIdentity {
            provider: Provider::Claude,
            device_id: "dev".into(),
            config_root: "cfg".into(),
            session_id: session.into(),
        }
    }

    fn ev(kind: EventKind, source: EventSource, obs: &str) -> AgentEvent {
        AgentEvent::new(id("s1"), kind, source)
            .with_run("r1")
            .with_turn("t1")
            .with_observation(obs)
    }

    fn reducer() -> SessionReducer {
        let mut r = SessionReducer::new(id("s1"));
        r.apply(&ev(EventKind::PromptSubmitted, EventSource::Hook, "obs-0"));
        r
    }

    #[test]
    fn other_session_is_rejected() {
        let mut r = reducer();
        let mut e = ev(
            EventKind::ToolStarted {
                tool_call_id: "t".into(),
            },
            EventSource::Hook,
            "o1",
        );
        e.identity = id("s2");
        assert_eq!(r.apply(&e), ApplyResult::OtherSession);
    }

    #[test]
    fn duplicate_observation_ignored() {
        let mut r = reducer();
        let e = ev(
            EventKind::ToolStarted {
                tool_call_id: "a".into(),
            },
            EventSource::Hook,
            "o1",
        );
        assert_eq!(r.apply(&e), ApplyResult::Applied);
        assert_eq!(r.apply(&e), ApplyResult::Duplicate);
    }

    #[test]
    fn empty_observation_is_duplicate() {
        let mut r = reducer();
        let e = ev(EventKind::Heartbeat, EventSource::Hook, "");
        assert_eq!(r.apply(&e), ApplyResult::Duplicate);
    }

    #[test]
    fn old_run_event_rejected() {
        let mut r = reducer();
        let mut e = ev(
            EventKind::ToolStarted {
                tool_call_id: "x".into(),
            },
            EventSource::Hook,
            "o9",
        );
        e.run_id = Some("r0".into()); // 旧 run
        assert_eq!(r.apply(&e), ApplyResult::NewRunWithoutStart);
    }

    #[test]
    fn new_run_requires_run_started() {
        let mut r = reducer();
        let mut e = ev(
            EventKind::ToolStarted {
                tool_call_id: "x".into(),
            },
            EventSource::Hook,
            "o9",
        );
        e.run_id = Some("r2".into());
        assert_eq!(r.apply(&e), ApplyResult::NewRunWithoutStart);
        let start = AgentEvent::new(id("s1"), EventKind::RunStarted, EventSource::Hook)
            .with_run("r2")
            .with_observation("o10");
        assert_eq!(r.apply(&start), ApplyResult::Applied);
        assert_eq!(r.status(), UserStatus::Working);
    }

    #[test]
    fn tool_failure_does_not_turn_red() {
        let mut r = reducer();
        r.apply(&ev(
            EventKind::ToolFinished {
                tool_call_id: "a".into(),
                outcome: Outcome::Failure,
            },
            EventSource::Hook,
            "o2",
        ));
        assert_ne!(r.status(), UserStatus::Failed);
    }

    #[test]
    fn turn_failed_sets_red_and_blocks_late_success() {
        let mut r = reducer();
        r.apply(&ev(
            EventKind::TurnFailed {
                reason: "API error".into(),
            },
            EventSource::Hook,
            "o3",
        ));
        assert_eq!(r.status(), UserStatus::Failed);
        let late = ev(
            EventKind::ToolFinished {
                tool_call_id: "a".into(),
                outcome: Outcome::Success,
            },
            EventSource::Hook,
            "o4",
        );
        assert_eq!(r.apply(&late), ApplyResult::TerminalBarrier);
        assert_eq!(r.status(), UserStatus::Failed);
    }

    #[test]
    fn new_turn_clears_failure_barrier() {
        let mut r = reducer();
        r.apply(&ev(
            EventKind::TurnFailed {
                reason: "boom".into(),
            },
            EventSource::Hook,
            "o5",
        ));
        let mut next = ev(EventKind::PromptSubmitted, EventSource::Hook, "o6");
        next.turn_id = Some("t2".into());
        assert_eq!(r.apply(&next), ApplyResult::Applied);
        assert_eq!(r.status(), UserStatus::Working);
    }

    #[test]
    fn stop_observed_is_not_idle() {
        let mut r = reducer();
        r.apply(&ev(EventKind::StopObserved, EventSource::Hook, "o7"));
        assert_eq!(r.status(), UserStatus::Unknown);
    }

    #[test]
    fn turn_finished_requires_transcript() {
        let mut r = reducer();
        assert_eq!(
            r.apply(&ev(EventKind::TurnFinished, EventSource::Hook, "o8")),
            ApplyResult::WeakEvidence
        );
        let mut e = ev(EventKind::TurnFinished, EventSource::Transcript, "o8b");
        e.turn_id = Some("t1".into());
        assert_eq!(r.apply(&e), ApplyResult::Applied);
        assert_eq!(r.status(), UserStatus::Idle);
    }

    #[test]
    fn permission_flow_needs_confirmation() {
        let mut r = reducer();
        r.apply(&ev(
            EventKind::PermissionRequested {
                request_id: "p1".into(),
            },
            EventSource::Hook,
            "o11",
        ));
        assert_ne!(r.status(), UserStatus::WaitingUser);
        r.apply(&ev(
            EventKind::PermissionConfirmed {
                request_id: "p1".into(),
            },
            EventSource::Hook,
            "o12",
        ));
        assert_eq!(r.status(), UserStatus::WaitingUser);
        r.apply(&ev(
            EventKind::PermissionResolved {
                request_id: "p1".into(),
            },
            EventSource::Hook,
            "o13",
        ));
        assert_eq!(r.status(), UserStatus::Unknown);
    }

    #[test]
    fn session_end_from_process_is_weak() {
        let mut r = reducer();
        let mut e = AgentEvent::new(id("s1"), EventKind::SessionEnded, EventSource::Process)
            .with_observation("o14");
        e.run_id = None;
        e.turn_id = None;
        assert_eq!(r.apply(&e), ApplyResult::WeakEvidence);
    }

    #[test]
    fn missing_turn_rejected_inside_turn_events() {
        let mut r = SessionReducer::new(id("s1"));
        let mut e = ev(
            EventKind::ToolStarted {
                tool_call_id: "a".into(),
            },
            EventSource::Hook,
            "o15",
        );
        e.turn_id = None;
        assert_eq!(r.apply(&e), ApplyResult::MissingTurn);
    }
}
