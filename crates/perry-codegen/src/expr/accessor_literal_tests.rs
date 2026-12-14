//! R-LIT-ACCESSOR: which literals with accessors are born with their final
//! key list, and which keep the source-ordered builder.

use crate::compile_module;

fn ir(src: &str) -> String {
    let ast = perry_parser::parse_typescript(src, "main.ts").unwrap();
    let m = perry_hir::lower_module(&ast, "main.ts", "main.ts").unwrap();
    let opts = crate::CompileOptions {
        emit_ir_only: true,
        output_type: "executable".into(),
        target: Some("x86_64-unknown-linux-gnu".into()),
        program_layouts: std::sync::Arc::new(crate::layout_families::compute(
            [("main.ts", &m)],
            true,
            &Default::default(),
        )),
        ..Default::default()
    };
    String::from_utf8(compile_module(&m, opts).unwrap()).expect("LLVM IR should be UTF-8")
}

fn calls(ir: &str, name: &str) -> usize {
    ir.lines()
        .filter(|l| !l.starts_with("declare") && l.contains(&format!("@{name}(")))
        .count()
}

#[test]
fn static_key_accessor_literal_is_born_with_its_keys() {
    let ir = ir(r#"
let n = 0;
function make(a: any) {
  return { a, get x() { return n; }, b: a + 1, set x(v: any) { n = v; }, get y() { return 2; } };
}
console.log(Object.keys(make(1)));
"#);
    assert_eq!(calls(&ir, "js_object_alloc_literal_key_attrs"), 1, "{ir}");
    // get x, set x, get y: one store per definition, one accessor per key.
    assert_eq!(calls(&ir, "js_object_literal_store_accessor"), 3, "{ir}");
    assert!(
        ir.contains("c\"a\\00x\\00b\\00y\\00"),
        "keys in source order: {ir}"
    );
    assert!(ir.contains("c\"dbdg"), "kinds per key: {ir}");
}

#[test]
fn computed_key_keeps_the_builder() {
    let ir = ir(r#"
const k = String(Math.random());
const o = { a: 1, [k]: 2, get x() { return 1; } };
console.log(Object.keys(o));
"#);
    assert_eq!(calls(&ir, "js_object_alloc_literal_key_attrs"), 0, "{ir}");
}

#[test]
fn data_key_repeating_an_accessor_keeps_the_builder() {
    let ir = ir(r#"
const o = { get x() { return 1; }, x: 2 };
const p = { x: 2, get x() { return 1; } };
console.log(o.x, p.x);
"#);
    assert_eq!(calls(&ir, "js_object_alloc_literal_key_attrs"), 0, "{ir}");
}

#[test]
fn proto_and_index_keys_keep_the_builder() {
    let ir = ir(r#"
const o = { __proto__: null, get x() { return 1; } };
const p = { 1: 2, get x() { return 1; } };
console.log(o.x, p.x);
"#);
    assert_eq!(calls(&ir, "js_object_alloc_literal_key_attrs"), 0, "{ir}");
}
