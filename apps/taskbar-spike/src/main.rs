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

use windows::{
    core::{w, PCWSTR},
    Win32::{
        Foundation::{BOOL, COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::Gdi::{
            BeginPaint, CreateFontW, CreatePen, CreateRoundRectRgn, CreateSolidBrush, DeleteObject,
            EndPaint, ExtTextOutW, FillRect, GetMonitorInfoW, GetStockObject, InvalidateRect,
            MonitorFromWindow, SelectObject, SetBkMode, SetTextColor, SetWindowRgn, TextOutW,
            BACKGROUND_MODE, ETO_CLIPPED, MONITORINFO, NULL_BRUSH, PAINTSTRUCT, PEN_STYLE,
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
                GetWindowRect, InsertMenuW, IsDialogMessageW, IsWindow, PostQuitMessage,
                RegisterClassExW, RegisterWindowMessageW, SetLayeredWindowAttributes, SetParent,
                SetTimer, SetWindowPos, ShowWindow, TrackPopupMenu, TranslateMessage, HWND_TOP,
                HWND_TOPMOST, LWA_COLORKEY, MENU_ITEM_FLAGS, MF_BYPOSITION, MF_SEPARATOR,
                MF_STRING, MSG, SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_HIDE, SW_SHOWDEFAULT,
                TPM_LEFTALIGN, TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_APP, WM_CLOSE, WM_DESTROY,
                WM_DISPLAYCHANGE, WM_DPICHANGED, WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE,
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
}

struct Light {
    provider: &'static str,
    project: &'static str,
    session_short: &'static str,
    status: Status,
    evidence: &'static str,
    ago: &'static str,
    stale: bool,
}

fn seed_lights() -> Vec<Light> {
    vec![
        Light {
            provider: "Codex",
            project: "signal-ui",
            session_short: "3f8a…20e1",
            status: Status::Working,
            evidence: "Hook + Transcript：当前回合工具开始事件",
            ago: "刚刚",
            stale: false,
        },
        Light {
            provider: "Claude",
            project: "knowledge-base",
            session_short: "5b9e…a307",
            status: Status::Waiting,
            evidence: "Hook PermissionRequest：已确认等待人工处理",
            ago: "2 分钟前",
            stale: false,
        },
        Light {
            provider: "Codex",
            project: "payment-api",
            session_short: "9a41…c8b0",
            status: Status::Failed,
            evidence: "Hook TurnFailed：当前回合以明确错误终止",
            ago: "1 分钟前",
            stale: false,
        },
        Light {
            provider: "Codex",
            project: "agent-core",
            session_short: "874b…10d5",
            status: Status::Idle,
            evidence: "Transcript TurnFinished：回合已明确结束",
            ago: "7 分钟前",
            stale: false,
        },
        Light {
            provider: "Claude",
            project: "docs-site",
            session_short: "c02d…77f4",
            status: Status::Unknown,
            evidence: "证据过期：来源冲突，暂不可判定",
            ago: "5 分钟前",
            stale: true,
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
    sc(16)
}
fn pad_px() -> i32 {
    sc(12)
}
fn pill_h() -> i32 {
    sc(30)
}

fn label_px() -> i32 {
    sc(92)
}
fn seg_px() -> i32 {
    d_px() + sc(6) + label_px()
}
fn short_label(s: &str) -> String {
    // 优先取 "-" 前的项目短名（signal-ui → signal），过长再截断
    let base = s.split(['-', '_']).next().unwrap_or(s);
    if base.chars().count() > 9 {
        let cut = base
            .char_indices()
            .nth(8)
            .map(|(i, _)| i)
            .unwrap_or(base.len());
        format!("{}…", &base[..cut])
    } else {
        base.to_string()
    }
}

fn lamp_x(i: usize) -> i32 {
    pad_px() + (i as i32) * seg_px() + d_px() / 2
}
fn window_w(n: usize) -> i32 {
    pad_px() * 2 + (n.max(1) as i32) * seg_px() - sc(10)
}
fn set_scale_from_taskbar_h(h: i32) {
    let pct = ((h as f32 / 48.0) * 100.0).round() as i32;
    SCALE.with(|s| s.set(pct.clamp(100, 250)));
}

thread_local! {
    static LIGHTS: std::cell::RefCell<Vec<Light>> = std::cell::RefCell::new(seed_lights());
    static HOVER: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
    static PINNED: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
    static FLYOUT: std::cell::Cell<Option<HWND>> = const { std::cell::Cell::new(None) };
    static MAIN: std::cell::Cell<Option<HWND>> = const { std::cell::Cell::new(None) };
    static TASKBAR_MSG: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    static HIDDEN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static QUITTING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static PARENTED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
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
            SetWindowRgn(
                hwnd,
                CreateRoundRectRgn(0, 0, w + 1, h + 1, 14, 14),
                BOOL(1),
            );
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
            SetWindowRgn(
                hwnd,
                CreateRoundRectRgn(0, 0, w + 1, ph + 1, 14, 14),
                BOOL(1),
            );
        }
        let _ = InvalidateRect(hwnd, None, true);
    }
}
// ------------------------------------------------------------------ 绘制
// ------------------------------------------------------------------ 绘制
/// 胶囊底色（加深描边 + 高光线 + 圆点高光 + Provider 标签）
unsafe fn paint(hwnd: HWND) {
    let mut ps = PAINTSTRUCT::default();
    let dc = BeginPaint(hwnd, &mut ps);
    let mut rc = RECT::default();
    let _ = GetClientRect(hwnd, &mut rc);
    let (w, h) = (rc.right, rc.bottom);
    if w > 0 && h > 0 {
        let radius = sc(16);

        // --- 胶囊底 ---
        let bg = CreateSolidBrush(rgb(28, 32, 41));
        let o = SelectObject(dc, bg);
        let _ = windows::Win32::Graphics::Gdi::RoundRect(dc, 0, 0, w, h, radius, radius);
        SelectObject(dc, o);
        let _ = DeleteObject(bg);

        // --- 描边（1px）---
        let pen = CreatePen(PEN_STYLE(0), 1, rgb(62, 70, 88));
        let old_pen = SelectObject(dc, pen);
        let nil_brush = GetStockObject(NULL_BRUSH);
        let old_brush = SelectObject(dc, nil_brush);
        let _ = windows::Win32::Graphics::Gdi::RoundRect(dc, 0, 0, w, h, radius, radius);
        SelectObject(dc, old_brush);
        SelectObject(dc, old_pen);
        let _ = DeleteObject(pen);

        // --- 顶部高光 ---
        let gloss = CreateSolidBrush(rgb(72, 80, 100));
        let line = RECT {
            left: sc(14),
            top: 1,
            right: w - sc(14),
            bottom: 2,
        };
        let _ = FillRect(dc, &line, gloss);
        let _ = DeleteObject(gloss);

        // --- 标签字体 ---
        let font = CreateFontW(
            -sc(11),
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
        let old_font = SelectObject(dc, font);
        SetBkMode(dc, BACKGROUND_MODE(1)); // TRANSPARENT

        let cy = h / 2;
        let r = d_px() / 2;
        let hover = HOVER.with(|v| v.get());
        let pinned = PINNED.with(|v| v.get());

        LIGHTS.with(|lights| {
            let lights = lights.borrow();
            for (i, li) in lights.iter().enumerate() {
                let x = lamp_x(i);

                // --- 分隔线（放在本段右侧，不压住文字）---
                if i > 0 {
                    let sep = CreateSolidBrush(rgb(52, 58, 72));
                    let sx = pad_px() + (i as i32) * seg_px() - sc(6);
                    let vrect = RECT {
                        left: sx,
                        top: sc(10),
                        right: sx + 1,
                        bottom: h - sc(10),
                    };
                    let _ = FillRect(dc, &vrect, sep);
                    let _ = DeleteObject(sep);
                }

                // --- 悬停/固定白环 ---
                if hover == Some(i) || pinned == Some(i) {
                    // 空心白环（描边 2px），不遮盖灯本身
                    let ring_pen = CreatePen(PEN_STYLE(0), 2, rgb(255, 255, 255));
                    let op = SelectObject(dc, ring_pen);
                    let ob = SelectObject(dc, GetStockObject(NULL_BRUSH));
                    let _ = windows::Win32::Graphics::Gdi::Ellipse(
                        dc,
                        x - r - 4,
                        cy - r - 4,
                        x + r + 4,
                        cy + r + 4,
                    );
                    SelectObject(dc, ob);
                    SelectObject(dc, op);
                    let _ = DeleteObject(ring_pen);
                }

                // --- 灯：暗环 → 状态色 → 高光点 ---
                let dark = CreateSolidBrush(rgb(10, 12, 16));
                let o = SelectObject(dc, dark);
                let _ = windows::Win32::Graphics::Gdi::Ellipse(
                    dc,
                    x - r - 1,
                    cy - r - 1,
                    x + r + 1,
                    cy + r + 1,
                );
                SelectObject(dc, o);
                let _ = DeleteObject(dark);

                let c = li.status.color().0;
                let (cr, cg, cb) = (c & 0xff, (c >> 8) & 0xff, (c >> 16) & 0xff);
                let brush = CreateSolidBrush(rgb(cr as u8, cg as u8, cb as u8));
                let o = SelectObject(dc, brush);
                let _ = windows::Win32::Graphics::Gdi::Ellipse(dc, x - r, cy - r, x + r, cy + r);
                SelectObject(dc, o);
                let _ = DeleteObject(brush);

                // 高光小点（左上）
                let hi = CreateSolidBrush(rgb(
                    ((cr as u32 + 255) / 2) as u8,
                    ((cg as u32 + 255) / 2) as u8,
                    ((cb as u32 + 255) / 2) as u8,
                ));
                let o = SelectObject(dc, hi);
                let hr = (r / 3).max(2);
                let _ = windows::Win32::Graphics::Gdi::Ellipse(
                    dc,
                    x - r / 2,
                    cy - r / 2 - hr,
                    x - r / 2 + hr,
                    cy - r / 2 + hr,
                );
                SelectObject(dc, o);
                let _ = DeleteObject(hi);

                if li.status.unknown() {
                    SetTextColor(dc, rgb(255, 255, 255));
                    let q: Vec<u16> = "?".encode_utf16().collect();
                    let ty = cy - sc(11);
                    let _ = TextOutW(dc, x - sc(4), ty, &q);
                }

                // --- Provider 标签（阴影 + 主色）---
                let label = short_label(li.project);
                let lv: Vec<u16> = label.encode_utf16().collect();
                let tx = x + r + sc(8);
                let ty = cy - sc(11);
                let clip = RECT {
                    left: tx,
                    top: sc(2),
                    right: tx + label_px() - sc(12),
                    bottom: h - sc(2),
                };
                SetTextColor(dc, rgb(12, 14, 18));
                let _ = ExtTextOutW(
                    dc,
                    tx,
                    ty + 1,
                    ETO_CLIPPED,
                    Some(&clip),
                    PCWSTR(lv.as_ptr()),
                    lv.len() as u32,
                    None,
                );
                SetTextColor(dc, rgb(212, 218, 228));
                let _ = ExtTextOutW(
                    dc,
                    tx,
                    ty,
                    ETO_CLIPPED,
                    Some(&clip),
                    PCWSTR(lv.as_ptr()),
                    lv.len() as u32,
                    None,
                );
            }
        });

        SelectObject(dc, old_font);
        let _ = DeleteObject(font);
    }
    let _ = EndPaint(hwnd, &ps);
}
// ------------------------------------------------------------------ 悬停卡
fn fly_w() -> i32 {
    sc(340)
}
fn fly_h() -> i32 {
    sc(168)
}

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

unsafe extern "system" fn flyout_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if msg == WM_PAINT {
        let mut ps = PAINTSTRUCT::default();
        let dc = BeginPaint(hwnd, &mut ps);
        let mut rc = RECT::default();
        let _ = GetClientRect(hwnd, &mut rc);
        let (cw, ch) = (rc.right, rc.bottom);
        SetBkMode(dc, BACKGROUND_MODE(1));

        // 卡片底 + 1px 描边
        let bg = CreateSolidBrush(rgb(255, 255, 255));
        let o = SelectObject(dc, bg);
        let _ = windows::Win32::Graphics::Gdi::RoundRect(dc, 0, 0, cw, ch, 16, 16);
        SelectObject(dc, o);
        let _ = DeleteObject(bg);
        let pen = CreatePen(PEN_STYLE(0), 1, rgb(226, 231, 238));
        let old_pen = SelectObject(dc, pen);
        let nil = GetStockObject(NULL_BRUSH);
        let old_br = SelectObject(dc, nil);
        let _ = windows::Win32::Graphics::Gdi::RoundRect(dc, 0, 0, cw, ch, 16, 16);
        SelectObject(dc, old_br);
        SelectObject(dc, old_pen);
        let _ = DeleteObject(pen);

        if let Some(i) = PINNED.with(|v| v.get()).or_else(|| HOVER.with(|v| v.get())) {
            LIGHTS.with(|lights| {
                let lights = lights.borrow();
                if let Some(li) = lights.get(i) {
                    let pad = sc(18);
                    // 左侧状态色竖条
                    let accent = CreateSolidBrush(li.status.color());
                    let bar = RECT {
                        left: sc(8),
                        top: sc(14),
                        right: sc(8) + sc(3),
                        bottom: ch - sc(14),
                    };
                    let _ = FillRect(dc, &bar, accent);
                    let _ = DeleteObject(accent);

                    // 标题（粗体 15）
                    let f_title = CreateFontW(
                        -sc(15),
                        0,
                        0,
                        0,
                        700,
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
                    SetTextColor(dc, rgb(28, 32, 41));
                    let title: Vec<u16> = format!("{}  ·  {}", li.provider, li.project)
                        .encode_utf16()
                        .collect();
                    let _ = TextOutW(dc, pad, sc(12), &title);

                    // 状态 pill（浅色底 + 状态点 + 文字）
                    let pill_h = sc(22);
                    let pill_w = sc(16) + sc(10) + sc(9) * li.status.text().chars().count() as i32;
                    let tint = CreateSolidBrush(blend_tint(li.status.color(), 0.14));
                    let o = SelectObject(dc, tint);
                    let _ = windows::Win32::Graphics::Gdi::RoundRect(
                        dc,
                        pad,
                        sc(36),
                        pad + pill_w,
                        sc(36) + pill_h,
                        pill_h,
                        pill_h,
                    );
                    SelectObject(dc, o);
                    let _ = DeleteObject(tint);
                    let dot = CreateSolidBrush(li.status.color());
                    let o = SelectObject(dc, dot);
                    let _ = windows::Win32::Graphics::Gdi::Ellipse(
                        dc,
                        pad + sc(6),
                        sc(43),
                        pad + sc(14),
                        sc(51),
                    );
                    SelectObject(dc, o);
                    let _ = DeleteObject(dot);

                    // 正文（常规 12.5）
                    let f_body = CreateFontW(
                        -sc(13),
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
                    SelectObject(dc, f_body);
                    SetTextColor(dc, rgb(32, 37, 46));
                    let st: Vec<u16> = li.status.text().encode_utf16().collect();
                    let _ = TextOutW(dc, pad + sc(18), sc(40), &st);

                    SetTextColor(dc, rgb(112, 121, 134));
                    let sess: Vec<u16> = format!(
                        "会话 {} · 来源 {}",
                        li.session_short,
                        li.evidence.split('：').next().unwrap_or("Hook")
                    )
                    .encode_utf16()
                    .collect();
                    let _ = TextOutW(dc, pad, sc(66), &sess);

                    SetTextColor(dc, rgb(72, 82, 98));
                    let max_chars = ((cw - pad * 2) / sc(13)).max(10) as usize;
                    let mut y = sc(86);
                    for line in wrap_chars(li.evidence, max_chars, 2) {
                        let lv: Vec<u16> = line.encode_utf16().collect();
                        let _ = TextOutW(dc, pad, y, &lv);
                        y += sc(19);
                    }

                    // 分隔线 + 页脚（11）
                    let sep = CreateSolidBrush(rgb(236, 240, 245));
                    let line = RECT {
                        left: pad,
                        top: y + sc(6),
                        right: cw - pad,
                        bottom: y + sc(6) + 1,
                    };
                    let _ = FillRect(dc, &line, sep);
                    let _ = DeleteObject(sep);
                    let f_foot = CreateFontW(
                        -sc(11),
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
                    SelectObject(dc, f_foot);
                    SetTextColor(dc, rgb(140, 148, 162));
                    let mut foot = format!("最近事件 {}", li.ago);
                    if li.stale {
                        foot.push_str(" · 可能过期");
                    }
                    let fv: Vec<u16> = foot.encode_utf16().collect();
                    let _ = TextOutW(dc, pad, ch - sc(26), &fv);

                    SelectObject(dc, of);
                    let _ = DeleteObject(f_foot);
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
fn show_flyout(parent: HWND, lamp: usize) {
    unsafe {
        let hinst = GetModuleHandleW(None).unwrap();
        let h = flyout(hinst.into());
        let mut pr = RECT::default();
        let _ = GetWindowRect(parent, &mut pr);
        let mut x = pr.left + lamp_x(lamp) - fly_w() / 2;
        let y = pr.top - fly_h() - 8;
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(MonitorFromWindow(parent, Default::default()), &mut mi).as_bool() {
            x = x.max(mi.rcWork.left + 8).min(mi.rcWork.right - fly_w() - 8);
        }
        let _ = SetWindowPos(h, HWND_TOPMOST, x, y, fly_w(), fly_h(), SWP_NOACTIVATE);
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
        WM_MOUSEACTIVATE => LRESULT(3), // MA_NOACTIVATE
        WM_MOUSEMOVE => {
            let x = (l.0 & 0xffff) as i16 as i32;
            let hit = lamp_at(x);
            if HOVER.with(|v| v.get()) != hit {
                HOVER.with(|v| v.set(hit));
                match hit {
                    Some(i) => show_flyout(hwnd, i),
                    None => {
                        if PINNED.with(|p| p.get()).is_none() {
                            hide_flyout()
                        }
                    }
                }
                let _ = InvalidateRect(hwnd, None, true);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let x = (l.0 & 0xffff) as i16 as i32;
            if let Some(i) = lamp_at(x) {
                PINNED.with(|p| p.set(Some(i)));
                show_flyout(hwnd, i);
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
        WM_TIMER => {
            if !IsWindow(hwnd).as_bool() {
                return LRESULT(0);
            }
            let mut want_hide = foreground_fullscreen();
            if !want_hide {
                if let Some(t) = taskbar_rect() {
                    if taskbar_autohide() {
                        let p = cursor_point();
                        let over =
                            p.x >= t.left - 2 && p.x <= t.right + 2 && p.y >= t.top - pill_h() - 6;
                        if !over && PINNED.with(|v| v.get()).is_none() {
                            want_hide = true;
                        }
                    }
                } else {
                    want_hide = true;
                }
            }
            if want_hide && !HIDDEN.with(|v| v.get()) {
                let _ = ShowWindow(hwnd, SW_HIDE);
                hide_flyout();
                HIDDEN.with(|v| v.set(true));
            } else if !want_hide && HIDDEN.with(|v| v.get()) {
                HIDDEN.with(|v| v.set(false));
                reposition(hwnd);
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
        let _ = SetTimer(hwnd, 1, 400, None);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = IsDialogMessageW(hwnd, &mut msg);
            let _ = TranslateMessage(&msg);
            let _ = DispatchMessageW(&msg);
        }
    }
}
