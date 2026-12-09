//! Rule HARD-KEEPS-CHAIN (`solve/not_error.rs`): a delete on an Array, a
//! Date or a native Error (HARD E7) leaves its [[Prototype]]
//! (OrdinaryDelete, ECMA-262 10.1.10, removes an own property only), so the
//! false side of `instanceof Array` (`Date`, `Error`) still drops it.
//! @pinojs/redact deletes keys of the objects it clones (`remove` mode):
//! its `deepClone` kept pino's `aggregateErrors` array, a cloned `[]` and a
//! cloned Date past both tests. `PERRY_FACTS_HARD_KEEPS_CHAIN=0` fails the
//! first test.
use super::*;

/// As `not_instance::src`: `pick` returns `o` where `test` holds of `v`,
/// else `v`; `r.k("abc").witness` is proven only if `v` is dropped.
fn src(make: &str, test: &str) -> String {
    format!(
        r#"
        class Cell {{ witness = 1; }}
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

/// A delete on the Array (Date, Error) keeps it off the false side.
#[test]
fn deleted_key_keeps_native_chain() {
    let cases = [
        (
            "(() => { const a: any = [1, 2]; delete a[0]; return a; })()",
            "v instanceof Array",
        ),
        (
            "(() => { const d: any = new Date(0); d.z = 1; delete d.z; return d; })()",
            "v instanceof Date",
        ),
        (
            "(() => { const e: any = new Error(\"m\"); delete e.stack; return e; })()",
            "v instanceof Error",
        ),
    ];
    let bad: Vec<_> = cases
        .iter()
        .filter(|(m, t)| !witness_proven(&facts(&src(m, t))))
        .collect();
    assert!(bad.is_empty(), "{bad:?}");
}

/// Soundness control (passes on and off): a delete and then a
/// `setPrototypeOf` takes the Array off the intrinsic chain.
#[test]
fn deleted_then_relinked_is_kept() {
    let pf = facts(&src(
        "(() => { const a: any = [1]; delete a[0]; Object.setPrototypeOf(a, null); return a; })()",
        "v instanceof Array",
    ));
    assert!(!witness_proven(&pf));
}

/// Soundness control (passes on and off): a delete and then a
/// `__proto__` store takes the Date off the intrinsic chain.
#[test]
fn deleted_then_proto_stored_is_kept() {
    let pf = facts(&src(
        "(() => { const d: any = new Date(0); d.z = 1; delete d.z; d.__proto__ = null; return d; })()",
        "v instanceof Date",
    ));
    assert!(!witness_proven(&pf));
}
