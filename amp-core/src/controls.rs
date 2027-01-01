use crate::{Archetype, GateControls, OverdriveControls};

/// A Bright switch's positions. One with two has no `Mild`: it plays as `Full`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Bright {
    #[default]
    Off,
    /// The smaller capacitor: only the top end.
    Mild,
    /// The larger one: down into the mids.
    Full,
}

impl Bright {
    pub const ALL: [Self; 3] = [Self::Off, Self::Mild, Self::Full];
}

/// Which of the amp's channels plays ([`crate::Chain::for_channel`]). On archetypes with only one
/// it is always the main one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Channel {
    /// The one the archetype is named after.
    #[default]
    Main,
    Second,
    /// The second one with its mode switch on Clean, where it has one.
    SecondClean,
    /// The Bavarian Lead's red channel.
    Third,
}

impl Channel {
    /// From a panel's two switches: which channel, and the second one's mode.
    pub fn from_switches(second: bool, clean: bool) -> Self {
        match (second, clean) {
            (false, _) => Self::Main,
            (true, false) => Self::Second,
            (true, true) => Self::SecondClean,
        }
    }
}

/// The controls every archetype shares.
///
/// Knobs are normalised to `0.0..=1.0` (a real amp's 0–10); each archetype maps them onto its own
/// circuit so that noon sounds typical of that amp. Values outside the range are clamped.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Controls {
    pub archetype: Archetype,
    /// The knobs here are this channel's: hosts keep the other's and send them when it changes.
    pub channel: Channel,
    /// Preamp drive.
    pub gain: f32,
    pub bass: f32,
    pub mid: f32,
    pub treble: f32,
    /// Power-amp treble. On the British Chime it stands in for the Cut control, inverted.
    pub presence: f32,
    /// Power-amp drive: compression and supply sag come from here.
    pub master: f32,
    /// Input trim in dB, before the amp: brings an audio interface's level to a guitar's volts
    /// (a sample of 1.0 is 1 V at 0 dB).
    pub input_db: f32,
    /// Output level in dB. Does not change the sound.
    pub output_db: f32,
    /// Load the power amp with a simulated loudspeaker impedance instead of a resistor.
    pub speaker_load: bool,
    /// Feed the guitar to both channels, as on a 1959 with its inputs jumped. Only archetypes
    /// with a second channel ([`crate::Chain::jumped`]) hear it.
    pub jumped: bool,
    /// Low end of the power amp's feedback: Resonance, Depth or Thump. Only archetypes with the
    /// control ([`crate::Lows::knob`]) hear it; 0 takes nothing away from the feedback.
    pub resonance: f32,
    /// The second gain pot, on archetypes with one ([`crate::Chain::lead_drive`]).
    pub lead_drive: f32,
    /// The lead channel's own volume before the Master, on the same archetypes.
    pub lead_master: f32,
    /// The amp's own five-band equalizer, in dB ([`crate::Chain::eq`]).
    pub eq_db: [f32; crate::AMP_EQ_BANDS],
    /// The switch that puts a capacitor across the Gain pot ([`crate::Chain::bright`]).
    pub bright: Bright,
    /// Keep the power amp's feedback in (Vintage) instead of out (Modern), on archetypes with the
    /// switch ([`crate::PowerValues::feedback_switch`]).
    pub vintage: bool,
    /// Rectify with tubes instead of diodes, on archetypes with the switch
    /// ([`crate::PowerValues::tube_rectifier`]).
    pub tube_rectifier: bool,
    /// The Bavarian Lead's Structure switch on High: more gain and lows in the second lead stage.
    pub structure: bool,
    /// The Bavarian Lead's gain boost ([`crate::Chain::for_controls`]).
    pub boost: bool,
    /// Plug into the low-sensitivity input ([`crate::Chain::low_input`]).
    pub low_input: bool,
    /// The overdrive pedal in front of the amp.
    pub overdrive: OverdriveControls,
    /// The amp on, or bypassed: off, the guitar (after the pedal) passes clean.
    pub amp_on: bool,
    /// The In block's noise gate, before the pedal.
    pub gate: GateControls,
}

impl Default for Controls {
    fn default() -> Self {
        Self {
            archetype: Archetype::default(),
            channel: Channel::Main,
            gain: 0.5,
            bass: 0.5,
            mid: 0.5,
            treble: 0.5,
            presence: 0.5,
            master: 0.5,
            input_db: 0.0,
            output_db: 0.0,
            speaker_load: true,
            jumped: false,
            resonance: 0.0,
            lead_drive: 0.5,
            lead_master: 0.5,
            eq_db: [0.0; crate::AMP_EQ_BANDS],
            bright: Bright::Off,
            vintage: false,
            tube_rectifier: false,
            structure: false,
            boost: false,
            low_input: false,
            overdrive: OverdriveControls::default(),
            amp_on: true,
            gate: GateControls::default(),
        }
    }
}

impl Controls {
    /// The same controls with the knobs the original panel lacks held at noon, so the panel can
    /// leave them out. Applied by the plugin, the app and the tools that judge an amp against its
    /// captures, not by [`crate::Amp`]: `amp-cli render` still moves them.
    pub fn without_absent_knobs(self) -> Self {
        match self.archetype {
            Archetype::BritishChime => Self {
                mid: 0.5,
                master: 0.5,
                ..self
            },
            Archetype::AmericanClean => Self {
                presence: 0.5,
                master: 0.5,
                ..self
            },
            Archetype::BritishCrunch | Archetype::BoutiqueCrunch => Self {
                master: 0.5,
                ..self
            },
            // Their other amp's knobs: the red channel uses the network they turn.
            Archetype::BavarianLead => Self {
                lead_drive: 0.5,
                lead_master: 0.5,
                ..self
            },
            _ => self,
        }
    }

    /// The same controls with every knob clamped to its range.
    pub fn clamped(self) -> Self {
        let knob = |v: f32| if v.is_nan() { 0.5 } else { v.clamp(0.0, 1.0) };
        Self {
            gain: knob(self.gain),
            bass: knob(self.bass),
            mid: knob(self.mid),
            treble: knob(self.treble),
            presence: knob(self.presence),
            master: knob(self.master),
            lead_drive: knob(self.lead_drive),
            lead_master: knob(self.lead_master),
            eq_db: self.eq_db.map(|db| {
                if db.is_nan() {
                    0.0
                } else {
                    db.clamp(-crate::AMP_EQ_RANGE_DB, crate::AMP_EQ_RANGE_DB)
                }
            }),
            resonance: if self.resonance.is_nan() {
                0.0
            } else {
                self.resonance.clamp(0.0, 1.0)
            },
            input_db: if self.input_db.is_nan() {
                0.0
            } else {
                self.input_db.clamp(-24.0, 36.0)
            },
            overdrive: OverdriveControls {
                drive: knob(self.overdrive.drive),
                tone: knob(self.overdrive.tone),
                bass: knob(self.overdrive.bass),
                level: knob(self.overdrive.level),
                ..self.overdrive
            },
            output_db: if self.output_db.is_nan() {
                0.0
            } else {
                self.output_db.clamp(-60.0, 24.0)
            },
            gate: self.gate.clamped(),
            ..self
        }
    }
}
