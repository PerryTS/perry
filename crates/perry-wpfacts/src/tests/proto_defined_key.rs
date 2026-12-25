//! ECMA-262 10.1.9.2 OrdinarySetWithOwnDescriptor: `this.k = v` on an
//! object without an own `k` asks the prototype chain first. An accessor
//! found there takes the store (its setter runs, or the store fails without
//! one), and a non-writable data property refuses it: the object gains no
//! own `k`, and a later read (10.1.8.1 OrdinaryGet) is answered by the
//! chain. A key that `Object.defineProperty` / `defineProperties` put on a
//! prototype of the class chain is such a property, as an accessor of a
//! class body is: the constructor's store names no sure own data property.
use super::*;
use crate::model::prim;

/// `b.v` is read into `Out.r`; `Box`'s constructor stores a number.
fn src(define: &str) -> String {
    format!(
        "class G {{ s: any; constructor(s: any) {{ this.s = s; }} }}
         class Base extends G {{ constructor(s: any) {{ super(s); }} }}
         class Box extends Base {{ declare v: any; constructor(v: any) {{ super(1); this.v = v; }} }}
         class Out {{ r: any; constructor(r: any) {{ this.r = r; }} }}
         {define}
         const b: any = new Box(1);
         const o = new Out(b.v);
         console.log(o.r);"
    )
}

/// What the read `b.v` may give: (an object or function, primitive kinds).
fn read(s: &str, sabotage: Option<&str>) -> (bool, u16, String) {
    let pf = facts_with(
        s,
        FactsConfig {
            sabotage: sabotage.map(str::to_string),
            ..FactsConfig::default()
        },
    );
    let k = &field(tmpl(&pf, "Out"), "r").kind;
    (
        k.top || k.funcs > 0 || k.builtin_objs > 0 || !k.objs.is_empty(),
        k.prims,
        pf.dump_text(),
    )
}

const GETTER: &str =
    "{ set(x: any) {}, get() { return function () { return 1; }; }, configurable: true }";

#[test]
fn without_a_definition_the_store_makes_the_own_key() {
    let (objs, prims, d) = read(&src(""), None);
    assert!(!objs && prims == prim::NUM, "{}\n{d}", prim::name(prims));
}

#[test]
fn an_accessor_defined_on_the_parent_prototype_answers_the_read() {
    let s = src(&format!(
        "Object.defineProperty(Base.prototype, 'v', {GETTER});"
    ));
    let (objs, _, d) = read(&s, None);
    assert!(objs, "the getter's function must reach the read\n{d}");
}

#[test]
fn an_accessor_defined_on_the_own_prototype_answers_the_read() {
    let s = src(&format!(
        "Object.defineProperty(Box.prototype, 'v', {GETTER});"
    ));
    assert!(read(&s, None).0);
}

#[test]
fn an_accessor_defined_on_the_grandparent_prototype_answers_the_read() {
    let s = src(&format!(
        "Object.defineProperty(G.prototype, 'v', {GETTER});"
    ));
    assert!(read(&s, None).0);
}

#[test]
fn define_properties_counts_as_define_property() {
    let s = src(&format!(
        "Object.defineProperties(Base.prototype, {{ v: {GETTER} }});"
    ));
    assert!(read(&s, None).0);
}

#[test]
fn a_definition_the_solve_meets_after_the_read_re_runs_it() {
    // The definition sits in a function called after the read's statement:
    // the lookup the own key answered first is re-run with the chain.
    let s = format!(
        "{}\nfunction late() {{ Object.defineProperty(Base.prototype, 'v', {GETTER}); }}\nlate();",
        src("")
    );
    assert!(read(&s, None).0);
}

#[test]
fn a_non_writable_data_property_on_the_chain_answers_the_read() {
    let s = src(
        "Object.defineProperty(Base.prototype, 'v', { value: 'ro', writable: false, configurable: true });",
    );
    let (_, prims, d) = read(&s, None);
    assert!(
        prims & prim::STR != 0,
        "the read may be the chain's value: {}\n{d}",
        prim::name(prims)
    );
}

#[test]
fn sabotage_protodef_keeps_the_store_an_own_key() {
    let s = src(&format!(
        "Object.defineProperty(Base.prototype, 'v', {GETTER});"
    ));
    // Two rules see this accessor, and each alone lets the getter reach the
    // read: the chain check `protodef` switches off, and R-RECV-CHAIN (the
    // store is a constructor step, so the key is not sure and the read asks
    // the chain). The old claim needs both switched off.
    for one in ["protodef", "recvchain-solved"] {
        let (objs, _, d) = read(&s, Some(one));
        assert!(objs, "{one} alone leaves the getter on the read\n{d}");
    }
    let (objs, prims, d) = read(&s, Some("protodef,recvchain-solved"));
    assert!(
        !objs && prims == prim::NUM,
        "sabotage must bring the old claim back: {}\n{d}",
        prim::name(prims)
    );
}

#[test]
fn an_accessor_object_put_on_the_chain_by_set_prototype_of_answers_the_read() {
    // No `Tmpl::parent` link leads to the literal: the real chain does.
    let s = src(
        "Object.setPrototypeOf(Base.prototype, { get v() { return function () { return 1; }; }, set v(x: any) {} });",
    );
    let (objs, _, d) = read(&s, None);
    assert!(objs, "the getter's function must reach the read\n{d}");
}

#[test]
fn a_proxy_on_the_chain_may_take_the_store() {
    // 10.5.9: the Proxy's [[Set]] decides; its set trap keeps the value.
    let s = src(
        "Object.setPrototypeOf(Base.prototype, new Proxy({}, { set() { return true; }, get() { return function () { return 1; }; } }));",
    );
    let (objs, _, d) = read(&s, None);
    assert!(objs, "the get trap's function must reach the read\n{d}");
}
