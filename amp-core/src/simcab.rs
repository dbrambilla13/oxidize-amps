//! A loudspeaker cabinet computed instead of measured: box, speaker and microphone in, impulse
//! response out, for [`crate::Cabinet`] to play like a measured one.
//!
//! The cone is a set of small sources in front of the microphone, each with its distance and
//! angle, so nearness (proximity effect), the place on the cone, the angle and the other
//! speakers of the box come out of the geometry. The driver and the box are the textbook
//! second-order high-pass. What geometry does not give (a speaker's voice, a microphone's
//! presence peak) are bells on top. `docs/DESIGN.md`, "Simulated cabinet", says which numbers
//! have a source and which are estimates.
//!
//! The impulse response is linear; what the speaker adds when it is pushed is [`crate::cone`],
//! which [`SimCab::cabinet`] puts in front. Both allocate and take milliseconds: never call them
//! on the audio thread.

use std::f64::consts::PI;

use realfft::RealFftPlanner;
use realfft::num_complex::Complex;

use crate::cab::{Cabinet, pair_to_unity, to_unity};
use crate::cone::{Cone, Driver};
use crate::mix::pan_gains;
use crate::power;

/// Speed of sound, m/s.
const C: f64 = 343.0;
/// How fast a bend travels from the voice coil out along the paper, m/s (fitted).
const CONE_WAVE: f64 = 1050.0;
/// The grille in front of the cone's rim, m (fitted).
const GRILLE: f64 = 0.01;
/// Points per octave of the grid the response is computed on, from [`GRID_LOW_HZ`].
const PER_OCTAVE: f64 = 48.0;
const GRID_LOW_HZ: f64 = 20.0;
const GRID_POINTS: usize = 491;

/// One knob or menu of the simulated cabinet. The app saves each by its name here, and presets and
/// hosts a menu's choice by its number: never rename one, and add choices at the end.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SimControl {
    /// Number and diameter of the speakers.
    Box,
    /// The box's volume, 0 to 10: 5 is usual for its speakers, the ends half and double.
    Volume,
    Back,
    Speaker,
    Mic,
    /// Microphone to grille, in cm.
    Distance,
    /// Microphone from the cone's centre (0) to its edge (100), in percent.
    Position,
    /// Microphone off the speaker's axis, in degrees.
    Angle,
    /// A second microphone, or none, with its own place: on the speaker beside the first's, or on
    /// the same one in a box with one.
    Mic2,
    Distance2,
    Position2,
    Angle2,
    /// From the first microphone alone (0) to the second alone (10).
    Blend,
    /// Whether the speaker compresses and distorts ([`crate::cone`]): 0 or 1.
    DriveOn,
    /// How hard it is pushed, 0 to 10.
    Drive,
    /// Whether the box's wood and the floor are heard: 0 or 1.
    BodyOn,
    /// How much each of them is, 0 to 10.
    Wood,
    Floor,
    /// Where each microphone goes in a stereo block, -1 (left) to 1 (right). A mono one has
    /// no use for them.
    Pan,
    Pan2,
}

impl SimControl {
    /// In the order they are declared: the values are indexed by it.
    pub const ALL: [Self; 20] = [
        Self::Box,
        Self::Volume,
        Self::Back,
        Self::Speaker,
        Self::Mic,
        Self::Distance,
        Self::Position,
        Self::Angle,
        Self::Mic2,
        Self::Distance2,
        Self::Position2,
        Self::Angle2,
        Self::Blend,
        Self::DriveOn,
        Self::Drive,
        Self::BodyOn,
        Self::Wood,
        Self::Floor,
        Self::Pan,
        Self::Pan2,
    ];

    /// The choices of a menu; `None` for a knob.
    pub fn names(self) -> Option<&'static [&'static str]> {
        match self {
            Self::Box => Some(&BOX_NAMES),
            Self::Back => Some(&BACK_NAMES),
            Self::Speaker => Some(&SPEAKER_NAMES),
            Self::Mic => Some(&MIC_NAMES),
            Self::Mic2 => Some(&MIC2_NAMES),
            _ => None,
        }
    }

    pub fn range(self) -> (f32, f32) {
        match self {
            Self::Volume | Self::Blend | Self::Drive | Self::Wood | Self::Floor => (0.0, 10.0),
            Self::DriveOn | Self::BodyOn => (0.0, 1.0),
            Self::Distance | Self::Distance2 => (0.5, 30.0),
            Self::Position | Self::Position2 => (0.0, 100.0),
            Self::Angle | Self::Angle2 => (0.0, 45.0),
            Self::Pan | Self::Pan2 => (-1.0, 1.0),
            _ => (0.0, self.names().map_or(0, |n| n.len() - 1) as f32),
        }
    }

    /// A closed 4x12 with a dynamic microphone near the dust cap's edge, the speaker a little
    /// pushed; the second microphone is off.
    pub fn default_value(self) -> f32 {
        match self {
            Self::Box => 6.0,
            Self::Volume | Self::Blend | Self::Drive | Self::Wood | Self::Floor => 5.0,
            Self::Back => 0.0,
            Self::Speaker => 1.0,
            Self::Mic | Self::Angle | Self::Mic2 | Self::Angle2 | Self::BodyOn => 0.0,
            Self::Pan | Self::Pan2 => 0.0,
            Self::DriveOn => 1.0,
            Self::Distance | Self::Distance2 => 3.0,
            Self::Position => 30.0,
            Self::Position2 => 60.0,
        }
    }
}

const BOX_NAMES: [&str; 8] = [
    "1x8", "1x10", "1x12", "2x10", "2x12", "4x10", "4x12", "4x12 OS",
];
/// Speakers, diameter in inches, usual volume in litres (estimates from common boxes), and how much
/// taller than usual it is. The last is the American oversize 4x12, 32 7/8 inches high instead of
/// 30 1/4 and no wider or deeper: more air, with the same standing wave front to back.
const BOXES: [(usize, f64, f64, f64); 8] = [
    (1, 8.0, 18.0, 1.0),
    (1, 10.0, 28.0, 1.0),
    (1, 12.0, 45.0, 1.0),
    (2, 10.0, 60.0, 1.0),
    (2, 12.0, 90.0, 1.0),
    (4, 10.0, 120.0, 1.0),
    (4, 12.0, 150.0, 1.0),
    (4, 12.0, 163.5, 1.09),
];

/// Columns, rows and diameter in inches of a [`SimControl::Box`] choice, to draw it.
pub fn layout(choice: usize) -> (usize, usize, f32) {
    let (count, inches, ..) = BOXES[choice.min(BOXES.len() - 1)];
    let rows = if count > 2 { 2 } else { 1 };
    (count / rows, rows, inches as f32)
}

const BACK_NAMES: [&str; 3] = ["Closed", "Semi-open", "Open"];
/// How much of the air spring is left, and how much of the rear wave comes round.
const BACKS: [(f64, f64); 3] = [(1.0, 0.0), (0.35, 0.5), (0.0, 1.0)];

/// What each back does to the cone's resonance: how much the air that moves along adds to its mass,
/// and the Q of what is lost to leaks and wood. Closed: a measured 4x12's Q of 2. Open: a measured
/// speaker with and without its open box. The one between is an estimate.
const BACK_LOADS: [(f64, f64); 3] = [(1.0, 2.5), (1.2, 5.0), (1.35, 15.0)];

/// What a 12-inch cone moves, square metres.
const CONE_AREA: f64 = 0.053;

/// How much stiffer the box's air makes the suspension of its `count` speakers, `small` times
/// smaller than 12 inches.
fn air_spring(vas: f64, count: usize, small: f64, litres: f64) -> f64 {
    vas * small.powi(-4) * count as f64 / litres
}

/// A bump or dip: centre in Hz, height in dB, width in octaves.
type Bell = (f64, f64, f64);

struct Speaker {
    /// Free-air resonance and its Q.
    fs: f64,
    qts: f64,
    /// The suspension's stiffness as an air volume, litres, for a 12-inch cone.
    vas: f64,
    voice: &'static [Bell],
    /// Where the highs end, and how steeply (times 6 dB per octave).
    top_hz: f64,
    slope: f64,
    /// The raggedness of its paper cone in breakup: one cone's, since an average of several has
    /// shallower dips than any of them.
    ripple: &'static [Bell],
    /// How that changes with the place, dB more at the edge and less at the centre: the parts of
    /// the cone that move against each other. Empty where no measured cone has told.
    moving: &'static [Bell],
    /// Rated power (datasheets; that of the Silver 50 is an estimate).
    watts: f64,
    motor: Motor,
}

/// The electrical side of a speaker, 8 Ω and 12 inches: what the power amp feels. Measured apart
/// from the sound, so `fs` and `vas` are not the fitted ones of [`Speaker`]. The sources are in
/// `docs/DESIGN.md`, "Power supply and speaker".
struct Motor {
    /// Voice coil: DC resistance, and inductance against a measured G12M's (about 1 mH at 1 kHz).
    re: f64,
    coil: f64,
    fs: f64,
    /// Q of the resonance from the cone's own friction.
    qms: f64,
    /// The suspension's stiffness as an air volume, litres.
    vas: f64,
    /// Moving mass over the force factor squared: the resonance's capacitor, farads.
    cm: f64,
}

const SPEAKER_NAMES: [&str; 10] = [
    "Green 25",
    "Vintage 30",
    "British 75",
    "Alnico 15",
    "American 50",
    "Neo 100",
    "Silver 50",
    "Cream 65",
    "Black 200",
    "Shadow 90",
];

/// Reference speakers: Celestion G12M, Vintage 30, G12T-75 and Blue, Jensen C12N and
/// Tornado Special Edition (neodymium), the Oxford 12T6 of early-70s American combos, Celestion G12M-65,
/// Electro-Voice EVM12L and the Celestion C90 of Californian combos. All
/// fitted to measured IRs.
const SPEAKERS: [Speaker; 10] = [
    Speaker {
        fs: 76.0,
        qts: 0.92,
        vas: 77.0,
        voice: &[
            (620.0, 3.5, 0.27),
            (1400.0, 2.5, 0.31),
            (2250.0, 8.5, 0.22),
            (4150.0, 12.0, 0.33),
            (7300.0, -5.5, 0.16),
        ],
        top_hz: 9700.0,
        slope: 2.1,
        ripple: &[
            (930.0, 3.5, 0.1),
            (950.0, -4.5, 0.022),
            (1080.0, -4.5, 0.022),
            (1260.0, -2.0, 0.055),
            (1360.0, 3.5, 0.022),
            (1610.0, -2.0, 0.075),
            (1950.0, -2.5, 0.03),
            (2100.0, 1.5, 0.03),
            (2425.0, 5.0, 0.04),
            (2625.0, -4.0, 0.015),
            (2675.0, -3.5, 0.03),
            (3000.0, -3.5, 0.04),
            (3325.0, 2.5, 0.055),
            (3825.0, -1.5, 0.04),
            (4125.0, 2.5, 0.022),
            (4975.0, -2.0, 0.075),
            (6350.0, -5.0, 0.075),
            (7050.0, 4.0, 0.022),
            (7550.0, -5.0, 0.03),
            (8500.0, -4.5, 0.03),
            (9950.0, -3.5, 0.022),
            (10_850.0, 3.5, 0.04),
        ],
        moving: &[
            (420.0, 1.5, 0.14),
            (1970.0, 2.5, 0.14),
            (2600.0, -4.5, 0.055),
            (4075.0, 2.5, 0.075),
            (4975.0, 5.0, 0.022),
            (5425.0, -6.0, 0.14),
            (5675.0, 6.0, 0.022),
            (6100.0, -6.0, 0.022),
            (6650.0, -5.5, 0.022),
            (6950.0, 6.0, 0.03),
            (7900.0, -6.0, 0.1),
            (9000.0, 6.0, 0.03),
        ],
        watts: 25.0,
        motor: Motor {
            re: 6.73,
            coil: 1.0,
            fs: 80.8,
            qms: 8.8,
            vas: 30.8,
            cm: 176e-6,
        },
    },
    Speaker {
        fs: 75.0,
        qts: 0.68,
        vas: 75.0,
        voice: &[
            (690.0, 4.0, 0.32),
            (1100.0, -2.5, 0.26),
            (2650.0, 8.0, 0.58),
            (4500.0, 7.0, 0.28),
            (7000.0, -7.0, 0.2),
        ],
        top_hz: 5700.0,
        slope: 1.4,
        ripple: &[
            (960.0, 1.0, 0.14),
            (1000.0, -5.0, 0.015),
            (1030.0, 2.0, 0.022),
            (1140.0, -6.0, 0.03),
            (1160.0, -4.0, 0.015),
            (1240.0, 4.0, 0.04),
            (1380.0, -2.0, 0.015),
            (1590.0, 3.0, 0.03),
            (1840.0, -3.5, 0.075),
            (2175.0, 3.0, 0.055),
            (2625.0, -1.5, 0.022),
            (2700.0, 3.5, 0.015),
            (2800.0, -5.5, 0.055),
            (3100.0, 2.5, 0.04),
            (3475.0, -1.5, 0.022),
            (4000.0, 3.0, 0.04),
            (4300.0, -2.5, 0.03),
            (4900.0, 2.0, 0.14),
            (6550.0, -3.0, 0.022),
            (7350.0, -7.0, 0.04),
            (8000.0, 3.5, 0.04),
            (9550.0, 6.0, 0.055),
        ],
        moving: &[
            (380.0, 1.5, 0.14),
            (520.0, 2.0, 0.14),
            (1190.0, 1.5, 0.075),
            (1640.0, 3.0, 0.14),
            (2175.0, 3.0, 0.075),
            (3225.0, -6.0, 0.075),
            (4000.0, 4.5, 0.04),
            (4825.0, -6.0, 0.1),
            (5575.0, -4.0, 0.03),
            (6100.0, 5.5, 0.055),
            (7550.0, -6.0, 0.055),
            (8850.0, 6.0, 0.03),
        ],
        watts: 60.0,
        motor: Motor {
            re: 7.3,
            coil: 1.0,
            fs: 75.0,
            qms: 9.7,
            vas: 37.5,
            cm: 143e-6,
        },
    },
    Speaker {
        fs: 75.0,
        qts: 0.55,
        vas: 52.0,
        voice: &[
            (290.0, -3.0, 0.63),
            (1200.0, -5.0, 0.37),
            (3000.0, 3.0, 0.4),
            (4750.0, 2.5, 0.24),
            (7400.0, -6.5, 0.3),
        ],
        top_hz: 4400.0,
        slope: 1.7,
        ripple: &[
            (1080.0, -8.0, 0.022),
            (1170.0, 2.5, 0.075),
            (1420.0, -4.0, 0.055),
            (1610.0, 3.0, 0.055),
            (1810.0, 3.0, 0.022),
            (1970.0, -6.5, 0.04),
            (2125.0, -3.0, 0.022),
            (2350.0, 1.5, 0.04),
            (2675.0, 2.0, 0.03),
            (4000.0, -2.5, 0.1),
            (4175.0, -2.5, 0.022),
            (4825.0, 3.0, 0.055),
            (5925.0, -3.0, 0.015),
            (6100.0, -5.0, 0.14),
            (6200.0, 5.0, 0.03),
            (6850.0, -3.5, 0.03),
            (7450.0, 5.0, 0.03),
            (8000.0, -2.5, 0.03),
            (8500.0, 4.5, 0.04),
            (9400.0, -5.5, 0.04),
            (10_400.0, 3.0, 0.055),
            (11_500.0, -4.5, 0.022),
        ],
        moving: &[
            (350.0, 1.5, 0.14),
            (460.0, 3.0, 0.14),
            (620.0, 2.5, 0.14),
            (830.0, 2.0, 0.075),
            (1190.0, -1.5, 0.1),
            (1440.0, -3.0, 0.055),
            (2750.0, -2.5, 0.04),
            (3775.0, -2.5, 0.14),
            (5675.0, -6.0, 0.055),
            (7250.0, 4.5, 0.14),
            (8250.0, 5.5, 0.04),
            (9000.0, -6.0, 0.03),
        ],
        watts: 75.0,
        motor: Motor {
            re: 6.77,
            coil: 1.0,
            fs: 85.0,
            qms: 8.8,
            vas: 35.0,
            cm: 176e-6,
        },
    },
    Speaker {
        fs: 63.0,
        qts: 0.79,
        vas: 80.0,
        voice: &[
            (400.0, 6.5, 1.0),
            (1600.0, -6.5, 0.21),
            (2075.0, 8.5, 0.62),
            (4825.0, 8.5, 0.34),
            (7600.0, -12.5, 0.18),
        ],
        top_hz: 7250.0,
        slope: 2.1,
        ripple: &BREAKUP,
        moving: &[],
        watts: 15.0,
        motor: Motor {
            re: 6.06,
            coil: 0.87,
            fs: 79.9,
            qms: 10.8,
            vas: 39.0,
            cm: 163e-6,
        },
    },
    Speaker {
        fs: 107.0,
        qts: 1.41,
        vas: 60.0,
        voice: &[
            (530.0, 4.5, 0.64),
            (960.0, 0.5, 0.43),
            (1800.0, 4.5, 0.33),
            (2750.0, 3.0, 0.47),
            (3850.0, 4.0, 0.25),
            (8200.0, 5.5, 0.24),
        ],
        top_hz: 5500.0,
        slope: 1.5,
        ripple: &[
            (450.0, -0.5, 0.14),
            (780.0, 1.5, 0.075),
            (890.0, -2.0, 0.03),
            (1030.0, -1.5, 0.04),
            (1210.0, -4.0, 0.022),
            (1340.0, 3.0, 0.055),
            (1660.0, -4.0, 0.04),
            (1840.0, 2.5, 0.04),
            (2100.0, -3.0, 0.055),
            (2450.0, 3.5, 0.055),
            (2825.0, -4.5, 0.03),
            (3100.0, 2.0, 0.055),
            (3575.0, 2.0, 0.03),
            (4075.0, -2.0, 0.022),
            (4300.0, 2.0, 0.03),
            (4700.0, -3.5, 0.022),
            (5925.0, -3.5, 0.055),
            (6650.0, 3.0, 0.022),
            (7550.0, -3.0, 0.022),
            (7900.0, 4.5, 0.022),
            (9000.0, -4.5, 0.03),
            (9950.0, 4.0, 0.055),
        ],
        moving: &[
            (750.0, -1.0, 0.14),
            (1210.0, -4.5, 0.03),
            (1480.0, 3.0, 0.14),
            (1840.0, 4.5, 0.04),
            (2125.0, -3.0, 0.075),
            (2375.0, 2.5, 0.03),
            (2925.0, 6.0, 0.04),
            (3900.0, -2.5, 0.055),
            (4500.0, -3.0, 0.022),
            (4825.0, 4.5, 0.03),
            (6200.0, -3.0, 0.14),
            (8350.0, 4.5, 0.14),
        ],
        watts: 50.0,
        motor: Motor {
            re: 6.05,
            coil: 0.9,
            fs: 113.0,
            qms: 7.5,
            vas: 22.6,
            cm: 273e-6,
        },
    },
    Speaker {
        fs: 85.4,
        qts: 0.99,
        vas: 34.7,
        voice: &[
            (660.0, 3.0, 0.39),
            (1180.0, -1.0, 0.33),
            (2350.0, 9.5, 0.41),
            (4450.0, 5.0, 0.29),
            (6700.0, -11.0, 0.23),
        ],
        top_hz: 10_600.0,
        slope: 1.5,
        ripple: &[
            (890.0, 7.0, 0.03),
            (990.0, -4.0, 0.055),
            (1210.0, 1.5, 0.055),
            (1760.0, -1.5, 0.04),
            (2125.0, 2.5, 0.022),
            (2250.0, 1.5, 0.022),
            (2425.0, -1.5, 0.03),
            (2600.0, 2.0, 0.022),
            (2925.0, -2.0, 0.055),
            (3275.0, 3.5, 0.03),
            (4000.0, -1.5, 0.022),
            (4375.0, -2.0, 0.04),
            (4975.0, 4.0, 0.04),
            (5575.0, -3.0, 0.03),
            (6350.0, -2.0, 0.03),
            (7125.0, 2.5, 0.015),
            (7550.0, 2.0, 0.075),
            (8000.0, 2.0, 0.015),
            (8475.0, -1.5, 0.022),
            (8725.0, -7.0, 0.03),
            (9675.0, 3.0, 0.055),
            (10_850.0, -2.0, 0.022),
        ],
        moving: &[
            (1320.0, -2.0, 0.022),
            (1610.0, 1.5, 0.055),
            (1950.0, 3.0, 0.015),
            (2675.0, -3.5, 0.04),
            (3000.0, 3.0, 0.055),
            (3475.0, -3.0, 0.03),
            (4550.0, -1.5, 0.04),
            (5350.0, -3.0, 0.022),
            (5675.0, 3.5, 0.015),
            (7025.0, 6.0, 0.03),
            (7775.0, -6.0, 0.04),
            (8875.0, 6.0, 0.03),
        ],
        watts: 100.0,
        motor: Motor {
            re: 6.81,
            coil: 0.7,
            fs: 85.4,
            qms: 9.5,
            vas: 39.7,
            cm: 179e-6,
        },
    },
    Speaker {
        fs: 54.0,
        qts: 1.14,
        vas: 60.0,
        voice: &[
            (480.0, 7.5, 0.43),
            (890.0, 5.0, 0.17),
            (1950.0, 6.5, 0.36),
            (3750.0, 6.5, 0.38),
            (7200.0, 9.0, 0.17),
        ],
        top_hz: 5500.0,
        slope: 1.5,
        ripple: &[
            (400.0, -1.5, 0.03),
            (500.0, 2.0, 0.055),
            (850.0, 1.5, 0.075),
            (1090.0, -2.5, 0.075),
            (1280.0, 1.5, 0.055),
            (1440.0, -1.5, 0.04),
            (1680.0, 4.0, 0.075),
            (1970.0, -1.5, 0.075),
            (2350.0, -4.0, 0.04),
            (2600.0, 4.5, 0.04),
            (3175.0, -2.5, 0.04),
            (3525.0, -3.0, 0.022),
            (3775.0, 3.0, 0.022),
            (4000.0, -2.0, 0.022),
            (4250.0, 3.0, 0.022),
            (4625.0, 1.5, 0.03),
            (5275.0, -8.5, 0.03),
            (5750.0, -2.5, 0.022),
            (7050.0, 3.0, 0.03),
            (8750.0, 4.0, 0.04),
            (9250.0, -6.0, 0.03),
            (11_500.0, -4.0, 0.04),
        ],
        moving: &[
            (370.0, -1.0, 0.14),
            (910.0, -1.5, 0.14),
            (1120.0, -3.0, 0.14),
            (1360.0, -3.0, 0.055),
            (1680.0, 3.5, 0.1),
            (2325.0, -2.5, 0.055),
            (2800.0, -2.0, 0.055),
            (4000.0, 2.0, 0.14),
            (4175.0, 4.0, 0.022),
            (5125.0, 6.0, 0.04),
            (6450.0, -4.5, 0.03),
            (8750.0, -3.0, 0.14),
        ],
        watts: 50.0,
        motor: Motor {
            re: 7.47,
            coil: 0.9,
            fs: 95.7,
            qms: 14.6,
            vas: 38.0,
            cm: 162e-6,
        },
    },
    Speaker {
        fs: 75.0,
        qts: 1.25,
        vas: 76.0,
        voice: &[
            (390.0, -4.5, 0.65),
            (1470.0, -4.0, 0.27),
            (2700.0, 4.0, 0.38),
            (4750.0, 7.5, 0.35),
            (7250.0, -10.0, 0.17),
        ],
        top_hz: 6500.0,
        slope: 1.5,
        ripple: &[
            (950.0, 2.0, 0.075),
            (1080.0, -2.0, 0.015),
            (1260.0, 3.5, 0.015),
            (1320.0, -2.0, 0.015),
            (1340.0, -1.5, 0.015),
            (1380.0, 1.5, 0.015),
            (1460.0, -3.5, 0.04),
            (1680.0, 4.5, 0.03),
            (1890.0, -1.5, 0.055),
            (2225.0, 1.5, 0.04),
            (2450.0, -1.0, 0.04),
            (2675.0, 1.0, 0.022),
            (2825.0, -2.5, 0.022),
            (2950.0, -1.0, 0.015),
            (3275.0, 2.5, 0.04),
            (3950.0, -2.0, 0.015),
            (4425.0, -1.5, 0.022),
            (6550.0, 1.0, 0.022),
            (7125.0, -1.5, 0.04),
            (8250.0, 3.0, 0.022),
            (10_250.0, -2.5, 0.03),
            (11_500.0, 1.5, 0.04),
        ],
        moving: &[
            (1060.0, 4.0, 0.03),
            (1140.0, -4.5, 0.04),
            (1260.0, 3.0, 0.022),
            (1320.0, -4.5, 0.015),
            (1480.0, -5.0, 0.03),
            (1640.0, 6.0, 0.04),
            (1810.0, -3.5, 0.04),
            (2875.0, 5.0, 0.022),
            (4975.0, -2.5, 0.03),
            (6825.0, -4.0, 0.04),
            (7550.0, 4.5, 0.03),
            (8375.0, 3.5, 0.022),
        ],
        watts: 65.0,
        motor: Motor {
            re: 6.7,
            coil: 1.0,
            fs: 75.0,
            qms: 5.4,
            vas: 37.5,
            cm: 220e-6,
        },
    },
    Speaker {
        fs: 55.0,
        qts: 0.32,
        vas: 82.9,
        voice: &[
            (420.0, -2.5, 0.4),
            (1460.0, -4.0, 0.38),
            (2700.0, 2.0, 0.37),
            (5450.0, 6.0, 0.29),
            (7400.0, -6.5, 0.24),
        ],
        top_hz: 3800.0,
        slope: 2.0,
        ripple: &[
            (1000.0, 2.5, 0.022),
            (1190.0, 2.0, 0.03),
            (1360.0, -2.0, 0.022),
            (1730.0, -2.5, 0.015),
            (1920.0, 1.5, 0.055),
            (2275.0, -3.5, 0.03),
            (2425.0, -1.5, 0.022),
            (2625.0, 2.5, 0.055),
            (2825.0, 1.5, 0.022),
            (3325.0, -1.5, 0.1),
            (3825.0, 4.5, 0.022),
            (4700.0, -4.0, 0.03),
            (5125.0, 4.5, 0.04),
            (6000.0, -5.5, 0.03),
            (6650.0, 2.5, 0.015),
            (6825.0, -2.0, 0.015),
            (7025.0, -6.0, 0.015),
            (7550.0, 2.5, 0.055),
            (8250.0, -2.5, 0.015),
            (8725.0, 3.5, 0.022),
            (9250.0, -2.5, 0.015),
            (11_175.0, -2.0, 0.055),
        ],
        moving: &[
            (1590.0, 2.5, 0.022),
            (1950.0, 3.5, 0.055),
            (2375.0, -4.5, 0.055),
            (2625.0, 3.5, 0.04),
            (3000.0, -3.0, 0.015),
            (4425.0, -2.5, 0.055),
            (5050.0, 5.0, 0.04),
            (5675.0, -6.0, 0.04),
            (6450.0, 4.5, 0.04),
            (7450.0, 5.5, 0.015),
            (7775.0, -6.0, 0.022),
            (8375.0, 6.0, 0.015),
        ],
        watts: 200.0,
        motor: Motor {
            re: 5.71,
            coil: 0.84,
            fs: 55.0,
            qms: 4.4,
            vas: 82.9,
            cm: 124e-6,
        },
    },
    Speaker {
        fs: 85.0,
        qts: 0.77,
        vas: 70.0,
        voice: &[
            (700.0, 1.5, 0.31),
            (2500.0, 8.0, 0.33),
            (4500.0, 6.0, 0.49),
            (6200.0, -6.0, 0.19),
        ],
        top_hz: 6200.0,
        slope: 1.8,
        ripple: &[
            (990.0, -2.5, 0.015),
            (1160.0, 2.0, 0.015),
            (1420.0, -1.5, 0.04),
            (1520.0, 3.0, 0.022),
            (1760.0, -4.0, 0.022),
            (2100.0, 2.0, 0.03),
            (2525.0, 1.5, 0.04),
            (2875.0, -3.5, 0.03),
            (3100.0, 2.5, 0.03),
            (3625.0, 1.5, 0.04),
            (4375.0, -2.5, 0.055),
            (4825.0, 2.0, 0.03),
            (5125.0, 5.0, 0.03),
            (5675.0, -6.0, 0.04),
            (6450.0, 5.5, 0.03),
            (6825.0, -3.0, 0.022),
            (7250.0, 3.0, 0.015),
            (7675.0, -5.0, 0.03),
            (8375.0, 2.0, 0.015),
            (8725.0, -2.0, 0.015),
            (9675.0, 6.5, 0.04),
            (11_325.0, -5.0, 0.04),
        ],
        moving: &[
            (2925.0, 3.0, 0.03),
            (4625.0, 3.5, 0.015),
            (4900.0, -3.0, 0.022),
            (5675.0, -6.0, 0.03),
            (6000.0, 6.0, 0.03),
            (6825.0, -6.0, 0.03),
            (7350.0, 6.0, 0.022),
            (7900.0, 4.5, 0.015),
            (8375.0, 6.0, 0.015),
            (8475.0, -6.0, 0.015),
            (8600.0, -6.0, 0.015),
            (9000.0, 5.0, 0.03),
        ],
        watts: 90.0,
        motor: Motor {
            re: 6.9,
            coil: 1.0,
            fs: 85.0,
            qms: 6.1,
            vas: 35.0,
            cm: 154e-6,
        },
    },
];

/// [`Speaker::ripple`] where no measured cone has given one: as deep as theirs, at made-up notes.
const BREAKUP: [Bell; 22] = [
    (1090.0, 2.0, 0.05),
    (1210.0, -2.5, 0.05),
    (1340.0, 2.5, 0.05),
    (1520.0, -2.0, 0.06),
    (1700.0, 1.5, 0.05),
    (1890.0, -3.5, 0.05),
    (2100.0, 2.0, 0.05),
    (2310.0, -2.0, 0.05),
    (2590.0, 3.0, 0.06),
    (3000.0, -3.0, 0.06),
    (3420.0, 2.0, 0.05),
    (3800.0, 1.5, 0.05),
    (4200.0, -3.0, 0.05),
    (4660.0, 2.0, 0.05),
    (5160.0, -2.5, 0.05),
    (5660.0, 2.5, 0.05),
    (6270.0, -3.5, 0.05),
    (6990.0, 2.5, 0.05),
    (7770.0, -3.5, 0.05),
    (8660.0, 3.5, 0.05),
    (9660.0, -4.0, 0.05),
    (10_770.0, 3.0, 0.05),
];

/// The speaker beside another of the same model in one box: its ripple a little higher, and this on
/// top. A little less far apart than two cones measured in three 4x12s; which way is made up.
const NEIGHBOUR_RIPPLE: f64 = 1.03;
const NEIGHBOUR: [Bell; 6] = [
    (750.0, 1.5, 0.2),
    (1500.0, -1.0, 0.15),
    (3000.0, 2.0, 0.2),
    (5300.0, -2.5, 0.2),
    (7500.0, 6.0, 0.18),
    (10_000.0, -5.5, 0.2),
];

/// What a closed box's first standing wave does around its own frequency (1.0): the dip and its
/// shoulders found in three measured 4x12s.
const BOX_MODE: [Bell; 9] = [
    (0.651, -0.9, 0.075),
    (0.832, 2.0, 0.1),
    (0.962, -1.5, 0.03),
    (1.034, -8.9, 0.04),
    (1.049, -2.6, 0.015),
    (1.095, 1.8, 0.022),
    (1.177, 4.8, 0.1),
    (1.4, -1.6, 0.04),
    (2.067, 2.6, 0.075),
];

/// The panels of a [`WOOD_LITRES`] box: note in Hz, and level against the cone at full (estimates).
const WOOD: [(f64, f64); 4] = [(130.0, 0.5), (205.0, -0.45), (290.0, 0.4), (385.0, -0.35)];
const WOOD_LITRES: f64 = 150.0;
/// How long the wood takes to fall by 60 dB, seconds.
const WOOD_SECONDS: f64 = 0.07;
/// The floor hears the cone from the side, so without its highs, Hz.
const FLOOR_HZ: f64 = 2500.0;

struct Mic {
    /// Share of pressure gradient: 0 omni, 0.5 cardioid, 1 figure of eight.
    gradient: f64,
    /// First-order low cut, Hz: makers trade it for the proximity effect.
    low_hz: f64,
    voice: &'static [Bell],
    top_hz: f64,
    slope: f64,
    /// What 45 degrees cost at 10 kHz, dB, beyond the pattern.
    off_axis_db: f64,
}

const MIC_NAMES: [&str; 5] = [
    "Dynamic 57",
    "Dynamic 421",
    "Ribbon 121",
    "Condenser",
    "None",
];

/// [`SimControl::Mic2`]: off, then the same microphones.
const MIC2_NAMES: [&str; 5] = [
    "Off",
    MIC_NAMES[0],
    MIC_NAMES[1],
    MIC_NAMES[2],
    MIC_NAMES[3],
];

/// Reference microphones: Shure SM57, Sennheiser MD421, Royer R-121, a flat large condenser, and
/// an ideal omni point. The first four fitted to measured IRs.
const MICS: [Mic; 5] = [
    Mic {
        gradient: 0.5,
        low_hz: 210.0,
        voice: &[
            (2900.0, 2.0, 0.62),
            (5500.0, 5.0, 0.38),
            (4125.0, -1.0, 0.03),
            (4550.0, -1.0, 0.14),
            (5925.0, 2.5, 0.055),
            (8250.0, -1.0, 0.04),
        ],
        top_hz: 13_000.0,
        slope: 2.0,
        off_axis_db: 4.1,
    },
    Mic {
        gradient: 0.5,
        low_hz: 110.0,
        voice: &[
            (2100.0, -2.0, 0.52),
            (4350.0, 7.5, 1.25),
            (550.0, 1.0, 0.14),
            (3575.0, -1.5, 0.1),
            (4175.0, 3.0, 0.055),
            (4975.0, 1.0, 0.1),
            (5825.0, -6.0, 0.04),
            (8500.0, -1.5, 0.1),
        ],
        top_hz: 15_000.0,
        slope: 2.0,
        off_axis_db: 4.0,
    },
    Mic {
        gradient: 1.0,
        low_hz: 160.0,
        voice: &[(3700.0, 2.5, 1.01)],
        top_hz: 8000.0,
        slope: 1.0,
        off_axis_db: 1.0,
    },
    Mic {
        gradient: 0.5,
        low_hz: 140.0,
        voice: &[(10_600.0, 2.5, 0.55)],
        top_hz: 19_000.0,
        slope: 2.0,
        off_axis_db: 3.0,
    },
    Mic {
        gradient: 0.0,
        low_hz: 5.0,
        voice: &[],
        top_hz: 40_000.0,
        slope: 1.0,
        off_axis_db: 0.0,
    },
];

/// The settings of a simulated cabinet, each in its control's own unit ([`SimControl::range`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SimCab {
    pub values: [f32; SimControl::ALL.len()],
}

impl Default for SimCab {
    fn default() -> Self {
        Self {
            values: SimControl::ALL.map(SimControl::default_value),
        }
    }
}

/// A small piece of a cone: distance to the microphone, cosine to its axis, distance from the
/// cone's centre (as a share of the radius and in metres) and area.
struct Patch {
    distance: f64,
    cos: f64,
    share: f64,
    radius: f64,
    area: f64,
}

impl SimCab {
    pub fn get(&self, control: SimControl) -> f32 {
        let v = self.values[control as usize];
        let (lo, hi) = control.range();
        if v.is_finite() {
            v.clamp(lo, hi)
        } else {
            control.default_value()
        }
    }

    pub fn set(&mut self, control: SimControl, value: f32) {
        self.values[control as usize] = value;
    }

    fn choice(&self, control: SimControl) -> usize {
        self.get(control).round() as usize
    }

    /// The same cabinet with the second microphone as its only one; `None` if it is off.
    fn second(&self) -> Option<Self> {
        let mic = self.choice(SimControl::Mic2).checked_sub(1)?;
        let mut second = *self;
        second.set(SimControl::Mic, mic as f32);
        second.set(SimControl::Distance, self.get(SimControl::Distance2));
        second.set(SimControl::Position, self.get(SimControl::Position2));
        second.set(SimControl::Angle, self.get(SimControl::Angle2));
        second.set(SimControl::Mic2, 0.0);
        Some(second)
    }

    /// "4x12 Vintage 30, Dynamic 57", and "+ Ribbon 121" with a second microphone.
    pub fn describe(&self) -> String {
        let name = |c: SimControl| c.names().map_or("", |n| n[self.choice(c)]);
        let mut text = format!(
            "{} {}, {}",
            name(SimControl::Box),
            name(SimControl::Speaker),
            name(SimControl::Mic)
        );
        if self.choice(SimControl::Mic2) > 0 {
            text += " + ";
            text += name(SimControl::Mic2);
        }
        text
    }

    /// The whole cabinet, ready to play: the speaker being pushed, if it is on, then the
    /// impulse response.
    pub fn cabinet(&self, sample_rate: u32) -> Cabinet {
        let cone = (self.choice(SimControl::DriveOn) == 1).then(|| {
            Cone::new(
                self.get(SimControl::Drive),
                &self.driver(),
                sample_rate.max(8000) as f32,
            )
        });
        let mics = self.mics(sample_rate);
        Cabinet::new(&self.sum(&mics, sample_rate))
            .with_sides(self.sides(&mics, sample_rate))
            .with_cone(cone)
    }

    /// The impulse response of a mono block at `sample_rate`, minimum phase (so with no delay of its
    /// own) and at the level [`crate::prepare_ir`] gives a measured one.
    ///
    /// Two microphones are in phase: neither response has the delay of its distance, as if the
    /// recordings had been aligned, so they add up without the comb of two real distances.
    pub fn ir(&self, sample_rate: u32) -> Vec<f32> {
        self.sum(&self.mics(sample_rate), sample_rate)
    }

    /// Each microphone's response alone, at unity gain.
    fn mics(&self, sample_rate: u32) -> (Vec<f32>, Option<Vec<f32>>) {
        let second = self.second().map(|s| s.one_mic_ir(sample_rate, true));
        (self.one_mic_ir(sample_rate, false), second)
    }

    /// Both microphones at the blend's shares, wherever they are panned.
    fn sum(&self, (first, second): &(Vec<f32>, Option<Vec<f32>>), sample_rate: u32) -> Vec<f32> {
        let mut ir = first.clone();
        if let Some(second) = second {
            let blend = self.get(SimControl::Blend) / 10.0;
            for (a, b) in ir.iter_mut().zip(second) {
                *a += blend * (b - *a);
            }
            to_unity(&mut ir, sample_rate);
        }
        ir
    }

    /// What reaches the left and the right of a stereo block with the microphones panned, at the
    /// power of the two sides together with both in the middle, where each side is [`Self::sum`]:
    /// `None` then.
    fn sides(
        &self,
        (first, second): &(Vec<f32>, Option<Vec<f32>>),
        sample_rate: u32,
    ) -> Option<[Vec<f32>; 2]> {
        let (one, two) = (self.get(SimControl::Pan), self.get(SimControl::Pan2));
        if one == 0.0 && (two == 0.0 || second.is_none()) {
            return None;
        }
        let blend = second
            .as_ref()
            .map_or(0.0, |_| self.get(SimControl::Blend) / 10.0);
        let ((l1, r1), (l2, r2)) = (pan_gains(one), pan_gains(two));
        let mut sides = [(l1, l2), (r1, r2)].map(|(g1, g2)| {
            let mut ir: Vec<f32> = first.iter().map(|v| (1.0 - blend) * g1 * v).collect();
            for (a, b) in ir.iter_mut().zip(second.iter().flatten()) {
                *a += blend * g2 * b;
            }
            ir
        });
        pair_to_unity(&mut sides, sample_rate);
        Some(sides)
    }

    /// `beside`: on the speaker next to the first, if the box has one.
    fn one_mic_ir(&self, sample_rate: u32, beside: bool) -> Vec<f32> {
        let level = self.levels_db(beside);
        // About 170 ms, so that the lowest resonance has died before the transform wraps round.
        let n = (sample_rate.max(8000) as usize / 6).next_power_of_two();
        let bin = f64::from(sample_rate.max(8000)) / n as f64;
        let mut planner = RealFftPlanner::<f64>::new();
        let fwd = planner.plan_fft_forward(n);
        let inv = planner.plan_fft_inverse(n);
        let scale = 1.0 / n as f64;

        // Minimum phase through the cepstrum: fold the log magnitude's onto positive time.
        let mut spectrum: Vec<Complex<f64>> = (0..=n / 2)
            .map(|k| {
                let db = at(&level, k as f64 * bin);
                Complex::new(db * std::f64::consts::LN_10 / 20.0, 0.0)
            })
            .collect();
        let mut time = vec![0.0; n];
        // The sizes come from the plans, so these cannot fail.
        let _ = inv.process(&mut spectrum, &mut time);
        for (i, t) in time.iter_mut().enumerate() {
            *t *= scale
                * match i {
                    0 => 1.0,
                    i if i < n / 2 => 2.0,
                    i if i == n / 2 => 1.0,
                    _ => 0.0,
                };
        }
        let _ = fwd.process(&mut time, &mut spectrum);
        for s in &mut spectrum {
            *s = s.exp();
        }
        // The transform back takes real ends only.
        for end in [0, n / 2] {
            spectrum[end].im = 0.0;
        }
        let _ = inv.process(&mut spectrum, &mut time);

        let len = n / 2;
        let fade = len / 4;
        let mut ir: Vec<f32> = time
            .iter()
            .take(len)
            .enumerate()
            .map(|(i, t)| {
                let left = (len - i).min(fade) as f64 / fade as f64;
                (t * scale * left) as f32
            })
            .collect();
        if self.choice(SimControl::BodyOn) == 1 {
            self.add_body(&mut ir, f64::from(sample_rate.max(8000)));
        }
        to_unity(&mut ir, sample_rate);
        ir
    }

    /// The box's panels ringing along, and the sound that comes back from the floor.
    fn add_body(&self, ir: &mut [f32], rate: f64) {
        let (_, inches, litres, _) = BOXES[self.choice(SimControl::Box)];
        let dry: Vec<f64> = ir.iter().map(|&v| f64::from(v)).collect();
        let amount = |c: SimControl| (f64::from(self.get(c)) / 10.0).powi(2);

        // A smaller box has smaller, higher panels; without its back it has lost the largest one.
        let (spring, _) = BACKS[self.choice(SimControl::Back)];
        let wood = amount(SimControl::Wood) * (0.5 + 0.5 * spring);
        let higher = (WOOD_LITRES / self.litres(litres)).cbrt();
        for (hz, level) in WOOD {
            // A two-pole resonator, `level` high at its note.
            let turn = 2.0 * PI * hz * higher / rate;
            let r = 10f64.powf(-3.0 / (WOOD_SECONDS * rate));
            let (a1, a2) = (2.0 * r * turn.cos(), -r * r);
            let b = 0.5 * (1.0 - r * r) * wood * level;
            let (mut x1, mut x2, mut y1, mut y2) = (0.0, 0.0, 0.0, 0.0);
            for (out, &x) in ir.iter_mut().zip(&dry) {
                let y = b * (x - x2) + a1 * y1 + a2 * y2;
                (x2, x1, y2, y1) = (x1, x, y1, y);
                *out += y as f32;
            }
        }

        // The box stands on the floor and the microphone is on an upper speaker. At 10 as loud as a
        // hard floor makes it, less for the longer way.
        let (_, rows, _) = layout(self.choice(SimControl::Box));
        let height = inches * 0.0254 * (0.7 + 1.02 * (rows - 1) as f64);
        let near = f64::from(self.get(SimControl::Distance)) / 100.0;
        let direct = near + GRILLE + 0.2 * inches * 0.0254;
        let detour = direct.hypot(2.0 * height);
        let level = amount(SimControl::Floor) * direct / detour;
        let late = ((detour - direct) / C * rate).round() as usize;
        let step = 1.0 - (-2.0 * PI * FLOOR_HZ / rate).exp();
        let mut dull = 0.0;
        for (out, &x) in ir.iter_mut().skip(late).zip(&dry) {
            dull += (x - dull) * step;
            *out += (level * dull) as f32;
        }
    }

    /// The box's volume from the usual one.
    fn litres(&self, usual: f64) -> f64 {
        usual * 2f64.powf(f64::from(self.get(SimControl::Volume) - 5.0) / 5.0)
    }

    /// The impedance it loads the power amp with. Speakers wired to the box's 8 Ω are one speaker's
    /// curve; the microphone, the wood and the drive are not in it.
    pub fn load(&self) -> power::Speaker {
        let (count, inches, litres, _) = BOXES[self.choice(SimControl::Box)];
        let back = self.choice(SimControl::Back);
        let motor = &SPEAKERS[self.choice(SimControl::Speaker)].motor;
        let small = 12.0 / inches;
        // Between a Celestion's 10 and 12 inch versions: resonance, mass and inductance.
        let fs = motor.fs * small.powf(1.7);
        let alpha = air_spring(BACKS[back].0 * motor.vas, count, small, self.litres(litres));
        let (mass, box_q) = BACK_LOADS[back];
        // Friction is the same whatever the spring and the mass: the Q goes with their product's root.
        let qms = motor.qms * ((1.0 + alpha) * mass).sqrt();
        power::Speaker::resonant(
            motor.re,
            motor.coil * small.powi(-2),
            fs * ((1.0 + alpha) / mass).sqrt(),
            1.0 / (1.0 / qms + 1.0 / box_q),
            motor.cm * small.sqrt() * mass,
        )
    }

    /// One of its speakers, for [`Cone`] to push.
    fn driver(&self) -> Driver {
        let (count, inches, litres, _) = BOXES[self.choice(SimControl::Box)];
        let speaker = &SPEAKERS[self.choice(SimControl::Speaker)];
        let motor = &speaker.motor;
        let spring = BACKS[self.choice(SimControl::Back)].0;
        let small = 12.0 / inches;
        let air = air_spring(spring * motor.vas, count, small, self.litres(litres));
        // The mass from the resonance and the suspension, newtons per metre: rho c squared times the
        // cone's area squared over `vas`. The force factor from the mass; a smaller cone is lighter
        // with its area.
        let stiffness = 1.42e5 * CONE_AREA.powi(2) / (motor.vas * 1e-3);
        let mass = stiffness / (2.0 * PI * motor.fs).powi(2);
        let force = (mass * small.powi(-2) / (motor.cm * small.sqrt())).sqrt();
        Driver {
            load: self.load(),
            suspension: 1.0 / (1.0 + air),
            force,
            watts: speaker.watts,
            count,
        }
    }

    /// The speaker's resonance in its box, Hz, and its Q.
    fn resonance(&self) -> (f64, f64) {
        let (count, inches, litres, _) = BOXES[self.choice(SimControl::Box)];
        let (spring, _) = BACKS[self.choice(SimControl::Back)];
        let speaker = &SPEAKERS[self.choice(SimControl::Speaker)];
        // A smaller cone is lighter and stiffer: it resonates and breaks up higher.
        let small = 12.0 / inches;
        let alpha = air_spring(spring * speaker.vas, count, small, self.litres(litres));
        let stiffer = (1.0 + alpha).sqrt();
        (speaker.fs * small.sqrt() * stiffer, speaker.qts * stiffer)
    }

    /// The response in dB on the grid ([`grid_hz`]), at no particular level.
    fn levels_db(&self, beside: bool) -> Vec<f64> {
        let (count, inches, litres, taller) = BOXES[self.choice(SimControl::Box)];
        let (spring, rear) = BACKS[self.choice(SimControl::Back)];
        let speaker = &SPEAKERS[self.choice(SimControl::Speaker)];
        let mic = &MICS[self.choice(SimControl::Mic)];
        let litres = self.litres(litres);
        let tilt = f64::from(self.get(SimControl::Angle)).to_radians();
        let near = self.patches(count, inches);
        // From the cone's centre (-1) to its edge (1), no further than most speakers were measured.
        let place = (f64::from(self.get(SimControl::Position)) / 50.0 - 1.0).clamp(-0.6, 0.4);

        let small = 12.0 / inches;
        let (resonance, q) = self.resonance();
        let voice_shift = small.powf(0.4);
        let beside = beside && count > 1;
        let ripple_shift = voice_shift * if beside { NEIGHBOUR_RIPPLE } else { 1.0 };
        let breakup_hz = 3200.0 * small;
        let depth = 0.7 * (litres / taller / 1000.0).cbrt();
        // The first standing wave between the baffle and a closed back; inside, the box is shallower.
        let box_mode = C / (2.0 * 0.8 * depth);
        // From the back of the cone, out of the box and round to the microphone.
        let round = 2.0 * depth + 0.5 * inches * 0.0254 * if count > 1 { 2.0 } else { 1.2 };

        (0..GRID_POINTS)
            .map(|i| {
                let f = grid_hz(i);
                let k = 2.0 * PI * f / C;
                let mut sum = Complex::new(0.0, 0.0);
                let mut moving = 0.0;
                for p in &near {
                    // In breakup the outer paper stops following the voice coil.
                    let w = p.area * (-p.share.powi(4) * f / breakup_hz).exp();
                    moving += w;
                    let phase = -k * p.distance - 2.0 * PI * f * p.radius / CONE_WAVE;
                    let pressure = Complex::from_polar(w / p.distance, phase);
                    let gradient = Complex::new(1.0, -1.0 / (k * p.distance)) * p.cos;
                    sum += pressure * (gradient * mic.gradient + (1.0 - mic.gradient));
                }
                let behind = rear * (1.0 + (f / 800.0).powi(2)).powf(-0.5) / round;
                sum = sum * (count as f64 / moving)
                    - Complex::from_polar(behind * count as f64, -k * round);

                let x = f / resonance;
                let driver = x * x / ((1.0 - x * x).powi(2) + (x / q).powi(2)).sqrt();
                let mut db = to_db(sum.norm() * driver);
                db += bells(speaker.voice, f / voice_shift);
                db += bells(speaker.ripple, f / ripple_shift);
                db += place * bells(speaker.moving, f / ripple_shift);
                if beside {
                    db += bells(&NEIGHBOUR, f / voice_shift);
                }
                db += roll_off(f, speaker.top_hz * voice_shift, speaker.slope);
                db += spring * bells(&BOX_MODE, f / box_mode);

                db += bells(mic.voice, f) + roll_off(f, mic.top_hz, mic.slope);
                db += roll_off(mic.low_hz, f, 1.0);
                let off = (tilt / (PI / 4.0)).powi(2) * mic.off_axis_db;
                db - off * (f / 10_000.0).min(2.0)
            })
            .collect()
    }

    /// The cones as the microphone sees them: the one it points at in detail, the others of the
    /// box coarsely.
    fn patches(&self, count: usize, inches: f64) -> Vec<Patch> {
        // The part of the diameter that moves.
        let radius = 0.5 * inches * 0.0254 * 0.85;
        let spacing = inches * 0.0254 * 1.02;
        let hollow = 0.5 * radius;
        let away = f64::from(self.get(SimControl::Position)) / 100.0 * radius;
        let height = f64::from(self.get(SimControl::Distance)) / 100.0;
        let tilt = f64::from(self.get(SimControl::Angle)).to_radians();
        let mut patches = Vec::new();
        // The microphone moves away from the other speakers and tilts back towards the centre.
        let places = [
            (0.0, 0.0),
            (spacing, 0.0),
            (0.0, spacing),
            (spacing, spacing),
        ];
        for (n, (cx, cy)) in places.into_iter().take(count).enumerate() {
            let (rings, spokes) = if n == 0 { (10, 20) } else { (3, 8) };
            for ring in 0..rings {
                let share = (ring as f64 + 0.5) / rings as f64;
                for spoke in 0..spokes {
                    let turn = 2.0 * PI * (spoke as f64 + 0.5) / spokes as f64;
                    let r = share * radius;
                    let (x, y) = (cx + r * turn.cos() + away, cy + r * turn.sin());
                    let z = height + GRILLE + hollow * (1.0 - share);
                    let distance = (x * x + y * y + z * z).sqrt();
                    patches.push(Patch {
                        distance,
                        cos: (z * tilt.cos() + x * tilt.sin()) / distance,
                        share,
                        radius: r,
                        // The same total for every cone, however many pieces it is cut into.
                        area: share / (rings * spokes) as f64,
                    });
                }
            }
        }
        patches
    }
}

fn grid_hz(i: usize) -> f64 {
    GRID_LOW_HZ * 2f64.powf(i as f64 / PER_OCTAVE)
}

/// The response at `hz`, between two points of the grid.
fn at(db: &[f64], hz: f64) -> f64 {
    let last = db.len() - 1;
    let x = (hz.max(1e-3) / GRID_LOW_HZ).log2() * PER_OCTAVE;
    if x <= 0.0 {
        // On down to DC along the driver's 12 dB per octave, as far as it matters.
        return db[0] + (12.0 * x / PER_OCTAVE).max(-60.0);
    }
    let i = (x as usize).min(last - 1);
    let t = (x - i as f64).min(1.0);
    db[i] + t * (db[i + 1] - db[i])
}

fn to_db(gain: f64) -> f64 {
    20.0 * gain.max(1e-6).log10()
}

fn bells(bells: &[Bell], f: f64) -> f64 {
    bells
        .iter()
        .map(|&(hz, db, octaves)| db * (-0.5 * ((f / hz).log2() / octaves).powi(2)).exp())
        .sum()
}

/// A Butterworth low-pass's gain at `f`, in dB.
fn roll_off(f: f64, corner: f64, order: f64) -> f64 {
    -10.0 * (1.0 + (f / corner).powf(2.0 * order)).log10()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cab(changes: &[(SimControl, f32)]) -> SimCab {
        let mut c = SimCab::default();
        for &(control, value) in changes {
            c.set(control, value);
        }
        c
    }

    /// Level at `hz` against 300 Hz (500 is on the shoulder of the box's standing wave), measured on the finished IR.
    fn relative_db(c: &SimCab, hz: f64) -> f64 {
        let ir = c.ir(48_000);
        let level = |hz: f64| {
            let sum: Complex<f64> = ir
                .iter()
                .enumerate()
                .map(|(i, &v)| Complex::from_polar(f64::from(v), -2.0 * PI * hz * i as f64 / 48e3))
                .sum();
            to_db(sum.norm())
        };
        level(hz) - level(300.0)
    }

    #[test]
    fn every_cabinet_has_its_own_load() {
        use SimControl::{Back, Box, Speaker, Volume};
        let load =
            |boxes, back, speaker| cab(&[(Box, boxes), (Back, back), (Speaker, speaker)]).load();
        let hz = |s: power::Speaker| 1.0 / (2.0 * PI * (s.lm * s.cm).sqrt());
        // Resonances measured on closed 4x12s: Vintage 30s in a Mesa, its oversize one, and
        // G12T-75s in a Marshall.
        for (boxes, speaker, want) in [(6.0, 1.0, 106.0), (7.0, 1.0, 103.0), (6.0, 2.0, 118.0)] {
            let got = hz(load(boxes, 0.0, speaker));
            assert!((got - want).abs() < 1.5, "{got} Hz, measured {want}");
        }
        // The amps' own cabinets are this model's.
        for (got, want) in [
            (load(6.0, 0.0, 0.0), power::Speaker::GREEN_4X12),
            (load(6.0, 0.0, 1.0), power::Speaker::V30_4X12),
            (load(4.0, 2.0, 4.0), power::Speaker::C12N_2X12),
        ] {
            for f in [80.0, 100.0, 125.0, 400.0, 5_000.0] {
                let (got, want) = (got.impedance(f), want.impedance(f));
                assert!((got / want - 1.0).abs() < 0.05, "{f} Hz: {got} {want}");
            }
        }
        // A smaller box is stiffer; an open one is not a spring at all.
        let volume = |v, back| hz(cab(&[(Volume, v), (Back, back)]).load());
        assert!(volume(0.0, 0.0) > volume(10.0, 0.0) + 10.0);
        assert_eq!(volume(0.0, 2.0), volume(10.0, 2.0));
        for boxes in 0..BOXES.len() {
            for speaker in 0..SPEAKERS.len() {
                for back in 0..BACKS.len() {
                    let s = load(boxes as f32, back as f32, speaker as f32);
                    let (f, peak) = (hz(s), s.re + s.rm);
                    assert!((40.0..260.0).contains(&f), "{f} Hz");
                    assert!((9.0..110.0).contains(&peak), "{peak} ohms");
                }
            }
        }
    }

    #[test]
    fn the_ir_has_the_designed_response() {
        let c = SimCab::default();
        let db = c.levels_db(false);
        for hz in [80.0, 120.0, 1000.0, 2500.0, 6000.0] {
            let want = at(&db, hz) - at(&db, 300.0);
            let got = relative_db(&c, hz);
            assert!((got - want).abs() < 0.5, "{hz} Hz: {got} for {want}");
        }
    }

    #[test]
    fn every_choice_and_end_is_finite_and_starts_at_once() {
        for control in SimControl::ALL {
            let (lo, hi) = control.range();
            let steps = control.names().map_or(2, <[_]>::len);
            for i in 0..steps {
                let v = lo + (hi - lo) * i as f32 / (steps - 1) as f32;
                for rate in [44_100, 96_000] {
                    let ir = cab(&[(control, v)]).ir(rate);
                    assert!(ir.iter().all(|x| x.is_finite()), "{control:?} {v}");
                    // The level of a measured IR in the IR block, whatever the setting and the rate.
                    let gain = crate::cab::guitar_gain(&ir, rate);
                    assert!((gain - 1.0).abs() < 1e-3, "{control:?} {v}: {gain}");
                    let peak = ir.iter().map(|x| x.abs()).fold(0.0, f32::max);
                    let at = ir.iter().position(|x| x.abs() == peak).unwrap();
                    assert!(at < rate as usize / 1000, "{control:?} {v}: {at}");
                    let tail = ir[ir.len() / 2..].iter().fold(0f32, |a, x| a.max(x.abs()));
                    assert!(tail < 1e-3 * peak, "{control:?} {v}: still ringing");
                }
            }
        }
        let bad = cab(&[(SimControl::Mic, f32::NAN), (SimControl::Box, 99.0)]);
        assert!(bad.ir(48_000).iter().all(|x| x.is_finite()));
    }

    #[test]
    fn the_oversize_box_has_more_lows_and_the_same_standing_wave() {
        let (usual, tall) = (SimCab::default(), cab(&[(SimControl::Box, 7.0)]));
        let more = |hz| relative_db(&tall, hz) - relative_db(&usual, hz);
        assert!((0.3..1.0).contains(&more(70.0)), "{}", more(70.0));
        for hz in [500.0, 595.0, 700.0, 2000.0] {
            assert!(more(hz).abs() < 0.2, "{hz} Hz: {}", more(hz));
        }
    }

    #[test]
    fn two_microphones_add_up_in_phase() {
        use SimControl::*;
        let rate = 48_000;
        for (mic, mic2) in (0..5).flat_map(|a| (1..5).map(move |b| (a as f32, b as f32))) {
            // As far apart as they go: with their real delays they would comb.
            let near = [(Mic, mic), (Distance, 1.0), (Mic2, mic2), (Distance2, 30.0)];
            let with = |blend: f32| {
                let mut c = cab(&near);
                c.set(Blend, blend);
                c
            };
            let (a, b) = (with(0.0).ir(rate), with(10.0).ir(rate));
            let same = |x: &[f32], y: &[f32]| x.iter().zip(y).all(|(x, y)| (x - y).abs() < 1e-5);
            assert!(same(&a, &cab(&[(Mic, mic), (Distance, 1.0)]).ir(rate)));
            assert!(same(
                &b,
                &with(0.0).second().unwrap().one_mic_ir(rate, true)
            ));
            let sum: Vec<f32> = a.iter().zip(&b).map(|(a, b)| 0.5 * (a + b)).collect();
            let gain = crate::cab::guitar_gain(&sum, rate);
            assert!(gain > 0.9, "{mic} and {mic2}: {gain}");
        }
    }

    #[test]
    fn panned_microphones_go_to_their_sides_of_a_stereo_block() {
        use SimControl::*;
        let rate = 48_000;
        let near = |a: &[f32], b: &[f32]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-3);
        // What a click gives on the left, on the right and in mono.
        let play = |c: &SimCab| {
            let mut cabinet = c.cabinet(rate);
            [
                Cabinet::process_left,
                Cabinet::process_right,
                Cabinet::process,
            ]
            .map(|run| {
                cabinet.reset();
                let mut x = vec![0.0; 2_000];
                x[0] = 1.0;
                run(&mut cabinet, &mut x);
                x
            })
        };
        let two = [(DriveOn, 0.0), (Mic2, 3.0), (Distance2, 10.0)];
        let with = |more: &[(SimControl, f32)]| cab(&[&two, more].concat());
        let sum = with(&[]).ir(rate);
        for side in play(&with(&[])) {
            assert!(near(&side, &sum), "in the middle, both are the mono sum");
        }
        let alone = [0.0, 10.0].map(|blend| with(&[(Blend, blend)]).ir(rate));
        let level = |x: &[f32]| crate::cab::guitar_gain(x, rate);
        let [l, r, mono] = play(&with(&[(Pan, -1.0), (Pan2, 1.0)]));
        for (side, mic) in [(&l, &alone[0]), (&r, &alone[1])] {
            // The first microphone alone on the left, the second on the right, no louder than before.
            let mic: Vec<f32> = mic.iter().map(|v| v * level(side) as f32).collect();
            assert!(near(side, &mic));
        }
        assert!(near(&mono, &sum), "a mono block does not pan");
        for (pan, pan2) in [(-1.0, 1.0), (-1.0, -1.0), (0.3, 0.0), (0.0, -0.6)] {
            let [l, r, _] = play(&with(&[(Pan, pan), (Pan2, pan2)]));
            let power = (level(&l).powi(2) + level(&r).powi(2)) / 2.0;
            assert!((power - 1.0).abs() < 0.02, "{pan} {pan2}: {power}");
        }
        // One microphone moves alone; the pan of the one that is off does nothing.
        let one = |pan, pan2| play(&cab(&[(DriveOn, 0.0), (Pan, pan), (Pan2, pan2)]));
        assert!(one(1.0, 0.0)[0].iter().all(|v| v.abs() < 1e-6));
        assert_eq!(one(0.0, 1.0)[0], one(0.0, 0.0)[1]);
    }

    #[test]
    fn the_controls_do_what_they_do_in_a_room() {
        use SimControl::*;
        let base = SimCab::default();
        let less = |a: &SimCab, b: &SimCab, hz: f64, by: f64| {
            let (a, b) = (relative_db(a, hz), relative_db(b, hz));
            assert!(a + by < b, "{a} against {b} at {hz} Hz");
        };
        // Proximity, the cone's dark edge, off axis, an open back's lost lows, a dark ribbon.
        less(&cab(&[(Distance, 25.0)]), &base, 100.0, 2.0);
        less(
            &cab(&[(Position, 90.0)]),
            &cab(&[(Position, 0.0)]),
            5000.0,
            3.0,
        );
        less(&cab(&[(Angle, 45.0)]), &base, 6000.0, 1.0);
        less(&cab(&[(Back, 2.0)]), &base, 120.0, 2.0);
        less(&cab(&[(Mic, 2.0)]), &base, 6000.0, 4.0);
        // The wood and the floor ring on after the cone has stopped; switched off they do nothing.
        let late = |c: &SimCab| {
            let ir = c.ir(48_000);
            let energy = |x: &[f32]| x.iter().map(|v| f64::from(v * v)).sum::<f64>();
            10.0 * (energy(&ir[720..]) / energy(&ir)).log10()
        };
        let wood = cab(&[(BodyOn, 1.0), (Wood, 10.0), (Floor, 0.0)]);
        assert!(late(&wood) > late(&base) + 3.0);
        // The floor is heard only after its detour, 2 ms here.
        let far = |on| {
            let c = cab(&[(Distance, 30.0), (BodyOn, on), (Wood, 0.0), (Floor, 10.0)]);
            c.ir(48_000)
        };
        let (floor, none) = (far(1.0), far(0.0));
        let change = |r: std::ops::Range<usize>| {
            let gain = floor[0] / none[0];
            r.map(|i| (floor[i] / gain - none[i]).abs())
                .fold(0.0, f32::max)
        };
        assert!(change(0..80) < 1e-5);
        assert!(change(80..160) > 0.02 * none[0].abs());
        assert_eq!(
            cab(&[(Wood, 10.0), (Floor, 10.0)]).ir(48_000),
            base.ir(48_000)
        );
        // A smaller box resonates higher and gives up the lowest octave.
        less(&cab(&[(Volume, 0.0)]), &cab(&[(Volume, 10.0)]), 70.0, 2.0);
    }
}
