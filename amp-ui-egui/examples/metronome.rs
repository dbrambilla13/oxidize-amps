//! The metronome window over a silent audio thread, to work on the look. `cargo run -p
//! amp-ui-egui --example metronome`
//!
//! `AMP_METRO_BPM`, `AMP_METRO_BEATS` set it; `AMP_METRO_STOPPED=1` leaves it at rest.

use std::time::Instant;

use amp_ir::{LevelShared, LevelStage};
use amp_ui_egui::MetronomeWindow;
use eframe::egui;

const RATE: f32 = 48_000.0;
/// A usual buffer: the pendulum must look smooth though the audio moves by blocks.
const BLOCK: usize = 512;

struct Preview {
    window: MetronomeWindow,
    shared: LevelShared,
    stage: LevelStage,
    started: Instant,
    blocks: usize,
}

impl eframe::App for Preview {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        egui::CentralPanel::default().show(ui, |_| {});
        self.window.show(ui.ctx(), &self.shared);
        let due = (self.started.elapsed().as_secs_f32() * RATE) as usize / BLOCK;
        while self.blocks < due {
            self.stage.click(&self.shared, &mut [0.0; BLOCK], None);
            self.blocks += 1;
        }
    }
}

fn main() -> eframe::Result {
    let number = |name| std::env::var(name).ok().and_then(|v| v.parse::<u32>().ok());
    let mut window = MetronomeWindow::default();
    window.open = true;
    window.running = number("AMP_METRO_STOPPED").is_none();
    window.bpm = number("AMP_METRO_BPM").unwrap_or(window.bpm);
    window.beats = number("AMP_METRO_BEATS").unwrap_or(window.beats);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size(egui::vec2(560.0, 470.0)),
        ..Default::default()
    };
    eframe::run_native(
        "Oxidize Amps metronome",
        options,
        Box::new(move |cc| {
            amp_ui_egui::theme::apply(&cc.egui_ctx);
            Ok(Box::new(Preview {
                window,
                shared: LevelShared::default(),
                stage: LevelStage::new(RATE),
                started: Instant::now(),
                blocks: 0,
            }))
        }),
    )
}
