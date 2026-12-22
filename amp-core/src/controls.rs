use crate::{Archetype, GateControls, OverdriveControls};

/// The controls every archetype shares.
///
/// Knobs are normalised to `0.0..=1.0` (a real amp's 0–10); each archetype maps them onto its own
/// circuit so that noon sounds typical of that amp. Values outside the range are clamped.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Controls {
    pub archetype: Archetype,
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
            overdrive: OverdriveControls::default(),
            amp_on: true,
            gate: GateControls::default(),
        }
    }
}

impl Controls {
    /// The same controls with the knobs the original panel lacks held at noon, so the panel can
    /// leave them out. Applied by the plugin and the app, not by [`crate::Amp`]: the
    /// calibration tools still move them.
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
            Archetype::BritishCrunch => Self {
                master: 0.5,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn absent_knobs_stay_at_noon() {
        let moved = |archetype| Controls {
            archetype,
            mid: 0.9,
            presence: 0.9,
            master: 0.9,
            ..Controls::default()
        };
        let clean = moved(Archetype::AmericanClean).without_absent_knobs();
        assert_eq!((clean.presence, clean.master, clean.mid), (0.5, 0.5, 0.9));
        let chime = moved(Archetype::BritishChime).without_absent_knobs();
        assert_eq!((chime.mid, chime.master, chime.presence), (0.5, 0.5, 0.9));
        let lead = moved(Archetype::BritishLead);
        assert_eq!(lead.without_absent_knobs(), lead);
    }
}
