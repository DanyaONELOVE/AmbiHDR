//! AmbiHDR — screen capture via DXGI + D3D11.

pub mod detect_letterbox;
pub mod dxgi;

use std::time::Instant;

/// Configuration for screen capture.
#[derive(Debug, Clone, Copy)]
pub struct CaptureConfig {
    /// GPU adapter index (0 = primary).
    pub adapter_index: u32,
    /// Target FPS.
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

/// Result of capturing a single frame (without `Clone`, to prevent accidental copying of the pixel buffer).
#[derive(Debug)]
pub struct FrameInfo {
    /// Pixel data (BGRA8 or RGBA16F).
    pub data: Vec<u8>,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Row stride in bytes (stride / pitch).
    pub stride: u32,
    /// Capture timestamp (for FPS tracking).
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

/// Capture format status.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureFormat {
    /// HDR scRGB — 16-bit float linear (R16G16B16A16_FLOAT).
    HdrFloat,
    /// SDR sRGB — 8-bit UNORM (B8G8R8A8_UNORM).
    SdrU8,
}

/// Main capture interface.
pub trait CaptureBackend {
    /// Grab a frame into the already allocated buffer `out` (zero-allocation on the hot path).
    fn grab_into(&mut self, out: &mut FrameInfo) -> Result<bool, CaptureError> {
        match self.grab()? {
            Some(frame) => {
                *out = frame;
                Ok(true)
            }
            None => Ok(false),
        }
    }

    /// Try to grab a frame. Returns `Ok(Some(frame))` on success,
    /// `Ok(None)` on timeout, `Err(...)` on access error.
    fn grab(&mut self) -> Result<Option<FrameInfo>, CaptureError>;

    /// Restart capture (after access lost or format change).
    fn restart(&mut self);

    /// Get the current capture format.
    fn format(&self) -> CaptureFormat;

    /// Check that the backend is active.
    fn is_active(&self) -> bool;
}

/// Capture errors.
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