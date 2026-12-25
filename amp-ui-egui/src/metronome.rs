//! The metronome window: a floating box (not a modal, so the amp stays in reach) that starts a
//! click in the output. The same in the app and the plugin.

use std::time::{Duration, Instant};

use amp_ir::{LevelShared, METRO_BEATS, METRO_BPM};
use egui::{Align2, Context, RichText, Stroke};

use crate::theme::{ACCENT, BLACK, DIM, WHITE};

/// Taps further apart than this start a new tap-tempo count.
const TAP_RESET: Duration = Duration::from_secs(2);

pub struct MetronomeWindow {
    pub open: bool,
    pub running: bool,
    bpm: u32,
    beats: u32,
    volume: u32,
    taps: Vec<Instant>,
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
        }
    }
}

impl MetronomeWindow {
    /// Draw the window when open. Call every frame: it also hands the settings to the audio
    /// thread. Closing the window stops the click.
    pub fn show(&mut self, ctx: &Context, levels: &LevelShared) {
        if !self.open {
            self.running = false;
        } else {
            let frame = egui::Frame::popup(&ctx.global_style())
                .fill(BLACK)
                .stroke(Stroke::new(1.5, WHITE))
                .inner_margin(16.0);
            let mut open = self.open;
            egui::Window::new("Metronome")
                .open(&mut open)
                .frame(frame)
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::RIGHT_TOP, [-12.0, 48.0])
                .show(ctx, |ui| {
                    ui.set_width(260.0);
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::DragValue::new(&mut self.bpm)
                                .range(METRO_BPM)
                                .suffix(" bpm"),
                        )
                        .on_hover_text("Drag or double click to type");
                        if ui.button("Tap").on_hover_text("Tap the beat").clicked() {
                            self.tap();
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("Beats per bar");
                        ui.add(egui::DragValue::new(&mut self.beats).range(METRO_BEATS));
                    });
                    ui.horizontal(|ui| {
                        ui.label("Volume");
                        ui.add(
                            egui::DragValue::new(&mut self.volume)
                                .range(0..=100)
                                .suffix("%"),
                        );
                    });
                    ui.add_space(8.0);
                    let (label, colour) = if self.running {
                        ("Stop", ACCENT)
                    } else {
                        ("Start", WHITE)
                    };
                    if ui.button(RichText::new(label).color(colour)).clicked() {
                        self.running = !self.running;
                    }
                    ui.label(RichText::new("The first beat of the bar is higher.").color(DIM));
                });
            self.open = open;
        }
        levels.set_metronome(self.running, self.bpm, self.beats, self.volume);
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
