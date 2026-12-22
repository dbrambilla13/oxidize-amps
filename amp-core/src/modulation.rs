//! The modulation block, after the cabinet like the delay: effects that move a short delay or a
//! phase around the signal. One block with a type selector and one set of knobs (Rate, Depth,
//! Tone, Mix); each type reads them its own way.
//!
//! - **Chorus** (reference: bucket-brigade pedals such as the CE-2): one short delay line swept
//!   by a sine LFO around 7 ms, between a pre-filter and a post-filter that darken it like the
//!   chip does (Tone moves the post-filter). The wet signal sits on top of the dry one at unity,
//!   so Mix at 10 is the 50/50 blend of the pedals.
//!
//! **Off** fades the wet signal out in 20 ms; with the block never turned on the output equals
//! the input, sample for sample.

use std::f32::consts::TAU;

use crate::Smoothed;
use crate::delay::{Line, OnePole};

/// The Rate parameter's range, in Hz.
pub const RATE_HZ: (f32, f32) = (0.1, 10.0);
pub const DEFAULT_RATE_HZ: f32 = 0.8;
/// Chorus delay centre and the sweep at Depth 10, in ms.
const CHORUS_MS: (f32, f32) = (7.0, 3.5);
/// The chip's pre-filter, and the post-filter at Tone 0 and 10.
const PRE_HZ: f32 = 9_000.0;
const POST_HZ: (f32, f32) = (2_500.0, 12_000.0);
const SMOOTH_MS: f32 = 20.0;

/// How the signal is moved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ModulationKind {
    #[default]
    Chorus,
}

impl ModulationKind {
    pub const ALL: [ModulationKind; 1] = [ModulationKind::Chorus];

    /// Name shown to the musician.
    pub fn display_name(self) -> &'static str {
        match self {
            ModulationKind::Chorus => "Chorus",
        }
    }
}

/// The block's controls. Knobs `0.0..=1.0` (the panel's 0–10); Rate in Hz.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ModulationControls {
    pub on: bool,
    pub kind: ModulationKind,
    pub rate_hz: f32,
    pub depth: f32,
    pub tone: f32,
    pub mix: f32,
}

impl Default for ModulationControls {
    fn default() -> Self {
        Self {
            on: false,
            kind: ModulationKind::default(),
            rate_hz: DEFAULT_RATE_HZ,
            depth: 0.5,
            tone: 0.6,
            mix: 0.5,
        }
    }
}

impl ModulationControls {
    pub fn clamped(self) -> Self {
        let d = Self::default();
        let knob = |v: f32, default: f32| {
            if v.is_nan() {
                default
            } else {
                v.clamp(0.0, 1.0)
            }
        };
        Self {
            rate_hz: if self.rate_hz.is_nan() {
                d.rate_hz
            } else {
                self.rate_hz.clamp(RATE_HZ.0, RATE_HZ.1)
            },
            depth: knob(self.depth, d.depth),
            tone: knob(self.tone, d.tone),
            mix: knob(self.mix, d.mix),
            ..self
        }
    }
}

#[derive(Debug, Clone)]
pub struct Modulation {
    sample_rate: f32,
    controls: ModulationControls,
    rate: Smoothed,
    depth: Smoothed,
    tone: Smoothed,
    mix: Smoothed,
    /// Wet level: 0 when off.
    amount: Smoothed,
    phase: f32,
    pre: OnePole,
    post: OnePole,
    line: Line,
}

impl Modulation {
    /// Sizes the line. Allocates: call off the audio thread.
    pub fn new(sample_rate: f32) -> Self {
        let c = ModulationControls::default();
        let s = |v| Smoothed::new(v, SMOOTH_MS, sample_rate);
        let mut m = Self {
            sample_rate,
            controls: c,
            rate: s(c.rate_hz),
            depth: s(c.depth),
            tone: s(c.tone),
            mix: s(c.mix),
            amount: s(0.0),
            phase: 0.0,
            pre: OnePole::default(),
            post: OnePole::default(),
            line: Line::default(),
        };
        m.set_sample_rate(sample_rate);
        m
    }

    /// Resizes the line and clears it. Allocates: call off the audio thread.
    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate;
        self.line
            .resize((CHORUS_MS.0 + CHORUS_MS.1) * 1e-3 * sample_rate);
        for s in [
            &mut self.rate,
            &mut self.depth,
            &mut self.tone,
            &mut self.mix,
            &mut self.amount,
        ] {
            s.set_time(SMOOTH_MS, sample_rate);
        }
        self.pre.set(PRE_HZ, sample_rate);
        self.reset();
    }

    pub fn controls(&self) -> ModulationControls {
        self.controls
    }

    /// Takes effect smoothly. Real-time safe.
    pub fn set_controls(&mut self, controls: ModulationControls) {
        let c = controls.clamped();
        self.controls = c;
        self.rate.set_target(c.rate_hz);
        self.depth.set_target(c.depth);
        self.tone.set_target(c.tone);
        self.mix.set_target(c.mix);
        self.amount.set_target(if c.on { 1.0 } else { 0.0 });
    }

    /// Empties the line and jumps to the controls. Real-time safe.
    pub fn reset(&mut self) {
        self.set_controls(self.controls);
        for s in [
            &mut self.rate,
            &mut self.depth,
            &mut self.tone,
            &mut self.mix,
            &mut self.amount,
        ] {
            s.snap();
        }
        self.line.clear();
        self.pre.reset();
        self.post.reset();
        self.phase = 0.0;
    }

    /// Process a block in place. Real-time safe.
    pub fn process(&mut self, block: &mut [f32]) {
        let to_samples = self.sample_rate * 1e-3;
        for sample in block.iter_mut() {
            let x = *sample;
            let rate = self.rate.next_value();
            let depth = self.depth.next_value();
            let tone = self.tone.next_value();
            let wet = self.mix.next_value() * self.amount.next_value();
            if wet < 1e-4 && self.amount.target() == 0.0 {
                // Fully off: keep the line empty and pass the input untouched.
                self.line.clear();
                continue;
            }
            self.phase = (self.phase + rate / self.sample_rate).fract();
            let delay = (CHORUS_MS.0 + CHORUS_MS.1 * depth * (TAU * self.phase).sin()) * to_samples;
            self.post.set(
                POST_HZ.0 * (POST_HZ.1 / POST_HZ.0).powf(tone),
                self.sample_rate,
            );
            let echo = self.line.process(self.pre.low(x), delay);
            *sample = x + wet * self.post.low(echo);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    fn tone(n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| 0.3 * (TAU * 440.0 * i as f32 / SR).sin())
            .collect()
    }

    #[test]
    fn never_on_is_transparent() {
        let mut m = Modulation::new(SR);
        let x = tone(4800);
        let mut y = x.clone();
        m.process(&mut y);
        assert_eq!(x, y);
    }

    #[test]
    fn chorus_adds_signal_and_stays_bounded() {
        let mut m = Modulation::new(SR);
        m.set_controls(ModulationControls {
            on: true,
            mix: 1.0,
            depth: 1.0,
            ..Default::default()
        });
        m.reset();
        let x = tone(48_000);
        let mut y = x.clone();
        m.process(&mut y);
        assert!(y.iter().all(|v| v.is_finite() && v.abs() < 1.0));
        assert!(y.iter().zip(&x).any(|(a, b)| (a - b).abs() > 0.05));
    }

    #[test]
    fn turning_off_returns_to_the_input() {
        let mut m = Modulation::new(SR);
        m.set_controls(ModulationControls {
            on: true,
            ..Default::default()
        });
        m.reset();
        let mut y = tone(4800);
        m.process(&mut y);
        m.set_controls(ModulationControls {
            on: false,
            ..Default::default()
        });
        let x = tone(24_000);
        let mut y = x.clone();
        m.process(&mut y);
        assert_eq!(x[12_000..], y[12_000..]);
    }
}
