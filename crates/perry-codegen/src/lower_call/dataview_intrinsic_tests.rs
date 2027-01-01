//! DVINLINE1/2: a DataView accessor call is inline (`dataview_intrinsic.rs`)
//! where the receiver's declared type names `DataView` (behind the cell test,
//! the bag test and `%DataView.prototype%`'s shadow bit) or the whole-program
//! facts prove the site (`native_member_calls`, keyed by the callee read's
//! offset: the cell test alone). An unknown receiver and the Float16 kind
//! keep the one runtime entry.

use std::collections::BTreeSet;
use std::sync::Arc;

use perry_hir::types::Type;
use perry_hir::{Expr, Function, Module as HirModule, Param, Stmt};

/// The callee read's offset of the one accessor call under test.
const SITE: u32 = 57;
const VIEW: u32 = 1;
const KEY: u32 = 2;
const ORDER: u32 = 3;
const VALUE: u32 = 4;

fn param(id: u32, name: &str, ty: Type) -> Param {
    Param {
        byte_offset: 0,
        id,
        name: name.to_string(),
        ty,
        default: None,
        decorators: Vec::new(),
        is_rest: false,
        optional: false,
        arguments_object: None,
    }
}

/// `function access(view: DataView, p: number, le: any, v: number) { return view.<method>(args) }`
fn compile(method: &str, args: Vec<Expr>, proven: bool) -> String {
    compile_typed(method, args, proven, Type::Named("DataView".to_string()))
}

/// [`compile`] with the receiver parameter declared `view_ty`.
fn compile_typed(method: &str, args: Vec<Expr>, proven: bool, view_ty: Type) -> String {
    compile_with(method, args, proven, view_ty, false)
}

/// `function access(view, p, le, v) { while (le) view.<method>(args); }` when
/// `looped`, else [`compile_typed`]'s single `return view.<method>(args)`.
fn compile_with(
    method: &str,
    args: Vec<Expr>,
    proven: bool,
    view_ty: Type,
    looped: bool,
) -> String {
    let call = call_at(SITE, method, args);
    let body = if looped {
        vec![
            Stmt::While {
                condition: Expr::LocalGet(ORDER),
                body: vec![Stmt::Expr(call)],
            },
            Stmt::Return(None, 0),
        ]
    } else {
        vec![Stmt::Return(Some(call), 0)]
    };
    let proven: BTreeSet<u32> = if proven {
        [SITE].into()
    } else {
        BTreeSet::new()
    };
    compile_body(body, proven, view_ty, None)
}

/// `view.<method>(args)` whose callee read is at `site`.
fn call_at(site: u32, method: &str, args: Vec<Expr>) -> Expr {
    Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::PropertyGet {
            byte_end: 0,
            object: Box::new(Expr::LocalGet(VIEW)),
            property: method.to_string(),
            byte_offset: site,
        }),
        args,
        type_args: Vec::new(),
        byte_offset: site,
        callee_text: None,
    }
}

/// `function access(view, p, le, v) { <body> }` with the callee reads at
/// `proven` facts-proven.
fn compile_body(
    body: Vec<Stmt>,
    proven: BTreeSet<u32>,
    view_ty: Type,
    target: Option<&str>,
) -> String {
    let mut hir = HirModule::new("dataview_intrinsic");
    hir.functions.push(Function {
        byte_offset: 0,
        id: 0,
        name: "access".to_string(),
        type_params: Vec::new(),
        params: vec![
            param(VIEW, "view", view_ty),
            param(KEY, "p", Type::Number),
            param(ORDER, "le", Type::Any),
            param(VALUE, "v", Type::Number),
        ],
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
    });
    let elision = crate::ElisionFacts {
        native_member_calls: proven.into(),
        ..Default::default()
    };
    let opts = crate::CompileOptions {
        emit_ir_only: true,
        target: target.map(str::to_string),
        program_facts: crate::ProgramFactsView {
            elision: Arc::new(elision),
            ..Default::default()
        },
        ..Default::default()
    };
    let bytes = crate::compile_module(&hir, opts).expect("test module compiles");
    String::from_utf8(bytes).expect("LLVM IR is UTF-8")
}

/// The body of `access` (the IR between its `define` and the closing brace).
fn body(ir: &str) -> String {
    let start = ir
        .lines()
        .position(|l| l.starts_with("define") && l.contains("access"))
        .expect("access is defined");
    ir.lines()
        .skip(start)
        .take_while(|l| *l != "}")
        .collect::<Vec<_>>()
        .join("\n")
}

fn get(method: &str, little: Option<Expr>) -> Vec<Expr> {
    let mut args = vec![Expr::LocalGet(KEY)];
    args.extend(little);
    let _ = method;
    args
}

fn set(little: Option<Expr>) -> Vec<Expr> {
    let mut args = vec![Expr::LocalGet(KEY), Expr::LocalGet(VALUE)];
    args.extend(little);
    args
}

/// The DataView view brand as the header test compares it.
fn brand_test() -> String {
    ((crate::runtime_abi::GC_TYPE_BUFFER_DATA_VIEW | crate::runtime_abi::BYTES_TYPE_VIEW) as u64)
        .to_string()
}

#[test]
fn a_proven_get_uint32_little_endian_is_an_unaligned_load_with_the_runtime_entry_as_exit() {
    let ir = body(&compile(
        "getUint32",
        get("getUint32", Some(Expr::Bool(true))),
        true,
    ));
    assert!(ir.contains("dv.access"), "inline arm:\n{ir}");
    assert!(
        ir.contains("load i32, ptr") && ir.contains("align 1"),
        "unaligned lane load:\n{ir}"
    );
    assert!(
        !ir.contains("llvm.bswap"),
        "little-endian needs no swap:\n{ir}"
    );
    assert!(ir.contains("uitofp i32"), "Uint32 widens unsigned:\n{ir}");
    assert!(
        ir.contains(&format!(", {}", brand_test())),
        "DataView brand test:\n{ir}"
    );
    assert_eq!(
        ir.matches("@js_data_view_get_direct").count(),
        1,
        "one runtime exit:\n{ir}"
    );
}

/// `%DataView.prototype%`'s shadow-bit compare (`emit_word_unshadowed`).
fn has_shadow_test(ir: &str) -> bool {
    let end = (crate::runtime_abi::LAYOUT_ORDINARY_END as i32).to_string();
    ir.lines()
        .any(|l| l.contains("icmp ult i32") && l.trim_end().ends_with(&format!(", {end}")))
}

#[test]
fn an_unknown_receiver_keeps_the_runtime_entry_alone() {
    let ir = body(&compile_typed(
        "getUint32",
        get("getUint32", Some(Expr::Bool(true))),
        false,
        Type::Any,
    ));
    assert!(
        !ir.contains("dv.access"),
        "no inline arm without a selection:\n{ir}"
    );
    assert_eq!(ir.matches("@js_data_view_get_direct").count(), 1, "{ir}");
}

#[test]
fn a_declared_data_view_is_inline_behind_the_cell_bag_and_prototype_tests() {
    let ir = body(&compile(
        "getUint32",
        get("getUint32", Some(Expr::Bool(true))),
        false,
    ));
    assert!(
        ir.contains("dv.access"),
        "a declared DataView needs no proof:\n{ir}"
    );
    assert!(
        ir.contains(&format!(", {}", brand_test())),
        "DataView brand test:\n{ir}"
    );
    assert!(
        has_shadow_test(&ir),
        "%DataView.prototype% shadow bit:\n{ir}"
    );
    assert_eq!(
        ir.matches("@js_data_view_get_direct").count(),
        1,
        "one runtime exit:\n{ir}"
    );
}

#[test]
fn a_nullable_declared_data_view_is_inline_and_null_fails_the_cell_test() {
    for other in [Type::Null, Type::Void] {
        let ty = Type::Union(vec![Type::Named("DataView".to_string()), other]);
        let ir = body(&compile_typed(
            "getUint32",
            get("getUint32", Some(Expr::Bool(true))),
            false,
            ty,
        ));
        assert!(ir.contains("dv.access"), "{ir}");
        assert!(ir.contains(&format!(", {}", brand_test())), "{ir}");
        assert!(has_shadow_test(&ir), "{ir}");
    }
    // A union with any other member selects nothing.
    let ty = Type::Union(vec![Type::Named("DataView".to_string()), Type::Number]);
    let ir = body(&compile_typed(
        "getUint32",
        get("getUint32", Some(Expr::Bool(true))),
        false,
        ty,
    ));
    assert!(!ir.contains("dv.access"), "{ir}");
}

#[test]
fn a_proven_site_drops_the_prototype_and_bag_tests_but_keeps_the_cell_test() {
    let ir = body(&compile_typed(
        "getUint32",
        get("getUint32", Some(Expr::Bool(true))),
        true,
        Type::Any,
    ));
    assert!(ir.contains("dv.access"), "{ir}");
    assert!(
        ir.contains(&format!(", {}", brand_test())),
        "the cell test stays:\n{ir}"
    );
    assert!(
        !has_shadow_test(&ir),
        "no prototype test at a proven site:\n{ir}"
    );
}

#[test]
fn a_declared_site_with_a_variable_order_tests_it_at_run_time() {
    let ir = body(&compile(
        "setInt16",
        set(Some(Expr::LocalGet(ORDER))),
        false,
    ));
    assert!(ir.contains("dv.access"), "{ir}");
    assert!(ir.contains(crate::nanbox::TAG_TRUE_I64), "true test:\n{ir}");
    assert!(
        ir.contains(crate::nanbox::TAG_UNDEFINED_I64),
        "undefined test:\n{ir}"
    );
    assert!(ir.contains("llvm.bswap.i16"), "{ir}");
    assert!(ir.contains("select i1"), "{ir}");
    assert_eq!(ir.matches("@js_data_view_set_direct").count(), 1, "{ir}");
}

#[test]
fn big_endian_reads_swap_and_signed_kinds_widen_signed() {
    for (method, lane, swap) in [
        ("getInt16", "i16", true),
        ("getInt32", "i32", true),
        ("getInt8", "i8", false),
    ] {
        let ir = body(&compile(method, get(method, None), true));
        assert!(ir.contains("dv.access"), "{method} inline:\n{ir}");
        assert!(
            ir.contains(&format!("load {lane}, ptr")),
            "{method} lane:\n{ir}"
        );
        assert_eq!(
            ir.contains(&format!("llvm.bswap.{lane}")),
            swap,
            "{method}: absent littleEndian is big-endian:\n{ir}"
        );
        // A proven site merges the lane as an i32: sign-extended, then one
        // signed conversion.
        if lane != "i32" {
            assert!(
                ir.contains(&format!("sext {lane}")),
                "{method} widens signed:\n{ir}"
            );
        }
        assert!(ir.contains("sitofp i32"), "{method} signed:\n{ir}");
    }
}

#[test]
fn a_proven_integer_read_merges_its_lane_as_an_i32() {
    let proven = body(&compile(
        "getUint32",
        get("getUint32", Some(Expr::Bool(true))),
        true,
    ));
    assert!(proven.contains("phi i32"), "the merge is an i32:\n{proven}");
    assert!(
        proven.contains("fptoui double") && proven.contains("freeze i32"),
        "the runtime answer's bits, frozen:\n{proven}"
    );
    assert!(
        proven.contains("uitofp i32"),
        "one unsigned conversion:\n{proven}"
    );
    // A declared site's runtime arm may reach a user method: its answer
    // merges as the Number it is.
    let declared = body(&compile(
        "getUint32",
        get("getUint32", Some(Expr::Bool(true))),
        false,
    ));
    assert!(declared.contains("dv.access"), "inline arm:\n{declared}");
    assert!(!declared.contains("phi i32"), "a double merge:\n{declared}");
    assert!(!declared.contains("fptoui double"), "{declared}");
}

#[test]
fn a_variable_order_is_tested_at_run_time_and_selects_the_lane() {
    let ir = body(&compile(
        "getFloat64",
        get("getFloat64", Some(Expr::LocalGet(ORDER))),
        true,
    ));
    assert!(ir.contains("dv.access"), "{ir}");
    assert!(ir.contains(crate::nanbox::TAG_TRUE_I64), "true test:\n{ir}");
    assert!(
        ir.contains(crate::nanbox::TAG_FALSE_I64),
        "false test:\n{ir}"
    );
    assert!(ir.contains("llvm.bswap.i64"), "{ir}");
    assert!(
        ir.contains("select i1"),
        "the order selects the lane:\n{ir}"
    );
    assert!(
        ir.contains("fcmp uno double"),
        "a Float64 lane is canonicalised:\n{ir}"
    );
}

#[test]
fn proven_setters_store_unaligned_and_admit_only_plain_numbers() {
    for (method, lane) in [
        ("setUint32", "i32"),
        ("setFloat64", "i64"),
        ("setFloat32", "i32"),
        ("setUint8", "i8"),
    ] {
        let ir = body(&compile(method, set(Some(Expr::Bool(false))), true));
        assert!(ir.contains("dv.access"), "{method} inline:\n{ir}");
        assert!(
            ir.lines()
                .any(|l| l.contains(&format!("store {lane}")) && l.contains("align 1")),
            "{method} unaligned store:\n{ir}"
        );
        assert_eq!(
            ir.matches("@js_data_view_set_direct").count(),
            1,
            "{method}:\n{ir}"
        );
    }
}

#[test]
fn float16_stays_on_the_runtime_entry() {
    let ir = body(&compile(
        "getFloat16",
        get("getFloat16", Some(Expr::Bool(true))),
        true,
    ));
    assert!(!ir.contains("dv.access"), "{ir}");
    assert_eq!(ir.matches("@js_data_view_get_direct").count(), 1, "{ir}");
}

/// A BigInt get is the one unaligned 64-bit load, swapped only for the
/// non-native order, boxed by the signed or unsigned BigInt birth; every
/// miss keeps the runtime entry.
#[test]
fn a_bigint_get_is_one_load_boxed_by_its_birth() {
    for (method, birth) in [
        ("getBigInt64", "@js_bigint_from_i64"),
        ("getBigUint64", "@js_bigint_from_u64"),
    ] {
        for (little, swapped) in [(true, false), (false, true)] {
            let ir = body(&compile(
                method,
                get(method, Some(Expr::Bool(little))),
                true,
            ));
            let access = block_text(&ir, "dv.access");
            assert!(
                access.contains("load i64, ptr") && access.contains("align 1"),
                "{method}: unaligned 64-bit load:\n{ir}"
            );
            assert_eq!(
                access.contains("llvm.bswap.i64"),
                swapped,
                "{method} little={little}: swap only for big-endian:\n{ir}"
            );
            assert!(access.contains(birth), "{method}: boxed by {birth}:\n{ir}");
            assert_eq!(ir.matches("@js_data_view_get_direct").count(), 1, "{ir}");
        }
    }
}

/// A BigInt set stores the value's first limb, only for a BigInt value (its
/// ToBigInt is itself); any other value takes the runtime entry, whose
/// ToBigInt coerces or throws.
#[test]
fn a_bigint_set_stores_the_low_limb_of_a_bigint_value_only() {
    for method in ["setBigInt64", "setBigUint64"] {
        let ir = body(&compile(method, set(Some(Expr::Bool(true))), true));
        assert!(ir.contains("dv.access"), "{method}:\n{ir}");
        let tag = crate::nanbox::BIGINT_TAG_I64;
        assert!(
            ir.lines()
                .any(|l| l.contains("icmp eq i64") && l.trim_end().ends_with(tag)),
            "{method}: the value must be a BigInt:\n{ir}"
        );
        let access = block_text(&ir, "dv.access");
        assert!(
            access.contains("add i64") && access.contains(", 8") && access.contains("load i64"),
            "{method}: reads the first limb:\n{ir}"
        );
        assert!(
            access.contains("store i64") && access.contains("align 1"),
            "{method}: unaligned store:\n{ir}"
        );
        assert_eq!(ir.matches("@js_data_view_set_direct").count(), 1, "{ir}");
    }
}

/// Negative control: `PERRY_DV_BIGINT=0` keeps the BigInt kinds on the
/// runtime entry alone.
#[test]
fn bigint_kinds_off_switch_keeps_the_runtime_entry() {
    // SAFETY: each test runs in its own process (`panic-abort-tests`).
    unsafe { std::env::set_var("PERRY_DV_BIGINT", "0") };
    for method in ["getBigInt64", "getBigUint64"] {
        let ir = body(&compile(method, get(method, Some(Expr::Bool(true))), true));
        assert!(!ir.contains("dv.access"), "{method}:\n{ir}");
    }
    let ir = body(&compile("setBigInt64", set(None), true));
    assert!(!ir.contains("dv.access"), "{ir}");
}

/// The instructions of the first block whose label starts with `label`.
fn block_text(ir: &str, label: &str) -> String {
    ir.lines()
        .skip_while(|l| !l.starts_with(label))
        .skip(1)
        .take_while(|l| !l.trim().is_empty() && !l.ends_with(':'))
        .collect::<Vec<_>>()
        .join("\n")
}

/// R-RECV-ONCE: a DataView parameter whose loop calls an accessor resolves
/// its cell, the bag test and the prototype test in the entry proof's
/// refresh; the access itself only reads the proof's slots.
#[test]
fn a_data_view_parameter_read_in_a_loop_resolves_its_cell_once_per_entry() {
    let ty = Type::Named("DataView".to_string());
    let ir = body(&compile_with(
        "getUint32",
        get("getUint32", Some(Expr::Bool(true))),
        false,
        ty,
        true,
    ));
    assert!(
        ir.contains("bytes.hoist.roots"),
        "the entry proof is installed:\n{ir}"
    );
    assert!(
        ir.contains("dv.hoisted"),
        "the access reads the proof:\n{ir}"
    );
    let access = block_text(&ir, "dv.hoisted");
    assert!(
        !access.contains(&format!(", {}", brand_test())),
        "no per-access cell test:\n{access}"
    );
    assert!(
        !has_shadow_test(&access),
        "no per-access prototype test:\n{access}"
    );
    assert!(
        has_shadow_test(&block_text(&ir, "bytes.access.revalidate")),
        "the refresh tests the prototype:\n{ir}"
    );
    assert!(
        ir.contains(&format!(", {}", brand_test())),
        "the refresh still tests the DataView brand:\n{ir}"
    );
    assert_eq!(ir.matches("@js_data_view_get_direct").count(), 1, "{ir}");
}

#[test]
fn a_data_view_parameter_outside_any_loop_resolves_per_access() {
    let ty = Type::Named("DataView".to_string());
    let ir = body(&compile_with(
        "getUint32",
        get("getUint32", Some(Expr::Bool(true))),
        false,
        ty,
        false,
    ));
    assert!(
        !ir.contains("dv.hoisted"),
        "no proof for a single access:\n{ir}"
    );
    assert!(!ir.contains("bytes.hoist.roots"), "{ir}");
}

#[test]
fn a_nullable_data_view_parameter_in_a_loop_gets_the_proof_and_null_takes_the_runtime_arm() {
    let ty = Type::Union(vec![Type::Named("DataView".to_string()), Type::Null]);
    let ir = body(&compile_with(
        "getUint32",
        get("getUint32", Some(Expr::Bool(true))),
        false,
        ty,
        true,
    ));
    assert!(ir.contains("dv.hoisted"), "{ir}");
    assert_eq!(ir.matches("@js_data_view_get_direct").count(), 1, "{ir}");
}

/// NULLDV: a nullish receiver throws before an argument that can run code
/// (13.3.6.1 EvaluateCall). An argument that may run code gets the receiver
/// test before it is evaluated: `dv.nullish` at proven receivers, the lookup of
/// the member at the others; literals, plain locals and Number arithmetic over
/// them get none.
#[test]
fn a_nullish_receiver_is_tested_before_an_argument_that_can_run_code() {
    let add = |l: Expr, r: Expr| Expr::Binary {
        op: perry_hir::BinaryOp::Add,
        left: Box::new(l),
        right: Box::new(r),
        byte_offset: 0,
    };
    let inert = [
        vec![Expr::LocalGet(KEY), Expr::Bool(true)],
        vec![add(Expr::LocalGet(KEY), Expr::Integer(4))],
        vec![Expr::Integer(0)],
    ];
    for proven in [true, false] {
        for args in inert.clone() {
            let ir = body(&compile("getUint32", args.clone(), proven));
            assert!(!ir.contains("dv.nullish"), "{args:?} is inert:\n{ir}");
        }
    }
    // `le + p` (le: any) may run valueOf; `le.x` may run a getter.
    let reads = [
        add(Expr::LocalGet(ORDER), Expr::LocalGet(KEY)),
        Expr::PropertyGet {
            byte_end: 0,
            object: Box::new(Expr::LocalGet(ORDER)),
            property: "x".to_string(),
            byte_offset: 90,
        },
    ];
    for (proven, ty) in [
        (true, Type::Named("DataView".to_string())),
        (false, Type::Named("DataView".to_string())),
        (false, Type::Any),
    ] {
        for arg in reads.clone() {
            let ir = body(&compile_typed(
                "getUint32",
                vec![arg.clone()],
                proven,
                ty.clone(),
            ));
            let (test, cont) = if proven {
                assert!(
                    ir.contains(crate::nanbox::TAG_NULL_I64) && ir.contains("unreachable"),
                    "{arg:?}: null test and no continuation:\n{ir}"
                );
                ("\ndv.nullish", "\ndv.recv")
            } else {
                ("\nmsite.lookup.", "\nmsite.lookup_join.")
            };
            let test = ir
                .find(test)
                .unwrap_or_else(|| panic!("{arg:?}: no receiver test:\n{ir}"));
            // The argument is lowered in the receiver's continuation.
            let cont = ir.find(cont).expect("continuation block");
            assert!(test < cont, "{ir}");
        }
        let ir = body(&compile_typed(
            "setUint32",
            vec![
                Expr::LocalGet(KEY),
                add(Expr::LocalGet(ORDER), Expr::LocalGet(KEY)),
            ],
            proven,
            ty.clone(),
        ));
        let test = if proven {
            "dv.nullish"
        } else {
            "js_method_lookup"
        };
        assert!(ir.contains(test), "set:\n{ir}");
        assert!(ir.contains("js_data_view_set_direct"), "set:\n{ir}");
    }
}

/// The callee read's offset of a second accessor call.
const SITE2: u32 = 91;

fn bin(op: perry_hir::BinaryOp, left: Expr, right: Expr) -> Expr {
    Expr::Binary {
        op,
        left: Box::new(left),
        right: Box::new(right),
        byte_offset: 0,
    }
}

fn word(site: u32, method: &str) -> Expr {
    call_at(site, method, vec![Expr::LocalGet(KEY), Expr::Bool(true)])
}

fn returning(e: Expr, proven: &[u32]) -> String {
    body(&compile_body(
        vec![Stmt::Return(Some(e), 0)],
        proven.iter().copied().collect(),
        Type::Named("DataView".to_string()),
        None,
    ))
}

/// The complete inline ToInt32 of a double (`toint32_wrap`): its guarded
/// diamond's blocks.
fn towers(ir: &str) -> usize {
    ir.lines()
        .filter(|l| l.starts_with("toint32.exact"))
        .count()
}

/// R-DV-LANE (a): `view.getUint32(p, true) ^ view.getUint32(p, true)` at
/// facts-proven sites is `xor i32` of the two merged lanes. No operand runs
/// the inline ToInt32 on a double.
#[test]
fn proven_integer_reads_under_xor_are_their_lanes() {
    use perry_hir::BinaryOp;
    for (method, op, inst, widen) in [
        ("getUint32", BinaryOp::BitXor, "xor", "zext"),
        ("getInt32", BinaryOp::BitAnd, "and", "sext"),
        ("getInt16", BinaryOp::BitAnd, "and", "sext"),
        ("getUint8", BinaryOp::BitAnd, "and", "zext"),
    ] {
        let ir = returning(
            bin(op, word(SITE, method), word(SITE2, method)),
            &[SITE, SITE2],
        );
        let lanes: Vec<_> = ir
            .lines()
            .filter_map(|line| line.trim().split_once(" = phi i32 ").map(|(name, _)| name))
            .collect();
        assert_eq!(lanes.len(), 2, "{method}: two merged lanes:\n{ir}");
        // toint32_wrap recovers a same-block widening before consulting
        // the exact i64 record. The operator consumes the phis directly.
        for lane in &lanes {
            assert!(
                ir.contains(&format!(" = {widen} i32 {lane} to i64")),
                "{method}:\n{ir}"
            );
        }
        let operands = format!(" = {inst} i32 {}, {}", lanes[0], lanes[1]);
        assert!(
            ir.lines().any(|line| line.ends_with(&operands)),
            "{method}:\n{ir}"
        );
        assert_eq!(towers(&ir), 0, "{method}:\n{ir}");
        assert!(!ir.contains("llvm.fabs.f64"), "{method}:\n{ir}");
    }
}

/// A declared site's runtime arm may reach a user method whose answer is any
/// value: it stays a Number operand of the operator's own conversion.
#[test]
fn a_declared_integer_read_under_xor_keeps_the_operators_conversion() {
    use perry_hir::BinaryOp;
    let ir = returning(
        bin(
            BinaryOp::BitXor,
            word(SITE, "getUint32"),
            word(SITE2, "getUint32"),
        ),
        &[],
    );
    // Offset and length checks also use zext. Check the two read
    // results and the operator's guarded conversion instead.
    assert!(!ir.contains("phi i32"), "{ir}");
    let reads = ir
        .lines()
        .filter(|l| l.contains("phi double") && l.contains("%dv.slow."));
    assert_eq!(reads.count(), 2, "{ir}");
    assert_eq!(ir.matches("@llvm.fabs.f64").count(), 2, "{ir}");
    let conversions = ir
        .lines()
        .filter(|l| l.contains("fptosi double") && l.ends_with(" to i64"));
    assert_eq!(conversions.count(), 2, "{ir}");
    let truncated: Vec<_> = ir
        .lines()
        .filter_map(|line| {
            line.trim()
                .split_once(" = trunc i64 ")
                .map(|(name, _)| name)
        })
        .collect();
    assert_eq!(truncated.len(), 2, "{ir}");
    let xor = format!(" = xor i32 {}, {}", truncated[0], truncated[1]);
    assert!(ir.lines().any(|line| line.ends_with(&xor)), "{ir}");
    assert!(ir.contains("@js_dynamic_bitxor"), "{ir}");
}

/// Only a ToInt32 operator takes the lane: `view.getUint32(p, true) + 1` is
/// the Number sum (4294967296 for a lane of all ones).
#[test]
fn a_proven_uint32_read_under_plus_stays_a_number() {
    use perry_hir::BinaryOp;
    let ir = returning(
        bin(BinaryOp::Add, word(SITE, "getUint32"), Expr::Integer(1)),
        &[SITE],
    );
    assert!(ir.contains("uitofp i32"), "{ir}");
    assert!(
        !ir.contains("add i32") && !ir.contains("add nsw i32"),
        "{ir}"
    );
}

/// R-DV-LANE (b): `(le ? v : view.getUint32(p, true)) ^ view.getUint32(p, true)`
/// converts inside each arm. The Number local `v` takes the one inline
/// ToInt32; the read's arm and the right operand are lanes.
#[test]
fn toint32_distributes_over_a_conditional_operand() {
    use perry_hir::BinaryOp;
    let conditional = |id| Expr::Conditional {
        condition: Box::new(Expr::LocalGet(ORDER)),
        then_expr: Box::new(Expr::LocalGet(id)),
        else_expr: Box::new(word(SITE, "getUint32")),
        byte_offset: 0,
    };
    // An exported parameter's annotation alone does not prove Number.
    let ir = returning(
        bin(
            BinaryOp::BitXor,
            conditional(VALUE),
            word(SITE2, "getUint32"),
        ),
        &[SITE, SITE2],
    );
    assert!(
        !ir.contains("i32op.then") && ir.contains("@js_dynamic_bitxor"),
        "{ir}"
    );

    // Give the selected local a Number proof by construction.
    let with_local = |op| {
        const V: u32 = 5;
        let local = Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: V,
            name: "v_local".to_string(),
            ty: Type::Number,
            mutable: false,
            init: Some(Expr::Number(1.25)),
        };
        let expr = bin(op, conditional(V), word(SITE2, "getUint32"));
        body(&compile_body(
            vec![local, Stmt::Return(Some(expr), 0)],
            BTreeSet::from([SITE, SITE2]),
            Type::Named("DataView".to_string()),
            // Count the portable ToInt32 diamond even on hosts with JSCVT.
            Some("x86_64-unknown-linux-gnu"),
        ))
    };
    let ir = with_local(BinaryOp::BitXor);
    assert!(
        ir.contains("i32op.then") && ir.contains("i32op.merge"),
        "{ir}"
    );
    assert!(
        ir.lines().any(|line| {
            line.contains("phi i32")
                && line.contains("%toint32.merge.")
                && line.contains("%dv.done.")
        }),
        "{ir}"
    );
    assert!(
        ir.contains("xor i32") && !ir.contains("@js_dynamic_bitxor"),
        "{ir}"
    );
    assert_eq!(towers(&ir), 1, "only `v` is converted from a double:\n{ir}");
    // Under `+` the conditional is the Number it selects.
    let ir = with_local(BinaryOp::Add);
    assert!(!ir.contains("i32op.then"), "{ir}");
    assert!(ir.contains("fadd double"), "{ir}");
}

/// A DataView access may be unaligned and byte-swapped, which no LLVM atomic
/// expresses: its owner test refuses a SharedArrayBuffer (R-SAB-VIEW) in the
/// single access and in the hoisted loop proof.
#[test]
fn a_shared_buffer_keeps_the_runtime_entry() {
    for looped in [false, true] {
        let args = vec![Expr::LocalGet(KEY), Expr::Bool(true)];
        let ir = compile_with(
            "getUint32",
            args,
            false,
            Type::Named("DataView".to_string()),
            looped,
        );
        let shared = ir
            .lines()
            .position(|l| l.contains("icmp eq i64") && l.trim_end().ends_with(", 15"))
            .unwrap_or_else(|| panic!("the shared-owner test:\n{ir}"));
        assert!(
            ir.lines().skip(shared).take(2).any(|l| l.contains("or i1")),
            "shared or arena is refused:\n{ir}"
        );
    }
}
