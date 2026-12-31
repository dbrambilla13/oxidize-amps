//! Reverb block, after the cabinet: four kinds on the same three knobs (Decay, Tone, Mix).
//!
//! Not a copy of a pedal or a unit: a reverb of our own, built from standard pieces.
//!
//! - **Spring**: the circuit around the tank of a blackface Fender (AB763 Twin Reverb, 6G15),
//!   solved like the amp's stages, and the tank as a model. The driver is a 12AT7 (both
//!   halves in parallel) on the tank's transformer, fed through 500 pF into 1M: only the
//!   mids and highs reach the tank, and on hard picks the driver clips, which gives the
//!   "splash". The recovery is a 12AX7 stage after the tank. The tank is two springs, each a
//!   feedback loop with a chain of stretched allpass filters (Välimäki, Parker and Abel,
//!   "Parametric spring reverberation effect", JAES 2010). The chain delays the low
//!   frequencies more than the high ones, so every echo is a falling chirp: the "drip", and
//!   the loop is low-passed under the transition frequency.
//! - **Room**, **Plate**, **Hall**: a sixteen-line feedback delay network (Jot) with a
//!   Householder matrix, behind four series allpass diffusers. They differ in line lengths,
//!   diffusion, pre-delay, modulation and the decay range: a room is small and short, a plate
//!   dense and bright with no pre-delay to speak of, a hall large, slow and modulated. Room and
//!   hall start with the first echoes of their walls; the plate with its dispersion: in steel
//!   the highs travel faster than the lows, so every note arrives as a falling chirp.
//!
//! Mono in. With two outputs the wet signal is stereo: each side reads the network (or a
//! spring) through its own taps. **Mix** is the reverb's share of the sum, from dry to the reverb
//! alone ([`crate::mix::effect_gains`]).
//! Off is a bypass: the wet signal fades out, then nothing is computed.

use std::f32::consts::TAU;

use crate::mix::effect_gains;
use crate::{Smoothed, StageValues, TriodeStage, Tube};

/// The kinds of reverb.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ReverbKind {
    #[default]
    Spring,
    Room,
    Plate,
    Hall,
}

impl ReverbKind {
    pub const ALL: [ReverbKind; 4] = [
        ReverbKind::Spring,
        ReverbKind::Room,
        ReverbKind::Plate,
        ReverbKind::Hall,
    ];

    /// Name shown to the musician.
    pub fn display_name(self) -> &'static str {
        match self {
            ReverbKind::Spring => "Spring",
            ReverbKind::Room => "Room",
            ReverbKind::Plate => "Plate",
            ReverbKind::Hall => "Hall",
        }
    }

    /// Decay time (RT60) at Decay 0 and at Decay 10, in seconds. The knob is exponential.
    pub fn decay_range(self) -> (f32, f32) {
        match self {
            ReverbKind::Spring => (0.8, 5.0),
            ReverbKind::Room => (0.3, 2.5),
            ReverbKind::Plate => (0.7, 6.0),
            ReverbKind::Hall => (1.2, 10.0),
        }
    }

    /// Damping cutoff at Tone 0 and Tone 10, in Hz. The knob is exponential.
    fn tone_range(self) -> (f32, f32) {
        match self {
            ReverbKind::Spring => (1_800.0, 6_000.0),
            ReverbKind::Room => (1_500.0, 12_000.0),
            ReverbKind::Plate => (2_500.0, 16_000.0),
            ReverbKind::Hall => (1_200.0, 10_000.0),
        }
    }

    /// Network shape, for the kinds that use it.
    fn shape(self) -> Shape {
        match self {
            ReverbKind::Spring | ReverbKind::Room => Shape {
                size: 0.42,
                diffuser_size: 0.6,
                diffusion: 0.62,
                predelay_ms: 4.0,
                mod_ms: 0.13,
                early: Some(&EARLY_ROOM),
                plate: false,
                wet: 1.25,
            },
            ReverbKind::Plate => Shape {
                size: 0.62,
                diffuser_size: 1.0,
                diffusion: 0.75,
                predelay_ms: 1.0,
                mod_ms: 0.15,
                early: None,
                plate: true,
                wet: 1.0,
            },
            ReverbKind::Hall => Shape {
                size: 1.0,
                diffuser_size: 1.4,
                diffusion: 0.7,
                predelay_ms: 22.0,
                mod_ms: 0.3,
                early: Some(&EARLY_HALL),
                plate: false,
                wet: 1.3,
            },
        }
    }
}

/// How the network is built for one kind.
#[derive(Debug, Clone, Copy)]
struct Shape {
    /// Scale of the line lengths ([`LINE_MS`]).
    size: f32,
    /// Scale of the diffusers' lengths ([`DIFFUSER_MS`]).
    diffuser_size: f32,
    /// The diffusers' allpass coefficient.
    diffusion: f32,
    predelay_ms: f32,
    /// Depth of the line-length modulation, which keeps the tail from ringing.
    mod_ms: f32,
    /// The walls' first echoes.
    early: Option<&'static Early>,
    /// The input crosses the steel of a plate.
    plate: bool,
    /// Wet level, so every kind sounds about as loud at the same Mix.
    wet: f32,
}

/// Echoes of the walls on the left and on the right: ms after the direct sound, and level against
/// it. The strongest of two shoebox rooms by the image method, with the player and two microphones off
/// their axes: 6.1 x 4.7 x 2.9 m with walls that return 0.8, and 27 x 17 x 11 m with 0.85 (without
/// the floor's, too close to the direct sound).
type Early = [[(f32, f32); EARLY]; 2];
const EARLY: usize = 8;
const EARLY_ROOM: Early = [
    [
        (2.88, 0.581),
        (4.62, 0.499),
        (6.06, 0.446),
        (7.85, 0.316),
        (9.08, 0.292),
        (9.88, 0.349),
        (10.12, 0.344),
        (10.46, 0.338),
    ],
    [
        (2.82, 0.589),
        (4.53, 0.508),
        (6.77, 0.430),
        (8.32, 0.389),
        (8.46, 0.309),
        (9.42, 0.364),
        (9.62, 0.288),
        (11.13, 0.331),
    ],
];
const EARLY_HALL: Early = [
    [
        (21.04, 0.516),
        (22.15, 0.429),
        (29.72, 0.444),
        (32.73, 0.423),
        (33.64, 0.355),
        (34.94, 0.409),
        (35.82, 0.343),
        (37.85, 0.334),
    ],
    [
        (24.17, 0.486),
        (25.22, 0.405),
        (28.60, 0.450),
        (29.58, 0.377),
        (29.83, 0.441),
        (34.45, 0.411),
        (35.34, 0.345),
        (37.98, 0.332),
    ],
];
/// The echoes' share of the wet signal.
const EARLY_LEVEL: f32 = 0.5;
/// The plate: a bending wave takes 7 ms over a metre of 0.5 mm steel at 1 kHz and 23 ms at 100 Hz,
/// as its speed grows with the square root of the frequency. This many first-order allpasses
/// between these frequencies add up to that delay, less a part equal for all ([`plate_stages`]).
const PLATE_HZ: (f32, f32) = (80.0, 8_000.0);
const PLATE_STAGES: usize = 52;

/// Line lengths at size 1, in ms: no common factors, spread over about an octave.
const LINE_MS: [f32; LINES] = [
    43.7, 45.9, 49.1, 51.7, 55.3, 58.1, 61.9, 64.3, 67.1, 70.9, 73.7, 77.3, 81.3, 85.1, 89.9, 94.3,
];
/// Series allpass diffusers in front of the network, at size 1, in ms.
const DIFFUSER_MS: [f32; DIFFUSERS] = [4.77, 3.59, 12.73, 9.31];
const LINES: usize = 16;
const DIFFUSERS: usize = 4;
/// Signs of the network's taps for the left and right outputs: orthogonal, so the two sides
/// are decorrelated.
const TAP_LEFT: [f32; LINES] = [
    1.0, -1.0, 1.0, -1.0, 1.0, -1.0, 1.0, -1.0, 1.0, -1.0, 1.0, -1.0, 1.0, -1.0, 1.0, -1.0,
];
const TAP_RIGHT: [f32; LINES] = [
    1.0, 1.0, -1.0, -1.0, 1.0, 1.0, -1.0, -1.0, 1.0, 1.0, -1.0, -1.0, 1.0, 1.0, -1.0, -1.0,
];
/// Rates of the two modulation oscillators, in Hz.
const MOD_HZ: (f32, f32) = (0.63, 0.91);

/// Springs: loop delays in ms. Two springs of different length, as in a two-spring tank.
const SPRING_MS: [f32; 2] = [36.0, 41.5];
/// Stretched allpasses in each spring's chain.
const SPRING_STAGES: usize = 48;
/// The allpasses' coefficient `a` in (a + z^-K) / (1 + a z^-K). Negative: the lows are delayed
/// more than the frequencies near the transition, so each echo falls in pitch. A larger
/// magnitude gives a longer, more audible chirp.
const SPRING_ALLPASS: f32 = -0.62;
/// Transition frequency: the chirps sit under it, and the loop is cut above it.
const SPRING_TRANSITION_HZ: f32 = 4_300.0;
/// The driver: a 12AT7 with both halves in parallel, plate on the reverb transformer's
/// primary (about 22.8k reflected from the tank's 8 Ω), 2.2k cathode bypassed by 25 µF,
/// 500 pF from the channel into a 1M grid leak. Modelled as one half: twice the load and the
/// cathode resistor, half the capacitor. The transformer has almost no DC drop, so the
/// supply is raised to put the plate near the AB763's 400 V.
const DRIVER: StageValues = StageValues {
    r_feedback: f64::INFINITY,
    tube: Tube::ECC81,
    b_plus: 490.0,
    ra: 45.6e3,
    rk: 4.4e3,
    ck: 12.5e-6,
    cin: 500e-12,
    r_leak: 1e6,
    // No stopper on the AB763: this is the wiring and the channel's source impedance.
    r_stopper: 1e3,
    c_divider: 0.0,
    c_plate: 0.0,
    c_grid: 0.0,
    divider: 1.0,
};
/// The recovery: a 12AX7 stage, its grid on the tank's output coil (DC-coupled, 2.25k).
const RECOVERY: StageValues = StageValues {
    r_feedback: f64::INFINITY,
    tube: Tube::ECC83,
    b_plus: 300.0,
    ra: 100e3,
    rk: 1.5e3,
    ck: 25e-6,
    cin: 0.0,
    r_leak: 1e6,
    // The tank's output coil.
    r_stopper: 2.25e3,
    c_divider: 0.0,
    c_plate: 0.0,
    c_grid: 0.0,
    divider: 1.0,
};
/// Volts at the driver's grid for a sample of 1.0 after the cabinet. The plugin's output sits
/// near -18 LUFS, so strong strums put ten volts or more on the grid, as a Twin's channel does
/// at a loud setting: the driver (biased near -9 V) clips on the hardest picks.
const DRIVER_VOLTS: f64 = 24.0;
/// Volts the tank's output coil gives for a sample of 1.0 out of a spring: tens of mV.
const RECOVERY_VOLTS: f64 = 0.05;
/// The network's input loses the lowest rumble, which a reverb only muddies.
const NETWORK_HIGH_PASS_HZ: f32 = 90.0;
const SPRING_WET: f32 = 1.45;

/// Longest pre-delay and modulation, for sizing buffers.
const MAX_PREDELAY_MS: f32 = 40.0;
const MAX_MOD_MS: f32 = 0.5;
/// Longest stretch of one spring allpass, in samples: enough up to 384 kHz.
const MAX_STRETCH: usize = 48;

/// Smoothing of Decay, Tone and Mix.
const SMOOTH_MS: f32 = 30.0;
/// The on/off and kind-change fades: short, so a kind change is a brief dip.
const FADE_MS: f32 = 10.0;
/// Loop gains and dampers follow the smoothed knobs every this many samples.
const UPDATE_EVERY: u32 = 32;
/// Below this the wet fade counts as silent.
const SILENT: f32 = 1e-4;
/// Added and removed in the loops so decaying tails never reach denormal numbers.
const ANTI_DENORMAL: f32 = 1e-18;

/// The reverb's controls. Knobs are normalised to `0.0..=1.0` (a pedal's 0–10).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ReverbControls {
    pub on: bool,
    pub kind: ReverbKind,
    /// How long the tail lasts, within [`ReverbKind::decay_range`].
    pub decay: f32,
    /// Dark to bright: how fast the high frequencies die in the tail.
    pub tone: f32,
    /// The reverb's share of the sum: 0 dry, 1 the reverb alone.
    pub mix: f32,
}

impl Default for ReverbControls {
    fn default() -> Self {
        Self {
            on: false,
            kind: ReverbKind::default(),
            decay: 0.5,
            tone: 0.5,
            mix: 0.1,
        }
    }
}

impl ReverbControls {
    pub fn clamped(self) -> Self {
        let knob = |v: f32| if v.is_nan() { 0.5 } else { v.clamp(0.0, 1.0) };
        Self {
            decay: knob(self.decay),
            tone: knob(self.tone),
            mix: knob(self.mix),
            ..self
        }
    }

    /// The decay time the knob gives for the kind, in seconds.
    pub fn rt60(&self) -> f32 {
        let (lo, hi) = self.kind.decay_range();
        lo * (hi / lo).powf(self.decay)
    }

    fn damping_hz(&self) -> f32 {
        let (lo, hi) = self.kind.tone_range();
        lo * (hi / lo).powf(self.tone)
    }
}

/// A delay line. `read(d)` returns the sample written `d` writes ago.
#[derive(Debug, Clone, Default)]
struct Line {
    buf: Vec<f32>,
    pos: usize,
}

impl Line {
    fn with_len(len: usize) -> Self {
        Self {
            buf: vec![0.0; len.max(2)],
            pos: 0,
        }
    }

    #[inline]
    fn read(&self, d: usize) -> f32 {
        let len = self.buf.len();
        let d = d.min(len - 1);
        // Not `%`: an integer division per read is a large part of a reverb's cost.
        self.buf[if self.pos >= d {
            self.pos - d
        } else {
            self.pos + len - d
        }]
    }

    /// Linear interpolation between whole samples.
    #[inline]
    fn read_frac(&self, d: f32) -> f32 {
        let whole = d.floor();
        let frac = d - whole;
        let i = whole as usize;
        let a = self.read(i);
        let b = self.read(i + 1);
        a + frac * (b - a)
    }

    #[inline]
    fn write(&mut self, x: f32) {
        self.buf[self.pos] = x;
        self.pos += 1;
        if self.pos == self.buf.len() {
            self.pos = 0;
        }
    }

    /// Schroeder allpass around the line, `d` samples long.
    #[inline]
    fn allpass(&mut self, x: f32, d: usize, g: f32) -> f32 {
        let delayed = self.read(d);
        let w = x + g * delayed;
        self.write(w);
        delayed - g * w
    }

    fn clear(&mut self) {
        self.buf.fill(0.0);
        self.pos = 0;
    }
}

/// One-pole low-pass, also used for the high-passes (input minus its low-pass).
#[derive(Debug, Clone, Copy, Default)]
struct OnePole {
    c: f32,
    z: f32,
}

impl OnePole {
    fn set(&mut self, hz: f32, sample_rate: f32) {
        self.c = 1.0 - (-TAU * hz.min(sample_rate * 0.45) / sample_rate).exp();
    }

    #[inline]
    fn low(&mut self, x: f32) -> f32 {
        self.z += self.c * (x - self.z);
        self.z
    }

    #[inline]
    fn high(&mut self, x: f32) -> f32 {
        x - self.low(x)
    }
}

/// First-order allpass: up to twice its corner's period of delay in the lows, none in the highs.
#[derive(Debug, Clone, Copy, Default)]
struct PlateStage {
    a: f32,
    z: f32,
}

impl PlateStage {
    #[inline]
    fn process(&mut self, x: f32) -> f32 {
        let y = self.z - self.a * x;
        self.z = x + self.a * y;
        y
    }
}

/// A stage at `w` delays by `2w / (w² + ω²)`: spread so that there are `n·√w` of them for each
/// octave, they add up to a delay that falls with the square root of the frequency.
fn plate_stages(sample_rate: f32) -> [PlateStage; PLATE_STAGES] {
    let (lo, hi) = (PLATE_HZ.0.sqrt(), PLATE_HZ.1.sqrt());
    std::array::from_fn(|i| {
        let hz = (lo + (hi - lo) * (i as f32 + 0.5) / PLATE_STAGES as f32).powi(2);
        let t = (std::f32::consts::PI * hz.min(0.45 * sample_rate) / sample_rate).tan();
        PlateStage {
            a: (1.0 - t) / (1.0 + t),
            z: 0.0,
        }
    })
}

/// One spring: a loop through the dispersive chain, a delay and a damper.
#[derive(Debug, Clone, Default)]
struct Spring {
    /// The chain's allpasses, each over its own short line.
    stages: Vec<Line>,
    delay: Line,
    delay_len: usize,
    damper: [OnePole; 2],
    gain: f32,
    feedback: f32,
}

impl Spring {
    fn new(sample_rate: f32, ms: f32) -> Self {
        let delay_len = (ms * 1e-3 * sample_rate).round() as usize;
        Self {
            stages: (0..SPRING_STAGES)
                .map(|_| Line::with_len(MAX_STRETCH + 2))
                .collect(),
            delay: Line::with_len(delay_len + 2),
            delay_len,
            damper: [OnePole::default(); 2],
            gain: 0.0,
            feedback: 0.0,
        }
    }

    /// Group delay of the chain at low frequencies, in samples: part of the loop's length.
    fn chain_delay(stretch: usize) -> f32 {
        SPRING_STAGES as f32 * stretch as f32 * (1.0 - SPRING_ALLPASS) / (1.0 + SPRING_ALLPASS)
    }

    #[inline]
    fn process(&mut self, x: f32, stretch: usize, bias: f32) -> f32 {
        let mut v = x + self.feedback + bias;
        for stage in &mut self.stages {
            // Stretched allpass: (a + z^-K) / (1 + a z^-K).
            v = stage.allpass(v, stretch, -SPRING_ALLPASS);
        }
        self.delay.write(v);
        let out = self.delay.read(self.delay_len);
        let first = self.damper[0].low(out);
        let damped = self.damper[1].low(first);
        self.feedback = damped * self.gain - bias;
        out
    }

    fn clear(&mut self) {
        for s in &mut self.stages {
            s.clear();
        }
        self.delay.clear();
        for d in &mut self.damper {
            d.z = 0.0;
        }
        self.feedback = 0.0;
    }
}

pub struct Reverb {
    sample_rate: f32,
    controls: ReverbControls,
    /// The kind the buffers are set up for; a new one waits for the wet signal to fade.
    kind: ReverbKind,
    shape: Shape,

    predelay: Line,
    predelay_len: usize,
    diffusers: [Line; DIFFUSERS],
    diffuser_len: [usize; DIFFUSERS],
    lines: [Line; LINES],
    line_len: [f32; LINES],
    line_gain: [f32; LINES],
    dampers: [OnePole; LINES],
    input_high_pass: [OnePole; 2],
    /// The walls' echoes as (samples, gain).
    early: [[(usize, f32); EARLY]; 2],
    plate: [PlateStage; PLATE_STAGES],
    springs: [Spring; 2],
    driver: TriodeStage,
    /// One recovery per spring: the stereo output reads each spring on its own.
    recovery: [TriodeStage; 2],
    /// Small-signal gains of the driver and of the recovery, so the circuit adds its colour
    /// and its clipping but the levels stay those of [`ReverbKind`].
    driver_gain: f64,
    recovery_gain: f64,
    stretch: usize,
    mod_depth: f32,
    /// Two quadrature oscillators (cos, sin) for the modulation.
    osc: [(f32, f32); 2],
    osc_step: [(f32, f32); 2],

    decay: Smoothed,
    tone: Smoothed,
    /// The reverb's gain, and the dry signal's: whole when off.
    wet: Smoothed,
    dry: Smoothed,
    /// 0 silent, 1 full: follows on/off and fades out and back in for a kind change.
    fade: Smoothed,
    /// The fade reached 0 with the block off: the state is clear and nothing is computed.
    idle: bool,
    clock: u32,
    bias: f32,
}

impl Reverb {
    pub fn new(sample_rate: f32) -> Self {
        let c = ReverbControls::default();
        let mut r = Self {
            sample_rate,
            controls: c,
            kind: c.kind,
            shape: c.kind.shape(),
            predelay: Line::default(),
            predelay_len: 0,
            diffusers: Default::default(),
            diffuser_len: [1; DIFFUSERS],
            lines: Default::default(),
            line_len: [1.0; LINES],
            line_gain: [0.0; LINES],
            dampers: [OnePole::default(); LINES],
            input_high_pass: [OnePole::default(); 2],
            early: Default::default(),
            plate: [PlateStage::default(); PLATE_STAGES],
            springs: Default::default(),
            driver: TriodeStage::new(DRIVER, sample_rate as f64),
            recovery: [
                TriodeStage::new(RECOVERY, sample_rate as f64),
                TriodeStage::new(RECOVERY, sample_rate as f64),
            ],
            driver_gain: 1.0,
            recovery_gain: 1.0,
            stretch: 1,
            mod_depth: 0.0,
            osc: [(1.0, 0.0); 2],
            osc_step: [(1.0, 0.0); 2],
            decay: Smoothed::new(c.decay, SMOOTH_MS, sample_rate),
            tone: Smoothed::new(c.tone, SMOOTH_MS, sample_rate),
            wet: Smoothed::new(effect_gains(c.mix).0, SMOOTH_MS, sample_rate),
            dry: Smoothed::new(1.0, FADE_MS, sample_rate),
            fade: Smoothed::new(0.0, FADE_MS, sample_rate),
            idle: true,
            clock: 0,
            bias: ANTI_DENORMAL,
        };
        r.set_sample_rate(sample_rate);
        r
    }

    /// Sizes every buffer for `sample_rate`. Allocates: call it off the audio thread.
    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate;
        let samples = |ms: f32| (ms * 1e-3 * sample_rate).ceil() as usize;
        let biggest = ReverbKind::ALL
            .iter()
            .map(|k| k.shape())
            .fold((0.0f32, 0.0f32), |(s, d), sh| {
                (s.max(sh.size), d.max(sh.diffuser_size))
            });
        self.predelay = Line::with_len(samples(MAX_PREDELAY_MS) + 2);
        for (line, ms) in self.diffusers.iter_mut().zip(DIFFUSER_MS) {
            *line = Line::with_len(samples(ms * biggest.1) + 2);
        }
        for (line, ms) in self.lines.iter_mut().zip(LINE_MS) {
            *line = Line::with_len(samples(ms * biggest.0 + MAX_MOD_MS) + 4);
        }
        self.springs = [
            Spring::new(sample_rate, SPRING_MS[0]),
            Spring::new(sample_rate, SPRING_MS[1]),
        ];
        self.stretch = stretch_for(sample_rate);
        self.driver.set_sample_rate(sample_rate as f64);
        self.driver_gain = small_signal_gain(&mut self.driver, sample_rate);
        for r in &mut self.recovery {
            r.set_sample_rate(sample_rate as f64);
        }
        self.recovery_gain = small_signal_gain(&mut self.recovery[0], sample_rate);
        for (step, hz) in self.osc_step.iter_mut().zip([MOD_HZ.0, MOD_HZ.1]) {
            let w = TAU * hz / sample_rate;
            *step = (w.cos(), w.sin());
        }
        for s in [&mut self.decay, &mut self.tone, &mut self.wet] {
            s.set_time(SMOOTH_MS, sample_rate);
        }
        self.fade.set_time(FADE_MS, sample_rate);
        self.dry.set_time(FADE_MS, sample_rate);
        self.configure();
        self.clear();
    }

    pub fn sample_rate(&self) -> f32 {
        self.sample_rate
    }

    pub fn set_controls(&mut self, controls: ReverbControls) {
        let c = controls.clamped();
        self.controls = c;
        self.decay.set_target(c.decay);
        self.tone.set_target(c.tone);
        let (wet, dry) = effect_gains(c.mix);
        self.wet.set_target(wet);
        self.dry.set_target(if c.on { dry } else { 1.0 });
        let audible = c.on && c.kind == self.kind;
        self.fade.set_target(if audible { 1.0 } else { 0.0 });
        if c.on {
            self.idle = false;
        }
    }

    pub fn controls(&self) -> ReverbControls {
        self.controls
    }

    /// Clears the tail and jumps every knob to its target (on reset, not while playing).
    pub fn reset(&mut self) {
        if self.kind != self.controls.kind {
            self.kind = self.controls.kind;
            self.configure();
        }
        self.fade
            .set_target(if self.controls.on { 1.0 } else { 0.0 });
        for s in [
            &mut self.decay,
            &mut self.tone,
            &mut self.wet,
            &mut self.dry,
            &mut self.fade,
        ] {
            s.snap();
        }
        self.idle = !self.controls.on;
        self.clear();
        self.update_loops();
    }

    /// The decay time the reverb is set to now, in seconds.
    pub fn rt60(&self) -> f32 {
        self.controls.rt60()
    }

    /// Lengths for [`Self::kind`]; buffers are already sized for every kind.
    fn configure(&mut self) {
        let sr = self.sample_rate;
        let samples = |ms: f32| (ms * 1e-3 * sr).round().max(1.0);
        self.shape = self.kind.shape();
        let sh = self.shape;
        self.predelay_len = samples(sh.predelay_ms) as usize;
        for (len, ms) in self.diffuser_len.iter_mut().zip(DIFFUSER_MS) {
            *len = samples(ms * sh.diffuser_size) as usize;
        }
        self.mod_depth = sh.mod_ms * 1e-3 * sr;
        if let Some(early) = sh.early {
            self.early =
                early.map(|side| side.map(|(ms, g)| (samples(ms) as usize, EARLY_LEVEL * g)));
        }
        self.plate = plate_stages(sr);
        for (len, ms) in self.line_len.iter_mut().zip(LINE_MS) {
            *len = samples(ms * sh.size) + self.mod_depth + 1.0;
        }
        for f in &mut self.input_high_pass {
            f.set(NETWORK_HIGH_PASS_HZ, sr);
        }
        self.update_loops();
    }

    /// Loop gains for the smoothed Decay, dampers for the smoothed Tone.
    fn update_loops(&mut self) {
        let c = ReverbControls {
            kind: self.kind,
            decay: self.decay.next_value(),
            tone: self.tone.next_value(),
            ..self.controls
        };
        let rt60 = c.rt60();
        let damping = c.damping_hz();
        let sr = self.sample_rate;
        // -60 dB after rt60 seconds: each pass through a loop of n samples loses 60 n / (rt60 sr) dB.
        let gain_for = |n: f32| 10f32.powf(-3.0 * n / (rt60 * sr));
        if self.kind == ReverbKind::Spring {
            let chain = Spring::chain_delay(self.stretch);
            for s in &mut self.springs {
                s.gain = gain_for(s.delay_len as f32 + chain);
                for d in &mut s.damper {
                    d.set(damping.min(SPRING_TRANSITION_HZ), sr);
                }
            }
        } else {
            for (g, &n) in self.line_gain.iter_mut().zip(&self.line_len) {
                *g = gain_for(n);
            }
            for d in &mut self.dampers {
                d.set(damping, sr);
            }
        }
    }

    fn clear(&mut self) {
        self.predelay.clear();
        for l in &mut self.diffusers {
            l.clear();
        }
        for p in &mut self.plate {
            p.z = 0.0;
        }
        for l in &mut self.lines {
            l.clear();
        }
        for d in &mut self.dampers {
            d.z = 0.0;
        }
        for f in &mut self.input_high_pass {
            f.z = 0.0;
        }
        for s in &mut self.springs {
            s.clear();
        }
        self.driver.reset();
        for r in &mut self.recovery {
            r.reset();
        }
        self.osc = [(1.0, 0.0); 2];
    }

    /// Once the wet signal has faded: switch to a new kind, or go idle when off.
    fn after_fade(&mut self) {
        if self.fade.target() > 0.0 || self.fade_level() > SILENT {
            return;
        }
        if self.controls.kind != self.kind {
            self.kind = self.controls.kind;
            self.configure();
            self.clear();
            if self.controls.on {
                self.fade.set_target(1.0);
                return;
            }
        }
        if !self.controls.on {
            self.clear();
            self.dry.snap();
            self.idle = true;
        }
    }

    fn fade_level(&self) -> f32 {
        // Smoothed has no peek: the target is 0 here, so the next value tells.
        let mut f = self.fade;
        f.next_value()
    }

    /// One sample through the wet path: (left, right).
    #[inline]
    fn wet(&mut self, x: f32) -> (f32, f32) {
        self.bias = -self.bias;
        if self.kind == ReverbKind::Spring {
            // The driver's 500 pF does the tank's high-pass.
            let drive = self.driver.process(x as f64 * DRIVER_VOLTS);
            let x = (drive / (self.driver_gain * DRIVER_VOLTS)) as f32;
            let a = self.springs[0].process(x, self.stretch, self.bias);
            let b = self.springs[1].process(x, self.stretch, self.bias);
            let scale = 1.0 / (self.recovery_gain * RECOVERY_VOLTS);
            let left = self.recovery[0].process((a + 0.1 * b) as f64 * RECOVERY_VOLTS) * scale;
            let right = self.recovery[1].process((b + 0.1 * a) as f64 * RECOVERY_VOLTS) * scale;
            return (SPRING_WET * left as f32, SPRING_WET * right as f32);
        }
        let x = self.input_high_pass[0].high(x);
        let x = self.input_high_pass[1].high(x);

        let mut x = x;
        if self.shape.plate {
            x += self.bias;
            for stage in &mut self.plate {
                x = stage.process(x);
            }
        }
        // `read(d)` after the write: the last sample is one back.
        self.predelay.write(x);
        let mut early = [0.0f32; 2];
        if self.shape.early.is_some() {
            for (sum, side) in early.iter_mut().zip(&self.early) {
                for &(d, g) in side {
                    *sum += g * self.predelay.read(d + 1);
                }
            }
        }
        let mut v = self.predelay.read(self.predelay_len);
        for (line, &len) in self.diffusers.iter_mut().zip(&self.diffuser_len) {
            v = line.allpass(v, len, self.shape.diffusion);
        }

        for (osc, step) in self.osc.iter_mut().zip(&self.osc_step) {
            let (c, s) = *osc;
            *osc = (c * step.0 - s * step.1, c * step.1 + s * step.0);
        }
        let m = [self.osc[0].0, self.osc[0].1, self.osc[1].0, self.osc[1].1];

        let mut outs = [0.0f32; LINES];
        let mut sum = 0.0;
        for i in 0..LINES {
            let modulation = self.mod_depth * m[i % 4] * if i % 8 < 4 { 1.0 } else { -1.0 };
            outs[i] = self.lines[i].read_frac(self.line_len[i] + modulation);
            let damped = self.dampers[i].low(outs[i]) * self.line_gain[i];
            outs[i] = damped;
            sum += damped;
        }
        // Householder reflection: I - 2/N 11ᵀ, lossless.
        let reflect = sum * (2.0 / LINES as f32);
        let mut left = 0.0;
        let mut right = 0.0;
        for i in 0..LINES {
            let fed = outs[i] - reflect + v * TAP_RIGHT[(i + 3) % LINES] + self.bias;
            self.lines[i].write(fed);
            left += outs[i] * TAP_LEFT[i];
            right += outs[i] * TAP_RIGHT[i];
        }
        let scale = self.shape.wet / (LINES as f32).sqrt();
        let [l, r] = early.map(|e| e * self.shape.wet);
        (left * scale + l, right * scale + r)
    }

    fn tick(&mut self) {
        self.clock += 1;
        if self.clock >= UPDATE_EVERY {
            self.clock = 0;
            self.update_loops();
        }
    }

    /// Mono: `block` gets the wet signal of both sides. Real-time safe.
    pub fn process(&mut self, block: &mut [f32]) {
        if self.idle {
            return;
        }
        for sample in block.iter_mut() {
            self.tick();
            let (l, r) = self.wet(*sample);
            let gain = self.wet.next_value() * self.fade.next_value();
            *sample = self.dry.next_value() * *sample + gain * 0.5 * (l + r);
        }
        self.after_fade();
    }

    /// Stereo: each side keeps its own dry signal and gets its own wet one, both fed by the
    /// average of the two. Real-time safe.
    pub fn process_stereo(&mut self, left: &mut [f32], right: &mut [f32]) {
        if self.idle {
            return;
        }
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            self.tick();
            let (wl, wr) = self.wet(0.5 * (*l + *r));
            let gain = self.wet.next_value() * self.fade.next_value();
            let dry = self.dry.next_value();
            *l = dry * *l + gain * wl;
            *r = dry * *r + gain * wr;
        }
        self.after_fade();
    }
}

/// Gain magnitude of `stage` for a small 1 kHz tone, then the stage is reset. Off the audio
/// thread (a few thousand samples).
fn small_signal_gain(stage: &mut TriodeStage, sample_rate: f32) -> f64 {
    stage.reset();
    let amp = 0.01;
    let w = std::f64::consts::TAU * 1_000.0 / sample_rate as f64;
    let n = (sample_rate * 0.1) as usize;
    let mut peak = 0.0f64;
    for i in 0..n {
        let y = stage.process(amp * (w * i as f64).sin());
        if i > n / 2 {
            peak = peak.max(y.abs());
        }
    }
    stage.reset();
    (peak / amp).max(1e-6)
}

/// The spring allpasses' stretch K: their first phase wrap falls on the transition frequency.
fn stretch_for(sample_rate: f32) -> usize {
    ((sample_rate / (2.0 * SPRING_TRANSITION_HZ)).round() as usize).clamp(1, MAX_STRETCH)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    fn reverb(controls: ReverbControls) -> Reverb {
        let mut r = Reverb::new(SR);
        r.set_controls(controls);
        r.reset();
        r
    }

    fn on(kind: ReverbKind) -> ReverbControls {
        ReverbControls {
            on: true,
            kind,
            mix: 0.5,
            ..ReverbControls::default()
        }
    }

    /// The wet signal only: an impulse through the reverb, minus the dry impulse.
    fn impulse_response(r: &mut Reverb, seconds: f32) -> Vec<f32> {
        let mut x = vec![0.0f32; (seconds * SR) as usize];
        x[0] = 1.0;
        r.process(&mut x);
        x[0] -= 1.0;
        x
    }

    fn energy_db(x: &[f32]) -> f32 {
        let e: f32 = x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32;
        10.0 * (e + 1e-30).log10()
    }

    #[test]
    fn off_by_default_and_passes_dry() {
        let mut r = reverb(ReverbControls::default());
        let mut x: Vec<f32> = (0..4_800).map(|i| (i as f32 * 0.01).sin()).collect();
        let dry = x.clone();
        r.process(&mut x);
        assert_eq!(x, dry);
        let mut right = x.clone();
        r.process_stereo(&mut x, &mut right);
        assert_eq!(right, dry);
    }

    #[test]
    fn at_full_mix_only_the_reverb_passes() {
        for kind in ReverbKind::ALL {
            let wet = impulse_response(&mut reverb(on(kind)), 0.5);
            let full = ReverbControls {
                mix: 1.0,
                ..on(kind)
            };
            let mut x = vec![0.0f32; wet.len()];
            x[0] = 1.0;
            reverb(full).process(&mut x);
            let mut l = vec![0.0f32; wet.len()];
            l[0] = 1.0;
            let mut r = l.clone();
            reverb(full).process_stereo(&mut l, &mut r);
            for i in 0..wet.len() {
                assert!((x[i] - wet[i]).abs() < 1e-5, "{kind:?} {i}");
                assert!((0.5 * (l[i] + r[i]) - wet[i]).abs() < 1e-5, "{kind:?} {i}");
            }
        }
    }

    #[test]
    fn decays_at_the_set_rt60() {
        for kind in ReverbKind::ALL {
            let mut r = reverb(on(kind));
            let rt60 = r.rt60();
            let h = impulse_response(&mut r, rt60 * 1.2 + 0.3);
            // Energy over 100 ms windows, early (after the build-up) and one rt60 / 2 later.
            let win = (0.1 * SR) as usize;
            let start = (0.15 * SR) as usize;
            let later = start + (rt60 * 0.5 * SR) as usize;
            let early = energy_db(&h[start..start + win]);
            let late = energy_db(&h[later..later + win]);
            let drop = early - late;
            // Half the RT60 should lose about 30 dB.
            assert!((20.0..42.0).contains(&drop), "{kind:?}: {drop:.1} dB");
        }
    }

    #[test]
    fn longer_decay_gives_a_longer_tail() {
        for kind in ReverbKind::ALL {
            let tail = |decay: f32| {
                let mut r = reverb(ReverbControls { decay, ..on(kind) });
                let h = impulse_response(&mut r, 1.5);
                energy_db(&h[(1.0 * SR) as usize..])
            };
            assert!(tail(0.9) > tail(0.1) + 10.0, "{kind:?}");
        }
    }

    #[test]
    fn kinds_sound_about_as_loud() {
        let levels: Vec<f32> = ReverbKind::ALL
            .iter()
            .map(|&kind| {
                let mut r = reverb(on(kind));
                let mut x: Vec<f32> = (0..(SR as usize))
                    .map(|i| {
                        // A pluck every 250 ms.
                        let t = (i % 12_000) as f32 / SR;
                        (t * 330.0 * TAU).sin() * (-t * 20.0).exp()
                    })
                    .collect();
                let dry = x.clone();
                r.process(&mut x);
                let wet: Vec<f32> = x.iter().zip(&dry).map(|(a, b)| a - b).collect();
                energy_db(&wet[(0.25 * SR) as usize..])
            })
            .collect();
        let (lo, hi) = levels
            .iter()
            .fold((f32::MAX, f32::MIN), |(lo, hi), &v| (lo.min(v), hi.max(v)));
        assert!(hi - lo < 6.0, "{levels:?}");
    }

    #[test]
    fn stereo_sides_are_decorrelated() {
        for kind in ReverbKind::ALL {
            let mut r = reverb(on(kind));
            let n = (1.0 * SR) as usize;
            let mut left = vec![0.0f32; n];
            left[0] = 1.0;
            let mut right = left.clone();
            r.process_stereo(&mut left, &mut right);
            let tail = (0.1 * SR) as usize..n;
            let (mut lr, mut ll, mut rr) = (0.0f64, 0.0f64, 0.0f64);
            for i in tail {
                let (a, b) = (left[i] as f64, right[i] as f64);
                lr += a * b;
                ll += a * a;
                rr += b * b;
            }
            let corr = lr / (ll * rr).sqrt();
            assert!(corr.abs() < 0.6, "{kind:?}: {corr:.2}");
        }
    }

    /// In steel a wave at 1 kHz crosses a metre in 7 ms, at 200 Hz in 16.
    #[test]
    fn plate_delays_the_lows() {
        let delay_ms = |hz: f32| {
            // A tone burst through the steel alone; its centre of energy.
            let mut stages = plate_stages(SR);
            let (mut at, mut all) = (0.0, 0.0);
            for i in 0..9_600 {
                let t = i as f32 / SR;
                let hann = if t < 0.04 {
                    0.5 - 0.5 * (TAU * t / 0.04).cos()
                } else {
                    0.0
                };
                let mut v = hann * (TAU * hz * t).sin();
                for s in &mut stages {
                    v = s.process(v);
                }
                at += t * v * v;
                all += v * v;
            }
            1e3 * at / all - 20.0
        };
        // The stages above 8 kHz that are missing would only delay everything alike.
        let highs = delay_ms(4_000.0);
        for (hz, later) in [(200.0, 12.5), (1_000.0, 3.6)] {
            let ours = delay_ms(hz) - highs;
            assert!((ours / later - 1.0).abs() < 0.25, "{hz} Hz: {ours} ms");
        }
    }

    /// The first thing out of a room is its nearest wall, then the others, before the tail.
    #[test]
    fn walls_answer_first() {
        for (kind, early) in [
            (ReverbKind::Room, EARLY_ROOM),
            (ReverbKind::Hall, EARLY_HALL),
        ] {
            let h = impulse_response(&mut reverb(on(kind)), 0.1);
            let first = early[0][0].0.min(early[1][0].0);
            let heard = h.iter().position(|v| v.abs() > 0.05).unwrap() as f32 / SR * 1e3;
            assert!((heard - first).abs() < 0.1, "{kind:?}: {heard} ms");
        }
    }

    #[test]
    fn spring_chirps_lows_after_highs() {
        // Each echo of the spring is a chirp: the highs arrive before the lows.
        let mut r = reverb(ReverbControls {
            tone: 1.0,
            ..on(ReverbKind::Spring)
        });
        let h = impulse_response(&mut r, 0.2);
        let mut low = OnePole::default();
        low.set(500.0, SR);
        let mut high = OnePole::default();
        high.set(2_000.0, SR);
        let lows: Vec<f32> = h.iter().map(|&v| low.low(v)).collect();
        let highs: Vec<f32> = h.iter().map(|&v| high.high(v)).collect();
        let centroid = |x: &[f32]| {
            // Centre of the first echo's energy, in samples.
            let first = &x[..(0.07 * SR) as usize];
            let e: f32 = first.iter().map(|v| v * v).sum();
            first
                .iter()
                .enumerate()
                .map(|(i, v)| i as f32 * v * v)
                .sum::<f32>()
                / e
        };
        let (lo, hi) = (centroid(&lows), centroid(&highs));
        assert!(lo > hi + 0.002 * SR, "lows {lo} highs {hi}");
    }

    #[test]
    fn spring_driver_clips_hard_picks() {
        // Ten times the input gives clearly less than ten times the wet signal: the 12AT7
        // driver saturates, as on a Fender tank at a loud setting.
        let wet_db = |level: f32| {
            let mut r = reverb(on(ReverbKind::Spring));
            let mut x: Vec<f32> = (0..(0.5 * SR) as usize)
                .map(|i| {
                    let t = i as f32 / SR;
                    level * (t * 440.0 * TAU).sin() * (-t * 8.0).exp()
                })
                .collect();
            let dry = x.clone();
            r.process(&mut x);
            let wet: Vec<f32> = x.iter().zip(&dry).map(|(a, b)| a - b).collect();
            energy_db(&wet)
        };
        let soft = wet_db(0.05);
        let hard = wet_db(1.0);
        let gain = hard - soft;
        assert!(gain < 26.0 - 2.0, "{gain:.1} dB for +26 dB in");
        assert!(gain > 10.0, "{gain:.1} dB");
    }

    #[test]
    fn switching_off_fades_then_goes_idle() {
        let mut r = reverb(on(ReverbKind::Hall));
        let mut x = vec![0.0f32; 4_800];
        x[0] = 1.0;
        r.process(&mut x);
        r.set_controls(ReverbControls {
            on: false,
            ..r.controls()
        });
        let mut tail = vec![0.0f32; 24_000];
        r.process(&mut tail);
        // No jump at the switch.
        assert!(tail[0].abs() < 0.05, "{}", tail[0]);
        let mut silent = vec![0.0f32; 4_800];
        r.process(&mut silent);
        assert!(silent.iter().all(|&v| v == 0.0));
        assert!(r.idle);
    }

    #[test]
    fn kind_change_fades_through_silence() {
        let mut r = reverb(on(ReverbKind::Hall));
        let mut seed = 1u32;
        let mut noise = move || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 9) as f32 / (1 << 23) as f32 - 0.5
        };
        let wet_rms = |r: &mut Reverb, noise: &mut dyn FnMut() -> f32, n: usize| {
            let mut e = 0.0;
            for _ in 0..n / 64 {
                let mut x: Vec<f32> = (0..64).map(|_| noise()).collect();
                let dry = x.clone();
                r.process(&mut x);
                e += x
                    .iter()
                    .zip(&dry)
                    .map(|(a, b)| (a - b).powi(2))
                    .sum::<f32>();
            }
            (e / n as f32).sqrt()
        };
        let before = wet_rms(&mut r, &mut noise, 24_000);
        r.set_controls(on(ReverbKind::Room));
        // The dip: within a few ms the wet signal has nearly gone.
        let _ = wet_rms(&mut r, &mut noise, 1_920);
        let dip = wet_rms(&mut r, &mut noise, 640);
        assert!(dip < before * 0.1, "{dip} vs {before}");
        let _ = wet_rms(&mut r, &mut noise, 12_000);
        assert_eq!(r.kind, ReverbKind::Room);
        let after = wet_rms(&mut r, &mut noise, 12_000);
        assert!(after > before * 0.3, "{after} vs {before}");
    }

    #[test]
    fn stays_finite_and_bounded_at_the_extremes() {
        for kind in ReverbKind::ALL {
            let mut r = reverb(ReverbControls {
                decay: 1.0,
                tone: 1.0,
                ..on(kind)
            });
            let mut x: Vec<f32> = (0..(3.0 * SR) as usize)
                .map(|i| {
                    if i < 48_000 {
                        (i as f32 * 0.05).sin()
                    } else {
                        0.0
                    }
                })
                .collect();
            r.process(&mut x);
            assert!(
                x.iter().all(|v| v.is_finite() && v.abs() < 20.0),
                "{kind:?}"
            );
        }
    }

    #[test]
    fn works_at_other_sample_rates() {
        for sr in [44_100.0, 96_000.0, 192_000.0] {
            assert!(stretch_for(sr) <= MAX_STRETCH);
            let mut r = Reverb::new(sr);
            r.set_controls(on(ReverbKind::Spring));
            r.reset();
            let mut x = vec![0.0f32; sr as usize / 2];
            x[0] = 1.0;
            r.process(&mut x);
            assert!(x.iter().all(|v| v.is_finite()));
            assert!(x[1..].iter().any(|v| v.abs() > 1e-4));
        }
    }

    #[test]
    fn knobs_are_clamped() {
        let c = ReverbControls {
            decay: 2.0,
            tone: -1.0,
            mix: f32::NAN,
            ..ReverbControls::default()
        }
        .clamped();
        assert_eq!((c.decay, c.tone, c.mix), (1.0, 0.0, 0.5));
    }

    #[test]
    fn decay_range_is_exponential() {
        let c = ReverbControls {
            kind: ReverbKind::Hall,
            decay: 0.0,
            ..ReverbControls::default()
        };
        assert!((c.rt60() - 1.2).abs() < 1e-4);
        let top = ReverbControls { decay: 1.0, ..c };
        assert!((top.rt60() - 10.0).abs() < 1e-3);
    }
}
