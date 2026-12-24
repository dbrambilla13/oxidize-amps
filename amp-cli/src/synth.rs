//! A synthetic electric guitar, for repeatable test input: a plucked-string waveguide, the
//! pickup's position on the string and its electrical resonance into the amp's input.
//!
//! It is not meant to sound like a great guitar, only to give two DI signals with the right
//! differences: a single coil (brighter, resonance near 4 kHz, lower output) and a humbucker
//! (darker, resonance near 3 kHz, about twice the output), played from soft to hard.

#[cfg(test)]
use std::f64::consts::TAU;

#[derive(Debug, Clone, Copy)]
pub enum Pickup {
    /// Strat-style single coil.
    SingleCoil,
    /// Les Paul-style humbucker.
    Humbucker,
}

#[derive(Debug, Clone, Copy)]
pub enum Position {
    Neck,
    Bridge,
}

struct PickupModel {
    /// Distance from the bridge as a fraction of the scale length, one per coil.
    coils: &'static [f64],
    inductance: f64,
    resistance: f64,
    /// Coil plus cable capacitance.
    capacitance: f64,
    /// Volume pot in parallel with the amp's 1M input.
    load: f64,
    /// Peak volts of the hardest strum.
    peak_volts: f64,
}

impl PickupModel {
    fn new(pickup: Pickup, position: Position) -> Self {
        match (pickup, position) {
            (Pickup::SingleCoil, pos) => PickupModel {
                coils: match pos {
                    Position::Neck => &[0.25],
                    Position::Bridge => &[0.065],
                },
                inductance: 2.4,
                resistance: 6.0e3,
                capacitance: 610e-12,
                load: 200e3, // 250k pot ∥ 1M
                peak_volts: 0.5,
            },
            (Pickup::Humbucker, pos) => PickupModel {
                coils: match pos {
                    Position::Neck => &[0.20, 0.228],
                    Position::Bridge => &[0.06, 0.088],
                },
                inductance: 4.4,
                resistance: 8.2e3,
                capacitance: 650e-12,
                load: 333e3, // 500k pot ∥ 1M
                peak_volts: 1.0,
            },
        }
    }
}

/// One note or chord of the test phrase: start time, string frequencies, pick strength 0–1.
struct Event {
    at: f64,
    notes: &'static [f64],
    strength: f64,
    /// Seconds between strings for a strum (0 for single notes).
    strum: f64,
}

const E2: f64 = 82.41;
const A2: f64 = 110.0;
const B2: f64 = 123.47;
const C3: f64 = 130.81;
const E3: f64 = 164.81;
const G3: f64 = 196.0;
const GS3: f64 = 207.65;
const B3: f64 = 246.94;
const C4: f64 = 261.63;
const E4: f64 = 329.63;

const E_MAJOR: &[f64] = &[E2, B2, E3, GS3, B3, E4];
const E_POWER: &[f64] = &[E2, B2, E3];

/// About 20 s: single notes soft to hard, a chord soft to hard, a power-chord riff, an
/// arpeggio, and a last chord left to ring.
fn phrase() -> Vec<Event> {
    let mut ev = Vec::new();
    let mut t = 0.2;
    for s in [0.15, 0.35, 0.6, 1.0] {
        ev.push(Event {
            at: t,
            notes: &[A2],
            strength: s,
            strum: 0.0,
        });
        t += 1.2;
    }
    for s in [0.2, 0.5, 1.0] {
        ev.push(Event {
            at: t,
            notes: E_MAJOR,
            strength: s,
            strum: 0.012,
        });
        t += 2.2;
    }
    for _ in 0..4 {
        ev.push(Event {
            at: t,
            notes: E_POWER,
            strength: 0.9,
            strum: 0.006,
        });
        t += 0.45;
    }
    t += 0.5;
    const ARPEGGIO: [&[f64]; 5] = [&[C3], &[E3], &[G3], &[C4], &[E4]];
    for notes in ARPEGGIO {
        ev.push(Event {
            at: t,
            notes,
            strength: 0.5,
            strum: 0.0,
        });
        t += 0.35;
    }
    t += 1.5;
    ev.push(Event {
        at: t,
        notes: E_MAJOR,
        strength: 1.0,
        strum: 0.015,
    });
    ev
}

/// Render the test phrase as volts at the amp's input.
pub fn render(pickup: Pickup, position: Position, sample_rate: u32) -> Vec<f32> {
    let model = PickupModel::new(pickup, position);
    let sr = sample_rate as f64;
    let events = phrase();
    let end = events.last().map_or(0.0, |e| e.at) + 4.0;
    let mut emf = vec![0.0f64; (end * sr) as usize];

    let mut seed = 0x2545_f491u32;
    for e in &events {
        for (i, &f) in e.notes.iter().enumerate() {
            let start = (((e.at + e.strum * i as f64) * sr) as usize).min(emf.len());
            // Later strings of a strum are hit a little softer.
            let strength = e.strength * (1.0 - 0.04 * i as f64);
            pluck(&mut emf[start..], f, strength, model.coils, sr, &mut seed);
        }
    }

    let mut out = pickup_circuit(&emf, &model, sr);
    let peak = out.iter().fold(0.0f64, |m, v| m.max(v.abs()));
    if peak > 0.0 {
        let scale = model.peak_volts / peak;
        out.iter_mut().for_each(|v| *v *= scale);
    }
    out.into_iter().map(|v| v as f32).collect()
}

/// Add one plucked string to `out`: an extended Karplus–Strong loop read through the pickup
/// coils. The pickup sees string velocity, so the output is differentiated.
fn pluck(out: &mut [f64], freq: f64, strength: f64, coils: &[f64], sr: f64, seed: &mut u32) {
    if out.is_empty() {
        return;
    }
    // Loop: integer delay + first-order all-pass for the fractional part, minus the half
    // sample of the loss filter.
    let total = sr / freq - 0.5;
    let n = total.floor() as usize;
    let frac = total - n as f64;
    let ap = (1.0 - frac) / (1.0 + frac);
    // Decay: about 5 s at E2, shorter higher up; brighter loss filter for harder picks.
    let t60 = 5.0 * (82.0 / freq).powf(0.6);
    let g = 10f64.powf(-3.0 / (t60 * freq));
    let bright = 0.45 + 0.1 * strength;

    // Initial shape: plucked 1/8 from the bridge, softened by a lowpass that opens with strength.
    let pluck_at = (n as f64 * 0.125).max(1.0);
    let mut line: Vec<f64> = (0..n)
        .map(|i| {
            let x = i as f64;
            if x < pluck_at {
                x / pluck_at
            } else {
                (n as f64 - x) / (n as f64 - pluck_at)
            }
        })
        .collect();
    let soft = 0.85 - 0.6 * strength;
    let mut y = 0.0;
    for v in line.iter_mut() {
        *seed ^= *seed << 13;
        *seed ^= *seed >> 17;
        *seed ^= *seed << 5;
        let noise = (*seed as f64 / u32::MAX as f64 - 0.5) * 0.1;
        y = soft * y + (1.0 - soft) * (*v + noise);
        *v = y;
    }
    let mean = line.iter().sum::<f64>() / n as f64;
    line.iter_mut().for_each(|v| *v = (*v - mean) * strength);

    // Pickup position: a coil at fraction p of the scale from the bridge hears the wave and its
    // inverted reflection p periods apart, which nulls harmonic 1/p and its multiples.
    let taps: Vec<usize> = coils
        .iter()
        .map(|&p| (p * n as f64).round() as usize)
        .collect();
    let hist_len = taps.iter().max().copied().unwrap_or(0) + 2;
    let mut hist = vec![0.0f64; hist_len];
    let mut h = 0usize;

    let (mut idx, mut prev, mut ap_x1, mut ap_y1, mut last_vel) = (0usize, 0.0, 0.0, 0.0, 0.0);
    let len = out.len().min((t60 * 1.5 * sr) as usize);
    for o in out.iter_mut().take(len) {
        let x = line[idx];
        // Loss filter (two-point average, weighted) and decay.
        let lp = g * (bright * x + (1.0 - bright) * prev);
        prev = x;
        // Fractional delay.
        let a = ap * (lp - ap_y1) + ap_x1;
        ap_x1 = lp;
        ap_y1 = a;
        line[idx] = a;
        idx = (idx + 1) % n;

        hist[h] = x;
        let mut pos = 0.0;
        for &tap in &taps {
            pos += x - hist[(h + hist_len - tap) % hist_len];
        }
        pos /= taps.len() as f64;
        h = (h + 1) % hist_len;

        let vel = pos - last_vel;
        last_vel = pos;
        *o += vel * freq.sqrt();
    }
}

/// Pickup coil (L, R) driving its own capacitance and the load: a resonant second-order
/// lowpass, discretised with the bilinear transform prewarped at resonance.
fn pickup_circuit(emf: &[f64], m: &PickupModel, sr: f64) -> Vec<f64> {
    // H(s) = 1 / (L C s² + (L / Rl + R C) s + 1 + R / Rl)
    let a2 = m.inductance * m.capacitance;
    let a1 = m.inductance / m.load + m.resistance * m.capacitance;
    let a0 = 1.0 + m.resistance / m.load;
    let w0 = 1.0 / a2.sqrt();
    let k = w0 / (w0 / (2.0 * sr)).tan();
    let (d0, d1, d2) = (
        a2 * k * k + a1 * k + a0,
        2.0 * (a0 - a2 * k * k),
        a2 * k * k - a1 * k + a0,
    );
    let (b0, b1, b2) = (1.0 / d0, 2.0 / d0, 1.0 / d0);
    let (c1, c2) = (d1 / d0, d2 / d0);
    let (mut x1, mut x2, mut y1, mut y2) = (0.0, 0.0, 0.0, 0.0);
    emf.iter()
        .map(|&x| {
            let y = b0 * x + b1 * x1 + b2 * x2 - c1 * y1 - c2 * y2;
            x2 = x1;
            x1 = x;
            y2 = y1;
            y1 = y;
            y
        })
        .collect()
}

/// Resonance frequency of a pickup model, for the tests and the help text.
#[cfg(test)]
fn resonance_hz(pickup: Pickup) -> f64 {
    let m = PickupModel::new(pickup, Position::Neck);
    1.0 / (TAU * (m.inductance * m.capacitance).sqrt())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neck_pickup_nulls_the_fourth_harmonic_not_the_second() {
        let sr = 48_000.0;
        let mut out = vec![0.0; 24_000];
        let mut seed = 1;
        pluck(&mut out, 110.0, 0.5, &[0.25], sr, &mut seed);
        let w = &out[2_000..14_000];
        let mag = |f: f64| {
            let k = 2.0 * (2.0 * std::f64::consts::PI * f / sr).cos();
            let (mut s1, mut s2) = (0.0, 0.0);
            for &x in w {
                let s0 = x + k * s1 - s2;
                s2 = s1;
                s1 = s0;
            }
            (s1 * s1 + s2 * s2 - k * s1 * s2).sqrt()
        };
        let (h1, h2, h4) = (mag(110.0), mag(220.0), mag(440.0));
        assert!(h2 > 0.1 * h1, "h1 {h1} h2 {h2}");
        assert!(h4 < 0.1 * h2, "h2 {h2} h4 {h4}");
    }

    #[test]
    fn resonances_are_where_pickups_have_them() {
        let sc = resonance_hz(Pickup::SingleCoil);
        let hb = resonance_hz(Pickup::Humbucker);
        assert!((3_500.0..5_000.0).contains(&sc), "{sc}");
        assert!((2_500.0..3_500.0).contains(&hb), "{hb}");
    }

    #[test]
    fn renders_at_the_pickup_level() {
        for (p, volts) in [(Pickup::SingleCoil, 0.5), (Pickup::Humbucker, 1.0)] {
            let x = render(p, Position::Neck, 48_000);
            let peak = x.iter().fold(0.0f32, |m, v| m.max(v.abs()));
            assert!((peak - volts).abs() < 1e-3, "{p:?}: {peak}");
            assert!(x.len() > 48_000 * 15);
            assert!(x.iter().all(|v| v.is_finite()));
        }
    }

    #[test]
    fn strings_are_in_tune() {
        // Autocorrelation peak over the plausible period range.
        let sr = 48_000.0;
        for freq in [E2, A2, G3, E4] {
            let mut out = vec![0.0; 24_000];
            let mut seed = 1;
            pluck(&mut out, freq, 0.5, &[0.25], sr, &mut seed);
            let seg = &out[2_400..14_400];
            let lag_for = |f: f64| (sr / f) as usize;
            let (lo, hi) = (lag_for(freq * 1.3), lag_for(freq / 1.3));
            let best = (lo..=hi)
                .max_by(|&a, &b| {
                    let ac = |l: usize| seg.iter().zip(&seg[l..]).map(|(x, y)| x * y).sum::<f64>();
                    ac(a).total_cmp(&ac(b))
                })
                .unwrap();
            let hz = sr / best as f64;
            let cents = 1200.0 * (hz / freq).log2();
            assert!(
                cents.abs() < 25.0,
                "{freq} Hz played at {hz:.2} Hz ({cents:.0} cents)"
            );
        }
    }

    #[test]
    fn single_coil_is_brighter_than_humbucker() {
        let centroid = |p| {
            let x = render(p, Position::Bridge, 48_000);
            // Ratio of first-difference energy to signal energy grows with brightness.
            let e: f64 = x.iter().map(|&v| (v as f64).powi(2)).sum();
            let d: f64 = x.windows(2).map(|w| ((w[1] - w[0]) as f64).powi(2)).sum();
            d / e
        };
        assert!(centroid(Pickup::SingleCoil) > centroid(Pickup::Humbucker) * 1.2);
    }
}

/// Loudness (LUFS) of `di` through `archetype` as the level rule measures it: Input as Input
/// Auto sets it (the hardest peak at 1 V), every knob at noon, Output at 0 dB, 2x oversampling,
/// then [`cabinet`]. Every archetype should read [`amp_core::OUTPUT_TARGET_LUFS`] − 9 here.
pub fn noon_loudness(archetype: amp_core::Archetype, di: &[f32], sr: u32) -> f64 {
    use amp_core::{Amp, Controls, Factor, Loudness};
    let peak = di.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    let mut amp = Amp::new(sr as f32);
    amp.set_oversampling(Factor::X2);
    amp.set_controls(Controls {
        archetype,
        input_db: -20.0 * peak.log10(),
        ..Controls::default()
    });
    amp.reset();
    let mut x = di.to_vec();
    for block in x.chunks_mut(64) {
        amp.process(block);
    }
    cabinet(&mut x, sr as f64);
    let mut meter = Loudness::new(sr as f32);
    meter.feed(&x);
    meter.lufs().unwrap_or(f64::NEG_INFINITY)
}

/// How far below the Output calibration's aim an amp is at noon: [`noon_loudness`]'s target is
/// `OUTPUT_TARGET_LUFS - CABINET_LOSS_DB`.
pub const CABINET_LOSS_DB: f64 = 9.0;

/// A rough guitar cabinet: second-order high-pass at 90 Hz, two second-order low-passes at
/// 4.5 kHz (Butterworth sections, bilinear).
pub fn cabinet(x: &mut [f32], sr: f64) {
    let section = |hz: f64, high: bool| {
        let k = (std::f64::consts::PI * hz / sr).tan();
        let q = std::f64::consts::FRAC_1_SQRT_2;
        let a0 = 1.0 + k / q + k * k;
        let b = if high {
            [1.0, -2.0, 1.0].map(|v| v / a0)
        } else {
            [k * k, 2.0 * k * k, k * k].map(|v| v / a0)
        };
        (b, [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0])
    };
    for (b, a) in [
        section(90.0, true),
        section(4_500.0, false),
        section(4_500.0, false),
    ] {
        let (mut x1, mut x2, mut y1, mut y2) = (0.0, 0.0, 0.0, 0.0);
        for v in x.iter_mut() {
            let x0 = *v as f64;
            let y0 = b[0] * x0 + b[1] * x1 + b[2] * x2 - a[0] * y1 - a[1] * y2;
            (x2, x1, y2, y1) = (x1, x0, y1, y0);
            *v = y0 as f32;
        }
    }
}

#[cfg(test)]
mod level_tests {
    use super::*;
    use amp_core::{Archetype, OUTPUT_TARGET_LUFS};

    /// With the knobs at noon, Output at 0 dB and the Input set as the automatic Input sets it
    /// (the hardest peak at 1 V), the archetypes come out around the common target through a
    /// cabinet, with a single coil and with a humbucker. Equal loudness between them is set on
    /// a real DI with `amp-cli level` (docs/CALIBRATION.md): on these synthetic guitars the
    /// archetypes then spread over about 5 dB, the Lead loudest.
    #[test]
    fn archetypes_come_out_at_the_same_loudness_at_noon() {
        let sr = 48_000;
        let guitars = [
            render(Pickup::SingleCoil, Position::Neck, sr),
            render(Pickup::Humbucker, Position::Bridge, sr),
        ];
        let archetypes = [
            Archetype::AmericanClean,
            Archetype::BritishChime,
            Archetype::BritishCrunch,
            Archetype::BritishLead,
            Archetype::BoutiqueCrunch,
            Archetype::ModernHighGain,
            Archetype::AmericanLead,
            Archetype::BoutiqueLead,
            Archetype::CaliforniaLead,
            Archetype::RectifiedLead,
        ];
        let loudness =
            |archetype: Archetype, di: &[f32]| (archetype, noon_loudness(archetype, di, sr));
        let levels: Vec<(Archetype, f64)> = std::thread::scope(|s| {
            let jobs: Vec<_> = archetypes
                .iter()
                .flat_map(|&a| guitars.iter().map(move |di| (a, di)))
                .map(|(a, di)| s.spawn(move || loudness(a, di)))
                .collect();
            jobs.into_iter().map(|j| j.join().unwrap()).collect()
        });
        let louds: Vec<f64> = levels.iter().map(|l| l.1).collect();
        // Output at 0 dB leaves them about 9 dB below what its calibration aims for.
        let mean = louds.iter().sum::<f64>() / louds.len() as f64;
        assert!(
            (mean - (OUTPUT_TARGET_LUFS - CABINET_LOSS_DB)).abs() < 1.5,
            "{levels:?}"
        );
    }
}
