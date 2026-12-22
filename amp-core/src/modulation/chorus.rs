//! Chorus (reference: the CE-2): one bucket-brigade delay swept by a triangle, darkened by the
//! chip's filters. A triangle moves the delay at a steady speed, so the shifted voice sits a fixed
//! few cents above, then below, the note.

use super::{Knobs, triangle};
use crate::delay::{Line, OnePole};

/// Delay centre and the sweep at Depth 10, in ms.
const DELAY_MS: f32 = 7.0;
const SWEEP_MS: f32 = 3.5;
/// The most the sweep may bend the pitch (3% is about 50 cents). The pedal stops at 3.5 Hz; our
/// Rate goes on to 10 Hz, where the full sweep would bend it by more than two semitones.
const MAX_BEND: f32 = 0.03;
/// The chip's pre-filter, and the post-filter at Color 0 and 10.
const PRE_HZ: f32 = 9_000.0;
const POST_HZ: (f32, f32) = (2_500.0, 12_000.0);

#[derive(Debug, Clone, Default)]
pub(super) struct Chorus {
    sample_rate: f32,
    line: Line,
    pre: OnePole,
    post: OnePole,
}

impl Chorus {
    pub(super) fn resize(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate;
        self.line.resize((DELAY_MS + SWEEP_MS) * 1e-3 * sample_rate);
        self.pre.set(PRE_HZ, sample_rate);
    }

    pub(super) fn clear(&mut self) {
        self.line.clear();
        self.pre.reset();
        self.post.reset();
    }

    #[inline]
    pub(super) fn process(&mut self, x: f32, phase: f32, k: Knobs) -> f32 {
        // The triangle covers four times its peak in each turn.
        let sweep_ms = SWEEP_MS.min(1e3 * MAX_BEND / (4.0 * k.rate));
        let delay_ms = DELAY_MS + sweep_ms * k.depth * triangle(phase);
        self.post.set(
            POST_HZ.0 * (POST_HZ.1 / POST_HZ.0).powf(k.color),
            self.sample_rate,
        );
        let echo = self
            .line
            .process(self.pre.low(x), delay_ms * 1e-3 * self.sample_rate);
        self.post.low(echo)
    }
}
