//! Rooting coverage for the computed-store arms repaired in slice 4 (#7637,
//! #7638, #7639) and the remaining #7640 read/write windows, built from HIR
//! rather than from TypeScript.
//!
//! # Why these are unit tests and not gap tests
//!
//! Counted, not assumed. Over the whole `gc-root-dominance` curated corpus (129
//! sources, 149 modules) `js_array_set_length_strict` is **called zero times**,
//! and the two arms that are reached — `js_typed_feedback_array_set_string_key`
//! and `js_typed_feedback_object_set_index_polymorphic` — are reached once each,
//! by a source whose operands provably cannot collect, so the emitted IR is
//! identical with and without the repair.
//!
//! Hand-written probes did not close the gap either, and the reason is
//! structural rather than a failure of imagination: an ordinary
//! `o.k = v` / `o[k] = v` assignment statement lowers to `Expr::PutValueSet`
//! and reaches the dynamic IC (`js_put_value_set_dyn_ic`), NOT the
//! `Expr::PropertySet` / `Expr::IndexSet` arms in these two modules. Six probe
//! shapes were tried — module-const and parameter receivers, string / symbol /
//! `any` keys, inside and outside a function — and every one of them routed
//! past the subject. That is slice 3's finding 4 again: *a branch the corpora
//! cannot reach needs a unit test, and the way to find out is to count, not to
//! read.*
//!
//! # What each test asserts, and why it cannot pass vacuously
//!
//! Each differential test builds the SAME access twice, changing one thing:
//! a later operand is either allocating or inert. The older slice-4 tests
//! compare root-slot widths; the #7640 tests additionally trace each protected
//! call operand back to its own root slot and assert that the slot store is
//! above the allocating operand while the consuming reload is below it. The
//! realloc-barrier regression at the end instead names the exact SSA head
//! consumed by its barrier.
//!
//! - `Expr::Number` ⇒ `expr_may_trigger_gc` is false ⇒ `operand_protection`
//!   returns `Reuse` ⇒ the combinator emits nothing at all, which is the
//!   property that keeps this slice's IR byte-identical on the corpus.
//! - `Expr::Object` ⇒ the window collects ⇒ the operands take slots.
//!
//! So the assertion is a DIFFERENCE between two runs of the same code path,
//! which no amount of corpus drift can turn into a tautology, and deleting the
//! operand group collapses the two counts and turns each test red. Every test
//! also asserts the arm it is about was actually reached, by name — a frame
//! width measured over a store that never got emitted would be hazard 4.

use perry_hir::types::Type;
use perry_hir::{
    BinaryOp, CompareOp, Expr, Function, Module as HirModule, Param, Stmt, UnaryOp, UpdateOp,
};

use super::slice8_rooting_tests::{call_operand_of, producer_line};

/// Compile a one-function module and return its LLVM IR.
fn compile_body(name: &str, body: Vec<Stmt>) -> String {
    compile_body_with_params(name, Vec::new(), body)
}

fn compile_body_with_params(name: &str, params: Vec<Param>, body: Vec<Stmt>) -> String {
    compile_body_with_params_and_strict(name, params, body, true)
}

fn compile_body_with_params_and_strict(
    name: &str,
    params: Vec<Param>,
    body: Vec<Stmt>,
    is_strict: bool,
) -> String {
    let mut hir = HirModule::new(name);
    hir.functions.push(Function {
        byte_offset: 0,
        id: 0,
        name: "build".to_string(),
        type_params: Vec::new(),
        params,
        return_type: Type::Any,
        body,
        is_async: false,
        is_generator: false,
        is_strict,
        is_exported: false,
        captures: Vec::new(),
        decorators: Vec::new(),
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    });
    let opts = crate::CompileOptions {
        emit_ir_only: true,
        ..Default::default()
    };
    let bytes = crate::compile_module(&hir, opts).expect("test module compiles");
    String::from_utf8(bytes).expect("LLVM IR is UTF-8")
}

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

/// How many root slots the module's code reserves.
///
/// Counted under BOTH root lowerings on purpose, because which one runs is an
/// platform decision, and a test that silently measured zero under the
/// other would be a gate that cannot fail. Under the statepoint lowering — the
/// default — a root slot is an `alloca i64`; under the
/// shadow-stack lowering it is a `js_shadow_slot_bind`. Both arms of each
/// comparison are compiled in the same process with the same settings, so only
/// the difference is read.
/// `line` stores a value into a typed home (`store i64 %xnr.bN, ptr %s`) and
/// that value is not the zero that seeds and releases a pooled slot.
fn is_home_value_store(ir: &str, line: &str) -> bool {
    line.trim()
        .strip_prefix("store i64 ")
        .and_then(|rest| rest.split_once(", ptr "))
        .is_some_and(|(word, _)| {
            word.starts_with("%xnr.b")
                && !ir.contains(&format!("  {word} = bitcast double 0.0 to i64\n"))
        })
}

fn root_slots(ir: &str) -> usize {
    ir.matches("alloca i64").count() + ir.matches("@js_shadow_slot_bind(").count()
}

/// Assert that one specific operand consumed by `callee` is stored to a native
/// root above `window_operand`'s production and reloaded from that same slot
/// below it. The tests pin native roots so this checks the actual RS4GC IR,
/// rather than allowing an unrelated allocating expression's slot to satisfy a
/// total-width comparison.
fn assert_call_operand_rooted_across_operand(
    ir: &str,
    callee: &str,
    protected_operand: usize,
    window_operand: usize,
    what: &str,
) {
    let protected = call_operand_of(ir, callee, protected_operand);
    let reload = producer_line(ir, &protected);
    let reload_line = ir.lines().nth(reload).expect("producer line exists");
    assert!(
        reload_line.contains("load i64, ptr "),
        "{what}: {callee} operand {protected_operand} ({protected}) is not reloaded from a \
         native root slot after the collecting operand:\n{ir}"
    );
    let slot = reload_line
        .rsplit_once(", ptr ")
        .map(|(_, tail)| tail.split(',').next().unwrap_or(tail).trim())
        .expect("native root reload names its slot");

    let window = call_operand_of(ir, callee, window_operand);
    let window_line = producer_line(ir, &window);
    assert!(
        reload > window_line,
        "{what}: {callee} operand {protected_operand} is reloaded at line {reload}, above \
         the collecting operand produced at line {window_line}:\n{ir}"
    );

    let store = ir
        .lines()
        .enumerate()
        .take(window_line)
        .filter(|(_, line)| {
            is_home_value_store(ir, line)
                && line
                    .rsplit_once(", ptr ")
                    .is_some_and(|(_, tail)| tail.split(',').next().unwrap_or(tail).trim() == slot)
        })
        .map(|(line, _)| line)
        .last()
        .unwrap_or_else(|| {
            panic!(
                "{what}: root slot {slot} is read below the window but has no non-null store \
                 above it:\n{ir}"
            )
        });
    assert!(
        store < window_line,
        "{what}: root store at line {store} must dominate the collecting operand at line \
         {window_line}:\n{ir}"
    );
}

/// An allocating RHS (`{ a: 1 }`) and an inert one (`1`), so each test can
/// compare the same store under a collecting and a non-collecting window.
fn allocating_value() -> Expr {
    Expr::Object(vec![("a".to_string(), Expr::Number(1.0))])
}

fn inert_value() -> Expr {
    Expr::Number(1.0)
}

fn calls(ir: &str, callee: &str) -> bool {
    let needle = format!("@{callee}(");
    ir.lines()
        .any(|line| line.contains(&needle) && !line.trim_start().starts_with("declare"))
}

/// A fixed-length Float64Array view over native-arena storage. Unlike a fresh
/// inline typed array, its cached `data_slot` can become invalid across user
/// code (arena disposal) and is not rewritten when GC rewrites side-table
/// backing pointers.
fn with_native_f64_view(tail: Stmt) -> Vec<Stmt> {
    vec![
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: 10,
            name: "owner".to_string(),
            ty: Type::Any,
            mutable: false,
            init: Some(Expr::NativeArenaAlloc(Box::new(Expr::Integer(64)))),
        },
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: 11,
            name: "view".to_string(),
            ty: Type::Named("Float64Array".to_string()),
            mutable: false,
            init: Some(Expr::NativeArenaView {
                owner: Box::new(Expr::LocalGet(10)),
                kind: perry_hir::TYPED_ARRAY_KIND_FLOAT64,
                byte_offset: Box::new(Expr::Integer(0)),
                length: Box::new(Expr::Integer(8)),
            }),
        },
        tail,
    ]
}

/// Assert the store arm named by `callee` was emitted, then that an allocating
/// RHS costs strictly more root slots than an inert one.
fn assert_operands_rooted_only_when_the_window_collects(
    label: &str,
    callee: &str,
    build: impl Fn(Expr) -> Vec<Stmt>,
) {
    assert_store_window(label, callee, true, build);
}

fn assert_store_window(label: &str, callee: &str, strict: bool, build: impl Fn(Expr) -> Vec<Stmt>) {
    let compile =
        |name: &str, value| compile_body_with_params_and_strict(name, vec![], build(value), strict);
    let hot = compile(&format!("{label}_hot"), allocating_value());
    let cold = compile(&format!("{label}_cold"), inert_value());

    // Subject liveness first: a frame width measured over a store that never
    // got emitted proves nothing (CLAUDE.md hazard 4).
    assert!(
        hot.contains(&format!("@{callee}(")),
        "{label}: the arm under test was not reached — no call to @{callee}:\n{hot}"
    );
    assert!(
        cold.contains(&format!("@{callee}(")),
        "{label}: the inert arm took a different path, so the two runs are not \
         comparable — no call to @{callee}:\n{cold}"
    );

    let hot_slots = root_slots(&hot);
    let cold_slots = root_slots(&cold);
    assert!(
        hot_slots > cold_slots,
        "{label}: an allocating RHS must put the store's operands in root slots. \
         The module reserved {hot_slots} root slots with an allocating RHS and \
         {cold_slots} with an inert one — equal means the operand group is gone \
         and the receiver (and key) are live in bare registers across the RHS \
         again."
    );
}

/// #7637 — `arr.length = f()`. The receiver is lowered first because
/// `Set(O, "length", v, true)` evaluates the reference before the value, and
/// `js_array_set_length_strict` then truncates through whatever address the
/// register still holds.
#[test]
fn arr_length_store_roots_the_receiver_across_an_allocating_rhs() {
    assert_operands_rooted_only_when_the_window_collects(
        "arr_length",
        "js_array_set_length_strict",
        |value| {
            vec![
                Stmt::Let {
                    lexical: false,
                    byte_offset: 0,
                    id: 1,
                    name: "arr".to_string(),
                    ty: Type::Array(Box::new(Type::Number)),
                    mutable: false,
                    init: Some(Expr::Array(
                        vec![Expr::Number(1.0), Expr::Number(2.0)],
                        None,
                    )),
                },
                Stmt::Expr(Expr::PropertySet {
                    object: Box::new(Expr::LocalGet(1)),
                    property: "length".to_string(),
                    value: Box::new(value),
                    byte_offset: 0,
                    byte_end: 0,
                }),
            ]
        },
    );
}

/// #7638 arm 2 — `arr[stringKey] = f()`. The key is a heap string by
/// construction on this arm and `unbox_str_handle` below the RHS would hand the
/// setter a pre-move `StringHeader*`.
#[test]
fn array_string_key_store_roots_both_operands_across_an_allocating_rhs() {
    let build = |value| {
        vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "arr".to_string(),
                ty: Type::Array(Box::new(Type::Any)),
                mutable: false,
                init: Some(Expr::Array(vec![Expr::Number(1.0)], None)),
            },
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 2,
                name: "key".to_string(),
                ty: Type::String,
                mutable: false,
                init: Some(Expr::String("k".to_string())),
            },
            Stmt::Expr(Expr::index_set_at(
                Box::new(Expr::LocalGet(1)),
                Box::new(Expr::LocalGet(2)),
                Box::new(value),
                0,
            )),
        ]
    };
    assert_store_window(
        "array_string_key",
        "js_typed_feedback_array_set_string_key",
        false,
        build,
    );
    assert_store_window("strict_array_string_key", "js_put_value_set", true, build);
}

/// #7639 arm 1 — the polymorphic `o[k] = f()` fallback, reached when nothing
/// about the receiver or the key is statically known. It guarded neither
/// operand, and it is the arm where both are heap values by default.
#[test]
fn polymorphic_index_store_roots_both_operands_across_an_allocating_rhs() {
    assert_operands_rooted_only_when_the_window_collects(
        "polymorphic_index",
        "js_typed_feedback_object_set_index_polymorphic",
        |value| {
            vec![
                Stmt::Let {
                    lexical: false,
                    byte_offset: 0,
                    id: 1,
                    name: "recv".to_string(),
                    ty: Type::Any,
                    mutable: false,
                    init: Some(Expr::Object(Vec::new())),
                },
                Stmt::Let {
                    lexical: false,
                    byte_offset: 0,
                    id: 2,
                    name: "key".to_string(),
                    ty: Type::Any,
                    mutable: false,
                    init: Some(Expr::Object(Vec::new())),
                },
                Stmt::Expr(Expr::index_set_at(
                    Box::new(Expr::LocalGet(1)),
                    Box::new(Expr::LocalGet(2)),
                    Box::new(value),
                    0,
                )),
            ]
        },
    );
}

/// #7640 B tail — declared typed-array dispatch still accepts an arbitrary
/// property key. Evaluating that key may collect before the runtime helper
/// consumes the receiver.
#[test]
fn typed_array_runtime_key_read_roots_receiver_only_when_key_collects() {
    let _native_roots = crate::codegen::helpers::NativeRootsPin::scan();
    let compile = |label: &str, key: Expr| {
        compile_body_with_params(
            label,
            vec![param(1, "ta", Type::Named("Int32Array".to_string()))],
            vec![Stmt::Return(
                Some(Expr::index_get_at(
                    Box::new(Expr::LocalGet(1)),
                    Box::new(key),
                    0,
                )),
                0,
            )],
        )
    };
    let collecting = compile("ta_runtime_key_collecting", allocating_value());
    let inert = compile("ta_runtime_key_inert", Expr::Undefined);
    // The runtime-key read takes the guarded inline typed-array arm, whose
    // single out-of-line exit is the complete dynamic `[[Get]]`.
    let callee = "@js_dyn_index_get(";
    assert!(
        collecting.contains(callee) && inert.contains(callee),
        "both fixtures must reach the typed-array runtime-key arm:\n{collecting}\n{inert}"
    );
    assert_call_operand_rooted_across_operand(
        &collecting,
        "js_dyn_index_get",
        0,
        1,
        "the typed-array receiver",
    );
    assert_eq!(
        root_slots(&collecting),
        root_slots(&inert) + 1,
        "the inert key must add no temporary root, while the collecting key adds exactly \
         the receiver root"
    );
}

/// #7640 A tail — the runtime-key store consumes receiver, key, and value only
/// after all three JavaScript operands have been evaluated.
#[test]
fn typed_array_runtime_key_store_roots_operands_only_when_rhs_collects() {
    let _native_roots = crate::codegen::helpers::NativeRootsPin::scan();
    let compile = |label: &str, value: Expr| {
        compile_body_with_params(
            label,
            vec![
                param(1, "ta", Type::Named("Int32Array".to_string())),
                param(2, "key", Type::Any),
            ],
            vec![Stmt::Expr(Expr::index_set_at(
                Box::new(Expr::LocalGet(1)),
                Box::new(Expr::LocalGet(2)),
                Box::new(value),
                0,
            ))],
        )
    };
    let collecting = compile("ta_runtime_store_collecting", allocating_value());
    let inert = compile("ta_runtime_store_inert", inert_value());
    // The runtime-key store takes the guarded inline typed-array arm, whose
    // single out-of-line exit is the complete dynamic `[[Set]]`.
    let callee = "@js_dyn_index_set_strict(";
    assert!(
        collecting.contains(callee) && inert.contains(callee),
        "both fixtures must reach the typed-array runtime-key store arm:\n{collecting}\n{inert}"
    );
    assert_call_operand_rooted_across_operand(
        &collecting,
        "js_dyn_index_set_strict",
        0,
        2,
        "the typed-array receiver",
    );
    assert_call_operand_rooted_across_operand(
        &collecting,
        "js_dyn_index_set_strict",
        1,
        2,
        "the typed-array property key",
    );
    assert_eq!(
        root_slots(&collecting),
        root_slots(&inert) + 2,
        "the inert RHS must add no temporary roots, while the collecting RHS adds exactly \
         the receiver and key roots"
    );
}

/// #7640 A tail — the #5525 inline dynamic typed-array route accepts erased
/// receiver/key types, then lowers a custom-representation RHS before either
/// is consumed by the guard diamond.
#[test]
fn erased_receiver_inline_store_roots_receiver_and_key_across_rhs() {
    let _native_roots = crate::codegen::helpers::NativeRootsPin::scan();
    let compile = |label: &str, value: Expr| {
        compile_body_with_params(
            label,
            vec![param(1, "receiver", Type::Any), param(2, "key", Type::Any)],
            vec![Stmt::Expr(Expr::index_set_at(
                Box::new(Expr::LocalGet(1)),
                Box::new(Expr::LocalGet(2)),
                Box::new(value),
                0,
            ))],
        )
    };
    let collecting = compile("erased_store_collecting", allocating_value());
    let inert = compile("erased_store_inert", inert_value());
    let callee = "@js_dyn_index_set_strict(";
    assert!(
        collecting.contains(callee) && inert.contains(callee),
        "both fixtures must reach the #5525 inline dynamic-store arm:\n{collecting}\n{inert}"
    );
    assert_call_operand_rooted_across_operand(
        &collecting,
        "js_dyn_index_set_strict",
        0,
        2,
        "the erased receiver",
    );
    assert_call_operand_rooted_across_operand(
        &collecting,
        "js_dyn_index_set_strict",
        1,
        2,
        "the erased property key",
    );
    assert_eq!(
        call_operand_of(&collecting, "js_dyn_index_set_strict", 3),
        "1",
        "ES module computed stores must preserve strict assignment semantics"
    );
    assert_eq!(
        root_slots(&collecting),
        root_slots(&inert) + 2,
        "the inert RHS must add no temporary roots, while the collecting RHS adds exactly \
         the erased receiver and key roots"
    );
}

/// A source-text module is strict, but its top-level statements are emitted in
/// a synthetic module-init function that is not itself marked strict. When a
/// strict `PutValueSet` takes the untyped index-store optimization, preserve
/// the reference's flag rather than substituting the container function's.
#[test]
fn put_value_index_fast_path_preserves_explicit_module_strictness() {
    let _native_roots = crate::codegen::helpers::NativeRootsPin::scan();
    let receiver = Expr::LocalGet(1);
    let ir = compile_body_with_params_and_strict(
        "strict_put_value_index_fast_path",
        vec![param(1, "receiver", Type::Any), param(2, "key", Type::Any)],
        vec![Stmt::Expr(Expr::PutValueSet {
            target: Box::new(receiver.clone()),
            key: Box::new(Expr::LocalGet(2)),
            value: Box::new(Expr::Integer(1)),
            receiver: Box::new(receiver),
            strict: true,
            element_offset: 0,
            byte_offset: 0,
            byte_end: 0,
        })],
        false,
    );

    assert_eq!(
        call_operand_of(&ir, "js_dyn_index_set_strict", 3),
        "1",
        "the strict PutValue reference must survive a non-strict module-init container"
    );
}

/// #7640 E follow-up — a cached `BufferViewSlot::data_slot` is safe across a
/// collecting operand only when the construction proves fresh inline storage.
/// An access to an arena view must decline that path before it evaluates either
/// operand. The guarded tier may take it: it tests for disposal afterwards, and
/// the bytes of an arena stay where they are until then.
#[test]
fn collecting_native_view_operands_decline_the_cached_pointer_fast_path() {
    let inert_store = compile_body(
        "native_view_inert_store",
        with_native_f64_view(Stmt::Expr(Expr::index_set_at(
            Box::new(Expr::LocalGet(11)),
            Box::new(Expr::Integer(0)),
            Box::new(Expr::Number(1.0)),
            0,
        ))),
    );
    assert!(
        !calls(&inert_store, "js_typed_array_set"),
        "an inert RHS on a proven fixed-length view should retain the inline store:\n{inert_store}"
    );
    assert!(
        inert_store.lines().any(|line| {
            line.trim_start().starts_with("store double 1.0, ptr ") && line.contains("!alias.scope")
        }),
        "the inert fixture must actually emit the native element store, not merely avoid the \
         runtime fallback:\n{inert_store}"
    );

    let collecting_store = compile_body(
        "native_view_collecting_store",
        with_native_f64_view(Stmt::Expr(Expr::index_set_at(
            Box::new(Expr::LocalGet(11)),
            Box::new(Expr::Integer(0)),
            Box::new(Expr::NumberCoerce(Box::new(allocating_value()))),
            0,
        ))),
    );
    assert!(
        !collecting_store
            .lines()
            .any(|line| line.trim_start().starts_with("store double")
                && line.contains("!alias.scope"))
            && (calls(&collecting_store, "js_typed_array_set")
                || calls(&collecting_store, "js_dyn_index_set_strict")),
        "a collecting RHS must not reuse a native view's cached raw data pointer, and must \
         reach a dispatcher that re-resolves the receiver:\n{collecting_store}"
    );

    let collecting_index = Expr::Binary {
        byte_offset: 0,
        op: BinaryOp::BitAnd,
        left: Box::new(Expr::NumberCoerce(Box::new(allocating_value()))),
        right: Box::new(Expr::Integer(0)),
    };
    let collecting_load = compile_body(
        "native_view_collecting_load",
        with_native_f64_view(Stmt::Return(
            Some(Expr::index_get_at(
                Box::new(Expr::LocalGet(11)),
                Box::new(collecting_index),
                0,
            )),
            0,
        )),
    );
    // The index may dispose the arena, so the guarded tier must test that after
    // the index ran and before the element load.
    let coerce = collecting_load.rfind("call double @js_number_from_value(");
    let detached = (u64::from(crate::runtime_abi::BYTES_DETACHED) << 16).to_string();
    let test = collecting_load.find(&format!(", {detached}\n"));
    let load = collecting_load.find("\npview.gget.load");
    assert!(
        coerce.is_some() && coerce < test && test < load,
        "a collecting proven index must be followed by the disposal test, then the load:\n\
         {collecting_load}"
    );
}

fn compile_masked_window_with_key(
    name: &str,
    key_ty: Type,
    key_mutable: bool,
    mut body: Vec<Stmt>,
) -> String {
    let mut params = vec![param(1, "view", Type::Any)];
    if matches!(key_ty, Type::Int32) {
        // The inert control needs a runtime-derived fact, not an annotation:
        // a generic-ABI Int32 parameter can still receive an object. Keep the
        // standalone-update controls can separately exercise the collector's
        // literal-seeded integer recurrence proof.
        body.insert(
            0,
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 2,
                name: "key".to_string(),
                ty: Type::Any,
                mutable: key_mutable,
                init: Some(Expr::Integer(0)),
            },
        );
    } else {
        params.push(param(2, "key", key_ty));
    }
    compile_body_with_params(name, params, body)
}

fn compile_masked_window_loop(key_ty: Type, value: Expr) -> String {
    compile_masked_window_with_key(
        "masked_window_coercion",
        key_ty,
        false,
        vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 3,
                name: "sum".to_string(),
                ty: Type::Number,
                mutable: true,
                init: Some(Expr::Number(0.0)),
            },
            Stmt::For {
                init: Some(Box::new(Stmt::Let {
                    lexical: false,
                    byte_offset: 0,
                    id: 4,
                    name: "i".to_string(),
                    ty: Type::Any,
                    mutable: true,
                    init: Some(Expr::Integer(0)),
                })),
                condition: Some(Expr::Compare {
                    byte_offset: 0,
                    op: CompareOp::Lt,
                    left: Box::new(Expr::LocalGet(4)),
                    right: Box::new(Expr::Integer(2)),
                }),
                update: Some(Expr::Update {
                    id: 4,
                    op: UpdateOp::Increment,
                    prefix: false,
                }),
                body: vec![Stmt::Expr(Expr::LocalSet(3, Box::new(value)))],
            },
            Stmt::Return(Some(Expr::LocalGet(3)), 0),
        ],
    )
}

fn masked_window_index_coercion_loop(key_ty: Type) -> String {
    let masked_index = Expr::Binary {
        byte_offset: 0,
        op: BinaryOp::BitAnd,
        left: Box::new(Expr::Unary {
            op: UnaryOp::Pos,
            operand: Box::new(Expr::LocalGet(2)),
        }),
        right: Box::new(Expr::Integer(7)),
    };
    compile_masked_window_with_key(
        "masked_window_index_coercion",
        key_ty,
        false,
        vec![
            Stmt::For {
                init: Some(Box::new(Stmt::Let {
                    lexical: false,
                    byte_offset: 0,
                    id: 4,
                    name: "i".to_string(),
                    ty: Type::Any,
                    mutable: true,
                    init: Some(Expr::Integer(0)),
                })),
                condition: Some(Expr::Compare {
                    byte_offset: 0,
                    op: CompareOp::Lt,
                    left: Box::new(Expr::LocalGet(4)),
                    right: Box::new(Expr::Integer(2)),
                }),
                update: Some(Expr::Update {
                    id: 4,
                    op: UpdateOp::Increment,
                    prefix: false,
                }),
                // A bare read isolates the property under test: whether the
                // unary index coercion is non-collecting.
                body: vec![Stmt::Expr(Expr::index_get_at(
                    Box::new(Expr::LocalGet(1)),
                    Box::new(masked_index),
                    0,
                ))],
            },
            Stmt::Return(Some(Expr::Integer(0)), 0),
        ],
    )
}

fn masked_window_rhs_coercion_loop(key_ty: Type) -> String {
    let read = |index| {
        Expr::index_get_at(
            Box::new(Expr::LocalGet(1)),
            Box::new(Expr::Integer(index)),
            0,
        )
    };
    compile_masked_window_loop(
        key_ty,
        Expr::Binary {
            byte_offset: 0,
            op: BinaryOp::Add,
            left: Box::new(Expr::Binary {
                byte_offset: 0,
                op: BinaryOp::Add,
                left: Box::new(read(0)),
                right: Box::new(Expr::Unary {
                    op: UnaryOp::Pos,
                    operand: Box::new(Expr::LocalGet(2)),
                }),
            }),
            right: Box::new(read(1)),
        },
    )
}

fn masked_window_rhs_coercion_region(key_ty: Type) -> String {
    let value = || {
        let read = |index| {
            Expr::index_get_at(
                Box::new(Expr::LocalGet(1)),
                Box::new(Expr::Integer(index)),
                0,
            )
        };
        Expr::Binary {
            byte_offset: 0,
            op: BinaryOp::Add,
            left: Box::new(Expr::Binary {
                byte_offset: 0,
                op: BinaryOp::Add,
                left: Box::new(read(0)),
                right: Box::new(Expr::Unary {
                    op: UnaryOp::Pos,
                    operand: Box::new(Expr::LocalGet(2)),
                }),
            }),
            right: Box::new(read(1)),
        }
    };
    let mut body = vec![Stmt::Let {
        lexical: false,
        byte_offset: 0,
        id: 3,
        name: "sum".into(),
        ty: Type::Number,
        init: Some(Expr::Number(0.0)),
        mutable: true,
    }];
    for _ in 0..4 {
        body.push(Stmt::Expr(Expr::LocalSet(3, Box::new(value()))));
    }
    body.push(Stmt::Return(Some(Expr::LocalGet(3)), 0));
    compile_masked_window_with_key("masked_window_rhs_coercion_region", key_ty, false, body)
}

fn masked_window_pair_sum() -> Expr {
    let read = |index| {
        Expr::index_get_at(
            Box::new(Expr::LocalGet(1)),
            Box::new(Expr::Integer(index)),
            0,
        )
    };
    Expr::Binary {
        byte_offset: 0,
        op: BinaryOp::Add,
        left: Box::new(read(0)),
        right: Box::new(read(1)),
    }
}

fn masked_window_standalone_update_loop(key_ty: Type) -> String {
    compile_masked_window_with_key(
        "masked_window_standalone_update_loop",
        key_ty,
        true,
        vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 3,
                name: "sum".into(),
                ty: Type::Number,
                init: Some(Expr::Number(0.0)),
                mutable: true,
            },
            Stmt::For {
                init: Some(Box::new(Stmt::Let {
                    lexical: false,
                    byte_offset: 0,
                    id: 4,
                    name: "i".into(),
                    ty: Type::Any,
                    init: Some(Expr::Integer(0)),
                    mutable: true,
                })),
                condition: Some(Expr::Compare {
                    byte_offset: 0,
                    op: CompareOp::Lt,
                    left: Box::new(Expr::LocalGet(4)),
                    right: Box::new(Expr::Integer(2)),
                }),
                update: Some(Expr::Update {
                    id: 4,
                    op: UpdateOp::Increment,
                    prefix: false,
                }),
                body: vec![
                    Stmt::Expr(Expr::LocalSet(3, Box::new(masked_window_pair_sum()))),
                    Stmt::Expr(Expr::Update {
                        id: 2,
                        op: UpdateOp::Increment,
                        prefix: false,
                    }),
                    Stmt::Expr(Expr::LocalSet(3, Box::new(masked_window_pair_sum()))),
                ],
            },
            Stmt::Return(Some(Expr::LocalGet(3)), 0),
        ],
    )
}

fn masked_window_standalone_update_region(key_ty: Type) -> String {
    let mut body = vec![Stmt::Let {
        lexical: false,
        byte_offset: 0,
        id: 3,
        name: "sum".into(),
        ty: Type::Number,
        init: Some(Expr::Number(0.0)),
        mutable: true,
    }];
    body.push(Stmt::Expr(Expr::LocalSet(
        3,
        Box::new(masked_window_pair_sum()),
    )));
    body.push(Stmt::Expr(Expr::Update {
        id: 2,
        op: UpdateOp::Increment,
        prefix: false,
    }));
    for _ in 0..3 {
        body.push(Stmt::Expr(Expr::LocalSet(
            3,
            Box::new(masked_window_pair_sum()),
        )));
    }
    body.push(Stmt::Return(Some(Expr::LocalGet(3)), 0));
    compile_masked_window_with_key("masked_window_standalone_update_region", key_ty, true, body)
}

/// #7640 E review follow-up — unary `+` over an `any` key can invoke user
/// coercion even though the surrounding mask has a static index window. Such
/// an index must decline before a typed-array tier hoists its raw data pointer;
/// the same shape with a literal-seeded integer local proves the fast tier
/// remains live without trusting a parameter annotation.
#[test]
fn collecting_masked_window_index_declines_the_hoisted_pointer_tier() {
    let inert = masked_window_index_coercion_loop(Type::Int32);
    assert!(
        inert.contains("for.packed_f64_range_fast_ta_i32"),
        "the inert control must exercise the masked Int32Array tier:\n{inert}"
    );

    let collecting = masked_window_index_coercion_loop(Type::Any);
    assert!(
        calls(&collecting, "js_dynamic_pos"),
        "unary + over an any key must exercise the collecting coercion witness:\n{collecting}"
    );
    assert!(
        !collecting.contains("for.packed_f64_range_fast_ta_i32"),
        "a collecting masked index must decline before the tier hoists a raw backing pointer:\n\
         {collecting}"
    );
}

/// The same proof must cover coercion BETWEEN masked reads, not only inside an
/// index. Otherwise the second read consumes the tier's hoisted pointer after
/// `+key` has been allowed to run user code and move or dispose its backing.
#[test]
fn collecting_rhs_between_masked_reads_declines_the_hoisted_pointer_tier() {
    let inert = masked_window_rhs_coercion_loop(Type::Int32);
    assert!(
        inert.contains("for.packed_f64_range_fast_ta_i32"),
        "the inert RHS control must retain the masked Int32Array tier:\n{inert}"
    );

    let collecting = masked_window_rhs_coercion_loop(Type::Any);
    assert!(
        calls(&collecting, "js_dynamic_pos"),
        "the any-typed RHS must exercise the user-coercion witness:\n{collecting}"
    );
    assert!(
        !collecting.contains("for.packed_f64_range_fast_ta_i32"),
        "collecting coercion between masked reads must decline the hoisted-pointer tier:\n\
         {collecting}"
    );
}

/// The straight-line masked region installs the same pointer facts, including
/// for later store operands. Exercise that caller independently of the loop
/// matcher so the shared whole-expression gate cannot regress on either path.
#[test]
fn collecting_rhs_declines_the_straight_line_masked_region() {
    let inert = masked_window_rhs_coercion_region(Type::Int32);
    assert!(
        inert.contains("masked_region.ta_i32.preheader"),
        "the inert RHS control must retain straight-line masked versioning:\n{inert}"
    );

    let collecting = masked_window_rhs_coercion_region(Type::Any);
    assert!(
        calls(&collecting, "js_dynamic_pos"),
        "the any-typed region RHS must exercise the user-coercion witness:\n{collecting}"
    );
    assert!(
        !collecting.contains("masked_region.ta_i32.preheader"),
        "collecting coercion must decline the straight-line masked region:\n{collecting}"
    );
}

/// A standalone update is not part of an index/RHS tree, but it executes in
/// the same hoisted-pointer copy between masked reads. `any++` can run user
/// ToNumeric hooks; a literal-seeded integer recurrence remains call-free.
#[test]
fn collecting_standalone_update_declines_the_masked_loop() {
    let inert = masked_window_standalone_update_loop(Type::Int32);
    assert!(
        inert.contains("for.packed_f64_range_fast_ta_i32"),
        "an inert standalone update must retain the masked loop tier:\n{inert}"
    );

    let collecting = masked_window_standalone_update_loop(Type::Any);
    assert!(
        calls(&collecting, "js_to_numeric"),
        "an any-typed standalone update must exercise collecting ToNumeric:\n{collecting}"
    );
    assert!(
        !collecting.contains("for.packed_f64_range_fast_ta_i32"),
        "collecting standalone update must decline the hoisted-pointer loop tier:\n{collecting}"
    );
}

/// Straight-line region matching has its own standalone-Update arm and must
/// apply the identical inert-target gate before spanning later masked reads.
#[test]
fn collecting_standalone_update_declines_the_masked_region() {
    let inert = masked_window_standalone_update_region(Type::Int32);
    assert!(
        inert.contains("masked_region.ta_i32.preheader"),
        "an inert standalone update must retain straight-line versioning:\n{inert}"
    );

    let collecting = masked_window_standalone_update_region(Type::Any);
    assert!(
        calls(&collecting, "js_to_numeric"),
        "an any-typed region update must exercise collecting ToNumeric:\n{collecting}"
    );
    assert!(
        !collecting.contains("masked_region.ta_i32.preheader"),
        "collecting standalone update must decline the straight-line masked region:\n{collecting}"
    );
}

/// #7640 E — the array-grow helper may return a replacement allocation. The
/// write barrier on that path must therefore shade through the returned head,
/// not the raw receiver handle computed before the call.
#[test]
fn growing_array_store_uses_the_reallocated_head_for_its_barrier() {
    let ir = compile_body(
        "array_grow_barrier_head",
        vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "arr".to_string(),
                ty: Type::Array(Box::new(Type::Any)),
                mutable: false,
                init: Some(Expr::Array(vec![Expr::Undefined], None)),
            },
            Stmt::Expr(Expr::index_set_at(
                Box::new(Expr::LocalGet(1)),
                Box::new(Expr::Integer(8)),
                Box::new(allocating_value()),
                0,
            )),
        ],
    );
    let realloc_call = ir
        .lines()
        .find(|line| line.contains(" = call i64 @js_array_set_f64_extend"))
        .unwrap_or_else(|| panic!("fixture never emitted the realloc path:\n{ir}"));
    let new_head = realloc_call
        .split_once(" = ")
        .map(|(result, _)| result.trim())
        .expect("realloc call has an SSA result");
    let realloc_label = ir
        .lines()
        .position(|line| line.starts_with("idxset.realloc."))
        .unwrap_or_else(|| panic!("fixture never emitted an idxset.realloc block:\n{ir}"));
    let realloc_body = ir
        .lines()
        .skip(realloc_label + 1)
        .take_while(|line| line.starts_with(char::is_whitespace) || line.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    let barrier = realloc_body
        .lines()
        .find(|line| line.contains("@js_write_barrier_slot"))
        .unwrap_or_else(|| panic!("realloc path lost its write barrier:\n{realloc_body}"));
    assert!(
        barrier.contains(&format!("i64 {new_head}")),
        "the realloc-path barrier must use {new_head}, returned by the grow helper; got `{barrier}`"
    );
}

/// R-APPEND-GROW in the slot-local fast store (`lower_index_set_fast`): a
/// dense append (`arr[1]` on a one-element literal) that finds the array full
/// asks `js_array_grow_for_push` for room, writes the grown head to the slot
/// and stores through `extend_inline` into that head; a declined grow keeps
/// the runtime extend.
#[test]
fn a_full_dense_append_grows_into_extend_inline() {
    let ir = compile_body(
        "array_append_grow",
        vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 1,
                name: "arr".to_string(),
                ty: Type::Array(Box::new(Type::Any)),
                mutable: false,
                init: Some(Expr::Array(vec![Expr::Undefined], None)),
            },
            Stmt::Expr(Expr::index_set_at(
                Box::new(Expr::LocalGet(1)),
                Box::new(Expr::Integer(1)),
                Box::new(allocating_value()),
                0,
            )),
        ],
    );
    let block = |label: &str| -> String {
        let start = ir
            .lines()
            .position(|line| {
                line.strip_prefix(label)
                    .and_then(|r| r.strip_prefix('.'))
                    .is_some_and(|r| r.trim_end_matches(':').chars().all(|c| c.is_ascii_digit()))
            })
            .unwrap_or_else(|| panic!("no {label} block:\n{ir}"));
        ir.lines()
            .skip(start + 1)
            .take_while(|line| line.starts_with(char::is_whitespace))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let call = block("idxset.grow.call");
    assert!(call.contains("@js_array_grow_for_push("), "{call}");
    let grown = block("idxset.grown");
    assert!(grown.contains("store "), "slot write-back\n{grown}");
    assert!(grown.contains("idxset.extend_inline."), "{grown}");
    let ext = block("idxset.extend_inline");
    assert!(
        ext.lines().next().is_some_and(|l| l.contains("phi i64")),
        "extend_inline stores into the grown head\n{ext}"
    );
    assert!(
        ir.contains(" = call i64 @js_array_set_f64_extend"),
        "a declined grow keeps the runtime extend:\n{ir}"
    );
}

/// #11635 — `F.prototype.x = f()` for a function declaration `F`
/// (`Expr::RegisterFunctionPrototypeMethod`). `F` is evaluated first and was
/// held in a register across the value's lowering, so an evacuating minor
/// inside the value's call left `js_register_function_prototype_method`
/// reading the retired closure (moment 2.31.0's `proto.toIsoString =
/// deprecate(...)`). The function operand here is a call result — a value no
/// local slot can re-derive — so only a temp root can carry it across the
/// window. Its reload must sit below the allocating value and its store above.
#[test]
fn function_prototype_registration_roots_the_function_across_an_allocating_value() {
    let make_func = Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::LocalGet(1)),
        args: Vec::new(),
        type_args: Vec::new(),
        byte_offset: 0,
        callee_text: None,
    };
    let ir = compile_body_with_params(
        "func_proto_register",
        vec![param(1, "mk", Type::Any)],
        vec![Stmt::Expr(Expr::RegisterFunctionPrototypeMethod {
            func: Box::new(make_func),
            method_name: "toIsoString".to_string(),
            value: Box::new(allocating_value()),
        })],
    );
    assert!(
        calls(&ir, "js_register_function_prototype_method"),
        "the registration arm was not reached:\n{ir}"
    );
    // The value operand is itself rooted across the registration call, so it
    // reaches the call as a reload; the window is the value's ALLOCATION.
    let alloc = ir
        .lines()
        .position(|l| l.contains("@js_object_alloc") && !l.trim_start().starts_with("declare"))
        .unwrap_or_else(|| panic!("the allocating value was not emitted:\n{ir}"));
    let func = call_operand_of(&ir, "js_register_function_prototype_method", 0);
    let reload = producer_line(&ir, &func);
    let reload_line = ir.lines().nth(reload).expect("producer line exists");
    assert!(
        reload_line.contains("load i64, ptr "),
        "the function operand ({func}) is not reloaded from a root slot:\n{ir}"
    );
    assert!(
        reload > alloc,
        "the function operand is reloaded at line {reload}, above the value's allocation at \
         line {alloc}, so the register it names can be from-space:\n{ir}"
    );
    let slot = reload_line
        .rsplit_once(", ptr ")
        .map(|(_, tail)| tail.split(',').next().unwrap_or(tail).trim())
        .expect("a root reload names its slot");
    assert!(
        ir.lines().take(alloc).any(|l| is_home_value_store(&ir, l)
            && l.rsplit_once(", ptr ").is_some_and(|(_, tail)| tail
                .split(',')
                .next()
                .unwrap_or(tail)
                .trim()
                == slot)),
        "root slot {slot} has no store above the value's allocation:\n{ir}"
    );
}

/// `root_slots` reads the scan spelling of a home and nothing else.
#[test]
fn root_slots_counts_homes_and_shadow_binds_only_computed_store() {
    let ir = "  %a = alloca double\n  %b = alloca i64\n  %c = alloca i32\n  %d = alloca ptr\n  call void @js_shadow_slot_bind(i32 0, ptr %b)\n";
    assert_eq!(root_slots(ir), 2);
    assert_eq!(
        root_slots("  %a = alloca double\n  %c = alloca [6 x i64]\n"),
        0
    );
}

/// A value store is told from the zero that seeds and releases a home, and from a store of another type.
#[test]
fn is_home_value_store_tells_a_value_from_the_release_zero() {
    let ir = "  %xnr.b1 = bitcast double %v to i64\n  store i64 %xnr.b1, ptr %s\n  %xnr.b2 = bitcast double 0.0 to i64\n  store i64 %xnr.b2, ptr %s\n";
    assert!(is_home_value_store(ir, "  store i64 %xnr.b1, ptr %s"));
    assert!(!is_home_value_store(ir, "  store i64 %xnr.b2, ptr %s"));
    assert!(!is_home_value_store(ir, "  store double %v, ptr %s"));
    assert!(!is_home_value_store(ir, "  store i64 %n, ptr %s"));
}
