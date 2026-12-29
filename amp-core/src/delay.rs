//! The delay block, after the cabinet, at the host's rate: the repeats carry the whole amp sound
//! and stay clear of its saturation, where a studio or an effects loop puts a delay. Three kinds
//! share the controls and the feedback loop:
//!
//! ```text
//!   in ──┬───────────────────────────────────────────────── + ── out
//!        │                                                  │
//!        └─ send ─ + ─ engine (Time) ─ Tone ─ loop high-pass ┴─ Mix
//!                  │                                     │
//!                  └────────────── Feedback ─────────────┘
//! ```
//!
//! - **Analog** (reference: bucket-brigade pedals such as the DM-2 and the Memory Man): the
//!   signal goes through an anti-aliasing low-pass, is sampled by the bucket-brigade chip at its
//!   own clock, travels along the chip's buckets and is smoothed by a reconstruction low-pass.
//!   Time sets the clock, as the pot does on the pedal: long delays clock slowly, so the repeats
//!   get darker and alias, and turning Time bends the pitch. The two filters are solved in
//!   continuous time at each clock edge (the method of Holters and Parker, DAFx 2018), so the
//!   chip runs at its real clock without resampling the audio.
//! - **Tape** (reference: tape echoes such as the Space Echo and the Echoplex): the record head
//!   saturates the tape, the playback head passes a band (the lows and the highs fall away), the
//!   tape speed wanders (slow wow, faster flutter) and follows the Time knob with the inertia of
//!   the motor, so a change slides in pitch over most of a second.
//! - **Digital**: a clean line, read between samples; the Tone low-pass and a soft clip are the
//!   only colour.
//!
//! The rest is common:
//! - **Feedback** sends the repeat back in. Every pass goes through the Tone low-pass and a
//!   high-pass at 90 Hz, so later repeats get darker and thinner, and through the engine's soft
//!   saturation, so at full Feedback the repeats hold instead of growing without end.
//! - **Tone** moves the low-pass from 1.2 kHz to 16 kHz. The analog and tape originals have no
//!   such knob: at 10 only their own circuit shapes the sound.
//! - **Mix** is the repeats' share of the sum, from dry to the repeats alone ([`crate::mix::effect_gains`]).
//! - **Off** stops sending into the line; repeats already in it fade on their own (trails). With
//!   nothing ever sent the output is the input, sample for sample.

use std::f64::consts::{FRAC_PI_2, PI, TAU};

use crate::Smoothed;
use crate::mix::effect_gains;

/// The Time parameter's range, in milliseconds. Each kind clamps it to its own range
/// ([`DelayKind::time_range`]).
pub const TIME_MS_RANGE: (f32, f32) = (20.0, 2_000.0);
pub const DEFAULT_TIME_MS: f32 = 380.0;

/// The tone low-pass at Tone 0 and 10.
const TONE_HZ: (f32, f32) = (1_200.0, 16_000.0);
/// High-pass in the feedback path: the lows do not pile up over the repeats.
const LOOP_HIGH_PASS_HZ: f32 = 90.0;
/// Time for the knobs, the on/off fade and the fade when the kind changes.
const SMOOTH_MS: f32 = 20.0;
/// Filter coefficients follow the smoothed Tone every this many samples.
const UPDATE_EVERY: u32 = 16;

/// How the repeats are made.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DelayKind {
    /// Bucket-brigade chip between two low-passes.
    #[default]
    Analog,
    /// Tape loop between a record and a playback head.
    Tape,
    /// A clean digital line.
    Digital,
}

impl DelayKind {
    pub const ALL: [DelayKind; 3] = [DelayKind::Analog, DelayKind::Tape, DelayKind::Digital];

    pub fn display_name(self) -> &'static str {
        match self {
            DelayKind::Analog => "Analog",
            DelayKind::Tape => "Tape",
            DelayKind::Digital => "Digital",
        }
    }

    /// The delay times the kind can make, in milliseconds. Two 4096-stage chips in a row reach
    /// 600 ms with the clock still above 6.8 kHz; a tape echo's heads and motor span about
    /// 50 ms to a second.
    pub fn time_range(self) -> (f32, f32) {
        match self {
            DelayKind::Analog => (20.0, 600.0),
            DelayKind::Tape => (50.0, 1_000.0),
            DelayKind::Digital => TIME_MS_RANGE,
        }
    }

    /// How long a change of Time takes: the analog pedal's pot moves the clock almost at once,
    /// the tape motor has inertia.
    fn glide_ms(self) -> f32 {
        match self {
            DelayKind::Analog => 60.0,
            DelayKind::Tape => 600.0,
            DelayKind::Digital => 100.0,
        }
    }
}

/// The block's controls. Knobs `0.0..=1.0` (the panel's 0–10); Time in milliseconds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DelayControls {
    pub on: bool,
    pub kind: DelayKind,
    pub time_ms: f32,
    pub feedback: f32,
    pub tone: f32,
    pub mix: f32,
}

impl Default for DelayControls {
    fn default() -> Self {
        Self {
            on: false,
            kind: DelayKind::default(),
            time_ms: DEFAULT_TIME_MS,
            feedback: 0.35,
            tone: 0.7,
            mix: 0.25,
        }
    }
}

impl DelayControls {
    pub fn clamped(self) -> Self {
        let knob = |v: f32, default: f32| {
            if v.is_nan() {
                default
            } else {
                v.clamp(0.0, 1.0)
            }
        };
        let d = Self::default();
        Self {
            time_ms: if self.time_ms.is_nan() {
                d.time_ms
            } else {
                self.time_ms.clamp(TIME_MS_RANGE.0, TIME_MS_RANGE.1)
            },
            feedback: knob(self.feedback, d.feedback),
            tone: knob(self.tone, d.tone),
            mix: knob(self.mix, d.mix),
            ..self
        }
    }
}

/// Where a Time knob sits, `0.0..=1.0`, for `ms`: the scale is logarithmic, so short slapbacks
/// and long echoes get the same room.
pub fn time_to_knob(ms: f32) -> f32 {
    let (lo, hi) = TIME_MS_RANGE;
    ((ms.clamp(lo, hi) / lo).ln() / (hi / lo).ln()).clamp(0.0, 1.0)
}

/// The Time, in milliseconds, of a knob at `knob`. The inverse of [`time_to_knob`].
pub fn knob_to_time(knob: f32) -> f32 {
    let (lo, hi) = TIME_MS_RANGE;
    lo * (hi / lo).powf(knob.clamp(0.0, 1.0))
}

#[derive(Debug, Clone)]
pub struct Delay {
    sample_rate: f32,
    controls: DelayControls,
    /// The kind sounding now; it follows `controls.kind` after a short fade.
    active: DelayKind,
    time: Smoothed,
    feedback: Smoothed,
    tone: Smoothed,
    /// The repeats' gain, and the dry signal's: whole when off, while the repeats fade out.
    wet: Smoothed,
    dry: Smoothed,
    send: Smoothed,
    /// Fades the block out and in again when the kind changes.
    fade: Smoothed,
    fade_now: f32,
    tone_lp: OnePole,
    loop_hp: OnePole,
    /// The last repeat, fed back on the next sample.
    repeat: f32,
    clock: u32,
    line: Line,
    bbd: Bbd,
    tape: Tape,
}

impl Delay {
    /// Sizes the lines for the longest Time. Allocates: call off the audio thread.
    pub fn new(sample_rate: f32) -> Self {
        let c = DelayControls::default();
        let mut d = Self {
            sample_rate,
            controls: c,
            active: c.kind,
            time: Smoothed::new(c.time_ms, c.kind.glide_ms(), sample_rate),
            feedback: Smoothed::new(c.feedback, SMOOTH_MS, sample_rate),
            tone: Smoothed::new(c.tone, SMOOTH_MS, sample_rate),
            wet: Smoothed::new(effect_gains(c.mix).0, SMOOTH_MS, sample_rate),
            dry: Smoothed::new(1.0, SMOOTH_MS, sample_rate),
            send: Smoothed::new(0.0, SMOOTH_MS, sample_rate),
            fade: Smoothed::new(1.0, SMOOTH_MS / 2.0, sample_rate),
            fade_now: 1.0,
            tone_lp: OnePole::default(),
            loop_hp: OnePole::default(),
            repeat: 0.0,
            clock: 0,
            line: Line::default(),
            bbd: Bbd::new(sample_rate as f64),
            tape: Tape::default(),
        };
        d.set_sample_rate(sample_rate);
        d
    }

    /// Resizes the lines and clears them. Allocates: call off the audio thread.
    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate;
        self.line.resize(TIME_MS_RANGE.1 * 1e-3 * sample_rate);
        self.bbd = Bbd::new(sample_rate as f64);
        self.tape.set_sample_rate(sample_rate);
        self.time.set_time(self.active.glide_ms(), sample_rate);
        for s in [
            &mut self.feedback,
            &mut self.tone,
            &mut self.wet,
            &mut self.dry,
            &mut self.send,
        ] {
            s.set_time(SMOOTH_MS, sample_rate);
        }
        self.fade.set_time(SMOOTH_MS / 2.0, sample_rate);
        self.loop_hp.set(LOOP_HIGH_PASS_HZ, sample_rate);
        self.set_tone(self.tone.target());
    }

    pub fn controls(&self) -> DelayControls {
        self.controls
    }

    /// Takes effect smoothly. Real-time safe.
    pub fn set_controls(&mut self, controls: DelayControls) {
        let c = controls.clamped();
        self.controls = c;
        self.time.set_target(self.time_for(self.active));
        self.feedback.set_target(c.feedback);
        self.tone.set_target(c.tone);
        let (wet, dry) = effect_gains(c.mix);
        self.wet.set_target(wet);
        self.dry.set_target(if c.on { dry } else { 1.0 });
        self.send.set_target(if c.on { 1.0 } else { 0.0 });
        self.fade
            .set_target(if c.kind == self.active { 1.0 } else { 0.0 });
    }

    fn time_for(&self, kind: DelayKind) -> f32 {
        let (lo, hi) = kind.time_range();
        self.controls.time_ms.clamp(lo, hi)
    }

    /// Empties the lines and jumps to the controls. Real-time safe.
    pub fn reset(&mut self) {
        self.active = self.controls.kind;
        self.time.set_time(self.active.glide_ms(), self.sample_rate);
        self.time.set_target(self.time_for(self.active));
        self.fade.set_target(1.0);
        for s in [
            &mut self.time,
            &mut self.feedback,
            &mut self.tone,
            &mut self.wet,
            &mut self.dry,
            &mut self.send,
            &mut self.fade,
        ] {
            s.snap();
        }
        self.fade_now = 1.0;
        self.clear();
        self.set_tone(self.tone.target());
    }

    fn clear(&mut self) {
        self.line.clear();
        self.bbd.clear();
        self.tape.clear();
        self.tone_lp.reset();
        self.loop_hp.reset();
        self.repeat = 0.0;
    }

    fn set_tone(&mut self, tone: f32) {
        let hz = TONE_HZ.0 * (TONE_HZ.1 / TONE_HZ.0).powf(tone);
        self.tone_lp.set(hz, self.sample_rate);
    }

    /// Process a block in place. Real-time safe.
    pub fn process(&mut self, block: &mut [f32]) {
        let to_samples = self.sample_rate * 1e-3;
        for sample in block.iter_mut() {
            // A new kind starts once the old one has faded out, with empty lines.
            if self.active != self.controls.kind && self.fade_now < 1e-4 {
                self.active = self.controls.kind;
                self.clear();
                self.time.set_time(self.active.glide_ms(), self.sample_rate);
                self.time.set_target(self.time_for(self.active));
                self.time.snap();
                self.fade.set_target(1.0);
            }
            let x = *sample;
            let delay = self.time.next_value() * to_samples;
            let feedback = self.feedback.next_value();
            let wet = self.wet.next_value();
            let dry = self.dry.next_value();
            let send = self.send.next_value();
            let tone = self.tone.next_value();
            self.fade_now = self.fade.next_value();
            self.clock += 1;
            if self.clock >= UPDATE_EVERY {
                self.clock = 0;
                self.set_tone(tone);
            }

            let mut into = self.fade_now * send * x + feedback * self.repeat;
            if into.abs() < 1e-20 {
                into = 0.0;
            }
            let echo = match self.active {
                DelayKind::Digital => self.line.process(soft_clip(into, 1.0), delay),
                DelayKind::Analog => self.bbd.process(into, delay),
                DelayKind::Tape => self.tape.process(&mut self.line, into, delay),
            };
            let repeat = self.loop_hp.high(self.tone_lp.low(echo));
            self.repeat = if repeat.abs() < 1e-20 { 0.0 } else { repeat };
            *sample = dry * x + self.fade_now * wet * repeat;
        }
    }
}

/// Saturates smoothly towards ±`level`; nearly linear well below it.
#[inline]
fn soft_clip(x: f32, level: f32) -> f32 {
    level * (x / level).tanh()
}

/// A one-pole filter: low-pass, and the high-pass as what it leaves.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct OnePole {
    a: f32,
    s: f32,
}

impl OnePole {
    pub(crate) fn set(&mut self, hz: f32, sample_rate: f32) {
        let hz = hz.min(sample_rate * 0.45);
        self.a = 1.0 - (-(TAU as f32) * hz / sample_rate).exp();
    }

    #[inline]
    pub(crate) fn low(&mut self, x: f32) -> f32 {
        self.s += self.a * (x - self.s);
        self.s
    }

    #[inline]
    pub(crate) fn high(&mut self, x: f32) -> f32 {
        x - self.low(x)
    }

    pub(crate) fn reset(&mut self) {
        self.s = 0.0;
    }
}

/// A delay line read between samples (four-point Hermite).
#[derive(Debug, Clone, Default)]
pub(crate) struct Line {
    /// A power of two long, so the write position wraps with a mask.
    buf: Vec<f32>,
    write: usize,
}

impl Line {
    pub(crate) fn resize(&mut self, longest: f32) {
        let len = (longest.ceil() as usize + 8).next_power_of_two();
        self.buf = vec![0.0; len];
        self.write = 0;
    }

    pub(crate) fn clear(&mut self) {
        self.buf.fill(0.0);
        self.write = 0;
    }

    /// Reads `delay` samples back, then writes `x`.
    #[inline]
    pub(crate) fn process(&mut self, x: f32, delay: f32) -> f32 {
        let read = self.tap(delay);
        self.push(x);
        read
    }

    /// Writes `x`: the next [`Line::tap`] sees it one sample back.
    #[inline]
    pub(crate) fn push(&mut self, x: f32) {
        self.buf[self.write] = x;
        self.write = (self.write + 1) & (self.buf.len() - 1);
    }

    /// The sample `back` samples ago, up to the line's length: cheaper than [`Line::tap`].
    #[inline]
    pub(crate) fn at(&self, back: usize) -> f32 {
        let len = self.buf.len();
        self.buf[self.write.wrapping_sub(back) & (len - 1)]
    }

    /// Reads `delay` samples back from the last pushed sample (between samples, Hermite).
    #[inline]
    pub(crate) fn tap(&self, delay: f32) -> f32 {
        let delay = delay.clamp(2.0, (self.buf.len() - 4) as f32);
        let whole = delay as usize;
        let t = delay - whole as f32;
        let (y0, y1, y2, y3) = (
            self.at(whole - 1),
            self.at(whole),
            self.at(whole + 1),
            self.at(whole + 2),
        );
        let c1 = 0.5 * (y2 - y0);
        let c2 = y0 - 2.5 * y1 + 2.0 * y2 - 0.5 * y3;
        let c3 = 0.5 * (y3 - y0) + 1.5 * (y1 - y2);
        ((c3 * t + c2) * t + c1) * t + y1
    }
}

/// A complex number, for the filters' poles.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct C {
    re: f64,
    im: f64,
}

impl C {
    const ONE: C = C::new(1.0, 0.0);

    const fn new(re: f64, im: f64) -> Self {
        Self { re, im }
    }

    fn exp(self) -> Self {
        let m = self.re.exp();
        Self::new(m * self.im.cos(), m * self.im.sin())
    }

    fn inv(self) -> Self {
        let d = self.re * self.re + self.im * self.im;
        Self::new(self.re / d, -self.im / d)
    }
}

impl std::ops::Add for C {
    type Output = C;
    fn add(self, o: C) -> C {
        C::new(self.re + o.re, self.im + o.im)
    }
}

impl std::ops::Sub for C {
    type Output = C;
    fn sub(self, o: C) -> C {
        C::new(self.re - o.re, self.im - o.im)
    }
}

impl std::ops::Mul for C {
    type Output = C;
    fn mul(self, o: C) -> C {
        C::new(
            self.re * o.re - self.im * o.im,
            self.re * o.im + self.im * o.re,
        )
    }
}

impl std::ops::Mul<f64> for C {
    type Output = C;
    fn mul(self, k: f64) -> C {
        C::new(self.re * k, self.im * k)
    }
}

/// Stages of the bucket-brigade line: two 4096-stage chips in a row, each moving a sample one
/// stage per half clock, so a sample spends `STAGES / 2` clock periods in the line.
const BBD_STAGES: usize = 8_192;
const BBD_SAMPLES: usize = BBD_STAGES / 2;
/// Corner of the anti-aliasing and of the reconstruction low-pass: fourth-order Butterworth
/// each (typical values for these pedals' filters, around half the clock at the longest time).
const BBD_FILTER_HZ: f64 = 3_400.0;
/// Level at which the chip's buckets saturate (1.0 is 0 dBFS).
const BBD_CLIP: f32 = 1.2;

/// A low-pass as a sum of complex one-pole sections, `H(s) = Σ 2·Re(r / (s − p))` over one pole
/// of each conjugate pair. With the input held over a sample, each section has an exact
/// solution at any instant, which is how the chip's clock edges fall between audio samples.
#[derive(Debug, Clone, Copy, Default)]
struct Sections {
    /// Poles in rad/s, `r / p` for each, and `e^{pT}` for one audio sample.
    p: [C; 2],
    r_over_p: [C; 2],
    step: [C; 2],
}

impl Sections {
    /// A fourth-order Butterworth low-pass at `hz`.
    fn butterworth4(hz: f64, sample_period: f64) -> Self {
        let wc = TAU * hz;
        let poles: [C; 4] = std::array::from_fn(|k| {
            let angle = FRAC_PI_2 + (2 * k + 1) as f64 * PI / 8.0;
            C::new(wc * angle.cos(), wc * angle.sin())
        });
        let residue = |k: usize| {
            let mut d = C::ONE;
            for (j, pj) in poles.iter().enumerate() {
                if j != k {
                    d = d * (poles[k] - *pj);
                }
            }
            d.inv() * wc.powi(4)
        };
        // Poles 0 and 1 are in the upper half plane; 3 and 2 are their conjugates.
        let p = [poles[0], poles[1]];
        let r_over_p = [residue(0) * p[0].inv(), residue(1) * p[1].inv()];
        let step = p.map(|p| (p * sample_period).exp());
        Self { p, r_over_p, step }
    }
}

/// The bucket-brigade engine: anti-aliasing filter, the chip at its clock, reconstruction
/// filter.
#[derive(Debug, Clone)]
struct Bbd {
    sample_period: f64,
    input: Sections,
    output: Sections,
    in_state: [C; 2],
    out_state: [C; 2],
    buckets: Vec<f32>,
    index: usize,
    /// The chip's output, held between clock edges.
    held: f32,
    /// Time to the next clock edge, in audio samples.
    phase: f64,
}

impl Bbd {
    fn new(sample_rate: f64) -> Self {
        let t = 1.0 / sample_rate;
        Self {
            sample_period: t,
            input: Sections::butterworth4(BBD_FILTER_HZ, t),
            output: Sections::butterworth4(BBD_FILTER_HZ, t),
            in_state: [C::default(); 2],
            out_state: [C::default(); 2],
            buckets: vec![0.0; BBD_SAMPLES],
            index: 0,
            held: 0.0,
            phase: 0.0,
        }
    }

    fn clear(&mut self) {
        self.in_state = [C::default(); 2];
        self.out_state = [C::default(); 2];
        self.buckets.fill(0.0);
        self.index = 0;
        self.held = 0.0;
        self.phase = 0.0;
    }

    /// One audio sample in, held over the sample; the reconstruction filter's output at its end.
    /// `delay` in audio samples sets the clock.
    fn process(&mut self, x: f32, delay: f32) -> f32 {
        let t = self.sample_period;
        let u = x as f64;
        // Clock period in audio samples.
        let period = (delay as f64 / BBD_SAMPLES as f64).max(1e-3);
        let held_before = self.held as f64;
        let mut steps = [C::default(); 2];
        while self.phase < 1.0 {
            let tau = self.phase * t;
            // The anti-aliasing filter's output at the edge.
            let mut sampled = 0.0;
            for i in 0..2 {
                let e = (self.input.p[i] * tau).exp();
                let x_tau = e * self.in_state[i] + (e - C::ONE) * self.input.r_over_p[i] * u;
                sampled += 2.0 * x_tau.re;
            }
            let out = self.buckets[self.index];
            self.buckets[self.index] = soft_clip(sampled as f32, BBD_CLIP);
            self.index = (self.index + 1) % BBD_SAMPLES;
            // The held output steps at the edge; the reconstruction filter sees the step for the
            // rest of the sample.
            let delta = (out - self.held) as f64;
            self.held = out;
            for (i, s) in steps.iter_mut().enumerate() {
                let e = (self.output.p[i] * (t - tau)).exp();
                *s = *s + (e - C::ONE) * self.output.r_over_p[i] * delta;
            }
            self.phase += period;
        }
        self.phase -= 1.0;
        let mut y = 0.0;
        for (i, step) in steps.into_iter().enumerate() {
            let e = self.input.step[i];
            self.in_state[i] = e * self.in_state[i] + (e - C::ONE) * self.input.r_over_p[i] * u;
            let e = self.output.step[i];
            self.out_state[i] =
                e * self.out_state[i] + (e - C::ONE) * self.output.r_over_p[i] * held_before + step;
            y += 2.0 * self.out_state[i].re;
        }
        y as f32
    }
}

/// A second-order section (state variable, topology-preserving): low-pass and high-pass.
#[derive(Debug, Clone, Copy, Default)]
struct Svf {
    g: f32,
    k: f32,
    s1: f32,
    s2: f32,
}

impl Svf {
    fn set(&mut self, hz: f32, q: f32, sample_rate: f32) {
        let hz = hz.min(sample_rate * 0.45);
        self.g = (std::f32::consts::PI * hz / sample_rate).tan();
        self.k = 1.0 / q;
    }

    /// (low-pass, high-pass) outputs for `x`.
    #[inline]
    fn process(&mut self, x: f32) -> (f32, f32) {
        let Self { g, k, s1, s2 } = *self;
        let hp = (x - (k + g) * s1 - s2) / (1.0 + g * (g + k));
        let bp = g * hp + s1;
        let lp = g * bp + s2;
        self.s1 = g * hp + bp;
        self.s2 = g * bp + lp;
        (lp, hp)
    }

    fn reset(&mut self) {
        self.s1 = 0.0;
        self.s2 = 0.0;
    }
}

/// The playback head's band, typical of tape echoes: the lows fall below 70 Hz, the highs above
/// 5 kHz, steeply (fourth order) and with a small rise at the corner.
const TAPE_LOW_HZ: f32 = 70.0;
const TAPE_HIGH_HZ: f32 = 5_000.0;
const TAPE_HIGH_Q: [f32; 2] = [1.0, 0.54];
/// The level the tape saturates towards, and how hard the record head drives it.
const TAPE_CLIP: f32 = 0.9;
const TAPE_DRIVE: f32 = 1.4;
/// Speed wander, as a fraction of the delay: slow random wow, a faster flutter at the capstan.
const WOW_DEPTH: f32 = 0.0025;
const WOW_HZ: f32 = 1.0;
const FLUTTER_DEPTH: f32 = 0.0006;
const FLUTTER_HZ: f32 = 6.5;

/// The tape engine: record head saturation, the tape (a delay line whose speed wanders), the
/// playback head's band.
#[derive(Debug, Clone, Default)]
struct Tape {
    sample_rate: f32,
    head_low: Svf,
    head_high: [Svf; 2],
    /// Two one-pole low-passes on white noise: the wow.
    wow: [OnePole; 2],
    wow_scale: f32,
    noise: u32,
    flutter_phase: f32,
}

impl Tape {
    fn set_sample_rate(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate;
        self.head_low
            .set(TAPE_LOW_HZ, std::f32::consts::FRAC_1_SQRT_2, sample_rate);
        for (section, q) in self.head_high.iter_mut().zip(TAPE_HIGH_Q) {
            section.set(TAPE_HIGH_HZ, q, sample_rate);
        }
        for w in &mut self.wow {
            w.set(WOW_HZ, sample_rate);
        }
        // Brings the filtered noise to about unit deviation: uniform noise has a deviation of
        // 1/√3, and two small one-poles in a row keep √a / 2 of it.
        let a = self.wow[0].a;
        self.wow_scale = 2.0 * 3f32.sqrt() / a.sqrt();
        self.clear();
    }

    fn clear(&mut self) {
        self.head_low.reset();
        for section in &mut self.head_high {
            section.reset();
        }
        for w in &mut self.wow {
            w.reset();
        }
        self.noise = 0x9e37_79b9;
        self.flutter_phase = 0.0;
    }

    fn process(&mut self, line: &mut Line, x: f32, delay: f32) -> f32 {
        // xorshift32: white noise without allocation or locks.
        self.noise ^= self.noise << 13;
        self.noise ^= self.noise >> 17;
        self.noise ^= self.noise << 5;
        let white = self.noise as f32 / u32::MAX as f32 * 2.0 - 1.0;
        let first = self.wow[0].low(white);
        let wow = self.wow[1].low(first) * self.wow_scale;
        self.flutter_phase += FLUTTER_HZ / self.sample_rate;
        if self.flutter_phase >= 1.0 {
            self.flutter_phase -= 1.0;
        }
        let flutter = (self.flutter_phase * TAU as f32).sin();
        let speed = 1.0 + WOW_DEPTH * wow.clamp(-3.0, 3.0) + FLUTTER_DEPTH * flutter;
        let recorded = soft_clip(x * TAPE_DRIVE, TAPE_CLIP) / TAPE_DRIVE;
        let played = line.process(recorded, delay * speed);
        let (_, without_lows) = self.head_low.process(played);
        let (half, _) = self.head_high[0].process(without_lows);
        let (band, _) = self.head_high[1].process(half);
        band
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    fn delay(controls: DelayControls) -> Delay {
        let mut d = Delay::new(SR);
        d.set_controls(controls);
        d.reset();
        d
    }

    fn on(kind: DelayKind) -> DelayControls {
        DelayControls {
            on: true,
            kind,
            ..DelayControls::default()
        }
    }

    fn sine(hz: f32, amp: f32, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| amp * (TAU as f32 * hz * i as f32 / SR).sin())
            .collect()
    }

    /// The loudest sample in `x[from..to]` and where it is.
    fn peak(x: &[f32], from: usize, to: usize) -> (usize, f32) {
        x[from..to]
            .iter()
            .enumerate()
            .map(|(i, v)| (i + from, v.abs()))
            .fold((0, 0.0), |a, b| if b.1 > a.1 { b } else { a })
    }

    /// A short burst at `hz` under a Hann window (so its edges add no other frequencies), then
    /// silence.
    fn burst(hz: f32, n: usize) -> Vec<f32> {
        let mut x = sine(hz, 0.5, n);
        for (i, v) in x.iter_mut().enumerate() {
            *v *= if i < 960 {
                (std::f32::consts::PI * i as f32 / 960.0).sin().powi(2)
            } else {
                0.0
            };
        }
        x
    }

    /// The first repeat's level relative to the burst, with no feedback and Tone open.
    fn repeat_gain(kind: DelayKind, hz: f32, time_ms: f32) -> f32 {
        let mut d = delay(DelayControls {
            time_ms,
            feedback: 0.0,
            mix: 0.5,
            tone: 1.0,
            ..on(kind)
        });
        let n = ((time_ms * 1e-3 + 0.2) * SR) as usize;
        let mut y = burst(hz, n);
        d.process(&mut y);
        let t = (time_ms * 1e-3 * SR) as usize;
        peak(&y, t, n).1 / 0.5
    }

    #[test]
    fn off_leaves_the_signal_untouched() {
        for kind in DelayKind::ALL {
            let mut d = delay(DelayControls {
                kind,
                ..DelayControls::default()
            });
            let x = sine(220.0, 0.8, 48_000);
            let mut y = x.clone();
            d.process(&mut y);
            assert_eq!(x, y, "{kind:?}");
        }
    }

    #[test]
    fn at_full_mix_only_the_repeats_pass_until_it_is_off() {
        for kind in DelayKind::ALL {
            let c = DelayControls {
                time_ms: 250.0,
                mix: 1.0,
                ..on(kind)
            };
            let mut d = delay(c);
            let mut y = burst(500.0, 48_000);
            d.process(&mut y);
            let t = (0.25 * SR) as usize;
            assert!(peak(&y, 0, t - 50).1 < 1e-3, "{kind:?}");
            assert!(peak(&y, t, t + 1_400).1 > 0.3, "{kind:?}");
            d.set_controls(DelayControls { on: false, ..c });
            d.process(&mut vec![0.0; 240_000]);
            let x = burst(500.0, 4_800);
            let mut y = x.clone();
            d.process(&mut y);
            assert!(x.iter().zip(&y).all(|(a, b)| (a - b).abs() < 1e-3));
        }
    }

    #[test]
    fn the_repeat_comes_after_the_time() {
        for kind in DelayKind::ALL {
            let mut d = delay(DelayControls {
                time_ms: 250.0,
                feedback: 0.0,
                mix: 0.5,
                tone: 1.0,
                ..on(kind)
            });
            let mut y = burst(500.0, 48_000);
            d.process(&mut y);
            let t = (0.25 * SR) as usize;
            // Nothing between the note and the repeat.
            assert!(peak(&y, 1_400, t - 50).1 < 2e-3, "{kind:?}");
            // The repeat, about as loud as the note (Mix at half)...
            let (_, level) = peak(&y, t, t + 1_400);
            assert!(level > 0.3 && level < 0.6, "{kind:?} {level}");
            // ...and no second one without feedback.
            assert!(peak(&y, 2 * t + 600, 2 * t + 1_000).1 < 5e-3, "{kind:?}");
        }
    }

    #[test]
    fn feedback_brings_fading_repeats() {
        for kind in DelayKind::ALL {
            let mut d = delay(DelayControls {
                time_ms: 200.0,
                feedback: 0.5,
                mix: 0.5,
                ..on(kind)
            });
            let mut y = burst(500.0, 48_000);
            d.process(&mut y);
            let t = (0.2 * SR) as usize;
            let levels: Vec<f32> = (1..4).map(|k| peak(&y, k * t, k * t + 1_400).1).collect();
            assert!(levels[0] > 0.2, "{kind:?} {levels:?}");
            for pair in levels.windows(2) {
                assert!(
                    pair[1] < pair[0] * 0.8 && pair[1] > pair[0] * 0.15,
                    "{kind:?} {levels:?}"
                );
            }
        }
    }

    #[test]
    fn full_feedback_stays_bounded() {
        for kind in DelayKind::ALL {
            let mut d = delay(DelayControls {
                time_ms: 60.0,
                feedback: 1.0,
                mix: 0.5,
                tone: 1.0,
                ..on(kind)
            });
            let mut y = sine(440.0, 1.0, 10 * 48_000);
            d.process(&mut y);
            assert!(y.iter().all(|v| v.is_finite() && v.abs() < 3.0), "{kind:?}");
        }
    }

    #[test]
    fn tone_darkens_the_repeats() {
        let level = |tone: f32| {
            let mut d = delay(DelayControls {
                time_ms: 100.0,
                feedback: 0.0,
                mix: 0.5,
                tone,
                ..on(DelayKind::Digital)
            });
            let mut y = burst(6_000.0, 24_000);
            d.process(&mut y);
            peak(&y, 4_800, 9_000).1
        };
        let (dark, bright) = (level(0.0), level(1.0));
        assert!(dark < bright * 0.3, "dark {dark} bright {bright}");
    }

    #[test]
    fn analog_and_tape_lose_the_highs_digital_keeps_them() {
        for kind in [DelayKind::Analog, DelayKind::Tape] {
            let mids = repeat_gain(kind, 800.0, 200.0);
            let highs = repeat_gain(kind, 9_000.0, 200.0);
            assert!(mids > 0.7 && mids < 1.3, "{kind:?} {mids}");
            assert!(highs < 0.1 * mids, "{kind:?} mids {mids} highs {highs}");
        }
        let highs = repeat_gain(DelayKind::Digital, 9_000.0, 200.0);
        assert!(highs > 0.7, "{highs}");
    }

    #[test]
    fn analog_clock_follows_the_time() {
        // The repeat lands at Time whatever the clock, from fast (20 ms) to slow (600 ms).
        for time_ms in [20.0, 80.0, 600.0] {
            let mut d = delay(DelayControls {
                time_ms,
                feedback: 0.0,
                mix: 0.5,
                tone: 1.0,
                ..on(DelayKind::Analog)
            });
            let mut x = vec![0.0; ((time_ms * 1e-3 + 0.05) * SR) as usize];
            // A click, smoothed by the filters into a short pulse.
            x[0] = 1.0;
            d.process(&mut x);
            let t = (time_ms * 1e-3 * SR) as usize;
            let (at, _) = peak(&x, 10, x.len());
            // The filters add a fraction of a millisecond; a slow clock adds up to one period.
            let late = at as f32 - t as f32;
            assert!(
                (0.0..0.002 * SR).contains(&late),
                "{time_ms} ms: {late} samples late"
            );
        }
    }

    #[test]
    fn tape_speed_wanders() {
        // A steady tone comes back with its period wobbling; on the digital line it does not.
        let wobble = |kind: DelayKind| {
            let mut d = delay(DelayControls {
                time_ms: 300.0,
                feedback: 0.0,
                mix: 0.5,
                tone: 1.0,
                ..on(kind)
            });
            let n = 4 * 48_000;
            let mut y = sine(1_000.0, 0.3, n);
            let dry = y.clone();
            d.process(&mut y);
            let wet: Vec<f32> = y.iter().zip(&dry).map(|(a, b)| a - b).collect();
            let crossings: Vec<f32> = wet[48_000..]
                .windows(2)
                .enumerate()
                .filter(|(_, w)| w[0] < 0.0 && w[1] >= 0.0)
                .map(|(i, w)| i as f32 + w[0] / (w[0] - w[1]))
                .collect();
            let periods: Vec<f32> = crossings.windows(2).map(|c| c[1] - c[0]).collect();
            let mean = periods.iter().sum::<f32>() / periods.len() as f32;
            (periods.iter().map(|p| (p - mean).powi(2)).sum::<f32>() / periods.len() as f32).sqrt()
        };
        let (tape, digital) = (wobble(DelayKind::Tape), wobble(DelayKind::Digital));
        assert!(tape > 0.002 && tape < 0.5, "tape {tape}");
        assert!(digital < tape * 0.2, "digital {digital} tape {tape}");
    }

    #[test]
    fn turning_off_lets_the_repeats_fade() {
        for kind in DelayKind::ALL {
            let mut d = delay(DelayControls {
                time_ms: 100.0,
                feedback: 0.6,
                mix: 0.5,
                ..on(kind)
            });
            let mut y = burst(500.0, 4_800);
            d.process(&mut y);
            d.set_controls(DelayControls {
                on: false,
                ..d.controls()
            });
            // Repeats of the first note keep coming...
            let mut tail = vec![0.0; 4_800];
            d.process(&mut tail);
            assert!(peak(&tail, 0, 4_800).1 > 0.05, "{kind:?}");
            // ...but a new note is not repeated.
            let mut later = vec![0.0; 10 * 48_000];
            d.process(&mut later);
            let mut note = burst(500.0, 48_000);
            d.process(&mut note);
            assert!(peak(&note, 2_400, 48_000).1 < 1e-3, "{kind:?}");
        }
    }

    #[test]
    fn turning_time_while_playing_glides() {
        for kind in DelayKind::ALL {
            let mut d = delay(DelayControls {
                time_ms: 400.0,
                feedback: 0.7,
                mix: 0.45,
                ..on(kind)
            });
            let mut x = sine(330.0, 0.5, 48_000);
            d.process(&mut x);
            d.set_controls(DelayControls {
                time_ms: 60.0,
                ..d.controls()
            });
            let mut y = sine(330.0, 0.5, 48_000);
            d.process(&mut y);
            let worst = y
                .windows(2)
                .map(|w| (w[1] - w[0]).abs())
                .fold(0.0, f32::max);
            assert!(worst < 0.3, "{kind:?} {worst}");
        }
    }

    #[test]
    fn changing_kind_while_playing_does_not_click() {
        let mut d = delay(DelayControls {
            feedback: 0.7,
            mix: 0.5,
            ..on(DelayKind::Tape)
        });
        let mut x = sine(330.0, 0.5, 48_000);
        d.process(&mut x);
        for kind in [DelayKind::Analog, DelayKind::Digital, DelayKind::Tape] {
            d.set_controls(DelayControls {
                kind,
                ..d.controls()
            });
            let mut y = sine(330.0, 0.5, 24_000);
            d.process(&mut y);
            let worst = y
                .windows(2)
                .map(|w| (w[1] - w[0]).abs())
                .fold(0.0, f32::max);
            assert!(worst < 0.3, "{kind:?} {worst}");
        }
    }

    #[test]
    fn wow_has_about_unit_deviation() {
        let mut tape = Tape::default();
        tape.set_sample_rate(SR);
        let mut line = Line::default();
        line.resize(SR);
        let n = 60 * 48_000;
        let mut sum2 = 0.0f64;
        for _ in 0..n {
            tape.process(&mut line, 0.0, 1_000.0);
            let w = (tape.wow[1].s * tape.wow_scale) as f64;
            sum2 += w * w;
        }
        let dev = (sum2 / n as f64).sqrt();
        assert!(dev > 0.5 && dev < 2.0, "{dev}");
    }

    #[test]
    fn time_knob_round_trips() {
        for ms in [20.0, 100.0, 380.0, 1_000.0, 2_000.0] {
            assert!(
                (knob_to_time(time_to_knob(ms)) - ms).abs() < ms * 1e-4,
                "{ms}"
            );
        }
        assert_eq!(time_to_knob(TIME_MS_RANGE.0), 0.0);
        assert!((time_to_knob(TIME_MS_RANGE.1) - 1.0).abs() < 1e-6);
        assert!((knob_to_time(0.5) - 200.0).abs() < 1e-2);
    }

    #[test]
    fn works_at_every_rate() {
        for sr in [44_100.0, 96_000.0, 192_000.0] {
            for kind in DelayKind::ALL {
                let mut d = Delay::new(sr);
                d.set_controls(DelayControls {
                    time_ms: 2_000.0,
                    feedback: 0.8,
                    ..on(kind)
                });
                d.reset();
                let mut y: Vec<f32> = (0..2 * sr as usize)
                    .map(|i| (i as f32 * 0.05).sin() * 0.5)
                    .collect();
                d.process(&mut y);
                assert!(y.iter().all(|v| v.is_finite()), "{sr} {kind:?}");
            }
        }
    }
}
