//! AmbiHDR — фоновый рабочий поток (DXGI захват -> Letterbox -> ColorPipeline -> Serial AdW/Ada).

use crate::capture::detect_letterbox::detect_letterbox_frame;
use crate::capture::dxgi::DxgiCapture;
use crate::capture::{CaptureBackend, CaptureError, CaptureFormat, FrameInfo};
use crate::config::{AppConfig, GlobalConfig, ProfileConfig};
use crate::serial::SerialPort;
use crate::zones::{get_zones, process_frame, ColorPipelineState, Zone, ZonesParams};
use parking_lot::Mutex;
use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub enum WorkerStatus {
    Starting,
    Running {
        port: String,
        rgbw: bool,
        real_fps: u32,
        target_fps: u32,
        crop_pct: u32,
        overloaded: bool,
        is_static: bool,
    },
    Error(String),
}

pub struct SharedState {
    pub config: AppConfig,
    pub config_gen: u64,
    pub latest_rgb: Vec<[u8; 3]>,
    pub last_wire: Vec<u8>,
    pub crop_bounds: (f64, f64),
    pub status: WorkerStatus,
    pub ui_visible: bool,
    pub capture_format: CaptureFormat,
}

impl SharedState {
    pub fn new(config: AppConfig) -> Self {
        let total = (config.global.leds_x_top.max(1)
            + config.global.leds_x_bot
            + config.global.leds_y.max(1) * 2) as usize;
        Self {
            config,
            config_gen: 1,
            latest_rgb: vec![[0, 0, 0]; total],
            last_wire: Vec::new(),
            crop_bounds: (0.0, 1.0),
            status: WorkerStatus::Starting,
            ui_visible: true,
            capture_format: CaptureFormat::SdrU8,
        }
    }

    pub fn active_profile(&self) -> ProfileConfig {
        self.config
            .profiles
            .iter()
            .find(|(name, _)| name == &self.config.active_profile)
            .map(|(_, p)| p.clone())
            .unwrap_or_default()
    }
}

pub fn make_adalight_header(total_leds: usize, is_4byte: bool) -> [u8; 6] {
    let cnt = total_leds.saturating_sub(1) as u16;
    let hi = (cnt >> 8) as u8;
    let lo = (cnt & 0xFF) as u8;
    let chk = hi ^ lo ^ 0x55;
    let magic = if is_4byte { *b"AdW" } else { *b"Ada" };
    [magic[0], magic[1], magic[2], hi, lo, chk]
}

pub fn spawn_worker(
    shared: Arc<Mutex<SharedState>>,
    stop_flag: Arc<AtomicBool>,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        worker_loop(&shared, &stop_flag);
    })
}

struct GeomKey {
    leds_x_top: u32,
    leds_x_bot: u32,
    leds_y: u32,
    gap_x: u64,
    gap_y_top: u64,
    gap_y_bot: u64,
    depth_x: u64,
    depth_y: u64,
    gap_bot_center: u64,
    corner: String,
    clockwise: bool,
}

impl GeomKey {
    fn from_global(g: &GlobalConfig) -> Self {
        Self {
            leds_x_top: g.leds_x_top.max(1),
            leds_x_bot: g.leds_x_bot,
            leds_y: g.leds_y.max(1),
            gap_x: g.gap_x.to_bits(),
            gap_y_top: g.gap_y_top.to_bits(),
            gap_y_bot: g.gap_y_bot.to_bits(),
            depth_x: g.depth_x.to_bits(),
            depth_y: g.depth_y.to_bits(),
            gap_bot_center: g.gap_bot_center.to_bits(),
            corner: g.start_corner.clone(),
            clockwise: g.clockwise,
        }
    }

    #[inline]
    fn matches(&self, g: &GlobalConfig) -> bool {
        self.leds_x_top == g.leds_x_top.max(1)
            && self.leds_x_bot == g.leds_x_bot
            && self.leds_y == g.leds_y.max(1)
            && self.gap_x == g.gap_x.to_bits()
            && self.gap_y_top == g.gap_y_top.to_bits()
            && self.gap_y_bot == g.gap_y_bot.to_bits()
            && self.depth_x == g.depth_x.to_bits()
            && self.depth_y == g.depth_y.to_bits()
            && self.gap_bot_center == g.gap_bot_center.to_bits()
            && self.clockwise == g.clockwise
            && self.corner == g.start_corner
    }
}

#[inline]
fn fill_packet(buf: &mut Vec<u8>, header: &[u8; 6], payload: &[u8]) {
    buf.clear();
    buf.reserve(6 + payload.len());
    buf.extend_from_slice(header);
    buf.extend_from_slice(payload);
}

fn fade_out_port(
    port: &mut Box<dyn serialport::SerialPort>,
    header: &[u8; 6],
    fallback_u8: &[u8],
    expected_len: usize,
) {
    let mut start_vals = vec![0.0f32; expected_len];
    if fallback_u8.len() == expected_len {
        for (dst, &src) in start_vals.iter_mut().zip(fallback_u8.iter()) {
            *dst = (src as f32) / 255.0;
        }
    }

    let mut packet = Vec::with_capacity(6 + expected_len);
    if start_vals.iter().any(|&v| v > 0.002) {
        let steps = 14;
        for step in (0..=steps).rev() {
            let t = (step as f32) / (steps as f32);
            let scale = t * t;
            packet.clear();
            packet.extend_from_slice(header);
            packet.extend(
                start_vals
                    .iter()
                    .map(|&v| (v.clamp(0.0, 1.0) * scale * 255.0).round() as u8),
            );
            if port.write_all(&packet).is_err() {
                return;
            }
            let _ = port.flush();
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    // Контрольный полностью чёрный пакет перед закрытием порта
    packet.clear();
    packet.resize(6 + expected_len, 0);
    packet[..6].copy_from_slice(header);
    let _ = port.write_all(&packet);
    let _ = port.flush();
    std::thread::sleep(Duration::from_millis(90));
}

fn worker_loop(shared: &Arc<Mutex<SharedState>>, stop_flag: &Arc<AtomicBool>) {
    while !stop_flag.load(Ordering::Relaxed) {
        let (cur_port, cur_baud, cur_4byte, cur_total) = {
            let st = shared.lock();
            let g = &st.config.global;
            let total = (g.leds_x_top.max(1) + g.leds_x_bot + g.leds_y.max(1) * 2) as usize;
            (g.port.clone(), g.baud, g.rgbw_mode, total)
        };

        let wrapper = SerialPort::new(&cur_port, cur_baud);
        let mut port = match wrapper.connect() {
            Ok(p) => {
                let _ = p.clear(serialport::ClearBuffer::All);
                p
            }
            Err(e) => {
                shared.lock().status = WorkerStatus::Error(format!("{cur_port}: {e}"));
                sleep_interruptible(stop_flag, Duration::from_millis(300));
                continue;
            }
        };

        let conn_alive = Arc::new(AtomicBool::new(true));
        let (tx, rx) = mpsc::sync_channel::<Vec<u8>>(1);
        let (free_tx, free_rx) = mpsc::sync_channel::<Vec<u8>>(2);
        let initial_cap = 6 + cur_total * 4;
        let _ = free_tx.try_send(Vec::with_capacity(initial_cap));
        let _ = free_tx.try_send(Vec::with_capacity(initial_cap));

        let sender_alive = conn_alive.clone();
        let sender_stop = stop_flag.clone();
        let sender_shared = shared.clone();
        let sender_header = make_adalight_header(cur_total, cur_4byte);
        let sender_expected_len = cur_total * if cur_4byte { 4 } else { 3 };
        let sender_handle = std::thread::spawn(move || {
            let mut last_sent_pkt: Vec<u8> = Vec::new();
            while !sender_stop.load(Ordering::Relaxed) && sender_alive.load(Ordering::Relaxed) {
                match rx.recv_timeout(Duration::from_millis(30)) {
                    Ok(mut packet) => {
                        if packet.is_empty() {
                            break;
                        }
                        if port.write_all(&packet).is_err() {
                            sender_alive.store(false, Ordering::Relaxed);
                            break;
                        }
                        if packet.len() == 6 + sender_expected_len {
                            last_sent_pkt.clear();
                            last_sent_pkt.extend_from_slice(&packet[6..]);
                        }
                        packet.clear();
                        let _ = free_tx.try_send(packet);
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => continue,
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }

            if sender_stop.load(Ordering::Relaxed) {
                let fallback = if last_sent_pkt.len() == sender_expected_len {
                    last_sent_pkt
                } else {
                    sender_shared.lock().last_wire.clone()
                };
                fade_out_port(
                    &mut port,
                    &sender_header,
                    &fallback,
                    sender_expected_len,
                );
            }
            port
        });

        let mut capture = match DxgiCapture::new(0) {
            Ok(c) => c,
            Err(e) => {
                conn_alive.store(false, Ordering::Relaxed);
                let _ = tx.try_send(Vec::new());
                drop(tx);
                let _ = sender_handle.join();
                shared.lock().status = WorkerStatus::Error(format!("DXGI: {e}"));
                sleep_interruptible(stop_flag, Duration::from_millis(1000));
                continue;
            }
        };

        let mut header = make_adalight_header(cur_total, cur_4byte);
        let mut active_total = cur_total;
        let mut active_4byte = cur_4byte;
        let mut pipeline_state = ColorPipelineState::new();

        let mut frame = FrameInfo {
            data: Vec::new(),
            width: 0,
            height: 0,
            stride: 0,
            timestamp: Instant::now(),
        };

        let mut cached_geom: Option<GeomKey> = None;
        let mut cached_zones: Vec<Zone> = Vec::new();

        let mut fps_cnt: u32 = 0;
        let mut fps_t0 = Instant::now();
        let mut busy_time = Duration::ZERO;
        let mut last_frame_t = Instant::now();
        let mut last_send_t = Instant::now();
        let mut last_crop_t = Instant::now() - Duration::from_secs(10);
        let mut last_crop_state = false;
        let mut crop_bounds = (0.0f64, 1.0f64);
        let mut access_lost_since: Option<Instant> = None;
        let mut idle_streak: u32 = 0;
        let mut local_config_gen: u64 = 0;
        let mut cached_global = GlobalConfig::default();
        let mut cached_prof = ProfileConfig::default();
        let mut local_last_wire: Vec<u8> = Vec::new();
        let mut next_frame_due = Instant::now();

        while !stop_flag.load(Ordering::Relaxed) && conn_alive.load(Ordering::Relaxed) {
            let ui_visible = {
                let st = shared.lock();
                if st.config_gen != local_config_gen {
                    cached_global = st.config.global.clone();
                    cached_prof = st.active_profile();
                    local_config_gen = st.config_gen;
                }
                st.ui_visible
            };

            if cached_global.port != cur_port || cached_global.baud != cur_baud {
                break;
            }

            let target_fps = cached_global.fps.clamp(15, 240);
            let frame_interval = Duration::from_secs_f64(1.0 / (target_fps as f64));

            let now_wait = Instant::now();
            if now_wait < next_frame_due {
                sleep_interruptible(stop_flag, next_frame_due - now_wait);
            }
            next_frame_due = Instant::now() + frame_interval;

            match capture.grab_into(&mut frame) {
                Ok(true) => {
                    if idle_streak >= 8 {
                        last_crop_t = Instant::now() - Duration::from_secs(10);
                    }
                    access_lost_since = None;
                    idle_streak = 0;
                }
                Ok(false) => {
                    access_lost_since = None;
                    idle_streak = idle_streak.saturating_add(1);
                    let now = Instant::now();
                    let dt = now
                        .duration_since(last_frame_t)
                        .as_secs_f32()
                        .clamp(0.001, 0.25);
                    last_frame_t = now;

                    if let Some(processed) = pipeline_state.tick_smoothing(dt, ui_visible) {
                        local_last_wire.clone_from(&processed.wire_bytes);
                        {
                            let mut st = shared.lock();
                            st.last_wire.clone_from(&processed.wire_bytes);
                            if ui_visible && !processed.preview_rgb.is_empty() {
                                if st.latest_rgb.len() == processed.preview_rgb.len() {
                                    st.latest_rgb.copy_from_slice(&processed.preview_rgb);
                                } else {
                                    st.latest_rgb = processed.preview_rgb;
                                }
                            }
                        }
                        let mut packet = free_rx
                            .try_recv()
                            .unwrap_or_else(|_| Vec::with_capacity(6 + processed.wire_bytes.len()));
                        fill_packet(&mut packet, &header, &processed.wire_bytes);
                        if tx.try_send(packet).is_ok() {
                            last_send_t = Instant::now();
                        }
                    } else if last_send_t.elapsed() >= Duration::from_secs(3)
                        && !local_last_wire.is_empty()
                    {
                        let mut packet = free_rx
                            .try_recv()
                            .unwrap_or_else(|_| Vec::with_capacity(6 + local_last_wire.len()));
                        fill_packet(&mut packet, &header, &local_last_wire);
                        if tx.try_send(packet).is_ok() {
                            last_send_t = Instant::now();
                        }
                    }

                    update_fps_status(
                        shared,
                        &cur_port,
                        active_4byte,
                        target_fps,
                        crop_bounds,
                        &mut fps_cnt,
                        &mut fps_t0,
                        &mut busy_time,
                    );
                    continue;
                }
                Err(CaptureError::AccessLost) | Err(CaptureError::NoDevice) => {
                    let lost_start = *access_lost_since.get_or_insert_with(Instant::now);
                    capture.restart();
                    last_frame_t = Instant::now();
                    if lost_start.elapsed() >= Duration::from_secs(3) {
                        shared.lock().status =
                            WorkerStatus::Error("DXGI access lost (lock/UAC/display)".to_string());
                        break;
                    }
                    sleep_interruptible(stop_flag, Duration::from_millis(150));
                    continue;
                }
                Err(e) => {
                    shared.lock().status = WorkerStatus::Error(e.to_string());
                    break;
                }
            }

            let proc_t0 = Instant::now();
            let dt = proc_t0
                .duration_since(last_frame_t)
                .as_secs_f32()
                .clamp(0.001, 0.25);
            last_frame_t = proc_t0;

            let fmt = capture.format();

            if cached_prof.crop {
                if !last_crop_state || proc_t0.duration_since(last_crop_t) >= Duration::from_secs(3)
                {
                    last_crop_t = proc_t0;
                    if let Some(res) = detect_letterbox_frame(&frame, fmt) {
                        crop_bounds = (res.y0, res.y1);
                    }
                }
            } else {
                crop_bounds = (0.0, 1.0);
            }
            last_crop_state = cached_prof.crop;

            let need_zones_rebuild = match cached_geom {
                Some(ref key) => !key.matches(&cached_global),
                None => true,
            };
            if need_zones_rebuild {
                let z_params = ZonesParams::from_config(&cached_global, false, (0.0, 1.0));
                cached_zones = get_zones(&z_params);
                cached_geom = Some(GeomKey::from_global(&cached_global));
            }
            let n_zones = cached_zones.len();

            if n_zones != active_total || cached_global.rgbw_mode != active_4byte {
                active_total = n_zones;
                active_4byte = cached_global.rgbw_mode;
                header = make_adalight_header(active_total, active_4byte);
                pipeline_state.reset();
            }

            let processed = process_frame(
                &frame,
                fmt,
                crop_bounds,
                &cached_zones,
                &cached_global,
                &cached_prof,
                dt,
                ui_visible,
                &mut pipeline_state,
            );

            local_last_wire.clone_from(&processed.wire_bytes);
            {
                let mut st = shared.lock();
                st.crop_bounds = crop_bounds;
                st.capture_format = fmt;
                st.last_wire.clone_from(&processed.wire_bytes);
                if ui_visible {
                    if st.latest_rgb.len() == processed.preview_rgb.len() {
                        st.latest_rgb.copy_from_slice(&processed.preview_rgb);
                    } else {
                        st.latest_rgb = processed.preview_rgb;
                    }
                }
            }

            let mut packet = free_rx
                .try_recv()
                .unwrap_or_else(|_| Vec::with_capacity(6 + processed.wire_bytes.len()));
            fill_packet(&mut packet, &header, &processed.wire_bytes);
            if tx.try_send(packet).is_ok() {
                last_send_t = Instant::now();
            }

            busy_time += Instant::now().duration_since(proc_t0);
            fps_cnt += 1;

            update_fps_status(
                shared,
                &cur_port,
                active_4byte,
                target_fps,
                crop_bounds,
                &mut fps_cnt,
                &mut fps_t0,
                &mut busy_time,
            );
        }

        conn_alive.store(false, Ordering::Relaxed);
        let _ = tx.try_send(Vec::new());
        drop(tx);
        let _ = sender_handle.join();

        if !stop_flag.load(Ordering::Relaxed) && access_lost_since.is_some() {
            sleep_interruptible(stop_flag, Duration::from_millis(1500));
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn update_fps_status(
    shared: &Arc<Mutex<SharedState>>,
    port: &str,
    rgbw: bool,
    target_fps: u32,
    crop_bounds: (f64, f64),
    fps_cnt: &mut u32,
    fps_t0: &mut Instant,
    busy_time: &mut Duration,
) {
    let elapsed = fps_t0.elapsed().as_secs_f64();
    if elapsed < 1.0 {
        return;
    }
    let real_fps = ((*fps_cnt as f64) / elapsed).round() as u32;
    let cpu_load = busy_time.as_secs_f64() / elapsed;
    *fps_cnt = 0;
    *fps_t0 = Instant::now();
    *busy_time = Duration::ZERO;

    let crop_pct = ((crop_bounds.0 + (1.0 - crop_bounds.1)) * 100.0).round().max(0.0) as u32;
    let thresh = ((target_fps as f64) * 0.8).round() as u32;
    let overloaded = cpu_load > 0.85 && real_fps < thresh;
    let is_static = !overloaded && real_fps < thresh;

    shared.lock().status = WorkerStatus::Running {
        port: port.to_string(),
        rgbw,
        real_fps,
        target_fps,
        crop_pct,
        overloaded,
        is_static,
    };
}

fn sleep_interruptible(stop_flag: &Arc<AtomicBool>, total: Duration) {
    let start = Instant::now();
    while !stop_flag.load(Ordering::Relaxed) && start.elapsed() < total {
        let rem = total.saturating_sub(start.elapsed());
        std::thread::sleep(rem.min(Duration::from_millis(16)));
    }
}