//! `.nam` files (Neural Amp Modeler captures): reading them, and setting their level so that they
//! can stand in for one of our amps.
//!
//! A capture knows neither volts nor loudness: the file may say what its full scale was at the
//! guitar's input, and little else. So the input comes from that (or a usual value) and the
//! output from how loud the capture plays a test guitar.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use amp_core::nam::{Activation, ArrayShape, LayerShape};
use amp_core::{FilterControls, Loudness, Nam, NamControls, OutFilters, WaveNet};
use serde::Deserialize;
use serde_json::Value;

use crate::{FileShared, Unit};

/// The rate of a network that does not say its own.
const NET_RATE: f64 = 48_000.0;
/// Input level taken for a capture that does not declare one, in dBu for a full-scale sine: what
/// the NAM plugin takes too.
const USUAL_DBU: f64 = 12.0;

#[derive(Deserialize)]
struct Config {
    layers: Vec<Layers>,
    head: Option<Value>,
    condition_dsp: Option<Value>,
}

#[derive(Deserialize)]
struct Layers {
    input_size: usize,
    condition_size: usize,
    channels: usize,
    bottleneck: Option<usize>,
    kernel_size: Option<usize>,
    kernel_sizes: Option<Vec<usize>>,
    dilations: Vec<usize>,
    activation: Value,
    /// A1's head, then A2's.
    head_size: Option<usize>,
    #[serde(default)]
    head_bias: bool,
    head: Option<Head>,
    /// Everything else, to be sure that what we do not run is off.
    #[serde(flatten)]
    rest: BTreeMap<String, Value>,
}

#[derive(Deserialize)]
struct Head {
    out_channels: usize,
    kernel_size: usize,
    bias: bool,
    head_dilation: Option<usize>,
}

const UNKNOWN: &str = "this kind of capture is not supported yet";

fn activation(v: &Value) -> Result<Activation, &'static str> {
    let name = v.as_str().or_else(|| v.get("type")?.as_str());
    match name {
        Some("Tanh" | "Fasttanh") => Ok(Activation::Tanh),
        Some("ReLU") => Ok(Activation::Leaky(0.0)),
        Some("LeakyReLU") => {
            let slope = v.get("negative_slope").and_then(Value::as_f64);
            Ok(Activation::Leaky(slope.unwrap_or(0.01) as f32))
        }
        _ => Err(UNKNOWN),
    }
}

/// Item `i` of a list, or the one value given for all.
fn each(v: &Value, i: usize) -> &Value {
    v.as_array().map_or(v, |list| list.get(i).unwrap_or(v))
}

impl Layers {
    fn shape(&self) -> Result<ArrayShape, &'static str> {
        let off = |v: &Value| match v {
            Value::Object(o) => o.get("active") == Some(&Value::Bool(false)),
            v => *v == Value::Bool(false) || v.is_null(),
        };
        let plain = self.rest.iter().all(|(key, v)| match key.as_str() {
            "gated" | "head1x1" => off(v),
            key if key.ends_with("_film") => off(v),
            "gating_mode" => (0..self.dilations.len()).all(|i| each(v, i) == "none"),
            "layer1x1" => v["active"] == true && v["groups"] == 1,
            "groups_input" | "groups_input_mixin" => v == 1,
            _ => true,
        });
        let head = self.head.as_ref();
        if !plain
            || self.condition_size != 1
            || self.bottleneck.is_some_and(|b| b != self.channels)
            || head.is_some_and(|h| h.head_dilation.is_some_and(|d| d != 1))
        {
            return Err(UNKNOWN);
        }
        let layers = self.dilations.iter().enumerate().map(|(i, &dilation)| {
            let kernels = self.kernel_sizes.as_ref();
            let kernel = kernels.map_or(self.kernel_size, |k| k.get(i).copied());
            Ok(LayerShape {
                kernel: kernel.ok_or(UNKNOWN)?,
                dilation,
                activation: activation(each(&self.activation, i))?,
            })
        });
        Ok(ArrayShape {
            inputs: self.input_size,
            channels: self.channels,
            layers: layers.collect::<Result<_, &'static str>>()?,
            head: head
                .map(|h| h.out_channels)
                .or(self.head_size)
                .ok_or(UNKNOWN)?,
            head_kernel: head.map_or(1, |h| h.kernel_size),
            head_bias: head.map_or(self.head_bias, |h| h.bias),
        })
    }
}

/// The network of a file and its sample rate. A file with the same capture in several sizes (A2)
/// gives the largest, the most faithful.
fn network(file: &Value) -> Result<(WaveNet, f64), String> {
    match file["architecture"].as_str() {
        Some("SlimmableContainer") => {
            let sizes = file["config"]["submodels"].as_array().ok_or(UNKNOWN)?;
            let size = |s: &Value| s["max_value"].as_f64().unwrap_or(0.0);
            let largest = sizes.iter().max_by(|a, b| size(a).total_cmp(&size(b)));
            let model = &largest.ok_or(UNKNOWN)?["model"];
            // Only one level: a container in a container could nest without end.
            if model["architecture"] != "WaveNet" {
                return Err(UNKNOWN.into());
            }
            network(model)
        }
        Some("WaveNet") => {
            let config = Config::deserialize(&file["config"]).map_err(|e| e.to_string())?;
            if config.head.is_some() || config.condition_dsp.is_some() {
                return Err(UNKNOWN.into());
            }
            let shapes = config.layers.iter().map(Layers::shape);
            let shapes = shapes.collect::<Result<Vec<_>, _>>()?;
            let weights = Vec::<f32>::deserialize(&file["weights"]).map_err(|e| e.to_string())?;
            let rate = file["sample_rate"].as_f64().unwrap_or(NET_RATE);
            if !(8_000.0..=384_000.0).contains(&rate) {
                return Err(UNKNOWN.into());
            }
            Ok((WaveNet::new(&shapes, &weights)?, rate))
        }
        _ => Err(UNKNOWN.into()),
    }
}

/// A capture as the NAM block plays it: the network and the gains that make it one of the chain.
pub struct Capture {
    nam: Nam,
    /// From volts at the guitar's input to the network's full scale.
    from_volts: f32,
    /// What brings it to our amps' loudness, or a pedal to the loudness it gets.
    level: f32,
    /// It gives the guitar's signal to an amp, as our pedals do.
    pedal: bool,
}

impl Unit for Capture {
    fn process(&mut self, block: &mut [f32]) {
        self.nam.process(block);
    }
    fn reset(&mut self) {
        self.nam.reset();
    }
}

impl Capture {
    /// Whether it stands in for an amp, so that Input drives it and Output is its volume.
    pub(crate) fn is_amp(&self) -> bool {
        !self.pedal
    }

    /// `input_db` is the chain's Input, from the interface's level to volts; `output_db` is the
    /// amp's Output, which an amp's capture follows. Real-time safe.
    pub fn set_controls(&mut self, c: NamControls, input_db: f32, output_db: f32) {
        let gain = |db: f32| 10f32.powf(db / 20.0);
        // A pedal's output goes back to the interface's level: the amp after it has its own Input.
        let after = if self.pedal { -input_db } else { output_db };
        self.nam.set_gains(
            self.from_volts * gain(input_db + c.input_db),
            self.level * gain(c.output_db + after),
        );
    }
}

/// Read a file for a stream at `sample_rate`, with a line on its input level. Plays the test
/// guitar through it, a fraction of a second: not for the audio thread.
pub fn load(path: &Path, sample_rate: u32) -> Result<(Capture, String), String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let file: Value =
        serde_json::from_slice(&bytes).map_err(|_| "not a .nam file, or damaged".to_string())?;
    let (mut net, rate) = network(&file)?;
    let about = &file["metadata"];
    let declared = about["input_level_dbu"].as_f64();
    let declared = declared.filter(|dbu| (-40.0..=60.0).contains(dbu));
    let dbu = declared.unwrap_or(USUAL_DBU);
    // 0 dBu is 0.775 V RMS; full scale is a sine's peak.
    let full_scale = 0.6f64.sqrt() * 10f64.powf(dbu / 20.0) * std::f64::consts::SQRT_2;
    let from_volts = (1.0 / full_scale) as f32;
    let pedal = about["gear_type"] == "pedal";

    let guitar = test_guitar(rate as f32);
    let mut heard: Vec<f32> = guitar.iter().map(|v| v * from_volts).collect();
    net.process(&mut heard);
    net.reset();
    let target = if pedal {
        loudness(guitar, rate as f32).unwrap_or(AMP_LUFS)
    } else {
        AMP_LUFS
    };
    // Weights beyond an f32 make it infinite.
    let level = match loudness(heard, rate as f32).filter(|lufs| lufs.is_finite()) {
        Some(lufs) => 10f64.powf((target - lufs) / 20.0) as f32,
        None => return Err("the capture gives no sound".into()),
    };
    let status = match declared {
        Some(dbu) => format!("Input level {dbu:.1} dBu, from the file"),
        None => format!("Input level not in the file: {USUAL_DBU:.0} dBu assumed, trim with Input"),
    };
    let nam = Nam::new(net, rate as f32, sample_rate as f32);
    let capture = Capture {
        nam,
        from_volts,
        level,
        pedal,
    };
    Ok((capture, status))
}

/// Our amps' loudness on the test guitar with the knobs at 5. On a real DI they give -27 LUFS
/// (`docs/DESIGN.md`, "Settings per style"); this is where captures brought to that level land.
const AMP_LUFS: f64 = -25.8;

/// Three seconds of guitar, in volts: two power chords, single notes and a chord, soft and hard.
/// Chosen among a dozen like it because the captures' loudness on it follows best their
/// loudness on a real DI (within 0.9 dB RMS over 64 amps).
fn test_guitar(rate: f32) -> Vec<f32> {
    const PEAK: f32 = 0.5;
    const NOTES: [(&[f32], f32); 6] = [
        (&[82.4, 123.5, 164.8], 1.0),
        (&[110.0], 0.5),
        (&[110.0, 164.8, 220.0, 277.2, 329.6], 0.7),
        (&[220.0], 0.6),
        (&[82.4, 123.5, 164.8], 0.3),
        (&[146.8, 220.0, 293.7], 1.0),
    ];
    let mut out = Vec::new();
    for (strings, strength) in NOTES {
        let mut note = vec![0.0f32; (rate * 0.5) as usize];
        for (k, hz) in strings.iter().enumerate() {
            for h in (1..40).take_while(|&h| hz * (h as f32) < 5_000.0) {
                let partial = h as f32;
                let step = std::f32::consts::TAU * hz * partial / rate;
                let size = partial.powf(-0.6);
                let decay = (2.0 + 0.3 * partial) / rate;
                // Spread phases, so that the partials do not add up to a click.
                let phase = (h * h * 7 + k * 3) as f32;
                for (i, v) in note.iter_mut().enumerate() {
                    let i = i as f32;
                    *v += (step * i + phase).sin() * size * (-decay * i).exp();
                }
            }
        }
        let peak = note.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        let attack = rate * 1e-3;
        out.extend(
            note.iter()
                .enumerate()
                .map(|(i, v)| v / peak * PEAK * strength * (i as f32 / attack).min(1.0)),
        );
    }
    out
}

/// Loudness through a rough cabinet, so that fizz no speaker plays does not count.
fn loudness(mut x: Vec<f32>, rate: f32) -> Option<f64> {
    let mut speaker = OutFilters::new(rate);
    speaker.set_controls(FilterControls {
        high_pass: true,
        high_pass_hz: 90.0,
        low_pass: true,
        low_pass_hz: 4_500.0,
    });
    speaker.reset();
    speaker.process(&mut x);
    let mut meter = Loudness::new(rate);
    meter.feed(&x);
    meter.lufs()
}

pub type NamShared = FileShared<Capture>;

impl NamShared {
    /// Load capture `name` (or nothing, if empty) and offer it to the audio thread. Runs on the
    /// GUI thread.
    pub fn select(&self, dir: &Path, name: &str) {
        self.offer(self.load(dir, name));
    }

    /// Capture `name` for the stream's rate, if any; the status says how it went.
    pub fn load(&self, dir: &Path, name: &str) -> Option<Box<Capture>> {
        self.open(name, |rate| load(&dir.join(name), rate))
    }
}

/// The folder of the captures, next to the IR folder: `~/Music/Oxidize Amps/NAM`, or
/// `AMP_SIM_NAM_DIR` if set.
pub fn nam_dir() -> PathBuf {
    std::env::var_os("AMP_SIM_NAM_DIR").map_or_else(|| crate::music_dir("NAM"), PathBuf::from)
}

/// The `.nam` files in `dir` and in its folders, as `folder/file.nam`, sorted by name. Creates
/// `dir` if it is missing.
pub fn list_nams(dir: &Path) -> Vec<String> {
    let mut names = crate::list_files(dir, ".nam");
    let folders = std::fs::read_dir(dir).into_iter().flatten().flatten();
    for folder in folders.filter(|e| e.file_type().is_ok_and(|t| t.is_dir())) {
        if let Ok(name) = folder.file_name().into_string() {
            let files = crate::list_files(&folder.path(), ".nam");
            names.extend(files.iter().map(|f| format!("{name}/{f}")));
        }
    }
    names.sort_by_key(|n| n.to_lowercase());
    names
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Rig, RigControls};
    use amp_ui::{BlockId, BlockKind, Grid};

    /// A folder with one network of one layer, `name`, that only changes the level.
    fn folder(test: &str, name: &str, metadata: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nam-{test}-{}", std::process::id()));
        let file = dir.join(name);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let text = format!(
            r#"{{"architecture": "WaveNet", "sample_rate": 48000, "metadata": {metadata},
            "config": {{"head": null, "layers": [{{"input_size": 1, "condition_size": 1,
            "channels": 1, "head_size": 1, "kernel_size": 1, "dilations": [1], "gated": false,
            "activation": {{"type": "LeakyReLU", "negative_slope": 1.0}}, "head_bias": false}}]}},
            "weights": [1.0, 0.5, 0.0, 0.0, 0.0, 0.0, 1.0, 0.9]}}"#
        );
        std::fs::write(file, text).unwrap();
        dir
    }

    fn heard(capture: &mut Capture, input_db: f32) -> f64 {
        capture.set_controls(NamControls::default(), input_db, 0.0);
        let to_interface = 10f32.powf(-input_db / 20.0);
        let guitar = test_guitar(48_000.0);
        let mut x: Vec<f32> = guitar.iter().map(|v| v * to_interface).collect();
        capture.process(&mut x);
        loudness(x, 48_000.0).unwrap()
    }

    /// An amp's capture is as loud as our amps; a pedal's gives back the guitar's own level, at
    /// the interface's scale.
    #[test]
    fn captures_come_at_the_level_of_what_they_stand_in_for() {
        let dir = folder("amp", "a.nam", r#"{"input_level_dbu": 18.0}"#);
        let (mut amp, status) = load(&dir.join("a.nam"), 48_000).unwrap();
        assert!((heard(&mut amp, 12.0) - AMP_LUFS).abs() < 0.1);
        assert!(status.contains("18.0 dBu, from the file"), "{status}");
        std::fs::remove_dir_all(dir).unwrap();

        let dir = folder("pedal", "a.nam", r#"{"gear_type": "pedal"}"#);
        let (mut pedal, status) = load(&dir.join("a.nam"), 48_000).unwrap();
        let guitar = loudness(test_guitar(48_000.0), 48_000.0).unwrap();
        assert!((heard(&mut pedal, 12.0) - (guitar - 12.0)).abs() < 0.1);
        assert!(status.contains("12 dBu assumed"), "{status}");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn what_we_cannot_play_is_refused() {
        let dir = folder("refused", "a.nam", "{}");
        let file = dir.join("a.nam");
        let good = std::fs::read_to_string(&file).unwrap();
        for (from, to) in [
            ("WaveNet", "LSTM"),
            ("\"gated\": false", "\"gated\": true"),
            ("0.9]", "0.9, 1.0]"),
            ("0.9]", "0.0]"),
            ("0.9]", "1e39]"),
            ("\"kernel_size\": 1", "\"kernel_size\": 0"),
            ("\"dilations\": [1]", "\"dilations\": [0]"),
            ("{", ""),
        ] {
            assert!(good.contains(from));
            std::fs::write(&file, good.replacen(from, to, 1)).unwrap();
            assert!(load(&file, 48_000).is_err(), "{to}");
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// From the file in a folder to the sound, only with the block on.
    #[test]
    fn the_nam_block_plays_its_file() {
        let dir = folder("rig", "Drive/a.nam", "{}");
        assert_eq!(list_nams(&dir), ["Drive/a.nam"]);
        let shared = NamShared::default();
        shared.restart(48_000);
        let mut rig = Rig::new(48_000.0);
        shared.select(&dir, "Drive/a.nam");
        rig.nams[0].take_new(&shared);
        std::fs::remove_dir_all(dir).unwrap();

        let mut grid = Grid::default();
        for col in 0..grid.cols() {
            grid.remove(0, col);
        }
        assert!(grid.place(BlockId::new(BlockKind::Nam, 0), 0, 0));
        let mut run = |on, output_db: f32| {
            let mut c = RigControls::default();
            // The window's Output, half of the gain asked for.
            c.amps[0].output_db = output_db / 2.0;
            c.nams[0] = NamControls {
                on,
                input_db: 0.0,
                output_db: output_db / 2.0,
            };
            rig.set_controls(&c);
            let mut x = vec![0.1; 9_600];
            for block in x.chunks_mut(480) {
                rig.process(&grid, block, None);
            }
            x[9_599]
        };
        assert!((run(false, 0.0) - 0.1).abs() < 1e-6);
        let on = run(true, 0.0);
        assert!((on - 0.1).abs() > 0.01);
        assert!((run(true, 6.0) / on - 1.995).abs() < 0.01);
    }
}
