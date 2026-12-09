//! AmbiHDR — robust auto-detection of black bars (letterbox 21:9 / 2.39:1) with subtitle ignoring.

use crate::capture::dxgi::read_hdr_channel;
use crate::capture::{CaptureFormat, FrameInfo};
use std::sync::OnceLock;

#[derive(Debug, Clone, Copy)]
pub struct LetterboxResult {
    pub y0: f64,
    pub y1: f64,
    pub cropped: bool,
}

fn lin_to_srgb_lut() -> &'static [u64; 1024] {
    static LUT: OnceLock<[u64; 1024]> = OnceLock::new();
    LUT.get_or_init(|| {
        let mut arr = [0u64; 1024];
        for (i, val) in arr.iter_mut().enumerate() {
            let lin = (i as f32) / 1023.0;
            *val = (lin.powf(1.0 / 2.2) * 255.0).round() as u64;
        }
        arr
    })
}

#[inline(always)]
fn sample_max_sdr(data: &[u8], row_off: usize, x: usize) -> u64 {
    let off = row_off + x * 4;
    let b = data[off] as u64;
    let g = data[off + 1] as u64;
    let r = data[off + 2] as u64;
    r.max(g).max(b)
}

#[inline(always)]
fn sample_max_hdr(data: &[u8], row_off: usize, x: usize, lut: &[u64; 1024]) -> u64 {
    let off = row_off + x * 8;
    let r = read_hdr_channel(data, off);
    let g = read_hdr_channel(data, off + 2);
    let b = read_hdr_channel(data, off + 4);
    let peak = r.max(g).max(b).clamp(0.0, 1.0);
    let idx = (peak * 1023.0 + 0.5) as usize;
    lut[idx.min(1023)]
}

fn detect_letterbox_impl(
    data: &[u8],
    width: u32,
    height: u32,
    stride: usize,
    format: CaptureFormat,
) -> Option<LetterboxResult> {
    let w = width as usize;
    let h = height as usize;
    let bpp = match format {
        CaptureFormat::SdrU8 => 4usize,
        CaptureFormat::HdrFloat => 8usize,
    };

    if w < 64 || h < 64 || stride < w * bpp || data.len() < stride * h {
        return None;
    }

    let lut = lin_to_srgb_lut();

    // Check the screen center: if the frame is almost fully black (fade-to-black / screensaver),
    // return None to keep the previous crop_bounds.
    let cy_start = h / 3;
    let cy_end = (h * 2) / 3;
    let cx_start = w / 3;
    let cx_end = (w * 2) / 3;
    let cy_step = ((cy_end - cy_start) / 18).max(1);
    let cx_step = ((cx_end - cx_start) / 24).max(1);

    let mut center_sum = 0u64;
    let mut center_bright = 0usize;
    let mut center_total = 0usize;

    let mut y = cy_start;
    while y < cy_end {
        let row_off = y * stride;
        let mut x = cx_start;
        while x < cx_end {
            let v = match format {
                CaptureFormat::SdrU8 => sample_max_sdr(data, row_off, x),
                CaptureFormat::HdrFloat => sample_max_hdr(data, row_off, x, lut),
            };
            center_sum += v;
            if v > 18 {
                center_bright += 1;
            }
            center_total += 1;
            x += cx_step;
        }
        y += cy_step;
    }

    if center_total == 0 {
        return None;
    }
    let center_avg = center_sum / (center_total as u64);
    if center_avg <= 5 && (center_bright * 20) < center_total {
        return None;
    }

    let bar_thresh: u64 = if center_avg < 12 { 7 } else { 10 };
    let max_bar_h = (h * 26) / 100;

    // Scan the left (6%..26%) and right (74%..94%) parts of the row, skipping the center (26%..74%),
    // so that subtitles in the middle of the bottom bar don't confuse detection.
    let left_x0 = w / 16;
    let left_x1 = (w * 26) / 100;
    let right_x0 = (w * 74) / 100;
    let right_x1 = (w * 15) / 16;
    let step_l = ((left_x1 - left_x0) / 64).max(1);
    let step_r = ((right_x1 - right_x0) / 64).max(1);

    // Returns the 95th percentile of max(R, G, B) over the left and right parts of the row.
    let row_sides_p95 = |row_y: usize| -> u64 {
        let row_off = row_y * stride;
        let mut samples = [0u64; 140];
        let mut n = 0usize;

        let mut x = left_x0;
        while x < left_x1 && n < samples.len() {
            samples[n] = match format {
                CaptureFormat::SdrU8 => sample_max_sdr(data, row_off, x),
                CaptureFormat::HdrFloat => sample_max_hdr(data, row_off, x, lut),
            };
            n += 1;
            x += step_l;
        }

        x = right_x0;
        while x < right_x1 && n < samples.len() {
            samples[n] = match format {
                CaptureFormat::SdrU8 => sample_max_sdr(data, row_off, x),
                CaptureFormat::HdrFloat => sample_max_hdr(data, row_off, x, lut),
            };
            n += 1;
            x += step_r;
        }

        if n == 0 {
            return 0;
        }
        samples[..n].sort_unstable();
        let idx95 = ((n * 95) / 100).min(n - 1);
        samples[idx95]
    };

    // Top boundary: if the first row above the threshold is still transitional (blurred 8x8 seam at MIP_LEVEL=3),
    // shift 1 row deeper into the frame to avoid capturing the black edge from the top.
    let mut top_y = 0usize;
    for row_y in 1..max_bar_h {
        let p95 = row_sides_p95(row_y);
        if p95 > bar_thresh {
            let next_p95 = if row_y + 1 < h {
                row_sides_p95(row_y + 1)
            } else {
                p95
            };
            top_y = if p95 <= bar_thresh + 8 && next_p95 > p95 {
                row_y + 1
            } else {
                row_y
            };
            break;
        }
    }

    // Bottom boundary: first row from the bottom where the 95th percentile exceeded the threshold.
    let mut bot_y = h;
    for row_y in ((h - max_bar_h)..(h.saturating_sub(1))).rev() {
        let p95 = row_sides_p95(row_y);
        if p95 > bar_thresh {
            let prev_p95 = if row_y > 0 {
                row_sides_p95(row_y - 1)
            } else {
                p95
            };
            bot_y = if p95 <= bar_thresh + 8 && prev_p95 > p95 {
                row_y
            } else {
                row_y + 1
            };
            break;
        }
    }

    let mut y0 = (top_y as f64) / (h as f64);
    let mut y1 = (bot_y as f64) / (h as f64);

    let top_bar = y0;
    let bot_bar = 1.0 - y1;
    if !(top_bar > 0.03 && bot_bar > 0.03 && (top_bar - bot_bar).abs() <= 0.08) {
        y0 = 0.0;
        y1 = 1.0;
    }

    let cropped = y0 > 0.01 || y1 < 0.99;
    Some(LetterboxResult { y0, y1, cropped })
}

/// Main function for the worker thread: works directly on SDR and HDR frames.
/// Returns `None` if the screen center is dark (the current `crop_bounds` should be kept).
pub fn detect_letterbox_frame(frame: &FrameInfo, format: CaptureFormat) -> Option<LetterboxResult> {
    detect_letterbox_impl(
        &frame.data,
        frame.width,
        frame.height,
        frame.stride as usize,
        format,
    )
}

/// Determines the top and bottom boundaries of the useful image in a dense BGRA8 buffer (`width x height`).
pub fn detect_letterbox(bgra: &[u8], width: u32, height: u32) -> LetterboxResult {
    detect_letterbox_impl(
        bgra,
        width,
        height,
        (width as usize) * 4,
        CaptureFormat::SdrU8,
    )
    .unwrap_or(LetterboxResult {
        y0: 0.0,
        y1: 1.0,
        cropped: false,
    })
}