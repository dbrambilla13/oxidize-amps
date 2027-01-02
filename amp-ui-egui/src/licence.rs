//! The licence notice: a strip between the top bar and the chain, once a week. It covers nothing
//! and never touches the sound: only its own Close button waits.

use std::time::{Duration, Instant};

use egui::{Align, Layout, Margin, RichText, Ui, vec2};

use crate::theme::{ACCENT, BLACK};

/// How long the Close button counts down.
const WAIT: Duration = Duration::from_secs(5);
/// Provisional wording: `LICENSE` must say the same before this ships.
const TEXT: &str = "Oxidize Amps is free for personal use. If you earn money from what you \
     record or play with it, now or later, you need a commercial licence.";

/// Keep one per window; `default()` is a window just opened.
#[derive(Default)]
pub struct LicenceNotice {
    checked: bool,
    since: Option<Instant>,
}

impl LicenceNotice {
    /// Call at every frame, after the top bar and before the chain.
    pub fn show(&mut self, ui: &mut Ui, margin: f32) {
        if !self.checked {
            self.checked = true;
            self.since = amp_ir::licence::notice_due().then(Instant::now);
        }
        let Some(since) = self.since else {
            return;
        };
        let left = WAIT.saturating_sub(since.elapsed());
        let frame = egui::Frame::new()
            .fill(BLACK)
            .inner_margin(Margin::symmetric(margin as i8, 0));
        egui::Panel::top("licence")
            .exact_size(40.0)
            .frame(frame)
            .show(ui, |ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let label = if left.is_zero() {
                        "Close".to_owned()
                    } else {
                        ui.ctx().request_repaint_after(Duration::from_millis(100));
                        format!("Close in {}", left.as_secs_f32().ceil())
                    };
                    let button = egui::Button::new(label).min_size(vec2(84.0, crate::BUTTON));
                    if ui.add_enabled(left.is_zero(), button).clicked() {
                        self.since = None;
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.add(egui::Label::new(RichText::new(TEXT).color(ACCENT)).truncate());
                    });
                });
            });
    }
}
