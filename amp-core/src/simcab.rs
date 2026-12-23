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
//! Linear only: a speaker's own distortion is not in here. [`SimCab::ir`] allocates and takes
//! milliseconds: never call it on the audio thread.

use std::f64::consts::PI;

use realfft::RealFftPlanner;
use realfft::num_complex::Complex;

/// Speed of sound, m/s.
const C: f64 = 343.0;
/// How fast a bend travels from the voice coil out along the paper, m/s (estimate).
const CONE_WAVE: f64 = 700.0;
/// Points per octave of the grid the response is computed on, from [`GRID_LOW_HZ`].
const PER_OCTAVE: f64 = 24.0;
const GRID_LOW_HZ: f64 = 20.0;
const GRID_POINTS: usize = 245;

/// One knob or menu of the simulated cabinet.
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
}

impl SimControl {
    pub const ALL: [Self; 8] = [
        Self::Box,
        Self::Volume,
        Self::Back,
        Self::Speaker,
        Self::Mic,
        Self::Distance,
        Self::Position,
        Self::Angle,
    ];

    /// The choices of a menu; `None` for a knob.
    pub fn names(self) -> Option<&'static [&'static str]> {
        match self {
            Self::Box => Some(&BOX_NAMES),
            Self::Back => Some(&BACK_NAMES),
            Self::Speaker => Some(&SPEAKER_NAMES),
            Self::Mic => Some(&MIC_NAMES),
            Self::Volume | Self::Distance | Self::Position | Self::Angle => None,
        }
    }

    pub fn range(self) -> (f32, f32) {
        match self {
            Self::Volume => (0.0, 10.0),
            Self::Distance => (0.5, 30.0),
            Self::Position => (0.0, 100.0),
            Self::Angle => (0.0, 45.0),
            _ => (0.0, self.names().map_or(0, |n| n.len() - 1) as f32),
        }
    }

    /// A closed 4x12 with a dynamic microphone near the dust cap's edge.
    pub fn default_value(self) -> f32 {
        match self {
            Self::Box => 6.0,
            Self::Volume => 5.0,
            Self::Back => 0.0,
            Self::Speaker => 1.0,
            Self::Mic | Self::Angle => 0.0,
            Self::Distance => 3.0,
            Self::Position => 30.0,
        }
    }
}

const BOX_NAMES: [&str; 7] = ["1x8", "1x10", "1x12", "2x10", "2x12", "4x10", "4x12"];
/// Speakers, diameter in inches, usual volume in litres (estimates from common boxes).
const BOXES: [(usize, f64, f64); 7] = [
    (1, 8.0, 18.0),
    (1, 10.0, 28.0),
    (1, 12.0, 45.0),
    (2, 10.0, 60.0),
    (2, 12.0, 90.0),
    (4, 10.0, 120.0),
    (4, 12.0, 150.0),
];

/// Columns, rows and diameter in inches of a [`SimControl::Box`] choice, to draw it.
pub fn layout(choice: usize) -> (usize, usize, f32) {
    let (count, inches, _) = BOXES[choice.min(BOXES.len() - 1)];
    let rows = if count > 2 { 2 } else { 1 };
    (count / rows, rows, inches as f32)
}

const BACK_NAMES: [&str; 3] = ["Closed", "Semi-open", "Open"];
/// How much of the air spring is left, and how much of the rear wave comes round.
const BACKS: [(f64, f64); 3] = [(1.0, 0.0), (0.35, 0.5), (0.0, 1.0)];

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
    /// Scales the frequencies of [`BREAKUP`], so that no two speakers ring at the same notes.
    breakup: f64,
}

const SPEAKER_NAMES: [&str; 6] = [
    "Green 25",
    "Vintage 30",
    "British 75",
    "Alnico 15",
    "American 50",
    "Neo 50",
];

/// Reference speakers: Celestion G12M, Vintage 30, G12T-75 and Blue, Jensen C12N, and a generic
/// modern neodymium one. Resonance and top end of the first three are the maker's figures;
/// everything else is an estimate.
const SPEAKERS: [Speaker; 6] = [
    Speaker {
        fs: 75.0,
        qts: 0.6,
        vas: 70.0,
        voice: &[
            (400.0, 1.0, 1.0),
            (1300.0, 1.5, 0.6),
            (2400.0, 4.5, 0.55),
            (4200.0, 3.0, 0.3),
        ],
        top_hz: 5000.0,
        slope: 3.0,
        breakup: 1.0,
    },
    Speaker {
        fs: 75.0,
        qts: 0.5,
        vas: 70.0,
        voice: &[(600.0, -1.0, 0.6), (2400.0, 7.5, 0.5), (4300.0, 5.0, 0.3)],
        top_hz: 5000.0,
        slope: 3.0,
        breakup: 1.06,
    },
    Speaker {
        fs: 85.0,
        qts: 0.5,
        vas: 60.0,
        voice: &[(700.0, -2.5, 0.7), (3300.0, 4.5, 0.6), (4600.0, 3.0, 0.25)],
        top_hz: 5000.0,
        slope: 3.0,
        breakup: 0.95,
    },
    Speaker {
        fs: 75.0,
        qts: 0.6,
        vas: 80.0,
        voice: &[(1000.0, -1.0, 0.5), (2600.0, 6.0, 0.6), (4600.0, 5.0, 0.35)],
        top_hz: 5800.0,
        slope: 2.4,
        breakup: 1.11,
    },
    Speaker {
        fs: 95.0,
        qts: 0.75,
        vas: 60.0,
        voice: &[(500.0, -2.0, 0.8), (3000.0, 5.0, 0.7), (5000.0, 3.0, 0.4)],
        top_hz: 6300.0,
        slope: 2.4,
        breakup: 1.17,
    },
    Speaker {
        fs: 80.0,
        qts: 0.45,
        vas: 65.0,
        voice: &[(2500.0, 4.0, 0.8)],
        top_hz: 5500.0,
        slope: 2.4,
        breakup: 0.9,
    },
];

/// The raggedness of a paper cone in breakup (estimate).
const BREAKUP: [Bell; 6] = [
    (1700.0, -1.25, 0.08),
    (2150.0, 0.75, 0.07),
    (3100.0, 1.0, 0.07),
    (3650.0, -2.0, 0.07),
    (5400.0, -2.5, 0.06),
    (6600.0, 1.5, 0.06),
];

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

/// Reference microphones: Shure SM57, Sennheiser MD421, Royer R-121, a flat large condenser, and
/// an ideal omni point. Estimates from the shape of their published curves.
const MICS: [Mic; 5] = [
    Mic {
        gradient: 0.5,
        low_hz: 140.0,
        voice: &[(5800.0, 5.5, 0.45)],
        top_hz: 13_000.0,
        slope: 2.0,
        off_axis_db: 5.0,
    },
    Mic {
        gradient: 0.5,
        low_hz: 60.0,
        voice: &[(4500.0, 4.0, 0.9)],
        top_hz: 15_000.0,
        slope: 2.0,
        off_axis_db: 4.0,
    },
    Mic {
        gradient: 1.0,
        low_hz: 30.0,
        voice: &[(3500.0, -1.0, 0.8)],
        top_hz: 8000.0,
        slope: 1.0,
        off_axis_db: 1.0,
    },
    Mic {
        gradient: 0.5,
        low_hz: 20.0,
        voice: &[(10_000.0, 3.0, 0.6)],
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

    /// "4x12 Vintage 30, Dynamic 57".
    pub fn describe(&self) -> String {
        let name = |c: SimControl| c.names().map_or("", |n| n[self.choice(c)]);
        format!(
            "{} {}, {}",
            name(SimControl::Box),
            name(SimControl::Speaker),
            name(SimControl::Mic)
        )
    }

    /// The impulse response at `sample_rate`, minimum phase (so with no delay of its own) and
    /// at the level of a measured one after [`crate::prepare_ir`].
    pub fn ir(&self, sample_rate: u32) -> Vec<f32> {
        let level = self.levels_db();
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
        time.iter()
            .take(len)
            .enumerate()
            .map(|(i, t)| {
                let left = (len - i).min(fade) as f64 / fade as f64;
                (t * scale * left) as f32
            })
            .collect()
    }

    /// The response in dB on the grid ([`grid_hz`]), at the common level.
    fn levels_db(&self) -> Vec<f64> {
        let (count, inches, litres) = BOXES[self.choice(SimControl::Box)];
        let (spring, rear) = BACKS[self.choice(SimControl::Back)];
        let speaker = &SPEAKERS[self.choice(SimControl::Speaker)];
        let mic = &MICS[self.choice(SimControl::Mic)];
        let litres = litres * 2f64.powf(f64::from(self.get(SimControl::Volume) - 5.0) / 5.0);
        let tilt = f64::from(self.get(SimControl::Angle)).to_radians();
        let near = self.patches(count, inches);

        // A smaller cone is lighter and stiffer: it resonates and breaks up higher.
        let small = 12.0 / inches;
        let alpha = spring * speaker.vas * small.powi(-4) * count as f64 / litres;
        let resonance = speaker.fs * small.sqrt() * (1.0 + alpha).sqrt();
        let q = speaker.qts * (1.0 + alpha).sqrt();
        let voice_shift = small.powf(0.4);
        let breakup_hz = 2000.0 * small;
        let depth = 0.7 * (litres / 1000.0).cbrt();
        // From the back of the cone, out of the box and round to the microphone.
        let round = 2.0 * depth + 0.5 * inches * 0.0254 * if count > 1 { 2.0 } else { 1.2 };

        let mut db: Vec<f64> = (0..GRID_POINTS)
            .map(|i| {
                let f = grid_hz(i);
                let k = 2.0 * PI * f / C;
                let mut sum = Complex::new(0.0, 0.0);
                let mut moving = 0.0;
                for p in &near {
                    // In breakup the outer paper stops following the voice coil.
                    let w = p.area * (-p.share * p.share * f / breakup_hz).exp();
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
                db += bells(&BREAKUP, f / (voice_shift * speaker.breakup));
                db += roll_off(f, speaker.top_hz * voice_shift, speaker.slope);
                // The first standing waves between the baffle and a closed back.
                let mode = C / (2.0 * depth);
                db += spring * bells(&[(mode, -2.0, 0.12), (2.0 * mode, 1.5, 0.1)], f);

                db += bells(mic.voice, f) + roll_off(f, mic.top_hz, mic.slope);
                db += roll_off(mic.low_hz, f, 1.0);
                let off = (tilt / (PI / 4.0)).powi(2) * mic.off_axis_db;
                db - off * (f / 10_000.0).min(2.0)
            })
            .collect();
        let shift = -loudness_db(&db);
        db.iter_mut().for_each(|v| *v += shift);
        db
    }

    /// The cones as the microphone sees them: the one it points at in detail, the others of the
    /// box coarsely.
    fn patches(&self, count: usize, inches: f64) -> Vec<Patch> {
        // The part of the diameter that moves.
        let radius = 0.5 * inches * 0.0254 * 0.85;
        let spacing = inches * 0.0254 * 1.02;
        let hollow = 0.25 * radius;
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
                    let z = height + hollow * (1.0 - share);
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

/// How loud a guitar amp's roughly pink spectrum comes out, from its band's mean power.
fn loudness_db(db: &[f64]) -> f64 {
    let (mut sum, mut n) = (0.0, 0.0);
    for (i, v) in db.iter().enumerate() {
        if (100.0..5000.0).contains(&grid_hz(i)) {
            sum += 10f64.powf(v / 10.0);
            n += 1.0;
        }
    }
    10.0 * (sum / n).log10()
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

    /// Level at `hz` against 500 Hz, measured on the finished IR.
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
        level(hz) - level(500.0)
    }

    #[test]
    fn the_ir_has_the_designed_response() {
        let c = SimCab::default();
        let db = c.levels_db();
        for hz in [80.0, 120.0, 1000.0, 2500.0, 6000.0] {
            let want = at(&db, hz) - at(&db, 500.0);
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
            4000.0,
            3.0,
        );
        less(&cab(&[(Angle, 45.0)]), &base, 6000.0, 1.0);
        less(&cab(&[(Back, 2.0)]), &base, 120.0, 2.0);
        less(&cab(&[(Mic, 2.0)]), &base, 6000.0, 4.0);
        // A smaller box resonates higher and gives up the lowest octave.
        less(&cab(&[(Volume, 0.0)]), &cab(&[(Volume, 10.0)]), 70.0, 2.0);
    }
}
