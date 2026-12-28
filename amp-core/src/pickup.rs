//! The guitar's pickup loaded by an amp's low-sensitivity input. A DI is recorded into about 1M,
//! as a high input would load the guitar; a low input's divider is far less, and a pickup is a
//! coil with its cable's capacitance: the load flattens its resonance.
//!
//! What we have is the voltage into 1M, so the filter is the ratio of the two responses.

/// An average of a single coil and a humbucker, with 3 m of cable. shortcut: the real guitar's
/// resonance is elsewhere (3 to 4.3 kHz), which moves the dip and not its depth; let the player
/// choose the pickup if that is not enough.
const HENRY: f64 = 3.25;
const COIL_OHMS: f64 = 7e3;
const FARAD: f64 = 630e-12;
/// Volume and tone pots in parallel: 250k each on single coils, 500k on humbuckers.
const POTS_OHMS: f64 = 175e3;
const DI_OHMS: f64 = 1e6;

#[derive(Debug, Clone, Default)]
pub(crate) struct PickupLoad {
    b: [f64; 3],
    a: [f64; 2],
    s: [f64; 2],
}

impl PickupLoad {
    /// Load the pickup with `ohms` instead of a DI's 1M.
    pub(crate) fn set(&mut self, ohms: f64, sample_rate: f64) {
        // 1 / response = 1 + (R + sL)(sC + G), G the pots' and the input's conductance.
        let inverse = |ohms: f64| {
            let g = 1.0 / POTS_OHMS + 1.0 / ohms;
            [
                1.0 + COIL_OHMS * g,
                COIL_OHMS * FARAD + HENRY * g,
                HENRY * FARAD,
            ]
        };
        // Bilinear, exact at the resonance.
        let w = 1.0 / (HENRY * FARAD).sqrt();
        let k = w / (w / (2.0 * sample_rate)).tan();
        let digital = |[c0, c1, c2]: [f64; 3]| {
            let (c1, c2) = (c1 * k, c2 * k * k);
            [c0 + c1 + c2, 2.0 * (c0 - c2), c0 - c1 + c2]
        };
        let (b, a) = (digital(inverse(DI_OHMS)), digital(inverse(ohms)));
        self.b = b.map(|v| v / a[0]);
        self.a = [a[1] / a[0], a[2] / a[0]];
    }

    pub(crate) fn reset(&mut self) {
        self.s = [0.0; 2];
    }

    #[inline]
    pub(crate) fn process(&mut self, x: f64) -> f64 {
        let y = self.b[0] * x + self.s[0];
        self.s[0] = self.b[1] * x - self.a[0] * y + self.s[1];
        self.s[1] = self.b[2] * x - self.a[1] * y;
        y
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Against the circuit solved with complex numbers (numpy), 68k + 68k and 22k + 22k. The
    /// bilinear's warp above the resonance reaches 0.55 dB, at 44.1 kHz.
    #[test]
    fn matches_the_circuit_at_every_rate() {
        for (ohms, expected) in [EXPECTED_136K, EXPECTED_44K] {
            for sr in [44_100.0, 48_000.0, 96_000.0, 192_000.0] {
                for (hz, db) in expected {
                    let mut f = PickupLoad::default();
                    f.set(ohms, sr);
                    let n = sr as usize / 2;
                    let (mut re, mut im) = (0.0, 0.0);
                    for i in 0..n {
                        let t = std::f64::consts::TAU * hz * i as f64 / sr;
                        let y = f.process(t.sin());
                        if i >= n / 2 {
                            re += y * t.sin();
                            im += y * t.cos();
                        }
                    }
                    let got = 20.0 * (re.hypot(im) * 4.0 / n as f64).log10();
                    assert!(
                        (got - db).abs() < 0.6,
                        "{ohms} {sr} {hz} Hz: {got} dB, not {db}"
                    );
                }
            }
        }
    }

    const EXPECTED_136K: (f64, [(f64, f64); 6]) = (
        136_000.0,
        [
            (100.0, -0.36),
            (1000.0, -0.62),
            (2000.0, -1.71),
            (3500.0, -5.04),
            (5000.0, -2.70),
            (8000.0, -0.73),
        ],
    );

    const EXPECTED_44K: (f64, [(f64, f64); 6]) = (
        44_000.0,
        [
            (100.0, -1.19),
            (1000.0, -2.27),
            (2000.0, -5.51),
            (3500.0, -11.34),
            (5000.0, -7.86),
            (8000.0, -3.23),
        ],
    );
}
