//! What a loudspeaker does when it is pushed, in front of the linear cabinet ([`crate::SimCab`]):
//!
//! - the cone's excursion takes the coil out of the magnet's gap, so force falls as it moves. The
//!   lows, which move it, flatten out, and whatever plays on top of them is squeezed along;
//! - the paper gives way in breakup, which rounds the loudest upper mids;
//! - the coil heats up and its resistance with it, so sustained playing sinks by a dB or two.
//!
//! Harmonics are strong at the resonance and fall fast above it, as measured on a Vintage 30
//! (Yeh, Bank and Karjalainen, DAFx-08). The amounts are estimates: `docs/DESIGN.md`, "Simulated
//! cabinet". Nothing here needs oversampling: excursion is low-passed twice over and only a band
//! up to 5 kHz is rounded.

use std::f32::consts::{FRAC_1_SQRT_2, PI};

/// The level a guitar amp comes in at, RMS: the automatic levels' target.
const PLAYING: f32 = 0.063;
/// Rated power is a peak of 1 inside; what the playing level is against it at drive 5, for
/// [`REFERENCE_WATTS`] of speakers.
const PUSH: f32 = 9.0;
const REFERENCE_WATTS: f32 = 100.0;
/// The gap is not symmetric: some second harmonic.
const OFFSET: f32 = 0.15;
/// How much of the band in breakup is rounded.
const PAPER: f32 = 0.8;
/// The hot coil's loss: 1.3 dB at rated power, never more than 3.5 (a tube amp, no voltage source,
/// gives some back).
const HEAT: f32 = 0.5;
const HEAT_SECONDS: f32 = 0.7;

/// The driven speaker. Built off the audio thread; `process` and `reset` are real-time safe.
#[derive(Clone)]
pub struct Cone {
    push: f32,
    makeup: f32,
    /// Excursion: a second-order low-pass at the resonance (coefficients, then its state).
    low: [f32; 3],
    low_state: [f32; 2],
    /// The band in breakup: one-pole coefficients and states at 1 and 5 kHz.
    band: [f32; 2],
    band_state: [f32; 2],
    /// The force left by the last sample's excursion, 1 at rest: it is what moves the cone next.
    force: f32,
    heat: f32,
    heat_step: f32,
}

impl Cone {
    /// `drive` from 0 to 10, 24 dB apart; `watts` is what all the speakers take together.
    pub fn new(drive: f32, watts: f32, resonance_hz: f32, sample_rate: f32) -> Self {
        // Half of the difference in dB: a small speaker usually meets a small amp.
        let share = (REFERENCE_WATTS / watts).powf(0.25);
        // A state-variable low-pass, Q 0.7.
        let g = (PI * resonance_hz / sample_rate).tan();
        let k = 2.0 * FRAC_1_SQRT_2;
        let a = 1.0 / (1.0 + g * (g + k));
        let one_pole = |hz: f32| 1.0 - (-2.0 * PI * hz / sample_rate).exp();
        let mut cone = Self {
            push: PUSH * share * 10f32.powf((drive - 5.0) * 2.4 / 20.0),
            makeup: 1.0,
            low: [a, g * a, g * g * a],
            low_state: [0.0; 2],
            band: [one_pole(1000.0), one_pole(5000.0)],
            band_state: [0.0; 2],
            force: 1.0,
            heat: 0.0,
            heat_step: 1.0 / (HEAT_SECONDS * sample_rate),
        };
        // As loud as without it at the playing level, whatever the drive.
        let rate = sample_rate as usize;
        let mut test: Vec<f32> = (0..rate / 5)
            .map(|i| {
                let t = 2.0 * PI * i as f32 / sample_rate;
                [110.0, 330.0, 880.0, 2200.0]
                    .map(|hz| (hz * t).sin())
                    .iter()
                    .sum::<f32>()
                    * PLAYING
                    * FRAC_1_SQRT_2
            })
            .collect();
        cone.reset();
        let power = |x: &[f32]| x.iter().map(|v| v * v).sum::<f32>();
        let before = power(&test);
        cone.process(&mut test);
        cone.makeup = (before / power(&test)).sqrt();
        cone.reset();
        cone
    }

    /// Still, and as warm as playing keeps it: a cold start would jump at every change.
    pub fn reset(&mut self) {
        self.low_state = [0.0; 2];
        self.band_state = [0.0; 2];
        self.force = 1.0;
        self.heat = (PLAYING * self.push).powi(2);
    }

    pub fn process(&mut self, block: &mut [f32]) {
        let [a1, a2, a3] = self.low;
        for sample in block.iter_mut() {
            let v = *sample * self.push;
            self.heat += (v * v - self.heat) * self.heat_step;
            let v = v / (1.0 + HEAT * self.heat / (1.0 + self.heat));

            let [s1, s2] = self.low_state;
            let v3 = v * self.force - s2;
            let v1 = a1 * s1 + a2 * v3;
            let excursion = s2 + a2 * s1 + a3 * v3;
            self.low_state = [2.0 * v1 - s1, 2.0 * excursion - s2];
            self.force = 1.0 / (1.0 + excursion * excursion + OFFSET * excursion).sqrt();

            for (state, step) in self.band_state.iter_mut().zip(self.band) {
                *state += (v - *state) * step;
            }
            let band = self.band_state[1] - self.band_state[0];
            let rounded = band / (1.0 + band * band).sqrt();
            *sample = (v * self.force - PAPER * (band - rounded)) * self.makeup / self.push;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f32 = 48_000.0;

    /// Level out over level in, dB, and the third harmonic against the first, of a sine at `rms`.
    fn sine(cone: &mut Cone, hz: f32, rms: f32) -> (f32, f32) {
        let mut x: Vec<f32> = (0..96_000)
            .map(|i| rms * 2f32.sqrt() * (2.0 * PI * hz * i as f32 / RATE).sin())
            .collect();
        cone.reset();
        cone.process(&mut x);
        let x = &x[48_000..];
        let part = |hz: f32| {
            let (s, c) = x.iter().enumerate().fold((0.0, 0.0), |(s, c), (i, v)| {
                let (a, b) =
                    (2.0 * std::f64::consts::PI * f64::from(hz) * i as f64 / 48e3).sin_cos();
                (s + a * f64::from(*v), c + b * f64::from(*v))
            });
            (s.hypot(c) / 24_000.0) as f32
        };
        let first = part(hz);
        let db = |x: f32| 20.0 * x.log10();
        (db(first / (rms * 2f32.sqrt())), db(part(3.0 * hz) / first))
    }

    #[test]
    fn it_compresses_and_distorts_most_at_the_resonance_and_when_pushed() {
        let mut cone = Cone::new(5.0, 100.0, 100.0, RATE);
        let (soft, clean) = sine(&mut cone, 80.0, PLAYING * 0.05);
        let (loud, dirty) = sine(&mut cone, 80.0, PLAYING);
        assert!(loud < soft - 1.0 && loud > soft - 6.0, "{soft} {loud}");
        assert!(clean < -50.0 && dirty > -40.0, "{clean} {dirty}");
        let (_, higher) = sine(&mut cone, 400.0, PLAYING);
        assert!(higher < dirty - 15.0, "{higher} {dirty}");
        let (_, pushed) = sine(&mut Cone::new(10.0, 100.0, 100.0, RATE), 80.0, PLAYING);
        assert!(pushed > dirty + 3.0, "{pushed} {dirty}");
    }

    #[test]
    fn it_stays_bounded_whatever_comes_in() {
        for (drive, watts) in [(0.0, 300.0), (10.0, 15.0)] {
            let mut cone = Cone::new(drive, watts, 200.0, 44_100.0);
            let mut last = 1.0;
            for level in [0.0, 1.0, 1000.0, 0.0] {
                let mut x: Vec<f32> = (0..20_000)
                    .map(|i| if i / 37 % 2 == 0 { level } else { -level })
                    .collect();
                cone.process(&mut x);
                assert!(x.iter().all(|v| v.abs() < 5000.0), "{drive} {level}");
                last = x[x.len() - 1];
            }
            assert!(last.abs() < 1e-3, "{last}");
        }
    }
}
