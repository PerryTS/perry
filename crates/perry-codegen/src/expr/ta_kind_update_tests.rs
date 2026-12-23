//! R-TA-KIND-UPDATE (`typed_element::update_kind` / `emit_update_arm`): an
//! element update `x[k]++` / `x[k]--` whose receiver kind is selected lowers
//! to ONE kind-specialised arm (one bounds test, one element load at the
//! kind's width, one store of the stepped lane), with the generic steps as
//! the only exit. Before, a receiver the facts prove (a module const, a
//! field, an `any` binding: oxipng `observationHistogram[data[i]]++`) took
//! the four-call generic update, and a declared one the kind-dispatch arm.
use super::{body, field, function, get, holder, param};
use crate::codegen::{ElisionFacts, ProgramFactsView};
use crate::compile_module;
use perry_hir::types::Type;
use perry_hir::{BinaryOp, Expr, Module, ModuleInitKind, Stmt};

const SITE: u32 = 17;

/// (name, kind, element load type, element store type)
const KINDS: [(&str, u8, &str, &str); 9] = [
    ("Int8Array", 0, "i8", "i8"),
    ("Uint8Array", 1, "i8", "i8"),
    ("Int16Array", 2, "i16", "i16"),
    ("Uint16Array", 3, "i16", "i16"),
    ("Int32Array", 4, "i32", "i32"),
    ("Uint32Array", 5, "i32", "i32"),
    ("Float32Array", 6, "i32", "float"),
    ("Float64Array", 7, "i64", "double"),
    ("Uint8ClampedArray", 8, "i8", "i8"),
];

fn ir(module: &Module, kind: Option<u8>) -> String {
    let mut elision = ElisionFacts::default();
    if let Some(kind) = kind {
        elision.ta_elements.insert(SITE, kind);
    }
    let mut opts = crate::expr::class_field_barrier_tests::ir_opts();
    opts.program_facts = ProgramFactsView {
        elision: std::sync::Arc::new(elision),
        ..Default::default()
    };
    String::from_utf8(compile_module(module, opts).expect("module compiles"))
        .expect("LLVM IR should be UTF-8")
}

fn update(recv: Expr, op: BinaryOp, prefix: bool) -> Expr {
    Expr::IndexUpdate {
        object: Box::new(recv),
        index: Box::new(Expr::LocalGet(2)),
        op,
        prefix,
        strict: true,
        byte_offset: 0,
        byte_end: 0,
        element_offset: SITE,
    }
}

/// `up(b, j) { return b[j]++ }` (or `--b[j]`) with `b: ty`.
fn binding_module(ty: Type, op: BinaryOp, prefix: bool) -> Module {
    let mut m = Module::new("ta_kind_update.ts");
    m.functions = vec![function(
        10,
        "up",
        vec![param(1, "b", ty), param(2, "j", Type::Number)],
        vec![Stmt::Return(Some(update(Expr::LocalGet(1), op, prefix)), 0)],
    )];
    m.init_kind = ModuleInitKind::Eager;
    m
}

/// `up(h, j) { return h.f[j]++ }` with `f: kind` declared on `Holder`.
fn field_module(kind: &str) -> Module {
    let mut m = Module::new("ta_kind_update_field.ts");
    m.functions = vec![function(
        10,
        "up",
        vec![
            param(1, "h", Type::Named("Holder".to_string())),
            param(2, "j", Type::Number),
        ],
        vec![Stmt::Return(
            Some(update(get(1, "f"), BinaryOp::Add, false)),
            0,
        )],
    )];
    m.classes = vec![holder(vec![field("f", Type::Named(kind.to_string()))])];
    m.init_kind = ModuleInitKind::Eager;
    m
}

/// The kind arm: one load and one store at the lane type inside the
/// admitted block, the generic steps as the exit, no generic update.
fn assert_kind_arm(f: &str, (load, store): (&str, &str), what: &str) {
    let arm = f
        .split("\ntael.upd.store")
        .nth(1)
        .unwrap_or_else(|| panic!("{what}: no kind arm:\n{f}"));
    let arm = arm.split("\n\n").next().unwrap_or(arm);
    let arm_end = arm.find("br label").map_or(arm, |end| &arm[..end]);
    // The element: everything after its address (the data-base loads of
    // the store word and the flags byte come before it).
    let element = &arm_end[arm_end.rfind("inttoptr").unwrap_or(0)..];
    let loads = element.matches(&format!("load {load}, ")).count();
    let stores = element.matches(&format!("store {store} ")).count();
    assert_eq!(
        (loads, stores),
        (1, 1),
        "{what}: arm is not one load + one store:\n{arm_end}"
    );
    assert!(f.contains("ta_update.kind.merge"), "{what}: no kind merge");
    assert!(
        f.contains("call double @js_dyn_index_get(")
            && f.contains("call double @js_dyn_index_set_strict("),
        "{what}: the arm lost its generic exit"
    );
    for generic in [
        "@js_put_value_set_dynamic(",
        "@js_put_value_set(",
        "ta_update.number",
        "tav.width",
    ] {
        assert!(!f.contains(generic), "{what}: `{generic}` remains:\n{f}");
    }
}

#[test]
fn a_proven_receiver_update_is_one_load_and_one_store_per_kind() {
    for (name, kind, load, store) in KINDS {
        for (op, prefix) in [(BinaryOp::Add, false), (BinaryOp::Sub, true)] {
            let m = binding_module(Type::Any, op, prefix);
            let with = ir(&m, Some(kind));
            let f = body(&with, "up");
            let what = format!("any-typed {name} {op:?} prefix={prefix}");
            assert_kind_arm(f, (load, store), &what);
            assert!(
                !f.contains("tael.header") && !f.contains("tael.owner"),
                "{what}: the fact proves the owner, yet the owner test is emitted"
            );
            let without = ir(&m, None);
            assert!(
                !body(&without, "up").contains("tael.upd.store"),
                "{what}: without the fact an `any` binding selected the kind arm"
            );
        }
    }
}

#[test]
fn a_declared_binding_or_field_update_takes_the_kind_arm_with_its_owner_test() {
    for (name, _, load, store) in KINDS {
        let m = binding_module(Type::Named(name.to_string()), BinaryOp::Add, false);
        let without = ir(&m, None);
        let f = body(&without, "up");
        assert_kind_arm(f, (load, store), &format!("declared {name}"));
        assert!(
            f.contains("tael.header"),
            "declared {name}: no owner brand test"
        );

        let field = ir(&field_module(name), None);
        let f = body(&field, "up");
        assert_kind_arm(f, (load, store), &format!("field {name}"));
        assert!(
            f.contains("tael.header"),
            "field {name}: no owner brand test"
        );
    }
}

/// Uint8Clamped saturates instead of wrapping: `++` keeps 255, `--` keeps 0
/// (the exact sum clamped to [0, 255]).
#[test]
fn a_clamped_update_saturates() {
    for op in [BinaryOp::Add, BinaryOp::Sub] {
        let m = binding_module(Type::Any, op, false);
        let out = ir(&m, Some(8));
        let f = body(&out, "up");
        assert!(
            f.contains("icmp slt i64 %") && f.contains("icmp sgt i64 %") && f.contains("select i1"),
            "clamped {op:?}: no saturation:\n{f}"
        );
    }
}

/// The BigInt kinds and Float16 have no inline arm: their update keeps the
/// generic or kind-dispatch path.
#[test]
fn bigint_and_float16_updates_take_no_kind_arm() {
    for name in ["BigInt64Array", "BigUint64Array", "Float16Array"] {
        let m = binding_module(Type::Named(name.to_string()), BinaryOp::Add, false);
        let out = ir(&m, None);
        assert!(
            !body(&out, "up").contains("tael.upd.store"),
            "{name}: kind arm emitted"
        );
    }
}
