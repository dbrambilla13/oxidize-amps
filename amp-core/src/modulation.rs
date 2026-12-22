//! The modulation block, after the cabinet like the delay: effects that move a short delay or a
//! phase around the signal. One block with a type selector and one set of knobs (Rate, Depth,
//! Tone, Mix); each type reads them its own way.
//!
//! - **Chorus** (reference: bucket-brigade pedals such as the CE-2): one short delay line swept
//!   by a sine LFO around 7 ms, between a pre-filter and a post-filter that darken it like the
//!   chip does (Color moves the post-filter). The wet signal sits on top of the dry one at unity,
//!   so Mix at 10 is the 50/50 blend of the pedals.
//!
//! - **Flanger** (reference: tape and BBD flangers such as the Electric Mistress): the same line
//!   swept around 2.5 ms (up to ±2 ms) with part of its output fed back in (Color is the
//!   regeneration, up to 85%), which sharpens the comb's notches into the jet sweep.
//! - **Phaser** (reference: four-stage phase pedals such as the Phase 90): four first-order
//!   all-pass stages whose break frequency sweeps exponentially around 600 Hz (up to ±2.5
//!   octaves) under the LFO; the chain's output added to the dry signal makes two notches that
//!   travel. Color feeds the last stage back to the input (up to 80%) for the vocal peaks.
//! - **Detune** (reference: the Eventide harmonizers' micro-pitch patches, ADT doubling): the
//!   main voice plus two shifted ones, one up and one down by N cents (Depth, 0 to 50), each a
//!   pair of taps sliding along a 40 ms line under complementary windows, the way a delay-line
//!   pitch shifter works. Color delays the two voices (0 to 30 ms): none for the string-machine
//!   shimmer, a few tens of ms for the doubled sound. Rate does nothing here.
//! - **Tremolo** (reference: the bias tremolo of 1960s American amps): the level swings under
//!   the LFO, from full down to `1 - Depth` and back. Color bends the wave from a round sine
//!   towards a squarer chop (a `tanh` of the sine, steeper as Color rises), the way harder
//!   driven bias and opto circuits sound choppier. Mix blends the effect with the dry sound.
//! - **Vibe** (reference: the Uni-Vibe): four all-pass stages like the phaser's, but with staggered
//!   break frequencies (the original's four stages use different capacitors) and a lopsided
//!   sweep (the lamp and photocells linger at the dark end and snap through the bright one).
//!   There is no feedback. Color goes from chorus (dry plus the shifted signal) to vibrato
//!   (the shifted signal alone: a pitch wobble); Mix is the amount of the effect.
//! - **Rotary** (reference: the Leslie 122/147 cabinet, in mono): the signal splits at 800 Hz into
//!   the horn (highs) and the drum (lows). Each rotor swings its level (the speaker turns away
//!   from the mic) and its delay (the Doppler shift as it moves) at its own speed: Rate is the
//!   horn's speed in Hz and the drum runs at 85% of it. The rotors have inertia, like the real
//!   ones: the horn takes about 1 s to change speed, the drum about 2.5 s. Depth is how far
//!   the rotors swing, Color the balance between horn and drum. Mono only: the stereo spread
//!   of a miked Leslie is not modelled.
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
/// Flanger delay centre and the sweep at Depth 10, in ms, and the feedback at Color 10.
const FLANGER_MS: (f32, f32) = (2.5, 2.0);
const FLANGER_FEEDBACK: f32 = 0.85;
/// High-pass in the flanger's loop: no DC or rumble builds up.
const LOOP_HIGH_PASS_HZ: f32 = 60.0;
/// Phaser: sweep centre in Hz, octaves of sweep at Depth 10, feedback at Color 10.
const PHASER_HZ: f32 = 600.0;
const PHASER_OCTAVES: f32 = 2.5;
const PHASER_FEEDBACK: f32 = 0.8;
const PHASER_STAGES: usize = 4;
/// Detune: the largest shift at Depth 10 in cents, the voices' delay at Color 10 and the window
/// the shifted taps slide along, in ms.
const DETUNE_CENTS: f32 = 50.0;
const DETUNE_DELAY_MS: f32 = 30.0;
const DETUNE_WINDOW_MS: f32 = 40.0;
/// Vibe: lowest break frequency of the first stage in Hz, octaves of sweep at Depth 10, and the
/// four stages' break frequencies relative to the first.
const VIBE_HZ: f32 = 110.0;
const VIBE_OCTAVES: f32 = 4.0;
const VIBE_STAGES: [f32; 4] = [1.0, 0.62, 0.39, 1.9];
/// Rotary: crossover in Hz, the rotors' Doppler delay and level swing at Depth 10, the drum's
/// speed relative to the horn, and how long each rotor takes to change speed.
const ROTARY_SPLIT_HZ: f32 = 800.0;
const ROTARY_DOPPLER_MS: (f32, f32) = (0.35, 0.8);
const ROTARY_SWING: (f32, f32) = (0.45, 0.25);
const ROTARY_DRUM_RATIO: f32 = 0.85;
const ROTARY_INERTIA_MS: (f32, f32) = (1_000.0, 2_500.0);
const SMOOTH_MS: f32 = 20.0;
/// Fade when the type changes, in ms.
const FADE_MS: f32 = 10.0;

/// How the signal is moved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ModulationKind {
    #[default]
    Chorus,
    Flanger,
    Phaser,
    Detune,
    Tremolo,
    Vibe,
    Rotary,
}

impl ModulationKind {
    pub const ALL: [ModulationKind; 7] = [
        ModulationKind::Chorus,
        ModulationKind::Flanger,
        ModulationKind::Phaser,
        ModulationKind::Detune,
        ModulationKind::Tremolo,
        ModulationKind::Vibe,
        ModulationKind::Rotary,
    ];

    /// Name shown to the musician.
    pub fn display_name(self) -> &'static str {
        match self {
            ModulationKind::Chorus => "Chorus",
            ModulationKind::Flanger => "Flanger",
            ModulationKind::Phaser => "Phaser",
            ModulationKind::Detune => "Detune",
            ModulationKind::Tremolo => "Tremolo",
            ModulationKind::Vibe => "Vibe",
            ModulationKind::Rotary => "Rotary",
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
    /// The type sounding now; it follows `controls.kind` after a short fade.
    active: ModulationKind,
    fade: Smoothed,
    fade_now: f32,
    /// The line's last output, fed back by the flanger.
    repeat: f32,
    loop_hp: OnePole,
    /// The phaser's all-pass states.
    stages: [f32; PHASER_STAGES],
    /// The detune voices' window positions, `0.0..1.0`: up, down.
    grains: [f32; 2],
    /// Off and already cleared: nothing to do until it is turned on.
    idle: bool,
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
    /// The rotary's drum line, and its crossover and speeds, phases: horn, drum.
    drum_line: Line,
    split: OnePole,
    speeds: [Smoothed; 2],
    rotors: [f32; 2],
}

impl Modulation {
    /// Sizes the line. Allocates: call off the audio thread.
    pub fn new(sample_rate: f32) -> Self {
        let c = ModulationControls::default();
        let s = |v| Smoothed::new(v, SMOOTH_MS, sample_rate);
        let mut m = Self {
            sample_rate,
            controls: c,
            active: c.kind,
            fade: Smoothed::new(1.0, FADE_MS, sample_rate),
            fade_now: 1.0,
            repeat: 0.0,
            loop_hp: OnePole::default(),
            stages: [0.0; PHASER_STAGES],
            grains: [0.0; 2],
            idle: false,
            rate: s(c.rate_hz),
            depth: s(c.depth),
            tone: s(c.tone),
            mix: s(c.mix),
            amount: s(0.0),
            phase: 0.0,
            pre: OnePole::default(),
            post: OnePole::default(),
            line: Line::default(),
            drum_line: Line::default(),
            split: OnePole::default(),
            speeds: [
                Smoothed::new(c.rate_hz, ROTARY_INERTIA_MS.0, sample_rate),
                Smoothed::new(
                    c.rate_hz * ROTARY_DRUM_RATIO,
                    ROTARY_INERTIA_MS.1,
                    sample_rate,
                ),
            ],
            rotors: [0.0; 2],
        };
        m.set_sample_rate(sample_rate);
        m
    }

    /// Resizes the line and clears it. Allocates: call off the audio thread.
    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate;
        self.line
            .resize((DETUNE_DELAY_MS + DETUNE_WINDOW_MS) * 1e-3 * sample_rate + 8.0);
        for s in [
            &mut self.rate,
            &mut self.depth,
            &mut self.tone,
            &mut self.mix,
            &mut self.amount,
        ] {
            s.set_time(SMOOTH_MS, sample_rate);
        }
        self.drum_line
            .resize((ROTARY_DOPPLER_MS.1 * 2.0) * 1e-3 * sample_rate + 8.0);
        self.speeds[0].set_time(ROTARY_INERTIA_MS.0, sample_rate);
        self.speeds[1].set_time(ROTARY_INERTIA_MS.1, sample_rate);
        self.split.set(ROTARY_SPLIT_HZ, sample_rate);
        self.fade.set_time(FADE_MS, sample_rate);
        self.loop_hp.set(LOOP_HIGH_PASS_HZ, sample_rate);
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
        self.speeds[0].set_target(c.rate_hz);
        self.speeds[1].set_target(c.rate_hz * ROTARY_DRUM_RATIO);
        self.depth.set_target(c.depth);
        self.tone.set_target(c.tone);
        self.mix.set_target(c.mix);
        self.amount.set_target(if c.on { 1.0 } else { 0.0 });
        self.fade
            .set_target(if c.kind == self.active { 1.0 } else { 0.0 });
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
        self.active = self.controls.kind;
        self.fade.set_target(1.0);
        self.fade.snap();
        self.fade_now = 1.0;
        self.clear();
        self.phase = 0.0;
    }

    fn clear(&mut self) {
        self.line.clear();
        self.pre.reset();
        self.post.reset();
        self.loop_hp.reset();
        self.repeat = 0.0;
        self.stages = [0.0; PHASER_STAGES];
        self.grains = [0.0; 2];
        self.drum_line.clear();
        self.split.reset();
        self.rotors = [0.0; 2];
    }

    /// Process a block in place. Real-time safe.
    pub fn process(&mut self, block: &mut [f32]) {
        let to_samples = self.sample_rate * 1e-3;
        for sample in block.iter_mut() {
            // A new type starts once the old one has faded out, with an empty line.
            if self.active != self.controls.kind && self.fade_now < 1e-4 {
                self.active = self.controls.kind;
                self.clear();
                self.fade.set_target(1.0);
            }
            self.fade_now = self.fade.next_value();
            let x = *sample;
            let rate = self.rate.next_value();
            let depth = self.depth.next_value();
            let tone = self.tone.next_value();
            let wet = self.mix.next_value() * self.amount.next_value() * self.fade_now;
            if wet < 1e-4 && self.amount.target() == 0.0 {
                // Fully off: keep the line empty and pass the input untouched.
                if !self.idle {
                    self.clear();
                    self.idle = true;
                }
                continue;
            }
            self.idle = false;
            self.phase = (self.phase + rate / self.sample_rate).fract();
            let lfo = (TAU * self.phase).sin();
            let echo = match self.active {
                ModulationKind::Chorus => {
                    let delay = (CHORUS_MS.0 + CHORUS_MS.1 * depth * lfo) * to_samples;
                    self.post.set(
                        POST_HZ.0 * (POST_HZ.1 / POST_HZ.0).powf(tone),
                        self.sample_rate,
                    );
                    let echo = self.line.process(self.pre.low(x), delay);
                    self.post.low(echo)
                }
                ModulationKind::Flanger => {
                    let delay = (FLANGER_MS.0 + FLANGER_MS.1 * depth * lfo) * to_samples;
                    let into = x + FLANGER_FEEDBACK * tone * self.repeat;
                    let echo = self.line.process(into.tanh(), delay);
                    let echo = self.loop_hp.high(echo);
                    self.repeat = if echo.abs() < 1e-20 { 0.0 } else { echo };
                    echo
                }
                ModulationKind::Phaser => {
                    let hz = PHASER_HZ * (PHASER_OCTAVES * depth * lfo).exp2();
                    let t = (std::f32::consts::PI * hz.min(self.sample_rate * 0.45)
                        / self.sample_rate)
                        .tan();
                    let a = (t - 1.0) / (t + 1.0);
                    let mut y = x + PHASER_FEEDBACK * tone * self.repeat;
                    for z in &mut self.stages {
                        let out = a * y + *z;
                        *z = y - a * out;
                        y = out;
                    }
                    y = y.tanh();
                    self.repeat = if y.abs() < 1e-20 { 0.0 } else { y };
                    y
                }
                ModulationKind::Detune => {
                    let base = DETUNE_DELAY_MS * tone * to_samples;
                    let window = DETUNE_WINDOW_MS * to_samples;
                    let mut voices = 0.0;
                    for (grain, sign) in self.grains.iter_mut().zip([1.0_f32, -1.0]) {
                        // A shift of `cents` is a delay that changes by (1 - ratio) per sample.
                        let ratio = (sign * DETUNE_CENTS * depth / 1200.0).exp2();
                        *grain = (*grain + (1.0 - ratio) / window).rem_euclid(1.0);
                        for p in [*grain, (*grain + 0.5).fract()] {
                            // Hann window: the two taps' weights always add up to one.
                            let w = (std::f32::consts::PI * p).sin().powi(2);
                            voices += w * self.line.tap(base + p * window);
                        }
                    }
                    self.line.push(x);
                    // Half each: at Mix 10 the three voices add up to about +4 dB, not +6.
                    0.5 * voices
                }
                ModulationKind::Tremolo => {
                    // Steeper `tanh` squares the sine; divided by its own peak to stay at +-1.
                    let k = 1.0 + 7.0 * tone;
                    let shaped = (k * lfo).tanh() / k.tanh();
                    x * -depth * 0.5 * (1.0 + shaped)
                }
                ModulationKind::Vibe => {
                    // The sweep lingers near the dark end: 0..1, squared.
                    let u = (0.5 * (1.0 + lfo)).powf(1.6);
                    let base = VIBE_HZ * (VIBE_OCTAVES * depth * u).exp2();
                    let mut y = x;
                    for (z, ratio) in self.stages.iter_mut().zip(VIBE_STAGES) {
                        let hz = (base * ratio).clamp(20.0, self.sample_rate * 0.45);
                        let t = (std::f32::consts::PI * hz / self.sample_rate).tan();
                        let a = (t - 1.0) / (t + 1.0);
                        let out = a * y + *z;
                        *z = y - a * out;
                        y = out;
                    }
                    // tone 0: dry + shifted (chorus); tone 1: shifted only (vibrato).
                    y - tone * x
                }
                ModulationKind::Rotary => {
                    let low = self.split.low(x);
                    let high = x - low;
                    let mut rotor = |i: usize, line: &mut Line, input: f32, gain: f32| {
                        let hz = self.speeds[i].next_value();
                        self.rotors[i] = (self.rotors[i] + hz / self.sample_rate).fract();
                        let (s, c) = (TAU * self.rotors[i]).sin_cos();
                        let (doppler_ms, swing) = if i == 0 {
                            (ROTARY_DOPPLER_MS.0, ROTARY_SWING.0)
                        } else {
                            (ROTARY_DOPPLER_MS.1, ROTARY_SWING.1)
                        };
                        // Moving towards the mic shortens the delay; facing it is loudest.
                        let delay = doppler_ms * (1.0 + depth * s) * to_samples;
                        let level = 1.0 - swing * depth * 0.5 * (1.0 - c);
                        gain * level * line.process(input, delay)
                    };
                    let horn = rotor(0, &mut self.line, high, 0.4 + 1.2 * tone);
                    let drum = rotor(1, &mut self.drum_line, low, 1.6 - 1.2 * tone);
                    horn + drum - x
                }
            };
            *sample = x + wet * echo;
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
    fn flanger_sweeps_and_stays_bounded_with_full_regeneration() {
        let mut m = Modulation::new(SR);
        m.set_controls(ModulationControls {
            on: true,
            kind: ModulationKind::Flanger,
            mix: 1.0,
            depth: 1.0,
            tone: 1.0,
            ..Default::default()
        });
        m.reset();
        let x = tone(48_000);
        let mut y = x.clone();
        m.process(&mut y);
        assert!(y.iter().all(|v| v.is_finite() && v.abs() < 3.0));
        assert!(y.iter().zip(&x).any(|(a, b)| (a - b).abs() > 0.05));
    }

    #[test]
    fn phaser_notches_move_and_stay_bounded() {
        let mut m = Modulation::new(SR);
        m.set_controls(ModulationControls {
            on: true,
            kind: ModulationKind::Phaser,
            mix: 1.0,
            depth: 1.0,
            tone: 1.0,
            ..Default::default()
        });
        m.reset();
        let x = tone(48_000);
        let mut y = x.clone();
        m.process(&mut y);
        assert!(y.iter().all(|v| v.is_finite() && v.abs() < 3.0));
        assert!(y.iter().zip(&x).any(|(a, b)| (a - b).abs() > 0.05));
    }

    #[test]
    fn detune_voices_sit_at_the_set_cents() {
        // 1 kHz in, 50 cents up and down: spectral peaks at 1029.3 Hz and 971.6 Hz.
        let mut m = Modulation::new(SR);
        m.set_controls(ModulationControls {
            on: true,
            kind: ModulationKind::Detune,
            depth: 1.0,
            tone: 0.0,
            mix: 1.0,
            ..Default::default()
        });
        m.reset();
        let n = 48_000;
        let x: Vec<f32> = (0..n)
            .map(|i| 0.3 * (TAU * 1000.0 * i as f32 / SR).sin())
            .collect();
        let mut y = x.clone();
        m.process(&mut y);
        let power = |hz: f32| {
            let (mut re, mut im) = (0.0_f64, 0.0_f64);
            for (i, v) in y[n / 2..].iter().enumerate() {
                let a = TAU as f64 * hz as f64 * i as f64 / SR as f64;
                re += *v as f64 * a.cos();
                im += *v as f64 * a.sin();
            }
            re * re + im * im
        };
        let up = 1000.0 * (50.0_f32 / 1200.0).exp2();
        let down = 1000.0 * (-50.0_f32 / 1200.0).exp2();
        let off = power(1015.0);
        assert!(power(up) > 20.0 * off, "no voice at {up} Hz");
        assert!(power(down) > 20.0 * off, "no voice at {down} Hz");
    }

    #[test]
    fn tremolo_only_attenuates_down_to_one_minus_depth() {
        let mut m = Modulation::new(SR);
        m.set_controls(ModulationControls {
            on: true,
            kind: ModulationKind::Tremolo,
            rate_hz: 4.0,
            depth: 0.8,
            tone: 0.0,
            mix: 1.0,
        });
        m.reset();
        let x = vec![0.5; 48_000];
        let mut y = x.clone();
        m.process(&mut y);
        let (lo, hi) = y
            .iter()
            .fold((f32::MAX, f32::MIN), |(lo, hi), v| (lo.min(*v), hi.max(*v)));
        assert!(hi <= 0.5 + 1e-4, "never louder than the input");
        assert!(
            (lo - 0.5 * 0.2).abs() < 0.01,
            "bottom at 1 - depth, got {lo}"
        );
    }

    #[test]
    fn vibe_vibrato_has_no_dry_signal_and_chorus_sums_it() {
        let run = |color: f32| {
            let mut m = Modulation::new(SR);
            m.set_controls(ModulationControls {
                on: true,
                kind: ModulationKind::Vibe,
                depth: 0.0,
                tone: color,
                mix: 1.0,
                ..Default::default()
            });
            m.reset();
            let mut y = tone(24_000);
            m.process(&mut y);
            y[12_000..].iter().fold(0.0_f32, |p, v| p.max(v.abs()))
        };
        // Depth 0 holds the stages still: all-pass keeps the level, so vibrato is about the input's
        // level and the chorus about twice it or less.
        let vibrato = run(1.0);
        assert!((vibrato - 0.3).abs() < 0.03, "vibrato level {vibrato}");
        assert!(run(0.0) > vibrato * 1.05);
    }

    #[test]
    fn rotary_swings_the_level_and_the_rotors_take_time_to_speed_up() {
        let mut m = Modulation::new(SR);
        m.set_controls(ModulationControls {
            on: true,
            kind: ModulationKind::Rotary,
            rate_hz: 0.7,
            depth: 1.0,
            tone: 0.5,
            mix: 1.0,
        });
        m.reset();
        let x = tone(96_000);
        let mut y = x.clone();
        m.process(&mut y);
        assert!(y.iter().all(|v| v.is_finite() && v.abs() < 1.5));
        // The 440 Hz note sits in the drum band: its level must wander over the turns.
        let peak = |a: &[f32]| a.iter().fold(0.0_f32, |p, v| p.max(v.abs()));
        let blocks: Vec<f32> = y[24_000..].chunks(2_400).map(peak).collect();
        let (lo, hi) = blocks
            .iter()
            .fold((f32::MAX, f32::MIN), |(l, h), v| (l.min(*v), h.max(*v)));
        assert!(hi > lo * 1.1, "level should swing, got {lo}..{hi}");
        // Asking for the fast speed does not change it at once.
        m.set_controls(ModulationControls {
            on: true,
            kind: ModulationKind::Rotary,
            rate_hz: 6.0,
            depth: 1.0,
            tone: 0.5,
            mix: 1.0,
        });
        assert!(m.speeds[0].current() < 1.0);
    }

    #[test]
    fn changing_type_keeps_the_output_finite() {
        let mut m = Modulation::new(SR);
        m.set_controls(ModulationControls {
            on: true,
            ..Default::default()
        });
        m.reset();
        let mut y = tone(2400);
        m.process(&mut y);
        m.set_controls(ModulationControls {
            on: true,
            kind: ModulationKind::Flanger,
            ..Default::default()
        });
        let mut y = tone(9600);
        m.process(&mut y);
        assert_eq!(m.active, ModulationKind::Flanger);
        assert!(y.iter().all(|v| v.is_finite()));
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
