//! FLOOR5A: `f.hasOwnProperty(k)` on a function value (a program function
//! of any body kind, a bound function, a class object, a builtin method
//! value) reads the realm's `Object.prototype.hasOwnProperty` when nothing
//! on its chain can hold the key: the site is `Verdict::NativeMember` (OHOP)
//! and `has_own_methods_of` publishes it.

use super::*;

fn verdicts(pf: &ProgramFacts) -> Vec<String> {
    pf.sites
        .iter()
        .filter(|s| s.is_call && s.key == "hasOwnProperty")
        .map(|s| format!("{:?}", s.verdict))
        .collect()
}

fn proven(src: &str) -> (bool, String) {
    let pf = facts(src);
    let v = verdicts(&pf);
    let ok = !v.is_empty() && v.iter().all(|v| v == "NativeMember");
    (ok, format!("{v:?}\n{}", pf.dump_text()))
}

/// Every kind of function value in one site: proven.
#[test]
fn function_values_of_every_kind_read_the_object_prototype_method() {
    let (ok, why) = proven(
        r#"
        function a() {}
        const b = (p: any) => p;
        const m = ({ m() {} }).m;
        function* g() {}
        class Q {}
        async function af() {}
        const bd = a.bind(null);
        const fs: any[] = [a, b, m, g, Q, af, bd, Math.max];
        let s = 0;
        for (let i = 0; i < 16; i++) s += fs[i & 7].hasOwnProperty("prototype") ? 1 : 0;
        console.log(s);
        "#,
    );
    assert!(ok, "{why}");
}

/// A subclass whose parent class holds nothing under the key: proven.
#[test]
fn a_class_chain_without_the_key_is_proven() {
    let (ok, why) = proven(
        r#"
        class P { static s = 1; static m() {} }
        class C extends P {}
        const cs: any[] = [P, C];
        for (const c of cs) console.log(c.hasOwnProperty("s"));
        "#,
    );
    assert!(ok, "{why}");
}

/// An own key on one receiver, a static method inherited from the parent
/// class, a relinked [[Prototype]]: refused.
#[test]
fn an_own_inherited_or_relinked_key_is_refused() {
    for src in [
        r#"
        function a() {}
        function b() {}
        (a as any).hasOwnProperty = (k: string) => k;
        for (const f of [a, b] as any[]) console.log(f.hasOwnProperty("name"));
        "#,
        r#"
        class A { static hasOwnProperty(k: string) { return k; } }
        class B extends A {}
        class C {}
        for (const c of [B, C] as any[]) console.log(c.hasOwnProperty("name"));
        "#,
        r#"
        class A {}
        class B extends A {}
        (A as any).hasOwnProperty = (k: string) => k;
        for (const c of [B] as any[]) console.log(c.hasOwnProperty("name"));
        "#,
        r#"
        function a() {}
        Object.setPrototypeOf(a, { hasOwnProperty: (k: string) => k });
        for (const f of [a] as any[]) console.log(f.hasOwnProperty("name"));
        "#,
        r#"
        (Math.max as any).hasOwnProperty = (k: string) => k;
        for (const f of [Math.max] as any[]) console.log(f.hasOwnProperty("name"));
        "#,
    ] {
        let (ok, why) = proven(src);
        assert!(!ok, "{src}\n{why}");
    }
}
