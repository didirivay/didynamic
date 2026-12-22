use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMNCRP_DISABLED, DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE,
    DWMWA_NCRENDERING_POLICY, DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_WINDOW_CORNER_PREFERENCE,
    DWMSBT_NONE, DWMWCP_DONOTROUND,
};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTOPRIMARY,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetCursorPos, GetForegroundWindow, GetWindowLongW, GetWindowRect,
    IsWindowVisible, SetWindowLongW, SetWindowPos, GWL_EXSTYLE, GWL_STYLE, STYLESTRUCT,
    SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, WINDOWPOS,
    WM_NCACTIVATE, WM_NCPAINT, WM_STYLECHANGING, WM_WINDOWPOSCHANGING, WS_BORDER, WS_CAPTION,
    WS_DLGFRAME, WS_EX_APPWINDOW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_MAXIMIZEBOX,
    WS_MINIMIZEBOX, WS_SYSMENU, WS_THICKFRAME,
};

static ACTIVATION_ALLOWED: AtomicBool = AtomicBool::new(false);
const OVERLAY_SUBCLASS_ID: usize = 0x15_1A_4D;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DockEdge {
    Top,
    Bottom,
    Left,
    Right,
}

impl DockEdge {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Top => "top",
            Self::Bottom => "bottom",
            Self::Left => "left",
            Self::Right => "right",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "bottom" | "bawah" => Self::Bottom,
            "left" | "kiri" => Self::Left,
            "right" | "kanan" => Self::Right,
            _ => Self::Top,
        }
    }
}

impl Default for DockEdge {
    fn default() -> Self {
        Self::Top
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum IslandStyle {
    Notch,
    Pill,
}

impl IslandStyle {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Notch => "notch",
            Self::Pill => "pill",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "notch" | "dynamic" => Self::Notch,
            _ => Self::Pill,
        }
    }
}

impl Default for IslandStyle {
    fn default() -> Self {
        Self::Pill
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PhysicalRect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

#[derive(Debug, Clone, Copy)]
pub struct MonitorBounds {
    pub monitor: PhysicalRect,
    pub work_area: PhysicalRect,
    pub scale_factor: f64,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct DipHitRect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// Generous invisible overlay canvas so drop shadows, album glow, and concave
/// notch ears never clip. Because the window is subclassed frameless + click-through
/// outside `DipHitRect`, the surrounding transparent canvas is 100% invisible.
pub fn compute_canvas_rect(
    edge: DockEdge,
    _style: IslandStyle,
    bounds: MonitorBounds,
) -> PhysicalRect {
    let scale = bounds.scale_factor.clamp(1.0, 4.0);
    let (dip_w, dip_h) = match edge {
        DockEdge::Top | DockEdge::Bottom => (640.0, 450.0),
        DockEdge::Left | DockEdge::Right => (640.0, 450.0),
    };

    let cw = (dip_w * scale).round() as i32;
    let ch = (dip_h * scale).round() as i32;

    match edge {
        DockEdge::Top => PhysicalRect {
            x: bounds.monitor.x + (bounds.monitor.w - cw) / 2,
            y: bounds.monitor.y,
            w: cw,
            h: ch,
        },
        DockEdge::Bottom => PhysicalRect {
            x: bounds.work_area.x + (bounds.work_area.w - cw) / 2,
            y: (bounds.work_area.y + bounds.work_area.h) - ch,
            w: cw,
            h: ch,
        },
        DockEdge::Left => PhysicalRect {
            x: bounds.work_area.x,
            y: bounds.work_area.y + (bounds.work_area.h - ch) / 2,
            w: cw,
            h: ch,
        },
        DockEdge::Right => PhysicalRect {
            x: (bounds.work_area.x + bounds.work_area.w) - cw,
            y: bounds.work_area.y + (bounds.work_area.h - ch) / 2,
            w: cw,
            h: ch,
        },
    }
}

pub fn should_enable_click_through_hysteresis(
    cursor_x: i32,
    cursor_y: i32,
    canvas: PhysicalRect,
    hit_dip: DipHitRect,
    scale_factor: f64,
    currently_ignoring: bool,
) -> bool {
    if hit_dip.w <= 1.0 || hit_dip.h <= 1.0 {
        return true;
    }
    let scale = scale_factor.clamp(1.0, 4.0);
    // Asymmetric deadband: 4 DIP to become interactive, 16 DIP outside before returning to click-through.
    // Prevents rapid WS_EX_TRANSPARENT toggling (WM_MOUSELEAVE <-> WM_MOUSEMOVE oscillation) on borders.
    let pad_dip = if currently_ignoring { 4.0 } else { 16.0 };
    let hx0 = canvas.x + ((hit_dip.x - pad_dip) * scale).floor() as i32;
    let hy0 = canvas.y + ((hit_dip.y - pad_dip) * scale).floor() as i32;
    let hx1 = canvas.x + ((hit_dip.x + hit_dip.w + pad_dip) * scale).ceil() as i32;
    let hy1 = canvas.y + ((hit_dip.y + hit_dip.h + pad_dip) * scale).ceil() as i32;

    !(cursor_x >= hx0 && cursor_x <= hx1 && cursor_y >= hy0 && cursor_y <= hy1)
}

pub fn should_enable_click_through(
    cursor_x: i32,
    cursor_y: i32,
    canvas: PhysicalRect,
    hit_dip: DipHitRect,
    scale_factor: f64,
    _keyboard_active: bool,
) -> bool {
    should_enable_click_through_hysteresis(cursor_x, cursor_y, canvas, hit_dip, scale_factor, true)
}

pub fn set_activation_allowed(allowed: bool) {
    ACTIVATION_ALLOWED.store(allowed, Ordering::SeqCst);
}

fn strip_frame_bits(style: u32) -> u32 {
    style
        & !(WS_CAPTION.0
            | WS_SYSMENU.0
            | WS_THICKFRAME.0
            | WS_MINIMIZEBOX.0
            | WS_MAXIMIZEBOX.0
            | WS_BORDER.0
            | WS_DLGFRAME.0)
}

unsafe extern "system" fn overlay_subclass_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    match msg {
        // Prevent DefWindowProc / DWM from ever painting a non-client title bar or border box
        WM_NCPAINT => return LRESULT(0),
        WM_NCACTIVATE => return DefSubclassProc(hwnd, msg, wparam, LPARAM(-1)),
        WM_STYLECHANGING if lparam.0 != 0 => {
            let change = &mut *(lparam.0 as *mut STYLESTRUCT);
            let which = wparam.0 as i32;
            if which == GWL_STYLE.0 {
                change.styleNew = strip_frame_bits(change.styleNew);
            } else if which == GWL_EXSTYLE.0 {
                change.styleNew = (change.styleNew | WS_EX_TOOLWINDOW.0) & !WS_EX_APPWINDOW.0;
                if !ACTIVATION_ALLOWED.load(Ordering::SeqCst) {
                    change.styleNew |= WS_EX_NOACTIVATE.0;
                }
            }
        }
        WM_WINDOWPOSCHANGING if lparam.0 != 0 && !ACTIVATION_ALLOWED.load(Ordering::SeqCst) => {
            let pos = &mut *(lparam.0 as *mut WINDOWPOS);
            pos.flags |= SWP_NOACTIVATE;
        }
        _ => {}
    }
    DefSubclassProc(hwnd, msg, wparam, lparam)
}

/// Converts a tao top-level window into a true frameless transparent overlay.
///
/// tao keeps `WS_CAPTION | WS_SYSMENU` on undecorated windows and re-applies them
/// whenever `set_ignore_cursor_events` toggles `WS_EX_TRANSPARENT`. Without this
/// subclass + DWM attribute suppression, Windows 11 draws a dark rectangular window
/// frame and red close `X` button behind the Dynamic Island pill.
pub fn make_overlay_hwnd(hwnd_raw: isize) {
    if hwnd_raw == 0 {
        return;
    }
    let hwnd = HWND(hwnd_raw as *mut _);
    unsafe {
        let _ = SetWindowSubclass(hwnd, Some(overlay_subclass_proc), OVERLAY_SUBCLASS_ID, 0);

        // Disable Windows 11 DWM outer box border, rounded frame corners, and Mica/Acrylic backdrop
        let ncrp = DWMNCRP_DISABLED;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_NCRENDERING_POLICY,
            &ncrp as *const _ as *const _,
            std::mem::size_of_val(&ncrp) as u32,
        );
        let corner = DWMWCP_DONOTROUND;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &corner as *const _ as *const _,
            std::mem::size_of_val(&corner) as u32,
        );
        let border_none: u32 = DWMWA_COLOR_NONE;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            &border_none as *const _ as *const _,
            std::mem::size_of_val(&border_none) as u32,
        );
        let backdrop_none = DWMSBT_NONE;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_SYSTEMBACKDROP_TYPE,
            &backdrop_none as *const _ as *const _,
            std::mem::size_of_val(&backdrop_none) as u32,
        );

        // Run existing styles through the WM_STYLECHANGING filter immediately
        let clean_style = strip_frame_bits(GetWindowLongW(hwnd, GWL_STYLE) as u32);
        SetWindowLongW(hwnd, GWL_STYLE, clean_style as i32);

        let mut clean_ex =
            ((GetWindowLongW(hwnd, GWL_EXSTYLE) as u32) | WS_EX_TOOLWINDOW.0) & !WS_EX_APPWINDOW.0;
        if !ACTIVATION_ALLOWED.load(Ordering::SeqCst) {
            clean_ex |= WS_EX_NOACTIVATE.0;
        }
        SetWindowLongW(hwnd, GWL_EXSTYLE, clean_ex as i32);

        let _ = SetWindowPos(
            hwnd,
            None,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
    }
}

pub fn query_primary_monitor_bounds(hwnd_raw: Option<isize>, fallback_scale: f64) -> MonitorBounds {
    unsafe {
        let hmon = match hwnd_raw {
            Some(raw) if raw != 0 => {
                MonitorFromWindow(HWND(raw as *mut _), MONITOR_DEFAULTTOPRIMARY)
            }
            _ => MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY),
        };
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let ok = GetMonitorInfoW(hmon, &mut info).as_bool();
        let scale = hwnd_raw
            .filter(|&r| r != 0)
            .map(|r| {
                let dpi = GetDpiForWindow(HWND(r as *mut _));
                if dpi >= 96 {
                    dpi as f64 / 96.0
                } else {
                    fallback_scale
                }
            })
            .unwrap_or(fallback_scale)
            .clamp(1.0, 4.0);

        if ok {
            let m = info.rcMonitor;
            let w = info.rcWork;
            MonitorBounds {
                monitor: PhysicalRect {
                    x: m.left,
                    y: m.top,
                    w: (m.right - m.left).max(640),
                    h: (m.bottom - m.top).max(480),
                },
                work_area: PhysicalRect {
                    x: w.left,
                    y: w.top,
                    w: (w.right - w.left).max(640),
                    h: (w.bottom - w.top).max(440),
                },
                scale_factor: scale,
            }
        } else {
            MonitorBounds {
                monitor: PhysicalRect {
                    x: 0,
                    y: 0,
                    w: 1920,
                    h: 1080,
                },
                work_area: PhysicalRect {
                    x: 0,
                    y: 0,
                    w: 1920,
                    h: 1032,
                },
                scale_factor: scale,
            }
        }
    }
}

pub fn get_cursor_pos() -> Option<(i32, i32)> {
    unsafe {
        let mut pt = POINT::default();
        GetCursorPos(&mut pt).ok()?;
        Some((pt.x, pt.y))
    }
}

pub fn is_foreground_fullscreen(own_hwnd_raw: isize, monitor: PhysicalRect) -> bool {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.0.is_null() || fg.0 as isize == own_hwnd_raw || !IsWindowVisible(fg).as_bool() {
            return false;
        }
        let mut cls_buf = [0u16; 64];
        let cls_len = GetClassNameW(fg, &mut cls_buf);
        if cls_len > 0 {
            let cls = String::from_utf16_lossy(&cls_buf[..cls_len as usize]);
            if matches!(
                cls.as_str(),
                "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
            ) {
                return false;
            }
        }
        let style = GetWindowLongW(fg, GWL_STYLE) as u32;
        if (style & WS_CAPTION.0) != 0 {
            return false;
        }
        let mut r = RECT::default();
        if GetWindowRect(fg, &mut r).is_err() {
            return false;
        }
        r.left <= monitor.x
            && r.top <= monitor.y
            && (r.right - r.left) >= monitor.w
            && (r.bottom - r.top) >= monitor.h
    }
}

pub fn assemble_embedded_html() -> String {
    let html = include_str!("../ui/index.html");
    let css = include_str!("../ui/styles.css");
    let js = include_str!("../ui/app.js");
    html.replace("/*__INLINE_STYLES__*/", css)
        .replace("//__INLINE_SCRIPT__", js)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_four_edge_canvas_and_hit_rect_math() {
        let bounds = MonitorBounds {
            monitor: PhysicalRect {
                x: 0,
                y: 0,
                w: 1920,
                h: 1080,
            },
            work_area: PhysicalRect {
                x: 0,
                y: 0,
                w: 1920,
                h: 1032,
            },
            scale_factor: 1.25,
        };

        let top_notch = compute_canvas_rect(DockEdge::Top, IslandStyle::Notch, bounds);
        assert_eq!(top_notch.y, 0);
        assert!(top_notch.w >= 700 && top_notch.w <= 840);
        assert_eq!(top_notch.x, (1920 - top_notch.w) / 2);

        let bottom_notch = compute_canvas_rect(DockEdge::Bottom, IslandStyle::Notch, bounds);
        assert_eq!(bottom_notch.y + bottom_notch.h, 1032);
        assert_eq!(bottom_notch.x, (1920 - bottom_notch.w) / 2);

        let left_notch = compute_canvas_rect(DockEdge::Left, IslandStyle::Notch, bounds);
        assert_eq!(left_notch.x, 0);
        assert_eq!(left_notch.y, (1032 - left_notch.h) / 2);

        let right_pill = compute_canvas_rect(DockEdge::Right, IslandStyle::Pill, bounds);
        assert_eq!(right_pill.x + right_pill.w, 1920);

        let hit = DipHitRect {
            x: 180.0,
            y: 8.0,
            w: 280.0,
            h: 38.0,
        };
        let pill_center_x = top_notch.x + (320.0 * 1.25) as i32;
        let pill_center_y = top_notch.y + 28;
        assert!(!should_enable_click_through(
            pill_center_x,
            pill_center_y,
            top_notch,
            hit,
            1.25,
            false
        ));
        assert!(should_enable_click_through(
            50,
            500,
            top_notch,
            hit,
            1.25,
            false
        ));
        assert!(should_enable_click_through(
            50,
            500,
            top_notch,
            hit,
            1.25,
            true
        ));
        assert!(!should_enable_click_through(
            pill_center_x,
            pill_center_y,
            top_notch,
            hit,
            1.25,
            true
        ));

        // Verify 12-DIP hysteresis deadband prevents boundary oscillation:
        // Cursor 10 DIP below pill (y = 8 + 38 + 10 = 56 DIP -> 70 px) stays click-through if already ignoring,
        // and stays interactive if already interactive!
        let boundary_y = top_notch.y + (56.0 * 1.25) as i32;
        assert!(should_enable_click_through_hysteresis(
            pill_center_x,
            boundary_y,
            top_notch,
            hit,
            1.25,
            true
        ));
        assert!(!should_enable_click_through_hysteresis(
            pill_center_x,
            boundary_y,
            top_notch,
            hit,
            1.25,
            false
        ));
    }

    #[test]
    fn test_embedded_ui_has_no_em_dash_and_meets_accessibility_contracts() {
        let html = include_str!("../ui/index.html");
        let css = include_str!("../ui/styles.css");
        let js = include_str!("../ui/app.js");

        assert!(!html.contains('\u{2014}'), "index.html contains em-dash");
        assert!(!css.contains('\u{2014}'), "styles.css contains em-dash");
        assert!(!js.contains('\u{2014}'), "app.js contains em-dash");

        assert!(html.contains("lang=\"en\""), "UI must use English lang=\"en\"");
        assert!(
            !html.contains("Pengaturan") && !html.contains("Menunggu") && !html.contains("Selesai"),
            "index.html must be fully in English"
        );
        assert!(css.contains(":focus-visible"));
        assert!(css.contains("prefers-reduced-motion: reduce"));
        assert!(css.contains("cursor: pointer"));
        for edge_attr in [
            "data-edge=\"top\"",
            "data-edge=\"bottom\"",
            "data-edge=\"left\"",
            "data-edge=\"right\"",
        ] {
            assert!(
                html.contains(edge_attr),
                "Missing 4-edge button {edge_attr} in index.html"
            );
        }
    }

    #[test]
    fn test_make_overlay_strips_ws_caption_and_ws_sysmenu_on_real_hwnd() {
        use windows::core::w;
        use windows::Win32::System::LibraryLoader::GetModuleHandleW;
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DestroyWindow, RegisterClassW, WINDOW_EX_STYLE,
            WNDCLASSW, WS_POPUP,
        };

        unsafe extern "system" fn dummy_wndproc(
            hwnd: HWND,
            msg: u32,
            wparam: WPARAM,
            lparam: LPARAM,
        ) -> LRESULT {
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }

        unsafe {
            let hinst = GetModuleHandleW(None).unwrap();
            let cls = w!("TestIslandOverlaySubclass");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(dummy_wndproc),
                hInstance: hinst.into(),
                lpszClassName: cls,
                ..Default::default()
            };
            let _ = RegisterClassW(&wc);

            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                cls,
                w!("Test"),
                WS_POPUP | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_MAXIMIZEBOX,
                0,
                0,
                300,
                100,
                None,
                None,
                Some(hinst.into()),
                None,
            )
            .unwrap();

            set_activation_allowed(false);
            make_overlay_hwnd(hwnd.0 as isize);

            // Simulate tao's set_ignore_cursor_events rewriting GWL_STYLE with WS_CAPTION | WS_SYSMENU
            let cur_style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
            SetWindowLongW(
                hwnd,
                GWL_STYLE,
                (cur_style | WS_CAPTION.0 | WS_SYSMENU.0 | WS_THICKFRAME.0) as i32,
            );

            let final_style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
            let final_ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            let _ = DestroyWindow(hwnd);

            assert_eq!(
                final_style & (WS_CAPTION.0 | WS_SYSMENU.0 | WS_THICKFRAME.0),
                0,
                "make_overlay_hwnd subclass must strip WS_CAPTION/WS_SYSMENU/WS_THICKFRAME, got 0x{final_style:08X}"
            );
            assert_ne!(final_ex & WS_EX_TOOLWINDOW.0, 0);
            assert_ne!(final_ex & WS_EX_NOACTIVATE.0, 0);
        }
    }

    #[test]
    fn test_embedded_ui_matches_upstream_windows_dynamic_island_design() {
        let html = include_str!("../ui/index.html");
        let css = include_str!("../ui/styles.css");
        let js = include_str!("../ui/app.js");

        assert!(
            css.contains("--island: #000"),
            "Must use pure black --island: #000 surface"
        );
        assert!(
            css.contains("@property --rim-angle"),
            "Must include spinning conic-gradient rim"
        );
        assert!(
            css.contains("[hidden]"),
            "Must enforce [hidden] display none"
        );
        assert!(
            html.contains("ear-left") && html.contains("ear-right"),
            "Must render concave notch ears"
        );
        assert!(
            html.contains("#3186FF"),
            "Must embed official multi-color Antigravity SVG icon"
        );
        assert!(
            js.contains("extractAccentColor"),
            "Must dynamically tint visualizer/glow from album art"
        );
    }

    #[test]
    fn test_no_native_select_menus_and_chat_scroll_and_alert_popup_wired() {
        let html = include_str!("../ui/index.html");
        let css = include_str!("../ui/styles.css");
        let js = include_str!("../ui/app.js");

        assert!(
            !html.contains("<select"),
            "Must not use native <select> elements which trigger Win32/WebView2 popup focus deadlock (AppHangB1)"
        );
        assert!(
            html.contains("id=\"ag-session-trigger\"") && html.contains("id=\"ag-session-menu\""),
            "Must use in-DOM custom dropdown menu for Antigravity sessions"
        );
        assert!(
            html.contains("id=\"alert-bar\"") && html.contains("id=\"expanded-alert-banner\""),
            "Must include compact notification popup toast and expanded notification banner"
        );
        assert!(
            js.contains("scrollChatToBottom") && js.contains("agent_alert"),
            "Must wire multi-stage scrollChatToBottom and agent_alert handler"
        );
        assert!(
            html.contains("id=\"ag-model-trigger\"") && html.contains("id=\"ag-model-menu\""),
            "Must include clickable in-DOM model selector for active conversation"
        );
        assert!(
            html.contains("+ Chat") && html.contains("App"),
            "Must use clear single-line '+ Chat' and 'App' header action labels"
        );
        assert!(
            html.contains("id=\"settings-agent-toggles\"")
                && html.contains("id=\"ai-agent-tabs\"")
                && html.contains("id=\"api-login-card\""),
            "Must include Settings 4-agent API toggles, top AI agent switcher tabs, and API Key login prompt"
        );
        assert!(
            html.contains("id=\"compact-ag-ring\"")
                && html.contains("id=\"compact-ag-icon\"")
                && html.contains("id=\"ag-task-spinner\"")
                && html.contains("id=\"ag-task-pills\"")
                && !css.contains(".ai-pill-status.working")
                && !js.contains("⚠"),
            "Loading spinners must stay mounted continuously in DOM, with no exclamation warning glyph on agent tabs"
        );
        assert!(
            js.contains("chat-permission-card")
                && js.contains("unseenStickyAlerts")
                && js.contains("resolve_permission")
                && js.contains("chat-loading-bubble")
                && html.contains("id=\"ag-running-tasks\"")
                && js.contains("Yes, allow this time")
                && js.contains("Yes, and always allow in this conversation")
                && js.contains("No (tell the agent what to do instead)"),
            "Must render English 1-4 permission card, in-chat loading bubble, running tasks strip, and permanent unseen permission notifications"
        );
    }
}
