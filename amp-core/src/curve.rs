//! `ln(softplus(z))` and its slope from a table, for the tube models' space-charge law.
//!
//! Koren's current is `c · (v · softplus(z))^ex`. Written as `c · exp(ex · (ln v + L(z)))` with
//! `L = ln ∘ softplus`, it costs a table lookup, one logarithm and one exponential instead of two
//! exponentials' worth of `exp`, `log1p` and `pow`: the tubes are most of the amp's CPU time.
//! The table holds `L` and its slope and is read with cubic Hermite interpolation: the error,
//! about 1e-8, is a relative error of the tube's current far below audibility (the test holds it).

use std::sync::LazyLock;

/// Outside ±`Z_MAX` the asymptotes, `z` below and `ln z` above, are exact to double precision.
const Z_MAX: f64 = 40.0;
const STEPS_PER_UNIT: f64 = 16.0;
const N: usize = (2.0 * Z_MAX * STEPS_PER_UNIT) as usize + 1;

/// `L` and its slope at each node. Built by the first tube solved, which is always in a
/// constructor (every stage solves its rest point there), so never on the audio thread.
static TABLE: LazyLock<[[f64; 2]; N]> =
    LazyLock::new(|| std::array::from_fn(|i| exact(i as f64 / STEPS_PER_UNIT - Z_MAX)));

fn exact(z: f64) -> [f64; 2] {
    let softplus = z.max(0.0) + (-z.abs()).exp().ln_1p();
    [softplus.ln(), 1.0 / ((1.0 + (-z).exp()) * softplus)]
}

/// `ln(softplus(z))` and its derivative.
#[inline]
pub(crate) fn ln_softplus(z: f64) -> (f64, f64) {
    if z <= -Z_MAX {
        return (z, 1.0);
    }
    if z >= Z_MAX {
        return (z.ln(), 1.0 / z);
    }
    let t = (z + Z_MAX) * STEPS_PER_UNIT;
    let i = (t as usize).min(N - 2);
    let u = t - i as f64;
    let ([y0, d0], [y1, d1]) = (TABLE[i], TABLE[i + 1]);
    // The cubic through both nodes' values and slopes, and its derivative.
    let (d0, d1) = (d0 / STEPS_PER_UNIT, d1 / STEPS_PER_UNIT);
    let c3 = d0 + d1 - 2.0 * (y1 - y0);
    let c2 = y1 - y0 - d0 - c3;
    (
        y0 + u * (d0 + u * (c2 + u * c3)),
        (d0 + u * (2.0 * c2 + 3.0 * u * c3)) * STEPS_PER_UNIT,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_the_exact_function() {
        for i in -5_000..5_000 {
            let z = i as f64 * 0.0137;
            let (l, slope) = ln_softplus(z);
            let [want, want_slope] = exact(z);
            assert!((l - want).abs() < 2e-8, "L({z}): {l} vs {want}");
            assert!(
                (slope / want_slope - 1.0).abs() < 2e-5,
                "slope at {z}: {slope} vs {want_slope}"
            );
        }
    }
}
