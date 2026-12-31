//! Circuit-modeled guitar amplifier.
//!
//! The crate knows nothing about plugins or audio devices: callers hand it blocks of mono `f32`
//! samples. See `docs/DESIGN.md` for the model and the order in which its stages are built.
//!
//! Real-time rule: nothing reached from [`Amp::process`] allocates, locks or blocks. All buffers
//! are sized in [`Amp::new`] / [`Amp::set_sample_rate`].

mod amp;
mod archetype;
mod bbd;
mod cab;
mod chain;
mod controls;
mod curve;
pub mod delay;
pub mod eq;
mod feedback;
pub mod filters;
mod follower;
pub mod gate;

mod compressor;
pub mod cone;
mod inverter;
mod levels;
pub mod mix;
pub mod modulation;
pub mod nam;
mod overdrive;
mod oversample;
mod pedal;
mod pentode;
mod power;
mod protect;
mod resample;
pub mod reverb;
pub mod simcab;
mod smooth;
pub mod split;
mod tonestack;
mod triode;
pub mod tuner;
mod volume;

pub use amp::Amp;
pub use archetype::Archetype;
pub use cab::{Cabinet, IrError, MAX_IR_SECONDS, prepare_ir};
pub use chain::{Chain, Jumped};
pub use compressor::{Compressor, CompressorValues};
pub use controls::{Bright, Channel, Controls};
pub use delay::{Delay, DelayControls, DelayKind};
pub use eq::{
    AMP_EQ_BANDS, AMP_EQ_HZ, AMP_EQ_RANGE_DB, EqControls, FiveBand, GraphicEq, ToneEq,
    ToneEqControls,
};
pub use feedback::{FeedbackValues, Lows, Presence};
pub use filters::{FilterControls, OutFilters};
pub use follower::{CathodeFollower, FollowerValues};
pub use gate::{GateControls, NoiseGate};
pub use inverter::{InverterValues, PhaseInverter};
pub use levels::{
    CALIBRATION_SECONDS, CALIBRATION_TARGET_VOLTS, Calibration, DEFAULT_INPUT_DB, INPUT_DB_RANGE,
    InputCalibrator, Loudness, OUTPUT_DB_RANGE, OUTPUT_TARGET_LUFS, OutputCalibrator,
    calibration_for_peak, output_change_for,
};
pub use mix::{Fader, PathControls};
pub use modulation::{Modulation, ModulationControls, ModulationKind};
pub use nam::{Nam, NamControls, WaveNet};
pub use overdrive::{Overdrive, OverdriveControls, OverdriveKind, OverdriveValues, ToneShape};
pub use oversample::{Factor, Oversampler, Oversampling};
pub use pedal::Pedal;
pub use pentode::{Ayumi, Fitted, Pentode};
pub use power::{Bias, PowerAmp, PowerValues, Speaker, Transformer};
pub use protect::{Guarded, OutputGuard};
pub use resample::Resampler;
pub use reverb::{Reverb, ReverbControls, ReverbKind};
pub use simcab::{SimCab, SimControl};
pub use smooth::Smoothed;
pub use split::{SplitControls, SplitMode, Splitter};
pub use tonestack::{Taper, ToneStack, ToneStackValues};
pub use triode::{OperatingPoint, StageValues, TriodeStage, Tube};
pub use volume::{NormalChannel, Volume, VolumeValues};
