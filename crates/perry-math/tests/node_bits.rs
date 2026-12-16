//! perry-math against Node 26 bit for bit, on fixed inputs (edges, every
//! branch's ranges, the argument-reduction paths). The fixtures are Node's
//! own output (`gen_fixture.js` in the lane notes): x86-64 Linux Node 26.8.1
//! and arm64 macOS Node 26.5.1, which differ where V8's arm64 build fuses a
//! multiply-add. `pow` lines are checked on x86-64 glibc Linux with FMA, where
//! perry's `pow` is the one that Node calls (glibc's FMA build). Elsewhere
//! perry keeps the platform `pow`, as today; arm64 macOS Node does not always
//! give Apple's `pow` (`pow(MAX_VALUE, 0.5)`), so those lines are not checked.

fn bits(s: &str) -> f64 {
    if s == "nan" {
        return f64::NAN;
    }
    f64::from_bits(u64::from_str_radix(s, 16).expect("hex"))
}

fn pow_comparable() -> bool {
    #[cfg(all(target_arch = "x86_64", target_os = "linux", target_env = "gnu"))]
    {
        std::is_x86_feature_detected!("fma") && std::is_x86_feature_detected!("avx2")
    }
    #[cfg(not(all(target_arch = "x86_64", target_os = "linux", target_env = "gnu")))]
    {
        false
    }
}

#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
#[test]
fn math_matches_node_bit_for_bit() {
    let text = if cfg!(target_arch = "aarch64") {
        include_str!("node_bits_aarch64.txt")
    } else {
        include_str!("node_bits_x86_64.txt")
    };
    let check_pow = pow_comparable();
    let mut checked = 0usize;
    let mut failures = Vec::new();
    for line in text.lines() {
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        let parts: Vec<&str> = line.split(' ').collect();
        let name = parts[0];
        let want = parts[parts.len() - 1];
        let args: Vec<f64> = parts[1..parts.len() - 1].iter().map(|s| bits(s)).collect();
        let got = match (name, args.as_slice()) {
            ("acos", [x]) => perry_math::acos(*x),
            ("acosh", [x]) => perry_math::acosh(*x),
            ("asin", [x]) => perry_math::asin(*x),
            ("asinh", [x]) => perry_math::asinh(*x),
            ("atan", [x]) => perry_math::atan(*x),
            ("atanh", [x]) => perry_math::atanh(*x),
            ("cbrt", [x]) => perry_math::cbrt(*x),
            ("cos", [x]) => perry_math::cos(*x),
            ("cosh", [x]) => perry_math::cosh(*x),
            ("exp", [x]) => perry_math::exp(*x),
            ("expm1", [x]) => perry_math::expm1(*x),
            ("log", [x]) => perry_math::log(*x),
            ("log10", [x]) => perry_math::log10(*x),
            ("log1p", [x]) => perry_math::log1p(*x),
            ("log2", [x]) => perry_math::log2(*x),
            ("sin", [x]) => perry_math::sin(*x),
            ("sinh", [x]) => perry_math::sinh(*x),
            ("tan", [x]) => perry_math::tan(*x),
            ("tanh", [x]) => perry_math::tanh(*x),
            ("atan2", [y, x]) => perry_math::atan2(*y, *x),
            ("pow", [x, y]) => {
                if !check_pow {
                    continue;
                }
                perry_math::js_pow(*x, *y)
            }
            ("hypot", values) => perry_math::hypot_n(values),
            _ => panic!("bad fixture line: {line}"),
        };
        checked += 1;
        let ok = if want == "nan" {
            got.is_nan()
        } else {
            got.to_bits() == bits(want).to_bits()
        };
        if !ok {
            failures.push(format!("{line} -> got {:016x} ({got:e})", got.to_bits()));
        }
    }
    assert!(checked > 3000, "fixture too small: {checked}");
    assert!(
        failures.is_empty(),
        "{} of {checked} differ from Node:\n{}",
        failures.len(),
        failures[..failures.len().min(40)].join("\n")
    );
}

/// `Math.hypot` with three or more arguments is V8's compensated sum, not
/// pairwise `hypot` (the inputs where the two differ are in the fixture);
/// these pin the special cases.
#[test]
fn hypot_special_cases() {
    use perry_math::{hypot_n, hypot2, hypot3};
    assert_eq!(hypot_n(&[]).to_bits(), 0f64.to_bits());
    assert_eq!(hypot_n(&[-0.0]).to_bits(), 0f64.to_bits());
    assert!(hypot_n(&[f64::NAN]).is_nan());
    assert_eq!(hypot2(f64::NAN, f64::NEG_INFINITY), f64::INFINITY);
    assert_eq!(hypot3(1.0, f64::NAN, f64::INFINITY), f64::INFINITY);
    assert!(hypot3(1.0, f64::NAN, 2.0).is_nan());
    assert_eq!(hypot_n(&[f64::NAN, 1.0, 2.0, f64::INFINITY]), f64::INFINITY);
    assert!(hypot_n(&[f64::NAN, 1.0, 2.0, 3.0]).is_nan());
    assert_eq!(hypot_n(&[-0.0, 0.0, -0.0, 0.0]).to_bits(), 0f64.to_bits());
    assert_eq!(hypot2(3.0, 4.0), 5.0);
}

/// ECMAScript `**` / `Math.pow` cases that differ from IEEE `pow`.
#[test]
fn js_pow_ecmascript_cases() {
    use perry_math::js_pow;
    assert!(js_pow(1.0, f64::NAN).is_nan());
    assert!(js_pow(1.0, f64::INFINITY).is_nan());
    assert!(js_pow(-1.0, f64::NEG_INFINITY).is_nan());
    assert_eq!(js_pow(f64::NAN, 0.0), 1.0);
    assert_eq!(js_pow(f64::NAN, -0.0), 1.0);
    assert_eq!(js_pow(-0.0, -3.0), f64::NEG_INFINITY);
    assert_eq!(js_pow(-0.0, 3.0).to_bits(), (-0.0f64).to_bits());
    assert_eq!(js_pow(-8.0, 1.0 / 3.0).is_nan(), true);
    assert_eq!(js_pow(2.0, 10.0), 1024.0);
}

/// No NaN this crate returns may be signalling: quieting one gives a perry
/// NaN-box tag (`0x7FFC...`).
#[test]
fn nan_results_are_quiet() {
    let quiet = |x: f64| x.is_nan() && (x.to_bits() & 0x0008_0000_0000_0000) != 0;
    assert!(quiet(perry_math::acos(2.0)));
    assert!(quiet(perry_math::asin(-2.0)));
    assert!(quiet(perry_math::acosh(0.5)));
    assert!(quiet(perry_math::atanh(1.5)));
    assert!(quiet(perry_math::log(-1.0)));
    assert!(quiet(perry_math::log2(-1.0)));
    assert!(quiet(perry_math::log10(-1.0)));
    assert!(quiet(perry_math::log1p(-2.0)));
    assert!(quiet(perry_math::sin(f64::INFINITY)));
    assert!(quiet(perry_math::js_pow(-2.0, 0.5)));
}
