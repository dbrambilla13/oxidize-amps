//! The effects whose originals are not pedals: rack units, boxes and a cabinet, each with the shape
//! a guitarist knows it by. References in comments only, as in [`crate::faces`].

use amp_core::ReverbKind;

use crate::face::{Binding, Control, ControlKind, Face, Ink, Rect, Shape, TextSize, pt};

/// They are laid out 920 wide and drawn as wide as an amp's head, so their lettering matches.
const M: f32 = crate::faces::HEAD_W / 920.0;

const fn r(x0: f32, y0: f32, x1: f32, y1: f32) -> Rect {
    Rect::new(x0 * M, y0 * M, x1 * M, y1 * M)
}

const fn line(x0: f32, y0: f32, x1: f32, y1: f32) -> Shape {
    Shape::Line(pt(x0 * M, y0 * M), pt(x1 * M, y1 * M), Ink::Secondary)
}

const fn frame(rect: Rect, radius: f32, ink: Ink) -> Shape {
    Shape::Rect {
        rect,
        radius: radius * M,
        ink,
    }
}

const fn coil(x0: f32, y0: f32, x1: f32, y1: f32, height: f32, turns: u8) -> Shape {
    Shape::Coil {
        from: pt(x0 * M, y0 * M),
        to: pt(x1 * M, y1 * M),
        height: height * M,
        turns,
        ink: Ink::Secondary,
    }
}

/// A name plate `w` wide: its frame, the name and the number under it.
const fn plate(x: f32, y: f32, w: f32, name: &'static str, number: &'static str) -> [Shape; 3] {
    let center = (x + w / 2.0) * M;
    [
        frame(r(x, y, x + w, y + 50.0), 2.0, Ink::Primary),
        Shape::Text {
            at: pt(center, (y + 18.0) * M),
            text: name,
            size: TextSize::Plate,
            ink: Ink::Primary,
        },
        Shape::Text {
            at: pt(center, (y + 38.0) * M),
            text: number,
            size: TextSize::Small,
            ink: Ink::Secondary,
        },
    ]
}

const fn knob(label: &'static str, x: f32, y: f32, radius: f32, binding: Binding) -> Control {
    Control::knob(label, x * M, y * M, radius * M, binding)
}

const fn power(x: f32, y: f32, binding: Binding) -> Control {
    let rect = r(x - 17.0, y - 17.0, x + 17.0, y + 17.0);
    Control::widget(ControlKind::Power, "Power", rect).bound(binding)
}

const fn readout(label: &'static str, arrows: bool, rect: Rect, binding: Binding) -> Control {
    Control::widget(ControlKind::Readout { arrows }, label, rect).bound(binding)
}

const fn face(
    height: f32,
    drawing: &'static [Shape],
    controls: &'static [Control],
    power: Binding,
) -> Face {
    Face {
        width: 920.0 * M,
        height: height * M,
        drawing,
        controls,
        power: Some(power),
    }
}

/// Reference: Roland RE-201 Space Echo.
static TAPE_DRAWING: [Shape; 6] = {
    let [a, b, c] = plate(50.0, 172.0, 164.0, "Tape Echo", "201");
    [
        frame(r(400.0, 8.0, 520.0, 26.0), 9.0, Ink::Primary),
        frame(r(6.0, 26.0, 914.0, 324.0), 16.0, Ink::Primary),
        frame(r(26.0, 46.0, 894.0, 304.0), 6.0, Ink::Secondary),
        a,
        b,
        c,
    ]
};
static TAPE: [Control; 9] = [
    Control::widget(ControlKind::Vu, "Level", r(50.0, 70.0, 214.0, 162.0)),
    power(74.0, 254.0, Binding::DelayOn),
    Control::widget(
        ControlKind::Toggle,
        "Ping-pong",
        r(148.0, 226.0, 190.0, 270.0),
    )
    .bound(Binding::DelayPingPong),
    Control::widget(ControlKind::TapeLoop, "Heads", r(240.0, 70.0, 476.0, 220.0)),
    Control::widget(
        ControlKind::HeadSelect,
        "Head select",
        r(486.0, 74.0, 682.0, 262.0),
    ),
    knob("Time", 734.0, 104.0, 26.0, Binding::DelayTime),
    knob("Feedback", 838.0, 104.0, 26.0, Binding::DelayFeedback),
    knob("Tone", 734.0, 218.0, 26.0, Binding::DelayTone),
    knob("Mix", 838.0, 218.0, 26.0, Binding::DelayMix),
];

/// Reference: TC Electronic 2290.
static DIGITAL_DRAWING: [Shape; 4] = {
    let [a, b, c] = plate(70.0, 164.0, 200.0, "Digital Delay", "2290");
    [Shape::Rack(r(6.0, 6.0, 914.0, 222.0)), a, b, c]
};
static DIGITAL: [Control; 6] = [
    readout(
        "Time ms",
        true,
        r(70.0, 42.0, 270.0, 152.0),
        Binding::DelayTime,
    ),
    readout(
        "Feedback",
        true,
        r(296.0, 42.0, 420.0, 152.0),
        Binding::DelayFeedback,
    ),
    readout(
        "Tone",
        true,
        r(444.0, 42.0, 568.0, 152.0),
        Binding::DelayTone,
    ),
    readout(
        "Mix %",
        true,
        r(592.0, 42.0, 716.0, 152.0),
        Binding::DelayMix,
    ),
    Control::widget(
        ControlKind::Push(1),
        "Ping-pong",
        r(740.0, 62.0, 850.0, 114.0),
    )
    .bound(Binding::DelayPingPong),
    power(795.0, 152.0, Binding::DelayOn),
];

/// Reference: Lexicon 224 and 480L, whose remote has faders. Room and Hall are its programs.
static HALL_DRAWING: [Shape; 5] = {
    let [a, b, c] = plate(70.0, 180.0, 214.0, "Digital Reverb", "224");
    [
        Shape::Rack(r(6.0, 6.0, 914.0, 258.0)),
        frame(r(484.0, 28.0, 850.0, 236.0), 6.0, Ink::Secondary),
        a,
        b,
        c,
    ]
};
static HALL: [Control; 7] = [
    readout(
        "Decay, seconds",
        false,
        r(70.0, 54.0, 284.0, 142.0),
        Binding::ReverbDecay,
    ),
    program("Room", ReverbKind::Room, 42.0),
    program("Hall", ReverbKind::Hall, 118.0),
    power(384.0, 208.0, Binding::ReverbOn),
    fader("Decay", 552.0, Binding::ReverbDecay),
    fader("Tone", 667.0, Binding::ReverbTone),
    fader("Mix", 782.0, Binding::ReverbMix),
];

const fn program(label: &'static str, kind: ReverbKind, y: f32) -> Control {
    let rect = r(326.0, y, 442.0, y + 58.0);
    Control::widget(ControlKind::Push(kind as u8), label, rect).bound(Binding::ReverbType)
}

const fn fader(label: &'static str, x: f32, binding: Binding) -> Control {
    let rect = r(x - 19.0, 46.0, x + 19.0, 206.0);
    Control::widget(ControlKind::Slider, label, rect).bound(binding)
}

/// Reference: EMT 140: the steel sheet hung from its frame, and the damper's meter.
static PLATE_DRAWING: [Shape; 15] = {
    let [a, b, c] = plate(662.0, 34.0, 188.0, "Plate Reverb", "140");
    [
        Shape::Rack(r(6.0, 6.0, 914.0, 268.0)),
        frame(r(68.0, 34.0, 338.0, 206.0), 2.0, Ink::Primary),
        frame(r(96.0, 58.0, 310.0, 182.0), 0.0, Ink::Secondary),
        coil(73.0, 38.0, 96.0, 58.0, 5.0, 4),
        coil(333.0, 38.0, 310.0, 58.0, 5.0, 4),
        coil(73.0, 202.0, 96.0, 182.0, 5.0, 4),
        coil(333.0, 202.0, 310.0, 182.0, 5.0, 4),
        // The driver, with its waves, and the two pickups.
        circle(192.0, 122.0, 6.0, Ink::Primary),
        circle(192.0, 122.0, 22.0, Ink::Secondary),
        circle(192.0, 122.0, 40.0, Ink::Faint),
        circle(128.0, 96.0, 4.0, Ink::Primary),
        circle(276.0, 150.0, 4.0, Ink::Primary),
        a,
        b,
        c,
    ]
};

const fn circle(x: f32, y: f32, radius: f32, ink: Ink) -> Shape {
    Shape::Circle {
        center: pt(x * M, y * M),
        radius: radius * M,
        ink,
    }
}

static PLATE: [Control; 4] = [
    Control::widget(ControlKind::Dial, "Decay", r(370.0, 34.0, 630.0, 206.0))
        .bound(Binding::ReverbDecay),
    knob("Tone", 704.0, 142.0, 28.0, Binding::ReverbTone),
    knob("Mix", 806.0, 142.0, 28.0, Binding::ReverbMix),
    power(203.0, 230.0, Binding::ReverbOn),
];

/// Reference: Fender 6G15, the reverb in a box of its own on top of the amp.
static SPRING_DRAWING: [Shape; 16] = {
    let [a, b, c] = plate(52.0, 72.0, 220.0, "Spring Reverb", "63");
    [
        frame(r(400.0, 8.0, 520.0, 26.0), 9.0, Ink::Primary),
        frame(r(6.0, 26.0, 914.0, 288.0), 16.0, Ink::Primary),
        frame(r(26.0, 46.0, 894.0, 268.0), 6.0, Ink::Secondary),
        a,
        b,
        c,
        frame(r(52.0, 142.0, 272.0, 242.0), 4.0, Ink::Secondary),
        frame(r(62.0, 161.0, 74.0, 175.0), 1.0, Ink::Primary),
        frame(r(250.0, 161.0, 262.0, 175.0), 1.0, Ink::Primary),
        coil(74.0, 168.0, 250.0, 168.0, 7.0, 22),
        frame(r(62.0, 185.0, 74.0, 199.0), 1.0, Ink::Primary),
        frame(r(250.0, 185.0, 262.0, 199.0), 1.0, Ink::Primary),
        coil(74.0, 192.0, 250.0, 192.0, 7.0, 22),
        frame(r(62.0, 209.0, 74.0, 223.0), 1.0, Ink::Primary),
        frame(r(250.0, 209.0, 262.0, 223.0), 1.0, Ink::Primary),
        coil(74.0, 216.0, 250.0, 216.0, 7.0, 22),
    ]
};
static SPRING: [Control; 4] = [
    knob("Decay", 370.0, 146.0, 38.0, Binding::ReverbDecay),
    knob("Mix", 524.0, 146.0, 38.0, Binding::ReverbMix),
    knob("Tone", 678.0, 146.0, 38.0, Binding::ReverbTone),
    power(822.0, 146.0, Binding::ReverbOn),
];

/// Reference: Eventide H910 and its micro-pitch patches, with one Pitch for both voices.
static DETUNE_DRAWING: [Shape; 4] = {
    let [a, b, c] = plate(68.0, 34.0, 176.0, "Micro Pitch", "910");
    [Shape::Rack(r(6.0, 6.0, 914.0, 188.0)), a, b, c]
};
static DETUNE: [Control; 5] = [
    power(156.0, 122.0, Binding::ModOn),
    knob("Pitch", 312.0, 84.0, 32.0, Binding::ModDepth),
    readout(
        "Cents ±",
        false,
        r(384.0, 52.0, 534.0, 136.0),
        Binding::ModDepth,
    ),
    knob("Delay", 612.0, 84.0, 32.0, Binding::ModTone),
    knob("Mix", 766.0, 84.0, 32.0, Binding::ModMix),
];

/// Reference: Leslie 122/147, slow or fast with the organ's half-moon switch. Balance is the mics',
/// as on its simulators.
static ROTARY_DRAWING: [Shape; 10] = {
    let [a, b, c] = plate(34.0, 178.0, 164.0, "Rotary Speaker", "122");
    [
        frame(r(4.0, 8.0, 416.0, 472.0), 8.0, Ink::Primary),
        line(4.0, 24.0, 416.0, 24.0),
        Shape::Slats(r(18.0, 38.0, 204.0, 150.0)),
        Shape::Slats(r(216.0, 38.0, 402.0, 150.0)),
        frame(r(18.0, 164.0, 402.0, 292.0), 5.0, Ink::Secondary),
        Shape::Slats(r(18.0, 306.0, 204.0, 454.0)),
        Shape::Slats(r(216.0, 306.0, 402.0, 454.0)),
        a,
        b,
        c,
    ]
};
static ROTARY: [Control; 3] = [
    power(116.0, 248.0, Binding::ModOn),
    Control::widget(ControlKind::HalfMoon, "Fast", r(212.0, 196.0, 312.0, 274.0))
        .bound(Binding::ModSwitch),
    knob("Balance", 356.0, 214.0, 25.0, Binding::ModTone),
];

pub static TAPE_ECHO: Face = face(330.0, &TAPE_DRAWING, &TAPE, Binding::DelayOn);
pub static DIGITAL_DELAY: Face = face(228.0, &DIGITAL_DRAWING, &DIGITAL, Binding::DelayOn);
pub static SPRING_REVERB: Face = face(294.0, &SPRING_DRAWING, &SPRING, Binding::ReverbOn);
pub static DIGITAL_REVERB: Face = face(264.0, &HALL_DRAWING, &HALL, Binding::ReverbOn);
pub static PLATE_REVERB: Face = face(274.0, &PLATE_DRAWING, &PLATE, Binding::ReverbOn);
pub static MICRO_PITCH: Face = face(194.0, &DETUNE_DRAWING, &DETUNE, Binding::ModOn);
pub static ROTARY_SPEAKER: Face = Face {
    width: 420.0 * M,
    ..face(480.0, &ROTARY_DRAWING, &ROTARY, Binding::ModOn)
};
