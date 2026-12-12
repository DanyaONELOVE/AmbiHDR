#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

pub mod capture;
pub mod config;
pub mod ipc;
pub mod serial;
pub mod ui;
pub mod zones;

use crate::config::load_config;
use crate::ipc::IpcClient;
use crate::serial::worker::{spawn_worker, SharedState};
use crate::ui::win32_bg::{
    acquire_single_instance, generate_tray_rgba, run_headless_daemon, set_tracked_window_title,
};
use crate::ui::AmbiApp;
use eframe::egui;
use parking_lot::Mutex;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

const APP_USER_MODEL_ID_UI: &str = "DanyaONELOVE.AmbiHDR.Desktop";

fn set_app_user_model_id(is_ui: bool) {
    #[cfg(windows)]
    unsafe {
        use windows::core::w;
        use windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
        let id = if is_ui {
            w!("DanyaONELOVE.AmbiHDR.Desktop")
        } else {
            w!("DanyaONELOVE.AmbiHDR.Background")
        };
        let _ = SetCurrentProcessExplicitAppUserModelID(id);
    }
}

fn ensure_start_menu_shortcut() {
    #[cfg(windows)]
    unsafe {
        use std::os::windows::ffi::OsStrExt;
        use std::path::PathBuf;
        use windows::core::{Interface, PCWSTR, PROPVARIANT};
        use windows::Win32::System::Com::{
            CoCreateInstance, CoInitializeEx, CoUninitialize, IPersistFile,
            CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
        };
        use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, PROPERTYKEY};
        use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};

        let Ok(appdata) = std::env::var("APPDATA") else {
            return;
        };
        let Ok(exe_path) = std::env::current_exe() else {
            return;
        };

        let programs_dir = PathBuf::from(appdata)
            .join("Microsoft")
            .join("Windows")
            .join("Start Menu")
            .join("Programs");
        let _ = std::fs::create_dir_all(&programs_dir);
        let lnk_path = programs_dir.join("AmbiHDR.lnk");

        let hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        if hr.is_err() {
            return;
        }

        let result: windows::core::Result<()> = (|| {
            let shell_link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;

            let to_wide = |s: &std::ffi::OsStr| -> Vec<u16> {
                s.encode_wide().chain(std::iter::once(0)).collect()
            };

            let exe_w = to_wide(exe_path.as_os_str());
            shell_link.SetPath(PCWSTR(exe_w.as_ptr()))?;

            if let Some(parent) = exe_path.parent() {
                let dir_w = to_wide(parent.as_os_str());
                shell_link.SetWorkingDirectory(PCWSTR(dir_w.as_ptr()))?;
            }

            let desc_w: Vec<u16> = "AmbiHDR — Native Windows HDR Ambilight"
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
            shell_link.SetDescription(PCWSTR(desc_w.as_ptr()))?;
            shell_link.SetIconLocation(PCWSTR(exe_w.as_ptr()), 0)?;

            // PKEY_AppUserModel_ID = {9F4C2855-9F79-4B39-A8D0-E1D42DE1D5F3}, pid = 5
            let prop_store: IPropertyStore = shell_link.cast()?;
            let key = PROPERTYKEY {
                fmtid: windows::core::GUID::from_values(
                    0x9F4C2855,
                    0x9F79,
                    0x4B39,
                    [0xA8, 0xD0, 0xE1, 0xD4, 0x2D, 0xE1, 0xD5, 0xF3],
                ),
                pid: 5,
            };

            let pv = PROPVARIANT::from(APP_USER_MODEL_ID_UI);
            prop_store.SetValue(&key, &pv)?;
            prop_store.Commit()?;

            let persist_file: IPersistFile = shell_link.cast()?;
            let lnk_w = to_wide(lnk_path.as_os_str());
            persist_file.Save(PCWSTR(lnk_w.as_ptr()), true)?;

            Ok(())
        })();

        let _ = result;
        CoUninitialize();
    }
}

fn enable_per_monitor_dpi() {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::UI::HiDpi::{
            SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        };
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

fn trim_working_set() {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::System::Threading::{GetCurrentProcess, SetProcessWorkingSetSize};
        let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
    }
}

fn schedule_working_set_trim(delay_ms: u64) {
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(delay_ms));
        trim_working_set();
    });
}

fn calc_initial_window_size() -> ([f32; 2], [f32; 2]) {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::Foundation::RECT;
        use windows::Win32::Graphics::Gdi::{GetDC, GetDeviceCaps, ReleaseDC, LOGPIXELSX};
        use windows::Win32::UI::WindowsAndMessaging::{SystemParametersInfoW, SPI_GETWORKAREA};

        let mut work = RECT::default();
        if SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some(&mut work as *mut RECT as *mut _),
            Default::default(),
        )
        .is_ok()
        {
            let work_w_px = (work.right - work.left).max(800) as f32;
            let work_h_px = (work.bottom - work.top).max(600) as f32;

            let hdc = GetDC(None);
            let dpi = if !hdc.is_invalid() {
                let d = GetDeviceCaps(hdc, LOGPIXELSX) as f32;
                let _ = ReleaseDC(None, hdc);
                if d > 0.0 {
                    d
                } else {
                    96.0
                }
            } else {
                96.0
            };

            let scale = dpi / 96.0;
            let avail_w = work_w_px / scale;
            let avail_h = work_h_px / scale;

            const TARGET_W: f32 = 1040.0;
            const TARGET_H: f32 = 940.0;
            const MIN_W: f32 = 820.0;
            const MIN_H: f32 = 640.0;

            const MAX_SCREEN_W_RATIO: f32 = 0.90;
            const MAX_SCREEN_H_RATIO: f32 = 0.86;
            const MIN_SCREEN_W_RATIO: f32 = 0.80;
            const MIN_SCREEN_H_RATIO: f32 = 0.72;

            const CLAMP_TARGET_MIN_W: f32 = 760.0;
            const CLAMP_TARGET_MIN_H: f32 = 600.0;
            const CLAMP_MIN_MIN_W: f32 = 680.0;
            const CLAMP_MIN_MIN_H: f32 = 540.0;

            let desired_w = TARGET_W.min((avail_w * MAX_SCREEN_W_RATIO).max(CLAMP_TARGET_MIN_W));
            let desired_h = TARGET_H.min((avail_h * MAX_SCREEN_H_RATIO).max(CLAMP_TARGET_MIN_H));

            let min_w = MIN_W.min((avail_w * MIN_SCREEN_W_RATIO).max(CLAMP_MIN_MIN_W));
            let min_h = MIN_H.min((avail_h * MIN_SCREEN_H_RATIO).max(CLAMP_MIN_MIN_H));

            return (
                [desired_w, desired_h],
                [min_w.min(desired_w), min_h.min(desired_h)],
            );
        }
    }

    ([980.0, 860.0], [880.0, 720.0])
}

fn main() -> eframe::Result<()> {
    enable_per_monitor_dpi();

    let mut is_ui_child = false;
    let mut start_minimized = false;
    for arg in std::env::args().skip(1) {
        if arg == "--ui" {
            is_ui_child = true;
        } else if arg == "--minimized" {
            start_minimized = true;
        }
    }

    set_app_user_model_id(is_ui_child);

    if !is_ui_child {
        if !acquire_single_instance() {
            return Ok(());
        }
		ensure_start_menu_shortcut();

        let cfg = load_config();
        let shared = Arc::new(Mutex::new(SharedState::new(cfg)));
        shared.lock().ui_visible = !start_minimized;

        let stop_flag = Arc::new(AtomicBool::new(false));
        let worker_handle = spawn_worker(shared.clone(), stop_flag.clone());

        schedule_working_set_trim(2500);

        run_headless_daemon(shared, stop_flag, !start_minimized);

        if let Err(e) = worker_handle.join() {
            eprintln!("Worker join error: {e:?}");
        }
        return Ok(());
    }

    let mut ipc = IpcClient::connect();
    let cfg = ipc
        .fetch_state(true)
        .map(|s| s.config)
        .unwrap_or_else(load_config);

    let total_leds = cfg.global.leds_x_top.max(1)
        + cfg.global.leds_x_bot
        + cfg.global.leds_y.max(1) * 2;
    let window_title = format!("AmbiHDR ({total_leds} LED)");
    set_tracked_window_title(&window_title);

    let (icon_rgba, icon_w, icon_h) = generate_tray_rgba();
    let app_icon = Arc::new(egui::IconData {
        rgba: icon_rgba,
        width: icon_w,
        height: icon_h,
    });

    schedule_working_set_trim(2500);

    let (init_size, min_size) = calc_initial_window_size();

    let native_options = eframe::NativeOptions {
        multisampling: 0,
        depth_buffer: 0,
        stencil_buffer: 0,
        viewport: egui::ViewportBuilder::default()
            .with_title(window_title)
            .with_icon(app_icon)
            .with_inner_size(init_size)
            .with_min_inner_size(min_size)
            .with_visible(true),
        ..Default::default()
    };

    eframe::run_native(
        "AmbiHDR",
        native_options,
        Box::new(move |cc| Ok(Box::new(AmbiApp::new(cc, cfg, ipc)))),
    )
}