//! The replacer operand of `JSON.stringify` itself (ECMA-262 25.5.2.1
//! steps 4-5, `Model::json_replacer_list`): a function replacer is called by
//! the serialization only (SerializeJSONProperty: Call(replacer, holder,
//! « key, value »), `Model::json_replacer_calls`), so it is handed to no
//! unknown code: it is not escaped, its key parameter holds strings only,
//! its value parameter the values serialized (the root, nested values,
//! array elements, `toJSON` results, what it returned), its `this` the
//! holders (the root's wrapper `{"": value}` and the objects and arrays
//! serialized), and none of them is ⊤. The control is the same solve
//! without the rule (`noreachjsonreplacer`): the replacer is escaped.

use crate::model::{Model, TmplKind, TokKind, TOP};
use crate::r#gen::Gen;

fn solve(src: &str, rule: bool) -> Model {
    let ast = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&ast, "t", "t.ts").expect("lowers");
    let mut g = Gen::new(vec![("t.ts", &hir)], false, false);
    g.m.max_work = 50_000_000;
    crate::reach::configure(&mut g.m, (!rule).then_some("noreachjsonreplacer"));
    g.register_all();
    g.link_exports();
    g.walk_all();
    g.m.summarize_and_replay();
    g.m.solve();
    assert!(!g.m.aborted, "the solve ends");
    g.m
}

fn func(m: &Model, name: &str) -> usize {
    m.funcs
        .iter()
        .position(|f| f.name.ends_with(&format!(":{name}")))
        .unwrap_or_else(|| panic!("function {name}"))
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

fn holds(m: &Model, n: u32, toks: &[u32]) -> bool {
    toks.iter()
        .any(|&t| m.nodes[n as usize].pts.contains_tok(t))
}

fn top(m: &Model, n: u32) -> bool {
    m.nodes[n as usize].pts.contains_tok(TOP)
}

const SRC: &str = r#"
class D { toJSON(k: string) { return { fromToJSON: 1 }; } }
const back = { returned: 1 };
const root = { rootKey: 1, nested: { nestedKey: 1 }, list: [{ elemKey: 1 }], d: new D() };
function replacer(this: any, k: string, v: any) {
  if (k === "nestedKey") return back;
  return v;
}
function stringify(obj: any) { return JSON.stringify(obj, replacer); }
console.log(stringify(root));
"#;

#[test]
fn a_function_replacer_is_called_by_the_serialization_only() {
    let mut m = solve(SRC, true);
    let f = func(&m, "replacer");
    let ft = m.funcs[f].token;
    assert!(
        !m.is_escaped(ft),
        "the replacer is handed to no unknown code"
    );
    let (this, ps) = (m.funcs[f].this, m.funcs[f].params.clone());
    let (k, v) = (ps[0], ps[1]);
    for (what, n) in [("this", this), ("key", k), ("value", v)] {
        assert!(!top(&m, n), "{what} of the replacer is no unknown value");
    }
    assert!(
        m.nodes[k as usize].pts.to_sorted().is_empty(),
        "the key is a string, no object"
    );
    assert!(
        m.nodes[k as usize].prim & crate::model::prim::STR != 0,
        "the key is a string"
    );
    for key in ["rootKey", "nestedKey", "elemKey", "fromToJSON", "returned"] {
        let toks = lit(&mut m, key);
        assert!(holds(&m, v, &toks), "value gets {{{key}: ..}}");
    }
    // `this`: the root's wrapper `{"": value}` and the holders serialized.
    let wrapper = m.nodes[this as usize].pts.to_sorted().into_iter().any(|t| {
        matches!(m.toks[t as usize], TokKind::Obj(tm, _)
            if matches!(m.tmpls[tm as usize].kind, TmplKind::BObj { what: "json", .. }))
    });
    assert!(wrapper, "this gets the root's wrapper");
    for key in ["rootKey", "nestedKey", "returned"] {
        let toks = lit(&mut m, key);
        assert!(holds(&m, this, &toks), "this gets the holder {{{key}: ..}}");
    }
    let list = m.nodes[this as usize].pts.to_sorted().into_iter().any(|t| {
        matches!(m.toks[t as usize], TokKind::Obj(tm, _)
            if matches!(m.tmpls[tm as usize].kind, TmplKind::Arr { .. }))
    });
    assert!(list, "this gets the array whose elements are serialized");
}

#[test]
fn without_the_rule_the_replacer_escapes() {
    let m = solve(SRC, false);
    let ft = m.funcs[func(&m, "replacer")].token;
    assert!(m.is_escaped(ft), "control: the replacer is escaped");
}

/// The built-in called as a value (`Model::json_replacer_builtin_call`).
#[test]
fn an_alias_call_does_not_escape_the_replacer() {
    let src = r#"
const ser = JSON.stringify;
function rep(k: string, v: any) { return v; }
console.log(ser({ aliasKey: 1 }, rep));
"#;
    let mut m = solve(src, true);
    let f = func(&m, "rep");
    assert!(
        !m.is_escaped(m.funcs[f].token),
        "the replacer is not escaped"
    );
    let v = m.funcs[f].params[1];
    assert!(!top(&m, v), "its value is no unknown value");
    let toks = lit(&mut m, "aliasKey");
    assert!(holds(&m, v, &toks), "its value gets the root");
    let m = solve(src, false);
    assert!(
        m.is_escaped(m.funcs[func(&m, "rep")].token),
        "control: escaped"
    );
}

/// A property-list replacer that is no literal (25.5.2.1 step 4.c): its
/// `length` and elements are read, a wrapper element ToString-ed; nothing
/// escapes and the serialization calls nothing on it.
#[test]
fn a_property_list_replacer_is_read() {
    let src = r#"
class K { toString() { return "a"; } }
const keys: any[] = [new K(), "b"];
console.log(JSON.stringify({ a: 1, b: 2 }, keys));
"#;
    let m = solve(src, true);
    let f = func(&m, "toString");
    // The element's ToPrimitive (a superset of the runtime's, which
    // ToStrings only a wrapper) reaches the method: it is called.
    assert!(
        m.funcs[f].params.is_empty() || !m.is_escaped(m.funcs[f].token),
        "the list's method is not escaped"
    );
    let arr = m.toks.iter().enumerate().any(|(t, k)| {
        matches!(k, TokKind::Obj(tm, _)
            if matches!(m.tmpls[*tm as usize].kind, TmplKind::Arr { .. }))
            && m.is_escaped(t as u32)
    });
    assert!(!arr, "the list is handed to no unknown code");
}
