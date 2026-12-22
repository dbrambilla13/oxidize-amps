//! Flanger (reference: the Electric Mistress): a delay of 0.8 to 6 ms, the range measured on the
//! pedal, with regeneration. A triangle sweeps the chip's *clock*, and the delay is its inverse:
//! the sweep rushes through the long delays and glides over the short ones, where the jet is.
//! Range (Depth) lowers the bottom of the sweep; Filter Matrix stops the sweep there, so Range then
//! places the comb by hand. The pedal sums the delayed signal inverted; here it is in phase, which keeps the lows.

use super::{Knobs, Resonance, triangle};
use crate::delay::Line;

/// The delay at the top of the sweep and at the bottom with Range at 10, in ms.
const DELAY_MS: (f32, f32) = (0.8, 6.0);
/// Regeneration at Color 10.
const FEEDBACK: f32 = 0.85;

#[derive(Debug, Clone, Default)]
pub(super) struct Flanger {
    sample_rate: f32,
    line: Line,
    resonance: Resonance,
}

impl Flanger {
    pub(super) fn resize(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate;
        self.line.resize(DELAY_MS.1 * 1e-3 * sample_rate);
        self.resonance.resize(sample_rate);
    }

    pub(super) fn clear(&mut self) {
        self.line.clear();
        self.resonance.clear();
    }

    /// `held` is 1 with the sweep stopped. Returns the wet signal and the level that keeps the
    /// regeneration from getting louder.
    #[inline]
    pub(super) fn process(&mut self, x: f32, phase: f32, held: f32, k: Knobs) -> (f32, f32) {
        let (slow, fast) = (1.0 / DELAY_MS.1, 1.0 / DELAY_MS.0);
        let sweep = 0.5 * (1.0 - triangle(phase));
        let down = sweep + held * (1.0 - sweep);
        let clock = fast - (fast - slow) * k.depth * down;
        let delay = 1e-3 * self.sample_rate / clock;
        let line = &mut self.line;
        self.resonance
            .process(x, FEEDBACK * k.color, |v| line.process(v, delay))
    }
}
