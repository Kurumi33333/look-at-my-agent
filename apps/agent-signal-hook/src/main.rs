//! agent-signal-hook：Claude Code / Codex Hook 的短命转发器。
//!
//! 契约（手册 §9.2）：
//!   · stdin 读一次 JSON，上限 256 KiB
//!   · 转发到本机 Named Pipe `\\.\pipe\AgentSignal`
//!   · 退出码恒为 0，stdout 为空，绝不干预 Agent
//!   · 管道不可用时静默失败（200ms 超时）

use std::io::{Read, Write};
use std::time::Duration;

const MAX_BYTES: usize = 256 * 1024;
const PIPE: &str = r"\\.\pipe\AgentSignal";

fn main() {
    let mut buf = Vec::new();
    if std::io::stdin()
        .lock()
        .take((MAX_BYTES + 1) as u64)
        .read_to_end(&mut buf)
        .is_err()
    {
        return;
    }
    if buf.len() > MAX_BYTES || buf.is_empty() {
        return;
    }

    // 仅转发合法 JSON，避免把垃圾写进管道
    let text = String::from_utf8_lossy(&buf);
    if serde_json::from_str::<serde_json::Value>(text.trim()).is_err() {
        return;
    }

    // 200ms 内连不上就放弃，不能让 Hook 拖慢 Agent
    let start = std::time::Instant::now();
    loop {
        match std::fs::OpenOptions::new().write(true).open(PIPE) {
            Ok(mut pipe) => {
                let _ = pipe.write_all(text.trim().as_bytes());
                let _ = pipe.write_all(b"\n");
                let _ = pipe.flush();
                return;
            }
            Err(_) => {
                if start.elapsed() > Duration::from_millis(200) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }
}
