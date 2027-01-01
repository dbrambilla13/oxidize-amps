//! Which stages each archetype puts in its preamp, in which order, with which values.

use crate::{
    Archetype, Channel, Controls, FeedbackValues, InverterValues, NormalChannel, PowerValues,
    StageValues, Taper, ToneStackValues, Tube, VolumeValues,
};

/// An archetype's chain: first triode, Gain pot, second triode, an optional third triode, then
/// either the tone stack alone (between the first two triodes when `stack_first`) or a cathode
/// follower driving it; then the Master pot and the power amp.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Chain {
    pub v1: StageValues,
    /// The second channel, on archetypes whose inputs can be jumped ([`crate::Controls::jumped`]).
    pub jumped: Option<Jumped>,
    pub v2: StageValues,
    /// The Gain pot goes straight to the power amp: `v1` and `volume` are the whole preamp, the
    /// stages after them, the follower and the stack are not there.
    pub direct: bool,
    /// A third gain stage after the second (the British Lead's), coupled through its own
    /// capacitor and grid leak.
    pub v3: Option<StageValues>,
    /// A fourth gain stage after the third, on high-gain archetypes. Needs `v3`.
    pub v4: Option<StageValues>,
    /// A second gain pot (Lead Drive) between the second and third stages, set by
    /// [`crate::Controls::lead_drive`]. Needs a `v3` with no `cin`: its grid hangs off the network.
    pub lead_drive: Option<VolumeValues>,
    /// A fifth gain stage after the fourth. Needs `v4`.
    pub v5: Option<StageValues>,
    /// A sixth stage after the fifth, driving the tone stack. Needs `v5`.
    pub v6: Option<StageValues>,
    /// The first and last stage, numbered as in `fast`, to run at twice the rate around them with every
    /// [`crate::Oversampling`]. For an amp over the limits of `tests/aliasing.rs`: it costs CPU.
    pub doubled: Option<[usize; 2]>,
    /// A gain stage after the Master, before the phase inverter.
    pub recovery: Option<StageValues>,
    /// A cathode follower with its grid on the last gain stage's plate and its plate on the same
    /// supply, driving the tone stack: its cathode resistor, in ohms.
    pub follower: Option<f64>,
    /// The Gain pot as a circuit (coupling, bright capacitor, mixer). `None`: it is in the stack
    /// ([`ToneStackValues::gain_pot`]).
    pub volume: Option<VolumeValues>,
    pub stack: ToneStackValues,
    /// The Bright switch: a capacitor it adds to the Gain pot's circuit ([`crate::Volume::set_bright`],
    /// [`crate::ToneStack::set_bright`]), in pF at [`crate::Bright::Mild`] and `Full`.
    pub bright: Option<[f64; 2]>,
    /// Has a low-sensitivity input: two 68k resistors halve the guitar. shortcut: the pickup's
    /// extra loading (136k instead of 1M) is left out, the DI was recorded into a high
    /// impedance; model the pickup to add it.
    pub low_input: bool,
    /// How much of the power amp's feedback this channel puts in, where it is not the player's
    /// Vintage switch ([`crate::PowerAmp::set_feedback`]).
    pub feedback: Option<f64>,
    /// A resistor round the top of the Master pot, from the stack to the wiper, in ohms.
    pub master_bypass: Option<f64>,
    /// Corner, in Hz, of the capacitor between the last stage and the volume pot after it, where it
    /// is small enough to cut the guitar's lows.
    pub volume_coupling: Option<f64>,
    /// Tone stack between the two triodes (before the Gain pot) instead of after the chain.
    pub stack_first: bool,
    /// The amp's own five-band equalizer ([`crate::FiveBand`]), after the Master.
    pub eq: bool,
    pub power: PowerValues,
    /// First and last stage that make this amp's aliasing, the ones [`crate::Oversampling::Hybrid`]
    /// runs at the full rate. 1 to 5 are the gain stages (5 with the sixth), then [`TONE`] and [`POWER`].
    /// `tests/aliasing.rs` checks the choice.
    pub fast: [usize; 2],
    /// Gain between the Master pot and the power amp, in dB: sets how hard the power amp is
    /// driven with everything at noon. Calibrated by ear and measurement, not copied.
    pub drive_db: f64,
    /// Output level, in dB: brings every archetype to the same loudness at noon, about 9 dB
    /// below [`crate::OUTPUT_TARGET_LUFS`] (a guitar peaking at 1 V).
    pub level_db: f64,
}

/// The follower and the tone stack in [`Chain::fast`] (a stack before the second gain stage goes
/// with that stage).
pub const TONE: usize = 6;
/// The Master, the amp's equalizer and the power amp in [`Chain::fast`].
pub const POWER: usize = 7;

/// A second channel that takes the guitar alongside the first, as on a 1959 with its inputs
/// jumped: its own triode `v1`, then `channel` in the volume network, at the Gain knob's setting.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Jumped {
    pub v1: StageValues,
    pub channel: NormalChannel,
}

/// The input stage takes the guitar directly: no coupling capacitor, so a large one.
const INPUT_CIN: f64 = 1e-6;

/// The normal channel's triode of a 1959.
const SUPER_LEAD_NORMAL: StageValues = StageValues {
    rk: 820.0,
    ck: 250e-6,
    cin: INPUT_CIN,
    b_plus: 282.0,
    ..StageValues::ECC83_PREAMP
};

/// The Modern High Gain's rhythm volume, on Crunch. shortcut: the 2.2M that keeps the Bright
/// switch's capacitor charged stays across the 1M with the switch on (2 dB more lows than the
/// original's), move it with the switch if that is ever heard.
const MODERN_RHYTHM_VOLUME: VolumeValues = VolumeValues {
    source: 45e3,
    pot: (1e6, Taper::Audio(0.05)),
    c_bright: 180e-12,
    r_mix: 687e3,
    c_mix: 0.0,
    r_other: f64::INFINITY,
    c_other: 0.0,
    pre_mix: Some((2.2e6, 470e-12)),
    ..VolumeValues::LEAD
};

/// The Rectified Lead's last gain stage, V3a.
const RECTIFIED_V3A: StageValues = StageValues {
    ra: 220e3,
    rk: 1.8e3,
    ck: 1e-6,
    cin: 20e-9,
    r_leak: 330e3,
    r_stopper: 220e3,
    b_plus: 422.0,
    ..StageValues::ECC83_PREAMP
};

/// The Rectified Lead's mixer and Gain pot.
const RECTIFIED_GAIN: VolumeValues = VolumeValues {
    c_couple: 20e-9,
    c_bright: 1e-9,
    r_mix: 519e3,
    c_mix: 2.08e-9,
    r_other: 10e6,
    ..VolumeValues::LEAD
};

/// The American Lead's normal volume, on Crunch.
const NORMAL_VOLUME: VolumeValues = VolumeValues {
    c_couple: 20e-9,
    pot: (500e3, Taper::Log),
    c_bright: 0.0,
    c_mix: 0.0,
    r_other: 10e6,
    ..VolumeValues::LEAD
};

/// The Bavarian Lead's last gain stage, V4: 499k into 499k before the grid, 1k unbypassed.
const BAVARIAN_LAST: StageValues = StageValues {
    rk: 1e3,
    ck: 0.0,
    r_leak: 998e3,
    r_stopper: 249.5e3,
    divider: 0.5,
    b_plus: 265.0,
    ..StageValues::ECC83_PREAMP
};

/// What the Master takes at noon, where it is held on the amps that have none. Their `drive_db` gives
/// it back, so the phase inverter gets the original's volts.
const HIDDEN_MASTER_DB: f64 = 30.3;
/// Two equal resistors join the two channels at the phase inverter: each gets there halved.
const MIXER_DB: f64 = 6.0;

impl Chain {
    /// Reference: Twin Reverb AB763. Triode, tone stack, volume, triode; both cathodes fully
    /// bypassed by 25 µF.
    pub const AMERICAN_CLEAN: Self = Self {
        v1: StageValues {
            ck: 25e-6,
            cin: INPUT_CIN,
            ..StageValues::ECC83_PREAMP
        },
        jumped: None,
        v2: StageValues {
            ck: 25e-6,
            cin: 0.0,
            r_stopper: 0.0,
            ..StageValues::ECC83_PREAMP
        },
        direct: false,
        v3: None,
        v4: None,
        lead_drive: None,
        v5: None,
        doubled: None,
        v6: None,
        recovery: None,
        follower: None,
        volume: None,
        stack: ToneStackValues::AMERICAN_CLEAN,
        bright: Some([120.0, 120.0]),
        low_input: true,
        feedback: None,
        master_bypass: None,
        volume_coupling: None,
        stack_first: true,
        eq: false,
        fast: [POWER, POWER],
        power: PowerValues::AMERICAN_CLEAN,
        // The Master held at noon, undone, less the 6 dB of the two channels' 220k mixer.
        drive_db: HIDDEN_MASTER_DB - MIXER_DB,
        level_db: -4.49,
    };

    /// Reference: 1959 Super Lead, high-treble input (July 1970 drawing). The first cathode is
    /// bypassed by only 0.68 µF (bass stays tight before the drive), the second has 820 Ω with
    /// 0.68 µF as well, and a cathode follower drives the tone stack. The gain stages sit on
    /// 282 V, after the 10k dropper.
    pub const BRITISH_CRUNCH: Self = Self {
        v1: StageValues {
            rk: 2.7e3,
            ck: 0.68e-6,
            cin: INPUT_CIN,
            b_plus: 282.0,
            ..StageValues::ECC83_PREAMP
        },
        // Inputs jumped, as Plexis are mostly played: the normal channel's triode has a
        // fully bypassed 820 Ω cathode (250 µF), so it passes the lows the bright channel
        // thins out.
        jumped: Some(Jumped {
            v1: SUPER_LEAD_NORMAL,
            channel: NormalChannel::SUPER_LEAD,
        }),
        // The second triode's grid hangs straight off the mixer, as on the 1959: no coupling
        // capacitor or stopper of its own. The amp solves the grid together with the volume
        // network, so grid current on loud notes flows back through the mixer and the pot and
        // charges the coupling and mixer capacitors: the bias moves colder after a hard pick
        // and recovers in a few milliseconds.
        v2: StageValues {
            rk: 820.0,
            ck: 0.68e-6,
            b_plus: 282.0,
            cin: 0.0,
            r_stopper: 0.0,
            ..StageValues::ECC83_PREAMP
        },
        direct: false,
        v3: None,
        v4: None,
        lead_drive: None,
        v5: None,
        doubled: None,
        v6: None,
        recovery: None,
        follower: Some(100e3),
        volume: Some(VolumeValues::SUPER_LEAD),
        stack: ToneStackValues::BRITISH_CRUNCH,
        bright: None,
        low_input: true,
        feedback: None,
        master_bypass: None,
        volume_coupling: None,
        stack_first: false,
        eq: false,
        fast: [POWER, POWER],
        power: PowerValues::BRITISH_CRUNCH,
        // The Master held at noon and the stack's normalisation, undone.
        drive_db: HIDDEN_MASTER_DB - 11.17,
        level_db: -15.86,
    };

    /// Reference: AC30 with the Top Boost: a gain stage and a cathode follower before the tone
    /// controls, 220k plate loads. Typical values, not a copy of one schematic.
    pub const BRITISH_CHIME: Self = Self {
        v1: StageValues {
            ra: 220e3,
            ck: 25e-6,
            cin: INPUT_CIN,
            ..StageValues::ECC83_PREAMP
        },
        jumped: None,
        v2: StageValues {
            ra: 220e3,
            ck: 25e-6,
            cin: 0.0,
            r_stopper: 0.0,
            // The drawing's supply for both halves of the tube.
            b_plus: 290.0,
            ..StageValues::ECC83_PREAMP
        },
        direct: false,
        v3: None,
        v4: None,
        lead_drive: None,
        v5: None,
        // The power amp clips hard: see the limits in `tests/aliasing.rs`.
        doubled: Some([POWER, POWER]),
        v6: None,
        recovery: None,
        follower: Some(100e3),
        // The Brilliant channel's of the Vox drawing AC30/TB: 500 pF, 500k with 100 pF round its
        // top, the grid on the wiper. The pot's curve is fitted to NAM captures at Volume 7 to 10:
        // the audio one leaves noon too clean.
        volume: Some(VolumeValues {
            source: 49e3,
            c_couple: 500e-12,
            pot: (500e3, Taper::Curve(3.5)),
            c_bright: 100e-12,
            r_mix: 1.0,
            c_mix: 0.0,
            r_other: f64::INFINITY,
            c_other: 0.0,
            ..VolumeValues::SUPER_LEAD
        }),
        stack: ToneStackValues::BRITISH_CHIME,
        bright: None,
        low_input: true,
        feedback: None,
        master_bypass: None,
        volume_coupling: None,
        stack_first: false,
        eq: false,
        fast: [2, POWER],
        power: PowerValues::BRITISH_CHIME,
        // The Master held at noon and the stack's normalisation, undone, less the two channels' mixer.
        drive_db: HIDDEN_MASTER_DB - 19.27 - MIXER_DB,
        level_db: -17.82,
    };

    /// Reference: Marshall JCM800 2203. The 1959's two stages plus a cold clipper: the input
    /// stage has a 100k plate (1988 drawing), the Gain pot sits behind a 470k ∥ 470 pF, the next
    /// stage has an unbypassed 10k cathode, so it idles near cutoff and clips the bottom of the wave hard,
    /// then a third stage (820 Ω, unbypassed) and the cathode follower into the Marshall stack.
    /// The master volume is the Master knob; the power amp is the Crunch's. Typical values where
    /// schematics differ.
    pub const BRITISH_LEAD: Self = Self {
        v1: StageValues {
            rk: 2.7e3,
            ck: 0.68e-6,
            cin: INPUT_CIN,
            ..StageValues::ECC83_PREAMP
        },
        // As on the Crunch, the stage keeps its own 22 nF and 1M so a hard note's grid current
        // recovers in tens of milliseconds.
        jumped: None,
        v2: StageValues {
            rk: 10e3,
            ck: 0.0,
            ..StageValues::ECC83_PREAMP
        },
        // 2.2 nF into the third stage: NAM captures of a 2203 at Gain 1, 5 and 10 all have about
        // 9 dB less bass between 100 and 300 Hz than the 22 nF gave.
        direct: false,
        v3: Some(StageValues {
            rk: 820.0,
            ck: 0.0,
            cin: 2.2e-9,
            r_leak: 470e3,
            b_plus: 350.0,
            ..StageValues::ECC83_PREAMP
        }),
        v4: None,
        lead_drive: None,
        v5: None,
        doubled: None,
        v6: None,
        recovery: None,
        follower: Some(100e3),
        volume: Some(VolumeValues {
            source: 38e3,
            ..VolumeValues::LEAD
        }),
        stack: ToneStackValues::BRITISH_LEAD,
        bright: None,
        low_input: false,
        feedback: None,
        master_bypass: None,
        volume_coupling: None,
        stack_first: false,
        eq: false,
        fast: [3, POWER],
        power: PowerValues {
            inverter: InverterValues::LEAD,
            ..PowerValues::BRITISH_CRUNCH
        },
        // Lower than the Crunch's 4 dB: the saturated preamp already delivers its full swing,
        // so up to Master 5 the drive comes from the preamp and the bass stays tight; above it
        // the power amp joins in, as on a 2203 with the master up.
        drive_db: -2.5,
        level_db: -11.46,
    };

    /// Reference: Trainwreck Express. The first triode drives the tone stack straight from its
    /// plate, as on a Fender, then the Gain pot and two more stages with no cathode follower,
    /// then the master and a pair of EL34s with feedback and presence. The stack's loss comes
    /// before the gain, so Treble and Mid change how hard the later stages clip. Typical values,
    /// not a copy of one schematic.
    pub const BOUTIQUE_CRUNCH: Self = Self {
        v1: StageValues {
            ck: 0.68e-6,
            cin: INPUT_CIN,
            ..StageValues::ECC83_PREAMP
        },
        jumped: None,
        v2: StageValues {
            ck: 0.68e-6,
            cin: 0.0,
            r_stopper: 0.0,
            ..StageValues::ECC83_PREAMP
        },
        direct: false,
        v3: Some(StageValues {
            rk: 820.0,
            ck: 0.0,
            r_leak: 470e3,
            ..StageValues::ECC83_PREAMP
        }),
        v4: None,
        lead_drive: None,
        v5: None,
        // The power amp clips hard: see the limits in `tests/aliasing.rs`.
        doubled: Some([POWER, POWER]),
        v6: None,
        recovery: None,
        follower: None,
        volume: None,
        stack: ToneStackValues::BOUTIQUE_CRUNCH,
        bright: Some([100.0, 500.0]),
        low_input: false,
        feedback: None,
        master_bypass: None,
        volume_coupling: None,
        stack_first: true,
        eq: false,
        fast: [3, POWER],
        power: PowerValues::BOUTIQUE_CRUNCH,
        // The Master held at noon, undone.
        drive_db: HIDDEN_MASTER_DB,
        level_db: -16.38,
    };

    /// Reference: Peavey 5150 (1992), lead channel, from the factory drawing 81501510
    /// (docs/DESIGN.md, "Preamp chain").
    pub const MODERN_HIGH_GAIN: Self = Self {
        // V1A.
        v1: StageValues {
            ra: 220e3,
            rk: 1.82e3,
            ck: 1e-6,
            cin: INPUT_CIN,
            r_stopper: 79e3,
            b_plus: 311.0,
            ..StageValues::ECC83_PREAMP
        },
        jumped: None,
        // V1B: the grid hangs off the Gain pot through 470k.
        v2: StageValues {
            ra: 93.6e3,
            rk: 1.82e3,
            ck: 1e-6,
            cin: 0.0,
            r_stopper: 470e3,
            b_plus: 305.1,
            ..StageValues::ECC83_PREAMP
        },
        // V2A, the cold clipper: 470k into 1M before the grid, 1 nF to ground after the plate's
        // coupling capacitor.
        direct: false,
        v3: Some(StageValues {
            ra: 76.7e3,
            rk: 39e3,
            ck: 0.0,
            r_leak: 1.47e6,
            r_stopper: 320e3,
            divider: 1e6 / 1.47e6,
            c_plate: 1e-9,
            b_plus: 308.8,
            ..StageValues::ECC83_PREAMP
        }),
        // V2B: 220k plate.
        v4: Some(StageValues {
            ra: 183e3,
            rk: 1.82e3,
            ck: 1e-6,
            r_leak: 330e3,
            r_stopper: 220e3,
            b_plus: 302.0,
            ..StageValues::ECC83_PREAMP
        }),
        lead_drive: None,
        // V5B: 1M into 100k before the grid.
        v5: Some(StageValues {
            ra: 180e3,
            rk: 2.2e3,
            ck: 0.0,
            r_leak: 1.1e6,
            r_stopper: 48e3,
            divider: 100.0 / 1100.0,
            b_plus: 302.0,
            ..StageValues::ECC83_PREAMP
        }),
        // V5A: 1M from the plate back to the grid, 1M in and 1M to ground.
        doubled: Some([5, 5]),
        v6: Some(StageValues {
            ra: 83.3e3,
            rk: 2.2e3,
            ck: 0.0,
            r_leak: 2e6,
            r_stopper: 422e3,
            divider: 0.5,
            r_feedback: 1e6,
            b_plus: 313.5,
            ..StageValues::ECC83_PREAMP
        }),
        // V3A.
        recovery: Some(StageValues {
            ra: 68e3,
            rk: 3.3e3,
            ck: 4.7e-9,
            cin: 47e-9,
            r_leak: 180e3,
            r_stopper: 1e3,
            b_plus: 328.0,
            ..StageValues::ECC83_PREAMP
        }),
        follower: None,
        volume: Some(VolumeValues {
            source: 45e3,
            pot: (1e6, Taper::Audio(0.05)),
            c_bright: 1e-9,
            c_mix: 2.2e-9,
            r_other: f64::INFINITY,
            c_other: 0.0,
            r_top_wiper: 1e6,
            r_top_ground: 1e6,
            ..VolumeValues::LEAD
        }),
        stack: ToneStackValues::MODERN_HIGH_GAIN,
        bright: None,
        low_input: true,
        feedback: None,
        master_bypass: None,
        volume_coupling: None,
        stack_first: false,
        eq: false,
        fast: [4, 5],
        power: PowerValues::MODERN_HIGH_GAIN,
        drive_db: -42.5,
        level_db: 9.45,
    };

    /// Reference: Soldano SLO-100, overdrive channel, after Rob Robinette's annotated schematic.
    /// V1a (220k plate, 1.8k ∥ 1 µF) through 20 nF and a 470k ∥ 2 nF mixer into the 500k OD
    /// Gain pot (1 nF bright cap), then V1b (100k plate) through 20 nF into a 470k / 1M divider
    /// and the cold clipper V2a (39k unbypassed, 1 nF across its plate resistor), then V2b
    /// (220k grid stopper and plate, 1.8k ∥ 1 µF), the cathode follower into the stack, the
    /// master and the power amp. The effects loop between the two followers (about −2 dB net)
    /// is left out.
    pub const AMERICAN_LEAD: Self = Self {
        v1: StageValues {
            ra: 220e3,
            rk: 1.8e3,
            ck: 1e-6,
            cin: INPUT_CIN,
            ..StageValues::ECC83_PREAMP
        },
        jumped: None,
        v2: StageValues {
            rk: 1.8e3,
            ck: 1e-6,
            r_stopper: 470e3,
            ..StageValues::ECC83_PREAMP
        },
        // The divider's Thevenin equivalent: 1M / 1.47M of the signal through 470k ∥ 1M.
        direct: false,
        v3: Some(StageValues {
            rk: 39e3,
            ck: 0.0,
            cin: 20e-9,
            r_leak: 1.47e6,
            r_stopper: 320e3,
            divider: 1e6 / 1.47e6,
            c_plate: 1e-9,
            ..StageValues::ECC83_PREAMP
        }),
        v4: Some(StageValues {
            ra: 220e3,
            rk: 1.8e3,
            ck: 1e-6,
            cin: 20e-9,
            r_stopper: 220e3,
            b_plus: 378.0,
            ..StageValues::ECC83_PREAMP
        }),
        lead_drive: None,
        v5: None,
        doubled: None,
        v6: None,
        recovery: None,
        follower: Some(100e3),
        volume: Some(VolumeValues {
            c_couple: 20e-9,
            pot: (500e3, Taper::Log),
            c_bright: 1e-9,
            c_mix: 2e-9,
            ..VolumeValues::LEAD
        }),
        stack: ToneStackValues::AMERICAN_LEAD,
        bright: None,
        low_input: false,
        feedback: None,
        master_bypass: None,
        volume_coupling: None,
        stack_first: false,
        eq: false,
        fast: [3, TONE],
        power: PowerValues::AMERICAN_LEAD,
        drive_db: -14.5,
        level_db: 0.19,
    };

    /// Reference: Friedman Small Box, channel 2. No published schematic: the topology is the
    /// one forum traces and the BE-100 drawing share, a JCM800-style cascade where the second
    /// stage keeps the cold bias (10k) but is fully bypassed (0.68 µF), so it clips hard and
    /// lopsided with all its gain; 4.7 nF into the third stage (where the traced drawing says
    /// 2.2 nF, the amp has 4.7 nF), the cathode follower, the Marshall stack, the master and
    /// two EL34s. Typical values, to be checked against captures.
    pub const BOUTIQUE_LEAD: Self = Self {
        v1: StageValues {
            ra: 220e3,
            rk: 2.7e3,
            ck: 0.68e-6,
            cin: INPUT_CIN,
            ..StageValues::ECC83_PREAMP
        },
        jumped: None,
        v2: StageValues {
            rk: 10e3,
            ck: 0.68e-6,
            ..StageValues::ECC83_PREAMP
        },
        direct: false,
        v3: Some(StageValues {
            rk: 820.0,
            ck: 0.0,
            cin: 4.7e-9,
            r_leak: 470e3,
            b_plus: 350.0,
            ..StageValues::ECC83_PREAMP
        }),
        v4: None,
        lead_drive: None,
        v5: None,
        doubled: None,
        v6: None,
        recovery: None,
        follower: Some(100e3),
        volume: Some(VolumeValues::LEAD),
        stack: ToneStackValues::BRITISH_LEAD,
        bright: None,
        low_input: false,
        feedback: None,
        master_bypass: None,
        volume_coupling: None,
        stack_first: false,
        eq: false,
        fast: [3, TONE],
        power: PowerValues::BOUTIQUE_LEAD,
        drive_db: -13.0,
        level_db: 2.02,
    };

    /// Reference: Mesa/Boogie Mark IIC+, lead channel, from a published SPICE netlist that other
    /// redraws of the schematic agree with (docs/DESIGN.md, "Preamp chain"). V1a (150k) drives a
    /// Fender stack straight from its plate, then Volume 1 (the Gain knob) and V1b; then the lead
    /// circuit: 680k into Lead Drive, V3b, a 270k / 68k divider with 1 nF to ground, V4a (274k
    /// plate, 3.3k with the Lead Bright pull's 0.22 µF in: closer to NAM captures of a real one at
    /// every gain), a 220k / 87k divider and V2b. No cathode follower. What follows is
    /// linear (Lead Master, the recovery stage, Master) and ends in the amp's own equalizer.
    ///
    /// A stage whose plate works into a load through its coupling capacitor has the two in
    /// parallel as `ra`, and the `b_plus` that keeps the real one's operating point.
    pub const CALIFORNIA_LEAD: Self = Self {
        v1: StageValues {
            ra: 150e3,
            ck: 0.47e-6,
            cin: INPUT_CIN,
            b_plus: 405.0,
            ..StageValues::ECC83_PREAMP
        },
        jumped: None,
        // 100k from 405 V, loaded by the rhythm channel's 100k.
        v2: StageValues {
            ra: 50e3,
            b_plus: 338.2,
            cin: 0.0,
            r_stopper: 0.0,
            ..StageValues::ECC83_PREAMP
        },
        // 82k from 410 V into the 338k divider; 120 pF from grid to cathode.
        direct: false,
        v3: Some(StageValues {
            tube: Tube {
                c_gk: 121.6e-12,
                ..Tube::ECC83
            },
            ra: 66e3,
            b_plus: 386.9,
            ck: 2.2e-6,
            cin: 0.0,
            r_stopper: 0.0,
            ..StageValues::ECC83_PREAMP
        }),
        // 274k from 410 V into the 307k divider. The stopper is what is left of 270k ∥ 68k once
        // the engine has added V3b's output impedance, which the divider makes 25 times smaller.
        v4: Some(StageValues {
            ra: 144.8e3,
            b_plus: 329.2,
            rk: 3.3e3,
            ck: 0.22e-6,
            r_leak: 338e3,
            r_stopper: 28e3,
            divider: 68.0 / 338.0,
            c_grid: 1e-9,
            ..StageValues::ECC83_PREAMP
        }),
        lead_drive: Some(VolumeValues {
            source: 24e3,
            c_couple: 20e-9,
            pot: (1e6, Taper::Log),
            c_bright: 0.0,
            r_top: 680e3,
            r_mix: 1.0,
            c_mix: 0.0,
            r_other: 475e3,
            c_other: 20e-12,
            r_shunt: f64::INFINITY,
            mixer_first: false,
            r_top_wiper: f64::INFINITY,
            r_top_ground: f64::INFINITY,
            pre_mix: None,
            normal: None,
        }),
        // 100k from 410 V into the Lead Master's 83k pad. The divider before it (220k ∥ 250 pF,
        // 87k ∥ 547 pF) is flat; its 170 pF loads V4a's plate.
        v5: Some(StageValues {
            ra: 45.4e3,
            b_plus: 336.1,
            ck: 0.0,
            cin: 47e-9,
            r_leak: 307e3,
            r_stopper: 0.0,
            divider: 87.0 / 307.0,
            c_grid: 170e-12,
            ..StageValues::ECC83_PREAMP
        }),
        doubled: None,
        v6: None,
        recovery: None,
        follower: None,
        volume: None,
        stack: ToneStackValues::CALIFORNIA_LEAD,
        // Volume 1's Pull Bright.
        bright: Some([180.0, 180.0]),
        low_input: false,
        feedback: None,
        master_bypass: None,
        volume_coupling: None,
        stack_first: true,
        eq: true,
        fast: [3, TONE],
        power: PowerValues::CALIFORNIA_LEAD,
        drive_db: -4.0,
        level_db: -2.42,
    };

    /// Reference: Mesa/Boogie Dual Rectifier Rev F, red channel, from the factory drawing RF-1F
    /// (June 1993). The Solo 100's cascade with other values: V1a (220k plate, 1.8k ∥ 1 µF)
    /// through 20 nF and a 680k ∥ 2 nF mixer (2.2M ∥ 82 pF across it) into the 1M Gain pot with 1 nF
    /// round its top, V2a behind 470k and 20 pF, the cold clipper V2b (39k unbypassed), V3a
    /// behind 220k with a 330k leak, the cathode follower, the stack with the channel's
    /// Presence, the Master and the power amp. The effects loop, out of circuit in this mode,
    /// is left out.
    pub const RECTIFIED_LEAD: Self = Self {
        v1: StageValues {
            ra: 220e3,
            rk: 1.8e3,
            ck: 1e-6,
            cin: INPUT_CIN,
            b_plus: 402.0,
            ..StageValues::ECC83_PREAMP
        },
        jumped: None,
        // The grid hangs straight off the Gain pot.
        v2: StageValues {
            rk: 1.8e3,
            ck: 1e-6,
            cin: 0.0,
            r_stopper: 470e3,
            c_grid: 20e-12,
            b_plus: 406.0,
            ..StageValues::ECC83_PREAMP
        },
        // 470k / 1M before the grid, as on the American Lead.
        direct: false,
        v3: Some(StageValues {
            rk: 39e3,
            ck: 0.0,
            cin: 20e-9,
            r_leak: 1.47e6,
            r_stopper: 320e3,
            divider: 1e6 / 1.47e6,
            c_plate: 1e-9,
            b_plus: 406.0,
            ..StageValues::ECC83_PREAMP
        }),
        v4: Some(RECTIFIED_V3A),
        lead_drive: None,
        v5: None,
        doubled: Some([4, TONE]),
        v6: None,
        recovery: None,
        follower: Some(100e3),
        volume: Some(RECTIFIED_GAIN),
        stack: ToneStackValues::RECTIFIED_LEAD,
        bright: None,
        low_input: false,
        feedback: None,
        master_bypass: None,
        volume_coupling: None,
        stack_first: false,
        eq: false,
        fast: [3, TONE],
        power: PowerValues::RECTIFIED_LEAD,
        // Between what NAM captures of Vintage (-13) and Modern (-23) want: in Modern the open
        // loop drives the tubes harder, and the captures stay clean there.
        drive_db: -18.5,
        level_db: -4.10,
    };

    /// The same amp's orange channel in its vintage mode, from the same drawing: the red channel's
    /// stages with the Gain pot, stack and Master of its own. The Presence knob is the power
    /// amp's, whose feedback this mode always keeps in.
    pub const RECTIFIED_ORANGE: Self = Self {
        stack: ToneStackValues::RECTIFIED_ORANGE,
        feedback: Some(1.0),
        level_db: 4.18,
        ..Self::RECTIFIED_LEAD
    };

    /// The orange channel in its clean mode. The switching takes the bypass capacitors off V1a,
    /// V2a and V3a, leaves only 2.2M ∥ 82 pF before the Gain pot, puts 82k round the top of the
    /// Master and doubles the feedback.
    pub const RECTIFIED_ORANGE_CLEAN: Self = Self {
        v1: StageValues {
            ck: 0.0,
            ..Self::RECTIFIED_LEAD.v1
        },
        v2: StageValues {
            ck: 0.0,
            ..Self::RECTIFIED_LEAD.v2
        },
        v4: Some(StageValues {
            ck: 0.0,
            ..RECTIFIED_V3A
        }),
        volume: Some(VolumeValues {
            r_mix: 2.2e6,
            c_mix: 82e-12,
            ..RECTIFIED_GAIN
        }),
        // shortcut: the Master's load at noon (the 82k against the pot's top); it moves with the
        // knob on the original, solve the pot with the stack if the treble at Master 10 matters.
        stack: ToneStackValues {
            load: 110e3,
            ..ToneStackValues::RECTIFIED_ORANGE
        },
        feedback: Some(2.0),
        master_bypass: Some(82e3),
        volume_coupling: None,
        doubled: None,
        level_db: -8.46,
        ..Self::RECTIFIED_ORANGE
    };

    /// The American Lead's normal channel on Crunch, from the drawing of March 1996: the first
    /// triode is the other channel's, then 470k into the channel's own 500k volume, V1a (100k,
    /// 2.2k unbypassed) hanging straight off it, 2.2M ∥ 120 pF over 330k, and V3b with its
    /// follower, where the two channels meet. The Bright switch puts 470 pF across the 470k (the
    /// drawing has them on two throws of a switch, which would leave no lows at all).
    pub const AMERICAN_NORMAL: Self = Self {
        v1: StageValues {
            b_plus: 359.0,
            ..Self::AMERICAN_LEAD.v1
        },
        v2: StageValues {
            rk: 2.2e3,
            ck: 0.0,
            cin: 0.0,
            r_stopper: 0.0,
            b_plus: 359.0,
            ..StageValues::ECC83_PREAMP
        },
        direct: false,
        v3: Some(StageValues {
            ra: 220e3,
            rk: 1.8e3,
            ck: 1e-6,
            cin: 20e-9,
            r_leak: 2.53e6,
            r_stopper: 287e3 + 220e3,
            divider: 330.0 / 2530.0,
            c_divider: 120e-12,
            b_plus: 378.0,
            ..StageValues::ECC83_PREAMP
        }),
        v4: None,
        follower: Some(100e3),
        volume: Some(NORMAL_VOLUME),
        bright: Some([470.0, 470.0]),
        level_db: 5.33,
        ..Self::AMERICAN_LEAD
    };

    /// The same on Clean: another 470k in series, and 39k from the top of the volume to ground.
    pub const AMERICAN_NORMAL_CLEAN: Self = Self {
        volume: Some(VolumeValues {
            source: NORMAL_VOLUME.source + 470e3,
            r_shunt: 39e3,
            ..NORMAL_VOLUME
        }),
        level_db: 21.26,
        ..Self::AMERICAN_NORMAL
    };

    /// The Boutique Lead's channel 1: the shared first triode, then its own Gain pot and one hot
    /// stage (820 ohm, bypassed) into the follower. No drawing is public; the coupling capacitor,
    /// the pot's curve and the bypass are the ones NAM captures at Gain 2 to 10 agree with.
    pub const BOUTIQUE_PLEXI: Self = Self {
        v2: StageValues {
            rk: 820.0,
            ck: 0.68e-6,
            cin: 0.0,
            r_stopper: 0.0,
            b_plus: 350.0,
            ..StageValues::ECC83_PREAMP
        },
        direct: false,
        v3: None,
        volume: Some(VolumeValues {
            pot: (1e6, Taper::Curve(30.0)),
            c_couple: 2.2e-9,
            c_bright: 0.0,
            r_mix: 1e3,
            c_mix: 0.0,
            r_other: 10e6,
            mixer_first: false,
            ..VolumeValues::LEAD
        }),
        bright: Some([100.0, 500.0]),
        level_db: 9.75,
        fast: [2, TONE],
        ..Self::BOUTIQUE_LEAD
    };

    /// The California Lead's rhythm channel: the clean pair the two share, then 3.3M ∥ 20 pF over
    /// 680k ∥ 47 pF straight into the recovery triode (100k, 1k), which the lead circuit reaches at
    /// millivolts and this channel can overdrive. shortcut: its cathode is bypassed at all
    /// frequencies and the 3.9 dB it takes off the lows come after it, in [`crate::FiveBand`]; give
    /// the stage its 0.47 µF, and the equalizer no shelf, if pushed lows should clip later.
    pub const CALIFORNIA_RHYTHM: Self = Self {
        direct: false,
        v3: Some(StageValues {
            rk: 1e3,
            cin: 47e-9,
            r_leak: 3.98e6,
            r_stopper: 563.8e3,
            divider: 680.0 / 3980.0,
            c_divider: 20e-12,
            c_grid: 47e-12,
            b_plus: 405.0,
            ..StageValues::ECC83_PREAMP
        }),
        v4: None,
        v5: None,
        lead_drive: None,
        level_db: 12.27,
        ..Self::CALIFORNIA_LEAD
    };

    /// The Modern High Gain's rhythm channel on Crunch, from the same drawing: the first triode
    /// into 2.2M ∥ 470 pF and 1M (the Bright switch's 470 pF across it) before the channel's own
    /// 1M volume with 180 pF round its top; V1B with 22 µF more on its cathode, 220k from the cold
    /// clipper's grid to ground, then the lead channel's stages.
    pub const MODERN_RHYTHM: Self = Self {
        v2: StageValues {
            ra: 86.7e3,
            ck: 23e-6,
            b_plus: 298.8,
            ..Self::MODERN_HIGH_GAIN.v2
        },
        // 470k into 1M ∥ 220k.
        v3: Some(StageValues {
            ra: 76.7e3,
            rk: 39e3,
            ck: 0.0,
            r_leak: 650e3,
            r_stopper: 130e3,
            divider: 180.0 / 650.0,
            c_plate: 1e-9,
            b_plus: 308.8,
            ..StageValues::ECC83_PREAMP
        }),
        volume: Some(MODERN_RHYTHM_VOLUME),
        bright: Some([470.0, 470.0]),
        level_db: 11.18,
        doubled: None,
        ..Self::MODERN_HIGH_GAIN
    };

    /// The same on Clean: 470k ∥ 270 pF instead of the 2.2M, and 39k from the top of the volume to
    /// ground (its 0.1 µF left out: 0.9 dB at 82 Hz).
    pub const MODERN_RHYTHM_CLEAN: Self = Self {
        volume: Some(VolumeValues {
            pre_mix: Some((470e3, 270e-12)),
            r_shunt: 39e3,
            ..MODERN_RHYTHM_VOLUME
        }),
        level_db: 16.52,
        ..Self::MODERN_RHYTHM
    };

    /// The British Crunch's normal channel (Volume II) with the high-treble one at zero: the
    /// triode of [`Chain::jumped`], 22 nF into its own 1M volume, and a mixer without the
    /// capacitor. The other channel's 470k ∥ 470 pF then takes the highs down from 1.4 kHz.
    pub const BRITISH_NORMAL: Self = Self {
        v1: SUPER_LEAD_NORMAL,
        jumped: None,
        volume: Some(VolumeValues {
            c_couple: 22e-9,
            c_bright: 0.0,
            c_mix: 0.0,
            ..VolumeValues::SUPER_LEAD
        }),
        level_db: -12.67,
        ..Self::BRITISH_CRUNCH
    };

    /// The British Chime's normal channel, from the Vox drawing AC30/TB: one triode, 47 nF into
    /// its 500k volume and 220k to the phase inverter, which the Top Boost's own 220k (from its
    /// tone controls, about 100k at its volume's zero) loads. No tone controls but the Cut. The
    /// triode shares its 1.5k ∥ 25 µF with the other channel's, so it has twice the resistance.
    pub const CHIME_NORMAL: Self = Self {
        v1: StageValues {
            ra: 220e3,
            rk: 3e3,
            ck: 12.5e-6,
            cin: INPUT_CIN,
            b_plus: 275.0,
            ..StageValues::ECC83_PREAMP
        },
        direct: true,
        follower: None,
        volume: Some(VolumeValues {
            source: 49e3,
            c_couple: 47e-9,
            pot: (500e3, Taper::Log),
            c_bright: 0.0,
            r_mix: 220e3,
            c_mix: 0.0,
            r_other: 240e3,
            c_other: 0.0,
            ..VolumeValues::SUPER_LEAD
        }),
        // The mixer is in the volume's network.
        drive_db: HIDDEN_MASTER_DB,
        level_db: -11.47,
        ..Self::BRITISH_CHIME
    };

    /// Reference: Bogner Ecstasy 101B, blue channel, from hand-traced drawings that photos of a
    /// 2002 one agree with (docs/DESIGN.md, "Preamp chain"). V1 (820 ohm, 0.68 uF) through 4.7 nF into
    /// the Gain pot, 499k ∥ 470 pF into 499k (with the Boost off also 100k ∥ 1 nF) at the second
    /// grid, 4.75k unbypassed and 1 nF across the plate resistor; then 2.2 nF and 499k into 499k,
    /// the last stage (1k unbypassed) and the cathode follower. The effects loop is bypassed.
    pub const BAVARIAN_BLUE: Self = Self {
        v1: StageValues {
            rk: 820.0,
            ck: 0.68e-6,
            cin: INPUT_CIN,
            b_plus: 240.0,
            ..StageValues::ECC83_PREAMP
        },
        jumped: None,
        v2: StageValues {
            rk: 4.75e3,
            ck: 0.0,
            cin: 0.0,
            r_stopper: 0.0,
            c_plate: 1e-9,
            b_plus: 256.0,
            ..StageValues::ECC83_PREAMP
        },
        direct: false,
        v3: Some(StageValues {
            cin: 2.2e-9,
            ..BAVARIAN_LAST
        }),
        v4: None,
        lead_drive: None,
        v5: None,
        doubled: None,
        v6: None,
        recovery: None,
        follower: Some(100e3),
        volume: Some(VolumeValues {
            c_couple: 4.7e-9,
            c_bright: 0.0,
            r_mix: 499e3,
            r_other: 83.3e3,
            c_other: 1e-9,
            ..VolumeValues::SUPER_LEAD
        }),
        stack: ToneStackValues::BAVARIAN_LEAD,
        // Pre EQ.
        bright: Some([470.0, 4_700.0]),
        low_input: false,
        feedback: None,
        master_bypass: None,
        volume_coupling: None,
        stack_first: false,
        eq: false,
        fast: [3, TONE],
        power: PowerValues::BAVARIAN_LEAD,
        // The Brit 800's: the same stack, volume pot and phase inverter follow each other.
        drive_db: -2.5,
        level_db: 3.73,
    };

    /// The same amp's red channel: one more stage before the last, biased cold (10k), behind 499k
    /// and 499k ∥ 470 pF into 499k.
    pub const BAVARIAN_RED: Self = Self {
        lead_drive: Some(VolumeValues {
            source: 80e3,
            c_couple: 2.2e-9,
            // No pot here: a leak too large to matter.
            pot: (1e9, Taper::Linear),
            c_bright: 0.0,
            r_mix: 499e3,
            r_other: f64::INFINITY,
            r_top_wiper: 1.0,
            r_top_ground: 499e3,
            pre_mix: Some((499e3, 0.0)),
            ..VolumeValues::LEAD
        }),
        v3: Some(StageValues {
            rk: 10e3,
            ck: 0.0,
            cin: 0.0,
            r_stopper: 0.0,
            c_plate: 470e-12,
            b_plus: 256.0,
            ..StageValues::ECC83_PREAMP
        }),
        v4: Some(BAVARIAN_LAST),
        level_db: -1.66,
        ..Self::BAVARIAN_BLUE
    };

    /// The same amp's clean channel: a Fender's two triodes round its stack, then 3.3M ∥ 12 pF into
    /// 220k and a third one driving the 50k volume pot (in parallel with its plate resistor here,
    /// as on the California Lead).
    pub const BAVARIAN_CLEAN: Self = Self {
        v1: StageValues {
            cin: INPUT_CIN,
            b_plus: 240.0,
            ..StageValues::ECC83_PREAMP
        },
        v2: StageValues {
            b_plus: 340.0,
            cin: 0.0,
            r_stopper: 0.0,
            ..StageValues::ECC83_PREAMP
        },
        v3: Some(StageValues {
            ra: 33.3e3,
            b_plus: 266.0,
            r_leak: 3.52e6,
            r_stopper: 206e3,
            divider: 220.0 / 3520.0,
            c_divider: 12e-12,
            ..StageValues::ECC83_PREAMP
        }),
        follower: None,
        volume: None,
        stack: ToneStackValues::BAVARIAN_CLEAN,
        bright: Some([100.0, 220.0]),
        stack_first: true,
        fast: [POWER, POWER],
        // The Lead's pot is 10 dB lower at noon than the original's; 220k into 390k after it.
        drive_db: 7.5,
        level_db: 8.13,
        // 10 nF from the plate (38k) into the 50k pot and its 220k mixer (about 47k).
        volume_coupling: Some(187.0),
        ..Self::BAVARIAN_BLUE
    };

    /// The chain `controls` plays, with the switches that change a circuit's values.
    pub fn for_controls(controls: &Controls) -> Self {
        let mut chain = Self::for_channel(controls.archetype, controls.channel);
        if controls.archetype != Archetype::BavarianLead {
            return chain;
        }
        if controls.structure && controls.channel != Channel::Second {
            // Another 4.75k beside the first, both under 2.2 uF.
            chain.v2.rk = 2.375e3;
            chain.v2.ck = 2.2e-6;
        }
        if controls.boost {
            if let Some(volume) = &mut chain.volume {
                volume.r_other = 499e3;
                volume.c_other = 20e-12;
            } else if let Some(v3) = &mut chain.v3 {
                // 1M across the 3.3M. shortcut: without the 1 nF in series with it, which keeps
                // the boost off the lows below 160 Hz; a second divider capacitor would add it.
                v3.r_leak = 987e3;
                v3.r_stopper = 171e3;
                v3.divider = 220.0 / 987.0;
            }
        }
        chain
    }

    /// Which stage's plate drives the follower, 2 to 4; 0 with no follower.
    pub fn follower_on(&self) -> usize {
        match (self.follower, self.v3, self.v4) {
            (None, _, _) => 0,
            (_, None, _) => 2,
            (_, _, None) => 3,
            _ => 4,
        }
    }

    /// The stage whose plate drives the follower or the stack: the last one.
    pub fn last_stage(&self) -> StageValues {
        self.v6
            .or(self.v5)
            .or(self.v4)
            .or(self.v3)
            .unwrap_or(self.v2)
    }

    /// Not a style: the OD1 channel of a Marshall JVM410H (drawing JVM410-60-02 and -61-02),
    /// orange mode, built from our modules to compare with the public Aalto recordings of a real
    /// one (docs/CALIBRATION.md, section 6). Render it with `amp-cli render --circuit jvm-od1`.
    pub const JVM_OD1: Self = Self {
        // V6b: 150k plate, 1.5k bypassed by 1 µF, 220 pF from plate to cathode.
        v1: StageValues {
            ra: 150e3,
            rk: 1.5e3,
            ck: 1e-6,
            cin: INPUT_CIN,
            c_plate: 220e-12,
            ..StageValues::ECC83_PREAMP
        },
        jumped: None,
        // V6a behind the 220k grid stopper, grid hanging off the gain network.
        v2: StageValues {
            ra: 220e3,
            rk: 2.7e3,
            ck: 0.68e-6,
            cin: 0.0,
            r_stopper: 220e3,
            ..StageValues::ECC83_PREAMP
        },
        // V7b: 22 nF, then 220k into a 470k leak; 10k cathode, 82k + 22k plate with 1 nF across.
        // Orange mode, the one the recordings fit: C45's 1 µF grounds the 82k/22k junction, so
        // the stage works into 22k from a supply about HT minus its current through the 82k.
        direct: false,
        v3: Some(StageValues {
            ra: 22e3,
            b_plus: 239.0,
            rk: 10e3,
            ck: 0.0,
            cin: 22e-9,
            r_leak: 690e3,
            r_stopper: 150e3,
            divider: 470.0 / 690.0,
            c_plate: 1e-9,
            ..StageValues::ECC83_PREAMP
        }),
        // V7a: 22 nF, then 100k into a 470k leak; 820 Ω cathode, 220k plate.
        v4: Some(StageValues {
            ra: 220e3,
            rk: 820.0,
            ck: 0.0,
            cin: 22e-9,
            r_leak: 570e3,
            r_stopper: 82.5e3,
            divider: 470.0 / 570.0,
            ..StageValues::ECC83_PREAMP
        }),
        // V8b, DC-coupled to V7a's 220k plate, 47k cathode.
        lead_drive: None,
        v5: None,
        doubled: None,
        v6: None,
        recovery: None,
        follower: Some(47e3),
        // OD1 Gain: 3.3 nF into 470k and the 1M log pot, 1 nF from the 470k's top to the wiper;
        // the wiper goes straight to V6a's 220k stopper, with 4.7M to ground.
        volume: Some(VolumeValues {
            source: 44e3,
            c_couple: 3.3e-9,
            pot: (1e6, Taper::Log),
            c_bright: 1e-9,
            r_top: 470e3,
            r_mix: 1.0,
            c_mix: 0.0,
            r_other: 4.7e6,
            c_other: 20e-12,
            r_shunt: f64::INFINITY,
            mixer_first: false,
            r_top_wiper: f64::INFINITY,
            r_top_ground: f64::INFINITY,
            pre_mix: None,
            normal: None,
        }),
        // Marshall stack (33k, 470 pF, 22 nF, 22 nF) with a 200k linear treble and 20k linear
        // mid, into 39k and the 1M OD1 Volume.
        stack: ToneStackValues {
            treble: (200e3, Taper::Linear),
            mid: (20e3, Taper::Linear),
            load: 1.04e6,
            ..ToneStackValues::BRITISH_CRUNCH
        },
        bright: None,
        low_input: false,
        feedback: None,
        master_bypass: None,
        volume_coupling: None,
        stack_first: false,
        // Resonance at the setting that fits the recordings (unknown on the panel).
        eq: false,
        fast: [3, TONE],
        power: PowerValues {
            inverter: InverterValues::LEAD,
            feedback: FeedbackValues::JVM,
            ..PowerValues::BRITISH_CRUNCH
        },
        drive_db: -4.0,
        level_db: -8.0,
    };

    pub fn for_archetype(archetype: Archetype) -> Self {
        match archetype {
            Archetype::AmericanClean => Self::AMERICAN_CLEAN,
            Archetype::BritishCrunch => Self::BRITISH_CRUNCH,
            Archetype::BritishChime => Self::BRITISH_CHIME,
            Archetype::BritishLead => Self::BRITISH_LEAD,
            Archetype::BoutiqueCrunch => Self::BOUTIQUE_CRUNCH,
            Archetype::ModernHighGain => Self::MODERN_HIGH_GAIN,
            Archetype::AmericanLead => Self::AMERICAN_LEAD,
            Archetype::BoutiqueLead => Self::BOUTIQUE_LEAD,
            Archetype::CaliforniaLead => Self::CALIFORNIA_LEAD,
            Archetype::RectifiedLead => Self::RECTIFIED_LEAD,
            Archetype::BavarianLead => Self::BAVARIAN_BLUE,
        }
    }

    /// The chain of one of the archetype's channels: the main one's where there is no
    /// other, the second one's where it has no Clean switch.
    pub fn for_channel(archetype: Archetype, channel: Channel) -> Self {
        match (archetype, channel) {
            (Archetype::BritishChime, Channel::Second | Channel::SecondClean) => Self::CHIME_NORMAL,
            (Archetype::BritishCrunch, Channel::Second | Channel::SecondClean) => {
                Self::BRITISH_NORMAL
            }
            (Archetype::ModernHighGain, Channel::Second) => Self::MODERN_RHYTHM,
            (Archetype::ModernHighGain, Channel::SecondClean) => Self::MODERN_RHYTHM_CLEAN,
            (Archetype::AmericanLead, Channel::Second) => Self::AMERICAN_NORMAL,
            (Archetype::AmericanLead, Channel::SecondClean) => Self::AMERICAN_NORMAL_CLEAN,
            (Archetype::BoutiqueLead, Channel::Second | Channel::SecondClean) => {
                Self::BOUTIQUE_PLEXI
            }
            (Archetype::CaliforniaLead, Channel::Second | Channel::SecondClean) => {
                Self::CALIFORNIA_RHYTHM
            }
            (Archetype::RectifiedLead, Channel::Second) => Self::RECTIFIED_ORANGE,
            (Archetype::RectifiedLead, Channel::SecondClean) => Self::RECTIFIED_ORANGE_CLEAN,
            (Archetype::BavarianLead, Channel::Second) => Self::BAVARIAN_CLEAN,
            (Archetype::BavarianLead, Channel::Third) => Self::BAVARIAN_RED,
            _ => Self::for_archetype(archetype),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TriodeStage;

    #[test]
    fn operating_points_are_sane() {
        let channels = Archetype::ALL
            .into_iter()
            .flat_map(|a| a.channels().iter().map(move |&c| (a, c)));
        for (archetype, channel) in channels {
            let chain = Chain::for_channel(archetype, channel);
            // The power amp plays on through a channel change.
            assert_eq!(chain.power, Chain::for_archetype(archetype).power);
            for values in [chain.v1, chain.v2]
                .into_iter()
                .chain(chain.v3)
                .chain(chain.v4)
                .chain(chain.v5)
                .chain(chain.v6)
                .chain(chain.recovery)
                .chain(chain.jumped.map(|j| j.v1))
            {
                let op = TriodeStage::new(values, 192_000.0).operating_point();
                // A cold clipper (large unbypassed cathode resistor) idles near cutoff on
                // purpose (the SLO's 39k nearest of all); every other stage sits mid-swing.
                let range = if values.rk >= 5e3 {
                    0.85..0.98
                } else {
                    // The Bavarian Lead's clean stage is at 0.86, its volume pot's load in `ra`.
                    0.3..0.87
                };
                assert!(
                    range.contains(&(op.plate / values.b_plus)),
                    "{archetype:?}: plate {} V",
                    op.plate
                );
            }
            if chain.follower.is_some() {
                let mut stage = TriodeStage::new(chain.last_stage(), 192_000.0);
                stage.set_follower(chain.follower);
                // Grid and cathode idle within a volt of each other, as on Marshall's voltage charts.
                let (grid, k) = (stage.nodes().0, stage.follower_cathode().unwrap());
                assert!(
                    (k - grid).abs() < 1.5,
                    "{archetype:?}: grid {grid} V, cathode {k} V"
                );
                // Solved together, so at one rate.
                let fast = |stage| (chain.fast[0]..=chain.fast[1]).contains(&stage);
                assert_eq!(fast(chain.follower_on()), fast(TONE), "{archetype:?}");
            }
        }
    }

    #[test]
    fn crunch_input_stage_keeps_the_bass_tight() {
        // A 0.68 µF cathode bypass lifts the gain above the low end only.
        let gain = |values: StageValues, hz: f64| {
            let sr = 192_000.0;
            let mut s = TriodeStage::new(values, sr);
            let w = std::f64::consts::TAU * hz / sr;
            let n = (sr * 0.5) as usize;
            let out: Vec<f64> = (0..n)
                .map(|i| s.process(0.01 * (w * i as f64).sin()))
                .collect();
            out[n / 2..].iter().fold(0.0f64, |m, v| m.max(v.abs())) / 0.01
        };
        let crunch = Chain::BRITISH_CRUNCH.v1;
        let clean = Chain::AMERICAN_CLEAN.v1;
        let tilt = |v| 20.0 * (gain(v, 1_000.0) / gain(v, 60.0)).log10();
        assert!(tilt(crunch) > 3.0, "crunch {}", tilt(crunch));
        assert!(tilt(clean).abs() < 1.0, "clean {}", tilt(clean));
    }

    /// The Gain pots of the amps that once had an ideal divider: the level on the wiper, and what a
    /// loud hit's grid current does to the second stage.
    #[test]
    fn gain_pots_match_ngspice() {
        // `ngspice -b spice/gain_pots.cir`. Level at 100 Hz, 1 and 5 kHz; then the plate's lowest
        // and highest volts in the hit, and its average 40 ms later.
        let cases: [(Chain, [f64; 3], [f64; 3]); 5] = [
            (
                Chain::AMERICAN_CLEAN,
                [-29.699, -39.461, -22.677],
                [86.06, 250.00, 166.07],
            ),
            (
                Chain::BOUTIQUE_CRUNCH,
                [-30.672, -29.900, -17.284],
                [88.02, 250.00, 171.39],
            ),
            (
                Chain::CALIFORNIA_LEAD,
                [-35.546, -48.236, -27.833],
                [159.63, 338.19, 267.36],
            ),
            (
                Chain::BAVARIAN_CLEAN,
                [-35.526, -47.761, -26.798],
                [114.08, 339.96, 221.43],
            ),
            (
                Chain::BRITISH_CHIME,
                [-25.382, -11.549, -8.135],
                [60.56, 290.00, 172.22],
            ),
        ];
        let sr = 192_000.0;
        let tone = [0.7, 0.3, 0.6];
        for (chain, levels, plate) in cases {
            let bright = chain.bright.map_or(0.0, |pf| pf[1] * 1e-12);
            let mut stack = crate::ToneStack::new(chain.stack, sr);
            let mut volume = chain.volume.map(|v| crate::Volume::new(v, 0.8, sr));
            for (hz, want) in [100.0, 1_000.0, 5_000.0].into_iter().zip(levels) {
                let gain = match chain.volume {
                    Some(v) => v.analog_gain(0.5, hz),
                    None => chain.stack.grid_gain(tone, 0.5, bright, hz),
                };
                let got = 20.0 * gain.log10();
                assert!(
                    (got - want).abs() < 0.01,
                    "{hz} Hz: {got} dB, ngspice {want}"
                );
            }
            stack.set_knobs(tone[0], tone[1], tone[2]);
            stack.set_gain(0.8);
            stack.set_bright(bright);
            let mut v2 = TriodeStage::new(chain.v2, sr);
            v2.set_source_impedance(match &volume {
                Some(v) => v.grid_resistance(),
                None => stack.grid_resistance(),
            });
            v2.reset();
            let rest = v2.operating_point().plate;
            let y: Vec<f64> = (0..19_200)
                .map(|i| {
                    let t = i as f64 / sr;
                    let mut x = 0.5 * (6283.185 * t).sin();
                    if t > 0.05 {
                        x += 80.0 * (-(t - 0.05) / 0.04).exp() * (691.15 * (t - 0.05)).sin();
                    }
                    let y = if let Some(volume) = &mut volume {
                        let grid = volume.open_circuit(x, 0.0);
                        let y = v2.process(grid);
                        volume.commit(x, 0.0, v2.input_current(grid));
                        y
                    } else {
                        let grid = stack.open_circuit(x);
                        let y = v2.process(grid);
                        stack.commit(v2.input_current(grid));
                        y
                    };
                    y + rest
                })
                .collect();
            let got = [
                y[9_600..11_520].iter().copied().fold(f64::MAX, f64::min),
                y[9_600..11_520].iter().copied().fold(f64::MIN, f64::max),
                y[17_280..].iter().sum::<f64>() / 1_920.0,
            ];
            for (got, want) in got.into_iter().zip(plate) {
                assert!((got - want).abs() < 0.3, "{got} V, ngspice {want} V");
            }
        }
    }

    #[test]
    fn jumped_channels_meet_in_a_volume_network() {
        for archetype in Archetype::ALL {
            let chain = Chain::for_archetype(archetype);
            if chain.jumped.is_some() {
                let volume = chain
                    .volume
                    .expect("a jumped chain needs its volume network");
                assert!(volume.normal.is_none(), "{archetype:?}");
            }
        }
    }
}
