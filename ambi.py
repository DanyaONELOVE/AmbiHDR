import tkinter as tk
from tkinter import simpledialog
import threading, time, serial, dxcam, queue, json, os, ctypes, gc
import serial.tools.list_ports
import numpy as np
import sys
import pystray
from PIL import Image, ImageDraw, ImageTk
import ctypes.wintypes
import winreg
import locale

RUN_REG_PATH = r"Software\Microsoft\Windows\CurrentVersion\Run"
APP_REG_NAME = "AmbiHDR"

IS_COMPILED = getattr(sys, "frozen", False) or ("__compiled__" in globals())
APP_DIR = os.path.dirname(os.path.abspath(sys.argv[0])) if IS_COMPILED else os.path.dirname(os.path.abspath(__file__))
CONFIG_FILE = os.path.join(APP_DIR, "config.json")


def detect_system_lang():
    try:
        if os.name == "nt":
            lang_id = ctypes.windll.kernel32.GetUserDefaultUILanguage()
            primary_lang = lang_id & 0x3FF
            # 0x19=ru, 0x22=uk, 0x23=be, 0x3F=kk
            if primary_lang in (0x19, 0x22, 0x23, 0x3F):
                return "ru"
            return "en"
        loc = (locale.getdefaultlocale()[0] or "").lower()
        if loc.startswith(("ru", "uk", "be", "kk")):
            return "ru"
    except Exception:
        pass
    return "en"


TRANSLATIONS = {
    "ru": {
        "prof_universal": "Универсальный",
        "prof_cinema": "Кино 21:9",
        "prof_games": "Игры",
        "prof_night": "Ночь (мягкий)",

        "corner_TR": "Верх-Право",
        "corner_TL": "Верх-Лево",
        "corner_BL": "Низ-Лево",
        "corner_BR": "Низ-Право",
        "corner_btn_TL": "↖ Верх-Лево",
        "corner_btn_TR": "↗ Верх-Право",
        "corner_btn_BL": "↙ Низ-Лево",
        "corner_btn_BR": "↘ Низ-Право",

        "status_starting": "Запуск...",
        "status_running": "Работает -> {port} [{mode}] ({rfps}/{tfps} FPS{crop})",
        "status_static": "Работает -> {port} [{mode}] (Статика: {rfps} FPS{crop})",
        "status_cpu_overload": "Перегрузка CPU: {rfps}/{tfps} FPS (снизьте FPS)",
        "status_crop_tag": " | Полосы: -{pct}%",
        "status_error": "Ошибка: {err}",
        "status_zone_hover": "Зона LED #{idx} / {total}",
        "status_global_saved": "Общие настройки сохранены",
        "status_save_err": "Ошибка сохранения: {err}",
        "status_prof_saved": "Сохранено в профиль «{name}»",
        "status_prof_saved_short": "Сохранено в «{name}»",
        "status_prof_active": "Активен профиль «{name}»",
        "status_prof_selected": "Профиль «{name}»",
        "status_prof_created": "Создан профиль «{name}»",
        "status_prof_last_err": "Нельзя удалить последний профиль",
        "status_prof_reordered": "Порядок профилей обновлён",
        "status_autostart_on": "Автозапуск с Windows: ВКЛ",
        "status_autostart_off": "Автозапуск с Windows: ВЫКЛ",
        "status_autostart_err": "Ошибка автозапуска: {err}",
        "status_port": "Порт: {val}",
        "status_baud": "Скорость: {val} бод",
        "status_order": "Порядок каналов: {val}",
        "status_rgbw_on": "RGBW 4-байта (6000K): ВКЛ",
        "status_rgbw_off": "RGB 3-байта: ВКЛ",
        "status_rgb_bal_saved": "Баланс белого RGB сохранён",
        "status_leds_updated": "Лента: верх {top}, низ {bot}, бок {side} ({total} LED)",
        "status_dir_cw": "Направление: по часовой",
        "status_dir_ccw": "Направление: против часовой",
        "status_start_corner": "Старт ленты: {corner}",

        "start_cw": "СТАРТ ↻",
        "start_ccw": "СТАРТ ↺",

        "sec_conn": "ПОДКЛЮЧЕНИЕ И ПОТОК",
        "lbl_com": "COM-порт:",
        "menu_refresh_ports": "Обновить список",
        "hint_com": "Автопереподключение при смене",
        "lbl_baud": "Скорость (бод):",
        "hint_baud": "Должна совпадать со скетчем",
        "lbl_order": "Порядок цветов:",
        "hint_order": "Порядок RGB (W всегда 4-й)",
        "lbl_fps": "Частота захвата (FPS):",
        "chk_rgbw": "Белый канал RGBW (6000K, 4 байта/LED)",
        "hint_rgbw": "Отключите для обычных 3-канальных RGB-лент",

        "sec_geom": "ГЕОМЕТРИЯ И ЛЕНТА",
        "lbl_leds": "Диоды (Верх / Низ / Бок):",
        "lbl_dir": "Направление ленты:",
        "rad_ccw": "Против часовой ↺",
        "rad_cw": "По часовой ↻",
        "lbl_gap_x": "Отступ углов (верх/низ):",
        "lbl_gap_yt": "Отступ углов (бока верх):",
        "lbl_gap_yb": "Отступ углов (бока низ):",
        "lbl_depth_x": "Глубина захвата (бока):",
        "lbl_depth_y": "Глубина захвата (верх/низ):",
        "lbl_gap_bot": "Центр. разрыв (низ, LED):",
        "lbl_corner": "Стартовый угол (где находится 1-й диод):",
        "btn_ov_show": "Показать сетку поверх экрана",
        "btn_ov_hide": "Скрыть сетку поверх экрана",

        "pipe_1_title": "1. Выборка цвета из зоны:",
        "pipe_1_tip": "Средний цвет — смешивает все пиксели зоны.\nДоминирующий — выделяет главный насыщенный цвет (яркие акценты без размытия в серый).",
        "pipe_1_avg": "Средний цвет",
        "pipe_1_dom": "Доминирующий",

        "pipe_2_title": "2. Множитель яркости / HDR:",
        "pipe_2_tip": "Линейный множитель входящего сигнала. Низкие значения приглушают сигнал, чтобы яркие сцены не превращались в сплошной белый свет на стене, а сохраняли оттенок. Высокие — разгоняют слабый сигнал, вытягивая тёмные детали, но всё яркое упирается в потолок (рекомендуется использовать в связке с ACES). Рекомендуемое значение: 1.0 - 1.20",

        "pipe_3_title": "3. Тонемаппинг (ACES):",
        "pipe_3_tip": "Линейный — точная передача яркости 1:1.\nACES S-кривая — мягко поджимает самые тёмные тени к чистому нулю и плавно притормаживает яркие пики перед 1.0, делая переходы в контрастных сценах киношными и объёмными. Рекомендуется в паре с повышенным значением HDR.",
        "pipe_3_lin": "Линейный",
        "pipe_3_aces": "ACES S-кривая",

        "pipe_4_title": "4. Насыщенность (Saturation):",
        "pipe_4_tip": "Усиливает сочность цветов.",

        "pipe_5_w_title": "5. Яркость белого канала (W):",
        "pipe_5_w_tip": "Яркость выделенного белого канала (W) независимо от цветных диодов.\n0.0 — полностью гасит белый и серый фон (остаются только чистые цветные акценты).\n1.0 — стандартная передача.\n>1.0 — усиливает белый свет.",
        "pipe_5_gam_sub": "Гамма:",
        "pipe_5_gam_main": "5. Гамма:",
        "pipe_5_gam_tip": "Нелинейная коррекция для светодиодов (рекомендуемое значение: 2.2). Чем выше гамма, тем сильнее прижимаются тёмные и средние тона (в тёмных сценах лента тухнет почти в ноль), но цвета становятся глубже.",
        "pipe_5_smooth": "Плавность:",
        "pipe_5_smooth_tip": "Сглаживание переходов между кадрами.",

        "sec_profiles": "ПРОФИЛИ",
        "dlg_new_prof_title": "Новый профиль",
        "dlg_new_prof_prompt": "Введите название профиля:",
        "btn_save_prof": "Сохранить профиль",
        "btn_save_prof_dirty": "Сохранить профиль *",

        "sec_prof_opts": "ПАРАМЕТРЫ ПРОФИЛЯ",
        "chk_crop": "Автообрезка полос\n(формат 21:9)",
        "chk_hide": "Скрывать окно\nот захвата экрана",
        "sec_system": "СИСТЕМА",
        "chk_autostart": "Автозапуск с Windows\n(свёрнутым в трей)",
        "chk_hotkeys": "Глобальные хоткеи\nпрофилей",
        "tip_hotkeys": "Ctrl + Alt + 1..9 — быстрое переключение профилей 1–9 из любого окна или полноэкранной игры. Отключите, если комбинации конфликтуют с другими программами.",
        "status_hotkeys_on": "Глобальные хоткеи: ВКЛ (Ctrl+Alt+1..9)",
        "status_hotkeys_off": "Глобальные хоткеи: ВЫКЛ",
        "lbl_lang": "Язык / Language:",

        "tray_open": "Открыть AmbiHDR",
        "tray_profiles": "Профили",
        "tray_exit": "Выход (погасить ленту)",
    },
    "en": {
        "prof_universal": "Universal",
        "prof_cinema": "Cinema 21:9",
        "prof_games": "Games",
        "prof_night": "Night (Soft)",

        "corner_TR": "Top-Right",
        "corner_TL": "Top-Left",
        "corner_BL": "Bottom-Left",
        "corner_BR": "Bottom-Right",
        "corner_btn_TL": "↖ Top-Left",
        "corner_btn_TR": "↗ Top-Right",
        "corner_btn_BL": "↙ Bottom-Left",
        "corner_btn_BR": "↘ Bottom-Right",

        "status_starting": "Starting...",
        "status_running": "Running -> {port} [{mode}] ({rfps}/{tfps} FPS{crop})",
        "status_static": "Running -> {port} [{mode}] (Static: {rfps} FPS{crop})",
        "status_cpu_overload": "CPU Overload: {rfps}/{tfps} FPS (lower FPS)",
        "status_crop_tag": " | Bars: -{pct}%",
        "status_error": "Error: {err}",
        "status_zone_hover": "LED Zone #{idx} / {total}",
        "status_global_saved": "Global settings saved",
        "status_save_err": "Save error: {err}",
        "status_prof_saved": "Saved to profile «{name}»",
        "status_prof_saved_short": "Saved to «{name}»",
        "status_prof_active": "Active profile «{name}»",
        "status_prof_selected": "Profile «{name}»",
        "status_prof_created": "Created profile «{name}»",
        "status_prof_last_err": "Cannot delete the last profile",
        "status_prof_reordered": "Profile order updated",
        "status_autostart_on": "Start with Windows: ON",
        "status_autostart_off": "Start with Windows: OFF",
        "status_autostart_err": "Autostart error: {err}",
        "status_port": "Port: {val}",
        "status_baud": "Baud rate: {val}",
        "status_order": "Channel order: {val}",
        "status_rgbw_on": "RGBW 4-byte (6000K): ON",
        "status_rgbw_off": "RGB 3-byte: ON",
        "status_rgb_bal_saved": "RGB white balance saved",
        "status_leds_updated": "Strip: top {top}, bot {bot}, side {side} ({total} LED)",
        "status_dir_cw": "Direction: clockwise",
        "status_dir_ccw": "Direction: counter-clockwise",
        "status_start_corner": "Start corner: {corner}",

        "start_cw": "START ↻",
        "start_ccw": "START ↺",

        "sec_conn": "CONNECTION & STREAM",
        "lbl_com": "COM Port:",
        "menu_refresh_ports": "Refresh list",
        "hint_com": "Auto-reconnect on change",
        "lbl_baud": "Baud Rate:",
        "hint_baud": "Must match microcontroller sketch",
        "lbl_order": "Color Order:",
        "hint_order": "RGB order (W is always 4th)",
        "lbl_fps": "Capture Rate (FPS):",
        "chk_rgbw": "RGBW White Channel (6000K, 4 bytes/LED)",
        "hint_rgbw": "Uncheck for standard 3-channel RGB strips",

        "sec_geom": "GEOMETRY & LED STRIP",
        "lbl_leds": "LEDs (Top / Bottom / Side):",
        "lbl_dir": "Strip Direction:",
        "rad_ccw": "Counter-clockwise ↺",
        "rad_cw": "Clockwise ↻",
        "lbl_gap_x": "Corner gap (top/bottom):",
        "lbl_gap_yt": "Corner gap (sides top):",
        "lbl_gap_yb": "Corner gap (sides bottom):",
        "lbl_depth_x": "Capture depth (sides):",
        "lbl_depth_y": "Capture depth (top/bottom):",
        "lbl_gap_bot": "Center gap (bottom, LEDs):",
        "lbl_corner": "Start corner (where LED #1 is located):",
        "btn_ov_show": "Show overlay grid on screen",
        "btn_ov_hide": "Hide overlay grid",

        "pipe_1_title": "1. Zone Color Sampling:",
        "pipe_1_tip": "Average color — blends all pixels in the zone.\nDominant — extracts the main saturated color (vivid accents without washing out to gray).",
        "pipe_1_avg": "Average color",
        "pipe_1_dom": "Dominant",

        "pipe_2_title": "2. Brightness / HDR Multiplier:",
        "pipe_2_tip": "Linear multiplier for incoming signal. Lower values dim bright scenes so they keep their hue instead of clipping to solid white. Higher values boost dark details (best paired with ACES). Recommended: 1.0 - 1.20",

        "pipe_3_title": "3. Tonemapping (ACES):",
        "pipe_3_tip": "Linear — exact 1:1 brightness mapping.\nACES S-curve — softly compresses deep shadows toward zero and smoothly rolls off bright highlights before 1.0 for cinematic contrast. Recommended with boosted HDR.",
        "pipe_3_lin": "Linear",
        "pipe_3_aces": "ACES S-curve",

        "pipe_4_title": "4. Saturation:",
        "pipe_4_tip": "Boosts color vibrancy.",

        "pipe_5_w_title": "5. White Channel Gain (W):",
        "pipe_5_w_tip": "Brightness of the dedicated white channel (W) independent of RGB LEDs.\n0.0 — completely suppresses white & gray background (pure color accents only).\n1.0 — standard output.\n>1.0 — boosts white light.",
        "pipe_5_gam_sub": "Gamma:",
        "pipe_5_gam_main": "5. Gamma:",
        "pipe_5_gam_tip": "Non-linear LED gamma correction (recommended: 2.2). Higher values crush dark and mid tones (turning off LEDs in dark scenes) while making colors deeper.",
        "pipe_5_smooth": "Smoothness:",
        "pipe_5_smooth_tip": "Frame-to-frame transition smoothing.",

        "sec_profiles": "PROFILES",
        "dlg_new_prof_title": "New Profile",
        "dlg_new_prof_prompt": "Enter profile name:",
        "btn_save_prof": "Save profile",
        "btn_save_prof_dirty": "Save profile *",

        "sec_prof_opts": "PROFILE OPTIONS",
        "chk_crop": "Auto-crop black bars\n(21:9 aspect ratio)",
        "chk_hide": "Exclude window\nfrom screen capture",
        "sec_system": "SYSTEM",
        "chk_autostart": "Start with Windows\n(minimized to tray)",
        "chk_hotkeys": "Global profile\nhotkeys",
        "tip_hotkeys": "Ctrl + Alt + 1..9 — instantly switch profiles 1–9 from any window or fullscreen game. Disable if shortcuts conflict with other apps.",
        "status_hotkeys_on": "Global hotkeys: ON (Ctrl+Alt+1..9)",
        "status_hotkeys_off": "Global hotkeys: OFF",
        "lbl_lang": "Language / Язык:",

        "tray_open": "Open AmbiHDR",
        "tray_profiles": "Profiles",
        "tray_exit": "Exit (turn off LEDs)",
    }
}

current_lang = detect_system_lang()


def tr(key, **kwargs):
    lang_dict = TRANSLATIONS.get(current_lang, TRANSLATIONS["en"])
    text = lang_dict.get(key, TRANSLATIONS["en"].get(key, key))
    if kwargs:
        try:
            return text.format(**kwargs)
        except Exception:
            return text
    return text


DEFAULT_GLOBAL = {
    "lang": None,
    "hotkeys_enabled": True,
    "port": "COM9",
    "baud": 500000,
    "fps": 55,
    "leds_x_top": 61,
    "leds_x_bot": 61,
    "leds_y": 33,
    "start_corner": "TR",
    "clockwise": False,
    "color_order": "RGB",
    "rgbw_mode": True,
    "rgbw_4byte": True,
    "rgb_bal_r": 1.0,
    "rgb_bal_g": 1.0,
    "rgb_bal_b": 1.0,
    "gap_x": 1.1,
    "gap_bot_center": 0.0,
    "gap_y_top": 1.5,
    "gap_y_bot": 0.9,
    "depth_x": 0.10,
    "depth_y": 0.14
}

BASE_PROFILE_TEMPLATE = {
    "dominant": False,
    "hdr": 1.05,
    "aces": False,
    "sat": 1.25,
    "white_gain": 1.0,
    "gamma": 2.2,
    "smooth": 0.35,
    "crop": True,
    "hide_capture": True
}


def make_default_profiles(lang):
    d = TRANSLATIONS.get(lang, TRANSLATIONS["en"])
    return {
        d["prof_universal"]: {**BASE_PROFILE_TEMPLATE},
        d["prof_cinema"]: {**BASE_PROFILE_TEMPLATE, "hdr": 1.15, "aces": True, "gamma": 2.4, "smooth": 0.45},
        d["prof_games"]: {**BASE_PROFILE_TEMPLATE, "sat": 1.30, "gamma": 2.1, "smooth": 0.25, "crop": False},
        d["prof_night"]: {**BASE_PROFILE_TEMPLATE, "hdr": 0.75, "aces": True, "sat": 1.15, "gamma": 2.5, "smooth": 0.50},
    }


COLOR_ORDERS = {
    "RGB": (0, 1, 2),
    "GRB": (1, 0, 2),
    "BRG": (2, 0, 1),
    "RBG": (0, 2, 1),
    "GBR": (1, 2, 0),
    "BGR": (2, 1, 0),
}

CORNER_KEYS = ("TR", "TL", "BL", "BR")


_mutex_handle = None
_wakeup_event = None
if os.name == "nt":
    kernel32 = ctypes.windll.kernel32
    _mutex_handle = kernel32.CreateMutexW(None, False, "Global\\AmbiHDR_SingleInstance_Mutex_v1")
    already_running = (kernel32.GetLastError() == 183)  # ERROR_ALREADY_EXISTS
    _wakeup_event = kernel32.CreateEventW(None, False, False, "Global\\AmbiHDR_Wakeup_Event_v1")
    if already_running:
        if _wakeup_event:
            kernel32.SetEvent(_wakeup_event)
        sys.exit(0)


def migrate_global_dict(g, src):
    for k in g:
        if k in src:
            g[k] = src[k]
    if "leds_x" in src:
        if "leds_x_top" not in src:
            g["leds_x_top"] = src["leds_x"]
        if "leds_x_bot" not in src:
            g["leds_x_bot"] = src["leds_x"]
    if g.get("color_order") not in COLOR_ORDERS:
        g["color_order"] = "RGB"
    if g.get("start_corner") not in CORNER_KEYS:
        g["start_corner"] = "TR"
    g["rgbw_4byte"] = bool(g.get("rgbw_mode", True))


def load_all_config():
    global current_lang
    g = DEFAULT_GLOBAL.copy()
    detected = detect_system_lang()
    g["lang"] = detected
    current_lang = detected

    profiles = make_default_profiles(current_lang)
    active_prof = next(iter(profiles.keys()))

    if os.path.exists(CONFIG_FILE):
        try:
            with open(CONFIG_FILE, "r", encoding="utf-8") as f:
                saved = json.load(f)
            if isinstance(saved, dict):
                if "global" in saved and "profiles" in saved:
                    migrate_global_dict(g, saved["global"])
                    if g.get("lang") in TRANSLATIONS:
                        current_lang = g["lang"]
                    else:
                        g["lang"] = current_lang
                    if isinstance(saved["profiles"], dict) and saved["profiles"]:
                        profiles = {}
                        for pname, pdata in saved["profiles"].items():
                            merged = BASE_PROFILE_TEMPLATE.copy()
                            if isinstance(pdata, dict):
                                merged.update(pdata)
                            profiles[pname] = merged
                    if saved.get("active_profile") in profiles:
                        active_prof = saved["active_profile"]
                    else:
                        active_prof = next(iter(profiles.keys()))
                else:
                    migrate_global_dict(g, saved)
                    if g.get("lang") in TRANSLATIONS:
                        current_lang = g["lang"]
                    migrated = BASE_PROFILE_TEMPLATE.copy()
                    for k in migrated:
                        if k in saved:
                            migrated[k] = saved[k]
                    first_key = next(iter(profiles.keys()))
                    profiles[first_key] = migrated
                    active_prof = first_key
        except Exception as e:
            print(f"Error reading {CONFIG_FILE}: {e}")

    return g, profiles, active_prof


g_cfg, profiles_cfg, active_profile_name = load_all_config()
cfg = {}
cfg.update(g_cfg)
cfg.update(profiles_cfg[active_profile_name])

state_lock = threading.Lock()


def get_total_leds():
    lx_t = max(1, int(cfg["leds_x_top"]))
    lx_b = max(0, int(cfg["leds_x_bot"]))
    ly = max(1, int(cfg["leds_y"]))
    return lx_t + lx_b + ly * 2


def is_profile_dirty():
    saved_prof = profiles_cfg.get(active_profile_name)
    if not saved_prof:
        return False
    for k, v in saved_prof.items():
        cur_v = cfg.get(k)
        if isinstance(v, float) or isinstance(cur_v, float):
            if abs(float(cur_v) - float(v)) > 1e-4:
                return True
        elif cur_v != v:
            return True
    return False


def _write_config_atomic(payload, do_fsync=False):
    tmp_file = CONFIG_FILE + ".tmp"
    with open(tmp_file, "w", encoding="utf-8") as f:
        json.dump(payload, f, indent=4, ensure_ascii=False)
        if do_fsync:
            f.flush()
            os.fsync(f.fileno())
    os.replace(tmp_file, CONFIG_FILE)


def _flush_pending_config(do_fsync=False):
    global _pending_payload, _save_timer
    with _save_timer_lock:
        if _save_timer is not None:
            _save_timer.cancel()
            _save_timer = None
        payload = _pending_payload
        _pending_payload = None
    if payload is not None:
        try:
            _write_config_atomic(payload, do_fsync=do_fsync)
        except Exception as e:
            set_status("status_save_err", "#f87171", err=e)


def _schedule_config_write(payload):
    global _pending_payload, _save_timer
    with _save_timer_lock:
        _pending_payload = payload
        if _save_timer is not None:
            _save_timer.cancel()
        _save_timer = threading.Timer(0.35, lambda: _flush_pending_config(do_fsync=False))
        _save_timer.daemon = True
        _save_timer.start()


def _snapshot_payload(update_active_prof=False):
    with state_lock:
        for k in g_cfg:
            if k in cfg:
                g_cfg[k] = cfg[k]
        g_cfg["rgbw_4byte"] = bool(g_cfg.get("rgbw_mode", True))
        if update_active_prof:
            profiles_cfg[active_profile_name] = {k: cfg[k] for k in BASE_PROFILE_TEMPLATE}
        return {
            "active_profile": active_profile_name,
            "global": g_cfg.copy(),
            "profiles": {pname: pdata.copy() for pname, pdata in profiles_cfg.items()}
        }


def save_global_only(status_msg=None, silent=False, **status_kwargs):
    payload = _snapshot_payload(update_active_prof=False)
    _schedule_config_write(payload)
    if not silent:
        set_status(status_msg or "status_global_saved", "#38bdf8", **status_kwargs)


def save_all_config(status_msg=None, **status_kwargs):
    payload = _snapshot_payload(update_active_prof=True)
    _schedule_config_write(payload)
    if status_msg:
        set_status(status_msg, "#38bdf8", **status_kwargs)
    else:
        set_status("status_prof_saved", "#38bdf8", name=active_profile_name)


def get_autostart_command():
    if IS_COMPILED:
        return f'"{os.path.abspath(sys.argv[0])}" --minimized'
    pyw = sys.executable.replace("python.exe", "pythonw.exe")
    return f'"{pyw}" "{os.path.abspath(__file__)}" --minimized'


def is_autostart_enabled():
    if os.name != "nt":
        return False
    try:
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, RUN_REG_PATH, 0, winreg.KEY_READ) as key:
            val, _ = winreg.QueryValueEx(key, APP_REG_NAME)
            return bool(val)
    except Exception:
        return False


def set_autostart(enabled):
    if os.name != "nt":
        return
    try:
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, RUN_REG_PATH, 0, winreg.KEY_SET_VALUE) as key:
            if enabled:
                winreg.SetValueEx(key, APP_REG_NAME, 0, winreg.REG_SZ, get_autostart_command())
                set_status("status_autostart_on", "#4ade80")
            else:
                try:
                    winreg.DeleteValue(key, APP_REG_NAME)
                except FileNotFoundError:
                    pass
                set_status("status_autostart_off", "#a1a1aa")
    except Exception as e:
        set_status("status_autostart_err", "#f87171", err=e)


running = True
latest_rgb = np.zeros((get_total_leds(), 3), dtype=np.uint8)
crop_bounds = (0.0, 1.0)
overlay_win = None
hovered_idx = None
mini_hover_idx = None
screen_hover_idx = None
stop_event = threading.Event()

status_state = {"key": "status_starting", "kwargs": {}, "fg": "#4ade80"}
last_worker_status = {"key": "status_starting", "kwargs": {}, "fg": "#4ade80"}
status_lock = threading.Lock()

_zones_cache = {}
_zones_lock = threading.Lock()
_zone_idx_cache = {}
_dom_map_cache = {}

# Precomputed 256-entry sRGB -> Linear LUT (2.2)
SRGB_TO_LIN_LUT = np.power(np.linspace(0.0, 1.0, 4096, dtype=np.float32), 2.2)
_gamma_lut_cache = {"exp": None, "lut": None}


def get_gamma_lut(exp):
    exp_r = round(float(exp), 4)
    if _gamma_lut_cache["exp"] != exp_r or _gamma_lut_cache["lut"] is None:
        _gamma_lut_cache["exp"] = exp_r
        _gamma_lut_cache["lut"] = np.power(np.linspace(0.0, 1.0, 4096, dtype=np.float32), exp_r)
    return _gamma_lut_cache["lut"]


def apply_gamma_lut(arr, lut):
    idx = np.clip((arr * 4095.0 + 0.5).astype(np.int32), 0, 4095)
    return lut[idx]


ui_visible = True
_save_timer = None
_save_timer_lock = threading.Lock()
_pending_payload = None



def set_status(key_or_text, fg="#4ade80", from_worker=False, **kwargs):
    with status_lock:
        if from_worker:
            last_worker_status["key"] = key_or_text
            last_worker_status["kwargs"] = kwargs
            last_worker_status["fg"] = fg
            if hovered_idx is not None:
                return
        status_state["key"] = key_or_text
        status_state["kwargs"] = kwargs
        status_state["fg"] = fg


class POINT(ctypes.Structure):
    _fields_ = [("x", ctypes.c_long), ("y", ctypes.c_long)]


def get_cursor_pos():
    if os.name == "nt":
        pt = POINT()
        if ctypes.windll.user32.GetCursorPos(ctypes.byref(pt)):
            return pt.x, pt.y
    return None


def get_hwnd(tk_win):
    hwnd = ctypes.windll.user32.GetAncestor(tk_win.winfo_id(), 2)
    return hwnd if hwnd else tk_win.winfo_id()


def set_capture_exclusion(tk_win, exclude=True):
    if os.name == "nt" and tk_win is not None:
        try:
            tk_win.update_idletasks()
            hwnd = get_hwnd(tk_win)
            flag = 0x00000011 if exclude else 0x00000000
            ctypes.windll.user32.SetWindowDisplayAffinity(hwnd, flag)
        except Exception:
            pass


def set_click_through(tk_win, enabled=True):
    if os.name == "nt" and tk_win is not None:
        try:
            tk_win.update_idletasks()
            hwnd = get_hwnd(tk_win)
            GWL_EXSTYLE = -20
            WS_EX_LAYERED = 0x00080000
            WS_EX_TRANSPARENT = 0x00000020
            style = ctypes.windll.user32.GetWindowLongW(hwnd, GWL_EXSTYLE)
            if enabled:
                style |= (WS_EX_LAYERED | WS_EX_TRANSPARENT)
            else:
                style &= ~WS_EX_TRANSPARENT
            ctypes.windll.user32.SetWindowLongW(hwnd, GWL_EXSTYLE, style)
        except Exception:
            pass


def apply_capture_exclusion():
    excl = bool(cfg["hide_capture"])
    set_capture_exclusion(root, excl)
    if overlay_win and overlay_win.winfo_exists():
        set_capture_exclusion(overlay_win, excl)


def build_bottom_intervals(lx_b, gx_t, gap_center_raw):
    if lx_b <= 0:
        return []
    usable_w = max(0.05, 1.0 - 2.0 * gx_t)
    led_w = usable_w / max(1, lx_b)
    center_gap = min(usable_w * 0.90, max(0.0, gap_center_raw) * led_w)

    if center_gap <= 1e-5 or lx_b == 1:
        xs = np.linspace(gx_t, 1.0 - gx_t, lx_b + 1)
        return [(xs[i], xs[i + 1]) for i in range(lx_b)]

    left_cnt = lx_b // 2
    right_cnt = lx_b - left_cnt
    mid = 0.5
    l_end = max(gx_t + 0.005, mid - center_gap * 0.5)
    r_start = min(1.0 - gx_t - 0.005, mid + center_gap * 0.5)

    intervals = []
    if left_cnt > 0:
        xs_l = np.linspace(gx_t, l_end, left_cnt + 1)
        for i in range(left_cnt):
            intervals.append((xs_l[i], xs_l[i + 1]))
    if right_cnt > 0:
        xs_r = np.linspace(r_start, 1.0 - gx_t, right_cnt + 1)
        for i in range(right_cnt):
            intervals.append((xs_r[i], xs_r[i + 1]))
    return intervals


def get_zones(use_crop=False):
    with state_lock:
        lx_t = max(1, int(cfg["leds_x_top"]))
        lx_b = max(0, int(cfg["leds_x_bot"]))
        ly = max(1, int(cfg["leds_y"]))
        gx_t_raw = float(cfg["gap_x"])
        gb_c_raw = float(cfg["gap_bot_center"])
        gyt_raw = float(cfg["gap_y_top"])
        gyb_raw = float(cfg["gap_y_bot"])
        dx = float(cfg["depth_x"])
        dy = float(cfg["depth_y"])
        cw = bool(cfg["clockwise"])
        corner = str(cfg.get("start_corner", "TR"))
    if corner not in CORNER_KEYS:
        corner = "TR"
    cb = crop_bounds if use_crop else (0.0, 1.0)

    key = (lx_t, lx_b, ly, gx_t_raw, gb_c_raw, gyt_raw, gyb_raw, dx, dy, cw, corner, use_crop, cb)
    with _zones_lock:
        cached = _zones_cache.get(key)
        if cached is not None:
            return cached

    gx_t = min(0.45, gx_t_raw / float(lx_t))
    gy_t = min(0.45, gyt_raw / float(ly))
    gy_b = min(0.45, gyb_raw / float(ly))
    bot_ints = build_bottom_intervals(lx_b, gx_t, gb_c_raw)

    xs_top = np.linspace(gx_t, 1.0 - gx_t, lx_t + 1)
    top_cw = [(xs_top[i], 0.0, xs_top[i + 1], dy) for i in range(lx_t)]

    ys_side = np.linspace(gy_t, 1.0 - gy_b, ly + 1)
    right_cw = [(1.0 - dx, ys_side[i], 1.0, ys_side[i + 1]) for i in range(ly)]

    bot_cw = [(xa, 1.0 - dy, xb, 1.0) for (xa, xb) in reversed(bot_ints)]

    left_cw = [(0.0, ys_side[ly - 1 - i], dx, ys_side[ly - i]) for i in range(ly)]

    if cw:
        sides_map = {
            "TL": [top_cw, right_cw, bot_cw, left_cw],
            "TR": [right_cw, bot_cw, left_cw, top_cw],
            "BR": [bot_cw, left_cw, top_cw, right_cw],
            "BL": [left_cw, top_cw, right_cw, bot_cw],
        }
    else:
        top_ccw = list(reversed(top_cw))
        left_ccw = list(reversed(left_cw))
        bot_ccw = list(reversed(bot_cw))
        right_ccw = list(reversed(right_cw))
        sides_map = {
            "TR": [top_ccw, left_ccw, bot_ccw, right_ccw],
            "TL": [left_ccw, bot_ccw, right_ccw, top_ccw],
            "BL": [bot_ccw, right_ccw, top_ccw, left_ccw],
            "BR": [right_ccw, top_ccw, left_ccw, bot_ccw],
        }

    zones = []
    for seg in sides_map[corner]:
        zones.extend(seg)

    if use_crop:
        cy0, cy1 = cb
        ch = max(0.01, cy1 - cy0)
        zones = [(x1, cy0 + y1 * ch, x2, cy0 + y2 * ch) for (x1, y1, x2, y2) in zones]

    with _zones_lock:
        if len(_zones_cache) > 16:
            _zones_cache.clear()
        _zones_cache[key] = zones
    return zones


def get_zone_pixel_bounds(zones, sh, sw):
    key = (id(zones), sh, sw)
    bounds = _zone_idx_cache.get(key)
    if bounds is not None:
        return bounds
    z_arr = np.asarray(zones, dtype=np.float32)
    x1s = np.clip((z_arr[:, 0] * sw).astype(np.int32), 0, sw - 1)
    y1s = np.clip((z_arr[:, 1] * sh).astype(np.int32), 0, sh - 1)
    x2s = np.clip(np.maximum(x1s + 1, (z_arr[:, 2] * sw).astype(np.int32)), 1, sw)
    y2s = np.clip(np.maximum(y1s + 1, (z_arr[:, 3] * sh).astype(np.int32)), 1, sh)
    areas = ((y2s - y1s) * (x2s - x1s))[:, None].astype(np.float32)
    bounds = (x1s, y1s, x2s, y2s, areas)
    if len(_zone_idx_cache) > 8:
        _zone_idx_cache.clear()
    _zone_idx_cache[key] = bounds
    return bounds


def get_dom_zone_map(zones, bh, bw):
    key = (id(zones), bh, bw)
    cached = _dom_map_cache.get(key)
    if cached is not None:
        return cached
    n_zones = len(zones)
    zone_flat_indices = []
    active_mask = np.zeros((bh, bw), dtype=bool)
    for x_a, y_a, x_b, y_b in zones:
        y1_i = min(bh - 1, max(0, int(y_a * bh)))
        y2_i = min(bh, max(y1_i + 1, int(y_b * bh)))
        x1_i = min(bw - 1, max(0, int(x_a * bw)))
        x2_i = min(bw, max(x1_i + 1, int(x_b * bw)))
        active_mask[y1_i:y2_i, x1_i:x2_i] = True
        ys = np.arange(y1_i, y2_i, dtype=np.int32)[:, None]
        xs = np.arange(x1_i, x2_i, dtype=np.int32)[None, :]
        zone_flat_indices.append((ys * bw + xs).ravel())

    active_flat = np.flatnonzero(active_mask.ravel())
    remap = np.full(bh * bw, -1, dtype=np.int32)
    remap[active_flat] = np.arange(active_flat.size, dtype=np.int32)
    remapped_zones = [remap[idx] for idx in zone_flat_indices]

    cached = (active_flat, remapped_zones, n_zones)
    if len(_dom_map_cache) > 8:
        _dom_map_cache.clear()
    _dom_map_cache[key] = cached
    return cached


def rgb_to_hue_deg(rgb):
    r, g, b = rgb[:, 0], rgb[:, 1], rgb[:, 2]
    mx = np.maximum(np.maximum(r, g), b)
    mn = np.minimum(np.minimum(r, g), b)
    delta = mx - mn
    hue = np.zeros_like(mx, dtype=np.float32)
    mask = delta > 1e-4

    r_m = mask & (mx == r)
    g_m = mask & (mx == g) & (~r_m)
    b_m = mask & (~r_m) & (~g_m)

    hue[r_m] = 60.0 * (((g[r_m] - b[r_m]) / delta[r_m]) % 6.0)
    hue[g_m] = 60.0 * (((b[g_m] - r[g_m]) / delta[g_m]) + 2.0)
    hue[b_m] = 60.0 * (((r[b_m] - g[b_m]) / delta[b_m]) + 4.0)
    return hue, delta


def quantize_bgr_to_12_sectors(bgr_img):
    b = bgr_img[:, :, 0].astype(np.float32)
    g = bgr_img[:, :, 1].astype(np.float32)
    r = bgr_img[:, :, 2].astype(np.float32)

    mx = np.maximum(np.maximum(r, g), b)
    mn = np.minimum(np.minimum(r, g), b)
    delta = mx - mn

    achrom_thresh = np.maximum(25.0, mx * 0.25)

    hue = np.zeros_like(mx, dtype=np.float32)
    chrom_mask = (mx >= 28.0) & (delta >= achrom_thresh) & (delta > 1e-4)

    r_m = chrom_mask & (mx == r)
    g_m = chrom_mask & (mx == g) & (~r_m)
    b_m = chrom_mask & (~r_m) & (~g_m)

    hue[r_m] = 60.0 * (((g[r_m] - b[r_m]) / delta[r_m]) % 6.0)
    hue[g_m] = 60.0 * (((b[g_m] - r[g_m]) / delta[g_m]) + 2.0)
    hue[b_m] = 60.0 * (((r[b_m] - g[b_m]) / delta[b_m]) + 4.0)

    sector = (np.floor(((hue + 15.0) % 360.0) / 30.0).astype(np.int32)) + 2
    hue_map = np.where(
        mx < 28.0, 0,
        np.where(~chrom_mask, 1, sector)
    )
    weights = np.where(hue_map >= 2, 1.15 + delta * 0.004, 1.0)
    return hue_map, weights


def create_dxcam_safe():
    try:
        return dxcam.create(output_color="BGRA", max_buffer_len=2)
    except TypeError:
        return dxcam.create(output_color="BGRA")


def safe_stop_dxcam(cam):
    if cam is None:
        return
    try:
        if getattr(cam, "is_capturing", False):
            cam.stop()
    except Exception:
        pass
    try:
        del cam
    except Exception:
        pass


def apply_linear_rgbw_gamma_and_order(linear_rgb, gamma_lut, smooth_alpha, prev_wire, order_name, rgbw_on, w_gain, rgb_bal=(1.0, 1.0, 1.0)):
    order = COLOR_ORDERS.get(order_name, (0, 1, 2))

    if rgbw_on:
        w_lin = np.min(linear_rgb, axis=1, keepdims=True)
        rgb_lin_clean = np.clip(linear_rgb - w_lin, 0.0, 1.0)
        w_lin_scaled = np.clip(w_lin * w_gain, 0.0, 1.0)

        rgb_gam = apply_gamma_lut(rgb_lin_clean, gamma_lut)
        w_gam = apply_gamma_lut(w_lin_scaled, gamma_lut)

        reordered_rgb = rgb_gam[:, order]
        wire_target = np.concatenate([reordered_rgb, w_gam], axis=1)
    else:
        bal_arr = np.asarray(rgb_bal, dtype=np.float32)
        balanced_lin = np.clip(linear_rgb * bal_arr, 0.0, 1.0)
        rgb_gam = apply_gamma_lut(balanced_lin, gamma_lut)
        wire_target = rgb_gam[:, order]

    if prev_wire is None or prev_wire.shape != wire_target.shape:
        return wire_target.copy()
    return wire_target * smooth_alpha + prev_wire * (1.0 - smooth_alpha)


def worker():
    global latest_rgb, crop_bounds
    if os.name == "nt":
        try:
            ctypes.windll.winmm.timeBeginPeriod(1)
        except Exception:
            pass
    try:
        _worker_loop()
    finally:
        if os.name == "nt":
            try:
                ctypes.windll.winmm.timeEndPeriod(1)
            except Exception:
                pass


def _worker_loop():
    global latest_rgb, crop_bounds
    while running:
        ser = None
        cam = None
        conn_active = threading.Event()
        conn_active.set()
        sender_thread = None

        with state_lock:
            cur_port = str(cfg["port"])
            cur_baud = int(cfg["baud"])
            cur_4byte = bool(cfg.get("rgbw_mode", True))
        cur_total = get_total_leds()
        prev_preview = np.zeros((cur_total, 3), dtype=np.float32)
        prev_wire = None
        dom_prev_rgb = np.zeros((cur_total, 3), dtype=np.float32)
        dom_init = False

        def make_header(total, is_4byte):
            cnt = total - 1
            magic = b'AdW' if is_4byte else b'Ada'
            return magic + bytes([
                (cnt >> 8) & 0xFF,
                cnt & 0xFF,
                ((cnt >> 8) & 0xFF) ^ (cnt & 0xFF) ^ 0x55
            ])

        header = make_header(cur_total, cur_4byte)

        try:
            ser = serial.Serial(cur_port, cur_baud, timeout=1, write_timeout=1)
            ser.reset_input_buffer()
            ser.reset_output_buffer()

            tx_q = queue.Queue(maxsize=1)

            def drain_tx_queue():
                while True:
                    try:
                        tx_q.get_nowait()
                    except queue.Empty:
                        break

            def serial_sender():
                while running and conn_active.is_set():
                    try:
                        data = tx_q.get(timeout=0.1)
                        ser.write(data)
                    except queue.Empty:
                        continue
                    except Exception:
                        conn_active.clear()
                        break

            sender_thread = threading.Thread(target=serial_sender, daemon=True)
            sender_thread.start()

            cam = create_dxcam_safe()
            if cam is None:
                raise RuntimeError("DXCAM init failed")
            with state_lock:
                cur_fps = int(cfg["fps"])
            cam.start(target_fps=cur_fps)
            mode_tag = "RGBW" if cur_4byte else "RGB"
            set_status("status_running", "#4ade80", from_worker=True, port=cur_port, mode=mode_tag, rfps=cur_fps, tfps=cur_fps, crop="")

            fps_cnt, fps_t0 = 0, time.time()
            busy_time = 0.0
            last_frame_t = time.perf_counter()
            last_crop_t = 0.0
            last_crop_state = False
            y0_saved, y1_saved = 0, None
            none_streak = 0

            while running and conn_active.is_set():
                with state_lock:
                    snap_port = str(cfg["port"])
                    snap_baud = int(cfg["baud"])
                    snap_fps = int(cfg["fps"])
                    snap_rgbw = bool(cfg.get("rgbw_mode", True))
                    snap_rgb_bal = (
                        float(cfg.get("rgb_bal_r", 1.0)),
                        float(cfg.get("rgb_bal_g", 1.0)),
                        float(cfg.get("rgb_bal_b", 1.0)),
                    )
                    snap_w_gain = float(cfg.get("white_gain", 1.0))
                    snap_order = str(cfg.get("color_order", "RGB"))
                    snap_crop = bool(cfg["crop"])
                    snap_dom = bool(cfg["dominant"])
                    snap_hdr = float(cfg["hdr"])
                    snap_aces = bool(cfg["aces"])
                    snap_sat = float(cfg["sat"])
                    snap_gamma = float(cfg["gamma"])
                    snap_smooth = float(cfg["smooth"])

                if snap_port != cur_port or snap_baud != cur_baud:
                    break

                if snap_fps != cur_fps:
                    cur_fps = snap_fps
                    try:
                        if getattr(cam, "is_capturing", False):
                            cam.stop()
                        cam.start(target_fps=cur_fps)
                    except Exception:
                        safe_stop_dxcam(cam)
                        cam = create_dxcam_safe()
                        if cam is None:
                            raise RuntimeError("DXCAM FPS switch failed")
                        cam.start(target_fps=cur_fps)

                frame = cam.get_latest_frame()
                if frame is None:
                    none_streak += 1
                    last_frame_t = time.perf_counter()
                    if none_streak >= 220:
                        raise RuntimeError("Display mode changed, reinitializing capture...")
                    time.sleep(0.002)
                    continue
                none_streak = 0
                proc_t0 = time.perf_counter()
                dt = min(0.05, max(0.001, proc_t0 - last_frame_t))
                last_frame_t = proc_t0

                full_h, w, _ = frame.shape
                if y1_saved is None or y1_saved > full_h:
                    y1_saved = full_h

                now = time.time()

                if snap_crop and (not last_crop_state or (now - last_crop_t) >= 3):
                    last_crop_t = now
                    center = frame[full_h//3 : full_h*2//3 : 8, w//3 : w*2//3 : 8, :3]
                    center_mean = float(center.mean())
                    center_p95 = float(np.percentile(center, 95))
                    if center_mean > 5.0 or center_p95 > 18.0:
                        max_b = int(full_h * 0.25)
                        top_line = np.percentile(frame[:max_b:2, w//16 : w*15//16 : 4, :3].max(axis=2), 95, axis=1)
                        bot_line = np.percentile(frame[full_h - max_b::2, w//16 : w*15//16 : 4, :3].max(axis=2), 95, axis=1)

                        bar_thresh = 7 if center_mean < 12.0 else 10
                        t_idx = np.where(top_line > bar_thresh)[0]
                        b_idx = np.where(bot_line > bar_thresh)[0]

                        cand_y0 = int(t_idx[0]) * 2 if len(t_idx) > 0 else 0
                        cand_y1 = (full_h - max_b + int(b_idx[-1]) * 2 + 2) if len(b_idx) > 0 else full_h

                        top_bar = cand_y0
                        bot_bar = full_h - cand_y1
                        if top_bar > full_h * 0.03 and bot_bar > full_h * 0.03 and abs(top_bar - bot_bar) <= full_h * 0.08:
                            y0_saved, y1_saved = cand_y0, cand_y1
                        elif top_bar <= full_h * 0.02 and bot_bar <= full_h * 0.02:
                            y0_saved, y1_saved = 0, full_h
                elif not snap_crop:
                    y0_saved, y1_saved = 0, full_h

                last_crop_state = snap_crop

                y1_clamped = max(y0_saved + 10, min(full_h, y1_saved))
                crop_bounds = (y0_saved / float(full_h), y1_clamped / float(full_h))

                img = frame[y0_saved:y1_clamped, :]
                h, w, _ = img.shape

                zones = get_zones(use_crop=False)
                n_zones = len(zones)

                if n_zones != cur_total or snap_rgbw != cur_4byte or prev_preview.shape[0] != n_zones:
                    cur_total = n_zones
                    cur_4byte = snap_rgbw
                    prev_preview = np.zeros((cur_total, 3), dtype=np.float32)
                    prev_wire = None
                    dom_prev_rgb = np.zeros((cur_total, 3), dtype=np.float32)
                    dom_init = False
                    latest_rgb = np.zeros((cur_total, 3), dtype=np.uint8)
                    header = make_header(cur_total, cur_4byte)
                    drain_tx_queue()

                step_y = max(1, h // 180)
                step_x = max(1, w // 320)
                small = np.ascontiguousarray(img[::step_y, ::step_x, :3])
                sh, sw, _ = small.shape

                dom_hyst_active = np.zeros(n_zones, dtype=bool)

                if snap_dom:
                    if sh >= 4 and sw >= 4:
                        sm_blur = (
                            small[:-1, :-1].astype(np.int16) +
                            small[1:, :-1].astype(np.int16) +
                            small[:-1, 1:].astype(np.int16) +
                            small[1:, 1:].astype(np.int16)
                        ) >> 2
                    else:
                        sm_blur = small.astype(np.int16)

                    bh, bw, _ = sm_blur.shape
                    active_flat, remapped_zones, _ = get_dom_zone_map(zones, bh, bw)

                    # Quantize ONLY border pixels belonging to LED zones (skips ~70% center screen)
                    flat_bgr = sm_blur.reshape(-1, 3)[active_flat]
                    hue_sub, weights_sub = quantize_bgr_to_12_sectors(flat_bgr[:, None, :])
                    hue_sub = hue_sub.ravel()
                    weights_sub = weights_sub.ravel()

                    raw_colors = np.zeros((n_zones, 3), dtype=np.float32)
                    for idx_z, r_idx in enumerate(remapped_zones):
                        if r_idx.size == 0:
                            continue
                        h_patch = hue_sub[r_idx]
                        w_patch = weights_sub[r_idx]
                        scores = np.bincount(h_patch, weights=w_patch, minlength=14)
                        win = int(np.argmax(scores))
                        if scores[win] > 0:
                            raw_colors[idx_z] = flat_bgr[r_idx[h_patch == win]].mean(axis=0)[::-1]

                    if not dom_init or dom_prev_rgb.shape != raw_colors.shape:
                        dom_prev_rgb = raw_colors.copy()
                        dom_init = True
                    else:
                        h_new, s_new = rgb_to_hue_deg(raw_colors)
                        h_old, s_old = rgb_to_hue_deg(dom_prev_rgb)

                        hue_diff = np.abs(h_new - h_old)
                        hue_diff = np.minimum(hue_diff, 360.0 - hue_diff)
                        rgb_diff = np.linalg.norm(raw_colors - dom_prev_rgb, axis=1)

                        same_tint = (
                            ((s_new > 20.0) & (s_old > 20.0) & (hue_diff <= 32.0) & (rgb_diff <= 85.0)) |
                            ((s_new <= 25.0) & (s_old <= 25.0) & (rgb_diff <= 45.0))
                        )
                        dom_hyst_active = same_tint

                        hyst_alpha = 1.0 - (0.84 ** (dt * 60.0))
                        alpha = np.where(same_tint, hyst_alpha, 1.0)[:, None]
                        dom_prev_rgb = raw_colors * alpha + dom_prev_rgb * (1.0 - alpha)

                    colors = dom_prev_rgb
                else:
                    dom_init = False
                    x1s, y1s, x2s, y2s, areas = get_zone_pixel_bounds(zones, sh, sw)

                    ii = np.zeros((sh + 1, sw + 1, 3), dtype=np.float32)
                    np.cumsum(np.cumsum(small[:, :, ::-1], axis=0, dtype=np.float32), axis=1, out=ii[1:, 1:])

                    sums = ii[y2s, x2s] - ii[y1s, x2s] - ii[y2s, x1s] + ii[y1s, x1s]
                    colors = sums / areas

                fps_cnt += 1
                if now - fps_t0 >= 1.0:
                    elapsed = now - fps_t0
                    real_fps = int(round(fps_cnt / elapsed))
                    cpu_load = busy_time / elapsed
                    fps_cnt, fps_t0, busy_time = 0, now, 0.0

                    crop_pct = int(round((crop_bounds[0] + (1.0 - crop_bounds[1])) * 100))
                    crop_tag = tr("status_crop_tag", pct=crop_pct) if crop_pct >= 2 else ""
                    mode_tag = "RGBW" if cur_4byte else "RGB"

                    if cpu_load > 0.85 and real_fps < cur_fps * 0.8:
                        set_status("status_cpu_overload", "#facc15", from_worker=True, rfps=real_fps, tfps=cur_fps)
                    elif real_fps < cur_fps * 0.8:
                        set_status("status_static", "#4ade80", from_worker=True, port=cur_port, mode=mode_tag, rfps=real_fps, crop=crop_tag)
                    else:
                        set_status("status_running", "#4ade80", from_worker=True, port=cur_port, mode=mode_tag, rfps=real_fps, tfps=cur_fps, crop=crop_tag)

                # 1. sRGB -> линейное пространство (LUT 2.2)
                colors_idx = np.clip((colors * (4095.0 / 255.0) + 0.5).astype(np.int32), 0, 4095)
                c_lin = SRGB_TO_LIN_LUT[colors_idx] * (snap_hdr ** 2.2)

                # 2. Линейный ACES (Narkowicz)
                if snap_aces:
                    c_lin = (c_lin * (2.51 * c_lin + 0.03)) / (c_lin * (2.43 * c_lin + 0.59) + 0.14)
                    c_lin = np.clip(c_lin / 0.803, 0.0, 1.0)
                else:
                    c_lin = np.clip(c_lin, 0.0, 1.0)

                # 3. Насыщенность в линейном пространстве (Rec.709)
                lum = (c_lin[:, 0]*0.2126 + c_lin[:, 1]*0.7152 + c_lin[:, 2]*0.0722)[:, None]
                c_lin = np.clip(lum + (c_lin - lum) * snap_sat, 0.0, 1.0)

                # 4. Коэффициент плавности
                if snap_smooth <= 1e-4:
                    smooth_alpha = 1.0
                else:
                    base_alpha = 1.0 - (snap_smooth ** (dt * 60.0))
                    if snap_dom and np.any(dom_hyst_active):
                        boosted_alpha = 1.0 - ((snap_smooth * 0.45) ** (dt * 60.0))
                        smooth_alpha = np.where(dom_hyst_active, boosted_alpha, base_alpha)[:, None]
                    else:
                        smooth_alpha = base_alpha

                led_gamma_exp = snap_gamma / 2.2
                gamma_lut = get_gamma_lut(led_gamma_exp)

                # 5. Превью на мониторе (пропускаем когда окно в трее)
                if ui_visible:
                    c_final = apply_gamma_lut(c_lin, gamma_lut)
                    if prev_preview.shape != c_final.shape:
                        prev_preview = c_final.copy()
                    else:
                        prev_preview = c_final * smooth_alpha + prev_preview * (1.0 - smooth_alpha)
                    latest_rgb = (prev_preview * 255).astype(np.uint8)

                # 6. Вывод на адресную ленту
                prev_wire = apply_linear_rgbw_gamma_and_order(
                    c_lin, gamma_lut, smooth_alpha, prev_wire,
                    snap_order, snap_rgbw, snap_w_gain, snap_rgb_bal
                )
                out = (prev_wire * 255).astype(np.uint8)
                if not tx_q.full():
                    tx_q.put_nowait(header + out.tobytes())
                busy_time += time.perf_counter() - proc_t0

        except Exception as e:
            set_status("status_error", "#f87171", from_worker=True, err=e)
            stop_event.wait(1.5)

        finally:
            conn_active.clear()
            if sender_thread is not None and sender_thread.is_alive():
                sender_thread.join(timeout=0.3)
            safe_stop_dxcam(cam)
            cam = None
            if ser is not None:
                try:
                    if ser.is_open:
                        base_wire = prev_wire if prev_wire is not None else np.zeros((cur_total, 4 if cur_4byte else 3), dtype=np.float32)
                        for step in range(8, -1, -1):
                            fade = (base_wire * (step / 8.0) * 255).astype(np.uint8)
                            ser.write(header + fade.tobytes())
                            time.sleep(0.016)
                        ser.close()
                except Exception:
                    pass


root = tk.Tk()
root.title(f"AmbiHDR ({get_total_leds()} LED)")
root.geometry("830x1050")
root.minsize(760, 620)
root.configure(bg="#141417")

I18N_WIDGETS = []


def bind_text(widget, key):
    widget.config(text=tr(key))
    I18N_WIDGETS.append((widget, key))
    return widget


top_fixed = tk.Frame(root, bg="#141417")
top_fixed.pack(side="top", fill="x")

status = tk.Label(top_fixed, text=tr("status_starting"), bg="#141417", fg="#4ade80", font=("Segoe UI", 10, "bold"))
status.pack(pady=(6, 2))

CW, CH = 540, 195
preview_row = tk.Frame(top_fixed, bg="#141417")
preview_row.pack(pady=2)
preview_row.columnconfigure(0, weight=1)
preview_row.columnconfigure(2, weight=1)

left_margin = tk.Frame(preview_row, width=96, height=CH, bg="#141417")
left_margin.grid(row=0, column=0, sticky="e")
left_margin.pack_propagate(False)
lbl_start_left = tk.Label(left_margin, text="", bg="#141417", fg="#4ade80", font=("Segoe UI", 8, "bold"))

canvas = tk.Canvas(preview_row, width=CW, height=CH, bg="#09090b", highlightthickness=1, highlightbackground="#3f3f46")
canvas.grid(row=0, column=1)

right_margin = tk.Frame(preview_row, width=96, height=CH, bg="#141417")
right_margin.grid(row=0, column=2, sticky="w")
right_margin.pack_propagate(False)
lbl_start_right = tk.Label(right_margin, text="", bg="#141417", fg="#4ade80", font=("Segoe UI", 8, "bold"))

rects = []
prev_hex = []
last_zones_ref = None
_last_start_side = None


def rebuild_preview_rects():
    global rects, prev_hex, last_zones_ref
    for r in rects:
        canvas.delete(r)
    total = get_total_leds()
    rects = [canvas.create_rectangle(0, 0, 1, 1, outline="#27272a", fill="#000000") for _ in range(total)]
    prev_hex = [None] * total
    last_zones_ref = None
    root.title(f"AmbiHDR ({total} LED)")


rebuild_preview_rects()

scroll_wrap = tk.Frame(root, bg="#141417")
scroll_wrap.pack(side="top", fill="both", expand=True, pady=(4, 0))

scroll_canvas = tk.Canvas(scroll_wrap, bg="#141417", highlightthickness=0, bd=0)
scrollbar = tk.Scrollbar(scroll_wrap, orient="vertical", command=scroll_canvas.yview,
                         bg="#202024", troughcolor="#141417", activebackground="#3f3f46")
scrollable_frame = tk.Frame(scroll_canvas, bg="#141417")


def update_scrollregion(e=None):
    scroll_canvas.configure(scrollregion=scroll_canvas.bbox("all"))


scrollable_frame.bind("<Configure>", update_scrollregion)
scroll_win_id = scroll_canvas.create_window((0, 0), window=scrollable_frame, anchor="nw")
scroll_canvas.bind("<Configure>", lambda e: scroll_canvas.itemconfig(scroll_win_id, width=e.width))
scroll_canvas.configure(yscrollcommand=scrollbar.set)

scroll_canvas.pack(side="left", fill="both", expand=True)
scrollbar.pack(side="right", fill="y", padx=(0, 4))


def _on_mousewheel(event):
    if scroll_canvas.winfo_exists():
        if scroll_canvas.yview() != (0.0, 1.0):
            scroll_canvas.yview_scroll(int(-1 * (event.delta / 120)), "units")


root.bind_all("<MouseWheel>", _on_mousewheel)


def make_section(title_key, cols=3, expanded=True):
    wrapper = tk.Frame(scrollable_frame, bg="#141417")
    wrapper.pack(fill="x", padx=16, pady=(4, 0))

    header = tk.Frame(wrapper, bg="#1c1c21", highlightbackground="#2e2e36", highlightthickness=1, cursor="hand2")
    header.pack(fill="x", pady=(0, 3))

    arrow_lbl = tk.Label(header, text="▼" if expanded else "▶", bg="#1c1c21", fg="#a1a1aa", font=("Segoe UI", 8))
    arrow_lbl.pack(side="left", padx=(8, 4), pady=4)

    title_lbl = bind_text(tk.Label(header, bg="#1c1c21", fg="#e4e4e7", font=("Segoe UI", 8, "bold")), title_key)
    title_lbl.pack(side="left", pady=4)

    content = tk.Frame(wrapper, bg="#141417")
    for c_i in range(cols):
        content.columnconfigure(c_i, weight=1)
    if expanded:
        content.pack(fill="x")

    state = {"open": expanded}

    def toggle(e=None):
        state["open"] = not state["open"]
        if state["open"]:
            arrow_lbl.config(text="▼")
            content.pack(fill="x")
        else:
            arrow_lbl.config(text="▶")
            content.pack_forget()
        scrollable_frame.update_idletasks()
        update_scrollregion()

    header.bind("<Button-1>", toggle)
    arrow_lbl.bind("<Button-1>", toggle)
    title_lbl.bind("<Button-1>", toggle)
    return content


# --- СЕКЦИЯ 1: ПОДКЛЮЧЕНИЕ И ПОТОК ---
sec_conn = make_section("sec_conn", cols=3, expanded=False)

c_com = tk.Frame(sec_conn, bg="#202024", highlightbackground="#38383f", highlightthickness=1, padx=8, pady=5)
c_com.grid(row=0, column=0, sticky="nsew", padx=3, pady=3)
com_top = tk.Frame(c_com, bg="#202024")
com_top.pack(fill="x")
bind_text(tk.Label(com_top, bg="#202024", fg="#f4f4f5", font=("Segoe UI", 8)), "lbl_com").pack(side="left")

port_var = tk.StringVar(value=str(cfg["port"]))
port_menu_btn = tk.Menubutton(com_top, textvariable=port_var, bg="#121215", fg="#38bdf8",
                              activebackground="#27272a", activeforeground="white", relief="flat",
                              font=("Segoe UI", 8, "bold"), padx=8, pady=1, cursor="hand2")
port_menu_btn.pack(side="right")
port_menu = tk.Menu(port_menu_btn, tearoff=0, bg="#202024", fg="white")
port_menu_btn.configure(menu=port_menu)


def refresh_ports():
    port_menu.delete(0, "end")
    found = [p.device for p in serial.tools.list_ports.comports()]
    if cfg["port"] not in found:
        found.insert(0, str(cfg["port"]))
    for p in found:
        port_menu.add_command(
            label=p,
            command=lambda val=p: (port_var.set(val), cfg.update({"port": val}), save_global_only("status_port", val=val))
        )
    port_menu.add_separator()
    port_menu.add_command(label=tr("menu_refresh_ports"), command=refresh_ports)


refresh_ports()
bind_text(tk.Label(c_com, bg="#202024", fg="#71717a", font=("Segoe UI", 7)), "hint_com").pack(anchor="w", pady=(4, 0))

c_baud = tk.Frame(sec_conn, bg="#202024", highlightbackground="#38383f", highlightthickness=1, padx=8, pady=5)
c_baud.grid(row=0, column=1, sticky="nsew", padx=3, pady=3)
baud_top = tk.Frame(c_baud, bg="#202024")
baud_top.pack(fill="x")
bind_text(tk.Label(baud_top, bg="#202024", fg="#f4f4f5", font=("Segoe UI", 8)), "lbl_baud").pack(side="left")

baud_var = tk.StringVar(value=str(cfg["baud"]))
baud_menu_btn = tk.Menubutton(baud_top, textvariable=baud_var, bg="#121215", fg="#38bdf8",
                              activebackground="#27272a", activeforeground="white", relief="flat",
                              font=("Segoe UI", 8, "bold"), padx=8, pady=1, cursor="hand2")
baud_menu_btn.pack(side="right")
baud_menu = tk.Menu(baud_menu_btn, tearoff=0, bg="#202024", fg="white")
baud_menu_btn.configure(menu=baud_menu)
for b_rate in [115200, 230400, 250000, 460800, 500000, 1000000]:
    baud_menu.add_command(
        label=str(b_rate),
        command=lambda val=b_rate: (baud_var.set(str(val)), cfg.update({"baud": val}), save_global_only("status_baud", val=val))
    )
bind_text(tk.Label(c_baud, bg="#202024", fg="#71717a", font=("Segoe UI", 7)), "hint_baud").pack(anchor="w", pady=(4, 0))

c_order = tk.Frame(sec_conn, bg="#202024", highlightbackground="#38383f", highlightthickness=1, padx=8, pady=5)
c_order.grid(row=0, column=2, sticky="nsew", padx=3, pady=3)
order_top = tk.Frame(c_order, bg="#202024")
order_top.pack(fill="x")
bind_text(tk.Label(order_top, bg="#202024", fg="#f4f4f5", font=("Segoe UI", 8)), "lbl_order").pack(side="left")

order_var = tk.StringVar(value=str(cfg.get("color_order", "RGB")))
order_btn = tk.Menubutton(order_top, textvariable=order_var, bg="#121215", fg="#38bdf8",
                          activebackground="#27272a", activeforeground="white", relief="flat",
                          font=("Segoe UI", 8, "bold"), padx=8, pady=1, cursor="hand2")
order_btn.pack(side="right")
order_menu = tk.Menu(order_btn, tearoff=0, bg="#202024", fg="white")
order_btn.configure(menu=order_menu)
for ord_name in COLOR_ORDERS.keys():
    order_menu.add_command(
        label=ord_name,
        command=lambda val=ord_name: (order_var.set(val), cfg.update({"color_order": val}), save_global_only("status_order", val=val))
    )
bind_text(tk.Label(c_order, bg="#202024", fg="#71717a", font=("Segoe UI", 7)), "hint_order").pack(anchor="w", pady=(4, 0))

c_fps = tk.Frame(sec_conn, bg="#202024", highlightbackground="#38383f", highlightthickness=1, padx=8, pady=4)
c_fps.grid(row=1, column=0, sticky="nsew", padx=3, pady=3)
bind_text(tk.Label(c_fps, bg="#202024", fg="#f4f4f5", font=("Segoe UI", 8)), "lbl_fps").pack(anchor="w")
s_fps = tk.Scale(c_fps, from_=30, to=120, resolution=5, orient="horizontal", bg="#202024", fg="#e4e4e7",
                 troughcolor="#121215", activebackground="#3b82f6", highlightthickness=0, bd=0,
                 command=lambda v: cfg.update({"fps": int(float(v))}))
s_fps.set(cfg["fps"])
s_fps.pack(fill="x")
s_fps.bind("<ButtonRelease-1>", lambda e: save_global_only(silent=True))

c_rgbw = tk.Frame(sec_conn, bg="#202024", highlightbackground="#38383f", highlightthickness=1, padx=8, pady=5)
c_rgbw.grid(row=1, column=1, columnspan=2, sticky="nsew", padx=3, pady=3)
rgbw_var = tk.BooleanVar(value=bool(cfg.get("rgbw_mode", True)))


def on_rgbw_toggle():
    val = rgbw_var.get()
    with state_lock:
        cfg["rgbw_mode"] = val
        cfg["rgbw_4byte"] = val
    update_wgain_visibility()
    update_rgb_bal_visibility()
    save_global_only("status_rgbw_on" if val else "status_rgbw_off")


bind_text(tk.Checkbutton(
    c_rgbw, variable=rgbw_var,
    bg="#202024", fg="#f4f4f5", activebackground="#202024", activeforeground="white", selectcolor="#121215",
    font=("Segoe UI", 8, "bold"), command=on_rgbw_toggle
), "chk_rgbw").pack(anchor="w")

lbl_rgbw_hint = bind_text(tk.Label(c_rgbw, bg="#202024", fg="#71717a", font=("Segoe UI", 7)), "hint_rgbw")
lbl_rgbw_hint.pack(anchor="w", pady=(2, 0))

rgb_bal_row = tk.Frame(c_rgbw, bg="#202024")
for col_i, (ch_lbl, ch_key, ch_color) in enumerate([("R:", "rgb_bal_r", "#f87171"), ("G:", "rgb_bal_g", "#4ade80"), ("B:", "rgb_bal_b", "#60a5fa")]):
    rgb_bal_row.columnconfigure(col_i, weight=1)
    cell = tk.Frame(rgb_bal_row, bg="#202024")
    cell.grid(row=0, column=col_i, sticky="ew", padx=(0 if col_i == 0 else 4, 0))
    tk.Label(cell, text=ch_lbl, bg="#202024", fg=ch_color, font=("Segoe UI", 7, "bold")).pack(side="left")
    sc = tk.Scale(cell, from_=0.40, to=1.00, resolution=0.02, orient="horizontal",
                  bg="#202024", fg="#e4e4e7", troughcolor="#121215", activebackground=ch_color,
                  highlightthickness=0, bd=0, showvalue=True, font=("Segoe UI", 7),
                  command=lambda v, k=ch_key: cfg.update({k: float(v)}))
    sc.set(float(cfg.get(ch_key, 1.0)))
    sc.pack(side="left", fill="x", expand=True)
    sc.bind("<ButtonRelease-1>", lambda e: save_global_only("status_rgb_bal_saved"))


def update_rgb_bal_visibility():
    if rgbw_var.get():
        rgb_bal_row.pack_forget()
        lbl_rgbw_hint.pack(anchor="w", pady=(2, 0))
    else:
        lbl_rgbw_hint.pack_forget()
        rgb_bal_row.pack(fill="x", pady=(2, 0))
    scrollable_frame.update_idletasks()
    update_scrollregion()


update_rgb_bal_visibility()

# --- СЕКЦИЯ 2: ГЕОМЕТРИЯ И ЛЕНТА ---
sec_geom = make_section("sec_geom", cols=4, expanded=False)

c_leds = tk.Frame(sec_geom, bg="#202024", highlightbackground="#38383f", highlightthickness=1, padx=6, pady=4)
c_leds.grid(row=0, column=0, sticky="nsew", padx=3, pady=3)
bind_text(tk.Label(c_leds, bg="#202024", fg="#f4f4f5", font=("Segoe UI", 8)), "lbl_leds").pack(anchor="w")
leds_row = tk.Frame(c_leds, bg="#202024")
leds_row.pack(fill="x", pady=(4, 0))

lxt_var = tk.StringVar(value=str(int(cfg["leds_x_top"])))
lxb_var = tk.StringVar(value=str(int(cfg["leds_x_bot"])))
ly_var = tk.StringVar(value=str(int(cfg["leds_y"])))


def apply_led_counts(e=None):
    try:
        nxt = max(2, min(200, int(lxt_var.get())))
        nxb = max(0, min(200, int(lxb_var.get())))
        ny = max(2, min(200, int(ly_var.get())))
        with state_lock:
            cfg["leds_x_top"] = nxt
            cfg["leds_x_bot"] = nxb
            cfg["leds_y"] = ny
        lxt_var.set(str(nxt))
        lxb_var.set(str(nxb))
        ly_var.set(str(ny))
        rebuild_preview_rects()
        draw_overlay()
        save_global_only("status_leds_updated", top=nxt, bot=nxb, side=ny, total=get_total_leds())
    except ValueError:
        lxt_var.set(str(int(cfg["leds_x_top"])))
        lxb_var.set(str(int(cfg["leds_x_bot"])))
        ly_var.set(str(int(cfg["leds_y"])))


ent_lxt = tk.Entry(leds_row, textvariable=lxt_var, width=3, bg="#121215", fg="white", insertbackground="white",
                   justify="center", relief="flat", font=("Segoe UI", 8, "bold"))
ent_lxt.pack(side="left")
tk.Label(leds_row, text="/", bg="#202024", fg="#a1a1aa", font=("Segoe UI", 8)).pack(side="left", padx=1)
ent_lxb = tk.Entry(leds_row, textvariable=lxb_var, width=3, bg="#121215", fg="white", insertbackground="white",
                   justify="center", relief="flat", font=("Segoe UI", 8, "bold"))
ent_lxb.pack(side="left")
tk.Label(leds_row, text="×", bg="#202024", fg="#a1a1aa", font=("Segoe UI", 8)).pack(side="left", padx=2)
ent_ly = tk.Entry(leds_row, textvariable=ly_var, width=3, bg="#121215", fg="white", insertbackground="white",
                  justify="center", relief="flat", font=("Segoe UI", 8, "bold"))
ent_ly.pack(side="left")
tk.Button(leds_row, text="OK", bg="#27272a", fg="#4ade80", relief="flat", font=("Segoe UI", 7, "bold"),
          command=apply_led_counts).pack(side="right", padx=(2, 0))
ent_lxt.bind("<Return>", apply_led_counts)
ent_lxb.bind("<Return>", apply_led_counts)
ent_ly.bind("<Return>", apply_led_counts)

c_dir = tk.Frame(sec_geom, bg="#202024", highlightbackground="#38383f", highlightthickness=1, padx=6, pady=4)
c_dir.grid(row=1, column=0, sticky="nsew", padx=3, pady=3)
bind_text(tk.Label(c_dir, bg="#202024", fg="#f4f4f5", font=("Segoe UI", 8)), "lbl_dir").pack(anchor="w")
cw_var = tk.BooleanVar(value=bool(cfg["clockwise"]))


def on_dir_change():
    cfg["clockwise"] = cw_var.get()
    draw_overlay()
    save_global_only("status_dir_cw" if cfg["clockwise"] else "status_dir_ccw")


bind_text(tk.Radiobutton(
    c_dir, variable=cw_var, value=False,
    bg="#202024", fg="#e4e4e7", selectcolor="#121215", activebackground="#202024", activeforeground="white",
    font=("Segoe UI", 7), command=on_dir_change
), "rad_ccw").pack(anchor="w")
bind_text(tk.Radiobutton(
    c_dir, variable=cw_var, value=True,
    bg="#202024", fg="#e4e4e7", selectcolor="#121215", activebackground="#202024", activeforeground="white",
    font=("Segoe UI", 7), command=on_dir_change
), "rad_cw").pack(anchor="w")


def add_geom_slider(row, col, label_key, key, f_from, f_to, res):
    card = tk.Frame(sec_geom, bg="#202024", highlightbackground="#38383f", highlightthickness=1, padx=6, pady=4)
    card.grid(row=row, column=col, sticky="nsew", padx=3, pady=3)
    bind_text(tk.Label(card, bg="#202024", fg="#f4f4f5", font=("Segoe UI", 8)), label_key).pack(anchor="w")
    s = tk.Scale(card, from_=f_from, to=f_to, resolution=res, orient="horizontal", bg="#202024", fg="#e4e4e7",
                 troughcolor="#121215", activebackground="#3b82f6", highlightthickness=0, bd=0,
                 command=lambda v: (cfg.update({key: float(v)}), draw_overlay()))
    s.set(cfg[key])
    s.pack(fill="x")
    s.bind("<ButtonRelease-1>", lambda e: save_global_only(silent=True))


add_geom_slider(0, 1, "lbl_gap_x", "gap_x", 0.0, 5.0, 0.1)
add_geom_slider(0, 2, "lbl_gap_yt", "gap_y_top", 0.0, 5.0, 0.1)
add_geom_slider(0, 3, "lbl_gap_yb", "gap_y_bot", 0.0, 5.0, 0.1)
add_geom_slider(1, 1, "lbl_depth_x", "depth_x", 0.02, 0.30, 0.01)
add_geom_slider(1, 2, "lbl_depth_y", "depth_y", 0.02, 0.30, 0.01)
add_geom_slider(1, 3, "lbl_gap_bot", "gap_bot_center", 0.0, 25.0, 0.5)

c_corner = tk.Frame(sec_geom, bg="#202024", highlightbackground="#38383f", highlightthickness=1, padx=6, pady=4)
c_corner.grid(row=2, column=0, columnspan=2, sticky="nsew", padx=3, pady=3)
bind_text(tk.Label(c_corner, bg="#202024", fg="#f4f4f5", font=("Segoe UI", 8)), "lbl_corner").pack(anchor="w")

corner_var = tk.StringVar(value=str(cfg.get("start_corner", "TR")))


def on_corner_change():
    val = corner_var.get()
    cfg["start_corner"] = val
    draw_overlay()
    save_global_only("status_start_corner", corner=tr(f"corner_{val}"))


corner_grid = tk.Frame(c_corner, bg="#202024")
corner_grid.pack(fill="x", pady=(2, 0))
corner_grid.columnconfigure(0, weight=1)
corner_grid.columnconfigure(1, weight=1)

corner_items = [
    ("TL", "corner_btn_TL", 0, 0),
    ("TR", "corner_btn_TR", 0, 1),
    ("BL", "corner_btn_BL", 1, 0),
    ("BR", "corner_btn_BR", 1, 1),
]
for code, text_key, r_i, c_i in corner_items:
    bind_text(tk.Radiobutton(
        corner_grid, variable=corner_var, value=code,
        bg="#202024", fg="#e4e4e7", selectcolor="#121215", activebackground="#202024", activeforeground="white",
        font=("Segoe UI", 7), command=on_corner_change
    ), text_key).grid(row=r_i, column=c_i, sticky="w")

c_grid_btn = tk.Frame(sec_geom, bg="#202024", highlightbackground="#38383f", highlightthickness=1, padx=6, pady=4)
c_grid_btn.grid(row=2, column=2, columnspan=2, sticky="nsew", padx=3, pady=3)
btn_ov = tk.Button(c_grid_btn, text=tr("btn_ov_show"), bg="#2563eb", fg="white", relief="flat",
                   font=("Segoe UI", 8, "bold"), cursor="hand2", command=lambda: toggle_overlay())
btn_ov.pack(fill="both", expand=True, ipady=2)


class ToolTip:
    def __init__(self, widget, text_key):
        self.widget = widget
        self.text_key = text_key
        self.tip = None
        widget.bind("<Enter>", self.show)
        widget.bind("<Leave>", self.hide)

    def show(self, _=None):
        text = tr(self.text_key)
        if self.tip or not text:
            return
        x = self.widget.winfo_rootx() + 18
        y = self.widget.winfo_rooty() + 18
        self.tip = tw = tk.Toplevel(self.widget)
        tw.wm_overrideredirect(True)
        tw.wm_attributes("-topmost", True)
        tw.wm_geometry(f"+{x}+{y}")
        lbl = tk.Label(
            tw, text=text, justify="left", wraplength=260,
            bg="#09090b", fg="#e4e4e7", relief="solid", borderwidth=1,
            highlightbackground="#38bdf8", highlightthickness=1,
            font=("Segoe UI", 8), padx=8, pady=5
        )
        lbl.pack()

    def hide(self, _=None):
        if self.tip:
            self.tip.destroy()
            self.tip = None


def add_info_badge(parent, text_key):
    badge = tk.Label(parent, text="ⓘ", bg="#202024", fg="#38bdf8", font=("Segoe UI", 8, "bold"), cursor="question_arrow")
    badge.pack(side="right")
    ToolTip(badge, text_key)


# --- НИЖНЯЯ ПАНЕЛЬ: ПАЙПЛАЙН + ПРОФИЛИ + ОПЦИИ ---
bottom_panel = tk.Frame(scrollable_frame, bg="#18181c", highlightbackground="#2e2e36", highlightthickness=1)
bottom_panel.pack(side="top", fill="x", padx=16, pady=(8, 14))
bottom_panel.columnconfigure(0, weight=5)
bottom_panel.columnconfigure(1, weight=3)
bottom_panel.columnconfigure(2, weight=3)

col_pipe = tk.Frame(bottom_panel, bg="#18181c", padx=10, pady=8)
col_pipe.grid(row=0, column=0, sticky="nsew")


def make_arrow(parent):
    tk.Label(parent, text="⬇", bg="#18181c", fg="#3b82f6", font=("Segoe UI", 9, "bold")).pack(pady=0)


card_mode = tk.Frame(col_pipe, bg="#202024", highlightbackground="#38383f", highlightthickness=1, padx=8, pady=4)
card_mode.pack(fill="x")
hdr1 = tk.Frame(card_mode, bg="#202024")
hdr1.pack(fill="x")
bind_text(tk.Label(hdr1, bg="#202024", fg="#f4f4f5", font=("Segoe UI", 8, "bold")), "pipe_1_title").pack(side="left")
add_info_badge(hdr1, "pipe_1_tip")
dom_var = tk.BooleanVar(value=bool(cfg["dominant"]))
bind_text(tk.Radiobutton(
    card_mode, variable=dom_var, value=False,
    bg="#202024", fg="#e4e4e7", selectcolor="#121215", activebackground="#202024", activeforeground="white",
    font=("Segoe UI", 8), command=lambda: cfg.update({"dominant": False})
), "pipe_1_avg").pack(anchor="w", pady=(2, 0))
bind_text(tk.Radiobutton(
    card_mode, variable=dom_var, value=True,
    bg="#202024", fg="#e4e4e7", selectcolor="#121215", activebackground="#202024", activeforeground="white",
    font=("Segoe UI", 8), command=lambda: cfg.update({"dominant": True})
), "pipe_1_dom").pack(anchor="w")

make_arrow(col_pipe)

card_hdr = tk.Frame(col_pipe, bg="#202024", highlightbackground="#38383f", highlightthickness=1, padx=8, pady=3)
card_hdr.pack(fill="x")
hdr2 = tk.Frame(card_hdr, bg="#202024")
hdr2.pack(fill="x")
bind_text(tk.Label(hdr2, bg="#202024", fg="#f4f4f5", font=("Segoe UI", 8)), "pipe_2_title").pack(side="left")
add_info_badge(hdr2, "pipe_2_tip")
s_hdr = tk.Scale(card_hdr, from_=0.3, to=1.8, resolution=0.05, orient="horizontal", bg="#202024", fg="#e4e4e7",
                 troughcolor="#121215", activebackground="#3b82f6", highlightthickness=0, bd=0, length=240,
                 command=lambda v: cfg.update({"hdr": float(v)}))
s_hdr.set(cfg["hdr"])
s_hdr.pack(fill="x")

make_arrow(col_pipe)

card_aces = tk.Frame(col_pipe, bg="#202024", highlightbackground="#38383f", highlightthickness=1, padx=8, pady=4)
card_aces.pack(fill="x")
hdr3 = tk.Frame(card_aces, bg="#202024")
hdr3.pack(fill="x")
bind_text(tk.Label(hdr3, bg="#202024", fg="#f4f4f5", font=("Segoe UI", 8)), "pipe_3_title").pack(side="left")
add_info_badge(hdr3, "pipe_3_tip")
aces_var = tk.BooleanVar(value=bool(cfg["aces"]))
aces_row = tk.Frame(card_aces, bg="#202024")
aces_row.pack(fill="x", pady=(1, 0))
bind_text(tk.Radiobutton(
    aces_row, variable=aces_var, value=False,
    bg="#202024", fg="#e4e4e7", selectcolor="#121215", activebackground="#202024", activeforeground="white",
    font=("Segoe UI", 8), command=lambda: cfg.update({"aces": False})
), "pipe_3_lin").pack(side="left", padx=(0, 10))
bind_text(tk.Radiobutton(
    aces_row, variable=aces_var, value=True,
    bg="#202024", fg="#e4e4e7", selectcolor="#121215", activebackground="#202024", activeforeground="white",
    font=("Segoe UI", 8), command=lambda: cfg.update({"aces": True})
), "pipe_3_aces").pack(side="left")

make_arrow(col_pipe)

card_sat = tk.Frame(col_pipe, bg="#202024", highlightbackground="#38383f", highlightthickness=1, padx=8, pady=3)
card_sat.pack(fill="x")
hdr4 = tk.Frame(card_sat, bg="#202024")
hdr4.pack(fill="x")
bind_text(tk.Label(hdr4, bg="#202024", fg="#f4f4f5", font=("Segoe UI", 8)), "pipe_4_title").pack(side="left")
add_info_badge(hdr4, "pipe_4_tip")
s_sat = tk.Scale(card_sat, from_=0.5, to=2.0, resolution=0.05, orient="horizontal", bg="#202024", fg="#e4e4e7",
                 troughcolor="#121215", activebackground="#3b82f6", highlightthickness=0, bd=0,
                 command=lambda v: cfg.update({"sat": float(v)}))
s_sat.set(cfg["sat"])
s_sat.pack(fill="x")

make_arrow(col_pipe)

card_gam = tk.Frame(col_pipe, bg="#202024", highlightbackground="#38383f", highlightthickness=1, padx=8, pady=4)
card_gam.pack(fill="x")

f_w = tk.Frame(card_gam, bg="#202024")
hdr5_w = tk.Frame(f_w, bg="#202024")
hdr5_w.pack(fill="x")
bind_text(tk.Label(hdr5_w, bg="#202024", fg="#f4f4f5", font=("Segoe UI", 8)), "pipe_5_w_title").pack(side="left")
add_info_badge(hdr5_w, "pipe_5_w_tip")
s_wgain = tk.Scale(f_w, from_=0.0, to=2.0, resolution=0.05, orient="horizontal", bg="#202024", fg="#e4e4e7",
                   troughcolor="#121215", activebackground="#3b82f6", highlightthickness=0, bd=0,
                   command=lambda v: cfg.update({"white_gain": float(v)}))
s_wgain.set(float(cfg.get("white_gain", 1.0)))
s_wgain.pack(fill="x")

f_g1 = tk.Frame(card_gam, bg="#202024")
f_g1.pack(fill="x", pady=(2, 0))
hdr5_g = tk.Frame(f_g1, bg="#202024")
hdr5_g.pack(fill="x")
lbl_gam_title = tk.Label(hdr5_g, text=tr("pipe_5_gam_sub"), bg="#202024", fg="#f4f4f5", font=("Segoe UI", 8))
lbl_gam_title.pack(side="left")
add_info_badge(hdr5_g, "pipe_5_gam_tip")
s_gamma = tk.Scale(f_g1, from_=1.0, to=10.0, resolution=0.1, orient="horizontal", bg="#202024", fg="#e4e4e7",
                   troughcolor="#121215", activebackground="#3b82f6", highlightthickness=0, bd=0,
                   command=lambda v: cfg.update({"gamma": float(v)}))
s_gamma.set(cfg["gamma"])
s_gamma.pack(fill="x")

f_g2 = tk.Frame(card_gam, bg="#202024")
f_g2.pack(fill="x", pady=(2, 0))
hdr5_s = tk.Frame(f_g2, bg="#202024")
hdr5_s.pack(fill="x")
bind_text(tk.Label(hdr5_s, bg="#202024", fg="#f4f4f5", font=("Segoe UI", 8)), "pipe_5_smooth").pack(side="left")
add_info_badge(hdr5_s, "pipe_5_smooth_tip")
s_smooth = tk.Scale(f_g2, from_=0.0, to=0.85, resolution=0.05, orient="horizontal", bg="#202024", fg="#e4e4e7",
                    troughcolor="#121215", activebackground="#3b82f6", highlightthickness=0, bd=0,
                    command=lambda v: cfg.update({"smooth": float(v)}))
s_smooth.set(cfg["smooth"])
s_smooth.pack(fill="x")


def update_wgain_visibility():
    if rgbw_var.get():
        f_w.pack(fill="x", before=f_g1)
        lbl_gam_title.config(text=tr("pipe_5_gam_sub"))
    else:
        f_w.pack_forget()
        lbl_gam_title.config(text=tr("pipe_5_gam_main"))
    scrollable_frame.update_idletasks()
    update_scrollregion()


update_wgain_visibility()

tk.Frame(bottom_panel, bg="#2e2e36", width=1).grid(row=0, column=0, sticky="nse")

col_prof = tk.Frame(bottom_panel, bg="#18181c", padx=10, pady=8)
col_prof.grid(row=0, column=1, sticky="nsew")

prof_hdr = tk.Frame(col_prof, bg="#18181c")
prof_hdr.pack(fill="x", pady=(0, 4))
bind_text(tk.Label(prof_hdr, bg="#18181c", fg="#e4e4e7", font=("Segoe UI", 9, "bold")), "sec_profiles").pack(side="left")


def add_profile():
    name = simpledialog.askstring(tr("dlg_new_prof_title"), tr("dlg_new_prof_prompt"), parent=root)
    if name:
        name = name.strip()
        created = False
        if name:
            with state_lock:
                if name not in profiles_cfg:
                    profiles_cfg[name] = {k: cfg[k] for k in BASE_PROFILE_TEMPLATE}
                    created = True
        if created:
            refresh_profile_list(select_name=name)
            apply_profile(name, save=True)
            set_status("status_prof_created", "#38bdf8", name=name)
    if tray_icon is not None:
        tray_icon.menu = build_tray_menu()


def del_profile():
    global active_profile_name
    with state_lock:
        if len(profiles_cfg) <= 1:
            set_status("status_prof_last_err", "#facc15")
            return
        del profiles_cfg[active_profile_name]
        next_name = next(iter(profiles_cfg.keys()))
    refresh_profile_list(select_name=next_name)
    apply_profile(next_name, save=True)
    if tray_icon is not None:
        tray_icon.menu = build_tray_menu()


tk.Button(prof_hdr, text="−", bg="#27272a", fg="#f87171", relief="flat", width=2, font=("Segoe UI", 8, "bold"),
          command=del_profile).pack(side="right", padx=(2, 0))
tk.Button(prof_hdr, text="+", bg="#27272a", fg="#4ade80", relief="flat", width=2, font=("Segoe UI", 8, "bold"),
          command=add_profile).pack(side="right")
prof_list_wrap = tk.Frame(col_prof, bg="#121215", highlightbackground="#38383f", highlightthickness=1)
prof_list_wrap.pack(fill="both", expand=True, pady=(0, 8))

prof_rows_widgets = []
_drag_state = {"idx": None}


def apply_profile(name, save=False):
    global active_profile_name
    if name not in profiles_cfg:
        return
    with state_lock:
        active_profile_name = name
        pdata = profiles_cfg[name]
        cfg.update(pdata)

    dom_var.set(bool(cfg["dominant"]))
    s_hdr.set(cfg["hdr"])
    aces_var.set(bool(cfg["aces"]))
    s_sat.set(cfg["sat"])
    s_wgain.set(float(cfg.get("white_gain", 1.0)))
    s_gamma.set(cfg["gamma"])
    s_smooth.set(cfg["smooth"])
    crop_var.set(bool(cfg["crop"]))
    hide_var.set(bool(cfg["hide_capture"]))
    apply_capture_exclusion()
    refresh_profile_list(select_name=name)

    if save:
        save_all_config("status_prof_active", name=name)
    else:
        set_status("status_prof_selected", "#38bdf8", name=name)


def _on_handle_press(event, idx):
    _drag_state["idx"] = idx


def _on_handle_motion(event):
    cur_idx = _drag_state["idx"]
    if cur_idx is None or not prof_rows_widgets:
        return
    target_idx = cur_idx
    for i, row_f in enumerate(prof_rows_widgets):
        ry = row_f.winfo_rooty()
        rh = row_f.winfo_height()
        if ry <= event.y_root <= ry + rh:
            target_idx = i
            break

    if target_idx != cur_idx:
        names = list(profiles_cfg.keys())
        moved_name = names.pop(cur_idx)
        names.insert(target_idx, moved_name)
        with state_lock:
            reordered = {k: profiles_cfg[k] for k in names}
            profiles_cfg.clear()
            profiles_cfg.update(reordered)
        _drag_state["idx"] = target_idx
        refresh_profile_list(select_name=active_profile_name)


def _on_handle_release(event):
    if _drag_state["idx"] is not None:
        _drag_state["idx"] = None
        save_global_only("status_prof_reordered")
        if tray_icon is not None:
            tray_icon.menu = build_tray_menu()


def refresh_profile_list(select_name=None):
    for w in prof_list_wrap.winfo_children():
        w.destroy()
    prof_rows_widgets.clear()

    target = select_name or active_profile_name
    for idx, pname in enumerate(profiles_cfg.keys()):
        is_active = (pname == target)
        row_bg = "#2563eb" if is_active else "#121215"
        fg_col = "#ffffff" if is_active else "#f4f4f5"
        grip_col = "#93c5fd" if is_active else "#71717a"

        row_f = tk.Frame(prof_list_wrap, bg=row_bg, cursor="hand2")
        row_f.pack(fill="x", padx=2, pady=1)

        grip_lbl = tk.Label(row_f, text="⋮⋮", bg=row_bg, fg=grip_col, font=("Segoe UI", 9, "bold"),
                            padx=5, pady=2, cursor="fleur")
        grip_lbl.pack(side="left")

        name_lbl = tk.Label(row_f, text=pname, bg=row_bg, fg=fg_col, font=("Segoe UI", 9),
                            anchor="w", pady=2)
        name_lbl.pack(side="left", fill="x", expand=True)

        name_lbl.bind("<Button-1>", lambda e, n=pname: apply_profile(n, save=True) if n != active_profile_name else None)
        grip_lbl.bind("<ButtonPress-1>", lambda e, i=idx: _on_handle_press(e, i))
        grip_lbl.bind("<B1-Motion>", _on_handle_motion)
        grip_lbl.bind("<ButtonRelease-1>", _on_handle_release)

        prof_rows_widgets.append(row_f)


btn_save_prof = tk.Button(col_prof, text=tr("btn_save_prof"), bg="#2563eb", fg="white",
                          relief="flat", font=("Segoe UI", 8, "bold"),
                          command=lambda: save_all_config("status_prof_saved_short", name=active_profile_name))
btn_save_prof.pack(fill="x", ipady=6)

tk.Frame(bottom_panel, bg="#2e2e36", width=1).grid(row=0, column=1, sticky="nse")

col_opts = tk.Frame(bottom_panel, bg="#18181c", padx=10, pady=8)
col_opts.grid(row=0, column=2, sticky="nsew")

bind_text(tk.Label(col_opts, bg="#18181c", fg="#e4e4e7", font=("Segoe UI", 9, "bold")), "sec_prof_opts").pack(anchor="w", pady=(0, 8))

crop_var = tk.BooleanVar(value=bool(cfg["crop"]))
hide_var = tk.BooleanVar(value=bool(cfg["hide_capture"]))

bind_text(tk.Checkbutton(
    col_opts, variable=crop_var, justify="left",
    bg="#18181c", fg="#f4f4f5", activebackground="#18181c", activeforeground="white", selectcolor="#27272a",
    font=("Segoe UI", 8), command=lambda: cfg.update({"crop": crop_var.get()})
), "chk_crop").pack(anchor="w", pady=(0, 10))


def on_toggle_hide():
    cfg["hide_capture"] = hide_var.get()
    apply_capture_exclusion()


bind_text(tk.Checkbutton(
    col_opts, variable=hide_var, justify="left",
    bg="#18181c", fg="#f4f4f5", activebackground="#18181c", activeforeground="white", selectcolor="#27272a",
    font=("Segoe UI", 8), command=on_toggle_hide
), "chk_hide").pack(anchor="w", pady=(0, 12))

tk.Frame(col_opts, bg="#2e2e36", height=1).pack(fill="x", pady=(4, 8))
bind_text(tk.Label(col_opts, bg="#18181c", fg="#a1a1aa", font=("Segoe UI", 8, "bold")), "sec_system").pack(anchor="w", pady=(0, 6))

autostart_var = tk.BooleanVar(value=is_autostart_enabled())
bind_text(tk.Checkbutton(
    col_opts, variable=autostart_var, justify="left",
    bg="#18181c", fg="#f4f4f5", activebackground="#18181c", activeforeground="white", selectcolor="#27272a",
    font=("Segoe UI", 8), command=lambda: set_autostart(autostart_var.get())
), "chk_autostart").pack(anchor="w", pady=(0, 8))

hotkeys_var = tk.BooleanVar(value=bool(cfg.get("hotkeys_enabled", True)))
hk_row = tk.Frame(col_opts, bg="#18181c")
hk_row.pack(fill="x", pady=(0, 10))


def on_toggle_hotkeys():
    val = hotkeys_var.get()
    with state_lock:
        cfg["hotkeys_enabled"] = val
    if val:
        setup_hotkeys()
        save_global_only("status_hotkeys_on")
    else:
        stop_hotkeys()
        save_global_only("status_hotkeys_off")


bind_text(tk.Checkbutton(
    hk_row, variable=hotkeys_var, justify="left",
    bg="#18181c", fg="#f4f4f5", activebackground="#18181c", activeforeground="white", selectcolor="#27272a",
    font=("Segoe UI", 8), command=on_toggle_hotkeys
), "chk_hotkeys").pack(side="left", anchor="w")

hk_badge = tk.Label(hk_row, text="ⓘ", bg="#18181c", fg="#38bdf8", font=("Segoe UI", 8, "bold"), cursor="question_arrow")
hk_badge.pack(side="right", anchor="n", pady=(2, 0))
ToolTip(hk_badge, "tip_hotkeys")

tk.Frame(col_opts, bg="#2e2e36", height=1).pack(fill="x", pady=(4, 8))
bind_text(tk.Label(col_opts, bg="#18181c", fg="#a1a1aa", font=("Segoe UI", 8, "bold")), "lbl_lang").pack(anchor="w", pady=(0, 4))

lang_row = tk.Frame(col_opts, bg="#18181c")
lang_row.pack(fill="x", pady=(0, 6))


def switch_language(new_lang):
    global current_lang, last_dirty_state
    if new_lang == current_lang or new_lang not in TRANSLATIONS:
        return
    current_lang = new_lang
    with state_lock:
        cfg["lang"] = new_lang

    for w, k in I18N_WIDGETS:
        if w.winfo_exists():
            w.config(text=tr(k))

    btn_ov.config(text=tr("btn_ov_hide" if (overlay_win and overlay_win.winfo_exists()) else "btn_ov_show"))
    lbl_gam_title.config(text=tr("pipe_5_gam_sub" if rgbw_var.get() else "pipe_5_gam_main"))
    last_dirty_state = None
    refresh_ports()
    if tray_icon is not None:
        tray_icon.menu = build_tray_menu()
    update_lang_buttons()
    save_global_only()


btn_lang_ru = tk.Button(lang_row, text="Русский", relief="flat", font=("Segoe UI", 8, "bold"),
                        cursor="hand2", command=lambda: switch_language("ru"))
btn_lang_ru.pack(side="left", fill="x", expand=True, padx=(0, 2), ipady=2)

btn_lang_en = tk.Button(lang_row, text="English", relief="flat", font=("Segoe UI", 8, "bold"),
                        cursor="hand2", command=lambda: switch_language("en"))
btn_lang_en.pack(side="left", fill="x", expand=True, padx=(2, 0), ipady=2)


def update_lang_buttons():
    is_ru = (current_lang == "ru")
    btn_lang_ru.config(bg="#2563eb" if is_ru else "#27272a", fg="white" if is_ru else "#a1a1aa")
    btn_lang_en.config(bg="#2563eb" if not is_ru else "#27272a", fg="white" if not is_ru else "#a1a1aa")


update_lang_buttons()
refresh_profile_list(active_profile_name)


def update_combined_hover():
    global hovered_idx
    new_idx = mini_hover_idx if mini_hover_idx is not None else screen_hover_idx
    if hovered_idx != new_idx:
        hovered_idx = new_idx
        total = get_total_leds()
        if new_idx is not None:
            set_status("status_zone_hover", "#facc15", idx=new_idx + 1, total=total)
        else:
            with status_lock:
                prev_key = last_worker_status["key"]
                prev_kw = dict(last_worker_status["kwargs"])
                prev_fg = last_worker_status["fg"]
            set_status(prev_key, prev_fg, **prev_kw)
        draw_overlay()


def poll_screen_hover():
    global screen_hover_idx
    if not (overlay_win and overlay_win.winfo_exists()):
        if screen_hover_idx is not None:
            screen_hover_idx = None
            update_combined_hover()
        return

    pos = get_cursor_pos()
    if pos is None:
        return

    px, py = pos
    ox = overlay_win.winfo_rootx()
    oy = overlay_win.winfo_rooty()
    ow = max(1, overlay_win.winfo_width())
    oh = max(1, overlay_win.winfo_height())

    try:
        rx, ry = root.winfo_rootx(), root.winfo_rooty()
        rw, rh = root.winfo_width(), root.winfo_height()
        if rx <= px <= rx + rw and ry <= py <= ry + rh:
            if screen_hover_idx is not None:
                screen_hover_idx = None
                update_combined_hover()
            return
    except Exception:
        pass

    nx = (px - ox) / float(ow)
    ny = (py - oy) / float(oh)
    if 0.0 <= nx <= 1.0 and 0.0 <= ny <= 1.0:
        found = next((i for i, (x1, y1, x2, y2) in enumerate(get_zones(use_crop=True)) if x1 <= nx <= x2 and y1 <= ny <= y2), None)
    else:
        found = None

    if screen_hover_idx != found:
        screen_hover_idx = found
        update_combined_hover()


def draw_overlay():
    if overlay_win and overlay_win.winfo_exists():
        ov_c = overlay_win.children["ov_canvas"]
        ov_c.delete("all")
        sw, sh = overlay_win.winfo_screenwidth(), overlay_win.winfo_screenheight()
        cy0, cy1 = crop_bounds
        if cy0 > 0.001:
            ov_c.create_line(0, cy0*sh, sw, cy0*sh, fill="#38bdf8", dash=(6, 4), width=2)
        if cy1 < 0.999:
            ov_c.create_line(0, cy1*sh, sw, cy1*sh, fill="#38bdf8", dash=(6, 4), width=2)

        for idx, (x1, y1, x2, y2) in enumerate(get_zones(use_crop=True)):
            if idx == hovered_idx:
                ov_c.create_rectangle(x1*sw, y1*sh, x2*sw, y2*sh, outline="#ffffff", fill="#facc15", width=3)
                ov_c.create_text((x1+x2)*sw/2, (y1+y2)*sh/2, text=str(idx+1), fill="#010101", font=("Segoe UI", 10, "bold"))
            elif idx == 0:
                ov_c.create_rectangle(x1*sw, y1*sh, x2*sw, y2*sh, outline="#ffffff", fill="#010101", width=2)
            elif idx == 1:
                ov_c.create_rectangle(x1*sw, y1*sh, x2*sw, y2*sh, outline="#60a5fa", fill="#2563eb", width=2)
            else:
                ov_c.create_rectangle(x1*sw, y1*sh, x2*sw, y2*sh, outline="#ef4444", width=2)


def toggle_overlay():
    global overlay_win, screen_hover_idx
    if overlay_win and overlay_win.winfo_exists():
        overlay_win.destroy()
        overlay_win = None
        screen_hover_idx = None
        update_combined_hover()
        btn_ov.config(text=tr("btn_ov_show"), bg="#2563eb")
    else:
        overlay_win = tk.Toplevel(root)
        overlay_win.attributes("-fullscreen", True, "-topmost", True, "-transparentcolor", "black")
        overlay_win.configure(bg="black")
        ov_c = tk.Canvas(overlay_win, name="ov_canvas", bg="black", highlightthickness=0)
        ov_c.pack(fill="both", expand=True)
        set_click_through(overlay_win, True)
        set_capture_exclusion(overlay_win, bool(cfg["hide_capture"]))
        btn_ov.config(text=tr("btn_ov_hide"), bg="#dc2626")
        draw_overlay()


def on_mini_motion(e):
    global mini_hover_idx
    nx, ny = e.x / CW, e.y / CH
    found = next((i for i, (x1, y1, x2, y2) in enumerate(get_zones(use_crop=True)) if x1 <= nx <= x2 and y1 <= ny <= y2), None)
    if mini_hover_idx != found:
        mini_hover_idx = found
        update_combined_hover()


def on_mini_leave(e):
    global mini_hover_idx
    if mini_hover_idx is not None:
        mini_hover_idx = None
        update_combined_hover()


canvas.bind("<Motion>", on_mini_motion)
canvas.bind("<Leave>", on_mini_leave)

last_crop_drawn = (0.0, 1.0)
last_dirty_state = None
last_hovered_drawn = -2


def update_preview():
    global last_crop_drawn, last_dirty_state, last_zones_ref, _last_start_side, ui_visible, last_hovered_drawn
    poll_screen_hover()

    if crop_bounds != last_crop_drawn:
        last_crop_drawn = crop_bounds
        draw_overlay()

    is_minimized = (root.state() == "iconic") or (not root.winfo_viewable())
    ui_visible = not is_minimized
    if not is_minimized:
        with status_lock:
            s_text = tr(status_state["key"], **status_state["kwargs"])
            s_fg = status_state["fg"]
        if status.cget("text") != s_text or status.cget("fg") != s_fg:
            status.config(text=s_text, fg=s_fg)

        dirty = is_profile_dirty()
        if dirty != last_dirty_state:
            last_dirty_state = dirty
            if dirty:
                btn_save_prof.config(text=tr("btn_save_prof_dirty"), bg="#d97706", fg="white")
            else:
                btn_save_prof.config(text=tr("btn_save_prof"), bg="#2563eb", fg="white")

        cy0, cy1 = crop_bounds
        corner = str(cfg.get("start_corner", "TR"))
        start_txt = tr("start_cw" if cfg["clockwise"] else "start_ccw")
        is_left = corner in ("TL", "BL")
        is_top = corner in ("TL", "TR")
        rel_y = min(0.92, max(0.08, (cy0 + 0.08) if is_top else (cy1 - 0.08)))
        if is_left:
            if _last_start_side != "L":
                lbl_start_right.place_forget()
                _last_start_side = "L"
            lbl_start_left.config(text=f"{start_txt} →")
            lbl_start_left.place(relx=1.0, rely=rel_y, anchor="e", x=-8)
        else:
            if _last_start_side != "R":
                lbl_start_left.place_forget()
                _last_start_side = "R"
            lbl_start_right.config(text=f"← {start_txt}")
            lbl_start_right.place(relx=0.0, rely=rel_y, anchor="w", x=8)
    
        zones = get_zones(use_crop=True)
        if len(rects) != len(zones):
            rebuild_preview_rects()

        coords_changed = (zones is not last_zones_ref)
        if coords_changed:
            last_zones_ref = zones

        hover_changed = (hovered_idx != last_hovered_drawn) or coords_changed
        if hover_changed:
            last_hovered_drawn = hovered_idx

        rgb_snap = latest_rgb
        for idx, (x1, y1, x2, y2) in enumerate(zones):
            if coords_changed:
                canvas.coords(rects[idx], x1*CW, y1*CH, x2*CW, y2*CH)
            if idx == hovered_idx:
                fill_hex = "#facc15"
            elif idx < len(rgb_snap):
                r, g, b = rgb_snap[idx]
                fill_hex = f"#{r:02x}{g:02x}{b:02x}"
            else:
                fill_hex = "#000000"

            if hover_changed:
                if idx == hovered_idx or idx == 0:
                    out_col = "#ffffff"
                elif idx == 1:
                    out_col = "#38bdf8"
                else:
                    out_col = "#27272a"
                canvas.itemconfig(rects[idx], fill=fill_hex, outline=out_col)
                prev_hex[idx] = fill_hex
            elif prev_hex[idx] != fill_hex:
                canvas.itemconfig(rects[idx], fill=fill_hex)
                prev_hex[idx] = fill_hex

    if running:
        root.after(65, update_preview)


worker_thread = None


def on_close():
    global running
    running = False
    stop_event.set()
    if os.name == "nt":
        stop_hotkeys()
        if "_wakeup_event" in globals() and _wakeup_event:
            ctypes.windll.kernel32.SetEvent(_wakeup_event)

    _schedule_config_write(_snapshot_payload(update_active_prof=False))
    _flush_pending_config(do_fsync=True)
    try:
        if overlay_win and overlay_win.winfo_exists():
            overlay_win.destroy()
        root.withdraw()
        root.update()
    except Exception:
        pass
    if worker_thread is not None and worker_thread.is_alive():
        worker_thread.join(timeout=0.8)
    root.destroy()


tray_icon = None


def create_tray_image():
    img = Image.new("RGBA", (64, 64), (0, 0, 0, 0))
    d = ImageDraw.Draw(img)
    d.ellipse((4, 4, 60, 60), fill="#18181c", outline="#38bdf8", width=4)
    d.ellipse((18, 18, 46, 46), fill="#4ade80")
    return img


def show_window(icon=None, item=None):
    root.after(0, lambda: (root.deiconify(), root.lift(), root.focus_force()))


def hide_to_tray():
    if overlay_win and overlay_win.winfo_exists():
        toggle_overlay()
    root.withdraw()


def quit_app(icon=None, item=None):
    if tray_icon is not None:
        tray_icon.stop()
    root.after(0, on_close)


def select_profile_from_tray(name):
    def _action(icon, item):
        root.after(0, lambda: (
            apply_profile(name, save=True),
            refresh_profile_list(select_name=name)
        ))
    return _action


def build_tray_menu():
    prof_items = [
        pystray.MenuItem(
            pname,
            select_profile_from_tray(pname),
            checked=lambda item, n=pname: active_profile_name == n,
            radio=True
        )
        for pname in profiles_cfg.keys()
    ]
    return pystray.Menu(
        pystray.MenuItem(tr("tray_open"), show_window, default=True),
        pystray.Menu.SEPARATOR,
        pystray.MenuItem(tr("tray_profiles"), pystray.Menu(*prof_items)),
        pystray.Menu.SEPARATOR,
        pystray.MenuItem(tr("tray_exit"), quit_app)
    )


hotkey_tid = None
hotkey_thread = None


def stop_hotkeys():
    global hotkey_tid, hotkey_thread
    if os.name == "nt" and hotkey_tid is not None:
        ctypes.windll.user32.PostThreadMessageW(hotkey_tid, 0x0012, 0, 0)  # WM_QUIT
    if hotkey_thread is not None and hotkey_thread.is_alive():
        hotkey_thread.join(timeout=0.3)
    hotkey_tid = None
    hotkey_thread = None


def setup_hotkeys():
    global hotkey_thread
    if os.name != "nt" or not cfg.get("hotkeys_enabled", True):
        return
    if hotkey_thread is not None and hotkey_thread.is_alive():
        return

    def hotkey_loop():
        global hotkey_tid
        user32 = ctypes.windll.user32
        hotkey_tid = ctypes.windll.kernel32.GetCurrentThreadId()
        MOD_ALT = 0x0001
        MOD_CONTROL = 0x0002
        MOD_NOREPEAT = 0x4000
        WM_HOTKEY = 0x0312

        for i in range(9):
            user32.RegisterHotKey(None, i + 1, MOD_ALT | MOD_CONTROL | MOD_NOREPEAT, 0x31 + i)

        msg = ctypes.wintypes.MSG()
        while running and cfg.get("hotkeys_enabled", True) and user32.GetMessageW(ctypes.byref(msg), None, 0, 0) > 0:
            if msg.message == WM_HOTKEY:
                idx = msg.wParam - 1
                with state_lock:
                    names = list(profiles_cfg.keys())
                if 0 <= idx < len(names):
                    target = names[idx]
                    root.after(0, lambda t=target: (
                        apply_profile(t, save=True),
                        refresh_profile_list(select_name=t)
                    ))

        for i in range(9):
            user32.UnregisterHotKey(None, i + 1)
        hotkey_tid = None

    hotkey_thread = threading.Thread(target=hotkey_loop, daemon=True)
    hotkey_thread.start()


def start_tray():
    global tray_icon
    tray_icon = pystray.Icon("AmbiHDR", create_tray_image(), "AmbiHDR", menu=build_tray_menu())
    threading.Thread(target=tray_icon.run, daemon=True).start()


apply_capture_exclusion()
worker_thread = threading.Thread(target=worker, daemon=True)
worker_thread.start()
update_preview()
setup_hotkeys()
start_tray()
root.protocol("WM_DELETE_WINDOW", hide_to_tray)
_win_icon = ImageTk.PhotoImage(create_tray_image())
root.iconphoto(True, _win_icon)

if os.name == "nt" and _wakeup_event:
    def wakeup_listener():
        kernel32 = ctypes.windll.kernel32
        while running:
            res = kernel32.WaitForSingleObject(_wakeup_event, 500)
            if res == 0 and running:  # WAIT_OBJECT_0
                show_window()
    threading.Thread(target=wakeup_listener, daemon=True).start()

if "--minimized" in sys.argv:
    root.withdraw()

gc.collect()
root.mainloop()
