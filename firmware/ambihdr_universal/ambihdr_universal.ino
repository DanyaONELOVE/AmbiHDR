#include <Adafruit_NeoPixel.h>

// --- LED Strip Configuration (adjust to match your setup) ---
#define PIN_DATA    2       // Data pin (for ESP32 typically GPIO 2, 4, 5, 16, 17, 18; For Arduino typically D6)
#define NUM_LEDS    188     // Total number of LEDs
#define BRIGHTNESS  255     // Maximum brightness (0-255)

// --- Serial Configuration (must match AmbiHDR settings) ---
const unsigned long SERIAL_SPEED = 500000;
const uint16_t SERIAL_TIMEOUT_SEC = 30; // Turn off LEDs after 30s without signal

// Initialized as RGBW by default so the maximum buffer is allocated once at startup
Adafruit_NeoPixel strip(NUM_LEDS, PIN_DATA, NEO_RGBW + NEO_KHZ800);

bool currentIsRGBW = true;
unsigned long lastByteTime = 0;

void applyStripMode(bool useRGBW) {
  if (useRGBW == currentIsRGBW) return;
  currentIsRGBW = useRGBW;
  strip.updateType((useRGBW ? NEO_RGBW : NEO_RGB) + NEO_KHZ800);
  strip.clear();
  strip.show();
}

void setup() {
  strip.begin();
  strip.setBrightness(BRIGHTNESS);
  strip.clear();
  strip.show();

  Serial.begin(SERIAL_SPEED);
  Serial.setTimeout(50); // Timeout for Serial.readBytes()
  Serial.print("Ada\n");
  lastByteTime = millis();
}

void loop() {
  // 1. Wait for "Ada" (3 bytes/LED RGB) or "AdW" (4 bytes/LED RGBW) header
  uint8_t matched = 0;
  bool packetIsRGBW = false;

  while (matched < 3) {
    while (!Serial.available()) {
      if (SERIAL_TIMEOUT_SEC > 0 && (millis() - lastByteTime) > (SERIAL_TIMEOUT_SEC * 1000UL)) {
        strip.clear();
        strip.show();
        lastByteTime = millis();
      }
      yield(); // Prevent ESP32 Task Watchdog reset while idling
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
        packetIsRGBW = false;
        matched = 3;
      } else if (b == 'W') {
        packetIsRGBW = true;
        matched = 3;
      } else {
        matched = (b == 'A') ? 1 : 0;
      }
    }
  }

  // 2. Read LED count (2 bytes) and checksum (1 byte)
  uint8_t hdr[3];
  if (Serial.readBytes(hdr, 3) != 3) return;
  lastByteTime = millis();

  uint8_t hi = hdr[0];
  uint8_t lo = hdr[1];
  uint8_t chk = hdr[2];
  if (chk != (hi ^ lo ^ 0x55)) return;

  uint16_t count = ((uint16_t)hi << 8) + lo + 1;

  // Switch strip mode on the fly (RGB <-> RGBW) if toggled in AmbiHDR
  applyStripMode(packetIsRGBW);

  // 3. Read pixel data directly into the strip's internal buffer
  uint8_t bytesPerLed = packetIsRGBW ? 4 : 3;
  uint16_t ledsToRead = min(count, (uint16_t)NUM_LEDS);
  size_t bytesToRead = (size_t)ledsToRead * bytesPerLed;

  uint8_t* pixels = strip.getPixels();
  if (Serial.readBytes(pixels, bytesToRead) != bytesToRead) return;
  lastByteTime = millis();

  // Drain any excess bytes if PC sent more LEDs than NUM_LEDS to keep framing aligned
  if (count > NUM_LEDS) {
    size_t extraBytes = (size_t)(count - NUM_LEDS) * bytesPerLed;
    uint8_t dump[64];
    while (extraBytes > 0) {
      size_t chunk = min(extraBytes, sizeof(dump));
      if (Serial.readBytes(dump, chunk) != chunk) return;
      extraBytes -= chunk;
    }
  }

  // Turn off remaining LEDs if PC sent fewer LEDs than NUM_LEDS
  for (uint16_t i = ledsToRead; i < NUM_LEDS; i++) {
    strip.setPixelColor(i, 0);
  }

  strip.show();

  // 4. Flush stale frames from UART buffer (if PC sends faster than strip refresh rate)
  while (Serial.available() > 0) {
    Serial.read();
  }
}