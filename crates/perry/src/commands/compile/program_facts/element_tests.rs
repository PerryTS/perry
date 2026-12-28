//! Projection of element and array proofs into codegen.
use super::*;
use perry_hir::{Expr, Stmt};

#[test]
fn array_projection_uses_the_control_of_the_analyzed_program() {
    use perry_wpfacts::{ArrRep, BindingFacts, ElemRep, ModuleBindings, ProgramFacts, Rep};

    let mut facts = ProgramFacts::default();
    facts.module_paths.push("array.ts".into());
    let mut bindings = ModuleBindings::default();
    for (id, elem) in [(7, ElemRep::I32), (8, ElemRep::Boxed)] {
        bindings.locals.push((
            id,
            BindingFacts {
                rep: Rep::Arr(ArrRep {
                    elem,
                    noptr: elem == ElemRep::I32,
                    ..Default::default()
                }),
                ..Default::default()
            },
        ));
    }
    facts.bindings.push(bindings);

    for (control, at_rest, noptr) in [
        (None, false, false),
        (Some("restrep"), true, false),
        (Some("noptr"), false, true),
        (None, false, false),
    ] {
        facts.sabotage = control.map(str::to_owned);
        let out = elision_for(&facts, "array.ts", &|_, _, _, _, _| None);
        let array = |id| match out.local_reps.get(&id) {
            Some(perry_codegen::FactsRep::Arr(rep)) => *rep,
            _ => panic!("missing array {id}"),
        };
        assert_eq!((array(7).at_rest, array(7).noptr), (at_rest, true));
        assert_eq!((array(8).at_rest, array(8).noptr), (false, noptr));
    }
}

fn clear_element_identity(expr: &mut Expr) {
    match expr {
        Expr::IndexGet { element_offset, .. }
        | Expr::IndexSet { element_offset, .. }
        | Expr::IndexUpdate { element_offset, .. }
        | Expr::PutValueSet { element_offset, .. } => *element_offset = 0,
        _ => {}
    }
    perry_hir::walker::walk_expr_children_mut(expr, &mut clear_element_identity);
}

#[test]
fn product_element_identity_preserves_codegen_facts() {
    let source = r#"const recv: any = { value: 1 };
        const key: any = "value";
        recv[key]; recv[key] = 2; recv[key](); recv[key]++;
        recv.value;"#;
    let ast = perry_parser::parse_typescript(source, "product.ts").unwrap();
    let hir = perry_hir::lower_module(&ast, "product", "product.ts").unwrap();
    let mut before = hir.clone();
    for stmt in &mut before.init {
        match stmt {
            Stmt::Expr(expr) => clear_element_identity(expr),
            Stmt::Let {
                init: Some(expr), ..
            } => clear_element_identity(expr),
            _ => {}
        }
    }
    assert_eq!(
        perry_hir::stable_hash::hash_module(&hir),
        perry_hir::stable_hash::hash_module(&before)
    );
    let cfg = perry_wpfacts::FactsConfig::default();
    let old = perry_wpfacts::compute(&[("product.ts".into(), &before)], &cfg);
    let new = perry_wpfacts::compute(&[("product.ts".into(), &hir)], &cfg);
    assert!(new.elements.iter().any(|e| e.byte_offset != 0));
    assert!(old.elements.iter().all(|e| e.byte_offset == 0));
    assert_eq!(format!("{:?}", old.sites), format!("{:?}", new.sites));
    assert_eq!(old.stats.work, new.stats.work);
    assert_eq!(old.stats.pops, new.stats.pops);
    assert_eq!(old.stats.constraints, new.stats.constraints);
    // The facts keyed by `element_offset` exist only with element identity:
    // an element site with offset 0 has no key (P3 B1 59925ca54d
    // `number_element_reads`, #14537 91a26fd9c9 `primitive_elements`, ...).
    // Without identity each is empty; with it, each key is an element site
    // of the program. Every other codegen fact is equal.
    let mut sites = std::collections::BTreeSet::new();
    let mut with_identity = hir.clone();
    for stmt in &mut with_identity.init {
        if let Stmt::Expr(expr)
        | Stmt::Let {
            init: Some(expr), ..
        } = stmt
        {
            element_offsets(expr, &mut sites);
        }
    }
    let (old_elision, old_keys) =
        take_element_keyed(elision_for(&old, "product.ts", &|_, _, _, _, _| None));
    let (new_elision, new_keys) =
        take_element_keyed(elision_for(&new, "product.ts", &|_, _, _, _, _| None));
    assert!(
        old_keys.is_empty(),
        "element facts without element identity: {old_keys:?}"
    );
    assert!(
        new_keys.iter().all(|k| sites.contains(k)),
        "element facts {new_keys:?} keyed by no element site of {sites:?}"
    );
    assert_eq!(old_elision, new_elision);
    assert_eq!(old.digest_for("product.ts"), new.digest_for("product.ts"));
}

fn element_offsets(expr: &mut Expr, out: &mut std::collections::BTreeSet<u32>) {
    match expr {
        Expr::IndexGet { element_offset, .. }
        | Expr::IndexSet { element_offset, .. }
        | Expr::IndexUpdate { element_offset, .. }
        | Expr::PutValueSet { element_offset, .. }
            if *element_offset != 0 =>
        {
            out.insert(*element_offset);
        }
        _ => {}
    }
    perry_hir::walker::walk_expr_children_mut(expr, &mut |e| element_offsets(e, out));
}

/// The elision facts with every map keyed by `element_offset` emptied, and
/// the keys those maps held.
fn take_element_keyed(
    mut e: perry_codegen::ElisionFacts,
) -> (perry_codegen::ElisionFacts, std::collections::BTreeSet<u32>) {
    use std::mem::take;
    let mut keys = std::collections::BTreeSet::new();
    keys.extend(take(e.element_reads.rows_mut()).into_keys());
    keys.extend(take(e.number_element_reads.rows_mut()).into_keys());
    keys.extend(take(&mut e.int32_element_reads).iter().copied());
    keys.extend(take(e.element_floors.rows_mut()).into_keys());
    keys.extend(take(e.element_keys.rows_mut()).into_keys());
    keys.extend(take(e.key_signs.rows_mut()).into_keys());
    keys.extend(take(e.wide_keys.rows_mut()).into_keys());
    keys.extend(take(&mut e.inbounds_stores).iter().copied());
    keys.extend(take(e.inbounds_reads.rows_mut()).into_keys());
    keys.extend(take(e.rest_reads.rows_mut()).into_keys());
    keys.extend(take(e.rest_writes.rows_mut()).into_keys());
    keys.extend(take(&mut e.quiet_elements).iter().copied());
    keys.extend(take(&mut e.quiet_ta_store_keys).iter().copied());
    keys.extend(take(&mut e.numeric_ta_store_keys).iter().copied());
    keys.extend(take(e.ta_elements.rows_mut()).into_keys());
    keys.extend(take(&mut e.primitive_elements).iter().copied());
    (e, keys)
}
