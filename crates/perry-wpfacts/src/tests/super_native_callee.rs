//! ECMA-262 13.3.7.3 + 13.3.6.2: `super.k(..)` whose lookup starts at a native
//! object calls the member that object holds, with `this` = the receiver.
use super::*;

/// Whether a `V` reaches `h.v` in `body` (`w` is one, `k` the key the
/// solver does not know that spells `key`).
fn reaches(key: &str, body: &str) -> (bool, String) {
    let parts: Vec<String> = key.chars().map(|c| format!("\"{c}\"")).collect();
    let pf = facts(&format!(
        r#"
        class V {{ z: number = 3; }}
        class H {{ v: any = 0; }}
        const h = new H();
        const w = new V();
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
        format!("{:?}\n{}", v.kind, pf.dump_text()),
    )
}

/// The class is constructed by the inherited static: its field initializer
/// and its constructor body run.
#[test]
fn a_super_static_of_a_native_parent_constructs_the_receiver() {
    for body in [
        "class A extends Array { x = (h.v = w); static f(v: any) { return super.of(v); } } (A as any).f(1);",
        "class A extends Array { constructor(n: any) { super(n); h.v = w; } static f(v: any) { return super.from(v); } } (A as any).f([1]);",
        "class A extends Array { static f(v: any) { return super.of(v); } } class B extends A { x = (h.v = w); } (B as any).f(1);",
        "class A extends Array { x = (h.v = w); static f(v: any) { const g = () => super.of(v); return g(); } } (A as any).f(1);",
        "class A extends Array { x = (h.v = w); static f(v: any) { return (super[k as any] as any)(v); } } (A as any).f(1);",
        "class B { x = (h.v = w); } class A extends Array { static f(v: any) { return super.of(v); } } (A as any).f.call(B, 1);",
        "class B { x = (h.v = w); } class A extends Array { static f(v: any) { return super.of.call(B as any, v); } } (A as any).f(1);",
        "class A extends Uint8Array { x = (h.v = w); static f(v: any) { return super.of(v); } } (A as any).f(1);",
        "class A extends Promise<any> { x = (h.v = w); static f(v: any) { return super.resolve(v); } } (A as any).f(1);",
        "class A extends Promise<any> { x = (h.v = w); static f(v: any) { return super.all(v); } } (A as any).f([1]);",
        "class A extends Promise<any> { x = (h.v = w); static f() { return super.withResolvers(); } } (A as any).f();",
    ] {
        let (reached, why) = reaches("of", body);
        assert!(reached, "{body}: {why}");
    }
}

/// The static's effects on its arguments and its result are those of the
/// direct call.
#[test]
fn a_super_static_of_a_native_parent_has_its_effects() {
    for body in [
        "class A extends Object { static f(o: any, s: any) { return super.assign(o, s); } } const o: any = {}; (A as any).f(o, { a: w }); h.v = o.a;",
        "class A extends Array { static f(s: any, g: any) { return super.from(s, g); } } (A as any).f([1], () => { h.v = w; return 1; });",
        "class A extends Array { static f(v: any) { return super.of(v); } } const r: any = (A as any).f(w); h.v = r[0];",
        "(Array as any).mine = function (v: any) { h.v = v; }; class A extends Array { static f(v: any) { return (super.mine as any)(v); } } (A as any).f(w);",
        "const o: any = { __proto__: Reflect, f(t: any, v: any) { return super.set(t, \"a\", v); } }; const t: any = {}; o.f(t, w); h.v = t.a;",
    ] {
        let (reached, why) = reaches("of", body);
        assert!(reached, "{body}: {why}");
    }
}

/// `super[k]()` in a class without a parent starts at `Object.prototype`: it
/// runs the member the key may name on the receiver.
#[test]
fn a_computed_super_key_without_a_parent_runs_object_prototypes_member() {
    for (key, body) in [
        (
            "toString",
            "class C { get [Symbol.toStringTag]() { h.v = w; return \"T\"; } s() { return super[k](); } } new C().s();",
        ),
        (
            "toLocaleString",
            "class C { toString() { h.v = w; return \"T\"; } s() { return super[k](); } } new C().s();",
        ),
        (
            "valueOf",
            "class C { a: any = w; s() { return super[k](); } } const r: any = new C().s(); h.v = r.a;",
        ),
        (
            "hasOwnProperty",
            "class C { s(n: any) { return super[k](n); } } new C().s({ toString() { h.v = w; return \"a\"; } });",
        ),
        (
            "__defineGetter__",
            "class C { s(n: any, g: any) { return super[k](n, g); } } const c: any = new C(); c.s(\"a\", () => w); h.v = c.a;",
        ),
    ] {
        let (reached, why) = reaches(key, body);
        assert!(reached, "{key}: {body}: {why}");
    }
}

/// `super.call(..)` in a static method of a class without a parent starts at
/// `Function.prototype`: it calls the receiver.
#[test]
fn a_super_function_method_without_a_parent_calls_the_receiver() {
    for (key, call) in [
        ("call", "super.call(null, v)"),
        ("call", "super.apply(null, [v])"),
        ("call", "super.bind(null, v)()"),
        ("call", "(super[k as any] as any)(null, v)"),
    ] {
        let body = format!(
            "function g(v: any) {{ h.v = v; }} class C {{ static s(v: any) {{ return {call}; }} }} (C as any).s.call(g, w);"
        );
        let (reached, why) = reaches(key, &body);
        assert!(reached, "{body}: {why}");
    }
}
