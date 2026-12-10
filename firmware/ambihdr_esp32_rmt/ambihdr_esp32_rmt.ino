#include <NeoPixelBus.h>
#include <WiFi.h>
#include "esp_bt.h"

// --- LED Strip Configuration (adjust to match your setup) ---
#define USE_RGBW_STRIP true   // true = 4-channel RGBW strip (SK6812 RGBW), false = standard 3-channel RGB strip (WS2812B, WS2815)

const uint16_t PixelCount = 188;	// Use your number of LEDs
const uint8_t PixelPin = 2;   // Recommended ESP32 GPIO pins: 2, 4, 5, 16, 17, 18

#if USE_RGBW_STRIP
  // Tip: You can change RGB channel order directly in AmbiHDR settings without reflashing.
  // Only change NeoRgbwFeature (e.g., to NeoGrbwFeature) if your strip has a non-standard White channel position.
  NeoPixelBus<NeoRgbwFeature, NeoEsp32Rmt0800KbpsMethod> strip(PixelCount, PixelPin);
  typedef RgbwColor StripColor;
#else
  // Tip: You can change RGB/GRB/BGR color order directly in AmbiHDR settings without reflashing.
  NeoPixelBus<NeoGrbFeature, NeoEsp32Rmt0800KbpsMethod> strip(PixelCount, PixelPin);
  typedef RgbColor StripColor;
#endif

// --- Serial Configuration (must match AmbiHDR settings) ---
const unsigned long SerialSpeed = 500000;
const unsigned long SerialTimeoutMs = 30000;  // Idle time before fading out the strip (30 seconds)

uint8_t frameBuffer[PixelCount * 4];          // Buffer for 1 full frame (up to 4 bytes per LED)
unsigned long lastByteTime = 0;
bool isStripOff = true;

// Smoothly fade out the LEDs (aborts immediately when new Serial data arrives)
void fadeOutStrip() {
  for (int step = 0; step < 60; step++) {
    if (Serial.available()) return; // Abort fade-out immediately if PC wakes up

    bool anyLit = false;
    for (uint16_t i = 0; i < PixelCount; i++) {
      StripColor c = strip.GetPixelColor(i);
#if USE_RGBW_STRIP
      if (c.R > 0 || c.G > 0 || c.B > 0 || c.W > 0) {
        anyLit = true;
        // Reduce each channel by ~10% per step
        c.R = (c.R * 230) >> 8;
        c.G = (c.G * 230) >> 8;
        c.B = (c.B * 230) >> 8;
        c.W = (c.W * 230) >> 8;
        strip.SetPixelColor(i, c);
      }
#else
      if (c.R > 0 || c.G > 0 || c.B > 0) {
        anyLit = true;
        // Reduce each channel by ~10% per step
        c.R = (c.R * 230) >> 8;
        c.G = (c.G * 230) >> 8;
        c.B = (c.B * 230) >> 8;
        strip.SetPixelColor(i, c);
      }
#endif
    }

    if (!anyLit) break; // All LEDs are already off

    while (!strip.CanShow()) yield();
    strip.Show();
    delay(20); // ~1.2 seconds total fade-out duration
  }

  // Ensure all LEDs are set to exact zero
  strip.ClearTo(StripColor(0));
  while (!strip.CanShow()) yield();
  strip.Show();
  isStripOff = true;
}

void setup() {
  // Disable Wi-Fi and Bluetooth radios to save power and prevent background interrupt jitter
  WiFi.mode(WIFI_OFF);
  btStop();

  // Increase UART RX buffer to 2048 bytes (must be called before Serial.begin)
  Serial.setRxBufferSize(2048);
  Serial.setTimeout(50);
  Serial.begin(SerialSpeed);

  strip.Begin();
  strip.ClearTo(StripColor(0));
  strip.Show();

  Serial.print("Ada\n");
  lastByteTime = millis();
}

void loop() {
  // 1. Wait for "Ada" (3 bytes/LED RGB) or "AdW" (4 bytes/LED RGBW) header
  uint8_t matched = 0;
  bool is4ByteRGBW = false;

  while (matched < 3) {
    if (!Serial.available()) {
      if (!isStripOff && SerialTimeoutMs > 0 && (millis() - lastByteTime > SerialTimeoutMs)) {
        fadeOutStrip();
      }
      yield(); // Prevent ESP32 Task Watchdog reset while idling
      continue;
    }

    lastByteTime = millis();
    uint8_t b = (uint8_t)Serial.read();

    if (matched == 0) {
      if (b == 'A') matched = 1;
    } else if (matched == 1) {
      if (b == 'd') matched = 2;
      else matched = (b == 'A') ? 1 : 0;
    } else if (matched == 2) {
      if (b == 'a') {
        is4ByteRGBW = false;
        matched = 3;
      } else if (b == 'W') {
        is4ByteRGBW = true;
        matched = 3;
      } else {
        matched = (b == 'A') ? 1 : 0;
      }
    }
  }

  // 2. Read LED count (2 bytes) and checksum (1 byte)
  uint8_t header[3];
  if (Serial.readBytes(header, 3) != 3) return;
  if (header[2] != (header[0] ^ header[1] ^ 0x55)) return;

  uint16_t count = ((uint16_t)header[0] << 8) + header[1] + 1;
  uint8_t bytesPerLed = is4ByteRGBW ? 4 : 3;
  uint16_t ledsToProcess = min(count, PixelCount);
  size_t bytesToRead = (size_t)ledsToProcess * bytesPerLed;

  // 3. Batch-read all active pixel bytes in a single call
  if (Serial.readBytes(frameBuffer, bytesToRead) != bytesToRead) return;
  lastByteTime = millis();

  // Drain any excess bytes if PC sent more LEDs than PixelCount to keep framing aligned
  if (count > PixelCount) {
    size_t extraBytes = (size_t)(count - PixelCount) * bytesPerLed;
    while (extraBytes > 0) {
      size_t chunk = min(extraBytes, sizeof(frameBuffer));
      if (Serial.readBytes(frameBuffer, chunk) != chunk) return;
      extraBytes -= chunk;
    }
  }

  // 4. Populate LED strip color buffer
#if USE_RGBW_STRIP
  if (is4ByteRGBW) {
    for (uint16_t i = 0; i < ledsToProcess; i++) {
      size_t idx = i * 4;
      strip.SetPixelColor(i, RgbwColor(
        frameBuffer[idx],
        frameBuffer[idx + 1],
        frameBuffer[idx + 2],
        frameBuffer[idx + 3]
      ));
    }
  } else {
    // Fallback: extract dedicated white channel if PC sends 3-byte RGB stream
    for (uint16_t i = 0; i < ledsToProcess; i++) {
      size_t idx = i * 3;
      uint8_t r = frameBuffer[idx];
      uint8_t g = frameBuffer[idx + 1];
      uint8_t b = frameBuffer[idx + 2];
      uint8_t w = min(r, min(g, b));
      strip.SetPixelColor(i, RgbwColor(r - w, g - w, b - w, w));
    }
  }
#else
  for (uint16_t i = 0; i < ledsToProcess; i++) {
    size_t idx = i * bytesPerLed;
    strip.SetPixelColor(i, RgbColor(
      frameBuffer[idx],
      frameBuffer[idx + 1],
      frameBuffer[idx + 2]
    ));
  }
#endif

  // Turn off remaining LEDs if PC sent fewer LEDs than PixelCount
  for (uint16_t i = ledsToProcess; i < PixelCount; i++) {
    strip.SetPixelColor(i, StripColor(0));
  }

  // 5. Non-blocking hardware RMT transmission (does not stall UART)
  while (!strip.CanShow()) {
    yield();
  }
  strip.Show();
  isStripOff = false;
}