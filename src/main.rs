#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use chrono::Local;
use eframe::egui;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    path::PathBuf,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Work,
    ShortBreak,
    LongBreak,
}

impl Phase {
    fn label(self) -> &'static str {
        match self {
            Phase::Work => "Pomodoro",
            Phase::ShortBreak => "Short Break",
            Phase::LongBreak => "Long Break",
        }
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

#[derive(PartialEq)]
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
            self.notify("Time for a break!", next.label());
            self.set_phase(next);
        } else {
            self.notify("Break is over", "Back to focus.");
            self.set_phase(Phase::Work);
        }
        self.running = self.data.settings.auto_start;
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

fn draw_ring(ui: &mut egui::Ui, fraction: f32, text: &str, sub: &str, color: egui::Color32) {
    let size = 240.0;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
    let painter = ui.painter();
    let c = rect.center();
    let r = size / 2.0 - 12.0;
    painter.circle_stroke(c, r, egui::Stroke::new(10.0, egui::Color32::from_gray(60)));
    let steps = 120;
    let n = (steps as f32 * fraction.clamp(0.0, 1.0)) as usize;
    if n > 0 {
        let pts: Vec<egui::Pos2> = (0..=n)
            .map(|i| {
                let a = -std::f32::consts::FRAC_PI_2 + (i as f32 / steps as f32) * std::f32::consts::TAU;
                c + egui::vec2(a.cos(), a.sin()) * r
            })
            .collect();
        painter.add(egui::Shape::line(pts, egui::Stroke::new(10.0, color)));
    }
    painter.text(c, egui::Align2::CENTER_CENTER, text, egui::FontId::proportional(52.0), egui::Color32::WHITE);
    painter.text(
        c + egui::vec2(0.0, 40.0),
        egui::Align2::CENTER_CENTER,
        sub,
        egui::FontId::proportional(16.0),
        egui::Color32::GRAY,
    );
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.tick();
        ctx.request_repaint_after(Duration::from_millis(200));

        egui::TopBottomPanel::top("tabs").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.tab, Tab::Timer, "Timer");
                ui.selectable_value(&mut self.tab, Tab::Stats, "Stats");
                ui.selectable_value(&mut self.tab, Tab::Settings, "Preferences");
            });
        });

        egui::CentralPanel::default().show(ctx, |ui| match self.tab {
            Tab::Timer => self.timer_ui(ui),
            Tab::Stats => self.stats_ui(ui),
            Tab::Settings => self.settings_ui(ui),
        });
    }
}

impl App {
    fn timer_ui(&mut self, ui: &mut egui::Ui) {
        ui.vertical_centered(|ui| {
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.add_space(ui.available_width() / 2.0 - 140.0);
                for p in [Phase::Work, Phase::ShortBreak, Phase::LongBreak] {
                    if ui.selectable_label(self.phase == p, p.label()).clicked() {
                        self.running = false;
                        self.set_phase(p);
                    }
                }
            });
            ui.add_space(10.0);

            let total = self.phase_len(self.phase).as_secs_f32().max(1.0);
            let left = self.remaining.as_secs();
            let frac = 1.0 - self.remaining.as_secs_f32() / total;
            let color = if self.phase == Phase::Work {
                egui::Color32::from_rgb(230, 90, 70)
            } else {
                egui::Color32::from_rgb(80, 190, 120)
            };
            draw_ring(ui, frac, &format!("{:02}:{:02}", left / 60, left % 60), self.phase.label(), color);

            ui.add_space(14.0);
            ui.horizontal(|ui| {
                ui.add_space(ui.available_width() / 2.0 - 110.0);
                let label = if self.running { "Pause" } else { "Start" };
                if ui.add_sized([70.0, 32.0], egui::Button::new(label)).clicked() {
                    self.running = !self.running;
                    self.last_tick = Instant::now();
                }
                if ui.add_sized([70.0, 32.0], egui::Button::new("Skip")).clicked() {
                    self.finish_phase_skip();
                }
                if ui.add_sized([70.0, 32.0], egui::Button::new("Reset")).clicked() {
                    self.running = false;
                    self.set_phase(self.phase);
                }
            });
            ui.add_space(10.0);
            ui.label(format!("Pomodoros this session: {}", self.completed));
        });
    }

    // Skipping moves to the next phase without recording stats.
    fn finish_phase_skip(&mut self) {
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

    fn stats_ui(&mut self, ui: &mut egui::Ui) {
        let today = Local::now().format("%Y-%m-%d").to_string();
        let t = self.data.stats.get(&today).cloned().unwrap_or_default();
        ui.heading("Today");
        ui.label(format!("{} pomodoros, {} min focused", t.pomodoros, t.minutes));
        ui.add_space(12.0);
        ui.heading("Last 7 days");
        let max = (0..7)
            .map(|i| {
                let d = (Local::now() - chrono::Duration::days(i)).format("%Y-%m-%d").to_string();
                self.data.stats.get(&d).map(|s| s.minutes).unwrap_or(0)
            })
            .max()
            .unwrap_or(0)
            .max(1);
        for i in (0..7).rev() {
            let day = Local::now() - chrono::Duration::days(i);
            let key = day.format("%Y-%m-%d").to_string();
            let m = self.data.stats.get(&key).map(|s| s.minutes).unwrap_or(0);
            ui.horizontal(|ui| {
                ui.label(day.format("%a %d").to_string());
                ui.add(egui::ProgressBar::new(m as f32 / max as f32).text(format!("{m} min")).desired_width(220.0));
            });
        }
        ui.add_space(12.0);
        let total: u32 = self.data.stats.values().map(|s| s.pomodoros).sum();
        ui.label(format!("All time: {total} pomodoros"));
    }

    fn settings_ui(&mut self, ui: &mut egui::Ui) {
        let mut changed = false;
        let s = &mut self.data.settings;
        changed |= ui.add(egui::Slider::new(&mut s.work_min, 1..=120).text("Pomodoro (min)")).changed();
        changed |= ui.add(egui::Slider::new(&mut s.short_min, 1..=60).text("Short break (min)")).changed();
        changed |= ui.add(egui::Slider::new(&mut s.long_min, 1..=120).text("Long break (min)")).changed();
        changed |= ui.add(egui::Slider::new(&mut s.cycles, 1..=10).text("Pomodoros before long break")).changed();
        changed |= ui.checkbox(&mut s.auto_start, "Start next timer automatically").changed();
        if changed {
            self.save();
            if !self.running {
                self.remaining = self.phase_len(self.phase);
            }
        }
    }
}

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([380.0, 480.0]).with_min_inner_size([340.0, 440.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Focus Timer",
        options,
        Box::new(|cc| {
            cc.egui_ctx.set_visuals(egui::Visuals::dark());
            Ok(Box::new(App::new()))
        }),
    )
}
