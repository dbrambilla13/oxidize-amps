//! The phase inverter: a 12AX7 long-tailed pair, solved as a circuit once and kept as a table.
//!
//! ```text
//!            B+            B+
//!            │             │
//!           Ra (inv)      Ra (non)
//!            ├── out inv   ├── out non
//!          ┌─┴─┐         ┌─┴─┐
//!  in ─Rs──┤ 1 │         │ 2 ├── grid held at T (AC ground; feedback goes in at the input)
//!          └─┬─┘         └─┬─┘
//!            └──── K ──────┘
//!                  │
//!                 Rb   (bias)
//!                  T ── grids' 1M returns
//!                 Rt   (tail)
//!                 gnd
//! ```
//!
//! The pair has no memory worth modeling at audio rates (its coupling capacitors are large), so
//! the output for a given input is a static curve: two plates that swing in opposite directions,
//! with unequal gains (the second triode is driven only through the tail) and unequal limits
//! (a plate rises to B+ when its triode cuts off, but falls only as far as the conducting triode
//! and the tail allow; a positive input also meets grid current through `Rs`). Plate currents
//! follow Koren and grid currents Dempwolf, as in the preamp. The curve is solved with Newton at
//! start-up and sampled on an `asinh` grid, dense near rest and sparse in the saturated tails;
//! the audio thread interpolates.

use crate::Tube;
use crate::tonestack::solve;

/// Component values of the long-tailed pair.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct InverterValues {
    pub b_plus: f64,
    /// Plate load of the driven (inverting) triode.
    pub ra_inv: f64,
    /// Plate load of the other (non-inverting) triode, usually larger to balance the gains.
    pub ra_non: f64,
    /// Cathode bias resistor, between the cathodes and the top of the tail.
    pub r_bias: f64,
    pub r_tail: f64,
    /// Impedance driving the first grid: where its grid current flows.
    pub r_source: f64,
    /// Coupling capacitor into the first grid and the grid's leak to the tail, zero for none.
    /// A loud note's grid current charges it and biases the pair colder for tens of
    /// milliseconds (blocking): see [`PhaseInverter::grid_current`].
    pub c_in: f64,
    pub r_leak: f64,
}

impl InverterValues {
    /// Marshall 1959 Super Lead.
    pub const SUPER_LEAD: Self = Self {
        b_plus: 340.0,
        ra_inv: 82e3,
        ra_non: 100e3,
        r_bias: 470.0,
        r_tail: 10e3,
        // The tone stack's output impedance and the grid stopper.
        r_source: 82e3,
        // The tone stack's capacitors couple the first grid, and its pots return it to ground
        // (about 150k with the 1M leak to the tail in parallel). Fitted to NAM captures of a
        // 1959 and a 2203: with them, harmonics and intermodulation of loud notes improved by
        // a fifth, and the Plexi captures from about 10.4 and 9 to 7.8 and 7.9.
        c_in: 22e-9,
        r_leak: 150e3,
    };

    /// JCM800 2203: the 1959's pair, its first grid returned through the master volume
    /// network instead of the tone stack. With the 1959's 150k the Lead's lows swelled after
    /// each attack at low master settings; 470k keeps them tight and matches NAM captures of a
    /// 2203 as well.
    pub const LEAD: Self = Self {
        r_leak: 470e3,
        ..Self::SUPER_LEAD
    };

    /// Mesa/Boogie Dual Rectifier Rev F: the 1959's pair on a higher supply, behind the Master.
    pub const RECTIFIED_LEAD: Self = Self {
        b_plus: 422.0,
        ra_non: 90e3,
        c_in: 20e-9,
        ..Self::LEAD
    };

    /// Peavey 5150 (1992): the 1959's pair with 4.7k more in the tail (the feedback's resistor),
    /// 100k before the first grid on top of the plate that drives it.
    pub const MODERN_HIGH_GAIN: Self = Self {
        b_plus: 456.0,
        r_tail: 14.7e3,
        r_source: 140e3,
        r_leak: 1e6,
        ..Self::SUPER_LEAD
    };

    /// Bogner Ecstasy 101B: the 1959's pair with 4.75k more in the tail (the feedback's resistor)
    /// and 1M to the first grid.
    pub const BAVARIAN_LEAD: Self = Self {
        r_tail: 14.75e3,
        r_leak: 1e6,
        ..Self::SUPER_LEAD
    };

    /// Fender AB763: a higher supply and a longer tail. Typical values.
    pub const AB763: Self = Self {
        b_plus: 420.0,
        ra_inv: 82e3,
        ra_non: 100e3,
        r_bias: 1e3,
        r_tail: 22e3,
        r_source: 82e3,
        // As on the 1959: the same values improved the captures of a Twin, an AC30 and a
        // Trainwreck.
        c_in: 22e-9,
        r_leak: 150e3,
    };

    /// Vox AC30: equal plate loads and a long tail. Typical values.
    pub const AC30: Self = Self {
        b_plus: 300.0,
        ra_inv: 100e3,
        ra_non: 100e3,
        r_bias: 1e3,
        r_tail: 47e3,
        r_source: 82e3,
        // As on the 1959: the same values improved the captures of a Twin, an AC30 and a
        // Trainwreck.
        c_in: 22e-9,
        r_leak: 150e3,
    };
}

/// Table size: odd, so that rest sits on a point.
const POINTS: usize = 1025;
/// Inputs are sampled at `U0 · sinh(t)` for evenly spaced `t` up to `T_MAX`: about ±100 V.
const U0: f64 = 1.0;
const T_MAX: f64 = 5.3;
const STEP: f64 = 2.0 * T_MAX / (POINTS - 1) as f64;

/// Unknowns of the circuit: cathode, first grid, inverting plate, non-inverting plate.
type State = [f64; 4];

/// The phase inverter's transfer curve. Real-time safe to evaluate; building it is not cheap
/// (about a thousand Newton solves), so it is built once and copied.
#[derive(Clone)]
pub struct PhaseInverter {
    values: InverterValues,
    /// Plate swings from rest, (non-inverting, inverting), and the first grid's current above
    /// its current at rest, at each input point.
    table: [[f32; 3]; POINTS],
}

impl std::fmt::Debug for PhaseInverter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PhaseInverter")
            .field("values", &self.values)
            .finish_non_exhaustive()
    }
}

impl PhaseInverter {
    pub fn new(values: InverterValues) -> Self {
        let rest = rest(&values);
        let t0 = tail_top(&values, rest[0]);
        let mut table = [[0.0f32; 3]; POINTS];
        let grid = |x: &State| Tube::ECC83.grid(x[1] - x[0]).0;
        let mid = POINTS / 2;
        // Walk out from rest in both directions, each solve starting from the last.
        for dir in [1isize, -1] {
            let mut x = rest;
            for k in 0..=mid {
                let i = (mid as isize + dir * k as isize) as usize;
                let u = U0 * ((i as f64 - mid as f64) * STEP).sinh();
                solve_point(&values, u, t0, &mut x);
                table[i] = [
                    (x[3] - rest[3]) as f32,
                    (x[2] - rest[2]) as f32,
                    (grid(&x) - grid(&rest)) as f32,
                ];
            }
        }
        table[mid] = [0.0; 3];
        Self { values, table }
    }

    pub fn values(&self) -> InverterValues {
        self.values
    }

    /// Plate swings from rest, (non-inverting, inverting), for a differential input `u` volts.
    /// Beyond about ±100 V the ends of the table hold.
    #[inline]
    pub fn process(&self, u: f64) -> (f64, f64) {
        (self.lookup(u, 0), self.lookup(u, 1))
    }

    /// [`PhaseInverter::process`] with each swing's slope against `u`, from one table position.
    #[inline]
    pub(crate) fn process_slope(&self, u: f64) -> ([f64; 2], [f64; 2]) {
        let v = u / U0;
        let pos = v.asinh() / STEP + (POINTS / 2) as f64;
        let inside = pos.clamp(0.0, (POINTS - 1) as f64);
        let i = (inside as usize).min(POINTS - 2);
        let f = inside - i as f64;
        let slope = if inside == pos {
            1.0 / (STEP * U0 * (v * v + 1.0).sqrt())
        } else {
            0.0
        };
        let (a, b) = (self.table[i], self.table[i + 1]);
        let rise = [0, 1].map(|c| (b[c] - a[c]) as f64);
        (
            [a[0] as f64 + f * rise[0], a[1] as f64 + f * rise[1]],
            rise.map(|r| r * slope),
        )
    }

    /// The first grid's current above its current at rest, for input `u`: what charges the
    /// coupling capacitor ([`InverterValues::c_in`]).
    #[inline]
    pub fn grid_current(&self, u: f64) -> f64 {
        self.lookup(u, 2)
    }

    #[inline]
    fn lookup(&self, u: f64, column: usize) -> f64 {
        // Rest is exactly on the middle point, so silence stays silent.
        let pos = (u / U0).asinh() / STEP + (POINTS / 2) as f64;
        let pos = pos.clamp(0.0, (POINTS - 1) as f64);
        let i = (pos as usize).min(POINTS - 2);
        let f = (pos - i as f64) as f32;
        let (a, b) = (self.table[i][column], self.table[i + 1][column]);
        (a + f * (b - a)) as f64
    }
}

fn tail_top(v: &InverterValues, cathode: f64) -> f64 {
    v.r_tail / (v.r_bias + v.r_tail) * cathode
}

/// Node equations for input `u`; `t0` is the second grid's voltage, or `None` at rest, where
/// both grids sit at the top of the tail.
fn residual(v: &InverterValues, u: f64, t0: Option<f64>, x: &State) -> State {
    let tube = Tube::ECC83;
    let [k, g1, a_inv, a_non] = *x;
    let t = tail_top(v, k);
    let g2 = t0.unwrap_or(t);
    let i1 = tube.plate(g1 - k, a_inv - k).0;
    let i2 = tube.plate(g2 - k, a_non - k).0;
    let j1 = tube.grid(g1 - k).0;
    let j2 = tube.grid(g2 - k).0;
    let total = i1 + i2 + j1 + j2;
    [
        k - (v.r_bias + v.r_tail) * total,
        g1 - (g2 + u - v.r_source * j1),
        a_inv - (v.b_plus - v.ra_inv * i1),
        a_non - (v.b_plus - v.ra_non * i2),
    ]
}

/// Newton with a numerical Jacobian, from `x`. Off the audio thread only.
fn newton(v: &InverterValues, u: f64, t0: Option<f64>, x: &mut State) {
    for _ in 0..100 {
        let f = residual(v, u, t0, x);
        let mut jac = [[0.0; 4]; 4];
        for col in 0..4 {
            let h = 1e-6 * x[col].abs().max(1.0);
            let mut y = *x;
            y[col] += h;
            let fy = residual(v, u, t0, &y);
            for row in 0..4 {
                jac[row][col] = (fy[row] - f[row]) / h;
            }
        }
        let dx = solve(jac, f.map(|r| -r));
        let mut largest = 0.0f64;
        for (xi, d) in x.iter_mut().zip(dx) {
            let d = d.clamp(-20.0, 20.0);
            *xi += d;
            largest = largest.max(d.abs());
        }
        if largest < 1e-9 {
            break;
        }
    }
}

fn rest(v: &InverterValues) -> State {
    let mut x = [1.0, 0.0, 0.6 * v.b_plus, 0.6 * v.b_plus];
    newton(v, 0.0, None, &mut x);
    // At rest the first grid sits at the top of the tail too.
    x
}

fn solve_point(v: &InverterValues, u: f64, t0: f64, x: &mut State) {
    newton(v, u, Some(t0), x);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rest_and_small_signal_gain() {
        let v = InverterValues::SUPER_LEAD;
        let x = rest(&v);
        // Both plates well inside the supply, cathode a few tens of volts up.
        assert!((20.0..40.0).contains(&x[0]), "cathode {}", x[0]);
        assert!((150.0..300.0).contains(&x[2]) && (150.0..300.0).contains(&x[3]));
        let pi = PhaseInverter::new(v);
        let (non, inv) = pi.process(0.01);
        let (gn, gi) = (non / 0.01, inv / 0.01);
        assert!(gn > 20.0 && gi < -20.0, "{gn} {gi}");
        // The larger load on the non-inverting side keeps the two within 20%.
        assert!((gn / -gi - 1.0).abs() < 0.2, "{gn} {gi}");
        let (n0, i0) = pi.process(0.0);
        assert!(n0.abs() < 1e-3 && i0.abs() < 1e-3);
    }

    #[test]
    fn matches_ngspice() {
        // `ngspice -b spice/phase_inverter.cir` (rest) and `spice/phase_inverter_sweep.cir`,
        // whose source is 47k.
        let v = InverterValues {
            r_source: 47e3,
            ..InverterValues::SUPER_LEAD
        };
        let r = rest(&v);
        for (got, want) in [(r[0], 27.23737), (r[2], 226.2393), (r[3], 218.5858)] {
            assert!((got - want).abs() < 0.01, "rest {got} vs {want}");
        }
        assert!((tail_top(&v, r[0]) - 26.01468).abs() < 0.01);
        let pi = PhaseInverter::new(v);
        for (u, inv, non) in [
            (-40.0, 340.0, 108.568),
            (-7.3, 339.9976, 108.5695),
            (-2.0, 285.7559, 154.7958),
            (-0.37, 237.609, 206.461),
            (0.05, 224.7001, 220.2239),
            (1.3, 186.5653, 260.4787),
            (3.1, 147.2337, 301.4734),
            (25.0, 104.0308, 339.9998),
            (40.0, 88.67129, 340.0),
        ] {
            let (n, i) = pi.process(u);
            assert!(
                (r[2] + i - inv).abs() < 0.1,
                "{u} V: inverting {} vs {inv}",
                r[2] + i
            );
            assert!(
                (r[3] + n - non).abs() < 0.1,
                "{u} V: non-inverting {} vs {non}",
                r[3] + n
            );
        }
    }

    #[test]
    fn swings_saturate_unevenly() {
        let pi = PhaseInverter::new(InverterValues::SUPER_LEAD);
        let (non_hi, inv_hi) = pi.process(40.0);
        let (non_lo, inv_lo) = pi.process(-40.0);
        // Hard drive in either direction stays within the supply and is not mirror-symmetric.
        for s in [non_hi, inv_hi, non_lo, inv_lo] {
            assert!(s.abs() < 340.0, "{s}");
        }
        assert!((non_hi + non_lo).abs() > 1.0 || (inv_hi + inv_lo).abs() > 1.0);
        // And it saturates: ten times the input is far less than ten times the output.
        let (n4, _) = pi.process(4.0);
        assert!(non_hi < 3.0 * n4, "{non_hi} {n4}");
    }

    #[test]
    fn table_matches_direct_solves() {
        let v = InverterValues::SUPER_LEAD;
        let pi = PhaseInverter::new(v);
        let r = rest(&v);
        let t0 = tail_top(&v, r[0]);
        for u in [-7.3, -0.37, 0.05, 1.3, 3.1, 25.0] {
            let mut x = r;
            // Approach in small steps, as the table does.
            for k in 1..=200 {
                solve_point(&v, u * k as f64 / 200.0, t0, &mut x);
            }
            let (non, inv) = pi.process(u);
            assert!(
                (non - (x[3] - r[3])).abs() < 0.05,
                "{u}: {non} vs {}",
                x[3] - r[3]
            );
            assert!(
                (inv - (x[2] - r[2])).abs() < 0.05,
                "{u}: {inv} vs {}",
                x[2] - r[2]
            );
        }
    }
}
