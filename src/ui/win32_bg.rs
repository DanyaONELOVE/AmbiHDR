//! AmbiHDR — background tray daemon, global hotkeys (Ctrl+Alt+0..9), single-instance and Win32 helpers.

use crate::config::save_config;
use crate::ipc::spawn_ipc_server;
use crate::serial::worker::SharedState;
use crate::ui::i18n::tr;
use parking_lot::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use windows::core::w;
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, BOOL, ERROR_ALREADY_EXISTS, HANDLE, HWND, LPARAM, LRESULT, RECT,
    WPARAM,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{
    AttachThreadInput, CreateEventW, CreateMutexW, GetCurrentProcess, GetCurrentThreadId,
    SetEvent, SetProcessWorkingSetSize, WaitForSingleObject, INFINITE,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, BringWindowToTop, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    EnumWindows, FindWindowW, GetForegroundWindow, GetWindowRect, GetWindowTextW,
    GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible, MsgWaitForMultipleObjects,
    PeekMessageW, PostMessageW, RegisterClassW, SetForegroundWindow, SetWindowDisplayAffinity,
    SetWindowPos, ShowWindow, TranslateMessage, CW_USEDEFAULT, HWND_MESSAGE, HWND_NOTOPMOST,
    HWND_TOPMOST, MSG, PM_REMOVE, QS_ALLINPUT, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW,
    SW_RESTORE, SW_SHOW, WINDOW_DISPLAY_AFFINITY, WINDOW_EX_STYLE, WM_CLOSE, WM_HOTKEY, WNDCLASSW,
    WS_OVERLAPPEDWINDOW,
};

static MAIN_WINDOW_TITLE: Mutex<String> = Mutex::new(String::new());
static MAIN_HWND_RAW: Mutex<isize> = Mutex::new(0);
static INSTANCE_MUTEX: OnceLock<isize> = OnceLock::new();

// UTF-16 prefix "AmbiHDR (" for comparison without allocations inside EnumWindows
const TITLE_PREFIX_UTF16: [u16; 9] = [
    b'A' as u16,
    b'm' as u16,
    b'b' as u16,
    b'i' as u16,
    b'H' as u16,
    b'D' as u16,
    b'R' as u16,
    b' ' as u16,
    b'(' as u16,
];

pub fn set_tracked_window_title(title: &str) {
    *MAIN_WINDOW_TITLE.lock() = title.to_string();
}

unsafe extern "system" fn enum_find_ui_window_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let mut buf = [0u16; 32];
    let len = GetWindowTextW(hwnd, &mut buf) as usize;
    if len >= TITLE_PREFIX_UTF16.len() && buf[..TITLE_PREFIX_UTF16.len()] == TITLE_PREFIX_UTF16 {
        let out_ptr = lparam.0 as *mut isize;
        if !out_ptr.is_null() {
            *out_ptr = hwnd.0 as isize;
        }
        return BOOL(0);
    }
    BOOL(1)
}

unsafe extern "system" fn enum_close_ui_windows_proc(hwnd: HWND, _lparam: LPARAM) -> BOOL {
    let mut buf = [0u16; 32];
    let len = GetWindowTextW(hwnd, &mut buf) as usize;
    if len >= TITLE_PREFIX_UTF16.len() && buf[..TITLE_PREFIX_UTF16.len()] == TITLE_PREFIX_UTF16 {
        let _ = PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
    }
    BOOL(1)
}

fn close_all_ui_windows() {
    unsafe {
        if let Some(hwnd) = find_main_hwnd() {
            let _ = PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
        }
        let _ = EnumWindows(Some(enum_close_ui_windows_proc), LPARAM(0));
    }
}

fn find_main_hwnd() -> Option<HWND> {
    unsafe {
        let saved = *MAIN_HWND_RAW.lock();
        if saved != 0 {
            let hwnd = HWND(saved as *mut core::ffi::c_void);
            if IsWindow(hwnd).as_bool() {
                return Some(hwnd);
            }
            *MAIN_HWND_RAW.lock() = 0;
        }
    }

    use std::os::windows::ffi::OsStrExt;
    let title = MAIN_WINDOW_TITLE.lock().clone();
    if !title.is_empty() {
        let wide: Vec<u16> = std::ffi::OsStr::new(&title)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        unsafe {
            if let Ok(h) = FindWindowW(None, windows::core::PCWSTR(wide.as_ptr())) {
                if !h.0.is_null() {
                    *MAIN_HWND_RAW.lock() = h.0 as isize;
                    return Some(h);
                }
            }
        }
    }

    unsafe {
        let mut found_raw: isize = 0;
        let _ = EnumWindows(
            Some(enum_find_ui_window_proc),
            LPARAM(&mut found_raw as *mut isize as isize),
        );
        if found_raw != 0 {
            *MAIN_HWND_RAW.lock() = found_raw;
            return Some(HWND(found_raw as *mut core::ffi::c_void));
        }
    }

    None
}

pub fn is_cursor_over_main_window(x: i32, y: i32) -> bool {
    if let Some(hwnd) = find_main_hwnd() {
        unsafe {
            if IsWindowVisible(hwnd).as_bool() && !IsIconic(hwnd).as_bool() {
                let mut rc = RECT::default();
                if GetWindowRect(hwnd, &mut rc).is_ok() {
                    return x >= rc.left && x <= rc.right && y >= rc.top && y <= rc.bottom;
                }
            }
        }
    }
    false
}

pub fn acquire_single_instance() -> bool {
    unsafe {
        let mutex = CreateMutexW(None, false, w!("Local\\AmbiHDR_SingleInstance_Mutex_v1"));
        let already = GetLastError() == ERROR_ALREADY_EXISTS;
        if already {
            if let Ok(h) = mutex {
                let _ = CloseHandle(h);
            }
            let mut ipc = crate::ipc::IpcClient::connect();
            let _ = ipc.show_ui();

            if let Ok(msg_hwnd) = FindWindowW(w!("AmbiHDR_MsgWindowClass"), w!("AmbiHDR_MsgOnly")) {
                if !msg_hwnd.0.is_null() {
                    let _ = PostMessageW(msg_hwnd, 0x8001, WPARAM(0), LPARAM(0));
                }
            }
            return false;
        }
        if let Ok(h) = mutex {
            let _ = INSTANCE_MUTEX.set(h.0 as isize);
        }
        true
    }
}

pub fn apply_window_capture_exclusion(title: &str, exclude: bool) -> bool {
    if !title.is_empty() {
        set_tracked_window_title(title);
    }
    if let Some(hwnd) = find_main_hwnd() {
        unsafe {
            let flag = if exclude { 0x0000_0011 } else { 0x0000_0000 };
            return SetWindowDisplayAffinity(hwnd, WINDOW_DISPLAY_AFFINITY(flag)).is_ok();
        }
    }
    false
}

pub fn generate_tray_rgba() -> (Vec<u8>, u32, u32) {
    let size = 32u32;
    let mut rgba = vec![0u8; (size * size * 4) as usize];
    let center = (size as f32) * 0.5 - 0.5;
    for y in 0..size {
        for x in 0..size {
            let dx = (x as f32) - center;
            let dy = (y as f32) - center;
            let dist = (dx * dx + dy * dy).sqrt();
            let idx = ((y * size + x) * 4) as usize;
            if dist <= 7.0 {
                rgba[idx] = 0x4a;
                rgba[idx + 1] = 0xde;
                rgba[idx + 2] = 0x80;
                rgba[idx + 3] = 255;
            } else if dist <= 12.5 {
                rgba[idx] = 0x18;
                rgba[idx + 1] = 0x18;
                rgba[idx + 2] = 0x1c;
                rgba[idx + 3] = 255;
            } else if dist <= 14.5 {
                rgba[idx] = 0x38;
                rgba[idx + 1] = 0xbd;
                rgba[idx + 2] = 0xf8;
                rgba[idx + 3] = 255;
            }
        }
    }
    (rgba, size, size)
}

fn build_tray_menu<S: AsRef<str>>(lang: &str, profiles: &[S], active: &str) -> Menu {
    let menu = Menu::new();
    let item_open = MenuItem::with_id("open", tr(lang, "tray_open"), true, None);
    let _ = menu.append(&item_open);
    let _ = menu.append(&PredefinedMenuItem::separator());

    let sub = Submenu::new(tr(lang, "tray_profiles"), true);
    for pname in profiles {
        let name = pname.as_ref();
        let id = format!("prof:{name}");
        let chk = CheckMenuItem::with_id(id, name, true, name == active, None);
        let _ = sub.append(&chk);
    }
    let _ = menu.append(&sub);
    let _ = menu.append(&PredefinedMenuItem::separator());

    let item_exit = MenuItem::with_id("exit", tr(lang, "tray_exit"), true, None);
    let _ = menu.append(&item_exit);
    menu
}

unsafe extern "system" fn msg_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

unsafe fn bring_hwnd_to_front_over_game(hwnd: HWND, topmost: bool) {
    let fg = GetForegroundWindow();
    let cur_tid = GetCurrentThreadId();
    let fg_tid = if !fg.0.is_null() {
        GetWindowThreadProcessId(fg, None)
    } else {
        0
    };
    let mut target_pid = 0u32;
    let target_tid = GetWindowThreadProcessId(hwnd, Some(&mut target_pid));
    if target_pid != 0 {
        let _ = AllowSetForegroundWindow(target_pid);
    }

    if fg_tid != 0 && fg_tid != cur_tid {
        let _ = AttachThreadInput(cur_tid, fg_tid, true);
    }
    if target_tid != 0 && target_tid != cur_tid {
        let _ = AttachThreadInput(cur_tid, target_tid, true);
    }

    if IsIconic(hwnd).as_bool() {
        let _ = ShowWindow(hwnd, SW_RESTORE);
    } else {
        let _ = ShowWindow(hwnd, SW_SHOW);
    }

    let z_insert = if topmost {
        HWND_TOPMOST
    } else {
        HWND_NOTOPMOST
    };
    let _ = SetWindowPos(
        hwnd,
        z_insert,
        0,
        0,
        0,
        0,
        SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
    );
    let _ = BringWindowToTop(hwnd);
    let _ = SetForegroundWindow(hwnd);

    if target_tid != 0 && target_tid != cur_tid {
        let _ = AttachThreadInput(cur_tid, target_tid, false);
    }
    if fg_tid != 0 && fg_tid != cur_tid {
        let _ = AttachThreadInput(cur_tid, fg_tid, false);
    }
}

fn open_or_focus_ui_window(
    shared: &Arc<Mutex<SharedState>>,
    ui_child: &mut Option<std::process::Child>,
    toggle_hide: bool,
    over_game: bool,
) {
    let mut child_alive = false;
    if let Some(ref mut child) = ui_child {
        match child.try_wait() {
            Ok(Some(_)) | Err(_) => {
                *ui_child = None;
            }
            Ok(None) => {
                child_alive = true;
            }
        }
    }

    if let Some(hwnd) = find_main_hwnd() {
        unsafe {
            let visible = IsWindowVisible(hwnd).as_bool() && !IsIconic(hwnd).as_bool();
            let is_fg = GetForegroundWindow() == hwnd;
            if toggle_hide && visible && is_fg {
                shared.lock().ui_visible = false;
                let _ = PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
                *MAIN_HWND_RAW.lock() = 0;
                *ui_child = None;
                let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
            } else {
                shared.lock().ui_visible = true;
                bring_hwnd_to_front_over_game(hwnd, over_game);
            }
        }
        return;
    }

    if child_alive {
        shared.lock().ui_visible = true;
        return;
    }

    shared.lock().ui_visible = true;

    if let Ok(exe) = std::env::current_exe() {
        if let Ok(child) = std::process::Command::new(exe).arg("--ui").spawn() {
            unsafe {
                let _ = AllowSetForegroundWindow(child.id());
            }
            *ui_child = Some(child);
            if over_game {
                std::thread::spawn(|| {
                    for _ in 0..20 {
                        std::thread::sleep(Duration::from_millis(75));
                        if let Some(hwnd) = find_main_hwnd() {
                            unsafe {
                                bring_hwnd_to_front_over_game(hwnd, true);
                            }
                            break;
                        }
                    }
                });
            }
        }
    }
}

pub fn run_headless_daemon(
    shared: Arc<Mutex<SharedState>>,
    stop_flag: Arc<AtomicBool>,
    open_ui_on_start: bool,
) {
    unsafe {
        let hinstance = GetModuleHandleW(None).unwrap_or_default();
        let class_name = w!("AmbiHDR_MsgWindowClass");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(msg_wnd_proc),
            hInstance: hinstance.into(),
            lpszClassName: class_name,
            ..Default::default()
        };
        RegisterClassW(&wc);

        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class_name,
            w!("AmbiHDR_MsgOnly"),
            WS_OVERLAPPEDWINDOW,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            HWND_MESSAGE,
            None,
            hinstance,
            None,
        )
        .unwrap_or(HWND::default());

        let (init_lang, init_profiles, init_active, init_hotkeys) = {
            let st = shared.lock();
            (
                st.config.lang.clone(),
                st.config
                    .profiles
                    .iter()
                    .map(|(n, _)| n.clone())
                    .collect::<Vec<_>>(),
                st.config.active_profile.clone(),
                st.config.global.hotkeys_enabled,
            )
        };

        let (rgba, w, h) = generate_tray_rgba();
        let icon = Icon::from_rgba(rgba, w, h).expect("tray icon rgba");
        let menu = build_tray_menu(&init_lang, &init_profiles, &init_active);

        let tray: Option<TrayIcon> = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .with_tooltip("AmbiHDR")
            .with_icon(icon)
            .build()
            .ok();

        let mut hotkeys_active = false;
        let update_hotkeys = |hwnd: HWND, enable: bool, currently_on: &mut bool| {
            if enable && !*currently_on {
                for i in 0..9i32 {
                    let _ = RegisterHotKey(
                        hwnd,
                        i + 1,
                        MOD_ALT | MOD_CONTROL | MOD_NOREPEAT,
                        (0x31 + i) as u32,
                    );
                }
                let _ = RegisterHotKey(
                    hwnd,
                    10,
                    MOD_ALT | MOD_CONTROL | MOD_NOREPEAT,
                    0x30,
                );
                let _ = RegisterHotKey(
                    hwnd,
                    11,
                    MOD_ALT | MOD_CONTROL | MOD_NOREPEAT,
                    0x60,
                );
                *currently_on = true;
            } else if !enable && *currently_on {
                for id in 1..=11i32 {
                    let _ = UnregisterHotKey(hwnd, id);
                }
                *currently_on = false;
            }
        };

        update_hotkeys(hwnd, init_hotkeys, &mut hotkeys_active);

        let ipc_sync_ev =
            CreateEventW(None, false, false, w!("Local\\AmbiHDR_IpcSync_Event_v1")).ok();

        let ipc_sync_raw = ipc_sync_ev.map(|h| h.0 as isize).unwrap_or(0);
        spawn_ipc_server(
            shared.clone(),
            stop_flag.clone(),
            Arc::new(move || {
                if ipc_sync_raw != 0 {
                    let _ = SetEvent(HANDLE(ipc_sync_raw as *mut core::ffi::c_void));
                }
            }),
        );

        let wait_handles: Vec<HANDLE> = ipc_sync_ev.into_iter().collect();

        let menu_rx = MenuEvent::receiver();
        let tray_ev_rx = TrayIconEvent::receiver();
        let mut msg = MSG::default();
        let mut ui_child: Option<std::process::Child> = None;
        if open_ui_on_start {
            open_or_focus_ui_window(&shared, &mut ui_child, false, false);
        }
        let mut last_tray_sig = (init_lang, init_profiles, init_active);

        let sync_daemon_ui_state = |tray_ref: &Option<TrayIcon>,
                                    last_sig: &mut (String, Vec<String>, String),
                                    hk_on: &mut bool| {
            let (lang, profiles, active, hk_enabled) = {
                let st = shared.lock();
                (
                    st.config.lang.clone(),
                    st.config
                        .profiles
                        .iter()
                        .map(|(n, _)| n.clone())
                        .collect::<Vec<_>>(),
                    st.config.active_profile.clone(),
                    st.config.global.hotkeys_enabled,
                )
            };
            update_hotkeys(hwnd, hk_enabled, hk_on);
            if last_sig.0 != lang || last_sig.1 != profiles || last_sig.2 != active {
                if let Some(ref t) = tray_ref {
                    t.set_menu(Some(Box::new(build_tray_menu(&lang, &profiles, &active))));
                }
                *last_sig = (lang, profiles, active);
            }
        };

        let switch_profile = |target_name: &str,
                              tray_ref: &Option<TrayIcon>,
                              last_sig: &mut (String, Vec<String>, String),
                              hk_on: &mut bool| {
            let cfg_to_save = {
                let mut st = shared.lock();
                if st.config.profiles.iter().any(|(n, _)| n == target_name) {
                    st.config.active_profile = target_name.to_string();
                    st.config_gen = st.config_gen.wrapping_add(1);
                }
                st.config.clone()
            };
            let _ = save_config(&cfg_to_save);
            sync_daemon_ui_state(tray_ref, last_sig, hk_on);
        };

        while !stop_flag.load(Ordering::Relaxed) {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == 0x8001 {
                    open_or_focus_ui_window(&shared, &mut ui_child, false, false);
                } else if msg.message == WM_HOTKEY {
                    let hk_id = msg.wParam.0 as i32;
                    if hk_id == 10 || hk_id == 11 {
                        open_or_focus_ui_window(&shared, &mut ui_child, true, true);
                    } else {
                        let idx = (hk_id as usize).saturating_sub(1);
                        let pname = shared
                            .lock()
                            .config
                            .profiles
                            .get(idx)
                            .map(|(n, _)| n.clone());
                        if let Some(name) = pname {
                            switch_profile(&name, &tray, &mut last_tray_sig, &mut hotkeys_active);
                        }
                    }
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }

            while let Ok(t_ev) = tray_ev_rx.try_recv() {
                if let TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                } = t_ev
                {
                    open_or_focus_ui_window(&shared, &mut ui_child, false, false);
                }
            }

            while let Ok(menu_ev) = menu_rx.try_recv() {
                let id = menu_ev.id.0.as_str();
                if id == "open" {
                    open_or_focus_ui_window(&shared, &mut ui_child, false, false);
                } else if id == "exit" {
                    close_all_ui_windows();
                    if let Some(mut ch) = ui_child.take() {
                        for _ in 0..10 {
                            if let Ok(Some(_)) = ch.try_wait() {
                                break;
                            }
                            std::thread::sleep(Duration::from_millis(15));
                        }
                        let _ = ch.kill();
                    }

                    stop_flag.store(true, Ordering::SeqCst);
                    std::thread::spawn(|| {
                        std::thread::sleep(Duration::from_millis(2500));
                        std::process::exit(0);
                    });
                } else if let Some(pname) = id.strip_prefix("prof:") {
                    switch_profile(pname, &tray, &mut last_tray_sig, &mut hotkeys_active);
                }
            }

            if let Some(ev) = ipc_sync_ev {
                if WaitForSingleObject(ev, 0).0 == 0 {
                    sync_daemon_ui_state(&tray, &mut last_tray_sig, &mut hotkeys_active);
                    if shared.lock().ui_visible && find_main_hwnd().is_none() {
                        open_or_focus_ui_window(&shared, &mut ui_child, false, false);
                    }
                }
            }

            let _ = MsgWaitForMultipleObjects(Some(&wait_handles), false, INFINITE, QS_ALLINPUT);
        }

        update_hotkeys(hwnd, false, &mut hotkeys_active);
        if let Some(ev) = ipc_sync_ev {
            let _ = CloseHandle(ev);
        }
        std::mem::forget(tray);
        if !hwnd.0.is_null() {
            let _ = DestroyWindow(hwnd);
        }
    }
}