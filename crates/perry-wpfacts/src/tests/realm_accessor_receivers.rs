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
