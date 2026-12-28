//! The phase inverter: a 12AX7 long-tailed pair, solved as a circuit once and kept as a table.
//!
//! ```text
//!            B+            B+
//!            │             │
//!           Ra (inv)      Ra (non)
//!            ├── out inv   ├── out non
//!          ┌─┴─┐         ┌─┴─┐
//!  in ─Rs──┤ 1 │         │ 2 ├──┬── C (second) ── gnd      (feedback goes in at the input)
//!          └─┬─┘         └─┬─┘  1M ── T
//!            └──── K ──────┘
//!                  │
//!                 Rb   (bias)
//!                  T ── grids' 1M returns
//!                 Rt   (tail)
//!                 gnd
//! ```
//!
//! Its input is not one voltage but two, and it does not drive open circuits:
//!
//! - The second grid is grounded by a capacitor (0.1 µF) whose leak returns to the tail. Loud notes
//!   lift the tail and draw grid current, so the capacitor's voltage wanders by tens of volts and
//!   takes its time to come back: the pair is biased elsewhere meanwhile.
//! - Its outputs have the plates' own impedance, tens of kilohms, and the power tubes' grids load it.
//!   A load on one plate also moves the other, through the shared cathode.
//!
//! So the curves have two inputs, the signal and the second grid's voltage, and give the two plates
//! and the 2×2 resistances that a load meets there. Plate currents follow Koren and grid currents
//! Dempwolf, as in the preamp. They are solved with Newton at start-up, sampled on an `asinh` grid,
//! dense near rest and sparse in the saturated tails, and shared by every amp in the process; the
//! audio thread interpolates. The capacitors' states are in `power.rs`, which solves the plates
//! together with the grids they drive.

use std::sync::{Mutex, PoisonError};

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
    /// The second grid's capacitor to ground and its leak to the top of the tail. In the loud half
    /// waves that cut the first triode off, the second one draws grid current and charges it.
    pub c_second: f64,
    pub r_second: f64,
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
        c_second: 100e-9,
        r_second: 1e6,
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
        c_second: 100e-9,
        r_second: 1e6,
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
        c_second: 100e-9,
        r_second: 1e6,
    };
}

/// Table size: odd, so that rest sits on a point.
const POINTS: usize = 513;
/// Inputs are sampled at `U0 · sinh(t)` for evenly spaced `t` up to `T_MAX`: about ±100 V.
const U0: f64 = 1.0;
const T_MAX: f64 = 5.3;
const STEP: f64 = 2.0 * T_MAX / (POINTS - 1) as f64;
/// One row of the table for each of these voltages on the second grid's capacitor, from
/// `-REST_ROW · ROW_VOLTS` up.
const ROWS: usize = 15;
const REST_ROW: usize = 3;
const ROW_VOLTS: f64 = 2.0;

/// Unknowns of the circuit: cathode, first grid, inverting plate, non-inverting plate.
type State = [f64; 4];

/// What the pair does to the audio within a sample.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Swing {
    /// Plate swings from rest with no load, (non-inverting, inverting), and their slopes against
    /// the input.
    pub v: [f64; 2],
    pub dv: [f64; 2],
    /// How far a load current out of the second index's plate pulls the first index's down, in
    /// ohms, and the slopes: the two plates share a cathode, so each feels the other's load.
    pub r: [[f64; 2]; 2],
    pub dr: [[f64; 2]; 2],
    /// Where in the table this was read, for [`PhaseInverter::charge`].
    at: ((usize, f32), (usize, f32)),
}

/// The phase inverter's curves. Real-time safe to evaluate; building them is not cheap (some ten
/// thousand Newton solves), so they are built once and shared.
pub struct PhaseInverter {
    values: InverterValues,
    /// Plate swings from rest (non-inverting, inverting) and output resistances, row by row.
    fast: Box<[[[f32; 6]; POINTS]; ROWS]>,
    /// The cathode above its rest, the first grid above the cathode, and how each moves with the
    /// load current out of either plate.
    slow: Box<[[[f32; 6]; POINTS]; ROWS]>,
    /// Cathode at rest, and the currents of the two grids there.
    rest: f64,
    rest_current: [f64; 2],
}

impl std::fmt::Debug for PhaseInverter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PhaseInverter")
            .field("values", &self.values)
            .finish_non_exhaustive()
    }
}

/// Position on an axis as a cell and the fraction of it. NaN lands in the first cell.
#[inline]
fn cell(pos: f64, points: usize) -> (usize, f32) {
    let pos = pos.clamp(0.0, (points - 1) as f64);
    let i = (pos as usize).min(points - 2);
    (i, (pos - i as f64) as f32)
}

/// The table between four points.
#[inline]
fn blend<const N: usize>(
    table: &[[[f32; N]; POINTS]; ROWS],
    (i, f): (usize, f32),
    (row, w): (usize, f32),
) -> ([f32; N], [f32; N]) {
    let (a, b) = (&table[row], &table[row + 1]);
    let at = |i: usize| -> [f32; N] {
        let (a, b) = (&a[i], &b[i]);
        std::array::from_fn(|c| a[c] + w * (b[c] - a[c]))
    };
    let (lo, hi) = (at(i), at(i + 1));
    let rise: [f32; N] = std::array::from_fn(|c| hi[c] - lo[c]);
    (std::array::from_fn(|c| lo[c] + f * rise[c]), rise)
}

impl PhaseInverter {
    pub fn new(values: InverterValues) -> Self {
        let v = &values;
        let rest = rest(v);
        let t0 = tail_top(v, rest[0]);
        let mut fast = Box::new([[[0.0f32; 6]; POINTS]; ROWS]);
        let mut slow = Box::new([[[0.0f32; 6]; POINTS]; ROWS]);
        let mid = POINTS / 2;
        for row in 0..ROWS {
            let g2 = t0 + (row as f64 - REST_ROW as f64) * ROW_VOLTS;
            let mut start = rest;
            newton(v, 0.0, Some(g2), &mut start);
            // Walk out from the middle in both directions, each solve starting from the last.
            for dir in [1isize, -1] {
                let mut x = start;
                for k in 0..=mid {
                    let i = (mid as isize + dir * k as isize) as usize;
                    let u = U0 * ((i as f64 - mid as f64) * STEP).sinh();
                    let jac = newton(v, u, Some(g2), &mut x);
                    // One ampere out of each plate in turn.
                    let non = solve(jac, [0.0, 0.0, 0.0, v.ra_non]);
                    let inv = solve(jac, [0.0, 0.0, v.ra_inv, 0.0]);
                    fast[row][i] = [
                        x[3] - rest[3],
                        x[2] - rest[2],
                        non[3],
                        inv[3],
                        non[2],
                        inv[2],
                    ]
                    .map(|v| v as f32);
                    slow[row][i] = [
                        x[0] - rest[0],
                        x[1] - x[0],
                        -non[0],
                        -inv[0],
                        non[0] - non[1],
                        inv[0] - inv[1],
                    ]
                    .map(|v| v as f32);
                }
            }
        }
        // Silence stays silent.
        fast[REST_ROW][mid][..2].fill(0.0);
        slow[REST_ROW][mid][0] = 0.0;
        let bias = slow[REST_ROW][mid][1] as f64;
        Self {
            values,
            fast,
            slow,
            rest: rest[0],
            rest_current: [Tube::ECC83.grid(bias).0, Tube::ECC83.grid(t0 - rest[0]).0],
        }
    }

    /// The curves for `values`, built the first time they are asked for and kept for the life of the
    /// process: every amp and every instance shares them. Not for the audio thread.
    pub fn shared(values: InverterValues) -> &'static Self {
        static BUILT: Mutex<Vec<&'static PhaseInverter>> = Mutex::new(Vec::new());
        let mut built = BUILT.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(found) = built.iter().find(|p| p.serves(values)) {
            return found;
        }
        let new: &'static Self = Box::leak(Box::new(Self::new(values)));
        built.push(new);
        new
    }

    /// Whether these are the curves for `values`: the capacitors and leaks are not in them.
    pub fn serves(&self, values: InverterValues) -> bool {
        self.values
            == InverterValues {
                c_in: self.values.c_in,
                r_leak: self.values.r_leak,
                c_second: self.values.c_second,
                r_second: self.values.r_second,
                ..values
            }
    }

    /// Plates for `u` volts between the first grid's source and its rest, the second grid's
    /// capacitor `g2` above its own. Beyond about ±100 V, or the rows, the ends of the table hold.
    #[inline]
    pub(crate) fn process(&self, u: f64, g2: f64) -> Swing {
        let v = (u - g2) / U0;
        let pos = v.asinh() / STEP + (POINTS / 2) as f64;
        let row = cell(g2 / ROW_VOLTS + REST_ROW as f64, ROWS);
        let place = (cell(pos, POINTS), row);
        let (at, rise) = blend(&self.fast, place.0, place.1);
        let slope = if pos > 0.0 && pos < (POINTS - 1) as f64 {
            1.0 / (STEP * U0 * (v * v + 1.0).sqrt())
        } else {
            0.0
        };
        let [at, rise] = [at, rise].map(|x| x.map(f64::from));
        Swing {
            v: [at[0], at[1]],
            dv: [rise[0] * slope, rise[1] * slope],
            r: [[at[2], at[3]], [at[4], at[5]]],
            dr: [[rise[2], rise[3]], [rise[4], rise[5]]].map(|r| r.map(|v| v * slope)),
            at: place,
        }
    }

    /// Above their values at rest, at the point where `swing` was read and with `load` drawn from the two plates: the
    /// current of the first grid, the second grid's, and the voltage at the top of the tail. They
    /// charge the two capacitors.
    #[inline]
    pub(crate) fn charge(&self, swing: &Swing, g2: f64, load: [f64; 2]) -> [f64; 3] {
        let at = blend(&self.slow, swing.at.0, swing.at.1).0.map(f64::from);
        let k = at[0] + at[2] * load[0] + at[3] * load[1];
        let first = at[1] + at[4] * load[0] + at[5] * load[1];
        let v = &self.values;
        let second = g2 - k - (self.rest - tail_top(v, self.rest));
        [
            Tube::ECC83.grid(first).0 - self.rest_current[0],
            Tube::ECC83.grid(second).0 - self.rest_current[1],
            tail_top(v, k),
        ]
    }
}

fn tail_top(v: &InverterValues, cathode: f64) -> f64 {
    v.r_tail / (v.r_bias + v.r_tail) * cathode
}

/// Newton from `x` for input `u` above the second grid's voltage `g2` (`None` at rest, where both
/// grids sit at the top of the tail). Returns the Jacobian at the solution. Off the audio thread
/// only.
fn newton(v: &InverterValues, u: f64, g2: Option<f64>, x: &mut State) -> [State; 4] {
    let tube = Tube::ECC83;
    let rk = v.r_bias + v.r_tail;
    let mut jac = [[0.0; 4]; 4];
    for _ in 0..100 {
        let [k, g1, a_inv, a_non] = *x;
        // The second grid's voltage, and how it follows the cathode.
        let (g2, dg2) = match g2 {
            Some(g2) => (g2, 0.0),
            None => (tail_top(v, k), tail_top(v, 1.0)),
        };
        let (i1, i1g, i1p) = tube.plate(g1 - k, a_inv - k);
        let (i2, i2g, i2p) = tube.plate(g2 - k, a_non - k);
        let (j1, j1g) = tube.grid(g1 - k);
        let (j2, j2g) = tube.grid(g2 - k);
        let f = [
            k - rk * (i1 + i2 + j1 + j2),
            g1 - (g2 + u - v.r_source * j1),
            a_inv - (v.b_plus - v.ra_inv * i1),
            a_non - (v.b_plus - v.ra_non * i2),
        ];
        let i2k = i2g * (dg2 - 1.0) - i2p;
        jac = [
            [
                1.0 + rk * (i1g + i1p - i2k + j1g - j2g * (dg2 - 1.0)),
                -rk * (i1g + j1g),
                -rk * i1p,
                -rk * i2p,
            ],
            [-dg2 - v.r_source * j1g, 1.0 + v.r_source * j1g, 0.0, 0.0],
            [
                -v.ra_inv * (i1g + i1p),
                v.ra_inv * i1g,
                1.0 + v.ra_inv * i1p,
                0.0,
            ],
            [v.ra_non * i2k, 0.0, 0.0, 1.0 + v.ra_non * i2p],
        ];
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
    jac
}

fn rest(v: &InverterValues) -> State {
    let mut x = [1.0, 0.0, 0.6 * v.b_plus, 0.6 * v.b_plus];
    newton(v, 0.0, None, &mut x);
    x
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
        let [non, inv] = pi.process(0.01, 0.0).v;
        let (gn, gi) = (non / 0.01, inv / 0.01);
        assert!(gn > 20.0 && gi < -20.0, "{gn} {gi}");
        // The larger load on the non-inverting side keeps the two within 20%.
        assert!((gn / -gi - 1.0).abs() < 0.2, "{gn} {gi}");
        let [n0, i0] = pi.process(0.0, 0.0).v;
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
            let [n, i] = pi.process(u, 0.0).v;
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
        let [non_hi, inv_hi] = pi.process(40.0, 0.0).v;
        let [non_lo, inv_lo] = pi.process(-40.0, 0.0).v;
        // Hard drive in either direction stays within the supply and is not mirror-symmetric.
        for s in [non_hi, inv_hi, non_lo, inv_lo] {
            assert!(s.abs() < 340.0, "{s}");
        }
        assert!((non_hi + non_lo).abs() > 1.0 || (inv_hi + inv_lo).abs() > 1.0);
        // And it saturates: ten times the input is far less than ten times the output.
        let [n4, _] = pi.process(4.0, 0.0).v;
        assert!(non_hi < 3.0 * n4, "{non_hi} {n4}");
    }

    /// The circuit solved directly at `u` and `g2`, approached in small steps as the table does.
    fn direct(v: &InverterValues, u: f64, g2: f64) -> State {
        let mut x = rest(v);
        let t0 = tail_top(v, x[0]);
        for k in 1..=200 {
            let part = k as f64 / 200.0;
            newton(v, (u - g2) * part, Some(t0 + g2 * part), &mut x);
        }
        x
    }

    #[test]
    fn table_matches_direct_solves() {
        let v = InverterValues::SUPER_LEAD;
        let (pi, r) = (PhaseInverter::new(v), rest(&v));
        for (u, g2) in [
            (-7.3, 0.0),
            (-0.37, 0.0),
            (0.05, 0.0),
            (1.3, 0.0),
            (3.1, 0.0),
            (25.0, 0.0),
            (-3.0, -2.7),
            (0.4, -1.3),
            (6.0, 7.1),
        ] {
            let x = direct(&v, u, g2);
            let [non, inv] = pi.process(u, g2).v;
            for (got, want) in [(non, x[3] - r[3]), (inv, x[2] - r[2])] {
                assert!((got - want).abs() < 0.2, "{u}, {g2}: {got} vs {want}");
            }
        }
    }

    #[test]
    fn output_resistances_are_the_circuits() {
        let v = InverterValues::SUPER_LEAD;
        let pi = PhaseInverter::new(v);
        // A plate whose triode is cut off is its load resistor alone, and the other's load hardly
        // reaches it.
        let r = pi.process(30.0, 0.0).r;
        assert!((r[0][0] / v.ra_non - 1.0).abs() < 0.01, "{r:?}");
        assert!(r[0][1].abs() < 0.01 * v.ra_non, "{r:?}");
        // At rest, loaded in opposition, the cathode stays put: Ra in parallel with the triode's
        // own resistance (valvewizard.co.uk/acltp.html).
        let x = rest(&v);
        let g2 = tail_top(&v, x[0]);
        let r = pi.process(0.0, 0.0).r;
        for (side, ra, plate) in [(0, v.ra_non, x[3]), (1, v.ra_inv, x[2])] {
            let own = 1.0 / Tube::ECC83.plate(g2 - x[0], plate - x[0]).2;
            let got = r[side][side] - r[side][1 - side];
            let want = 1.0 / (1.0 / ra + 1.0 / own);
            assert!(
                (got / want - 1.0).abs() < 0.05,
                "side {side}: {got} vs {want}"
            );
        }
    }
}
