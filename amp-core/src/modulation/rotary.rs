//! Rotary (reference: the Leslie 122/147): an amplifier drives a crossover at 800 Hz, which sends
//! the highs to a spinning horn and the lows to a drum that spins under the woofer.
//!
//! The horn is geometry (Smith et al., DAFx 2002): its mouth goes round inside the cabinet, and a
//! microphone hears it directly and off three walls, each as if from a mirrored horn. Every path
//! has its own length, so its own pitch bend and level, and the side the mouth shows it: away from
//! the mic the horn is quieter and darker. As it turns away the walls take over, so the sound
//! never goes as far down as from a horn in the open.
//!
//! In a stereo block each side is a microphone of its own on the horn, an eighth of a turn to
//! the left and to the right of the front; the drum has one, in the middle, as is usual on stage.

use std::f32::consts::{FRAC_1_SQRT_2, FRAC_PI_4, TAU};

use super::Knobs;
use crate::Smoothed;
use crate::delay::{Line, OnePole, Svf};
use crate::oversample::Doubler;

const SPLIT_HZ: f32 = 800.0;
/// The drum's speed relative to the horn's: 340 against 400 rpm fast, 40 against 48 slow.
const DRUM_RATIO: f32 = 0.85;
/// Time constants of the speeds, a third of the time to settle: about 1.2 s for the horn, 6 to 7
/// for the heavy drum.
const HORN_INERTIA_MS: f32 = 400.0;
const DRUM_INERTIA_MS: f32 = 2_500.0;

/// Metres per millisecond.
const SOUND: f32 = 0.343;
/// The circle the horn's mouth goes round, in metres.
const HORN_RADIUS: f32 = 0.17;
/// The walls beside the horn and behind it, from its axis (the cabinet is 74 by 52 cm).
const SIDE_WALL: f32 = 0.37;
const BACK_WALL: f32 = 0.26;
/// What a wall sends back; the louvres let the rest out (ours, by ear).
const WALL: f32 = 0.4;
/// The microphones' distance from the axis, about 35 cm from the louvres.
const MIC: f32 = 0.6;
/// The level and the corner of the low-pass of what leaves the horn's back.
const BACK_LEVEL: f32 = 0.55;
const BACK_HZ: f32 = 2_000.0;
/// Brings the horn's paths together back to the level that went in.
const HORN_LEVEL: f32 = 0.86;
/// Makes up for what turning away takes, so that switching to the block keeps the loudness.
const MAKEUP: f32 = 1.09;

/// The drum only deflects the woofer's sound: its path changes less, each way in ms, and the level
/// falls by this much facing away.
const DRUM_PATH_MS: f32 = 0.25;
const DRUM_SWING: f32 = 0.3;

/// How hard the amplifier is driven: a few percent of distortion on the peaks.
const DRIVE: f64 = 1.2;

#[derive(Debug, Clone)]
struct Rotor {
    speed: Smoothed,
    phase: f32,
}

impl Rotor {
    fn new() -> Self {
        Self {
            speed: Smoothed::new(0.0, 0.0, 1.0),
            phase: 0.0,
        }
    }

    /// The angle from the front, a sample later.
    #[inline]
    fn turn(&mut self, sample_rate: f32) -> f32 {
        self.phase = (self.phase + self.speed.next_value() / sample_rate).fract();
        TAU * self.phase
    }
}

#[derive(Debug, Clone)]
pub(super) struct Rotary {
    sample_rate: f32,
    /// Where this side's microphone stands around the horn.
    mic: (f32, f32),
    amplifier: Doubler,
    /// Fourth order (Linkwitz-Riley): the two halves add up to a flat level.
    split: Svf,
    lows: Svf,
    highs: Svf,
    horn: Rotor,
    drum: Rotor,
    /// What the horn sends forward, and what goes round to its back.
    front: Line,
    back: Line,
    back_tone: OnePole,
    woofer: Line,
}

impl Rotary {
    pub(super) fn new() -> Self {
        Self {
            sample_rate: 0.0,
            mic: (0.0, MIC),
            amplifier: Doubler::new(),
            split: Svf::default(),
            lows: Svf::default(),
            highs: Svf::default(),
            horn: Rotor::new(),
            drum: Rotor::new(),
            front: Line::default(),
            back: Line::default(),
            back_tone: OnePole::default(),
            woofer: Line::default(),
        }
    }

    /// Puts the microphone in front (0) or at its place in a pair (−1 left, 1 right).
    pub(super) fn set_side(&mut self, side: f32) {
        let (sin, cos) = (side * FRAC_PI_4).sin_cos();
        self.mic = (MIC * sin, MIC * cos);
    }

    pub(super) fn resize(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate;
        for half in [&mut self.split, &mut self.lows, &mut self.highs] {
            half.set(SPLIT_HZ, FRAC_1_SQRT_2, sample_rate);
        }
        self.back_tone.set(BACK_HZ, sample_rate);
        // The longest way out is over the far wall.
        let longest = (2.0 * SIDE_WALL + MIC + HORN_RADIUS) / SOUND * 1e-3 * sample_rate;
        self.front.resize(longest);
        self.back.resize(longest);
        self.woofer.resize(2.0 * DRUM_PATH_MS * 1e-3 * sample_rate);
        self.horn.speed.set_time(HORN_INERTIA_MS, sample_rate);
        self.drum.speed.set_time(DRUM_INERTIA_MS, sample_rate);
    }

    pub(super) fn clear(&mut self) {
        self.amplifier.reset();
        for half in [&mut self.split, &mut self.lows, &mut self.highs] {
            half.reset();
        }
        self.front.clear();
        self.back.clear();
        self.back_tone.reset();
        self.woofer.clear();
        self.horn.phase = 0.0;
        self.drum.phase = 0.0;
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
        let x = self
            .amplifier
            .process(x.into(), |x| (DRIVE * x).tanh() / DRIVE) as f32;
        let (low, high) = self.split.process(x);
        let (low, high) = (self.lows.process(low).0, self.highs.process(high).1);
        let (horn, drum) = (self.spin_horn(high), self.spin_drum(low));
        MAKEUP * ((1.6 - 1.2 * k.color) * drum + (0.4 + 1.2 * k.color) * horn)
    }

    #[inline]
    fn spin_horn(&mut self, x: f32) -> f32 {
        self.front.push(x);
        self.back.push(BACK_LEVEL * self.back_tone.low(x));
        let (sin, cos) = self.horn.turn(self.sample_rate).sin_cos();
        let samples = 1e-3 * self.sample_rate / SOUND;
        // The horn, and its images behind the left, the right and the back wall: each one's axis,
        // the way its mouth looks, and what is left of its sound.
        let horns = [
            ((0.0, 0.0), (sin, cos), 1.0),
            ((-2.0 * SIDE_WALL, 0.0), (-sin, cos), WALL),
            ((2.0 * SIDE_WALL, 0.0), (-sin, cos), WALL),
            ((0.0, -2.0 * BACK_WALL), (sin, -cos), WALL),
        ];
        let mut heard = 0.0;
        for (axis, look, level) in horns {
            let (dx, dy) = (
                self.mic.0 - axis.0 - HORN_RADIUS * look.0,
                self.mic.1 - axis.1 - HORN_RADIUS * look.1,
            );
            let distance = (dx * dx + dy * dy).sqrt();
            let facing = 0.5 + 0.5 * (dx * look.0 + dy * look.1) / distance;
            // The shortest path of all is what everything arrives late by: left out.
            let delay = (distance - (MIC - HORN_RADIUS)) * samples + 2.0;
            let (front, back) = (self.front.tap(delay), self.back.tap(delay));
            heard += level * (MIC / distance) * (back + facing * (front - back));
        }
        HORN_LEVEL * heard
    }

    #[inline]
    fn spin_drum(&mut self, x: f32) -> f32 {
        let away = 0.5 - 0.5 * self.drum.turn(self.sample_rate).cos();
        let delay = 2.0 * DRUM_PATH_MS * away * 1e-3 * self.sample_rate;
        (1.0 - DRUM_SWING * away) * self.woofer.process(x, delay)
    }

    #[cfg(test)]
    pub(super) fn speeds(&self) -> (f32, f32) {
        (self.horn.speed.current(), self.drum.speed.current())
    }
}
