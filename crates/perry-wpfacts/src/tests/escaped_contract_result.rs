fn check_result_escape(summarized: bool) {
    use crate::{r#gen::Gen, model::TokKind};
    let source = "function F() { return { payload: 1 }; } const api = { F };";
    let ast = perry_parser::parse_typescript(source, "owner.ts").unwrap();
    let hir = perry_hir::lower_module(&ast, "owner", "owner.ts").unwrap();
    let mut g = Gen::new(vec![("owner.ts", &hir)], false, false);
    g.m.max_work = 50_000_000;
    g.register_all();
    g.link_exports();
    g.walk_all();
    let f =
        g.m.funcs
            .iter()
            .position(|f| f.name.ends_with(":F"))
            .unwrap() as u32;
    g.m.funcs[f as usize].no_summary = !summarized;
    g.m.summarize_and_replay();
    g.m.solve();
    assert_eq!(g.m.summarized(f), summarized, "both solver paths must run");
    let payload = g.m.atom("payload");
    let result =
        g.m.tmpls
            .iter()
            .position(|t| t.birth_keys.contains(&payload))
            .unwrap() as u32;
    let escaped = |m: &crate::model::Model| m.tmpl_toks(result).iter().any(|&t| m.is_escaped(t));
    assert!(!escaped(&g.m), "the result starts local");
    let holder = g.m.atom("F");
    let api =
        g.m.tmpls
            .iter()
            .position(|t| t.birth_keys.contains(&holder))
            .unwrap() as u32;
    let api = g.m.tok(TokKind::Obj(api, crate::model::NO_CTX));
    let unknown = g.m.reason("passed to a call of an unknown function value");
    // That code can call api.F(), retain the object, and add/delete fields.
    g.m.escape(api, unknown);
    g.m.solve();
    assert!(!g.m.aborted);
    assert!(
        escaped(&g.m),
        "unknown code retains the result (summarized={summarized})"
    );
}

#[test]
fn unknown_code_keeps_the_result_of_a_function_held_in_an_object() {
    for summarized in [false, true] {
        check_result_escape(summarized);
    }
}
