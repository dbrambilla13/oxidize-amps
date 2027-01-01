use crate::chain::{POWER, TONE};
use crate::oversample::Doubler;
use crate::{
    AMP_EQ_BANDS, Archetype, Bright, Chain, Channel, Controls, Factor, FiveBand, Oversampler,
    Oversampling, PhaseInverter, PowerAmp, Rectifiers, Smoothed, Speaker, ToneStack,
    ToneStackValues, TriodeStage, Volume, VolumeValues,
};

const SMOOTHING_MS: f32 = 20.0;
/// Longest slice the oversampler handles at once; longer blocks are split.
const MAX_CHUNK: usize = 256;
/// Input level convention: a sample of 1.0 is 1 V at the amp's input jack. A hard strum on
/// single coils peaks around 0.3–0.5 V, on humbuckers around 1 V.
pub const FULL_SCALE_VOLTS: f64 = 1.0;
/// The tone stack follows its smoothed knobs every this many internal samples.
const KNOB_UPDATE_EVERY: u32 = 16;
/// Frequency at which a stack that ends the chain is normalised to unity (knobs at noon), so the
/// three archetypes come out at similar levels until the power amp sets the level.
const TRIM_HZ: f64 = 500.0;
/// High-pass on the output, to remove the DC that bias shift leaves behind.
const DC_BLOCK_HZ: f64 = 5.0;
/// Fade out before another channel and fade in after it, in ms.
const CHANNEL_DOWN_MS: f32 = 5.0;
const CHANNEL_UP_MS: f32 = 10.0;

/// The whole amplifier: one instance per mono signal.
///
/// Today: the archetype's [`Chain`]: two 12AX7 stages with the Gain pot between them and the
/// tone stack, between the stages on the American Clean (as on the Twin, so the stack's loss
/// keeps it clean), after a cathode follower on the British archetypes; then the Master pot and
/// the power amp with its sagging supply, into a loudspeaker or a resistor. A sample of 0.5 out
/// is the nominal supply voltage on half the primary. The nonlinear stages run at the
/// oversampled rate.
pub struct Amp {
    sample_rate: f32,
    controls: Controls,
    /// Controls with another channel, waiting for the output to fade down.
    next_channel: Option<Controls>,
    /// Output gain of that fade.
    duck: f32,
    oversampler: Oversampler,
    /// Runs the stages of [`Chain::fast`] at twice the rest's rate, when `hybrid`.
    doubler: Doubler,
    hybrid: bool,
    /// The current archetype's [`Chain::fast`].
    fast: [usize; 2],
    v1: TriodeStage,
    /// The second channel's triode, with the inputs jumped ([`Chain::jumped`]).
    v1_normal: TriodeStage,
    has_normal: bool,
    v2: TriodeStage,
    /// Nothing between the Gain pot and the power amp ([`Chain::direct`]).
    direct: bool,
    /// The third stage, on archetypes that have one ([`Chain::v3`]).
    v3: TriodeStage,
    has_v3: bool,
    /// The fourth stage, on archetypes that have one ([`Chain::v4`]).
    v4: TriodeStage,
    has_v4: bool,
    /// The fifth stage, on archetypes that have one ([`Chain::v5`]).
    v5: TriodeStage,
    has_v5: bool,
    /// Runs the first to the last stage of `doubled`, numbered as in [`Chain::fast`], at twice the
    /// rate of what is around them.
    inner_doubler: Doubler,
    doubled: Option<[usize; 2]>,
    /// The sixth stage, on archetypes that have one ([`Chain::v6`]).
    v6: TriodeStage,
    has_v6: bool,
    /// The stage after the Master, on archetypes that have one ([`Chain::recovery`]).
    recovery: TriodeStage,
    has_recovery: bool,
    /// The second gain pot, before the third stage's grid ([`Chain::lead_drive`]).
    lead: Volume,
    has_lead: bool,
    lead_knob: Smoothed,
    /// The amp's own equalizer ([`Chain::eq`]).
    eq: FiveBand,
    has_eq: bool,
    eq_db: [Smoothed; AMP_EQ_BANDS],
    /// The stage whose plate drives the cathode follower and, through it, the stack; 0 on
    /// archetypes with no follower ([`Chain::follower`]).
    follower_on: usize,
    /// The Gain pot's circuit where it is not in the stack ([`Chain::volume`]).
    volume: Volume,
    /// The second grid hangs straight off the volume network (no coupling capacitor of its
    /// own): its grid current flows back into the network and charges its capacitors.
    grid_coupled: bool,
    /// The Gain knob itself (`0..=1`), smoothed, for `volume`.
    gain_knob: Smoothed,
    stack: ToneStack,
    /// Stack between the two stages (true) or after them.
    stack_first: bool,
    stack_trim: f64,
    /// The archetype's drive into the power amp and output level, as gains.
    drive_trim: f64,
    level_trim: f64,
    /// The current chain's [`Chain::feedback`] and [`Chain::master_bypass`].
    fixed_feedback: Option<f64>,
    master_bypass: Option<f64>,
    /// The current chain's [`Chain::volume_coupling`].
    volume_coupling: Option<f64>,
    volume_cap: DcBlock,
    knobs: [Smoothed; 3],
    master: Smoothed,
    presence: Smoothed,
    /// Presence is the stack's ([`crate::ToneStackValues::presence`]), not the power amp's.
    stack_presence: bool,
    resonance: Smoothed,
    /// The power amp's feedback: 0 out, 1 in ([`crate::PowerValues::feedback_switch`]).
    feedback: Smoothed,
    /// The Bright switch's capacitor, in pF: 0 with the switch off.
    bright_pf: Smoothed,
    /// The current archetype's [`Chain::bright`].
    bright_switch: Option<[f64; 2]>,
    /// 0 on the high input, 1 on the low one.
    low_input: Smoothed,
    /// The current archetype's [`Chain::low_input`].
    has_low_input: bool,
    power: PowerAmp,
    /// Each archetype's phase inverter, built once in [`Amp::new`]: building one is too slow
    /// for the audio thread, where a style change happens.
    inverters: [&'static PhaseInverter; Archetype::ALL.len()],
    rectifiers: [&'static Rectifiers; Archetype::ALL.len()],
    knob_clock: u32,
    /// Values that replace an archetype's [`Chain`], for calibration ([`Amp::set_tuning`]).
    tuning: Option<(Archetype, Chain)>,
    /// The cabinet the power amp drives, if not the amp's own ([`Amp::set_speaker`]).
    speaker: Option<Speaker>,
    dc_block: DcBlock,
    input_gain: Smoothed,
    output_gain: Smoothed,
    /// The amp itself: 0 bypassed (what comes in passes clean), 1 on.
    amp_mix: Smoothed,
}

impl Amp {
    pub fn new(sample_rate: f32) -> Self {
        let controls = Controls::default();
        let chain = Chain::for_archetype(controls.archetype);
        let mut amp = Self {
            sample_rate,
            controls,
            next_channel: None,
            duck: 1.0,
            oversampler: Oversampler::new(Factor::default(), MAX_CHUNK),
            doubler: Doubler::new(),
            hybrid: false,
            fast: chain.fast,
            v1: TriodeStage::new(chain.v1, sample_rate as f64 * 4.0),
            v1_normal: TriodeStage::new(chain.v1, sample_rate as f64 * 4.0),
            has_normal: false,
            v2: TriodeStage::new(chain.v2, sample_rate as f64 * 4.0),
            direct: false,
            v3: TriodeStage::new(chain.v2, sample_rate as f64 * 4.0),
            has_v3: false,
            v4: TriodeStage::new(chain.v2, sample_rate as f64 * 4.0),
            has_v4: false,
            v5: TriodeStage::new(chain.v2, sample_rate as f64 * 4.0),
            has_v5: false,
            inner_doubler: Doubler::new(),
            doubled: None,
            v6: TriodeStage::new(chain.v2, sample_rate as f64 * 4.0),
            has_v6: false,
            recovery: TriodeStage::new(chain.v2, sample_rate as f64 * 4.0),
            has_recovery: false,
            lead: Volume::new(
                VolumeValues::SUPER_LEAD,
                controls.lead_drive as f64,
                sample_rate as f64 * 4.0,
            ),
            has_lead: false,
            lead_knob: Smoothed::new(controls.lead_drive, SMOOTHING_MS, sample_rate * 4.0),
            eq: FiveBand::new(sample_rate as f64 * 4.0),
            has_eq: false,
            eq_db: controls
                .eq_db
                .map(|db| Smoothed::new(db, SMOOTHING_MS, sample_rate * 4.0)),
            follower_on: 0,
            volume: Volume::new(
                VolumeValues::SUPER_LEAD,
                controls.gain as f64,
                sample_rate as f64 * 4.0,
            ),
            grid_coupled: false,
            gain_knob: Smoothed::new(controls.gain, SMOOTHING_MS, sample_rate * 4.0),
            stack: ToneStack::new(chain.stack, sample_rate as f64 * 4.0),
            stack_first: false,
            stack_trim: 1.0,
            drive_trim: 1.0,
            level_trim: 1.0,
            fixed_feedback: None,
            master_bypass: None,
            volume_coupling: None,
            volume_cap: DcBlock::default(),
            knobs: [controls.bass, controls.mid, controls.treble]
                .map(|k| Smoothed::new(k, SMOOTHING_MS, sample_rate * 4.0)),
            knob_clock: 0,
            tuning: None,
            speaker: None,
            master: Smoothed::new(
                master_taper(controls.master),
                SMOOTHING_MS,
                sample_rate * 4.0,
            ),
            presence: Smoothed::new(controls.presence, SMOOTHING_MS, sample_rate * 4.0),
            stack_presence: false,
            resonance: Smoothed::new(controls.resonance, SMOOTHING_MS, sample_rate * 4.0),
            feedback: Smoothed::new(0.0, SMOOTHING_MS, sample_rate * 4.0),
            bright_pf: Smoothed::new(0.0, SMOOTHING_MS, sample_rate * 4.0),
            low_input: Smoothed::new(0.0, SMOOTHING_MS, sample_rate * 4.0),
            bright_switch: None,
            has_low_input: false,
            power: PowerAmp::new(chain.power, sample_rate as f64 * 4.0),
            inverters: Archetype::ALL
                .map(|a| PhaseInverter::shared(Chain::for_archetype(a).power.inverter)),
            rectifiers: Archetype::ALL.map(|a| Rectifiers::shared(&Chain::for_archetype(a).power)),
            dc_block: DcBlock::default(),
            input_gain: Smoothed::new(db_to_gain(controls.input_db), SMOOTHING_MS, sample_rate),
            output_gain: Smoothed::new(db_to_gain(controls.output_db), SMOOTHING_MS, sample_rate),
            amp_mix: Smoothed::new(1.0, SMOOTHING_MS, sample_rate * 4.0),
        };
        amp.configure_archetype(&controls);
        amp.set_sample_rate(sample_rate);
        amp
    }

    /// Call outside the audio thread: later stages size their buffers here. Picks the
    /// oversampling for the rate ([`Factor::for_rate`]); [`Amp::set_oversampling`] overrides it.
    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        assert!(sample_rate > 0.0, "sample rate must be positive");
        self.sample_rate = sample_rate;
        self.oversampler.set_factor(Factor::for_rate(sample_rate));
        self.input_gain.set_time(SMOOTHING_MS, sample_rate);
        self.output_gain.set_time(SMOOTHING_MS, sample_rate);
        self.configure_internal_rate();
        self.reset();
    }

    pub fn sample_rate(&self) -> f32 {
        self.sample_rate
    }

    /// Rate at which the nonlinear stages run; with [`Oversampling::Hybrid`], the slower ones.
    pub fn internal_rate(&self) -> f32 {
        self.sample_rate * self.oversampler.factor().ratio() as f32
    }

    pub fn oversampling(&self) -> Factor {
        self.oversampler.factor()
    }

    /// Rate of one stage, numbered as in [`Chain::fast`].
    fn stage_rate(&self, stage: usize) -> f64 {
        let [first, last] = self.fast;
        let fast = self.hybrid && (first..=last).contains(&stage);
        let last = self.doubled.is_some_and(|[a, b]| (a..=b).contains(&stage));
        self.internal_rate() as f64 * f64::from(1 << (u8::from(fast) + u8::from(last)))
    }

    /// Every stage at `factor`. Real-time safe, but clears the filter state: change it while
    /// silent.
    pub fn set_oversampling(&mut self, factor: Factor) {
        self.set_rates(factor, false);
    }

    /// The player's choice. As [`Amp::set_oversampling`].
    pub fn set_quality(&mut self, quality: Oversampling) {
        let factor = Factor::for_quality(self.sample_rate, quality);
        let low = Factor::for_quality(self.sample_rate, Oversampling::Low);
        if quality == Oversampling::Hybrid && low != factor {
            self.set_rates(low, true);
        } else {
            self.set_rates(factor, false);
        }
    }

    fn set_rates(&mut self, factor: Factor, hybrid: bool) {
        if factor != self.oversampler.factor() || hybrid != self.hybrid {
            self.hybrid = hybrid;
            self.oversampler.set_factor(factor);
            self.configure_internal_rate();
            self.reset();
        }
    }

    fn set_volume_cap(&mut self) {
        if let Some(hz) = self.volume_coupling {
            self.volume_cap.set(hz, self.stage_rate(POWER));
        }
    }

    fn configure_internal_rate(&mut self) {
        let rate = self.internal_rate();
        self.v1.set_sample_rate(self.stage_rate(1));
        self.v1_normal.set_sample_rate(self.stage_rate(1));
        self.v2.set_sample_rate(self.stage_rate(2));
        self.v3.set_sample_rate(self.stage_rate(3));
        self.v4.set_sample_rate(self.stage_rate(4));
        self.v5.set_sample_rate(self.stage_rate(5));
        self.v6.set_sample_rate(self.stage_rate(5));
        self.recovery.set_sample_rate(self.stage_rate(POWER));
        self.set_volume_cap();
        self.lead.set_sample_rate(self.stage_rate(3));
        self.lead_knob.set_time(SMOOTHING_MS, rate);
        self.eq.set_sample_rate(self.stage_rate(POWER));
        for db in &mut self.eq_db {
            db.set_time(SMOOTHING_MS, rate);
        }
        self.gain_knob.set_time(SMOOTHING_MS, rate);
        self.volume.set_sample_rate(self.stage_rate(2));
        self.stack
            .set_sample_rate(self.stage_rate(if self.stack_first { 2 } else { TONE }));
        for knob in &mut self.knobs {
            knob.set_time(SMOOTHING_MS, rate);
        }
        self.master.set_time(SMOOTHING_MS, rate);
        self.presence.set_time(SMOOTHING_MS, rate);
        self.resonance.set_time(SMOOTHING_MS, rate);
        self.feedback.set_time(SMOOTHING_MS, rate);
        self.bright_pf.set_time(SMOOTHING_MS, rate);
        self.low_input.set_time(SMOOTHING_MS, rate);
        self.power.set_sample_rate(self.stage_rate(POWER));
        self.dc_block.set(DC_BLOCK_HZ, self.sample_rate as f64);
    }

    /// Real-time safe (no allocation). Resets the preamp: a style change is not glitch-free. The
    /// power amp carries on when its values stay the same, as between an amp's channels.
    fn configure_archetype(&mut self, controls: &Controls) {
        let Controls {
            archetype, jumped, ..
        } = *controls;
        let chain = match self.tuning {
            Some((tuned, chain)) if tuned == archetype => chain,
            _ => Chain::for_controls(controls),
        };
        let power_rate = self.stage_rate(POWER);
        self.fast = chain.fast;
        self.follower_on = chain.follower_on();
        self.doubled = chain.doubled;
        let rates: [f64; POWER + 1] = std::array::from_fn(|stage| self.stage_rate(stage));
        self.v1 = TriodeStage::new(chain.v1, rates[1]);
        let normal = chain.jumped.filter(|_| jumped);
        self.has_normal = normal.is_some();
        self.v1_normal = TriodeStage::new(normal.map_or(chain.v1, |n| n.v1), rates[1]);
        self.v2 = TriodeStage::new(chain.v2, rates[2]);
        self.direct = chain.direct;
        self.has_v3 = chain.v3.is_some();
        self.v3 = TriodeStage::new(chain.v3.unwrap_or(chain.v2), rates[3]);
        self.has_v4 = chain.v4.is_some();
        self.v4 = TriodeStage::new(chain.v4.unwrap_or(chain.v2), rates[4]);
        self.has_v5 = chain.v5.is_some();
        self.v5 = TriodeStage::new(chain.v5.unwrap_or(chain.v2), self.stage_rate(5));
        self.has_v6 = chain.v6.is_some();
        self.v6 = TriodeStage::new(chain.v6.unwrap_or(chain.v2), self.stage_rate(5));
        self.has_recovery = chain.recovery.is_some();
        self.recovery = TriodeStage::new(chain.recovery.unwrap_or(chain.v2), rates[POWER]);
        self.has_eq = chain.eq;
        // Each stage's grid is driven from the plate before it; v2's source follows the knobs.
        self.v3.set_source_impedance(self.v2.output_impedance());
        self.v4.set_source_impedance(self.v3.output_impedance());
        self.v5.set_source_impedance(self.v4.output_impedance());
        self.v6.set_source_impedance(self.v5.output_impedance());
        self.has_lead = chain.lead_drive.is_some();
        if let Some(values) = chain.lead_drive {
            self.lead = Volume::new(values, self.lead_knob.target() as f64, rates[3]);
            self.v3.set_source_impedance(self.lead.grid_resistance());
            self.v3.reset();
        }
        self.grid_coupled = chain.volume.is_some() && !chain.direct && chain.v2.cin == 0.0;
        if let Some(values) = chain.volume {
            let values = VolumeValues {
                normal: normal.map(|n| n.channel),
                ..values
            };
            self.volume = Volume::new(values, self.gain_knob.target() as f64, rates[2]);
            if self.grid_coupled {
                // The stage settled with no source; settle again against the network.
                self.v2.set_source_impedance(self.volume.grid_resistance());
                self.v2.reset();
            }
        }
        self.stack_first = chain.stack_first;
        self.stack
            .set_sample_rate(rates[if chain.stack_first { 2 } else { TONE }]);
        self.stack.set_values(match chain.follower {
            // The stack hangs on the cathode itself, tied to ground by its resistor.
            Some(source) => ToneStackValues {
                source,
                ..chain.stack
            },
            None => chain.stack,
        });
        if self.follower_on > 0 {
            driver(self.follower_on, &mut self.v2, &mut self.v3, &mut self.v4)
                .set_follower(chain.follower);
        }
        if self.stack_first {
            self.stack.set_gain(self.gain_knob.target() as f64);
            self.v2.set_source_impedance(self.stack.grid_resistance());
            self.v2.reset();
        }
        if self.power.values() != chain.power || rates[POWER] != power_rate {
            let index = Archetype::ALL
                .iter()
                .position(|&a| a == archetype)
                .unwrap_or(0);
            if !self.inverters[index].serves(chain.power.inverter) {
                // Only a tuning changes the phase inverter: building it allocates.
                self.inverters[index] = PhaseInverter::shared(chain.power.inverter);
            }
            if !self.rectifiers[index].serves(&chain.power) {
                self.rectifiers[index] = Rectifiers::shared(&chain.power);
            }
            self.power = PowerAmp::with(
                chain.power,
                self.inverters[index],
                self.rectifiers[index],
                rates[POWER],
            );
        }
        self.eq.set_sample_rate(rates[POWER]);
        self.power.set_speaker(self.speaker);
        self.power.set_speaker_load(self.controls.speaker_load);
        self.power.set_feedback(self.feedback.target() as f64);
        self.power.set_tube_rectifier(self.controls.tube_rectifier);
        self.stack_presence = chain.stack.presence.is_some_and(|p| p.pot.0 > 0.0);
        self.fixed_feedback = chain.feedback;
        self.master_bypass = chain.master_bypass;
        self.volume_coupling = chain.volume_coupling;
        self.set_volume_cap();
        self.bright_switch = chain.bright;
        self.has_low_input = chain.low_input;
        self.drive_trim = 10f64.powf(chain.drive_db / 20.0);
        self.level_trim = 10f64.powf(chain.level_db / 20.0);
        self.stack_trim = if self.stack_first {
            1.0
        } else {
            1.0 / chain.stack.analog_response(0.5, 0.5, 0.5, TRIM_HZ).0
        };
    }

    /// Replace `archetype`'s circuit values with `chain` (or go back to its own with `None`),
    /// for fitting the model to a reference: [`Chain::drive_db`], the power amp's feedback and
    /// the like are not knobs. Not real-time safe when the phase inverter's values change.
    pub fn set_tuning(&mut self, archetype: Archetype, chain: Option<Chain>) {
        self.tuning = chain.map(|c| (archetype, c));
        let controls = self.controls;
        self.configure_archetype(&controls);
        self.reset();
    }

    /// The cabinet that follows the amp, which loads the power amp; `None` for the amp's own.
    /// Real-time safe.
    pub fn set_speaker(&mut self, speaker: Option<Speaker>) {
        self.speaker = speaker;
        self.power.set_speaker(speaker);
    }

    pub fn controls(&self) -> Controls {
        self.controls
    }

    /// The volts across an 8 Ω speaker that an output of 1 stands for, before Output: the level the
    /// amp is brought to hides how loud it really is. Real-time safe.
    pub fn speaker_volts(&self) -> f32 {
        let scale = self.power.output_scale() * self.level_trim;
        (self.power.speaker_ratio() / scale) as f32
    }

    /// Output, as a gain.
    pub fn output_gain(&self) -> f32 {
        self.output_gain.target()
    }

    /// Takes effect smoothly over the next few milliseconds. Real-time safe. Another channel of
    /// the same amp waits for the output to fade down: what follows the amp rings on.
    pub fn set_controls(&mut self, controls: Controls) {
        let controls = controls.clamped();
        let same_amp = controls.archetype == self.controls.archetype
            && controls.jumped == self.controls.jumped;
        let switching =
            self.next_channel.is_some() || circuit(&controls) != circuit(&self.controls);
        if same_amp && switching && self.amp_mix.current() > 1e-3 {
            self.next_channel = Some(controls);
        } else {
            self.next_channel = None;
            self.apply_controls(controls);
            if switching {
                self.reset_preamp();
            }
        }
    }

    fn apply_controls(&mut self, controls: Controls) {
        if controls.archetype != self.controls.archetype
            || circuit(&controls) != circuit(&self.controls)
            || controls.jumped != self.controls.jumped
        {
            self.configure_archetype(&controls);
        }
        self.controls = controls;
        self.power.set_speaker_load(controls.speaker_load);
        self.power.set_tube_rectifier(controls.tube_rectifier);
        for (knob, target) in
            self.knobs
                .iter_mut()
                .zip([controls.bass, controls.mid, controls.treble])
        {
            knob.set_target(target);
        }
        let lead_master = if self.has_lead {
            // Its loss at noon is in the chain's level.
            lead_taper(controls.lead_master) / lead_taper(0.5)
        } else {
            1.0
        };
        self.master
            .set_target(master_taper(controls.master) * lead_master);
        self.presence.set_target(controls.presence);
        self.resonance.set_target(controls.resonance);
        self.lead_knob.set_target(controls.lead_drive);
        for (db, target) in self.eq_db.iter_mut().zip(controls.eq_db) {
            db.set_target(target);
        }
        self.set_switches();
        self.gain_knob.set_target(controls.gain);
        self.input_gain.set_target(db_to_gain(controls.input_db));
        self.output_gain.set_target(db_to_gain(controls.output_db));
        self.amp_mix
            .set_target(if controls.amp_on { 1.0 } else { 0.0 });
    }

    /// Where the Bright and input switches of the current chain go.
    fn set_switches(&mut self) {
        let [mild, full] = self.bright_switch.unwrap_or_default();
        let pf = match self.controls.bright {
            Bright::Off => 0.0,
            Bright::Mild => mild,
            Bright::Full => full,
        };
        self.bright_pf.set_target(pf as f32);
        let low = self.controls.low_input && self.has_low_input;
        self.low_input.set_target(if low { 1.0 } else { 0.0 });
        let vintage = if self.controls.vintage { 1.0 } else { 0.0 };
        self.feedback
            .set_target(self.fixed_feedback.unwrap_or(vintage) as f32);
    }

    /// Clear all internal state (on transport stop or a new file). Real-time safe.
    pub fn reset(&mut self) {
        if let Some(controls) = self.next_channel.take() {
            self.apply_controls(controls);
        }
        self.duck = 1.0;
        self.set_switches();
        self.oversampler.reset();
        self.power.reset();
        self.reset_preamp();
        self.dc_block.reset();
        self.input_gain.snap();
        self.output_gain.snap();
        self.amp_mix.snap();
    }

    /// Clear everything before the power amp, and put every knob where it is going.
    fn reset_preamp(&mut self) {
        self.doubler.reset();
        self.v1.reset();
        self.v1_normal.reset();
        self.v2.reset();
        self.v3.reset();
        self.v4.reset();
        self.v5.reset();
        self.inner_doubler.reset();
        self.v6.reset();
        self.recovery.reset();
        self.volume_cap.reset();
        self.lead_knob.snap();
        self.lead.set_knob(self.lead_knob.target() as f64);
        self.lead.reset();
        for db in &mut self.eq_db {
            db.snap();
        }
        self.eq
            .set_gains(self.eq_db.each_ref().map(|db| db.target() as f64));
        self.eq.reset();
        self.gain_knob.snap();
        self.volume.set_knob(self.gain_knob.target() as f64);
        self.volume
            .set_bright(self.bright_pf.target() as f64 * 1e-12);
        self.volume.reset();
        for knob in &mut self.knobs {
            knob.snap();
        }
        self.master.snap();
        self.presence.snap();
        self.resonance.snap();
        self.bright_pf.snap();
        self.low_input.snap();
        self.power.set_resonance(self.resonance.target() as f64);
        self.feedback.snap();
        self.power.set_feedback(self.feedback.target() as f64);
        let [bass, mid, treble] = self.knobs.map(|k| k.target() as f64);
        self.stack.set_knobs(bass, mid, treble);
        self.stack.set_presence(self.presence.target() as f64);
        self.stack.set_gain(self.gain_knob.target() as f64);
        self.stack
            .set_bright(self.bright_pf.target() as f64 * 1e-12);
        self.stack.reset();
    }

    /// Process a block in place. Real-time safe.
    pub fn process(&mut self, block: &mut [f32]) {
        // Bypassed, the amp passes the guitar at the level it came in.
        let dry_scale = 1.0 / (FULL_SCALE_VOLTS * self.input_gain.target() as f64);
        for sample in block.iter_mut() {
            *sample *= self.input_gain.next_value();
        }
        let Self {
            oversampler,
            doubler,
            hybrid,
            fast,
            v1,
            v1_normal,
            has_normal,
            v2,
            direct,
            v3,
            has_v3,
            v4,
            has_v4,
            v5,
            has_v5,
            inner_doubler,
            doubled,
            v6,
            has_v6,
            recovery,
            has_recovery,
            lead,
            has_lead,
            lead_knob,
            eq,
            has_eq,
            eq_db,
            follower_on,
            volume,
            grid_coupled,
            gain_knob,
            stack,
            stack_first,
            stack_trim,
            drive_trim,
            level_trim,
            master_bypass,
            volume_coupling,
            volume_cap,
            knobs,
            knob_clock,
            master,
            presence,
            stack_presence,
            resonance,
            feedback,
            bright_pf,
            low_input,
            power,
            amp_mix,
            ..
        } = self;
        let output_scale = power.output_scale() * *level_trim;
        let direct = *direct;
        let (stack_first, stack_trim, follower_on) = (*stack_first, *stack_trim, *follower_on);
        let (has_v3, has_v4, has_normal) = (*has_v3, *has_v4, *has_normal);
        let (has_v5, has_lead, has_eq) = (*has_v5, *has_lead, *has_eq);
        let (has_v6, has_recovery) = (*has_v6, *has_recovery);
        let (grid_coupled, stack_presence) = (*grid_coupled, *stack_presence);
        let (drive_trim, master_bypass) = (*drive_trim, *master_bypass);
        let volume_coupled = volume_coupling.is_some();
        let (hybrid, [first, last]) = (*hybrid, *fast);
        let doubled = *doubled;
        oversampler.process(block, |high_rate| {
            for sample in high_rate {
                let [bass, mid, treble] = knobs.each_mut().map(|k| k.next_value() as f64);
                let gain_knob = gain_knob.next_value() as f64;
                let resonance = resonance.next_value() as f64;
                let presence = presence.next_value() as f64;
                let feedback = feedback.next_value() as f64;
                let bright_pf = bright_pf.next_value() as f64;
                let low = low_input.next_value() as f64;
                let lead_knob = lead_knob.next_value() as f64;
                let eq_db = eq_db.each_mut().map(|db| db.next_value() as f64);
                *knob_clock += 1;
                if *knob_clock >= KNOB_UPDATE_EVERY {
                    *knob_clock = 0;
                    stack.set_knobs(bass, mid, treble);
                    let source = if stack_first {
                        stack.set_gain(gain_knob);
                        stack.set_bright(bright_pf * 1e-12);
                        stack.grid_resistance()
                    } else {
                        volume.set_knob(gain_knob);
                        volume.set_bright(bright_pf * 1e-12);
                        if grid_coupled {
                            volume.grid_resistance()
                        } else {
                            volume.output_impedance()
                        }
                    };
                    v2.set_source_impedance(source);
                    if has_lead {
                        lead.set_knob(lead_knob);
                        v3.set_source_impedance(lead.grid_resistance());
                    }
                    if has_eq {
                        eq.set_gains(eq_db);
                    }
                    stack.set_presence(presence);
                    power.set_resonance(resonance);
                    power.set_feedback(feedback);
                    // The preamp's supply follows the power supply's sag.
                    let droop = power.droop();
                    for stage in [
                        &mut *v1,
                        &mut *v1_normal,
                        &mut *v2,
                        &mut *v3,
                        &mut *v4,
                        &mut *v5,
                        &mut *v6,
                        &mut *recovery,
                    ] {
                        stage.set_supply_droop(droop);
                    }
                }
                let input = *sample as f64 * FULL_SCALE_VOLTS;
                let mix = amp_mix.next_value() as f64;
                let dry = input * dry_scale;
                let mut master = master.next_value() as f64;
                if let Some(ohms) = master_bypass {
                    master = bypassed_pot(master, ohms);
                }
                // With the knob on the stack, the power amp's own Presence (the other
                // channel's knob on the original) stays at noon.
                let presence = if stack_presence { 0.5 } else { presence };
                let mut normal = 0.0;
                // Stages `from..=to`, numbered as in `Chain::fast`.
                let mut run = |mut x: f64, from: usize, to: usize| {
                    let on = |stage: usize| from <= stage && stage <= to;
                    // The follower's stage and the stack always run together (`Chain::fast`).
                    let follower = follower_on > 0 && on(TONE);
                    if follower {
                        stack.open_circuit(0.0);
                        let (open, ohms) = stack.input_node();
                        driver(follower_on, v2, v3, v4).set_network(open, ohms);
                    }
                    if on(1) {
                        if has_normal {
                            normal = v1_normal.process(x);
                        }
                        x = v1.process(x);
                    }
                    if on(2) {
                        x = if stack_first {
                            let grid = stack.open_circuit(x);
                            let y = v2.process(grid);
                            stack.commit(v2.input_current(grid));
                            y
                        } else if direct {
                            volume.process(x, normal)
                        } else if grid_coupled {
                            let grid = volume.open_circuit(x, normal);
                            let y = v2.process(grid);
                            volume.commit(x, normal, v2.input_current(grid));
                            y
                        } else {
                            v2.process(volume.process(x, normal))
                        };
                    }
                    if on(3) {
                        if has_lead {
                            let grid = lead.open_circuit(x, 0.0);
                            let y = v3.process(grid);
                            lead.commit(x, 0.0, v3.input_current(grid));
                            x = y;
                        } else if has_v3 {
                            x = v3.process(x);
                        }
                    }
                    if has_v4 && on(4) {
                        x = v4.process(x);
                    }
                    if has_v5 && on(5) {
                        x = v5.process(x);
                        if has_v6 {
                            x = v6.process(x);
                        }
                    }
                    if on(TONE) {
                        if follower {
                            let amps = driver(follower_on, v2, v3, v4).network_current();
                            x = stack.drive(amps) * stack_trim;
                        } else if !stack_first && !direct {
                            x = stack.process(x) * stack_trim;
                        }
                    }
                    if on(POWER) {
                        if volume_coupled {
                            x = volume_cap.process(x);
                        }
                        x *= master * drive_trim;
                        if has_eq {
                            x = eq.process(x);
                        }
                        if has_recovery {
                            x = recovery.process(x);
                        }
                        x = power.process(x, presence) * output_scale;
                    }
                    x
                };
                let mut run = |x: f64, from: usize, to: usize| match doubled {
                    Some([a, b]) if from <= a && b <= to => {
                        let x = run(x, from, a - 1);
                        let x = inner_doubler.process(x, |x| run(x, a, b));
                        run(x, b + 1, to)
                    }
                    _ => run(x, from, to),
                };
                let wet = if mix > 0.0 {
                    let input = input * (1.0 - 0.5 * low);
                    if hybrid {
                        let x = run(input, 1, first - 1);
                        let x = doubler.process(x, |x| run(x, first, last));
                        run(x, last + 1, POWER)
                    } else {
                        run(input, 1, POWER)
                    }
                } else {
                    0.0
                };
                *sample = (dry + mix * (wet - dry)) as f32;
            }
        });
        for sample in block.iter_mut() {
            let x = self.dc_block.process(*sample as f64) as f32;
            *sample = x * self.output_gain.next_value();
        }
        if self.next_channel.is_some() || self.duck < 1.0 {
            self.change_channel(block);
        }
    }

    /// Ramp the block down while another channel waits, change to it at silence, ramp up after.
    fn change_channel(&mut self, block: &mut [f32]) {
        let step = |ms: f32| 1.0 / (ms * 1e-3 * self.sample_rate);
        let (down, up) = (step(CHANNEL_DOWN_MS), step(CHANNEL_UP_MS));
        for i in 0..block.len() {
            self.duck = if self.next_channel.is_some() {
                (self.duck - down).max(0.0)
            } else {
                (self.duck + up).min(1.0)
            };
            block[i] *= self.duck;
            if self.duck == 0.0
                && let Some(controls) = self.next_channel.take()
            {
                self.apply_controls(controls);
                self.reset_preamp();
                // The rest of the block was run on the old channel.
                block[i..].fill(0.0);
                return;
            }
        }
    }
}

/// What changes the circuit of one amp through a fade ([`Chain::for_controls`]).
fn circuit(controls: &Controls) -> (Channel, bool, bool) {
    (controls.channel, controls.structure, controls.boost)
}

/// The second, third or fourth stage.
#[inline]
fn driver<'a>(
    stage: usize,
    v2: &'a mut TriodeStage,
    v3: &'a mut TriodeStage,
    v4: &'a mut TriodeStage,
) -> &'a mut TriodeStage {
    match stage {
        2 => v2,
        3 => v3,
        _ => v4,
    }
}

const MASTER_POT: f64 = 1e6;

/// The Master pot: a steeper audio taper than Gain, about -30 dB at noon, since the preamp
/// delivers tens of volts and the power amp clips with a few.
fn master_taper(knob: f32) -> f32 {
    (1000f32.powf(knob) - 1.0) / 999.0
}

/// A 1M pot's `fraction` with `ohms` from its top to its wiper.
fn bypassed_pot(fraction: f64, ohms: f64) -> f64 {
    let bottom = fraction * MASTER_POT;
    let top = (1.0 - fraction) * MASTER_POT;
    let top = top * ohms / (top + ohms);
    bottom / (top + bottom)
}

fn db_to_gain(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

/// The Lead Master pot: an audio taper, about -21 dB at noon; 0 dB at 10, silence at 0.
fn lead_taper(knob: f32) -> f32 {
    (100f32.powf(knob) - 1.0) / 99.0
}

/// One-pole DC blocker.
#[derive(Default)]
struct DcBlock {
    r: f64,
    x1: f64,
    y1: f64,
}

impl DcBlock {
    fn set(&mut self, hz: f64, sample_rate: f64) {
        self.r = (-std::f64::consts::TAU * hz / sample_rate).exp();
    }

    fn reset(&mut self) {
        self.x1 = 0.0;
        self.y1 = 0.0;
    }

    #[inline]
    fn process(&mut self, x: f64) -> f64 {
        let y = x - self.x1 + self.r * self.y1;
        self.x1 = x;
        self.y1 = y;
        y
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{GateControls, OverdriveControls};
    use std::f32::consts::TAU;

    #[test]
    fn an_amp_without_a_master_gives_its_phase_inverter_the_original_volts() {
        for (archetype, mixer) in [
            (Archetype::AmericanClean, 0.5),
            (Archetype::BritishChime, 0.5),
            (Archetype::BritishCrunch, 1.0),
            (Archetype::BoutiqueCrunch, 1.0),
        ] {
            let mut amp = Amp::new(48_000.0);
            amp.set_controls(Controls {
                archetype,
                ..Controls::default()
            });
            let drive = db_to_gain(Chain::for_archetype(archetype).drive_db as f32);
            let passed = f64::from(master_taper(0.5) * drive) * amp.stack_trim;
            assert!(
                (passed / mixer - 1.0).abs() < 0.03,
                "{archetype:?}: {passed}"
            );
        }
    }

    fn sine(freq: f32, amp: f32, secs: f32, sr: f32) -> Vec<f32> {
        (0..(secs * sr) as usize)
            .map(|i| amp * (TAU * freq * i as f32 / sr).sin())
            .collect()
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
    }

    fn harmonic_db(x: &[f32], freq: f32, sr: f32) -> f32 {
        let (mut re, mut im) = (0.0f32, 0.0f32);
        for (i, v) in x.iter().enumerate() {
            let p = TAU * freq * i as f32 / sr;
            re += v * p.cos();
            im += v * p.sin();
        }
        20.0 * ((re * re + im * im).sqrt() * 2.0 / x.len() as f32)
            .max(1e-12)
            .log10()
    }

    /// The pedal in front of the amp, as the default chain has it.
    fn render_with(overdrive: OverdriveControls, x: &[f32], sr: f32) -> Vec<f32> {
        let controls = Controls {
            archetype: Archetype::AmericanClean,
            gain: 0.2,
            overdrive,
            ..Controls::default()
        };
        let mut pedal = crate::Pedal::new(sr);
        pedal.set_controls(overdrive, controls.input_db);
        pedal.reset();
        let mut amp = Amp::new(sr);
        amp.set_controls(controls);
        amp.reset();
        let mut y = x.to_vec();
        for block in y.chunks_mut(256) {
            pedal.process(block);
            amp.process(block);
        }
        y
    }

    /// Bypassed, the amp is a wire: the guitar comes out at the level it went in, whatever the
    /// input trim, apart from the oversampler's filters and the DC block.
    #[test]
    fn amp_off_passes_the_guitar_clean() {
        let sr = 48_000.0;
        let x = sine(440.0, 0.1, 0.5, sr);
        for input_db in [0.0, 12.0, 24.0] {
            let mut amp = Amp::new(sr);
            amp.set_controls(Controls {
                archetype: Archetype::BritishLead,
                gain: 1.0,
                amp_on: false,
                input_db,
                ..Controls::default()
            });
            amp.reset();
            let mut y = x.clone();
            for block in y.chunks_mut(256) {
                amp.process(block);
            }
            let tail = &y[y.len() / 2..];
            let ratio_db = 20.0 * (rms(tail) / rms(&x[x.len() / 2..])).log10();
            assert!(ratio_db.abs() < 0.2, "input {input_db} dB: {ratio_db} dB");
            // Clean: the third harmonic of a driven Lead is nowhere.
            assert!(harmonic_db(tail, 1320.0, sr) < -80.0);
        }
    }

    /// The In block's gate silences what stays under its threshold, before the amp's gain.
    #[test]
    fn gate_mutes_hiss_before_the_amp() {
        let sr = 48_000.0;
        let hiss = sine(1000.0, 1e-4, 1.0, sr);
        let render = |on: bool| {
            let mut gate = crate::NoiseGate::new(sr);
            gate.set_controls(GateControls {
                on,
                threshold_db: -60.0,
                release_ms: 20.0,
            });
            gate.reset();
            let mut amp = Amp::new(sr);
            amp.set_controls(Controls {
                archetype: Archetype::BritishLead,
                gain: 1.0,
                ..Controls::default()
            });
            amp.reset();
            let mut y = hiss.clone();
            for block in y.chunks_mut(256) {
                gate.process(block);
                amp.process(block);
            }
            rms(&y[y.len() * 3 / 4..])
        };
        let open = render(false);
        let gated = render(true);
        assert!(open > 1e-4, "the amp lifts the hiss: {open}");
        assert!(gated < open * 1e-3, "{gated} vs {open}");
    }

    /// A switched-off pedal is a wire, whatever its knobs say.
    #[test]
    fn overdrive_off_leaves_the_amp_untouched() {
        let sr = 48_000.0;
        let x = sine(220.0, 0.1, 0.3, sr);
        let plain = render_with(OverdriveControls::default(), &x, sr);
        let knobs = OverdriveControls {
            on: false,
            kind: crate::OverdriveKind::Gold,
            drive: 1.0,
            tone: 0.0,
            bass: 0.5,
            level: 1.0,
        };
        assert_eq!(plain, render_with(knobs, &x, sr));
    }

    /// In front of a clean amp the pedal adds odd harmonics: its diodes clip symmetrically.
    #[test]
    fn overdrive_on_adds_odd_harmonics() {
        let sr = 48_000.0;
        let x = sine(220.0, 0.05, 0.6, sr);
        let h3 = |y: &[f32]| {
            let tail = &y[y.len() / 2..];
            harmonic_db(tail, 660.0, sr) - harmonic_db(tail, 220.0, sr)
        };
        let plain = h3(&render_with(OverdriveControls::default(), &x, sr));
        let pedal = OverdriveControls {
            on: true,
            drive: 0.8,
            ..OverdriveControls::default()
        };
        let driven = h3(&render_with(pedal, &x, sr));
        assert!(
            driven > plain + 15.0,
            "H3 without pedal {plain:.1} dB, with pedal {driven:.1} dB"
        );
    }

    /// Another channel comes in through silence, and ends up as if it had been on all along.
    #[test]
    fn a_channel_change_fades_through_silence() {
        let sr = 48_000.0;
        let on = |(archetype, channel)| Controls {
            archetype,
            channel,
            ..Controls::default()
        };
        // Not loud: the supply takes seconds to recover from a clipping power amp, and plays on.
        let x = sine(220.0, 0.05, 1.5, sr);
        let run = |from, to| {
            let mut amp = Amp::new(sr);
            amp.set_controls(on(from));
            amp.reset();
            let mut y = x.clone();
            for (k, block) in y.chunks_mut(64).enumerate() {
                if k == 375 {
                    amp.set_controls(on(to));
                }
                amp.process(block);
            }
            assert_eq!(amp.controls().channel, to.1);
            y
        };
        for (archetype, from, to) in [
            (
                Archetype::RectifiedLead,
                Channel::Main,
                Channel::SecondClean,
            ),
            (
                Archetype::RectifiedLead,
                Channel::SecondClean,
                Channel::Second,
            ),
            (Archetype::RectifiedLead, Channel::Second, Channel::Main),
            (Archetype::BritishChime, Channel::Main, Channel::Second),
            (Archetype::BritishCrunch, Channel::Second, Channel::Main),
            (Archetype::ModernHighGain, Channel::Main, Channel::Second),
            (Archetype::AmericanLead, Channel::Second, Channel::Main),
            (Archetype::BoutiqueLead, Channel::Main, Channel::Second),
            (Archetype::CaliforniaLead, Channel::Main, Channel::Second),
            (Archetype::BavarianLead, Channel::Main, Channel::Third),
            (Archetype::BavarianLead, Channel::Third, Channel::Second),
        ] {
            let (from, to) = ((archetype, from), (archetype, to));
            let y = run(from, to);
            let step = |r: &[f32]| r.windows(2).fold(0.0f32, |m, w| m.max((w[1] - w[0]).abs()));
            let steady = step(&y[12_000..24_000]).max(step(&y[60_000..]));
            assert!(step(&y[24_000..60_000]) <= steady * 1.5, "{from:?} {to:?}");
            let change = 24_000 + (sr * CHANNEL_DOWN_MS * 1e-3) as usize;
            assert!(
                y[change..change + 8]
                    .iter()
                    .all(|v| v.abs() < 0.01 * rms(&y))
            );
            let settled = rms(&y[60_000..]) / rms(&run(to, to)[60_000..]);
            assert!((settled - 1.0).abs() < 0.02, "{from:?} {to:?}: {settled}");
        }
    }

    #[test]
    fn oversamples_by_default() {
        let amp = Amp::new(48_000.0);
        assert_eq!(amp.oversampling(), Factor::X4);
        assert_eq!(amp.internal_rate(), 192_000.0);
    }

    #[test]
    fn oversampling_follows_the_host_rate() {
        for (rate, factor) in [
            (44_100.0, Factor::X4),
            (96_000.0, Factor::X2),
            (192_000.0, Factor::X1),
        ] {
            let mut amp = Amp::new(48_000.0);
            amp.set_sample_rate(rate);
            assert_eq!(amp.oversampling(), factor);
        }
    }

    /// Hard chords struck every 0.3 s, everything at 10, into the loudspeaker: the output must
    /// stay finite and bounded in every archetype (a diverging solver would blow up or go
    /// silent in a live set).
    #[test]
    fn survives_hard_attacks_flat_out() {
        let sr = 48_000.0;
        let freqs = [82.4f32, 110.0, 146.8, 196.0, 246.9, 329.6];
        for (archetype, channel) in [
            (Archetype::AmericanClean, Channel::Main),
            (Archetype::BritishChime, Channel::Main),
            (Archetype::BritishCrunch, Channel::Main),
            (Archetype::BritishLead, Channel::Main),
            (Archetype::BritishChime, Channel::Second),
            (Archetype::BritishCrunch, Channel::Second),
            (Archetype::ModernHighGain, Channel::Second),
            (Archetype::ModernHighGain, Channel::SecondClean),
            (Archetype::AmericanLead, Channel::Second),
            (Archetype::AmericanLead, Channel::SecondClean),
            (Archetype::BoutiqueLead, Channel::Second),
            (Archetype::CaliforniaLead, Channel::Second),
            (Archetype::RectifiedLead, Channel::Second),
            (Archetype::RectifiedLead, Channel::SecondClean),
            (Archetype::BavarianLead, Channel::Main),
            (Archetype::BavarianLead, Channel::Second),
            (Archetype::BavarianLead, Channel::Third),
        ] {
            let mut amp = Amp::new(sr);
            amp.set_controls(Controls {
                archetype,
                channel,
                gain: 1.0,
                bass: 1.0,
                mid: 1.0,
                treble: 1.0,
                presence: 1.0,
                master: 1.0,
                ..Controls::default()
            });
            amp.reset();
            let mut x: Vec<f32> = (0..(sr * 2.0) as usize)
                .map(|i| {
                    let t = i as f32 / sr;
                    let env = (-(t % 0.3) * 6.0).exp();
                    0.4 * env * freqs.iter().map(|f| (TAU * f * t).sin()).sum::<f32>()
                })
                .collect();
            for block in x.chunks_mut(64) {
                amp.process(block);
            }
            let peak = x.iter().fold(0.0f32, |m, v| m.max(v.abs()));
            assert!(x.iter().all(|v| v.is_finite()), "{archetype:?}");
            // Without the archetype's output level the plates stay within about twice B+.
            let level = 10f32.powf(Chain::for_channel(archetype, channel).level_db as f32 / 20.0);
            assert!(peak < 2.0 * level, "{archetype:?}: peak {peak}");
            assert!(
                rms(&x[x.len() / 2..]) > 0.05 * level,
                "{archetype:?}: went quiet"
            );
        }
    }

    /// How much the low end of a palm-muted low E swells after the attack, against the highs:
    /// (attack over 40–80 ms) of the band above 600 Hz minus the same for the band below
    /// 120 Hz, in dB. Higher is spongier.
    #[test]
    fn the_clean_power_amp_never_clicks() {
        // The clean archetype's cold, mismatched pair under heavy feedback: where a tube cuts
        // off the loop gain jumps, and an unsettled feedback solve leaves a click.
        let sr = 48_000.0;
        let mut amp = Amp::new(sr);
        amp.set_controls(Controls {
            archetype: Archetype::AmericanClean,
            gain: 0.6,
            bass: 0.4,
            mid: 0.7,
            treble: 0.6,
            presence: 0.2,
            ..Controls::default()
        });
        amp.reset();
        let mut worst = 0.0f32;
        for level in [0.1f32, 0.3, 1.0] {
            let mut x: Vec<f32> = (0..(sr * 0.4) as usize)
                .map(|i| {
                    let t = i as f32 / sr;
                    let note = (TAU * 82.4 * t).sin() + 0.6 * (TAU * 247.0 * t).sin();
                    level * (-t * 5.0).exp() * note
                })
                .collect();
            amp.process(&mut x);
            let top = x.iter().fold(0.0f32, |m, v| m.max(v.abs()));
            let jump = x
                .windows(3)
                .fold(0.0f32, |m, w| m.max((w[0] - 2.0 * w[1] + w[2]).abs()));
            worst = worst.max(jump / top);
        }
        // A clipped edge reaches about 0.3; a click jumps by the whole swing.
        assert!(worst < 0.5, "{worst}");
    }

    /// The capacitor into the volume pot is 3 dB down at its corner, whatever rate it runs at.
    #[test]
    fn the_volume_coupling_cuts_the_lows_at_its_corner() {
        let level = |hz: f32, factor, chain: Option<Chain>| {
            let mut amp = Amp::new(48_000.0);
            amp.set_controls(Controls {
                archetype: Archetype::BavarianLead,
                channel: Channel::Second,
                ..Controls::default()
            });
            amp.set_tuning(Archetype::BavarianLead, chain);
            amp.set_oversampling(factor);
            amp.reset();
            let mut x = sine(hz, 1e-3, 1.0, 48_000.0);
            amp.process(&mut x);
            20.0 * rms(&x[24_000..]).log10()
        };
        let without = Chain {
            volume_coupling: None,
            ..Chain::BAVARIAN_CLEAN
        };
        for factor in [Factor::X2, Factor::X8] {
            let cut = |hz| level(hz, factor, None) - level(hz, factor, Some(without));
            assert!((cut(187.0) + 3.0).abs() < 0.3, "{}", cut(187.0));
            assert!(cut(2_000.0).abs() < 0.2, "{}", cut(2_000.0));
        }
    }

    fn bass_swell(archetype: Archetype, gain: f32, master: f32) -> f32 {
        let sr = 48_000.0;
        let mut x: Vec<f32> = (0..(sr * 0.3) as usize)
            .map(|i| {
                let t = i as f32 / sr;
                let note: f32 = [1.0f32, 0.5, 0.33, 0.25]
                    .iter()
                    .enumerate()
                    .map(|(k, g)| g * (TAU * 82.4 * (k + 1) as f32 * t).sin())
                    .sum();
                0.5 * (-t * 12.0).exp() * note
            })
            .collect();
        let mut amp = Amp::new(sr);
        amp.set_controls(Controls {
            archetype,
            gain,
            master,
            ..Controls::default()
        });
        amp.reset();
        amp.process(&mut x);
        let lowpass = |x: &[f32], hz: f32| {
            let a = 1.0 - (-TAU * hz / sr).exp();
            let (mut y1, mut y2) = (0.0, 0.0);
            x.iter()
                .map(|&v| {
                    y1 += a * (v - y1);
                    y2 += a * (y1 - y2);
                    y2
                })
                .collect::<Vec<f32>>()
        };
        let punch = |v: &[f32]| {
            let at = |a: f32, b: f32| rms(&v[(a * sr) as usize..(b * sr) as usize]);
            20.0 * (at(0.0, 0.015) / at(0.04, 0.08)).log10()
        };
        let low = lowpass(&x, 120.0);
        let high: Vec<f32> = x
            .iter()
            .zip(lowpass(&x, 600.0))
            .map(|(a, b)| a - b)
            .collect();
        punch(&high) - punch(&low)
    }

    #[test]
    fn british_lead_keeps_the_bass_tight_until_the_master_is_up() {
        // With the master up to halfway the Lead's drive comes from its preamp and the low end
        // barely swells; above it the power amp joins in and the lows bloom. (It used to be
        // compared with the Crunch, but NAM captures of a 1959 made the Crunch as tight.) What swells
        // at any master is the speaker's resonance, which the drawing's feedback leaves ringing.
        let low = [0.3, 0.5].map(|master| bass_swell(Archetype::BritishLead, 0.7, master));
        let high = bass_swell(Archetype::BritishLead, 0.7, 0.6);
        for swell in low {
            assert!(swell < 1.6, "{low:?}");
            assert!(high > swell + 0.5, "{low:?} {high}");
        }
    }

    #[test]
    fn silence_stays_silent() {
        let mut amp = Amp::new(44_100.0);
        let mut block = vec![0.0f32; 4_410];
        amp.process(&mut block);
        assert!(block.iter().all(|&s| s.abs() < 1e-6), "{:?}", &block[..8]);
    }

    #[test]
    fn recovers_quickly_after_a_hard_note() {
        // A hard note shifts the bias; the sound after it must not drop out while it recovers.
        let sr = 48_000.0;
        for archetype in Archetype::ALL {
            let controls = Controls {
                archetype,
                gain: 0.6,
                master: 0.8,
                ..Controls::default()
            };
            let soft = |amp: &mut Amp| {
                let mut x = sine(220.0, 0.2, 0.6, sr);
                for c in x.chunks_mut(256) {
                    amp.process(c);
                }
                // From 100 ms after the hard note on.
                rms(&x[(0.1 * sr) as usize..])
            };
            let mut fresh = Amp::new(sr);
            fresh.set_controls(controls);
            fresh.reset();
            let steady = soft(&mut fresh);
            let mut hit = Amp::new(sr);
            hit.set_controls(controls);
            hit.reset();
            let mut hard = sine(110.0, 2.5, 0.3, sr);
            for c in hard.chunks_mut(256) {
                hit.process(c);
            }
            let after = soft(&mut hit);
            let drop = 20.0 * (after / steady).log10();
            assert!(
                drop > -3.0,
                "{archetype:?}: {drop:.1} dB after the hard note"
            );
        }
    }

    fn render(controls: Controls, input: f32) -> Vec<f32> {
        let mut amp = Amp::new(48_000.0);
        amp.set_controls(controls);
        amp.reset();
        let mut x = sine(220.0, input, 0.5, 48_000.0);
        amp.process(&mut x);
        x.split_off(12_000)
    }

    /// Harmonics 2–6 over the fundamental of a 220 Hz tone.
    fn thd(x: &[f32]) -> f32 {
        let n = x.len() as f32;
        let level = |f: f32| {
            let c = 2.0 * (TAU * f / 48_000.0).cos();
            let (mut s1, mut s2) = (0.0f32, 0.0f32);
            for (i, &v) in x.iter().enumerate() {
                let w = 0.5 - 0.5 * (TAU * i as f32 / n).cos();
                let s0 = v * w + c * s1 - s2;
                s2 = s1;
                s1 = s0;
            }
            (s1 * s1 + s2 * s2 - c * s1 * s2).sqrt()
        };
        let h: Vec<f32> = (1..=6).map(|k| level(220.0 * k as f32)).collect();
        (h[1..].iter().map(|v| v * v).sum::<f32>()).sqrt() / h[0]
    }

    #[test]
    fn gain_knob_raises_the_level_and_saturates() {
        for archetype in [
            Archetype::BritishCrunch,
            Archetype::BritishChime,
            Archetype::BritishLead,
        ] {
            let level = |gain: f32| {
                // Master low: the power amp stays clean and the preamp is what saturates.
                let controls = Controls {
                    archetype,
                    gain,
                    master: 0.1,
                    ..Controls::default()
                };
                rms(&render(controls, 0.3))
            };
            let (low, mid, high) = (level(0.1), level(0.5), level(1.0));
            assert!(low < mid && mid < high, "{archetype:?}: {low} {mid} {high}");
            // Saturation: ten times the drive (40 dB on the pot) gives far less than 40 dB more.
            assert!(
                20.0 * (high / mid).log10() < 15.0,
                "{archetype:?}: {mid} {high}"
            );
        }
    }

    #[test]
    fn american_clean_stays_cleaner_than_british_crunch() {
        // The Twin's tone stack sits between the stages and its loss keeps the second one clean.
        // At a strummed level: NAM captures of a Twin at Volume 6 stay clean up to about 20 dB
        // below where a Plexi's start to clip, and both clip hard at louder inputs.
        let at = |archetype| {
            let controls = Controls {
                archetype,
                gain: 0.7,
                ..Controls::default()
            };
            thd(&render(controls, 0.02))
        };
        let (clean, crunch) = (at(Archetype::AmericanClean), at(Archetype::BritishCrunch));
        assert!(clean * 3.0 < crunch, "clean {clean}, crunch {crunch}");
    }

    #[test]
    fn tone_knobs_shape_every_archetype() {
        for archetype in Archetype::ALL {
            let band = |bass: f32, treble: f32, hz: f32| {
                let controls = Controls {
                    archetype,
                    gain: 0.2,
                    bass,
                    treble,
                    ..Controls::default()
                };
                let mut amp = Amp::new(48_000.0);
                amp.set_controls(controls);
                amp.reset();
                // Soft: the power amps with no Master clip early.
                let mut x = sine(hz, 0.002, 0.5, 48_000.0);
                amp.process(&mut x);
                rms(&x[12_000..])
            };
            assert!(
                band(1.0, 0.5, 100.0) > 2.0 * band(0.0, 0.5, 100.0),
                "{archetype:?} bass"
            );
            // The Rectified Lead's Presence shunts the stack's treble: its knob reaches less far.
            let least = if archetype == Archetype::RectifiedLead {
                1.7
            } else {
                2.0
            };
            let reach = band(0.5, 1.0, 4_000.0) / band(0.5, 0.0, 4_000.0);
            assert!(reach > least, "{archetype:?} treble: {reach}");
        }
    }

    /// Level of a 0.02 V tone through the amp.
    fn tone(controls: Controls, hz: f32) -> f32 {
        let mut amp = Amp::new(48_000.0);
        amp.set_controls(controls);
        amp.reset();
        let mut x = sine(hz, 0.02, 0.5, 48_000.0);
        amp.process(&mut x);
        rms(&x[12_000..])
    }

    #[test]
    fn presence_brightens_every_archetype_that_has_it() {
        // The American Clean's original has none.
        for archetype in Archetype::ALL
            .into_iter()
            .filter(|&a| a != Archetype::AmericanClean)
        {
            let at = |presence: f32, hz: f32| {
                let controls = Controls {
                    archetype,
                    gain: 0.2,
                    master: 0.2,
                    presence,
                    ..Controls::default()
                };
                tone(controls, hz)
            };
            let tilt = |p: f32| at(p, 6_000.0) / at(p, 500.0);
            assert!(tilt(1.0) > 1.4 * tilt(0.0), "{archetype:?}");
        }
    }

    #[test]
    fn master_pushes_the_power_amp_into_saturation() {
        // The Clean keeps so much headroom that it needs a hotter preamp to get there.
        for (archetype, gain, input) in [
            (Archetype::BritishChime, 0.3, 0.05),
            (Archetype::BritishCrunch, 0.3, 0.05),
            (Archetype::BritishLead, 0.3, 0.05),
            (Archetype::AmericanClean, 0.8, 0.3),
        ] {
            let at = |master: f32| {
                let controls = Controls {
                    archetype,
                    gain,
                    master,
                    ..Controls::default()
                };
                thd(&render(controls, input))
            };
            let (low, high) = (at(0.1), at(1.0));
            assert!(
                high > 3.0 * low,
                "{archetype:?}: master 1 {high}, master 10 {low}"
            );
        }
    }

    #[test]
    fn output_level_settles_without_jumping() {
        let mut amp = Amp::new(48_000.0);
        let mut x = sine(220.0, 0.1, 0.5, 48_000.0);
        amp.process(&mut x);
        let before = rms(&x[12_000..]);
        amp.set_controls(Controls {
            output_db: -6.0,
            ..Controls::default()
        });
        let mut y = sine(220.0, 0.1, 0.5, 48_000.0);
        amp.process(&mut y);
        let after = rms(&y[12_000..]);
        assert!(
            (20.0 * (after / before).log10() + 6.0).abs() < 0.2,
            "{before} {after}"
        );
    }

    #[test]
    fn harder_picking_breaks_up_more() {
        // The touch: at the same settings a soft note stays cleaner than a hard one.
        let controls = Controls {
            gain: 0.4,
            ..Controls::default()
        };
        let soft = thd(&render(controls, 0.02));
        let hard = thd(&render(controls, 0.5));
        assert!(hard > soft * 5.0, "soft {soft}, hard {hard}");
    }

    #[test]
    fn controls_are_clamped() {
        let mut amp = Amp::new(48_000.0);
        amp.set_controls(Controls {
            gain: 3.0,
            bass: f32::NAN,
            ..Controls::default()
        });
        assert_eq!(amp.controls().gain, 1.0);
        assert_eq!(amp.controls().bass, 0.5);
    }

    /// Bright at Volume 8 on the captured Twin: about 5 dB at 8 kHz, 2 to 3 at 4 kHz.
    #[test]
    fn the_twins_bright_matches_its_captures() {
        let chain = Chain::AMERICAN_CLEAN;
        let [_, pf] = chain.bright.unwrap();
        let gain = |pf: f64, hz: f64| chain.stack.grid_gain([0.5; 3], 0.8, pf * 1e-12, hz);
        for (hz, want) in [(200.0, 0.0), (4_000.0, 2.3), (8_000.0, 5.0)] {
            let boost = 20.0 * (gain(pf, hz) / gain(0.0, hz)).log10();
            assert!((boost - want).abs() < 1.0, "{hz} Hz: {boost} dB");
        }
    }

    /// Bright on an added channel lifts the highs, also when it is thrown while playing.
    #[test]
    fn an_added_channel_has_its_bright_switch() {
        let sr = 48_000.0;
        for (archetype, channel) in [
            (Archetype::ModernHighGain, Channel::Second),
            (Archetype::ModernHighGain, Channel::SecondClean),
            (Archetype::AmericanLead, Channel::Second),
            (Archetype::AmericanLead, Channel::SecondClean),
            (Archetype::BoutiqueLead, Channel::Second),
            (Archetype::CaliforniaLead, Channel::Second),
        ] {
            let level = |from: Bright, to: Bright| {
                let controls = |bright| Controls {
                    archetype,
                    channel,
                    gain: 0.3,
                    bright,
                    ..Controls::default()
                };
                let mut amp = Amp::new(sr);
                amp.set_controls(controls(from));
                amp.reset();
                let mut x = sine(4_000.0, 0.01, 0.6, sr);
                let (before, after) = x.split_at_mut(9_600);
                amp.process(before);
                amp.set_controls(controls(to));
                amp.process(after);
                rms(&x[19_200..])
            };
            let (off, on) = (
                level(Bright::Off, Bright::Off),
                level(Bright::Full, Bright::Full),
            );
            assert!(on > 1.5 * off, "{archetype:?} {channel:?}: {off} {on}");
            let thrown = level(Bright::Off, Bright::Full);
            assert!((thrown / on - 1.0).abs() < 0.02, "{archetype:?}: {thrown}");
        }
    }

    /// Each switch and the low-end knob are heard on the amps that have them, and only there.
    #[test]
    fn added_controls_belong_to_their_amps() {
        use Archetype::*;
        let run = |c: Controls| {
            let mut amp = Amp::new(48_000.0);
            amp.set_controls(c);
            amp.reset();
            let mut out: Vec<f32> = (0..4_800)
                .map(|i| {
                    let t = i as f32 / 48_000.0 * std::f32::consts::TAU;
                    0.05 * ((110.0 * t).sin() + (3_000.0 * t).sin())
                })
                .collect();
            amp.process(&mut out);
            out
        };
        for archetype in Archetype::ALL {
            let base = Controls {
                archetype,
                ..Controls::default()
            };
            let plain = run(base);
            for (changed, has) in [
                (
                    Controls {
                        resonance: 0.7,
                        ..base
                    },
                    matches!(
                        archetype,
                        ModernHighGain | AmericanLead | BoutiqueLead | BavarianLead
                    ),
                ),
                (
                    Controls {
                        bright: Bright::Full,
                        ..base
                    },
                    matches!(
                        archetype,
                        AmericanClean | BoutiqueCrunch | CaliforniaLead | BavarianLead
                    ),
                ),
                (
                    Controls {
                        vintage: true,
                        ..base
                    },
                    archetype == RectifiedLead,
                ),
                (
                    Controls {
                        tube_rectifier: true,
                        ..base
                    },
                    archetype == RectifiedLead,
                ),
                (
                    Controls {
                        lead_drive: 0.8,
                        ..base
                    },
                    archetype == CaliforniaLead,
                ),
                (
                    Controls {
                        lead_master: 0.8,
                        ..base
                    },
                    archetype == CaliforniaLead,
                ),
                (
                    Controls {
                        eq_db: [0.0, 0.0, -6.0, 0.0, 0.0],
                        ..base
                    },
                    archetype == CaliforniaLead,
                ),
                (
                    Controls {
                        low_input: true,
                        ..base
                    },
                    !matches!(
                        archetype,
                        BritishLead
                            | BoutiqueCrunch
                            | AmericanLead
                            | BoutiqueLead
                            | CaliforniaLead
                            | RectifiedLead
                            | BavarianLead
                    ),
                ),
                (
                    Controls {
                        structure: true,
                        ..base
                    },
                    archetype == BavarianLead,
                ),
                (
                    Controls {
                        boost: true,
                        ..base
                    },
                    archetype == BavarianLead,
                ),
            ] {
                assert_eq!(run(changed) != plain, has, "{archetype:?} {changed:?}");
            }
        }
        // Where two 68k resistors halve the guitar, the low input is the high one 6 dB down.
        let twin = Controls {
            archetype: AmericanClean,
            ..Controls::default()
        };
        let low = run(Controls {
            low_input: true,
            ..twin
        });
        let halved = run(Controls {
            input_db: -20.0 * 2f32.log10(),
            ..twin
        });
        for (a, b) in low.iter().zip(&halved) {
            assert!((a - b).abs() < 1e-5, "{a} {b}");
        }
    }

    #[test]
    fn jumped_inputs_add_lows_on_the_crunch_only() {
        // An open low E: the normal channel's 22 nF passes what the bright channel's 2.2 nF
        // cuts, so the jumped Crunch has more of it. Styles without a second channel ignore it.
        let sr = 48_000.0;
        let low_e = |archetype, jumped| {
            let mut x: Vec<f32> = (0..(sr * 0.5) as usize)
                .map(|i| 0.05 * (TAU * 82.4 * i as f32 / sr).sin())
                .collect();
            let mut amp = Amp::new(sr);
            amp.set_controls(Controls {
                archetype,
                gain: 0.3,
                jumped,
                ..Controls::default()
            });
            amp.reset();
            amp.process(&mut x);
            rms(&x[x.len() / 2..])
        };
        let crunch = 20.0
            * (low_e(Archetype::BritishCrunch, true) / low_e(Archetype::BritishCrunch, false))
                .log10();
        assert!(crunch > 3.0, "crunch {crunch} dB");
        assert_eq!(
            low_e(Archetype::BritishLead, true),
            low_e(Archetype::BritishLead, false)
        );
    }

    /// A loud steady note into the Crunch, set like the NAM Plexi capture: the second triode's
    /// grid current must not hold it in cutoff, which turns the wave into a half-wave and the
    /// second harmonic up to the fundamental (the capture keeps it near −22 dB).
    #[test]
    fn loud_notes_do_not_block_the_crunch_second_triode() {
        let sr = 48_000.0;
        let mut amp = Amp::new(sr);
        amp.set_controls(Controls {
            archetype: Archetype::BritishCrunch,
            gain: 0.8,
            bass: 0.0,
            mid: 0.8,
            treble: 0.8,
            presence: 0.0,
            // The capture is of a preamp: keep the power amp out of its clipping.
            master: 0.1,
            input_db: -1.6,
            ..Controls::default()
        });
        amp.reset();
        let mut warm = vec![0f32; 48_000];
        amp.process(&mut warm);
        let f = 880.0f32;
        let mut x = sine(f, 0.126, 0.5, sr);
        amp.process(&mut x);
        let tail = &x[x.len() / 2..];
        let level = |h: f32| {
            let w = TAU * f * h / sr;
            let n = tail.len() as f32;
            let (c, s) = tail.iter().enumerate().fold((0.0, 0.0), |(c, s), (i, &v)| {
                let hann = 0.5 - 0.5 * (TAU * i as f32 / (n - 1.0)).cos();
                let p = w * i as f32;
                (c + v * hann * p.cos(), s + v * hann * p.sin())
            });
            c.hypot(s)
        };
        let h2 = 20.0 * (level(2.0) / level(1.0)).log10();
        assert!(h2 < -14.0, "second harmonic {h2:.1} dB");
    }

    /// Two palm-muted low E's, made up: the input of `spice/crunch_chain.cir`, at `sr`.
    fn palm_mutes(sr: f64, samples: usize) -> Vec<f32> {
        let hit = |t: f64| {
            if t <= 0.0 {
                return 0.0;
            }
            let string: f64 = (1..=6)
                .map(|k| (k as f64 * 517.8 * t).sin() / k as f64)
                .sum();
            0.55 * (1.0 - (-t / 0.5e-3).exp()) * (-t / 30e-3).exp() * string
        };
        (0..samples)
            .map(|i| i as f64 / sr)
            .map(|t| (hit(t - 5e-3) + hit(t - 55e-3)) as f32)
            .collect()
    }

    /// The whole Crunch, guitar to loudspeaker, on hard hits, against the same circuit in ngspice
    /// (`spice/crunch_chain.cir`): the stages' own tests cannot see an error in how they meet.
    #[test]
    fn matches_ngspice_on_hard_hits() {
        // No oversampling at this rate, so no filters between the two.
        let sr = 192_000.0;
        let mut amp = Amp::new(sr);
        amp.set_controls(Controls {
            archetype: Archetype::BritishCrunch,
            ..Controls::default()
        });
        amp.reset();
        assert_eq!(amp.oversampling(), Factor::X1);
        let mut x = palm_mutes(sr as f64, 19_200);
        for block in x.chunks_mut(256) {
            amp.process(block);
        }
        // Back to volts on half the primary: undo the output scale and the DC block.
        let volts = 1.0 / (0.5 / amp.power.values().b_plus * amp.level_trim);
        let (mut y1, mut half) = (0.0, 0.0);
        let ours: Vec<f64> = x
            .iter()
            .map(|&y| {
                half += y as f64 - amp.dc_block.r * y1;
                y1 = y as f64;
                half * volts
            })
            .collect();
        let want: Vec<f64> = include_str!("../../spice/crunch_chain.txt")
            .split_whitespace()
            .map(|v| v.parse().unwrap())
            .collect();
        assert_eq!(want.len(), 800);
        let rms = |x: &mut dyn Iterator<Item = f64>| (x.map(|v| v * v).sum::<f64>() / 800.0).sqrt();
        let error = rms(&mut ours.iter().step_by(24).zip(&want).map(|(a, b)| a - b));
        let signal = rms(&mut want.iter().copied());
        // 5.2%, nearly all from the phase inverter: its plates' load is taken as linear and its
        // capacitors one sample late. The rest of the amp is within 0.13%.
        assert!(
            error < 0.07 * signal,
            "{error:.2} V off, on {signal:.0} V RMS"
        );
    }
}
