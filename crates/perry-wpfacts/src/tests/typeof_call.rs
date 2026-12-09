//! Rule TYPEOF-CALL (`Cons::TypeofObject`): `typeof x === "object"` true
//! (x a local) leaves `x` only objects without [[Call]], `typeof x ===
//! "function"` only objects with it (ECMA-262 13.5.3 typeof table).
//! @pinojs/redact `deepClone`: past `typeof obj !== 'object'` it clones
//! with `Object.create(Object.getPrototypeOf(obj))`. A function stored in
//! a field of a serialized Error reached the test, passed it, and the
//! clone's prototype took `Function.prototype`: pino's `JSON.stringify`
//! of the clone then met builtin members.
//! `PERRY_FACTS_TYPEOF_CALL=0` fails the first two tests.
use super::*;

/// `f` (a function) and `o` (a literal) both carry `k`; the one `cell`
/// names makes a `Cell`, the other is `Object` (`Object("abc")` is a
/// String wrapper, no `witness`). `pick` returns what `body`
/// leaves of `v`; the program reads `witness` of what its `k` gives.
fn src(cell: &str, body: &str) -> String {
    let (fk, ok) = match cell {
        "f" => ("(x: any) => new Cell()", "Object"),
        _ => ("Object", "(x: any) => new Cell()"),
    };
    format!(
        r#"
        class Cell {{ witness = 1; }}
        function f(): any {{ return 0; }}
        (f as any).k = {fk};
        const o: any = {{ k: {ok} }};
        function pick(v: any): any {{
            {body}
        }}
        const r: any = pick(process.argv.length > 5 ? f : o);
        console.log(r.k("abc").witness);
    "#
    )
}

fn witness_proven(pf: &ProgramFacts) -> bool {
    !matches!(site(pf, "witness").verdict, Verdict::No(_))
}

/// Past `typeof v !== "object"` the function is gone: `r` is `o` alone.
#[test]
fn object_test_keeps_functions_out() {
    let pf = facts(&src(
        "o",
        r#"if (v === null || typeof v !== "object") return o; return v;"#,
    ));
    assert!(witness_proven(&pf));
}

/// Where `typeof v === "function"` holds, the literal is gone: `r` is `f`
/// alone.
#[test]
fn function_test_keeps_objects_out() {
    let pf = facts(&src(
        "f",
        r#"if (typeof v === "function") return v; return f;"#,
    ));
    assert!(witness_proven(&pf));
}

/// Control (passes with the rule on and off): `typeof v === "string"`
/// false implies nothing of the function's absence.
#[test]
fn other_typeof_test_keeps_the_function() {
    let pf = facts(&src(
        "o",
        r#"if (v === null || typeof v === "string") return o; return v;"#,
    ));
    assert!(!witness_proven(&pf));
}
