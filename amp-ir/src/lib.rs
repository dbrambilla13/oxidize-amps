//! Cabinet IR files, shared by the plugin and the app: which file, loading it off the audio
//! thread, and handing it to the audio callback. The automatic levels ([`levels`]) are shared
//! the same way.
//!
//! IRs live in one folder ([`ir_dir`]); the plugin saves the chosen file's name with the
//! project, the app with its settings. Loading (reading, resampling, building the [`Cabinet`])
//! happens on the GUI thread or at start-up, never on the audio thread. The audio thread picks
//! a new cabinet up from [`Slot`] with `try_lock` and leaves the old one there, so it never
//! blocks and never frees memory.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, RwLock};

use amp_core::{Cabinet, FilterControls, MAX_IR_SECONDS, OutFilters, SimCab, Smoothed, prepare_ir};

pub mod levels;
pub use levels::{CalibrationState, LevelShared, LevelStage, METRO_BEATS, METRO_BPM};
pub mod nam;
pub use nam::{NamShared, list_nams, nam_dir};
pub mod rig;
pub use rig::{
    AMPS, CAB_STAGES, CABS, DELAYS, EQS, FIVE_BANDS, MODULATIONS, NAMS, PEDALS, REVERBS, RIG_BLOCK,
    Rig, RigControls, SIM_CABS, SPLITS, TONES,
};
pub mod update;

/// The user's home folder: `HOME`, or `USERPROFILE` on Windows, where `HOME` is usually unset.
pub fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_default()
}

/// The folder the IR list is read from: `~/Music/Oxidize Amps/IR` (on Windows
/// `%USERPROFILE%\Music\Oxidize Amps\IR`), or `AMP_SIM_IR_DIR` if set.
pub fn ir_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("AMP_SIM_IR_DIR") {
        return PathBuf::from(dir);
    }
    ir_dir_in(&home_dir().join("Music"))
}

/// The folder of the saved presets, next to the IR folder: `~/Music/Oxidize Amps/Presets`, or
/// `AMP_SIM_PRESET_DIR` if set.
pub fn preset_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("AMP_SIM_PRESET_DIR") {
        return PathBuf::from(dir);
    }
    // Branch only, to remove before the merge to main: sync is tried on a copy, so the player's
    // own presets are never touched.
    let real = music_dir("Presets");
    let copy = real.with_file_name("Presets sync test");
    if !copy.exists() && std::fs::create_dir_all(&copy).is_ok() {
        for file in std::fs::read_dir(&real).into_iter().flatten().flatten() {
            let name = file.file_name();
            if name.to_string_lossy().ends_with(".json") {
                let _ = std::fs::copy(file.path(), copy.join(name));
            }
        }
    }
    copy
}

/// A folder next to the IR folder.
fn music_dir(name: &str) -> PathBuf {
    ir_dir_in(&home_dir().join("Music")).with_file_name(name)
}

/// The tuner's custom tuning, six MIDI notes in a text file next to the presets, shared by the
/// plugin and the app.
fn tuning_file() -> PathBuf {
    preset_dir().with_file_name("custom-tuning.txt")
}

/// The saved custom tuning, if there is a valid one.
pub fn load_custom_tuning() -> Option<[u8; 6]> {
    parse_tuning(&std::fs::read_to_string(tuning_file()).ok()?)
}

/// Save the custom tuning. Errors are ignored: the tuning just does not come back next time.
pub fn save_custom_tuning(notes: [u8; 6]) {
    let text = notes.map(|n| n.to_string()).join(" ");
    let file = tuning_file();
    if let Some(dir) = file.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(file, text);
}

fn parse_tuning(text: &str) -> Option<[u8; 6]> {
    let notes: Vec<u8> = text
        .split_whitespace()
        .map(|n| n.parse().ok())
        .collect::<Option<_>>()?;
    notes.try_into().ok()
}

/// `music/Oxidize Amps/IR`, or the folder of the project's old name while only that one exists,
/// so the rename keeps the user's IRs.
fn ir_dir_in(music: &Path) -> PathBuf {
    let new = music.join("Oxidize Amps").join("IR");
    let old = music.join("Amp Sim").join("IR");
    if !new.exists() && old.exists() {
        old
    } else {
        new
    }
}

/// Open a folder in the Finder, the Explorer or the desktop's file manager, or a web page in the
/// browser. Errors are ignored: the window shows the folder's path anyway.
pub fn reveal(target: impl AsRef<std::ffi::OsStr>) {
    let opener = if cfg!(target_os = "macos") {
        "open"
    } else if cfg!(windows) {
        "explorer"
    } else {
        "xdg-open"
    };
    let _ = std::process::Command::new(opener).arg(target).spawn();
}

/// The `.wav` files in `dir`, sorted by name. Creates the folder if it is missing, so that it is
/// there to be opened and filled.
pub fn list_irs(dir: &Path) -> Vec<String> {
    list_files(dir, ".wav")
}

fn list_files(dir: &Path, extension: &str) -> Vec<String> {
    let _ = std::fs::create_dir_all(dir);
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.to_lowercase().ends_with(extension) && !n.starts_with('.'))
        .collect();
    names.sort_by_key(|n| n.to_lowercase());
    names
}

/// Read a WAV as mono (channels averaged) with its sample rate. Samples are volts at the amp
/// input for DIs (1.0 = 1 V); for IRs only the shape matters.
pub fn read_mono(path: &Path) -> Result<(Vec<f32>, u32), String> {
    let mut reader = hound::WavReader::open(path).map_err(|e| e.to_string())?;
    let spec = reader.spec();
    let channels = spec.channels.max(1) as usize;
    let interleaved: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => reader
            .samples::<f32>()
            .collect::<Result<_, _>>()
            .map_err(|e| e.to_string())?,
        hound::SampleFormat::Int => {
            if spec.bits_per_sample == 0 || spec.bits_per_sample > 32 {
                return Err(format!("unsupported bit depth {}", spec.bits_per_sample));
            }
            let scale = 1.0 / (1u64 << (spec.bits_per_sample - 1)) as f32;
            reader
                .samples::<i32>()
                .map(|s| s.map(|v| v as f32 * scale))
                .collect::<Result<_, _>>()
                .map_err(|e| e.to_string())?
        }
    };
    let mono = interleaved
        .chunks_exact(channels)
        .map(|frame| frame.iter().sum::<f32>() / channels as f32)
        .collect();
    Ok((mono, spec.sample_rate))
}

/// Load `name` from `dir` for a stream at `sample_rate`.
pub fn load(dir: &Path, name: &str, sample_rate: u32) -> Result<Cabinet, String> {
    let (ir, rate) = read_mono(&dir.join(name))?;
    // Cabinet IRs are short: a long file is something else (a song, a DI).
    if ir.len() > 10 * rate.max(1) as usize {
        return Err("too long for a cabinet IR (over 10 s)".into());
    }
    let ir = prepare_ir(ir, rate, sample_rate).map_err(|e| e.to_string())?;
    Ok(Cabinet::new(&ir))
}

/// What is built from a file off the audio thread and played on it.
pub trait Unit: Send {
    fn process(&mut self, block: &mut [f32]);
    fn reset(&mut self);
}

impl Unit for Cabinet {
    fn process(&mut self, block: &mut [f32]) {
        Cabinet::process(self, block);
    }
    fn reset(&mut self) {
        Cabinet::reset(self);
    }
}

/// A unit waiting for the audio thread, or the one it replaced.
struct Slot<T> {
    unit: Option<Box<T>>,
    /// `unit` is new: the audio thread should take it.
    fresh: bool,
}

/// What the GUI, the start-up code and the audio thread share about a block that plays a file.
pub struct FileShared<T> {
    slot: Mutex<Slot<T>>,
    /// The stream's sample rate, set when audio starts, for loads from the window.
    pub sample_rate: AtomicU32,
    /// One line for the window: what is loaded, or what went wrong.
    pub status: RwLock<String>,
}

/// The IR and Cab blocks'.
pub type CabShared = FileShared<Cabinet>;

impl<T> Default for FileShared<T> {
    fn default() -> Self {
        Self {
            slot: Mutex::new(Slot {
                unit: None,
                fresh: false,
            }),
            sample_rate: AtomicU32::default(),
            status: RwLock::default(),
        }
    }
}

impl CabShared {
    /// Load IR `name` (or nothing, if empty) and offer it to the audio thread. Runs on the GUI
    /// thread; drops whatever cabinet the audio thread left behind.
    pub fn select(&self, dir: &Path, name: &str) {
        self.offer(self.load(dir, name));
    }

    /// The cabinet of IR `name` for the stream's rate, if any; the status says how it went.
    pub fn load(&self, dir: &Path, name: &str) -> Option<Box<Cabinet>> {
        self.open(name, |rate| {
            let cab = load(dir, name, rate)?;
            let status = describe(&cab, rate);
            Ok((cab, status))
        })
    }

    /// Compute a simulated cabinet and offer it to the audio thread. Takes milliseconds: not
    /// for the audio thread.
    pub fn select_sim(&self, sim: &SimCab) {
        let rate = self.sample_rate.load(Ordering::Relaxed);
        self.set_status(String::new());
        self.offer((rate != 0).then(|| Box::new(sim.cabinet(rate))));
    }
}

impl<T> FileShared<T> {
    /// What `load` gives for the stream's rate, with its status line; nothing for an empty
    /// `name` or while there is no stream.
    fn open(
        &self,
        name: &str,
        load: impl FnOnce(u32) -> Result<(T, String), String>,
    ) -> Option<Box<T>> {
        let rate = self.sample_rate.load(Ordering::Relaxed);
        if name.is_empty() || rate == 0 {
            self.set_status(String::new());
            return None;
        }
        match load(rate) {
            Ok((unit, status)) => {
                self.set_status(status);
                Some(Box::new(unit))
            }
            Err(err) => {
                self.set_status(format!("{name}: {err}"));
                None
            }
        }
    }

    /// Before the stream starts at `rate`: take what waits for the audio thread, which a load for
    /// the new rate supersedes, out of the way.
    pub fn restart(&self, rate: u32) {
        self.sample_rate.store(rate, Ordering::Relaxed);
        self.offer(None);
        self.slot.lock().unwrap_or_else(|e| e.into_inner()).fresh = false;
    }

    fn offer(&self, unit: Option<Box<T>>) {
        let old = {
            let mut slot = self.slot.lock().unwrap_or_else(|e| e.into_inner());
            slot.fresh = true;
            std::mem::replace(&mut slot.unit, unit)
        };
        drop(old);
    }

    /// Drop a unit the audio thread has finished with. Cheap; called every frame.
    pub fn collect(&self) {
        let old = match self.slot.try_lock() {
            Ok(mut slot) if !slot.fresh => slot.unit.take(),
            _ => None,
        };
        drop(old);
    }

    pub fn set_status(&self, status: String) {
        *self.status.write().unwrap_or_else(|e| e.into_inner()) = status;
    }

    pub fn status(&self) -> String {
        self.status
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
}

/// Crossfade time when the block is switched in or out.
const FADE_MS: f32 = 10.0;
/// Crossfade time from one unit to the next: long enough for a new cabinet's lows to build up.
const SWAP_MS: f32 = 30.0;

/// A block that plays a file, as the audio thread runs it: the current unit (if any), a crossfade
/// to bypass, and the hand-over from [`FileShared`]. Real-time safe once built.
pub struct FileStage<T> {
    unit: Option<Box<T>>,
    /// The unit before this one: heard until `swap` ends, then left in the slot.
    old: Option<Box<T>>,
    /// The new unit's share, 0 to 1, and how much it grows per sample.
    swap: f32,
    swap_step: f32,
    /// 1 with the block in, 0 bypassed, so the switch does not click.
    mix: Smoothed,
    /// The unit was skipped while bypassed: clear its history before it plays again.
    stale: bool,
    dry: Vec<f32>,
    fading: Vec<f32>,
}

impl<T: Unit> FileStage<T> {
    /// Blocks passed to [`Self::process`] must be at most `max_block` samples long.
    pub fn new(sample_rate: f32, max_block: usize) -> Self {
        Self {
            unit: None,
            old: None,
            swap: 1.0,
            swap_step: 1000.0 / (SWAP_MS * sample_rate),
            mix: Smoothed::new(1.0, FADE_MS, sample_rate),
            stale: false,
            dry: vec![0.0; max_block],
            fading: vec![0.0; max_block],
        }
    }

    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        self.mix.set_time(FADE_MS, sample_rate);
        self.swap_step = 1000.0 / (SWAP_MS * sample_rate);
    }

    /// Install a unit directly (off the audio thread: at start-up).
    pub fn set(&mut self, unit: Option<Box<T>>) {
        self.unit = unit;
    }

    pub(crate) fn unit(&self) -> Option<&T> {
        self.unit.as_deref()
    }

    /// The units now playing: the current one and the one fading out.
    pub(crate) fn units(&mut self) -> impl Iterator<Item = &mut T> {
        [&mut self.unit, &mut self.old]
            .into_iter()
            .filter_map(|u| u.as_deref_mut())
    }

    pub fn reset(&mut self) {
        if let Some(unit) = &mut self.unit {
            unit.reset();
        }
        self.swap = 1.0;
    }

    /// Fade to a unit the GUI loaded, leaving the old one in the slot for the GUI to free.
    /// Never blocks: if the GUI holds the lock, or the last fade is still going, try again next
    /// block.
    pub fn take_new(&mut self, shared: &FileShared<T>) {
        if self.swap < 1.0 {
            return;
        }
        let Ok(mut slot) = shared.slot.try_lock() else {
            return;
        };
        if slot.fresh {
            slot.fresh = false;
            let new = std::mem::replace(&mut slot.unit, self.old.take());
            self.old = std::mem::replace(&mut self.unit, new);
            self.swap = 0.0;
        } else if slot.unit.is_none() {
            slot.unit = self.old.take();
        }
    }

    /// Run the unit on `block`, crossfading towards bypass when `on` is false.
    pub fn process(&mut self, block: &mut [f32], on: bool) {
        self.run(block, on, T::process);
    }

    /// [`FileStage::process`] with the unit's own way of running a side.
    pub fn run(&mut self, block: &mut [f32], on: bool, run: fn(&mut T, &mut [f32])) {
        if self.unit.is_none() && self.swap >= 1.0 {
            return;
        }
        self.mix.set_target(if on { 1.0 } else { 0.0 });
        if !on && self.mix.next_value() < 1e-4 {
            self.mix.snap();
            self.stale = true;
            self.swap = 1.0;
            return;
        }
        if self.stale {
            if let Some(unit) = &mut self.unit {
                unit.reset();
            }
            self.stale = false;
        }
        let dry = &mut self.dry[..block.len()];
        dry.copy_from_slice(block);
        if let Some(unit) = &mut self.unit {
            run(unit, block);
        }
        if self.swap < 1.0 {
            // No unit, before or after, is the dry signal.
            let fading = &mut self.fading[..block.len()];
            fading.copy_from_slice(dry);
            if let Some(old) = &mut self.old {
                run(old, fading);
            }
            for (new, &old) in block.iter_mut().zip(fading.iter()) {
                *new = old + self.swap * (*new - old);
                self.swap = (self.swap + self.swap_step).min(1.0);
            }
        }
        for (out, &d) in block.iter_mut().zip(dry.iter()) {
            let mix = self.mix.next_value();
            *out = d + mix * (*out - d);
        }
    }
}

/// An IR or Cab block: the convolver and the cabinet's own filters after it.
pub struct CabStage {
    pub file: FileStage<Cabinet>,
    /// The cabinet's own high-pass and low-pass, after the convolution: left (or mono) and right.
    filters: [OutFilters; 2],
}

impl CabStage {
    /// Blocks passed to [`CabStage::process`] must be at most `max_block` samples long.
    pub fn new(sample_rate: f32, max_block: usize) -> Self {
        Self {
            file: FileStage::new(sample_rate, max_block),
            filters: std::array::from_fn(|_| OutFilters::new(sample_rate)),
        }
    }

    /// The filters go with the cabinet: the caller passes them off when the cabinet is.
    pub fn set_filters(&mut self, filters: FilterControls) {
        for f in &mut self.filters {
            f.set_controls(filters);
        }
    }

    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        self.file.set_sample_rate(sample_rate);
        for f in &mut self.filters {
            f.set_sample_rate(sample_rate);
        }
    }

    pub fn reset(&mut self) {
        self.file.reset();
        for f in &mut self.filters {
            f.reset();
        }
    }

    /// Run the cabinet and its filters on `block`. The filters work without an IR too.
    pub fn process(&mut self, block: &mut [f32], on: bool) {
        self.file.process(block, on);
        self.filters[0].process(block);
    }

    /// [`CabStage::process`] on both sides of a stereo signal, through the same cabinet: each side
    /// hears the microphones panned to it.
    pub fn process_stereo(&mut self, left: &mut [f32], right: &mut [f32], on: bool) {
        // The right goes through the same fades as the left: both start from the same state.
        let f = &self.file;
        let fades = (f.swap, f.mix, f.stale);
        self.file.run(left, on, Cabinet::process_left);
        self.filters[0].process(left);
        let f = &mut self.file;
        (f.swap, f.mix, f.stale) = fades;
        f.run(right, on, Cabinet::process_right);
        self.filters[1].process(right);
    }
}

pub fn describe(cab: &Cabinet, sample_rate: u32) -> String {
    let ms = 1000.0 * cab.len() as f32 / sample_rate as f32;
    let cut = if cab.len() as f32 >= MAX_IR_SECONDS * sample_rate as f32 {
        " (cut)"
    } else {
        ""
    };
    format!("{ms:.0} ms at {:.1} kHz{cut}", sample_rate as f32 / 1000.0)
}

#[cfg(test)]
mod tests {
    #[test]
    fn custom_tuning_text_is_six_notes() {
        assert_eq!(
            super::parse_tuning("38 45 50 55 59 64"),
            Some([38, 45, 50, 55, 59, 64])
        );
        assert_eq!(super::parse_tuning("38 45 50"), None);
        assert_eq!(super::parse_tuning("a b c d e f"), None);
    }

    use super::*;

    #[test]
    fn bypass_crossfades_and_stays_aligned() {
        let mut stage = CabStage::new(48_000.0, 64);
        stage.file.set(Some(Box::new(Cabinet::new(&[0.0, 1.0]))));
        // Cab on: a one-sample delay.
        let mut block: Vec<f32> = (1..=64).map(|i| i as f32).collect();
        stage.process(&mut block, true);
        assert_eq!(block[0], 0.0);
        assert_eq!(block[10], 10.0);
        // Bypassed long enough, the dry signal comes through untouched.
        for _ in 0..200 {
            let mut b = vec![1.0; 64];
            stage.process(&mut b, false);
        }
        let mut b: Vec<f32> = (0..64).map(|i| i as f32).collect();
        let expect = b.clone();
        stage.process(&mut b, false);
        assert_eq!(b, expect);
    }

    #[test]
    fn microphones_panned_apart_make_a_mono_signal_stereo() {
        use amp_core::SimControl;
        let mut sim = SimCab::default();
        for (control, value) in [
            (SimControl::Mic2, 3.0),
            (SimControl::Pan, -1.0),
            (SimControl::Pan2, 1.0),
        ] {
            sim.set(control, value);
        }
        let mut stage = CabStage::new(48_000.0, 64);
        stage.file.set(Some(Box::new(sim.cabinet(48_000))));
        let mut click = [0.0; 64];
        click[0] = 0.1;
        let (mut left, mut right, mut mono) = (click, click, click);
        stage.process_stereo(&mut left, &mut right, true);
        assert_ne!(left, right);
        stage.reset();
        stage.process(&mut mono, true);
        assert!(mono != left && mono != right);
    }

    #[test]
    fn a_new_cabinet_fades_in_and_the_old_one_comes_back() {
        let shared = CabShared::default();
        let mut stage = CabStage::new(48_000.0, 64);
        stage.file.set(Some(Box::new(Cabinet::new(&[1.0]))));
        shared.offer(Some(Box::new(Cabinet::new(&[-1.0]))));
        let mut last = 1.0;
        for _ in 0..40 {
            stage.file.take_new(&shared);
            let mut block = [1.0; 64];
            stage.process(&mut block, true);
            for x in block {
                assert!((x - last).abs() < 0.01, "{last} to {x}");
                last = x;
            }
        }
        assert_eq!(last, -1.0);
        // The old one waits in the slot for the window to free it.
        assert!(stage.file.old.is_none());
        assert!(shared.slot.lock().unwrap().unit.is_some());
        shared.collect();
        assert!(shared.slot.lock().unwrap().unit.is_none());
        // And out again, to no cabinet at all.
        shared.offer(None);
        for _ in 0..40 {
            stage.file.take_new(&shared);
            let mut block = [1.0; 64];
            stage.process(&mut block, true);
            last = block[63];
        }
        assert_eq!(last, 1.0);
    }

    fn write_wav(path: &Path, samples: &[f32], rate: u32) {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: rate,
            bits_per_sample: 24,
            sample_format: hound::SampleFormat::Int,
        };
        let mut w = hound::WavWriter::create(path, spec).unwrap();
        for &s in samples {
            w.write_sample((s * 8_388_607.0) as i32).unwrap();
        }
        w.finalize().unwrap();
    }

    #[test]
    fn ir_dir_falls_back_to_the_old_name() {
        let music = std::env::temp_dir().join(format!("amp-sim-music-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&music);
        let new = music.join("Oxidize Amps").join("IR");
        let old = music.join("Amp Sim").join("IR");
        assert_eq!(ir_dir_in(&music), new);
        std::fs::create_dir_all(&old).unwrap();
        assert_eq!(ir_dir_in(&music), old);
        std::fs::create_dir_all(&new).unwrap();
        assert_eq!(ir_dir_in(&music), new);
        std::fs::remove_dir_all(&music).unwrap();
    }

    #[test]
    fn lists_loads_and_hands_over() {
        let dir = std::env::temp_dir().join(format!("amp-sim-ir-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(list_irs(&dir).is_empty());
        let ir: Vec<f32> = (0..2000)
            .map(|i| (-(i as f32) / 200.0).exp() * 0.5)
            .collect();
        write_wav(&dir.join("b.wav"), &ir, 44_100);
        write_wav(&dir.join("A.WAV"), &ir, 48_000);
        std::fs::write(dir.join("notes.txt"), "x").unwrap();
        assert_eq!(list_irs(&dir), ["A.WAV", "b.wav"]);

        let shared = CabShared::default();
        shared.sample_rate.store(48_000, Ordering::Relaxed);
        shared.select(&dir, "b.wav");
        assert!(
            shared.status().contains("ms at 48.0 kHz"),
            "{}",
            shared.status()
        );
        {
            let slot = shared.slot.lock().unwrap();
            assert!(slot.fresh);
            // Resampled from 44.1 to 48 kHz.
            assert_eq!(slot.unit.as_ref().unwrap().len(), 2177);
        }
        shared.select(&dir, "missing.wav");
        assert!(shared.status().starts_with("missing.wav:"));
        assert!(shared.slot.lock().unwrap().unit.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
