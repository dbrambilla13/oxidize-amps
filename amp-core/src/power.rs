//! Power amp: phase inverter, push-pull pentodes into the output transformer, negative feedback
//! and presence.
//!
//! ```text
//!  drive ─(−)─ PI ─┬─ +a ─C─┬─ grid A ─ pentodes A ─┐
//!          ▲       │        Rbias                     ├─ output transformer ─ load
//!          │       └─ −a ─C─┬─ grid B ─ pentodes B ─┘
//!          │                Rbias
//!          └──── β · feedback network ◄────────────── output
//! ```
//!
//! - The phase inverter is a 12AX7 long-tailed pair, solved beforehand into a table. Its plates have
//!   their own impedance, so they are solved together with the power grids that load them, and the
//!   capacitors of its two grids charge on loud notes and move its bias.
//! - Each side's coupling capacitor charges when its power grids draw current, which shifts the
//!   bias after a loud passage (blocking) and recovers through the bias resistor.
//! - The pentodes are in `pentode.rs`, fitted to their datasheets' curves. Their plates swing
//!   against the load reflected through an ideal centre-tapped transformer, `Raa / 4` per half;
//!   when a plate falls to the knee the current stops growing and the output flattens.
//! - Fixed bias holds a set idle current; cathode bias lets the shared cathode voltage rise with
//!   the average current, so the stage compresses on long loud notes.
//! - Feedback takes the output back to the phase inverter in the same sample, solved with the
//!   secant method, through each amp's own network: Presence and Resonance are its pots
//!   (`feedback.rs`). Without feedback (British Chime), presence opens the Cut filter on the
//!   phase inverter's output instead.
//! - The supply sags: the rectifier charges the reservoir capacitor through its source
//!   resistance while the power tubes draw from it, so B+ and the screens fall on loud chords.
//! - The output transformer's primary inductance sits across the load. It rolls off the lowest
//!   bass and, past its flux limit, its core saturates: on loud low notes the magnetising current
//!   takes the plates' current and the output flattens.
//! - The load is a resistor or a loudspeaker: a voice coil (resistance and inductance) in series
//!   with the cone's resonance (a parallel RLC), seen through the output transformer.

use std::f64::consts::{PI, TAU};
use std::sync::{Mutex, PoisonError};

use crate::feedback::{FeedbackNetwork, FeedbackValues};
use crate::inverter::Swing;
use crate::pentode::softplus_sigmoid;
use crate::{InverterValues, Pentode, PhaseInverter, Taper};

const NEWTON_ITER: usize = 12;
/// Newton's last step, in volts, on grids and plates that swing tens to hundreds: the error left
/// is about its square.
const TOL: f64 = 1e-3;
/// The feedback loop is solved to `LOOP_TOL_ABS + LOOP_TOL_REL · |output|` volts: tight near
/// rest, where a fixed error would hum as a faint noise floor, and loose on big swings, where a
/// millivolt on hundreds of volts is nothing.
const LOOP_TOL_ABS: f64 = 1e-4;
const LOOP_TOL_REL: f64 = 1e-3;
/// Most samples settle in two evaluations; a tube cutting off can take a few bisections.
const LOOP_ITER: usize = 60;
/// The longest step of the output, in volts: the tubes' slopes say nothing further away.
const MAX_STEP: f64 = 100.0;
/// The screens have settled when a step moves them less than this, in volts.
const SCREEN_TOL: f64 = 1e-2;
/// Grid–cathode conductance of a power tube once its grid passes the cathode.
const GRID_SIEMENS: f64 = 1.0 / 1_500.0;
const GRID_SOFTNESS: f64 = 10.0;
/// What a pair of power tubes' grids and the Miller effect put across each bias resistor: 33 to
/// 55 pF from the datasheets of the 6L6GC, EL84 and EL34. It rounds the inverter's edges.
const GRID_FARADS: f64 = 50e-12;

/// Smooth grid current of a power tube and its derivative.
#[inline]
fn grid_current(vgk: f64) -> (f64, f64) {
    let (sp, sg) = softplus_sigmoid(GRID_SOFTNESS * vgk);
    (GRID_SIEMENS * sp / GRID_SOFTNESS, GRID_SIEMENS * sg)
}

/// Power supply: rectifier and reservoir capacitor. The unloaded voltage is set so that B+ sits
/// at its nominal value at idle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Supply {
    /// The mains transformer as its high-voltage winding shows it, in ohms: in series with the
    /// rectifier while it conducts.
    pub winding_r: f64,
    /// Volts the rectifier takes at 1 A, from its datasheet; they grow as the current's power 2/3.
    /// 0 for silicon diodes, whose volt or two is part of the winding's.
    pub rectifier: f64,
    /// Reservoir capacitor, in farads.
    pub reservoir_c: f64,
    /// Choke and filter capacitor between the reservoir and the screens; `None`: the screens
    /// hang on the reservoir.
    pub choke: Option<Choke>,
    /// Time constants, in seconds, of the dropping resistors and filter capacitors that feed the
    /// phase inverter and the preamp's last stage from the screen node: they follow its sag that slowly.
    pub inverter_tau: f64,
    pub preamp_tau: f64,
}

/// 17 V a plate at 225 mA.
const GZ34: f64 = 46.0;
/// Two in parallel, each 50 V a plate at 275 mA (5U4-GB).
const TWO_5U4: f64 = 74.5;

const MAINS_HZ: f64 = 60.0;

/// What a full-wave rectifier delivers to the reservoir on average over a mains cycle, against the
/// reservoir's average voltage. It only conducts near the peaks, where the winding stands above the
/// reservoir, so the current grows faster than those volts. The reservoir's ripple counts here (a
/// loaded supply sags more with it), but not in the sound, on purpose.
#[derive(Clone, Copy)]
struct Rectifier {
    peak: f64,
    /// Average amps every `peak / 2 / SEGMENTS` volts below the peak.
    amps: [f64; Self::SEGMENTS + 1],
}

/// Half a mains cycle of ripple, zero on average: where the next solve starts.
type Ripple = [f64; 64];

impl Rectifier {
    const SEGMENTS: usize = 64;

    /// Average current for a winding's `peak` and a reservoir at `volts` on average.
    fn average(peak: f64, volts: f64, supply: &Supply, drop: f64, ripple: &mut Ripple) -> f64 {
        let n = ripple.len() as f64;
        let volts_per_amp = 0.5 / MAINS_HZ / n / supply.reservoir_c;
        let mut mean = 0.0;
        for _ in 0..8 {
            let mut amps = [0.0; 64];
            for (k, (i, r)) in amps.iter_mut().zip(&*ripple).enumerate() {
                let above = peak * (PI * (k as f64 + 0.5) / n).sin() - volts - r;
                *i = Self::current(above, supply.winding_r, drop);
            }
            let last = mean;
            mean = amps.iter().sum::<f64>() / n;
            let (mut v, mut sum) = (0.0, 0.0);
            let next = amps.map(|i| {
                v += (i - mean) * volts_per_amp;
                sum += v;
                v - 0.5 * (i - mean) * volts_per_amp
            });
            for (r, next) in ripple.iter_mut().zip(next) {
                *r += 0.6 * (next - sum / n - *r);
            }
            if (mean - last).abs() < 1e-4 * mean {
                break;
            }
        }
        mean
    }

    /// Current with `above` volts on the winding's resistance and the rectifier.
    #[inline]
    fn current(above: f64, winding_r: f64, drop: f64) -> f64 {
        if above <= 0.0 {
            return 0.0;
        }
        if drop == 0.0 {
            return above / winding_r;
        }
        // above = winding_r·i + drop·i^(2/3), with x = i^(1/3): Newton comes down from above.
        let mut x = (above / winding_r).cbrt().min((above / drop).sqrt());
        for _ in 0..3 {
            let f = (winding_r * x + drop) * x * x - above;
            x -= f / ((3.0 * winding_r * x + 2.0 * drop) * x);
        }
        x * x * x
    }

    /// The peak that holds the reservoir at `volts` with `amps` drawn.
    fn peak_for(volts: f64, amps: f64, supply: &Supply) -> f64 {
        let mut ripple: Ripple = [0.0; 64];
        let (mut lo, mut hi) = (volts, 1.5 * volts);
        for _ in 0..24 {
            let mid = 0.5 * (lo + hi);
            if Self::average(mid, volts, supply, supply.rectifier, &mut ripple) < amps {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        hi
    }

    fn new(peak: f64, supply: &Supply, drop: f64) -> Self {
        let step = 0.5 * peak / Self::SEGMENTS as f64;
        let mut ripple: Ripple = [0.0; 64];
        Self {
            peak,
            amps: std::array::from_fn(|n| {
                Self::average(peak, peak - n as f64 * step, supply, drop, &mut ripple)
            }),
        }
    }

    #[inline]
    fn charge(&self, volts: f64) -> f64 {
        let x = (self.peak - volts).max(0.0) * 2.0 * Self::SEGMENTS as f64 / self.peak;
        let n = (x as usize).min(Self::SEGMENTS - 1);
        let (a, b) = (self.amps[n], self.amps[n + 1]);
        a + (b - a) * (x - n as f64)
    }
}

/// An amp's rectifier, and the tubes that can take its place (the same without any). Building the two
/// takes most of a millisecond, so they are built once and shared.
pub struct Rectifiers {
    supply: Supply,
    tubes: Option<f64>,
    b_plus: f64,
    /// Drawn from it at idle.
    amps: f64,
    curves: [Rectifier; 2],
}

impl Rectifiers {
    /// Built the first time they are asked for and kept for the life of the process, like
    /// [`PhaseInverter::shared`]. Not for the audio thread.
    pub fn shared(values: &PowerValues) -> &'static Self {
        static BUILT: Mutex<Vec<&'static Rectifiers>> = Mutex::new(Vec::new());
        let mut built = BUILT.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(found) = built.iter().find(|r| r.serves(values)) {
            return found;
        }
        let new: &'static Self = Box::leak(Box::new(Self::new(values)));
        built.push(new);
        new
    }

    fn new(values: &PowerValues) -> Self {
        let (b_plus, supply) = (values.b_plus, values.supply);
        let (plates, screens) = values.idle_draw();
        let amps = plates + screens;
        let peak = Rectifier::peak_for(b_plus, amps, &supply);
        let mut curves = [Rectifier::new(peak, &supply, supply.rectifier); 2];
        if let Some(drop) = values.tube_rectifier {
            curves[1] = Rectifier::new(peak, &supply, drop);
        }
        // The table's straight lines pass a hair above the curve: B+ must not move at rest.
        let trim = amps / curves[0].charge(b_plus);
        for i in curves.iter_mut().flat_map(|r| &mut r.amps) {
            *i *= trim;
        }
        Self {
            supply,
            tubes: values.tube_rectifier,
            b_plus,
            amps,
            curves,
        }
    }

    /// Whether these are the ones for `values`.
    pub fn serves(&self, values: &PowerValues) -> bool {
        let (plates, screens) = values.idle_draw();
        self.supply == values.supply
            && self.tubes == values.tube_rectifier
            && self.b_plus == values.b_plus
            && self.amps == plates + screens
    }
}

/// Filter choke feeding the screen node and its capacitor.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Choke {
    pub henries: f64,
    /// Winding resistance, in ohms.
    pub ohms: f64,
    pub screen_c: f64,
}

/// Output transformer, plate to plate: a core whose inductance follows the flux, and what the
/// windings add.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Transformer {
    /// Primary inductance at the smallest levels, in henries.
    pub quiet_h: f64,
    /// The same at playing levels, where the iron's permeability is several times higher.
    pub primary_h: f64,
    /// Half-primary flux, in volt-seconds, at which the magnetising current has doubled.
    pub saturation: f64,
    /// Leakage inductance, in henries, and the resistance of both windings seen from the primary, in ohms.
    pub leakage_h: f64,
    pub winding_r: f64,
    /// Capacitance of the windings and the plates, in farads.
    pub shunt_c: f64,
}

/// Flux, as a share of [`Transformer::saturation`], past which the iron's permeability has risen: with it the
/// 50 W one has the 1750P's 22.65 H at 60 Hz and 10 V.
const QUIET_FLUX: f64 = 0.024;

impl Transformer {
    /// Marshall's 100 W: Hammond's 1750U, wound as the original (8.85 H at 1 kHz and 1 V, 7.97 mH, 32 Ω
    /// and 0.32 Ω at the 16 Ω tap). A full swing saturates it below about 45 Hz. At playing levels an
    /// output transformer has 5 to 10 times the inductance measured at 1 V (forty of them measured by
    /// Helmholtz, Music Electronics Forum): 7 here, for all.
    const MARSHALL_100W: Self = Self {
        quiet_h: 8.85,
        primary_h: 62.0,
        saturation: 300.0 / (TAU * 45.0),
        leakage_h: 7.97e-3,
        winding_r: 66.0,
        shunt_c: 1e-9,
    };

    /// Marshall's 50 W: Hammond's 1750N and 1750P.
    const MARSHALL_50W: Self = Self {
        quiet_h: 18.3,
        primary_h: 128.0,
        leakage_h: 12e-3,
        winding_r: 236.0,
        ..Self::MARSHALL_100W
    };

    /// The Twin's: Hammond's 1760W. The heaviest: a full swing saturates it only below about 30 Hz.
    const TWIN: Self = Self {
        quiet_h: 4.55,
        primary_h: 32.0,
        saturation: 320.0 / (TAU * 30.0),
        leakage_h: 1.28e-3,
        winding_r: 63.0,
        shunt_c: 1e-9,
    };

    /// The AC30's: Hammond's 1750V, and the capacitance of an original's output impedance (Zollner, fig.
    /// 10.5.20). Small for 30 W: a full swing saturates it below about 55 Hz.
    const AC30: Self = Self {
        quiet_h: 6.3,
        primary_h: 44.0,
        saturation: 280.0 / (TAU * 55.0),
        leakage_h: 5.14e-3,
        winding_r: 321.0,
        shunt_c: 0.63e-9,
    };

    /// Magnetising current through half the primary for flux `flux` (V·s), with its slope.
    /// Small fluxes find the iron's low initial permeability, then the current rises slower, and past
    /// the core's knee as the fifth power. No hysteresis.
    #[inline]
    fn magnetising(&self, flux: f64) -> (f64, f64) {
        let l = self.primary_h / 4.0;
        let r = flux / self.saturation;
        let r4 = (r * r) * (r * r);
        let knee = QUIET_FLUX * self.saturation;
        let extra = 4.0 / self.quiet_h - 1.0 / l;
        let bend = 1.0 / (1.0 + (flux / knee) * (flux / knee));
        let root = bend.sqrt();
        (
            flux / l * (1.0 + r4) + extra * flux * root,
            (1.0 + 5.0 * r4) / l + extra * bend * root,
        )
    }
}

/// The loudspeaker behind the windings' leakage and resistance, linear in the plates' voltage within
/// the sample. Backward Euler: leakage and capacitance resonate near 50 kHz, where trapezoids would ring on
/// every clipped edge and fold it back.
#[derive(Clone, Copy, Default)]
struct Windings {
    /// Current through them.
    i: f64,
    /// This sample's load at the secondary, and what the loudspeaker gets: `share · h + rest`.
    g: f64,
    j: f64,
    share: f64,
    rest: f64,
}

impl Windings {
    /// With load current `g · v − j` on the secondary, the plates' own: `g' · h − j'`.
    #[inline]
    fn load(&mut self, t: &Transformer, dt: f64, half: f64, g: f64, j: f64) -> (f64, f64) {
        // Half the primary: a quarter of the impedances, four times the capacitance.
        let l = t.leakage_h / 4.0 / dt;
        let own = 1.0 / (t.winding_r / 4.0 + l);
        let past = own * l * self.i;
        let total = own + g;
        (self.g, self.j) = (g, j);
        self.share = own / total;
        self.rest = (past + j) / total;
        let g_c = 4.0 * t.shunt_c / dt;
        (g * self.share + g_c, j - g * self.rest + g_c * half)
    }

    /// Take the plates' voltage; returns the loudspeaker's.
    #[inline]
    fn update(&mut self, half: f64) -> f64 {
        let out = self.share * half + self.rest;
        self.i = self.g * out - self.j;
        out
    }
}

/// Equivalent circuit of an 8 Ω guitar loudspeaker in its cabinet: voice coil `re` + two of
/// (inductance ∥ resistor) in series with the cone's resonance, `rm` ∥ `lm` ∥ `cm`. Above the
/// resonance the impedance rises with the voice coil's inductance, slower than an inductor's because
/// of the eddy currents in the iron: two sections follow that rise, and the resistors level it off at
/// the top, which also keeps the output solvable when the pentodes switch hard.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Speaker {
    pub re: f64,
    pub coil: [(f64, f64); 2],
    pub rm: f64,
    pub lm: f64,
    pub cm: f64,
}

const SPEAKER_NOMINAL: f64 = 8.0;

impl Speaker {
    /// Generic open-back combo: the cone resonates near its free-air value, 100 Hz with Q 3, with a
    /// peak of about 40 Ω.
    pub const OPEN_BACK: Speaker = Speaker::new(100.0, 35.0, 3.0);

    /// Generic closed 4x12. The trapped air stiffens the cones and raises the resonance to 118 Hz, the
    /// peak measured on a Marshall 1960B (Greenbacks resonate at 75 Hz in free air); cabinet
    /// losses keep the peak lower and broader: about 21 Ω with Q 2 (an estimate). The taller
    /// open-back peak swelled the fundamental of palm mutes for about 10 ms after the pick and
    /// softened the attack.
    pub const CLOSED_4X12: Speaker = Speaker::new(118.0, 15.0, 2.0);

    /// Closed 4x12 with four G12M, as [`crate::SimCab`] works it out.
    pub const GREEN_4X12: Speaker = Speaker::resonant(6.73, 1.0, 109.0, 2.1, 176e-6);

    /// Closed 4x12 with four Vintage 30s, likewise.
    pub const V30_4X12: Speaker = Speaker::resonant(7.3, 1.0, 106.0, 2.1, 143e-6);

    /// Open 2x12 with two C12N, likewise.
    pub const C12N_2X12: Speaker = Speaker::resonant(6.05, 0.9, 97.0, 5.5, 369e-6);

    /// A simple voice coil, 0.6 mH ∥ 30 Ω in two equal halves, and a resonance at `f0` with peak
    /// `rm` above the coil and quality factor `q`.
    const fn new(f0: f64, rm: f64, q: f64) -> Speaker {
        Speaker {
            re: 6.5,
            coil: [(0.3e-3, 15.0); 2],
            rm,
            lm: rm / (q * TAU * f0),
            cm: q / (rm * TAU * f0),
        }
    }

    /// A voice coil of `re` ohms and `coil` times the inductance of a measured G12M's, on a cone
    /// that resonates in its box at `f0` with quality factor `q`; `cm` is its moving mass over the
    /// motor's force factor squared.
    pub(crate) const fn resonant(re: f64, coil: f64, f0: f64, q: f64, cm: f64) -> Speaker {
        let w0 = TAU * f0;
        Speaker {
            re,
            coil: [(0.64e-3 * coil, 36.0 * coil), (1.17e-3 * coil, 4.7 * coil)],
            rm: q / (w0 * cm),
            lm: 1.0 / (w0 * w0 * cm),
            cm,
        }
    }

    /// The same resonance (frequency and Q) with a different peak above the coil, in ohms.
    pub fn with_peak(self, rm: f64) -> Speaker {
        let w0 = 1.0 / (self.lm * self.cm).sqrt();
        let q = self.rm * (self.cm / self.lm).sqrt();
        Speaker {
            rm,
            lm: rm / (q * w0),
            cm: q / (rm * w0),
            ..self
        }
    }

    /// The voice coil's inductance well below its eddy currents, in henries.
    pub fn inductance(&self) -> f64 {
        self.coil[0].0 + self.coil[1].0
    }

    /// The same voice coil with another inductance.
    pub fn with_inductance(self, henries: f64) -> Speaker {
        let k = henries / self.inductance();
        Speaker {
            coil: self.coil.map(|(l, r)| (l * k, r * k)),
            ..self
        }
    }

    /// Impedance magnitude at `hz`, in ohms.
    pub fn impedance(&self, hz: f64) -> f64 {
        let w = TAU * hz;
        // Motional branch: 1 / (1/rm + 1/(jω lm) + jω cm).
        let (yr, yi) = (1.0 / self.rm, w * self.cm - 1.0 / (w * self.lm));
        let d = yr * yr + yi * yi;
        let (mut zr, mut zi) = (self.re + yr / d, -yi / d);
        // Voice coil: jω l r / (r + jω l), twice.
        for (l, r) in self.coil {
            let xl = w * l;
            let e = r * r + xl * xl;
            zr += xl * xl * r / e;
            zi += xl * r * r / e;
        }
        (zr * zr + zi * zi).sqrt()
    }
}

/// Trapezoidal companion model of the loudspeaker, scaled to the reflected load.
#[derive(Debug, Clone, Copy, Default)]
struct SpeakerLoad {
    coil: [Coil; 2],
    g_lm: f64,
    g_cm: f64,
    g_m: f64,
    z_total: f64,
    // State: inductor and capacitor currents, and their voltage.
    i_lm: f64,
    i_cm: f64,
    v_m: f64,
}

/// One section of the voice coil: an inductance with its loss resistor across it.
#[derive(Debug, Clone, Copy, Default)]
struct Coil {
    g_l: f64,
    /// Conductance this sample: inductance plus resistor.
    g: f64,
    // State: the inductor's current and voltage.
    i: f64,
    v: f64,
}

impl Coil {
    /// History current of the inductance.
    #[inline]
    fn history(&self) -> f64 {
        self.i + self.g_l * self.v
    }
}

impl SpeakerLoad {
    fn new(s: Speaker, scale: f64, dt: f64) -> Self {
        let coil = s.coil.map(|(l, r)| {
            let g_l = dt / (2.0 * l * scale);
            Coil {
                g_l,
                g: g_l + 1.0 / (r * scale),
                ..Coil::default()
            }
        });
        let g_lm = dt / (2.0 * s.lm * scale);
        let g_cm = 2.0 * s.cm / scale / dt;
        let g_m = 1.0 / (s.rm * scale) + g_lm + g_cm;
        Self {
            coil,
            g_lm,
            g_cm,
            g_m,
            z_total: s.re * scale + 1.0 / coil[0].g + 1.0 / coil[1].g + 1.0 / g_m,
            ..Self::default()
        }
    }

    /// Another loudspeaker while playing: the currents and voltages of this one carry on, so the
    /// output does not jump.
    fn retune(&mut self, s: Speaker, scale: f64, dt: f64) {
        let mut new = Self {
            i_lm: self.i_lm,
            i_cm: self.i_cm,
            v_m: self.v_m,
            ..Self::new(s, scale, dt)
        };
        for (new, old) in new.coil.iter_mut().zip(self.coil) {
            (new.i, new.v) = (old.i, old.v);
        }
        *self = new;
    }

    fn reset(&mut self) {
        (self.i_lm, self.i_cm, self.v_m) = (0.0, 0.0, 0.0);
        for c in &mut self.coil {
            (c.i, c.v) = (0.0, 0.0);
        }
    }

    /// History current of the motional branch.
    #[inline]
    fn history(&self) -> f64 {
        (self.i_lm + self.g_lm * self.v_m) - (self.i_cm + self.g_cm * self.v_m)
    }

    /// The load as `current = g · voltage − j` for this sample.
    #[inline]
    fn linear(&self) -> (f64, f64) {
        let [a, b] = &self.coil;
        let g = 1.0 / self.z_total;
        let back = a.history() / a.g + b.history() / b.g + self.history() / self.g_m;
        (g, -back * g)
    }

    /// Advance the state once this sample's voltage `x` is known.
    #[inline]
    fn update(&mut self, x: f64) {
        let (g, j) = self.linear();
        let i = g * x - j;
        let v_m = (i - self.history()) / self.g_m;
        self.i_lm = self.g_lm * v_m + (self.i_lm + self.g_lm * self.v_m);
        self.i_cm = self.g_cm * v_m - (self.i_cm + self.g_cm * self.v_m);
        self.v_m = v_m;
        for c in &mut self.coil {
            let past = c.history();
            c.v = (i - past) / c.g;
            c.i = c.g_l * c.v + past;
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Bias {
    /// Negative grid supply set for this idle current per tube, in amperes.
    Fixed { idle: f64 },
    /// One resistor and bypass capacitor shared by every cathode.
    Cathode { rk: f64, ck: f64 },
}

/// Component values of a power amp, in volts, ohms, farads and amperes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PowerValues {
    pub tube: Pentode,
    pub tubes_per_side: f64,
    pub b_plus: f64,
    /// Screen supply at idle, in volts: B+ less its idle drop when there is no screen resistor.
    pub screen: f64,
    /// Resistor from the screen supply to each side's screens, in ohms (0: none).
    pub screen_r: f64,
    /// How much weaker the second side's tubes are, as a fraction of the first's currents at
    /// the same voltages (0: a matched quartet). With one bias for both sides, the weaker side
    /// also idles lower.
    pub mismatch: f64,
    /// Plate-to-plate load reflected by the output transformer.
    pub raa: f64,
    pub bias: Bias,
    /// The phase inverter (long-tailed pair) that drives the two sides.
    pub inverter: InverterValues,
    pub coupling_c: f64,
    pub bias_r: f64,
    /// Grid stopper of the power tubes. The phase inverter brings its own impedance.
    pub source_r: f64,
    /// Capacitors that round the phase inverter's edges: from each plate to ground (or to its supply),
    /// and from one plate to the other. Zero for none.
    pub plate_c: f64,
    pub bridge_c: f64,
    /// The way back to the inverter: how much feedback there is and what its two knobs do.
    pub feedback: FeedbackValues,
    /// The Cut: a capacitor and a pot (as a rheostat, full with Presence at 10) in series between
    /// the two power grids, where they short what the two sides do apart. Presence is this knob in reverse.
    pub cut: Option<(f64, (f64, Taper))>,
    pub supply: Supply,
    /// The amp can switch its feedback out ([`PowerAmp::set_feedback`]).
    pub feedback_switch: bool,
    /// [`Supply::rectifier`] with the rectifier tubes switched in instead of the diodes, on amps
    /// with both ([`PowerAmp::set_tube_rectifier`]).
    pub tube_rectifier: Option<f64>,
    pub transformer: Transformer,
    /// The loudspeaker and cabinet the output transformer drives when the load is on and no other
    /// cabinet is plugged in ([`PowerAmp::set_speaker`]): the original's, or a generic one where
    /// captures are nearer with it.
    pub speaker: Speaker,
}

/// [`Supply::winding_r`] of a 100 W amp: with it the Twin's 340 V winding idles at the drawing's
/// 460 V. The others' windings are not published: the same, twice as much for a 50 W amp.
const DIODE_100W: f64 = 21.0;

/// The Crunch's supply with a 50 W amp's transformer.
const SUPPLY_50W: Supply = Supply {
    winding_r: 2.0 * DIODE_100W,
    ..PowerValues::BRITISH_CRUNCH.supply
};

impl PowerValues {
    /// Reference: 1959 Super Lead. Four EL34s in fixed bias, about 5 dB of feedback.
    pub const BRITISH_CRUNCH: Self = Self {
        tube: Pentode::EL34,
        tubes_per_side: 2.0,
        b_plus: 470.0,
        // 500 Ω to each pair's screens from the plate supply, as on the 1970 drawing.
        screen: 470.0,
        screen_r: 500.0,
        // A quartet as it comes from a shop, not a matched one: the second pair 6% weaker,
        // idling about 2 mA lower.
        mismatch: 0.06,
        raa: 1_700.0,
        bias: Bias::Fixed { idle: 0.035 },
        inverter: InverterValues::SUPER_LEAD,
        coupling_c: 22e-9,
        bias_r: 220e3,
        source_r: 5.6e3,
        plate_c: 0.0,
        bridge_c: 47e-12,
        feedback: FeedbackValues::MARSHALL,
        cut: None,
        // Solid-state rectifier, then a choke into the screens' 50 µF, then 10k-ish dropping
        // resistors and 32–50 µF caps down to the phase inverter and the preamp.
        supply: Supply {
            winding_r: DIODE_100W,
            rectifier: 0.0,
            reservoir_c: 50e-6,
            choke: Some(Choke {
                henries: 5.0,
                ohms: 70.0,
                screen_c: 50e-6,
            }),
            inverter_tau: 0.4,
            preamp_tau: 0.4,
        },
        feedback_switch: false,
        tube_rectifier: None,
        transformer: Transformer::MARSHALL_100W,
        speaker: Speaker::GREEN_4X12,
    };

    /// Reference: Twin Reverb AB763. Four 6L6GCs in fixed bias, lots of clean
    /// headroom.
    pub const AMERICAN_CLEAN: Self = Self {
        tube: Pentode::L6GC,
        tubes_per_side: 2.0,
        b_plus: 460.0,
        screen: 450.0,
        screen_r: 0.0,
        // Fitted to NAM captures of a 1971 Twin: its tubes are far from matched (the second
        // pair 25% weaker, so the output carries H2).
        mismatch: 0.25,
        raa: 2_000.0,
        // The drawing's -52 V on the grids.
        bias: Bias::Fixed { idle: 0.030 },
        inverter: InverterValues::AB763,
        coupling_c: 100e-9,
        bias_r: 220e3,
        source_r: 1.5e3,
        plate_c: 0.0,
        bridge_c: 0.0,
        feedback: FeedbackValues::AB763,
        cut: None,
        // The drawing's: 340 V a side into silicon and two 70 µF in series, a choke (458 V), 1k to
        // the inverter (450 V) and 4.7k to the preamp (410 V), 20 µF each. The choke's inductance and
        // resistance are typical.
        supply: Supply {
            winding_r: DIODE_100W,
            rectifier: 0.0,
            reservoir_c: 35e-6,
            choke: Some(Choke {
                henries: 4.0,
                ohms: 100.0,
                screen_c: 20e-6,
            }),
            inverter_tau: 0.02,
            preamp_tau: 0.12,
        },
        feedback_switch: false,
        tube_rectifier: None,
        transformer: Transformer::TWIN,
        speaker: Speaker::C12N_2X12,
    };

    /// Reference: Peavey 5150 (1992), from the factory drawing. Not on it: B+ (496 V measured on
    /// one), the output transformer's impedance, the idle current (18.5 and 25 mA a tube measured on two)
    /// and the supply's resistance.
    pub const MODERN_HIGH_GAIN: Self = Self {
        tube: Pentode::L6GC,
        b_plus: 496.0,
        screen: 490.0,
        // 100 ohms on each tube's screen.
        screen_r: 50.0,
        mismatch: 0.0,
        raa: 2_000.0,
        bias: Bias::Fixed { idle: 0.022 },
        inverter: InverterValues::MODERN_HIGH_GAIN,
        coupling_c: 47e-9,
        source_r: 2.2e3,
        plate_c: 100e-12,
        bridge_c: 0.0,
        feedback: FeedbackValues::PEAVEY,
        supply: Supply {
            winding_r: DIODE_100W,
            rectifier: 0.0,
            // Two 330 uF in series.
            reservoir_c: 165e-6,
            // 400 ohms into two 100 uF in series: no choke, so an inductance too small to matter.
            choke: Some(Choke {
                henries: 0.1,
                ohms: 400.0,
                screen_c: 50e-6,
            }),
            inverter_tau: 0.4,
            preamp_tau: 0.4,
        },
        // Not known: of the two measured for four 6L6s or EL34s, the one the captures are nearer to.
        transformer: Transformer::MARSHALL_100W,
        speaker: Speaker::CLOSED_4X12,
        ..Self::BRITISH_CRUNCH
    };

    /// Reference: Trainwreck Express. A pair of EL34s into a 3.4k load, with little global
    /// feedback: 4 dB, and captures of the real amp wanted 0 to 4.
    pub const BOUTIQUE_CRUNCH: Self = Self {
        tubes_per_side: 1.0,
        mismatch: 0.0,
        raa: 3_400.0,
        supply: SUPPLY_50W,
        transformer: Transformer::MARSHALL_50W,
        feedback: FeedbackValues::EXPRESS,
        ..Self::BRITISH_CRUNCH
    };

    /// Reference: Soldano SLO-100. Four 6L6s into 2.2k, fixed bias, the JCM800's phase inverter,
    /// solid-state rectifier and choke.
    pub const AMERICAN_LEAD: Self = Self {
        tube: Pentode::L6GC,
        b_plus: 480.0,
        screen: 470.0,
        raa: 2_200.0,
        inverter: InverterValues::AMERICAN_LEAD,
        coupling_c: 47e-9,
        source_r: 2.2e3,
        feedback: FeedbackValues::SOLDANO,
        speaker: Speaker::CLOSED_4X12,
        ..Self::BRITISH_CRUNCH
    };

    /// Reference: Friedman Small Box. A pair of EL34s on a 50 W transformer (3.4k), the 2203's
    /// phase inverter.
    pub const BOUTIQUE_LEAD: Self = Self {
        tubes_per_side: 1.0,
        feedback: FeedbackValues::SMALL_BOX,
        mismatch: 0.0,
        raa: 3_400.0,
        supply: SUPPLY_50W,
        transformer: Transformer::MARSHALL_50W,
        inverter: InverterValues::LEAD,
        speaker: Speaker::V30_4X12,
        ..Self::BRITISH_CRUNCH
    };

    /// Reference: Mesa/Boogie Mark IIC+, the 100 W version: four 6L6GCs in fixed bias with
    /// feedback and presence. The Simul-Class one adds an outer pair in class A, not modelled.
    /// Typical values.
    pub const CALIFORNIA_LEAD: Self = Self {
        tube: Pentode::L6GC,
        b_plus: 460.0,
        screen: 450.0,
        raa: 2_200.0,
        inverter: InverterValues::CALIFORNIA_LEAD,
        coupling_c: 100e-9,
        source_r: 2.2e3,
        bridge_c: 0.0,
        feedback: FeedbackValues::MARK_II,
        // A 1x12 combo.
        speaker: Speaker::OPEN_BACK,
        ..Self::BRITISH_CRUNCH
    };

    /// Reference: Mesa/Boogie Dual Rectifier Rev F: four 6L6s at -51 V behind 1k screen resistors.
    /// Modern lifts the 47k feedback resistor; Vintage keeps it. The output transformer's
    /// impedance is not on the drawing: the SLO's. The choke's inductance is the Crunch's.
    pub const RECTIFIED_LEAD: Self = Self {
        tube: Pentode::L6GC,
        b_plus: 460.0,
        screen: 454.0,
        screen_r: 1e3,
        raa: 2_200.0,
        inverter: InverterValues::RECTIFIED_LEAD,
        coupling_c: 47e-9,
        source_r: 1.5e3,
        plate_c: 120e-12,
        bridge_c: 75e-12,
        feedback: FeedbackValues::RECTIFIER,
        supply: Supply {
            // 350 V a side.
            winding_r: 37.0,
            rectifier: 0.0,
            // Two 220 µF in series.
            reservoir_c: 110e-6,
            choke: Some(Choke {
                henries: 5.0,
                ohms: 70.0,
                screen_c: 30e-6,
            }),
            // 2.7k into 30 µF for the inverter and the last stages.
            inverter_tau: 0.075,
            preamp_tau: 0.075,
        },
        feedback_switch: true,
        tube_rectifier: Some(TWO_5U4),
        speaker: Speaker::CLOSED_4X12,
        ..Self::BRITISH_CRUNCH
    };

    /// Reference: Bogner Ecstasy 101B: four EL34s, 1k on each screen, 100k of feedback into 4.75k.
    /// Owners measure 525 to 540 V on the plates and about 33 mA a tube. Not known: the output
    /// transformer's impedance (a typical 100 W one here) and its feedback tap.
    pub const BAVARIAN_LEAD: Self = Self {
        b_plus: 530.0,
        screen: 525.0,
        // Two of 1k, each on its own tube.
        screen_r: 500.0,
        mismatch: 0.0,
        raa: 2_000.0,
        bias: Bias::Fixed { idle: 0.033 },
        inverter: InverterValues::LEAD,
        coupling_c: 100e-9,
        source_r: 4.7e3,
        feedback: FeedbackValues::ECSTASY,
        supply: Supply {
            winding_r: DIODE_100W,
            rectifier: 0.0,
            // Two 270 uF in series, before the choke and after it.
            reservoir_c: 135e-6,
            choke: Some(Choke {
                henries: 3.0,
                ohms: 70.0,
                screen_c: 135e-6,
            }),
            // 15k into 56 uF, then the preamp's own.
            inverter_tau: 0.8,
            preamp_tau: 0.8,
        },
        transformer: Self::AMERICAN_CLEAN.transformer,
        speaker: Speaker::CLOSED_4X12,
        ..Self::BRITISH_CRUNCH
    };

    /// Reference: AC30. Four EL84s with a shared cathode resistor and no global feedback.
    /// The bypass capacitor is chosen for a 25 ms bias recovery, not copied.
    pub const BRITISH_CHIME: Self = Self {
        tube: Pentode::EL84,
        tubes_per_side: 2.0,
        b_plus: 330.0,
        screen: 320.0,
        screen_r: 0.0,
        mismatch: 0.0,
        raa: 4_000.0,
        bias: Bias::Cathode {
            rk: 50.0,
            ck: 500e-6,
        },
        inverter: InverterValues::AC30,
        coupling_c: 100e-9,
        bias_r: 220e3,
        source_r: 1.5e3,
        plate_c: 0.0,
        bridge_c: 0.0,
        feedback: FeedbackValues::NONE,
        cut: Some((4.7e-9, (250e3, Taper::Log))),
        // GZ34 on a 280 V winding, a 20 H choke to the screens (320 V), then 22k into 8 µF for the
        // inverter and 10k into 32 µF for the last stage, as on the drawings.
        supply: Supply {
            winding_r: 24.0,
            rectifier: GZ34,
            reservoir_c: 32e-6,
            choke: Some(Choke {
                henries: 20.0,
                ohms: 300.0,
                screen_c: 32e-6,
            }),
            inverter_tau: 0.17,
            preamp_tau: 0.32,
        },
        feedback_switch: false,
        tube_rectifier: None,
        transformer: Transformer::AC30,
        speaker: Speaker::OPEN_BACK,
    };

    /// Idle grid supply (fixed bias) and cathode voltage (cathode bias).
    fn idle(&self) -> (f64, f64) {
        let tubes = 2.0 * self.tubes_per_side;
        match self.bias {
            Bias::Fixed { idle } => {
                // Bisection: the plate current rises with the grid voltage.
                let f = |vg: f64| {
                    self.tube_at(0, vg, self.b_plus, self.screen, self.screen)
                        .ip
                        - idle
                };
                (bisect(f, -200.0, 0.0), 0.0)
            }
            Bias::Cathode { rk, .. } => {
                let f = |vk: f64| {
                    let (vp, vs) = (self.b_plus - vk, self.screen - vk);
                    let t = self.tube_at(0, -vk, vp, vs, vs);
                    let ik = t.ip + t.is;
                    vk - rk * tubes * ik
                };
                (0.0, bisect(f, 0.0, 100.0))
            }
        }
    }

    /// Plate and screen currents of all the power tubes at rest: what the supply delivers.
    fn idle_draw(&self) -> (f64, f64) {
        let (g, k) = self.idle();
        let screen = self.screen - k;
        let [a, b] = [0, 1].map(|side| self.tube_at(side, g - k, self.b_plus - k, screen, screen));
        (
            self.tubes_per_side * (a.ip + b.ip),
            self.tubes_per_side * (a.is + b.is),
        )
    }
}

/// One tube's currents at a solved screen voltage.
#[derive(Debug, Clone, Copy)]
struct TubeState {
    ip: f64,
    /// dIp/dVak, the screen following.
    dip: f64,
    /// dIp/dVgk, the screen following.
    dig: f64,
    is: f64,
    /// Screen–cathode voltage.
    vs: f64,
}

impl TubeState {
    #[cfg(test)]
    const OFF: Self = Self {
        ip: 0.0,
        dip: 0.0,
        dig: 0.0,
        is: 0.0,
        vs: 0.0,
    };
}

impl PowerValues {
    /// One tube's currents for grid `vgk` and plate `vak`, its screens fed from `vsup` through
    /// the side's screen resistor (shared by `tubes_per_side` tubes), solved by Newton from
    /// screen voltage `guess`.
    #[inline]
    fn tube_at(&self, side: usize, vgk: f64, vak: f64, vsup: f64, guess: f64) -> TubeState {
        let mut state = self.tube_linear(side, vgk, vak, vsup, guess);
        for _ in 0..NEWTON_ITER {
            let previous = state.vs;
            state = self.tube_linear(side, vgk, vak, vsup, previous);
            if (state.vs - previous).abs() < 1e-6 {
                break;
            }
        }
        state
    }

    /// One Newton step on the screen voltage from `guess`, with the currents carried to the
    /// new screen voltage along their slope instead of evaluated again: inside the output
    /// solve, whose own iterations bring the screen along, that halves the tube evaluations.
    #[inline]
    fn tube_linear(&self, side: usize, vgk: f64, vak: f64, vsup: f64, guess: f64) -> TubeState {
        let scale = self.side_scale(side);
        if self.screen_r == 0.0 {
            let (ip, is) = self.tube.currents(vgk, vak, vsup);
            return TubeState {
                ip: scale * ip.v,
                dip: scale * ip.p,
                dig: scale * ip.g,
                is: scale * is.v,
                vs: vsup,
            };
        }
        let r = self.screen_r * self.tubes_per_side;
        let vs0 = guess.clamp(1.0, vsup.max(1.0));
        let (ip, is) = self.tube.currents(vgk, vak, vs0);
        let (ip, is) = (ip.scale(scale), is.scale(scale));
        let f = vs0 + r * is.v - vsup;
        let vs = (vs0 - f / (1.0 + r * is.s)).clamp(1.0, vsup.max(1.0));
        let moved = vs - vs0;
        // The screen falls as the plate takes less of the cathode current: dVs/dVa.
        let dvs = -r * is.p / (1.0 + r * is.s);
        TubeState {
            ip: ip.v + ip.s * moved,
            dip: ip.p + ip.s * dvs,
            // dVs/dVg likewise.
            dig: ip.g - ip.s * r * is.g / (1.0 + r * is.s),
            is: is.v + is.s * moved,
            vs,
        }
    }

    /// Current scale of side `side`'s tubes ([`PowerValues::mismatch`]).
    #[inline]
    fn side_scale(&self, side: usize) -> f64 {
        if side == 1 { 1.0 - self.mismatch } else { 1.0 }
    }
}

/// What hangs on the power grids besides the grids themselves, linear within a sample.
#[derive(Clone, Copy)]
struct Hung {
    /// The conductance from each grid, and the voltage it leads to.
    b: f64,
    to: [f64; 2],
    /// The conductance between the two grids, and the voltage its capacitor holds.
    x: f64,
    held: f64,
}

impl Hung {
    /// The current it takes from each grid.
    #[inline]
    fn current(&self, g: [f64; 2]) -> [f64; 2] {
        let across = self.x * (g[0] - g[1] - self.held);
        [
            self.b * (g[0] - self.to[0]) + across,
            self.b * (g[1] - self.to[1]) - across,
        ]
    }

    /// How `g + r · i(g)` moves with the two grids, the grids' own currents having slopes `di`.
    #[inline]
    fn jacobian(&self, r: [[f64; 2]; 2], di: [f64; 2]) -> [[f64; 2]; 2] {
        let own = di.map(|d| d + self.b + self.x);
        let [a, b] = r.map(|r| [r[0] * own[0] - r[1] * self.x, r[1] * own[1] - r[0] * self.x]);
        [[1.0 + a[0], a[1]], [b[0], 1.0 + b[1]]]
    }
}

/// The two unknowns of `m · x = y`.
#[inline]
fn solve_2(m: [[f64; 2]; 2], y: [f64; 2]) -> [f64; 2] {
    let det = m[0][0] * m[1][1] - m[0][1] * m[1][0];
    [
        (y[0] * m[1][1] - y[1] * m[0][1]) / det,
        (y[1] * m[0][0] - y[0] * m[1][0]) / det,
    ]
}

fn bisect(f: impl Fn(f64) -> f64, mut lo: f64, mut hi: f64) -> f64 {
    let rising = f(hi) > f(lo);
    for _ in 0..80 {
        let mid = 0.5 * (lo + hi);
        if (f(mid) > 0.0) == rising {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    0.5 * (lo + hi)
}

/// What [`PowerAmp::solve_loop`] solves for one sample.
struct Solved {
    /// The phase inverter's last reading, a small step from the solution.
    swing: Swing,
    grid: [f64; 2],
    /// Coupling capacitor voltages.
    cap: [f64; 2],
    /// Half-primary voltage.
    half: f64,
    tubes: [TubeState; 2],
}

/// One power amp running sample by sample. Real-time safe.
pub struct PowerAmp {
    v: PowerValues,
    pi: &'static PhaseInverter,
    dt: f64,
    grid_supply: f64,
    cathode_idle: f64,
    /// The rectifier and the tubes that can replace it (the same without any), and which is in.
    rectifiers: &'static Rectifiers,
    tube_rectifier: bool,
    /// The Presence knob the Cut is set for.
    presence: f64,
    /// Resistance and capacitance between the power grids.
    bridge: (f64, f64),
    /// How far the first grid of the phase inverter gets towards its input within a sample.
    miller: f64,
    speaker_on: bool,
    /// The loudspeaker plugged in, and its state.
    plugged: Speaker,
    speaker: SpeakerLoad,
    /// This sample's load: current = load_g · voltage − load_j.
    load_g: f64,
    load_j: f64,
    // State.
    /// Voltage on the phase inverter's coupling capacitor above rest ([`InverterValues::c_in`]).
    pi_cap: f64,
    /// Voltage on its second grid's capacitor above rest ([`InverterValues::c_second`]).
    pi_second: f64,
    /// The phase inverter's input, past the highs its first grid loses.
    pi_input: f64,
    cap: [f64; 2],
    grid: [f64; 2],
    /// Voltage on the capacitor between the grids.
    bridge_v: f64,
    half: f64,
    half_prev: f64,
    half_prev2: f64,
    windings: Windings,
    /// Flux in half the output transformer's primary, in volt-seconds.
    flux: f64,
    cathode: f64,
    network: FeedbackNetwork,
    /// Each side's screen–cathode voltage, from the last sample: where the screen solve starts.
    screen_v: [f64; 2],
    /// Plate and screen supplies, after the sag.
    b_plus: f64,
    screen: f64,
    /// Transformer flux at idle: the two sides' plate currents differ when the tubes are
    /// mismatched, and the primary carries the difference as magnetising current.
    flux_idle: f64,
    /// Current through the choke, and what it carries at idle (the screens' current).
    choke_i: f64,
    choke_idle: f64,
    /// The screen node's sag as the preamp and the phase inverter see it, through their own filters: a
    /// share of their nominal supply, zero or negative. Triodes draw in proportion to it, so each
    /// node drops by the same share.
    droop: f64,
    inverter_droop: f64,
}

impl PowerAmp {
    /// May build the phase inverter's and the rectifier's curves: not for the audio thread (see [`PowerAmp::with`]).
    pub fn new(values: PowerValues, sample_rate: f64) -> Self {
        Self::with(
            values,
            PhaseInverter::shared(values.inverter),
            Rectifiers::shared(&values),
            sample_rate,
        )
    }

    /// With the curves of the phase inverter and of the rectifier, already built. Real-time safe.
    pub fn with(
        values: PowerValues,
        pi: &'static PhaseInverter,
        rectifiers: &'static Rectifiers,
        sample_rate: f64,
    ) -> Self {
        debug_assert!(pi.serves(values.inverter) && rectifiers.serves(&values));
        let (grid_supply, cathode_idle) = values.idle();
        let mut amp = Self {
            v: values,
            pi,
            dt: 1.0 / sample_rate,
            grid_supply,
            cathode_idle,
            rectifiers,
            tube_rectifier: false,
            presence: f64::NAN,
            bridge: (0.0, values.bridge_c),
            miller: 1.0,
            speaker_on: false,
            plugged: values.speaker,
            speaker: SpeakerLoad::default(),
            load_g: 0.0,
            load_j: 0.0,
            pi_cap: 0.0,
            pi_second: 0.0,
            pi_input: 0.0,
            cap: [0.0; 2],
            grid: [0.0; 2],
            bridge_v: 0.0,
            half: 0.0,
            half_prev: 0.0,
            half_prev2: 0.0,
            windings: Windings::default(),
            flux: 0.0,
            cathode: 0.0,
            network: FeedbackNetwork::new(values.feedback, 0.0, 0.0, sample_rate),
            b_plus: values.b_plus,
            screen: values.screen,
            screen_v: [values.screen; 2],
            choke_i: 0.0,
            choke_idle: 0.0,
            flux_idle: 0.0,
            droop: 0.0,
            inverter_droop: 0.0,
        };
        amp.set_sample_rate(sample_rate);
        amp
    }

    pub fn set_sample_rate(&mut self, sample_rate: f64) {
        self.dt = 1.0 / sample_rate;
        self.presence = f64::NAN;
        self.miller = 1.0 - (-self.dt / self.pi.miller()).exp();
        self.speaker = SpeakerLoad::new(self.plugged, self.reflected(), self.dt);
        self.reset();
        let (_, screens) = self.v.idle_draw();
        self.choke_idle = screens;
        self.choke_i = screens;
        self.flux_idle = self.idle_flux();
        self.flux = self.flux_idle;
        // Volts on the feedback's tap for each one of the half primary, through an ideal transformer.
        let turns = 2.0 * (self.v.feedback.tap_ohms / self.v.raa).sqrt();
        let r_return = self.v.inverter.r_return;
        self.network = FeedbackNetwork::new(self.v.feedback, turns, r_return, sample_rate);
    }

    /// How much of the feedback is in: 0 opens the loop, 1 is all of it, more where a channel
    /// adds its own ([`crate::Chain::feedback`]). Without a [`PowerValues::feedback_switch`] it is
    /// always 1.
    pub fn set_feedback(&mut self, amount: f64) {
        if self.v.feedback_switch {
            self.network.set_amount(amount);
        }
    }

    /// Diodes, or the rectifier tubes on amps with both ([`PowerValues::tube_rectifier`]): from
    /// the same transformer, B+ then idles lower and sags more. The reservoir makes the change
    /// gradual.
    pub fn set_tube_rectifier(&mut self, on: bool) {
        self.tube_rectifier = on;
    }

    pub fn values(&self) -> PowerValues {
        self.v
    }

    /// The low-end control's knob, in `0..=1` (nothing without one).
    pub fn set_resonance(&mut self, knob: f64) {
        self.network.set_resonance(knob);
    }

    /// The Presence knob, on the feedback or on the Cut. Worked out when it moves.
    #[inline]
    fn set_presence(&mut self, knob: f64) {
        self.network.set_presence(knob);
        if let Some((c, pot)) = self.v.cut
            && knob != self.presence
        {
            self.presence = knob;
            // The Cut's own knob runs the other way.
            self.bridge = (pot.0 * (1.0 - pot.1.fraction(1.0 - knob)), c);
        }
    }

    /// Half the primary's ohms for each ohm of the loudspeaker.
    fn reflected(&self) -> f64 {
        self.v.raa / 4.0 / SPEAKER_NOMINAL
    }

    /// The amp's output for each volt of [`PowerAmp::process`]: the plates swing up to about the
    /// supply either way, and that maps to -6 dBFS.
    pub fn output_scale(&self) -> f64 {
        0.5 / self.v.b_plus
    }

    /// Volts on the loudspeaker for each one of [`PowerAmp::process`].
    pub fn speaker_ratio(&self) -> f64 {
        self.reflected().sqrt().recip()
    }

    /// Plug in another cabinet, or with `None` the amp's own. Real-time safe, and without a click.
    pub fn set_speaker(&mut self, speaker: Option<Speaker>) {
        let speaker = speaker.unwrap_or(self.v.speaker);
        if speaker != self.plugged {
            self.plugged = speaker;
            self.speaker.retune(speaker, self.reflected(), self.dt);
        }
    }

    /// Load the output transformer with the loudspeaker (`true`) or with a resistor.
    pub fn set_speaker_load(&mut self, on: bool) {
        self.speaker_on = on;
    }

    /// Plate supply after the sag, in volts.
    pub fn b_plus(&self) -> f64 {
        self.b_plus
    }

    /// Flux at which the primary's magnetising current takes the idle imbalance of the plate
    /// currents (at DC the inductance shorts the load).
    fn idle_flux(&self) -> f64 {
        let v = &self.v;
        let (g, k) = (self.grid_supply, self.cathode_idle);
        let side = |i| {
            v.tube_at(i, g - k, v.b_plus - k, v.screen - k, v.screen - k)
                .ip
        };
        let imbalance = v.tubes_per_side * (side(0) - side(1));
        let mut flux = 0.0;
        for _ in 0..NEWTON_ITER {
            let (i, di) = v.transformer.magnetising(flux);
            flux -= (i - imbalance) / di;
        }
        flux
    }

    /// The supply's sag as the preamp sees it: a share of each stage's own supply, zero or negative.
    pub fn droop(&self) -> f64 {
        self.droop
    }

    pub fn reset(&mut self) {
        // At rest each coupling capacitor holds the grid supply: 0 V on the phase inverter's
        // side, the bias on the grid's side.
        self.pi_cap = 0.0;
        self.pi_second = 0.0;
        self.cap = [-self.grid_supply; 2];
        self.grid = [self.grid_supply; 2];
        self.half = 0.0;
        self.half_prev = 0.0;
        self.half_prev2 = 0.0;
        self.windings = Windings::default();
        self.flux = self.flux_idle;
        self.cathode = self.cathode_idle;
        self.network.reset();
        self.pi_input = 0.0;
        self.bridge_v = 0.0;
        self.b_plus = self.v.b_plus;
        self.screen = self.v.screen;
        self.choke_i = self.choke_idle;
        self.droop = 0.0;
        self.inverter_droop = 0.0;
        self.screen_v = [self.v.screen; 2];
        self.speaker.reset();
    }

    /// Solve the half-primary voltage for grid voltages `g` and cathode `k`, from `guess`, into
    /// a load drawing `current = load.0 · voltage − load.1`. The screens start from `vs`; also
    /// returns both sides' tubes at the solution.
    ///
    /// The residual rises strictly with the output (slope ≥ 1: one plate falls as the other
    /// rises), so the root is unique and lies between the bounds set by each side's largest
    /// current. Newton steps that leave the bracket are replaced by bisection: it always
    /// converges, in a bounded number of steps.
    #[cfg(test)]
    fn solve_output(
        &self,
        g: [f64; 2],
        k: f64,
        guess: f64,
        mut vs: [f64; 2],
        load: (f64, f64),
    ) -> (f64, [TubeState; 2]) {
        let v = &self.v;
        let rh = v.tubes_per_side / load.0;
        let offset = load.1 / load.0;
        let screen = self.screen - k;
        // The bracket (each side's largest plate current, its plate far above the knee) costs
        // two tube evaluations, and Newton from the last sample's answer seldom needs it:
        // built only when a step is long or leaves the interval known so far.
        let (mut lo, mut hi) = (f64::NEG_INFINITY, f64::INFINITY);
        let mut bracketed = false;
        let mut x = guess;
        let mut tubes = [TubeState::OFF; 2];
        for _ in 0..NEWTON_ITER + 40 {
            // Once Newton has needed the bracket the case is a hard one: each step then solves
            // the screens fully, so every residual is a true one and narrows the bracket.
            let tube = |i: usize, plate: f64| {
                if bracketed {
                    v.tube_at(i, g[i] - k, plate, screen, vs[i])
                } else {
                    v.tube_linear(i, g[i] - k, plate, screen, vs[i])
                }
            };
            let (a, b) = (tube(0, self.b_plus - x - k), tube(1, self.b_plus + x - k));
            let screen_moved = (a.vs - vs[0]).abs().max((b.vs - vs[1]).abs()) > 1e-3;
            vs = [a.vs, b.vs];
            tubes = [a, b];
            let (ia, dia, ib, dib) = (a.ip, a.dip, b.ip, b.dip);
            let f = x - offset - rh * (ia - ib);
            // While the screens still move, f is not yet the true residual: it cannot narrow
            // the bracket.
            if screen_moved && !bracketed {
            } else if f > 0.0 {
                hi = x;
            } else {
                lo = x;
            }
            let df = 1.0 + rh * (dia + dib);
            let mut next = x - f / df;
            // At the root Newton stays put, on the end of the bracket that x just became: that
            // is convergence, not a step out of the bracket to bisect (bisecting there walked
            // the whole bracket down to TOL, the worst samples' cost).
            // A long step may leave the range the plates can reach at all.
            let stays = (next - x).abs() < TOL;
            if !(stays || next > lo && next < hi) || (!bracketed && (next - x).abs() > 10.0) {
                if !bracketed {
                    bracketed = true;
                    let max_a = v.tube.currents(g[0] - k, 1e6, screen).0.v;
                    let max_b = v.side_scale(1) * v.tube.currents(g[1] - k, 1e6, screen).0.v;
                    lo = lo.max(offset - rh * max_b - 1e-9);
                    hi = hi.min(offset + rh * max_a + 1e-9);
                }
                if !(stays || next > lo && next < hi) {
                    next = 0.5 * (lo + hi);
                }
            }
            let step = next - x;
            x = next;
            if (step.abs() < TOL && !screen_moved) || hi - lo < TOL {
                break;
            }
        }
        (x, tubes)
    }

    /// Phase inverter for input `u`: the swing of each side and its slope against `u`. Pure.
    #[inline]
    fn phase_inverter(&self, u: f64) -> Swing {
        // The phase inverter's supply follows the sag: its swing and clipping scale with it, and
        // both plates come down, which pulls the power tubes' grids down until the coupling
        // capacitors have caught up.
        let scale = 1.0 + self.inverter_droop;
        let mut swing = self
            .pi
            .process((u - self.pi_cap) / scale, self.pi_second / scale);
        let rest = self.pi.rest_plates;
        swing.v = [0, 1].map(|i| swing.v[i] * scale + rest[i] * self.inverter_droop);
        swing.dr = swing.dr.map(|r| r.map(|v| v / scale));
        swing
    }

    /// What hangs on the power grids: each bias resistor to its supply, [`GRID_FARADS`] and the
    /// inverter's own capacitors to where the grids were, and what is between them.
    #[inline]
    fn hung(&self) -> Hung {
        let (b, c) = (
            1.0 / self.v.bias_r,
            (GRID_FARADS + self.v.plate_c) / self.dt,
        );
        let (r, across) = self.bridge;
        Hung {
            b: b + c,
            to: self.grid.map(|g| (b * self.grid_supply + c * g) / (b + c)),
            x: across / (across * r + self.dt),
            held: self.bridge_v,
        }
    }

    /// The power tubes' grids for the phase inverter's `swing` while they draw no current, with the
    /// coupling capacitors at `cap`, `r_cap` ohms in series for what they charge by within the
    /// sample and what else is [`PowerAmp::hung`] on them; and the resistances between each side's current and the
    /// two grids.
    #[inline]
    fn linear_grids(
        &self,
        swing: &Swing,
        cap: [f64; 2],
        r_cap: f64,
        hung: Hung,
    ) -> ([f64; 2], [[f64; 2]; 2]) {
        let own = self.v.source_r + r_cap;
        let [[aa, ab], [ba, bb]] = swing.r;
        let r = [[aa + own, ab], [ba, bb + own]];
        // g = open - r · i(g), for both at once.
        let i = hung.current([0.0; 2]);
        let y = [0, 1].map(|s| swing.v[s] - cap[s] - r[s][0] * i[0] - r[s][1] * i[1]);
        (solve_2(hung.jacobian(r, [0.0; 2]), y), r)
    }

    /// Both sides' grid voltages for the phase inverter's `swing`, from `guess`, with their slopes
    /// against its input. The coupling capacitors integrate the current they pass. Pure.
    #[inline]
    fn grids(&self, swing: &Swing, guess: [f64; 2]) -> ([f64; 2], [f64; 2]) {
        let v = &self.v;
        let k = self.cathode;
        let hung = self.hung();
        let (linear, r) = self.linear_grids(swing, self.cap, self.dt / v.coupling_c, hung);
        // Well below the cathode no grid current flows and the circuit is linear.
        let off = |g: f64| g - k < -1.0;
        let slope = |i: [f64; 2], di: [f64; 2]| {
            let y = [0, 1].map(|s| swing.dv[s] - swing.dr[s][0] * i[0] - swing.dr[s][1] * i[1]);
            // The first side can only rise with the input and the second only fall. The load, taken as
            // linear, can say otherwise where a triode cuts off, and would send the output solve
            // the wrong way.
            let [non, inv] = solve_2(hung.jacobian(r, di), y);
            [non.max(0.0), inv.min(0.0)]
        };
        if off(linear[0]) && off(linear[1]) {
            return (linear, slope(hung.current(linear), [0.0; 2]));
        }
        let mut g = guess;
        let mut i = [0.0; 2];
        let mut di = [0.0; 2];
        for _ in 0..NEWTON_ITER {
            // Each side's current, and its grid's slope.
            let own = g.map(|g| {
                if off(g) {
                    (0.0, 0.0)
                } else {
                    grid_current(g - k)
                }
            });
            i = hung.current(g);
            i = [i[0] + own[0].0, i[1] + own[1].0];
            di = own.map(|(_, slope)| slope);
            let f =
                [0, 1].map(|s| swing.v[s] - self.cap[s] - g[s] - r[s][0] * i[0] - r[s][1] * i[1]);
            let step = solve_2(hung.jacobian(r, di), f).map(|d| d.clamp(-50.0, 50.0));
            g = [g[0] + step[0], g[1] + step[1]];
            if step[0].abs().max(step[1].abs()) < TOL {
                break;
            }
        }
        (g, slope(i, di))
    }

    /// Solve the output with the feedback loop closed: `input(h) = open - loop_gain · h`, from
    /// `guess`. One Newton iteration carries the loop, the output stage and the screens together.
    ///
    /// The residual rises strictly with the output (slope ≥ 1: feedback and plates both pull it
    /// back), so the root is unique and every true residual tells on which side it lies. Steps
    /// that leave the range known so far are bisected.
    #[inline]
    fn solve_loop(&self, open: f64, loop_gain: f64, guess: f64) -> Solved {
        let v = &self.v;
        let k = self.cathode;
        let screen = self.screen - k;
        let rh = v.tubes_per_side / self.load_g;
        let offset = self.load_j / self.load_g;
        let (mut lo, mut hi) = (f64::NEG_INFINITY, f64::INFINITY);
        // A hard case: from then on the screens are solved fully at each step.
        let mut hard = false;
        let mut x = guess;
        let mut vs = self.screen_v;
        let mut grid = self.grid;
        let mut iterations = 0;
        loop {
            iterations += 1;
            let swing = self.phase_inverter(open - loop_gain * x);
            let (g, dg) = self.grids(&swing, grid);
            grid = g;
            let dg = dg.map(|d| -loop_gain * d);
            let tube = |i: usize, plate: f64| {
                if hard {
                    v.tube_at(i, grid[i] - k, plate, screen, vs[i])
                } else {
                    v.tube_linear(i, grid[i] - k, plate, screen, vs[i])
                }
            };
            let mut tubes = [tube(0, self.b_plus - x - k), tube(1, self.b_plus + x - k)];
            let moved = (tubes[0].vs - vs[0]).abs().max((tubes[1].vs - vs[1]).abs());
            vs = tubes.map(|t| t.vs);
            let f = x - offset - rh * (tubes[0].ip - tubes[1].ip);
            // While the screens still move, f is not yet the true residual.
            if hard || moved < SCREEN_TOL {
                if f > 0.0 {
                    hi = x;
                } else {
                    lo = x;
                }
            }
            // What each side's plate current does as the output rises.
            let rise = [
                tubes[0].dig * dg[0] - tubes[0].dip,
                tubes[1].dig * dg[1] + tubes[1].dip,
            ];
            let df = 1.0 - rh * (rise[0] - rise[1]);
            let mut next = x - f / df;
            let tol = LOOP_TOL_ABS + LOOP_TOL_REL * x.abs();
            // At the root Newton stays put, on the end of the range that x just became.
            let stays = (next - x).abs() < tol;
            if !stays {
                if iterations > 4 {
                    hard = true;
                }
                if !(next > lo && next < hi) {
                    hard = true;
                    if lo.is_finite() && hi.is_finite() {
                        next = 0.5 * (lo + hi);
                    }
                }
                // Constant bounds: `clamp` panics on NaN ones, and a broken state is for the guard
                // at the end of `process` to clear.
                next = x + (next - x).clamp(-MAX_STEP, MAX_STEP);
            }
            let step = next - x;
            x = next;
            if (stays && moved < SCREEN_TOL) || hi - lo < TOL || iterations >= LOOP_ITER {
                // Carry the last, small step to what depends on the output.
                for i in 0..2 {
                    grid[i] += dg[i] * step;
                    tubes[i].ip += rise[i] * step;
                }
                let r = self.dt / v.coupling_c;
                let i = self.hung().current(grid);
                let cap = [0, 1].map(|s| self.cap[s] + r * (i[s] + grid_current(grid[s] - k).0));
                return Solved {
                    swing,
                    grid,
                    cap,
                    half: x,
                    tubes,
                };
            }
        }
    }

    /// Run the supply for one sample with these currents drawn.
    #[inline]
    fn feed(&mut self, plates: f64, screens: f64) {
        let v = &self.v;
        // The rectifier only charges the reservoir. The screens hang on it with their idle
        // drop, or on their own node behind the choke (semi-implicit Euler: stable for any
        // step much shorter than the choke's resonance).
        let charge = self.rectifiers.curves[usize::from(self.tube_rectifier)].charge(self.b_plus);
        let drawn = match v.supply.choke {
            Some(choke) => {
                // The drop it shows at idle is folded into the nominal screen voltage.
                let idle_drop = v.b_plus - v.screen - choke.ohms * self.choke_idle;
                self.choke_i += self.dt
                    * (self.b_plus - idle_drop - self.screen - choke.ohms * self.choke_i)
                    / choke.henries;
                self.screen += self.dt * (self.choke_i - screens) / choke.screen_c;
                plates + self.choke_i
            }
            None => plates + screens,
        };
        self.b_plus += self.dt * (charge - drawn) / v.supply.reservoir_c;
        if v.supply.choke.is_none() {
            self.screen = self.b_plus - (v.b_plus - v.screen);
        }
        let sag = (self.screen / v.screen - 1.0).min(0.0);
        self.droop += self.dt / v.supply.preamp_tau * (sag - self.droop);
        self.inverter_droop += self.dt / v.supply.inverter_tau * (sag - self.inverter_droop);
    }

    /// One sample. `drive` is the preamp's output after the Master pot, in volts; `presence` is
    /// the knob in `0..=1`. Returns the loudspeaker's voltage, as half the primary would show it.
    #[inline]
    pub fn process(&mut self, drive: f64, presence: f64) -> f64 {
        let (g, j) = if self.speaker_on {
            self.speaker.linear()
        } else {
            (4.0 / self.v.raa, 0.0)
        };
        let transformer = self.v.transformer;
        let (g, j) = self.windings.load(&transformer, self.dt, self.half, g, j);
        // The primary inductance in parallel with the load, trapezoidal, with its slope taken
        // at the flux of the last sample: i = i(flux) + g_m · (h + h_last). Linear in this
        // sample's output, so the output solve stays as it is. At this sample rate the step
        // changes the flux by a tiny fraction and the error is negligible.
        let (i_m, di_m) = self.v.transformer.magnetising(self.flux);
        let g_m = di_m * 0.5 * self.dt;
        (self.load_g, self.load_j) = (g + g_m, j - i_m - g_m * self.half);
        // The feedback signal is linear in this sample's output h: fb = alpha·h + gamma.
        self.set_presence(presence);
        let (alpha, gamma) = if self.v.feedback.tap_ohms > 0.0 {
            // It comes from the secondary, behind the windings.
            let (alpha, gamma) = self.network.linear();
            let Windings { share, rest, .. } = self.windings;
            (alpha * share, gamma + alpha * rest)
        } else {
            (0.0, 0.0)
        };
        // The highs the inverter's first grid loses, feedback included.
        let m = self.miller;
        let open = m * (drive - gamma) + (1.0 - m) * self.pi_input;
        let loop_gain = m * alpha;
        // Start from the output extrapolated (quadratically) from the last three samples.
        let guess = 3.0 * (self.half - self.half_prev) + self.half_prev2;
        let Solved {
            swing,
            grid,
            cap,
            half,
            tubes,
        } = self.solve_loop(open, loop_gain, guess);
        self.pi_input = open - loop_gain * half;
        // The phase inverter's coupling capacitor passes the grid leak's current and the grid
        // current (forward Euler: its time constants are milliseconds).
        let pi = self.v.inverter;
        let mut tail_i = 0.0;
        if pi.c_in > 0.0 {
            let u = self.pi_input - self.pi_cap;
            let scale = 1.0 + self.inverter_droop;
            // What the coupling capacitors draw from the plates.
            let load = [0, 1].map(|i| (cap[i] - self.cap[i]) * self.v.coupling_c / self.dt);
            let second_v = self.pi_second / scale;
            let [first, second, tail, grid] = self.pi.charge(u / scale, second_v, &swing, load);
            let (tail, grid) = (tail * scale, grid * scale);
            self.pi_cap += self.dt * ((u - tail) / pi.r_leak + first) / pi.c_in;
            // The tail's current, less what the second grid's capacitor takes at its bottom.
            tail_i = (tail - pi.r_tail * second) / (pi.r_tail + pi.r_return);
            let leak = (tail - grid) / pi.r_second;
            self.pi_second += self.dt * (leak - second) / pi.c_second;
        }
        self.flux += 0.5 * self.dt * (half + self.half);
        self.half_prev2 = self.half_prev;
        self.half_prev = self.half;
        let hung = self.hung();
        self.bridge_v +=
            hung.x * (grid[0] - grid[1] - self.bridge_v) * self.dt / self.bridge.1.max(1e-15);
        self.grid = grid;
        self.cap = cap;
        self.half = half;

        let v = self.v;
        let plates = v.tubes_per_side * (tubes[0].ip + tubes[1].ip);
        let screens = v.tubes_per_side * (tubes[0].is + tubes[1].is);
        self.screen_v = tubes.map(|t| t.vs);
        if let Bias::Cathode { rk, ck } = v.bias {
            self.cathode += self.dt * (plates + screens - self.cathode / rk) / ck;
        }
        self.feed(plates, screens);
        let out = self.windings.update(half);
        if self.speaker_on {
            self.speaker.update(out);
        }
        if self.v.feedback.tap_ohms > 0.0 {
            self.network.update(out, tail_i);
        }
        if !(half.is_finite()
            && self.b_plus.is_finite()
            && self.cathode.is_finite()
            && self.flux.is_finite())
        {
            // Never expected, but a stuck NaN would silence the plugin until reloaded.
            self.reset();
            return 0.0;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f64 = 192_000.0;

    fn sine(amp: &mut PowerAmp, level: f64, hz: f64, secs: f64, presence: f64) -> Vec<f64> {
        let w = TAU * hz / SR;
        (0..(secs * SR) as usize)
            .map(|i| amp.process(level * (w * i as f64).sin(), presence))
            .collect()
    }

    fn peak(x: &[f64]) -> f64 {
        x.iter().fold(0.0f64, |m, v| m.max(v.abs()))
    }

    /// Amplitude of harmonic `k` of `hz` in the last half of `x`, relative to the fundamental.
    fn harmonic(x: &[f64], hz: f64, k: f64) -> f64 {
        let tail = &x[x.len() / 2..];
        let amp = |f: f64| {
            let w = TAU * f / SR;
            let (c, s) = tail.iter().enumerate().fold((0.0, 0.0), |(c, s), (i, v)| {
                (c + v * (w * i as f64).cos(), s + v * (w * i as f64).sin())
            });
            c.hypot(s)
        };
        amp(k * hz) / amp(hz)
    }

    #[test]
    fn mismatched_tubes_add_even_harmonics_and_stay_quiet_at_rest() {
        let values = PowerValues::BRITISH_CRUNCH;
        let matched = PowerValues {
            mismatch: 0.0,
            ..values
        };
        // Silence stays silent: the transformer starts at its idle flux, so no thump.
        let mut amp = PowerAmp::new(values, SR);
        let rest = sine(&mut amp, 0.0, 100.0, 0.2, 0.5);
        assert!(peak(&rest) < 1e-3, "rest {}", peak(&rest));
        // A clean note: the phase inverter's own imbalance leaves some second harmonic (about
        // 0.8%); weaker tubes on one side add to it, as push-pull no longer cancels theirs.
        let second = |values| {
            let mut amp = PowerAmp::new(values, SR);
            harmonic(&sine(&mut amp, 2.0, 200.0, 0.4, 0.5), 200.0, 2.0)
        };
        let (with, without) = (second(values), second(matched));
        assert!(with > 1.3 * without, "mismatched {with}, matched {without}");
        assert!(with < 0.02, "mismatched {with}");
    }

    #[test]
    fn idle_points() {
        for (values, lo, hi) in [
            (PowerValues::BRITISH_CRUNCH, -60.0, -20.0),
            (PowerValues::AMERICAN_CLEAN, -70.0, -25.0),
        ] {
            let (vg, _) = values.idle();
            assert!((lo..hi).contains(&vg), "{vg} V");
            let ip = values
                .tube_at(0, vg, values.b_plus, values.screen, values.screen)
                .ip;
            let Bias::Fixed { idle } = values.bias else {
                unreachable!()
            };
            assert!((ip - idle).abs() < 1e-6, "{ip} A");
        }
        // AC30-style cathode bias: around 10 V on the cathode, a hot idle current.
        let values = PowerValues::BRITISH_CHIME;
        let (_, vk) = values.idle();
        assert!((5.0..15.0).contains(&vk), "{vk} V");
        let per_tube = vk / 50.0 / 4.0;
        assert!((0.03..0.06).contains(&per_tube), "{per_tube} A");
    }

    #[test]
    fn matches_ngspice_static_transfer() {
        // `ngspice -b spice/push_pull.cir`: two EL34s per side, grids at the idle bias ± a.
        assert!((PowerValues::BRITISH_CRUNCH.idle().0 + 42.0168110740219).abs() < 1e-6);
        let values = PowerValues::BRITISH_CRUNCH;
        let amp = PowerAmp::new(values, SR);
        let (vg, _) = values.idle();
        // The second pair is 6% weaker: at a = 0 the output already sits off zero.
        for (a, want) in [
            (0.0, 1.596741),
            (1.0, 9.311118),
            (10.0, 78.19282),
            (30.0, 241.7550),
            (60.0, 431.0775),
        ] {
            let load = (4.0 / values.raa, 0.0);
            let (got, _) = amp.solve_output([vg + a, vg - a], 0.0, 0.0, amp.screen_v, load);
            assert!(
                (got - want).abs() < 0.01,
                "a = {a}: {got} vs {want} (grid {vg})"
            );
        }
    }

    #[test]
    fn fitted_tubes_match_ngspice_static_transfer() {
        // `ngspice -b spice/push_pull_fitted.cir`: the Clean's 6L6GCs and the Chime's EL84s.
        for (values, bias, points) in [
            (
                PowerValues::AMERICAN_CLEAN,
                -51.62913750714297,
                [7.0897, 11.1381, 27.8292, 50.3890, 248.7485],
            ),
            (
                PowerValues::BRITISH_CHIME,
                -10.61185794701952,
                [0.0000, 40.2032, 189.3946, 285.1908, 299.3562],
            ),
        ] {
            let amp = PowerAmp::new(values, SR);
            let (supply, k) = values.idle();
            assert!((supply - k - bias).abs() < 1e-6, "{supply} {k}");
            for (a, want) in [0.0, 1.0, 5.0, 10.0, 40.0].into_iter().zip(points) {
                let load = (4.0 / values.raa, 0.0);
                let grids = [supply + a, supply - a];
                let (got, _) = amp.solve_output(grids, k, 0.0, amp.screen_v, load);
                assert!((got - want).abs() < 0.01, "a = {a}: {got} vs {want}");
            }
        }
    }

    #[test]
    fn the_drawings_resistors_set_the_feedback() {
        // On 8 ohms, Presence's branch and the lows' left out: worked out by hand from the resistors,
        // the tap, the plate load and the open-loop gain.
        for (values, want) in [
            (PowerValues::BRITISH_CRUNCH, 4.9),
            (PowerValues::AMERICAN_CLEAN, 5.1),
            (PowerValues::AMERICAN_LEAD, 6.5),
        ] {
            let feedback = FeedbackValues {
                presence: crate::Presence::None,
                lows: None,
                ..values.feedback
            };
            let level = |feedback| {
                let mut amp = PowerAmp::new(PowerValues { feedback, ..values }, SR);
                peak(&sine(&mut amp, 0.01, 500.0, 0.2, 0.0)[19_200..])
            };
            let db = 20.0 * (level(FeedbackValues::NONE) / level(feedback)).log10();
            assert!((db - want).abs() < 0.5, "{db} dB, want {want}");
        }
    }

    #[test]
    fn loud_notes_charge_the_phase_inverters_capacitors() {
        // A loud burst's grid currents charge both grids' capacitors and leave the pair
        // biased elsewhere until they let go; then the amp is as it was.
        let mut amp = PowerAmp::new(PowerValues::BRITISH_CRUNCH, SR);
        let before = peak(&sine(&mut amp, 0.5, 1_000.0, 0.1, 0.5)[9_600..]);
        sine(&mut amp, 50.0, 200.0, 0.2, 0.5);
        assert!(amp.pi_cap.abs() > 2.0, "{} V", amp.pi_cap);
        assert!(amp.pi_second < -0.5, "{} V", amp.pi_second);
        sine(&mut amp, 0.0, 200.0, 5.0, 0.5);
        assert!(amp.pi_cap.abs() < 0.01, "{} V", amp.pi_cap);
        assert!(amp.pi_second.abs() < 0.01, "{} V", amp.pi_second);
        let later = peak(&sine(&mut amp, 0.5, 1_000.0, 0.1, 0.5)[9_600..]);
        assert!((later / before - 1.0).abs() < 0.01, "{before} {later}");
    }

    #[test]
    fn hard_drive_saturates_within_the_supply() {
        for values in [
            PowerValues::BRITISH_CRUNCH,
            PowerValues::AMERICAN_CLEAN,
            PowerValues::BRITISH_CHIME,
        ] {
            let mut amp = PowerAmp::new(values, SR);
            let soft = peak(&sine(&mut amp, 0.05, 200.0, 0.2, 0.5)[19_200..]);
            amp.reset();
            // Four thousand times the drive: the Twin's cold bias lowers its small-signal gain,
            // so its clipping starts at about 15 V of drive, past where the others clip.
            let hard = peak(&sine(&mut amp, 200.0, 200.0, 0.2, 0.5)[19_200..]);
            // Cut off between the peaks, the tubes let the supply rise towards its unloaded value.
            assert!(hard < amp.rectifiers.curves[0].peak, "{values:?}: {hard}");
            // ... gives far less than four thousand times the swing.
            assert!(hard < 800.0 * soft, "{values:?}: soft {soft}, hard {hard}");
        }
    }

    #[test]
    fn grid_current_shifts_the_bias_then_recovers() {
        let mut amp = PowerAmp::new(PowerValues::AMERICAN_CLEAN, SR);
        let rest = amp.cap[0];
        let shift = |amp: &PowerAmp| (amp.cap[0] - rest).abs().max((amp.cap[1] - rest).abs());
        // Hard enough to drive the grids past the cathode despite 12 dB of feedback.
        sine(&mut amp, 20.0, 200.0, 0.1, 0.5);
        let charged = shift(&amp);
        assert!(charged > 1.0, "{charged} V");
        // The phase inverter's second grid takes the longest: its leak returns to a tail that
        // follows it.
        sine(&mut amp, 0.0, 200.0, 5.0, 0.5);
        let left = shift(&amp);
        assert!(left < 0.01 * charged, "{left} V");
    }

    #[test]
    fn cathode_bias_compresses_long_loud_notes() {
        let mut amp = PowerAmp::new(PowerValues::BRITISH_CHIME, SR);
        let idle = amp.cathode;
        // Driven into class AB but short of grid current: the average current rises.
        let out = sine(&mut amp, 0.5, 200.0, 0.3, 0.5);
        assert!(amp.cathode > idle + 0.5, "{idle} → {}", amp.cathode);
        // The first cycles come out louder than the last.
        let first = peak(&out[..1_920]);
        let last = peak(&out[out.len() - 1_920..]);
        assert!(last < first, "first {first}, last {last}");
    }

    #[test]
    fn presence_brings_out_the_treble() {
        for values in [
            PowerValues::BRITISH_CRUNCH,
            PowerValues::BOUTIQUE_CRUNCH,
            PowerValues::AMERICAN_LEAD,
            PowerValues::CALIFORNIA_LEAD,
            PowerValues::RECTIFIED_LEAD,
            PowerValues::BAVARIAN_LEAD,
            PowerValues::BRITISH_CHIME,
        ] {
            let level = |presence: f64| {
                let mut amp = PowerAmp::new(values, SR);
                peak(&sine(&mut amp, 0.01, 6_000.0, 0.1, presence)[9_600..])
            };
            let db = 20.0 * (level(1.0) / level(0.0)).log10();
            assert!(db > 3.0, "{values:?}: {db} dB");
        }
    }

    /// The 5150's Presence network: nothing at 0, the highs' feedback gone at 10, the lows alone.
    #[test]
    fn shunt_presence_lifts_the_highs_only() {
        let level = |knob: f64, hz: f64| {
            let mut amp = PowerAmp::new(PowerValues::MODERN_HIGH_GAIN, SR);
            peak(&sine(&mut amp, 0.01, hz, 0.2, knob)[9_600..])
        };
        let lift = |hz: f64| 20.0 * (level(1.0, hz) / level(0.0, hz)).log10();
        let (low, high) = (lift(30.0), lift(4_000.0));
        assert!(low < 1.0 && (3.0..12.0).contains(&high), "{low} {high} dB");
    }

    /// The low-end control lifts the lows as the drawing's network does with the loop's own gain.
    #[test]
    fn depth_lifts_the_lows_as_the_originals_loop_does() {
        let run = |feedback, knob: f64, hz: f64| {
            let values = PowerValues {
                feedback,
                ..PowerValues::AMERICAN_LEAD
            };
            let mut amp = PowerAmp::new(values, SR);
            amp.set_resonance(knob);
            // Presence at 0: it takes feedback away too.
            peak(&sine(&mut amp, 0.01, hz, 0.2, 0.0)[9_600..])
        };
        let level = |knob, hz| run(FeedbackValues::SOLDANO, knob, hz);
        for knob in [0.5, 1.0] {
            for hz in [100.0, 600.0, 3_000.0] {
                let got = 20.0 * (level(knob, hz) / level(0.0, hz)).log10();
                // |1 + T| / |1 + T R / (R + Rp ∥ C)|, T the loop's gain, R = 39k + 4.7k. The 25k and
                // 0.1 µF of the Presence at 0 are left out: they take a fraction of a dB.
                let t = run(FeedbackValues::NONE, 0.0, hz) / level(0.0, hz) - 1.0;
                let (own, rp) = (43.7e3, 1e6 * Taper::Log.fraction(knob));
                let x = TAU * hz * rp * 4.7e-9;
                let (re, im) = (rp / (1.0 + x * x), -rp * x / (1.0 + x * x));
                let norm = (own + re).powi(2) + im * im;
                let (kr, ki) = (own * (own + re) / norm, -own * im / norm);
                let want = 20.0 * ((1.0 + t) / (1.0 + t * kr).hypot(t * ki)).log10();
                assert!(
                    (got - want).abs() < 0.6,
                    "{knob} {hz} Hz: {got} dB, want {want}"
                );
            }
        }
    }

    #[test]
    fn speaker_impedance_has_a_bass_peak_and_a_rising_top() {
        let z = |hz| Speaker::OPEN_BACK.impedance(hz);
        assert!((z(100.0) - 41.5).abs() < 0.5, "{}", z(100.0));
        assert!((6.0..10.0).contains(&z(400.0)), "{}", z(400.0));
        assert!((15.0..30.0).contains(&z(5_000.0)), "{}", z(5_000.0));
        // The closed 4x12: a lower, higher peak at 118 Hz.
        let closed = |hz| Speaker::CLOSED_4X12.impedance(hz);
        assert!((closed(118.0) - 21.5).abs() < 0.5, "{}", closed(118.0));
        assert!(closed(118.0) > closed(90.0) && closed(118.0) > closed(150.0));
        // The measured voice coil of a G12M, above its resonance.
        for (hz, want) in [
            (1_000.0, 11.9),
            (2_000.0, 16.0),
            (5_000.0, 25.1),
            (10_000.0, 36.2),
        ] {
            let z = Speaker::GREEN_4X12.impedance(hz);
            assert!((z / want - 1.0).abs() < 0.05, "{hz} Hz: {z}, want {want}");
        }
    }

    #[test]
    fn discrete_speaker_follows_the_analog_impedance() {
        // Drive the companion model with a sine voltage and read the current back.
        for (spk, hz) in [Speaker::OPEN_BACK, Speaker::V30_4X12]
            .into_iter()
            .flat_map(|spk| [50.0, 100.0, 400.0, 2_000.0, 8_000.0].map(|hz| (spk, hz)))
        {
            let mut load = SpeakerLoad::new(spk, 1.0, 1.0 / SR);
            let w = TAU * hz / SR;
            let n = (0.2 * SR) as usize;
            let mut peak_i = 0.0f64;
            for i in 0..n {
                let x = (w * i as f64).sin();
                let (g, j) = load.linear();
                if i > n / 2 {
                    peak_i = peak_i.max((g * x - j).abs());
                }
                load.update(x);
            }
            let z = 1.0 / peak_i;
            let want = spk.impedance(hz);
            assert!((z / want - 1.0).abs() < 0.01, "{hz} Hz: {z} vs {want}");
        }
    }

    /// Another cabinet while a low note plays: no step beyond the note's own, and soon the same
    /// sound as an amp that always had it.
    #[test]
    fn another_cabinet_plugs_in_without_a_click() {
        let run = |values: PowerValues, plug: usize| {
            let mut amp = PowerAmp::new(values, SR);
            amp.set_speaker_load(true);
            let note = |i: usize| 0.02 * (TAU * 100.0 * i as f64 / SR).sin();
            (0..SR as usize / 2)
                .map(|i| {
                    if i == plug {
                        amp.set_speaker(Some(Speaker::CLOSED_4X12));
                    }
                    amp.process(note(i), 0.5)
                })
                .collect::<Vec<f64>>()
        };
        let step = |y: &[f64]| y.windows(2).fold(0.0f64, |m, w| m.max((w[1] - w[0]).abs()));
        let values = PowerValues::BRITISH_CHIME;
        // Near the output's peak and near its zero.
        for plug in [48_000, 48_120, 48_240] {
            let y = run(values, plug);
            let before = step(&y[plug / 2..plug]);
            let after = step(&y[plug..]);
            assert!(after < before * 1.05, "{after} after {before}");
            let born = PowerValues {
                speaker: Speaker::CLOSED_4X12,
                ..values
            };
            let want = run(born, 0);
            let tail = y.len() - 2_000;
            let off = (y[tail..].iter().zip(&want[tail..]))
                .fold(0.0f64, |m, (a, b)| m.max((a - b).abs()));
            assert!(off < 0.01 * peak(&want[tail..]), "{off}");
        }
    }

    #[test]
    fn speaker_load_shapes_the_response_without_feedback() {
        // No feedback (British Chime): the pentodes are nearly a current source, so the output
        // follows the load's impedance. With feedback (American Clean) much less.
        let tilt = |values: PowerValues| {
            let level = |speaker: bool, hz: f64| {
                let mut amp = PowerAmp::new(values, SR);
                amp.set_speaker_load(speaker);
                peak(&sine(&mut amp, 0.1, hz, 0.3, 0.5)[(0.2 * SR) as usize..])
            };
            let db = |hz| 20.0 * (level(true, hz) / level(false, hz)).log10();
            (db(100.0) - db(400.0), db(5_000.0) - db(400.0))
        };
        let (bass, top) = tilt(PowerValues::BRITISH_CHIME);
        assert!(
            bass > 6.0 && top > 3.0,
            "chime: bass {bass} dB, top {top} dB"
        );
        let (bass_fb, top_fb) = tilt(PowerValues::AMERICAN_CLEAN);
        assert!(
            bass_fb > 0.5 && bass_fb < bass - 3.0,
            "clean: bass {bass_fb} dB"
        );
        assert!(top_fb < top, "clean: top {top_fb} dB");
    }

    #[test]
    fn preamp_supply_follows_the_screen_node_slowly() {
        let values = PowerValues::BRITISH_CRUNCH;
        let mut amp = PowerAmp::new(values, SR);
        sine(&mut amp, 0.0, 100.0, 0.05, 0.5);
        assert!(amp.droop().abs() < 1e-6, "idle {}", amp.droop());
        // A loud second: the screen node behind the choke sags, the preamp's supply after it.
        sine(&mut amp, 5.0, 100.0, 1.0, 0.5);
        let loaded = amp.droop();
        assert!((-0.1..-0.005).contains(&loaded), "loaded {loaded}");
        // It recovers over its 0.4 s time constant, not at once.
        sine(&mut amp, 0.0, 100.0, 0.1, 0.5);
        assert!(amp.droop() < 0.5 * loaded, "after 0.1 s {}", amp.droop());
        sine(&mut amp, 0.0, 100.0, 3.0, 0.5);
        assert!(amp.droop() > -2e-4, "after 3 s {}", amp.droop());
    }

    #[test]
    fn supply_sags_on_loud_chords_and_recovers() {
        for values in [
            PowerValues::BRITISH_CRUNCH,
            PowerValues::AMERICAN_CLEAN,
            PowerValues::BRITISH_CHIME,
        ] {
            let mut amp = PowerAmp::new(values, SR);
            sine(&mut amp, 0.0, 100.0, 0.05, 0.5);
            assert!(
                (amp.b_plus() - values.b_plus).abs() < 0.1,
                "{}",
                amp.b_plus()
            );
            sine(&mut amp, 10.0, 100.0, 0.2, 0.5);
            let sag = values.b_plus - amp.b_plus();
            assert!((3.0..60.0).contains(&sag), "{values:?}: {sag} V");
            // The Chime's inverter takes the longest: its second grid leaks to a tail that follows it.
            sine(&mut amp, 0.0, 100.0, 1.0, 0.5);
            assert!(
                (amp.b_plus() - values.b_plus).abs() < 0.5,
                "{}",
                amp.b_plus()
            );
        }
        // Cathode bias keeps the Chime's current almost steady, so it sags little for a valve rectifier's.
        let sag = |values: PowerValues| {
            let mut amp = PowerAmp::new(values, SR);
            sine(&mut amp, 5.0, 100.0, 0.2, 0.5);
            (values.b_plus - amp.b_plus()) / values.b_plus
        };
        let (chime, crunch, clean) = (
            sag(PowerValues::BRITISH_CHIME),
            sag(PowerValues::BRITISH_CRUNCH),
            sag(PowerValues::AMERICAN_CLEAN),
        );
        assert!(crunch > clean && crunch > chime, "{chime} {crunch} {clean}");
    }

    /// Typical operation into a capacitor, as the datasheets give it: AC volts a plate, supply
    /// impedance a plate, DC amps and volts. 5U4-GB (RCA) and 5AR4 (Sylvania).
    #[test]
    fn rectifier_tubes_follow_their_datasheets() {
        let near = |drop, [ac, ohms, amps, volts]: [f64; 4], within: f64| {
            let peak = ac * 2f64.sqrt();
            let supply = Supply {
                winding_r: ohms,
                reservoir_c: 40e-6,
                ..PowerValues::BRITISH_CHIME.supply
            };
            let mut ripple: Ripple = [0.0; 64];
            let got = (0..500)
                .rev()
                .map(|v| peak * v as f64 / 500.0)
                .find(|&v| Rectifier::average(peak, v, &supply, drop, &mut ripple) > amps)
                .unwrap();
            assert!(
                (got / volts - 1.0).abs() < within,
                "{ac} V: {got} V, sheet {volts} V"
            );
        };
        let one_5u4 = TWO_5U4 * 2f64.powf(2.0 / 3.0);
        near(one_5u4, [300.0, 21.0, 0.3, 290.0], 0.015);
        near(one_5u4, [450.0, 67.0, 0.275, 460.0], 0.015);
        near(GZ34, [300.0, 75.0, 0.25, 330.0], 0.05);
        near(GZ34, [400.0, 125.0, 0.25, 430.0], 0.05);
    }

    /// The windings of the amps whose drawings give them, against [`Supply::winding_r`].
    #[test]
    fn windings_are_the_drawings() {
        for (values, ac) in [
            (PowerValues::AMERICAN_CLEAN, 340.0),
            (PowerValues::RECTIFIED_LEAD, 350.0),
            (PowerValues::BRITISH_CHIME, 280.0),
        ] {
            let peak = PowerAmp::new(values, SR).rectifiers.curves[0].peak;
            assert!(
                (peak / 2f64.sqrt() / ac - 1.0).abs() < 0.01,
                "{ac} V: {} V",
                peak / 2f64.sqrt()
            );
        }
    }

    /// Plate supply, screens, inverter and preamp when the power tubes suddenly draw more for 0.3 s and
    /// then stop, against a real rectifier with its ripple and the drawings' filters: their
    /// share of the volts at rest, `ngspice -b spice/supply_sag.cir`.
    #[test]
    fn supply_sags_like_ngspice() {
        // Seconds after the step up, then the four nodes.
        type Shares = [[f64; 5]; 5];
        let clean: Shares = [
            [0.058, 0.9199, 0.9168, 0.9266, 0.9759],
            [0.108, 0.9203, 0.9130, 0.9206, 0.9529],
            [0.288, 0.9196, 0.9120, 0.9136, 0.9200],
            [0.358, 0.9991, 0.9952, 0.9846, 0.9399],
            [0.508, 0.9996, 0.9994, 0.9965, 0.9847],
        ];
        let chime: Shares = [
            [0.058, 0.9554, 0.8936, 0.9784, 0.9936],
            [0.108, 0.9485, 0.9248, 0.9588, 0.9808],
            [0.288, 0.9514, 0.9245, 0.9362, 0.9579],
            [0.358, 0.9959, 1.0285, 0.9552, 0.9648],
            [0.508, 0.9990, 1.0015, 0.9841, 0.9818],
        ];
        for (values, plates, screens, want) in [
            (PowerValues::AMERICAN_CLEAN, 0.295, 0.035, clean),
            (PowerValues::BRITISH_CHIME, 0.06, 0.03, chime),
        ] {
            let mut amp = PowerAmp::new(values, SR);
            let (idle, idle_screens) = values.idle_draw();
            let mut n = 0;
            for [t, shares @ ..] in want {
                while (n as f64) < t * SR {
                    let on = f64::from(u8::from((n as f64) < 0.3 * SR));
                    amp.feed(idle + on * plates, idle_screens + on * screens);
                    n += 1;
                }
                let got = [
                    amp.b_plus / values.b_plus,
                    amp.screen / values.screen,
                    1.0 + amp.inverter_droop,
                    1.0 + amp.droop,
                ];
                for (got, want) in got.iter().zip(shares) {
                    assert!(
                        (got - want).abs() < 0.013,
                        "{t} s: {got:.4}, ngspice {want}"
                    );
                }
            }
        }
    }

    #[test]
    fn sag_lowers_the_ceiling() {
        let values = PowerValues::BRITISH_CHIME;
        let stiff = PowerValues {
            supply: Supply {
                winding_r: 1e-3,
                rectifier: 0.0,
                ..values.supply
            },
            ..values
        };
        let late = |values: PowerValues| {
            let mut amp = PowerAmp::new(values, SR);
            let out = sine(&mut amp, 5.0, 100.0, 0.3, 0.5);
            peak(&out[out.len() - 9_600..])
        };
        let (sagging, firm) = (late(values), late(stiff));
        assert!(sagging < 0.97 * firm, "sag {sagging}, stiff {firm}");
    }

    /// The same power amp with an ideal transformer (`ideal`) or a core that never saturates.
    fn without_core(values: PowerValues, ideal: bool) -> PowerValues {
        PowerValues {
            transformer: Transformer {
                primary_h: if ideal {
                    1e9
                } else {
                    values.transformer.primary_h
                },
                quiet_h: if ideal {
                    1e9
                } else {
                    values.transformer.primary_h
                },
                saturation: 1e9,
                ..values.transformer
            },
            ..values
        }
    }

    /// Amplitude of the `hz` component of the last half of `x`.
    fn fundamental(x: &[f64], hz: f64) -> f64 {
        let w = TAU * hz / SR;
        let start = x.len() / 2;
        let (mut c, mut s) = (0.0, 0.0);
        for (i, v) in x.iter().enumerate().skip(start) {
            c += v * (w * i as f64).cos();
            s += v * (w * i as f64).sin();
        }
        2.0 * (c * c + s * s).sqrt() / (x.len() - start) as f64
    }

    #[test]
    fn transformer_rolls_off_the_deepest_bass() {
        // No feedback (British Chime): the primary inductance against the reflected load. A whisper
        // finds the iron's low initial permeability and loses more lows than a played note.
        let v = PowerValues::BRITISH_CHIME;
        let db = |drive: f64, hz: f64| {
            let level = |values| {
                let mut amp = PowerAmp::new(values, SR);
                fundamental(&sine(&mut amp, drive, hz, 0.6, 0.5), hz)
            };
            20.0 * (level(v) / level(without_core(v, true))).log10()
        };
        let (deep, low, mid) = (db(0.01, 40.0), db(0.01, 82.0), db(0.01, 1_000.0));
        println!("{deep} {low} {mid} {} {}", db(0.5, 40.0), db(0.5, 82.0));
        assert!(
            deep < low && low < -1.0,
            "40 Hz: {deep} dB, 82 Hz: {low} dB"
        );
        assert!(mid.abs() < 0.1, "1 kHz: {mid} dB");
        let played = db(0.5, 82.0);
        assert!((-0.5..0.1).contains(&played), "82 Hz, played: {played} dB");
    }

    #[test]
    fn core_saturates_on_loud_low_notes() {
        // The British Chime's transformer is the smallest for its power: it saturates first.
        let v = PowerValues::BRITISH_CHIME;
        let ratio = |hz: f64| {
            let level = |values| {
                let mut amp = PowerAmp::new(values, SR);
                amp.set_speaker_load(true);
                fundamental(&sine(&mut amp, 3.0, hz, 0.6, 0.5), hz)
            };
            level(v) / level(without_core(v, false))
        };
        let (deep, high) = (ratio(41.0), ratio(400.0));
        assert!(deep < 0.93, "41 Hz: {deep}");
        assert!((high - 1.0).abs() < 0.01, "400 Hz: {high}");
    }

    #[test]
    fn transformer_passes_no_dc() {
        // The two sides clip unevenly, so the plates' difference carries a DC part. The
        // primary inductance shorts it: what reaches the loudspeaker averages to zero.
        let mean = |values| {
            let mut amp = PowerAmp::new(values, SR);
            let out = sine(&mut amp, 3.0, 200.0, 1.0, 0.5);
            let tail = &out[(0.5 * SR) as usize..];
            tail.iter().sum::<f64>() / tail.len() as f64
        };
        let v = PowerValues::BRITISH_CRUNCH;
        let (with, ideal) = (mean(v), mean(without_core(v, true)));
        assert!(ideal.abs() > 1.0, "ideal transformer: {ideal} V");
        assert!(with.abs() < 0.1 * ideal.abs(), "with the core: {with} V");
    }

    /// Vintage's feedback flattens what the loudspeaker does to the response in Modern: its
    /// resonance stands out less, and the amp is quieter.
    #[test]
    fn opening_the_feedback_lets_the_speaker_through() {
        let level = |feedback: f64, hz: f64| {
            let mut amp = PowerAmp::new(PowerValues::RECTIFIED_LEAD, SR);
            amp.set_speaker_load(true);
            amp.set_feedback(feedback);
            let x = sine(&mut amp, 0.1, hz, 0.4, 0.5);
            20.0 * peak(&x[x.len() / 2..]).log10()
        };
        let bump = |feedback| level(feedback, 118.0) - level(feedback, 400.0);
        assert!(bump(0.0) > bump(1.0) + 3.0, "{} {}", bump(0.0), bump(1.0));
        assert!(level(0.0, 400.0) > level(1.0, 400.0) + 3.0);
    }

    #[test]
    fn rectifier_tubes_idle_lower_and_sag_more() {
        let b_plus = |tubes: bool, drive: f64| {
            let mut amp = PowerAmp::new(PowerValues::RECTIFIED_LEAD, SR);
            amp.set_tube_rectifier(tubes);
            sine(&mut amp, drive, 200.0, 0.5, 0.5);
            amp.b_plus()
        };
        let sag = |tubes| b_plus(tubes, 0.0) - b_plus(tubes, 30.0);
        assert!(b_plus(true, 0.0) < b_plus(false, 0.0) - 10.0);
        assert!(sag(true) > 1.4 * sag(false), "{} {}", sag(true), sag(false));
    }

    /// The whole power amp on hard hits, 6L6 with feedback, EL84 without and
    /// EL34 with its Presence at 8, against the same circuit
    /// in ngspice (`spice/power_amp_*.cir`). The EL34s are in `matches_ngspice_on_hard_hits`.
    #[test]
    fn whole_power_amp_matches_ngspice() {
        for (values, level, presence, want) in [
            (
                PowerValues::AMERICAN_CLEAN,
                12.0,
                0.5,
                include_str!("../../spice/power_amp_6l6.txt"),
            ),
            (
                PowerValues::BRITISH_CHIME,
                2.5,
                0.5,
                include_str!("../../spice/power_amp_el84.txt"),
            ),
            (
                PowerValues::BOUTIQUE_CRUNCH,
                5.0,
                0.8,
                include_str!("../../spice/power_amp_presence.txt"),
            ),
        ] {
            let mut amp = PowerAmp::new(values, SR);
            amp.set_speaker_load(true);
            // Two palm-muted low E's, the netlists' input.
            let hit = |t: f64| {
                let string: f64 = (1..=6)
                    .map(|k| (k as f64 * 517.8 * t).sin() / k as f64)
                    .sum();
                let t = t.max(0.0);
                level * (1.0 - (-t / 0.5e-3).exp()) * (-t / 30e-3).exp() * string
            };
            let ours: Vec<f64> = (0..19_200)
                .map(|i| i as f64 / SR)
                .map(|t| amp.process(hit(t - 5e-3) + hit(t - 55e-3), presence))
                .collect();
            let want: Vec<f64> = want
                .split_whitespace()
                .map(|v| v.parse().unwrap())
                .collect();
            assert_eq!(want.len(), 800);
            let (error, signal) = ours
                .iter()
                .step_by(24)
                .zip(&want)
                .fold((0.0, 0.0), |(e, s), (a, b)| {
                    (e + (a - b).powi(2), s + b * b)
                });
            let error = (error / signal).sqrt();
            // The 6L6 one is 7.3%: the table charges the second grid's capacitor 15% short.
            assert!(
                error < 0.08,
                "{:?}: {:.1}% off",
                values.inverter.tube,
                100.0 * error
            );
        }
    }
}
