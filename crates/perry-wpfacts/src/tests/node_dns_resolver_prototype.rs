//! A constructible `node:dns` Resolver export (callback and promise forms)
//! owns an ordinary `prototype` object `{constructor}` whose [[Prototype]] is
//! `Object.prototype` (perry-runtime `ensure_function_prototype_object`, made
//! on first read). The realm listed the key without a value, so the solver
//! read `undefined` there and claimed what runs on the object dead.
use super::*;

/// A site some value reaches (or ⊤): it is not claimed dead.
fn reached(pf: &ProgramFacts, key: &str) -> bool {
    let s = site(pf, key);
    s.top || !s.receivers.is_empty()
}

#[test]
fn resolver_prototype_is_an_object() {
    let pf = facts(
        r#"
        import dns from "node:dns";
        import * as dp from "node:dns/promises";
        const p: any = dns.Resolver.prototype;
        console.log(p.aa);
        const q: any = dp.Resolver.prototype;
        console.log(q.bb);
        const plain = { zz: 1 };
        console.log(plain.zz);
    "#,
    );
    assert!(reached(&pf, "aa"), "{}", pf.dump_text());
    assert!(reached(&pf, "bb"), "{}", pf.dump_text());
    // Negative control: an unrelated program object keeps its facts.
    assert!(!site(&pf, "zz").top, "{}", pf.dump_text());
}
