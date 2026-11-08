//! Claude Code Hook / Transcript → AgentEvent 映射。
//!
//! 注意：Hook 字段随版本变化，这里只做保守映射；未识别字段一律保留 error 信息、
//! 交给上层退化 UNKNOWN，不允许猜测状态。

use agent_signal_core::*;
use serde_json::Value;

pub const PROVIDER: Provider = Provider::Claude;

fn s(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(|x| x.as_str()).map(|x| x.to_string())
}

/// 从 Hook 的原始 JSON 生成规范事件；无法识别时返回 None（上层记错误，不改状态）。
pub fn map_hook(
    raw: &Value,
    device_id: &str,
    config_root: &str,
    now_ms: i64,
) -> Option<AgentEvent> {
    let event_name = s(raw, "hook_event_name").or_else(|| s(raw, "event"))?;
    let session_id = s(raw, "session_id")?;
    let identity = SessionIdentity {
        provider: PROVIDER,
        device_id: device_id.to_string(),
        config_root: config_root.to_string(),
        session_id,
    };

    let kind = match event_name.as_str() {
        "SessionStart" => EventKind::SessionStarted,
        "SessionEnd" => EventKind::SessionEnded,
        "UserPromptSubmit" => EventKind::PromptSubmitted,
        "PreToolUse" => EventKind::ToolStarted {
            tool_call_id: s(raw, "tool_use_id").unwrap_or_default(),
        },
        "PostToolUse" => EventKind::ToolFinished {
            tool_call_id: s(raw, "tool_use_id").unwrap_or_default(),
            outcome: Outcome::Success,
        },
        "PostToolUseFailure" => EventKind::ToolFinished {
            tool_call_id: s(raw, "tool_use_id").unwrap_or_default(),
            outcome: Outcome::Failure,
        },
        "PermissionRequest" => EventKind::PermissionRequested {
            request_id: s(raw, "request_id").unwrap_or_default(),
        },
        "Stop" => EventKind::StopObserved,
        "StopFailure" => EventKind::TurnFailed {
            reason: s(raw, "failure_type").unwrap_or_else(|| "StopFailure".into()),
        },
        "SubagentStart" => EventKind::SubagentStarted {
            agent_id: s(raw, "agent_id").unwrap_or_default(),
        },
        "SubagentStop" => EventKind::SubagentFinished {
            agent_id: s(raw, "agent_id").unwrap_or_default(),
        },
        _ => return None,
    };

    let mut ev = AgentEvent::new(identity, kind, EventSource::Hook);
    ev.turn_id = s(raw, "prompt_id").or_else(|| s(raw, "turn_id"));
    ev.agent_id = s(raw, "agent_id");
    ev.parent_agent_id = s(raw, "parent_agent_id");
    ev.permission_request_id = s(raw, "request_id");
    ev.source_event_id = s(raw, "event_id");
    ev.occurred_at_ms = raw.get("ts").and_then(|x| x.as_i64());
    ev.received_at_ms = now_ms;
    // Hook 没有稳定 ID 时，用 (event, session, tool/request, 时间) 生成指纹
    ev.observation_id = ev
        .source_event_id
        .clone()
        .unwrap_or_else(|| format!("hook:{event_name}:{now_ms}"));
    Some(ev)
}
