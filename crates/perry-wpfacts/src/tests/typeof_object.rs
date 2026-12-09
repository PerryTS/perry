//! Rule TYPEOF-OBJECT (`typeof_local_mask`): `typeof x === "object"` true
//! (x a local) leaves `x` an object or `null`, `typeof x === "function"`
//! an object (ECMA-262 13.5.3 typeof table: every other primitive type has
//! its own result). @pinojs/redact `cloneSelectively`: `if (source === null
//! || typeof source !== "object") return source;`, then a for-in copies
//! `source`'s keys into the clone. The test did not narrow, so the for-in
//! also enumerated a String `source` (its wrapper's chain,
//! `String.prototype`) and the clone's keys took String.prototype members;
//! on pino the primitives also reached `Object.getPrototypeOf` and the
//! clone's prototype took `String.prototype`.
//! `PERRY_FACTS_TYPEOF_OBJECT=0` fails the first two tests.
use super::*;

/// The clone of `source`: its keys copied into a fresh object.
const COPY: &str =
    "const cloned: any = {}; for (const key in source) cloned[key] = source[key]; return cloned;";

/// `body` is `clone`'s body (`{copy}` in it is `COPY`); the program calls
/// the copied `k` and reads `witness` of its result.
fn src(body: &str) -> String {
    let body = body.replace("{copy}", COPY);
    format!(
        r#"
        class Cell {{ witness = 1; }}
        function clone(source: any): any {{
            {body}
        }}
        const v: any = process.argv.length > 5 ? "abc" : {{ k: () => new Cell() }};
        const c = clone(v);
        const d = clone(process.argv.length > 6 ? 7 : {{ k: () => new Cell() }});
        console.log(c.k().witness, d.k().witness);
    "#
    )
}

/// The sites of `k` (the reads and calls of the copied key) and of
/// `witness`: every one proven.
fn witness_proven(pf: &ProgramFacts) -> bool {
    let sites: Vec<_> = pf
        .sites
        .iter()
        .filter(|s| s.key == "k" || s.key == "witness")
        .collect();
    assert!(sites.len() >= 4, "{sites:?}");
    sites.iter().all(|s| !matches!(s.verdict, Verdict::No(_)))
}

/// Past `typeof source !== "object"` the String is gone: the for-in
/// enumerates only the literals, `c.k` holds only the arrow: the sites of
/// `k` and `witness` are proven.
#[test]
fn object_test_keeps_primitives_out_of_the_for_in() {
    let pf = facts(&src(
        r#"if (source === null || typeof source !== "object") return source; {copy}"#,
    ));
    assert!(witness_proven(&pf));
}

/// The same narrowing through `switch (typeof x)` (rule CASE-TYPEOF): the
/// "object" clause holds no String.
#[test]
fn object_clause_of_switch_typeof_keeps_primitives_out() {
    let pf = facts(&src(
        r#"switch (typeof source) { case "object": if (source === null) return source; {copy} } return source;"#,
    ));
    assert!(witness_proven(&pf));
}

/// Soundness (control, passes with the rule on and off): `typeof source
/// === "number"` false implies nothing of the String's absence; the for-in
/// enumerates the String and a site of `k` stays unproven.
#[test]
fn other_typeof_test_keeps_the_string() {
    let pf = facts(&src(
        r#"if (source === null || typeof source === "number") return source; {copy}"#,
    ));
    assert!(!witness_proven(&pf));
}
