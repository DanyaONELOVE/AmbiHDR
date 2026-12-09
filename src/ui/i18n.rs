//! AmbiHDR — localization (RU / EN) and Windows registry startup management.

/// Return a localized string by key (zero-allocation, &'static str).
#[inline]
pub fn tr(lang: &str, key: &str) -> &'static str {
    let is_ru = lang == "ru";
    match key {
        "corner_TR" => if is_ru { "Верх-Право" } else { "Top-Right" },
        "corner_TL" => if is_ru { "Верх-Лево" } else { "Top-Left" },
        "corner_BL" => if is_ru { "Низ-Лево" } else { "Bottom-Left" },
        "corner_BR" => if is_ru { "Низ-Право" } else { "Bottom-Right" },

        "status_starting" => if is_ru { "Запуск..." } else { "Starting..." },
        "start_cw" => if is_ru { "СТАРТ ↻" } else { "START ↻" },
        "start_ccw" => if is_ru { "СТАРТ ↺" } else { "START ↺" },

        "sec_conn" => if is_ru { "ПОДКЛЮЧЕНИЕ И ПОТОК" } else { "CONNECTION & STREAM" },
        "lbl_com" => if is_ru { "COM-порт:" } else { "COM Port:" },
        "btn_refresh" => if is_ru { "Обновить" } else { "Refresh" },
        "hint_com" => if is_ru { "Автопереподключение при смене" } else { "Auto-reconnect on change" },
        "lbl_baud" => if is_ru { "Скорость (бод):" } else { "Baud Rate:" },
        "hint_baud" => if is_ru { "Должна совпадать со скетчем" } else { "Must match microcontroller sketch" },
        "lbl_order" => if is_ru { "Порядок цветов:" } else { "Color Order:" },
        "hint_order" => if is_ru { "Порядок RGB (W всегда 4-й)" } else { "RGB order (W is always 4th)" },
        "lbl_fps" => if is_ru { "Частота захвата (FPS):" } else { "Capture Rate (FPS):" },
        "chk_rgbw" => if is_ru { "Белый канал RGBW (4 байта/LED)" } else { "RGBW White Channel (4 bytes/LED)" },
        "hint_rgbw" => if is_ru { "Отключите для обычных 3-канальных RGB-лент" } else { "Uncheck for standard 3-channel RGB strips" },
        "sec_rgb_bal" => if is_ru { "Баланс кристаллов R / G / B:" } else { "RGB Crystal Balance:" },
        "tip_rgb_bal" => if is_ru {
            "Калибровка яркости цветных диодов R, G, B. В режиме RGBW применяется только к чистому цвету (после вычитания белого W), поэтому не окрашивает белый свет."
        } else {
            "Per-channel brightness calibration for R, G, B LEDs. In RGBW mode it is applied only to pure color channels (after subtracting W), keeping pure white uncolored."
        },

        "sec_geom" => if is_ru { "ГЕОМЕТРИЯ И ЛЕНТА" } else { "GEOMETRY & LED STRIP" },
        "lbl_leds" => if is_ru { "Диоды (Верх / Низ / Бок):" } else { "LEDs (Top / Bottom / Side):" },
        "lbl_dir" => if is_ru { "Направление ленты:" } else { "Strip Direction:" },
        "rad_ccw" => if is_ru { "Против часовой ↺" } else { "Counter-clockwise ↺" },
        "rad_cw" => if is_ru { "По часовой ↻" } else { "Clockwise ↻" },
        "lbl_gap_x" => if is_ru { "Отступ углов (верх/низ):" } else { "Corner gap (top/bottom):" },
        "lbl_gap_yt" => if is_ru { "Отступ углов (бока верх):" } else { "Corner gap (sides top):" },
        "lbl_gap_yb" => if is_ru { "Отступ углов (бока низ):" } else { "Corner gap (sides bottom):" },
        "lbl_depth_x" => if is_ru { "Глубина захвата (бока):" } else { "Capture depth (sides):" },
        "lbl_depth_y" => if is_ru { "Глубина захвата (верх/низ):" } else { "Capture depth (top/bottom):" },
        "lbl_gap_bot" => if is_ru { "Центр. разрыв (низ, LED):" } else { "Center gap (bottom, LEDs):" },
        "lbl_corner" => if is_ru { "Стартовый угол (где находится 1-й диод):" } else { "Start corner (where LED #1 is located):" },
        "btn_ov_show" => if is_ru { "Показать сетку поверх экрана" } else { "Show overlay grid on screen" },
        "btn_ov_hide" => if is_ru { "Скрыть сетку поверх экрана" } else { "Hide overlay grid" },

        "pipe_1_title" => if is_ru { "1. Выборка цвета из зоны:" } else { "1. Zone Color Sampling:" },
        "pipe_1_tip" => if is_ru {
            "Средний цвет — смешивает все пиксели зоны в линейном свете.\nДоминирующий — выделяет главный насыщенный цвет (яркие акценты без размытия в серый)."
        } else {
            "Average color — blends all pixels in the zone in linear light.\nDominant — extracts the main saturated color (vivid accents without washing out to gray)."
        },
        "pipe_1_avg" => if is_ru { "Средний цвет" } else { "Average color" },
        "pipe_1_dom" => if is_ru { "Доминирующий" } else { "Dominant" },

        "pipe_2_black" => if is_ru { "2. Мёртвая зона чёрного:" } else { "2. Black Level / Noise Gate:" },
        "pipe_2_black_tip" => if is_ru {
            "Мягкий порог отсечения в линейном свете (0.0% – 10.0%). Гасит серый шум сжатия видео и тёмных сцен, позволяя ленте полностью выключаться в темноте без задирания гаммы. Рекомендуемое значение: 0.5% – 1.2%"
        } else {
            "Soft linear black threshold (0.0% – 10.0%). Suppresses dark video compression noise so LEDs turn off cleanly in dark scenes without cranking up gamma. Recommended: 0.5% – 1.2%"
        },
        "pipe_2_title" => if is_ru { "Множитель яркости / HDR:" } else { "Brightness / HDR Multiplier:" },
        "pipe_2_tip" => if is_ru {
            "Перцептивный множитель входящего сигнала (в линейном свете применяется как значение^2.2). Низкие значения приглушают сигнал, чтобы яркие сцены не превращались в сплошной белый свет на стене, а сохраняли оттенок. Высокие — разгоняют слабый сигнал, вытягивая тёмные детали (рекомендуется в связке с ACES). Рекомендуемое значение: 1.0 - 1.2"
        } else {
            "Perceptual multiplier for incoming signal (applied as value^2.2 in linear light). Lower values dim bright scenes so they keep their hue instead of clipping to solid white. Higher values boost dark details (best paired with ACES). Recommended: 1.0 - 1.2"
        },

        "pipe_3_title" => if is_ru { "3. Тонемаппинг (ACES):" } else { "3. Tonemapping (ACES):" },
        "pipe_3_tip" => if is_ru {
            "Линейный — точная передача яркости 1:1.\nACES S-кривая — мягко поджимает самые тёмные тени к чистому нулю и плавно притормаживает яркие пики перед 1.0, делая переходы в контрастных сценах киношными и объёмными."
        } else {
            "Linear — exact 1:1 brightness mapping.\nACES S-curve — softly compresses deep shadows toward zero and smoothly rolls off bright highlights before 1.0 for cinematic contrast."
        },
        "pipe_3_lin" => if is_ru { "Линейный" } else { "Linear" },
        "pipe_3_aces" => if is_ru { "ACES S-кривая" } else { "ACES S-curve" },

        "pipe_4_title" => if is_ru { "4. Насыщенность (Saturation):" } else { "4. Saturation:" },
        "pipe_4_tip" => if is_ru {
            "Усиливает сочность цветов в линейном RGB (с сохранением воспринимаемой яркости Rec.709) до применения гаммы и выделения белого канала."
        } else {
            "Boosts color vibrancy in linear RGB (preserving Rec.709 luminance) before gamma correction and white channel extraction."
        },

        "pipe_5_w_title" => if is_ru { "5. Яркость белого канала (W):" } else { "5. White Channel Gain (W):" },
        "pipe_5_w_tip" => if is_ru {
            "Яркость выделенного белого канала (W) независимо от цветных диодов (применяется после гаммы и вычитания W из RGB).\n0.0 — полностью гасит белый и серый фон (остаются только чистые цветные акценты).\n1.0 — стандартная передача.\n>1.0 — усиливает белый свет."
        } else {
            "Brightness of the dedicated white channel (W) independent of RGB LEDs (applied after gamma and subtracting W from RGB).\n0.0 — completely suppresses white & gray background (pure color accents only).\n1.0 — standard output.\n>1.0 — boosts white light."
        },
        "pipe_5_gam_sub" => if is_ru { "Гамма:" } else { "Gamma:" },
        "pipe_5_gam_main" => if is_ru { "5. Гамма:" } else { "5. Gamma:" },
        "pipe_5_gam_tip" => if is_ru {
            "Нелинейная коррекция для светодиодов (применяется ко всему RGB до выделения W; рекомендуемое значение: 2.2 — физически линейный отклик ШИМ). Чем выше гамма, тем сильнее прижимаются тёмные и средние тона, но цвета становятся глубже."
        } else {
            "Non-linear LED gamma correction (applied to full RGB before W extraction; recommended: 2.2 for physically linear PWM response). Higher values crush dark and mid tones while making colors deeper."
        },
        "pipe_5_smooth" => if is_ru { "Плавность:" } else { "Smoothness:" },
        "pipe_5_smooth_tip" => if is_ru {
            "Экспоненциальное сглаживание переходов между кадрами на финальном выходе (после гаммы и разделения на каналы)."
        } else {
            "Exponential frame-to-frame transition smoothing applied at the final output stage (after gamma and channel splitting)."
        },

        "sec_profiles" => if is_ru { "ПРОФИЛИ" } else { "PROFILES" },
        "new_prof_hint" => if is_ru { "Название профиля..." } else { "Profile name..." },
        "btn_save_prof" => if is_ru { "Сохранить профиль" } else { "Save profile" },
        "btn_save_prof_dirty" => if is_ru { "Сохранить профиль *" } else { "Save profile *" },

        "sec_prof_opts" => if is_ru { "ПАРАМЕТРЫ ПРОФИЛЯ" } else { "PROFILE OPTIONS" },
        "chk_crop" => if is_ru { "Автообрезка полос (21:9)" } else { "Auto-crop black bars (21:9)" },
        "sec_system" => if is_ru { "СИСТЕМА" } else { "SYSTEM" },
        "chk_autostart" => if is_ru { "Автозапуск (в трей)" } else { "Start with Windows (tray)" },
        "chk_hotkeys" => if is_ru { "Глобальные хоткеи" } else { "Global hotkeys" },
        "tip_hotkeys" => if is_ru {
            "Ctrl + Alt + 1..9 — быстрое переключение профилей 1–9.\nCtrl + Alt + 0 — показать/скрыть окно настроек."
        } else {
            "Ctrl + Alt + 1..9 — instantly switch profiles 1–9.\nCtrl + Alt + 0 — show/hide the settings window."
        },
        "lbl_lang" => if is_ru { "Язык / Language:" } else { "Language / Язык:" },

        "tray_open" => if is_ru { "Открыть AmbiHDR" } else { "Open AmbiHDR" },
        "tray_profiles" => if is_ru { "Профили" } else { "Profiles" },
        "tray_exit" => if is_ru { "Выход (погасить ленту)" } else { "Exit (turn off LEDs)" },
        _ => "",
    }
}

// ── Windows Registry Startup (HKCU\Software\Microsoft\Windows\CurrentVersion\Run) ──

#[cfg(windows)]
fn is_startup_approved_disabled() -> bool {
    use windows::core::w;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ,
        REG_BINARY, REG_VALUE_TYPE,
    };

    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run"),
            0,
            KEY_READ,
            &mut hkey,
        )
        .is_err()
        {
            return false;
        }
        let mut reg_type = REG_VALUE_TYPE::default();
        let mut buf = [0u8; 12];
        let mut size = buf.len() as u32;
        let disabled = RegQueryValueExW(
            hkey,
            w!("AmbiHDR"),
            None,
            Some(&mut reg_type),
            Some(buf.as_mut_ptr()),
            Some(&mut size),
        )
        .is_ok()
            && reg_type == REG_BINARY
            && size >= 1
            && (buf[0] & 1) == 1;
        let _ = RegCloseKey(hkey);
        disabled
    }
}

#[cfg(windows)]
fn clear_startup_approved() {
    use windows::core::w;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegDeleteValueW, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE,
    };

    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run"),
            0,
            KEY_SET_VALUE,
            &mut hkey,
        )
        .is_ok()
        {
            let _ = RegDeleteValueW(hkey, w!("AmbiHDR"));
            let _ = RegCloseKey(hkey);
        }
    }
}

#[cfg(windows)]
pub fn is_autostart_enabled() -> bool {
    use windows::core::w;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ, REG_SZ,
        REG_VALUE_TYPE,
    };

    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run"),
            0,
            KEY_READ,
            &mut hkey,
        )
        .is_err()
        {
            return false;
        }
        let mut reg_type = REG_VALUE_TYPE::default();
        let mut size: u32 = 0;
        let in_run = RegQueryValueExW(
            hkey,
            w!("AmbiHDR"),
            None,
            Some(&mut reg_type),
            None,
            Some(&mut size),
        )
        .is_ok()
            && reg_type == REG_SZ
            && size > 2;
        let _ = RegCloseKey(hkey);
        in_run && !is_startup_approved_disabled()
    }
}

#[cfg(not(windows))]
pub fn is_autostart_enabled() -> bool {
    false
}

#[cfg(windows)]
pub fn set_autostart(enabled: bool) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::w;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegSetValueExW, HKEY, HKEY_CURRENT_USER,
        KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ,
    };

    unsafe {
        let mut hkey = HKEY::default();
        let open_err = RegCreateKeyExW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run"),
            0,
            None,
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut hkey,
            None,
        );
        if open_err.is_err() {
            return Err(format!("RegCreateKeyExW: {:?}", open_err));
        }

        let res = if enabled {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            let exe_str = exe.to_string_lossy();
            let clean_exe = exe_str.strip_prefix(r"\\?\").unwrap_or(&exe_str);
            let cmd = format!("\"{clean_exe}\" --minimized");
            let wide: Vec<u16> = std::ffi::OsStr::new(&cmd)
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
            let bytes = std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2);
            let err = RegSetValueExW(hkey, w!("AmbiHDR"), 0, REG_SZ, Some(bytes));
            if err.is_err() {
                Err(format!("RegSetValueExW: {:?}", err))
            } else {
                clear_startup_approved();
                Ok(())
            }
        } else {
            let _ = RegDeleteValueW(hkey, w!("AmbiHDR"));
            clear_startup_approved();
            Ok(())
        };

        let _ = RegCloseKey(hkey);
        res
    }
}

#[cfg(not(windows))]
pub fn set_autostart(_enabled: bool) -> Result<(), String> {
    Ok(())
}