//! The pieces of the window's two bars, the same in the app and the plugin: the logo, the square
//! icon buttons, the dB faders (Input and Output) with their Auto, and the note under a control.

use std::ops::RangeInclusive;

use amp_ir::CalibrationState;
use egui::{
    Align2, Color32, CornerRadius, FontFamily, FontId, Pos2, Rect, Response, RichText, Role, Sense,
    Shape, Stroke, StrokeKind, Ui, Vec2, WidgetInfo, pos2, vec2,
};

use crate::theme::{ACCENT, BLACK, BORDER, DIM, GREY, LETTERING, OFF, WHITE};

/// The height of every button, field and meter in the bars, and the side of the square ones.
pub const BUTTON: f32 = 28.0;

/// The website's logo (`site/logo.svg`): the mark in place of the O, then the lettering.
pub fn logo(ui: &mut Ui) {
    /// Height of the capitals, and of the mark's glass.
    const CAP: f32 = 13.75;
    /// The font's em for one of its capitals.
    const EM: f32 = 1.0 / 0.686;
    let mut job = egui::text::LayoutJob::default();
    let format = egui::TextFormat {
        font_id: FontId::new(CAP * EM, FontFamily::Name(LETTERING.into())),
        extra_letter_spacing: CAP * 0.08,
        color: WHITE,
        ..Default::default()
    };
    job.append("XIDIZE AMPS", 0.0, format);
    let galley = ui.painter().layout_job(job);

    let mark = amp_ui::icon::mark(CAP);
    let (r, w) = mark.ring;
    let side = CAP * 1.04 / (2.0 * r + w);
    let ink = galley.mesh_bounds;
    let (rect, response) =
        ui.allocate_exact_size(vec2(side + CAP * 0.03 + ink.width(), side), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, "Oxidize Amps"));

    let p = ui.painter();
    p.circle_stroke(
        rect.min + Vec2::splat(side * 0.5),
        side * r,
        Stroke::new(side * w, WHITE),
    );
    let at = |(x, y): (f32, f32)| rect.min + vec2(x, y) * side;
    for b in &mark.bars {
        let ink = if b.accent { ACCENT } else { WHITE };
        p.rect_filled(Rect::from_min_max(at(b.min), at(b.max)), 0.0, ink);
    }
    let text = pos2(rect.right() - ink.right(), rect.center().y - ink.center().y);
    p.galley(text, galley, WHITE);
}

/// What an [`icon_button`] shows.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Metronome,
    Tuner,
    Settings,
    Save,
    Previous,
    Next,
}

impl Icon {
    fn paint(self, p: &egui::Painter, c: Pos2, ink: Color32) {
        let stroke = Stroke::new(amp_ui::theme::line::NORMAL, ink);
        let line = |points: &[(f32, f32)]| {
            let points = points.iter().map(|&(x, y)| c + vec2(x, y)).collect();
            p.add(Shape::line(points, stroke));
        };
        let closed = |points: &[(f32, f32)]| {
            let points = points.iter().map(|&(x, y)| c + vec2(x, y)).collect();
            p.add(Shape::closed_line(points, stroke));
        };
        match self {
            Icon::Metronome => {
                closed(&[(-3.0, -8.0), (3.0, -8.0), (6.5, 8.0), (-6.5, 8.0)]);
                line(&[(-5.4, 3.5), (5.4, 3.5)]);
                line(&[(0.0, 3.5), (6.5, -6.0)]);
            }
            Icon::Tuner => {
                // A tuning fork.
                let mut fork = vec![(-4.0, -8.5)];
                fork.extend((0..=8).map(|i| {
                    let a = std::f32::consts::PI * (1.0 - i as f32 / 8.0);
                    (4.0 * a.cos(), -2.0 + 4.0 * a.sin())
                }));
                fork.push((4.0, -8.5));
                line(&fork);
                line(&[(0.0, 2.0), (0.0, 9.0)]);
            }
            Icon::Settings => {
                // A gear of eight teeth: four corners each.
                let teeth: Vec<_> = (0..32)
                    .map(|i| {
                        let r = if i % 4 < 2 { 8.5 } else { 6.2 };
                        let a = (i as f32 - 0.5) * std::f32::consts::TAU / 32.0;
                        (r * a.cos(), r * a.sin())
                    })
                    .collect();
                closed(&teeth);
                p.circle_stroke(c, 2.7, stroke);
            }
            Icon::Save => {
                // A floppy disk: cut corner, shutter, label.
                closed(&[
                    (-7.5, -7.5),
                    (4.5, -7.5),
                    (7.5, -4.5),
                    (7.5, 7.5),
                    (-7.5, 7.5),
                ]);
                line(&[(-3.5, -7.5), (-3.5, -3.0), (3.0, -3.0), (3.0, -7.5)]);
                line(&[(-4.5, 7.5), (-4.5, 1.0), (4.5, 1.0), (4.5, 7.5)]);
            }
            Icon::Previous => line(&[(2.5, -5.0), (-2.5, 0.0), (2.5, 5.0)]),
            Icon::Next => line(&[(-2.5, -5.0), (2.5, 0.0), (-2.5, 5.0)]),
        }
    }
}

/// A square button with an icon in place of a word: `name` is its tooltip and what a screen
/// reader says; `lit` draws it in the accent.
pub fn icon_button(ui: &mut Ui, icon: Icon, name: &str, lit: bool) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(BUTTON), Sense::click());
    let enabled = ui.is_enabled();
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, name));
    let (edge, ink) = if !enabled {
        (DIM, OFF)
    } else if lit {
        (ACCENT, ACCENT)
    } else if response.hovered() || response.has_focus() {
        (WHITE, WHITE)
    } else {
        (BORDER, WHITE)
    };
    // The painter of a disabled `ui` fades what it draws; the colours already say it.
    let p = ui.ctx().layer_painter(ui.layer_id());
    let p = p.with_clip_rect(ui.clip_rect());
    p.rect_stroke(
        rect,
        ui.visuals().widgets.inactive.corner_radius,
        Stroke::new(amp_ui::theme::line::FINE, edge),
        StrokeKind::Inside,
    );
    icon.paint(&p, rect.center(), ink);
    response.on_hover_text(name).on_disabled_hover_text(name)
}

/// A dot on the corner of a button: something behind it needs a look.
pub fn badge(ui: &Ui, button: &Response, ink: Color32) {
    let at = button.rect.right_top() + vec2(-2.0, 2.0);
    ui.painter()
        .circle(at, 4.0, ink, Stroke::new(2.0_f32, BLACK));
}

/// A fader's track: shorter in a narrow window, so the bar's other controls keep their room.
pub fn fader_width(ctx: &egui::Context) -> f32 {
    (ctx.content_rect().width() - 926.0).clamp(72.0, 180.0)
}

/// What a [`fader`] did in this frame. A plugin turns it into the host's gestures; a change
/// without a drag (a click, a typed value, a double click) starts and ends in the same frame.
#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
pub struct FaderEdit {
    pub started: bool,
    pub changed: bool,
    pub ended: bool,
}

/// A horizontal dB fader: name, a track that shows the whole range with a mark at `default`, and
/// the value, to type or to drag finely. The track is `width` wide.
pub fn fader(
    ui: &mut Ui,
    name: &str,
    value: &mut f32,
    range: RangeInclusive<f32>,
    default: f32,
    width: f32,
) -> FaderEdit {
    const THUMB: Vec2 = Vec2::new(9.0, 18.0);
    let (min, max) = (*range.start(), *range.end());
    let before = *value;
    ui.label(RichText::new(name).small().color(GREY));
    let (rect, track) = ui.allocate_exact_size(vec2(width, BUTTON), Sense::click_and_drag());
    // The thumb's centre travels over the track, which stops half a thumb short of each end.
    let (left, right) = (rect.left() + THUMB.x / 2.0, rect.right() - THUMB.x / 2.0);
    let tenth = |v: f32| (v * 10.0).round() / 10.0;
    if let Some(at) = track.interact_pointer_pos()
        && (track.dragged() || track.clicked())
    {
        *value = tenth(egui::remap_clamp(at.x, left..=right, min..=max));
    }
    if track.double_clicked() {
        *value = default;
    }

    let x = |v: f32| egui::remap_clamp(v, min..=max, left..=right);
    let y = rect.center().y;
    let p = ui.painter();
    let fine = Stroke::new(amp_ui::theme::line::FINE, GREY);
    p.line_segment([pos2(left, y), pos2(right, y)], fine);
    for (mark, half) in [(min, 4.0), (default, 6.0), (max, 4.0)] {
        p.line_segment([pos2(x(mark), y - half), pos2(x(mark), y + half)], fine);
    }
    let ink = if track.hovered() || track.dragged() {
        ACCENT
    } else {
        WHITE
    };
    let bold = Stroke::new(amp_ui::theme::line::NORMAL, ink);
    let thumb = Rect::from_center_size(pos2(x(*value), y), THUMB);
    p.line_segment(
        [pos2(left, y), pos2(thumb.left(), y)],
        Stroke::new(3.0, ink),
    );
    p.rect(
        thumb,
        CornerRadius::same(2),
        BLACK,
        bold,
        StrokeKind::Inside,
    );
    track.widget_info(|| WidgetInfo::slider(true, f64::from(before), name));
    let track = track.on_hover_text(format!(
        "{min:+.0} to {max:+.0} dB. Double-click: back to {default:+.1} dB"
    ));

    let number = egui::DragValue::new(value)
        .range(range)
        // Input went up to +30 dB before 0.5.0: a higher value stays until the player moves it.
        .clamp_existing_to_range(false)
        .speed(0.05)
        .fixed_decimals(1)
        .update_while_editing(false)
        .suffix(" dB");
    let number = ui
        .add_sized([62.0, BUTTON], number)
        .on_hover_text("Click to type, drag for fine steps");
    edit(before != *value, &[&track, &number])
}

fn edit(changed: bool, parts: &[&Response]) -> FaderEdit {
    let any = |f: fn(&Response) -> bool| parts.iter().any(|r| f(r));
    let stopped = any(Response::drag_stopped);
    let at_once = changed && !stopped && !any(Response::dragged);
    FaderEdit {
        started: any(Response::drag_started) || at_once,
        changed,
        ended: stopped || at_once,
    }
}

/// The button that listens to the player and sets a level, counting down while it does.
pub fn auto_button(ui: &mut Ui, state: CalibrationState, hover: &str) -> Response {
    let label = match state {
        CalibrationState::Listening(progress) => format!(
            "Play! {:.0} s",
            amp_core::CALIBRATION_SECONDS * (1.0 - progress)
        ),
        _ => "AUTO".to_string(),
    };
    let button = egui::Button::new(RichText::new(label).color(ACCENT));
    ui.add(button.min_size(vec2(0.0, BUTTON)))
        .on_hover_text(hover)
}

/// A framed line right under `anchor`, over the chain: the bars have no room for it.
pub fn note_under(ui: &Ui, anchor: &Response, text: &str) {
    let at = anchor.rect.left_bottom() + vec2(0.0, 6.0);
    crate::presets::bubble(ui, "bar-note", Align2::LEFT_TOP, at, |ui| {
        ui.label(RichText::new(text).small().color(ACCENT));
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Modifiers, PointerButton, RawInput};

    /// Run the fader through frames of pointer moves (`x`, and the button's new state if it
    /// changes) and return the value and what each frame reported.
    fn play(from: f32, frames: &[(f32, Option<bool>)]) -> (f32, Vec<FaderEdit>) {
        let ctx = egui::Context::default();
        let mut value = from;
        let mut edits = Vec::new();
        let mut frame = |events: Vec<Event>, i: usize| {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(600.0, 60.0))),
                time: Some(i as f64 * 0.5),
                events,
                ..Default::default()
            };
            let mut out = FaderEdit::default();
            let mut output = ctx.run_ui(input, |ui| {
                ui.horizontal(|ui| {
                    out = fader(ui, "INPUT", &mut value, -24.0..=24.0, 0.0, 180.0);
                });
            });
            output.textures_delta.clear();
            out
        };
        frame(Vec::new(), 0);
        for (i, &(x, button)) in frames.iter().enumerate() {
            let pos = pos2(x, 14.0);
            let mut events = vec![Event::PointerMoved(pos)];
            events.extend(button.map(|pressed| Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            }));
            edits.push(frame(events, i + 1));
        }
        (value, edits)
    }

    #[test]
    fn a_drag_is_one_gesture_and_a_click_another() {
        let (value, edits) = play(
            0.0,
            &[
                (100.0, None),
                (100.0, Some(true)),
                (130.0, None),
                (900.0, None),
                (900.0, Some(false)),
            ],
        );
        assert_eq!(value, 24.0);
        assert_eq!(edits.iter().filter(|e| e.started).count(), 1);
        assert_eq!(edits.iter().filter(|e| e.ended).count(), 1);
        let started = edits.iter().position(|e| e.started);
        assert!(started <= edits.iter().position(|e| e.changed));
        assert!(started < edits.iter().position(|e| e.ended));

        let (value, edits) = play(
            0.0,
            &[(100.0, None), (100.0, Some(true)), (100.0, Some(false))],
        );
        assert!((-24.0..24.0).contains(&value) && value != 0.0);
        let once = FaderEdit {
            started: true,
            changed: true,
            ended: true,
        };
        assert_eq!(edits.last(), Some(&once));
    }

    #[test]
    fn a_saved_value_past_the_end_stays_until_it_is_moved() {
        let (value, edits) = play(30.0, &[(100.0, None), (300.0, None)]);
        assert_eq!(value, 30.0);
        assert!(edits.iter().all(|e| *e == FaderEdit::default()));
        let (value, _) = play(
            30.0,
            &[(100.0, Some(true)), (900.0, None), (900.0, Some(false))],
        );
        assert_eq!(value, 24.0);
    }
}
