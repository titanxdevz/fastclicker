//! FastClicker — fixed-position auto clicker for Windows, with a desktop GUI.

mod clicker;

use std::sync::atomic::Ordering::Acquire;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, CursorIcon, FontFamily, FontId, Layout, Margin,
    RichText, Stroke,
};

use clicker::{Shared, DEFAULT_CPS, MAX_CPS, MIN_CPS};

// ---------------------------------------------------------------------------
// Palette
// ---------------------------------------------------------------------------

const BG: Color32 = Color32::from_rgb(13, 15, 19);
const CARD: Color32 = Color32::from_rgb(23, 27, 34);
const CARD_BORDER: Color32 = Color32::from_rgb(38, 44, 56);
const INNER: Color32 = Color32::from_rgb(15, 18, 23);
const TRACK: Color32 = Color32::from_rgb(33, 39, 50);
const TRACK_HOVER: Color32 = Color32::from_rgb(45, 53, 68);
const TEXT: Color32 = Color32::from_rgb(232, 237, 245);
const MUTED: Color32 = Color32::from_rgb(139, 149, 166);
const DIM: Color32 = Color32::from_rgb(100, 108, 122);
const ACCENT: Color32 = Color32::from_rgb(52, 211, 153);
const ACCENT_HOVER: Color32 = Color32::from_rgb(96, 236, 184);
const ACCENT_FG: Color32 = Color32::from_rgb(5, 32, 23);
const ACCENT_DIM: Color32 = Color32::from_rgb(20, 56, 45);
const ACCENT_BORDER: Color32 = Color32::from_rgb(32, 92, 72);
const DANGER_FILL: Color32 = Color32::from_rgb(127, 42, 48);
const DANGER_HOVER: Color32 = Color32::from_rgb(158, 54, 60);
const DANGER_FG: Color32 = Color32::from_rgb(255, 228, 228);
const AMBER: Color32 = Color32::from_rgb(251, 191, 36);

const PICK_DELAY: Duration = Duration::from_secs(3);

fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}

fn mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Monospace)
}

// ---------------------------------------------------------------------------
// App
// ---------------------------------------------------------------------------

struct FastClickerApp {
    shared: Arc<Shared>,
    worker: thread::Thread,
    _hotkeys: thread::JoinHandle<()>,
    hotkey_failures: Vec<&'static str>,

    // Session tracking for the stats card
    was_running: bool,
    run_started: Option<Instant>,
    elapsed_final: Duration,
    rate_last: (Instant, u64),
    measured_cps: f32,

    // UI state
    pick_deadline: Option<Instant>,
    always_on_top: bool,
    notice: Option<String>,
}

impl FastClickerApp {
    fn new(
        ctx: &egui::Context,
        shared: Arc<Shared>,
        worker: thread::Thread,
        hotkey_failures: Vec<&'static str>,
        hotkeys: thread::JoinHandle<()>,
    ) -> Self {
        install_fonts(ctx);
        install_style(ctx);
        Self {
            shared,
            worker,
            _hotkeys: hotkeys,
            hotkey_failures,
            was_running: false,
            run_started: None,
            elapsed_final: Duration::ZERO,
            rate_last: (Instant::now(), 0),
            measured_cps: 0.0,
            pick_deadline: None,
            always_on_top: false,
            notice: None,
        }
    }

    fn header(&self, ui: &mut egui::Ui, running: bool, time: f64) {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(RichText::new("FastClicker").font(bold(26.0)).color(TEXT));
                ui.label(
                    RichText::new("fixed-position auto clicker")
                        .size(12.5)
                        .color(MUTED),
                );
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                status_pill(ui, running, time);
            });
        });
    }

    fn stats_card(&self, ui: &mut egui::Ui, clicks: u64, elapsed: Duration, running: bool) {
        card(ui, |ui| {
            let rate = if running && self.measured_cps > 0.0 {
                format!("{:.1}", self.measured_cps)
            } else {
                "—".to_owned()
            };
            ui.columns(3, |cols| {
                stat(&mut cols[0], "CLICKS", &format_count(clicks), TEXT);
                stat(&mut cols[1], "ELAPSED", &format_duration(elapsed), TEXT);
                stat(
                    &mut cols[2],
                    "ACTUAL CPS",
                    &rate,
                    if running { ACCENT } else { MUTED },
                );
            });
        });
    }

    fn controls(&mut self, ui: &mut egui::Ui, running: bool) {
        let (label, fill, hover, fg) = if running {
            (
                "Stop clicking  ·  F6",
                DANGER_FILL,
                DANGER_HOVER,
                DANGER_FG,
            )
        } else {
            ("Start clicking  ·  F6", ACCENT, ACCENT_HOVER, ACCENT_FG)
        };

        if big_button(ui, label, fill, hover, fg).clicked() {
            if running {
                self.shared.stop();
            } else if self.shared.target().is_none() {
                self.notice = Some(
                    "Set a target first: press F5 over the spot in-game, or use Pick target."
                        .to_owned(),
                );
            } else {
                self.shared.start(&self.worker);
            }
        }

        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let gap = 8.0;
            let w = (ui.available_width() - gap) / 2.0;

            if secondary_button(ui, "Emergency stop  ·  F7", w, running) {
                self.shared.stop();
            }
            if secondary_button(ui, "Reset stats", w, !running) {
                self.shared.reset_clicks();
                self.elapsed_final = Duration::ZERO;
                self.measured_cps = 0.0;
            }
        });
    }

    fn speed_card(&mut self, ui: &mut egui::Ui) {
        card(ui, |ui| {
            let mut cps = self.shared.cps();

            ui.horizontal(|ui| {
                section_label(ui, "SPEED");
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("{cps:.1} CPS"))
                            .font(bold(20.0))
                            .color(TEXT),
                    );
                });
            });

            let avail = ui.available_width();

            // Logarithmic slider: fine control at low CPS, still reaches 500.
            ui.spacing_mut().slider_width = (avail - 10.0).max(80.0);
            let slider = egui::Slider::new(&mut cps, MIN_CPS..=MAX_CPS)
                .logarithmic(true)
                .show_value(false);
            if ui.add(slider).changed() {
                cps = self.shared.set_cps(cps);
            } else {
                cps = self.shared.cps();
            }

            ui.add_space(2.0);

            // [-]  [drag value]  [+]
            ui.horizontal(|ui| {
                let btn_w = 36.0;
                if secondary_button(ui, "-", btn_w, true) {
                    cps = self.shared.set_cps(cps - 1.0);
                }
                let drag_w = (ui.available_width() - 8.0 - btn_w).max(80.0);
                let mut value = cps;
                let resp = ui.add_sized(
                    [drag_w, 32.0],
                    egui::DragValue::new(&mut value)
                        .range(MIN_CPS..=MAX_CPS)
                        .speed(0.25)
                        .fixed_decimals(1)
                        .suffix(" CPS"),
                );
                if resp.changed() {
                    cps = self.shared.set_cps(value);
                } else {
                    cps = self.shared.cps();
                }
                if secondary_button(ui, "+", btn_w, true) {
                    cps = self.shared.set_cps(cps + 1.0);
                }
            });

            ui.add_space(4.0);

            // Presets
            let presets = [10.0_f32, 20.0, 30.0, 50.0, 100.0, 200.0];
            let gap = 6.0;
            let w = (avail - gap * (presets.len() as f32 - 1.0)) / presets.len() as f32;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for p in presets {
                    let selected = (cps - p).abs() < 0.05;
                    let btn = egui::Button::new(
                        RichText::new(format!("{p:.0}"))
                            .font(bold(12.0))
                            .color(if selected { ACCENT } else { TEXT }),
                    )
                    .fill(if selected { ACCENT_DIM } else { INNER })
                    .stroke(Stroke::new(
                        1.0,
                        if selected { ACCENT_BORDER } else { CARD_BORDER },
                    ))
                    .corner_radius(CornerRadius::same(8));
                    let resp = ui.add_sized([w, 26.0], btn);
                    if resp.clicked() {
                        cps = self.shared.set_cps(p);
                    }
                    if resp.hovered() {
                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                    }
                }
            });

            ui.add_space(2.0);
            ui.label(
                RichText::new(format!(
                    "{:.1} ms between clicks  ·  F9 slower  ·  F10 faster",
                    1000.0 / cps
                ))
                .size(11.0)
                .color(MUTED),
            );
        });
    }

    fn target_card(&mut self, ui: &mut egui::Ui) {
        card(ui, |ui| {
            let target = self.shared.target();
            ui.horizontal(|ui| {
                section_label(ui, "TARGET");
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| match target {
                    Some((x, y)) => ui.label(
                        RichText::new(format!("{x}, {y}"))
                            .font(bold(18.0))
                            .color(TEXT),
                    ),
                    None => ui.label(RichText::new("not set").font(bold(16.0)).color(MUTED)),
                });
            });

            ui.horizontal(|ui| match self.pick_deadline {
                Some(_) => {
                    if secondary_button(ui, "Cancel", 110.0, true) {
                        self.pick_deadline = None;
                    }
                }
                None => {
                    if accent_button(ui, "Pick target (3 s)", 170.0) {
                        self.pick_deadline = Some(Instant::now() + PICK_DELAY);
                    }
                }
            });

            if let Some(deadline) = self.pick_deadline {
                let remaining = deadline.saturating_duration_since(Instant::now()).as_secs_f32();
                ui.label(
                    RichText::new(format!(
                        "Move the cursor to the target… picking in {remaining:.1} s"
                    ))
                    .size(12.0)
                    .color(AMBER),
                );
            } else if let Some(note) = &self.notice {
                // Shown in place of the hint so the card height never changes.
                ui.label(RichText::new(note.as_str()).size(11.5).color(AMBER));
            } else {
                ui.label(
                    RichText::new("Press F5 over the spot in-game, or use Pick target.")
                        .size(11.5)
                        .color(MUTED),
                );
            }
        });
    }

    fn options_card(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        card(ui, |ui| {
            ui.horizontal(|ui| {
                let resp = ui.checkbox(
                    &mut self.always_on_top,
                    RichText::new("Always on top").size(13.5).color(TEXT),
                );
                if resp.changed() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(
                        if self.always_on_top {
                            egui::WindowLevel::AlwaysOnTop
                        } else {
                            egui::WindowLevel::Normal
                        },
                    ));
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new("keep above the game")
                            .size(11.0)
                            .color(MUTED),
                    );
                });
            });
        });
    }

    fn hotkeys_card(&self, ui: &mut egui::Ui) {
        card(ui, |ui| {
            section_label(ui, "HOTKEYS");
            ui.add_space(2.0);
            ui.spacing_mut().item_spacing.y = 5.0;

            let rows = [
                [("F5", "set target"), ("F6", "start / stop")],
                [("F7", "emergency stop"), ("F8", "quit")],
                [("F9", "slower"), ("F10", "faster")],
            ];
            for row in rows {
                let col_w = (ui.available_width() - 8.0) / 2.0;
                ui.horizontal(|ui| {
                    for (key, desc) in row {
                        hotkey_cell(ui, col_w, key, desc);
                    }
                });
            }

            if !self.hotkey_failures.is_empty() {
                ui.add_space(2.0);
                ui.label(
                    RichText::new(format!(
                        "Could not register: {} (already used by another app).",
                        self.hotkey_failures.join(", ")
                    ))
                    .size(11.0)
                    .color(AMBER),
                );
            }
            ui.add_space(2.0);
            ui.label(
                RichText::new("If hotkeys don't work in-game, run FastClicker as Administrator.")
                    .size(11.0)
                    .color(DIM),
            );
        });
    }
}

impl eframe::App for FastClickerApp {
    /// Called once before each [`Self::ui`] pass (and also while the window is hidden).
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.shared.quit.load(Acquire) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }

        // Once a target exists, a "set a target first" notice is stale.
        if self.notice.is_some() && self.shared.target().is_some() {
            self.notice = None;
        }

        // "Pick target" countdown
        if let Some(deadline) = self.pick_deadline {
            let now = Instant::now();
            if now >= deadline {
                self.pick_deadline = None;
                if self.shared.capture_target_from_cursor().is_none() {
                    self.notice = Some("Could not read the cursor position.".to_owned());
                }
            } else {
                ctx.request_repaint_after(deadline - now);
            }
        }

        // Session tracking across running transitions (also catches hotkey toggles)
        let running = self.shared.is_running();
        if running && !self.was_running {
            let now = Instant::now();
            self.run_started = Some(now);
            self.elapsed_final = Duration::ZERO;
            self.rate_last = (now, 0);
            self.measured_cps = 0.0;
            self.notice = None;
        } else if !running && self.was_running {
            if let Some(start) = self.run_started.take() {
                self.elapsed_final = start.elapsed();
            }
        }
        self.was_running = running;

        let clicks = self.shared.clicks();
        if running {
            let now = Instant::now();
            // Measured (actual) CPS over a ~250 ms window, lightly smoothed
            let (t0, c0) = self.rate_last;
            let dt = now.saturating_duration_since(t0).as_secs_f32();
            if dt >= 0.25 {
                let inst = clicks.saturating_sub(c0) as f32 / dt;
                self.measured_cps = if self.measured_cps <= 0.0 {
                    inst
                } else {
                    self.measured_cps * 0.55 + inst * 0.45
                };
                self.rate_last = (now, clicks);
            }
            ctx.request_repaint_after(Duration::from_millis(100));
        }
    }

    fn ui(&mut self, root_ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = root_ui.ctx().clone();
        let running = self.shared.is_running();
        let clicks = self.shared.clicks();
        let elapsed = if running {
            self.run_started
                .map(|start| Instant::now().saturating_duration_since(start))
                .unwrap_or(self.elapsed_final)
        } else {
            self.elapsed_final
        };
        let time = ctx.input(|i| i.time);

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(BG).inner_margin(Margin::same(18)))
            .show(root_ui, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        self.header(ui, running, time);
                        ui.add_space(12.0);

                        self.stats_card(ui, clicks, elapsed, running);
                        ui.add_space(10.0);

                        self.controls(ui, running);
                        ui.add_space(10.0);

                        self.speed_card(ui);
                        ui.add_space(10.0);

                        self.target_card(ui);
                        ui.add_space(10.0);

                        self.options_card(ui, &ctx);
                        ui.add_space(10.0);

                        self.hotkeys_card(ui);
                    });
            });
    }
}

// ---------------------------------------------------------------------------
// Widgets / helpers
// ---------------------------------------------------------------------------

/// Standard content card: dark panel, 1px border, rounded corners, 16px padding.
fn card(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(CARD)
        .stroke(Stroke::new(1.0, CARD_BORDER))
        .corner_radius(CornerRadius::same(14))
        .inner_margin(Margin::same(14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 6.0;
            add(ui);
        });
}

fn section_label(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).font(bold(10.5)).color(MUTED));
}

fn status_pill(ui: &mut egui::Ui, running: bool, time: f64) {
    let (label, fg, bg) = if running {
        ("RUNNING", ACCENT, ACCENT_DIM)
    } else {
        ("STOPPED", MUTED, TRACK)
    };
    egui::Frame::new()
        .fill(bg)
        .corner_radius(CornerRadius::same(20))
        .inner_margin(Margin::symmetric(12, 6))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 7.0;
                let (rect, _) = ui.allocate_exact_size(egui::vec2(9.0, 9.0), egui::Sense::hover());
                let alpha = if running {
                    // gentle pulse while clicking
                    (0.62 + 0.38 * (time * 5.0).sin().abs()) as f32
                } else {
                    1.0
                };
                let dot = Color32::from_rgba_unmultiplied(
                    fg.r(),
                    fg.g(),
                    fg.b(),
                    (alpha * 255.0) as u8,
                );
                ui.painter().circle_filled(rect.center(), 4.5, dot);
                ui.label(RichText::new(label).font(bold(11.0)).color(fg));
            });
        });
}

fn stat(ui: &mut egui::Ui, label: &str, value: &str, color: Color32) {
    ui.label(RichText::new(label).font(bold(9.5)).color(MUTED));
    ui.label(RichText::new(value).font(bold(22.0)).color(color));
}

fn big_button(
    ui: &mut egui::Ui,
    text: &str,
    fill: Color32,
    hover: Color32,
    fg: Color32,
) -> egui::Response {
    let size = egui::vec2(ui.available_width(), 52.0);
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    let bg = if resp.hovered() || resp.is_pointer_button_down_on() {
        hover
    } else {
        fill
    };
    ui.painter().rect_filled(rect, CornerRadius::same(12), bg);
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        bold(18.0),
        fg,
    );
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    resp
}

fn secondary_button(ui: &mut egui::Ui, text: &str, width: f32, enabled: bool) -> bool {
    let btn = egui::Button::new(
        RichText::new(text)
            .font(bold(13.0))
            .color(if enabled { TEXT } else { DIM }),
    )
    .fill(if enabled { TRACK } else { CARD })
    .stroke(Stroke::new(
        1.0,
        if enabled { CARD_BORDER } else { Stroke::NONE.color },
    ))
    .corner_radius(CornerRadius::same(10));
    let resp = ui.add_enabled(enabled, btn.min_size(egui::vec2(width, 32.0)));
    if resp.hovered() && enabled {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    resp.clicked()
}

fn accent_button(ui: &mut egui::Ui, text: &str, width: f32) -> bool {
    let btn = egui::Button::new(RichText::new(text).font(bold(13.0)).color(ACCENT))
        .fill(ACCENT_DIM)
        .stroke(Stroke::new(1.0, ACCENT_BORDER))
        .corner_radius(CornerRadius::same(10));
    let resp = ui.add(btn.min_size(egui::vec2(width, 32.0)));
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    resp.clicked()
}

fn hotkey_cell(ui: &mut egui::Ui, width: f32, key: &str, desc: &str) {
    ui.allocate_ui_with_layout(
        egui::vec2(width, 22.0),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = 7.0;
            egui::Frame::new()
                .fill(INNER)
                .stroke(Stroke::new(1.0, CARD_BORDER))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(Margin::symmetric(7, 1))
                .show(ui, |ui| {
                    ui.label(RichText::new(key).font(mono(10.5)).color(TEXT));
                });
            ui.label(RichText::new(desc).size(12.0).color(MUTED));
        },
    );
}

fn format_count(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

fn format_duration(d: Duration) -> String {
    let s = d.as_secs_f32();
    if s < 60.0 {
        format!("{s:.1}s")
    } else {
        let m = (s / 60.0).floor() as u32;
        let r = s - m as f32 * 60.0;
        format!("{m}:{r:04.1}")
    }
}

// ---------------------------------------------------------------------------
// Fonts & style
// ---------------------------------------------------------------------------

fn install_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();

    // Proportional: Segoe UI (native Windows look), default egui fonts stay as fallback.
    if let Ok(bytes) = std::fs::read("C:/Windows/Fonts/segoeui.ttf") {
        fonts.font_data.insert(
            "segoe".to_owned(),
            Arc::new(egui::FontData::from_owned(bytes)),
        );
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, "segoe".to_owned());
    }

    // "bold" family: Segoe UI Semibold (falls back to regular if unavailable).
    let proportional_fallback = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let mut bold_family = Vec::new();
    if let Ok(bytes) = std::fs::read("C:/Windows/Fonts/seguisb.ttf") {
        fonts.font_data.insert(
            "segoe-semibold".to_owned(),
            Arc::new(egui::FontData::from_owned(bytes)),
        );
        bold_family.push("segoe-semibold".to_owned());
    }
    bold_family.extend(proportional_fallback);
    fonts
        .families
        .insert(FontFamily::Name("bold".into()), bold_family);

    // Monospace: Consolas for key badges.
    if let Ok(bytes) = std::fs::read("C:/Windows/Fonts/consola.ttf") {
        fonts.font_data.insert(
            "consolas".to_owned(),
            Arc::new(egui::FontData::from_owned(bytes)),
        );
        fonts
            .families
            .entry(FontFamily::Monospace)
            .or_default()
            .insert(0, "consolas".to_owned());
    }

    ctx.set_fonts(fonts);
}

fn make_visuals() -> egui::Visuals {
    let mut v = egui::Visuals::dark();

    v.panel_fill = BG;
    v.window_fill = BG;
    v.extreme_bg_color = INNER;
    v.faint_bg_color = CARD;
    v.override_text_color = Some(TEXT);
    v.window_stroke = Stroke::new(1.0, CARD_BORDER);

    // Accent color for slider fill/handle, checkbox and text selection.
    v.selection.bg_fill = ACCENT;
    v.selection.stroke = Stroke::new(1.0, ACCENT_FG);

    let w = &mut v.widgets;

    w.noninteractive.bg_fill = CARD;
    w.noninteractive.weak_bg_fill = CARD;
    w.noninteractive.bg_stroke = Stroke::new(1.0, CARD_BORDER);
    w.noninteractive.fg_stroke = Stroke::new(1.0, TEXT);
    w.noninteractive.corner_radius = CornerRadius::same(8);

    w.inactive.bg_fill = TRACK;
    w.inactive.weak_bg_fill = TRACK;
    w.inactive.bg_stroke = Stroke::new(1.0, CARD_BORDER);
    w.inactive.fg_stroke = Stroke::new(1.0, TEXT);
    w.inactive.corner_radius = CornerRadius::same(8);

    w.hovered.bg_fill = TRACK_HOVER;
    w.hovered.weak_bg_fill = TRACK_HOVER;
    w.hovered.bg_stroke = Stroke::new(1.0, Color32::from_rgb(72, 84, 106));
    w.hovered.fg_stroke = Stroke::new(1.0, TEXT);
    w.hovered.corner_radius = CornerRadius::same(8);
    w.hovered.expansion = 0.0;

    w.active.bg_fill = Color32::from_rgb(56, 66, 86);
    w.active.weak_bg_fill = Color32::from_rgb(56, 66, 86);
    w.active.bg_stroke = Stroke::new(1.0, ACCENT);
    w.active.fg_stroke = Stroke::new(1.0, TEXT);
    w.active.corner_radius = CornerRadius::same(8);

    w.open.bg_fill = TRACK;
    w.open.weak_bg_fill = TRACK;
    w.open.corner_radius = CornerRadius::same(8);

    v
}

fn install_style(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Dark);
    let visuals = make_visuals();
    ctx.all_styles_mut(|style| {
        style.visuals = visuals.clone();
        style.spacing.item_spacing = egui::vec2(8.0, 8.0);
        style.spacing.button_padding = egui::vec2(12.0, 6.0);
        // Labels are display-only: injected clicks landing on the window must not
        // start a text selection.
        style.interaction.selectable_labels = false;
    });
}

mod win_screen {
    #[link(name = "user32")]
    unsafe extern "system" {
        pub fn SetProcessDPIAware() -> i32;
        pub fn GetSystemMetrics(index: i32) -> i32;
        pub fn GetDpiForSystem() -> u32;
    }
}

/// Work out a centered opening position (in logical points) for the window so it
/// never opens partly off-screen or on top of whatever was focused before.
fn centered_position(inner_w: f32, inner_h: f32) -> Option<[f32; 2]> {
    unsafe {
        let sw = win_screen::GetSystemMetrics(0);
        let sh = win_screen::GetSystemMetrics(1);
        if sw <= 0 || sh <= 0 {
            return None;
        }
        let dpi = win_screen::GetDpiForSystem();
        let scale = if dpi > 0 { dpi as f32 / 96.0 } else { 1.0 };
        let outer_w = (inner_w + 16.0) * scale; // + borders
        let outer_h = (inner_h + 48.0) * scale; // + title bar & borders
        let work_h = sh as f32 - 48.0 * scale; // leave room for the taskbar
        let x = ((sw as f32 - outer_w) / 2.0).max(0.0) / scale;
        let y = ((work_h - outer_h) / 2.0).max(0.0) / scale;
        Some([x, y])
    }
}

fn main() -> eframe::Result<()> {
    unsafe {
        // Physical-pixel metrics; also keeps SetCursorPos / GetCursorPos consistent.
        win_screen::SetProcessDPIAware();
    }
    clicker::init_timer();

    let shared = Shared::new(DEFAULT_CPS);
    let worker = clicker::spawn_worker(&shared);

    let inner_size = [420.0_f32, 880.0];
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("FastClicker")
        .with_app_id("fastclicker")
        .with_inner_size(inner_size)
        .with_min_inner_size([380.0, 600.0]);
    if let Some(pos) = centered_position(inner_size[0], inner_size[1]) {
        viewport = viewport.with_position(pos);
    }

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        "FastClicker",
        options,
        Box::new(move |cc| {
            let ctx = cc.egui_ctx.clone();
            let wake_ctx = ctx.clone();
            let (hotkeys, hotkey_failures) = clicker::spawn_hotkeys(
                Arc::clone(&shared),
                worker.clone(),
                move || wake_ctx.request_repaint(),
            );
            Ok(Box::new(FastClickerApp::new(
                &ctx,
                shared,
                worker,
                hotkey_failures,
                hotkeys,
            )))
        }),
    )
}
