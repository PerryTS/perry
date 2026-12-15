//! EE-ONCE: a once wrapper's removal of itself reads only the wrapper's own
//! parts, so it is modeled once per wrapper (`builtins::once_removal`), not
//! once per call that reaches the wrapper.

/// Nodes of the solved model of `wrappers` once listeners on one program
/// emitter, `removeListener` watched by one of them, and `emits` emit sites.
fn nodes(wrappers: usize, emits: usize) -> usize {
    let mut src = String::from(
        "const { EventEmitter } = require(\"node:events\");\n\
         const P: any = EventEmitter.prototype;\n\
         const x: any = { _events: {}, on: P.on, once: P.once, emit: P.emit,\n\
           removeListener: P.removeListener };\n\
         x.once(\"removeListener\", () => {});\n",
    );
    for i in 0..wrappers {
        src += &format!("x.once(\"e\" + Math.random(), () => {{ console.log({i}); }});\n");
    }
    for i in 0..emits {
        src += &format!("x.emit(\"e\" + Math.random(), {i});\n");
    }
    let ast = Box::leak(Box::new(
        perry_parser::parse_typescript(&src, "t.ts").unwrap(),
    ));
    let hir = Box::leak(Box::new(perry_hir::lower_module(ast, "t", "t.ts").unwrap()));
    let mut g = crate::r#gen::Gen::new(vec![("t.ts", &*hir)], false, false);
    g.m.max_work = 50_000_000;
    g.register_all();
    g.link_exports();
    g.walk_all();
    g.feed_parent_values();
    g.m.summarize_and_replay();
    g.m.solve();
    assert!(!g.m.once_wraps.is_empty(), "the once wrappers are modeled");
    assert!(
        g.m.once_wraps.iter().all(|w| w.removal.is_some()),
        "every wrapper is called and removes itself"
    );
    g.m.nodes.len()
}

#[test]
fn an_emit_site_does_not_rebuild_each_wrapper_s_removal() {
    let n = nodes(10, 6);
    // Per call of a wrapper: more than a million. Per wrapper: 12k.
    assert!(n < 50_000, "{n} nodes");
}
