//! Cathode follower, DC-coupled to the plate of the stage before it.
//!
//! ```text
//!  previous plate ── Rsource+Rstopper ── G
//!                                        │  plate tied to B+
//!                                        K ── Rk ── gnd
//!                                        └── out (to the tone stack)
//! ```
//!
//! The grid sits at the previous plate's DC voltage, a couple of volts below the cathode. When
//! the previous stage cuts off its plate rises towards B+, the grid passes the cathode, grid
//! current flows through the series resistance and the top of the wave flattens: the follower's
//! own, asymmetric clipping. There are no capacitors, so each sample is a 2×2 Newton solve.

use crate::Tube;
use crate::triode::{Tangent, limit_step};

const MAX_ITER: usize = 16;
/// In volts, as for the triode stage.
const TOL: f64 = 5e-4;

/// Component values of a cathode follower, in volts and ohms.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FollowerValues {
    pub tube: Tube,
    pub b_plus: f64,
    /// Grid stopper plus the output impedance of the plate that drives it.
    pub r_series: f64,
    pub rk: f64,
}

impl FollowerValues {
    /// 270k grid stopper (plus about 60k from the driving plate) and a 100k cathode resistor, as
    /// after the second triode of a 1959 Super Lead. The plate takes a higher supply node than
    /// the gain stages: at 250 V the tube could not carry the cathode current and would sit in
    /// grid conduction at rest.
    pub const ECC83_FOLLOWER: Self = Self {
        tube: Tube::ECC83,
        b_plus: 330.0,
        r_series: 330e3,
        rk: 100e3,
    };
}

/// One cathode follower running sample by sample. Real-time safe.
pub struct CathodeFollower {
    v: FollowerValues,
    /// DC voltage of the plate that drives the grid.
    input_rest: f64,
    g: f64,
    k: f64,
    k_rest: f64,
    tangent: Tangent,
    /// The supply in `v` before any sag ([`CathodeFollower::set_supply_droop`]).
    b_nominal: f64,
}

impl CathodeFollower {
    /// `input_rest` is the DC voltage of the plate that drives it.
    pub fn new(values: FollowerValues, input_rest: f64) -> Self {
        let mut f = Self {
            v: values,
            input_rest,
            g: input_rest,
            k: input_rest,
            k_rest: 0.0,
            tangent: Tangent::default(),
            b_nominal: values.b_plus,
        };
        f.reset();
        f
    }

    /// Settle at the quiescent point. Allocation-free.
    /// Lower the supply by the power supply's sag (`droop` volts, zero or negative). Cheap:
    /// call it every few samples.
    #[inline]
    pub fn set_supply_droop(&mut self, droop: f64) {
        self.v.b_plus = self.b_nominal + droop;
    }

    pub fn reset(&mut self) {
        self.v.b_plus = self.b_nominal;
        self.g = self.input_rest;
        self.k = self.input_rest;
        for _ in 0..200 {
            self.evaluate();
            if self.step(self.input_rest) < TOL {
                break;
            }
        }
        self.k_rest = self.k;
    }

    /// Cathode voltage at rest.
    pub fn cathode_rest(&self) -> f64 {
        self.k_rest
    }

    /// Node voltages: grid, plate (on the supply), cathode.
    #[inline]
    fn at(&self) -> [f64; 3] {
        [self.g, self.v.b_plus, self.k]
    }

    #[inline]
    fn evaluate(&mut self) {
        self.tangent = Tangent::new(&self.v.tube, self.at());
    }

    /// One Newton step along the tube's tangent towards the solution for the driving voltage
    /// `vs`; returns how far it lands from where the tube was evaluated.
    #[inline]
    fn step(&mut self, vs: f64) -> f64 {
        let v = &self.v;
        let ((ip, dip_g, dip_p), (ig, dig)) = self.tangent.currents(self.at());

        // Residuals: current into the grid node and out of the cathode node.
        let f1 = (vs - self.g) / v.r_series - ig;
        let f2 = ip + ig - self.k / v.rk;
        // Jacobian over (g, k). d(vpk)/dk = -1.
        let j11 = -1.0 / v.r_series - dig;
        let j12 = dig;
        let j21 = dip_g + dig;
        let j22 = -dip_g - dip_p - dig - 1.0 / v.rk;
        let det = j11 * j22 - j12 * j21;
        if det.abs() < 1e-30 {
            return 0.0;
        }
        let dg = ((-f1) * j22 - j12 * (-f2)) / det;
        let dk = (j11 * (-f2) - j21 * (-f1)) / det;
        let [dg, _, dk] = limit_step(self.at(), [dg, 0.0, dk]);
        self.g += dg;
        self.k = (self.k + dk).clamp(0.0, v.b_plus);
        self.tangent.distance(self.at())
    }

    /// One sample: the driving plate's swing around its DC point in, the cathode's swing out.
    #[inline]
    pub fn process(&mut self, swing: f64) -> f64 {
        self.solve(self.input_rest + swing);
        self.k - self.k_rest
    }

    /// Newton for one sample; returns the last step, under [`TOL`] when it got there.
    #[inline]
    fn solve(&mut self, vs: f64) -> f64 {
        // As in `TriodeStage::process`: the first step reuses the last sample's tangent.
        let mut distance = self.step(vs);
        for _ in 0..MAX_ITER {
            if distance < TOL {
                break;
            }
            self.evaluate();
            distance = self.step(vs);
        }
        distance
    }

    /// Grid and cathode voltages after the last sample.
    pub fn nodes(&self) -> (f64, f64) {
        (self.g, self.k)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// See `triode::tests::every_stage_is_solved_whatever_the_swing`.
    #[test]
    fn is_solved_whatever_the_swing() {
        let mut f = CathodeFollower::new(FollowerValues::ECC83_FOLLOWER, 180.0);
        for swing in [20.0, 70.0, 150.0, 300.0] {
            for i in 0..2_000 {
                let vs = f.input_rest + swing * (i as f64 * 0.27).sin();
                let left = f.solve(vs);
                assert!(left < TOL, "{swing} V, sample {i}: {left} V to go");
            }
        }
    }

    /// Plate of `StageValues::ECC83_PREAMP` at rest.
    const PLATE_REST: f64 = 170.1017;

    fn peaks(amp: f64) -> (f64, f64) {
        let mut f = CathodeFollower::new(FollowerValues::ECC83_FOLLOWER, PLATE_REST);
        let sr = 200_000.0;
        let w = std::f64::consts::TAU * 200.0 / sr;
        (0..4_000).fold((f64::MIN, f64::MAX), |(hi, lo), i| {
            let k = f.process(amp * (w * i as f64).sin()) + f.cathode_rest();
            (hi.max(k), lo.min(k))
        })
    }

    #[test]
    fn matches_ngspice() {
        // `ngspice -b spice/cathode_follower.cir`.
        let f = CathodeFollower::new(FollowerValues::ECC83_FOLLOWER, PLATE_REST);
        assert!(
            (f.cathode_rest() - 170.7747).abs() < 0.01,
            "{}",
            f.cathode_rest()
        );
        for (amp, max, min) in [(1.0, 171.7606, 169.7888), (80.0, 231.9688, 91.98744)] {
            let (hi, lo) = peaks(amp);
            assert!((hi - max).abs() < 0.05, "{amp} V: max {hi} vs {max}");
            assert!((lo - min).abs() < 0.05, "{amp} V: min {lo} vs {min}");
        }
    }

    #[test]
    fn follows_with_unity_gain_and_no_inversion() {
        let (hi, lo) = peaks(1.0);
        let gain = (hi - lo) / 2.0;
        assert!((0.95..1.0).contains(&gain), "{gain}");
    }

    #[test]
    fn large_swings_flatten_the_top() {
        // Grid current through the series resistance holds the cathode back when the grid
        // goes up; the bottom just follows.
        let f = CathodeFollower::new(FollowerValues::ECC83_FOLLOWER, PLATE_REST);
        let (hi, lo) = peaks(80.0);
        let (up, down) = (hi - f.cathode_rest(), f.cathode_rest() - lo);
        assert!(up < 0.85 * down, "up {up}, down {down}");
    }

    #[test]
    fn returns_to_rest() {
        let mut f = CathodeFollower::new(FollowerValues::ECC83_FOLLOWER, PLATE_REST);
        for i in 0..1_000 {
            f.process(if i % 2 == 0 { 100.0 } else { -100.0 });
        }
        assert!(f.process(0.0).abs() < 1e-6);
    }
}
