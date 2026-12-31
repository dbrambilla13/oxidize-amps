//! The two effects made of first-order all-pass stages.
//!
//! - **Phaser** (reference: the Phase 90): four equal stages swept together by a triangle; summed
//!   with the dry signal they cut two notches. In the pedal each stage is 47 nF against 24k in
//!   parallel with a FET, so the break frequency starts at 141 Hz and rises as the FET opens.
//! - **Vibe** (reference: the Uni-Vibe): four stages with very different capacitors, swept by one
//!   lamp shining on four photocells. The breaks sit octaves apart, so instead of sharp notches
//!   the whole band heaves. The stages' two halves have slightly different gains (measured by
//!   Darabundit et al., DAFx 2019), which adds the level throb.

use std::f32::consts::{PI, TAU};

use super::{Knobs, Resonance, triangle};

/// Phaser: sweep centre, and octaves each way at Depth 10 (141 Hz to about 2 kHz).
const PHASER_HZ: f32 = 530.0;
const PHASER_OCTAVES: f32 = 1.9;
/// Regeneration at Color 10. The first Phase 90 (Script) has none, later ones a fixed amount: the
/// default Color, by ear.
const PHASER_FEEDBACK: f32 = 0.75;

/// Vibe: each stage's capacitor in farads, its gain below the break and above it.
const VIBE_STAGES: [(f32, f32, f32); 4] = [
    (15e-9, 1.01, 1.11),
    (220e-9, 0.98, 1.09),
    (470e-12, 0.97, 1.10),
    (4.7e-9, 0.95, 1.09),
];
/// Photocell plus series resistor: middle of the sweep in ohms, and octaves each way at Depth 10
/// (250k in the dark to 10k in full light).
const VIBE_OHMS: f32 = 50_000.0;
const VIBE_OCTAVES: f32 = 2.32;

/// First-order all-pass: passes the lows as they are and inverts the highs.
#[derive(Debug, Clone, Copy, Default)]
struct AllPass(f32);

impl AllPass {
    /// The coefficient that puts the 90 degree point at `hz`.
    #[inline]
    fn coefficient(hz: f32, sample_rate: f32) -> f32 {
        let t = (PI * (hz / sample_rate).min(0.45)).tan();
        (t - 1.0) / (t + 1.0)
    }

    #[inline]
    fn process(&mut self, x: f32, a: f32) -> f32 {
        let y = self.0 + a * x;
        self.0 = x - a * y;
        y
    }
}

#[derive(Debug, Clone, Default)]
pub(super) struct Phaser {
    sample_rate: f32,
    stages: [AllPass; 4],
    resonance: Resonance,
}

impl Phaser {
    pub(super) fn resize(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate;
        self.resonance = Resonance::new(sample_rate);
    }

    pub(super) fn clear(&mut self) {
        self.stages = Default::default();
        self.resonance.clear();
    }

    /// The wet signal and the level that keeps the regeneration from getting louder.
    #[inline]
    pub(super) fn process(&mut self, x: f32, phase: f32, k: Knobs) -> (f32, f32) {
        let hz = PHASER_HZ * (PHASER_OCTAVES * k.depth * triangle(phase)).exp2();
        let a = AllPass::coefficient(hz, self.sample_rate);
        let stages = &mut self.stages;
        self.resonance
            .process(x, PHASER_FEEDBACK * k.color, 1.0, |v| {
                stages.iter_mut().fold(v, |y, s| s.process(y, a))
            })
    }
}

#[derive(Debug, Clone, Default)]
pub(super) struct Vibe {
    sample_rate: f32,
    stages: [AllPass; 4],
}

impl Vibe {
    pub(super) fn resize(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate;
    }

    pub(super) fn clear(&mut self) {
        self.stages = Default::default();
    }

    #[inline]
    pub(super) fn process(&mut self, x: f32, phase: f32, k: Knobs) -> f32 {
        // The lamp lingers dark and flashes bright, more so as Color rises.
        let light = (0.5 * (1.0 + (TAU * phase).sin())).powf(1.0 + 2.0 * k.color);
        let ohms = VIBE_OHMS * (VIBE_OCTAVES * k.depth * (1.0 - 2.0 * light)).exp2();
        let mut y = x;
        for (stage, (farads, below, above)) in self.stages.iter_mut().zip(VIBE_STAGES) {
            let a = AllPass::coefficient(1.0 / (TAU * ohms * farads), self.sample_rate);
            let shifted = stage.process(y, a);
            // The all-pass is its low half minus its high half: each has its own gain.
            y = 0.5 * (below * (y + shifted) - above * (y - shifted));
        }
        y
    }
}
