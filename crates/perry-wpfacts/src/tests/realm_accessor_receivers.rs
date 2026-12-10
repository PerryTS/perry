//! Each call of a realm accessor keeps its own receiver's effects: the
//! loop guards of `realm_accessor_run` end the accessor's recursion through
//! its own `this` and argument, never another call's.

use super::*;
use crate::model::prim;

/// Whether `c.n` may hold a string.
fn ran(body: &str) -> bool {
    let pf = facts(&format!(
        "class C {{ n: any; constructor() {{ this.n = 0; }} }}
        const c = new C();
        {body}
        console.log(c.n);"
    ));
    let f = field(tmpl(&pf, "C"), "n");
    f.kind.top || f.kind.prims & prim::STR != 0
}

const GETTER: &str = "{ get sticky() { c.n = 'ran'; return 1; } }";

/// `__proto__`'s getter [[Get]]s any key of its `this`, so the program
/// getter of the receiver runs; the second call has its own receiver.
#[test]
fn a_second_getter_call_runs_its_own_receivers_getters() {
    assert!(ran(&format!(
        "const g = ({{}} as any).__lookupGetter__('__proto__');
        const r1: any = {{}};
        const r2: any = {GETTER};
        g.call(r1);
        g.call(r2);"
    )));
}

/// The realm getter installed as the getter of a symbol key: each read of
/// the receiver calls it with the receiver token as `this` (no node), and its
/// any-key load meets the accessor again. The solve converges.
#[test]
fn the_realm_getter_installed_under_a_symbol_converges() {
    let src = "const g = ({} as any).__lookupGetter__('__proto__');
        const o: any = {};
        Object.defineProperty(o, Symbol.iterator, { get: g });
        g.call(o);
        console.log(o);";
    let module = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    let cfg = FactsConfig {
        budget_secs: Some(20),
        ..Default::default()
    };
    let pf = compute(&[("t.ts".to_string(), &hir)], &cfg);
    assert!(!pf.stats.aborted, "the solve hit its bound");
}

/// Two token receivers of such calls each run their own program getter.
#[test]
fn token_receivers_of_the_installed_realm_getter_each_run_their_getters() {
    assert!(ran(&format!(
        "const g = ({{}} as any).__lookupGetter__('__proto__');
        const o1: any = {{}};
        const o2: any = {GETTER};
        Object.defineProperty(o1, Symbol.iterator, {{ get: g }});
        Object.defineProperty(o2, Symbol.iterator, {{ get: g }});
        o1[Symbol.iterator];
        o2[Symbol.iterator];"
    )));
}

const SETTER: &str = "const s = ({} as any).__lookupSetter__('__proto__');
        class P { v = 'str'; }
        const p = new P();
        const o1: any = {};
        const o2: any = {};";

/// The setter makes its argument the prototype of its receiver: a second
/// call with the same argument on another receiver does too, so a read
/// through that receiver finds the argument's property.
#[test]
fn a_second_setter_call_sets_its_own_receivers_prototype() {
    assert!(ran(&format!(
        "{SETTER} s.call(o1, p); s.call(o2, p); c.n = o2.v;"
    )));
}

/// One call whose receiver is either of two objects, the same argument.
#[test]
fn a_setter_call_on_either_of_two_receivers_sets_both_prototypes() {
    assert!(ran(&format!(
        "{SETTER} s.call(process.argv[2] ? o1 : o2, p); c.n = o2.v;"
    )));
}

/// Control: no call reaches `o2`.
#[test]
fn a_setter_call_on_another_receiver_leaves_this_one_alone() {
    assert!(!ran(&format!("{SETTER} s.call(o1, p); c.n = o2.v;")));
}
