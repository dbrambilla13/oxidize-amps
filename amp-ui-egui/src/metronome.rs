//! The metronome window: a wind-up metronome in white lines, whose pendulum swings with the
//! click in the output and whose weight sets the tempo, as on the real thing. It floats (it is
//! not a modal), so the amp stays in reach. The same in the app and the plugin.

use std::f32::consts::PI;
use std::time::Duration;

use web_time::Instant;

use amp_ir::{LevelShared, METRO_BEATS, METRO_BPM};
use egui::{
    Align2, Context, CursorIcon, FontId, Mesh, Painter, Pos2, Rect, RichText, Sense, Shape, Stroke,
    StrokeKind, Ui, Vec2, pos2, vec2,
};

use crate::theme::{ACCENT, BLACK, DIM, GREY, MUTED, WHITE};

/// Taps further apart than this start a new tap-tempo count.
const TAP_RESET: Duration = Duration::from_secs(2);
/// The drawing, and the column of controls beside it.
const BODY: Vec2 = vec2(248.0, 316.0);
const CONTROLS: f32 = 216.0;
/// The pendulum's swing either side, in radians.
const SWING: f32 = 0.42;
/// Along the rod, from the pivot: where the weight sits at the slowest and the fastest tempo.
const SLOW: f32 = 226.0;
const FAST: f32 = 62.0;
/// Slices of the pendulum's trail.
const TRAIL: u32 = 16;
/// Tempos written on the scale, on alternate sides.
const SCALE: [u32; 11] = [30, 40, 50, 60, 80, 100, 120, 150, 180, 220, 300];

pub struct MetronomeWindow {
    pub open: bool,
    pub running: bool,
    pub bpm: u32,
    pub beats: u32,
    volume: u32,
    taps: Vec<Instant>,
    /// The pendulum's place in its two-beat swing, `0.0..2.0`: it runs on the window's clock and
    /// is drawn towards the audio's, which moves a whole block at a time.
    swing: f32,
    /// How wide it swings, `0.0..=1.0`: it starts and settles, it does not jump.
    width: f32,
    /// Where the weight is along its travel while it is dragged, finer than a whole bpm.
    held: f32,
}

impl Default for MetronomeWindow {
    fn default() -> Self {
        Self {
            open: false,
            running: false,
            bpm: 100,
            beats: 4,
            volume: 60,
            taps: Vec::new(),
            swing: 0.0,
            width: 0.0,
            held: 0.0,
        }
    }
}

/// The weight's place on its travel, 0 the slowest and 1 the fastest: even steps are even ratios.
fn travel(bpm: u32) -> f32 {
    let (lo, hi) = (*METRO_BPM.start() as f32, *METRO_BPM.end() as f32);
    (bpm as f32 / lo).ln() / (hi / lo).ln()
}

fn tempo(travel: f32) -> u32 {
    let (lo, hi) = (*METRO_BPM.start() as f32, *METRO_BPM.end() as f32);
    (lo * (hi / lo).powf(travel.clamp(0.0, 1.0))).round() as u32
}

/// The tempo's name in a score.
fn marking(bpm: u32) -> &'static str {
    match bpm {
        ..=39 => "Grave",
        40..=59 => "Largo",
        60..=75 => "Adagio",
        76..=107 => "Andante",
        108..=119 => "Moderato",
        120..=155 => "Allegro",
        156..=175 => "Vivace",
        176..=199 => "Presto",
        _ => "Prestissimo",
    }
}

impl MetronomeWindow {
    /// Draw the window when open. Call every frame: it also hands the settings to the audio
    /// thread. Closing the window stops the click.
    pub fn show(&mut self, ctx: &Context, levels: &LevelShared) {
        if self.open {
            let beat = self.follow(ctx, levels);
            let frame = egui::Frame::popup(&ctx.global_style())
                .fill(BLACK)
                .stroke(Stroke::new(1.5, WHITE))
                .inner_margin(16.0);
            egui::Window::new("Metronome")
                .title_bar(false)
                .frame(frame)
                .resizable(false)
                .pivot(Align2::RIGHT_TOP)
                .default_pos(ctx.content_rect().right_top() + vec2(-12.0, 48.0))
                .show(ctx, |ui| self.contents(ui, beat));
        }
        if !self.open {
            self.running = false;
            self.width = 0.0;
        }
        levels.set_metronome(self.running, self.bpm, self.beats, self.volume);
    }

    /// Move the pendulum on by one frame. Returns the beat now sounding, when running.
    fn follow(&mut self, ctx: &Context, levels: &LevelShared) -> Option<u32> {
        let dt = ctx.input(|i| i.stable_dt).min(0.1);
        // Asked for on the last frame, so what the audio says is of this run.
        let running = self.running && levels.metronome_on();
        self.swing += dt * self.bpm as f32 / 60.0;
        let (beat, at) = levels.metronome_at();
        if running {
            // The short way round the two-beat swing.
            let off = (at - self.swing + 1.0).rem_euclid(2.0) - 1.0;
            self.swing += if off.abs() > 0.2 { off } else { off * 0.15 };
        }
        self.swing = self.swing.rem_euclid(2.0);
        let target = if self.running { 1.0 } else { 0.0 };
        self.width += (target - self.width) * (1.0 - (-dt * 5.0).exp());
        if self.running || self.width > 0.005 {
            ctx.request_repaint();
        } else {
            self.width = 0.0;
        }
        running.then_some(beat)
    }

    fn contents(&mut self, ui: &mut Ui, beat: Option<u32>) {
        // So that the window can be dragged by its words.
        ui.style_mut().interaction.selectable_labels = false;
        ui.set_width(BODY.x + 20.0 + CONTROLS);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Metronome").color(ACCENT));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Close").clicked() {
                    self.open = false;
                }
            });
        });
        ui.separator();
        ui.add_space(4.0);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 20.0;
            self.body(ui, beat);
            ui.vertical(|ui| {
                ui.set_width(CONTROLS);
                ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
                self.controls(ui);
            });
        });
    }

    /// The metronome itself. Dragging it up or down slides the weight along the rod.
    fn body(&mut self, ui: &mut Ui, beat: Option<u32>) {
        let (rect, response) = ui.allocate_exact_size(BODY, Sense::click_and_drag());
        let mut response = response.on_hover_cursor(CursorIcon::ResizeVertical);
        if !self.running {
            response = response.on_hover_text("Drag the weight: up is slower, down is faster");
        }
        if response.drag_started() {
            self.held = travel(self.bpm);
        }
        if response.dragged() {
            self.held = (self.held + response.drag_delta().y / (SLOW - FAST)).clamp(0.0, 1.0);
            self.bpm = tempo(self.held);
        }
        let p = ui.painter_at(rect);
        let line = Stroke::new(1.5, WHITE);
        let fine = Stroke::new(1.0, GREY);
        let x = rect.center().x;
        let y = rect.top();
        let pivot = pos2(x, y + 262.0);

        // The case: a pyramid with its front open on the scale, a cap, a plinth and feet.
        let side = |half_top: f32, half_bottom: f32, top: f32, bottom: f32| {
            vec![
                pos2(x - half_top, y + top),
                pos2(x + half_top, y + top),
                pos2(x + half_bottom, y + bottom),
                pos2(x - half_bottom, y + bottom),
            ]
        };
        p.add(Shape::closed_line(side(11.0, 24.0, 5.0, 17.0), line));
        p.add(Shape::closed_line(side(40.0, 90.0, 17.0, 270.0), line));
        p.add(Shape::closed_line(side(32.0, 70.0, 27.0, 238.0), fine));
        // The winding key, on its right side.
        p.line_segment([pos2(x + 81.0, y + 222.0), pos2(x + 91.0, y + 222.0)], line);
        p.rect_stroke(
            Rect::from_center_size(pos2(x + 95.0, y + 222.0), vec2(7.0, 24.0)),
            3,
            line,
            StrokeKind::Middle,
        );

        let now = travel(self.bpm);
        let along = |t: f32| SLOW + (FAST - SLOW) * t;
        for (i, &bpm) in SCALE.iter().enumerate() {
            let at = pivot.y - along(travel(bpm));
            let way = if i % 2 == 0 { -1.0 } else { 1.0 };
            p.line_segment([pos2(x + way * 4.0, at), pos2(x + way * 11.0, at)], fine);
            // Far enough out to be read beside the weight, near enough for the narrow top.
            p.text(
                pos2(x + way * 21.0, at),
                Align2::CENTER_CENTER,
                bpm.to_string(),
                FontId::proportional(9.0),
                MUTED,
            );
        }

        // The tempo in use, on the scale, while the weight is away on its swing.
        let at = pivot.y - along(now);
        for way in [-1.0, 1.0] {
            let tick = [pos2(x + way * 3.0, at), pos2(x + way * 11.0, at)];
            p.line_segment(tick, Stroke::new(2.0, ACCENT));
        }

        // The pendulum passes the middle on the click, where it also rests.
        let angle = |swing: f32| self.width * SWING * (PI * swing).sin();
        let end = |angle: f32, length: f32| pivot + vec2(angle.sin(), -angle.cos()) * length;
        // Where it has just been, fading: a fan of slices from the rod back.
        let mut trail = Mesh::default();
        for i in 0..=TRAIL {
            let back = i as f32 / TRAIL as f32;
            let a = angle(self.swing - 0.3 * back);
            let ink = ACCENT.gamma_multiply(self.width * 0.45 * (1.0 - back).powi(2));
            trail.colored_vertex(end(a, FAST - 30.0), ink.gamma_multiply(0.2));
            trail.colored_vertex(end(a, SLOW + 16.0), ink);
            if i > 0 {
                let v = i * 2;
                trail.add_triangle(v - 2, v - 1, v);
                trail.add_triangle(v - 1, v, v + 1);
            }
        }
        p.add(Shape::mesh(trail));
        let a = angle(self.swing);
        p.line_segment([pivot, end(a, SLOW + 16.0)], Stroke::new(2.0, WHITE));
        let lit = beat.map_or(0.0, |_| (-5.0 * self.swing.fract()).exp());
        let hot = response.hovered() || response.dragged();
        self.weight(&p, end(a, along(now)), a, lit, hot);

        // The plinth, over the pivot.
        let plinth = Rect::from_min_max(pos2(x - 96.0, y + 248.0), pos2(x + 96.0, y + 304.0));
        p.rect(plinth, 2, BLACK, line, StrokeKind::Middle);
        for way in [-1.0, 1.0] {
            let foot = pos2(x + way * 80.0, y + 308.0);
            p.rect_stroke(
                Rect::from_center_size(foot, vec2(18.0, 7.0)),
                2,
                line,
                StrokeKind::Middle,
            );
        }
        self.lamps(&p, plinth, beat, lit);
    }

    /// The sliding weight, lit by the click.
    fn weight(&self, p: &Painter, at: Pos2, angle: f32, lit: f32, hot: bool) {
        let turn = egui::emath::Rot2::from_angle(angle);
        let points: Vec<Pos2> = [(-15.0, -10.0), (15.0, -10.0), (10.0, 10.0), (-10.0, 10.0)]
            .iter()
            .map(|&(x, y)| at + turn * vec2(x, y))
            .collect();
        for (r, glow) in [(30.0, 0.10), (22.0, 0.16)] {
            p.circle_filled(at, r, ACCENT.gamma_multiply(lit * glow));
        }
        let edge = if hot || self.running { ACCENT } else { WHITE };
        let fill = BLACK.lerp_to_gamma(ACCENT, lit);
        p.add(Shape::convex_polygon(points, fill, Stroke::new(1.5, edge)));
    }

    /// One lamp per beat on the plinth, the first (the higher click) in a ring.
    fn lamps(&self, p: &Painter, plinth: Rect, beat: Option<u32>, lit: f32) {
        let gap = (plinth.width() - 24.0) / self.beats.max(8) as f32;
        let left = plinth.center().x - gap * (self.beats - 1) as f32 / 2.0;
        for i in 0..self.beats {
            let at = pos2(left + gap * i as f32, plinth.center().y);
            let on = beat == Some(i);
            if on {
                p.circle_filled(at, 4.5 + 6.0 * lit, ACCENT.gamma_multiply(0.3 * lit));
            }
            p.circle_filled(at, 4.5, if on { ACCENT } else { DIM });
            if i == 0 {
                let ink = if on { ACCENT } else { GREY };
                p.circle_stroke(at, 7.5, Stroke::new(1.0, ink));
            }
        }
    }

    fn controls(&mut self, ui: &mut Ui) {
        ui.label(RichText::new(marking(self.bpm)).color(GREY));
        ui.horizontal(|ui| {
            ui.scope(|ui| {
                // A bare number, not a field, until it is typed in.
                let w = &mut ui.visuals_mut().widgets;
                for w in [&mut w.inactive, &mut w.hovered, &mut w.active] {
                    w.bg_stroke = Stroke::NONE;
                    w.expansion = 0.0;
                }
                w.hovered.fg_stroke.color = ACCENT;
                w.inactive.fg_stroke.color = WHITE;
                ui.visuals_mut().override_text_color = None;
                ui.spacing_mut().button_padding = Vec2::ZERO;
                ui.style_mut().drag_value_text_style = egui::TextStyle::Heading;
                ui.style_mut()
                    .text_styles
                    .insert(egui::TextStyle::Heading, FontId::proportional(68.0));
                ui.add(
                    egui::DragValue::new(&mut self.bpm)
                        .range(METRO_BPM)
                        .speed(0.3),
                )
                .on_hover_text("Drag, or double click to type");
            });
            ui.label(RichText::new("bpm").color(GREY));
        });
        ui.horizontal(|ui| {
            stepper(ui, &mut self.bpm, METRO_BPM, "tempo");
            let tap = egui::Button::new("Tap").min_size(vec2(ui.available_width(), 28.0));
            // On the press, not the release: the finger's timing is the tempo.
            let tap = ui.add(tap).on_hover_text("Tap the beat");
            if tap.contains_pointer() && ui.input(|i| i.pointer.primary_pressed()) {
                self.tap();
            }
        });
        ui.add_space(14.0);
        ui.horizontal(|ui| {
            stepper(ui, &mut self.beats, METRO_BEATS, "bar");
            let beats = if self.beats == 1 { "beat" } else { "beats" };
            ui.label(self.beats.to_string());
            ui.label(RichText::new(format!("{beats} per bar")).color(GREY));
        });
        ui.add_space(14.0);
        self.volume(ui);
        ui.add_space(14.0);
        let size = vec2(ui.available_width(), 40.0);
        let button = if self.running {
            egui::Button::new(RichText::new("Stop").size(16.0).color(BLACK)).fill(ACCENT)
        } else {
            egui::Button::new(RichText::new("Start").size(16.0)).stroke(Stroke::new(1.5, WHITE))
        };
        if ui.add_sized(size, button).clicked() {
            self.running = !self.running;
            if self.running {
                self.swing = 0.0;
            }
        }
    }

    /// The click's volume on a crescendo hairpin, as in a score.
    fn volume(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Volume").color(GREY));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(format!("{}%", self.volume));
            });
        });
        let size = vec2(ui.available_width(), 22.0);
        let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
        if let Some(at) = response.interact_pointer_pos() {
            let v = (at.x - rect.left()) / rect.width();
            self.volume = (v.clamp(0.0, 1.0) * 100.0).round() as u32;
        }
        let p = ui.painter();
        let wedge = |v: f32| {
            let x = rect.left() + rect.width() * v;
            let half = rect.height() / 2.0 * v;
            (
                pos2(x, rect.center().y - half),
                pos2(x, rect.center().y + half),
            )
        };
        let tip = rect.left_center();
        let (top, bottom) = wedge(self.volume as f32 / 100.0);
        p.add(Shape::convex_polygon(
            vec![tip, top, bottom],
            ACCENT,
            Stroke::NONE,
        ));
        let (top, bottom) = wedge(1.0);
        let edge = if response.hovered() { WHITE } else { GREY };
        for end in [top, bottom] {
            p.line_segment([tip, end], Stroke::new(1.5, edge));
        }
    }

    /// Tempo from the last four taps.
    fn tap(&mut self) {
        let now = Instant::now();
        if self.taps.last().is_some_and(|t| now - *t > TAP_RESET) {
            self.taps.clear();
        }
        self.taps.push(now);
        if self.taps.len() > 4 {
            self.taps.remove(0);
        }
        if let [first, .., last] = self.taps[..] {
            let beats = (self.taps.len() - 1) as f32;
            let bpm = 60.0 * beats / (last - first).as_secs_f32().max(1e-3);
            self.bpm = (bpm.round() as u32).clamp(*METRO_BPM.start(), *METRO_BPM.end());
        }
    }
}

/// "−" and "+", one at a time.
fn stepper(ui: &mut Ui, value: &mut u32, range: std::ops::RangeInclusive<u32>, what: &str) {
    for (label, step, hint) in [("−", -1, "Less"), ("+", 1, "More")] {
        let next = value.saturating_add_signed(step);
        let button = egui::Button::new(label).min_size(vec2(32.0, 28.0));
        ui.push_id((what, label), |ui| {
            if ui
                .add_enabled(range.contains(&next), button)
                .on_hover_text(hint)
                .clicked()
            {
                *value = next;
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_weight_goes_back_to_the_tempo_it_shows() {
        for bpm in METRO_BPM {
            assert_eq!(tempo(travel(bpm)), bpm);
        }
        assert_eq!(tempo(-1.0), *METRO_BPM.start());
        assert_eq!(tempo(2.0), *METRO_BPM.end());
    }
}
