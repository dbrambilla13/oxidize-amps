//! A common-cathode triode gain stage, solved as a circuit at every sample.
//!
//! ```text
//!   in ──┤├── A ──Rs── G     B+
//!        Cin  │        │      │
//!            Rleak    ┌┴┐    Ra
//!             │       │T├────┴── P (output)
//!            gnd      └┬┘
//!                      K ──┬── Rk ── gnd
//!                          └── Ck ── gnd
//! ```
//!
//! The plate current follows Koren's triode model; the grid current follows Dempwolf et al.
//! Grid current is what makes the stage respond to the hand: on a hard pick the grid conducts,
//! `Cin` charges through `Rs`, the bias moves colder and the stage compresses, then recovers as
//! `Cin` discharges through `Rleak`. The cathode bypass `Ck` charges with the signal too.
//!
//! The tube's own capacitances sit between its electrodes (grid–plate, grid–cathode,
//! plate–cathode). The grid–plate one is the Miller capacitance: seen from the grid it is
//! multiplied by the stage's gain, and with the grid stopper it rolls the highs off before they
//! are amplified and clipped.
//!
//! Capacitors use trapezoidal companion models; the three node voltages (G, P, K) come from
//! Newton–Raphson on the node equations, starting from the previous sample.
use crate::curve::ln_softplus;
use crate::follower::CathodeFollower;

/// Koren's 12AX7 plate-current parameters and Dempwolf's grid-current parameters.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tube {
    pub mu: f64,
    pub ex: f64,
    pub kg1: f64,
    pub kp: f64,
    pub kvb: f64,
    /// Grid current: Ig = gg · (softplus(cg · Vgk) / cg)^xi.
    pub gg: f64,
    pub cg: f64,
    pub xi: f64,
    /// Capacitances between the electrodes, in farads: grid–plate, grid–cathode,
    /// plate–cathode. The grid–plate one, multiplied by the stage's gain (Miller effect), loads
    /// whatever drives the grid and rolls the highs off stage after stage.
    pub c_gp: f64,
    pub c_gk: f64,
    pub c_pk: f64,
}

impl Tube {
    pub const ECC83: Tube = Tube {
        mu: 100.0,
        ex: 1.4,
        kg1: 1060.0,
        kp: 600.0,
        kvb: 300.0,
        gg: 6.06e-4,
        cg: 13.9,
        xi: 1.354,
        // Datasheet values for one section (RCA 12AX7), with a little wiring.
        c_gp: 1.7e-12,
        c_gk: 1.6e-12,
        c_pk: 0.46e-12,
    };

    /// 12AT7: Koren's plate-current parameters (as in LiveSPICE's `Tubes.xml`), the 12AX7's
    /// grid current, datasheet capacitances. Lower mu and more current than the 12AX7: Fender
    /// drives reverb tanks and phase inverters with it.
    pub const ECC81: Tube = Tube {
        mu: 60.0,
        ex: 1.35,
        kg1: 460.0,
        kp: 300.0,
        kvb: 300.0,
        gg: 6.06e-4,
        cg: 13.9,
        xi: 1.354,
        c_gp: 1.5e-12,
        c_gk: 2.2e-12,
        c_pk: 0.5e-12,
    };

    /// Plate current and its derivatives with respect to Vgk and Vpk.
    #[inline]
    pub(crate) fn plate(&self, vgk: f64, vpk: f64) -> (f64, f64, f64) {
        if vpk <= 0.0 {
            return (0.0, 0.0, 0.0);
        }
        let s = (self.kvb + vpk * vpk).sqrt();
        let (l, dl) = ln_softplus(self.kp * (1.0 / self.mu + vgk / s));
        let ip = 2.0 / self.kg1 * (self.ex * ((vpk / self.kp).ln() + l)).exp();
        let dz_dvpk = -self.kp * vgk * vpk / (s * s * s);
        (
            ip,
            self.ex * ip * dl * self.kp / s,
            self.ex * ip * (1.0 / vpk + dl * dz_dvpk),
        )
    }

    /// Grid current and its derivative with respect to Vgk.
    #[inline]
    pub(crate) fn grid(&self, vgk: f64) -> (f64, f64) {
        let x = self.cg * vgk;
        // Below this the current is under 1e-14 A, some ten nanovolts on the grid leak: skip the
        // table, the logarithm and the exponential that nearly every sample would spend on it.
        if x < -16.0 {
            return (0.0, 0.0);
        }
        let (l, dl) = ln_softplus(x);
        let ig = self.gg * (self.xi * (l - self.cg.ln())).exp();
        (ig, self.xi * ig * dl * self.cg)
    }
}

/// Component values of one stage, in volts, ohms and farads.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StageValues {
    pub tube: Tube,
    pub b_plus: f64,
    pub ra: f64,
    pub rk: f64,
    pub ck: f64,
    /// Coupling capacitor into the grid; zero when the stage is DC-coupled to a network that
    /// already holds its grid at its DC level (`r_leak` then plays no part).
    pub cin: f64,
    pub r_leak: f64,
    pub r_stopper: f64,
    /// Capacitor across the series resistor of the [`StageValues::divider`], zero for none: the
    /// highs go round the divider (the SLO's 120 pF across 2.2M).
    pub c_divider: f64,
    /// Capacitor across the plate resistor, zero for none: it cuts the stage's highs above
    /// 1 / (2π ra c), as high-gain preamps do on almost every stage to tame fizz.
    pub c_plate: f64,
    /// Capacitor from the grid to ground, zero for none: with what drives the grid it cuts the
    /// highs before the stage clips them.
    pub c_grid: f64,
    /// Fraction of the coupled signal that reaches the grid: a series resistor with a grid leak
    /// after it (the SLO's 470k into 1M) as its Thevenin equivalent, with `r_leak` and
    /// `r_stopper` set to the divider's total and parallel resistances. 1 for none.
    pub divider: f64,
    /// Resistor from the plate back to the grid through a large capacitor (AC only), infinite
    /// for none: the stage becomes a low-impedance buffer of gain near -1.
    pub r_feedback: f64,
}

impl StageValues {
    /// A typical 12AX7 preamp stage: 100k plate load, 1.5k cathode bypassed by 22 µF,
    /// 22 nF coupling into a 1M grid leak through a 68k grid stopper.
    pub const ECC83_PREAMP: StageValues = StageValues {
        tube: Tube::ECC83,
        b_plus: 250.0,
        ra: 100e3,
        rk: 1.5e3,
        ck: 22e-6,
        cin: 22e-9,
        r_leak: 1e6,
        r_stopper: 68e3,
        c_divider: 0.0,
        c_plate: 0.0,
        c_grid: 0.0,
        divider: 1.0,
        r_feedback: f64::INFINITY,
    };
}

/// Node voltages at the operating point, for tests and calibration.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OperatingPoint {
    pub grid: f64,
    pub plate: f64,
    pub cathode: f64,
    pub plate_current: f64,
}

/// A tube's currents and slopes where it was last evaluated.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Tangent {
    /// Node voltages there: grid, plate, cathode.
    at: [f64; 3],
    /// Plate current with its slopes against Vgk and Vpk.
    plate: (f64, f64, f64),
    /// Grid current with its slope.
    grid: (f64, f64),
}

impl Tangent {
    pub(crate) fn new(tube: &Tube, at: [f64; 3]) -> Self {
        let [g, p, k] = at;
        Self {
            at,
            plate: tube.plate(g - k, p - k),
            grid: tube.grid(g - k),
        }
    }

    /// The currents and slopes at other node voltages, along the tangent.
    #[inline]
    pub(crate) fn currents(&self, [g, p, k]: [f64; 3]) -> ((f64, f64, f64), (f64, f64)) {
        let [g0, p0, k0] = self.at;
        let vgk = (g - k) - (g0 - k0);
        let vpk = (p - k) - (p0 - k0);
        let ((ip, dg, dp), (ig, dig)) = (self.plate, self.grid);
        ((ip + dg * vgk + dp * vpk, dg, dp), (ig + dig * vgk, dig))
    }

    /// How far node voltages are from where the tube was evaluated, in volts at the grid.
    #[inline]
    pub(crate) fn distance(&self, [g, p, k]: [f64; 3]) -> f64 {
        let [g0, p0, k0] = self.at;
        (g - g0)
            .abs()
            .max((p - p0).abs() * 0.01)
            .max((k - k0).abs())
    }
}

/// How much to take of a Newton step `(dg, dp, dk)` that would land where the tube's tangent says
/// little: the grid far above the cathode, or the plate below it, past the knee. Only those need a limit, and
/// the whole step is scaled: limits per node bend the step off its direction, and in volts per
/// iteration they run out of iterations on the swings of a high-gain stage (at 96 kHz the Lead
/// 6160 then sang a note of its own). `at` holds the node voltages before the step.
#[inline]
pub(crate) fn step_scale([g, p, k]: [f64; 3], [dg, dp, dk]: [f64; 3]) -> f64 {
    let (rise, fall) = (dg - dk, dk - dp);
    // Nearly every step: worth its own exit.
    if rise <= 2.0 && fall <= 0.8 * (p - k) {
        return 1.0;
    }
    let mut scale = 1.0f64;
    let room = 2.0 + (k - g).max(0.0);
    if rise > room {
        scale = room / rise;
    }
    let room = 0.8 * (p - k);
    if room > 0.0 && fall > room {
        scale = scale.min(room / fall);
    }
    scale
}

pub struct TriodeStage {
    v: StageValues,
    tangent: Tangent,
    /// A cathode follower with its grid on this plate, part of the same circuit
    /// ([`TriodeStage::set_follower`]).
    follower: Option<CathodeFollower>,
    t: f64,
    gc: f64,
    gk: f64,
    // Capacitor history currents (trapezoidal).
    hist_c: f64,
    hist_k: f64,
    /// Conductances and history currents of the electrode capacitances: grid–plate,
    /// grid–cathode, plate–cathode. A capacitor's current from its first node to its second is
    /// `g · v − h`.
    ge: [f64; 3],
    he: [f64; 3],
    /// The divider's bypass capacitor and the two resistors in parallel, which together feed the
    /// grid: what the capacitor takes off their resistance within one sample, the voltage its
    /// charge leaves in series, its conductance and history.
    r_less: f64,
    v_off: f64,
    gs: f64,
    hs: f64,
    /// The same capacitor on the open-circuit voltage: a shelf from the divider up to 1. Its
    /// step, and the lows it has let through.
    shelf_step: f64,
    shelf_low: f64,
    /// The same for the capacitor across the plate resistor (supply to plate).
    gpl: f64,
    hpl: f64,
    /// The same for the capacitor from the grid to ground.
    ggr: f64,
    hgr: f64,
    /// Conductance of [`StageValues::r_feedback`]; zero while the DC point settles.
    gfb: f64,
    // Node voltages of the last sample: grid, plate, cathode.
    g: f64,
    p: f64,
    k: f64,
    dc: OperatingPoint,
    /// The supply in `v` before any sag ([`TriodeStage::set_supply_droop`]).
    b_nominal: f64,
    /// Output impedance of whatever drives the grid (the previous plate, a pot), in series with
    /// the grid stopper ([`TriodeStage::set_source_impedance`]).
    r_source: f64,
}

const MAX_ITER: usize = 16;
/// Newton stops after a step this small, in volts. Its error shrinks with the square of the step,
/// so what is left is far below it: tighter only repeats a finished solve.
const TOL: f64 = 5e-4;

impl TriodeStage {
    pub fn new(values: StageValues, sample_rate: f64) -> Self {
        let mut s = Self {
            v: values,
            tangent: Tangent::default(),
            follower: None,
            b_nominal: values.b_plus,
            r_source: 0.0,
            t: 1.0 / sample_rate,
            gc: 0.0,
            gk: 0.0,
            hist_c: 0.0,
            hist_k: 0.0,
            ge: [0.0; 3],
            he: [0.0; 3],
            r_less: 0.0,
            v_off: 0.0,
            gs: 0.0,
            hs: 0.0,
            shelf_step: 0.0,
            shelf_low: 0.0,
            gpl: 0.0,
            hpl: 0.0,
            ggr: 0.0,
            hgr: 0.0,
            gfb: 0.0,
            g: 0.0,
            p: values.b_plus * 0.6,
            k: 1.0,
            dc: OperatingPoint {
                grid: 0.0,
                plate: 0.0,
                cathode: 0.0,
                plate_current: 0.0,
            },
        };
        s.set_sample_rate(sample_rate);
        s
    }

    pub fn set_sample_rate(&mut self, sample_rate: f64) {
        self.t = 1.0 / sample_rate;
        self.reset();
    }

    /// Hang a cathode follower's grid on the plate, with this resistor on its cathode, and settle
    /// again. In each sample the cathode drives the network of [`TriodeStage::set_network`].
    pub fn set_follower(&mut self, rk: Option<f64>) {
        self.follower = rk.map(|rk| CathodeFollower::new(rk, self.b_nominal));
        self.reset();
    }

    /// Before [`TriodeStage::process`]: what hangs on the follower's cathode in this sample, its own
    /// `rk` included, as an open-circuit swing and a resistance.
    #[inline]
    pub fn set_network(&mut self, open: f64, ohms: f64) {
        if let Some(follower) = &mut self.follower {
            follower.set_network(open, ohms);
        }
    }

    /// The current the follower put into that network in the last sample.
    #[inline]
    pub fn network_current(&self) -> f64 {
        self.follower.as_ref().map_or(0.0, |f| f.current())
    }

    /// The follower's cathode voltage after the last sample.
    pub fn follower_cathode(&self) -> Option<f64> {
        self.follower.as_ref().map(|f| f.cathode())
    }

    pub fn operating_point(&self) -> OperatingPoint {
        self.dc
    }

    /// Set the output impedance of what drives the grid. It adds to the grid stopper: the more
    /// resistance before the grid, the sooner grid current flattens the top of the grid swing,
    /// so a stage driven from a plate or a pot clips on both sides of the wave. Cheap: call it
    /// whenever a knob moves.
    #[inline]
    pub fn set_source_impedance(&mut self, ohms: f64) {
        self.r_source = ohms.max(0.0);
    }

    /// Small-signal output impedance at the plate, at the quiescent point:
    /// `ra ∥ (rp + (mu + 1) · rk)`, with `rk` only where the cathode capacitor does not bypass
    /// it in the guitar's range (corner above 100 Hz).
    pub fn output_impedance(&self) -> f64 {
        let v = &self.v;
        let (_, gm, gp) = v.tube.plate(
            self.dc.grid - self.dc.cathode,
            self.dc.plate - self.dc.cathode,
        );
        if gp <= 0.0 {
            return v.ra;
        }
        let rp = 1.0 / gp;
        let mu = gm * rp;
        let bypassed = v.ck > 0.0 && 1.0 / (std::f64::consts::TAU * v.rk * v.ck) < 100.0;
        let rk = if bypassed { 0.0 } else { v.rk };
        let r_tube = rp + (mu + 1.0) * rk;
        v.ra * r_tube / (v.ra + r_tube)
    }

    /// Settle at the quiescent point with no signal. Allocation-free.
    /// Lower the supply by the power supply's sag (`droop`, a share of it, zero or negative). Cheap:
    /// call it every few samples.
    #[inline]
    pub fn set_supply_droop(&mut self, droop: f64) {
        self.v.b_plus = self.b_nominal * (1.0 + droop);
        if let Some(follower) = &mut self.follower {
            follower.set_supply_droop(droop);
        }
    }

    pub fn reset(&mut self) {
        self.v.b_plus = self.b_nominal;
        // Capacitors open: solve the DC point.
        self.gc = 0.0;
        self.gk = 0.0;
        self.hist_c = 0.0;
        self.hist_k = 0.0;
        self.ge = [0.0; 3];
        self.he = [0.0; 3];
        self.r_less = 0.0;
        self.v_off = 0.0;
        self.gs = 0.0;
        self.hs = 0.0;
        self.shelf_low = 0.0;
        self.gpl = 0.0;
        self.hpl = 0.0;
        self.ggr = 0.0;
        self.hgr = 0.0;
        self.gfb = 0.0;
        self.g = 0.0;
        self.p = self.v.b_plus * 0.6;
        self.k = 1.0;
        if let Some(follower) = &mut self.follower {
            follower.start();
        }
        for _ in 0..200 {
            self.evaluate();
            if self.step(0.0) < TOL {
                break;
            }
        }
        if let Some(follower) = &mut self.follower {
            follower.settle();
        }
        let (ip, _, _) = self.v.tube.plate(self.g - self.k, self.p - self.k);
        self.dc = OperatingPoint {
            grid: self.g,
            plate: self.p,
            cathode: self.k,
            plate_current: ip,
        };
        // Then switch the capacitors in, charged to their DC voltages with no current.
        self.gc = 2.0 * self.v.cin / self.t;
        self.gk = 2.0 * self.v.ck / self.t;
        let va = self.node_a(0.0);
        self.hist_c = self.gc * (0.0 - va);
        self.hist_k = self.gk * self.k;
        let tube = &self.v.tube;
        self.ge = [tube.c_gp, tube.c_gk, tube.c_pk].map(|c| 2.0 * c / self.t);
        let across = self.across();
        for ((h, g), v) in self.he.iter_mut().zip(self.ge).zip(across) {
            *h = g * v;
        }
        if self.v.c_divider > 0.0 {
            let r = self.r_parallel();
            self.gs = 2.0 * self.v.c_divider / self.t;
            self.r_less = r - r / (1.0 + r * self.gs);
            self.shelf_step = 1.0 / (1.0 + r * self.gs);
        }
        self.gpl = 2.0 * self.v.c_plate / self.t;
        self.hpl = self.gpl * (self.v.b_plus - self.p);
        self.ggr = 2.0 * self.v.c_grid / self.t;
        self.hgr = self.ggr * self.g;
        self.gfb = 1.0 / self.v.r_feedback;
    }

    /// The divider's two resistors in parallel: part of `r_stopper`.
    fn r_parallel(&self) -> f64 {
        self.v.r_leak * self.v.divider * (1.0 - self.v.divider)
    }

    /// Voltages across the electrode capacitances: grid–plate, grid–cathode, plate–cathode.
    #[inline]
    fn across(&self) -> [f64; 3] {
        [self.g - self.p, self.g - self.k, self.p - self.k]
    }

    /// Voltage of node A (between `Cin`, `Rleak` and `Rs`) given the input and the grid, and
    /// its slope against the grid voltage. With `cin` zero the stage is DC-coupled: node A is
    /// the input itself (a network before it already holds the grid at its DC level).
    #[inline]
    fn node_a_slope(&self, vin: f64) -> (f64, f64) {
        let v = &self.v;
        if v.cin == 0.0 {
            return (vin, 0.0);
        }
        let ys = self.y_stopper();
        let d = 1.0 / v.r_leak + ys + self.gc;
        (
            (self.gc * vin * v.divider - self.hist_c + self.g * ys + self.v_off * ys) / d,
            ys / d,
        )
    }

    /// Conductance of the grid stopper plus the source; a one-ohm floor keeps a DC-coupled
    /// stage with no stopper finite before its source is set.
    #[inline]
    fn y_stopper(&self) -> f64 {
        1.0 / (self.v.r_stopper + self.r_source - self.r_less).max(1.0)
    }

    #[inline]
    fn node_a(&self, vin: f64) -> f64 {
        self.node_a_slope(vin).0
    }

    /// Evaluate the tube at the current node voltages.
    #[inline]
    fn evaluate(&mut self) {
        self.tangent = Tangent::new(&self.v.tube, [self.g, self.p, self.k]);
        if let Some(follower) = &mut self.follower {
            follower.evaluate(self.p);
        }
    }

    /// One Newton step along the tube's tangent; returns how far it lands from where the tube
    /// was evaluated: the tangent's error is about the square of that.
    #[inline]
    fn step(&mut self, vin: f64) -> f64 {
        let v = &self.v;
        let ys = self.y_stopper();
        let (va, dva) = self.node_a_slope(vin);
        let ((ip, dip_g, dip_p), (ig, dig)) = self.tangent.currents([self.g, self.p, self.k]);

        // Electrode capacitances: currents grid→plate, grid→cathode, plate→cathode.
        let [g_gp, g_gk, g_pk] = self.ge;
        let [c_gp, c_gk, c_pk] = {
            let a = self.across();
            [0, 1, 2].map(|i| self.ge[i] * a[i] - self.he[i])
        };

        // Residuals: grid, plate and cathode node currents.
        let i_fb = self.gfb * (self.p - self.dc.plate - self.g);
        let f1 = (va - self.g) * ys
            - self.v_off * ys
            - ig
            - c_gp
            - c_gk
            - (self.ggr * self.g - self.hgr)
            + i_fb;
        let i_plate_c = self.gpl * (v.b_plus - self.p) - self.hpl;
        let (i_load, g_load) = match &mut self.follower {
            Some(follower) => follower.load(self.p),
            None => (0.0, 0.0),
        };
        let f2 = (v.b_plus - self.p) / v.ra + i_plate_c - ip + c_gp - c_pk - i_fb - i_load;
        let f3 = ip + ig - self.k / v.rk - (self.gk * self.k - self.hist_k) + c_gk + c_pk;

        // Jacobian rows over (g, p, k).
        let j11 = ys * (dva - 1.0) - dig - g_gp - g_gk - self.ggr - self.gfb;
        let j12 = g_gp + self.gfb;
        let j13 = dig + g_gk;
        let j21 = -dip_g + g_gp + self.gfb;
        let j22 = -1.0 / v.ra - self.gpl - dip_p - g_gp - g_pk - self.gfb - g_load;
        let j23 = dip_g + dip_p + g_pk;
        let j31 = dip_g + dig + g_gk;
        let j32 = dip_p + g_pk;
        let j33 = -dip_g - dip_p - dig - 1.0 / v.rk - self.gk - g_gk - g_pk;

        // Solve J · delta = -f by Cramer's rule.
        let det = j11 * (j22 * j33 - j23 * j32) - j12 * (j21 * j33 - j23 * j31)
            + j13 * (j21 * j32 - j22 * j31);
        if det.abs() < 1e-30 {
            return 0.0;
        }
        let (b1, b2, b3) = (-f1, -f2, -f3);
        let dg = (b1 * (j22 * j33 - j23 * j32) - j12 * (b2 * j33 - j23 * b3)
            + j13 * (b2 * j32 - j22 * b3))
            / det;
        let dp = (j11 * (b2 * j33 - j23 * b3) - b1 * (j21 * j33 - j23 * j31)
            + j13 * (j21 * b3 - b2 * j31))
            / det;
        let dk = (j11 * (j22 * b3 - b2 * j32) - j12 * (j21 * b3 - b2 * j31)
            + b1 * (j21 * j32 - j22 * j31))
            / det;

        let mut scale = step_scale([self.g, self.p, self.k], [dg, dp, dk]);
        let mut dk_f = 0.0;
        if let Some(follower) = &self.follower {
            let (dk, room) = follower.step(self.p, dp);
            dk_f = dk;
            scale = scale.min(room);
        }
        self.g += dg * scale;
        // Clamped before measuring: at cutoff the plate sits on B+ and a step that keeps pushing
        // must count as converged, or every such sample runs MAX_ITER.
        self.p = (self.p + dp * scale).clamp(0.0, v.b_plus);
        self.k += dk * scale;
        let distance = self.tangent.distance([self.g, self.p, self.k]);
        match &mut self.follower {
            Some(follower) => distance.max(follower.advance(self.p, dk_f * scale)),
            None => distance,
        }
    }

    /// Newton for one sample; returns the last step, under [`TOL`] when it got there.
    #[inline]
    fn solve(&mut self, vin: f64) -> f64 {
        // The first step reuses the last sample's tangent: from one sample to the next the tube
        // moves so little that it saves an evaluation nearly every time.
        let mut distance = self.step(vin);
        for _ in 0..MAX_ITER {
            if distance < TOL {
                break;
            }
            self.evaluate();
            distance = self.step(vin);
        }
        distance
    }

    /// Process one sample: input volts in, plate volts relative to the operating point out.
    #[inline]
    pub fn process(&mut self, vin: f64) -> f64 {
        let bypassed = self.v.c_divider > 0.0;
        let vin = if bypassed {
            let step = self.shelf_step * (vin - self.shelf_low);
            let low = self.shelf_low + step;
            self.shelf_low = low + step;
            vin + (1.0 / self.v.divider - 1.0) * (vin - low)
        } else {
            vin
        };
        self.solve(vin);
        // Update the capacitor histories from the converged voltages.
        let va = self.node_a(vin);
        let vc = vin * self.v.divider - va;
        let ic = self.gc * vc - self.hist_c;
        self.hist_c = self.gc * vc + ic;
        if bypassed {
            let i = (va - self.g - self.v_off) * self.y_stopper();
            let r = self.r_parallel() - self.r_less;
            self.hs = 2.0 * self.gs * (i + self.hs) * r - self.hs;
            self.v_off = self.hs * r;
        }
        let vpl = self.v.b_plus - self.p;
        let ipl = self.gpl * vpl - self.hpl;
        self.hpl = self.gpl * vpl + ipl;
        self.hgr = 2.0 * self.ggr * self.g - self.hgr;
        let ik = self.gk * self.k - self.hist_k;
        self.hist_k = self.gk * self.k + ik;
        let across = self.across();
        for ((h, g), v) in self.he.iter_mut().zip(self.ge).zip(across) {
            let i = g * v - *h;
            *h = g * v + i;
        }
        self.p - self.dc.plate
    }

    /// Current that flowed into the stage from its input (through the stopper) in the last
    /// sample, with `vin` that sample's input: on a DC-coupled stage, the
    /// grid current that the network before it has to supply.
    #[inline]
    pub fn input_current(&self, vin: f64) -> f64 {
        (self.node_a(vin) - self.g) * self.y_stopper()
    }

    /// Plate, cathode and grid voltages after the last sample.
    pub fn nodes(&self) -> (f64, f64, f64) {
        (self.p, self.k, self.g)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Archetype, Chain};
    use std::f64::consts::TAU;

    const SR: f64 = 192_000.0;

    fn stage() -> TriodeStage {
        TriodeStage::new(StageValues::ECC83_PREAMP, SR)
    }

    /// An unfinished solve leaves the wrong charge in the capacitors, and the stage then makes
    /// tones of its own: whatever the swing, at the lowest rate the amps run at.
    #[test]
    fn every_stage_is_solved_whatever_the_swing() {
        for archetype in Archetype::ALL {
            let c = Chain::for_archetype(archetype);
            let stages = [Some(c.v1), Some(c.v2), c.v3, c.v4, c.v5];
            for (n, values) in stages.into_iter().enumerate() {
                let Some(values) = values else { continue };
                for (source, swing) in [(0.0, 5.0), (40e3, 60.0), (200e3, 150.0), (40e3, 300.0)] {
                    let mut s = TriodeStage::new(values, 88_200.0);
                    if n + 1 == c.follower_on() {
                        s.set_follower(c.follower);
                        // About what a tone stack is above the lows.
                        s.set_network(0.0, 25e3);
                    }
                    s.set_source_impedance(source);
                    for i in 0..2_000 {
                        let vin = swing * (i as f64 * 0.27).sin();
                        let left = s.solve(vin);
                        s.process(vin);
                        assert!(
                            left < TOL,
                            "{archetype:?} v{} {swing} V, sample {i}: {left} V to go",
                            n + 1
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn plate_derivatives_match_finite_differences() {
        let t = Tube::ECC83;
        for &(vgk, vpk) in &[(-1.5, 150.0), (-0.5, 100.0), (0.3, 60.0), (-3.0, 220.0)] {
            let (_, dg, dp) = t.plate(vgk, vpk);
            let h = 1e-5;
            let ng = (t.plate(vgk + h, vpk).0 - t.plate(vgk - h, vpk).0) / (2.0 * h);
            let np = (t.plate(vgk, vpk + h).0 - t.plate(vgk, vpk - h).0) / (2.0 * h);
            assert!((dg - ng).abs() < 1e-6 * ng.abs().max(1e-6), "{dg} {ng}");
            assert!((dp - np).abs() < 1e-6 * np.abs().max(1e-6), "{dp} {np}");
        }
        for &vgk in &[-2.0, -0.2, 0.0, 0.5, 2.0] {
            let (_, d) = t.grid(vgk);
            let h = 1e-6;
            let n = (t.grid(vgk + h).0 - t.grid(vgk - h).0) / (2.0 * h);
            assert!((d - n).abs() < 1e-6 * n.abs().max(1e-9), "{d} {n}");
        }
    }

    /// A capacitor across the plate resistor rolls the highs off from 1 / (2π ra c).
    #[test]
    fn plate_capacitor_cuts_the_highs() {
        let gain = |values: StageValues, hz: f64| {
            let mut s = TriodeStage::new(values, SR);
            let w = TAU * hz / SR;
            let n = (SR * 0.2) as usize;
            let out: Vec<f64> = (0..n)
                .map(|i| s.process(0.001 * (w * i as f64).sin()))
                .collect();
            let tail = &out[n / 2..];
            (2.0 * tail.iter().map(|v| v * v).sum::<f64>() / tail.len() as f64).sqrt() / 0.001
        };
        let tilt = |values| 20.0 * (gain(values, 10_000.0) / gain(values, 500.0)).log10();
        let plain = StageValues::ECC83_PREAMP;
        let capped = StageValues {
            c_plate: 1e-9,
            ..plain
        };
        assert!(tilt(plain).abs() < 1.0, "without: {}", tilt(plain));
        // 1 nF across 100k (in parallel with the plate resistance): a corner near 2–3 kHz.
        assert!(tilt(capped) < -8.0, "with: {}", tilt(capped));
    }

    /// A divider with a capacitor over its series resistor (the SLO's 2.2M ∥ 120 pF over 330k,
    /// then 220k to the grid), against the same circuit solved by hand at each frequency.
    #[test]
    fn a_bypassed_divider_matches_the_analog_circuit() {
        let (r1, r2, rs, c1, c_in) = (2.2e6, 330e3, 220e3, 120e-12, 100e-12);
        let d = r2 / (r1 + r2);
        let values = StageValues {
            tube: Tube {
                c_gp: 0.0,
                c_gk: 0.0,
                ..Tube::ECC83
            },
            r_leak: r1 + r2,
            r_stopper: r1 * d + rs,
            divider: d,
            c_divider: c1,
            c_grid: c_in,
            ..StageValues::ECC83_PREAMP
        };
        let grid = |hz: f64| {
            let mut s = TriodeStage::new(values, SR);
            let w = TAU * hz / SR;
            let n = (SR * 0.2) as usize;
            let mut sum = 0.0;
            for i in 0..n {
                s.process(0.001 * (w * i as f64).sin());
                if i >= n / 2 {
                    sum += s.nodes().2.powi(2);
                }
            }
            (2.0 * sum / (n - n / 2) as f64).sqrt() / 0.001
        };
        // Admittances: y1 over the series resistor, y2 what the node feeds.
        let analog = |hz: f64| {
            let w = TAU * hz;
            let (a, b) = (1.0 / r1, w * c1);
            // 1 / (rs + 1 / jwC) = jwC / (1 + jwC rs)
            let x = w * c_in * rs;
            let y = w * c_in / (1.0 + x * x);
            let (g, h) = (a + 1.0 / r2 + y * x, b + y);
            a.hypot(b) / g.hypot(h) / 1f64.hypot(x)
        };
        for hz in [200.0, 1_000.0, 3_000.0, 8_000.0] {
            let error = 20.0 * (grid(hz) / analog(hz)).log10();
            assert!(error.abs() < 0.3, "{hz} Hz: {error} dB");
        }
    }

    #[test]
    fn plate_feedback_makes_a_unity_inverter() {
        // The 5150's V5A as its schematic has it, 1M in and 1M back (the grid leak in the divider).
        let v = StageValues {
            rk: 2.2e3,
            ck: 0.0,
            r_leak: 2e6,
            r_stopper: 500e3,
            divider: 0.5,
            r_feedback: 1e6,
            ..StageValues::ECC83_PREAMP
        };
        let gain = |v, level: f64| {
            let out = run_sine(&mut TriodeStage::new(v, SR), 1_000.0, level, 0.3);
            let (lo, hi) = peak_to_peak(&out[out.len() / 2..]);
            (hi - lo) / (2.0 * level)
        };
        assert!((0.8..1.0).contains(&gain(v, 0.1)), "{}", gain(v, 0.1));
        assert!((gain(v, 20.0) / gain(v, 0.1) - 1.0).abs() < 0.05);
        let open = StageValues {
            r_feedback: f64::INFINITY,
            ..v
        };
        assert!(gain(open, 0.1) > 10.0 * gain(v, 0.1));
        // The resistor carries no DC: the bias point stays.
        let op = |v| TriodeStage::new(v, SR).operating_point().plate;
        assert_eq!(op(v), op(open));
    }

    #[test]
    fn operating_point_is_plausible() {
        let op = stage().operating_point();
        // A 12AX7 with 100k / 1.5k at 250 V idles near 1.5 V on the cathode and 150 V on the plate.
        assert!((1.0..2.0).contains(&op.cathode), "{op:?}");
        assert!((130.0..190.0).contains(&op.plate), "{op:?}");
        assert!(op.grid.abs() < 1e-3, "{op:?}");
    }

    #[test]
    fn output_impedance_matches_the_published_value() {
        // Ampbooks' calculator gives 38k for a 12AX7 with 100k and a bypassed cathode.
        let bypassed = stage().output_impedance();
        assert!((30e3..42e3).contains(&bypassed), "{bypassed}");
        // Unbypassed, the cathode resistor's feedback raises it towards the plate resistor.
        let unbypassed = TriodeStage::new(
            StageValues {
                ck: 0.0,
                ..StageValues::ECC83_PREAMP
            },
            SR,
        )
        .output_impedance();
        assert!(
            unbypassed > bypassed * 1.5 && unbypassed < 100e3,
            "{unbypassed}"
        );
    }

    #[test]
    fn source_impedance_flattens_the_grid_swing() {
        // Driven hard, a stage behind more resistance lets less of the positive swing reach the
        // grid: grid current drops it across the source.
        let peak_grid = |source: f64| {
            let mut s = stage();
            s.set_source_impedance(source);
            let mut peak = f64::MIN;
            for i in 0..(SR as usize / 10) {
                s.process(20.0 * (std::f64::consts::TAU * 220.0 * i as f64 / SR).sin());
                peak = peak.max(s.g - s.k);
            }
            peak
        };
        assert!(
            peak_grid(200e3) < peak_grid(0.0),
            "{} {}",
            peak_grid(200e3),
            peak_grid(0.0)
        );
    }

    #[test]
    fn silence_stays_at_the_operating_point() {
        let mut s = stage();
        for _ in 0..10_000 {
            let out = s.process(0.0);
            assert!(out.abs() < 1e-6, "{out}");
        }
    }

    fn run_sine(s: &mut TriodeStage, freq: f64, amp: f64, secs: f64) -> Vec<f64> {
        let n = (secs * SR) as usize;
        (0..n)
            .map(|i| s.process(amp * (TAU * freq * i as f64 / SR).sin()))
            .collect()
    }

    fn peak_to_peak(x: &[f64]) -> (f64, f64) {
        x.iter()
            .fold((f64::MAX, f64::MIN), |(lo, hi), &v| (lo.min(v), hi.max(v)))
    }

    #[test]
    fn small_signal_gain_and_inversion() {
        let mut s = stage();
        let out = run_sine(&mut s, 1_000.0, 0.01, 0.2);
        let tail = &out[out.len() / 2..];
        let (lo, hi) = peak_to_peak(tail);
        let gain = (hi - lo) / 0.02;
        // Bypassed 12AX7 into 100k (no load): mu · Ra / (Ra + rp) ≈ 60–70.
        assert!((55.0..75.0).contains(&gain), "gain {gain}");
        // Inverting: input positive peak at a quarter period gives a negative output.
        let quarter = out.len() - (SR / 1_000.0) as usize * 3 / 4;
        assert!(out[quarter] < 0.0);
    }

    /// Amplitude of `freq` in `x` (Goertzel, Hann window).
    fn level(x: &[f64], freq: f64) -> f64 {
        let n = x.len() as f64;
        let c = 2.0 * (TAU * freq / SR).cos();
        let (mut s1, mut s2) = (0.0, 0.0);
        for (i, &v) in x.iter().enumerate() {
            let w = 0.5 - 0.5 * (TAU * i as f64 / n).cos();
            let s0 = v * w + c * s1 - s2;
            s2 = s1;
            s1 = s0;
        }
        (s1 * s1 + s2 * s2 - c * s1 * s2).sqrt() * 4.0 / n
    }

    #[test]
    fn large_signal_clips_within_the_supply_with_even_harmonics() {
        let op = stage().operating_point();
        for amp in [0.5, 2.0, 8.0] {
            let mut s = stage();
            let out = run_sine(&mut s, 200.0, amp, 0.3);
            let tail = &out[out.len() / 2..];
            let (lo, hi) = peak_to_peak(tail);
            // The plate cannot rise above B+ (cutoff) nor fall below 0 V.
            assert!(
                hi <= StageValues::ECC83_PREAMP.b_plus - op.plate + 1e-6,
                "{amp}: {hi}"
            );
            assert!(lo > -op.plate, "{amp}: {lo}");
            // A triode is asymmetric: the second harmonic is clearly there.
            let h1 = level(tail, 200.0);
            let h2 = level(tail, 400.0);
            assert!(h2 / h1 > 0.01, "{amp}: H2/H1 = {}", h2 / h1);
        }
    }

    /// Reference values from `spice/triode_stage.cir` (ngspice 42, same circuit and models).
    #[test]
    fn matches_ngspice() {
        let op = stage().operating_point();
        assert!((op.plate - 170.1017).abs() < 1e-3, "{op:?}");
        assert!((op.cathode - 1.198474).abs() < 1e-5, "{op:?}");

        // (input amplitude, frequency, plate max, plate min) between 150 and 200 ms.
        let cases = [
            (0.01f64, 1_000.0f64, 170.7040f64, 169.4983f64),
            (2.0, 200.0, 249.1174, 93.61662),
            (8.0, 200.0, 250.0017, 83.20815),
        ];
        for (amp, freq, max, min) in cases {
            let mut s = stage();
            let out = run_sine(&mut s, freq, amp, 0.2);
            let window = &out[(0.15 * SR) as usize..];
            let (lo, hi) = peak_to_peak(window);
            let (lo, hi) = (lo + op.plate, hi + op.plate);
            let tol = 0.002 * (max - min).max(1.0);
            assert!((hi - max).abs() < tol, "{amp} V: max {hi} vs {max}");
            assert!((lo - min).abs() < tol, "{amp} V: min {lo} vs {min}");
        }
    }

    #[test]
    fn grid_current_shifts_the_bias_then_recovers() {
        // A loud burst charges Cin through the grid stopper: right after it, a small signal
        // comes out quieter than before, and recovers as Cin discharges through the grid leak.
        let mut s = stage();
        let probe_gain = |s: &mut TriodeStage| {
            let out = run_sine(s, 1_000.0, 0.02, 0.003);
            let (lo, hi) = peak_to_peak(&out);
            (hi - lo) / 0.04
        };
        run_sine(&mut s, 1_000.0, 0.02, 0.1);
        let before = probe_gain(&mut s);
        run_sine(&mut s, 200.0, 8.0, 0.05);
        let just_after = probe_gain(&mut s);
        run_sine(&mut s, 1_000.0, 0.0, 0.25);
        let later = probe_gain(&mut s);
        assert!(
            just_after < before * 0.8,
            "before {before}, just after {just_after}"
        );
        assert!(later > before * 0.9, "before {before}, later {later}");
    }
}
