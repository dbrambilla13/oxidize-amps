#![allow(clippy::expect_used)] // a bench tool, not the audio path
//! Real-time budget: processes blocks the way a DAW does and reports how much of each block's
//! duration the amp takes. Each run is repeated three times and every block keeps its fastest
//! time, so what remains is the algorithm's cost rather than the operating system's noise.
//! The cabinet is measured on its own, with a typical IR and the longest one it keeps.
//! Run with `cargo run --release -p amp-core --example realtime`.

use std::f32::consts::TAU;
use std::time::Instant;

use amp_core::{Amp, Archetype, Cabinet, Controls, prepare_ir};

/// Loud six-string chords struck every half second.
fn chords(n: usize, rate: f32) -> Vec<f32> {
    let freqs = [82.4f32, 123.5, 164.8, 207.7, 246.9, 329.6];
    (0..n)
        .map(|i| {
            let t = i as f32 / rate;
            let env = (-(t % 0.5) * 4.0).exp();
            0.15 * env * freqs.iter().map(|f| (TAU * f * t).sin()).sum::<f32>()
        })
        .collect()
}

fn block_times(controls: Controls, rate: f32, input: &[f32], block: usize) -> Vec<f64> {
    let mut amp = Amp::new(rate);
    amp.set_controls(controls);
    amp.reset();
    let mut buf = vec![0.0f32; block];
    input
        .chunks_exact(block)
        .map(|chunk| {
            buf.copy_from_slice(chunk);
            let start = Instant::now();
            amp.process(&mut buf);
            start.elapsed().as_secs_f64()
        })
        .collect()
}

fn main() {
    let block = 64;
    println!("block {block} samples; % of the block's duration on one core");
    for rate in [44_100.0f32, 48_000.0, 96_000.0] {
        let input = chords((rate * 10.0) as usize, rate);
        for archetype in Archetype::ALL {
            for (label, gain, master) in [("noon", 0.5, 0.5), ("all 10", 1.0, 1.0)] {
                let controls = Controls {
                    archetype,
                    gain,
                    master,
                    ..Controls::default()
                };
                let runs: Vec<Vec<f64>> = (0..3)
                    .map(|_| block_times(controls, rate, &input, block))
                    .collect();
                let mut times: Vec<f64> = (0..runs[0].len())
                    .map(|i| runs.iter().map(|r| r[i]).fold(f64::MAX, f64::min))
                    .collect();
                times.sort_by(f64::total_cmp);
                let budget = block as f64 / rate as f64;
                let pct = |t: f64| 100.0 * t / budget;
                let mean = times.iter().sum::<f64>() / times.len() as f64;
                println!(
                    "{rate:>6} Hz {archetype:<14?} {label:<7} mean {:5.1}%  99.9% {:5.1}%  max {:5.1}%",
                    pct(mean),
                    pct(times[times.len() * 999 / 1000]),
                    pct(times[times.len() - 1]),
                );
            }
        }
    }
    for rate in [44_100.0f32, 48_000.0, 96_000.0] {
        let input = chords((rate * 10.0) as usize, rate);
        for seconds in [0.05f32, 0.5] {
            let len = (seconds * rate) as usize;
            let ir: Vec<f32> = (0..len)
                .map(|i| (-(i as f32) / (0.01 * rate)).exp() * if i % 3 == 0 { 1.0 } else { -0.4 })
                .collect();
            let ir = prepare_ir(ir, rate as u32, rate as u32).expect("valid IR");
            let runs: Vec<Vec<f64>> = (0..3)
                .map(|_| {
                    let mut cab = Cabinet::new(&ir);
                    let mut buf = vec![0.0f32; block];
                    input
                        .chunks_exact(block)
                        .map(|chunk| {
                            buf.copy_from_slice(chunk);
                            let start = Instant::now();
                            cab.process(&mut buf);
                            start.elapsed().as_secs_f64()
                        })
                        .collect()
                })
                .collect();
            let mut times: Vec<f64> = (0..runs[0].len())
                .map(|i| runs.iter().map(|r| r[i]).fold(f64::MAX, f64::min))
                .collect();
            times.sort_by(f64::total_cmp);
            let budget = block as f64 / rate as f64;
            let pct = |t: f64| 100.0 * t / budget;
            let mean = times.iter().sum::<f64>() / times.len() as f64;
            println!(
                "{rate:>6} Hz cabinet {:>4.0} ms        mean {:5.1}%  99.9% {:5.1}%  max {:5.1}%",
                seconds * 1000.0,
                pct(mean),
                pct(times[times.len() * 999 / 1000]),
                pct(times[times.len() - 1]),
            );
        }
    }
}
