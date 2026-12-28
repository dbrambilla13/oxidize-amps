//! The plugin window: a bar with the input (level, Auto, channel), the rack of modules drawn by
//! `amp-ui-egui`, and a bar with the speaker load and the chosen amp's Output. Every control is a
//! host parameter, so automation, undo and the host's generic view stay in step with it; the IR
//! choice and the rack are saved with the project instead. Auto listens to the guitar and sets
//! Input.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::RichText;
use nice_plug::context::gui::GuiContext;
use nice_plug::prelude::*;
use nice_plug_egui::baseview::HandlerError;
use nice_plug_egui::{
    EguiEditor, EguiEditorState, EguiNiceSettings, Frame, NiceEguiApp, RepaintNotifier,
    create_egui_editor, widgets::ParamSlider,
};

use crate::{
    AmpParams, BrightSwitch, DelayType, InputChannel, InternalRate, ModType, PedalType, ReverbType,
    SplitType, Style,
};
use amp_core::{Archetype, Calibration, Oversampling};
use amp_ir::{
    self as cab, CAB_STAGES, CABS, CabShared, CalibrationState, LevelShared, NAMS, NamShared,
};
use amp_ui::{AmpControl, Binding, BlockId, BlockKind, Grid, Host, face};
use amp_ui_egui::theme::{ACCENT, GREY, WHITE};
use amp_ui_egui::{Dialog, MetronomeWindow, OVERSAMPLING_HINT, PresetBar, TunerWindow};

const BAR_H: f32 = 48.0;
const MARGIN: f32 = 16.0;
const SLIDER_WIDTH: f32 = 180.0;
/// How long the calibration's result stays on screen.
const MESSAGE_TIME: Duration = Duration::from_secs(6);

/// The window's size: the rack at its natural size between the two bars.
fn default_state() -> Arc<EguiEditorState> {
    let rack = amp_ui_egui::natural_size();
    EguiEditorState::from_size(
        nice_plug::editor::dpi::LogicalSize::new(
            (rack.x + 2.0 * MARGIN).ceil(),
            (rack.y + 2.0 * BAR_H + 2.0 * MARGIN).ceil(),
        ),
        1.0,
    )
}

pub type Editor = EguiEditor<App>;

/// Which copy of each block bindings refer to ([`Host::select`]). Between frames the chain
/// leaves it on the first copies, or on the block open in the module view: the bottom bar's
/// Output is that amp's.
#[derive(Default, Clone, Copy)]
struct Selected {
    pedal: usize,
    amp: usize,
    cab: usize,
    sim_cab: usize,
    nam: usize,
    delay: usize,
    reverb: usize,
    modulation: usize,
    eq: usize,
    tone: usize,
    five_band: usize,
    split: usize,
}

/// The window's own state: the IR and NAM folders and the files found in them.
struct Gui {
    dir: PathBuf,
    irs: Vec<String>,
    nam_dir: PathBuf,
    nams: Vec<String>,
    selected: Selected,
    /// The style just chosen for each amp, until the host has taken it: a parameter set from
    /// the window reads back its old value for a while (CLAP and VST3 hosts echo it later),
    /// and a preset sets the style and then the knobs that belong to it.
    style: [Option<(Style, Instant)>; amp_ir::AMPS],
    /// The last calibration's outcome, and when it came.
    message: Option<(String, Instant)>,
}

impl Gui {
    fn rescan(&mut self) {
        self.irs = cab::list_irs(&self.dir);
        self.nams = cab::list_nams(&self.nam_dir);
    }
}

/// What the window says about a finished calibration.
fn calibration_message(result: Calibration) -> String {
    match result {
        Calibration::InputDb(db) => format!("Input set to {db:+.1} dB"),
        Calibration::OutputChangeDb(db) => format!("Output changed by {db:+.1} dB"),
        Calibration::Silent => "No signal: check the input and play during the count".into(),
    }
}

fn style_of(archetype: Archetype) -> Style {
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

/// The rack's view of the plugin: bindings are host parameters.
struct PluginHost<'a> {
    params: &'a AmpParams,
    setter: &'a ParamSetter<'a>,
    shared: &'a [Arc<CabShared>; CAB_STAGES],
    nams: &'a [Arc<NamShared>; NAMS],
    gui: &'a mut Gui,
}

/// A host parameter behind a binding.
enum Target<'a> {
    /// A float parameter in the binding's own unit ([`Binding::scale`]).
    Float(&'a FloatParam),
    Switch(&'a BoolParam),
    /// The Bright switch: the binding's steps are its variants.
    Bright(&'a EnumParam<BrightSwitch>),
    /// The delay's kind, a position of [`Binding::DelayKind`].
    DelayType(&'a EnumParam<DelayType>),
    /// The modulation's kind: the binding's steps are its variants.
    ModType(&'a EnumParam<ModType>),
    /// The reverb's kind: the binding's steps ([`amp_ui::Scale::Steps`]) are its variants.
    ReverbType(&'a EnumParam<ReverbType>),
    /// The pedal's kind: the binding's steps are its variants.
    PedalType(&'a EnumParam<PedalType>),
    /// The Split's mode: the binding's steps are its variants.
    SplitType(&'a EnumParam<SplitType>),
}

/// How long a style set from the window is trusted over the parameter's value.
const STYLE_PENDING: Duration = Duration::from_secs(1);

impl PluginHost<'_> {
    /// The chosen amp's style, as just set if the host has not caught up.
    fn style(&self) -> Style {
        let amp = self.gui.selected.amp;
        match self.gui.style[amp] {
            Some((style, at)) if at.elapsed() < STYLE_PENDING => style,
            _ => self.params.amp(amp).style.value(),
        }
    }

    fn target(&self, binding: Binding) -> Target<'_> {
        let p = self.params;
        let sel = self.gui.selected;
        let amp = p.amp(sel.amp);
        let style = self.style();
        let k = amp.knobs(style);
        let pedal = p.pedal(sel.pedal);
        let delay = p.delay(sel.delay);
        let reverb = p.reverb(sel.reverb);
        let modulation = p.modulation(sel.modulation);
        let eq = p.eq_params(sel.eq);
        let tone = p.tone_params(sel.tone);
        let five_band = p.five_band_params(sel.five_band);
        let split = p.split_params(sel.split);
        let sim = p.sim_cab(sel.sim_cab);
        let nam = p.nam(sel.nam);
        match binding {
            Binding::NamOn => Target::Switch(&nam.on),
            Binding::NamInput => Target::Float(&nam.input_db),
            Binding::NamOutput => Target::Float(&nam.output_db),
            Binding::Amp(control) => Target::Float(match control {
                AmpControl::Gain => &k.gain,
                AmpControl::Bass => &k.bass,
                AmpControl::Mid => &k.mid,
                AmpControl::Treble => &k.treble,
                AmpControl::Presence => &k.presence,
                AmpControl::Master => &k.master,
                AmpControl::Resonance => &k.resonance,
                AmpControl::LeadDrive => &amp.lead_drive,
                AmpControl::LeadMaster => &amp.lead_master,
            }),
            Binding::Channel => Target::Switch(amp.channel(style)[0]),
            Binding::SecondClean => Target::Switch(amp.channel(style)[1]),
            // A preset sets all of them: one the channels share must not reach the shared knob.
            Binding::Second(control) => Target::Float(
                amp.second(style, control)
                    .unwrap_or_else(|| amp.rectified_ch2.knob(control)),
            ),
            Binding::Third => Target::Switch(&amp.bavarian_red),
            Binding::ThirdKnob(control) => Target::Float(match control {
                AmpControl::Master => &amp.bavarian_ch3.master,
                _ => &amp.bavarian_ch3.gain,
            }),
            Binding::Structure => Target::Switch(&amp.structure),
            Binding::Boost => Target::Switch(&amp.boost),
            Binding::AmpEq(i) => Target::Float(amp.eq_band(i)),
            Binding::Output => Target::Float(&k.output_db),
            Binding::SpeakerLoad => Target::Switch(&p.speaker_load),
            Binding::Jumped => Target::Switch(&amp.jumped),
            Binding::Vintage => Target::Switch(&amp.vintage),
            Binding::TubeRectifier => Target::Switch(&amp.tube_rectifier),
            Binding::Bright => Target::Bright(&k.bright),
            Binding::LowInput => Target::Switch(&k.low_input),
            Binding::PedalOn => Target::Switch(&pedal.on),
            Binding::PedalType => Target::PedalType(&pedal.kind),
            Binding::PedalDrive => Target::Float(&pedal.drive),
            Binding::PedalTone => Target::Float(&pedal.tone),
            Binding::PedalBass => Target::Float(&pedal.bass),
            Binding::PedalLevel => Target::Float(&pedal.level),
            Binding::CabOn => Target::Switch(p.cab_on(sel.cab)),
            Binding::CabHighPassOn => Target::Switch(&p.cab_filters(sel.cab).high_pass_on),
            Binding::CabHighPassHz => Target::Float(&p.cab_filters(sel.cab).high_pass_hz),
            Binding::CabLowPassOn => Target::Switch(&p.cab_filters(sel.cab).low_pass_on),
            Binding::CabLowPassHz => Target::Float(&p.cab_filters(sel.cab).low_pass_hz),
            Binding::SimCabOn => Target::Switch(&sim.on),
            Binding::SimCab(c) => Target::Float(sim.param(c)),
            Binding::SimCabHighPassOn => Target::Switch(&sim.filters.high_pass_on),
            Binding::SimCabHighPassHz => Target::Float(&sim.filters.high_pass_hz),
            Binding::SimCabLowPassOn => Target::Switch(&sim.filters.low_pass_on),
            Binding::SimCabLowPassHz => Target::Float(&sim.filters.low_pass_hz),
            Binding::OutEqOn => Target::Switch(&p.out_eq.on),
            Binding::OutEqBand(i) => Target::Float(p.out_eq.band(i)),
            Binding::OutEqLevel => Target::Float(&p.out_eq.level),
            Binding::EqOn => Target::Switch(&eq.on),
            Binding::EqBand(i) => Target::Float(eq.band(i)),
            Binding::EqLevel => Target::Float(&eq.level),
            Binding::FiveBandOn => Target::Switch(&five_band.on),
            Binding::FiveBand(i) => Target::Float(five_band.band(i)),
            Binding::FiveBandLevel => Target::Float(&five_band.level),
            Binding::ToneOn => Target::Switch(&tone.on),
            Binding::ToneBass => Target::Float(&tone.bass),
            Binding::ToneMid => Target::Float(&tone.mid),
            Binding::ToneTreble => Target::Float(&tone.treble),
            Binding::ToneLevel => Target::Float(&tone.level),
            Binding::AmpOn => Target::Switch(&amp.amp_on),
            Binding::GateOn => Target::Switch(&p.gate_on),
            Binding::GateThreshold => Target::Float(&p.gate_threshold),
            Binding::GateRelease => Target::Float(&p.gate_release),
            Binding::HighPassOn => Target::Switch(&p.high_pass_on),
            Binding::HighPassHz => Target::Float(&p.high_pass_hz),
            Binding::LowPassOn => Target::Switch(&p.low_pass_on),
            Binding::LowPassHz => Target::Float(&p.low_pass_hz),
            Binding::DelayOn => Target::Switch(&delay.on),
            Binding::DelayKind => Target::DelayType(&delay.kind),
            Binding::DelayTime => Target::Float(&delay.time),
            Binding::DelayFeedback => Target::Float(&delay.feedback),
            Binding::DelayTone => Target::Float(&delay.tone),
            Binding::DelayMix => Target::Float(&delay.mix),
            Binding::ModOn => Target::Switch(&modulation.on),
            Binding::ModKind => Target::ModType(&modulation.kind),
            Binding::ModRate => Target::Float(&modulation.rate),
            Binding::ModDepth => Target::Float(&modulation.depth),
            Binding::ModTone => Target::Float(&modulation.tone),
            Binding::ModMix => Target::Float(&modulation.mix),
            Binding::ModSwitch => Target::Switch(&modulation.switch),
            Binding::ModVolume => Target::Float(&modulation.volume),
            Binding::ReverbOn => Target::Switch(&reverb.on),
            Binding::ReverbType => Target::ReverbType(&reverb.kind),
            Binding::ReverbDecay => Target::Float(&reverb.decay),
            Binding::ReverbTone => Target::Float(&reverb.tone),
            Binding::ReverbMix => Target::Float(&reverb.mix),
            Binding::SplitMode => Target::SplitType(&split.mode),
            Binding::SplitCrossover => Target::Float(&split.crossover),
            Binding::SplitLeft => Target::Float(&split.left),
            Binding::SplitRight => Target::Float(&split.right),
            Binding::PathLevel(row) => Target::Float(match row {
                0 => &p.row0_level,
                1 => &p.row1_level,
                2 => &p.row2_level,
                _ => &p.row3_level,
            }),
            Binding::PathPan(row) => Target::Float(match row {
                0 => &p.row0_pan,
                1 => &p.row1_pan,
                2 => &p.row2_pan,
                _ => &p.row3_pan,
            }),
        }
    }
}

/// The panel's step for a pedal type: the pedal that sounds, also for a reserved slot.
fn pedal_step(t: PedalType) -> f32 {
    amp_core::OverdriveKind::from(t) as usize as f32
}

impl Host for PluginHost<'_> {
    fn value(&self, binding: Binding) -> f32 {
        match self.target(binding) {
            Target::Float(p) => binding.scale().travel(p.value()),
            Target::Switch(p) => f32::from(u8::from(p.value())),
            Target::DelayType(p) => binding
                .scale()
                .travel(face::delay_kind_index(p.value().into()) as f32),
            Target::ModType(p) => binding
                .scale()
                .travel(face::mod_kind_index(p.value().into()) as f32),
            Target::ReverbType(p) => binding.scale().travel(p.value().to_index() as f32),
            Target::Bright(p) => binding.scale().travel(p.value().to_index() as f32),
            Target::PedalType(p) => binding.scale().travel(pedal_step(p.value())),
            Target::SplitType(p) => binding.scale().travel(p.value().to_index() as f32),
        }
    }

    fn default_value(&self, binding: Binding) -> f32 {
        match self.target(binding) {
            Target::Float(p) => binding.scale().travel(p.default_plain_value()),
            Target::Switch(p) => f32::from(u8::from(p.default_plain_value())),
            Target::DelayType(p) => binding
                .scale()
                .travel(face::delay_kind_index(p.default_plain_value().into()) as f32),
            Target::ModType(p) => binding
                .scale()
                .travel(face::mod_kind_index(p.default_plain_value().into()) as f32),
            Target::ReverbType(p) => binding
                .scale()
                .travel(p.default_plain_value().to_index() as f32),
            Target::Bright(p) => binding
                .scale()
                .travel(p.default_plain_value().to_index() as f32),
            Target::PedalType(p) => binding.scale().travel(pedal_step(p.default_plain_value())),
            Target::SplitType(p) => binding
                .scale()
                .travel(p.default_plain_value().to_index() as f32),
        }
    }

    fn begin(&mut self, binding: Binding) {
        match self.target(binding) {
            Target::Float(p) => self.setter.begin_set_parameter(p),
            Target::Switch(p) => self.setter.begin_set_parameter(p),
            Target::DelayType(p) => self.setter.begin_set_parameter(p),
            Target::ModType(p) => self.setter.begin_set_parameter(p),
            Target::ReverbType(p) => self.setter.begin_set_parameter(p),
            Target::Bright(p) => self.setter.begin_set_parameter(p),
            Target::PedalType(p) => self.setter.begin_set_parameter(p),
            Target::SplitType(p) => self.setter.begin_set_parameter(p),
        }
    }

    fn set(&mut self, binding: Binding, value: f32) {
        match self.target(binding) {
            Target::Float(p) => self.setter.set_parameter(p, binding.scale().plain(value)),
            Target::Switch(p) => self.setter.set_parameter(p, value > 0.5),
            Target::Bright(p) => {
                let i = binding.scale().plain(value) as usize;
                self.setter.set_parameter(p, BrightSwitch::from_index(i));
            }
            Target::ReverbType(p) => {
                let i = binding.scale().plain(value) as usize;
                self.setter.set_parameter(p, ReverbType::from_index(i));
            }
            Target::ModType(p) => {
                let i = binding.scale().plain(value) as usize;
                self.setter.set_parameter(p, ModType::from_index(i));
            }
            Target::PedalType(p) => {
                let i = binding.scale().plain(value) as usize;
                self.setter.set_parameter(p, PedalType::from_index(i));
            }
            Target::SplitType(p) => {
                let i = binding.scale().plain(value) as usize;
                self.setter.set_parameter(p, SplitType::from_index(i));
            }
            Target::DelayType(p) => {
                let kind = face::delay_kind_at(binding.scale().plain(value));
                self.setter.set_parameter(p, DelayType::from(kind));
            }
        }
    }

    fn end(&mut self, binding: Binding) {
        match self.target(binding) {
            Target::Float(p) => self.setter.end_set_parameter(p),
            Target::Switch(p) => self.setter.end_set_parameter(p),
            Target::DelayType(p) => self.setter.end_set_parameter(p),
            Target::ModType(p) => self.setter.end_set_parameter(p),
            Target::ReverbType(p) => self.setter.end_set_parameter(p),
            Target::Bright(p) => self.setter.end_set_parameter(p),
            Target::PedalType(p) => self.setter.end_set_parameter(p),
            Target::SplitType(p) => self.setter.end_set_parameter(p),
        }
    }

    fn select(&mut self, block: BlockId) {
        let copy = usize::from(block.copy);
        let sel = &mut self.gui.selected;
        match block.kind {
            BlockKind::Overdrive => sel.pedal = copy,
            BlockKind::Amp => sel.amp = copy,
            BlockKind::Cab => sel.cab = copy,
            BlockKind::SimCab => sel.sim_cab = copy,
            BlockKind::Nam => sel.nam = copy,
            BlockKind::Delay => sel.delay = copy,
            BlockKind::Reverb => sel.reverb = copy,
            BlockKind::Modulation => sel.modulation = copy,
            BlockKind::Eq => sel.eq = copy,
            BlockKind::Tone => sel.tone = copy,
            BlockKind::FiveBand => sel.five_band = copy,
            BlockKind::Split => sel.split = copy,
        }
    }

    fn archetype(&self) -> Archetype {
        self.style().into()
    }

    fn set_archetype(&mut self, archetype: Archetype) {
        let param = &self.params.amp(self.gui.selected.amp).style;
        self.setter.begin_set_parameter(param);
        self.setter.set_parameter(param, style_of(archetype));
        self.setter.end_set_parameter(param);
        self.gui.style[self.gui.selected.amp] = Some((style_of(archetype), Instant::now()));
    }

    fn grid(&self) -> Grid {
        self.params.grid()
    }

    fn set_grid(&mut self, grid: Grid) {
        self.params.set_grid(grid);
    }

    fn files(&self, kind: BlockKind) -> &[String] {
        match kind {
            BlockKind::Nam => &self.gui.nams,
            _ => &self.gui.irs,
        }
    }

    fn file(&self, kind: BlockKind) -> String {
        match kind {
            BlockKind::Nam => self.params.nam_file(self.gui.selected.nam),
            _ => self.params.cab_ir(self.gui.selected.cab),
        }
    }

    fn select_file(&mut self, kind: BlockKind, name: &str) {
        match kind {
            BlockKind::Nam => {
                let copy = self.gui.selected.nam;
                // A preset with the same capture need not load it again.
                if self.params.nam_file(copy) != name {
                    self.nams[copy].select(&self.gui.nam_dir, name);
                    self.params.set_nam_file(copy, name);
                }
            }
            _ => {
                let copy = self.gui.selected.cab;
                self.shared[copy].select(&self.gui.dir, name);
                self.params.set_cab_ir(copy, name);
            }
        }
    }

    /// Loads the files again too: one that was missing may be there now.
    fn rescan_files(&mut self, kind: BlockKind) {
        self.gui.rescan();
        match kind {
            BlockKind::Nam => {
                for (copy, nam) in self.nams.iter().enumerate() {
                    nam.select(&self.gui.nam_dir, &self.params.nam_file(copy));
                }
            }
            _ => {
                for (copy, cab) in self.shared.iter().take(CABS).enumerate() {
                    cab.select(&self.gui.dir, &self.params.cab_ir(copy));
                }
            }
        }
    }

    fn open_folder(&self, kind: BlockKind) {
        cab::reveal(match kind {
            BlockKind::Nam => &self.gui.nam_dir,
            _ => &self.gui.dir,
        });
    }

    fn file_status(&self, kind: BlockKind) -> String {
        let gui = &self.gui;
        match kind {
            BlockKind::Nam if gui.nams.is_empty() => {
                format!(
                    "No capture yet: put .nam files in {}",
                    gui.nam_dir.display()
                )
            }
            BlockKind::Nam => self.nams[gui.selected.nam].status(),
            _ if gui.irs.is_empty() => {
                format!("No IR yet: put .wav files in {}", gui.dir.display())
            }
            _ => self.shared[gui.selected.cab].status(),
        }
    }
}

fn caption(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).small().color(GREY));
}

/// A row of buttons for an enum parameter, one per choice.
fn choices<T: Enum + PartialEq + Copy + Send + Sync + 'static>(
    ui: &mut egui::Ui,
    setter: &ParamSetter,
    param: &EnumParam<T>,
    options: &[(T, &str)],
) {
    for &(value, label) in options {
        let selected = param.value() == value;
        if ui.selectable_label(selected, label).clicked() && !selected {
            setter.begin_set_parameter(param);
            setter.set_parameter(param, value);
            setter.end_set_parameter(param);
        }
    }
}

pub fn create(
    params: Arc<AmpParams>,
    shared: [Arc<CabShared>; CAB_STAGES],
    nams: [Arc<NamShared>; NAMS],
    levels: Arc<LevelShared>,
) -> Option<Editor> {
    let repaint = RepaintNotifier::new();
    let app = App {
        params,
        shared,
        nams,
        levels,
        context: None,
        repaint: repaint.clone(),
        gui: Gui {
            dir: cab::ir_dir(),
            irs: Vec::new(),
            nam_dir: cab::nam_dir(),
            nams: Vec::new(),
            selected: Selected::default(),
            style: [None; amp_ir::AMPS],
            message: None,
        },
        presets: PresetBar::new(amp_ir::preset_dir()),
        dialog: Dialog::default(),
        tuner: TunerWindow::default(),
        metronome: MetronomeWindow::default(),
    };
    create_egui_editor(
        default_state(),
        repaint,
        EguiNiceSettings::new().with_tile("Oxidize Amps"),
        app,
    )
}

/// The window: what it draws from, and the host's context once it is open.
pub struct App {
    params: Arc<AmpParams>,
    shared: [Arc<CabShared>; CAB_STAGES],
    nams: [Arc<NamShared>; NAMS],
    levels: Arc<LevelShared>,
    context: Option<GuiContext>,
    repaint: RepaintNotifier,
    gui: Gui,
    presets: PresetBar,
    dialog: Dialog,
    tuner: TunerWindow,
    metronome: MetronomeWindow,
}

impl NiceEguiApp for App {
    fn build(
        &mut self,
        ctx: egui::Context,
        context: GuiContext,
        _frame: &mut Frame,
    ) -> Result<(), HandlerError> {
        amp_ui_egui::theme::apply(&ctx);
        self.gui.rescan();
        self.context = Some(context);
        Ok(())
    }

    fn editor_closed(&mut self) {
        // A closed window cannot turn the tuner off: never leave the output muted.
        self.tuner.open = false;
        self.levels.set_tuner(false);
        self.metronome.open = false;
        self.levels.set_metronome(false, 100, 4, 0);
        self.context = None;
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut Frame) {
        let Some(context) = &self.context else {
            return;
        };
        let setter = &context.param_setter();
        self.tuner.show(ui.ctx(), &self.levels);
        self.metronome.show(ui.ctx(), &self.levels);
        let (params, shared, levels, gui, presets, dialog) = (
            &self.params,
            &self.shared,
            &self.levels,
            &mut self.gui,
            &mut self.presets,
            &mut self.dialog,
        );
        let ctx = ui.ctx().clone();
        for cab in shared {
            cab.collect();
        }
        let nams = &self.nams;
        for nam in nams {
            nam.collect();
        }
        if let Some(result) = levels.take_calibration() {
            match result {
                Calibration::InputDb(db) => {
                    setter.begin_set_parameter(&params.input_db);
                    setter.set_parameter(&params.input_db, db);
                    setter.end_set_parameter(&params.input_db);
                }
                Calibration::OutputChangeDb(db) => {
                    let output = &params.amp(gui.selected.amp).chosen().output_db;
                    let (lo, hi) = amp_core::OUTPUT_DB_RANGE;
                    setter.begin_set_parameter(output);
                    setter.set_parameter(output, (output.value() + db).clamp(lo, hi));
                    setter.end_set_parameter(output);
                }
                Calibration::Silent => {}
            }
            gui.message = Some((calibration_message(result), Instant::now()));
        }
        let listening = match levels.state() {
            CalibrationState::Listening(progress) => Some(progress),
            _ => None,
        };
        let listening_out = match levels.output_state() {
            CalibrationState::Listening(progress) => Some(progress),
            _ => None,
        };
        if listening.is_some() || listening_out.is_some() {
            ctx.request_repaint();
        }
        let frame = egui::Frame::new()
            .fill(amp_ui_egui::theme::BLACK)
            .inner_margin(egui::Margin::symmetric(MARGIN as i8, 0));

        egui::Panel::top("input")
            .exact_size(BAR_H)
            .frame(frame)
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.label(
                        RichText::new("OXIDIZE AMPS")
                            .strong()
                            .size(17.0)
                            .color(WHITE),
                    );
                    ui.add_space(24.0);
                    caption(ui, "INPUT");
                    ui.add(
                        ParamSlider::for_param(&params.input_db, setter).with_width(SLIDER_WIDTH),
                    );
                    if let Some(db) = amp_ui_egui::dbu_field(ui, params.input_db.value()) {
                        setter.begin_set_parameter(&params.input_db);
                        setter.set_parameter(&params.input_db, db);
                        setter.end_set_parameter(&params.input_db);
                    }
                    match listening {
                        Some(progress) => {
                            let left = amp_core::CALIBRATION_SECONDS * (1.0 - progress);
                            if ui
                                .button(RichText::new(format!("Play! {left:.0} s")).color(ACCENT))
                                .on_hover_text("Strum as hard as you play")
                                .clicked()
                            {
                                levels.start_calibration();
                            }
                        }
                        None => {
                            if ui
                                .button(RichText::new("AUTO").color(ACCENT))
                                .on_hover_text(
                                    "Listen for a few seconds and set Input: \
                                     strum as hard as you play",
                                )
                                .clicked()
                            {
                                gui.message = None;
                                levels.start_calibration();
                            }
                        }
                    }
                    let note = match &gui.message {
                        Some((text, at)) if at.elapsed() < MESSAGE_TIME => Some(text.clone()),
                        _ => None,
                    };
                    if let Some(note) = note {
                        ui.label(RichText::new(note).small().color(ACCENT));
                    }
                    // Right to left: added from the window's edge inwards.
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let label = RichText::new("Settings").color(if dialog.open {
                            ACCENT
                        } else {
                            WHITE
                        });
                        if ui.button(label).clicked() {
                            dialog.open = !dialog.open;
                        }
                        let label = RichText::new("Tuner").color(if self.tuner.open {
                            ACCENT
                        } else {
                            WHITE
                        });
                        if ui.button(label).clicked() {
                            self.tuner.open = !self.tuner.open;
                        }
                        let label = RichText::new("Metronome").color(if self.metronome.open {
                            ACCENT
                        } else {
                            WHITE
                        });
                        if ui.button(label).clicked() {
                            self.metronome.open = !self.metronome.open;
                        }
                        ui.add_space(12.0);
                        amp_ui_egui::limit_lamp(ui, levels.take_held());
                    });
                });
            });

        egui::Panel::bottom("output")
            .exact_size(BAR_H)
            .frame(frame)
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    caption(ui, "SPEAKER LOAD");
                    let mut load = params.speaker_load.value();
                    if ui
                        .checkbox(&mut load, "")
                        .on_hover_text("Off when a real cabinet follows the amp")
                        .changed()
                    {
                        setter.begin_set_parameter(&params.speaker_load);
                        setter.set_parameter(&params.speaker_load, load);
                        setter.end_set_parameter(&params.speaker_load);
                    }
                    ui.add_space(24.0);
                    caption(ui, "OUTPUT");
                    let k = params.amp(gui.selected.amp).chosen();
                    ui.add(ParamSlider::for_param(&k.output_db, setter).with_width(SLIDER_WIDTH));
                    let label = match listening_out {
                        Some(progress) => RichText::new(format!(
                            "Play! {:.0} s",
                            amp_core::CALIBRATION_SECONDS * (1.0 - progress)
                        )),
                        None => RichText::new("AUTO"),
                    };
                    if ui
                        .button(label.color(ACCENT))
                        .on_hover_text(
                            "Listen for a few seconds and set Output to the common level: \
                             play as you will play",
                        )
                        .clicked()
                    {
                        gui.message = None;
                        levels.start_output_calibration();
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let left_to_right = egui::Layout::left_to_right(egui::Align::Center);
                        let selected = gui.selected;
                        let folder = ui.with_layout(left_to_right, |ui| {
                            let mut host = PluginHost {
                                params,
                                setter,
                                shared,
                                nams,
                                gui,
                            };
                            presets.quick(ui, &mut host)
                        });
                        if let Some(dir) = folder.inner {
                            amp_ir::reveal(&dir);
                        }
                        gui.selected = selected;
                        if ui.available_width() > 360.0 {
                            caption(
                                ui,
                                "Knobs: drag up or down, Shift for finer, double-click to reset",
                            );
                        }
                    });
                });
            });

        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(amp_ui_egui::theme::BLACK)
                    .inner_margin(MARGIN),
            )
            .show(ui, |ui| {
                let mut host = PluginHost {
                    params,
                    setter,
                    shared,
                    nams,
                    gui,
                };
                amp_ui_egui::chain(ui, &mut host);
            });

        // The host owns the audio device: only the guitar's channel is the plugin's.
        dialog.show(&ctx, |ui| {
            ui.horizontal(|ui| {
                caption(ui, "GUITAR ON");
                choices(
                    ui,
                    setter,
                    &params.input_channel,
                    &[(InputChannel::One, "IN 1"), (InputChannel::Two, "IN 2")],
                );
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                caption(ui, "OVERSAMPLING");
                choices(
                    ui,
                    setter,
                    &params.oversampling,
                    &[
                        (InternalRate::Low, Oversampling::Low.name()),
                        (InternalRate::Standard, Oversampling::Standard.name()),
                        (InternalRate::High, Oversampling::High.name()),
                        (InternalRate::Hybrid, Oversampling::Hybrid.name()),
                    ],
                );
                caption(ui, OVERSAMPLING_HINT);
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                caption(ui, "OUTPUT PROTECTION");
                let mut on = params.protect.value();
                if ui
                    .checkbox(&mut on, "")
                    .on_hover_text(
                        "Holds the output under 0 dBFS and softens sudden jumps in volume. \
                         Off to leave the level to your DAW",
                    )
                    .changed()
                {
                    setter.begin_set_parameter(&params.protect);
                    setter.set_parameter(&params.protect, on);
                    setter.end_set_parameter(&params.protect);
                }
            });
            ui.add_space(6.0);
            caption(
                ui,
                "The sample rate, buffer size and devices are set by your host.",
            );
        });
        // Redraw continuously (~60 fps, the notifier's poll rate), as nih-plug's window did: host
        // automation and the IR loader change what is drawn without an input event, and on macOS
        // baseview 0.4 drops the repaints egui asks for while it draws (they don't set
        // `redraw_requested`), so the frame after a click or drag never came and the window lagged.
        self.repaint.request_repaint();
    }
}
