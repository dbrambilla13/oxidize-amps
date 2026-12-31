//! Test signals for comparing the amp with a reference (a NAM capture, a real amp) and their
//! analysis. One fixed layout at 48 kHz, so a reference rendered once can be compared with any
//! later version of the model:
//!
//! 1. A very quiet (−80 dBFS) exponential sine sweep, 30 Hz–16 kHz: the small-signal
//!    frequency response. Part 10 replaces it in the distance: many NAM captures lose their highs
//!    this low.
//! 2. Steady sines at four pitches, each climbing in 3 dB steps from −72 to 0 dBFS (1 V at
//!    0 dB of input gain): how the gain compresses with level and which harmonics appear.
//! 3. A quiet (−70 dBFS) 1 kHz pilot tone with a loud 110 Hz burst laid over it: how far the pilot drops
//!    after the burst and how fast it comes back (grid blocking, supply sag, bias shift).
//! 4. Short tones at every response band, at −24 dBFS: the frequency response while the amp
//!    distorts, which is what a played note goes through.
//! 5. Two tones a major third apart (196 + 247 Hz) at three levels: intermodulation, the
//!    difference and sum tones that make chords muddy or clear.
//! 6. Three synthetic plucks (a 110 Hz note with its overtones, sharp attack, exponential
//!    decay) peaking at −24, −12 and −6 dBFS: the envelope a picked note comes out with, the
//!    attack and how the sustain is squeezed.
//! 7. A long loud low E (82.4 Hz, −6 dBFS, 2.5 s): how the level sinks as the supply sags.
//! 8. Palm mutes: four damped hits on the low E, 0.2 s apart, quiet and loud. Their envelope in
//!    5 ms frames shows how the attack survives (a soft, "spongy" attack shows up here first)
//!    and how far each hit recovers before the next.
//! 9. An open E major chord strummed across six strings, quiet and loud: its envelope and its
//!    timbre while it rings, where intermodulation between strings muddies a real chord.
//! 10. The sweep of part 1 at −60 dBFS.
//!
//! Parts 8 to 10 came later, after the end of the original signal: a reference rendered from a
//! shorter signal is still read. Parts 8 and 9 are then left out of the distance, and part 1
//! stands in for part 10.
//!
//! Every analysis is relative (response against 1 kHz, harmonics against their fundamental,
//! pilot against itself before the burst), except the compression curve, whose overall offset
//! [`Profile::distance`] removes: the reference's output level is arbitrary.

use std::f64::consts::TAU;

pub const RATE: u32 = 48_000;
const SR: f64 = RATE as f64;

const SWEEP_SECS: f64 = 6.0;
const SWEEP_LO: f64 = 30.0;
const SWEEP_HI: f64 = 16_000.0;
const QUIET_SWEEP_AMP: f64 = 1e-4;
const SWEEP_AMP: f64 = 1e-3;
const GAP_SECS: f64 = 0.5;

pub const STEP_FREQS: [f64; 4] = [82.4, 220.0, 880.0, 2_640.0];
pub const STEP_LEVELS: usize = 25;
const STEP_LO_DB: f64 = -72.0;
const STEP_DB: f64 = 3.0;
/// Harmonics compared, from the 2nd up, and the frequency above which they no longer count.
const HARMONICS: usize = 6;
const HARMONIC_TOP_HZ: f64 = 16_000.0;
/// Distortion this far below the loudest output, 1% of it, counts as none.
const DISTORTION_FLOOR_DB: f64 = -40.0;
const TONE_SECS: f64 = 0.25;
const TONE_GAP_SECS: f64 = 0.1;

const PILOT_HZ: f64 = 1_000.0;
const PILOT_AMP: f64 = 3e-4;
const BURST_HZ: f64 = 110.0;
const BURST_AMP: f64 = 0.7;
const PILOT_LEAD_SECS: f64 = 1.0;
const BURST_SECS: f64 = 0.5;
const PILOT_TAIL_SECS: f64 = 2.5;
/// Times after the burst's end at which the pilot is measured, in seconds.
pub const RECOVERY_AT: [f64; 7] = [0.02, 0.05, 0.1, 0.2, 0.5, 1.0, 2.0];

const LOUD_DB: f64 = -24.0;
const LOUD_SECS: f64 = 0.15;
const LOUD_GAP_SECS: f64 = 0.05;

pub const TWO_TONE: (f64, f64) = (196.0, 246.9);
/// Total level of the two tones (each 6 dB lower), dBFS.
pub const TWO_TONE_DB: [f64; 3] = [-36.0, -24.0, -12.0];
const TWO_TONE_SECS: f64 = 0.5;
/// Intermodulation products measured: f2 − f1, 2f1 − f2, 2f2 − f1, f1 + f2.
pub const IMD_NAMES: [&str; 4] = ["f2-f1", "2f1-f2", "2f2-f1", "f1+f2"];

pub const PLUCK_DB: [f64; 3] = [-24.0, -12.0, -6.0];
const PLUCK_HZ: f64 = 110.0;
const PLUCK_TAU: f64 = 0.4;
const PLUCK_SECS: f64 = 1.2;
const PLUCK_FRAME_SECS: f64 = 0.01;
pub const PLUCK_FRAMES: usize = 40;

const SAG_HZ: f64 = 82.4;
const SAG_AMP: f64 = 0.5;
const SAG_SECS: f64 = 2.5;
/// Start of each 50 ms window in the long note, in seconds; the first is the reference.
pub const SAG_AT: [f64; 8] = [0.02, 0.1, 0.25, 0.5, 1.0, 1.5, 2.0, 2.4];
const SAG_WINDOW_SECS: f64 = 0.05;

/// Palm mutes: peak level of each group of hits, in dBFS.
pub const MUTE_DB: [f64; 2] = [-18.0, -6.0];
const MUTE_HITS: usize = 4;
const MUTE_EVERY_SECS: f64 = 0.2;
const MUTE_TAU: f64 = 0.06;
const MUTE_FRAME_SECS: f64 = 0.005;
/// One period of the low E, so the envelope does not ripple with the waveform.
const MUTE_WINDOW_SECS: f64 = 0.0125;
pub const MUTE_FRAMES: usize = 160;

/// The open E major chord, low to high, and the delay between strings of the strum.
pub const CHORD_HZ: [f64; 6] = [82.41, 123.47, 164.81, 207.65, 246.94, 329.63];
const STRUM_SECS: f64 = 0.008;
/// Peak level of each strum, in dBFS.
pub const CHORD_DB: [f64; 2] = [-18.0, -6.0];
const CHORD_SECS: f64 = 2.0;
const CHORD_TAU: f64 = 1.0;
const CHORD_FRAME_SECS: f64 = 0.02;
pub const CHORD_FRAMES: usize = 75;
/// Third-octave bands of the chord's timbre while it rings.
pub const CHORD_BANDS: [f64; 16] = [
    80.0, 125.0, 160.0, 200.0, 250.0, 315.0, 400.0, 630.0, 1_000.0, 1_600.0, 2_500.0, 3_150.0,
    4_000.0, 5_000.0, 6_300.0, 8_000.0,
];

/// Third-octave band centres of the small-signal response.
pub const RESPONSE_BANDS: [f64; 22] = [
    40.0, 50.0, 63.0, 80.0, 100.0, 125.0, 160.0, 200.0, 250.0, 315.0, 400.0, 630.0, 1_000.0,
    1_600.0, 2_500.0, 3_150.0, 4_000.0, 5_000.0, 6_300.0, 8_000.0, 10_000.0, 12_500.0,
];

fn n(secs: f64) -> usize {
    (secs * SR).round() as usize
}

fn quiet_sweep_start() -> usize {
    n(GAP_SECS)
}

fn steps_start() -> usize {
    quiet_sweep_start() + n(SWEEP_SECS) + n(GAP_SECS)
}

fn tone_start(freq: usize, level: usize) -> usize {
    steps_start() + (freq * STEP_LEVELS + level) * n(TONE_SECS + TONE_GAP_SECS)
}

fn pilot_start() -> usize {
    tone_start(STEP_FREQS.len(), 0) + n(GAP_SECS)
}

fn burst_start() -> usize {
    pilot_start() + n(PILOT_LEAD_SECS)
}

fn burst_end() -> usize {
    burst_start() + n(BURST_SECS)
}

fn loud_start(band: usize) -> usize {
    burst_end() + n(PILOT_TAIL_SECS) + band * n(LOUD_SECS + LOUD_GAP_SECS)
}

fn two_tone_start(level: usize) -> usize {
    loud_start(RESPONSE_BANDS.len()) + n(GAP_SECS) + level * n(TWO_TONE_SECS + TONE_GAP_SECS)
}

fn pluck_start(level: usize) -> usize {
    two_tone_start(TWO_TONE_DB.len()) + n(GAP_SECS) + level * n(PLUCK_SECS + GAP_SECS)
}

fn sag_start() -> usize {
    pluck_start(PLUCK_DB.len())
}

/// End of the signal before parts 8 and 9 were added.
fn base_total() -> usize {
    sag_start() + n(SAG_SECS) + n(GAP_SECS)
}

fn mute_start(level: usize) -> usize {
    base_total() + level * n(MUTE_HITS as f64 * MUTE_EVERY_SECS + GAP_SECS)
}

fn chord_start(level: usize) -> usize {
    mute_start(MUTE_DB.len()) + level * n(CHORD_SECS + GAP_SECS)
}

fn sweep_start() -> usize {
    chord_start(CHORD_DB.len())
}

fn total() -> usize {
    sweep_start() + n(SWEEP_SECS) + n(GAP_SECS)
}

/// A fade in and out of `edge` seconds for a burst `len` seconds long, at time `t`.
fn fade(t: f64, len: f64, edge: f64) -> f64 {
    (t / edge).min((len - t) / edge).clamp(0.0, 1.0)
}

/// The synthetic pluck before scaling: a note with its first overtones, a 1 ms attack and an
/// exponential decay, normalised to a peak of 1.
fn pluck() -> Vec<f64> {
    let raw: Vec<f64> = (0..n(PLUCK_SECS))
        .map(|i| {
            let t = i as f64 / SR;
            let note: f64 = (1..=6)
                .map(|k| (TAU * PLUCK_HZ * k as f64 * t).sin() / k as f64)
                .sum();
            note * (-t / PLUCK_TAU).exp() * (t / 0.001).min(1.0) * fade(t, PLUCK_SECS, 0.01)
        })
        .collect();
    let peak = raw.iter().fold(0.0f64, |m, v| m.max(v.abs()));
    raw.into_iter().map(|v| v / peak).collect()
}

/// One palm-muted hit on the low E, peak 1: the overtones fall off faster than an open
/// string's and the note dies in tens of milliseconds.
fn mute() -> Vec<f64> {
    let len = n(MUTE_EVERY_SECS);
    let raw: Vec<f64> = (0..len)
        .map(|i| {
            let t = i as f64 / SR;
            let note: f64 = (1..=8)
                .map(|k| (TAU * CHORD_HZ[0] * k as f64 * t).sin() / (k as f64).powf(1.5))
                .sum();
            note * (-t / MUTE_TAU).exp() * (t / 0.001).min(1.0) * fade(t, MUTE_EVERY_SECS, 0.005)
        })
        .collect();
    let peak = raw.iter().fold(0.0f64, |m, v| m.max(v.abs()));
    raw.into_iter().map(|v| v / peak).collect()
}

/// The strummed chord, peak 1: six plucked strings, each a little after the one below.
fn chord() -> Vec<f64> {
    let len = n(CHORD_SECS);
    let raw: Vec<f64> = (0..len)
        .map(|i| {
            let t = i as f64 / SR;
            let strings: f64 = CHORD_HZ
                .iter()
                .enumerate()
                .map(|(s, &f)| {
                    let ts = t - s as f64 * STRUM_SECS;
                    if ts < 0.0 {
                        return 0.0;
                    }
                    let note: f64 = (1..=6)
                        .map(|k| (TAU * f * k as f64 * ts).sin() / k as f64)
                        .sum();
                    note * (-ts / CHORD_TAU).exp() * (ts / 0.001).min(1.0)
                })
                .sum();
            strings * fade(t, CHORD_SECS, 0.01)
        })
        .collect();
    let peak = raw.iter().fold(0.0f64, |m, v| m.max(v.abs()));
    raw.into_iter().map(|v| v / peak).collect()
}

/// Input level of step `level`, in dBFS.
pub fn step_db(level: usize) -> f64 {
    STEP_LO_DB + STEP_DB * level as f64
}

fn sweep(len: usize, amp: f64) -> impl Fn(usize) -> f64 {
    let t_end = len as f64 / SR;
    let k = (SWEEP_HI / SWEEP_LO).ln();
    move |i| {
        let t = i as f64 / SR;
        let phase = TAU * SWEEP_LO * t_end / k * ((t / t_end * k).exp() - 1.0);
        // 10 ms fades so the ends do not click.
        let fade = (t / 0.01).min((t_end - t) / 0.01).clamp(0.0, 1.0);
        amp * fade * phase.sin()
    }
}

/// The whole test signal, in volts at the amp's input (before its Input gain).
pub fn signal() -> Vec<f32> {
    let mut x = vec![0.0f64; total()];
    let len = n(SWEEP_SECS);
    let s = sweep(len, QUIET_SWEEP_AMP);
    for i in 0..len {
        x[quiet_sweep_start() + i] = s(i);
    }
    let tone = n(TONE_SECS);
    for (fi, &f) in STEP_FREQS.iter().enumerate() {
        for level in 0..STEP_LEVELS {
            let amp = 10f64.powf(step_db(level) / 20.0);
            let start = tone_start(fi, level);
            for i in 0..tone {
                let t = i as f64 / SR;
                let fade = (t / 0.005).min((TONE_SECS - t) / 0.005).clamp(0.0, 1.0);
                x[start + i] = amp * fade * (TAU * f * t).sin();
            }
        }
    }
    for (i, v) in x
        .iter_mut()
        .enumerate()
        .take(burst_end() + n(PILOT_TAIL_SECS))
        .skip(pilot_start())
    {
        let t = (i - pilot_start()) as f64 / SR;
        *v = PILOT_AMP * (TAU * PILOT_HZ * t).sin();
        if (burst_start()..burst_end()).contains(&i) {
            let tb = (i - burst_start()) as f64 / SR;
            let fade = (tb / 0.005).min((BURST_SECS - tb) / 0.005).clamp(0.0, 1.0);
            *v += BURST_AMP * fade * (TAU * BURST_HZ * tb).sin();
        }
    }
    let tail_end = burst_end() + n(PILOT_TAIL_SECS);
    for v in &mut x[tail_end..] {
        *v = 0.0;
    }
    let loud = 10f64.powf(LOUD_DB / 20.0);
    for (b, &f) in RESPONSE_BANDS.iter().enumerate() {
        for i in 0..n(LOUD_SECS) {
            let t = i as f64 / SR;
            x[loud_start(b) + i] = loud * fade(t, LOUD_SECS, 0.005) * (TAU * f * t).sin();
        }
    }
    for (l, &db) in TWO_TONE_DB.iter().enumerate() {
        let a = 10f64.powf((db - 6.0) / 20.0);
        for i in 0..n(TWO_TONE_SECS) {
            let t = i as f64 / SR;
            let tones = (TAU * TWO_TONE.0 * t).sin() + (TAU * TWO_TONE.1 * t).sin();
            x[two_tone_start(l) + i] = a * fade(t, TWO_TONE_SECS, 0.005) * tones;
        }
    }
    let shape = pluck();
    for (l, &db) in PLUCK_DB.iter().enumerate() {
        let a = 10f64.powf(db / 20.0);
        for (i, v) in shape.iter().enumerate() {
            x[pluck_start(l) + i] = a * v;
        }
    }
    for i in 0..n(SAG_SECS) {
        let t = i as f64 / SR;
        x[sag_start() + i] = SAG_AMP * fade(t, SAG_SECS, 0.005) * (TAU * SAG_HZ * t).sin();
    }
    let hit = mute();
    for (l, &db) in MUTE_DB.iter().enumerate() {
        let a = 10f64.powf(db / 20.0);
        for h in 0..MUTE_HITS {
            let start = mute_start(l) + h * n(MUTE_EVERY_SECS);
            for (i, v) in hit.iter().enumerate() {
                x[start + i] = a * v;
            }
        }
    }
    let strum = chord();
    for (l, &db) in CHORD_DB.iter().enumerate() {
        let a = 10f64.powf(db / 20.0);
        for (i, v) in strum.iter().enumerate() {
            x[chord_start(l) + i] = a * v;
        }
    }
    let s = sweep(len, SWEEP_AMP);
    for i in 0..len {
        x[sweep_start() + i] = s(i);
    }
    x.into_iter().map(|v| v as f32).collect()
}

/// Amplitude of the `hz` component of `x`, through a Hann window so that a tone that does
/// not fit the window a whole number of times does not leak into its harmonics.
fn amplitude(x: &[f32], hz: f64) -> f64 {
    let w = TAU * hz / SR;
    let len = x.len().max(2);
    let (c, s) = x.iter().enumerate().fold((0.0, 0.0), |(c, s), (i, &v)| {
        let p = w * i as f64;
        let hann = 0.5 - 0.5 * (TAU * i as f64 / (len - 1) as f64).cos();
        let v = v as f64 * hann;
        (c + v * p.cos(), s + v * p.sin())
    });
    4.0 * c.hypot(s) / len as f64
}

fn db(x: f64) -> f64 {
    20.0 * x.max(1e-12).log10()
}

/// What the test signal reveals about one amp. All levels in dB.
#[derive(Debug, Clone)]
pub struct Profile {
    /// Response at −80 dBFS per [`RESPONSE_BANDS`] band, relative to 1 kHz.
    pub quiet_response: Vec<f64>,
    /// The same at −60 dBFS, when the recording reaches it.
    pub response: Option<Vec<f64>>,
    /// Output of the fundamental per pitch and step (absolute, so it carries the gain).
    pub fundamental: Vec<[f64; STEP_LEVELS]>,
    /// The 2nd to the 7th harmonic per pitch and step, relative to the fundamental.
    pub harmonics: Vec<[[f64; HARMONICS]; STEP_LEVELS]>,
    /// The pilot's level at [`RECOVERY_AT`] after the burst, relative to before it.
    pub recovery: Vec<f64>,
    /// Response per band at −24 dBFS, fundamental relative to 1 kHz.
    pub loud_response: Vec<f64>,
    /// Intermodulation products ([`IMD_NAMES`]) per two-tone level, relative to f1.
    pub imd: Vec<[f64; 4]>,
    /// Level of the lower tone at each two-tone step, dB re full scale.
    pub imd_level: Vec<f64>,
    /// Envelope of each pluck in 10 ms frames, relative to its loudest frame.
    pub pluck: Vec<[f64; PLUCK_FRAMES]>,
    /// The long note's level at [`SAG_AT`], relative to the first window.
    pub sag: Vec<f64>,
    /// Parts 8 and 9, when the recording reaches them.
    pub played: Option<Played>,
}

/// What the palm mutes and the chord reveal. All levels in dB.
#[derive(Debug, Clone)]
pub struct Played {
    /// Envelope of each group of palm mutes every 5 ms (12.5 ms windows), relative to its
    /// loudest frame.
    pub mute: Vec<[f64; MUTE_FRAMES]>,
    /// Envelope of each strum in 20 ms frames, relative to its loudest frame.
    pub chord: Vec<[f64; CHORD_FRAMES]>,
    /// Timbre of each strum while it rings ([`CHORD_BANDS`]), relative to 1 kHz.
    pub chord_timbre: Vec<[f64; 16]>,
}

impl Profile {
    /// Analyse an amp's output for [`signal`]. The output must be at [`RATE`] and start with
    /// the signal (a few samples of latency do not matter).
    pub fn analyse(out: &[f32]) -> anyhow::Result<Self> {
        anyhow::ensure!(
            out.len() + n(0.05) >= base_total(),
            "the recording is shorter than the test signal ({:.1} s of {:.1} s)",
            out.len() as f64 / SR,
            base_total() as f64 / SR
        );
        let input: Vec<f32> = signal();
        let at = |i: usize, len: usize| &out[i.min(out.len())..(i + len).min(out.len())];

        // 1 and 10. Response: output over input spectrum in each band, through a sweep.
        let response_at = |start: usize| -> Vec<f64> {
            let len = n(SWEEP_SECS + 0.2);
            let (px, py) = (
                power_spectrum(&input[start..start + len]),
                power_spectrum(at(start, len)),
            );
            let bins = px.len().min(py.len());
            let band = |p: &[f64], c: f64| {
                let hz_per_bin = SR / (2.0 * (p.len() - 1) as f64);
                let (lo, hi) = (c / 2f64.powf(1.0 / 6.0), c * 2f64.powf(1.0 / 6.0));
                p[(lo / hz_per_bin) as usize..((hi / hz_per_bin) as usize).min(bins)]
                    .iter()
                    .sum::<f64>()
            };
            let gain = |c: f64| 10.0 * (band(&py, c) / band(&px, c).max(1e-30)).max(1e-30).log10();
            let reference = gain(1_000.0);
            RESPONSE_BANDS
                .iter()
                .map(|&c| gain(c) - reference)
                .collect()
        };
        let quiet_response = response_at(quiet_sweep_start());
        let response = (out.len() + n(0.05) >= total()).then(|| response_at(sweep_start()));

        // 2. Steps: the last 150 ms of each tone, once it has settled.
        let (skip, keep) = (n(TONE_SECS - 0.16), n(0.15));
        let mut fundamental = Vec::new();
        let mut harmonics = Vec::new();
        for (fi, &f) in STEP_FREQS.iter().enumerate() {
            let mut a1 = [0.0; STEP_LEVELS];
            let mut above = [[0.0; HARMONICS]; STEP_LEVELS];
            for level in 0..STEP_LEVELS {
                let seg = at(tone_start(fi, level) + skip, keep);
                a1[level] = db(amplitude(seg, f));
                above[level] = std::array::from_fn(|h| {
                    (db(amplitude(seg, (h + 2) as f64 * f)) - a1[level]).max(-80.0)
                });
            }
            fundamental.push(a1);
            harmonics.push(above);
        }

        // 3. Pilot: 20 ms windows, against its level just before the burst.
        let win = n(0.02);
        let before = db(amplitude(at(burst_start() - n(0.2), n(0.2)), PILOT_HZ));
        let recovery = RECOVERY_AT
            .iter()
            .map(|&t| db(amplitude(at(burst_end() + n(t), win), PILOT_HZ)) - before)
            .collect();

        // 4. Loud response: the last 80 ms of each tone.
        let loud_at = |b: usize| {
            db(amplitude(
                at(loud_start(b) + n(LOUD_SECS - 0.09), n(0.08)),
                RESPONSE_BANDS[b],
            ))
        };
        let loud_ref = loud_at(
            RESPONSE_BANDS
                .iter()
                .position(|&c| c == 1_000.0)
                .unwrap_or(0),
        );
        let loud_response = (0..RESPONSE_BANDS.len())
            .map(|b| loud_at(b) - loud_ref)
            .collect();

        // 5. Two tones: the last 300 ms.
        let (f1, f2) = TWO_TONE;
        let mut imd_level = Vec::new();
        let imd = (0..TWO_TONE_DB.len())
            .map(|l| {
                let seg = at(two_tone_start(l) + n(TWO_TONE_SECS - 0.31), n(0.3));
                let base = db(amplitude(seg, f1));
                imd_level.push(base);
                [f2 - f1, 2.0 * f1 - f2, 2.0 * f2 - f1, f1 + f2]
                    .map(|f| (db(amplitude(seg, f)) - base).max(-80.0))
            })
            .collect();

        // 6. Plucks: RMS in 10 ms frames.
        let frame = n(PLUCK_FRAME_SECS);
        let pluck = (0..PLUCK_DB.len())
            .map(|l| {
                let mut env = [0.0; PLUCK_FRAMES];
                for (k, e) in env.iter_mut().enumerate() {
                    let seg = at(pluck_start(l) + k * frame, frame);
                    let ms = seg.iter().map(|&v| (v as f64).powi(2)).sum::<f64>()
                        / seg.len().max(1) as f64;
                    *e = 10.0 * ms.max(1e-24).log10();
                }
                let top = env.iter().copied().fold(f64::MIN, f64::max);
                env.map(|e| (e - top).max(-60.0))
            })
            .collect();

        // 7. Sag: the long note's fundamental in 50 ms windows.
        let sag_win = |t: f64| {
            db(amplitude(
                at(sag_start() + n(t), n(SAG_WINDOW_SECS)),
                SAG_HZ,
            ))
        };
        let sag_ref = sag_win(SAG_AT[0]);
        let sag = SAG_AT.iter().map(|&t| sag_win(t) - sag_ref).collect();

        // 8 and 9: only when the recording reaches them.
        let played = (out.len() + n(0.05) >= sweep_start()).then(|| Played::analyse(out));

        Ok(Self {
            quiet_response,
            response,
            fundamental,
            harmonics,
            recovery,
            loud_response,
            imd,
            imd_level,
            pluck,
            sag,
            played,
        })
    }

    /// The responses of both at −60 dBFS, or at −80 when either recording stops before that.
    fn responses<'a>(&'a self, other: &'a Self) -> (&'a [f64], &'a [f64]) {
        match (&self.response, &other.response) {
            (Some(a), Some(b)) => (a, b),
            _ => (&self.quiet_response, &other.quiet_response),
        }
    }

    /// How far `self` is from `reference`, part by part, in dB (mean absolute differences).
    pub fn distance(&self, reference: &Self) -> Distance {
        let mean_abs = |d: &mut dyn Iterator<Item = f64>| {
            let (sum, count) = d.fold((0.0, 0), |(s, c), v| (s + v.abs(), c + 1));
            sum / count.max(1) as f64
        };
        let (ours, theirs) = self.responses(reference);
        let response = mean_abs(&mut ours.iter().zip(theirs).map(|(a, b)| a - b));
        // The compression curve: remove the overall level offset (median difference), then
        // compare the shape. Steps where the reference is near its floor do not count.
        let pairs: Vec<(f64, f64)> = self
            .fundamental
            .iter()
            .zip(&reference.fundamental)
            .flat_map(|(a, b)| a.iter().copied().zip(b.iter().copied()))
            .collect();
        let floor = pairs.iter().map(|p| p.1).fold(f64::MIN, f64::max) - 60.0;
        let mut offsets: Vec<f64> = pairs
            .iter()
            .filter(|p| p.1 > floor)
            .map(|p| p.0 - p.1)
            .collect();
        offsets.sort_by(f64::total_cmp);
        let offset = offsets.get(offsets.len() / 2).copied().unwrap_or(0.0);
        let compression = mean_abs(
            &mut pairs
                .iter()
                .filter(|p| p.1 > floor)
                .map(|p| p.0 - offset - p.1),
        );
        // Distortion below the floor in both does not count, and below it in one it counts as at the
        // floor: down there it is inaudible, and a NAM capture holds its own noise. The floor is each
        // side's own, relative to the tone the products belong to.
        let loudest = |p: &Self| {
            p.fundamental
                .iter()
                .flatten()
                .copied()
                .fold(f64::MIN, f64::max)
        };
        let (our_floor, their_floor) = (
            loudest(self) + DISTORTION_FLOOR_DB,
            loudest(reference) + DISTORTION_FLOOR_DB,
        );
        let audible = |ours: f64, theirs: f64, our_tone: f64, their_tone: f64| {
            let floor = (our_floor - our_tone).max(their_floor - their_tone);
            (floor < 0.0 && ours.max(theirs) > floor).then(|| ours.max(floor) - theirs.max(floor))
        };
        // Harmonic n weighs 1/n: the high ones tell the amps apart less.
        let (mut sum, mut weights) = (0.0, 0.0);
        for (fi, f) in STEP_FREQS.iter().enumerate() {
            for level in 0..STEP_LEVELS {
                for h in 0..HARMONICS {
                    let n = (h + 2) as f64;
                    let d = audible(
                        self.harmonics[fi][level][h],
                        reference.harmonics[fi][level][h],
                        self.fundamental[fi][level],
                        reference.fundamental[fi][level],
                    );
                    if let Some(d) = d.filter(|_| n * f < HARMONIC_TOP_HZ) {
                        sum += d.abs() / n;
                        weights += 1.0 / n;
                    }
                }
            }
        }
        let harmonics = if weights > 0.0 { sum / weights } else { 0.0 };
        let recovery = mean_abs(
            &mut self
                .recovery
                .iter()
                .zip(&reference.recovery)
                .map(|(a, b)| a - b),
        );
        let pairwise = |a: &[f64], b: &[f64]| {
            let (sum, count) = a
                .iter()
                .zip(b)
                .fold((0.0, 0), |(s, c), (x, y)| (s + (x - y).abs(), c + 1));
            sum / count.max(1) as f64
        };
        let loud_response = pairwise(&self.loud_response, &reference.loud_response);
        let imd = mean_abs(&mut (0..TWO_TONE_DB.len()).flat_map(|l| {
            let (a, b) = (self.imd_level[l], reference.imd_level[l]);
            self.imd[l]
                .iter()
                .zip(&reference.imd[l])
                .filter_map(move |(x, y)| audible(*x, *y, a, b))
        }));
        // Frames where the reference has faded below −40 dB do not count.
        let (mut sum, mut count) = (0.0, 0);
        for (a, b) in self.pluck.iter().zip(&reference.pluck) {
            for (x, y) in a.iter().zip(b) {
                if *y > -40.0 {
                    sum += (x - y).abs();
                    count += 1;
                }
            }
        }
        let pluck = sum / count.max(1) as f64;
        let sag = pairwise(&self.sag, &reference.sag);
        let (mute, chord, chord_timbre) = match (&self.played, &reference.played) {
            (Some(a), Some(b)) => {
                let (m, c, t) = a.distance(b);
                (Some(m), Some(c), Some(t))
            }
            _ => (None, None, None),
        };
        Distance {
            response,
            compression,
            harmonics,
            recovery,
            loud_response,
            imd,
            pluck,
            sag,
            mute,
            chord,
            chord_timbre,
            offset,
        }
    }
}

/// Envelope of `out` from `start`: RMS over `window` samples every `hop` samples, relative to
/// its loudest frame, floored at −60 dB. A window at least one period of the lowest note long
/// keeps the envelope from rippling with the waveform.
fn envelope<const N: usize>(out: &[f32], start: usize, hop: usize, window: usize) -> [f64; N] {
    let mut env = [0.0; N];
    for (k, e) in env.iter_mut().enumerate() {
        let from = (start + k * hop).min(out.len());
        let x = &out[from..(from + window).min(out.len())];
        let ms = x.iter().map(|&v| (v as f64).powi(2)).sum::<f64>() / x.len().max(1) as f64;
        *e = 10.0 * ms.max(1e-24).log10();
    }
    let top = env.iter().copied().fold(f64::MIN, f64::max);
    env.map(|e| (e - top).max(-60.0))
}

/// Mean absolute difference over the frames where the reference is above −40 dB.
fn envelope_distance<const N: usize>(ours: &[[f64; N]], reference: &[[f64; N]]) -> f64 {
    let (mut sum, mut count) = (0.0, 0);
    for (a, b) in ours.iter().zip(reference) {
        for (x, y) in a.iter().zip(b) {
            if *y > -40.0 {
                sum += (x - y).abs();
                count += 1;
            }
        }
    }
    sum / count.max(1) as f64
}

impl Played {
    fn analyse(out: &[f32]) -> Self {
        let at = |i: usize, len: usize| &out[i.min(out.len())..(i + len).min(out.len())];
        let mute = (0..MUTE_DB.len())
            .map(|l| envelope(out, mute_start(l), n(MUTE_FRAME_SECS), n(MUTE_WINDOW_SECS)))
            .collect();
        let chord = (0..CHORD_DB.len())
            .map(|l| {
                envelope(
                    out,
                    chord_start(l),
                    n(CHORD_FRAME_SECS),
                    n(CHORD_FRAME_SECS),
                )
            })
            .collect();
        let chord_timbre = (0..CHORD_DB.len())
            .map(|l| {
                let p = power_spectrum(at(chord_start(l) + n(0.1), n(1.2)));
                let hz = SR / (2.0 * (p.len() - 1) as f64);
                let band = |c: f64| {
                    let (lo, hi) = (c / 2f64.powf(1.0 / 6.0), c * 2f64.powf(1.0 / 6.0));
                    let sum: f64 = p[(lo / hz) as usize..((hi / hz) as usize).min(p.len())]
                        .iter()
                        .sum();
                    10.0 * sum.max(1e-30).log10()
                };
                let reference = band(1_000.0);
                CHORD_BANDS.map(|c| band(c) - reference)
            })
            .collect();
        Self {
            mute,
            chord,
            chord_timbre,
        }
    }

    /// (palm mutes, chord envelope, chord timbre) distances in dB.
    fn distance(&self, reference: &Self) -> (f64, f64, f64) {
        let timbre = {
            let (sum, count) = self
                .chord_timbre
                .iter()
                .zip(&reference.chord_timbre)
                .flat_map(|(a, b)| a.iter().zip(b))
                .fold((0.0, 0), |(s, c), (x, y)| (s + (x - y).abs(), c + 1));
            sum / count.max(1) as f64
        };
        (
            envelope_distance(&self.mute, &reference.mute),
            envelope_distance(&self.chord, &reference.chord),
            timbre,
        )
    }
}

/// Per-part distances from [`Profile::distance`].
#[derive(Debug, Clone, Copy)]
pub struct Distance {
    pub response: f64,
    pub compression: f64,
    pub harmonics: f64,
    pub recovery: f64,
    pub loud_response: f64,
    pub imd: f64,
    pub pluck: f64,
    pub sag: f64,
    /// Palm mutes, chord envelope and chord timbre: `None` when either recording stops before
    /// them.
    pub mute: Option<f64>,
    pub chord: Option<f64>,
    pub chord_timbre: Option<f64>,
    /// Overall level offset removed from the compression curve.
    pub offset: f64,
}

impl Distance {
    /// One number for the fit: response and compression count fully, the rest less.
    pub fn total(&self) -> f64 {
        self.response
            + self.compression
            + self.loud_response
            + 0.25 * (self.harmonics + self.imd)
            + 0.5 * (self.recovery + self.pluck + self.sag)
            + 0.5 * (self.mute.unwrap_or(0.0) + self.chord.unwrap_or(0.0))
            + 0.25 * self.chord_timbre.unwrap_or(0.0)
    }
}

/// Power spectrum of `x` zero-padded to a power of two.
pub fn power_spectrum(x: &[f32]) -> Vec<f64> {
    let len = x.len().next_power_of_two().max(2);
    let mut planner = realfft::RealFftPlanner::<f64>::new();
    let fft = planner.plan_fft_forward(len);
    let mut input = vec![0.0; len];
    for (a, &b) in input.iter_mut().zip(x) {
        *a = b as f64;
    }
    let mut spectrum = fft.make_output_vec();
    fft.process(&mut input, &mut spectrum)
        .expect("sizes from the planner");
    spectrum.iter().map(|c| c.norm_sqr()).collect()
}

/// A side-by-side table of two profiles, for reading.
pub fn report(reference: &Profile, ours: &Profile) -> String {
    use std::fmt::Write;
    let mut s = String::new();
    let d = ours.distance(reference);
    let _ = writeln!(
        s,
        "distance {:.2}: response {:.2} dB, compression {:.2} dB (offset {:+.1}), harmonics {:.2} dB, recovery {:.2} dB,\n  loud response {:.2} dB, intermodulation {:.2} dB, plucks {:.2} dB, sag {:.2} dB",
        d.total(),
        d.response,
        d.compression,
        d.offset,
        d.harmonics,
        d.recovery,
        d.loud_response,
        d.imd,
        d.pluck,
        d.sag
    );
    let opt = |v: Option<f64>| v.map_or("—".to_string(), |v| format!("{v:.2} dB"));
    let _ = writeln!(
        s,
        "  palm mutes {}, chord envelope {}, chord timbre {}",
        opt(d.mute),
        opt(d.chord),
        opt(d.chord_timbre)
    );
    let _ = writeln!(
        s,
        "\nsmall-signal response (dB re 1 kHz): band, reference, ours"
    );
    let (theirs, our_response) = reference.responses(ours);
    for ((c, a), b) in RESPONSE_BANDS.iter().zip(theirs).zip(our_response) {
        let _ = writeln!(s, "  {c:>7.0} Hz {a:+6.1} {b:+6.1}");
    }
    for (fi, f) in STEP_FREQS.iter().enumerate() {
        let _ = writeln!(
            s,
            "\n{f} Hz: input dBFS | output (ours shifted {:+.1} dB) ref ours | H2 ref ours | H3 ref ours",
            -d.offset
        );
        for level in (0..STEP_LEVELS).step_by(2) {
            let _ = writeln!(
                s,
                "  {:>4.0} | {:6.1} {:6.1} | {:6.1} {:6.1} | {:6.1} {:6.1}",
                step_db(level),
                reference.fundamental[fi][level],
                ours.fundamental[fi][level] - d.offset,
                reference.harmonics[fi][level][0],
                ours.harmonics[fi][level][0],
                reference.harmonics[fi][level][1],
                ours.harmonics[fi][level][1]
            );
        }
    }
    let _ = writeln!(
        s,
        "\npilot after the burst (dB re before): time, reference, ours"
    );
    for ((t, a), b) in RECOVERY_AT
        .iter()
        .zip(&reference.recovery)
        .zip(&ours.recovery)
    {
        let _ = writeln!(s, "  {:>5.0} ms {a:+6.1} {b:+6.1}", t * 1000.0);
    }
    let _ = writeln!(
        s,
        "\nresponse at {LOUD_DB} dBFS (dB re 1 kHz): band, reference, ours"
    );
    for ((c, a), b) in RESPONSE_BANDS
        .iter()
        .zip(&reference.loud_response)
        .zip(&ours.loud_response)
    {
        let _ = writeln!(s, "  {c:>7.0} Hz {a:+6.1} {b:+6.1}");
    }
    let _ = writeln!(
        s,
        "\ntwo tones {:.0} + {:.0} Hz, products dB re f1: level | reference | ours",
        TWO_TONE.0, TWO_TONE.1
    );
    let _ = writeln!(
        s,
        "        {}",
        IMD_NAMES.map(|n| format!("{n:>7}")).join("")
    );
    for ((db, a), b) in TWO_TONE_DB.iter().zip(&reference.imd).zip(&ours.imd) {
        let row = |x: &[f64; 4]| x.map(|v| format!("{v:7.1}")).join("");
        let _ = writeln!(s, "  {db:>4.0} | {} | {}", row(a), row(b));
    }
    let _ = writeln!(
        s,
        "\nplucks, envelope dB re loudest 10 ms frame: time, then reference/ours per peak level {PLUCK_DB:?} dBFS"
    );
    for k in [0usize, 1, 2, 3, 5, 8, 12, 18, 25, 32, 39] {
        let _ = write!(s, "  {:>4.0} ms", k as f64 * PLUCK_FRAME_SECS * 1000.0);
        for (a, b) in reference.pluck.iter().zip(&ours.pluck) {
            let _ = write!(s, " | {:6.1} {:6.1}", a[k], b[k]);
        }
        s.push('\n');
    }
    let _ = writeln!(
        s,
        "\nlong low E at -6 dBFS, level dB re its start: time, reference, ours"
    );
    for ((t, a), b) in SAG_AT.iter().zip(&reference.sag).zip(&ours.sag) {
        let _ = writeln!(s, "  {:>5.0} ms {a:+6.1} {b:+6.1}", t * 1000.0);
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wire_reads_flat_and_clean() {
        let p = Profile::analyse(&signal()).unwrap();
        for response in [&p.quiet_response, p.response.as_ref().unwrap()] {
            for (c, r) in RESPONSE_BANDS.iter().zip(response) {
                assert!(r.abs() < 0.5, "{c} Hz: {r:.2} dB");
            }
        }
        for (fi, levels) in p.fundamental.iter().enumerate() {
            for (level, a) in levels.iter().enumerate() {
                let want = step_db(level);
                assert!(
                    (a - want).abs() < 0.3,
                    "{} Hz step {level}: {a:.2} vs {want:.2}",
                    STEP_FREQS[fi]
                );
            }
        }
        let worst = p
            .harmonics
            .iter()
            .flatten()
            .flatten()
            .fold(f64::MIN, |a, b| a.max(*b));
        assert!(worst < -60.0, "harmonic floor {worst:.1} dB");
        assert!(p.recovery.iter().all(|r| r.abs() < 0.5), "{:?}", p.recovery);
        for (c, r) in RESPONSE_BANDS.iter().zip(&p.loud_response) {
            assert!(r.abs() < 0.3, "loud {c} Hz: {r:.2} dB");
        }
        assert!(p.imd.iter().flatten().all(|v| *v < -60.0), "{:?}", p.imd);
        assert!(p.sag.iter().all(|v| v.abs() < 0.2), "{:?}", p.sag);
        // The pluck's own envelope: loudest within 20 ms, then 21.7 dB a second of decay.
        for env in &p.pluck {
            let top = env.iter().position(|&e| e == 0.0).unwrap_or(99);
            assert!(top < 2 && (env[39] + 8.5).abs() < 1.0, "{env:?}");
        }
    }

    #[test]
    fn harmonics_far_below_the_loudest_output_do_not_count() {
        let wire = Profile::analyse(&signal()).unwrap();
        // A capture whose second harmonic at the quietest step is as loud as the tone: noise
        // 72 dB below full scale, not distortion.
        let mut noisy = Profile::analyse(&signal()).unwrap();
        for h in &mut noisy.harmonics {
            h[0][0] = 0.0;
        }
        assert!(wire.distance(&noisy).harmonics < 0.1);
        // The same at full level is real distortion and counts.
        for h in &mut noisy.harmonics {
            h[STEP_LEVELS - 1][0] = 0.0;
        }
        assert!(wire.distance(&noisy).harmonics > 1.0);
        // So does distortion of ours that the capture does not have.
        assert!(noisy.distance(&wire).harmonics > 1.0);
        // Two clean amps agree however far below the floor each is.
        let mut cleaner = wire.clone();
        cleaner
            .harmonics
            .iter_mut()
            .flatten()
            .flatten()
            .for_each(|h| *h = -45.0);
        assert_eq!(wire.distance(&cleaner).harmonics, 0.0);
        // The 7th harmonic counts where it is under 16 kHz.
        let mut fizzy = wire.clone();
        fizzy.harmonics[2][STEP_LEVELS - 1][5] = -10.0;
        assert!(wire.distance(&fizzy).harmonics > 1.0);
    }

    #[test]
    fn a_gain_change_is_only_an_offset() {
        let wire = Profile::analyse(&signal()).unwrap();
        let half: Vec<f32> = signal().iter().map(|x| 0.5 * x).collect();
        let d = Profile::analyse(&half).unwrap().distance(&wire);
        assert!((d.offset + 6.02).abs() < 0.1, "offset {:.2}", d.offset);
        assert!(d.total() < 0.1, "{d:?}");
    }

    #[test]
    fn odd_and_even_clipping_show_in_their_harmonics() {
        let clip = |bias: f32| -> Vec<f32> {
            let rest = (4.0 * bias).tanh();
            signal()
                .iter()
                .map(|x| (4.0 * (x + bias)).tanh() - rest)
                .collect()
        };
        let symmetric = Profile::analyse(&clip(0.0)).unwrap();
        let biased = Profile::analyse(&clip(0.2)).unwrap();
        let loud = STEP_LEVELS - 1;
        // A symmetric clipper: strong third, no second.
        assert!(
            symmetric.harmonics[1][loud][1] > -20.0,
            "{:.1}",
            symmetric.harmonics[1][loud][1]
        );
        assert!(
            symmetric.harmonics[1][loud][0] < -60.0,
            "{:.1}",
            symmetric.harmonics[1][loud][0]
        );
        // A biased one adds the second.
        assert!(
            biased.harmonics[1][loud][0] > -30.0,
            "{:.1}",
            biased.harmonics[1][loud][0]
        );
        // And both compress: the loudest step is well under a straight line, the plucks
        // flatten and the two tones intermodulate.
        let wire = Profile::analyse(&signal()).unwrap();
        let d = symmetric.distance(&wire);
        assert!(d.compression > 1.0, "{d:?}");
        assert!(d.pluck > 0.5, "{d:?}");
        assert!(symmetric.imd[2][1] > -40.0, "{:?}", symmetric.imd);
        // Palm mutes and chord flatten too.
        assert!(d.mute.unwrap() > 0.5 && d.chord.unwrap() > 0.5, "{d:?}");
    }

    #[test]
    fn a_reference_from_the_shorter_signal_still_reads() {
        let full = signal();
        let old = &full[..base_total()];
        let reference = Profile::analyse(old).unwrap();
        assert!(reference.played.is_none());
        let d = Profile::analyse(&full).unwrap().distance(&reference);
        assert!(d.mute.is_none() && d.chord.is_none() && d.chord_timbre.is_none());
        assert!(d.total() < 0.1, "{d:?}");
        // One that stops before the last sweep keeps parts 8 and 9.
        let reference = Profile::analyse(&full[..sweep_start()]).unwrap();
        assert!(reference.played.is_some() && reference.response.is_none());
    }

    #[test]
    fn highs_lost_only_in_the_quiet_sweep_do_not_count() {
        let wire = Profile::analyse(&signal()).unwrap();
        let mut capture = wire.clone();
        capture.quiet_response[19] = -20.0;
        assert!(wire.distance(&capture).response < 0.1);
        capture.response.as_mut().unwrap()[19] = -20.0;
        assert!(wire.distance(&capture).response > 0.8);
    }

    #[test]
    fn a_wire_keeps_the_palm_mutes_short_and_the_chord_ringing() {
        let p = Profile::analyse(&signal()).unwrap().played.unwrap();
        for env in &p.mute {
            // Each hit peaks at its start and has fallen by 60 ms; the four hits look alike.
            let hit = MUTE_FRAMES / MUTE_HITS;
            for h in 0..MUTE_HITS {
                assert!(env[h * hit] > -3.0, "hit {h}: {env:?}");
                assert!(env[h * hit + 12] < -6.0, "hit {h}: {env:?}");
            }
        }
        for env in &p.chord {
            // Loudest once the strum is through, then about 10 dB a second of decay (the
            // strings beat against each other on the way down).
            assert!(env[..3].contains(&0.0), "{env:?}");
            assert!(env[60] < -9.0 && env[60] > -16.0, "{env:?}");
        }
        for t in &p.chord_timbre {
            // The chord's energy sits in its strings, from 80 to 330 Hz and their overtones.
            assert!(t[0] > 0.0 && t[15] < -10.0, "{t:?}");
        }
    }
}
