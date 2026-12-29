//! What an amp, a pedal or an effect plays that is not in the note: folded harmonics, and tones of
//! its own when a circuit is not solved. Every one must pass, at every rate an audio interface offers and every
//! [`Oversampling`]. The numbers: `cargo test --release -p amp-core --test aliasing -- --nocapture`.

mod stray;

use amp_core::{
    Archetype, Chain, Channel, Delay, DelayControls, DelayKind, Factor, Modulation,
    ModulationControls, ModulationKind, OverdriveControls, OverdriveKind, Pedal, Reverb,
    ReverbControls, ReverbKind, SimCab, SimControl,
};
use stray::{LIMITS, NOTES, STEADY, Voice, amp_stray_db, stray_db};

/// Gain and Master at 10 fold much more, but nothing may be louder than this: a tone of the
/// circuit's own is (the Lead 6160 at 96 kHz once gave -10 dB).
const FLAT_OUT: f64 = -17.0;

const HOST_RATES: [f32; 6] = [44_100.0, 48_000.0, 88_200.0, 96_000.0, 176_400.0, 192_000.0];
/// The most an effect may leave far from the note at any host rate, in dB: they are not
/// oversampled, and what they do on purpose stays close to it.
const EFFECTS: f64 = -50.0;

/// Runs `check` on every channel of every amp, each amp on its own thread.
fn each_amp(check: impl Fn(Voice) + Sync) {
    std::thread::scope(|s| {
        for a in Archetype::ALL {
            let check = &check;
            s.spawn(move || {
                let mut seen: Vec<Chain> = Vec::new();
                for channel in [
                    Channel::Main,
                    Channel::Second,
                    Channel::SecondClean,
                    Channel::Third,
                ] {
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
    // The Cab block can plug any of its boxes into any amp: the usual 4x12 and a tall, sharp peak.
    let closed = SimCab::default();
    let mut open = closed;
    for (control, choice) in [
        (SimControl::Box, 2.0),
        (SimControl::Back, 2.0),
        (SimControl::Speaker, 6.0),
    ] {
        open.set(control, choice);
    }
    let loads = [("open", open.load()), ("closed", closed.load())];
    each_amp(|a| {
        for (cab, speaker) in loads {
            let mut line = format!("{a:?} {cab}");
            for (q, limits) in LIMITS {
                let got = NOTES.map(|hz| amp_stray_db(a, Some(speaker), 48_000.0, q, 0.5, hz));
                line += &format!(" | {} {:.1} {:.1} {:.1}", q.name(), got[0], got[1], got[2]);
                for (db, limit) in got.iter().zip(limits) {
                    assert!(*db < limit, "{line}: {limit} allowed");
                }
            }
            println!("{line}");
        }
    });
}

#[test]
fn no_amp_makes_a_tone_of_its_own_at_any_rate() {
    each_amp(|a| {
        for rate in HOST_RATES {
            for (q, limits) in LIMITS {
                for (knobs, limit) in [(0.5, limits[1]), (1.0, FLAT_OUT)] {
                    let db = amp_stray_db(a, None, rate, q, knobs, NOTES[1]);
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
