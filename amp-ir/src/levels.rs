//! Automatic Input and Output levels for the plugin and the app: the window asks for a
//! calibration and reads the result; the audio thread listens.
//!
//! The hand-over is atomics only, so the audio thread never waits.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering};

use amp_core::tuner::STRUM_SAMPLES;
use amp_core::{Calibration, InputCalibrator, OutputCalibrator, OutputGuard};

use crate::Rig;
use crate::rig::DELAYS;

const IDLE: u8 = 0;
const LISTENING: u8 = 1;
const DONE: u8 = 2;
const SILENT: u8 = 3;

/// What the window shows about a calibration.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CalibrationState {
    Idle,
    /// Listening; the fraction of the time gone.
    Listening(f32),
    /// Finished: [`LevelShared::take_calibration`] hands the result over.
    Finished,
}

/// One calibration's hand-over: asked by the window, answered by the audio thread.
#[derive(Debug, Default)]
struct Slot {
    request: AtomicBool,
    state: AtomicU8,
    progress: AtomicU32,
    result_db: AtomicU32,
}

impl Slot {
    fn start(&self) {
        self.progress.store(0, Ordering::Relaxed);
        self.state.store(LISTENING, Ordering::Release);
        self.request.store(true, Ordering::Release);
    }

    fn state(&self) -> CalibrationState {
        match self.state.load(Ordering::Acquire) {
            LISTENING => {
                CalibrationState::Listening(f32::from_bits(self.progress.load(Ordering::Relaxed)))
            }
            DONE | SILENT => CalibrationState::Finished,
            _ => CalibrationState::Idle,
        }
    }

    /// The result once (`Ok(db)` or `Err(())` for silence), then back to idle.
    fn take(&self) -> Option<Result<f32, ()>> {
        let result = match self.state.load(Ordering::Acquire) {
            DONE => Ok(f32::from_bits(self.result_db.load(Ordering::Relaxed))),
            SILENT => Err(()),
            _ => return None,
        };
        self.state.store(IDLE, Ordering::Relaxed);
        Some(result)
    }

    /// Audio thread: publish progress and, once there is one, the result.
    fn publish(&self, progress: f32, result: Option<Calibration>) {
        self.progress.store(progress.to_bits(), Ordering::Relaxed);
        match result {
            Some(Calibration::InputDb(db) | Calibration::OutputChangeDb(db)) => {
                self.result_db.store(db.to_bits(), Ordering::Relaxed);
                self.state.store(DONE, Ordering::Release);
            }
            Some(Calibration::Silent) => self.state.store(SILENT, Ordering::Release),
            None => {}
        }
    }
}

/// How long the output takes to fade out or in when the tuner opens or closes.
const MUTE_FADE: f32 = 0.015;

/// The metronome's range, in beats per minute, and of beats per bar.
pub const METRO_BPM: std::ops::RangeInclusive<u32> = 30..=300;
pub const METRO_BEATS: std::ops::RangeInclusive<u32> = 1..=12;
/// The click: a short decaying sine, higher on the first beat of the bar.
const CLICK_SECONDS: f32 = 0.04;
const CLICK_DECAY: f32 = 150.0;
const CLICK_HZ: (f32, f32) = (1600.0, 1000.0);
/// One beat of `LevelShared::metro_at`'s low 24 bits; the beat of the bar is in the high 8.
const SWING_UNIT: f32 = (1 << 22) as f32;

/// The latest input samples, a circular buffer the tuner reads while it is on.
#[derive(Debug)]
struct TunerRing {
    samples: Vec<f32>,
    next: usize,
}

impl Default for TunerRing {
    fn default() -> Self {
        Self {
            samples: vec![0.0; STRUM_SAMPLES],
            next: 0,
        }
    }
}

/// Between the window and the audio thread: the Input calibration and the Output one, and the
/// tuner (its switch, and a copy of the input for it to read).
#[derive(Debug, Default)]
pub struct LevelShared {
    input: Slot,
    output: Slot,
    tuner_on: AtomicBool,
    tuner_rate: AtomicU32,
    tuner_ring: Mutex<TunerRing>,
    metro_on: AtomicBool,
    metro_bpm: AtomicU32,
    metro_beats: AtomicU32,
    /// The click's level, in percent.
    metro_volume: AtomicU32,
    /// Where the click is, for the window: see [`Self::metronome_at`].
    metro_at: AtomicU32,
    /// The output was held down since the window last looked.
    held: AtomicBool,
    /// Each delay's input peak since the window last looked, as `f32` bits.
    delay_peaks: [AtomicU32; DELAYS],
}

impl LevelShared {
    /// The loudest delay `copy`'s input has been since the last call.
    pub fn take_delay_peak(&self, copy: usize) -> f32 {
        self.delay_peaks
            .get(copy)
            .map_or(0.0, |p| f32::from_bits(p.swap(0, Ordering::Relaxed)))
    }

    /// Ask the audio thread to listen to the guitar for [`amp_core::CALIBRATION_SECONDS`].
    pub fn start_calibration(&self) {
        self.input.start();
    }

    pub fn state(&self) -> CalibrationState {
        self.input.state()
    }

    /// Ask the audio thread to listen to the output for [`amp_core::CALIBRATION_SECONDS`].
    pub fn start_output_calibration(&self) {
        self.output.start();
    }

    pub fn output_state(&self) -> CalibrationState {
        self.output.state()
    }

    /// Turn the tuner on or off. While it is on the host mutes its output (see
    /// [`Self::tuner_on`]) and the audio thread keeps the latest input for [`Self::tuner_input`].
    pub fn set_tuner(&self, on: bool) {
        self.tuner_on.store(on, Ordering::Release);
    }

    pub fn tuner_on(&self) -> bool {
        self.tuner_on.load(Ordering::Acquire)
    }

    /// The latest [`STRUM_SAMPLES`] of the input, oldest first, and their sample rate. Window
    /// thread only: it may wait for the audio thread's short copy.
    pub fn tuner_input(&self, out: &mut Vec<f32>) -> f32 {
        let ring = self.tuner_ring.lock().unwrap_or_else(|e| e.into_inner());
        out.clear();
        out.extend_from_slice(&ring.samples[ring.next..]);
        out.extend_from_slice(&ring.samples[..ring.next]);
        f32::from_bits(self.tuner_rate.load(Ordering::Relaxed))
    }

    /// Start or stop the metronome: a click mixed into the output, after the amp.
    pub fn set_metronome(&self, on: bool, bpm: u32, beats: u32, volume: u32) {
        self.metro_bpm.store(bpm, Ordering::Relaxed);
        self.metro_beats.store(beats, Ordering::Relaxed);
        self.metro_volume.store(volume, Ordering::Relaxed);
        self.metro_on.store(on, Ordering::Release);
    }

    pub fn metronome_on(&self) -> bool {
        self.metro_on.load(Ordering::Acquire)
    }

    /// The beat of the bar now sounding (from 0) and the pendulum's place in its two-beat swing,
    /// `0.0..2.0`, a click at each whole number. As of the last block that went out.
    pub fn metronome_at(&self) -> (u32, f32) {
        let at = self.metro_at.load(Ordering::Relaxed);
        (at >> 24, (at & 0xff_ffff) as f32 / SWING_UNIT)
    }

    /// Whether the output protection has held the output down since the last call.
    pub fn take_held(&self) -> bool {
        self.held.swap(false, Ordering::Relaxed)
    }

    /// A finished calibration's result, once; then back to idle. The Input's first.
    pub fn take_calibration(&self) -> Option<Calibration> {
        if let Some(r) = self.input.take() {
            return Some(r.map_or(Calibration::Silent, Calibration::InputDb));
        }
        self.output
            .take()
            .map(|r| r.map_or(Calibration::Silent, Calibration::OutputChangeDb))
    }
}

/// The audio thread's side. Real-time safe.
#[derive(Debug)]
pub struct LevelStage {
    sample_rate: f32,
    /// The tuner's mute: 1 is open, 0 is muted, moving over [`MUTE_FADE`] seconds.
    mute_gain: f32,
    input: InputCalibrator,
    output: OutputCalibrator,
    guard: OutputGuard,
    /// The raw guitar's peak in the current block.
    guitar_peak: f32,
    /// How far the current beat is, `0.0..1.0`, which one of the bar it is, and whether the
    /// pendulum is on its way back. A phase, so a new tempo carries on from the same place.
    click_phase: f64,
    click_beat: u32,
    click_back: bool,
    /// Samples since the last click started.
    click_age: usize,
    click_hz: f32,
    click_running: bool,
}

impl LevelStage {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate,
            mute_gain: 1.0,
            input: InputCalibrator::default(),
            output: OutputCalibrator::default(),
            guard: OutputGuard::new(sample_rate),
            guitar_peak: 0.0,
            click_phase: 0.0,
            click_beat: 0,
            click_back: false,
            click_age: usize::MAX,
            click_hz: CLICK_HZ.0,
            click_running: false,
        }
    }

    /// Forget what was played, as when the host restarts playback.
    pub fn reset(&mut self) {
        self.guard.reset();
    }

    /// Call with the raw guitar block, before the Input gain and the amp.
    pub fn before(&mut self, raw: &[f32], shared: &LevelShared) {
        self.guitar_peak = raw.iter().fold(0.0, |m, v| m.max(v.abs()));
        if shared.tuner_on() {
            shared
                .tuner_rate
                .store(self.sample_rate.to_bits(), Ordering::Relaxed);
            // A block the window is reading is dropped: the tuner reads a few times a second.
            if let Ok(mut ring) = shared.tuner_ring.try_lock() {
                let len = ring.samples.len();
                for &x in raw {
                    let at = ring.next;
                    ring.samples[at] = x;
                    ring.next = (at + 1) % len;
                }
            }
        }
        if shared.input.request.swap(false, Ordering::Acquire) {
            self.input.start(self.sample_rate);
        }
        if self.input.is_running() {
            let result = self.input.feed(raw);
            shared.input.publish(self.input.progress(), result);
        }
    }

    /// Call after [`Self::after`], so a calibration hears the level the protection hides. `on`
    /// false only stops a fault of `rig`, which is then reset. It also passes on the delays' meters.
    pub fn protect(
        &mut self,
        shared: &LevelShared,
        rig: &mut Rig,
        on: bool,
        left: &mut [f32],
        right: Option<&mut [f32]>,
    ) {
        for (meter, peak) in shared.delay_peaks.iter().zip(&mut rig.delay_peaks) {
            // Bits of non-negative floats sort as the floats do.
            meter.fetch_max(std::mem::take(peak).to_bits(), Ordering::Relaxed);
        }
        let done = self.guard.process(self.guitar_peak, on, left, right);
        if done.fault {
            rig.reset();
        }
        if done.held {
            shared.held.store(true, Ordering::Relaxed);
        }
    }

    /// Call with the block that goes out, last: fades it to silence while the tuner is on and
    /// back when it is off. `right` is the second channel, when there is one.
    pub fn mute(&mut self, shared: &LevelShared, left: &mut [f32], mut right: Option<&mut [f32]>) {
        let target = if shared.tuner_on() { 0.0 } else { 1.0 };
        if self.mute_gain == target {
            return;
        }
        let step = 1.0 / (MUTE_FADE * self.sample_rate).max(1.0);
        for (i, l) in left.iter_mut().enumerate() {
            self.mute_gain = if target > self.mute_gain {
                (self.mute_gain + step).min(target)
            } else {
                (self.mute_gain - step).max(target)
            };
            *l *= self.mute_gain;
            if let Some(r) = right.as_deref_mut().and_then(|r| r.get_mut(i)) {
                *r *= self.mute_gain;
            }
        }
    }

    /// Call with the block that goes out, after [`Self::mute`]: adds the metronome's click to
    /// both channels. The tuner's mute does not silence it.
    pub fn click(&mut self, shared: &LevelShared, left: &mut [f32], mut right: Option<&mut [f32]>) {
        let on = shared.metronome_on();
        let len = (CLICK_SECONDS * self.sample_rate) as usize;
        if !on {
            self.click_running = false;
            if self.click_age >= len {
                return;
            }
        }
        let bpm = shared.metro_bpm.load(Ordering::Relaxed);
        let bpm = bpm.clamp(*METRO_BPM.start(), *METRO_BPM.end());
        let beats = shared.metro_beats.load(Ordering::Relaxed);
        let beats = beats.clamp(*METRO_BEATS.start(), *METRO_BEATS.end());
        let gain = shared.metro_volume.load(Ordering::Relaxed).min(100) as f32 / 100.0 * 0.5;
        let step = f64::from(bpm) / 60.0 / f64::from(self.sample_rate);
        if on && !self.click_running {
            // Starting: the first click is now, on the first beat.
            self.click_running = true;
            self.click_phase = 1.0;
            self.click_beat = beats;
            self.click_back = true;
        }
        for (i, l) in left.iter_mut().enumerate() {
            if on {
                if self.click_phase >= 1.0 {
                    self.click_phase -= 1.0;
                    // Past the end also when the bar has just been made shorter.
                    self.click_beat += 1;
                    if self.click_beat >= beats {
                        self.click_beat = 0;
                    }
                    self.click_back = !self.click_back;
                    self.click_hz = if self.click_beat == 0 {
                        CLICK_HZ.0
                    } else {
                        CLICK_HZ.1
                    };
                    self.click_age = 0;
                }
                self.click_phase += step;
            }
            if self.click_age < len {
                let t = self.click_age as f32 / self.sample_rate;
                let s = (std::f32::consts::TAU * self.click_hz * t).cos()
                    * (-CLICK_DECAY * t).exp()
                    * gain;
                self.click_age += 1;
                *l += s;
                if let Some(r) = right.as_deref_mut().and_then(|r| r.get_mut(i)) {
                    *r += s;
                }
            }
        }
        if on {
            let swing = self.click_phase.min(0.999) as f32 + f32::from(u8::from(self.click_back));
            let at = self.click_beat << 24 | (swing * SWING_UNIT) as u32;
            shared.metro_at.store(at, Ordering::Relaxed);
        }
    }

    /// Call with the block that goes out, after the amp and the cabinet.
    pub fn after(&mut self, out: &[f32], shared: &LevelShared) {
        if shared.output.request.swap(false, Ordering::Acquire) {
            self.output.start(self.sample_rate);
        }
        if self.output.is_running() {
            let result = self.output.feed(out);
            shared.output.publish(self.output.progress(), result);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tuner_mute_fades_without_a_step() {
        let shared = LevelShared::default();
        let mut stage = LevelStage::new(48_000.0);
        shared.set_tuner(true);
        let mut block = [1.0f32; 480];
        stage.mute(&shared, &mut block, None);
        assert!(block.windows(2).all(|w| w[0] - w[1] < 0.01));
        let mut next = [1.0f32; 480];
        stage.mute(&shared, &mut next, None);
        assert!(next[479] == 0.0 && next[0] > 0.0);
        shared.set_tuner(false);
        let mut back = [1.0f32; 960];
        stage.mute(&shared, &mut back, None);
        assert!(back[0] < 0.01 && back[959] == 1.0);
    }

    #[test]
    fn metronome_clicks_on_the_beat_and_stops() {
        let shared = LevelShared::default();
        let mut stage = LevelStage::new(48_000.0);
        let mut off = [0.0f32; 480];
        stage.click(&shared, &mut off, None);
        assert!(off.iter().all(|&v| v == 0.0));
        shared.set_metronome(true, 120, 4, 100);
        let (mut l, mut r) = (vec![0.0f32; 48_000], vec![0.0f32; 48_000]);
        stage.click(&shared, &mut l, Some(&mut r));
        // 120 bpm at 48 kHz: a click every 24 000 samples (give or take one), silence between.
        assert!(l[0] > 0.4 && l[23_999..=24_001].iter().any(|&v| v > 0.4));
        assert!(l[12_000].abs() < 1e-6);
        assert_eq!(l, r);
        shared.set_metronome(false, 120, 4, 100);
        let mut after = vec![0.0f32; 4_800];
        stage.click(&shared, &mut after, None);
        assert!(after[4_000..].iter().all(|&v| v == 0.0));
    }

    #[test]
    fn metronome_tells_the_window_where_the_beat_is() {
        let shared = LevelShared::default();
        let mut stage = LevelStage::new(48_000.0);
        let mut run = |beats, samples| {
            shared.set_metronome(true, 120, beats, 0);
            stage.click(&shared, &mut vec![0.0; samples], None);
            shared.metronome_at()
        };
        let near = |(beat, swing): (u32, f32), b, s: f32| beat == b && (swing - s).abs() < 1e-3;
        assert!(near(run(3, 12_000), 0, 0.5));
        assert!(near(run(3, 24_000), 1, 1.5));
        assert!(near(run(3, 24_000), 2, 0.5));
        // A new bar, while the pendulum swings on by twos.
        assert!(near(run(3, 24_000), 0, 1.5));
        // A shorter bar starts again at once instead of counting past its end.
        assert!(near(run(3, 48_000), 2, 1.5));
        assert!(near(run(2, 24_000), 0, 0.5));
    }

    #[test]
    fn tuner_keeps_the_latest_input_only_while_on() {
        let shared = LevelShared::default();
        let mut stage = LevelStage::new(48_000.0);
        let mut got = Vec::new();
        stage.before(&[1.0; 100], &shared);
        shared.tuner_input(&mut got);
        assert!(got.iter().all(|&x| x == 0.0));
        shared.set_tuner(true);
        let ramp: Vec<f32> = (0..STRUM_SAMPLES + 10).map(|i| i as f32).collect();
        for block in ramp.chunks(100) {
            stage.before(block, &shared);
        }
        let rate = shared.tuner_input(&mut got);
        assert_eq!(rate, 48_000.0);
        assert_eq!(got.len(), STRUM_SAMPLES);
        assert_eq!(got.last().copied(), Some((STRUM_SAMPLES + 9) as f32));
        assert_eq!(got.first().copied(), Some(10.0));
    }

    #[test]
    fn calibration_round_trip() {
        let shared = LevelShared::default();
        let mut stage = LevelStage::new(1_000.0);
        assert_eq!(shared.state(), CalibrationState::Idle);
        shared.start_calibration();
        assert!(matches!(shared.state(), CalibrationState::Listening(_)));
        let block = [0.5f32; 100];
        for _ in 0..(amp_core::CALIBRATION_SECONDS as usize * 10) {
            stage.before(&block, &shared);
        }
        assert_eq!(shared.state(), CalibrationState::Finished);
        let Some(Calibration::InputDb(db)) = shared.take_calibration() else {
            panic!("no result");
        };
        assert!((db - 6.02).abs() < 0.05, "{db}");
        assert_eq!(shared.take_calibration(), None);
        assert_eq!(shared.state(), CalibrationState::Idle);
    }

    #[test]
    fn output_calibration_round_trip() {
        let shared = LevelShared::default();
        let mut stage = LevelStage::new(48_000.0);
        shared.start_output_calibration();
        assert!(matches!(
            shared.output_state(),
            CalibrationState::Listening(_)
        ));
        assert_eq!(shared.state(), CalibrationState::Idle);
        let block: Vec<f32> = (0..480)
            .map(|i| (std::f32::consts::TAU * 1_000.0 * i as f32 / 48_000.0).sin())
            .collect();
        for _ in 0..(amp_core::CALIBRATION_SECONDS as usize * 100) {
            stage.after(&block, &shared);
        }
        let Some(Calibration::OutputChangeDb(db)) = shared.take_calibration() else {
            panic!("no result");
        };
        assert!(
            (db as f64 - (amp_core::OUTPUT_TARGET_LUFS + 3.01)).abs() < 0.1,
            "{db}"
        );
        assert_eq!(shared.take_calibration(), None);
    }

    /// A broken block is muted and the rig restarts clean; the lamp tells of a loud one.
    #[test]
    fn protection_resets_a_broken_rig_and_lights_the_lamp() {
        let shared = LevelShared::default();
        let mut stage = LevelStage::new(48_000.0);
        let mut rig = Rig::new(48_000.0);
        let grid = amp_ui::Grid::default();
        let mut run = |x: f32, shared: &LevelShared| {
            let mut block = [x; 64];
            stage.before(&block, shared);
            rig.process(&grid, &mut block, None);
            stage.protect(shared, &mut rig, true, &mut block, None);
            block
        };
        assert_eq!(run(f32::NAN, &shared), [0.0; 64]);
        let mut heard = 0.0f32;
        for k in 0..200 {
            let block = run(if k % 2 == 0 { 0.1 } else { -0.1 }, &shared);
            assert!(block.iter().all(|v| v.is_finite()));
            heard = block.iter().fold(heard, |m, v| m.max(v.abs()));
        }
        assert!(heard > 0.001, "{heard}");
        shared.take_held();
        stage.protect(&shared, &mut rig, true, &mut [2.0; 64], None);
        assert!(shared.take_held() && !shared.take_held());
    }

    /// The meter hears what reaches its delay, also while that is off, and each look starts over.
    #[test]
    fn a_delays_meter_shows_the_peak_at_its_input() {
        use amp_ui::{BlockId, BlockKind, Grid};
        let shared = LevelShared::default();
        let mut stage = LevelStage::new(48_000.0);
        let mut rig = Rig::new(48_000.0);
        let mut grid = Grid::default();
        for col in 0..3 {
            assert!(grid.remove(0, col));
        }
        assert!(grid.place(BlockId::new(BlockKind::Delay, 1), 0, 1));
        for k in 0..200 {
            let mut block = [if k == 100 { -0.5 } else { 0.1 }; 64];
            rig.process(&grid, &mut block, None);
            stage.protect(&shared, &mut rig, true, &mut block, None);
        }
        let peak = shared.take_delay_peak(1);
        assert!((peak - 0.5).abs() < 0.05, "{peak}");
        assert_eq!([0, 1, 9].map(|i| shared.take_delay_peak(i)), [0.0; 3]);
    }
}
