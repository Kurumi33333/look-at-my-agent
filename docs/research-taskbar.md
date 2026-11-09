# 任务栏实现调研（2026-11-09）

> 目的：确认「任务栏内显示」的可行路径，选定 LAMA 的宿主方案与降级路径。
> 结论优先级：**SetParent 子窗口（TrafficMonitor / CodeZeno）> 卫星窗（GoatBar / Barline）> XAML 注入（不采用）**。

## 一、三种实现路线

| 路线 | 代表 | 机制 | 风险 | LAMA 取舍 |
|---|---|---|---|---|
| 子窗口嵌入 | TrafficMonitor、Taskband、Deskband11Lib、Claude Code Usage Monitor | `SetParent(hwnd, Shell_TrayWnd)` + 自己算布局 | 非官方扩展点；Explorer 更新可能变；跨进程 DPI | **主路径**（已实测可行） |
| 卫星窗 | GoatBar、Barline | 顶层透明窗口跟随任务栏位置/DPI/Z-order | 不进入任务栏，z-order 竞争 | **兼容降级** |
| XAML 注入 | Taskbar Widgets | 操作任务栏内部 XAML | 更新即碎，侵入高 | 不采用 |

## 二、我们已采用的关键实现（TrafficMonitor）

1. 创建窗口时就带 `WS_EX_LAYERED`，**先设透明再 SetParent**；反过来会 `E_INVALIDARG`。
2. `CWin11TaskbarDlg::GetParentHwnd()` 返回 `m_hTaskbar`（`Shell_TrayWnd`），坐标全部用任务栏客户区相对值。
3. GDI 路径：`SetLayeredWindowAttributes(colorKey, 0, LWA_COLORKEY)`；色键不能用纯黑（Win11 深色下右键菜单失效），改用 1 号色。
4. `SetParent` 失败必须回退到屏幕坐标定位（TrafficMonitor 的 `m_connot_insert_to_task_bar` 分支）。

## 三、CodeZeno/Claude-Code-Usage-Monitor 的加固点（待移植）

源码：`src/native_interop.rs`、`src/window/taskbar_collision.rs`

1. **不要在主线程调 `SHAppBarMessage`**
   `ABM_GETSTATE/GETTASKBARPOS` 是对 Explorer 的同步 LPC；Explorer 卡住会把我们拖死（Event 1002）。
   → 只用 `GetWindowRect(taskbar)`。已在 spike 中验证：去掉 ABM 后更稳。
2. **embed_as_child 配方**
   - 清 `WS_EX_TOPMOST`
   - `WS_POPUP` → `WS_CHILD | WS_CLIPSIBLINGS`
   - `SetParent`
   - **成功后把 `WS_EX_LAYERED` 关一次再开**（Win11 DirectComposition 会把重设父级的 layered surface 压到任务栏视觉下面）
   - `SetWindowPos(..., SWP_FRAMECHANGED)`
3. **占用检测（碰撞）**
   - 用 UI Automation 枚举任务栏上的按钮矩形，放在独立 MTA 线程，不阻塞 UI/Explorer watchdog
   - 区分 `occupied`（应用按钮，会移动）与 `reserved`（开始/搜索/托盘，固定）
   - `free_slots()` 求左右两侧与组间空隙；`can_restore()` 要求应用按钮两侧留 margin
   - 自动隐藏收起的几何不能用来算布局（"hidden geometry can't establish capacity"）
4. **多显示器**：按矩形距离匹配最近的显示器，而不是 `MONITOR_DEFAULTTONEAREST` 猜。
5. **detach 顺序**：先 `SetParent(hwnd, None)` 再清 `WS_CHILD`，否则位置会跳。

## 四、产品层面的结论

GoatBar 已覆盖「多 Agent 状态灯 + 点击回终端」这一层。LAMA 的差异化不在灯，而在：

- **跨 Agent 的统一事件模型**：Claude / Codex / OpenCode / Pi / Magpie 都归一成 `AgentEvent`
- **状态可信度**：证据分级、run/turn 隔离、UNKNOWN 降级（core 已有 13 条不变量）
- **时间线与诊断**：工具调用、权限等待、失败原因、子 Agent 层级
- **可回放**：golden fixture + 版本矩阵，Provider 升级不谎报

## 五、落地顺序（调整后）

1. `taskbar-spike`：把 CodeZeno 的 embed_as_child / 无 ABM / 占用检测移植进来（本轮进行）
2. `crates/agent-signal-core`：增加 `Provider::OpenCode/Pi` 枚举位与 Adapter 接口（不改协议）
3. `apps/agent-signal`：Collector（Named Pipe）→ Canonicalize → Reducer 串起来
4. `crates/provider-*`：用真实 Hook 样本填 fixture 与兼容矩阵
5. UI：详情页接真实事件分页

## 六、参考

- TrafficMonitor: <https://github.com/zhongyang219/TrafficMonitor>
- Claude Code Usage Monitor: <https://github.com/CodeZeno/Claude-Code-Usage-Monitor>
- Deskband11Lib: <https://github.com/airtaxi/Deskband11Lib>
- GoatBar: <https://github.com/Vantage-Connections-Org/goatbar>
- Barline design: <https://github.com/madeitdisfar/Barline/blob/main/docs/design.md>
- Taskband: <https://github.com/mnismi/taskband>
- LiteMonitor: <https://github.com/Diorser/LiteMonitor>
- ExplorerPatcher: <https://github.com/valinet/ExplorerPatcher>
