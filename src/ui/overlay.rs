//! AmbiHDR — fullscreen click-through Win32 GDI window for the zone calibration grid.

use crate::ui::win32_bg::is_cursor_over_main_window;
use crate::zones::Zone;
use parking_lot::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use windows::core::w;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreatePen, CreateSolidBrush, DeleteObject, DrawTextW, EndPaint, FillRect,
    InvalidateRect, LineTo, MoveToEx, Rectangle, SelectObject, SetBkMode, SetTextColor,
    DT_CENTER, DT_SINGLELINE, DT_VCENTER, HBRUSH, HPEN, PAINTSTRUCT, PS_DASH, PS_SOLID,
    TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetCursorPos,
    GetSystemMetrics, PeekMessageW, RegisterClassW, SetLayeredWindowAttributes,
    SetWindowDisplayAffinity, SetWindowPos, ShowWindow, TranslateMessage, LWA_COLORKEY, MSG,
    PM_REMOVE, SM_CXSCREEN, SM_CYSCREEN, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER, SW_SHOWNA,
    WINDOW_DISPLAY_AFFINITY, WM_DESTROY, WM_PAINT, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

/// Data for drawing the calibration grid.
#[derive(Debug, Clone)]
pub struct OverlaySnapshot {
    pub zones: Vec<Zone>,
    pub crop_bounds: (f64, f64),
    pub hovered_idx: Option<usize>,
    pub hide_capture: bool,
}

/// Overlay control handle from the GUI thread.
pub struct OverlayHandle {
    visible: Arc<AtomicBool>,
    state: Arc<Mutex<OverlaySnapshot>>,
    revision: Arc<AtomicU64>,
    screen_hover: Arc<Mutex<Option<usize>>>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl OverlayHandle {
    pub fn is_visible(&self) -> bool {
        self.visible.load(Ordering::Relaxed)
    }

    pub fn toggle(&self, initial: OverlaySnapshot) {
        if self.is_visible() {
            self.hide();
        } else {
            self.show(initial);
        }
    }

    pub fn show(&self, initial: OverlaySnapshot) {
        *self.state.lock() = initial;
        self.revision.fetch_add(1, Ordering::Release);
        if !self.visible.swap(true, Ordering::SeqCst) {
            if let Some(prev) = self.thread.lock().take() {
                let _ = prev.join();
            }
            let visible = self.visible.clone();
            let state = self.state.clone();
            let revision = self.revision.clone();
            let screen_hover = self.screen_hover.clone();
            let handle = std::thread::spawn(move || {
                run_overlay_window(visible, state, revision, screen_hover);
            });
            *self.thread.lock() = Some(handle);
        }
    }

    pub fn hide(&self) {
        self.visible.store(false, Ordering::SeqCst);
        *self.screen_hover.lock() = None;
    }

    pub fn update(&self, snap: OverlaySnapshot) {
        if self.is_visible() {
            *self.state.lock() = snap;
            self.revision.fetch_add(1, Ordering::Release);
        }
    }

    pub fn current_screen_hover(&self) -> Option<usize> {
        *self.screen_hover.lock()
    }
}

pub fn create_overlay_handle() -> OverlayHandle {
    OverlayHandle {
        visible: Arc::new(AtomicBool::new(false)),
        state: Arc::new(Mutex::new(OverlaySnapshot {
            zones: Vec::new(),
            crop_bounds: (0.0, 1.0),
            hovered_idx: None,
            hide_capture: true,
        })),
        revision: Arc::new(AtomicU64::new(0)),
        screen_hover: Arc::new(Mutex::new(None)),
        thread: Mutex::new(None),
    }
}

struct CachedGdiResources {
    black_brush: HBRUSH,
    brush_transparent: HBRUSH,
    brush_first: HBRUSH,
    brush_second: HBRUSH,
    brush_hover: HBRUSH,
    pen_red: HPEN,
    pen_white: HPEN,
    pen_blue: HPEN,
    pen_hover: HPEN,
    pen_crop: HPEN,
}

impl CachedGdiResources {
    unsafe fn new() -> Self {
        Self {
            black_brush: CreateSolidBrush(COLORREF(0x0000_0000)),
            brush_transparent: CreateSolidBrush(COLORREF(0x0000_0000)),
            brush_first: CreateSolidBrush(COLORREF(0x0001_0101)),
            brush_second: CreateSolidBrush(COLORREF(0x00eb_6325)),
            brush_hover: CreateSolidBrush(COLORREF(0x0015_ccfa)),
            pen_red: CreatePen(PS_SOLID, 2, COLORREF(0x0044_44ef)),
            pen_white: CreatePen(PS_SOLID, 2, COLORREF(0x00ff_ffff)),
            pen_blue: CreatePen(PS_SOLID, 2, COLORREF(0x00fa_a560)),
            pen_hover: CreatePen(PS_SOLID, 3, COLORREF(0x00ff_ffff)),
            pen_crop: CreatePen(PS_DASH, 2, COLORREF(0x00f8_bd38)),
        }
    }
}

unsafe impl Send for CachedGdiResources {}

impl Drop for CachedGdiResources {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteObject(self.black_brush);
            let _ = DeleteObject(self.brush_transparent);
            let _ = DeleteObject(self.brush_first);
            let _ = DeleteObject(self.brush_second);
            let _ = DeleteObject(self.brush_hover);
            let _ = DeleteObject(self.pen_red);
            let _ = DeleteObject(self.pen_white);
            let _ = DeleteObject(self.pen_blue);
            let _ = DeleteObject(self.pen_hover);
            let _ = DeleteObject(self.pen_crop);
        }
    }
}

struct ActivePaintContext {
    state: Arc<Mutex<OverlaySnapshot>>,
    gdi: CachedGdiResources,
}

static ACTIVE_PAINT_CTX: Mutex<Option<ActivePaintContext>> = Mutex::new(None);

#[inline]
fn zone_to_rect(z: &Zone, sw_f: f64, sh_f: f64) -> RECT {
    RECT {
        left: (z[0] * sw_f).round() as i32 - 3,
        top: (z[1] * sh_f).round() as i32 - 3,
        right: (z[2] * sw_f).round() as i32 + 3,
        bottom: (z[3] * sh_f).round() as i32 + 3,
    }
}

unsafe extern "system" fn overlay_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);

            let ctx_guard = ACTIVE_PAINT_CTX.lock();
            if let Some(ref ctx) = *ctx_guard {
                let sw = GetSystemMetrics(SM_CXSCREEN);
                let sh = GetSystemMetrics(SM_CYSCREEN);

                // Clear only the dirty rcPaint area instead of repainting the whole screen
                FillRect(hdc, &ps.rcPaint, ctx.gdi.black_brush);

                let snap = ctx.state.lock();
                let sw_f = sw as f64;
                let sh_f = sh as f64;

                let (cy0, cy1) = snap.crop_bounds;
                if cy0 > 0.001 || cy1 < 0.999 {
                    let old_pen = SelectObject(hdc, ctx.gdi.pen_crop);
                    SetBkMode(hdc, TRANSPARENT);
                    if cy0 > 0.001 {
                        let y = (cy0 * sh_f).round() as i32;
                        let _ = MoveToEx(hdc, 0, y, None);
                        let _ = LineTo(hdc, sw, y);
                    }
                    if cy1 < 0.999 {
                        let y = (cy1 * sh_f).round() as i32;
                        let _ = MoveToEx(hdc, 0, y, None);
                        let _ = LineTo(hdc, sw, y);
                    }
                    SelectObject(hdc, old_pen);
                }

                SetBkMode(hdc, TRANSPARENT);
                SetTextColor(hdc, COLORREF(0x0001_0101));

                for (idx, z) in snap.zones.iter().enumerate() {
                    let x1 = (z[0] * sw_f).round() as i32;
                    let y1 = (z[1] * sh_f).round() as i32;
                    let x2 = (z[2] * sw_f).round() as i32;
                    let y2 = (z[3] * sh_f).round() as i32;

                    let is_hover = snap.hovered_idx == Some(idx);
                    let (pen, brush) = if is_hover {
                        (ctx.gdi.pen_hover, ctx.gdi.brush_hover)
                    } else if idx == 0 {
                        (ctx.gdi.pen_white, ctx.gdi.brush_first)
                    } else if idx == 1 {
                        (ctx.gdi.pen_blue, ctx.gdi.brush_second)
                    } else {
                        (ctx.gdi.pen_red, ctx.gdi.brush_transparent)
                    };

                    let old_p = SelectObject(hdc, pen);
                    let old_b = SelectObject(hdc, brush);
                    let _ = Rectangle(hdc, x1, y1, x2, y2);
                    SelectObject(hdc, old_p);
                    SelectObject(hdc, old_b);

                    if is_hover {
                        let mut rc = RECT {
                            left: x1,
                            top: y1,
                            right: x2,
                            bottom: y2,
                        };
                        let mut buf = [0u16; 16];
                        let s = format!("{}", idx + 1);
                        let mut len = 0usize;
                        for u in s.encode_utf16().take(buf.len()) {
                            buf[len] = u;
                            len += 1;
                        }
                        let _ = DrawTextW(
                            hdc,
                            &mut buf[..len],
                            &mut rc,
                            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                        );
                    }
                }
            }

            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_DESTROY => LRESULT(0),
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn run_overlay_window(
    visible: Arc<AtomicBool>,
    state: Arc<Mutex<OverlaySnapshot>>,
    revision: Arc<AtomicU64>,
    screen_hover: Arc<Mutex<Option<usize>>>,
) {
    unsafe {
        *ACTIVE_PAINT_CTX.lock() = Some(ActivePaintContext {
            state: state.clone(),
            gdi: CachedGdiResources::new(),
        });

        let hinstance = GetModuleHandleW(None).unwrap_or_default();
        let class_name = w!("AmbiHDR_OverlayGridClass");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(overlay_wnd_proc),
            hInstance: hinstance.into(),
            hbrBackground: HBRUSH::default(),
            lpszClassName: class_name,
            ..Default::default()
        };
        RegisterClassW(&wc);

        let mut sw = GetSystemMetrics(SM_CXSCREEN);
        let mut sh = GetSystemMetrics(SM_CYSCREEN);

        let ex_style = WS_EX_LAYERED
            | WS_EX_TRANSPARENT
            | WS_EX_TOPMOST
            | WS_EX_TOOLWINDOW
            | WS_EX_NOACTIVATE;

        let hwnd = match CreateWindowExW(
            ex_style,
            class_name,
            w!("AmbiHDR_Overlay"),
            WS_POPUP,
            0,
            0,
            sw,
            sh,
            None,
            None,
            hinstance,
            None,
        ) {
            Ok(h) if !h.0.is_null() => h,
            _ => {
                visible.store(false, Ordering::SeqCst);
                *ACTIVE_PAINT_CTX.lock() = None;
                return;
            }
        };

        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0x0000_0000), 255, LWA_COLORKEY);

        let mut last_hide_capture = state.lock().hide_capture;
        let flag = if last_hide_capture {
            0x0000_0011
        } else {
            0x0000_0000
        };
        let _ = SetWindowDisplayAffinity(hwnd, WINDOW_DISPLAY_AFFINITY(flag));

        let _ = ShowWindow(hwnd, SW_SHOWNA);
        let _ = InvalidateRect(hwnd, None, true);

        let mut last_rev = revision.load(Ordering::Acquire);
        let mut last_hover: Option<usize> = None;
        let mut last_zones: Vec<Zone> = Vec::new();
        let mut last_crop: (f64, f64) = (-1.0, -1.0);
        let mut last_cursor = POINT {
            x: i32::MIN,
            y: i32::MIN,
        };
        let mut msg = MSG::default();

        while visible.load(Ordering::Relaxed) {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }

            let cur_sw = GetSystemMetrics(SM_CXSCREEN);
            let cur_sh = GetSystemMetrics(SM_CYSCREEN);
            let mut screen_resized = false;
            if cur_sw > 0 && cur_sh > 0 && (cur_sw != sw || cur_sh != sh) {
                sw = cur_sw;
                sh = cur_sh;
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    0,
                    0,
                    sw,
                    sh,
                    SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOMOVE,
                );
                screen_resized = true;
            }

            // Poll the cursor only on actual mouse movement
            let mut pt = POINT::default();
            if GetCursorPos(&mut pt).is_ok()
                && (pt.x != last_cursor.x || pt.y != last_cursor.y)
                && sw > 0
                && sh > 0
            {
                last_cursor = pt;
                let mut found_hover = None;
                if !is_cursor_over_main_window(pt.x, pt.y) {
                    let nx = (pt.x as f64) / (sw as f64);
                    let ny = (pt.y as f64) / (sh as f64);
                    let snap = state.lock();
                    for (i, z) in snap.zones.iter().enumerate() {
                        if nx >= z[0] && nx <= z[2] && ny >= z[1] && ny <= z[3] {
                            found_hover = Some(i);
                            break;
                        }
                    }
                }
                let mut sh_guard = screen_hover.lock();
                if *sh_guard != found_hover {
                    *sh_guard = found_hover;
                }
            }

            let cur_rev = revision.load(Ordering::Acquire);
            if screen_resized || cur_rev != last_rev {
                last_rev = cur_rev;

                let (cur_hover, zones_changed, cur_crop, cur_hide, new_zones) = {
                    let snap = state.lock();
                    let z_diff = snap.zones != last_zones;
                    (
                        snap.hovered_idx,
                        z_diff,
                        snap.crop_bounds,
                        snap.hide_capture,
                        if z_diff {
                            Some(snap.zones.clone())
                        } else {
                            None
                        },
                    )
                };

                if cur_hide != last_hide_capture {
                    last_hide_capture = cur_hide;
                    let f = if cur_hide { 0x0000_0011 } else { 0x0000_0000 };
                    let _ = SetWindowDisplayAffinity(hwnd, WINDOW_DISPLAY_AFFINITY(f));
                }

                let full_redraw = screen_resized
                    || zones_changed
                    || (cur_crop.0 - last_crop.0).abs() > 1e-4
                    || (cur_crop.1 - last_crop.1).abs() > 1e-4;

                if full_redraw {
                    last_hover = cur_hover;
                    if let Some(nz) = new_zones {
                        last_zones = nz;
                    }
                    last_crop = cur_crop;
                    let _ = InvalidateRect(hwnd, None, false);
                } else if cur_hover != last_hover {
                    let sw_f = sw as f64;
                    let sh_f = sh as f64;
                    if let Some(old_i) = last_hover {
                        if let Some(z) = last_zones.get(old_i) {
                            let rc = zone_to_rect(z, sw_f, sh_f);
                            let _ = InvalidateRect(hwnd, Some(&rc), false);
                        }
                    }
                    if let Some(new_i) = cur_hover {
                        if let Some(z) = last_zones.get(new_i) {
                            let rc = zone_to_rect(z, sw_f, sh_f);
                            let _ = InvalidateRect(hwnd, Some(&rc), false);
                        }
                    }
                    last_hover = cur_hover;
                }
            }

            std::thread::sleep(std::time::Duration::from_millis(33));
        }

        let _ = DestroyWindow(hwnd);
        *ACTIVE_PAINT_CTX.lock() = None;
    }
}