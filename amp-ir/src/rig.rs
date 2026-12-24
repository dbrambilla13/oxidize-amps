//! Every block of the grid, run the way the grid draws them: the gate first, then column by
//! column, with branches splitting off the main row and merging back, each path at its level
//! and pan. The plugin and the app share it.

use amp_core::{
    AMP_EQ_BANDS, Amp, Controls, Delay, DelayControls, EqControls, Fader, FilterControls,
    GateControls, GraphicEq, Modulation, ModulationControls, NoiseGate, OutFilters,
    OverdriveControls, PathControls, Pedal, Reverb, ReverbControls, ToneEq, ToneEqControls,
};
use amp_ui::{BlockKind, Grid, Step, grid::MAX_ROWS};

use crate::CabStage;

/// The rig works in chunks of at most this many samples.
pub const RIG_BLOCK: usize = 512;

/// Fade out before a new grid and fade in after it, in ms.
const DUCK_DOWN_MS: f32 = 5.0;
const DUCK_UP_MS: f32 = 10.0;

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
pub const EQS: usize = BlockKind::Eq.copies() as usize;
pub const TONES: usize = BlockKind::Tone.copies() as usize;
pub const FIVE_BANDS: usize = BlockKind::FiveBand.copies() as usize;

/// Everything the rig's blocks are set to, as the audio thread needs it. Each copy of a block
/// has its own controls, indexed by [`amp_ui::BlockId::copy`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RigControls {
    /// The In block's noise gate, before every block.
    pub gate: GateControls,
    /// Input trim in dB, shared by every pedal and amp: brings the interface to a guitar's
    /// volts.
    pub input_db: f32,
    pub pedals: [OverdriveControls; PEDALS],
    /// Each amp's controls. Their gate, overdrive and Input are not read: the rig's own count.
    pub amps: [Controls; AMPS],
    /// Each convolver's, in [`CAB_STAGES`]' order.
    pub cabs_on: [bool; CAB_STAGES],
    /// Each cabinet's own filters (off with the cabinet).
    pub cab_filters: [FilterControls; CAB_STAGES],
    pub delays: [DelayControls; DELAYS],
    pub reverbs: [ReverbControls; REVERBS],
    pub modulations: [ModulationControls; MODULATIONS],
    /// The EQ blocks.
    pub eqs: [EqControls; EQS],
    /// The three-band tone EQ pedals.
    pub tones: [ToneEqControls; TONES],
    /// The five-band EQ pedals.
    pub five_bands: [EqControls<AMP_EQ_BANDS>; FIVE_BANDS],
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
            input_db: Controls::default().input_db,
            pedals: [OverdriveControls::default(); PEDALS],
            amps: [Controls::default(); AMPS],
            cabs_on: [true; CAB_STAGES],
            cab_filters: [FilterControls::default(); CAB_STAGES],
            delays: [DelayControls::default(); DELAYS],
            reverbs: [ReverbControls::default(); REVERBS],
            modulations: [ModulationControls::default(); MODULATIONS],
            eqs: [EqControls::default(); EQS],
            tones: [ToneEqControls::default(); TONES],
            five_bands: [EqControls::default(); FIVE_BANDS],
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
    pub delays: [Delay; DELAYS],
    pub reverbs: [Reverb; REVERBS],
    pub modulations: [Modulation; MODULATIONS],
    pub eqs: [GraphicEq; EQS],
    pub tones: [ToneEq; TONES],
    pub five_bands: [GraphicEq<AMP_EQ_BANDS>; FIVE_BANDS],
    cabs_on: [bool; CAB_STAGES],
    /// The Out block's equalizer and filters, left and right.
    out_eq: [GraphicEq; 2],
    out_filters: [OutFilters; 2],
    faders: [Fader; MAX_ROWS],
    /// Each branch's signal (row 0, the main row, runs in the caller's buffer).
    branches: [Vec<f32>; MAX_ROWS],
    /// The stereo bus at Out.
    out: [Vec<f32>; 2],
    /// The grid in use. A new one is not run at once: the output fades down on the old one, the
    /// blocks are cleared (what they hold belongs to the old order) and it fades up.
    active: Option<Grid>,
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
            delays: std::array::from_fn(|_| Delay::new(sample_rate)),
            reverbs: std::array::from_fn(|_| Reverb::new(sample_rate)),
            modulations: std::array::from_fn(|_| Modulation::new(sample_rate)),
            eqs: std::array::from_fn(|_| GraphicEq::new(sample_rate)),
            tones: std::array::from_fn(|_| ToneEq::new(sample_rate)),
            five_bands: std::array::from_fn(|_| GraphicEq::five_band(sample_rate)),
            cabs_on: [true; CAB_STAGES],
            out_eq: std::array::from_fn(|_| GraphicEq::new(sample_rate)),
            out_filters: std::array::from_fn(|_| OutFilters::new(sample_rate)),
            faders: std::array::from_fn(|_| Fader::new(sample_rate)),
            branches: std::array::from_fn(|_| vec![0.0; RIG_BLOCK]),
            out: std::array::from_fn(|_| vec![0.0; RIG_BLOCK]),
            active: None,
            next: None,
            held: None,
            duck: 1.0,
            duck_down: 0.0,
            duck_up: 0.0,
        };
        rig.set_sample_rate(sample_rate);
        rig
    }

    /// Off the audio thread. Keeps the cabinets, which the caller loads for the rate.
    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        self.gate.set_sample_rate(sample_rate);
        for amp in &mut self.amps {
            amp.set_sample_rate(sample_rate);
        }
        let factor = self.amps[0].oversampling();
        for pedal in &mut self.pedals {
            pedal.set_sample_rate(sample_rate);
            pedal.set_oversampling(factor);
        }
        for cab in &mut self.cabs {
            cab.set_sample_rate(sample_rate);
        }
        for d in &mut self.delays {
            d.set_sample_rate(sample_rate);
        }
        for r in &mut self.reverbs {
            r.set_sample_rate(sample_rate);
        }
        for m in &mut self.modulations {
            m.set_sample_rate(sample_rate);
        }
        for e in &mut self.eqs {
            e.set_sample_rate(sample_rate);
        }
        for t in &mut self.tones {
            t.set_sample_rate(sample_rate);
        }
        for e in &mut self.five_bands {
            e.set_sample_rate(sample_rate);
        }
        for e in &mut self.out_eq {
            e.set_sample_rate(sample_rate);
        }
        for f in &mut self.out_filters {
            f.set_sample_rate(sample_rate);
        }
        for f in &mut self.faders {
            f.set_sample_rate(sample_rate);
        }
        self.duck_down = 1.0 / (DUCK_DOWN_MS * 1e-3 * sample_rate);
        self.duck_up = 1.0 / (DUCK_UP_MS * 1e-3 * sample_rate);
        self.reset();
    }

    /// Real-time safe. A change of an amp's style (or its jumped channels) rebuilds its stages,
    /// which is not glitch-free: it waits for the same fade as a grid change.
    pub fn set_controls(&mut self, rig: &RigControls) {
        let rebuilds = self.amps.iter().zip(rig.amps).any(|(amp, c)| {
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
        for ((cab, f), on) in self.cabs.iter_mut().zip(rig.cab_filters).zip(rig.cabs_on) {
            cab.set_filters(FilterControls {
                high_pass: f.high_pass && on,
                low_pass: f.low_pass && on,
                ..f
            });
        }
        for (d, c) in self.delays.iter_mut().zip(rig.delays) {
            d.set_controls(c);
        }
        for (r, c) in self.reverbs.iter_mut().zip(rig.reverbs) {
            r.set_controls(c);
        }
        for (m, c) in self.modulations.iter_mut().zip(rig.modulations) {
            m.set_controls(c);
        }
        for (e, c) in self.eqs.iter_mut().zip(rig.eqs) {
            e.set_controls(c);
        }
        for (t, c) in self.tones.iter_mut().zip(rig.tones) {
            t.set_controls(c);
        }
        for (e, c) in self.five_bands.iter_mut().zip(rig.five_bands) {
            e.set_controls(c);
        }
        for e in &mut self.out_eq {
            e.set_controls(rig.eq);
        }
        for f in &mut self.out_filters {
            f.set_controls(rig.filters);
        }
        for (f, path) in self.faders.iter_mut().zip(rig.paths) {
            f.set_controls(path);
        }
    }

    /// Clear all state. Real-time safe.
    pub fn reset(&mut self) {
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
        for d in &mut self.delays {
            d.reset();
        }
        for r in &mut self.reverbs {
            r.reset();
        }
        for m in &mut self.modulations {
            m.reset();
        }
        for e in &mut self.eqs {
            e.reset();
        }
        for t in &mut self.tones {
            t.reset();
        }
        for e in &mut self.five_bands {
            e.reset();
        }
        for e in &mut self.out_eq {
            e.reset();
        }
        for f in &mut self.out_filters {
            f.reset();
        }
        for f in &mut self.faders {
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
            let active = *self.active.get_or_insert(*grid);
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
                self.active = Some(next);
                if let Some(held) = self.held.take() {
                    self.apply_controls(&held);
                }
                self.reset();
                swapped = true;
            }
        }
    }

    fn process_chunk(&mut self, grid: &Grid, main: &mut [f32], right: Option<&mut [f32]>) {
        let n = main.len();
        self.gate.process(main);
        let Self {
            pedals,
            amps,
            cabs,
            delays,
            reverbs,
            modulations,
            eqs,
            tones,
            five_bands,
            cabs_on,
            faders,
            branches,
            out,
            ..
        } = self;
        let [out_l, out_r] = out;
        let (out_l, out_r) = (&mut out_l[..n], &mut out_r[..n]);
        let stereo = right.is_some();
        let stereo_reverb = if stereo { grid.stereo_reverb() } else { None };
        // Branches that run on to Out, and whether the last reverb made the main row stereo.
        let mut at_end = [false; MAX_ROWS];
        let mut main_stereo = false;
        grid.for_each_step(|step| match step {
            Step::Split { row } => branches[row][..n].copy_from_slice(main),
            Step::Block { row, id } => {
                let buf = if row == 0 {
                    &mut *main
                } else {
                    &mut branches[row][..n]
                };
                let copy = usize::from(id.copy);
                match id.kind {
                    BlockKind::Overdrive => pedals[copy].process(buf),
                    BlockKind::Amp => amps[copy].process(buf),
                    BlockKind::Cab => cabs[copy].process(buf, cabs_on[copy]),
                    BlockKind::SimCab => {
                        cabs[CABS + copy].process(buf, cabs_on[CABS + copy]);
                    }
                    BlockKind::Delay => delays[copy].process(buf),
                    // Last on the main row, after every merge: nothing mono follows it.
                    BlockKind::Reverb if stereo_reverb == Some(id) => {
                        reverbs[copy].process_stereo(buf, out_r);
                        main_stereo = true;
                    }
                    BlockKind::Reverb => reverbs[copy].process(buf),
                    BlockKind::Modulation => modulations[copy].process(buf),
                    BlockKind::Eq => eqs[copy].process(buf),
                    BlockKind::Tone => tones[copy].process(buf),
                    BlockKind::FiveBand => five_bands[copy].process(buf),
                }
            }
            Step::Merge { row, at_end: true } => at_end[row] = true,
            Step::Merge { row, .. } => faders[row].add_mono(&branches[row][..n], main),
        });

        if let Some(right) = right {
            if main_stereo {
                faders[0].scale_stereo(main, out_r);
                right.copy_from_slice(out_r);
            } else {
                out_l.fill(0.0);
                out_r.fill(0.0);
                faders[0].add_stereo(main, out_l, out_r);
                for row in 1..MAX_ROWS {
                    if at_end[row] {
                        faders[row].add_stereo(&branches[row][..n], out_l, out_r);
                    }
                }
                main.copy_from_slice(out_l);
                right.copy_from_slice(out_r);
            }
            self.out_eq[1].process(right);
            self.out_filters[1].process(right);
        } else {
            out_l.fill(0.0);
            faders[0].add_mono(main, out_l);
            for row in 1..MAX_ROWS {
                if at_end[row] {
                    faders[row].add_mono(&branches[row][..n], out_l);
                }
            }
            main.copy_from_slice(out_l);
        }
        self.out_eq[0].process(main);
        self.out_filters[0].process(main);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
        assert!(grid.place(BlockId::new(BlockKind::SimCab, 1), 0, 3));
        let run = |cabs_on| {
            let mut rig = Rig::new(48_000.0);
            rig.cabs[0].set(Some(Box::new(Cabinet::new(&[2.0]))));
            rig.cabs[CABS + 1].set(Some(Box::new(Cabinet::new(&[3.0]))));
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

    /// A preset that changes an amp's style rebuilds its stages: the fade must hide it.
    #[test]
    fn changing_an_amp_style_does_not_jump() {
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
        let mut rig = Rig::new(48_000.0);
        let grid = Grid::default();
        let x: Vec<f32> = (0..96_000)
            .map(|i| 0.3 * (i as f32 * 0.0586).sin())
            .collect();
        let mut y = x.clone();
        for (k, chunk) in y.chunks_mut(480).enumerate() {
            rig.set_controls(if k < 100 { &a } else { &b });
            rig.process(&grid, chunk, None);
        }
        let step = |r: &[f32]| r.windows(2).fold(0.0f32, |m, w| m.max((w[1] - w[0]).abs()));
        let steady = step(&y[30_000..40_000]).max(step(&y[80_000..]));
        assert!(step(&y[40_000..80_000]) <= steady * 1.5, "{steady}");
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

    /// Reverbs go anywhere: one mid-row or on a branch runs mono, only the main row's last one
    /// spreads to both sides.
    #[test]
    fn only_the_last_reverb_is_stereo() {
        let mut c = controls();
        c.reverbs = [ReverbControls {
            on: true,
            mix: 1.0,
            ..ReverbControls::default()
        }; REVERBS];
        let run = |grid: &Grid| {
            let mut rig = Rig::new(48_000.0);
            rig.set_controls(&c);
            rig.reset();
            let x = sine(8192);
            let (mut l, mut r) = (x.clone(), vec![0.0; x.len()]);
            rig.process(grid, &mut l, Some(&mut r));
            let wet = (0..x.len()).any(|i| (l[i] - x[i]).abs() > 1e-3);
            let wide = (0..x.len()).any(|i| (l[i] - r[i]).abs() > 1e-3);
            (wet, wide)
        };
        let mut grid = Grid::default();
        for col in 0..3 {
            assert!(grid.remove(0, col));
        }
        // Mid-row, before a cabinet: mono.
        assert!(grid.place(BlockId::new(BlockKind::Reverb, 0), 0, 1));
        assert!(grid.place(BlockId::new(BlockKind::Cab, 0), 0, 2));
        assert_eq!(run(&grid), (true, false));
        // On a branch: mono too.
        assert!(grid.add_branch(Span { first: 3, last: 3 }));
        assert!(grid.place(BlockId::new(BlockKind::Reverb, 1), 1, 3));
        assert_eq!(run(&grid), (true, false));
        // Last on the main row, after every merge: stereo.
        assert!(grid.remove(1, 3) && grid.remove_branch(1));
        assert!(grid.place(BlockId::new(BlockKind::Reverb, 2), 0, 4));
        assert_eq!(run(&grid), (true, true));
    }
}
