# AmbiHDR — PC Ambilight with Native Windows HDR, RGB & RGBW Support

A lightweight, native Rust Windows ambient lighting utility for addressable LED strips (**WS2812B**, **WS2815**, **SK6812 RGB / RGBW**). Built specifically for **Windows 10/11 HDR** without washed-out colors, blown-out highlights, or gaming FPS drops.

> 🇷🇺 **[Русская версия документации (README.ru.md)](README.ru.md)**

![AmbiHDR Preview](screenshot.png)

## ✨ Key Features
* **Native Windows HDR Capture (DXGI):** Direct Win32 Desktop Duplication API (`DXGI_FORMAT_R16G16B16A16_FLOAT` & `R10G10B10A2_UNORM` + `B8G8R8A8_UNORM`) — accurately captures HDR games and desktop content in true linear light without washed-out gray tones.
* **True Linear Color Pipeline:** Processes colors in linear light (`sRGB / PQ / scRGB -> Linear`) with black-level floor cutoff, optional **ACES S-curve** tonemapping for cinematic highlight roll-off, and a smart 12-sector dominant hue analyzer.
* **Full RGB & RGBW Support (`Ada` / `AdW`):**
  * **4-channel RGBW (`AdW`):** Extracts pure white light in linear space with dedicated white-channel gain (`W`) and gamma control.
  * **3-channel RGB (`Ada`):** Built-in per-channel `R / G / B` white-balance calibration sliders and configurable channel order (`RGB`, `GRB`, `BRG`, etc.).
  * The included Arduino/ESP32 firmware switches between RGB and RGBW modes automatically on the fly—no reflashing needed.
* **Auto Black-Bar Detection (`21:9`):** Automatically detects ultrawide letterbox bars in movies and shifts capture zones into the active picture.
* **Click-Through Overlay Grid:** Transparent, screen-capture-excluded overlay (`WDA_EXCLUDEFROMCAPTURE`) for precise calibration of corners, gaps, and bottom center stand cutouts.
* **Daemon + Thin UI Architecture:** Runs as a lightweight background tray daemon with minimal RAM and CPU footprint; the `egui` settings window launches on demand over local IPC without interrupting serial output or resetting color smoothing.
* **QoL & Controls:** Drag-and-drop profile sorting, global hotkeys (`Ctrl + Alt + 1..9`, `Ctrl + Alt + 0`), Windows autostart toggle, and instant **English / Russian** UI switching.

## 🚀 Quick Start
1. Download `AmbiHDR.exe` from **[Releases](../../releases)** and place it in a user folder (e.g., `C:\Tools\AmbiHDR` — avoid `Program Files` so `config.json` can be saved next to the app).
2. Launch `AmbiHDR.exe`.
3. Expand **Connection & Stream**, select your `COM` port, baud rate (default `500000`), color order, and toggle **RGBW White Channel** depending on your strip.
4. Expand **Geometry & LED Strip** to set your LED counts (Top / Bottom / Side), starting corner, and strip direction.

## ⌨️ Hotkeys & Controls
* **`Ctrl + Alt + 1..9`** — instantly switch profiles 1–9 (works over borderless and fullscreen games; reorder profiles via the `⋮⋮` drag handle).
* **`Ctrl + Alt + 0`** — show or hide the settings window on top of fullscreen/borderless games.
* **Close button (`×`)** — closes the UI process while keeping the background lighting daemon active in the system tray.
* **Right-click tray icon** — quick profile switcher or exit (smoothly fades out LEDs to black before closing).

## 🔌 Microcontroller Firmware (Arduino / ESP32)
The firmware sketches are included separately in this repository (they are **not** bundled inside the compiled `.exe`). Choose the sketch that matches your board:

| Sketch | Supported Boards | Required Library | Notes |
| :--- | :--- | :--- | :--- |
| **[`ambihdr_universal.ino`](firmware/ambihdr_universal/ambihdr_universal.ino)** | Arduino (Nano, Uno, Pro Micro), ESP8266, ESP32, RP2040 | **Adafruit NeoPixel** | Universal plug-and-play sketch; switches between **3-channel RGB (`Ada`)** and **4-channel RGBW (`AdW`)** on the fly without reflashing. |
| **[`ambihdr_esp32_rmt.ino`](firmware/ambihdr_esp32_rmt/ambihdr_esp32_rmt.ino)** | **ESP32 only** | **NeoPixelBus** | Recommended for ESP32 and high-density strips (150+ LEDs) at `500000` baud; uses hardware RMT (no UART stalls), disables the board's Wi-Fi/BT radios, and adds smooth fade-out on idle. |

1. Install the required library (**Adafruit NeoPixel** or **NeoPixelBus**) via Arduino IDE Library Manager (`Sketch -> Include Library -> Manage Libraries...`).
2. Open the chosen `.ino` sketch and set your LED count and data pin (`NUM_LEDS` / `PIN_DATA` in the universal sketch, or `PixelCount` / `PixelPin` in the ESP32 RMT sketch). On 8-bit Arduino Nano/Uno, keep the LED count under ~200 due to 2 KB SRAM limits; ESP32 supports 1000+ LEDs.
3. *(ESP32 RMT sketch only)* Set `USE_RGBW_STRIP` to `true` for 4-channel RGBW strips (e.g., SK6812 RGBW) or `false` for standard 3-channel RGB strips (e.g., WS2812B, WS2815).
4. Flash the sketch to your board.

## 🛠️ Building from Source
Requires Windows 10/11 and the [Rust toolchain](https://rustup.rs/) (MSVC target):

    cargo build --release

The compiled standalone binary will be placed at `target\release\AmbiHDR.exe`.