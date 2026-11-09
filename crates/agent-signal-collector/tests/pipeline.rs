//! 端到端：fixture JSON → provider 映射 → Collector → Reducer 状态。
//! 这是 P1/P2 的回归护栏：真实 Hook 样本进来后先跑这组测试。

use agent_signal_collector::Collector;
use agent_signal_core::UserStatus;

fn fixture(path: &str) -> serde_json::Value {
    let root = env!("CARGO_MANIFEST_DIR");
    let p = format!("{root}/../../fixtures/{path}");
    let text = std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("read {p}: {e}"));
    serde_json::from_str(&text).unwrap()
}

#[test]
fn claude_prompt_then_tool_then_failure() {
    let mut c = Collector::new();

    let raw = fixture("claude/user_prompt_submit.json");
    let ev = provider_claude::map_hook(&raw, "dev", "cfg", 1).expect("map prompt");
    c.ingest(&ev).unwrap();
    assert_eq!(c.sessions()[0].status, UserStatus::Working);

    let raw = fixture("claude/pre_tool_use.json");
    let ev = provider_claude::map_hook(&raw, "dev", "cfg", 2).expect("map tool");
    c.ingest(&ev).unwrap();
    assert_eq!(c.sessions()[0].status, UserStatus::Working);

    let raw = fixture("claude/stop_failure.json");
    let ev = provider_claude::map_hook(&raw, "dev", "cfg", 3).expect("map failure");
    c.ingest(&ev).unwrap();
    assert_eq!(c.sessions()[0].status, UserStatus::Failed);
}

#[test]
fn codex_session_end_is_weak_evidence() {
    let mut c = Collector::new();
    let raw = fixture("codex/pre_tool_use.json");
    let ev = provider_codex::map_hook(&raw, "dev", "cfg", 1).expect("map codex tool");
    c.ingest(&ev).unwrap();

    let raw = fixture("codex/session_end.json");
    let ev = provider_codex::map_hook(&raw, "dev", "cfg", 2).expect("map codex end");
    let result = c.ingest(&ev).unwrap();
    assert_eq!(result, agent_signal_core::ApplyResult::Applied);
    assert_eq!(c.sessions()[0].status, UserStatus::Ended);
}

#[test]
fn permission_request_is_only_a_candidate() {
    let mut c = Collector::new();
    let raw = fixture("claude/user_prompt_submit.json");
    c.ingest(&provider_claude::map_hook(&raw, "dev", "cfg", 1).unwrap())
        .unwrap();

    let raw = fixture("claude/permission_request.json");
    c.ingest(&provider_claude::map_hook(&raw, "dev", "cfg", 2).unwrap())
        .unwrap();
    // 未确认前不能染黄
    assert_ne!(c.sessions()[0].status, UserStatus::WaitingUser);
}

#[test]
fn unknown_event_kind_is_ignored_not_guessed() {
    let raw = serde_json::json!({
        "hook_event_name": "SomethingNewInFutureVersion",
        "session_id": "x"
    });
    assert!(provider_claude::map_hook(&raw, "dev", "cfg", 1).is_none());
}
