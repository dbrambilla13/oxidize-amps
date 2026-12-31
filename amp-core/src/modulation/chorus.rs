//! Chorus (reference: the CE-2 and the CE-3): one bucket-brigade chip swept by a triangle, between
//! two third-order low-passes. A triangle moves the delay at a steady speed, so the shifted voice
//! sits a fixed few cents above, then below, the note.
//!
//! The filters are those of the CE-2's drawing. The delay is measured on a CE-3 with Depth full
//! (EGFxSet recordings against their dry take): a triangle between 4.3 and 6.6 ms.

use super::{Knobs, triangle};
use crate::bbd::{Bbd, LowPass};

/// A 1024-stage chip holds 512 samples.
const SAMPLES: usize = 512;
const IN_HZ: f64 = 6_600.0;
const OUT_HZ: f64 = 6_900.0;
/// Delay centre, and the sweep at Depth 10: twice the pedal's, which is at 5.
const DELAY_MS: f32 = 5.4;
const SWEEP_MS: f32 = 2.3;
/// The most the sweep may bend the pitch (3% is about 50 cents). The pedal stops at 3.5 Hz; our
/// Rate goes on to 10 Hz, where the full sweep would bend it by more than a semitone.
const MAX_BEND: f32 = 0.03;

#[derive(Debug, Clone)]
pub(super) struct Chorus {
    sample_rate: f32,
    chip: Bbd,
}

impl Chorus {
    pub(super) fn new(sample_rate: f32) -> Self {
        let (input, output) = (LowPass::Third(IN_HZ), LowPass::Third(OUT_HZ));
        Self {
            sample_rate,
            chip: Bbd::new(SAMPLES, input, output, sample_rate),
        }
    }

    pub(super) fn clear(&mut self) {
        self.chip.clear();
    }

    #[inline]
    pub(super) fn process(&mut self, x: f32, phase: f32, k: Knobs) -> f32 {
        // The triangle covers four times its peak in each turn.
        let sweep_ms = SWEEP_MS.min(1e3 * MAX_BEND / (4.0 * k.rate));
        let delay_ms = DELAY_MS + sweep_ms * k.depth * triangle(phase);
        self.chip.process(x, delay_ms * 1e-3 * self.sample_rate)
    }
}
