//! A class private field's store is PrivateSet (ECMA-262 7.3.32; its
//! initializer PrivateFieldAdd, 7.3.31): it finds the element among the
//! object's own [[PrivateElements]] and never reads [[Prototype]]. No setter
//! on the chain runs, so a prototype the model holds as unknown gets
//! neither the value nor the receiver. A public field stored the same way
//! does reach such a prototype's setter (10.1.9.2), the control.
//!
//! The undici shape (ACTMISS2): `Object.setPrototypeOf(instance,
//! newTarget.prototype)` in a Proxy construct trap gives a class instance
//! an unknown prototype; its constructor's `this.#abortCleanup = () => ...`
//! sank the closure, which the activation pass never saw run.
use super::*;

const SRC: &str = r#"
class V { v = 1; }
class W { w = 2; }
class R { #h: any; constructor() { this.#h = new V(); } h() { return this.#h; } }
class Q { pub: any; constructor() { this.pub = new W(); } }
declare function hostValue(): any;
const u: any = hostValue();
const r: any = new R();
const q: any = new Q();
Object.setPrototypeOf(r, u);
Object.setPrototypeOf(q, u);
console.log(R.prototype.h.call(r).v, q.pub.w);
"#;

#[test]
fn a_private_field_store_reads_no_prototype() {
    let pf = facts(SRC);
    assert!(tmpl(&pf, "V").escape.is_none(), "V\n{}", pf.dump_text());
}

#[test]
fn a_public_field_store_reaches_an_unknown_prototype() {
    let pf = facts(SRC);
    assert!(tmpl(&pf, "W").escape.is_some(), "W\n{}", pf.dump_text());
}
