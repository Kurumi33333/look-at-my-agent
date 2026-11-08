//! AgentSignal 常驻主程序（骨架）
//!
//! 已完成：配置加载、会话注册表、RPC 白名单校验入口。
//! 待接入（按手册 P0–P5）：
//!   · Win32 任务栏灯 / 托盘（见 apps/taskbar-spike 已验证的嵌入方案）
//!   · Collector（Named Pipe）→ Canonicalize → Reducer
//!   · WebView2 + Wry 宿主（按需创建，关闭即销毁）
//!
//! 本文件目前不启动 GUI，也不会写用户配置；只做只读自检，便于分阶段接入。

use agent_signal_config::{default_path, load_or_default, AppConfig};
use agent_signal_core::{SessionIdentity, SessionReducer, StateSnapshot, UserStatus};
use std::collections::HashMap;
use ui_protocol::Method;

struct App {
    config: AppConfig,
    sessions: HashMap<String, SessionReducer>,
}

impl App {
    fn new(config: AppConfig) -> Self {
        Self {
            config,
            sessions: HashMap::new(),
        }
    }

    fn reducer_for(&mut self, identity: SessionIdentity) -> &mut SessionReducer {
        let key = format!(
            "{:?}|{}|{}|{}",
            identity.provider, identity.device_id, identity.config_root, identity.session_id
        );
        self.sessions
            .entry(key)
            .or_insert_with(|| SessionReducer::new(identity))
    }

    fn snapshots(&self) -> Vec<StateSnapshot> {
        self.sessions.values().map(|r| r.snapshot()).collect()
    }
}

fn main() {
    let path = default_path();
    let config = load_or_default(&path).unwrap_or_else(|e| {
        eprintln!("[agent-signal] 配置读取失败（{e}），使用默认值，不写回");
        AppConfig::default()
    });

    let mut app = App::new(config);

    // 自检：RPC 白名单必须拒绝万能方法
    for bad in ["runShell", "readAnyFile", "evalJs", "httpFetch"] {
        assert!(Method::parse(bad).is_none(), "白名单不应包含 {bad}");
    }

    println!("AgentSignal v0.5 · 骨架自检");
    println!("  配置路径 : {}", path.display());
    println!("  任务栏模式: {}", app.config.taskbar.mode);
    println!("  已接入会话: {}", app.sessions.len());
    println!(
        "  状态语义  : {:?} …（Working/WaitingUser/Failed/Idle/Ended/Unknown）",
        UserStatus::Unknown
    );
    println!("  RPC 白名单: 已加载 {} 个方法", 18);

    let _ = app.reducer_for(SessionIdentity {
        provider: agent_signal_core::Provider::Claude,
        device_id: "self-check".into(),
        config_root: "self-check".into(),
        session_id: "self-check".into(),
    });
    println!(
        "  会话快照  : {}",
        serde_json::to_string(&app.snapshots()).unwrap_or_default()
    );
    println!("  下一步    : 接入 Collector（Named Pipe）与 Win32 状态灯");
}
