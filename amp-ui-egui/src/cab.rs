//! The Cab block's two pictures. They show the simulated cabinet as it is set, and dragging the
//! microphone in them moves it.

use amp_core::{SimControl, simcab};
use amp_ui::{Binding, Control, Host};
use egui::{
    Align2, CornerRadius, Id, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Ui, pos2, vec2,
};

use crate::theme::{ACCENT, BLACK, GREY, WHITE};
use crate::{Draw, Xf, interact};

/// Face units per inch of speaker, from the front.
const INCH: f32 = 80.0 / 6.0;
/// The share of a speaker's radius that is cone.
const MOVING: f32 = 0.85;

fn plain(host: &dyn Host, control: SimControl) -> f32 {
    let binding = Binding::SimCab(control);
    binding.scale().plain(host.value(binding))
}

/// One microphone's controls, and the side of its speaker's centre it is drawn on: the first on
/// the left and above, the second on the right and below.
#[derive(Clone, Copy)]
struct Mic {
    name: &'static str,
    /// Its picture, as a [`SimControl::Mic`] choice.
    kind: usize,
    distance: SimControl,
    position: SimControl,
    angle: SimControl,
    side: f32,
}

/// The first microphone, and the second if there is one.
fn mics(host: &dyn Host) -> (Mic, Option<Mic>) {
    let first = Mic {
        name: "1",
        kind: plain(host, SimControl::Mic) as usize,
        distance: SimControl::Distance,
        position: SimControl::Position,
        angle: SimControl::Angle,
        side: -1.0,
    };
    let second = (plain(host, SimControl::Mic2) as usize)
        .checked_sub(1)
        .map(|kind| Mic {
            name: "2",
            kind,
            distance: SimControl::Distance2,
            position: SimControl::Position2,
            angle: SimControl::Angle2,
            side: 1.0,
        });
    (first, second)
}

/// Drag a microphone: the second if the drag starts on its part of the picture (`second_side`).
/// `travel` turns the pointer's place into the value of `control`.
#[allow(clippy::too_many_arguments)]
fn drag(
    ui: &mut Ui,
    host: &mut dyn Host,
    d: &Draw,
    rect: Rect,
    id: Id,
    second_side: impl Fn(Pos2) -> bool,
    control: impl Fn(Mic) -> SimControl,
    travel: impl Fn(Mic, Pos2) -> f32,
) {
    let Some(response) = interact(ui, d, rect, id, Sense::click_and_drag()) else {
        return;
    };
    let (first, second) = mics(host);
    let held = id.with("second");
    if (response.drag_started() || response.double_clicked())
        && let Some(at) = ui
            .input(|i| i.pointer.press_origin())
            .or(response.interact_pointer_pos())
    {
        ui.data_mut(|m| m.insert_temp(held, second_side(at)));
    }
    let on_second = ui.data(|m| m.get_temp(held)).unwrap_or(false);
    let mic = second.filter(|_| on_second).unwrap_or(first);
    let binding = Binding::SimCab(control(mic));
    if response.drag_started() {
        host.begin(binding);
    }
    if response.dragged()
        && let Some(at) = response.interact_pointer_pos()
    {
        host.set(binding, travel(mic, at).clamp(0.0, 1.0));
    }
    if response.drag_stopped() {
        host.end(binding);
    }
    if response.double_clicked() {
        let default = host.default_value(binding);
        crate::gesture(host, binding, default);
    }
    response.on_hover_text("Drag to move a microphone. Double-click: back to default.");
}

pub(crate) fn front(ui: &mut Ui, host: &mut dyn Host, d: &Draw, xf: Xf, control: &Control, id: Id) {
    let area = xf.r(control.rect);
    let (columns, rows, inches) = simcab::layout(plain(host, SimControl::Box) as usize);
    let cone = xf.s(inches * INCH / 2.0);
    let (gap, edge, wood) = (xf.s(12.0), xf.s(18.0), xf.s(16.0));
    let pitch = 2.0 * cone + gap;
    let grille = vec2(columns as f32, rows as f32) * pitch + egui::Vec2::splat(2.0 * edge - gap);
    let grille = Rect::from_center_size(area.center(), grille);
    let first = grille.min + egui::Vec2::splat(edge + cone);
    // The second microphone has the speaker beside the first's, or shares the only one.
    let beside = first + vec2(if columns > 1 { pitch } else { 0.0 }, 0.0);
    let centre = |mic: Mic| if mic.side < 0.0 { first } else { beside };
    let (main, minor) = (Stroke::new(xf.s(1.5), WHITE), Stroke::new(xf.s(1.0), GREY));

    drag(
        ui,
        host,
        d,
        area,
        id,
        |at| at.x > (first.x + beside.x) / 2.0,
        |mic| mic.position,
        |mic, at| at.distance(centre(mic)) / (cone * MOVING),
    );

    let p = &d.p;
    let corner = |r: f32| CornerRadius::same(xf.s(r).round().min(255.0) as u8);
    p.rect_stroke(grille.expand(wood), corner(12.0), main, StrokeKind::Middle);
    p.rect_stroke(grille, corner(3.0), minor, StrokeKind::Middle);
    for row in 0..rows {
        for column in 0..columns {
            let c = first + vec2(column as f32, row as f32) * pitch;
            for (share, line) in [(1.0, main), (MOVING, minor), (0.47, minor), (0.21, main)] {
                p.circle_stroke(c, cone * share, line);
            }
        }
    }
    let reach = cone * MOVING;
    let (one, two) = mics(host);
    for mic in [Some(one), two].into_iter().flatten() {
        let away = |share: f32| centre(mic) + vec2(mic.side * reach * share, 0.0);
        let at = away(host.value(Binding::SimCab(mic.position)));
        p.extend(Shape::dashed_line(
            &[centre(mic), away(1.0)],
            Stroke::new(xf.s(1.0), ACCENT),
            xf.s(3.0),
            xf.s(4.0),
        ));
        p.circle(at, xf.s(10.0), BLACK, Stroke::new(xf.s(2.0), ACCENT));
        p.text(at, Align2::CENTER_CENTER, mic.name, xf.font(11.0), ACCENT);
    }
}

pub(crate) fn side(ui: &mut Ui, host: &mut dyn Host, d: &Draw, xf: Xf, control: &Control, id: Id) {
    let area = xf.r(control.rect);
    let (_, _, inches) = simcab::layout(plain(host, SimControl::Box) as usize);
    // From the baffle, on the speaker's axis; the distances are to a scale of their own.
    let origin = pos2(area.left() + xf.s(140.0), area.center().y);
    let at = |x: f32, y: f32| origin + vec2(x, y) * xf.scale;
    let (grille, cm) = (4.0, 5.6);
    drag(
        ui,
        host,
        d,
        area,
        id,
        |pointer| pointer.y > origin.y,
        |mic| mic.distance,
        |mic, pointer| {
            let x = (pointer.x - origin.x) / xf.scale;
            Binding::SimCab(mic.distance)
                .scale()
                .travel(((x - grille) / cm).max(0.1))
        },
    );

    let cone = inches * 4.8;
    let half = cone + 14.0;
    let size = 2f32.powf((plain(host, SimControl::Volume) - 5.0) / 15.0);
    let depth = 95.0 * size * (inches + 8.0) / 20.0;
    let p = &d.p;
    let main = Stroke::new(xf.s(1.5), WHITE);
    let line = |points: Vec<Pos2>, stroke: Stroke| {
        p.add(Shape::line(points, stroke));
    };
    for up in [-1.0, 1.0] {
        line(
            vec![
                at(-depth, up * half),
                at(0.0, up * half),
                at(0.0, up * cone),
            ],
            main,
        );
        // The back: whole, with a slot in the middle, or none.
        let open = match plain(host, SimControl::Back) as usize {
            0 => 0.0,
            1 => 0.45 * half,
            _ => half,
        };
        line(vec![at(-depth, up * half), at(-depth, up * open)], main);
        line(vec![at(0.0, up * cone), at(-22.0, up * 11.0)], main);
    }
    line(vec![at(-22.0, -11.0), at(-22.0, 11.0)], main);
    p.rect_stroke(
        Rect::from_min_max(at(-40.0, -17.0), at(-22.0, 17.0)),
        CornerRadius::ZERO,
        Stroke::new(xf.s(1.0), GREY),
        StrokeKind::Middle,
    );

    let (one, two) = mics(host);
    for mic in [Some(one), two].into_iter().flatten() {
        let away = mic.side * plain(host, mic.position) / 100.0 * cone * MOVING;
        let angle = plain(host, mic.angle);
        let x = grille + plain(host, mic.distance) * cm;
        p.extend(Shape::dashed_line(
            &[at(0.0, away), at(x, away)],
            Stroke::new(xf.s(1.0), ACCENT),
            xf.s(3.0),
            xf.s(4.0),
        ));
        draw_mic(d, xf, mic, at(x, away), angle);
        let binding = Binding::SimCab(mic.distance);
        let (corner, align) = if mic.side < 0.0 {
            (area.right_top(), Align2::RIGHT_TOP)
        } else {
            (area.right_bottom(), Align2::RIGHT_BOTTOM)
        };
        p.text(
            corner,
            align,
            format!(
                "{}: {} · {angle:.0}°",
                mic.name,
                binding.scale().format(host.value(binding))
            ),
            xf.font(10.5),
            ACCENT,
        );
    }
}

/// A microphone from the side, its capsule at `at`. It turns about the capsule, back end away
/// from the axis: it looks towards the cone's centre.
fn draw_mic(d: &Draw, xf: Xf, mic: Mic, at: Pos2, angle: f32) {
    let p = &d.p;
    let (sin, cos) = (mic.side * angle.to_radians()).sin_cos();
    let part = |corners: [(f32, f32); 4]| {
        let points = corners
            .map(|(u, v)| at + vec2(u * cos - v * sin, u * sin + v * cos) * xf.scale)
            .to_vec();
        p.add(Shape::convex_polygon(
            points,
            BLACK,
            Stroke::new(xf.s(1.5), ACCENT),
        ));
    };
    let block = |u0: f32, u1: f32, v: f32| part([(u0, -v), (u1, -v), (u1, v), (u0, v)]);
    match mic.kind {
        // A handheld dynamic, a large one, a ribbon and a condenser on their sides, a point.
        0 => {
            block(0.0, 18.0, 7.0);
            part([(18.0, -6.0), (62.0, -4.5), (62.0, 4.5), (18.0, 6.0)]);
        }
        1 => {
            block(0.0, 22.0, 11.0);
            block(22.0, 60.0, 9.0);
        }
        2 => block(0.0, 14.0, 26.0),
        3 => {
            block(0.0, 24.0, 16.0);
            block(6.0, 18.0, 28.0);
        }
        _ => {
            p.circle_filled(at, xf.s(4.0), ACCENT);
        }
    }
}
