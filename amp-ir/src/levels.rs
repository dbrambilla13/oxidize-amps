//! Automatic Input and Output levels for the plugin and the app: the window asks for a
//! calibration and reads the result; the audio thread listens.
//!
//! The hand-over is atomics only, so the audio thread never waits.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering};

use amp_core::tuner::STRUM_SAMPLES;
use amp_core::{Calibration, InputCalibrator, OutputCalibrator, OutputGuard};

use crate::Rig;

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
    /// The output was held down since the window last looked.
    held: AtomicBool,
}

impl LevelShared {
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
    /// false only stops a fault of `rig`, which is then reset.
    pub fn protect(
        &mut self,
        shared: &LevelShared,
        rig: &mut Rig,
        on: bool,
        left: &mut [f32],
        right: Option<&mut [f32]>,
    ) {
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
}
