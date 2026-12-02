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

RUN_REG_PATH = r"Software\Microsoft\Windows\CurrentVersion\Run"
APP_REG_NAME = "AmbiHDR"

IS_COMPILED = getattr(sys, "frozen", False) or ("__compiled__" in globals())
APP_DIR = os.path.dirname(os.path.abspath(sys.argv[0])) if IS_COMPILED else os.path.dirname(os.path.abspath(__file__))
CONFIG_FILE = os.path.join(APP_DIR, "config.json")


DEFAULT_GLOBAL = {
    "port": "COM9",
    "baud": 500000,
    "fps": 55,
    "leds_x_top": 61,
    "leds_x_bot": 61,
    "leds_y": 33,
    "start_corner": "TR",  # TR (Верх-Право), TL (Верх-Лево), BL (Низ-Лево), BR (Низ-Право)
    "clockwise": False,
    "color_order": "RGB",
    "rgbw_mode": True,
    "rgbw_4byte": True,
    "white_gain": 1.0,
    "gap_x": 1.1,
    "gap_bot_center": 0.0,
    "gap_y_top": 1.5,
    "gap_y_bot": 0.9,
    "depth_x": 0.10,
    "depth_y": 0.14
}

DEFAULT_PROFILES = {
    "Универсальный": {
        "dominant": False,
        "hdr": 1.05,
        "aces": False,
        "sat": 1.25,
        "gamma": 2.2,
        "smooth": 0.35,
        "crop": True,
        "hide_capture": True
    },
    "Кино 21:9": {
        "dominant": False,
        "hdr": 1.15,
        "aces": True,
        "sat": 1.25,
        "gamma": 2.4,
        "smooth": 0.45,
        "crop": True,
        "hide_capture": True
    },
    "Игры": {
        "dominant": False,
        "hdr": 1.05,
        "aces": False,
        "sat": 1.30,
        "gamma": 2.1,
        "smooth": 0.25,
        "crop": False,
        "hide_capture": True
    },
    "Ночь (мягкий)": {
        "dominant": False,
        "hdr": 0.75,
        "aces": True,
        "sat": 1.15,
        "gamma": 2.5,
        "smooth": 0.50,
        "crop": True,
        "hide_capture": True
    }
}

COLOR_ORDERS = {
    "RGB": (0, 1, 2),
    "GRB": (1, 0, 2),
    "BRG": (2, 0, 1),
    "RBG": (0, 2, 1),
    "GBR": (1, 2, 0),
    "BGR": (2, 1, 0),
}

CORNER_LABELS = {
    "TR": "Верх-Право",
    "TL": "Верх-Лево",
    "BL": "Низ-Лево",
    "BR": "Низ-Право",
}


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
    if g.get("start_corner") not in CORNER_LABELS:
        g["start_corner"] = "TR"
    g["rgbw_4byte"] = bool(g.get("rgbw_mode", True))

def load_all_config():
    g = DEFAULT_GLOBAL.copy()
    profiles = {k: v.copy() for k, v in DEFAULT_PROFILES.items()}
    active_prof = "Универсальный"

    if os.path.exists(CONFIG_FILE):
        try:
            with open(CONFIG_FILE, "r", encoding="utf-8") as f:
                saved = json.load(f)
            if isinstance(saved, dict):
                if "global" in saved and "profiles" in saved:
                    migrate_global_dict(g, saved["global"])
                    if isinstance(saved["profiles"], dict) and saved["profiles"]:
                        profiles = {}
                        base_prof = DEFAULT_PROFILES["Универсальный"]
                        for pname, pdata in saved["profiles"].items():
                            merged = base_prof.copy()
                            if isinstance(pdata, dict):
                                merged.update(pdata)
                            profiles[pname] = merged
                    if saved.get("active_profile") in profiles:
                        active_prof = saved["active_profile"]
                else:
                    migrate_global_dict(g, saved)
                    migrated = DEFAULT_PROFILES["Универсальный"].copy()
                    for k in migrated:
                        if k in saved:
                            migrated[k] = saved[k]
                    profiles["Универсальный"] = migrated
        except Exception as e:
            print(f"Ошибка чтения {CONFIG_FILE}: {e}")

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

def _write_config_atomic(payload):
    tmp_file = CONFIG_FILE + ".tmp"
    with open(tmp_file, "w", encoding="utf-8") as f:
        json.dump(payload, f, indent=4, ensure_ascii=False)
        f.flush()
        os.fsync(f.fileno())
    os.replace(tmp_file, CONFIG_FILE)

def save_global_only(status_msg=None, silent=False):
    with state_lock:
        for k in g_cfg:
            if k in cfg:
                g_cfg[k] = cfg[k]
        g_cfg["rgbw_4byte"] = bool(g_cfg.get("rgbw_mode", True))
        payload = {
            "active_profile": active_profile_name,
            "global": g_cfg,
            "profiles": profiles_cfg
        }
    try:
        _write_config_atomic(payload)
        if not silent:
            set_status(status_msg or "Общие настройки сохранены", "#38bdf8")
    except Exception as e:
        if not silent:
            set_status(f"Ошибка сохранения: {e}", "#f87171")

def save_all_config(status_msg=None):
    with state_lock:
        for k in g_cfg:
            if k in cfg:
                g_cfg[k] = cfg[k]
        g_cfg["rgbw_4byte"] = bool(g_cfg.get("rgbw_mode", True))
        prof_data = {}
        for k in DEFAULT_PROFILES["Универсальный"]:
            prof_data[k] = cfg[k]
        profiles_cfg[active_profile_name] = prof_data

        payload = {
            "active_profile": active_profile_name,
            "global": g_cfg,
            "profiles": profiles_cfg
        }
    try:
        _write_config_atomic(payload)
        set_status(status_msg or f"Сохранено в профиль «{active_profile_name}»", "#38bdf8")
    except Exception as e:
        set_status(f"Ошибка сохранения: {e}", "#f87171")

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
                set_status("Автозапуск с Windows: ВКЛ", "#4ade80")
            else:
                try:
                    winreg.DeleteValue(key, APP_REG_NAME)
                except FileNotFoundError:
                    pass
                set_status("Автозапуск с Windows: ВЫКЛ", "#a1a1aa")
    except Exception as e:
        set_status(f"Ошибка автозапуска: {e}", "#f87171")


running = True
latest_rgb = np.zeros((get_total_leds(), 3), dtype=np.uint8)
crop_bounds = (0.0, 1.0)
overlay_win = None
hovered_idx = None
mini_hover_idx = None
screen_hover_idx = None
stop_event = threading.Event()

status_state = {"text": "Запуск...", "fg": "#4ade80"}
last_worker_status = {"text": "Запуск...", "fg": "#4ade80"}
status_lock = threading.Lock()

_zones_cache = {}
_zones_lock = threading.Lock()

def set_status(text, fg="#4ade80", from_worker=False):
    with status_lock:
        if from_worker:
            last_worker_status["text"] = text
            last_worker_status["fg"] = fg
            if hovered_idx is not None:
                return
        status_state["text"] = text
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
    if corner not in CORNER_LABELS:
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
    """
    Классифицирует BGR-кадр (int16) в 14 корзин:
      0: чёрный / глубокая тень
      1: ахроматический (серый / белый / бледно-пастельный)
      2..13: 12 секторов цветового круга по 30° каждый
    """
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

def apply_linear_rgbw_gamma_and_order(linear_rgb, led_gamma_exp, smooth_alpha, prev_wire, order_name, rgbw_on, w_gain):
    order = COLOR_ORDERS.get(order_name, (0, 1, 2))

    if rgbw_on:
        w_lin = np.min(linear_rgb, axis=1, keepdims=True)
        # Вычитаем из RGB только тот объём белого, который реально выдаст W-диод при w_gain <= 1.0
        w_eff = np.clip(w_lin * min(1.0, w_gain), 0.0, 1.0)
        rgb_lin_clean = np.clip(linear_rgb - w_eff, 0.0, 1.0)
        w_lin_scaled = np.clip(w_lin * w_gain, 0.0, 1.0)

        rgb_gam = np.power(rgb_lin_clean, led_gamma_exp)
        w_gam = np.power(w_lin_scaled, led_gamma_exp)

        reordered_rgb = rgb_gam[:, order]
        wire_target = np.concatenate([reordered_rgb, w_gam], axis=1)
    else:
        rgb_gam = np.power(linear_rgb, led_gamma_exp)
        wire_target = rgb_gam[:, order]

    if prev_wire is None or prev_wire.shape != wire_target.shape:
        return wire_target.copy()
    return wire_target * smooth_alpha + prev_wire * (1.0 - smooth_alpha)


def worker():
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
                raise RuntimeError("Не удалось инициализировать DXCAM")
            with state_lock:
                cur_fps = int(cfg["fps"])
            cam.start(target_fps=cur_fps)
            set_status(f"Работает -> {cur_port} ({cur_fps} FPS)", "#4ade80", from_worker=True)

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
                            raise RuntimeError("Ошибка смены FPS DXCAM")
                        cam.start(target_fps=cur_fps)

                frame = cam.get_latest_frame()
                if frame is None:
                    none_streak += 1
                    last_frame_t = time.perf_counter()
                    if none_streak >= 220:
                        raise RuntimeError("Переинициализация захвата (смена режима экрана)...")
                    time.sleep(0.002)
                    continue
                none_streak = 0
                proc_t0 = time.perf_counter()

                now_perf = time.perf_counter()
                dt = min(0.05, max(0.001, now_perf - last_frame_t))
                last_frame_t = now_perf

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

                # Гарантированная синхронизация буферов с фактическим len(zones) без TOCTOU-гонки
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
                small = img[::step_y, ::step_x, :3]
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
                    hue_map, weights = quantize_bgr_to_12_sectors(sm_blur)

                    raw_colors = np.zeros((n_zones, 3), dtype=np.float32)
                    for idx_z, (x_a, y_a, x_b, y_b) in enumerate(zones):
                        y1_i = min(bh - 1, max(0, int(y_a * bh)))
                        y2_i = min(bh, max(y1_i + 1, int(y_b * bh)))
                        x1_i = min(bw - 1, max(0, int(x_a * bw)))
                        x2_i = min(bw, max(x1_i + 1, int(x_b * bw)))
                        h_patch = hue_map[y1_i:y2_i, x1_i:x2_i].ravel()
                        if h_patch.size == 0:
                            continue
                        w_patch = weights[y1_i:y2_i, x1_i:x2_i].ravel()
                        p_patch = sm_blur[y1_i:y2_i, x1_i:x2_i].reshape(-1, 3)

                        scores = np.bincount(h_patch, weights=w_patch, minlength=14)
                        win = int(np.argmax(scores))
                        if scores[win] > 0:
                            raw_colors[idx_z] = p_patch[h_patch == win].mean(axis=0)[::-1]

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
                    # Векторный расчёт среднего по всем 188 зонам за 1 проход (без цикла for)
                    z_arr = np.asarray(zones, dtype=np.float32)
                    x1s = np.clip((z_arr[:, 0] * sw).astype(np.int32), 0, sw - 1)
                    y1s = np.clip((z_arr[:, 1] * sh).astype(np.int32), 0, sh - 1)
                    x2s = np.clip(np.maximum(x1s + 1, (z_arr[:, 2] * sw).astype(np.int32)), 1, sw)
                    y2s = np.clip(np.maximum(y1s + 1, (z_arr[:, 3] * sh).astype(np.int32)), 1, sh)

                    # Интегральное изображение (сумма пикселей)
                    ii = np.zeros((sh + 1, sw + 1, 3), dtype=np.float32)
                    np.cumsum(np.cumsum(small[:, :, ::-1], axis=0, dtype=np.float32), axis=1, out=ii[1:, 1:])

                    sums = ii[y2s, x2s] - ii[y1s, x2s] - ii[y2s, x1s] + ii[y1s, x1s]
                    areas = ((y2s - y1s) * (x2s - x1s))[:, None]
                    colors = sums / areas


                fps_cnt += 1
                if now - fps_t0 >= 1.0:
                    elapsed = now - fps_t0
                    real_fps = int(round(fps_cnt / elapsed))
                    cpu_load = busy_time / elapsed
                    fps_cnt, fps_t0, busy_time = 0, now, 0.0

                    crop_pct = int(round((crop_bounds[0] + (1.0 - crop_bounds[1])) * 100))
                    crop_tag = f" | Полосы: -{crop_pct}%" if crop_pct >= 2 else ""
                    mode_tag = "RGBW" if cur_4byte else "RGB"

                    if cpu_load > 0.85 and real_fps < cur_fps * 0.8:
                        set_status(f"Перегрузка CPU: {real_fps}/{cur_fps} FPS (снизьте FPS)", "#facc15", from_worker=True)
                    elif real_fps < cur_fps * 0.8:
                        set_status(f"Работает -> {cur_port} [{mode_tag}] (Статика: {real_fps} FPS{crop_tag})", "#4ade80", from_worker=True)
                    else:
                        set_status(f"Работает -> {cur_port} [{mode_tag}] ({real_fps}/{cur_fps} FPS{crop_tag})", "#4ade80", from_worker=True)
                
                # 1. sRGB -> линейное пространство (приближение 2.2)
                c_srgb = np.clip(np.asarray(colors, dtype=np.float32) / 255.0, 0.0, 1.0)
                c_lin = np.power(c_srgb, 2.2) * (snap_hdr ** 2.2)

                # 2. Линейный ACES (Narkowicz)
                if snap_aces:
                    c_lin = (c_lin * (2.51 * c_lin + 0.03)) / (c_lin * (2.43 * c_lin + 0.59) + 0.14)
                    c_lin = np.clip(c_lin / 0.803, 0.0, 1.0)
                else:
                    c_lin = np.clip(c_lin, 0.0, 1.0)

                # 3. Насыщенность в линейном пространстве (Rec.709)
                lum = (c_lin[:, 0]*0.2126 + c_lin[:, 1]*0.7152 + c_lin[:, 2]*0.0722)[:, None]
                c_lin = np.clip(lum + (c_lin - lum) * snap_sat, 0.0, 1.0)

                # 4. Коэффициент плавности (исключаем двойное сглаживание при активном гистерезисе)
                if snap_smooth <= 1e-4:
                    smooth_alpha = 1.0
                else:
                    base_alpha = 1.0 - (snap_smooth ** (dt * 60.0))
                    if snap_dom and np.any(dom_hyst_active):
                        boosted_alpha = 1.0 - ((snap_smooth * 0.45) ** (dt * 60.0))
                        smooth_alpha = np.where(dom_hyst_active, boosted_alpha, base_alpha)[:, None]
                    else:
                        smooth_alpha = base_alpha

                # 5. Превью на мониторе: обратно в sRGB (1/2.2), с учётом отличия пользовательской гаммы от 2.2
                preview_exp = (snap_gamma / 2.2) / 2.2
                c_prev_target = np.power(c_lin, preview_exp)
                if prev_preview.shape != c_prev_target.shape:
                    prev_preview = c_prev_target.copy()
                else:
                    prev_preview = c_prev_target * smooth_alpha + prev_preview * (1.0 - smooth_alpha)
                latest_rgb = (prev_preview * 255).astype(np.uint8)

                # 6. Вывод на адресную ленту с итоговой гаммой snap_gamma
                led_gamma_exp = snap_gamma / 2.2
                prev_wire = apply_linear_rgbw_gamma_and_order(
                    c_lin, led_gamma_exp, smooth_alpha, prev_wire,
                    snap_order, snap_rgbw, snap_w_gain
                )
                out = (prev_wire * 255).astype(np.uint8)
                if not tx_q.full():
                    tx_q.put_nowait(header + out.tobytes())
                busy_time += time.perf_counter() - proc_t0


        except Exception as e:
            set_status(f"Ошибка: {e}", "#f87171", from_worker=True)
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
root.geometry("830x920")
root.minsize(760, 620)
root.configure(bg="#141417")

top_fixed = tk.Frame(root, bg="#141417")
top_fixed.pack(side="top", fill="x")

status = tk.Label(top_fixed, text="Запуск...", bg="#141417", fg="#4ade80", font=("Segoe UI", 10, "bold"))
status.pack(pady=(6, 2))

CW, CH = 540, 195
canvas = tk.Canvas(top_fixed, width=CW, height=CH, bg="#09090b", highlightthickness=1, highlightbackground="#3f3f46")
canvas.pack(pady=2)
rects = []
start_lbl = canvas.create_text(CW-42, 24, text="СТАРТ ↺", fill="#4ade80", font=("Segoe UI", 8, "bold"))
last_zones_ref = None

def rebuild_preview_rects():
    global rects, last_zones_ref
    for r in rects:
        canvas.delete(r)
    total = get_total_leds()
    rects = [canvas.create_rectangle(0, 0, 1, 1, outline="#27272a", fill="#000000") for _ in range(total)]
    last_zones_ref = None
    canvas.tag_raise(start_lbl)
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
        if event.widget == prof_listbox and prof_listbox.size() > 11:
            return
        if scroll_canvas.yview() != (0.0, 1.0):
            scroll_canvas.yview_scroll(int(-1 * (event.delta / 120)), "units")

root.bind_all("<MouseWheel>", _on_mousewheel)

def make_section(title, cols=3, expanded=True):
    wrapper = tk.Frame(scrollable_frame, bg="#141417")
    wrapper.pack(fill="x", padx=16, pady=(4, 0))

    header = tk.Frame(wrapper, bg="#1c1c21", highlightbackground="#2e2e36", highlightthickness=1, cursor="hand2")
    header.pack(fill="x", pady=(0, 3))

    arrow_lbl = tk.Label(header, text="▼" if expanded else "▶", bg="#1c1c21", fg="#a1a1aa", font=("Segoe UI", 8))
    arrow_lbl.pack(side="left", padx=(8, 4), pady=4)

    title_lbl = tk.Label(header, text=title, bg="#1c1c21", fg="#e4e4e7", font=("Segoe UI", 8, "bold"))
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

# --- СЕКЦИЯ 1: ПОДКЛЮЧЕНИЕ И ПОТОК (2 строки, 3 колонки) ---
sec_conn = make_section("ПОДКЛЮЧЕНИЕ И ПОТОК", cols=3, expanded=False)

c_com = tk.Frame(sec_conn, bg="#202024", highlightbackground="#38383f", highlightthickness=1, padx=8, pady=5)
c_com.grid(row=0, column=0, sticky="nsew", padx=3, pady=3)
com_top = tk.Frame(c_com, bg="#202024")
com_top.pack(fill="x")
tk.Label(com_top, text="COM-порт:", bg="#202024", fg="#f4f4f5", font=("Segoe UI", 8)).pack(side="left")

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
            command=lambda val=p: (port_var.set(val), cfg.update({"port": val}), save_global_only(f"Порт: {val}"))
        )
    port_menu.add_separator()
    port_menu.add_command(label="Обновить список", command=refresh_ports)

refresh_ports()
tk.Label(c_com, text="Автопереподключение при смене", bg="#202024", fg="#71717a", font=("Segoe UI", 7)).pack(anchor="w", pady=(4, 0))

c_baud = tk.Frame(sec_conn, bg="#202024", highlightbackground="#38383f", highlightthickness=1, padx=8, pady=5)
c_baud.grid(row=0, column=1, sticky="nsew", padx=3, pady=3)
baud_top = tk.Frame(c_baud, bg="#202024")
baud_top.pack(fill="x")
tk.Label(baud_top, text="Скорость (бод):", bg="#202024", fg="#f4f4f5", font=("Segoe UI", 8)).pack(side="left")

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
        command=lambda val=b_rate: (baud_var.set(str(val)), cfg.update({"baud": val}), save_global_only(f"Скорость: {val} бод"))
    )
tk.Label(c_baud, text="Должна совпадать со скетчем", bg="#202024", fg="#71717a", font=("Segoe UI", 7)).pack(anchor="w", pady=(4, 0))

c_order = tk.Frame(sec_conn, bg="#202024", highlightbackground="#38383f", highlightthickness=1, padx=8, pady=5)
c_order.grid(row=0, column=2, sticky="nsew", padx=3, pady=3)
order_top = tk.Frame(c_order, bg="#202024")
order_top.pack(fill="x")
tk.Label(order_top, text="Порядок цветов:", bg="#202024", fg="#f4f4f5", font=("Segoe UI", 8)).pack(side="left")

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
        command=lambda val=ord_name: (order_var.set(val), cfg.update({"color_order": val}), save_global_only(f"Порядок каналов: {val}"))
    )
tk.Label(c_order, text="Порядок RGB (W всегда 4-й)", bg="#202024", fg="#71717a", font=("Segoe UI", 7)).pack(anchor="w", pady=(4, 0))

c_fps = tk.Frame(sec_conn, bg="#202024", highlightbackground="#38383f", highlightthickness=1, padx=8, pady=4)
c_fps.grid(row=1, column=0, sticky="nsew", padx=3, pady=3)
tk.Label(c_fps, text="Частота захвата (FPS):", bg="#202024", fg="#f4f4f5", font=("Segoe UI", 8)).pack(anchor="w")
s_fps = tk.Scale(c_fps, from_=30, to=120, resolution=5, orient="horizontal", bg="#202024", fg="#e4e4e7",
                 troughcolor="#121215", activebackground="#3b82f6", highlightthickness=0, bd=0,
                 command=lambda v: cfg.update({"fps": int(float(v))}))
s_fps.set(cfg["fps"])
s_fps.pack(fill="x")
s_fps.bind("<ButtonRelease-1>", lambda e: save_global_only(silent=True))

c_rgbw = tk.Frame(sec_conn, bg="#202024", highlightbackground="#38383f", highlightthickness=1, padx=8, pady=4)
c_rgbw.grid(row=1, column=1, columnspan=2, sticky="nsew", padx=3, pady=3)
rgbw_var = tk.BooleanVar(value=bool(cfg.get("rgbw_mode", True)))

def on_rgbw_toggle():
    val = rgbw_var.get()
    with state_lock:
        cfg["rgbw_mode"] = val
        cfg["rgbw_4byte"] = val
    save_global_only("RGBW 4-байта (6000K): ВКЛ" if val else "RGB 3-байта: ВКЛ")

rgbw_top = tk.Frame(c_rgbw, bg="#202024")
rgbw_top.pack(fill="x")
tk.Checkbutton(rgbw_top, text="Белый канал RGBW (6000K)", variable=rgbw_var,
               bg="#202024", fg="#f4f4f5", activebackground="#202024", activeforeground="white", selectcolor="#121215",
               font=("Segoe UI", 8, "bold"), command=on_rgbw_toggle).pack(side="left")

wgain_row = tk.Frame(c_rgbw, bg="#202024")
wgain_row.pack(fill="x")
tk.Label(wgain_row, text="Яркость белого (W):", bg="#202024", fg="#a1a1aa", font=("Segoe UI", 8)).pack(side="left")
s_wgain = tk.Scale(wgain_row, from_=0.4, to=1.4, resolution=0.05, orient="horizontal", bg="#202024", fg="#e4e4e7",
                   troughcolor="#121215", activebackground="#3b82f6", highlightthickness=0, bd=0,
                   command=lambda v: cfg.update({"white_gain": float(v)}))
s_wgain.set(float(cfg.get("white_gain", 1.0)))
s_wgain.pack(side="right", fill="x", expand=True, padx=(8, 0))
s_wgain.bind("<ButtonRelease-1>", lambda e: save_global_only(silent=True))

# --- СЕКЦИЯ 2: ГЕОМЕТРИЯ И ЛЕНТА ---
sec_geom = make_section("ГЕОМЕТРИЯ И ЛЕНТА", cols=4, expanded=False)

c_leds = tk.Frame(sec_geom, bg="#202024", highlightbackground="#38383f", highlightthickness=1, padx=6, pady=4)
c_leds.grid(row=0, column=0, sticky="nsew", padx=3, pady=3)
tk.Label(c_leds, text="Диоды (Верх / Низ / Бок):", bg="#202024", fg="#f4f4f5", font=("Segoe UI", 8)).pack(anchor="w")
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
        save_global_only(f"Лента: верх {nxt}, низ {nxb}, бок {ny} ({get_total_leds()} LED)")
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
tk.Label(c_dir, text="Направление ленты:", bg="#202024", fg="#f4f4f5", font=("Segoe UI", 8)).pack(anchor="w")
cw_var = tk.BooleanVar(value=bool(cfg["clockwise"]))

def on_dir_change():
    cfg["clockwise"] = cw_var.get()
    canvas.itemconfig(start_lbl, text="СТАРТ ↻" if cfg["clockwise"] else "СТАРТ ↺")
    draw_overlay()
    save_global_only("Направление: по часовой" if cfg["clockwise"] else "Направление: против часовой")

tk.Radiobutton(c_dir, text="Против часовой ↺", variable=cw_var, value=False,
               bg="#202024", fg="#e4e4e7", selectcolor="#121215", activebackground="#202024", activeforeground="white",
               font=("Segoe UI", 7), command=on_dir_change).pack(anchor="w")
tk.Radiobutton(c_dir, text="По часовой ↻", variable=cw_var, value=True,
               bg="#202024", fg="#e4e4e7", selectcolor="#121215", activebackground="#202024", activeforeground="white",
               font=("Segoe UI", 7), command=on_dir_change).pack(anchor="w")

def add_geom_slider(row, col, label, key, f_from, f_to, res):
    card = tk.Frame(sec_geom, bg="#202024", highlightbackground="#38383f", highlightthickness=1, padx=6, pady=4)
    card.grid(row=row, column=col, sticky="nsew", padx=3, pady=3)
    tk.Label(card, text=label, bg="#202024", fg="#f4f4f5", font=("Segoe UI", 8)).pack(anchor="w")
    s = tk.Scale(card, from_=f_from, to=f_to, resolution=res, orient="horizontal", bg="#202024", fg="#e4e4e7",
                 troughcolor="#121215", activebackground="#3b82f6", highlightthickness=0, bd=0,
                 command=lambda v: (cfg.update({key: float(v)}), draw_overlay()))
    s.set(cfg[key])
    s.pack(fill="x")
    s.bind("<ButtonRelease-1>", lambda e: save_global_only(silent=True))

add_geom_slider(0, 1, "Отступ углов (верх/низ):", "gap_x", 0.0, 5.0, 0.1)
add_geom_slider(0, 2, "Отступ углов (бока верх):", "gap_y_top", 0.0, 5.0, 0.1)
add_geom_slider(0, 3, "Отступ углов (бока низ):", "gap_y_bot", 0.0, 5.0, 0.1)
add_geom_slider(1, 1, "Глубина захвата (бока):", "depth_x", 0.02, 0.30, 0.01)
add_geom_slider(1, 2, "Глубина захвата (верх/низ):", "depth_y", 0.02, 0.30, 0.01)
add_geom_slider(1, 3, "Центр. разрыв (низ, LED):", "gap_bot_center", 0.0, 25.0, 0.5)

c_corner = tk.Frame(sec_geom, bg="#202024", highlightbackground="#38383f", highlightthickness=1, padx=6, pady=4)
c_corner.grid(row=2, column=0, columnspan=2, sticky="nsew", padx=3, pady=3)
tk.Label(c_corner, text="Стартовый угол (где находится 1-й диод):", bg="#202024", fg="#f4f4f5", font=("Segoe UI", 8)).pack(anchor="w")

corner_var = tk.StringVar(value=str(cfg.get("start_corner", "TR")))

def on_corner_change():
    val = corner_var.get()
    cfg["start_corner"] = val
    draw_overlay()
    save_global_only(f"Старт ленты: {CORNER_LABELS.get(val, val)}")

corner_grid = tk.Frame(c_corner, bg="#202024")
corner_grid.pack(fill="x", pady=(2, 0))
corner_grid.columnconfigure(0, weight=1)
corner_grid.columnconfigure(1, weight=1)

corner_items = [
    ("TL", "↖ Верх-Лево", 0, 0),
    ("TR", "↗ Верх-Право", 0, 1),
    ("BL", "↙ Низ-Лево", 1, 0),
    ("BR", "↘ Низ-Право", 1, 1),
]
for code, text, r_i, c_i in corner_items:
    tk.Radiobutton(corner_grid, text=text, variable=corner_var, value=code,
                   bg="#202024", fg="#e4e4e7", selectcolor="#121215", activebackground="#202024", activeforeground="white",
                   font=("Segoe UI", 7), command=on_corner_change).grid(row=r_i, column=c_i, sticky="w")

c_grid_btn = tk.Frame(sec_geom, bg="#202024", highlightbackground="#38383f", highlightthickness=1, padx=6, pady=4)
c_grid_btn.grid(row=2, column=2, columnspan=2, sticky="nsew", padx=3, pady=3)
btn_ov = tk.Button(c_grid_btn, text="Показать сетку поверх экрана", bg="#2563eb", fg="white", relief="flat",
                   font=("Segoe UI", 8, "bold"), cursor="hand2", command=lambda: toggle_overlay())
btn_ov.pack(fill="both", expand=True, ipady=2)

class ToolTip:
    def __init__(self, widget, text):
        self.widget = widget
        self.text = text
        self.tip = None
        widget.bind("<Enter>", self.show)
        widget.bind("<Leave>", self.hide)

    def show(self, _=None):
        if self.tip or not self.text:
            return
        x = self.widget.winfo_rootx() + 18
        y = self.widget.winfo_rooty() + 18
        self.tip = tw = tk.Toplevel(self.widget)
        tw.wm_overrideredirect(True)
        tw.wm_attributes("-topmost", True)
        tw.wm_geometry(f"+{x}+{y}")
        lbl = tk.Label(
            tw, text=self.text, justify="left", wraplength=260,
            bg="#09090b", fg="#e4e4e7", relief="solid", borderwidth=1,
            highlightbackground="#38bdf8", highlightthickness=1,
            font=("Segoe UI", 8), padx=8, pady=5
        )
        lbl.pack()

    def hide(self, _=None):
        if self.tip:
            self.tip.destroy()
            self.tip = None

def add_info_badge(parent, text):
    badge = tk.Label(parent, text="ⓘ", bg="#202024", fg="#38bdf8", font=("Segoe UI", 8, "bold"), cursor="question_arrow")
    badge.pack(side="right")
    ToolTip(badge, text)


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
tk.Label(hdr1, text="1. Выборка цвета из зоны:", bg="#202024", fg="#f4f4f5", font=("Segoe UI", 8, "bold")).pack(side="left")
add_info_badge(hdr1, "Средний цвет — смешивает все пиксели зоны (мягкий фон).\nДоминирующий — выделяет главный насыщенный цвет (яркие акценты без размытия в серый).")
dom_var = tk.BooleanVar(value=bool(cfg["dominant"]))
tk.Radiobutton(card_mode, text="Средний цвет (плавно)", variable=dom_var, value=False,
               bg="#202024", fg="#e4e4e7", selectcolor="#121215", activebackground="#202024", activeforeground="white",
               font=("Segoe UI", 8), command=lambda: cfg.update({"dominant": False})).pack(anchor="w", pady=(2, 0))
tk.Radiobutton(card_mode, text="Доминирующий (акцент)", variable=dom_var, value=True,
               bg="#202024", fg="#e4e4e7", selectcolor="#121215", activebackground="#202024", activeforeground="white",
               font=("Segoe UI", 8), command=lambda: cfg.update({"dominant": True})).pack(anchor="w")

make_arrow(col_pipe)

card_hdr = tk.Frame(col_pipe, bg="#202024", highlightbackground="#38383f", highlightthickness=1, padx=8, pady=3)
card_hdr.pack(fill="x")
hdr2 = tk.Frame(card_hdr, bg="#202024")
hdr2.pack(fill="x")
tk.Label(hdr2, text="2. Множитель яркости / HDR:", bg="#202024", fg="#f4f4f5", font=("Segoe UI", 8)).pack(side="left")
add_info_badge(hdr2, "Усиливает или ослабляет сигнал до тонемаппинга. Значения > 1.0 помогают вытянуть тёмные сцены, особенно в паре с ACES.")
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
tk.Label(hdr3, text="3. Тонемаппинг (ACES):", bg="#202024", fg="#f4f4f5", font=("Segoe UI", 8)).pack(side="left")
add_info_badge(hdr3, "Линейный — точная передача яркости 1:1.\nACES S-кривая — мягко сжимает яркие вспышки и белый фон, не давая ленте слепить.")
aces_var = tk.BooleanVar(value=bool(cfg["aces"]))
aces_row = tk.Frame(card_aces, bg="#202024")
aces_row.pack(fill="x", pady=(1, 0))
tk.Radiobutton(aces_row, text="Линейный", variable=aces_var, value=False,
               bg="#202024", fg="#e4e4e7", selectcolor="#121215", activebackground="#202024", activeforeground="white",
               font=("Segoe UI", 8), command=lambda: cfg.update({"aces": False})).pack(side="left", padx=(0, 10))
tk.Radiobutton(aces_row, text="ACES S-кривая", variable=aces_var, value=True,
               bg="#202024", fg="#e4e4e7", selectcolor="#121215", activebackground="#202024", activeforeground="white",
               font=("Segoe UI", 8), command=lambda: cfg.update({"aces": True})).pack(side="left")

make_arrow(col_pipe)

card_sat = tk.Frame(col_pipe, bg="#202024", highlightbackground="#38383f", highlightthickness=1, padx=8, pady=3)
card_sat.pack(fill="x")
hdr4 = tk.Frame(card_sat, bg="#202024")
hdr4.pack(fill="x")
tk.Label(hdr4, text="4. Насыщенность (Saturation):", bg="#202024", fg="#f4f4f5", font=("Segoe UI", 8)).pack(side="left")
add_info_badge(hdr4, "Усиливает сочность цветов и компенсирует лёгкую блёклость захвата в режиме Windows HDR (1.0 = без изменений).")
s_sat = tk.Scale(card_sat, from_=0.5, to=2.0, resolution=0.05, orient="horizontal", bg="#202024", fg="#e4e4e7",
                 troughcolor="#121215", activebackground="#3b82f6", highlightthickness=0, bd=0,
                 command=lambda v: cfg.update({"sat": float(v)}))
s_sat.set(cfg["sat"])
s_sat.pack(fill="x")

make_arrow(col_pipe)

card_gam = tk.Frame(col_pipe, bg="#202024", highlightbackground="#38383f", highlightthickness=1, padx=8, pady=3)
card_gam.pack(fill="x")
gam_grid = tk.Frame(card_gam, bg="#202024")
gam_grid.pack(fill="x")
gam_grid.columnconfigure(0, weight=1)
gam_grid.columnconfigure(1, weight=1)

f_g1 = tk.Frame(gam_grid, bg="#202024")
f_g1.grid(row=0, column=0, sticky="ew", padx=(0, 4))
hdr5_g = tk.Frame(f_g1, bg="#202024")
hdr5_g.pack(fill="x")
tk.Label(hdr5_g, text="5. Гамма:", bg="#202024", fg="#f4f4f5", font=("Segoe UI", 8)).pack(side="left")
add_info_badge(hdr5_g, "Нелинейная коррекция для светодиодов (обычно 2.2). Чем выше значение, тем глубже гасятся тёмно-серые тени.")
s_gamma = tk.Scale(f_g1, from_=1.0, to=3.5, resolution=0.1, orient="horizontal", bg="#202024", fg="#e4e4e7",
                   troughcolor="#121215", activebackground="#3b82f6", highlightthickness=0, bd=0,
                   command=lambda v: cfg.update({"gamma": float(v)}))
s_gamma.set(cfg["gamma"])
s_gamma.pack(fill="x")

f_g2 = tk.Frame(gam_grid, bg="#202024")
f_g2.grid(row=0, column=1, sticky="ew", padx=(4, 0))
hdr5_s = tk.Frame(f_g2, bg="#202024")
hdr5_s.pack(fill="x")
tk.Label(hdr5_s, text="Плавность:", bg="#202024", fg="#f4f4f5", font=("Segoe UI", 8)).pack(side="left")
add_info_badge(hdr5_s, "Инерция переходов между кадрами. 0.0 — мгновенная реакция, 0.35–0.50 — мягкое киношное затухание без мерцания.")
s_smooth = tk.Scale(f_g2, from_=0.0, to=0.85, resolution=0.05, orient="horizontal", bg="#202024", fg="#e4e4e7",
                    troughcolor="#121215", activebackground="#3b82f6", highlightthickness=0, bd=0,
                    command=lambda v: cfg.update({"smooth": float(v)}))
s_smooth.set(cfg["smooth"])
s_smooth.pack(fill="x")

tk.Frame(bottom_panel, bg="#2e2e36", width=1).grid(row=0, column=0, sticky="nse")

col_prof = tk.Frame(bottom_panel, bg="#18181c", padx=10, pady=8)
col_prof.grid(row=0, column=1, sticky="nsew")

prof_hdr = tk.Frame(col_prof, bg="#18181c")
prof_hdr.pack(fill="x", pady=(0, 4))
tk.Label(prof_hdr, text="ПРОФИЛИ", bg="#18181c", fg="#e4e4e7", font=("Segoe UI", 9, "bold")).pack(side="left")

def add_profile():
    name = simpledialog.askstring("Новый профиль", "Введите название профиля:", parent=root)
    if name:
        name = name.strip()
        if name and name not in profiles_cfg:
            profiles_cfg[name] = {k: cfg[k] for k in DEFAULT_PROFILES["Универсальный"]}
            refresh_profile_list(select_name=name)
            apply_profile(name, save=True)
            set_status(f"Создан профиль «{name}»", "#38bdf8")
    if tray_icon is not None:
        tray_icon.menu = build_tray_menu()


def del_profile():
    global active_profile_name
    if len(profiles_cfg) <= 1:
        set_status("Нельзя удалить последний профиль", "#facc15")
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

prof_listbox = tk.Listbox(col_prof, bg="#121215", fg="#f4f4f5", selectbackground="#2563eb", selectforeground="white",
                          highlightbackground="#38383f", highlightthickness=1, bd=0, activestyle="none",
                          font=("Segoe UI", 9), exportselection=False, height=11)
prof_listbox.pack(fill="both", expand=True, pady=(0, 8))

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
    s_gamma.set(cfg["gamma"])
    s_smooth.set(cfg["smooth"])
    crop_var.set(bool(cfg["crop"]))
    hide_var.set(bool(cfg["hide_capture"]))
    apply_capture_exclusion()

    if save:
        save_all_config(f"Активен профиль «{name}»")
    else:
        set_status(f"Профиль «{name}»", "#38bdf8")

def on_profile_select(e=None):
    sel = prof_listbox.curselection()
    if sel:
        name = prof_listbox.get(sel[0])
        if name != active_profile_name:
            apply_profile(name, save=True)

prof_listbox.bind("<<ListboxSelect>>", on_profile_select)

def refresh_profile_list(select_name=None):
    prof_listbox.delete(0, "end")
    target = select_name or active_profile_name
    for idx, pname in enumerate(profiles_cfg.keys()):
        prof_listbox.insert("end", pname)
        if pname == target:
            prof_listbox.selection_set(idx)
            prof_listbox.activate(idx)

btn_save_prof = tk.Button(col_prof, text="Сохранить профиль", bg="#2563eb", fg="white",
                          relief="flat", font=("Segoe UI", 8, "bold"),
                          command=lambda: save_all_config(f"Сохранено в «{active_profile_name}»"))
btn_save_prof.pack(fill="x", ipady=6)

tk.Frame(bottom_panel, bg="#2e2e36", width=1).grid(row=0, column=1, sticky="nse")

col_opts = tk.Frame(bottom_panel, bg="#18181c", padx=10, pady=8)
col_opts.grid(row=0, column=2, sticky="nsew")

tk.Label(col_opts, text="ПАРАМЕТРЫ ПРОФИЛЯ", bg="#18181c", fg="#e4e4e7", font=("Segoe UI", 9, "bold")).pack(anchor="w", pady=(0, 8))

crop_var = tk.BooleanVar(value=bool(cfg["crop"]))
hide_var = tk.BooleanVar(value=bool(cfg["hide_capture"]))

tk.Checkbutton(col_opts, text="Автообрезка полос\n(формат 21:9)", variable=crop_var, justify="left",
               bg="#18181c", fg="#f4f4f5", activebackground="#18181c", activeforeground="white", selectcolor="#27272a",
               font=("Segoe UI", 8), command=lambda: cfg.update({"crop": crop_var.get()})).pack(anchor="w", pady=(0, 10))

def on_toggle_hide():
    cfg["hide_capture"] = hide_var.get()
    apply_capture_exclusion()

tk.Checkbutton(col_opts, text="Скрывать окно\nот захвата экрана", variable=hide_var, justify="left",
               bg="#18181c", fg="#f4f4f5", activebackground="#18181c", activeforeground="white", selectcolor="#27272a",
               font=("Segoe UI", 8), command=on_toggle_hide).pack(anchor="w", pady=(0, 12))

tk.Frame(col_opts, bg="#2e2e36", height=1).pack(fill="x", pady=(4, 8))
tk.Label(col_opts, text="СИСТЕМА", bg="#18181c", fg="#a1a1aa", font=("Segoe UI", 8, "bold")).pack(anchor="w", pady=(0, 6))

autostart_var = tk.BooleanVar(value=is_autostart_enabled())
tk.Checkbutton(
    col_opts, text="Автозапуск с Windows\n(свёрнутым в трей)", variable=autostart_var, justify="left",
    bg="#18181c", fg="#f4f4f5", activebackground="#18181c", activeforeground="white", selectcolor="#27272a",
    font=("Segoe UI", 8), command=lambda: set_autostart(autostart_var.get())
).pack(anchor="w", pady=(0, 10))

refresh_profile_list(active_profile_name)

def update_combined_hover():
    global hovered_idx
    new_idx = mini_hover_idx if mini_hover_idx is not None else screen_hover_idx
    if hovered_idx != new_idx:
        hovered_idx = new_idx
        total = get_total_leds()
        if new_idx is not None:
            set_status(f"Зона LED #{new_idx + 1} / {total}", "#facc15")
        else:
            with status_lock:
                prev_txt = last_worker_status["text"]
                prev_fg = last_worker_status["fg"]
            set_status(prev_txt, prev_fg)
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
        btn_ov.config(text="Показать сетку поверх экрана", bg="#2563eb")
    else:
        overlay_win = tk.Toplevel(root)
        overlay_win.attributes("-fullscreen", True, "-topmost", True, "-transparentcolor", "black")
        overlay_win.configure(bg="black")
        ov_c = tk.Canvas(overlay_win, name="ov_canvas", bg="black", highlightthickness=0)
        ov_c.pack(fill="both", expand=True)
        set_click_through(overlay_win, True)
        set_capture_exclusion(overlay_win, bool(cfg["hide_capture"]))
        btn_ov.config(text="Скрыть сетку поверх экрана", bg="#dc2626")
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

def update_preview():
    global last_crop_drawn, last_dirty_state, last_zones_ref
    poll_screen_hover()

    if crop_bounds != last_crop_drawn:
        last_crop_drawn = crop_bounds
        draw_overlay()

    # Пропускаем перерисовку главного окна, если оно свёрнуто в панель задач
    is_minimized = (root.state() == "iconic") or (not root.winfo_viewable())
    if not is_minimized:
        with status_lock:
            s_text = status_state["text"]
            s_fg = status_state["fg"]
        if status.cget("text") != s_text or status.cget("fg") != s_fg:
            status.config(text=s_text, fg=s_fg)

        dirty = is_profile_dirty()
        if dirty != last_dirty_state:
            last_dirty_state = dirty
            if dirty:
                btn_save_prof.config(text="Сохранить профиль *", bg="#d97706", fg="white")
            else:
                btn_save_prof.config(text="Сохранить профиль", bg="#2563eb", fg="white")

        cy0, cy1 = crop_bounds
        corner = str(cfg.get("start_corner", "TR"))
        start_x = 46 if corner in ("TL", "BL") else CW - 46
        start_y = (cy0 * CH + 24) if corner in ("TL", "TR") else (cy1 * CH - 24)
        canvas.coords(start_lbl, start_x, start_y)
        canvas.itemconfig(start_lbl, text="СТАРТ ↻" if cfg["clockwise"] else "СТАРТ ↺")

        zones = get_zones(use_crop=True)
        if len(rects) != len(zones):
            rebuild_preview_rects()

        # Обновляем координаты прямоугольников только при смене геометрии или crop_bounds
        coords_changed = (zones is not last_zones_ref)
        if coords_changed:
            last_zones_ref = zones

        rgb_snap = latest_rgb
        for idx, (x1, y1, x2, y2) in enumerate(zones):
            if coords_changed:
                canvas.coords(rects[idx], x1*CW, y1*CH, x2*CW, y2*CH)
            if idx < len(rgb_snap):
                r, g, b = rgb_snap[idx]
                fill_hex = f"#{r:02x}{g:02x}{b:02x}"
            else:
                fill_hex = "#000000"

            if idx == hovered_idx:
                canvas.itemconfig(rects[idx], fill="#facc15", outline="#ffffff")
            elif idx == 0:
                canvas.itemconfig(rects[idx], fill=fill_hex, outline="#ffffff")
            elif idx == 1:
                canvas.itemconfig(rects[idx], fill=fill_hex, outline="#38bdf8")
            else:
                canvas.itemconfig(rects[idx], fill=fill_hex, outline="#27272a")

    if running:
        root.after(65, update_preview)

worker_thread = None

def on_close():
    global running
    running = False
    stop_event.set()
    if os.name == "nt":
        if hotkey_tid is not None:
            ctypes.windll.user32.PostThreadMessageW(hotkey_tid, 0x0012, 0, 0)  # WM_QUIT
        if "_wakeup_event" in globals() and _wakeup_event:
            ctypes.windll.kernel32.SetEvent(_wakeup_event)

    save_global_only(silent=True)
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
        pystray.MenuItem("Открыть AmbiHDR", show_window, default=True),
        pystray.Menu.SEPARATOR,
        pystray.MenuItem("Профили", pystray.Menu(*prof_items)),
        pystray.Menu.SEPARATOR,
        pystray.MenuItem("Выход (погасить ленту)", quit_app)
    )


hotkey_tid = None

def setup_hotkeys():
    if os.name != "nt":
        return

    def hotkey_loop():
        global hotkey_tid
        user32 = ctypes.windll.user32
        hotkey_tid = ctypes.windll.kernel32.GetCurrentThreadId()
        MOD_ALT = 0x0001
        MOD_CONTROL = 0x0002
        MOD_NOREPEAT = 0x4000
        WM_HOTKEY = 0x0312

        # Регистрируем Ctrl + Alt + 1..9 (коды клавиш 0x31..0x39)
        for i in range(9):
            user32.RegisterHotKey(None, i + 1, MOD_ALT | MOD_CONTROL | MOD_NOREPEAT, 0x31 + i)

        msg = ctypes.wintypes.MSG()
        while running and user32.GetMessageW(ctypes.byref(msg), None, 0, 0) > 0:
            if msg.message == WM_HOTKEY:
                idx = msg.wParam - 1
                names = list(profiles_cfg.keys())
                if 0 <= idx < len(names):
                    target = names[idx]
                    root.after(0, lambda t=target: (
                        apply_profile(t, save=True),
                        refresh_profile_list(select_name=t)
                    ))

        for i in range(9):
            user32.UnregisterHotKey(None, i + 1)

    threading.Thread(target=hotkey_loop, daemon=True).start()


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