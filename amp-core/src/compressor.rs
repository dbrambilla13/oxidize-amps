//! The compressor pedals (references: the MXR Dyna Comp, the Ross Compressor and the Boss CS-2):
//! a feedback compressor around a transconductance amplifier (OTA), one circuit with each
//! pedal's own values (see [`CompressorValues`]).
//!
//! ```text
//!  in ── divider ── OTA (Iout = Iabc · tanh(v / 2Vt)) ── out stage ── Output
//!                     ▲ Iabc                              │
//!                     └── Sensitivity ── rectifier + RC ──┘
//! ```
//!
//! The OTA's gain is its bias current, and the detector pulls that current down in proportion
//! to the rectified output, so the louder the output the lower the gain. The signal is divided
//! down before the OTA's differential pair, so a hot chord rounds at the top (the pair's tanh)
//! even while the gain is pulled down: the nonlinearity depends on the input, not on the gain.
//! The detector looks at the output (a feedback compressor): the first milliseconds of a note
//! pass before the gain falls, which is the pedal's "snap". The attack is fast and the release
//! slow, a fixed RC each.
//!
//! The part values are typical, not measured on a unit.

/// Thermal voltage at room temperature; the differential pair saturates around 2 Vt.
const VT: f64 = 0.02585;
/// The gain the bias current cannot take below: the OTA never quite mutes.
const MIN_GAIN: f64 = 0.02;
/// The Tone control's shelf corner.
const TONE_HZ: f64 = 3_000.0;

/// What differs between the pedals.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CompressorValues {
    /// Divider ahead of the OTA's pair (a 1 V peak reaches it as `divider` volts).
    pub divider: f64,
    /// Detector attack time at Attack 0 and 10, seconds (equal when the pedal has no knob).
    pub attack_s: (f64, f64),
    /// Detector release, seconds.
    pub release_s: f64,
    /// Detector gain at Sensitivity 0 and 10, per volt of rectified output.
    pub k: (f64, f64),
    /// The Output knob, plus and minus this many dB around noon.
    pub output_db: f64,
    /// The Tone knob, plus and minus this many dB of treble shelf (0 for none).
    pub tone_db: f64,
}

impl CompressorValues {
    /// Reference: MXR Dyna Comp (CA3080, 150k recovery resistor, a 500k sensitivity pot, a
    /// 50k output pot). The divider, time constants and ranges are typical, not measured:
    /// at Sensitivity 0 a note of 0.5 V loses under 1 dB, at 10 the output tops out near 0.03 V (the Output knob makes it up).
    pub const DYNA: Self = Self {
        divider: 1.0 / 20.0,
        attack_s: (0.001, 0.001),
        release_s: 0.15,
        k: (0.2, 30.0),
        output_db: 20.0,
        tone_db: 0.0,
    };

    /// Reference: Ross Compressor, the Dyna Comp's circuit again: the same OTA, the same 150k
    /// recovery resistor and the same output path (50k pot, 10k, 50 nF), with a 500k reverse
    /// taper pot for Sustain. The schematics give no difference worth a value of its own.
    pub const ROSS: Self = Self::DYNA;

    /// Reference: Boss CS-2 (an OTA again, with an Attack that delays the gain reduction and a
    /// Tone shelf): a gentler, cleaner squeeze, so a bigger divider and slower release. The values
    /// are typical, not measured.
    pub const CS2: Self = Self {
        divider: 1.0 / 60.0,
        attack_s: (0.002, 0.05),
        release_s: 0.3,
        k: (0.15, 6.0),
        output_db: 12.0,
        tone_db: 8.0,
    };
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Compressor {
    v: CompressorValues,
    sample_rate: f64,
    attack: f64,
    release: f64,
    /// The Tone shelf: the low-pass it is built on, and the highs' gain.
    tone_lp: f64,
    tone_a: f64,
    tone_gain: f64,
    /// Detector gain, set by Sensitivity.
    k: f64,
    /// Output gain, set by Output.
    level: f64,
    /// The rectified output, filtered.
    env: f64,
    /// The OTA's gain now, from the last sample's detector.
    gain: f64,
}

impl Compressor {
    pub fn new(values: CompressorValues, sample_rate: f64) -> Self {
        let mut c = Self {
            v: values,
            sample_rate,
            attack: 0.0,
            release: 0.0,
            tone_lp: 0.0,
            tone_a: 0.0,
            tone_gain: 1.0,
            k: 0.0,
            level: 1.0,
            env: 0.0,
            gain: 1.0,
        };
        c.set_sample_rate(sample_rate);
        c.set_knobs(0.5, 0.5, 0.5, 0.5);
        c
    }

    pub fn set_values(&mut self, values: CompressorValues) {
        self.v = values;
        self.set_sample_rate(self.sample_rate);
        self.set_knobs(0.5, 0.5, 0.5, 0.5);
        self.reset();
    }

    pub fn set_sample_rate(&mut self, sample_rate: f64) {
        self.sample_rate = sample_rate;
        self.release = 1.0 - (-1.0 / (self.v.release_s * sample_rate)).exp();
        self.tone_a = 1.0 - (-std::f64::consts::TAU * TONE_HZ / sample_rate).exp();
    }

    pub fn reset(&mut self) {
        self.env = 0.0;
        self.gain = 1.0;
        self.tone_lp = 0.0;
    }

    /// The knobs, `0.0..=1.0`. Cheap: call it every few samples.
    pub fn set_knobs(&mut self, sensitivity: f64, level: f64, tone: f64, attack: f64) {
        let v = &self.v;
        let s = sensitivity.clamp(0.0, 1.0);
        // The pot is logarithmic: equal steps are equal ratios of detector gain.
        self.k = v.k.0 * (v.k.1 / v.k.0).powf(s);
        self.level = 10f64.powf((level.clamp(0.0, 1.0) - 0.5) * v.output_db * 2.0 / 20.0);
        self.tone_gain = 10f64.powf((tone.clamp(0.0, 1.0) - 0.5) * v.tone_db * 2.0 / 20.0);
        let at = attack.clamp(0.0, 1.0);
        let attack_s = v.attack_s.0 * (v.attack_s.1 / v.attack_s.0).powf(at);
        self.attack = 1.0 - (-1.0 / (attack_s * self.sample_rate)).exp();
    }

    /// Process one sample, in volts.
    #[inline]
    pub fn process(&mut self, vin: f64) -> f64 {
        let d = self.v.divider;
        // The pair's tanh, scaled so that its small-signal gain is 1.
        let pair = 2.0 * VT * (vin * d / (2.0 * VT)).tanh() / d;
        let out = pair * self.gain;
        let rectified = out.abs();
        let rate = if rectified > self.env {
            self.attack
        } else {
            self.release
        };
        self.env += rate * (rectified - self.env);
        self.gain = (1.0 - self.k * self.env).max(MIN_GAIN);
        let out = out * self.level;
        if self.v.tone_db == 0.0 {
            return out;
        }
        self.tone_lp += self.tone_a * (out - self.tone_lp);
        self.tone_lp + self.tone_gain * (out - self.tone_lp)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::TAU;

    const SR: f64 = 96_000.0;

    /// Peak of the last tenth of a second of a sine of `amp` volts.
    fn settled(sensitivity: f64, amp: f64) -> f64 {
        let mut c = Compressor::new(CompressorValues::DYNA, SR);
        c.set_knobs(sensitivity, 0.5, 0.5, 0.5);
        let n = (SR * 1.0) as usize;
        let mut peak = 0.0f64;
        for i in 0..n {
            let y = c.process(amp * (TAU * 220.0 * i as f64 / SR).sin());
            assert!(y.is_finite());
            if i > n - n / 10 {
                peak = peak.max(y.abs());
            }
        }
        peak
    }

    fn db(x: f64) -> f64 {
        20.0 * x.log10()
    }

    #[test]
    fn a_quiet_note_at_low_sensitivity_passes_unchanged() {
        let out = settled(0.0, 0.01);
        assert!((db(out / 0.01)).abs() < 0.5, "{:.2} dB", db(out / 0.01));
    }

    #[test]
    fn sensitivity_squeezes_a_wide_range_of_levels_into_a_narrow_one() {
        // 26 dB more in, far less than 26 dB more out; and more with Sensitivity up.
        let span = |s| db(settled(s, 0.5) / settled(s, 0.025));
        let (low, high) = (span(0.3), span(1.0));
        assert!(
            high < 8.0,
            "{high:.1} dB out for 26 dB in at Sensitivity 10"
        );
        assert!(high < low, "{high:.1} dB vs {low:.1} dB at Sensitivity 3");
    }

    #[test]
    fn the_attack_is_faster_than_the_release() {
        let mut c = Compressor::new(CompressorValues::DYNA, SR);
        c.set_knobs(1.0, 0.5, 0.5, 0.5);
        let burst = |c: &mut Compressor, amp: f64, ms: f64| {
            let n = (SR * ms / 1000.0) as usize;
            let mut peak = 0.0f64;
            for i in 0..n {
                peak = peak.max(c.process(amp * (TAU * 220.0 * i as f64 / SR).sin()).abs());
            }
            peak
        };
        // The first 5 ms of a loud note overshoot, then the gain falls to the limit.
        let first = burst(&mut c, 0.5, 5.0);
        burst(&mut c, 0.5, 300.0);
        let held = burst(&mut c, 0.5, 20.0);
        assert!(first > 1.5 * held, "{first:.3} V then {held:.3} V");
        // A quiet note right after is still pushed down; 600 ms later it is back.
        let early = burst(&mut c, 0.02, 20.0);
        burst(&mut c, 0.0, 600.0);
        let later = burst(&mut c, 0.02, 20.0);
        assert!(later > 1.5 * early, "{early:.4} V then {later:.4} V");
    }

    #[test]
    fn the_output_knob_moves_the_level_by_20_db_each_way() {
        let at = |level| {
            let mut c = Compressor::new(CompressorValues::DYNA, SR);
            c.set_knobs(0.0, level, 0.5, 0.5);
            (0..2_000)
                .map(|i| c.process(0.01 * (TAU * 220.0 * i as f64 / SR).sin()).abs())
                .fold(0.0, f64::max)
        };
        assert!((db(at(1.0) / at(0.5)) - 20.0).abs() < 1.0);
        assert!((db(at(0.0) / at(0.5)) + 20.0).abs() < 1.0);
    }

    #[test]
    fn a_hot_chord_rounds_at_the_top() {
        // The pair's tanh: 1 V peak is 50 mV at the pair, a little over 2 Vt, so it flattens.
        let mut c = Compressor::new(CompressorValues::DYNA, SR);
        c.set_knobs(0.0, 0.5, 0.5, 0.5);
        let out: Vec<f64> = (0..4_800)
            .map(|i| c.process(1.0 * (TAU * 220.0 * i as f64 / SR).sin()))
            .collect();
        let peak = out.iter().fold(0.0f64, |m, v| m.max(v.abs()));
        assert!(peak < 0.9, "peak {peak:.2} V");
    }

    #[test]
    fn the_cs2_attack_knob_lets_more_of_the_pluck_through() {
        let first_peak = |attack| {
            let mut c = Compressor::new(CompressorValues::CS2, SR);
            c.set_knobs(1.0, 0.5, 0.5, attack);
            (0..(SR * 0.02) as usize)
                .map(|i| c.process(0.5 * (TAU * 220.0 * i as f64 / SR).sin()).abs())
                .fold(0.0, f64::max)
        };
        // A loud note's first 20 ms, with the gain reduction coming sooner or later.
        let (fast, slow) = (first_peak(0.0), first_peak(1.0));
        assert!(slow > fast, "{fast:.3} V fast, {slow:.3} V slow");
    }

    #[test]
    fn the_cs2_tone_knob_moves_the_highs_and_not_the_lows() {
        let level = |tone, hz: f64| {
            let mut c = Compressor::new(CompressorValues::CS2, SR);
            c.set_knobs(0.0, 0.5, tone, 0.5);
            (0..9_600)
                .map(|i| c.process(0.01 * (TAU * hz * i as f64 / SR).sin()).abs())
                .skip(4_800)
                .fold(0.0, f64::max)
        };
        assert!(db(level(1.0, 8_000.0) / level(0.0, 8_000.0)) > 10.0);
        assert!(db(level(1.0, 100.0) / level(0.0, 100.0)).abs() < 1.0);
    }
}
