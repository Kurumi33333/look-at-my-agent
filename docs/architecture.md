# 架构

## 分层（依赖只能向下）

```
apps/agent-signal            常驻进程装配：配置 + Collector + 视图宿主
apps/agent-signal-hook       短命转发器：stdin JSON → 本地 IPC → 立即退出
        │
        ▼
crates/agent-signal-collector  接收/校验/路由/快照（不做状态推断）
        │
        ▼
crates/agent-signal-core       AgentEvent v1 + Reducer + 不变量（纯逻辑，无 Win32）
        ▲
        │  映射
crates/provider-claude / provider-codex   原始 Hook/JSONL → AgentEvent
```

- **core 不依赖 Win32 / UI / 文件系统**：可单测、可回放、可跨平台跑 CI。
- **collector 不推断状态**：只做身份校验与路由，状态永远由 reducer 算。
- **视图只读快照**：任务栏子窗口与 WebView2 都不允许自行推断“绿/黄/灰”。

## 事件身份

`provider + device_id + config_root + session_id (+ run_id)`。
PID 不是身份；resume 会复用 session_id，但必须开新的 run epoch。

## 状态判定原则

1. 无证据 → `Unknown`，绝不猜。
2. 工具失败 ≠ 回合失败；只有明确的 `TurnFailed`（如 StopFailure）才红灯。
3. `Stop` 只是“可能结束”，转 `Unknown`；`TurnFinished` 必须来自 transcript。
4. 旧 run / 旧 turn 的事件不得覆盖新状态。
5. 权限请求先是候选，确认后才转黄；解除后回 `Unknown` 等后续证据。

完整不变量见 [state-invariants.md](state-invariants.md)。

## 任务栏视图（P0）

任务栏灯是**子窗口**，不是悬浮窗：

- `Shell_TrayWnd` 子窗口 + `WS_EX_LAYERED` 色键透明（TrafficMonitor 路线）
- 全屏 / 自动隐藏让位；`TaskbarCreated` 重建
- 找不到安全空隙就不塞，托盘兜底\n- P0 spike 的灯已改为读 Collector 快照（演示脚本推事件，状态由 Reducer 计算），不再写死颜色

调研与坑位见 [research-taskbar.md](research-taskbar.md)、[windows-spike.md](windows-spike.md)。

## 测试策略

| 层 | 方式 |
|---|---|
| core | 单元测试（13 条不变量） |
| provider | fixture → 映射断言 |
| collector | 双会话隔离、拒收无身份事件、revision |
| pipeline | `fixtures/**` → 映射 → collector → 状态（端到端） |
| Windows E2E | 手动 Gate（P0 矩阵） |

## 错误处理

- 输入不可信：超长、坏 JSON、未知事件类型 → 记录并丢弃，不改状态。
- 版本漂移：未知字段忽略、未知事件类型拒收（不猜）。
- Explorer 异常：窗口重建失败 → 托盘兜底，主程序不退出。
