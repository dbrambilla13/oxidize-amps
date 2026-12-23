//! The simulated cabinet against measured IRs: `amp-cli score-cab`, the cabinet's version of the
//! amps' `score`.
//!
//! A manifest is a set of IRs, one per line, each with what is known about it as the controls of
//! [`SimCab`] (a menu's choices count from 0). `free=` lists what is not written down, usually
//! where the microphone was; `--fit` looks for it once and prints the line to keep:
//!
//! ```text
//! capture v30-57 lead.wav box=6 back=0 speaker=1 mic=0 free=distance,position,angle
//! ```
//!
//! The distance is the RMS difference in dB over third-octave bands from [`BANDS`], with the
//! overall level taken out. Phase and room are not in it.

use std::path::Path;

use amp_core::{SimCab, SimControl};
use anyhow::{Context, Result, bail};
use realfft::RealFftPlanner;

use crate::probe::RATE;

/// Third-octave centres, Hz.
pub const BANDS: [f64; 23] = [
    63.0, 80.0, 100.0, 125.0, 160.0, 200.0, 250.0, 315.0, 400.0, 500.0, 630.0, 800.0, 1000.0,
    1250.0, 1600.0, 2000.0, 2500.0, 3150.0, 4000.0, 5000.0, 6300.0, 8000.0, 10_000.0,
];
pub type Bands = [f64; BANDS.len()];

pub struct Capture {
    pub name: String,
    pub cab: SimCab,
    free: Vec<SimControl>,
    /// The manifest's line up to the controls, to print it again with fitted values.
    head: String,
    measured: Bands,
}

/// `mic=2` as a control and its value.
pub fn setting(text: &str) -> Result<(SimControl, f32)> {
    text.split_once('=')
        .and_then(|(name, value)| Some((control(name)?, value.parse().ok()?)))
        .with_context(|| format!("{text}: not a control and a number, such as mic=2"))
}

fn control(name: &str) -> Option<SimControl> {
    SimControl::ALL
        .into_iter()
        .find(|c| format!("{c:?}").eq_ignore_ascii_case(name))
}

/// Level per band in dB, with a mean of 0.
pub fn bands(ir: &[f32], rate: u32) -> Bands {
    // A second: the lowest band is then over 14 bins wide.
    let n = (rate as usize).max(ir.len()).next_power_of_two();
    let fft = RealFftPlanner::<f64>::new().plan_fft_forward(n);
    let mut time = fft.make_input_vec();
    for (t, &x) in time.iter_mut().zip(ir) {
        *t = f64::from(x);
    }
    let mut spectrum = fft.make_output_vec();
    fft.process(&mut time, &mut spectrum)
        .expect("FFT sizes match");
    let bin = f64::from(rate) / n as f64;
    let half = 2f64.powf(1.0 / 6.0);
    let mut out = BANDS.map(|hz| {
        let lo = (hz / half / bin).ceil() as usize;
        let hi = ((hz * half / bin) as usize).min(spectrum.len() - 1);
        let power: f64 = spectrum[lo..=hi].iter().map(|c| c.norm_sqr()).sum();
        10.0 * (power / (hi + 1 - lo) as f64 + 1e-30).log10()
    });
    let mean = out.iter().sum::<f64>() / out.len() as f64;
    out.iter_mut().for_each(|v| *v -= mean);
    out
}

fn rms(x: &Bands) -> f64 {
    (x.iter().map(|v| v * v).sum::<f64>() / x.len() as f64).sqrt()
}

/// Parse a manifest; `read` loads a WAV (path relative to `dir`).
pub fn parse(
    text: &str,
    dir: &Path,
    read: impl Fn(&Path) -> Result<(Vec<f32>, u32)>,
) -> Result<Vec<Capture>> {
    let mut captures = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut words = line.split_whitespace();
        let (Some("capture"), Some(name), Some(file)) = (words.next(), words.next(), words.next())
        else {
            bail!("{line}: expected capture <name> <ir.wav> <control>=<value>…");
        };
        let mut cab = SimCab::default();
        let mut free = Vec::new();
        for word in words {
            if let Some(list) = word.strip_prefix("free=") {
                for name in list.split(',') {
                    free.push(control(name).with_context(|| format!("{name}: not a control"))?);
                }
            } else {
                let (control, value) = setting(word)?;
                cab.set(control, value);
            }
        }
        let (ir, rate) = read(&dir.join(file))?;
        captures.push(Capture {
            name: name.into(),
            cab,
            free,
            head: format!("capture {name} {file}"),
            measured: bands(&ir, rate),
        });
    }
    if captures.is_empty() {
        bail!("no capture in the manifest");
    }
    Ok(captures)
}

impl Capture {
    /// The simulated cabinet minus the measured one, per band.
    pub fn error(&self) -> Bands {
        self.error_of(&self.cab)
    }

    fn error_of(&self, cab: &SimCab) -> Bands {
        let ours = bands(&cab.ir(RATE), RATE);
        std::array::from_fn(|i| ours[i] - self.measured[i])
    }

    pub fn distance(&self) -> f64 {
        rms(&self.error())
    }

    /// Look for the free controls: each in turn over its whole range, then finer around the best.
    pub fn fit(&mut self) {
        let mut best = self.distance();
        for round in 0..6 {
            // Knobs: the whole range twice, then a third of it, a ninth…
            let width = 3f32.powi(-(round - 1).max(0));
            let before = best;
            for &c in &self.free {
                let (min, max) = c.range();
                let now = self.cab.get(c);
                let candidates: Vec<f32> = match c.names() {
                    Some(names) => (0..names.len()).map(|i| i as f32).collect(),
                    None => (0..=12)
                        .map(|i| now + (i as f32 / 6.0 - 1.0) * width * (max - min))
                        .map(|v| v.clamp(min, max))
                        .collect(),
                };
                for v in candidates {
                    let mut trial = self.cab;
                    trial.set(c, v);
                    let d = rms(&self.error_of(&trial));
                    if d < best {
                        (best, self.cab) = (d, trial);
                    }
                }
            }
            if round > 3 && before - best < 1e-3 {
                break;
            }
        }
    }

    /// The manifest's line with the values as they are now, nothing free.
    pub fn line(&self) -> String {
        let mut s = self.head.clone();
        for c in SimControl::ALL {
            let value = (self.cab.get(c) * 10.0).round() / 10.0;
            s += &format!(" {}={value}", format!("{c:?}").to_lowercase());
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An IR the model itself made: the fit finds its way back, whatever its level.
    #[test]
    fn the_fit_finds_the_microphone() {
        let mut truth = SimCab::default();
        truth.set(SimControl::Mic, 2.0);
        truth.set(SimControl::Position, 70.0);
        let ir: Vec<f32> = truth.ir(RATE).iter().map(|v| v * 0.3).collect();
        let text = "# one\ncapture a a.wav box=6 position=20 free=position,mic\n";
        let mut set = parse(text, Path::new("."), |_| Ok((ir.clone(), RATE))).unwrap();
        assert!(set[0].distance() > 1.0);
        set[0].fit();
        assert!(set[0].distance() < 0.2, "{}", set[0].distance());
        assert!(set[0].line().contains("mic=2 "), "{}", set[0].line());
        assert!(
            parse("capture a a.wav mik=2", Path::new("."), |_| Ok((
                ir.clone(),
                RATE
            )))
            .is_err()
        );
    }
}
