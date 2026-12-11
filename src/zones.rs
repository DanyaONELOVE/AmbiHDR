//! AmbiHDR — LED zone geometry calculation and color pipeline.

use crate::capture::dxgi::read_hdr_channel;
use crate::capture::{CaptureFormat, FrameInfo};
use crate::config::{GlobalConfig, ProfileConfig};
use std::sync::OnceLock;

/// Normalized LED zone: [x1, y1, x2, y2] in the range 0.0..=1.0.
pub type Zone = [f64; 4];

#[derive(Debug, Clone)]
pub struct ZonesParams {
    pub leds_x_top: u32,
    pub leds_x_bot: u32,
    pub leds_y: u32,
    pub gap_x: f64,
    pub gap_y_top: f64,
    pub gap_y_bot: f64,
    pub depth_x: f64,
    pub depth_y: f64,
    pub gap_bot_center: f64,
    pub corner: String,
    pub clockwise: bool,
    pub use_crop: bool,
    pub crop_y0: f64,
    pub crop_y1: f64,
}

impl ZonesParams {
    pub fn from_config(g: &GlobalConfig, use_crop: bool, crop_bounds: (f64, f64)) -> Self {
        Self {
            leds_x_top: g.leds_x_top.max(1),
            leds_x_bot: g.leds_x_bot,
            leds_y: g.leds_y.max(1),
            gap_x: g.gap_x,
            gap_y_top: g.gap_y_top,
            gap_y_bot: g.gap_y_bot,
            depth_x: g.depth_x,
            depth_y: g.depth_y,
            gap_bot_center: g.gap_bot_center,
            corner: g.start_corner.clone(),
            clockwise: g.clockwise,
            use_crop,
            crop_y0: crop_bounds.0,
            crop_y1: crop_bounds.1,
        }
    }
}

fn linspace(start: f64, stop: f64, num: usize) -> Vec<f64> {
    if num == 0 {
        return Vec::new();
    }
    if num == 1 {
        return vec![start];
    }
    let step = (stop - start) / ((num - 1) as f64);
    (0..num).map(|i| start + step * (i as f64)).collect()
}

fn build_bottom_intervals(lx_b: usize, gx_t: f64, gap_center_raw: f64) -> Vec<(f64, f64)> {
    if lx_b == 0 {
        return Vec::new();
    }
    let usable_w = (1.0 - 2.0 * gx_t).max(0.05);
    let led_w = usable_w / (lx_b.max(1) as f64);
    let center_gap = (gap_center_raw.max(0.0) * led_w).min(usable_w * 0.90);

    if center_gap <= 1e-5 || lx_b == 1 {
        let xs = linspace(gx_t, 1.0 - gx_t, lx_b + 1);
        return (0..lx_b).map(|i| (xs[i], xs[i + 1])).collect();
    }

    let left_cnt = lx_b / 2;
    let right_cnt = lx_b - left_cnt;
    let mid = 0.5;
    let l_end = (mid - center_gap * 0.5).max(gx_t + 0.005);
    let r_start = (mid + center_gap * 0.5).min(1.0 - gx_t - 0.005);

    let mut intervals = Vec::with_capacity(lx_b);
    if left_cnt > 0 {
        let xs_l = linspace(gx_t, l_end, left_cnt + 1);
        for i in 0..left_cnt {
            intervals.push((xs_l[i], xs_l[i + 1]));
        }
    }
    if right_cnt > 0 {
        let xs_r = linspace(r_start, 1.0 - gx_t, right_cnt + 1);
        for i in 0..right_cnt {
            intervals.push((xs_r[i], xs_r[i + 1]));
        }
    }
    intervals
}

pub fn get_zones(params: &ZonesParams) -> Vec<Zone> {
    let lx_t = params.leds_x_top.max(1) as usize;
    let lx_b = params.leds_x_bot as usize;
    let ly = params.leds_y.max(1) as usize;

    let gx_t = (params.gap_x / (lx_t as f64)).min(0.45);
    let gy_t = (params.gap_y_top / (ly as f64)).min(0.45);
    let gy_b = (params.gap_y_bot / (ly as f64)).min(0.45);
    let dx = params.depth_x;
    let dy = params.depth_y;

    let bot_ints = build_bottom_intervals(lx_b, gx_t, params.gap_bot_center);

    let xs_top = linspace(gx_t, 1.0 - gx_t, lx_t + 1);
    let top_cw: Vec<Zone> = (0..lx_t)
        .map(|i| [xs_top[i], 0.0, xs_top[i + 1], dy])
        .collect();

    let ys_side = linspace(gy_t, 1.0 - gy_b, ly + 1);
    let right_cw: Vec<Zone> = (0..ly)
        .map(|i| [1.0 - dx, ys_side[i], 1.0, ys_side[i + 1]])
        .collect();

    let bot_cw: Vec<Zone> = bot_ints
        .iter()
        .rev()
        .map(|&(xa, xb)| [xa, 1.0 - dy, xb, 1.0])
        .collect();

    let left_cw: Vec<Zone> = (0..ly)
        .map(|i| [0.0, ys_side[ly - 1 - i], dx, ys_side[ly - i]])
        .collect();

    let corner = match params.corner.as_str() {
        "TR" | "TL" | "BL" | "BR" => params.corner.as_str(),
        _ => "TR",
    };

    let ordered_sides: [Vec<Zone>; 4] = if params.clockwise {
        match corner {
            "TL" => [top_cw, right_cw, bot_cw, left_cw],
            "TR" => [right_cw, bot_cw, left_cw, top_cw],
            "BR" => [bot_cw, left_cw, top_cw, right_cw],
            _ => [left_cw, top_cw, right_cw, bot_cw],
        }
    } else {
        let top_ccw: Vec<Zone> = top_cw.into_iter().rev().collect();
        let left_ccw: Vec<Zone> = left_cw.into_iter().rev().collect();
        let bot_ccw: Vec<Zone> = bot_cw.into_iter().rev().collect();
        let right_ccw: Vec<Zone> = right_cw.into_iter().rev().collect();
        match corner {
            "TR" => [top_ccw, left_ccw, bot_ccw, right_ccw],
            "TL" => [left_ccw, bot_ccw, right_ccw, top_ccw],
            "BL" => [bot_ccw, right_ccw, top_ccw, left_ccw],
            _ => [right_ccw, top_ccw, left_ccw, bot_ccw],
        }
    };

    let mut zones = Vec::with_capacity(lx_t + lx_b + ly * 2);
    for side in ordered_sides {
        zones.extend(side);
    }

    if params.use_crop {
        let cy0 = params.crop_y0;
        let ch = (params.crop_y1 - cy0).max(0.01);
        for z in &mut zones {
            z[1] = cy0 + z[1] * ch;
            z[3] = cy0 + z[3] * ch;
        }
    }

    zones
}

fn srgb_to_lin_lut() -> &'static [f32; 256] {
    static LUT: OnceLock<[f32; 256]> = OnceLock::new();
    LUT.get_or_init(|| {
        let mut arr = [0.0f32; 256];
        for (i, val) in arr.iter_mut().enumerate() {
            *val = ((i as f32) / 255.0).powf(2.2);
        }
        arr
    })
}

#[inline]
fn color_order_indices(order: &str) -> [usize; 3] {
    match order {
        "GRB" => [1, 0, 2],
        "BRG" => [2, 0, 1],
        "RBG" => [0, 2, 1],
        "GBR" => [1, 2, 0],
        "BGR" => [2, 1, 0],
        _ => [0, 1, 2],
    }
}

#[inline(always)]
fn apply_lut(v: f32, lut: &[f32; 4096]) -> f32 {
    let idx = ((v.clamp(0.0, 1.0) * 4095.0 + 0.5) as usize).min(4095);
    lut[idx]
}

#[inline]
fn rgb_to_hue_deg(rgb: [f32; 3]) -> (f32, f32) {
    let [r, g, b] = rgb;
    let mx = r.max(g).max(b);
    let mn = r.min(g).min(b);
    let delta = mx - mn;
    if delta <= 1e-4 {
        return (0.0, delta);
    }
    let mut hue = if (mx - r).abs() <= 1e-6 {
        60.0 * (((g - b) / delta).rem_euclid(6.0))
    } else if (mx - g).abs() <= 1e-6 {
        60.0 * (((b - r) / delta) + 2.0)
    } else {
        60.0 * (((r - g) / delta) + 4.0)
    };
    if hue < 0.0 {
        hue += 360.0;
    }
    (hue, delta)
}

#[inline(always)]
fn quantize_srgb_to_sector(r: f32, g: f32, b: f32) -> (usize, f32) {
    let mx = r.max(g).max(b);
    if mx < 28.0 {
        return (0, 1.0);
    }
    let mn = r.min(g).min(b);
    let delta = mx - mn;
    let achrom_thresh = 25.0f32.max(mx * 0.25);
    if delta < achrom_thresh || delta <= 1e-4 {
        return (1, 1.0);
    }
    let inv_delta = 2.0 / delta;
    let mut hue_30 = if (mx - r).abs() <= 1e-6 {
        (g - b) * inv_delta
    } else if (mx - g).abs() <= 1e-6 {
        (b - r) * inv_delta + 4.0
    } else {
        (r - g) * inv_delta + 8.0
    };
    if hue_30 < 0.0 {
        hue_30 += 12.0;
    }
    let sector = ((hue_30 + 0.5) as usize % 12) + 2;
    let weight = 1.15 + delta * 0.004;
    (sector, weight)
}

/// Fast classification of a linear HDR pixel without an expensive `.sqrt()` per screen pixel.
#[inline(always)]
fn quantize_hdr_lin_to_sector(r: f32, g: f32, b: f32) -> (usize, f32) {
    let mx = r.max(g).max(b);
    // 28 / 255 ^ 2.2 ≈ 0.0080
    if mx < 0.0080 {
        return (0, 1.0);
    }
    let mn = r.min(g).min(b);
    let delta = mx - mn;
    // In linear light, 25% sRGB difference corresponds to ~43% linear difference
    let achrom_thresh = 0.0065f32.max(mx * 0.43);
    if delta < achrom_thresh || delta <= 1e-6 {
        return (1, 1.0);
    }
    let inv_delta = 2.0 / delta;
    let mut hue_30 = if (mx - r).abs() <= 1e-6 {
        (g - b) * inv_delta
    } else if (mx - g).abs() <= 1e-6 {
        (b - r) * inv_delta + 4.0
    } else {
        (r - g) * inv_delta + 8.0
    };
    if hue_30 < 0.0 {
        hue_30 += 12.0;
    }
    let sector = ((hue_30 + 0.5) as usize % 12) + 2;
    let norm_delta = (delta / mx.max(1e-4)).min(1.0);
    let weight = 1.15 + norm_delta * 1.02;
    (sector, weight)
}

pub struct ColorPipelineState {
    pub prev_preview: Vec<[f32; 3]>,
    pub target_preview: Vec<[f32; 3]>,
    pub prev_wire: Vec<f32>,
    pub target_wire: Vec<f32>,
    pub dom_prev_rgb: Vec<[f32; 3]>,
    pub dom_prev_lin: Vec<[f32; 3]>,
    pub dom_prev_sector: Vec<usize>,
    pub dom_init: bool,
    gamma_exp_cached: f32,
    gamma_lut: Box<[f32; 4096]>,
    last_smooth: f32,

    small_lin: Vec<[f32; 3]>,
    ii: Vec<[f32; 3]>,
    zone_lin: Vec<[f32; 3]>,
    dom_hyst_active: Vec<bool>,
    raw_srgb: Vec<[f32; 3]>,
    raw_lin: Vec<[f32; 3]>,
}

impl Default for ColorPipelineState {
    fn default() -> Self {
        Self::new()
    }
}

impl ColorPipelineState {
    pub fn new() -> Self {
        Self {
            prev_preview: Vec::new(),
            target_preview: Vec::new(),
            prev_wire: Vec::new(),
            target_wire: Vec::new(),
            dom_prev_rgb: Vec::new(),
            dom_prev_lin: Vec::new(),
            dom_prev_sector: Vec::new(),
            dom_init: false,
            gamma_exp_cached: -1.0,
            gamma_lut: Box::new([0.0; 4096]),
            last_smooth: 0.35,
            small_lin: Vec::new(),
            ii: Vec::new(),
            zone_lin: Vec::new(),
            dom_hyst_active: Vec::new(),
            raw_srgb: Vec::new(),
            raw_lin: Vec::new(),
        }
    }

    pub fn reset(&mut self) {
        self.prev_preview.clear();
        self.target_preview.clear();
        self.prev_wire.clear();
        self.target_wire.clear();
        self.dom_prev_rgb.clear();
        self.dom_prev_lin.clear();
        self.dom_prev_sector.clear();
        self.dom_init = false;
    }

    fn ensure_gamma_lut(&mut self, exp: f32) {
        let exp_r = (exp * 10000.0).round() / 10000.0;
        if (self.gamma_exp_cached - exp_r).abs() > 1e-6 {
            self.gamma_exp_cached = exp_r;
            for (i, val) in self.gamma_lut.iter_mut().enumerate() {
                *val = ((i as f32) / 4095.0).powf(exp_r);
            }
        }
    }

    pub fn tick_smoothing(&mut self, dt: f32, ui_visible: bool) -> Option<ProcessedFrame> {
        if self.prev_wire.is_empty() || self.prev_wire.len() != self.target_wire.len() {
            return None;
        }
        let mut max_diff = 0.0f32;
        for (&cur, &tgt) in self.prev_wire.iter().zip(self.target_wire.iter()) {
            let d = (tgt - cur).abs();
            if d > max_diff {
                max_diff = d;
            }
        }
        if max_diff < (0.5 / 255.0) {
            return None;
        }

        let smooth = self.last_smooth;
        let alpha = if smooth <= 1e-4 {
            1.0
        } else {
            1.0 - smooth.powf(dt * 60.0)
        };
        let inv_alpha = 1.0 - alpha;

        let mut wire_bytes = vec![0u8; self.prev_wire.len()];
        for (dst, (cur, &tgt)) in wire_bytes
            .iter_mut()
            .zip(self.prev_wire.iter_mut().zip(self.target_wire.iter()))
        {
            let v = if (tgt - *cur).abs() < (0.6 / 255.0) {
                tgt
            } else {
                tgt * alpha + *cur * inv_alpha
            };
            *cur = v;
            *dst = (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        }

        let mut preview_rgb = Vec::new();
        if ui_visible && self.prev_preview.len() == self.target_preview.len() {
            preview_rgb.resize(self.prev_preview.len(), [0u8; 3]);
            for (dst, (cur, &tgt)) in preview_rgb
                .iter_mut()
                .zip(self.prev_preview.iter_mut().zip(self.target_preview.iter()))
            {
                for ch in 0..3 {
                    let v = if (tgt[ch] - cur[ch]).abs() < (0.6 / 255.0) {
                        tgt[ch]
                    } else {
                        tgt[ch] * alpha + cur[ch] * inv_alpha
                    };
                    cur[ch] = v;
                    dst[ch] = (v.clamp(0.0, 1.0) * 255.0).round() as u8;
                }
            }
        }

        Some(ProcessedFrame {
            wire_bytes,
            preview_rgb,
        })
    }
}

pub struct ProcessedFrame {
    pub wire_bytes: Vec<u8>,
    pub preview_rgb: Vec<[u8; 3]>,
}

#[allow(clippy::too_many_arguments)]
pub fn process_frame(
    frame: &FrameInfo,
    format: CaptureFormat,
    crop_bounds: (f64, f64),
    zones: &[Zone],
    global: &GlobalConfig,
    profile: &ProfileConfig,
    dt: f32,
    ui_visible: bool,
    state: &mut ColorPipelineState,
) -> ProcessedFrame {
    let n_zones = zones.len();
    let rgbw_on = global.rgbw_mode;
    let channels = if rgbw_on { 4 } else { 3 };

    if n_zones == 0 || frame.width == 0 || frame.height == 0 || frame.data.is_empty() {
        return ProcessedFrame {
            wire_bytes: vec![0u8; n_zones * channels],
            preview_rgb: if ui_visible {
                vec![[0, 0, 0]; n_zones]
            } else {
                Vec::new()
            },
        };
    }

    let full_h = frame.height as usize;
    let full_w = frame.width as usize;
    let stride = frame.stride as usize;

    let py0 = ((crop_bounds.0 * (full_h as f64)).round() as usize).min(full_h.saturating_sub(1));
    let py1 = ((crop_bounds.1 * (full_h as f64)).round() as usize)
        .max(py0 + 1)
        .min(full_h);
    let sh = py1 - py0;
    let sw = full_w;
    let need_dom = profile.dominant;
    let srgb_lut = srgb_to_lin_lut();
    let data = &frame.data;
    let data_len = data.len();

    state.zone_lin.resize(n_zones, [0.0; 3]);
    state.dom_hyst_active.resize(n_zones, false);
    state.dom_hyst_active.fill(false);

    if need_dom {
        // In Dominant mode we read pixels directly only inside zone rectangles,
        // bypassing the conversion of the central 60-70% of the frame.
        state.raw_srgb.resize(n_zones, [0.0; 3]);
        state.raw_lin.resize(n_zones, [0.0; 3]);
        state.raw_srgb.fill([0.0; 3]);
        state.raw_lin.fill([0.0; 3]);
        if state.dom_prev_sector.len() != n_zones {
            state.dom_prev_sector.resize(n_zones, usize::MAX);
        }

        for (z_idx, z) in zones.iter().enumerate() {
            let x1 = ((z[0] * (sw as f64)) as usize).min(sw.saturating_sub(1));
            let y1 = ((z[1] * (sh as f64)) as usize).min(sh.saturating_sub(1));
            let x2 = ((z[2] * (sw as f64)) as usize).max(x1 + 1).min(sw);
            let y2 = ((z[3] * (sh as f64)) as usize).max(y1 + 1).min(sh);

            let mut scores = [0.0f32; 14];
            let mut sum_srgb = [[0.0f32; 3]; 14];
            let mut sum_lin = [[0.0f32; 3]; 14];
            let mut counts = [0u32; 14];

            match format {
                CaptureFormat::SdrU8 => {
                    for y in y1..y2 {
                        let row_off = (py0 + y) * stride;
                        for x in x1..x2 {
                            let px_off = row_off + x * 4;
                            if px_off + 2 >= data_len {
                                continue;
                            }
                            let b = data[px_off];
                            let g = data[px_off + 1];
                            let r = data[px_off + 2];
                            let rf = r as f32;
                            let gf = g as f32;
                            let bf = b as f32;

                            let (sec, w) = quantize_srgb_to_sector(rf, gf, bf);
                            scores[sec] += w;
                            counts[sec] += 1;
                            sum_srgb[sec][0] += rf;
                            sum_srgb[sec][1] += gf;
                            sum_srgb[sec][2] += bf;
                            sum_lin[sec][0] += srgb_lut[r as usize];
                            sum_lin[sec][1] += srgb_lut[g as usize];
                            sum_lin[sec][2] += srgb_lut[b as usize];
                        }
                    }
                }
                CaptureFormat::HdrFloat => {
                    for y in y1..y2 {
                        let row_off = (py0 + y) * stride;
                        for x in x1..x2 {
                            let px_off = row_off + x * 8;
                            if px_off + 5 >= data_len {
                                continue;
                            }
                            let r = read_hdr_channel(data, px_off);
                            let g = read_hdr_channel(data, px_off + 2);
                            let b = read_hdr_channel(data, px_off + 4);

                            let (sec, w) = quantize_hdr_lin_to_sector(r, g, b);
                            scores[sec] += w;
                            counts[sec] += 1;
                            sum_lin[sec][0] += r;
                            sum_lin[sec][1] += g;
                            sum_lin[sec][2] += b;
                        }
                    }
                }
            }

            let mut win = 0usize;
            let mut best_score = 0.0f32;
            for (sec, &sc) in scores.iter().enumerate() {
                if sc > best_score {
                    best_score = sc;
                    win = sec;
                }
            }

            let prev_sec = state.dom_prev_sector[z_idx];
            if prev_sec < 14 && prev_sec != win {
                let prev_sc = scores[prev_sec];
                if prev_sc > 0.0 && best_score < prev_sc * 1.15 {
                    win = prev_sec;
                }
            }
            state.dom_prev_sector[z_idx] = win;

            if counts[win] > 0 {
                let inv = 1.0 / (counts[win] as f32);
                let lin_avg = [
                    sum_lin[win][0] * inv,
                    sum_lin[win][1] * inv,
                    sum_lin[win][2] * inv,
                ];
                state.raw_lin[z_idx] = lin_avg;
                state.raw_srgb[z_idx] = match format {
                    CaptureFormat::SdrU8 => [
                        sum_srgb[win][0] * inv,
                        sum_srgb[win][1] * inv,
                        sum_srgb[win][2] * inv,
                    ],
                    CaptureFormat::HdrFloat => {
                        let inv_peak = 1.0 / lin_avg[0].max(lin_avg[1]).max(lin_avg[2]).max(1.0);
                        [
                            (lin_avg[0] * inv_peak).sqrt() * 255.0,
                            (lin_avg[1] * inv_peak).sqrt() * 255.0,
                            (lin_avg[2] * inv_peak).sqrt() * 255.0,
                        ]
                    }
                };
            }
        }

        if !state.dom_init
            || state.dom_prev_rgb.len() != n_zones
            || state.dom_prev_lin.len() != n_zones
        {
            state.dom_prev_rgb.clear();
            state.dom_prev_rgb.extend_from_slice(&state.raw_srgb);
            state.dom_prev_lin.clear();
            state.dom_prev_lin.extend_from_slice(&state.raw_lin);
            state.dom_init = true;
            state.zone_lin.copy_from_slice(&state.raw_lin);
        } else {
            let hyst_alpha = 1.0 - 0.84f32.powf(dt * 60.0);
            for i in 0..n_zones {
                let raw_s = state.raw_srgb[i];
                let old_s = state.dom_prev_rgb[i];
                let (h_new, s_new) = rgb_to_hue_deg(raw_s);
                let (h_old, s_old) = rgb_to_hue_deg(old_s);
                let mut hue_diff = (h_new - h_old).abs();
                hue_diff = hue_diff.min(360.0 - hue_diff);

                let dr = raw_s[0] - old_s[0];
                let dg = raw_s[1] - old_s[1];
                let db = raw_s[2] - old_s[2];
                let rgb_diff = (dr * dr + dg * dg + db * db).sqrt();

                let same_tint =
                    (s_new > 20.0 && s_old > 20.0 && hue_diff <= 32.0 && rgb_diff <= 85.0)
                        || (s_new <= 25.0 && s_old <= 25.0 && rgb_diff <= 45.0);
                state.dom_hyst_active[i] = same_tint;

                let alpha = if same_tint { hyst_alpha } else { 1.0 };
                let inv_alpha = 1.0 - alpha;
                for c in 0..3 {
                    state.dom_prev_rgb[i][c] = raw_s[c] * alpha + old_s[c] * inv_alpha;
                    state.dom_prev_lin[i][c] =
                        state.raw_lin[i][c] * alpha + state.dom_prev_lin[i][c] * inv_alpha;
                }
                state.zone_lin[i] = state.dom_prev_lin[i];
            }
        }
    } else {
        state.dom_init = false;
        state.dom_prev_sector.clear();
        let small_len = sh * sw;
        state.small_lin.resize(small_len, [0.0; 3]);

        match format {
            CaptureFormat::SdrU8 => {
                for sy in 0..sh {
                    let row_off = (py0 + sy) * stride;
                    let dst_row = &mut state.small_lin[sy * sw..(sy + 1) * sw];
                    for (sx, dst_px) in dst_row.iter_mut().enumerate() {
                        let px_off = row_off + sx * 4;
                        if px_off + 2 < data_len {
                            let b = data[px_off];
                            let g = data[px_off + 1];
                            let r = data[px_off + 2];
                            *dst_px = [
                                srgb_lut[r as usize],
                                srgb_lut[g as usize],
                                srgb_lut[b as usize],
                            ];
                        } else {
                            *dst_px = [0.0; 3];
                        }
                    }
                }
            }
            CaptureFormat::HdrFloat => {
                for sy in 0..sh {
                    let row_off = (py0 + sy) * stride;
                    let dst_row = &mut state.small_lin[sy * sw..(sy + 1) * sw];
                    for (sx, dst_px) in dst_row.iter_mut().enumerate() {
                        let px_off = row_off + sx * 8;
                        if px_off + 5 < data_len {
                            *dst_px = [
                                read_hdr_channel(data, px_off),
                                read_hdr_channel(data, px_off + 2),
                                read_hdr_channel(data, px_off + 4),
                            ];
                        } else {
                            *dst_px = [0.0; 3];
                        }
                    }
                }
            }
        }

        let stride_ii = sw + 1;
        let ii_len = (sh + 1) * stride_ii;
        state.ii.resize(ii_len, [0.0; 3]);
        state.ii[..stride_ii].fill([0.0; 3]);

        for y in 0..sh {
            let row_ii_prev = y * stride_ii;
            let row_ii_curr = (y + 1) * stride_ii;
            state.ii[row_ii_curr] = [0.0; 3];
            let mut row_acc = [0.0f32; 3];
            let src_row = &state.small_lin[y * sw..(y + 1) * sw];
            for (x, px) in src_row.iter().enumerate() {
                row_acc[0] += px[0];
                row_acc[1] += px[1];
                row_acc[2] += px[2];
                let above = state.ii[row_ii_prev + x + 1];
                state.ii[row_ii_curr + x + 1] = [
                    above[0] + row_acc[0],
                    above[1] + row_acc[1],
                    above[2] + row_acc[2],
                ];
            }
        }

        for (z_idx, z) in zones.iter().enumerate() {
            let x1 = ((z[0] * (sw as f64)) as usize).min(sw.saturating_sub(1));
            let y1 = ((z[1] * (sh as f64)) as usize).min(sh.saturating_sub(1));
            let x2 = ((z[2] * (sw as f64)) as usize).max(x1 + 1).min(sw);
            let y2 = ((z[3] * (sh as f64)) as usize).max(y1 + 1).min(sh);
            let inv_area = 1.0 / (((y2 - y1) * (x2 - x1)) as f32);

            let br = state.ii[y2 * stride_ii + x2];
            let tr = state.ii[y1 * stride_ii + x2];
            let bl = state.ii[y2 * stride_ii + x1];
            let tl = state.ii[y1 * stride_ii + x1];

            state.zone_lin[z_idx] = [
                ((br[0] - tr[0] - bl[0] + tl[0]) * inv_area).max(0.0),
                ((br[1] - tr[1] - bl[1] + tl[1]) * inv_area).max(0.0),
                ((br[2] - tr[2] - bl[2] + tl[2]) * inv_area).max(0.0),
            ];
        }
    }

    // Linear pipeline: Black dead zone -> HDR multiplier -> ACES -> Saturation
    let black_thr = (profile.black_level as f32).clamp(0.0, 0.25);
    let black_inv = if black_thr > 1e-6 {
        1.0 / (1.0 - black_thr).max(0.1)
    } else {
        1.0
    };
    let hdr_mult = (profile.hdr as f32).powf(2.2);
    let sat = profile.sat as f32;
    let inv_aces_norm = if format == CaptureFormat::HdrFloat {
        1.0 / 1.033
    } else {
        1.0 / 0.803
    };
    let use_aces = profile.aces;

    for c in &mut state.zone_lin {
        if black_thr > 1e-6 {
            let peak = c[0].max(c[1]).max(c[2]);
            if peak <= black_thr {
                *c = [0.0, 0.0, 0.0];
            } else {
                let edge = black_thr * 2.0;
                let gain = if peak < edge {
                    let t = (peak - black_thr) / black_thr;
                    let s = t * t * (3.0 - 2.0 * t);
                    ((peak - black_thr) * black_inv * s) / peak
                } else {
                    ((peak - black_thr) * black_inv) / peak
                };
                c[0] *= gain;
                c[1] *= gain;
                c[2] *= gain;
            }
        }

        for ch in c.iter_mut() {
            let mut v = (*ch * hdr_mult).max(0.0);
            if !v.is_finite() {
                v = 0.0;
            }
            if use_aces {
                v = (v * (2.51 * v + 0.03)) / (v * (2.43 * v + 0.59) + 0.14);
                v = (v * inv_aces_norm).clamp(0.0, 1.0);
            } else {
                v = v.clamp(0.0, 1.0);
            }
            *ch = v;
        }
        let lum = c[0] * 0.2126 + c[1] * 0.7152 + c[2] * 0.0722;
        for ch in c.iter_mut() {
            *ch = (lum + (*ch - lum) * sat).clamp(0.0, 1.0);
        }
    }

    let smooth = profile.smooth as f32;
    state.last_smooth = smooth;
    let base_alpha = if smooth <= 1e-4 {
        1.0
    } else {
        1.0 - smooth.powf(dt * 60.0)
    };

    let led_gamma_exp = (profile.gamma as f32) / 2.2;
    state.ensure_gamma_lut(led_gamma_exp);

    let gamma_lut = &state.gamma_lut;
    let zone_lin = &state.zone_lin;
    let prev_preview = &mut state.prev_preview;
    let target_preview = &mut state.target_preview;
    let prev_wire = &mut state.prev_wire;
    let target_wire = &mut state.target_wire;

    let order = color_order_indices(&global.color_order);
    let w_gain = profile.white_gain as f32;
    let rgb_bal = [
        global.rgb_bal_r as f32,
        global.rgb_bal_g as f32,
        global.rgb_bal_b as f32,
    ];

    let init_preview = prev_preview.len() != n_zones;
    if ui_visible {
        if init_preview {
            prev_preview.resize(n_zones, [0.0; 3]);
        }
        target_preview.resize(n_zones, [0.0; 3]);
    }

    let wire_len = n_zones * channels;
    let init_wire = prev_wire.len() != wire_len;
    if init_wire {
        prev_wire.resize(wire_len, 0.0);
    }
    target_wire.resize(wire_len, 0.0);

    let mut preview_rgb = if ui_visible {
        vec![[0u8; 3]; n_zones]
    } else {
        Vec::new()
    };
    let mut wire_bytes = vec![0u8; wire_len];

    for i in 0..n_zones {
        let alpha = base_alpha;
        let inv_alpha = 1.0 - alpha;

        let rgb_gam = [
            apply_lut(zone_lin[i][0], gamma_lut),
            apply_lut(zone_lin[i][1], gamma_lut),
            apply_lut(zone_lin[i][2], gamma_lut),
        ];

        if ui_visible {
            target_preview[i] = rgb_gam;
            for ch in 0..3 {
                let v = if init_preview {
                    rgb_gam[ch]
                } else {
                    rgb_gam[ch] * alpha + prev_preview[i][ch] * inv_alpha
                };
                prev_preview[i][ch] = v;
                preview_rgb[i][ch] = (v.clamp(0.0, 1.0) * 255.0).round() as u8;
            }
        }

        if rgbw_on {
            let w = rgb_gam[0].min(rgb_gam[1]).min(rgb_gam[2]);
            let clean = [
                ((rgb_gam[0] - w) * rgb_bal[0]).clamp(0.0, 1.0),
                ((rgb_gam[1] - w) * rgb_bal[1]).clamp(0.0, 1.0),
                ((rgb_gam[2] - w) * rgb_bal[2]).clamp(0.0, 1.0),
            ];
            let w_scaled = (w * w_gain).clamp(0.0, 1.0);

            let targets = [clean[order[0]], clean[order[1]], clean[order[2]], w_scaled];
            for ch in 0..4 {
                let idx = i * 4 + ch;
                target_wire[idx] = targets[ch];
                let v = if init_wire {
                    targets[ch]
                } else {
                    targets[ch] * alpha + prev_wire[idx] * inv_alpha
                };
                prev_wire[idx] = v;
                wire_bytes[idx] = (v.clamp(0.0, 1.0) * 255.0).round() as u8;
            }
        } else {
            let balanced = [
                (rgb_gam[0] * rgb_bal[0]).clamp(0.0, 1.0),
                (rgb_gam[1] * rgb_bal[1]).clamp(0.0, 1.0),
                (rgb_gam[2] * rgb_bal[2]).clamp(0.0, 1.0),
            ];
            let targets = [balanced[order[0]], balanced[order[1]], balanced[order[2]]];
            for ch in 0..3 {
                let idx = i * 3 + ch;
                target_wire[idx] = targets[ch];
                let v = if init_wire {
                    targets[ch]
                } else {
                    targets[ch] * alpha + prev_wire[idx] * inv_alpha
                };
                prev_wire[idx] = v;
                wire_bytes[idx] = (v.clamp(0.0, 1.0) * 255.0).round() as u8;
            }
        }
    }

    ProcessedFrame {
        wire_bytes,
        preview_rgb,
    }
}