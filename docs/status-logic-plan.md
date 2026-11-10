# 信号灯逻辑修复计划（B 模式）

> 目标：让 Claude / Codex 的绿、灰、红三种状态都可被证据解释；黄灯在 B 模式明确不可用。

## 现状问题

| # | 问题 | 影响 |
|---|---|---|
| P1 | Claude 官方接口与 JSONL 写同一身份，无优先级 | 官方 idle 会被旧日志改回 Working |
| P2 | 每次轮询（2s）重发 RunStarted/PromptSubmitted | turn_epoch 每 2 秒重置，历史丢失 |
| P3 | Codex bootstrap 伪造 PromptSubmitted | 新建会话未输入就变绿 |
| P4 | 黄灯无数据来源（官方只给 busy/idle） | 等待授权无法识别 |
| P5 | 失败（红）几乎不可得 | Codex 日志无失败标记 |

## 修复顺序与验收

### Step 1 · 官方状态唯一决定 Claude 状态
- Watcher 记录每轮官方返回的 sessionId 集合。
- 官方接口可用时，属于该集合的 Claude 会话**跳过 JSONL 状态事件**（日志仅留作后续详情）。
- 验收：官方 idle + 日志尾部仍有旧 tool_use → 灯保持灰；probe 输出 Idle。

### Step 2 · 官方状态只在变化时发事件
- 缓存 `sessionId -> UserStatus`，只有状态变化（或首次出现）才向 Reducer 发事件。
- 验收：状态不变时 `snapshot_revision` 不再每 2 秒增长；单测覆盖。

### Step 3 · Codex 不再伪造回合
- 去掉 Codex bootstrap 的 `PromptSubmitted`；只有真实 `UserMessage` / `task_started` 才开回合。
- 无回合的孤立事件（tool 输出、task_complete）直接丢弃 → Unknown。
- 验收：仅含工具事件的 Codex 文件显示 Unknown；有用户消息 → Working；随后 task_complete → Idle。

### Step 4 · 黄灯语义明确
- B 模式下 `map_official_status` 仅当 `waitingFor` 明确包含 permission 才返回 WaitingUser；否则不产生黄灯。
- 文档标注：等待授权需 B+ Hook，不在 B 模式承诺。

### Step 5 · 回归测试
- 单测：官方优先过滤、状态缓存不重复发送、Codex 无回合事件丢弃。
- 实机：probe 对照 `claude agents --json --all`；任务栏截图核对颜色。

## 执行状态\n\n- [x] Step 1 官方优先（8392f27）\n- [x] Step 2 状态缓存（8392f27）\n- [x] Step 3 Codex 不伪造回合（8392f27）\n- [ ] Step 4 文档标注黄灯不可用（本次补充）\n- [x] Step 5 单测 4 项通过\n\n## 不在本次范围
- Codex 失败原因解析（需真实失败样本）。
- 黄灯 Hook（B+）。
- 多显示器/DPI（已由窗口层处理）。
