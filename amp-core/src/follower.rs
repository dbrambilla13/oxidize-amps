//! Cathode follower, DC-coupled to the plate of the stage before it and loaded by the tone stack.
//!
//! ```text
//!  plate before ── G
//!                  │  plate tied to B+
//!                  K ──┬── Rk ── gnd
//!                      └── tone stack
//! ```
//!
//! The grid is the previous plate: with no resistor between the two, they are one node and one
//! circuit. When the previous stage cuts off its plate rises towards B+, the grid passes the
//! cathode and its current pulls that plate down: the top of the wave flattens, the follower's own,
//! asymmetric clipping. The tone stack takes current from the cathode, and on loud notes brings it
//! on sooner. [`crate::TriodeStage`] solves the stage and the follower together: this module gives
//! it the follower as a load on its plate ([`CathodeFollower::load`]).

use crate::Tube;
use crate::triode::{Tangent, step_scale};

/// One 12AX7 cathode follower, solved inside the stage that drives it. Real-time safe.
pub(crate) struct CathodeFollower {
    /// The supply it shares with its stage, without sag and with it, and its cathode resistor.
    b_nominal: f64,
    b_plus: f64,
    rk: f64,
    /// Cathode voltage, and where it rests.
    k: f64,
    k_rest: f64,
    tangent: Tangent,
    /// What hangs on the cathode, `rk` included, within the sample: its swing with no current, and
    /// a resistance.
    open: f64,
    ohms: f64,
    /// Current left over at the cathode, and what the grid's and the cathode's volts do to it.
    residual: f64,
    by_grid: f64,
    by_cathode: f64,
}

impl CathodeFollower {
    pub fn new(rk: f64, b_plus: f64) -> Self {
        Self {
            b_nominal: b_plus,
            b_plus,
            rk,
            k: b_plus * 0.6,
            k_rest: 0.0,
            tangent: Tangent::default(),
            open: 0.0,
            ohms: rk,
            residual: 0.0,
            by_grid: 0.0,
            by_cathode: 1.0,
        }
    }

    /// Before its stage looks for the operating point: only `rk` on the cathode.
    pub fn start(&mut self) {
        *self = Self::new(self.rk, self.b_nominal);
    }

    /// The operating point is found: from here the cathode's load works on its swing.
    pub fn settle(&mut self) {
        self.k_rest = self.k;
    }

    #[inline]
    pub fn set_supply_droop(&mut self, droop: f64) {
        self.b_plus = self.b_nominal * (1.0 + droop);
    }

    /// The network on the cathode in this sample ([`crate::ToneStack::open_circuit`]).
    #[inline]
    pub fn set_network(&mut self, open: f64, ohms: f64) {
        self.open = open;
        self.ohms = ohms;
    }

    /// Swing of the current into that network in the last sample.
    #[inline]
    pub fn current(&self) -> f64 {
        (self.k - self.k_rest - self.open) / self.ohms
    }

    #[inline]
    pub fn evaluate(&mut self, grid: f64) {
        self.tangent = Tangent::new(&Tube::ECC83, [grid, self.b_plus, self.k]);
    }

    /// Grid current that the driving plate has to supply, and its slope against the plate's
    /// voltage with the cathode moving along: the cathode's node taken out of the stage's equations.
    #[inline]
    pub fn load(&mut self, grid: f64) -> (f64, f64) {
        let ((ip, dip_g, dip_p), (ig, dig)) = self.tangent.currents([grid, self.b_plus, self.k]);
        self.residual = ip + ig - self.k_rest / self.rk - self.current();
        self.by_grid = dip_g + dig;
        self.by_cathode = dip_g + dip_p + dig + 1.0 / self.ohms;
        (
            ig - dig * self.residual / self.by_cathode,
            dig * (1.0 - self.by_grid / self.by_cathode),
        )
    }

    /// The cathode's step for the grid's, and how much of both the tube's tangent allows.
    #[inline]
    pub fn step(&self, grid: f64, dg: f64) -> (f64, f64) {
        let dk = (self.residual + self.by_grid * dg) / self.by_cathode;
        (dk, step_scale([grid, self.b_plus, self.k], [dg, 0.0, dk]))
    }

    /// Take the step; returns how far it lands from where the tube was evaluated.
    #[inline]
    pub fn advance(&mut self, grid: f64, dk: f64) -> f64 {
        self.k = (self.k + dk).clamp(0.0, self.b_plus);
        self.tangent.distance([grid, self.b_plus, self.k])
    }

    /// Cathode voltage after the last sample.
    pub fn cathode(&self) -> f64 {
        self.k
    }
}

#[cfg(test)]
mod tests {
    use crate::{Archetype, Chain, ToneStack, ToneStackValues, TriodeStage};

    const SR: f64 = 192_000.0;

    /// `ngspice -b spice/cathode_follower.cir`: triode, follower and tone stack in one circuit.
    #[test]
    fn matches_ngspice() {
        let chain = Chain::for_archetype(Archetype::BritishLead);
        let mut stage = TriodeStage::new(chain.last_stage(), SR);
        stage.set_follower(chain.follower);
        let near = |what: &str, got: f64, want: f64| {
            assert!(
                (got - want).abs() < 0.1,
                "{what}: {got} V, ngspice {want} V"
            );
        };
        near("plate at rest", stage.operating_point().plate, 202.5919);
        near(
            "cathode at rest",
            stage.follower_cathode().unwrap(),
            203.0143,
        );

        let source = chain.follower.unwrap();
        let mut stack = ToneStack::new(
            ToneStackValues {
                source,
                ..chain.stack
            },
            SR,
        );
        // Plate, cathode and stack: the lowest and highest volts in 50 to 60 ms and 60 to 70 ms.
        let mut ranges = [[(f64::MAX, f64::MIN); 3]; 2];
        for i in 0..(0.07 * SR) as usize {
            let t = i as f64 / SR;
            let mut x = 0.5 * (6283.185 * t).sin();
            if t > 0.05 {
                x += 40.0 * (-(t - 0.05) / 0.04).exp() * (691.15 * (t - 0.05)).sin();
            }
            stack.open_circuit(0.0);
            let (open, ohms) = stack.input_node();
            stage.set_network(open, ohms);
            stage.process(x);
            let out = stack.drive(stage.network_current());
            if t > 0.05 {
                let volts = [stage.nodes().0, stage.follower_cathode().unwrap(), out];
                let range = &mut ranges[usize::from(t > 0.06)];
                for ((lo, hi), v) in range.iter_mut().zip(volts) {
                    (*lo, *hi) = (lo.min(v), hi.max(v));
                }
            }
        }
        let [first, second] = ranges;
        near("plate's top", first[0].1, 298.6559);
        near("cathode's top", first[1].1, 297.7722);
        near("cathode's bottom", first[1].0, 111.7472);
        near("stack's bottom", first[2].0, -59.90074);
        near("stack's top", first[2].1, 57.02746);
        near("stack's bottom, later", second[2].0, -60.45881);
        near("stack's top, later", second[2].1, 52.01245);
    }
}
