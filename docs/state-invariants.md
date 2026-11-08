# 状态机不变量（Reducer 契约）

1. **隔离**：事件必须与当前 `session / run / turn` 匹配，否则返回 `OtherSession` / `NewRunWithoutStart` / `UntrustedTurn`，不得改主状态。
2. **首次运行可接纳**：会话第一次出现的 run 可直接建立 epoch；此后切换到**另一个** run 必须先 `RunStarted`。
3. **去重**：`(source, observation_id)` 唯一；空指纹一律丢弃（不允许无主事件污染状态）。
4. **因果**：旧 run 事件不得覆盖新 run；新 run 前必须先见到 `RunStarted`。
5. **并发工具**：按 `tool_call_id` 集合管理，单个工具完成 ≠ 回合完成。
6. **工具失败**：`ToolFinished{outcome=Failure}` 只记录，不产生红灯。
7. **权限**：`PermissionRequested` 只入候选；`PermissionConfirmed` 才转黄；`PermissionResolved` 只清对应 request，清空后回到 `Unknown`（不猜结果）。
8. **结束**：`TurnFinished` 只有 `EventSource::Transcript` 才能转 `Idle`；`StopObserved` 只转 `Unknown`。
9. **失败屏障**：`TurnFailed` 置 `Failed` 并设终止屏障，直到新回合 `PromptSubmitted`；`Interrupted` 不冒充失败。
10. **会话结束**：`SessionEnded` 来自 `Process` 视为弱证据，不改状态。
11. **失联**：强证据表示活动中但证据过期 → `EvidenceExpired` → `Unknown`；不得永久绿。

对应实现与单测：`crates/agent-signal-core/src/lib.rs`。
