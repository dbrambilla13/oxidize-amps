//! The controls of the units that are not pedals ([`amp_ui`]'s racks, boxes and cabinet), and
//! their small pictures for the chain.

use amp_core::{DelayKind, ReverbControls};
use amp_ui::face::{self, Binding, Control, HEADS, REVERB_KINDS, Scale, delay_kind_at};
use amp_ui::{BlockKind, Host};
use egui::{
    Align2, Color32, CornerRadius, Id, Painter, Pos2, Rect, Response, Sense, Shape, Stroke,
    StrokeKind, Ui, pos2, vec2,
};

use crate::theme::{ACCENT, DIM, GREY, OFF, WHITE};
use crate::{Draw, Xf, caption, gesture, interact, turn};

/// The peak at which the level meter reads 0 VU, about 12 dB under full scale, and how fast its
/// needle follows, in seconds.
const VU_ZERO: f32 = 0.25;
const VU_TIME: f32 = 0.12;
/// The end of its scale, at +3 VU.
const VU_TOP: f32 = 1.413;

const TURN_HINT: &str = "Drag up or down (Shift: finer). Double-click: back to default.";

fn on(host: &dyn Host, binding: Binding) -> bool {
    host.value(binding) > 0.5
}

fn flip(host: &mut dyn Host, binding: Binding) {
    let value = if on(host, binding) { 0.0 } else { 1.0 };
    gesture(host, binding, value);
}

fn hovered(response: &Option<Response>) -> bool {
    response.as_ref().is_some_and(Response::hovered)
}

fn clicked(response: &Option<Response>) -> bool {
    response.as_ref().is_some_and(Response::clicked)
}

fn outline(p: &Painter, rect: Rect, radius: f32, stroke: Stroke) {
    let radius = CornerRadius::same(radius.round() as u8);
    p.rect_stroke(rect, radius, stroke, StrokeKind::Middle);
}

/// A point `length` from `from`, `degrees` clockwise from straight up.
fn clock(from: Pos2, degrees: f32, length: f32) -> Pos2 {
    let a = degrees.to_radians();
    from + vec2(a.sin(), -a.cos()) * length
}

fn zigzag(from: Pos2, to: Pos2, height: f32, turns: u8) -> Vec<Pos2> {
    let along = to - from;
    let side = along.normalized().rot90() * height;
    let n = 2 * usize::from(turns);
    let mut points = vec![from];
    for i in 0..n {
        let sign = if i % 2 == 0 { 1.0 } else { -1.0 };
        points.push(from + along * ((i as f32 + 0.5) / n as f32) + side * sign);
    }
    points.push(to);
    points
}

/// The shapes only these units have.
pub(crate) fn shape(p: &Painter, xf: Xf, shape: &face::Shape) {
    let (line, thin) = (
        xf.stroke(face::Ink::Primary),
        xf.stroke(face::Ink::Secondary),
    );
    match *shape {
        face::Shape::Coil {
            from,
            to,
            height,
            turns,
            ink,
        } => {
            let points = zigzag(xf.p(from), xf.p(to), xf.s(height), turns);
            p.add(Shape::line(points, xf.stroke(ink)));
        }
        face::Shape::Rack(rect) => {
            let r = xf.r(rect);
            outline(p, r, xf.s(4.0), line);
            for (edge, inward) in [(r.left(), 1.0), (r.right(), -1.0)] {
                let ear = edge + inward * xf.s(27.0);
                p.line_segment([pos2(ear, r.top()), pos2(ear, r.bottom())], thin);
                for y in [r.top() + xf.s(16.0), r.bottom() - xf.s(16.0)] {
                    let at = pos2(edge + inward * xf.s(13.5), y);
                    let slot = Rect::from_center_size(at, vec2(xf.s(12.0), xf.s(6.0)));
                    outline(p, slot, xf.s(3.0), thin);
                }
            }
        }
        face::Shape::Slats(rect) => {
            let r = xf.r(rect);
            outline(p, r, xf.s(2.0), thin);
            let n = (rect.height() / 9.0).round();
            for i in 1..n as usize {
                let y = r.top() + r.height() * i as f32 / n;
                p.line_segment([pos2(r.left(), y), pos2(r.right(), y)], thin);
            }
        }
        _ => {}
    }
}

pub(crate) fn power(ui: &mut Ui, host: &mut dyn Host, d: &Draw, xf: Xf, control: &Control, id: Id) {
    let Some(binding) = control.binding else {
        return;
    };
    let rect = xf.r(control.rect);
    let response = interact(ui, d, rect, id, Sense::click());
    if clicked(&response) {
        flip(host, binding);
    }
    let lit = on(host, binding);
    let ring = if lit || hovered(&response) {
        ACCENT
    } else {
        GREY
    };
    let r = rect.width() / 2.0;
    d.p.circle_stroke(rect.center(), r * 0.75, Stroke::new(xf.s(1.5), ring));
    if lit {
        d.p.circle_filled(rect.center(), r * 0.45, ACCENT);
    }
    if let Some(response) = response {
        response.on_hover_text("On, or bypassed");
    }
}

pub(crate) fn push(
    ui: &mut Ui,
    host: &mut dyn Host,
    d: &Draw,
    xf: Xf,
    control: &Control,
    id: Id,
    step: u8,
) {
    let Some(binding) = control.binding else {
        return;
    };
    let rect = xf.r(control.rect);
    let scale = binding.scale();
    let response = interact(ui, d, rect, id, Sense::click());
    let lit = |host: &dyn Host| scale.plain(host.value(binding)) as u8 == step;
    if clicked(&response) {
        if scale == Scale::Switch {
            flip(host, binding);
        } else if !lit(host) {
            gesture(host, binding, scale.travel(f32::from(step)));
        }
    }
    let lit = lit(host);
    let edge = if hovered(&response) { ACCENT } else { WHITE };
    outline(&d.p, rect, xf.s(2.0), Stroke::new(xf.s(1.5), edge));
    let lamp = pos2(rect.center().x, rect.top() + rect.height() * 0.28);
    if lit {
        d.p.circle_filled(lamp, xf.s(3.0), ACCENT);
    } else {
        d.p.circle_stroke(lamp, xf.s(3.0), Stroke::new(xf.s(1.0), GREY));
    }
    d.p.text(
        pos2(rect.center().x, rect.top() + rect.height() * 0.68),
        Align2::CENTER_CENTER,
        control.label.to_uppercase(),
        xf.font(9.0),
        if lit { ACCENT } else { WHITE },
    );
}

/// The selected reverb's decay in seconds, with its knob at `travel`.
pub(crate) fn decay_seconds(host: &dyn Host, travel: f32) -> f32 {
    let kind = Binding::ReverbType;
    let kind = kind.scale().plain(host.value(kind)) as usize;
    ReverbControls {
        kind: REVERB_KINDS.get(kind).copied().unwrap_or_default(),
        decay: travel,
        ..ReverbControls::default()
    }
    .rt60()
}

/// What a display shows at `travel`, and how much one press of its arrows adds in the scale's unit.
fn reading(host: &dyn Host, binding: Binding, travel: f32) -> (String, f32) {
    let plain = binding.scale().plain(travel);
    match binding {
        Binding::ReverbDecay => (format!("{:.1}", decay_seconds(host, travel)), 0.1),
        // The micro pitch's: how far its voices are from the note.
        Binding::ModDepth => (
            format!("{:.0}", travel * amp_core::modulation::DETUNE_CENTS),
            0.1,
        ),
        _ => match binding.scale() {
            Scale::Percent => (format!("{:.0}", plain * 10.0), 0.1),
            Scale::Knob => (format!("{plain:.1}"), 0.1),
            _ => (format!("{plain:.0}"), 1.0),
        },
    }
}

/// The bars of a digit: top, right up, right down, bottom, left down, left up, middle.
fn segments(digit: char) -> [bool; 7] {
    let bits: u8 = match digit {
        '0' => 0b0111111,
        '1' => 0b0000110,
        '2' => 0b1011011,
        '3' => 0b1001111,
        '4' => 0b1100110,
        '5' => 0b1101101,
        '6' => 0b1111101,
        '7' => 0b0000111,
        '8' => 0b1111111,
        '9' => 0b1101111,
        _ => 0,
    };
    std::array::from_fn(|i| bits & (1 << i) != 0)
}

/// `text` in seven-segment digits, to the right of `rect`; unlit bars barely show.
fn digits(p: &Painter, xf: Xf, rect: Rect, text: &str, places: usize) {
    let area = rect.shrink2(vec2(rect.height() * 0.16, rect.height() * 0.2));
    let pitch = (area.width() / places as f32).min(area.height() * 0.78);
    let (w, h) = (pitch * 0.6, area.height());
    let mut cells: Vec<(char, bool)> = Vec::new();
    for c in text.chars() {
        match cells.last_mut() {
            Some(last) if c == '.' => last.1 = true,
            _ => cells.push((c, false)),
        }
    }
    let first = area.center().x + pitch * places as f32 / 2.0;
    for i in 0..places {
        let (digit, dot) = cells.iter().rev().nth(i).copied().unwrap_or((' ', false));
        let left = first - pitch * (i as f32 + 0.9);
        // The digits lean a little, as on the originals.
        let at = |x: f32, y: f32| pos2(left + w * x + h * 0.08 * (0.5 - y), area.top() + h * y);
        let bars = [
            [at(0.0, 0.0), at(1.0, 0.0)],
            [at(1.0, 0.0), at(1.0, 0.5)],
            [at(1.0, 0.5), at(1.0, 1.0)],
            [at(0.0, 1.0), at(1.0, 1.0)],
            [at(0.0, 0.5), at(0.0, 1.0)],
            [at(0.0, 0.0), at(0.0, 0.5)],
            [at(0.0, 0.5), at(1.0, 0.5)],
        ];
        for ([a, b], lit) in bars.into_iter().zip(segments(digit)) {
            let gap = (b - a) * 0.09;
            let ink = if lit {
                ACCENT
            } else {
                ACCENT.gamma_multiply(0.1)
            };
            p.line_segment([a + gap, b - gap], Stroke::new(xf.s(2.6), ink));
        }
        if dot {
            p.circle_filled(at(1.33, 1.0), xf.s(1.6), ACCENT);
        }
    }
}

pub(crate) fn readout(
    ui: &mut Ui,
    host: &mut dyn Host,
    d: &Draw,
    xf: Xf,
    control: &Control,
    id: Id,
    arrows: bool,
) {
    let Some(binding) = control.binding else {
        return;
    };
    let whole = xf.r(control.rect);
    let mut display = whole;
    if arrows {
        display.max.y -= xf.s(22.0);
        let button = vec2(xf.s(28.0), xf.s(17.0));
        for (i, up) in [(-1.0, false), (1.0, true)] {
            let at = pos2(
                whole.center().x + i * (button.x / 2.0 + xf.s(3.0)),
                whole.bottom() - button.y / 2.0,
            );
            let rect = Rect::from_center_size(at, button);
            let response = interact(ui, d, rect, id.with(("arrow", up)), Sense::click());
            if clicked(&response) {
                let scale = binding.scale();
                let travel = host.value(binding);
                let step = reading(host, binding, travel).1;
                // From what the display shows, so that a press always moves it by one.
                let shown = (scale.plain(travel) / step).round() + if up { 1.0 } else { -1.0 };
                gesture(host, binding, scale.travel(shown * step));
            }
            let edge = if hovered(&response) { ACCENT } else { GREY };
            outline(&d.p, rect, xf.s(2.0), Stroke::new(xf.s(1.0), edge));
            let (w, h) = (xf.s(4.0), if up { -xf.s(2.5) } else { xf.s(2.5) });
            let tip = vec![at + vec2(-w, -h), at + vec2(w, -h), at + vec2(0.0, h)];
            d.p.add(Shape::convex_polygon(tip, WHITE, Stroke::NONE));
        }
    }
    let response = interact(ui, d, display, id, Sense::click_and_drag());
    let travel = match &response {
        Some(response) => turn(ui, host, response, control, binding),
        None => host.value(binding),
    };
    let edge = if hovered(&response) { ACCENT } else { WHITE };
    outline(&d.p, display, xf.s(3.0), Stroke::new(xf.s(1.5), edge));
    let places = match binding {
        Binding::DelayTime => 4,
        Binding::ModDepth => 2,
        _ => 3,
    };
    digits(&d.p, xf, display, &reading(host, binding, travel).0, places);
    d.p.text(
        pos2(whole.center().x, whole.top() - xf.s(9.0)),
        Align2::CENTER_CENTER,
        control.label.to_uppercase(),
        xf.font(9.5),
        WHITE,
    );
    if let Some(response) = response {
        response.on_hover_text(TURN_HINT);
    }
}

/// The seconds the big needle's scale is marked at, and its swing to each side in degrees.
const DIAL_MARKS: [f32; 6] = [0.7, 1.0, 2.0, 3.0, 4.0, 6.0];
const DIAL_SWING: f32 = 46.0;

pub(crate) fn dial(ui: &mut Ui, host: &mut dyn Host, d: &Draw, xf: Xf, control: &Control, id: Id) {
    let Some(binding) = control.binding else {
        return;
    };
    let rect = xf.r(control.rect);
    let response = interact(ui, d, rect, id, Sense::click_and_drag());
    let travel = match &response {
        Some(response) => turn(ui, host, response, control, binding),
        None => host.value(binding),
    };
    let edge = if hovered(&response) { ACCENT } else { WHITE };
    let p = &d.p;
    outline(p, rect, xf.s(4.0), Stroke::new(xf.s(1.5), edge));
    let pivot = pos2(rect.center().x, rect.bottom() - xf.s(4.0));
    let reach = rect.height() * 0.72;
    let angle = |t: f32| (t * 2.0 - 1.0) * DIAL_SWING;
    let thin = Stroke::new(xf.s(1.0), GREY);
    let arc = (0..=24).map(|i| clock(pivot, angle(i as f32 / 24.0), reach));
    p.add(Shape::line(arc.collect(), thin));
    let (shortest, longest) = (decay_seconds(host, 0.0), decay_seconds(host, 1.0));
    for seconds in DIAL_MARKS {
        let a = angle((seconds / shortest).ln() / (longest / shortest).ln());
        p.line_segment(
            [clock(pivot, a, reach), clock(pivot, a, reach + xf.s(5.0))],
            thin,
        );
        p.text(
            clock(pivot, a, reach + xf.s(12.0)),
            Align2::CENTER_CENTER,
            seconds,
            xf.font(8.5),
            WHITE,
        );
    }
    p.text(
        pivot - vec2(0.0, reach * 0.55),
        Align2::CENTER_CENTER,
        "SECONDS",
        xf.font(8.0),
        GREY,
    );
    p.line_segment(
        [pivot, clock(pivot, angle(travel), reach + xf.s(2.0))],
        Stroke::new(xf.s(1.8), ACCENT),
    );
    p.circle_filled(pivot, xf.s(4.0), WHITE);
    let value = format!("{} {:.1} s", control.label, decay_seconds(host, travel));
    p.text(
        pos2(rect.center().x, rect.bottom() + xf.s(11.0)),
        Align2::CENTER_CENTER,
        value.to_uppercase(),
        xf.font(9.5),
        WHITE,
    );
    if let Some(response) = response {
        response.on_hover_text(TURN_HINT);
    }
}

/// The signal arriving at the delay, on a needle with a real one's weight.
pub(crate) fn vu(ui: &Ui, host: &dyn Host, d: &Draw, xf: Xf, control: &Control, id: Id) {
    let rect = xf.r(control.rect);
    // It rests while the face opens and closes, when the chain behind may draw it twice.
    let peak = if d.editable { host.delay_peak() } else { 0.0 };
    let target = (peak / VU_ZERO / VU_TOP).min(1.05);
    let dt = ui.input(|i| i.stable_dt).min(0.1);
    let mut needle: f32 = ui.data(|m| m.get_temp(id)).unwrap_or_default();
    needle += (target - needle) * (1.0 - (-dt / VU_TIME).exp());
    ui.data_mut(|m| m.insert_temp(id, needle));
    if needle > 0.002 {
        ui.ctx().request_repaint();
    }
    let p = d.p.with_clip_rect(rect.intersect(d.p.clip_rect()));
    outline(&d.p, rect, xf.s(3.0), Stroke::new(xf.s(1.5), WHITE));
    let pivot = pos2(rect.center().x, rect.bottom() + xf.s(4.0));
    let reach = rect.height() * 0.74;
    let angle = |t: f32| (t * 2.0 - 1.0) * 48.0;
    let zero = 1.0 / VU_TOP;
    let arc = |from: f32, to: f32| -> Vec<Pos2> {
        let at = |i| from + (to - from) * i as f32 / 16.0;
        (0..=16)
            .map(|i| clock(pivot, angle(at(i)), reach))
            .collect()
    };
    p.add(Shape::line(arc(0.0, zero), Stroke::new(xf.s(1.0), GREY)));
    p.add(Shape::line(arc(zero, 1.0), Stroke::new(xf.s(2.2), ACCENT)));
    for db in [-20.0f32, -10.0, -5.0, 0.0, 3.0] {
        let a = angle(10f32.powf(db / 20.0) / VU_TOP);
        let ink = if db < 0.0 { GREY } else { ACCENT };
        p.line_segment(
            [clock(pivot, a, reach), clock(pivot, a, reach + xf.s(4.0))],
            Stroke::new(xf.s(1.0), ink),
        );
        p.text(
            clock(pivot, a, reach + xf.s(9.5)),
            Align2::CENTER_CENTER,
            db.abs(),
            xf.font(7.0),
            ink,
        );
    }
    p.text(
        pivot - vec2(0.0, reach * 0.55),
        Align2::CENTER_CENTER,
        control.label.to_uppercase(),
        xf.font(8.0),
        GREY,
    );
    p.line_segment(
        [pivot, clock(pivot, angle(needle), reach + xf.s(2.0))],
        Stroke::new(xf.s(1.5), WHITE),
    );
}

/// The heads that play: with none chosen, the last does.
fn heads(host: &dyn Host) -> [bool; 3] {
    let chosen = std::array::from_fn(|i| on(host, Binding::DelayHead(i as u8)));
    if chosen == [false; 3] {
        [false, false, true]
    } else {
        chosen
    }
}

fn head_names(heads: [bool; 3]) -> String {
    let names = ["1", "2", "3"].into_iter().zip(heads);
    let names: Vec<&str> = names.filter(|(_, on)| *on).map(|(n, _)| n).collect();
    names.join("+")
}

pub(crate) fn tape_loop(host: &dyn Host, d: &Draw, xf: Xf, control: &Control) {
    let r = xf.r(control.rect);
    let p = &d.p;
    let at = |x: f32, y: f32| pos2(r.left() + r.width() * x, r.top() + r.height() * y);
    let (line, thin) = (Stroke::new(xf.s(1.5), WHITE), Stroke::new(xf.s(1.0), GREY));
    outline(p, r, xf.s(4.0), line);
    let run = 0.47;
    let tape = vec![at(0.06, 0.23), at(0.06, run), at(0.94, run), at(0.94, 0.23)];
    p.add(Shape::line(tape, thin));
    let slack: Vec<Pos2> = (0..=60)
        .map(|i| {
            let t = i as f32 / 60.0;
            // The loop lies in the bin over the heads in folds.
            let fold = (t * std::f32::consts::TAU * 5.0).cos();
            at(0.06 + 0.88 * t, 0.17 + 0.06 * fold)
        })
        .collect();
    p.add(Shape::line(slack, thin));
    let playing = heads(host);
    let (shortest, longest) = DelayKind::Tape.time_range();
    let time = Binding::DelayTime;
    let time = time
        .scale()
        .plain(host.value(time))
        .clamp(shortest, longest);
    let head = |x: f32, name: &str, ink: Color32, lit: bool| {
        let body = Rect::from_center_size(at(x, run + 0.12), vec2(xf.s(16.0), xf.s(17.0)));
        if lit {
            p.rect_filled(body, CornerRadius::same(1), ACCENT);
        } else {
            outline(p, body, xf.s(1.0), Stroke::new(xf.s(1.2), ink));
        }
        let ink = if lit { ACCENT } else { ink };
        p.text(at(x, 0.79), Align2::CENTER_CENTER, name, xf.font(8.5), ink);
    };
    head(0.12, "REC", GREY, false);
    let places = amp_core::delay::HEADS;
    for (i, (place, lit)) in places.into_iter().zip(playing).enumerate() {
        let x = 0.12 + 0.76 * place;
        head(x, &(i + 1).to_string(), GREY, lit);
        let ms = format!("{:.0}", time * place);
        let ink = if lit { WHITE } else { DIM };
        p.text(at(x, 0.91), Align2::CENTER_CENTER, ms, xf.font(8.0), ink);
    }
    p.text(
        at(0.12, 0.91),
        Align2::CENTER_CENTER,
        "ms",
        xf.font(8.0),
        GREY,
    );
    caption(
        d,
        xf,
        r,
        &format!("Heads {}", head_names(playing)),
        None,
        WHITE,
    );
}

pub(crate) fn head_select(
    ui: &mut Ui,
    host: &mut dyn Host,
    d: &Draw,
    xf: Xf,
    control: &Control,
    id: Id,
) {
    let rect = xf.r(control.rect);
    let c = rect.center();
    let angle = |i: usize| i as f32 * 44.0 - 132.0;
    let response = interact(ui, d, rect, id, Sense::click_and_drag());
    if let Some(response) = &response
        && (response.clicked() || response.dragged())
        && let Some(pos) = response.interact_pointer_pos()
    {
        let to = |i: usize| (clock(c, angle(i), 1.0) - c).dot(pos - c);
        let nearest = (0..HEADS.len()).max_by(|a, b| to(*a).total_cmp(&to(*b)));
        for (i, head) in nearest
            .map_or(heads(host), |n| HEADS[n])
            .into_iter()
            .enumerate()
        {
            let binding = Binding::DelayHead(i as u8);
            if on(host, binding) != head {
                gesture(host, binding, f32::from(u8::from(head)));
            }
        }
    }
    let playing = heads(host);
    let p = &d.p;
    let r = rect.width() * 0.25;
    let edge = if hovered(&response) { ACCENT } else { WHITE };
    p.circle_stroke(c, r, Stroke::new(xf.s(1.5), edge));
    p.circle_stroke(c, r * 0.62, Stroke::new(xf.s(1.0), GREY));
    for (i, position) in HEADS.into_iter().enumerate() {
        let chosen = position == playing;
        let a = angle(i);
        p.line_segment(
            [clock(c, a, r + xf.s(2.0)), clock(c, a, r + xf.s(6.0))],
            Stroke::new(xf.s(1.2), GREY),
        );
        if chosen {
            p.line_segment(
                [clock(c, a, r * 0.2), clock(c, a, r - xf.s(2.0))],
                Stroke::new(xf.s(2.2), WHITE),
            );
        }
        p.text(
            clock(c, a, r + xf.s(16.0)),
            Align2::CENTER_CENTER,
            head_names(position),
            xf.font(8.5),
            if chosen { ACCENT } else { WHITE },
        );
    }
    caption(d, xf, rect, control.label, None, WHITE);
}

pub(crate) fn half_moon(
    ui: &mut Ui,
    host: &mut dyn Host,
    d: &Draw,
    xf: Xf,
    control: &Control,
    id: Id,
) {
    let Some(binding) = control.binding else {
        return;
    };
    let rect = xf.r(control.rect);
    let response = interact(ui, d, rect, id, Sense::click());
    if clicked(&response) {
        flip(host, binding);
    }
    let fast = on(host, binding);
    let p = &d.p;
    let edge = if hovered(&response) { ACCENT } else { WHITE };
    let r = rect.width() * 0.36;
    let c = pos2(rect.center().x, rect.top() + xf.s(7.0));
    // The plate is the lower half of a disc; the lever crosses it from its centre.
    let mut plate: Vec<Pos2> = (0..=24)
        .map(|i| clock(c, 90.0 + 7.5 * i as f32, r))
        .collect();
    plate.push(clock(c, 90.0, r));
    p.add(Shape::line(plate, Stroke::new(xf.s(1.5), edge)));
    let lever = if fast { 120.0 } else { 240.0 };
    p.line_segment(
        [c, clock(c, lever, r * 1.12)],
        Stroke::new(xf.s(3.0), WHITE),
    );
    p.circle_filled(c, xf.s(3.5), WHITE);
    for (side, name, chosen) in [(-1.0, "SLOW", !fast), (1.0, "FAST", fast)] {
        p.text(
            pos2(c.x + side * r * 0.8, rect.bottom() - xf.s(5.0)),
            Align2::CENTER_CENTER,
            name,
            xf.font(8.5),
            if chosen { ACCENT } else { GREY },
        );
    }
}

/// The unit's small picture, `u` to a chain unit around `c`. False for the ones that are pedals.
pub(crate) fn glyph(
    p: &Painter,
    c: Pos2,
    u: f32,
    ink: Color32,
    kind: BlockKind,
    model: usize,
) -> bool {
    let line = Stroke::new(1.5_f32, ink);
    let thin = Stroke::new(1.0_f32, ink.gamma_multiply(0.7));
    let light = if ink == WHITE { ACCENT } else { OFF };
    let at = |x: f32, y: f32| c + vec2(x, y) * u;
    let rect = |x0: f32, y0: f32, x1: f32, y1: f32| Rect::from_two_pos(at(x0, y0), at(x1, y1));
    let boxed = || {
        outline(p, rect(-37.0, -16.0, 37.0, 20.0), 3.0 * u, line);
        outline(p, rect(-10.0, -21.0, 10.0, -16.0), 2.0 * u, thin);
    };
    let rack = |h: f32| {
        outline(p, rect(-40.0, -h, 40.0, h), 2.0 * u, line);
        for x in [-34.0, 34.0] {
            p.line_segment([at(x, -h), at(x, h)], thin);
        }
        for x in [-37.0, 37.0] {
            for y in [-h + 4.0, h - 4.0] {
                p.circle_filled(at(x, y), 0.9 * u, thin.color);
            }
        }
    };
    let knob = |x: f32, y: f32, r: f32| {
        p.circle_stroke(at(x, y), r * u, thin);
        p.line_segment([at(x, y), at(x + r * 0.6, y - r * 0.6)], thin);
    };
    let display = |r: Rect| p.rect_filled(r, CornerRadius::same(1), light.gamma_multiply(0.8));
    match (kind, model) {
        (BlockKind::Delay, _) => match delay_kind_at(model as f32) {
            DelayKind::Analog => return false,
            DelayKind::Tape => {
                boxed();
                outline(p, rect(-31.0, -10.0, -13.0, 1.0), 1.0 * u, thin);
                p.line_segment([at(-22.0, 1.0), at(-17.0, -7.0)], line);
                for (x, lit) in [(-29.0, true), (-22.0, true), (-15.0, false)] {
                    let ink = if lit { light } else { thin.color };
                    p.circle_filled(at(x, 11.0), 1.8 * u, ink);
                }
                p.circle_stroke(at(4.0, 2.0), 11.0 * u, line);
                p.line_segment([at(4.0, 2.0), at(10.0, -5.0)], line);
                for y in [-5.0, 9.0] {
                    knob(26.0, y, 4.0);
                }
            }
            DelayKind::Digital => {
                rack(14.0);
                display(rect(-28.0, -8.0, 4.0, 5.0));
                for x in [12.0, 23.0] {
                    outline(p, rect(x, -6.0, x + 7.0, 3.0), 1.0 * u, thin);
                }
            }
        },
        // The spring.
        (BlockKind::Reverb, 0) => {
            boxed();
            let coil = zigzag(at(-29.0, -6.0), at(29.0, -6.0), 4.5 * u, 11);
            p.add(Shape::line(coil, thin));
            for x in [-18.0, 0.0, 18.0] {
                knob(x, 10.0, 5.0);
            }
        }
        // The plate.
        (BlockKind::Reverb, 2) => {
            rack(19.0);
            outline(p, rect(-29.0, -13.0, 3.0, 13.0), 1.0 * u, line);
            outline(p, rect(-24.0, -8.0, -2.0, 8.0), 0.0, thin);
            p.circle_stroke(at(19.0, 0.0), 10.0 * u, line);
            p.line_segment([at(19.0, 5.0), at(24.0, -6.0)], Stroke::new(1.5_f32, light));
        }
        (BlockKind::Reverb, _) => {
            rack(19.0);
            display(rect(-28.0, -11.0, -4.0, 0.0));
            for (x, y) in [(6.0, -5.0), (16.0, 3.0), (26.0, -1.0)] {
                p.line_segment([at(x, -13.0), at(x, 13.0)], thin);
                p.rect_filled(rect(x - 3.5, y, x + 3.5, y + 4.0), CornerRadius::ZERO, ink);
            }
        }
        (BlockKind::Modulation, _) => match face::mod_kind_at(model as f32) {
            amp_core::ModulationKind::Detune => {
                rack(13.0);
                knob(-23.0, 0.0, 7.0);
                display(rect(-11.0, -6.0, 11.0, 6.0));
                knob(23.0, 0.0, 7.0);
            }
            amp_core::ModulationKind::Rotary => {
                outline(p, rect(-19.0, -23.0, 19.0, 23.0), 2.0 * u, line);
                for (top, bottom) in [(-19.0, -7.0), (5.0, 19.0)] {
                    outline(p, rect(-14.0, top, 14.0, bottom), 0.0, thin);
                    for i in 1..4 {
                        let y = top + (bottom - top) * i as f32 / 4.0;
                        p.line_segment([at(-14.0, y), at(14.0, y)], thin);
                    }
                }
                p.circle_filled(at(0.0, -1.0), 2.2 * u, light);
            }
            _ => return false,
        },
        _ => return false,
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digits_light_their_bars() {
        let lit = |c| segments(c).into_iter().filter(|s| *s).count();
        let counts: Vec<usize> = ('0'..='9').map(lit).collect();
        assert_eq!(counts, [6, 2, 5, 5, 4, 5, 6, 3, 7, 6]);
        assert_eq!(lit(' '), 0);
    }

    #[test]
    fn head_positions_are_named_once() {
        let mut names: Vec<String> = HEADS.map(head_names).into();
        assert_eq!(names[6], "1+2+3");
        names.sort();
        names.dedup();
        assert_eq!(names.len(), HEADS.len());
    }
}
