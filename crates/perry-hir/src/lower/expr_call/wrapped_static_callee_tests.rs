//! A built-in static called through parentheses or a TS-only wrapper keeps its receiver.
//! Behaviour against node lives in the parity case `test_wrapped_builtin_static_calls`.

fn hir(src: &str) -> String {
    let src = src.to_string();
    std::thread::Builder::new()
        .stack_size(32 * 1024 * 1024)
        .spawn(move || {
            let mut cache = perry_diagnostics::SourceCache::new();
            let parsed =
                perry_parser::parse_typescript_with_cache(&src, "wrapped_static.ts", &mut cache)
                    .expect("parse should succeed");
            let module = crate::lower_module(&parsed.module, "test", "wrapped_static.ts")
                .expect("lower should succeed");
            format!("{module:?}")
        })
        .expect("spawn lower thread")
        .join()
        .expect("lower thread panicked")
}

fn keeps_receiver(call: &str, namespace: &str) -> bool {
    hir(&format!("export const r = {call};")).contains(&format!(
        "callee: PropertyGet {{ object: PropertyGet {{ object: GlobalGet(0), property: \"{namespace}\""
    ))
}

#[test]
fn a_wrapped_static_callee_keeps_its_namespace() {
    for (call, namespace) in [
        ("(Array.isArray as any)()", "Array"),
        ("(Array.isArray)([])", "Array"),
        ("Array.isArray!([])", "Array"),
        ("(Array.isArray satisfies any)([])", "Array"),
        ("(Math.max as any)(1, 2)", "Math"),
        ("(JSON.stringify as any)([1])", "JSON"),
        ("(Reflect.ownKeys as any)({})", "Reflect"),
        ("(Date.now as any)()", "Date"),
        ("(Array.of<number>)(1, 2)", "Array"),
        ("(Object.values<number> as any)({})", "Object"),
    ] {
        assert!(keeps_receiver(call, namespace), "{call}");
    }
}

#[test]
fn a_module_function_shadowing_the_namespace_keeps_its_binding() {
    let out = hir("function JSON() {}\nexport const r = (JSON.stringify as any)([1]);");
    assert!(!out.contains("object: GlobalGet(0), property: \"JSON\""));
}

#[test]
fn an_unwrapped_static_call_keeps_its_intrinsic() {
    assert!(hir("export const r = Array.isArray([]);").contains("ArrayIsArray"));
    assert!(hir("(console.log as any)(1);").contains("object: GlobalGet(0), property: \"log\""));
}

/// `Math.parseInt` is no static of `Math`: the collapsed callee would name the
/// global `parseInt`, so the call keeps its receiver.
#[test]
fn a_global_name_called_on_a_namespace_keeps_the_namespace() {
    for (call, namespace) in [
        ("Math.parseInt(\"1\")", "Math"),
        ("JSON.isNaN(1)", "JSON"),
        ("Reflect.parseInt(\"1\")", "Reflect"),
    ] {
        assert!(keeps_receiver(call, namespace), "{call}");
    }
    let number = hir("export const r = Number.parseInt(\"1\");");
    assert!(!number.contains("property: \"Number\""), "{number}");
}
