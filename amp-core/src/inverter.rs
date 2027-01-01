//! The phase inverter: a long-tailed pair, solved as a circuit once and kept as a table.
//!
//! ```text
//!            B+            B+
//!            │             │
//!           Ra (inv)      Ra (non)
//!            ├── out inv   ├── out non
//!          ┌─┴─┐         ┌─┴─┐
//!  in ─Rs──┤ 1 │         │ 2 ├──┬── C (second) ── F
//!          └─┬─┘         └─┬─┘  1M ── T
//!            └──── K ──────┘
//!                  │
//!                 Rb   (bias)
//!                  T ── grids' 1M returns
//!                 Rt   (tail)
//!                  F ── C (second), and the feedback comes in here
//!                 Rf   (feedback's return)
//!                 gnd
//! ```
//!
//! Its input is not one voltage but two, and it does not drive open circuits:
//!
//! - What comes back from the output enters under the tail, where it moves the tail and the second grid
//!   together: for the pair, the same as taking it off the input. The resistor it meets there also
//!   carries the pair's own current, so F, and the second grid with it, follow the cathodes a little.
//! - The second grid is held at F by a capacitor (0.1 µF) whose leak returns to the tail. Loud notes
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
    pub tube: Tube,
    pub b_plus: f64,
    /// Plate load of the driven (inverting) triode.
    pub ra_inv: f64,
    /// Plate load of the other (non-inverting) triode, usually larger to balance the gains.
    pub ra_non: f64,
    /// Cathode bias resistor, between the cathodes and the top of the tail.
    pub r_bias: f64,
    pub r_tail: f64,
    /// What the bottom of the tail sees to ground: the feedback's two resistors in parallel. Zero
    /// without feedback.
    pub r_return: f64,
    /// Impedance driving the first grid: where its grid current flows.
    pub r_source: f64,
    /// Coupling capacitor into the first grid and the grid's leak to the tail, zero for none.
    /// A loud note's grid current charges it and biases the pair colder for tens of
    /// milliseconds (blocking): see [`PhaseInverter::grid_current`].
    pub c_in: f64,
    pub r_leak: f64,
    /// The second grid's capacitor to the bottom of the tail and its leak to the top of the tail. In the loud half
    /// waves that cut the first triode off, the second one draws grid current and charges it.
    pub c_second: f64,
    pub r_second: f64,
}

impl InverterValues {
    /// Marshall 1959 Super Lead, from the 1988 drawing (el34world.com); its supply is an estimate.
    pub const SUPER_LEAD: Self = Self {
        tube: Tube::ECC83,
        b_plus: 340.0,
        ra_inv: 82e3,
        ra_non: 100e3,
        r_bias: 470.0,
        r_tail: 10e3,
        // 4.7k to ground, 100k from the output.
        r_return: 4.5e3,
        // The tone stack's output impedance.
        r_source: 82e3,
        c_in: 22e-9,
        // shortcut: the drawings of the amps without a Master have 1M in both places; 100k while
        // their `drive_db`, fitted, drives the pair harder than the original's preamp could (DESIGN.md).
        r_leak: 100e3,
        c_second: 100e-9,
        r_second: 100e3,
    };

    /// JCM800 2203: the 1959's pair, value for value, behind the Master.
    pub const LEAD: Self = Self {
        r_leak: 1e6,
        r_second: 1e6,
        ..Self::SUPER_LEAD
    };

    /// Soldano SLO-100 (drawing of March 1996): the 1959's pair, the feedback through 39k.
    pub const AMERICAN_LEAD: Self = Self {
        r_return: 4.2e3,
        c_in: 20e-9,
        ..Self::LEAD
    };

    /// Mesa/Boogie Dual Rectifier Rev F: the 1959's pair on a higher supply, behind the Master. Its
    /// feedback is out in Modern; with it in, what the tail sees is 4.3k.
    pub const RECTIFIED_LEAD: Self = Self {
        b_plus: 422.0,
        ra_non: 90e3,
        r_return: 4.7e3,
        c_in: 20e-9,
        ..Self::LEAD
    };

    /// Mesa/Boogie Mark IIC+ (factory drawing): a long tail and small leaks, driven by the equalizer.
    pub const CALIFORNIA_LEAD: Self = Self {
        b_plus: 397.0,
        ra_non: 91e3,
        r_tail: 22e3,
        // 3.3k and 1.5k in series; the 47 nF across the 3.3k is left out.
        r_return: 4.5e3,
        r_source: 1e3,
        c_in: 47e-9,
        r_leak: 100e3,
        r_second: 150e3,
        ..Self::LEAD
    };

    /// Peavey 5150 (1992): 100k before the first grid on top of the plate that drives it.
    pub const MODERN_HIGH_GAIN: Self = Self {
        b_plus: 456.0,
        r_return: 4.2e3,
        r_source: 140e3,
        c_second: 47e-9,
        ..Self::LEAD
    };

    /// Fender Twin Reverb AB763 (factory drawing): a 12AT7 on 450 V, driven through the 220k mixer.
    pub const AB763: Self = Self {
        tube: Tube::ECC81,
        b_plus: 450.0,
        r_tail: 22e3,
        // 100 ohms to ground, 820 from the output.
        r_return: 90.0,
        r_source: 120e3,
        c_in: 1e-9,
        // The drawing's: less would take the lows away, with so small a capacitor.
        r_leak: 1e6,
        ..Self::SUPER_LEAD
    };

    /// Vox AC30 Top Boost (drawing AC30/TB): equal plate loads, a long tail, no feedback.
    pub const AC30: Self = Self {
        b_plus: 275.0,
        ra_inv: 100e3,
        r_bias: 1.2e3,
        r_tail: 47e3,
        r_return: 0.0,
        // The two channels' 220k.
        r_source: 120e3,
        c_in: 47e-9,
        c_second: 47e-9,
        ..Self::SUPER_LEAD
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
const ROWS: usize = 19;
const REST_ROW: usize = 7;
const ROW_VOLTS: f64 = 2.0;

/// Unknowns of the circuit: cathode, first grid, inverting plate, non-inverting plate, second grid.
type State = [f64; 5];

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
    /// The cathode above its rest, each grid above the cathode, and how each moves with the load
    /// current out of either plate.
    slow: Box<[[[f32; 9]; POINTS]; ROWS]>,
    /// Each grid above the cathode at rest, and the second one's current there.
    rest_grids: [f64; 2],
    rest_current: f64,
    /// Plates at rest (non-inverting, inverting).
    pub(crate) rest_plates: [f64; 2],
    /// Rolls the highs off before the first grid: what drives it and the tube's own capacitance.
    miller: f64,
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
        let held = held(v, &rest);
        let mut fast = Box::new([[[0.0f32; 6]; POINTS]; ROWS]);
        let mut slow = Box::new([[[0.0f32; 9]; POINTS]; ROWS]);
        let mid = POINTS / 2;
        for row in 0..ROWS {
            let g2 = (row as f64 - REST_ROW as f64) * ROW_VOLTS;
            let grids = |u: f64| Some([rest[4] + g2 + u, held + g2]);
            let mut start = rest;
            newton(v, grids(0.0), &mut start);
            // Walk out from the middle in both directions, each solve starting from the last.
            for dir in [1isize, -1] {
                let mut x = start;
                for k in 0..=mid {
                    let i = (mid as isize + dir * k as isize) as usize;
                    let u = U0 * ((i as f64 - mid as f64) * STEP).sinh();
                    let jac = newton(v, grids(u), &mut x);
                    // One ampere out of each plate in turn.
                    let non = solve(jac, [0.0, 0.0, 0.0, v.ra_non, 0.0]);
                    let inv = solve(jac, [0.0, 0.0, v.ra_inv, 0.0, 0.0]);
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
                        x[4] - x[0],
                        -non[0],
                        -inv[0],
                        non[0] - non[1],
                        inv[0] - inv[1],
                        non[0] - non[4],
                        inv[0] - inv[4],
                    ]
                    .map(|v| v as f32);
                }
            }
        }
        // Silence stays silent.
        fast[REST_ROW][mid][..2].fill(0.0);
        slow[REST_ROW][mid][0] = 0.0;
        let at_rest = slow[REST_ROW][mid];
        let step = 1.0;
        let mut x = rest;
        newton(v, Some([rest[4] + step, held]), &mut x);
        let gain = (rest[2] - x[2]) / step;
        Self {
            values,
            fast,
            slow,
            rest_grids: [1, 2].map(|i| f64::from(at_rest[i])),
            rest_current: v.tube.grid(f64::from(at_rest[2])).0,
            rest_plates: [rest[3], rest[2]],
            // The cathode follows half of the grid.
            miller: v.r_source * (v.tube.c_gp * (1.0 + gain) + 0.5 * v.tube.c_gk),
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

    /// Time constant of what drives the first grid against the tube's own capacitance, in seconds.
    pub(crate) fn miller(&self) -> f64 {
        self.miller
    }

    /// Above their values at rest, for the `u` that gave `swing` and with `load` drawn from the two
    /// plates: the current into each grid, the top of the tail and the second grid. They charge the
    /// two capacitors.
    #[inline]
    pub(crate) fn charge(&self, u: f64, g2: f64, swing: &Swing, load: [f64; 2]) -> [f64; 4] {
        let at = blend(&self.slow, swing.at.0, swing.at.1).0.map(f64::from);
        let moved = |i: usize| at[i] + at[3 + 2 * i] * load[0] + at[4 + 2 * i] * load[1];
        let (k, first, second) = (moved(0), moved(1), moved(2));
        let v = &self.values;
        // What the source's resistor passes, far less sensitive to the table's error than the tube's law.
        // The source stays within the table: no preamp swings further, a hot `drive_db` can.
        let end = U0 * T_MAX.sinh();
        let u = u.clamp(g2 - end, g2 + end);
        let first = (u - (first - self.rest_grids[0] + k)) / v.r_source;
        let current = v.tube.grid(second).0 - self.rest_current;
        let r = v.r_bias + v.r_tail + v.r_return;
        let tail = k - v.r_bias * (k + v.r_return * current) / r;
        [first, current, tail, second - self.rest_grids[1] + k]
    }
}

/// The voltage the second grid's capacitor holds at rest.
fn held(v: &InverterValues, rest: &State) -> f64 {
    let current = v.tube.grid(rest[4] - rest[0]).0;
    let tail = (rest[0] + v.r_return * current) / (v.r_bias + v.r_tail + v.r_return);
    rest[4] - v.r_return * (tail - current)
}

/// Newton from `x`. `grids` is the voltage that drives the first grid through its source and the one
/// on the second grid's capacitor, `None` at rest, where both grids sit at the top of the tail. Returns
/// the Jacobian at the solution. Off the audio thread only.
fn newton(v: &InverterValues, grids: Option<[f64; 2]>, x: &mut State) -> [State; 5] {
    let tube = v.tube;
    let rk = v.r_bias + v.r_tail + v.r_return;
    let mut jac = [[0.0; 5]; 5];
    for _ in 0..200 {
        let [k, g1, a_inv, a_non, g2] = *x;
        let (i1, i1g, i1p) = tube.plate(g1 - k, a_inv - k);
        let (i2, i2g, i2p) = tube.plate(g2 - k, a_non - k);
        let (j1, j1g) = tube.grid(g1 - k);
        let (j2, j2g) = tube.grid(g2 - k);
        // The second grid's current comes through its capacitor out of the bottom of the tail.
        let tail = (k + v.r_return * j2) / rk;
        let (tail_k, tail_g2) = ((1.0 - v.r_return * j2g) / rk, v.r_return * j2g / rk);
        // Each grid's own equation: the residual and its slopes against the cathode and the grid.
        let top = k - v.r_bias * tail;
        let (first, second) = match grids {
            Some([g, held]) => (
                (
                    g1 - g + v.r_source * j1,
                    -v.r_source * j1g,
                    1.0 + v.r_source * j1g,
                    0.0,
                ),
                (
                    g2 - held - v.r_return * (tail - j2),
                    -v.r_return * (tail_k + j2g),
                    1.0 - v.r_return * (tail_g2 - j2g),
                ),
            ),
            None => (
                (
                    g1 - top + v.r_source * j1,
                    v.r_bias * tail_k - 1.0 - v.r_source * j1g,
                    1.0 + v.r_source * j1g,
                    v.r_bias * tail_g2,
                ),
                (g2 - top, v.r_bias * tail_k - 1.0, 1.0 + v.r_bias * tail_g2),
            ),
        };
        let f = [
            rk * (tail - (i1 + i2 + j1 + j2)),
            first.0,
            a_inv - (v.b_plus - v.ra_inv * i1),
            a_non - (v.b_plus - v.ra_non * i2),
            second.0,
        ];
        jac = [
            [
                rk * (tail_k + i1g + i1p + i2g + i2p + j1g + j2g),
                -rk * (i1g + j1g),
                -rk * i1p,
                -rk * i2p,
                rk * (tail_g2 - i2g - j2g),
            ],
            [first.1, first.2, 0.0, 0.0, first.3],
            [
                -v.ra_inv * (i1g + i1p),
                v.ra_inv * i1g,
                1.0 + v.ra_inv * i1p,
                0.0,
                0.0,
            ],
            [
                -v.ra_non * (i2g + i2p),
                0.0,
                0.0,
                1.0 + v.ra_non * i2p,
                v.ra_non * i2g,
            ],
            [second.1, 0.0, 0.0, 0.0, second.2],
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
    let mut x = [1.0, 0.0, 0.6 * v.b_plus, 0.6 * v.b_plus, 0.0];
    newton(v, None, &mut x);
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
        // whose source is 47k and whose second grid is held to ground.
        let v = InverterValues {
            r_source: 47e3,
            r_return: 0.0,
            ..InverterValues::SUPER_LEAD
        };
        let r = rest(&v);
        for (got, want) in [(r[0], 27.23737), (r[2], 226.2393), (r[3], 218.5858)] {
            assert!((got - want).abs() < 0.01, "rest {got} vs {want}");
        }
        assert!((r[4] - 26.01468).abs() < 0.01);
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
        let (first, second) = (x[4], held(v, &x));
        for k in 1..=200 {
            let part = k as f64 / 200.0;
            newton(v, Some([first + u * part, second + g2 * part]), &mut x);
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
            // Where two loud notes held together take the American Clean.
            (4.0, -11.3),
        ] {
            let x = direct(&v, u, g2);
            let [non, inv] = pi.process(u, g2).v;
            for (got, want) in [(non, x[3] - r[3]), (inv, x[2] - r[2])] {
                assert!((got - want).abs() < 0.4, "{u}, {g2}: {got} vs {want}");
            }
        }
    }

    #[test]
    fn output_resistances_are_the_circuits() {
        // With the second grid held to ground, as in the textbook pair.
        let v = InverterValues {
            r_return: 0.0,
            ..InverterValues::SUPER_LEAD
        };
        let pi = PhaseInverter::new(v);
        // A plate whose triode is cut off is its load resistor alone, and the other's load hardly
        // reaches it.
        let r = pi.process(30.0, 0.0).r;
        assert!((r[0][0] / v.ra_non - 1.0).abs() < 0.01, "{r:?}");
        assert!(r[0][1].abs() < 0.01 * v.ra_non, "{r:?}");
        // At rest, loaded in opposition, the cathode stays put: Ra in parallel with the triode's
        // own resistance (valvewizard.co.uk/acltp.html).
        let x = rest(&v);
        let r = pi.process(0.0, 0.0).r;
        for (side, ra, plate) in [(0, v.ra_non, x[3]), (1, v.ra_inv, x[2])] {
            let own = 1.0 / v.tube.plate(x[4] - x[0], plate - x[0]).2;
            let got = r[side][side] - r[side][1 - side];
            let want = 1.0 / (1.0 / ra + 1.0 / own);
            assert!(
                (got / want - 1.0).abs() < 0.05,
                "side {side}: {got} vs {want}"
            );
        }
    }
}
