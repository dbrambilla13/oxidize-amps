//! The tuner window over a synthetic guitar, to work on the look. `cargo run -p amp-ui-egui
//! --example tuner`
//!
//! `AMP_TUNER_SCENE=flat|sharp|tuned|silent` picks what is played (one string, `AMP_TUNER_STRING=<0..5>`)
//! and `AMP_TUNER_TUNING=<0..5>`
//! the tuning (5 is the custom one, here with its low string at D2).

use std::f64::consts::TAU;

use amp_core::tuner::{TUNINGS, frequency_of};
use amp_ir::{LevelShared, LevelStage};
use amp_ui_egui::TunerWindow;
use eframe::egui;

const RATE: f32 = 48_000.0;

struct Preview {
    window: TunerWindow,
    shared: LevelShared,
    stage: LevelStage,
    input: Vec<f32>,
}

/// A string with its first four harmonics, `cents` off `midi`.
fn string(midi: u8, cents: f64, out: &mut [f32]) {
    let f = f64::from(frequency_of(f32::from(midi), 440.0)) * 2f64.powf(cents / 1200.0);
    for (i, o) in out.iter_mut().enumerate() {
        let t = i as f64 / f64::from(RATE);
        *o += ((1..=4)
            .map(|h| (TAU * f * f64::from(h) * t).sin() / f64::from(h))
            .sum::<f64>()
            * 0.1) as f32;
    }
}

impl eframe::App for Preview {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        egui::CentralPanel::default().show(ui, |_| {});
        self.window.open = true;
        self.window.show(ui.ctx(), &self.shared);
        // What the audio thread would copy from the guitar.
        self.stage.before(&self.input, &self.shared);
    }
}

fn main() -> eframe::Result {
    let scene = std::env::var("AMP_TUNER_SCENE").unwrap_or_else(|_| "flat".into());
    let tuning = std::env::var("AMP_TUNER_TUNING")
        .ok()
        .and_then(|t| t.parse::<usize>().ok())
        .unwrap_or(0);
    let mut window = TunerWindow::default();
    window.tuning = tuning;
    // Keep the screenshots off the user's saved tuning.
    window.custom = [38, 45, 50, 55, 59, 64];
    let strings = TUNINGS.get(tuning).map_or(window.custom, |t| t.strings);
    let string_index = std::env::var("AMP_TUNER_STRING")
        .ok()
        .and_then(|t| t.parse::<usize>().ok())
        .unwrap_or(2)
        .min(5);
    let mut input = vec![0.0f32; amp_core::tuner::STRUM_SAMPLES];
    let cents = match scene.as_str() {
        "flat" => Some(-12.0),
        "sharp" => Some(18.0),
        "tuned" => Some(0.0),
        _ => None,
    };
    if let Some(cents) = cents {
        string(strings[string_index], cents, &mut input);
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size(egui::vec2(760.0, 460.0)),
        ..Default::default()
    };
    eframe::run_native(
        "Oxidize Amps tuner",
        options,
        Box::new(move |cc| {
            amp_ui_egui::theme::apply(&cc.egui_ctx);
            Ok(Box::new(Preview {
                window,
                shared: LevelShared::default(),
                stage: LevelStage::new(RATE),
                input,
            }))
        }),
    )
}
