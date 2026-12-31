//! Presets: the whole sound as data, the same file in the app and in the plugin.
//!
//! A preset is read from a [`Host`] and written back to one, through the same bindings the
//! window uses, so the two hosts need nothing of their own. It holds the grid, every block in
//! it (its copy, its values as the binding's `0.0..=1.0` travel, an amp's style, a cabinet's IR
//! file name) and the settings that belong to no block (gate, Out filters, speaker load, path
//! levels and pans). Input is not in it: it matches the guitar and the interface, not the
//! sound. Files are JSON; `version` is 2 (in 1 a delay's or a reverb's Mix only added the effect,
//! see [`Preset::upgrade`]). A newer file opens with what this version understands:
//! a block it cannot play is a missing block in the grid, and that block and every key it does
//! not know are written back as they were.
//!
//! [`Bank`] is the unit stored on disk: [`SLOTS`] presets in one file.

use std::collections::BTreeMap;
use std::path::Path;

use amp_core::mix::mix_for_gain;
use amp_core::{Archetype, SimControl};
use serde::{Deserialize, Serialize};

use crate::grid::MAX_ROWS;
use crate::{Binding, BlockId, BlockKind, Grid, Host, PEDAL_KINDS, Scale, faces};

/// Presets in a bank.
pub const SLOTS: usize = 8;
/// Scenes in a preset.
pub const SCENES: usize = 8;
/// Banks, named A to H.
pub const BANKS: usize = 8;
const VERSION: u32 = 2;

type Extra = serde_json::Map<String, serde_json::Value>;

/// A bank's presets, in a file named after it: `bank-a.json`.
pub fn bank_file(bank: usize) -> String {
    format!("bank-{}.json", bank_name(bank).to_lowercase())
}

/// `A` for bank 0.
pub fn bank_name(bank: usize) -> String {
    char::from(b'A' + bank.min(BANKS - 1) as u8).to_string()
}

/// A block's bindings by their stored key. Keys are saved in files: never rename one.
fn bindings(kind: BlockKind) -> &'static [(&'static str, Binding)] {
    use crate::AmpControl::*;
    match kind {
        BlockKind::Overdrive => &[
            ("on", Binding::PedalOn),
            ("type", Binding::PedalType),
            ("drive", Binding::PedalDrive),
            ("tone", Binding::PedalTone),
            ("bass", Binding::PedalBass),
            ("level", Binding::PedalLevel),
        ],
        BlockKind::Amp => &[
            ("on", Binding::AmpOn),
            ("jumped", Binding::Jumped),
            ("gain", Binding::Amp(Gain)),
            ("bass", Binding::Amp(Bass)),
            ("mid", Binding::Amp(Mid)),
            ("treble", Binding::Amp(Treble)),
            ("presence", Binding::Amp(Presence)),
            ("master", Binding::Amp(Master)),
            ("resonance", Binding::Amp(Resonance)),
            ("lead_drive", Binding::Amp(LeadDrive)),
            ("lead_master", Binding::Amp(LeadMaster)),
            ("eq80", Binding::AmpEq(0)),
            ("eq240", Binding::AmpEq(1)),
            ("eq750", Binding::AmpEq(2)),
            ("eq2200", Binding::AmpEq(3)),
            ("eq6600", Binding::AmpEq(4)),
            ("bright", Binding::Bright),
            ("low_input", Binding::LowInput),
            ("vintage", Binding::Vintage),
            ("tube_rectifier", Binding::TubeRectifier),
            ("channel", Binding::Channel),
            ("ch2_clean", Binding::SecondClean),
            ("ch2_gain", Binding::Second(Gain)),
            ("ch2_bass", Binding::Second(Bass)),
            ("ch2_mid", Binding::Second(Mid)),
            ("ch2_treble", Binding::Second(Treble)),
            ("ch2_presence", Binding::Second(Presence)),
            ("ch2_master", Binding::Second(Master)),
            ("channel3", Binding::Third),
            ("ch3_gain", Binding::ThirdKnob(Gain)),
            ("ch3_master", Binding::ThirdKnob(Master)),
            ("structure", Binding::Structure),
            ("boost", Binding::Boost),
            ("output", Binding::Output),
        ],
        BlockKind::Cab => &[
            ("on", Binding::CabOn),
            ("high_pass_on", Binding::CabHighPassOn),
            ("high_pass_hz", Binding::CabHighPassHz),
            ("low_pass_on", Binding::CabLowPassOn),
            ("low_pass_hz", Binding::CabLowPassHz),
        ],
        BlockKind::Nam => &[
            ("on", Binding::NamOn),
            ("input", Binding::NamInput),
            ("output", Binding::NamOutput),
        ],
        BlockKind::SimCab => &[
            ("on", Binding::SimCabOn),
            ("box", Binding::SimCab(SimControl::Box)),
            ("volume", Binding::SimCab(SimControl::Volume)),
            ("back", Binding::SimCab(SimControl::Back)),
            ("speaker", Binding::SimCab(SimControl::Speaker)),
            ("mic", Binding::SimCab(SimControl::Mic)),
            ("distance", Binding::SimCab(SimControl::Distance)),
            ("position", Binding::SimCab(SimControl::Position)),
            ("angle", Binding::SimCab(SimControl::Angle)),
            ("mic2", Binding::SimCab(SimControl::Mic2)),
            ("distance2", Binding::SimCab(SimControl::Distance2)),
            ("position2", Binding::SimCab(SimControl::Position2)),
            ("angle2", Binding::SimCab(SimControl::Angle2)),
            ("blend", Binding::SimCab(SimControl::Blend)),
            ("drive_on", Binding::SimCab(SimControl::DriveOn)),
            ("drive", Binding::SimCab(SimControl::Drive)),
            ("body_on", Binding::SimCab(SimControl::BodyOn)),
            ("wood", Binding::SimCab(SimControl::Wood)),
            ("floor", Binding::SimCab(SimControl::Floor)),
            ("pan", Binding::SimCab(SimControl::Pan)),
            ("pan2", Binding::SimCab(SimControl::Pan2)),
            ("high_pass_on", Binding::SimCabHighPassOn),
            ("high_pass_hz", Binding::SimCabHighPassHz),
            ("low_pass_on", Binding::SimCabLowPassOn),
            ("low_pass_hz", Binding::SimCabLowPassHz),
        ],
        BlockKind::Delay => &[
            ("on", Binding::DelayOn),
            ("kind", Binding::DelayKind),
            ("time", Binding::DelayTime),
            ("feedback", Binding::DelayFeedback),
            ("tone", Binding::DelayTone),
            ("mix", Binding::DelayMix),
        ],
        BlockKind::Reverb => &[
            ("on", Binding::ReverbOn),
            ("type", Binding::ReverbType),
            ("decay", Binding::ReverbDecay),
            ("tone", Binding::ReverbTone),
            ("mix", Binding::ReverbMix),
        ],
        BlockKind::Tone => &[
            ("on", Binding::ToneOn),
            ("bass", Binding::ToneBass),
            ("mid", Binding::ToneMid),
            ("treble", Binding::ToneTreble),
            ("level", Binding::ToneLevel),
        ],
        BlockKind::FiveBand => &[
            ("on", Binding::FiveBandOn),
            ("band0", Binding::FiveBand(0)),
            ("band1", Binding::FiveBand(1)),
            ("band2", Binding::FiveBand(2)),
            ("band3", Binding::FiveBand(3)),
            ("band4", Binding::FiveBand(4)),
            ("level", Binding::FiveBandLevel),
        ],
        BlockKind::Eq => &[
            ("on", Binding::EqOn),
            ("band0", Binding::EqBand(0)),
            ("band1", Binding::EqBand(1)),
            ("band2", Binding::EqBand(2)),
            ("band3", Binding::EqBand(3)),
            ("band4", Binding::EqBand(4)),
            ("band5", Binding::EqBand(5)),
            ("band6", Binding::EqBand(6)),
            ("level", Binding::EqLevel),
        ],
        BlockKind::Split => &[
            ("mode", Binding::SplitMode),
            ("crossover", Binding::SplitCrossover),
            ("left", Binding::SplitLeft),
            ("right", Binding::SplitRight),
            ("left_path_level", Binding::SplitLeftPathLevel),
            ("left_path_pan", Binding::SplitLeftPathPan),
        ],
        BlockKind::Modulation => &[
            ("on", Binding::ModOn),
            ("kind", Binding::ModKind),
            ("rate", Binding::ModRate),
            ("depth", Binding::ModDepth),
            ("tone", Binding::ModTone),
            ("mix", Binding::ModMix),
            ("switch", Binding::ModSwitch),
            ("volume", Binding::ModVolume),
        ],
    }
}

/// Every binding a preset holds, once.
pub fn all_bindings() -> impl Iterator<Item = Binding> {
    let blocks = BlockKind::ALL
        .into_iter()
        .flat_map(bindings)
        .map(|(_, b)| *b);
    blocks.chain(globals().into_iter().map(|(_, b)| b))
}

/// The pedal's type is saved as its position / 3, from when there were four: files keep their
/// pedal as the list grows (a later type is above 1).
fn pedal_type_scale() -> f32 {
    (PEDAL_KINDS.len() - 1) as f32 / 3.0
}

fn to_file(b: Binding, travel: f32) -> f32 {
    match b {
        Binding::PedalType => travel * pedal_type_scale(),
        // By number, so that a longer list keeps what is saved.
        Binding::SimCab(c) if c.names().is_some() => b.scale().plain(travel),
        _ => travel,
    }
}

fn from_file(b: Binding, value: f32) -> f32 {
    match b {
        Binding::PedalType => value / pedal_type_scale(),
        Binding::SimCab(c) if c.names().is_some() => b.scale().travel(value),
        _ => value,
    }
}

/// The key and binding that say which pedal a block is, if its types are separate pedals.
fn type_binding(kind: BlockKind) -> Option<(&'static str, Binding)> {
    match kind {
        BlockKind::Overdrive => Some(("type", Binding::PedalType)),
        BlockKind::Modulation => Some(("kind", Binding::ModKind)),
        _ => None,
    }
}

fn pedal_at(kind: BlockKind, b: Binding, travel: f32) -> &'static str {
    faces::pedal_name(kind, b.scale().plain(travel) as usize)
}

/// The bindings that belong to no block.
fn globals() -> Vec<(String, Binding)> {
    let mut all: Vec<(String, Binding)> = [
        ("gate_on", Binding::GateOn),
        ("gate_threshold", Binding::GateThreshold),
        ("gate_release", Binding::GateRelease),
        ("high_pass_on", Binding::HighPassOn),
        ("high_pass_hz", Binding::HighPassHz),
        ("low_pass_on", Binding::LowPassOn),
        ("low_pass_hz", Binding::LowPassHz),
        ("speaker_load", Binding::SpeakerLoad),
        ("out_eq_on", Binding::OutEqOn),
        ("out_eq_level", Binding::OutEqLevel),
    ]
    .map(|(k, b)| (k.to_string(), b))
    .into();
    for band in 0..amp_core::eq::BANDS as u8 {
        all.push((format!("out_eq_band{band}"), Binding::OutEqBand(band)));
    }
    for row in 0..MAX_ROWS as u8 {
        all.push((format!("path{row}_level"), Binding::PathLevel(row)));
        all.push((format!("path{row}_pan"), Binding::PathPan(row)));
    }
    all
}

fn kind_name(kind: BlockKind) -> &'static str {
    match kind {
        BlockKind::Overdrive => "overdrive",
        BlockKind::Amp => "amp",
        BlockKind::Cab => "cab",
        BlockKind::SimCab => "sim_cab",
        BlockKind::Nam => "nam",
        BlockKind::Delay => "delay",
        BlockKind::Reverb => "reverb",
        BlockKind::Modulation => "modulation",
        BlockKind::Eq => "eq",
        BlockKind::Tone => "tone",
        BlockKind::FiveBand => "five_band",
        BlockKind::Split => "split",
    }
}

/// The grid as a preset holds it. A preset says why a block is missing in the block's own
/// state, so it goes without [`Grid::encode`]'s mark: the version that has the block plays it.
fn grid_text(grid: &Grid) -> String {
    grid.encode().replace('?', "")
}

/// Archetypes are stored by these names: never rename one.
fn archetype_name(a: Archetype) -> &'static str {
    match a {
        Archetype::BritishChime => "british_chime",
        Archetype::AmericanClean => "american_clean",
        Archetype::BritishCrunch => "british_crunch",
        Archetype::BritishLead => "british_lead",
        Archetype::BoutiqueCrunch => "boutique_crunch",
        Archetype::ModernHighGain => "modern_high_gain",
        Archetype::AmericanLead => "american_lead",
        Archetype::BoutiqueLead => "boutique_lead",
        Archetype::CaliforniaLead => "california_lead",
        Archetype::RectifiedLead => "rectified_lead",
        Archetype::BavarianLead => "bavarian_lead",
    }
}

/// Marks the style of an amp on its second channel, where the amp was released before the
/// channel: a version without it shows the block as missing, instead of playing the wrong channel.
const SECOND_CHANNEL: &str = "/2";

fn style_name(a: Archetype, second: bool) -> String {
    let newer = second
        && matches!(
            a,
            Archetype::BritishChime
                | Archetype::BritishCrunch
                | Archetype::ModernHighGain
                | Archetype::AmericanLead
                | Archetype::BoutiqueLead
        );
    let mark = if newer { SECOND_CHANNEL } else { "" };
    format!("{}{mark}", archetype_name(a))
}

fn archetype_of(style: &str) -> Option<Archetype> {
    let name = style.strip_suffix(SECOND_CHANNEL).unwrap_or(style);
    Archetype::ALL
        .into_iter()
        .find(|a| archetype_name(*a) == name)
}

/// One block's part of a preset.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BlockState {
    pub block: String,
    pub copy: u8,
    /// An amp's style.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<String>,
    /// An IR block's file name, or a NAM block's; empty for none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ir: Option<String>,
    #[serde(default)]
    pub values: BTreeMap<String, f32>,
    /// What a newer version wrote and this one does not know, kept for it.
    #[serde(flatten)]
    extra: Extra,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Preset {
    pub version: u32,
    pub name: String,
    /// [`Grid::encode`].
    pub grid: String,
    /// [`Grid::encode_wiring`]; files from before blocks could be stereo have none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub wiring: String,
    #[serde(default)]
    pub blocks: Vec<BlockState>,
    #[serde(default)]
    pub globals: BTreeMap<String, f32>,
    /// Scenes 2 to 8 by their index (1 to 7); scene 1 is `blocks` and `globals`. Files written
    /// before scenes have none.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub scenes: BTreeMap<u8, Snapshot>,
    /// What a newer version wrote and this one does not know, kept for it.
    #[serde(flatten)]
    extra: Extra,
}

/// A sound without the chain: what a scene holds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    #[serde(default)]
    pub blocks: Vec<BlockState>,
    #[serde(default)]
    pub globals: BTreeMap<String, f32>,
    /// What a newer version wrote and this one does not know, kept for it.
    #[serde(flatten)]
    extra: Extra,
}

/// Values closer than this are the same knob position (a host may round what it is given).
const NEAR: f32 = 0.005;

/// A key only one of them has is another version's, and says nothing about the sound here.
fn near(a: &BTreeMap<String, f32>, b: &BTreeMap<String, f32>) -> bool {
    a.iter()
        .all(|(k, v)| b.get(k).is_none_or(|w| (v - w).abs() < NEAR))
}

/// Carry over to `live`, a sound just read from the host, what `old` has and the host cannot
/// tell: the blocks missing in `grid` and the keys of a newer version.
fn keep_unknown(live: &mut Snapshot, old: Snapshot, grid: &Grid) {
    for o in old.blocks {
        if grid.is_missing(o.id()) {
            live.blocks.push(o);
        } else if let Some(b) = live.blocks.iter_mut().find(|b| {
            (&b.block, b.copy, &b.style, b.pedal()) == (&o.block, o.copy, &o.style, o.pedal())
        }) {
            b.extra = o.extra;
            for (key, value) in o.values {
                b.values.entry(key).or_insert(value);
            }
        }
    }
    for (key, value) in old.globals {
        live.globals.entry(key).or_insert(value);
    }
    live.extra = old.extra;
}

/// Add the blocks of `live` that `into` lacks, or has as another pedal; with `with_ir`, also bring their files.
fn adopt(into: &mut Vec<BlockState>, live: &[BlockState], with_ir: bool) {
    for l in live {
        match into
            .iter_mut()
            .find(|b| b.block == l.block && b.copy == l.copy)
        {
            // Another pedal in its place belongs to the chain too.
            Some(b) if b.pedal() != l.pedal() => b.values = l.values.clone(),
            Some(b) if with_ir => b.ir = l.ir.clone(),
            Some(_) => {}
            None => {
                let mut b = l.clone();
                if !with_ir {
                    b.ir = None;
                }
                into.push(b);
            }
        }
    }
}

impl BlockState {
    fn kind(&self) -> Option<BlockKind> {
        BlockKind::ALL
            .into_iter()
            .find(|k| kind_name(*k) == self.block)
    }

    /// The block it is, if this version knows its kind.
    fn id(&self) -> Option<BlockId> {
        Some(BlockId::new(self.kind()?, self.copy))
    }

    /// Whether this version has the block, its style and its type. A list of types grows past
    /// the end of the saved travel (see [`to_file`]), so a newer type is above 1.
    fn playable(&self) -> bool {
        let Some(kind) = self.kind() else {
            return false;
        };
        let style = self.style.as_deref();
        self.copy < kind.copies()
            && style.is_none_or(|s| archetype_of(s).is_some())
            && bindings(kind).iter().all(|(key, b)| {
                !matches!(b.scale(), Scale::Steps(_))
                    || self
                        .values
                        .get(*key)
                        .is_none_or(|v| from_file(*b, *v) < 1.0 + NEAR)
            })
    }

    /// The pedal it is, as the player sees it; `None` for a block whose types are one pedal.
    fn pedal(&self) -> Option<&'static str> {
        let (key, b) = type_binding(self.kind()?)?;
        let travel = self.values.get(key).map_or(0.0, |v| from_file(b, *v));
        Some(pedal_at(self.kind()?, b, travel))
    }

    /// The values, with the default of each control newer than the file.
    fn all_values(&self) -> BTreeMap<String, f32> {
        let mut all = self.values.clone();
        for (key, b) in self.kind().map(bindings).unwrap_or_default() {
            all.entry(key.to_string())
                .or_insert_with(|| to_file(*b, b.default_travel()));
        }
        all
    }
}

impl Snapshot {
    /// The same sound, give or take what a host rounds.
    pub fn same(&self, other: &Self) -> bool {
        self.blocks.len() == other.blocks.len()
            && self.blocks.iter().all(|a| {
                other.blocks.iter().any(|b| {
                    (&a.block, a.copy, &a.style, &a.ir) == (&b.block, b.copy, &b.style, &b.ir)
                        && near(&a.all_values(), &b.all_values())
                })
            })
            && near(&self.globals, &other.globals)
    }

    /// The values of the blocks in the host's grid. The IR and NAM files only when `with_ir`:
    /// a scene does not change them.
    pub fn capture(host: &mut dyn Host, with_ir: bool) -> Self {
        let grid = host.grid();
        let mut blocks = Vec::new();
        for kind in BlockKind::ALL {
            for copy in 0..kind.copies() {
                if !grid.contains(BlockId::new(kind, copy)) {
                    continue;
                }
                host.select(BlockId::new(kind, copy));
                blocks.push(BlockState {
                    block: kind_name(kind).into(),
                    copy,
                    style: (kind == BlockKind::Amp)
                        .then(|| style_name(host.archetype(), host.value(Binding::Channel) > 0.5)),
                    ir: (with_ir && matches!(kind, BlockKind::Cab | BlockKind::Nam))
                        .then(|| host.file(kind)),
                    values: bindings(kind)
                        .iter()
                        .map(|(key, b)| (key.to_string(), to_file(*b, host.value(*b))))
                        .collect(),
                    extra: Extra::new(),
                });
            }
        }
        let globals = globals()
            .into_iter()
            .map(|(key, b)| (key, host.value(b)))
            .collect();
        Self {
            blocks,
            globals,
            extra: Extra::new(),
        }
    }

    /// A block's control the file does not hold goes to its default; anything else it does not
    /// hold, or this version does not know, stays as it is. Values are clamped to `0.0..=1.0`.
    pub fn apply(&self, host: &mut dyn Host) {
        self.write(host, false);
    }

    /// With `keep_pedals`, a block that is now another pedal only takes its on and off.
    fn write(&self, host: &mut dyn Host, keep_pedals: bool) {
        let grid = host.grid();
        for state in &self.blocks {
            let Some(kind) = state.kind() else {
                continue;
            };
            if state.copy >= kind.copies() || grid.is_missing(state.id()) {
                continue;
            }
            host.select(BlockId::new(kind, state.copy));
            // The style first: an amp's knobs belong to the chosen style.
            if let Some(a) = state.style.as_deref().and_then(archetype_of) {
                host.set_archetype(a);
            }
            if let Some(ir) = state.ir.as_ref().filter(|n| is_file_name(n)) {
                host.select_file(kind, ir);
            }
            let mut values = state.all_values();
            let now = type_binding(kind).map(|(_, b)| pedal_at(kind, b, host.value(b)));
            if keep_pedals && now != state.pedal() {
                values.retain(|k, _| k == "on");
            }
            for (key, b) in bindings(kind) {
                if let Some(value) = values.get(*key) {
                    set(host, *b, from_file(*b, *value));
                }
            }
        }
        // A file from before a control existed has the control at its default (the equalizer
        // flat and off), not at whatever the last preset left.
        for (key, b) in globals() {
            let value = self.globals.get(&key).copied();
            set(host, b, value.unwrap_or_else(|| b.default_travel()));
        }
    }
}

impl Preset {
    /// In and Out with nothing between them, and every setting that belongs to no block at its
    /// default.
    pub fn empty(name: &str) -> Self {
        let chain = Grid::empty(1);
        Self {
            version: VERSION,
            name: name.to_string(),
            grid: grid_text(&chain),
            wiring: chain.encode_wiring(),
            blocks: Vec::new(),
            globals: globals()
                .into_iter()
                .map(|(key, b)| (key, b.default_travel()))
                .collect(),
            scenes: BTreeMap::new(),
            extra: Extra::new(),
        }
    }

    /// The host's current sound, as scene 1.
    pub fn capture(host: &mut dyn Host, name: &str) -> Self {
        let chain = host.grid();
        let Snapshot {
            blocks,
            globals,
            extra,
        } = Snapshot::capture(host, true);
        Self {
            version: VERSION,
            name: name.to_string(),
            grid: grid_text(&chain),
            wiring: chain.encode_wiring(),
            blocks,
            globals,
            scenes: BTreeMap::new(),
            extra,
        }
    }

    /// From version 1, where Mix was the gain of the effect over a whole dry signal (squared on
    /// the reverb) and only the detune read a modulation's: the same sound with Mix as a share.
    pub fn upgrade(&mut self) {
        if self.version >= 2 {
            return;
        }
        self.version = 2;
        let detune = amp_core::ModulationKind::Detune.display_name();
        let scenes = self.scenes.values_mut().flat_map(|s| &mut s.blocks);
        for b in self.blocks.iter_mut().chain(scenes) {
            let (kind, pedal) = (b.kind(), b.pedal());
            let Some(mix) = b.values.get_mut("mix") else {
                continue;
            };
            match kind {
                Some(BlockKind::Delay) => *mix = mix_for_gain(*mix),
                Some(BlockKind::Reverb) => *mix = mix_for_gain(*mix * *mix),
                Some(BlockKind::Modulation) if pedal != Some(detune) => *mix = 0.5,
                _ => {}
            }
        }
    }

    /// The IR and NAM files it plays, with the kind of their blocks.
    pub fn files(&self) -> Vec<(BlockKind, String)> {
        let file = |b: &BlockState| Some((b.id()?.kind, b.ir.clone()?));
        let files = self.blocks.iter().filter_map(file);
        files.filter(|(_, name)| !name.is_empty()).collect()
    }

    /// The grid, with every block this version cannot play as missing: also one that only a
    /// scene sets to an unknown style or type, so that no scene is lost. `None` if unreadable.
    pub fn chain(&self) -> Option<Grid> {
        let mut grid = Grid::decode_wired(&self.grid, &self.wiring)?;
        let scenes = self.scenes.values().flat_map(|s| &s.blocks);
        for b in self.blocks.iter().chain(scenes) {
            if let Some(id) = b.id().filter(|_| !b.playable()) {
                grid.set_missing(id);
            }
        }
        Some(grid)
    }

    /// Set the host to this preset: the chain and scene 1. An unreadable grid is skipped, so
    /// nothing the file says can break the grid's rules.
    pub fn apply(&self, host: &mut dyn Host) {
        if let Some(grid) = self.chain() {
            host.set_grid(grid);
        }
        self.base().apply(host);
    }

    fn base(&self) -> Snapshot {
        Snapshot {
            blocks: self.blocks.clone(),
            globals: self.globals.clone(),
            extra: Extra::new(),
        }
    }

    /// Whether scene `n` (0 for the first) holds a sound. The first always does.
    pub fn has_scene(&self, n: usize) -> bool {
        n == 0 || self.scenes.contains_key(&(n as u8))
    }

    /// Recall scene `n`: its values on the chain as it is now (no chain, no IR, no other pedal).
    pub fn apply_scene(&self, n: usize, host: &mut dyn Host) {
        if n == 0 {
            let mut base = self.base();
            for b in &mut base.blocks {
                b.ir = None;
            }
            base.write(host, true);
        } else if let Some(scene) = self.scenes.get(&(n as u8)) {
            scene.write(host, true);
        }
    }

    /// The same preset: chain, cabinets, every scene.
    pub fn same(&self, other: &Self) -> bool {
        self.name == other.name
            && self.grid == other.grid
            && self.full_wiring() == other.full_wiring()
            && self.base().same(&other.base())
            && self.scenes.len() == other.scenes.len()
            && self
                .scenes
                .iter()
                .all(|(n, s)| other.scenes.get(n).is_some_and(|o| s.same(o)))
    }

    /// The wiring with what a file from before it means spelled out.
    fn full_wiring(&self) -> Option<String> {
        self.chain().map(|g| g.encode_wiring())
    }

    /// Write the host's sound (`live`, with its `grid`) into scene `n`. The chain and the
    /// cabinets belong to the whole preset: a block or an IR changed while in scene `n` reaches
    /// every scene.
    pub fn track(&mut self, n: usize, live: &Snapshot, grid: &Grid) {
        if let Some(old) = self.chain() {
            // Each branch's level and pan follow it to its new row in every scene.
            let from = grid.rows_from(&old);
            let scenes = self.scenes.values_mut().map(|s| &mut s.globals);
            for globals in scenes.chain([&mut self.globals]) {
                move_paths(globals, &from);
            }
        }
        self.grid = grid_text(grid);
        self.wiring = grid.encode_wiring();
        // A missing block taken out of the chain leaves every scene.
        let scenes = self.scenes.values_mut().map(|s| &mut s.blocks);
        for blocks in scenes.chain([&mut self.blocks]) {
            blocks.retain(|b| b.playable() || grid.is_missing(b.id()));
        }
        let mut now = live.clone();
        if n == 0 {
            keep_unknown(&mut now, self.base(), grid);
            self.blocks = now.blocks;
            self.globals = now.globals;
        } else if n < SCENES {
            let old = self.scenes.remove(&(n as u8));
            keep_unknown(&mut now, old.unwrap_or_else(|| self.base()), grid);
            for b in &mut now.blocks {
                b.ir = None;
            }
            self.scenes.insert(n as u8, now);
            adopt(&mut self.blocks, &live.blocks, true);
        }
        for scene in self.scenes.values_mut() {
            adopt(&mut scene.blocks, &live.blocks, false);
        }
    }

    /// Scene `n`'s sound without cabinets, if it has one: the blocks that play, as
    /// [`Snapshot::capture`] reads them back.
    pub fn scene_snapshot(&self, n: usize) -> Option<Snapshot> {
        let mut sound = if n == 0 {
            self.base()
        } else {
            self.scenes.get(&(n as u8)).cloned()?
        };
        let grid = self.chain();
        sound
            .blocks
            .retain(|b| grid.is_none_or(|g| b.id().is_some_and(|id| g.contains(id))));
        for b in &mut sound.blocks {
            b.ir = None;
        }
        Some(sound)
    }

    /// Empty scene `n`; the first cannot be emptied.
    pub fn clear_scene(&mut self, n: usize) {
        self.scenes.remove(&(n as u8));
    }
}

/// Give each row the level and pan of the row it was; a new one is left to the defaults.
fn move_paths(globals: &mut BTreeMap<String, f32>, from: &[Option<usize>; MAX_ROWS]) {
    for what in ["level", "pan"] {
        let key = |row: usize| format!("path{row}_{what}");
        let was: Vec<_> = (0..MAX_ROWS).map(|r| globals.remove(&key(r))).collect();
        for (row, from) in from.iter().enumerate() {
            if let Some(value) = from.and_then(|r| was[r]) {
                globals.insert(key(row), value);
            }
        }
    }
}

fn is_file_name(name: &str) -> bool {
    use std::path::{Component, Path};
    // Presets travel between systems: judge the name by every system's separators.
    let plain = |name: &str| {
        let mut parts = Path::new(name).components();
        !name.contains(['/', '\\', ':'])
            && matches!(
                (parts.next(), parts.next()),
                (Some(Component::Normal(_)), None)
            )
    };
    // A capture may be in a folder of the NAM folder.
    let (folder, file) = name.split_once('/').unwrap_or((name, name));
    name.is_empty() || (plain(folder) && plain(file))
}

fn set(host: &mut dyn Host, binding: Binding, value: f32) {
    if value.is_finite() {
        host.begin(binding);
        host.set(binding, value.clamp(0.0, 1.0));
        host.end(binding);
    }
}

/// [`SLOTS`] presets, `None` for an empty slot.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Bank {
    pub slots: Vec<Option<Preset>>,
    /// What a newer version wrote and this one does not know, kept for it.
    #[serde(flatten)]
    extra: Extra,
}

impl Bank {
    /// The bank in `dir` as it is, `None` if there is no file.
    pub fn read(dir: &Path, bank: usize) -> std::io::Result<Option<Self>> {
        match std::fs::read_to_string(dir.join(bank_file(bank))) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            text => Ok(Some(serde_json::from_str(&text?)?)),
        }
    }

    /// The bank in `dir`, empty if there is none. A file that does not read (damaged, or from a
    /// newer version) is moved aside to `bank-x.json.bad` instead of being overwritten by the
    /// next save. Slots a newer version added are kept.
    pub fn load(dir: &Path, bank: usize) -> Self {
        let path = dir.join(bank_file(bank));
        let mut b = match std::fs::read_to_string(&path) {
            Err(_) => Bank::default(),
            Ok(text) => serde_json::from_str(&text).unwrap_or_else(|_| {
                let _ = std::fs::rename(&path, path.with_extension("json.bad"));
                Bank::default()
            }),
        };
        if b.slots.len() < SLOTS {
            b.slots.resize(SLOTS, None);
        }
        b.slots.iter_mut().flatten().for_each(Preset::upgrade);
        b
    }

    /// Writes `preset` (or an empty slot) in `slot` of the bank as it is on disk now, so that a
    /// bank saved by another instance in the meantime keeps its other slots.
    pub fn set_slot(
        dir: &Path,
        bank: usize,
        slot: usize,
        preset: Option<Preset>,
    ) -> std::io::Result<Self> {
        let mut b = Self::load(dir, bank);
        b.slots[slot] = preset;
        b.save(dir, bank)?;
        Ok(b)
    }

    /// Writes the bank through a temporary file, so a crash never leaves half a bank.
    pub fn save(&self, dir: &Path, bank: usize) -> std::io::Result<()> {
        std::fs::create_dir_all(dir)?;
        let json = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        let path = dir.join(bank_file(bank));
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, json)?;
        std::fs::rename(tmp, path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AmpControl, Binding, Spot};
    use std::collections::HashMap;

    #[test]
    fn a_version_1_mix_plays_as_it_did() {
        let text = r#"{"version":1,"name":"x","grid":"g1;4;io;d0,r0,m0,m1",
            "blocks":[{"block":"delay","copy":0,"values":{"mix":1.0}},
                {"block":"reverb","copy":0,"values":{"mix":0.5}},
                {"block":"modulation","copy":0,"values":{"kind":0.0,"mix":0.9}},
                {"block":"modulation","copy":1,"values":{"kind":0.5,"mix":0.9}}],
            "scenes":{"1":{"blocks":[{"block":"delay","copy":0,"values":{"mix":0.25}}]}}}"#;
        let mut p: Preset = serde_json::from_str(text).unwrap();
        p.upgrade();
        let once = p.clone();
        p.upgrade();
        assert_eq!(p, once);
        let mixes: Vec<f32> = p.blocks.iter().map(|b| b.values["mix"]).collect();
        assert_eq!(mixes, [0.5, 0.2, 0.5, 0.9]);
        assert_eq!(p.scenes[&1].blocks[0].values["mix"], 0.2);
        assert_eq!(p.version, VERSION);
    }

    #[test]
    fn an_old_file_takes_the_default_of_a_newer_control() {
        let mut host = Mock::default();
        host.set(Binding::PedalBass, 0.9);
        let state = BlockState {
            block: "overdrive".into(),
            copy: 0,
            style: None,
            ir: None,
            values: [("drive".to_string(), 0.7)].into(),
            extra: Extra::new(),
        };
        let old = Snapshot {
            blocks: vec![state],
            globals: BTreeMap::new(),
            extra: Extra::new(),
        };
        old.apply(&mut host);
        assert_eq!(host.value(Binding::PedalDrive), 0.7);
        assert_eq!(host.value(Binding::PedalBass), 0.5);
        // Loaded, it does not read as edited.
        let now = Snapshot {
            blocks: vec![BlockState {
                values: old.blocks[0].all_values(),
                ..old.blocks[0].clone()
            }],
            globals: BTreeMap::new(),
            extra: Extra::new(),
        };
        assert!(now.same(&old) && old.same(&now));
    }

    #[test]
    fn a_file_from_before_the_equalizer_and_the_cab_filters_has_them_off() {
        let mut host = Mock::default();
        host.set(Binding::OutEqOn, 1.0);
        host.set(Binding::OutEqBand(3), 1.0);
        host.set(Binding::OutEqLevel, 1.0);
        host.select(BlockId::new(BlockKind::Cab, 1));
        host.set(Binding::CabHighPassOn, 1.0);
        let old = Snapshot {
            blocks: vec![BlockState {
                block: "cab".into(),
                copy: 1,
                style: None,
                ir: None,
                values: [("on".to_string(), 1.0)].into(),
                extra: Extra::new(),
            }],
            globals: [("high_pass_hz".to_string(), 0.4)].into(),
            extra: Extra::new(),
        };
        old.apply(&mut host);
        assert_eq!(host.value(Binding::OutEqOn), 0.0);
        assert_eq!(host.value(Binding::OutEqBand(3)), 0.5);
        assert_eq!(host.value(Binding::OutEqLevel), 0.5);
        assert_eq!(host.value(Binding::CabHighPassOn), 0.0);
        assert_eq!(host.value(Binding::HighPassHz), 0.4);
        // The old keys keep their names.
        assert!(
            globals()
                .iter()
                .any(|(k, b)| k == "low_pass_hz" && *b == Binding::LowPassHz)
        );
    }

    #[test]
    fn an_empty_preset_leaves_only_in_and_out() {
        let mut host = Mock::default();
        host.set(Binding::OutEqOn, 1.0);
        let new = Preset::empty("New");
        new.apply(&mut host);
        assert_eq!(host.grid().encode(), "g1;1;io;-");
        assert_eq!(host.value(Binding::OutEqOn), 0.0);
        // Loaded, it does not read as edited.
        assert!(Preset::capture(&mut host, "New").same(&new));
    }

    #[test]
    fn a_preset_keeps_its_pedal_as_the_list_grows() {
        let scale = Binding::PedalType.scale();
        for i in 0..PEDAL_KINDS.len() {
            let mut host = Mock::default();
            host.select(BlockId::new(BlockKind::Overdrive, 0));
            host.set(Binding::PedalType, scale.travel(i as f32));
            let mut saved = Snapshot::capture(&mut host, false);
            let state = saved
                .blocks
                .iter_mut()
                .find(|b| b.block == "overdrive")
                .unwrap();
            // What 0.4.0-beta.1 and beta.2 wrote for their four pedals.
            assert!((state.values["type"] - i as f32 / 3.0).abs() < 1e-5);
            host.set(Binding::PedalType, 0.0);
            saved.apply(&mut host);
            assert_eq!(scale.plain(host.value(Binding::PedalType)), i as f32);
        }
    }

    #[test]
    fn a_scene_does_not_turn_a_pedal_into_another() {
        let scale = Binding::PedalType.scale();
        let mut host = Mock::default();
        let block = BlockId::new(BlockKind::Overdrive, 0);
        host.select(block);
        let put = |host: &mut Mock, kind: f32, drive: f32| {
            host.set(Binding::PedalType, scale.travel(kind));
            host.set(Binding::PedalDrive, drive);
        };
        // Scene 2 on Super Drive, scene 1 on Scream 808: one pedal, so the type is a setting.
        put(&mut host, 1.0, 0.8);
        host.set(Binding::PedalOn, 1.0);
        let mut preset = Preset::capture(&mut host, "x");
        preset.scenes.insert(1, preset.base());
        put(&mut host, 0.0, 0.2);
        preset.apply_scene(1, &mut host);
        assert_eq!(scale.plain(host.value(Binding::PedalType)), 1.0);
        // Swapped for Gold Horse: the scene only turns it on.
        put(&mut host, 2.0, 0.2);
        host.set(Binding::PedalOn, 0.0);
        preset.apply_scene(1, &mut host);
        assert_eq!(scale.plain(host.value(Binding::PedalType)), 2.0);
        assert_eq!(host.value(Binding::PedalDrive), 0.2);
        assert_eq!(host.value(Binding::PedalOn), 1.0);
        // Tracked, the swap reaches the other scenes.
        let live = Snapshot::capture(&mut host, false);
        preset.track(0, &live, &host.grid());
        assert_eq!(preset.scenes[&1].blocks[0].pedal(), Some("Gold Horse"));
        // The whole preset does bring its pedal back.
        put(&mut host, 0.0, 0.5);
        preset.apply(&mut host);
        assert_eq!(scale.plain(host.value(Binding::PedalType)), 2.0);
    }

    /// A host over a map, with one value per binding, copy and kind.
    #[derive(Default)]
    struct Mock {
        values: HashMap<(BlockKind, u8, Binding), f32>,
        selected: HashMap<BlockKind, u8>,
        styles: HashMap<u8, Archetype>,
        irs: HashMap<u8, String>,
        grid: Grid,
        log: Vec<&'static str>,
    }

    impl Mock {
        fn kind_of(b: Binding) -> BlockKind {
            BlockKind::ALL
                .into_iter()
                .find(|k| bindings(*k).iter().any(|(_, x)| *x == b))
                // Globals: one slot, copy 0 of the amp.
                .unwrap_or(BlockKind::Amp)
        }
        fn key(&self, b: Binding) -> (BlockKind, u8, Binding) {
            let kind = Self::kind_of(b);
            let copy = if globals().iter().any(|(_, x)| *x == b) {
                0
            } else {
                self.selected.get(&kind).copied().unwrap_or(0)
            };
            (kind, copy, b)
        }
    }

    impl Host for Mock {
        fn value(&self, b: Binding) -> f32 {
            self.values.get(&self.key(b)).copied().unwrap_or(0.0)
        }
        fn default_value(&self, _: Binding) -> f32 {
            0.0
        }
        fn begin(&mut self, _: Binding) {}
        fn set(&mut self, b: Binding, v: f32) {
            let k = self.key(b);
            self.values.insert(k, v);
        }
        fn end(&mut self, _: Binding) {}
        fn select(&mut self, block: BlockId) {
            self.selected.insert(block.kind, block.copy);
        }
        fn archetype(&self) -> Archetype {
            self.styles
                .get(&self.selected.get(&BlockKind::Amp).copied().unwrap_or(0))
                .copied()
                .unwrap_or_default()
        }
        fn set_archetype(&mut self, a: Archetype) {
            self.log.push("style");
            let c = self.selected.get(&BlockKind::Amp).copied().unwrap_or(0);
            self.styles.insert(c, a);
        }
        fn grid(&self) -> Grid {
            self.grid
        }
        fn set_grid(&mut self, grid: Grid) {
            self.grid = grid;
        }
        fn files(&self, _: BlockKind) -> &[String] {
            &[]
        }
        fn file(&self, _: BlockKind) -> String {
            let c = self.selected.get(&BlockKind::Cab).copied().unwrap_or(0);
            self.irs.get(&c).cloned().unwrap_or_default()
        }
        fn select_file(&mut self, _: BlockKind, name: &str) {
            let c = self.selected.get(&BlockKind::Cab).copied().unwrap_or(0);
            self.irs.insert(c, name.to_string());
        }
        fn rescan_files(&mut self, _: BlockKind) {}
        fn open_folder(&self, _: BlockKind) {}
        fn file_status(&self, _: BlockKind) -> String {
            String::new()
        }
    }

    fn sample() -> Mock {
        let mut m = Mock::default();
        m.styles.insert(0, Archetype::BritishLead);
        m.irs.insert(0, "cab.wav".into());
        m.selected.insert(BlockKind::Amp, 0);
        m.selected.insert(BlockKind::Cab, 0);
        assert!(m.grid.place(BlockId::new(BlockKind::Cab, 0), 0, 3));
        m.values
            .insert((BlockKind::Amp, 0, Binding::Amp(AmpControl::Gain)), 0.8);
        m.values.insert((BlockKind::Amp, 0, Binding::Output), 0.25);
        m.values.insert((BlockKind::Amp, 0, Binding::GateOn), 1.0);
        m
    }

    #[test]
    fn a_preset_brings_the_sound_back() {
        let mut a = sample();
        let preset = Preset::capture(&mut a, "Lead");
        let json = serde_json::to_string(&preset).unwrap();
        let back: Preset = serde_json::from_str(&json).unwrap();
        let mut b = Mock::default();
        back.apply(&mut b);
        assert_eq!(b.grid, a.grid);
        assert_eq!(b.styles[&0], Archetype::BritishLead);
        assert_eq!(b.irs[&0], "cab.wav");
        assert_eq!(
            b.values[&(BlockKind::Amp, 0, Binding::Amp(AmpControl::Gain))],
            0.8
        );
        assert_eq!(b.values[&(BlockKind::Amp, 0, Binding::Output)], 0.25);
        assert_eq!(b.values[&(BlockKind::Amp, 0, Binding::GateOn)], 1.0);
        assert_eq!(Preset::capture(&mut b, "Lead"), preset);
    }

    /// An older version looks a style up by its whole name: it must not find an amp it would play
    /// on the wrong channel.
    #[test]
    fn an_added_channel_is_marked_in_the_style() {
        let mut m = sample();
        m.styles.insert(0, Archetype::BoutiqueLead);
        let style = |m: &mut Mock| {
            let blocks = Snapshot::capture(m, true).blocks;
            blocks.into_iter().find_map(|b| b.style).unwrap()
        };
        assert_eq!(style(&mut m), "boutique_lead");
        m.values.insert((BlockKind::Amp, 0, Binding::Channel), 1.0);
        assert_eq!(style(&mut m), "boutique_lead/2");
        let preset = Preset::capture(&mut m, "Channel 1");
        assert!(preset.blocks.iter().all(BlockState::playable));
        let mut back = Mock::default();
        preset.apply(&mut back);
        assert_eq!(back.styles[&0], Archetype::BoutiqueLead);
        assert_eq!(back.values[&(BlockKind::Amp, 0, Binding::Channel)], 1.0);
        m.styles.insert(0, Archetype::RectifiedLead);
        assert_eq!(style(&mut m), "rectified_lead");
    }

    #[test]
    fn a_preset_keeps_what_is_stereo_and_an_old_one_opens_unedited() {
        let mut m = sample();
        m.grid = Grid::decode_wired("g1;4;io;y0,d0,-,r0;1-1:-", "w1;d0:bb").unwrap();
        let preset = Preset::capture(&mut m, "Wide");
        assert_eq!(preset.chain(), Some(m.grid));
        // From before: its last reverb is stereo, and tracking the host does not edit it.
        let mut old = preset.clone();
        old.wiring = String::new();
        old.apply(&mut m);
        assert_eq!(m.grid.encode_wiring(), "w1;r0:bb");
        let mut live = old.clone();
        live.track(0, &Snapshot::capture(&mut m, true), &m.grid);
        assert!(live.same(&old) && !live.same(&preset));
        assert!(!serde_json::to_string(&old).unwrap().contains("wiring"));
    }

    #[test]
    fn scenes_change_the_sound_but_not_the_chain_or_the_cabinet() {
        let gain = (BlockKind::Amp, 0, Binding::Amp(AmpControl::Gain));
        let mut m = sample();
        let mut preset = Preset::capture(&mut m, "Lead");
        // Scene 3: more gain, another style; the IR picked meanwhile belongs to the whole preset.
        m.values.insert(gain, 1.0);
        m.styles.insert(0, Archetype::ModernHighGain);
        m.irs.insert(0, "other.wav".into());
        let live = Snapshot::capture(&mut m, true);
        preset.track(2, &live, &m.grid);
        assert!(preset.has_scene(0) && preset.has_scene(2) && !preset.has_scene(1));
        let json = serde_json::to_string(&preset).unwrap();
        let preset: Preset = serde_json::from_str(&json).unwrap();

        let mut b = Mock::default();
        preset.apply(&mut b);
        assert_eq!((b.values[&gain], b.irs[&0].as_str()), (0.8, "other.wav"));
        b.irs.insert(0, "mine.wav".into());
        preset.apply_scene(2, &mut b);
        assert_eq!(b.values[&gain], 1.0);
        assert_eq!(b.styles[&0], Archetype::ModernHighGain);
        assert_eq!(b.irs[&0], "mine.wav");
        preset.apply_scene(0, &mut b);
        assert_eq!(
            (b.values[&gain], b.styles[&0]),
            (0.8, Archetype::BritishLead)
        );
        assert_eq!(b.irs[&0], "mine.wav");
        // Files from before scenes have none.
        let old: Preset =
            serde_json::from_str(r#"{"version":1,"name":"x","grid":"g1;1;io;-"}"#).unwrap();
        assert!(old.scenes.is_empty());
    }

    #[test]
    fn tracking_keeps_every_scene_and_notices_edits() {
        let gain = (BlockKind::Amp, 0, Binding::Amp(AmpControl::Gain));
        let mut m = sample();
        let saved = Preset::capture(&mut m, "Lead");
        let mut work = saved.clone();
        let live = |m: &mut Mock| (Snapshot::capture(m, true), m.grid);
        let (l, g) = live(&mut m);
        work.track(0, &l, &g);
        assert!(work.same(&saved));
        // A knob moved in scene 2 makes the preset differ, and scene 1 keeps its value.
        m.values.insert(gain, 0.3);
        m.irs.insert(0, "other.wav".into());
        let (l, g) = live(&mut m);
        work.track(1, &l, &g);
        assert!(!work.same(&saved) && work.has_scene(1));
        // The scene holds the new gain and no cabinet; the base keeps its gain, the new IR.
        let cab = |p: &Preset| p.base().blocks.iter().find(|b| b.block == "cab").cloned();
        assert_eq!(
            work.scenes[&1]
                .blocks
                .iter()
                .find(|b| b.block == "cab")
                .unwrap()
                .ir,
            None
        );
        assert_eq!(cab(&work).unwrap().ir.as_deref(), Some("other.wav"));
        work.apply_scene(0, &mut m);
        assert_eq!(m.values[&gain], 0.8);
        work.apply_scene(1, &mut m);
        assert_eq!(m.values[&gain], 0.3);
        // Rounding by a host is no edit.
        let mut near = work.clone();
        near.blocks[0].values.values_mut().for_each(|v| *v += 0.001);
        assert!(near.same(&work));
    }

    /// Files from a newer version, or damaged ones, must not break the host.
    #[test]
    fn a_new_row_takes_no_level_from_the_others_in_any_scene() {
        let mut m = Mock {
            grid: Grid::decode_wired("g1;2;io;a0,s0;0-1:a1,s1", "w1").unwrap(),
            ..Mock::default()
        };
        m.set(Binding::PathPan(1), 0.9);
        let mut work = Preset::capture(&mut m, "x");
        m.set(Binding::PathPan(1), 0.1);
        work.track(1, &Snapshot::capture(&mut m, true), &m.grid);
        // A branch opens over the old one while scene 2 plays: its pan is now row 2's.
        let eq = m.grid.free_copy(BlockKind::Eq);
        assert!(m.grid.insert(eq, Spot::Below { row: 0, col: 0 }));
        m.set(Binding::PathPan(1), 0.5);
        m.set(Binding::PathPan(2), 0.1);
        work.track(1, &Snapshot::capture(&mut m, true), &m.grid);
        assert_eq!(work.globals["path2_pan"], 0.9);
        assert!(!work.globals.contains_key("path1_pan"), "at its default");
        assert_eq!(work.scenes[&1].globals["path2_pan"], 0.1);
    }

    #[test]
    fn unknown_or_bad_content_is_skipped() {
        let json = r#"{"version":9,"name":"x","grid":"nonsense","future":1,
            "blocks":[{"block":"flanger","copy":0},{"block":"amp","copy":7},
            {"block":"amp","copy":0,"style":"new_amp","values":{"gain":7.5,"nope":1}}],
            "globals":{"gate_on":1}}"#;
        let p: Preset = serde_json::from_str(json).unwrap();
        let mut m = Mock::default();
        let grid = m.grid;
        p.apply(&mut m);
        assert_eq!(m.grid, grid);
        assert!(m.log.is_empty());
        assert_eq!(
            m.values[&(BlockKind::Amp, 0, Binding::Amp(AmpControl::Gain))],
            1.0
        );
    }

    /// A preset from a newer version: a new kind, a new overdrive type, a style only scene 2
    /// has, one amp too many, and new keys everywhere.
    #[test]
    fn what_a_newer_version_wrote_survives_a_save() {
        let json = serde_json::json!({
            "version": 1, "name": "New", "grid": "g1;6;io;o0,z0,a0,c0,a4,d0", "tempo": 120,
            "blocks": [
                {"block": "overdrive", "copy": 0, "values": {"type": 6.0, "drive": 0.5}},
                {"block": "fuzz", "copy": 0, "values": {"fuzz": 0.5}, "mode": "gated"},
                {"block": "amp", "copy": 0, "style": "british_lead", "values": {"gain": 0.5}},
                {"block": "cab", "copy": 0, "ir": "cab.wav", "values": {"on": 1.0, "mic": 0.25}},
                {"block": "amp", "copy": 4, "style": "british_lead", "values": {"gain": 0.5}},
                {"block": "delay", "copy": 0, "values": {"on": 1.0}, "sync": true}
            ],
            "globals": {"gate_on": 1.0, "eq_on": 1.0},
            "scenes": {"1": {"blocks": [
                {"block": "amp", "copy": 0, "style": "new_amp", "values": {"gain": 0.75}}
            ], "globals": {}, "color": "red"}}
        });
        let file: Preset = serde_json::from_value(json.clone()).unwrap();
        let mut m = Mock::default();
        file.apply(&mut m);
        assert_eq!(m.grid.encode(), "g1;6;io;o0?,z0,a0?,c0,a4,d0");
        assert!(m.log.is_empty(), "no amp plays, so none is set");

        // Loaded and settled it reads as the file; edited and saved from scenes 1 and 2, every
        // block and key is still there.
        let mut work = file.clone();
        let live = Snapshot::capture(&mut m, true);
        assert!(live.blocks.iter().all(|b| b.block != "amp"));
        work.track(0, &live, &m.grid);
        let mut heard = live.clone();
        heard.blocks.iter_mut().for_each(|b| b.ir = None);
        assert!(heard.same(&file.scene_snapshot(0).unwrap()), "settled");
        let loaded = work.clone();
        m.set(Binding::DelayMix, 0.9);
        let live = Snapshot::capture(&mut m, true);
        work.track(0, &live, &m.grid);
        work.track(1, &live, &m.grid);
        work.track(2, &live, &m.grid);
        assert!(!work.same(&loaded));
        let saved = serde_json::to_value(&work).unwrap();
        assert_eq!(
            (&saved["grid"], &saved["tempo"]),
            (&json["grid"], &json["tempo"])
        );
        assert_eq!(saved["globals"]["eq_on"], 1.0);
        assert_eq!(saved["scenes"]["1"]["color"], "red");
        let find = |list: &serde_json::Value, block: &serde_json::Value| {
            let same = |b: &&serde_json::Value| {
                (&b["block"], &b["copy"]) == (&block["block"], &block["copy"])
            };
            list["blocks"]
                .as_array()
                .unwrap()
                .iter()
                .find(same)
                .cloned()
        };
        for i in [0, 1, 2, 4] {
            let block = &json["blocks"][i];
            assert_eq!(find(&saved, block).as_ref(), Some(block));
            assert!(
                find(&saved["scenes"]["2"], block).is_some(),
                "a new scene too"
            );
        }
        let amp = &json["scenes"]["1"]["blocks"][0];
        assert_eq!(find(&saved["scenes"]["1"], amp).as_ref(), Some(amp));
        assert_eq!(
            find(&saved, &json["blocks"][3]).unwrap()["values"]["mic"],
            0.25
        );
        assert_eq!(find(&saved, &json["blocks"][5]).unwrap()["sync"], true);

        // A missing block swapped for a known one is gone from the file and from every scene.
        assert!(m.grid.remove(0, 0) && m.grid.remove(0, 1) && m.grid.remove(0, 2));
        assert!(m.grid.place(BlockId::new(BlockKind::Overdrive, 0), 0, 0));
        let live = Snapshot::capture(&mut m, true);
        work.track(2, &live, &m.grid);
        assert_eq!(work.chain(), Some(m.grid));
        assert!(work.blocks.iter().all(|b| b.block != "fuzz"));
    }

    #[test]
    fn a_bank_survives_the_disk_and_a_missing_file_is_empty() {
        let dir = std::env::temp_dir().join(format!("oxidize-bank-{}", std::process::id()));
        assert_eq!(Bank::load(&dir, 0).slots, vec![None; SLOTS]);
        let mut bank = Bank::load(&dir, 3);
        bank.slots[2] = Some(Preset::capture(&mut sample(), "Lead"));
        bank.save(&dir, 3).unwrap();
        assert_eq!(Bank::load(&dir, 3), bank);
        assert!(dir.join("bank-d.json").exists());
        // Two instances: a save keeps what the other one wrote.
        let other = Preset::capture(&mut sample(), "Other");
        Bank::set_slot(&dir, 3, 5, Some(other.clone())).unwrap();
        let both = Bank::load(&dir, 3);
        assert_eq!(both.slots[2], bank.slots[2]);
        assert_eq!(both.slots[5], Some(other));
        // A damaged file is kept aside, not overwritten.
        std::fs::write(dir.join("bank-d.json"), "{broken").unwrap();
        assert_eq!(Bank::load(&dir, 3).slots, vec![None; SLOTS]);
        assert_eq!(
            std::fs::read_to_string(dir.join("bank-d.json.bad")).unwrap(),
            "{broken"
        );
        assert!(is_file_name("cab.wav") && is_file_name("") && is_file_name("a/b.nam"));
        assert!(!is_file_name("/b") && !is_file_name("a/") && !is_file_name("a/b/c"));
        assert!(!is_file_name("C:x.wav") && !is_file_name("a/../b") && !is_file_name(".."));
        let _ = std::fs::remove_dir_all(dir);
    }
}
