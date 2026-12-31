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
//!   magnetises the tape, which keeps a memory of where it was (hysteresis, after Jiles and
//!   Atherton), up to three playback heads read it and pass a band (the lows and the highs fall
//!   away), the tape speed wanders without ever repeating itself and follows the Time knob with
//!   the inertia of the motor, so a change slides in pitch over seconds.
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
//! - **Ping-pong** (stereo only) sums the two sides into the left line and crosses the feedback:
//!   the repeats alternate, left first.
//! - **Off** stops sending into the line; repeats already in it fade on their own (trails). With
//!   nothing ever sent the output is the input, sample for sample.

use std::f32::consts::SQRT_2;
use std::f64::consts::TAU;

use crate::Smoothed;
use crate::bbd::{Bbd, LowPass, soft_clip};
use crate::mix::effect_gains;
use crate::oversample::Doubler;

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
    /// the tape motor has inertia, and brakes slower than it speeds up (the time constants
    /// measured on a Space Echo by Downing and Terjesen).
    fn glide_ms(self, longer: bool) -> f32 {
        match self {
            DelayKind::Analog => 60.0,
            DelayKind::Tape if longer => 1_890.0,
            DelayKind::Tape => 1_070.0,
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
    /// Which playback heads of the Tape sound, from the nearest. Time is the last one's.
    pub heads: [bool; 3],
    /// In a stereo block the repeats go from one side to the other, starting from the left.
    pub ping_pong: bool,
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
            heads: [false, false, true],
            ping_pong: false,
        }
    }
}

impl DelayControls {
    /// The heads' gains; with all of them off the last one plays.
    fn head_gains(&self) -> [f32; 3] {
        let [a, b, c] = self.heads;
        [a, b, c || !(a || b)].map(|on| if on { 1.0 } else { 0.0 })
    }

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
    /// Each tape head's gain.
    heads: [Smoothed; 3],
    /// How much of each repeat crosses to the other side.
    cross: Smoothed,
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
            time: Smoothed::new(c.time_ms, c.kind.glide_ms(false), sample_rate),
            feedback: Smoothed::new(c.feedback, SMOOTH_MS, sample_rate),
            tone: Smoothed::new(c.tone, SMOOTH_MS, sample_rate),
            wet: Smoothed::new(effect_gains(c.mix).0, SMOOTH_MS, sample_rate),
            dry: Smoothed::new(1.0, SMOOTH_MS, sample_rate),
            send: Smoothed::new(0.0, SMOOTH_MS, sample_rate),
            heads: c
                .head_gains()
                .map(|g| Smoothed::new(g, SMOOTH_MS, sample_rate)),
            cross: Smoothed::new(0.0, SMOOTH_MS, sample_rate),
            fade: Smoothed::new(1.0, SMOOTH_MS / 2.0, sample_rate),
            fade_now: 1.0,
            tone_lp: OnePole::default(),
            loop_hp: OnePole::default(),
            repeat: 0.0,
            clock: 0,
            line: Line::default(),
            bbd: bbd(sample_rate),
            tape: Tape::new(sample_rate),
        };
        d.set_sample_rate(sample_rate);
        d
    }

    /// Resizes the lines and clears them. Allocates: call off the audio thread.
    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate;
        self.line.resize(TIME_MS_RANGE.1 * 1e-3 * sample_rate);
        self.bbd = bbd(sample_rate);
        self.tape = Tape::new(sample_rate);
        self.time.set_time(self.active.glide_ms(false), sample_rate);
        for s in [
            &mut self.feedback,
            &mut self.tone,
            &mut self.wet,
            &mut self.dry,
            &mut self.send,
            &mut self.cross,
        ]
        .into_iter()
        .chain(&mut self.heads)
        {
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
        self.set_time();
        for (s, g) in self.heads.iter_mut().zip(c.head_gains()) {
            s.set_target(g);
        }
        self.feedback.set_target(c.feedback);
        self.tone.set_target(c.tone);
        let (wet, dry) = effect_gains(c.mix);
        self.wet.set_target(wet);
        self.dry.set_target(if c.on { dry } else { 1.0 });
        self.send.set_target(if c.on { 1.0 } else { 0.0 });
        self.cross.set_target(if c.ping_pong { 1.0 } else { 0.0 });
        self.fade
            .set_target(if c.kind == self.active { 1.0 } else { 0.0 });
    }

    fn set_time(&mut self) {
        let time = self.time_for(self.active);
        let glide = self.active.glide_ms(time > self.time.current());
        self.time.set_time(glide, self.sample_rate);
        self.time.set_target(time);
    }

    fn time_for(&self, kind: DelayKind) -> f32 {
        let (lo, hi) = kind.time_range();
        self.controls.time_ms.clamp(lo, hi)
    }

    /// Empties the lines and jumps to the controls. Real-time safe.
    pub fn reset(&mut self) {
        self.active = self.controls.kind;
        self.set_time();
        self.fade.set_target(1.0);
        for s in [
            &mut self.time,
            &mut self.feedback,
            &mut self.tone,
            &mut self.wet,
            &mut self.dry,
            &mut self.send,
            &mut self.cross,
            &mut self.fade,
        ]
        .into_iter()
        .chain(&mut self.heads)
        {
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

    /// Process a mono block in place. Real-time safe.
    pub fn process(&mut self, block: &mut [f32]) {
        for sample in block.iter_mut() {
            *sample = self.step(*sample, *sample, 1.0);
        }
    }

    /// Process a stereo block in place, a side with each of the two; both must have had the same
    /// controls and resets. Real-time safe.
    pub fn process_stereo([l, r]: &mut [Self; 2], left: &mut [f32], right: &mut [f32]) {
        for (a, b) in left.iter_mut().zip(right) {
            // Ping-pong: both sides go into the left line, and each line feeds the other. A
            // repeat is then on one side only, so it is as loud as it was on two.
            let (cross, _) = (l.cross.next_value(), r.cross.next_value());
            let gain = 1.0 + cross * (SQRT_2 - 1.0);
            let into = *a + cross * 0.5 * (*b - *a);
            (*a, *b) = (l.step(*a, into, gain), r.step(*b, *b * (1.0 - cross), gain));
            let across = cross * (r.repeat - l.repeat);
            l.repeat += across;
            r.repeat -= across;
        }
    }

    /// One sample: the dry signal `x`, what goes into the line, and the repeats' gain.
    #[inline]
    fn step(&mut self, x: f32, input: f32, gain: f32) -> f32 {
        // A new kind starts once the old one has faded out, with empty lines.
        if self.active != self.controls.kind && self.fade_now < 1e-4 {
            self.active = self.controls.kind;
            self.clear();
            self.set_time();
            self.time.snap();
            self.fade.set_target(1.0);
        }
        let delay = self.time.next_value() * self.sample_rate * 1e-3;
        let feedback = self.feedback.next_value();
        let wet = self.wet.next_value();
        let dry = self.dry.next_value();
        let send = self.send.next_value();
        let tone = self.tone.next_value();
        let mut heads = [0.0; 3];
        for (g, s) in heads.iter_mut().zip(&mut self.heads) {
            *g = s.next_value();
        }
        self.fade_now = self.fade.next_value();
        self.clock += 1;
        if self.clock >= UPDATE_EVERY {
            self.clock = 0;
            self.set_tone(tone);
        }

        // Several heads together feed back their mean, so that Feedback keeps its range.
        let feedback = match self.active {
            DelayKind::Tape => feedback / heads.iter().sum::<f32>().max(1.0),
            _ => feedback,
        };
        let mut into = self.fade_now * send * input + feedback * self.repeat;
        if into.abs() < 1e-20 {
            into = 0.0;
        }
        let echo = match self.active {
            DelayKind::Digital => self.line.process(soft_clip(into, 1.0), delay),
            DelayKind::Analog => self.bbd.process(into, delay),
            DelayKind::Tape => self.tape.process(&mut self.line, into, delay, heads),
        };
        let repeat = self.loop_hp.high(self.tone_lp.low(echo));
        self.repeat = if repeat.abs() < 1e-20 { 0.0 } else { repeat };
        dry * x + self.fade_now * wet * gain * repeat
    }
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

/// Two 4096-stage chips in a row: a sample spends half as many clock periods in the line.
const BBD_SAMPLES: usize = 2 * 4_096 / 2;
/// Corner of the anti-aliasing and of the reconstruction low-pass, fourth order each (typical
/// values for these pedals' filters, around half the clock at the longest time).
const BBD_FILTER_HZ: f64 = 3_400.0;

fn bbd(sample_rate: f32) -> Bbd {
    let filter = LowPass::Fourth(BBD_FILTER_HZ);
    Bbd::new(BBD_SAMPLES, filter, filter, sample_rate)
}

/// A second-order section (state variable, topology-preserving): low-pass and high-pass.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Svf {
    g: f32,
    k: f32,
    s1: f32,
    s2: f32,
}

impl Svf {
    pub(crate) fn set(&mut self, hz: f32, q: f32, sample_rate: f32) {
        let hz = hz.min(sample_rate * 0.45);
        self.g = (std::f32::consts::PI * hz / sample_rate).tan();
        self.k = 1.0 / q;
    }

    /// (low-pass, high-pass) outputs for `x`.
    #[inline]
    pub(crate) fn process(&mut self, x: f32) -> (f32, f32) {
        let Self { g, k, s1, s2 } = *self;
        let hp = (x - (k + g) * s1 - s2) / (1.0 + g * (g + k));
        let bp = g * hp + s1;
        let lp = g * bp + s2;
        self.s1 = g * hp + bp;
        self.s2 = g * bp + lp;
        (lp, hp)
    }

    pub(crate) fn reset(&mut self) {
        self.s1 = 0.0;
        self.s2 = 0.0;
    }
}

/// The playback head's band, typical of tape echoes: the lows fall below 70 Hz, the highs above
/// 5 kHz, steeply (fourth order) and with a small rise at the corner.
const TAPE_LOW_HZ: f32 = 70.0;
const TAPE_HIGH_HZ: f32 = 5_000.0;
const TAPE_HIGH_Q: [f32; 2] = [1.0, 0.54];
/// The heads' distances from the record head, as parts of the last one's (a Space Echo's go up to
/// 177, 337 and 489 ms).
pub const HEADS: [f32; 3] = [0.362, 0.69, 1.0];
/// How hard the record head drives the tape: its field is 1 where the tape is well saturated.
const TAPE_DRIVE: f32 = 1.5;
/// The tape's magnetisation (Jiles and Atherton's model without the coupling between domains, which
/// is 2% of the field on tape): the steepness of the curve, the field that moves the domains, and
/// the part of the magnetisation that follows the field without memory. The last two are ours: the
/// published figures are of a tape without the bias every recorder adds, which narrows the loop.
const TAPE_SHAPE: f64 = 1.0 / 3.0;
const TAPE_COERCIVITY: f64 = 0.2;
const TAPE_REVERSIBLE: f64 = 0.7;
/// Brings a repeat at playing level back to the level that went in.
const TAPE_MAKEUP: f32 = 1.33;
/// The transport's wander (typical figures of tape echoes, not measured on one). The drift is slow
/// and random, below 1 Hz as on the Space Echo, and lengthens the whole path: a fraction of the
/// delay. The pinch roller and the capstan go round and bend the pitch by a fraction, each turn a
/// little different; their speed is the tape's, so it falls as Time grows.
const DRIFT_DEPTH: f32 = 0.0025;
const DRIFT_HZ: f32 = 1.0;
const TURNS: [(f32, f32); 2] = [(2.5, 0.002), (26.0, 0.001)];
/// The Time at which they turn at those speeds. A Space Echo's motor goes 2.6 times as fast as at
/// its slowest, so beyond that the speeds stay.
const TURNS_AT_MS: f32 = 380.0;

/// The tape under the record head: what it keeps depends on where the field came from. Between
/// two samples the field moves in a straight line, so the domains follow it exactly.
#[derive(Debug, Clone, Copy, Default)]
struct Hysteresis {
    field: f64,
    domains: f64,
}

impl Hysteresis {
    #[inline]
    fn process(&mut self, field: f64) -> f64 {
        let moved = field - self.field;
        self.field = field;
        // The Langevin function: where the domains would settle.
        let x = field / TAPE_SHAPE;
        let settled = if x.abs() < 1e-2 {
            x / 3.0
        } else {
            1.0 / x.tanh() - 1.0 / x
        };
        let pull = settled - self.domains;
        // A field turning back does not push them further away.
        if pull * moved > 0.0 {
            self.domains += pull * (1.0 - (-moved.abs() / TAPE_COERCIVITY).exp());
        }
        TAPE_REVERSIBLE * settled + (1.0 - TAPE_REVERSIBLE) * self.domains
    }
}

/// The tape engine: record head, the tape (a delay line whose speed wanders), the playback heads
/// and their band.
#[derive(Debug, Clone)]
struct Tape {
    sample_rate: f32,
    record: Hysteresis,
    /// The record head runs four times as fast: its corners fold otherwise.
    faster: [Doubler; 2],
    head_low: Svf,
    head_high: [Svf; 2],
    /// Two one-pole low-passes on white noise: the drift.
    drift: [OnePole; 2],
    drift_scale: f32,
    noise: u32,
    turns: [f32; 2],
}

impl Tape {
    fn new(sample_rate: f32) -> Self {
        let mut tape = Self {
            sample_rate,
            record: Hysteresis::default(),
            faster: [Doubler::new(), Doubler::new()],
            head_low: Svf::default(),
            head_high: Default::default(),
            drift: Default::default(),
            drift_scale: 0.0,
            noise: 0,
            turns: [0.0; 2],
        };
        tape.head_low
            .set(TAPE_LOW_HZ, std::f32::consts::FRAC_1_SQRT_2, sample_rate);
        for (section, q) in tape.head_high.iter_mut().zip(TAPE_HIGH_Q) {
            section.set(TAPE_HIGH_HZ, q, sample_rate);
        }
        for w in &mut tape.drift {
            w.set(DRIFT_HZ, sample_rate);
        }
        // Brings the filtered noise to about unit deviation: uniform noise has a deviation of
        // 1/√3, and two small one-poles in a row keep √a / 2 of it.
        tape.drift_scale = 2.0 * 3f32.sqrt() / tape.drift[0].a.sqrt();
        tape.clear();
        tape
    }

    fn clear(&mut self) {
        self.record = Hysteresis::default();
        self.faster.iter_mut().for_each(Doubler::reset);
        self.head_low.reset();
        for section in &mut self.head_high {
            section.reset();
        }
        for w in &mut self.drift {
            w.reset();
        }
        self.noise = 0x9e37_79b9;
        self.turns = [0.0; 2];
    }

    fn process(&mut self, line: &mut Line, x: f32, delay: f32, heads: [f32; 3]) -> f32 {
        // xorshift32: white noise without allocation or locks.
        self.noise ^= self.noise << 13;
        self.noise ^= self.noise >> 17;
        self.noise ^= self.noise << 5;
        let white = self.noise as f32 / u32::MAX as f32 * 2.0 - 1.0;
        let once = self.drift[0].low(white);
        let drift = (self.drift[1].low(once) * self.drift_scale).clamp(-3.0, 3.0);
        // The turns are uneven too.
        let uneven = 0.3 * drift;
        let speed = (TURNS_AT_MS * 1e-3 * self.sample_rate / delay.max(1.0)).clamp(0.6, 1.6);
        let mut wander = 0.0;
        for (phase, (hz, bend)) in self.turns.iter_mut().zip(TURNS) {
            let step = hz * speed * (1.0 + 0.2 * uneven) / self.sample_rate;
            *phase = (*phase + step).fract();
            // The path that bends the pitch by that much, in samples.
            let path = bend * (1.0 + uneven) / (TAU as f32 * hz * speed) * self.sample_rate;
            wander += path * (TAU as f32 * *phase).sin();
        }

        let (record, [first, second]) = (&mut self.record, &mut self.faster);
        let recorded = first.process(f64::from(x * TAPE_DRIVE), |x| {
            second.process(x, |x| record.process(x))
        });
        line.push(recorded as f32 * (TAPE_MAKEUP / TAPE_DRIVE));
        let mut played = 0.0;
        for (place, gain) in HEADS.into_iter().zip(heads) {
            if gain > 1e-4 {
                let path = delay * place * (1.0 + DRIFT_DEPTH * drift) + wander;
                played += gain * line.tap(path + 1.0);
            }
        }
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

    /// Each head gives its own repeat, at the distances of a Space Echo's, and none selected plays
    /// the last.
    #[test]
    fn tape_heads_make_a_rhythm() {
        let repeats = |heads: [bool; 3]| {
            let mut d = delay(DelayControls {
                time_ms: 489.0,
                feedback: 0.0,
                mix: 1.0,
                heads,
                ..on(DelayKind::Tape)
            });
            let mut y = burst(500.0, 48_000);
            d.process(&mut y);
            [177.0, 337.0, 489.0].map(|ms: f32| {
                let t = (ms * 1e-3 * SR) as usize;
                peak(&y, t, t + 1_000).1 > 0.3
            })
        };
        for heads in [
            [true, false, false],
            [false, true, true],
            [true, true, true],
        ] {
            assert_eq!(repeats(heads), heads);
        }
        assert_eq!(repeats([false; 3]), [false, false, true]);
    }

    /// The tape remembers: the same field gives another magnetisation on the way up and down.
    #[test]
    fn tape_has_a_loop() {
        let mut tape = Hysteresis::default();
        let n = 1_000;
        let y: Vec<f64> = (0..3 * n)
            .map(|i| tape.process(0.5 * (std::f64::consts::TAU * i as f64 / n as f64).sin()))
            .collect();
        let (up, down) = (y[2 * n], y[2 * n + n / 2]);
        assert!(up < -0.02 && down > 0.02, "{up} {down}");
        assert!((up + down).abs() < 1e-3, "{up} {down}");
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
    fn drift_has_about_unit_deviation() {
        let mut tape = Tape::new(SR);
        let mut line = Line::default();
        line.resize(SR);
        let n = 60 * 48_000;
        let mut sum2 = 0.0f64;
        for _ in 0..n {
            tape.process(&mut line, 0.0, 1_000.0, [0.0, 0.0, 1.0]);
            let w = (tape.drift[1].s * tape.drift_scale) as f64;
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

    #[test]
    fn ping_pong_repeats_alternate_from_the_left() {
        for kind in DelayKind::ALL {
            let c = DelayControls {
                on: true,
                kind,
                time_ms: 200.0,
                feedback: 0.6,
                ping_pong: true,
                ..Default::default()
            };
            let mut pair = [(); 2].map(|()| Delay::new(SR));
            for d in &mut pair {
                d.set_controls(c);
                d.reset();
            }
            // A click on the right alone: its repeats still start from the left.
            let (mut l, mut r) = (vec![0.0; 48_000], vec![0.0; 48_000]);
            r[..48].fill(0.5);
            Delay::process_stereo(&mut pair, &mut l, &mut r);
            let near = |y: &[f32], ms: usize| {
                let at = ms * 48;
                y[at - 1_920..at + 1_920].iter().map(|v| v * v).sum::<f32>()
            };
            for (turn, (here, there)) in [(&l, &r), (&r, &l), (&l, &r)].into_iter().enumerate() {
                let ms = 200 * (turn + 1);
                let (loud, quiet) = (near(here, ms), near(there, ms));
                assert!(loud > 1e-6 && loud > 100.0 * quiet, "{kind:?} at {ms} ms");
            }
        }
    }
}
