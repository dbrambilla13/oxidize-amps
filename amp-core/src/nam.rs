//! Neural Amp Modeler captures: the WaveNet that most `.nam` files hold (the A1 sizes and A2),
//! run in real time. Reading the file is `amp-ir`'s; what comes here is the shape of the network
//! and its weights, in the file's order.
//!
//! The network works on frames of `C` channels, with `C` a multiple of 4 fixed at compile time so
//! that the loops become SIMD. A network of another width is padded with channels that stay 0.

use crate::{Resampler, Smoothed};

/// Range of the block's Input and Output, in dB.
pub const GAIN_DB_RANGE: (f32, f32) = (-20.0, 20.0);

/// The block's controls. At 0 dB the capture gets the guitar at the level it was made for, and
/// comes out as loud as our amps.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NamControls {
    pub on: bool,
    pub input_db: f32,
    pub output_db: f32,
}

impl Default for NamControls {
    fn default() -> Self {
        Self {
            on: true,
            input_db: 0.0,
            output_db: 0.0,
        }
    }
}

/// The network runs in chunks of at most this many samples.
const CHUNK: usize = 64;
/// Samples a convolution takes in before its past is moved back to the start of its buffer.
const ROOM: usize = 1024;
/// Limits for a file we did not write: well above any real capture, low enough to allocate.
const MAX_SPAN: usize = 1 << 14;
const MAX_KERNEL: usize = 512;
const MAX_LAYERS: usize = 128;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Activation {
    Tanh,
    /// Leaky ReLU with this slope below 0 (0: a plain ReLU).
    Leaky(f32),
}

impl Activation {
    #[inline(always)]
    fn apply<const C: usize>(self, frames: &mut [[f32; C]]) {
        match self {
            Self::Tanh => {
                for v in frames.iter_mut().flatten() {
                    *v = tanh(*v);
                }
            }
            Self::Leaky(slope) => {
                for v in frames.iter_mut().flatten() {
                    *v *= if *v > 0.0 { 1.0 } else { slope };
                }
            }
        }
    }
}

/// tanh as a fraction of polynomials, within 1e-4, for loops the compiler turns into SIMD.
#[inline(always)]
fn tanh(x: f32) -> f32 {
    let x = x.clamp(-4.97, 4.97);
    let s = x * x;
    let y = x * (135_135.0 + s * (17_325.0 + s * (378.0 + s)))
        / (135_135.0 + s * (62_370.0 + s * (3_150.0 + s * 28.0)));
    y.clamp(-1.0, 1.0)
}

/// One dilated convolution of a layer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LayerShape {
    pub kernel: usize,
    pub dilation: usize,
    pub activation: Activation,
}

/// One array of layers.
#[derive(Debug, Clone, PartialEq)]
pub struct ArrayShape {
    /// 1 for the first array, then the channels of the one before.
    pub inputs: usize,
    pub channels: usize,
    pub layers: Vec<LayerShape>,
    /// Outputs of the array's head, its kernel and whether it has a bias.
    pub head: usize,
    pub head_kernel: usize,
    pub head_bias: bool,
}

const BAD_SHAPE: &str = "its network has a size this version cannot run";
const BAD_WEIGHTS: &str = "the file is damaged: its weights do not fit its network";

/// Weights in the file's order.
struct Weights<'a>(std::slice::Iter<'a, f32>);

impl Weights<'_> {
    fn next(&mut self) -> Result<f32, &'static str> {
        self.0
            .next()
            .copied()
            .filter(|w| w.is_finite())
            .ok_or(BAD_WEIGHTS)
    }

    fn frame<const C: usize>(&mut self, used: usize) -> Result<[f32; C], &'static str> {
        let mut frame = [0.0; C];
        for v in frame.iter_mut().take(used) {
            *v = self.next()?;
        }
        Ok(frame)
    }
}

/// A causal dilated convolution, from `C` channels to `C`.
struct Conv<const C: usize> {
    /// Per tap, oldest first: `[input][output]`.
    taps: Vec<[[f32; C]; C]>,
    bias: [f32; C],
    dilation: usize,
    /// How far back the first tap reaches.
    span: usize,
    /// The input so far; the next chunk goes to `at`, after at least `span` samples of past.
    past: Vec<[f32; C]>,
    at: usize,
    /// The input while the guitar is silent, which is not 0.
    rest: [f32; C],
}

impl<const C: usize> Conv<C> {
    fn new(
        weights: &mut Weights,
        (inputs, outputs): (usize, usize),
        kernel: usize,
        dilation: usize,
        bias: bool,
    ) -> Result<Self, &'static str> {
        let span = kernel
            .checked_sub(1)
            .and_then(|k| k.checked_mul(dilation))
            .filter(|&s| s <= MAX_SPAN && kernel <= MAX_KERNEL && dilation > 0)
            .ok_or(BAD_SHAPE)?;
        let mut taps = vec![[[0.0; C]; C]; kernel];
        for out in 0..outputs {
            for input in 0..inputs {
                for tap in &mut taps {
                    tap[input][out] = weights.next()?;
                }
            }
        }
        Ok(Self {
            taps,
            bias: weights.frame(if bias { outputs } else { 0 })?,
            dilation,
            span,
            past: vec![[0.0; C]; span + ROOM],
            at: span,
            rest: [0.0; C],
        })
    }

    fn reset(&mut self) {
        self.past[..self.span].fill(self.rest);
        self.at = self.span;
    }

    #[inline(always)]
    fn process(&mut self, x: &[[f32; C]], out: &mut [[f32; C]]) {
        if self.at + x.len() > self.past.len() {
            self.past.copy_within(self.at - self.span..self.at, 0);
            self.at = self.span;
        }
        self.past[self.at..self.at + x.len()].copy_from_slice(x);
        let first = self.at - self.span;
        for (t, out) in out.iter_mut().enumerate() {
            let mut sum = self.bias;
            for (tap, frame) in self
                .taps
                .iter()
                .zip(self.past[first + t..].iter().step_by(self.dilation))
            {
                add_product(&mut sum, tap, frame);
            }
            *out = sum;
        }
        self.at += x.len();
    }
}

/// `sum += matrix · x`
#[inline(always)]
fn add_product<const C: usize>(sum: &mut [f32; C], matrix: &[[f32; C]; C], x: &[f32; C]) {
    for (column, x) in matrix.iter().zip(x) {
        for (s, w) in sum.iter_mut().zip(column) {
            *s += w * x;
        }
    }
}

struct Layer<const C: usize> {
    conv: Conv<C>,
    /// The guitar's weight in each channel.
    mixin: [f32; C],
    activation: Activation,
    /// `[input][output]`
    mix: [[f32; C]; C],
    bias: [f32; C],
}

/// One array, whatever its width.
trait Array: Send {
    /// Run on `guitar` and on what the array before gave, if any.
    fn process(&mut self, guitar: &[f32], before: Option<&dyn Array>);
    /// Sample `t` of the last chunk: what goes to the next array's layers, and to its head.
    fn output(&self, t: usize) -> (&[f32], &[f32]);
    fn reset(&mut self);
    /// Take what the array holds now as its state at rest.
    fn settle(&mut self);
}

struct Layers<const C: usize> {
    /// `[input][output]`
    input: Vec<[f32; C]>,
    layers: Vec<Layer<C>>,
    head: Conv<C>,
    x: [[f32; C]; CHUNK],
    z: [[f32; C]; CHUNK],
    skip: [[f32; C]; CHUNK],
    out: [[f32; C]; CHUNK],
}

impl<const C: usize> Layers<C> {
    fn boxed(shape: &ArrayShape, weights: &mut Weights) -> Result<Box<dyn Array>, &'static str> {
        let n = shape.channels;
        let input = (0..n)
            .map(|_| (0..shape.inputs).map(|_| weights.next()).collect())
            .collect::<Result<Vec<Vec<f32>>, _>>()?;
        let layers = shape
            .layers
            .iter()
            .map(|l| {
                let conv = Conv::new(weights, (n, n), l.kernel, l.dilation, true)?;
                let mixin = weights.frame(n)?;
                let mut mix = [[0.0; C]; C];
                for out in 0..n {
                    for column in mix.iter_mut().take(n) {
                        column[out] = weights.next()?;
                    }
                }
                Ok(Layer {
                    conv,
                    mixin,
                    activation: l.activation,
                    mix,
                    bias: weights.frame(n)?,
                })
            })
            .collect::<Result<_, &'static str>>()?;
        Ok(Box::new(Self {
            input: (0..shape.inputs)
                .map(|i| std::array::from_fn(|out| input.get(out).map_or(0.0, |row| row[i])))
                .collect(),
            layers,
            head: Conv::new(
                weights,
                (n, shape.head),
                shape.head_kernel,
                1,
                shape.head_bias,
            )?,
            x: [[0.0; C]; CHUNK],
            z: [[0.0; C]; CHUNK],
            skip: [[0.0; C]; CHUNK],
            out: [[0.0; C]; CHUNK],
        }))
    }
}

impl<const C: usize> Array for Layers<C> {
    fn process(&mut self, guitar: &[f32], before: Option<&dyn Array>) {
        let n = guitar.len();
        let (x, z) = (&mut self.x[..n], &mut self.z[..n]);
        let skip = &mut self.skip[..n];
        for (t, (x, skip)) in x.iter_mut().zip(skip.iter_mut()).enumerate() {
            let (from, head) = before.map_or((&guitar[t..=t], &[][..]), |b| b.output(t));
            *x = [0.0; C];
            for (column, v) in self.input.iter().zip(from) {
                for (x, w) in x.iter_mut().zip(column) {
                    *x += w * v;
                }
            }
            *skip = [0.0; C];
            for (s, v) in skip.iter_mut().zip(head) {
                *s = *v;
            }
        }
        for layer in &mut self.layers {
            layer.conv.process(x, z);
            for (z, g) in z.iter_mut().zip(guitar) {
                for (z, w) in z.iter_mut().zip(&layer.mixin) {
                    *z += w * g;
                }
            }
            layer.activation.apply(z);
            for ((x, z), skip) in x.iter_mut().zip(z.iter()).zip(skip.iter_mut()) {
                for ((x, s), (z, b)) in x
                    .iter_mut()
                    .zip(skip.iter_mut())
                    .zip(z.iter().zip(&layer.bias))
                {
                    *s += z;
                    *x += b;
                }
                add_product(x, &layer.mix, z);
            }
        }
        self.head.process(skip, &mut self.out[..n]);
    }

    fn output(&self, t: usize) -> (&[f32], &[f32]) {
        (&self.x[t], &self.out[t])
    }

    fn reset(&mut self) {
        self.head.reset();
        for layer in &mut self.layers {
            layer.conv.reset();
        }
    }

    fn settle(&mut self) {
        let convs = self.layers.iter_mut().map(|l| &mut l.conv);
        for conv in convs.chain([&mut self.head]) {
            conv.rest = conv.past[conv.at - 1];
        }
    }
}

/// The network, at the sample rate it was trained at.
pub struct WaveNet {
    arrays: Vec<Box<dyn Array>>,
    scale: f32,
}

impl WaveNet {
    /// Allocates and runs the network until it is at rest: not for the audio thread. The error
    /// is for the musician.
    pub fn new(shapes: &[ArrayShape], weights: &[f32]) -> Result<Self, &'static str> {
        let mut inputs = 1;
        for (i, s) in shapes.iter().enumerate() {
            let next_head = shapes.get(i + 1).map_or(1, |next| next.channels);
            let fits = s.inputs == inputs
                && s.head == next_head
                && s.head <= s.channels
                && (1..=MAX_LAYERS).contains(&s.layers.len());
            if !fits {
                return Err(BAD_SHAPE);
            }
            inputs = s.channels;
        }
        let mut weights = Weights(weights.iter());
        let arrays = shapes
            .iter()
            .map(|s| match s.channels {
                1..=4 => Layers::<4>::boxed(s, &mut weights),
                5..=8 => Layers::<8>::boxed(s, &mut weights),
                9..=16 => Layers::<16>::boxed(s, &mut weights),
                17..=32 => Layers::<32>::boxed(s, &mut weights),
                _ => Err(BAD_SHAPE),
            })
            .collect::<Result<Vec<_>, _>>()?;
        if arrays.is_empty() {
            return Err(BAD_SHAPE);
        }
        let scale = weights.next()?;
        if weights.0.next().is_some() {
            return Err(BAD_WEIGHTS);
        }
        let mut net = Self { arrays, scale };
        let reach: usize = shapes
            .iter()
            .flat_map(|s| s.layers.iter().map(|l| (l.kernel - 1) * l.dilation))
            .chain(shapes.iter().map(|s| s.head_kernel))
            .sum();
        for _ in 0..=reach / CHUNK {
            net.process(&mut [0.0; CHUNK]);
        }
        for array in &mut net.arrays {
            array.settle();
        }
        net.reset();
        Ok(net)
    }

    /// As after a long silence. Real-time safe.
    pub fn reset(&mut self) {
        for array in &mut self.arrays {
            array.reset();
        }
    }

    /// Real-time safe.
    pub fn process(&mut self, block: &mut [f32]) {
        for chunk in block.chunks_mut(CHUNK) {
            let mut before: Option<&dyn Array> = None;
            for array in &mut self.arrays {
                array.process(chunk, before);
                before = Some(&**array);
            }
            if let Some(last) = before {
                for (t, v) in chunk.iter_mut().enumerate() {
                    *v = self.scale * last.output(t).1[0];
                }
            }
        }
    }
}

/// Host samples given to the resamplers at a time.
const RESAMPLED: usize = 32;

/// The way to the network's sample rate and back.
struct Rates {
    to_net: Resampler,
    from_net: Resampler,
    net: Vec<f32>,
    out: std::collections::VecDeque<f32>,
    /// Zeros ahead of the output, so that a block never finds it empty.
    ahead: usize,
}

/// A capture ready to play: the network at the stream's sample rate, between two gains.
pub struct Nam {
    net: WaveNet,
    /// `None` when the stream already runs at the network's rate.
    rates: Option<Rates>,
    gains: [Smoothed; 2],
    /// No gains given yet: the first ones apply at once.
    fresh: bool,
}

impl Nam {
    /// For a stream at `sample_rate`, with a network trained at `net_rate`. Allocates.
    pub fn new(net: WaveNet, net_rate: f32, sample_rate: f32) -> Self {
        let ratio = (net_rate / sample_rate) as f64;
        let rates = (net_rate != sample_rate).then(|| {
            let ahead = (1.0 / ratio).ceil() as usize + 1;
            let mut r = Rates {
                to_net: Resampler::new(1.0 / ratio),
                from_net: Resampler::new(ratio),
                net: Vec::with_capacity((RESAMPLED as f64 * ratio) as usize + 2),
                out: std::collections::VecDeque::with_capacity(RESAMPLED + 4 * ahead),
                ahead,
            };
            r.reset();
            r
        });
        Self {
            net,
            rates,
            gains: [0, 1].map(|_| Smoothed::new(1.0, 10.0, sample_rate)),
            fresh: true,
        }
    }

    /// Linear gains before and after the network. Real-time safe.
    pub fn set_gains(&mut self, input: f32, output: f32) {
        for (gain, target) in self.gains.iter_mut().zip([input, output]) {
            gain.set_target(target);
            if self.fresh {
                gain.snap();
            }
        }
        self.fresh = false;
    }

    /// Real-time safe.
    pub fn reset(&mut self) {
        self.net.reset();
        if let Some(r) = &mut self.rates {
            r.reset();
        }
    }

    /// Real-time safe.
    pub fn process(&mut self, block: &mut [f32]) {
        let [input, output] = &mut self.gains;
        for v in block.iter_mut() {
            *v *= input.next_value();
        }
        match &mut self.rates {
            None => self.net.process(block),
            Some(r) => {
                for chunk in block.chunks_mut(RESAMPLED) {
                    r.process(&mut self.net, chunk);
                }
            }
        }
        for v in block.iter_mut() {
            *v *= output.next_value();
        }
    }
}

impl Rates {
    fn reset(&mut self) {
        self.to_net.reset();
        self.from_net.reset();
        self.out.clear();
        self.out.extend(std::iter::repeat_n(0.0, self.ahead));
    }

    fn process(&mut self, net: &mut WaveNet, chunk: &mut [f32]) {
        self.net.clear();
        for &v in chunk.iter() {
            self.to_net.push(v, |y| {
                if self.net.len() < self.net.capacity() {
                    self.net.push(y);
                }
            });
        }
        net.process(&mut self.net);
        for &v in &self.net {
            self.from_net.push(v, |y| {
                if self.out.len() < self.out.capacity() {
                    self.out.push_back(y);
                }
            });
        }
        for v in chunk {
            *v = self.out.pop_front().unwrap_or(0.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two arrays of 3 and 2 channels, as in A1 but small, with weights from a fixed sequence.
    fn small() -> (Vec<ArrayShape>, Vec<f32>) {
        let array = |inputs, channels, head, dilations: &[usize]| ArrayShape {
            inputs,
            channels,
            layers: dilations
                .iter()
                .map(|&dilation| LayerShape {
                    kernel: 3,
                    dilation,
                    activation: Activation::Tanh,
                })
                .collect(),
            head,
            head_kernel: 1,
            head_bias: head == 1,
        };
        let shapes = vec![array(1, 3, 2, &[1, 2]), array(3, 2, 1, &[8])];
        let mut seed = 1u32;
        let weights = (0..3 + 2 * (30 + 3 + 12) + 6 + 6 + (14 + 2 + 6) + 3 + 1)
            .map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (seed >> 16) as f32 / 65_536.0 - 0.5
            })
            .collect();
        (shapes, weights)
    }

    /// The same network written the slow, obvious way, straight from its definition.
    fn plain(shapes: &[ArrayShape], weights: &[f32], guitar: &[f32]) -> Vec<f32> {
        let mut w = weights.iter().copied();
        let mut w = move || w.next().unwrap();
        let n = guitar.len();
        let mut x = vec![guitar.to_vec()];
        let mut skip: Vec<Vec<f32>> = Vec::new();
        let mut conv = |x: &[Vec<f32>], outs: usize, kernel: usize, dilation: usize, bias: bool| {
            let mut out = vec![vec![0.0f32; n]; outs];
            for y in out.iter_mut() {
                for x in x {
                    for k in 0..kernel {
                        let (w, back) = (w(), (kernel - 1 - k) * dilation);
                        for t in back..n {
                            y[t] += w * x[t - back];
                        }
                    }
                }
            }
            for y in out.iter_mut().filter(|_| bias) {
                let b = w();
                y.iter_mut().for_each(|v| *v += b);
            }
            out
        };
        for s in shapes {
            x = conv(&x, s.channels, 1, 1, false);
            skip.resize(s.channels, vec![0.0; n]);
            for l in &s.layers {
                let mut z = conv(&x, s.channels, l.kernel, l.dilation, true);
                let mixin = conv(&[guitar.to_vec()], s.channels, 1, 1, false);
                for (z, m) in z.iter_mut().zip(&mixin) {
                    z.iter_mut().zip(m).for_each(|(z, m)| *z = (*z + m).tanh());
                }
                let mixed = conv(&z, s.channels, 1, 1, true);
                for c in 0..s.channels {
                    for t in 0..n {
                        skip[c][t] += z[c][t];
                        x[c][t] += mixed[c][t];
                    }
                }
            }
            skip = conv(&skip, s.head, s.head_kernel, 1, s.head_bias);
        }
        let scale = w_last(weights);
        skip[0].iter().map(|v| v * scale).collect()
    }

    fn w_last(weights: &[f32]) -> f32 {
        weights[weights.len() - 1]
    }

    fn guitar(n: usize) -> Vec<f32> {
        (0..n).map(|i| 0.8 * (i as f32 * 0.07).sin()).collect()
    }

    #[test]
    fn plays_the_network_as_it_is_defined() {
        let (shapes, weights) = small();
        let mut net = WaveNet::new(&shapes, &weights).unwrap();
        // The plain one starts from zeros instead of silence: let it settle first.
        let mut x = vec![0.0; 100];
        x.extend(guitar(3_000));
        let want = plain(&shapes, &weights, &x);
        let mut got = x[100..].to_vec();
        let (mut rest, mut n) = (&mut got[..], 1);
        while !rest.is_empty() {
            let (block, later) = rest.split_at_mut(n.min(rest.len()));
            net.process(block);
            rest = later;
            n = n % 150 + 13;
        }
        for (got, want) in got.iter().zip(&want[100..]) {
            assert!((got - want).abs() < 2e-3, "{got} {want}");
        }
        // A reset goes back to silence, and silence stays still.
        net.reset();
        let mut quiet = [0.0; 200];
        net.process(&mut quiet);
        assert!(quiet.iter().all(|v| (v - quiet[0]).abs() < 1e-5));
    }

    #[test]
    fn refuses_what_does_not_fit() {
        let (shapes, weights) = small();
        let fails = |s: &[ArrayShape], w: &[f32]| WaveNet::new(s, w).is_err();
        assert!(!fails(&shapes, &weights));
        assert!(fails(&shapes, &weights[1..]));
        assert!(fails(&shapes, &[&weights[..], &[0.0]].concat()));
        assert!(fails(&[], &weights));
        let mut nan = weights.clone();
        nan[5] = f32::NAN;
        assert!(fails(&shapes, &nan));
        for change in [
            |s: &mut ArrayShape| s.channels = 0,
            |s: &mut ArrayShape| s.channels = 1_000_000,
            |s: &mut ArrayShape| s.head = 9,
            |s: &mut ArrayShape| s.inputs = 2,
            |s: &mut ArrayShape| s.layers[0].kernel = 0,
            |s: &mut ArrayShape| s.layers[0].dilation = usize::MAX,
            |s: &mut ArrayShape| s.layers.clear(),
        ] {
            let mut bad = shapes.clone();
            change(&mut bad[0]);
            assert!(fails(&bad, &weights));
        }
    }

    /// At another sample rate the capture sounds the same, a millisecond later.
    #[test]
    fn follows_the_stream_sample_rate() {
        let (shapes, weights) = small();
        let render = |rate: f32| {
            let net = WaveNet::new(&shapes, &weights).unwrap();
            let mut nam = Nam::new(net, 48_000.0, rate);
            nam.set_gains(0.5, 2.0);
            let step = std::f32::consts::TAU * 440.0 / rate;
            let mut y: Vec<f32> = (0..(rate * 0.2) as usize)
                .map(|i| (i as f32 * step).sin())
                .collect();
            for block in y.chunks_mut(100) {
                nam.process(block);
            }
            // The size of the fundamental and of the second and third harmonics.
            let tail = &y[y.len() / 2..];
            [1.0, 2.0, 3.0].map(|h| {
                let (s, c) = tail
                    .iter()
                    .enumerate()
                    .map(|(i, v)| {
                        let (s, c) = (h * step * i as f32).sin_cos();
                        (v * s, v * c)
                    })
                    .fold((0.0, 0.0), |a, b| (a.0 + b.0, a.1 + b.1));
                2.0 * f32::hypot(s, c) / tail.len() as f32
            })
        };
        let want = render(48_000.0);
        for rate in [44_100.0, 88_200.0, 96_000.0, 192_000.0] {
            for (got, want) in render(rate).iter().zip(want) {
                assert!((got - want).abs() < 0.01, "{rate}: {got} {want}");
            }
        }
    }
}
