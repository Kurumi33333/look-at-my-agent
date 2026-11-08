# 兼容性矩阵（一行一个可复现组合）

> 未测数据不得填“支持”。每升级 Provider 版本：probe → 记录 raw（脱敏）→ 回放 fixture → 核对 fallback。

| Provider | 版本 | Windows | Hook 事件 | 可收到 | 延迟 P95 | 日志补偿 | 结论 |
|---|---|---|---|---|---|---|---|
| Claude Code | 2.1.300 | Win11 26200 | SessionStart (command) | 未测 | 未测 | 待验证 | 未验证 |
| Claude Code | 2.1.300 | Win11 26200 | PermissionRequest → Resolved | 未测 | 未测 | 待验证 | 未验证 |
| Claude Code | 2.1.300 | Win11 26200 | StopFailure | 未测 | 未测 | 待验证 | 未验证 |
| Codex CLI | 0.167.0 | Win11 26200 | SessionEnd (sync) | 未测 | 未测 | 待验证 | 未验证 |
| Codex CLI | 0.167.0 | Win11 26200 | PreToolUse / PostToolUse | 未测 | 未测 | 待验证 | 未验证 |
| Codex CLI | 0.167.0 | Win11 26200 | Subagent / 托管工具 | 未测 | 未测 | 待验证 | 未验证 |
