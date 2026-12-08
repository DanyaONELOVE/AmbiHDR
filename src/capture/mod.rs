//! AmbiHDR — захват экрана через DXGI + D3D11.

pub mod detect_letterbox;
pub mod dxgi;

use std::time::Instant;

/// Конфигурация для захвата экрана.
#[derive(Debug, Clone, Copy)]
pub struct CaptureConfig {
    /// Индекс адаптера GPU (0 = основной).
    pub adapter_index: u32,
    /// Целевой FPS.
    pub fps: u32,
}

impl Default for CaptureConfig {
    fn default() -> Self {
        Self {
            adapter_index: 0,
            fps: 55,
        }
    }
}

/// Результат захвата одного кадра (без `Clone`, чтобы исключить случайное копирование буфера пикселей).
#[derive(Debug)]
pub struct FrameInfo {
    /// Данные пикселей (BGRA8 или RGBA16F).
    pub data: Vec<u8>,
    /// Ширина в пикселях.
    pub width: u32,
    /// Высота в пикселях.
    pub height: u32,
    /// Шаг строки в байтах (stride / pitch).
    pub stride: u32,
    /// Метка времени захвата (для FPS-трекинга).
    pub timestamp: Instant,
}

impl FrameInfo {
    #[inline]
    pub fn empty() -> Self {
        Self {
            data: Vec::new(),
            width: 0,
            height: 0,
            stride: 0,
            timestamp: Instant::now(),
        }
    }
}

/// Статус формата захвата.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureFormat {
    /// HDR scRGB — 16-bit float linear (R16G16B16A16_FLOAT).
    HdrFloat,
    /// SDR sRGB — 8-bit UNORM (B8G8R8A8_UNORM).
    SdrU8,
}

/// Основной интерфейс захвата.
pub trait CaptureBackend {
    /// Захватить кадр в уже выделенный буфер `out` (zero-allocation на горячем пути).
    fn grab_into(&mut self, out: &mut FrameInfo) -> Result<bool, CaptureError> {
        match self.grab()? {
            Some(frame) => {
                *out = frame;
                Ok(true)
            }
            None => Ok(false),
        }
    }

    /// Попробовать захватить кадр. Возвращает `Ok(Some(frame))` при успехе,
    /// `Ok(None)` при тайм-ауте, `Err(...)` при ошибке доступа.
    fn grab(&mut self) -> Result<Option<FrameInfo>, CaptureError>;

    /// Перезапустить захват (после access lost или изменения формата).
    fn restart(&mut self);

    /// Получить текущий формат захвата.
    fn format(&self) -> CaptureFormat;

    /// Проверить, что бэкенд активен.
    fn is_active(&self) -> bool;
}

/// Ошибки захвата.
#[derive(Debug, Clone)]
pub enum CaptureError {
    NoDevice,
    AccessLost,
    FormatNotSupported(String),
    Other(String),
}

impl std::fmt::Display for CaptureError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CaptureError::NoDevice => write!(f, "Capture device not available"),
            CaptureError::AccessLost => write!(f, "Display capture access lost (display mode changed?)"),
            CaptureError::FormatNotSupported(msg) => write!(f, "Format not supported: {}", msg),
            CaptureError::Other(msg) => write!(f, "{}", msg),
        }
    }
}

impl std::error::Error for CaptureError {}