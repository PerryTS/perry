//! Phase B string operations (extracted from runtime_decls.rs).

use super::*;

/// Phase B string operations.
///
/// `js_string_concat(*const StringHeader, *const StringHeader) -> *mut StringHeader`
/// — both arguments and the return value are raw i64 pointers in our ABI
/// (no NaN-tag). The codegen unboxes the operands by `bitcast double → i64`
/// and `and` with `POINTER_MASK` (0x0000_FFFF_FFFF_FFFF), then re-boxes the
/// result with `js_nanbox_string`.
pub fn declare_phase_b_strings(module: &mut LlModule) {
    module.declare_function("js_string_suffix_length", DOUBLE, &[DOUBLE, I64]);
    module.declare_function(
        "js_string_suffix_advance",
        crate::types::VOID,
        &[DOUBLE, I64, I32],
    );
    module.declare_function("js_string_suffix_char_code_at", DOUBLE, &[DOUBLE, I64, I32]);
    module.declare_function("js_string_concat", I64, &[I64, I64]);
    // SSO-aware concat: NaN-boxed f64 in, NaN-boxed f64 out. Avoids
    // the `js_get_string_pointer_unified`-driven SSO materialization
    // that the legacy `js_string_concat` ABI forced on every concat
    // with at least one SSO operand. For the SSO+SSO=SSO sub-case
    // also avoids the result heap allocation.
    module.declare_function("js_string_concat_box", DOUBLE, &[DOUBLE, DOUBLE]);
    // Dynamic string coercion: takes any NaN-boxed JSValue and returns a
    // raw string handle (`crates/perry-runtime/src/value.rs:813`).
    module.declare_function("js_jsvalue_to_string", I64, &[DOUBLE]);
    // #3146: nullish-guarded `.toString()` member-call variant.
    module.declare_function("js_jsvalue_to_string_method", I64, &[DOUBLE]);
    // #10762: NaN-box-returning twin — an SSO immediate for a short number.
    module.declare_function("js_jsvalue_to_string_method_box", DOUBLE, &[DOUBLE]);
    // ToString coercion (undefined→"undefined", null→"null", objects dispatch
    // toString) — used by RegExp exec/test arg + constructor coercion.
    module.declare_function("js_jsvalue_to_string_coerce", I64, &[DOUBLE]);

    // Fused string+value concat (issue #58): collapses js_jsvalue_to_string +
    // js_string_concat into a single allocation for number operands.
    // `js_string_concat_value(prefix_handle, value_f64) -> handle`
    // `js_value_concat_string(value_f64, suffix_handle) -> handle`
    module.declare_function("js_string_concat_value", I64, &[I64, DOUBLE]);
    module.declare_function("js_string_concat_site_value", DOUBLE, &[I64, I64, DOUBLE]);
    module.declare_function("js_value_concat_string", I64, &[DOUBLE, I64]);
    // NaN-box-returning twin: SSO immediate for ≤5-ASCII-byte results, so
    // `"k" + i` computed keys get content-stable bits (dyn-IC/stub hits)
    // and skip the per-iteration allocation entirely.
    module.declare_function("js_string_concat_value_box", DOUBLE, &[I64, DOUBLE]);

    // #7837: the same two fused concats, but with the STRING side passed
    // NaN-boxed instead of pre-unboxed, so the helper can tell a real string
    // from a `let s: string` that holds a number and pick the spec's operator.
    // `js_string_add_value(l_box, r_box) -> box`  (string believed on the left)
    // `js_value_add_string(l_box, r_box) -> box`  (string believed on the right)
    module.declare_function("js_string_add_value", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_value_add_string", DOUBLE, &[DOUBLE, DOUBLE]);

    // N-way string concat (v0.5.769): collapses a left-spine of pairwise
    // string-typed Add nodes (`a + b + c + ...`) into a single allocation.
    // First arg is a stack-allocated array of N NaN-boxed `f64` values;
    // second arg is the count. Returns a raw string handle.
    // (`crates/perry-runtime/src/string.rs::js_string_concat_chain`)
    module.declare_function("js_string_concat_chain", I64, &[I64, I32]);
    // Literal operands as constant data (`string/concat_parts.rs`).
    module.declare_function("js_string_concat_parts", I64, &[I64, I32]);
    // The same operation for a part count the compiler knows (2..=5).
    for n in 2..=5 {
        module.declare_function(&format!("js_string_concat_parts_{n}"), I64, &[I64]);
    }
    module.declare_function(
        "js_string_concat_lit_value_box",
        DOUBLE,
        &[I64, I64, DOUBLE],
    );
    module.declare_function("js_to_primitive_default_for_add", DOUBLE, &[DOUBLE]);
    module.declare_function("js_add_throw_if_symbol", VOID, &[DOUBLE]);
    // Self-append variant of the N-way chain. The first part is the binding's
    // current owner value; the runtime may extend it in place when unique and
    // otherwise writes the complete result in one allocation.
    module.declare_function("js_string_append_chain", I64, &[I64, I32]);

    // In-place append for the `x = x + y` pattern. When `x` has
    // refcount=1 (unique owner), the runtime mutates in-place and
    // returns the same pointer; otherwise it allocates a new string.
    // Either way the caller must use the returned pointer.
    // (`crates/perry-runtime/src/string.rs:88`)
    module.declare_function("js_string_append", I64, &[I64, I64]);
    module.declare_function("js_string_append_known_heap", I64, &[I64, I64]);
    module.declare_function("js_string_append_short", I64, &[I64, I64]);

    // String methods (Phase B.12).
    // All take/return raw i64 string handles. Length args are i32.
    // - js_string_index_of(haystack, needle) -> i32
    // - js_string_index_of_from(haystack, needle, from) -> i32
    // - js_string_slice(s, start, end) -> *mut StringHeader (i64)
    // - js_string_substring(s, start, end) -> *mut StringHeader (i64)
    // - js_string_starts_with(s, prefix) -> i32 (boolean as 0/1)
    // - js_string_ends_with(s, suffix) -> i32
    module.declare_function("js_string_index_of", I32, &[I64, I64]);
    module.declare_function("js_string_index_of_from", I32, &[I64, I64, I32]);
    // #2812: ToIntegerOrInfinity for String.includes(search, position).
    module.declare_function("js_string_position_to_index", I32, &[DOUBLE]);
    module.declare_function("js_string_slice", I64, &[I64, I32, I32]);
    module.declare_function("js_string_substring", I64, &[I64, I32, I32]);
    // Legacy substr(start, length); raw NaN-boxed JS values, ToIntegerOrInfinity
    // applied in the runtime helper. An `undefined` length means "rest" (#2897).
    module.declare_function("js_string_substr", I64, &[I64, DOUBLE, DOUBLE]);
    module.declare_function("js_string_split", I64, &[I64, I64]);
    module.declare_function("js_string_split_n", I64, &[I64, I64, I32]);
    // Materialize one part of a literal-separator split as a JSValue. Used by
    // scalar replacement when the split result is non-escaping and only a
    // constant index is observed.
    module.declare_function("js_string_split_part_value", DOUBLE, &[I64, I64, I32]);
    // Direct `.length` of a scalar-replaced split part. Returns a JS number
    // without allocating the otherwise unobserved substring.
    module.declare_function(
        "js_string_split_part_utf16_length",
        DOUBLE,
        &[I64, I64, I32],
    );
    module.declare_function(
        "js_string_to_upper_case_split_part_utf16_length",
        DOUBLE,
        &[I64, I64, I32],
    );
    module.declare_function("js_string_to_upper_case_index_of", I32, &[I64, I64]);
    // Boxed separator + boxed limit; full ToUint32(limit)/ToString(separator)
    // coercion + undefined/RegExp handling (ECMA-262 §22.1.3.21).
    module.declare_function("js_string_split_js", DOUBLE, &[DOUBLE, DOUBLE, DOUBLE]);
    module.declare_function("js_math_trunc", DOUBLE, &[DOUBLE]);
    module.declare_function("js_math_round", DOUBLE, &[DOUBLE]);
    module.declare_function("js_math_sign", DOUBLE, &[DOUBLE]);
    module.declare_function("js_math_imul", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_math_pow", DOUBLE, &[DOUBLE, DOUBLE]);
    // Numeric `%` slow path: exact-integer operands within ±2^53 use an
    // integer remainder, everything else is `fmod` (see expr/binary.rs).
    module.declare_function("js_number_mod", DOUBLE, &[DOUBLE, DOUBLE]);

    // Math.* unary functions: use LLVM intrinsics directly so we
    // get hardware instructions / libm calls instead of depending
    // on `js_math_*` runtime symbols (which the auto-optimize
    // dead-strip removes from libperry_runtime.a).
    module.declare_function("llvm.fptosi.sat.i32.f64", I32, &[DOUBLE]);
    module.declare_function("llvm.fptosi.sat.i64.f64", I64, &[DOUBLE]);
    if module.target_triple.starts_with("x86_64") {
        module.declare_function("llvm.x86.sse2.cvttsd2si64", I64, &["<2 x double>"]);
    }
    module.declare_function("llvm.fptoui.sat.i8.f64", crate::types::I8, &[DOUBLE]);
    module.declare_function("llvm.sqrt.f64", DOUBLE, &[DOUBLE]);
    module.declare_function("llvm.floor.f64", DOUBLE, &[DOUBLE]);
    module.declare_function("llvm.roundeven.f64", DOUBLE, &[DOUBLE]);
    module.declare_function("llvm.ceil.f64", DOUBLE, &[DOUBLE]);
    module.declare_function("llvm.fabs.f64", DOUBLE, &[DOUBLE]);
    module.declare_function("llvm.copysign.f64", DOUBLE, &[DOUBLE, DOUBLE]);
    // Two-argument Math.max / Math.min on plain doubles: NaN-propagating and
    // ordering -0 below +0, exactly the JS semantics (one fmax/fmin on AArch64).
    module.declare_function("llvm.maximum.f64", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("llvm.minimum.f64", DOUBLE, &[DOUBLE, DOUBLE]);
    // `llvm.assume` — used by Buffer index-set/get fast paths
    // (`crates/perry-codegen/src/expr.rs::Expr::BufferIndexSet/Get` etc.)
    // and the Buffer numeric-read intrinsics
    // (`lower_call.rs::lower_buffer_numeric_read`) for branchless bounds
    // checks. Apple Clang ≥21 (Xcode 26) auto-recognises the intrinsic
    // even when undeclared in the IR, but Apple Clang 15 (LLVM 17 — what
    // ships on the macOS-14 GitHub runner via Xcode 15.x) errors with
    // `error: use of undefined value '@llvm.assume'`.
    module.declare_function("llvm.assume", VOID, &[I1]);
    // The out-of-range arm of a proven native buffer read
    // (`expr/buffer_access.rs::OutOfBoundsArm::Abort`).
    module.declare_function("js_native_access_bounds_failed", VOID, &[I32, I32]);
    // `llvm.bswap.i{16,32,64}` — used by Buffer numeric BE-read/write
    // intrinsics (`lower_call.rs::lower_buffer_numeric_read/write` —
    // see the size-keyed lookup table at lower_call.rs:168). Same
    // Apple-Clang-version skew as llvm.assume above: ≥21 (Xcode 26)
    // auto-recognises bswap intrinsics even when undeclared, but
    // Apple Clang 15 (LLVM 17 — macos-14 GitHub runner via Xcode 15.x)
    // errors with `error: use of undefined value '@llvm.bswap.i16'`.
    module.declare_function("llvm.bswap.i16", I16, &[I16]);
    module.declare_function("llvm.bswap.i32", I32, &[I32]);
    module.declare_function("llvm.ctlz.i32", I32, &[I32, crate::types::I1]);
    module.declare_function("llvm.bswap.i64", I64, &[I64]);
    // ARMv8.3 FEAT_JSCVT: spec-exact single-instruction ECMAScript ToInt32,
    // emitted by `LlBlock::toint32_wrap_branchless` on apple-arm64 targets
    // only (the declare is target-conditional — an aarch64 intrinsic in an
    // x86 module would be rejected by the backend).
    if crate::codegen::helpers::jscvt_enabled() {
        module.declare_function("llvm.aarch64.fjcvtzs", I32, &[DOUBLE]);
    }
    module.declare_function("llvm.memset.p0.i64", VOID, &[PTR, I8, I64, I1]);
    module.declare_function("llvm.memmove.p0.p0.i64", VOID, &[PTR, PTR, I64, I1]);
    // js_math_pow stays: Math.pow has overflow / NaN
    // semantics that the libm pow doesn't quite match.

    // JSON.stringify (Phase B.15). The 2-arg form is JsonStringifyFull
    // in the HIR (value, type_hint, indent: three args); this is the simple 2-arg
    // `js_json_stringify`.
    module.declare_function("js_json_stringify", I64, &[DOUBLE, I32]);

    // Map (Phase B.15). The runtime stores keys/values as NaN-boxed doubles.
    // js_map_alloc returns a *mut MapHeader (i64 pointer).
    module.declare_function("js_map_alloc", I64, &[I32]);
    module.declare_function("js_text_encoder_encode_into_llvm", I64, &[DOUBLE, DOUBLE]);
    // typeof: returns a string handle ("number"/"string"/"boolean"/"undefined"/"object"/"function")
    module.declare_function("js_value_typeof", I64, &[DOUBLE]);
    // Integer classifier used by `typeof value === "literal"`, with the same
    // exceptional-representation semantics and no cached-string round trip.
    module.declare_function("js_value_typeof_tag", I32, &[DOUBLE]);
    module.declare_function("js_string_starts_with", I32, &[I64, I64]);
    module.declare_function("js_string_ends_with", I32, &[I64, I64]);
    module.declare_function("js_string_search_value_to_string", I64, &[DOUBLE, I32]);
    // 2-arg form: (s, prefix/suffix, position). Mirrors the spec
    // `String.prototype.startsWith/endsWith(searchString, position)` with
    // UTF-16 code-unit indexing.
    module.declare_function("js_string_starts_with_at", I32, &[I64, I64, I32]);
    module.declare_function("js_string_ends_with_at", I32, &[I64, I64, I32]);

    // Closure / function-as-value primitives (Phase D).
    //
    // - js_closure_alloc(info, capture_count) -> *mut ClosureHeader
    //     Allocates a function object running the body the given
    //     `JsFunctionInfo` (`crate::fn_info`) describes, with space for
    //     `capture_count` captured-value slots.
    // - js_closure_set/get_capture_bits(closure, idx, bits)
    //     Read/write a captured value's raw JSValueBits at slot `idx`.
    // - js_closure_set/get_capture_f64(closure, idx, value)
    //     Compatibility shims over the bits helpers for legacy f64 call sites.
    // - js_closure_call0..call16(closure, args…) -> double
    //     Invoke the closure with N args. The runtime extracts the
    //     function pointer from the closure header and calls it with
    //     the closure as the first argument followed by the user args.
    //     The runtime exports js_closure_call0 through js_closure_call16
    //     (see crates/perry-runtime/src/closure.rs); the call site cap in
    //     lower_call.rs matches.
    module.declare_function("js_closure_alloc", I64, &[PTR, I32]);
    module.declare_function("js_closure_alloc_empty", I64, &[PTR, I32]);
    module.declare_function("js_closure_alloc_fixed", I64, &[PTR, I64, PTR]);
    // A run of closure births walked from a rodata table into scope slots
    // (`closure_births`).
    module.declare_function(
        "js_closure_births_to_scope",
        VOID,
        &[PTR, I32, PTR, I32, PTR, I32],
    );
    module.declare_function("js_closure_alloc_init", I64, &[PTR, I32, PTR]);
    module.declare_function("js_closure_alloc_init_boxed", I64, &[PTR, I32, PTR]);
    module.declare_function("js_closure_alloc_small", I64, &[PTR, I64, I64, I64, I64]);
    // Singleton-cached variant for non-capturing closures and FuncRef
    // wrappers — the same body info returns the same cached ClosureHeader,
    // skipping per-evaluation closure allocation on the hot loop. See
    // `crates/perry-runtime/src/closure/alloc.rs::js_closure_alloc_singleton`.
    module.declare_function("js_closure_alloc_singleton", I64, &[PTR]);
    // A class constructor as a value: the class's per-agent function object
    // (`object/class_value.rs`; #11414).
    module.declare_function("js_class_value", DOUBLE, &[I32]);
    // A declared static whose compiled alias is detached (`TAG_HOLE`): the
    // generic [[Get]] / [[Set]] on the class function object.
    module.declare_function("js_class_static_field_get", DOUBLE, &[I32, PTR, I64]);
    module.declare_function("js_class_static_field_put", VOID, &[I32, PTR, I64, DOUBLE]);
    // Singleton-cached variant for closures with captures, keyed by
    // `(info, capture_bits…)`. Args: (info, capture_count,
    // captures_ptr — pointer to `capture_count` u64 values).
    module.declare_function(
        "js_closure_alloc_with_captures_singleton",
        I64,
        &[PTR, I32, PTR],
    );
    module.declare_function("js_closure_set_capture_bits", VOID, &[I64, I32, I64]);
    module.declare_function("js_closure_set_box_capture_ptr", VOID, &[I64, I32, I64]);
    module.declare_function("js_closure_get_capture_bits", I64, &[I64, I32]);
    module.declare_function("js_closure_set_capture_f64", VOID, &[I64, I32, DOUBLE]);
    module.declare_function("js_closure_get_capture_f64", DOUBLE, &[I64, I32]);
    module.declare_function(
        "js_closure_resolve_versioned_loop_direct_call",
        PTR,
        &[I64, I32],
    );
    // #5504: tag-checking unbox for dynamic call callees — throws
    // `TypeError: value is not a function` instead of masking a
    // non-pointer value's low 48 bits into a wild closure pointer.
    module.declare_function("js_closure_unbox_callee_checked", I64, &[DOUBLE]);
    module.declare_function("js_closure_unbox_callee_checked_text", I64, &[DOUBLE, PTR]);
    // #6475: receiver-aware variant for member-shaped fused calls — rebinds an
    // object-literal method's baked `this` slot to the receiver before unboxing.
    module.declare_function(
        "js_closure_unbox_callee_checked_rebind",
        I64,
        &[DOUBLE, DOUBLE],
    );
    module.declare_function(
        "js_closure_unbox_callee_checked_rebind_text",
        I64,
        &[DOUBLE, DOUBLE, PTR],
    );
    // `js_closure_call{N}(callee, this, a0..aN-1)`, generated from the ABI
    // table so the declarations cannot drift from `perry_abi`.
    for (argc, name) in crate::runtime_abi::JS_CLOSURE_CALL_ENTRIES
        .iter()
        .enumerate()
    {
        let mut params = vec![I64, I64];
        params.extend(std::iter::repeat_n(DOUBLE, argc));
        module.declare_function(name, DOUBLE, &params);
        // `js_closure_call{N}_text`: the same call with the callee's text
        // last, which only the not-a-function TypeError reads.
        params.push(PTR);
        module.declare_function(&format!("{name}_text"), DOUBLE, &params);
    }
    module.declare_function("js_closure_resolve_plain_direct_call", PTR, &[I64, I32]);

    // Phase B.16 / D follow-ups: more runtime functions discovered
    // by the test-files sweep histogram.
    module.declare_function("js_array_map", I64, &[I64, I64]);
    module.declare_function("js_array_map_discard", VOID, &[I64, I64]);
    module.declare_function("js_array_filter", I64, &[I64, I64]);
    module.declare_function("js_array_concat", I64, &[I64, I64]);
    module.declare_function("js_error_new", I64, &[]);
    module.declare_function("js_error_new_with_message", I64, &[I64]);
    module.declare_function("js_error_new_from_value", I64, &[DOUBLE]);
    module.declare_function("js_error_new_kind_from_value", I64, &[I32, DOUBLE]);
    module.declare_function("js_error_new_with_cause_from_value", I64, &[DOUBLE, DOUBLE]);
    module.declare_function(
        "js_error_new_kind_with_options_from_value",
        I64,
        &[I32, DOUBLE, DOUBLE],
    );
    // `new assert.Assert(options)` — Expr::NewDynamic special-case.
    module.declare_function("js_assert_assert_ctor", DOUBLE, &[DOUBLE]);
    // Issue #462: thrown by PropertyGet codegen on undefined/null receiver.
    // Helper diverges (`-> !`); declared as void-return for LLVM purposes.
    module.declare_function(
        "js_throw_type_error_property_access",
        VOID,
        &[I32, PTR, I64],
    );
    // #10446: the failure arm of the static-type Map/Set receiver guard
    // (`expr::collection_receiver`). Args: (receiver, method_ptr, method_len).
    // Helper diverges (`-> !`); declared as void-return for LLVM purposes.
    module.declare_function(
        "js_throw_collection_receiver_type_error",
        VOID,
        &[DOUBLE, PTR, I64],
    );
    // Issue #510: thrown by `lower_string_method`'s unknown-method
    // catch-all for primitive (string-typed) receivers. Args:
    // (kind_ptr, kind_len, prop_ptr, prop_len). Helper diverges
    // (`-> !`); declared as void-return for LLVM purposes.
    module.declare_function(
        "js_throw_type_error_not_a_function",
        VOID,
        &[PTR, I64, PTR, I64],
    );
    // Generic "throw Error/TypeError/RangeError with optional Node `.code`".
    // Args: (msg_ptr, msg_len, code_ptr, code_len, kind). Used by the
    // WorkerNew unresolved-path fallback. Helper diverges (`-> !`); declared
    // as void-return for LLVM purposes.
    module.declare_function("js_throw_error_with_code", VOID, &[PTR, I64, PTR, I64, I32]);
    module.declare_function("js_map_set", I64, &[I64, DOUBLE, DOUBLE]);
    module.declare_function("js_map_set_string_number", I64, &[I64, I64, DOUBLE]);
    module.declare_function("js_map_set_string_key", I64, &[I64, I64, DOUBLE]);
    module.declare_function("js_map_set_string_i32", I64, &[I64, I64, I32]);
    module.declare_function("js_map_set_string_u32", I64, &[I64, I64, I32]);
    module.declare_function("js_map_set_string_f32", I64, &[I64, I64, F32]);
    module.declare_function("js_map_set_string_bool", I64, &[I64, I64, I32]);
    module.declare_function("js_map_set_string_string", I64, &[I64, I64, I64]);
    module.declare_function("js_map_set_number_key", I64, &[I64, DOUBLE, DOUBLE]);
    module.declare_function("js_map_get", DOUBLE, &[I64, DOUBLE]);
    module.declare_function("js_map_get_entry", DOUBLE, &[I64, DOUBLE, PTR]);
    module.declare_function("js_map_get_entry__Map", DOUBLE, &[I64, DOUBLE, PTR]);
    // Kind-typed twin (`perry-runtime` `entry_contracts`): a receiver the
    // compiler constructed as a Map.
    module.declare_function("js_map_get__Map", DOUBLE, &[I64, DOUBLE]);
    module.declare_function("js_map_set__Map", I64, &[I64, DOUBLE, DOUBLE]);
    module.declare_function("js_map_has__Map", I32, &[I64, DOUBLE]);
    module.declare_function("js_map_delete__Map", I32, &[I64, DOUBLE]);
    module.declare_function("js_declared_map_get", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_map_get_string_key", DOUBLE, &[I64, I64]);
    module.declare_function("js_map_get_number_key", DOUBLE, &[I64, DOUBLE]);
    module.declare_function("js_map_has", I32, &[I64, DOUBLE]);
    module.declare_function("js_map_has_string_key", I32, &[I64, I64]);
    module.declare_function("js_map_has_number_key", I32, &[I64, DOUBLE]);
    module.declare_function("js_map_delete", I32, &[I64, DOUBLE]);
    module.declare_function("js_map_delete_string_key", I32, &[I64, I64]);
    module.declare_function("js_map_delete_number_key", I32, &[I64, DOUBLE]);
    module.declare_function("js_object_keys", I64, &[I64]);
    module.declare_function("js_object_keys_value", I64, &[DOUBLE]);
    module.declare_function("js_for_in_keys_value", I64, &[DOUBLE]);
    module.declare_function("js_for_in_begin", I64, &[DOUBLE, PTR, PTR, PTR]);
    module.declare_function("js_for_in_key_live", DOUBLE, &[DOUBLE, DOUBLE, DOUBLE, I64]);
    module.declare_function("js_is_finite", DOUBLE, &[DOUBLE]);
    module.declare_function("js_math_minmax_spread", DOUBLE, &[DOUBLE, I32]);
    module.declare_function("js_math_min_n", DOUBLE, &[PTR, I32]);
    module.declare_function("js_math_min_2", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_math_min_3", DOUBLE, &[DOUBLE, DOUBLE, DOUBLE]);
    module.declare_function("js_math_min_4", DOUBLE, &[DOUBLE, DOUBLE, DOUBLE, DOUBLE]);
    module.declare_function("js_math_max_2", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_math_max_3", DOUBLE, &[DOUBLE, DOUBLE, DOUBLE]);
    module.declare_function("js_math_max_4", DOUBLE, &[DOUBLE, DOUBLE, DOUBLE, DOUBLE]);
    module.declare_function("js_math_max_n", DOUBLE, &[PTR, I32]);
    module.declare_function("js_string_coerce", I64, &[DOUBLE]);
    module.declare_function("js_template_string_coerce", I64, &[DOUBLE]);
    // #10762: NaN-box-returning twins for the `String(x)` / `${x}` lowerings.
    // A number whose text fits `SHORT_STRING_MAX_LEN` comes back as SSO bits
    // with no allocation; a string argument comes back unchanged.
    module.declare_function("js_string_coerce_box", DOUBLE, &[DOUBLE]);
    module.declare_function("js_template_string_coerce_box", DOUBLE, &[DOUBLE]);
    // RequireObjectCoercible + ToString for inline-lowered String.prototype
    // methods on a non-string receiver: a nullish `this` throws the V8
    // member-access TypeError instead of coercing undefined→"undefined".
    // Args: (value, prop_name_ptr, prop_name_len).
    module.declare_function("js_string_coerce_method_this", I64, &[DOUBLE, PTR, I64]);
    module.declare_function("js_array_slice", I64, &[I64, I32, I32]);
    module.declare_function("js_array_slice_values", I64, &[I64, DOUBLE, DOUBLE]);
    module.declare_function("js_array_shift_f64", DOUBLE, &[I64]);
    module.declare_function("js_set_alloc", I64, &[I32]);
    module.declare_function("js_set_from_array", I64, &[I64]);
    module.declare_function("js_set_from_iterable", I64, &[DOUBLE]);
    module.declare_function("js_map_from_array", I64, &[I64]);
    module.declare_function("js_map_from_iterable", I64, &[DOUBLE]);
    module.declare_function("js_object_has_property", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_in_operator", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function(
        "js_private_brand_check",
        DOUBLE,
        &[DOUBLE, DOUBLE, I32, PTR, I32, I32, I32],
    );
    module.declare_function(
        "js_private_guard",
        DOUBLE,
        &[DOUBLE, DOUBLE, I32, PTR, I32, I32, I32],
    );
    // #10501: per-site cached field guard and the fused `recv.#m(args)` pair.
    module.declare_function(
        "js_private_guard_site",
        DOUBLE,
        &[DOUBLE, DOUBLE, I32, PTR, I32, I32, I32, PTR],
    );
    // #11791: the misses of the inline private field read and write.
    module.declare_function(
        "js_private_field_site_get",
        DOUBLE,
        &[DOUBLE, DOUBLE, I32, PTR, I32, PTR, DOUBLE],
    );
    module.declare_function(
        "js_private_field_site_set",
        DOUBLE,
        &[DOUBLE, DOUBLE, I32, PTR, I32, PTR, DOUBLE, DOUBLE],
    );
    // #11791: a class's completed private shape, minted at module init.
    module.declare_function(
        "js_private_static_field_get",
        DOUBLE,
        &[DOUBLE, DOUBLE, I32, PTR, I32],
    );
    module.declare_function(
        "js_private_static_field_set",
        DOUBLE,
        &[DOUBLE, DOUBLE, I32, PTR, I32, DOUBLE],
    );
    module.declare_function(
        "js_object_final_layout_for_class_keys_static_private",
        I32,
        &[I64, I32, I32, I32, PTR, I64, PTR, I32, PTR, I32],
    );
    module.declare_function(
        "js_private_method_guard",
        DOUBLE,
        &[DOUBLE, DOUBLE, I32, PTR, I32, PTR],
    );
    module.declare_function(
        "js_private_method_call",
        DOUBLE,
        &[DOUBLE, DOUBLE, I32, PTR, I32, PTR, I64, PTR],
    );
    module.declare_function("js_private_lexical_brand_capture", DOUBLE, &[DOUBLE, I32]);
    module.declare_function("js_private_lexical_brand_push", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_private_lexical_brand_pop", DOUBLE, &[]);
    module.declare_function("js_private_brand_add", DOUBLE, &[DOUBLE, I32]);
    module.declare_function(
        "js_private_field_add",
        DOUBLE,
        &[DOUBLE, I32, DOUBLE, DOUBLE],
    );
    module.declare_function("js_class_field_add", DOUBLE, &[DOUBLE, DOUBLE, DOUBLE]);
    module.declare_function(
        "js_class_computed_field_key",
        DOUBLE,
        &[DOUBLE, I32, PTR, I64],
    );
    module.declare_function("js_fs_to_unix_timestamp", DOUBLE, &[DOUBLE]);
    module.declare_function("js_fs_write_file_sync", I32, &[DOUBLE, DOUBLE]);
    module.declare_function(
        "js_fs_write_file_sync_options",
        I32,
        &[DOUBLE, DOUBLE, DOUBLE],
    );
    // fs.appendFileSync(path, content) — returns i32 status. Issue #226.
    module.declare_function("js_fs_append_file_sync", I32, &[DOUBLE, DOUBLE]);
    module.declare_function(
        "js_fs_append_file_sync_options",
        I32,
        &[DOUBLE, DOUBLE, DOUBLE],
    );
    module.declare_function("js_fs_exists_sync", I32, &[DOUBLE]);
    // fs.readFileSync(path, encoding) — returns a raw *mut StringHeader i64.
    module.declare_function("js_fs_read_file_sync", I64, &[DOUBLE]);
    module.declare_function("js_fs_read_file_dispatch", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_fs_open_as_blob", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_fs_open_as_blob_sync", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_fs_promises_read_file", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function(
        "js_fs_promises_write_file",
        DOUBLE,
        &[DOUBLE, DOUBLE, DOUBLE],
    );
    module.declare_function(
        "js_fs_promises_append_file",
        DOUBLE,
        &[DOUBLE, DOUBLE, DOUBLE],
    );
    module.declare_function("js_fs_promises_mkdir", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_fs_promises_rmdir", DOUBLE, &[DOUBLE, DOUBLE]);
    // fs.mkdirSync(path) — returns i32 status (1=success).
    module.declare_function("js_fs_mkdir_sync", I32, &[DOUBLE]);
    module.declare_function("js_fs_mkdir_sync_options", DOUBLE, &[DOUBLE, DOUBLE]);
    // fs.unlinkSync(path) — returns i32 status.
    module.declare_function("js_fs_unlink_sync", I32, &[DOUBLE]);
    // fs.readdirSync(path, options) — returns NaN-boxed array of
    // strings, or array of Dirent objects when
    // `options.withFileTypes === true` (issue #631).
    module.declare_function("js_fs_readdir_sync", DOUBLE, &[DOUBLE, DOUBLE]);
    // fs.statSync(path) — returns a NaN-boxed object with isFile/isDirectory/size fields.
    module.declare_function("js_fs_stat_sync", DOUBLE, &[DOUBLE]);
    module.declare_function("js_fs_stat_sync_options", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_fs_lstat_sync_options", DOUBLE, &[DOUBLE, DOUBLE]);
    // fs.renameSync(from, to) — returns i32 status.
    module.declare_function("js_fs_rename_sync", I32, &[DOUBLE, DOUBLE]);
    // fs.copyFileSync(from, to) — returns i32 status.
    module.declare_function("js_fs_copy_file_sync", I32, &[DOUBLE, DOUBLE]);
    module.declare_function("js_fs_copy_file_sync_flags", I32, &[DOUBLE, DOUBLE, DOUBLE]);
    module.declare_function("js_fs_cp_sync", I32, &[DOUBLE, DOUBLE]);
    module.declare_function("js_fs_cp_sync_options", I32, &[DOUBLE, DOUBLE, DOUBLE]);
    // fs.chmodSync(path, mode) — returns i32 status.
    module.declare_function("js_fs_chmod_sync", I32, &[DOUBLE, DOUBLE]);
    module.declare_function("js_fs_chown_sync", I32, &[DOUBLE, DOUBLE, DOUBLE]);
    module.declare_function("js_fs_lchown_sync", I32, &[DOUBLE, DOUBLE, DOUBLE]);
    module.declare_function("js_fs_lchmod_sync", I32, &[DOUBLE, DOUBLE]);
    module.declare_function("js_fs_truncate_sync", I32, &[DOUBLE, DOUBLE]);
    module.declare_function("js_fs_ftruncate_sync", I32, &[DOUBLE, DOUBLE]);
    module.declare_function("js_fs_fsync_sync", I32, &[DOUBLE]);
    module.declare_function("js_fs_fdatasync_sync", I32, &[DOUBLE]);
    module.declare_function("js_fs_fchmod_sync", I32, &[DOUBLE, DOUBLE]);
    module.declare_function("js_fs_fchown_sync", I32, &[DOUBLE, DOUBLE, DOUBLE]);
    module.declare_function("js_fs_fstat_sync", DOUBLE, &[DOUBLE]);
    module.declare_function("js_fs_fstat_sync_options", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_fs_utimes_sync", I32, &[DOUBLE, DOUBLE, DOUBLE]);
    module.declare_function("js_fs_lutimes_sync", I32, &[DOUBLE, DOUBLE, DOUBLE]);
    module.declare_function("js_fs_futimes_sync", I32, &[DOUBLE, DOUBLE, DOUBLE]);
    module.declare_function("js_fs_to_unix_timestamp", DOUBLE, &[DOUBLE]);
    module.declare_function("js_fs_readv_sync", DOUBLE, &[DOUBLE, DOUBLE, DOUBLE]);
    module.declare_function("js_fs_writev_sync", DOUBLE, &[DOUBLE, DOUBLE, DOUBLE]);
    module.declare_function("js_fs_statfs_sync_options", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_fs_opendir_sync", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_fs_glob_sync_options", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_fs_link_sync", I32, &[DOUBLE, DOUBLE]);
    module.declare_function("js_fs_symlink_sync", I32, &[DOUBLE, DOUBLE]);
    module.declare_function(
        "js_fs_symlink_callback",
        DOUBLE,
        &[DOUBLE, DOUBLE, DOUBLE, DOUBLE],
    );
    module.declare_function("js_fs_readlink_dispatch", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_fs_open_sync", DOUBLE, &[DOUBLE, DOUBLE, DOUBLE]);
    module.declare_function("js_fs_close_sync", I32, &[DOUBLE]);
    module.declare_function(
        "js_fs_read_sync",
        DOUBLE,
        &[DOUBLE, DOUBLE, DOUBLE, DOUBLE, DOUBLE],
    );
    module.declare_function("js_fs_read_sync_options", DOUBLE, &[DOUBLE, DOUBLE, DOUBLE]);
    module.declare_function("js_fs_write_sync", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function(
        "js_fs_write_string_sync_options",
        DOUBLE,
        &[DOUBLE, DOUBLE, DOUBLE],
    );
    module.declare_function(
        "js_fs_write_buffer_sync",
        DOUBLE,
        &[DOUBLE, DOUBLE, DOUBLE, DOUBLE, DOUBLE],
    );
    module.declare_function(
        "js_fs_write_sync_options_dispatch",
        DOUBLE,
        &[DOUBLE, DOUBLE, DOUBLE],
    );
    module.declare_function(
        "js_fs_write_sync_args",
        DOUBLE,
        &[DOUBLE, DOUBLE, DOUBLE, DOUBLE],
    );
    // fs.accessSync(path) — returns i32 status (1=ok, 0=error).
    module.declare_function("js_fs_access_sync", I32, &[DOUBLE]);
    module.declare_function("js_fs_access_sync_mode", I32, &[DOUBLE, DOUBLE]);
    // fs.accessSync(path) — Node-compatible variant that throws on
    // failure (via js_throw → unwind). Returns NaN-boxed undefined.
    module.declare_function("js_fs_access_sync_throw", DOUBLE, &[DOUBLE]);
    module.declare_function("js_fs_access_sync_throw_mode", DOUBLE, &[DOUBLE, DOUBLE]);
    // fs.realpathSync(path) — returns raw *mut StringHeader i64.
    module.declare_function("js_fs_realpath_sync", I64, &[DOUBLE]);
    module.declare_function("js_fs_realpath_dispatch", DOUBLE, &[DOUBLE, DOUBLE]);
    // fs.mkdtempSync(prefix) — returns raw *mut StringHeader i64.
    module.declare_function("js_fs_mkdtemp_sync", I64, &[DOUBLE]);
    module.declare_function("js_fs_mkdtemp_sync_options", I64, &[DOUBLE, DOUBLE]);
    module.declare_function("js_fs_mkdtemp_dispatch", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_fs_mkdtemp_disposable_sync", DOUBLE, &[DOUBLE, DOUBLE]);
    // fs.rmdirSync(path) — returns i32 status.
    module.declare_function("js_fs_rmdir_sync", I32, &[DOUBLE]);
    module.declare_function("js_fs_rmdir_sync_options", I32, &[DOUBLE, DOUBLE]);
    // fs.rmRecursive(path) — recursive remove; returns i32 (1=ok, 0=fail).
    module.declare_function("js_fs_rm_recursive", I32, &[DOUBLE]);
    module.declare_function("js_fs_rm_recursive_options", I32, &[DOUBLE, DOUBLE]);
    // fs.createWriteStream(path) — returns NaN-boxed stream object.
    module.declare_function("js_fs_create_write_stream", DOUBLE, &[DOUBLE, DOUBLE]);
    // fs.createReadStream(path[, options]) — returns NaN-boxed stream object.
    module.declare_function("js_fs_create_read_stream", DOUBLE, &[DOUBLE, DOUBLE]);
    // fs.Utf8Stream constructor dispatch.
    module.declare_function("js_fs_utf8_stream_new", DOUBLE, &[DOUBLE]);
    module.declare_function("js_fs_utf8_stream_call_without_new", DOUBLE, &[DOUBLE]);
    module.declare_function("js_fs_utf8_stream_write", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_fs_utf8_stream_flush", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_fs_utf8_stream_flush_sync", DOUBLE, &[DOUBLE]);
    module.declare_function("js_fs_utf8_stream_end", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_fs_utf8_stream_destroy", DOUBLE, &[DOUBLE]);
    module.declare_function("js_fs_utf8_stream_reopen", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_fs_utf8_stream_on", DOUBLE, &[DOUBLE, DOUBLE, DOUBLE]);
    module.declare_function("js_fs_utf8_stream_once", DOUBLE, &[DOUBLE, DOUBLE, DOUBLE]);
    module.declare_function("js_fs_utf8_stream_off", DOUBLE, &[DOUBLE, DOUBLE, DOUBLE]);
    module.declare_function("js_fs_utf8_stream_remove_all", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function(
        "js_fs_utf8_stream_listener_count",
        DOUBLE,
        &[DOUBLE, DOUBLE],
    );
    module.declare_function("js_fs_utf8_stream_emit", DOUBLE, &[DOUBLE, DOUBLE, DOUBLE]);
    // fs.readFile(path, encoding, callback) — Node-compatible callback variant.
    module.declare_function(
        "js_fs_read_file_callback",
        DOUBLE,
        &[DOUBLE, DOUBLE, DOUBLE],
    );
    // Stats helper: method dispatcher called from the LLVM dispatch fast path.
    module.declare_function("js_fs_stats_is_file", DOUBLE, &[DOUBLE]);
    module.declare_function("js_fs_stats_is_directory", DOUBLE, &[DOUBLE]);
    // fs.readFileSync(path) with no encoding — returns a raw *mut BufferHeader
    // that the runtime's format_jsvalue path recognizes via BUFFER_REGISTRY
    // and prints as `<Buffer xx xx ...>`.
    module.declare_function("js_fs_read_file_binary", I64, &[DOUBLE]);
    module.declare_function("js_number_coerce", DOUBLE, &[DOUBLE]);
    module.declare_function("js_number_from_value", DOUBLE, &[DOUBLE]);
    module.declare_function("js_set_add", I64, &[I64, DOUBLE]);
    module.declare_function("js_set_add_string", I64, &[I64, I64]);
    module.declare_function("js_set_add_number", I64, &[I64, DOUBLE]);
    module.declare_function("js_set_add_i32", I64, &[I64, I32]);
    module.declare_function("js_set_add_u32", I64, &[I64, I32]);
    module.declare_function("js_set_add_f32", I64, &[I64, F32]);
    module.declare_function("js_set_add_bool", I64, &[I64, I32]);
    module.declare_function("js_set_has", I32, &[I64, DOUBLE]);
    module.declare_function("js_readonly_set_has", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_set_has_string", I32, &[I64, I64]);
    module.declare_function("js_set_has_number", I32, &[I64, DOUBLE]);
    module.declare_function("js_set_has_i32", I32, &[I64, I32]);
    module.declare_function("js_set_has_u32", I32, &[I64, I32]);
    module.declare_function("js_set_has_f32", I32, &[I64, F32]);
    module.declare_function("js_set_has_bool", I32, &[I64, I32]);
    module.declare_function("js_set_delete", I32, &[I64, DOUBLE]);
    module.declare_function("js_set_delete_string", I32, &[I64, I64]);
    module.declare_function("js_set_delete_number", I32, &[I64, DOUBLE]);
    module.declare_function("js_set_delete_i32", I32, &[I64, I32]);
    module.declare_function("js_set_delete_u32", I32, &[I64, I32]);
    module.declare_function("js_set_delete_f32", I32, &[I64, F32]);
    module.declare_function("js_set_delete_bool", I32, &[I64, I32]);
    module.declare_function("js_set_size", I32, &[I64]);
    module.declare_function("js_set_size__Set", I32, &[I64]);
    // #2872: ES2024 Set composition methods.
    module.declare_function("js_set_union", I64, &[I64, DOUBLE]);
    module.declare_function("js_set_intersection", I64, &[I64, DOUBLE]);
    module.declare_function("js_set_difference", I64, &[I64, DOUBLE]);
    module.declare_function("js_set_symmetric_difference", I64, &[I64, DOUBLE]);
    module.declare_function("js_set_is_subset_of", I32, &[I64, DOUBLE]);
    module.declare_function("js_set_is_superset_of", I32, &[I64, DOUBLE]);
    module.declare_function("js_set_is_disjoint_from", I32, &[I64, DOUBLE]);
    module.declare_function("js_string_to_lower_case", I64, &[I64]);
    module.declare_function("js_string_to_upper_case", I64, &[I64]);
    // Locale-aware casing + locales validation (#2781). The locales arg is a
    // NaN-boxed JSValue (string / array / undefined).
    module.declare_function("js_string_to_locale_lower_case", I64, &[I64, DOUBLE]);
    module.declare_function("js_string_to_locale_upper_case", I64, &[I64, DOUBLE]);
    module.declare_function("js_string_resolve_collator_args", I32, &[DOUBLE, DOUBLE]);
    module.declare_function("js_string_trim", I64, &[I64]);
    module.declare_function("js_string_trim_start", I64, &[I64]);
    module.declare_function("js_string_trim_end", I64, &[I64]);
    // Annex B §B.2.2 HTML wrappers. No-arg tag wrappers take only the receiver;
    // anchor/link/fontcolor/fontsize take an already-coerced attribute-value
    // string handle as the 2nd arg.
    module.declare_function("js_string_big", I64, &[I64]);
    module.declare_function("js_string_blink", I64, &[I64]);
    module.declare_function("js_string_bold", I64, &[I64]);
    module.declare_function("js_string_fixed", I64, &[I64]);
    module.declare_function("js_string_italics", I64, &[I64]);
    module.declare_function("js_string_small", I64, &[I64]);
    module.declare_function("js_string_strike", I64, &[I64]);
    module.declare_function("js_string_sub", I64, &[I64]);
    module.declare_function("js_string_sup", I64, &[I64]);
    module.declare_function("js_string_anchor", I64, &[I64, I64]);
    module.declare_function("js_string_link", I64, &[I64, I64]);
    module.declare_function("js_string_fontcolor", I64, &[I64, I64]);
    module.declare_function("js_string_fontsize", I64, &[I64, I64]);
    module.declare_function("js_string_char_at", I64, &[I64, I32]);
    // The runtime's 128 canonical one-character strings (image strings, each
    // the agent's atom of its text): emitted `charAt` loads its result here.
    module.add_external_global("PERRY_ASCII_CHARS", "[128 x ptr]");
    // #3987: `s[key]` canonical-index read — returns the char (NaN-boxed string)
    // for a valid array index, else NaN-boxed `undefined`. Takes the raw key.
    module.declare_function("js_string_index_get", DOUBLE, &[I64, DOUBLE]);
    // SSO-safe variant: takes the receiver NaN-boxed so an inline
    // SHORT_STRING_TAG value is decoded by tag instead of being mask-cast into
    // a bogus pointer (which segfaulted on `(a + b)[0]`).
    module.declare_function("js_string_index_get_boxed", DOUBLE, &[DOUBLE, DOUBLE]);
    // The same read for a key proven a Number, which names no method.
    module.declare_function("js_string_index_get_number", DOUBLE, &[DOUBLE, DOUBLE]);
    // #2787: NaN-safe JS index coercion (undefined/NaN -> 0, trunc, clamp) for
    // the char-access methods, replacing a raw `fptosi` that is UB on a NaN.
    module.declare_function("js_string_index_to_i32", I32, &[DOUBLE]);
    module.declare_function("js_string_number_coerce", DOUBLE, &[DOUBLE]);
    module.declare_function("js_string_number_index_to_i32", I32, &[DOUBLE]);
    module.declare_function("js_string_number_end_index_to_i32", I32, &[DOUBLE, I32]);
    module.declare_function("js_string_search_string_to_string", DOUBLE, &[DOUBLE]);
    // `end`-arg coercion for slice/substring: `undefined` -> `len` (not 0), else
    // ToIntegerOrInfinity. `(value, len) -> i32`.
    module.declare_function("js_string_end_index_to_i32", I32, &[DOUBLE, I32]);
    // Issue #514: tag-aware dynamic index dispatch — routes `obj[idx]` to
    // `js_string_char_at` / `js_array_get_f64` / `js_object_get_field_by_name_f64`
    // based on the receiver's NaN-box tag at runtime. Used by IndexGet's
    // fallback path when codegen can't statically prove the receiver type.
    // By-value computed read: key arrives NaN-boxed so an SSO key can be
    // answered from the read stub without being materialised to the heap.
    module.declare_function(
        "js_typed_feedback_object_get_field_by_value_f64",
        DOUBLE,
        &[I64, I64, DOUBLE],
    );
    // #10753: the computed string-key read. `(site, receiver handle, key
    // value, receiver value)`: answered from the receiver's shape, else the
    // by-value read above.
    module.declare_function(
        "js_typed_feedback_object_get_field_by_key_f64",
        DOUBLE,
        &[I64, I64, DOUBLE, DOUBLE],
    );
    module.declare_function(
        "js_object_get_keyed_slow",
        DOUBLE,
        &[DOUBLE, DOUBLE, I64, I32],
    );
    module.declare_function("js_dyn_index_get", DOUBLE, &[DOUBLE, DOUBLE]);
    // PERRY_CHECK_CONTRACTS: the witness of the declared-kind element proof.
    module.declare_function("js_typed_element_contract", I32, &[DOUBLE, I32, I64]);
    // wpfacts slice 2: the contract witness of an elided field access.
    module.declare_function(
        "perry_wpfacts_check_field",
        I32,
        &[DOUBLE, DOUBLE, I64, I64, I64, I32, I32, I32, I32, I64],
    );
    // FVA: the contract witness of an elided call (`lower_call/proven_call.rs`).
    module.declare_function("perry_wpfacts_check_call", PTR, &[DOUBLE, I64, I64]);
    module.declare_function("perry_wpfacts_check_call_miss", I32, &[PTR, I64]);
    module.declare_function("perry_wpfacts_check_miss", I32, &[DOUBLE, I64]);
    module.declare_function("perry_wpfacts_is_class_object", I32, &[DOUBLE, I32]);
    if crate::verify_facts::dce_enabled() {
        module.declare_function("llvm.trap", crate::types::VOID, &[]);
    }
    if crate::verify_facts::life_measure_on() {
        // LIFE I1: the lifetime measurement's hooks.
        // Their last argument is the calling body's frame address.
        module.declare_function("llvm.frameaddress.p0", PTR, &[I32]);
        module.declare_function(
            "perry_life_birth",
            crate::types::VOID,
            &[I64, I64, I64, PTR],
        );
        module.declare_function("perry_life_catch", crate::types::VOID, &[I64, PTR]);
        module.declare_function("perry_life_depth", I64, &[]);
        module.declare_function("perry_life_enter", crate::types::VOID, &[I64, PTR]);
        module.declare_function("perry_life_iter", crate::types::VOID, &[I64, PTR]);
        module.declare_function("perry_life_loop", crate::types::VOID, &[I64, PTR]);
        module.declare_function("perry_life_return", crate::types::VOID, &[PTR]);
        module.declare_function("perry_life_turn", crate::types::VOID, &[]);
    }
    if crate::verify_facts::enabled() {
        module.declare_function("perry_verify_facts_tick", crate::types::VOID, &[]);
        module.declare_function("perry_verify_facts_init", crate::types::VOID, &[]);
        module.declare_function(
            "perry_verify_facts_field",
            I32,
            &[
                DOUBLE, DOUBLE, I64, I64, I64, I64, I32, I32, I32, I32, I64, I64,
            ],
        );
        module.declare_function("perry_verify_facts_call", PTR, &[DOUBLE, I64, I64, I64]);
        module.declare_function("perry_verify_facts_call_miss", I32, &[PTR, I64, I64]);
        module.declare_function("perry_verify_facts_miss", I32, &[DOUBLE, I64, I64]);
        module.declare_function(
            "perry_verify_facts_method",
            I32,
            &[DOUBLE, DOUBLE, I64, I64, I64],
        );
        module.declare_function(
            "perry_verify_facts_accessor",
            I32,
            &[DOUBLE, DOUBLE, I64, I32, I64, I64],
        );
        // Value records (B7): the birth claim and the identity
        // witness of a compiled comparison.
        module.declare_function(
            "perry_verify_facts_record_claim",
            crate::types::VOID,
            &[DOUBLE],
        );
        module.declare_function(
            "perry_verify_facts_record_identity",
            I32,
            &[DOUBLE, DOUBLE, I64, I64],
        );
        // VR-4b: the receiver of a record-array intrinsic.
        module.declare_function("perry_verify_facts_record_array", I32, &[DOUBLE, I64, I64]);
        module.declare_function("perry_verify_facts_entry", crate::types::VOID, &[I64, I64]);
        module.declare_function(
            "perry_verify_facts_value",
            crate::types::VOID,
            &[DOUBLE, I64, I64, I64],
        );
        module.declare_function(
            "perry_verify_facts_builtin_member",
            crate::types::VOID,
            &[DOUBLE, I64, crate::types::PTR, I64, I64, I64],
        );
        // VFPROM1: a native `promise<T>` result and its payload kind.
        module.declare_function(
            "perry_verify_facts_native_promise",
            crate::types::VOID,
            &[DOUBLE, I32, I64, I64],
        );
        // family_reach: the families the facts say are never created or
        // observed, and a compiled read of a global of one of them.
        module.declare_function(
            "perry_verify_facts_families",
            crate::types::VOID,
            &[I64, I64, I64],
        );
        module.declare_function(
            "perry_verify_facts_family_observed",
            crate::types::VOID,
            &[I64, I64],
        );
        // LIFE G1: the death points of the census's lifetime claims.
        module.declare_function(
            "perry_verify_facts_life_dead",
            crate::types::VOID,
            &[I64, I64, I64, I64, I64],
        );
        module.declare_function("perry_verify_facts_life_arg", I64, &[I64]);
        module.declare_function(
            "perry_verify_facts_life_arg_dead",
            crate::types::VOID,
            &[I64, I64, I64, I64],
        );
    }
    // #8655: guarded packed-array / dense Array-subclass read before the
    // fully generic dynamic dispatcher. Used by unknown-receiver loop reads,
    // and (#T2) the single out-of-line exit of the emitted dynamic `obj[i]`
    // site (`expr/index_get/inline_dyn_typed_array.rs`): it absorbs the
    // per-kind typed-array ladder's rejected cases, the whole shape-carried
    // Array-subclass IC tower and the lazy-JSON-array probe, each of which was
    // an acceleration of a decision this helper already makes — and it is
    // handed the SAME site cache slot, so the primed words are unchanged.
    module.declare_function("js_packed_arraylike_index_get", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function(
        "js_packed_arraylike_loop_guard",
        I32,
        &[DOUBLE, DOUBLE, I32, PTR],
    );
    // #8773: same complete packed-loop admission, returning the validated
    // live receiver address. Captured bindings may hold an array-growth
    // forwarding stub and cannot be rewritten like a compiler-private local.
    module.declare_function(
        "js_packed_arraylike_loop_guard_live",
        I64,
        &[DOUBLE, DOUBLE, I32, PTR],
    );
    // #8773: O(1) revalidation against descriptor words published by the
    // complete guard. Used before later observable indexed effects without
    // repeating dense-layout discovery or descriptor publication.
    module.declare_function(
        "js_packed_arraylike_loop_revalidate_live",
        I64,
        &[DOUBLE, DOUBLE, I32, PTR],
    );
    // Issue #957: tag-aware dynamic index write. Used by `Expr::IndexUpdate`
    // codegen to write back the incremented value without rebuilding the
    // IndexSet dispatch tree. Routes to `js_array_set_index_or_string` for
    // arrays and `js_object_set_field_by_name` for plain objects.
    module.declare_function("js_dyn_index_set", DOUBLE, &[DOUBLE, DOUBLE, DOUBLE]);
    module.declare_function(
        "js_dyn_index_set_strict",
        DOUBLE,
        &[DOUBLE, DOUBLE, DOUBLE, I32],
    );
    module.declare_function("js_string_to_char_array", I64, &[I64]);
    module.declare_function("js_string_repeat", I64, &[I64, DOUBLE]);
    module.declare_function("js_string_replace_js", DOUBLE, &[DOUBLE, DOUBLE, DOUBLE]);
    module.declare_function(
        "js_string_replace_all_js",
        DOUBLE,
        &[DOUBLE, DOUBLE, DOUBLE],
    );
    module.declare_function("js_string_replace_string", I64, &[I64, I64, I64]);
    module.declare_function("js_string_replace_all_string", I64, &[I64, I64, I64]);
    module.declare_function("js_string_equals", I32, &[I64, I64]);
    module.declare_function("js_string_equals_value", I32, &[DOUBLE, DOUBLE]);
    for name in [
        "js_string_slice_eq",
        "js_string_substring_eq",
        "js_string_substr_eq",
    ] {
        module.declare_function(name, I32, &[DOUBLE, DOUBLE, DOUBLE, DOUBLE]);
    }
    module.declare_function("js_string_compare", I32, &[I64, I64]);
    // Repsel Phase 3a (canonical-Str locals): boxed-operand variants for the
    // non-proven-heap compare arms. `js_jsvalue_equals` content-compares
    // strings in any representation mix (heap × SSO) without materializing
    // SSO bits to the heap, and never number-coerces (`5 === "5"` is false).
    // `js_string_compare_value` is the relational (`<`/`>`) counterpart.
    module.declare_function("js_jsvalue_equals", I32, &[DOUBLE, DOUBLE]);
    module.declare_function("js_string_compare_value", I32, &[DOUBLE, DOUBLE]);
    module.declare_function("js_value_to_string_method_arg", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_math_random", DOUBLE, &[]);
    // WebAssembly host runtime (issue #76). All take/return NaN-boxed
    // doubles (JSValues). Implementations live in
    // `perry-runtime/src/webassembly.rs` and forward to
    // `perry-wasm-host`'s C ABI; the wasmi engine is only linked when
    // the user passes `--enable-wasm-runtime`.
    module.declare_function("js_webassembly_validate", DOUBLE, &[DOUBLE]);
    module.declare_function("js_webassembly_compile", DOUBLE, &[DOUBLE]);
    module.declare_function("js_webassembly_module_new", DOUBLE, &[DOUBLE]);
    module.declare_function("js_webassembly_module_exports", DOUBLE, &[DOUBLE]);
    module.declare_function("js_webassembly_module_imports", DOUBLE, &[DOUBLE]);
    module.declare_function(
        "js_webassembly_module_custom_sections",
        DOUBLE,
        &[DOUBLE, DOUBLE],
    );
    module.declare_function("js_webassembly_instantiate", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_wasi_emit_warning", DOUBLE, &[]);
    module.declare_function("js_webassembly_call_export_0", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function(
        "js_webassembly_call_export_1",
        DOUBLE,
        &[DOUBLE, DOUBLE, DOUBLE],
    );
    module.declare_function(
        "js_webassembly_call_export_2",
        DOUBLE,
        &[DOUBLE, DOUBLE, DOUBLE, DOUBLE],
    );
    module.declare_function(
        "js_webassembly_call_export_3",
        DOUBLE,
        &[DOUBLE, DOUBLE, DOUBLE, DOUBLE, DOUBLE],
    );
    module.declare_function(
        "js_webassembly_call_export_4",
        DOUBLE,
        &[DOUBLE, DOUBLE, DOUBLE, DOUBLE, DOUBLE, DOUBLE],
    );
    module.declare_function("js_console_log_spread", VOID, &[I64]);
    module.declare_function("js_console_info_spread", VOID, &[I64]);
    module.declare_function("js_console_debug_spread", VOID, &[I64]);
    module.declare_function("js_console_error_spread", VOID, &[I64]);
    module.declare_function("js_console_warn_spread", VOID, &[I64]);
    // #1002: util format helpers receive console-style spread args.
    module.declare_function("js_util_format", DOUBLE, &[I64]);
    module.declare_function("js_util_format_with_options", DOUBLE, &[DOUBLE, I64]);
    module.declare_function("js_util_inspect", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_util_debuglog", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_util_diff", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_util_inherits", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function(
        "js_util_is_deep_strict_equal",
        DOUBLE,
        &[DOUBLE, DOUBLE, DOUBLE],
    );
    module.declare_function("js_util_strip_vt_control_characters", DOUBLE, &[DOUBLE]);
    module.declare_function("js_util_style_text", DOUBLE, &[DOUBLE, DOUBLE, DOUBLE]);
    module.declare_function("js_util_get_call_sites", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_util_promisify", DOUBLE, &[DOUBLE]);
    module.declare_function("js_util_callbackify", DOUBLE, &[DOUBLE]);
    module.declare_function("js_util_deprecate", DOUBLE, &[DOUBLE, DOUBLE, DOUBLE]);
    module.declare_function("js_util_aborted", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_util_transferable_abort_controller", DOUBLE, &[]);
    module.declare_function("js_util_transferable_abort_signal", DOUBLE, &[DOUBLE]);
    module.declare_function("js_util_parse_args", DOUBLE, &[DOUBLE]);
    module.declare_function("js_boxed_number_new", DOUBLE, &[DOUBLE]);
    module.declare_function("js_boxed_string_new", DOUBLE, &[DOUBLE, I32]);
    module.declare_function("js_boxed_boolean_new", DOUBLE, &[DOUBLE]);
    module.declare_function("js_util_types_is_arguments_object", DOUBLE, &[DOUBLE]);
    module.declare_function("js_util_types_is_promise", DOUBLE, &[DOUBLE]);
    module.declare_function("js_util_types_is_big_int_object", DOUBLE, &[DOUBLE]);
    module.declare_function("js_util_types_is_symbol_object", DOUBLE, &[DOUBLE]);
    module.declare_function("js_util_types_is_array_buffer", DOUBLE, &[DOUBLE]);
    module.declare_function("js_util_types_is_shared_array_buffer", DOUBLE, &[DOUBLE]);
    module.declare_function("js_util_types_is_any_array_buffer", DOUBLE, &[DOUBLE]);
    module.declare_function("js_util_types_is_array_buffer_view", DOUBLE, &[DOUBLE]);
    module.declare_function("js_util_types_is_data_view", DOUBLE, &[DOUBLE]);
    module.declare_function("js_util_types_is_typed_array", DOUBLE, &[DOUBLE]);
    module.declare_function("js_util_types_is_uint8_array", DOUBLE, &[DOUBLE]);
    module.declare_function("js_util_types_is_int8_array", DOUBLE, &[DOUBLE]);
    module.declare_function("js_util_types_is_int16_array", DOUBLE, &[DOUBLE]);
    module.declare_function("js_util_types_is_uint16_array", DOUBLE, &[DOUBLE]);
    module.declare_function("js_util_types_is_int32_array", DOUBLE, &[DOUBLE]);
    module.declare_function("js_util_types_is_uint32_array", DOUBLE, &[DOUBLE]);
    module.declare_function("js_util_types_is_float16_array", DOUBLE, &[DOUBLE]);
    module.declare_function("js_util_types_is_float32_array", DOUBLE, &[DOUBLE]);
    module.declare_function("js_util_types_is_float64_array", DOUBLE, &[DOUBLE]);
    module.declare_function("js_util_types_is_uint8_clamped_array", DOUBLE, &[DOUBLE]);
    module.declare_function("js_util_types_is_big_int64_array", DOUBLE, &[DOUBLE]);
    module.declare_function("js_util_types_is_big_uint64_array", DOUBLE, &[DOUBLE]);
    module.declare_function("js_util_types_is_map", DOUBLE, &[DOUBLE]);
    module.declare_function("js_util_types_is_weak_map", DOUBLE, &[DOUBLE]);
    module.declare_function("js_util_types_is_set", DOUBLE, &[DOUBLE]);
    module.declare_function("js_util_types_is_weak_set", DOUBLE, &[DOUBLE]);
    module.declare_function("js_util_types_is_date", DOUBLE, &[DOUBLE]);
    module.declare_function("js_util_types_is_reg_exp", DOUBLE, &[DOUBLE]);
    module.declare_function("js_util_types_is_async_function", DOUBLE, &[DOUBLE]);
    module.declare_function("js_util_types_is_generator_function", DOUBLE, &[DOUBLE]);
    module.declare_function("js_util_types_is_generator_object", DOUBLE, &[DOUBLE]);
    module.declare_function("js_util_types_is_native_error", DOUBLE, &[DOUBLE]);
    module.declare_function("js_util_types_is_number_object", DOUBLE, &[DOUBLE]);
    module.declare_function("js_util_types_is_string_object", DOUBLE, &[DOUBLE]);
    module.declare_function("js_util_types_is_boolean_object", DOUBLE, &[DOUBLE]);
    module.declare_function("js_util_types_is_boxed_primitive", DOUBLE, &[DOUBLE]);
    module.declare_function("js_util_types_is_external", DOUBLE, &[DOUBLE]);
    module.declare_function(
        "js_util_types_is_module_namespace_object",
        DOUBLE,
        &[DOUBLE],
    );
    module.declare_function("js_util_types_is_key_object", DOUBLE, &[DOUBLE]);
    module.declare_function("js_util_types_is_crypto_key", DOUBLE, &[DOUBLE]);
    module.declare_function("js_util_types_is_proxy", DOUBLE, &[DOUBLE]);
    module.declare_function("js_util_types_is_map_iterator", DOUBLE, &[DOUBLE]);
    module.declare_function("js_util_types_is_set_iterator", DOUBLE, &[DOUBLE]);
    module.declare_function("js_data_view_new", DOUBLE, &[DOUBLE, DOUBLE, DOUBLE]);
    // #6386: direct DataView accessor entries for statically-typed receivers
    // (kind codes = `DataViewKind` repr(i32) discriminants; trailing i32 is
    // the source-level argc, forwarded for the generic-dispatch fallback).
    module.declare_function("js_buffer_numeric_plain", I32, &[DOUBLE]);
    module.declare_function("js_buffer_read_direct", DOUBLE, &[DOUBLE, DOUBLE, I32]);
    module.declare_function("js_buffer_read_big_direct", DOUBLE, &[DOUBLE, DOUBLE, I32]);
    module.declare_function(
        "js_buffer_write_big_direct",
        DOUBLE,
        &[DOUBLE, DOUBLE, DOUBLE, I32],
    );
    module.declare_function(
        "js_buffer_text_direct",
        DOUBLE,
        &[DOUBLE, DOUBLE, DOUBLE, DOUBLE, I32],
    );
    module.declare_function("js_buffer_view_direct", DOUBLE, &[DOUBLE, DOUBLE, DOUBLE]);
    module.declare_function(
        "js_buffer_member_builtin",
        DOUBLE,
        &[DOUBLE, DOUBLE, DOUBLE, DOUBLE, I32, I32],
    );
    module.declare_function(
        "js_buffer_write_direct",
        DOUBLE,
        &[DOUBLE, DOUBLE, DOUBLE, I32],
    );
    module.declare_function(
        "js_buffer_numeric_builtin",
        DOUBLE,
        &[DOUBLE, DOUBLE, DOUBLE, I32],
    );
    module.declare_function(
        "js_data_view_get_direct",
        DOUBLE,
        &[DOUBLE, DOUBLE, DOUBLE, I32, I32],
    );
    module.declare_function(
        "js_data_view_set_direct",
        DOUBLE,
        &[DOUBLE, DOUBLE, DOUBLE, DOUBLE, I32, I32],
    );
    module.declare_function("js_getenv", I64, &[I64]);
    module.declare_function("js_getenv_value", DOUBLE, &[I64]);
    // SNAP census site hook (`expr/snap_env_site.rs`): instrumented compiles only.
    if crate::expr::snap_env_site::census_compile() {
        module.declare_function("js_snap_env_site", VOID, &[I32]);
        module.declare_function("js_snap_argv_site", VOID, &[I32, I64]);
        module.declare_function("js_snap_compare_literal", VOID, &[I32, DOUBLE, DOUBLE, I32]);
        module.declare_function("js_snap_require_edge", VOID, &[I32]);
    }
    // #1344: process.env.X = v / delete process.env.X.
    module.declare_function("js_setenv", VOID, &[I64, DOUBLE]);
    module.declare_function("js_removeenv", VOID, &[I64]);
    // #1350: process.exitCode get/set.
    module.declare_function("js_process_exit_code_get", DOUBLE, &[]);
    module.declare_function("js_process_exit_code_set", DOUBLE, &[DOUBLE]);
    module.declare_function("js_console_table", VOID, &[DOUBLE]);
    module.declare_function("js_console_table_with_properties", VOID, &[DOUBLE, DOUBLE]);
    module.declare_function("js_console_trace", VOID, &[DOUBLE]);
    module.declare_function("js_console_trace_spread", VOID, &[I64]);
    // process.* — see `perry-runtime/src/os.rs` and `perry-runtime/src/process.rs`.
    // Most process accessors return raw pointers (I64) that the call site
    // must NaN-box. The ones that return already-boxed f64 values
    // (`js_process_versions`, `js_process_memory_usage`, `js_process_hrtime_bigint`,
    // `js_process_stdin/out/err`) are declared as DOUBLE.
    module.declare_function("js_process_cwd", I64, &[]);
    module.declare_function("js_process_argv", I64, &[]);
    module.declare_function("js_process_argv_value", DOUBLE, &[]);
    module.declare_function("js_process_pid", DOUBLE, &[]);
    module.declare_function("js_process_ppid", DOUBLE, &[]);
    module.declare_function("js_process_uptime", DOUBLE, &[]);
    module.declare_function("js_process_version", I64, &[]);
    module.declare_function("js_process_versions", DOUBLE, &[]);
    module.declare_function("js_process_memory_usage", DOUBLE, &[]);
    // node:v8 (#3137/#3138/#3142).
    module.declare_function("js_bigint_as_int_n_call", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_bigint_as_uint_n_call", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_v8_serialize", DOUBLE, &[DOUBLE]);
    module.declare_function("js_v8_deserialize", DOUBLE, &[DOUBLE]);
    module.declare_function("js_v8_get_heap_statistics", DOUBLE, &[]);
    module.declare_function("js_v8_get_heap_code_statistics", DOUBLE, &[]);
    module.declare_function("js_v8_get_heap_space_statistics", DOUBLE, &[]);
    module.declare_function("js_v8_cached_data_version_tag", DOUBLE, &[]);
    module.declare_function("js_v8_get_heap_snapshot", DOUBLE, &[DOUBLE]);
    module.declare_function("js_v8_write_heap_snapshot", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_v8_gc_profiler_new", DOUBLE, &[]);
    module.declare_function("js_v8_gc_profiler_start", DOUBLE, &[DOUBLE]);
    module.declare_function("js_v8_gc_profiler_stop", DOUBLE, &[DOUBLE]);
    module.declare_function("js_v8_gc_profiler_report", DOUBLE, &[]);
    // node:v8 Serializer/Deserializer classes (#3680) + lifecycle/diagnostic (#3679).
    module.declare_function("js_v8_serializer_new", DOUBLE, &[DOUBLE]);
    module.declare_function("js_v8_deserializer_new", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_v8_noop_undefined", DOUBLE, &[]);
    module.declare_function("js_v8_is_building_snapshot", DOUBLE, &[]);
    module.declare_function("js_v8_namespace", DOUBLE, &[PTR, I64]);
    module.declare_function("js_v8_throw_not_building_snapshot", DOUBLE, &[]);
    module.declare_function("js_v8_promise_hooks_on_init", DOUBLE, &[DOUBLE]);
    module.declare_function("js_v8_promise_hooks_on_before", DOUBLE, &[DOUBLE]);
    module.declare_function("js_v8_promise_hooks_on_after", DOUBLE, &[DOUBLE]);
    module.declare_function("js_v8_promise_hooks_on_settled", DOUBLE, &[DOUBLE]);
    module.declare_function("js_v8_promise_hooks_create_hook", DOUBLE, &[DOUBLE]);
    module.declare_function("js_process_thread_cpu_usage", DOUBLE, &[DOUBLE]);
    module.declare_function("js_process_available_memory", DOUBLE, &[]);
    module.declare_function("js_process_constrained_memory", DOUBLE, &[]);
    module.declare_function("js_process_source_maps_enabled", DOUBLE, &[]);
    module.declare_function("js_process_set_source_maps_enabled", DOUBLE, &[DOUBLE]);
    module.declare_function(
        "js_process_has_uncaught_exception_capture_callback",
        DOUBLE,
        &[],
    );
    module.declare_function(
        "js_process_set_uncaught_exception_capture_callback",
        DOUBLE,
        &[DOUBLE],
    );
    module.declare_function(
        "js_process_add_uncaught_exception_capture_callback",
        DOUBLE,
        &[DOUBLE],
    );
    module.declare_function("js_process_getuid", DOUBLE, &[]);
    module.declare_function("js_process_geteuid", DOUBLE, &[]);
    module.declare_function("js_process_getgid", DOUBLE, &[]);
    module.declare_function("js_process_getegid", DOUBLE, &[]);
    module.declare_function("js_process_emit_warning", VOID, &[DOUBLE, DOUBLE, DOUBLE]);
    module.declare_function("js_process_cpu_usage", DOUBLE, &[DOUBLE]);
    module.declare_function("js_process_resource_usage", DOUBLE, &[]);
    module.declare_function("js_process_active_resources_info", DOUBLE, &[]);
    module.declare_function("js_process_env", DOUBLE, &[]);
    module.declare_function("js_process_hrtime_bigint", DOUBLE, &[]);
    module.declare_function("js_process_hrtime", DOUBLE, &[DOUBLE]);
    module.declare_function("js_process_title", DOUBLE, &[]);
    module.declare_function("js_process_set_title", VOID, &[DOUBLE]);
    module.declare_function("js_process_chdir", VOID, &[I64]);
    // #2013 — f64-taking variant that validates type before dispatch.
    module.declare_function("js_process_chdir_jsv", VOID, &[DOUBLE]);
    module.declare_function("js_process_kill", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_process_exit", VOID, &[DOUBLE]);
    module.declare_function("js_process_abort", VOID, &[]);
    module.declare_function("js_process_umask", DOUBLE, &[]);
    module.declare_function("js_process_umask_set", DOUBLE, &[DOUBLE]);
    module.declare_function("js_process_on", DOUBLE, &[I64, I64]);
    module.declare_function("js_process_add_listener", DOUBLE, &[I64, I64]);
    module.declare_function("js_process_once", DOUBLE, &[I64, I64]);
    module.declare_function("js_process_prepend_listener", DOUBLE, &[I64, I64]);
    module.declare_function("js_process_prepend_once_listener", DOUBLE, &[I64, I64]);
    module.declare_function("js_process_emit", DOUBLE, &[I64, I64]);
    module.declare_function("js_process_emit_before_exit", VOID, &[DOUBLE]);
    module.declare_function("js_process_emit_before_exit_pending", VOID, &[]);
    module.declare_function("js_process_run_exit_sequence", VOID, &[]);
    module.declare_function("js_process_run_finalization_exit", VOID, &[]);
    module.declare_function("js_trace_events_flush_output", VOID, &[]);
    module.declare_function("js_promise_report_unhandled_rejections", VOID, &[]);
    // #6666: the natural-exit epilogue returns the stored `process.exitCode`
    // (default 0) as the process status instead of a hardcoded 0.
    module.declare_function("js_process_pending_exit_code", I32, &[]);
    module.declare_function(
        "js_gc_release_current_thread_collection_side_allocations",
        VOID,
        &[],
    );
    module.declare_function("js_gc_native_entry", VOID, &[]);
    module.declare_function("js_process_remove_listener", DOUBLE, &[I64, I64]);
    module.declare_function("js_process_off", DOUBLE, &[I64, I64]);
    module.declare_function("js_process_remove_all_listeners", DOUBLE, &[I64]);
    module.declare_function("js_process_listener_count", DOUBLE, &[I64, I64]);
    module.declare_function("js_process_listeners", I64, &[I64]);
    module.declare_function("js_process_raw_listeners", I64, &[I64]);
    module.declare_function("js_process_event_names", I64, &[]);
    module.declare_function("js_process_set_max_listeners", DOUBLE, &[DOUBLE]);
    module.declare_function("js_process_get_max_listeners", DOUBLE, &[]);
    module.declare_function("js_process_get_builtin_module", DOUBLE, &[DOUBLE]);
    module.declare_function("js_process_get_builtin_module_devirt", DOUBLE, &[DOUBLE]);
    module.declare_function("js_process_execve", DOUBLE, &[DOUBLE, DOUBLE, DOUBLE]);
    // #3108: process.sourceMapsEnabled getter + setSourceMapsEnabled(bool).
    module.declare_function("js_process_source_maps_enabled", DOUBLE, &[]);
    module.declare_function("js_process_set_source_maps_enabled", DOUBLE, &[DOUBLE]);
    module.declare_function("js_module_is_builtin", DOUBLE, &[DOUBLE]);
    module.declare_function(
        "js_module_find_package_json",
        DOUBLE,
        &[DOUBLE, DOUBLE, DOUBLE],
    );
    module.declare_function("js_module_find_source_map", DOUBLE, &[DOUBLE]);
    module.declare_function("js_module_source_map_new", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_module_register", DOUBLE, &[DOUBLE, DOUBLE, DOUBLE]);
    module.declare_function("js_module_register_hooks", DOUBLE, &[DOUBLE]);
    module.declare_function("js_process_next_tick", VOID, &[I64, I64]);
    module.declare_function("js_process_stdin", DOUBLE, &[]);
    module.declare_function("js_process_stdout", DOUBLE, &[]);
    module.declare_function("js_process_stderr", DOUBLE, &[]);
    // readline (#347) — Phase 2 raw-mode toggle + stdin event handlers.
    module.declare_function("js_readline_set_raw_mode", DOUBLE, &[DOUBLE]);
    module.declare_function("js_readline_stdin_on", VOID, &[I64, I64]);
    module.declare_function("js_readline_stdin_remove_listener", DOUBLE, &[I64, I64]);
    module.declare_function("js_readline_stdin_pause", DOUBLE, &[]);
    module.declare_function("js_readline_stdin_resume", DOUBLE, &[]);
    module.declare_function("js_readline_stdin_unref", DOUBLE, &[]);
    module.declare_function("js_readline_stdin_ref", DOUBLE, &[]);
    module.declare_function("js_readline_stdin_destroy", DOUBLE, &[]);
    // tty (#347 Phase 3) — isatty + stdout dimensions + resize handler.
    module.declare_function("js_tty_isatty", DOUBLE, &[DOUBLE]);
    module.declare_function("js_tty_read_stream_new", DOUBLE, &[DOUBLE]);
    module.declare_function("js_tty_write_stream_new", DOUBLE, &[DOUBLE]);
    module.declare_function("js_wasi_constructor_call", DOUBLE, &[DOUBLE]);
    module.declare_function("js_process_stdin_isatty", DOUBLE, &[]);
    module.declare_function("js_process_stdout_isatty", DOUBLE, &[]);
    module.declare_function("js_process_stderr_isatty", DOUBLE, &[]);
    module.declare_function("js_process_stdout_columns", DOUBLE, &[]);
    module.declare_function("js_process_stdout_rows", DOUBLE, &[]);
    module.declare_function("js_process_stdout_on", DOUBLE, &[I64, I64]);
    // os.* — also used by Expr::OsArch/Type/Platform/Release/Hostname/EOL.
    module.declare_function("js_os_platform", I64, &[]);
    module.declare_function("js_os_arch", I64, &[]);
    module.declare_function("js_os_type", I64, &[]);
    module.declare_function("js_os_release", I64, &[]);
    module.declare_function("js_os_hostname", I64, &[]);
    module.declare_function("js_os_eol", I64, &[]);
    module.declare_function("js_os_available_parallelism", DOUBLE, &[]);
    module.declare_function("js_os_endianness", I64, &[]);
    module.declare_function("js_os_dev_null", I64, &[]);
    module.declare_function("js_os_machine", I64, &[]);
    module.declare_function("js_os_loadavg", I64, &[]);
    module.declare_function("js_os_version", I64, &[]);
    // Heap-allocated mutable capture boxes.
    // See crates/perry-runtime/src/box.rs. These let multiple
    // closures share mutable state (e.g. a counter captured by
    // both inc() and get() in a returned object literal).
    module.declare_function("js_box_alloc_bits", I64, &[I64]);
    module.declare_function("js_box_get_bits", I64, &[I64]);
    module.declare_function("js_box_get_bits_named", I64, &[I64, DOUBLE]);
    module.declare_function("js_box_set_bits", VOID, &[I64, I64]);
    module.declare_function("js_box_get_bits_trusted", I64, &[I64]);
    module.declare_function("js_box_get_bits_trusted_named", I64, &[I64, DOUBLE]);
    module.declare_function("js_box_alloc", I64, &[DOUBLE]);
    module.declare_function("js_box_get", DOUBLE, &[I64]);
    module.declare_function("js_box_set", VOID, &[I64, DOUBLE]);
    module.declare_function("js_i32_box_alloc", I64, &[I32]);
    module.declare_function("js_i32_box_get", I32, &[I64]);
    module.declare_function("js_i32_box_set", VOID, &[I64, I32]);
    module.declare_function("js_box_release", VOID, &[I64]);
    module.declare_function("js_i32_box_release", VOID, &[I64]);
    module.declare_function("js_bool_box_release", VOID, &[I64]);
    // #10464: frame-exit release of cells an ordinary frame minted.
    module.declare_function("js_box_scope_release", VOID, &[I64]);
    module.declare_function("js_i32_box_scope_release", VOID, &[I64]);
    module.declare_function("js_bool_box_scope_release", VOID, &[I64]);
    module.declare_function("js_bool_box_alloc", I64, &[I32]);
    module.declare_function("js_bool_box_get", I32, &[I64]);
    module.declare_function("js_bool_box_set", VOID, &[I64, I32]);
    module.declare_function(
        "js_arguments_call_spread",
        DOUBLE,
        &[DOUBLE, DOUBLE, I64, DOUBLE, DOUBLE],
    );
    module.declare_function(
        "js_arguments_bundle_call_spread",
        DOUBLE,
        &[DOUBLE, DOUBLE, I64, DOUBLE, DOUBLE],
    );
    module.declare_function(
        "js_arguments_forward_apply",
        DOUBLE,
        &[DOUBLE, DOUBLE, DOUBLE, DOUBLE],
    );
    module.declare_function("js_arguments_length_value", DOUBLE, &[DOUBLE]);
    module.declare_function("js_arguments_object_alloc", I64, &[DOUBLE, DOUBLE, I32]);
    module.declare_function(
        "js_arguments_object_alloc_mapped",
        I64,
        &[DOUBLE, DOUBLE, I32],
    );
    module.declare_function("js_arguments_object_map_index", VOID, &[I64, I32, I64]);
    // #10509: `arguments[k]` against an elided Arguments object.
    module.declare_function("js_arguments_bundle_index_get", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function(
        "js_arguments_bundle_get_slow",
        DOUBLE,
        &[DOUBLE, DOUBLE, DOUBLE, PTR, I32],
    );
    // R-ARGV: a body that holds its arguments by value.
    module.declare_function("js_arguments_bundle_values", VOID, &[DOUBLE, I32, PTR]);
    module.declare_function("js_array_like_to_array", I64, &[DOUBLE]);
    module.declare_function("js_object_get_class_id", I32, &[I64]);
    module.declare_function("js_object_alloc_with_parent", I64, &[I32, I32, I32]);
    // Class instance allocator that pre-populates the keys_array with
    // the class's field names. Required so the LLVM PropertyGet/Set
    // fast path's slot indices match the runtime's by-name dispatch
    // (which walks keys_array). Without this, classes that mix
    // fast-path field access with runtime-helper field access (e.g.
    // PropertySet via fast path + PropertyUpdate via runtime) end up
    // reading/writing different slots for the same field name.
    module.declare_function(
        "js_object_alloc_class_with_keys",
        I64,
        &[I32, I32, I32, PTR, I32],
    );
    // Wall 45: merged-layout allocator for dynamic-parent subclasses
    // (`class X extends _mod.default`). Args: (class_id, own_field_count,
    // own_packed_keys, own_packed_keys_len). Resolves the runtime-registered
    // parent layout and allocates `[parent keys..] ++ [own keys..]` so
    // inherited fields land at the parent's slot indices.
    module.declare_function(
        "js_object_alloc_class_dynamic_parent",
        I64,
        &[I32, I32, PTR, I32],
    );
    // Fast class allocator that takes a pre-built keys_array pointer
    // directly, bypassing the per-call SHAPE_CACHE lookup. The codegen
    // emits one `js_build_class_keys_array` call at module init per
    // class, stores the result in a per-class global, then uses this
    // function on every `new ClassName()` call.
    module.declare_function(
        "js_object_alloc_class_inline_keys",
        I64,
        &[I32, I32, I32, I64],
    );
    module.declare_function(
        "js_object_alloc_class_inline_keys_stamped",
        I64,
        &[I32, I32, I32, I64, I32, I64],
    );
    module.declare_function("js_build_class_keys_array", I64, &[I32, I32, PTR, I32, I64]);
    module.declare_function("js_object_layout_for_keys", I32, &[I64, I32]);
    module.declare_function(
        "js_object_layout_for_class_keys",
        I32,
        &[I64, I32, I32, I64],
    );
    module.declare_function(
        "js_object_layout_for_class_keys_live",
        I32,
        &[I64, I32, I32, I32, I64],
    );
    // #10123: (shape_id, NaN-boxed key) -> inline slot index, or -1. The
    // element-shape loop clone's shape-keyed preheader resolves each tracked
    // property once against the shape the runtime just proved.
    module.declare_function("js_shape_ordinary_inline_slot_for_key", I32, &[I32, I64]);
    // Step 4b loop regions: the store-licensing twin (attribute summary 0).
    module.declare_function(
        "js_region_loop_prime",
        I64,
        &[PTR, I32, I32, I64, I64, I64, I64, I64, I32, I32, I32, I32],
    );
    // Design step 4: the per-class mint with the driver's static id, and the
    // literal-shape seed.
    module.declare_function(
        "js_object_layout_for_class_keys_static",
        I32,
        &[I64, I32, I32, I32, PTR, I64, I32],
    );
    module.declare_function(
        "js_object_final_layout_for_class_keys_static_constfn",
        I32,
        &[I64, I32, I32, I32, PTR, I64, PTR, I32],
    );
    module.declare_function(
        "js_object_finalize_constfn_static",
        I64,
        &[I64, I32, PTR, I32, I32, I32, I32, I64, PTR, I32],
    );
    module.declare_function("perry_alloc_layout", PTR, &[PTR]);
    module.declare_function("perry_alloc_literal_layout", PTR, &[PTR]);
    module.declare_function("perry_alloc_class_family", PTR, &[PTR, I32, I32]);
    module.declare_function(
        "perry_function_family_symbol_set",
        DOUBLE,
        &[PTR, I32, DOUBLE, DOUBLE, DOUBLE, I32],
    );
    module.declare_function("perry_create_family", DOUBLE, &[PTR, DOUBLE]);
    module.declare_function(
        "perry_bind_family_prototype",
        DOUBLE,
        &[PTR, DOUBLE, PTR, PTR, I32],
    );
    // `PERRY_CHECK_CONTRACTS` builds only.
    module.declare_function("js_create_family_contract_check", VOID, &[PTR, DOUBLE]);
    module.declare_function("js_shape_run_static_seed", VOID, &[]);
    // Inline bump-allocator state accessor + slow path. Ordinary allocation
    // kernels keep `js_pheap_states` for the activation. Self-recursive
    // allocators resolve it in a public wrapper and forward it as a hidden body
    // parameter. Both forms then read/write the bump-pointer state via fixed
    // GEPs (data=0, offset=8, size=16). When the bump check fails, codegen calls
    // `js_inline_arena_slow_alloc` which syncs back to the underlying
    // arena, allocates a new block, and returns the new pointer.
    //
    // The runtime structs live in `crates/perry-runtime/src/arena.rs`.
    // Field offsets are load-bearing — keep `#[repr(C)] InlineArenaState`
    // in sync with the GEPs we emit in `lower_call::compile_new`.
    module.declare_function(crate::function::TLS_ADDRESS_INTRINSIC, PTR, &[PTR]);
    #[cfg(not(feature = "native-frontend-host"))]
    {
        module.declare_function("js_inline_arena_state", PTR, &[]);
        module.add_external_tls_global(
            "PERRY_INLINE_ARENA_STATE",
            "{ ptr, i64, i64, ptr, ptr }",
            "initialexec",
        );
        module.declare_function("js_inline_arena_slow_alloc", PTR, &[PTR, I64, I64]);
        // The page heap's class states and their refill entry.
        module.add_external_tls_global("PERRY_PHEAP_STATES", "[62 x [8 x i64]]", "initialexec");
        module.declare_function("js_pheap_refill", VOID, &[PTR]);
        module.declare_function("js_pheap_states", PTR, &[]);
    }
    module.declare_function("js_object_delete_field", I32, &[I64, I64]);
    // Primitive-safe `delete` wrappers: take the RAW NaN-boxed receiver (DOUBLE)
    // so `delete (number).x` / `delete (number)[k]` no-op to `true` instead of
    // unboxing the primitive's bits as a garbage ObjectHeader* (EXC_BAD_ACCESS).
    module.declare_function("js_object_delete_field_value", I32, &[DOUBLE, I64]);
    module.declare_function("js_object_delete_named_value", I32, &[DOUBLE, I64]);
    module.declare_function("js_object_delete_dynamic_value", I32, &[DOUBLE, DOUBLE]);
    // Box a `delete` success bit into a JS boolean, throwing TypeError in
    // strict mode when the delete was refused (non-configurable property).
    module.declare_function("js_delete_result", DOUBLE, &[I32, I32]);
    // js_eq takes JSValue (#[repr(transparent)] u64) for both
    // params + return — i64 in the ABI, not double.
    module.declare_function("js_eq", I64, &[I64, I64]);
    module.declare_function("js_loose_eq", I64, &[I64, I64]);
    module.declare_function("js_number_to_fixed", I64, &[DOUBLE, DOUBLE]);
    module.declare_function("js_string_replace_regex", I64, &[I64, I64, I64]);
    module.declare_function("js_string_replace_all_regex", I64, &[I64, I64, I64]);
    module.declare_function("js_array_at", DOUBLE, &[I64, DOUBLE]);
    // Date getters: all take a timestamp double, return a double.
    module.declare_function("js_date_get_time", DOUBLE, &[DOUBLE]);
    module.declare_function("js_date_get_full_year", DOUBLE, &[DOUBLE]);
    module.declare_function("js_date_get_month", DOUBLE, &[DOUBLE]);
    module.declare_function("js_date_get_date", DOUBLE, &[DOUBLE]);
    module.declare_function("js_date_get_day", DOUBLE, &[DOUBLE]);
    module.declare_function("js_date_get_hours", DOUBLE, &[DOUBLE]);
    module.declare_function("js_date_get_minutes", DOUBLE, &[DOUBLE]);
    module.declare_function("js_date_get_seconds", DOUBLE, &[DOUBLE]);
    module.declare_function("js_date_get_milliseconds", DOUBLE, &[DOUBLE]);
    module.declare_function("js_date_get_utc_day", DOUBLE, &[DOUBLE]);
    module.declare_function("js_date_get_utc_full_year", DOUBLE, &[DOUBLE]);
    module.declare_function("js_date_get_utc_month", DOUBLE, &[DOUBLE]);
    module.declare_function("js_date_get_utc_date", DOUBLE, &[DOUBLE]);
    module.declare_function("js_date_get_utc_hours", DOUBLE, &[DOUBLE]);
    module.declare_function("js_date_get_utc_minutes", DOUBLE, &[DOUBLE]);
    module.declare_function("js_date_get_utc_seconds", DOUBLE, &[DOUBLE]);
    module.declare_function("js_date_get_utc_milliseconds", DOUBLE, &[DOUBLE]);
    module.declare_function("js_date_value_of", DOUBLE, &[DOUBLE]);
    module.declare_function("js_date_get_timezone_offset", DOUBLE, &[DOUBLE]);
    // #2089: deref a Date (NaN-boxed DateCell pointer) to its ms timestamp for
    // ordered relational compares; a plain number passes through unchanged.
    module.declare_function("js_date_coerce_number", DOUBLE, &[DOUBLE]);
    // Abstract relational comparison (`<`, `<=`, `>`, `>=`) for operands that
    // aren't both statically numeric: full ToPrimitive / string / BigInt /
    // mixed-numeric semantics. Each returns a NaN-boxed boolean.
    module.declare_function("js_rel_lt", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_rel_le", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_rel_gt", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_rel_ge", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_date_to_string", I64, &[DOUBLE]);
    module.declare_function("js_date_to_iso_string", I64, &[DOUBLE]);
    module.declare_function("js_date_to_iso_string_or_throw", I64, &[DOUBLE]);
    module.declare_function("js_date_new_from_timestamp", DOUBLE, &[DOUBLE]);
    module.declare_function("js_date_new_from_value", DOUBLE, &[DOUBLE]);
    module.declare_function("js_array_indexOf_f64", I32, &[I64, DOUBLE]);
    // #2804: indexOf/includes carry an optional fromIndex (value, fromIndex, has_from).
    // Return I64 so indices >= 2^31 are not truncated.
    module.declare_function("js_array_indexOf_jsvalue", I64, &[I64, DOUBLE, DOUBLE, I32]);
    module.declare_function(
        "js_array_last_index_of_jsvalue",
        I64,
        &[I64, DOUBLE, DOUBLE, I32],
    );
    module.declare_function("js_array_includes_f64", I32, &[I64, DOUBLE]);
    module.declare_function(
        "js_array_includes_jsvalue",
        I32,
        &[I64, DOUBLE, DOUBLE, I32],
    );
    module.declare_function("js_map_size", I32, &[I64]);
    module.declare_function("js_map_size__Map", I32, &[I64]);
    module.declare_function("js_map_clear", VOID, &[I64]);
    module.declare_function("js_set_clear", VOID, &[I64]);
    // Map iteration: entries/keys/values all take a map pointer and return an array pointer.
    module.declare_function("js_map_entries", I64, &[I64]);
    module.declare_function("js_map_keys", I64, &[I64]);
    module.declare_function("js_map_values", I64, &[I64]);
    // Direct entry access for the `for (const [k, v] of map)` fast path
    // — skips the pair-Array materialization that `js_map_entries`
    // would do. (Map ptr, entry idx) → key / value.
    module.declare_function("js_map_entry_key_at", DOUBLE, &[I64, I32]);
    module.declare_function("js_map_entry_value_at", DOUBLE, &[I64, I32]);
    // RAW twins for the for-of walkers: bounded by the raw extent, never
    // compact (the un-suffixed accessors above are live-index and compact).
    module.declare_function("js_map_entry_key_raw_at", DOUBLE, &[I64, I32]);
    module.declare_function("js_map_entry_value_raw_at", DOUBLE, &[I64, I32]);
    module.declare_function("js_set_value_raw_at", DOUBLE, &[I64, I32]);
    // #6075: current index of a key/value (or -1) for the delete-safe for-of
    // fast path. Takes the NaN-boxed collection + key; strips internally.
    module.declare_function("js_map_find_key_index", DOUBLE, &[DOUBLE, DOUBLE]);
    // Map/Set forEach: (collection_ptr, callback_nanboxed_f64, thisArg_f64) -> void (#2830)
    module.declare_function("js_map_foreach", VOID, &[I64, DOUBLE, DOUBLE]);
    module.declare_function("js_set_foreach", VOID, &[I64, DOUBLE, DOUBLE]);
    // #2856: value-level Map/Set iterator methods return a real iterator
    // OBJECT (raw ptr as i64; caller NaN-boxes), unlike the eager Array
    // materializers above which still back the for-of/spread fast paths.
    module.declare_function("js_map_entries_iter_obj", I64, &[I64]);
    module.declare_function("js_map_keys_iter_obj", I64, &[I64]);
    module.declare_function("js_map_values_iter_obj", I64, &[I64]);
    module.declare_function("js_set_values_iter_obj", I64, &[I64]);
    module.declare_function("js_set_keys_iter_obj", I64, &[I64]);
    module.declare_function("js_set_entries_iter_obj", I64, &[I64]);
    // Set to array conversion (for Set iteration via for...of)
    module.declare_function("js_set_to_array", I64, &[I64]);
    // Direct element access for the `for (const x of set)` fast path —
    // skips the throwaway Array allocation that `js_set_to_array` would do.
    module.declare_function("js_set_value_at", DOUBLE, &[I64, I32]);
    // Splice is unusual: takes an out-pointer for the deleted array
    // and returns the modified-in-place input (the splice point may
    // realloc). Param order is (arr, start, delete_count, items_ptr,
    // items_count, out_arr_ptr).
    module.declare_function("js_array_splice", I64, &[I64, I32, I32, PTR, I32, PTR]);
    module.declare_function(
        "js_array_splice_values",
        I64,
        &[DOUBLE, DOUBLE, DOUBLE, PTR, I32, PTR],
    );
    module.declare_function("js_parse_int", DOUBLE, &[I64, DOUBLE]);
    module.declare_function("js_parse_int_value", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_parse_float", DOUBLE, &[I64]);
    module.declare_function("js_array_reduce", DOUBLE, &[I64, I64, I32, DOUBLE]);
    module.declare_function("js_array_reduce_right", DOUBLE, &[I64, I64, I32, DOUBLE]);
    module.declare_function("js_array_sort_default", I64, &[I64]);
    module.declare_function("js_array_reverse", I64, &[I64]);
    module.declare_function("js_array_reverse_value", DOUBLE, &[DOUBLE]);
    module.declare_function("js_array_flat", I64, &[I64]);
    module.declare_function("js_array_flat_depth", I64, &[I64, DOUBLE]);
    module.declare_function("js_array_flatMap", I64, &[I64, I64]);
    module.declare_function("js_array_sort_with_comparator", I64, &[I64, I64]);
    module.declare_function("js_array_sort_numeric_order", I64, &[I64, I64, I32]);
    module.declare_function("js_array_sort_key_order", I64, &[I64, I64, I32, DOUBLE]);
    // #2796: validate sort/toSorted comparator (function | undefined) before sorting.
    module.declare_function("js_validate_array_comparator", I64, &[DOUBLE]);
    // #4091: non-callable callback validators for higher-order array /
    // TypedArray methods. Standard form takes the boxed callback; the `map`
    // form also takes the receiver handle so it can pick the typed-array
    // message format.
    module.declare_function("js_validate_array_callback", I64, &[DOUBLE]);
    module.declare_function("js_validate_array_map_callback", I64, &[I64, DOUBLE]);
    // ES2023 immutable array methods
    module.declare_function("js_array_to_reversed", I64, &[I64]);
    module.declare_function("js_array_to_sorted_default", I64, &[I64]);
    module.declare_function("js_array_to_sorted_with_comparator", I64, &[I64, I64]);
    module.declare_function("js_array_to_spliced", I64, &[I64, DOUBLE, DOUBLE, PTR, I32]);
    module.declare_function("js_array_with", I64, &[I64, DOUBLE, DOUBLE]);
    module.declare_function(
        "js_array_copy_within",
        I64,
        &[I64, DOUBLE, DOUBLE, I32, DOUBLE],
    );
    module.declare_function(
        "js_array_copy_within_value",
        DOUBLE,
        &[DOUBLE, DOUBLE, DOUBLE, I32, DOUBLE],
    );
    module.declare_function("js_regexp_new", I64, &[I64, I64]);
    // The literal-site form (`Expr::RegExp` lowering). A missing `declare`
    // here is invisible to every HIR-level test and fails only at the
    // in-process LLVM parse with `use of undefined value` — which is exactly
    // how #9859's five segment-view externs were caught, after twelve passing
    // unit tests. `runtime_decls::tests` asserts the name AND the arity: a
    // wrong arity parses and miscompiles.
    module.declare_function("js_regexp_literal", I64, &[I64]);
    // Full ECMAScript RegExp constructor: NaN-boxed pattern + flags in, handles
    // RegExp/undefined/object patterns and ToString-coerced flags.
    module.declare_function("js_regexp_construct", I64, &[DOUBLE, DOUBLE]);
    // Function-call form `RegExp(x)`: identity shortcut (a RegExp arg + undefined
    // flags returns the same object) then falls back to `js_regexp_construct`.
    module.declare_function("js_regexp_construct_call", I64, &[DOUBLE, DOUBLE]);
    // RegExp.escape(str) — #2899. Takes/returns NaN-boxed f64 (string).
    module.declare_function("js_regexp_escape", DOUBLE, &[DOUBLE]);
    module.declare_function("js_get_string_pointer_unified", I64, &[DOUBLE]);
    module.declare_function("js_string_lend_pointer", I64, &[DOUBLE]);
    module.declare_function("js_ffi_arg_ptr", I64, &[DOUBLE]);
    // Strict-equality (`===`) compare for switch case dispatch.
    module.declare_function("js_switch_strict_equals", I32, &[DOUBLE, DOUBLE]);
    module.declare_function("js_value_to_str_ptr_for_ffi", I64, &[DOUBLE]);
    // Tag-checked string demote taking a NaN-boxed value (DOUBLE): the scalar-replaced
    // object-field / array-element stores demote a possibly-unique string source
    // without materializing SSO strings.
    module.declare_function("js_string_addref_if_heap_string", VOID, &[DOUBLE]);
    module.declare_function("js_bigint_from_string", I64, &[PTR, I32]);
    module.declare_function("js_bigint_from_f64", I64, &[DOUBLE]);
    module.declare_function("js_bigint_from_i64", I64, &[I64]);
    module.declare_function("js_bigint_from_u64", I64, &[I64]);
    module.declare_function("js_bigint_from_i128_parts", I64, &[I64, I64]);
    module.declare_function("js_bigint_cmp", I32, &[I64, I64]);
    // Dynamic bigint arithmetic — lowered from `Expr::Binary` when
    // either operand is statically bigint-typed. These unbox, call
    // the raw `js_bigint_<op>`, and re-box with BIGINT_TAG. Also
    // tolerate mixed bigint/int32 operands.
    module.declare_function("js_dynamic_add", DOUBLE, &[DOUBLE, DOUBLE]);
    // `++`/`--` slow path: ToNumeric read (BigInt passthrough, else ToNumber)
    // and a type-preserving step by 1n/1.0. Keeps `let i = 10n; i++` a BigInt.
    module.declare_function("js_to_numeric", DOUBLE, &[DOUBLE]);
    module.declare_function("js_numeric_step", DOUBLE, &[DOUBLE, I32]);
    // Birth check of a closure cell capture (`PERRY_ASSERT_CAPTURE_CELLS`).
    module.declare_function("js_capture_cell_assert", VOID, &[I64]);
    // Scope context objects (`crate::scope_env`, runtime `box/scope.rs`).
    module.declare_function("js_scope_alloc", I64, &[I32, I64]);
    // Refs #486: dispatch path for `+` when neither operand has a static
    // type (string|number|bigint). Per JS spec, string concat takes
    // priority; otherwise BigInt or numeric add. Hono's
    // `Node.buildRegExpStr` does `k + c.buildRegExpStr()` inside a for-of
    // loop where both operands lower as plain f64s with inferred type
    // Any — the static-string-concat fast path doesn't fire and the
    // numeric-fallback path coerced strings to NaN.
    module.declare_function("js_dynamic_string_or_number_add", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_dynamic_sub", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_dynamic_mul", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_dynamic_div", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_dynamic_mod", DOUBLE, &[DOUBLE, DOUBLE]);
    // Dynamic bigint bitwise ops — lowered from `Expr::Binary` when
    // either operand is statically bigint-typed. Unbox, call the raw
    // `js_bigint_<op>`, re-box with BIGINT_TAG. Fall through to i32
    // ToInt32 semantics for the pure-number case (closes #39).
    module.declare_function("js_dynamic_bitand", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_dynamic_bitor", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_dynamic_bitxor", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_dynamic_shl", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_dynamic_shr", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_dynamic_bitnot", DOUBLE, &[DOUBLE]);
    // #2908: `bigint ** bigint` (RangeError on negative exponent) and `>>>`
    // (always TypeError for BigInt operands). Numeric fallback inside.
    module.declare_function("js_dynamic_pow", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_dynamic_ushr", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_instanceof", DOUBLE, &[DOUBLE, I32]);
    // v0.5.749: dynamic instanceof — `value instanceof type` where type
    // is a runtime expression (function arg holding class ref).
    module.declare_function("js_instanceof_dynamic", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_instanceof_noncallable_rhs", DOUBLE, &[]);
    module.declare_function("js_register_class_extends_error", VOID, &[I32]);
    module.declare_function("js_register_class_extends_data_view", VOID, &[I32]);
    module.declare_function("js_register_class_extends_typed_array", VOID, &[I32]);
    module.declare_function("js_register_class_id", VOID, &[I32]);
    // #1021 NestJS: surface Perry class names to V8 so `metatype.name`
    // is non-empty. Codegen emits one call per registered class id at
    // program init, mirroring `js_register_class_id`.
    module.declare_function("js_register_class_name", VOID, &[I32, PTR, I32]);
    // #9413: the class-source sibling of `js_register_function_source`, in the
    // same two spellings (#11501): `_static` borrows the image's rodata and is
    // what a permanent image emits; the copying one is for a `dylib` or an
    // `--unloadable-image` staticlib, whose rodata `dlclose` can unmap (see
    // `CompileOptions::permanent_image`).
    module.declare_function("js_register_class_source_static", VOID, &[I32, PTR, I32]);
    module.declare_function("js_register_class_source", VOID, &[I32, PTR, I32]);
    module.declare_function("js_register_class_length", VOID, &[I32, I32]);
    // Anon-shape class registration so `.constructor` reads on object
    // literals (`{ x: 1 }`) return the global `Object` constructor
    // instead of the synthetic class ref. Refs #968 / date-fns
    // `constructFrom` blocker.
    // Built-in constructor / namespace value-lookup on the globalThis
    // singleton. Used to wire `instance.constructor` and bare
    // `Date`/`Array`/`Object` identifiers to the same closure pointer
    // so `inst.constructor === Date` (date-fns / drizzle / lodash duck
    // checks) holds.
    module.declare_function("js_get_global_this_builtin_value", DOUBLE, &[PTR, I64]);
    module.declare_function("js_promise_static_function_value", DOUBLE, &[PTR, I64]);
    module.declare_function(
        "js_builtin_prototype_method_value",
        DOUBLE,
        &[PTR, I64, PTR, I64],
    );
    // Inline-allocator class registration: emitted once per class
    // with a parent in the entry-block init prelude. The runtime
    // allocators register on every alloc; the inline allocator skips
    // the alloc-site call and relies on this one-time registration.
    module.declare_function("js_register_class_parent", VOID, &[I32, I32]);
    // #7575: specialization -> generic edge for monomorphized generic classes.
    // A SEPARATE edge from the parent one: the parent chain also resolves
    // `super()`, static-method lookup and vtable dispatch, so only `instanceof`
    // may follow this one.
    module.declare_function("js_register_class_generic_origin", VOID, &[I32, I32]);
    // Issue #711: dynamic parent registration for `class X extends fn(...)`
    // shapes. Codegen emits at the class-declaration source position in
    // module.init (lower.rs); the runtime helper extracts the parent
    // class_id from the value (ClassRef payload or ObjectHeader.class_id)
    // and wires the (child, parent) edge into CLASS_REGISTRY.
    module.declare_function("js_register_class_parent_dynamic", VOID, &[I32, DOUBLE]);
    // R-HERITAGE-UNBORN: (class id, global name bytes, length) -> 1 when the
    // definition needed no read of the global (no realm global yet).
    module.declare_function("js_class_heritage_unborn_global", I32, &[I32, PTR, I32]);
    // Read back the parent VALUE stashed by `js_register_class_parent_dynamic`
    // at decl time, so `super()` resolves the parent from the module-init scope
    // instead of re-evaluating its extends expression in the constructor scope.
    module.declare_function("js_get_dynamic_parent_value", DOUBLE, &[I32]);
    module.declare_function("js_class_super_parent", DOUBLE, &[I32]);
    module.declare_function(
        "js_class_super_construct_apply",
        DOUBLE,
        &[DOUBLE, DOUBLE, DOUBLE],
    );
    // Decl-site snapshot of a function-nested class's captured locals —
    // consumed by the dynamic-construction replay (`new mod.C()`).
    module.declare_function("js_class_register_capture_values", VOID, &[I32, PTR, I64]);
    module.declare_function(
        "js_class_object_refresh_capture_values",
        VOID,
        &[DOUBLE, I64, DOUBLE],
    );
    // #6052: TDZ-suppression window around the snapshot's capture loads — a
    // refresh emitted between two `let`/`const` initializers (the #6037
    // refresh-after-each-assignment strategy) legally reads a sibling capture
    // still in its dead zone; it must snapshot `undefined`, not throw.
    module.declare_function("js_tdz_suppress_begin", VOID, &[]);
    module.declare_function("js_tdz_suppress_end", VOID, &[]);
    // Static-method prologue read of one decl-site capture snapshot slot.
    module.declare_function("js_class_capture_value", DOUBLE, &[I32, I32]);
    // Guarded class capture environments (`perry-runtime` object/class_env).
    module.declare_function("js_class_env_register_state", VOID, &[I32, PTR]);
    module.declare_function("js_class_env_register_slot", VOID, &[I32, I32, PTR]);
    module.declare_function("js_class_env_evaluate", VOID, &[I32, DOUBLE, DOUBLE]);
    module.declare_function("js_class_env_refresh", VOID, &[I32, DOUBLE, DOUBLE]);
    module.declare_function("js_class_env_get", DOUBLE, &[DOUBLE, I32, I32]);
    module.declare_function("js_class_env_set", VOID, &[DOUBLE, I32, I32, DOUBLE]);
    module.declare_function("js_class_env_stamp", DOUBLE, &[DOUBLE, I32, DOUBLE]);
    module.declare_function("js_class_env_current", DOUBLE, &[DOUBLE, I32]);
    module.declare_function("js_class_direct_method_owner", DOUBLE, &[DOUBLE, I32]);
    module.declare_function(
        "js_class_capture_value_for_receiver",
        DOUBLE,
        &[DOUBLE, I32, I32],
    );
    // #5437: snapshot slot read with a `new`-site appended cap-arg fallback
    // (used when no decl-site snapshot was registered for the class).
    module.declare_function("js_class_capture_value_or", DOUBLE, &[I32, I32, DOUBLE]);
    // #5437 (param-first): the live `new`-site cap param wins when present; the
    // decl-site snapshot is consulted only when the param is `undefined` (the
    // cross-module construct path). Used by the synthesized ctor capture rebind.
    module.declare_function(
        "js_param_or_class_capture_value",
        DOUBLE,
        &[DOUBLE, I32, I32],
    );
    module.declare_function(
        "js_class_method_entry_enter_captures",
        I64,
        &[I32, I64, I64, I32],
    );
    module.declare_function("js_borrowed_method_reads", I32, &[I32, DOUBLE]);
    module.declare_function("js_borrowed_method_capture", DOUBLE, &[I32, I32]);
    // `super(...spread)` — dynamic-arity ancestor ctor invocation on `this`.
    module.declare_function("js_super_construct_apply", DOUBLE, &[I32, DOUBLE, DOUBLE]);
    // `super.method(...)` on a class with a runtime-registered (dynamic) parent
    // — resolve the method from the registered parent chain and call on `this`.
    module.declare_function(
        "js_super_method_call_dynamic",
        DOUBLE,
        &[I32, PTR, I64, DOUBLE, PTR, I64],
    );
    // `super.method(...spread)` — flatten the (codegen-built) args array into a
    // flat f64 buffer and forward to `js_super_method_call_dynamic`.
    module.declare_function(
        "js_super_method_call_dynamic_apply",
        DOUBLE,
        &[I32, PTR, I64, DOUBLE, DOUBLE],
    );
    module.declare_function(
        "js_super_method_call_key",
        DOUBLE,
        &[I32, DOUBLE, DOUBLE, PTR, I64],
    );
    module.declare_function(
        "js_super_method_call_key_apply",
        DOUBLE,
        &[I32, DOUBLE, DOUBLE, DOUBLE],
    );
    // Retain the legacy registration ABI. New assignments use ordinary
    // PutValue and synchronize function metadata only from the stored value.
    module.declare_function("js_set_function_prototype", I32, &[DOUBLE, DOUBLE]);
    module.declare_function("js_set_prototype_property", DOUBLE, &[DOUBLE, DOUBLE, I32]);
    // Legacy HIR prototype-store ABI adapters; ordinary property storage.
    module.declare_function(
        "js_register_prototype_method",
        VOID,
        &[I32, PTR, I64, DOUBLE],
    );
    // Store on the function's actual prototype and return its synthetic id.
    module.declare_function(
        "js_register_function_prototype_method",
        I32,
        &[DOUBLE, PTR, I64, DOUBLE],
    );
    // Issue #838 followup (b): construct an instance from a function
    // value via the synthetic-class-id path. Allocates an object
    // stamped with the same synthetic id the
    // `js_register_function_prototype_method` site used, then
    // invokes the constructor with IMPLICIT_THIS bound to the new
    // instance. Returns the NaN-boxed new instance pointer.
    module.declare_function("js_new_function_construct", DOUBLE, &[DOUBLE, PTR, I64]);
    module.declare_function(
        "js_new_function_construct_site",
        DOUBLE,
        &[DOUBLE, PTR, I64, PTR],
    );
    module.declare_function(
        "js_new_function_construct_site_text",
        DOUBLE,
        &[DOUBLE, PTR, I64, PTR, PTR],
    );
    module.declare_function(
        "js_class_value_super_construct_site",
        DOUBLE,
        &[DOUBLE, DOUBLE, PTR, I64, PTR],
    );
    module.declare_function("js_function_ctor_from_strings", DOUBLE, &[PTR, I64]);
    module.declare_function("js_eval_in_scope", DOUBLE, &[DOUBLE; 6]);
    module.declare_function("js_text_mark", DOUBLE, &[DOUBLE; 2]);
    module.declare_function("js_text_rule_install", VOID, &[PTR, I64]);
    // `new <callee>(...spread)` — codegen folds every argument (regular +
    // spread-expanded) into one JS array and hands it here; the runtime
    // materialises a flat buffer and forwards to `js_new_function_construct`.
    module.declare_function("js_new_function_construct_apply", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function(
        "js_new_function_construct_apply_text",
        DOUBLE,
        &[DOUBLE, DOUBLE, PTR],
    );
    // `new <primitive-literal>` → `TypeError: … is not a constructor`. Emitted
    // for primitive-literal callees (most importantly `f64` number literals,
    // which the runtime construct path cannot tag-distinguish from pointers).
    module.declare_function("js_throw_not_a_constructor", DOUBLE, &[PTR]);
    module.declare_function("js_new_target_value", DOUBLE, &[]);
    // Ordinary Get of a property on the function's current prototype.
    module.declare_function(
        "js_get_function_prototype_method",
        DOUBLE,
        &[DOUBLE, PTR, I64],
    );
    module.declare_function("js_function_prototype_value_for_read", DOUBLE, &[DOUBLE]);
    module.declare_function("js_typeerror_new", I64, &[I64]);
    module.declare_function("js_rangeerror_new", I64, &[I64]);
    module.declare_function("js_syntaxerror_new", I64, &[I64]);
    module.declare_function("js_referenceerror_new", I64, &[I64]);
    module.declare_function("js_throw_symbol_constructor_type_error", DOUBLE, &[]);
    module.declare_function("js_throw_bigint_constructor_type_error", DOUBLE, &[]);
    module.declare_function("js_throw_strict_eval_arguments_syntax_error", DOUBLE, &[]);
    module.declare_function("js_throw_eval_syntax_error", DOUBLE, &[DOUBLE]);
    module.declare_function(
        "js_throw_restricted_function_property_assignment",
        DOUBLE,
        &[],
    );
    module.declare_function("js_throw_math_constructor_type_error", DOUBLE, &[]);
    module.declare_function("js_throw_json_constructor_type_error", DOUBLE, &[]);
    module.declare_function("js_webcrypto_illegal_constructor", DOUBLE, &[]);
    module.declare_function("js_throw_type_error_const_assignment", DOUBLE, &[DOUBLE]);
    module.declare_function(
        "js_throw_reference_error_unresolvable_assignment",
        DOUBLE,
        &[DOUBLE],
    );
    module.declare_function("js_throw_reference_error_unresolved_get", DOUBLE, &[]);
    // #11826: module-level TDZ checks (`expr/tdz_module_check.rs`).
    module.declare_function("js_throw_reference_error_tdz", DOUBLE, &[DOUBLE]);
    // with-statement implicit-global sentinel (HOLE) helpers.
    module.declare_function("js_with_env_set", DOUBLE, &[DOUBLE, DOUBLE, DOUBLE, DOUBLE]);
    // Iterator-protocol result validation (for-of lazy loop).
    module.declare_function("js_iterator_result_validate", DOUBLE, &[DOUBLE]);
    module.declare_function("js_for_of_next", DOUBLE, &[DOUBLE]);
    // #9843: Intl.Segmenter view mode. The segment-view tier emits calls to
    // these when it fires; without a `declare` the module references an
    // undefined value and the in-process LLVM parse rejects the whole module
    // ("use of undefined value '@js_segments_view_next'"). Signatures are
    // taken from `perry-runtime/src/intl/segments_view.rs` (#9870) — note that
    // `regexp_test` is (cursor, regex), cursor first.
    module.declare_function("js_segments_view_open", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_segments_view_next", DOUBLE, &[DOUBLE]);
    module.declare_function("js_segments_view_code_point_at", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_segments_view_segment", DOUBLE, &[DOUBLE]);
    module.declare_function("js_segments_view_regexp_test", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_global_get_or_throw_unresolved", DOUBLE, &[DOUBLE]);
    // Ambient `require` for compiled external / compilePackages modules (#5373):
    // bind a bare `require` to a createRequire-backed closure instead of throwing
    // ReferenceError. Takes no base; returns the require closure value.
    // #5389 Tier 2: synchronous ambient require(spec) resolution — the codegen
    // fallthrough when a computed require() didn't const-fold to a compiled target.
    module.declare_function("js_module_ambient_require_apply", DOUBLE, &[DOUBLE]);
    // #6660: dynamic-`import(spec)` unresolved / no-match fallback — builtins
    // resolve by string (promise-wrapped), everything else rejects with an
    // `ERR_MODULE_NOT_FOUND` Error (never literal `undefined`). The deferred
    // variant carries the #5230 compile-time deferral message for unknown
    // modules.
    module.declare_function(
        "js_module_dynamic_import_fallback",
        DOUBLE,
        &[DOUBLE, DOUBLE],
    );
    // R3: the no-match arm of a literal `import()` resolved to a compiled
    // module, in a program that cannot register loader hooks: rejects with
    // `ERR_MODULE_NOT_FOUND`, names no builtin.
    module.declare_function("js_module_dynamic_import_not_found", DOUBLE, &[DOUBLE]);
    // The match arm of a resolved `import()` without top-level await: the
    // target's `__init` and namespace global, as addresses.
    module.declare_function("js_module_dynamic_import_evaluate", DOUBLE, &[I64, I64]);
    // #13488: a resolved `import()` site validates its options first; `0`
    // or the rejected promise the call evaluates to.
    module.declare_function("js_module_dynamic_import_check_options", I64, &[DOUBLE]);
    // Whether a run-time specifier is the path, or the `file:` URL, of a
    // compiled file.
    module.declare_function(
        "js_module_dynamic_import_names_file",
        I32,
        &[DOUBLE, DOUBLE],
    );
    module.declare_function(
        "js_module_dynamic_import_deferred",
        DOUBLE,
        &[DOUBLE, DOUBLE, DOUBLE],
    );
    // #6644: `module.createRequire(...)` devirt entry — arms the nm/submod
    // install-all hooks before delegating (see js_process_get_builtin_module_devirt).
    module.declare_function("js_module_create_require_devirt", DOUBLE, &[DOUBLE]);
    // `--source-root-target @entry`: a baked path literal with the install
    // root put in (perry-runtime install_root.rs).
    module.declare_function("js_install_path_literal", DOUBLE, &[DOUBLE]);
    // Non-throwing global read for `typeof <unresolved>` + global read-modify-
    // write for `i++`/`i--` on a sloppy implicit global (#3575).
    module.declare_function("js_global_get_optional", DOUBLE, &[DOUBLE]);
    module.declare_function("js_global_update", DOUBLE, &[DOUBLE, DOUBLE, DOUBLE]);
    // #5989: strict-mode `Date = wrapped` — write an EXISTING global
    // property, throw the spec ReferenceError only when absent.
    module.declare_function(
        "js_global_assign_existing_or_throw",
        DOUBLE,
        &[DOUBLE, DOUBLE],
    );
    module.declare_function("js_throw_reference_error_this_before_super", DOUBLE, &[]);
    module.declare_function("js_throw_reference_error_super_called_twice", DOUBLE, &[]);
    module.declare_function("js_throw_reference_error_super_delete", DOUBLE, &[]);
    module.declare_function(
        "js_throw_reference_error_unresolved_assignment",
        DOUBLE,
        &[],
    );
    module.declare_function("js_evalerror_new", I64, &[I64]);
    module.declare_function("js_urierror_new", I64, &[I64]);
    // WeakMap / WeakSet / WeakRef / FinalizationRegistry — called
    // via ExternFuncRef from the HIR lowering (which synthesizes
    // `Call(ExternFuncRef("js_weakmap_set"), [...])`). The f64/f64
    // ABI matches both the runtime signature and the codegen's
    // generic extern-call path at lower_call.rs:149.
    module.declare_function("js_weakmap_new", I64, &[]);
    module.declare_function("js_weakset_new", I64, &[]);
    module.declare_function("js_weakmap_init_iterable", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_weakset_init_iterable", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_weakmap_set", DOUBLE, &[DOUBLE, DOUBLE, DOUBLE]);
    module.declare_function("js_weakmap_get", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_weakmap_has", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_weakmap_delete", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_weakset_add", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_weakset_has", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_weakset_delete", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_weak_throw_primitive", DOUBLE, &[]);
    // Buffer.from(str, encoding) runtime helpers.
    module.declare_function("js_buffer_from_string", I64, &[I64, I32]);
    module.declare_function("js_encoding_tag_from_value", I32, &[DOUBLE]);
    // Universal `.toString(encoding)` dispatch — branches on
    // is_registered_buffer at runtime, falls back to js_jsvalue_to_string.
    module.declare_function("js_value_to_string_with_encoding", I64, &[DOUBLE, I32]);
    module.declare_function("js_builtin_to_string_arg", DOUBLE, &[DOUBLE, DOUBLE]);
    // Buffer-encoding OR number/bigint-radix dispatch (#2864): the string arg
    // is ambiguous, so pass both the pre-parsed encoding tag and the raw arg.
    module.declare_function(
        "js_value_to_string_with_encoding_or_radix",
        DOUBLE,
        &[DOUBLE, I32, DOUBLE],
    );
    module.declare_function("js_fs_unlink_sync", I32, &[DOUBLE]);
    module.declare_function("js_object_values", I64, &[I64]);
    module.declare_function("js_object_values_value", I64, &[DOUBLE]);
    module.declare_function("js_object_entries", I64, &[I64]);
    module.declare_function("js_object_entries_value", I64, &[DOUBLE]);
    // path.win32 sub-namespace (issue #1162)
    module.declare_function("js_path_win32_dirname", I64, &[I64]);
    module.declare_function("js_path_win32_basename", I64, &[I64]);
    module.declare_function("js_path_win32_basename_ext", I64, &[I64, I64]);
    module.declare_function("js_path_win32_extname", I64, &[I64]);
    module.declare_function("js_path_win32_is_absolute", I32, &[I64]);
    module.declare_function("js_path_win32_normalize", I64, &[I64]);
    module.declare_function("js_path_win32_parse", I64, &[I64]);
    module.declare_function("js_path_win32_format", I64, &[DOUBLE]);
    module.declare_function("js_path_win32_relative", I64, &[I64, I64]);
    module.declare_function("js_path_win32_relative_checked", I64, &[DOUBLE, DOUBLE]);
    module.declare_function("js_path_win32_to_namespaced_path_value", DOUBLE, &[DOUBLE]);
    module.declare_function("js_path_win32_matches_glob", I32, &[I64, I64]);
    module.declare_function("js_path_dirname", I64, &[I64]);
    module.declare_function("js_path_relative", I64, &[I64, I64]);
    module.declare_function("js_path_relative_checked", I64, &[DOUBLE, DOUBLE]);
    module.declare_function("js_path_to_namespaced_path", I64, &[I64]);
    module.declare_function("js_path_to_namespaced_path_value", DOUBLE, &[DOUBLE]);
    module.declare_function("js_path_matches_glob", I32, &[I64, I64]);
    // #7621 — SSO-safe operand entries. `js_path_arg_header` replaces the
    // `unbox_to_i64` mask on every single-operand arm; the `_value` pair
    // entries unbox BOTH operands inside the runtime so the first one can be
    // rooted across the second's materialisation. See
    // perry-runtime/src/path/value_args.rs.
    module.declare_function("js_path_arg_header", I64, &[DOUBLE]);
    module.declare_function("js_path_join_values", I64, &[PTR, I32]);
    module.declare_function("js_path_win32_join_values", I64, &[PTR, I32]);
    module.declare_function("js_path_resolve_values", I64, &[PTR, I32]);
    module.declare_function("js_path_win32_resolve_values", I64, &[PTR, I32]);
    module.declare_function("js_path_basename_ext_value", I64, &[DOUBLE, DOUBLE]);
    module.declare_function("js_path_win32_basename_ext_value", I64, &[DOUBLE, DOUBLE]);
    module.declare_function("js_path_matches_glob_value", I32, &[DOUBLE, DOUBLE]);
    module.declare_function("js_path_win32_matches_glob_value", I32, &[DOUBLE, DOUBLE]);
    module.declare_function("js_object_from_entries", DOUBLE, &[DOUBLE]);
    module.declare_function("js_string_match_all_js", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_string_match_all_value", DOUBLE, &[I64, DOUBLE]);
    module.declare_function("llvm.log.f64", DOUBLE, &[DOUBLE]);
    module.declare_function("llvm.log2.f64", DOUBLE, &[DOUBLE]);
    module.declare_function("llvm.log10.f64", DOUBLE, &[DOUBLE]);
    module.declare_function("llvm.sin.f64", DOUBLE, &[DOUBLE]);
    module.declare_function("llvm.cos.f64", DOUBLE, &[DOUBLE]);
    module.declare_function("js_path_basename", I64, &[I64]);
    module.declare_function("js_path_basename_ext", I64, &[I64, I64]);
    module.declare_function("js_path_extname", I64, &[I64]);
    module.declare_function("js_path_sep_get", I64, &[]);
    module.declare_function("js_path_delimiter_get", I64, &[]);
    module.declare_function("js_path_parse", I64, &[I64]);
    // JSON.parse returns JSValue (u64) via integer register on ARM64,
    // not f64. Use I64 return + bitcast to avoid ABI mismatch crash.
    module.declare_function("js_json_parse", I64, &[I64]);
    // #4578: ToString(text) for JSON.parse — heap *StringHeader, throws on Symbol.
    module.declare_function("js_json_text_to_string", I64, &[DOUBLE]);
    // #2900: JSON.rawJSON(text) / JSON.isRawJSON(value). Both take and return
    // a NaN-boxed f64 (the wrapper object pointer / a boolean).
    module.declare_function("js_json_raw_json", DOUBLE, &[DOUBLE]);
    module.declare_function("js_json_is_raw_json", DOUBLE, &[DOUBLE]);
    // JSON.parse(text) shim that returns `null` for a null `text_ptr`
    // instead of throwing. Used by NR_OBJ_FROM_JSON_STR dispatch rows
    // (e.g. `jwt.verify` on bad signature) — see issue #927.
    module.declare_function("js_json_parse_or_null", I64, &[I64]);
    // JSON.parse<T[]> schema-directed parse: same return semantics.
    // Args: text_ptr (i64), packed_keys (i64), packed_keys_len (i32),
    // field_count (i32).
    module.declare_function("js_json_parse_typed_array", I64, &[I64, I64, I32, I32]);
    // Date string formatters
    module.declare_function("js_date_to_date_string", I64, &[DOUBLE]);
    module.declare_function("js_date_to_time_string", I64, &[DOUBLE]);
    module.declare_function("js_date_to_utc_string", I64, &[DOUBLE]);
    module.declare_function("js_date_to_locale_date_string", I64, &[DOUBLE]);
    module.declare_function("js_date_to_locale_time_string", I64, &[DOUBLE]);
    module.declare_function("js_date_to_json", I64, &[DOUBLE]);
    declare_phase_b_strings_part2(module);
    declare_phase_b_arrays(module);
}
