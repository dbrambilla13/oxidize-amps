//! The power amp's feedback network: what the Presence and Resonance knobs turn.
//!
//! ```text
//!              ┌── R (lows) ──┐
//!  output ─Rs──┤              ├──┬──── N, under the phase inverter's tail
//!              └── C (lows) ──┘  │
//!                                ├── Rg ───────── gnd
//!                                └── C ── R ───── gnd   (Presence)
//! ```
//!
//! Two capacitors, solved as a circuit with trapezoidal companions, so the two knobs move
//! frequencies and amounts together, as on the original. The phase inverter's own current runs
//! through N too: the inverter's table has a resistor there, and what the capacitors change of
//! it is added here.

use crate::Taper;

/// Where the Presence knob is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Presence {
    /// The amp has none.
    None,
    /// `c` and the pot (as a rheostat, full at 0) in series from N to ground.
    Shunt { c: f64, pot: (f64, Taper) },
    /// The older way: the pot is Rg itself, and `c` takes its wiper to ground.
    Tail { c: f64, taper: Taper },
    /// The pot (as a rheostat, full at 10) in series with Rs; `c` and `r` shunt N whatever it does.
    Series { pot: (f64, Taper), c: f64, r: f64 },
}

/// The resistor and the capacitor across it that keep the lows' feedback out.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Lows {
    pub c: f64,
    /// Infinite for a capacitor alone.
    pub r: f64,
    /// `r` is a pot (as a rheostat, full at 10): Resonance, Depth, Thump, Excursion. `None`: it is fixed.
    pub knob: Option<Taper>,
}

/// Component values, in ohms and farads.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FeedbackValues {
    pub r_series: f64,
    pub r_ground: f64,
    pub lows: Option<Lows>,
    pub presence: Presence,
    /// The original's own feedback, in dB, where [`crate::PowerValues::feedback_db`] is fitted far above
    /// it: the knobs then lift the output by as much as in the original's loop. `None`: the same.
    pub original_db: Option<f64>,
}

impl FeedbackValues {
    /// Whether the amp has a knob for the lows' feedback.
    pub fn has_resonance(&self) -> bool {
        self.lows.is_some_and(|l| l.knob.is_some())
    }

    /// Marshall 1959 and 2203 (drawings of 1988): 100k from the 4 ohm tap, 22k linear.
    pub const MARSHALL: Self = Self {
        r_series: 100e3,
        r_ground: 4.7e3,
        lows: None,
        presence: Presence::Shunt {
            c: 100e-9,
            pot: (22e3, Taper::Linear),
        },
        original_db: None,
    };

    /// Fender Twin Reverb AB763: 820 ohms into 100, and no Presence.
    pub const AB763: Self = Self {
        r_series: 820.0,
        r_ground: 100.0,
        presence: Presence::None,
        ..Self::MARSHALL
    };

    /// Trainwreck Express, from builders' drawings (none is official): the older Marshall Presence, a
    /// 5k linear pot under the tail. The feedback resistor, 100k, is assumed.
    pub const EXPRESS: Self = Self {
        r_ground: 5e3,
        presence: Presence::Tail {
            c: 100e-9,
            taper: Taper::Linear,
        },
        ..Self::MARSHALL
    };

    /// Peavey 5150 (1992): Resonance is VR8, 1M "5%A"; Presence VR9, 10k audio behind 0.1 and 0.033 µF.
    pub const PEAVEY: Self = Self {
        r_series: 39e3,
        lows: Some(Lows {
            c: 6.8e-9,
            r: 1e6,
            knob: Some(Taper::Audio(0.05)),
        }),
        presence: Presence::Shunt {
            c: 133e-9,
            pot: (10e3, Taper::Log),
        },
        ..Self::MARSHALL
    };

    /// Soldano SLO-100 (drawing of March 1996), with the Depth of the later ones: 4.7 nF across a 1M
    /// audio pot. The loop closes 7 dB below the open one (ampbooks.com, "SLO feedback").
    pub const SOLDANO: Self = Self {
        r_series: 39e3,
        lows: Some(Lows {
            c: 4.7e-9,
            r: 1e6,
            knob: Some(Taper::Log),
        }),
        presence: Presence::Shunt {
            c: 100e-9,
            pot: (25e3, Taper::Linear),
        },
        original_db: Some(7.0),
        ..Self::MARSHALL
    };

    /// Friedman Small Box: no public drawing. The SLO's Depth for Thump, as forum posts have it, and the
    /// 2203's Presence, the amp it comes from.
    pub const SMALL_BOX: Self = Self {
        presence: Self::MARSHALL.presence,
        ..Self::SOLDANO
    };

    /// Mesa/Boogie Mark IIC+: 250k Presence, 3.3k, then 56k with a capacitor across it; under N 3.3k with
    /// 47 nF across it and 1.5k. That is the same impedance as 4.8k with 2.18k and 22.2 nF beside it.
    /// The capacitor across the 56k cannot be read on the drawing: the Mark III's 5 nF. The pot's
    /// taper is assumed.
    pub const MARK_II: Self = Self {
        r_series: 3.3e3,
        r_ground: 4.8e3,
        lows: Some(Lows {
            c: 5e-9,
            r: 56e3,
            knob: None,
        }),
        presence: Presence::Series {
            pot: (250e3, Taper::Log),
            c: 22.2e-9,
            r: 2.18e3,
        },
        original_db: None,
    };

    /// Mesa/Boogie Dual Rectifier Rev F (RF-1F, 1993): 0.1 µF and 47k. The knob is the orange channel's.
    pub const RECTIFIER: Self = Self {
        r_series: 47e3,
        lows: Some(Lows {
            c: 100e-9,
            r: f64::INFINITY,
            knob: None,
        }),
        presence: Presence::Shunt {
            c: 100e-9,
            pot: (25e3, Taper::Linear),
        },
        ..Self::MARSHALL
    };

    /// Bogner Ecstasy (hand-traced): Excursion is 470 pF with nothing across it but a short (Tight), 220k and
    /// 1M (Medium) or the 1M alone (Loose); the curve puts 180k in the middle. The Presence's taper is assumed.
    pub const ECSTASY: Self = Self {
        r_ground: 4.75e3,
        lows: Some(Lows {
            c: 470e-12,
            r: 1e6,
            knob: Some(Taper::Curve(20.7)),
        }),
        presence: Presence::Shunt {
            c: 100e-9,
            pot: (25e3, Taper::Linear),
        },
        ..Self::MARSHALL
    };

    /// The JVM's Resonance at the setting that fits the recordings (unknown on the panel): half the
    /// feedback below 150 Hz.
    pub const JVM: Self = Self {
        lows: Some(Lows {
            c: 21e-9,
            r: 105e3,
            knob: None,
        }),
        ..Self::MARSHALL
    };
}

/// A trapezoidal capacitor: current = `g` · voltage − `j`.
#[derive(Debug, Clone, Copy)]
struct Capacitor {
    g: f64,
    j: f64,
}

impl Capacitor {
    fn new(farads: f64, sample_rate: f64) -> Self {
        Self {
            g: 2.0 * farads * sample_rate,
            j: 0.0,
        }
    }

    #[inline]
    fn update(&mut self, voltage: f64) {
        self.j = 2.0 * self.g * voltage - self.j;
    }
}

/// The network running sample by sample. Real-time safe.
#[derive(Debug, Clone)]
pub(crate) struct FeedbackNetwork {
    v: FeedbackValues,
    presence: f64,
    resonance: f64,
    lows: Capacitor,
    shunt: Capacitor,
    /// Resistance of the lows' pair within a sample (0 without one, or with its pot at 0).
    lows_z: f64,
    /// Conductance from the output into N.
    series_g: f64,
    /// Conductance of the Presence branch, and the part of N's voltage its pot hands it.
    shunt_g: f64,
    tap: f64,
    /// One over all the conductances that meet at N.
    node_r: f64,
    /// What the output is worth before Rs, and what of it skips the network
    /// ([`FeedbackValues::original_db`]).
    source: f64,
    flat: f64,
    /// How much of the feedback is in ([`crate::PowerAmp::set_feedback`]).
    amount: f64,
    /// The resistor the inverter's table has at N, and the current out of the tail, from its rest.
    r_return: f64,
    tail: f64,
}

impl FeedbackNetwork {
    /// `feedback_db`: the loop's own feedback, with nothing taken away; `beta` is the part of the output
    /// that N gets then. `r_return` as in [`crate::InverterValues`].
    pub fn new(
        v: FeedbackValues,
        feedback_db: f64,
        beta: f64,
        r_return: f64,
        sample_rate: f64,
    ) -> Self {
        let gain = |db: f64| 10f64.powf(db / 20.0);
        // A network that lets the part n through lifts the closed loop by (1 + T) / (1 + T·n). To lift
        // it with our T by as much as with the original's, n becomes (1 - mix) + mix·n.
        let mix = v.original_db.map_or(1.0, |db| {
            let (ours, original) = (gain(feedback_db), gain(db));
            ours * (original - 1.0) / (original * (ours - 1.0))
        });
        let c = match v.presence {
            Presence::None => 0.0,
            Presence::Shunt { c, .. } | Presence::Tail { c, .. } | Presence::Series { c, .. } => c,
        };
        let mut network = Self {
            v,
            presence: 0.0,
            resonance: 0.0,
            lows: Capacitor::new(v.lows.map_or(0.0, |l| l.c), sample_rate),
            shunt: Capacitor::new(c, sample_rate),
            lows_z: 0.0,
            series_g: 0.0,
            shunt_g: 0.0,
            tap: 1.0,
            node_r: 0.0,
            source: mix * beta * (v.r_series + v.r_ground) / v.r_ground,
            flat: (1.0 - mix) * beta,
            amount: 1.0,
            r_return,
            tail: 0.0,
        };
        network.tune();
        network
    }

    #[inline]
    pub fn set_presence(&mut self, knob: f64) {
        if knob != self.presence {
            self.presence = knob;
            self.tune();
        }
    }

    #[inline]
    pub fn set_resonance(&mut self, knob: f64) {
        if knob != self.resonance {
            self.resonance = knob;
            self.tune();
        }
    }

    /// 0 lifts Rs, 2 is another one beside it.
    #[inline]
    pub fn set_amount(&mut self, amount: f64) {
        if amount != self.amount {
            self.amount = amount;
            self.tune();
        }
    }

    pub fn reset(&mut self) {
        self.lows.j = 0.0;
        self.shunt.j = 0.0;
        self.tail = 0.0;
    }

    fn tune(&mut self) {
        let r = self.v.lows.map_or(0.0, |l| {
            l.r * l.knob.map_or(1.0, |taper| taper.fraction(self.resonance))
        });
        self.lows_z = if r > 0.0 {
            1.0 / (1.0 / r + self.lows.g)
        } else {
            // Shorted: the capacitor is empty.
            self.lows.j = 0.0;
            0.0
        };
        let knob = self.presence;
        let (mut series, mut shunt) = (self.v.r_series, 0.0);
        self.tap = 1.0;
        match self.v.presence {
            Presence::None => self.tap = 0.0,
            Presence::Shunt { pot, .. } => shunt = pot.0 * (1.0 - pot.1.fraction(knob)),
            Presence::Tail { taper, .. } => {
                // What the wiper sees with N held, and what it reads.
                self.tap = taper.fraction(knob);
                shunt = self.v.r_ground * self.tap * (1.0 - self.tap);
            }
            Presence::Series { pot, r, .. } => {
                series += pot.0 * pot.1.fraction(knob);
                shunt = r;
            }
        }
        // Infinite with the feedback out.
        self.series_g = 1.0 / (series / self.amount + self.lows_z);
        self.shunt_g = if self.shunt.g > 0.0 {
            1.0 / (shunt + 1.0 / self.shunt.g)
        } else {
            0.0
        };
        self.node_r =
            1.0 / (self.series_g + 1.0 / self.v.r_ground + self.tap * self.tap * self.shunt_g);
    }

    /// The voltage the Presence capacitor holds within a sample.
    #[inline]
    fn held(&self) -> f64 {
        if self.shunt.g > 0.0 {
            self.shunt.j / self.shunt.g
        } else {
            0.0
        }
    }

    /// N's voltage for no output: the capacitors' and the tail current's.
    #[inline]
    fn rest(&self) -> f64 {
        self.node_r
            * (self.tail + self.tap * self.shunt_g * self.held()
                - self.series_g * self.lows_z * self.lows.j)
    }

    /// This sample's feedback, in volts at the inverter's input, for an output `h`: `.0 · h + .1`.
    #[inline]
    pub fn linear(&self) -> (f64, f64) {
        (
            self.flat * self.amount + self.source * self.node_r * self.series_g,
            self.rest() - self.r_return * self.tail,
        )
    }

    /// Move the capacitors on to the solved output `h`. `tail`: the inverter's current for the next sample,
    /// late by one: it moves N by a sixth of the input at most.
    #[inline]
    pub fn update(&mut self, h: f64, tail: f64) {
        let e = self.source * h;
        let n = self.node_r * self.series_g * e + self.rest();
        if self.lows_z > 0.0 {
            let current = self.series_g * (e - n - self.lows_z * self.lows.j);
            self.lows.update(self.lows_z * (current + self.lows.j));
        }
        if self.shunt.g > 0.0 {
            let current = self.shunt_g * (self.tap * n - self.held());
            self.shunt.update((current + self.shunt.j) / self.shunt.g);
        }
        self.tail = tail;
    }
}

#[cfg(test)]
mod tests {
    use std::f64::consts::TAU;

    use super::*;

    const SR: f64 = 384_000.0;

    /// The drawn circuit at `hz`, as complex (re, im) pairs, from ohms and farads.
    fn analog(v: FeedbackValues, presence: f64, resonance: f64, hz: f64) -> f64 {
        type C = (f64, f64);
        let inv = |(a, b): C| (a / (a * a + b * b), -b / (a * a + b * b));
        let add = |a: C, b: C| (a.0 + b.0, a.1 + b.1);
        let par = |a: C, b: C| inv(add(inv(a), inv(b)));
        let cap = |c: f64| (1e-9, -1.0 / (TAU * hz * c));
        let mut series = (v.r_series, 0.0);
        if let Some(l) = v.lows {
            let r = l.r.min(1e12) * l.knob.map_or(1.0, |t| t.fraction(resonance));
            series = add(series, par((r + 1e-6, 0.0), cap(l.c)));
        }
        let ground = match v.presence {
            Presence::None => (v.r_ground, 0.0),
            Presence::Shunt { c, pot } => par(
                (v.r_ground, 0.0),
                add(cap(c), (pot.0 * (1.0 - pot.1.fraction(presence)), 0.0)),
            ),
            Presence::Tail { c, taper } => {
                let k = taper.fraction(presence);
                add(
                    (v.r_ground * (1.0 - k), 0.0),
                    par((v.r_ground * k + 1e-6, 0.0), cap(c)),
                )
            }
            // As drawn: 3.3k with 47 nF across it, and 1.5k.
            Presence::Series { pot, .. } => {
                series.0 += pot.0 * pot.1.fraction(presence);
                add((1.5e3, 0.0), par((3.3e3, 0.0), cap(47e-9)))
            }
        };
        let total = add(series, ground);
        ground.0.hypot(ground.1) / total.0.hypot(total.1) * (v.r_series + v.r_ground) / v.r_ground
    }

    const ALL: [FeedbackValues; 10] = [
        FeedbackValues::MARSHALL,
        FeedbackValues::AB763,
        FeedbackValues::EXPRESS,
        FeedbackValues::PEAVEY,
        FeedbackValues::SOLDANO,
        FeedbackValues::SMALL_BOX,
        FeedbackValues::MARK_II,
        FeedbackValues::RECTIFIER,
        FeedbackValues::ECSTASY,
        FeedbackValues::JVM,
    ];

    #[test]
    fn follows_the_drawn_circuit() {
        for v in ALL {
            // Our own feedback equal to the original's: the network as it is.
            let db = v.original_db.unwrap_or(10.0);
            for (presence, resonance) in [(0.0, 0.0), (0.5, 0.5), (1.0, 1.0), (0.9, 0.2)] {
                for hz in [40.0, 125.0, 500.0, 2_000.0, 8_000.0] {
                    let mut n = FeedbackNetwork::new(v, db, 1.0, 0.0, SR);
                    n.set_presence(presence);
                    n.set_resonance(resonance);
                    let (mut re, mut im) = (0.0, 0.0);
                    let (settle, cycles) = ((0.2 * SR) as usize, (0.2 * SR) as usize);
                    for i in 0..settle + cycles {
                        let w = TAU * hz * i as f64 / SR;
                        let (a, b) = n.linear();
                        let y = a * w.sin() + b;
                        n.update(w.sin(), 0.0);
                        if i >= settle {
                            re += y * w.sin();
                            im += y * w.cos();
                        }
                    }
                    let got = 2.0 / cycles as f64 * re.hypot(im);
                    let want = analog(v, presence, resonance, hz);
                    assert!(
                        (got - want).abs() < 0.005 * want + 1e-4,
                        "{v:?} {presence} {resonance} {hz} Hz: {got}, want {want}"
                    );
                }
            }
        }
    }

    #[test]
    fn moving_the_knobs_never_rings() {
        for v in ALL {
            let mut n = FeedbackNetwork::new(v, 10.0, 1.0, 0.0, 88_200.0);
            for i in 0..200_000 {
                let knob = 0.5 - 0.5 * (i as f64 * 1e-3).cos();
                n.set_presence(knob);
                n.set_resonance(1.0 - knob);
                let (a, b) = n.linear();
                let y = a + b;
                assert!((-0.5..3.0).contains(&y), "{v:?} {i}: {y}");
                n.update(1.0, 0.0);
            }
        }
    }
}
