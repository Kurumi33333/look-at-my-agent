# Codex App Server 接入调查（2026-11-10）

## 本机事实

- `codex-cli 0.167.0`，Windows Store App `OpenAI.Codex 26.1103.7773.0`
- 运行中：`codex.exe app-server`（PID 38776）、`exec-server`、`code-mode-host`、`computer-use-swift`、`sandbox-service`
- daemon：`codex app-server daemon version` →
  `{"status":"running","backend":"pid","socketPath":"C:\\Users\\USER\\.codex\\app-server-control\\app-server-control.sock","appServerVersion":"0.167.0"}`
- 协议 schema（`codex app-server generate-json-schema`）确认存在：
  - 请求：`thread/list`、`thread/loaded/list`、`thread/read`、`thread/turns/list`
  - 通知：`thread/status/changed`、`thread/started`、`thread/closed`
  - `ThreadStatus` = `notLoaded | idle | systemError | active`
  - `ThreadActiveFlag` = `waitingOnApproval | waitingOnUserInput`

## 连接尝试与失败原因

尝试 `codex app-server proxy`（stdio → 控制 socket）：
- 线分隔 JSON-RPC：`initialize`（clientInfo name/version 符合 schema）后无任何响应
- `Content-Length` 分帧：同样无响应
- 未启动新 app-server 实例（避免与现有会话隔离）

结论：**控制 socket 不是可直接使用的 JSON-RPC 明文端点**；proxy 能连上 daemon，但未返回协议数据。
按约束不做逆向、不猜端口，因此本项暂无可用官方实时状态源。

## 覆盖范围（若能接通）

App Server 只覆盖**该实例加载的线程**（`thread/loaded/list`），不能代表其他独立 CLI 或 App Server 实例，
也不能把 `loaded` 当作 Working。

## 现阶段的可靠替代

- `session_index.jsonl`：官方索引（id / thread_name / updated_at）—— 用于名称与会话枚举
- rollout JSONL：`session_meta.cwd` + `task_started` / `task_complete` / `custom_tool_call` —— 用于状态证据
- `codex.exe` 进程存在 + 10 分钟内日志写入 —— 仅作活跃筛选，不是权威状态
- 无法确认时保持 Unknown

## 待解决

1. 找到 App Server 控制 socket 的正确握手（可能需要 `--sock` + 特定 framing 或 experimental capability）
2. 若无法安全接入，考虑只读 `state_5.sqlite` 的 `threads` 表获取权威元数据（需新增 SQLite 依赖）
3. `thread/status/changed` 的 `waitingOnApproval` / `waitingOnUserInput` 才能解决黄灯；当前 B 模式仍不提供
