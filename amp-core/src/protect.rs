//! The last thing before the speakers: protects ears and converters, not part of the sound.
//!
//! One gain, from a peak follower on the output, holds it under the lower of two limits:
//!
//! - the **ceiling** ([`CEILING_DB`]), so a converter never clips;
//! - the **jump** limit: [`JUMP_DB`] above the loudest recent output. When the guitar itself
//!   gets louder the limit goes up with it, so a strum after soft playing passes; a preset or a
//!   knob that makes the same guitar much louder is held down, then let up at `RISE_DB_S`.
//!
//! Under both limits the samples are not touched. The gain falls on the very sample that would
//! go over, so there is no latency; that rounds off the first crest over a limit, and the
//! follower's hold keeps the next ones clean.
//!
//! A sample that is not a number mutes the output; the caller then resets the engine.

/// Highest level that comes out, in dBFS.
pub const CEILING_DB: f32 = -1.0;
/// How far the output may jump above the loudest recent one with the guitar as loud as before.
pub const JUMP_DB: f32 = 8.0;
/// How fast a jump is let up.
const RISE_DB_S: f32 = 6.0;
/// How fast the recent levels follow a guitar that is played louder.
const FOLLOW_DB_S: f32 = 100.0;
/// How fast the loudest recent levels are forgotten while playing.
const FORGET_DB_S: f32 = 1.0;
/// The same in the first [`LEARN_S`] of playing, which start from full scale.
const LEARN_DB_S: f32 = 20.0;
const LEARN_S: f32 = 2.0;
/// Output below this counts as silence: nothing is learnt, and jumps are measured from here.
const QUIET_DB: f32 = -36.0;
/// A guitar below this is only noise, even when a high-gain amp makes it loud.
const GUITAR_QUIET_DB: f32 = -50.0;
/// The followers hold a peak for longer than half a period of the lowest string, then fall.
const HOLD_S: f32 = 0.015;
const FALL_S: f32 = 0.15;
/// Fade back in after a fault.
const FADE_S: f32 = 0.1;
/// No chain gets here, whatever its knobs: the engine has diverged.
const ABSURD: f32 = 1e6;

fn db_to_gain(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

/// Peak follower: rises at once, holds, falls exponentially.
#[derive(Debug, Clone, Copy, Default)]
struct Follower {
    level: f32,
    held: u32,
}

impl Follower {
    fn next(&mut self, x: f32, hold: u32, fall: f32) -> f32 {
        if x >= self.level {
            self.level = x;
            self.held = hold;
        } else if self.held > 0 {
            self.held -= 1;
        } else {
            self.level = x + (self.level - x) * fall;
        }
        self.level
    }
}

#[derive(Debug, Clone)]
pub struct OutputGuard {
    guitar: Follower,
    out: Follower,
    /// The loudest recent guitar and output.
    recent_guitar: f32,
    recent_out: f32,
    /// Samples of playing still to learn from.
    learning: u32,
    /// Gain of the fade after a fault.
    fade: f32,
    // Per sample, for the sample rate.
    hold: u32,
    fall: f32,
    rise: f32,
    follow: f32,
    forget: f32,
    learn: f32,
    learn_samples: u32,
    fade_step: f32,
    // Gains of the constants above.
    ceiling: f32,
    jump: f32,
    quiet: f32,
    guitar_quiet: f32,
}

impl OutputGuard {
    pub fn new(sample_rate: f32) -> Self {
        let per_sample = |db_s: f32| db_to_gain(db_s / sample_rate);
        let mut guard = Self {
            guitar: Follower::default(),
            out: Follower::default(),
            recent_guitar: 1.0,
            recent_out: 1.0,
            learning: 0,
            fade: 1.0,
            hold: (HOLD_S * sample_rate) as u32,
            fall: (-1.0 / (FALL_S * sample_rate)).exp(),
            rise: per_sample(RISE_DB_S),
            follow: per_sample(FOLLOW_DB_S),
            forget: per_sample(-FORGET_DB_S),
            learn: per_sample(-LEARN_DB_S),
            learn_samples: (LEARN_S * sample_rate) as u32,
            fade_step: 1.0 / (FADE_S * sample_rate),
            ceiling: db_to_gain(CEILING_DB),
            jump: db_to_gain(JUMP_DB),
            quiet: db_to_gain(QUIET_DB),
            guitar_quiet: db_to_gain(GUITAR_QUIET_DB),
        };
        guard.reset();
        guard
    }

    /// Forget what was played: the next notes may be as loud as the ceiling.
    pub fn reset(&mut self) {
        self.guitar = Follower::default();
        self.out = Follower::default();
        self.recent_guitar = 1.0;
        self.recent_out = 1.0;
        self.learning = self.learn_samples;
        self.fade = 1.0;
    }

    /// Protect a block in place, both sides with the same gain. `guitar_peak` is the highest raw
    /// input of the same block. With `on` false only a fault is stopped. Real-time safe.
    pub fn process(
        &mut self,
        guitar_peak: f32,
        on: bool,
        left: &mut [f32],
        mut right: Option<&mut [f32]>,
    ) -> Guarded {
        let mut done = Guarded::default();
        let guitar_peak = if guitar_peak.is_finite() {
            guitar_peak
        } else {
            0.0
        };
        for (i, l) in left.iter_mut().enumerate() {
            let r = right.as_deref_mut().and_then(|r| r.get_mut(i));
            let level = l.abs().max(r.as_deref().map_or(0.0, |r| r.abs()));
            // `max` skips a NaN, so each side is checked.
            let sound = level < ABSURD && !l.is_nan() && !r.as_deref().is_some_and(|r| r.is_nan());
            if !sound {
                done.fault = true;
            }
            // Everything after a fault comes from a broken state, to the end of the block.
            if done.fault {
                self.fade = 0.0;
                *l = 0.0;
                if let Some(r) = r {
                    *r = 0.0;
                }
                continue;
            }
            let gain = self.gain(guitar_peak, level, on);
            done.held |= gain < 1.0;
            self.fade = (self.fade + self.fade_step).min(1.0);
            let gain = gain * self.fade;
            *l *= gain;
            if let Some(r) = r {
                *r *= gain;
            }
        }
        done
    }

    fn gain(&mut self, guitar: f32, out: f32, on: bool) -> f32 {
        let guitar = self.guitar.next(guitar, self.hold, self.fall);
        let out = self.out.next(out, self.hold, self.fall);
        // A louder guitar explains a louder output, as much as it is louder. Both levels then
        // follow, the output's no further than it really went.
        let louder = (guitar / self.recent_guitar).max(1.0);
        if louder > 1.0 {
            self.recent_guitar = (self.recent_guitar * self.follow).min(guitar);
        }
        if out > self.recent_out {
            let rise = if louder > 1.0 { self.follow } else { self.rise };
            self.recent_out = (self.recent_out * rise).min(out);
        } else if out > self.quiet && guitar > self.guitar_quiet {
            let forget = if self.learning > 0 {
                self.learning -= 1;
                self.learn
            } else {
                self.forget
            };
            self.recent_out = (self.recent_out * forget).max(out);
            self.recent_guitar = (self.recent_guitar * forget).max(guitar.min(self.recent_guitar));
        }
        let limit = (self.recent_out.max(self.quiet) * self.jump * louder).min(self.ceiling);
        if on && out > limit { limit / out } else { 1.0 }
    }
}

/// What [`OutputGuard::process`] did to a block.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Guarded {
    /// The output was held down.
    pub held: bool,
    /// The engine gave something that is not sound: reset it.
    pub fault: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    /// A 110 Hz note at `guitar` (dBFS) in and `out` (dBFS) out for `seconds`, in 64-sample
    /// blocks. Returns the output.
    fn play(guard: &mut OutputGuard, guitar: f32, out: f32, seconds: f32, on: bool) -> Vec<f32> {
        let mut y = note(out, seconds);
        for block in y.chunks_mut(64) {
            guard.process(db_to_gain(guitar), on, block, None);
        }
        y
    }

    fn note(db: f32, seconds: f32) -> Vec<f32> {
        (0..(seconds * SR) as usize)
            .map(|i| db_to_gain(db) * (i as f32 * 110.0 * std::f32::consts::TAU / SR).sin())
            .collect()
    }

    fn peak_db(x: &[f32]) -> f32 {
        20.0 * x.iter().fold(1e-9f32, |m, v| m.max(v.abs())).log10()
    }

    #[test]
    fn nothing_goes_over_the_ceiling() {
        let mut guard = OutputGuard::new(SR);
        let y = play(&mut guard, -10.0, 12.0, 1.0, true);
        assert!(peak_db(&y) <= CEILING_DB + 0.01, "{}", peak_db(&y));
        // Not quieter than it needs to be either.
        assert!(peak_db(&y[40_000..]) > CEILING_DB - 0.1);
    }

    #[test]
    fn under_the_limits_the_samples_are_untouched() {
        let mut guard = OutputGuard::new(SR);
        // From nothing, soft, a 25 dB harder strum, soft again, and a 7 dB louder preset.
        for (guitar, out) in [
            (-35.0, -28.0),
            (-10.0, -3.0),
            (-35.0, -28.0),
            (-35.0, -21.0),
        ] {
            assert_eq!(play(&mut guard, guitar, out, 2.0, true), note(out, 2.0));
        }
    }

    #[test]
    fn a_jump_the_guitar_did_not_make_is_held_then_let_up() {
        let mut guard = OutputGuard::new(SR);
        play(&mut guard, -12.0, -27.0, 3.0, true);
        // Silence in between does not make it forget.
        play(&mut guard, -90.0, -120.0, 5.0, true);
        let y = play(&mut guard, -12.0, -2.0, 4.0, true);
        let first = peak_db(&y[..2_400]);
        assert!((-21.0..-17.0).contains(&first), "{first}");
        assert!((peak_db(&y[144_000..]) + 2.0).abs() < 0.1);
    }

    #[test]
    fn off_passes_everything_but_a_fault() {
        let mut guard = OutputGuard::new(SR);
        play(&mut guard, -12.0, -30.0, 2.0, false);
        assert_eq!(
            play(&mut guard, -12.0, 9.0, 0.5, false),
            note(9.0, 0.5),
            "off must not touch the output"
        );
        for bad in [f32::NAN, f32::INFINITY, 1e20] {
            for on_the_right in [false, true] {
                let (mut l, mut r) = ([0.1f32; 64], [0.1f32; 64]);
                if on_the_right {
                    r[32] = bad;
                } else {
                    l[32] = bad;
                }
                let done = guard.process(0.1, false, &mut l, Some(&mut r));
                assert!(done.fault);
                assert!(l[32..].iter().chain(&r[32..]).all(|&v| v == 0.0));
                // Sound comes back with a fade, and in full.
                let mut next = [0.1f32; 9_600];
                assert!(!guard.process(0.1, false, &mut next, None).fault);
                assert!(next[0] < 0.001 && next[9_599] == 0.1);
            }
        }
    }

    #[test]
    fn both_sides_get_the_same_gain() {
        let mut guard = OutputGuard::new(SR);
        let mut l = note(6.0, 0.2);
        let mut r: Vec<f32> = l.iter().map(|v| v * 0.5).collect();
        assert!(guard.process(0.3, true, &mut l, Some(&mut r)).held);
        assert!(l.iter().zip(&r).all(|(l, r)| (l * 0.5 - r).abs() < 1e-6));
    }
}
