//! Every block of the grid, run the way the grid draws them: the gate first, then column by
//! column, with branches splitting off the main row and merging back, each path at its level
//! and pan. The plugin and the app share it.
//!
//! A row is mono until a block makes it stereo, and a mono row runs one side only: a chain with
//! nothing stereo in it costs what it did when every block was mono.

use amp_core::{
    AMP_EQ_BANDS, Amp, Controls, DEFAULT_INPUT_DB, Delay, DelayControls, EqControls, Factor, Fader,
    FilterControls, GateControls, GraphicEq, Modulation, ModulationControls, NamControls,
    NoiseGate, OutFilters, OverdriveControls, Oversampling, PathControls, Pedal, Reverb,
    ReverbControls, SimCab, Smoothed, Speaker, SplitControls, Splitter, ToneEq, ToneEqControls,
};
use amp_ui::{BlockId, BlockKind, Grid, Side, Step, Wires, grid::MAX_ROWS};

use crate::nam::Capture;
use crate::{CabStage, FileStage};

/// The rig works in chunks of at most this many samples.
pub const RIG_BLOCK: usize = 512;

/// Fade out before a new grid and fade in after it, in ms.
const DUCK_DOWN_MS: f32 = 5.0;
const DUCK_UP_MS: f32 = 10.0;
const TRIM_MS: f32 = 20.0;

/// Copies of each kind of block the rig holds ([`BlockKind::copies`]).
pub const PEDALS: usize = BlockKind::Overdrive.copies() as usize;
pub const AMPS: usize = BlockKind::Amp.copies() as usize;
pub const CABS: usize = BlockKind::Cab.copies() as usize;
pub const SIM_CABS: usize = BlockKind::SimCab.copies() as usize;
/// The rig's convolvers: the IR blocks' first, then the simulated cabinets'.
pub const CAB_STAGES: usize = CABS + SIM_CABS;
pub const DELAYS: usize = BlockKind::Delay.copies() as usize;
pub const REVERBS: usize = BlockKind::Reverb.copies() as usize;
pub const MODULATIONS: usize = BlockKind::Modulation.copies() as usize;
pub const NAMS: usize = BlockKind::Nam.copies() as usize;
pub const EQS: usize = BlockKind::Eq.copies() as usize;
pub const TONES: usize = BlockKind::Tone.copies() as usize;
pub const FIVE_BANDS: usize = BlockKind::FiveBand.copies() as usize;
pub const SPLITS: usize = BlockKind::Split.copies() as usize;

/// Everything the rig's blocks are set to, as the audio thread needs it. Each copy of a block
/// has its own controls, indexed by [`amp_ui::BlockId::copy`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RigControls {
    /// The In block's noise gate, before every block.
    pub gate: GateControls,
    /// Input trim in dB, shared by every pedal and amp: brings the interface to a guitar's
    /// volts.
    pub input_db: f32,
    /// The internal rate of every pedal and amp.
    pub oversampling: Oversampling,
    pub pedals: [OverdriveControls; PEDALS],
    /// Each amp's controls. Their gate, overdrive and Input are not read: the rig's own count.
    pub amps: [Controls; AMPS],
    /// Each convolver's, in [`CAB_STAGES`]' order.
    pub cabs_on: [bool; CAB_STAGES],
    /// What each simulated cabinet loads the amp before it with ([`amp_core::SimCab::load`]).
    pub cab_loads: [Speaker; SIM_CABS],
    /// Each cabinet's own filters (off with the cabinet).
    pub cab_filters: [FilterControls; CAB_STAGES],
    pub nams: [NamControls; NAMS],
    pub delays: [DelayControls; DELAYS],
    pub reverbs: [ReverbControls; REVERBS],
    pub modulations: [ModulationControls; MODULATIONS],
    /// The EQ blocks.
    pub eqs: [EqControls; EQS],
    /// The three-band tone EQ pedals.
    pub tones: [ToneEqControls; TONES],
    /// The five-band EQ pedals.
    pub five_bands: [EqControls<AMP_EQ_BANDS>; FIVE_BANDS],
    pub splits: [SplitControls; SPLITS],
    /// The Out block's equalizer, before its filters.
    pub eq: EqControls,
    pub filters: FilterControls,
    /// Each row's level and pan where it merges (the main row's at Out).
    pub paths: [PathControls; MAX_ROWS],
}

impl Default for RigControls {
    fn default() -> Self {
        Self {
            gate: GateControls::default(),
            input_db: DEFAULT_INPUT_DB,
            oversampling: Oversampling::default(),
            pedals: [OverdriveControls::default(); PEDALS],
            amps: [Controls::default(); AMPS],
            cabs_on: [true; CAB_STAGES],
            cab_loads: [SimCab::default().load(); SIM_CABS],
            cab_filters: [FilterControls::default(); CAB_STAGES],
            nams: [NamControls::default(); NAMS],
            delays: [DelayControls::default(); DELAYS],
            reverbs: [ReverbControls::default(); REVERBS],
            modulations: [ModulationControls::default(); MODULATIONS],
            eqs: [EqControls::default(); EQS],
            tones: [ToneEqControls::default(); TONES],
            five_bands: [EqControls::default(); FIVE_BANDS],
            splits: [SplitControls::default(); SPLITS],
            eq: EqControls::default(),
            filters: FilterControls::default(),
            paths: [PathControls::default(); MAX_ROWS],
        }
    }
}

pub struct Rig {
    pub gate: NoiseGate,
    pub pedals: [Pedal; PEDALS],
    pub amps: [Amp; AMPS],
    /// Each cabinet's convolver; the caller loads their IRs.
    pub cabs: [CabStage; CAB_STAGES],
    /// Each NAM block's capture; the caller loads their files.
    pub nams: [FileStage<Capture>; NAMS],
    /// Of a block that can be stereo, the left (or mono) side and the right.
    pub delays: [[Delay; 2]; DELAYS],
    /// The loudest each delay's input has been since [`LevelStage::protect`](crate::LevelStage::protect) last took it.
    pub(crate) delay_peaks: [f32; DELAYS],
    pub reverbs: [Reverb; REVERBS],
    pub modulations: [[Modulation; 2]; MODULATIONS],
    pub eqs: [[GraphicEq; 2]; EQS],
    pub tones: [[ToneEq; 2]; TONES],
    pub five_bands: [[GraphicEq<AMP_EQ_BANDS>; 2]; FIVE_BANDS],
    splitters: [Splitter; SPLITS],
    cabs_on: [bool; CAB_STAGES],
    cab_loads: [Speaker; SIM_CABS],
    pushed_by: [Option<usize>; SIM_CABS],
    sample_rate: f32,
    oversampling: Oversampling,
    nam_controls: [NamControls; NAMS],
    /// The window's Input and Output, which the captures follow. Output is the first amp's: a
    /// capture stands in for it.
    nam_levels: (f32, f32),
    /// Input and Output for a chain where no amp applies them ([`Self::trim_gain`]).
    trim: Smoothed,
    /// The Out block's equalizer and filters, left and right.
    out_eq: [GraphicEq; 2],
    out_filters: [OutFilters; 2],
    faders: [Fader; MAX_ROWS],
    /// The left path's of each Split, where it meets the right one again.
    lefts: [Fader; SPLITS],
    paths: [PathControls; MAX_ROWS],
    /// Each branch's signal, or its left side (row 0, the main row, runs in the caller's buffer).
    branches: [Vec<f32>; MAX_ROWS],
    /// Each row's right side, while it is stereo.
    rights: [Vec<f32>; MAX_ROWS],
    /// The stereo bus at Out.
    out: [Vec<f32>; 2],
    /// The grid in use. A new one is not run at once: the output fades down on the old one, the
    /// blocks are cleared (what they hold belongs to the old order) and it fades up.
    active: Option<Grid>,
    /// Where `active` is stereo.
    wires: Wires,
    next: Option<Grid>,
    /// Controls that wait for the same fade: an amp's style change rebuilds its stages.
    held: Option<RigControls>,
    /// Output gain of that fade, and its step per sample down and up.
    duck: f32,
    duck_down: f32,
    duck_up: f32,
}

impl Rig {
    /// Off the audio thread: allocates every buffer.
    pub fn new(sample_rate: f32) -> Self {
        let mut rig = Self {
            gate: NoiseGate::new(sample_rate),
            pedals: std::array::from_fn(|_| Pedal::new(sample_rate)),
            amps: std::array::from_fn(|_| Amp::new(sample_rate)),
            cabs: std::array::from_fn(|_| CabStage::new(sample_rate, RIG_BLOCK)),
            nams: std::array::from_fn(|_| FileStage::new(sample_rate, RIG_BLOCK)),
            delays: std::array::from_fn(|_| pair(|| Delay::new(sample_rate))),
            delay_peaks: [0.0; DELAYS],
            reverbs: std::array::from_fn(|_| Reverb::new(sample_rate)),
            modulations: std::array::from_fn(|_| pair(|| Modulation::new(sample_rate))),
            eqs: std::array::from_fn(|_| pair(|| GraphicEq::new(sample_rate))),
            tones: std::array::from_fn(|_| pair(|| ToneEq::new(sample_rate))),
            five_bands: std::array::from_fn(|_| pair(|| GraphicEq::five_band(sample_rate))),
            splitters: std::array::from_fn(|_| Splitter::new(sample_rate)),
            cabs_on: [true; CAB_STAGES],
            cab_loads: [SimCab::default().load(); SIM_CABS],
            pushed_by: [None; SIM_CABS],
            sample_rate,
            oversampling: Oversampling::default(),
            nam_controls: [NamControls::default(); NAMS],
            nam_levels: (0.0, 0.0),
            trim: Smoothed::new(1.0, TRIM_MS, sample_rate),
            out_eq: std::array::from_fn(|_| GraphicEq::new(sample_rate)),
            out_filters: std::array::from_fn(|_| OutFilters::new(sample_rate)),
            faders: std::array::from_fn(|_| Fader::new(sample_rate)),
            lefts: std::array::from_fn(|_| Fader::new(sample_rate)),
            paths: [PathControls::default(); MAX_ROWS],
            rights: std::array::from_fn(|_| vec![0.0; RIG_BLOCK]),
            branches: std::array::from_fn(|_| vec![0.0; RIG_BLOCK]),
            out: std::array::from_fn(|_| vec![0.0; RIG_BLOCK]),
            active: None,
            wires: Wires::default(),
            next: None,
            held: None,
            duck: 1.0,
            duck_down: 0.0,
            duck_up: 0.0,
        };
        rig.set_sample_rate(sample_rate);
        rig
    }

    /// Off the audio thread. Keeps the cabinets and the captures, which the caller loads
    /// for the rate.
    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        self.sample_rate = sample_rate;
        self.gate.set_sample_rate(sample_rate);
        self.trim.set_time(TRIM_MS, sample_rate);
        for amp in &mut self.amps {
            amp.set_sample_rate(sample_rate);
        }
        for pedal in &mut self.pedals {
            pedal.set_sample_rate(sample_rate);
        }
        self.set_oversampling(self.oversampling);
        for cab in &mut self.cabs {
            cab.set_sample_rate(sample_rate);
        }
        for nam in &mut self.nams {
            nam.set_sample_rate(sample_rate);
        }
        for d in self.delays.iter_mut().flatten() {
            d.set_sample_rate(sample_rate);
        }
        for r in &mut self.reverbs {
            r.set_sample_rate(sample_rate);
        }
        for m in self.modulations.iter_mut().flatten() {
            m.set_sample_rate(sample_rate);
        }
        for e in self.eqs.iter_mut().flatten() {
            e.set_sample_rate(sample_rate);
        }
        for t in self.tones.iter_mut().flatten() {
            t.set_sample_rate(sample_rate);
        }
        for e in self.five_bands.iter_mut().flatten() {
            e.set_sample_rate(sample_rate);
        }
        for s in &mut self.splitters {
            s.set_sample_rate(sample_rate);
        }
        for e in &mut self.out_eq {
            e.set_sample_rate(sample_rate);
        }
        for f in &mut self.out_filters {
            f.set_sample_rate(sample_rate);
        }
        for f in self.faders.iter_mut().chain(&mut self.lefts) {
            f.set_sample_rate(sample_rate);
        }
        self.duck_down = 1.0 / (DUCK_DOWN_MS * 1e-3 * sample_rate);
        self.duck_up = 1.0 / (DUCK_UP_MS * 1e-3 * sample_rate);
        self.reset();
    }

    /// Real-time safe, but clears the amps and pedals: change it while silent.
    fn set_oversampling(&mut self, oversampling: Oversampling) {
        self.oversampling = oversampling;
        let factor = Factor::for_quality(self.sample_rate, oversampling);
        for amp in &mut self.amps {
            amp.set_quality(oversampling);
        }
        for pedal in &mut self.pedals {
            pedal.set_oversampling(factor);
        }
    }

    /// Real-time safe. A change of an amp's style (or its jumped channels) or of the oversampling
    /// rebuilds stages, which is not glitch-free: it waits for the same fade as a grid change.
    pub fn set_controls(&mut self, rig: &RigControls) {
        let rebuilds = rig.oversampling != self.oversampling
            || self.amps.iter().zip(rig.amps).any(|(amp, c)| {
                let now = amp.controls();
                now.archetype != c.archetype || now.jumped != c.jumped
            });
        if self.active.is_some() && (self.held.is_some() || rebuilds) {
            self.held = Some(*rig);
            self.next.get_or_insert(self.active.unwrap_or_default());
            return;
        }
        self.apply_controls(rig);
    }

    fn apply_controls(&mut self, rig: &RigControls) {
        self.set_oversampling(rig.oversampling);
        self.gate.set_controls(rig.gate);
        for (pedal, c) in self.pedals.iter_mut().zip(rig.pedals) {
            pedal.set_controls(c, rig.input_db);
        }
        for (amp, c) in self.amps.iter_mut().zip(rig.amps) {
            amp.set_controls(Controls {
                input_db: rig.input_db,
                ..c
            });
        }
        self.cabs_on = rig.cabs_on;
        self.cab_loads = rig.cab_loads;
        self.nam_controls = rig.nams;
        self.nam_levels = (rig.input_db, rig.amps[0].output_db);
        for ((cab, f), on) in self.cabs.iter_mut().zip(rig.cab_filters).zip(rig.cabs_on) {
            cab.set_filters(FilterControls {
                high_pass: f.high_pass && on,
                low_pass: f.low_pass && on,
                ..f
            });
        }
        for (pair, c) in self.delays.iter_mut().zip(rig.delays) {
            for d in pair {
                d.set_controls(c);
            }
        }
        for (r, c) in self.reverbs.iter_mut().zip(rig.reverbs) {
            r.set_controls(c);
        }
        for (pair, c) in self.modulations.iter_mut().zip(rig.modulations) {
            for m in pair {
                m.set_controls(c);
            }
        }
        for (pair, c) in self.eqs.iter_mut().zip(rig.eqs) {
            for e in pair {
                e.set_controls(c);
            }
        }
        for (pair, c) in self.tones.iter_mut().zip(rig.tones) {
            for t in pair {
                t.set_controls(c);
            }
        }
        for (pair, c) in self.five_bands.iter_mut().zip(rig.five_bands) {
            for e in pair {
                e.set_controls(c);
            }
        }
        for e in &mut self.out_eq {
            e.set_controls(rig.eq);
        }
        for f in &mut self.out_filters {
            f.set_controls(rig.filters);
        }
        for (s, c) in self.splitters.iter_mut().zip(rig.splits) {
            s.set_controls(c);
        }
        self.paths = rig.paths;
        self.set_faders();
        self.plug_cabs();
    }

    /// A path that still carries a side of a Split goes back to it, or where its mode says.
    fn set_faders(&mut self) {
        for (row, (f, path)) in self.faders.iter_mut().zip(self.paths).enumerate() {
            match self.wires.lane(row) {
                Some(lane) => {
                    let mode = self.splitters[usize::from(lane.split)].controls().mode;
                    f.set_split_controls(path, mode.home(lane.right));
                }
                None => f.set_controls(path),
            }
        }
        for (copy, (f, s)) in self.lefts.iter_mut().zip(&self.splitters).enumerate() {
            let c = s.controls();
            if self.wires.left_end(copy).is_some_and(|end| end.sided) {
                f.set_split_controls(c.left_path, c.mode.home(false));
            } else {
                f.set_controls(c.left_path);
            }
        }
    }

    fn activate(&mut self, grid: Grid) {
        self.active = Some(grid);
        self.wires = grid.wires();
        self.set_faders();
        self.plug_cabs();
        self.snap_trim();
    }

    /// What Input and Output are worth at the end of a chain where no amp applies them. An amp, or
    /// an amp's capture, is driven by Input: without one Input is a volume. Turned off, they still
    /// pass the guitar at the level it came in, the amp with its Output.
    fn trim_gain(&self) -> f32 {
        let (mut driven, mut has_output) = (false, false);
        if let Some(grid) = &self.active {
            grid.for_each_step(|step| {
                let Step::Block { id, .. } = step else {
                    return;
                };
                let copy = usize::from(id.copy);
                match id.kind {
                    BlockKind::Amp => (driven, has_output) = (true, true),
                    BlockKind::Nam if self.nams[copy].unit().is_some_and(Capture::is_amp) => {
                        driven = true;
                        has_output |= self.nam_controls[copy].on;
                    }
                    _ => {}
                }
            });
        }
        let (input_db, output_db) = self.nam_levels;
        let input = if driven { 0.0 } else { input_db };
        let output = if has_output { 0.0 } else { output_db };
        10f32.powf((input + output) / 20.0)
    }

    fn snap_trim(&mut self) {
        self.trim.set_target(self.trim_gain());
        self.trim.snap();
    }

    /// Load each amp with the simulated cabinet that follows it.
    fn plug_cabs(&mut self) {
        let Some(grid) = &self.active else {
            return;
        };
        let (loads, pushed_by) = self.loads(grid);
        self.pushed_by = pushed_by;
        for (amp, load) in self.amps.iter_mut().zip(loads) {
            amp.set_speaker(load);
        }
    }

    /// The simulated cabinet after each amp, whatever effects are between them: the first, if the
    /// amp goes to several. `None`, for the amp's own, with an IR block (whose cabinet is not known)
    /// or nothing after it. Then the amp whose volts push each simulated cabinet: the first, of two
    /// into one.
    fn loads(&self, grid: &Grid) -> ([Option<Speaker>; AMPS], [Option<usize>; SIM_CABS]) {
        let mut loads = [None; AMPS];
        let mut pushed_by = [None; SIM_CABS];
        // The amps each row carries that no cabinet has taken yet, one bit each.
        let mut waiting = [0u8; MAX_ROWS];
        grid.for_each_step(|step| match step {
            Step::Split { row, .. } => waiting[row] = waiting[0],
            Step::Merge { row, .. } => waiting[0] |= waiting[row],
            Step::Block { row, id } => {
                let copy = usize::from(id.copy);
                match id.kind {
                    BlockKind::Amp if self.amps[copy].controls().amp_on => waiting[row] = 1 << copy,
                    BlockKind::Cab if self.cabs_on[copy] => waiting[row] = 0,
                    BlockKind::SimCab if self.cabs_on[CABS + copy] => {
                        for (amp, load) in loads.iter_mut().enumerate() {
                            if waiting[row] & (1 << amp) != 0 {
                                load.get_or_insert(self.cab_loads[copy]);
                                pushed_by[copy].get_or_insert(amp);
                            }
                        }
                        waiting[row] = 0;
                    }
                    _ => {}
                }
            }
        });
        (loads, pushed_by)
    }

    /// Clear all state. Real-time safe. The right side of a block that runs mono is left as it is:
    /// it is cleared when a grid that uses it comes in.
    pub fn reset(&mut self) {
        self.snap_trim();
        let active = self.active.as_ref();
        self.gate.reset();
        for pedal in &mut self.pedals {
            pedal.reset();
        }
        for amp in &mut self.amps {
            amp.reset();
        }
        for cab in &mut self.cabs {
            cab.reset();
        }
        for nam in &mut self.nams {
            nam.reset();
        }
        reset_pairs(&mut self.delays, BlockKind::Delay, active, |d| d.reset());
        for r in &mut self.reverbs {
            r.reset();
        }
        reset_pairs(&mut self.modulations, BlockKind::Modulation, active, |m| {
            m.reset()
        });
        reset_pairs(&mut self.eqs, BlockKind::Eq, active, |e| e.reset());
        reset_pairs(&mut self.tones, BlockKind::Tone, active, |t| t.reset());
        reset_pairs(&mut self.five_bands, BlockKind::FiveBand, active, |e| {
            e.reset()
        });
        for e in &mut self.out_eq {
            e.reset();
        }
        for f in &mut self.out_filters {
            f.reset();
        }
        for s in &mut self.splitters {
            s.reset();
        }
        for f in self.faders.iter_mut().chain(&mut self.lefts) {
            f.reset();
        }
    }

    /// Run `grid` on the guitar in `left`. With `right`, Out is stereo: each side gets its own
    /// signal; without, everything is summed into `left`. Real-time safe.
    pub fn process(&mut self, grid: &Grid, left: &mut [f32], mut right: Option<&mut [f32]>) {
        let mut done = 0;
        while done < left.len() {
            let n = (left.len() - done).min(RIG_BLOCK);
            let l = &mut left[done..done + n];
            let mut r = right.as_deref_mut().map(|r| &mut r[done..done + n]);
            if self.active.is_none() {
                self.activate(*grid);
            }
            let active = self.active.unwrap_or(*grid);
            // A fade already on its way goes to the latest grid.
            match &mut self.next {
                Some(next) => *next = *grid,
                None if active != *grid => self.next = Some(*grid),
                None => {}
            }
            self.process_chunk(&active, l, r.as_deref_mut());
            self.fade(l, r);
            done += n;
        }
    }

    /// Ramp the chunk down while a new grid waits, swap it in at silence, ramp up after.
    fn fade(&mut self, left: &mut [f32], mut right: Option<&mut [f32]>) {
        let mut swapped = false;
        for i in 0..left.len() {
            if swapped {
                // The rest of the chunk was run on the old grid with nothing left to hear.
                left[i] = 0.0;
                if let Some(r) = right.as_deref_mut() {
                    r[i] = 0.0;
                }
                continue;
            }
            if self.next.is_some() {
                self.duck = (self.duck - self.duck_down).max(0.0);
            } else {
                self.duck = (self.duck + self.duck_up).min(1.0);
            }
            left[i] *= self.duck;
            if let Some(r) = right.as_deref_mut() {
                r[i] *= self.duck;
            }
            if self.duck == 0.0
                && let Some(next) = self.next.take()
            {
                self.activate(next);
                if let Some(held) = self.held.take() {
                    self.apply_controls(&held);
                }
                self.reset();
                swapped = true;
            }
        }
    }

    fn process_chunk(&mut self, grid: &Grid, main: &mut [f32], mut right: Option<&mut [f32]>) {
        let n = main.len();
        self.gate.process(main);
        self.trim.set_target(self.trim_gain());
        for (cab, amp) in self.cabs[CABS..].iter_mut().zip(self.pushed_by) {
            let amp = amp.map(|i| (self.amps[i].speaker_volts(), self.amps[i].output_gain()));
            for unit in cab.file.units() {
                unit.set_amp(amp);
            }
        }
        let Self {
            pedals,
            amps,
            cabs,
            nams,
            delays,
            delay_peaks,
            reverbs,
            modulations,
            eqs,
            tones,
            five_bands,
            splitters,
            cabs_on,
            nam_controls,
            nam_levels,
            faders,
            lefts,
            branches,
            rights,
            wires,
            out,
            ..
        } = self;
        let [out_l, out_r] = out;
        let (out_l, out_r) = (&mut out_l[..n], &mut out_r[..n]);
        let [_, b1, b2, b3] = branches;
        let [r0, r1, r2, r3] = rights;
        let mut rows = [
            [&mut *main, &mut r0[..n]],
            [&mut b1[..n], &mut r1[..n]],
            [&mut b2[..n], &mut r2[..n]],
            [&mut b3[..n], &mut r3[..n]],
        ];
        // Which rows are stereo now, whose left side the main row carries since a Split, and the
        // rows that run on to Out.
        let mut wide = [false; MAX_ROWS];
        let mut lane: Option<usize> = None;
        let mut at_end = [true, false, false, false];
        grid.for_each_step(|step| match step {
            Step::Split { row, splitter } => {
                let ([[l, r], ..], branches) = rows.split_at_mut(1) else {
                    return;
                };
                let [bl, br] = &mut branches[row - 1];
                if let Some(id) = splitter {
                    let copy = usize::from(id.copy);
                    if lane != Some(copy) {
                        if !wide[0] {
                            r.copy_from_slice(l);
                        }
                        splitters[copy].process(l, r);
                        lane = Some(copy);
                        wide[0] = false;
                    }
                    bl.copy_from_slice(r);
                } else {
                    bl.copy_from_slice(l);
                    if wide[0] {
                        br.copy_from_slice(r);
                    }
                    wide[row] = wide[0];
                }
            }
            Step::Block { row, id } => {
                let [l, r] = &mut rows[row];
                let ports = grid.ports(id);
                match ports {
                    Some(p) => feed(p.input, wide[row], l, r),
                    None if wide[row] => fold(l, r),
                    None => {}
                }
                let copy = usize::from(id.copy);
                let sides = (&mut **l, ports.map(|_| &mut **r));
                match id.kind {
                    BlockKind::Overdrive => pedals[copy].process(sides.0),
                    BlockKind::Amp => amps[copy].process(sides.0),
                    BlockKind::Cab | BlockKind::SimCab => {
                        let first = if id.kind == BlockKind::Cab { 0 } else { CABS };
                        let (cab, on) = (&mut cabs[first + copy], cabs_on[first + copy]);
                        match sides {
                            (l, Some(r)) => cab.process_stereo(l, r, on),
                            (l, None) => cab.process(l, on),
                        }
                    }
                    BlockKind::Nam => {
                        let c = nam_controls[copy];
                        let (input_db, output_db) = *nam_levels;
                        for capture in nams[copy].units() {
                            capture.set_controls(c, input_db, output_db);
                        }
                        nams[copy].process(sides.0, c.on);
                    }
                    BlockKind::Reverb => match sides {
                        (l, Some(r)) => reverbs[copy].process_stereo(l, r),
                        (l, None) => reverbs[copy].process(l),
                    },
                    BlockKind::Delay => {
                        let peak = |x: &[f32]| x.iter().fold(0.0f32, |p, v| p.max(v.abs()));
                        let right = sides.1.as_deref().map_or(0.0, peak);
                        delay_peaks[copy] = delay_peaks[copy].max(peak(sides.0)).max(right);
                        match sides {
                            (l, Some(r)) => Delay::process_stereo(&mut delays[copy], l, r),
                            (l, None) => delays[copy][0].process(l),
                        }
                    }
                    BlockKind::Modulation => match sides {
                        (l, Some(r)) => Modulation::process_stereo(&mut modulations[copy], l, r),
                        (l, None) => modulations[copy][0].process(l),
                    },
                    BlockKind::Eq => run(&mut eqs[copy], sides, GraphicEq::process),
                    BlockKind::Tone => run(&mut tones[copy], sides, ToneEq::process),
                    BlockKind::FiveBand => run(&mut five_bands[copy], sides, GraphicEq::process),
                    // It acts where its branches start.
                    BlockKind::Split => {}
                }
                let output = ports.map(|p| p.output);
                if output == Some(Side::Right) {
                    l.copy_from_slice(r);
                }
                wide[row] = output == Some(Side::Both);
                if row == 0 && wide[0] {
                    lane = None;
                }
            }
            Step::Merge { row, at_end: true } => at_end[row] = true,
            Step::Merge { row, .. } => {
                let ([[l, r], ..], branches) = rows.split_at_mut(1) else {
                    return;
                };
                let [bl, br] = &mut branches[row - 1];
                if !wide[row] && !wide[0] && wires.lane(row).is_none() {
                    faders[row].add_mono(bl, l);
                    return;
                }
                if !wide[0] {
                    r.copy_from_slice(l);
                    wide[0] = true;
                    lane = None;
                }
                let ends = |copy: &usize| {
                    let end = wires.left_end(*copy);
                    end.is_some_and(|e| usize::from(e.row) == row)
                };
                if let Some(copy) = (0..SPLITS).find(ends) {
                    lefts[copy].place(l, r);
                }
                if wide[row] {
                    faders[row].add_pair([bl, br], [l, r]);
                } else {
                    faders[row].add_stereo(bl, l, r);
                }
            }
        });

        let ends = rows.iter_mut().zip(faders).zip(wide).zip(at_end);
        let ends = ends.enumerate().filter(|(_, (_, at_end))| *at_end);
        out_l.fill(0.0);
        out_r.fill(0.0);
        for (row, ((([l, r], fader), wide), _)) in ends {
            match (right.is_some(), wide) {
                (true, true) => fader.add_pair([l, r], [out_l, out_r]),
                (true, false) => fader.add_stereo(l, out_l, out_r),
                (false, _) if wires.lane(row).is_some() => fader.add_folded(l, out_l),
                (false, _) => {
                    if wide {
                        fold(l, r);
                    }
                    fader.add_mono(l, out_l);
                }
            }
        }
        main.copy_from_slice(out_l);
        if let Some(right) = right.as_deref_mut() {
            right.copy_from_slice(out_r);
            self.out_eq[1].process(right);
            self.out_filters[1].process(right);
        }
        self.out_eq[0].process(main);
        self.out_filters[0].process(main);
        for i in 0..n {
            let gain = self.trim.next_value();
            main[i] *= gain;
            if let Some(r) = right.as_deref_mut() {
                r[i] *= gain;
            }
        }
    }
}

/// The two sides of a block, built alike.
fn pair<T>(new: impl Fn() -> T) -> [T; 2] {
    [new(), new()]
}

/// Reset each copy's left side, and its right one if `active` runs it in stereo (before the first
/// grid, every one).
fn reset_pairs<T>(pairs: &mut [[T; 2]], kind: BlockKind, active: Option<&Grid>, reset: fn(&mut T)) {
    for (copy, [left, right]) in pairs.iter_mut().enumerate() {
        reset(left);
        if active.is_none_or(|g| g.ports(BlockId::new(kind, copy as u8)).is_some()) {
            reset(right);
        }
    }
}

/// Run a block on its signal: both sides of a stereo one, each by its own copy of the block.
fn run<T>(
    [left, right]: &mut [T; 2],
    sides: (&mut [f32], Option<&mut [f32]>),
    process: fn(&mut T, &mut [f32]),
) {
    process(left, sides.0);
    if let Some(r) = sides.1 {
        process(right, r);
    }
}

/// Bring a row's signal to the sides of a stereo input that are on; the other is silent.
fn feed(input: Side, wide: bool, left: &mut [f32], right: &mut [f32]) {
    if !wide && input.right() {
        right.copy_from_slice(left);
    }
    if !input.right() {
        right.fill(0.0);
    }
    if !input.left() {
        left.fill(0.0);
    }
}

/// A stereo signal into a mono block: the average of its sides.
fn fold(left: &mut [f32], right: &[f32]) {
    for (l, &r) in left.iter_mut().zip(right) {
        *l = 0.5 * (*l + r);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use amp_core::SplitMode;
    use amp_core::{Archetype, Cabinet, Channel};
    use amp_ui::{BlockId, Span};

    fn sine(n: usize) -> Vec<f32> {
        (0..n).map(|i| 0.1 * (i as f32 * 0.05).sin()).collect()
    }

    fn controls() -> RigControls {
        let amp = Controls {
            amp_on: false,
            ..Controls::default()
        };
        RigControls {
            amps: [amp; AMPS],
            ..RigControls::default()
        }
    }

    /// Input and Output act on the amp, or on the whole chain without one.
    #[test]
    fn input_and_output_act_in_every_chain() {
        let level = |grid: &str, amp_on, input: f32, output_db| {
            let mut c = controls();
            c.input_db = input;
            for amp in &mut c.amps {
                *amp = Controls {
                    amp_on,
                    output_db,
                    ..*amp
                };
            }
            let mut rig = Rig::new(48_000.0);
            rig.set_controls(&c);
            let grid = Grid::decode(grid).unwrap();
            let mut l: Vec<f32> = sine(48_000).iter().map(|v| v * 0.01).collect();
            let mut r = vec![0.0; l.len()];
            rig.process(&grid, &mut l, Some(&mut r));
            // An amp that plays has both: the sound is what it was, to the bit.
            if amp_on {
                assert_eq!(rig.trim.current(), 1.0);
            }
            let rms = |y: &[f32]| y[24_000..].iter().map(|v| v * v).sum::<f32>().sqrt();
            assert!((rms(&l) / rms(&r) - 1.0).abs() < 1e-3);
            20.0 * rms(&l).log10()
        };
        // Nothing, an EQ, an amp that is on, a pedal, an empty NAM block.
        for (grid, amp_on) in [
            ("g1;1;io;-", false),
            ("g1;1;io;e0", false),
            ("g1;1;io;a0", true),
            ("g1;1;io;a1", true),
            ("g1;1;io;o0", false),
            ("g1;1;io;n0", false),
        ] {
            let base = level(grid, amp_on, 0.0, 0.0);
            for (input, output) in [(-6.0, 0.0), (0.0, -6.0)] {
                let change = level(grid, amp_on, input, output) - base;
                assert!(
                    (change + 6.0).abs() < 0.3,
                    "{grid} {amp_on}: {input} {output} gives {change}"
                );
            }
        }
        // An amp that is off passes the guitar as it came in, at its Output.
        let off = |input, output| level("g1;1;io;a0", false, input, output);
        assert!((off(-6.0, 0.0) - off(0.0, 0.0)).abs() < 0.01);
        assert!((off(0.0, -6.0) - off(0.0, 0.0) + 6.0).abs() < 0.01);
        // At the defaults a chain with no amp is a wire.
        let x = sine(48_000);
        let dry = 20.0 * (0.01 * x[24_000..].iter().map(|v| v * v).sum::<f32>().sqrt()).log10();
        assert!((level("g1;1;io;-", false, 0.0, 0.0) - dry).abs() < 0.01);
    }

    #[test]
    fn an_amp_is_loaded_by_the_simulated_cabinet_after_it() {
        let (open, closed) = (Speaker::OPEN_BACK, Speaker::CLOSED_4X12);
        let mut c = RigControls {
            cab_loads: [open, closed],
            ..RigControls::default()
        };
        let loads = |c: &RigControls, grid: &str| {
            let mut rig = Rig::new(48_000.0);
            rig.set_controls(c);
            rig.loads(&Grid::decode(grid).unwrap()).0
        };
        // Effects between them do not count, nor a cabinet before the amp.
        assert_eq!(loads(&c, "g1;3;io;a0,r0,s0"), [Some(open), None]);
        assert_eq!(loads(&c, "g1;3;io;s0,a0,s1"), [Some(closed), None]);
        // An IR block, or nothing: the amp's own.
        assert_eq!(loads(&c, "g1;3;io;a0,c0,s0"), [None; 2]);
        assert_eq!(loads(&c, "g1;3;io;a0,r0,-"), [None; 2]);
        // Two amps, each with its cabinet or both into one.
        let own = "g1;3;io;a0,s0,-;0-1:a1,s1";
        assert_eq!(loads(&c, own), [Some(open), Some(closed)]);
        let shared = "g1;3;io;a0,-,s1;0-1:a1,-";
        assert_eq!(loads(&c, shared), [Some(closed); 2]);
        // One amp into two: the main row's.
        assert_eq!(loads(&c, "g1;3;io;a0,s0,-;1-1:s1"), [Some(open), None]);
        // Blocks that are off are not there.
        c.cabs_on[CABS] = false;
        assert_eq!(loads(&c, "g1;3;io;a0,s0,s1"), [Some(closed), None]);
        c.amps[1].amp_on = false;
        assert_eq!(loads(&c, "g1;3;io;a0,a1,s1"), [Some(closed), None]);
    }

    #[test]
    fn the_amp_before_a_simulated_cabinet_pushes_its_speaker() {
        let pushed = |grid: &str| {
            let mut rig = Rig::new(48_000.0);
            rig.set_controls(&RigControls::default());
            rig.loads(&Grid::decode(grid).unwrap()).1
        };
        assert_eq!(pushed("g1;3;io;a1,r0,s0"), [Some(1), None]);
        assert_eq!(pushed("g1;3;io;s0,a0,s1"), [None, Some(0)]);
        assert_eq!(pushed("g1;3;io;a0,-,s1;0-1:a1,-"), [None, Some(0)]);

        // Output is a volume: the speaker is pushed as hard.
        let play = |output_db: f32| {
            let mut rig = Rig::new(48_000.0);
            let mut c = controls();
            c.amps[0].amp_on = true;
            c.amps[0].archetype = Archetype::BritishCrunch;
            c.amps[0].output_db = output_db;
            let sim = SimCab::default();
            rig.cabs[CABS].file.set(Some(Box::new(sim.cabinet(48_000))));
            rig.set_controls(&c);
            rig.reset();
            let mut x: Vec<f32> = (0..24_000)
                .map(|i| 0.5 * (i as f32 * 0.0144).sin())
                .collect();
            rig.process(&Grid::decode("g1;2;io;a0,s0").unwrap(), &mut x, None);
            x
        };
        let (loud, soft) = (play(0.0), play(-12.0));
        let gain = 10f32.powf(-12.0 / 20.0);
        for (a, b) in loud.iter().zip(&soft).skip(4_800) {
            assert!((a * gain - b).abs() < 1e-3, "{a} {b}");
        }
    }

    /// Moving a block while playing must not click: no sample step beyond what the steady
    /// signal already has, and no peak above its own.
    #[test]
    fn changing_the_grid_does_not_jump() {
        let mut rig = Rig::new(48_000.0);
        rig.set_controls(&controls());
        let a = Grid::default();
        let mut b = a;
        assert!(b.remove(0, 1));
        let x: Vec<f32> = (0..48_000)
            .map(|i| 0.3 * (i as f32 * 0.0586).sin())
            .collect();
        let mut y = x.clone();
        for (k, chunk) in y.chunks_mut(480).enumerate() {
            rig.process(if (50..70).contains(&k) { &b } else { &a }, chunk, None);
        }
        let peak = y[..20_000].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        let step = |r: &[f32]| r.windows(2).fold(0.0f32, |m, w| m.max((w[1] - w[0]).abs()));
        let steady = step(&y[10_000..20_000]);
        assert!(
            step(&y[20_000..]) <= steady * 1.5,
            "{} {steady}",
            step(&y[20_000..])
        );
        assert!(y.iter().all(|v| v.abs() <= peak * 1.5));
    }

    /// The cabinet's filters and the Out equalizer act where they stand and, left off, leave the
    /// sound as it was.
    #[test]
    fn cab_filters_and_the_out_eq_only_act_when_on() {
        let run = |c: RigControls| {
            let mut rig = Rig::new(48_000.0);
            rig.set_controls(&c);
            let grid = Grid::default();
            let mut y: Vec<f32> = (0..48_000).map(|i| 0.1 * (i as f32 * 0.8).sin()).collect();
            for chunk in y.chunks_mut(480) {
                rig.process(&grid, chunk, None);
            }
            y
        };
        let base = run(controls());
        let lp = FilterControls {
            low_pass: true,
            low_pass_hz: 2_000.0,
            ..FilterControls::default()
        };
        // Off, and a cabinet that is itself off, leave everything alone.
        assert_eq!(
            base,
            run(RigControls {
                cab_filters: [lp; CAB_STAGES],
                cabs_on: [false; CAB_STAGES],
                ..controls()
            })
        );
        assert_eq!(
            base,
            run(RigControls {
                eq: EqControls {
                    gains_db: [9.0; 7],
                    ..EqControls::default()
                },
                ..controls()
            })
        );
        // On, they change it.
        let energy = |y: &[f32]| y[24_000..].iter().map(|v| v * v).sum::<f32>();
        let cut = run(RigControls {
            cab_filters: [lp; CAB_STAGES],
            ..controls()
        });
        assert!(energy(&cut) < energy(&base) * 0.5);
        let boost = run(RigControls {
            eq: EqControls {
                on: true,
                gains_db: [12.0; 7],
                level_db: 0.0,
            },
            ..controls()
        });
        assert!(energy(&boost) > energy(&base) * 2.0);
    }

    /// An EQ block shapes the signal where it stands, and does nothing when it is off.
    #[test]
    fn an_eq_block_acts_only_when_on() {
        let mut grid = Grid::default();
        assert!(grid.place(BlockId::new(BlockKind::Eq, 0), 0, 3));
        let run = |on: bool| {
            let mut rig = Rig::new(48_000.0);
            let eq = EqControls {
                on,
                gains_db: [12.0; 7],
                level_db: 0.0,
            };
            rig.set_controls(&RigControls {
                eqs: [eq; EQS],
                ..controls()
            });
            let mut y: Vec<f32> = (0..48_000).map(|i| 0.1 * (i as f32 * 0.2).sin()).collect();
            for chunk in y.chunks_mut(480) {
                rig.process(&grid, chunk, None);
            }
            y[24_000..].iter().map(|v| v * v).sum::<f32>()
        };
        assert!(run(true) > run(false) * 2.0);
    }

    /// The three-band tone EQ acts only when on.
    #[test]
    fn a_tone_eq_acts_only_when_on() {
        let mut grid = Grid::default();
        assert!(grid.place(BlockId::new(BlockKind::Tone, 0), 0, 3));
        let run = |on: bool| {
            let mut rig = Rig::new(48_000.0);
            let tone = ToneEqControls {
                on,
                gains_db: [0.0, 0.0, 12.0],
                level_db: 0.0,
            };
            rig.set_controls(&RigControls {
                tones: [tone; TONES],
                ..controls()
            });
            let mut y: Vec<f32> = (0..48_000).map(|i| 0.1 * (i as f32 * 0.8).sin()).collect();
            for chunk in y.chunks_mut(480) {
                rig.process(&grid, chunk, None);
            }
            y[24_000..].iter().map(|v| v * v).sum::<f32>()
        };
        assert!(run(true) > run(false) * 2.0);
    }

    /// So does the five-band pedal.
    #[test]
    fn a_five_band_eq_acts_only_when_on() {
        let mut grid = Grid::default();
        assert!(grid.place(BlockId::new(BlockKind::FiveBand, 0), 0, 3));
        let run = |on: bool| {
            let mut rig = Rig::new(48_000.0);
            let eq = EqControls {
                on,
                gains_db: [12.0; AMP_EQ_BANDS],
                level_db: 0.0,
            };
            rig.set_controls(&RigControls {
                five_bands: [eq; FIVE_BANDS],
                ..controls()
            });
            let mut y: Vec<f32> = (0..48_000).map(|i| 0.1 * (i as f32 * 0.2).sin()).collect();
            for chunk in y.chunks_mut(480) {
                rig.process(&grid, chunk, None);
            }
            y[24_000..].iter().map(|v| v * v).sum::<f32>()
        };
        assert!(run(true) > run(false) * 2.0);
    }

    /// The Cab and IR blocks have a convolver each, and each its own switch.
    #[test]
    fn the_cab_block_is_not_the_ir_block() {
        let mut grid = Grid::default();
        assert!(grid.place(BlockId::new(BlockKind::Cab, 0), 0, 3));
        assert!(grid.place(BlockId::new(BlockKind::SimCab, 1), 0, 4));
        let run = |cabs_on| {
            let mut rig = Rig::new(48_000.0);
            rig.cabs[0].file.set(Some(Box::new(Cabinet::new(&[2.0]))));
            rig.cabs[CABS + 1]
                .file
                .set(Some(Box::new(Cabinet::new(&[3.0]))));
            rig.set_controls(&RigControls {
                cabs_on,
                ..controls()
            });
            let mut y = vec![0.1; 9600];
            for chunk in y.chunks_mut(480) {
                rig.process(&grid, chunk, None);
            }
            y[9599]
        };
        let dry = run([false; CAB_STAGES]);
        let gain = |cabs_on| (run(cabs_on) / dry).round();
        assert_eq!(gain([true; CAB_STAGES]), 6.0);
        assert_eq!(gain([true, false, false, false]), 2.0);
        assert_eq!(gain([false, false, false, true]), 3.0);
    }

    /// A preset that changes an amp's style, or the oversampling changed while playing, rebuilds
    /// the stages: the fade must hide it.
    #[test]
    fn rebuilding_the_amps_does_not_jump() {
        let on = |archetype| {
            let amp = Controls {
                archetype,
                amp_on: true,
                ..Controls::default()
            };
            RigControls {
                amps: [amp; AMPS],
                ..RigControls::default()
            }
        };
        let (a, b) = (on(Archetype::AmericanClean), on(Archetype::BritishLead));
        let low = RigControls {
            oversampling: Oversampling::Low,
            ..a
        };
        let x: Vec<f32> = (0..96_000)
            .map(|i| 0.3 * (i as f32 * 0.0586).sin())
            .collect();
        for b in [b, low] {
            let mut rig = Rig::new(48_000.0);
            let grid = Grid::default();
            let mut y = x.clone();
            for (k, chunk) in y.chunks_mut(480).enumerate() {
                rig.set_controls(if k < 100 { &a } else { &b });
                rig.process(&grid, chunk, None);
            }
            assert_eq!(
                rig.amps[0].oversampling(),
                Factor::for_quality(48_000.0, b.oversampling)
            );
            let step = |r: &[f32]| r.windows(2).fold(0.0f32, |m, w| m.max((w[1] - w[0]).abs()));
            let steady = step(&y[30_000..40_000]).max(step(&y[80_000..]));
            assert!(step(&y[40_000..80_000]) <= steady * 1.5, "{steady}");
        }
    }

    /// A channel change stays inside the amp: the delay after it still repeats what was played.
    #[test]
    fn a_channel_change_keeps_the_tails() {
        let run = |to: Channel| {
            let on = |channel| RigControls {
                amps: [Controls {
                    archetype: Archetype::RectifiedLead,
                    channel,
                    ..Controls::default()
                }; AMPS],
                delays: [DelayControls {
                    on: true,
                    time_ms: 500.0,
                    ..DelayControls::default()
                }; DELAYS],
                ..RigControls::default()
            };
            let mut grid = Grid::default();
            for col in 0..3 {
                assert!(grid.remove(0, col));
            }
            assert!(grid.place(BlockId::new(BlockKind::Amp, 0), 0, 1));
            assert!(grid.place(BlockId::new(BlockKind::Delay, 0), 0, 2));
            let mut rig = Rig::new(48_000.0);
            rig.set_controls(&on(Channel::Main));
            // A note for 0.2 s, the change at 0.4 s, the repeat from 0.5 s.
            let mut y = sine(9_600);
            y.resize(48_000, 0.0);
            for (k, chunk) in y.chunks_mut(480).enumerate() {
                rig.set_controls(&on(if k < 40 { Channel::Main } else { to }));
                rig.process(&grid, chunk, None);
            }
            y[24_480..33_600].iter().map(|v| v * v).sum::<f32>()
        };
        let (kept, changed) = (run(Channel::Main), run(Channel::Second));
        assert!(
            kept > 0.0 && (changed / kept - 1.0).abs() < 0.05,
            "{changed} {kept}"
        );
    }

    /// An empty grid, amp off: the guitar reaches both sides as it came in.
    #[test]
    fn an_empty_row_is_a_wire_to_both_sides() {
        let mut rig = Rig::new(48_000.0);
        rig.set_controls(&controls());
        rig.reset();
        let mut grid = Grid::default();
        for col in 0..3 {
            assert!(grid.remove(0, col));
        }
        let x = sine(2048);
        let (mut l, mut r) = (x.clone(), vec![0.0; x.len()]);
        rig.process(&grid, &mut l, Some(&mut r));
        for i in 0..x.len() {
            assert!(
                (l[i] - x[i]).abs() < 1e-5 && (r[i] - x[i]).abs() < 1e-5,
                "{i}"
            );
        }
    }

    /// A branch to Out panned hard right with the main row hard left: each side carries one.
    #[test]
    fn branches_to_out_pan_apart() {
        let mut rig = Rig::new(48_000.0);
        let mut c = controls();
        c.pedals[0] = OverdriveControls {
            on: true,
            drive: 1.0,
            ..OverdriveControls::default()
        };
        c.paths[0].pan = -1.0;
        c.paths[1].pan = 1.0;
        rig.set_controls(&c);
        rig.reset();
        let mut grid = Grid::default();
        for col in 0..3 {
            assert!(grid.remove(0, col));
        }
        let last = grid.cols() as u8 - 1;
        assert!(grid.add_branch(Span { first: 0, last }));
        assert!(grid.place(BlockId::new(BlockKind::Overdrive, 0), 1, 0));
        let x = sine(4096);
        let (mut l, mut r) = (x.clone(), vec![0.0; x.len()]);
        rig.process(&grid, &mut l, Some(&mut r));
        let tail = 2048..4096;
        let sq2 = std::f32::consts::SQRT_2;
        // Left: the clean main row; right: the driven branch.
        assert!(tail.clone().all(|i| (l[i] - sq2 * x[i]).abs() < 1e-4));
        let diff: f32 = tail.map(|i| (r[i] - sq2 * x[i]).abs()).sum();
        assert!(diff > 1.0, "the branch was not driven: {diff}");
    }

    /// Two copies of the pedal are two pedals: each runs with its own controls.
    #[test]
    fn each_copy_has_its_own_controls() {
        let run = |second_on: bool| {
            let mut rig = Rig::new(48_000.0);
            let mut c = controls();
            c.pedals[0] = OverdriveControls {
                on: true,
                drive: 0.2,
                ..OverdriveControls::default()
            };
            c.pedals[1] = OverdriveControls {
                on: second_on,
                drive: 1.0,
                ..OverdriveControls::default()
            };
            rig.set_controls(&c);
            rig.reset();
            let mut grid = Grid::default();
            for col in 0..3 {
                assert!(grid.remove(0, col));
            }
            assert!(grid.place(BlockId::new(BlockKind::Overdrive, 0), 0, 0));
            assert!(grid.place(BlockId::new(BlockKind::Overdrive, 1), 0, 1));
            let mut l = sine(4096);
            rig.process(&grid, &mut l, None);
            l
        };
        let (one, two) = (run(false), run(true));
        let diff: f32 = (2048..4096).map(|i| (one[i] - two[i]).abs()).sum();
        assert!(diff > 1.0, "the second pedal changed nothing: {diff}");
    }

    /// A branch merging before the end is mixed back into the main row in mono.
    #[test]
    fn a_branch_merging_early_adds_into_the_main_row() {
        let mut rig = Rig::new(48_000.0);
        rig.set_controls(&controls());
        rig.reset();
        let mut grid = Grid::default();
        for col in 0..3 {
            assert!(grid.remove(0, col));
        }
        assert!(grid.add_branch(Span { first: 0, last: 1 }));
        let x = sine(1024);
        let mut l = x.clone();
        rig.process(&grid, &mut l, None);
        // Main row and an empty branch, both at 0 dB: twice the guitar.
        assert!((0..x.len()).all(|i| (l[i] - 2.0 * x[i]).abs() < 1e-5));
    }

    /// Run `grid` with `c` on a guitar of one sine; the two sides.
    fn stereo(grid: &Grid, c: &RigControls, x: &[f32]) -> [Vec<f32>; 2] {
        let mut rig = Rig::new(48_000.0);
        rig.set_controls(c);
        rig.process(grid, &mut [0.0; 1], Some(&mut [0.0; 1]));
        rig.reset();
        let (mut l, mut r) = (x.to_vec(), vec![0.0; x.len()]);
        for (l, r) in l.chunks_mut(480).zip(r.chunks_mut(480)) {
            rig.process(grid, l, Some(r));
        }
        [l, r]
    }

    fn grid(blocks: &str, wiring: &str) -> Grid {
        Grid::decode_wired(blocks, wiring).expect("a valid grid")
    }

    /// The window shows and saves a grid without its empty columns: it must sound the same.
    #[test]
    fn a_tidied_grid_sounds_the_same() {
        let mut c = controls();
        for pedal in &mut c.pedals {
            pedal.on = true;
        }
        c.paths[0].pan = -0.5;
        c.paths[1].pan = 0.8;
        for text in [
            "g1;5;io;o0,-,o1,-,-",
            "g1;5;io;-,o0,-,-,-;1-1:o1",
            "g1;5;io;-,o0,-,-,-;1-4:-,o1,-,-",
            "g1;4;io;o0,-,-,o1;1-1:-",
        ] {
            let saved = grid(text, "w1");
            assert_ne!(saved.tidied(), saved, "{text}");
            let x = sine(2048);
            let ([a, b], [ta, tb]) = (stereo(&saved, &c, &x), stereo(&saved.tidied(), &c, &x));
            assert!(
                a == ta && b == tb,
                "{text} against {}",
                saved.tidied().encode()
            );
        }
    }

    fn near(a: &[f32], b: &[f32]) -> bool {
        a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-5)
    }

    /// Every block that can be stereo gives, on the same signal, what it gives in mono on each
    /// side, except the modulation, which moves its sides apart. The reverb has two of its own.
    #[test]
    fn only_the_modulation_tells_the_sides_of_a_stereo_block_apart() {
        let on = RigControls {
            delays: [DelayControls {
                on: true,
                time_ms: 40.0,
                ..DelayControls::default()
            }; DELAYS],
            modulations: [ModulationControls {
                on: true,
                ..ModulationControls::default()
            }; MODULATIONS],
            eqs: [EqControls {
                on: true,
                gains_db: [6.0; 7],
                level_db: 0.0,
            }; EQS],
            five_bands: [EqControls {
                on: true,
                gains_db: [6.0; AMP_EQ_BANDS],
                level_db: 0.0,
            }; FIVE_BANDS],
            tones: [ToneEqControls {
                on: true,
                gains_db: [6.0; 3],
                level_db: 0.0,
            }; TONES],
            ..controls()
        };
        let x = sine(9_600);
        for kind in BlockKind::ALL {
            if !kind.can_be_stereo() || kind == BlockKind::Reverb {
                continue;
            }
            let mut g = grid("g1;1;io;-", "w1");
            let id = BlockId::new(kind, 0);
            assert!(g.place(id, 0, 0));
            let mono = stereo(&g, &on, &x);
            assert!(g.set_ports(id, Some(Default::default())));
            let apart = kind == BlockKind::Modulation;
            assert_eq!(stereo(&g, &on, &x) != mono, apart, "{kind:?}");
        }
    }

    /// Each port's side: a side that is off is silent inside, and one side of the output alone
    /// goes on as a mono signal, at its own level.
    #[test]
    fn ports_connect_one_side_or_both() {
        let x = sine(2_048);
        let silence = vec![0.0; x.len()];
        let run = |wiring| stereo(&grid("g1;1;io;e0", wiring), &controls(), &x);
        for (wiring, l, r) in [
            ("w1;e0:bb", &x, &x),
            ("w1;e0:lb", &x, &silence),
            ("w1;e0:rb", &silence, &x),
            ("w1;e0:bl", &x, &x),
            ("w1;e0:rr", &x, &x),
            ("w1;e0:lr", &silence, &silence),
        ] {
            let [a, b] = run(wiring);
            assert!(near(&a, l) && near(&b, r), "{wiring}");
        }
    }

    /// A Split, alone, changes nothing; its two paths come back to their sides, or to the
    /// centre by frequency, wherever they meet.
    #[test]
    fn a_split_goes_back_together_as_it_was() {
        let x = sine(9_600);
        let c = controls();
        let [l, r] = stereo(&grid("g1;1;io;y0", "w1"), &c, &x);
        assert!(near(&l, &x) && near(&r, &x));
        // A left-only signal, taken apart and joined: before Out, at Out, and on into a mono
        // block, which gets the average.
        let left_only = "w1;e0:lb";
        let half: Vec<f32> = x.iter().map(|v| 0.5 * v).collect();
        let silence = vec![0.0; x.len()];
        for (text, left, right) in [
            ("g1;4;io;e0,y0,-,-;2-2:-", &x, &silence),
            ("g1;4;io;e0,y0,-,-;2-3:-,-", &x, &silence),
            ("g1;4;io;e0,y0,-,o0;2-2:-", &half, &half),
        ] {
            let [l, r] = stereo(&grid(text, left_only), &c, &x);
            assert!(near(&l, left) && near(&r, right), "{text}");
        }
        // By frequency, the same on both sides and as loud as it was.
        let c = RigControls {
            splits: [SplitControls {
                mode: SplitMode::Frequency,
                ..SplitControls::default()
            }; SPLITS],
            ..controls()
        };
        let energy = |x: &[f32]| x[4_800..].iter().map(|v| v * v).sum::<f32>();
        for text in ["g1;3;io;y0,-,-;1-1:-", "g1;3;io;y0,-,-;1-2:-,-"] {
            let [l, r] = stereo(&grid(text, "w1"), &c, &x);
            assert!(near(&l, &r), "{text}");
            assert!((energy(&l) / energy(&x) - 1.0).abs() < 0.02, "{text}");
        }
    }

    /// Two amps on the two sides of a Split stay apart into a stereo block, and the branch's pan
    /// moves it across.
    #[test]
    fn a_splits_branch_is_the_right_side_until_panned() {
        let x = sine(9_600);
        let mut c = controls();
        c.splits[0].right_db = -30.0;
        let g = grid("g1;3;io;y0,-,d0;1-1:-", "w1;d0:bb");
        let quiet = 10f32.powf(-30.0 / 20.0);
        let at = |scale: f32| x.iter().map(|v| v * scale).collect::<Vec<_>>();
        let [l, r] = stereo(&g, &c, &x);
        assert!(near(&l, &x) && near(&r, &at(quiet)));
        c.paths[1].pan = -1.0;
        let [l, r] = stereo(&g, &c, &x);
        assert!(near(&l, &at(1.0 + quiet)) && near(&r, &at(0.0)));
    }

    /// The left path has its own level and pan there too, mono or made stereo on the way, and they
    /// leave the right one alone.
    #[test]
    fn a_splits_left_path_has_its_own_level_and_pan() {
        let x = sine(9_600);
        let g = grid("g1;3;io;y0,-,d0;1-1:-", "w1;d0:bb");
        let mut c = controls();
        c.splits[0].left_path.level_db = -30.0;
        let quiet = 10f32.powf(-30.0 / 20.0);
        let at = |scale: f32| x.iter().map(|v| v * scale).collect::<Vec<_>>();
        let [l, r] = stereo(&g, &c, &x);
        assert!(near(&l, &at(quiet)) && near(&r, &x));
        c.splits[0].left_path = PathControls {
            level_db: 0.0,
            pan: 1.0,
        };
        let [l, r] = stereo(&g, &c, &x);
        assert!(near(&l, &at(0.0)) && near(&r, &at(2.0)));
        // A stereo equalizer on the left path: both of its sides follow the level.
        c.splits[0].left_path = PathControls {
            level_db: -30.0,
            pan: 0.0,
        };
        let g = grid("g1;3;io;y0,e0,d0;1-1:-", "w1;e0:bb;d0:bb");
        let [l, r] = stereo(&g, &c, &x);
        assert!(near(&l, &at(quiet)) && near(&r, &at(1.0 + quiet)));
        // Made stereo and mono again, it has no side left: it stays in the middle.
        let g = grid("g1;4;io;y0,e0,o0,d0;1-2:-,-", "w1;e0:bb;d0:bb");
        let [l, r] = stereo(&g, &controls(), &x);
        assert!(near(&l, &x) && near(&r, &at(2.0)));
    }

    /// Into a mono Out both sides are averaged.
    #[test]
    fn a_mono_out_hears_both_sides() {
        let x = sine(24_000);
        for text in ["g1;2;io;y0,-;1-1:-", "g1;3;io;y0,-,e0;1-1:-"] {
            let mut rig = Rig::new(48_000.0);
            rig.set_controls(&controls());
            let mut y = x.clone();
            for y in y.chunks_mut(480) {
                rig.process(&grid(text, "w1;e0:bb"), y, None);
            }
            // Once the faders settle.
            assert!(near(&y[12_000..], &x[12_000..]), "{text}");
        }
    }

    /// Switching a block to stereo while playing goes through the same fade as any other change.
    #[test]
    fn going_stereo_does_not_jump() {
        let x: Vec<f32> = (0..48_000)
            .map(|i| 0.3 * (i as f32 * 0.0586).sin())
            .collect();
        let mut rig = Rig::new(48_000.0);
        rig.set_controls(&controls());
        let a = grid("g1;3;io;y0,-,d0;1-1:-", "w1");
        let b = grid("g1;3;io;y0,-,d0;1-1:-", "w1;d0:lb");
        let (mut l, mut r) = (x.clone(), vec![0.0; x.len()]);
        for (k, (l, r)) in l.chunks_mut(480).zip(r.chunks_mut(480)).enumerate() {
            rig.process(if k < 50 { &a } else { &b }, l, Some(r));
        }
        let step = |r: &[f32]| r.windows(2).fold(0.0f32, |m, w| m.max((w[1] - w[0]).abs()));
        for y in [&l, &r] {
            assert!(step(&y[20_000..]) <= step(&l[10_000..20_000]) * 1.5);
        }
    }

    /// A reverb saved last on the main row, before blocks could be stereo, still is: it spreads to
    /// both sides. Every other one is mono until set.
    #[test]
    fn an_old_grids_last_reverb_is_stereo() {
        let mut c = controls();
        c.reverbs = [ReverbControls {
            on: true,
            mix: 1.0,
            ..ReverbControls::default()
        }; REVERBS];
        let x = sine(8_192);
        let run = |grid: Option<Grid>| {
            let [l, r] = stereo(&grid.expect("a valid grid"), &c, &x);
            let differ = |a: &[f32], b: &[f32]| a.iter().zip(b).any(|(a, b)| (a - b).abs() > 1e-3);
            (differ(&l, &x), differ(&l, &r))
        };
        assert_eq!(run(Grid::decode("g1;3;io;-,r0,c0")), (true, false));
        assert_eq!(run(Grid::decode("g1;3;io;-,r0,-")), (true, true));
        let mono = Grid::decode_wired("g1;3;io;-,r0,-", "w1");
        assert_eq!(run(mono), (true, false));
    }
}
