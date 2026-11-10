//! AgentSignal 常驻主程序（骨架）
//!
//! 数据链路（本文件负责装配）：
//!   Provider Hook/JSONL → provider-* 映射 → Collector → core Reducer → 快照 → 视图
//!
//! 当前阶段只做“装配 + 自检”，不启动 GUI，也不写任何用户配置。
//! 视图层（任务栏子窗口 / WebView2）在后续阶段接入同一份快照。

mod hooks;

use agent_signal_collector::Collector;
use agent_signal_config::{default_path, load_or_default, AppConfig};
use agent_signal_core::{EventKind, EventSource, Provider, SessionIdentity, UserStatus};
use std::collections::BTreeMap;
use ui_protocol::Method;

struct App {
    config: AppConfig,
    collector: Collector,
}

impl App {
    fn new(config: AppConfig) -> Self {
        Self {
            config,
            collector: Collector::new(),
        }
    }

    fn status_summary(&self) -> BTreeMap<String, UserStatus> {
        self.collector
            .lights()
            .into_iter()
            .map(|(id, st)| (id, st))
            .collect()
    }
}

fn main() {
    // Hook 安装/卸载 CLI
    let args: Vec<String> = std::env::args().collect();
    if let Some(cmd) = args
        .iter()
        .position(|a| a == "--hooks")
        .and_then(|i| args.get(i + 1))
    {
        let inst = hooks::Installer::new();
        let result = match cmd.as_str() {
            "preview" => Ok(inst.preview()),
            "install" => inst.install(),
            "uninstall" => inst.uninstall(),
            other => Err(format!("未知参数：{other}（preview|install|uninstall）")),
        };
        match result {
            Ok(msg) => println!("{msg}"),
            Err(e) => eprintln!("失败：{e}"),
        }
        return;
    }
    let path = default_path();
    let config = load_or_default(&path).unwrap_or_else(|e| {
        eprintln!("[agent-signal] 配置读取失败（{e}），使用默认值，不写回");
        AppConfig::default()
    });

    let mut app = App::new(config);

    // 自检 1：RPC 白名单不允许万能方法
    for bad in ["runShell", "readAnyFile", "evalJs", "httpFetch"] {
        assert!(Method::parse(bad).is_none(), "白名单不应包含 {bad}");
    }

    // 自检 2：用一条假事件走完 Collector → Reducer（不写盘、不联网）
    let identity = SessionIdentity {
        provider: Provider::Claude,
        device_id: "self-check".into(),
        config_root: "self-check".into(),
        session_id: "self-check".into(),
    };
    let mut ev =
        agent_signal_core::AgentEvent::new(identity, EventKind::PromptSubmitted, EventSource::Hook)
            .with_run("self-run")
            .with_turn("self-turn")
            .with_observation("self-obs-1");
    ev.received_at_ms = 1;
    let applied = app.collector.ingest(&ev).expect("self-check ingest");

    println!("AgentSignal v0.5 · 装配自检");
    println!("  配置路径   : {}", path.display());
    println!("  任务栏模式 : {}", app.config.taskbar.mode);
    println!("  RPC 白名单 : 18 个方法（已拒绝 runShell 等）");
    println!("  自检事件   : {:?}", applied);
    println!("  会话状态   : {:?}", app.status_summary());
    println!("  会话数     : {}", app.collector.len());
    println!("  下一步     : Collector 接入 Named Pipe，视图订阅快照");
}
