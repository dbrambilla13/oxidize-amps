//! `render`: a WAV file through the amplifier. The input is mixed to mono; the output is a mono
//! 32-bit float WAV at the input's rate. With `--ir` the result also goes through a
//! cabinet IR, for listening only, and with `--delay` through the delay block after it. With
//! `--reverb` the reverb follows, the file is stereo and runs on until the tail has died.
//!
//! `synth`: a synthetic guitar DI (single coil or humbucker) for repeatable tests.
//!
//! `score`: every manifest's captures against the amp as it stands, for the validation loop.
//!
//! `score-cab`: the same for the simulated cabinet, against measured IRs.
//!
//! `probe`, `compare`, `fit`: calibration against a reference amp or NAM capture (see
//! docs/CALIBRATION.md).

mod bench;
mod benchmark;
mod cab;
mod cab_set;
mod effects;
mod fit;
mod fit_set;
mod probe;
mod spectral;
#[path = "../../amp-core/tests/stray/mod.rs"]
mod stray;
mod synth;

use std::path::{Path, PathBuf};

use amp_core::{
    Amp, Archetype, Chain, Channel, Controls, Delay, DelayControls, DelayKind, Factor, Modulation,
    ModulationControls, ModulationKind, OverdriveControls, OverdriveKind, Pedal, Reverb,
    ReverbControls, ReverbKind, SimCab, SimControl,
};
use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand, ValueEnum};

const BLOCK: usize = 512;

#[derive(Parser)]
#[command(version, about)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Render a WAV through the amplifier.
    Render(Args),
    /// Write a synthetic guitar DI phrase (volts at the amp input: 1.0 = 1 V).
    Synth(SynthArgs),
    /// Write the calibration test signal (sweep, level steps, burst) at 48 kHz.
    Probe {
        /// Output WAV.
        output: PathBuf,
    },
    /// Compare two renders of the test signal: a reference's and the amp's.
    Compare {
        /// The reference's render of `probe`'s signal.
        reference: PathBuf,
        /// The amp's render of the same signal.
        ours: PathBuf,
    },
    /// Fit knobs, input level and circuit values to a reference.
    Fit(FitArgs),
    /// Fit one archetype to several captures at once: shared circuit values, each capture's
    /// own knobs and input. See `fit_set.rs` for the manifest.
    FitSet {
        /// The manifest listing the captures.
        manifest: PathBuf,
        /// Oversampling during the search (the result is scored again at 4x).
        #[arg(long, default_value_t = 2, value_parser = parse_factor)]
        oversampling: usize,
        /// Most rounds of the search.
        #[arg(long, default_value_t = 60)]
        rounds: usize,
    },
    /// The level rule: every archetype's loudness on a DI with every knob at noon, and the dB
    /// to add to its `level_db` to reach the common target. Fails if one is off by over 0.5 dB.
    Level {
        /// The guitar DI (Daniele's DI.wav is the reference one).
        di: PathBuf,
    },
    /// Write a simulated cabinet's impulse response at 48 kHz, for `render --ir`.
    SimIr {
        /// Output WAV.
        output: PathBuf,
        /// Controls away from their defaults: box, volume, back, speaker, mic, distance,
        /// position or angle, then `=` and a number (a menu's choices count from 0).
        settings: Vec<String>,
    },
    /// Time every block of a DI through every archetype (knobs at noon, then Gain and Master
    /// at 10): mean, percentiles and the worst block against the buffer's budget.
    Bench {
        /// The guitar DI (Daniele's DI.wav is the reference one).
        di: PathBuf,
        #[arg(long, default_value_t = 96_000)]
        rate: u32,
        #[arg(long, default_value_t = 64)]
        block: usize,
        #[arg(long, default_value_t = 20.0)]
        seconds: f64,
        /// Input trim over the DI normalised to a 1 V peak.
        #[arg(long, default_value_t = 0.0)]
        input_db: f32,
        /// Runs of the whole DI; each block keeps its fastest, to leave out the OS's hiccups.
        #[arg(long, default_value_t = 3)]
        passes: usize,
    },
    /// Score the amp against every capture of the given fit-set manifests (one per amp), with
    /// no fitting: the validation loop of docs/CALIBRATION.md.
    Score {
        /// The manifests, one per amp.
        #[arg(required = true)]
        manifests: Vec<PathBuf>,
        /// Write each capture's distance here (TSV: amp, capture, distance).
        #[arg(long)]
        save: Option<PathBuf>,
        /// A previous `--save`, to print the change per amp and overall.
        #[arg(long)]
        baseline: Option<PathBuf>,
    },
    /// A vote from 0 to 100 for every channel and amp, in itself and against the captures of the
    /// given fit-set manifests; the worst case counts (docs/CALIBRATION.md, "The benchmark").
    Benchmark {
        /// The guitar DI for loudness and CPU (Daniele's DI.wav is the reference one).
        di: PathBuf,
        /// The manifests.
        #[arg(required = true)]
        manifests: Vec<PathBuf>,
        /// Write the votes here (TSV: capture, channel or amp; vote; value).
        #[arg(long)]
        save: Option<PathBuf>,
        /// A previous `--save`, to list the votes that moved.
        #[arg(long)]
        baseline: Option<PathBuf>,
    },
    /// The same votes for the pedals and effects, shorter: against captures of the pedals and
    /// against published measurements (docs/CALIBRATION.md, "The effects benchmark").
    BenchmarkEffects {
        /// The guitar DI for CPU.
        di: PathBuf,
        /// The pedals' captures: `type drive=0.5 tone=0.5 bass=0.5 level=0.5 : file.nam` per line.
        captures: PathBuf,
        /// Write the votes here (TSV: capture or effect; vote; value).
        #[arg(long)]
        save: Option<PathBuf>,
        /// A previous `--save`, to list the votes that moved.
        #[arg(long)]
        baseline: Option<PathBuf>,
    },
    /// Score the simulated cabinet against measured IRs (docs/CALIBRATION.md, "The simulated
    /// cabinet").
    ScoreCab {
        /// The manifests, one per cabinet.
        #[arg(required = true)]
        manifests: Vec<PathBuf>,
        /// Look for each IR's `free` controls first and print the manifest's lines with them.
        #[arg(long)]
        fit: bool,
        /// Print each IR's difference per third-octave band.
        #[arg(long)]
        bands: bool,
        /// Write each IR's distance here (TSV: set, capture, distance).
        #[arg(long)]
        save: Option<PathBuf>,
        /// A previous `--save`, to print the change per set and overall.
        #[arg(long)]
        baseline: Option<PathBuf>,
    },
}

#[derive(clap::Args)]
struct FitArgs {
    #[arg(long, value_enum)]
    archetype: Style,
    /// A DI recording...
    #[arg(long, requires = "reference")]
    di: Option<PathBuf>,
    /// ...and the reference's output for it.
    #[arg(long, requires = "di")]
    reference: Option<PathBuf>,
    /// Use only this many seconds of the DI (shorter is faster).
    #[arg(long, default_value_t = 15.0)]
    seconds: f64,
    /// The reference's render of `probe`'s signal.
    #[arg(long)]
    probe_reference: Option<PathBuf>,
    /// Parameters to move, comma-separated: gain, bass, mid, treble, presence, master, lead-drive,
    /// eq80, eq240, eq750, eq2200, eq6600, depth, input, drive, feedback, resonance, coil, taper, mismatch, idle, screen, pi-leak, sag.
    #[arg(long, default_value = "gain,bass,mid,treble,presence,master,input")]
    free: String,
    /// Starting values, e.g. `--start gain=8 --start input=-1.6`. Others start at noon (knobs),
    /// 0 dB (input) or the archetype's own values.
    #[arg(long)]
    start: Vec<String>,
    #[arg(long)]
    jumped: bool,
    #[arg(long)]
    vintage: bool,
    #[arg(long, value_enum, default_value = "main")]
    channel: ChannelArg,
    #[arg(long)]
    no_speaker_load: bool,
    #[arg(long, default_value_t = 4, value_parser = parse_factor)]
    oversampling: usize,
}

#[derive(clap::Args)]
struct SynthArgs {
    /// Output WAV.
    output: PathBuf,
    #[arg(long, value_enum, default_value_t = PickupArg::Single)]
    pickup: PickupArg,
    /// Default: neck for the single coil, bridge for the humbucker.
    #[arg(long, value_enum)]
    position: Option<PositionArg>,
    #[arg(long, default_value_t = 48_000)]
    sample_rate: u32,
}

#[derive(Clone, Copy, ValueEnum)]
enum PickupArg {
    /// Strat-style single coil.
    Single,
    /// Les Paul-style humbucker.
    Humbucker,
}

#[derive(Clone, Copy, ValueEnum)]
enum PositionArg {
    Neck,
    Bridge,
}

#[derive(Clone, Copy, ValueEnum)]
enum BrightArg {
    Off,
    Mild,
    Full,
}

impl From<BrightArg> for amp_core::Bright {
    fn from(b: BrightArg) -> Self {
        match b {
            BrightArg::Off => Self::Off,
            BrightArg::Mild => Self::Mild,
            BrightArg::Full => Self::Full,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum ChannelArg {
    Main,
    /// Top Boost 30, Plexi 59: Normal. Lead 6160: Rhythm, Crunch. Little Box: Channel 1. Landmark 2C+: Rhythm. Solo 100: Normal, Crunch. Double Recto: Orange, Vintage. Euphoria 101: Clean.
    Second,
    /// Lead 6160: Rhythm, Clean. Solo 100: Normal, Clean. Double Recto: Orange, Clean.
    SecondClean,
    /// Euphoria 101: Red.
    Third,
}

impl From<ChannelArg> for Channel {
    fn from(c: ChannelArg) -> Self {
        match c {
            ChannelArg::Main => Self::Main,
            ChannelArg::Second => Self::Second,
            ChannelArg::SecondClean => Self::SecondClean,
            ChannelArg::Third => Self::Third,
        }
    }
}

#[derive(clap::Args)]
struct Args {
    /// Input WAV (dry guitar, ideally a DI recording). A sample of 1.0 is 1 V at the amp input.
    input: PathBuf,
    /// Output WAV.
    output: PathBuf,
    #[arg(long, value_enum, default_value_t = Style::Clean)]
    archetype: Style,
    /// The amp's channel, on amps with more than one.
    #[arg(long, value_enum, default_value = "main")]
    channel: ChannelArg,
    /// Knobs go from 0 to 10, as on the amp.
    #[arg(long, default_value_t = 5.0)]
    gain: f32,
    #[arg(long, default_value_t = 5.0)]
    bass: f32,
    #[arg(long, default_value_t = 5.0)]
    mid: f32,
    #[arg(long, default_value_t = 5.0)]
    treble: f32,
    #[arg(long, default_value_t = 5.0)]
    presence: f32,
    #[arg(long, default_value_t = 5.0)]
    master: f32,
    /// The second gain pot (Landmark 2C+).
    #[arg(long, default_value_t = 5.0)]
    lead_drive: f32,
    /// The amp's own equalizer (Landmark 2C+): 80, 240, 750, 2200 and 6600 Hz, in dB.
    #[arg(
        long,
        value_delimiter = ',',
        num_args = 5,
        default_value = "0,0,0,0,0",
        allow_negative_numbers = true
    )]
    eq: Vec<f32>,
    /// Output level in dB.
    #[arg(long, default_value_t = 0.0, allow_negative_numbers = true)]
    output_db: f32,
    /// Load the power amp with a resistor instead of a simulated loudspeaker.
    #[arg(long)]
    no_speaker_load: bool,
    /// For calibration against a capture made into a load box: the load's resonance peak
    /// above the voice coil, in ohms, in place of the archetype's speaker.
    #[arg(long)]
    speaker_peak: Option<f64>,
    /// ...and the load's voice-coil inductance, in mH.
    #[arg(long)]
    speaker_coil: Option<f64>,
    /// Jump the inputs: the guitar feeds both channels (Plexi 59).
    #[arg(long)]
    jumped: bool,
    /// Double Recto's Modern / Vintage switch: the power amp's feedback in.
    #[arg(long)]
    vintage: bool,
    /// Double Recto's rectifier switch: tubes instead of diodes.
    #[arg(long)]
    tube_rectifier: bool,
    /// The power amp's low-end control, 0 to 10: Resonance (Lead 6160), Depth (Solo 100), Thump
    /// (Little Box).
    #[arg(long, default_value_t = 0.0)]
    resonance: f32,
    /// The Bright switch (Blackface Twin: off or full; Wreck Express: all three).
    #[arg(long, value_enum, default_value = "off")]
    bright: BrightArg,
    /// Euphoria 101's Structure switch on High.
    #[arg(long)]
    structure: bool,
    /// Euphoria 101's gain boost.
    #[arg(long)]
    boost: bool,
    /// Plug into the low-sensitivity input, on amps with one.
    #[arg(long)]
    low_input: bool,
    /// Switch on the green overdrive in front of the amp.
    #[arg(long)]
    od: bool,
    /// Overdrive drive, 0 to 10.
    #[arg(long, default_value_t = 5.0)]
    od_drive: f32,
    /// Overdrive tone, 0 to 10.
    #[arg(long, default_value_t = 5.0)]
    od_tone: f32,
    /// Overdrive bass, 0 to 10 (the pedals that have it).
    #[arg(long, default_value_t = 5.0)]
    od_bass: f32,
    /// Overdrive level, 0 to 10.
    #[arg(long, default_value_t = 5.0)]
    od_level: f32,
    /// Which overdrive pedal.
    #[arg(long, value_enum, default_value = "green")]
    od_type: OdType,
    /// Switch on the delay after the cabinet, of this kind.
    #[arg(long, value_enum)]
    delay: Option<DelayType>,
    /// Delay time in milliseconds.
    #[arg(long, default_value_t = amp_core::delay::DEFAULT_TIME_MS)]
    delay_time: f32,
    /// Delay feedback, 0 to 10.
    #[arg(long, default_value_t = 3.5)]
    delay_feedback: f32,
    /// Delay tone, 0 to 10.
    #[arg(long, default_value_t = 7.0)]
    delay_tone: f32,
    /// Delay mix, the repeats' share: 0 dry, 5 both in equal parts, 10 the repeats alone.
    #[arg(long, default_value_t = 2.5)]
    delay_mix: f32,
    /// The tape's playback heads, such as `1,3`; Time is the third's.
    #[arg(long, value_delimiter = ',', default_value = "3", value_parser = clap::value_parser!(u8).range(1..=3))]
    delay_heads: Vec<u8>,
    /// With --stereo, the repeats alternate between the sides.
    #[arg(long)]
    delay_ping_pong: bool,
    /// Run the delay and the modulation as stereo blocks; the output is stereo.
    #[arg(long)]
    stereo: bool,
    /// Switch on the modulation pedal after the delay, of this kind.
    #[arg(long, value_enum)]
    modulation: Option<ModType>,
    /// Modulation rate in Hz.
    #[arg(long, default_value_t = amp_core::modulation::DEFAULT_RATE_HZ)]
    mod_rate: f32,
    /// Modulation depth, 0 to 10.
    #[arg(long, default_value_t = 5.0)]
    mod_depth: f32,
    /// Modulation color (flanger regeneration, detune delay, rotary horn/drum balance; unused by the others), 0 to 10.
    #[arg(long, default_value_t = 6.0)]
    mod_tone: f32,
    /// Modulation mix, 0 to 10, on the chorus, flanger, phaser and detune: 5 is dry and effect in equal parts, 10 the effect alone.
    #[arg(long, default_value_t = 5.0)]
    mod_mix: f32,
    /// Turn on the type's switch: flanger Filter Matrix, phaser Script, vibe Vibrato, rotary Fast.
    #[arg(long)]
    mod_switch: bool,
    /// The flanger's delayed signal upside down in the sum.
    #[arg(long)]
    mod_invert: bool,
    /// Vibe volume, 0 to 10.
    #[arg(long, default_value_t = 10.0)]
    mod_volume: f32,
    /// Oversampling of the nonlinear stages: 1, 2, 4 or 8.
    #[arg(long, default_value_t = 4, value_parser = parse_factor)]
    oversampling: usize,
    /// Convolve the result with this cabinet IR (WAV), for listening. `sim-ir` writes one from
    /// the simulated Cab.
    #[arg(long)]
    ir: Option<PathBuf>,
    /// Render a reference circuit (not a style) in place of the archetype's, with the
    /// archetype's knobs: see `Chain::JVM_OD1`.
    #[arg(long, value_enum)]
    circuit: Option<Circuit>,
    /// Use the input from this many seconds.
    #[arg(long)]
    start: Option<f64>,
    /// Use the input up to this many seconds.
    #[arg(long)]
    end: Option<f64>,
    /// Gain applied to the input before the amp, in dB (to match a recording's level to a
    /// guitar's volts).
    #[arg(long, default_value_t = 0.0, allow_negative_numbers = true)]
    input_gain_db: f32,
    /// Scale the result to this RMS level in dBFS (for loudness-matched comparisons), keeping
    /// the peak at or below -1 dBFS.
    #[arg(long, allow_negative_numbers = true)]
    normalize: Option<f32>,
    /// The reverb after the cabinet; the output becomes stereo.
    #[arg(long, value_enum)]
    reverb: Option<ReverbType>,
    /// Reverb Decay, 0–10.
    #[arg(long, default_value_t = 5.0)]
    rev_decay: f32,
    /// Reverb Tone, 0–10.
    #[arg(long, default_value_t = 5.0)]
    rev_tone: f32,
    /// Reverb Mix, the reverb's share: 0 dry, 5 both in equal parts, 10 the reverb alone.
    #[arg(long, default_value_t = 1.0)]
    rev_mix: f32,
}

#[derive(Clone, Copy, ValueEnum)]
#[value(rename_all = "lower")]
enum OdType {
    Green,
    Yellow,
    Gold,
    Blue,
    Clean,
    Treble,
    Mid,
    Tape,
    Dyna,
    Ross,
    Sustain,
}

impl From<OdType> for OverdriveKind {
    fn from(t: OdType) -> Self {
        match t {
            OdType::Green => OverdriveKind::Green,
            OdType::Yellow => OverdriveKind::Yellow,
            OdType::Gold => OverdriveKind::Gold,
            OdType::Blue => OverdriveKind::Blue,
            OdType::Clean => OverdriveKind::Clean,
            OdType::Treble => OverdriveKind::Treble,
            OdType::Mid => OverdriveKind::Mid,
            OdType::Tape => OverdriveKind::Tape,
            OdType::Dyna => OverdriveKind::Dyna,
            OdType::Ross => OverdriveKind::Ross,
            OdType::Sustain => OverdriveKind::Sustain,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
#[value(rename_all = "lower")]
enum ReverbType {
    Spring,
    Room,
    Plate,
    Hall,
}

impl From<ReverbType> for ReverbKind {
    fn from(t: ReverbType) -> Self {
        match t {
            ReverbType::Spring => ReverbKind::Spring,
            ReverbType::Room => ReverbKind::Room,
            ReverbType::Plate => ReverbKind::Plate,
            ReverbType::Hall => ReverbKind::Hall,
        }
    }
}

fn parse_factor(s: &str) -> Result<usize, String> {
    let ratio: usize = s.parse().map_err(|_| format!("not a number: {s}"))?;
    Factor::from_ratio(ratio)
        .map(|_| ratio)
        .ok_or_else(|| "must be 1, 2, 4 or 8".to_string())
}

#[derive(Clone, Copy, ValueEnum)]
#[value(rename_all = "lower")]
enum ModType {
    /// Bucket-brigade chorus.
    Chorus,
    /// Short sweeping delay with regeneration.
    Flanger,
    /// Four all-pass stages with feedback.
    Phaser,
    /// Main voice plus two shifted by +/- N cents (Depth).
    Detune,
    /// Amp tremolo.
    Tremolo,
    /// Uni-Vibe style: four all-pass stages far apart, lopsided sweep.
    Vibe,
    /// Leslie style rotating horn and drum.
    Rotary,
}

impl From<ModType> for ModulationKind {
    fn from(t: ModType) -> Self {
        match t {
            ModType::Chorus => ModulationKind::Chorus,
            ModType::Flanger => ModulationKind::Flanger,
            ModType::Phaser => ModulationKind::Phaser,
            ModType::Detune => ModulationKind::Detune,
            ModType::Tremolo => ModulationKind::Tremolo,
            ModType::Vibe => ModulationKind::Vibe,
            ModType::Rotary => ModulationKind::Rotary,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
#[value(rename_all = "lower")]
enum DelayType {
    /// Bucket-brigade chip between its filters.
    Analog,
    /// Tape echo.
    Tape,
    /// Clean digital line.
    Digital,
}

impl From<DelayType> for DelayKind {
    fn from(t: DelayType) -> Self {
        match t {
            DelayType::Analog => DelayKind::Analog,
            DelayType::Tape => DelayKind::Tape,
            DelayType::Digital => DelayKind::Digital,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum Circuit {
    /// Marshall JVM410H OD1, red mode.
    JvmOd1,
}

#[derive(Clone, Copy, ValueEnum)]
#[value(rename_all = "lower")]
enum Style {
    /// Top Boost 30 (reference: AC30 Top Boost).
    Chime,
    /// Blackface Twin (reference: Twin Reverb).
    Clean,
    /// Plexi 59 (reference: Plexi).
    Crunch,
    /// Brit 800 (reference: JCM800 2203).
    Lead,
    /// Wreck Express (reference: Trainwreck Express).
    Boutique,
    /// Lead 6160 (reference: 5150, lead channel).
    Modern,
    /// Solo 100 (reference: Soldano SLO-100, overdrive channel).
    AmericanLead,
    /// Little Box (reference: Friedman Small Box, channel 2).
    BoutiqueLead,
    /// Landmark 2C+ (reference: Mark IIC+, lead channel).
    CaliforniaLead,
    /// Double Recto (reference: Dual Rectifier Rev F, red channel).
    RectifiedLead,
    /// Euphoria 101 (reference: Bogner Ecstasy 101B, blue channel).
    BavarianLead,
}

impl From<Style> for Archetype {
    fn from(style: Style) -> Self {
        match style {
            Style::Chime => Archetype::BritishChime,
            Style::Clean => Archetype::AmericanClean,
            Style::Crunch => Archetype::BritishCrunch,
            Style::Lead => Archetype::BritishLead,
            Style::Boutique => Archetype::BoutiqueCrunch,
            Style::Modern => Archetype::ModernHighGain,
            Style::AmericanLead => Archetype::AmericanLead,
            Style::BoutiqueLead => Archetype::BoutiqueLead,
            Style::CaliforniaLead => Archetype::CaliforniaLead,
            Style::RectifiedLead => Archetype::RectifiedLead,
            Style::BavarianLead => Archetype::BavarianLead,
        }
    }
}

fn main() -> Result<()> {
    match Cli::parse().command {
        Command::Render(args) => render(args),
        Command::Synth(args) => {
            let pickup = match args.pickup {
                PickupArg::Single => synth::Pickup::SingleCoil,
                PickupArg::Humbucker => synth::Pickup::Humbucker,
            };
            let position = match (args.position, args.pickup) {
                (Some(PositionArg::Neck), _) | (None, PickupArg::Single) => synth::Position::Neck,
                (Some(PositionArg::Bridge), _) | (None, PickupArg::Humbucker) => {
                    synth::Position::Bridge
                }
            };
            let out = synth::render(pickup, position, args.sample_rate);
            write_mono(&args.output, &out, args.sample_rate)?;
            eprintln!(
                "{} ({:.1} s, {:?} at the {:?})",
                args.output.display(),
                out.len() as f64 / args.sample_rate as f64,
                pickup,
                position
            );
            Ok(())
        }
        Command::SimIr { output, settings } => {
            let mut cab = SimCab::default();
            for setting in &settings {
                let (control, value) = cab_set::setting(setting)?;
                cab.set(control, value);
            }
            write_mono(&output, &cab.ir(probe::RATE), probe::RATE)?;
            eprintln!("{}: {}", output.display(), cab.describe());
            Ok(())
        }
        Command::Probe { output } => {
            write_pcm24(&output, &probe::signal(), probe::RATE)?;
            eprintln!(
                "{}: render it through the reference at 48 kHz, unchanged",
                output.display()
            );
            Ok(())
        }
        Command::Compare { reference, ours } => {
            let profile = |path: &Path| -> Result<probe::Profile> {
                let (x, rate) = read_mono(path)?;
                if rate != probe::RATE {
                    bail!(
                        "{} is at {rate} Hz: the test signal is at 48 kHz",
                        path.display()
                    );
                }
                probe::Profile::analyse(&x)
            };
            print!("{}", probe::report(&profile(&reference)?, &profile(&ours)?));
            Ok(())
        }
        Command::Fit(args) => run_fit(args),
        Command::FitSet {
            manifest,
            oversampling,
            rounds,
        } => run_fit_set(&manifest, oversampling, rounds),
        Command::Level { di } => run_level(&di),
        Command::Bench {
            di,
            rate,
            block,
            seconds,
            input_db,
            passes,
        } => {
            let (x, from) = read_mono(&di)?;
            bench::run(
                &x,
                from,
                rate,
                block.max(1),
                seconds,
                input_db,
                passes.max(1),
            );
            Ok(())
        }
        Command::Score {
            manifests,
            save,
            baseline,
        } => run_score(&manifests, save.as_deref(), baseline.as_deref()),
        Command::Benchmark {
            di,
            manifests,
            save,
            baseline,
        } => {
            let (x, rate) = read_mono(&di)?;
            let mut sets = Vec::new();
            for manifest in &manifests {
                sets.push((stem(manifest), read_set(manifest)?));
            }
            benchmark::run(&sets, &x, rate, save.as_deref(), baseline.as_deref())
        }
        Command::BenchmarkEffects {
            di,
            captures,
            save,
            baseline,
        } => {
            let (x, rate) = read_mono(&di)?;
            let text = std::fs::read_to_string(&captures)
                .with_context(|| format!("reading {}", captures.display()))?;
            let dir = captures.parent().unwrap_or(Path::new("."));
            let captures = effects::parse(&text, dir, |name| {
                OdType::from_str(name, true).ok().map(Into::into)
            })?;
            effects::run(&captures, &x, rate, save.as_deref(), baseline.as_deref())
        }
        Command::ScoreCab {
            manifests,
            fit,
            bands,
            save,
            baseline,
        } => {
            let mut sets = Vec::new();
            for manifest in &manifests {
                sets.push((stem(manifest), score_cab(manifest, fit, bands)?));
            }
            report(&sets, save.as_deref(), baseline.as_deref())
        }
    }
}

/// A fit-set manifest and its captures, at 4x oversampling.
fn read_set(manifest: &Path) -> Result<fit_set::Set> {
    let text = std::fs::read_to_string(manifest)
        .with_context(|| format!("reading {}", manifest.display()))?;
    let dir = manifest.parent().unwrap_or(Path::new("."));
    let mut set = fit_set::parse(
        &text,
        dir,
        |name| Style::from_str(name, true).ok().map(Into::into),
        read_mono,
    )?;
    set.setup.oversampling = Factor::X4;
    Ok(set)
}

fn run_fit_set(manifest: &Path, oversampling: usize, rounds: usize) -> Result<()> {
    let mut set = read_set(manifest)?;
    set.setup.oversampling = Factor::from_ratio(oversampling).expect("validated by clap");
    set.search(rounds)?;
    set.setup.oversampling = Factor::X4;
    let distances = set.distances()?;
    println!("at 4x: {}", set.status(&distances));
    println!("{}", set.describe());
    Ok(())
}

/// One open 12-inch speaker, the Cab block's load furthest from its usual closed 4x12.
fn open_combo() -> SimCab {
    let mut cab = SimCab::default();
    for (control, choice) in [
        (SimControl::Box, 2.0),
        (SimControl::Back, 2.0),
        (SimControl::Speaker, 6.0),
    ] {
        cab.set(control, choice);
    }
    cab
}

fn run_level(di: &Path) -> Result<()> {
    let (x, rate) = read_mono(di)?;
    let target = amp_core::OUTPUT_TARGET_LUFS - synth::CABINET_LOSS_DB;
    let cabs = [SimCab::default(), open_combo()].map(|c| c.load());
    let levels: Vec<(Archetype, Channel, [f64; 3])> = std::thread::scope(|s| {
        let jobs: Vec<_> = Archetype::ALL
            .iter()
            .flat_map(|&a| a.channels().iter().map(move |&c| (a, c)))
            .map(|(a, c)| {
                let x = &x;
                s.spawn(move || {
                    let level = |speaker| synth::noon_loudness(a, c, speaker, x, rate);
                    (a, c, [None, Some(cabs[0]), Some(cabs[1])].map(level))
                })
            })
            .collect();
        jobs.into_iter()
            .map(|j| j.join().expect("level thread panicked"))
            .collect()
    });
    let mut off = 0;
    for (a, c, loads) in &levels {
        // The load moves the loudness, as on a real amp: the middle of them is what to match.
        let (low, high) = (loads.iter())
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), &l| {
                (lo.min(l), hi.max(l))
            });
        let add = target - (low + high) / 2.0;
        if add.abs() > 0.5 {
            off += 1;
        }
        let [own, closed, open] = loads;
        println!(
            "{:<30} level_db {add:+.2} dB  own load {own:6.2} LUFS, Cab block's 4x12 {closed:6.2}, an open combo {open:6.2}",
            format!("{a:?} {c:?}"),
        );
    }
    println!(
        "target {target:.1} LUFS (knobs at noon, Input as Input Auto sets it, filter cabinet)"
    );
    if off > 0 {
        bail!("{off} channels are more than 0.5 dB off the target");
    }
    Ok(())
}

/// A manifest's file name without its extension: the amp's or the cabinet's.
fn stem(manifest: &Path) -> String {
    let stem = manifest.file_stem().unwrap_or_default();
    stem.to_string_lossy().to_string()
}

fn run_score(manifests: &[PathBuf], save: Option<&Path>, baseline: Option<&Path>) -> Result<()> {
    let mut sets = Vec::new();
    for manifest in manifests {
        let set = read_set(manifest)?;
        let distances = set.distances()?;
        let names = set.captures.iter().map(|c| c.name.clone());
        let stem = stem(manifest);
        for (c, d) in set.captures.iter().zip(set.details()) {
            if let Some(d) = d {
                println!(
                    "{stem:>8} {:<12} EQ {:.1} dB (worst {:+.1} dB at {:.0} Hz)  dynamics {:.1} dB, ours {:.1} dB, off by {:.1} dB",
                    c.name,
                    d.eq_rms_db,
                    d.worst.1,
                    d.worst.0,
                    d.spread_db.0,
                    d.spread_db.1,
                    d.envelope_db
                );
            }
        }
        sets.push((stem, names.zip(distances).collect()));
    }
    report(&sets, save, baseline)
}

/// Each IR of a manifest and its distance from the simulated cabinet.
fn score_cab(manifest: &Path, fit: bool, bands: bool) -> Result<Vec<(String, f64)>> {
    let text = std::fs::read_to_string(manifest)
        .with_context(|| format!("reading {}", manifest.display()))?;
    let dir = manifest.parent().unwrap_or(Path::new("."));
    let mut set = cab_set::parse(&text, dir, read_mono)?;
    if bands {
        let heads: String = cab_set::BANDS
            .iter()
            .map(|hz| format!("{hz:6.0}"))
            .collect();
        println!("{:<21} {heads}", "sim - IR, dB at Hz");
    }
    for c in &mut set {
        if fit {
            c.fit();
            println!("{}", c.line());
        }
        if bands {
            let row: String = c.error().iter().map(|v| format!("{v:6.1}")).collect();
            println!("{:<21} {row}", c.name);
        }
    }
    Ok(set.iter().map(|c| (c.name.clone(), c.distance())).collect())
}

/// Print each set's distances (with the change from `baseline`), and write them to `save`.
fn report(
    sets: &[(String, Vec<(String, f64)>)],
    save: Option<&Path>,
    baseline: Option<&Path>,
) -> Result<()> {
    let old: Vec<(String, String, f64)> = match baseline {
        Some(path) => std::fs::read_to_string(path)
            .with_context(|| format!("reading {}", path.display()))?
            .lines()
            .filter_map(|l| {
                let mut w = l.split('\t');
                Some((w.next()?.into(), w.next()?.into(), w.next()?.parse().ok()?))
            })
            .collect(),
        None => Vec::new(),
    };
    let mut rows = String::new();
    let mut amps = Vec::new();
    for (amp, distances) in sets {
        let (mut before, mut after) = (Vec::new(), Vec::new());
        for (name, d) in distances {
            rows.push_str(&format!("{amp}\t{}\t{d:.3}\n", name));
            let was = old
                .iter()
                .find(|o| o.0 == *amp && o.1 == *name)
                .map(|o| o.2);
            match was {
                Some(w) => {
                    println!("{amp:>8} {:<12} {w:7.2} -> {d:7.2}", name);
                    before.push(w);
                    after.push(*d);
                }
                None => println!("{amp:>8} {:<12} {d:7.2}", name),
            }
        }
        let mean = |x: &[f64]| x.iter().sum::<f64>() / x.len().max(1) as f64;
        if !before.is_empty() {
            let (b, a) = (mean(&before), mean(&after));
            println!(
                "{amp:>8} {:<12} {b:7.2} -> {a:7.2} ({:+.1} %)",
                "mean",
                100.0 * (a - b) / b
            );
            amps.push((b, a));
        } else {
            println!(
                "{amp:>8} {:<12} {:7.2}",
                "mean",
                mean(&distances.iter().map(|d| d.1).collect::<Vec<_>>())
            );
        }
    }
    if !amps.is_empty() {
        let worse = amps.iter().filter(|(b, a)| a > &(b * 1.005)).count();
        println!(
            "overall {:+.2} (negative is better: mean of ±√(% change) per amp; worse by over 0.5 % on {worse} of {} amps, counted twice)",
            fit_set::overall_change(&amps),
            amps.len()
        );
    }
    if let Some(path) = save {
        std::fs::write(path, rows).with_context(|| format!("writing {}", path.display()))?;
    }
    Ok(())
}

fn run_fit(args: FitArgs) -> Result<()> {
    let setup = fit::Setup {
        archetype: args.archetype.into(),
        channel: args.channel.into(),
        jumped: args.jumped,
        vintage: args.vintage,
        bright: BrightArg::Off.into(),
        structure: false,
        boost: false,
        speaker_load: !args.no_speaker_load,
        oversampling: Factor::from_ratio(args.oversampling).expect("validated by clap"),
    };
    let phrase = match (&args.di, &args.reference) {
        (Some(di), Some(reference)) => {
            let (di, rate) = read_mono(di)?;
            let (theirs, their_rate) = read_mono(reference)?;
            let take = |x: Vec<f32>, r: u32| {
                let n = ((args.seconds * r as f64) as usize).min(x.len());
                x[..n].to_vec()
            };
            let reference = fit::Phrase::analyse(&take(theirs, their_rate), their_rate);
            Some((take(di, rate), rate, reference))
        }
        _ => None,
    };
    let probe = match &args.probe_reference {
        Some(path) => {
            let (x, rate) = read_mono(path)?;
            if rate != probe::RATE {
                bail!(
                    "{} is at {rate} Hz: the test signal is at 48 kHz",
                    path.display()
                );
            }
            Some(probe::Profile::analyse(&x)?)
        }
        None => None,
    };
    if phrase.is_none() && probe.is_none() {
        bail!("give --di and --reference, or --probe-reference, or both");
    }
    let free = args
        .free
        .split(',')
        .map(|n| fit::Param::parse(n.trim()).with_context(|| format!("unknown parameter {n}")))
        .collect::<Result<Vec<_>>>()?;
    let mut start = fit::Values::defaults(setup.archetype, setup.channel);
    for entry in &args.start {
        let (name, value) = entry.split_once('=').context("--start takes name=value")?;
        let param = fit::Param::parse(name).with_context(|| format!("unknown parameter {name}"))?;
        start.set(
            param,
            value
                .parse()
                .with_context(|| format!("not a number: {value}"))?,
        );
    }
    let target = fit::Target { phrase, probe };
    let (best, score) = fit::search(&setup, &target, start, &free)?;
    println!(
        "best: {}
  {}",
        best.describe(&setup),
        score.describe()
    );
    Ok(())
}

fn render(args: Args) -> Result<()> {
    let (samples, sample_rate) = read_mono(&args.input)?;
    let at = |secs: Option<f64>, default: usize| {
        secs.map_or(default, |s| {
            ((s.max(0.0) * sample_rate as f64) as usize).min(samples.len())
        })
    };
    let (from, to) = (at(args.start, 0), at(args.end, samples.len()));
    if from >= to {
        bail!("--start must be before --end and inside the file");
    }
    let samples = samples[from..to].to_vec();

    let mut amp = Amp::new(sample_rate as f32);
    amp.set_oversampling(Factor::from_ratio(args.oversampling).expect("validated by clap"));
    if args.speaker_peak.is_some() || args.speaker_coil.is_some() {
        let archetype = args.archetype.into();
        let mut chain = Chain::for_channel(archetype, args.channel.into());
        if let Some(ohms) = args.speaker_peak {
            chain.power.speaker = chain.power.speaker.with_peak(ohms);
        }
        if let Some(mh) = args.speaker_coil {
            chain.power.speaker = chain.power.speaker.with_inductance(mh * 1e-3);
        }
        amp.set_tuning(archetype, Some(chain));
    }
    if let Some(Circuit::JvmOd1) = args.circuit {
        amp.set_tuning(args.archetype.into(), Some(Chain::JVM_OD1));
    }
    let controls = Controls {
        archetype: args.archetype.into(),
        channel: args.channel.into(),
        gain: args.gain / 10.0,
        bass: args.bass / 10.0,
        mid: args.mid / 10.0,
        treble: args.treble / 10.0,
        presence: args.presence / 10.0,
        master: args.master / 10.0,
        lead_drive: args.lead_drive / 10.0,
        eq_db: std::array::from_fn(|i| args.eq.get(i).copied().unwrap_or(0.0)),
        input_db: args.input_gain_db,
        output_db: args.output_db,
        speaker_load: !args.no_speaker_load,
        jumped: args.jumped,
        vintage: args.vintage,
        tube_rectifier: args.tube_rectifier,
        structure: args.structure,
        boost: args.boost,
        resonance: args.resonance / 10.0,
        bright: args.bright.into(),
        low_input: args.low_input,
        overdrive: OverdriveControls {
            on: args.od,
            kind: args.od_type.into(),
            drive: args.od_drive / 10.0,
            tone: args.od_tone / 10.0,
            bass: args.od_bass / 10.0,
            level: args.od_level / 10.0,
        },
        ..Controls::default()
    };
    amp.set_controls(controls);
    amp.reset();
    let mut pedal = Pedal::new(sample_rate as f32);
    pedal.set_oversampling(amp.oversampling());
    pedal.set_controls(controls.overdrive, controls.input_db);
    pedal.reset();

    let mut out = samples;
    for block in out.chunks_mut(BLOCK) {
        pedal.process(block);
        amp.process(block);
    }

    if let Some(path) = &args.ir {
        let (ir, ir_rate) = read_mono(path)?;
        let ir = amp_core::prepare_ir(ir, ir_rate, sample_rate)?;
        out = cab::convolve(&out, &ir);
        eprintln!("cabinet: {} ({} samples)", path.display(), ir.len());
    }

    let mut right = args.stereo.then(|| out.clone());
    if let Some(kind) = args.delay {
        let mut delay = [(); 2].map(|()| Delay::new(sample_rate as f32));
        let c = DelayControls {
            on: true,
            kind: kind.into(),
            time_ms: args.delay_time,
            feedback: args.delay_feedback / 10.0,
            tone: args.delay_tone / 10.0,
            mix: args.delay_mix / 10.0,
            heads: [1, 2, 3].map(|h| args.delay_heads.contains(&h)),
            ping_pong: args.delay_ping_pong,
        };
        for d in &mut delay {
            d.set_controls(c);
            d.reset();
        }
        // Room for the last repeats to ring out.
        out.extend(std::iter::repeat_n(0.0, 2 * sample_rate as usize));
        if let Some(r) = &mut right {
            r.resize(out.len(), 0.0);
            for (l, r) in out.chunks_mut(BLOCK).zip(r.chunks_mut(BLOCK)) {
                Delay::process_stereo(&mut delay, l, r);
            }
        } else {
            for block in out.chunks_mut(BLOCK) {
                delay[0].process(block);
            }
        }
    }

    if let Some(kind) = args.modulation {
        let mut modulation = [(); 2].map(|()| Modulation::new(sample_rate as f32));
        let c = ModulationControls {
            on: true,
            kind: kind.into(),
            rate_hz: args.mod_rate,
            depth: args.mod_depth / 10.0,
            tone: args.mod_tone / 10.0,
            mix: args.mod_mix / 10.0,
            switch: args.mod_switch,
            invert: args.mod_invert,
            volume: args.mod_volume / 10.0,
        };
        for m in &mut modulation {
            m.set_controls(c);
            m.reset();
        }
        if let Some(r) = &mut right {
            for (l, r) in out.chunks_mut(BLOCK).zip(r.chunks_mut(BLOCK)) {
                Modulation::process_stereo(&mut modulation, l, r);
            }
        } else {
            for block in out.chunks_mut(BLOCK) {
                modulation[0].process(block);
            }
        }
    }

    if let Some(kind) = args.reverb {
        let mut reverb = Reverb::new(sample_rate as f32);
        reverb.set_controls(ReverbControls {
            on: true,
            kind: kind.into(),
            decay: args.rev_decay / 10.0,
            tone: args.rev_tone / 10.0,
            mix: args.rev_mix / 10.0,
        });
        reverb.reset();
        let tail = (reverb.rt60() as f64 * sample_rate as f64) as usize;
        out.resize(out.len() + tail, 0.0);
        let mut r = right.take().unwrap_or_else(|| out.clone());
        r.resize(out.len(), 0.0);
        for (l, r) in out.chunks_mut(BLOCK).zip(r.chunks_mut(BLOCK)) {
            reverb.process_stereo(l, r);
        }
        right = Some(r);
    }

    if let Some(target_db) = args.normalize {
        let rms = (out.iter().map(|&v| (v as f64).powi(2)).sum::<f64>() / out.len().max(1) as f64)
            .sqrt() as f32;
        let peak = out.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        if rms > 0.0 {
            let gain = (10f32.powf(target_db / 20.0) / rms).min(10f32.powf(-1.0 / 20.0) / peak);
            out.iter_mut().for_each(|v| *v *= gain);
            if let Some(r) = &mut right {
                r.iter_mut().for_each(|v| *v *= gain);
            }
        }
    }

    let peak = match &right {
        Some(r) => {
            write_stereo(&args.output, &out, r, sample_rate)?;
            r.iter().fold(0.0f32, |m, s| m.max(s.abs()))
        }
        None => {
            write_mono(&args.output, &out, sample_rate)?;
            0.0
        }
    };
    let peak = out.iter().fold(peak, |m, s| m.max(s.abs()));
    eprintln!(
        "{} → {} ({} samples, {} Hz, peak {:.1} dBFS)",
        args.input.display(),
        args.output.display(),
        out.len(),
        sample_rate,
        20.0 * peak.max(1e-9).log10()
    );
    if peak > 1.0 {
        eprintln!(
            "peak above 0 dBFS: the float WAV keeps it, but lower --output-db before playback"
        );
    }
    Ok(())
}

fn read_mono(path: &Path) -> Result<(Vec<f32>, u32)> {
    amp_ir::read_mono(path).map_err(|e| anyhow::anyhow!("cannot read {}: {e}", path.display()))
}

fn write_mono(path: &Path, samples: &[f32], sample_rate: u32) -> Result<()> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)?;
    }
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(path, spec)
        .with_context(|| format!("cannot write {}", path.display()))?;
    for &s in samples {
        writer.write_sample(s)?;
    }
    writer.finalize()?;
    Ok(())
}

fn write_stereo(path: &Path, left: &[f32], right: &[f32], sample_rate: u32) -> Result<()> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)?;
    }
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(path, spec)
        .with_context(|| format!("cannot write {}", path.display()))?;
    for (&l, &r) in left.iter().zip(right) {
        writer.write_sample(l)?;
        writer.write_sample(r)?;
    }
    writer.finalize()?;
    Ok(())
}

/// A plain 24-bit PCM WAV (format tag 1). hound writes 24 bits as WAVE_FORMAT_EXTENSIBLE, which
/// some readers (NAM's own tools among them) refuse; the test signal must load everywhere.
fn write_pcm24(path: &Path, samples: &[f32], sample_rate: u32) -> Result<()> {
    let data_len = samples.len() as u32 * 3;
    let mut bytes = Vec::with_capacity(44 + data_len as usize);
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes()); // PCM
    bytes.extend_from_slice(&1u16.to_le_bytes()); // mono
    bytes.extend_from_slice(&sample_rate.to_le_bytes());
    bytes.extend_from_slice(&(sample_rate * 3).to_le_bytes());
    bytes.extend_from_slice(&3u16.to_le_bytes());
    bytes.extend_from_slice(&24u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data_len.to_le_bytes());
    for &s in samples {
        let v = (s.clamp(-1.0, 1.0) as f64 * 8_388_607.0).round() as i32;
        bytes.extend_from_slice(&v.to_le_bytes()[..3]);
    }
    std::fs::write(path, bytes).with_context(|| format!("cannot write {}", path.display()))
}
