//! ECMA-262 15.7.10, 13.3.7: `super` in a static field, a static block, a
//! constructor and an instance field starts at the parent of its own home
//! object and runs with the current `this`.
use super::*;

#[test]
fn every_class_element_calls_the_member_of_its_parent() {
    for body in [
        "class P { static m(x: any) { h.v = x; } } class A extends P { static a: any = super.m(w); }",
        "class P { static m(x: any) { h.v = x; } } class A extends P { static a: any = () => super.m(w); } (A as any).a();",
        "class P { static m(x: any) { h.v = x; } } class A extends P { static { super.m(w); } }",
        "class P { static m(x: any) { h.v = x; } } class A extends P { static { (() => super.m(w))(); } }",
        "class P { static m() { h.v = (this as any).b; } } class A extends P { static b: any = w; static a: any = super.m(); }",
        "class P { m(x: any) { h.v = x; } } class A extends P { a: any = () => super.m(w); } (new A() as any).a();",
        "class P { m(x: any) { h.v = x; } } class A extends P { a: any = super[k](w); } new A();",
        "class P { m() { h.v = (this as any).b; } } class A extends P { b: any = w; a: any = { get q() { return 1; }, r: super.m() }; } new A();",
        "class P { m(x: any) { h.v = x; } } function f(Q: any): any { return class extends Q { a: any = super.m(w); }; } new (f(P))();",
        "class P { static m(x: any) { h.v = x; } } function f(Q: any): any { return class extends Q { static a: any = super.m(w); }; } f(P);",
        "class P { set q(x: any) { h.v = x; } } class A extends P { a: any = ((super.q as any) ??= w); } new A();",
    ] {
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
        assert!(
            v.kind.top || v.kind.objs.iter().any(|o| o.ends_with(":V")),
            "{body}: {:?}\n{}",
            v.kind,
            pf.dump_text()
        );
    }
}
