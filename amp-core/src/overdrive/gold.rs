//! Gold Horse (reference: the Klon Centaur, here a faithful clone of it). Three currents meet in
//! a summing amplifier: the lows and the clean guitar, both less as Gain rises, and the drive.
//!
//! ```text
//!   in ─┬─ R + pot, low-pass ──────────────────────────── lows
//!       ├─ R + pot ─ C ────────────────────────────────── clean mids and highs
//!       └─ R ∥ C ─┬─ (+) op-amp, ×5 to ×30 ─ 1k ─┬─ R ∥ (R + C) ── drive
//!                 └─ pot to the bias             └─ germanium diodes to ground
//! ```
//!
//! The Gain pot also shorts the drive's input, so at 0 only clean guitar is left. The summing
//! amplifier is a low-pass at 495 Hz, and the Treble stage puts the highs back.
//!
//! The structure, the op-amp's feedback, the diodes' 1k, 495 Hz and the Treble's parts come from
//! public analyses. The rest is what a listener outside the pedal can tell: equivalent values
//! fitted to 14 NAM captures of a clone (Gain at seven positions, Treble at two) with tones from
//! −50 to −3 dBFS.

use super::{OnePole, SeriesRc, ShuntedRc, VT, shunt};

const POT: f64 = 100e3;
/// The pot's curve.
const TAPER: f64 = 0.52;
const INPUT_HP_HZ: f64 = 6.3;

/// What of the two undriven paths is lost at Gain 10, and how late in the turn it goes.
const FADE: f64 = 0.91;
const FADE_TAPER: f64 = 2.0;
const LOWS_R: f64 = 162e3;
const LOWS_POT: f64 = 905e3;
const LOWS_HZ: f64 = 630.0;
const CLEAN_R: f64 = 5.8e3;
const CLEAN_POT: f64 = 51e3;
const CLEAN_LEAK: f64 = 114e3;
const CLEAN_C: f64 = 4.6e-9;
/// Into the op-amp, against the pot to the bias.
const DRIVE_R: f64 = 1.4e6;
const DRIVE_C: f64 = 0.84e-9;
/// Around the op-amp.
const GROUND_R: f64 = 14.5e3;
const GROUND_C: f64 = 82e-9;
const FEEDBACK_R: f64 = 422e3;
const FEEDBACK_C: f64 = 390e-12;
const RAIL: f64 = 4.5;
/// The germanium pair and its resistor.
const DIODE_R: f64 = 1.05e3;
const DIODE_IS: f64 = 4e-6;
const DIODE_N: f64 = 1.07;
/// From the diodes to the summing amplifier.
const OUT_R: f64 = 95e3;
const OUT_C: f64 = 1.8e-9;
const OUT_LEAK: f64 = 84e3;
/// The summing amplifier and the treble shelf after it.
const SUM_R: f64 = 392e3;
const SUM_HZ: f64 = 495.0;
const SHELF_HZ: f64 = 408.0;
const TOP_HZ: f64 = 15_100.0;
/// The Output pot at 10.
const LEVEL_MAX: f64 = 0.67;

#[derive(Debug, Clone, Default)]
pub(super) struct Gold {
    t: f64,
    input_hp: OnePole,
    lows: OnePole,
    lows_g: f64,
    /// Gain of the two undriven paths.
    undriven: f64,
    clean: ShuntedRc,
    drive_in: ShuntedRc,
    /// The pot between the drive's input and the bias.
    to_bias: f64,
    ground: SeriesRc,
    /// Feedback: conductance, the capacitor's and its history current.
    g_feedback: f64,
    gc: f64,
    h: f64,
    /// Voltage on the diodes.
    vs: f64,
    out: SeriesRc,
    sum: OnePole,
    shelf_lp: OnePole,
    shelf: f64,
    top: OnePole,
    level: f64,
}

impl Gold {
    pub(super) fn set_sample_rate(&mut self, sample_rate: f64) {
        self.t = 1.0 / sample_rate;
        self.input_hp.set(INPUT_HP_HZ, sample_rate);
        self.lows.set(LOWS_HZ, sample_rate);
        self.sum.set(SUM_HZ, sample_rate);
        self.shelf_lp.set(SHELF_HZ, sample_rate);
        self.top.set(TOP_HZ, sample_rate);
        self.out.set(OUT_R, self.t / (2.0 * OUT_C));
        self.gc = 2.0 * FEEDBACK_C / self.t;
        self.g_feedback = 1.0 / FEEDBACK_R + self.gc;
    }

    pub(super) fn set_knobs(&mut self, gain: f64, treble: f64, level: f64) {
        let turn = gain.powf(TAPER);
        let pot = POT * turn;
        self.undriven = 1.0 - FADE * gain.powf(FADE_TAPER);
        self.lows_g = 1.0 / (LOWS_R + LOWS_POT * turn);
        self.clean.set(
            CLEAN_R + CLEAN_POT * turn,
            CLEAN_LEAK,
            2.0 * CLEAN_C / self.t,
        );
        self.to_bias = pot;
        self.drive_in
            .set(pot + 1.0, DRIVE_R, 2.0 * DRIVE_C / self.t);
        self.ground
            .set(GROUND_R + POT - pot, self.t / (2.0 * GROUND_C));
        self.shelf = (4.7e3 + 10e3 * treble) / (1.8e3 + 10e3 * (1.0 - treble));
        self.level = LEVEL_MAX * level;
    }

    pub(super) fn reset(&mut self) {
        for p in [
            &mut self.input_hp,
            &mut self.lows,
            &mut self.sum,
            &mut self.shelf_lp,
            &mut self.top,
        ] {
            p.y = 0.0;
        }
        self.clean.h = 0.0;
        self.drive_in.h = 0.0;
        self.ground.e = 0.0;
        self.out.e = 0.0;
        self.h = 0.0;
        self.vs = 0.0;
    }

    #[inline]
    pub(super) fn process(&mut self, vin: f64) -> f64 {
        let x = vin - self.input_hp.process(vin);
        let lows = self.lows.process(x) * self.lows_g;
        let clean = self.clean.current(x);
        self.clean.step(x);

        let v = self.to_bias * self.drive_in.current(x);
        self.drive_in.step(x);
        let ig = self.ground.g * (v - self.ground.e);
        self.ground.step(v);
        let vf = (ig + self.h) / self.g_feedback;
        self.h = 2.0 * self.gc * vf - self.h;
        let driven = (v + vf).clamp(-RAIL, RAIL);
        self.vs = shunt(driven, DIODE_R, DIODE_IS, DIODE_N * VT, self.vs);
        let drive = self.vs / OUT_LEAK + self.out.g * (self.vs - self.out.e);
        self.out.step(self.vs);

        let summed = self
            .sum
            .process(SUM_R * (self.undriven * (lows + clean) + drive));
        let lp = self.shelf_lp.process(summed);
        self.top.process(lp + self.shelf * (summed - lp)) * self.level
    }
}
