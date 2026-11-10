//! AgentSignal · P0 可行性 Spike（最终版）
//!
//! ★ P0 实测结论（Win11 Build 26200 / i7-14700HX / 1920x1080@100% / 任务栏居中）：
//!   1. `SetParent(hwnd, Shell_TrayWnd)` 只有在窗口 **不带 WS_EX_LAYERED** 时返回成功；
//!      带分层样式直接 E_INVALIDARG (0x80070057)。
//!   2. 即便 SetParent 成功，跨进程子窗口的内容也不会被 Explorer 的任务栏合成出来
//!      （PrintWindow 能抓到图案，屏幕上不显示），因此无法可靠“嵌进”任务栏。
//!   3. 顶层 WS_EX_TOPMOST 窗口会被任务栏反复抢回 z 序，压不住任务栏。
//!   → 正确解法（与 TrafficMonitor 一致）：**创建时即带 WS_EX_LAYERED，再直接 SetParent 到 Shell_TrayWnd**，\n//!      窗口内容是任务栏的子窗口，会被正常绘制；坐标使用任务栏客户区坐标。此路可行。
//!
//! 交付形态：任务栏正上方贴一条深色胶囊（不遮挡任务栏任何按钮），每会话一盏灯；
//! 悬停出证据卡；左键固定；右键菜单；托盘常驻；全屏/自动隐藏让位；DPI/显示变更重排。

use agent_signal_core::{Provider as CoreProvider, UserStatus};
use agent_signal_watch::Watcher;

mod hookpipe;

use windows::{
    core::{w, PCWSTR},
    Win32::{
        Foundation::{BOOL, COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM},
        Graphics::Dwm::{DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMWINDOWATTRIBUTE},
        Graphics::Gdi::{
            BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateDIBSection,
            CreateFontIndirectW, CreateFontW, CreatePen, CreateRoundRectRgn, CreateSolidBrush,
            DeleteDC, DeleteObject, EndPaint, ExtTextOutW, FillRect, GetDC, GetMonitorInfoW,
            GetPixel, GetStockObject, GetSysColor, GetTextExtentPoint32W, InvalidateRect,
            MonitorFromWindow, Rectangle, ReleaseDC, SelectObject, SetBkMode, SetTextColor,
            SetWindowRgn, TextOutW, BACKGROUND_MODE, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
            DIB_USAGE, ETO_CLIPPED, HDC, MONITORINFO, NULL_BRUSH, PAINTSTRUCT, PEN_STYLE, SRCCOPY,
            SYS_COLOR_INDEX,
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT},
            Shell::{
                SHAppBarMessage, Shell_NotifyIconW, ABM_GETSTATE, ABM_GETTASKBARPOS, ABS_AUTOHIDE,
                APPBARDATA, NIF_MESSAGE, NIM_ADD, NOTIFYICONDATAW, QUNS_PRESENTATION_MODE,
                QUNS_RUNNING_D3D_FULL_SCREEN,
            },
            WindowsAndMessaging::{
                CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
                DispatchMessageW, FindWindowW, GetClientRect, GetCursorPos, GetMessageW,
                GetWindowRect, InsertMenuW, IsDialogMessageW, IsWindow, MessageBoxW as _,
                PostMessageW, PostQuitMessage, RegisterClassExW, RegisterWindowMessageW,
                SetLayeredWindowAttributes, SetParent, SetTimer, SetWindowPos, ShowWindow,
                SystemParametersInfoW, TrackPopupMenu, TranslateMessage, UpdateLayeredWindow,
                HWND_TOP, HWND_TOPMOST, LWA_COLORKEY, MENU_ITEM_FLAGS, MF_BYPOSITION, MF_SEPARATOR,
                MF_STRING, MSG, NONCLIENTMETRICSW, SPI_GETNONCLIENTMETRICS, SWP_NOACTIVATE,
                SWP_SHOWWINDOW, SW_HIDE, SW_SHOWDEFAULT, TPM_LEFTALIGN, TPM_RETURNCMD,
                TPM_RIGHTBUTTON, ULW_ALPHA, WM_APP, WM_CLOSE, WM_DESTROY, WM_DISPLAYCHANGE,
                WM_DPICHANGED, WM_ERASEBKGND, WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE,
                WM_PAINT, WM_RBUTTONUP, WM_TIMER, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
                WS_EX_TOOLWINDOW, WS_POPUP,
            },
        },
    },
};

// ------------------------------------------------------------------ 状态
#[derive(Clone, Copy, PartialEq)]
enum Status {
    Working,
    Waiting,
    Failed,
    Idle,
    Unknown,
}

impl Status {
    fn color(self) -> COLORREF {
        match self {
            Status::Working => rgb(41, 150, 103),
            Status::Waiting => rgb(191, 135, 52),
            Status::Failed => rgb(204, 84, 91),
            Status::Idle | Status::Unknown => rgb(134, 145, 158),
        }
    }
    fn text(self) -> &'static str {
        match self {
            Status::Working => "工作中 · WORKING",
            Status::Waiting => "等待操作 · WAITING_USER",
            Status::Failed => "回合失败 · FAILED",
            Status::Idle => "空闲 · IDLE",
            Status::Unknown => "证据不足 · UNKNOWN",
        }
    }
    fn unknown(self) -> bool {
        self == Status::Unknown
    }
    fn from(u: UserStatus) -> Self {
        match u {
            UserStatus::Working => Status::Working,
            UserStatus::WaitingUser => Status::Waiting,
            UserStatus::Failed => Status::Failed,
            UserStatus::Idle => Status::Idle,
            _ => Status::Unknown,
        }
    }
}

struct Light {
    provider: String,
    mark: String,
    project: String,
    session_short: String,
    status: Status,
    evidence: String,
    ago: String,
    stale: bool,
}

fn seed_lights() -> Vec<Light> {
    vec![
        Light {
            provider: "Codex".into(),
            mark: "codex".into(),
            project: "agent-core".into(),
            session_short: "874b…10d5".into(),
            status: Status::Working,
            evidence: "Hook + Transcript：当前回合工具开始事件".into(),
            ago: "刚刚".into(),
            stale: false,
        },
        Light {
            provider: "Claude".into(),
            mark: "claude".into(),
            project: "knowledge-base".into(),
            session_short: "5b9e…a307".into(),
            status: Status::Waiting,
            evidence: "Hook PermissionRequest：已确认等待人工处理".into(),
            ago: "2 分钟前".into(),
            stale: false,
        },
    ]
}
fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    COLORREF(((b as u32) << 16) | ((g as u32) << 8) | (r as u32))
}

// ------------------------------------------------------------------ 几何（按任务栏高度做 DPI 缩放）
const COLORKEY: COLORREF = COLORREF(0x0003_0201); // rgb(1,2,3) 作透明色键

thread_local! {
    /// 100 = 96dpi 基准；按任务栏高度(48px@100%)换算
    static SCALE: std::cell::Cell<i32> = const { std::cell::Cell::new(100) };
}

fn sc(v: i32) -> i32 {
    (v * SCALE.with(|s| s.get())) / 100
}
fn d_px() -> i32 {
    sc(6)
}
fn pad_px() -> i32 {
    sc(12)
}
fn pill_h() -> i32 {
    sc(30)
}

fn gap_px() -> i32 {
    sc(6)
}
fn badge_px() -> i32 {
    sc(16)
}
fn entry_gap_px() -> i32 {
    sc(12)
}
/// 每个条目 = [图标][间隔][状态灯]
fn entry_w() -> i32 {
    badge_px() + gap_px() + d_px() + entry_gap_px()
}
/// 状态灯中心（悬停命中点）
fn lamp_x(i: usize) -> i32 {
    pad_px() + (i as i32) * entry_w() + badge_px() + gap_px() + d_px() / 2
}
/// 图标左边缘
fn badge_x(i: usize) -> i32 {
    pad_px() + (i as i32) * entry_w()
}
fn window_w(n: usize) -> i32 {
    pad_px() * 2 + (n.max(1) as i32) * entry_w() - entry_gap_px()
}
fn set_scale_from_taskbar_h(h: i32) {
    let pct = ((h as f32 / 48.0) * 100.0).round() as i32;
    SCALE.with(|s| s.set(pct.clamp(100, 250)));
}

thread_local! {
    static LIGHTS: std::cell::RefCell<Vec<Light>> = std::cell::RefCell::new(seed_lights());
    static WATCHER: std::cell::RefCell<Option<Watcher>> = const { std::cell::RefCell::new(None) };
    static LAST_POLL: std::cell::Cell<u128> = const { std::cell::Cell::new(0) };
    static LAST_N: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static ANIMATE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    static SUPPRESS_HOVER: std::cell::Cell<u128> = const { std::cell::Cell::new(0) };
    static HOVER: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
    static PINNED: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
    static FLYOUT: std::cell::Cell<Option<HWND>> = const { std::cell::Cell::new(None) };
    static SESSIONS: std::cell::RefCell<Vec<agent_signal_watch::SessionView>> =
        const { std::cell::RefCell::new(Vec::new()) };
    static MAIN: std::cell::Cell<Option<HWND>> = const { std::cell::Cell::new(None) };
    static TASKBAR_MSG: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    static HIDDEN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static QUITTING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static PARENTED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

// ------------------------------------------------------------------ 实时数据（Collector → 灯）
//
// 演示脚本用真实的事件模型驱动 5 个会话：PromptSubmitted → ToolStarted → TurnFailed /
// PermissionConfirmed / TurnFinished，状态由 core 的 Reducer 计算，UI 只读快照。
thread_local! {
    static COLLECTOR: std::cell::RefCell<agent_signal_collector::Collector> =
        std::cell::RefCell::new(agent_signal_collector::Collector::new());
    static STEP: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static LAST_MS: std::cell::Cell<u128> = const { std::cell::Cell::new(0) };
}

fn demo_event(
    session: &str,
    provider: agent_signal_core::Provider,
    kind: agent_signal_core::EventKind,
    obs: &str,
) -> agent_signal_core::AgentEvent {
    let id = agent_signal_core::SessionIdentity {
        provider,
        device_id: "local".into(),
        config_root: "demo".into(),
        session_id: session.into(),
    };
    let turn = format!("turn-{session}");
    let mut e = agent_signal_core::AgentEvent::new(id, kind, agent_signal_core::EventSource::Hook)
        .with_run("run-1")
        .with_turn(&turn)
        .with_observation(obs);
    e.received_at_ms = obs.len() as i64;
    e
}

/// 每 1.5s 推进一步演示脚本；返回是否推进
fn agg_rank(s: &UserStatus) -> u8 {
    match s {
        UserStatus::Failed => 5,
        UserStatus::WaitingUser => 4,
        UserStatus::Working => 3,
        UserStatus::Idle | UserStatus::Ended => 2,
        UserStatus::Unknown => 1,
    }
}

fn aggregate_worst(statuses: &[UserStatus]) -> UserStatus {
    statuses
        .iter()
        .max_by_key(|s| agg_rank(s))
        .copied()
        .unwrap_or(UserStatus::Unknown)
}
fn refresh_from_watch() -> bool {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    if now.saturating_sub(LAST_POLL.with(|v| v.get())) < 2000 {
        return false;
    }
    LAST_POLL.with(|v| v.set(now));
    let hooks = hookpipe::drain();
    let views = WATCHER.with(|w| {
        let mut slot = w.borrow_mut();
        if slot.is_none() {
            *slot = Some(Watcher::new());
        }
        let watcher = slot.as_mut().unwrap();
        for raw in &hooks {
            let ok = watcher.ingest_hook(raw);
        }
        watcher.poll()
    });
    if views.is_empty() {
        return false;
    }
    SESSIONS.with(|s| *s.borrow_mut() = views.clone());
    let single = |v: &agent_signal_watch::SessionView| -> Light {
        let project = std::path::Path::new(&v.cwd)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("session")
            .to_string();
        let s = &v.session_id;
        let short = if s.len() > 12 {
            format!("{}…{}", &s[..4], &s[s.len() - 4..])
        } else {
            s.clone()
        };
        Light {
            provider: format!("{:?}", v.provider),
            mark: if v.provider == CoreProvider::Claude {
                "claude".into()
            } else {
                "codex".into()
            },
            project,
            session_short: short,
            status: Status::from(v.status),
            evidence: v.evidence.clone(),
            ago: String::new(),
            stale: false,
        }
    };
    let lights: Vec<Light> = if views.len() > 5 {
        // 会话过多时按 Agent 聚合，避免占满任务栏；悬停显示数量
        // 需要用户处理的状态优先于“正在工作”：Failed > Waiting > Working
        let rank = |s: &UserStatus| match s {
            UserStatus::Failed => 5,
            UserStatus::WaitingUser => 4,
            UserStatus::Working => 3,
            UserStatus::Idle => 2,
            UserStatus::Ended => 2,
            UserStatus::Unknown => 1,
        };
        let mut out = Vec::new();
        for prov in [CoreProvider::Claude, CoreProvider::Codex] {
            let group: Vec<&agent_signal_watch::SessionView> =
                views.iter().filter(|v| v.provider == prov).collect();
            if group.is_empty() {
                continue;
            }
            let worst = group
                .iter()
                .map(|v| v.status)
                .max_by_key(|s| rank(s))
                .unwrap_or(UserStatus::Unknown);
            out.push(Light {
                provider: format!("{prov:?}"),
                mark: if prov == CoreProvider::Claude {
                    "claude".into()
                } else {
                    "codex".into()
                },
                project: format!(
                    "{} ×{} 会话",
                    if prov == CoreProvider::Claude {
                        "Claude"
                    } else {
                        "Codex"
                    },
                    group.len()
                ),
                session_short: format!("×{}", group.len()),
                status: Status::from(worst),
                evidence: "会话较多，已按 Agent 聚合；展开请见右键菜单".into(),
                ago: String::new(),
                stale: false,
            });
        }
        out
    } else {
        views.iter().map(single).collect()
    };
    LIGHTS.with(|l| *l.borrow_mut() = lights);
    true
}
fn advance_live() -> bool {
    use agent_signal_core::{EventKind, Provider};
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let last = LAST_MS.with(|v| v.get());
    if now.saturating_sub(last) < 1500 {
        return false;
    }
    LAST_MS.with(|v| v.set(now));

    let step = STEP.with(|s| {
        let v = s.get();
        s.set(v + 1);
        v
    });

    let events: Vec<agent_signal_core::AgentEvent> = match step {
        0 => vec![
            demo_event("s1", Provider::Codex, EventKind::PromptSubmitted, "s1-p"),
            demo_event("s2", Provider::Claude, EventKind::PromptSubmitted, "s2-p"),
        ],
        1 => vec![
            demo_event(
                "s1",
                Provider::Codex,
                EventKind::ToolStarted {
                    tool_call_id: "t1".into(),
                },
                "s1-t1",
            ),
            demo_event(
                "s2",
                Provider::Claude,
                EventKind::PermissionRequested {
                    request_id: "p2".into(),
                },
                "s2-r1",
            ),
            demo_event(
                "s2",
                Provider::Claude,
                EventKind::PermissionConfirmed {
                    request_id: "p2".into(),
                },
                "s2-r2",
            ),
        ],
        _ => Vec::new(),
    };
    eprintln!("[live] step {}", step);
    COLLECTOR.with(|c| {
        let mut c = c.borrow_mut();
        for e in &events {
            let _ = c.ingest(e);
        }
    });
    // 把 Collector 快照投影到灯
    let snaps = COLLECTOR.with(|c| c.borrow().sessions());
    LIGHTS.with(|l| {
        let mut lights = l.borrow_mut();
        for (i, li) in lights.iter_mut().enumerate() {
            if let Some(s) = snaps.get(i) {
                li.status = match s.status {
                    agent_signal_core::UserStatus::Working => Status::Working,
                    agent_signal_core::UserStatus::WaitingUser => Status::Waiting,
                    agent_signal_core::UserStatus::Failed => Status::Failed,
                    agent_signal_core::UserStatus::Idle => Status::Idle,
                    _ => Status::Unknown,
                };
            }
        }
    });
    true
}
// ------------------------------------------------------------------ 任务栏探测
fn taskbar_rect() -> Option<RECT> {
    unsafe {
        if let Ok(h) = FindWindowW(w!("Shell_TrayWnd"), None) {
            if !h.is_invalid() {
                let mut rc = RECT::default();
                if GetWindowRect(h, &mut rc).is_ok() && rc.right > rc.left && rc.bottom > rc.top {
                    return Some(rc);
                }
            }
        }
        let mut abd = APPBARDATA {
            cbSize: std::mem::size_of::<APPBARDATA>() as u32,
            ..Default::default()
        };
        (SHAppBarMessage(ABM_GETTASKBARPOS, &mut abd) != 0).then_some(abd.rc)
    }
}

fn taskbar_autohide() -> bool {
    unsafe {
        let mut abd = APPBARDATA {
            cbSize: std::mem::size_of::<APPBARDATA>() as u32,
            ..Default::default()
        };
        ((SHAppBarMessage(ABM_GETSTATE, &mut abd) as u32) & ABS_AUTOHIDE) != 0
    }
}

/// 系统级全屏判定（D3D 独占全屏 / 演示模式），比窗口矩形猜测可靠
fn foreground_fullscreen() -> bool {
    unsafe {
        match windows::Win32::UI::Shell::SHQueryUserNotificationState() {
            Ok(s) => s == QUNS_RUNNING_D3D_FULL_SCREEN || s == QUNS_PRESENTATION_MODE,
            Err(_) => false,
        }
    }
}

fn cursor_point() -> POINT {
    let mut p = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut p);
    }
    p
}

// ------------------------------------------------------------------ 定位 / 命中区
fn reposition(hwnd: HWND) {
    unsafe {
        let Some(tb) = taskbar_rect() else { return };
        let tb_h = (tb.bottom - tb.top).max(32);
        set_scale_from_taskbar_h(tb_h);
        let n = LIGHTS.with(|l| l.borrow().len()).max(1);
        let w = window_w(n);
        if PARENTED.with(|p| p.get()) {
            // 子窗口：任务栏客户区坐标，垂直居中，高度=任务栏高度
            let h = tb_h;
            let _ = SetWindowPos(hwnd, HWND_TOP, 6, 0, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW);
        } else {
            // 未能嵌入时的降级：贴附条浮在任务栏上方
            let ph = pill_h();
            let _ = SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                tb.left + 8,
                tb.top - ph - 2,
                w,
                ph,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }
        let _ = InvalidateRect(hwnd, None, true);
    }
}
// ------------------------------------------------------------------ 图标（官方品牌 mark）
thread_local! {
    static ICON_CACHE: std::cell::RefCell<Option<(i32, Vec<Vec<u8>>)>> = const { std::cell::RefCell::new(None) };
}

fn icons_for(px: i32) -> Vec<Vec<u8>> {
    if let Some((cached_px, data)) = ICON_CACHE.with(|c| c.borrow().clone()) {
        if cached_px == px {
            return data;
        }
    }
    let decode = |bytes: &[u8]| -> Vec<u8> {
        let img = image::load_from_memory(bytes).expect("embedded icon");
        let resized = image::imageops::resize(
            &img.to_rgba8(),
            px as u32,
            px as u32,
            image::imageops::FilterType::Lanczos3,
        );
        resized.into_raw()
    };
    let data = vec![
        decode(include_bytes!("../assets/codex.png")),
        decode(include_bytes!("../assets/claude.png")),
    ];
    ICON_CACHE.with(|c| *c.borrow_mut() = Some((px, data.clone())));
    data
}
// ------------------------------------------------------------------ 绘制
/// 只画圆点：无底板、无描边、无文字。
/// 圆边用「与任务栏底色混合」的方式做抗锯齿，避免色键抠像留下黑边。
unsafe fn paint(hwnd: HWND) {
    let mut ps = PAINTSTRUCT::default();
    let hdc = BeginPaint(hwnd, &mut ps);
    let mut rc = RECT::default();
    let _ = GetClientRect(hwnd, &mut rc);
    let (w, h) = (rc.right, rc.bottom);
    // 双缓冲：先画到内存 DC，最后一次 BitBlt，避免闪烁
    let mem = CreateCompatibleDC(hdc);
    let bmp = CreateCompatibleBitmap(hdc, w.max(1), h.max(1));
    let old_bmp = SelectObject(mem, bmp);
    let dc = mem;
    if w > 0 && h > 0 {
        // 整窗先刷色键（透明）
        let key = CreateSolidBrush(COLORKEY);
        let full = RECT {
            left: 0,
            top: 0,
            right: w,
            bottom: h,
        };
        let _ = FillRect(dc, &full, key);
        let _ = DeleteObject(key);

        // 采样任务栏底色（取本窗口左侧 1px 处），用于边缘混合
        let mut matte = (30u8, 34u8, 40u8);
        if let Ok(tray) = FindWindowW(w!("Shell_TrayWnd"), None) {
            let tdc = GetDC(tray);
            if !tdc.is_invalid() {
                let px = GetPixel(tdc, 1, h / 2);
                if px.0 != 0xFFFF_FFFF {
                    let v = px.0;
                    matte = (
                        (v & 0xff) as u8,
                        ((v >> 8) & 0xff) as u8,
                        ((v >> 16) & 0xff) as u8,
                    );
                }
                let _ = ReleaseDC(tray, tdc);
            }
        }

        let cy = h as f32 / 2.0;
        let r = d_px() as f32 / 2.0;
        let t_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| (d.as_millis() % 100_000) as f32)
            .unwrap_or(0.0);
        // 图标：官方品牌 mark（OpenAI / Anthropic Claude），白色 alpha 蒙版
        let icon_px = badge_px();
        let icons = icons_for(icon_px);
        LIGHTS.with(|lights| {
            let lights = lights.borrow();
            for (i, li) in lights.iter().enumerate() {
                let bx = badge_x(i);
                let by = (h - icon_px) / 2;
                let idx = if li.mark == "claude" { 1 } else { 0 };
                let rgba = &icons[idx];
                for y in 0..icon_px {
                    for x in 0..icon_px {
                        let a = rgba[((y * icon_px + x) * 4 + 3) as usize] as f32 / 255.0;
                        if a <= 0.0 {
                            continue;
                        }
                        let mix = |fg: u8, bg: u8| -> u8 {
                            (fg as f32 * a + bg as f32 * (1.0 - a)).round() as u8
                        };
                        let col = rgb(mix(255, matte.0), mix(255, matte.1), mix(255, matte.2));
                        let brush = CreateSolidBrush(col);
                        let rect = RECT {
                            left: bx + x,
                            top: by + y,
                            right: bx + x + 1,
                            bottom: by + y + 1,
                        };
                        let _ = FillRect(dc, &rect, brush);
                        let _ = DeleteObject(brush);
                    }
                }
            }
        });
        LIGHTS.with(|lights| {
            let lights = lights.borrow();
            for (i, li) in lights.iter().enumerate() {
                let cx = lamp_x(i) as f32;
                let c = li.status.color().0;
                let (cr, cg, cb) = (
                    (c & 0xff) as f32,
                    ((c >> 8) & 0xff) as f32,
                    ((c >> 16) & 0xff) as f32,
                );
                // 动效：绿灯以圆心缩放脉冲（无位移），红灯闪烁，其余静止
                let (r_eff, alpha, glow) = match li.status {
                    Status::Working => {
                        let p = (t_ms % 1600.0) / 1600.0;
                        let base = 0.5 - 0.5 * (p * std::f32::consts::TAU).cos();
                        let overtone = 0.5 - 0.5 * ((p * 2.0 * std::f32::consts::TAU + 0.6).cos());
                        let scale = 1.0 + 0.26 * base + 0.05 * overtone;
                        (r * scale, 1.0, 0.35 * base)
                    }
                    Status::Failed => {
                        let on = ((t_ms / 320.0) as i64) % 2 == 0;
                        (r, if on { 1.0 } else { 0.30 }, 0.0)
                    }
                    _ => (r, 1.0, 0.0),
                };
                let cy_l = cy;
                let pad = 4.0 + if glow > 0.0 { 4.0 } else { 0.0 };
                let x0 = (cx - r_eff - pad).floor() as i32;
                let x1 = (cx + r_eff + pad).ceil() as i32;
                let y0 = (cy_l - r_eff - pad).floor() as i32;
                let y1 = (cy_l + r_eff + pad).ceil() as i32;
                for y in y0..y1 {
                    for x in x0..x1 {
                        let dx = x as f32 + 0.5 - cx;
                        let dy = y as f32 + 0.5 - cy_l;
                        let dist = (dx * dx + dy * dy).sqrt();
                        let core = ((r_eff + 0.5 - dist).clamp(0.0, 1.0)) * alpha;
                        let halo = if glow > 0.0 {
                            ((r_eff + 5.0 - dist).clamp(0.0, 1.0)) * glow
                        } else {
                            0.0
                        };
                        let cov = core.max(halo);
                        if cov <= 0.0 {
                            continue;
                        }
                        let mix = |fg: f32, bg: u8| -> u8 {
                            (fg * cov + bg as f32 * (1.0 - cov))
                                .round()
                                .clamp(0.0, 255.0) as u8
                        };
                        let col = rgb(mix(cr, matte.0), mix(cg, matte.1), mix(cb, matte.2));
                        let brush = CreateSolidBrush(col);
                        let px_rect = RECT {
                            left: x,
                            top: y,
                            right: x + 1,
                            bottom: y + 1,
                        };
                        let _ = FillRect(dc, &px_rect, brush);
                        let _ = DeleteObject(brush);
                    }
                }
            }
        });
    }
    let _ = BitBlt(hdc, 0, 0, w, h, mem, 0, 0, SRCCOPY);
    SelectObject(mem, old_bmp);
    let _ = DeleteObject(bmp);
    let _ = DeleteDC(mem);
    let _ = EndPaint(hwnd, &ps);
}
// ------------------------------------------------------------------ 悬停卡
#[allow(dead_code)]
fn fly_w() -> i32 {
    sc(236)
}
fn fly_h() -> i32 {
    sc(122)
}

#[allow(dead_code)]
unsafe fn flyout(hinstance: windows::Win32::Foundation::HINSTANCE) -> HWND {
    if let Some(h) = FLYOUT.with(|v| v.get()) {
        if !h.is_invalid() {
            return h;
        }
    }
    let class = w!("AgentSignalFlyout");
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(flyout_proc),
        hInstance: hinstance,
        lpszClassName: class,
        ..Default::default()
    };
    let _ = RegisterClassExW(&wc);
    let h = CreateWindowExW(
        WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
        class,
        w!("AgentSignal"),
        WS_POPUP,
        0,
        0,
        fly_w(),
        fly_h(),
        None,
        None,
        hinstance,
        None,
    )
    .unwrap();
    // Windows 11 Fluent：圆角 + 深色标题栏语义 + DWM 阴影（不依赖自绘透明）
    unsafe {
        let corner = 2i32; // DWMWCP_ROUND
        let _ = DwmSetWindowAttribute(
            h,
            DWMWINDOWATTRIBUTE(33),
            &corner as *const i32 as *const _,
            4,
        );
        let dark = i32::from(is_dark_theme());
        let _ = DwmSetWindowAttribute(
            h,
            DWMWINDOWATTRIBUTE(20), // USE_IMMERSIVE_DARK_MODE
            &dark as *const i32 as *const _,
            4,
        );
        let margins = windows::Win32::UI::Controls::MARGINS {
            cxLeftWidth: 1,
            cxRightWidth: 1,
            cyTopHeight: 1,
            cyBottomHeight: 1,
        };
        let _ = DwmExtendFrameIntoClientArea(h, &margins);
    }
    FLYOUT.with(|v| v.set(Some(h)));
    h
}

/// 按字符数粗暴换行（CJK 按 1 个字宽计）
fn wrap_chars(s: &str, max_chars: usize, max_lines: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut cur = String::new();
    let mut count = 0;
    for ch in s.chars() {
        if count >= max_chars {
            lines.push(cur.clone());
            cur.clear();
            count = 0;
            if lines.len() == max_lines {
                break;
            }
        }
        cur.push(ch);
        count += 1;
    }
    if !cur.is_empty() {
        if lines.len() < max_lines {
            lines.push(cur);
        } else if let Some(last) = lines.last_mut() {
            last.pop();
            last.push('…');
        }
    }
    if lines.len() == max_lines && s.chars().count() > max_chars * max_lines {
        if let Some(last) = lines.last_mut() {
            if !last.ends_with('…') {
                last.pop();
                last.push('…');
            }
        }
    }
    lines
}

fn blend_tint(c: COLORREF, ratio: f32) -> COLORREF {
    // 把状态色往白里混，得到浅色 pill 背景
    let v = c.0;
    let (r, g, b) = (v & 0xff, (v >> 8) & 0xff, (v >> 16) & 0xff);
    let mix = |x: u32| ((x as f32 * ratio + 255.0 * (1.0 - ratio)).round() as u32).min(255) as u8;
    rgb(mix(r), mix(g), mix(b))
}

#[allow(dead_code)]
unsafe extern "system" fn flyout_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if msg == WM_PAINT {
        let mut ps = PAINTSTRUCT::default();
        let dc = BeginPaint(hwnd, &mut ps);
        let mut rc = RECT::default();
        let _ = GetClientRect(hwnd, &mut rc);
        let (cw, ch) = (rc.right, rc.bottom);
        SetBkMode(dc, BACKGROUND_MODE(1));
        let dark = is_dark_theme();
        let bg_color = if dark {
            rgb(32, 32, 32)
        } else {
            rgb(243, 243, 243)
        };
        let border_color = if dark {
            rgb(64, 64, 64)
        } else {
            rgb(214, 214, 214)
        };

        // 主题底 + 1px 边
        let bg = CreateSolidBrush(bg_color);
        let o = SelectObject(dc, bg);
        let _ = Rectangle(dc, 0, 0, cw, ch);
        SelectObject(dc, o);
        let _ = DeleteObject(bg);
        let pen = CreatePen(PEN_STYLE(0), 1, border_color);
        let op = SelectObject(dc, pen);
        let ob = SelectObject(dc, GetStockObject(NULL_BRUSH));
        let _ = Rectangle(dc, 0, 0, cw, ch);
        SelectObject(dc, ob);
        SelectObject(dc, op);
        let _ = DeleteObject(pen);

        if PINNED.with(|v| v.get()).is_some() {
            paint_session_list(dc, cw, ch);
            let _ = EndPaint(hwnd, &ps);
            return LRESULT(0);
        }

        if let Some(i) = PINNED.with(|v| v.get()).or_else(|| HOVER.with(|v| v.get())) {
            LIGHTS.with(|lights| {
                let lights = lights.borrow();
                if let Some(li) = lights.get(i) {
                    let pad = sc(12);
                    let f_title = CreateFontW(
                        -sc(12),
                        0,
                        0,
                        0,
                        400,
                        0,
                        0,
                        0,
                        1,
                        0,
                        0,
                        5,
                        0,
                        w!("Microsoft YaHei UI"),
                    );
                    let f_body = CreateFontW(
                        -sc(10),
                        0,
                        0,
                        0,
                        400,
                        0,
                        0,
                        0,
                        1,
                        0,
                        0,
                        5,
                        0,
                        w!("Microsoft YaHei UI"),
                    );
                    let of = SelectObject(dc, f_title);
                    SetTextColor(
                        dc,
                        if dark {
                            rgb(235, 235, 235)
                        } else {
                            rgb(28, 32, 41)
                        },
                    );
                    let title: Vec<u16> = format!("{} · {}", li.provider, li.project)
                        .encode_utf16()
                        .collect();
                    let _ = TextOutW(dc, pad, sc(9), &title);

                    // 状态行：小圆点 + 状态文字（细体）
                    SelectObject(dc, f_body);
                    let dot = CreateSolidBrush(li.status.color());
                    let od = SelectObject(dc, dot);
                    let _ = windows::Win32::Graphics::Gdi::Ellipse(
                        dc,
                        pad,
                        sc(31),
                        pad + sc(7),
                        sc(38),
                    );
                    SelectObject(dc, od);
                    let _ = DeleteObject(dot);
                    SetTextColor(dc, rgb(70, 78, 92));
                    let st: Vec<u16> = li.status.text().encode_utf16().collect();
                    let _ = TextOutW(dc, pad + sc(12), sc(27), &st);

                    SetTextColor(dc, rgb(140, 148, 162));
                    let sess: Vec<u16> = format!("会话 {}", li.session_short)
                        .encode_utf16()
                        .collect();
                    let _ = TextOutW(dc, pad, sc(48), &sess);

                    SetTextColor(dc, rgb(96, 106, 122));
                    let max_px = cw - pad * 2;
                    let mut y = sc(66);
                    for line in wrap_px(dc, &li.evidence, max_px, 2) {
                        let lv: Vec<u16> = line.encode_utf16().collect();
                        let _ = TextOutW(dc, pad, y, &lv);
                        y += sc(15);
                    }

                    SetTextColor(dc, rgb(160, 168, 180));
                    let foot = if li.stale {
                        format!("最近事件 {} · 可能过期", li.ago)
                    } else {
                        format!("最近事件 {}", li.ago)
                    };
                    let fv: Vec<u16> = foot.encode_utf16().collect();
                    let _ = TextOutW(dc, pad, ch - sc(16), &fv);

                    SelectObject(dc, of);
                    let _ = DeleteObject(f_body);
                    let _ = DeleteObject(f_title);
                }
            });
        }
        let _ = EndPaint(hwnd, &ps);
        LRESULT(0)
    } else {
        DefWindowProcW(hwnd, msg, w, l)
    }
}

/// 按像素宽度换行（GDI 实测字宽，CJK 也准确）
fn wrap_px(dc: HDC, s: &str, max_px: i32, max_lines: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut cur = String::new();
    for ch in s.chars() {
        let mut probe = cur.clone();
        probe.push(ch);
        let mut w: Vec<u16> = probe.encode_utf16().collect();
        let mut size = SIZE::default();
        let ok = unsafe { GetTextExtentPoint32W(dc, &w, &mut size) };
        if ok.as_bool() && size.cx > max_px && !cur.is_empty() {
            lines.push(cur.clone());
            cur.clear();
            cur.push(ch);
            if lines.len() == max_lines {
                break;
            }
        } else {
            cur = probe;
        }
    }
    if !cur.is_empty() {
        if lines.len() < max_lines {
            lines.push(cur);
        } else if let Some(last) = lines.last_mut() {
            last.pop();
            last.push('…');
        }
    }
    lines
}
fn ago_text(ms: i64) -> String {
    if ms <= 0 {
        return "时间未知".into();
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    let secs = ((now - ms).max(0)) / 1000;
    if secs < 60 {
        "刚刚".into()
    } else if secs < 3600 {
        format!("{} 分钟前", secs / 60)
    } else {
        format!("{} 小时前", secs / 3600)
    }
}

fn paint_session_list(dc: HDC, cw: i32, ch: i32) {
    SESSIONS.with(|sessions| {
        let sessions = sessions.borrow();
        if sessions.is_empty() {
            return;
        }
        let pad = sc(12);
        let dark = is_dark_theme();
        unsafe {
            let f_small = CreateFontW(
                -sc(12),
                0,
                0,
                0,
                600,
                0,
                0,
                0,
                1,
                0,
                0,
                5,
                0,
                w!("Microsoft YaHei UI"),
            );
            let f_small = CreateFontW(
                -sc(10),
                0,
                0,
                0,
                400,
                0,
                0,
                0,
                1,
                0,
                0,
                5,
                0,
                w!("Microsoft YaHei UI"),
            );
            let f_small = CreateFontW(
                -sc(9),
                0,
                0,
                0,
                400,
                0,
                0,
                0,
                1,
                0,
                0,
                5,
                0,
                w!("Microsoft YaHei UI"),
            );
            let mut order: Vec<usize> = (0..sessions.len()).collect();
            order.sort_by_key(|i| std::cmp::Reverse(agg_rank(&sessions[*i].status)));
            let shown = order.len().min(((ch - sc(40)) / sc(40)).max(1) as usize);

            let of = SelectObject(dc, f_small);
            SetTextColor(
                dc,
                if dark {
                    rgb(235, 235, 235)
                } else {
                    rgb(28, 32, 41)
                },
            );
            let head: Vec<u16> = format!("Agent 会话 · {}", shown).encode_utf16().collect();
            let _ = TextOutW(dc, pad, sc(8), &head);

            let _ = SelectObject(dc, f_small);
            let mut y = sc(32);
            for &idx in order.iter().take(shown) {
                let s = &sessions[idx];
                let dot = CreateSolidBrush(Status::from(s.status).color());
                let od = SelectObject(dc, dot);
                let _ = windows::Win32::Graphics::Gdi::Ellipse(
                    dc,
                    pad,
                    y + sc(3),
                    pad + sc(8),
                    y + sc(11),
                );
                SelectObject(dc, od);
                let _ = DeleteObject(dot);

                SetTextColor(
                    dc,
                    if dark {
                        rgb(235, 235, 235)
                    } else {
                        rgb(28, 32, 41)
                    },
                );
                let project = std::path::Path::new(&s.cwd)
                    .file_name()
                    .and_then(|x| x.to_str())
                    .unwrap_or("session");
                let title: Vec<u16> = format!("{:?} · {}", s.provider, project)
                    .encode_utf16()
                    .collect();
                let _ = TextOutW(dc, pad + sc(14), y, &title);

                let _ = SelectObject(dc, f_small);
                SetTextColor(dc, rgb(110, 118, 132));
                let sub: Vec<u16> = format!(
                    "{} · 最近 {}",
                    Status::from(s.status).text(),
                    ago_text(s.updated_ms)
                )
                .encode_utf16()
                .collect();
                let _ = TextOutW(dc, pad + sc(14), y + sc(17), &sub);
                let _ = SelectObject(dc, f_small);
                y += sc(40);
            }
            SelectObject(dc, of);
            let _ = DeleteObject(f_small);
            let _ = DeleteObject(f_small);
            let _ = DeleteObject(f_small);
        }
    });
}

fn is_dark_theme() -> bool {
    if let Ok(v) = std::env::var("LAMA_THEME") {
        if v.eq_ignore_ascii_case("light") {
            return false;
        }
        if v.eq_ignore_ascii_case("dark") {
            return true;
        }
    }
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
    unsafe {
        let mut value: u32 = 1;
        let mut size: u32 = std::mem::size_of::<u32>() as u32;
        let ok = RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut value as *mut u32 as *mut _),
            Some(&mut size),
        );
        ok.is_ok() && value == 0
    }
}

fn show_flyout(parent: HWND, lamp: usize) {
    unsafe {
        let hinst = GetModuleHandleW(None).unwrap();
        let h = flyout(hinst.into());
        let pinned = PINNED.with(|v| v.get()).is_some();
        let (fw, fh) = if pinned {
            let n = SESSIONS.with(|s| s.borrow().len()).clamp(1, 8);
            (sc(300), sc(36) + n as i32 * sc(44) + sc(16))
        } else {
            (fly_w(), fly_h())
        };
        let mut pr = RECT::default();
        let _ = GetWindowRect(parent, &mut pr);
        let mut x = pr.left + lamp_x(lamp) - fw / 2;
        let mut y = pr.top - fh - 6;
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(MonitorFromWindow(parent, Default::default()), &mut mi).as_bool() {
            x = x.max(mi.rcWork.left + 4).min(mi.rcWork.right - fw - 4);
            y = y.max(mi.rcWork.top + 4);
        }
        let _ = SetWindowPos(h, HWND_TOPMOST, x, y, fw, fh, SWP_NOACTIVATE);
        let _ = ShowWindow(h, SW_SHOWDEFAULT);
        let _ = InvalidateRect(h, None, true);
    }
}

fn hide_flyout() {
    if let Some(h) = FLYOUT.with(|v| v.get()) {
        unsafe {
            let _ = ShowWindow(h, SW_HIDE);
        }
    }
}
// ------------------------------------------------------------------ 菜单
fn open_menu(hwnd: HWND, x: i32, y: i32, lamp: usize) {
    unsafe {
        PINNED.with(|p| p.set(None));
        HOVER.with(|p| p.set(None));
        hide_flyout();
        let Ok(menu) = CreatePopupMenu() else { return };
        let f = MENU_ITEM_FLAGS(MF_BYPOSITION.0 | MF_STRING.0);
        let _ = InsertMenuW(menu, 0, f, 1, w!("打开项目目录"));
        let _ = InsertMenuW(menu, 1, f, 2, w!("复制会话 ID"));
        let _ = InsertMenuW(menu, 2, f, 3, w!("打开日志"));
        let _ = InsertMenuW(menu, 3, f, 4, w!("隐藏此灯（仅界面）"));
        let _ = InsertMenuW(menu, 4, MENU_ITEM_FLAGS(MF_SEPARATOR.0), 0, None);
        let _ = InsertMenuW(menu, 5, f, 5, w!("设置…"));
        let _ = InsertMenuW(menu, 6, f, 6, w!("退出 AgentSignal"));
        let r = TrackPopupMenu(
            menu,
            TPM_LEFTALIGN | TPM_RIGHTBUTTON | TPM_RETURNCMD,
            x,
            y,
            0,
            hwnd,
            None,
        );
        let _ = DestroyMenu(menu);
        match r.0 {
            4 => {
                let n = LIGHTS.with(|l| {
                    let mut v = l.borrow_mut();
                    if lamp < v.len() {
                        v.remove(lamp);
                    }
                    v.len()
                });
                if n == 0 {
                    QUITTING.with(|q| q.set(true));
                    let _ = DestroyWindow(hwnd);
                } else {
                    reposition(hwnd);
                }
            }
            6 => {
                QUITTING.with(|q| q.set(true));
                let _ = DestroyWindow(hwnd);
            }
            _ => {}
        }
    }
}

// ------------------------------------------------------------------ 托盘
fn install_tray(hwnd: HWND) {
    unsafe {
        let mut nid = NOTIFYICONDATAW::default();
        nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = 1;
        nid.uFlags = NIF_MESSAGE;
        nid.uCallbackMessage = WM_APP + 1;
        let tip: Vec<u16> = "AgentSignal · 本机 Agent 状态".encode_utf16().collect();
        for (i, c) in tip.iter().take(127).enumerate() {
            nid.szTip[i] = *c;
        }
        let _ = Shell_NotifyIconW(NIM_ADD, &nid);
    }
}

// ------------------------------------------------------------------ 窗口过程
fn lamp_at(x: i32) -> Option<usize> {
    LIGHTS.with(|l| {
        let v = l.borrow();
        (0..v.len()).find(|&i| (x - lamp_x(i)).abs() <= d_px() / 2 + 4)
    })
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            paint(hwnd);
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_MOUSEACTIVATE => LRESULT(3), // MA_NOACTIVATE
        WM_MOUSEMOVE => {
            let x = (l.0 & 0xffff) as i16 as i32;
            let hit = lamp_at(x);
            if HOVER.with(|v| v.get()) != hit {
                HOVER.with(|v| v.set(hit));
                match hit {
                    Some(i) => show_flyout(hwnd, i),
                    None => hide_flyout(),
                }
                let _ = InvalidateRect(hwnd, None, true);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let x = (l.0 & 0xffff) as i16 as i32;
            if let Some(i) = lamp_at(x) {
                if PINNED.with(|v| v.get()) == Some(i) {
                    PINNED.with(|v| v.set(None));
                    HOVER.with(|v| v.set(None));
                    hide_flyout();
                } else {
                    PINNED.with(|v| v.set(Some(i)));
                    show_flyout(hwnd, i);
                }
            }
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            let x = (l.0 & 0xffff) as i16 as i32;
            let y = ((l.0 >> 16) & 0xffff) as i16 as i32;
            let mut pr = RECT::default();
            let _ = GetWindowRect(hwnd, &mut pr);
            let lamp = lamp_at(x).unwrap_or(0);
            open_menu(hwnd, pr.left + x, pr.top + y, lamp);
            LRESULT(0)
        }
        msg if msg == WM_APP + 5 => {
            let _ = windows::Win32::Graphics::Gdi::RedrawWindow(
                hwnd,
                None,
                None,
                windows::Win32::Graphics::Gdi::RDW_INVALIDATE
                    | windows::Win32::Graphics::Gdi::RDW_UPDATENOW,
            );
            LRESULT(0)
        }
        WM_TIMER => {
            if w.0 == 2 {
                let _ = windows::Win32::Graphics::Gdi::RedrawWindow(
                    hwnd,
                    None,
                    None,
                    windows::Win32::Graphics::Gdi::RDW_INVALIDATE
                        | windows::Win32::Graphics::Gdi::RDW_UPDATENOW,
                );
                return LRESULT(0);
            }
            if !IsWindow(hwnd).as_bool() {
                return LRESULT(0);
            }
            if refresh_from_watch() {
                let _ = InvalidateRect(hwnd, None, true);
            }
            // 鼠标离开灯条/卡片 → 自动收起（防止卡片卡在屏幕上）
            {
                let p = cursor_point();
                let mut sr = RECT::default();
                let _ = GetWindowRect(hwnd, &mut sr);
                let over_strip = p.x >= sr.left - 2
                    && p.x <= sr.right + 2
                    && p.y >= sr.top - 2
                    && p.y <= sr.bottom + 2;
                let mut over_tip = false;
                if let Some(t) = FLYOUT.with(|v| v.get()) {
                    if !t.is_invalid() {
                        let mut tr = RECT::default();
                        if GetWindowRect(t, &mut tr).is_ok() {
                            over_tip = p.x >= tr.left
                                && p.x <= tr.right
                                && p.y >= tr.top
                                && p.y <= tr.bottom;
                        }
                    }
                }
                if !over_strip && !over_tip {
                    hide_flyout();
                    PINNED.with(|v| v.set(None));
                    HOVER.with(|v| v.set(None));
                }
            }
            let want_hide = foreground_fullscreen()
                || taskbar_autohide() && {
                    let p = cursor_point();
                    taskbar_rect()
                        .map(|t| {
                            !(p.x >= t.left - 2
                                && p.x <= t.right + 2
                                && p.y >= t.top - pill_h() - 6)
                        })
                        .unwrap_or(true)
                };
            let hidden = HIDDEN.with(|v| v.get());
            if want_hide != hidden {
                HIDDEN.with(|v| v.set(want_hide));
                if want_hide {
                    let _ = ShowWindow(hwnd, SW_HIDE);
                    hide_flyout();
                } else {
                    let _ = ShowWindow(hwnd, SW_SHOWDEFAULT);
                    reposition(hwnd);
                }
            }
            LRESULT(0)
        }
        WM_DISPLAYCHANGE | WM_DPICHANGED => {
            reposition(hwnd);
            LRESULT(0)
        }
        WM_CLOSE => {
            QUITTING.with(|q| q.set(true));
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            if QUITTING.with(|q| q.get()) {
                PostQuitMessage(0);
            }
            LRESULT(0)
        }
        _ => {
            let tc = TASKBAR_MSG.with(|v| v.get());
            if tc != 0 && msg == tc {
                // Explorer 重启：重新贴附/重建
                if MAIN.with(|m| m.get().map(|h| IsWindow(h).as_bool()).unwrap_or(false)) {
                    reposition(hwnd);
                } else {
                    let nh = create_main_window();
                    MAIN.with(|m| m.set(Some(nh)));
                    let _ = SetTimer(nh, 1, 400, None);
                    reposition(nh);
                }
                return LRESULT(0);
            }
            DefWindowProcW(hwnd, msg, w, l)
        }
    }
}

fn create_main_window() -> HWND {
    unsafe {
        let hinst = GetModuleHandleW(None).unwrap();
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            w!("AgentSignalTaskbar"),
            w!("AgentSignal"),
            WS_POPUP,
            0,
            0,
            200,
            30,
            None,
            None,
            hinst,
            None,
        )
        .unwrap();
        let _ = SetLayeredWindowAttributes(hwnd, COLORKEY, 0, LWA_COLORKEY);
        hwnd
    }
}

fn main() {
    unsafe {
        let _ =
            SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT(-4isize as *mut core::ffi::c_void));
        TASKBAR_MSG.with(|v| v.set(RegisterWindowMessageW(w!("TaskbarCreated"))));

        let hinst = GetModuleHandleW(None).unwrap();
        let class = w!("AgentSignalTaskbar");
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wnd_proc),
            hInstance: hinst.into(),
            lpszClassName: class,
            ..Default::default()
        };
        RegisterClassExW(&wc);

        let hwnd = create_main_window();
        MAIN.with(|m| m.set(Some(hwnd)));
        // TrafficMonitor 顺序：创建时带 layered → 直接 SetParent 到 Shell_TrayWnd（实测可行）
        if let Ok(tray) = FindWindowW(w!("Shell_TrayWnd"), None) {
            if !tray.is_invalid() && SetParent(hwnd, tray).is_ok() {
                PARENTED.with(|p| p.set(true));
                eprintln!("[P0] 已嵌入 Shell_TrayWnd（SetParent 成功）");
            } else {
                eprintln!("[P0] SetParent 未成功，使用贴附条降级");
            }
        }

        match taskbar_rect() {
            Some(t) => {
                eprintln!(
                    "[P0] 任务栏 L{} T{} R{} B{} (h={}) autohide={}",
                    t.left,
                    t.top,
                    t.right,
                    t.bottom,
                    t.bottom - t.top,
                    taskbar_autohide()
                );
                eprintln!(
                    "[P0] 贴附策略：{}",
                    if PARENTED.with(|p| p.get()) {
                        "任务栏子窗口（已嵌入）"
                    } else {
                        "任务栏上方贴附条（降级）"
                    }
                );
                reposition(hwnd);
            }
            None => {
                eprintln!("[P0] 未找到任务栏 → 仅托盘");
                reposition(hwnd);
            }
        }
        install_tray(hwnd);
        hookpipe::spawn();
        let interval = std::env::var("LAMA_TIMER_MS")
            .ok()
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(500);
        let _ = SetTimer(hwnd, 1, interval, None);
        // 独立动画线程：40ms 发一次重绘消息，避免定时器被消息循环饿死
        {
            let hwnd_copy = hwnd.0 as isize;
            std::thread::spawn(move || loop {
                std::thread::sleep(std::time::Duration::from_millis(100));
                unsafe {
                    let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                        HWND(hwnd_copy as *mut _),
                        WM_APP + 5,
                        WPARAM(0),
                        LPARAM(0),
                    );
                }
            });
        }

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = IsDialogMessageW(hwnd, &mut msg);
            let _ = TranslateMessage(&msg);
            let _ = DispatchMessageW(&msg);
        }
    }
}

#[cfg(test)]
mod agg_tests {
    use super::*;

    #[test]
    fn aggregation_prioritizes_actionable_states() {
        use UserStatus::*;
        assert_eq!(aggregate_worst(&[Working, WaitingUser]), WaitingUser);
        assert_eq!(aggregate_worst(&[Working, Failed]), Failed);
        assert_eq!(aggregate_worst(&[WaitingUser, Failed]), Failed);
        assert_eq!(aggregate_worst(&[Idle, Unknown]), Idle);
        assert_eq!(aggregate_worst(&[]), Unknown);
    }
}
