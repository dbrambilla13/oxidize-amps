//! Overdrive pedals in front of the amp: one circuit shape that covers four classic pedals
//! (public schematics, typical values). The TS808 drawing below is the core; the others change
//! its values and add what they have around it (see [`OverdriveKind`]). The Gold Horse has a
//! circuit of its own ([`gold`]).
//!
//! ```text
//!            ┌──── Rdrive (51k + 1M log) ∥ 51 pF ∥ 1N914 × 2 ──────┐
//!            │                                                    │
//!  in ── HP ─┴─ (+) op-amp ───────────────────────────────────────┴── out ── tone ── level
//!                (−) ── 4.7k ── 56 nF ── bias
//! ```
//!
//! The op-amp holds its inverting input at the input voltage, so the current through the
//! 4.7k + 56 nF leg is set by the input alone. That current flows through the feedback
//! network, and the voltage across it is added to the input. The 56 nF makes the drive fall
//! below about 600 Hz, which is the pedal's mid hump and why it tightens the bass of the amp
//! behind it. The diodes limit the added voltage to about ±0.6 V. The input passes clean on top,
//! so the pedal adds clipped mids to a clean copy of the guitar. That is the soft character.
//!
//! The tone stage is approximated by what NAM captures of the real pedal show: a low-pass whose
//! corner the Tone knob moves, from dark to open, then a fixed top pole. The Level pot is close
//! to linear. The op-amp swings at most ±4.5 V on its 9 V supply.

mod gold;

use std::f64::consts::TAU;

use crate::compressor::CompressorValues;
use gold::Gold;

/// Thermal voltage at room temperature.
const VT: f64 = 0.02585;
const MAX_ITER: usize = 16;
const TOL: f64 = 1e-9;

/// What the Tone knob does.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ToneShape {
    /// A low-pass whose corner moves from `low` (Tone 0) to `high` (10) along a power curve
    /// (`taper` above 1 puts most of the change near the top).
    LowPass { low: f64, high: f64, taper: f64 },
    /// An active treble shelf above `hz`: the highs are multiplied by
    /// `(r_a + pot·t) / (r_b + pot·(1 − t))` at knob `t`, as when the pot's wiper moves between
    /// the op-amp's input and feedback resistors.
    Shelf {
        hz: f64,
        r_a: f64,
        pot: f64,
        r_b: f64,
    },
    /// A single-band peak EQ (a peaking biquad) whose centre Tone sweeps from `low` to `high`,
    /// as a linear pot in an RC filter does; Drive sets its height, 0 to `max_db`.
    Peak {
        low: f64,
        high: f64,
        q: f64,
        max_db: f64,
    },
    /// The Super Drive's stage around the second op-amp (see [`ActiveTone`]).
    Active,
    /// An active Baxandall stage with Bass and Treble, flat with both at noon (see [`Baxandall`]).
    Baxandall,
}

/// Component values.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OverdriveValues {
    /// Gain of a clean stage before the op-amp (1 for none).
    pub pre_gain: f64,
    /// Resistor and capacitor from the inverting input to the bias.
    pub r_ground: f64,
    pub c_ground: f64,
    /// Fixed resistor in series with the drive pot, the pot, and the capacitor across them.
    pub r_drive: f64,
    pub pot_drive: f64,
    pub c_feedback: f64,
    /// Drive pot taper: audio (log) or linear.
    pub drive_audio: bool,
    /// Feedback diodes: saturation current (0 for none), emission coefficient, and how many
    /// in series in each direction (2 and 1 clip asymmetrically: even harmonics).
    pub diode_is: f64,
    pub diode_n: f64,
    pub diodes_up: f64,
    pub diodes_down: f64,
    /// Half the op-amp's swing.
    pub rail: f64,
    pub tone: ToneShape,
    /// Fixed low-passes after the tone control (the second infinite for none).
    pub top_hz: f64,
    pub top2_hz: f64,
    /// Coupling high-passes at the input and after the tone control (0 for none).
    pub input_hp: f64,
    pub output_hp: f64,
    /// Output level at full Level, as a gain.
    pub level_max: f64,
    /// The Gold Horse's own circuit ([`gold`]) runs instead, with its own values.
    pub gold: bool,
}

impl OverdriveValues {
    /// The schematic's topology. The ground capacitor, the drive pot and the tone and level
    /// values are fitted to nine NAM captures of a real TS9 across its knobs (the schematic has
    /// 47 nF and 500k).
    pub const TS808: Self = Self {
        pre_gain: 1.0,
        r_ground: 4.7e3,
        c_ground: 56e-9,
        r_drive: 51e3,
        pot_drive: 1e6,
        c_feedback: 51e-12,
        drive_audio: true,
        diode_is: 2.52e-9,
        diode_n: 1.752,
        diodes_up: 1.0,
        diodes_down: 1.0,
        rail: 4.5,
        tone: ToneShape::LowPass {
            low: 850.0,
            high: 2_500.0,
            taper: 2.0,
        },
        top_hz: 18_500.0,
        top2_hz: f64::INFINITY,
        input_hp: 20.0,
        output_hp: 0.0,
        level_max: 1.15,
        gold: false,
    };

    /// Reference: Boss SD-1. The TS808's clipping stage with 33k fixed, 47 nF to ground (720 Hz)
    /// and three diodes, two one way and one the other: the asymmetry adds even harmonics. Then
    /// its own active tone stage. The rest is fitted to 21 NAM captures of one unit (Drive at
    /// seven positions, Tone at three), from −60 to −3 dBFS. They show far less gain at full Drive
    /// than the schematic's 1M pot gives (12 dB) and less deep bass. The level is set for the
    /// same loudness as the green pedal at noon.
    pub const SD1: Self = Self {
        c_ground: 47e-9,
        r_drive: 33e3,
        pot_drive: 204e3,
        c_feedback: 87e-12,
        drive_audio: false,
        diode_is: 8.7e-9,
        diode_n: 1.725,
        diodes_up: 2.0,
        diodes_down: 0.78,
        tone: ToneShape::Active,
        top_hz: 20_000.0,
        input_hp: 83.0,
        output_hp: 51.0,
        level_max: 1.197,
        ..Self::TS808
    };

    /// Reference: Klon Centaur, a circuit of its own in [`gold`].
    pub const KLON: Self = Self {
        gold: true,
        ..Self::TS808
    };

    /// Reference: Xotic BB Preamp. A transistor stage (about ×3) before an op-amp clipping
    /// stage like the TS808's, but with 90 nF to ground (fuller bass) and symmetric, then an
    /// active Bass and Treble of ±15 dB. Gain, diodes and the two low-passes are fitted to a NAM
    /// capture with every knob at noon and to a second one of the same unit; they clip at one
    /// diode each way. The range of Drive away from noon is ours.
    pub const BB: Self = Self {
        pre_gain: 2.65,
        c_ground: 89e-9,
        r_drive: 33e3,
        pot_drive: 2.2e6,
        c_feedback: 64e-12,
        diode_is: 1.6e-9,
        diode_n: 2.1,
        tone: ToneShape::Baxandall,
        top_hz: 4_800.0,
        top2_hz: 3_200.0,
        input_hp: 57.0,
        output_hp: 8.0,
        level_max: 0.528,
        ..Self::TS808
    };

    /// Reference: Xotic RC Booster. A non-inverting stage, gain 1 + Rf / 22k with a 250k pot:
    /// unity to ×12 (+22 dB), flat down to the deep bass (1 µF to ground). Three silicon diodes
    /// in series each way in the feedback round off what the boost adds above about 1.5 V, so
    /// it gives before it hits the rails. Then the BB's active Bass and Treble, ±15 dB. Level at
    /// noon is unity, so Drive 0 leaves the guitar as it was. Values from builders' traces; the
    /// pot's taper is ours.
    pub const CLEAN: Self = Self {
        r_ground: 22e3,
        c_ground: 1e-6,
        r_drive: 1.0,
        pot_drive: 250e3,
        c_feedback: 0.0,
        diodes_up: 3.0,
        diodes_down: 3.0,
        tone: ToneShape::Baxandall,
        top_hz: 20_000.0,
        input_hp: 5.0,
        level_max: 2.0,
        ..Self::TS808
    };

    /// Reference: Xotic EP Booster, a one-FET preamp after the Echoplex EP-3's: +3 dB at Drive 0
    /// to +20 dB. Fitted to NAM captures of three units: a gentle roll-off from 5.2 kHz, the
    /// treble cut with its Bright switch off (−8 dB from 2 kHz; Tone 0 here, noon is the flat
    /// one), and a stage that bends one way first and then hits the other end, so even
    /// harmonics come before odd ones. The captures don't state volts: clipping near 3 V is
    /// what a FET has on a 9 V supply.
    pub const TAPE: Self = Self {
        r_ground: 1e3,
        c_ground: 10e-6,
        r_drive: 400.0,
        pot_drive: 8.6e3,
        drive_audio: false,
        diode_is: 4.7e-9,
        diodes_up: 1e3,
        diodes_down: 2.5,
        rail: 3.2,
        tone: ToneShape::Shelf {
            hz: 2_000.0,
            r_a: 6.6e3,
            pot: 10e3,
            r_b: 6.6e3,
        },
        top_hz: 5_200.0,
        ..Self::CLEAN
    };

    /// Reference: Boss SP-1 Spectrum, a single-band mid boost, as a function: a unity stage and
    /// a peaking EQ. Tone sweeps the centre with the original's 100k linear pot and 3.3 nF,
    /// 440 Hz to 4.8 kHz and 800 Hz at noon; Drive raises it from 0 to +15 dB (Q 1.2, ours).
    /// Level at noon is unity, so Drive 0 leaves the guitar as it was.
    pub const MID: Self = Self {
        r_ground: 1e3,
        c_ground: 10e-6,
        r_drive: 1.0,
        pot_drive: 0.0,
        diode_is: 0.0,
        tone: ToneShape::Peak {
            low: 440.0,
            high: 4_800.0,
            q: 1.2,
            max_db: 15.0,
        },
        top_hz: 20_000.0,
        input_hp: 5.0,
        level_max: 2.0,
        ..Self::TS808
    };

    /// Reference: a germanium treble booster (the Rangemaster): one transistor with a 5 nF
    /// input capacitor into about 12k (2.6 kHz), gain ×70 above it. The collector has 2 V of
    /// room one way and 6 V the other, so it bends early and asymmetrically: even harmonics.
    /// The diodes stand in for the transistor: their values are fitted to a SPICE run of the
    /// circuit (`spice/treble_booster.cir`), 1 kHz at 10 to 100 mV. The original always runs at
    /// full gain, Drive 10 here, and its one knob, Boost, is a volume: Level. The low-pass is the
    /// top end the pickup loses into that low input.
    pub const TREBLE: Self = Self {
        r_ground: 1e3,
        c_ground: 10e-6,
        r_drive: 5e3,
        pot_drive: 65e3,
        c_feedback: 0.0,
        diode_is: 1e-7,
        diode_n: 1.3,
        diodes_up: 18.0,
        diodes_down: 6.0,
        rail: 5.0,
        tone: ToneShape::LowPass {
            low: 1_500.0,
            high: 12_000.0,
            taper: 1.0,
        },
        top_hz: 14_000.0,
        input_hp: 2_600.0,
        level_max: 1.0,
        ..Self::TS808
    };
}

/// Which pedal the overdrive block is. Names recall the originals without their trademarks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OverdriveKind {
    /// Reference: TS808.
    #[default]
    Green,
    /// Reference: Boss SD-1.
    Yellow,
    /// Reference: Klon Centaur.
    Gold,
    /// Reference: Xotic BB Preamp.
    Blue,
    /// Reference: Xotic RC Booster, a clean boost.
    Clean,
    /// Reference: a germanium treble booster.
    Treble,
    /// Reference: Boss SP-1 Spectrum, a mid boost.
    Mid,
    /// Reference: Xotic EP Booster, a FET preamp boost.
    Tape,
    /// Reference: MXR Dyna Comp, an OTA compressor. The three compressors are not overdrives:
    /// [`crate::Pedal`] runs [`crate::Compressor`] for them (Drive is Sensitivity or Sustain,
    /// Level is Output or Level, Bass is Attack).
    Dyna,
    /// Reference: Ross Compressor.
    Ross,
    /// Reference: Boss CS-2 Compression Sustainer.
    Sustain,
}

impl OverdriveKind {
    pub const ALL: [OverdriveKind; 11] = [
        OverdriveKind::Green,
        OverdriveKind::Yellow,
        OverdriveKind::Gold,
        OverdriveKind::Blue,
        OverdriveKind::Clean,
        OverdriveKind::Treble,
        OverdriveKind::Mid,
        OverdriveKind::Tape,
        OverdriveKind::Dyna,
        OverdriveKind::Ross,
        OverdriveKind::Sustain,
    ];

    /// The compressors come last in [`Self::ALL`], after the boosters: the block menu lists each
    /// group apart.
    pub fn is_compressor(self) -> bool {
        self.compressor().is_some()
    }

    /// The values [`crate::Pedal`] runs a compressor with.
    pub fn compressor(self) -> Option<CompressorValues> {
        match self {
            OverdriveKind::Dyna => Some(CompressorValues::DYNA),
            OverdriveKind::Ross => Some(CompressorValues::ROSS),
            OverdriveKind::Sustain => Some(CompressorValues::CS2),
            _ => None,
        }
    }

    pub fn is_booster(self) -> bool {
        matches!(
            self,
            OverdriveKind::Clean | OverdriveKind::Treble | OverdriveKind::Mid | OverdriveKind::Tape
        )
    }

    pub fn display_name(self) -> &'static str {
        match self {
            OverdriveKind::Green => "Scream 808",
            OverdriveKind::Yellow => "Super Drive",
            OverdriveKind::Gold => "Gold Horse",
            OverdriveKind::Blue => "Red Pre",
            OverdriveKind::Clean => "Clean Lift",
            OverdriveKind::Treble => "Range Booster",
            OverdriveKind::Mid => "Mid Booster",
            OverdriveKind::Tape => "Tape Pre",
            OverdriveKind::Dyna => "Comp 72",
            OverdriveKind::Ross => "Grey Comp",
            OverdriveKind::Sustain => "Sustainer 81",
        }
    }

    pub fn values(self) -> OverdriveValues {
        match self {
            OverdriveKind::Green => OverdriveValues::TS808,
            OverdriveKind::Yellow => OverdriveValues::SD1,
            OverdriveKind::Gold => OverdriveValues::KLON,
            OverdriveKind::Blue => OverdriveValues::BB,
            OverdriveKind::Clean => OverdriveValues::CLEAN,
            OverdriveKind::Treble => OverdriveValues::TREBLE,
            OverdriveKind::Mid => OverdriveValues::MID,
            OverdriveKind::Tape => OverdriveValues::TAPE,
            // Never run: the pedal swaps in the compressor.
            OverdriveKind::Dyna | OverdriveKind::Ross | OverdriveKind::Sustain => {
                OverdriveValues::TS808
            }
        }
    }
}

/// The pedal's knobs, `0.0..=1.0`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OverdriveControls {
    pub on: bool,
    pub kind: OverdriveKind,
    pub drive: f32,
    /// The treble, where the pedal has a Bass too.
    pub tone: f32,
    pub bass: f32,
    pub level: f32,
}

impl OverdriveControls {
    /// The knobs as the original has them: one it lacks stays where the circuit has it fixed,
    /// whatever its value, and one that is a switch there takes its two positions.
    pub fn as_built(self) -> Self {
        match self.kind {
            OverdriveKind::Treble => Self {
                drive: 1.0,
                tone: 0.5,
                ..self
            },
            OverdriveKind::Mid => Self { level: 0.5, ..self },
            // Tone is the Bright switch, Level the +3 dB one (3.3 to 4.3 dB in a capture pair).
            OverdriveKind::Tape => Self {
                tone: if self.tone < 0.5 { 0.0 } else { 0.5 },
                level: if self.level < 0.5 { 0.354 } else { 0.5 },
                ..self
            },
            _ => self,
        }
    }
}

impl Default for OverdriveControls {
    fn default() -> Self {
        Self {
            on: false,
            kind: OverdriveKind::default(),
            drive: 0.5,
            tone: 0.5,
            bass: 0.5,
            level: 0.5,
        }
    }
}

/// Current through `up` diodes in series one way and `down` the other, at voltage `v`, and its
/// derivative.
#[inline]
fn diodes(v: f64, is: f64, nvt: f64, up: f64, down: f64) -> (f64, f64) {
    let eu = (v / (up * nvt)).clamp(-60.0, 60.0).exp();
    let ed = (-v / (down * nvt)).clamp(-60.0, 60.0).exp();
    (is * (eu - ed), is * (eu / (up * nvt) + ed / (down * nvt)))
}

/// Voltage on a pair of diodes to ground, fed from `v` through `r`. `last` is the last sample's.
#[inline]
fn shunt(v: f64, r: f64, is: f64, nvt: f64, last: f64) -> f64 {
    let mut vs = last;
    for _ in 0..MAX_ITER {
        let (id, did) = diodes(vs, is, nvt, 1.0, 1.0);
        let step = (((vs - v) / r + id) / (1.0 / r + did)).clamp(-0.2, 0.2);
        vs -= step;
        if step.abs() < TOL {
            break;
        }
    }
    vs
}

/// A peaking EQ, direct form I (RBJ cookbook); the identity at 0 dB.
#[derive(Debug, Clone, Copy, Default)]
struct Peaking {
    b: [f64; 3],
    a: [f64; 2],
    x: [f64; 2],
    y: [f64; 2],
}

impl Peaking {
    fn set(&mut self, hz: f64, q: f64, db: f64, sample_rate: f64) {
        let amp = 10f64.powf(db / 40.0);
        let w = TAU * hz / sample_rate;
        let alpha = w.sin() / (2.0 * q);
        let cos = w.cos();
        let a0 = 1.0 + alpha / amp;
        self.b = [
            (1.0 + alpha * amp) / a0,
            -2.0 * cos / a0,
            (1.0 - alpha * amp) / a0,
        ];
        self.a = [-2.0 * cos / a0, (1.0 - alpha / amp) / a0];
    }

    #[inline]
    fn process(&mut self, x: f64) -> f64 {
        let y = self.b[0] * x + self.b[1] * self.x[0] + self.b[2] * self.x[1]
            - self.a[0] * self.y[0]
            - self.a[1] * self.y[1];
        self.x = [x, self.x[0]];
        self.y = [y, self.y[0]];
        y
    }
}

/// A resistor and a capacitor in series, trapezoidal: `i = g (v − e)`.
#[derive(Debug, Clone, Copy, Default)]
struct SeriesRc {
    g: f64,
    k: f64,
    e: f64,
}

impl SeriesRc {
    fn set(&mut self, r: f64, k: f64) {
        self.g = 1.0 / (r + k);
        self.k = k;
    }

    #[inline]
    fn step(&mut self, v: f64) {
        self.e += 2.0 * self.k * self.g * (v - self.e);
    }
}

/// A resistor in series with (pot section ∥ capacitor), trapezoidal: `i = g (v − r h)`.
#[derive(Debug, Clone, Copy, Default)]
struct ShuntedRc {
    g: f64,
    r: f64,
    gc: f64,
    h: f64,
}

impl ShuntedRc {
    fn set(&mut self, series: f64, pot: f64, gc: f64) {
        self.r = pot / (1.0 + gc * pot);
        self.g = 1.0 / (series + self.r);
        self.gc = gc;
    }

    #[inline]
    fn e(&self) -> f64 {
        self.r * self.h
    }

    /// Current with `v` across the whole branch.
    #[inline]
    fn current(&self, v: f64) -> f64 {
        self.g * (v - self.e())
    }

    #[inline]
    fn step(&mut self, v: f64) {
        let across = self.r * (self.g * (v - self.e()) + self.h);
        self.h = 2.0 * self.gc * across - self.h;
    }
}

/// The active tone stage of the BB Preamp and the RC Booster, around an inverting op-amp (here
/// without the inversion). Bass: 10k, a 50k linear pot with 33 nF from the wiper to each end,
/// 10k, and 33k from the wiper to the op-amp. Treble: 4.7k and 4.7 nF at each end of a 50k
/// linear pot whose wiper is on the op-amp. The parts are those of builders' lists; how they
/// connect is the standard circuit, and it gives the ±15 dB of the manuals.
#[derive(Debug, Clone, Copy, Default)]
struct Baxandall {
    bass_in: ShuntedRc,
    bass_out: ShuntedRc,
    treble_in: SeriesRc,
    treble_out: SeriesRc,
}

impl Baxandall {
    const POT: f64 = 50e3;
    const BASS_END: f64 = 10e3;
    const BASS_C: f64 = 33e-9;
    const BASS_WIPER: f64 = 33e3;
    const TREBLE_END: f64 = 4.7e3;
    const TREBLE_C: f64 = 4.7e-9;

    fn set(&mut self, bass: f64, treble: f64, t: f64) {
        let gc = 2.0 * Self::BASS_C / t;
        self.bass_in
            .set(Self::BASS_END, Self::POT * (1.0 - bass), gc);
        self.bass_out.set(Self::BASS_END, Self::POT * bass, gc);
        let k = t / (2.0 * Self::TREBLE_C);
        self.treble_in
            .set(Self::TREBLE_END + Self::POT * (1.0 - treble), k);
        self.treble_out
            .set(Self::TREBLE_END + Self::POT * treble, k);
    }

    #[inline]
    fn process(&mut self, x: f64) -> f64 {
        let (bi, bo) = (self.bass_in, self.bass_out);
        let (ti, to) = (self.treble_in, self.treble_out);
        // The currents into the op-amp's input add up to zero. The bass wiper's share:
        let s = 1.0 / (1.0 + Self::BASS_WIPER * (bi.g + bo.g));
        let from_in = s * (bi.g * (x - bi.e()) - bo.g * bo.e()) + ti.g * (x - ti.e) - to.g * to.e;
        let y = -from_in / (s * bo.g + to.g);
        let wiper = s * Self::BASS_WIPER * (bi.g * (x - bi.e()) + bo.g * (y - bo.e()));
        self.bass_in.step(x - wiper);
        self.bass_out.step(y - wiper);
        self.treble_in.step(x);
        self.treble_out.step(y);
        -y
    }

    fn reset(&mut self) {
        self.bass_in.h = 0.0;
        self.bass_out.h = 0.0;
        self.treble_in.e = 0.0;
        self.treble_out.e = 0.0;
    }
}

/// The Super Drive's tone stage: 10k into 18 nF at the op-amp's `+` input, 10k ∥ 10 nF from its
/// output to `−`, and a 20k pot between the two inputs whose wiper goes to ground through 470 Ω
/// and 27 nF. Towards `+` that takes highs from the input, towards `−` from the feedback: a cut
/// or a boost. The parts are the schematic's; the S curve of the pot is fitted to captures of
/// two pedals (Tone at three and at eight positions).
#[derive(Debug, Clone, Copy, Default)]
struct ActiveTone {
    /// Conductances of the capacitors, and their history currents.
    g_in: f64,
    h_in: f64,
    g_feedback: f64,
    h_feedback: f64,
    wiper: SeriesRc,
    /// The pot's two sides, as conductances, and the voltage at the wiper per volt at the inputs.
    to_plus: f64,
    to_minus: f64,
    share: f64,
}

impl ActiveTone {
    const R_IN: f64 = 10e3;
    const C_IN: f64 = 18e-9;
    const POT: f64 = 20e3;
    const CURVE: f64 = 3.2;
    const R_WIPER: f64 = 470.0;
    const C_WIPER: f64 = 27e-9;
    const R_FEEDBACK: f64 = 10e3;
    const C_FEEDBACK: f64 = 10e-9;

    fn set(&mut self, tone: f64, t: f64) {
        let (up, down) = (tone.powf(Self::CURVE), (1.0 - tone).powf(Self::CURVE));
        let turn = up / (up + down);
        self.g_in = 2.0 * Self::C_IN / t;
        self.g_feedback = 2.0 * Self::C_FEEDBACK / t;
        self.wiper.set(Self::R_WIPER, t / (2.0 * Self::C_WIPER));
        // 1 Ω keeps the end stops finite.
        self.to_plus = 1.0 / (1.0 + Self::POT * turn);
        self.to_minus = 1.0 / (1.0 + Self::POT * (1.0 - turn));
        let pot = self.to_plus + self.to_minus;
        self.share = pot / (pot + self.wiper.g);
    }

    #[inline]
    fn process(&mut self, x: f64) -> f64 {
        // Both inputs sit at `v`; the wiper at `share · v + rest`.
        let rest = (1.0 - self.share) * self.wiper.e;
        let v = (x / Self::R_IN + self.h_in + self.to_plus * rest)
            / (1.0 / Self::R_IN + self.g_in + self.to_plus * (1.0 - self.share));
        let wiper = self.share * v + rest;
        self.h_in = 2.0 * self.g_in * v - self.h_in;
        self.wiper.step(wiper);
        let across = (self.to_minus * (v - wiper) + self.h_feedback)
            / (1.0 / Self::R_FEEDBACK + self.g_feedback);
        self.h_feedback = 2.0 * self.g_feedback * across - self.h_feedback;
        v + across
    }

    fn reset(&mut self) {
        self.h_in = 0.0;
        self.h_feedback = 0.0;
        self.wiper.e = 0.0;
    }
}

/// One-pole low-pass by the matched-pole method; cheap to retune.
#[derive(Debug, Clone, Copy, Default)]
struct OnePole {
    a: f64,
    y: f64,
}

impl OnePole {
    fn set(&mut self, hz: f64, sample_rate: f64) {
        self.a = 1.0 - (-TAU * hz / sample_rate).exp();
    }

    #[inline]
    fn process(&mut self, x: f64) -> f64 {
        self.y += self.a * (x - self.y);
        self.y
    }
}

pub struct Overdrive {
    v: OverdriveValues,
    t: f64,
    // Ground leg: capacitor voltage and the leg's last current.
    vc: f64,
    ig: f64,
    // Feedback network: the voltage across it and the capacitor's history current.
    vf: f64,
    hf: f64,
    r_feedback: f64,
    shelf: f64,
    peak: Peaking,
    baxandall: Baxandall,
    active: ActiveTone,
    input_hp: OnePole,
    tone_lp: OnePole,
    top_lp: OnePole,
    top2_lp: OnePole,
    output_hp: OnePole,
    gold: Gold,
    sample_rate: f64,
    level: f64,
}

impl Overdrive {
    pub fn new(values: OverdriveValues, sample_rate: f64) -> Self {
        let mut s = Self {
            v: values,
            t: 1.0 / sample_rate,
            vc: 0.0,
            ig: 0.0,
            vf: 0.0,
            hf: 0.0,
            r_feedback: values.r_drive,
            shelf: 0.0,
            peak: Peaking::default(),
            baxandall: Baxandall::default(),
            active: ActiveTone::default(),
            input_hp: OnePole::default(),
            tone_lp: OnePole::default(),
            top_lp: OnePole::default(),
            top2_lp: OnePole::default(),
            output_hp: OnePole::default(),
            gold: Gold::default(),
            sample_rate,
            level: 1.0,
        };
        s.set_sample_rate(sample_rate);
        s
    }

    /// Another pedal: clears the state. Real-time safe; follow with [`Overdrive::set_knobs`].
    pub fn set_values(&mut self, values: OverdriveValues) {
        self.v = values;
        self.set_sample_rate(self.sample_rate);
    }

    pub fn set_sample_rate(&mut self, sample_rate: f64) {
        self.t = 1.0 / sample_rate;
        self.sample_rate = sample_rate;
        self.input_hp.set(self.v.input_hp, sample_rate);
        self.top_lp.set(self.v.top_hz, sample_rate);
        self.top2_lp.set(self.v.top2_hz, sample_rate);
        self.output_hp.set(self.v.output_hp, sample_rate);
        self.gold.set_sample_rate(sample_rate);
        self.set_knobs(0.5, 0.5, 0.5, 1.0);
        self.reset();
    }

    pub fn reset(&mut self) {
        self.vc = 0.0;
        self.ig = 0.0;
        self.vf = 0.0;
        self.hf = 0.0;
        self.input_hp.y = 0.0;
        self.tone_lp.y = 0.0;
        self.peak.x = [0.0; 2];
        self.peak.y = [0.0; 2];
        self.baxandall.reset();
        self.active.reset();
        self.top_lp.y = 0.0;
        self.top2_lp.y = 0.0;
        self.output_hp.y = 0.0;
        self.gold.reset();
    }

    /// Set the knobs. Cheap: call it every few samples while they move.
    pub fn set_knobs(&mut self, drive: f64, tone: f64, bass: f64, level: f64) {
        let v = &self.v;
        let drive = drive.clamp(0.0, 1.0);
        // Audio-taper pots: about 10% at noon.
        let audio = |k: f64| (100f64.powf(k) - 1.0) / 99.0;
        let turned = if v.drive_audio { audio(drive) } else { drive };
        self.r_feedback = v.r_drive + v.pot_drive * turned;
        let tone = tone.clamp(0.0, 1.0);
        let level = level.clamp(0.0, 1.0);
        self.gold.set_knobs(drive, tone, level);
        match v.tone {
            ToneShape::LowPass { low, high, taper } => {
                let corner = low * (high / low).powf(tone.powf(taper));
                self.tone_lp.set(corner, self.sample_rate);
            }
            ToneShape::Shelf { hz, r_a, pot, r_b } => {
                self.tone_lp.set(hz, self.sample_rate);
                self.shelf = (r_a + pot * tone) / (r_b + pot * (1.0 - tone));
            }
            ToneShape::Peak {
                low,
                high,
                q,
                max_db,
            } => {
                let centre = 1.0 / ((1.0 - tone) / low + tone / high);
                self.peak.set(centre, q, max_db * drive, self.sample_rate);
            }
            ToneShape::Active => self.active.set(tone, self.t),
            ToneShape::Baxandall => self.baxandall.set(bass.clamp(0.0, 1.0), tone, self.t),
        }
        self.level = v.level_max * level;
    }

    /// Process one sample, in volts.
    #[inline]
    pub fn process(&mut self, vin: f64) -> f64 {
        let v = &self.v;
        if v.gold {
            return self.gold.process(vin);
        }
        // The input's DC-blocking coupling.
        let x = (vin - self.input_hp.process(vin)) * v.pre_gain;

        // Ground leg, trapezoidal: i = (x − vc) / R, vc' = i / C.
        let k = self.t / (2.0 * v.c_ground);
        let ig = (x - self.vc - k * self.ig) / (v.r_ground + k);
        self.vc += k * (ig + self.ig);
        self.ig = ig;

        // Feedback: ig = vf / Rf + (gc vf − hf) + i_diodes(vf), solved for vf.
        let gc = 2.0 * v.c_feedback / self.t;
        let nvt = v.diode_n * VT;
        // The answer without diodes; with them, Newton starts from the last sample's.
        let linear = v.diode_is == 0.0;
        let mut vf = if linear {
            (ig + self.hf) / (1.0 / self.r_feedback + gc)
        } else {
            self.vf
        };
        for _ in 0..if linear { 0 } else { MAX_ITER } {
            let (id, did) = diodes(vf, v.diode_is, nvt, v.diodes_up, v.diodes_down);
            let f = vf / self.r_feedback + gc * vf - self.hf + id - ig;
            let df = 1.0 / self.r_feedback + gc + did;
            let step = (f / df).clamp(-0.2, 0.2);
            vf -= step;
            if step.abs() < TOL {
                break;
            }
        }
        let ic = gc * vf - self.hf;
        self.hf = gc * vf + ic;
        self.vf = vf;

        let clipped = (x + vf).clamp(-v.rail, v.rail);

        let toned = match v.tone {
            ToneShape::LowPass { .. } => self.tone_lp.process(clipped),
            ToneShape::Shelf { .. } => {
                let lp = self.tone_lp.process(clipped);
                lp + self.shelf * (clipped - lp)
            }
            ToneShape::Peak { .. } => self.peak.process(clipped),
            ToneShape::Active => self.active.process(clipped),
            ToneShape::Baxandall => self.baxandall.process(clipped),
        };
        let out = self.top2_lp.process(self.top_lp.process(toned));
        (out - self.output_hp.process(out)) * self.level
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f64 = 192_000.0;

    fn run(drive: f64, tone: f64, hz: f64, amp: f64) -> Vec<f64> {
        run_kind(OverdriveKind::Green, drive, tone, hz, amp)
    }

    fn run_kind(kind: OverdriveKind, drive: f64, tone: f64, hz: f64, amp: f64) -> Vec<f64> {
        let mut od = Overdrive::new(kind.values(), SR);
        od.set_knobs(drive, tone, 0.5, 1.0);
        let n = (SR * 0.3) as usize;
        let out: Vec<f64> = (0..n)
            .map(|i| od.process(amp * (TAU * hz * i as f64 / SR).sin()))
            .collect();
        out[n / 2..].to_vec()
    }

    fn harmonic(x: &[f64], hz: f64, h: f64) -> f64 {
        let w = TAU * hz * h / SR;
        let n = x.len() as f64;
        let (c, s) = x.iter().enumerate().fold((0.0, 0.0), |(c, s), (i, &v)| {
            let hann = 0.5 - 0.5 * (TAU * i as f64 / (n - 1.0)).cos();
            (
                c + v * hann * (w * i as f64).cos(),
                s + v * hann * (w * i as f64).sin(),
            )
        });
        4.0 * c.hypot(s) / n
    }

    #[test]
    fn quiet_input_passes_with_the_drive_gain_in_the_mids() {
        // Small signal: gain |1 + Rf / (4.7k + 56 nF)|, then the tone and top low-passes and
        // the level. About 1 in the deep bass.
        let v = OverdriveValues::TS808;
        let hz = 2_000.0;
        let mids = run(0.0, 1.0, hz, 1e-3);
        let gain = harmonic(&mids, hz, 1.0) / 1e-3 / v.level_max;
        let xc = 1.0 / (TAU * hz * v.c_ground);
        let leg = v.r_ground.hypot(xc);
        // Rf / leg carries the leg's phase: add it to 1 as a vector.
        let (re, im) = (
            1.0 + v.r_drive * v.r_ground / (leg * leg),
            v.r_drive * xc / (leg * leg),
        );
        let pole = |fc: f64| 1.0 / (1.0 + (hz / fc).powi(2)).sqrt();
        let ToneShape::LowPass { high, .. } = v.tone else {
            unreachable!()
        };
        let want = re.hypot(im) * pole(high) * pole(v.top_hz);
        assert!(
            (gain / want - 1.0).abs() < 0.15,
            "gain {gain:.2}, want {want:.2}"
        );
        let bass = run(0.0, 1.0, 60.0, 1e-3);
        let low = harmonic(&bass, 60.0, 1.0) / 1e-3 / v.level_max;
        assert!(low < 0.3 * gain, "bass gain {low:.2} vs mids {gain:.2}");
    }

    #[test]
    fn loud_input_clips_symmetrically() {
        let out = run(0.8, 1.0, 440.0, 0.3);
        let (h1, h2, h3) = (
            harmonic(&out, 440.0, 1.0),
            harmonic(&out, 440.0, 2.0),
            harmonic(&out, 440.0, 3.0),
        );
        assert!(h3 / h1 > 0.05, "third {:.3}", h3 / h1);
        assert!(h2 / h1 < 0.01, "second {:.4}", h2 / h1);
        // The diodes hold the added voltage near ±0.6 V, so the peak stays near input + 0.6.
        let peak =
            out.iter().fold(0.0f64, |m, v| m.max(v.abs())) / OverdriveValues::TS808.level_max;
        assert!(peak < 0.3 + 0.75, "peak {peak:.2} V");
    }

    #[test]
    fn tone_opens_the_highs() {
        let dark = run(0.5, 0.0, 4_000.0, 1e-3);
        let bright = run(0.5, 1.0, 4_000.0, 1e-3);
        let ratio = harmonic(&bright, 4_000.0, 1.0) / harmonic(&dark, 4_000.0, 1.0);
        // The corner moves from 850 Hz to 2.5 kHz: about 8 dB at 4 kHz.
        assert!(ratio > 2.2, "tone range at 4 kHz: {ratio:.2}");
    }

    #[test]
    fn stays_finite_on_hard_input() {
        let out = run(1.0, 0.5, 82.0, 5.0);
        assert!(
            out.iter()
                .all(|v| v.is_finite() && v.abs() <= 4.5 * OverdriveValues::TS808.level_max + 1e-9)
        );
    }

    #[test]
    fn the_yellow_pedal_clips_asymmetrically() {
        let out = run_kind(OverdriveKind::Yellow, 0.8, 1.0, 440.0, 0.3);
        let (h1, h2) = (harmonic(&out, 440.0, 1.0), harmonic(&out, 440.0, 2.0));
        assert!(h2 / h1 > 0.02, "second {:.4}", h2 / h1);
    }

    /// Its captures: Tone turns the balance of 3 kHz against 200 Hz by about 13 dB from 2 to 8.
    #[test]
    fn the_yellow_pedals_tone_goes_from_a_cut_to_a_boost() {
        let tilt = |tone| {
            let at = |hz| {
                harmonic(
                    &run_kind(OverdriveKind::Yellow, 0.0, tone, hz, 1e-3),
                    hz,
                    1.0,
                )
            };
            20.0 * (at(3150.0) / at(200.0)).log10()
        };
        let range = tilt(0.8) - tilt(0.2);
        assert!((8.0..16.0).contains(&range), "range {range:.1} dB");
        assert!(tilt(0.0).is_finite() && tilt(1.0) > tilt(0.5));
    }

    /// The Gain pot shorts the drive's input at 0: a loud note stays clean.
    #[test]
    fn the_gold_pedal_is_clean_at_zero_gain() {
        let out = run_kind(OverdriveKind::Gold, 0.0, 0.5, 440.0, 0.7);
        let third = harmonic(&out, 440.0, 3.0) / harmonic(&out, 440.0, 1.0);
        assert!(third < 1e-3, "third harmonic {third}");
    }

    #[test]
    fn the_gold_pedal_keeps_more_clean_at_low_gain() {
        // Drive 0: the clean sum dominates and a quiet note comes out nearly undistorted.
        let low = run_kind(OverdriveKind::Gold, 0.0, 0.5, 440.0, 0.3);
        let high = run_kind(OverdriveKind::Gold, 1.0, 0.5, 440.0, 0.3);
        let thd = |x: &[f64]| harmonic(x, 440.0, 3.0) / harmonic(x, 440.0, 1.0);
        assert!(
            thd(&low) < 0.5 * thd(&high),
            "{} vs {}",
            thd(&low),
            thd(&high)
        );
        // The fixed clean path keeps the deep bass at any gain.
        let bass = run_kind(OverdriveKind::Gold, 1.0, 0.5, 50.0, 1e-3);
        assert!(harmonic(&bass, 50.0, 1.0) / 1e-3 > 0.5);
    }

    #[test]
    fn shelf_tone_cuts_and_boosts_the_highs() {
        for kind in [OverdriveKind::Gold, OverdriveKind::Blue] {
            let dark = run_kind(kind, 0.0, 0.0, 6_000.0, 1e-3);
            let bright = run_kind(kind, 0.0, 1.0, 6_000.0, 1e-3);
            let ratio = harmonic(&bright, 6_000.0, 1.0) / harmonic(&dark, 6_000.0, 1.0);
            assert!(ratio > 8.0, "{kind:?} treble range at 6 kHz: {ratio:.1}");
        }
    }

    /// The manuals say ±15 dB for both knobs, flat at the centre; the treble ends a little above.
    #[test]
    fn bass_and_treble_reach_15_db_and_are_flat_at_noon() {
        let db = |bass: f64, treble: f64, hz: f64| {
            let mut b = Baxandall::default();
            b.set(bass, treble, 1.0 / SR);
            let n = (SR * 0.3) as usize;
            let out: Vec<f64> = (0..n)
                .map(|i| b.process((TAU * hz * i as f64 / SR).sin()))
                .collect();
            20.0 * harmonic(&out[n / 2..], hz, 1.0).log10()
        };
        for hz in [40.0, 700.0, 12_000.0] {
            assert!(db(0.5, 0.5, hz).abs() < 0.01, "{hz} Hz");
        }
        for (knob, sign) in [(1.0, 1.0), (0.0, -1.0)] {
            let (low, high) = (db(knob, 0.5, 20.0) * sign, db(0.5, knob, 18_000.0) * sign);
            assert!((14.0..16.0).contains(&low), "bass {knob}: {low:.1}");
            assert!((14.0..17.5).contains(&high), "treble {knob}: {high:.1}");
            // Each leaves the other's end alone.
            assert!(db(knob, 0.5, 12_000.0).abs() < 1.0);
            assert!(db(0.5, knob, 40.0).abs() < 1.0);
        }
    }

    #[test]
    fn knobs_the_original_lacks_do_nothing() {
        let c = |kind, drive, tone, level| {
            OverdriveControls {
                kind,
                drive,
                tone,
                level,
                ..OverdriveControls::default()
            }
            .as_built()
        };
        use OverdriveKind::*;
        assert_eq!(c(Treble, 0.1, 0.9, 0.7), c(Treble, 0.8, 0.0, 0.7));
        assert_eq!(c(Mid, 0.4, 0.3, 0.1), c(Mid, 0.4, 0.3, 0.9));
        assert_eq!(c(Tape, 0.4, 0.6, 1.0), c(Tape, 0.4, 0.5, 0.5));
        assert_ne!(c(Tape, 0.4, 0.0, 0.5), c(Tape, 0.4, 0.5, 0.5));
        let ts = c(Green, 0.1, 0.9, 0.7);
        assert_eq!((ts.drive, ts.tone, ts.level), (0.1, 0.9, 0.7));
    }

    fn gain(kind: OverdriveKind, drive: f64, tone: f64, hz: f64) -> f64 {
        harmonic(&run_kind(kind, drive, tone, hz, 1e-3), hz, 1.0) / 1e-3
    }

    #[test]
    fn overdrives_then_boosters_then_compressors() {
        assert!(
            OverdriveKind::ALL
                .is_sorted_by_key(|k| u8::from(k.is_booster()) + 2 * u8::from(k.is_compressor()))
        );
    }

    #[test]
    fn the_clean_boost_goes_from_unity_to_22_db_and_gives_softly() {
        // Level at noon is 1.0: half of `level_max`, which these runs have.
        let at = |drive, hz| gain(OverdriveKind::Clean, drive, 0.5, hz) / 2.0;
        for hz in [50.0, 1_000.0, 8_000.0] {
            let g = at(0.0, hz);
            assert!((0.9..1.01).contains(&g), "{hz} Hz at drive 0: {g:.2}");
        }
        assert!((11.5..12.5).contains(&at(1.0, 1_000.0)));
        let thd = |amp| {
            let out = run_kind(OverdriveKind::Clean, 1.0, 0.5, 440.0, amp);
            harmonic(&out, 440.0, 3.0) / harmonic(&out, 440.0, 1.0)
        };
        // Clean on a soft note, compressing on a hard one, short of a square wave (0.33).
        assert!(thd(0.03) < 0.01, "{}", thd(0.03));
        assert!((0.03..0.28).contains(&thd(0.5)), "{}", thd(0.5));
    }

    /// `spice/treble_booster.cir`: 1 kHz straight into the pedal.
    #[test]
    fn the_treble_booster_follows_its_circuit() {
        for (amp, h1, h2) in [
            (0.01, 0.235, 0.013),
            (0.03, 0.700, 0.038),
            (0.1, 2.17, 0.149),
        ] {
            let out = run_kind(OverdriveKind::Treble, 1.0, 1.0, 1_000.0, amp);
            let a = harmonic(&out, 1_000.0, 1.0) / OverdriveValues::TREBLE.level_max;
            let second = harmonic(&out, 1_000.0, 2.0) / harmonic(&out, 1_000.0, 1.0);
            let db = 20.0 * (a / h1).log10();
            assert!(db.abs() < 2.5, "{amp} V: {a:.3} V, want {h1}");
            assert!((second / h2).log2().abs() < 1.0, "{amp} V: {second:.4}");
        }
        assert!(
            gain(OverdriveKind::Treble, 1.0, 1.0, 3_000.0)
                > 10.0 * gain(OverdriveKind::Treble, 1.0, 1.0, 100.0)
        );
    }

    #[test]
    fn the_mid_booster_peaks_where_tone_says_and_is_unity_at_zero() {
        let at = |drive, tone, hz| gain(OverdriveKind::Mid, drive, tone, hz) / 2.0;
        for hz in [100.0, 1_000.0, 5_000.0] {
            let g = at(0.0, 0.5, hz);
            assert!((0.9..1.1).contains(&g), "{hz} Hz at drive 0: {g:.2}");
        }
        // +15 dB is x5.6 at the centre: 440, 806 and 4800 Hz.
        for (tone, hz) in [(0.0, 440.0), (0.5, 806.0), (1.0, 4_800.0)] {
            let g = at(1.0, tone, hz);
            assert!((5.0..6.0).contains(&g), "{hz} Hz: {g:.2}");
        }
        assert!(at(1.0, 0.5, 80.0) < 1.5 && at(1.0, 0.5, 8_000.0) < 1.5);
    }

    /// Against captures of the EP Booster (its flat and "vintage" settings).
    #[test]
    fn the_tape_preamp_follows_its_captures() {
        let db = |x: f64| 20.0 * x.log10();
        let at = |drive, tone, hz| db(gain(OverdriveKind::Tape, drive, tone, hz) / 2.0);
        assert!((at(0.0, 0.5, 200.0) - 3.0).abs() < 0.3);
        assert!((at(1.0, 0.5, 200.0) - 20.0).abs() < 0.3);
        for (hz, flat, vintage) in [
            (1_600.0, -0.4, -2.0),
            (3_200.0, -1.4, -5.3),
            (6_400.0, -4.0, -10.3),
        ] {
            for (tone, want) in [(0.5, flat), (0.0, vintage)] {
                let g = at(0.5, tone, hz) - at(0.5, tone, 200.0);
                assert!((g - want).abs() < 0.7, "{hz} Hz, Tone {tone}: {g:.1} dB");
            }
        }
        // Near 1.4 V out the captures have 3 % of second harmonic and hardly any third.
        let out = run_kind(OverdriveKind::Tape, 0.5, 0.5, 1_000.0, 0.24);
        let h = |n| harmonic(&out, 1_000.0, n) / harmonic(&out, 1_000.0, 1.0);
        assert!(
            (0.02..0.05).contains(&h(2.0)) && h(2.0) > h(3.0),
            "{} {}",
            h(2.0),
            h(3.0)
        );
    }

    #[test]
    fn every_kind_stays_finite_on_hard_input() {
        for kind in OverdriveKind::ALL {
            let out = run_kind(kind, 1.0, 1.0, 82.0, 5.0);
            assert!(
                out.iter().all(|v| v.is_finite() && v.abs() < 100.0),
                "{kind:?}"
            );
        }
    }
}
