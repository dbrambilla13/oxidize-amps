//! The tuner window: a modal that listens to the input, reads each string at once, and mutes
//! the output while it is open. The same in the app and the plugin.

use std::time::{Duration, Instant};

use amp_core::tuner::{
    DEFAULT_REFERENCE, IN_TUNE_CENTS, MAX_REFERENCE, MIN_REFERENCE, Reading, TUNINGS, Tuner,
    note_name,
};
use amp_ir::LevelShared;
use egui::{Align2, Context, FontId, RichText, Sense, Stroke, Ui, vec2};

use crate::theme::{ACCENT, ALERT, BLACK, BORDER, DIM, GREY, OK, WHITE};

/// How often the input is read: steady enough for the needle, light on the CPU.
const READ_EVERY: Duration = Duration::from_millis(60);
/// The needle's travel either side of the centre, in cents.
const RANGE: f32 = 50.0;

pub struct TunerWindow {
    pub open: bool,
    /// An index into [`TUNINGS`], or `TUNINGS.len()` for the custom one.
    pub tuning: usize,
    /// The custom tuning's strings (MIDI numbers), lowest first; saved when changed.
    pub custom: [u8; 6],
    reference: f32,
    tuner: Tuner,
    reading: Reading,
    samples: Vec<f32>,
    started: Instant,
    last_read: Instant,
}

impl Default for TunerWindow {
    fn default() -> Self {
        let now = Instant::now();
        Self {
            open: false,
            tuning: 0,
            custom: amp_ir::load_custom_tuning().unwrap_or(TUNINGS[0].strings),
            reference: DEFAULT_REFERENCE,
            tuner: Tuner::default(),
            reading: Reading::Silent,
            samples: Vec::new(),
            started: now,
            last_read: now,
        }
    }
}

impl TunerWindow {
    /// Draw the window when open. Call every frame: it also switches the tuner (and with it the
    /// output mute) on and off in `levels`.
    pub fn show(&mut self, ctx: &Context, levels: &LevelShared) {
        if levels.tuner_on() != self.open {
            levels.set_tuner(self.open);
            self.tuner.reset();
            self.reading = Reading::Silent;
        }
        if !self.open {
            return;
        }
        let custom = self.tuning >= TUNINGS.len();
        let (name, strings) = match TUNINGS.get(self.tuning) {
            Some(t) => (t.name, t.strings),
            None => ("Custom", self.custom),
        };
        if self.last_read.elapsed() >= READ_EVERY {
            self.last_read = Instant::now();
            let rate = levels.tuner_input(&mut self.samples);
            if rate > 0.0 {
                self.reading = self.tuner.read(
                    &self.samples,
                    rate,
                    &strings,
                    self.reference,
                    self.started.elapsed().as_secs_f32(),
                );
            }
        }
        ctx.request_repaint_after(READ_EVERY);

        let frame = egui::Frame::popup(&ctx.global_style())
            .fill(BLACK)
            .stroke(Stroke::new(1.5, WHITE))
            .inner_margin(16.0);
        let response = egui::Modal::new(egui::Id::NULL.with("tuner"))
            .frame(frame)
            .show(ctx, |ui| {
                ui.set_width(640.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Tuner").color(ACCENT));
                    ui.label(RichText::new("output muted").small().color(DIM));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Close").clicked() {
                            self.open = false;
                        }
                    });
                });
                ui.separator();
                ui.horizontal(|ui| {
                    egui::ComboBox::from_id_salt("tuning")
                        .selected_text(name)
                        .show_ui(ui, |ui| {
                            for (i, t) in TUNINGS.iter().enumerate() {
                                ui.selectable_value(&mut self.tuning, i, t.name);
                            }
                            ui.selectable_value(&mut self.tuning, TUNINGS.len(), "Custom");
                        });
                    ui.add_space(16.0);
                    ui.label("A4");
                    ui.add(
                        egui::DragValue::new(&mut self.reference)
                            .range(MIN_REFERENCE..=MAX_REFERENCE)
                            .fixed_decimals(0)
                            .suffix(" Hz"),
                    )
                    .on_hover_text("Reference pitch: drag or double click to type");
                });
                ui.add_space(12.0);
                let before = self.custom;
                if custom {
                    // Drag a note to change it; the custom tuning starts as standard.
                    ui.horizontal(|ui| {
                        for note in &mut self.custom {
                            ui.allocate_ui(vec2(96.0, 24.0), |ui| {
                                ui.centered_and_justified(|ui| {
                                    ui.add(
                                        egui::DragValue::new(note)
                                            .range(21..=88)
                                            .speed(0.1)
                                            .custom_formatter(|v, _| note_name(v as i32)),
                                    )
                                    .on_hover_text("Drag to change the note");
                                });
                            });
                        }
                    });
                }
                if self.custom != before {
                    amp_ir::save_custom_tuning(self.custom);
                }
                self.strings(ui, &strings);
            });
        if response.should_close() {
            self.open = false;
        }
    }

    fn strings(&self, ui: &mut Ui, strings: &[u8]) {
        let cents_of = |i: usize| match &self.reading {
            Reading::Single { string, cents } if *string == i => Some(*cents),
            Reading::Strum(all) => all.get(i).copied().flatten(),
            _ => None,
        };
        ui.horizontal(|ui| {
            for (i, &note) in strings.iter().enumerate() {
                let cents = cents_of(i);
                let (rect, _) = ui.allocate_exact_size(vec2(96.0, 190.0), Sense::hover());
                let p = ui.painter_at(rect);
                let colour = match cents {
                    Some(c) if c.abs() <= IN_TUNE_CENTS => OK,
                    Some(_) => ALERT,
                    None => DIM,
                };
                p.text(
                    rect.center_top() + vec2(0.0, 18.0),
                    Align2::CENTER_CENTER,
                    note_name(i32::from(note)),
                    FontId::proportional(24.0),
                    if cents.is_some() { WHITE } else { DIM },
                );
                // Vertical needle: sharp above the middle, flat below.
                let bar = egui::Rect::from_min_max(
                    rect.center_top() + vec2(-6.0, 42.0),
                    rect.center_bottom() + vec2(6.0, -30.0),
                );
                p.rect_stroke(bar, 2, Stroke::new(1.0, BORDER), egui::StrokeKind::Inside);
                p.line_segment(
                    [
                        egui::pos2(bar.left() - 8.0, bar.center().y),
                        egui::pos2(bar.right() + 8.0, bar.center().y),
                    ],
                    Stroke::new(1.5, WHITE),
                );
                if let Some(c) = cents {
                    let y = bar.center().y - c.clamp(-RANGE, RANGE) / RANGE * bar.height() / 2.0;
                    p.circle_filled(egui::pos2(bar.center().x, y), 7.0, colour);
                    let text = if c.abs() <= IN_TUNE_CENTS {
                        "in tune".to_string()
                    } else {
                        format!("{c:+.0}")
                    };
                    p.text(
                        rect.center_bottom() - vec2(0.0, 12.0),
                        Align2::CENTER_CENTER,
                        text,
                        FontId::monospace(16.0),
                        colour,
                    );
                }
            }
        });
        ui.add_space(8.0);
        ui.label(
            RichText::new("Strum all the strings, or pluck one. Sharp is up, flat is down.")
                .color(GREY),
        );
    }
}
