//! Sample rate conversion of a stream, one sample at a time, for blocks that work at a rate of
//! their own.

/// Zero crossings of the filter, at the lower of the two rates.
const TAPS: usize = 48;
/// Places between two samples the filter is computed for; in between it is interpolated.
const PHASES: usize = 256;

/// A windowed-sinc converter. Its delay is about half its taps.
pub struct Resampler {
    /// `PHASES + 1` rows of taps, for an output that much before the newest input.
    rows: Vec<Vec<f32>>,
    /// The newest inputs, written twice so that a window over them is one slice.
    past: Vec<f32>,
    at: usize,
    /// Inputs per output, and inputs still to come before the next output.
    step: f64,
    wait: f64,
}

impl Resampler {
    /// `step`: the input rate over the output rate. Allocates.
    pub fn new(step: f64) -> Self {
        let taps = (TAPS as f64 * step.max(1.0)).ceil() as usize;
        let half = taps as f64 / 2.0;
        let cutoff = 0.46 / step.max(1.0);
        let rows = (0..=PHASES)
            .map(|p| {
                let row: Vec<f64> = (0..taps)
                    .rev()
                    .map(|back| {
                        let u = back as f64 - p as f64 / PHASES as f64 - (half - 1.0);
                        let angle = std::f64::consts::TAU * cutoff * u;
                        let sinc = if u == 0.0 { 1.0 } else { angle.sin() / angle };
                        let w = (std::f64::consts::PI * (u / half).clamp(-1.0, 1.0)).cos();
                        // Blackman, with cos 2x written from cos x.
                        sinc * (0.42 + 0.5 * w + 0.08 * (2.0 * w * w - 1.0))
                    })
                    .collect();
                let sum: f64 = row.iter().sum();
                row.iter().map(|v| (v / sum) as f32).collect()
            })
            .collect();
        Self {
            rows,
            past: vec![0.0; 2 * taps],
            at: 0,
            step,
            wait: 0.0,
        }
    }

    pub fn reset(&mut self) {
        self.past.fill(0.0);
        self.at = 0;
        self.wait = 0.0;
    }

    /// Take one input and give the outputs that are due. Real-time safe.
    pub fn push(&mut self, x: f32, mut give: impl FnMut(f32)) {
        let taps = self.past.len() / 2;
        self.past[self.at] = x;
        self.past[self.at + taps] = x;
        self.at = (self.at + 1) % taps;
        self.wait -= 1.0;
        while self.wait <= 0.0 {
            // How long before the newest input this output is, in inputs: 0 to 1.
            let place = -self.wait * PHASES as f64;
            let i = (place as usize).min(PHASES - 1);
            let f = (place - i as f64) as f32;
            let window = &self.past[self.at..self.at + taps];
            give(
                window
                    .iter()
                    .zip(self.rows[i].iter().zip(&self.rows[i + 1]))
                    .map(|(x, (a, b))| x * (a + f * (b - a)))
                    .sum(),
            );
            self.wait += self.step;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn convert(from: f64, to: f64, hz: f64) -> Vec<f32> {
        let mut r = Resampler::new(from / to);
        let mut out = Vec::new();
        for i in 0..from as usize / 5 {
            let x = (std::f64::consts::TAU * hz * i as f64 / from).sin() as f32;
            r.push(x, |y| out.push(y));
        }
        out
    }

    #[test]
    fn keeps_the_sound_and_its_length() {
        for (from, to) in [(44_100.0, 48_000.0), (48_000.0, 44_100.0), (96e3, 48e3)] {
            for hz in [100.0, 1_000.0, 10_000.0] {
                let y = convert(from, to, hz);
                assert!((y.len() as f64 - to / 5.0).abs() <= 2.0);
                // What is left once the best sine at `hz` is taken away.
                let y = &y[200..];
                let w = std::f64::consts::TAU * hz / to;
                let (mut s, mut c) = (0.0, 0.0);
                for (i, &v) in y.iter().enumerate() {
                    s += v as f64 * (w * i as f64).sin();
                    c += v as f64 * (w * i as f64).cos();
                }
                let k = 2.0 / y.len() as f64;
                let size = k * s.hypot(c);
                assert!((size - 1.0).abs() < 0.01, "{from} {to} {hz}: {size}");
            }
        }
    }

    #[test]
    fn removes_what_the_lower_rate_cannot_hold() {
        let y = convert(96_000.0, 48_000.0, 30_000.0);
        let loud = y[200..].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(loud < 1e-3, "{loud}");
    }
}
