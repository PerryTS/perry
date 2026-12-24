//! Rule ANY-METHOD: a method call on a builtin object under a key the
//! solver does not know runs the member the key may name (ECMA-262 13.3.6.1
//! EvaluateCall: the function [[Get]](object, ToPropertyKey(key)) gives),
//! as that member's named call does. It never runs nothing.

use super::*;

/// What `h.v` holds after `body`, with `k` a key joined at run time:
/// (holds a `V` or an unknown value, holds no object and no unknown value).
fn held(key: &str, body: &str) -> (bool, bool, String) {
    let parts: Vec<String> = key.chars().map(|c| format!("\"{c}\"")).collect();
    let pf = facts(&format!(
        r#"
        class V {{ z: number = 3; }}
        class H {{ v: any = 0; }}
        const h = new H();
        const k: any = [{}].join("");
        {body}
        console.log(h.v);
    "#,
        parts.join(", ")
    ));
    let v = field(tmpl(&pf, "H"), "v");
    let has = v.kind.objs.iter().any(|o| o.ends_with(":V"));
    (
        v.kind.top || has,
        !v.kind.top && v.kind.objs.is_empty(),
        format!("{:?}\n{}", v.kind, pf.dump_text()),
    )
}

#[test]
fn a_computed_key_stores_into_a_collection() {
    let (reached, _, why) = held(
        "set",
        r#"const m: any = new Map(); m[k]("a", new V()); h.v = m.get("a");"#,
    );
    assert!(reached, "Map set: {why}");
    let (reached, _, why) = held(
        "add",
        r#"const m: any = new Set(); m[k](new V()); for (const x of m) h.v = x;"#,
    );
    assert!(reached, "Set add: {why}");
}

#[test]
fn a_computed_key_result_is_the_members_result() {
    let (reached, _, why) = held(
        "get",
        r#"const m: any = new Map([["a", new V()]]); h.v = m[k]("a");"#,
    );
    assert!(reached, "Map get: {why}");
}

#[test]
fn a_computed_key_calls_the_callback() {
    for (key, body) in [
        (
            "forEach",
            r#"const m: any = new Map([["a", new V()]]); m[k]((x: any) => { h.v = x; });"#,
        ),
        (
            "then",
            r#"const m: any = Promise.resolve(new V()); m[k]((x: any) => { h.v = x; });"#,
        ),
        (
            "forEach",
            r#"class W { z = 1; } const w = new V(); const m: any = new Uint8Array(4); m[k](() => { h.v = w; });"#,
        ),
        (
            "replace",
            r#"const w = new V(); const m: any = /a/; "a"[k](m, () => { h.v = w; return ""; });"#,
        ),
    ] {
        let (reached, _, why) = held(key, body);
        assert!(reached, "{key}: {body}: {why}");
    }
}

#[test]
fn a_computed_key_runs_a_declared_member() {
    let (reached, _, why) = held(
        "enqueue",
        r#"const s = new ReadableStream({ start(c: any) { c[k](new V()); } });
           s.getReader().read().then((r: any) => { h.v = r.value; });"#,
    );
    assert!(reached, "controller enqueue: {why}");
}

/// A key the program states keeps the named call's facts.
#[test]
fn a_constant_key_keeps_the_named_call() {
    let (_, none, why) = held(
        "x",
        r#"const m: any = new Map([["a", new V()]]); h.v = m["has"]("a");"#,
    );
    assert!(none, "Map has: {why}");
}
