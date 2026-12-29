//! Oxidize Amps as a standalone app: the amp and its cabinet between an audio interface's input and
//! output, with its own audio settings (devices, the guitar's input, the output pair, sample
//! rate, buffer), as amp simulator apps have. Settings are saved and reopened at start.
//!
//! The sound is the plugin's: `amp_core::Amp` and the cabinet from `amp_ir`. The window shares the
//! plugin's chain interface (`amp-ui` and `amp-ui-egui`), drawn with egui (`eframe`), and the
//! audio runs on CoreAudio (WASAPI on Windows) through cpal (see `audio.rs`).

// No console window behind the app on Windows (release builds; debug ones keep it for logs).
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod audio;
mod settings;
mod sync;

use std::ops::RangeInclusive;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use amp_core::{Archetype, Calibration, Oversampling, SimCab};
use amp_ir::{CABS, CalibrationState, SIM_CABS};
use amp_ui::{AmpControl, Binding, BlockId, BlockKind, Grid, Host, face};
use amp_ui_egui::OVERSAMPLING_HINT;
use amp_ui_egui::theme::{ACCENT, ALERT, BLACK, GREY, OK, WHITE};
use eframe::egui::{self, RichText};

use audio::{DeviceInfo, Engine, Shared};
use settings::{BUFFERS, DEFAULT_INPUT_DB, PedalType, ReverbType, Settings};

const DEFAULT_DEVICE: &str = "System default";
const BAR_H: f32 = 48.0;
const STATUS_H: f32 = 30.0;
const MARGIN: f32 = 16.0;
const SLIDER_WIDTH: f32 = 180.0;
/// How long the calibration's result stays on screen.
const MESSAGE_TIME: Duration = Duration::from_secs(6);
/// Pause after stopping audio streams before reopening them, so CoreAudio/drivers settle.
const RESTART_DELAY: Duration = Duration::from_secs(2);

/// The window's icon, in pixels: the system scales it for the title bar and taskbar.
const ICON_SIZE: u32 = 256;

fn main() -> eframe::Result {
    let rack = amp_ui_egui::natural_size();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Oxidize Amps")
            .with_inner_size([
                rack.x + 2.0 * MARGIN,
                rack.y + 2.0 * BAR_H + STATUS_H + 2.0 * MARGIN,
            ])
            .with_min_inner_size([800.0, 480.0])
            .with_icon(Arc::new(egui::IconData {
                rgba: amp_ui::icon::rgba(ICON_SIZE),
                width: ICON_SIZE,
                height: ICON_SIZE,
            })),
        ..Default::default()
    };
    eframe::run_native(
        "Oxidize Amps",
        options,
        Box::new(|cc| {
            amp_ui_egui::theme::apply(&cc.egui_ctx);
            Ok(Box::new(App::new()))
        }),
    )
}

struct App {
    settings: Settings,
    /// The last calibration's outcome, and when it came.
    message: Option<(String, Instant)>,
    /// The settings as last applied, to see what the window changed.
    applied: Settings,
    shared: Arc<Shared>,
    engine: Option<Engine>,
    engine_error: Option<String>,
    inputs: Vec<DeviceInfo>,
    outputs: Vec<DeviceInfo>,
    ir_dir: PathBuf,
    irs: Vec<String>,
    nam_dir: PathBuf,
    nams: Vec<String>,
    /// The settings dialog (Audio and Presets), taken out of the app while it draws.
    dialog: amp_ui_egui::Dialog,
    tuner: amp_ui_egui::TunerWindow,
    metronome: amp_ui_egui::MetronomeWindow,
    /// When to reopen the audio streams after stopping them on a settings change.
    pending_restart: Option<Instant>,
    /// Meter readings in dBFS, falling slowly: the input, then the output's left and right.
    meters: (f32, [f32; 2]),
    /// The audio callback's CPU load, falling slowly after a peak.
    cpu: f32,
    /// Which copy of each block bindings refer to.
    selected: Selected,
    /// The preset strip; taken out while it draws, because it drives the app as a [`Host`].
    presets: Option<amp_ui_egui::PresetBar>,
    /// `None` in tests, which must not reach the player's files or the network.
    sync: Option<sync::Sync>,
}

/// Which copy of each block bindings refer to ([`Host::select`]). Between frames the chain
/// leaves it on the first copies, or on the block open in the module view: the bottom bar's
/// Output is that amp's.
#[derive(Debug, Default, Clone, Copy)]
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

impl App {
    fn new() -> Self {
        let settings = Settings::load();
        let shared = Arc::new(Shared::new(settings.amp.live()));
        let ir_dir = amp_ir::ir_dir();
        let nam_dir = amp_ir::nam_dir();
        let mut app = Self {
            applied: settings.clone(),
            settings,
            message: None,
            shared,
            engine: None,
            engine_error: None,
            inputs: Vec::new(),
            outputs: Vec::new(),
            irs: amp_ir::list_irs(&ir_dir),
            ir_dir,
            nams: amp_ir::list_nams(&nam_dir),
            nam_dir,
            dialog: amp_ui_egui::Dialog::default(),
            tuner: amp_ui_egui::TunerWindow::default(),
            metronome: amp_ui_egui::MetronomeWindow::default(),
            pending_restart: None,
            meters: (-90.0, [-90.0; 2]),
            cpu: 0.0,
            selected: Selected::default(),
            presets: Some(amp_ui_egui::PresetBar::new(amp_ir::preset_dir())),
            sync: Some(sync::Sync::new(
                amp_ir::preset_dir(),
                settings::path().with_file_name("session.json"),
            )),
        };
        for copy in 0..CABS {
            if app.settings.amp.cab(copy).1.is_empty()
                && let Some(first) = app.irs.first()
            {
                *app.settings.amp.cab_ir_mut(copy) = first.clone();
            }
        }
        app.rescan();
        app.start_engine();
        // Without working audio the settings are the first thing to see.
        app.dialog.open = app.engine.is_none();
        app
    }

    fn rescan(&mut self) {
        self.inputs = audio::inputs();
        self.outputs = audio::outputs();
    }

    fn stop_engine(&mut self) {
        self.engine = None;
        self.engine_error = None;
        self.shared
            .dropouts
            .store(0, std::sync::atomic::Ordering::Relaxed);
        if let Ok(mut e) = self.shared.error.lock() {
            *e = None;
        }
    }

    /// Stop the streams and open them again with the current audio settings, then load the IR
    /// for the (possibly new) sample rate.
    fn start_engine(&mut self) {
        self.stop_engine();
        self.pending_restart = None;
        match Engine::start(&self.settings.audio, self.shared.clone()) {
            Ok(engine) => {
                self.engine = Some(engine);
                self.engine_error = None;
            }
            Err(err) => self.engine_error = Some(err),
        }
        self.load_irs();
        self.load_nams();
        for copy in 0..SIM_CABS {
            self.load_sim(copy);
        }
        self.applied = self.settings.clone();
        self.settings.save();
    }

    /// Offer every IR block's file to the audio thread.
    fn load_irs(&self) {
        for (copy, cab) in self.shared.cabs.iter().take(CABS).enumerate() {
            cab.select(&self.ir_dir, self.settings.amp.cab(copy).1);
        }
    }

    /// Offer every NAM block's file to the audio thread.
    fn load_nams(&self) {
        for (nam, settings) in self.shared.nams.iter().zip(&self.settings.amp.nams) {
            nam.select(&self.nam_dir, &settings.file);
        }
    }

    /// Compute simulated cabinet `copy` as it is set and offer it to the audio thread.
    fn load_sim(&self, copy: usize) {
        let values = self.settings.amp.sim_cabs[copy].values;
        self.shared.cabs[CABS + copy].select_sim(&SimCab { values });
    }

    /// Stop the running streams now and schedule reopening them after `RESTART_DELAY`,
    /// debouncing rapid changes and giving the audio driver time to settle.
    fn schedule_restart(&mut self) {
        self.stop_engine();
        self.pending_restart = Some(Instant::now() + RESTART_DELAY);
        self.applied = self.settings.clone();
        self.settings.save();
    }

    /// Whether a scheduled restart is due at `now`; clears it when it is.
    fn restart_due(&mut self, now: Instant) -> bool {
        match self.pending_restart {
            Some(at) if now >= at => {
                self.pending_restart = None;
                true
            }
            _ => false,
        }
    }

    /// Hand the window's changes to the audio thread and save them.
    fn apply(&mut self) {
        if self.settings == self.applied {
            return;
        }
        for (copy, cab) in self.shared.cabs.iter().take(CABS).enumerate() {
            let ir = self.settings.amp.cab(copy).1;
            if ir != self.applied.amp.cab(copy).1 {
                cab.select(&self.ir_dir, ir);
            }
        }
        for (copy, nam) in self.shared.nams.iter().enumerate() {
            let [now, before] = [&self.settings, &self.applied].map(|s| &s.amp.nams[copy].file);
            if now != before {
                nam.select(&self.nam_dir, now);
            }
        }
        for copy in 0..SIM_CABS {
            let sims = [&self.settings, &self.applied].map(|s| &s.amp.sim_cabs[copy].values);
            if sims[0] != sims[1] {
                self.load_sim(copy);
            }
        }
        if let Ok(mut c) = self.shared.controls.lock() {
            *c = self.settings.amp.live();
        }
        if self.settings.audio != self.applied.audio {
            self.schedule_restart();
            return;
        }
        self.applied = self.settings.clone();
        self.settings.save();
    }

    fn device<'a>(list: &'a [DeviceInfo], name: &Option<String>) -> Option<&'a DeviceInfo> {
        match name {
            Some(n) => list.iter().find(|d| d.name == *n),
            None => None,
        }
    }

    fn update_meters(&mut self) {
        let (inp, out) = self.shared.take_peaks();
        let db = |p: f32| 20.0 * p.max(1e-5).log10();
        // Peak hold with a fall of about 20 dB a second at 20 frames a second.
        let fall = amp_ui::theme::meter::FALL_DB;
        self.meters.0 = db(inp).max(self.meters.0 - fall);
        for (level, peak) in self.meters.1.iter_mut().zip(out) {
            *level = db(peak).max(*level - fall);
        }
        let load = self.shared.take_load();
        self.cpu = load.max(self.cpu - amp_ui::theme::meter::LOAD_FALL);
    }

    fn status_bar(&self, ui: &mut egui::Ui) {
        let stream_error = self.shared.error.lock().ok().and_then(|e| e.clone());
        let error = self.engine_error.clone().or(stream_error);
        let dropouts = self
            .shared
            .dropouts
            .load(std::sync::atomic::Ordering::Relaxed);
        ui.horizontal_centered(|ui| {
            match (&self.engine, error) {
                (Some(engine), None) => {
                    let r = &engine.running;
                    let buffer = r
                        .buffer
                        .map_or("device buffer".to_string(), |b| format!("{b} samples"));
                    ui.label(
                        RichText::new(format!(
                            "Running: {} Hz, {buffer}, about {:.0} ms",
                            r.sample_rate, r.latency_ms
                        ))
                        .small()
                        .color(OK),
                    );
                    ui.label(
                        RichText::new(format!(
                            "·  In: {} (input {} of {})  ·  Out: {} (outputs {}–{})",
                            r.input,
                            self.settings.audio.input_channel + 1,
                            r.input_channels,
                            r.output,
                            self.settings.audio.output_channel + 1,
                            (self.settings.audio.output_channel + 2)
                                .min(r.output_channels as usize),
                        ))
                        .small()
                        .color(GREY),
                    );
                }
                (_, Some(err)) => {
                    ui.label(
                        RichText::new(format!("No audio: {err}"))
                            .small()
                            .color(ALERT),
                    );
                }
                (None, None) if self.pending_restart.is_some() => {
                    ui.label(RichText::new("Restarting audio…").small().color(GREY));
                }
                (None, None) => {}
            }
            if dropouts > 0 {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!(
                            "{dropouts} dropouts: if you hear clicks, choose a larger buffer"
                        ))
                        .small()
                        .color(ACCENT),
                    );
                });
            }
        });
    }

    fn audio_settings(&mut self, ui: &mut egui::Ui) {
        let a = &mut self.settings.audio;
        let device_combo = |ui: &mut egui::Ui,
                            id: &str,
                            list: &[DeviceInfo],
                            value: &mut Option<String>,
                            width: f32| {
            let shown = value.clone().unwrap_or_else(|| DEFAULT_DEVICE.into());
            egui::ComboBox::from_id_salt(id)
                .width(width)
                .selected_text(shown)
                .show_ui(ui, |ui| {
                    ui.selectable_value(value, None, DEFAULT_DEVICE);
                    for d in list {
                        ui.selectable_value(value, Some(d.name.clone()), &d.name);
                    }
                });
        };
        let in_dev = Self::device(&self.inputs, &a.input).cloned();
        let out_dev = Self::device(&self.outputs, &a.output).cloned();
        let running = self.engine.as_ref().map(|e| e.running.clone());
        // Channel counts: the chosen device's, else what the running default opened, else 2.
        let in_channels = in_dev
            .as_ref()
            .map(|d| d.channels)
            .or(running.as_ref().map(|r| r.input_channels))
            .unwrap_or(2)
            .max(1) as usize;
        let out_channels = out_dev
            .as_ref()
            .map(|d| d.channels)
            .or(running.as_ref().map(|r| r.output_channels))
            .unwrap_or(2)
            .max(1) as usize;

        egui::Grid::new("audio")
            .num_columns(6)
            .spacing([12.0, 8.0])
            .show(ui, |ui| {
                caption(ui, "INPUT DEVICE");
                device_combo(ui, "in-dev", &self.inputs, &mut a.input, 180.0);

                caption(ui, "OUTPUT DEVICE");
                device_combo(ui, "out-dev", &self.outputs, &mut a.output, 180.0);

                caption(ui, "SAMPLE RATE");
                let rates: Vec<u32> = audio::RATES
                    .iter()
                    .copied()
                    .filter(|r| in_dev.as_ref().is_none_or(|d| d.rates.contains(r)))
                    .filter(|r| out_dev.as_ref().is_none_or(|d| d.rates.contains(r)))
                    .collect();
                let shown = a
                    .sample_rate
                    .map_or("Device default".to_string(), |r| format!("{r} Hz"));
                egui::ComboBox::from_id_salt("rate")
                    .width(130.0)
                    .selected_text(shown)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut a.sample_rate, None, "Device default");
                        for r in rates {
                            ui.selectable_value(&mut a.sample_rate, Some(r), format!("{r} Hz"));
                        }
                    });
                ui.end_row();

                caption(ui, "GUITAR ON");
                egui::ComboBox::from_id_salt("in-ch")
                    .width(180.0)
                    .selected_text(format!("Input {}", a.input_channel + 1))
                    .show_ui(ui, |ui| {
                        for ch in 0..in_channels {
                            ui.selectable_value(
                                &mut a.input_channel,
                                ch,
                                format!("Input {}", ch + 1),
                            );
                        }
                    });

                caption(ui, "OUTPUTS");
                let pair = |first: usize| {
                    if first + 1 < out_channels {
                        format!("{}–{}", first + 1, first + 2)
                    } else {
                        format!("{}", first + 1)
                    }
                };
                egui::ComboBox::from_id_salt("out-ch")
                    .width(180.0)
                    .selected_text(pair(a.output_channel))
                    .show_ui(ui, |ui| {
                        for first in (0..out_channels).step_by(2) {
                            ui.selectable_value(&mut a.output_channel, first, pair(first));
                        }
                    });

                caption(ui, "BUFFER");
                egui::ComboBox::from_id_salt("buffer")
                    .width(130.0)
                    .selected_text(format!("{} samples", a.buffer))
                    .show_ui(ui, |ui| {
                        for b in BUFFERS {
                            ui.selectable_value(&mut a.buffer, b, format!("{b} samples"));
                        }
                    });
                ui.end_row();
            });
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            caption(ui, "OVERSAMPLING");
            for (i, rate) in (0..).zip(Oversampling::ALL) {
                ui.selectable_value(&mut self.settings.amp.oversampling, i, rate.name());
            }
            caption(ui, OVERSAMPLING_HINT);
        });
        // A device with fewer channels than the saved choice: fall back to the first.
        if a.input_channel >= in_channels {
            a.input_channel = 0;
        }
        if a.output_channel >= out_channels {
            a.output_channel = 0;
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if ui.button("Rescan devices").clicked() {
                self.rescan();
            }
            if ui.button("Restart audio").clicked() {
                self.schedule_restart();
            }
            ui.add_space(8.0);
            ui.label(
                RichText::new(
                    "Lower buffer: less latency, more CPU. If you hear clicks, raise it. \
                     macOS asks for microphone access the first time: allow it.",
                )
                .small()
                .color(GREY),
            );
        });
    }

    /// Take a finished calibration: set Input or Output and say what happened.
    fn collect_calibration(&mut self) {
        if let Some(result) = self.shared.levels.take_calibration() {
            let text = match result {
                Calibration::InputDb(db) => {
                    self.settings.amp.input_db = (db * 10.0).round() / 10.0;
                    format!("Input set to {db:+.1} dB")
                }
                Calibration::OutputChangeDb(db) => {
                    let (lo, hi) = amp_core::OUTPUT_DB_RANGE;
                    let k = self.settings.amp.model_mut(self.selected.amp).knobs_mut();
                    k.output_db = ((k.output_db + db) * 10.0)
                        .round()
                        .clamp(lo * 10.0, hi * 10.0)
                        / 10.0;
                    format!("Output changed by {db:+.1} dB")
                }
                Calibration::Silent => {
                    "No signal: check the input and play during the count".to_string()
                }
            };
            self.message = Some((text, Instant::now()));
        }
    }
}

/// The band a face's slider stands for, kept inside the equalizer's seven.
fn eq_band(i: u8) -> usize {
    usize::from(i).min(amp_core::eq::BANDS - 1)
}

/// The same for the amp's own equalizer and the five-band pedal.
fn amp_eq_band(i: u8) -> usize {
    usize::from(i).min(amp_core::AMP_EQ_BANDS - 1)
}

impl Host for App {
    fn value(&self, binding: Binding) -> f32 {
        let amp = &self.settings.amp;
        let sel = self.selected;
        let model = amp.model(sel.amp);
        let k = model.knobs();
        let pedal = amp.pedal(sel.pedal);
        let delay = amp.delay(sel.delay);
        let reverb = amp.reverb(sel.reverb);
        let modulation = amp.modulation(sel.modulation);
        let sim = &amp.sim_cabs[sel.sim_cab];
        match binding {
            Binding::Amp(AmpControl::LeadDrive) => model.lead_drive / 10.0,
            Binding::Amp(AmpControl::LeadMaster) => model.lead_master / 10.0,
            Binding::Amp(control) => k.knob(control) / 10.0,
            Binding::Channel => f32::from(u8::from(model.second().on)),
            Binding::SecondClean => f32::from(u8::from(model.second().clean)),
            Binding::Second(control) => model.second().knobs.knob(control) / 10.0,
            Binding::Third => f32::from(u8::from(model.bavarian_lead_ch3.on)),
            Binding::ThirdKnob(control) => model.bavarian_lead_ch3.knobs.knob(control) / 10.0,
            Binding::Structure => f32::from(u8::from(model.structure)),
            Binding::Boost => f32::from(u8::from(model.boost)),
            Binding::AmpEq(i) => binding.scale().travel(model.eq_db[amp_eq_band(i)]),
            Binding::Output => binding.scale().travel(k.output_db),
            Binding::SpeakerLoad => f32::from(u8::from(amp.speaker_load)),
            Binding::Jumped => f32::from(u8::from(model.jumped)),
            Binding::Vintage => f32::from(u8::from(model.vintage)),
            Binding::TubeRectifier => f32::from(u8::from(model.tube_rectifier)),
            Binding::Bright => binding.scale().travel(f32::from(k.bright)),
            Binding::LowInput => f32::from(u8::from(k.low_input)),
            Binding::PedalOn => f32::from(u8::from(pedal.on)),
            Binding::PedalType => binding.scale().travel(pedal.kind.index() as f32),
            Binding::PedalDrive => pedal.drive / 10.0,
            Binding::PedalTone => pedal.tone / 10.0,
            Binding::PedalBass => pedal.bass / 10.0,
            Binding::PedalLevel => pedal.level / 10.0,
            Binding::CabOn => f32::from(u8::from(amp.cab(sel.cab).0)),
            Binding::AmpOn => f32::from(u8::from(model.amp_on)),
            Binding::GateOn => f32::from(u8::from(amp.gate.on)),
            Binding::GateThreshold => binding.scale().travel(amp.gate.threshold_db),
            Binding::GateRelease => binding.scale().travel(amp.gate.release_ms),
            Binding::HighPassOn => f32::from(u8::from(amp.filters.high_pass)),
            Binding::HighPassHz => binding.scale().travel(amp.filters.high_pass_hz),
            Binding::LowPassOn => f32::from(u8::from(amp.filters.low_pass)),
            Binding::LowPassHz => binding.scale().travel(amp.filters.low_pass_hz),
            Binding::CabHighPassOn => f32::from(u8::from(amp.cab_filters[sel.cab].high_pass)),
            Binding::CabHighPassHz => binding
                .scale()
                .travel(amp.cab_filters[sel.cab].high_pass_hz),
            Binding::CabLowPassOn => f32::from(u8::from(amp.cab_filters[sel.cab].low_pass)),
            Binding::CabLowPassHz => binding.scale().travel(amp.cab_filters[sel.cab].low_pass_hz),
            Binding::NamOn => f32::from(u8::from(amp.nams[sel.nam].on)),
            Binding::NamInput => binding.scale().travel(amp.nams[sel.nam].input_db),
            Binding::NamOutput => binding.scale().travel(amp.nams[sel.nam].output_db),
            Binding::SimCabOn => f32::from(u8::from(sim.on)),
            Binding::SimCab(c) => binding.scale().travel(sim.values[c as usize]),
            Binding::SimCabHighPassOn => f32::from(u8::from(sim.filters.high_pass)),
            Binding::SimCabHighPassHz => binding.scale().travel(sim.filters.high_pass_hz),
            Binding::SimCabLowPassOn => f32::from(u8::from(sim.filters.low_pass)),
            Binding::SimCabLowPassHz => binding.scale().travel(sim.filters.low_pass_hz),
            Binding::OutEqOn => f32::from(u8::from(amp.eq.on)),
            Binding::OutEqBand(i) => binding.scale().travel(amp.eq.bands_db[eq_band(i)]),
            Binding::OutEqLevel => binding.scale().travel(amp.eq.level_db),
            Binding::EqOn => f32::from(u8::from(amp.eqs[sel.eq].on)),
            Binding::EqBand(i) => binding.scale().travel(amp.eqs[sel.eq].bands_db[eq_band(i)]),
            Binding::EqLevel => binding.scale().travel(amp.eqs[sel.eq].level_db),
            Binding::FiveBandOn => f32::from(u8::from(amp.five_bands[sel.five_band].on)),
            Binding::FiveBand(i) => binding
                .scale()
                .travel(amp.five_bands[sel.five_band].bands_db[amp_eq_band(i)]),
            Binding::FiveBandLevel => binding
                .scale()
                .travel(amp.five_bands[sel.five_band].level_db),
            Binding::ToneOn => f32::from(u8::from(amp.tones[sel.tone].on)),
            Binding::ToneBass => amp.tones[sel.tone].bass / 10.0,
            Binding::ToneMid => amp.tones[sel.tone].mid / 10.0,
            Binding::ToneTreble => amp.tones[sel.tone].treble / 10.0,
            Binding::ToneLevel => amp.tones[sel.tone].level / 10.0,
            Binding::DelayOn => f32::from(u8::from(delay.on)),
            Binding::DelayKind => binding
                .scale()
                .travel(face::delay_kind_index(delay.kind.into()) as f32),
            Binding::DelayTime => binding.scale().travel(delay.time_ms),
            Binding::DelayFeedback => delay.feedback / 10.0,
            Binding::DelayTone => delay.tone / 10.0,
            Binding::DelayMix => delay.mix / 10.0,
            Binding::ModOn => f32::from(u8::from(modulation.on)),
            Binding::ModKind => binding
                .scale()
                .travel(face::mod_kind_index(modulation.kind.into()) as f32),
            Binding::ModRate => binding.scale().travel(modulation.rate_hz),
            Binding::ModDepth => modulation.depth / 10.0,
            Binding::ModTone => modulation.tone / 10.0,
            Binding::ModMix => modulation.mix / 10.0,
            Binding::ModSwitch => f32::from(u8::from(modulation.switch)),
            Binding::ModVolume => modulation.volume / 10.0,
            Binding::ReverbOn => f32::from(u8::from(reverb.on)),
            Binding::ReverbType => binding.scale().travel(reverb.kind.index() as f32),
            Binding::ReverbDecay => reverb.decay / 10.0,
            Binding::ReverbTone => reverb.tone / 10.0,
            Binding::ReverbMix => reverb.mix / 10.0,
            Binding::SplitMode => f32::from(u8::from(amp.splits[sel.split].frequency)),
            Binding::SplitCrossover => binding.scale().travel(amp.splits[sel.split].crossover_hz),
            Binding::SplitLeft => binding.scale().travel(amp.splits[sel.split].left_db),
            Binding::SplitRight => binding.scale().travel(amp.splits[sel.split].right_db),
            Binding::SplitLeftPathLevel => binding
                .scale()
                .travel(amp.splits[sel.split].left_path.level_db),
            Binding::SplitLeftPathPan => {
                binding.scale().travel(amp.splits[sel.split].left_path.pan)
            }
            Binding::PathLevel(row) => amp
                .paths
                .get(row as usize)
                .map_or(0.0, |p| binding.scale().travel(p.level_db)),
            Binding::PathPan(row) => amp
                .paths
                .get(row as usize)
                .map_or(0.5, |p| binding.scale().travel(p.pan)),
        }
    }

    fn default_value(&self, binding: Binding) -> f32 {
        binding.default_travel()
    }

    fn begin(&mut self, _: Binding) {}

    fn set(&mut self, binding: Binding, value: f32) {
        let sel = self.selected;
        let amp = &mut self.settings.amp;
        let knob = (value * 10.0).clamp(0.0, 10.0);
        let on = value > 0.5;
        match binding {
            Binding::Amp(AmpControl::LeadDrive) => amp.model_mut(sel.amp).lead_drive = knob,
            Binding::Amp(AmpControl::LeadMaster) => amp.model_mut(sel.amp).lead_master = knob,
            Binding::Amp(control) => {
                if let Some(k) = amp.model_mut(sel.amp).knobs_mut().knob_mut(control) {
                    *k = knob;
                }
            }
            Binding::Channel => amp.model_mut(sel.amp).second_mut().on = on,
            Binding::SecondClean => amp.model_mut(sel.amp).second_mut().clean = on,
            Binding::Third => amp.model_mut(sel.amp).bavarian_lead_ch3.on = on,
            Binding::ThirdKnob(control) => {
                let third = &mut amp.model_mut(sel.amp).bavarian_lead_ch3;
                if let Some(k) = third.knobs.knob_mut(control) {
                    *k = knob;
                }
            }
            Binding::Structure => amp.model_mut(sel.amp).structure = on,
            Binding::Boost => amp.model_mut(sel.amp).boost = on,
            Binding::Second(control) => {
                if let Some(k) = amp.model_mut(sel.amp).second_mut().knobs.knob_mut(control) {
                    *k = knob;
                }
            }
            Binding::AmpEq(i) => {
                amp.model_mut(sel.amp).eq_db[amp_eq_band(i)] = binding.scale().plain(value)
            }
            Binding::Output => {
                amp.model_mut(sel.amp).knobs_mut().output_db = binding.scale().plain(value);
            }
            Binding::SpeakerLoad => amp.speaker_load = on,
            Binding::Jumped => amp.model_mut(sel.amp).jumped = on,
            Binding::Vintage => amp.model_mut(sel.amp).vintage = on,
            Binding::TubeRectifier => amp.model_mut(sel.amp).tube_rectifier = on,
            Binding::Bright => {
                amp.model_mut(sel.amp).knobs_mut().bright = binding.scale().plain(value) as u8
            }
            Binding::LowInput => amp.model_mut(sel.amp).knobs_mut().low_input = on,
            Binding::PedalOn => amp.pedal_mut(sel.pedal).on = on,
            Binding::PedalType => {
                amp.pedal_mut(sel.pedal).kind =
                    PedalType::from_index(binding.scale().plain(value) as usize)
            }
            Binding::PedalDrive => amp.pedal_mut(sel.pedal).drive = knob,
            Binding::PedalTone => amp.pedal_mut(sel.pedal).tone = knob,
            Binding::PedalBass => amp.pedal_mut(sel.pedal).bass = knob,
            Binding::PedalLevel => amp.pedal_mut(sel.pedal).level = knob,
            Binding::CabOn => *amp.cab_on_mut(sel.cab) = on,
            Binding::AmpOn => amp.model_mut(sel.amp).amp_on = on,
            Binding::GateOn => amp.gate.on = on,
            Binding::GateThreshold => amp.gate.threshold_db = binding.scale().plain(value),
            Binding::GateRelease => amp.gate.release_ms = binding.scale().plain(value),
            Binding::HighPassOn => amp.filters.high_pass = on,
            Binding::HighPassHz => amp.filters.high_pass_hz = binding.scale().plain(value),
            Binding::LowPassOn => amp.filters.low_pass = on,
            Binding::LowPassHz => amp.filters.low_pass_hz = binding.scale().plain(value),
            Binding::CabHighPassOn => amp.cab_filters[sel.cab].high_pass = on,
            Binding::CabHighPassHz => {
                amp.cab_filters[sel.cab].high_pass_hz = binding.scale().plain(value)
            }
            Binding::CabLowPassOn => amp.cab_filters[sel.cab].low_pass = on,
            Binding::CabLowPassHz => {
                amp.cab_filters[sel.cab].low_pass_hz = binding.scale().plain(value)
            }
            Binding::NamOn => amp.nams[sel.nam].on = on,
            Binding::NamInput => amp.nams[sel.nam].input_db = binding.scale().plain(value),
            Binding::NamOutput => amp.nams[sel.nam].output_db = binding.scale().plain(value),
            Binding::SimCabOn => amp.sim_cabs[sel.sim_cab].on = on,
            Binding::SimCab(c) => {
                amp.sim_cabs[sel.sim_cab].values[c as usize] = binding.scale().plain(value)
            }
            Binding::SimCabHighPassOn => amp.sim_cabs[sel.sim_cab].filters.high_pass = on,
            Binding::SimCabHighPassHz => {
                amp.sim_cabs[sel.sim_cab].filters.high_pass_hz = binding.scale().plain(value)
            }
            Binding::SimCabLowPassOn => amp.sim_cabs[sel.sim_cab].filters.low_pass = on,
            Binding::SimCabLowPassHz => {
                amp.sim_cabs[sel.sim_cab].filters.low_pass_hz = binding.scale().plain(value)
            }
            Binding::OutEqOn => amp.eq.on = on,
            Binding::OutEqBand(i) => amp.eq.bands_db[eq_band(i)] = binding.scale().plain(value),
            Binding::OutEqLevel => amp.eq.level_db = binding.scale().plain(value),
            Binding::EqOn => amp.eqs[sel.eq].on = on,
            Binding::EqBand(i) => {
                amp.eqs[sel.eq].bands_db[eq_band(i)] = binding.scale().plain(value)
            }
            Binding::EqLevel => amp.eqs[sel.eq].level_db = binding.scale().plain(value),
            Binding::FiveBandOn => amp.five_bands[sel.five_band].on = on,
            Binding::FiveBand(i) => {
                amp.five_bands[sel.five_band].bands_db[amp_eq_band(i)] =
                    binding.scale().plain(value)
            }
            Binding::FiveBandLevel => {
                amp.five_bands[sel.five_band].level_db = binding.scale().plain(value)
            }
            Binding::ToneOn => amp.tones[sel.tone].on = on,
            Binding::ToneBass => amp.tones[sel.tone].bass = knob,
            Binding::ToneMid => amp.tones[sel.tone].mid = knob,
            Binding::ToneTreble => amp.tones[sel.tone].treble = knob,
            Binding::ToneLevel => amp.tones[sel.tone].level = knob,
            Binding::DelayOn => amp.delay_mut(sel.delay).on = on,
            Binding::DelayKind => {
                amp.delay_mut(sel.delay).kind =
                    face::delay_kind_at(binding.scale().plain(value)).into();
            }
            Binding::DelayTime => amp.delay_mut(sel.delay).time_ms = binding.scale().plain(value),
            Binding::DelayFeedback => amp.delay_mut(sel.delay).feedback = knob,
            Binding::DelayTone => amp.delay_mut(sel.delay).tone = knob,
            Binding::DelayMix => amp.delay_mut(sel.delay).mix = knob,
            Binding::ModOn => amp.modulation_mut(sel.modulation).on = on,
            Binding::ModKind => {
                amp.modulation_mut(sel.modulation).kind =
                    face::mod_kind_at(binding.scale().plain(value)).into();
            }
            Binding::ModRate => {
                amp.modulation_mut(sel.modulation).rate_hz = binding.scale().plain(value);
            }
            Binding::ModDepth => amp.modulation_mut(sel.modulation).depth = knob,
            Binding::ModTone => amp.modulation_mut(sel.modulation).tone = knob,
            Binding::ModMix => amp.modulation_mut(sel.modulation).mix = knob,
            Binding::ModSwitch => amp.modulation_mut(sel.modulation).switch = on,
            Binding::ModVolume => amp.modulation_mut(sel.modulation).volume = knob,
            Binding::ReverbOn => amp.reverb_mut(sel.reverb).on = on,
            Binding::ReverbType => {
                amp.reverb_mut(sel.reverb).kind =
                    ReverbType::from_index(binding.scale().plain(value) as usize)
            }
            Binding::ReverbDecay => amp.reverb_mut(sel.reverb).decay = knob,
            Binding::ReverbTone => amp.reverb_mut(sel.reverb).tone = knob,
            Binding::ReverbMix => amp.reverb_mut(sel.reverb).mix = knob,
            Binding::SplitMode => amp.splits[sel.split].frequency = on,
            Binding::SplitCrossover => {
                amp.splits[sel.split].crossover_hz = binding.scale().plain(value)
            }
            Binding::SplitLeft => amp.splits[sel.split].left_db = binding.scale().plain(value),
            Binding::SplitRight => amp.splits[sel.split].right_db = binding.scale().plain(value),
            Binding::SplitLeftPathLevel => {
                amp.splits[sel.split].left_path.level_db = binding.scale().plain(value)
            }
            Binding::SplitLeftPathPan => {
                amp.splits[sel.split].left_path.pan = binding.scale().plain(value)
            }
            Binding::PathLevel(row) => {
                if let Some(p) = amp.paths.get_mut(row as usize) {
                    p.level_db = binding.scale().plain(value);
                }
            }
            Binding::PathPan(row) => {
                if let Some(p) = amp.paths.get_mut(row as usize) {
                    p.pan = binding.scale().plain(value);
                }
            }
        }
    }

    fn end(&mut self, _: Binding) {}

    fn select(&mut self, block: BlockId) {
        let copy = usize::from(block.copy);
        match block.kind {
            BlockKind::Overdrive => self.selected.pedal = copy,
            BlockKind::Amp => self.selected.amp = copy,
            BlockKind::Cab => self.selected.cab = copy,
            BlockKind::SimCab => self.selected.sim_cab = copy,
            BlockKind::Nam => self.selected.nam = copy,
            BlockKind::Delay => self.selected.delay = copy,
            BlockKind::Modulation => self.selected.modulation = copy,
            BlockKind::Eq => self.selected.eq = copy,
            BlockKind::Tone => self.selected.tone = copy,
            BlockKind::FiveBand => self.selected.five_band = copy,
            BlockKind::Split => self.selected.split = copy,
            BlockKind::Reverb => self.selected.reverb = copy,
        }
    }

    fn archetype(&self) -> Archetype {
        self.settings.amp.model(self.selected.amp).style.archetype()
    }

    fn set_archetype(&mut self, archetype: Archetype) {
        self.settings.amp.model_mut(self.selected.amp).style = archetype.into();
    }

    fn grid(&self) -> Grid {
        self.settings.amp.grid()
    }

    fn set_grid(&mut self, grid: Grid) {
        self.settings.amp.set_grid(grid);
    }

    fn files(&self, kind: BlockKind) -> &[String] {
        match kind {
            BlockKind::Nam => &self.nams,
            _ => &self.irs,
        }
    }

    fn file(&self, kind: BlockKind) -> String {
        match kind {
            BlockKind::Nam => self.settings.amp.nams[self.selected.nam].file.clone(),
            _ => self.settings.amp.cab(self.selected.cab).1.to_owned(),
        }
    }

    fn select_file(&mut self, kind: BlockKind, name: &str) {
        let file = match kind {
            BlockKind::Nam => &mut self.settings.amp.nams[self.selected.nam].file,
            _ => self.settings.amp.cab_ir_mut(self.selected.cab),
        };
        *file = name.to_owned();
    }

    /// Loads the files again too: one that was missing may be there now.
    fn rescan_files(&mut self, kind: BlockKind) {
        match kind {
            BlockKind::Nam => {
                self.nams = amp_ir::list_nams(&self.nam_dir);
                self.load_nams();
            }
            _ => {
                self.irs = amp_ir::list_irs(&self.ir_dir);
                self.load_irs();
            }
        }
    }

    fn open_folder(&self, kind: BlockKind) {
        amp_ir::reveal(match kind {
            BlockKind::Nam => &self.nam_dir,
            _ => &self.ir_dir,
        });
    }

    fn file_status(&self, kind: BlockKind) -> String {
        match kind {
            BlockKind::Nam if self.nams.is_empty() => {
                format!(
                    "No capture yet: put .nam files in {}",
                    self.nam_dir.display()
                )
            }
            BlockKind::Nam => self.shared.nams[self.selected.nam].status(),
            _ if self.irs.is_empty() => {
                format!("No IR yet: put .wav files in {}", self.ir_dir.display())
            }
            _ => self.shared.cabs[self.selected.cab].status(),
        }
    }
}

fn caption(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).small().color(GREY));
}

fn db_slider(ui: &mut egui::Ui, value: &mut f32, range: RangeInclusive<f32>, default: f32) {
    ui.spacing_mut().slider_width = SLIDER_WIDTH;
    let response = ui
        .add(
            egui::Slider::new(value, range)
                .step_by(0.1)
                .fixed_decimals(1)
                .suffix(" dB"),
        )
        .on_hover_text("Double-click to reset");
    if response.double_clicked() {
        *value = default;
    }
}

fn auto_button(
    ui: &mut egui::Ui,
    state: CalibrationState,
    hover: &str,
    message: &mut Option<(String, Instant)>,
    start: impl FnOnce(),
) {
    let label = match state {
        CalibrationState::Listening(progress) => format!(
            "Play! {:.0} s",
            amp_core::CALIBRATION_SECONDS * (1.0 - progress)
        ),
        _ => "AUTO".to_string(),
    };
    if ui
        .button(RichText::new(label).color(ACCENT))
        .on_hover_text(hover)
        .clicked()
    {
        *message = None;
        start();
    }
}

fn meter(ui: &mut egui::Ui, label: &str, level: f32) {
    amp_ui_egui::meter(ui, level, egui::vec2(96.0, 14.0));
    caption(ui, label);
}

/// The output's two sides, left above right, in the space of one meter.
fn stereo_meter(ui: &mut egui::Ui, label: &str, levels: [f32; 2]) {
    let size = egui::vec2(112.0, 31.0);
    ui.allocate_ui_with_layout(size, egui::Layout::top_down(egui::Align::Max), |ui| {
        ui.spacing_mut().item_spacing = egui::vec2(4.0, 3.0);
        for (side, level) in ["L", "R"].into_iter().zip(levels) {
            let row = egui::vec2(size.x, 14.0);
            let layout = egui::Layout::right_to_left(egui::Align::Center);
            ui.allocate_ui_with_layout(row, layout, |ui| meter(ui, side, level));
        }
    });
    caption(ui, label);
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        for cab in &self.shared.cabs {
            cab.collect();
        }
        for nam in &self.shared.nams {
            nam.collect();
        }
        self.collect_calibration();
        self.update_meters();
        if let (Some(sync), Some(bar)) = (&mut self.sync, &mut self.presets) {
            bar.files_changed(&sync.tick());
        }

        let in_state = self.shared.levels.state();
        let out_state = self.shared.levels.output_state();
        if matches!(in_state, CalibrationState::Listening(_))
            || matches!(out_state, CalibrationState::Listening(_))
        {
            ctx.request_repaint();
        }

        let bar_frame = egui::Frame::new()
            .fill(BLACK)
            .inner_margin(egui::Margin::symmetric(MARGIN as i8, 0));

        egui::Panel::top("input")
            .exact_size(BAR_H)
            .frame(bar_frame)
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
                    db_slider(
                        ui,
                        &mut self.settings.amp.input_db,
                        -12.0..=30.0,
                        DEFAULT_INPUT_DB,
                    );
                    auto_button(
                        ui,
                        in_state,
                        "Listen for a few seconds and set Input: strum as hard as you play",
                        &mut self.message,
                        || self.shared.levels.start_calibration(),
                    );
                    let note = match &self.message {
                        Some((text, at)) if at.elapsed() < MESSAGE_TIME => Some(text.clone()),
                        _ => None,
                    };
                    if let Some(note) = note {
                        ui.label(RichText::new(note).small().color(ACCENT));
                    }
                    // Right to left: added from the window's edge inwards.
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if self.sync.as_mut().is_some_and(|sync| sync.avatar(ui)) {
                            self.dialog.open = !self.dialog.open;
                        }
                        let label = RichText::new("Settings").color(if self.dialog.open {
                            ACCENT
                        } else {
                            WHITE
                        });
                        if ui.button(label).clicked() {
                            self.dialog.open = !self.dialog.open;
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
                        amp_ui_egui::limit_lamp(ui, self.shared.levels.take_held());
                        stereo_meter(ui, "OUT", self.meters.1);
                        ui.add_space(8.0);
                        meter(ui, "IN", self.meters.0);
                        ui.add_space(12.0);
                        amp_ui_egui::load_meter(ui, self.cpu, egui::vec2(56.0, 14.0))
                            .on_hover_text(
                                "Audio CPU: time spent processing over the time each buffer \
                                 lasts. Near 100% the sound drops out.",
                            );
                        caption(ui, "CPU");
                    });
                });
            });

        egui::Panel::top("status")
            .exact_size(STATUS_H)
            .frame(bar_frame)
            .show(ui, |ui| self.status_bar(ui));

        egui::Panel::bottom("output")
            .exact_size(BAR_H)
            .frame(bar_frame)
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    caption(ui, "SPEAKER LOAD");
                    ui.checkbox(&mut self.settings.amp.speaker_load, "")
                        .on_hover_text("Off when a real cabinet follows the amp");
                    ui.add_space(24.0);
                    caption(ui, "OUTPUT");
                    let amp = self.selected.amp;
                    let output_db = &mut self.settings.amp.model_mut(amp).knobs_mut().output_db;
                    db_slider(
                        ui,
                        output_db,
                        amp_core::OUTPUT_DB_RANGE.0..=amp_core::OUTPUT_DB_RANGE.1,
                        0.0,
                    );
                    auto_button(
                        ui,
                        out_state,
                        "Listen for a few seconds and set Output to the common level: \
                         play as you will play",
                        &mut self.message,
                        || self.shared.levels.start_output_calibration(),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let left_to_right = egui::Layout::left_to_right(egui::Align::Center);
                        if let Some(mut bar) = self.presets.take() {
                            let selected = self.selected;
                            let folder = ui.with_layout(left_to_right, |ui| bar.quick(ui, self));
                            if let Some(dir) = folder.inner {
                                amp_ir::reveal(&dir);
                            }
                            self.selected = selected;
                            self.presets = Some(bar);
                        }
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
            .frame(egui::Frame::new().fill(BLACK).inner_margin(MARGIN))
            .show(ui, |ui| amp_ui_egui::chain(ui, self));

        self.tuner.show(&ctx, &self.shared.levels);
        self.metronome.show(&ctx, &self.shared.levels);
        let mut dialog = std::mem::take(&mut self.dialog);
        dialog.show(&ctx, |ui| {
            self.audio_settings(ui);
            if let Some(sync) = &mut self.sync {
                ui.add_space(8.0);
                ui.separator();
                ui.add_space(6.0);
                sync.show(ui);
            }
        });
        self.dialog = dialog;

        self.apply();
        if self.restart_due(Instant::now()) {
            self.start_engine();
        }
        // Also wakes the window up in time for a pending restart.
        ctx.request_repaint_after(Duration::from_millis(50));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use amp_core::SimControl;
    use settings::Style;

    fn test_app() -> App {
        let settings = Settings::default();
        let shared = Arc::new(Shared::new(settings.amp.live()));
        App {
            applied: settings.clone(),
            settings,
            message: None,
            shared,
            engine: None,
            engine_error: None,
            inputs: Vec::new(),
            outputs: Vec::new(),
            ir_dir: PathBuf::from("."),
            irs: vec!["cab.wav".to_owned()],
            nam_dir: PathBuf::from("."),
            nams: Vec::new(),
            dialog: amp_ui_egui::Dialog::default(),
            tuner: amp_ui_egui::TunerWindow::default(),
            metronome: amp_ui_egui::MetronomeWindow::default(),
            pending_restart: None,
            meters: (-90.0, [-90.0; 2]),
            cpu: 0.0,
            selected: Selected::default(),
            presets: None,
            sync: None,
        }
    }

    #[test]
    fn audio_change_stops_streams_and_restarts_later() {
        let mut app = test_app();
        app.engine_error = Some("old error".to_owned());
        app.settings.audio.buffer = 512;
        app.settings.amp.input_db = -3.0;
        app.apply();

        // Streams stopped, stale error gone, restart scheduled after the settle delay.
        assert!(app.engine.is_none());
        assert!(app.engine_error.is_none());
        let at = app.pending_restart.expect("restart scheduled");
        assert_eq!(app.applied, app.settings);
        // A control moved in the same frame still reaches the audio thread.
        assert_eq!(
            *app.shared.controls.lock().unwrap(),
            app.settings.amp.live()
        );

        assert!(!app.restart_due(at - Duration::from_millis(1)));
        assert!(app.restart_due(at));
        assert!(app.pending_restart.is_none());
        assert!(!app.restart_due(at + RESTART_DELAY));
    }

    #[test]
    fn rapid_audio_changes_push_the_restart_back() {
        let mut app = test_app();
        app.settings.audio.buffer = 256;
        app.apply();
        let first = app.pending_restart.unwrap();
        std::thread::sleep(Duration::from_millis(5));
        app.settings.audio.buffer = 512;
        app.apply();
        let second = app.pending_restart.unwrap();
        assert!(second > first);
        assert!(!app.restart_due(first));
    }

    #[test]
    fn host_updates_knobs_archetype_grid_and_ir() {
        let mut app = test_app();
        assert_eq!(app.archetype(), Archetype::AmericanClean);

        app.set_archetype(Archetype::ModernHighGain);
        assert_eq!(app.archetype(), Archetype::ModernHighGain);

        app.set(Binding::Amp(AmpControl::Gain), 0.75);
        assert!((app.value(Binding::Amp(AmpControl::Gain)) - 0.75).abs() < 1e-6);
        assert!((app.settings.amp.model.modern.gain - 7.5).abs() < 1e-5);

        // Switching style preserves each style's own knobs.
        app.set_archetype(Archetype::BritishCrunch);
        assert!((app.value(Binding::Amp(AmpControl::Gain)) - 0.5).abs() < 1e-6);

        app.set(Binding::PedalOn, 1.0);
        assert!(app.settings.amp.pedal.on);
        assert!(app.settings.amp.live().rig.pedals[0].on);

        let mut grid = app.grid();
        assert!(grid.remove(0, 0));
        app.set_grid(grid);
        assert!(!app.grid().contains(BlockId::new(BlockKind::Overdrive, 0)));
        assert!(!app.settings.amp.live().rig.pedals[0].on);

        // The gate and the filters, in their own units.
        app.set(Binding::GateOn, 1.0);
        let hz = Binding::HighPassHz.scale();
        app.set(Binding::HighPassHz, hz.travel(120.0));
        assert!((app.settings.amp.filters.high_pass_hz - 120.0).abs() < 0.01);
        assert!(app.settings.amp.live().rig.gate.on);
        // Out of the grid, the In block's gate is off.
        let mut grid = app.grid();
        grid.set_input(false);
        app.set_grid(grid);
        assert!(!app.settings.amp.live().rig.gate.on);

        app.select_file(BlockKind::Cab, "cab.wav");
        assert_eq!(app.file(BlockKind::Cab), "cab.wav");
    }

    /// Bindings follow the selected copy: the second amp and pedal have their own settings.
    #[test]
    fn host_selects_copies() {
        let mut app = test_app();
        app.select(BlockId::new(BlockKind::Amp, 1));
        app.set_archetype(Archetype::BritishLead);
        app.set(Binding::Amp(AmpControl::Gain), 0.9);
        app.select(BlockId::new(BlockKind::Overdrive, 3));
        app.set(Binding::PedalOn, 1.0);
        app.select(BlockId::new(BlockKind::Cab, 1));
        app.select_file(BlockKind::Cab, "cab.wav");
        app.set(Binding::CabOn, 0.0);

        let amp = &app.settings.amp;
        assert_eq!(amp.amp2.style, Style::Lead);
        assert!((amp.amp2.lead.gain - 9.0).abs() < 1e-5);
        assert_eq!(amp.model.style, Style::Clean);
        assert!(amp.more_pedals[2].on && !amp.pedal.on);
        assert_eq!(amp.cab2_ir, "cab.wav");
        assert!(!amp.cab2 && amp.cab);

        // The Cab block is one of its own: the IR blocks keep their switch.
        app.select(BlockId::new(BlockKind::SimCab, 1));
        app.set(Binding::SimCab(SimControl::Back), 1.0);
        app.set(Binding::SimCabOn, 0.0);
        let amp = &app.settings.amp;
        assert_eq!(amp.sim_cabs[1].values[SimControl::Back as usize], 2.0);
        assert!(!amp.sim_cabs[1].on && amp.sim_cabs[0].on && amp.cab);

        app.select(BlockId::new(BlockKind::Amp, 0));
        assert_eq!(app.archetype(), Archetype::AmericanClean);
    }
}
