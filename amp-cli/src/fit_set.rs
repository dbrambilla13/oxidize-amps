//! Fit one archetype to several references at once: every capture of the same amp, each with
//! its own knob settings, sharing the circuit values. A circuit value that helps one capture
//! and hurts the others is no fit of the amp, only of that capture.
//!
//! The captures are listed in a manifest, one per line:
//!
//! ```text
//! # A JCM800 2203 at three Gain settings.
//! archetype lead
//! speaker-load off
//! free drive mismatch
//! capture g1  jcm800/G1.probe.wav  gain=1  master=6 input=-1.5 free=input
//! capture g5  jcm800/G5.probe.wav  gain=5  master=6 input=-1.5 free=input
//! capture g10 jcm800/G10.probe.wav gain=10 master=6 input=-1.5 free=input
//! ```
//!
//! `free` on its own line lists the circuit values the captures share; `free=` on a capture
//! lists what that capture moves alone (its input, a knob whose position is not known). Paths
//! are relative to the manifest. Every capture is the reference's render of `probe`'s signal.
//!
//! A `di <guitar.wav>` line adds a guitar phrase: each capture with `di-ref=<its render>` is
//! then also scored on it (timbre, envelopes, crest factor, as `amp-cli fit` does).
//!
//! The score is the worst capture's distance plus 0.3 times the mean: the fit cannot buy a
//! better average by giving up one capture. A move of one capture's own value renders only that
//! capture again, so per-capture inputs cost little.

use std::fmt::Write as _;
use std::path::Path;

use amp_core::{Archetype, Bright, Chain, Channel, Factor};
use anyhow::{Context, Result, bail};

use crate::fit::{Param, Phrase, Setup, Values, render};
use crate::probe::{self, Profile};
use crate::spectral::{self, Detail};

/// How much the mean counts next to the worst capture.
const MEAN_WEIGHT: f64 = 0.3;
/// The search stops once every step is this fraction of its first step.
const FINEST: f64 = 1.0 / 8.0;

pub struct Capture {
    pub name: String,
    pub reference: Profile,
    /// The reference's render of the manifest's DI, if it has one.
    pub phrase: Option<Phrase>,
    /// The same render's samples, for [`spectral::compare`].
    pub di_ref: Option<Vec<f32>>,
    pub values: Values,
    /// What this capture moves alone.
    pub free: Vec<Param>,
}

pub struct Set {
    pub setup: Setup,
    /// Circuit values every capture shares.
    pub shared: Vec<Param>,
    pub captures: Vec<Capture>,
    /// The guitar phrase (at its rate) that the captures' `di-ref`s are renders of.
    pub di: Option<(Vec<f32>, u32)>,
}

/// Read a manifest. `archetype` turns a name into an archetype; `read` loads a reference
/// recording (mono, with its sample rate).
pub fn parse(
    text: &str,
    dir: &Path,
    archetype: impl Fn(&str) -> Option<Archetype>,
    read: impl Fn(&Path) -> Result<(Vec<f32>, u32)>,
) -> Result<Set> {
    let mut found: Option<Archetype> = None;
    let (mut speaker_load, mut jumped) = (true, false);
    let mut vintage = false;
    let (mut bright, mut structure, mut boost) = (Bright::Off, false, false);
    let mut channel = Channel::Main;
    let mut shared = Vec::new();
    let mut lines = Vec::new();
    let mut di = None;
    for (number, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap_or("").trim();
        let mut words = line.split_whitespace();
        let Some(key) = words.next() else { continue };
        let at = || format!("line {}", number + 1);
        match key {
            "archetype" => {
                let name = words
                    .next()
                    .with_context(|| format!("{}: archetype what?", at()))?;
                found = Some(
                    archetype(name)
                        .with_context(|| format!("{}: unknown archetype {name}", at()))?,
                );
            }
            "speaker-load" => speaker_load = words.next() != Some("off"),
            "jumped" => jumped = true,
            "vintage" => vintage = true,
            "structure" => structure = true,
            "boost" => boost = true,
            "bright" => {
                bright = match words.next() {
                    Some("mild") => Bright::Mild,
                    Some("full") => Bright::Full,
                    _ => bail!("{}: bright mild or full", at()),
                }
            }
            "channel" => {
                channel = match words.next() {
                    Some("second") => Channel::Second,
                    Some("second-clean") => Channel::SecondClean,
                    Some("third") => Channel::Third,
                    _ => bail!("{}: channel second, second-clean or third", at()),
                }
            }
            "free" => {
                for name in words {
                    let p = param(name).with_context(at)?;
                    if p.is_control() {
                        bail!(
                            "{}: {name} is per capture: put it in free= on each capture",
                            at()
                        );
                    }
                    shared.push(p);
                }
            }
            "di" => {
                let path = words
                    .next()
                    .with_context(|| format!("{}: di what?", at()))?;
                di = Some(read(&dir.join(path))?);
            }
            "capture" => lines.push((number + 1, words.map(str::to_string).collect::<Vec<_>>())),
            other => bail!("{}: unknown keyword {other}", at()),
        }
    }
    let archetype = found.context("the manifest needs an archetype line")?;
    if lines.is_empty() {
        bail!("the manifest has no capture lines");
    }
    let setup = Setup {
        archetype,
        channel,
        jumped,
        vintage,
        bright,
        structure,
        boost,
        speaker_load,
        oversampling: Factor::X2,
    };
    let mut captures = Vec::new();
    for (number, words) in lines {
        let at = || format!("line {number}");
        let [name, path, settings @ ..] = words.as_slice() else {
            bail!("{}: capture <name> <reference.wav> [knob=value ...]", at());
        };
        let path = dir.join(path);
        let (x, rate) = read(&path)?;
        if rate != probe::RATE {
            bail!("{}: {} is at {rate} Hz, not 48 kHz", at(), path.display());
        }
        let reference = Profile::analyse(&x).with_context(|| path.display().to_string())?;
        let mut values = Values::defaults(archetype, channel);
        let mut free = Vec::new();
        let mut phrase = None;
        let mut di_ref = None;
        for setting in settings {
            let (key, value) = setting
                .split_once('=')
                .with_context(|| format!("{}: {setting} is not key=value", at()))?;
            if key == "free" {
                for n in value.split(',') {
                    free.push(param(n).with_context(at)?);
                }
                continue;
            }
            if key == "di-ref" {
                let (d, rate) = di
                    .as_ref()
                    .with_context(|| format!("{}: di-ref needs a di line before it", at()))?;
                let (theirs, their_rate) = read(&dir.join(value))?;
                if their_rate != *rate {
                    bail!(
                        "{}: {value} is at {their_rate} Hz, the DI at {rate} Hz",
                        at()
                    );
                }
                let n = theirs.len().min(d.len());
                phrase = Some(Phrase::analyse(&theirs[..n], their_rate));
                di_ref = Some(theirs[..n].to_vec());
                continue;
            }
            let p = param(key).with_context(at)?;
            let v: f64 = value
                .parse()
                .with_context(|| format!("{}: {value} is not a number", at()))?;
            values.set(p, v);
        }
        captures.push(Capture {
            name: name.clone(),
            reference,
            phrase,
            di_ref,
            values,
            free,
        });
    }
    Ok(Set {
        setup,
        shared,
        captures,
        di,
    })
}

fn param(name: &str) -> Result<Param> {
    Param::parse(name.trim()).with_context(|| format!("unknown parameter {name}"))
}

/// How far one capture is, part by part.
pub struct Measure {
    pub probe: probe::Distance,
    /// Timbre, envelope and crest factor on the DI, when the capture has one.
    pub di: Option<(f64, f64, f64)>,
}

impl Measure {
    /// The probe's total (see [`probe::Distance::total`]), plus the DI's as `amp-cli fit` weighs it.
    pub fn total(&self) -> f64 {
        let di = self.di.map_or(0.0, |(timbre, envelope, crest)| {
            timbre + 0.5 * envelope + 0.1 * crest
        });
        self.probe.total() + di
    }
}

/// Measure one capture with `values`.
pub fn measure(
    setup: &Setup,
    values: &Values,
    capture: &Capture,
    di: Option<&(Vec<f32>, u32)>,
) -> Result<Measure> {
    let out = render(setup, values, &probe::signal(), probe::RATE);
    let probe = Profile::analyse(&out)?.distance(&capture.reference);
    let di = capture.phrase.as_ref().zip(di).map(|(theirs, (x, rate))| {
        let out = render(setup, values, x, *rate);
        Phrase::analyse(&out, *rate).distance(theirs)
    });
    Ok(Measure { probe, di })
}

/// The fit's score for the captures' distances: the worst plus [`MEAN_WEIGHT`] times the mean.
pub fn objective(distances: &[f64]) -> f64 {
    let worst = distances.iter().copied().fold(0.0, f64::max);
    let mean = distances.iter().sum::<f64>() / distances.len().max(1) as f64;
    worst + MEAN_WEIGHT * mean
}

/// How much worse counts than better in [`overall_change`]: a change that helps one amp and
/// hurts another by as much is a loss.
const REGRESSION_WEIGHT: f64 = 2.0;

/// The overall change of `amp-cli score` from each amp's mean distance before and after, in
/// percent (negative is better): the mean of each amp's relative change, its worsening counted
/// [`REGRESSION_WEIGHT`] times. Every amp weighs the same, so helping all of them beats helping
/// one by as much.
pub fn overall_change(amps: &[(f64, f64)]) -> f64 {
    let sum: f64 = amps
        .iter()
        .map(|&(before, after)| {
            let change = 100.0 * (after - before) / before.max(1e-9);
            if change > 0.0 {
                REGRESSION_WEIGHT * change
            } else {
                change
            }
        })
        .sum();
    sum / amps.len().max(1) as f64
}

/// One trial move: a shared value for every capture, or one capture's own value.
#[derive(Clone, Copy)]
enum Move {
    Shared(Param, f64),
    Own(usize, Param, f64),
}

impl Set {
    fn with(&self, m: Move) -> Vec<Values> {
        self.captures
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let mut v = c.values.clone();
                match m {
                    Move::Shared(p, x) => v.set(p, x),
                    Move::Own(j, p, x) if j == i => v.set(p, x),
                    Move::Own(..) => {}
                }
                v
            })
            .collect()
    }

    /// Distances of every capture as they stand, in parallel.
    pub fn distances(&self) -> Result<Vec<f64>> {
        let jobs: Vec<(usize, Values)> = self
            .captures
            .iter()
            .enumerate()
            .map(|(i, c)| (i, c.values.clone()))
            .collect();
        Ok(run(self, &jobs)?.iter().map(Measure::total).collect())
    }

    /// The second opinion of [`spectral`] for every capture that has a `di-ref`, in parallel.
    pub fn details(&self) -> Vec<Option<Detail>> {
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
        let mut out = Vec::new();
        for chunk in self.captures.chunks(threads) {
            std::thread::scope(|s| {
                let handles: Vec<_> = chunk
                    .iter()
                    .map(|c| {
                        s.spawn(move || {
                            let (reference, (x, rate)) = (c.di_ref.as_ref()?, self.di.as_ref()?);
                            let ours = render(&self.setup, &c.values, x, *rate);
                            Some(spectral::compare(reference, &ours, *rate))
                        })
                    })
                    .collect();
                out.extend(
                    handles
                        .into_iter()
                        .map(|h| h.join().expect("detail thread panicked")),
                );
            });
        }
        out
    }

    /// Coordinate search: every round tries one step up and down on every free value, keeps
    /// the best move and halves the steps when none helps. Prints its progress; returns the
    /// final distances.
    pub fn search(&mut self, rounds: usize) -> Result<Vec<f64>> {
        let mut current = self.distances()?;
        eprintln!("start: {}", self.status(&current));
        // One step per free value: the shared ones first, then each capture's own.
        let mut keys: Vec<(Option<usize>, Param)> =
            self.shared.iter().map(|&p| (None, p)).collect();
        for (i, c) in self.captures.iter().enumerate() {
            keys.extend(c.free.iter().map(|&p| (Some(i), p)));
        }
        let mut steps: Vec<f64> = keys.iter().map(|k| k.1.first_step()).collect();
        for round in 0..rounds {
            // Candidate moves, and the renders each needs (capture, values).
            let mut moves = Vec::new();
            let mut jobs = Vec::new();
            for (k, &(owner, p)) in keys.iter().enumerate() {
                let now = match owner {
                    Some(i) => self.captures[i].values.get(p),
                    None => self.captures[0].values.get(p),
                };
                for dir in [-1.0, 1.0] {
                    let m = match owner {
                        Some(i) => Move::Own(i, p, now + dir * steps[k]),
                        None => Move::Shared(p, now + dir * steps[k]),
                    };
                    let values = self.with(m);
                    let probe_capture = owner.unwrap_or(0);
                    if values[probe_capture].get(p) == now {
                        continue; // Clamped at its range.
                    }
                    let first = jobs.len();
                    for (i, v) in values.into_iter().enumerate() {
                        if owner.is_none_or(|o| o == i) {
                            jobs.push((i, v));
                        }
                    }
                    moves.push((k, m, first..jobs.len()));
                }
            }
            let results = run(self, &jobs)?;
            let best = moves
                .iter()
                .map(|(k, m, range)| {
                    let mut d = current.clone();
                    for j in range.clone() {
                        d[jobs[j].0] = results[j].total();
                    }
                    (objective(&d), *k, *m, d)
                })
                .min_by(|a, b| a.0.total_cmp(&b.0));
            match best {
                Some((score, k, m, d)) if score < objective(&current) - 1e-3 => {
                    let moved = self.with(m);
                    for (c, v) in self.captures.iter_mut().zip(moved) {
                        c.values = v;
                    }
                    current = d;
                    let (owner, p) = keys[k];
                    let who = owner.map_or("all".to_string(), |i| self.captures[i].name.clone());
                    let value = self.captures[owner.unwrap_or(0)].values.get(p);
                    eprintln!(
                        "round {round}: {} ({who}) -> {value:.3}  {}",
                        p.name(),
                        self.status(&current)
                    );
                }
                _ => {
                    let finest = keys
                        .iter()
                        .zip(&steps)
                        .all(|(k, s)| *s <= k.1.first_step() * FINEST + 1e-12);
                    if finest {
                        break;
                    }
                    for (s, k) in steps.iter_mut().zip(&keys) {
                        *s = (*s / 2.0).max(k.1.first_step() * FINEST);
                    }
                    eprintln!("round {round}: steps halved");
                }
            }
        }
        Ok(current)
    }

    /// The score and each capture's distance, on one line.
    pub fn status(&self, distances: &[f64]) -> String {
        let mut s = format!("score {:.3}:", objective(distances));
        for (c, d) in self.captures.iter().zip(distances) {
            let _ = write!(s, " {}={d:.2}", c.name);
        }
        s
    }

    /// The result: shared circuit values against the archetype's own, then each capture's
    /// settings as `amp-cli render` options.
    pub fn describe(&self) -> String {
        let chain = Chain::for_channel(self.setup.archetype, self.setup.channel);
        let mut s = String::from("shared:");
        for &p in &self.shared {
            let v = self.captures[0].values.get(p);
            let now = p.of_chain(&chain).unwrap_or(f64::NAN);
            let _ = write!(s, " {} {v:.3} (now {now:.3})", p.name());
        }
        for c in &self.captures {
            let _ = write!(s, "\n{}: {}", c.name, c.values.describe(&self.setup));
        }
        s
    }
}

/// Render and score `jobs` (capture index, values) on every core.
fn run(set: &Set, jobs: &[(usize, Values)]) -> Result<Vec<Measure>> {
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    let mut out = Vec::with_capacity(jobs.len());
    for chunk in jobs.chunks(threads) {
        let results: Vec<Result<Measure>> = std::thread::scope(|s| {
            let handles: Vec<_> = chunk
                .iter()
                .map(|(i, v)| {
                    s.spawn(move || measure(&set.setup, v, &set.captures[*i], set.di.as_ref()))
                })
                .collect();
            handles
                .into_iter()
                .map(|h| h.join().expect("fit thread panicked"))
                .collect()
        });
        for r in results {
            out.push(r?);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_worst_capture_counts_most() {
        // Better on average but worse at its worst: not a better fit.
        assert!(objective(&[5.0, 5.0, 5.0]) < objective(&[2.0, 2.0, 8.0]));
        assert!((objective(&[4.0, 6.0]) - (6.0 + 0.3 * 5.0)).abs() < 1e-12);
    }

    #[test]
    fn worse_on_one_amp_costs_more_than_better_on_another() {
        // 10 % better on one amp and 10 % worse on the other: a loss overall.
        assert!((overall_change(&[(10.0, 9.0), (10.0, 11.0)]) - 5.0).abs() < 1e-9);
        // The same 10 % gain spread over two amps beats it on one.
        assert!(
            overall_change(&[(10.0, 9.0), (10.0, 9.0)])
                < overall_change(&[(10.0, 8.0), (10.0, 10.0)]) + 1e-9
        );
    }

    #[test]
    fn a_manifest_reads_shared_and_own_values() {
        let text = "\
# two captures
archetype lead
speaker-load off
bright mild
structure
boost
free drive mismatch
capture a a.wav gain=1 master=6 input=-1.5 free=input
capture b b.wav gain=10 free=input,treble
";
        let wire = probe::signal();
        let set = parse(
            text,
            Path::new("/refs"),
            |n| (n == "lead").then_some(Archetype::BritishLead),
            |p| {
                assert!(p.starts_with("/refs"));
                Ok((wire.clone(), probe::RATE))
            },
        )
        .unwrap();
        assert_eq!(set.setup.archetype, Archetype::BritishLead);
        assert!(!set.setup.speaker_load);
        assert_eq!(set.setup.bright, Bright::Mild);
        assert!(set.setup.structure && set.setup.boost);
        assert_eq!(set.shared, vec![Param::Drive, Param::Mismatch]);
        let [a, b] = set.captures.as_slice() else {
            panic!("two captures")
        };
        assert_eq!(
            (a.values.get(Param::Gain), a.values.get(Param::Input)),
            (1.0, -1.5)
        );
        assert_eq!(a.values.get(Param::Master), 6.0);
        assert_eq!(b.values.get(Param::Gain), 10.0);
        assert_eq!(b.free, vec![Param::Input, Param::Treble]);
        // Circuit values start at the archetype's own.
        let chain = Chain::for_archetype(Archetype::BritishLead);
        assert_eq!(a.values.get(Param::Drive), chain.drive_db);
    }

    #[test]
    fn a_capture_reads_its_di_reference() {
        let read = |p: &Path| {
            let short = p.to_string_lossy().contains("di");
            Ok((
                if short {
                    vec![0.1f32; 48_000]
                } else {
                    probe::signal()
                },
                probe::RATE,
            ))
        };
        let archetype = |_: &str| Some(Archetype::BritishLead);
        let set = parse(
            "archetype lead\ndi di.wav\ncapture a a.wav di-ref=a.di.wav\ncapture b b.wav",
            Path::new("."),
            archetype,
            read,
        )
        .unwrap();
        assert_eq!(set.di.as_ref().map(|d| d.0.len()), Some(48_000));
        assert!(set.captures[0].phrase.is_some());
        assert!(set.captures[1].phrase.is_none());
        // A di-ref with no di line before it is an error.
        assert!(
            parse(
                "archetype lead\ncapture a a.wav di-ref=x.wav",
                Path::new("."),
                archetype,
                read
            )
            .is_err()
        );
    }

    #[test]
    fn a_knob_the_amp_lacks_stays_where_the_app_holds_it() {
        let out = |archetype, master: f64| {
            let set = parse(
                &format!("archetype x\ncapture a a.wav master={master}"),
                Path::new("."),
                |_| Some(archetype),
                |_| Ok((probe::signal(), probe::RATE)),
            )
            .unwrap();
            render(
                &set.setup,
                &set.captures[0].values,
                &[0.1; 480],
                probe::RATE,
            )
        };
        assert_eq!(
            out(Archetype::BritishCrunch, 10.0),
            out(Archetype::BritishCrunch, 5.0)
        );
        assert_ne!(
            out(Archetype::BritishLead, 10.0),
            out(Archetype::BritishLead, 5.0)
        );
    }

    #[test]
    fn a_shared_value_cannot_be_a_knob() {
        let err = parse(
            "archetype lead\nfree gain\ncapture a a.wav",
            Path::new("."),
            |_| Some(Archetype::BritishLead),
            |_| Ok((probe::signal(), probe::RATE)),
        )
        .err()
        .unwrap();
        assert!(err.to_string().contains("per capture"), "{err}");
    }
}
