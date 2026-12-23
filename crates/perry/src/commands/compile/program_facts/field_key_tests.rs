//! A class field whose computed key is a constant string is a named field
//! (`perry_codegen::name_computed_class_fields`, run before the facts): it
//! holds its slot and ends no birth order (R-FIELD-KEY-CUT).

fn layout(key: &str) -> (bool, bool, Vec<Option<u32>>) {
    let source = format!(
        r#"const K = "ck"; const J = "c" + "k"; const sy = Symbol("s");
        class A {{ a: any = 1; [{key}]: any = 5; b: any = 2; constructor() {{ this.x = 1; }} }}
        const n: any = new A(); console.log(n.a, n.ck, n.b, n.x);"#
    );
    let ast = perry_parser::parse_typescript(&source, "keys.ts").unwrap();
    let mut hir = perry_hir::lower_module(&ast, "keys", "keys.ts").unwrap();
    perry_codegen::name_computed_class_fields(&mut hir);
    let pf = perry_wpfacts::compute(
        &[("keys.ts".into(), &hir)],
        &perry_wpfacts::FactsConfig::default(),
    );
    let t = pf
        .templates
        .iter()
        .find(|t| t.display.ends_with(":A"))
        .expect("A");
    let slot = |k: &str| t.fields.iter().find(|f| f.key == k).and_then(|f| f.slot);
    (
        t.birth_cut,
        t.fixed_layout,
        ["a", "ck", "b", "x"].map(slot).to_vec(),
    )
}

#[test]
fn a_constant_string_key_keeps_the_whole_layout() {
    for key in ["\"ck\"", "`ck`", "K", "J", "\"c\" + \"k\""] {
        assert_eq!(
            layout(key),
            (false, true, vec![Some(0), Some(1), Some(2), Some(3)]),
            "{key}"
        );
    }
}

#[test]
fn any_other_key_ends_the_known_slots() {
    for key in [
        "sy",
        "Symbol.iterator",
        "1",
        "\"1\"",
        "\"__proto__\"",
        "String(1)",
    ] {
        assert_eq!(
            layout(key),
            (true, false, vec![Some(0), None, None, None]),
            "{key}"
        );
    }
}
