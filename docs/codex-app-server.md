# Codex App Server 接入调查（2026-11-10）

## 结论先行

- 控制 socket **确实是 WebSocket**：用 `ws` 经 `codex app-server proxy` 透传，收到 `initialize` 响应。
- 但连上的是 `codex app-server daemon start` 启动的**独立空 daemon**：`thread/loaded/list` 返回 `{"data":[],"nextCursor":null}`。
- 正在运行的 Codex 桌面 App（PID 38776）没有暴露可安全发现的 socket（8081/3128 非 WebSocket，`\\.\pipe\codex-ipc` 非 WebSocket），按约束不做逆向。

## 已验证的 WebSocket 流程

```
GET WebSocket over proxy stdio
→ OPEN
→ initialize {"clientInfo":{"name":"lama","version":"0.1"}}
← {"id":1,"result":{"userAgent":"lama/0.167.0 ...","codexHome":"C:\\Users\\USER\\.codex",...}}
→ initialized (notification)
→ thread/loaded/list
← {"id":2,"result":{"data":[],"nextCursor":null}}
```

复现脚本：`tools/codex-ws-probe/probe.js`（需 `npm i ws`）。

## 协议能力（0.167.0 schema）

- 请求：`thread/loaded/list`、`thread/read`、`thread/turns/list`、`thread/list`
- 通知：`thread/status/changed`、`thread/started`、`thread/closed`
- `ThreadStatus` = `notLoaded / idle / systemError / active`
- `ThreadActiveFlag` = `waitingOnApproval / waitingOnUserInput`
- `loaded` 只是实例已加载线程，不等于 Working

## 覆盖范围

- 只覆盖所连接 App Server 实例的线程
- 不能覆盖其他独立 CLI / App Server
- 桌面 App 自己的 app-server 与 `daemon start` 启动的 managed daemon 不是同一实例

## 尚未解决

1. 找到桌面 App 正在使用的 app-server 通信入口（不逆向、不猜端口的前提下）
2. 若无法接入，保留 `session_index + rollout + 进程` 方案；SQLite 仅作元数据，禁止按 updated_at 判 Working
