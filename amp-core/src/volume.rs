//! The Gain pot of the British Crunch as a circuit: the 1959's coupling capacitor, volume pot
//! with its bright capacitor, and the 470k ∥ 470 pF mixer into the second triode.
//!
//! ```text
//!  plate ─Rs─ S ─Cc─ P ─┬─ pot (top part) ─┬─ W ── Rmix ∥ Cmix ── G ── to V2
//!                       └──── Cbright ─────┘   │                 │
//!                                          pot (bottom)   Rother ∥ Cother
//!                                              │                 │
//!                                             gnd               gnd
//! ```
//!
//! The bright capacitor goes round the top of the pot, so with the knob below full the highs
//! skip the attenuation; the mixer's 470 pF does the same for the 470k. Together they keep the
//! low end out of the second stage and feed it the upper mids and highs: the Plexi's bite. The
//! other channel's mixer resistor (its volume at zero) is the load. Like the tone stack, it is
//! solved as a linear nodal circuit with trapezoidal capacitors; the inverse is rebuilt when the
//! knob moves.

use crate::Taper;
use crate::tonestack::{solve, stamp};

const NODES: usize = 7;
const S: usize = 0;
const P: usize = 1;
const W: usize = 2;
const G: usize = 3;
/// The normal channel's plate, coupling capacitor and volume wiper, when the inputs are
/// jumped; otherwise tied to ground and unused.
const S2: usize = 4;
const P2: usize = 5;
const W2: usize = 6;
const CAPS: usize = 5;
const POT_END_OHMS: f64 = 10.0;

/// The normal channel of a jumped 1959: its own triode (see [`crate::Jumped`])
/// couples through `c_couple` into its volume pot, whose wiper meets the mixer through the
/// `r_other` ∥ `c_other` that otherwise goes to ground.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NormalChannel {
    pub source: f64,
    pub c_couple: f64,
    pub pot: (f64, Taper),
}

impl NormalChannel {
    /// The 1959's: 22 nF into a 1M log volume, driven like the high-treble side.
    pub const SUPER_LEAD: Self = Self {
        source: 38e3,
        c_couple: 22e-9,
        pot: (1e6, Taper::Log),
    };
}

/// Component values of the volume network.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VolumeValues {
    /// Output impedance of the plate that drives it.
    pub source: f64,
    pub c_couple: f64,
    pub pot: (f64, Taper),
    pub c_bright: f64,
    /// Fixed resistor between the coupling capacitor and the top of the pot, inside the
    /// bright capacitor's span (the JVM's 470k); 0 for none. Not used with `mixer_first`.
    pub r_top: f64,
    pub r_mix: f64,
    pub c_mix: f64,
    /// The other channel's mixer resistor and capacitor, to ground through its volume at zero.
    pub r_other: f64,
    pub c_other: f64,
    /// From the top of the pot to ground, with `mixer_first`; infinite for none.
    pub r_shunt: f64,
    /// The mixer sits between the coupling capacitor and the top of the pot (JCM800 2203)
    /// instead of after the wiper; `r_other` and `c_other` then load the wiper.
    pub mixer_first: bool,
    /// With `mixer_first`: resistors from the top of the pot to its wiper and to ground, infinite
    /// for none. The first flattens the pot's curve.
    pub r_top_wiper: f64,
    pub r_top_ground: f64,
    /// With `mixer_first`: a second resistor and capacitor, in parallel, before the mixer's.
    /// Not together with `normal`, whose node it uses.
    pub pre_mix: Option<(f64, f64)>,
    /// The normal channel, when the inputs are jumped. Its volume follows the same knob.
    pub normal: Option<NormalChannel>,
}

impl VolumeValues {
    /// Marshall 1959 Super Lead, high-treble channel, with the normal channel's volume at zero.
    /// The July 1970 drawing couples its plate through 2.2 nF (22 nF is the normal channel's);
    /// 4.7 nF, as on other years, matched NAM captures of a real 1959 better: with 2.2 nF the
    /// driven capture's lows came out about 6 dB thin.
    pub const SUPER_LEAD: Self = Self {
        source: 38e3,
        c_couple: 4.7e-9,
        pot: (1e6, Taper::Log),
        c_bright: 5e-9,
        r_top: 0.0,
        r_mix: 470e3,
        c_mix: 470e-12,
        r_other: 470e3,
        c_other: 470e-12,
        r_shunt: f64::INFINITY,
        mixer_first: false,
        r_top_wiper: f64::INFINITY,
        r_top_ground: f64::INFINITY,
        pre_mix: None,
        normal: None,
    };

    /// The same with the inputs jumped: the normal channel's 1M volume, fed through 22 nF
    /// from its own triode, at the same setting as the high-treble one.
    pub const SUPER_LEAD_JUMPED: Self = Self {
        normal: Some(NormalChannel::SUPER_LEAD),
        ..Self::SUPER_LEAD
    };

    /// JCM800 2203: the 470k ∥ 470 pF in series with the top of the 1M pot, 470 pF bright
    /// capacitor; the wiper drives the cold-clipper's grid, whose 1M leak and stray
    /// capacitance load it. Driven by a 220k plate, as on the
    /// Boutique Lead; the 2203's own is 100k ([`crate::Chain::BRITISH_LEAD`]).
    pub const LEAD: Self = Self {
        source: 55e3,
        c_couple: 22e-9,
        pot: (1e6, Taper::Log),
        c_bright: 470e-12,
        r_top: 0.0,
        r_mix: 470e3,
        c_mix: 470e-12,
        r_other: 1e6,
        c_other: 20e-12,
        r_shunt: f64::INFINITY,
        mixer_first: true,
        r_top_wiper: f64::INFINITY,
        r_top_ground: f64::INFINITY,
        pre_mix: None,
        normal: None,
    };

    /// With the Bright switch's capacitor added: across the mixer with `mixer_first`, else round
    /// the top of the pot.
    fn with_bright(self, farads: f64) -> Self {
        if self.mixer_first {
            Self {
                c_mix: self.c_mix + farads,
                ..self
            }
        } else {
            Self {
                c_bright: self.c_bright + farads,
                ..self
            }
        }
    }

    fn resistors(&self, knob: f64) -> [(usize, Option<usize>, f64); 11] {
        let bottom = self.pot.0 * self.pot.1.fraction(knob);
        // Where the other channel's mixer resistor ends: its volume wiper when jumped,
        // otherwise ground through its volume at zero.
        let (other, normal) = match self.normal {
            Some(n) => {
                let bottom = n.pot.0 * n.pot.1.fraction(knob);
                (
                    Some(W2),
                    [
                        (S2, None, n.source),
                        (P2, Some(W2), n.pot.0 - bottom + POT_END_OHMS),
                        (W2, None, bottom + POT_END_OHMS),
                    ],
                )
            }
            None => (None, [(S2, None, 1.0), (P2, None, 1.0), (W2, None, 1.0)]),
        };
        let [n0, n1, n2] = normal;
        if self.mixer_first {
            // Nodes renamed: P is the coupling capacitor's far side, W the pot's top, G the
            // wiper; P2 the junction of the two mixers.
            let (mixer, n1) = match self.pre_mix {
                Some((ohms, _)) => (P2, (P, Some(P2), ohms)),
                None => (P, n1),
            };
            return [
                (S, None, self.source),
                (mixer, Some(W), self.r_mix),
                (W, Some(G), self.pot.0 - bottom + POT_END_OHMS),
                (G, None, bottom + POT_END_OHMS),
                (G, other, self.r_other),
                (W, None, self.r_shunt),
                (W, Some(G), self.r_top_wiper),
                (W, None, self.r_top_ground),
                n0,
                n1,
                n2,
            ];
        }
        [
            (S, None, self.source),
            (P, Some(W), self.r_top + self.pot.0 - bottom + POT_END_OHMS),
            (W, None, bottom + POT_END_OHMS),
            (W, Some(G), self.r_mix),
            (G, other, self.r_other),
            (W, None, f64::INFINITY),
            (W, None, f64::INFINITY),
            (W, None, f64::INFINITY),
            n0,
            n1,
            n2,
        ]
    }

    fn capacitors(&self) -> [(usize, Option<usize>, f64); CAPS] {
        let other = self.normal.map(|_| W2);
        // Unused when not jumped: a capacitor between two grounded nodes.
        let normal = (S2, Some(P2), self.normal.map_or(1e-12, |n| n.c_couple));
        if self.mixer_first {
            let (mixer, normal) = match self.pre_mix {
                Some((_, farads)) => (P2, (P, Some(P2), farads)),
                None => (P, normal),
            };
            return [
                (S, Some(P), self.c_couple),
                (mixer, Some(W), self.c_mix),
                (W, Some(G), self.c_bright),
                (G, other, self.c_other),
                normal,
            ];
        }
        [
            (S, Some(P), self.c_couple),
            (P, Some(W), self.c_bright),
            (W, Some(G), self.c_mix),
            (G, other, self.c_other),
            normal,
        ]
    }

    /// Analog gain from the plate's voltage to the second grid at `hz`, knob in `0..=1`; when
    /// jumped, both plates carry the same voltage. For tests and calibration, not for the
    /// audio thread.
    pub fn analog_gain(&self, knob: f64, hz: f64) -> f64 {
        let mut i = [0.0; 2 * NODES];
        i[S] = 1.0 / self.source;
        if let Some(n) = self.normal {
            i[S2] = 1.0 / n.source;
        }
        let v = self.solve_ac(knob, hz, i);
        v[G].hypot(v[G + NODES])
    }

    /// Magnitude of the network's output impedance at the grid node, at `hz`, with the plates
    /// as sources at AC ground: what the second triode's grid current works against.
    pub fn output_impedance(&self, knob: f64, hz: f64) -> f64 {
        let mut i = [0.0; 2 * NODES];
        i[G] = 1.0;
        let v = self.solve_ac(knob, hz, i);
        v[G].hypot(v[G + NODES])
    }

    /// Node voltages (real parts, then imaginary parts) for real current injections `i` at `hz`.
    fn solve_ac(&self, knob: f64, hz: f64, i: [f64; 2 * NODES]) -> [f64; 2 * NODES] {
        let w = std::f64::consts::TAU * hz;
        let mut g = [[0.0; NODES]; NODES];
        let mut b = [[0.0; NODES]; NODES];
        for (p, q, ohms) in self.resistors(knob) {
            stamp(&mut g, p, q, 1.0 / ohms);
        }
        for (p, q, farads) in self.capacitors() {
            stamp(&mut b, p, q, w * farads);
        }
        let mut m = [[0.0; 2 * NODES]; 2 * NODES];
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

/// The network running sample by sample. Real-time safe.
pub struct Volume {
    /// Without the Bright switch's capacitor, and with it.
    base: VolumeValues,
    values: VolumeValues,
    bright: f64,
    sample_rate: f64,
    knob: f64,
    /// [`VolumeValues::output_impedance`] at the current knob, at 1 kHz.
    output_impedance: f64,
    inverse: [[f64; NODES]; NODES],
    gc: [f64; CAPS],
    history: [f64; CAPS],
}

impl Volume {
    pub fn new(values: VolumeValues, knob: f64, sample_rate: f64) -> Self {
        let mut volume = Self {
            base: values,
            values,
            bright: 0.0,
            sample_rate,
            knob,
            output_impedance: 0.0,
            inverse: [[0.0; NODES]; NODES],
            gc: [0.0; CAPS],
            history: [0.0; CAPS],
        };
        volume.set_sample_rate(sample_rate);
        volume
    }

    pub fn set_sample_rate(&mut self, sample_rate: f64) {
        self.sample_rate = sample_rate;
        self.set_capacitors();
        self.reset();
    }

    fn set_capacitors(&mut self) {
        for (gc, (_, _, farads)) in self.gc.iter_mut().zip(self.values.capacitors()) {
            *gc = 2.0 * farads * self.sample_rate;
        }
        self.rebuild();
    }

    /// The Bright switch's capacitor, zero for none. Ramp it: a jump clicks.
    pub fn set_bright(&mut self, farads: f64) {
        if farads != self.bright {
            self.bright = farads;
            self.values = self.base.with_bright(farads);
            let before = self.gc;
            self.set_capacitors();
            // The voltage on it stays.
            for ((h, gc), old) in self.history.iter_mut().zip(self.gc).zip(before) {
                if old > 0.0 {
                    *h *= gc / old;
                }
            }
        }
    }

    /// Knob in `0..=1`. The capacitor state carries over, so turning it does not click.
    pub fn set_knob(&mut self, knob: f64) {
        if knob != self.knob {
            self.knob = knob;
            self.rebuild();
        }
    }

    pub fn reset(&mut self) {
        self.history = [0.0; CAPS];
    }

    /// The network's output impedance at the grid at the current knob ([`Volume::set_knob`]).
    pub fn output_impedance(&self) -> f64 {
        self.output_impedance
    }

    /// The network's resistance seen from the grid within one sample, capacitors included:
    /// what a DC-coupled grid's current works against ([`Volume::open_circuit`]).
    pub fn grid_resistance(&self) -> f64 {
        self.inverse[G][G]
    }

    fn rebuild(&mut self) {
        self.output_impedance = self.values.output_impedance(self.knob, 1e3);
        let mut g = [[0.0; NODES]; NODES];
        for (p, q, ohms) in self.values.resistors(self.knob) {
            stamp(&mut g, p, q, 1.0 / ohms);
        }
        for (&gc, (p, q, _)) in self.gc.iter().zip(self.values.capacitors()) {
            stamp(&mut g, p, q, gc);
        }
        for col in 0..NODES {
            let mut unit = [0.0; NODES];
            unit[col] = 1.0;
            let x = solve(g, unit);
            for (row, value) in self.inverse.iter_mut().zip(x) {
                row[col] = value;
            }
        }
    }

    /// One sample with nothing drawing current from the grid node: plate volts in (the normal
    /// channel's is ignored unless jumped), second-grid volts out.
    #[inline]
    pub fn process(&mut self, vin: f64, vin_normal: f64) -> f64 {
        let v = self.open_circuit(vin, vin_normal);
        self.commit(vin, vin_normal, 0.0);
        v
    }

    /// The grid node's voltage this sample with no grid current. With grid current `ig` the
    /// grid sits at `v − grid_resistance · ig`; pass `ig` to [`Volume::commit`]. No state
    /// changes.
    #[inline]
    pub fn open_circuit(&self, vin: f64, vin_normal: f64) -> f64 {
        let i = self.injections(vin, vin_normal);
        self.inverse[G].iter().zip(&i).map(|(a, b)| a * b).sum()
    }

    /// End the sample with `ig` amps flowing out of the grid node into the tube: the grid
    /// current charges the coupling and mixer capacitors, and the grid's bias moves.
    #[inline]
    pub fn commit(&mut self, vin: f64, vin_normal: f64, ig: f64) {
        let caps = self.values.capacitors();
        let mut i = self.injections(vin, vin_normal);
        i[G] -= ig;
        let mut v = [0.0; NODES];
        for (vr, row) in v.iter_mut().zip(&self.inverse) {
            *vr = row.iter().zip(&i).map(|(a, b)| a * b).sum();
        }
        for ((j, &gc), &(p, q, _)) in self.history.iter_mut().zip(&self.gc).zip(&caps) {
            let across = v[p] - q.map_or(0.0, |q| v[q]);
            *j = 2.0 * gc * across - *j;
        }
    }

    #[inline]
    fn injections(&self, vin: f64, vin_normal: f64) -> [f64; NODES] {
        let mut i = [0.0; NODES];
        i[S] = vin / self.values.source;
        if let Some(n) = self.values.normal {
            i[S2] = vin_normal / n.source;
        }
        for (&j, &(p, q, _)) in self.history.iter().zip(&self.values.capacitors()) {
            i[p] += j;
            if let Some(q) = q {
                i[q] -= j;
            }
        }
        i
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db(x: f64) -> f64 {
        20.0 * x.log10()
    }

    /// The pilot and the hit of `spice/crunch_v2_volume.cir`, in volts at the old plate.
    fn pilot_and_hit(t: f64, hit: f64) -> f64 {
        let mut x = 0.5 * (6283.185 * t).sin();
        if t > 0.05 {
            x += hit * (-(t - 0.05) / 0.04).exp() * (691.15 * (t - 0.05)).sin();
        }
        x
    }

    #[test]
    fn grid_current_charges_the_network_as_in_ngspice() {
        // `ngspice -b spice/crunch_v2_volume.cir`. The grid current of the loud hit charges the
        // coupling and mixer capacitors: the plate's average rises as the stage biases colder.
        let sr = 176_400.0;
        let mut volume = Volume::new(VolumeValues::SUPER_LEAD, 1.0, sr);
        let mut v2 = crate::TriodeStage::new(crate::Chain::BRITISH_CRUNCH.v2, sr);
        v2.set_source_impedance(volume.grid_resistance());
        v2.reset();
        let rest = v2.operating_point().plate;
        let plate: Vec<f64> = (0..(0.1 * sr) as usize)
            .map(|i| {
                let x = pilot_and_hit(i as f64 / sr, 60.0);
                let grid = volume.open_circuit(x, 0.0);
                let y = v2.process(grid);
                volume.commit(x, 0.0, v2.input_current(grid));
                y + rest
            })
            .collect();
        let window = |from: f64| &plate[(from * sr) as usize..((from + 0.01) * sr) as usize];
        let min = |w: &[f64]| w.iter().fold(f64::MAX, |m, &x| m.min(x));
        let avg = |w: &[f64]| w.iter().sum::<f64>() / w.len() as f64;
        for (got, want) in [
            (min(window(0.06)), 87.42),
            (avg(window(0.06)), 182.85),
            (avg(window(0.09)), 196.07),
        ] {
            assert!((got - want).abs() < 0.2, "{got} V, ngspice {want} V");
        }
    }

    #[test]
    fn digital_matches_analog() {
        let sr = 192_000.0;
        for values in [
            VolumeValues::SUPER_LEAD,
            VolumeValues::SUPER_LEAD_JUMPED,
            VolumeValues::LEAD,
            VolumeValues {
                c_mix: 0.0,
                r_shunt: 39e3,
                pre_mix: Some((470e3, 270e-12)),
                ..VolumeValues::LEAD
            },
        ] {
            for knob in [0.2, 0.5, 0.8] {
                for hz in [100.0, 1_000.0, 5_000.0] {
                    let mut v = Volume::new(values, knob, sr);
                    let w = std::f64::consts::TAU * hz / sr;
                    let n = (sr * 0.2) as usize;
                    let out: Vec<f64> = (0..n)
                        .map(|i| {
                            let x = (w * i as f64).sin();
                            v.process(x, x)
                        })
                        .collect();
                    let peak = out[n / 2..].iter().fold(0.0f64, |m, x| m.max(x.abs()));
                    let want = values.analog_gain(knob, hz);
                    assert!(
                        (db(peak) - db(want)).abs() < 0.1,
                        "knob {knob} at {hz} Hz: {} dB, want {} dB",
                        db(peak),
                        db(want)
                    );
                }
            }
        }
    }

    #[test]
    fn lead_mixer_thins_the_bass_at_full_volume() {
        // Before the pot, the 470k against the 1M takes the low end down by about 3.5 dB while
        // its 470 pF lets the highs through: at full volume the 2203 still leans bright.
        let v = VolumeValues::LEAD;
        let tilt = db(v.analog_gain(1.0, 3_000.0) / v.analog_gain(1.0, 200.0));
        assert!((2.0..6.0).contains(&tilt), "full {tilt}");
    }

    #[test]
    fn bright_cap_lifts_the_highs_below_full_volume() {
        let v = VolumeValues::SUPER_LEAD;
        let tilt = |knob| db(v.analog_gain(knob, 3_000.0) / v.analog_gain(knob, 100.0));
        // At noon the highs come through far louder than the lows; at full volume the pot no
        // longer attenuates, so the bright cap has nothing to bypass.
        assert!(tilt(0.5) > 10.0, "noon {}", tilt(0.5));
        assert!(tilt(1.0) < tilt(0.5) - 6.0, "full {}", tilt(1.0));
    }

    #[test]
    fn bright_coupling_thins_the_lows_even_at_full_volume() {
        // The high-treble input couples through 4.7 nF into the 1M pot and the mixer: the low
        // E is about 2 dB down on 1 kHz with the volume all the way up.
        let v = VolumeValues::SUPER_LEAD;
        let tilt = db(v.analog_gain(1.0, 1_000.0) / v.analog_gain(1.0, 82.0));
        assert!((1.5..2.5).contains(&tilt), "full {tilt}");
    }

    #[test]
    fn jumped_normal_channel_fills_in_the_lows() {
        // The normal channel's 22 nF passes the low E that the high-treble 4.7 nF cuts: at
        // full volume the tilt from 82 Hz to 1 kHz nearly goes away.
        let v = VolumeValues::SUPER_LEAD_JUMPED;
        let tilt = db(v.analog_gain(1.0, 1_000.0) / v.analog_gain(1.0, 82.0));
        assert!((-1.0..2.5).contains(&tilt), "full {tilt}");
        let lows = db(v.analog_gain(1.0, 82.0) / VolumeValues::SUPER_LEAD.analog_gain(1.0, 82.0));
        assert!(lows > 4.0, "lows {lows}");
    }
}
