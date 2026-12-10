# AgentSignal

Windows 任务栏会话观测原型，通过本地事件显示 Claude Code 与 Codex CLI 的工作、等待人工、失败、空闲和未知状态。

![AgentSignal 任务栏状态灯与证据卡](docs/assets/p0-taskbar.png)

*Win32 原型实测。系统版本、DPI 与任务栏布局见[实测记录](docs/windows-spike.md)。*

## 快速开始

在 Windows 安装 Rust MSVC 工具链及 Visual Studio C++ Build Tools（含 Windows SDK）。仓库根目录提供三个独立入口：

| 入口 | 命令 | 用途 |
| --- | --- | --- |
| 任务栏原型 | `cargo run --locked -p taskbar-spike --release` | 打开 Win32 状态灯，悬停查看判定依据 |
| CLI 自检 | `cargo run --locked -p agent-signal` | 检查主程序装配，不打开界面 |
| 事件与状态测试 | `cargo test --locked --workspace` | 验证事件映射与状态归并 |

要接入实际会话，先按[本地 Hook 说明](docs/hooks-setup.md)准备转发器。可先运行 `cargo run --locked -p agent-signal -- --hooks preview` 查看安装计划；预览不会写入 Hook 配置。Provider 版本的验证范围见[兼容性矩阵](docs/compatibility-matrix.md)。

另有独立 React 前端。在 `ui/` 以 Node.js 20 和 npm 执行 `npm ci`、`npm run dev`，可在浏览器查看界面；不需 Native 桥接，也不是任务栏安装程序。

## 事件链路

本地 Hook 或日志 → Provider 适配器 → Collector → 状态归并器 → 会话灯。Hook 经 Windows Named Pipe 转发；证据不足时标记为「未知」。AgentSignal 不启动 Agent 任务，也不执行或批准 Agent 命令。

[应用入口](apps) · [核心与适配器](crates) · [前端](ui) · [架构](docs/architecture.md) · [状态机](docs/state-invariants.md) · [隐私说明](docs/security.md)
