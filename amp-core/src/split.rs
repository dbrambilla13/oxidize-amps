//! The Split block: one signal taken apart into two, for two paths of the chain. By side, a mono
//! signal goes to both and a stereo one is separated; by frequency, the lows go left and the highs
//! right. Each has its level, before whatever the path holds.
//!
//! The crossover is a fourth-order Linkwitz-Riley (two Butterworth filters in a row on each side):
//! the two bands are in phase and sum flat.

use crate::Smoothed;
use crate::filters::Svf;
use crate::mix::LEVEL_DB_RANGE;

pub const CROSSOVER_HZ_RANGE: (f32, f32) = (60.0, 6_000.0);
pub const DEFAULT_CROSSOVER_HZ: f32 = 500.0;

const SMOOTH_MS: f32 = 20.0;
/// Coefficients follow the smoothed frequency every this many samples.
const UPDATE_EVERY: u32 = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SplitMode {
    /// The left and the right side.
    #[default]
    Sides,
    /// The lows and the highs.
    Frequency,
}

impl SplitMode {
    /// Where a path goes back, -1 left to 1 right, before its pan: to its side, or to the centre.
    pub fn home(self, right: bool) -> f32 {
        match (self, right) {
            (SplitMode::Frequency, _) => 0.0,
            (SplitMode::Sides, false) => -1.0,
            (SplitMode::Sides, true) => 1.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SplitControls {
    pub mode: SplitMode,
    pub crossover_hz: f32,
    /// Levels in dB, over [`LEVEL_DB_RANGE`].
    pub left_db: f32,
    pub right_db: f32,
}

impl Default for SplitControls {
    fn default() -> Self {
        Self {
            mode: SplitMode::Sides,
            crossover_hz: DEFAULT_CROSSOVER_HZ,
            left_db: 0.0,
            right_db: 0.0,
        }
    }
}

pub struct Splitter {
    sample_rate: f32,
    controls: SplitControls,
    low: [Svf; 2],
    high: [Svf; 2],
    hz: Smoothed,
    /// 0 by side, 1 by frequency: a crossfade, so that a change of mode does not click.
    bands: Smoothed,
    left: Smoothed,
    right: Smoothed,
    /// How much of the left path goes back to the right side too ([`Splitter::rejoin`]).
    centre: Smoothed,
    clock: u32,
}

impl Splitter {
    pub fn new(sample_rate: f32) -> Self {
        let smoothed = |v| Smoothed::new(v, SMOOTH_MS, sample_rate);
        let mut s = Self {
            sample_rate,
            controls: SplitControls::default(),
            low: Default::default(),
            high: Default::default(),
            hz: smoothed(DEFAULT_CROSSOVER_HZ),
            bands: smoothed(0.0),
            left: smoothed(1.0),
            right: smoothed(1.0),
            centre: smoothed(0.0),
            clock: 0,
        };
        s.tune();
        s
    }

    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate;
        for s in self.smoothers() {
            s.set_time(SMOOTH_MS, sample_rate);
        }
        self.tune();
    }

    pub fn controls(&self) -> SplitControls {
        self.controls
    }

    /// Real-time safe.
    pub fn set_controls(&mut self, controls: SplitControls) {
        self.controls = controls;
        let (lo, hi) = CROSSOVER_HZ_RANGE;
        self.hz.set_target(controls.crossover_hz.clamp(lo, hi));
        let bands = f32::from(u8::from(controls.mode == SplitMode::Frequency));
        self.bands.set_target(bands);
        self.centre.set_target(bands);
        let gain = |db: f32| 10f32.powf(db.clamp(LEVEL_DB_RANGE.0, LEVEL_DB_RANGE.1) / 20.0);
        self.left.set_target(gain(controls.left_db));
        self.right.set_target(gain(controls.right_db));
    }

    /// Clear all state. Real-time safe.
    pub fn reset(&mut self) {
        for s in self.smoothers() {
            s.snap();
        }
        for f in self.low.iter_mut().chain(&mut self.high) {
            f.reset();
        }
        self.clock = 0;
        self.tune();
    }

    fn smoothers(&mut self) -> [&mut Smoothed; 5] {
        [
            &mut self.hz,
            &mut self.bands,
            &mut self.left,
            &mut self.right,
            &mut self.centre,
        ]
    }

    fn tune(&mut self) {
        for f in self.low.iter_mut().chain(&mut self.high) {
            f.set(self.hz.current(), self.sample_rate);
        }
    }

    /// Take `left` and `right` (the same signal twice for a mono one) apart into the two paths,
    /// in place. Real-time safe.
    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            self.hz.next_value();
            self.clock += 1;
            if self.clock >= UPDATE_EVERY {
                self.clock = 0;
                self.tune();
            }
            let x = 0.5 * (*l + *r);
            let low = self.low.iter_mut().fold(x, |x, f| f.process(x).0);
            let high = self.high.iter_mut().fold(x, |x, f| f.process(x).1);
            let bands = self.bands.next_value();
            *l = (*l + bands * (low - *l)) * self.left.next_value();
            *r = (*r + bands * (high - *r)) * self.right.next_value();
        }
    }

    /// Where the paths meet again, before the right one is added: the left path alone, as a
    /// stereo signal. It stays on its side, or goes to the centre in frequency mode.
    pub fn rejoin(&mut self, left: &[f32], right: &mut [f32]) {
        for (&l, r) in left.iter().zip(right.iter_mut()) {
            *r = l * self.centre.next_value();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    fn sine(hz: f32) -> Vec<f32> {
        (0..24_000)
            .map(|i| (std::f32::consts::TAU * hz * i as f32 / SR).sin())
            .collect()
    }

    fn run(controls: SplitControls, x: &[f32]) -> (Vec<f32>, Vec<f32>) {
        let mut s = Splitter::new(SR);
        s.set_controls(controls);
        s.reset();
        let (mut l, mut r) = (x.to_vec(), x.to_vec());
        for (l, r) in l.chunks_mut(64).zip(r.chunks_mut(64)) {
            s.process(l, r);
        }
        (l, r)
    }

    fn rms(x: &[f32]) -> f32 {
        let tail = &x[12_000..];
        (tail.iter().map(|v| v * v).sum::<f32>() / tail.len() as f32).sqrt()
    }

    #[test]
    fn by_side_only_the_levels_act() {
        let x = sine(300.0);
        let (l, r) = run(SplitControls::default(), &x);
        assert_eq!((&l, &r), (&x, &x));
        let c = SplitControls {
            right_db: -6.0,
            ..SplitControls::default()
        };
        let (l, r) = run(c, &x);
        assert_eq!(l, x);
        assert!((rms(&r) / rms(&x) - 0.501).abs() < 1e-3);
    }

    #[test]
    fn by_frequency_the_bands_part_and_sum_flat() {
        let c = SplitControls {
            mode: SplitMode::Frequency,
            ..SplitControls::default()
        };
        for (hz, low, high) in [(60.0, 1.0, 0.0), (500.0, 0.5, 0.5), (5_000.0, 0.0, 1.0)] {
            let x = sine(hz);
            let (l, r) = run(c, &x);
            let level = rms(&x);
            assert!((rms(&l) / level - low).abs() < 0.02, "{hz}: {}", rms(&l));
            assert!((rms(&r) / level - high).abs() < 0.02, "{hz}: {}", rms(&r));
            let sum: Vec<f32> = l.iter().zip(&r).map(|(a, b)| a + b).collect();
            assert!((rms(&sum) / level - 1.0).abs() < 0.01, "{hz}");
        }
    }
}
