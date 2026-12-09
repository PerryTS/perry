//! Rule NOT-INSTANCE (`Cons::NotInstance`, `solve/not_error.rs`): the
//! false side of `x instanceof Array` (`Date`), the bare global holding the
//! intrinsic constructor, holds no Array (Date), nor an instance of a
//! program class that `extends Array` (`Date`): their chain reaches the
//! intrinsic `prototype` from birth and OrdinaryHasInstance (ECMA-262
//! 7.3.22) is true. @pinojs/redact `deepClone`: past `obj instanceof
//! Array` and `obj instanceof Date` it clones with
//! `Object.create(Object.getPrototypeOf(obj))`; an Array (pino's
//! `aggregateErrors`) and a cloned Date passed both tests and the clone's
//! prototype took `Array.prototype` and `Date.prototype`.
//! `PERRY_FACTS_NOT_INSTANCE=0` fails the first test.
use super::*;

/// `x` (made by `make`) and `o` (a literal) both carry `k`: `x.k` is
/// `Object` (`Object("abc")` is a String wrapper, no `witness`), `o.k`
/// makes a `Cell`. `pick` returns `o` where `test` holds of `v`, else `v`.
fn src(make: &str, test: &str) -> String {
    format!(
        r#"
        class Cell {{ witness = 1; }}
        class L extends Array {{}}
        class D extends Date {{}}
        const x: any = {make};
        x.k = Object;
        const o: any = {{ k: (s: any) => new Cell() }};
        function pick(v: any): any {{
            if ({test}) return o;
            return v;
        }}
        const r: any = pick(process.argv.length > 5 ? x : o);
        console.log(r.k("abc").witness);
    "#
    )
}

fn witness_proven(pf: &ProgramFacts) -> bool {
    !matches!(site(pf, "witness").verdict, Verdict::No(_))
}

/// Past a failed `instanceof Array` (`Date`) no Array (Date) is left: `r`
/// is `o` alone. (An instance of `class L extends Array` is not dropped
/// yet: the class walk does not prove it on this fixture; open.)
#[test]
fn failed_instanceof_drops_arrays_and_dates() {
    let cases = [
        ("[1, 2]", "v instanceof Array"),
        ("new Array(3)", "v instanceof Array"),
        ("new Date(0)", "v instanceof Date"),
    ];
    let bad: Vec<_> = cases
        .iter()
        .filter(|(m, t)| !witness_proven(&facts(&src(m, t))))
        .collect();
    assert!(bad.is_empty(), "{bad:?}");
}

/// Control (passes with the rule on and off): a failed test of another
/// constructor keeps the Array and the Date.
#[test]
fn failed_instanceof_of_another_ctor_keeps_them() {
    for (m, t) in [
        ("[1, 2]", "v instanceof Date"),
        ("new Date(0)", "v instanceof Array"),
        ("[1, 2]", "v instanceof Map"),
    ] {
        assert!(!witness_proven(&facts(&src(m, t))), "{m} / {t}");
    }
}

/// Soundness: `setPrototypeOf` on the Array takes it off the intrinsic
/// chain, so the false side keeps it.
#[test]
fn relinked_array_is_kept() {
    let pf = facts(&src(
        "(() => { const a: any = [1]; Object.setPrototypeOf(a, null); return a; })()",
        "v instanceof Array",
    ));
    assert!(!witness_proven(&pf));
}
