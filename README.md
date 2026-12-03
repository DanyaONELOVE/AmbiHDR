# AmbiHDR — PC Ambilight with Native Windows HDR, RGB & RGBW Support

A lightweight Windows ambient lighting utility for addressable LED strips (**WS2812B**, **WS2815**, **SK6812 RGB / RGBW**). Built specifically for **Windows 10/11 HDR** without washed-out colors, blown-out highlights, or gaming FPS drops.

> 🇷🇺 **[Русская версия документации (README.ru.md)](README.ru.md)**

![AmbiHDR Preview](screenshot.png)

## ✨ Key Features
* **Native Windows HDR Capture (DXGI):** Powered by `dxcam` (Desktop Duplication API) — accurately captures HDR games and desktop content without washed-out gray tones.
* **True Linear Color Pipeline:** Processes colors in linear light (`sRGB -> Linear`) using 12-bit lookup tables, optional **ACES S-curve** tonemapping for cinematic highlight roll-off, and a smart 12-sector dominant hue analyzer.
* **Full RGB & RGBW Support (`Ada` / `AdW`):**
  * **4-channel RGBW (`AdW`):** Extracts pure white light in linear space with dedicated white-channel gain (`W`) and gamma control.
  * **3-channel RGB (`Ada`):** Built-in per-channel `R / G / B` white-balance calibration sliders and configurable channel order (`RGB`, `GRB`, `BRG`, etc.).
  * The included Arduino/ESP32 firmware switches between RGB and RGBW modes automatically on the fly—no reflashing needed.
* **Auto Black-Bar Detection (`21:9`):** Automatically detects ultrawide letterbox bars in movies and shifts capture zones into the active picture.
* **Click-Through Overlay Grid:** Transparent, screen-capture-excluded overlay for precise calibration of corners, gaps, and bottom center stand cutouts.
* **Low Overhead & QoL:** ~1–2% CPU usage with vectorized NumPy math, system tray mode, drag-and-drop profile sorting, global hotkeys (`Ctrl + Alt + 1..9`), and instant **English / Russian** UI switching.

## 🚀 Quick Start
1. Download either the portable archive (`AmbiHDR-win64-standalone.zip`) or the single executable (`AmbiHDR-win64-onefile.exe`) from **[Releases](../../releases)** and place it in a user folder (e.g., `C:\Tools\AmbiHDR` — avoid `Program Files` so `config.json` can be saved next to the app).
2. Launch `AmbiHDR.exe`.
3. Expand **Connection & Stream**, select your `COM` port, baud rate (default `500000`), color order, and toggle **RGBW White Channel** depending on your strip.
4. Expand **Geometry & LED Strip** to set your LED counts (Top / Bottom / Side), starting corner, and strip direction.

## ⌨️ Hotkeys & Controls
* **`Ctrl + Alt + 1..9`** — instantly switch profiles 1–9 (works over borderless and fullscreen games; reorder profiles via the `⋮⋮` drag handle).
* **Close button (`×`)** — minimizes to the system tray while keeping ambient lighting active.
* **Right-click tray icon** — quick profile switcher or exit (smoothly fades out LEDs before closing).

## 🛠️ Running from Source
```bash
pip install -r requirements.txt
python ambi.py

## 🔌 Microcontroller Firmware (Arduino / ESP32)
The included sketch works out of the box with both 3-channel RGB and 4-channel RGBW strips:

1. Install the Adafruit NeoPixel library via Arduino IDE Library Manager (Sketch -> Include Library -> Manage Libraries...).
2. Open firmware.ino and set your NUM_LEDS and PIN_DATA (on 8-bit Arduino Nano/Uno, keep NUM_LEDS under ~300 due to 2 KB SRAM limits; ESP32 supports 1000+ LEDs).
3. Flash the sketch to your board — it works out of the box with both **3-channel RGB** and **4-channel RGBW** strips.
