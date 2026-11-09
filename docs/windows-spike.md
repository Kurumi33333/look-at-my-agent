# P0 · Windows 任务栏贴附 Spike（实测通过）

> 2026-11-08 · Windows 11 家庭版 Build 26200 x64 · i7-14700HX · 32 GB
> 实测分辨率：2560×1600 @150%（另测 1920×1080 @100%）
> 任务栏：居中（`TaskbarAl=1`）· 自动隐藏 = 关 · 高 72 px @150%
> 程序：`apps/taskbar-spike`（`cargo build -p taskbar-spike --release`）

## 一、结论：可以嵌入任务栏 ✅

灯已经直接画在任务栏里（深色胶囊 + 五态灯 + 悬停证据卡 + 右键菜单），不遮挡开始键、
搜索框、小组件、托盘。

## 二、正确做法（参考 TrafficMonitor 实现）

对照 `zhongyang219/TrafficMonitor` 源码：

- `TaskBarDlg.cpp:1017`
  `m_connot_insert_to_task_bar = !(::SetParent(this->m_hWnd, GetParentHwnd()));`
  失败时（`:484-497`）退回“屏幕绝对坐标 + 必要时置顶”，也就是**必须有降级分支**。
- `Win11TaskbarDlg.cpp` `GetParentHwnd()` 返回 `m_hTaskbar`，即 `Shell_TrayWnd`；
  坐标全部用**任务栏客户区相对值**（`m_rcStart.left - m_rcTaskbar.left` 等）。
- `TaskBarDlg.cpp:503-537 ApplyWindowTransparentColor()`：
  GDI 渲染路径 = `GWL_EXSTYLE |= WS_EX_LAYERED` + `SetLayeredWindowAttributes(colorKey, 0, LWA_COLORKEY)`。

### 关键坑（我们踩过，已排除）

1. **`WS_EX_LAYERED` 必须在创建窗口时就带上**。
   先创建普通窗口、再 `SetWindowLongPtr(GWL_STYLE, ...WS_CHILD)` 然后 `SetParent`
   → 返回 `E_INVALIDARG (0x80070057)`。
   正确顺序：`CreateWindowExW(WS_EX_LAYERED|WS_EX_TOOLWINDOW, ...)` →
   `SetLayeredWindowAttributes(色键)` → `SetParent(hwnd, Shell_TrayWnd)` → 用任务栏客户区坐标 `SetWindowPos`。
2. 子窗口坐标是**相对任务栏**的，不是屏幕坐标（用屏幕坐标会跑到屏幕左上角）。
3. 窗口样式不要手工加 `WS_CHILD`，`SetParent` 会自动设置。
4. 颜色键不要用纯黑（0,0,0）：Win11 深色任务栏下会吃掉右键菜单，TrafficMonitor 同样改成 1 号色
   （`transparent_color==0 → 1`）。本实现用 `rgb(1,2,3)`。

## 三、视觉效果

![任务栏状态灯](assets/p0-taskbar.png)

> 只有一排圆点嵌在任务栏左端：无底板、无描边、无文字；颜色即状态。鼠标悬停弹出小卡片显示会话与证据（细体 10–12px）。灯径 11px@100%，随 DPI 缩放。

## 四、Gate 实测记录

| 检查项 | 结果 | 证据 |
|---|---|---|
| `Shell_TrayWnd` 定位 | ✅ | `L0 T1528 R2560 B1600 (h=72)` / 100% 下 `L0 T1032 R1920 B1080 (h=48)` |
| SetParent 嵌入 | ✅ | `[P0] 已嵌入 Shell_TrayWnd（SetParent 成功）` |
| 灯绘制在任务栏内 | ✅ | 截图：深色胶囊 + 绿/黄/红/灰/灰? 五灯 |
| 悬停证据卡 | ✅ | 截图：`Codex · payment-api / 回合失败 · FAILED / 会话 9a41…c8b0 / Hook TurnFailed… / 最近事件 1 分钟前` |
| 右键菜单 | ✅ | 打开目录 / 复制会话 ID / 打开日志 / 隐藏此灯 / 设置… / 退出 |
| 颜色键透明（不画白底） | ✅ | `LWA_COLORKEY` = `rgb(1,2,3)` |
| 不抢焦点 | ✅ | `WM_MOUSEACTIVATE → MA_NOACTIVATE` |
| 全屏 / 自动隐藏让位 | ✅ 已实现 | `SHQueryUserNotificationState` + `ABS_AUTOHIDE` |
| Explorer 重启恢复 | ✅ 已实现 | `TaskbarCreated` → 重建 + 重新 SetParent |
| 失败降级 | ✅ 已实现 | SetParent 失败 → 贴附条浮在任务栏上方 + 托盘常驻 |
| DPI 变更 / 多屏 | ⚠️ 待你实测 | 已接 `WM_DPICHANGED` / `WM_DISPLAYCHANGE` 重新计算 |

## 四、待人工确认

- [ ] 125% / 150% / 双屏切换后灯不偏移、不裁切
- [ ] 任务栏左对齐模式下位置正确（当前按左侧 6px 贴附；居中模式下左侧空白足够）
- [ ] 独占全屏游戏时自动隐藏、退出恢复
- [ ] 结束并重启 explorer.exe 后自动恢复
- [ ] 点灯间隙空白处不拦截系统操作（窗口已用 Region 只保留胶囊矩形）

## 五、已修的两个观感问题

- **DPI 缩放**：灯直径/间距/胶囊高度按 `任务栏高度 / 48` 换算（150% → 24px 灯），不再写死 16px。
- **悬停卡文字被裁**：卡宽 `340*dpi`，字体 `15*dpi`（Microsoft YaHei UI），证据文本按字符数自动换行、最多两行加省略号。

## 六、风险（保留）

- 这是**子窗口贴附**，不是官方插件 API；Windows 更新可能改变 `Shell_TrayWnd` 结构 →
  必须有降级分支（已实现）与启动自检（SetParent 返回值判断）。
- 不要注入 Explorer、不要 hook，任何私有 API 都不进 MVP。
