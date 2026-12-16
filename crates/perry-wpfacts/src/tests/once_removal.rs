//! EE-ONCE: a once wrapper's removal of itself reads only the wrapper's own
//! parts, so it is modeled once per wrapper (`builtins::once_removal`), not
//! once per call that reaches the wrapper. An emitter's `_events` object is
//! modeled once too (`builtins::fresh_events`), not once per listener change.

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
    let m = solved(&src);
    assert!(!m.once_wraps.is_empty(), "the once wrappers are modeled");
    assert!(
        m.once_wraps.iter().all(|w| w.removal.is_some()),
        "every wrapper is called and removes itself"
    );
    m.nodes.len()
}

fn solved(src: &str) -> crate::model::Model {
    let ast = Box::leak(Box::new(
        perry_parser::parse_typescript(src, "t.ts").unwrap(),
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
    g.m
}

#[test]
fn an_emit_site_does_not_rebuild_each_wrapper_s_removal() {
    let n = nodes(10, 6);
    // Per call of a wrapper: more than a million. Per wrapper: 12k.
    assert!(n < 50_000, "{n} nodes");
}

/// Solver work of `sites` listener changes on one program emitter.
fn work(sites: usize) -> u64 {
    let mut src = String::from(
        "const { EventEmitter } = require(\"node:events\");\n\
         const P: any = EventEmitter.prototype;\n\
         const x: any = { _events: {}, on: P.on, removeListener: P.removeListener };\n\
         const f = () => {};\n",
    );
    for i in 0..sites {
        src += &format!("x.on(\"e\" + Math.random(), () => {{ console.log({i}); }});\n");
        src += "x.removeListener(\"e\" + Math.random(), f);\n";
    }
    solved(&src).work.get()
}

#[test]
fn an_emitter_has_one_event_map() {
    let n = work(40);
    // One map per listener change: 895k. One per emitter: 549k.
    assert!(n < 700_000, "{n} steps");
}
