//! Passive FMV tone stack (treble, middle, bass), solved as a linear circuit.
//!
//! All three archetypes use the FMV topology with their own values:
//!
//! ```text
//!  in ─Rs─┬─C1─ T ─┐ treble pot (top part)
//!         │        W ──── out ── Rload ── gnd
//!         │        │ treble pot (bottom part)
//!         │        A ──── bass pot ──── M ── mid pot ── gnd
//!         └─R1─ X ─┤C2 (X–A)            │
//!                  └──────C3 (X–M)──────┘
//! ```
//!
//! On amps whose first plate drives the stack, Rload is the Gain pot itself
//! ([`ToneStackValues::gain_pot`]): one circuit, down to the grid that hangs on its wiper.
//!
//! Capacitors are trapezoidal companion models, so the digital stack is the bilinear transform
//! of the analog one. The nodal matrix depends only on the knobs: its inverse is recomputed when
//! a knob moves, and each sample costs one 7×7 matrix-vector product.

use crate::Archetype;

const NODES: usize = 7;
const IN: usize = 0;
const TOP: usize = 1;
const OUT: usize = 2;
const A: usize = 3;
const X: usize = 4;
const M: usize = 5;
/// The Gain pot's wiper; tied to ground without one.
const W: usize = 6;
const CAPS: usize = 4;
/// End resistance of a pot, so no branch ever has zero ohms.
const POT_END_OHMS: f64 = 10.0;

/// How a pot's resistance follows its knob.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Taper {
    Linear,
    /// Audio taper: 10% of the resistance at noon.
    Log,
    /// An audio taper with its own curve: `(b^k - 1) / (b - 1)` of the resistance at `k`, where
    /// `Log` is `b` = 81. Flatter for a smaller `b`.
    Curve(f64),
    /// An audio taper as pots are made, two tracks of ink: this fraction of the resistance at
    /// noon, reached slowly, then a straight line to the end. A drawing's "5%A" is 0.05.
    Audio(f64),
}

impl Taper {
    pub fn fraction(self, knob: f64) -> f64 {
        let k = knob.clamp(0.0, 1.0);
        match self {
            Taper::Linear => k,
            Taper::Log => Taper::Curve(81.0).fraction(k),
            Taper::Curve(b) => (b.powf(k) - 1.0) / (b - 1.0),
            Taper::Audio(noon) if k < 0.5 => noon * (2.0 * k).powf(1.75),
            Taper::Audio(noon) => noon + (1.0 - noon) * (2.0 * k - 1.0),
        }
    }
}

/// Component values of one FMV stack and of what drives and loads it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ToneStackValues {
    /// Output impedance of the stage that drives the stack.
    pub source: f64,
    pub slope: f64,
    pub c_treble: f64,
    pub c_bass: f64,
    pub c_mid: f64,
    pub treble: (f64, Taper),
    pub bass: (f64, Taper),
    pub mid: (f64, Taper),
    /// What the stack drives: the next volume pot or grid.
    pub load: f64,
    /// The Gain pot, from the output to ground, instead of `load`. The next grid hangs straight
    /// on its wiper, and the Bright switch's capacitor ([`ToneStack::set_bright`]) goes round its
    /// top part.
    pub gain_pot: Option<(f64, Taper)>,
    /// A Presence knob here instead of in the power amp's feedback.
    pub presence: Option<PresenceShunt>,
    /// The Mid pot as three terminals, with this resistor from its top to ground: `c_mid` on the
    /// wiper, the Bass pot on the top. `None`: a rheostat under both.
    pub mid_top: Option<f64>,
    /// The Bass pot as three terminals: its wiper where the Mid resistance is, its far end on
    /// ground, so the part below the wiper is in parallel with that resistance.
    pub bass_grounded: bool,
    /// A resistor and a capacitor in series from the stack's input to ground.
    pub input_shunt: Option<(f64, f64)>,
}

/// A treble cut from the stack's output to ground: a resistor, a capacitor and a pot (as a
/// rheostat) in series. More pot, less cut.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PresenceShunt {
    pub r: f64,
    pub c: f64,
    pub pot: (f64, Taper),
}

impl PresenceShunt {
    fn ohms(&self, knob: f64) -> f64 {
        self.r + self.pot.0 * self.pot.1.fraction(knob)
    }
}

impl ToneStackValues {
    /// Reference: Fender Twin Reverb (AB763), driven by the first triode's plate.
    pub const AMERICAN_CLEAN: Self = Self {
        source: 38e3,
        slope: 100e3,
        c_treble: 250e-12,
        c_bass: 100e-9,
        c_mid: 47e-9,
        // Audio pots as they are made. The curve is fitted to the level of NAM captures of a reissue at
        // Volume 4, 6, 8 and 10.
        treble: (250e3, Taper::Curve(20.0)),
        bass: (250e3, Taper::Curve(20.0)),
        mid: (10e3, Taper::Curve(20.0)),
        load: 1e6,
        gain_pot: Some((1e6, Taper::Curve(20.0))),
        presence: None,
        mid_top: None,
        bass_grounded: false,
        input_shunt: None,
    };

    /// Reference: Marshall 1959 Super Lead, driven by the cathode follower.
    pub const BRITISH_CRUNCH: Self = Self {
        source: 1e3,
        slope: 33e3,
        c_treble: 470e-12,
        c_bass: 22e-9,
        c_mid: 22e-9,
        treble: (220e3, Taper::Linear),
        bass: (1e6, Taper::Log),
        mid: (25e3, Taper::Log),
        load: 1e6,
        gain_pot: None,
        presence: None,
        mid_top: None,
        bass_grounded: false,
        input_shunt: None,
    };

    /// Reference: the Vox Top Boost unit, Jennings drawing OS/010 of 1961. The Bass pot has all
    /// three terminals in the circuit and there is no Mid, but a fixed 10k: a linear 20k at noon.
    /// The load is the 220k to the phase inverter and the 220k of the normal channel, whose
    /// volume is at zero. The Treble is an audio pot, with the curve of real ones (18% at noon): the
    /// textbook 10% fits NAM captures of an AC30 less well.
    pub const BRITISH_CHIME: Self = Self {
        source: 1e3,
        slope: 100e3,
        c_treble: 50e-12,
        c_bass: 22e-9,
        c_mid: 22e-9,
        treble: (1e6, Taper::Curve(20.0)),
        bass: (1e6, Taper::Log),
        mid: (20e3, Taper::Linear),
        load: 440e3,
        gain_pot: None,
        presence: None,
        mid_top: None,
        bass_grounded: true,
        input_shunt: None,
    };

    /// Reference: JCM800 2203: the Marshall values with the 25k mid pot linear, as on the
    /// drawings. With an audio-taper mid the stack at noon scooped about 9 dB deeper than NAM
    /// captures of the real amp at every Gain.
    pub const BRITISH_LEAD: Self = Self {
        mid: (25e3, Taper::Linear),
        ..Self::BRITISH_CRUNCH
    };

    /// Reference: Trainwreck Express. Marshall caps with 250k treble and bass pots and a 50k mid,
    /// driven straight by the first triode's plate (100k) instead of a cathode follower. The
    /// bass and mid pots come from fits against captures of the real amp: with the Marshall's 1M
    /// and 25k every fit turned Bass down and Mid up.
    pub const BOUTIQUE_CRUNCH: Self = Self {
        source: 38e3,
        treble: (250e3, Taper::Linear),
        bass: (250e3, Taper::Log),
        mid: (50e3, Taper::Log),
        gain_pot: Some((1e6, Taper::Log)),
        ..Self::BRITISH_CRUNCH
    };

    /// Reference: Peavey 5150 (1992). No cathode follower: the last plate drives it through 470k
    /// into 33k (the Thevenin equivalent here; the loss is in [`crate::Chain::drive_db`]), with
    /// 10 nF and 47k to ground. The load is both channels' Post Gain pots.
    pub const MODERN_HIGH_GAIN: Self = Self {
        source: 30.8e3,
        slope: 47e3,
        c_treble: 570e-12,
        treble: (250e3, Taper::Linear),
        mid: (50e3, Taper::Linear),
        load: 500e3,
        mid_top: Some(47e3),
        input_shunt: Some((47e3, 10e-9)),
        ..Self::BRITISH_CRUNCH
    };

    /// Reference: Soldano SLO-100: the JCM800's stack with a 47k slope, after the cathode
    /// follower.
    pub const AMERICAN_LEAD: Self = Self {
        slope: 47e3,
        ..Self::BRITISH_LEAD
    };

    /// Reference: Mesa/Boogie Mark IIC+: the Twin's stack (250 pF, 100 nF, 47 nF),
    /// driven by the first triode's 150k plate, into the 1M Volume 1.
    pub const CALIFORNIA_LEAD: Self = Self {
        source: 36.5e3,
        treble: (250e3, Taper::Log),
        bass: (250e3, Taper::Log),
        mid: (10e3, Taper::Log),
        gain_pot: Some((1e6, Taper::Log)),
        ..Self::AMERICAN_CLEAN
    };

    /// Reference: Mesa/Boogie Dual Rectifier Rev F, red channel, after the cathode follower:
    /// 680 pF, 20 nF and 20 nF, a 47k slope, and the channel's own Presence on the output.
    pub const RECTIFIED_LEAD: Self = Self {
        slope: 47e3,
        c_treble: 680e-12,
        c_bass: 20e-9,
        c_mid: 20e-9,
        treble: (250e3, Taper::Linear),
        presence: Some(PresenceShunt {
            r: 22e3,
            c: 3e-9,
            pot: (25e3, Taper::Linear),
        }),
        ..Self::BRITISH_LEAD
    };

    /// Reference: the same amp's orange channel: 500 pF, and the shunt fixed. Its Presence is in
    /// the power amp.
    pub const RECTIFIED_ORANGE: Self = Self {
        c_treble: 500e-12,
        presence: Some(PresenceShunt {
            r: 22e3,
            c: 3e-9,
            pot: (0.0, Taper::Linear),
        }),
        ..Self::RECTIFIED_LEAD
    };

    /// Reference: Bogner Ecstasy 101B, blue and red channels: the JCM800's with a 250k treble.
    pub const BAVARIAN_LEAD: Self = Self {
        treble: (250e3, Taper::Linear),
        ..Self::BRITISH_LEAD
    };

    /// Reference: the same amp's clean channel: a Fender's, on the first triode's plate.
    pub const BAVARIAN_CLEAN: Self = Self {
        c_treble: 220e-12,
        treble: (250e3, Taper::Log),
        bass: (250e3, Taper::Log),
        mid: (25e3, Taper::Log),
        gain_pot: Some((1e6, Taper::Log)),
        ..Self::AMERICAN_CLEAN
    };

    pub fn for_archetype(archetype: Archetype) -> Self {
        match archetype {
            Archetype::AmericanClean => Self::AMERICAN_CLEAN,
            Archetype::BritishCrunch => Self::BRITISH_CRUNCH,
            Archetype::BritishLead => Self::BRITISH_LEAD,
            Archetype::BritishChime => Self::BRITISH_CHIME,
            Archetype::BoutiqueCrunch => Self::BOUTIQUE_CRUNCH,
            Archetype::ModernHighGain => Self::MODERN_HIGH_GAIN,
            Archetype::AmericanLead => Self::AMERICAN_LEAD,
            // The Marshall stack, as on the JCM800.
            Archetype::BoutiqueLead => Self::BRITISH_LEAD,
            Archetype::CaliforniaLead => Self::CALIFORNIA_LEAD,
            Archetype::RectifiedLead => Self::RECTIFIED_LEAD,
            Archetype::BavarianLead => Self::BAVARIAN_LEAD,
        }
    }

    /// Resistors (node, other node or ground, ohms) for knobs in `0..=1`.
    fn resistors(
        &self,
        [bass, mid, treble]: [f64; 3],
        gain: f64,
    ) -> [(usize, Option<usize>, f64); 11] {
        let pot = |(ohms, taper): (f64, Taper), knob: f64| ohms * taper.fraction(knob);
        let t = pot(self.treble, treble);
        let bass = pot(self.bass, bass) + POT_END_OHMS;
        let mid = pot(self.mid, mid) + POT_END_OHMS;
        let mid = if self.bass_grounded {
            let below = self.bass.0 - bass + 2.0 * POT_END_OHMS;
            mid * below / (mid + below)
        } else {
            mid
        };
        // The Mid pot's top joins only resistors (Bass, the pot's upper part, `mid_top`): the
        // delta equivalent of that star takes it out of the circuit.
        let (a_m, a_gnd, m_gnd) = match self.mid_top {
            Some(top) => {
                let upper = self.mid.0 - mid + 2.0 * POT_END_OHMS;
                let sum = bass * upper + upper * top + top * bass;
                (sum / top, sum / upper, sum / bass)
            }
            None => (bass, f64::INFINITY, f64::INFINITY),
        };
        let (load, top, bottom) = match self.gain_pot {
            Some((ohms, taper)) => {
                let bottom = ohms * taper.fraction(gain);
                let top = ohms - bottom + POT_END_OHMS;
                (f64::INFINITY, top, bottom + POT_END_OHMS)
            }
            None => (self.load, f64::INFINITY, 1.0),
        };
        [
            (IN, None, self.source),
            (TOP, Some(OUT), self.treble.0 - t + POT_END_OHMS),
            (OUT, Some(A), t + POT_END_OHMS),
            (OUT, None, load),
            (IN, Some(X), self.slope),
            (A, Some(M), a_m),
            (M, None, mid),
            (A, None, a_gnd),
            (M, None, m_gnd),
            (OUT, Some(W), top),
            (W, None, bottom),
        ]
    }

    /// Capacitors (node, node, farads).
    fn capacitors(&self, bright: f64) -> [(usize, usize, f64); CAPS] {
        [
            (IN, TOP, self.c_treble),
            (X, A, self.c_bass),
            (X, M, self.c_mid),
            (OUT, W, self.gain_pot.map_or(0.0, |_| bright)),
        ]
    }

    /// Analog response from the source voltage to the output at `hz`, as (magnitude, phase).
    /// Knobs in `0..=1`, [`ToneStackValues::presence`] at noon. For tests and calibration, not for the audio thread.
    pub fn analog_response(&self, bass: f64, mid: f64, treble: f64, hz: f64) -> (f64, f64) {
        let mut i = [0.0; 2 * NODES];
        i[IN] = 1.0 / self.source;
        let v = self.solve_ac([bass, mid, treble], (1.0, 0.0), hz, i);
        let (re, im) = (v[OUT], v[OUT + NODES]);
        (re.hypot(im), im.atan2(re))
    }

    /// Analog gain from the source voltage to the grid on the Gain pot's wiper, for the Gain knob
    /// and the Bright capacitor in farads. For tests.
    #[cfg(test)]
    pub(crate) fn grid_gain(&self, tone: [f64; 3], gain: f64, bright: f64, hz: f64) -> f64 {
        let mut i = [0.0; 2 * NODES];
        i[IN] = 1.0 / self.source;
        let v = self.solve_ac(tone, (gain, bright), hz, i);
        v[W].hypot(v[W + NODES])
    }

    /// Node voltages (real parts, then imaginary parts) for real current injections `i` at `hz`.
    fn solve_ac(
        &self,
        tone: [f64; 3],
        (gain, bright): (f64, f64),
        hz: f64,
        i: [f64; 2 * NODES],
    ) -> [f64; 2 * NODES] {
        // (G + jB) v = i, solved as the real system [G −B; B G].
        let w = std::f64::consts::TAU * hz;
        let mut m = [[0.0; 2 * NODES]; 2 * NODES];
        let mut g = [[0.0; NODES]; NODES];
        let mut b = [[0.0; NODES]; NODES];
        for (p, q, ohms) in self.resistors(tone, gain) {
            stamp(&mut g, p, q, 1.0 / ohms);
        }
        for (p, q, farads) in self.capacitors(bright) {
            stamp(&mut b, p, Some(q), w * farads);
        }
        if let Some(shunt) = self.presence {
            let (r, x) = (shunt.ohms(0.5), 1.0 / (w * shunt.c));
            stamp(&mut g, OUT, None, r / (r * r + x * x));
            stamp(&mut b, OUT, None, x / (r * r + x * x));
        }
        if let Some((r, c)) = self.input_shunt {
            let x = 1.0 / (w * c);
            stamp(&mut g, IN, None, r / (r * r + x * x));
            stamp(&mut b, IN, None, x / (r * r + x * x));
        }
        for r in 0..NODES {
            for c in 0..NODES {
                m[r][c] = g[r][c];
                m[r][c + NODES] = -b[r][c];
                m[r + NODES][c] = b[r][c];
                m[r + NODES][c + NODES] = g[r][c];
            }
        }
        solve(m, i)
    }
}

/// Add a conductance between `p` and `q` (or ground) to a nodal matrix.
pub(crate) fn stamp<const N: usize>(m: &mut [[f64; N]; N], p: usize, q: Option<usize>, g: f64) {
    m[p][p] += g;
    if let Some(q) = q {
        m[q][q] += g;
        m[p][q] -= g;
        m[q][p] -= g;
    }
}

/// Gaussian elimination with partial pivoting. The nodal matrices here are never singular.
pub(crate) fn solve<const N: usize>(mut m: [[f64; N]; N], mut b: [f64; N]) -> [f64; N] {
    for col in 0..N {
        let pivot = (col..N)
            .max_by(|&i, &j| m[i][col].abs().total_cmp(&m[j][col].abs()))
            .unwrap_or(col);
        m.swap(col, pivot);
        b.swap(col, pivot);
        for row in col + 1..N {
            let f = m[row][col] / m[col][col];
            if f != 0.0 {
                let pivot_row = m[col];
                for (x, p) in m[row][col..].iter_mut().zip(&pivot_row[col..]) {
                    *x -= f * p;
                }
                b[row] -= f * b[col];
            }
        }
    }
    let mut x = [0.0; N];
    for row in (0..N).rev() {
        let tail: f64 = (row + 1..N).map(|k| m[row][k] * x[k]).sum();
        x[row] = (b[row] - tail) / m[row][row];
    }
    x
}

/// One tone stack running sample by sample. Real-time safe.
pub struct ToneStack {
    values: ToneStackValues,
    sample_rate: f64,
    knobs: [f64; 3],
    gain: f64,
    /// The Bright switch's capacitor, in farads.
    bright: f64,
    inverse: [[f64; NODES]; NODES],
    /// Companion conductance and history current of each capacitor.
    gc: [f64; CAPS],
    history: [f64; CAPS],
    /// Node voltages of the sample in progress with no grid current.
    v: [f64; NODES],
    shunt_rest: f64,
    in_rest: f64,
    presence: f64,
    /// The Presence branch's conductance (0 without one), half a sample over its capacitance,
    /// and its state: the capacitor's voltage and current.
    shunt_g: f64,
    shunt_z: f64,
    shunt_v: f64,
    shunt_i: f64,
    /// The same for [`ToneStackValues::input_shunt`].
    in_g: f64,
    in_z: f64,
    in_v: f64,
    in_i: f64,
}

impl ToneStack {
    pub fn new(values: ToneStackValues, sample_rate: f64) -> Self {
        let mut stack = Self {
            values,
            sample_rate,
            knobs: [0.5; 3],
            gain: 0.5,
            bright: 0.0,
            inverse: [[0.0; NODES]; NODES],
            gc: [0.0; CAPS],
            history: [0.0; CAPS],
            v: [0.0; NODES],
            shunt_rest: 0.0,
            in_rest: 0.0,
            presence: 0.5,
            shunt_g: 0.0,
            shunt_z: 0.0,
            shunt_v: 0.0,
            shunt_i: 0.0,
            in_g: 0.0,
            in_z: 0.0,
            in_v: 0.0,
            in_i: 0.0,
        };
        stack.set_sample_rate(sample_rate);
        stack
    }

    pub fn set_sample_rate(&mut self, sample_rate: f64) {
        self.sample_rate = sample_rate;
        self.set_capacitors();
        self.reset();
    }

    fn set_capacitors(&mut self) {
        let capacitors = self.values.capacitors(self.bright);
        for (gc, (_, _, farads)) in self.gc.iter_mut().zip(capacitors) {
            *gc = 2.0 * farads * self.sample_rate;
        }
        self.rebuild();
    }

    /// The capacitor round the top of the Gain pot, zero for none. Ramp it: a jump clicks.
    pub fn set_bright(&mut self, farads: f64) {
        if farads != self.bright {
            self.bright = farads;
            let before = self.gc[CAPS - 1];
            self.set_capacitors();
            // The voltage on it stays.
            if before > 0.0 {
                self.history[CAPS - 1] *= self.gc[CAPS - 1] / before;
            }
        }
    }

    /// The Gain knob, in `0..=1`. Nothing without [`ToneStackValues::gain_pot`].
    pub fn set_gain(&mut self, knob: f64) {
        if self.values.gain_pot.is_some() && knob != self.gain {
            self.gain = knob;
            self.rebuild();
        }
    }

    /// Switch to other component values. Clears the state.
    pub fn set_values(&mut self, values: ToneStackValues) {
        self.values = values;
        self.set_sample_rate(self.sample_rate);
    }

    pub fn values(&self) -> ToneStackValues {
        self.values
    }

    /// Knobs in `0..=1`. The capacitor state carries over, so moving a knob does not click.
    pub fn set_knobs(&mut self, bass: f64, mid: f64, treble: f64) {
        let knobs = [bass, mid, treble];
        if knobs != self.knobs {
            self.knobs = knobs;
            self.rebuild();
        }
    }

    /// [`ToneStackValues::presence`]'s knob, in `0..=1`. Nothing without one.
    pub fn set_presence(&mut self, knob: f64) {
        if self.values.presence.is_some() && knob != self.presence {
            self.presence = knob;
            self.rebuild();
        }
    }

    pub fn reset(&mut self) {
        self.history = [0.0; CAPS];
        (self.shunt_v, self.shunt_i) = (0.0, 0.0);
        (self.in_v, self.in_i) = (0.0, 0.0);
    }

    /// The circuit's resistance seen from the grid on the Gain pot's wiper within one sample: what
    /// its current works against ([`ToneStack::open_circuit`]).
    pub fn grid_resistance(&self) -> f64 {
        self.inverse[W][W]
    }

    /// The same seen from the input, `source` included: what a cathode follower drives. After
    /// `open_circuit(0.0)` the input is at the first value with no current into it, and climbs by the
    /// second for each amp ([`ToneStack::drive`]).
    #[inline]
    pub fn input_node(&self) -> (f64, f64) {
        (self.v[IN], self.inverse[IN][IN])
    }

    /// End a sample started with `open_circuit(0.0)` with `amps` into the input; output voltage out.
    #[inline]
    pub fn drive(&mut self, amps: f64) -> f64 {
        for (v, row) in self.v.iter_mut().zip(&self.inverse) {
            *v += row[IN] * amps;
        }
        self.commit(0.0);
        self.v[OUT]
    }

    fn rebuild(&mut self) {
        let mut g = [[0.0; NODES]; NODES];
        for (p, q, ohms) in self.values.resistors(self.knobs, self.gain) {
            stamp(&mut g, p, q, 1.0 / ohms);
        }
        for (&gc, (p, q, _)) in self.gc.iter().zip(self.values.capacitors(self.bright)) {
            stamp(&mut g, p, Some(q), gc);
        }
        (self.shunt_g, self.shunt_z) = self.values.presence.map_or((0.0, 0.0), |shunt| {
            let z = 0.5 / (shunt.c * self.sample_rate);
            (1.0 / (shunt.ohms(self.presence) + z), z)
        });
        stamp(&mut g, OUT, None, self.shunt_g);
        (self.in_g, self.in_z) = self.values.input_shunt.map_or((0.0, 0.0), |(r, c)| {
            let z = 0.5 / (c * self.sample_rate);
            (1.0 / (r + z), z)
        });
        stamp(&mut g, IN, None, self.in_g);
        for col in 0..NODES {
            let mut unit = [0.0; NODES];
            unit[col] = 1.0;
            let x = solve(g, unit);
            for (row, value) in self.inverse.iter_mut().zip(x) {
                row[col] = value;
            }
        }
    }

    /// One sample: source voltage in, output voltage out.
    #[inline]
    pub fn process(&mut self, vin: f64) -> f64 {
        self.open_circuit(vin);
        self.commit(0.0);
        self.v[OUT]
    }

    /// Start a sample: the voltage on the Gain pot's wiper with no grid current. With grid current
    /// `ig` it sits at `v − grid_resistance · ig`; end the sample with [`ToneStack::commit`].
    #[inline]
    pub fn open_circuit(&mut self, vin: f64) -> f64 {
        let mut i = [0.0; NODES];
        i[IN] = vin / self.values.source;
        for (&j, &(p, q, _)) in self.history.iter().zip(&self.values.capacitors(0.0)) {
            i[p] += j;
            i[q] -= j;
        }
        // The Presence branch: a resistor and a trapezoidal capacitor in series.
        self.shunt_rest = self.shunt_v + self.shunt_z * self.shunt_i;
        i[OUT] += self.shunt_g * self.shunt_rest;
        self.in_rest = self.in_v + self.in_z * self.in_i;
        i[IN] += self.in_g * self.in_rest;
        for (v, row) in self.v.iter_mut().zip(&self.inverse) {
            *v = row.iter().zip(&i).map(|(a, b)| a * b).sum();
        }
        self.v[W]
    }

    /// End the sample with `ig` amps flowing out of the wiper into the tube: the current goes back
    /// through the pot and charges the stack's capacitors.
    #[inline]
    pub fn commit(&mut self, ig: f64) {
        for (v, row) in self.v.iter_mut().zip(&self.inverse) {
            *v -= row[W] * ig;
        }
        let v = &self.v;
        let caps = self.values.capacitors(0.0);
        for ((j, &gc), &(p, q, _)) in self.history.iter_mut().zip(&self.gc).zip(&caps) {
            // Trapezoidal rule: next history = 2·G·v − history.
            *j = 2.0 * gc * (v[p] - v[q]) - *j;
        }
        self.shunt_i = self.shunt_g * (v[OUT] - self.shunt_rest);
        self.shunt_v = self.shunt_rest + self.shunt_z * self.shunt_i;
        self.in_i = self.in_g * (v[IN] - self.in_rest);
        self.in_v = self.in_rest + self.in_z * self.in_i;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FREQS: [f64; 5] = [100.0, 300.0, 1_000.0, 3_000.0, 8_000.0];

    fn db(values: &ToneStackValues, (bass, mid, treble): (f64, f64, f64), hz: f64) -> f64 {
        20.0 * values.analog_response(bass, mid, treble, hz).0.log10()
    }

    #[test]
    fn matches_ngspice() {
        // `ngspice -b spice/tone_stacks.cir`, vdb at 100, 300, 1k, 3k, 8k Hz.
        let noon = (0.5, 0.5, 0.5);
        let set2 = (0.8, 0.2, 0.3);
        let cases = [
            (
                ToneStackValues::AMERICAN_CLEAN,
                noon,
                [-16.6877, -23.5863, -27.6917, -20.0942, -18.1912],
            ),
            (
                ToneStackValues::AMERICAN_CLEAN,
                set2,
                [-13.8474, -22.6729, -35.2317, -28.2240, -25.9720],
            ),
            (
                ToneStackValues::BRITISH_CRUNCH,
                noon,
                [-5.45698, -7.74485, -13.0043, -7.55307, -6.32138],
            ),
            (
                ToneStackValues::BRITISH_CRUNCH,
                set2,
                [-2.50823, -6.33102, -16.5676, -12.5139, -11.0956],
            ),
            (
                ToneStackValues::BRITISH_CHIME,
                noon,
                [-12.6537, -16.2947, -21.6973, -17.606, -14.9889],
            ),
            (
                ToneStackValues::BRITISH_CHIME,
                set2,
                [-8.20463, -14.7443, -24.5829, -23.6282, -20.8875],
            ),
            (
                ToneStackValues::BRITISH_CHIME,
                (1.0, 0.5, 0.7),
                [-11.0782, -19.4972, -31.1273, -17.1183, -13.291],
            ),
        ];
        for (values, knobs, expected) in cases {
            for (hz, want) in FREQS.into_iter().zip(expected) {
                let got = db(&values, knobs, hz);
                assert!(
                    (got - want).abs() < 0.01,
                    "{values:?} {knobs:?} {hz} Hz: {got} vs {want}"
                );
            }
        }
    }

    #[test]
    fn digital_stack_follows_the_analog_one() {
        let sr = 192_000.0;
        for archetype in Archetype::ALL {
            let values = ToneStackValues::for_archetype(archetype);
            let mut stack = ToneStack::new(values, sr);
            stack.set_knobs(0.7, 0.3, 0.6);
            for hz in FREQS {
                stack.reset();
                let n = (sr * 0.25) as usize;
                let w = std::f64::consts::TAU * hz / sr;
                let out: Vec<f64> = (0..n)
                    .map(|i| stack.process((w * i as f64).sin()))
                    .collect();
                // Amplitude from the RMS: the largest sample misses the crest by up to
                // 0.075 dB at 8 kHz (24 samples a cycle), depending on the phase.
                let tail = &out[n / 2..];
                let peak =
                    (2.0 * tail.iter().map(|v| v * v).sum::<f64>() / tail.len() as f64).sqrt();
                let want = values.analog_response(0.7, 0.3, 0.6, hz).0;
                let err = 20.0 * (peak / want).log10();
                assert!(err.abs() < 0.05, "{archetype:?} {hz} Hz: {err} dB");
            }
        }
    }

    #[test]
    fn each_knob_does_its_job() {
        for archetype in Archetype::ALL {
            let v = ToneStackValues::for_archetype(archetype);
            let rise =
                |lo: (f64, f64, f64), hi: (f64, f64, f64), hz: f64| db(&v, hi, hz) - db(&v, lo, hz);
            assert!(
                rise((0.0, 0.5, 0.5), (1.0, 0.5, 0.5), 100.0) > 6.0,
                "{archetype:?} bass"
            );
            // The Rectified Lead's Presence shunt takes some of the Mid's reach.
            let least = if v.presence.is_some() { 5.5 } else { 6.0 };
            assert!(
                rise((0.5, 0.0, 0.5), (0.5, 1.0, 0.5), 600.0) > least,
                "{archetype:?} mid"
            );
            assert!(
                rise((0.5, 0.5, 0.0), (0.5, 0.5, 1.0), 4_000.0) > 6.0,
                "{archetype:?} treble"
            );
        }
    }

    #[test]
    fn knob_moves_do_not_click() {
        let mut stack = ToneStack::new(ToneStackValues::BRITISH_CRUNCH, 192_000.0);
        let w = std::f64::consts::TAU * 220.0 / 192_000.0;
        let mut prev = 0.0;
        let mut max_step = 0.0f64;
        for i in 0..96_000 {
            if i % 16 == 0 {
                let k = (i as f64 / 96_000.0).min(1.0);
                stack.set_knobs(k, 1.0 - k, k);
            }
            let y = stack.process((w * i as f64).sin());
            if i > 1_000 {
                max_step = max_step.max((y - prev).abs());
            }
            prev = y;
        }
        // A full-scale 220 Hz sine moves at most 0.0072 per sample at 192 kHz.
        assert!(max_step < 0.0072, "{max_step}");
    }

    #[test]
    fn audio_taper_is_ten_percent_at_noon() {
        assert!((Taper::Log.fraction(0.5) - 0.1).abs() < 1e-12);
        assert_eq!(Taper::Log.fraction(0.0), 0.0);
        assert!((Taper::Log.fraction(1.0) - 1.0).abs() < 1e-12);
        assert_eq!(Taper::Linear.fraction(2.0), 1.0);
        assert_eq!(Taper::Curve(81.0).fraction(0.3), Taper::Log.fraction(0.3));
        // A smaller base is flatter: more of the resistance at noon, the same at the ends.
        assert!(Taper::Curve(8.0).fraction(0.5) > 0.25);
        assert!((Taper::Curve(8.0).fraction(1.0) - 1.0).abs() < 1e-12);
        // Two tracks: a 5%A pot is at 5% where they meet, and still goes from end to end.
        let pot = Taper::Audio(0.05);
        assert_eq!([0.0, 0.5, 1.0].map(|k| pot.fraction(k)), [0.0, 0.05, 1.0]);
        assert!((pot.fraction(0.4999) - 0.05).abs() < 1e-4);
    }

    /// The Presence branch's trapezoidal model against the analog circuit, and the knob's reach.
    #[test]
    fn the_presence_shunt_cuts_the_treble() {
        let values = ToneStackValues::RECTIFIED_LEAD;
        let sr = 192_000.0;
        let level = |presence: f64, hz: f64| {
            let mut stack = ToneStack::new(values, sr);
            stack.set_presence(presence);
            let w = std::f64::consts::TAU * hz / sr;
            let peak = (0..19_200)
                .map(|i| (i, stack.process((w * i as f64).sin())))
                .filter(|(i, _)| *i > 9_600)
                .fold(0.0f64, |m, (_, v)| m.max(v.abs()));
            20.0 * peak.log10()
        };
        for hz in FREQS {
            let want = db(&values, (0.5, 0.5, 0.5), hz);
            let got = level(0.5, hz);
            assert!((got - want).abs() < 0.15, "{hz} Hz: {got} dB, want {want}");
        }
        let without = ToneStackValues {
            presence: None,
            mid_top: None,
            input_shunt: None,
            ..values
        };
        assert!(db(&without, (0.5, 0.5, 0.5), 8e3) > level(1.0, 8e3) + 1.0);
        assert!(level(1.0, 8e3) > level(0.0, 8e3) + 3.0);
        assert!((level(1.0, 100.0) - level(0.0, 100.0)).abs() < 0.5);
    }
}
