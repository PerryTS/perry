//! `Iterator.prototype.join` and `Iterator.prototype.includes`, which the
//! runtime installs on `%IteratorPrototype%` (perry-runtime
//! `iterator_helpers`), run their own steps on a builtin iterator
//! (`builtins::iteration::iterator_method`): `join` makes the separator and
//! each yielded value a string (ToPrimitive) and returns a string;
//! `includes` compares each yielded value with its operand by SameValueZero
//! and returns a boolean. Neither hands an operand or the receiver to
//! unknown code. Before, both ran as an unknown method: the receiver and
//! every argument escaped and the result was ⊤ (Feather PerryCode round 41:
//! `e.join(this.switchToProfile(e.profile))` escaped a promise beside ⊤).

use crate::model::{Model, TOP};
use crate::r#gen::Gen;

fn solve(src: &str) -> Model {
    let ast = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&ast, "t", "t.ts").expect("lowers");
    let mut g = Gen::new(vec![("t.ts", &hir)], false, false);
    g.m.max_work = 50_000_000;
    g.register_all();
    g.link_exports();
    g.walk_all();
    g.m.summarize_and_replay();
    g.m.solve();
    assert!(!g.m.aborted, "the solve ends");
    g.m
}

/// The tokens of the object literal whose first own key is `key`.
fn lit(m: &mut Model, key: &str) -> Vec<u32> {
    let a = m.atom(key);
    let tm = m
        .tmpls
        .iter()
        .position(|t| t.birth_keys.first() == Some(&a))
        .unwrap_or_else(|| panic!("literal {{{key}: ..}}"));
    m.tmpl_toks(tm as u32)
}

/// The function whose name ends in `name`: its return node.
fn ret_of(m: &Model, name: &str) -> u32 {
    let f = m
        .funcs
        .iter()
        .position(|f| f.name.ends_with(&format!(":{name}")))
        .unwrap_or_else(|| panic!("function {name}"));
    m.funcs[f].ret
}

fn not_escaped(m: &mut Model, key: &str) {
    let toks = lit(m, key);
    assert!(!toks.is_empty(), "literal {key} has a token");
    for t in toks {
        assert!(
            !m.is_escaped(t),
            "{key}: the operand is handed to no unknown code"
        );
    }
}

const SRC: &str = r#"
class Item { constructor(public n: number) {} toString() { return "i" + this.n; } }
function joined(): any {
  const it: any = [new Item(1), null, new Item(2)].values();
  const sep = { sepKey: 1, toString() { return "-"; } };
  return it.join(sep);
}
function found(): any {
  const it: any = [{ elemKey: 1 }].values();
  const probe = { probeKey: 1 };
  return it.includes(probe, 0);
}
console.log(joined(), found());
"#;

#[test]
fn join_makes_strings_and_hands_nothing_on() {
    let mut m = solve(SRC);
    not_escaped(&mut m, "sepKey");
    let r = ret_of(&m, "joined");
    let n = &m.nodes[r as usize];
    assert!(
        !n.pts.contains_tok(TOP),
        "join's result is no unknown value"
    );
    assert!(n.pts.to_sorted().is_empty(), "join's result is no object");
    assert!(
        n.prim & crate::model::prim::STR != 0,
        "join's result is a string"
    );
}

#[test]
fn includes_compares_and_hands_nothing_on() {
    let mut m = solve(SRC);
    not_escaped(&mut m, "probeKey");
    not_escaped(&mut m, "elemKey");
    let r = ret_of(&m, "found");
    let n = &m.nodes[r as usize];
    assert!(
        !n.pts.contains_tok(TOP),
        "includes' result is no unknown value"
    );
    assert!(
        n.pts.to_sorted().is_empty(),
        "includes' result is no object"
    );
    assert!(
        n.prim & crate::model::prim::BOOL != 0,
        "includes' result is a boolean"
    );
}
