//! Small self-contained codegen helpers (arg-array marshalling, NaN-box
//! unboxing, globalThis builtin-name tables) extracted from `expr.rs`,
//! issue #1098. Pure move — no logic changes.

use anyhow::Result;
use perry_hir::types::Type as HirType;
use perry_hir::{BinaryOp, Expr, UnaryOp};

use super::{FnCtx, lower_expr};
use crate::block::LlBlock;
use crate::nanbox::POINTER_MASK_I64;
use crate::types::{DOUBLE, I32, I64};

/// A class constructor as a VALUE (#11414): the class's per-agent function
/// object. `js_class_value` never collects (`gc_call_effects`) and the object
/// is pinned for the agent's life, so the result needs no root.
pub(crate) fn emit_class_value(blk: &mut LlBlock, class_id: u32) -> String {
    blk.call(
        DOUBLE,
        "js_class_value",
        &[(I32, &(class_id as i32).to_string())],
    )
}

/// Static-type predicate: the type's runtime array layout has no pointer
/// payloads, so a pointer-mask layout note isn't necessary for stores.
/// Folded into the codegen for `IndexSet` / `ArrayPush` to skip the
/// note-emission path on statically-numeric arrays.
pub(crate) fn type_has_numeric_pointer_free_array_layout(ty: &HirType) -> bool {
    match ty {
        HirType::Array(elem) => matches!(elem.as_ref(), HirType::Number | HirType::Int32),
        // #6011: `new Array<number>(n)` declarations carry the generic
        // spelling; treat it exactly like `Array(Number)` so number-context
        // element reads keep their coerced fallback (a raw arithmetic op on
        // an uncoerced boxed `undefined` would propagate the NaN-box payload
        // verbatim) and stores take the guarded numeric-layout path.
        HirType::Generic { base, type_args } if base == "Array" && type_args.len() == 1 => {
            matches!(type_args[0], HirType::Number | HirType::Int32)
        }
        HirType::Tuple(elems) => elems
            .iter()
            .all(|elem| matches!(elem, HirType::Number | HirType::Int32)),
        HirType::Union(variants) => variants.iter().all(|variant| {
            matches!(variant, HirType::Null | HirType::Void | HirType::Never)
                || type_has_numeric_pointer_free_array_layout(variant)
        }),
        _ => false,
    }
}

pub(crate) fn expr_has_numeric_pointer_free_array_layout(ctx: &FnCtx<'_>, expr: &Expr) -> bool {
    crate::type_analysis::static_type_of(ctx, expr)
        .as_ref()
        .is_some_and(type_has_numeric_pointer_free_array_layout)
}

fn local_get_produces_non_pointer_bits_by_dataflow(ctx: &FnCtx<'_>, id: u32) -> bool {
    (ctx.i32_counter_slots.contains_key(&id) || ctx.integer_locals.contains(&id))
        // Repsel Phase 1: a canonical-i32 local has no `ctx.locals` entry —
        // its rep-map membership proves plain (non-boxed, non-captured)
        // numeric storage just as well.
        && (ctx.locals.contains_key(&id) || ctx.local_slot_reps.contains_key(&id))
        && !ctx.boxed_vars.contains(&id)
        && !ctx.closure_captures.contains_key(&id)
        && !ctx.module_globals.contains_key(&id)
}

fn expr_produces_numeric_bits_by_construction(ctx: &FnCtx<'_>, expr: &Expr) -> bool {
    match expr {
        Expr::Integer(_)
        | Expr::Number(_)
        | Expr::PodLayoutSizeOf { .. }
        | Expr::PodLayoutAlignOf { .. }
        | Expr::PodLayoutOffsetOf { .. }
        | Expr::DateNow
        | Expr::NumberCoerce(_) => true,
        Expr::LocalGet(id) => local_get_produces_non_pointer_bits_by_dataflow(ctx, *id),
        Expr::Unary { op, operand } => match op {
            UnaryOp::Neg | UnaryOp::Pos | UnaryOp::BitNot => {
                expr_produces_numeric_bits_by_construction(ctx, operand)
            }
            UnaryOp::Not => false,
        },
        // Arithmetic has already applied its Number/BigInt/coercion rules.
        // Consume its canonical-result proof, including closed raw field
        // contracts, rather than requiring both syntax leaves to be literals
        // or counters. An add is admitted only when both operands are
        // themselves numeric by construction: then it is an `fadd` of two
        // canonical numbers, never a concatenation, and its NaN is canonical.
        // `PERRY_NUMERIC_ADD_BITS=0` keeps every add on the live-bits test.
        Expr::Binary {
            op, left, right, ..
        } => {
            if matches!(op, BinaryOp::Add) {
                std::env::var("PERRY_NUMERIC_ADD_BITS").as_deref() != Ok("0")
                    && expr_produces_numeric_bits_by_construction(ctx, left)
                    && expr_produces_numeric_bits_by_construction(ctx, right)
                    && crate::type_analysis::expr_produces_canonical_raw_f64(ctx, expr)
            } else {
                crate::type_analysis::expr_produces_canonical_raw_f64(ctx, expr)
            }
        }
        Expr::Conditional {
            then_expr,
            else_expr,
            ..
        } => {
            expr_produces_numeric_bits_by_construction(ctx, then_expr)
                && expr_produces_numeric_bits_by_construction(ctx, else_expr)
        }
        Expr::Sequence(exprs) => exprs
            .last()
            .is_some_and(|last| expr_produces_numeric_bits_by_construction(ctx, last)),
        _ => false,
    }
}

pub(crate) fn expr_produces_non_pointer_bits_by_construction(ctx: &FnCtx<'_>, expr: &Expr) -> bool {
    match expr {
        // The private sync entry starts from the constant undefined.
        Expr::LocalGet(id) if super::resume_locals::is_sent_param(ctx, *id) => true,
        Expr::Undefined
        | Expr::Null
        | Expr::Bool(_)
        | Expr::Compare { .. }
        | Expr::Void(_)
        | Expr::BooleanCoerce(_)
        | Expr::IsNaN(_)
        | Expr::IsFinite(_)
        | Expr::NumberIsNaN(_)
        | Expr::NumberIsFinite(_)
        | Expr::NumberIsInteger(_)
        | Expr::NumberIsSafeInteger(_) => true,
        Expr::Unary {
            op: UnaryOp::Not, ..
        } => true,
        Expr::Conditional {
            then_expr,
            else_expr,
            ..
        } => {
            expr_produces_non_pointer_bits_by_construction(ctx, then_expr)
                && expr_produces_non_pointer_bits_by_construction(ctx, else_expr)
        }
        Expr::Sequence(exprs) => exprs
            .last()
            .is_some_and(|last| expr_produces_non_pointer_bits_by_construction(ctx, last)),
        _ => expr_produces_numeric_bits_by_construction(ctx, expr),
    }
}

/// The expression's shape IS an allocation site: an object / array / closure
/// literal, or a `new`.
///
/// Read the claim precisely, because the `Expr::New` arm makes it weaker than
/// [`expr_produces_non_pointer_bits_by_construction`]'s mirror image. What a
/// `new C()` *evaluates to* is a runtime question — a constructor return
/// override (`js_ctor_return_override`) can hand back anything, including a
/// heap string. So this is **not** a proof that the stored bits carry
/// `POINTER_TAG`; it is a proof that the expression's purpose is to allocate
/// one.
///
/// That is exactly, and only, what its two consumers need:
///
/// - **Picking arrays worth declaring all-pointer**
///   (`collectors/all_pointer_arrays.rs`). A wrong guess costs scan time —
///   `GC_LAYOUT_ALL_POINTERS` visits the same slots `GC_LAYOUT_UNKNOWN` does,
///   and a non-pointer word is re-validated and rejected — never a stranded
///   child.
/// - **Eliding the per-push layout / numeric-write notes**
///   (`expr/array_push.rs`). Neither elision rests on this predicate at all:
///   both are proven by the header test emitted at the store.
///
/// The `New` arm is load-bearing rather than a widening for its own sake: HIR
/// rewrites a closed-shape object literal into
/// `New { class_name: "__AnonShape_<hash>", … }` before codegen ever sees it,
/// so without it the predicate misses the object-literal push loop this whole
/// analysis exists for.
///
/// Takes no `FnCtx`: the test is purely syntactic, so the per-region fact
/// collector (which runs before any lowering context exists) and the lowering
/// site consult the same function and can never disagree about a store.
pub(crate) fn expr_produces_fresh_heap_allocation(expr: &Expr) -> bool {
    match expr {
        Expr::Object(_) | Expr::Array(_, _) | Expr::Closure { .. } | Expr::New { .. } => true,
        Expr::Conditional {
            then_expr,
            else_expr,
            ..
        } => {
            expr_produces_fresh_heap_allocation(then_expr)
                && expr_produces_fresh_heap_allocation(else_expr)
        }
        Expr::Sequence(exprs) => exprs
            .last()
            .is_some_and(expr_produces_fresh_heap_allocation),
        _ => false,
    }
}

/// Stores into statically numeric arrays may preserve the initial
/// pointer-free layout only when the stored value's bits are known from
/// expression construction, not from TypeScript's local type alone. Other
/// stores update the mask so pointer writes and pointer-clearing overwrites
/// on mixed arrays remain precise.
pub(crate) fn array_store_needs_layout_note(ctx: &FnCtx<'_>, array: &Expr, value: &Expr) -> bool {
    !(expr_has_numeric_pointer_free_array_layout(ctx, array)
        && expr_produces_non_pointer_bits_by_construction(ctx, value))
}

pub(crate) fn array_store_needs_write_barrier(ctx: &FnCtx<'_>, value: &Expr) -> bool {
    !expr_produces_non_pointer_bits_by_construction(ctx, value)
}

/// A setter can return void, a boolean or the new array head. Keep the
/// assignment result separately on the calling edge in those cases.
pub(super) fn store_keeping_value<T>(
    ctx: &mut FnCtx<'_>,
    value: &str,
    protect: bool,
    store: impl FnOnce(&mut FnCtx<'_>) -> T,
) -> (T, String) {
    let mut group = crate::rooting::open_rooted_group(1);
    let slot = group.adopt_emitted(ctx, crate::rooting::Repr::Boxed, value, protect);
    let result = store(ctx);
    let kept = group.reread_emitted(ctx, slot);
    group.release(ctx);
    (result, kept)
}

/// `js_string_addref_if_heap_string(v)` with the helper's own tag test hoisted
/// into IR: the call is taken only when `v` carries `STRING_TAG`. Its callers
/// are the compiled read of a string append target and a used append value
/// (`literals_vars::demote_extracted_string_binding`,
/// `mark_used_append_value`): the only places a sole-owned (refcount 1) string
/// gets a second name.
pub(crate) fn emit_string_addref_if_heap_string(ctx: &mut FnCtx<'_>, value: &str) {
    const TAG_MASK_I64: &str = "-281474976710656"; // 0xFFFF_0000_0000_0000
    const STRING_TAG_I64: &str = "9223090561878065152"; // 0x7FFF_0000_0000_0000
    let call_idx = ctx.new_block("str_addref.call");
    let done_idx = ctx.new_block("str_addref.done");
    let call_label = ctx.block_label(call_idx);
    let done_label = ctx.block_label(done_idx);
    {
        let blk = ctx.block();
        let bits = blk.bitcast_double_to_i64(value);
        let tag = blk.and(I64, &bits, TAG_MASK_I64);
        // Emitted inline for speed; `value/string_word.rs` is the runtime's copy.
        let not_string = blk.icmp_ne(I64, &tag, STRING_TAG_I64);
        blk.cond_br(&not_string, &done_label, &call_label);
    }
    ctx.current_block = call_idx;
    ctx.block()
        .call_void("js_string_addref_if_heap_string", &[(DOUBLE, value)]);
    ctx.block().br(&done_label);
    ctx.current_block = done_idx;
}

/// `"lit"` the string pool atomises (non-empty UTF-8 of at most
/// `INTERN_MAX_BYTE_LEN` = 64 bytes, perry-runtime `string/intern.rs`), or a
/// conditional choosing between such. `PERRY_UNBOXED_CLASS_FIELDS=0` answers
/// false.
pub(crate) fn expr_is_pool_atom_literal(value: &Expr) -> bool {
    if crate::stmt::this_field_fast_off() {
        return false;
    }
    fn walk(value: &Expr) -> bool {
        match value {
            Expr::String(s) => !s.is_empty() && s.len() <= 64,
            Expr::Conditional {
                then_expr,
                else_expr,
                ..
            } => walk(then_expr) && walk(else_expr),
            _ => false,
        }
    }
    walk(value)
}

/// #7469 — emit the at-allocation all-pointer element-layout declaration for
/// `id`, when this region's fact graph admits it and `init_expr` really is the
/// array literal the fact was proven against.
///
/// Called from the `Stmt::Let` tail with the lowered (NaN-boxed) initializer,
/// which for an array literal is the fresh array's pointer. Re-testing
/// `Expr::Array` here rather than trusting the id alone keeps the emission
/// pinned to the single binding the collector proved: a fact that somehow named
/// an id bound by something else emits nothing, instead of declaring an element
/// layout for the wrong object.
pub(crate) fn emit_all_pointer_array_declaration(
    ctx: &mut FnCtx<'_>,
    id: u32,
    init_expr: &Expr,
    init_value: &str,
) {
    if init_value.is_empty()
        || !matches!(init_expr, Expr::Array(_, _))
        || !ctx.native_facts.declares_all_pointer_elements(id)
    {
        return;
    }
    let blk = ctx.block();
    let handle = super::unbox_to_i64(blk, init_value);
    blk.call_void("js_array_declare_all_pointer_elements", &[(I64, &handle)]);
}

/// `lower_expr` variant that hands an expected-type hint down to the
/// object-literal lowerer (so it can pick raw f64 slots when the
/// destination has a typed shape). All other expression kinds ignore
/// the hint.
pub(crate) fn lower_expr_with_expected_type(
    ctx: &mut FnCtx<'_>,
    expr: &Expr,
    expected_ty: Option<&HirType>,
) -> Result<String> {
    match expr {
        Expr::Object(props) => super::lower_object_literal(ctx, props),
        Expr::NativePodView {
            owner,
            byte_offset,
            count,
            view_type,
        } => super::arrays_finds::lower_native_pod_view(
            ctx,
            owner,
            byte_offset,
            count,
            expected_ty,
            view_type.as_ref(),
        ),
        _ => lower_expr(ctx, expr),
    }
}

// `proxy_build_args_array` lived here and was deleted by #7615 slice 7. It
// threaded the array's raw `*mut ArrayHeader` through its push loop in a bare
// SSA register while each element — arbitrary user code — was lowered, which is
// #7154's accumulator bug, and it had no way to root the CALLER's receiver
// across the same loop. Its four call sites now build the array inside a
// `crate::rooting::RootedGroup` that holds the receiver too
// (`expr::proxy_reflect::build_args_array`).

/// Build the `, !alias.scope !N, !noalias !M` suffix attached to Buffer
/// load/store instructions on the GEP fast path. `scope_idx` is the per-
/// buffer identifier allocated by `Stmt::Let` when a `BufferAlloc` init
/// is detected. The metadata IDs map to nodes emitted at module level
/// by `emit_buffer_alias_metadata` (`codegen.rs`):
///
/// - `!scope_idx` is the buffer's scope node (`module::BufferAliasScopes`)
/// - `!(scope_idx + 1)` is the alias-scope list containing this buffer's scope
/// - `!(scope_idx + 2)` is the noalias set listing every *other* buffer's scope
///
/// LLVM's LoopVectorizer uses these to prove that loads from one buffer
/// don't alias stores to another buffer — the fix for the "unsafe
/// dependent memory operations" vectorization remark on the image_conv
/// blur kernel (src reads vs dst writes).
pub(crate) fn buffer_alias_metadata_suffix(scope_idx: u32) -> String {
    let scope_list = scope_idx + 1;
    let noalias_list = scope_idx + 2;
    format!(", !alias.scope !{}, !noalias !{}", scope_list, noalias_list)
}

/// Marshal a vector of already-lowered NaN-boxed args into a stack
/// alloca'd `[N x double]` and return `(args_ptr, args_len_str)` ready
/// for an FFI call expecting `(*const f64, usize)`. Empty input returns
/// `("null", "0")` so the FFI sees a null pointer + 0 length.
///
/// Issue #167: the alloca is hoisted to the function entry block via
/// `alloca_entry_array` so every per-iteration call inside a loop
/// reuses one stack slot instead of permanently shrinking the stack.
pub(crate) fn lower_js_args_array(
    ctx: &mut FnCtx<'_>,
    lowered_args: &[String],
) -> (String, String) {
    if lowered_args.is_empty() {
        return ("null".to_string(), "0".to_string());
    }
    let n = lowered_args.len();
    let buf = ctx.func.alloca_entry_array(DOUBLE, n);
    for (i, v) in lowered_args.iter().enumerate() {
        let slot = ctx.block().gep(DOUBLE, &buf, &[(I64, &format!("{}", i))]);
        ctx.block().store(DOUBLE, v, &slot);
    }
    let ptr_reg = ctx.block().next_reg();
    ctx.block().emit_raw(format!(
        "{} = getelementptr [{} x double], ptr {}, i64 0, i64 0",
        ptr_reg, n, buf
    ));
    (ptr_reg, n.to_string())
}

/// Unbox a NaN-boxed double into a raw i64 pointer via inline
/// `bitcast double → i64; and POINTER_MASK_I64`.
///
/// **⚠ Use [`unbox_str_handle`] instead when the value may be a JS string.**
/// The bitcast+mask returns the lower 48 bits, which is the correct
/// `*ObjectHeader` / `*ArrayHeader` / `*ClosureHeader` for heap pointers
/// (POINTER_TAG = 0x7FFD, ARRAY_TAG = 0x7FFB, etc.) and the correct
/// `*StringHeader` for **heap** strings (STRING_TAG = 0x7FFF), but is
/// **garbage** for short-string-optimization values (SHORT_STRING_TAG =
/// 0x7FF9), whose lower 48 bits encode the inline length + bytes. Any
/// runtime function that dereferences the resulting i64 as a
/// `*StringHeader` (reading `byte_len`, copying the UTF-8 bytes, …) will
/// segfault or return garbage on SSO inputs.
///
/// The mask means nothing for a Number either, so it is for values proven to be cells (a tag test, an emitted box, a facts
/// proof). A DECLARED type is no such proof: use [`unbox_cell_or_zero`].
///
/// SSO-vulnerable callsites must route through [`unbox_str_handle`].
/// Issue #214 lineage: `Array.indexOf`, every `String.prototype.*` method,
/// `arr.join(sep)`, `obj[dynamicKey]`, `string.match(re)`, crypto digest
/// inputs, `process.env[name]` — all segfault on SSO operands unless routed through
/// the safe helper.
pub(crate) fn unbox_to_i64(blk: &mut LlBlock, boxed: &str) -> String {
    let bits = blk.bitcast_double_to_i64(boxed);
    blk.and(I64, &bits, POINTER_MASK_I64)
}

/// [`unbox_to_i64`] for a value only its declared type calls a cell: the
/// payload when the tag carries a cell, a handle or an immediate, `0` for a
/// Number and for an inline short string, which name none.
pub(crate) fn unbox_cell_or_zero(blk: &mut LlBlock, boxed: &str) -> String {
    use crate::nanbox::{BIGINT_TAG, HANDLE_TAG, STRING_TAG, i64_literal};
    let bits = blk.bitcast_double_to_i64(boxed);
    let top = blk.lshr(I64, &bits, "48");
    let offset = blk.sub(I64, &top, &i64_literal(BIGINT_TAG >> 48));
    let span = ((STRING_TAG - BIGINT_TAG) >> 48) + 1;
    let tagged = blk.icmp_ult(I64, &offset, &span.to_string());
    let handle = blk.icmp_eq(I64, &top, &i64_literal(HANDLE_TAG >> 48));
    let carries = blk.or(crate::types::I1, &tagged, &handle);
    let payload = blk.and(I64, &bits, POINTER_MASK_I64);
    blk.select(crate::types::I1, &carries, I64, &payload, "0")
}

/// The object address a value names, decoded by its tag alone: the payload of
/// a `POINTER_TAG` value, `0` for every other word. For an argument the runtime
/// reads as an object pointer that may be any value (a callable argument:
/// `new Promise(executor)`, `JSON.parse(text, reviver)`), where
/// [`unbox_to_i64`]'s mask would turn a Number into an address (a denormal
/// keeps its bits, a negative Number or `1.1` keeps its low 48 bits).
pub(crate) fn unbox_pointer_or_null(blk: &mut LlBlock, boxed: &str) -> String {
    let bits = blk.bitcast_double_to_i64(boxed);
    let tag = blk.and(
        I64,
        &bits,
        &crate::nanbox::i64_literal(crate::nanbox::TAG_MASK),
    );
    let is_pointer = blk.icmp_eq(I64, &tag, crate::nanbox::POINTER_TAG_I64);
    let payload = blk.and(I64, &bits, POINTER_MASK_I64);
    blk.select(crate::types::I1, &is_pointer, I64, &payload, "0")
}

/// `unbox_to_i64` for an argument a native entry reads as a
/// `*const StringHeader` (#11430): an SSO string is copied into a scratch
/// header by `js_ffi_arg_ptr` instead of being masked into a garbage address.
/// A value that names no cell (a Number, `undefined`, `null`, a boolean) is `0`.
pub(crate) fn unbox_ffi_str_arg(blk: &mut LlBlock, boxed: &str) -> String {
    blk.call(I64, "js_ffi_arg_ptr", &[(DOUBLE, boxed)])
}

/// Built-in constructor / namespace names that the runtime pre-populates
/// on the globalThis singleton (`populate_global_this_builtins` in
/// crates/perry-runtime/src/object.rs). Used by codegen to decide whether
/// `globalThis.<Name>` should route through `js_get_global_this`
/// (returning the populated backing-object) or fall through to the `0.0`
/// no-value placeholder. Keep this list in sync with
/// `GLOBAL_THIS_BUILTIN_CONSTRUCTORS` + `GLOBAL_THIS_BUILTIN_FUNCTIONS`
/// + `GLOBAL_THIS_BUILTIN_NAMESPACES` + the singleton `globalThis`
///   self-reference in object.rs — the codegen check and the runtime
///   population together implement the lodash `runInContext` blocker fix.
pub(crate) fn is_global_this_builtin_name(name: &str) -> bool {
    matches!(
        name,
        // Constructors (typeof === "function" in spec).
        "self"
            | "postMessage"
            | "addEventListener"
            | "removeEventListener"
            | "close"
            | "onmessage"
            | "onmessageerror"
            | "onerror"
            | "Array"
            | "Object"
            | "String"
            | "Number"
            | "Boolean"
            | "Function"
            | "RegExp"
            | "Date"
            | "Error"
            | "TypeError"
            | "RangeError"
            | "SyntaxError"
            | "ReferenceError"
            | "EvalError"
            | "URIError"
            | "AggregateError"
            | "Symbol"
            | "Promise"
            | "Map"
            | "Set"
            | "WeakMap"
            | "WeakSet"
            | "WeakRef"
            | "Proxy"
            | "BigInt"
            | "Uint8Array"
            | "Int8Array"
            | "Uint16Array"
            | "Int16Array"
            | "Uint32Array"
            | "Int32Array"
            | "Float16Array"
            | "Float32Array"
            | "Float64Array"
            | "Uint8ClampedArray"
            | "BigInt64Array"
            | "BigUint64Array"
            | "ArrayBuffer"
            | "SharedArrayBuffer"
            | "DataView"
            | "TextEncoder"
            | "TextDecoder"
            | "TextEncoderStream"
            | "TextDecoderStream"
            | "CompressionStream"
            | "DecompressionStream"
            // The three core Web Streams constructors. Perry already implements
            // them (`new ReadableStream(…)` and `x instanceof ReadableStream` are
            // both lowered, and `ReadableStream` has a class id), but the NAMES
            // were never registered as globalThis builtins — so a bare
            // `ReadableStream` identifier did not resolve: `typeof
            // ReadableStream === "undefined"` and `"ReadableStream" in globalThis`
            // was false, while Node exposes all three as functions.
            //
            // Libraries feature-detect exactly this (`typeof ReadableStream !==
            // "undefined" ? … : …`) to decide how to consume a `fetch()` body.
            // Getting "undefined" sent a large esbuild-bundled CLI app down the
            // wrong branch, which then threw "The first argument must be a
            // Readable, a ReadableStream, or an async iterable" and aborted its
            // background tar-stream downloads entirely.
            | "ReadableStream"
            | "WritableStream"
            | "TransformStream"
            | "Navigator"
            | "URL"
            | "URLSearchParams"
            | "URLPattern"
            | "AbortController"
            | "AbortSignal"
            | "EventTarget"
            | "Crypto"
            | "CryptoKey"
            | "SubtleCrypto"
            | "Event"
            | "CustomEvent"
            | "DOMException"
            | "FormData"
            | "Blob"
            | "File"
            | "Headers"
            | "Request"
            | "Response"
            | "MessageChannel"
            | "MessagePort"
            | "BroadcastChannel"
            | "Storage"
            | "WebSocket"
            | "FinalizationRegistry"
            | "Performance"
            | "PerformanceEntry"
            | "PerformanceMark"
            | "PerformanceMeasure"
            | "PerformanceObserver"
            | "PerformanceObserverEntryList"
            | "PerformanceResourceTiming"
            // #2875: TC39 explicit-resource-management global constructors.
            | "DisposableStack"
            | "AsyncDisposableStack"
            | "SuppressedError"
            | "Iterator"
            | "Buffer"
            // Global functions (typeof === "function" in spec).
            | "eval"
            | "fetch"
            | "structuredClone"
            | "atob"
            | "btoa"
            | "setTimeout"
            | "clearTimeout"
            | "setInterval"
            | "clearInterval"
            | "setImmediate"
            | "clearImmediate"
            | "gc"
            | "queueMicrotask"
            // #2905: standard global helper functions (typeof === "function").
            | "parseInt"
            | "parseFloat"
            | "isNaN"
            | "isFinite"
            | "encodeURI"
            | "decodeURI"
            | "encodeURIComponent"
            | "decodeURIComponent"
            // #4511: legacy escape/unescape (ES Annex B).
            | "escape"
            | "unescape"
            // Test262 installs this dynamically on globalThis. Route reads
            // through the singleton so bare `print(...)` can call it once the
            // harness assigns the property.
            | "print"
            // Namespaces (typeof === "object" in spec).
            | "globalThis"
            | "global"
            | "console"
            | "Math"
            | "JSON"
            | "Reflect"
            | "Atomics"
            | "Intl"
            | "WebAssembly"
            | "Temporal"
            | "performance"
            | "process"
            | "navigator"
            | "crypto"
            | "localStorage"
            | "sessionStorage"
            | "Bun"
    )
}

/// SSO-safe variant of `unbox_to_i64` for NaN-boxed string operands.
///
/// The plain `unbox_to_i64(bitcast double → i64; and POINTER_MASK_I64)`
/// pattern returns the lower 48 bits, which is the correct
/// `*StringHeader` for heap strings (STRING_TAG = 0x7FFF) but is
/// **garbage** for short-string-optimization (SSO) values
/// (SHORT_STRING_TAG = 0x7FF9), whose lower 48 bits encode the inline
/// length + bytes. Any consumer that dereferences the result —
/// `js_string_concat`, `js_string_equals`, `js_string_to_lower_case`,
/// the on-the-wire StringHeader length field, etc. — segfaults at a
/// pseudo-random address built from the inline payload bytes.
///
/// Issue #214: `string[]` element loads (e.g. `JSON.parse('["hello"]')[0]`)
/// returned SSO bits, then `arr[0] + "x"` / `arr[0] === "hello"` /
/// `arr[0].toUpperCase()` segfaulted on the inline mask. This helper
/// routes through `js_get_string_pointer_unified`, which materializes
/// SSO values to a real heap StringHeader (one allocation per SSO unbox)
/// while preserving the heap-string fast path internally.
pub(crate) fn unbox_str_handle(blk: &mut LlBlock, boxed: &str) -> String {
    blk.call(I64, "js_get_string_pointer_unified", &[(DOUBLE, boxed)])
}

/// [`unbox_str_handle`] of a value nothing proves to be a string: null for an
/// object, whose own address `unbox_str_handle` would answer.
pub(crate) fn unbox_str_handle_or_null(blk: &mut LlBlock, boxed: &str) -> String {
    let bits = blk.bitcast_double_to_i64(boxed);
    let tag = blk.lshr(I64, &bits, "48");
    let is_object = blk.icmp_eq(I64, &tag, crate::nanbox::POINTER_TAG_TOP16_I64);
    let undefined = crate::nanbox::double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
    let value = blk.select(crate::types::I1, &is_object, DOUBLE, &undefined, boxed);
    unbox_str_handle(blk, &value)
}

/// The name `process.env[key]` reads or deletes, as a string's header: null for
/// a Symbol, which names no variable.
pub(crate) fn env_key_handle(ctx: &mut FnCtx<'_>, key: &Expr) -> Result<String> {
    let key_box = lower_expr(ctx, key)?;
    if crate::type_analysis::string_value_is_runtime_guaranteed(ctx, key) {
        return Ok(unbox_str_handle(ctx.block(), &key_box));
    }
    let key_box = ctx
        .block()
        .call(DOUBLE, "js_to_property_key", &[(DOUBLE, &key_box)]);
    Ok(unbox_str_handle_or_null(ctx.block(), &key_box))
}

/// [`unbox_str_handle`] for a call that only reads the text and neither keeps
/// nor returns the handle: a string that still grows stays open. Take it after
/// every other operand is evaluated, because an append changes that header.
pub(crate) fn lend_str_handle(blk: &mut LlBlock, boxed: &str) -> String {
    blk.call(I64, "js_string_lend_pointer", &[(DOUBLE, boxed)])
}

#[cfg(test)]
#[path = "callable_by_tag_tests.rs"]
mod callable_by_tag_tests;
#[cfg(test)]
#[path = "decode_subarray_tests.rs"]
mod decode_subarray_tests;
