//! Guitar tuner analysis: one note (YIN pitch detection) or a whole strum read string by string.
//!
//! Ported from the tuner of the author's other app (Downbeat). It runs on the window's thread
//! over copies of the input, never on the audio thread, so it may allocate.
//!
//! The polyphonic reading does not search for unknown notes. It knows the strings of the tuning
//! and looks for each in one spectrum, near its own note: on its fundamental or on its 2nd to 4th
//! harmonic, the loudest that no other string shares.

use std::f64::consts::TAU;

/// The A4 range the tuner allows.
pub const MIN_REFERENCE: f32 = 430.0;
pub const MAX_REFERENCE: f32 = 450.0;
pub const DEFAULT_REFERENCE: f32 = 440.0;
/// Within this many cents either way a note counts as in tune.
pub const IN_TUNE_CENTS: f32 = 5.0;
/// Samples the strum analyser reads at once (a power of two).
pub const STRUM_SAMPLES: usize = 8192;

/// Quieter than this (RMS) is silence or room noise: no note.
const MIN_LEVEL: f32 = 0.004;
/// Samples a single note is read on: two periods of a low B at 48 kHz.
const PITCH_SAMPLES: usize = 4096;
const YIN_THRESHOLD: f32 = 0.15;

/// A tuning: the open strings as MIDI numbers (A4 = 69), lowest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tuning {
    pub name: &'static str,
    pub strings: [u8; 6],
}

pub const TUNINGS: [Tuning; 5] = [
    Tuning {
        name: "Standard",
        strings: [40, 45, 50, 55, 59, 64],
    },
    Tuning {
        name: "Half step down",
        strings: [39, 44, 49, 54, 58, 63],
    },
    Tuning {
        name: "Whole step down",
        strings: [38, 43, 48, 53, 57, 62],
    },
    Tuning {
        name: "Drop D",
        strings: [38, 45, 50, 55, 59, 64],
    },
    Tuning {
        name: "Drop C",
        strings: [36, 43, 48, 53, 57, 62],
    },
];

pub fn frequency_of(midi: f32, reference: f32) -> f32 {
    reference * 2f32.powf((midi - 69.0) / 12.0)
}

/// The fractional MIDI number of a frequency.
pub fn midi_of(frequency: f32, reference: f32) -> f32 {
    69.0 + 12.0 * (frequency / reference).log2()
}

/// A note's name with its octave (C4 is middle C), e.g. `E2`, `A#3`.
pub fn note_name(midi: i32) -> String {
    const NAMES: [&str; 12] = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ];
    let name = NAMES
        .get(midi.rem_euclid(12) as usize)
        .copied()
        .unwrap_or("?");
    format!("{name}{}", midi.div_euclid(12) - 1)
}

/// The middle of the values (the mean of the two middle ones when even); 0 when empty.
fn median(values: &[f32]) -> f32 {
    let mut sorted = values.to_vec();
    sorted.sort_by(f32::total_cmp);
    let mid = sorted.len() / 2;
    match (sorted.get(mid.wrapping_sub(1)), sorted.get(mid)) {
        (Some(a), Some(b)) if sorted.len().is_multiple_of(2) => (a + b) / 2.0,
        (_, Some(b)) => *b,
        _ => 0.0,
    }
}

fn level(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt()
}

/// The fundamental of `samples` between `min` and `max` Hz, or `None` when the buffer is too
/// quiet or holds no clear pitch (YIN, de Cheveigné and Kawahara, 2002).
pub fn detect_pitch(samples: &[f32], sample_rate: f32, min: f32, max: f32) -> Option<f32> {
    if level(samples) < MIN_LEVEL {
        return None;
    }
    let max_tau = ((sample_rate / min) as usize).min(samples.len() / 2);
    let min_tau = ((sample_rate / max) as usize).max(2);
    if min_tau >= max_tau {
        return None;
    }
    let window = samples.len() - max_tau;
    let mut diff = vec![0.0f32; max_tau + 2];
    for tau in 1..=max_tau {
        diff[tau] = samples[..window]
            .iter()
            .zip(&samples[tau..])
            .map(|(a, b)| (a - b) * (a - b))
            .sum();
    }
    diff[0] = 1.0;
    let mut running = 0.0;
    for (tau, d) in diff.iter_mut().enumerate().take(max_tau + 1).skip(1) {
        running += *d;
        *d = if running == 0.0 {
            1.0
        } else {
            *d * tau as f32 / running
        };
    }
    let mut tau = min_tau;
    while tau <= max_tau && diff[tau] >= YIN_THRESHOLD {
        tau += 1;
    }
    if tau > max_tau {
        return None;
    }
    while tau < max_tau && diff[tau + 1] < diff[tau] {
        tau += 1;
    }
    let mut better = tau as f32;
    if tau > 1 && tau < max_tau {
        let bend = diff[tau - 1] + diff[tau + 1] - 2.0 * diff[tau];
        if bend != 0.0 {
            better += (diff[tau - 1] - diff[tau + 1]) / (2.0 * bend);
        }
    }
    Some(sample_rate / better)
}

/// Steadies single-note readings (fractional MIDI): the median of the last few that agree.
/// A jump of more than half a semitone starts over, so a new string shows at once.
#[derive(Debug, Default)]
pub struct PitchSmoother {
    history: Vec<f32>,
}

impl PitchSmoother {
    const KEEP: usize = 5;

    pub fn push(&mut self, midi: f32) -> Option<f32> {
        if !self.history.is_empty() && (midi - median(&self.history)).abs() > 0.5 {
            self.history.clear();
        }
        self.history.push(midi);
        if self.history.len() > Self::KEEP {
            self.history.remove(0);
        }
        // One reading alone is often the attack of the note: wait for a second that agrees.
        (self.history.len() >= 2).then(|| median(&self.history))
    }

    pub fn reset(&mut self) {
        self.history.clear();
    }
}

/// How far from its note a string is still looked for (strings are at least 4 semitones apart).
const SEARCH_CENTS: f64 = 100.0;
/// A harmonic this close to another string's is not used.
const CLASH_CENTS: f64 = SEARCH_CENTS + 50.0;
const HARMONICS: usize = 4;
/// A string this far under the loudest (power ratio, −30 dB) is not sounding.
const PRESENT: f64 = 1e-3;
/// A string this loud against the loudest (−20 dB) is played, not ringing along.
const LOUD: f64 = 1e-2;
/// A peak must stand this far over the spectrum's median (20 dB).
const PROMINENCE: f64 = 100.0;
/// An eighth of the buffer this much louder than the quietest before it holds an attack.
const ATTACK: f32 = 1.6;
const STRUM_STRINGS: usize = 3;
const ENTER_READINGS: u32 = 3;
const LEAVE_READINGS: u32 = 3;
const FOLLOW_KEEP: usize = 3;
const JUMP_CENTS: f32 = 8.0;

/// One reading of a strum: each string's cents off its note (`None` when not sounding), and how
/// many are played loud.
#[derive(Debug, Clone, PartialEq)]
pub struct Strum {
    pub cents: Vec<Option<f32>>,
    pub loud: usize,
}

#[derive(Debug, Clone, Copy)]
struct Band {
    from: usize,
    to: usize,
    center: f64,
}

fn band_at(target: f64, bin_hz: f64) -> Band {
    let spread = 2f64.powf(SEARCH_CENTS / 1200.0);
    Band {
        from: (target / spread / bin_hz).floor() as usize,
        to: (target * spread / bin_hz).ceil() as usize,
        center: target / bin_hz,
    }
}

/// The bands found for a tuning: its strings, A4 and sample rate (bits), and the bands.
type Plan = (Vec<u8>, u32, u32, Vec<Vec<Band>>);

/// Measures the strings of a tuning in one buffer of samples. Keeps its buffers between calls.
pub struct PolyAnalyzer {
    size: usize,
    re: Vec<f64>,
    im: Vec<f64>,
    power: Vec<f64>,
    window: Vec<f64>,
    plan: Option<Plan>,
}

impl PolyAnalyzer {
    /// `samples` is the buffer length and must be a power of two; the spectrum is padded to twice.
    pub fn new(samples: usize) -> Self {
        let samples = samples.next_power_of_two().max(2);
        let size = samples * 2;
        Self {
            size,
            re: vec![0.0; size],
            im: vec![0.0; size],
            power: vec![0.0; size / 2],
            window: (0..samples)
                .map(|i| 0.5 - 0.5 * (TAU * i as f64 / (samples - 1) as f64).cos())
                .collect(),
            plan: None,
        }
    }

    /// Each string's distance from its note in cents (under zero is flat), or `None` when it is
    /// not sounding. `strings` are the open strings as MIDI numbers.
    pub fn measure(
        &mut self,
        samples: &[f32],
        sample_rate: f32,
        strings: &[u8],
        reference: f32,
    ) -> Strum {
        if has_attack(samples) {
            return Strum {
                cents: vec![None; strings.len()],
                loud: 0,
            };
        }
        self.spectrum(samples);
        let bands = self.bands_for(strings, reference, sample_rate);
        let floor = self.floor(&bands);
        let found: Vec<Option<(f64, f64)>> = bands
            .iter()
            .map(|options| {
                options
                    .iter()
                    .filter_map(|band| self.peak(band, floor))
                    .max_by(|a, b| a.1.total_cmp(&b.1))
            })
            .collect();
        let loudest = found.iter().flatten().map(|p| p.1).fold(0.0, f64::max);
        Strum {
            cents: found
                .iter()
                .map(|p| p.filter(|p| p.1 >= loudest * PRESENT).map(|p| p.0 as f32))
                .collect(),
            loud: found
                .iter()
                .flatten()
                .filter(|p| p.1 >= loudest * LOUD)
                .count(),
        }
    }

    /// The power spectrum of the windowed samples, padded with silence (iterative radix-2 FFT).
    fn spectrum(&mut self, samples: &[f32]) {
        let size = self.size;
        self.re.fill(0.0);
        self.im.fill(0.0);
        let count = samples.len().min(self.window.len());
        let tail = &samples[samples.len() - count..];
        let bits = size.trailing_zeros();
        for (i, (s, w)) in tail.iter().zip(&self.window).enumerate() {
            let rev = i.reverse_bits() >> (usize::BITS - bits);
            self.re[rev] = f64::from(*s) * w;
        }
        let mut length = 2;
        while length <= size {
            let half = length / 2;
            for start in (0..size).step_by(length) {
                for k in 0..half {
                    let angle = -TAU * k as f64 / length as f64;
                    let (wi, wr) = angle.sin_cos();
                    let (a, b) = (start + k, start + k + half);
                    let tr = self.re[b] * wr - self.im[b] * wi;
                    let ti = self.re[b] * wi + self.im[b] * wr;
                    self.re[b] = self.re[a] - tr;
                    self.im[b] = self.im[a] - ti;
                    self.re[a] += tr;
                    self.im[a] += ti;
                }
            }
            length <<= 1;
        }
        for (p, (r, i)) in self.power.iter_mut().zip(self.re.iter().zip(&self.im)) {
            *p = r * r + i * i;
        }
    }

    /// The median power over every band's span: the partials of a strum are a few narrow peaks.
    fn floor(&self, bands: &[Vec<Band>]) -> f64 {
        let all: Vec<&Band> = bands.iter().flatten().collect();
        let from = all.iter().map(|b| b.from).min().unwrap_or(0);
        let to = all.iter().map(|b| b.to).max().unwrap_or(0);
        let Some(span) = self.power.get(from..=to.min(self.power.len() - 1)) else {
            return f64::INFINITY;
        };
        let mut sorted = span.to_vec();
        sorted.sort_by(f64::total_cmp);
        sorted
            .get(sorted.len() / 2)
            .copied()
            .unwrap_or(f64::INFINITY)
    }

    /// The highest peak inside the band as (cents from its target, power).
    fn peak(&self, band: &Band, floor: f64) -> Option<(f64, f64)> {
        let to = band.to.min(self.power.len() - 1);
        let top = (band.from..=to).max_by(|&a, &b| self.power[a].total_cmp(&self.power[b]))?;
        // A peak on the edge of the window belongs to something outside it.
        if top <= band.from || top >= to || self.power[top] < floor * PROMINENCE {
            return None;
        }
        let [a, b, c] = [top - 1, top, top + 1].map(|i| (self.power[i] + 1e-30).ln());
        let bend = a - 2.0 * b + c;
        let shift = if bend < 0.0 {
            0.5 * (a - c) / bend
        } else {
            0.0
        };
        Some((
            1200.0 * ((top as f64 + shift) / band.center).log2(),
            self.power[top],
        ))
    }

    /// Which harmonics measure each string and where they sit; kept while the tuning stays.
    fn bands_for(&mut self, strings: &[u8], reference: f32, sample_rate: f32) -> Vec<Vec<Band>> {
        let key = (strings.to_vec(), reference.to_bits(), sample_rate.to_bits());
        if let Some((s, r, sr, bands)) = &self.plan
            && (s, *r, *sr) == (&key.0, key.1, key.2)
        {
            return bands.clone();
        }
        let hz: Vec<f64> = strings
            .iter()
            .map(|&m| f64::from(frequency_of(f32::from(m), reference)))
            .collect();
        let bin_hz = f64::from(sample_rate) / self.size as f64;
        let nyquist = self.power.len() - 2;
        let bands: Vec<Vec<Band>> = hz
            .iter()
            .enumerate()
            .map(|(string, &own)| {
                let mut options = Vec::new();
                for harmonic in 1..=HARMONICS {
                    let target = own * harmonic as f64;
                    let clashes = hz.iter().enumerate().any(|(i, &other)| {
                        i != string
                            && (1..=HARMONICS).any(|k| {
                                (1200.0 * (other * k as f64 / target).log2()).abs() < CLASH_CENTS
                            })
                    });
                    if clashes {
                        continue;
                    }
                    let band = band_at(target, bin_hz);
                    if band.to >= nyquist {
                        break;
                    }
                    options.push(band);
                }
                // A string an octave over another (the D of drop D) shares every harmonic.
                if options.is_empty() {
                    options.push(band_at(own, bin_hz));
                }
                options
            })
            .collect();
        self.plan = Some((key.0, key.1, key.2, bands.clone()));
        bands
    }
}

fn has_attack(samples: &[f32]) -> bool {
    let part = samples.len() >> 3;
    if part == 0 {
        return false;
    }
    let mut quietest = f32::INFINITY;
    for chunk in samples.chunks_exact(part) {
        let rms = level(chunk);
        if rms > quietest * ATTACK {
            return true;
        }
        quietest = quietest.min(rms);
    }
    false
}

#[derive(Debug, Default, Clone)]
struct StringTrack {
    history: Vec<f32>,
    jump: Option<f32>,
}

impl StringTrack {
    fn follow(&mut self, value: f32) {
        if !self.history.is_empty() && (value - median(&self.history)).abs() > JUMP_CENTS {
            // A string retuned by more than a few cents starts over once a second reading agrees.
            let confirmed = self.jump.is_some_and(|j| (value - j).abs() <= JUMP_CENTS);
            self.jump = if confirmed { None } else { Some(value) };
            if !confirmed {
                return;
            }
            self.history.clear();
        }
        self.jump = None;
        self.history.push(value);
        if self.history.len() > FOLLOW_KEEP {
            self.history.remove(0);
        }
    }
}

/// Steadies the readings of a strum string by string and decides when one takes the screen: it
/// starts after a few readings in a row with three strings played loud, and ends after a few
/// single notes in a row or `hold` seconds without a strum.
#[derive(Debug)]
pub struct StrumTracker {
    tracks: Vec<StringTrack>,
    active: bool,
    entering: u32,
    singles: u32,
    last_strum: f32,
    hold: f32,
}

impl StrumTracker {
    pub fn new(hold: f32) -> Self {
        Self {
            tracks: Vec::new(),
            active: false,
            entering: 0,
            singles: 0,
            last_strum: f32::NEG_INFINITY,
            hold,
        }
    }

    /// The steadied cents of each string while a strum is on screen, or `None` when it is not.
    /// `heard` is `None` when the buffer held one clear note: a single string. `now` is seconds.
    pub fn push(&mut self, heard: Option<&Strum>, now: f32) -> Option<Vec<Option<f32>>> {
        self.singles = if heard.is_some() { 0 } else { self.singles + 1 };
        if let Some(h) = heard {
            if self.tracks.len() != h.cents.len() {
                self.tracks = vec![StringTrack::default(); h.cents.len()];
            }
            for (track, value) in self.tracks.iter_mut().zip(&h.cents) {
                if let Some(v) = value {
                    track.follow(*v);
                }
            }
        }
        if !self.active {
            self.entering = if heard.is_some_and(|h| h.loud >= STRUM_STRINGS) {
                self.entering + 1
            } else {
                0
            };
            if self.entering < ENTER_READINGS {
                if self.entering == 0 {
                    self.tracks.clear();
                }
                return None;
            }
            self.active = true;
        }
        let sounding = heard.map_or(0, |h| h.cents.iter().flatten().count());
        if sounding >= STRUM_STRINGS {
            self.last_strum = now;
        } else if self.singles >= LEAVE_READINGS || now - self.last_strum > self.hold {
            self.reset();
            return None;
        }
        Some(
            self.tracks
                .iter()
                .map(|t| (!t.history.is_empty()).then(|| median(&t.history)))
                .collect(),
        )
    }

    pub fn reset(&mut self) {
        *self = Self::new(self.hold);
    }
}

/// What the tuner shows after each reading.
#[derive(Debug, Clone, PartialEq)]
pub enum Reading {
    /// Nothing clear is sounding.
    Silent,
    /// One string: the nearest open string, and how far the sound is from it in cents.
    Single { string: usize, cents: f32 },
    /// A strum: cents off each string, `None` for a string not heard.
    Strum(Vec<Option<f32>>),
}

/// Turns the latest input samples into a [`Reading`], keeping the smoothing between calls.
pub struct Tuner {
    /// Read a whole strum as well as single notes. Off: it did not hold up with a real guitar
    /// (DBR-191 follow-up), so the tuner reads one string at a time.
    pub strum: bool,
    poly: PolyAnalyzer,
    smoother: PitchSmoother,
    strums: StrumTracker,
    last_single: Option<(f32, f32)>,
    /// A note that stops keeps its reading this many seconds, so the needle does not blink.
    hold: f32,
}

impl Default for Tuner {
    fn default() -> Self {
        Self {
            strum: false,
            poly: PolyAnalyzer::new(STRUM_SAMPLES),
            smoother: PitchSmoother::default(),
            strums: StrumTracker::new(0.7),
            last_single: None,
            hold: 0.9,
        }
    }
}

impl Tuner {
    pub fn reset(&mut self) {
        self.smoother.reset();
        self.strums.reset();
        self.last_single = None;
    }

    /// `samples` is the latest [`STRUM_SAMPLES`] of the input (fewer are zero-padded by the
    /// caller); `strings` are the open strings in MIDI numbers, lowest first; `now` is seconds.
    pub fn read(
        &mut self,
        samples: &[f32],
        sample_rate: f32,
        strings: &[u8],
        reference: f32,
        now: f32,
    ) -> Reading {
        let low = strings.iter().min().copied().unwrap_or(40);
        let high = strings.iter().max().copied().unwrap_or(64);
        let (min, max) = (
            frequency_of(f32::from(low) - 5.0, reference),
            frequency_of(f32::from(high) + 12.0, reference),
        );
        let recent = &samples[samples.len().saturating_sub(PITCH_SAMPLES)..];
        let pitch = detect_pitch(recent, sample_rate, min, max);
        // One clear note is a single string; no clear note may be every string at once.
        if self.strum {
            let heard = pitch
                .is_none()
                .then(|| self.poly.measure(samples, sample_rate, strings, reference));
            if let Some(cents) = self.strums.push(heard.as_ref(), now) {
                return Reading::Strum(cents);
            }
        }
        if let Some(frequency) = pitch
            && let Some(steady) = self.smoother.push(midi_of(frequency, reference))
        {
            self.last_single = Some((steady, now));
        } else if pitch.is_none() && self.last_single.is_some_and(|(_, t)| now - t > self.hold) {
            self.smoother.reset();
            self.last_single = None;
        }
        match self.last_single {
            Some((midi, _)) => {
                let string = strings
                    .iter()
                    .enumerate()
                    .min_by(|a, b| {
                        (midi - f32::from(*a.1))
                            .abs()
                            .total_cmp(&(midi - f32::from(*b.1)).abs())
                    })
                    .map_or(0, |(i, _)| i);
                let target = strings.get(string).copied().map_or(midi, f32::from);
                Reading::Single {
                    string,
                    cents: (midi - target) * 100.0,
                }
            }
            None => Reading::Silent,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f32 = 48_000.0;

    /// A plucked-string stand-in: a fundamental with decaying-free harmonics.
    fn string(hz: f32, cents: f32, seconds: f32) -> Vec<f32> {
        let f = f64::from(hz) * 2f64.powf(f64::from(cents) / 1200.0);
        (0..(RATE * seconds) as usize)
            .map(|i| {
                let t = i as f64 / f64::from(RATE);
                (1..=4)
                    .map(|h| (TAU * f * h as f64 * t).sin() / h as f64)
                    .sum::<f64>() as f32
                    * 0.2
            })
            .collect()
    }

    #[test]
    fn single_note_is_found_within_a_cent() {
        let samples = string(110.0, 0.0, 0.2);
        let hz = detect_pitch(&samples, RATE, 60.0, 400.0).unwrap_or(0.0);
        assert!((midi_of(hz, 440.0) - 45.0).abs() < 0.01, "{hz}");
    }

    #[test]
    fn silence_is_no_note() {
        assert_eq!(detect_pitch(&vec![0.0; 4096], RATE, 60.0, 400.0), None);
    }

    #[test]
    fn strum_reads_each_string_off_by_its_own_amount() {
        let tuning = TUNINGS[0].strings;
        let offsets = [10.0, -15.0, 0.0, 20.0, -8.0, 5.0];
        let mut mix = vec![0.0f32; STRUM_SAMPLES];
        for (m, off) in tuning.iter().zip(offsets) {
            let wave = string(frequency_of(f32::from(*m), 440.0), off, 0.5);
            for (out, s) in mix.iter_mut().zip(&wave[wave.len() - STRUM_SAMPLES..]) {
                *out += s;
            }
        }
        let strum = PolyAnalyzer::new(STRUM_SAMPLES).measure(&mix, RATE, &tuning, 440.0);
        assert_eq!(strum.cents.len(), 6);
        for (got, want) in strum.cents.iter().zip(offsets) {
            let got = got.unwrap_or(f32::NAN);
            assert!((got - want).abs() < 3.0, "{got} vs {want}");
        }
    }

    #[test]
    fn tuner_names_the_nearest_string_of_a_single_note() {
        let mut tuner = Tuner::default();
        let wave = string(frequency_of(50.0, 440.0), -12.0, 0.5);
        let latest = &wave[wave.len() - STRUM_SAMPLES..];
        let mut last = Reading::Silent;
        for step in 0..3 {
            last = tuner.read(latest, RATE, &TUNINGS[0].strings, 440.0, step as f32 * 0.06);
        }
        let Reading::Single { string, cents } = last else {
            panic!("{last:?}");
        };
        assert_eq!(string, 2);
        assert!((cents + 12.0).abs() < 2.0, "{cents}");
    }

    #[test]
    fn a_strum_reads_as_no_single_note_unless_strum_is_on() {
        let tuning = TUNINGS[0].strings;
        let mut mix = vec![0.0f32; STRUM_SAMPLES];
        for m in tuning {
            let wave = string(frequency_of(f32::from(m), 440.0), 0.0, 0.5);
            for (out, s) in mix.iter_mut().zip(&wave[wave.len() - STRUM_SAMPLES..]) {
                *out += s;
            }
        }
        let mut tuner = Tuner::default();
        for step in 0..5 {
            let r = tuner.read(&mix, RATE, &tuning, 440.0, step as f32 * 0.06);
            assert!(!matches!(r, Reading::Strum(_)));
        }
    }

    #[test]
    fn note_names() {
        assert_eq!(note_name(40), "E2");
        assert_eq!(note_name(61), "C#4");
    }
}
