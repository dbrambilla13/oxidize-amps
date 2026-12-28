//! The chain in a window of its own, with values held in memory: to work on the look without a
//! plugin host. `cargo run -p amp-ui-egui --example preview`
//!
//! `AMP_UI_GRID=<text>` starts from another grid ([`Grid::encode`]), `AMP_UI_WIRING=<text>` with
//! other stereo blocks ([`Grid::encode_wiring`]), and `AMP_UI_STYLE=<0..5>`
//! from another archetype.

use std::collections::HashMap;

use amp_core::Archetype;
use amp_ui::{Binding, BlockKind, Grid, Host};
use eframe::egui;

struct Preview {
    values: HashMap<Binding, f32>,
    archetype: Archetype,
    grid: Grid,
    irs: Vec<String>,
    ir: String,
}

impl Host for Preview {
    fn value(&self, binding: Binding) -> f32 {
        self.values
            .get(&binding)
            .copied()
            .unwrap_or_else(|| self.default_value(binding))
    }
    fn default_value(&self, binding: Binding) -> f32 {
        binding.default_travel()
    }
    fn begin(&mut self, _: Binding) {}
    fn set(&mut self, binding: Binding, value: f32) {
        self.values.insert(binding, value);
    }
    fn end(&mut self, _: Binding) {}
    fn archetype(&self) -> Archetype {
        self.archetype
    }
    fn set_archetype(&mut self, archetype: Archetype) {
        self.archetype = archetype;
    }
    fn grid(&self) -> Grid {
        self.grid
    }
    fn set_grid(&mut self, grid: Grid) {
        self.grid = grid;
    }
    fn files(&self, _: BlockKind) -> &[String] {
        &self.irs
    }
    fn file(&self, _: BlockKind) -> String {
        self.ir.clone()
    }
    fn select_file(&mut self, _: BlockKind, name: &str) {
        self.ir = name.to_owned();
    }
    fn rescan_files(&mut self, _: BlockKind) {}
    fn open_folder(&self, _: BlockKind) {}
    fn file_status(&self, _: BlockKind) -> String {
        format!("Loaded {}", self.ir)
    }
}

impl eframe::App for Preview {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(amp_ui_egui::theme::BLACK)
                    .inner_margin(16.0),
            )
            .show(ui, |ui| amp_ui_egui::chain(ui, self));
    }
}

fn main() -> eframe::Result {
    let env = |name: &str| std::env::var(name).ok();
    let grid = env("AMP_UI_GRID")
        .and_then(|g| Grid::decode_wired(&g, &env("AMP_UI_WIRING").unwrap_or_default()))
        .unwrap_or_default();
    let archetype = env("AMP_UI_STYLE")
        .and_then(|s| s.parse::<usize>().ok())
        .and_then(|i| Archetype::ALL.get(i).copied())
        .unwrap_or(Archetype::BritishCrunch);
    let size = amp_ui_egui::natural_size() + egui::vec2(32.0, 32.0);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size(size),
        ..Default::default()
    };
    eframe::run_native(
        "Oxidize Amps chain",
        options,
        Box::new(move |cc| {
            amp_ui_egui::theme::apply(&cc.egui_ctx);
            Ok(Box::new(Preview {
                values: HashMap::new(),
                archetype,
                grid,
                irs: vec!["4x12 greenback 57.wav".into(), "2x12 blue.wav".into()],
                ir: "4x12 greenback 57.wav".into(),
            }))
        }),
    )
}
