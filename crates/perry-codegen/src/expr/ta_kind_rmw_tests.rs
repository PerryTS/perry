//! R-TA-KIND-RMW (`typed_array_rmw::try_lower_kind`): `x[k] = x[k] op v` (and
//! `x[k] op= v`, which reaches codegen in that shape) on a receiver whose
//! kind is selected lowers to the update arm of `x[k]++` with a right
//! operand: one bounds test, ONE element load at the kind's width, the
//! operator, ONE store. Before, only a Uint32 `+` had an inline arm (with a
//! boxed key and a second owner test after the right operand); every other
//! kind and operator took the generic get, operator and `[[Set]]`.
use super::{body, function, param};
use crate::codegen::{ElisionFacts, ProgramFactsView};
use crate::compile_module;
use perry_hir::types::Type;
use perry_hir::{BinaryOp, Expr, Module, ModuleInitKind, Stmt};

const SITE: u32 = 23;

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

const OPS: [BinaryOp; 11] = [
    BinaryOp::Add,
    BinaryOp::Sub,
    BinaryOp::Mul,
    BinaryOp::Div,
    BinaryOp::Mod,
    BinaryOp::BitOr,
    BinaryOp::BitAnd,
    BinaryOp::BitXor,
    BinaryOp::Shl,
    BinaryOp::Shr,
    BinaryOp::UShr,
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

/// `b[j] = b[j] op rhs`, both element sites `SITE`.
fn rmw(op: BinaryOp, rhs: Expr) -> Expr {
    Expr::IndexSet {
        object: Box::new(Expr::LocalGet(1)),
        index: Box::new(Expr::LocalGet(2)),
        value: Box::new(Expr::Binary {
            op,
            left: Box::new(Expr::IndexGet {
                object: Box::new(Expr::LocalGet(1)),
                index: Box::new(Expr::LocalGet(2)),
                byte_offset: 0,
                byte_end: 0,
                element_offset: SITE,
            }),
            right: Box::new(rhs),
            byte_offset: 0,
        }),
        byte_offset: 0,
        byte_end: 0,
        element_offset: SITE,
    }
}

/// `up(b, j, v) { return b[j] = b[j] op rhs }` with `b: ty`, `v: number`.
fn module(ty: Type, op: BinaryOp, rhs: Expr) -> Module {
    let mut m = Module::new("ta_kind_rmw.ts");
    m.functions = vec![function(
        10,
        "up",
        vec![
            param(1, "b", ty),
            param(2, "j", Type::Number),
            param(3, "v", Type::Number),
        ],
        vec![Stmt::Return(Some(rmw(op, rhs)), 0)],
    )];
    m.init_kind = ModuleInitKind::Eager;
    m
}

/// The admitted block: one element load and one element store at the lane
/// types (a double result's conversion may add one `tael.rmw.store` block,
/// whose store is the element store), the complete `[[Set]]` as the exit,
/// no generic operator or put.
fn assert_rmw_arm(f: &str, (load, store): (&str, &str), what: &str) {
    let arm = f
        .split("\ntael.rmw.load")
        .nth(1)
        .unwrap_or_else(|| panic!("{what}: no kind arm:\n{f}"));
    let arm = arm.split("tael.rmw.merge").next().unwrap_or(arm);
    let arm = arm.split("\ntael.rmw.set_exit").next().unwrap_or(arm);
    // The element: everything after its address (the data-base loads of the
    // store word and the flags byte come before it).
    // A declared receiver also emits its owner test (`tael.header` header
    // byte, `tael.owner` length) as separate blocks; the element load is in
    // the `tael.rmw.load` block alone.
    let load_block = arm.split("\n\n").next().unwrap_or(arm);
    let element = &load_block[load_block.rfind("inttoptr").unwrap_or(0)..];
    let loads = element.matches(&format!("load {load}, ")).count();
    let stores = arm.matches(&format!("store {store} ")).count();
    assert_eq!(
        (loads, stores),
        (1, 1),
        "{what}: arm is not one load + one store:\n{arm}"
    );
    assert!(
        f.contains("call double @js_dyn_index_set_strict("),
        "{what}: the arm lost its [[Set]] exit"
    );
    assert!(
        !element.contains("@js_"),
        "{what}: a runtime call inside the arm:\n{arm}"
    );
    for old in ["ta.rmw.", "@js_put_value_set"] {
        assert!(!arm.contains(old), "{what}: `{old}` in the arm:\n{arm}");
    }
}

#[test]
fn a_proven_receiver_rmw_is_one_load_and_one_store_per_kind_and_operator() {
    for (name, kind, load, store) in KINDS {
        for op in OPS {
            for rhs in [Expr::Integer(3), Expr::Number(0.5)] {
                let what = format!("any-typed {name} {op:?} {rhs:?}");
                let m = module(Type::Any, op, rhs);
                let with = ir(&m, Some(kind));
                let f = body(&with, "up");
                if op == BinaryOp::Mod {
                    // `%` is the runtime's remainder (a gc-leaf call).
                    assert!(f.contains("tael.rmw.load"), "{what}: no kind arm");
                    continue;
                }
                assert_rmw_arm(f, (load, store), &what);
                assert!(
                    !f.contains("tael.header") && !f.contains("tael.owner"),
                    "{what}: the fact proves the owner, yet the owner test is emitted"
                );
                let without = ir(&m, None);
                assert!(
                    !body(&without, "up").contains("tael.rmw.load"),
                    "{what}: without the fact an `any` binding selected the kind arm"
                );
            }
        }
    }
}

#[test]
fn a_declared_binding_rmw_takes_the_kind_arm_with_its_owner_test() {
    for (name, _, load, store) in KINDS {
        for op in [BinaryOp::Add, BinaryOp::BitXor, BinaryOp::Mul] {
            let m = module(Type::Named(name.to_string()), op, Expr::Integer(1));
            let out = ir(&m, None);
            let f = body(&out, "up");
            let what = format!("declared {name} {op:?}");
            assert_rmw_arm(f, (load, store), &what);
            assert!(f.contains("tael.header"), "{what}: no owner brand test");
        }
    }
}

/// An integer `+`/`-` by an int32 constant and every bitwise operator stay on
/// the integer lane: no double conversion, no exit after the load.
#[test]
fn an_integer_lane_rmw_has_no_double_round_trip() {
    for op in [
        BinaryOp::Add,
        BinaryOp::Sub,
        BinaryOp::BitOr,
        BinaryOp::Shl,
        BinaryOp::UShr,
    ] {
        let m = module(Type::Any, op, Expr::Integer(5));
        let out = ir(&m, Some(5));
        let f = body(&out, "up");
        let arm = f.split("\ntael.rmw.load").nth(1).expect("kind arm");
        let arm = arm.split("\n\n").next().unwrap_or(arm);
        assert!(
            !arm.contains("fptosi"),
            "Uint32 {op:?}: double conversion:\n{arm}"
        );
        assert!(
            !f.contains("tael.rmw.store"),
            "Uint32 {op:?}: conversion exit emitted"
        );
    }
}

/// A right operand only DECLARED a number (`v: number`) is not admitted:
/// `+` may concatenate a string a lying caller passed.
#[test]
fn a_declared_only_number_rhs_takes_no_kind_arm() {
    let m = module(Type::Any, BinaryOp::Add, Expr::LocalGet(3));
    let out = ir(&m, Some(5));
    assert!(
        !body(&out, "up").contains("tael.rmw.load"),
        "declared-only rhs admitted"
    );
}

/// The BigInt kinds and Float16 have no inline arm.
#[test]
fn bigint_and_float16_rmw_take_no_kind_arm() {
    for name in ["BigInt64Array", "BigUint64Array", "Float16Array"] {
        let m = module(
            Type::Named(name.to_string()),
            BinaryOp::Add,
            Expr::Integer(1),
        );
        let out = ir(&m, None);
        assert!(
            !body(&out, "up").contains("tael.rmw.load"),
            "{name}: kind arm emitted"
        );
    }
}
