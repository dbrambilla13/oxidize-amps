//! A second opinion on a DI render against a reference's: what the distance does not say.
//!
//! The reference's render and ours are put on the same delay and the same RMS, then compared
//! two ways: the 1/3-octave level difference in dB with its sign (the direction of the error),
//! and the 20 ms RMS envelope in dB (how much the level moves, and how far ours is from the
//! reference's). It is shown next to `score`, never added to it, so old baselines stay
//! comparable. Left out on purpose: the sample-by-sample error ratio (ESR, above 1 for a delay
//! of 0.25 ms), the multi-resolution STFT distance (agrees with `score` at 0.76 rank
//! correlation) and the envelope correlation (falls by itself when ours barely moves). See
//! `docs/CALIBRATION.md`.

use realfft::RealFftPlanner;

/// Longest delay looked for, in samples (about 40 ms at 48 kHz).
const MAX_LAG: usize = 2000;
/// 1/3-octave band centres, from 50 Hz up while below 14 kHz.
const FIRST_BAND: f64 = 50.0;
const LAST_BAND: f64 = 14_000.0;
const ENVELOPE_SECS: f64 = 0.02;

#[derive(Debug)]
pub struct Detail {
    /// RMS over the bands of ours minus the reference's, in dB.
    pub eq_rms_db: f64,
    /// The band that differs most: its centre in Hz and ours minus the reference's, in dB.
    pub worst: (f64, f64),
    /// How much the level moves in the reference and in ours: the 95th minus the 10th
    /// percentile of the 20 ms RMS envelope in dB.
    pub spread_db: (f64, f64),
    /// Mean distance between the two envelopes, in dB.
    pub envelope_db: f64,
}

pub fn compare(reference: &[f32], ours: &[f32], rate: u32) -> Detail {
    let (r, x) = aligned(reference, ours);
    let mut planner = RealFftPlanner::<f64>::new();
    // The long window of `Phrase`: bins 5.9 Hz wide at 48 kHz, enough for the 50 Hz band.
    let n = 8192;
    let (a, b) = (stft(&mut planner, &r, n), stft(&mut planner, &x, n));
    let hz = rate as f64 / n as f64;
    let third = 2f64.powf(1.0 / 6.0);
    let centres: Vec<f64> = std::iter::successors(Some(FIRST_BAND), |c| Some(c * third * third))
        .take_while(|&c| c < LAST_BAND)
        .collect();
    let power = |s: &[f64], c: f64| {
        let (lo, hi) = ((c / third / hz) as usize, (c * third / hz) as usize);
        let hi = hi.min(n / 2 + 1);
        // Every frame, each `n / 2 + 1` bins long.
        s.chunks_exact(n / 2 + 1)
            .flat_map(|f| &f[lo..hi])
            .map(|v| v * v)
            .sum::<f64>()
            + 1e-30
    };
    let loudest = centres.iter().map(|&c| power(&a, c)).fold(0.0, f64::max);
    let (mut sum_sq, mut count, mut worst) = (0.0, 0.0, (0.0, 0.0f64));
    for &c in &centres {
        // A band where the reference is 60 dB under its loudest has nothing to compare.
        if power(&a, c) < loudest * 1e-6 {
            continue;
        }
        let d = 10.0 * (power(&b, c) / power(&a, c)).log10();
        sum_sq += d * d;
        count += 1.0;
        if d.abs() > worst.1.abs() {
            worst = (c, d);
        }
    }
    let (er, ex) = (envelope_db(&r, rate), envelope_db(&x, rate));
    // Frames within 60 dB of the reference's loudest; the rest is silence.
    let floor = er.iter().copied().fold(f64::MIN, f64::max) - 60.0;
    let live: Vec<usize> = (0..er.len()).filter(|&i| er[i] > floor).collect();
    let pick = |e: &[f64]| live.iter().map(|&i| e[i]).collect::<Vec<_>>();
    let (live_r, live_x) = (pick(&er), pick(&ex));
    Detail {
        eq_rms_db: (sum_sq / f64::max(count, 1.0)).sqrt(),
        worst,
        spread_db: (spread(&live_r), spread(&live_x)),
        envelope_db: live_r
            .iter()
            .zip(&live_x)
            .map(|(p, q)| (p - q).abs())
            .sum::<f64>()
            / live.len().max(1) as f64,
    }
}

/// Both signals as f64, ours delayed to the reference's timing and scaled to its RMS.
fn aligned(reference: &[f32], ours: &[f32]) -> (Vec<f64>, Vec<f64>) {
    let lag = delay(reference, ours);
    // lag > 0: ours is late, so the reference starts `lag` samples into ours' timeline.
    let (r, x) = if lag >= 0 {
        (reference, &ours[(lag as usize).min(ours.len())..])
    } else {
        (&reference[((-lag) as usize).min(reference.len())..], ours)
    };
    let n = r.len().min(x.len());
    let (r, x) = (&r[..n], &x[..n]);
    let rms =
        |s: &[f32]| (s.iter().map(|&v| (v as f64).powi(2)).sum::<f64>() / n.max(1) as f64).sqrt();
    let gain = rms(r) / rms(x).max(1e-30);
    (
        r.iter().map(|&v| v as f64).collect(),
        x.iter().map(|&v| v as f64 * gain).collect(),
    )
}

/// How many samples `ours` runs behind the reference, by cross-correlation within [`MAX_LAG`].
fn delay(reference: &[f32], ours: &[f32]) -> isize {
    let n = reference.len().min(ours.len());
    let len = (2 * n).next_power_of_two();
    let mut planner = RealFftPlanner::<f64>::new();
    let (fft, ifft) = (planner.plan_fft_forward(len), planner.plan_fft_inverse(len));
    let spectrum = |s: &[f32]| {
        let mut buf = vec![0.0; len];
        for (b, &v) in buf.iter_mut().zip(&s[..n]) {
            *b = v as f64;
        }
        let mut out = fft.make_output_vec();
        fft.process(&mut buf, &mut out)
            .expect("sizes from the planner");
        out
    };
    let (a, b) = (spectrum(reference), spectrum(ours));
    let mut cross: Vec<_> = b.iter().zip(&a).map(|(b, a)| b * a.conj()).collect();
    let mut corr = ifft.make_output_vec();
    ifft.process(&mut cross, &mut corr)
        .expect("sizes from the planner");
    // corr[k] peaks at k = lag when ours is the reference delayed by lag.
    (0..=MAX_LAG as isize)
        .chain(-(MAX_LAG as isize)..0)
        .max_by(|&p, &q| {
            let at = |l: isize| corr[l.rem_euclid(len as isize) as usize];
            at(p).total_cmp(&at(q))
        })
        .unwrap_or(0)
}

/// Magnitude spectrogram, Hann window, hop n/4, frames one after the other.
fn stft(planner: &mut RealFftPlanner<f64>, x: &[f64], n: usize) -> Vec<f64> {
    let fft = planner.plan_fft_forward(n);
    let window: Vec<f64> = (0..n)
        .map(|i| 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / n as f64).cos())
        .collect();
    let (mut buf, mut spec) = (fft.make_input_vec(), fft.make_output_vec());
    let mut out = Vec::new();
    let mut start = 0;
    while start + n <= x.len() {
        for (b, (v, w)) in buf.iter_mut().zip(x[start..].iter().zip(&window)) {
            *b = v * w;
        }
        fft.process(&mut buf, &mut spec)
            .expect("sizes from the planner");
        out.extend(spec.iter().map(|c| c.norm()));
        start += n / 4;
    }
    out
}

/// 20 ms RMS in dB, one value per frame.
fn envelope_db(x: &[f64], rate: u32) -> Vec<f64> {
    let frame = ((ENVELOPE_SECS * rate as f64) as usize).max(1);
    x.chunks_exact(frame)
        .map(|c| 10.0 * (c.iter().map(|v| v * v).sum::<f64>() / frame as f64 + 1e-18).log10())
        .collect()
}

/// 95th minus 10th percentile.
fn spread(e: &[f64]) -> f64 {
    let mut s = e.to_vec();
    s.sort_by(f64::total_cmp);
    let at = |p: f64| {
        s.get(((s.len() as f64 - 1.0) * p) as usize)
            .copied()
            .unwrap_or(0.0)
    };
    at(0.95) - at(0.10)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A noise burst train, so that the delay and the envelope are well defined.
    fn signal() -> Vec<f32> {
        let mut seed = 12345u32;
        (0..48_000 * 3)
            .map(|i| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let noise = (seed >> 8) as f32 / 8_388_608.0 - 1.0;
                noise * (0.2 + 0.8 * (i % 12_000 < 3_000) as u8 as f32)
            })
            .collect()
    }

    #[test]
    fn a_delayed_and_scaled_copy_is_the_same_signal() {
        let r = signal();
        let mut x = vec![0.0; 1200];
        x.extend(r.iter().map(|v| v * 0.3));
        let d = compare(&r, &x, 48_000);
        assert!(d.eq_rms_db < 0.1 && d.envelope_db < 0.1, "{d:?}");
    }

    #[test]
    fn a_squashed_copy_shows_its_flat_envelope() {
        let r = signal();
        // Soft-clipped hard: the loud bursts and the quiet parts end up near the same level.
        let x: Vec<f32> = r.iter().map(|v| (v * 40.0).tanh()).collect();
        let d = compare(&r, &x, 48_000);
        assert!(d.spread_db.1 < d.spread_db.0 - 5.0, "{d:?}");
    }

    #[test]
    fn a_tilt_shows_with_its_sign_and_band() {
        let r = signal();
        // One-pole low-pass: after the RMS match the lows read too loud (positive).
        let mut y = 0.0;
        let x: Vec<f32> = r
            .iter()
            .map(|v| {
                y += 0.1 * (v - y);
                y
            })
            .collect();
        let d = compare(&r, &x, 48_000);
        assert!(d.worst.1 > 6.0 && d.worst.0 < 500.0, "{d:?}");
    }
}
