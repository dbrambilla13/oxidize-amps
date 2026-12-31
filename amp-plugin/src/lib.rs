//! The amplifier as a plugin. All the sound is in `amp-core`; this crate maps host parameters
//! onto [`Controls`] and feeds blocks through.

use std::num::NonZeroU32;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use amp_core::{
    AMP_EQ_BANDS, AMP_EQ_HZ, AMP_EQ_RANGE_DB, Archetype, Bright, Chain, Channel, Controls,
    DEFAULT_INPUT_DB, DelayControls, DelayKind, EqControls, FilterControls, GateControls,
    INPUT_DB_RANGE, ModulationControls, ModulationKind, NamControls, OverdriveControls,
    OverdriveKind, Oversampling, PathControls, ReverbControls, ReverbKind, SimCab, SimControl,
    SplitControls, SplitMode, ToneEqControls, delay, eq, filters, gate, mix, modulation, split,
};
use amp_ui::{AmpControl, Binding, BlockId, BlockKind, Grid};
use nice_plug::plugin::ParamValue;
use nice_plug::prelude::*;

mod editor;

use amp_ir as cab;
use amp_ir::{
    CAB_STAGES, CABS, CabShared, CabStage, LevelShared, LevelStage, NAMS, NamShared, RIG_BLOCK,
    Rig, RigControls, SIM_CABS,
};

pub struct AmpPlugin {
    params: Arc<AmpParams>,
    /// Every block, run the way the grid draws them.
    rig: Rig,
    /// The grid the rig runs, the last one the audio thread could take.
    grid: Grid,
    /// Each convolver's cabinet (in [`CAB_STAGES`]' order), loaded off the audio thread.
    shared: [Arc<CabShared>; CAB_STAGES],
    nams: [Arc<NamShared>; NAMS],
    /// What each simulated cabinet was last computed for, and whether that is still going on.
    sims: [SimCab; SIM_CABS],
    sim_busy: Arc<[AtomicBool; SIM_CABS]>,
    levels: LevelStage,
    level_shared: Arc<LevelShared>,
    /// The layout has two inputs, so Input channel chooses between them.
    stereo_in: bool,
}

#[derive(Enum, Debug, Clone, Copy, PartialEq)]
enum Style {
    #[id = "chime"]
    #[name = "Top Boost 30"]
    Chime,
    #[id = "clean"]
    #[name = "Blackface Twin"]
    Clean,
    #[id = "crunch"]
    #[name = "Plexi 59"]
    Crunch,
    #[id = "lead"]
    #[name = "Brit 800"]
    Lead,
    #[id = "boutique"]
    #[name = "Wreck Express"]
    Boutique,
    #[id = "modern"]
    #[name = "Lead 6160"]
    Modern,
    #[id = "american_lead"]
    #[name = "Solo 100"]
    AmericanLead,
    #[id = "boutique_lead"]
    #[name = "Little Box"]
    BoutiqueLead,
    #[id = "california_lead"]
    #[name = "Landmark 2C+"]
    CaliforniaLead,
    #[id = "rectified_lead"]
    #[name = "Double Recto"]
    RectifiedLead,
    #[id = "bavarian_lead"]
    #[name = "Euphoria 101"]
    BavarianLead,
}

/// The delay block's kind. Ids are stored in hosts' projects: never rename them.
#[derive(Enum, Debug, Clone, Copy, PartialEq)]
enum DelayType {
    #[id = "analog"]
    #[name = "Analog"]
    Analog,
    #[id = "tape"]
    #[name = "Tape"]
    Tape,
    #[id = "digital"]
    #[name = "Digital"]
    Digital,
}

impl From<DelayType> for DelayKind {
    fn from(t: DelayType) -> Self {
        match t {
            DelayType::Analog => DelayKind::Analog,
            DelayType::Tape => DelayKind::Tape,
            DelayType::Digital => DelayKind::Digital,
        }
    }
}

impl From<DelayKind> for DelayType {
    fn from(k: DelayKind) -> Self {
        match k {
            DelayKind::Analog => DelayType::Analog,
            DelayKind::Tape => DelayType::Tape,
            DelayKind::Digital => DelayType::Digital,
        }
    }
}

/// The modulation block's kind. Ids are stored in hosts' projects: never rename them.
#[derive(Enum, Debug, Clone, Copy, PartialEq)]
enum ModType {
    #[id = "chorus"]
    #[name = "Chorus"]
    Chorus,
    #[id = "flanger"]
    #[name = "Flanger"]
    Flanger,
    #[id = "phaser"]
    #[name = "Phaser"]
    Phaser,
    #[id = "detune"]
    #[name = "Micro Pitch"]
    Detune,
    #[id = "tremolo"]
    #[name = "Tremolo"]
    Tremolo,
    #[id = "vibe"]
    #[name = "Vibe"]
    Vibe,
    #[id = "rotary"]
    #[name = "Rotary Speaker"]
    Rotary,
    // Slots kept for later types, as in [`PedalType`]: the list must not grow once released. The
    // panel never offers them; if a host sets one, it plays as the default type.
    #[id = "reserved8"]
    #[name = "Reserved 8"]
    Reserved8,
    #[id = "reserved9"]
    #[name = "Reserved 9"]
    Reserved9,
    #[id = "reserved10"]
    #[name = "Reserved 10"]
    Reserved10,
    #[id = "reserved11"]
    #[name = "Reserved 11"]
    Reserved11,
    #[id = "reserved12"]
    #[name = "Reserved 12"]
    Reserved12,
    #[id = "reserved13"]
    #[name = "Reserved 13"]
    Reserved13,
    #[id = "reserved14"]
    #[name = "Reserved 14"]
    Reserved14,
    #[id = "reserved15"]
    #[name = "Reserved 15"]
    Reserved15,
    #[id = "reserved16"]
    #[name = "Reserved 16"]
    Reserved16,
}

impl From<ModType> for ModulationKind {
    fn from(t: ModType) -> Self {
        match t {
            ModType::Chorus => ModulationKind::Chorus,
            ModType::Flanger => ModulationKind::Flanger,
            ModType::Phaser => ModulationKind::Phaser,
            ModType::Detune => ModulationKind::Detune,
            ModType::Tremolo => ModulationKind::Tremolo,
            ModType::Vibe => ModulationKind::Vibe,
            ModType::Rotary => ModulationKind::Rotary,
            _ => ModulationKind::default(),
        }
    }
}

impl From<ModulationKind> for ModType {
    fn from(k: ModulationKind) -> Self {
        match k {
            ModulationKind::Chorus => ModType::Chorus,
            ModulationKind::Flanger => ModType::Flanger,
            ModulationKind::Phaser => ModType::Phaser,
            ModulationKind::Detune => ModType::Detune,
            ModulationKind::Tremolo => ModType::Tremolo,
            ModulationKind::Vibe => ModType::Vibe,
            ModulationKind::Rotary => ModType::Rotary,
        }
    }
}

/// Which of a stereo input's two channels carries the guitar. The amp is mono: the other one is
/// ignored. On a mono track there is only one, and this does nothing.
#[derive(Enum, Debug, Clone, Copy, PartialEq)]
enum InputChannel {
    #[id = "in1"]
    #[name = "Input 1"]
    One,
    #[id = "in2"]
    #[name = "Input 2"]
    Two,
}

/// [`Oversampling`] as the host shows it. Ids are saved in hosts' projects.
#[derive(Enum, Debug, Clone, Copy, PartialEq)]
pub(crate) enum InternalRate {
    #[id = "low"]
    #[name = "96 kHz"]
    Low,
    #[id = "standard"]
    #[name = "192 kHz"]
    Standard,
    #[id = "high"]
    #[name = "384 kHz"]
    High,
    #[id = "hybrid"]
    #[name = "Hybrid"]
    Hybrid,
}

impl From<InternalRate> for Oversampling {
    fn from(rate: InternalRate) -> Self {
        match rate {
            InternalRate::Low => Self::Low,
            InternalRate::Standard => Self::Standard,
            InternalRate::High => Self::High,
            InternalRate::Hybrid => Self::Hybrid,
        }
    }
}

/// The overdrive pedal's kinds, as the host shows them. Ids are saved in hosts' projects.
#[derive(Enum, Debug, Clone, Copy, PartialEq)]
pub(crate) enum PedalType {
    #[id = "green"]
    #[name = "Scream 808"]
    Green,
    #[id = "yellow"]
    #[name = "Super Drive"]
    Yellow,
    #[id = "gold"]
    #[name = "Gold Horse"]
    Gold,
    #[id = "blue"]
    #[name = "Red Pre"]
    Blue,
    #[id = "clean"]
    #[name = "Clean Lift"]
    Clean,
    #[id = "treble"]
    #[name = "Range Booster"]
    Treble,
    #[id = "mid"]
    #[name = "Mid Booster"]
    Mid,
    #[id = "tape"]
    #[name = "Tape Pre"]
    Tape,
    #[id = "dyna"]
    #[name = "Comp 72"]
    Dyna,
    #[id = "ross"]
    #[name = "Grey Comp"]
    Ross,
    #[id = "sustain"]
    #[name = "Sustainer 81"]
    Sustain,
    // Slots kept for later pedals: hosts store an enum's automation as position / (count - 1),
    // so the list must not grow once released. Never offered by the panel; if a host sets one,
    // it plays as the default pedal. A new pedal takes the first free slot and keeps its id.
    #[id = "reserved12"]
    #[name = "Reserved 12"]
    Reserved12,
    #[id = "reserved13"]
    #[name = "Reserved 13"]
    Reserved13,
    #[id = "reserved14"]
    #[name = "Reserved 14"]
    Reserved14,
    #[id = "reserved15"]
    #[name = "Reserved 15"]
    Reserved15,
    #[id = "reserved16"]
    #[name = "Reserved 16"]
    Reserved16,
}

impl From<PedalType> for OverdriveKind {
    fn from(t: PedalType) -> Self {
        match t {
            PedalType::Green => OverdriveKind::Green,
            PedalType::Yellow => OverdriveKind::Yellow,
            PedalType::Gold => OverdriveKind::Gold,
            PedalType::Blue => OverdriveKind::Blue,
            PedalType::Clean => OverdriveKind::Clean,
            PedalType::Treble => OverdriveKind::Treble,
            PedalType::Mid => OverdriveKind::Mid,
            PedalType::Tape => OverdriveKind::Tape,
            PedalType::Dyna => OverdriveKind::Dyna,
            PedalType::Ross => OverdriveKind::Ross,
            PedalType::Sustain => OverdriveKind::Sustain,
            _ => OverdriveKind::default(),
        }
    }
}

/// The reverb's kinds, as the host shows them. Ids are saved in hosts' projects.
#[derive(Enum, Debug, Clone, Copy, PartialEq)]
pub(crate) enum ReverbType {
    #[id = "spring"]
    #[name = "Spring"]
    Spring,
    #[id = "room"]
    #[name = "Room"]
    Room,
    #[id = "plate"]
    #[name = "Plate"]
    Plate,
    #[id = "hall"]
    #[name = "Hall"]
    Hall,
}

impl From<ReverbType> for ReverbKind {
    fn from(t: ReverbType) -> Self {
        match t {
            ReverbType::Spring => ReverbKind::Spring,
            ReverbType::Room => ReverbKind::Room,
            ReverbType::Plate => ReverbKind::Plate,
            ReverbType::Hall => ReverbKind::Hall,
        }
    }
}

/// How a Split takes the signal apart, as the host shows it. Ids are saved in hosts' projects.
#[derive(Enum, Debug, Clone, Copy, PartialEq)]
pub(crate) enum SplitType {
    #[id = "sides"]
    #[name = "L / R"]
    Sides,
    #[id = "frequency"]
    #[name = "Frequency"]
    Frequency,
}

impl From<SplitType> for SplitMode {
    fn from(t: SplitType) -> Self {
        match t {
            SplitType::Sides => SplitMode::Sides,
            SplitType::Frequency => SplitMode::Frequency,
        }
    }
}

/// The Bright switch, as the host shows it. Ids are saved in hosts' projects.
#[derive(Enum, Debug, Clone, Copy, PartialEq)]
pub(crate) enum BrightSwitch {
    #[id = "off"]
    #[name = "Off"]
    Off,
    #[id = "mild"]
    #[name = "Mild"]
    Mild,
    #[id = "full"]
    #[name = "Full"]
    Full,
}

impl From<BrightSwitch> for Bright {
    fn from(b: BrightSwitch) -> Self {
        match b {
            BrightSwitch::Off => Bright::Off,
            BrightSwitch::Mild => Bright::Mild,
            BrightSwitch::Full => Bright::Full,
        }
    }
}

impl From<Style> for Archetype {
    fn from(style: Style) -> Self {
        match style {
            Style::Chime => Archetype::BritishChime,
            Style::Clean => Archetype::AmericanClean,
            Style::Crunch => Archetype::BritishCrunch,
            Style::Lead => Archetype::BritishLead,
            Style::Boutique => Archetype::BoutiqueCrunch,
            Style::Modern => Archetype::ModernHighGain,
            Style::AmericanLead => Archetype::AmericanLead,
            Style::BoutiqueLead => Archetype::BoutiqueLead,
            Style::CaliforniaLead => Archetype::CaliforniaLead,
            Style::RectifiedLead => Archetype::RectifiedLead,
            Style::BavarianLead => Archetype::BavarianLead,
        }
    }
}

/// One amp's own controls. Each style keeps its own set, so switching style brings back its
/// settings. Parameter ids are stored in hosts' projects: never rename them.
#[derive(Params)]
struct AmpKnobs {
    #[id = "gain"]
    gain: FloatParam,
    #[id = "bass"]
    bass: FloatParam,
    #[id = "mid"]
    mid: FloatParam,
    #[id = "treble"]
    treble: FloatParam,
    #[id = "presence"]
    presence: FloatParam,
    #[id = "master"]
    master: FloatParam,
    #[id = "output"]
    output_db: FloatParam,
    /// Resonance, Depth or Thump. This and the two switches are hidden from the host on the
    /// amps without them.
    #[id = "resonance"]
    resonance: FloatParam,
    #[id = "bright"]
    bright: EnumParam<BrightSwitch>,
    #[id = "low_input"]
    low_input: BoolParam,
}

impl AmpKnobs {
    /// `prefix` names the amp's copy ("" for the first, "Amp 2 " for the second).
    fn new(prefix: &str, style: Style) -> Self {
        let name = |n: &str| format!("{prefix}{n}");
        let chain = Chain::for_archetype(style.into());
        let second = Chain::for_channel(style.into(), Channel::Second);
        let mut resonance = knob_at(&name("Resonance"), 0.0);
        if chain.power.depth.is_none() {
            resonance = resonance.hide();
        }
        let mut bright = EnumParam::new(name("Bright"), BrightSwitch::Off);
        if chain.bright.is_none() && second.bright.is_none() {
            bright = bright.hide();
        }
        let mut low_input = BoolParam::new(name("Low input"), false);
        if !chain.low_input {
            low_input = low_input.hide();
        }
        Self {
            resonance,
            bright,
            low_input,
            gain: knob(&name("Gain")),
            bass: knob(&name("Bass")),
            mid: knob(&name("Mid")),
            treble: knob(&name("Treble")),
            presence: knob(&name("Presence")),
            master: knob(&name("Master")),
            output_db: FloatParam::new(
                name("Output"),
                DEFAULT_OUTPUT_DB,
                FloatRange::Linear {
                    min: amp_core::OUTPUT_DB_RANGE.0,
                    max: amp_core::OUTPUT_DB_RANGE.1,
                },
            )
            .with_step_size(0.1)
            .with_unit(" dB")
            .with_value_to_string(formatters::v2s_f32_rounded(1)),
        }
    }
}

/// The knobs an amp's second channel has of its own.
#[derive(Params)]
struct ChannelKnobs {
    #[id = "gain"]
    gain: FloatParam,
    #[id = "bass"]
    bass: FloatParam,
    #[id = "mid"]
    mid: FloatParam,
    #[id = "treble"]
    treble: FloatParam,
    #[id = "presence"]
    presence: FloatParam,
    #[id = "master"]
    master: FloatParam,
}

impl ChannelKnobs {
    fn new(name: &str) -> Self {
        let own = |n: &str| knob(&format!("{name} {n}"));
        Self {
            gain: own("Gain"),
            bass: own("Bass"),
            mid: own("Mid"),
            treble: own("Treble"),
            presence: own("Presence"),
            master: own("Master"),
        }
    }

    /// The knob of `control`: no face binds one that is not here.
    fn knob(&self, control: AmpControl) -> &FloatParam {
        match control {
            AmpControl::Bass => &self.bass,
            AmpControl::Mid => &self.mid,
            AmpControl::Treble => &self.treble,
            AmpControl::Presence => &self.presence,
            AmpControl::Master => &self.master,
            AmpControl::Gain
            | AmpControl::Resonance
            | AmpControl::LeadDrive
            | AmpControl::LeadMaster => &self.gain,
        }
    }
}

/// The same where the two channels share the tone controls.
#[derive(Params)]
struct GainAndMaster {
    #[id = "gain"]
    gain: FloatParam,
    #[id = "master"]
    master: FloatParam,
}

impl GainAndMaster {
    fn new(name: &str) -> Self {
        Self {
            gain: knob(&format!("{name} Gain")),
            master: knob(&format!("{name} Master")),
        }
    }

    fn knob(&self, control: AmpControl) -> Option<&FloatParam> {
        match control {
            AmpControl::Gain => Some(&self.gain),
            AmpControl::Master => Some(&self.master),
            _ => None,
        }
    }
}

/// Output level every style starts from, in dB: each archetype's own output level
/// ([`amp_core::Chain::level_db`]) already brings it to [`amp_core::OUTPUT_TARGET_LUFS`] at noon.
const DEFAULT_OUTPUT_DB: f32 = 0.0;

/// One amp block: its style, each style's own knobs, and its switches. The first copy keeps
/// the ids from before there were copies; Blackface Twin keeps the ids every style shared
/// before each had its own set. Parameter ids are stored in hosts' projects: never rename them.
#[derive(Params)]
struct AmpBlock {
    #[id = "style"]
    style: EnumParam<Style>,
    #[nested(group = "Blackface Twin")]
    clean: AmpKnobs,
    #[nested(id_prefix = "crunch", group = "Plexi 59")]
    crunch: AmpKnobs,
    #[nested(id_prefix = "chime", group = "Top Boost 30")]
    chime: AmpKnobs,
    #[nested(id_prefix = "lead", group = "Brit 800")]
    lead: AmpKnobs,
    #[nested(id_prefix = "boutique", group = "Wreck Express")]
    boutique: AmpKnobs,
    #[nested(id_prefix = "modern", group = "Lead 6160")]
    modern: AmpKnobs,
    #[nested(id_prefix = "american_lead", group = "Solo 100")]
    american_lead: AmpKnobs,
    #[nested(id_prefix = "boutique_lead", group = "Little Box")]
    boutique_lead: AmpKnobs,
    /// Top Boost 30's and Plexi 59's channel switches, and their normal channels' volumes.
    #[id = "chime_channel"]
    chime_channel: BoolParam,
    #[id = "chime_ch2_gain"]
    chime_volume: FloatParam,
    #[id = "crunch_channel"]
    crunch_channel: BoolParam,
    #[id = "crunch_ch2_gain"]
    crunch_volume: FloatParam,
    /// Lead 6160's channel switch, and its rhythm channel's knobs and Clean switch.
    #[id = "modern_channel"]
    modern_channel: BoolParam,
    #[nested(id_prefix = "modern_ch2", group = "Lead 6160 Rhythm")]
    modern_ch2: GainAndMaster,
    #[id = "modern_ch2_clean"]
    modern_clean: BoolParam,
    /// Solo 100's channel switch, and its normal channel's knobs and Clean switch.
    #[id = "american_lead_channel"]
    american_channel: BoolParam,
    #[nested(id_prefix = "american_lead_ch2", group = "Solo 100 Normal")]
    american_ch2: GainAndMaster,
    #[id = "american_lead_ch2_clean"]
    american_clean: BoolParam,
    /// Little Box's channel switch, and its channel 1's knobs.
    #[id = "boutique_lead_channel"]
    boutique_channel: BoolParam,
    #[nested(id_prefix = "boutique_lead_ch2", group = "Little Box Channel 1")]
    boutique_ch2: GainAndMaster,
    #[nested(id_prefix = "california_lead", group = "Landmark 2C+")]
    california_lead: AmpKnobs,
    /// Landmark 2C+'s channel switch, the lead circuit's two knobs and the five-band equalizer.
    #[id = "california_lead_channel"]
    california_channel: BoolParam,
    #[id = "lead_drive"]
    lead_drive: FloatParam,
    /// Not `lead_master`: that is Brit 800's Master.
    #[id = "california_lead_volume"]
    lead_master: FloatParam,
    #[id = "amp_eq80"]
    eq80: FloatParam,
    #[id = "amp_eq240"]
    eq240: FloatParam,
    #[id = "amp_eq750"]
    eq750: FloatParam,
    #[id = "amp_eq2200"]
    eq2200: FloatParam,
    #[id = "amp_eq6600"]
    eq6600: FloatParam,
    #[nested(id_prefix = "rectified_lead", group = "Double Recto")]
    rectified_lead: AmpKnobs,
    /// Double Recto's two switches: Vintage instead of Modern, tubes instead of diodes.
    #[id = "vintage"]
    vintage: BoolParam,
    #[id = "tube_rectifier"]
    tube_rectifier: BoolParam,
    /// Double Recto's channel switch, and its orange channel's knobs and Clean switch.
    #[id = "rectified_lead_channel"]
    rectified_channel: BoolParam,
    #[nested(id_prefix = "rectified_lead_ch2", group = "Double Recto Orange")]
    rectified_ch2: ChannelKnobs,
    #[id = "rectified_lead_ch2_clean"]
    rectified_clean: BoolParam,
    #[nested(id_prefix = "bavarian_lead", group = "Euphoria 101")]
    bavarian_lead: AmpKnobs,
    /// Euphoria 101's channel switches (clean instead of lead, red instead of blue), the clean
    /// and red channels' knobs, and its Structure and Boost switches.
    #[id = "bavarian_lead_channel"]
    bavarian_channel: BoolParam,
    #[id = "bavarian_lead_channel3"]
    bavarian_red: BoolParam,
    #[nested(id_prefix = "bavarian_lead_ch2", group = "Euphoria 101 Clean")]
    bavarian_ch2: ChannelKnobs,
    #[nested(id_prefix = "bavarian_lead_ch3", group = "Euphoria 101 Red")]
    bavarian_ch3: GainAndMaster,
    #[id = "bavarian_lead_structure"]
    structure: BoolParam,
    #[id = "bavarian_lead_boost"]
    boost: BoolParam,
    #[id = "jumped"]
    jumped: BoolParam,
    /// The amp block on, or bypassed (the guitar passes clean).
    #[id = "amp_on"]
    amp_on: BoolParam,
}

impl AmpBlock {
    fn new(prefix: &str) -> Self {
        let name = |n: &str| format!("{prefix}{n}");
        let band = |i: usize| amp_eq_gain(name(&format!("Amp EQ {} Hz", AMP_EQ_HZ[i])));
        Self {
            style: EnumParam::new(name("Style"), Style::Clean),
            clean: AmpKnobs::new(prefix, Style::Clean),
            crunch: AmpKnobs::new(prefix, Style::Crunch),
            chime: AmpKnobs::new(prefix, Style::Chime),
            lead: AmpKnobs::new(prefix, Style::Lead),
            boutique: AmpKnobs::new(prefix, Style::Boutique),
            modern: AmpKnobs::new(prefix, Style::Modern),
            american_lead: AmpKnobs::new(prefix, Style::AmericanLead),
            boutique_lead: AmpKnobs::new(prefix, Style::BoutiqueLead),
            chime_channel: BoolParam::new(name("Top Boost 30 Normal channel"), false),
            chime_volume: knob(&name("Top Boost 30 Normal Volume")),
            crunch_channel: BoolParam::new(name("Plexi 59 Normal channel"), false),
            crunch_volume: knob(&name("Plexi 59 Volume II")),
            modern_channel: BoolParam::new(name("Lead 6160 Rhythm channel"), false),
            modern_ch2: GainAndMaster::new(&name("Lead 6160 Rhythm")),
            modern_clean: BoolParam::new(name("Lead 6160 Rhythm clean"), false),
            american_channel: BoolParam::new(name("Normal channel"), false),
            american_ch2: GainAndMaster::new(&name("Normal")),
            american_clean: BoolParam::new(name("Normal clean"), false),
            boutique_channel: BoolParam::new(name("Channel 1"), false),
            boutique_ch2: GainAndMaster::new(&name("Channel 1")),
            california_lead: AmpKnobs::new(prefix, Style::CaliforniaLead),
            california_channel: BoolParam::new(name("Rhythm channel"), false),
            lead_drive: knob(&name("Lead Drive")),
            lead_master: knob(&name("Lead Master")),
            eq80: band(0),
            eq240: band(1),
            eq750: band(2),
            eq2200: band(3),
            eq6600: band(4),
            rectified_lead: AmpKnobs::new(prefix, Style::RectifiedLead),
            vintage: BoolParam::new(name("Vintage"), false),
            tube_rectifier: BoolParam::new(name("Tube rectifier"), false),
            rectified_channel: BoolParam::new(name("Orange channel"), false),
            rectified_ch2: ChannelKnobs::new(&name("Orange")),
            rectified_clean: BoolParam::new(name("Orange clean"), false),
            bavarian_lead: AmpKnobs::new(prefix, Style::BavarianLead),
            bavarian_channel: BoolParam::new(name("Euphoria 101 Clean channel"), false),
            bavarian_red: BoolParam::new(name("Euphoria 101 Red channel"), false),
            bavarian_ch2: ChannelKnobs::new(&name("Euphoria 101 Clean")),
            bavarian_ch3: GainAndMaster::new(&name("Euphoria 101 Red")),
            structure: BoolParam::new(name("Structure high"), false),
            boost: BoolParam::new(name("Boost"), false),
            jumped: BoolParam::new(name("Jumped inputs"), false),
            amp_on: BoolParam::new(name("Amp"), true),
        }
    }

    /// The controls of `style`'s own amp.
    fn knobs(&self, style: Style) -> &AmpKnobs {
        match style {
            Style::Chime => &self.chime,
            Style::Clean => &self.clean,
            Style::Crunch => &self.crunch,
            Style::Lead => &self.lead,
            Style::Boutique => &self.boutique,
            Style::Modern => &self.modern,
            Style::AmericanLead => &self.american_lead,
            Style::BoutiqueLead => &self.boutique_lead,
            Style::CaliforniaLead => &self.california_lead,
            Style::RectifiedLead => &self.rectified_lead,
            Style::BavarianLead => &self.bavarian_lead,
        }
    }

    /// `style`'s second channel on, and its Clean switch. An amp with one channel, or without the
    /// switch, ignores the Double Recto's ([`Chain::for_channel`]).
    fn channel(&self, style: Style) -> [&BoolParam; 2] {
        match style {
            Style::Chime => [&self.chime_channel, &self.rectified_clean],
            Style::Crunch => [&self.crunch_channel, &self.rectified_clean],
            Style::Modern => [&self.modern_channel, &self.modern_clean],
            Style::AmericanLead => [&self.american_channel, &self.american_clean],
            Style::BoutiqueLead => [&self.boutique_channel, &self.rectified_clean],
            Style::CaliforniaLead => [&self.california_channel, &self.rectified_clean],
            Style::BavarianLead => [&self.bavarian_channel, &self.rectified_clean],
            _ => [&self.rectified_channel, &self.rectified_clean],
        }
    }

    /// The second channel's own knob; `None` where the two channels share it.
    fn second(&self, style: Style, control: AmpControl) -> Option<&FloatParam> {
        match style {
            Style::Chime => (control == AmpControl::Gain).then_some(&self.chime_volume),
            Style::Crunch => (control == AmpControl::Gain).then_some(&self.crunch_volume),
            Style::Modern => self.modern_ch2.knob(control),
            Style::AmericanLead => self.american_ch2.knob(control),
            Style::BoutiqueLead => self.boutique_ch2.knob(control),
            Style::RectifiedLead => Some(self.rectified_ch2.knob(control)),
            Style::BavarianLead => Some(self.bavarian_ch2.knob(control)),
            _ => None,
        }
    }

    fn eq_bands(&self) -> [&FloatParam; AMP_EQ_BANDS] {
        [
            &self.eq80,
            &self.eq240,
            &self.eq750,
            &self.eq2200,
            &self.eq6600,
        ]
    }

    fn eq_band(&self, i: u8) -> &FloatParam {
        self.eq_bands()[usize::from(i).min(AMP_EQ_BANDS - 1)]
    }

    /// The chosen style's knobs.
    fn chosen(&self) -> &AmpKnobs {
        self.knobs(self.style.value())
    }
}

/// One overdrive pedal. The first copy keeps the ids from before there were copies.
#[derive(Params)]
struct PedalParams {
    #[id = "od_on"]
    on: BoolParam,
    #[id = "od_type"]
    kind: EnumParam<PedalType>,
    #[id = "od_drive"]
    drive: FloatParam,
    #[id = "od_tone"]
    tone: FloatParam,
    #[id = "od_level"]
    level: FloatParam,
    #[id = "od_bass"]
    bass: FloatParam,
}

impl PedalParams {
    /// `name` is the copy's: "Overdrive", "Overdrive 2"…
    fn new(name: &str) -> Self {
        Self {
            on: BoolParam::new(name, false),
            kind: EnumParam::new(format!("{name} type"), PedalType::Green),
            drive: knob(&format!("{name} drive")),
            tone: knob(&format!("{name} tone")),
            level: knob(&format!("{name} level")),
            bass: knob(&format!("{name} bass")),
        }
    }
}

/// One delay. The first copy keeps the ids from before there were copies. Off by default.
#[derive(Params)]
struct DelayParams {
    #[id = "dly_on"]
    on: BoolParam,
    #[id = "dly_type"]
    kind: EnumParam<DelayType>,
    #[id = "dly_time"]
    time: FloatParam,
    #[id = "dly_fb"]
    feedback: FloatParam,
    #[id = "dly_tone"]
    tone: FloatParam,
    #[id = "dly_mix"]
    mix: FloatParam,
    /// The Tape's playback heads.
    #[id = "dly_head1"]
    head_1: BoolParam,
    #[id = "dly_head2"]
    head_2: BoolParam,
    #[id = "dly_head3"]
    head_3: BoolParam,
    #[id = "dly_ping"]
    ping_pong: BoolParam,
}

impl DelayParams {
    /// `name` is the copy's: "Delay", "Delay 2"…
    fn new(name: &str) -> Self {
        let d = DelayControls::default();
        Self {
            on: BoolParam::new(name, false),
            kind: EnumParam::new(format!("{name} type"), DelayKind::default().into()),
            time: FloatParam::new(
                format!("{name} time"),
                delay::DEFAULT_TIME_MS,
                FloatRange::Skewed {
                    min: delay::TIME_MS_RANGE.0,
                    max: delay::TIME_MS_RANGE.1,
                    factor: FloatRange::skew_factor(-2.0),
                },
            )
            .with_step_size(1.0)
            .with_unit(" ms")
            .with_value_to_string(formatters::v2s_f32_rounded(0)),
            feedback: knob_at(&format!("{name} feedback"), d.feedback),
            tone: knob_at(&format!("{name} tone"), d.tone),
            mix: mix_at(&format!("{name} mix"), d.mix),
            head_1: BoolParam::new(format!("{name} head 1"), d.heads[0]),
            head_2: BoolParam::new(format!("{name} head 2"), d.heads[1]),
            head_3: BoolParam::new(format!("{name} head 3"), d.heads[2]),
            ping_pong: BoolParam::new(format!("{name} ping-pong"), d.ping_pong),
        }
    }
}

/// An IR's or a simulated cabinet's own high-pass and low-pass, after its IR. Off by default.
#[derive(Params)]
struct CabFilterParams {
    #[id = "cab_hpf_on"]
    high_pass_on: BoolParam,
    #[id = "cab_hpf_hz"]
    high_pass_hz: FloatParam,
    #[id = "cab_lpf_on"]
    low_pass_on: BoolParam,
    #[id = "cab_lpf_hz"]
    low_pass_hz: FloatParam,
}

impl CabFilterParams {
    /// `name` is the block's: "IR", "Cab 2".
    fn new(name: &str) -> Self {
        Self {
            high_pass_on: BoolParam::new(format!("{name} high-pass"), false),
            high_pass_hz: frequency(
                &format!("{name} high-pass frequency"),
                filters::DEFAULT_HIGH_PASS_HZ,
                filters::HIGH_PASS_HZ_RANGE,
            ),
            low_pass_on: BoolParam::new(format!("{name} low-pass"), false),
            low_pass_hz: frequency(
                &format!("{name} low-pass frequency"),
                filters::DEFAULT_LOW_PASS_HZ,
                filters::LOW_PASS_HZ_RANGE,
            ),
        }
    }
}

/// A NAM block's switch and gains; its file is saved apart. On by default: without a file it
/// passes the sound on.
#[derive(Params)]
struct NamParams {
    #[id = "nam_on"]
    on: BoolParam,
    #[id = "nam_in"]
    input_db: FloatParam,
    #[id = "nam_out"]
    output_db: FloatParam,
}

impl NamParams {
    /// `name` is the copy's: "NAM", "NAM 2".
    fn new(name: &str) -> Self {
        let gain = |what: &str| {
            FloatParam::new(
                format!("{name} {what}"),
                0.0,
                FloatRange::Linear {
                    min: amp_core::nam::GAIN_DB_RANGE.0,
                    max: amp_core::nam::GAIN_DB_RANGE.1,
                },
            )
            .with_step_size(0.1)
            .with_unit(" dB")
            .with_value_to_string(formatters::v2s_f32_rounded(1))
        };
        Self {
            on: BoolParam::new(name, true),
            input_db: gain("input"),
            output_db: gain("output"),
        }
    }
}

/// Places in each of the simulated cabinet's menus as the host sees them, taken or not. Hosts store
/// automation as position / (count - 1), so this must never change once released.
const SIM_MENU_SLOTS: usize = 16;

/// A simulated cabinet (the Cab block) and its own filters.
#[derive(Params)]
struct SimCabParams {
    #[id = "sim_on"]
    on: BoolParam,
    #[id = "sim_box"]
    cab_box: FloatParam,
    #[id = "sim_vol"]
    volume: FloatParam,
    #[id = "sim_back"]
    back: FloatParam,
    #[id = "sim_spk"]
    speaker: FloatParam,
    #[id = "sim_mic"]
    mic: FloatParam,
    #[id = "sim_dist"]
    distance: FloatParam,
    #[id = "sim_pos"]
    position: FloatParam,
    #[id = "sim_ang"]
    angle: FloatParam,
    #[id = "sim_mic2"]
    mic2: FloatParam,
    #[id = "sim_dist2"]
    distance2: FloatParam,
    #[id = "sim_pos2"]
    position2: FloatParam,
    #[id = "sim_ang2"]
    angle2: FloatParam,
    #[id = "sim_blend"]
    blend: FloatParam,
    // A stepped float like the menus: the block's values are one list.
    #[id = "sim_drive_on"]
    drive_on: FloatParam,
    #[id = "sim_drive"]
    drive: FloatParam,
    #[id = "sim_body_on"]
    body_on: FloatParam,
    #[id = "sim_wood"]
    wood: FloatParam,
    #[id = "sim_floor"]
    floor: FloatParam,
    #[id = "sim_pan"]
    pan: FloatParam,
    #[id = "sim_pan2"]
    pan2: FloatParam,
    #[nested(id_prefix = "sim")]
    filters: CabFilterParams,
}

impl SimCabParams {
    /// `name` is the copy's: "Cab", "Cab 2".
    fn new(name: &str) -> Self {
        let param = |label: &str, control: SimControl| {
            let scale = Binding::SimCab(control).scale();
            let (min, max) = match control.names() {
                Some(_) => (0.0, (SIM_MENU_SLOTS - 1) as f32),
                None => control.range(),
            };
            let range = if matches!(control, SimControl::Distance | SimControl::Distance2) {
                FloatRange::Skewed {
                    min,
                    max,
                    factor: FloatRange::skew_factor(-2.0),
                }
            } else {
                FloatRange::Linear { min, max }
            };
            let param = FloatParam::new(format!("{name} {label}"), control.default_value(), range)
                .with_value_to_string(Arc::new(move |v| match control.names() {
                    // A place kept for later plays as the last choice there is.
                    Some(names) if v as usize >= names.len() => {
                        format!("Reserved {}", v as usize + 1)
                    }
                    _ => scale.format(scale.travel(v)),
                }));
            if control.names().is_some()
                || matches!(control, SimControl::DriveOn | SimControl::BodyOn)
            {
                param.with_step_size(1.0)
            } else {
                param
            }
        };
        Self {
            on: BoolParam::new(name, true),
            cab_box: param("box", SimControl::Box),
            volume: param("box volume", SimControl::Volume),
            back: param("back", SimControl::Back),
            speaker: param("speaker", SimControl::Speaker),
            mic: param("microphone", SimControl::Mic),
            distance: param("distance", SimControl::Distance),
            position: param("position", SimControl::Position),
            angle: param("angle", SimControl::Angle),
            mic2: param("microphone 2", SimControl::Mic2),
            distance2: param("distance 2", SimControl::Distance2),
            position2: param("position 2", SimControl::Position2),
            angle2: param("angle 2", SimControl::Angle2),
            blend: param("microphone blend", SimControl::Blend),
            drive_on: param("speaker drive on", SimControl::DriveOn),
            drive: param("speaker drive", SimControl::Drive),
            body_on: param("wood and floor on", SimControl::BodyOn),
            wood: param("wood", SimControl::Wood),
            floor: param("floor", SimControl::Floor),
            pan: param("pan", SimControl::Pan),
            pan2: param("pan 2", SimControl::Pan2),
            filters: CabFilterParams::new(name),
        }
    }

    fn param(&self, control: SimControl) -> &FloatParam {
        match control {
            SimControl::Box => &self.cab_box,
            SimControl::Volume => &self.volume,
            SimControl::Back => &self.back,
            SimControl::Speaker => &self.speaker,
            SimControl::Mic => &self.mic,
            SimControl::Distance => &self.distance,
            SimControl::Position => &self.position,
            SimControl::Angle => &self.angle,
            SimControl::Mic2 => &self.mic2,
            SimControl::Distance2 => &self.distance2,
            SimControl::Position2 => &self.position2,
            SimControl::Angle2 => &self.angle2,
            SimControl::Blend => &self.blend,
            SimControl::DriveOn => &self.drive_on,
            SimControl::Drive => &self.drive,
            SimControl::BodyOn => &self.body_on,
            SimControl::Wood => &self.wood,
            SimControl::Floor => &self.floor,
            SimControl::Pan => &self.pan,
            SimControl::Pan2 => &self.pan2,
        }
    }

    /// Real-time safe.
    fn cab(&self) -> SimCab {
        SimCab {
            values: SimControl::ALL.map(|c| self.param(c).value()),
        }
    }
}

/// The Out block's equalizer: seven bands and a level, flat and off by default.
#[derive(Params)]
struct OutEqParams {
    #[id = "out_eq_on"]
    on: BoolParam,
    #[id = "out_eq_b0"]
    b0: FloatParam,
    #[id = "out_eq_b1"]
    b1: FloatParam,
    #[id = "out_eq_b2"]
    b2: FloatParam,
    #[id = "out_eq_b3"]
    b3: FloatParam,
    #[id = "out_eq_b4"]
    b4: FloatParam,
    #[id = "out_eq_b5"]
    b5: FloatParam,
    #[id = "out_eq_b6"]
    b6: FloatParam,
    #[id = "out_eq_level"]
    level: FloatParam,
}

/// A band or level slider, in dB.
fn eq_gain(name: String) -> FloatParam {
    FloatParam::new(
        name,
        0.0,
        FloatRange::Linear {
            min: eq::GAIN_DB_RANGE.0,
            max: eq::GAIN_DB_RANGE.1,
        },
    )
    .with_unit(" dB")
    .with_step_size(0.1)
    .with_value_to_string(formatters::v2s_f32_rounded(1))
}

/// The same for the amp's own equalizer and the five-band pedal.
fn amp_eq_gain(name: String) -> FloatParam {
    let range = FloatRange::Linear {
        min: -AMP_EQ_RANGE_DB,
        max: AMP_EQ_RANGE_DB,
    };
    FloatParam::new(name, 0.0, range)
        .with_unit(" dB")
        .with_step_size(0.1)
        .with_value_to_string(formatters::v2s_f32_rounded(1))
}

impl OutEqParams {
    fn new() -> Self {
        let band = |hz: f32| eq_gain(format!("EQ {hz} Hz"));
        let [h0, h1, h2, h3, h4, h5, h6] = eq::BAND_HZ;
        Self {
            on: BoolParam::new("EQ", false),
            b0: band(h0),
            b1: band(h1),
            b2: band(h2),
            b3: band(h3),
            b4: band(h4),
            b5: band(h5),
            b6: band(h6),
            level: eq_gain("EQ level".into()),
        }
    }

    fn band(&self, i: u8) -> &FloatParam {
        [
            &self.b0, &self.b1, &self.b2, &self.b3, &self.b4, &self.b5, &self.b6,
        ][usize::from(i).min(eq::BANDS - 1)]
    }
}

/// One three-band tone EQ pedal: Bass, Mid, Treble and Level, 5 flat. Off by default.
#[derive(Params)]
struct ToneParams {
    #[id = "tone_on"]
    on: BoolParam,
    #[id = "tone_bass"]
    bass: FloatParam,
    #[id = "tone_mid"]
    mid: FloatParam,
    #[id = "tone_treble"]
    treble: FloatParam,
    #[id = "tone_level"]
    level: FloatParam,
}

impl ToneParams {
    /// `name` is the copy's: "3-Band EQ", "3-Band EQ 2".
    fn new(name: &str) -> Self {
        Self {
            on: BoolParam::new(name, false),
            bass: knob(&format!("{name} bass")),
            mid: knob(&format!("{name} mid")),
            treble: knob(&format!("{name} treble")),
            level: knob(&format!("{name} level")),
        }
    }
}

/// One EQ block: seven bands and a level, flat and off by default.
#[derive(Params)]
struct EqParams {
    #[id = "eq_on"]
    on: BoolParam,
    #[id = "eq_b0"]
    b0: FloatParam,
    #[id = "eq_b1"]
    b1: FloatParam,
    #[id = "eq_b2"]
    b2: FloatParam,
    #[id = "eq_b3"]
    b3: FloatParam,
    #[id = "eq_b4"]
    b4: FloatParam,
    #[id = "eq_b5"]
    b5: FloatParam,
    #[id = "eq_b6"]
    b6: FloatParam,
    #[id = "eq_level"]
    level: FloatParam,
}

impl EqParams {
    /// `name` is the copy's: "EQ", "EQ 2".
    fn new(name: &str) -> Self {
        let band = |hz: f32| eq_gain(format!("{name} {hz} Hz"));
        let [h0, h1, h2, h3, h4, h5, h6] = eq::BAND_HZ;
        Self {
            on: BoolParam::new(name, false),
            b0: band(h0),
            b1: band(h1),
            b2: band(h2),
            b3: band(h3),
            b4: band(h4),
            b5: band(h5),
            b6: band(h6),
            level: eq_gain(format!("{name} level")),
        }
    }

    fn band(&self, i: u8) -> &FloatParam {
        [
            &self.b0, &self.b1, &self.b2, &self.b3, &self.b4, &self.b5, &self.b6,
        ][usize::from(i).min(eq::BANDS - 1)]
    }
}

/// One five-band EQ pedal: five bands and a level, flat and off by default.
#[derive(Params)]
struct FiveBandParams {
    #[id = "five_on"]
    on: BoolParam,
    #[id = "five_b0"]
    b0: FloatParam,
    #[id = "five_b1"]
    b1: FloatParam,
    #[id = "five_b2"]
    b2: FloatParam,
    #[id = "five_b3"]
    b3: FloatParam,
    #[id = "five_b4"]
    b4: FloatParam,
    #[id = "five_level"]
    level: FloatParam,
}

impl FiveBandParams {
    /// `name` is the copy's: "5-Band EQ", "5-Band EQ 2".
    fn new(name: &str) -> Self {
        let [b0, b1, b2, b3, b4] = AMP_EQ_HZ.map(|hz| amp_eq_gain(format!("{name} {hz} Hz")));
        Self {
            on: BoolParam::new(name, false),
            b0,
            b1,
            b2,
            b3,
            b4,
            level: amp_eq_gain(format!("{name} level")),
        }
    }

    fn band(&self, i: u8) -> &FloatParam {
        [&self.b0, &self.b1, &self.b2, &self.b3, &self.b4][usize::from(i).min(AMP_EQ_BANDS - 1)]
    }
}

/// One modulation pedal. Off by default.
#[derive(Params)]
struct ModParams {
    #[id = "mod_on"]
    on: BoolParam,
    #[id = "mod_type"]
    kind: EnumParam<ModType>,
    #[id = "mod_rate"]
    rate: FloatParam,
    #[id = "mod_depth"]
    depth: FloatParam,
    #[id = "mod_tone"]
    tone: FloatParam,
    #[id = "mod_mix"]
    mix: FloatParam,
    /// Filter Matrix, Script, Vibrato or Fast, by type.
    #[id = "mod_switch"]
    switch: BoolParam,
    /// The flanger's.
    #[id = "mod_invert"]
    invert: BoolParam,
    #[id = "mod_volume"]
    volume: FloatParam,
}

impl ModParams {
    /// `name` is the copy's: "Modulation", "Modulation 2"…
    fn new(name: &str) -> Self {
        let d = ModulationControls::default();
        Self {
            on: BoolParam::new(name, false),
            kind: EnumParam::new(format!("{name} type"), ModulationKind::default().into()),
            rate: FloatParam::new(
                format!("{name} rate"),
                modulation::DEFAULT_RATE_HZ,
                FloatRange::Skewed {
                    min: modulation::RATE_HZ.0,
                    max: modulation::RATE_HZ.1,
                    factor: FloatRange::skew_factor(-1.0),
                },
            )
            .with_unit(" Hz")
            .with_value_to_string(formatters::v2s_f32_rounded(2)),
            depth: knob_at(&format!("{name} depth"), d.depth),
            tone: knob_at(&format!("{name} color"), d.tone),
            mix: mix_at(&format!("{name} mix"), d.mix),
            switch: BoolParam::new(format!("{name} switch"), d.switch),
            invert: BoolParam::new(format!("{name} inverted"), d.invert),
            volume: knob_at(&format!("{name} volume"), d.volume),
        }
    }
}

/// One reverb. The first copy keeps the ids from before there were copies. Off by default.
#[derive(Params)]
struct ReverbParams {
    #[id = "rev_on"]
    on: BoolParam,
    #[id = "rev_type"]
    kind: EnumParam<ReverbType>,
    #[id = "rev_decay"]
    decay: FloatParam,
    #[id = "rev_tone"]
    tone: FloatParam,
    #[id = "rev_mix"]
    mix: FloatParam,
}

impl ReverbParams {
    /// `name` is the copy's: "Reverb", "Reverb 2"…
    fn new(name: &str) -> Self {
        Self {
            on: BoolParam::new(name, false),
            kind: EnumParam::new(format!("{name} type"), ReverbType::Spring),
            decay: knob(&format!("{name} decay")),
            tone: knob(&format!("{name} tone")),
            mix: mix_at(&format!("{name} mix"), ReverbControls::default().mix),
        }
    }
}

/// One Split.
#[derive(Params)]
struct SplitParams {
    #[id = "split_mode"]
    mode: EnumParam<SplitType>,
    #[id = "split_hz"]
    crossover: FloatParam,
    #[id = "split_l"]
    left: FloatParam,
    #[id = "split_r"]
    right: FloatParam,
    /// The left path's where it meets the right one again.
    #[id = "split_l_path_lvl"]
    left_path_level: FloatParam,
    #[id = "split_l_path_pan"]
    left_path_pan: FloatParam,
}

impl SplitParams {
    /// `name` is the copy's: "Split", "Split 2".
    fn new(name: &str) -> Self {
        Self {
            mode: EnumParam::new(format!("{name} mode"), SplitType::Sides),
            crossover: frequency(
                &format!("{name} crossover"),
                split::DEFAULT_CROSSOVER_HZ,
                split::CROSSOVER_HZ_RANGE,
            ),
            left: path_level(&format!("{name} level L")),
            right: path_level(&format!("{name} level R")),
            left_path_level: path_level(&format!("{name} L path level")),
            left_path_pan: path_pan(&format!("{name} L path pan")),
        }
    }
}

/// Parameter ids are stored in hosts' projects: never rename them. The first copy of each
/// block keeps its ids from before there were copies; later copies are prefixed.
#[derive(Params)]
struct AmpParams {
    #[nested]
    amp: AmpBlock,
    #[nested(id_prefix = "amp2", group = "Amp 2")]
    amp2: AmpBlock,
    #[id = "inch"]
    input_channel: EnumParam<InputChannel>,
    #[id = "input"]
    input_db: FloatParam,
    #[id = "spkload"]
    speaker_load: BoolParam,
    /// Holds the output under full scale and tames sudden jumps ([`amp_core::OutputGuard`]).
    #[id = "protect"]
    protect: BoolParam,
    #[id = "oversampling"]
    oversampling: EnumParam<InternalRate>,
    #[nested]
    pedal: PedalParams,
    #[nested(id_prefix = "od2", group = "Overdrive 2")]
    pedal2: PedalParams,
    #[nested(id_prefix = "od3", group = "Overdrive 3")]
    pedal3: PedalParams,
    #[nested(id_prefix = "od4", group = "Overdrive 4")]
    pedal4: PedalParams,
    #[id = "cab"]
    cab: BoolParam,
    #[id = "cab2"]
    cab2: BoolParam,
    #[nested(group = "IR filters")]
    cab_filters: CabFilterParams,
    #[nested(id_prefix = "cab2", group = "IR 2 filters")]
    cab2_filters: CabFilterParams,
    #[nested(group = "Cab")]
    sim_cab: SimCabParams,
    #[nested(id_prefix = "sim2", group = "Cab 2")]
    sim_cab2: SimCabParams,
    #[nested(group = "NAM")]
    nam: NamParams,
    #[nested(id_prefix = "nam2", group = "NAM 2")]
    nam2: NamParams,
    /// The In block's noise gate.
    #[id = "gate_on"]
    gate_on: BoolParam,
    #[id = "gate_thr"]
    gate_threshold: FloatParam,
    #[id = "gate_rel"]
    gate_release: FloatParam,
    /// The Out block's filters.
    #[id = "hpf_on"]
    high_pass_on: BoolParam,
    #[id = "hpf_hz"]
    high_pass_hz: FloatParam,
    #[id = "lpf_on"]
    low_pass_on: BoolParam,
    #[id = "lpf_hz"]
    low_pass_hz: FloatParam,
    /// The Out block's equalizer, before the filters.
    #[nested(group = "Out EQ")]
    out_eq: OutEqParams,
    #[nested]
    delay: DelayParams,
    #[nested(id_prefix = "dly2", group = "Delay 2")]
    delay2: DelayParams,
    #[nested(id_prefix = "dly3", group = "Delay 3")]
    delay3: DelayParams,
    #[nested(id_prefix = "dly4", group = "Delay 4")]
    delay4: DelayParams,
    #[nested(group = "3-Band EQ")]
    tone: ToneParams,
    #[nested(id_prefix = "tone2", group = "3-Band EQ 2")]
    tone2: ToneParams,
    #[nested(group = "EQ")]
    eq: EqParams,
    #[nested(id_prefix = "eq2", group = "EQ 2")]
    eq2: EqParams,
    #[nested(group = "5-Band EQ")]
    five_band: FiveBandParams,
    #[nested(id_prefix = "five2", group = "5-Band EQ 2")]
    five_band2: FiveBandParams,
    #[nested(group = "Split")]
    split: SplitParams,
    #[nested(id_prefix = "split2", group = "Split 2")]
    split2: SplitParams,
    #[nested]
    modulation: ModParams,
    #[nested(id_prefix = "mod2", group = "Modulation 2")]
    modulation2: ModParams,
    #[nested(id_prefix = "mod3", group = "Modulation 3")]
    modulation3: ModParams,
    #[nested(id_prefix = "mod4", group = "Modulation 4")]
    modulation4: ModParams,
    #[nested]
    reverb: ReverbParams,
    #[nested(id_prefix = "rev2", group = "Reverb 2")]
    reverb2: ReverbParams,
    #[nested(id_prefix = "rev3", group = "Reverb 3")]
    reverb3: ReverbParams,
    #[nested(id_prefix = "rev4", group = "Reverb 4")]
    reverb4: ReverbParams,
    /// Each path's level and pan where it merges: the main row's at Out, a branch's where it
    /// rejoins (its pan counts only when it runs on to Out).
    #[id = "row0_lvl"]
    row0_level: FloatParam,
    #[id = "row0_pan"]
    row0_pan: FloatParam,
    #[id = "row1_lvl"]
    row1_level: FloatParam,
    #[id = "row1_pan"]
    row1_pan: FloatParam,
    #[id = "row2_lvl"]
    row2_level: FloatParam,
    #[id = "row2_pan"]
    row2_pan: FloatParam,
    #[id = "row3_lvl"]
    row3_level: FloatParam,
    #[id = "row3_pan"]
    row3_pan: FloatParam,
    /// The cabinet IR's file name in [`cab::ir_dir`], saved with the project.
    #[persist = "cab-ir"]
    cab_ir: Arc<RwLock<String>>,
    /// The second cabinet's.
    #[persist = "cab2-ir"]
    cab2_ir: Arc<RwLock<String>>,
    /// The NAM blocks' files in [`cab::nam_dir`].
    #[persist = "nam-file"]
    nam_file: Arc<RwLock<String>>,
    #[persist = "nam2-file"]
    nam2_file: Arc<RwLock<String>>,
    /// The five-slot rack of projects saved before the grid: read only to open them.
    #[persist = "rack"]
    rack: Arc<AtomicU64>,
    /// 1 where Mix is the effect's share ([`upgrade_mix`]); missing in older projects.
    #[persist = "mix-law"]
    mix_law: Arc<AtomicU64>,
    /// The block grid ([`Grid::encode`]), saved with the project; empty in projects saved with
    /// the rack.
    #[persist = "grid"]
    grid: Arc<RwLock<String>>,
    /// Which of the grid's blocks are stereo: the grid, `|` and [`Grid::encode_wiring`]. A
    /// project from before leaves it as it was, about another grid: then it does not count.
    #[persist = "wiring"]
    wiring: Arc<RwLock<String>>,
    /// Which blocks are in the grid ([`Blocks`]), for the audio thread: set with the grid and
    /// in `activate`, after a project loads.
    blocks: Arc<AtomicU64>,
    /// The grid itself for the audio thread, which takes it with `try_lock`.
    route: Arc<Mutex<Grid>>,
}

/// Bits of [`AmpParams::blocks`]: a block out of the grid is off. Not saved, so free to
/// change.
struct Blocks;

impl Blocks {
    const INPUT: u64 = 1;
    const OUTPUT: u64 = 1 << 1;

    /// The bit of one copy of a block: four per kind, after In and Out.
    fn bit(id: BlockId) -> u64 {
        let kind = BlockKind::ALL
            .iter()
            .position(|&k| k == id.kind)
            .unwrap_or(0);
        1 << (2 + 4 * kind + usize::from(id.copy))
    }

    fn of(grid: &Grid) -> u64 {
        let mut bits = (u64::from(grid.has_input()) * Self::INPUT)
            | (u64::from(grid.has_output()) * Self::OUTPUT);
        for kind in BlockKind::ALL {
            for copy in 0..kind.copies() {
                let id = BlockId::new(kind, copy);
                if grid.contains(id) {
                    bits |= Self::bit(id);
                }
            }
        }
        bits
    }
}

/// A path's level where it merges, in dB.
fn path(level: &FloatParam, pan: &FloatParam) -> PathControls {
    PathControls {
        level_db: level.value(),
        pan: pan.value(),
    }
}

fn path_level(name: &str) -> FloatParam {
    FloatParam::new(
        name,
        0.0,
        FloatRange::Linear {
            min: mix::LEVEL_DB_RANGE.0,
            max: mix::LEVEL_DB_RANGE.1,
        },
    )
    .with_step_size(0.1)
    .with_unit(" dB")
    .with_smoother(SmoothingStyle::None)
}

/// A path's pan, -1 left to 1 right.
fn path_pan(name: &str) -> FloatParam {
    FloatParam::new(
        name,
        0.0,
        FloatRange::Linear {
            min: -1.0,
            max: 1.0,
        },
    )
    .with_step_size(0.01)
    .with_smoother(SmoothingStyle::None)
}

/// A 0–10 knob starting at `default` (`0.0..=1.0`, as in `amp-core`).
fn knob_at(name: &str, default: f32) -> FloatParam {
    FloatParam::new(
        name,
        default * 10.0,
        FloatRange::Linear {
            min: 0.0,
            max: 10.0,
        },
    )
    .with_step_size(0.1)
    .with_value_to_string(formatters::v2s_f32_rounded(1))
}

/// The effect's share, read in percent. Stored 0–10, as when it was a knob like the others.
fn mix_at(name: &str, default: f32) -> FloatParam {
    knob_at(name, default)
        .with_step_size(0.01)
        .with_value_to_string(Arc::new(|v| format!("{:.0} %", v * 10.0)))
        .with_string_to_value(Arc::new(|s| {
            let percent: f32 = s.trim().trim_end_matches('%').trim().parse().ok()?;
            Some(percent / 10.0)
        }))
}

/// A project from before 0.5.0, when Input started at +12 dB and, like Output, did nothing in a
/// chain with no amp: there Output now makes up for Input, so that the project plays as it did.
fn upgrade_levels(state: &mut PluginState) {
    let input = state.params.entry("input".into());
    let ParamValue::F32(input_db) = *input.or_insert(ParamValue::F32(12.0)) else {
        return;
    };
    // Saved as a JSON string, with nothing in it to escape.
    let grid = state.fields.get("grid");
    let Some(grid) = grid.and_then(|json| Grid::decode(json.trim_matches('"'))) else {
        return;
    };
    // A capture of an amp already followed both.
    if grid.has(BlockKind::Amp) || grid.has(BlockKind::Nam) {
        return;
    }
    let (lo, hi) = amp_core::OUTPUT_DB_RANGE;
    for (id, value) in &mut state.params {
        if id == "output" || id.ends_with("_output") {
            *value = ParamValue::F32((-input_db).clamp(lo, hi));
        }
    }
}

/// A project from when Mix was the gain of the effect over a whole dry signal (squared on the
/// reverb) and only the detune read a modulation's: the same sound with Mix as a share. The host's
/// automation of Mix is out of reach.
fn upgrade_mix(state: &mut PluginState) {
    if state.fields.contains_key("mix-law") {
        return;
    }
    state.fields.insert("mix-law".into(), "1".into());
    let detune = |id: &str| {
        let kind = state.params.get(&id.replace("mod_mix", "mod_type"));
        matches!(kind, Some(ParamValue::String(k)) if k == "detune")
    };
    let read: Vec<String> = state
        .params
        .keys()
        .filter(|id| detune(id))
        .cloned()
        .collect();
    for (id, value) in &mut state.params {
        let ParamValue::F32(v) = value else {
            continue;
        };
        if id.ends_with("dly_mix") {
            *v = 10.0 * mix::mix_for_gain(*v / 10.0);
        } else if id.ends_with("rev_mix") {
            *v = 10.0 * mix::mix_for_gain((*v / 10.0).powi(2));
        } else if id.ends_with("mod_mix") && !read.contains(id) {
            *v = 5.0;
        }
    }
}

/// A 0–10 knob, as on the amp. `amp-core` smooths the changes, so no host smoother here.
fn knob(name: &str) -> FloatParam {
    FloatParam::new(
        name,
        5.0,
        FloatRange::Linear {
            min: 0.0,
            max: 10.0,
        },
    )
    .with_step_size(0.1)
    .with_value_to_string(formatters::v2s_f32_rounded(1))
}

/// A filter's corner frequency, on a logarithmic scale.
fn frequency(name: &str, default: f32, range: (f32, f32)) -> FloatParam {
    FloatParam::new(
        name,
        default,
        FloatRange::Skewed {
            min: range.0,
            max: range.1,
            factor: FloatRange::skew_factor(-2.0),
        },
    )
    .with_unit(" Hz")
    .with_value_to_string(formatters::v2s_f32_rounded(0))
}

impl Default for AmpParams {
    fn default() -> Self {
        Self {
            amp: AmpBlock::new(""),
            amp2: AmpBlock::new("Amp 2 "),
            input_channel: EnumParam::new("Input channel", InputChannel::One),
            input_db: FloatParam::new(
                "Input",
                DEFAULT_INPUT_DB,
                FloatRange::Linear {
                    min: INPUT_DB_RANGE.0,
                    max: INPUT_DB_RANGE.1,
                },
            )
            .with_step_size(0.1)
            .with_unit(" dB")
            .with_value_to_string(formatters::v2s_f32_rounded(1)),
            speaker_load: BoolParam::new("Speaker load", true),
            protect: BoolParam::new("Output protection", true),
            // Each change fades the output out and in: not something to automate.
            oversampling: EnumParam::new("Oversampling", InternalRate::Standard).non_automatable(),
            pedal: PedalParams::new("Overdrive"),
            pedal2: PedalParams::new("Overdrive 2"),
            pedal3: PedalParams::new("Overdrive 3"),
            pedal4: PedalParams::new("Overdrive 4"),
            cab: BoolParam::new("IR", true),
            cab2: BoolParam::new("IR 2", true),
            cab_filters: CabFilterParams::new("IR"),
            cab2_filters: CabFilterParams::new("IR 2"),
            sim_cab: SimCabParams::new("Cab"),
            sim_cab2: SimCabParams::new("Cab 2"),
            nam: NamParams::new("NAM"),
            nam2: NamParams::new("NAM 2"),
            gate_on: BoolParam::new("Gate", false),
            gate_threshold: FloatParam::new(
                "Gate threshold",
                gate::DEFAULT_THRESHOLD_DB,
                FloatRange::Linear {
                    min: gate::THRESHOLD_DB_RANGE.0,
                    max: gate::THRESHOLD_DB_RANGE.1,
                },
            )
            .with_step_size(0.5)
            .with_unit(" dB")
            .with_value_to_string(formatters::v2s_f32_rounded(1)),
            gate_release: FloatParam::new(
                "Gate release",
                gate::DEFAULT_RELEASE_MS,
                FloatRange::Skewed {
                    min: gate::RELEASE_MS_RANGE.0,
                    max: gate::RELEASE_MS_RANGE.1,
                    factor: FloatRange::skew_factor(-1.0),
                },
            )
            .with_unit(" ms")
            .with_value_to_string(formatters::v2s_f32_rounded(0)),
            high_pass_on: BoolParam::new("High-pass", false),
            high_pass_hz: frequency(
                "High-pass frequency",
                filters::DEFAULT_HIGH_PASS_HZ,
                filters::HIGH_PASS_HZ_RANGE,
            ),
            low_pass_on: BoolParam::new("Low-pass", false),
            low_pass_hz: frequency(
                "Low-pass frequency",
                filters::DEFAULT_LOW_PASS_HZ,
                filters::LOW_PASS_HZ_RANGE,
            ),
            out_eq: OutEqParams::new(),
            delay: DelayParams::new("Delay"),
            delay2: DelayParams::new("Delay 2"),
            delay3: DelayParams::new("Delay 3"),
            delay4: DelayParams::new("Delay 4"),
            tone: ToneParams::new("3-Band EQ"),
            tone2: ToneParams::new("3-Band EQ 2"),
            eq: EqParams::new("EQ"),
            eq2: EqParams::new("EQ 2"),
            five_band: FiveBandParams::new("5-Band EQ"),
            five_band2: FiveBandParams::new("5-Band EQ 2"),
            split: SplitParams::new("Split"),
            split2: SplitParams::new("Split 2"),
            modulation: ModParams::new("Modulation"),
            modulation2: ModParams::new("Modulation 2"),
            modulation3: ModParams::new("Modulation 3"),
            modulation4: ModParams::new("Modulation 4"),
            reverb: ReverbParams::new("Reverb"),
            reverb2: ReverbParams::new("Reverb 2"),
            reverb3: ReverbParams::new("Reverb 3"),
            reverb4: ReverbParams::new("Reverb 4"),
            cab_ir: Arc::new(RwLock::new(String::new())),
            cab2_ir: Arc::new(RwLock::new(String::new())),
            nam_file: Arc::new(RwLock::new(String::new())),
            nam2_file: Arc::new(RwLock::new(String::new())),
            rack: Arc::new(AtomicU64::new(amp_ui::grid::DEFAULT_RACK_BITS)),
            mix_law: Arc::new(AtomicU64::new(1)),
            grid: Arc::new(RwLock::new(String::new())),
            wiring: Arc::new(RwLock::new(String::new())),
            blocks: Arc::new(AtomicU64::new(Blocks::of(&Grid::default()))),
            route: Arc::new(Mutex::new(Grid::default())),
            row0_level: path_level("Main level"),
            row0_pan: path_pan("Main pan"),
            row1_level: path_level("Branch 1 level"),
            row1_pan: path_pan("Branch 1 pan"),
            row2_level: path_level("Branch 2 level"),
            row2_pan: path_pan("Branch 2 pan"),
            row3_level: path_level("Branch 3 level"),
            row3_pan: path_pan("Branch 3 pan"),
        }
    }
}

impl AmpParams {
    /// Copy `copy` of the amp.
    fn amp(&self, copy: usize) -> &AmpBlock {
        match copy {
            0 => &self.amp,
            _ => &self.amp2,
        }
    }

    fn pedal(&self, copy: usize) -> &PedalParams {
        match copy {
            0 => &self.pedal,
            1 => &self.pedal2,
            2 => &self.pedal3,
            _ => &self.pedal4,
        }
    }

    fn sim_cab(&self, copy: usize) -> &SimCabParams {
        match copy {
            0 => &self.sim_cab,
            _ => &self.sim_cab2,
        }
    }

    fn cab_filters(&self, copy: usize) -> &CabFilterParams {
        match copy {
            0 => &self.cab_filters,
            _ => &self.cab2_filters,
        }
    }

    fn cab_on(&self, copy: usize) -> &BoolParam {
        match copy {
            0 => &self.cab,
            _ => &self.cab2,
        }
    }

    fn cab_ir_slot(&self, copy: usize) -> &RwLock<String> {
        match copy {
            0 => &self.cab_ir,
            _ => &self.cab2_ir,
        }
    }

    /// Cabinet `copy`'s IR file name.
    fn cab_ir(&self, copy: usize) -> String {
        self.cab_ir_slot(copy)
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    fn set_cab_ir(&self, copy: usize, name: &str) {
        *self
            .cab_ir_slot(copy)
            .write()
            .unwrap_or_else(|e| e.into_inner()) = name.to_owned();
    }

    fn nam(&self, copy: usize) -> &NamParams {
        match copy {
            0 => &self.nam,
            _ => &self.nam2,
        }
    }

    fn nam_file_slot(&self, copy: usize) -> &RwLock<String> {
        match copy {
            0 => &self.nam_file,
            _ => &self.nam2_file,
        }
    }

    /// NAM block `copy`'s file.
    fn nam_file(&self, copy: usize) -> String {
        self.nam_file_slot(copy)
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    fn set_nam_file(&self, copy: usize, name: &str) {
        *self
            .nam_file_slot(copy)
            .write()
            .unwrap_or_else(|e| e.into_inner()) = name.to_owned();
    }

    /// The grid, or for a project saved with the rack, the rack as a grid. Not for the audio
    /// thread: it reads [`AmpParams::blocks`].
    fn grid(&self) -> Grid {
        let text = self.grid.read().unwrap_or_else(|e| e.into_inner());
        let wiring = self.wiring.read().unwrap_or_else(|e| e.into_inner());
        let wiring = wiring.split_once('|').filter(|(grid, _)| *grid == *text);
        Grid::decode_wired(&text, wiring.map_or("", |(_, wiring)| wiring))
            .unwrap_or_else(|| Grid::from_rack_bits(self.rack.load(Ordering::Relaxed)))
    }

    fn set_grid(&self, grid: Grid) {
        let text = grid.encode();
        let wiring = format!("{text}|{}", grid.encode_wiring());
        *self.grid.write().unwrap_or_else(|e| e.into_inner()) = text;
        *self.wiring.write().unwrap_or_else(|e| e.into_inner()) = wiring;
        self.blocks.store(Blocks::of(&grid), Ordering::Relaxed);
        *self.route.lock().unwrap_or_else(|e| e.into_inner()) = grid;
    }

    fn has(&self, bit: u64) -> bool {
        self.blocks.load(Ordering::Relaxed) & bit != 0
    }

    fn has_block(&self, kind: BlockKind, copy: usize) -> bool {
        self.has(Blocks::bit(BlockId::new(kind, copy as u8)))
    }

    /// Amp `copy`'s controls. A block out of the grid is off.
    fn amp_controls(&self, copy: usize) -> Controls {
        let amp = self.amp(copy);
        let style = amp.style.value();
        let k = amp.knobs(style);
        let knob = |param: &FloatParam| param.value() / 10.0;
        let controls = Controls {
            archetype: style.into(),
            gain: knob(&k.gain),
            bass: knob(&k.bass),
            mid: knob(&k.mid),
            treble: knob(&k.treble),
            presence: knob(&k.presence),
            master: knob(&k.master),
            input_db: self.input_db.value(),
            output_db: k.output_db.value(),
            speaker_load: self.speaker_load.value(),
            jumped: amp.jumped.value(),
            vintage: amp.vintage.value(),
            tube_rectifier: amp.tube_rectifier.value(),
            structure: amp.structure.value(),
            boost: amp.boost.value(),
            resonance: knob(&k.resonance),
            lead_drive: knob(&amp.lead_drive),
            lead_master: knob(&amp.lead_master),
            eq_db: amp.eq_bands().map(|p| p.value()),
            bright: k.bright.value().into(),
            low_input: k.low_input.value(),
            overdrive: OverdriveControls::default(),
            amp_on: amp.amp_on.value() && self.has_block(BlockKind::Amp, copy),
            gate: self.gate(),
            channel: Channel::Main,
        }
        .without_absent_knobs();
        let [second, clean] = amp.channel(style).map(BoolParam::value);
        let channel = controls
            .archetype
            .channel(second, clean, amp.bavarian_red.value());
        if channel == Channel::Main {
            return controls;
        }
        if channel == Channel::Third {
            return Controls {
                channel,
                gain: knob(&amp.bavarian_ch3.gain),
                master: knob(&amp.bavarian_ch3.master),
                ..controls
            };
        }
        let own = |control, shared| amp.second(style, control).map_or(shared, knob);
        Controls {
            channel,
            gain: own(AmpControl::Gain, controls.gain),
            bass: own(AmpControl::Bass, controls.bass),
            mid: own(AmpControl::Mid, controls.mid),
            treble: own(AmpControl::Treble, controls.treble),
            presence: own(AmpControl::Presence, controls.presence),
            master: own(AmpControl::Master, controls.master),
            ..controls
        }
    }

    fn pedal_controls(&self, copy: usize) -> OverdriveControls {
        let p = self.pedal(copy);
        OverdriveControls {
            on: p.on.value() && self.has_block(BlockKind::Overdrive, copy),
            kind: p.kind.value().into(),
            drive: p.drive.value() / 10.0,
            tone: p.tone.value() / 10.0,
            bass: p.bass.value() / 10.0,
            level: p.level.value() / 10.0,
        }
    }

    fn gate(&self) -> GateControls {
        GateControls {
            on: self.gate_on.value() && self.has(Blocks::INPUT),
            threshold_db: self.gate_threshold.value(),
            release_ms: self.gate_release.value(),
        }
    }

    fn delay(&self, copy: usize) -> &DelayParams {
        match copy {
            0 => &self.delay,
            1 => &self.delay2,
            2 => &self.delay3,
            _ => &self.delay4,
        }
    }

    fn modulation(&self, copy: usize) -> &ModParams {
        match copy {
            0 => &self.modulation,
            1 => &self.modulation2,
            2 => &self.modulation3,
            _ => &self.modulation4,
        }
    }

    fn modulation_controls(&self, copy: usize) -> ModulationControls {
        let m = self.modulation(copy);
        ModulationControls {
            on: m.on.value() && self.has_block(BlockKind::Modulation, copy),
            kind: m.kind.value().into(),
            rate_hz: m.rate.value(),
            depth: m.depth.value() / 10.0,
            tone: m.tone.value() / 10.0,
            mix: m.mix.value() / 10.0,
            switch: m.switch.value(),
            invert: m.invert.value(),
            volume: m.volume.value() / 10.0,
        }
    }

    fn reverb(&self, copy: usize) -> &ReverbParams {
        match copy {
            0 => &self.reverb,
            1 => &self.reverb2,
            2 => &self.reverb3,
            _ => &self.reverb4,
        }
    }

    fn reverb_controls(&self, copy: usize) -> ReverbControls {
        let r = self.reverb(copy);
        ReverbControls {
            on: r.on.value() && self.has_block(BlockKind::Reverb, copy),
            kind: r.kind.value().into(),
            decay: r.decay.value() / 10.0,
            tone: r.tone.value() / 10.0,
            mix: r.mix.value() / 10.0,
        }
    }

    /// A delay out of the grid is off; repeats already sounding fade on their own.
    fn delay_controls(&self, copy: usize) -> DelayControls {
        let d = self.delay(copy);
        DelayControls {
            on: d.on.value() && self.has_block(BlockKind::Delay, copy),
            kind: d.kind.value().into(),
            time_ms: d.time.value(),
            feedback: d.feedback.value() / 10.0,
            tone: d.tone.value() / 10.0,
            mix: d.mix.value() / 10.0,
            heads: [d.head_1.value(), d.head_2.value(), d.head_3.value()],
            ping_pong: d.ping_pong.value(),
        }
    }

    fn filters(&self) -> FilterControls {
        let out = self.has(Blocks::OUTPUT);
        FilterControls {
            high_pass: self.high_pass_on.value() && out,
            high_pass_hz: self.high_pass_hz.value(),
            low_pass: self.low_pass_on.value() && out,
            low_pass_hz: self.low_pass_hz.value(),
        }
    }

    fn eq_params(&self, copy: usize) -> &EqParams {
        match copy {
            0 => &self.eq,
            _ => &self.eq2,
        }
    }

    fn tone_params(&self, copy: usize) -> &ToneParams {
        match copy {
            0 => &self.tone,
            _ => &self.tone2,
        }
    }

    /// Knobs at 5 are flat; each turn of the knob is 3 dB, so 0 and 10 are -15 and +15.
    fn tone_controls(&self, copy: usize) -> ToneEqControls {
        let t = self.tone_params(copy);
        let db = |p: &FloatParam| (p.value() - 5.0) * 3.0;
        ToneEqControls {
            on: t.on.value() && self.has_block(BlockKind::Tone, copy),
            gains_db: [db(&t.bass), db(&t.mid), db(&t.treble)],
            level_db: db(&t.level),
        }
    }

    fn eq_block_controls(&self, copy: usize) -> EqControls {
        let e = self.eq_params(copy);
        EqControls {
            on: e.on.value() && self.has_block(BlockKind::Eq, copy),
            gains_db: std::array::from_fn(|i| e.band(i as u8).value()),
            level_db: e.level.value(),
        }
    }

    fn five_band_params(&self, copy: usize) -> &FiveBandParams {
        match copy {
            0 => &self.five_band,
            _ => &self.five_band2,
        }
    }

    fn five_band_controls(&self, copy: usize) -> EqControls<AMP_EQ_BANDS> {
        let e = self.five_band_params(copy);
        EqControls {
            on: e.on.value() && self.has_block(BlockKind::FiveBand, copy),
            gains_db: std::array::from_fn(|i| e.band(i as u8).value()),
            level_db: e.level.value(),
        }
    }

    fn split_params(&self, copy: usize) -> &SplitParams {
        match copy {
            0 => &self.split,
            _ => &self.split2,
        }
    }

    fn split_controls(&self, copy: usize) -> SplitControls {
        let s = self.split_params(copy);
        SplitControls {
            mode: s.mode.value().into(),
            crossover_hz: s.crossover.value(),
            left_db: s.left.value(),
            right_db: s.right.value(),
            left_path: path(&s.left_path_level, &s.left_path_pan),
        }
    }

    /// For one of the rig's convolvers ([`CAB_STAGES`]).
    fn cab_filter_controls(&self, stage: usize) -> FilterControls {
        let f = match stage.checked_sub(CABS) {
            None => self.cab_filters(stage),
            Some(copy) => &self.sim_cab(copy).filters,
        };
        FilterControls {
            high_pass: f.high_pass_on.value(),
            high_pass_hz: f.high_pass_hz.value(),
            low_pass: f.low_pass_on.value(),
            low_pass_hz: f.low_pass_hz.value(),
        }
    }

    fn eq(&self) -> EqControls {
        let e = &self.out_eq;
        EqControls {
            on: e.on.value() && self.has(Blocks::OUTPUT),
            gains_db: std::array::from_fn(|i| e.band(i as u8).value()),
            level_db: e.level.value(),
        }
    }

    /// Everything the rig needs, read from the parameters. Real-time safe.
    fn rig(&self) -> RigControls {
        RigControls {
            gate: self.gate(),
            input_db: self.input_db.value(),
            oversampling: self.oversampling.value().into(),
            pedals: std::array::from_fn(|i| self.pedal_controls(i)),
            amps: std::array::from_fn(|i| self.amp_controls(i)),
            cabs_on: std::array::from_fn(|i| match i.checked_sub(CABS) {
                None => self.cab_on(i).value() && self.has_block(BlockKind::Cab, i),
                Some(i) => self.sim_cab(i).on.value() && self.has_block(BlockKind::SimCab, i),
            }),
            cab_loads: std::array::from_fn(|i| self.sim_cab(i).cab().load()),
            cab_filters: std::array::from_fn(|i| self.cab_filter_controls(i)),
            nams: std::array::from_fn(|i| {
                let n = self.nam(i);
                NamControls {
                    on: n.on.value() && self.has_block(BlockKind::Nam, i),
                    input_db: n.input_db.value(),
                    output_db: n.output_db.value(),
                }
            }),
            delays: std::array::from_fn(|i| self.delay_controls(i)),
            reverbs: std::array::from_fn(|i| self.reverb_controls(i)),
            modulations: std::array::from_fn(|i| self.modulation_controls(i)),
            eqs: std::array::from_fn(|i| self.eq_block_controls(i)),
            tones: std::array::from_fn(|i| self.tone_controls(i)),
            five_bands: std::array::from_fn(|i| self.five_band_controls(i)),
            splits: std::array::from_fn(|i| self.split_controls(i)),
            eq: self.eq(),
            filters: self.filters(),
            paths: [
                path(&self.row0_level, &self.row0_pan),
                path(&self.row1_level, &self.row1_pan),
                path(&self.row2_level, &self.row2_pan),
                path(&self.row3_level, &self.row3_pan),
            ],
        }
    }
}

impl Default for AmpPlugin {
    fn default() -> Self {
        Self {
            params: Arc::new(AmpParams::default()),
            rig: Rig::new(48_000.0),
            grid: Grid::default(),
            shared: std::array::from_fn(|_| Arc::new(CabShared::default())),
            nams: std::array::from_fn(|_| Arc::new(NamShared::default())),
            sims: [SimCab::default(); SIM_CABS],
            sim_busy: Arc::default(),
            levels: LevelStage::new(48_000.0),
            level_shared: Arc::new(LevelShared::default()),
            stereo_in: false,
        }
    }
}

impl Plugin for AmpPlugin {
    const NAME: &'static str = "Oxidize Amps";
    const VENDOR: &'static str = "Oxidize Amps";
    const URL: &'static str = "";
    const EMAIL: &'static str = "";
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");

    // A guitar is mono. On a stereo track (or the app on a two-input interface) one channel,
    // chosen with Input channel, is processed. The first layout is the default: hosts name the
    // plugin after it (Reaper adds "(mono)"), so it is the stereo one.
    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[
        AudioIOLayout {
            main_input_channels: NonZeroU32::new(2),
            main_output_channels: NonZeroU32::new(2),
            ..AudioIOLayout::const_default()
        },
        // A mono input feeding a stereo bus.
        AudioIOLayout {
            main_input_channels: NonZeroU32::new(1),
            main_output_channels: NonZeroU32::new(2),
            ..AudioIOLayout::const_default()
        },
        AudioIOLayout {
            main_input_channels: NonZeroU32::new(1),
            main_output_channels: NonZeroU32::new(1),
            ..AudioIOLayout::const_default()
        },
    ];

    const SAMPLE_ACCURATE_AUTOMATION: bool = false;

    type Editor = editor::Editor;
    type SysExMessage = ();
    /// Compute this simulated cabinet: its controls have changed.
    type BackgroundTask = usize;

    fn params(&self) -> Arc<dyn Params> {
        self.params.clone()
    }

    fn filter_state(state: &mut PluginState) {
        if !state.fields.contains_key("mix-law") {
            upgrade_levels(state);
        }
        upgrade_mix(state);
    }

    fn task_executor(&mut self) -> TaskExecutor<Self> {
        let (params, shared) = (self.params.clone(), self.shared.clone());
        let busy = self.sim_busy.clone();
        Box::new(move |copy| {
            shared[CABS + copy].select_sim(&params.sim_cab(copy).cab());
            busy[copy].store(false, Ordering::Release);
        })
    }

    fn editor(&mut self, _async_executor: AsyncExecutor<Self>) -> Option<Self::Editor> {
        editor::create(
            self.params.clone(),
            self.shared.clone(),
            self.nams.clone(),
            self.level_shared.clone(),
        )
    }

    fn activate(
        &mut self,
        layout: &AudioIOLayout,
        buffer_config: &BufferConfig,
        _context: &mut impl ActivateContext<Self>,
    ) -> bool {
        self.stereo_in = layout.main_input_channels.map(NonZeroU32::get) == Some(2);
        // After a project loads: which blocks its grid holds.
        self.params
            .blocks
            .store(Blocks::of(&self.params.grid()), Ordering::Relaxed);
        self.grid = self.params.grid();
        *self.params.route.lock().unwrap_or_else(|e| e.into_inner()) = self.grid;
        self.rig.set_sample_rate(buffer_config.sample_rate);
        for stage in 0..CAB_STAGES {
            self.rig.cabs[stage] = CabStage::new(buffer_config.sample_rate, RIG_BLOCK);
            self.load_cab(stage, buffer_config.sample_rate as u32);
        }
        for (copy, shared) in self.nams.iter().enumerate() {
            shared.restart(buffer_config.sample_rate as u32);
            self.rig.nams[copy].set(shared.load(&cab::nam_dir(), &self.params.nam_file(copy)));
        }
        self.rig.set_controls(&self.params.rig());
        self.rig.reset();
        self.levels = LevelStage::new(buffer_config.sample_rate);
        true
    }

    fn reset(&mut self) {
        self.rig.reset();
        self.levels.reset();
    }

    fn process(
        &mut self,
        buffer: &mut Buffer,
        _aux: &mut AuxiliaryBuffers,
        context: &mut impl ProcessContext<Self>,
    ) -> ProcessStatus {
        self.rig.set_controls(&self.params.rig());
        for (cab, shared) in self.rig.cabs.iter_mut().zip(&self.shared) {
            cab.file.take_new(shared);
        }
        for (nam, shared) in self.rig.nams.iter_mut().zip(&self.nams) {
            nam.take_new(shared);
        }
        // A knob, a preset or automation moved the simulation: one computation at a time, and
        // the last value always gets its own.
        for copy in 0..SIM_CABS {
            let sim = self.params.sim_cab(copy).cab();
            if sim != self.sims[copy] && !self.sim_busy[copy].swap(true, Ordering::AcqRel) {
                self.sims[copy] = sim;
                context.execute_background(copy);
            }
        }
        if let Ok(grid) = self.params.route.try_lock() {
            self.grid = *grid;
        }
        let channels = buffer.as_slice();
        if let Some((first, rest)) = channels.split_first_mut() {
            if self.stereo_in
                && self.params.input_channel.value() == InputChannel::Two
                && let Some(second) = rest.first()
            {
                first.copy_from_slice(second);
            }
            self.levels.before(first, &self.level_shared);
            let protect = self.params.protect.value();
            if let Some((second, others)) = rest.split_first_mut() {
                self.rig.process(&self.grid, first, Some(second));
                self.levels.after(first, &self.level_shared);
                self.levels.protect(
                    &self.level_shared,
                    &mut self.rig,
                    protect,
                    first,
                    Some(second),
                );
                self.levels.mute(&self.level_shared, first, Some(second));
                self.levels.click(&self.level_shared, first, Some(second));
                for other in others {
                    other.copy_from_slice(first);
                }
            } else {
                self.rig.process(&self.grid, first, None);
                self.levels.after(first, &self.level_shared);
                self.levels
                    .protect(&self.level_shared, &mut self.rig, protect, first, None);
                self.levels.mute(&self.level_shared, first, None);
                self.levels.click(&self.level_shared, first, None);
            }
        }
        ProcessStatus::Normal
    }
}

impl AmpPlugin {
    /// Load convolver `stage` for `sample_rate`: its simulated cabinet, or its saved IR (the
    /// first time, the first one in the folder). Runs in `activate`, off the audio thread.
    fn load_cab(&mut self, stage: usize, sample_rate: u32) {
        let shared = &self.shared[stage];
        shared.restart(sample_rate);
        let cabinet = &mut self.rig.cabs[stage].file;
        cabinet.set(None);
        if let Some(copy) = stage.checked_sub(CABS) {
            let sim = self.params.sim_cab(copy).cab();
            self.sims[copy] = sim;
            cabinet.set(Some(Box::new(sim.cabinet(sample_rate))));
            return;
        }
        let dir = cab::ir_dir();
        let mut name = self.params.cab_ir(stage);
        if name.is_empty()
            && let Some(first) = cab::list_irs(&dir).into_iter().next()
        {
            name = first;
            self.params.set_cab_ir(stage, &name);
        }
        cabinet.set(shared.load(&dir, &name));
    }
}

impl ClapPlugin for AmpPlugin {
    // Ids keep the project's old name (Amp Sim): hosts find saved projects by them.
    const CLAP_ID: &'static str = "dev.amp-sim.amp";
    const CLAP_DESCRIPTION: Option<&'static str> =
        Some("Circuit-modeled guitar amplifier in three styles");
    const CLAP_MANUAL_URL: Option<&'static str> = None;
    const CLAP_SUPPORT_URL: Option<&'static str> = None;
    const CLAP_FEATURES: &'static [ClapFeature] = &[
        ClapFeature::AudioEffect,
        ClapFeature::Distortion,
        ClapFeature::Mono,
        ClapFeature::Stereo,
    ];
}

nice_export_clap!(AmpPlugin);

#[cfg(feature = "vst3")]
impl Vst3Plugin for AmpPlugin {
    // Keeps the old name (Amp Sim): hosts find saved projects by it.
    const VST3_CLASS_ID: [u8; 16] = *b"AmpSimTriArchtyp";
    const VST3_SUBCATEGORIES: &'static [Vst3SubCategory] =
        &[Vst3SubCategory::Fx, Vst3SubCategory::Distortion];
}

#[cfg(feature = "vst3")]
nice_export_vst3!(AmpPlugin);

#[cfg(test)]
mod tests {
    use super::*;
    use amp_ir::{AMPS, DELAYS, PEDALS, REVERBS};

    #[test]
    fn hosts_see_a_stereo_plugin_that_also_runs_in_mono() {
        let layouts = AmpPlugin::AUDIO_IO_LAYOUTS.iter().map(|l| {
            let count = |n: Option<NonZeroU32>| n.map_or(0, NonZeroU32::get);
            (count(l.main_input_channels), count(l.main_output_channels))
        });
        assert_eq!(layouts.collect::<Vec<_>>(), [(2, 2), (1, 2), (1, 1)]);
    }

    #[test]
    fn an_older_project_with_no_amp_keeps_its_volume() {
        let load = |grid: &str, input: Option<f32>, new: bool| {
            let p = AmpParams::default();
            p.set_grid(Grid::decode(grid).unwrap());
            let mut fields = p.serialize_fields();
            if !new {
                fields.remove("mix-law");
            }
            let params = p.param_map().into_iter().map(|(id, ..)| id);
            let params = params.filter(|id| id.ends_with("output"));
            let mut params: std::collections::BTreeMap<_, _> =
                params.map(|id| (id, ParamValue::F32(3.0))).collect();
            params.extend(input.map(|db| ("input".to_string(), ParamValue::F32(db))));
            let mut state = PluginState {
                version: "0.4.0".into(),
                params,
                fields,
            };
            AmpPlugin::filter_state(&mut state);
            AmpPlugin::filter_state(&mut state);
            ["input", "output", "crunch_output"].map(|id| match state.params.get(id) {
                Some(ParamValue::F32(db)) => *db,
                _ => f32::NAN,
            })
        };
        // Input was at its old default, or where the player had put it.
        assert_eq!(load("g1;1;io;e0", None, false), [12.0, -12.0, -12.0]);
        assert_eq!(load("g1;1;io;o0", Some(3.0), false), [3.0, -3.0, -3.0]);
        // Amps and captures always followed both; what this version saves is not converted.
        assert_eq!(load("g1;1;io;a0", Some(12.0), false), [12.0, 3.0, 3.0]);
        assert_eq!(load("g1;1;io;n0", Some(12.0), false), [12.0, 3.0, 3.0]);
        assert_eq!(load("g1;1;io;e0", Some(12.0), true), [12.0, 3.0, 3.0]);
    }

    #[test]
    fn a_saved_input_above_todays_maximum_still_plays() {
        use nice_plug::params::InternalParamMut;
        let p = AmpParams::default();
        // SAFETY: `p` owns the parameter; this is how a saved state is loaded.
        unsafe { p.input_db._internal_set_plain_value(30.0) };
        assert_eq!(p.rig().input_db, 30.0);
        assert_eq!(p.input_db.unmodulated_plain_value(), 30.0);
    }

    #[test]
    fn an_older_projects_mix_plays_as_it_did() {
        let f = ParamValue::F32;
        let text = |s: &str| ParamValue::String(s.into());
        let mut state = PluginState {
            version: "0.5.0-beta.2".into(),
            params: [
                ("dly_mix", f(10.0)),
                ("dly2_dly_mix", f(2.5)),
                ("rev3_rev_mix", f(5.0)),
                ("mod_type", text("chorus")),
                ("mod_mix", f(9.0)),
                ("mod2_mod_type", text("detune")),
                ("mod2_mod_mix", f(9.0)),
            ]
            .map(|(id, v)| (id.to_string(), v))
            .into(),
            fields: Default::default(),
        };
        // Every id is one the plugin has.
        let ids: Vec<String> = AmpParams::default()
            .param_map()
            .into_iter()
            .map(|(id, ..)| id)
            .collect();
        assert!(state.params.keys().all(|id| ids.contains(id)));
        // Loading it twice converts it once.
        AmpPlugin::filter_state(&mut state);
        AmpPlugin::filter_state(&mut state);
        for (id, want) in [
            ("dly_mix", 5.0),
            ("dly2_dly_mix", 2.0),
            ("rev3_rev_mix", 2.0),
            ("mod_mix", 5.0),
            ("mod2_mod_mix", 9.0),
        ] {
            assert!(
                matches!(state.params[id], ParamValue::F32(v) if (v - want).abs() < 1e-5),
                "{id}"
            );
        }
        // And what this version saves is not converted.
        let saved = AmpParams::default().serialize_fields();
        assert_eq!(saved["mix-law"], "1");
    }

    #[test]
    fn the_wiring_counts_only_for_the_grid_it_was_saved_with() {
        let p = AmpParams::default();
        let grid = Grid::decode_wired("g1;3;io;y0,d0,r0;1-1:m0", "w1;d0:br").unwrap();
        p.set_grid(grid);
        assert_eq!(p.grid(), grid);
        // An older version edits the project: it saves its grid and leaves the wiring.
        *p.grid.write().unwrap() = "g1;2;io;d0,r0".into();
        assert_eq!(p.grid(), Grid::decode("g1;2;io;d0,r0").unwrap());
        assert_eq!(p.grid().encode_wiring(), "w1;r0:bb");
    }

    #[test]
    fn the_modulation_type_list_has_its_final_length_and_reserved_slots_play_safely() {
        assert_eq!(ModType::variants().len(), 16);
        let reserved = ModType::from_index(15);
        assert_eq!(ModulationKind::from(reserved), ModulationKind::default());
        for (i, kind) in ModulationKind::ALL.into_iter().enumerate() {
            assert_eq!(ModulationKind::from(ModType::from_index(i)), kind);
        }
    }

    #[test]
    fn the_pedal_type_list_has_its_final_length_and_reserved_slots_play_safely() {
        // Hosts store the automation as position / (count - 1): this length must never change.
        assert_eq!(PedalType::variants().len(), 16);
        let reserved = PedalType::from_index(15);
        assert_eq!(OverdriveKind::from(reserved), OverdriveKind::default());
        for (i, kind) in OverdriveKind::ALL.into_iter().enumerate() {
            assert_eq!(OverdriveKind::from(PedalType::from_index(i)), kind);
        }
    }

    #[test]
    fn the_cab_menus_have_their_final_length_and_reserved_places_play_safely() {
        let params = AmpParams::default();
        for control in SimControl::ALL {
            let Some(names) = control.names() else {
                continue;
            };
            assert!(names.len() <= SIM_MENU_SLOTS);
            let param = params.sim_cab(0).param(control);
            for (i, name) in names.iter().enumerate() {
                assert_eq!(param.preview_plain(i as f32 / 15.0), i as f32);
                assert_eq!(
                    param.normalized_value_to_string(i as f32 / 15.0, false),
                    *name
                );
            }
            assert_eq!(param.normalized_value_to_string(1.0, false), "Reserved 16");
            let mut cab = SimCab::default();
            cab.set(control, param.preview_plain(1.0));
            assert_eq!(cab.get(control), (names.len() - 1) as f32);
        }
    }

    #[test]
    fn defaults_are_noon() {
        let c = AmpParams::default().amp_controls(0);
        assert_eq!(c.archetype, Archetype::AmericanClean);
        assert_eq!(c.gain, 0.5);
        assert_eq!(c.input_db, DEFAULT_INPUT_DB);
        assert!(c.speaker_load);
        assert!(!c.jumped && !c.low_input);
        assert_eq!((c.resonance, c.bright), (0.0, Bright::Off));
    }

    #[test]
    fn each_style_keeps_its_own_settings() {
        let p = AmpParams::default();
        // Every style starts at the same Output: the archetypes match in level at noon.
        for k in [
            &p.amp.clean,
            &p.amp.crunch,
            &p.amp.chime,
            &p.amp.lead,
            &p.amp.boutique,
            &p.amp.modern,
            &p.amp.american_lead,
            &p.amp.boutique_lead,
            &p.amp.california_lead,
            &p.amp.rectified_lead,
            &p.amp.bavarian_lead,
        ] {
            assert_eq!(k.output_db.value(), 0.0);
        }
        // Ids: Blackface Twin keeps the old ones, the others are prefixed.
        let ids: Vec<String> = p.param_map().into_iter().map(|(id, _, _)| id).collect();
        for id in [
            "gain",
            "output",
            "crunch_gain",
            "crunch_output",
            "chime_master",
            "lead_gain",
            "lead_output",
        ] {
            assert!(ids.iter().any(|i| i == id), "{id} missing from {ids:?}");
        }
        assert!(!ids.iter().any(|i| i == "autoout"));
    }

    /// The first copy of each block keeps the ids saved before there were copies; the others
    /// are new and unique.
    #[test]
    fn copies_keep_the_old_ids_and_add_new_ones() {
        let p = AmpParams::default();
        let ids: Vec<String> = p.param_map().into_iter().map(|(id, _, _)| id).collect();
        for id in [
            "style",
            "jumped",
            "resonance",
            "bright",
            "low_input",
            "modern_resonance",
            "california_lead_gain",
            "rectified_lead_gain",
            "vintage",
            "amp2_tube_rectifier",
            "bavarian_lead_gain",
            "bavarian_lead_resonance",
            "bavarian_lead_channel",
            "bavarian_lead_channel3",
            "bavarian_lead_ch2_presence",
            "amp2_bavarian_lead_ch3_master",
            "bavarian_lead_structure",
            "bavarian_lead_boost",
            "rectified_lead_channel",
            "rectified_lead_ch2_gain",
            "rectified_lead_ch2_clean",
            "amp2_rectified_lead_ch2_master",
            "lead_drive",
            "lead_master",
            "california_lead_volume",
            "chime_channel",
            "amp2_chime_ch2_gain",
            "crunch_channel",
            "crunch_ch2_gain",
            "modern_channel",
            "modern_ch2_gain",
            "amp2_modern_ch2_master",
            "modern_ch2_clean",
            "american_lead_channel",
            "american_lead_ch2_gain",
            "american_lead_ch2_master",
            "american_lead_ch2_clean",
            "boutique_lead_channel",
            "boutique_lead_ch2_gain",
            "amp2_boutique_lead_ch2_master",
            "california_lead_channel",
            "amp_eq80",
            "amp2_amp_eq6600",
            "boutique_bright",
            "amp2_lead_low_input",
            "split_l_path_lvl",
            "split2_split_l_path_pan",
            "amp_on",
            "od_on",
            "od_drive",
            "od_tone",
            "od_level",
            "od_type",
            "od_bass",
            "od4_od_bass",
            "od4_od_type",
            "cab",
            "amp2_style",
            "amp2_gain",
            "amp2_crunch_gain",
            "amp2_amp_on",
            "od2_od_on",
            "od4_od_level",
            "cab2",
            "cab_hpf_on",
            "cab_lpf_hz",
            "cab2_cab_hpf_on",
            "cab2_cab_lpf_hz",
            "sim_on",
            "sim_box",
            "sim_vol",
            "sim_back",
            "sim_spk",
            "sim_mic",
            "sim_dist",
            "sim_pos",
            "sim_ang",
            "sim_mic2",
            "sim_dist2",
            "sim_pos2",
            "sim_ang2",
            "sim_blend",
            "sim_drive_on",
            "sim_drive",
            "sim_body_on",
            "sim_wood",
            "sim_floor",
            "sim_pan",
            "sim2_sim_pan2",
            "sim_cab_hpf_on",
            "sim2_sim_on",
            "sim2_sim_cab_lpf_hz",
            "hpf_on",
            "hpf_hz",
            "lpf_on",
            "lpf_hz",
            "out_eq_on",
            "out_eq_b0",
            "out_eq_b6",
            "out_eq_level",
            "dly_on",
            "dly_type",
            "dly_time",
            "dly_fb",
            "dly_tone",
            "dly_mix",
            "dly_head1",
            "dly_head3",
            "dly_ping",
            "rev_on",
            "rev_type",
            "rev_decay",
            "rev_tone",
            "rev_mix",
            "dly2_dly_on",
            "dly4_dly_mix",
            "rev2_rev_on",
            "rev4_rev_mix",
            "mod_on",
            "mod_type",
            "mod_rate",
            "mod_depth",
            "mod_tone",
            "mod_mix",
            "mod_switch",
            "mod_invert",
            "mod_volume",
            "mod2_mod_on",
            "eq_on",
            "eq_b6",
            "eq_level",
            "eq2_eq_on",
            "eq2_eq_level",
            "tone_on",
            "tone_bass",
            "tone_level",
            "tone2_tone_on",
            "five_on",
            "five_b4",
            "five_level",
            "five2_five_on",
            "mod4_mod_mix",
            "protect",
            "oversampling",
            "nam_on",
            "nam_in",
            "nam2_nam_out",
        ] {
            assert!(ids.iter().any(|i| i == id), "{id} missing");
        }
        let mut unique = ids.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), ids.len(), "duplicate ids");
        assert_eq!((PEDALS, AMPS, CABS, DELAYS, REVERBS), (4, 2, 2, 4, 4));
    }
}
