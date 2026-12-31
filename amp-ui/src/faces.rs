//! Every module's face. Amp faces carry the original panel's controls, in its order and with its
//! names (references in comments only: the user-facing names are the archetypes'); every amp
//! has only the controls its original has: the others stay in the model, held at noon
//! ([`amp_core::Controls::without_absent_knobs`]).

use amp_core::{Archetype, Channel, DelayKind, ModulationKind, OverdriveKind, SimControl};

use crate::face::{
    AmpControl::*, Binding, Control, ControlKind, Face, Ink, PEDAL_KINDS, Rect, Shape, TextSize, pt,
};
use crate::grid::BlockKind;

/// An amp is a head: wide and low, a handle on top, grille cloth with the name plate (which picks
/// the model), and below it the control panel with the input, the knobs in one row and the power
/// light.
pub const HEAD_W: f32 = 600.0;
pub const HEAD_H: f32 = 260.0;
/// The knob row: first and last centre, height, knob radius.
const ROW_X0: f32 = 112.0;
const ROW_X1: f32 = 476.0;
const ROW_Y: f32 = 180.0;
const R: f32 = 20.0;

/// Centre of item `i` of `n` in the knob row. Seven spread wider, for their names.
const fn row_x(i: usize, n: usize) -> f32 {
    let (x0, x1) = if n > 6 {
        (ROW_X0 - 14.0, ROW_X1 + 4.0)
    } else {
        (ROW_X0, ROW_X1)
    };
    x0 + i as f32 * (x1 - x0) / (n - 1) as f32
}

const fn head_knob(
    label: &'static str,
    i: usize,
    n: usize,
    control: crate::face::AmpControl,
) -> Control {
    Control::knob(label, row_x(i, n), ROW_Y, R, Binding::Amp(control))
}

/// The name plate on the grille.
const MODEL: Control = Control::widget(
    ControlKind::ModelSelect,
    "Model",
    Rect::new(200.0, 58.0, 400.0, 106.0),
);
const POWER: Control = Control::widget(
    ControlKind::Led,
    "Power",
    Rect::new(524.0, 174.0, 536.0, 186.0),
);

/// The high and low inputs, over the jack.
const INPUTS: Control = Control::widget(
    ControlKind::Switch,
    "Input",
    Rect::new(30.0, 145.0, 70.0, 165.0),
)
.bound(Binding::LowInput);

/// A switch at place `i` of `n` in the knob row.
const fn head_toggle(label: &'static str, i: usize, n: usize, binding: Binding) -> Control {
    let x = row_x(i, n);
    Control::widget(
        ControlKind::Toggle,
        label,
        Rect::new(x - 14.0, ROW_Y - 20.0, x + 14.0, ROW_Y + 20.0),
    )
    .bound(binding)
}

const HEAD: [Shape; 9] = [
    // Handle and cabinet.
    Shape::Rect {
        rect: Rect::new(230.0, 6.0, 370.0, 20.0),
        radius: 7.0,
        ink: Ink::Primary,
    },
    Shape::Rect {
        rect: Rect::new(10.0, 22.0, HEAD_W - 10.0, 252.0),
        radius: 12.0,
        ink: Ink::Primary,
    },
    // Grille cloth.
    Shape::Hatch {
        rect: Rect::new(22.0, 34.0, HEAD_W - 22.0, 130.0),
        spacing: 24.0,
        ink: Ink::Faint,
    },
    Shape::Rect {
        rect: Rect::new(22.0, 34.0, HEAD_W - 22.0, 130.0),
        radius: 3.0,
        ink: Ink::Secondary,
    },
    // Control panel, the input jack, the power light's name.
    Shape::Rect {
        rect: Rect::new(22.0, 140.0, HEAD_W - 22.0, 240.0),
        radius: 3.0,
        ink: Ink::Secondary,
    },
    Shape::Circle {
        center: pt(50.0, ROW_Y),
        radius: 9.0,
        ink: Ink::Primary,
    },
    Shape::Circle {
        center: pt(50.0, ROW_Y),
        radius: 3.0,
        ink: Ink::Primary,
    },
    Shape::Text {
        at: pt(50.0, 212.0),
        text: "INPUT",
        size: TextSize::Small,
        ink: Ink::Secondary,
    },
    Shape::Text {
        at: pt(530.0, 212.0),
        text: "POWER",
        size: TextSize::Small,
        ink: Ink::Secondary,
    },
];

static HEAD_DRAWING: [Shape; 9] = HEAD;
/// With the name of the Wreck's three-position Bright switch.
static BRIGHT_HEAD_DRAWING: [Shape; 10] = {
    let name = Shape::Text {
        at: pt(row_x(0, 6), 212.0),
        text: "BRIGHT",
        size: TextSize::Small,
        ink: Ink::Secondary,
    };
    let mut drawing = [name; 10];
    let mut i = 0;
    while i < HEAD.len() {
        drawing[i] = HEAD[i];
        i += 1;
    }
    drawing
};

/// Reference: AC30 Top Boost (Volume, Treble, Bass, Cut); the Cut is Presence turned round. The
/// original has no Mid (the 10k is fixed) and no master: the model holds both at noon.
static CHIME: [Control; 8] = [
    MODEL,
    channel(&["Normal", "Top Boost"]),
    INPUTS,
    head_knob("Volume", 0, 4, Gain),
    head_knob("Treble", 1, 4, Treble),
    head_knob("Bass", 2, 4, Bass),
    head_knob("Cut", 3, 4, Presence).inverted(),
    POWER,
];

/// Its normal channel: a volume of its own, and no tone controls but the Cut.
static CHIME_NORMAL: [Control; 6] = [
    MODEL,
    channel(&["Normal", "Top Boost"]),
    INPUTS,
    head_knob("Volume", 0, 4, Gain).bound(Binding::Second(Gain)),
    head_knob("Cut", 3, 4, Presence).inverted(),
    POWER,
];

/// Reference: Twin Reverb, Vibrato channel (Bright, Volume, Treble, Middle, Bass). The
/// original has no Presence, nor a master (the model holds it at noon). Reverb and vibrato
/// are not modelled.
static CLEAN: [Control; 8] = [
    MODEL,
    INPUTS,
    head_toggle("Bright", 0, 5, Binding::Bright),
    head_knob("Volume", 1, 5, Gain),
    head_knob("Treble", 2, 5, Treble),
    head_knob("Middle", 3, 5, Mid),
    head_knob("Bass", 4, 5, Bass),
    POWER,
];

/// Reference: 1959 Super Lead (Presence, Bass, Middle, Treble, Volume I); the jumper cable
/// feeds the normal channel too, at the same volume. The original has no master: the model holds
/// it at noon.
static CRUNCH: [Control; 10] = [
    MODEL,
    channel(&["Normal", "High treble"]),
    INPUTS,
    head_knob("Presence", 0, 6, Presence),
    head_knob("Bass", 1, 6, Bass),
    head_knob("Middle", 2, 6, Mid),
    head_knob("Treble", 3, 6, Treble),
    head_knob("Volume I", 4, 6, Gain),
    head_toggle("Jumper", 5, 6, Binding::Jumped),
    POWER,
];

/// Its normal channel alone, with Volume II.
static BRITISH_NORMAL: [Control; 9] = [
    MODEL,
    channel(&["Normal", "High treble"]),
    INPUTS,
    head_knob("Presence", 0, 6, Presence),
    head_knob("Bass", 1, 6, Bass),
    head_knob("Middle", 2, 6, Mid),
    head_knob("Treble", 3, 6, Treble),
    head_knob("Volume II", 4, 6, Gain).bound(Binding::Second(Gain)),
    POWER,
];

/// Reference: JCM800 2203 (Presence, Bass, Middle, Treble, Master, Pre-amp). High input only:
/// the low one skips a whole tube, too quiet to be useful.
static LEAD: [Control; 8] = [
    MODEL,
    head_knob("Presence", 0, 6, Presence),
    head_knob("Bass", 1, 6, Bass),
    head_knob("Middle", 2, 6, Mid),
    head_knob("Treble", 3, 6, Treble),
    head_knob("Master", 4, 6, Master),
    head_knob("Pre-amp", 5, 6, Gain),
    POWER,
];

/// Reference: Trainwreck Express (Bright, Volume, Treble, Middle, Bass, Presence). Bright
/// has three positions: off in the middle, 100 or 500 pF at the ends. The original has no
/// master: the model holds it at noon.
static BOUTIQUE: [Control; 8] = [
    MODEL,
    Control::widget(
        ControlKind::Switch,
        "Bright",
        Rect::new(
            row_x(0, 6) - 25.0,
            ROW_Y - 15.0,
            row_x(0, 6) + 25.0,
            ROW_Y + 15.0,
        ),
    )
    .bound(Binding::Bright),
    head_knob("Volume", 1, 6, Gain),
    head_knob("Treble", 2, 6, Treble),
    head_knob("Middle", 3, 6, Mid),
    head_knob("Bass", 4, 6, Bass),
    head_knob("Presence", 5, 6, Presence),
    POWER,
];

/// Reference: 5150 lead channel (Pre Gain, Low, Mid, High, Post Gain, Resonance,
/// Presence). The high input is the high-gain one.
static MODERN: [Control; 11] = [
    MODEL,
    channel(&["Rhythm", "Lead"]),
    INPUTS,
    head_knob("Pre Gain", 0, 7, Gain),
    head_knob("Low", 1, 7, Bass),
    head_knob("Mid", 2, 7, Mid),
    head_knob("High", 3, 7, Treble),
    head_knob("Post Gain", 4, 7, Master),
    head_knob("Resonance", 5, 7, Resonance),
    head_knob("Presence", 6, 7, Presence),
    POWER,
];

/// Its rhythm channel: its own Pre Gain and Post Gain, its Crunch and Bright switches.
static MODERN_RHYTHM: [Control; 13] = [
    MODEL,
    channel(&["Rhythm", "Lead"]),
    INPUTS,
    head_knob("Pre Gain", 0, 7, Gain).bound(Binding::Second(Gain)),
    head_knob("Low", 1, 7, Bass),
    head_knob("Mid", 2, 7, Mid),
    head_knob("High", 3, 7, Treble),
    head_knob("Post Gain", 4, 7, Master).bound(Binding::Second(Master)),
    head_knob("Resonance", 5, 7, Resonance),
    head_knob("Presence", 6, 7, Presence),
    CLEAN_OR_CRUNCH,
    BRIGHT_UNDER_MODE,
    POWER,
];

/// Reference: SLO-100, overdrive channel (Preamp, Bass, Middle, Treble, Master, Presence).
/// Depth is on the back.
static AMERICAN_LEAD: [Control; 10] = [
    MODEL,
    channel(&["Normal", "Overdrive"]),
    head_knob("Preamp", 0, 7, Gain),
    head_knob("Bass", 1, 7, Bass),
    head_knob("Middle", 2, 7, Mid),
    head_knob("Treble", 3, 7, Treble),
    head_knob("Master", 4, 7, Master),
    head_knob("Presence", 5, 7, Presence),
    head_knob("Depth", 6, 7, Resonance),
    POWER,
];

/// Its normal channel: its own Preamp and Master, its Clean / Crunch and Bright switches.
static AMERICAN_NORMAL: [Control; 12] = [
    MODEL,
    channel(&["Normal", "Overdrive"]),
    head_knob("Preamp", 0, 7, Gain).bound(Binding::Second(Gain)),
    head_knob("Bass", 1, 7, Bass),
    head_knob("Middle", 2, 7, Mid),
    head_knob("Treble", 3, 7, Treble),
    head_knob("Master", 4, 7, Master).bound(Binding::Second(Master)),
    head_knob("Presence", 5, 7, Presence),
    head_knob("Depth", 6, 7, Resonance),
    CLEAN_OR_CRUNCH,
    BRIGHT_UNDER_MODE,
    POWER,
];

/// The two switches of a second channel with a clean and a crunch mode.
const CLEAN_OR_CRUNCH: Control =
    grille_choice("Mode", 60.0, Binding::SecondClean, &["Clean", "Crunch"]).inverted();
const BRIGHT_UNDER_MODE: Control = grille_choice(
    "Bright",
    84.0,
    Binding::Bright,
    &["Bright on", "Bright off"],
)
.inverted();

/// Reference: Small Box, channel 2 (Presence, Bass, Middle, Treble, Volume, Gain). Thump comes
/// last.
static BOUTIQUE_LEAD: [Control; 10] = [
    MODEL,
    channel(&["Channel 1", "Channel 2"]),
    head_knob("Presence", 0, 7, Presence),
    head_knob("Bass", 1, 7, Bass),
    head_knob("Middle", 2, 7, Mid),
    head_knob("Treble", 3, 7, Treble),
    head_knob("Volume", 4, 7, Master),
    head_knob("Gain", 5, 7, Gain),
    head_knob("Thump", 6, 7, Resonance),
    POWER,
];

/// Its channel 1: its own Volume and Gain, and the Bright switch (off, 100 or 500 pF).
static BOUTIQUE_PLEXI: [Control; 11] = [
    MODEL,
    channel(&["Channel 1", "Channel 2"]),
    head_knob("Presence", 0, 7, Presence),
    head_knob("Bass", 1, 7, Bass),
    head_knob("Middle", 2, 7, Mid),
    head_knob("Treble", 3, 7, Treble),
    head_knob("Volume", 4, 7, Master).bound(Binding::Second(Master)),
    head_knob("Gain", 5, 7, Gain).bound(Binding::Second(Gain)),
    head_knob("Thump", 6, 7, Resonance),
    grille_choice(
        "Bright",
        72.0,
        Binding::Bright,
        &["Normal", "Bright", "Extra"],
    ),
    POWER,
];

/// Reference: Mark IIC+, lead channel (Volume 1 with its Bright switch, Treble, Bass, Middle,
/// Master, Lead Drive, Lead Master; Presence is on the back), its equalizer beside the name plate.
/// Bright, a pull on the original's Volume 1, is on the grille; "Lead Drive" and "Lead Master" are
/// wider than their slots.
static CALIFORNIA_LEAD: [Control; 17] = [
    MODEL,
    channel(&["Rhythm", "Lead"]),
    BRIGHT_UNDER_CHANNEL,
    head_knob("Volume 1", 0, 8, Gain),
    head_knob("Treble", 1, 8, Treble),
    head_knob("Bass", 2, 8, Bass),
    head_knob("Middle", 3, 8, Mid),
    head_knob("Presence", 4, 8, Presence),
    head_knob("Master", 5, 8, Master),
    head_knob("Drive", 6, 8, LeadDrive),
    head_knob("Lead Vol", 7, 8, LeadMaster),
    amp_eq("80", 0),
    amp_eq("240", 1),
    amp_eq("750", 2),
    amp_eq("2.2k", 3),
    amp_eq("6.6k", 4),
    POWER,
];

/// Its rhythm channel: the same knobs, but for the two of the lead circuit.
static CALIFORNIA_RHYTHM: [Control; 15] = [
    MODEL,
    channel(&["Rhythm", "Lead"]),
    BRIGHT_UNDER_CHANNEL,
    head_knob("Volume 1", 0, 8, Gain),
    head_knob("Treble", 1, 8, Treble),
    head_knob("Bass", 2, 8, Bass),
    head_knob("Middle", 3, 8, Mid),
    head_knob("Presence", 4, 8, Presence),
    head_knob("Master", 5, 8, Master),
    amp_eq("80", 0),
    amp_eq("240", 1),
    amp_eq("750", 2),
    amp_eq("2.2k", 3),
    amp_eq("6.6k", 4),
    POWER,
];

/// The channel switch's own column has room for one more.
const BRIGHT_UNDER_CHANNEL: Control = Control::widget(
    ControlKind::Switch,
    "Bright",
    Rect::new(44.0, 98.0, 124.0, 118.0),
)
.bound(Binding::Bright)
.named(&["Bright on", "Bright off"])
.inverted();

const fn amp_eq(label: &'static str, i: u8) -> Control {
    let x = 432.0 + 32.5 * i as f32;
    Control::widget(
        ControlKind::Slider,
        label,
        Rect::new(x - 7.0, 44.0, x + 7.0, 108.0),
    )
    .bound(Binding::AmpEq(i))
}

/// Reference: Dual Rectifier, red channel (Gain, Treble, Mid, Bass, Presence, Master), with the
/// channel's Modern / Vintage switch over the one that picks the rectifier (on the back).
static RECTIFIED_LEAD: [Control; 11] = [
    MODEL,
    channel(&["Orange", "Red"]),
    head_choice("Mode", -14.0, Binding::Vintage),
    head_choice("Rectifier", 14.0, Binding::TubeRectifier),
    head_knob("Gain", 2, 8, Gain),
    head_knob("Treble", 3, 8, Treble),
    head_knob("Mid", 4, 8, Mid),
    head_knob("Bass", 5, 8, Bass),
    head_knob("Presence", 6, 8, Presence),
    head_knob("Master", 7, 8, Master),
    POWER,
];

/// The same amp's orange channel, with its own six knobs and its own switch.
static RECTIFIED_ORANGE: [Control; 11] = [
    MODEL,
    channel(&["Orange", "Red"]),
    head_choice("Mode", -14.0, Binding::SecondClean)
        .named(&["Clean", "Vintage"])
        .inverted(),
    head_choice("Rectifier", 14.0, Binding::TubeRectifier),
    head_knob("Gain", 2, 8, Gain).bound(Binding::Second(Gain)),
    head_knob("Treble", 3, 8, Treble).bound(Binding::Second(Treble)),
    head_knob("Mid", 4, 8, Mid).bound(Binding::Second(Mid)),
    head_knob("Bass", 5, 8, Bass).bound(Binding::Second(Bass)),
    head_knob("Presence", 6, 8, Presence).bound(Binding::Second(Presence)),
    head_knob("Master", 7, 8, Master).bound(Binding::Second(Master)),
    POWER,
];

/// Reference: Ecstasy 101B, blue channel (Gain, Treble, Middle, Bass, Volume, Presence): the red
/// one has a Gain and a Volume of its own and shares the rest. The boost is on the original's
/// footswitch; Pre EQ, Structure and Excursion are on its panels.
static BAVARIAN_BLUE: [Control; 14] = [
    MODEL,
    channel(&["Clean", "Lead"]),
    BLUE_OR_RED,
    PRE_EQ,
    STRUCTURE,
    EXCURSION,
    BOOST,
    head_knob("Gain", 0, 6, Gain),
    head_knob("Treble", 1, 6, Treble),
    head_knob("Middle", 2, 6, Mid),
    head_knob("Bass", 3, 6, Bass),
    head_knob("Volume", 4, 6, Master),
    head_knob("Presence", 5, 6, Presence),
    POWER,
];

static BAVARIAN_RED: [Control; 14] = [
    MODEL,
    channel(&["Clean", "Lead"]),
    BLUE_OR_RED,
    PRE_EQ,
    STRUCTURE,
    EXCURSION,
    BOOST,
    head_knob("Gain", 0, 6, Gain).bound(Binding::ThirdKnob(Gain)),
    head_knob("Treble", 1, 6, Treble),
    head_knob("Middle", 2, 6, Mid),
    head_knob("Bass", 3, 6, Bass),
    head_knob("Volume", 4, 6, Master).bound(Binding::ThirdKnob(Master)),
    head_knob("Presence", 5, 6, Presence),
    POWER,
];

/// Its clean channel, with six knobs of its own.
static BAVARIAN_CLEAN: [Control; 12] = [
    MODEL,
    channel(&["Clean", "Lead"]),
    PRE_EQ,
    EXCURSION,
    BOOST,
    head_knob("Gain", 0, 6, Gain).bound(Binding::Second(Gain)),
    head_knob("Treble", 1, 6, Treble).bound(Binding::Second(Treble)),
    head_knob("Middle", 2, 6, Mid).bound(Binding::Second(Mid)),
    head_knob("Bass", 3, 6, Bass).bound(Binding::Second(Bass)),
    head_knob("Volume", 4, 6, Master).bound(Binding::Second(Master)),
    head_knob("Presence", 5, 6, Presence).bound(Binding::Second(Presence)),
    POWER,
];

const BLUE_OR_RED: Control = Control::widget(
    ControlKind::Switch,
    "Lead",
    Rect::new(44.0, 98.0, 124.0, 118.0),
)
.bound(Binding::Third)
.named(&["Blue", "Red"]);
const PRE_EQ: Control = rear_switch(
    "Pre EQ",
    (408.0, 44.0),
    Binding::Bright,
    &["Pre EQ off", "Pre EQ 1", "Pre EQ 2"],
);
const STRUCTURE: Control = rear_switch(
    "Structure",
    (408.0, 88.0),
    Binding::Structure,
    &["Structure L", "Structure H"],
);
const EXCURSION: Control = rear_switch(
    "Excursion",
    (494.0, 44.0),
    Binding::Amp(Resonance),
    &["Tight", "Medium", "Loose"],
);
const BOOST: Control = rear_switch(
    "Boost",
    (494.0, 88.0),
    Binding::Boost,
    &["Boost off", "Boost on"],
);

/// A switch in the two columns beside the name plate.
const fn rear_switch(
    label: &'static str,
    (x, y): (f32, f32),
    binding: Binding,
    names: &'static [&'static str],
) -> Control {
    Control::widget(
        ControlKind::Switch,
        label,
        Rect::new(x, y, x + 82.0, y + 10.0 * names.len() as f32),
    )
    .bound(binding)
    .named(names)
}

/// The channel switch, on the grille: the quieter channel, the added one, on the left.
const fn channel(names: &'static [&'static str]) -> Control {
    Control::widget(
        ControlKind::Switch,
        "Channel",
        Rect::new(44.0, 72.0, 126.0, 92.0),
    )
    .bound(Binding::Channel)
    .named(names)
    .inverted()
}

/// A second channel's own switch, on the other side of the name plate, `y` its top.
const fn grille_choice(
    label: &'static str,
    y: f32,
    binding: Binding,
    names: &'static [&'static str],
) -> Control {
    Control::widget(
        ControlKind::Switch,
        label,
        Rect::new(420.0, y, 500.0, y + 10.0 * names.len() as f32),
    )
    .bound(binding)
    .named(names)
}

/// A switch that names its positions, over the first two of eight places in the knob row, `dy`
/// under its middle.
const fn head_choice(label: &'static str, dy: f32, binding: Binding) -> Control {
    let (x, y) = (row_x(0, 8) + 31.0, ROW_Y + dy);
    Control::widget(
        ControlKind::Switch,
        label,
        Rect::new(x - 42.0, y - 10.0, x + 42.0, y + 10.0),
    )
    .bound(binding)
}

/// The grille makes room for the equalizer.
static EQ_HEAD_DRAWING: [Shape; 10] = {
    let grille = Rect::new(22.0, 34.0, 408.0, 130.0);
    let mut drawing = [Shape::Rect {
        rect: Rect::new(414.0, 34.0, HEAD_W - 22.0, 130.0),
        radius: 3.0,
        ink: Ink::Secondary,
    }; 10];
    let mut i = 0;
    while i < HEAD.len() {
        drawing[i] = HEAD[i];
        i += 1;
    }
    drawing[2] = Shape::Hatch {
        rect: grille,
        spacing: 24.0,
        ink: Ink::Faint,
    };
    drawing[3] = Shape::Rect {
        rect: grille,
        radius: 3.0,
        ink: Ink::Secondary,
    };
    drawing
};

/// The face of `archetype`'s amp, with the controls of the channel that plays.
pub fn amp(archetype: Archetype, channel: Channel) -> Face {
    let second = matches!(channel, Channel::Second | Channel::SecondClean);
    let controls: &'static [Control] = match archetype {
        Archetype::BritishChime if second => &CHIME_NORMAL,
        Archetype::BritishChime => &CHIME,
        Archetype::AmericanClean => &CLEAN,
        Archetype::BritishCrunch if second => &BRITISH_NORMAL,
        Archetype::BritishCrunch => &CRUNCH,
        Archetype::BritishLead => &LEAD,
        Archetype::BoutiqueCrunch => &BOUTIQUE,
        Archetype::ModernHighGain if second => &MODERN_RHYTHM,
        Archetype::ModernHighGain => &MODERN,
        Archetype::AmericanLead if second => &AMERICAN_NORMAL,
        Archetype::AmericanLead => &AMERICAN_LEAD,
        Archetype::BoutiqueLead if second => &BOUTIQUE_PLEXI,
        Archetype::BoutiqueLead => &BOUTIQUE_LEAD,
        Archetype::CaliforniaLead if second => &CALIFORNIA_RHYTHM,
        Archetype::CaliforniaLead => &CALIFORNIA_LEAD,
        Archetype::RectifiedLead if second => &RECTIFIED_ORANGE,
        Archetype::RectifiedLead => &RECTIFIED_LEAD,
        Archetype::BavarianLead if second => &BAVARIAN_CLEAN,
        Archetype::BavarianLead if channel == Channel::Third => &BAVARIAN_RED,
        Archetype::BavarianLead => &BAVARIAN_BLUE,
    };
    Face {
        width: HEAD_W,
        height: HEAD_H,
        drawing: match archetype {
            Archetype::BoutiqueCrunch => &BRIGHT_HEAD_DRAWING,
            Archetype::CaliforniaLead => &EQ_HEAD_DRAWING,
            _ => &HEAD_DRAWING,
        },
        controls,
        power: Some(Binding::AmpOn),
    }
}

/// A line under each archetype's name on its face: the kind of sound, without trademarks.
pub fn amp_subtitle(archetype: Archetype) -> &'static str {
    match archetype {
        Archetype::BritishChime => "British chime · EL84",
        Archetype::AmericanClean => "American clean · 6L6",
        Archetype::BritishCrunch => "British crunch · EL34",
        Archetype::BritishLead => "British lead · EL34",
        Archetype::BoutiqueCrunch => "Boutique crunch · EL34",
        Archetype::ModernHighGain => "Modern high gain · 6L6",
        Archetype::AmericanLead => "American lead · 6L6",
        Archetype::BoutiqueLead => "Boutique lead · EL34",
        Archetype::CaliforniaLead => "California lead · 6L6",
        Archetype::RectifiedLead => "Rectified lead · 6L6",
        Archetype::BavarianLead => "Bavarian lead · EL34",
    }
}

/// The overdrive block: a pedal box with the check light and the switch, and each original's
/// knobs under its names. Types with exactly the same controls, in the same category, share a
/// pedal with a menu to pick one; any other type is a pedal of its own.
const PEDAL_W: f32 = 176.0;
const PEDAL_H: f32 = 360.0;

const fn pedal_drawing(name: &'static str) -> [Shape; 3] {
    [
        Shape::Rect {
            rect: Rect::new(10.0, 6.0, PEDAL_W - 10.0, 354.0),
            radius: 10.0,
            ink: Ink::Primary,
        },
        Shape::Text {
            at: pt(102.0, 30.0),
            text: "CHECK",
            size: TextSize::Small,
            ink: Ink::Secondary,
        },
        Shape::Text {
            at: pt(88.0, 214.0),
            text: name,
            size: TextSize::Title,
            ink: Ink::Primary,
        },
    ]
}

const CHECK: Control =
    Control::widget(ControlKind::Led, "Check", Rect::new(65.0, 25.0, 75.0, 35.0))
        .bound(Binding::PedalOn);
const PEDAL_SWITCH: Control = Control::widget(
    ControlKind::Footswitch,
    "On",
    Rect::new(66.0, 278.0, 110.0, 322.0),
)
.bound(Binding::PedalOn);

/// Reference: TS808 and Boss SD-1.
static OVERDRIVE: [Control; 6] = [
    CHECK,
    Control::knob("Drive", 54.0, 84.0, 20.0, Binding::PedalDrive),
    Control::knob("Level", 122.0, 84.0, 20.0, Binding::PedalLevel),
    Control::knob("Tone", 88.0, 156.0, 15.0, Binding::PedalTone),
    Control::widget(
        ControlKind::Menu,
        "Type",
        Rect::new(26.0, 230.0, PEDAL_W - 26.0, 254.0),
    )
    .bound(Binding::PedalType)
    .offering(&[0, 1]),
    PEDAL_SWITCH,
];
/// Reference: Klon Centaur.
static GOLD: [Control; 5] = [
    CHECK,
    Control::knob("Gain", 54.0, 84.0, 20.0, Binding::PedalDrive),
    Control::knob("Output", 122.0, 84.0, 20.0, Binding::PedalLevel),
    Control::knob("Treble", 88.0, 156.0, 15.0, Binding::PedalTone),
    PEDAL_SWITCH,
];
/// Reference: Xotic BB Preamp and RC Booster.
static TWO_BAND: [Control; 6] = [
    CHECK,
    Control::knob("Volume", 54.0, 80.0, 18.0, Binding::PedalLevel),
    Control::knob("Gain", 122.0, 80.0, 18.0, Binding::PedalDrive),
    Control::knob("Treble", 54.0, 152.0, 18.0, Binding::PedalTone),
    Control::knob("Bass", 122.0, 152.0, 18.0, Binding::PedalBass),
    PEDAL_SWITCH,
];
/// Reference: Dallas Rangemaster, a single volume after a stage at full gain.
static RANGE: [Control; 3] = [
    CHECK,
    Control::knob("Boost", 88.0, 112.0, 30.0, Binding::PedalLevel),
    PEDAL_SWITCH,
];
/// Reference: Boss SP-1 Spectrum.
static SPECTRUM: [Control; 4] = [
    CHECK,
    Control::knob("Spectrum", 54.0, 112.0, 22.0, Binding::PedalTone),
    Control::knob("Balance", 122.0, 112.0, 22.0, Binding::PedalDrive),
    PEDAL_SWITCH,
];
/// Reference: Xotic EP Booster, with its two internal switches on the panel.
static TAPE: [Control; 5] = [
    CHECK,
    Control::knob("Boost", 88.0, 82.0, 24.0, Binding::PedalDrive),
    Control::widget(
        ControlKind::Toggle,
        "+3 dB",
        Rect::new(40.0, 142.0, 68.0, 178.0),
    )
    .bound(Binding::PedalLevel),
    Control::widget(
        ControlKind::Toggle,
        "Bright",
        Rect::new(108.0, 142.0, 136.0, 178.0),
    )
    .bound(Binding::PedalTone),
    PEDAL_SWITCH,
];

/// Reference: MXR Dyna Comp.
static DYNA: [Control; 4] = [
    CHECK,
    Control::knob("Output", 54.0, 112.0, 22.0, Binding::PedalLevel),
    Control::knob("Sensitivity", 122.0, 112.0, 22.0, Binding::PedalDrive),
    PEDAL_SWITCH,
];
/// Reference: Ross Compressor.
static ROSS: [Control; 4] = [
    CHECK,
    Control::knob("Sustain", 54.0, 112.0, 22.0, Binding::PedalDrive),
    Control::knob("Volume", 122.0, 112.0, 22.0, Binding::PedalLevel),
    PEDAL_SWITCH,
];
/// Reference: Boss CS-2 Compression Sustainer. Attack is the Bass binding.
static CS2: [Control; 5] = [
    CHECK,
    Control::knob("Level", 54.0, 84.0, 20.0, Binding::PedalLevel),
    Control::knob("Attack", 122.0, 84.0, 20.0, Binding::PedalBass),
    Control::knob("Sustain", 88.0, 156.0, 20.0, Binding::PedalDrive),
    PEDAL_SWITCH,
];

static OVERDRIVE_DRAWING: [Shape; 3] = pedal_drawing("OVERDRIVE");
static GOLD_DRAWING: [Shape; 3] = pedal_drawing("GOLD HORSE");
static RED_DRAWING: [Shape; 3] = pedal_drawing("RED PRE");
static CLEAN_DRAWING: [Shape; 3] = pedal_drawing("CLEAN LIFT");
static RANGE_DRAWING: [Shape; 3] = pedal_drawing("RANGE BOOSTER");
static MID_DRAWING: [Shape; 3] = pedal_drawing("MID BOOSTER");
static TAPE_DRAWING: [Shape; 3] = pedal_drawing("TAPE PRE");
static DYNA_DRAWING: [Shape; 3] = pedal_drawing("COMP 72");
static ROSS_DRAWING: [Shape; 3] = pedal_drawing("GREY COMP");
static CS2_DRAWING: [Shape; 3] = pedal_drawing("SUSTAINER 81");

fn pedal(kind: OverdriveKind) -> Face {
    use OverdriveKind::*;
    let (drawing, controls): (&'static [Shape], &'static [Control]) = match kind {
        Green | Yellow => (&OVERDRIVE_DRAWING, &OVERDRIVE),
        Gold => (&GOLD_DRAWING, &GOLD),
        Blue => (&RED_DRAWING, &TWO_BAND),
        Clean => (&CLEAN_DRAWING, &TWO_BAND),
        OverdriveKind::Treble => (&RANGE_DRAWING, &RANGE),
        OverdriveKind::Mid => (&MID_DRAWING, &SPECTRUM),
        Tape => (&TAPE_DRAWING, &TAPE),
        Dyna => (&DYNA_DRAWING, &DYNA),
        Ross => (&ROSS_DRAWING, &ROSS),
        Sustain => (&CS2_DRAWING, &CS2),
    };
    Face {
        width: PEDAL_W,
        height: PEDAL_H,
        drawing,
        controls,
        power: Some(Binding::PedalOn),
    }
}

/// The delay: a pedal of the overdrive's size, with the kind on top, Time and Feedback under it,
/// Tone and Mix below. Not modelled on a particular pedal.
static DELAY_DRAWING: [Shape; 2] = [
    Shape::Rect {
        rect: Rect::new(10.0, 6.0, PEDAL_W - 10.0, 354.0),
        radius: 10.0,
        ink: Ink::Primary,
    },
    Shape::Text {
        at: pt(88.0, 236.0),
        text: "DELAY",
        size: TextSize::Title,
        ink: Ink::Primary,
    },
];

const DELAY_LED: Control =
    Control::widget(ControlKind::Led, "On", Rect::new(83.0, 18.0, 93.0, 28.0))
        .bound(Binding::DelayOn);
const DELAY_TYPE: Control = Control::widget(
    ControlKind::Choice,
    "Type",
    Rect::new(14.0, 38.0, PEDAL_W - 14.0, 58.0),
)
.bound(Binding::DelayKind);
const DELAY_FOOTSWITCH: Control = Control::widget(
    ControlKind::Footswitch,
    "On",
    Rect::new(66.0, 278.0, 110.0, 322.0),
)
.bound(Binding::DelayOn);

static DELAY: [Control; 8] = [
    DELAY_LED,
    DELAY_TYPE,
    Control::knob("Time", 54.0, 108.0, 20.0, Binding::DelayTime),
    Control::knob("Feedback", 122.0, 108.0, 20.0, Binding::DelayFeedback),
    Control::knob("Tone", 54.0, 180.0, 15.0, Binding::DelayTone),
    Control::knob("Mix", 122.0, 180.0, 15.0, Binding::DelayMix),
    mod_toggle("Ping-pong", 39.0, 296.0, Binding::DelayPingPong),
    DELAY_FOOTSWITCH,
];

/// The Tape also has the Space Echo's playback heads.
static TAPE_DELAY: [Control; 11] = [
    DELAY_LED,
    DELAY_TYPE,
    Control::knob("Time", 54.0, 86.0, 15.0, Binding::DelayTime),
    Control::knob("Feedback", 122.0, 86.0, 15.0, Binding::DelayFeedback),
    Control::knob("Tone", 54.0, 136.0, 13.0, Binding::DelayTone),
    Control::knob("Mix", 122.0, 136.0, 13.0, Binding::DelayMix),
    mod_toggle("Head 1", 36.0, 188.0, Binding::DelayHead(0)),
    mod_toggle("Head 2", 88.0, 188.0, Binding::DelayHead(1)),
    mod_toggle("Head 3", 140.0, 188.0, Binding::DelayHead(2)),
    mod_toggle("Ping-pong", 39.0, 296.0, Binding::DelayPingPong),
    DELAY_FOOTSWITCH,
];

/// The modulation pedals: one per type, each with its original's controls, so none has a type menu.
const fn mod_drawing(name: &'static str) -> [Shape; 2] {
    [
        Shape::Rect {
            rect: Rect::new(10.0, 6.0, PEDAL_W - 10.0, 354.0),
            radius: 10.0,
            ink: Ink::Primary,
        },
        Shape::Text {
            at: pt(88.0, 236.0),
            text: name,
            size: TextSize::Title,
            ink: Ink::Primary,
        },
    ]
}

const MOD_LED: Control = Control::widget(ControlKind::Led, "On", Rect::new(83.0, 18.0, 93.0, 28.0))
    .bound(Binding::ModOn);
const MOD_FOOTSWITCH: Control = Control::widget(
    ControlKind::Footswitch,
    "On",
    Rect::new(66.0, 278.0, 110.0, 322.0),
)
.bound(Binding::ModOn);

/// The original's switch, centred at `x`, `y`; `label` is what it does when up.
const fn mod_switch(label: &'static str, x: f32, y: f32) -> Control {
    mod_toggle(label, x, y, Binding::ModSwitch)
}

const fn mod_toggle(label: &'static str, x: f32, y: f32, binding: Binding) -> Control {
    Control::widget(
        ControlKind::Toggle,
        label,
        Rect::new(x - 14.0, y - 18.0, x + 14.0, y + 18.0),
    )
    .bound(binding)
}

/// The effect's share, on the types that add to the signal: their originals fix it at half.
const MOD_MIX: Control = Control::knob("Mix", 88.0, 156.0, 15.0, Binding::ModMix);

/// Reference: Boss CE-2.
static CHORUS: [Control; 5] = [
    MOD_LED,
    Control::knob("Rate", 54.0, 84.0, 20.0, Binding::ModRate),
    Control::knob("Depth", 122.0, 84.0, 20.0, Binding::ModDepth),
    MOD_MIX,
    MOD_FOOTSWITCH,
];
/// Reference: the tremolo channel of 1960s Fender amps.
static TREMOLO: [Control; 4] = [
    MOD_LED,
    Control::knob("Speed", 54.0, 112.0, 22.0, Binding::ModRate),
    Control::knob("Intensity", 122.0, 112.0, 22.0, Binding::ModDepth),
    MOD_FOOTSWITCH,
];
/// Reference: Electro-Harmonix Electric Mistress.
static FLANGER: [Control; 8] = [
    MOD_LED,
    Control::knob("Rate", 54.0, 64.0, 16.0, Binding::ModRate),
    Control::knob("Range", 122.0, 64.0, 16.0, Binding::ModDepth),
    Control::knob("Color", 54.0, 124.0, 16.0, Binding::ModTone),
    mod_switch("Filter Matrix", 122.0, 124.0),
    mod_toggle("Inverted", 54.0, 184.0, Binding::ModInvert),
    Control::knob("Mix", 122.0, 184.0, 14.0, Binding::ModMix),
    MOD_FOOTSWITCH,
];
/// Reference: MXR Phase 90, with the Phase 95's Script switch.
static PHASER: [Control; 5] = [
    MOD_LED,
    Control::knob("Speed", 88.0, 82.0, 24.0, Binding::ModRate),
    mod_switch("Script", 54.0, 156.0),
    Control::knob("Mix", 122.0, 156.0, 15.0, Binding::ModMix),
    MOD_FOOTSWITCH,
];
/// Reference: Eventide micro-pitch patches, with one Pitch for both voices.
static DETUNE: [Control; 5] = [
    MOD_LED,
    Control::knob("Pitch", 54.0, 84.0, 20.0, Binding::ModDepth),
    Control::knob("Delay", 122.0, 84.0, 20.0, Binding::ModTone),
    MOD_MIX,
    MOD_FOOTSWITCH,
];
/// Reference: Shin-ei Uni-Vibe; its speed is on a foot pedal.
static VIBE: [Control; 6] = [
    MOD_LED,
    Control::knob("Speed", 54.0, 80.0, 18.0, Binding::ModRate),
    Control::knob("Intensity", 122.0, 80.0, 18.0, Binding::ModDepth),
    Control::knob("Volume", 54.0, 152.0, 18.0, Binding::ModVolume),
    mod_switch("Vibrato", 122.0, 152.0),
    MOD_FOOTSWITCH,
];
/// Reference: Leslie 122/147: slow or fast. Balance is the mics', as on its simulators.
static ROTARY: [Control; 4] = [
    MOD_LED,
    mod_switch("Fast", 54.0, 112.0),
    Control::knob("Balance", 122.0, 112.0, 22.0, Binding::ModTone),
    MOD_FOOTSWITCH,
];

static CHORUS_DRAWING: [Shape; 2] = mod_drawing("CHORUS");
static FLANGER_DRAWING: [Shape; 2] = mod_drawing("FLANGER");
static PHASER_DRAWING: [Shape; 2] = mod_drawing("PHASER");
static DETUNE_DRAWING: [Shape; 2] = mod_drawing("DETUNE");
static TREMOLO_DRAWING: [Shape; 2] = mod_drawing("TREMOLO");
static VIBE_DRAWING: [Shape; 2] = mod_drawing("VIBE");
static ROTARY_DRAWING: [Shape; 2] = mod_drawing("ROTARY");

fn modulation(kind: ModulationKind) -> Face {
    let (drawing, controls): (&'static [Shape], &'static [Control]) = match kind {
        ModulationKind::Chorus => (&CHORUS_DRAWING, &CHORUS),
        ModulationKind::Flanger => (&FLANGER_DRAWING, &FLANGER),
        ModulationKind::Phaser => (&PHASER_DRAWING, &PHASER),
        ModulationKind::Detune => (&DETUNE_DRAWING, &DETUNE),
        ModulationKind::Tremolo => (&TREMOLO_DRAWING, &TREMOLO),
        ModulationKind::Vibe => (&VIBE_DRAWING, &VIBE),
        ModulationKind::Rotary => (&ROTARY_DRAWING, &ROTARY),
    };
    Face {
        width: PEDAL_W,
        height: PEDAL_H,
        drawing,
        controls,
        power: Some(Binding::ModOn),
    }
}

/// The reverb: the delay's layout, the kind on top, Decay and Mix under it, Tone below.
static REVERB_DRAWING: [Shape; 2] = [
    Shape::Rect {
        rect: Rect::new(10.0, 6.0, PEDAL_W - 10.0, 354.0),
        radius: 10.0,
        ink: Ink::Primary,
    },
    Shape::Text {
        at: pt(88.0, 236.0),
        text: "REVERB",
        size: TextSize::Title,
        ink: Ink::Primary,
    },
];

static REVERB: [Control; 6] = [
    Control::widget(ControlKind::Led, "On", Rect::new(83.0, 18.0, 93.0, 28.0))
        .bound(Binding::ReverbOn),
    Control::widget(
        ControlKind::Choice,
        "Type",
        Rect::new(14.0, 38.0, PEDAL_W - 14.0, 58.0),
    )
    .bound(Binding::ReverbType),
    Control::knob("Decay", 54.0, 108.0, 20.0, Binding::ReverbDecay),
    Control::knob("Mix", 122.0, 108.0, 20.0, Binding::ReverbMix),
    Control::knob("Tone", 88.0, 180.0, 15.0, Binding::ReverbTone),
    Control::widget(
        ControlKind::Footswitch,
        "On",
        Rect::new(66.0, 278.0, 110.0, 322.0),
    )
    .bound(Binding::ReverbOn),
];

/// The EQ pedal: seven faders an octave apart and a level, one footswitch.
const EQ_W: f32 = 360.0;
const EQ_H: f32 = 330.0;
const fn eq_band_x(band: usize) -> f32 {
    44.0 + 38.0 * band as f32
}

static EQ_DRAWING: [Shape; 4] = [
    Shape::Rect {
        rect: Rect::new(10.0, 6.0, EQ_W - 10.0, EQ_H - 6.0),
        radius: 10.0,
        ink: Ink::Primary,
    },
    Shape::Text {
        at: pt(EQ_W / 2.0, 36.0),
        text: "GRAPHIC EQ",
        size: TextSize::Title,
        ink: Ink::Primary,
    },
    Shape::Line(pt(296.0, 62.0), pt(296.0, 222.0), Ink::Secondary),
    // Where the faders rest at 0 dB.
    Shape::Line(pt(30.0, 138.0), pt(EQ_W - 30.0, 138.0), Ink::Faint),
];

const fn eq_band(label: &'static str, i: u8) -> Control {
    let x = eq_band_x(i as usize);
    Control::widget(
        ControlKind::Slider,
        label,
        Rect::new(x - 8.0, 70.0, x + 8.0, 206.0),
    )
    .bound(Binding::EqBand(i))
}

static EQ: [Control; 9] = [
    eq_band("100", 0),
    eq_band("200", 1),
    eq_band("400", 2),
    eq_band("800", 3),
    eq_band("1.6k", 4),
    eq_band("3.2k", 5),
    eq_band("6.4k", 6),
    Control::widget(
        ControlKind::Slider,
        "Level",
        Rect::new(318.0 - 8.0, 70.0, 318.0 + 8.0, 206.0),
    )
    .bound(Binding::EqLevel),
    Control::widget(
        ControlKind::Footswitch,
        "On",
        Rect::new(EQ_W / 2.0 - 22.0, 256.0, EQ_W / 2.0 + 22.0, 300.0),
    )
    .bound(Binding::EqOn),
];

/// The five-band pedal: the graphic one with fewer faders.
const FIVE_W: f32 = 284.0;

static FIVE_DRAWING: [Shape; 4] = [
    Shape::Rect {
        rect: Rect::new(10.0, 6.0, FIVE_W - 10.0, EQ_H - 6.0),
        radius: 10.0,
        ink: Ink::Primary,
    },
    Shape::Text {
        at: pt(FIVE_W / 2.0, 36.0),
        text: "5-BAND EQ",
        size: TextSize::Title,
        ink: Ink::Primary,
    },
    Shape::Line(pt(220.0, 62.0), pt(220.0, 222.0), Ink::Secondary),
    Shape::Line(pt(30.0, 138.0), pt(FIVE_W - 30.0, 138.0), Ink::Faint),
];

const fn five_band(label: &'static str, i: u8) -> Control {
    let mut band = eq_band(label, i);
    band.binding = Some(Binding::FiveBand(i));
    band
}

static FIVE: [Control; 7] = [
    five_band("80", 0),
    five_band("240", 1),
    five_band("750", 2),
    five_band("2.2k", 3),
    five_band("6.6k", 4),
    Control::widget(
        ControlKind::Slider,
        "Level",
        Rect::new(242.0 - 8.0, 70.0, 242.0 + 8.0, 206.0),
    )
    .bound(Binding::FiveBandLevel),
    Control::widget(
        ControlKind::Footswitch,
        "On",
        Rect::new(FIVE_W / 2.0 - 22.0, 256.0, FIVE_W / 2.0 + 22.0, 300.0),
    )
    .bound(Binding::FiveBandOn),
];

/// The three-band tone EQ: a pedal with Bass, Mid and Treble in a row, Level under them.
static TONE_DRAWING: [Shape; 2] = [
    Shape::Rect {
        rect: Rect::new(10.0, 6.0, PEDAL_W - 10.0, 354.0),
        radius: 10.0,
        ink: Ink::Primary,
    },
    Shape::Text {
        at: pt(88.0, 236.0),
        text: "3-BAND EQ",
        size: TextSize::Title,
        ink: Ink::Primary,
    },
];

static TONE: [Control; 6] = [
    Control::widget(ControlKind::Led, "On", Rect::new(83.0, 18.0, 93.0, 28.0))
        .bound(Binding::ToneOn),
    Control::knob("Bass", 40.0, 90.0, 17.0, Binding::ToneBass),
    Control::knob("Mid", 88.0, 90.0, 17.0, Binding::ToneMid),
    Control::knob("Treble", 136.0, 90.0, 17.0, Binding::ToneTreble),
    Control::knob("Level", 88.0, 165.0, 20.0, Binding::ToneLevel),
    Control::widget(
        ControlKind::Footswitch,
        "On",
        Rect::new(66.0, 278.0, 110.0, 322.0),
    )
    .bound(Binding::ToneOn),
];

/// The Split: how it takes the signal apart, and each path's level. By frequency, the crossover
/// sits between them.
const SPLIT_W: f32 = 260.0;
const SPLIT_H: f32 = 230.0;

static SPLIT_DRAWING: [Shape; 2] = [
    Shape::Rect {
        rect: Rect::new(10.0, 6.0, SPLIT_W - 10.0, SPLIT_H - 6.0),
        radius: 10.0,
        ink: Ink::Primary,
    },
    Shape::Text {
        at: pt(SPLIT_W / 2.0, 32.0),
        text: "SPLIT",
        size: TextSize::Title,
        ink: Ink::Primary,
    },
];

const SPLIT_MODE: Control = Control::widget(
    ControlKind::Choice,
    "Mode",
    Rect::new(30.0, 54.0, SPLIT_W - 30.0, 76.0),
)
.bound(Binding::SplitMode);

static SPLIT_SIDES: [Control; 3] = [
    SPLIT_MODE,
    Control::knob("Level L", 85.0, 140.0, 24.0, Binding::SplitLeft),
    Control::knob("Level R", 175.0, 140.0, 24.0, Binding::SplitRight),
];

static SPLIT_BANDS: [Control; 4] = [
    SPLIT_MODE,
    Control::knob("Low", 50.0, 146.0, 19.0, Binding::SplitLeft),
    Control::knob("Crossover", 130.0, 134.0, 26.0, Binding::SplitCrossover),
    Control::knob("High", 210.0, 146.0, 19.0, Binding::SplitRight),
];

/// A square 4x12 with a square grille: the speakers as far from each other as from the grille's
/// edge, the same across and down. The IR loader sits under the cabinet.
const CAB_W: f32 = 420.0;
/// The cabinet, square, and the grille inside it.
const BOX: Rect = Rect::new(10.0, 8.0, CAB_W - 10.0, CAB_W - 12.0);
const GRILLE: Rect = Rect::new(26.0, 24.0, CAB_W - 26.0, CAB_W - 28.0);
/// The speakers: gap to the grille's edge and between cones, and cone radius
/// (`2 * EDGE + GAP + 4 * CONE` is the grille's side).
const EDGE: f32 = 18.0;
const GAP: f32 = 12.0;
const CONE: f32 = 80.0;
const SPEAKER_X: [f32; 2] = [
    GRILLE.min.x + EDGE + CONE,
    GRILLE.min.x + EDGE + 3.0 * CONE + GAP,
];
const SPEAKER_Y: [f32; 2] = [
    GRILLE.min.y + EDGE + CONE,
    GRILLE.min.y + EDGE + 3.0 * CONE + GAP,
];
/// Under the cabinet: the IR row and the status line.
const IR_Y0: f32 = 436.0;
const IR_Y1: f32 = 462.0;
/// Under the IR row: the cabinet's own high-pass and low-pass.
const CAB_H: f32 = 600.0;

const fn speaker(x: f32, y: f32, radius: f32, ink: Ink) -> Shape {
    Shape::Circle {
        center: pt(x, y),
        radius,
        ink,
    }
}

static CAB_DRAWING: [Shape; 22] = [
    // Cabinet and grille cloth.
    Shape::Rect {
        rect: BOX,
        radius: 12.0,
        ink: Ink::Primary,
    },
    Shape::Rect {
        rect: GRILLE,
        radius: 3.0,
        ink: Ink::Secondary,
    },
    // Speakers: frame, cone, surround and dust cap.
    speaker(SPEAKER_X[0], SPEAKER_Y[0], CONE, Ink::Primary),
    speaker(SPEAKER_X[0], SPEAKER_Y[0], CONE - 12.0, Ink::Secondary),
    speaker(SPEAKER_X[0], SPEAKER_Y[0], CONE - 42.0, Ink::Secondary),
    speaker(SPEAKER_X[0], SPEAKER_Y[0], 17.0, Ink::Primary),
    speaker(SPEAKER_X[1], SPEAKER_Y[0], CONE, Ink::Primary),
    speaker(SPEAKER_X[1], SPEAKER_Y[0], CONE - 12.0, Ink::Secondary),
    speaker(SPEAKER_X[1], SPEAKER_Y[0], CONE - 42.0, Ink::Secondary),
    speaker(SPEAKER_X[1], SPEAKER_Y[0], 17.0, Ink::Primary),
    speaker(SPEAKER_X[0], SPEAKER_Y[1], CONE, Ink::Primary),
    speaker(SPEAKER_X[0], SPEAKER_Y[1], CONE - 12.0, Ink::Secondary),
    speaker(SPEAKER_X[0], SPEAKER_Y[1], CONE - 42.0, Ink::Secondary),
    speaker(SPEAKER_X[0], SPEAKER_Y[1], 17.0, Ink::Primary),
    speaker(SPEAKER_X[1], SPEAKER_Y[1], CONE, Ink::Primary),
    speaker(SPEAKER_X[1], SPEAKER_Y[1], CONE - 12.0, Ink::Secondary),
    speaker(SPEAKER_X[1], SPEAKER_Y[1], CONE - 42.0, Ink::Secondary),
    speaker(SPEAKER_X[1], SPEAKER_Y[1], 17.0, Ink::Primary),
    // The cabinet's filters.
    Shape::Line(pt(10.0, 502.0), pt(CAB_W - 10.0, 502.0), Ink::Secondary),
    Shape::Line(
        pt(CAB_W / 2.0, 514.0),
        pt(CAB_W / 2.0, 590.0),
        Ink::Secondary,
    ),
    Shape::Text {
        at: pt(105.0, 522.0),
        text: "HIGH-PASS",
        size: TextSize::Small,
        ink: Ink::Secondary,
    },
    Shape::Text {
        at: pt(315.0, 522.0),
        text: "LOW-PASS",
        size: TextSize::Small,
        ink: Ink::Secondary,
    },
];

static CAB: [Control; 9] = [
    Control::widget(
        ControlKind::FileSelect(BlockKind::Cab),
        "Impulse response",
        Rect::new(10.0, IR_Y0, 214.0, IR_Y1),
    ),
    Control::widget(
        ControlKind::OpenFolder(BlockKind::Cab),
        "Folder",
        Rect::new(224.0, IR_Y0, 292.0, IR_Y1),
    ),
    Control::widget(
        ControlKind::Rescan(BlockKind::Cab),
        "Rescan",
        Rect::new(300.0, IR_Y0, 368.0, IR_Y1),
    ),
    Control::widget(
        ControlKind::Toggle,
        "On",
        Rect::new(380.0, 428.0, 408.0, 466.0),
    )
    .bound(Binding::CabOn),
    Control::widget(
        ControlKind::FileStatus(BlockKind::Cab),
        "",
        Rect::new(10.0, 472.0, CAB_W - 10.0, 486.0),
    ),
    Control::knob("Frequency", 70.0, 552.0, 20.0, Binding::CabHighPassHz),
    Control::widget(
        ControlKind::Toggle,
        "On",
        Rect::new(122.0, 536.0, 150.0, 572.0),
    )
    .bound(Binding::CabHighPassOn),
    Control::knob("Frequency", 280.0, 552.0, 20.0, Binding::CabLowPassHz),
    Control::widget(
        ControlKind::Toggle,
        "On",
        Rect::new(332.0, 536.0, 360.0, 572.0),
    )
    .bound(Binding::CabLowPassOn),
];

/// The NAM block: the capture's file, and a gain before and after it.
const NAM_H: f32 = 262.0;

static NAM_DRAWING: [Shape; 2] = [
    Shape::Rect {
        rect: Rect::new(4.0, 4.0, CAB_W - 4.0, NAM_H - 4.0),
        radius: 12.0,
        ink: Ink::Primary,
    },
    small_text(CAB_W / 2.0, 24.0, "NEURAL AMP MODELER CAPTURE"),
];

static NAM: [Control; 7] = [
    Control::widget(
        ControlKind::FileSelect(BlockKind::Nam),
        "Capture",
        Rect::new(20.0, 62.0, 356.0, 88.0),
    ),
    Control::widget(
        ControlKind::OpenFolder(BlockKind::Nam),
        "Folder",
        Rect::new(20.0, 98.0, 84.0, 122.0),
    ),
    Control::widget(
        ControlKind::Rescan(BlockKind::Nam),
        "Rescan",
        Rect::new(92.0, 98.0, 156.0, 122.0),
    ),
    Control::widget(
        ControlKind::Toggle,
        "On",
        Rect::new(372.0, 56.0, 400.0, 94.0),
    )
    .bound(Binding::NamOn),
    Control::widget(
        ControlKind::FileStatus(BlockKind::Nam),
        "",
        Rect::new(20.0, 132.0, CAB_W - 16.0, 146.0),
    ),
    Control::knob("Input", 140.0, 194.0, 26.0, Binding::NamInput),
    Control::knob("Output", 280.0, 194.0, 26.0, Binding::NamOutput),
];

/// The simulated cabinet: the box from the front and from the side with its microphones, what it
/// is beside them, the two microphones on the right, its filters under all.
const SIM_W: f32 = 1200.0;
const SIM_H: f32 = 588.0;
/// The middle column's edges, and its two halves'.
const SIDE_X: (f32, f32) = (454.0, 844.0);
const HALF_X: (f32, f32) = (642.0, 656.0);

const fn small_text(x: f32, y: f32, text: &'static str) -> Shape {
    Shape::Text {
        at: pt(x, y),
        text,
        size: TextSize::Small,
        ink: Ink::Secondary,
    }
}

static SIM_CAB_DRAWING: [Shape; 15] = [
    // The block's outline: what is inside it hides the chain behind.
    Shape::Rect {
        rect: Rect::new(4.0, 4.0, SIM_W - 4.0, SIM_H - 4.0),
        radius: 12.0,
        ink: Ink::Primary,
    },
    small_text(548.0, 296.0, "CABINET"),
    small_text(750.0, 296.0, "BACK"),
    small_text(548.0, 364.0, "SPEAKER"),
    Shape::Line(pt(868.0, 72.0), pt(868.0, 456.0), Ink::Secondary),
    small_text(MIC_X.1, 88.0, "MICROPHONE 1"),
    small_text(MIC_X.1, 324.0, "MICROPHONE 2"),
    // The speaker being pushed, the box and the floor, and the cabinet's filters.
    Shape::Line(pt(24.0, 480.0), pt(SIM_W - 24.0, 480.0), Ink::Secondary),
    Shape::Line(pt(290.0, 492.0), pt(290.0, 568.0), Ink::Secondary),
    Shape::Line(pt(630.0, 492.0), pt(630.0, 568.0), Ink::Secondary),
    Shape::Line(pt(910.0, 492.0), pt(910.0, 568.0), Ink::Secondary),
    small_text(150.0, 498.0, "SPEAKER DRIVE"),
    small_text(460.0, 498.0, "WOOD AND FLOOR"),
    small_text(770.0, 498.0, "HIGH-PASS"),
    small_text(1050.0, 498.0, "LOW-PASS"),
];

static SIM_CAB: [Control; 27] = [
    Control::widget(
        ControlKind::Toggle,
        "On",
        Rect::new(1142.0, 20.0, 1170.0, 58.0),
    )
    .bound(Binding::SimCabOn),
    Control::widget(
        ControlKind::CabFront,
        "Microphone",
        Rect::new(24.0, 46.0, 424.0, 446.0),
    )
    .bound(Binding::SimCab(SimControl::Position)),
    Control::widget(
        ControlKind::CabSide,
        "Microphone distance",
        Rect::new(SIDE_X.0, 84.0, SIDE_X.1, 270.0),
    )
    .bound(Binding::SimCab(SimControl::Distance)),
    sim_menu("Cabinet", SIDE_X.0, HALF_X.0, 304.0, SimControl::Box),
    sim_menu("Back", HALF_X.1, SIDE_X.1, 304.0, SimControl::Back),
    sim_menu("Speaker", SIDE_X.0, HALF_X.0, 372.0, SimControl::Speaker),
    sim_knob("Box volume", 750.0, 385.0, SimControl::Volume),
    sim_menu("Microphone 1", 892.0, 1176.0, 96.0, SimControl::Mic),
    sim_knob("Distance", MIC_X.0, 164.0, SimControl::Distance),
    sim_knob("Position", MIC_X.1, 164.0, SimControl::Position),
    sim_knob("Angle", MIC_X.2, 164.0, SimControl::Angle),
    sim_knob("Pan 1", MIC_X.0, 254.0, SimControl::Pan),
    sim_knob("Mic 1 / 2", MIC_X.1, 254.0, SimControl::Blend),
    sim_knob("Pan 2", MIC_X.2, 254.0, SimControl::Pan2),
    sim_menu("Microphone 2", 892.0, 1176.0, 332.0, SimControl::Mic2),
    sim_knob("Distance", MIC_X.0, 400.0, SimControl::Distance2),
    sim_knob("Position", MIC_X.1, 400.0, SimControl::Position2),
    sim_knob("Angle", MIC_X.2, 400.0, SimControl::Angle2),
    sim_knob("Drive", 115.0, 530.0, SimControl::Drive),
    Control::widget(
        ControlKind::Toggle,
        "On",
        Rect::new(167.0, 514.0, 195.0, 550.0),
    )
    .bound(Binding::SimCab(SimControl::DriveOn)),
    sim_knob("Wood", 390.0, 530.0, SimControl::Wood),
    sim_knob("Floor", 470.0, 530.0, SimControl::Floor),
    Control::widget(
        ControlKind::Toggle,
        "On",
        Rect::new(522.0, 514.0, 550.0, 550.0),
    )
    .bound(Binding::SimCab(SimControl::BodyOn)),
    Control::knob("Frequency", 735.0, 530.0, 20.0, Binding::SimCabHighPassHz),
    Control::widget(
        ControlKind::Toggle,
        "On",
        Rect::new(787.0, 514.0, 815.0, 550.0),
    )
    .bound(Binding::SimCabHighPassOn),
    Control::knob("Frequency", 1015.0, 530.0, 20.0, Binding::SimCabLowPassHz),
    Control::widget(
        ControlKind::Toggle,
        "On",
        Rect::new(1067.0, 514.0, 1095.0, 550.0),
    )
    .bound(Binding::SimCabLowPassOn),
];

/// The microphones' column: its three knobs across.
const MIC_X: (f32, f32, f32) = (934.0, 1034.0, 1134.0);

const fn sim_menu(label: &'static str, x0: f32, x1: f32, y: f32, control: SimControl) -> Control {
    Control::widget(ControlKind::Menu, label, Rect::new(x0, y, x1, y + 26.0))
        .bound(Binding::SimCab(control))
}

const fn sim_knob(label: &'static str, x: f32, y: f32, control: SimControl) -> Control {
    Control::knob(label, x, y, 20.0, Binding::SimCab(control))
}

/// The In block: the guitar's jack and the noise gate.
const END_W: f32 = 300.0;
const END_H: f32 = 260.0;

static INPUT_DRAWING: [Shape; 7] = [
    Shape::Rect {
        rect: Rect::new(10.0, 10.0, END_W - 10.0, END_H - 10.0),
        radius: 10.0,
        ink: Ink::Primary,
    },
    Shape::Text {
        at: pt(END_W / 2.0, 36.0),
        text: "INPUT",
        size: TextSize::Title,
        ink: Ink::Primary,
    },
    // The jack.
    Shape::Circle {
        center: pt(48.0, 130.0),
        radius: 14.0,
        ink: Ink::Primary,
    },
    Shape::Circle {
        center: pt(48.0, 130.0),
        radius: 5.0,
        ink: Ink::Primary,
    },
    Shape::Text {
        at: pt(48.0, 162.0),
        text: "GUITAR",
        size: TextSize::Small,
        ink: Ink::Secondary,
    },
    Shape::Line(pt(90.0, 62.0), pt(90.0, 230.0), Ink::Secondary),
    Shape::Text {
        at: pt(184.0, 70.0),
        text: "NOISE GATE",
        size: TextSize::Small,
        ink: Ink::Secondary,
    },
];

static INPUT: [Control; 4] = [
    Control::widget(
        ControlKind::Led,
        "Gate",
        Rect::new(240.0, 65.0, 250.0, 75.0),
    )
    .bound(Binding::GateOn),
    Control::knob("Threshold", 140.0, 130.0, 22.0, Binding::GateThreshold),
    Control::knob("Release", 228.0, 130.0, 22.0, Binding::GateRelease),
    Control::widget(
        ControlKind::Toggle,
        "Gate",
        Rect::new(170.0, 190.0, 198.0, 226.0),
    )
    .bound(Binding::GateOn),
];

/// The Out block: a seven-band equalizer, the two filters and the output jack.
const OUT_W: f32 = 580.0;
const OUT_H: f32 = 336.0;
/// The bands' faders, an octave apart, and the level's after them.
const fn eq_x(band: usize) -> f32 {
    52.0 + 44.0 * band as f32
}
const EQ_LEVEL_X: f32 = 366.0;

static OUTPUT_DRAWING: [Shape; 10] = [
    Shape::Rect {
        rect: Rect::new(10.0, 10.0, OUT_W - 10.0, OUT_H - 10.0),
        radius: 10.0,
        ink: Ink::Primary,
    },
    Shape::Text {
        at: pt(OUT_W / 2.0, 36.0),
        text: "OUTPUT",
        size: TextSize::Title,
        ink: Ink::Primary,
    },
    Shape::Text {
        at: pt(190.0, 70.0),
        text: "EQUALIZER",
        size: TextSize::Small,
        ink: Ink::Secondary,
    },
    Shape::Line(pt(342.0, 80.0), pt(342.0, 226.0), Ink::Secondary),
    Shape::Line(pt(400.0, 62.0), pt(400.0, 316.0), Ink::Secondary),
    Shape::Text {
        at: pt(450.0, 70.0),
        text: "HIGH-PASS",
        size: TextSize::Small,
        ink: Ink::Secondary,
    },
    Shape::Text {
        at: pt(520.0, 70.0),
        text: "LOW-PASS",
        size: TextSize::Small,
        ink: Ink::Secondary,
    },
    // The jack.
    Shape::Circle {
        center: pt(485.0, 280.0),
        radius: 14.0,
        ink: Ink::Primary,
    },
    Shape::Circle {
        center: pt(485.0, 280.0),
        radius: 5.0,
        ink: Ink::Primary,
    },
    Shape::Text {
        at: pt(485.0, 308.0),
        text: "OUT",
        size: TextSize::Small,
        ink: Ink::Secondary,
    },
];

const fn band(label: &'static str, i: u8) -> Control {
    let x = eq_x(i as usize);
    Control::widget(
        ControlKind::Slider,
        label,
        Rect::new(x - 8.0, 88.0, x + 8.0, 208.0),
    )
    .bound(Binding::OutEqBand(i))
}

static OUTPUT: [Control; 13] = [
    band("100", 0),
    band("200", 1),
    band("400", 2),
    band("800", 3),
    band("1.6k", 4),
    band("3.2k", 5),
    band("6.4k", 6),
    Control::widget(
        ControlKind::Slider,
        "Level",
        Rect::new(EQ_LEVEL_X - 8.0, 88.0, EQ_LEVEL_X + 8.0, 208.0),
    )
    .bound(Binding::OutEqLevel),
    Control::widget(
        ControlKind::Toggle,
        "On",
        Rect::new(176.0, 244.0, 204.0, 280.0),
    )
    .bound(Binding::OutEqOn),
    Control::knob("Frequency", 450.0, 130.0, 22.0, Binding::HighPassHz),
    Control::widget(
        ControlKind::Toggle,
        "On",
        Rect::new(436.0, 190.0, 464.0, 226.0),
    )
    .bound(Binding::HighPassOn),
    Control::knob("Frequency", 520.0, 130.0, 22.0, Binding::LowPassHz),
    Control::widget(
        ControlKind::Toggle,
        "On",
        Rect::new(506.0, 190.0, 534.0, 226.0),
    )
    .bound(Binding::LowPassOn),
];

/// The In block's face.
pub fn input() -> Face {
    Face {
        width: END_W,
        height: END_H,
        drawing: &INPUT_DRAWING,
        controls: &INPUT,
        power: Some(Binding::GateOn),
    }
}

/// The Out block's face.
pub fn output() -> Face {
    Face {
        width: OUT_W,
        height: OUT_H,
        drawing: &OUTPUT_DRAWING,
        controls: &OUTPUT,
        power: None,
    }
}

/// The pedal a player sees at position `model` of a block's type list, by name: types that share
/// a pedal share its name. Two names are two pedals, and turning one into the other is a swap,
/// not a setting.
pub fn pedal_name(kind: BlockKind, model: usize) -> &'static str {
    match (kind, PEDAL_KINDS.get(model)) {
        (BlockKind::Modulation, _) => crate::face::mod_kind_at(model as f32).display_name(),
        (BlockKind::Overdrive, Some(k))
            if !matches!(k, OverdriveKind::Green | OverdriveKind::Yellow) =>
        {
            k.display_name()
        }
        _ => kind.display_name(),
    }
}

/// The face of a block: the chosen archetype's for the amp, the type's at position `model` of
/// its list for a block whose types have different controls.
pub fn face(kind: BlockKind, archetype: Archetype, model: usize) -> Face {
    match kind {
        BlockKind::Overdrive => pedal(PEDAL_KINDS.get(model).copied().unwrap_or_default()),
        BlockKind::Amp => amp(archetype, Channel::Main),
        BlockKind::Cab => Face {
            width: CAB_W,
            height: CAB_H,
            drawing: &CAB_DRAWING,
            controls: &CAB,
            power: Some(Binding::CabOn),
        },
        BlockKind::Nam => Face {
            width: CAB_W,
            height: NAM_H,
            drawing: &NAM_DRAWING,
            controls: &NAM,
            power: Some(Binding::NamOn),
        },
        BlockKind::SimCab => Face {
            width: SIM_W,
            height: SIM_H,
            drawing: &SIM_CAB_DRAWING,
            controls: &SIM_CAB,
            power: Some(Binding::SimCabOn),
        },
        BlockKind::Delay => Face {
            width: PEDAL_W,
            height: PEDAL_H,
            drawing: &DELAY_DRAWING,
            controls: match crate::face::delay_kind_at(model as f32) {
                DelayKind::Tape => &TAPE_DELAY,
                DelayKind::Analog | DelayKind::Digital => &DELAY,
            },
            power: Some(Binding::DelayOn),
        },
        BlockKind::Reverb => Face {
            width: PEDAL_W,
            height: PEDAL_H,
            drawing: &REVERB_DRAWING,
            controls: &REVERB,
            power: Some(Binding::ReverbOn),
        },
        BlockKind::Modulation => modulation(crate::face::mod_kind_at(model as f32)),
        BlockKind::Tone => Face {
            width: PEDAL_W,
            height: PEDAL_H,
            drawing: &TONE_DRAWING,
            controls: &TONE,
            power: Some(Binding::ToneOn),
        },
        BlockKind::FiveBand => Face {
            width: FIVE_W,
            height: EQ_H,
            drawing: &FIVE_DRAWING,
            controls: &FIVE,
            power: Some(Binding::FiveBandOn),
        },
        BlockKind::Eq => Face {
            width: EQ_W,
            height: EQ_H,
            drawing: &EQ_DRAWING,
            controls: &EQ,
            power: Some(Binding::EqOn),
        },
        BlockKind::Split => Face {
            width: SPLIT_W,
            height: SPLIT_H,
            drawing: &SPLIT_DRAWING,
            controls: if model == 0 {
                &SPLIT_SIDES
            } else {
                &SPLIT_BANDS
            },
            power: None,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::face::{AmpControl, Scale};
    use amp_core::Controls;

    fn all_faces() -> Vec<Face> {
        let mut faces: Vec<Face> = Archetype::ALL
            .into_iter()
            .flat_map(|a| {
                [
                    amp(a, Channel::Main),
                    amp(a, Channel::Second),
                    amp(a, Channel::Third),
                ]
            })
            .collect();
        for kind in BlockKind::ALL {
            faces.push(face(kind, Archetype::default(), 0));
        }
        faces.extend(OverdriveKind::ALL.map(pedal));
        faces.extend(ModulationKind::ALL.map(modulation));
        faces.push(face(BlockKind::Split, Archetype::default(), 1));
        faces.push(input());
        faces.push(output());
        faces
    }

    #[test]
    fn controls_fit_the_face() {
        for face in all_faces() {
            for c in face.controls {
                let r = c.rect;
                assert!(r.min.x >= 0.0 && r.max.x <= face.width, "{}", c.label);
                assert!(r.min.y >= 0.0 && r.max.y <= face.height, "{}", c.label);
                assert!(r.width() > 0.0 && r.height() > 0.0, "{}", c.label);
            }
        }
    }

    #[test]
    fn controls_do_not_overlap() {
        for face in all_faces() {
            for (i, a) in face.controls.iter().enumerate() {
                for b in &face.controls[i + 1..] {
                    let apart = a.rect.max.x <= b.rect.min.x
                        || b.rect.max.x <= a.rect.min.x
                        || a.rect.max.y <= b.rect.min.y
                        || b.rect.max.y <= a.rect.min.y;
                    assert!(apart, "{} and {}", a.label, b.label);
                }
            }
        }
    }

    /// A row of positions has room for its names; a longer list needs a [`ControlKind::Menu`].
    #[test]
    fn choice_names_fit_their_cells() {
        for face in all_faces() {
            for c in face
                .controls
                .iter()
                .filter(|c| c.kind == ControlKind::Choice)
            {
                let Some(Scale::Steps(names)) = c.steps() else {
                    panic!("{} has no names", c.label);
                };
                let cell = c.rect.width() / names.len() as f32;
                for name in names {
                    // About 5.6 units a capital at the row's 8.5 lettering.
                    assert!(name.len() as f32 * 5.6 <= cell, "{name} in {cell}");
                }
            }
        }
    }

    /// A switch's rect is its box: ten units a position, with room for the box and its names.
    #[test]
    fn switch_rects_hold_their_positions() {
        for face in all_faces() {
            for c in face
                .controls
                .iter()
                .filter(|c| c.kind == ControlKind::Switch)
            {
                let Some(Scale::Steps(names)) = c.steps() else {
                    panic!("{} has no names", c.label);
                };
                assert!((2..=3).contains(&names.len()), "{}", c.label);
                assert_eq!(c.rect.height(), 10.0 * names.len() as f32, "{}", c.label);
                for name in names {
                    // The box is 14 wide and 5 apart from the names, 5.6 units a capital.
                    assert!(name.len() as f32 * 5.6 + 19.0 <= c.rect.width(), "{name}");
                }
            }
        }
    }

    #[test]
    fn an_amp_is_a_head() {
        for archetype in Archetype::ALL {
            let face = amp(archetype, Channel::Main);
            assert!(face.width > 2.0 * face.height);
        }
    }

    #[test]
    fn no_amp_has_a_control_twice() {
        for archetype in Archetype::ALL {
            let face = amp(archetype, Channel::Main);
            for control in AmpControl::ALL {
                let n = face
                    .controls
                    .iter()
                    .filter(|c| c.binding == Some(Binding::Amp(control)))
                    .count();
                assert!(n <= 1, "{archetype:?} {control:?}");
            }
        }
    }

    /// A second channel's knobs, its own or shared, are in the same places, with the switch back.
    #[test]
    fn a_second_channel_has_its_own_knobs() {
        for archetype in Archetype::ALL
            .into_iter()
            .filter(|a| a.channels().len() > 1)
        {
            let (main, second) = (
                amp(archetype, Channel::Main),
                amp(archetype, Channel::Second),
            );
            assert!(second.binds(Binding::Second(Gain)) || archetype == Archetype::CaliforniaLead);
            for a in main.controls.iter() {
                let Some(Binding::Amp(control)) = a.binding else {
                    continue;
                };
                let of_the_channel = [Binding::Amp(control), Binding::Second(control)];
                let mut same = second
                    .controls
                    .iter()
                    .filter(|b| b.binding.is_some_and(|b| of_the_channel.contains(&b)));
                match same.next() {
                    Some(b) => {
                        assert_eq!(a.rect, b.rect);
                        let numbered = b.label == "Volume II";
                        assert!(a.label == b.label || numbered, "{}", b.label);
                    }
                    // The lead circuit's knobs, and the Top Boost's tone controls.
                    None => assert!(
                        matches!(control, LeadDrive | LeadMaster)
                            || archetype == Archetype::BritishChime,
                        "{archetype:?} {control:?}"
                    ),
                }
                assert!(same.next().is_none(), "{control:?} twice");
            }
            assert!(main.binds(Binding::Channel) && second.binds(Binding::Channel));
        }
    }

    #[test]
    fn panels_follow_the_originals() {
        let labels = |a| -> Vec<&str> {
            amp(a, Channel::Main)
                .controls
                .iter()
                .filter(|c| c.kind == ControlKind::Knob)
                .map(|c| c.label)
                .collect()
        };
        assert_eq!(
            labels(Archetype::BritishChime),
            ["Volume", "Treble", "Bass", "Cut"]
        );
        assert_eq!(
            labels(Archetype::AmericanClean),
            ["Volume", "Treble", "Middle", "Bass"]
        );
        assert_eq!(
            labels(Archetype::BritishCrunch),
            ["Presence", "Bass", "Middle", "Treble", "Volume I"]
        );
        assert_eq!(
            labels(Archetype::ModernHighGain),
            [
                "Pre Gain",
                "Low",
                "Mid",
                "High",
                "Post Gain",
                "Resonance",
                "Presence"
            ]
        );
        assert_eq!(labels(Archetype::AmericanLead).last(), Some(&"Depth"));
        assert_eq!(labels(Archetype::BoutiqueLead).last(), Some(&"Thump"));
    }

    #[test]
    fn pedals_have_their_originals_controls() {
        let labels = |kind| -> Vec<&str> {
            pedal(kind)
                .controls
                .iter()
                .filter(|c| matches!(c.kind, ControlKind::Knob | ControlKind::Toggle))
                .map(|c| c.label)
                .collect()
        };
        use OverdriveKind::*;
        for (kind, want) in [
            (Green, &["Drive", "Level", "Tone"][..]),
            (Gold, &["Gain", "Output", "Treble"]),
            (Clean, &["Volume", "Gain", "Treble", "Bass"]),
            (OverdriveKind::Treble, &["Boost"]),
            (OverdriveKind::Mid, &["Spectrum", "Balance"]),
            (Tape, &["Boost", "+3 dB", "Bright"]),
            (Dyna, &["Output", "Sensitivity"]),
            (Ross, &["Sustain", "Volume"]),
            (Sustain, &["Level", "Attack", "Sustain"]),
        ] {
            assert_eq!(labels(kind), want);
        }
    }

    /// The menu of a shared pedal offers the types with its name, and a pedal alone has none.
    #[test]
    fn only_types_with_one_name_share_a_menu() {
        for (i, kind) in PEDAL_KINDS.into_iter().enumerate() {
            let name = |m| pedal_name(BlockKind::Overdrive, m);
            let mates: Vec<usize> = (0..PEDAL_KINDS.len())
                .filter(|m| name(*m) == name(i))
                .collect();
            let face = pedal(kind);
            let menu = face.controls.iter().find(|c| c.kind == ControlKind::Menu);
            match menu {
                Some(menu) => assert_eq!(menu.offers, mates),
                None => assert_eq!(mates, [i]),
            }
            let title = name(i).to_uppercase();
            assert!(
                face.drawing
                    .iter()
                    .any(|s| matches!(s, Shape::Text { text, .. } if *text == title))
            );
        }
    }

    #[test]
    fn each_modulation_is_a_pedal_with_its_originals_controls() {
        for (i, (kind, want)) in ModulationKind::ALL
            .into_iter()
            .zip([
                &["Rate", "Depth", "Mix"][..],
                &["Rate", "Range", "Color", "Filter Matrix", "Inverted", "Mix"],
                &["Speed", "Script", "Mix"],
                &["Pitch", "Delay", "Mix"],
                &["Speed", "Intensity"],
                &["Speed", "Intensity", "Volume", "Vibrato"],
                &["Fast", "Balance"],
            ])
            .enumerate()
        {
            let face = face(BlockKind::Modulation, Archetype::default(), i);
            let labels: Vec<&str> = face
                .controls
                .iter()
                .filter(|c| c.binding != face.power)
                .map(|c| c.label)
                .collect();
            assert_eq!(labels, want);
            let title = pedal_name(BlockKind::Modulation, i).to_uppercase();
            assert_eq!(title, kind.display_name().to_uppercase());
            assert!(
                face.drawing
                    .iter()
                    .any(|s| matches!(s, Shape::Text { text, .. } if *text == title))
            );
        }
    }

    /// A knob is either on the panel and heard, or off it and held at noon.
    #[test]
    fn knobs_off_the_panel_are_held_at_noon() {
        for archetype in Archetype::ALL {
            let c = Controls {
                archetype,
                gain: 0.9,
                bass: 0.9,
                mid: 0.9,
                treble: 0.9,
                presence: 0.9,
                master: 0.9,
                ..Controls::default()
            }
            .without_absent_knobs();
            for (control, value) in [
                (Gain, c.gain),
                (Bass, c.bass),
                (Mid, c.mid),
                (Treble, c.treble),
                (Presence, c.presence),
                (Master, c.master),
            ] {
                let drawn = amp(archetype, Channel::Main)
                    .controls
                    .iter()
                    .any(|k| k.binding == Some(Binding::Amp(control)));
                let expected = if drawn { 0.9 } else { 0.5 };
                assert_eq!(value, expected, "{archetype:?} {control:?}");
            }
        }
    }

    /// A panel has the low-end knob, the Bright switch and the two inputs exactly where the
    /// amp's circuit does.
    #[test]
    fn switches_are_drawn_where_the_circuit_has_them() {
        for archetype in Archetype::ALL {
            let chain = amp_core::Chain::for_archetype(archetype);
            let drawn = |b| {
                amp(archetype, Channel::Main)
                    .controls
                    .iter()
                    .any(|c| c.binding == Some(b))
            };
            assert_eq!(drawn(Binding::Channel), archetype.channels().len() > 1);
            assert_eq!(
                drawn(Binding::Amp(Resonance)),
                chain.power.feedback.has_resonance(),
                "{archetype:?}"
            );
            assert_eq!(
                drawn(Binding::Amp(LeadDrive)),
                chain.lead_drive.is_some(),
                "{archetype:?}"
            );
            assert_eq!(drawn(Binding::AmpEq(4)), chain.eq, "{archetype:?}");
            assert_eq!(
                drawn(Binding::Amp(LeadMaster)),
                chain.lead_drive.is_some(),
                "{archetype:?}"
            );
            assert_eq!(drawn(Binding::Bright), chain.bright.is_some());
            let second = amp_core::Chain::for_channel(archetype, amp_core::Channel::Second);
            assert_eq!(
                amp(archetype, Channel::Second).binds(Binding::Bright),
                second.bright.is_some(),
                "{archetype:?}"
            );
            assert_eq!(drawn(Binding::LowInput), chain.low_input);
            assert_eq!(drawn(Binding::Vintage), chain.power.feedback_switch);
            assert_eq!(
                drawn(Binding::TubeRectifier),
                chain.power.tube_rectifier.is_some()
            );
        }
    }

    #[test]
    fn cut_is_presence_turned_round() {
        let cut = amp(Archetype::BritishChime, Channel::Main)
            .controls
            .iter()
            .find(|c| c.label == "Cut")
            .copied()
            .unwrap();
        assert_eq!(cut.binding, Some(Binding::Amp(AmpControl::Presence)));
        assert!((cut.shown(0.2) - 0.8).abs() < 1e-6);
        assert!((cut.stored(cut.shown(0.3)) - 0.3).abs() < 1e-6);
    }
}
