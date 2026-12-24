//! Integer webs (`int_webs`): the dump's `# iweb` lines.

use super::*;
use crate::FactsConfig;

/// (web, representation) of every web member of `src`.
fn webs(src: &str) -> Vec<(String, String)> {
    let pf = facts_with(
        src,
        FactsConfig {
            diagnostics: true,
            int_costs: crate::IntCosts::X86_64,
            ..Default::default()
        },
    );
    let field = |l: &str, k: &str| {
        l.split_whitespace()
            .find_map(|w| w.strip_prefix(k))
            .unwrap_or_else(|| panic!("no {k} in {l}"))
            .to_string()
    };
    pf.rep_probe
        .iter()
        .filter(|l| l.starts_with("# iweb "))
        .map(|l| (field(l, "web="), field(l, "now=")))
        .collect()
}

const INT_ONLY: &str = "
    function f(t: Int32Array, n: number): number {
        let s = 0;
        for (let i = 0; i < n; i++) { const j = (i & 3) + 1; const k = j & 3; s = (s + t[k] + t[j & 1]) | 0; }
        return s;
    }
    console.log(f(new Int32Array([5, 6, 7, 8]), 9));";

const DOUBLE_ONLY: &str = "
    function f(n: number): number {
        let s = 0.5;
        for (let i = 0; i < n; i++) { const j = (i & 3) + 1; s = s / j + j * 0.25; }
        return s;
    }
    console.log(f(5));";

const MIXED: &str = "
    function f(t: Int32Array, d: number[], n: number): number {
        let acc = 0;
        for (let i = 0; i < n; i++) {
            const base = (i & 7) * 2; let inner = 0;
            for (let j = 0; j < 4; j++) { const k = base + j; inner += t[k & 3]; d[j] = k / 3; }
            const lo = Math.min(base, inner & 15); acc += lo > 2 ? base : inner;
        }
        return acc;
    }
    console.log(f(new Int32Array([1, 2, 3, 4]), [0, 0, 0, 0], 4));";

#[test]
fn a_web_is_never_split() {
    for src in [INT_ONLY, DOUBLE_ONLY, MIXED] {
        let ws = webs(src);
        assert!(!ws.is_empty(), "no web in {src}");
        for (web, rep) in &ws {
            let other = ws.iter().find(|(w, r)| w == web && r != rep);
            assert!(other.is_none(), "web {web} is split: {ws:?}");
        }
    }
}

#[test]
fn integer_uses_make_an_integer_web() {
    let ws = webs(INT_ONLY);
    assert!(ws.iter().any(|(_, rep)| rep == "i32"), "{ws:?}");
}

#[test]
fn double_uses_keep_a_double_web() {
    // `j` is only divided and scaled; the counter beside it has a bit use
    // and keeps its own, integer, web.
    let ws = webs(DOUBLE_ONLY);
    let doubles = ws.iter().filter(|(_, rep)| rep == "f64").count();
    assert_eq!(doubles, 1, "{ws:?}");
    assert!(ws.iter().any(|(_, rep)| rep == "i32"), "{ws:?}");
}

#[test]
fn the_costs_are_the_targets() {
    use crate::IntCosts;
    assert_eq!(
        IntCosts::of_triple("x86_64-unknown-linux-gnu"),
        IntCosts::X86_64
    );
    assert_eq!(
        IntCosts::of_triple("aarch64-unknown-linux-gnu"),
        IntCosts::Aarch64
    );
    assert_eq!(
        IntCosts::of_triple("arm64-apple-ios17.0"),
        IntCosts::AppleArm64
    );
    assert_eq!(
        IntCosts::of_triple("arm64_32-apple-watchos11.0"),
        IntCosts::AppleArm64
    );
    assert_eq!(
        IntCosts::of_triple("armv7-linux-androideabi"),
        IntCosts::Armv7
    );
    assert_eq!(IntCosts::of_triple("i686-pc-windows-msvc"), IntCosts::I686);
    assert_eq!(
        IntCosts::of_triple("wasm32-unknown-wasip2"),
        IntCosts::host()
    );
}

/// `hi` holds elements or `undefined`, so it is no member; the operations it
/// shares with the web of `lo` and `m` are integer ones all the same.
#[test]
fn a_bound_that_may_be_undefined_is_no_double_partner() {
    let search = |hi: &str| {
        format!(
            "function lower(a: Uint32Array, g: number, k: number): number {{
                let lo = 0, hi = {hi};
                while (lo < hi) {{
                    const m = (lo + hi) >>> 1;
                    if (a[g + 2 + m] < k) lo = m + 1; else hi = m;
                }}
                return lo;
            }}
            const a = new Uint32Array(64);
            let s = 0;
            for (let i = 0; i < 9; i++) s += lower(a, i, i + 1);
            console.log(s);"
        )
    };
    let reps = |hi: &str| -> Vec<String> { webs(&search(hi)).into_iter().map(|w| w.1).collect() };
    let element = reps("a[g + 1]");
    assert!(element.iter().any(|r| r == "i64"), "{element:?}");
    // A bound that may be a fraction stays a double partner.
    let fraction = reps("a[g + 1] / 2");
    assert!(!fraction.iter().any(|r| r == "i64"), "{fraction:?}");
}

/// `receiveAndExtend` of jpeg-js: a parameter that is passed on as a double
/// and used by two shifts. The double form pays ToInt32 at each shift (a
/// range test and a branch beside the convert), so the web stays integer.
#[test]
fn a_parameter_used_by_shifts_keeps_its_integer_form() {
    let src = "
        function recv(len: number): number { let n = 0; while (len > 0) { n = (n << 1) | 1; len--; } return n; }
        function rx(length: number): number {
            const n = recv(length);
            if (n >= 1 << (length - 1)) return n;
            return n + (-1 << length) + 1;
        }
        let s = 0;
        for (let k = 1; k < 9; k++) s += rx(k);
        console.log(s);";
    let pf = facts_with(
        src,
        FactsConfig {
            diagnostics: true,
            int_costs: crate::IntCosts::X86_64,
            ..Default::default()
        },
    );
    let field = |l: &str, k: &str| {
        l.split_whitespace()
            .find_map(|w| w.strip_prefix(k))
            .map(str::to_string)
    };
    let with = |kind: &str| -> Vec<String> {
        pf.rep_probe
            .iter()
            .filter(|l| l.starts_with("# iev ") && l.contains(&format!(" kind={kind} ")))
            .filter_map(|l| field(l, "web="))
            .collect()
    };
    let (params, bits) = (with("Param"), with("Bit"));
    let shifted: Vec<&String> = params.iter().filter(|w| bits.contains(w)).collect();
    assert!(
        !shifted.is_empty(),
        "no parameter web with a bit use: {:?}",
        pf.rep_probe
    );
    for web in shifted {
        let line = pf
            .rep_probe
            .iter()
            .find(|l| l.starts_with("# iweb ") && field(l, "web=").as_ref() == Some(web))
            .expect("its iweb line");
        assert!(line.contains(" now=i32 "), "{line}");
    }
}
