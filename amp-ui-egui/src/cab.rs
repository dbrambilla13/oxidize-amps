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

/// Drag anywhere in the picture: `travel` turns the pointer's place into the binding's value.
fn drag(
    ui: &mut Ui,
    host: &mut dyn Host,
    d: &Draw,
    rect: Rect,
    id: Id,
    binding: Binding,
    travel: impl Fn(Pos2) -> f32,
) {
    let Some(response) = interact(ui, d, rect, id, Sense::click_and_drag()) else {
        return;
    };
    if response.drag_started() {
        host.begin(binding);
    }
    if response.dragged()
        && let Some(at) = response.interact_pointer_pos()
    {
        host.set(binding, travel(at).clamp(0.0, 1.0));
    }
    if response.drag_stopped() {
        host.end(binding);
    }
    if response.double_clicked() {
        let default = host.default_value(binding);
        crate::gesture(host, binding, default);
    }
    response.on_hover_text("Drag to move the microphone. Double-click: back to default.");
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
    let (main, minor) = (Stroke::new(xf.s(1.5), WHITE), Stroke::new(xf.s(1.0), GREY));

    let binding = Binding::SimCab(SimControl::Position);
    drag(ui, host, d, area, id, binding, |at| {
        at.distance(first) / (cone * MOVING)
    });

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
    let at = first - vec2(reach * host.value(binding), 0.0);
    let path = [first, first - vec2(reach, 0.0)];
    p.extend(Shape::dashed_line(
        &path,
        Stroke::new(xf.s(1.0), ACCENT),
        xf.s(3.0),
        xf.s(4.0),
    ));
    p.circle(at, xf.s(10.0), BLACK, Stroke::new(xf.s(2.0), ACCENT));
    p.circle_filled(at, xf.s(3.5), ACCENT);
}

pub(crate) fn side(ui: &mut Ui, host: &mut dyn Host, d: &Draw, xf: Xf, control: &Control, id: Id) {
    let area = xf.r(control.rect);
    let (_, _, inches) = simcab::layout(plain(host, SimControl::Box) as usize);
    // From the baffle, on the speaker's axis; the distances are to a scale of their own.
    let origin = pos2(area.left() + xf.s(140.0), area.center().y);
    let at = |x: f32, y: f32| origin + vec2(x, y) * xf.scale;
    let (grille, cm) = (4.0, 5.6);
    let binding = Binding::SimCab(SimControl::Distance);
    drag(ui, host, d, area, id, binding, |pointer| {
        let x = (pointer.x - origin.x) / xf.scale;
        binding.scale().travel(((x - grille) / cm).max(0.1))
    });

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

    let distance = plain(host, SimControl::Distance);
    let away = -plain(host, SimControl::Position) / 100.0 * cone * MOVING;
    let angle = plain(host, SimControl::Angle);
    let (x, amber) = (grille + distance * cm, Stroke::new(xf.s(1.5), ACCENT));
    p.extend(Shape::dashed_line(
        &[at(0.0, away), at(x, away)],
        Stroke::new(xf.s(1.0), ACCENT),
        xf.s(3.0),
        xf.s(4.0),
    ));
    // The microphone turns about its capsule, back end up: it looks towards the cone's centre.
    let (sin, cos) = angle.to_radians().sin_cos();
    let mic = |u: f32, v: f32| at(x + u * cos + v * sin, away - u * sin + v * cos);
    let part = |corners: [(f32, f32); 4]| {
        let points = corners.map(|(u, v)| mic(u, v)).to_vec();
        p.add(Shape::convex_polygon(points, BLACK, amber));
    };
    let block = |u0: f32, u1: f32, v: f32| part([(u0, -v), (u1, -v), (u1, v), (u0, v)]);
    match plain(host, SimControl::Mic) as usize {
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
            p.circle_filled(at(x, away), xf.s(4.0), ACCENT);
        }
    }
    p.text(
        area.right_bottom(),
        Align2::RIGHT_BOTTOM,
        format!(
            "{} · {angle:.0}°",
            binding.scale().format(host.value(binding))
        ),
        xf.font(10.5),
        ACCENT,
    );
}
