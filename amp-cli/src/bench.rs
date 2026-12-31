//! `bench`: the worst block, not the average, decides whether a buffer drops out. Times every
//! block of a DI through every archetype at the host rate and buffer the musician uses.

use std::time::Instant;

use amp_core::{Amp, Archetype, Channel, Controls};

/// The DI resampled (linearly, good enough for timing) to `rate`, peaking at 1 V like Input Auto.
fn at_rate(di: &[f32], from: u32, rate: u32, seconds: f64) -> Vec<f32> {
    let n = ((seconds * rate as f64) as usize).min(di.len() * rate as usize / from as usize);
    let step = from as f64 / rate as f64;
    let mut x: Vec<f32> = (0..n)
        .map(|i| {
            let t = i as f64 * step;
            let (j, f) = (t as usize, (t.fract()) as f32);
            let b = di.get(j + 1).copied().unwrap_or(0.0);
            di[j] + f * (b - di[j])
        })
        .collect();
    let peak = x.iter().fold(0.0f32, |m, v| m.max(v.abs())).max(1e-9);
    x.iter_mut().for_each(|v| *v /= peak);
    x
}

/// Per-block times in microseconds, sorted: each block's fastest of `passes` runs of a new unit,
/// so the OS preempting the benchmark does not pass for the amp's own worst case.
fn time_blocks<F: FnMut(&mut [f32])>(
    new: impl Fn() -> F,
    x: &[f32],
    block: usize,
    passes: usize,
) -> Vec<f64> {
    let mut times = vec![f64::INFINITY; x.len().div_ceil(block)];
    for _ in 0..passes {
        let mut process = new();
        let mut buf = x.to_vec();
        for (t, b) in times.iter_mut().zip(buf.chunks_mut(block)) {
            let start = Instant::now();
            process(b);
            *t = t.min(start.elapsed().as_secs_f64() * 1e6);
        }
        std::hint::black_box(&buf);
    }
    times.sort_by(f64::total_cmp);
    times
}

/// The worst block's share of the budget, in percent, with Gain and Master at 10: 5 s of `di` at
/// 48 kHz in blocks of 128, best of 3 passes.
pub fn worst_percent(archetype: Archetype, channel: Channel, di: &[f32], from: u32) -> f64 {
    let controls = Controls {
        archetype,
        channel,
        gain: 1.0,
        master: 1.0,
        ..Controls::default()
    };
    worst_percent_of(|| amp(controls, WORST_RATE), di, from)
}

const WORST_RATE: u32 = 48_000;

fn amp(controls: Controls, rate: u32) -> impl FnMut(&mut [f32]) {
    let mut amp = Amp::new(rate as f32);
    amp.set_controls(controls);
    amp.reset();
    move |block: &mut [f32]| amp.process(block)
}

/// The same for any unit made to run at 48 kHz.
pub fn worst_percent_of<F: FnMut(&mut [f32])>(new: impl Fn() -> F, di: &[f32], from: u32) -> f64 {
    let (rate, block) = (WORST_RATE, 128);
    let times = time_blocks(new, &at_rate(di, from, rate, 5.0), block, 3);
    100.0 * times[times.len() - 1] / (block as f64 / rate as f64 * 1e6)
}

pub fn run(
    di: &[f32],
    from: u32,
    rate: u32,
    block: usize,
    seconds: f64,
    input_db: f32,
    passes: usize,
) {
    let x = at_rate(di, from, rate, seconds);
    let budget = block as f64 / rate as f64 * 1e6;
    println!(
        "{rate} Hz, {block} samples: budget {budget:.0} µs per block; {:.1} s of DI, Input {input_db:+} dB, best of {passes} passes",
        x.len() as f64 / rate as f64
    );
    println!(
        "{:<26} {:>9} {:>6} {:>8} {:>8} {:>8} {:>7}",
        "archetype", "gain/mst", "mean", "p99", "p99.9", "max", "max %"
    );
    let channels = Archetype::ALL
        .into_iter()
        .flat_map(|a| a.channels().iter().map(move |&c| (a, c)));
    for (archetype, channel) in channels {
        for (gain, master) in [(0.5, 0.5), (1.0, 1.0)] {
            let controls = Controls {
                archetype,
                channel,
                gain,
                master,
                input_db,
                ..Controls::default()
            };
            let t = time_blocks(|| amp(controls, rate), &x, block, passes);
            let at = |q: f64| t[((t.len() - 1) as f64 * q) as usize];
            let mean = t.iter().sum::<f64>() / t.len() as f64;
            let max = t[t.len() - 1];
            println!(
                "{:<26} {:>4}/{:<4} {mean:6.0} {:8.0} {:8.0} {max:8.0} {:6.0}%",
                format!("{archetype:?} {channel:?}"),
                gain * 10.0,
                master * 10.0,
                at(0.99),
                at(0.999),
                100.0 * max / budget
            );
        }
    }
}
