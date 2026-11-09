# AgentSignal

Windows 上只读的 AI Coding Agent 观测器：任务栏状态灯显示每个 Claude Code / Codex CLI 会话的
状态（工作 / 等待人工 / 失败 / 空闲 / 未知），悬停看证据，点击看详情。

**铁律**：被动观察、不干预 Agent、状态必须有证据、无法确认就显示 UNKNOWN、先验证任务栏可行性。

## 当前状态

| 阶段 | 内容 | 状态 |
|---|---|---|
| P0 | Win32 任务栏贴附（子窗口 + 分层 + 色键） | ✅ 已实测通过，见 [docs/windows-spike.md](docs/windows-spike.md) |
| P1 | 真实 Hooks / JSONL 采集 | ⏳ 骨架（`crates/provider-*` 映射 + `apps/agent-signal-hook`） |
| P2 | 事件协议 + Reducer | ✅ `crates/agent-signal-core`，13 个单测全绿 |
| P3 | 详情页数据（ToolExecution / Diff / 子 Agent） | ⏳ 未实现 |
| P4 | UI 整合（WebView2 + React） | ⏳ 前端骨架可构建 |
| P5 | 安装/自检/性能 | ⏳ 未开始 |

## 目录

```
apps/
  taskbar-spike/         P0 任务栏三灯验证程序（已可嵌入任务栏）
  agent-signal/          常驻主程序骨架（配置 + 会话注册表 + RPC 自检）
  agent-signal-hook/     短命 Hook 转发器骨架（stdin JSON，静默退出）
crates/
  agent-signal-core/     事件协议 v1 + Reducer + 不变量单测
  provider-claude/       Claude Hook → AgentEvent 映射
  provider-codex/        Codex Hook → AgentEvent 映射
  agent-signal-config/   AppConfig / 默认值 / 原子写入 / revision 乐观锁
  ui-protocol/           Rust ↔ WebView2 RPC 白名单与消息结构
ui/                      React + TS + Vite + Tailwind + shadcn 风格组件
fixtures/                脱敏样本（claude / codex）
docs/                    手册结论、Gate、不变量、兼容矩阵、安全、性能
scripts/                 verify.ps1 / probe-hooks.ps1
```

## 快速开始

```powershell
# 核心逻辑与单测
cargo test --workspace

# P0 任务栏灯（会直接嵌进任务栏左端，无需参数）
cargo run -p taskbar-spike --release
# 或双击 run-p0.cmd

# 主程序骨架自检（不写配置、不起 GUI）
cargo run -p agent-signal

# 前端（浏览器预览，桥接为降级实现）
cd ui; npm install; npm run dev
cd ui; npm run build     # 产物 ui/dist，供 WebView2 本地加载
```

## 文档

- [架构说明](docs/architecture.md)\n- [P0 任务栏实测结论](docs/windows-spike.md)\n- [任务栏实现调研（TrafficMonitor / CodeZeno / GoatBar）](docs/research-taskbar.md)
- [实现 Gate 清单](docs/IMPLEMENTATION-GATES.md)
- [状态机不变量](docs/state-invariants.md)
- [兼容性矩阵](docs/compatibility-matrix.md)
- [安全与隐私](docs/security.md)
- [性能预算](docs/benchmark.md)
