# Hook 接入（B+）说明

## 复用了什么

配置结构与事件清单来自：
- [disler/claude-code-hooks-multi-agent-observability](https://github.com/disler/claude-code-hooks-multi-agent-observability)（MIT）：
  11 个 Claude 事件、matcher 结构、每条 command 的写法
- [jason810496/agent-hooks](https://github.com/jason810496/agent-hooks)：Claude/Codex 统一回调与权限语义

没有直接复用它们的 Python 脚本（依赖 `uv`/Python）。转发器是 200 行 Rust：
`agent-signal-hook.exe` → stdin JSON → `\\.\pipe\AgentSignal`，退出码 0、stdout 空、200ms 超时。

## 已生成模板

- `fixtures/hooks/claude-settings.fragment.json`
- `fixtures/hooks/codex-hooks.fragment.json`

安装目标：
- Claude：`%USERPROFILE%\.claude\settings.json` 的 `hooks` 字段
- Codex：`%USERPROFILE%\.codex\hooks.json`

## 当前状态

- [x] 转发器读写管道（已用 PowerShell 命名管道实测收到 JSON）
- [x] Hook 事件清单与配置模板
- [x] 常驻进程的 Named Pipe 服务端（已接入任务栏进程）
- [ ] 安装/卸载事务（预览、备份、原子写入）
- [x] Hook 事件 → provider 映射 → Collector（已实测 ingest=true）
