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

/// A well-known-symbol method no description names is the declared chain's
/// member under that symbol: its result is never the receiver by default.
#[test]
fn a_symbol_method_no_description_names_is_not_the_receiver() {
    for body in [
        r#"const m: any = new ReadableStream({ start(c: any) { c.close(); } }); h.v = m[Symbol.asyncIterator]();"#,
        r#"const m: any = new Headers(); h.v = m[Symbol.iterator]();"#,
        r#"const m: any = new FormData(); h.v = m[Symbol.iterator]();"#,
    ] {
        let pf = facts(&format!(
            "class H {{ v: any = 0; }} const h = new H();\n{body}\nconsole.log(h.v);"
        ));
        let v = field(tmpl(&pf, "H"), "v");
        let receiver = v.kind.objs.iter().any(|o| {
            o.contains("ReadableStream.prototype")
                || o.contains("Headers.prototype")
                || o.contains("FormData.prototype")
        });
        assert!(
            v.kind.top || !receiver,
            "{body}: {:?}\n{}",
            v.kind,
            pf.dump_text()
        );
    }
}

/// The `@@iterator` of a pair iterable is the function object of its
/// `entries` (Web IDL 3.7.9): the call under the symbol runs what the
/// `entries` call runs, and gives what it gives.
#[test]
fn a_symbol_member_that_is_a_named_member_runs_that_member() {
    for make in [
        "new Headers()",
        "new FormData()",
        "new URLSearchParams(\"a=1\")",
    ] {
        let pf = facts(&format!(
            "class H {{ v: any = 0; w: any = 0; }} const h = new H();\nfunction mk(): any {{ return {make}; }}\nconst m = mk();\nh.v = m[Symbol.iterator]();\nh.w = m.entries();\nconsole.log(h.v, h.w);"
        ));
        let v = field(tmpl(&pf, "H"), "v");
        let w = field(tmpl(&pf, "H"), "w");
        assert_eq!(
            format!("{:?}", v.kind),
            format!("{:?}", w.kind),
            "{make}: {}",
            pf.dump_text()
        );
    }
}

/// A constructor's static under a computed key runs the static the key may
/// name: its effect on the argument is the named call's.
#[test]
fn a_computed_key_runs_a_constructor_static() {
    for (key, body) in [
        (
            "assign",
            r#"const o: any = {}; (Object as any)[k](o, { a: new V() }); h.v = o.a;"#,
        ),
        (
            "defineProperty",
            r#"const o: any = {}; const w = new V(); (Object as any)[k](o, "a", { get() { return w; } }); h.v = o.a;"#,
        ),
        (
            "setPrototypeOf",
            r#"const o: any = {}; const w = new V(); (Object as any)[k](o, { m() { return w; } }); h.v = o.m();"#,
        ),
        (
            "from",
            r#"const w = new V(); (Array as any)[k]([1], () => { h.v = w; return 1; });"#,
        ),
        (
            "of",
            r#"const r: any = (Array as any)[k](new V()); h.v = r[0];"#,
        ),
        (
            "resolve",
            r#"const w = new V(); (Promise as any)[k]({ then(res: any) { h.v = w; res(1); } });"#,
        ),
        (
            "all",
            r#"const p: any = (Promise as any)[k]([Promise.resolve(new V())]); p.then((r: any) => { h.v = r[0]; });"#,
        ),
    ] {
        let (reached, _, why) = held(key, body);
        assert!(reached, "{key}: {body}: {why}");
    }
}

/// `super[k](..)` in a class that extends a native runs the member of the
/// native prototype the key may name.
#[test]
fn a_computed_super_key_runs_the_native_parents_member() {
    let (reached, _, why) = held(
        "on",
        r#"class E extends (require("node:events").EventEmitter) {
               hear(f: any) { super[k]("x", f); }
               fire(v: any) { return super["emit"]("x", v); }
           }
           const e: any = new E(); e.hear((x: any) => { h.v = x; }); e.fire(new V());"#,
    );
    assert!(reached, "super on: {why}");
}
