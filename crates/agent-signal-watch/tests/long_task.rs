use agent_signal_watch::{classify_rollout, CodexLifecycle};
use std::io::Write;

#[test]
fn old_working_rollout_is_not_hidden_by_mtime() {
    let dir = std::env::temp_dir().join(format!("as-long-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("old.jsonl");
    std::fs::write(
        &p,
        "{\"type\":\"event_msg\",\"payload\":{\"type\":\"task_started\",\"turn_id\":\"t\"}}\n",
    )
    .unwrap();
    // 把 mtime 设为 1 小时前：生命周期判断不应依赖写入时间
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
    let f = std::fs::OpenOptions::new().write(true).open(&p).unwrap();
    f.set_times(std::fs::FileTimes::new().set_modified(old))
        .unwrap();
    drop(f);
    assert_eq!(classify_rollout(&p), CodexLifecycle::Working);

    // 追加 task_complete 后必须立刻失效为 Completed
    std::fs::OpenOptions::new()
        .append(true)
        .open(&p)
        .unwrap()
        .write_all(b"{\"type\":\"event_msg\",\"payload\":{\"type\":\"task_complete\"}}\n")
        .unwrap();
    assert_eq!(classify_rollout(&p), CodexLifecycle::Completed);
    let _ = std::fs::remove_dir_all(&dir);
}
