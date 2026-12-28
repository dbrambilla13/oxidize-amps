//! Automatic levels from a few seconds of playing: the Input gain from the guitar's peaks, the
//! Output gain from the loudness of what comes out. Works on blocks and allocates nothing, so
//! it runs on the audio thread.

use crate::amp::FULL_SCALE_VOLTS;

/// How long the calibration listens.
pub const CALIBRATION_SECONDS: f32 = 6.0;
/// The strongest peak of the calibration lands here at the amp's input, in volts: a hard strum
/// on humbuckers.
pub const CALIBRATION_TARGET_VOLTS: f64 = 1.0;
/// Range of the Input gain the calibration may choose, in dB (the plugin's parameter range).
pub const INPUT_DB_RANGE: (f32, f32) = (-12.0, 30.0);
/// The Input gain, in dB, for an interface that reaches full scale with a sine of 0 dBu (0.775 V
/// RMS, 1.095 V peak): 10·log10(1.2). Input = this + the interface's level in dBu, which puts the
/// guitar's own volts into the amp.
pub const INPUT_DB_AT_0_DBU: f64 = 0.791_812_460_476_248_3;
/// Below this peak (about −60 dBFS) the calibration heard nothing.
const SILENT_PEAK: f32 = 1e-3;

/// Loudness the Output calibration aims for, in LUFS. Low enough that a hard strum on the clean
/// archetype peaks below full scale. With the knobs at noon and Output at 0 dB an archetype comes
/// out about 9 dB below it, with or without a cabinet.
pub const OUTPUT_TARGET_LUFS: f64 = -18.0;
/// Range of the Output gain, in dB (the plugin's parameter range).
pub const OUTPUT_DB_RANGE: (f32, f32) = (-24.0, 12.0);
/// Below this loudness the Output calibration heard nothing.
const SILENT_LUFS: f64 = -60.0;

/// What a finished calibration found.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Calibration {
    /// The Input gain, in dB, that brings the strongest peak to [`CALIBRATION_TARGET_VOLTS`].
    InputDb(f32),
    /// How much to add to the Output gain, in dB, to bring the loudness to
    /// [`OUTPUT_TARGET_LUFS`].
    OutputChangeDb(f32),
    /// Nothing came in.
    Silent,
}

/// Listens to the raw input (before the Input gain) for [`CALIBRATION_SECONDS`] and proposes
/// the Input gain.
#[derive(Debug, Default)]
pub struct InputCalibrator {
    left: usize,
    total: usize,
    peak: f32,
}

impl InputCalibrator {
    pub fn start(&mut self, sample_rate: f32) {
        self.total = (CALIBRATION_SECONDS * sample_rate) as usize;
        self.left = self.total;
        self.peak = 0.0;
    }

    pub fn cancel(&mut self) {
        self.left = 0;
    }

    pub fn is_running(&self) -> bool {
        self.left > 0
    }

    /// Fraction of the listening time gone, `0..=1`.
    pub fn progress(&self) -> f32 {
        if self.total == 0 {
            return 1.0;
        }
        1.0 - self.left as f32 / self.total as f32
    }

    /// Feed raw input; returns the result on the block that completes the listening time.
    pub fn feed(&mut self, raw: &[f32]) -> Option<Calibration> {
        if self.left == 0 {
            return None;
        }
        let n = raw.len().min(self.left);
        self.peak = raw[..n].iter().fold(self.peak, |m, v| m.max(v.abs()));
        self.left -= n;
        if self.left > 0 {
            return None;
        }
        Some(calibration_for_peak(self.peak))
    }
}

/// The Input gain that brings `peak` (raw, in full scale) to the target, within the range.
pub fn calibration_for_peak(peak: f32) -> Calibration {
    if peak < SILENT_PEAK {
        return Calibration::Silent;
    }
    let target = (CALIBRATION_TARGET_VOLTS / FULL_SCALE_VOLTS) as f32;
    let db = 20.0 * (target / peak).log10();
    Calibration::InputDb(db.clamp(INPUT_DB_RANGE.0, INPUT_DB_RANGE.1))
}

/// Integrated loudness after ITU-R BS.1770: K-weighting, mean square over 400 ms blocks that
/// overlap by 75%, an absolute gate at −70 LUFS and a relative one 10 LU below. Keeps at most
/// [`Loudness::MAX_SECONDS`]; later audio is ignored.
#[derive(Debug, Clone)]
pub struct Loudness {
    shelf: Biquad,
    high_pass: Biquad,
    /// Samples in a 100 ms step.
    step: usize,
    in_step: usize,
    sum: f64,
    /// Mean squares of the 100 ms steps so far.
    steps: [f64; Self::MAX_STEPS],
    count: usize,
}

impl Loudness {
    const MAX_STEPS: usize = 200;
    pub const MAX_SECONDS: f32 = Self::MAX_STEPS as f32 / 10.0;

    pub fn new(sample_rate: f32) -> Self {
        let sr = sample_rate as f64;
        Self {
            shelf: Biquad::high_shelf(
                1_681.974_450_955_533,
                3.999_843_853_973_347,
                0.707_175_236_955_419_6,
                sr,
            ),
            high_pass: Biquad::high_pass(38.135_470_876_024_44, 0.500_327_037_323_877_3, sr),
            step: ((sr / 10.0).round() as usize).max(1),
            in_step: 0,
            sum: 0.0,
            steps: [0.0; Self::MAX_STEPS],
            count: 0,
        }
    }

    pub fn feed(&mut self, x: &[f32]) {
        for &v in x {
            if self.count == Self::MAX_STEPS {
                return;
            }
            let y = self.high_pass.next(self.shelf.next(v as f64));
            self.sum += y * y;
            self.in_step += 1;
            if self.in_step == self.step {
                self.steps[self.count] = self.sum / self.step as f64;
                self.count += 1;
                self.in_step = 0;
                self.sum = 0.0;
            }
        }
    }

    /// The loudness so far, in LUFS; `None` before the first 400 ms or when everything was
    /// below the absolute gate.
    pub fn lufs(&self) -> Option<f64> {
        let lufs = |ms: f64| -0.691 + 10.0 * ms.log10();
        let blocks = || {
            self.steps[..self.count]
                .windows(4)
                .map(|w| w.iter().sum::<f64>() / 4.0)
                .filter(|&ms| ms > 0.0 && lufs(ms) > -70.0)
        };
        let mean = |gate: f64| {
            let (sum, n) = blocks()
                .filter(|&ms| lufs(ms) > gate)
                .fold((0.0, 0usize), |(s, n), ms| (s + ms, n + 1));
            (n > 0).then_some(sum / n as f64)
        };
        let ungated = mean(f64::NEG_INFINITY)?;
        mean(lufs(ungated) - 10.0).map(lufs)
    }
}

/// A second-order section, direct form I.
#[derive(Debug, Clone, Copy)]
struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    x: [f64; 2],
    y: [f64; 2],
}

impl Biquad {
    fn new(b: [f64; 3], a: [f64; 3]) -> Self {
        Self {
            b: b.map(|v| v / a[0]),
            a: [a[1] / a[0], a[2] / a[0]],
            x: [0.0; 2],
            y: [0.0; 2],
        }
    }

    /// BS.1770's high shelf in Brecht De Man's form, which gives the standard's own
    /// coefficients at 48 kHz and the same curve at other rates.
    fn high_shelf(hz: f64, gain_db: f64, q: f64, sr: f64) -> Self {
        let k = (std::f64::consts::PI * hz / sr).tan();
        let vh = 10f64.powf(gain_db / 20.0);
        let vb = vh.powf(0.499_666_774_154_541_6);
        Self::new(
            [
                vh + vb * k / q + k * k,
                2.0 * (k * k - vh),
                vh - vb * k / q + k * k,
            ],
            [
                1.0 + k / q + k * k,
                2.0 * (k * k - 1.0),
                1.0 - k / q + k * k,
            ],
        )
    }

    fn high_pass(hz: f64, q: f64, sr: f64) -> Self {
        let k = (std::f64::consts::PI * hz / sr).tan();
        Self::new(
            [1.0, -2.0, 1.0],
            [
                1.0 + k / q + k * k,
                2.0 * (k * k - 1.0),
                1.0 - k / q + k * k,
            ],
        )
    }

    fn next(&mut self, x: f64) -> f64 {
        let y = self.b[0] * x + self.b[1] * self.x[0] + self.b[2] * self.x[1]
            - self.a[0] * self.y[0]
            - self.a[1] * self.y[1];
        self.x = [x, self.x[0]];
        self.y = [y, self.y[0]];
        y
    }
}

/// Listens to the output (after the Output gain and the cabinet) for [`CALIBRATION_SECONDS`]
/// and proposes how much to change the Output gain.
#[derive(Debug, Clone)]
pub struct OutputCalibrator {
    left: usize,
    total: usize,
    meter: Loudness,
}

impl Default for OutputCalibrator {
    fn default() -> Self {
        Self {
            left: 0,
            total: 0,
            meter: Loudness::new(48_000.0),
        }
    }
}

impl OutputCalibrator {
    pub fn start(&mut self, sample_rate: f32) {
        self.total = (CALIBRATION_SECONDS * sample_rate) as usize;
        self.left = self.total;
        self.meter = Loudness::new(sample_rate);
    }

    pub fn cancel(&mut self) {
        self.left = 0;
    }

    pub fn is_running(&self) -> bool {
        self.left > 0
    }

    /// Fraction of the listening time gone, `0..=1`.
    pub fn progress(&self) -> f32 {
        if self.total == 0 {
            return 1.0;
        }
        1.0 - self.left as f32 / self.total as f32
    }

    /// Feed the output; returns the result on the block that completes the listening time.
    pub fn feed(&mut self, out: &[f32]) -> Option<Calibration> {
        if self.left == 0 {
            return None;
        }
        let n = out.len().min(self.left);
        self.meter.feed(&out[..n]);
        self.left -= n;
        if self.left > 0 {
            return None;
        }
        Some(output_change_for(self.meter.lufs()))
    }
}

/// The change of Output gain that brings `lufs` to [`OUTPUT_TARGET_LUFS`]; no more than the
/// whole range of the Output gain.
pub fn output_change_for(lufs: Option<f64>) -> Calibration {
    match lufs {
        Some(l) if l > SILENT_LUFS => {
            let span = OUTPUT_DB_RANGE.1 - OUTPUT_DB_RANGE.0;
            Calibration::OutputChangeDb(((OUTPUT_TARGET_LUFS - l) as f32).clamp(-span, span))
        }
        _ => Calibration::Silent,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calibration_brings_the_peak_to_one_volt() {
        let sr = 48_000.0;
        let mut c = InputCalibrator::default();
        c.start(sr);
        let block: Vec<f32> = (0..480).map(|i| 0.25 * (i as f32 * 0.1).sin()).collect();
        let mut result = None;
        while result.is_none() {
            result = c.feed(&block);
        }
        let Some(Calibration::InputDb(db)) = result else {
            panic!("{result:?}");
        };
        assert!((db - 12.04).abs() < 0.1, "{db}");
        assert!(!c.is_running());
        assert_eq!(c.feed(&block), None);
    }

    #[test]
    fn calibration_reports_silence_and_clamps() {
        assert_eq!(calibration_for_peak(1e-5), Calibration::Silent);
        assert_eq!(calibration_for_peak(0.002), Calibration::InputDb(30.0));
        assert_eq!(calibration_for_peak(1.0), Calibration::InputDb(0.0));
    }

    /// A 1 kHz sine at full scale reads −3.01 LUFS (BS.1770's own check, where K-weighting
    /// is 0 dB at 1 kHz), at any sample rate.
    #[test]
    fn loudness_of_a_full_scale_sine() {
        for sr in [44_100.0f32, 48_000.0, 96_000.0] {
            let mut m = Loudness::new(sr);
            let x: Vec<f32> = (0..(sr * 3.0) as usize)
                .map(|i| (std::f32::consts::TAU * 1_000.0 * i as f32 / sr).sin())
                .collect();
            m.feed(&x);
            let l = m.lufs().unwrap();
            assert!((l + 3.01).abs() < 0.1, "{sr}: {l}");
        }
    }

    /// Pauses between notes do not pull the loudness down: the relative gate drops them.
    #[test]
    fn loudness_ignores_pauses() {
        let sr = 48_000.0f32;
        let tone = |i: usize| 0.1 * (std::f32::consts::TAU * 440.0 * i as f32 / sr).sin();
        let mut steady = Loudness::new(sr);
        steady.feed(&(0..96_000).map(tone).collect::<Vec<_>>());
        let mut gappy = Loudness::new(sr);
        // Two seconds of playing, one of silence.
        let x: Vec<f32> = (0..288_000)
            .map(|i| if (i / 48_000) % 3 < 2 { tone(i) } else { 0.0 })
            .collect();
        gappy.feed(&x);
        let (a, b) = (steady.lufs().unwrap(), gappy.lufs().unwrap());
        assert!((a - b).abs() < 0.5, "{a} {b}");
    }

    #[test]
    fn output_calibration_reaches_the_target() {
        let sr = 48_000.0;
        let mut c = OutputCalibrator::default();
        c.start(sr);
        let block: Vec<f32> = (0..480)
            .map(|i| (std::f32::consts::TAU * 1_000.0 * i as f32 / sr).sin())
            .collect();
        let mut result = None;
        while result.is_none() {
            result = c.feed(&block);
        }
        let Some(Calibration::OutputChangeDb(db)) = result else {
            panic!("{result:?}");
        };
        assert!(
            (db as f64 - (OUTPUT_TARGET_LUFS + 3.01)).abs() < 0.1,
            "{db}"
        );
        assert!(!c.is_running());
        assert_eq!(output_change_for(None), Calibration::Silent);
        assert_eq!(output_change_for(Some(-80.0)), Calibration::Silent);
    }
}
