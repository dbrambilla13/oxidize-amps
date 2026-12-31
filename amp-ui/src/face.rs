//! A module's face: its drawing and its controls, in face units. Each face has its own size (a
//! pedal is tall, an amp head wide); a renderer scales them all by the same factor, so modules
//! keep their proportions to each other. Nothing here knows how it is drawn.

use crate::BlockKind;
use amp_core::SimControl;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

pub const fn pt(x: f32, y: f32) -> Point {
    Point { x, y }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub min: Point,
    pub max: Point,
}

impl Rect {
    pub const fn new(x0: f32, y0: f32, x1: f32, y1: f32) -> Self {
        Self {
            min: pt(x0, y0),
            max: pt(x1, y1),
        }
    }

    /// A square of half-side `r` around `(x, y)`: where a knob of radius `r` sits.
    pub const fn around(x: f32, y: f32, r: f32) -> Self {
        Self::new(x - r, y - r, x + r, y + r)
    }

    pub fn center(&self) -> Point {
        pt(
            (self.min.x + self.max.x) / 2.0,
            (self.min.y + self.max.y) / 2.0,
        )
    }

    pub fn width(&self) -> f32 {
        self.max.x - self.min.x
    }

    pub fn height(&self) -> f32 {
        self.max.y - self.min.y
    }
}

/// How strongly a line is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ink {
    /// Outlines and the main lettering.
    Primary,
    /// Inner detail and secondary lettering.
    Secondary,
    /// Texture, barely there (grille cloth).
    Faint,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextSize {
    Small,
    /// The name on a unit's plate.
    Plate,
    Title,
}

/// One stroke of a face's drawing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Shape {
    Line(Point, Point, Ink),
    Rect {
        rect: Rect,
        radius: f32,
        ink: Ink,
    },
    Circle {
        center: Point,
        radius: f32,
        ink: Ink,
    },
    /// Parallel diagonal lines `spacing` apart, clipped to `rect`: grille cloth.
    Hatch {
        rect: Rect,
        spacing: f32,
        ink: Ink,
    },
    /// A spring: a zigzag `height` to each side of the line it follows.
    Coil {
        from: Point,
        to: Point,
        height: f32,
        turns: u8,
        ink: Ink,
    },
    /// A rack unit's front: its frame, its ears and their screw slots.
    Rack(Rect),
    /// An opening with wooden slats across it.
    Slats(Rect),
    /// Centred on `at`.
    Text {
        at: Point,
        text: &'static str,
        size: TextSize,
        ink: Ink,
    },
}

/// The amp controls every archetype shares ([`amp_core::Controls`]). A face shows the ones its
/// original panel has; the others stay at their calibrated value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AmpControl {
    Gain,
    Bass,
    Mid,
    Treble,
    Presence,
    Master,
    /// The power amp's low end: Resonance, Depth or Thump. Starts at 0, not at noon.
    Resonance,
    /// The second gain pot, on amps with one.
    LeadDrive,
    /// The lead channel's own volume, on the same amps.
    LeadMaster,
}

impl AmpControl {
    pub const ALL: [AmpControl; 9] = [
        AmpControl::Gain,
        AmpControl::Bass,
        AmpControl::Mid,
        AmpControl::Treble,
        AmpControl::Presence,
        AmpControl::Master,
        AmpControl::Resonance,
        AmpControl::LeadDrive,
        AmpControl::LeadMaster,
    ];
}

/// What a control drives. A renderer works with values `0.0..=1.0` (a knob's travel) and
/// switches 0 or 1; [`Binding::scale`] says what that travel means.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Binding {
    /// One of the chosen amp's knobs.
    Amp(AmpControl),
    /// Which of the amp's two channels plays ([`amp_core::Channel`]).
    Channel,
    /// One of the second channel's own knobs, Gain to Master.
    Second(AmpControl),
    /// The second channel's mode switch on Clean.
    SecondClean,
    /// The third channel instead of the main one ([`amp_core::Channel::Third`]).
    Third,
    /// One of the third channel's own knobs, Gain and Master.
    ThirdKnob(AmpControl),
    /// The Bavarian Lead's Structure switch on High, and its gain boost.
    Structure,
    Boost,
    /// The chosen amp's Output, in dB: its place in the level the amps share.
    Output,
    /// Both channels of a 1959-style amp fed together.
    Jumped,
    /// The Bright switch: one of [`amp_core::Bright::ALL`]. A two-position switch uses its ends.
    Bright,
    /// The power amp's feedback out (Modern) or in (Vintage).
    Vintage,
    /// Diodes or rectifier tubes in the amp's supply.
    TubeRectifier,
    /// A slider of the amp's own equalizer ([`amp_core::AMP_EQ_HZ`]).
    AmpEq(u8),
    /// Which of the chosen amp's inputs the guitar is in.
    LowInput,
    /// The simulated speaker load behind the amps.
    SpeakerLoad,
    /// The amp block on, or bypassed.
    AmpOn,
    PedalOn,
    /// Which overdrive: one of [`PEDAL_KINDS`].
    PedalType,
    PedalDrive,
    PedalTone,
    PedalBass,
    PedalLevel,
    CabOn,
    /// The cabinet's own filters, after its IR (off with the cabinet).
    CabHighPassOn,
    CabHighPassHz,
    CabLowPassOn,
    CabLowPassHz,
    /// The simulated cabinet, one of its controls and its own filters.
    SimCabOn,
    SimCab(SimControl),
    SimCabHighPassOn,
    SimCabHighPassHz,
    SimCabLowPassOn,
    SimCabLowPassHz,
    /// The NAM block on, or bypassed, and its gains in dB.
    NamOn,
    NamInput,
    NamOutput,
    /// The In block's noise gate.
    GateOn,
    GateThreshold,
    GateRelease,
    /// The Out block's filters.
    HighPassOn,
    HighPassHz,
    LowPassOn,
    LowPassHz,
    /// The Out block's equalizer, before its filters: on, one of its bands
    /// ([`amp_core::eq::BANDS`]) and its level.
    OutEqOn,
    OutEqBand(u8),
    OutEqLevel,
    /// The EQ block: on, one of its bands and its level.
    EqOn,
    EqBand(u8),
    EqLevel,
    /// The three-band tone EQ pedal: on and its four knobs.
    ToneOn,
    ToneBass,
    ToneMid,
    ToneTreble,
    ToneLevel,
    /// The five-band EQ pedal: on, one of its bands ([`amp_core::AMP_EQ_HZ`]) and its level.
    FiveBandOn,
    FiveBand(u8),
    FiveBandLevel,
    /// The delay block.
    DelayOn,
    DelayKind,
    DelayTime,
    DelayFeedback,
    DelayTone,
    DelayMix,
    /// One of the Tape's playback heads, from the nearest.
    DelayHead(u8),
    /// The delay's repeats alternate between the sides.
    DelayPingPong,
    /// The modulation block.
    ModOn,
    /// Which modulation: one of [`MOD_KINDS`].
    ModKind,
    ModRate,
    ModDepth,
    ModTone,
    ModMix,
    /// The original's switch: Filter Matrix, Script, Vibrato or Fast.
    ModSwitch,
    /// The flanger's sum turned upside down.
    ModInvert,
    /// The vibe's volume.
    ModVolume,
    /// The reverb block.
    ReverbOn,
    /// Which reverb: one of [`REVERB_KINDS`].
    ReverbType,
    ReverbDecay,
    ReverbTone,
    ReverbMix,
    /// The Split block: by side or by frequency, where it cuts, and each path's level.
    SplitMode,
    SplitCrossover,
    SplitLeft,
    SplitRight,
    /// The left path's level and pan where it meets the right one again.
    SplitLeftPathLevel,
    SplitLeftPathPan,
    /// A path's level where it merges: row 0 is the main row, at Out.
    PathLevel(u8),
    /// A path's pan, where it reaches Out.
    PathPan(u8),
}

/// The overdrive's kinds, in the order of [`Binding::PedalType`]'s steps.
pub const PEDAL_KINDS: [amp_core::OverdriveKind; 11] = amp_core::OverdriveKind::ALL;
const PEDAL_NAMES: [&str; 11] = [
    "Scream 808",
    "Super Drive",
    "Gold Horse",
    "Red Pre",
    "Clean Lift",
    "Range Booster",
    "Mid Booster",
    "Tape Pre",
    "Comp 72",
    "Grey Comp",
    "Sustainer 81",
];

/// The reverb's kinds, in the order of [`Binding::ReverbType`]'s steps.
pub const REVERB_KINDS: [amp_core::ReverbKind; 4] = amp_core::ReverbKind::ALL;
const REVERB_NAMES: [&str; 4] = ["Spring", "Room", "Plate", "Hall"];

/// What a binding's `0.0..=1.0` stands for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Scale {
    /// An amp's 0–10.
    Knob,
    /// A knob's 0–10, read as 0–100 %.
    Percent,
    /// Off or on.
    Switch,
    /// `min..=max` evenly, in `unit`.
    Linear {
        min: f32,
        max: f32,
        unit: &'static str,
    },
    /// `min..=max` with each doubling the same travel (frequencies, times), in `unit`.
    Log {
        min: f32,
        max: f32,
        unit: &'static str,
    },
    /// One of a few named positions, evenly over the travel; the value is the position's index.
    Steps(&'static [&'static str]),
    /// Left (-1) to right (1), the centre at half travel.
    Pan,
}

impl Scale {
    /// The value in its unit (0–10 for a knob) at `travel`.
    pub fn plain(self, travel: f32) -> f32 {
        let t = travel.clamp(0.0, 1.0);
        match self {
            Scale::Knob | Scale::Percent => t * 10.0,
            Scale::Switch => f32::from(u8::from(t > 0.5)),
            Scale::Linear { min, max, .. } => min + t * (max - min),
            Scale::Log { min, max, .. } => min * (max / min).powf(t),
            Scale::Steps(names) => (t * (names.len() - 1) as f32).round(),
            Scale::Pan => t * 2.0 - 1.0,
        }
    }

    /// The travel for a value in its unit. The inverse of [`Scale::plain`].
    pub fn travel(self, plain: f32) -> f32 {
        let t = match self {
            Scale::Knob | Scale::Percent => plain / 10.0,
            Scale::Switch => f32::from(u8::from(plain > 0.5)),
            Scale::Linear { min, max, .. } => (plain - min) / (max - min),
            Scale::Log { min, max, .. } => (plain / min).ln() / (max / min).ln(),
            Scale::Steps(names) => plain.round() / (names.len() - 1).max(1) as f32,
            Scale::Pan => (plain + 1.0) / 2.0,
        };
        if t.is_nan() { 0.0 } else { t.clamp(0.0, 1.0) }
    }

    /// The value at `travel` as a label, such as "5.0", "80 Hz" or "-60 dB".
    pub fn format(self, travel: f32) -> String {
        let v = self.plain(travel);
        match self {
            Scale::Knob => format!("{v:.1}"),
            Scale::Percent => format!("{:.0} %", v * 10.0),
            Scale::Switch => if v > 0.5 { "On" } else { "Off" }.to_string(),
            Scale::Steps(names) => names.get(v as usize).copied().unwrap_or("").to_string(),
            Scale::Pan => match (v * 100.0).round() as i32 {
                0 => "C".to_string(),
                p if p < 0 => format!("L{}", -p),
                p => format!("R{p}"),
            },
            Scale::Linear { unit, .. } | Scale::Log { unit, .. } => {
                if unit == "Hz" && v >= 1000.0 {
                    format!("{:.1} kHz", v / 1000.0)
                } else if unit == "cm" && v < 9.95 {
                    format!("{v:.1} cm")
                } else {
                    format!("{v:.0} {unit}")
                }
            }
        }
    }
}

impl Binding {
    /// Whether it does something only in a stereo block: a mono one's panel leaves it out.
    pub fn stereo_only(self) -> bool {
        matches!(
            self,
            Binding::SimCab(SimControl::Pan | SimControl::Pan2) | Binding::DelayPingPong
        )
    }

    /// Where a binding starts, and where a double click brings it back: knobs at noon, the
    /// amp and the cabinet on, everything else off, the gate and filters at their defaults.
    pub fn default_travel(self) -> f32 {
        use amp_core::{DelayControls, filters, gate};
        let s = self.scale();
        let delay = DelayControls::default();
        let modulation = amp_core::ModulationControls::default();
        match self {
            Binding::AmpOn
            | Binding::CabOn
            | Binding::SimCabOn
            | Binding::NamOn
            | Binding::SpeakerLoad => 1.0,
            Binding::Output | Binding::NamInput | Binding::NamOutput => s.travel(0.0),
            Binding::DelayKind => s.travel(delay_kind_index(delay.kind) as f32),
            Binding::DelayTime => s.travel(delay.time_ms),
            Binding::DelayFeedback => delay.feedback,
            Binding::DelayTone => delay.tone,
            Binding::DelayMix => delay.mix,
            Binding::DelayHead(i) => f32::from(u8::from(delay.heads[usize::from(i)])),
            Binding::DelayPingPong => f32::from(u8::from(delay.ping_pong)),
            Binding::ModRate => s.travel(modulation.rate_hz),
            Binding::ModDepth => modulation.depth,
            Binding::ModTone => modulation.tone,
            Binding::ModMix => modulation.mix,
            Binding::ModVolume => modulation.volume,
            Binding::Jumped
            | Binding::Channel
            | Binding::SecondClean
            | Binding::Third
            | Binding::Structure
            | Binding::Boost
            | Binding::Bright
            | Binding::Vintage
            | Binding::TubeRectifier
            | Binding::LowInput
            | Binding::Amp(AmpControl::Resonance)
            | Binding::DelayOn
            | Binding::ModOn
            | Binding::ModKind
            | Binding::ModSwitch
            | Binding::ModInvert
            | Binding::PedalOn
            | Binding::PedalType
            | Binding::GateOn
            | Binding::HighPassOn
            | Binding::LowPassOn
            | Binding::CabHighPassOn
            | Binding::CabLowPassOn
            | Binding::SimCabHighPassOn
            | Binding::SimCabLowPassOn
            | Binding::OutEqOn
            | Binding::EqOn
            | Binding::ToneOn
            | Binding::FiveBandOn
            | Binding::ReverbOn
            | Binding::ReverbType
            | Binding::SplitMode => 0.0,
            Binding::SplitCrossover => s.travel(amp_core::split::DEFAULT_CROSSOVER_HZ),
            Binding::SimCab(c) => s.travel(c.default_value()),
            Binding::ReverbDecay => amp_core::ReverbControls::default().decay,
            Binding::ReverbTone => amp_core::ReverbControls::default().tone,
            Binding::ReverbMix => amp_core::ReverbControls::default().mix,
            Binding::GateThreshold => s.travel(gate::DEFAULT_THRESHOLD_DB),
            Binding::GateRelease => s.travel(gate::DEFAULT_RELEASE_MS),
            Binding::HighPassHz | Binding::CabHighPassHz | Binding::SimCabHighPassHz => {
                s.travel(filters::DEFAULT_HIGH_PASS_HZ)
            }
            Binding::LowPassHz | Binding::CabLowPassHz | Binding::SimCabLowPassHz => {
                s.travel(filters::DEFAULT_LOW_PASS_HZ)
            }
            Binding::AmpEq(_)
            | Binding::FiveBand(_)
            | Binding::FiveBandLevel
            | Binding::OutEqBand(_)
            | Binding::OutEqLevel
            | Binding::EqBand(_)
            | Binding::EqLevel => s.travel(0.0),
            Binding::Amp(_)
            | Binding::Second(_)
            | Binding::ThirdKnob(_)
            | Binding::PedalDrive
            | Binding::PedalTone
            | Binding::PedalBass
            | Binding::PedalLevel
            | Binding::ToneBass
            | Binding::ToneMid
            | Binding::ToneTreble
            | Binding::ToneLevel => 0.5,
            Binding::PathLevel(_)
            | Binding::SplitLeft
            | Binding::SplitRight
            | Binding::SplitLeftPathLevel => s.travel(0.0),
            Binding::PathPan(_) | Binding::SplitLeftPathPan => 0.5,
        }
    }

    pub fn scale(self) -> Scale {
        use amp_core::{delay, filters, gate};
        match self {
            Binding::Amp(_)
            | Binding::Second(_)
            | Binding::ThirdKnob(_)
            | Binding::PedalDrive
            | Binding::PedalTone
            | Binding::PedalBass
            | Binding::PedalLevel
            | Binding::DelayFeedback
            | Binding::DelayTone
            | Binding::ModDepth
            | Binding::ModTone
            | Binding::ModVolume
            | Binding::ToneBass
            | Binding::ToneMid
            | Binding::ToneTreble
            | Binding::ToneLevel
            | Binding::ReverbDecay
            | Binding::ReverbTone => Scale::Knob,
            Binding::DelayMix | Binding::ModMix | Binding::ReverbMix => Scale::Percent,
            Binding::Bright => Scale::Steps(&["Off", "Mild", "Full"]),
            Binding::Channel => Scale::Steps(&["Main", "Second"]),
            Binding::SecondClean => Scale::Steps(&["Drive", "Clean"]),
            Binding::Third => Scale::Steps(&["Main", "Third"]),
            Binding::Structure => Scale::Steps(&["Structure L", "Structure H"]),
            Binding::Boost => Scale::Steps(&["Boost off", "Boost on"]),
            Binding::LowInput => Scale::Steps(&["Hi", "Lo"]),
            Binding::Vintage => Scale::Steps(&["Modern", "Vintage"]),
            Binding::TubeRectifier => Scale::Steps(&["Diodes", "Tubes"]),
            Binding::SimCab(c) => {
                let (min, max) = c.range();
                match (c, c.names()) {
                    (_, Some(names)) => Scale::Steps(names),
                    (SimControl::DriveOn | SimControl::BodyOn, _) => Scale::Switch,
                    (SimControl::Distance | SimControl::Distance2, _) => Scale::Log {
                        min,
                        max,
                        unit: "cm",
                    },
                    (SimControl::Position | SimControl::Position2, _) => Scale::Linear {
                        min,
                        max,
                        unit: "%",
                    },
                    (SimControl::Angle | SimControl::Angle2, _) => Scale::Linear {
                        min,
                        max,
                        unit: "°",
                    },
                    (SimControl::Pan | SimControl::Pan2, _) => Scale::Pan,
                    _ => Scale::Knob,
                }
            }
            Binding::ReverbType => Scale::Steps(&REVERB_NAMES),
            Binding::SplitMode => Scale::Steps(&["L / R", "Frequency"]),
            Binding::SplitCrossover => Scale::Log {
                min: amp_core::split::CROSSOVER_HZ_RANGE.0,
                max: amp_core::split::CROSSOVER_HZ_RANGE.1,
                unit: "Hz",
            },
            Binding::PedalType => Scale::Steps(&PEDAL_NAMES),
            Binding::DelayKind => Scale::Steps(&DELAY_KINDS),
            Binding::ModKind => Scale::Steps(&MOD_KINDS),
            Binding::ModRate => Scale::Log {
                min: amp_core::modulation::RATE_HZ.0,
                max: amp_core::modulation::RATE_HZ.1,
                unit: "Hz",
            },
            Binding::DelayTime => Scale::Log {
                min: delay::TIME_MS_RANGE.0,
                max: delay::TIME_MS_RANGE.1,
                unit: "ms",
            },
            Binding::DelayOn
            | Binding::DelayHead(_)
            | Binding::DelayPingPong
            | Binding::ModOn
            | Binding::ModSwitch
            | Binding::ModInvert
            | Binding::Jumped
            | Binding::SpeakerLoad
            | Binding::AmpOn
            | Binding::PedalOn
            | Binding::CabOn
            | Binding::SimCabOn
            | Binding::NamOn
            | Binding::SimCabHighPassOn
            | Binding::SimCabLowPassOn
            | Binding::GateOn
            | Binding::HighPassOn
            | Binding::LowPassOn
            | Binding::CabHighPassOn
            | Binding::CabLowPassOn
            | Binding::OutEqOn
            | Binding::EqOn
            | Binding::ToneOn
            | Binding::FiveBandOn
            | Binding::ReverbOn => Scale::Switch,
            Binding::OutEqBand(_) | Binding::OutEqLevel | Binding::EqBand(_) | Binding::EqLevel => {
                Scale::Linear {
                    min: amp_core::eq::GAIN_DB_RANGE.0,
                    max: amp_core::eq::GAIN_DB_RANGE.1,
                    unit: "dB",
                }
            }
            Binding::AmpEq(_) | Binding::FiveBand(_) | Binding::FiveBandLevel => Scale::Linear {
                min: -amp_core::AMP_EQ_RANGE_DB,
                max: amp_core::AMP_EQ_RANGE_DB,
                unit: "dB",
            },
            Binding::GateThreshold => Scale::Linear {
                min: gate::THRESHOLD_DB_RANGE.0,
                max: gate::THRESHOLD_DB_RANGE.1,
                unit: "dB",
            },
            Binding::GateRelease => Scale::Log {
                min: gate::RELEASE_MS_RANGE.0,
                max: gate::RELEASE_MS_RANGE.1,
                unit: "ms",
            },
            Binding::HighPassHz | Binding::CabHighPassHz | Binding::SimCabHighPassHz => {
                Scale::Log {
                    min: filters::HIGH_PASS_HZ_RANGE.0,
                    max: filters::HIGH_PASS_HZ_RANGE.1,
                    unit: "Hz",
                }
            }
            Binding::LowPassHz | Binding::CabLowPassHz | Binding::SimCabLowPassHz => Scale::Log {
                min: filters::LOW_PASS_HZ_RANGE.0,
                max: filters::LOW_PASS_HZ_RANGE.1,
                unit: "Hz",
            },
            Binding::PathLevel(_)
            | Binding::SplitLeft
            | Binding::SplitRight
            | Binding::SplitLeftPathLevel => Scale::Linear {
                min: amp_core::mix::LEVEL_DB_RANGE.0,
                max: amp_core::mix::LEVEL_DB_RANGE.1,
                unit: "dB",
            },
            Binding::NamInput | Binding::NamOutput => Scale::Linear {
                min: amp_core::nam::GAIN_DB_RANGE.0,
                max: amp_core::nam::GAIN_DB_RANGE.1,
                unit: "dB",
            },
            Binding::PathPan(_) | Binding::SplitLeftPathPan => Scale::Pan,
            Binding::Output => Scale::Linear {
                min: amp_core::OUTPUT_DB_RANGE.0,
                max: amp_core::OUTPUT_DB_RANGE.1,
                unit: "dB",
            },
        }
    }
}

/// The delay kinds' names, in [`amp_core::DelayKind::ALL`]'s order: the positions of
/// [`Binding::DelayKind`].
pub const DELAY_KINDS: [&str; 3] = ["Analog Delay", "Tape Echo", "Digital Delay"];

/// The positions of [`ControlKind::HeadSelect`]: which of [`Binding::DelayHead`] each turns on.
pub const HEADS: [[bool; 3]; 7] = [
    [true, false, false],
    [false, true, false],
    [false, false, true],
    [true, true, false],
    [false, true, true],
    [true, false, true],
    [true, true, true],
];

/// The modulation kinds' names, in [`amp_core::ModulationKind::ALL`]'s order.
pub const MOD_KINDS: [&str; 7] = [
    "Chorus",
    "Flanger",
    "Phaser",
    "Micro Pitch",
    "Tremolo",
    "Vibe",
    "Rotary Speaker",
];

/// The position of `kind` on [`Binding::ModKind`].
pub fn mod_kind_index(kind: amp_core::ModulationKind) -> usize {
    amp_core::ModulationKind::ALL
        .iter()
        .position(|k| *k == kind)
        .unwrap_or_default()
}

/// The modulation kind at position `index` of [`Binding::ModKind`].
pub fn mod_kind_at(index: f32) -> amp_core::ModulationKind {
    let i = (index.round().max(0.0) as usize).min(amp_core::ModulationKind::ALL.len() - 1);
    amp_core::ModulationKind::ALL[i]
}

/// The position of `kind` on [`Binding::DelayKind`].
pub fn delay_kind_index(kind: amp_core::DelayKind) -> usize {
    amp_core::DelayKind::ALL
        .iter()
        .position(|k| *k == kind)
        .unwrap_or_default()
}

/// The delay kind at position `index` of [`Binding::DelayKind`].
pub fn delay_kind_at(index: f32) -> amp_core::DelayKind {
    let i = (index.round().max(0.0) as usize).min(amp_core::DelayKind::ALL.len() - 1);
    amp_core::DelayKind::ALL[i]
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlKind {
    /// A 0–10 knob; its radius is half the rect's width.
    Knob,
    /// A two-position switch, on from 0.5 up: it can also drive a knob's binding, for a pedal
    /// that has a switch in its place.
    Toggle,
    /// A row of named positions ([`Scale::Steps`]); a click picks one.
    Choice,
    /// Two or three named positions ([`Scale::Steps`]) as a rocker switch: a box with a lever on
    /// the chosen slot, the names stacked beside it, top to bottom. The rect is the box's height
    /// at ten units a position, from its left edge to the end of the names.
    Switch,
    /// The same choice as a drop-down menu showing the current name.
    Menu,
    /// A pedal's footswitch: a click flips its binding.
    Footswitch,
    /// A light showing its binding; not a control.
    Led,
    /// A light that is also the unit's switch.
    Power,
    /// A button with a light, lit at this step of its binding; a click goes there, or flips a
    /// [`Scale::Switch`].
    Push(u8),
    /// The value in lit digits, dragged up and down like a knob, with or without a pair of arrows
    /// under it.
    Readout { arrows: bool },
    /// A big needle over a scale in seconds, dragged like a knob: the reverb's decay.
    Dial,
    /// The signal's level on a needle; not a control.
    Vu,
    /// The tape passing its heads, the ones that play lit, and when each repeats; not a control.
    TapeLoop,
    /// The tape's heads as one selector with every combination of [`HEADS`].
    HeadSelect,
    /// The organ's half-moon switch: down to the left is off.
    HalfMoon,
    /// The amp model, with a menu of the archetypes.
    ModelSelect,
    /// The cabinet's IR file.
    FileSelect(BlockKind),
    /// Open the IR folder.
    OpenFolder(BlockKind),
    /// Read the IR folder again.
    Rescan(BlockKind),
    /// One line on the IR's state.
    FileStatus(BlockKind),
    /// The cabinet from the front: the simulated one's speakers and its microphone, dragged
    /// from a cone's centre to its edge.
    CabFront,
    /// The simulated cabinet from the side: its back, and the microphone's distance (dragged)
    /// and angle.
    CabSide,
    /// A vertical fader: `0.0..=1.0` from bottom to top, a click on its centre mark or a
    /// double click brings it back to its default.
    Slider,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Control {
    pub kind: ControlKind,
    /// As printed on the original panel.
    pub label: &'static str,
    pub rect: Rect,
    pub binding: Option<Binding>,
    /// The panel's knob turns the opposite way to its binding (the AC30's Cut against Presence).
    pub inverted: bool,
    /// The positions of its list a [`ControlKind::Menu`] offers; empty for all.
    pub offers: &'static [usize],
    /// The names of a [`ControlKind::Choice`] or [`ControlKind::Switch`]'s positions as this amp
    /// prints them, left to right or top to bottom;
    /// empty for the binding's own.
    pub names: &'static [&'static str],
}

impl Control {
    pub const fn knob(label: &'static str, x: f32, y: f32, r: f32, binding: Binding) -> Self {
        Self {
            kind: ControlKind::Knob,
            label,
            rect: Rect::around(x, y, r),
            binding: Some(binding),
            inverted: false,
            offers: &[],
            names: &[],
        }
    }

    pub const fn inverted(self) -> Self {
        Self {
            inverted: true,
            ..self
        }
    }

    pub const fn widget(kind: ControlKind, label: &'static str, rect: Rect) -> Self {
        Self {
            kind,
            label,
            rect,
            binding: None,
            inverted: false,
            offers: &[],
            names: &[],
        }
    }

    pub const fn bound(self, binding: Binding) -> Self {
        Self {
            binding: Some(binding),
            ..self
        }
    }

    pub const fn offering(self, offers: &'static [usize]) -> Self {
        Self { offers, ..self }
    }

    pub const fn named(self, names: &'static [&'static str]) -> Self {
        Self { names, ..self }
    }

    /// The scale of its positions: by its own names if it has any, else the binding's.
    pub fn steps(&self) -> Option<Scale> {
        if self.names.is_empty() {
            self.binding.map(Binding::scale)
        } else {
            Some(Scale::Steps(self.names))
        }
    }

    /// The value shown on the face, from the binding's value.
    pub fn shown(&self, value: f32) -> f32 {
        if self.inverted { 1.0 - value } else { value }
    }

    /// The binding's value, from the value turned on the face. Its own inverse.
    pub fn stored(&self, shown: f32) -> f32 {
        self.shown(shown)
    }
}

/// A module's face.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Face {
    /// Size in face units.
    pub width: f32,
    pub height: f32,
    pub drawing: &'static [Shape],
    pub controls: &'static [Control],
    /// The switch that turns the block on or bypasses it, shown on its tile in the chain view.
    pub power: Option<Binding>,
}

impl Face {
    /// Whether the face has a control for `binding`.
    pub fn binds(&self, binding: Binding) -> bool {
        self.controls.iter().any(|c| c.binding == Some(binding))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scales_round_trip_and_read_well() {
        for b in [
            Binding::PedalDrive,
            Binding::GateThreshold,
            Binding::GateRelease,
            Binding::HighPassHz,
            Binding::LowPassHz,
        ] {
            let s = b.scale();
            for t in [0.0, 0.25, 0.5, 1.0] {
                assert!((s.travel(s.plain(t)) - t).abs() < 1e-5, "{b:?} {t}");
            }
        }
        let hz = Binding::HighPassHz.scale();
        assert_eq!(hz.format(hz.travel(80.0)), "80 Hz");
        let lp = Binding::LowPassHz.scale();
        assert_eq!(lp.format(lp.travel(8000.0)), "8.0 kHz");
        assert_eq!(Binding::GateThreshold.scale().format(0.0), "-90 dB");
        assert_eq!(Binding::PedalDrive.scale().format(0.5), "5.0");
    }

    #[test]
    fn delay_bindings_read_in_their_units() {
        let time = Binding::DelayTime.scale();
        assert_eq!(time.format(time.travel(380.0)), "380 ms");
        assert!((time.plain(Binding::DelayTime.default_travel()) - 380.0).abs() < 0.5);
        let kind = Binding::DelayKind.scale();
        for (i, k) in amp_core::DelayKind::ALL.into_iter().enumerate() {
            let travel = kind.travel(i as f32);
            assert_eq!(delay_kind_at(kind.plain(travel)), k);
            assert!(kind.format(travel).starts_with(k.display_name()));
        }
        assert_eq!(kind.travel(1.0), 0.5);
        assert_eq!(delay_kind_at(kind.plain(0.4)), amp_core::DelayKind::Tape);
    }

    #[test]
    fn pedal_type_steps_name_the_kinds() {
        let kind = Binding::PedalType.scale();
        for (i, k) in PEDAL_KINDS.into_iter().enumerate() {
            assert_eq!(kind.format(kind.travel(i as f32)), k.display_name());
        }
    }
}
