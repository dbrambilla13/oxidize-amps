//! The loudspeaker cabinet: convolution with a measured impulse response (IR).
//!
//! [`Cabinet`] adds no latency. The first [`PART`] taps of the IR run as a direct FIR; the rest
//! is split into partitions of [`PART`] taps, each convolved in the frequency domain
//! (uniformly partitioned overlap-save) one block late, which is exactly when its output is due.
//! All buffers are sized in [`Cabinet::new`]; [`Cabinet::process`] never allocates.

use std::fmt;
use std::sync::Arc;

use crate::cone::Cone;
use realfft::num_complex::Complex;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};

/// Partition length in samples, and so the length of the direct FIR head. Every `PART` samples
/// the tail costs one 2·`PART` FFT pair and one complex multiply-add per partition and bin.
pub const PART: usize = 128;

/// Longer IRs are cut here: a cabinet's response has died away long before, and the cost of the
/// tail grows with its length.
pub const MAX_IR_SECONDS: f32 = 0.5;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IrError {
    Empty,
    Silent,
}

impl fmt::Display for IrError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            IrError::Empty => write!(f, "the IR is empty"),
            IrError::Silent => write!(f, "the IR is silent"),
        }
    }
}

impl std::error::Error for IrError {}

/// Prepare an IR for a signal at `sample_rate`: resample it if needed, cut it at
/// [`MAX_IR_SECONDS`] and scale it so that a guitar amp comes out as loud as it went in.
pub fn prepare_ir(ir: Vec<f32>, ir_rate: u32, sample_rate: u32) -> Result<Vec<f32>, IrError> {
    if ir.is_empty() {
        return Err(IrError::Empty);
    }
    let mut ir = if ir_rate == sample_rate || ir_rate == 0 {
        ir
    } else {
        resample(&ir, ir_rate, sample_rate)
    };
    ir.truncate(((MAX_IR_SECONDS * sample_rate as f32) as usize).max(1));
    if to_unity(&mut ir, sample_rate) {
        Ok(ir)
    } else {
        Err(IrError::Silent)
    }
}

/// Scale the IR so that a guitar amp goes through it at unity gain ([`guitar_gain`]); `false`,
/// and nothing done, if it is silent.
pub(crate) fn to_unity(ir: &mut [f32], sample_rate: u32) -> bool {
    let level = level(ir, sample_rate);
    if !level.is_finite() || level <= 0.0 {
        return false;
    }
    ir.iter_mut().for_each(|v| *v *= (1.0 / level) as f32);
    true
}

/// The two sides of a stereo IR scaled alike, so that together they are as powerful as two at
/// unity gain.
pub(crate) fn pair_to_unity(sides: &mut [Vec<f32>; 2], sample_rate: u32) {
    let [l, r] = [&sides[0], &sides[1]].map(|ir| level(ir, sample_rate));
    let level = ((l * l + r * r) / 2.0).sqrt();
    if level.is_finite() && level > 0.0 {
        let scale = (1.0 / level) as f32;
        sides.iter_mut().flatten().for_each(|v| *v *= scale);
    }
}

/// What [`to_unity`] divides by. With next to nothing in the guitar's band (rumble, a click) it is
/// the energy, so that the IR never ends up above unit energy.
fn level(ir: &[f32], sample_rate: u32) -> f64 {
    let energy: f64 = ir.iter().map(|&v| (v as f64) * (v as f64)).sum();
    guitar_gain(ir, sample_rate).max(energy.sqrt())
}

/// The gain an IR has for a guitar amp: RMS over 100 Hz to 5 kHz, each octave counting the same.
/// On a DI the loudness then moves by +1.5 to -4 dB against no cabinet, most on a high-gain
/// amp whose fizz a dark cabinet takes away; with unit energy it rose by 5 to 13 dB.
pub(crate) fn guitar_gain(ir: &[f32], sample_rate: u32) -> f64 {
    let n = ir.len().max(sample_rate as usize / 4).next_power_of_two();
    let fft = RealFftPlanner::<f32>::new().plan_fft_forward(n);
    let mut time = fft.make_input_vec();
    for (t, &v) in time.iter_mut().zip(ir) {
        *t = v;
    }
    let mut spectrum = fft.make_output_vec();
    // The sizes come from the plan, so this cannot fail.
    let _ = fft.process(&mut time, &mut spectrum);
    let bin = sample_rate as f64 / n as f64;
    let (mut power, mut weight) = (0.0, 0.0);
    for (k, c) in spectrum.iter().enumerate() {
        let hz = k as f64 * bin;
        if (100.0..5000.0).contains(&hz) {
            power += c.norm_sqr() as f64 / hz;
            weight += 1.0 / hz;
        }
    }
    (power / weight).sqrt()
}

/// Windowed-sinc resampling (Blackman, 64 zero crossings each side). Slow, but IRs are short and
/// this runs off the audio thread.
fn resample(x: &[f32], from: u32, to: u32) -> Vec<f32> {
    use std::f64::consts::PI;
    const HALF: f64 = 64.0;
    let ratio = to as f64 / from as f64;
    let cutoff = ratio.min(1.0); // lowpass at the lower Nyquist
    let out_len = ((x.len() as f64) * ratio).ceil() as usize;
    let half_width = HALF / cutoff;
    (0..out_len)
        .map(|j| {
            let t = j as f64 / ratio;
            let lo = (t - half_width).ceil().max(0.0) as usize;
            let hi = ((t + half_width).floor() as usize).min(x.len() - 1);
            let mut acc = 0.0;
            for (i, &v) in x.iter().enumerate().take(hi + 1).skip(lo) {
                let d = i as f64 - t;
                let arg = d * cutoff;
                let sinc = if arg.abs() < 1e-12 {
                    1.0
                } else {
                    (PI * arg).sin() / (PI * arg)
                };
                let w = 0.42
                    + 0.5 * (PI * d / half_width).cos()
                    + 0.08 * (2.0 * PI * d / half_width).cos();
                acc += v as f64 * sinc * cutoff * w;
            }
            acc as f32
        })
        .collect()
}

/// Zero-latency convolution with one IR. Build it off the audio thread (it allocates), then
/// hand it over; `process` and `reset` are real-time safe. It can run two signals, the two sides
/// of a stereo one, each with its own history.
pub struct Cabinet {
    kernel: Kernel,
    /// What the left and the right of a stereo signal go through, if not `kernel`.
    sides: Option<[Kernel; 2]>,
    left: History,
    right: History,
    fft: Arc<dyn RealToComplex<f32>>,
    ifft: Arc<dyn ComplexToReal<f32>>,
    time: Vec<f32>,
    acc: Vec<Complex<f32>>,
    scratch: Vec<Complex<f32>>,
    len: usize,
}

/// An IR ready to convolve with.
struct Kernel {
    /// The IR's first `PART` taps, reversed, for the direct FIR.
    head_rev: Vec<f32>,
    /// Spectra of the following partitions, scaled for the unnormalized inverse FFT.
    parts: Vec<Vec<Complex<f32>>>,
}

impl Kernel {
    fn new(ir: &[f32], fft: &dyn RealToComplex<f32>) -> Self {
        let n = 2 * PART;
        let scale = 1.0 / n as f32;
        let head = &ir[..ir.len().min(PART)];
        let parts = ir
            .get(PART..)
            .unwrap_or(&[])
            .chunks(PART)
            .map(|chunk| {
                let mut time = vec![0.0; n];
                for (t, &v) in time.iter_mut().zip(chunk) {
                    *t = v * scale;
                }
                let mut spec = fft.make_output_vec();
                let _ = fft.process(&mut time, &mut spec);
                spec
            })
            .collect();
        Self {
            head_rev: head.iter().rev().copied().collect(),
            parts,
        }
    }
}

/// What one side has played.
#[derive(Clone)]
struct History {
    /// The previous input block, then the current one as it fills.
    input: Vec<f32>,
    /// Position in the current block.
    pos: usize,
    /// Spectra of past input block pairs, newest at `fdl_pos`.
    fdl: Vec<Vec<Complex<f32>>>,
    fdl_pos: usize,
    /// The tail's output for the current block.
    tail: Vec<f32>,
    /// The simulated speaker being pushed, before the linear part.
    cone: Option<Cone>,
}

impl History {
    fn reset(&mut self) {
        self.input.fill(0.0);
        self.tail.fill(0.0);
        self.fdl.iter_mut().for_each(|s| s.fill(Complex::default()));
        self.pos = 0;
        self.fdl_pos = 0;
        if let Some(cone) = &mut self.cone {
            cone.reset();
        }
    }
}

impl Cabinet {
    /// `ir` is used as given: run it through [`prepare_ir`] first.
    pub fn new(ir: &[f32]) -> Self {
        let n = 2 * PART;
        let mut planner = RealFftPlanner::<f32>::new();
        let fft = planner.plan_fft_forward(n);
        let ifft = planner.plan_fft_inverse(n);
        let bins = n / 2 + 1;
        let scratch_len = fft.get_scratch_len().max(ifft.get_scratch_len());
        let kernel = Kernel::new(ir, &*fft);
        let history = History {
            input: vec![0.0; n],
            pos: 0,
            fdl: vec![vec![Complex::default(); bins]; kernel.parts.len()],
            fdl_pos: 0,
            tail: vec![0.0; PART],
            cone: None,
        };

        Self {
            kernel,
            sides: None,
            left: history.clone(),
            right: history,
            fft,
            ifft,
            time: vec![0.0; n],
            acc: vec![Complex::default(); bins],
            scratch: vec![Complex::default(); scratch_len],
            len: ir.len(),
        }
    }

    pub(crate) fn with_cone(mut self, cone: Option<Cone>) -> Self {
        self.left.cone = cone.clone();
        self.right.cone = cone;
        self
    }

    /// The amp that pushes the speaker ([`Cone::set_amp`]).
    pub fn set_amp(&mut self, amp: Option<(f32, f32)>) {
        for side in [&mut self.left, &mut self.right] {
            if let Some(cone) = &mut side.cone {
                cone.set_amp(amp);
            }
        }
    }

    /// Give the left and the right of a stereo signal an IR each, as long as the first.
    pub(crate) fn with_sides(mut self, sides: Option<[Vec<f32>; 2]>) -> Self {
        debug_assert!(sides.iter().flatten().all(|ir| ir.len() == self.len));
        self.sides = sides.map(|irs| irs.map(|ir| Kernel::new(&ir, &*self.fft)));
        self
    }

    /// IR length in samples.
    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Clear the history: silence in, silence out.
    pub fn reset(&mut self) {
        self.left.reset();
        self.right.reset();
    }

    /// Convolve a mono `block` in place. Any length.
    pub fn process(&mut self, block: &mut [f32]) {
        self.run(block);
    }

    /// The left side of a stereo signal: what the cabinet sends to the left.
    pub fn process_left(&mut self, block: &mut [f32]) {
        self.swap_kernel(0);
        self.run(block);
        self.swap_kernel(0);
    }

    /// The right side of a stereo signal, through the same cabinet.
    pub fn process_right(&mut self, block: &mut [f32]) {
        std::mem::swap(&mut self.left, &mut self.right);
        self.swap_kernel(1);
        self.run(block);
        self.swap_kernel(1);
        std::mem::swap(&mut self.left, &mut self.right);
    }

    /// Trade the kernel in use with a side's own, if it has one.
    fn swap_kernel(&mut self, side: usize) {
        if let Some(own) = self.sides.as_mut().and_then(|s| s.get_mut(side)) {
            std::mem::swap(&mut self.kernel, own);
        }
    }

    /// Convolve `block` through `kernel`, with the history now in `left`.
    fn run(&mut self, block: &mut [f32]) {
        if let Some(cone) = &mut self.left.cone {
            cone.process(block);
        }
        let taps = self.kernel.head_rev.len();
        for sample in block.iter_mut() {
            let side = &mut self.left;
            let i = PART + side.pos;
            side.input[i] = *sample;
            let window = &side.input[i + 1 - taps..=i];
            let direct: f32 = window
                .iter()
                .zip(&self.kernel.head_rev)
                .map(|(x, h)| x * h)
                .sum();
            *sample = direct + side.tail[side.pos];
            side.pos += 1;
            if side.pos == PART {
                side.pos = 0;
                self.block_done();
            }
        }
    }

    /// A block is complete: store its spectrum, then compute the tail for the next block.
    fn block_done(&mut self) {
        let side = &mut self.left;
        if self.kernel.parts.is_empty() {
            side.input.copy_within(PART.., 0);
            return;
        }
        let count = self.kernel.parts.len();
        side.fdl_pos = (side.fdl_pos + 1) % count;
        self.time.copy_from_slice(&side.input);
        let _ = self.fft.process_with_scratch(
            &mut self.time,
            &mut side.fdl[side.fdl_pos],
            &mut self.scratch,
        );
        side.input.copy_within(PART.., 0);

        // Partition k (1-based) meets the input pair that ended k-1 blocks ago.
        self.acc.fill(Complex::default());
        for (k, part) in self.kernel.parts.iter().enumerate() {
            let x = &side.fdl[(side.fdl_pos + count - k) % count];
            for ((a, &xv), &hv) in self.acc.iter_mut().zip(x).zip(part) {
                *a += xv * hv;
            }
        }
        // DC and Nyquist of a real signal's spectrum are real; drop rounding residue.
        let last = self.acc.len() - 1;
        self.acc[0].im = 0.0;
        self.acc[last].im = 0.0;
        let _ = self
            .ifft
            .process_with_scratch(&mut self.acc, &mut self.time, &mut self.scratch);
        side.tail.copy_from_slice(&self.time[PART..]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn direct(x: &[f32], h: &[f32]) -> Vec<f32> {
        let mut y = vec![0.0; x.len()];
        for (i, out) in y.iter_mut().enumerate() {
            for (j, &b) in h.iter().enumerate().take(i + 1) {
                *out += x[i - j] * b;
            }
        }
        y
    }

    fn noise(n: usize, seed: u32) -> Vec<f32> {
        let mut s = seed;
        (0..n)
            .map(|_| {
                s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (s >> 8) as f32 / (1u32 << 24) as f32 - 0.5
            })
            .collect()
    }

    fn check(ir_len: usize, blocks: &[usize]) {
        let h: Vec<f32> = noise(ir_len, 7)
            .iter()
            .enumerate()
            .map(|(i, v)| v * (-(i as f32) / 400.0).exp())
            .collect();
        let x = noise(3000, 3);
        let expect = direct(&x, &h);
        let mut cab = Cabinet::new(&h);
        let mut y = x.clone();
        let mut start = 0;
        let mut b = 0;
        while start < y.len() {
            let end = (start + blocks[b % blocks.len()]).min(y.len());
            cab.process(&mut y[start..end]);
            start = end;
            b += 1;
        }
        for (i, (a, e)) in y.iter().zip(&expect).enumerate() {
            assert!((a - e).abs() < 1e-4, "ir {ir_len}, sample {i}: {a} vs {e}");
        }
    }

    #[test]
    fn the_right_side_has_its_own_history() {
        let h: Vec<f32> = noise(500, 7);
        let (l, r) = (noise(1_000, 1), noise(1_000, 2));
        let mut cab = Cabinet::new(&h);
        let (mut yl, mut yr) = (l.clone(), r.clone());
        for (a, b) in yl.chunks_mut(37).zip(yr.chunks_mut(37)) {
            cab.process(a);
            cab.process_right(b);
        }
        for (x, y) in [(l, yl), (r, yr)] {
            let mut alone = x;
            Cabinet::new(&h).process(&mut alone);
            assert_eq!(alone, y);
        }
    }

    #[test]
    fn matches_direct_convolution_with_no_latency() {
        check(1, &[64]);
        check(100, &[64]);
        check(PART, &[1, 7, 200]);
        check(PART + 1, &[64]);
        check(2100, &[64, 33, 128, 1, 500]);
        check(5 * PART, &[PART]);
    }

    #[test]
    fn unit_impulse_is_identity() {
        let mut cab = Cabinet::new(&[1.0]);
        let x = noise(500, 1);
        let mut y = x.clone();
        cab.process(&mut y);
        assert_eq!(x, y);
    }

    #[test]
    fn reset_clears_the_tail() {
        let h = noise(1000, 5);
        let mut cab = Cabinet::new(&h);
        let mut x = noise(700, 9);
        cab.process(&mut x);
        cab.reset();
        let mut silence = vec![0.0; 1200];
        cab.process(&mut silence);
        assert!(silence.iter().all(|&v| v == 0.0));
    }

    #[test]
    fn ir_gets_unity_gain_and_a_length_cap() {
        // The same dark cabinet recorded quiet or loud, played at two rates.
        for (level, rate) in [(0.01, 48_000), (3.0, 48_000), (0.5, 96_000)] {
            let ir: Vec<f32> = (0..200).map(|i| level * (-i as f32 / 12.0).exp()).collect();
            let ir = prepare_ir(ir, 48_000, rate).unwrap();
            let gain = guitar_gain(&ir, rate);
            assert!((gain - 1.0).abs() < 1e-3, "{level} at {rate}: {gain}");
        }
        // Rumble alone is not blown up to fill the band.
        let rumble: Vec<f32> = (0..24_000).map(|i| (i as f32 * 1e-3).sin()).collect();
        let rumble = prepare_ir(rumble, 48_000, 48_000).unwrap();
        let energy: f32 = rumble.iter().map(|v| v * v).sum();
        assert!(energy < 1.001, "{energy}");
        let long = prepare_ir(vec![0.1; 48_000], 48_000, 48_000).unwrap();
        assert_eq!(long.len(), 24_000);
    }

    #[test]
    fn resampling_keeps_length_ratio_and_tone() {
        // A 1 kHz tone at 44.1 kHz resampled to 48 kHz still completes a cycle every 48 samples.
        let x: Vec<f32> = (0..4410)
            .map(|i| (std::f32::consts::TAU * 1000.0 * i as f32 / 44_100.0).sin())
            .collect();
        let y = resample(&x, 44_100, 48_000);
        assert_eq!(y.len(), 4800);
        for (i, &v) in y.iter().enumerate().take(3000).skip(1000) {
            let expect = (std::f32::consts::TAU * 1000.0 * i as f32 / 48_000.0).sin();
            assert!((v - expect).abs() < 1e-2, "{i}: {v} vs {expect}");
        }
    }

    #[test]
    fn rejects_silent_or_empty_ir() {
        assert_eq!(
            prepare_ir(vec![0.0; 10], 48_000, 48_000),
            Err(IrError::Silent)
        );
        assert_eq!(prepare_ir(vec![], 48_000, 48_000), Err(IrError::Empty));
        assert_eq!(
            prepare_ir(vec![f32::NAN; 10], 48_000, 48_000),
            Err(IrError::Silent)
        );
    }
}
