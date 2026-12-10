# AgentSignal

Windows 任务栏会话观测原型，可呈现 Claude Code 和 Codex CLI 会话状态以及判定依据。

## 功能

- Win32 任务栏原型展示工作、等待人工、失败、空闲和未知五种状态；悬停可查看状态依据。
- Provider 适配器将不同来源的事件转为统一协议；本地 Hook 通过 Windows 命名管道转发。
- 状态归并器按会话汇总事件；证据不足时标记为未知。程序不执行 Agent 命令或代替用户审批。
- 任务栏原型、主程序自检和 React 前端可分别运行；当前未打包为统一安装程序。

## 界面预览

![AgentSignal 的 Windows 任务栏状态灯](docs/assets/p0-taskbar.png)

Win32 原型实测。测试环境及任务栏布局见 [Windows 任务栏验证](docs/windows-spike.md)。

## 技术栈

Rust、Win32 API、Windows Named Pipe；React、TypeScript、Vite（独立前端预览）。

## 快速开始

在 Windows 上安装 Rust MSVC 工具链与 Visual Studio C++ Build Tools（含 Windows SDK）。在仓库根目录运行：

```powershell
cargo run --locked -p taskbar-spike --release
```

此命令启动任务栏原型，不启动任何 Agent 任务。若需接入实际会话，请配置[本地 Hook](docs/hooks-setup.md)；适配器的验证范围见[兼容性矩阵](docs/compatibility-matrix.md)。

```powershell
cargo test --locked --workspace          # 运行 Rust 工作区测试
cargo run --locked -p agent-signal       # 运行无界面的主程序自检
```

前端单独预览需 Node.js 20 和 npm。在 `ui/` 执行 `npm ci`、`npm run dev`，使用浏览器查看；此入口不依赖原生桥接。

## 项目结构

- [apps/](apps)：任务栏原型、主程序、Hook 转发器。
- [crates/](crates)：Provider 适配器、采集、会话状态、配置与消息协议。
- [ui/](ui)：React 前端。[架构说明](docs/architecture.md) · [状态机不变量](docs/state-invariants.md) · [安全与隐私](docs/security.md)
