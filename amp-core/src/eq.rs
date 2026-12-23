//! A seven-band graphic equalizer, the kind a guitar pedal has: peaking bands an octave apart
//! from 100 Hz to 6.4 kHz, ±15 dB each, and a level. The Out block and the EQ block share it.
//!
//! Each band is a peaking biquad (RBJ cookbook) with a bandwidth of about one octave. Gains are
//! smoothed and the coefficients follow them every few samples, so the sliders can be moved
//! while playing. With every band and the level at 0 dB (flat, or switched off) it passes the
//! signal untouched, bit for bit.

use std::f32::consts::TAU;

use crate::Smoothed;

pub const BANDS: usize = 7;
/// Centre of each band: an octave apart.
pub const BAND_HZ: [f32; BANDS] = [100.0, 200.0, 400.0, 800.0, 1_600.0, 3_200.0, 6_400.0];
/// The range of each band and of the level, in dB.
pub const GAIN_DB_RANGE: (f32, f32) = (-15.0, 15.0);

/// About one octave wide.
const Q: f32 = 1.4;
const SMOOTH_MS: f32 = 20.0;
/// Coefficients follow the smoothed gains every this many samples.
const UPDATE_EVERY: u32 = 16;
/// A gain this close to its target (dB) counts as arrived.
const SETTLED_DB: f32 = 0.002;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EqControls {
    /// Off glides every band and the level back to 0 dB.
    pub on: bool,
    pub gains_db: [f32; BANDS],
    pub level_db: f32,
}

impl Default for EqControls {
    fn default() -> Self {
        Self {
            on: false,
            gains_db: [0.0; BANDS],
            level_db: 0.0,
        }
    }
}

impl EqControls {
    fn clamped(self) -> Self {
        let clamp = |db: f32| db.clamp(GAIN_DB_RANGE.0, GAIN_DB_RANGE.1);
        Self {
            gains_db: self.gains_db.map(clamp),
            level_db: clamp(self.level_db),
            ..self
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum Shape {
    Peak,
    LowShelf,
    HighShelf,
}

/// One biquad section (peaking or shelving) in transposed direct form II.
#[derive(Debug, Clone, Copy, Default)]
struct Peak {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    z1: f32,
    z2: f32,
}

impl Peak {
    fn set(&mut self, hz: f32, gain_db: f32, sample_rate: f32) {
        self.shape(Shape::Peak, hz, gain_db, Q, sample_rate);
    }

    /// RBJ cookbook; `q` is the shelf's slope too (0.707 is a gentle shelf with no overshoot).
    fn shape(&mut self, shape: Shape, hz: f32, gain_db: f32, q: f32, sample_rate: f32) {
        let a = 10f32.powf(gain_db / 40.0);
        let w = TAU * hz.min(sample_rate * 0.45) / sample_rate;
        let alpha = w.sin() / (2.0 * q);
        let cos = w.cos();
        let (b0, b1, b2, a0, a1, a2) = match shape {
            Shape::Peak => (
                1.0 + alpha * a,
                -2.0 * cos,
                1.0 - alpha * a,
                1.0 + alpha / a,
                -2.0 * cos,
                1.0 - alpha / a,
            ),
            Shape::LowShelf => {
                let k = 2.0 * a.sqrt() * alpha;
                (
                    a * ((a + 1.0) - (a - 1.0) * cos + k),
                    2.0 * a * ((a - 1.0) - (a + 1.0) * cos),
                    a * ((a + 1.0) - (a - 1.0) * cos - k),
                    (a + 1.0) + (a - 1.0) * cos + k,
                    -2.0 * ((a - 1.0) + (a + 1.0) * cos),
                    (a + 1.0) + (a - 1.0) * cos - k,
                )
            }
            Shape::HighShelf => {
                let k = 2.0 * a.sqrt() * alpha;
                (
                    a * ((a + 1.0) + (a - 1.0) * cos + k),
                    -2.0 * a * ((a - 1.0) + (a + 1.0) * cos),
                    a * ((a + 1.0) + (a - 1.0) * cos - k),
                    (a + 1.0) - (a - 1.0) * cos + k,
                    2.0 * ((a - 1.0) - (a + 1.0) * cos),
                    (a + 1.0) - (a - 1.0) * cos - k,
                )
            }
        };
        self.b0 = b0 / a0;
        self.b1 = b1 / a0;
        self.b2 = b2 / a0;
        self.a1 = a1 / a0;
        self.a2 = a2 / a0;
    }

    #[inline]
    fn process(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.z1;
        self.z1 = self.b1 * x - self.a1 * y + self.z2;
        self.z2 = self.b2 * x - self.a2 * y;
        y
    }

    fn reset(&mut self) {
        self.z1 = 0.0;
        self.z2 = 0.0;
    }
}

#[derive(Debug, Clone)]
pub struct GraphicEq {
    sample_rate: f32,
    controls: EqControls,
    peaks: [Peak; BANDS],
    gains: [Smoothed; BANDS],
    level: Smoothed,
    clock: u32,
}

impl GraphicEq {
    pub fn new(sample_rate: f32) -> Self {
        let mut eq = Self {
            sample_rate,
            controls: EqControls::default(),
            peaks: [Peak::default(); BANDS],
            gains: std::array::from_fn(|_| Smoothed::new(0.0, SMOOTH_MS, sample_rate)),
            level: Smoothed::new(0.0, SMOOTH_MS, sample_rate),
            clock: 0,
        };
        eq.update_coefficients();
        eq
    }

    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate;
        for s in self.gains.iter_mut().chain([&mut self.level]) {
            s.set_time(SMOOTH_MS, sample_rate);
        }
        self.update_coefficients();
    }

    pub fn set_controls(&mut self, controls: EqControls) {
        let c = controls.clamped();
        self.controls = c;
        for (s, db) in self.gains.iter_mut().zip(c.gains_db) {
            s.set_target(if c.on { db } else { 0.0 });
        }
        self.level.set_target(if c.on { c.level_db } else { 0.0 });
    }

    pub fn controls(&self) -> EqControls {
        self.controls
    }

    pub fn reset(&mut self) {
        for s in self.gains.iter_mut().chain([&mut self.level]) {
            s.snap();
        }
        self.update_coefficients();
        for p in &mut self.peaks {
            p.reset();
        }
    }

    fn update_coefficients(&mut self) {
        for ((p, g), hz) in self.peaks.iter_mut().zip(&self.gains).zip(BAND_HZ) {
            p.set(hz, g.current(), self.sample_rate);
        }
    }

    /// Every band and the level are at 0 dB and staying there.
    fn flat(&self) -> bool {
        self.gains
            .iter()
            .chain([&self.level])
            .all(|s| s.target() == 0.0 && s.current().abs() < SETTLED_DB)
    }

    /// Process a block in place. Real-time safe.
    pub fn process(&mut self, block: &mut [f32]) {
        if self.flat() {
            // Jump to exactly flat: the last 0.002 dB of the glide is not worth a filter.
            for s in self.gains.iter_mut().chain([&mut self.level]) {
                s.snap();
            }
            self.update_coefficients();
            for p in &mut self.peaks {
                p.reset();
            }
            return;
        }
        for sample in block.iter_mut() {
            for g in &mut self.gains {
                g.next_value();
            }
            let level_db = self.level.next_value();
            self.clock += 1;
            if self.clock >= UPDATE_EVERY {
                self.clock = 0;
                self.update_coefficients();
            }
            let mut x = *sample;
            for p in &mut self.peaks {
                x = p.process(x);
            }
            *sample = x * 10f32.powf(level_db / 20.0);
        }
    }
}

/// The three-band tone EQ: a low shelf, a mid peak and a high shelf, ±15 dB, and a level.
pub const TONE_HZ: [f32; 3] = [100.0, 800.0, 4_000.0];
const TONE_Q: [f32; 3] = [0.707, 0.8, 0.707];
const TONE_SHAPES: [Shape; 3] = [Shape::LowShelf, Shape::Peak, Shape::HighShelf];

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ToneEqControls {
    pub on: bool,
    /// Bass, mid and treble, in dB.
    pub gains_db: [f32; 3],
    pub level_db: f32,
}

impl Default for ToneEqControls {
    fn default() -> Self {
        Self {
            on: false,
            gains_db: [0.0; 3],
            level_db: 0.0,
        }
    }
}

/// A three-band tone EQ pedal, flat and off by default; like [`GraphicEq`] it glides to flat
/// when switched off and then returns the signal untouched.
#[derive(Debug, Clone)]
pub struct ToneEq {
    sample_rate: f32,
    controls: ToneEqControls,
    sections: [Peak; 3],
    gains: [Smoothed; 3],
    level: Smoothed,
    clock: u32,
}

impl ToneEq {
    pub fn new(sample_rate: f32) -> Self {
        let mut eq = Self {
            sample_rate,
            controls: ToneEqControls::default(),
            sections: [Peak::default(); 3],
            gains: std::array::from_fn(|_| Smoothed::new(0.0, SMOOTH_MS, sample_rate)),
            level: Smoothed::new(0.0, SMOOTH_MS, sample_rate),
            clock: 0,
        };
        eq.update_coefficients();
        eq
    }

    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate;
        for s in self.gains.iter_mut().chain([&mut self.level]) {
            s.set_time(SMOOTH_MS, sample_rate);
        }
        self.update_coefficients();
    }

    pub fn set_controls(&mut self, controls: ToneEqControls) {
        let clamp = |db: f32| db.clamp(GAIN_DB_RANGE.0, GAIN_DB_RANGE.1);
        let c = ToneEqControls {
            gains_db: controls.gains_db.map(clamp),
            level_db: clamp(controls.level_db),
            ..controls
        };
        self.controls = c;
        for (s, db) in self.gains.iter_mut().zip(c.gains_db) {
            s.set_target(if c.on { db } else { 0.0 });
        }
        self.level.set_target(if c.on { c.level_db } else { 0.0 });
    }

    pub fn controls(&self) -> ToneEqControls {
        self.controls
    }

    pub fn reset(&mut self) {
        for s in self.gains.iter_mut().chain([&mut self.level]) {
            s.snap();
        }
        self.update_coefficients();
        for p in &mut self.sections {
            p.reset();
        }
    }

    fn update_coefficients(&mut self) {
        for (i, p) in self.sections.iter_mut().enumerate() {
            p.shape(
                TONE_SHAPES[i],
                TONE_HZ[i],
                self.gains[i].current(),
                TONE_Q[i],
                self.sample_rate,
            );
        }
    }

    fn flat(&self) -> bool {
        self.gains
            .iter()
            .chain([&self.level])
            .all(|s| s.target() == 0.0 && s.current().abs() < SETTLED_DB)
    }

    /// Process a block in place. Real-time safe.
    pub fn process(&mut self, block: &mut [f32]) {
        if self.flat() {
            self.reset();
            return;
        }
        for sample in block.iter_mut() {
            for g in &mut self.gains {
                g.next_value();
            }
            let level_db = self.level.next_value();
            self.clock += 1;
            if self.clock >= UPDATE_EVERY {
                self.clock = 0;
                self.update_coefficients();
            }
            let mut x = *sample;
            for p in &mut self.sections {
                x = p.process(x);
            }
            *sample = x * 10f32.powf(level_db / 20.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    fn gain_db(eq: &mut GraphicEq, hz: f32) -> f32 {
        let n = 48_000;
        let mut x: Vec<f32> = (0..n).map(|i| (i as f32 * hz * TAU / SR).sin()).collect();
        eq.process(&mut x);
        let peak = x[n / 2..].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        20.0 * peak.log10()
    }

    fn eq(controls: EqControls) -> GraphicEq {
        let mut e = GraphicEq::new(SR);
        e.set_controls(controls);
        e.reset();
        e
    }

    #[test]
    fn flat_and_off_pass_the_signal_untouched() {
        let x: Vec<f32> = (0..1000).map(|i| (i as f32 * 0.07).sin()).collect();
        for controls in [
            EqControls::default(),
            EqControls {
                on: false,
                gains_db: [9.0; BANDS],
                level_db: 6.0,
            },
            EqControls {
                on: true,
                ..EqControls::default()
            },
        ] {
            let mut y = x.clone();
            eq(controls).process(&mut y);
            assert_eq!(x, y);
        }
    }

    #[test]
    fn a_band_boosts_and_cuts_at_its_centre() {
        for (i, hz) in BAND_HZ.into_iter().enumerate() {
            for db in [12.0, -12.0] {
                let mut gains_db = [0.0; BANDS];
                gains_db[i] = db;
                let mut e = eq(EqControls {
                    on: true,
                    gains_db,
                    level_db: 0.0,
                });
                let at = gain_db(&mut e, hz);
                assert!((at - db).abs() < 0.3, "{hz} Hz {db} dB: {at}");
                // Far from the band (3 octaves away) it is barely touched.
                let far = if i < 4 { hz * 8.0 } else { hz / 8.0 };
                assert!(gain_db(&mut e, far).abs() < 1.5, "{hz} Hz far");
            }
        }
    }

    #[test]
    fn the_level_is_a_plain_gain() {
        let mut e = eq(EqControls {
            on: true,
            gains_db: [0.0; BANDS],
            level_db: -6.0,
        });
        assert!((gain_db(&mut e, 1_000.0) + 6.0).abs() < 0.05);
    }

    #[test]
    fn switching_off_glides_back_to_flat() {
        let mut gains_db = [0.0; BANDS];
        gains_db[3] = 15.0;
        let on = EqControls {
            on: true,
            gains_db,
            level_db: 0.0,
        };
        let mut e = eq(on);
        assert!(gain_db(&mut e, 800.0) > 14.0);
        e.set_controls(EqControls { on: false, ..on });
        let mut x = vec![0.0f32; 48_000];
        e.process(&mut x);
        assert!(gain_db(&mut e, 800.0).abs() < 0.05);
    }

    #[test]
    fn gains_are_clamped() {
        let c = EqControls {
            on: true,
            gains_db: [99.0; BANDS],
            level_db: -99.0,
        }
        .clamped();
        assert_eq!(c.gains_db[0], GAIN_DB_RANGE.1);
        assert_eq!(c.level_db, GAIN_DB_RANGE.0);
    }

    fn tone_gain_db(eq: &mut ToneEq, hz: f32) -> f32 {
        let n = 48_000;
        let mut x: Vec<f32> = (0..n).map(|i| (i as f32 * hz * TAU / SR).sin()).collect();
        eq.process(&mut x);
        let peak = x[n / 2..].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        20.0 * peak.log10()
    }

    fn tone(gains_db: [f32; 3], level_db: f32) -> ToneEq {
        let mut e = ToneEq::new(SR);
        e.set_controls(ToneEqControls {
            on: true,
            gains_db,
            level_db,
        });
        e.reset();
        e
    }

    #[test]
    fn the_tone_eq_shelves_and_peaks() {
        // Bass: +12 well below the shelf, ~0 at the top; treble the other way; mid at its centre.
        let mut e = tone([12.0, 0.0, 0.0], 0.0);
        assert!((tone_gain_db(&mut e, 30.0) - 12.0).abs() < 0.8);
        assert!(tone_gain_db(&mut e, 4_000.0).abs() < 0.5);
        let mut e = tone([0.0, 0.0, -12.0], 0.0);
        assert!((tone_gain_db(&mut e, 15_000.0) + 12.0).abs() < 1.0);
        assert!(tone_gain_db(&mut e, 200.0).abs() < 0.5);
        let mut e = tone([0.0, 9.0, 0.0], -3.0);
        assert!((tone_gain_db(&mut e, 800.0) - 6.0).abs() < 0.3);
    }

    #[test]
    fn the_tone_eq_flat_or_off_is_untouched() {
        let x: Vec<f32> = (0..1000).map(|i| (i as f32 * 0.07).sin()).collect();
        for c in [
            ToneEqControls::default(),
            ToneEqControls {
                on: false,
                gains_db: [9.0; 3],
                level_db: 6.0,
            },
            ToneEqControls {
                on: true,
                ..ToneEqControls::default()
            },
        ] {
            let mut e = ToneEq::new(SR);
            e.set_controls(c);
            e.reset();
            let mut y = x.clone();
            e.process(&mut y);
            assert_eq!(x, y);
        }
    }
}
