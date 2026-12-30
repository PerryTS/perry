//! What a WASI module's text says about roots: no shadow stack, a poll in every
//! loop that allocates, and the marks `inprocess/stack_stores.rs` reads.

const SRC: &str = r#"
export function keep(make: any, o: any): any {
    const made = make();
    return [made, o.x, make()];
}
export function churn(n: number): any {
    let last: any = null;
    for (let i = 0; i < n; i++) last = { i, last };
    return last;
}
"#;

fn compile(target: &str) -> String {
    let ast = perry_parser::parse_typescript(SRC, "wasm32_roots.ts").unwrap();
    let hir = perry_hir::lower_module(&ast, "wasm32_roots", "wasm32_roots.ts").unwrap();
    let options = crate::CompileOptions {
        emit_ir_only: true,
        is_entry_module: true,
        target: Some(target.into()),
        ..Default::default()
    };
    String::from_utf8(crate::compile_module(&hir, options).unwrap()).unwrap()
}

fn shadow_stack(ir: &str) -> bool {
    ir.contains("js_shadow_") || ir.contains("__perry_shadow_")
}

fn polls(ir: &str) -> bool {
    ir.contains("call void @js_gc_loop_safepoint(")
}

#[test]
fn a_wasi_module_polls_and_has_no_shadow_stack() {
    let wasm = compile("wasm32-wasip2");
    assert!(!shadow_stack(&wasm));
    assert!(polls(&wasm));
    // The whole pipeline, with its last check of the module.
    let object = crate::linker::compile_ll_to_object(&wasm, Some("wasm32-wasip2")).unwrap();
    assert!(object.starts_with(b"\0asm"));
}

#[test]
fn the_shadow_lowering_and_a_native_module_differ() {
    {
        let _pin = crate::codegen::helpers::NativeRootsPin::shadow();
        assert!(shadow_stack(&compile("wasm32-wasip2")));
    }
    let native = compile("x86_64-unknown-linux-gnu");
    assert!(!shadow_stack(&native) && !polls(&native));
}

/// An adapter carries the mark of the sites it serves, and sites with and
/// without it do not share one.
#[test]
fn an_adapter_keeps_the_leaf_mark() {
    let ir = "declare i64 @js_array_length_leaf(i64)\n\
        define i64 @f(i64 %a) {\n\
        %x = call i64 @js_array_length_leaf(i64 %a) \"gc-leaf-function\"\n\
        %y = call i64 @js_array_length_leaf(i64 %a)\n  ret i64 %x\n}\n";
    let out = super::abi_adapt::adapt_runtime_abi(ir, &Default::default());
    let inner: Vec<_> = out
        .lines()
        .filter(|l| l.contains("call i64 @js_array_length_leaf("))
        .collect();
    assert_eq!(inner.len(), 2, "{out}");
    let marked = inner.iter().filter(|l| l.contains("gc-leaf-function"));
    assert_eq!(marked.count(), 1, "{out}");
}

/// Asking for the page states of an activation is no collection, so its operands stay in locals.
#[test]
fn the_class_states_are_a_leaf_on_wasi() {
    let ast = perry_parser::parse_typescript(SRC, "wasm32_roots.ts").unwrap();
    let hir = perry_hir::lower_module(&ast, "wasm32_roots", "wasm32_roots.ts").unwrap();
    let options = crate::CompileOptions {
        emit_ir_only: true,
        is_entry_module: true,
        target: Some("wasm32-wasip1".into()),
        gc_effects: std::sync::Arc::new(crate::GcEffects::wasi()),
        ..Default::default()
    };
    let ir = String::from_utf8(crate::compile_module(&hir, options).unwrap()).unwrap();
    let asks: Vec<_> = ir
        .lines()
        .filter(|l| l.contains("call ptr @js_pheap_states("))
        .collect();
    assert!(!asks.is_empty());
    assert!(
        asks.iter().all(|l| l.contains("gc-leaf-function")),
        "{asks:?}"
    );
}
