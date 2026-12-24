//! The Out block's filters: a high-pass and a low-pass, 12 dB per octave (Butterworth), each
//! off by default and with its own frequency. They trim what a miked cabinet would not carry,
//! after the cabinet IR.
//!
//! State-variable filters in the topology-preserving form: they stay stable and quiet while the
//! frequency moves, so the knobs can be turned while playing.

use std::f32::consts::PI;

use crate::Smoothed;

pub const HIGH_PASS_HZ_RANGE: (f32, f32) = (20.0, 400.0);
pub const DEFAULT_HIGH_PASS_HZ: f32 = 80.0;
pub const LOW_PASS_HZ_RANGE: (f32, f32) = (2_000.0, 20_000.0);
pub const DEFAULT_LOW_PASS_HZ: f32 = 8_000.0;

/// Butterworth: flat to the corner, -3 dB there.
const Q: f32 = std::f32::consts::FRAC_1_SQRT_2;
/// Time for a frequency change, and for the on/off crossfade.
const SMOOTH_MS: f32 = 20.0;
/// Coefficients follow the smoothed frequency every this many samples.
const UPDATE_EVERY: u32 = 16;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FilterControls {
    pub high_pass: bool,
    pub high_pass_hz: f32,
    pub low_pass: bool,
    pub low_pass_hz: f32,
}

impl Default for FilterControls {
    fn default() -> Self {
        Self {
            high_pass: false,
            high_pass_hz: DEFAULT_HIGH_PASS_HZ,
            low_pass: false,
            low_pass_hz: DEFAULT_LOW_PASS_HZ,
        }
    }
}

impl FilterControls {
    pub fn clamped(self) -> Self {
        Self {
            high_pass_hz: self
                .high_pass_hz
                .clamp(HIGH_PASS_HZ_RANGE.0, HIGH_PASS_HZ_RANGE.1),
            low_pass_hz: self
                .low_pass_hz
                .clamp(LOW_PASS_HZ_RANGE.0, LOW_PASS_HZ_RANGE.1),
            ..self
        }
    }
}

/// One state-variable filter section.
#[derive(Debug, Clone, Default)]
pub(crate) struct Svf {
    g: f32,
    k: f32,
    s1: f32,
    s2: f32,
}

impl Svf {
    pub(crate) fn set(&mut self, hz: f32, sample_rate: f32) {
        // Keep the corner under Nyquist at any sample rate.
        let hz = hz.min(sample_rate * 0.45);
        self.g = (PI * hz / sample_rate).tan();
        self.k = 1.0 / Q;
    }

    /// (low-pass, high-pass) outputs for `x`.
    pub(crate) fn process(&mut self, x: f32) -> (f32, f32) {
        let Self { g, k, s1, s2 } = *self;
        let hp = (x - (k + g) * s1 - s2) / (1.0 + g * (g + k));
        let bp = g * hp + s1;
        let lp = g * bp + s2;
        self.s1 = g * hp + bp;
        self.s2 = g * bp + lp;
        (lp, hp)
    }

    pub(crate) fn reset(&mut self) {
        self.s1 = 0.0;
        self.s2 = 0.0;
    }
}

#[derive(Debug, Clone)]
pub struct OutFilters {
    sample_rate: f32,
    controls: FilterControls,
    high: Svf,
    low: Svf,
    high_hz: Smoothed,
    low_hz: Smoothed,
    /// 0 off, 1 on: crossfades so a switch does not click.
    high_mix: Smoothed,
    low_mix: Smoothed,
    clock: u32,
}

impl OutFilters {
    pub fn new(sample_rate: f32) -> Self {
        let c = FilterControls::default();
        let mut f = Self {
            sample_rate,
            controls: c,
            high: Svf::default(),
            low: Svf::default(),
            high_hz: Smoothed::new(c.high_pass_hz, SMOOTH_MS, sample_rate),
            low_hz: Smoothed::new(c.low_pass_hz, SMOOTH_MS, sample_rate),
            high_mix: Smoothed::new(0.0, SMOOTH_MS, sample_rate),
            low_mix: Smoothed::new(0.0, SMOOTH_MS, sample_rate),
            clock: 0,
        };
        f.high.set(c.high_pass_hz, sample_rate);
        f.low.set(c.low_pass_hz, sample_rate);
        f
    }

    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate;
        for s in [
            &mut self.high_hz,
            &mut self.low_hz,
            &mut self.high_mix,
            &mut self.low_mix,
        ] {
            s.set_time(SMOOTH_MS, sample_rate);
        }
        self.high.set(self.high_hz.target(), sample_rate);
        self.low.set(self.low_hz.target(), sample_rate);
    }

    pub fn set_controls(&mut self, controls: FilterControls) {
        let c = controls.clamped();
        self.controls = c;
        self.high_hz.set_target(c.high_pass_hz);
        self.low_hz.set_target(c.low_pass_hz);
        self.high_mix
            .set_target(if c.high_pass { 1.0 } else { 0.0 });
        self.low_mix.set_target(if c.low_pass { 1.0 } else { 0.0 });
    }

    pub fn controls(&self) -> FilterControls {
        self.controls
    }

    pub fn reset(&mut self) {
        for s in [
            &mut self.high_hz,
            &mut self.low_hz,
            &mut self.high_mix,
            &mut self.low_mix,
        ] {
            s.snap();
        }
        self.high.set(self.high_hz.target(), self.sample_rate);
        self.low.set(self.low_hz.target(), self.sample_rate);
        self.high.reset();
        self.low.reset();
    }

    /// Process a block in place. Real-time safe.
    pub fn process(&mut self, block: &mut [f32]) {
        for sample in block.iter_mut() {
            let high_hz = self.high_hz.next_value();
            let low_hz = self.low_hz.next_value();
            self.clock += 1;
            if self.clock >= UPDATE_EVERY {
                self.clock = 0;
                self.high.set(high_hz, self.sample_rate);
                self.low.set(low_hz, self.sample_rate);
            }
            let (hm, lm) = (self.high_mix.next_value(), self.low_mix.next_value());
            let mut x = *sample;
            // Both sections always run, so switching one on finds it settled.
            let (_, hp) = self.high.process(x);
            x += hm * (hp - x);
            let (lp, _) = self.low.process(x);
            x += lm * (lp - x);
            *sample = x;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    /// Steady-state gain of `f` at `hz`, in dB.
    fn gain_db(f: &mut OutFilters, hz: f32) -> f32 {
        let n = 48_000;
        let mut x: Vec<f32> = (0..n)
            .map(|i| (i as f32 * hz * std::f32::consts::TAU / SR).sin())
            .collect();
        f.process(&mut x);
        let peak = x[n / 2..].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        20.0 * peak.log10()
    }

    fn filters(controls: FilterControls) -> OutFilters {
        let mut f = OutFilters::new(SR);
        f.set_controls(controls);
        f.reset();
        f
    }

    #[test]
    fn off_by_default_and_flat() {
        let mut f = filters(FilterControls::default());
        for hz in [30.0, 1_000.0, 15_000.0] {
            assert!(gain_db(&mut f, hz).abs() < 0.05, "{hz} Hz");
        }
    }

    #[test]
    fn corners_are_3_db_down_and_fall_12_db_an_octave() {
        let mut f = filters(FilterControls {
            high_pass: true,
            low_pass: true,
            ..FilterControls::default()
        });
        assert!((gain_db(&mut f, 1_000.0)).abs() < 0.2);
        let at_hp = gain_db(&mut f, DEFAULT_HIGH_PASS_HZ);
        assert!((at_hp + 3.0).abs() < 0.3, "{at_hp}");
        let below = gain_db(&mut f, DEFAULT_HIGH_PASS_HZ / 4.0);
        assert!(below < -22.0, "{below}");
        let at_lp = gain_db(&mut f, DEFAULT_LOW_PASS_HZ);
        assert!((at_lp + 3.0).abs() < 0.5, "{at_lp}");
        let above = gain_db(&mut f, DEFAULT_LOW_PASS_HZ * 2.0);
        assert!(above < -10.0, "{above}");
    }

    #[test]
    fn frequencies_are_clamped() {
        let c = FilterControls {
            high_pass_hz: 1.0,
            low_pass_hz: 1e6,
            ..FilterControls::default()
        }
        .clamped();
        assert_eq!(c.high_pass_hz, HIGH_PASS_HZ_RANGE.0);
        assert_eq!(c.low_pass_hz, LOW_PASS_HZ_RANGE.1);
    }
}
