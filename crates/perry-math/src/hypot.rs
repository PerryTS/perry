//! `Math.hypot` as V8 computes it (`src/builtins/math.tq`, `MathHypot` and
//! `FastMathHypot`): up to three arguments are normalised by the largest and
//! summed directly (three with one compensation term); more go through a
//! Kahan sum. The arguments are already numbers (ToNumber is the caller's).
//! Torque emits plain machine operations, so nothing here is fused.

#[inline(always)]
fn fabs(x: f64) -> f64 {
    f64::from_bits(x.to_bits() & 0x7FFF_FFFF_FFFF_FFFF)
}

/// `Float64Max`: NaN if either is NaN.
#[inline(always)]
fn float64_max(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else if a > b {
        a
    } else {
        b
    }
}

/// `Math.hypot(a, b)`.
pub fn hypot2(a: f64, b: f64) -> f64 {
    let a = fabs(a);
    let b = fabs(b);
    if a == f64::INFINITY || b == f64::INFINITY {
        return f64::INFINITY;
    }
    let max = float64_max(a, b);
    if max.is_nan() {
        return f64::NAN;
    }
    if max == 0.0 {
        return 0.0;
    }
    ((a / max) * (a / max) + (b / max) * (b / max)).sqrt() * max
}

/// `Math.hypot(a, b, c)`.
pub fn hypot3(a: f64, b: f64, c: f64) -> f64 {
    let a = fabs(a);
    let b = fabs(b);
    let c = fabs(c);
    if a == f64::INFINITY || b == f64::INFINITY || c == f64::INFINITY {
        return f64::INFINITY;
    }
    let max = float64_max(float64_max(a, b), c);
    if max.is_nan() {
        return f64::NAN;
    }
    if max == 0.0 {
        return 0.0;
    }
    let power_a = (a / max) * (a / max);
    let power_b = (b / max) * (b / max);
    let compensation = (power_a + power_b) - power_a - power_b;
    let power_c = (c / max) * (c / max) - compensation;
    (power_a + power_b + power_c).sqrt() * max
}

/// `Math.hypot(...values)` over any number of arguments.
pub fn hypot_n(values: &[f64]) -> f64 {
    match *values {
        [] => 0.0,
        [a] => fabs(a),
        [a, b] => hypot2(a, b),
        [a, b, c] => hypot3(a, b, c),
        _ => {
            let mut one_arg_is_nan = false;
            let mut max: f64 = 0.0;
            for &value in values {
                if value.is_nan() {
                    one_arg_is_nan = true;
                } else {
                    let abs_value = fabs(value);
                    if abs_value > max {
                        max = abs_value;
                    }
                }
            }
            if max == f64::INFINITY {
                return f64::INFINITY;
            } else if one_arg_is_nan {
                return f64::NAN;
            } else if max == 0.0 {
                return 0.0;
            }
            // Kahan summation to avoid rounding errors.
            // Normalize the numbers to the largest one to avoid overflow.
            let mut sum: f64 = 0.0;
            let mut compensation: f64 = 0.0;
            for &value in values {
                let n = fabs(value) / max;
                let summand = n * n - compensation;
                let preliminary = sum + summand;
                compensation = (preliminary - sum) - summand;
                sum = preliminary;
            }
            sum.sqrt() * max
        }
    }
}
