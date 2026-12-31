//! Detune (reference: the Eventide harmonizers' micro-pitch patches): the main voice plus one a few
//! cents above and one below (in stereo, one on each side, as in those patches). Each shifted voice reads a delay line slightly faster or slower than
//! it is written; when it reaches the end of its range it jumps back. As in the harmonizers from
//! the H949 on, the jump is chosen by autocorrelation, so it lands on the same point of the wave:
//! a jump of a fixed length would cancel some notes at every splice and make them flutter.

use std::f32::consts::FRAC_1_SQRT_2;

use super::{Knobs, Place};
use crate::delay::Line;

/// The shift at Depth 10, and the voices' extra delay at Color 10.
pub const CENTS: f32 = 50.0;
const EXTRA_MS: f32 = 30.0;
/// Range of delays a voice slides along, in ms.
const RANGE_MS: (f32, f32) = (2.0, 28.0);
/// Shortest and longest jump: they hold a whole period of every note down to a low A.
const JUMP_MS: (f32, f32) = (6.0, 24.0);
/// The crossfade over the jump.
const FADE_MS: f32 = 8.0;
/// The comparison skips samples down to about this rate: a guitar cabinet has little above 4 kHz,
/// and a full-rate search would not fit in a small audio block.
const MATCH_HZ: f32 = 8_000.0;
/// Points compared at each candidate jump: about 10 ms, most of a period of the low E.
const MATCH_POINTS: usize = 80;
/// Room in the line for that stretch, in ms.
const MATCH_MS: f32 = 11.0;

#[derive(Debug, Clone, Copy, Default)]
struct Voice {
    /// Delay being read, and the one being left behind, in samples (Color's delay excluded).
    delay: f32,
    old: f32,
    /// Weight of `old`: 1 right after a jump, then down to 0.
    fade: f32,
}

#[derive(Debug, Clone, Default)]
pub(super) struct Detune {
    /// Samples per millisecond.
    ms: f32,
    line: Line,
    /// Up, down.
    voices: [Voice; 2],
}

impl Detune {
    pub(super) fn resize(&mut self, sample_rate: f32) {
        self.ms = sample_rate * 1e-3;
        self.line
            .resize((EXTRA_MS + RANGE_MS.1 + MATCH_MS) * self.ms);
        self.clear();
    }

    pub(super) fn clear(&mut self) {
        self.line.clear();
        // Apart from each other, so the two voices do not search in the same block.
        self.voices = [14.0, 8.0].map(|delay_ms| Voice {
            delay: delay_ms * self.ms,
            ..Default::default()
        });
    }

    #[inline]
    pub(super) fn process(&mut self, x: f32, side: Option<Place>, k: Knobs) -> f32 {
        let [up, down] = self.process_voices(x, k);
        match side {
            // Together the two voices are as loud as the main one.
            None => FRAC_1_SQRT_2 * (up + down),
            Some(Place::Left) => up,
            Some(Place::Right) => down,
        }
    }

    /// The two voices, up and down.
    #[inline]
    pub(super) fn process_voices(&mut self, x: f32, k: Knobs) -> [f32; 2] {
        let extra = EXTRA_MS * k.color * self.ms;
        let mut out = [0.0; 2];
        let voices = self.voices.iter_mut().zip([CENTS, -CENTS]);
        for ((voice, cents), out) in voices.zip(&mut out) {
            // Reading `ratio` times faster shortens the delay by `ratio - 1` every sample.
            let drift = 1.0 - (cents * k.depth / 1200.0).exp2();
            voice.delay += drift;
            voice.old += drift;
            let jump = if voice.delay < RANGE_MS.0 * self.ms {
                1.0
            } else if voice.delay > RANGE_MS.1 * self.ms {
                -1.0
            } else {
                0.0
            };
            if jump != 0.0 {
                voice.old = voice.delay;
                voice.delay += jump * best_jump(&self.line, extra + voice.delay, jump, self.ms);
                voice.fade = 1.0;
            }
            let mut y = self.line.tap(extra + voice.delay);
            if voice.fade > 0.0 {
                y += voice.fade * (self.line.tap(extra + voice.old) - y);
                voice.fade -= 1.0 / (FADE_MS * self.ms);
            }
            *out = y;
        }
        self.line.push(x);
        out
    }
}

/// The jump, in samples, after which the signal looks most like it does at `from`.
fn best_jump(line: &Line, from: f32, direction: f32, ms: f32) -> f32 {
    let step = ((ms * 1e3 / MATCH_HZ) as usize).max(1);
    let from = from as usize;
    let mut here = [0.0; MATCH_POINTS];
    for (i, v) in here.iter_mut().enumerate() {
        *v = line.at(from + i * step);
    }
    let likeness = |jump: usize| {
        let start = if direction > 0.0 {
            from + jump
        } else {
            from.saturating_sub(jump)
        };
        let (mut dot, mut energy) = (0.0, 1e-12);
        for (i, v) in here.iter().enumerate() {
            let there = line.at(start + i * step);
            dot += v * there;
            energy += there * there;
        }
        dot / f32::sqrt(energy)
    };
    let search = |jumps: std::ops::RangeInclusive<usize>, step: usize| {
        let mut best = (*jumps.start(), f32::MIN);
        for jump in jumps.step_by(step) {
            let score = likeness(jump);
            if score > best.1 {
                best = (jump, score);
            }
        }
        best.0
    };
    // Every `step` samples first, then closer around the best.
    let coarse = search((JUMP_MS.0 * ms) as usize..=(JUMP_MS.1 * ms) as usize, step);
    let fine = (step / 6).max(1);
    search(coarse - step + 1..=coarse + step - 1, fine) as f32
}
