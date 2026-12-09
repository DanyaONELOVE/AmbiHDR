//! AmbiHDR — main settings GUI (thin --ui client over IPC).

pub mod i18n;
pub mod overlay;
pub mod win32_bg;

use crate::config::{AppConfig, GlobalConfig, ProfileConfig};
use crate::ipc::IpcClient;
use crate::serial::worker::WorkerStatus;
use crate::serial::SerialPort;
use crate::ui::i18n::{is_autostart_enabled, set_autostart, tr};
use crate::ui::overlay::{create_overlay_handle, OverlayHandle, OverlaySnapshot};
use crate::ui::win32_bg::{apply_window_capture_exclusion, set_tracked_window_title};
use crate::zones::{get_zones, Zone, ZonesParams};
use eframe::egui::{self, Color32, CornerRadius, Pos2, Rect, RichText, Sense, Stroke, Vec2};
use std::time::{Duration, Instant};

const COLOR_ORDERS: [&str; 6] = ["RGB", "GRB", "BRG", "RBG", "GBR", "BGR"];
const BAUD_RATES: [u32; 6] = [115_200, 230_400, 250_000, 460_800, 500_000, 1_000_000];
const MINI_PREVIEW_W: f32 = 540.0;
const MINI_PREVIEW_H: f32 = 186.0;

#[derive(Clone, PartialEq)]
struct UiZonesKey {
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
    crop_y0: u64,
    crop_y1: u64,
}

impl UiZonesKey {
    fn new(g: &GlobalConfig, crop_bounds: (f64, f64)) -> Self {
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
            crop_y0: crop_bounds.0.to_bits(),
            crop_y1: crop_bounds.1.to_bits(),
        }
    }
}

pub struct AmbiApp {
    config: AppConfig,
    ipc: IpcClient,
    crop_bounds: (f64, f64),
    worker_status: WorkerStatus,
    overlay: OverlayHandle,

    available_ports: Vec<String>,
    leds_top_buf: String,
    leds_bot_buf: String,
    leds_side_buf: String,
    new_profile_name: String,
    saved_profiles_snapshot: Vec<(String, ProfileConfig)>,
    autostart_cached: bool,
    last_title: String,
    main_capture_initialized: bool,
    temp_status: Option<(String, Color32, Instant)>,
    mini_hover_idx: Option<usize>,

    cached_ui_zones_key: Option<UiZonesKey>,
    cached_ui_zones: Vec<Zone>,
    cached_mini_norm_rects: Vec<Rect>,
    last_overlay_pushed: Option<(usize, (f64, f64), Option<usize>)>,

    latest_rgb_scratch: Vec<[u8; 3]>,
    profile_row_rects: Vec<Rect>,
    dragging_profile_idx: Option<usize>,
    drag_target_idx: Option<usize>,
    last_ipc_poll: Instant,
    last_preview_push: Instant,
}

impl AmbiApp {
    pub fn new(cc: &eframe::CreationContext<'_>, config: AppConfig, ipc: IpcClient) -> Self {
        Self::install_windows_fonts(&cc.egui_ctx);
        Self::configure_style(&cc.egui_ctx);

        let mut ports = SerialPort::list_ports();
        let top = config.global.leds_x_top;
        let bot = config.global.leds_x_bot;
        let side = config.global.leds_y;
        let cur_port = config.global.port.clone();
        let profiles_full = config.profiles.clone();

        let total_leds = top.max(1) + bot + side.max(1) * 2;
        let initial_title = format!("AmbiHDR ({total_leds} LED)");
        set_tracked_window_title(&initial_title);

        if !ports.contains(&cur_port) {
            ports.insert(0, cur_port);
        }

        Self {
            config,
            ipc,
            crop_bounds: (0.0, 1.0),
            worker_status: WorkerStatus::Starting,
            overlay: create_overlay_handle(),
            available_ports: ports,
            leds_top_buf: top.to_string(),
            leds_bot_buf: bot.to_string(),
            leds_side_buf: side.to_string(),
            new_profile_name: String::new(),
            saved_profiles_snapshot: profiles_full,
            autostart_cached: is_autostart_enabled(),
            last_title: initial_title,
            main_capture_initialized: false,
            temp_status: None,
            mini_hover_idx: None,
            cached_ui_zones_key: None,
            cached_ui_zones: Vec::new(),
            cached_mini_norm_rects: Vec::new(),
            last_overlay_pushed: None,
            latest_rgb_scratch: Vec::new(),
            profile_row_rects: Vec::new(),
            dragging_profile_idx: None,
            drag_target_idx: None,
            last_ipc_poll: Instant::now() - Duration::from_secs(1),
            last_preview_push: Instant::now() - Duration::from_secs(1),
        }
    }

    fn install_windows_fonts(ctx: &egui::Context) {
        let mut fonts = egui::FontDefinitions::default();
        if let Ok(segoe) = std::fs::read("C:\\Windows\\Fonts\\segoeui.ttf") {
            fonts.font_data.insert(
                "segoe_ui".to_owned(),
                std::sync::Arc::new(egui::FontData::from_owned(segoe)),
            );
            if let Some(fam) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
                fam.insert(0, "segoe_ui".to_owned());
            }
        }
        if let Ok(sym) = std::fs::read("C:\\Windows\\Fonts\\seguisym.ttf") {
            fonts.font_data.insert(
                "segoe_sym".to_owned(),
                std::sync::Arc::new(egui::FontData::from_owned(sym)),
            );
            if let Some(fam) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
                fam.push("segoe_sym".to_owned());
            }
        }
        ctx.set_fonts(fonts);
    }

    fn configure_style(ctx: &egui::Context) {
        let mut style = (*ctx.style()).clone();
        style.spacing.item_spacing = Vec2::new(10.0, 6.0);
        style.spacing.slider_width = 155.0;
        style.spacing.interact_size.y = 20.0;

        let mut visuals = egui::Visuals::dark();
        visuals.window_fill = Color32::from_rgb(18, 18, 22);
        visuals.panel_fill = Color32::from_rgb(18, 18, 22);
        visuals.slider_trailing_fill = true;

        visuals.widgets.noninteractive.bg_fill = Color32::from_rgb(28, 28, 33);
        visuals.widgets.noninteractive.bg_stroke =
            Stroke::new(1.0_f32, Color32::from_rgb(46, 46, 54));
        visuals.widgets.noninteractive.fg_stroke =
            Stroke::new(1.0_f32, Color32::from_rgb(228, 228, 231));
        visuals.widgets.noninteractive.corner_radius = CornerRadius::same(6);

        visuals.widgets.inactive.bg_fill = Color32::from_rgb(22, 22, 27);
        visuals.widgets.inactive.bg_stroke =
            Stroke::new(1.0_f32, Color32::from_rgb(56, 56, 63));
        visuals.widgets.inactive.corner_radius = CornerRadius::same(5);

        visuals.widgets.hovered.bg_fill = Color32::from_rgb(39, 39, 46);
        visuals.widgets.hovered.bg_stroke =
            Stroke::new(1.0_f32, Color32::from_rgb(56, 189, 248));
        visuals.widgets.hovered.corner_radius = CornerRadius::same(5);

        visuals.widgets.active.bg_fill = Color32::from_rgb(37, 99, 235);
        visuals.widgets.active.corner_radius = CornerRadius::same(5);

        visuals.selection.bg_fill = Color32::from_rgb(37, 99, 235);
        visuals.selection.stroke = Stroke::new(1.0_f32, Color32::WHITE);

        style.visuals = visuals;
        ctx.set_style(style);

        ctx.tessellation_options_mut(|opts| {
            opts.feathering = true;
            opts.feathering_size_in_pixels = 1.0;
        });
    }

    fn set_temp_status(&mut self, msg: String, color: Color32) {
        self.temp_status = Some((msg, color, Instant::now()));
    }

    fn save_global_preserving_profiles(&mut self) {
        let mut cfg_snap = self.config.clone();
        for (saved_name, saved_prof) in &self.saved_profiles_snapshot {
            if let Some((_, cur_prof)) = cfg_snap
                .profiles
                .iter_mut()
                .find(|(n, _)| n == saved_name)
            {
                *cur_prof = saved_prof.clone();
            }
        }
        self.ipc.save_config(&cfg_snap);
        self.ipc.preview_config(&self.config);
    }

    fn save_all_including_profile(&mut self) {
        self.saved_profiles_snapshot = self.config.profiles.clone();
        self.ipc.save_config(&self.config);
    }

    fn is_active_profile_dirty(&self, active_name: &str, current: &ProfileConfig) -> bool {
        let Some((_, saved)) = self
            .saved_profiles_snapshot
            .iter()
            .find(|(n, _)| n == active_name)
        else {
            return false;
        };
        saved.dominant != current.dominant
            || saved.aces != current.aces
            || saved.crop != current.crop
            || (saved.black_level - current.black_level).abs() > 5e-4
            || (saved.hdr - current.hdr).abs() > 2e-3
            || (saved.sat - current.sat).abs() > 2e-3
            || (saved.white_gain - current.white_gain).abs() > 2e-3
            || (saved.gamma - current.gamma).abs() > 2e-3
            || (saved.smooth - current.smooth).abs() > 2e-3
    }

    fn format_status_line(
        &self,
        status: &WorkerStatus,
        lang: &str,
        hovered: Option<usize>,
        total_leds: usize,
    ) -> (String, Color32) {
        if let Some(idx) = hovered {
            let msg = if lang == "ru" {
                format!("Зона LED #{} / {}", idx + 1, total_leds)
            } else {
                format!("LED Zone #{} / {}", idx + 1, total_leds)
            };
            return (msg, Color32::from_rgb(250, 204, 21));
        }

        if let Some((ref msg, col, t0)) = self.temp_status {
            if t0.elapsed().as_secs_f32() < 2.8 {
                return (msg.clone(), col);
            }
        }

        match status {
            WorkerStatus::Starting => (
                tr(lang, "status_starting").to_string(),
                Color32::from_rgb(74, 222, 128),
            ),
            WorkerStatus::Error(err) => {
                let prefix = if lang == "ru" { "Ошибка" } else { "Error" };
                (format!("{prefix}: {err}"), Color32::from_rgb(248, 113, 113))
            }
            WorkerStatus::Running {
                port,
                rgbw,
                real_fps,
                target_fps,
                crop_pct,
                overloaded,
                is_static,
            } => {
                let mode = if *rgbw { "RGBW" } else { "RGB" };
                let crop_tag = if *crop_pct >= 2 {
                    if lang == "ru" {
                        format!(" | Полосы: -{crop_pct}%")
                    } else {
                        format!(" | Bars: -{crop_pct}%")
                    }
                } else {
                    String::new()
                };

                if *overloaded {
                    let msg = if lang == "ru" {
                        format!("Перегрузка CPU: {real_fps}/{target_fps} FPS (снизьте FPS)")
                    } else {
                        format!("CPU Overload: {real_fps}/{target_fps} FPS (lower FPS)")
                    };
                    (msg, Color32::from_rgb(250, 204, 21))
                } else if *is_static {
                    let msg = if lang == "ru" {
                        format!("Работает -> {port} [{mode}] (Статика: {real_fps} FPS{crop_tag})")
                    } else {
                        format!("Running -> {port} [{mode}] (Static: {real_fps} FPS{crop_tag})")
                    };
                    (msg, Color32::from_rgb(74, 222, 128))
                } else {
                    let msg = if lang == "ru" {
                        format!("Работает -> {port} [{mode}] ({real_fps}/{target_fps} FPS{crop_tag})")
                    } else {
                        format!("Running -> {port} [{mode}] ({real_fps}/{target_fps} FPS{crop_tag})")
                    };
                    (msg, Color32::from_rgb(74, 222, 128))
                }
            }
        }
    }
}

fn slider_committed(resp: &egui::Response) -> bool {
    resp.drag_stopped() || resp.lost_focus() || (resp.changed() && !resp.dragged())
}

fn fit_slider_width(ui: &mut egui::Ui, value_reserve: f32) {
    ui.spacing_mut().slider_width = (ui.available_width() - value_reserve.max(54.0)).max(36.0);
}

fn info_badge(ui: &mut egui::Ui, tip: &str) {
    let resp = ui.add(
        egui::Label::new(
            RichText::new("[?]")
                .color(Color32::from_rgb(56, 189, 248))
                .size(12.0),
        )
        .sense(Sense::hover()),
    );
    resp.on_hover_cursor(egui::CursorIcon::Help)
        .on_hover_text(tip);
}

fn card_frame() -> egui::Frame {
    egui::Frame::NONE
        .fill(Color32::from_rgb(30, 30, 35))
        .stroke(Stroke::new(1.0_f32, Color32::from_rgb(52, 52, 60)))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(egui::Margin::symmetric(10, 8))
}

fn section_frame() -> egui::Frame {
    egui::Frame::NONE
        .fill(Color32::from_rgb(23, 23, 27))
        .stroke(Stroke::new(1.0_f32, Color32::from_rgb(44, 44, 52)))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(egui::Margin::symmetric(14, 12))
}

fn full_card<R>(ui: &mut egui::Ui, min_h: f32, add_contents: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let outer_w = ui.available_width();
    let frame = card_frame();
    let margin_x = frame.inner_margin.left as f32 + frame.inner_margin.right as f32 + 2.0;
    let inner_w = (outer_w - margin_x).max(40.0);
    frame
        .show(ui, |ui| {
            ui.set_width(inner_w);
            ui.set_max_width(inner_w);
            if min_h > 0.0 {
                ui.set_min_height(min_h);
            }
            add_contents(ui)
        })
        .inner
}

fn padded_header_body(
    ui: &mut egui::Ui,
    target_right_x: f32,
    add_contents: impl FnOnce(&mut egui::Ui, f32),
) {
    let left_x = ui.cursor().min.x;
    let target_w = (target_right_x - left_x).max(320.0);
    ui.allocate_ui_with_layout(
        Vec2::new(target_w, 0.0),
        egui::Layout::top_down(egui::Align::Min),
        |ui| {
            ui.set_width(target_w);
            ui.set_max_width(target_w);
            add_contents(ui, target_w);
        },
    );
}

fn grid_row<const N: usize>(
    ui: &mut egui::Ui,
    total_w: f32,
    gap: f32,
    mut draw_col: impl FnMut(&mut egui::Ui, usize, f32),
) {
    let actual_gap = if N > 1 { gap.max(8.0) } else { 0.0 };
    let col_w = ((total_w - actual_gap * (N as f32 - 1.0)) / (N as f32)).floor();
    let start_pos = ui.cursor().min;
    let mut max_bottom = start_pos.y;

    for i in 0..N {
        let x = start_pos.x + (i as f32) * (col_w + actual_gap);
        let col_rect = Rect::from_min_size(Pos2::new(x, start_pos.y), Vec2::new(col_w, 0.0));
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(col_rect)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        child.set_width(col_w);
        child.set_max_width(col_w);
        draw_col(&mut child, i, col_w);
        max_bottom = max_bottom.max(child.min_rect().max.y);
    }

    let used_h = (max_bottom - start_pos.y).max(0.0);
    ui.allocate_rect(
        Rect::from_min_size(start_pos, Vec2::new(total_w, used_h)),
        Sense::hover(),
    );
}

fn corner_selector_tile(
    ui: &mut egui::Ui,
    selected: bool,
    code: &str,
    label: &str,
    width: f32,
) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 24.0), Sense::click());
    let bg = if selected {
        Color32::from_rgb(37, 99, 235)
    } else if resp.hovered() {
        Color32::from_rgb(42, 42, 50)
    } else {
        Color32::from_rgb(22, 22, 27)
    };
    let border = if selected {
        Color32::from_rgb(96, 165, 250)
    } else {
        Color32::from_rgb(56, 56, 63)
    };

    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(4), bg);
    p.rect_stroke(
        rect,
        CornerRadius::same(4),
        Stroke::new(1.0_f32, border),
        egui::StrokeKind::Inside,
    );

    let icon_rect = Rect::from_min_size(
        Pos2::new(rect.min.x + 8.0, rect.center().y - 5.5),
        Vec2::new(16.0, 11.0),
    );
    p.rect_stroke(
        icon_rect,
        CornerRadius::same(1),
        Stroke::new(1.0_f32, Color32::from_rgb(160, 160, 170)),
        egui::StrokeKind::Inside,
    );
    let dot_pos = match code {
        "TL" => icon_rect.min + Vec2::new(2.5, 2.5),
        "TR" => Pos2::new(icon_rect.max.x - 2.5, icon_rect.min.y + 2.5),
        "BL" => Pos2::new(icon_rect.min.x + 2.5, icon_rect.max.y - 2.5),
        _ => icon_rect.max - Vec2::new(2.5, 2.5),
    };
    p.circle_filled(
        dot_pos,
        2.6,
        if selected {
            Color32::from_rgb(74, 222, 128)
        } else {
            Color32::from_rgb(56, 189, 248)
        },
    );

    p.text(
        Pos2::new(icon_rect.max.x + 7.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        egui::FontId::proportional(12.0),
        if selected {
            Color32::WHITE
        } else {
            Color32::from_rgb(215, 215, 222)
        },
    );

    resp.clicked()
}

impl eframe::App for AmbiApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let minimized = ctx.input(|i| i.viewport().minimized.unwrap_or(false));
        let poll_interval = if minimized {
            Duration::from_millis(500)
        } else {
            Duration::from_millis(45)
        };

        if self.last_ipc_poll.elapsed() >= poll_interval {
            self.last_ipc_poll = Instant::now();
            if let Some(snap) = self.ipc.fetch_state(!minimized) {
                self.crop_bounds = snap.crop_bounds;
                self.worker_status = WorkerStatus::from(snap.status);
                if !minimized {
                    if self.latest_rgb_scratch.len() == snap.latest_rgb.len() {
                        self.latest_rgb_scratch.copy_from_slice(&snap.latest_rgb);
                    } else {
                        self.latest_rgb_scratch = snap.latest_rgb;
                    }
                }
                if snap.config.active_profile != self.config.active_profile
                    && self
                        .config
                        .profiles
                        .iter()
                        .any(|(n, _)| n == &snap.config.active_profile)
                {
                    self.config.active_profile = snap.config.active_profile.clone();
                    let msg = if self.config.lang == "ru" {
                        format!("Активен профиль «{}»", self.config.active_profile)
                    } else {
                        format!("Active profile «{}»", self.config.active_profile)
                    };
                    self.set_temp_status(msg, Color32::from_rgb(56, 189, 248));
                }
            }
        }

        if minimized {
            ctx.request_repaint_after(Duration::from_millis(600));
            return;
        }

        let mut cfg = self.config.clone();
        let crop_bounds = self.crop_bounds;
        let worker_status = self.worker_status.clone();

        let mut cfg_modified = false;
        let mut global_changed = false;

        let lang = cfg.lang.clone();
        let total_leds = (cfg.global.leds_x_top.max(1)
            + cfg.global.leds_x_bot
            + cfg.global.leds_y.max(1) * 2) as usize;

        let title = format!("AmbiHDR ({total_leds} LED)");
        if self.last_title != title {
            self.last_title = title.clone();
            set_tracked_window_title(&title);
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title));
        }

        if cfg.profiles.is_empty() {
            cfg.profiles
                .push(("Universal".to_string(), ProfileConfig::default()));
            cfg.active_profile = "Universal".to_string();
            cfg_modified = true;
        }
        let active_idx = cfg
            .profiles
            .iter()
            .position(|(n, _)| n == &cfg.active_profile)
            .unwrap_or(0);

        if !self.main_capture_initialized
            && apply_window_capture_exclusion(&self.last_title, false)
        {
            self.main_capture_initialized = true;
        }

        let z_key = UiZonesKey::new(&cfg.global, crop_bounds);
        let mut zones_rebuilt = false;
        if self.cached_ui_zones_key.as_ref() != Some(&z_key) {
            let z_params = ZonesParams::from_config(&cfg.global, true, crop_bounds);
            self.cached_ui_zones = get_zones(&z_params);
            self.cached_mini_norm_rects.clear();
            self.cached_mini_norm_rects
                .extend(self.cached_ui_zones.iter().map(|z| {
                    Rect::from_min_max(
                        Pos2::new((z[0] as f32) * MINI_PREVIEW_W, (z[1] as f32) * MINI_PREVIEW_H),
                        Pos2::new((z[2] as f32) * MINI_PREVIEW_W, (z[3] as f32) * MINI_PREVIEW_H),
                    )
                }));
            self.cached_ui_zones_key = Some(z_key);
            zones_rebuilt = true;
        }

        let screen_hover = self.overlay.current_screen_hover();
        let hovered_idx = self.mini_hover_idx.or(screen_hover);

        if self.overlay.is_visible() {
            let overlay_sig = (self.cached_ui_zones.len(), crop_bounds, hovered_idx);
            if zones_rebuilt || self.last_overlay_pushed != Some(overlay_sig) {
                self.last_overlay_pushed = Some(overlay_sig);
                self.overlay.update(OverlaySnapshot {
                    zones: self.cached_ui_zones.clone(),
                    crop_bounds,
                    hovered_idx,
                    hide_capture: true,
                });
            }
        } else {
            self.last_overlay_pushed = None;
        }

        let mut save_profile_now = false;

        egui::CentralPanel::default()
            .frame(
                egui::Frame::central_panel(&ctx.style())
                    .inner_margin(egui::Margin::symmetric(12, 8)),
            )
            .show(ctx, |ui| {
                let (status_text, status_color) =
                    self.format_status_line(&worker_status, &lang, hovered_idx, total_leds);
                ui.vertical_centered(|ui| {
                    ui.label(
                        RichText::new(status_text)
                            .color(status_color)
                            .strong()
                            .size(13.5),
                    );
                });

                ui.add_space(4.0);

                let cw = MINI_PREVIEW_W;
                let ch = MINI_PREVIEW_H;
                let corner = cfg.global.start_corner.as_str();
                let start_txt = tr(
                    &lang,
                    if cfg.global.clockwise {
                        "start_cw"
                    } else {
                        "start_ccw"
                    },
                );
                let is_left = matches!(corner, "TL" | "BL");
                let is_top = matches!(corner, "TL" | "TR");

                ui.horizontal(|ui| {
                    let side_w = ((ui.available_width() - cw) * 0.5).max(86.0);
                    ui.allocate_ui_with_layout(
                        Vec2::new(side_w, ch),
                        egui::Layout::right_to_left(if is_top {
                            egui::Align::Min
                        } else {
                            egui::Align::Max
                        }),
                        |ui| {
                            if is_left {
                                ui.add_space(6.0);
                                ui.label(
                                    RichText::new(format!("{start_txt} →"))
                                        .color(Color32::from_rgb(74, 222, 128))
                                        .strong()
                                        .size(11.5),
                                );
                            }
                        },
                    );

                    let (rect, response) =
                        ui.allocate_exact_size(Vec2::new(cw, ch), Sense::hover());
                    let painter = ui.painter_at(rect);
                    painter.rect_filled(rect, CornerRadius::same(4), Color32::from_rgb(9, 9, 11));
                    painter.rect_stroke(
                        rect,
                        CornerRadius::same(4),
                        Stroke::new(1.0_f32, Color32::from_rgb(63, 63, 70)),
                        egui::StrokeKind::Inside,
                    );

                    let mut new_mini_hover = None;
                    let rel_pointer = response.hover_pos().map(|p| p - rect.min.to_vec2());
                    let origin_vec = rect.min.to_vec2();

                    for (idx, local_z) in self.cached_mini_norm_rects.iter().enumerate() {
                        if let Some(rp) = rel_pointer {
                            if local_z.contains(rp) {
                                new_mini_hover = Some(idx);
                            }
                        }

                        let raw_rect = local_z.translate(origin_vec);
                        let z_rect = Rect::from_min_max(
                            Pos2::new(raw_rect.min.x.round(), raw_rect.min.y.round()),
                            Pos2::new(raw_rect.max.x.round(), raw_rect.max.y.round()),
                        );
                        let is_hovered = hovered_idx == Some(idx);
                        let fill = if is_hovered {
                            Color32::from_rgb(250, 204, 21)
                        } else if let Some(&[r, g, b]) = self.latest_rgb_scratch.get(idx) {
                            Color32::from_rgb(r, g, b)
                        } else {
                            Color32::BLACK
                        };

                        painter.rect_filled(z_rect, CornerRadius::ZERO, fill);

                        let stroke_col = if is_hovered || idx == 0 {
                            Color32::WHITE
                        } else if idx == 1 {
                            Color32::from_rgb(56, 189, 248)
                        } else {
                            Color32::from_rgb(12, 12, 15)
                        };
                        painter.rect_stroke(
                            z_rect,
                            CornerRadius::ZERO,
                            Stroke::new(1.0_f32, stroke_col),
                            egui::StrokeKind::Inside,
                        );
                    }
                    self.mini_hover_idx = new_mini_hover;

                    ui.allocate_ui_with_layout(
                        Vec2::new(side_w, ch),
                        egui::Layout::left_to_right(if is_top {
                            egui::Align::Min
                        } else {
                            egui::Align::Max
                        }),
                        |ui| {
                            if !is_left {
                                ui.add_space(6.0);
                                ui.label(
                                    RichText::new(format!("← {start_txt}"))
                                        .color(Color32::from_rgb(74, 222, 128))
                                        .strong()
                                        .size(11.5),
                                );
                            }
                        },
                    );
                });

                ui.add_space(6.0);

                egui::ScrollArea::vertical().show(ui, |ui| {
                    let content_w = (ui.available_width() - 14.0).max(400.0);
                    ui.allocate_ui_with_layout(
                        Vec2::new(content_w, 0.0),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            ui.set_width(content_w);
                            let content_left_x = ui.cursor().min.x;

                            let sec_gap = 14.0_f32;
                            let sec_usable_w = (content_w - 28.0 - sec_gap * 2.0 - 20.0).max(360.0);
                            let col1_w = (sec_usable_w * 0.41).floor();
                            let col2_w = (sec_usable_w * 0.33).floor();
                            let col3_w = (sec_usable_w - col1_w - col2_w).floor().max(150.0);
                            let cards_right_x = content_left_x
                                + 14.0
                                + col1_w
                                + 10.0
                                + sec_gap
                                + 10.0
                                + col2_w
                                + 10.0
                                + sec_gap
                                + 10.0
                                + col3_w;

                            // ── SECTION 1: CONNECTION AND STREAM ─────────────────────
                            egui::CollapsingHeader::new(
                                RichText::new(tr(&lang, "sec_conn")).strong().size(12.0),
                            )
                            .id_salt("sec_conn_header")
                            .default_open(false)
                            .show(ui, |ui| {
                                padded_header_body(ui, cards_right_x, |ui, row_w| {
                                    grid_row::<3>(ui, row_w, 8.0, |ui, idx, _cw| match idx {
                                        0 => {
                                            full_card(ui, 46.0, |ui| {
                                                ui.horizontal(|ui| {
                                                    ui.label(tr(&lang, "lbl_com"));
                                                    egui::ComboBox::from_id_salt("com_port_combo")
                                                        .selected_text(&cfg.global.port)
                                                        .width(
                                                            (ui.available_width() - 34.0).max(70.0),
                                                        )
                                                        .show_ui(ui, |ui| {
                                                            for p in &self.available_ports {
                                                                if ui
                                                                    .selectable_value(
                                                                        &mut cfg.global.port,
                                                                        p.clone(),
                                                                        p,
                                                                    )
                                                                    .changed()
                                                                {
                                                                    global_changed = true;
                                                                }
                                                            }
                                                        });
                                                    if ui
                                                        .button("↻")
                                                        .on_hover_text(tr(&lang, "btn_refresh"))
                                                        .clicked()
                                                    {
                                                        let mut ports = SerialPort::list_ports();
                                                        if !ports.contains(&cfg.global.port) {
                                                            ports
                                                                .insert(0, cfg.global.port.clone());
                                                        }
                                                        self.available_ports = ports;
                                                    }
                                                });
                                                ui.label(
                                                    RichText::new(tr(&lang, "hint_com"))
                                                        .size(10.5)
                                                        .color(Color32::from_rgb(130, 130, 140)),
                                                );
                                            });
                                        }
                                        1 => {
                                            full_card(ui, 46.0, |ui| {
                                                ui.horizontal(|ui| {
                                                    ui.label(tr(&lang, "lbl_baud"));
                                                    egui::ComboBox::from_id_salt("baud_combo")
                                                        .selected_text(cfg.global.baud.to_string())
                                                        .width(ui.available_width().max(84.0))
                                                        .show_ui(ui, |ui| {
                                                            for &b in &BAUD_RATES {
                                                                if ui
                                                                    .selectable_value(
                                                                        &mut cfg.global.baud,
                                                                        b,
                                                                        b.to_string(),
                                                                    )
                                                                    .changed()
                                                                {
                                                                    global_changed = true;
                                                                }
                                                            }
                                                        });
                                                });
                                                ui.label(
                                                    RichText::new(tr(&lang, "hint_baud"))
                                                        .size(10.5)
                                                        .color(Color32::from_rgb(130, 130, 140)),
                                                );
                                            });
                                        }
                                        _ => {
                                            full_card(ui, 46.0, |ui| {
                                                ui.horizontal(|ui| {
                                                    ui.label(tr(&lang, "lbl_order"));
                                                    egui::ComboBox::from_id_salt("order_combo")
                                                        .selected_text(&cfg.global.color_order)
                                                        .width(ui.available_width().max(68.0))
                                                        .show_ui(ui, |ui| {
                                                            for &ord in &COLOR_ORDERS {
                                                                if ui
                                                                    .selectable_value(
                                                                        &mut cfg.global.color_order,
                                                                        ord.to_string(),
                                                                        ord,
                                                                    )
                                                                    .changed()
                                                                {
                                                                    global_changed = true;
                                                                }
                                                            }
                                                        });
                                                });
                                                ui.label(
                                                    RichText::new(tr(&lang, "hint_order"))
                                                        .size(10.5)
                                                        .color(Color32::from_rgb(130, 130, 140)),
                                                );
                                            });
                                        }
                                    });

                                    ui.add_space(6.0);

                                    grid_row::<2>(ui, row_w, 8.0, |ui, idx, _cw| match idx {
                                        0 => {
                                            full_card(ui, 46.0, |ui| {
                                                ui.label(tr(&lang, "lbl_fps"));
                                                fit_slider_width(ui, 54.0);
                                                let mut fps_i32 = cfg.global.fps as i32;
                                                let resp = ui.add(
                                                    egui::Slider::new(&mut fps_i32, 30..=120)
                                                        .step_by(5.0),
                                                );
                                                if resp.changed() {
                                                    cfg.global.fps = fps_i32 as u32;
                                                    cfg_modified = true;
                                                }
                                                if slider_committed(&resp) {
                                                    global_changed = true;
                                                }
                                            });
                                        }
                                        _ => {
                                            full_card(ui, 46.0, |ui| {
                                                if ui
                                                    .checkbox(
                                                        &mut cfg.global.rgbw_mode,
                                                        tr(&lang, "chk_rgbw"),
                                                    )
                                                    .changed()
                                                {
                                                    cfg.global.rgbw_4byte = cfg.global.rgbw_mode;
                                                    global_changed = true;
                                                }
                                                ui.label(
                                                    RichText::new(tr(&lang, "hint_rgbw"))
                                                        .size(10.5)
                                                        .color(Color32::from_rgb(130, 130, 140)),
                                                );
                                            });
                                        }
                                    });

                                    ui.add_space(6.0);

                                    grid_row::<1>(ui, row_w, 0.0, |ui, _idx, _cw| {
                                        full_card(ui, 0.0, |ui| {
                                            ui.horizontal(|ui| {
                                                ui.label(
                                                    RichText::new(tr(&lang, "sec_rgb_bal"))
                                                        .strong(),
                                                );
                                                info_badge(ui, tr(&lang, "tip_rgb_bal"));
                                            });
                                            ui.add_space(2.0);
                                            let inner_w = ui.available_width();
                                            grid_row::<3>(ui, inner_w, 10.0, |ui, c_idx, _w| {
                                                match c_idx {
                                                    0 => {
                                                        ui.horizontal(|ui| {
                                                            ui.colored_label(
                                                                Color32::from_rgb(248, 113, 113),
                                                                "R:",
                                                            );
                                                            fit_slider_width(ui, 54.0);
                                                            let r = ui.add(
                                                                egui::Slider::new(
                                                                    &mut cfg.global.rgb_bal_r,
                                                                    0.4..=1.0,
                                                                )
                                                                .step_by(0.05)
                                                                .fixed_decimals(2),
                                                            );
                                                            if r.changed() {
                                                                cfg_modified = true;
                                                            }
                                                            if slider_committed(&r) {
                                                                global_changed = true;
                                                            }
                                                        });
                                                    }
                                                    1 => {
                                                        ui.horizontal(|ui| {
                                                            ui.colored_label(
                                                                Color32::from_rgb(74, 222, 128),
                                                                "G:",
                                                            );
                                                            fit_slider_width(ui, 54.0);
                                                            let r = ui.add(
                                                                egui::Slider::new(
                                                                    &mut cfg.global.rgb_bal_g,
                                                                    0.4..=1.0,
                                                                )
                                                                .step_by(0.05)
                                                                .fixed_decimals(2),
                                                            );
                                                            if r.changed() {
                                                                cfg_modified = true;
                                                            }
                                                            if slider_committed(&r) {
                                                                global_changed = true;
                                                            }
                                                        });
                                                    }
                                                    _ => {
                                                        ui.horizontal(|ui| {
                                                            ui.colored_label(
                                                                Color32::from_rgb(96, 165, 250),
                                                                "B:",
                                                            );
                                                            fit_slider_width(ui, 54.0);
                                                            let r = ui.add(
                                                                egui::Slider::new(
                                                                    &mut cfg.global.rgb_bal_b,
                                                                    0.4..=1.0,
                                                                )
                                                                .step_by(0.05)
                                                                .fixed_decimals(2),
                                                            );
                                                            if r.changed() {
                                                                cfg_modified = true;
                                                            }
                                                            if slider_committed(&r) {
                                                                global_changed = true;
                                                            }
                                                        });
                                                    }
                                                }
                                            });
                                        });
                                    });
                                });
                            });

                            ui.add_space(5.0);

                            // ── SECTION 2: GEOMETRY AND STRIP ─────────────────────────
                            egui::CollapsingHeader::new(
                                RichText::new(tr(&lang, "sec_geom")).strong().size(12.0),
                            )
                            .id_salt("sec_geom_header")
                            .default_open(false)
                            .show(ui, |ui| {
                                padded_header_body(ui, cards_right_x, |ui, row_w| {
                                    grid_row::<4>(ui, row_w, 8.0, |ui, idx, _cw| match idx {
                                        0 => {
                                            full_card(ui, 48.0, |ui| {
                                                ui.label(tr(&lang, "lbl_leds"));
                                                ui.horizontal(|ui| {
                                                    let r_t = ui.add(
                                                        egui::TextEdit::singleline(
                                                            &mut self.leds_top_buf,
                                                        )
                                                        .desired_width(24.0),
                                                    );
                                                    ui.label("/");
                                                    let r_b = ui.add(
                                                        egui::TextEdit::singleline(
                                                            &mut self.leds_bot_buf,
                                                        )
                                                        .desired_width(24.0),
                                                    );
                                                    ui.label("×");
                                                    let r_s = ui.add(
                                                        egui::TextEdit::singleline(
                                                            &mut self.leds_side_buf,
                                                        )
                                                        .desired_width(24.0),
                                                    );
                                                    let enter_leds = (r_t.lost_focus()
                                                        || r_b.lost_focus()
                                                        || r_s.lost_focus())
                                                        && ui.input(|i| {
                                                            i.key_pressed(egui::Key::Enter)
                                                        });
                                                    if ui.button("OK").clicked() || enter_leds {
                                                        let t = self
                                                            .leds_top_buf
                                                            .trim()
                                                            .parse::<u32>()
                                                            .unwrap_or(cfg.global.leds_x_top)
                                                            .clamp(2, 200);
                                                        let b = self
                                                            .leds_bot_buf
                                                            .trim()
                                                            .parse::<u32>()
                                                            .unwrap_or(cfg.global.leds_x_bot)
                                                            .clamp(0, 200);
                                                        let s = self
                                                            .leds_side_buf
                                                            .trim()
                                                            .parse::<u32>()
                                                            .unwrap_or(cfg.global.leds_y)
                                                            .clamp(2, 200);
                                                        cfg.global.leds_x_top = t;
                                                        cfg.global.leds_x_bot = b;
                                                        cfg.global.leds_y = s;
                                                        self.leds_top_buf = t.to_string();
                                                        self.leds_bot_buf = b.to_string();
                                                        self.leds_side_buf = s.to_string();
                                                        global_changed = true;
                                                    }
                                                });
                                            });
                                        }
                                        1 => {
                                            full_card(ui, 48.0, |ui| {
                                                ui.label(tr(&lang, "lbl_gap_x"));
                                                fit_slider_width(ui, 54.0);
                                                let r = ui.add(
                                                    egui::Slider::new(
                                                        &mut cfg.global.gap_x,
                                                        0.0..=5.0,
                                                    )
                                                    .step_by(0.1)
                                                    .fixed_decimals(1),
                                                );
                                                if r.changed() {
                                                    cfg_modified = true;
                                                }
                                                if slider_committed(&r) {
                                                    global_changed = true;
                                                }
                                            });
                                        }
                                        2 => {
                                            full_card(ui, 48.0, |ui| {
                                                ui.label(tr(&lang, "lbl_gap_yt"));
                                                fit_slider_width(ui, 54.0);
                                                let r = ui.add(
                                                    egui::Slider::new(
                                                        &mut cfg.global.gap_y_top,
                                                        0.0..=5.0,
                                                    )
                                                    .step_by(0.1)
                                                    .fixed_decimals(1),
                                                );
                                                if r.changed() {
                                                    cfg_modified = true;
                                                }
                                                if slider_committed(&r) {
                                                    global_changed = true;
                                                }
                                            });
                                        }
                                        _ => {
                                            full_card(ui, 48.0, |ui| {
                                                ui.label(tr(&lang, "lbl_gap_yb"));
                                                fit_slider_width(ui, 54.0);
                                                let r = ui.add(
                                                    egui::Slider::new(
                                                        &mut cfg.global.gap_y_bot,
                                                        0.0..=5.0,
                                                    )
                                                    .step_by(0.1)
                                                    .fixed_decimals(1),
                                                );
                                                if r.changed() {
                                                    cfg_modified = true;
                                                }
                                                if slider_committed(&r) {
                                                    global_changed = true;
                                                }
                                            });
                                        }
                                    });

                                    ui.add_space(6.0);

                                    grid_row::<4>(ui, row_w, 8.0, |ui, idx, _cw| match idx {
                                        0 => {
                                            full_card(ui, 60.0, |ui| {
                                                ui.label(tr(&lang, "lbl_dir"));
                                                if ui
                                                    .radio_value(
                                                        &mut cfg.global.clockwise,
                                                        false,
                                                        tr(&lang, "rad_ccw"),
                                                    )
                                                    .changed()
                                                {
                                                    global_changed = true;
                                                }
                                                if ui
                                                    .radio_value(
                                                        &mut cfg.global.clockwise,
                                                        true,
                                                        tr(&lang, "rad_cw"),
                                                    )
                                                    .changed()
                                                {
                                                    global_changed = true;
                                                }
                                            });
                                        }
                                        1 => {
                                            full_card(ui, 60.0, |ui| {
                                                ui.label(tr(&lang, "lbl_depth_x"));
                                                fit_slider_width(ui, 56.0);
                                                let r = ui.add(
                                                    egui::Slider::new(
                                                        &mut cfg.global.depth_x,
                                                        0.01..=0.30,
                                                    )
                                                    .step_by(0.01)
                                                    .fixed_decimals(2),
                                                );
                                                if r.changed() {
                                                    cfg_modified = true;
                                                }
                                                if slider_committed(&r) {
                                                    global_changed = true;
                                                }
                                            });
                                        }
                                        2 => {
                                            full_card(ui, 60.0, |ui| {
                                                ui.label(tr(&lang, "lbl_depth_y"));
                                                fit_slider_width(ui, 56.0);
                                                let r = ui.add(
                                                    egui::Slider::new(
                                                        &mut cfg.global.depth_y,
                                                        0.01..=0.30,
                                                    )
                                                    .step_by(0.01)
                                                    .fixed_decimals(2),
                                                );
                                                if r.changed() {
                                                    cfg_modified = true;
                                                }
                                                if slider_committed(&r) {
                                                    global_changed = true;
                                                }
                                            });
                                        }
                                        _ => {
                                            full_card(ui, 60.0, |ui| {
                                                ui.label(tr(&lang, "lbl_gap_bot"));
                                                fit_slider_width(ui, 54.0);
                                                let r = ui.add(
                                                    egui::Slider::new(
                                                        &mut cfg.global.gap_bot_center,
                                                        0.0..=25.0,
                                                    )
                                                    .step_by(0.5)
                                                    .fixed_decimals(1),
                                                );
                                                if r.changed() {
                                                    cfg_modified = true;
                                                }
                                                if slider_committed(&r) {
                                                    global_changed = true;
                                                }
                                            });
                                        }
                                    });

                                    ui.add_space(6.0);

                                    grid_row::<2>(ui, row_w, 8.0, |ui, idx, _col_w| match idx {
                                        0 => {
                                            full_card(ui, 74.0, |ui| {
                                                ui.label(tr(&lang, "lbl_corner"));
                                                ui.add_space(4.0);
                                                let tile_w = ((ui.available_width() - 10.0) * 0.5)
                                                    .max(110.0);
                                                ui.horizontal(|ui| {
                                                    for (code, key) in
                                                        [("TL", "corner_TL"), ("TR", "corner_TR")]
                                                    {
                                                        if corner_selector_tile(
                                                            ui,
                                                            cfg.global.start_corner == code,
                                                            code,
                                                            tr(&lang, key),
                                                            tile_w,
                                                        ) {
                                                            cfg.global.start_corner =
                                                                code.to_string();
                                                            global_changed = true;
                                                        }
                                                    }
                                                });
                                                ui.horizontal(|ui| {
                                                    for (code, key) in
                                                        [("BL", "corner_BL"), ("BR", "corner_BR")]
                                                    {
                                                        if corner_selector_tile(
                                                            ui,
                                                            cfg.global.start_corner == code,
                                                            code,
                                                            tr(&lang, key),
                                                            tile_w,
                                                        ) {
                                                            cfg.global.start_corner =
                                                                code.to_string();
                                                            global_changed = true;
                                                        }
                                                    }
                                                });
                                            });
                                        }
                                        _ => {
                                            full_card(ui, 74.0, |ui| {
                                                let ov_open = self.overlay.is_visible();
                                                let btn_txt = tr(
                                                    &lang,
                                                    if ov_open {
                                                        "btn_ov_hide"
                                                    } else {
                                                        "btn_ov_show"
                                                    },
                                                );
                                                let btn = egui::Button::new(
                                                    RichText::new(btn_txt)
                                                        .color(Color32::WHITE)
                                                        .strong(),
                                                )
                                                .fill(if ov_open {
                                                    Color32::from_rgb(220, 38, 38)
                                                } else {
                                                    Color32::from_rgb(37, 99, 235)
                                                })
                                                .min_size(Vec2::new(ui.available_width(), 58.0));

                                                ui.vertical_centered_justified(|ui| {
                                                    if ui.add(btn).clicked() {
                                                        self.overlay.toggle(OverlaySnapshot {
                                                            zones: self.cached_ui_zones.clone(),
                                                            crop_bounds,
                                                            hovered_idx,
                                                            hide_capture: true,
                                                        });
                                                    }
                                                });
                                            });
                                        }
                                    });
                                });
                            });

                            ui.add_space(8.0);

                            // ── BOTTOM PANEL: PIPELINE (41%) | PROFILES (33%) | OPTIONS (26%) ──
                            section_frame().show(ui, |ui| {
                                ui.horizontal_top(|ui| {
                                    // Column 1: PIPELINE
                                    ui.allocate_ui_with_layout(
                                        Vec2::new(col1_w, 0.0),
                                        egui::Layout::top_down(egui::Align::Min),
                                        |ui| {
                                            ui.set_width(col1_w);
                                            let prof = &mut cfg.profiles[active_idx].1;
                                            full_card(ui, 0.0, |ui| {
                                                ui.horizontal(|ui| {
                                                    ui.label(
                                                        RichText::new(tr(&lang, "pipe_1_title"))
                                                            .strong(),
                                                    );
                                                    info_badge(ui, tr(&lang, "pipe_1_tip"));
                                                });
                                                if ui
                                                    .radio_value(
                                                        &mut prof.dominant,
                                                        false,
                                                        tr(&lang, "pipe_1_avg"),
                                                    )
                                                    .changed()
                                                {
                                                    cfg_modified = true;
                                                }
                                                if ui
                                                    .radio_value(
                                                        &mut prof.dominant,
                                                        true,
                                                        tr(&lang, "pipe_1_dom"),
                                                    )
                                                    .changed()
                                                {
                                                    cfg_modified = true;
                                                }
                                            });

                                            ui.vertical_centered(|ui| {
                                                ui.label(
                                                    RichText::new("↓")
                                                        .color(Color32::from_rgb(56, 189, 248))
                                                        .strong()
                                                        .size(13.0),
                                                );
                                            });

                                            full_card(ui, 0.0, |ui| {
                                                ui.horizontal(|ui| {
                                                    ui.label(tr(&lang, "pipe_2_black"));
                                                    info_badge(ui, tr(&lang, "pipe_2_black_tip"));
                                                });
                                                fit_slider_width(ui, 54.0);
                                                let mut black_pct =
                                                    ((prof.black_level * 1000.0).round() / 10.0)
                                                        .clamp(0.0, 10.0);
                                                if ui
                                                    .add(
                                                        egui::Slider::new(
                                                            &mut black_pct,
                                                            0.0..=10.0,
                                                        )
                                                        .step_by(0.1)
                                                        .fixed_decimals(1)
                                                        .suffix("%"),
                                                    )
                                                    .changed()
                                                {
                                                    let new_val =
                                                        (black_pct / 100.0 * 1000.0).round() / 1000.0;
                                                    if (new_val - prof.black_level).abs() > 1e-5 {
                                                        prof.black_level = new_val;
                                                        cfg_modified = true;
                                                    }
                                                }

                                                ui.add_space(4.0);
                                                ui.horizontal(|ui| {
                                                    ui.label(tr(&lang, "pipe_2_title"));
                                                    info_badge(ui, tr(&lang, "pipe_2_tip"));
                                                });
                                                fit_slider_width(ui, 46.0);
                                                if ui
                                                    .add(
                                                        egui::Slider::new(&mut prof.hdr, 0.3..=1.8)
                                                            .step_by(0.1)
                                                            .fixed_decimals(1),
                                                    )
                                                    .changed()
                                                {
                                                    cfg_modified = true;
                                                }
                                            });

                                            ui.vertical_centered(|ui| {
                                                ui.label(
                                                    RichText::new("↓")
                                                        .color(Color32::from_rgb(56, 189, 248))
                                                        .strong()
                                                        .size(13.0),
                                                );
                                            });

                                            full_card(ui, 0.0, |ui| {
                                                ui.horizontal(|ui| {
                                                    ui.label(tr(&lang, "pipe_3_title"));
                                                    info_badge(ui, tr(&lang, "pipe_3_tip"));
                                                });
                                                ui.horizontal(|ui| {
                                                    if ui
                                                        .radio_value(
                                                            &mut prof.aces,
                                                            false,
                                                            tr(&lang, "pipe_3_lin"),
                                                        )
                                                        .changed()
                                                    {
                                                        cfg_modified = true;
                                                    }
                                                    if ui
                                                        .radio_value(
                                                            &mut prof.aces,
                                                            true,
                                                            tr(&lang, "pipe_3_aces"),
                                                        )
                                                        .changed()
                                                    {
                                                        cfg_modified = true;
                                                    }
                                                });
                                            });

                                            ui.vertical_centered(|ui| {
                                                ui.label(
                                                    RichText::new("↓")
                                                        .color(Color32::from_rgb(56, 189, 248))
                                                        .strong()
                                                        .size(13.0),
                                                );
                                            });

                                            full_card(ui, 0.0, |ui| {
                                                ui.horizontal(|ui| {
                                                    ui.label(tr(&lang, "pipe_4_title"));
                                                    info_badge(ui, tr(&lang, "pipe_4_tip"));
                                                });
                                                fit_slider_width(ui, 46.0);
                                                if ui
                                                    .add(
                                                        egui::Slider::new(&mut prof.sat, 0.5..=2.0)
                                                            .step_by(0.05)
                                                            .fixed_decimals(2),
                                                    )
                                                    .changed()
                                                {
                                                    cfg_modified = true;
                                                }
                                            });

                                            ui.vertical_centered(|ui| {
                                                ui.label(
                                                    RichText::new("↓")
                                                        .color(Color32::from_rgb(56, 189, 248))
                                                        .strong()
                                                        .size(13.0),
                                                );
                                            });

                                            full_card(ui, 0.0, |ui| {
                                                if cfg.global.rgbw_mode {
                                                    ui.horizontal(|ui| {
                                                        ui.label(tr(&lang, "pipe_5_w_title"));
                                                        info_badge(ui, tr(&lang, "pipe_5_w_tip"));
                                                    });
                                                    fit_slider_width(ui, 46.0);
                                                    if ui
                                                        .add(
                                                            egui::Slider::new(
                                                                &mut prof.white_gain,
                                                                0.0..=2.0,
                                                            )
                                                            .step_by(0.05)
                                                            .fixed_decimals(2),
                                                        )
                                                        .changed()
                                                    {
                                                        cfg_modified = true;
                                                    }
                                                    ui.add_space(4.0);
                                                }

                                                ui.horizontal(|ui| {
                                                    let g_key = if cfg.global.rgbw_mode {
                                                        "pipe_5_gam_sub"
                                                    } else {
                                                        "pipe_5_gam_main"
                                                    };
                                                    ui.label(tr(&lang, g_key));
                                                    info_badge(ui, tr(&lang, "pipe_5_gam_tip"));
                                                });
                                                fit_slider_width(ui, 46.0);
                                                if ui
                                                    .add(
                                                        egui::Slider::new(
                                                            &mut prof.gamma,
                                                            1.0..=10.0,
                                                        )
                                                        .step_by(0.05)
                                                        .fixed_decimals(2),
                                                    )
                                                    .changed()
                                                {
                                                    cfg_modified = true;
                                                }

                                                ui.add_space(4.0);
                                                ui.horizontal(|ui| {
                                                    ui.label(tr(&lang, "pipe_5_smooth"));
                                                    info_badge(ui, tr(&lang, "pipe_5_smooth_tip"));
                                                });
                                                fit_slider_width(ui, 48.0);
                                                if ui
                                                    .add(
                                                        egui::Slider::new(
                                                            &mut prof.smooth,
                                                            0.0..=0.85,
                                                        )
                                                        .step_by(0.05)
                                                        .fixed_decimals(2),
                                                    )
                                                    .changed()
                                                {
                                                    cfg_modified = true;
                                                }
                                            });
                                        },
                                    );

                                    ui.add_space(sec_gap);

                                    // Column 2: PROFILES
                                    ui.allocate_ui_with_layout(
                                        Vec2::new(col2_w, 0.0),
                                        egui::Layout::top_down(egui::Align::Min),
                                        |ui| {
                                            ui.set_width(col2_w);
                                            ui.label(
                                                RichText::new(tr(&lang, "sec_profiles"))
                                                    .strong()
                                                    .size(13.0),
                                            );
                                            ui.add_space(6.0);

                                            ui.horizontal(|ui| {
                                                let r_np = ui.add(
                                                    egui::TextEdit::singleline(
                                                        &mut self.new_profile_name,
                                                    )
                                                    .hint_text(tr(&lang, "new_prof_hint"))
                                                    .desired_width(
                                                        (ui.available_width() - 60.0).max(80.0),
                                                    ),
                                                );
                                                let enter_np = r_np.lost_focus()
                                                    && ui.input(|i| i.key_pressed(egui::Key::Enter));
                                                if ui.button("+").clicked() || enter_np {
                                                    let name =
                                                        self.new_profile_name.trim().to_string();
                                                    if !name.is_empty()
                                                        && !cfg
                                                            .profiles
                                                            .iter()
                                                            .any(|(n, _)| n == &name)
                                                    {
                                                        let cloned =
                                                            cfg.profiles[active_idx].1.clone();
                                                        let old_name =
                                                            cfg.profiles[active_idx].0.clone();
                                                        if let Some((_, saved_old)) = self
                                                            .saved_profiles_snapshot
                                                            .iter()
                                                            .find(|(n, _)| n == &old_name)
                                                        {
                                                            cfg.profiles[active_idx].1 =
                                                                saved_old.clone();
                                                        }
                                                        cfg.profiles.push((name.clone(), cloned));
                                                        cfg.active_profile = name;
                                                        self.new_profile_name.clear();
                                                        save_profile_now = true;
                                                    }
                                                }
                                                if ui.button("−").clicked()
                                                    && cfg.profiles.len() > 1
                                                {
                                                    cfg.profiles.remove(active_idx);
                                                    cfg.active_profile = cfg.profiles[0].0.clone();
                                                    save_profile_now = true;
                                                }
                                            });

                                            ui.add_space(8.0);

                                            let mut switch_to: Option<String> = None;
                                            let total_p = cfg.profiles.len();
                                            let pointer_released =
                                                ui.input(|i| i.pointer.any_released());
                                            let pointer_pos = ui.ctx().pointer_latest_pos();

                                            full_card(ui, 0.0, |ui| {
                                                self.profile_row_rects.clear();

                                                for i in 0..total_p {
                                                    let is_active =
                                                        cfg.profiles[i].0 == cfg.active_profile;
                                                    let is_being_dragged =
                                                        self.dragging_profile_idx == Some(i);

                                                    let row_resp = ui.horizontal(|ui| {
                                                        let (handle_rect, handle) = ui
                                                            .allocate_exact_size(
                                                                Vec2::new(22.0, 26.0),
                                                                Sense::drag(),
                                                            );
                                                        let bar_color = if is_being_dragged {
                                                            Color32::from_rgb(56, 189, 248)
                                                        } else if handle.hovered() {
                                                            Color32::from_rgb(200, 200, 210)
                                                        } else {
                                                            Color32::from_rgb(130, 130, 140)
                                                        };
                                                        for dy in [-4.0_f32, 0.0, 4.0] {
                                                            let y = handle_rect.center().y + dy;
                                                            ui.painter().line_segment(
                                                                [
                                                                    Pos2::new(
                                                                        handle_rect.center().x
                                                                            - 5.5,
                                                                        y,
                                                                    ),
                                                                    Pos2::new(
                                                                        handle_rect.center().x
                                                                            + 5.5,
                                                                        y,
                                                                    ),
                                                                ],
                                                                Stroke::new(1.5_f32, bar_color),
                                                            );
                                                        }
                                                        if handle.hovered() || is_being_dragged {
                                                            ui.ctx().set_cursor_icon(
                                                                egui::CursorIcon::Grab,
                                                            );
                                                        }
                                                        if handle.drag_started() {
                                                            self.dragging_profile_idx = Some(i);
                                                            self.drag_target_idx = Some(i);
                                                        }

                                                        let btn_w = ui.available_width();
                                                        let (btn_rect, btn_resp) = ui
                                                            .allocate_exact_size(
                                                                Vec2::new(btn_w, 26.0),
                                                                Sense::click(),
                                                            );
                                                        let bg = if is_active {
                                                            Color32::from_rgb(37, 99, 235)
                                                        } else if btn_resp.hovered() {
                                                            Color32::from_rgb(42, 42, 50)
                                                        } else {
                                                            Color32::from_rgb(24, 24, 29)
                                                        };
                                                        ui.painter().rect_filled(
                                                            btn_rect,
                                                            CornerRadius::same(4),
                                                            bg,
                                                        );
                                                        ui.painter().text(
                                                            Pos2::new(
                                                                btn_rect.min.x + 10.0,
                                                                btn_rect.center().y,
                                                            ),
                                                            egui::Align2::LEFT_CENTER,
                                                            &cfg.profiles[i].0,
                                                            egui::FontId::proportional(13.0),
                                                            if is_active {
                                                                Color32::WHITE
                                                            } else {
                                                                Color32::from_rgb(220, 220, 228)
                                                            },
                                                        );

                                                        if btn_resp.clicked() && !is_active {
                                                            switch_to =
                                                                Some(cfg.profiles[i].0.clone());
                                                        }
                                                    });
                                                    self.profile_row_rects
                                                        .push(row_resp.response.rect);
                                                }

                                                if let Some(from_i) = self.dragging_profile_idx {
                                                    if let Some(pos) = pointer_pos {
                                                        let mut target_i = from_i;
                                                        for (idx, r) in
                                                            self.profile_row_rects.iter().enumerate()
                                                        {
                                                            if pos.y >= r.min.y && pos.y <= r.max.y
                                                            {
                                                                target_i = idx;
                                                                break;
                                                            }
                                                        }
                                                        self.drag_target_idx = Some(target_i);

                                                        if target_i != from_i {
                                                            let r = self.profile_row_rects[target_i];
                                                            let line_y = if target_i < from_i {
                                                                r.min.y - 2.0
                                                            } else {
                                                                r.max.y + 2.0
                                                            };
                                                            ui.painter().line_segment(
                                                                [
                                                                    Pos2::new(r.min.x, line_y),
                                                                    Pos2::new(r.max.x, line_y),
                                                                ],
                                                                Stroke::new(
                                                                    2.0_f32,
                                                                    Color32::from_rgb(
                                                                        56, 189, 248,
                                                                    ),
                                                                ),
                                                            );
                                                        }
                                                    }
                                                }
                                            });

                                            if pointer_released {
                                                if let (Some(from_i), Some(to_i)) = (
                                                    self.dragging_profile_idx.take(),
                                                    self.drag_target_idx.take(),
                                                ) {
                                                    if from_i != to_i
                                                        && from_i < total_p
                                                        && to_i < total_p
                                                    {
                                                        let item = cfg.profiles.remove(from_i);
                                                        cfg.profiles.insert(to_i, item);
                                                        let s_item = self
                                                            .saved_profiles_snapshot
                                                            .remove(from_i);
                                                        self.saved_profiles_snapshot
                                                            .insert(to_i, s_item);
                                                        global_changed = true;
                                                    }
                                                }
                                            }

                                            if let Some(target_name) = switch_to {
                                                for (sname, sprof) in &self.saved_profiles_snapshot
                                                {
                                                    if let Some((_, p)) = cfg
                                                        .profiles
                                                        .iter_mut()
                                                        .find(|(n, _)| n == sname)
                                                    {
                                                        *p = sprof.clone();
                                                    }
                                                }
                                                cfg.active_profile = target_name.clone();
                                                global_changed = true;
                                                let msg = if lang == "ru" {
                                                    format!("Активен профиль «{target_name}»")
                                                } else {
                                                    format!("Active profile «{target_name}»")
                                                };
                                                self.set_temp_status(
                                                    msg,
                                                    Color32::from_rgb(56, 189, 248),
                                                );
                                            }

                                            ui.add_space(10.0);
                                            let cur_idx = cfg
                                                .profiles
                                                .iter()
                                                .position(|(n, _)| n == &cfg.active_profile)
                                                .unwrap_or(0);
                                            let dirty = self.is_active_profile_dirty(
                                                &cfg.active_profile,
                                                &cfg.profiles[cur_idx].1,
                                            );

                                            let save_btn = egui::Button::new(
                                                RichText::new(tr(
                                                    &lang,
                                                    if dirty {
                                                        "btn_save_prof_dirty"
                                                    } else {
                                                        "btn_save_prof"
                                                    },
                                                ))
                                                .color(Color32::WHITE)
                                                .strong(),
                                            )
                                            .fill(if dirty {
                                                Color32::from_rgb(217, 119, 6)
                                            } else {
                                                Color32::from_rgb(37, 99, 235)
                                            })
                                            .min_size(Vec2::new(ui.available_width(), 32.0));

                                            ui.vertical_centered_justified(|ui| {
                                                if ui.add(save_btn).clicked() {
                                                    save_profile_now = true;
                                                    let msg = if lang == "ru" {
                                                        format!(
                                                            "Сохранено в «{}»",
                                                            cfg.active_profile
                                                        )
                                                    } else {
                                                        format!(
                                                            "Saved to «{}»",
                                                            cfg.active_profile
                                                        )
                                                    };
                                                    self.set_temp_status(
                                                        msg,
                                                        Color32::from_rgb(56, 189, 248),
                                                    );
                                                }
                                            });
                                        },
                                    );

                                    ui.add_space(sec_gap);

                                    // Column 3: Profile Settings and System
                                    ui.allocate_ui_with_layout(
                                        Vec2::new(col3_w, 0.0),
                                        egui::Layout::top_down(egui::Align::Min),
                                        |ui| {
                                            ui.set_width(col3_w);
                                            full_card(ui, 0.0, |ui| {
                                                ui.label(
                                                    RichText::new(tr(&lang, "sec_prof_opts"))
                                                        .strong()
                                                        .size(13.0),
                                                );
                                                ui.add_space(6.0);

                                                let cur_idx = cfg
                                                    .profiles
                                                    .iter()
                                                    .position(|(n, _)| n == &cfg.active_profile)
                                                    .unwrap_or(0);
                                                let prof = &mut cfg.profiles[cur_idx].1;
                                                if ui
                                                    .checkbox(&mut prof.crop, tr(&lang, "chk_crop"))
                                                    .changed()
                                                {
                                                    cfg_modified = true;
                                                }
                                            });

                                            ui.add_space(8.0);

                                            full_card(ui, 0.0, |ui| {
                                                ui.label(
                                                    RichText::new(tr(&lang, "sec_system"))
                                                        .strong()
                                                        .size(13.0),
                                                );
                                                ui.add_space(6.0);

                                                if ui
                                                    .checkbox(
                                                        &mut self.autostart_cached,
                                                        tr(&lang, "chk_autostart"),
                                                    )
                                                    .changed()
                                                {
                                                    let _ = set_autostart(self.autostart_cached);
                                                }

                                                ui.horizontal(|ui| {
                                                    if ui
                                                        .checkbox(
                                                            &mut cfg.global.hotkeys_enabled,
                                                            tr(&lang, "chk_hotkeys"),
                                                        )
                                                        .changed()
                                                    {
                                                        global_changed = true;
                                                    }
                                                    info_badge(ui, tr(&lang, "tip_hotkeys"));
                                                });

                                                ui.add_space(6.0);
                                                ui.separator();
                                                ui.add_space(6.0);

                                                ui.label(tr(&lang, "lbl_lang"));
                                                ui.add_space(2.0);
                                                ui.horizontal(|ui| {
                                                    if ui
                                                        .selectable_label(
                                                            cfg.lang == "ru",
                                                            "Русский",
                                                        )
                                                        .clicked()
                                                        && cfg.lang != "ru"
                                                    {
                                                        cfg.lang = "ru".to_string();
                                                        cfg.global.lang = Some("ru".to_string());
                                                        global_changed = true;
                                                    }
                                                    if ui
                                                        .selectable_label(
                                                            cfg.lang == "en",
                                                            "English",
                                                        )
                                                        .clicked()
                                                        && cfg.lang != "en"
                                                    {
                                                        cfg.lang = "en".to_string();
                                                        cfg.global.lang = Some("en".to_string());
                                                        global_changed = true;
                                                    }
                                                });
                                            });
                                        },
                                    );
                                });
                            });
                        },
                    );
                });
            });

        let is_static_now = matches!(
            worker_status,
            WorkerStatus::Running {
                is_static: true,
                ..
            }
        );

        if cfg_modified || global_changed || save_profile_now {
            self.config = cfg;
        }

        if save_profile_now {
            self.save_all_including_profile();
        } else if global_changed {
            self.save_global_preserving_profiles();
        } else if cfg_modified && self.last_preview_push.elapsed() >= Duration::from_millis(25) {
            self.last_preview_push = Instant::now();
            self.ipc.preview_config(&self.config);
        }

        let repaint_ms = if self.dragging_profile_idx.is_some() || hovered_idx.is_some() {
            33
        } else if !is_static_now || self.overlay.is_visible() {
            60
        } else {
            250
        };
        ctx.request_repaint_after(Duration::from_millis(repaint_ms));
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.overlay.hide();
        self.ipc.notify_closed();
    }
}