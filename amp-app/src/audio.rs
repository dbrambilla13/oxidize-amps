//! The app's audio engine: one input stream and one output stream (CoreAudio on a Mac), joined
//! by a lock-free ring buffer.
//!
//! The input callback takes the guitar's channel out of however many the input device has and
//! pushes it into the ring. The output callback pulls it, runs the amp and the cabinet, and
//! writes the result on the chosen output channel pair; the other outputs get silence. Each
//! device is opened with its own channel count, so any interface works whatever its number of
//! inputs and outputs. Nothing in the callbacks allocates, locks (only `try_lock`) or blocks.

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Instant;

use amp_ir::{CAB_STAGES, CabShared, LevelShared, LevelStage, NAMS, NamShared, Rig, RigControls};
use amp_ui::Grid;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{
    BufferSize, Device, FromSample, Sample, SampleFormat, SizedSample, StreamConfig,
    SupportedStreamConfigRange,
};

use crate::settings::Audio;

/// Sample rates offered when a device supports them.
pub const RATES: [u32; 4] = [44_100, 48_000, 88_200, 96_000];

/// The longest block the output callback processes at once; longer callbacks are split.
const BLOCK: usize = 1024;

#[derive(Debug, Clone, PartialEq)]
pub struct DeviceInfo {
    pub name: String,
    pub channels: u16,
    pub rates: Vec<u32>,
}

fn describe(name: String, configs: Vec<SupportedStreamConfigRange>) -> DeviceInfo {
    let channels = configs.iter().map(|c| c.channels()).max().unwrap_or(0);
    let rates = RATES
        .iter()
        .copied()
        .filter(|&r| {
            configs
                .iter()
                .any(|c| (c.min_sample_rate()..=c.max_sample_rate()).contains(&r))
        })
        .collect();
    DeviceInfo {
        name,
        channels,
        rates,
    }
}

pub fn inputs() -> Vec<DeviceInfo> {
    let host = cpal::default_host();
    host.input_devices()
        .into_iter()
        .flatten()
        .filter_map(|d| {
            let name = device_name(&d)?;
            let configs: Vec<_> = d.supported_input_configs().ok()?.collect();
            (!configs.is_empty()).then(|| describe(name, configs))
        })
        .collect()
}

pub fn outputs() -> Vec<DeviceInfo> {
    let host = cpal::default_host();
    host.output_devices()
        .into_iter()
        .flatten()
        .filter_map(|d| {
            let name = device_name(&d)?;
            let configs: Vec<_> = d.supported_output_configs().ok()?.collect();
            (!configs.is_empty()).then(|| describe(name, configs))
        })
        .collect()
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
    in_peak: AtomicU32,
    /// Left and right.
    out_peak: [AtomicU32; 2],
    /// Blocks the output had to fill with silence because the input was late.
    pub dropouts: AtomicU32,
    /// The highest CPU load since the window last looked, as `f32` bits: the output callback's
    /// time over the time its buffer lasts (1.0 is the whole budget).
    load: AtomicU32,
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

    fn report(&self, err: impl std::fmt::Display) {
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

pub struct Engine {
    _input: cpal::Stream,
    _output: cpal::Stream,
    pub running: Running,
}

/// The name settings save a device by.
fn device_name(d: &Device) -> Option<String> {
    d.description().ok().map(|desc| desc.name().to_string())
}

fn find(devices: impl Iterator<Item = Device>, name: &Option<String>) -> Option<Device> {
    let name = name.as_ref()?;
    devices
        .into_iter()
        .find(|d| device_name(d).is_some_and(|n| n == *name))
}

/// The config with the most channels at `rate`, preferring `f32` samples.
fn pick(
    configs: impl Iterator<Item = SupportedStreamConfigRange>,
    rate: u32,
) -> Option<SupportedStreamConfigRange> {
    configs
        .filter(|c| (c.min_sample_rate()..=c.max_sample_rate()).contains(&rate))
        .max_by_key(|c| (c.channels(), c.sample_format() == SampleFormat::F32))
}

impl Engine {
    pub fn start(audio: &Audio, shared: Arc<Shared>) -> Result<Engine, String> {
        let host = cpal::default_host();
        let input = find(
            host.input_devices().map_err(|e| e.to_string())?,
            &audio.input,
        )
        .or_else(|| host.default_input_device())
        .ok_or("No audio input device")?;
        let output = find(
            host.output_devices().map_err(|e| e.to_string())?,
            &audio.output,
        )
        .or_else(|| host.default_output_device())
        .ok_or("No audio output device")?;
        let input_name = device_name(&input).unwrap_or_default();
        let output_name = device_name(&output).unwrap_or_default();

        let rate = match audio.sample_rate {
            Some(r) => r,
            None => input
                .default_input_config()
                .map_err(|e| format!("{input_name}: {e}"))?
                .sample_rate(),
        };
        let in_cfg = pick(
            input
                .supported_input_configs()
                .map_err(|e| format!("{input_name}: {e}"))?,
            rate,
        )
        .ok_or_else(|| format!("{input_name} does not record at {rate} Hz"))?;
        let out_cfg = pick(
            output
                .supported_output_configs()
                .map_err(|e| format!("{output_name}: {e}"))?,
            rate,
        )
        .ok_or_else(|| format!("{output_name} does not play at {rate} Hz"))?;
        let in_channels = in_cfg.channels();
        let out_channels = out_cfg.channels();
        if audio.input_channel >= in_channels as usize {
            return Err(format!(
                "{input_name} has {in_channels} inputs: input {} does not exist",
                audio.input_channel + 1
            ));
        }
        if audio.output_channel >= out_channels as usize {
            return Err(format!(
                "{output_name} has {out_channels} outputs: output {} does not exist",
                audio.output_channel + 1
            ));
        }

        let buffer = audio.buffer.max(16);
        let prime = buffer as usize;
        for cab in &shared.cabs {
            cab.sample_rate.store(rate, Ordering::Relaxed);
        }
        for nam in &shared.nams {
            nam.sample_rate.store(rate, Ordering::Relaxed);
        }
        let live = *shared.controls.lock().unwrap_or_else(|e| e.into_inner());

        // Fresh state for each attempt: a fixed buffer size first, then the device's own.
        let states = || {
            // The ring holds the guitar's channel for a few buffers; beyond that (two devices
            // drifting apart) the output skips ahead.
            let (producer, consumer) = rtrb::RingBuffer::new(8 * prime + 4 * BLOCK);
            let mut rig = Rig::new(rate as f32);
            rig.set_controls(&live.rig);
            rig.reset();
            let input = InputState {
                producer,
                channels: in_channels as usize,
                channel: audio.input_channel,
                shared: shared.clone(),
            };
            let output = OutputState {
                rig,
                grid: live.grid,
                levels: LevelStage::new(rate as f32),
                consumer,
                mono: vec![0.0; BLOCK],
                right: vec![0.0; BLOCK],
                prime,
                priming: true,
                channels: out_channels as usize,
                first: audio.output_channel,
                frame_seconds: 1.0 / rate as f32,
                shared: shared.clone(),
            };
            (input, output)
        };
        let attempt = |size: BufferSize| {
            let config = |channels| StreamConfig {
                channels,
                sample_rate: rate,
                buffer_size: size,
            };
            let (in_state, out_state) = states();
            let i = build_input(
                &input,
                config(in_channels),
                in_cfg.sample_format(),
                in_state,
            )?;
            let o = build_output(
                &output,
                config(out_channels),
                out_cfg.sample_format(),
                out_state,
            )?;
            Ok::<_, String>((i, o))
        };
        let (fixed, (in_stream, out_stream)) = match attempt(BufferSize::Fixed(buffer)) {
            Ok(streams) => (true, streams),
            Err(_) => (false, attempt(BufferSize::Default)?),
        };
        out_stream
            .play()
            .map_err(|e| format!("{output_name}: {e}"))?;
        in_stream.play().map_err(|e| format!("{input_name}: {e}"))?;

        let latency_ms = 1000.0 * (3 * prime) as f32 / rate as f32;
        Ok(Engine {
            _input: in_stream,
            _output: out_stream,
            running: Running {
                input: input_name,
                output: output_name,
                input_channels: in_channels,
                output_channels: out_channels,
                sample_rate: rate,
                buffer: fixed.then_some(buffer),
                latency_ms,
            },
        })
    }
}

/// State moved into the input callback.
struct InputState {
    producer: rtrb::Producer<f32>,
    channels: usize,
    channel: usize,
    shared: Arc<Shared>,
}

struct OutputState {
    /// Every block, run the way the grid draws them.
    rig: Rig,
    grid: Grid,
    levels: LevelStage,
    consumer: rtrb::Consumer<f32>,
    /// The guitar, then the left side.
    mono: Vec<f32>,
    /// The right side, after the reverb.
    right: Vec<f32>,
    /// Samples the ring must hold before the output starts (again) after running dry.
    prime: usize,
    priming: bool,
    channels: usize,
    first: usize,
    /// How long one frame lasts, for the CPU load.
    frame_seconds: f32,
    shared: Arc<Shared>,
}

impl InputState {
    fn process<T>(&mut self, data: &[T])
    where
        T: Sample,
        f32: FromSample<T>,
    {
        let mut peak = 0.0f32;
        for frame in data.chunks_exact(self.channels) {
            let v = f32::from_sample(frame[self.channel]);
            peak = peak.max(v.abs());
            // A full ring means the output stopped: drop the sample.
            let _ = self.producer.push(v);
        }
        self.shared
            .in_peak
            .fetch_max(peak.to_bits(), Ordering::Relaxed);
    }
}

impl OutputState {
    fn process<T>(&mut self, data: &mut [T])
    where
        T: SizedSample + FromSample<f32>,
    {
        let start = Instant::now();
        flush_denormals();
        self.run(data);
        let budget = (data.len() / self.channels.max(1)) as f32 * self.frame_seconds;
        if budget > 0.0 {
            let load = start.elapsed().as_secs_f32() / budget;
            self.shared
                .load
                .fetch_max(load.to_bits(), Ordering::Relaxed);
        }
    }

    fn run<T>(&mut self, data: &mut [T])
    where
        T: SizedSample + FromSample<f32>,
    {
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

        let frames = data.len() / self.channels;
        if self.priming {
            if self.consumer.slots() >= self.prime {
                self.priming = false;
            } else {
                data.fill(T::EQUILIBRIUM);
                return;
            }
        }
        // Two devices on separate clocks drift: keep the ring near one buffer.
        let excess = self
            .consumer
            .slots()
            .saturating_sub(4 * self.prime + frames);
        if excess > 0
            && let Ok(chunk) = self.consumer.read_chunk(excess)
        {
            chunk.commit_all();
        }

        let mut peaks = [0.0f32; 2];
        let mut done = 0;
        while done < frames {
            let n = (frames - done).min(BLOCK);
            let mono = &mut self.mono[..n];
            let got = n.min(self.consumer.slots());
            if let Ok(chunk) = self.consumer.read_chunk(got) {
                let (a, b) = chunk.as_slices();
                mono[..a.len()].copy_from_slice(a);
                mono[a.len()..got].copy_from_slice(b);
                chunk.commit_all();
            }
            if got < n {
                mono[got..].fill(0.0);
                self.priming = true;
                self.shared.dropouts.fetch_add(1, Ordering::Relaxed);
            }
            self.levels.before(mono, &self.shared.levels);
            let right = &mut self.right[..n];
            // With no output after the chosen one, it hears both sides.
            if self.first + 1 < self.channels {
                self.rig.process(&self.grid, mono, Some(right));
            } else {
                self.rig.process(&self.grid, mono, None);
                right.copy_from_slice(mono);
            }
            self.levels.after(mono, &self.shared.levels);
            self.levels
                .protect(&self.shared.levels, &mut self.rig, true, mono, Some(right));
            self.levels.mute(&self.shared.levels, mono, Some(right));
            self.levels.click(&self.shared.levels, mono, Some(right));
            let out = &mut data[done * self.channels..(done + n) * self.channels];
            for ((frame, &l), &r) in out
                .chunks_exact_mut(self.channels)
                .zip(mono.iter())
                .zip(right.iter())
            {
                peaks = [peaks[0].max(l.abs()), peaks[1].max(r.abs())];
                for (k, s) in frame.iter_mut().enumerate() {
                    *s = if k == self.first {
                        T::from_sample(l)
                    } else if k == self.first + 1 {
                        T::from_sample(r)
                    } else {
                        T::EQUILIBRIUM
                    };
                }
            }
            done += n;
        }
        // Frames left over when the length is not a multiple of the channel count.
        data[frames * self.channels..].fill(T::EQUILIBRIUM);
        for (shared, peak) in self.shared.out_peak.iter().zip(peaks) {
            shared.fetch_max(peak.to_bits(), Ordering::Relaxed);
        }
    }
}

/// Round denormals to zero on the calling thread, as the plugin does during `process`: decaying
/// tails end in them, and many processors then slow down several times over. The thread belongs
/// to the audio callback, so the mode is not put back.
fn flush_denormals() {
    #[cfg(target_arch = "x86_64")]
    // SAFETY: reads and writes only MXCSR, through a live local; FTZ and DAZ change how denormals
    // round and nothing else, and every x86-64 processor has both.
    unsafe {
        let mut mxcsr = 0u32;
        std::arch::asm!("stmxcsr [{}]", in(reg) &mut mxcsr, options(nostack, preserves_flags));
        mxcsr |= 0x8040;
        std::arch::asm!("ldmxcsr [{}]", in(reg) &mxcsr, options(nostack, preserves_flags, readonly));
    }
    #[cfg(target_arch = "aarch64")]
    // SAFETY: reads and writes only FPCR; its FZ bit changes how denormals round, nothing else.
    unsafe {
        let mut fpcr: u64;
        std::arch::asm!("mrs {}, fpcr", out(reg) fpcr, options(nomem, nostack, preserves_flags));
        fpcr |= 1 << 24;
        std::arch::asm!("msr fpcr, {}", in(reg) fpcr, options(nomem, nostack, preserves_flags));
    }
}

fn build_input(
    device: &Device,
    config: StreamConfig,
    format: SampleFormat,
    mut state: InputState,
) -> Result<cpal::Stream, String> {
    let shared = state.shared.clone();
    let on_error = move |e: cpal::Error| shared.report(e);
    macro_rules! build {
        ($t:ty) => {
            device.build_input_stream(
                config,
                move |data: &[$t], _: &cpal::InputCallbackInfo| state.process(data),
                on_error,
                None,
            )
        };
    }
    match format {
        SampleFormat::F32 => build!(f32),
        SampleFormat::I16 => build!(i16),
        SampleFormat::I32 => build!(i32),
        other => return Err(format!("unsupported input sample format {other}")),
    }
    .map_err(|e| e.to_string())
}

fn build_output(
    device: &Device,
    config: StreamConfig,
    format: SampleFormat,
    mut state: OutputState,
) -> Result<cpal::Stream, String> {
    let shared = state.shared.clone();
    let on_error = move |e: cpal::Error| shared.report(e);
    macro_rules! build {
        ($t:ty) => {
            device.build_output_stream(
                config,
                move |data: &mut [$t], _: &cpal::OutputCallbackInfo| state.process(data),
                on_error,
                None,
            )
        };
    }
    match format {
        SampleFormat::F32 => build!(f32),
        SampleFormat::I16 => build!(i16),
        SampleFormat::I32 => build!(i32),
        other => return Err(format!("unsupported output sample format {other}")),
    }
    .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    fn denormals_flush_to_zero() {
        use std::hint::black_box;
        // On a thread of its own: the mode stays on.
        std::thread::spawn(|| {
            let half = || black_box(f32::MIN_POSITIVE) * black_box(0.5);
            assert!(half() > 0.0);
            flush_denormals();
            assert_eq!(half(), 0.0);
        })
        .join()
        .unwrap();
    }

    /// The guitar's channel, and only it, reaches the chosen output pair; other outputs stay
    /// silent, and the output waits for the ring to prime.
    #[test]
    fn routes_one_input_channel_to_one_output_pair() {
        let shared = Arc::new(Shared::new(Live {
            rig: RigControls {
                cabs_on: [false; CAB_STAGES],
                ..RigControls::default()
            },
            grid: Grid::default(),
        }));
        let (producer, consumer) = rtrb::RingBuffer::new(8192);
        let mut input = InputState {
            producer,
            channels: 3,
            channel: 2,
            shared: shared.clone(),
        };
        let mut output = OutputState {
            rig: Rig::new(48_000.0),
            grid: Grid::default(),
            levels: LevelStage::new(48_000.0),
            consumer,
            mono: vec![0.0; BLOCK],
            right: vec![0.0; BLOCK],
            prime: 64,
            priming: true,
            channels: 4,
            first: 2,
            frame_seconds: 1.0 / 48_000.0,
            shared: shared.clone(),
        };

        // Loud on inputs 1 and 2, silence on input 3 (the guitar's): the amp stays quiet.
        let frames = 256;
        let loud: Vec<f32> = (0..frames)
            .flat_map(|i| {
                let v = (i as f32 * 0.3).sin() * 0.5;
                [v, -v, 0.0]
            })
            .collect();
        let mut out = vec![1.0f32; 64 * 4];
        output.process(&mut out);
        assert!(out.iter().all(|&s| s == 0.0), "silent while priming");
        input.process(&loud);
        let mut out = vec![1.0f32; frames * 4];
        output.process(&mut out);
        assert!(out.iter().all(|s| s.abs() < 1e-3), "other inputs leak");

        // A tone on input 3 comes out on outputs 3 and 4, identical, and nowhere else.
        let tone: Vec<f32> = (0..4096)
            .flat_map(|i| [0.0, 0.0, (i as f32 * 0.05).sin() * 0.3])
            .collect();
        input.process(&tone);
        let mut out = vec![0.0f32; 2048 * 4];
        output.process(&mut out);
        let mut energy = 0.0;
        for frame in out.as_chunks::<4>().0 {
            assert_eq!(frame[0], 0.0);
            assert_eq!(frame[1], 0.0);
            assert_eq!(frame[2], frame[3]);
            energy += frame[2] * frame[2];
        }
        assert!(energy > 1.0, "the guitar does not come through: {energy}");
        let (in_peak, out_peak) = shared.take_peaks();
        assert!(in_peak > 0.29 && in_peak <= 0.3, "{in_peak}");
        assert!(out_peak[0] > 0.0);
        assert_eq!(
            out_peak[0], out_peak[1],
            "a mono chain, equal on both sides"
        );
        assert_eq!(shared.dropouts.load(Ordering::Relaxed), 0);
        assert_eq!(shared.take_peaks(), (0.0, [0.0; 2]), "reset after reading");
        let load = shared.take_load();
        assert!(load > 0.0 && load.is_finite(), "{load}");
        assert_eq!(shared.take_load(), 0.0, "reset after reading");

        // A stereo reverb: each side has its own peak, unless only one output is left for both.
        for (first, alike) in [(2, false), (3, true)] {
            output.first = first;
            {
                let mut live = shared.controls.lock().unwrap();
                live.grid = Grid::decode("g1;3;io;-,r0,-").unwrap();
                live.rig.reverbs[0].on = true;
            }
            for _ in 0..4 {
                input.process(&tone);
                output.process(&mut [0.0f32; 4096 * 4]);
            }
            let (_, [l, r]) = shared.take_peaks();
            assert!(l > 0.0 && r > 0.0);
            assert_eq!(l == r, alike, "{l} {r}");
        }
    }
}
