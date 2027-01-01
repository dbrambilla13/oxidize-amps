//! What every audio backend has in common: what the window and the audio thread share, and the
//! rig as the audio thread runs it. The desktop's streams are in `audio.rs`, the browser's in
//! `web.rs`.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use amp_ir::{
    CAB_STAGES, CabShared, LevelShared, LevelStage, NAMS, NamShared, Rig, RigControls, lock,
};
use amp_ui::Grid;

/// Sample rates offered when a device supports them.
pub const RATES: [u32; 4] = [44_100, 48_000, 88_200, 96_000];

/// The longest block the output callback processes at once; longer callbacks are split.
pub const BLOCK: usize = 1024;

#[derive(Debug, Clone, PartialEq)]
pub struct DeviceInfo {
    pub name: String,
    pub channels: u16,
    pub rates: Vec<u32>,
}

/// Every block's controls and the grid, as the audio thread needs them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Live {
    pub rig: RigControls,
    /// The grid the rig runs.
    pub grid: Grid,
}

pub struct Shared {
    /// What the window sets; the output callback reads it with `try_lock` (a busy lock keeps
    /// the previous values for one block).
    pub controls: Mutex<Live>,
    /// Each convolver's cabinet ([`CAB_STAGES`]), loaded off the audio thread.
    pub cabs: [CabShared; CAB_STAGES],
    /// Each NAM block's capture, likewise.
    pub nams: [NamShared; NAMS],
    pub levels: LevelShared,
    /// Peaks since the window last looked, as `f32` bits (non-negative, so `fetch_max` works).
    pub in_peak: AtomicU32,
    /// Left and right.
    pub out_peak: [AtomicU32; 2],
    /// Blocks the output had to fill with silence because the input was late.
    pub dropouts: AtomicU32,
    /// The highest CPU load since the window last looked, as `f32` bits: the output callback's
    /// time over the time its buffer lasts (1.0 is the whole budget).
    pub load: AtomicU32,
    /// The last stream error, for the window.
    pub error: Mutex<Option<String>>,
}

impl Shared {
    pub fn new(live: Live) -> Self {
        Self {
            controls: Mutex::new(live),
            cabs: Default::default(),
            nams: Default::default(),
            levels: LevelShared::default(),
            in_peak: AtomicU32::new(0),
            out_peak: Default::default(),
            dropouts: AtomicU32::new(0),
            load: AtomicU32::new(0),
            error: Mutex::new(None),
        }
    }

    /// The input peak and the output's two (left, right) since the last call, then reset.
    pub fn take_peaks(&self) -> (f32, [f32; 2]) {
        let take = |peak: &AtomicU32| f32::from_bits(peak.swap(0, Ordering::Relaxed));
        (take(&self.in_peak), self.out_peak.each_ref().map(take))
    }

    /// The highest CPU load since the last call, then reset.
    pub fn take_load(&self) -> f32 {
        f32::from_bits(self.load.swap(0, Ordering::Relaxed))
    }

    /// The stream's rate, for the files and cabinets the window loads.
    pub fn set_sample_rate(&self, rate: u32) {
        for cab in &self.cabs {
            cab.sample_rate.store(rate, Ordering::Relaxed);
        }
        for nam in &self.nams {
            nam.sample_rate.store(rate, Ordering::Relaxed);
        }
    }

    pub fn report(&self, err: impl std::fmt::Display) {
        if let Ok(mut e) = self.error.try_lock() {
            *e = Some(err.to_string());
        }
    }
}

/// What actually opened.
#[derive(Debug, Clone, PartialEq)]
pub struct Running {
    pub input: String,
    pub output: String,
    pub input_channels: u16,
    pub output_channels: u16,
    pub sample_rate: u32,
    /// `None` when the device refused the requested size and chose its own.
    pub buffer: Option<u32>,
    /// Input buffer + ring priming + output buffer, in ms (the converters add a little more).
    pub latency_ms: f32,
}

/// Every block, run the way the grid draws them, with the levels around them.
pub struct Player {
    rig: Rig,
    grid: Grid,
    levels: LevelStage,
    shared: Arc<Shared>,
}

impl Player {
    /// Off the audio thread: allocates every buffer.
    pub fn new(rate: f32, shared: Arc<Shared>) -> Self {
        let live = *lock(&shared.controls);
        let mut rig = Rig::new(rate);
        rig.set_controls(&live.rig);
        rig.reset();
        Self {
            rig,
            grid: live.grid,
            levels: LevelStage::new(rate),
            shared,
        }
    }

    /// Take what the window changed. Real-time safe, as is [`Self::process`].
    pub fn update(&mut self) {
        if let Ok(live) = self.shared.controls.try_lock() {
            self.rig.set_controls(&live.rig);
            self.grid = live.grid;
        }
        for (cab, shared) in self.rig.cabs.iter_mut().zip(&self.shared.cabs) {
            cab.file.take_new(shared);
        }
        for (nam, shared) in self.rig.nams.iter_mut().zip(&self.shared.nams) {
            nam.take_new(shared);
        }
    }

    /// The guitar in `left`, at most [`BLOCK`] samples, becomes the output's two sides; without
    /// `stereo` both hear the whole sound.
    pub fn process(&mut self, left: &mut [f32], right: &mut [f32], stereo: bool) {
        let levels = &self.shared.levels;
        self.levels.before(left, levels);
        if stereo {
            self.rig.process(&self.grid, left, Some(right));
        } else {
            self.rig.process(&self.grid, left, None);
            right.copy_from_slice(left);
        }
        self.levels.after(left, levels);
        self.levels
            .protect(levels, &mut self.rig, true, left, Some(right));
        self.levels.mute(levels, left, Some(right));
        self.levels.click(levels, left, Some(right));
    }
}
