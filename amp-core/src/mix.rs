//! Where parallel paths meet: each path's level and, on the way to Out, its place between left
//! and right.

use crate::smooth::Smoothed;

const SMOOTHING_MS: f32 = 20.0;

/// Range of a path's level, in dB.
pub const LEVEL_DB_RANGE: (f32, f32) = (-30.0, 6.0);

/// A path's level and pan. Pan is -1 (left) to 1 (right).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PathControls {
    pub level_db: f32,
    pub pan: f32,
}

impl Default for PathControls {
    fn default() -> Self {
        Self {
            level_db: 0.0,
            pan: 0.0,
        }
    }
}

/// Effect and dry gains of a delay or a reverb for `mix`, the effect's share of the sum: 0 is dry, 0.5 both at
/// unity, 1 the effect alone. The larger of the two always is at unity, so up to half the dry passes whole.
pub fn effect_gains(mix: f32) -> (f32, f32) {
    let m = mix.clamp(0.0, 1.0);
    ((m / (1.0 - m)).min(1.0), ((1.0 - m) / m).min(1.0))
}

/// The Mix that gives an effect `gain` over a whole dry signal. For sounds saved when Mix only
/// added the effect: they play as they did.
pub fn mix_for_gain(gain: f32) -> f32 {
    gain / (1.0 + gain)
}

/// Left and right gains for `pan`, at constant power: the centre is -3 dB each side, so a
/// path keeps its loudness as it moves.
pub fn pan_gains(pan: f32) -> (f32, f32) {
    let angle = (pan.clamp(-1.0, 1.0) + 1.0) * std::f32::consts::FRAC_PI_4;
    (angle.cos(), angle.sin())
}

/// Left and right gains for `pan` with nothing louder than it came in: the centre and each hard
/// side are at unity. For the paths of a Split, so that what it takes apart goes back together
/// as it was.
pub fn split_pan_gains(pan: f32) -> (f32, f32) {
    let (l, r) = pan_gains(pan);
    let centre = std::f32::consts::SQRT_2;
    ((l * centre).min(1.0), (r * centre).min(1.0))
}

/// Where a Split's path ends up for `pan`, when it starts from the side `from` (-1, 0 or 1): the
/// centre of the control leaves it there, and its travel reaches every place.
pub fn pan_from(from: f32, pan: f32) -> f32 {
    let travel = 1.0 + from.abs();
    (from + travel * pan).clamp(-1.0, 1.0)
}

/// One path's fader: its level and pan, smoothed.
pub struct Fader {
    /// Linear gains: the mono level, left, right.
    level: Smoothed,
    left: Smoothed,
    right: Smoothed,
}

impl Fader {
    pub fn new(sample_rate: f32) -> Self {
        let mut fader = Self {
            level: Smoothed::new(1.0, SMOOTHING_MS, sample_rate),
            left: Smoothed::new(1.0, SMOOTHING_MS, sample_rate),
            right: Smoothed::new(1.0, SMOOTHING_MS, sample_rate),
        };
        fader.set_controls(PathControls::default());
        fader.reset();
        fader
    }

    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        for s in [&mut self.level, &mut self.left, &mut self.right] {
            s.set_time(SMOOTHING_MS, sample_rate);
        }
    }

    /// Real-time safe. The centre leaves each side at unity, so one path in the middle comes
    /// out as it went in.
    pub fn set_controls(&mut self, controls: PathControls) {
        let (l, r) = pan_gains(controls.pan);
        let centre = std::f32::consts::SQRT_2;
        self.set_gains(controls.level_db, l * centre, r * centre);
    }

    /// [`Fader::set_controls`] for a path that comes from a Split's side `from`.
    pub fn set_split_controls(&mut self, controls: PathControls, from: f32) {
        let (l, r) = split_pan_gains(pan_from(from, controls.pan));
        self.set_gains(controls.level_db, l, r);
    }

    fn set_gains(&mut self, level_db: f32, left: f32, right: f32) {
        let (lo, hi) = LEVEL_DB_RANGE;
        let gain = 10f32.powf(level_db.clamp(lo, hi) / 20.0);
        self.level.set_target(gain);
        self.left.set_target(gain * left);
        self.right.set_target(gain * right);
    }

    pub fn reset(&mut self) {
        for s in [&mut self.level, &mut self.left, &mut self.right] {
            s.snap();
        }
    }

    /// Add `path` at its level into `into` (a merge before the end, in mono).
    pub fn add_mono(&mut self, path: &[f32], into: &mut [f32]) {
        for (o, &x) in into.iter_mut().zip(path) {
            *o += x * self.level.next_value();
        }
    }

    /// Add `path` at its level and pan into `left` and `right`.
    pub fn add_stereo(&mut self, path: &[f32], left: &mut [f32], right: &mut [f32]) {
        for ((l, r), &x) in left.iter_mut().zip(right.iter_mut()).zip(path) {
            *l += x * self.left.next_value();
            *r += x * self.right.next_value();
        }
    }

    /// Add `path` into a mono `into`: the average of the two sides it would have.
    pub fn add_folded(&mut self, path: &[f32], into: &mut [f32]) {
        for (o, &x) in into.iter_mut().zip(path) {
            *o += x * 0.5 * (self.left.next_value() + self.right.next_value());
        }
    }

    /// Put the stereo path `left` and `right` at its level and pan, in place.
    pub fn place(&mut self, left: &mut [f32], right: &mut [f32]) {
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            *l *= self.left.next_value();
            *r *= self.right.next_value();
        }
    }

    /// Add the stereo path `from` into `into`, at its level and with its balance set by the pan.
    pub fn add_pair(&mut self, from: [&[f32]; 2], into: [&mut [f32]; 2]) {
        let [left, right] = into;
        let sides = left.iter_mut().zip(right.iter_mut());
        for ((l, r), (&x, &y)) in sides.zip(from[0].iter().zip(from[1])) {
            *l += x * self.left.next_value();
            *r += y * self.right.next_value();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mix_is_the_effects_share_and_old_gains_keep_their_place() {
        for (mix, want) in [(0.0, (0.0, 1.0)), (0.5, (1.0, 1.0)), (1.0, (1.0, 0.0))] {
            assert_eq!(effect_gains(mix), want);
        }
        for i in 0..=20 {
            let m = i as f32 / 20.0;
            let (wet, dry) = effect_gains(m);
            assert!((wet / (wet + dry) - m).abs() < 1e-6);
            let (wet, dry) = effect_gains(mix_for_gain(m));
            assert!((wet - m).abs() < 1e-6 && dry == 1.0);
        }
    }

    #[test]
    fn the_centre_is_unity_and_the_sides_are_one_channel() {
        let mut fader = Fader::new(48_000.0);
        let x = [0.5f32; 64];
        let (mut l, mut r) = ([0.0f32; 64], [0.0f32; 64]);
        fader.add_stereo(&x, &mut l, &mut r);
        assert!((l[63] - 0.5).abs() < 1e-5 && (r[63] - 0.5).abs() < 1e-5);

        fader.set_controls(PathControls {
            level_db: 0.0,
            pan: -1.0,
        });
        fader.reset();
        let (mut l, mut r) = ([0.0f32; 64], [0.0f32; 64]);
        fader.add_stereo(&x, &mut l, &mut r);
        assert!(r[63].abs() < 1e-5);
        assert!((l[63] - 0.5 * std::f32::consts::SQRT_2).abs() < 1e-4);
    }

    #[test]
    fn a_splits_paths_start_at_their_side_and_reach_every_place() {
        for from in [-1.0, 0.0, 1.0] {
            assert_eq!(pan_from(from, 0.0), from);
        }
        assert_eq!(
            [1.0, 0.5, 0.0, -0.5, -1.0].map(|p| pan_from(1.0, p)),
            [1.0, 1.0, 1.0, 0.0, -1.0]
        );
        assert_eq!(pan_from(0.0, 0.3), 0.3);
        for (pan, l, r) in [(-1.0, 1.0, 0.0), (0.0, 1.0, 1.0), (1.0, 0.0, 1.0)] {
            let (a, b) = split_pan_gains(pan);
            assert!(
                (a - l).abs() < 1e-6 && (b - r).abs() < 1e-6,
                "{pan}: {a} {b}"
            );
        }
    }

    #[test]
    fn level_scales_a_mono_merge() {
        let mut fader = Fader::new(48_000.0);
        fader.set_controls(PathControls {
            level_db: -6.0,
            pan: 0.7,
        });
        fader.reset();
        let mut into = [0.0f32; 8];
        fader.add_mono(&[1.0; 8], &mut into);
        assert!((into[7] - 0.501).abs() < 1e-3, "{}", into[7]);
    }
}
