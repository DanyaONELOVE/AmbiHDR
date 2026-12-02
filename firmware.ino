#include <Adafruit_NeoPixel.h>

// --- Настройки ленты ---
#define PIN_DATA    2       // Пин данных
#define NUM_LEDS    188     // Количество светодиодов
#define BRIGHTNESS  255     // Максимальная яркость (0-255)

Adafruit_NeoPixel strip(NUM_LEDS, PIN_DATA, NEO_RGBW + NEO_KHZ800);

// --- Настройки Serial (Adalight / Adalight-RGBW) ---
const unsigned long SerialSpeed = 500000;
const uint16_t SerialTimeout = 30; // Выключение ленты через 30 сек без сигнала

unsigned long lastByteTime;

// Безопасное чтение 1 байта с защитой от зависания (таймаут 50 мс)
int readByteSafe() {
  unsigned long start = millis();
  while (!Serial.available()) {
    if (millis() - start > 50) return -1;
  }
  lastByteTime = millis();
  return Serial.read();
}

void setup() {
  strip.begin();
  strip.setBrightness(BRIGHTNESS);
  strip.show();

  Serial.begin(SerialSpeed);
  Serial.print("Ada\n");
  lastByteTime = millis();
}

void loop() {
  // 1. Поиск заголовка "Ada" (3 байта/LED) или "AdW" (4 байта/LED RGBW)
  uint8_t matched = 0;
  bool is4ByteRGBW = false;

  while (matched < 3) {
    while (!Serial.available()) {
      if (SerialTimeout > 0 && (millis() - lastByteTime) > (SerialTimeout * 1000UL)) {
        strip.clear();
        strip.show();
        lastByteTime = millis();
      }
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

  // 2. Чтение длины и контрольной суммы
  int hi = readByteSafe();
  int lo = readByteSafe();
  int chk = readByteSafe();
  if (hi < 0 || lo < 0 || chk < 0) return;
  if (chk != (hi ^ lo ^ 0x55)) return;

  uint16_t count = ((uint16_t)hi << 8) + lo + 1;

  // 3. Чтение пикселей
  if (is4ByteRGBW) {
    // Прямой 4-байтовый поток [R, G, B, W] с линейным расчётом 6000K на ПК
    for (uint16_t led = 0; led < count; led++) {
      int r = readByteSafe();
      int g = readByteSafe();
      int b = readByteSafe();
      int w = readByteSafe();
      if (r < 0 || g < 0 || b < 0 || w < 0) return;

      if (led < NUM_LEDS) {
        strip.setPixelColor(led, (uint8_t)r, (uint8_t)g, (uint8_t)b, (uint8_t)w);
      }
    }
  } else {
    // Совместимый 3-байтовый поток [R, G, B] (Prismatik / стандартный Adalight)
    for (uint16_t led = 0; led < count; led++) {
      int r = readByteSafe();
      int g = readByteSafe();
      int b = readByteSafe();
      if (r < 0 || g < 0 || b < 0) return;

      if (led < NUM_LEDS) {
        uint8_t w = min((uint8_t)r, min((uint8_t)g, (uint8_t)b));
        strip.setPixelColor(led, r - w, g - w, b - w, w);
      }
    }
  }

  strip.show();

  // 4. Сброс остатка буфера
  while (Serial.available() > 0) {
    Serial.read();
  }
}
