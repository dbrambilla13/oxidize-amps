//! The measurement of `aliasing.rs`, shared with `amp-cli benchmark` and `benchmark-effects`.

use amp_core::{
    Amp, Archetype, Channel, Controls, Delay, DelayControls, DelayKind, Factor, Modulation,
    ModulationControls, ModulationKind, OverdriveControls, OverdriveKind, Oversampling, Pedal,
    Reverb, ReverbControls, ReverbKind, Speaker,
};
use std::f64::consts::TAU;

/// The most each choice may leave on each of [`NOTES`], in dB, with Gain and Master at 5. Close to
/// the worst amp of today: a new one that does not fit has a stage to look at, not a limit to move.
pub const LIMITS: [(Oversampling, [f64; 3]); 4] = [
    (Oversampling::Low, [-55.0, -32.0, -19.0]),
    (Oversampling::Standard, [-65.0, -43.0, -28.0]),
    (Oversampling::High, [-75.0, -50.0, -38.0]),
    (Oversampling::Hybrid, [-58.0, -43.0, -28.0]),
];

/// The most an effect may leave far from the note at any host rate, in dB: they are not
/// oversampled, and what they do on purpose stays close to it.
pub const EFFECTS: f64 = -50.0;

/// Low, middle and high on the neck, in Hz. Multiples of 10, so that they fit [`FRAME`].
pub const NOTES: [f64; 3] = [220.0, 1320.0, 4190.0];
/// A hard strum on single coils.
const LEVEL: f64 = 0.3;
/// Seconds of steady note measured.
const FRAME: f64 = 0.1;

pub type Voice = (Archetype, Channel);

/// Energy below 20 kHz more than `guard` Hz from the harmonics of `hz`, in dB against all of it, for
/// a steady note through `process`, after `settle` seconds of it.
pub fn stray_db(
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
pub const STEADY: (f64, f64) = (FRAME, 40.0);
/// A power amp driven into grid current takes half a second to find its bias: the drift is not a tone.
const AMP_STEADY: (f64, f64) = (0.5, STEADY.1);

/// The power amp drives `speaker`, or its own.
pub fn amp_stray_db(
    (archetype, channel): Voice,
    speaker: Option<Speaker>,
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
        // The Bavarian Lead's worst case: the others have neither.
        structure: true,
        boost: true,
        ..Controls::default()
    });
    amp.set_speaker(speaker);
    amp.set_quality(q);
    amp.reset();
    stray_db(rate, hz, AMP_STEADY, |block| amp.process(block))
}

pub fn pedal_stray_db(kind: OverdriveKind, drive: f32, rate: f32, q: Oversampling, hz: f64) -> f64 {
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
}

pub type Effect = Box<dyn FnMut(&mut [f32])>;

pub fn modulation(kind: ModulationKind, rate: f32) -> Effect {
    let mut m = Modulation::new(rate);
    m.set_controls(ModulationControls {
        on: true,
        kind,
        rate_hz: 1.0,
        ..ModulationControls::default()
    });
    m.reset();
    Box::new(move |block| m.process(block))
}

pub fn delay(kind: DelayKind, rate: f32) -> Effect {
    let mut d = Delay::new(rate);
    d.set_controls(DelayControls {
        on: true,
        kind,
        time_ms: 40.0,
        ..DelayControls::default()
    });
    d.reset();
    Box::new(move |block| d.process(block))
}

pub fn reverb(kind: ReverbKind, rate: f32) -> Effect {
    let mut r = Reverb::new(rate);
    r.set_controls(ReverbControls {
        on: true,
        kind,
        ..ReverbControls::default()
    });
    r.reset();
    Box::new(move |block| r.process(block))
}

/// Echoes and tails need longer to settle; sweeps move the note a little on purpose.
pub fn effect_stray_db(effect: Effect, rate: f32, hz: f64) -> f64 {
    stray_db(rate, hz, (1.5, 50.0 + 0.05 * hz), effect)
}
