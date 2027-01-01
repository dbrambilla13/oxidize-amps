//! Fit the amp to a reference (a NAM capture or a real amp): knobs, input level and circuit
//! values that are not knobs, chosen so the amp's output is as close as possible to the
//! reference's on the same input. See docs/CALIBRATION.md for the procedure.
//!
//! Closeness is measured on what the ear separates:
//! - on a real DI: the third-octave spectrum (timbre), the envelope of three bands in 20 ms
//!   frames (attack, compression, sustain) and the crest factor (peaks);
//! - on the test signal of [`crate::probe`], when the reference has rendered it: small-signal
//!   response, compression with level, harmonics, recovery after a loud burst.
//!
//! The search is a coordinate search: each round tries one step up and down on every free
//! parameter (in parallel), keeps the best move, and halves the steps when none helps.

use std::fmt::Write as _;

use amp_core::{
    Amp, Archetype, Bias, Bright, Chain, Channel, Controls, Factor, OverdriveControls, Taper,
};

use crate::probe::{self, Profile};

const BLOCK: usize = 512;

/// A parameter the fit can move: a knob, the input gain, or a circuit value.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Param {
    Gain,
    Bass,
    Mid,
    Treble,
    Presence,
    Master,
    /// The second gain pot, on amps with one.
    Lead,
    /// A slider of the amp's own equalizer, in dB.
    Eq(u8),
    /// The power amp's low-end control (Resonance, Depth, Thump).
    Depth,
    /// Input gain in dB: where the reference's input level sits against ours.
    Input,
    /// [`Chain::drive_db`]: how hard the power amp is driven.
    Drive,
    /// The power amp's negative feedback in dB.
    Feedback,
    /// The loudspeaker's resonance peak above the voice coil, in ohms.
    Resonance,
    /// The voice coil's inductance, in mH: how fast the impedance climbs in the highs.
    Coil,
    /// The Gain pot's curve ([`Taper::Curve`]; 1 is linear, larger more audio).
    Taper,
    /// How much weaker the second pair of power tubes is (0 matched, 0.25 a quarter).
    Mismatch,
    /// Idle current per power tube in mA, on fixed-bias amps.
    Idle,
    /// Screen resistor per side of the power amp, in ohms (0: none).
    ScreenR,
    /// Grid leak of the phase inverter's input, in kΩ: how long a loud note's bias shift lasts.
    PiLeak,
    /// Source resistance of the supply (transformer and rectifier), in ohms: the sag.
    Sag,
}

impl Param {
    pub const ALL: [Param; 24] = [
        Param::Gain,
        Param::Bass,
        Param::Mid,
        Param::Treble,
        Param::Presence,
        Param::Master,
        Param::Lead,
        Param::Eq(0),
        Param::Eq(1),
        Param::Eq(2),
        Param::Eq(3),
        Param::Eq(4),
        Param::Depth,
        Param::Input,
        Param::Drive,
        Param::Feedback,
        Param::Resonance,
        Param::Coil,
        Param::Taper,
        Param::Mismatch,
        Param::Idle,
        Param::ScreenR,
        Param::PiLeak,
        Param::Sag,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Param::Gain => "gain",
            Param::Bass => "bass",
            Param::Mid => "mid",
            Param::Treble => "treble",
            Param::Presence => "presence",
            Param::Master => "master",
            Param::Lead => "lead-drive",
            Param::Eq(i) => ["eq80", "eq240", "eq750", "eq2200", "eq6600"][i as usize],
            Param::Depth => "depth",
            Param::Input => "input",
            Param::Drive => "drive",
            Param::Feedback => "feedback",
            Param::Resonance => "resonance",
            Param::Coil => "coil",
            Param::Taper => "taper",
            Param::Mismatch => "mismatch",
            Param::Idle => "idle",
            Param::ScreenR => "screen",
            Param::PiLeak => "pi-leak",
            Param::Sag => "sag",
        }
    }

    /// The circuit value this parameter stands for, as `chain` has it; `None` for knobs, the
    /// input and values the archetype does not have (the idle current of a cathode-biased amp).
    pub fn of_chain(self, chain: &Chain) -> Option<f64> {
        let p = &chain.power;
        match self {
            Param::Drive => Some(chain.drive_db),
            Param::Feedback => Some(p.feedback.tap_ohms),
            Param::Resonance => Some(p.speaker.rm),
            Param::Coil => Some(p.speaker.inductance() * 1e3),
            Param::Taper => {
                chain
                    .volume
                    .map(|v| v.pot)
                    .or(chain.stack.gain_pot)
                    .map(|(_, taper)| match taper {
                        Taper::Linear => 1.0,
                        Taper::Log => 81.0,
                        Taper::Curve(b) => b,
                        // The curve with the same noon.
                        Taper::Audio(noon) => (1.0 / noon - 1.0).powi(2),
                    })
            }
            Param::Mismatch => Some(p.mismatch),
            Param::Idle => match p.bias {
                Bias::Fixed { idle } => Some(idle * 1e3),
                Bias::Cathode { .. } => None,
            },
            Param::ScreenR => Some(p.screen_r),
            Param::PiLeak => Some(p.inverter.r_leak * 1e-3),
            Param::Sag => Some(p.supply.winding_r),
            _ => None,
        }
    }

    /// Set the circuit value in `chain` (nothing for knobs and the input).
    fn apply(self, chain: &mut Chain, v: f64) {
        let p = &mut chain.power;
        match self {
            Param::Drive => chain.drive_db = v,
            Param::Feedback => p.feedback.tap_ohms = v,
            Param::Resonance => p.speaker = p.speaker.with_peak(v),
            Param::Coil => p.speaker = p.speaker.with_inductance(v * 1e-3),
            Param::Taper => {
                let taper = if (v - 1.0).abs() < 1e-3 {
                    Taper::Linear
                } else {
                    Taper::Curve(v)
                };
                if let Some(volume) = &mut chain.volume {
                    volume.pot.1 = taper;
                } else if let Some(pot) = &mut chain.stack.gain_pot {
                    pot.1 = taper;
                }
            }
            Param::Mismatch => p.mismatch = v,
            Param::Idle => {
                if let Bias::Fixed { idle } = &mut p.bias {
                    *idle = v * 1e-3;
                }
            }
            Param::ScreenR => p.screen_r = v,
            Param::PiLeak => p.inverter.r_leak = v * 1e3,
            Param::Sag => p.supply.winding_r = v,
            _ => {}
        }
    }

    /// A knob or the input, set per render rather than in the circuit.
    pub fn is_control(self) -> bool {
        matches!(
            self,
            Param::Gain
                | Param::Bass
                | Param::Mid
                | Param::Treble
                | Param::Presence
                | Param::Master
                | Param::Lead
                | Param::Eq(_)
                | Param::Depth
                | Param::Input
        )
    }

    pub fn parse(name: &str) -> Option<Param> {
        Param::ALL.into_iter().find(|p| p.name() == name)
    }

    fn range(self) -> (f64, f64) {
        match self {
            Param::Input => (-24.0, 24.0),
            Param::Eq(_) => (-12.0, 12.0),
            Param::Drive => (-40.0, 40.0),
            Param::Feedback => (0.0, 64.0),
            Param::Resonance => (0.5, 60.0),
            Param::Coil => (0.0, 2.0),
            Param::Taper => (1.0, 200.0),
            Param::Mismatch => (0.0, 0.5),
            Param::Idle => (5.0, 80.0),
            Param::ScreenR => (0.0, 5_000.0),
            Param::PiLeak => (22.0, 2_200.0),
            Param::Sag => (1.0, 1_000.0),
            _ => (0.0, 10.0),
        }
    }

    pub fn first_step(self) -> f64 {
        match self {
            Param::Drive | Param::Input | Param::Eq(_) => 3.0,
            Param::Resonance => 6.0,
            Param::Coil => 0.2,
            Param::Taper => 20.0,
            Param::Mismatch => 0.05,
            Param::Idle => 5.0,
            Param::ScreenR => 200.0,
            Param::PiLeak => 100.0,
            Param::Sag => 30.0,
            _ => 2.0,
        }
    }
}

/// Everything about a render that the fit does not move.
#[derive(Debug, Clone, Copy)]
pub struct Setup {
    pub archetype: Archetype,
    pub channel: Channel,
    pub jumped: bool,
    pub vintage: bool,
    pub bright: Bright,
    pub structure: bool,
    pub boost: bool,
    pub speaker_load: bool,
    pub oversampling: Factor,
}

/// Current value of every parameter.
#[derive(Debug, Clone, PartialEq)]
pub struct Values(pub Vec<(Param, f64)>);

impl Values {
    /// The archetype's own circuit values and noon knobs, the input at 0 dB.
    pub fn defaults(archetype: Archetype, channel: Channel) -> Self {
        let chain = Chain::for_channel(archetype, channel);
        Values(
            Param::ALL
                .into_iter()
                .map(|p| {
                    let v = match p {
                        Param::Input | Param::Eq(_) | Param::Depth => 0.0,
                        p if p.is_control() => 5.0,
                        p => p.of_chain(&chain).unwrap_or(0.0),
                    };
                    (p, v)
                })
                .collect(),
        )
    }

    pub fn get(&self, param: Param) -> f64 {
        self.0
            .iter()
            .find(|(p, _)| *p == param)
            .map_or(0.0, |(_, v)| *v)
    }

    pub fn set(&mut self, param: Param, value: f64) {
        let (lo, hi) = param.range();
        if let Some(entry) = self.0.iter_mut().find(|(p, _)| *p == param) {
            entry.1 = value.clamp(lo, hi);
        }
    }

    /// The values as `amp-cli render` options (the circuit values as a comment: they need a
    /// code change).
    pub fn describe(&self, setup: &Setup) -> String {
        let mut s = String::new();
        let chain = Chain::for_channel(setup.archetype, setup.channel);
        for (p, v) in &self.0 {
            match p {
                Param::Lead if chain.lead_drive.is_none() => {}
                Param::Input | Param::Eq(_) => {}
                p if p.is_control() => {
                    let _ = write!(s, "--{} {v:.2} ", p.name());
                }
                _ => {}
            }
        }
        if chain.eq {
            let db: Vec<String> = (0..5)
                .map(|i| format!("{:.1}", self.get(Param::Eq(i))))
                .collect();
            let _ = write!(s, "--eq={} ", db.join(","));
        }
        let _ = write!(s, "--input-gain-db {:.2}", self.get(Param::Input));
        if setup.jumped {
            s.push_str(" --jumped");
        }
        if setup.vintage {
            s.push_str(" --vintage");
        }
        match setup.bright {
            Bright::Off => {}
            Bright::Mild => s.push_str(" --bright mild"),
            Bright::Full => s.push_str(" --bright full"),
        }
        if setup.structure {
            s.push_str(" --structure");
        }
        if setup.boost {
            s.push_str(" --boost");
        }
        match setup.channel {
            Channel::Main => {}
            Channel::Second => s.push_str(" --channel second"),
            Channel::SecondClean => s.push_str(" --channel second-clean"),
            Channel::Third => s.push_str(" --channel third"),
        }
        if !setup.speaker_load {
            s.push_str(" --no-speaker-load");
        }
        s.push_str("   [");
        for (p, v) in &self.0 {
            if let Some(now) = p.of_chain(&chain).filter(|now| (now - v).abs() > 1e-9) {
                let _ = write!(s, "{} {v:.3} (now {now:.3}) ", p.name());
            }
        }
        s.push(']');
        s
    }
}

/// Render `input` (at `rate`) through the amp set to `values`.
pub fn render(setup: &Setup, values: &Values, input: &[f32], rate: u32) -> Vec<f32> {
    let mut amp = Amp::new(rate as f32);
    amp.set_oversampling(setup.oversampling);
    let knob = |p| (values.get(p) / 10.0) as f32;
    let controls = Controls {
        archetype: setup.archetype,
        channel: setup.channel,
        gain: knob(Param::Gain),
        bass: knob(Param::Bass),
        mid: knob(Param::Mid),
        treble: knob(Param::Treble),
        presence: knob(Param::Presence),
        resonance: knob(Param::Depth),
        master: knob(Param::Master),
        lead_drive: knob(Param::Lead),
        eq_db: std::array::from_fn(|i| values.get(Param::Eq(i as u8)) as f32),
        input_db: values.get(Param::Input) as f32,
        output_db: 0.0,
        speaker_load: setup.speaker_load,
        jumped: setup.jumped,
        vintage: setup.vintage,
        overdrive: OverdriveControls::default(),
        bright: setup.bright,
        structure: setup.structure,
        boost: setup.boost,
        ..Controls::default()
    }
    // As the app plays it: a set that turns a knob the amp lacks would judge another amp.
    .without_absent_knobs();
    let mut chain = Chain::for_controls(&controls);
    for &(p, v) in &values.0 {
        if p.of_chain(&chain).is_some() {
            p.apply(&mut chain, v);
        }
    }
    amp.set_tuning(setup.archetype, Some(chain));
    amp.set_controls(controls);
    amp.reset();
    let mut out = input.to_vec();
    for block in out.chunks_mut(BLOCK) {
        amp.process(block);
    }
    out
}

/// Third-octave band centres of the DI timbre comparison.
const TIMBRE_BANDS: [f64; 12] = [
    100.0, 160.0, 250.0, 400.0, 630.0, 1_000.0, 1_600.0, 2_500.0, 4_000.0, 6_300.0, 10_000.0,
    16_000.0,
];
const ENVELOPE_BANDS: [(f64, f64); 3] = [(80.0, 400.0), (400.0, 2_000.0), (2_000.0, 8_000.0)];
const FRAME_SECS: f64 = 0.02;

/// What a DI render reveals: timbre, band envelopes in time, crest factor.
pub struct Phrase {
    timbre: Vec<f64>,
    envelopes: Vec<Vec<f64>>,
    crest: f64,
}

impl Phrase {
    pub fn analyse(x: &[f32], rate: u32) -> Self {
        let sr = rate as f64;
        // Timbre: Welch power spectrum, bands relative to 800 Hz–2 kHz.
        let n = 8192;
        let window: Vec<f64> = (0..n)
            .map(|i| 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / n as f64).cos())
            .collect();
        let mut planner = realfft::RealFftPlanner::<f64>::new();
        let fft = planner.plan_fft_forward(n);
        let mut power = vec![0.0; n / 2 + 1];
        let (mut buf, mut spec) = (fft.make_input_vec(), fft.make_output_vec());
        let mut start = 0;
        while start + n <= x.len() {
            for (i, b) in buf.iter_mut().enumerate() {
                *b = x[start + i] as f64 * window[i];
            }
            fft.process(&mut buf, &mut spec)
                .expect("sizes from the planner");
            for (p, c) in power.iter_mut().zip(&spec) {
                *p += c.norm_sqr();
            }
            start += n / 2;
        }
        let hz = sr / n as f64;
        let band = |lo: f64, hi: f64| {
            let sum: f64 = power[(lo / hz) as usize..((hi / hz) as usize).min(power.len())]
                .iter()
                .sum();
            10.0 * (sum + 1e-30).log10()
        };
        let reference = band(800.0, 2_000.0);
        let third = 2f64.powf(1.0 / 6.0);
        let timbre = TIMBRE_BANDS
            .iter()
            .map(|&c| band(c / third, (c * third).min(sr / 2.0)) - reference)
            .collect();

        // Envelopes: each band cut out in the frequency domain, then RMS per frame.
        let len = x.len().next_power_of_two();
        let fft = planner.plan_fft_forward(len);
        let ifft = planner.plan_fft_inverse(len);
        let mut whole = vec![0.0; len];
        for (a, &b) in whole.iter_mut().zip(x) {
            *a = b as f64;
        }
        let mut spectrum = fft.make_output_vec();
        fft.process(&mut whole, &mut spectrum)
            .expect("sizes from the planner");
        let frame = (FRAME_SECS * sr) as usize;
        let frames = x.len() / frame;
        let bin_hz = sr / len as f64;
        let envelopes = ENVELOPE_BANDS
            .iter()
            .map(|&(lo, hi)| {
                let mut s: Vec<_> = spectrum
                    .iter()
                    .enumerate()
                    .map(|(k, &c)| {
                        let f = k as f64 * bin_hz;
                        if f >= lo && f < hi { c } else { c * 0.0 }
                    })
                    .collect();
                let mut y = ifft.make_output_vec();
                ifft.process(&mut s, &mut y)
                    .expect("sizes from the planner");
                (0..frames)
                    .map(|i| {
                        let e: f64 = y[i * frame..(i + 1) * frame].iter().map(|v| v * v).sum();
                        10.0 * (e / frame as f64 + 1e-30).log10()
                    })
                    .collect()
            })
            .collect();

        let peak = x.iter().fold(0.0f64, |m, &v| m.max((v as f64).abs()));
        let rms =
            (x.iter().map(|&v| (v as f64).powi(2)).sum::<f64>() / x.len().max(1) as f64).sqrt();
        Self {
            timbre,
            envelopes,
            crest: 20.0 * (peak / rms.max(1e-30)).log10(),
        }
    }

    /// (timbre, envelope, crest) distances in dB from `reference`.
    pub fn distance(&self, reference: &Phrase) -> (f64, f64, f64) {
        let timbre = self
            .timbre
            .iter()
            .zip(&reference.timbre)
            .map(|(a, b)| (a - b).abs())
            .sum::<f64>()
            / self.timbre.len() as f64;
        let mut envelope = 0.0;
        for (ours, theirs) in self.envelopes.iter().zip(&reference.envelopes) {
            let frames = ours.len().min(theirs.len());
            let loudest = theirs[..frames].iter().copied().fold(f64::MIN, f64::max);
            // Only where the reference plays; level offset per band removed (median).
            let active: Vec<usize> = (0..frames)
                .filter(|&i| theirs[i] > loudest - 35.0)
                .collect();
            let mut diffs: Vec<f64> = active.iter().map(|&i| ours[i] - theirs[i]).collect();
            diffs.sort_by(f64::total_cmp);
            let offset = diffs.get(diffs.len() / 2).copied().unwrap_or(0.0);
            envelope +=
                diffs.iter().map(|d| (d - offset).abs()).sum::<f64>() / diffs.len().max(1) as f64;
        }
        envelope /= self.envelopes.len() as f64;
        (timbre, envelope, (self.crest - reference.crest).abs())
    }
}

/// The references and the inputs that produced them.
pub struct Target {
    /// DI (at its rate) and the reference's output for it.
    pub phrase: Option<(Vec<f32>, u32, Phrase)>,
    /// The reference's profile on [`probe::signal`].
    pub probe: Option<Profile>,
}

/// One evaluation: its score and the parts, for printing.
#[derive(Debug, Clone, Copy)]
pub struct Score {
    pub total: f64,
    pub timbre: f64,
    pub envelope: f64,
    pub crest: f64,
    pub probe: f64,
}

impl Score {
    pub fn describe(&self) -> String {
        format!(
            "score {:.3} (timbre {:.2}, envelope {:.2}, crest {:.2}, test signal {:.2})",
            self.total, self.timbre, self.envelope, self.crest, self.probe
        )
    }
}

pub fn score(setup: &Setup, values: &Values, target: &Target) -> anyhow::Result<Score> {
    let (mut timbre, mut envelope, mut crest, mut probe_d) = (0.0, 0.0, 0.0, 0.0);
    if let Some((di, rate, reference)) = &target.phrase {
        let out = render(setup, values, di, *rate);
        (timbre, envelope, crest) = Phrase::analyse(&out, *rate).distance(reference);
    }
    if let Some(reference) = &target.probe {
        let out = render(setup, values, &probe::signal(), probe::RATE);
        probe_d = Profile::analyse(&out)?.distance(reference).total();
    }
    Ok(Score {
        total: timbre + 0.5 * envelope + 0.1 * crest + probe_d,
        timbre,
        envelope,
        crest,
        probe: probe_d,
    })
}

/// Coordinate search from `start`, moving only `free`. Prints its progress; returns the best.
pub fn search(
    setup: &Setup,
    target: &Target,
    start: Values,
    free: &[Param],
) -> anyhow::Result<(Values, Score)> {
    let mut best = start;
    let mut best_score = score(setup, &best, target)?;
    eprintln!(
        "start: {}\n  {}",
        best.describe(setup),
        best_score.describe()
    );
    let mut steps: Vec<f64> = free.iter().map(|p| p.first_step()).collect();
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    for round in 0..60 {
        let candidates: Vec<(usize, Values)> = free
            .iter()
            .enumerate()
            .flat_map(|(i, &p)| {
                [-1.0, 1.0].into_iter().filter_map({
                    let best = &best;
                    let steps = &steps;
                    move |dir| {
                        let mut v = best.clone();
                        v.set(p, best.get(p) + dir * steps[i]);
                        (v.get(p) != best.get(p)).then_some((i, v))
                    }
                })
            })
            .collect();
        let mut scores = Vec::with_capacity(candidates.len());
        for chunk in candidates.chunks(threads) {
            let results: Vec<anyhow::Result<Score>> = std::thread::scope(|s| {
                let handles: Vec<_> = chunk
                    .iter()
                    .map(|(_, v)| s.spawn(move || score(setup, v, target)))
                    .collect();
                handles
                    .into_iter()
                    .map(|h| h.join().expect("fit thread panicked"))
                    .collect()
            });
            for r in results {
                scores.push(r?);
            }
        }
        let winner = scores
            .iter()
            .enumerate()
            .min_by(|a, b| a.1.total.total_cmp(&b.1.total));
        match winner {
            Some((k, s)) if s.total < best_score.total - 1e-3 => {
                let (i, values) = &candidates[k];
                eprintln!(
                    "round {round}: {} -> {:.2}  {}",
                    free[*i].name(),
                    values.get(free[*i]),
                    s.describe()
                );
                best = values.clone();
                best_score = *s;
            }
            _ => {
                if steps.iter().all(|&s| s <= 0.25) {
                    break;
                }
                for s in &mut steps {
                    *s = (*s / 2.0).max(0.25);
                }
                eprintln!("round {round}: steps halved");
            }
        }
    }
    Ok((best, best_score))
}
