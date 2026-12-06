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
