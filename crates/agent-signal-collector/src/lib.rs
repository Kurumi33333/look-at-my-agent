//! Collector：把各 Provider 的原始输入收敛成「每会话一个 Reducer」。
//!
//! 职责边界（不要越界）：
//!   · 只做接收、校验、路由、快照；不做状态推断（那是 core 的职责）
//!   · 同一 session 的事件必须落到同一个 reducer
//!   · 拒收无法绑定身份的输入（宁缺勿错）
//!
//! 数据来源在 P1 阶段：本地 Named Pipe（Hook forwarder 写入）。

use agent_signal_core::{
    AgentEvent, ApplyResult, SessionIdentity, SessionReducer, StateSnapshot, UserStatus,
};
use std::collections::HashMap;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum IngestError {
    #[error("事件协议版本不支持：{0}")]
    UnsupportedSchema(u16),
    #[error("事件缺少身份字段（session_id 为空）")]
    MissingIdentity,
    #[error("事件缺少去重指纹")]
    MissingObservationId,
    #[error("payload 超过上限（{size} > {limit} 字节）")]
    TooLarge { size: usize, limit: usize },
}

pub const MAX_EVENT_BYTES: usize = 256 * 1024;

/// 会话索引键：与 core 的身份主键一致（不含 PID）
fn key_of(id: &SessionIdentity) -> String {
    format!(
        "{:?}\u{1f}{}\u{1f}{}\u{1f}{}",
        id.provider, id.device_id, id.config_root, id.session_id
    )
}

#[derive(Default)]
pub struct Collector {
    reducers: HashMap<String, SessionReducer>,
    revision: u64,
}

impl Collector {
    pub fn new() -> Self {
        Self::default()
    }

    /// 入口：所有来源（Hook / Transcript / Process）都必须经过这里。
    pub fn ingest(&mut self, event: &AgentEvent) -> Result<ApplyResult, IngestError> {
        if event.schema_version != agent_signal_core::SCHEMA_VERSION {
            return Err(IngestError::UnsupportedSchema(event.schema_version));
        }
        if event.identity.session_id.trim().is_empty() {
            return Err(IngestError::MissingIdentity);
        }
        if event.observation_id.trim().is_empty() {
            return Err(IngestError::MissingObservationId);
        }

        let key = key_of(&event.identity);
        let reducer = self
            .reducers
            .entry(key)
            .or_insert_with(|| SessionReducer::new(event.identity.clone()));
        let result = reducer.apply(event);
        if result == ApplyResult::Applied {
            self.revision += 1;
        }
        Ok(result)
    }

    pub fn snapshot_revision(&self) -> u64 {
        self.revision
    }

    pub fn sessions(&self) -> Vec<StateSnapshot> {
        let mut v: Vec<_> = self.reducers.values().map(|r| r.snapshot()).collect();
        v.sort_by(|a, b| a.identity.session_id.cmp(&b.identity.session_id));
        v
    }

    /// 只为 UI 提供“有多少盏灯、各自什么颜色”的最小投影
    pub fn lights(&self) -> Vec<(String, UserStatus)> {
        self.sessions()
            .into_iter()
            .map(|s| (s.identity.session_id, s.status))
            .collect()
    }

    pub fn len(&self) -> usize {
        self.reducers.len()
    }

    pub fn is_empty(&self) -> bool {
        self.reducers.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent_signal_core::{EventKind, EventSource, Provider};

    fn identity(session: &str) -> SessionIdentity {
        SessionIdentity {
            provider: Provider::Claude,
            device_id: "dev-1".into(),
            config_root: "cfg".into(),
            session_id: session.into(),
        }
    }

    fn event(session: &str, kind: EventKind, obs: &str) -> AgentEvent {
        AgentEvent::new(identity(session), kind, EventSource::Hook)
            .with_run("run-1")
            .with_turn("turn-1")
            .with_observation(obs)
    }

    #[test]
    fn two_sessions_are_isolated() {
        let mut c = Collector::new();
        c.ingest(&event("a", EventKind::PromptSubmitted, "1"))
            .unwrap();
        c.ingest(&event("b", EventKind::PromptSubmitted, "2"))
            .unwrap();
        c.ingest(&event(
            "a",
            EventKind::TurnFailed { reason: "x".into() },
            "3",
        ))
        .unwrap();
        let lights = c.lights();
        assert_eq!(lights.len(), 2);
        let a = lights.iter().find(|(id, _)| id == "a").unwrap();
        let b = lights.iter().find(|(id, _)| id == "b").unwrap();
        assert_eq!(a.1, UserStatus::Failed);
        assert_eq!(b.1, UserStatus::Working);
    }

    #[test]
    fn rejects_missing_identity() {
        let mut c = Collector::new();
        let mut e = event("", EventKind::Heartbeat, "1");
        e.identity.session_id.clear();
        assert_eq!(c.ingest(&e), Err(IngestError::MissingIdentity));
    }

    #[test]
    fn rejects_empty_observation() {
        let mut c = Collector::new();
        let e = event("a", EventKind::Heartbeat, "");
        assert_eq!(c.ingest(&e), Err(IngestError::MissingObservationId));
    }

    #[test]
    fn rejects_unknown_schema() {
        let mut c = Collector::new();
        let mut e = event("a", EventKind::Heartbeat, "1");
        e.schema_version = 99;
        assert_eq!(c.ingest(&e), Err(IngestError::UnsupportedSchema(99)));
    }

    #[test]
    fn revision_only_advances_on_applied() {
        let mut c = Collector::new();
        c.ingest(&event("a", EventKind::PromptSubmitted, "1"))
            .unwrap();
        let r1 = c.snapshot_revision();
        c.ingest(&event("a", EventKind::PromptSubmitted, "1"))
            .unwrap(); // duplicate
        assert_eq!(c.snapshot_revision(), r1);
    }
}
