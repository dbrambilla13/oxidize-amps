//! The compressor pedals (references: the MXR Dyna Comp, the Ross Compressor and the Boss CS-2):
//! one circuit, a transconductance amplifier (OTA) in a feedback loop, with each pedal's values.
//!
//! ```text
//!  in ── divider ── OTA (gain ∝ bias) ──┬── phase splitter ── Output
//!                     ▲ bias            │
//!        27k + Sensitivity ── C ◄── two transistors that empty C
//!                             ▲         when the output passes the threshold
//!                             └── R from the supply, which fills it slowly
//! ```
//!
//! At rest the capacitor is full and the gain is at its highest, so quiet notes and tails come
//! up. When either half of the output passes the transistors' 0.6 V they empty the capacitor in
//! a few milliseconds, and it refills through R, in a second or more. The first instant of a
//! note after a pause meets the full gain and clips on the supply: the pedal's click.
//!
//! The threshold is fixed. Sensitivity (or Sustain) is a resistor in series with the bias
//! current, so it sets the gain below the threshold: low it only limits the peaks, high it
//! brings everything up to the same ceiling.

/// Thermal voltage at room temperature.
const VT: f64 = 0.02585;
/// Resistor and pot in series with the bias current: 27k and 500k linear.
const R_BIAS: f64 = 27e3;
const POT_BIAS: f64 = 500e3;
/// Peak output at which the detector starts to act: about 1 V peak to peak.
const THRESHOLD: f64 = 0.5;
/// Peak swing of the phase splitter: two equal resistors around a transistor share 9 V.
const RAIL: f64 = 2.25;
/// Guitar volts to the OTA's inputs; set by the Dyna Comp's 0.2% distortion at -20 dBV.
const DIVIDER: f64 = 0.055;

/// What differs between the pedals.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CompressorValues {
    /// Gain with the capacitor full and Sensitivity at 10, and how far the detector can pull it
    /// down, dB.
    pub range_db: f64,
    /// Time to empty the capacitor on a loud note, seconds.
    pub attack_s: f64,
    /// Time constant that refills it with Attack at 0 and 10, seconds (equal without that knob).
    pub release_s: (f64, f64),
    /// Output gain at noon: as loud as the bypassed pedal on the test DI.
    pub level: f64,
}

impl CompressorValues {
    /// Reference: MXR Dyna Comp. 36 dB and 5 ms are the maker's figures; 150k and 10 µF refill.
    pub const DYNA: Self = Self {
        range_db: 36.0,
        attack_s: 0.005,
        release_s: (1.5, 1.5),
        level: 0.8,
    };

    /// Reference: Ross Compressor. Its parts list is the Dyna Comp's with the two bias resistors
    /// split and filtered (less supply noise, which the model does not have) and 220 pF across
    /// the input (above the audio band): the same sound.
    pub const ROSS: Self = Self::DYNA;

    /// Reference: Boss CS-2, the same detector around another OTA. 38 dB is the maker's figure.
    /// Attack is the refill resistor: turned up, the gain is back before the next note, whose
    /// pick attack is clearer. Its range is that of the same control added to a Ross (160k to 10k).
    pub const CS2: Self = Self {
        range_db: 38.0,
        release_s: (1.6, 0.1),
        level: 0.59,
        ..Self::DYNA
    };
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Compressor {
    v: CompressorValues,
    sample_rate: f64,
    /// Per-sample steps of the capacitor.
    attack: f64,
    release: f64,
    /// The gain with the capacitor full, set by Sensitivity.
    max_gain: f64,
    level: f64,
    /// The bias the capacitor allows, from `floor` to 1 (full).
    charge: f64,
    floor: f64,
}

impl Compressor {
    pub fn new(values: CompressorValues, sample_rate: f64) -> Self {
        let mut c = Self {
            v: values,
            sample_rate,
            attack: 0.0,
            release: 0.0,
            max_gain: 1.0,
            level: 1.0,
            charge: 1.0,
            floor: 0.0,
        };
        c.set_sample_rate(sample_rate);
        c
    }

    pub fn set_values(&mut self, values: CompressorValues) {
        self.v = values;
        self.set_sample_rate(self.sample_rate);
        self.reset();
    }

    pub fn set_sample_rate(&mut self, sample_rate: f64) {
        self.sample_rate = sample_rate;
        self.attack = 1.0 / (self.v.attack_s * sample_rate);
        self.floor = 10f64.powf(-self.v.range_db / 20.0);
        self.set_knobs(0.5, 0.5, 0.5);
    }

    pub fn reset(&mut self) {
        self.charge = 1.0;
    }

    /// The knobs, `0.0..=1.0`. Cheap: call it every few samples.
    pub fn set_knobs(&mut self, sensitivity: f64, level: f64, attack: f64) {
        let v = &self.v;
        let pot = POT_BIAS * (1.0 - sensitivity.clamp(0.0, 1.0));
        self.max_gain = 10f64.powf(v.range_db / 20.0) * R_BIAS / (R_BIAS + pot);
        // An audio pot: silent at 0, a tenth of its top at noon.
        let audio = |k: f64| (100f64.powf(k.clamp(0.0, 1.0)) - 1.0) / 99.0;
        self.level = v.level * audio(level) / audio(0.5);
        let (slow, fast) = v.release_s;
        let release_s = slow * (fast / slow).powf(attack.clamp(0.0, 1.0));
        self.release = 1.0 / (release_s * self.sample_rate);
    }

    /// Process one sample, in volts.
    #[inline]
    pub fn process(&mut self, vin: f64) -> f64 {
        // The OTA's differential pair, scaled to a small-signal gain of 1.
        let pair = (vin * DIVIDER / (2.0 * VT)).tanh() * (2.0 * VT / DIVIDER);
        let out = (pair * self.max_gain * self.charge).clamp(-RAIL, RAIL);
        let over = ((out.abs() - THRESHOLD) / THRESHOLD).clamp(0.0, 1.0);
        self.charge += self.release * (1.0 - self.charge) - self.attack * over;
        self.charge = self.charge.max(self.floor);
        out * self.level
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::TAU;

    const SR: f64 = 192_000.0;

    fn sine(c: &mut Compressor, volts: f64, seconds: f64) -> Vec<f64> {
        (0..(SR * seconds) as usize)
            .map(|i| c.process(volts * (TAU * 220.0 * i as f64 / SR).sin()))
            .collect()
    }

    fn peak(x: &[f64]) -> f64 {
        x.iter().fold(0.0, |m, v| m.max(v.abs()))
    }

    fn db(x: f64) -> f64 {
        20.0 * x.log10()
    }

    fn with(values: CompressorValues, sensitivity: f64, attack: f64) -> Compressor {
        let mut c = Compressor::new(values, SR);
        c.set_knobs(sensitivity, 0.5, attack);
        c
    }

    /// Settled gain in dB, without the Output stage.
    fn gain(values: CompressorValues, sensitivity: f64, volts: f64) -> f64 {
        let out = sine(&mut with(values, sensitivity, 0.5), volts, 2.0);
        db(peak(&out[out.len() / 2..]) / volts / values.level)
    }

    #[test]
    fn loud_notes_meet_one_ceiling_and_quiet_ones_come_up() {
        let v = CompressorValues::DYNA;
        // 20 dB more in, about the same out.
        let span = 20.0 + gain(v, 1.0, 0.3) - gain(v, 1.0, 0.03);
        assert!(span.abs() < 1.5, "{span:.1} dB");
        // Below the threshold the gain is the maker's 36 dB.
        let quiet = gain(v, 1.0, 0.002);
        assert!((quiet - 36.0).abs() < 0.5, "{quiet:.1} dB");
    }

    #[test]
    fn sensitivity_adds_gain_below_the_threshold_and_not_above() {
        let v = CompressorValues::DYNA;
        let at = |volts| gain(v, 1.0, volts) - gain(v, 0.0, volts);
        // 527k to 27k in series with the bias current: 25.8 dB.
        assert!((at(0.002) - 25.8).abs() < 0.5, "{:.1} dB", at(0.002));
        assert!(at(0.5).abs() < 1.0, "{:.1} dB", at(0.5));
    }

    #[test]
    fn a_loud_note_is_caught_in_milliseconds_and_let_go_in_a_second() {
        let mut c = with(CompressorValues::DYNA, 1.0, 0.5);
        let full = c.max_gain * c.charge;
        let note = sine(&mut c, 0.3, 0.5);
        let ms = |a: f64, b: f64| &note[(SR * a / 1e3) as usize..(SR * b / 1e3) as usize];
        let held = peak(ms(400.0, 500.0));
        assert!(peak(ms(0.0, 5.0)) > 2.0 * held);
        assert!(peak(ms(25.0, 50.0)) < 1.2 * held);
        // The maker states a release of 1 s; the refill is 63% there after 1.5 s.
        sine(&mut c, 0.0, 0.1);
        assert!(c.max_gain * c.charge < 0.2 * full);
        sine(&mut c, 0.0, 2.0);
        assert!(c.max_gain * c.charge > 0.6 * full);
    }

    #[test]
    fn the_cs2_attack_knob_brings_the_next_pick_attack_back() {
        // Two loud notes 250 ms apart: how far the second one's first instant stands out.
        let second = |attack| {
            let mut c = with(CompressorValues::CS2, 0.5, attack);
            sine(&mut c, 0.3, 0.5);
            sine(&mut c, 0.0, 0.25);
            let note = sine(&mut c, 0.3, 0.3);
            db(peak(&note[..(SR * 0.01) as usize]) / peak(&note[note.len() / 2..]))
        };
        let (down, up) = (second(0.0), second(1.0));
        assert!(up > down + 3.0, "{down:.1} dB down, {up:.1} dB up");
    }

    #[test]
    fn distortion_matches_the_makers_figure() {
        // 0.2% at -20 dBV: a sine through the pair, third harmonic over fundamental.
        let out = sine(&mut with(CompressorValues::DYNA, 0.5, 0.5), 0.1414, 4.0);
        let tail = &out[out.len() - (SR / 5.0) as usize..];
        let h = |n: f64| {
            let (s, c) = tail.iter().enumerate().fold((0.0, 0.0), |(s, c), (i, v)| {
                let p = TAU * 220.0 * n * i as f64 / SR;
                (s + v * p.sin(), c + v * p.cos())
            });
            f64::hypot(s, c)
        };
        let thd = 100.0 * h(3.0) / h(1.0);
        assert!((0.1..0.4).contains(&thd), "{thd:.2}%");
    }

    #[test]
    fn output_is_silent_at_0_and_stays_finite_on_hard_input() {
        let mut c = Compressor::new(CompressorValues::DYNA, SR);
        c.set_knobs(1.0, 0.0, 0.5);
        assert_eq!(peak(&sine(&mut c, 0.3, 0.1)), 0.0);
        c.set_knobs(1.0, 1.0, 0.5);
        assert!(sine(&mut c, 50.0, 0.1).iter().all(|v| v.is_finite()));
    }
}
