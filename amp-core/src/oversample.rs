//! Oversampling with cascaded polyphase IIR half-band filters.
//!
//! Each 2× stage is a pair of all-pass chains (the design of Laurent de Soras' HIIR library):
//! no lookahead and a group delay of a few samples, so the amp keeps its immediacy. Nonlinear
//! stages run between [`Oversampler::process`]'s upsampling and downsampling.

/// Largest number of all-pass coefficients in one half-band stage.
const MAX_COEFS: usize = 12;

/// The 2× stages, from the base rate upwards: (coefficients, transition bandwidth).
///
/// The first stage sees the whole audio band and needs a steep transition; the later ones only
/// have to reject images far above the audio band.
const STAGES: [(usize, f64); 3] = [(12, 0.03), (6, 0.2), (4, 0.3)];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Factor {
    X1,
    X2,
    #[default]
    X4,
    X8,
}

impl Factor {
    pub fn ratio(self) -> usize {
        match self {
            Factor::X1 => 1,
            Factor::X2 => 2,
            Factor::X4 => 4,
            Factor::X8 => 8,
        }
    }

    pub fn from_ratio(ratio: usize) -> Option<Self> {
        match ratio {
            1 => Some(Factor::X1),
            2 => Some(Factor::X2),
            4 => Some(Factor::X4),
            8 => Some(Factor::X8),
            _ => None,
        }
    }

    /// The factor that brings `sample_rate` to about 176–192 kHz inside: 4× up to 48 kHz, 2× at
    /// 88.2–96 kHz, none from 176.4 kHz. The nonlinear stages cost the same at any host rate.
    pub fn for_rate(sample_rate: f32) -> Self {
        if sample_rate >= 176_000.0 {
            Factor::X1
        } else if sample_rate >= 88_000.0 {
            Factor::X2
        } else {
            Factor::X4
        }
    }

    /// [`Factor::for_rate`], halved or doubled by the player's choice.
    pub fn for_quality(sample_rate: f32, quality: Oversampling) -> Self {
        let ratio = Self::for_rate(sample_rate).ratio();
        let ratio = match quality {
            Oversampling::Low => ratio / 2,
            Oversampling::Standard | Oversampling::Hybrid => ratio,
            Oversampling::High => ratio * 2,
        };
        // From 176.4 kHz the host's own rate is the lowest there is.
        Self::from_ratio(ratio).unwrap_or(Factor::X1)
    }

    fn stages(self) -> usize {
        self.ratio().trailing_zeros() as usize
    }
}

/// How fast the amps and pedals run inside, the player's trade between CPU and aliasing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Oversampling {
    Low,
    #[default]
    Standard,
    High,
    /// Each amp at `Low`, with the stages that need it ([`crate::Chain::fast`]) at `Standard`;
    /// everything else at `Standard`.
    Hybrid,
}

impl Oversampling {
    /// The app saves the index: new ones go last.
    pub const ALL: [Self; 4] = [Self::Low, Self::Standard, Self::High, Self::Hybrid];

    /// The internal rate, for a host at 48 or 96 kHz.
    pub fn name(self) -> &'static str {
        match self {
            Self::Low => "96 kHz",
            Self::Standard => "192 kHz",
            Self::High => "384 kHz",
            Self::Hybrid => "Hybrid",
        }
    }
}

/// Runs part of an already oversampled chain twice as fast, one sample at a time: two calls of
/// `fast` for each of [`Doubler::process`]'s.
#[derive(Debug, Clone)]
pub(crate) struct Doubler {
    up: HalfBand,
    down: HalfBand,
}

impl Doubler {
    /// Steeper than the second stage's filter: what folds here still goes through the power amp.
    pub(crate) fn new() -> Self {
        let filter = HalfBand::new(8, 0.1);
        Self {
            up: filter.clone(),
            down: filter,
        }
    }

    pub(crate) fn reset(&mut self) {
        self.up.reset();
        self.down.reset();
    }

    #[inline]
    pub(crate) fn process(&mut self, x: f64, mut fast: impl FnMut(f64) -> f64) -> f64 {
        let (a, b) = self.up.run(x as f32, x as f32);
        let (a, b) = (fast(a.into()) as f32, fast(b.into()) as f32);
        let (a, b) = self.down.run(b, a);
        0.5 * f64::from(a + b)
    }
}

/// Up- and downsamples blocks around a closure that runs at the high rate.
pub struct Oversampler {
    factor: Factor,
    max_block: usize,
    up: [HalfBand; 3],
    down: [HalfBand; 3],
    buf_a: Vec<f32>,
    buf_b: Vec<f32>,
}

impl Oversampler {
    /// Allocates: call outside the audio thread. `max_block` is the longest slice one
    /// [`Oversampler::process`] call handles at once; longer blocks are split.
    pub fn new(factor: Factor, max_block: usize) -> Self {
        assert!(max_block > 0);
        let stage = |i: usize| HalfBand::new(STAGES[i].0, STAGES[i].1);
        let len = max_block * Factor::X8.ratio();
        Self {
            factor,
            max_block,
            up: [stage(0), stage(1), stage(2)],
            down: [stage(0), stage(1), stage(2)],
            buf_a: vec![0.0; len],
            buf_b: vec![0.0; len],
        }
    }

    pub fn factor(&self) -> Factor {
        self.factor
    }

    /// Real-time safe: the buffers are sized for the largest factor.
    pub fn set_factor(&mut self, factor: Factor) {
        if factor != self.factor {
            self.factor = factor;
            self.reset();
        }
    }

    pub fn reset(&mut self) {
        for stage in self.up.iter_mut().chain(self.down.iter_mut()) {
            stage.reset();
        }
    }

    /// Upsample `block`, run `high_rate` on the oversampled signal, downsample back into
    /// `block`. Real-time safe.
    pub fn process(&mut self, block: &mut [f32], mut high_rate: impl FnMut(&mut [f32])) {
        let stages = self.factor.stages();
        if stages == 0 {
            high_rate(block);
            return;
        }
        for chunk in block.chunks_mut(self.max_block) {
            // Up: chunk → a → b → a …, the final stage's output ends in `out`.
            let mut len = chunk.len();
            self.up[0].upsample(chunk, &mut self.buf_a[..len * 2]);
            len *= 2;
            let mut in_a = true;
            for stage in &mut self.up[1..stages] {
                let (src, dst) = if in_a {
                    (&self.buf_a[..len], &mut self.buf_b[..len * 2])
                } else {
                    (&self.buf_b[..len], &mut self.buf_a[..len * 2])
                };
                stage.upsample(src, dst);
                len *= 2;
                in_a = !in_a;
            }

            let out = if in_a {
                &mut self.buf_a
            } else {
                &mut self.buf_b
            };
            high_rate(&mut out[..len]);

            // Down: the same path backwards, ending in `chunk`.
            for stage in self.down[1..stages].iter_mut().rev() {
                let (src, dst) = if in_a {
                    (&self.buf_a[..len], &mut self.buf_b[..len / 2])
                } else {
                    (&self.buf_b[..len], &mut self.buf_a[..len / 2])
                };
                stage.downsample(src, dst);
                len /= 2;
                in_a = !in_a;
            }
            let src = if in_a { &self.buf_a } else { &self.buf_b };
            self.down[0].downsample(&src[..len], chunk);
        }
    }
}

/// One 2× polyphase half-band filter: two chains of first-order all-pass sections.
#[derive(Debug, Clone)]
struct HalfBand {
    n: usize,
    coefs: [f32; MAX_COEFS],
    x: [f32; MAX_COEFS],
    y: [f32; MAX_COEFS],
}

impl HalfBand {
    fn new(n: usize, transition: f64) -> Self {
        assert!(n <= MAX_COEFS);
        let mut coefs = [0.0; MAX_COEFS];
        for (c, v) in coefs.iter_mut().zip(design(n, transition)) {
            *c = v as f32;
        }
        Self {
            n,
            coefs,
            x: [0.0; MAX_COEFS],
            y: [0.0; MAX_COEFS],
        }
    }

    fn reset(&mut self) {
        self.x = [0.0; MAX_COEFS];
        self.y = [0.0; MAX_COEFS];
    }

    /// Even coefficients filter `a`, odd ones filter `b`.
    #[inline]
    fn run(&mut self, mut a: f32, mut b: f32) -> (f32, f32) {
        let mut i = 0;
        while i + 1 < self.n {
            let ya = (a - self.y[i]) * self.coefs[i] + self.x[i];
            self.x[i] = a;
            self.y[i] = ya;
            a = ya;
            let yb = (b - self.y[i + 1]) * self.coefs[i + 1] + self.x[i + 1];
            self.x[i + 1] = b;
            self.y[i + 1] = yb;
            b = yb;
            i += 2;
        }
        if i < self.n {
            let ya = (a - self.y[i]) * self.coefs[i] + self.x[i];
            self.x[i] = a;
            self.y[i] = ya;
            a = ya;
        }
        (a, b)
    }

    fn upsample(&mut self, input: &[f32], output: &mut [f32]) {
        debug_assert_eq!(output.len(), input.len() * 2);
        for (&x, pair) in input.iter().zip(output.as_chunks_mut::<2>().0) {
            let (a, b) = self.run(x, x);
            *pair = [a, b];
        }
    }

    fn downsample(&mut self, input: &[f32], output: &mut [f32]) {
        debug_assert_eq!(input.len(), output.len() * 2);
        for (pair, y) in input.as_chunks::<2>().0.iter().zip(output.iter_mut()) {
            let (a, b) = self.run(pair[1], pair[0]);
            *y = 0.5 * (a + b);
        }
    }
}

/// All-pass coefficients of a half-band elliptic filter with `n` coefficients and the given
/// transition bandwidth (relative to the high rate's Nyquist; 0 < transition < 0.5).
/// After de Soras, `PolyphaseIir2Designer::compute_coefs_spec_order_tbw`.
fn design(n: usize, transition: f64) -> Vec<f64> {
    use std::f64::consts::PI;
    assert!(n > 0 && transition > 0.0 && transition < 0.5);

    let mut k = ((1.0 - transition * 2.0) * PI / 4.0).tan();
    k *= k;
    let kksqrt = (1.0 - k * k).powf(0.25);
    let e = 0.5 * (1.0 - kksqrt) / (1.0 + kksqrt);
    let e2 = e * e;
    let e4 = e2 * e2;
    let q = e * (1.0 + e4 * (2.0 + e4 * (15.0 + 150.0 * e4)));
    let order = (n * 2 + 1) as f64;

    (1..=n)
        .map(|c| {
            let c = c as f64;
            let mut num = 0.0;
            let mut i = 0i32;
            let mut sign = 1.0;
            loop {
                let term = q.powi(i * (i + 1)) * ((i * 2 + 1) as f64 * c * PI / order).sin() * sign;
                num += term;
                sign = -sign;
                i += 1;
                if term.abs() <= 1e-100 {
                    break;
                }
            }
            num *= q.powf(0.25);

            let mut den = 0.0;
            let mut i = 1i32;
            let mut sign = -1.0;
            loop {
                let term = q.powi(i * i) * ((i * 2) as f64 * c * PI / order).cos() * sign;
                den += term;
                sign = -sign;
                i += 1;
                if term.abs() <= 1e-100 {
                    break;
                }
            }
            den += 0.5;

            let ww = num / den;
            let wwsq = ww * ww;
            let x = ((1.0 - wwsq * k) * (1.0 - wwsq / k)).sqrt() / (1.0 + wwsq);
            (1.0 - x) / (1.0 + x)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    const SR: f32 = 48_000.0;

    fn sine(freq: f32, amp: f32, len: usize) -> Vec<f32> {
        (0..len)
            .map(|i| amp * (TAU * freq * i as f32 / SR).sin())
            .collect()
    }

    /// Amplitude of `freq` in `x` (Goertzel over the whole slice, Hann window).
    fn level(x: &[f32], freq: f32) -> f32 {
        let n = x.len() as f32;
        let w = TAU * freq / SR;
        let (mut s1, mut s2) = (0.0f64, 0.0f64);
        let coeff = 2.0 * (w as f64).cos();
        for (i, &v) in x.iter().enumerate() {
            let hann = 0.5 - 0.5 * (TAU * i as f32 / n).cos();
            let s = (v * hann) as f64 + coeff * s1 - s2;
            s2 = s1;
            s1 = s;
        }
        let power = s1 * s1 + s2 * s2 - coeff * s1 * s2;
        (power.sqrt() as f32) * 4.0 / n
    }

    fn db(x: f32) -> f32 {
        20.0 * x.max(1e-12).log10()
    }

    #[test]
    fn coefficients_are_stable_and_increasing() {
        for (n, tbw) in STAGES {
            let c = design(n, tbw);
            assert!(c.iter().all(|&v| v > 0.0 && v < 1.0), "{c:?}");
            assert!(c.windows(2).all(|w| w[0] < w[1]), "{c:?}");
        }
    }

    #[test]
    fn quality_sets_the_internal_rate() {
        for (rate, ratios) in [
            (48_000.0, [2, 4, 8, 4]),
            (96_000.0, [1, 2, 4, 2]),
            (192_000.0, [1, 1, 2, 1]),
        ] {
            assert_eq!(
                Oversampling::ALL.map(|q| Factor::for_quality(rate, q).ratio()),
                ratios
            );
        }
    }

    #[test]
    fn x1_is_identity() {
        let mut os = Oversampler::new(Factor::X1, 64);
        let mut x = sine(1000.0, 0.5, 300);
        let orig = x.clone();
        os.process(&mut x, |_| {});
        assert_eq!(x, orig);
    }

    #[test]
    fn passband_is_flat() {
        for factor in [Factor::X2, Factor::X4, Factor::X8] {
            for freq in [100.0, 1_000.0, 10_000.0, 18_000.0] {
                let mut os = Oversampler::new(factor, 128);
                let mut x = sine(freq, 0.5, 48_000);
                os.process(&mut x, |_| {});
                let gain = db(level(&x[4_800..], freq) / 0.5);
                assert!(gain.abs() < 0.1, "{factor:?} {freq} Hz: {gain:.3} dB");
            }
        }
    }

    #[test]
    fn oversampled_signal_holds_the_input() {
        let mut os = Oversampler::new(Factor::X4, 256);
        let mut x = sine(1_000.0, 0.5, 4_800);
        let mut peak: f32 = 0.0;
        os.process(&mut x, |hi| {
            assert_eq!(hi.len() % 4, 0);
            peak = hi.iter().fold(peak, |m, v| m.max(v.abs()));
        });
        assert!((peak - 0.5).abs() < 0.01, "{peak}");
    }

    #[test]
    fn reduces_aliasing_of_a_nonlinearity() {
        // A hard-driven 5 kHz sine: odd harmonics above Nyquist fold back to 3, 13 and 23 kHz.
        let drive = |s: &mut [f32]| s.iter_mut().for_each(|v| *v = (8.0 * *v).tanh());
        let aliases = [3_000.0, 13_000.0, 23_000.0];
        let worst = |factor| {
            let mut os = Oversampler::new(factor, 256);
            let mut x = sine(5_000.0, 0.5, 48_000);
            os.process(&mut x, drive);
            aliases
                .iter()
                .map(|&f| db(level(&x[4_800..], f)))
                .fold(f32::MIN, f32::max)
        };
        let plain = worst(Factor::X1);
        let x4 = worst(Factor::X4);
        let x8 = worst(Factor::X8);
        assert!(
            plain > -45.0,
            "the test signal must alias without oversampling: {plain:.1} dB"
        );
        // Measured: about -17 dB without oversampling, -87 dB at 4× (the alias at 23 kHz,
        // folded from the 25 kHz harmonic, sits in the first stage's transition band).
        assert!(
            x4 < -80.0,
            "4×: {x4:.1} dB vs {plain:.1} dB without oversampling"
        );
        assert!(x8 <= x4 + 1.0, "8×: {x8:.1} dB vs 4×: {x4:.1} dB");
    }

    #[test]
    fn splits_long_blocks() {
        let mut a = Oversampler::new(Factor::X4, 64);
        let mut b = Oversampler::new(Factor::X4, 1024);
        let mut x = sine(440.0, 0.5, 1000);
        let mut y = x.clone();
        a.process(&mut x, |_| {});
        b.process(&mut y, |_| {});
        for (p, q) in x.iter().zip(&y) {
            assert!((p - q).abs() < 1e-6);
        }
    }
}
