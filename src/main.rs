#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use chrono::Local;
use eframe::egui::{self, vec2, Align2, Color32, FontId, Pos2, RichText, Rounding, Sense, Stroke};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    path::PathBuf,
    time::{Duration, Instant},
};

const BG: Color32 = Color32::from_rgb(14, 15, 18);
const SURFACE: Color32 = Color32::from_rgb(26, 28, 33);
const SURFACE2: Color32 = Color32::from_rgb(40, 43, 50);
const TEXT: Color32 = Color32::from_rgb(236, 237, 240);
const MUTED: Color32 = Color32::from_rgb(128, 133, 145);
const FOCUS: Color32 = Color32::from_rgb(255, 106, 77);
const BREAK: Color32 = Color32::from_rgb(92, 196, 148);

fn lighten(c: Color32) -> Color32 {
    Color32::from_rgb(c.r().saturating_add(20), c.g().saturating_add(20), c.b().saturating_add(20))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Work,
    ShortBreak,
    LongBreak,
}

impl Phase {
    fn label(self) -> &'static str {
        match self {
            Phase::Work => "Focus",
            Phase::ShortBreak => "Short break",
            Phase::LongBreak => "Long break",
        }
    }
    fn color(self) -> Color32 {
        if self == Phase::Work { FOCUS } else { BREAK }
    }
}

#[derive(Serialize, Deserialize, Clone)]
struct Settings {
    work_min: u32,
    short_min: u32,
    long_min: u32,
    cycles: u32,
    auto_start: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self { work_min: 25, short_min: 5, long_min: 15, cycles: 4, auto_start: true }
    }
}

#[derive(Serialize, Deserialize, Default, Clone)]
struct DayStat {
    pomodoros: u32,
    minutes: u32,
}

#[derive(Serialize, Deserialize, Default)]
struct Data {
    settings: Settings,
    stats: BTreeMap<String, DayStat>,
}

fn data_path() -> PathBuf {
    let base = std::env::var("APPDATA").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from("."));
    let dir = base.join("FocusTimerWindows");
    let _ = fs::create_dir_all(&dir);
    dir.join("data.json")
}

fn load() -> Data {
    fs::read_to_string(data_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Timer,
    Stats,
    Settings,
}

struct App {
    data: Data,
    phase: Phase,
    remaining: Duration,
    running: bool,
    last_tick: Instant,
    completed: u32,
    tab: Tab,
}

fn setup_style(ctx: &egui::Context) {
    let mut v = egui::Visuals::dark();
    v.panel_fill = BG;
    v.window_fill = BG;
    v.override_text_color = Some(TEXT);
    v.selection.bg_fill = FOCUS;
    v.widgets.noninteractive.bg_stroke = Stroke::NONE;
    for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active] {
        w.bg_stroke = Stroke::NONE;
        w.rounding = Rounding::same(10.0);
    }
    v.widgets.inactive.bg_fill = SURFACE2;
    v.widgets.inactive.weak_bg_fill = SURFACE;
    v.widgets.hovered.bg_fill = lighten(SURFACE2);
    v.widgets.hovered.weak_bg_fill = SURFACE2;
    v.widgets.active.bg_fill = lighten(SURFACE2);
    v.widgets.active.weak_bg_fill = SURFACE2;
    ctx.set_visuals(v);

    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = vec2(10.0, 12.0);
    style.spacing.button_padding = vec2(14.0, 8.0);
    ctx.set_style(style);
}

impl App {
    fn new() -> Self {
        let data = load();
        let mut app = Self {
            data,
            phase: Phase::Work,
            remaining: Duration::ZERO,
            running: false,
            last_tick: Instant::now(),
            completed: 0,
            tab: Tab::Timer,
        };
        app.remaining = app.phase_len(app.phase);
        app
    }

    fn phase_len(&self, p: Phase) -> Duration {
        let s = &self.data.settings;
        let m = match p {
            Phase::Work => s.work_min,
            Phase::ShortBreak => s.short_min,
            Phase::LongBreak => s.long_min,
        };
        Duration::from_secs(m as u64 * 60)
    }

    fn save(&self) {
        if let Ok(s) = serde_json::to_string_pretty(&self.data) {
            let _ = fs::write(data_path(), s);
        }
    }

    fn set_phase(&mut self, p: Phase) {
        self.phase = p;
        self.remaining = self.phase_len(p);
        self.last_tick = Instant::now();
    }

    fn finish_phase(&mut self) {
        if self.phase == Phase::Work {
            self.completed += 1;
            let key = Local::now().format("%Y-%m-%d").to_string();
            let mins = self.data.settings.work_min;
            let e = self.data.stats.entry(key).or_default();
            e.pomodoros += 1;
            e.minutes += mins;
            self.save();
            let next = if self.completed % self.data.settings.cycles.max(1) == 0 {
                Phase::LongBreak
            } else {
                Phase::ShortBreak
            };
            self.notify("Time for a break", next.label());
            self.set_phase(next);
        } else {
            self.notify("Break is over", "Back to focus.");
            self.set_phase(Phase::Work);
        }
        self.running = self.data.settings.auto_start;
    }

    fn skip_phase(&mut self) {
        let next = match self.phase {
            Phase::Work => {
                if (self.completed + 1) % self.data.settings.cycles.max(1) == 0 {
                    Phase::LongBreak
                } else {
                    Phase::ShortBreak
                }
            }
            _ => Phase::Work,
        };
        self.set_phase(next);
    }

    fn toggle(&mut self) {
        self.running = !self.running;
        self.last_tick = Instant::now();
    }

    fn notify(&self, title: &str, body: &str) {
        let _ = notify_rust::Notification::new().summary(title).body(body).appname("Focus Timer").show();
    }

    fn tick(&mut self) {
        let now = Instant::now();
        if self.running {
            let dt = now - self.last_tick;
            if dt >= self.remaining {
                self.remaining = Duration::ZERO;
                self.finish_phase();
            } else {
                self.remaining -= dt;
            }
        }
        self.last_tick = now;
    }
}

fn draw_ring(ui: &mut egui::Ui, frac: f32, left: u64, sub: &str, color: Color32) {
    let size = 280.0;
    let (rect, _) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    let p = ui.painter();
    let c = rect.center();
    let r = size / 2.0 - 10.0;
    let w = 6.0;

    p.circle_stroke(c, r, Stroke::new(w, SURFACE2));

    let steps = 180;
    let n = (steps as f32 * frac.clamp(0.0, 1.0)).round() as usize;
    if n > 0 {
        let pts: Vec<Pos2> = (0..=n)
            .map(|i| {
                let a = -std::f32::consts::FRAC_PI_2 + (i as f32 / steps as f32) * std::f32::consts::TAU;
                c + vec2(a.cos(), a.sin()) * r
            })
            .collect();
        p.circle_filled(pts[0], w / 2.0, color);
        p.circle_filled(pts[pts.len() - 1], w / 2.0, color);
        p.add(egui::Shape::line(pts, Stroke::new(w, color)));
    }

    // Fixed-width digit cells so the numbers never wobble.
    let mm = format!("{:02}", left / 60);
    let ss = format!("{:02}", left % 60);
    let cell = 40.0;
    let colon = 20.0;
    let total = (mm.len() + ss.len()) as f32 * cell + colon;
    let mut x = c.x - total / 2.0;
    let y = c.y - 8.0;
    let font = FontId::proportional(68.0);
    for ch in mm.chars() {
        p.text(Pos2::new(x + cell / 2.0, y), Align2::CENTER_CENTER, ch, font.clone(), TEXT);
        x += cell;
    }
    p.text(Pos2::new(x + colon / 2.0, y - 4.0), Align2::CENTER_CENTER, ':', font.clone(), MUTED);
    x += colon;
    for ch in ss.chars() {
        p.text(Pos2::new(x + cell / 2.0, y), Align2::CENTER_CENTER, ch, font.clone(), TEXT);
        x += cell;
    }
    p.text(
        Pos2::new(c.x, c.y + 46.0),
        Align2::CENTER_CENTER,
        sub.to_uppercase(),
        FontId::proportional(12.0),
        MUTED,
    );
}

fn tab_button(ui: &mut egui::Ui, cur: &mut Tab, me: Tab, label: &str) {
    let active = *cur == me;
    let color = if active { TEXT } else { MUTED };
    let r = ui
        .add(egui::Label::new(RichText::new(label).size(14.0).color(color)).sense(Sense::click()))
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    if r.clicked() {
        *cur = me;
    }
    if active {
        ui.painter().line_segment(
            [r.rect.left_bottom() + vec2(0.0, 5.0), r.rect.right_bottom() + vec2(0.0, 5.0)],
            Stroke::new(2.0, FOCUS),
        );
    }
}

fn card(ui: &mut egui::Ui, title: &str, value: String) {
    egui::Frame::none()
        .fill(SURFACE)
        .rounding(Rounding::same(14.0))
        .inner_margin(egui::Margin::same(16.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(title).size(12.0).color(MUTED));
            ui.label(RichText::new(value).size(26.0).color(TEXT));
        });
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.tick();
        ctx.request_repaint_after(Duration::from_millis(200));

        if self.tab == Tab::Timer && ctx.input(|i| i.key_pressed(egui::Key::Space)) {
            self.toggle();
        }

        egui::TopBottomPanel::top("tabs")
            .frame(egui::Frame::none().fill(BG).inner_margin(egui::Margin::symmetric(24.0, 16.0)))
            .show_separator_line(false)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 22.0;
                    tab_button(ui, &mut self.tab, Tab::Timer, "Timer");
                    tab_button(ui, &mut self.tab, Tab::Stats, "Stats");
                    tab_button(ui, &mut self.tab, Tab::Settings, "Preferences");
                });
            });

        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(BG).inner_margin(egui::Margin::symmetric(24.0, 8.0)))
            .show(ctx, |ui| match self.tab {
                Tab::Timer => self.timer_ui(ui),
                Tab::Stats => self.stats_ui(ui),
                Tab::Settings => self.settings_ui(ui),
            });
    }
}

impl App {
    fn timer_ui(&mut self, ui: &mut egui::Ui) {
        let color = self.phase.color();
        ui.vertical_centered(|ui| {
            // Phase pills
            let pad = ((ui.available_width() - 300.0) / 2.0).max(0.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.add_space(pad);
                for p in [Phase::Work, Phase::ShortBreak, Phase::LongBreak] {
                    let sel = self.phase == p;
                    let btn = egui::Button::new(
                        RichText::new(p.label()).size(13.0).color(if sel { TEXT } else { MUTED }),
                    )
                    .fill(if sel { SURFACE2 } else { Color32::TRANSPARENT })
                    .rounding(Rounding::same(999.0));
                    if ui.add_sized([96.0, 32.0], btn).clicked() && !sel {
                        self.running = false;
                        self.set_phase(p);
                    }
                }
            });

            ui.add_space(10.0);
            let total = self.phase_len(self.phase).as_secs_f32().max(1.0);
            let frac = 1.0 - self.remaining.as_secs_f32() / total;
            draw_ring(ui, frac, self.remaining.as_secs(), self.phase.label(), color);

            // Session dots
            let cycles = self.data.settings.cycles.max(1);
            let filled = if self.phase == Phase::LongBreak { cycles } else { self.completed % cycles };
            let (rect, _) = ui.allocate_exact_size(vec2(cycles as f32 * 16.0, 12.0), Sense::hover());
            for i in 0..cycles {
                let c = Pos2::new(rect.left() + 8.0 + i as f32 * 16.0, rect.center().y);
                p_dot(ui, c, i < filled, color);
            }

            ui.add_space(6.0);

            // Controls
            let pad = ((ui.available_width() - 270.0) / 2.0).max(0.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 14.0;
                ui.add_space(pad);

                let reset = egui::Button::new(RichText::new("Reset").size(14.0).color(MUTED))
                    .fill(Color32::TRANSPARENT);
                if ui.add_sized([80.0, 40.0], reset).clicked() {
                    self.running = false;
                    self.set_phase(self.phase);
                }

                let (rect, resp) = ui.allocate_exact_size(vec2(72.0, 72.0), Sense::click());
                let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                let fill = if resp.hovered() { lighten(color) } else { color };
                let c = rect.center();
                let p = ui.painter();
                p.circle_filled(c, 36.0, fill);
                if self.running {
                    for dx in [-7.0_f32, 7.0] {
                        let r = egui::Rect::from_center_size(c + vec2(dx, 0.0), vec2(8.0, 26.0));
                        p.rect_filled(r, Rounding::same(2.0), Color32::WHITE);
                    }
                } else {
                    let pts = vec![c + vec2(-8.0, -14.0), c + vec2(-8.0, 14.0), c + vec2(16.0, 0.0)];
                    p.add(egui::Shape::convex_polygon(pts, Color32::WHITE, Stroke::NONE));
                }
                if resp.clicked() {
                    self.toggle();
                }

                let skip = egui::Button::new(RichText::new("Skip").size(14.0).color(MUTED))
                    .fill(Color32::TRANSPARENT);
                if ui.add_sized([80.0, 40.0], skip).clicked() {
                    self.skip_phase();
                }
            });
        });
    }

    fn stats_ui(&mut self, ui: &mut egui::Ui) {
        let today = Local::now().format("%Y-%m-%d").to_string();
        let t = self.data.stats.get(&today).cloned().unwrap_or_default();
        let total_poms: u32 = self.data.stats.values().map(|s| s.pomodoros).sum();
        let total_min: u32 = self.data.stats.values().map(|s| s.minutes).sum();

        ui.columns(2, |cols| {
            card(&mut cols[0], "TODAY", format!("{}h {:02}m", t.minutes / 60, t.minutes % 60));
            card(&mut cols[1], "POMODOROS TODAY", format!("{}", t.pomodoros));
        });
        ui.columns(2, |cols| {
            card(&mut cols[0], "ALL TIME", format!("{}h {:02}m", total_min / 60, total_min % 60));
            card(&mut cols[1], "ALL TIME POMODOROS", format!("{}", total_poms));
        });

        ui.add_space(6.0);
        ui.label(RichText::new("LAST 7 DAYS").size(12.0).color(MUTED));

        let days: Vec<(String, u32)> = (0..7)
            .rev()
            .map(|i| {
                let d = Local::now() - chrono::Duration::days(i);
                let key = d.format("%Y-%m-%d").to_string();
                let m = self.data.stats.get(&key).map(|s| s.minutes).unwrap_or(0);
                (d.format("%a").to_string().chars().take(1).collect::<String>(), m)
            })
            .collect();
        let max = days.iter().map(|d| d.1).max().unwrap_or(0).max(1);

        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 130.0), Sense::hover());
        let p = ui.painter();
        let slot = rect.width() / 7.0;
        let bw = 26.0_f32.min(slot - 8.0);
        for (i, (lab, m)) in days.iter().enumerate() {
            let cx = rect.left() + slot * (i as f32 + 0.5);
            let h = (100.0 * (*m as f32 / max as f32)).max(4.0);
            let bar = egui::Rect::from_min_max(
                Pos2::new(cx - bw / 2.0, rect.top() + 100.0 - h),
                Pos2::new(cx + bw / 2.0, rect.top() + 100.0),
            );
            p.rect_filled(bar, Rounding::same(6.0), if i == 6 { FOCUS } else { SURFACE2 });
            p.text(Pos2::new(cx, rect.top() + 118.0), Align2::CENTER_CENTER, lab, FontId::proportional(12.0), MUTED);
        }
    }

    fn settings_ui(&mut self, ui: &mut egui::Ui) {
        let mut changed = false;
        ui.spacing_mut().slider_width = (ui.available_width() - 90.0).max(120.0);
        let s = &mut self.data.settings;

        ui.label(RichText::new("FOCUS LENGTH").size(12.0).color(MUTED));
        changed |= ui.add(egui::Slider::new(&mut s.work_min, 1..=120).suffix(" min")).changed();
        ui.label(RichText::new("SHORT BREAK").size(12.0).color(MUTED));
        changed |= ui.add(egui::Slider::new(&mut s.short_min, 1..=60).suffix(" min")).changed();
        ui.label(RichText::new("LONG BREAK").size(12.0).color(MUTED));
        changed |= ui.add(egui::Slider::new(&mut s.long_min, 1..=120).suffix(" min")).changed();
        ui.label(RichText::new("POMODOROS BEFORE LONG BREAK").size(12.0).color(MUTED));
        changed |= ui.add(egui::Slider::new(&mut s.cycles, 1..=10)).changed();
        ui.add_space(4.0);
        changed |= ui.checkbox(&mut s.auto_start, "Start next timer automatically").changed();

        if changed {
            self.save();
            if !self.running {
                self.remaining = self.phase_len(self.phase);
            }
        }
    }
}

fn p_dot(ui: &egui::Ui, c: Pos2, filled: bool, color: Color32) {
    if filled {
        ui.painter().circle_filled(c, 4.0, color);
    } else {
        ui.painter().circle_filled(c, 4.0, SURFACE2);
    }
}

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([400.0, 580.0])
            .with_min_inner_size([360.0, 540.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Focus Timer",
        options,
        Box::new(|cc| {
            setup_style(&cc.egui_ctx);
            Ok(Box::new(App::new()))
        }),
    )
}
