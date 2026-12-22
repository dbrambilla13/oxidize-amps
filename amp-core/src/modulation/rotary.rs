//! Rotary (reference: the Leslie 122/147, in mono): a crossover at 800 Hz sends the highs to a
//! spinning horn and the lows to a spinning drum. As a rotor turns towards the mic the path gets
//! shorter, the sound louder and, for the horn, brighter: all three peak together, so the pitch
//! (the *change* of the path) is a quarter turn ahead of the level. The stereo spread of a pair
//! of mics and the reflections inside the cabinet are not modelled.

use std::f32::consts::TAU;

use super::Knobs;
use crate::Smoothed;
use crate::delay::{Line, OnePole};

const SPLIT_HZ: f32 = 800.0;
/// The drum's speed relative to the horn's: 342 against 400 rpm fast, 40 against 48 slow.
const DRUM_RATIO: f32 = 0.85;
/// The horn's low-pass facing the mic and facing away at Depth 10.
const HORN_HZ: (f32, f32) = (12_000.0, 2_500.0);

/// One rotor's fixed values.
struct Spec {
    /// Path change each way at Depth 10, in ms. The horn's mouth turns on a radius of about 17 cm;
    /// the drum only deflects the woofer's sound, so it bends the pitch less.
    path_ms: f32,
    /// How much of the level is lost facing away at Depth 10.
    swing: f32,
    /// Time constant of the speed: a third of the time to settle, about 1.2 s for the horn and
    /// 5.5 s for the heavy drum.
    inertia_ms: f32,
}

const HORN: Spec = Spec {
    path_ms: 0.5,
    swing: 0.5,
    inertia_ms: 400.0,
};
const DRUM: Spec = Spec {
    path_ms: 0.25,
    swing: 0.3,
    inertia_ms: 1_800.0,
};

#[derive(Debug, Clone)]
struct Rotor {
    line: Line,
    speed: Smoothed,
    phase: f32,
}

impl Rotor {
    fn new() -> Self {
        Self {
            line: Line::default(),
            speed: Smoothed::new(0.0, 0.0, 1.0),
            phase: 0.0,
        }
    }

    fn resize(&mut self, spec: &Spec, sample_rate: f32) {
        self.line.resize(2.0 * spec.path_ms * 1e-3 * sample_rate);
        self.speed.set_time(spec.inertia_ms, sample_rate);
    }

    fn clear(&mut self) {
        self.line.clear();
        self.phase = 0.0;
    }

    /// Turns the rotor: the sound at the mic, and how much it faces it (0 to 1).
    #[inline]
    fn process(&mut self, spec: &Spec, x: f32, depth: f32, sample_rate: f32) -> (f32, f32) {
        self.phase = (self.phase + self.speed.next_value() / sample_rate).fract();
        let away = 0.5 * (1.0 - (TAU * self.phase).cos());
        let delay = 2.0 * spec.path_ms * depth * away * 1e-3 * sample_rate;
        let level = 1.0 - spec.swing * depth * away;
        (level * self.line.process(x, delay), away)
    }
}

#[derive(Debug, Clone)]
pub(super) struct Rotary {
    sample_rate: f32,
    /// 6 dB per octave, not the cabinet's 12: horn and drum then add up to the input exactly, so
    /// blending in the dry signal with Mix cuts no hole at the crossover.
    split: OnePole,
    horn: Rotor,
    drum: Rotor,
    horn_tone: OnePole,
}

impl Rotary {
    pub(super) fn new() -> Self {
        Self {
            sample_rate: 0.0,
            split: OnePole::default(),
            horn: Rotor::new(),
            drum: Rotor::new(),
            horn_tone: OnePole::default(),
        }
    }

    pub(super) fn resize(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate;
        self.split.set(SPLIT_HZ, sample_rate);
        self.horn.resize(&HORN, sample_rate);
        self.drum.resize(&DRUM, sample_rate);
    }

    pub(super) fn clear(&mut self) {
        self.split.reset();
        self.horn.clear();
        self.drum.clear();
        self.horn_tone.reset();
    }

    /// The rotors get there in their own time.
    pub(super) fn set_rate(&mut self, hz: f32) {
        self.horn.speed.set_target(hz);
        self.drum.speed.set_target(hz * DRUM_RATIO);
    }

    /// Jumps to the set speed.
    pub(super) fn snap(&mut self) {
        self.horn.speed.snap();
        self.drum.speed.snap();
    }

    #[inline]
    pub(super) fn process(&mut self, x: f32, k: Knobs) -> f32 {
        let lows = self.split.low(x);
        let highs = x - lows;
        let (horn, away) = self.horn.process(&HORN, highs, k.depth, self.sample_rate);
        let (drum, _) = self.drum.process(&DRUM, lows, k.depth, self.sample_rate);
        self.horn_tone.set(
            HORN_HZ.0 + (HORN_HZ.1 - HORN_HZ.0) * k.depth * away,
            self.sample_rate,
        );
        let horn = self.horn_tone.low(horn);
        (1.6 - 1.2 * k.color) * drum + (0.4 + 1.2 * k.color) * horn
    }

    #[cfg(test)]
    pub(super) fn speeds(&self) -> (f32, f32) {
        (self.horn.speed.current(), self.drum.speed.current())
    }
}
