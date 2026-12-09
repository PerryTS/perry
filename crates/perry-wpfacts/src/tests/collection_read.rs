//! A collection's intrinsic members come from its own prototype chain.
use crate::builtins::tok_load;
use crate::model::{prim, Key, Native, TokKind};
use crate::r#gen::Gen;

#[test]
fn reads_resolve_on_the_concrete_collection_chain() {
    let ast = perry_parser::parse_typescript("", "t.ts").unwrap();
    let hir = perry_hir::lower_module(&ast, "t", "t.ts").unwrap();
    let mut g = Gen::new(vec![("t.ts", &hir)], false, false);
    g.register_all();
    let (set, _) = g.bobj(0, "Set");
    let (map, _) = g.bobj(0, "Map");
    let (weak, _) = g.bobj(0, "WeakSet");
    let m = &mut g.m;
    let get = Key::Named(m.atom("get"));
    let size = Key::Named(m.atom("size"));
    let inherited = Key::Named(m.atom("valueOf"));
    let mut read = |object, key| {
        let n = m.node_l("read");
        tok_load(m, object, key, n);
        n as usize
    };
    let set_any = read(set, Key::any());
    let set_get = read(set, get);
    let weak_size = read(weak, size);
    let set_size = read(set, size);
    let map_get = read(map, get);
    let value_of = read(set, inherited);
    m.solve();
    assert!(!m.aborted);
    let opaque = m.tok(TokKind::BuiltinFn(Native::Any));
    assert!(
        !m.nodes[set_any].pts.contains_tok(opaque),
        "computed Set read admitted an opaque function"
    );
    for n in [set_get, weak_size] {
        assert!(m.nodes[n].pts.is_empty());
        assert_eq!(m.nodes[n].prim, prim::UNDEF);
    }
    assert_eq!(m.nodes[set_size].prim, prim::NUM);
    for (n, identity) in [
        (set_any, "Set.prototype.has"),
        (map_get, "Map.prototype.get"),
        (value_of, "Object.prototype.valueOf"),
    ] {
        let f = m.tok(TokKind::BuiltinFn(Native::Member {
            identity,
            holder: None,
        }));
        // Rule R-FAM: under an unknown key the member is the family
        // summary that denotes it.
        let summarized = m.nodes[n].pts.to_sorted().into_iter().any(|t| {
            crate::builtins::summary_natives(&m, t).contains(&Native::Member {
                identity,
                holder: None,
            })
        });
        assert!(m.nodes[n].pts.contains_tok(f) || summarized, "{identity}");
    }
}
