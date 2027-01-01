//! Emission pins for the guarded proven-view tier
//! (`expr/proven_view_guarded.rs`) and for `new TA(n)` ownership through a
//! non-Object length. The behavioural half is
//! `tests/parity/language/typed-array/typed-array-guarded-view-keys.ts` and
//! `language/typed-array/typed-array-length-ownership.ts`, compared against node.

use super::class_field_barrier_tests::block_body;
use crate::testing::root_slots::function_slice;
use crate::{CompileOptions, compile_module};
use perry_hir::types::Type;
use perry_hir::{BinaryOp, Expr, Function, Module, Param, Stmt};

fn param(id: u32, ty: Type) -> Param {
    Param {
        byte_offset: 0,
        id,
        name: format!("p{id}"),
        ty,
        default: None,
        decorators: vec![],
        is_rest: false,
        optional: false,
        arguments_object: None,
    }
}

/// Every `probe` function (public entry and clones), concatenated.
fn probe_ir(name: &str, params: Vec<Param>, body: Vec<Stmt>) -> String {
    probe_functions(name, params, body)
        .into_iter()
        .map(|(_, body)| body)
        .collect::<Vec<_>>()
        .join("\n")
}

/// `(symbol, body)` for the public entry and every clone of `probe`.
fn probe_functions(name: &str, params: Vec<Param>, body: Vec<Stmt>) -> Vec<(String, String)> {
    let mut module = Module::new(name);
    module.functions.push(Function {
        byte_offset: 0,
        id: 1,
        name: "probe".into(),
        type_params: vec![],
        params,
        return_type: Type::Any,
        body,
        is_async: false,
        is_generator: false,
        is_strict: true,
        is_exported: true,
        captures: vec![],
        decorators: vec![],
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    });
    let ir = String::from_utf8(
        compile_module(
            &module,
            CompileOptions {
                emit_ir_only: true,
                is_entry_module: false,
                ..CompileOptions::default()
            },
        )
        .expect("compile guarded-view probe"),
    )
    .unwrap();
    let prefix = format!("perry_fn_{}__probe", name.replace('.', "_"));
    let mut out = Vec::new();
    for line in ir.lines() {
        if line.starts_with("define ") && line.contains(&format!("@{prefix}")) {
            let name_start = line.find('@').unwrap() + 1;
            let name_end = line[name_start..].find('(').unwrap() + name_start;
            let symbol = &line[name_start..name_end];
            out.push((symbol.to_string(), function_slice(&ir, symbol).to_string()));
        }
    }
    assert!(!out.is_empty(), "no probe function in:\n{ir}");
    out
}

fn let_(id: u32, mutable: bool, ty: Type, init: Expr) -> Stmt {
    Stmt::Let {
        lexical: false,
        byte_offset: 0,
        id,
        name: format!("v{id}"),
        ty,
        mutable,
        init: Some(init),
    }
}

fn int32_new(len: Expr) -> Expr {
    Expr::TypedArrayNew {
        kind: perry_hir::TYPED_ARRAY_KIND_INT32,
        arg: Some(Box::new(len)),
    }
}

fn get(view: u32, index: Expr) -> Expr {
    Expr::IndexGet {
        element_offset: 0,
        byte_offset: 0,
        byte_end: 0,
        object: Box::new(Expr::LocalGet(view)),
        index: Box::new(index),
    }
}

fn sub1(e: Expr) -> Expr {
    Expr::Binary {
        byte_offset: 0,
        op: BinaryOp::Sub,
        left: Box::new(e),
        right: Box::new(Expr::Integer(1)),
    }
}

/// The fannkuch shape: `let k = a[0]; a[k] = a[k - 1]; return a[k]`. `k` is
/// a Number or `undefined`, so it is not a Number, but it is a numeric key:
/// every access stays on the owned view behind one run-time index test.
fn swap_body(view_init: Expr, extra: Vec<Stmt>) -> Vec<Stmt> {
    let mut body = extra;
    body.extend([
        let_(10, false, Type::Named("Int32Array".into()), view_init),
        let_(11, true, Type::Number, get(10, Expr::Integer(0))),
        Stmt::Expr(Expr::IndexSet {
            object: Box::new(Expr::LocalGet(10)),
            index: Box::new(Expr::LocalGet(11)),
            value: Box::new(get(10, sub1(Expr::LocalGet(11)))),
            element_offset: 0,
            byte_offset: 0,
            byte_end: 0,
        }),
        Stmt::Return(Some(get(10, Expr::LocalGet(11))), 0),
    ]);
    body
}

#[test]
fn numeric_key_reads_and_stores_stay_on_the_owned_view() {
    let ir = probe_ir(
        "gview_swap",
        vec![],
        swap_body(int32_new(Expr::Integer(8)), vec![]),
    );
    let load =
        block_body(&ir, "pview.gget.load").unwrap_or_else(|| panic!("no guarded load arm:\n{ir}"));
    assert!(
        load.contains("load i32"),
        "the hit arm is a bare element load:\n{load}"
    );
    let slow =
        block_body(&ir, "pview.gget.slow").unwrap_or_else(|| panic!("no guarded load exit:\n{ir}"));
    assert!(slow.contains("@js_dyn_index_get("), "{slow}");
    let store_at = ir
        .find("pview.gset.store")
        .unwrap_or_else(|| panic!("no guarded store arm:\n{ir}"));
    // The arm converts with ToInt32 (its own blocks) and then stores.
    assert!(ir[store_at..].contains("store i32"), "{ir}");
    let slow = block_body(&ir, "pview.gset.slow")
        .unwrap_or_else(|| panic!("no guarded store exit:\n{ir}"));
    assert!(slow.contains("@js_dyn_index_set_strict("), "{slow}");
    for gone in [
        "@js_typed_array_index_set_dynamic(",
        "@js_typed_array_index_get_dynamic(",
        "tav.set.fast",
    ] {
        assert!(!ir.contains(gone), "{gone} must be gone:\n{ir}");
    }
}

/// A key that may be a string takes no guarded arm: `"buffer"` would rebind
/// the array's storage behind the cached pointer.
#[test]
fn a_possibly_string_key_is_never_guarded() {
    let body = vec![
        let_(
            10,
            false,
            Type::Named("Int32Array".into()),
            int32_new(Expr::Integer(8)),
        ),
        Stmt::Return(Some(get(10, Expr::LocalGet(1))), 0),
    ];
    let ir = probe_ir("gview_any_key", vec![param(1, Type::Any)], body);
    assert!(!ir.contains("pview.gget"), "{ir}");
}

/// `new Int32Array(m)` with `m` an integer local owns its storage, so the
/// guarded tier serves it. With a parameter, only a clone whose entry proved
/// the argument a Number may; the public body sees any caller's argument, an
/// ArrayBuffer included, and must not.
#[test]
fn a_non_object_length_owns_the_storage_and_a_parameter_does_not() {
    let counted = vec![
        let_(20, true, Type::Number, Expr::Integer(4)),
        Stmt::Expr(Expr::LocalSet(
            20,
            Box::new(Expr::Binary {
                byte_offset: 0,
                op: BinaryOp::Add,
                left: Box::new(Expr::LocalGet(20)),
                right: Box::new(Expr::Integer(4)),
            }),
        )),
    ];
    let owned = probe_ir(
        "gview_int_len",
        vec![],
        swap_body(int32_new(Expr::LocalGet(20)), counted),
    );
    assert!(owned.contains("pview.gget.load"), "{owned}");

    let public = probe_functions(
        "gview_param_len",
        vec![param(1, Type::Number)],
        swap_body(int32_new(Expr::LocalGet(1)), vec![]),
    )
    .into_iter()
    .find(|(symbol, _)| !symbol.contains('$'))
    .expect("public probe entry")
    .1;
    assert!(!public.contains("pview."), "{public}");
}

fn arena_ir(class: &str, kind: u8, between: Vec<Stmt>) -> String {
    arena_ir_with_key(class, kind, (BinaryOp::Div, 2), between)
}

/// `const arena = NativeArena.alloc(64); const view = arena.view(TA, 0, 8);
/// <between>; view[k] = k; return view[k]` with `k = p <op> <right>`.
fn arena_ir_with_key(
    class: &str,
    kind: u8,
    (op, right): (BinaryOp, i64),
    between: Vec<Stmt>,
) -> String {
    let byte = kind == perry_hir::TYPED_ARRAY_KIND_UINT8;
    let view = || Box::new(Expr::LocalGet(21));
    let key = || Box::new(Expr::LocalGet(22));
    let mut body = vec![
        let_(
            20,
            false,
            Type::Any,
            Expr::NativeArenaAlloc(Box::new(Expr::Integer(64))),
        ),
        let_(
            21,
            false,
            Type::Named(class.into()),
            Expr::NativeArenaView {
                owner: Box::new(Expr::LocalGet(20)),
                kind,
                byte_offset: Box::new(Expr::Integer(0)),
                length: Box::new(Expr::Integer(8)),
            },
        ),
        let_(
            22,
            false,
            Type::Number,
            Expr::Binary {
                byte_offset: 0,
                op,
                left: Box::new(Expr::LocalGet(1)),
                right: Box::new(Expr::Integer(right)),
            },
        ),
    ];
    body.extend(between);
    body.push(Stmt::Expr(if byte {
        Expr::Uint8ArraySet {
            array: view(),
            index: key(),
            value: key(),
            element_offset: 0,
        }
    } else {
        Expr::IndexSet {
            object: view(),
            index: key(),
            value: key(),
            element_offset: 0,
            byte_offset: 0,
            byte_end: 0,
        }
    }));
    let read = if byte {
        Expr::Uint8ArrayGet {
            array: view(),
            index: key(),
            element_offset: 0,
        }
    } else {
        get(21, Expr::LocalGet(22))
    };
    body.push(Stmt::Return(Some(read), 0));
    probe_ir("gview_arena", vec![param(1, Type::Number)], body)
}

/// Every element kind of an arena view takes the guarded tier, and every
/// access tests the owner's DETACHED bit: `dispose()` on a loop's back edge or
/// behind a call is invisible to the compiler. A clamped store has no arm, as
/// on a plain array.
#[test]
fn an_arena_view_takes_the_guarded_tier_and_tests_for_disposal() {
    let detached = (u64::from(crate::runtime_abi::BYTES_DETACHED) << 16).to_string();
    for (class, kind, lane) in [
        ("Int8Array", perry_hir::TYPED_ARRAY_KIND_INT8, "i8"),
        ("Uint8Array", perry_hir::TYPED_ARRAY_KIND_UINT8, "i8"),
        (
            "Uint8ClampedArray",
            perry_hir::TYPED_ARRAY_KIND_UINT8_CLAMPED,
            "i8",
        ),
        ("Int16Array", perry_hir::TYPED_ARRAY_KIND_INT16, "i16"),
        ("Uint16Array", perry_hir::TYPED_ARRAY_KIND_UINT16, "i16"),
        ("Int32Array", perry_hir::TYPED_ARRAY_KIND_INT32, "i32"),
        ("Uint32Array", perry_hir::TYPED_ARRAY_KIND_UINT32, "i32"),
        ("Float32Array", perry_hir::TYPED_ARRAY_KIND_FLOAT32, "float"),
        (
            "Float64Array",
            perry_hir::TYPED_ARRAY_KIND_FLOAT64,
            "double",
        ),
    ] {
        let ir = arena_ir(class, kind, vec![]);
        let load = block_body(&ir, "pview.gget.load")
            .unwrap_or_else(|| panic!("{class}: no guarded load:\n{ir}"));
        assert!(load.contains(&format!("load {lane}")), "{class}: {load}");
        let clamped = kind == perry_hir::TYPED_ARRAY_KIND_UINT8_CLAMPED;
        assert_eq!(
            ir.contains("pview.gset.store"),
            !clamped,
            "{class}: guarded store:\n{ir}"
        );
        let accesses = ir.matches("= call double @js_dyn_index_get(").count()
            + ir.matches("= call double @js_dyn_index_set_strict(")
                .count();
        let tests = ir
            .lines()
            .filter(|l| l.contains("= and i64 ") && l.ends_with(&format!(", {detached}")))
            .count();
        assert!(tests > 0, "{class}: no disposal test:\n{ir}");
        if !clamped {
            assert_eq!(tests, accesses, "{class}: an access without a test:\n{ir}");
        }
    }
}

/// A view whose arena was disposed above the access keeps the runtime call.
#[test]
fn a_disposed_arena_view_is_not_guarded() {
    let dispose = Stmt::Expr(Expr::NativeArenaDispose(Box::new(Expr::LocalGet(20))));
    for (class, kind) in [
        ("Uint8Array", perry_hir::TYPED_ARRAY_KIND_UINT8),
        ("Uint32Array", perry_hir::TYPED_ARRAY_KIND_UINT32),
    ] {
        let ir = arena_ir(class, kind, vec![dispose.clone()]);
        assert!(!ir.contains("pview."), "{class}: {ir}");
    }
}

/// Counts the disposal tests of `ir` whose other arm throws.
fn throwing_disposal_tests(ir: &str) -> usize {
    ir.lines()
        .filter(|l| l.trim_start().starts_with("br i1") && l.contains("%arena.alive"))
        .count()
}

/// A key that is a proven integer in range keeps the direct access, and each
/// access makes the same disposal test first.
#[test]
fn an_arena_view_under_an_integer_key_tests_for_disposal() {
    for (class, kind) in [
        ("Int8Array", perry_hir::TYPED_ARRAY_KIND_INT8),
        ("Uint8Array", perry_hir::TYPED_ARRAY_KIND_UINT8),
        ("Int16Array", perry_hir::TYPED_ARRAY_KIND_INT16),
        ("Uint16Array", perry_hir::TYPED_ARRAY_KIND_UINT16),
        ("Int32Array", perry_hir::TYPED_ARRAY_KIND_INT32),
        ("Uint32Array", perry_hir::TYPED_ARRAY_KIND_UINT32),
        ("Float32Array", perry_hir::TYPED_ARRAY_KIND_FLOAT32),
        ("Float64Array", perry_hir::TYPED_ARRAY_KIND_FLOAT64),
    ] {
        let ir = arena_ir_with_key(class, kind, (BinaryOp::BitAnd, 7), vec![]);
        let accesses = ir
            .lines()
            .filter(|l| l.starts_with("bufacc.inbounds"))
            .count();
        assert!(accesses >= 2, "{class}: no direct access:\n{ir}");
        assert_eq!(throwing_disposal_tests(&ir), accesses, "{class}:\n{ir}");
        let alive =
            block_body(&ir, "arena.alive").unwrap_or_else(|| panic!("{class}: no live arm:\n{ir}"));
        assert!(alive.contains("%bufacc.inbounds"), "{class}: {alive}");
    }
}

/// The bulk operations read the cached pointer too: one test for each view.
#[test]
fn a_bulk_operation_on_an_arena_view_tests_for_disposal() {
    let view = || Box::new(Expr::LocalGet(21));
    for (bulk, call, tests) in [
        (
            Expr::NativeMemoryFillU32 {
                view: view(),
                value: Box::new(Expr::Integer(0)),
            },
            "call void @llvm.memset.",
            1,
        ),
        (
            Expr::NativeMemoryCopy {
                dst: view(),
                src: view(),
            },
            "call void @llvm.memmove.",
            2,
        ),
    ] {
        let ir = arena_ir(
            "Uint32Array",
            perry_hir::TYPED_ARRAY_KIND_UINT32,
            vec![Stmt::Expr(bulk)],
        );
        let calls = ir.matches(call).count();
        assert!(calls > 0, "no {call}:\n{ir}");
        assert_eq!(throwing_disposal_tests(&ir), tests * calls, "{ir}");
    }
}
