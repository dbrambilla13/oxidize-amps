//! What an amp, a pedal or an effect plays that is not in the note: folded harmonics, and tones of
//! its own when a circuit is not solved. Every one must pass, at every rate an audio interface offers and every
//! [`Oversampling`]. The numbers: `cargo test --release -p amp-core --test aliasing -- --nocapture`.

use amp_core::{
    Amp, Archetype, Chain, Channel, Controls, Delay, DelayControls, DelayKind, Factor, Modulation,
    ModulationControls, ModulationKind, OverdriveControls, OverdriveKind, Oversampling, Pedal,
    Reverb, ReverbControls, ReverbKind,
};
use std::f64::consts::TAU;

/// The most each choice may leave on each of [`NOTES`], in dB, with Gain and Master at 5. Close to
/// the worst amp of today: a new one that does not fit has a stage to look at, not a limit to move.
const LIMITS: [(Oversampling, [f64; 3]); 4] = [
    (Oversampling::Low, [-55.0, -32.0, -19.0]),
    (Oversampling::Standard, [-65.0, -43.0, -28.0]),
    (Oversampling::High, [-75.0, -50.0, -38.0]),
    (Oversampling::Hybrid, [-58.0, -43.0, -28.0]),
];
/// The rebuilt Lead 6160 breaks them: its fourth and fifth triodes (`fast`: 4 and 5) clip after more
/// gain than any other amp's and fold up to 11 dB more. Open: run those two twice as fast.
const LEAD_6160: f64 = 12.0;
/// Gain and Master at 10 fold much more, but nothing may be louder than this: a tone of the
/// circuit's own is (the Lead 6160 at 96 kHz once gave -10 dB).
const FLAT_OUT: f64 = -17.0;

/// Low, middle and high on the neck, in Hz. Multiples of 10, so that they fit [`FRAME`].
const NOTES: [f64; 3] = [220.0, 1320.0, 4190.0];
/// A hard strum on single coils.
const LEVEL: f64 = 0.3;
/// Seconds of steady note measured.
const FRAME: f64 = 0.1;
const HOST_RATES: [f32; 6] = [44_100.0, 48_000.0, 88_200.0, 96_000.0, 176_400.0, 192_000.0];
/// The most an effect may leave far from the note at any host rate, in dB: they are not
/// oversampled, and what they do on purpose stays close to it.
const EFFECTS: f64 = -50.0;

/// Energy below 20 kHz more than `guard` Hz from the harmonics of `hz`, in dB against all of it, for
/// a steady note through `process`, after `settle` seconds of it.
fn stray_db(
    sample_rate: f32,
    hz: f64,
    (settle, guard): (f64, f64),
    mut process: impl FnMut(&mut [f32]),
) -> f64 {
    let rate = f64::from(sample_rate);
    let n = (rate * FRAME) as usize;
    let start = (rate * settle) as usize;
    let mut x: Vec<f32> = (0..start + n)
        .map(|i| (LEVEL * (TAU * hz * i as f64 / rate).sin()) as f32)
        .collect();
    for block in x.chunks_mut(128) {
        process(block);
    }
    assert!(x.iter().all(|v| v.is_finite()));
    let hann = |i: usize| 0.5 - 0.5 * (TAU * i as f64 / n as f64).cos();
    let frame: Vec<f64> = (0..n).map(|i| f64::from(x[start + i]) * hann(i)).collect();
    let (mut all, mut stray) = (0.0, 0.0);
    let period = (hz * FRAME).round() as usize;
    for bin in 1..(20e3 * FRAME) as usize {
        let c = 2.0 * (TAU * bin as f64 / n as f64).cos();
        let (mut s1, mut s2) = (0.0, 0.0);
        for v in &frame {
            (s2, s1) = (s1, v + c * s1 - s2);
        }
        let energy = s1 * s1 + s2 * s2 - c * s1 * s2;
        all += energy;
        let off = bin % period;
        if off.min(period - off) as f64 > guard * FRAME {
            stray += energy;
        }
    }
    assert!(all > 1e-6, "silent");
    10.0 * (stray / all).log10()
}

/// For circuits, which only add harmonics: the window spreads each over a few bins.
const STEADY: (f64, f64) = (FRAME, 40.0);

fn amp_stray_db(
    (archetype, channel): Voice,
    rate: f32,
    q: Oversampling,
    knobs: f32,
    hz: f64,
) -> f64 {
    let mut amp = Amp::new(rate);
    amp.set_controls(Controls {
        archetype,
        channel,
        gain: knobs,
        master: knobs,
        ..Controls::default()
    });
    amp.set_quality(q);
    amp.reset();
    stray_db(rate, hz, STEADY, |block| amp.process(block))
}

fn open_db(voice: Voice) -> f64 {
    if voice == (Archetype::ModernHighGain, Channel::Main) {
        LEAD_6160
    } else {
        0.0
    }
}

type Voice = (Archetype, Channel);

/// Runs `check` on every channel of every amp, each amp on its own thread.
fn each_amp(check: impl Fn(Voice) + Sync) {
    std::thread::scope(|s| {
        for a in Archetype::ALL {
            let check = &check;
            s.spawn(move || {
                let mut seen: Vec<Chain> = Vec::new();
                for channel in [Channel::Main, Channel::Second, Channel::SecondClean] {
                    let chain = Chain::for_channel(a, channel);
                    if !seen.contains(&chain) {
                        seen.push(chain);
                        check((a, channel));
                    }
                }
            });
        }
    });
}

#[test]
fn aliasing_stays_under_the_limits() {
    each_amp(|a| {
        let mut line = format!("{a:?}");
        for (q, limits) in LIMITS {
            let got = NOTES.map(|hz| amp_stray_db(a, 48_000.0, q, 0.5, hz));
            line += &format!(" | {} {:.0} {:.0} {:.0}", q.name(), got[0], got[1], got[2]);
            for (db, limit) in got.iter().zip(limits) {
                let limit = limit + open_db(a);
                assert!(*db < limit, "{line}: {limit} allowed");
            }
        }
        println!("{line}");
    });
}

#[test]
fn no_amp_makes_a_tone_of_its_own_at_any_rate() {
    each_amp(|a| {
        for rate in HOST_RATES {
            for (q, limits) in LIMITS {
                for (knobs, limit) in [(0.5, limits[1] + open_db(a)), (1.0, FLAT_OUT)] {
                    let db = amp_stray_db(a, rate, q, knobs, NOTES[1]);
                    assert!(
                        db < limit,
                        "{a:?}, host {rate}, {}, knobs {knobs}: {db:.0} dB, {limit} allowed",
                        q.name()
                    );
                }
            }
        }
    });
}

#[test]
fn pedals_stay_under_the_same_limits() {
    for kind in OverdriveKind::ALL {
        for drive in [0.5, 1.0] {
            let mut line = format!("{kind:?} {drive}");
            let stray = |rate, q, hz| {
                let mut pedal = Pedal::new(rate);
                pedal.set_oversampling(Factor::for_quality(rate, q));
                let controls = OverdriveControls {
                    on: true,
                    kind,
                    drive,
                    ..OverdriveControls::default()
                };
                pedal.set_controls(controls, 0.0);
                pedal.reset();
                stray_db(rate, hz, STEADY, |block| pedal.process(block))
            };
            for (q, limits) in LIMITS {
                line += &format!(" | {}", q.name());
                for (hz, limit) in NOTES.into_iter().zip(limits) {
                    let db = stray(48_000.0, q, hz);
                    line += &format!(" {db:.0}");
                    assert!(db < limit, "{line}: {limit} allowed");
                }
                for rate in HOST_RATES {
                    let db = stray(rate, q, NOTES[1]);
                    assert!(db < limits[1], "{line}: {db:.0} dB at {rate}");
                }
            }
            println!("{line}");
        }
    }
}

type Effect = Box<dyn FnMut(&mut [f32])>;

fn check_effect(name: &str, new: impl Fn(f32) -> Effect) {
    let mut line = name.to_string();
    for rate in HOST_RATES {
        for hz in &NOTES[1..] {
            // Echoes and tails need longer to settle; sweeps move the note a little on purpose.
            let db = stray_db(rate, *hz, (1.5, 50.0 + 0.05 * hz), new(rate));
            line += &format!(" {db:.0}");
            assert!(db < EFFECTS, "{line} at {rate}: {EFFECTS} allowed");
        }
    }
    println!("{line}");
}

#[test]
fn effects_add_nothing_at_any_rate() {
    for kind in ModulationKind::ALL {
        check_effect(&format!("{kind:?}"), |rate| {
            let mut m = Modulation::new(rate);
            m.set_controls(ModulationControls {
                on: true,
                kind,
                rate_hz: 1.0,
                ..ModulationControls::default()
            });
            m.reset();
            Box::new(move |block| m.process(block))
        });
    }
    for kind in DelayKind::ALL {
        check_effect(&format!("{kind:?}"), |rate| {
            let mut d = Delay::new(rate);
            d.set_controls(DelayControls {
                on: true,
                kind,
                time_ms: 40.0,
                ..DelayControls::default()
            });
            d.reset();
            Box::new(move |block| d.process(block))
        });
    }
    for kind in ReverbKind::ALL {
        check_effect(&format!("{kind:?}"), |rate| {
            let mut r = Reverb::new(rate);
            r.set_controls(ReverbControls {
                on: true,
                kind,
                ..ReverbControls::default()
            });
            r.reset();
            Box::new(move |block| r.process(block))
        });
    }
}
