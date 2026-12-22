//! A boxed parameter's cell allocation can collect, so every incoming
//! parameter is a bound root before it: under `--platform bun` the caller's
//! frame is popped before a tail call (`inprocess::tail_calls`), and nothing
//! else roots the later arguments.

use crate::compile_module;
use crate::testing::NativeRootsPin;

#[test]
fn parameters_are_bound_before_a_boxed_parameter_allocates_its_cell() {
    let _pin = NativeRootsPin::shadow();
    let source = r#"
export function callee(a: number, keep: { v: string }): number {
  const inc = () => { a++; };
  inc();
  return a + keep.v.length;
}
"#;
    let ast = perry_parser::parse_typescript(source, "cells.ts").unwrap();
    let hir = perry_hir::lower_module(&ast, "cells", "cells.ts").unwrap();
    let opts = crate::expr::class_field_barrier_tests::ir_opts();
    let ir = String::from_utf8(compile_module(&hir, opts).unwrap()).unwrap();
    let body = ir
        .split("\ndefine ")
        .find(|f| {
            f.lines()
                .next()
                .is_some_and(|l| l.contains("@perry_fn_cells__callee("))
        })
        .unwrap_or_else(|| panic!("no `callee` in:\n{ir}"));
    let lines: Vec<&str> = body.lines().collect();
    let cell = lines
        .iter()
        .position(|l| l.contains("js_box_alloc_bits"))
        .unwrap_or_else(|| panic!("`a` is not boxed:\n{body}"));
    let binds: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter(|(_, l)| l.contains("call void @js_shadow_slot_bind"))
        .map(|(i, _)| i)
        .collect();
    assert!(
        binds.iter().filter(|&&i| i < cell).count() >= 2,
        "both parameters must be bound roots before the cell allocation:\n{body}"
    );
}
