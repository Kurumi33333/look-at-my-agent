# 安全与隐私

- **默认不外发**：无云端上报；只读源日志；诊断日志同样脱敏。
- **最小可见**：悬停不显示完整命令 / 环境变量 / Prompt；详情默认遮盖 token、密码、`.env`、凭据路径。
- **不可信文本**：日志里的 HTML / ANSI / Markdown 一律按纯文本渲染；不执行、不注入。
- **本地能力边界**：RPC 白名单（`crates/ui-protocol`）；禁止 `runShell` / `readAnyFile` / `evalJs` / `httpFetch`。
- **同用户威胁**：配置、日志、本地 IPC 可能被同用户进程读取，不宣称抵御同用户恶意软件。
- **Hook 安装**：先预览、备份、原子替换；卸载只删自己写入且标识匹配的条目。
- **WebView2**：只加载打包资源，CSP `default-src 'self'`，禁止 `unsafe-eval`，拦截外部导航与新窗口。
