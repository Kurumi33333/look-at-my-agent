# AgentSignal · Windows 任务栏会话灯

同时开着几个 Claude Code 或 Codex CLI 会话时，最值得切过去看的，往往不是正在工作的那个，而是**等你确认的那个**。AgentSignal 把会话状态放到 Windows 任务栏旁：看一眼灯，悬停查看判定依据，再决定是否回到终端。

![Windows 任务栏状态灯原型实测](docs/assets/p0-taskbar.png)

*Windows 任务栏原型实测。窗口贴附、DPI 和布局条件见[实测记录](docs/windows-spike.md)。*

## 状态从哪里来

- **采集：** [Claude](crates/provider-claude) 与 [Codex](crates/provider-codex) 适配器将各自的事件映射为统一协议。本地 Hook 转发器通过 Windows 命名管道传递事件，不代替你执行命令或批准操作。
- **判断：** [状态归并器](crates/agent-signal-core)按会话归并证据，区分工作、等待人工、失败、空闲和未知。没有足够证据时保留「未知」，不把沉默当作任务成功。
- **显示：** [Win32 任务栏程序](apps/taskbar-spike)承载状态灯和悬停卡；[React 界面](ui)可以单独在浏览器预览。原型、自检程序和前端是三个入口，不是一个一键安装包。

## 在 Windows 上试用

安装 Rust 的 Windows MSVC 工具链及 C++ Build Tools。在仓库根目录运行：

```powershell
cargo run -p taskbar-spike --release   # 启动任务栏原型
```

运行会话灯本身不会启动 Claude Code 或 Codex 任务。要接真实会话，按[Hook 接入说明](docs/hooks-setup.md)配置；只想看核心行为，可运行：

```powershell
cargo test --workspace
cargo run -p agent-signal              # 无 GUI 自检
```

前端预览：在 `ui/` 下运行 `npm install`、`npm run dev`。对实现感兴趣可继续读[状态机不变量](docs/state-invariants.md)、[架构](docs/architecture.md)和[本地数据边界](docs/security.md)。
