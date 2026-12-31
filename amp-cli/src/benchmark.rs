//! `benchmark`: a 0-100 vote per channel, in itself and against the original (`docs/CALIBRATION.md`,
//! "The benchmark"). The worst case makes every vote.

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

use amp_core::{Archetype, Channel, OUTPUT_TARGET_LUFS};
use anyhow::{Context, Result, ensure};

use crate::fit_set::{self, Measure, Set};
use crate::{bench, stray, synth};

/// Median distance between two captures of the same channel at different settings, in dB (48
/// captures, December 2026). Frozen: with other values the votes no longer compare with old ones.
pub mod scale {
    pub const RESPONSE: f64 = 3.01;
    pub const LOUD_RESPONSE: f64 = 2.46;
    pub const DI_TIMBRE: f64 = 1.83;
    pub const HARMONICS: f64 = 5.57;
    pub const IMD: f64 = 4.20;
    pub const COMPRESSION: f64 = 4.54;
    pub const PLUCK: f64 = 0.84;
    pub const MUTE: f64 = 2.38;
    pub const CHORD: f64 = 0.95;
    pub const DI_ENVELOPE: f64 = 2.91;
}

/// 100 is identical; 50 is as near as the same amp at another setting.
pub fn vote(ratios: &[Option<f64>]) -> f64 {
    let known: Vec<f64> = ratios.iter().copied().flatten().collect();
    100.0 * 0.5f64.powf(known.iter().sum::<f64>() / known.len() as f64)
}

/// Tone, distortion and dynamics votes of one capture.
pub fn against_original(m: &Measure) -> [f64; 3] {
    let p = &m.probe;
    [
        vote(&[
            Some(p.response / scale::RESPONSE),
            Some(p.loud_response / scale::LOUD_RESPONSE),
            m.di.map(|d| d.0 / scale::DI_TIMBRE),
        ]),
        vote(&[
            Some(p.harmonics / scale::HARMONICS),
            Some(p.imd / scale::IMD),
        ]),
        vote(&[
            Some(p.compression / scale::COMPRESSION),
            Some(p.pluck / scale::PLUCK),
            p.mute.map(|d| d / scale::MUTE),
            p.chord.map(|d| d / scale::CHORD),
            m.di.map(|d| d.1 / scale::DI_ENVELOPE),
        ]),
    ]
}

/// Aliasing, loudness and CPU votes: 50 is the limit of `tests/aliasing.rs`, of the loudness rule
/// and of half the time a block has.
pub fn in_itself(margin_db: f64, off_db: f64, cpu_percent: f64) -> [f64; 3] {
    [
        50.0 + 50.0 * margin_db / 40.0,
        100.0 - 100.0 * off_db.abs(),
        100.0 - cpu_percent,
    ]
    .map(|v| v.clamp(0.0, 100.0))
}

/// How far the worst note is under the aliasing limit of the Standard oversampling, in dB.
fn aliasing_margin(archetype: Archetype, channel: Channel) -> f64 {
    let (quality, limits) = stray::LIMITS[1];
    stray::NOTES
        .iter()
        .zip(limits)
        .map(|(&hz, limit)| {
            limit - stray::amp_stray_db((archetype, channel), None, 48_000.0, quality, 0.5, hz)
        })
        .fold(f64::INFINITY, f64::min)
}

fn lowest(votes: impl IntoIterator<Item = f64>) -> Option<f64> {
    votes.into_iter().reduce(f64::min)
}

/// Worst of each vote, over the rows that have it.
fn worst(rows: &[&Row]) -> Votes {
    std::array::from_fn(|i| lowest(rows.iter().filter_map(|r| r.votes[i])))
}

/// `f` of every item, on every core.
pub fn parallel<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    let next = AtomicUsize::new(0);
    let mut done: Vec<(usize, R)> = std::thread::scope(|s| {
        let work = || {
            let mut mine = Vec::new();
            while let Some((i, item)) = {
                let i = next.fetch_add(1, Ordering::Relaxed);
                items.get(i).map(|item| (i, item))
            } {
                mine.push((i, f(item)));
            }
            mine
        };
        let handles: Vec<_> = (0..threads).map(|_| s.spawn(work)).collect();
        handles
            .into_iter()
            .flat_map(|h| h.join().expect("benchmark thread panicked"))
            .collect()
    });
    done.sort_by_key(|d| d.0);
    done.into_iter().map(|d| d.1).collect()
}

/// Three votes against the original, then three in itself; `None` where nothing measures it.
pub type Votes = [Option<f64>; 6];

/// One line of the report and of `--save`: a capture, a channel, an amp or an effect.
pub struct Row {
    pub name: String,
    pub votes: Votes,
}

/// The names of the votes.
pub type Heads = [&'static str; 6];
const HEADS: Heads = ["tone", "dist", "dyn", "alias", "level", "cpu"];

impl Row {
    fn print(&self) {
        let cell = |v: Option<f64>| v.map_or("-".to_string(), |v| format!("{v:.1}"));
        print!("{:<40}", self.name);
        for votes in self.votes.chunks(3) {
            for v in votes {
                print!("{:>7}", cell(*v));
            }
            print!(" |{:>6}  ", cell(lowest(votes.iter().copied().flatten())));
        }
        println!();
    }
}

/// `--save`'s lines: name, vote, value.
fn tsv(heads: &Heads, rows: &[Row]) -> String {
    let mut s = String::new();
    for row in rows {
        for (head, vote) in heads.iter().zip(row.votes) {
            if let Some(v) = vote {
                s += &format!("{}\t{head}\t{v:.2}\n", row.name);
            }
        }
    }
    s
}

/// The votes that moved by half a point or more since `old`, a previous [`tsv`].
fn changes(old: &str, new: &str) -> Vec<String> {
    let read = |line: &str| {
        let (key, value) = line.rsplit_once('\t')?;
        Some((key.replace('\t', " "), value.parse::<f64>().ok()?))
    };
    let old: HashMap<String, f64> = old.lines().filter_map(read).collect();
    new.lines()
        .filter_map(read)
        .filter_map(|(key, now)| {
            let was = *old.get(&key)?;
            ((now - was).abs() >= 0.5)
                .then(|| format!("{key:<46} {was:5.1} -> {now:5.1} ({:+.1})", now - was))
        })
        .collect()
}

/// Print the votes of every capture, channel and amp. `di` is the guitar for loudness and CPU.
pub fn run(
    sets: &[(String, Set)],
    di: &[f32],
    rate: u32,
    save: Option<&Path>,
    baseline: Option<&Path>,
) -> Result<()> {
    ensure!(di.iter().any(|v| *v != 0.0), "the DI is silent");
    let old = read_baseline(baseline)?;
    let captures: Vec<_> = sets
        .iter()
        .flat_map(|(name, set)| set.captures.iter().map(move |c| (name, set, c)))
        .collect();
    for (name, _, c) in &captures {
        ensure!(
            c.reference.response.is_some(),
            "{name}/{}: rendered from an older test signal; make it again with `amp-cli probe`",
            c.name
        );
    }
    let measured = parallel(&captures, |(_, set, c)| {
        fit_set::measure(&set.setup, &c.values, c, set.di.as_ref())
    });
    let mut rows = Vec::new();
    let mut against = Vec::new();
    for ((name, set, c), m) in captures.iter().zip(measured) {
        let votes = against_original(&m?);
        against.push((set.setup.archetype, set.setup.channel, votes));
        rows.push(Row {
            name: format!("{name}/{}", c.name),
            votes: all(Some(votes), None),
        });
    }

    let channels: Vec<(Archetype, Channel)> = Archetype::ALL
        .into_iter()
        .flat_map(|a| a.channels().iter().map(move |&c| (a, c)))
        .collect();
    let target = OUTPUT_TARGET_LUFS - synth::CABINET_LOSS_DB;
    let own = parallel(&channels, |&(a, c)| {
        (
            aliasing_margin(a, c),
            synth::noon_loudness(a, c, None, di, rate) - target,
        )
    });
    // The timing runs alone, or the other threads would slow it down.
    let mut by_channel = Vec::new();
    for (&(a, c), (margin, off)) in channels.iter().zip(own) {
        let its = against.iter().filter(|x| (x.0, x.1) == (a, c)).map(|x| x.2);
        let original = its.reduce(|a, b| std::array::from_fn(|i| a[i].min(b[i])));
        let own = in_itself(margin, off, bench::worst_percent(a, c, di, rate));
        by_channel.push(Row {
            name: format!("{a:?} {c:?}"),
            votes: all(original, Some(own)),
        });
    }
    let amps = Archetype::ALL.map(|a| {
        let its: Vec<&Row> = channels
            .iter()
            .zip(&by_channel)
            .filter(|((of, _), _)| *of == a)
            .map(|(_, row)| row)
            .collect();
        Row {
            name: format!("{a:?}"),
            votes: worst(&its),
        }
    });
    rows.extend(by_channel);
    rows.extend(amps);
    report(&HEADS, &rows, save, old.as_deref())
}

fn all(original: Option<[f64; 3]>, own: Option<[f64; 3]>) -> Votes {
    std::array::from_fn(|i| match i {
        0..3 => original.map(|v| v[i]),
        _ => own.map(|v| v[i - 3]),
    })
}

/// Read before measuring: a wrong path must not cost a whole run.
pub fn read_baseline(path: Option<&Path>) -> Result<Option<String>> {
    path.map(|p| std::fs::read_to_string(p).with_context(|| format!("reading {}", p.display())))
        .transpose()
}

/// Print the rows, and what moved since `old`, a previous `--save`; write them to `save`.
pub fn report(heads: &Heads, rows: &[Row], save: Option<&Path>, old: Option<&str>) -> Result<()> {
    print!("{:<40}", "");
    for (i, head) in heads.iter().enumerate() {
        print!("{head:>7}{}", if i % 3 == 2 { " |  vote  " } else { "" });
    }
    println!();
    rows.iter().for_each(Row::print);
    let new = tsv(heads, rows);
    if let Some(old) = old {
        println!("\nvotes that moved by 0.5 or more:");
        changes(old, &new).iter().for_each(|l| println!("{l}"));
    }
    if let Some(path) = save {
        std::fs::write(path, new).with_context(|| format!("writing {}", path.display()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fifty_is_the_threshold() {
        assert_eq!(vote(&[Some(0.0), None]), 100.0);
        assert_eq!(vote(&[Some(1.0), None, Some(1.0)]), 50.0);
        assert_eq!(in_itself(0.0, -0.5, 50.0), [50.0; 3]);
        assert_eq!(in_itself(60.0, 2.0, 130.0), [100.0, 0.0, 0.0]);
        assert_eq!(lowest([70.0, 30.0, 90.0]), Some(30.0));
        assert_eq!(lowest([]), None);
    }

    #[test]
    fn a_saved_run_shows_what_moved() {
        let row = |tone| Row {
            name: "BritishLead Main".into(),
            votes: all(Some([tone, 35.0, 60.0]), None),
        };
        let moved = changes(&tsv(&HEADS, &[row(38.0)]), &tsv(&HEADS, &[row(41.0)]));
        assert_eq!(moved.len(), 1);
        assert!(moved[0].starts_with("BritishLead Main tone") && moved[0].ends_with("(+3.0)"));
    }
}
