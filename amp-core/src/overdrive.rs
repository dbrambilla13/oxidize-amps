//! Overdrive pedals in front of the amp: one circuit shape that covers four classic pedals
//! (public schematics, typical values). The TS808 drawing below is the core; the others change
//! its values and add what they have around it (see [`OverdriveKind`]).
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

use std::f64::consts::TAU;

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
    /// A single-band peak EQ (a peaking biquad) whose centre Tone sweeps from `low` to `high`
    /// along a log curve; Drive sets its height, 0 to `max_db`. A functional model, not a
    /// circuit: the schematic's values are not at hand.
    Peak {
        low: f64,
        high: f64,
        q: f64,
        max_db: f64,
    },
}

/// Component values.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OverdriveValues {
    /// Gain of a clean stage before the op-amp (1 for none).
    pub pre_gain: f64,
    /// Resistor and capacitor from the inverting input to the bias, and a pot in series that
    /// the Drive knob turns down (0 for none).
    pub r_ground: f64,
    pub c_ground: f64,
    pub pot_ground: f64,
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
    /// Diodes to ground after the op-amp, through a series resistor: saturation current (0 for
    /// none), emission coefficient and resistor.
    pub shunt_is: f64,
    pub shunt_n: f64,
    pub shunt_r: f64,
    /// Clean guitar summed after the clipping: its gain with Drive at 0 (falling to 0 at 10),
    /// and a fixed amount of bass below `bass_hz`.
    pub clean: f64,
    pub bass_feed: f64,
    pub bass_hz: f64,
    pub tone: ToneShape,
    /// A fixed low-pass after the tone control.
    pub top_hz: f64,
    /// Coupling high-pass at the input.
    pub input_hp: f64,
    /// Output level at full Level, as a gain.
    pub level_max: f64,
}

impl OverdriveValues {
    /// The schematic's topology. The ground capacitor, the drive pot and the tone and level
    /// values are fitted to nine NAM captures of a real TS9 across its knobs (the schematic has
    /// 47 nF and 500k).
    pub const TS808: Self = Self {
        pre_gain: 1.0,
        r_ground: 4.7e3,
        c_ground: 56e-9,
        pot_ground: 0.0,
        r_drive: 51e3,
        pot_drive: 1e6,
        c_feedback: 51e-12,
        drive_audio: true,
        diode_is: 2.52e-9,
        diode_n: 1.752,
        diodes_up: 1.0,
        diodes_down: 1.0,
        rail: 4.5,
        shunt_is: 0.0,
        shunt_n: 1.0,
        shunt_r: 1.0,
        clean: 0.0,
        bass_feed: 0.0,
        bass_hz: 100.0,
        tone: ToneShape::LowPass {
            low: 850.0,
            high: 2_500.0,
            taper: 2.0,
        },
        top_hz: 18_500.0,
        input_hp: 20.0,
        level_max: 1.15,
    };

    /// Reference: Boss SD-1. The TS808's clipping stage with a bigger drive pot (1M audio, 33k
    /// fixed), 100 pF across it, 47 nF to ground (720 Hz) and three diodes, two one way and one
    /// the other: the asymmetry adds even harmonics. Brighter tone range than the TS. Values
    /// are typical; the level is set for the same loudness as the green pedal at noon.
    pub const SD1: Self = Self {
        c_ground: 47e-9,
        r_drive: 33e3,
        c_feedback: 100e-12,
        diodes_up: 2.0,
        diodes_down: 1.0,
        tone: ToneShape::LowPass {
            low: 1_000.0,
            high: 3_500.0,
            taper: 1.5,
        },
        input_hp: 7.0,
        level_max: 0.82,
        ..Self::TS808
    };

    /// Reference: Klon Centaur. A non-inverting gain stage of 1 + 422k / (17k + 100k pot):
    /// 4.6 to 26 in the mids, with 82 nF to ground and 390 pF across the feedback (a hump near
    /// 1 kHz), clipping on its ±4.5 V rails; then germanium diodes to ground through 1k. The
    /// second gang of the gain pot sums clean guitar back in, less as the gain goes up, and a
    /// fixed clean path keeps the bass below about 100 Hz. Treble is an active shelf from
    /// 408 Hz, −8 to +18 dB (10k pot between 4.7k and 1.8k). The later stages run on 18 V, so
    /// the clean sum does not clip. Values from public analyses; the summing gains are typical.
    pub const KLON: Self = Self {
        r_ground: 17e3,
        c_ground: 82e-9,
        pot_ground: 100e3,
        r_drive: 422e3,
        pot_drive: 0.0,
        c_feedback: 390e-12,
        drive_audio: false,
        diode_is: 0.0,
        shunt_is: 2e-7,
        shunt_n: 1.3,
        shunt_r: 1e3,
        clean: 1.0,
        bass_feed: 1.0,
        bass_hz: 106.0,
        tone: ToneShape::Shelf {
            hz: 408.0,
            r_a: 4.7e3,
            pot: 10e3,
            r_b: 1.8e3,
        },
        top_hz: 3_000.0,
        input_hp: 1.5,
        level_max: 1.19,
        ..Self::TS808
    };

    /// Reference: Xotic BB Preamp. A transistor stage (about ×3) before an op-amp clipping
    /// stage like the TS808's, but with 100 nF to ground (fuller bass), 51 pF across the
    /// feedback and two diodes in series each way (more headroom, symmetric), then an active
    /// treble of ±15 dB around 2 kHz (the pedal's Bass is left flat). Values are typical.
    pub const BB: Self = Self {
        pre_gain: 3.0,
        c_ground: 100e-9,
        r_drive: 33e3,
        diodes_up: 2.0,
        diodes_down: 2.0,
        tone: ToneShape::Shelf {
            hz: 2_000.0,
            r_a: 2.2e3,
            pot: 10e3,
            r_b: 2.2e3,
        },
        top_hz: 10_000.0,
        level_max: 0.35,
        ..Self::TS808
    };

    /// Reference: Xotic RC Booster. A clean non-inverting stage with no clipping diodes: gain
    /// 1 + Rf / 1k, from ×1.1 to ×10 (+20 dB) as Drive turns a linear pot, flat down to the
    /// deep bass (10 µF to ground). It only runs out of room on the ±4.5 V rails. Tone is a
    /// gentle ±6 dB treble trim from 1 kHz, flat at noon. Level at noon is unity, so Drive 0
    /// leaves the guitar as it was. Values are typical.
    pub const CLEAN: Self = Self {
        r_ground: 1e3,
        c_ground: 10e-6,
        r_drive: 100.0,
        pot_drive: 9e3,
        c_feedback: 51e-12,
        drive_audio: false,
        diode_is: 0.0,
        tone: ToneShape::Shelf {
            hz: 1_000.0,
            r_a: 4.7e3,
            pot: 4.7e3,
            r_b: 4.7e3,
        },
        top_hz: 20_000.0,
        input_hp: 5.0,
        level_max: 2.0,
        ..Self::TS808
    };

    /// Reference: Xotic EP Booster, a discrete FET preamp (the Echoplex EP-3 preamp's idea): a
    /// boost from +3 dB at Drive 0 to +20 dB, Rf 400 Ω to 9 kΩ over 1k. Its own Bright switch
    /// (flat against "vintage") is the Tone knob here: a treble shelf of ±6 dB from 2 kHz.
    /// The FET's soft, even-harmonic edge and the EP-3's high-mid accent are not modelled:
    /// the sources agree only on a mild FET stage and disagree on how much it colours.
    pub const TAPE: Self = Self {
        r_drive: 400.0,
        pot_drive: 8.6e3,
        tone: ToneShape::Shelf {
            hz: 2_000.0,
            r_a: 3.3e3,
            pot: 3.3e3,
            r_b: 3.3e3,
        },
        ..Self::CLEAN
    };

    /// Reference: Boss SP-1 Spectrum, a single-band mid boost. A unity stage followed by a
    /// peaking EQ: Tone sweeps its centre from 300 Hz to 3 kHz, Drive raises it from 0 to
    /// +15 dB (Q 1.2). Level at noon is unity, so Drive 0 leaves the guitar as it was.
    pub const MID: Self = Self {
        r_ground: 1e3,
        c_ground: 10e-6,
        r_drive: 1.0,
        pot_drive: 0.0,
        drive_audio: false,
        diode_is: 0.0,
        tone: ToneShape::Peak {
            low: 300.0,
            high: 3_000.0,
            q: 1.2,
            max_db: 15.0,
        },
        top_hz: 20_000.0,
        input_hp: 5.0,
        level_max: 2.0,
        ..Self::TS808
    };

    /// Reference: a germanium treble booster (the Rangemaster). A high-pass at the input (the
    /// small coupling capacitor, 700 Hz) keeps the bass out of a stage that gains ×2 to ×32,
    /// then soft germanium clipping, a diode one way and two the other, so it is asymmetric.
    /// The pedal's one knob is Drive here; Tone is a top-end trim. Values are typical; the level
    /// is set for the Green pedal's loudness at noon on a clean amp.
    pub const TREBLE: Self = Self {
        r_ground: 1e3,
        c_ground: 1e-6,
        r_drive: 1e3,
        pot_drive: 30e3,
        c_feedback: 51e-12,
        drive_audio: true,
        diode_is: 2e-7,
        diode_n: 1.3,
        diodes_up: 1.0,
        diodes_down: 2.0,
        tone: ToneShape::LowPass {
            low: 3_000.0,
            high: 12_000.0,
            taper: 1.0,
        },
        top_hz: 14_000.0,
        input_hp: 700.0,
        level_max: 1.8,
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
}

impl OverdriveKind {
    pub const ALL: [OverdriveKind; 8] = [
        OverdriveKind::Green,
        OverdriveKind::Yellow,
        OverdriveKind::Gold,
        OverdriveKind::Blue,
        OverdriveKind::Clean,
        OverdriveKind::Treble,
        OverdriveKind::Mid,
        OverdriveKind::Tape,
    ];

    /// Clean or treble boosters, which the block menu lists apart from the overdrives.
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
            OverdriveKind::Blue => "Blue Pre",
            OverdriveKind::Clean => "Clean Lift",
            OverdriveKind::Treble => "Range Booster",
            OverdriveKind::Mid => "Mid Booster",
            OverdriveKind::Tape => "Tape Pre",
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
        }
    }
}

/// The pedal's knobs, `0.0..=1.0`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OverdriveControls {
    pub on: bool,
    pub kind: OverdriveKind,
    pub drive: f32,
    pub tone: f32,
    pub level: f32,
}

impl Default for OverdriveControls {
    fn default() -> Self {
        Self {
            on: false,
            kind: OverdriveKind::default(),
            drive: 0.5,
            tone: 0.5,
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
    // Voltage on the diodes to ground.
    vs: f64,
    r_feedback: f64,
    r_ground: f64,
    clean: f64,
    shelf: f64,
    peak: Peaking,
    input_hp: OnePole,
    tone_lp: OnePole,
    top_lp: OnePole,
    bass_lp: OnePole,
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
            vs: 0.0,
            r_feedback: values.r_drive,
            r_ground: values.r_ground,
            clean: 0.0,
            shelf: 0.0,
            peak: Peaking::default(),
            input_hp: OnePole::default(),
            tone_lp: OnePole::default(),
            top_lp: OnePole::default(),
            bass_lp: OnePole::default(),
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
        self.bass_lp.set(self.v.bass_hz, sample_rate);
        self.set_knobs(0.5, 0.5, 1.0);
        self.reset();
    }

    pub fn reset(&mut self) {
        self.vc = 0.0;
        self.ig = 0.0;
        self.vf = 0.0;
        self.hf = 0.0;
        self.vs = 0.0;
        self.input_hp.y = 0.0;
        self.tone_lp.y = 0.0;
        self.peak.x = [0.0; 2];
        self.peak.y = [0.0; 2];
        self.top_lp.y = 0.0;
        self.bass_lp.y = 0.0;
    }

    /// Set the knobs. Cheap: call it every few samples while they move.
    pub fn set_knobs(&mut self, drive: f64, tone: f64, level: f64) {
        let v = &self.v;
        let drive = drive.clamp(0.0, 1.0);
        // Audio-taper pots: about 10% at noon.
        let audio = |k: f64| (100f64.powf(k) - 1.0) / 99.0;
        let turned = if v.drive_audio { audio(drive) } else { drive };
        self.r_feedback = v.r_drive + v.pot_drive * turned;
        self.r_ground = v.r_ground + v.pot_ground * (1.0 - turned);
        self.clean = v.clean * (1.0 - drive);
        let tone = tone.clamp(0.0, 1.0);
        match v.tone {
            ToneShape::LowPass { low, high, taper } => {
                let corner = low * (high / low).powf(tone.powf(taper));
                self.tone_lp.set(corner, self.sample_rate);
                self.shelf = 0.0;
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
                let centre = low * (high / low).powf(tone);
                self.peak.set(centre, q, max_db * drive, self.sample_rate);
                self.shelf = 0.0;
            }
        }
        self.level = v.level_max * level.clamp(0.0, 1.0);
    }

    /// Process one sample, in volts.
    #[inline]
    pub fn process(&mut self, vin: f64) -> f64 {
        let v = &self.v;
        // The input's DC-blocking coupling.
        let x = (vin - self.input_hp.process(vin)) * v.pre_gain;

        // Ground leg, trapezoidal: i = (x − vc) / R, vc' = i / C.
        let k = self.t / (2.0 * v.c_ground);
        let ig = (x - self.vc - k * self.ig) / (self.r_ground + k);
        self.vc += k * (ig + self.ig);
        self.ig = ig;

        // Feedback: ig = vf / Rf + (gc vf − hf) + i_diodes(vf), solved for vf.
        let gc = 2.0 * v.c_feedback / self.t;
        let nvt = v.diode_n * VT;
        let mut vf = self.vf;
        for _ in 0..MAX_ITER {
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

        let mut clipped = (x + vf).clamp(-v.rail, v.rail);

        // Diodes to ground through a resistor: (clipped − vs) / R = i_diodes(vs).
        if v.shunt_is > 0.0 {
            let nvt = v.shunt_n * VT;
            let mut vs = self.vs;
            for _ in 0..MAX_ITER {
                let (id, did) = diodes(vs, v.shunt_is, nvt, 1.0, 1.0);
                let f = (vs - clipped) / v.shunt_r + id;
                let df = 1.0 / v.shunt_r + did;
                let step = (f / df).clamp(-0.2, 0.2);
                vs -= step;
                if step.abs() < TOL {
                    break;
                }
            }
            self.vs = vs;
            clipped = vs;
        }

        let summed = clipped + self.clean * x + v.bass_feed * self.bass_lp.process(x);

        let lp = self.tone_lp.process(summed);
        let toned = if matches!(v.tone, ToneShape::Peak { .. }) {
            self.peak.process(summed)
        } else if self.shelf > 0.0 {
            lp + self.shelf * (summed - lp)
        } else {
            lp
        };
        self.top_lp.process(toned) * self.level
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
        od.set_knobs(drive, tone, 1.0);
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

    #[test]
    fn the_clean_boost_is_unity_at_zero_and_ten_times_at_full() {
        let at = |drive| {
            let out = run_kind(OverdriveKind::Clean, drive, 0.5, 1_000.0, 0.01);
            harmonic(&out, 1_000.0, 1.0) / 0.01
        };
        // Level at noon is 1.0 in the code's units (level 1.0 here, so 2.0); tone is flat.
        let (low, high) = (at(0.0) / 2.0, at(1.0) / 2.0);
        assert!((0.9..1.3).contains(&low), "drive 0 gain {low:.2}");
        assert!((8.0..11.0).contains(&high), "drive 10 gain {high:.2}");
        // Linear while it has room: almost no third harmonic.
        let out = run_kind(OverdriveKind::Clean, 1.0, 0.5, 1_000.0, 0.1);
        assert!(harmonic(&out, 1_000.0, 3.0) / harmonic(&out, 1_000.0, 1.0) < 0.01);
    }

    #[test]
    fn the_treble_booster_cuts_the_bass_and_clips_asymmetrically() {
        let at = |hz| {
            let out = run_kind(OverdriveKind::Treble, 0.5, 0.5, hz, 0.01);
            harmonic(&out, hz, 1.0)
        };
        assert!(
            at(3_000.0) > 4.0 * at(100.0),
            "{} vs {}",
            at(3_000.0),
            at(100.0)
        );
        let out = run_kind(OverdriveKind::Treble, 0.8, 0.5, 2_000.0, 0.3);
        assert!(harmonic(&out, 2_000.0, 2.0) / harmonic(&out, 2_000.0, 1.0) > 0.02);
    }

    #[test]
    fn the_mid_booster_peaks_where_tone_says_and_is_unity_at_zero() {
        let at = |drive, tone, hz| {
            let out = run_kind(OverdriveKind::Mid, drive, tone, hz, 0.01);
            harmonic(&out, hz, 1.0) / 0.01 / 2.0
        };
        // Drive 0: flat, unity.
        for hz in [100.0, 1_000.0, 5_000.0] {
            let g = at(0.0, 0.5, hz);
            assert!((0.9..1.1).contains(&g), "{hz} Hz at drive 0: {g:.2}");
        }
        // Drive 10, Tone 0.5: centre at about 950 Hz, +15 dB (x5.6), little at the ends.
        let peak = at(1.0, 0.5, 950.0);
        assert!((4.5..6.5).contains(&peak), "peak gain {peak:.2}");
        assert!(at(1.0, 0.5, 100.0) < 1.5 && at(1.0, 0.5, 8_000.0) < 1.5);
        // Tone moves the centre.
        assert!(at(1.0, 0.0, 300.0) > 4.0 && at(1.0, 1.0, 300.0) < 1.6);
        assert!(at(1.0, 1.0, 3_000.0) > 4.0);
    }

    #[test]
    fn the_tape_preamp_boosts_from_3_to_20_db() {
        let at = |drive| {
            let out = run_kind(OverdriveKind::Tape, drive, 0.5, 1_000.0, 0.01);
            harmonic(&out, 1_000.0, 1.0) / 0.01 / 2.0
        };
        // 1 + 400/1000 = 1.4 (+2.9 dB) and 1 + 9000/1000 = 10 (+20 dB).
        assert!((1.25..1.6).contains(&at(0.0)), "drive 0: {:.2}", at(0.0));
        assert!((8.0..11.0).contains(&at(1.0)), "drive 10: {:.2}", at(1.0));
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
