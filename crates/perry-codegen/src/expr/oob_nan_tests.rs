//! R-OOB-NAN (`expr::oob_nan`), checked on the emitted IR.
//!
//! What must hold:
//! 1. `h[i] + g[j]` and `h[i] + 1` over typed-array parameters of every
//!    integer kind lower to one `fadd` on the hot arms: the reads are in number
//!    form (NaN out of bounds), no `js_number_coerce` anywhere, and the generic
//!    add helper only on the arm a cold read selects when it was no Number;
//! 2. `h[i] < g[j]` is one ordered `fcmp`, the relational helper only on that
//!    same cold selection, and no generic relational sequence;
//! 3. a consumer that is no ToNumber consumer (`h[i] + ""`) is untouched.
use crate::compile_module;
use perry_hir::types::Type;
use perry_hir::{BinaryOp, CompareOp, Expr, Function, Module, ModuleInitKind, Param, Stmt};

const INT_KINDS: [&str; 7] = [
    "Int8Array",
    "Uint8Array",
    "Uint8ClampedArray",
    "Int16Array",
    "Uint16Array",
    "Int32Array",
    "Uint32Array",
];

fn param(id: u32, name: &str, ty: Type) -> Param {
    Param {
        byte_offset: 0,
        id,
        name: name.to_string(),
        ty,
        default: None,
        decorators: Vec::new(),
        is_rest: false,
        arguments_object: None,
    }
}

fn function(id: u32, name: &str, params: Vec<Param>, body: Vec<Stmt>) -> Function {
    Function {
        byte_offset: 0,
        id,
        name: name.to_string(),
        type_params: Vec::new(),
        params,
        return_type: Type::Any,
        body,
        is_async: false,
        is_generator: false,
        is_strict: true,
        is_exported: true,
        captures: Vec::new(),
        decorators: Vec::new(),
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    }
}

fn read(object: u32, index: u32) -> Expr {
    Expr::IndexGet {
        element_offset: 0,
        byte_offset: 0,
        byte_end: 0,
        object: Box::new(Expr::LocalGet(object)),
        index: Box::new(Expr::LocalGet(index)),
    }
}

fn add(left: Expr, right: Expr) -> Expr {
    Expr::Binary {
        op: BinaryOp::Add,
        left: Box::new(left),
        right: Box::new(right),
        byte_offset: 0,
    }
}

/// `f(h: kind_h, g: kind_g, i: number, j: number) { return <expr> }`.
fn module(kind_h: &str, kind_g: &str, expr: Expr) -> Module {
    let mut m = Module::new("oob_nan.ts");
    m.functions = vec![function(
        10,
        "f",
        vec![
            param(1, "h", Type::Named(kind_h.to_string())),
            param(2, "g", Type::Named(kind_g.to_string())),
            param(3, "i", Type::Number),
            param(4, "j", Type::Number),
        ],
        vec![Stmt::Return(Some(expr), 0)],
    )];
    m.init_kind = ModuleInitKind::Eager;
    m
}

fn ir(module: &Module) -> String {
    String::from_utf8(
        compile_module(module, super::class_field_barrier_tests::ir_opts())
            .expect("module compiles"),
    )
    .expect("LLVM IR should be UTF-8")
}

/// The largest definition of `f` (the one carrying the lowered statements).
fn body(ir: &str) -> &str {
    ir.split("\ndefine")
        .filter(|f| {
            f.lines()
                .next()
                .is_some_and(|head| head.contains("@perry_fn_") && (head.contains("__f(") || head.contains("__f$")))
        })
        .max_by_key(|f| f.len())
        .unwrap_or_else(|| panic!("no function f in IR:\n{ir}"))
}

/// The text of the basic block whose label starts with `label`.
fn block<'a>(f: &'a str, label: &str) -> &'a str {
    let start = f
        .find(&format!("\n{label}"))
        .unwrap_or_else(|| panic!("no block {label}:\n{f}"));
    let rest = &f[start + 1..];
    let end = rest[1..].find("\n\n").map_or(rest.len(), |e| e + 1);
    &rest[..end]
}

fn assert_number_form(f: &str, what: &str, helper: &str) {
    assert!(f.contains("oobnan.fast"), "{what}: no number-form consumer:\n{f}");
    assert!(
        !f.contains("@js_number_coerce("),
        "{what}: a coercion call is left (it dirties hoisted proofs):\n{f}"
    );
    assert!(
        f.contains("0x7FF8000000000000"),
        "{what}: no NaN out-of-bounds arm:\n{f}"
    );
    let generic = block(f, "oobnan.generic");
    assert!(
        generic.contains(helper),
        "{what}: the exotic arm must keep the generic helper {helper}:\n{generic}"
    );
    assert_eq!(
        f.matches(helper).count(),
        generic.matches(helper).count(),
        "{what}: {helper} outside the exotic arm:\n{f}"
    );
}

#[test]
fn element_sum_of_every_integer_kind_is_one_fadd() {
    for kind in INT_KINDS {
        let text = ir(&module(kind, "Int32Array", add(read(1, 3), read(2, 4))));
        let f = body(&text);
        assert_number_form(f, &format!("{kind} h[i] + g[j]"), "@js_dynamic_string_or_number_add(");
        assert!(block(f, "oobnan.fast").contains("fadd double"), "{kind}: no fadd:\n{f}");

        let text = ir(&module(kind, kind, add(read(1, 3), Expr::Integer(1))));
        let f = body(&text);
        assert_number_form(f, &format!("{kind} h[i] + 1"), "@js_dynamic_string_or_number_add(");
    }
}

#[test]
fn element_compare_is_one_ordered_fcmp() {
    let cmp = Expr::Compare {
        byte_offset: 0,
        op: CompareOp::Lt,
        left: Box::new(read(1, 3)),
        right: Box::new(read(2, 4)),
    };
    let text = ir(&module("Uint8Array", "Uint32Array", cmp));
    let f = body(&text);
    assert_number_form(f, "h[i] < g[j]", "@js_rel_lt(");
    assert!(block(f, "oobnan.fast").contains("fcmp olt"), "no ordered fcmp:\n{f}");
    assert!(!f.contains("relnum."), "the generic relational sequence is still emitted:\n{f}");
}

#[test]
fn string_concat_of_an_element_is_untouched() {
    let text = ir(&module("Uint8Array", "Uint8Array", add(read(1, 3), Expr::String(String::new()))));
    let f = body(&text);
    assert!(!f.contains("oobnan."), "h[i] + \"\" must keep undefined:\n{f}");
}
