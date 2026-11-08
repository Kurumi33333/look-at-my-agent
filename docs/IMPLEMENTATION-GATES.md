# 实现 Gate 清单

每个阶段未过 Gate 不得进入下一阶段；`必须` = MVP 验收项。

## P0 · 任务栏可行性
- [x] `Shell_TrayWnd` 定位（ABM + FindWindow）
- [x] 分层窗口 + 色键透明 + SetParent 嵌入
- [x] 不遮挡开始/搜索/小组件（Region 命中区）
- [x] 不抢焦点（WM_MOUSEACTIVATE → MA_NOACTIVATE）
- [x] Explorer 重启重建（TaskbarCreated）
- [ ] 125%/150% 与双屏切换实测
- [ ] 自动隐藏 / 独占全屏让位实测
- [ ] 记录录屏 + Windows 构建号 + DPI 设置

## P1 · 真实采集
- [ ] Claude Code 2.1.300：SessionStart / UserPromptSubmit / PreToolUse / PostToolUse / PermissionRequest / Stop / StopFailure 实收样本
- [ ] Codex CLI 0.167.0：SessionStart / SessionEnd / PreToolUse / PostToolUse / Stop / Interrupt 实收样本
- [ ] 每版本 raw fixture（脱敏）+ 延迟 P95
- [ ] Hook 安装可撤销，卸载后 CLI 行为不变

## P2 · 协议与状态机
- [x] AgentEvent v1 结构（身份主键 / run / turn / tool / permission）
- [x] Reducer 不变量 13 个单测
- [ ] golden fixture：乱序 / 重复 / 跨 turn / 跨 run 全量回放
- [ ] 10 会话并发不串号

## P3 · 详情页数据
- [ ] ToolExecution 模型（tool_call_id / turn_id / 时间 / exit_code / diff / provenance）
- [ ] Diff 只展示可证实的 patch，不从磁盘反推
- [ ] 大文件/二进制限长与截断提示
- [ ] 子 Agent 关系只按 agent_id/parent_agent_id，缺失标“未确定父级”

## P4 · UI 整合
- [ ] WebView2 UI-0 Spike：开/关 30 次无卡死，Runtime 缺失可恢复
- [ ] 单窗口内路由 /settings 与 /sessions/:id
- [ ] UI 关闭后不保留 renderer 进程（记录进程树与工作集）
- [ ] 万级事件虚拟列表

## P5 · 稳定与发行
- [ ] 安装/卸载事务、自检页、回滚
- [ ] 24h 常驻无泄漏
- [ ] 性能达标（见 benchmark.md）
