//! Draws [`amp_ui`]'s block grid with egui: white lines on black, the signal left to right.
//! [`chain`] has the two views (the chain of tiles and the zoomed module); this file the faces
//! and their controls.
//!
//! Everything shown comes from `amp-ui`; everything changed goes through a [`Host`].

use amp_core::Archetype;
use amp_ui::face::{self, Ink, Shape, TextSize};
use amp_ui::{Binding, BlockKind, Control, ControlKind, Face, Host, faces};
use egui::{
    Align2, Color32, CornerRadius, FontId, Id, Painter, PopupCloseBehavior, Pos2, Rect, Response,
    Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2,
};

mod bar;
mod cab;
mod chain;
mod metronome;
mod presets;
mod tuner;
pub use bar::{
    BUTTON, FaderEdit, Icon, auto_button, badge, fader, fader_width, icon_button, logo, note_under,
};
pub use chain::chain;
pub use metronome::MetronomeWindow;
pub use presets::{Dialog, OVERSAMPLING_HINT, PresetBar, SPEAKER_LOAD_HINT};
pub use tuner::TunerWindow;

/// `amp_ui::theme`'s tokens as egui colours, and egui's own widgets in the same look.
pub mod theme {
    use amp_ui::theme::{self as t, Rgb};
    use egui::epaint::text::{FontInsert, FontPriority, InsertFontFamily};
    use egui::{Color32, FontData, FontFamily, Stroke, Visuals};

    const fn c(rgb: Rgb) -> Color32 {
        Color32::from_rgb(rgb.0, rgb.1, rgb.2)
    }

    pub const BLACK: Color32 = c(t::BLACK);
    pub const WHITE: Color32 = c(t::WHITE);
    pub const GREY: Color32 = c(t::GREY);
    pub const MUTED: Color32 = c(t::MUTED);
    pub const OFF: Color32 = c(t::OFF);
    pub const BORDER: Color32 = c(t::BORDER);
    pub const DIM: Color32 = c(t::DIM);
    pub const RULE: Color32 = c(t::RULE);
    pub const FAINT: Color32 = c(t::FAINT);
    pub const ACCENT: Color32 = c(t::ACCENT);
    pub const ALERT: Color32 = c(t::ALERT);
    pub const OK: Color32 = c(t::OK);

    /// The font of the logo: only the capitals of the name, from Archivo (OFL, in
    /// `packaging/notices/archivo.txt`), semi-bold and expanded.
    pub(crate) const LETTERING: &str = "lettering";

    /// egui's own widgets (sliders, menus, buttons) in the same look, and the logo's font.
    pub fn apply(ctx: &egui::Context) {
        ctx.add_font(FontInsert::new(
            LETTERING,
            FontData::from_static(include_bytes!("../assets/lettering.ttf")),
            vec![InsertFontFamily {
                family: FontFamily::Name(LETTERING.into()),
                priority: FontPriority::Highest,
            }],
        ));
        let mut v = Visuals::dark();
        v.panel_fill = BLACK;
        v.window_fill = BLACK;
        v.extreme_bg_color = BLACK;
        v.window_stroke = Stroke::new(t::line::FINE, WHITE);
        v.override_text_color = Some(WHITE);
        v.selection.bg_fill = ACCENT;
        v.selection.stroke = Stroke::new(t::line::FINE, BLACK);
        for w in [
            &mut v.widgets.inactive,
            &mut v.widgets.hovered,
            &mut v.widgets.active,
            &mut v.widgets.open,
        ] {
            w.bg_fill = BLACK;
            w.weak_bg_fill = BLACK;
        }
        v.widgets.inactive.bg_stroke = Stroke::new(t::line::FINE, BORDER);
        v.widgets.hovered.bg_stroke = Stroke::new(t::line::FINE, WHITE);
        v.widgets.active.bg_stroke = Stroke::new(t::line::FINE, ACCENT);
        v.widgets.noninteractive.bg_stroke = Stroke::new(t::line::FINE, DIM);
        // Also where the system is set to light, which would bring egui's light colours back.
        ctx.set_theme(egui::Theme::Dark);
        ctx.set_visuals(v);
    }
}

use theme::{ACCENT, BLACK, BORDER, DIM, FAINT, GREY, WHITE};

/// Knob turn: -135° to +135° from the top.
const SWEEP: f32 = 270.0;
/// How long a knob's value stays in place of its name after a change, in seconds.
const VALUE_TIME: f64 = 1.0;
/// Pixels of vertical drag for the whole range; Shift is four times finer.
const DRAG_RANGE: f32 = 160.0;

/// A good size for the chain's part of the window: the chain at a readable scale, and room to
/// zoom a pedal to more than its own size.
pub fn natural_size() -> Vec2 {
    vec2(1120.0, 500.0)
}

/// Face units to screen.
#[derive(Clone, Copy)]
struct Xf {
    origin: Pos2,
    scale: f32,
}

impl Xf {
    fn p(&self, p: face::Point) -> Pos2 {
        self.origin + vec2(p.x, p.y) * self.scale
    }
    fn r(&self, r: face::Rect) -> Rect {
        Rect::from_min_max(self.p(r.min), self.p(r.max))
    }
    fn s(&self, v: f32) -> f32 {
        v * self.scale
    }
    fn stroke(&self, ink: Ink) -> Stroke {
        match ink {
            Ink::Primary => Stroke::new(self.s(amp_ui::theme::line::NORMAL), WHITE),
            Ink::Secondary => Stroke::new(self.s(amp_ui::theme::line::FINE), GREY),
            Ink::Faint => Stroke::new(self.s(amp_ui::theme::line::FINE), FAINT),
        }
    }
    fn font(&self, size: f32) -> FontId {
        FontId::proportional(self.s(size))
    }
}

/// How a face is drawn: with which painter (its opacity and clip), whether it takes input and
/// whether its block is stereo.
struct Draw {
    p: Painter,
    editable: bool,
    stereo: bool,
}

/// An outlined button with a label. Returns whether it was clicked.
fn label_button(ui: &mut Ui, p: &Painter, rect: Rect, id: Id, label: &str, font: FontId) -> bool {
    let response = ui.interact(rect, id, Sense::click());
    let edge = if response.hovered() { WHITE } else { BORDER };
    p.rect_stroke(
        rect,
        CornerRadius::same(2),
        Stroke::new(1.0_f32, edge),
        StrokeKind::Inside,
    );
    p.text(rect.center(), Align2::CENTER_CENTER, label, font, WHITE);
    response.clicked()
}

fn draw_face(ui: &mut Ui, host: &mut dyn Host, d: &Draw, xf: Xf, face: &Face, id: Id) {
    let p = &d.p;
    for shape in face.drawing {
        match *shape {
            Shape::Line(a, b, ink) => {
                p.line_segment([xf.p(a), xf.p(b)], xf.stroke(ink));
            }
            Shape::Rect { rect, radius, ink } => {
                p.rect_stroke(
                    xf.r(rect),
                    CornerRadius::same(xf.s(radius).round().min(255.0) as u8),
                    xf.stroke(ink),
                    StrokeKind::Middle,
                );
            }
            Shape::Circle {
                center,
                radius,
                ink,
            } => {
                p.circle_stroke(xf.p(center), xf.s(radius), xf.stroke(ink));
            }
            Shape::Hatch { rect, spacing, ink } => {
                let r = xf.r(rect);
                let clip = p.with_clip_rect(r.intersect(p.clip_rect()));
                let step = xf.s(spacing).max(2.0);
                let mut x = r.left() - r.height();
                while x < r.right() {
                    clip.line_segment(
                        [pos2(x, r.top()), pos2(x + r.height(), r.bottom())],
                        xf.stroke(ink),
                    );
                    x += step;
                }
            }
            Shape::Text {
                at,
                text,
                size,
                ink,
            } => {
                let px = match size {
                    TextSize::Title => 15.0,
                    TextSize::Small => 9.5,
                };
                let colour = match ink {
                    Ink::Primary => WHITE,
                    Ink::Secondary => GREY,
                    Ink::Faint => FAINT,
                };
                p.text(xf.p(at), Align2::CENTER_CENTER, text, xf.font(px), colour);
            }
        }
    }
    for (i, control) in face.controls.iter().enumerate() {
        let id = id.with(("control", i));
        if !d.stereo && control.binding.is_some_and(Binding::stereo_only) {
            continue;
        }
        match control.kind {
            ControlKind::Knob => knob(ui, host, d, xf, control, id),
            ControlKind::Slider => slider(ui, host, d, xf, control, id),
            ControlKind::Toggle => toggle(ui, host, d, xf, control, id),
            ControlKind::Footswitch => footswitch(ui, host, d, xf, control, id),
            ControlKind::Led => led(host, d, xf, control),
            ControlKind::ModelSelect => model_select(ui, host, d, xf, control, id),
            ControlKind::Choice => choice(ui, host, d, xf, control, id),
            ControlKind::Switch => switch(ui, host, d, xf, control, id),
            ControlKind::Menu => menu(ui, host, d, xf, control, id),
            ControlKind::FileSelect(kind) => file_select(ui, host, d, xf, control, id, kind),
            ControlKind::CabFront => cab::front(ui, host, d, xf, control, id),
            ControlKind::CabSide => cab::side(ui, host, d, xf, control, id),
            ControlKind::OpenFolder(kind) => {
                if text_button(ui, d, xf, control, id) {
                    host.open_folder(kind);
                }
            }
            ControlKind::Rescan(kind) => {
                if text_button(ui, d, xf, control, id) {
                    host.rescan_files(kind);
                }
            }
            ControlKind::FileStatus(kind) => {
                let rect = xf.r(control.rect);
                let (text, ink) = if file_missing(host, kind) {
                    let name = kind.display_name();
                    let text = format!("{name} missing: put this file in Folder, then Rescan");
                    (text, ACCENT)
                } else {
                    (host.file_status(kind), GREY)
                };
                p.with_clip_rect(rect.intersect(p.clip_rect())).text(
                    rect.left_center(),
                    Align2::LEFT_CENTER,
                    text,
                    xf.font(9.5),
                    ink,
                );
            }
        }
    }
}

/// Whether the selected block plays a file this computer does not have.
fn file_missing(host: &dyn Host, kind: BlockKind) -> bool {
    let file = host.file(kind);
    !file.is_empty() && !host.files(kind).contains(&file)
}

/// The interaction of a control, or none when the face is only shown.
fn interact(ui: &mut Ui, d: &Draw, rect: Rect, id: Id, sense: Sense) -> Option<Response> {
    d.editable.then(|| ui.interact(rect, id, sense))
}

/// The control's label under it, or `value` in the accent while it changes. Smaller controls get
/// smaller lettering, so neighbours' labels do not meet.
fn caption(d: &Draw, xf: Xf, rect: Rect, label: &str, value: Option<String>, ink: Color32) {
    let size = (rect.width() / xf.scale * 0.3).clamp(9.5, 11.0);
    let at = pos2(rect.center().x, rect.bottom() + xf.s(size + 1.0));
    match value {
        Some(v) => d.p.text(
            at,
            Align2::CENTER_CENTER,
            v,
            FontId::monospace(xf.s(size)),
            ACCENT,
        ),
        None => d.p.text(
            at,
            Align2::CENTER_CENTER,
            label.to_uppercase(),
            xf.font(size),
            ink,
        ),
    };
}

/// Whether a control's value shows in place of its name: while it is changed and for
/// [`VALUE_TIME`] after. Its hint opens above it, clear of the names, and only at rest.
fn shows_value(ui: &Ui, response: &Response, hint: &str) -> bool {
    let now = ui.input(|i| i.time);
    let id = response.id.with("changed");
    if response.dragged() || response.clicked() || response.double_clicked() {
        ui.data_mut(|d| d.insert_temp(id, now));
    }
    let left = ui
        .data(|d| d.get_temp::<f64>(id))
        .map_or(0.0, |at| at + VALUE_TIME - now);
    if left > 0.0 {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_secs_f64(left));
        return true;
    }
    let mut tip = egui::Tooltip::for_enabled(response);
    tip.popup = tip.popup.align(egui::RectAlign::TOP);
    tip.show(|ui| ui.label(hint));
    false
}

fn gesture(host: &mut dyn Host, binding: Binding, value: f32) {
    host.begin(binding);
    host.set(binding, value);
    host.end(binding);
}

fn knob(ui: &mut Ui, host: &mut dyn Host, d: &Draw, xf: Xf, control: &Control, id: Id) {
    let Some(binding) = control.binding else {
        return;
    };
    let rect = xf.r(control.rect);
    let response = interact(ui, d, rect.expand(xf.s(6.0)), id, Sense::click_and_drag());
    let mut shown = control.shown(host.value(binding));
    let mut busy = false;
    let mut changing = false;
    if let Some(response) = &response {
        if response.drag_started() {
            host.begin(binding);
        }
        if response.dragged() {
            let range = if ui.input(|i| i.modifiers.shift) {
                DRAG_RANGE * 4.0
            } else {
                DRAG_RANGE
            };
            shown = (shown - response.drag_delta().y / range).clamp(0.0, 1.0);
            host.set(binding, control.stored(shown));
        }
        if response.drag_stopped() {
            host.end(binding);
        }
        if response.double_clicked() {
            let default = host.default_value(binding);
            gesture(host, binding, default);
            shown = control.shown(default);
        }
        busy = response.dragged() || response.hovered();
        changing = shows_value(
            ui,
            response,
            "Drag up or down (Shift: finer). Double-click: back to default.",
        );
    }

    let (main, minor) = (WHITE, GREY);
    let p = &d.p;
    let c = rect.center();
    let r = rect.width() / 2.0;
    let angle = |v: f32| (-90.0 - SWEEP / 2.0 + v * SWEEP).to_radians();
    let at = |a: f32, dist: f32| c + vec2(a.cos(), a.sin()) * dist;
    for i in 0..=10 {
        let a = angle(i as f32 / 10.0);
        let long = if i % 5 == 0 { 6.0 } else { 4.0 };
        p.line_segment(
            [at(a, r + xf.s(2.0)), at(a, r + xf.s(long))],
            Stroke::new(xf.s(1.2), minor),
        );
    }
    let ring = if busy { ACCENT } else { main };
    p.circle_stroke(c, r, Stroke::new(xf.s(1.5), ring));
    p.circle_stroke(c, (r - xf.s(7.0)).max(1.0), Stroke::new(xf.s(1.0), minor));
    p.line_segment(
        [c, at(angle(shown), r - xf.s(4.0))],
        Stroke::new(xf.s(2.0), main),
    );
    let value = changing.then(|| binding.scale().format(control.stored(shown)));
    caption(d, xf, rect, control.label, value, main);
}

/// A vertical fader: the thumb goes where the pointer is, a double click brings it back.
fn slider(ui: &mut Ui, host: &mut dyn Host, d: &Draw, xf: Xf, control: &Control, id: Id) {
    let Some(binding) = control.binding else {
        return;
    };
    let rect = xf.r(control.rect);
    let response = interact(ui, d, rect.expand(xf.s(4.0)), id, Sense::click_and_drag());
    let mut shown = control.shown(host.value(binding));
    let mut busy = false;
    let mut changing = false;
    // The thumb's centre travels over the track, which stops half a thumb short of each end.
    let thumb = xf.s(5.0);
    let (top, bottom) = (rect.top() + thumb, rect.bottom() - thumb);
    if let Some(response) = &response {
        if response.drag_started() || response.clicked() {
            host.begin(binding);
        }
        if let Some(pos) = response.interact_pointer_pos()
            && (response.dragged() || response.clicked())
        {
            shown = ((bottom - pos.y) / (bottom - top)).clamp(0.0, 1.0);
            host.set(binding, control.stored(shown));
        }
        if response.drag_stopped() || response.clicked() {
            host.end(binding);
        }
        if response.double_clicked() {
            let default = host.default_value(binding);
            gesture(host, binding, default);
            shown = control.shown(default);
        }
        busy = response.dragged() || response.hovered();
        changing = shows_value(ui, response, "Drag up or down. Double-click: back to 0 dB.");
    }
    let p = &d.p;
    let x = rect.center().x;
    let (main, minor) = (WHITE, GREY);
    let ring = if busy { ACCENT } else { main };
    // The track, with a longer mark at the default.
    p.line_segment(
        [pos2(x, top), pos2(x, bottom)],
        Stroke::new(xf.s(1.2), minor),
    );
    let mid = (top + bottom) / 2.0;
    p.line_segment(
        [pos2(x - xf.s(5.0), mid), pos2(x + xf.s(5.0), mid)],
        Stroke::new(xf.s(1.0), minor),
    );
    let y = bottom - shown * (bottom - top);
    let half = rect.width() / 2.0;
    p.rect_filled(
        egui::Rect::from_center_size(pos2(x, y), vec2(half * 2.0, thumb * 1.6)),
        xf.s(2.0),
        crate::theme::BLACK,
    );
    p.rect_stroke(
        egui::Rect::from_center_size(pos2(x, y), vec2(half * 2.0, thumb * 1.6)),
        xf.s(2.0),
        Stroke::new(xf.s(1.5), ring),
        egui::StrokeKind::Inside,
    );
    let value = changing.then(|| binding.scale().format(control.stored(shown)));
    caption(d, xf, rect, control.label, value, main);
}

fn toggle(ui: &mut Ui, host: &mut dyn Host, d: &Draw, xf: Xf, control: &Control, id: Id) {
    let Some(binding) = control.binding else {
        return;
    };
    let rect = xf.r(control.rect);
    let response = interact(ui, d, rect, id, Sense::click());
    if response.as_ref().is_some_and(Response::clicked) {
        let on = host.value(binding) >= 0.5;
        gesture(host, binding, if on { 0.0 } else { 1.0 });
    }
    let on = host.value(binding) >= 0.5;
    let p = &d.p;
    let body = rect.shrink2(vec2(xf.s(6.0), xf.s(2.0)));
    let edge = if response.as_ref().is_some_and(Response::hovered) {
        ACCENT
    } else {
        WHITE
    };
    p.rect_stroke(
        body,
        CornerRadius::same(2),
        Stroke::new(xf.s(1.5), edge),
        StrokeKind::Inside,
    );
    let half = body.height() / 2.0;
    let lever = if on {
        Rect::from_min_max(body.min, pos2(body.max.x, body.min.y + half))
    } else {
        Rect::from_min_max(pos2(body.min.x, body.min.y + half), body.max)
    };
    p.rect_filled(lever.shrink(xf.s(3.0)), CornerRadius::ZERO, WHITE);
    caption(d, xf, rect, control.label, None, WHITE);
}

/// A row of named positions: the chosen one outlined and lit, a click on another picks it.
fn choice(ui: &mut Ui, host: &mut dyn Host, d: &Draw, xf: Xf, control: &Control, id: Id) {
    let Some(binding) = control.binding else {
        return;
    };
    let Some(scale @ face::Scale::Steps(names)) = control.steps() else {
        return;
    };
    let rect = xf.r(control.rect);
    let chosen = scale.plain(control.shown(host.value(binding))) as usize;
    let w = rect.width() / names.len() as f32;
    for (i, name) in names.iter().enumerate() {
        let cell = Rect::from_min_size(
            pos2(rect.left() + i as f32 * w, rect.top()),
            vec2(w, rect.height()),
        )
        .shrink2(vec2(xf.s(1.5), 0.0));
        let response = interact(ui, d, cell, id.with(i), Sense::click());
        if response.as_ref().is_some_and(Response::clicked) && i != chosen {
            gesture(host, binding, control.stored(scale.travel(i as f32)));
        }
        let hovered = response.as_ref().is_some_and(Response::hovered);
        let (edge, ink) = if i == chosen {
            (WHITE, ACCENT)
        } else if hovered {
            (GREY, WHITE)
        } else {
            (DIM, GREY)
        };
        // On the grille, the cloth must not run through the name.
        d.p.rect_filled(cell, CornerRadius::same(2), BLACK);
        d.p.rect_stroke(
            cell,
            CornerRadius::same(2),
            Stroke::new(xf.s(1.0), edge),
            StrokeKind::Inside,
        );
        d.p.text(
            cell.center(),
            Align2::CENTER_CENTER,
            name.to_uppercase(),
            xf.font(8.5),
            ink,
        );
    }
}

/// Two or three named positions as a rocker switch: a box whose lever fills the chosen slot, the
/// names stacked beside it (the chosen one lit). A click on a slot or its name picks it.
fn switch(ui: &mut Ui, host: &mut dyn Host, d: &Draw, xf: Xf, control: &Control, id: Id) {
    let Some(binding) = control.binding else {
        return;
    };
    let Some(scale @ face::Scale::Steps(names)) = control.steps() else {
        return;
    };
    let rect = xf.r(control.rect);
    let chosen = scale.plain(control.shown(host.value(binding))) as usize;
    let slot = rect.height() / names.len() as f32;
    let body = Rect::from_min_size(rect.min, vec2(xf.s(14.0), rect.height()));
    let mut hovered_any = false;
    for (i, name) in names.iter().enumerate() {
        let cell = Rect::from_min_size(
            pos2(rect.left(), rect.top() + i as f32 * slot),
            vec2(rect.width(), slot),
        );
        let response = interact(ui, d, cell, id.with(i), Sense::click());
        if response.as_ref().is_some_and(Response::clicked) && i != chosen {
            gesture(host, binding, control.stored(scale.travel(i as f32)));
        }
        let hovered = response.as_ref().is_some_and(Response::hovered);
        hovered_any |= hovered;
        let ink = if i == chosen {
            ACCENT
        } else if hovered {
            WHITE
        } else {
            GREY
        };
        // On the grille, the cloth must not run through the names.
        d.p.rect_filled(cell, CornerRadius::same(2), BLACK);
        d.p.text(
            pos2(body.right() + xf.s(5.0), cell.center().y),
            Align2::LEFT_CENTER,
            name,
            xf.font(8.5),
            ink,
        );
    }
    let edge = if hovered_any { ACCENT } else { WHITE };
    d.p.rect_stroke(
        body,
        CornerRadius::same(2),
        Stroke::new(xf.s(1.5), edge),
        StrokeKind::Inside,
    );
    let lever = Rect::from_min_size(
        pos2(body.left(), body.top() + chosen as f32 * slot),
        vec2(body.width(), slot),
    );
    d.p.rect_filled(lever.shrink(xf.s(2.5)), CornerRadius::ZERO, WHITE);
}

fn footswitch(ui: &mut Ui, host: &mut dyn Host, d: &Draw, xf: Xf, control: &Control, id: Id) {
    let Some(binding) = control.binding else {
        return;
    };
    let rect = xf.r(control.rect);
    let response = interact(ui, d, rect, id, Sense::click());
    if response.as_ref().is_some_and(Response::clicked) {
        let on = host.value(binding) > 0.5;
        gesture(host, binding, if on { 0.0 } else { 1.0 });
    }
    let c = rect.center();
    let edge = if response.as_ref().is_some_and(Response::hovered) {
        ACCENT
    } else {
        WHITE
    };
    d.p.circle_stroke(c, rect.width() / 2.0, Stroke::new(xf.s(1.5), edge));
    d.p.circle_stroke(c, rect.width() / 3.4, Stroke::new(xf.s(1.5), WHITE));
}

fn led(host: &dyn Host, d: &Draw, xf: Xf, control: &Control) {
    let rect = xf.r(control.rect);
    let lit = control.binding.is_none_or(|b| host.value(b) > 0.5);
    let r = rect.width() / 2.0;
    if lit {
        d.p.circle_filled(rect.center(), r, ACCENT);
    } else {
        d.p.circle_stroke(rect.center(), r, Stroke::new(xf.s(1.2), GREY));
    }
}

/// An outlined button with the control's label. Returns whether it was clicked.
fn text_button(ui: &mut Ui, d: &Draw, xf: Xf, control: &Control, id: Id) -> bool {
    let rect = xf.r(control.rect);
    let response = interact(ui, d, rect, id, Sense::click());
    let edge = if response.as_ref().is_some_and(Response::hovered) {
        WHITE
    } else {
        BORDER
    };
    d.p.rect_stroke(
        rect,
        CornerRadius::same(2),
        Stroke::new(1.0_f32, edge),
        StrokeKind::Inside,
    );
    d.p.text(
        rect.center(),
        Align2::CENTER_CENTER,
        control.label.to_uppercase(),
        xf.font(9.5),
        WHITE,
    );
    response.is_some_and(|r| r.clicked())
}

/// A field that opens a menu below it, when the face is editable.
fn menu_field(
    ui: &mut Ui,
    d: &Draw,
    xf: Xf,
    rect: Rect,
    id: Id,
    draw: impl FnOnce(&Painter, Rect),
    menu: impl FnOnce(&mut Ui),
) {
    let response = interact(ui, d, rect, id, Sense::click());
    let popup = id.with("menu");
    if response.as_ref().is_some_and(Response::clicked) {
        egui::Popup::toggle_id(ui.ctx(), popup);
    }
    let open = response.is_some() && egui::Popup::is_id_open(ui.ctx(), popup);
    let edge = if open || response.as_ref().is_some_and(Response::hovered) {
        ACCENT
    } else {
        WHITE
    };
    let p = &d.p;
    p.rect_filled(rect, CornerRadius::same(2), BLACK);
    p.rect_stroke(
        rect,
        CornerRadius::same(2),
        Stroke::new(xf.s(1.5), edge),
        StrokeKind::Inside,
    );
    draw(p, rect);
    // The chevron.
    let c = pos2(rect.right() - xf.s(12.0), rect.center().y);
    let u = xf.s(3.5);
    let stroke = Stroke::new(xf.s(1.4), WHITE);
    p.line_segment([c + vec2(-u, -u / 2.0), c + vec2(0.0, u / 2.0)], stroke);
    p.line_segment([c + vec2(0.0, u / 2.0), c + vec2(u, -u / 2.0)], stroke);
    if let Some(response) = response {
        egui::Popup::from_response(&response)
            .id(popup)
            .open_memory(None)
            .close_behavior(PopupCloseBehavior::CloseOnClick)
            .show(|ui| {
                ui.set_min_width(rect.width());
                menu(ui);
            });
    }
}

/// A [`face::Scale::Steps`] binding as a drop-down: the current name, the others in the menu.
fn menu(ui: &mut Ui, host: &mut dyn Host, d: &Draw, xf: Xf, control: &Control, id: Id) {
    let Some(binding) = control.binding else {
        return;
    };
    let scale = binding.scale();
    let face::Scale::Steps(names) = scale else {
        return;
    };
    let rect = xf.r(control.rect);
    let current = scale.plain(host.value(binding)) as usize;
    let mut chosen = None;
    menu_field(
        ui,
        d,
        xf,
        rect,
        id,
        |p, rect| {
            p.text(
                pos2(rect.center().x - xf.s(6.0), rect.center().y),
                Align2::CENTER_CENTER,
                names.get(current).copied().unwrap_or("").to_uppercase(),
                xf.font(10.5),
                WHITE,
            );
        },
        |ui| {
            for (i, name) in names.iter().enumerate() {
                if !control.offers.is_empty() && !control.offers.contains(&i) {
                    continue;
                }
                if ui.selectable_label(i == current, *name).clicked() {
                    chosen = Some(i);
                }
            }
        },
    );
    if let Some(i) = chosen.filter(|&i| i != current) {
        gesture(host, binding, scale.travel(i as f32));
    }
}

fn model_select(ui: &mut Ui, host: &mut dyn Host, d: &Draw, xf: Xf, control: &Control, id: Id) {
    let rect = xf.r(control.rect);
    let current = host.archetype();
    let mut chosen = None;
    menu_field(
        ui,
        d,
        xf,
        rect,
        id,
        |p, rect| {
            let x = rect.center().x - xf.s(6.0);
            p.text(
                pos2(x, rect.center().y - xf.s(7.0)),
                Align2::CENTER_CENTER,
                current.display_name().to_uppercase(),
                xf.font(13.0),
                WHITE,
            );
            p.text(
                pos2(x, rect.center().y + xf.s(10.0)),
                Align2::CENTER_CENTER,
                faces::amp_subtitle(current),
                FontId::monospace(xf.s(9.5)),
                GREY,
            );
        },
        |ui| {
            for archetype in Archetype::ALL {
                if ui
                    .selectable_label(archetype == current, archetype.display_name())
                    .clicked()
                {
                    chosen = Some(archetype);
                }
            }
        },
    );
    if let Some(archetype) = chosen.filter(|a| *a != current) {
        host.set_archetype(archetype);
    }
}

const NO_FILE: &str = "None";

fn file_select(
    ui: &mut Ui,
    host: &mut dyn Host,
    d: &Draw,
    xf: Xf,
    control: &Control,
    id: Id,
    kind: BlockKind,
) {
    let rect = xf.r(control.rect);
    d.p.text(
        pos2(rect.left(), rect.top() - xf.s(8.0)),
        Align2::LEFT_CENTER,
        control.label.to_uppercase(),
        xf.font(9.5),
        GREY,
    );
    let current = host.file(kind);
    let shown = if current.is_empty() {
        NO_FILE.to_owned()
    } else {
        current.clone()
    };
    let files = host.files(kind).to_vec();
    let mut chosen = None;
    menu_field(
        ui,
        d,
        xf,
        rect,
        id,
        |p, rect| {
            let text = rect.shrink2(vec2(xf.s(8.0), 0.0));
            let text = Rect::from_min_max(text.min, pos2(text.max.x - xf.s(18.0), text.max.y));
            p.with_clip_rect(text.intersect(p.clip_rect())).text(
                text.left_center(),
                Align2::LEFT_CENTER,
                &shown,
                FontId::monospace(xf.s(11.0)),
                WHITE,
            );
        },
        |ui| {
            egui::ScrollArea::vertical()
                .max_height(260.0)
                .show(ui, |ui| {
                    if ui.selectable_label(current.is_empty(), NO_FILE).clicked() {
                        chosen = Some(String::new());
                    }
                    for name in &files {
                        if ui.selectable_label(*name == current, name).clicked() {
                            chosen = Some(name.clone());
                        }
                    }
                });
        },
    );
    if let Some(name) = chosen.filter(|n| *n != current) {
        host.select_file(kind, &name);
    }
}

/// The output protection's lamp: lit, in the alert colour, for a second after the output was
/// `held` down.
pub fn limit_lamp(ui: &mut Ui, held: bool) -> Response {
    const LIT_S: f64 = 1.0;
    let id = Id::unique("limit lamp");
    let now = ui.input(|i| i.time);
    if held {
        ui.data_mut(|d| d.insert_temp(id, now));
    }
    let last: Option<f64> = ui.data(|d| d.get_temp(id));
    let lit = last.is_some_and(|at| now - at < LIT_S);
    let ink = if lit { theme::ALERT } else { theme::OFF };
    ui.label(egui::RichText::new("LIMIT").small().strong().color(ink))
        .on_hover_text(
            "Lit when the output was too loud, or jumped, and is being held down. \
             If it stays lit, lower Output",
        )
}

/// A level meter: a flat rectangle filling left to right in the accent colour, in the alert
/// colour at full scale, with the level in dB on it. `level_db` is a peak in dBFS.
/// A CPU load meter in the style of [`meter`]: `load` is the audio callback's time over the
/// time its buffer lasts, shown in percent; [`theme::ALERT`] when close to a dropout.
pub fn load_meter(ui: &mut Ui, load: f32, size: Vec2) -> Response {
    use amp_ui::theme::meter::LOAD_ALERT;
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::ZERO, FAINT);
    let fill = load.clamp(0.0, 1.0);
    let level = Rect::from_min_size(rect.min, vec2(rect.width() * fill, rect.height()));
    let ink = if load >= LOAD_ALERT {
        theme::ALERT
    } else {
        ACCENT
    };
    p.rect_filled(level, CornerRadius::ZERO, ink);
    p.rect_stroke(
        rect,
        CornerRadius::ZERO,
        Stroke::new(amp_ui::theme::line::FINE, DIM),
        StrokeKind::Inside,
    );
    let text = format!("{:.0}%", (load * 100.0).min(999.0));
    let text_ink = if fill > 0.5 { BLACK } else { WHITE };
    p.text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        FontId::proportional((rect.height() * 0.7).min(12.0)),
        text_ink,
    );
    response
}

pub fn meter(ui: &mut Ui, level_db: f32, size: Vec2) -> Response {
    use amp_ui::theme::meter::{CLIP_DB, FLOOR_DB, fill};
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::ZERO, FAINT);
    let level = Rect::from_min_size(rect.min, vec2(rect.width() * fill(level_db), rect.height()));
    let ink = if level_db >= CLIP_DB {
        theme::ALERT
    } else {
        ACCENT
    };
    p.rect_filled(level, CornerRadius::ZERO, ink);
    p.rect_stroke(
        rect,
        CornerRadius::ZERO,
        Stroke::new(amp_ui::theme::line::FINE, DIM),
        StrokeKind::Inside,
    );
    let text = if level_db <= FLOOR_DB + 1.0 {
        "—".to_string()
    } else if level_db >= CLIP_DB {
        "CLIP".to_string()
    } else {
        format!("{level_db:.0} dB")
    };
    let text_ink = if fill(level_db) > 0.5 { BLACK } else { WHITE };
    p.text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        FontId::proportional((rect.height() * 0.7).min(12.0)),
        text_ink,
    );
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Modifiers, PointerButton, RawInput};

    #[test]
    fn a_value_shows_while_it_changes_and_then_gives_the_name_back() {
        let ctx = egui::Context::default();
        let frame = |time: f64, x: f32, button: Option<bool>| {
            let pos = pos2(x, 20.0);
            let mut events = vec![Event::PointerMoved(pos)];
            events.extend(button.map(|pressed| Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            }));
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(200.0, 100.0))),
                time: Some(time),
                events,
                ..Default::default()
            };
            let mut shown = false;
            let mut output = ctx.run_ui(input, |ui| {
                let rect = Rect::from_min_size(Pos2::ZERO, vec2(100.0, 40.0));
                let response = ui.interact(rect, Id::unique("knob"), Sense::click_and_drag());
                shown = shows_value(ui, &response, "hint");
            });
            output.textures_delta.clear();
            shown
        };
        frame(0.0, 20.0, None);
        assert!(!frame(0.1, 20.0, None), "only under the pointer");
        frame(0.2, 20.0, Some(true));
        assert!(frame(0.3, 60.0, None), "dragged");
        frame(0.4, 60.0, Some(false));
        assert!(frame(1.0, 150.0, None), "just released");
        assert!(!frame(1.6, 150.0, None), "at rest again");
    }
}
