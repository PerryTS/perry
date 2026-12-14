//! Every store through a prototype chain that may reach an unknown
//! prototype is its own `StoreTopProto` rule. An unknown prototype may hold
//! a setter for the key, and [[Set]] (ECMA-262 10.1.9.2
//! OrdinarySetWithOwnDescriptor step 2.b, 3.e) calls it with the value of
//! that store: each store's value reaches it, not only the first one made
//! on the receiver. The rule was once deduplicated per receiver, so only
//! the first store onto `o` below handed its value on.
use crate::model::{Cons, Model};

fn solved(src: &str) -> Model {
    let ast = Box::leak(Box::new(
        perry_parser::parse_typescript(src, "t.ts").unwrap(),
    ));
    let hir = Box::leak(Box::new(perry_hir::lower_module(ast, "t", "t.ts").unwrap()));
    let mut g = crate::r#gen::Gen::new(vec![("t.ts", &*hir)], false, false);
    g.m.max_work = 5_000_000;
    g.register_all();
    g.link_exports();
    g.walk_all();
    g.feed_parent_values();
    g.m.summarize_and_replay();
    g.m.solve();
    g.m
}

const SRC: &str = r#"
class A1 { v = 1; }
class A2 { v = 2; }
class O { first: any = null; second: any = null; }
declare function hostValue(): any;
const u: any = hostValue();
const o: any = new O();
Object.setPrototypeOf(o, u);
const g = () => {
  o.first = new A1();
  o.second = new A2();
};
g();
console.log(o.first.v, o.second.v);
"#;

/// The values the `StoreTopProto` rules on receivers named `origin` hand on.
fn top_store_values(m: &Model, origin: &str) -> Vec<String> {
    let mut out = Vec::new();
    for n in &m.nodes {
        for c in n.cons.iter() {
            if let Cons::StoreTopProto { origin: o, src } = c {
                if m.tok_name(*o).ends_with(origin) {
                    for t in m.nodes[*src as usize].pts.to_sorted() {
                        out.push(m.tok_name(t));
                    }
                }
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

#[test]
fn each_store_through_an_unknown_prototype_hands_its_value_on() {
    let m = solved(SRC);
    let v = top_store_values(&m, "t.ts:O");
    for class in ["obj:t.ts:A1", "obj:t.ts:A2"] {
        assert!(v.iter().any(|x| x == class), "{class} in {v:?}");
    }
}
