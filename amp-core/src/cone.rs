//! What a loudspeaker does when it is pushed, in front of the linear cabinet ([`crate::SimCab`]).
//!
//! The speaker's circuit (voice coil, cone, box: the same values that load the power amp) runs on the
//! amp's real volts, and three of its parts change as the cone moves: the force on the coil falls as
//! it leaves the magnet's gap, the suspension stiffens, the coil's inductance is higher inside the
//! magnet than out. The coil also heats up, and its resistance with it, and the paper bends. What
//! comes out is the voltage that would move an ideal speaker the same way (Klippel's equivalent
//! input), so a quiet speaker leaves the signal as it is and the impulse response after it stays
//! the measured one.
//!
//! The curves are a measured guitar speaker's (Klippel): `docs/DESIGN.md`, "Simulated cabinet".
//! Nothing here needs oversampling: what bends is as slow as the cone, or a band up to 5 kHz.

use crate::Smoothed;
use crate::power::Speaker;

/// The level a guitar amp comes in at, RMS: the automatic levels' target.
const PLAYING: f32 = 0.063;
/// Volts across 8 Ω for an output of 1, when no amp says its own: 15 W at the playing level.
const USUAL_VOLTS: f32 = 174.0;
/// The curves of a measured guitar speaker, over millimetres, positive outwards (Klippel, figures 10
/// to 12): the magnet's force is halved at this many;
const GAP: f64 = 6.4;
/// the suspension stiffens by this much for each power of them, sooner on the way in;
const SUSPENSION: [f64; 4] = [-0.0645, 0.0807, -0.0095, 0.00076];
/// the coil's inductance is highest this far in, and halved this much further.
const COIL: f64 = 1.7;
const COIL_REACH: f64 = 7.2;
/// The cone goes no further, in millimetres, as far as the curves above are concerned.
const TRAVEL: f64 = 8.0;
/// The paper gives way too, from this many hertz up to the next: volts at which it does, and how
/// much more one way than the other.
const PAPER_HZ: [f64; 2] = [700.0, 5000.0];
const PAPER: f64 = 45.0;
const PAPER_LEAN: f64 = 0.15;
/// A coil at its rated power is this much hotter than the room, in kelvin, and copper's
/// resistance grows by this much for each.
const RATED_HEAT: f64 = 180.0;
const COPPER: f64 = 0.0039;
const HEAT_SECONDS: f64 = 2.5;
/// Beyond this a coil burns.
const HOTTEST: f64 = 250.0;
/// The makeup table: from 1 V at the playing level up, in dB.
const MAKEUP_STEP: f32 = 6.0;
const MAKEUPS: usize = 9;
const GLIDE_MS: f32 = 20.0;

/// The speaker to push.
pub struct Driver {
    /// One speaker in its box, for 8 Ω.
    pub load: Speaker,
    /// How much of the stiffness is the suspension's: the box's air stays linear.
    pub suspension: f64,
    /// The force factor at rest, tesla metres.
    pub force: f64,
    /// Rated power of one, and how many share the amp's.
    pub watts: f64,
    pub count: usize,
}

/// One section of the voice coil, an inductance and the resistor across it, trapezoidal.
#[derive(Clone, Copy, Default)]
struct Coil {
    g_l: f64,
    /// Ohms this sample: the inductance and its resistor in parallel.
    ohms: f64,
    i: f64,
    v: f64,
}

impl Coil {
    /// The voltage it adds of its own, from the last sample.
    #[inline]
    fn past(&self) -> f64 {
        -(self.i + self.g_l * self.v) * self.ohms
    }

    /// Its voltage with `i` through it.
    #[inline]
    fn advance(&mut self, i: f64) -> f64 {
        let past = self.i + self.g_l * self.v;
        self.v = (i - past) * self.ohms;
        self.i = self.g_l * self.v + past;
        self.v
    }
}

/// The driven speaker. Built off the audio thread; everything else is real-time safe.
#[derive(Clone)]
pub struct Cone {
    /// Drive, and one speaker's share of the volts.
    push: f32,
    volts: Smoothed,
    /// The amp's Output, a volume after its volts.
    output: Smoothed,
    makeup: Smoothed,
    makeups: [f32; MAKEUPS],
    /// The first volts it is told are where it starts.
    fresh: bool,
    half_dt: f64,
    re: f64,
    /// The cone's circuit: conductances of its friction, stiffness and mass.
    friction: f64,
    spring: f64,
    mass: f64,
    suspension: f64,
    /// Millimetres for each volt second.
    travel: f64,
    /// Kelvin for each watt, and how much of the way there it goes in a sample.
    warmth: f64,
    heat_step: f64,
    /// The coil as it is, and as an ideal speaker's would be.
    coil: [Coil; 2],
    ideal: [Coil; 2],
    /// The band the paper bends in: one-pole steps and states.
    band_step: [f64; 2],
    band: [f64; 2],
    /// The cone's velocity in volts, its place in volt seconds, the current that moves its mass.
    velocity: f64,
    place: f64,
    inertia: f64,
    heat: f64,
}

impl Cone {
    /// `drive` from 0 to 10, 24 dB apart: at 5 it takes what the amp gives.
    pub fn new(drive: f32, driver: &Driver, sample_rate: f32) -> Self {
        let dt = 1.0 / f64::from(sample_rate);
        let load = &driver.load;
        let coil = load.coil.map(|(henries, ohms)| {
            let g_l = dt / (2.0 * henries);
            Coil {
                g_l,
                ohms: 1.0 / (g_l + 1.0 / ohms),
                ..Coil::default()
            }
        });
        let mut cone = Self {
            push: 10f32.powf((drive - 5.0) * 2.4 / 20.0) / (driver.count as f32).sqrt(),
            volts: Smoothed::new(USUAL_VOLTS, GLIDE_MS, sample_rate),
            output: Smoothed::new(1.0, GLIDE_MS, sample_rate),
            makeup: Smoothed::new(1.0, GLIDE_MS, sample_rate),
            makeups: [1.0; MAKEUPS],
            fresh: true,
            half_dt: 0.5 * dt,
            re: load.re,
            friction: 1.0 / load.rm,
            spring: 1.0 / load.lm,
            mass: 2.0 * load.cm / dt,
            suspension: driver.suspension,
            travel: 1000.0 / driver.force,
            warmth: RATED_HEAT / driver.watts,
            heat_step: dt / HEAT_SECONDS,
            coil,
            ideal: coil,
            band_step: PAPER_HZ.map(|hz| 1.0 - (-std::f64::consts::TAU * hz * dt).exp()),
            band: [0.0; 2],
            velocity: 0.0,
            place: 0.0,
            inertia: 0.0,
            heat: 0.0,
        };
        cone.fill_makeups(sample_rate);
        cone.set_amp(None);
        cone.fresh = true;
        cone
    }

    /// As loud as without it at the playing level, whatever the drive and the amp.
    fn fill_makeups(&mut self, sample_rate: f32) {
        let test: Vec<f32> = (0..sample_rate as usize / 5)
            .map(|i| {
                let t = std::f32::consts::TAU * i as f32 / sample_rate;
                [110.0, 330.0, 880.0, 2200.0]
                    .iter()
                    .map(|hz| (hz * t).sin())
                    .sum::<f32>()
                    * PLAYING
                    * std::f32::consts::FRAC_1_SQRT_2
            })
            .collect();
        let power = |x: &[f32]| x.iter().map(|v| v * v).sum::<f32>();
        for i in 0..MAKEUPS {
            let volts = 10f32.powf(i as f32 * MAKEUP_STEP / 20.0);
            self.volts.set_target(volts / (PLAYING * self.push));
            self.reset();
            let mut out = test.clone();
            self.process(&mut out);
            self.makeups[i] = (power(&test) / power(&out)).sqrt();
        }
    }

    /// The amp that pushes it: [`crate::Amp::speaker_volts`] and [`crate::Amp::output_gain`], or
    /// `None` when there is none to say. Real-time safe.
    pub fn set_amp(&mut self, amp: Option<(f32, f32)>) {
        let (volts, output) = amp.unwrap_or((USUAL_VOLTS, 1.0));
        self.output.set_target(output.max(1e-6));
        let volts = volts.clamp(1e-3, 1e6);
        if volts == self.volts.target() && !self.fresh {
            return;
        }
        self.volts.set_target(volts);
        let place = 20.0 * (volts * self.push * PLAYING).log10() / MAKEUP_STEP;
        let place = place.clamp(0.0, (MAKEUPS - 1) as f32);
        let from = (place as usize).min(MAKEUPS - 2);
        if let [a, b, ..] = self.makeups[from..] {
            self.makeup.set_target(a + (b - a) * (place - from as f32));
        }
        if std::mem::take(&mut self.fresh) {
            self.reset();
        }
    }

    /// Still, and as warm as playing keeps it: a cold start would jump at every change.
    pub fn reset(&mut self) {
        self.volts.snap();
        self.output.snap();
        self.makeup.snap();
        for coil in self.coil.iter_mut().chain(&mut self.ideal) {
            (coil.i, coil.v) = (0.0, 0.0);
        }
        self.band = [0.0; 2];
        (self.velocity, self.place, self.inertia) = (0.0, 0.0, 0.0);
        let volts = f64::from(PLAYING * self.volts.target() * self.push);
        self.heat = (self.warmth * volts * volts / 8.0).min(HOTTEST);
    }

    pub fn process(&mut self, block: &mut [f32]) {
        for sample in block.iter_mut() {
            let scale = self.volts.next_value() * self.push / self.output.next_value();
            let out = self.step(f64::from(*sample * scale));
            *sample = out as f32 * self.makeup.next_value() / scale;
        }
    }

    /// The voltage that would move an ideal speaker as `volts` move this one.
    #[inline]
    fn step(&mut self, volts: f64) -> f64 {
        // The curves are read where the cone was: it hardly moves in a sample.
        let x = (self.place * self.travel).clamp(-TRAVEL, TRAVEL);
        let force = 1.0 / (1.0 + (x / GAP).powi(2));
        let [a, b, c, d] = SUSPENSION;
        let stiffer = self.suspension * x * (a + x * (b + x * (c + x * d)));
        let inductance =
            (1.0 + (COIL / COIL_REACH).powi(2)) / (1.0 + ((x + COIL) / COIL_REACH).powi(2));
        let re = self.re * (1.0 + COPPER * self.heat);

        // The cone: force · i = g · velocity + past, with its mass and springs trapezoidal.
        let spring = self.spring * (1.0 + stiffer);
        let g = self.friction + self.mass + spring * self.half_dt;
        let halfway = self.place + self.half_dt * self.velocity;
        let past = spring * halfway - self.inertia - self.mass * self.velocity;
        let [a, b] = &self.coil;
        let i = (volts - inductance * (a.past() + b.past()) + force * past / g)
            / (re + inductance * (a.ohms + b.ohms) + force * force / g);
        let velocity = (force * i - past) / g;
        self.inertia = self.mass * (velocity - self.velocity) - self.inertia;
        self.velocity = velocity;
        self.place = halfway + self.half_dt * velocity;
        for coil in &mut self.coil {
            coil.advance(i);
        }
        self.heat += (self.warmth * re * i * i - self.heat) * self.heat_step;
        self.heat = self.heat.min(HOTTEST);

        // An ideal speaker needs this current to move the same way, and this voltage for it.
        let i = force * i - self.spring * stiffer * self.place;
        let coil: f64 = self.ideal.iter_mut().map(|c| c.advance(i)).sum();
        let out = self.re * i + coil + velocity;

        for (state, step) in self.band.iter_mut().zip(self.band_step) {
            *state += (out - *state) * step;
        }
        let band = self.band[1] - self.band[0];
        let bent = band / (1.0 + (band / PAPER).powi(2)).sqrt();
        out + bent - band - PAPER_LEAN * bent * bent / PAPER
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f32 = 48_000.0;

    /// A 60 W twelve-inch speaker in free air.
    fn cone(drive: f32, rate: f32) -> Cone {
        let driver = Driver {
            load: Speaker::resonant(7.3, 1.0, 75.0, 9.7, 143e-6),
            suspension: 1.0,
            force: 18.0,
            watts: 60.0,
            count: 1,
        };
        Cone::new(drive, &driver, rate)
    }

    /// The fundamental and the harmonics from the second to the fifth of a sine of `rms` volts,
    /// in dB of it.
    fn sine(hz: f64, rms: f64) -> (f64, f64) {
        let mut cone = cone(5.0, RATE);
        cone.heat = 0.0;
        let w = std::f64::consts::TAU * hz / f64::from(RATE);
        let y: Vec<f64> = (0..48_000)
            .map(|i| cone.step(rms * 2f64.sqrt() * (w * i as f64).sin()))
            .collect();
        let part = |n: usize| {
            let (s, c) = (24_000..48_000).fold((0.0, 0.0), |(s, c), i| {
                let (a, b) = (w * (n * i) as f64).sin_cos();
                (s + a * y[i], c + b * y[i])
            });
            s.hypot(c) / 12_000.0 / 2f64.sqrt() / rms
        };
        let rest = (2..6).map(|n| part(n).powi(2)).sum::<f64>().sqrt();
        (20.0 * part(1).log10(), 20.0 * rest.log10())
    }

    #[test]
    fn it_distorts_as_much_as_a_measured_guitar_speaker_and_not_at_all_when_quiet() {
        // At the resonance, 25 V: 15 dB under the input.
        let (_, loud) = sine(76.0, 25.0);
        assert!((loud + 15.0).abs() < 2.5, "{loud}");
        assert!(sine(400.0, 25.0).1 < loud - 20.0);
        for hz in [76.0, 400.0, 3000.0] {
            let (level, rest) = sine(hz, 0.1);
            assert!(level.abs() < 0.02 && rest < -60.0, "{hz}: {level} {rest}");
        }
    }

    #[test]
    fn it_is_as_loud_at_the_playing_level_whatever_the_amp() {
        let tones = |hz: [f32; 4]| -> Vec<f32> {
            (0..24_000)
                .map(|i| {
                    let t = std::f32::consts::TAU * i as f32 / RATE;
                    let sum: f32 = hz.iter().map(|hz| (hz * t).sin()).sum();
                    PLAYING * std::f32::consts::FRAC_1_SQRT_2 * sum
                })
                .collect()
        };
        let x = tones([98.0, 294.0, 740.0, 1480.0]);
        let power = |x: &[f32]| x.iter().map(|v| v * v).sum::<f32>();
        for volts in [None, Some(10.0), Some(100.0), Some(800.0)] {
            let mut cone = cone(5.0, RATE);
            cone.set_amp(volts.map(|v| (v, 1.0)));
            let mut y = x.clone();
            cone.process(&mut y);
            let db = 10.0 * (power(&y) / power(&x)).log10();
            assert!(db.abs() < 0.7, "{volts:?}: {db}");
        }
    }

    #[test]
    fn it_stays_bounded_whatever_comes_in() {
        for (drive, rate) in [(0.0, 192_000.0), (10.0, 44_100.0)] {
            let mut cone = cone(drive, rate);
            let mut last = 1.0;
            for (level, volts) in [(0.0, 1.0), (1.0, 3000.0), (100.0, 1000.0), (0.0, 1000.0)] {
                cone.set_amp(Some((volts, 1.0)));
                let mut x: Vec<f32> = (0..rate as usize)
                    .map(|i| if i / 137 % 2 == 0 { level } else { -level })
                    .collect();
                cone.process(&mut x);
                assert!(x.iter().all(|v| v.abs() < 1000.0), "{drive} {level}");
                last = x[x.len() - 1];
            }
            assert!(last.abs() < 1e-3, "{last}");
        }
    }
}
