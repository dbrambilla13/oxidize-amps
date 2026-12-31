//! A bucket-brigade chip between two low-passes, shared by the Analog delay, the chorus and the
//! flanger. The signal goes through the anti-aliasing filter, is sampled by the chip at its own
//! clock, travels along its buckets and is smoothed by the reconstruction filter. The delay sets
//! the clock. The two filters are solved in continuous time at each clock edge (the method of
//! Holters and Parker, DAFx 2018), so the chip runs at its real clock without resampling.

use std::f64::consts::{PI, TAU};

/// Level at which the chip's buckets saturate (1.0 is 0 dBFS).
const CLIP: f32 = 1.2;

/// Saturates smoothly towards ±`level`; nearly linear well below it.
#[inline]
pub(crate) fn soft_clip(x: f32, level: f32) -> f32 {
    level * (x / level).tanh()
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
        let (sin, cos) = self.im.sin_cos();
        Self::new(m * cos, m * sin)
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

/// A Butterworth low-pass of that order at that frequency, in Hz.
#[derive(Debug, Clone, Copy)]
pub(crate) enum LowPass {
    Third(f64),
    Fourth(f64),
}

/// A low-pass as a sum of one-pole sections, `H(s) = Σ 2·Re(r / (s − p))` over one pole of each
/// conjugate pair (a real pole counts half). With the input held over a sample, each section has
/// an exact solution at any instant, which is how the chip's clock edges fall between audio
/// samples.
#[derive(Debug, Clone, Copy, Default)]
struct Sections {
    /// Poles in rad/s, `r / p` for each, and `e^{pT}` for one audio sample.
    p: [C; 2],
    r_over_p: [C; 2],
    step: [C; 2],
}

impl Sections {
    fn new(filter: LowPass, sample_period: f64) -> Self {
        let (order, hz) = match filter {
            LowPass::Third(hz) => (3, hz),
            LowPass::Fourth(hz) => (4, hz),
        };
        let wc = TAU * hz;
        let pole = |k: usize| {
            let angle = PI * (0.5 + (2 * k + 1) as f64 / (2 * order) as f64);
            C::new(wc * angle.cos(), wc * angle.sin())
        };
        // Poles 0 and 1 are those with no negative imaginary part.
        let p = [pole(0), pole(1)];
        let r_over_p = std::array::from_fn(|k| {
            let mut d = p[k];
            for j in (0..order).filter(|&j| j != k) {
                d = d * (p[k] - pole(j));
            }
            let real = order == 3 && k == 1;
            d.inv() * (wc.powi(order as i32) * if real { 0.5 } else { 1.0 })
        });
        let step = p.map(|p| (p * sample_period).exp());
        Self { p, r_over_p, step }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Bbd {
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
    /// A chip that holds a signal for `samples` clock periods, half its stages. Allocates.
    pub(crate) fn new(samples: usize, input: LowPass, output: LowPass, sample_rate: f32) -> Self {
        let t = 1.0 / f64::from(sample_rate);
        Self {
            sample_period: t,
            input: Sections::new(input, t),
            output: Sections::new(output, t),
            in_state: [C::default(); 2],
            out_state: [C::default(); 2],
            buckets: vec![0.0; samples],
            index: 0,
            held: 0.0,
            phase: 0.0,
        }
    }

    pub(crate) fn clear(&mut self) {
        self.in_state = [C::default(); 2];
        self.out_state = [C::default(); 2];
        self.buckets.fill(0.0);
        self.index = 0;
        self.held = 0.0;
        self.phase = 0.0;
    }

    /// One audio sample in, held over the sample; the reconstruction filter's output at its end.
    /// `delay` in audio samples sets the clock.
    pub(crate) fn process(&mut self, x: f32, delay: f32) -> f32 {
        let t = self.sample_period;
        let u = x as f64;
        // Clock period in audio samples.
        let period = (delay as f64 / self.buckets.len() as f64).max(1e-2);
        let held_before = self.held as f64;
        let mut steps = [C::default(); 2];
        if self.phase < 1.0 {
            // Each filter's decay from the sample's start to the edge, and from the edge to its
            // end; a later edge in the same sample is one more period in.
            let mut into = self.input.p.map(|p| (p * (self.phase * t)).exp());
            let mut left = self.output.p.map(|p| (p * ((1.0 - self.phase) * t)).exp());
            let more = self.phase + period < 1.0;
            let along = |p: C, by: f64| if more { (p * by).exp() } else { C::ONE };
            let in_step = self.input.p.map(|p| along(p, period * t));
            let out_step = self.output.p.map(|p| along(p, -period * t));
            while self.phase < 1.0 {
                // The anti-aliasing filter's output at the edge.
                let mut sampled = 0.0;
                for i in 0..2 {
                    let e = into[i];
                    let now = e * self.in_state[i] + (e - C::ONE) * self.input.r_over_p[i] * u;
                    sampled += 2.0 * now.re;
                    into[i] = e * in_step[i];
                }
                let out = std::mem::replace(
                    &mut self.buckets[self.index],
                    soft_clip(sampled as f32, CLIP),
                );
                self.index = (self.index + 1) % self.buckets.len();
                // The held output steps at the edge; the reconstruction filter sees the step for
                // the rest of the sample.
                let delta = (out - self.held) as f64;
                self.held = out;
                for i in 0..2 {
                    steps[i] = steps[i] + (left[i] - C::ONE) * self.output.r_over_p[i] * delta;
                    left[i] = left[i] * out_step[i];
                }
                self.phase += period;
            }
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
