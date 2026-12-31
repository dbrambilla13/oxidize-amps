//! `benchmark-effects`: the votes of [`crate::benchmark`] for each pedal and effect, on fewer
//! measures (`docs/CALIBRATION.md`, "The effects benchmark"). The worst case makes every vote.

use std::f64::consts::{SQRT_2, TAU};
use std::path::{Path, PathBuf};

use amp_core::{
    Delay, DelayControls, DelayKind, EqControls, GraphicEq, Modulation, ModulationControls,
    ModulationKind, NamControls, OverdriveControls, OverdriveKind, Oversampling, Pedal, Reverb,
    ReverbControls, ReverbKind, ToneEq, ToneEqControls,
};
use anyhow::{Context, Result, anyhow, bail};

use crate::bench;
use crate::benchmark::{self, Heads, Row, Votes, against_original, parallel, vote};
use crate::fit_set::Measure;
use crate::probe::{self, Profile};
use crate::stray::{self, Effect};

const HEADS: Heads = ["tone", "dist", "dyn", "facts", "alias", "cpu"];
const RATE: f32 = probe::RATE as f32;
const SR: f64 = RATE as f64;

/// A pedal's capture and the knobs it was made with.
pub struct Capture {
    name: String,
    file: PathBuf,
    controls: OverdriveControls,
}

/// Lines of `type knob=value … : file.nam`; `#` starts a comment.
pub fn parse(
    text: &str,
    dir: &Path,
    kind: impl Fn(&str) -> Option<OverdriveKind>,
) -> Result<Vec<Capture>> {
    let mut captures = Vec::new();
    for line in text.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (settings, file) = line
            .split_once(" : ")
            .with_context(|| format!("no ` : file` in: {line}"))?;
        let mut words = settings.split_whitespace();
        let name = words.next().unwrap_or_default();
        let mut controls = OverdriveControls {
            on: true,
            kind: kind(name).with_context(|| format!("unknown pedal {name}"))?,
            ..OverdriveControls::default()
        };
        for word in words {
            let (knob, value) = word
                .split_once('=')
                .with_context(|| format!("not knob=value: {word}"))?;
            let value = value.parse().with_context(|| format!("in: {line}"))?;
            match knob {
                "drive" => controls.drive = value,
                "tone" => controls.tone = value,
                "bass" => controls.bass = value,
                "level" => controls.level = value,
                _ => bail!("unknown knob {knob}"),
            }
        }
        captures.push(Capture {
            name: settings.to_string(),
            file: dir.join(file.trim()),
            controls,
        });
    }
    Ok(captures)
}

fn run_through(mut process: impl FnMut(&mut [f32]), mut x: Vec<f32>) -> Vec<f32> {
    x.chunks_mut(128).for_each(&mut process);
    x
}

/// Tone, distortion and dynamics votes of our pedal against one capture.
fn against_capture(c: &Capture) -> Result<[f64; 3]> {
    use amp_ir::Unit;
    let (mut nam, _) = amp_ir::nam::load(&c.file, probe::RATE)
        .map_err(|e| anyhow!("{}: {e}", c.file.display()))?;
    nam.set_controls(NamControls::default(), 0.0, 0.0);
    nam.reset();
    let theirs = Profile::analyse(&run_through(|b| nam.process(b), probe::signal()))?;
    let mut pedal = Pedal::new(RATE);
    pedal.set_controls(c.controls, 0.0);
    pedal.reset();
    let ours = Profile::analyse(&run_through(|b| pedal.process(b), probe::signal()))?;
    Ok(against_original(&Measure {
        probe: ours.distance(&theirs),
        di: None,
    }))
}

/// One published number against ours. `off` is 1 at the vote of 50.
struct Fact {
    what: &'static str,
    ours: f64,
    theirs: f64,
    off: f64,
}

/// 50 is 3 dB off, as for an amp's response.
fn decibels(what: &'static str, ours: f64, theirs: f64) -> Fact {
    let off = (ours - theirs).abs() / 3.0;
    Fact {
        what,
        ours,
        theirs,
        off,
    }
}

/// 50 is `factor` times longer or shorter.
fn times(what: &'static str, ours: f64, theirs: f64, factor: f64) -> Fact {
    let off = (ours / theirs).ln().abs() / factor.ln();
    Fact {
        what,
        ours,
        theirs,
        off,
    }
}

/// Two units of the same analogue pedal can differ by this much in a time constant (our estimate,
/// from electrolytic capacitors of ±20 %).
const PARTS: f64 = 1.5;

fn sine(hz: f64, peak: f64, seconds: f64) -> Vec<f32> {
    (0..(SR * seconds) as usize)
        .map(|i| (peak * (TAU * hz * i as f64 / SR).sin()) as f32)
        .collect()
}

/// Amplitude and phase (turns) of `hz` in `x`, which starts at sample `at` of its signal.
fn tone(x: &[f32], at: usize, hz: f64) -> (f64, f64) {
    let (mut re, mut im) = (0.0, 0.0);
    for (i, v) in x.iter().enumerate() {
        let (s, c) = (TAU * hz * (at + i) as f64 / SR).sin_cos();
        re += f64::from(*v) * s;
        im += f64::from(*v) * c;
    }
    (2.0 * re.hypot(im) / x.len() as f64, im.atan2(re) / TAU)
}

/// Gain at `hz`, in dB, once settled.
fn gain_db(mut effect: Effect, hz: f64, peak: f64) -> f64 {
    let y = run_through(&mut effect, sine(hz, peak, 0.5));
    let half = y.len() / 2;
    20.0 * (tone(&y[half..], half, hz).0 / peak).log10()
}

/// Mean distance in dB between the gains of an effect and `target` over `bands`.
fn response_off(new: impl Fn() -> Effect, bands: &[f64], target: impl Fn(f64) -> f64) -> f64 {
    let off = |hz: &f64| (gain_db(new(), *hz, 0.05) - target(*hz)).abs();
    bands.iter().map(off).sum::<f64>() / bands.len() as f64
}

fn modulation(controls: ModulationControls) -> Effect {
    let mut m = Modulation::new(RATE);
    m.set_controls(ModulationControls {
        on: true,
        ..controls
    });
    m.reset();
    Box::new(move |b| m.process(b))
}

/// The Boss CE-2's delayed voice: two third-order low-passes around the chip, 6.6 and 6.9 kHz
/// (ElectroSmash), here as Butterworth ones.
fn chorus() -> Vec<Fact> {
    const BANDS: [f64; 8] = [1e3, 2e3, 3e3, 4e3, 5e3, 6e3, 7e3, 8e3];
    let new = || {
        modulation(ModulationControls {
            kind: ModulationKind::Chorus,
            depth: 0.0,
            mix: 1.0,
            ..Default::default()
        })
    };
    let flat = gain_db(new(), 300.0, 0.05);
    let low_pass = |hz: f64, at: f64| -10.0 * (1.0 + (hz / at).powi(6)).log10();
    let off = response_off(new, &BANDS, |hz| {
        flat + low_pass(hz, 6_600.0) + low_pass(hz, 6_900.0)
    });
    vec![decibels("voice response, dB off", off, 0.0)]
}

/// The Electric Mistress sums its delay inverted, so the comb starts from a notch: 100 Hz with the
/// sweep held at 0.8 ms, against the comb's peak.
fn flanger() -> Vec<Fact> {
    let new = || {
        modulation(ModulationControls {
            kind: ModulationKind::Flanger,
            depth: 0.0,
            tone: 0.0,
            mix: 0.5,
            switch: true,
            ..Default::default()
        })
    };
    let peak = (1..=14)
        .map(|k| gain_db(new(), 100.0 * f64::from(k), 0.05))
        .fold(f64::MIN, f64::max);
    let ours = gain_db(new(), 100.0, 0.05) - peak;
    let theirs = 20.0 * (0.5 * TAU * 100.0 * 0.8e-3).sin().log10();
    vec![decibels("100 Hz under the peak, dB", ours, theirs)]
}

/// Delay in ms, every ms, of a 1 kHz sine.
fn delays(y: &[f32]) -> Vec<f64> {
    let hop = SR as usize / 1_000;
    let (mut last, mut turns) = (0.0, 0.0);
    y.windows(4 * hop)
        .step_by(hop)
        .enumerate()
        .map(|(k, w)| {
            let phase = tone(w, k * hop, 1_000.0).1;
            let step: f64 = phase - last;
            turns += step - step.round();
            last = phase;
            -turns
        })
        .collect()
}

/// The Space Echo's motor slows down with a time constant of 1.89 s and speeds up with one of
/// 1.07 s (measured by Downing and Terjesen).
fn tape() -> Vec<Fact> {
    let lag = |from: f32, to: f32| {
        let mut d = Delay::new(RATE);
        let set = |d: &mut Delay, time_ms| {
            d.set_controls(DelayControls {
                on: true,
                kind: DelayKind::Tape,
                time_ms,
                feedback: 0.0,
                mix: 1.0,
                tone: 1.0,
            });
        };
        set(&mut d, from);
        d.reset();
        let mut x = sine(1_000.0, 0.05, 10.0);
        let (before, after) = x.split_at_mut(SR as usize);
        before.chunks_mut(128).for_each(|b| d.process(b));
        set(&mut d, to);
        after.chunks_mut(128).for_each(|b| d.process(b));
        let track = delays(&x);
        let (start, end) = (track[990], track[track.len() - 1]);
        let there = |v: &f64| (v - start) / (end - start) > 1.0 - (-1f64).exp();
        track[1_000..].iter().position(there).unwrap_or(0) as f64 / 1e3
    };
    vec![
        times("to a longer repeat, s", lag(300.0, 400.0), 1.89, PARTS),
        times("to a shorter repeat, s", lag(400.0, 300.0), 1.07, PARTS),
    ]
}

/// The makers' compression range, and release time where one states it.
fn compressor(kind: OverdriveKind, range_db: f64, release_s: Option<f64>) -> Vec<Fact> {
    const HZ: f64 = 1_000.0;
    // Volts, from inaudible to 0 dBV, the loudest a passive pickup gives: loud for the second half
    // second, soft before and after.
    let (soft, loud) = (1e-4, SQRT_2);
    let half = SR as usize / 2;
    let volts = |i: usize| if i / half == 1 { loud } else { soft };
    let mut x = sine(HZ, 1.0, 5.0);
    for (i, v) in x.iter_mut().enumerate() {
        *v *= volts(i) as f32;
    }
    let mut p = Pedal::new(RATE);
    p.set_controls(
        OverdriveControls {
            on: true,
            kind,
            drive: 1.0,
            bass: 0.0,
            ..Default::default()
        },
        0.0,
    );
    p.reset();
    let y = run_through(|b| p.process(b), x);
    // The gain every 10 ms.
    let hop = SR as usize / 100;
    let gain = |(k, c): (usize, &[f32])| tone(c, k * hop, HZ).0 / volts(k * hop);
    let gains: Vec<f64> = y.chunks(hop).enumerate().map(gain).collect();
    let (rest, held) = (gains[49], gains[99]);
    let range = 20.0 * (rest / held).log10();
    let mut facts = vec![decibels("most compression, dB", range, range_db)];
    if let Some(theirs) = release_s {
        // The first frame after the loud note still rings with it.
        let back = |g: &f64| (g - held) / (rest - held) > 1.0 - (-1f64).exp();
        let ours = 1 + gains[101..].iter().position(back).unwrap_or(gains.len());
        facts.push(times("release, s", ours as f64 / 100.0, theirs, PARTS));
    }
    facts
}

/// The tail of `kind` with Decay at 10 and Tone at 10.
fn longest_tail(kind: ReverbKind) -> Vec<f32> {
    let controls = ReverbControls {
        on: true,
        kind,
        decay: 1.0,
        tone: 1.0,
        mix: 1.0,
    };
    let mut r = Reverb::new(RATE);
    r.set_controls(controls);
    r.reset();
    let mut x = vec![0.0; (SR * f64::from(controls.rt60()) * 1.2) as usize];
    x[0] = 0.1;
    run_through(|b| r.process(b), x)
}

/// Standard deviation, in dB, of a tail's spectrum from 500 Hz to 2 kHz. When the resonances are too
/// many to be heard one by one it is 5.57 dB (Schroeder); a tail that rings has more.
fn unevenness_db(tail: &[f32]) -> f64 {
    let power = probe::power_spectrum(tail);
    let bin = |hz: f64| (hz / SR * 2.0 * (power.len() - 1) as f64) as usize;
    let db: Vec<f64> = power[bin(500.0)..bin(2_000.0)]
        .iter()
        .map(|p| 10.0 * p.log10())
        .collect();
    let mean = db.iter().sum::<f64>() / db.len() as f64;
    (db.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / db.len() as f64).sqrt()
}

/// A long-decay spring tank lasts 2.75 to 4 s (Accutronics); the RT60 around 500 Hz to 1 kHz.
fn spring() -> Vec<Fact> {
    let tail = longest_tail(ReverbKind::Spring);
    // Energy left after each 10 ms, over 16 tones of the octave.
    let energy = |c: &[f32]| {
        let tones = (0..16).map(|k| 500.0 * 2f64.powf(f64::from(k) / 16.0));
        tones.map(|hz| tone(c, 0, hz).0.powi(2)).sum()
    };
    let mut left: Vec<f64> = tail.chunks(SR as usize / 100).map(energy).collect();
    for i in (1..left.len()).rev() {
        left[i - 1] += left[i];
    }
    let at = |db: f64| {
        let there = |e: &f64| 10.0 * (e / left[0]).log10() < db;
        left.iter().position(there).unwrap_or(left.len()) as f64 / 100.0
    };
    let ours = 2.0 * (at(-35.0) - at(-5.0));
    vec![times("longest decay, s", ours, 3.4, PARTS)]
}

/// Gain of an analogue peaking or high-shelf band, from the formulas our digital ones start from.
fn analogue_db(hz: f64, at: f64, gain_db: f64, q: f64, shelf: bool) -> f64 {
    let (a, w) = (10f64.powf(gain_db / 40.0), hz / at);
    let size = |re: f64, im: f64| re.hypot(im).log10() * 20.0;
    if shelf {
        let im = a.sqrt() * w / q;
        20.0 * a.log10() + size(1.0 - a * w * w, im) - size(a - w * w, im)
    } else {
        size(1.0 - w * w, a * w / q) - size(1.0 - w * w, w / (a * q))
    }
}

const TOP: [f64; 5] = [6e3, 8e3, 10e3, 13e3, 16e3];

fn graphic_eq() -> Effect {
    let mut eq = GraphicEq::new(RATE);
    let mut gains_db = [0.0; amp_core::eq::BANDS];
    gains_db[amp_core::eq::BANDS - 1] = 12.0;
    eq.set_controls(EqControls {
        on: true,
        gains_db,
        level_db: 0.0,
    });
    eq.reset();
    Box::new(move |b| eq.process(b))
}

fn tone_eq() -> Effect {
    let mut eq = ToneEq::new(RATE);
    eq.set_controls(ToneEqControls {
        on: true,
        gains_db: [0.0, 0.0, 12.0],
        level_db: 0.0,
    });
    eq.reset();
    Box::new(move |b| eq.process(b))
}

/// An effect, its published numbers, how it runs for the CPU vote and how far its worst note is
/// under the aliasing limit.
struct Subject {
    name: String,
    facts: Box<dyn Fn() -> Vec<Fact> + Sync>,
    new: Box<dyn Fn() -> Effect + Sync>,
    margin: Option<Box<dyn Fn() -> f64 + Sync>>,
}

fn subjects() -> Vec<Subject> {
    let mut all = Vec::new();
    for kind in OverdriveKind::ALL {
        all.push(Subject {
            name: kind.display_name().into(),
            facts: Box::new(move || match kind {
                OverdriveKind::Dyna | OverdriveKind::Ross => compressor(kind, 36.0, Some(1.0)),
                OverdriveKind::Sustain => compressor(kind, 38.0, None),
                _ => vec![],
            }),
            new: Box::new(move || {
                let mut p = Pedal::new(RATE);
                p.set_controls(
                    OverdriveControls {
                        on: true,
                        kind,
                        drive: 1.0,
                        ..Default::default()
                    },
                    0.0,
                );
                p.reset();
                Box::new(move |b| p.process(b))
            }),
            margin: Some(Box::new(move || {
                let (q, limits) = stray::LIMITS[1];
                debug_assert!(q == Oversampling::Standard);
                let notes = stray::NOTES.into_iter().zip(limits);
                notes
                    .map(|(hz, limit)| limit - stray::pedal_stray_db(kind, 0.5, RATE, q, hz))
                    .fold(f64::INFINITY, f64::min)
            })),
        });
    }
    let mut effect = |name: &str,
                      new: Box<dyn Fn() -> Effect + Sync + Send>,
                      facts: Box<dyn Fn() -> Vec<Fact> + Sync>| {
        let new = std::sync::Arc::new(new);
        let again = new.clone();
        all.push(Subject {
            name: name.into(),
            facts,
            new: Box::new(move || new()),
            margin: Some(Box::new(move || {
                stray::NOTES[1..]
                    .iter()
                    .map(|&hz| stray::EFFECTS - stray::effect_stray_db(again(), RATE, hz))
                    .fold(f64::INFINITY, f64::min)
            })),
        });
    };
    for kind in ModulationKind::ALL {
        effect(
            kind.display_name(),
            Box::new(move || stray::modulation(kind, RATE)),
            Box::new(move || match kind {
                ModulationKind::Chorus => chorus(),
                ModulationKind::Flanger => flanger(),
                _ => vec![],
            }),
        );
    }
    for kind in DelayKind::ALL {
        effect(
            &format!("Delay {}", kind.display_name()),
            Box::new(move || stray::delay(kind, RATE)),
            Box::new(move || match kind {
                DelayKind::Tape => tape(),
                _ => vec![],
            }),
        );
    }
    for kind in ReverbKind::ALL {
        effect(
            &format!("Reverb {}", kind.display_name()),
            Box::new(move || stray::reverb(kind, RATE)),
            Box::new(move || match kind {
                ReverbKind::Spring => spring(),
                _ => {
                    let ours = unevenness_db(&longest_tail(kind));
                    vec![decibels("tail unevenness, dB", ours, 5.57)]
                }
            }),
        );
    }
    for (name, new, at, q, shelf) in [
        (
            "Graphic EQ",
            graphic_eq as fn() -> Effect,
            6_400.0,
            1.4,
            false,
        ),
        ("3-Band EQ", tone_eq, 4_000.0, 0.707, true),
    ] {
        all.push(Subject {
            name: name.into(),
            facts: Box::new(move || {
                let off = response_off(new, &TOP, |hz| analogue_db(hz, at, 12.0, q, shelf));
                vec![decibels("top band response, dB off", off, 0.0)]
            }),
            new: Box::new(new),
            // Linear: it adds nothing.
            margin: None,
        });
    }
    all
}

/// Print the votes of every capture and effect. `di` is the guitar for the CPU.
pub fn run(
    captures: &[Capture],
    di: &[f32],
    rate: u32,
    save: Option<&Path>,
    baseline: Option<&Path>,
) -> Result<()> {
    let old = benchmark::read_baseline(baseline)?;
    let against = parallel(captures, against_capture)
        .into_iter()
        .collect::<Result<Vec<_>>>()?;
    let subjects = subjects();
    let own = parallel(&subjects, |s| ((s.facts)(), s.margin.as_ref().map(|m| m())));

    let mut rows: Vec<Row> = captures
        .iter()
        .zip(&against)
        .map(|(c, votes)| Row {
            name: c.name.clone(),
            votes: [
                Some(votes[0]),
                Some(votes[1]),
                Some(votes[2]),
                None,
                None,
                None,
            ],
        })
        .collect();
    println!(
        "{:<40}{:>8}{:>11}{:>7}",
        "published numbers", "ours", "original", "vote"
    );
    // The timing runs alone, or the other threads would slow it down.
    for (s, (facts, margin)) in subjects.iter().zip(own) {
        for f in &facts {
            let what = format!("{}: {}", s.name, f.what);
            println!(
                "{what:<40}{:>8.3}{:>11.3}{:>7.1}",
                f.ours,
                f.theirs,
                vote(&[Some(f.off)])
            );
        }
        let its = captures.iter().zip(&against);
        let its = its.filter(|(c, _)| c.controls.kind.display_name() == s.name);
        let original = its
            .map(|(_, v)| *v)
            .reduce(|a, b| std::array::from_fn(|i| a[i].min(b[i])));
        let [_, _, cpu] = benchmark::in_itself(0.0, 0.0, bench::worst_percent_of(&s.new, di, rate));
        let votes: Votes = [
            original.map(|v| v[0]),
            original.map(|v| v[1]),
            original.map(|v| v[2]),
            facts.iter().map(|f| vote(&[Some(f.off)])).reduce(f64::min),
            margin.map(|db| benchmark::in_itself(db, 0.0, 0.0)[0]),
            Some(cpu),
        ];
        rows.push(Row {
            name: s.name.clone(),
            votes,
        });
    }
    println!();
    benchmark::report(&HEADS, &rows, save, old.as_deref())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_gives_the_pedal_and_its_knobs() {
        let kind = |name: &str| (name == "yellow").then_some(OverdriveKind::Yellow);
        let read = |text| parse(text, Path::new("nam"), kind);
        let c = &read("# comment\n\nyellow drive=0.8 tone=0.35 : sd 1/a b.nam").unwrap()[0];
        assert_eq!(
            (c.controls.drive, c.controls.tone, c.controls.bass),
            (0.8, 0.35, 0.5)
        );
        assert_eq!(c.file, Path::new("nam/sd 1/a b.nam"));
        for wrong in ["red : a.nam", "yellow a.nam", "yellow gain=1 : a.nam"] {
            assert!(read(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn the_measures_read_what_is_there() {
        let half = |b: &mut [f32]| b.iter_mut().for_each(|v| *v *= 0.5);
        assert!((gain_db(Box::new(half), 1_000.0, 0.1) + 6.02).abs() < 0.01);
        let late = [vec![0.0; 24], sine(1_000.0, 0.1, 0.1)].concat();
        assert!((delays(&late).last().unwrap() - 0.5).abs() < 0.01);
        assert!((analogue_db(4e3, 4e3, 12.0, 0.7, true) - 6.0).abs() < 0.01);
        assert!((analogue_db(6.4e3, 6.4e3, 12.0, 1.4, false) - 12.0).abs() < 0.01);
        // Noise is the evenest tail there is.
        let mut seed = 1u32;
        let noise: Vec<f32> = (0..1 << 16)
            .map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (seed >> 8) as f32 / (1 << 24) as f32 - 0.5
            })
            .collect();
        assert!((unevenness_db(&noise) - 5.57).abs() < 0.3);
        assert_eq!(vote(&[Some(times("", 1.5, 1.0, PARTS).off)]).round(), 50.0);
    }
}
