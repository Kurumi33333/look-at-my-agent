//! agent-signal-hook：短命转发器（骨架）
//!
//! 契约（手册 §9.2）：
//!   · stdin 读一次 JSON，限制 256 KiB，超限丢弃并快速退出
//!   · 本机 IPC 转发后立刻退出；退出码恒为 0，stdout 为空
//!   · 绝不返回拒绝/批准，也绝不修改模型上下文
//!
//! 当前实现：读取 + 校验 + 统计字段，不做真实转发（P1 接入 Named Pipe）。

use std::io::{Read, Write};

const MAX_BYTES: usize = 256 * 1024;

fn main() {
    let mut buf = Vec::new();
    let limit = (MAX_BYTES + 1) as u64;
    if std::io::stdin()
        .lock()
        .take(limit)
        .read_to_end(&mut buf)
        .is_err()
    {
        // 读失败也必须静默成功，不能影响 Agent
        return;
    }
    if buf.len() > MAX_BYTES {
        // 超限：丢弃，静默退出
        return;
    }
    let text = String::from_utf8_lossy(&buf);
    match serde_json::from_str::<serde_json::Value>(text.trim()) {
        Ok(v) => {
            // TODO(P1): 写入本机 Named Pipe → Collector
            let event = v
                .get("hook_event_name")
                .or_else(|| v.get("type"))
                .and_then(|x| x.as_str())
                .unwrap_or("unknown");
            // 诊断信息只写 stderr，绝不写 stdout（stdout 会被注入上下文）
            let _ = writeln!(std::io::stderr(), "[agent-signal-hook] received {event}");
        }
        Err(_) => {
            let _ = writeln!(
                std::io::stderr(),
                "[agent-signal-hook] invalid json payload"
            );
        }
    }
    // 退出码 0
}
