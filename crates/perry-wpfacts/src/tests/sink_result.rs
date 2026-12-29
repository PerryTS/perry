//! A protocol call's result is a sink (`implicit::touch_on`: what a
//! `@@toPrimitive`, `toString` or `toJSON` returns goes back to the runtime
//! only), and a sink has no edge out (`Model::edge`). A builtin the
//! protocol calls, and a made call later makers join, must not use that
//! node as a source:
//! - JSON.parse with a reviver argument returns what the reviver returns
//!   for the root holder (ECMA-262 25.5.1.1 InternalizeJSONProperty), and
//!   the reviver's results are the holders' new values: their own node,
//!   which reaches the call's result;
//! - a made call (`solver_call_raw`) whose maker's result is a sink gets a
//!   result node of its own, which reaches the maker's and each joiner's.
//!   Both panicked before ("an edge out of a sink node").
use super::*;

/// `JSON.parse` as `@@toPrimitive`: the protocol call hands it the hint
/// and further primitive arguments, so the reviver branch runs on the
/// protocol call's sink result.
#[test]
fn json_parse_as_to_primitive_reviver_result() {
    let pf = facts(
        r#"
        class R { y = 1; }
        const o: any = { [Symbol.toPrimitive]: JSON.parse };
        const r: any = new R();
        try { console.log("" + o); } catch (e) {}
        console.log(r.y);
    "#,
    );
    assert!(tmpl(&pf, "R").escape.is_none(), "{}", pf.dump_text());
}

/// A program class instance revived through a program reviver still
/// reaches the variable JSON.parse's result is bound to.
#[test]
fn json_parse_reviver_result_is_the_call_result() {
    let pf = facts(
        r#"
        class R { y = 1; }
        const v: any = JSON.parse("{}", (k: string, x: any) => new R());
        console.log(v.y);
    "#,
    );
    let sites: Vec<_> = pf
        .sites
        .iter()
        .filter(|s| s.key == "y" && !s.is_call)
        .flat_map(|s| objects_of(&s.receivers))
        .collect();
    assert!(sites.iter().any(|r| r == "t.ts:R"), "{sites:?}");
}

/// A written `@@toPrimitive` of unknown value on a typed array's chain:
/// the protocol calls on the object reach the same made calls under one
/// root, the first of which a protocol call's sink result made.
#[test]
fn a_joined_made_call_of_a_protocol_call() {
    let pf = facts(
        r#"
        (Float64Array.prototype as any)[Symbol.toPrimitive] = (globalThis as any)[String(Math.random())];
        class R { y = 1; }
        const r: any = new R();
        Object.setPrototypeOf(r, new Float64Array(2));
        try { console.log("" + r); } catch (e) {}
    "#,
    );
    assert!(!pf.templates.is_empty(), "{}", pf.dump_text());
}
