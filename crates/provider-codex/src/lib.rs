//! Codex CLI Hook → AgentEvent 映射。
//!
//! Codex 的异步 command hook 最多 8 并发且可能乱序，因此这里只做「原始观察 → 规范事件」，
//! 顺序/因果一律交给 core 的 reducer 处理。

use agent_signal_core::*;
use serde_json::Value;

pub const PROVIDER: Provider = Provider::Codex;

fn s(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(|x| x.as_str()).map(|x| x.to_string())
}

pub fn map_hook(
    raw: &Value,
    device_id: &str,
    config_root: &str,
    now_ms: i64,
) -> Option<AgentEvent> {
    let event_name = s(raw, "type").or_else(|| s(raw, "hook_event_name"))?;
    let session_id = s(raw, "session_id")?;
    let identity = SessionIdentity {
        provider: PROVIDER,
        device_id: device_id.to_string(),
        config_root: config_root.to_string(),
        session_id,
    };

    let kind = match event_name.as_str() {
        "session_start" | "SessionStart" => EventKind::SessionStarted,
        "session_end" | "SessionEnd" => EventKind::SessionEnded,
        "user_prompt_submit" | "UserPromptSubmit" => EventKind::PromptSubmitted,
        "pre_tool_use" | "PreToolUse" => EventKind::ToolStarted {
            tool_call_id: s(raw, "tool_call_id").unwrap_or_default(),
        },
        "post_tool_use" | "PostToolUse" => EventKind::ToolFinished {
            tool_call_id: s(raw, "tool_call_id").unwrap_or_default(),
            outcome: Outcome::Success,
        },
        "permission_request" | "PermissionRequest" => EventKind::PermissionRequested {
            request_id: s(raw, "request_id").unwrap_or_default(),
        },
        "stop" | "Stop" => EventKind::StopObserved,
        "interrupt" | "Interrupt" => EventKind::Interrupted,
        "subagent_start" | "SubagentStart" => EventKind::SubagentStarted {
            agent_id: s(raw, "agent_id").unwrap_or_default(),
        },
        "subagent_stop" | "SubagentStop" => EventKind::SubagentFinished {
            agent_id: s(raw, "agent_id").unwrap_or_default(),
        },
        "pre_model_request" | "PreModelRequest" => EventKind::ModelStarted,
        "post_model_request" | "PostModelRequest" => EventKind::ModelFinished,
        _ => return None,
    };

    let mut ev = AgentEvent::new(identity, kind, EventSource::Hook);
    ev.turn_id = s(raw, "turn_id");
    ev.agent_id = s(raw, "agent_id");
    ev.parent_agent_id = s(raw, "parent_agent_id");
    ev.permission_request_id = s(raw, "request_id");
    ev.occurred_at_ms = raw.get("ts").and_then(|x| x.as_i64());
    ev.received_at_ms = now_ms;
    ev.observation_id = format!("codex:{event_name}:{now_ms}");
    Some(ev)
}
