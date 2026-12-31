//! Mid Booster (reference: the Boss SP-1 Spectrum). The guitar goes two ways into a summing
//! amplifier: dry, and through a band-pass that is almost an oscillator. One double pot, Balance,
//! turns the first down and the second up.
//!
//! ```text
//!   in ─┬─ Balance (log) ─ 10k ─────────────────────────────────────────────┐
//!       └─ Balance (reverse log) ─ 100n ─ 10k ─ (−) op-amp ─┬─ 1µ ─ 22k ────┴─ sum ── out
//!                                    │                      │
//!                                    ├── 18k + trimmer ─────┤
//!                                   (+) ─ Spectrum ─ 10k ─ 3n3
//!                                    └─ 3n3 ∥ (Spectrum + 10k) ─ bias
//! ```
//!
//! The two arms around `(+)` are a Wien bridge: at its centre it feeds back a third of the output.
//! The gain is just short of the 3 at which it would ring for ever, hence the peak. It is so high
//! there (about 29) that a hard note at the centre reaches the op-amp's supply.
//!
//! All values are those of a drawing of the pedal (Aion FX's documentation of their clone). The
//! trimmer stands where the service manual sets it: 22.5 dB from in to out at the peak, with both
//! knobs at 10. The curve of the pots and the op-amp's swing are typical ones.

use super::{OnePole, SeriesRc, audio_taper};

const INPUT_HP_HZ: f64 = 7.2;
const BALANCE: f64 = 10e3;
/// Between the wet side's pot and the bias: some of the peak is left at Balance 0.
const BALANCE_END: f64 = 1e3;
const DRY_R: f64 = 10e3;
const WET_C: f64 = 100e-9;
const WET_R: f64 = 10e3;
const FEEDBACK_R: f64 = 18e3;
/// The trimmer's two sides: before the op-amp's input and in the feedback.
const TRIMMER: (f64, f64) = (317.0, 683.0);
const SPECTRUM: f64 = 100e3;
const ARM_R: f64 = 10e3;
const ARM_C: f64 = 3.3e-9;
const OUT_C: f64 = 1e-6;
const OUT_R: f64 = 22e3;
const SUM_R: f64 = 10e3;
/// The op-amp's swing (RC3403A) around the bias, half of 9 V: down to ground, but 1.5 V short of
/// the supply.
const SWING: (f64, f64) = (-4.4, 3.0);

#[inline]
fn op_amp(v: f64) -> f64 {
    v.clamp(SWING.0, SWING.1)
}

#[derive(Debug, Clone, Default)]
pub(super) struct Spectrum {
    t: f64,
    input_hp: OnePole,
    /// Current into the sum per volt of dry guitar.
    dry: f64,
    /// Voltage on the wet side's wiper per volt of guitar, and the branch from there to `(−)`.
    wet: f64,
    into: SeriesRc,
    feedback: f64,
    /// The bridge: the arm from the output, and the one to the bias with its capacitor's history.
    series: SeriesRc,
    shunt: f64,
    gc: f64,
    h: f64,
    out: SeriesRc,
    level: f64,
}

impl Spectrum {
    pub(super) fn set_sample_rate(&mut self, sample_rate: f64) {
        self.t = 1.0 / sample_rate;
        self.input_hp.set(INPUT_HP_HZ, sample_rate);
        self.gc = 2.0 * ARM_C / self.t;
        self.feedback = FEEDBACK_R + TRIMMER.1;
        self.out.set(OUT_R, self.t / (2.0 * OUT_C));
    }

    pub(super) fn set_knobs(&mut self, balance: f64, spectrum: f64, level: f64) {
        let down = audio_taper(balance);
        self.dry = (1.0 - down) / (DRY_R + BALANCE * down * (1.0 - down));
        let below = BALANCE_END + BALANCE * (1.0 - audio_taper(1.0 - balance));
        let whole = BALANCE + BALANCE_END;
        self.wet = below / whole;
        let source = below * (whole - below) / whole;
        self.into
            .set(source + WET_R + TRIMMER.0, self.t / (2.0 * WET_C));
        let arm = ARM_R + SPECTRUM * (1.0 - spectrum);
        self.series.set(arm, self.t / (2.0 * ARM_C));
        self.shunt = 1.0 / arm + self.gc;
        self.level = 2.0 * level;
    }

    pub(super) fn reset(&mut self) {
        self.input_hp.y = 0.0;
        self.into.e = 0.0;
        self.series.e = 0.0;
        self.h = 0.0;
        self.out.e = 0.0;
    }

    #[inline]
    pub(super) fn process(&mut self, vin: f64) -> f64 {
        let x = op_amp(vin - self.input_hp.process(vin));
        let wiper = self.wet * x;
        // Of the output, `share` reaches (+), on top of what the capacitors hold.
        let share = self.series.g / (self.series.g + self.shunt);
        let held = (self.h - self.series.g * self.series.e) / (self.series.g + self.shunt);
        // Both inputs at the same voltage: `y = plus − feedback · into.g · (wiper − e − plus)`.
        let back = self.feedback * self.into.g;
        let free =
            ((1.0 + back) * held - back * (wiper - self.into.e)) / (1.0 - (1.0 + back) * share);
        let y = op_amp(free);
        let plus = share * y + held;
        // On the supply the op-amp no longer holds (−): it floats between the wiper and the output.
        let minus = if y == free {
            plus
        } else {
            (y + back * (wiper - self.into.e)) / (1.0 + back)
        };
        self.into.step(wiper - minus);
        self.series.step(y - plus);
        self.h = 2.0 * self.gc * plus - self.h;

        let wet = self.out.g * (y - self.out.e);
        self.out.step(y);
        // The dry side is inverted too, on its own.
        op_amp(SUM_R * (self.dry * -op_amp(-x) - wet)) * self.level
    }
}
