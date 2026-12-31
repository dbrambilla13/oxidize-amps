//! The modulation block, after the cabinet like the delay: effects that move a short delay, a phase
//! or a level around the signal. One block with a type selector and one set of controls; each type
//! uses the ones its original has, under the original's names, and holds the rest where the
//! original has them ([`ModulationControls::as_built`]). The models are in this module's
//! files; the tremolo is short enough to live here.
//!
//! **Mix** goes from the dry signal to the effect alone. At 5 the two are equal, as in the pedals
//! that sum them (chorus, flanger, phaser, detune, vibe): the notches are as deep as they get. At
//! 10 the chorus and the vibe become a vibrato. The tremolo and the rotary replace the signal, so
//! they are complete at 10.
//!
//! **Off** fades the effect out in 20 ms; with the block never turned on the output equals the
//! input, sample for sample.

mod chorus;
mod detune;
mod flanger;
mod phase;
mod rotary;

pub use detune::CENTS as DETUNE_CENTS;

use std::f32::consts::{FRAC_PI_2, TAU};

use crate::Smoothed;
use crate::delay::OnePole;
use chorus::Chorus;
use detune::Detune;
use flanger::Flanger;
use phase::{Phaser, Vibe};
use rotary::Rotary;

/// The Rate parameter's range, in Hz.
pub const RATE_HZ: (f32, f32) = (0.1, 10.0);
pub const DEFAULT_RATE_HZ: f32 = 0.8;
/// The horn's two speeds, in Hz: 48 and 400 rpm.
const ROTARY_HZ: (f32, f32) = (0.8, 400.0 / 60.0);
const SMOOTH_MS: f32 = 20.0;
/// Fade when the type changes, in ms.
const FADE_MS: f32 = 10.0;
/// High-pass in the regeneration loop: the lows do not pile up.
const LOOP_HIGH_PASS_HZ: f32 = 100.0;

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

/// The block's controls. Knobs `0.0..=1.0` (the panel's 0–10); Rate in Hz. A type ignores the ones
/// its original lacks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ModulationControls {
    pub on: bool,
    pub kind: ModulationKind,
    pub rate_hz: f32,
    pub depth: f32,
    pub tone: f32,
    pub mix: f32,
    /// The original's switch: the flanger's Filter Matrix, the phaser's Script, the vibe's
    /// Vibrato, the rotary's Fast.
    pub switch: bool,
    /// The flanger's sum: upside down, as the Mistress has it, or in phase.
    pub invert: bool,
    /// The vibe's Volume.
    pub volume: f32,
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
            switch: false,
            invert: false,
            volume: 1.0,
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
            volume: knob(self.volume, d.volume),
            ..self
        }
    }

    /// What the original does with these settings: its switch turned into the values it stands
    /// for, and the controls it lacks held where it has them.
    fn as_built(self) -> Self {
        let d = Self::default();
        let volume = d.volume;
        match self.kind {
            ModulationKind::Chorus => Self {
                tone: d.tone,
                volume,
                ..self
            },
            ModulationKind::Phaser => Self {
                depth: 1.0,
                tone: if self.switch { 0.0 } else { d.tone },
                volume,
                ..self
            },
            ModulationKind::Flanger | ModulationKind::Detune => Self { volume, ..self },
            ModulationKind::Tremolo => Self {
                tone: d.tone,
                mix: 1.0,
                volume,
                ..self
            },
            ModulationKind::Vibe => Self {
                tone: d.tone,
                mix: if self.switch { 1.0 } else { 0.5 },
                ..self
            },
            ModulationKind::Rotary => Self {
                rate_hz: if self.switch {
                    ROTARY_HZ.1
                } else {
                    ROTARY_HZ.0
                },
                depth: 1.0,
                mix: 1.0,
                volume,
                ..self
            },
        }
    }
}

/// The knobs as they are at one sample, smoothed.
#[derive(Debug, Clone, Copy)]
struct Knobs {
    rate: f32,
    depth: f32,
    color: f32,
}

/// Triangle wave, -1 to 1, in step with a sine of the same phase (`0.0..1.0`).
#[inline]
fn triangle(phase: f32) -> f32 {
    1.0 - 4.0 * ((phase + 0.25).fract() - 0.5).abs()
}

/// Tremolo (reference: the tremolo of 1960s American amps): the level swings from full down to
/// `1 - Depth`. Color bends the wave from a round sine towards a chop, as opto circuits sound.
#[inline]
fn tremolo(x: f32, phase: f32, k: Knobs) -> f32 {
    // A steeper `tanh` squares the sine; divided by its own peak to stay within 1.
    let steep = 1.0 + 7.0 * k.color;
    let wave = (steep * (TAU * phase).sin()).tanh() / steep.tanh();
    x * (1.0 - k.depth * 0.5 * (1.0 + wave))
}

/// Regeneration around a delay or a chain of all-passes, shared by the flanger and the phaser.
#[derive(Debug, Clone, Default)]
struct Resonance {
    fed_back: f32,
    high_pass: OnePole,
}

impl Resonance {
    fn new(sample_rate: f32) -> Self {
        let mut r = Self::default();
        r.high_pass.set(LOOP_HIGH_PASS_HZ, sample_rate);
        r
    }

    fn clear(&mut self) {
        self.fed_back = 0.0;
        self.high_pass.reset();
    }

    /// Runs `effect` in the loop. Returns the wet signal and the level for the sum with the dry.
    /// `sign` −1 turns the effect upside down, in the sum and in the loop: the resonances stay on
    /// the peaks.
    #[inline]
    fn process(
        &mut self,
        x: f32,
        amount: f32,
        sign: f32,
        effect: impl FnOnce(f32) -> f32,
    ) -> (f32, f32) {
        // Only what is fed back is soft-clipped: it bounds the loop and leaves the input clean.
        let back = sign * amount * self.fed_back;
        let y = effect(x + back);
        self.fed_back = self.high_pass.high(y).tanh();
        // With `back` in the sum too the notches stay full at any amount: the dry side of the sum
        // is then the same signal that enters the effect.
        (sign * y + back, (1.0 - amount * amount).sqrt())
    }
}

#[derive(Debug, Clone)]
pub struct Modulation {
    sample_rate: f32,
    controls: ModulationControls,
    /// The type sounding now; it follows `controls.kind` after a short fade.
    active: ModulationKind,
    fade: Smoothed,
    /// Off and already cleared: nothing to do until it is turned on.
    idle: bool,
    rate: Smoothed,
    depth: Smoothed,
    color: Smoothed,
    mix: Smoothed,
    /// 1 with the flanger's sweep stopped, 0 sweeping.
    held: Smoothed,
    /// The flanger's sign, 1 or −1.
    sign: Smoothed,
    /// As a gain.
    volume: Smoothed,
    /// 1 on, 0 off.
    amount: Smoothed,
    /// The LFO's position, `0.0..1.0`.
    phase: f32,
    chorus: Chorus,
    flanger: Flanger,
    phaser: Phaser,
    detune: Detune,
    vibe: Vibe,
    rotary: Rotary,
    /// In a stereo block, which side this is.
    side: Option<Place>,
}

/// A side of a stereo block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    Left,
    Right,
}

impl Modulation {
    /// Sizes the lines. Allocates: call off the audio thread.
    pub fn new(sample_rate: f32) -> Self {
        let c = ModulationControls::default();
        let s = |v| Smoothed::new(v, SMOOTH_MS, sample_rate);
        let mut m = Self {
            sample_rate,
            controls: c,
            active: c.kind,
            fade: Smoothed::new(1.0, FADE_MS, sample_rate),
            idle: false,
            rate: s(c.rate_hz),
            depth: s(c.depth),
            color: s(c.tone),
            mix: s(c.mix),
            held: s(0.0),
            sign: s(1.0),
            volume: s(c.volume),
            amount: s(0.0),
            phase: 0.0,
            chorus: Chorus::new(sample_rate),
            flanger: Flanger::new(sample_rate),
            phaser: Phaser::default(),
            detune: Detune::default(),
            vibe: Vibe::default(),
            rotary: Rotary::new(),
            side: None,
        };
        m.set_sample_rate(sample_rate);
        m
    }

    /// Resizes the lines and clears them. Allocates: call off the audio thread.
    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate;
        for s in self.knobs() {
            s.set_time(SMOOTH_MS, sample_rate);
        }
        self.fade.set_time(FADE_MS, sample_rate);
        self.chorus = Chorus::new(sample_rate);
        self.flanger = Flanger::new(sample_rate);
        self.phaser.resize(sample_rate);
        self.detune.resize(sample_rate);
        self.vibe.resize(sample_rate);
        self.rotary.resize(sample_rate);
        self.reset();
    }

    pub fn controls(&self) -> ModulationControls {
        self.controls
    }

    /// Takes effect smoothly. Real-time safe.
    pub fn set_controls(&mut self, controls: ModulationControls) {
        let c = controls.clamped();
        self.controls = c;
        let c = c.as_built();
        self.rate.set_target(c.rate_hz);
        self.rotary.set_rate(c.rate_hz);
        self.depth.set_target(c.depth);
        self.color.set_target(c.tone);
        self.mix.set_target(c.mix);
        self.held.set_target(if c.switch { 1.0 } else { 0.0 });
        self.sign.set_target(if c.invert { -1.0 } else { 1.0 });
        // Squared: an audio-taper pot, near enough.
        self.volume.set_target(c.volume * c.volume);
        self.amount.set_target(if c.on { 1.0 } else { 0.0 });
        self.fade
            .set_target(if c.kind == self.active { 1.0 } else { 0.0 });
    }

    /// Empties the lines and jumps to the controls. Real-time safe.
    pub fn reset(&mut self) {
        self.active = self.controls.kind;
        self.set_controls(self.controls);
        for s in self.knobs() {
            s.snap();
        }
        self.fade.snap();
        self.rotary.snap();
        self.phase = 0.0;
        self.clear();
    }

    fn knobs(&mut self) -> [&mut Smoothed; 8] {
        [
            &mut self.rate,
            &mut self.depth,
            &mut self.color,
            &mut self.mix,
            &mut self.held,
            &mut self.sign,
            &mut self.volume,
            &mut self.amount,
        ]
    }

    fn clear(&mut self) {
        self.chorus.clear();
        self.flanger.clear();
        self.phaser.clear();
        self.detune.clear();
        self.vibe.clear();
        self.rotary.clear();
    }

    /// Process a mono block in place. Real-time safe.
    pub fn process(&mut self, block: &mut [f32]) {
        self.run(block, None);
    }

    /// Process a stereo block in place, a side with each of the two; both must have had the same
    /// controls and resets. Real-time safe.
    pub fn process_stereo([l, r]: &mut [Self; 2], left: &mut [f32], right: &mut [f32]) {
        l.run(left, Some(Place::Left));
        r.run(right, Some(Place::Right));
    }

    /// How far the right side's sweep runs ahead of the left's: opposite ways where that widens
    /// most (a voice above the note against one below; one side loud while the other is quiet),
    /// a quarter turn where the sweep moves notches.
    #[inline]
    fn ahead(&self) -> f32 {
        match (self.side, self.active) {
            (Some(Place::Right), ModulationKind::Chorus | ModulationKind::Tremolo) => 0.5,
            (Some(Place::Right), _) => 0.25,
            _ => 0.0,
        }
    }

    fn run(&mut self, block: &mut [f32], side: Option<Place>) {
        if self.side != side {
            self.side = side;
            self.rotary.set_side(match side {
                None => 0.0,
                Some(Place::Left) => -1.0,
                Some(Place::Right) => 1.0,
            });
        }
        for sample in block.iter_mut() {
            // A new type starts once the old one has faded out, with an empty line.
            if self.active != self.controls.kind && self.fade.current() < 1e-4 {
                self.active = self.controls.kind;
                self.clear();
                self.fade.set_target(1.0);
            }
            let k = Knobs {
                rate: self.rate.next_value(),
                depth: self.depth.next_value(),
                color: self.color.next_value(),
            };
            let mix = self.mix.next_value();
            let held = self.held.next_value();
            let sign = self.sign.next_value();
            let volume = self.volume.next_value();
            let amount = self.amount.next_value() * self.fade.next_value();
            if amount < 1e-4 && self.amount.target() == 0.0 {
                // Fully off: keep the lines empty and pass the input untouched.
                if !self.idle {
                    self.clear();
                    self.idle = true;
                }
                continue;
            }
            self.idle = false;
            self.phase = (self.phase + k.rate / self.sample_rate).fract();
            let (x, phase) = (*sample, (self.phase + self.ahead()).fract());
            let (wet, level) = match self.active {
                ModulationKind::Chorus => (self.chorus.process(x, phase, k), 1.0),
                ModulationKind::Flanger => self.flanger.process(x, phase, held, sign, k),
                ModulationKind::Phaser => self.phaser.process(x, phase, k),
                ModulationKind::Detune => (self.detune.process(x, side, k), 1.0),
                ModulationKind::Tremolo => (tremolo(x, phase, k), 1.0),
                ModulationKind::Vibe => (self.vibe.process(x, phase, k), 1.0),
                ModulationKind::Rotary => (self.rotary.process(x, k), 1.0),
            };
            let (wet_gain, dry_gain) = match self.active {
                // Still the same signal, only moved: a straight crossfade keeps the level.
                ModulationKind::Tremolo | ModulationKind::Rotary => (mix, 1.0 - mix),
                // A second voice: equal power, so turning the pedal on does not make it louder.
                _ => (FRAC_PI_2 * mix).sin_cos(),
            };
            let y = volume * level * (dry_gain * x + wet_gain * wet);
            *sample = x + amount * (y - x);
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
            ..Default::default()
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

    /// Runs `x` through a block set to `c`.
    fn run(c: ModulationControls, x: &[f32]) -> Vec<f32> {
        let mut m = Modulation::new(SR);
        m.set_controls(ModulationControls { on: true, ..c });
        m.reset();
        let mut y = x.to_vec();
        m.process(&mut y);
        y
    }

    fn sine(hz: f32, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| 0.3 * (TAU * (hz * i as f32 / SR).fract()).sin())
            .collect()
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
    }

    /// Lowest and highest level over 10 ms windows, once settled.
    fn level_range(y: &[f32]) -> (f32, f32) {
        y[9_600..]
            .chunks(480)
            .map(rms)
            .fold((f32::MAX, 0.0), |(lo, hi), v| (lo.min(v), hi.max(v)))
    }

    #[test]
    fn triangle_is_in_step_with_the_sine() {
        for (phase, want) in [(0.0, 0.0), (0.25, 1.0), (0.5, 0.0), (0.75, -1.0)] {
            assert!((triangle(phase) - want).abs() < 1e-6, "at {phase}");
        }
    }

    #[test]
    fn phaser_cuts_deep_notches_with_any_regeneration() {
        for color in [0.0, 1.0] {
            let mut p = Phaser::default();
            p.resize(SR);
            // Held still at 530 Hz, four equal stages cancel at tan(22.5 deg) times that.
            let k = Knobs {
                rate: 0.0,
                depth: 0.0,
                color,
            };
            let y: Vec<f32> = sine(530.0 * 0.41421, 24_000)
                .into_iter()
                .map(|x| {
                    let (wet, level) = p.process(x, 0.0, k);
                    level * (x + wet)
                })
                .collect();
            let level = rms(&y[12_000..]);
            assert!(level < 0.02, "notch at color {color}: {level}");
        }
    }

    #[test]
    fn detuned_voices_do_not_flutter() {
        // One voice alone (two would beat): its level holds through every splice.
        for hz in [82.4, 110.0, 196.0, 440.0] {
            let mut d = Detune::default();
            d.resize(SR);
            let k = Knobs {
                rate: 0.8,
                depth: 1.0,
                color: 0.0,
            };
            let y: Vec<f32> = sine(hz, 96_000)
                .into_iter()
                .map(|x| d.process_voices(x, k)[0])
                .collect();
            let windows: Vec<f32> = y[9_600..].chunks(2_400).map(rms).collect();
            let lo = windows.iter().copied().fold(f32::MAX, f32::min);
            assert!(lo > 0.8 * 0.3 / 2.0_f32.sqrt(), "{hz} Hz drops to {lo}");
        }
    }

    #[test]
    fn vibe_throbs_a_little_on_vibrato_and_cancels_on_chorus() {
        let at = |switch| {
            let c = ModulationControls {
                kind: ModulationKind::Vibe,
                rate_hz: 2.0,
                depth: 1.0,
                switch,
                ..Default::default()
            };
            level_range(&run(c, &tone(48_000)))
        };
        let (lo, hi) = at(true);
        assert!(hi / lo > 1.02 && hi / lo < 1.6, "vibrato {lo}..{hi}");
        let (lo, hi) = at(false);
        assert!(hi / lo > 2.0, "chorus {lo}..{hi}");
    }

    #[test]
    fn rotary_level_peaks_as_the_horn_faces_the_mic() {
        let c = ModulationControls {
            kind: ModulationKind::Rotary,
            tone: 1.0,
            switch: true,
            ..Default::default()
        };
        let y = run(c, &sine(3_000.0, 48_000));
        // A turn is 7164 samples: facing at the start, away in the middle.
        let facing = rms(&y[35_580..36_060]);
        let away = rms(&y[39_162..39_642]);
        assert!(facing > 1.8 * away, "facing {facing}, away {away}");
    }

    #[test]
    fn rotors_take_time_to_speed_up_and_the_drum_takes_longer() {
        let mut r = Rotary::new();
        r.resize(SR);
        r.set_rate(0.8);
        r.snap();
        r.set_rate(6.7);
        let k = Knobs {
            rate: 6.7,
            depth: 1.0,
            color: 0.5,
        };
        for _ in 0..SR as usize {
            r.process(0.1, k);
        }
        let (horn, drum) = r.speeds();
        assert!(horn > 5.5 && drum < 4.0, "after 1 s: {horn} and {drum} Hz");
    }

    #[test]
    fn switching_the_pedal_on_keeps_the_loudness() {
        // Noise as dark as a guitar cabinet: every type at the panel's defaults stays within 3 dB of the dry signal.
        let mut seed = 1_u32;
        let mut cab = OnePole::default();
        cab.set(1_000.0, SR);
        let x: Vec<f32> = (0..96_000)
            .map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                cab.low(seed as f32 / u32::MAX as f32 - 0.5)
            })
            .collect();
        for kind in ModulationKind::ALL {
            let c = ModulationControls {
                kind,
                ..Default::default()
            };
            let db = 20.0 * (rms(&run(c, &x)) / rms(&x)).log10();
            assert!(db.abs() < 3.0, "{kind:?}: {db} dB");
        }
    }

    #[test]
    fn controls_the_original_lacks_do_nothing() {
        use ModulationKind::*;
        // Rate, depth, color, mix, switch, volume, invert: which ones each type has.
        let has = |kind| match kind {
            Chorus => [true, true, false, true, false, false, false],
            Flanger => [true, true, true, true, true, false, true],
            Phaser => [true, false, false, true, true, false, false],
            Detune => [false, true, true, true, false, false, false],
            Tremolo => [true, true, false, false, false, false, false],
            Vibe => [true, true, false, false, true, true, false],
            Rotary => [false, false, true, false, true, false, false],
        };
        let x = tone(24_000);
        for kind in ModulationKind::ALL {
            let c = ModulationControls {
                kind,
                ..Default::default()
            };
            let changed = [
                ModulationControls { rate_hz: 3.0, ..c },
                ModulationControls { depth: 0.9, ..c },
                ModulationControls { tone: 0.1, ..c },
                ModulationControls { mix: 0.9, ..c },
                ModulationControls { switch: true, ..c },
                ModulationControls { volume: 0.5, ..c },
                ModulationControls { invert: true, ..c },
            ];
            let y = run(c, &x);
            for (i, (other, has)) in changed.into_iter().zip(has(kind)).enumerate() {
                assert_eq!(run(other, &x) != y, has, "{kind:?}, control {i}");
            }
        }
    }

    #[test]
    fn filter_matrix_holds_the_sweep_still() {
        let c = |switch| ModulationControls {
            kind: ModulationKind::Flanger,
            rate_hz: 2.0,
            switch,
            ..Default::default()
        };
        let (lo, hi) = level_range(&run(c(false), &tone(48_000)));
        assert!(hi / lo > 1.5, "sweeping {lo}..{hi}");
        let (lo, hi) = level_range(&run(c(true), &tone(48_000)));
        assert!(hi / lo < 1.05, "held {lo}..{hi}");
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
    fn stereo_sides_move_apart_and_survive_the_sum_to_mono() {
        let x = sine(440.0, 96_000);
        for kind in ModulationKind::ALL {
            let c = ModulationControls {
                on: true,
                kind,
                rate_hz: 3.0,
                depth: 0.3,
                ..Default::default()
            };
            let mut pair = [(); 2].map(|()| Modulation::new(SR));
            for m in &mut pair {
                m.set_controls(c);
                m.reset();
            }
            let (mut l, mut r) = (x.clone(), x.clone());
            Modulation::process_stereo(&mut pair, &mut l, &mut r);
            let half = |sign: f32| -> Vec<f32> {
                let sides = l.iter().zip(&r).skip(9_600);
                sides.map(|(l, r)| 0.5 * (l + sign * r)).collect()
            };
            let (middle, side) = (rms(&half(1.0)), rms(&half(-1.0)));
            assert!(side > 0.05 * middle, "{kind:?} is as narrow as mono");
            let db = 20.0 * (middle / rms(&run(c, &x)[9_600..])).log10();
            assert!(db.abs() < 4.0, "{kind:?}: {db} dB in mono");
        }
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
