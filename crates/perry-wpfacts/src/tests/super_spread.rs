//! ECMA-262 13.3.6.2: `super.m(...xs)` calls the member with `this` = the
//! receiver, as `super.m(x)` does.
use super::*;

/// Whether a `V` reaches `h.v` in `body` (`w` is one, `k` the key "m" the
/// solver does not know).
fn reaches(body: &str) -> (bool, String) {
    let pf = facts(&format!(
        r#"
        class V {{ z: number = 3; }}
        class H {{ v: any = 0; }}
        const h = new H();
        const w = new V();
        const k: any = ["m"].join("");
        {body}
        console.log(h.v);
    "#
    ));
    let v = field(tmpl(&pf, "H"), "v");
    let has = v.kind.objs.iter().any(|o| o.ends_with(":V"));
    (
        v.kind.top || has,
        format!("{:?}\n{}", v.kind, pf.dump_text()),
    )
}

#[test]
fn a_super_call_with_a_spread_keeps_its_receiver() {
    for body in [
        "class P { m(...v: any[]) { h.v = (this as any).a; } } class A extends P { a: any = w; f(...v: any[]) { super.m(...v); } } (new A() as any).f(1);",
        "class P { m(...v: any[]) { return this; } } class A extends P { a: any = w; f(...v: any[]) { return super.m(...v); } } h.v = (new A() as any).f(1).a;",
        "class P { a: any = 1; m(...v: any[]) { this.a = w; } } class A extends P { f(...v: any[]) { super.m(...v); h.v = this.a; } } (new A() as any).f(1);",
        "class P { m(...v: any[]) { h.v = (this as any).a; } } class A extends P { a: any = w; f(v: any) { super[k](...v); } } (new A() as any).f([1]);",
        "class P { m(...v: any[]) { h.v = (this as any).a; } } class A extends P { a: any = w; f(...v: any[]) { const g = () => super.m(...v); g(); } } (new A() as any).f(1);",
        "class P { get m(): any { return function (this: any, ...v: any[]) { h.v = this.a; }; } } class A extends P { a: any = w; f(...v: any[]) { super.m(...v); } } (new A() as any).f(1);",
        "class P { static m(...v: any[]) { return new (this as any)(); } } class A extends P { x = (h.v = w); static f(...v: any[]) { return super.m(...v); } } (A as any).f(1);",
        "class P { m(a: any, b: any) { h.v = b; } } class A extends P { f(...v: any[]) { super.m(1, ...v); } } (new A() as any).f(w);",
    ] {
        let (reached, why) = reaches(body);
        assert!(reached, "{body}: {why}");
    }
}
