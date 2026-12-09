//! Rule FORIN-NARROW (`Gen::narrow_scope_covers`): an outlined for-in body
//! (`Gen::for_in_body`) runs the enclosing function's statements in place,
//! once per key (ECMA-262 14.7.5.7 ForIn/OfBodyEvaluation), so a guard in it
//! narrows the enclosing body's locals as the same guard in a loop body
//! does. pino tools.js asJson narrows `value` by `switch (typeof value)`
//! inside `for (const key in obj)`; the narrowing was dropped there, and the
//! "string" clause handed a redact clone to `asString`'s `str.slice`.
//! `PERRY_FACTS_FORIN_NARROW=0` fails the first test.
use super::*;

fn src(body: &str) -> String {
    format!(
        r#"
        class Cell {{ witness = 1; }}
        const o: any = Object.create(String.prototype);
        o.cell = new Cell();
        function g(obj: any) {{
            for (const key in obj) {{
                const value = obj[key];
                {body}
            }}
        }}
        g({{ a: process.argv[2], b: o }});
        console.log((o.cell as Cell).witness);
    "#
    )
}

fn witness_escapes(pf: &ProgramFacts) -> bool {
    let sites: Vec<_> = pf.sites.iter().filter(|s| s.key == "witness").collect();
    assert_eq!(sites.len(), 1, "{sites:?}");
    matches!(sites[0].verdict, Verdict::No(_))
}

/// `typeof value === "string"` in the for-in body: the guarded slice runs
/// on the String only, nothing is handed.
#[test]
fn guard_in_for_in_body_narrows_the_local() {
    let pf = facts(&src(r#"if (typeof value === "string") value.slice(0, 1);"#));
    assert!(!witness_escapes(&pf));
}

/// Soundness (control, passes with the rule off too): unguarded, the slice
/// runs on the object too and hands it.
#[test]
fn unguarded_read_in_for_in_body_keeps_the_object() {
    let pf = facts(&src(r#"if (typeof key === "string") value.slice(0, 1);"#));
    assert!(witness_escapes(&pf));
}

/// `src_outer`: the guard narrows `v`, a local of `g` that the for-in
/// body's runs share; `body` runs under the guard.
fn src_outer(body: &str) -> String {
    format!(
        r#"
        class Cell {{ witness = 1; }}
        const o: any = Object.create(String.prototype);
        o.cell = new Cell();
        function g(obj: any) {{
            let v: any = process.argv[2];
            const set = (x: any) => {{ v = x; }};
            for (const key in obj) {{
                if (typeof v === "string") {{
                    {body}
                }}
            }}
            return set;
        }}
        g({{ a: process.argv[2], b: o }});
        console.log((o.cell as Cell).witness);
    "#
    )
}

/// Soundness (control): a loop nested in the guarded code reads `v`, then
/// writes it; the read of a later run sees the write (`narrow_enter_loop`
/// over `loop_fns`), so the slice may run on the object and hands it.
#[test]
fn nested_loop_write_after_the_read_keeps_the_object() {
    let pf = facts(&src_outer(
        r#"for (const j in obj) { v.slice(0, 1); v = obj[j]; }"#,
    ));
    assert!(witness_escapes(&pf));
}

/// Soundness (control): a closure writes `v` between the guard and the
/// read; `v` is not the body's own local (`scope_locals`), so the guard
/// does not narrow it and the slice hands the object.
#[test]
fn closure_write_between_guard_and_read_keeps_the_object() {
    let pf = facts(&src_outer(r#"set(obj[key]); v.slice(0, 1);"#));
    assert!(witness_escapes(&pf));
}
