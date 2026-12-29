//! `owner_writes::OwnerWrites`: one answer per template while the model is
//! borrowed, a new one after the model changed.

use crate::owner_writes::OwnerWrites;

/// A computed-key store under keys `keys` onto an array, solved.
fn with_solved(keys: &str, check: impl FnOnce(&mut crate::r#gen::Gen<'_>, u32)) {
    let src = format!(
        "function put(a: any, k: any) {{ a[k] = 1; }}\n\
         const a: any = new Uint32Array(16);\n\
         for (const k of {keys}) put(a, k);\n\
         console.log(a.length);\n"
    );
    let ast = perry_parser::parse_typescript(&src, "t.ts").unwrap();
    let hir = perry_hir::lower_module(&ast, "t", "t.ts").unwrap();
    let mut g = crate::r#gen::Gen::new(vec![("t.ts", &hir)], false, false);
    g.register_all();
    g.link_exports();
    g.walk_all();
    g.feed_parent_values();
    g.m.summarize_and_replay();
    g.m.solve();
    assert!(!g.m.aborted);
    let tm =
        *g.m.ta_elem
            .keys()
            .next()
            .expect("the typed array's template");
    check(&mut g, tm);
}

#[test]
fn a_question_after_a_model_change_is_answered_anew() {
    with_solved("[1, 2]", |g, tm| {
        let writes = OwnerWrites::new(&g.m);
        assert!(!writes.written(tm));
        assert!(!writes.written(tm), "the remembered answer");
        // The model can change only once no memo borrows it: with a later use
        // of `writes` this line does not compile.
        g.m.tmpls[tm as usize].named_writes = true;
        assert!(OwnerWrites::new(&g.m).written(tm));
    });
}

/// Rule R-SEAL-NAME: nothing on the chain declares the name, so the store
/// takes nothing from the array's metadata.
#[test]
fn a_store_under_a_name_nothing_declares_keeps_the_metadata() {
    with_solved("[\"x\", \"y\"]", |g, tm| {
        let writes = OwnerWrites::new(&g.m);
        assert!(!writes.written(tm));
        assert!(!writes.written(tm), "the remembered answer");
    });
}
