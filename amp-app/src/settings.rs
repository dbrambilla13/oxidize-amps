//! What the app remembers between runs: the audio setup and the amp's controls, as JSON in
//! `~/Library/Application Support/Amp Sim/settings.json` (`%APPDATA%\Amp Sim` on Windows,
//! `~/.config/amp-sim` elsewhere; `AMP_SIM_SETTINGS` names another file).
//! The folder keeps the project's old name, Amp Sim, so the rename to Oxidize Amps loses no settings.

use std::path::PathBuf;

use amp_core::mix::mix_for_gain;
use amp_core::{
    Archetype, Bright, Channel, Controls, DelayControls, DelayKind, EqControls, FilterControls,
    GateControls, ModulationControls, ModulationKind, NamControls, OverdriveControls,
    OverdriveKind, Oversampling, PathControls, ReverbControls, ReverbKind, SimCab, SimControl,
    SplitControls, SplitMode, ToneEqControls,
};
use amp_ir::{
    CABS, DELAYS, EQS, FIVE_BANDS, MODULATIONS, NAMS, PEDALS, REVERBS, RigControls, SIM_CABS,
    SPLITS, TONES,
};
use amp_ui::grid::MAX_ROWS;
use amp_ui::{AmpControl, Binding, BlockId, BlockKind, Grid};

use crate::audio::Live;
use amp_core::DEFAULT_INPUT_DB;
use serde::{Deserialize, Serialize};

/// Buffer sizes offered, in samples.
pub const BUFFERS: [u32; 6] = [32, 64, 128, 256, 512, 1024];
pub const DEFAULT_BUFFER: u32 = 128;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Audio {
    /// Device names; `None` is the system default.
    pub input: Option<String>,
    pub output: Option<String>,
    /// The guitar's channel on the input device, from 0.
    pub input_channel: usize,
    /// The first of the two output channels (one, on a mono output), from 0.
    pub output_channel: usize,
    /// `None`: the input device's own rate.
    pub sample_rate: Option<u32>,
    pub buffer: u32,
}

impl Default for Audio {
    fn default() -> Self {
        Self {
            input: None,
            output: None,
            input_channel: 0,
            output_channel: 0,
            sample_rate: None,
            buffer: DEFAULT_BUFFER,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Style {
    Chime,
    Clean,
    Crunch,
    Lead,
    Boutique,
    Modern,
    AmericanLead,
    BoutiqueLead,
    CaliforniaLead,
    RectifiedLead,
    BavarianLead,
}

impl Style {
    pub fn archetype(self) -> Archetype {
        match self {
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

impl From<Archetype> for Style {
    fn from(archetype: Archetype) -> Self {
        match archetype {
            Archetype::BritishChime => Style::Chime,
            Archetype::AmericanClean => Style::Clean,
            Archetype::BritishCrunch => Style::Crunch,
            Archetype::BritishLead => Style::Lead,
            Archetype::BoutiqueCrunch => Style::Boutique,
            Archetype::ModernHighGain => Style::Modern,
            Archetype::AmericanLead => Style::AmericanLead,
            Archetype::BoutiqueLead => Style::BoutiqueLead,
            Archetype::CaliforniaLead => Style::CaliforniaLead,
            Archetype::RectifiedLead => Style::RectifiedLead,
            Archetype::BavarianLead => Style::BavarianLead,
        }
    }
}

/// One amp's own controls, as the window shows them: knobs from 0 to 10, Output in dB. Each
/// style keeps its own, so switching style brings its settings back.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Knobs {
    pub gain: f32,
    pub bass: f32,
    pub mid: f32,
    pub treble: f32,
    pub presence: f32,
    pub master: f32,
    pub output_db: f32,
    /// Resonance, Depth or Thump.
    pub resonance: f32,
    /// The Bright switch: a position of [`Bright::ALL`].
    pub bright: u8,
    pub low_input: bool,
}

impl Knobs {
    /// Everything at noon, Output at `output_db`; the low-end knob at 0 and the switches off.
    pub fn noon(output_db: f32) -> Self {
        Self {
            gain: 5.0,
            bass: 5.0,
            mid: 5.0,
            treble: 5.0,
            presence: 5.0,
            master: 5.0,
            output_db,
            resonance: 0.0,
            bright: 0,
            low_input: false,
        }
    }
}

impl Knobs {
    pub fn knob(&self, control: AmpControl) -> f32 {
        match control {
            AmpControl::Gain => self.gain,
            AmpControl::Bass => self.bass,
            AmpControl::Mid => self.mid,
            AmpControl::Treble => self.treble,
            AmpControl::Presence => self.presence,
            AmpControl::Master => self.master,
            AmpControl::Resonance => self.resonance,
            // Kept outside: [`AmpModel::lead_drive`], [`AmpModel::lead_master`].
            AmpControl::LeadDrive | AmpControl::LeadMaster => 0.0,
        }
    }

    /// The knob of `control`; `None` for the ones kept outside ([`AmpModel::lead_drive`]).
    pub fn knob_mut(&mut self, control: AmpControl) -> Option<&mut f32> {
        Some(match control {
            AmpControl::Gain => &mut self.gain,
            AmpControl::Bass => &mut self.bass,
            AmpControl::Mid => &mut self.mid,
            AmpControl::Treble => &mut self.treble,
            AmpControl::Presence => &mut self.presence,
            AmpControl::Master => &mut self.master,
            AmpControl::Resonance => &mut self.resonance,
            AmpControl::LeadDrive | AmpControl::LeadMaster => return None,
        })
    }
}

/// Every style starts at the same Output: the archetypes match in level at noon.
impl Default for Knobs {
    fn default() -> Self {
        Self::noon(0.0)
    }
}

/// The overdrive pedal in front of the amp. Knobs 0–10.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Pedal {
    pub on: bool,
    pub kind: PedalType,
    pub drive: f32,
    pub tone: f32,
    pub bass: f32,
    pub level: f32,
}

impl Default for Pedal {
    fn default() -> Self {
        Self {
            on: false,
            kind: PedalType::default(),
            drive: 5.0,
            tone: 5.0,
            bass: 5.0,
            level: 5.0,
        }
    }
}

/// An amp's second channel: on, its Clean switch and its own knobs (Gain to Master). One that
/// the channels share is the first channel's.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Second {
    pub on: bool,
    pub clean: bool,
    pub knobs: Knobs,
}

/// One amp block: its style, each style's own knobs and its switches.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AmpModel {
    pub style: Style,
    pub clean: Knobs,
    pub crunch: Knobs,
    pub lead: Knobs,
    pub chime: Knobs,
    pub boutique: Knobs,
    pub modern: Knobs,
    pub american_lead: Knobs,
    pub boutique_lead: Knobs,
    pub california_lead: Knobs,
    /// Landmark 2C+'s second gain pot, its lead channel's volume (0 to 10) and its own equalizer,
    /// in dB.
    pub lead_drive: f32,
    pub lead_master: f32,
    pub eq_db: [f32; amp_core::AMP_EQ_BANDS],
    pub rectified_lead: Knobs,
    /// Double Recto's two switches: Vintage instead of Modern, tubes instead of diodes.
    pub vintage: bool,
    pub tube_rectifier: bool,
    pub chime_ch2: Second,
    pub crunch_ch2: Second,
    pub modern_ch2: Second,
    pub american_lead_ch2: Second,
    pub boutique_lead_ch2: Second,
    pub california_lead_ch2: Second,
    pub rectified_lead_ch2: Second,
    pub bavarian_lead: Knobs,
    pub bavarian_lead_ch2: Second,
    /// Euphoria 101's red channel (its Gain and Volume), and its Structure and Boost switches.
    pub bavarian_lead_ch3: Second,
    pub structure: bool,
    pub boost: bool,
    /// The Crunch's inputs jumped.
    pub jumped: bool,
    /// The amp block on, or bypassed.
    pub amp_on: bool,
}

impl Default for AmpModel {
    fn default() -> Self {
        Self {
            style: Style::Clean,
            clean: Knobs::default(),
            crunch: Knobs::default(),
            lead: Knobs::default(),
            chime: Knobs::default(),
            boutique: Knobs::default(),
            modern: Knobs::default(),
            american_lead: Knobs::default(),
            boutique_lead: Knobs::default(),
            california_lead: Knobs::default(),
            lead_drive: 5.0,
            lead_master: 5.0,
            eq_db: [0.0; amp_core::AMP_EQ_BANDS],
            rectified_lead: Knobs::default(),
            vintage: false,
            tube_rectifier: false,
            chime_ch2: Second::default(),
            crunch_ch2: Second::default(),
            modern_ch2: Second::default(),
            american_lead_ch2: Second::default(),
            boutique_lead_ch2: Second::default(),
            california_lead_ch2: Second::default(),
            rectified_lead_ch2: Second::default(),
            bavarian_lead: Knobs::default(),
            bavarian_lead_ch2: Second::default(),
            bavarian_lead_ch3: Second::default(),
            structure: false,
            boost: false,
            jumped: false,
            amp_on: true,
        }
    }
}

impl AmpModel {
    /// The chosen style's knobs.
    pub fn knobs(&self) -> &Knobs {
        match self.style {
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

    pub fn knobs_mut(&mut self) -> &mut Knobs {
        match self.style {
            Style::Chime => &mut self.chime,
            Style::Clean => &mut self.clean,
            Style::Crunch => &mut self.crunch,
            Style::Lead => &mut self.lead,
            Style::Boutique => &mut self.boutique,
            Style::Modern => &mut self.modern,
            Style::AmericanLead => &mut self.american_lead,
            Style::BoutiqueLead => &mut self.boutique_lead,
            Style::CaliforniaLead => &mut self.california_lead,
            Style::RectifiedLead => &mut self.rectified_lead,
            Style::BavarianLead => &mut self.bavarian_lead,
        }
    }

    /// The chosen style's second channel; the Double Recto's, unheard, for an amp with one.
    pub fn second(&self) -> &Second {
        match self.style {
            Style::Chime => &self.chime_ch2,
            Style::Crunch => &self.crunch_ch2,
            Style::Modern => &self.modern_ch2,
            Style::AmericanLead => &self.american_lead_ch2,
            Style::BoutiqueLead => &self.boutique_lead_ch2,
            Style::CaliforniaLead => &self.california_lead_ch2,
            Style::BavarianLead => &self.bavarian_lead_ch2,
            _ => &self.rectified_lead_ch2,
        }
    }

    pub fn second_mut(&mut self) -> &mut Second {
        match self.style {
            Style::Chime => &mut self.chime_ch2,
            Style::Crunch => &mut self.crunch_ch2,
            Style::Modern => &mut self.modern_ch2,
            Style::AmericanLead => &mut self.american_lead_ch2,
            Style::BoutiqueLead => &mut self.boutique_lead_ch2,
            Style::CaliforniaLead => &mut self.california_lead_ch2,
            Style::BavarianLead => &mut self.bavarian_lead_ch2,
            _ => &mut self.rectified_lead_ch2,
        }
    }
}

/// The rig: the guitar's Input, every block's settings, the grid and the mix. The first copy
/// of each block keeps the keys saved before there were copies.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Amp {
    /// The first amp, at the top level as saved before there were two.
    #[serde(flatten)]
    pub model: AmpModel,
    /// The second amp.
    pub amp2: AmpModel,
    pub input_db: f32,
    pub speaker_load: bool,
    /// Index in [`Oversampling::ALL`]. Not in presets: it depends on the computer.
    pub oversampling: u8,
    /// The first overdrive pedal.
    pub pedal: Pedal,
    /// The other pedals: copies 1, 2 and 3.
    pub more_pedals: [Pedal; PEDALS - 1],
    pub cab: bool,
    /// The IR's file name in `amp_ir::ir_dir()`; empty for none.
    pub cab_ir: String,
    /// The second cabinet.
    pub cab2: bool,
    pub cab2_ir: String,
    /// The five-slot rack of settings saved before the grid: read only to open them.
    pub rack: u64,
    /// The block grid (`Grid::encode`); empty in settings saved with the rack.
    pub grid: String,
    /// Which blocks are stereo (`Grid::encode_wiring`); empty in settings saved before that.
    pub wiring: String,
    /// The In block's noise gate.
    pub gate: Gate,
    /// Mix is the effect's share; false in settings saved when it only added the effect.
    #[serde(default)]
    pub mix_is_share: bool,
    /// The first delay.
    pub delay: Delay,
    /// The other delays: copies 1, 2 and 3.
    pub more_delays: [Delay; DELAYS - 1],
    /// The first modulation pedal.
    pub modulation: ModSettings,
    /// The other modulation pedals: copies 1, 2 and 3.
    pub more_modulations: [ModSettings; MODULATIONS - 1],
    /// The first reverb.
    pub reverb: ReverbSettings,
    /// The other reverbs: copies 1, 2 and 3.
    pub more_reverbs: [ReverbSettings; REVERBS - 1],
    /// The Out block's equalizer, before its filters.
    pub eq: EqSettings,
    /// Each EQ block.
    pub eqs: [EqSettings; EQS],
    /// Each three-band tone EQ pedal.
    pub tones: [ToneSettings; TONES],
    /// Each five-band EQ pedal.
    pub five_bands: [FiveBandSettings; FIVE_BANDS],
    /// Each Split.
    pub splits: [SplitSettings; SPLITS],
    /// The Out block's filters.
    pub filters: Filters,
    /// Each IR block's own filters.
    pub cab_filters: [Filters; CABS],
    /// Each simulated cabinet.
    pub sim_cabs: [SimCabSettings; SIM_CABS],
    /// Each NAM block.
    pub nams: [NamSettings; NAMS],
    /// Each row's level and pan where it merges: the main row first, then the branches.
    pub paths: [PathMix; MAX_ROWS],
}

/// A path's level (dB) and pan (-1 left to 1 right), as saved.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PathMix {
    pub level_db: f32,
    pub pan: f32,
}

impl From<PathMix> for PathControls {
    fn from(p: PathMix) -> Self {
        PathControls {
            level_db: p.level_db,
            pan: p.pan,
        }
    }
}

/// The delay's kind, as saved.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DelayType {
    #[default]
    Analog,
    Tape,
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

/// The delay. Time in milliseconds, knobs 0–10.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Delay {
    pub on: bool,
    pub kind: DelayType,
    pub time_ms: f32,
    pub feedback: f32,
    pub tone: f32,
    pub mix: f32,
    pub heads: [bool; 3],
    pub ping_pong: bool,
}

/// The modulation block's kind, as saved.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ModType {
    #[default]
    Chorus,
    Flanger,
    Phaser,
    Detune,
    Tremolo,
    Vibe,
    Rotary,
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

/// The modulation pedal. Rate in Hz, knobs 0–10.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ModSettings {
    pub on: bool,
    pub kind: ModType,
    pub rate_hz: f32,
    pub depth: f32,
    pub tone: f32,
    pub mix: f32,
    pub switch: bool,
    pub invert: bool,
    pub volume: f32,
}

impl Default for ModSettings {
    fn default() -> Self {
        let d = ModulationControls::default();
        Self {
            on: d.on,
            kind: d.kind.into(),
            rate_hz: d.rate_hz,
            depth: d.depth * 10.0,
            tone: d.tone * 10.0,
            mix: d.mix * 10.0,
            switch: d.switch,
            invert: d.invert,
            volume: d.volume * 10.0,
        }
    }
}

/// The reverb block. Knobs 0–10, as on the window.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReverbSettings {
    pub on: bool,
    pub kind: ReverbType,
    pub decay: f32,
    pub tone: f32,
    pub mix: f32,
}

impl Default for Delay {
    fn default() -> Self {
        let d = DelayControls::default();
        Self {
            on: d.on,
            kind: d.kind.into(),
            time_ms: d.time_ms,
            feedback: d.feedback * 10.0,
            tone: d.tone * 10.0,
            mix: d.mix * 10.0,
            heads: d.heads,
            ping_pong: d.ping_pong,
        }
    }
}

/// The overdrive pedal's kind, as saved.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PedalType {
    #[default]
    Green,
    Yellow,
    Gold,
    Blue,
    Clean,
    Treble,
    Mid,
    Tape,
    Dyna,
    Ross,
    Sustain,
}

impl PedalType {
    /// In the order of the window's choice ([`amp_ui::PEDAL_KINDS`]).
    const ALL: [PedalType; 11] = [
        PedalType::Green,
        PedalType::Yellow,
        PedalType::Gold,
        PedalType::Blue,
        PedalType::Clean,
        PedalType::Treble,
        PedalType::Mid,
        PedalType::Tape,
        PedalType::Dyna,
        PedalType::Ross,
        PedalType::Sustain,
    ];

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|&t| t == self).unwrap_or(0)
    }

    pub fn from_index(i: usize) -> Self {
        Self::ALL.get(i).copied().unwrap_or_default()
    }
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
        }
    }
}

/// The reverb's kind, as saved.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReverbType {
    #[default]
    Spring,
    Room,
    Plate,
    Hall,
}

impl ReverbType {
    /// In the order of the window's choice ([`amp_ui::REVERB_KINDS`]).
    const ALL: [ReverbType; 4] = [
        ReverbType::Spring,
        ReverbType::Room,
        ReverbType::Plate,
        ReverbType::Hall,
    ];

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|&t| t == self).unwrap_or(0)
    }

    pub fn from_index(i: usize) -> Self {
        Self::ALL.get(i).copied().unwrap_or_default()
    }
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

impl Default for ReverbSettings {
    fn default() -> Self {
        let r = ReverbControls::default();
        Self {
            on: r.on,
            kind: ReverbType::default(),
            decay: r.decay * 10.0,
            tone: r.tone * 10.0,
            mix: r.mix * 10.0,
        }
    }
}

impl ReverbSettings {
    pub fn controls(&self) -> ReverbControls {
        ReverbControls {
            on: self.on,
            kind: self.kind.into(),
            decay: self.decay / 10.0,
            tone: self.tone / 10.0,
            mix: self.mix / 10.0,
        }
    }
}

/// The In block's noise gate.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Gate {
    pub on: bool,
    pub threshold_db: f32,
    pub release_ms: f32,
}

impl Default for Gate {
    fn default() -> Self {
        let g = GateControls::default();
        Self {
            on: g.on,
            threshold_db: g.threshold_db,
            release_ms: g.release_ms,
        }
    }
}

/// The Out block's filters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Filters {
    pub high_pass: bool,
    pub high_pass_hz: f32,
    pub low_pass: bool,
    pub low_pass_hz: f32,
}

/// A NAM block: its file in `amp_ir::nam_dir()` (empty for none) and its gains.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NamSettings {
    pub on: bool,
    pub file: String,
    pub input_db: f32,
    pub output_db: f32,
}

impl Default for NamSettings {
    fn default() -> Self {
        let c = NamControls::default();
        Self {
            on: c.on,
            file: String::new(),
            input_db: c.input_db,
            output_db: c.output_db,
        }
    }
}

/// A simulated cabinet: its controls in `SimControl::ALL`'s order (saved by name), and its own
/// filters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SimCabSettings {
    pub on: bool,
    #[serde(serialize_with = "save_sim", deserialize_with = "load_sim")]
    pub values: [f32; SimControl::ALL.len()],
    pub filters: Filters,
}

fn save_sim<S: serde::Serializer>(
    values: &[f32; SimControl::ALL.len()],
    to: S,
) -> Result<S::Ok, S::Error> {
    to.collect_map(SimControl::ALL.map(|c| (format!("{c:?}"), values[c as usize])))
}

/// A control the file does not name stays at its default.
fn load_sim<'de, D: serde::Deserializer<'de>>(
    from: D,
) -> Result<[f32; SimControl::ALL.len()], D::Error> {
    let saved = serde_json::Value::deserialize(from)?;
    let mut values = SimCab::default().values;
    for c in SimControl::ALL {
        if let Some(v) = saved.get(format!("{c:?}")).and_then(|v| v.as_f64()) {
            values[c as usize] = v as f32;
        }
    }
    Ok(values)
}

impl Default for SimCabSettings {
    fn default() -> Self {
        Self {
            on: true,
            values: SimCab::default().values,
            filters: Filters::default(),
        }
    }
}

/// A three-band tone EQ pedal's knobs, 0 to 10, 5 flat.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ToneSettings {
    pub on: bool,
    pub bass: f32,
    pub mid: f32,
    pub treble: f32,
    pub level: f32,
}

impl Default for ToneSettings {
    fn default() -> Self {
        Self {
            on: false,
            bass: 5.0,
            mid: 5.0,
            treble: 5.0,
            level: 5.0,
        }
    }
}

/// An equalizer's settings: the Out block's, or an EQ block's.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EqSettings {
    pub on: bool,
    pub bands_db: [f32; amp_core::eq::BANDS],
    pub level_db: f32,
}

/// A five-band EQ pedal's settings: flat and off by default.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FiveBandSettings {
    pub on: bool,
    pub bands_db: [f32; amp_core::AMP_EQ_BANDS],
    pub level_db: f32,
}

/// A Split's settings, as saved.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SplitSettings {
    /// By frequency; by side when off.
    pub frequency: bool,
    pub crossover_hz: f32,
    pub left_db: f32,
    pub right_db: f32,
    pub left_path: PathMix,
}

impl Default for SplitSettings {
    fn default() -> Self {
        let s = SplitControls::default();
        Self {
            frequency: s.mode == SplitMode::Frequency,
            crossover_hz: s.crossover_hz,
            left_db: s.left_db,
            right_db: s.right_db,
            left_path: PathMix::default(),
        }
    }
}

impl From<&Filters> for FilterControls {
    fn from(f: &Filters) -> Self {
        Self {
            high_pass: f.high_pass,
            high_pass_hz: f.high_pass_hz,
            low_pass: f.low_pass,
            low_pass_hz: f.low_pass_hz,
        }
    }
}

impl Default for EqSettings {
    fn default() -> Self {
        let e = EqControls::default();
        Self {
            on: e.on,
            bands_db: e.gains_db,
            level_db: e.level_db,
        }
    }
}

impl Default for Filters {
    fn default() -> Self {
        let f = FilterControls::default();
        Self {
            high_pass: f.high_pass,
            high_pass_hz: f.high_pass_hz,
            low_pass: f.low_pass,
            low_pass_hz: f.low_pass_hz,
        }
    }
}

impl Amp {
    /// Settings from before 0.5.0, when Input and Output did nothing in a chain with no amp: there
    /// Output now makes up for Input, so that the chain plays as it did.
    fn upgrade_levels(&mut self) {
        let grid = self.grid();
        // A capture of an amp already followed both.
        if !grid.has(BlockKind::Amp) && !grid.has(BlockKind::Nam) {
            let (lo, hi) = amp_core::OUTPUT_DB_RANGE;
            self.model.knobs_mut().output_db = (-self.input_db).clamp(lo, hi);
        }
    }

    /// Settings from when Mix was the gain of the effect over a whole dry signal (squared on the
    /// reverb) and only the detune read a modulation's: the same sound with Mix as a share.
    fn upgrade_mix(&mut self) {
        if std::mem::replace(&mut self.mix_is_share, true) {
            return;
        }
        for d in std::iter::once(&mut self.delay).chain(&mut self.more_delays) {
            d.mix = 10.0 * mix_for_gain(d.mix / 10.0);
        }
        for r in std::iter::once(&mut self.reverb).chain(&mut self.more_reverbs) {
            r.mix = 10.0 * mix_for_gain((r.mix / 10.0).powi(2));
        }
        for m in std::iter::once(&mut self.modulation).chain(&mut self.more_modulations) {
            if m.kind != ModType::Detune {
                m.mix = 5.0;
            }
        }
    }
}

impl Default for Amp {
    fn default() -> Self {
        Self {
            model: AmpModel::default(),
            amp2: AmpModel::default(),
            input_db: DEFAULT_INPUT_DB,
            mix_is_share: true,
            speaker_load: true,
            oversampling: 1,
            pedal: Pedal::default(),
            more_pedals: Default::default(),
            cab: true,
            cab_ir: String::new(),
            cab2: true,
            cab2_ir: String::new(),
            rack: amp_ui::grid::DEFAULT_RACK_BITS,
            grid: String::new(),
            wiring: String::new(),
            gate: Gate::default(),
            delay: Delay::default(),
            more_delays: Default::default(),
            modulation: ModSettings::default(),
            more_modulations: Default::default(),
            reverb: ReverbSettings::default(),
            more_reverbs: Default::default(),
            eq: EqSettings::default(),
            eqs: Default::default(),
            five_bands: Default::default(),
            splits: Default::default(),
            nams: Default::default(),
            tones: Default::default(),
            filters: Filters::default(),
            cab_filters: Default::default(),
            sim_cabs: Default::default(),
            paths: [PathMix::default(); MAX_ROWS],
        }
    }
}

impl Amp {
    /// Amp `copy`.
    pub fn model(&self, copy: usize) -> &AmpModel {
        match copy {
            0 => &self.model,
            _ => &self.amp2,
        }
    }

    pub fn model_mut(&mut self, copy: usize) -> &mut AmpModel {
        match copy {
            0 => &mut self.model,
            _ => &mut self.amp2,
        }
    }

    /// Pedal `copy`.
    pub fn pedal(&self, copy: usize) -> &Pedal {
        match copy.checked_sub(1) {
            None => &self.pedal,
            Some(i) => &self.more_pedals[i.min(PEDALS - 2)],
        }
    }

    pub fn pedal_mut(&mut self, copy: usize) -> &mut Pedal {
        match copy.checked_sub(1) {
            None => &mut self.pedal,
            Some(i) => &mut self.more_pedals[i.min(PEDALS - 2)],
        }
    }

    /// Delay `copy`.
    pub fn delay(&self, copy: usize) -> &Delay {
        match copy.checked_sub(1) {
            None => &self.delay,
            Some(i) => &self.more_delays[i.min(DELAYS - 2)],
        }
    }

    pub fn delay_mut(&mut self, copy: usize) -> &mut Delay {
        match copy.checked_sub(1) {
            None => &mut self.delay,
            Some(i) => &mut self.more_delays[i.min(DELAYS - 2)],
        }
    }

    /// Modulation `copy`.
    pub fn modulation(&self, copy: usize) -> &ModSettings {
        match copy.checked_sub(1) {
            None => &self.modulation,
            Some(i) => &self.more_modulations[i.min(MODULATIONS - 2)],
        }
    }

    pub fn modulation_mut(&mut self, copy: usize) -> &mut ModSettings {
        match copy.checked_sub(1) {
            None => &mut self.modulation,
            Some(i) => &mut self.more_modulations[i.min(MODULATIONS - 2)],
        }
    }

    /// Reverb `copy`.
    pub fn reverb(&self, copy: usize) -> &ReverbSettings {
        match copy.checked_sub(1) {
            None => &self.reverb,
            Some(i) => &self.more_reverbs[i.min(REVERBS - 2)],
        }
    }

    pub fn reverb_mut(&mut self, copy: usize) -> &mut ReverbSettings {
        match copy.checked_sub(1) {
            None => &mut self.reverb,
            Some(i) => &mut self.more_reverbs[i.min(REVERBS - 2)],
        }
    }

    /// Cabinet `copy`: on, and its IR.
    pub fn cab(&self, copy: usize) -> (bool, &str) {
        match copy {
            0 => (self.cab, &self.cab_ir),
            _ => (self.cab2, &self.cab2_ir),
        }
    }

    pub fn cab_on_mut(&mut self, copy: usize) -> &mut bool {
        match copy {
            0 => &mut self.cab,
            _ => &mut self.cab2,
        }
    }

    pub fn cab_ir_mut(&mut self, copy: usize) -> &mut String {
        match copy {
            0 => &mut self.cab_ir,
            _ => &mut self.cab2_ir,
        }
    }

    /// The grid, or for settings saved with the rack, the rack as a grid.
    pub fn grid(&self) -> Grid {
        Grid::decode_wired(&self.grid, &self.wiring)
            .unwrap_or_else(|| Grid::from_rack_bits(self.rack))
    }

    pub fn set_grid(&mut self, grid: Grid) {
        self.grid = grid.encode();
        self.wiring = grid.encode_wiring();
    }

    /// Amp `copy`'s controls. A block out of the grid is off.
    pub fn controls(&self, copy: usize) -> Controls {
        let m = self.model(copy);
        let k = m.knobs();
        let grid = self.grid();
        let controls = Controls {
            archetype: m.style.archetype(),
            channel: Channel::Main,
            gain: k.gain / 10.0,
            bass: k.bass / 10.0,
            mid: k.mid / 10.0,
            treble: k.treble / 10.0,
            presence: k.presence / 10.0,
            master: k.master / 10.0,
            input_db: self.input_db,
            output_db: k.output_db,
            speaker_load: self.speaker_load,
            jumped: m.jumped,
            vintage: m.vintage,
            tube_rectifier: m.tube_rectifier,
            structure: m.structure,
            boost: m.boost,
            resonance: k.resonance / 10.0,
            lead_drive: m.lead_drive / 10.0,
            lead_master: m.lead_master / 10.0,
            eq_db: m.eq_db,
            bright: Bright::ALL
                .get(usize::from(k.bright))
                .copied()
                .unwrap_or_default(),
            low_input: k.low_input,
            overdrive: OverdriveControls::default(),
            amp_on: m.amp_on && grid.contains(BlockId::new(BlockKind::Amp, copy as u8)),
            gate: self.gate(&grid),
        }
        .without_absent_knobs();
        let second = m.second();
        let third = &m.bavarian_lead_ch3;
        let channel = controls
            .archetype
            .channel(second.on, second.clean, third.on);
        if channel == Channel::Main {
            return controls;
        }
        if channel == Channel::Third {
            return Controls {
                channel,
                gain: third.knobs.gain / 10.0,
                master: third.knobs.master / 10.0,
                ..controls
            };
        }
        let face = amp_ui::faces::amp(controls.archetype, channel);
        let own = |control, shared| {
            if face.binds(Binding::Second(control)) {
                second.knobs.knob(control) / 10.0
            } else {
                shared
            }
        };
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

    fn gate(&self, grid: &Grid) -> GateControls {
        GateControls {
            on: self.gate.on && grid.has_input(),
            threshold_db: self.gate.threshold_db,
            release_ms: self.gate.release_ms,
        }
    }

    /// What the audio thread needs.
    pub fn live(&self) -> Live {
        let grid = self.grid();
        let has = |kind, copy: usize| grid.contains(BlockId::new(kind, copy as u8));
        let rig = RigControls {
            gate: self.gate(&grid),
            input_db: self.input_db,
            oversampling: Oversampling::ALL
                .get(usize::from(self.oversampling))
                .copied()
                .unwrap_or_default(),
            pedals: std::array::from_fn(|i| {
                let p = self.pedal(i);
                OverdriveControls {
                    on: p.on && has(BlockKind::Overdrive, i),
                    kind: p.kind.into(),
                    drive: p.drive / 10.0,
                    tone: p.tone / 10.0,
                    bass: p.bass / 10.0,
                    level: p.level / 10.0,
                }
            }),
            amps: std::array::from_fn(|i| self.controls(i)),
            cabs_on: std::array::from_fn(|i| match i.checked_sub(CABS) {
                None => self.cab(i).0 && has(BlockKind::Cab, i),
                Some(i) => self.sim_cabs[i].on && has(BlockKind::SimCab, i),
            }),
            cab_loads: std::array::from_fn(|i| {
                let values = self.sim_cabs[i].values;
                SimCab { values }.load()
            }),
            nams: std::array::from_fn(|i| {
                let n = &self.nams[i];
                NamControls {
                    on: n.on && has(BlockKind::Nam, i),
                    input_db: n.input_db,
                    output_db: n.output_db,
                }
            }),
            delays: std::array::from_fn(|i| {
                let d = self.delay(i);
                DelayControls {
                    on: d.on && has(BlockKind::Delay, i),
                    kind: d.kind.into(),
                    time_ms: d.time_ms,
                    feedback: d.feedback / 10.0,
                    tone: d.tone / 10.0,
                    mix: d.mix / 10.0,
                    heads: d.heads,
                    ping_pong: d.ping_pong,
                }
            }),
            modulations: std::array::from_fn(|i| {
                let m = self.modulation(i);
                ModulationControls {
                    on: m.on && has(BlockKind::Modulation, i),
                    kind: m.kind.into(),
                    rate_hz: m.rate_hz,
                    depth: m.depth / 10.0,
                    tone: m.tone / 10.0,
                    mix: m.mix / 10.0,
                    switch: m.switch,
                    invert: m.invert,
                    volume: m.volume / 10.0,
                }
            }),
            reverbs: std::array::from_fn(|i| {
                let r = self.reverb(i);
                ReverbControls {
                    on: r.on && has(BlockKind::Reverb, i),
                    ..r.controls()
                }
            }),
            cab_filters: std::array::from_fn(|i| {
                FilterControls::from(match i.checked_sub(CABS) {
                    None => &self.cab_filters[i],
                    Some(i) => &self.sim_cabs[i].filters,
                })
            }),
            tones: std::array::from_fn(|i| {
                let t = &self.tones[i];
                let db = |knob: f32| (knob - 5.0) * 3.0;
                ToneEqControls {
                    on: t.on && has(BlockKind::Tone, i),
                    gains_db: [db(t.bass), db(t.mid), db(t.treble)],
                    level_db: db(t.level),
                }
            }),
            eqs: std::array::from_fn(|i| {
                let e = &self.eqs[i];
                EqControls {
                    on: e.on && has(BlockKind::Eq, i),
                    gains_db: e.bands_db,
                    level_db: e.level_db,
                }
            }),
            splits: std::array::from_fn(|i| {
                let s = &self.splits[i];
                SplitControls {
                    mode: if s.frequency {
                        SplitMode::Frequency
                    } else {
                        SplitMode::Sides
                    },
                    crossover_hz: s.crossover_hz,
                    left_db: s.left_db,
                    right_db: s.right_db,
                    left_path: s.left_path.into(),
                }
            }),
            five_bands: std::array::from_fn(|i| {
                let e = &self.five_bands[i];
                EqControls {
                    on: e.on && has(BlockKind::FiveBand, i),
                    gains_db: e.bands_db,
                    level_db: e.level_db,
                }
            }),
            eq: EqControls {
                on: self.eq.on && grid.has_output(),
                gains_db: self.eq.bands_db,
                level_db: self.eq.level_db,
            },
            filters: FilterControls {
                high_pass: self.filters.high_pass && grid.has_output(),
                high_pass_hz: self.filters.high_pass_hz,
                low_pass: self.filters.low_pass && grid.has_output(),
                low_pass_hz: self.filters.low_pass_hz,
            },
            paths: self.paths.map(PathControls::from),
        };
        Live { rig, grid }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub audio: Audio,
    pub amp: Amp,
}

pub fn path() -> PathBuf {
    if let Some(p) = std::env::var_os("AMP_SIM_SETTINGS") {
        return PathBuf::from(p);
    }
    let home = amp_ir::home_dir();
    if cfg!(target_os = "macos") {
        home.join("Library/Application Support/Amp Sim/settings.json")
    } else if cfg!(windows) {
        std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join("AppData").join("Roaming"))
            .join("Amp Sim")
            .join("settings.json")
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".config"))
            .join("amp-sim/settings.json")
    }
}

impl Settings {
    /// The saved settings, or the defaults if there are none or they do not parse.
    pub fn load() -> Self {
        std::fs::read_to_string(path())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .map(|mut s: Self| {
                if !s.amp.mix_is_share {
                    s.amp.upgrade_levels();
                }
                s.amp.upgrade_mix();
                s
            })
            .unwrap_or_default()
    }

    pub fn save(&self) {
        // Tests drive the window's logic: they must not overwrite the player's settings.
        if cfg!(test) {
            return;
        }
        let path = path();
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(path, json);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn older_settings_with_no_amp_keep_their_volume() {
        for (grid, output) in [
            ("g1;1;io;e0", -12.0),
            ("g1;1;io;a0", 0.0),
            ("g1;1;io;n0", 0.0),
        ] {
            let mut amp = Amp {
                input_db: 12.0,
                grid: grid.into(),
                ..Amp::default()
            };
            amp.upgrade_levels();
            assert_eq!((amp.input_db, amp.controls(0).output_db), (12.0, output));
        }
    }

    #[test]
    fn a_mix_saved_as_a_gain_plays_as_it_did() {
        let old = r#"{"amp":{"delay":{"mix":10.0},"more_delays":[{"mix":2.5},{},{}],
            "reverb":{"mix":5.0},"modulation":{"kind":"chorus","mix":9.0},
            "more_modulations":[{"kind":"detune","mix":9.0},{},{}]}}"#;
        let mut s: Settings = serde_json::from_str(old).unwrap();
        s.amp.upgrade_mix();
        let once = s.clone();
        s.amp.upgrade_mix();
        assert_eq!(s, once);
        let a = &s.amp;
        assert_eq!((a.delay.mix, a.more_delays[0].mix), (5.0, 2.0));
        assert_eq!(a.reverb.mix, 2.0);
        assert_eq!((a.modulation.mix, a.more_modulations[0].mix), (5.0, 9.0));
        // New settings are not converted.
        assert!(Settings::default().amp.mix_is_share);
    }

    #[test]
    fn round_trips_and_fills_missing_fields() {
        let mut s = Settings::default();
        s.audio.input = Some("Interface".into());
        s.audio.input_channel = 1;
        s.amp.model.crunch.gain = 7.5;
        s.amp.amp2.style = Style::Lead;
        s.amp.more_pedals[2].drive = 9.0;
        s.amp.more_delays[0].time_ms = 123.0;
        s.amp.more_reverbs[2].on = true;
        s.amp.more_modulations[1].rate_hz = 2.5;
        let json = serde_json::to_string(&s).unwrap();
        assert_eq!(serde_json::from_str::<Settings>(&json).unwrap(), s);
        let partial: Settings = serde_json::from_str(r#"{"amp":{"crunch":{"gain":3.0}}}"#).unwrap();
        assert_eq!(partial.amp.model.crunch.gain, 3.0);
        assert_eq!(partial.amp.model.chime, Knobs::noon(0.0));
        // Settings saved before newer styles or the rack existed start at noon / default rack.
        assert_eq!(partial.amp.model.lead, Knobs::noon(0.0));
        assert_eq!(partial.amp.model.boutique, Knobs::noon(0.0));
        assert_eq!(partial.amp.model.modern, Knobs::noon(0.0));
        assert!(partial.amp.model.amp_on && partial.amp.cab2);
        assert_eq!(partial.amp.amp2, AmpModel::default());
        assert_eq!(partial.amp.grid(), Grid::default());
        assert_eq!(partial.audio.buffer, DEFAULT_BUFFER);
        assert_eq!(partial.amp.input_db, DEFAULT_INPUT_DB);
    }

    #[test]
    fn a_cab_is_saved_by_name_and_keeps_defaults_for_what_is_missing() {
        let mut cab = SimCabSettings::default();
        cab.values[SimControl::Speaker as usize] = 4.0;
        cab.values[SimControl::Distance2 as usize] = 12.5;
        let json = serde_json::to_string(&cab).unwrap();
        assert!(json.contains(r#""Speaker":4.0"#), "{json}");
        assert_eq!(serde_json::from_str::<SimCabSettings>(&json).unwrap(), cab);

        let part: SimCabSettings =
            serde_json::from_str(r#"{"values":{"Mic":2.0,"New":1}}"#).unwrap();
        let mut want = SimCab::default().values;
        want[SimControl::Mic as usize] = 2.0;
        assert_eq!(part.values, want);
        // The list of the first test builds must not throw the whole settings file away.
        let list: SimCabSettings = serde_json::from_str(r#"{"values":[4.0,5.0]}"#).unwrap();
        assert_eq!(list.values, SimCab::default().values);
    }

    /// Settings saved before there were copies: the first amp's keys at the top level.
    #[test]
    fn old_settings_open_as_the_first_copy() {
        let old = r#"{"amp":{"style":"Crunch","amp_on":false,"jumped":true,"cab":false}}"#;
        let s: Settings = serde_json::from_str(old).unwrap();
        assert_eq!(s.amp.model.style, Style::Crunch);
        assert!(!s.amp.model.amp_on && s.amp.model.jumped && !s.amp.cab);
        assert_eq!(s.amp.amp2.style, Style::Clean);
        let json = serde_json::to_value(&s).unwrap();
        assert_eq!(json["amp"]["style"], "Crunch");
    }

    #[test]
    fn removing_blocks_from_the_grid_bypasses_them() {
        let mut amp = Amp::default();
        amp.pedal.on = true;
        assert!(amp.live().rig.pedals[0].on);
        assert!(amp.live().rig.cabs_on[CABS]);
        assert!(amp.live().rig.amps[0].amp_on);

        let mut grid = amp.grid();
        assert!(grid.remove(0, 0));
        assert!(grid.remove(0, 1));
        assert!(grid.remove(0, 2));
        amp.set_grid(grid);

        assert!(!amp.live().rig.pedals[0].on);
        assert!(!amp.live().rig.cabs_on[CABS]);
        assert!(!amp.live().rig.amps[0].amp_on);
        // Copies out of the grid are off too.
        assert!(!amp.live().rig.amps[1].amp_on);
        assert!(!amp.live().rig.cabs_on[CABS + 1]);
    }

    #[test]
    fn the_stereo_blocks_and_the_split_are_saved() {
        let grid = Grid::decode_wired("g1;3;io;y0,d0,r0;1-1:m0", "w1;d0:br").unwrap();
        let mut amp = Amp::default();
        amp.set_grid(grid);
        amp.splits[1].frequency = true;
        amp.splits[1].crossover_hz = 900.0;
        amp.splits[1].left_path.pan = 0.4;
        let back: Amp = serde_json::from_str(&serde_json::to_string(&amp).unwrap()).unwrap();
        assert_eq!(back.grid(), grid);
        let split = back.live().rig.splits[1];
        assert_eq!(split.mode, SplitMode::Frequency);
        assert_eq!(split.crossover_hz, 900.0);
        assert_eq!(split.left_path.pan, 0.4);
    }

    #[test]
    fn settings_saved_with_the_rack_open_as_a_grid() {
        let amp = Amp {
            rack: 0x3_0021,
            grid: String::new(),
            ..Amp::default()
        };
        let grid = amp.grid();
        assert_eq!(grid.get(0, 4), Some(BlockId::new(BlockKind::Cab, 0)));
        assert!(grid.has_input() && grid.has_output());
    }

    #[test]
    fn defaults_are_noon() {
        let c = Amp::default().controls(0);
        assert_eq!(c.archetype, Archetype::AmericanClean);
        assert_eq!(c.gain, 0.5);
        assert!(c.speaker_load);
        assert!(!c.jumped);
    }

    #[test]
    fn each_style_keeps_its_own_knobs() {
        let mut amp = Amp::default();
        assert_eq!(amp.model.crunch.output_db, 0.0);
        amp.model.style = Style::Crunch;
        amp.model.knobs_mut().gain = 8.0;
        assert_eq!(amp.controls(0).gain, 0.8);
        amp.model.style = Style::Clean;
        assert_eq!(amp.controls(0).gain, 0.5);
        assert_eq!(amp.controls(0).output_db, 0.0);
        // The second amp is its own.
        assert_eq!(amp.controls(1).gain, 0.5);
    }
}
