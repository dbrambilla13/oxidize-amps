//! The overdrive as a block of its own: it can sit anywhere in the chain, so it carries its own
//! oversampling and knob smoothing instead of sharing the amp's.

use crate::amp::FULL_SCALE_VOLTS;
use crate::compressor::{Compressor, CompressorValues};
use crate::overdrive::{Overdrive, OverdriveControls, OverdriveKind};
use crate::oversample::{Factor, Oversampler};
use crate::smooth::Smoothed;

const SMOOTHING_MS: f32 = 20.0;
const MAX_CHUNK: usize = 256;
/// The pedal's filters are retuned every this many oversampled samples.
const KNOB_UPDATE_EVERY: u32 = 16;

pub struct Pedal {
    sample_rate: f32,
    oversampler: Oversampler,
    overdrive: Overdrive,
    compressor: Compressor,
    /// Drive, Tone, Bass and Level.
    knobs: [Smoothed; 4],
    /// 0 bypassed, 1 on: a short crossfade so the switch does not click.
    mix: Smoothed,
    /// Full scale to the volts the circuit sees: the Input trim, so that in front of the amp the
    /// pedal hears the guitar at the level the amp would.
    volts: Smoothed,
    clock: u32,
    /// The pedal sounding now, and the one asked for: a new kind fades the pedal out, swaps
    /// the circuit and fades it back in.
    active: OverdriveKind,
    wanted: OverdriveKind,
    on: bool,
}

impl Pedal {
    pub fn new(sample_rate: f32) -> Self {
        let controls = OverdriveControls::default();
        let mut pedal = Self {
            sample_rate,
            oversampler: Oversampler::new(Factor::default(), MAX_CHUNK),
            overdrive: Overdrive::new(controls.kind.values(), sample_rate as f64 * 4.0),
            compressor: Compressor::new(CompressorValues::DYNA, sample_rate as f64 * 4.0),
            knobs: [controls.drive, controls.tone, controls.bass, controls.level]
                .map(|k| Smoothed::new(k, SMOOTHING_MS, sample_rate * 4.0)),
            mix: Smoothed::new(0.0, SMOOTHING_MS, sample_rate * 4.0),
            volts: Smoothed::new(1.0, SMOOTHING_MS, sample_rate * 4.0),
            clock: 0,
            active: controls.kind,
            wanted: controls.kind,
            on: controls.on,
        };
        pedal.set_sample_rate(sample_rate);
        pedal
    }

    /// Call outside the audio thread.
    pub fn set_sample_rate(&mut self, sample_rate: f32) {
        assert!(sample_rate > 0.0, "sample rate must be positive");
        self.sample_rate = sample_rate;
        self.oversampler.set_factor(Factor::for_rate(sample_rate));
        self.configure_internal_rate();
        self.reset();
    }

    /// Real-time safe, but clears the filter state: change it while silent.
    pub fn set_oversampling(&mut self, factor: Factor) {
        if factor != self.oversampler.factor() {
            self.oversampler.set_factor(factor);
            self.configure_internal_rate();
            self.reset();
        }
    }

    fn configure_internal_rate(&mut self) {
        let rate = self.sample_rate * self.oversampler.factor().ratio() as f32;
        self.overdrive.set_sample_rate(rate as f64);
        self.compressor.set_sample_rate(rate as f64);
        for knob in self
            .knobs
            .iter_mut()
            .chain([&mut self.mix, &mut self.volts])
        {
            knob.set_time(SMOOTHING_MS, rate);
        }
    }

    pub fn is_on(&self) -> bool {
        self.on
    }

    /// `input_db` is the amp's Input trim. Real-time safe.
    pub fn set_controls(&mut self, controls: OverdriveControls, input_db: f32) {
        let controls = controls.as_built();
        for (knob, target) in self.knobs.iter_mut().zip([
            controls.drive,
            controls.tone,
            controls.bass,
            controls.level,
        ]) {
            knob.set_target(target.clamp(0.0, 1.0));
        }
        self.on = controls.on;
        self.wanted = controls.kind;
        self.mix.set_target(self.mix_target());
        self.volts
            .set_target(10f32.powf(input_db / 20.0) * FULL_SCALE_VOLTS as f32);
    }

    fn mix_target(&self) -> f32 {
        if self.on && self.active == self.wanted {
            1.0
        } else {
            0.0
        }
    }

    /// Swap to the wanted kind once the old one has faded out.
    fn switch_kind_if_silent(&mut self) {
        if self.active != self.wanted && self.mix.current() < 1e-3 {
            self.active = self.wanted;
            self.overdrive.set_values(self.active.values());
            if let Some(values) = self.active.compressor() {
                self.compressor.set_values(values);
            }
            let [drive, tone, bass, level] = self.knobs.each_ref().map(|k| k.current() as f64);
            self.overdrive.set_knobs(drive, tone, bass, level);
            self.compressor.set_knobs(drive, level, bass);
            self.mix.set_target(self.mix_target());
        }
    }

    /// Clear all internal state. Real-time safe.
    pub fn reset(&mut self) {
        if self.active != self.wanted {
            self.active = self.wanted;
            self.overdrive.set_values(self.active.values());
            if let Some(values) = self.active.compressor() {
                self.compressor.set_values(values);
            }
            self.mix.set_target(self.mix_target());
        }
        self.oversampler.reset();
        for knob in self
            .knobs
            .iter_mut()
            .chain([&mut self.mix, &mut self.volts])
        {
            knob.snap();
        }
        let [drive, tone, bass, level] = self.knobs.each_ref().map(|k| k.target() as f64);
        self.overdrive.set_knobs(drive, tone, bass, level);
        self.overdrive.reset();
        self.compressor.set_knobs(drive, level, bass);
        self.compressor.reset();
        self.clock = 0;
    }

    /// Process a block in place. Real-time safe. Bypassed, the block is left untouched.
    pub fn process(&mut self, block: &mut [f32]) {
        self.switch_kind_if_silent();
        if self.mix.target() == 0.0 && self.mix.current() < 1e-6 {
            self.mix.snap();
            return;
        }
        let Self {
            oversampler,
            overdrive,
            compressor,
            knobs,
            mix,
            volts,
            clock,
            active,
            ..
        } = self;
        let compress = active.is_compressor();
        oversampler.process(block, |high_rate| {
            for sample in high_rate {
                let [drive, tone, bass, level] = knobs.each_mut().map(|k| k.next_value() as f64);
                *clock += 1;
                if *clock >= KNOB_UPDATE_EVERY {
                    *clock = 0;
                    if compress {
                        compressor.set_knobs(drive, level, bass);
                    } else {
                        overdrive.set_knobs(drive, tone, bass, level);
                    }
                }
                let scale = volts.next_value() as f64;
                let mix = mix.next_value() as f64;
                let input = *sample as f64 * scale;
                let pedal = if compress {
                    compressor.process(input)
                } else {
                    overdrive.process(input)
                };
                let out = input + mix * (pedal - input);
                *sample = (out / scale) as f32;
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(sr: f32, hz: f32, seconds: f32, peak: f32) -> Vec<f32> {
        (0..(sr * seconds) as usize)
            .map(|n| peak * (std::f32::consts::TAU * hz * n as f32 / sr).sin())
            .collect()
    }

    #[test]
    fn bypassed_the_pedal_leaves_the_signal_alone() {
        let mut pedal = Pedal::new(48_000.0);
        let x = sine(48_000.0, 220.0, 0.1, 0.5);
        let mut y = x.clone();
        pedal.process(&mut y);
        assert_eq!(x, y);
    }

    #[test]
    fn on_the_pedal_clips_and_stays_finite() {
        let mut pedal = Pedal::new(48_000.0);
        pedal.set_controls(
            OverdriveControls {
                on: true,
                drive: 1.0,
                ..OverdriveControls::default()
            },
            0.0,
        );
        pedal.reset();
        let x = sine(48_000.0, 220.0, 0.2, 0.5);
        let mut y = x.clone();
        for block in y.chunks_mut(128) {
            pedal.process(block);
        }
        assert!(y.iter().all(|s| s.is_finite()));
        let diff: f32 = x.iter().zip(&y).map(|(a, b)| (a - b).abs()).sum();
        assert!(diff > 1.0, "the pedal changed nothing: {diff}");
    }

    #[test]
    fn a_new_kind_fades_in_without_a_jump() {
        let mut pedal = Pedal::new(48_000.0);
        let on = |kind| OverdriveControls {
            on: true,
            kind,
            ..OverdriveControls::default()
        };
        pedal.set_controls(on(OverdriveKind::Green), 0.0);
        pedal.reset();
        let mut y = sine(48_000.0, 220.0, 1.0, 0.3);
        let (a, b) = y.split_at_mut(4_800);
        for block in a.chunks_mut(64) {
            pedal.process(block);
        }
        pedal.set_controls(on(OverdriveKind::Gold), 0.0);
        for block in b.chunks_mut(64) {
            pedal.process(block);
        }
        assert_eq!(pedal.active, OverdriveKind::Gold);
        assert_eq!(pedal.mix.target(), 1.0);
        let jump = y
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0, f32::max);
        assert!(jump < 0.2, "largest step {jump}");
    }

    #[test]
    fn a_compressor_kind_runs_the_compressor_with_its_own_knobs() {
        // Two loud notes with a short pause: only the CS-2 has the Attack knob (Bass).
        let play = |kind, bass| {
            let mut pedal = Pedal::new(48_000.0);
            pedal.set_controls(
                OverdriveControls {
                    on: true,
                    bass,
                    ..OverdriveControls::default()
                },
                0.0,
            );
            pedal.reset();
            // Changed while running, so the swap is covered too.
            pedal.set_controls(
                OverdriveControls {
                    on: true,
                    kind,
                    bass,
                    ..OverdriveControls::default()
                },
                0.0,
            );
            let mut y = sine(48_000.0, 220.0, 0.6, 0.3);
            y[14_400..19_200].fill(0.0);
            for block in y.chunks_mut(64) {
                pedal.process(block);
            }
            y
        };
        assert_ne!(
            play(OverdriveKind::Sustain, 0.0),
            play(OverdriveKind::Sustain, 1.0)
        );
        for kind in [OverdriveKind::Dyna, OverdriveKind::Ross] {
            assert_eq!(play(kind, 0.0), play(kind, 1.0));
        }
        assert_eq!(
            play(OverdriveKind::Dyna, 0.5),
            play(OverdriveKind::Ross, 0.5)
        );
        assert_ne!(
            play(OverdriveKind::Dyna, 0.5),
            play(OverdriveKind::Green, 0.5)
        );
    }
}
