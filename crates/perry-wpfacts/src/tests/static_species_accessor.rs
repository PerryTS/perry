//! SPECIES-ACC (NXCONV3, 2026-11-29): a class accessor under a computed key
//! that names one property key is that key's accessor, `static` or not
//! (ECMA-262 15.4.4 MethodDefinitionEvaluation: DefinePropertyOrThrow of
//! the home object, the class object for `static`, under ToPropertyKey of
//! the key). A well-known symbol names one key (`@@__perry_wk_<name>`).
//! Next.js: `class ex extends Promise { static get [Symbol.species]() {
//! return Promise } }` ran as unknown code on base, escaped, and gave the
//! class object's any-key field ⊤ (escaped_beside_top, the first ⊤).
use super::*;
use crate::model::TokKind;

struct Solved {
    f: Vec<Vec<String>>,
    tops: Vec<String>,
    getters_escaped: Vec<(String, bool)>,
}

fn solve(src: &str) -> Solved {
    let path = "m.ts";
    let ast = Box::leak(Box::new(perry_parser::parse_typescript(src, path).unwrap()));
    let hir = perry_hir::lower_module(ast, "m", path).unwrap();
    let hirs = vec![(path, &*Box::leak(Box::new(hir)))];
    let mut g = crate::r#gen::Gen::new(hirs, false, true);
    g.m.max_work = 50_000_000;
    g.register_all();
    g.link_exports();
    g.walk_all();
    g.feed_parent_values();
    g.m.summarize_and_replay();
    g.m.solve();
    let m = &g.m;
    let f = m
        .funcs
        .iter()
        .find(|f| f.name == "f" || f.name.ends_with(":f"))
        .expect("function f");
    let params = f
        .params
        .iter()
        .map(|&p| {
            m.nodes[p as usize]
                .pts
                .to_sorted()
                .into_iter()
                .map(|t| match m.toks[t as usize] {
                    TokKind::Top => "TOP".to_string(),
                    _ => m.tok_name(t),
                })
                .collect()
        })
        .collect();
    let getters_escaped = m
        .funcs
        .iter()
        .filter(|f| f.name.contains("__computed_"))
        .map(|f| (f.name.clone(), m.is_escaped(f.token)))
        .collect();
    Solved {
        f: params,
        tops: m.top_vals.keys().cloned().collect(),
        getters_escaped,
    }
}

const SRC: &str = "class P extends Promise<any> {\n\
    static get [Symbol.species]() { return Promise; }\n\
    }\n\
    class Q { get [Symbol.toStringTag]() { return \"Q\"; } }\n\
    function f(a: any, b: any, c: any, d: any) {}\n\
    const q = new Q();\n\
    f((P as any)[Symbol.species], (P as any).other, (q as any).other, Promise);\n";

/// The static `[Symbol.species]` getter and the instance
/// `[Symbol.toStringTag]` getter are named accessors: neither runs as
/// unknown code, no ⊤ is created for them, `P[Symbol.species]` is the
/// getter's `Promise`, and another key read on `P` or a `Q` is no ⊤.
#[test]
fn wk_symbol_class_accessors_are_named() {
    let s = solve(SRC);
    assert!(
        !s.tops.iter().any(|t| t.contains("computed")),
        "computed-key accessor ⊤: {:?}",
        s.tops
    );
    assert_eq!(s.getters_escaped.len(), 2, "{:?}", s.getters_escaped);
    for (name, esc) in &s.getters_escaped {
        assert!(!esc, "{name} escaped");
    }
    // The getter's `Promise` reaches the read; the solve also keeps the
    // inherited `Promise[@@species]` (it returns its receiver, `P`) beside it.
    assert!(
        s.f[3].iter().all(|t| s.f[0].contains(t)) && !s.f[0].contains(&"TOP".to_string()),
        "species {:?} vs Promise {:?}",
        s.f[0],
        s.f[3]
    );
    assert!(!s.f[1].contains(&"TOP".to_string()), "P.other {:?}", s.f[1]);
    assert!(!s.f[2].contains(&"TOP".to_string()), "q.other {:?}", s.f[2]);
}
