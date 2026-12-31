//! Flanger (reference: the Electric Mistress): a bucket-brigade delay of 0.8 to 6 ms, the range
//! measured on the pedal, with regeneration. A triangle sweeps the chip's *clock*, and the delay
//! is its inverse: the sweep rushes through the long delays and glides over the short ones, where
//! the jet is.
//! Range (Depth) lowers the bottom of the sweep; Filter Matrix stops the sweep there, so Range then
//! places the comb by hand. Inverted sums the delayed signal upside down, as the original does: the comb
//! starts from a notch and the lows thin out. In phase (as recordings of a clone show) they stay.

use super::{Knobs, Resonance, triangle};
use crate::bbd::{Bbd, LowPass};

/// The delay at the top of the sweep and at the bottom with Range at 10, in ms.
const DELAY_MS: (f32, f32) = (0.8, 6.0);
/// Regeneration at Color 10.
const FEEDBACK: f32 = 0.85;
/// A 1024-stage chip holds 512 samples.
const SAMPLES: usize = 512;
/// The filters around the chip (ours: the pedal's are not in a drawing we could read).
const FILTER: LowPass = LowPass::Third(12_000.0);

#[derive(Debug, Clone)]
pub(super) struct Flanger {
    sample_rate: f32,
    chip: Bbd,
    resonance: Resonance,
}

impl Flanger {
    pub(super) fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate,
            chip: Bbd::new(SAMPLES, FILTER, FILTER, sample_rate),
            resonance: Resonance::new(sample_rate),
        }
    }

    pub(super) fn clear(&mut self) {
        self.chip.clear();
        self.resonance.clear();
    }

    /// `held` is 1 with the sweep stopped, `sign` −1 with the sum inverted. Returns the wet signal
    /// and the level that keeps the regeneration from getting louder.
    #[inline]
    pub(super) fn process(
        &mut self,
        x: f32,
        phase: f32,
        held: f32,
        sign: f32,
        k: Knobs,
    ) -> (f32, f32) {
        let (slow, fast) = (1.0 / DELAY_MS.1, 1.0 / DELAY_MS.0);
        let sweep = 0.5 * (1.0 - triangle(phase));
        let down = sweep + held * (1.0 - sweep);
        let clock = fast - (fast - slow) * k.depth * down;
        let delay = 1e-3 * self.sample_rate / clock;
        let chip = &mut self.chip;
        self.resonance
            .process(x, FEEDBACK * k.color, sign, |v| chip.process(v, delay))
    }
}
