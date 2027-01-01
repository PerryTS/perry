//! Phase B array operations (extracted from runtime_decls.rs).

use super::*;

/// Phase B array operations (number-typed arrays for the first slice).
///
/// All arrays are stored as raw i64 pointers at the runtime level. The
/// codegen NaN-boxes them with `POINTER_TAG` for storage in locals/params,
/// and unboxes back to raw i64 (`bitcast` + `and POINTER_MASK`) before
/// passing to runtime functions.
///
/// - `js_array_alloc(u32) -> *mut ArrayHeader` — allocate with capacity
/// - `js_array_push_f64(arr, value) -> arr*` — push element, may realloc
///   and return a NEW pointer that the caller must use going forward
/// - `js_array_get_f64(arr, index) -> f64` — read typed-number element
/// - `js_array_length(arr) -> u32` — length (u32, uitofp'd to double for
///   our number ABI)
pub fn declare_phase_b_arrays(module: &mut LlModule) {
    module.declare_function("js_array_alloc", I64, &[I32]);
    module.declare_function("perry_array_attach_layout", DOUBLE, &[DOUBLE, PTR]);
    module.declare_function("perry_array_element_kind", I32, &[I64]);
    // Tagged-template `.raw` side-table helpers (per ECMA-262 §13.2.8.3
    // TaggedTemplate Evaluation step 5: `template[Symbol.raw]` returns
    // an array of raw strings).
    module.declare_function("js_tagged_template_get_or_init", I64, &[PTR, I64, I64]);
    module.declare_function("js_template_raw", I64, &[I64]);
    // Convenience alias for `js_array_alloc(0)`; emitted by lower_call's
    // `new Array()` no-arg branch. Issue #432: clang rejected
    // Effect 3.21.2's `internal/fiberRuntime.ts` IR with
    // "use of undefined value '@js_array_create'" because this
    // declaration was missing — the call site at
    // `lower_call/builtin.rs:217` referenced an undeclared symbol.
    module.declare_function("js_array_create", I64, &[]);
    module.declare_function("js_array_constructor_single", I64, &[DOUBLE]);
    // Exact-sized literal allocator — one call + N direct stores replaces
    // alloc + N×push_f64. See `js_array_alloc_literal` in perry-runtime/src/array.rs.
    module.declare_function("js_array_alloc_literal", I64, &[I32]);
    // #5391: build an array literal from a stack buffer of N values in one call
    // (outlines the inline alloc + per-element store/note/barrier). (values_ptr, n).
    module.declare_function("js_array_from_values", I64, &[PTR, I32]);
    // Fill a fresh `js_array_alloc(n)` array with n staged values in one
    // non-allocating call: (array, values_ptr, n) -> array.
    module.declare_function("js_array_fill_values", I64, &[I64, PTR, I32]);
    // #8583 follow-up: materialize a large, fully-constant nested array literal
    // from a static rodata descriptor blob in ONE call — (descriptor_ptr,
    // blob_len). Returns the nanboxed JS value (a fresh, mutable array).
    module.declare_function("js_value_from_const_descriptor", DOUBLE, &[PTR, I32]);
    module.declare_function(
        "js_value_from_literal_descriptor",
        DOUBLE,
        &[PTR, I32, PTR, I32],
    );
    // A literal descriptor whose tree holds fresh closures: their birth
    // records and the caller's capture source words (`closure_births`).
    module.declare_function(
        "js_value_from_literal_descriptor_closures",
        DOUBLE,
        &[PTR, I32, PTR, I32, PTR, I32, PTR, I32, PTR, I32],
    );
    // A fresh enum object: its layout image, and its stores for the replay.
    module.declare_function(
        "js_enum_from_literal_descriptor",
        DOUBLE,
        &[PTR, I32, PTR, I32, PTR, I32, I32],
    );
    module.declare_function("js_array_push_f64", I64, &[I64, DOUBLE]);
    module.declare_function("js_console_args_alloc", I64, &[I32]);
    module.declare_function("js_console_args_push", VOID, &[I64, DOUBLE]);
    module.declare_function(
        "js_array_append_set",
        DOUBLE,
        &[DOUBLE, DOUBLE, DOUBLE, I32, DOUBLE],
    );
    module.declare_function("js_array_push_u31_with_length", I64, &[I64, I32, PTR]);
    module.declare_function("js_array_grow_for_push", I64, &[I64]);
    module.declare_function("js_array_push_f64_spec", I64, &[I64, DOUBLE]);
    // #11021: the ArrayPush slow arms' push. Returns the new head with `*own = 0`,
    // or an own `push` method's result bits with `*own = 1`.
    module.declare_function("js_array_push_f64_spec_or_own", I64, &[I64, DOUBLE, PTR]);
    // The same entry with the real `Get` for a receiver that is no Array.
    module.declare_function("js_array_push_f64_spec_or_method", I64, &[I64, DOUBLE, PTR]);
    module.declare_function("llvm.expect.i1", I1, &[I1, I1]);
    module.declare_function("llvm.experimental.noalias.scope.decl", VOID, &["metadata"]);
    module.declare_function("js_array_push_guard", VOID, &[I64, I32]);
    // A field push that grew its Array: the head back into the field, and the
    // reads that find the field's object, neither running program code.
    module.declare_function("js_array_field_head_store", VOID, &[DOUBLE, DOUBLE, DOUBLE]);
    module.declare_function("js_own_data_or_undefined", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_array_push_hole", I64, &[I64]);
    module.declare_function("js_array_numeric_push_f64_unboxed", I64, &[I64, DOUBLE]);
    module.declare_function("js_array_get_f64", DOUBLE, &[I64, I32]);
    // The indexed inline cache's lazy tier: `lazy_get`'s two non-allocating
    // branches, reached once the receiver's GC header proves a live
    // GC_TYPE_LAZY_ARRAY. Returns the element, or TAG_HOLE when the read needs
    // the rooted accessor and the cache must take its ordinary miss call.
    module.declare_function("js_lazy_array_index_probe", DOUBLE, &[I64, I64]);
    // repsel #7480 / #5093: the element-shape versioned loop's preheader
    // guard. Establishes-or-confirms the per-array homogeneous element-shape
    // invariant and returns the proven class id (0 = no proof). O(n) on the
    // first visit, O(1) after — see `array/element_shape.rs`.
    module.declare_function("js_array_ensure_element_shape", I32, &[I64]);
    // #10123: the shape-keyed sibling — establish-or-confirm for a class-0
    // (plain-object) element array, returning the exact ordinary ShapeId every
    // element carries, or 0.
    module.declare_function("js_array_ensure_element_shape_ordinary", I32, &[I64]);
    module.declare_function("js_array_get_index_or_string", DOUBLE, &[I64, DOUBLE]);
    // I32 at rest (PR B, `expr::rest_elems`): the birth encoding and the
    // cold arms of an at-rest element site (`perry-runtime` `layout_slot`).
    module.declare_function("js_array_rest_encode", DOUBLE, &[DOUBLE]);
    module.declare_function("js_array_rest_get", DOUBLE, &[DOUBLE, DOUBLE]);
    // The birth of an at-rest Array that reserves a capacity (may collect).
    module.declare_function("js_array_rest_reserve", DOUBLE, &[DOUBLE, I32]);
    // A fill push of an at-rest push-filled birth: the handle, the value,
    // the final length; returns the head (may collect on the first append).
    module.declare_function("js_array_rest_push", I64, &[I64, DOUBLE, I32]);
    // The fill birth (`expr::fill_birth`): `new Array(k).fill(v)` in one
    // pass: length, reserved capacity (0: none), the value, I32 words or not.
    module.declare_function("js_array_fill_birth", I64, &[I32, I32, DOUBLE, I32]);
    module.declare_function("js_array_rest_set", VOID, &[DOUBLE, DOUBLE, DOUBLE]);
    // I32 at rest, PR C: the complete field read/store through the layout
    // accessor, and the lanes of a class born keyless (`expr::rest_fields`).
    module.declare_function("js_object_rest_get", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_object_rest_set", DOUBLE, &[DOUBLE, DOUBLE, DOUBLE, I32]);
    module.declare_function("js_object_rest_lanes", DOUBLE, &[DOUBLE, I32]);
    module.declare_function(
        "perry_array_read_cold_shared",
        DOUBLE,
        &[DOUBLE, DOUBLE, I64],
    );
    module.declare_function("js_array_numeric_get_f64_unboxed", DOUBLE, &[I64, I32]);
    module.declare_function("js_array_set_f64", VOID, &[I64, I32, DOUBLE]);
    module.declare_function("js_array_numeric_set_f64_unboxed", I32, &[I64, I32, DOUBLE]);
    // Extending variant: returns a possibly-realloc'd pointer that the
    // caller must write back to the local slot.
    module.declare_function("js_array_set_f64_extend", I64, &[I64, I32, DOUBLE]);
    module.declare_function("js_array_set_f64_extend_strict", I64, &[I64, I32, DOUBLE]);
    module.declare_function("js_array_fill_f64_const_extend", I64, &[I64, I32, DOUBLE]);
    module.declare_function("js_array_fill_f64_iota_extend", I64, &[I64, I32]);
    module.declare_function("js_array_fill_f64_const_len_extend", I64, &[I64, DOUBLE]);
    module.declare_function("js_array_fill_f64_iota_len_extend", I64, &[I64]);
    module.declare_function(
        "js_array_numeric_range_add",
        I64,
        &[DOUBLE, DOUBLE, DOUBLE, DOUBLE],
    );
    module.declare_function(
        "js_array_numeric_range_add_len",
        I64,
        &[DOUBLE, DOUBLE, DOUBLE],
    );
    module.declare_function(
        "js_array_fill_range_strided_tagged",
        I64,
        &[DOUBLE, DOUBLE, DOUBLE, DOUBLE, I64],
    );
    module.declare_function("js_array_set_string_key", I64, &[I64, I64, DOUBLE]);
    module.declare_function("js_array_set_index_or_string", I64, &[I64, DOUBLE, DOUBLE]);
    module.declare_function("js_array_mark_arguments_object", I64, &[I64]);
    module.declare_function("js_array_mark_numeric_f64_layout", I32, &[I64]);
    module.declare_function("js_array_is_numeric_f64_layout", I32, &[I64]);
    module.declare_function("js_array_clear_numeric_layout", VOID, &[I64]);
    module.declare_function("js_array_numeric_value_to_raw_f64", DOUBLE, &[DOUBLE]);
    // Repsel 4a.2 (#6904): cold-arm self-heal — follows the growth/GC
    // forwarding chain of a POINTER-tagged array head and returns the
    // re-boxed live head (identity for everything else).
    module.declare_function("js_array_refresh_local_head", DOUBLE, &[DOUBLE]);
    module.declare_function("js_array_note_numeric_write", VOID, &[I64, I64]);
    // The F64-kind cold arm of an element store, whole: the note, then the
    // value the store writes (`index_set_guarded::emit_array_store_kind_value`).
    module.declare_function("js_array_note_numeric_write_value", DOUBLE, &[I64, DOUBLE]);
    // #7469: at-allocation all-pointer element-layout declaration for a
    // proven `[]` + push-loop array. Emitted once per allocation site; the
    // per-push layout note it retires is re-armed by the header test in
    // `expr/array_push.rs` whenever the declaration is not (or no longer) live.
    module.declare_function("js_array_declare_all_pointer_elements", VOID, &[I64]);
    module.declare_function("js_array_length", I32, &[I64]);
    // #11522: GC-leaf plain-array fast lane of `js_array_length`; `-1` on a
    // miss. See `expr::array_length`.
    module.declare_function("js_array_length_leaf", I64, &[I64]);
    // Array.isArray runtime dispatch for values with indeterminate
    // static type (e.g. JSON.parse results, closure captures, any/
    // unknown-typed locals). Returns NaN-boxed boolean.
    module.declare_function("js_array_is_array", DOUBLE, &[DOUBLE]);
    // Issue #73: safe `.length` dispatch by runtime type. Fallback
    // for the inline PropertyGet length path when the GC-type check
    // can't prove the receiver is an Array/String.
    module.declare_function("js_value_length_f64", DOUBLE, &[DOUBLE]);
    // #7853: property-semantic sibling used when a static Array/String/Named
    // claim fails its runtime layout guard. Unlike the numeric helper above,
    // it preserves `undefined` and non-numeric property values and throws for
    // nullish receivers.
    module.declare_function("js_value_length_property_f64", DOUBLE, &[DOUBLE]);
    module.declare_function("js_value_length_property_key_f64", DOUBLE, &[DOUBLE, I64]);

    // Shadow stack for precise root tracking (gen-GC Phase A).
    // Declared now so codegen can
    // reference them; emission at function entry/exit + safepoints
    // is the next milestone.
    //   js_shadow_frame_push(slot_count: u32) -> u64 (frame handle)
    //   js_shadow_frame_pop(frame_handle: u64)
    //   js_shadow_slot_set(idx: u32, value: u64)
    //   js_shadow_slot_bind(idx: u32, value_slot: *mut u64)
    //   js_shadow_frame_enter(slot_count: u32) -> *mut ShadowStackState
    //
    // `js_shadow_frame_enter` is `js_shadow_frame_push` returning the address
    // of this thread's shadow state rather than the frame handle, so the
    // inline slot stores (#7088) get a base pointer without a second
    // thread-local lookup per activation. It is the entry point shadow-frame
    // emission actually uses; `js_shadow_frame_push` stays declared (and
    // exported) for stale cached objects and out-of-tree callers.
    module.declare_function_with_ret_attrs("js_shadow_frame_enter", PTR, &[I32], "nonnull");
    module.declare_function("js_shadow_frame_push", I64, &[I32]);
    module.declare_function("js_shadow_frame_pop", VOID, &[I64]);
    // A landing pad of a function with a shadow frame makes that frame the
    // top frame again (`LlFunction` emits it after `js_eh_pad_enter`).
    module.declare_function("js_shadow_frame_restore_to", VOID, &[I64]);
    module.declare_function("js_shadow_slot_set", VOID, &[I32, I64]);
    module.declare_function("js_shadow_slot_bind", VOID, &[I32, PTR]);
    module.declare_function("js_gc_write_barriers_emitted", VOID, &[I32]);
    module.declare_function("js_gc_write_barriers_omitted", VOID, &[]);
    // #6951: precise roots for expression temporaries the shadow stack has no
    // slot for — the argument accumulator of a variadic call, an operand
    // waiting for its sibling. Push before the collection point, read back
    // after (an evacuating cycle rewrites the slot, so the pre-collection SSA
    // register is stale), truncate when the region ends.
    //   js_gc_temp_root_push(value: u64) -> u32 (slot index)
    //   js_gc_temp_root_get(idx: u32) -> u64
    //   js_gc_temp_root_set(idx: u32, value: u64)
    //   js_gc_temp_root_truncate(base: u32)
    //   js_array_push_f64_temp_rooted(idx: u32, value: f64)
    module.declare_function("js_gc_temp_root_push", I32, &[I64]);
    module.declare_function("js_gc_temp_root_get", I64, &[I32]);
    module.declare_function("js_gc_temp_root_set", VOID, &[I32, I64]);
    module.declare_function("js_gc_temp_root_truncate", VOID, &[I32]);
    module.declare_function("js_array_push_f64_temp_rooted", VOID, &[I32, DOUBLE]);
    // Phase 2 of the moving-GC project: emitted at loop back-edges (only when
    // compiled with the moving-safepoint opt-in) so a deferred nursery
    // collection can run at a precise-root safepoint. No-op at runtime unless
    // moving mode is on and a collection is pending.
    //
    // Only where due work waits for a poll (shadow stacks, wasm). A target that
    // collects at any allocation has none: neither name exists in its modules, so an emitter that reached
    // one would fail the compile.
    let polled = !crate::codegen::helpers::any_allocation_collects();
    if polled {
        module.declare_function("js_gc_loop_safepoint", VOID, &[]);
    }
    // The poll's arming word (`perry-runtime/src/gc/poll_arm.rs`). Non-zero
    // means `js_gc_loop_safepoint` has something to consider; zero is a proof
    // it would return immediately, so `emit_gc_loop_safepoint` loads this and
    // branches around the call. Process-global on purpose: a thread-local would
    // cost a `_tlv_get_addr` CALL per back-edge on Darwin, which is the
    // regression this replaces.
    if polled {
        module.add_external_global("PERRY_GC_POLL_ARMED", I32);
    }

    // Write barrier for the generational GC (Phase C per the
    // gen-GC plan). Called by codegen-emitted heap-store sites
    // when sub-phase C2 wires the emission. Records old→young
    // pointer stores in the per-thread remembered set so minor
    // GC can scan precise roots + RS instead of the full old-gen.
    //   js_write_barrier(parent_bits: u64, child_bits: u64)
    //   js_write_barrier_slot(parent_bits: u64, slot_addr: u64, child_bits: u64)
    //   js_gc_note_slot_layout(parent_bits: u64, slot_index: u32, value_bits: u64)
    module.declare_function("js_write_barrier", VOID, &[I64, I64]);
    module.declare_function("js_write_barrier_slot", VOID, &[I64, I64, I64]);
    // perry-runtime: `array::indexing_support::js_array_live_head` — resolves a
    // forwarded array head a generated loop re-read from its root.
    module.declare_function("js_array_live_head", I64, &[I64]);
    // perry-runtime: `array::forwarding::js_array_forwarded_head` — the heal
    // arm's resolver (R-HEAL-HOLDER): follows forwarding only, so it cannot
    // collect.
    module.declare_function("js_array_forwarded_head", I64, &[I64]);
    module.declare_function(
        "js_write_barrier_slot_validated_parent",
        VOID,
        &[I64, I64, I64],
    );
    // perry-runtime: `gc::barrier_store::js_write_barrier_slot_array_element`, the
    // validated-parent barrier of an array push's element store.
    module.declare_function(
        "js_write_barrier_slot_array_element",
        VOID,
        &[I64, I64, I64],
    );
    // perry-runtime: `gc::barrier_store::js_slot_store_obligations`, an
    // inline slot store's string alias demotion and gated slot barrier.
    module.declare_function("js_slot_store_obligations", VOID, &[I64, I64, I64]);
    // perry-runtime: `gc::barrier_store::js_write_barrier_birth_slots` — the
    // barriers of one literal birth's slot stores, behind one parent gate.
    module.declare_function("js_write_barrier_birth_slots", VOID, &[I64, I64, I32, I32]);
    module.declare_function("js_gc_note_slot_layout", VOID, &[I64, I32, I64]);
    //   js_gc_note_slot_layout_aware(parent, slot_index, value_bits, old_bits)
    module.declare_function("js_gc_note_slot_layout_aware", VOID, &[I64, I32, I64, I64]);
    // #7834: clears a previous tenant's per-object layout record at a fresh
    // instance's address, behind a `PERRY_PER_OBJECT_LAYOUTS_ANY` test.
    module.declare_function("js_gc_forget_object_layout", VOID, &[I64]);
    // Array methods (Phase B.12).
    // - js_array_pop_f64(arr) -> f64    (last element, NaN if empty)
    // - js_array_join(arr, sep) -> *mut StringHeader (i64)
    // - js_array_join_value(arr, sep_value) -> *mut StringHeader (i64)
    module.declare_function("js_array_pop_f64", DOUBLE, &[I64]);
    // #11915: `arr.pop()` from compiled code, under the builtin-prototype proof.
    module.declare_function("js_array_pop_f64_site", DOUBLE, &[I64]);
    module.declare_function("js_array_join", I64, &[I64, I64]);
    module.declare_function("js_array_join_value", I64, &[I64, DOUBLE]);
    module.declare_function("js_array_forEach", VOID, &[I64, I64]);
    module.declare_function("js_array_fill", I64, &[I64, DOUBLE]);
    module.declare_function("js_array_fill_range", I64, &[I64, DOUBLE, DOUBLE, DOUBLE]);
    module.declare_function(
        "js_array_fill_generic",
        DOUBLE,
        &[DOUBLE, DOUBLE, I32, DOUBLE, I32, DOUBLE],
    );
    module.declare_function("js_array_delete", I32, &[I64, I32]);
    // Closes #304: `arr.length = N` truncate / extend.
    module.declare_function("js_array_set_length", VOID, &[I64, DOUBLE]);
    module.declare_function("js_array_set_length_strict", VOID, &[I64, DOUBLE]);
    // Array.from() — js_array_clone handles arrays, Sets, and Maps.
    module.declare_function("js_array_clone", I64, &[I64]);
    // #2773: Array.from(source) — throws TypeError for nullish sources, keeps
    // number/boolean/symbol -> [], otherwise materializes via js_array_clone.
    // Takes the raw NaN-boxed value so the tag bits survive.
    module.declare_function("js_array_from_value", I64, &[DOUBLE]);
    // Array.prototype generic receiver materialization — like LengthOfArrayLike,
    // but absent indexed keys remain holes rather than present undefined slots.
    module.declare_function("js_array_from_arraylike_holey_value", I64, &[DOUBLE]);
    // #2874: Iterator.from(x) — wrap any iterable in a lazy iterator-helper
    // object. Returns an already NaN-boxed pointer (DOUBLE).
    module.declare_function("js_iterator_from", DOUBLE, &[DOUBLE]);
    // #2773: Array.from(source, mapFn, thisArg?) — nullish-throw + mapFn
    // callability validation + (value,index) mapped call with thisArg binding.
    module.declare_function("js_array_from_mapped", I64, &[DOUBLE, DOUBLE, DOUBLE]);
    // #2805: Array.prototype.concat(...args) — non-mutating, variadic, with
    // Symbol.isConcatSpreadable handling. (recv_handle, args_ptr, count).
    module.declare_function("js_array_concat_variadic", I64, &[I64, PTR, I32]);
    // #4597: generic `Array.prototype.<m>.call/apply(arrayLike, …)` — operate on
    // the original receiver value (ToObject + LengthOfArrayLike + indexed
    // Get/HasProperty). All take/return NaN-boxed DOUBLE values.
    for f in [
        "js_arraylike_forEach",
        "js_arraylike_map",
        "js_arraylike_filter",
        "js_arraylike_some",
        "js_arraylike_every",
        "js_arraylike_find",
        "js_arraylike_findIndex",
        "js_arraylike_findLast",
        "js_arraylike_findLastIndex",
        "js_arraylike_flatMap",
    ] {
        module.declare_function(f, DOUBLE, &[DOUBLE, DOUBLE, DOUBLE]);
    }
    module.declare_function(
        "js_arraylike_reduce",
        DOUBLE,
        &[DOUBLE, DOUBLE, I32, DOUBLE],
    );
    module.declare_function(
        "js_arraylike_reduceRight",
        DOUBLE,
        &[DOUBLE, DOUBLE, I32, DOUBLE],
    );
    module.declare_function(
        "js_arraylike_indexOf",
        DOUBLE,
        &[DOUBLE, DOUBLE, DOUBLE, I32],
    );
    module.declare_function(
        "js_arraylike_lastIndexOf",
        DOUBLE,
        &[DOUBLE, DOUBLE, DOUBLE, I32],
    );
    module.declare_function(
        "js_arraylike_includes",
        DOUBLE,
        &[DOUBLE, DOUBLE, DOUBLE, I32],
    );
    module.declare_function("js_arraylike_at", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_arraylike_join", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_arraylike_flat", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function(
        "js_arraylike_slice",
        DOUBLE,
        &[DOUBLE, DOUBLE, I32, DOUBLE, I32],
    );
    module.declare_function("js_arraylike_sort", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_arraylike_splice", DOUBLE, &[DOUBLE, PTR, I32]);
    module.declare_function("js_arraylike_concat", DOUBLE, &[DOUBLE, PTR, I32]);
    // Generic mutators over a value receiver (`Array.prototype.{pop,shift,
    // push,unshift}.call/apply(recv, …)`) — primitive / array-like receivers.
    module.declare_function("js_arraylike_pop", DOUBLE, &[DOUBLE]);
    module.declare_function("js_arraylike_shift", DOUBLE, &[DOUBLE]);
    module.declare_function("js_arraylike_push", DOUBLE, &[DOUBLE, PTR, I32]);
    module.declare_function("js_arraylike_unshift", DOUBLE, &[DOUBLE, PTR, I32]);
    // Spread `[...x]` — strict GetIterator/materialization.
    module.declare_function("js_array_clone_for_spread", I64, &[DOUBLE]);
    module.declare_function("js_array_spread_append", I64, &[I64, DOUBLE]);
    module.declare_function("js_array_clone_for_spread_text", I64, &[DOUBLE, PTR]);
    module.declare_function("js_array_spread_append_text", I64, &[I64, DOUBLE, PTR]);
    module.declare_function("js_array_spread_first", I64, &[DOUBLE, I32]);
    module.declare_function("js_array_literal_push", I64, &[I64, DOUBLE]);
    // The spread drain of an iterator the site obtained itself.
    module.declare_function("js_array_spread_append_iterator", I64, &[I64, DOUBLE]);
    // Generator / iterator protocol: walk `.next()`/`.value` loop and collect into array.
    module.declare_function("js_iterator_to_array", I64, &[DOUBLE]);
    module.declare_function("js_iterator_next_result", DOUBLE, &[DOUBLE]);
    module.declare_function("js_iterator_step", I32, &[DOUBLE, DOUBLE, PTR]);
    module.declare_function("js_iterator_step_inner_result", I32, &[DOUBLE, PTR]);
    module.declare_function("js_generator_resume_executing", DOUBLE, &[]);
    module.declare_function(
        "js_iterator_step_rest_to_array",
        DOUBLE,
        &[DOUBLE, DOUBLE, DOUBLE],
    );
    module.declare_function("js_iterator_next_method", DOUBLE, &[DOUBLE]);
    module.declare_function("js_worker_transfer_sequence", DOUBLE, &[DOUBLE]);
    module.declare_function("js_iterator_close_if_not_done", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function(
        "js_iterator_close_on_throw",
        DOUBLE,
        &[DOUBLE, DOUBLE, DOUBLE],
    );
    module.declare_function(
        "js_iterator_delegate_step",
        DOUBLE,
        &[DOUBLE, DOUBLE, DOUBLE],
    );
    module.declare_function("js_iterator_delegate_kind", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_iterator_delegate_return", DOUBLE, &[DOUBLE, DOUBLE]);
    module.declare_function("js_iterator_delegate_throw", DOUBLE, &[DOUBLE, DOUBLE]);
    // #10524: `const [a, b] = <untyped>` — 0 when the source is an ordinary
    // Array whose iteration is unobservable (read it by index), 1 otherwise.
    module.declare_function("js_array_destructure_needs_iterator", I32, &[DOUBLE]);
    module.declare_function("js_array_record_stack_dispatch", DOUBLE, &[PTR, I32]);
    module.declare_function("perry_array_iteration_init", crate::types::VOID, &[I32]);
    module.declare_function("js_array_record_stack_enter", I32, &[PTR, I32, I32]);
    module.declare_function("js_array_record_literal", DOUBLE, &[PTR, I32]);
    // VR-4b: record arrays (`codegen::record_array`). The array
    // is its JSValue; `PTR` is words of the caller's frame.
    module.declare_function("js_record_array_new", DOUBLE, &[I32, I32]);
    module.declare_function("js_record_array_push", DOUBLE, &[DOUBLE, PTR]);
    module.declare_function("js_record_array_pop", DOUBLE, &[DOUBLE, PTR]);
    module.declare_function("js_record_array_get", DOUBLE, &[DOUBLE, DOUBLE, PTR]);
    module.declare_function("js_record_array_length", DOUBLE, &[DOUBLE]);
    module.declare_function("js_array_record_enter", I32, &[DOUBLE, PTR, I32]);
    module.declare_function("js_array_record_enter_counted", I32, &[DOUBLE, PTR, I32]);
    module.declare_function("js_array_record_needs_iterator", I32, &[DOUBLE, I32]);
    module.declare_function("js_array_walk_is_born", I32, &[DOUBLE]);
    module.declare_function("js_array_record_literal_needs_iterator", I32, &[I32]);
    module.declare_function("js_array_record_close_absent", I32, &[]);
    module.declare_function(
        "js_array_record_finish",
        DOUBLE,
        &[DOUBLE, DOUBLE, DOUBLE, I32],
    );
    module.declare_function(
        "js_array_record_abrupt",
        VOID,
        &[DOUBLE, DOUBLE, DOUBLE, I32],
    );
    module.declare_function(
        "js_array_record_close",
        DOUBLE,
        &[DOUBLE, DOUBLE, DOUBLE, DOUBLE, DOUBLE],
    );
    // #1831: `yield*` iterator resolution — `operand[Symbol.iterator]()` or the
    // operand itself when already an iterator. Returns a NaN-boxed JSValue.
    module.declare_function("js_get_iterator", DOUBLE, &[DOUBLE]);
    module.declare_function("js_get_iterator_text", DOUBLE, &[DOUBLE, PTR]);
    module.declare_function("js_get_async_iterator", DOUBLE, &[DOUBLE]);
    // #321: materialize an untyped `for...of` receiver into a plain Array by
    // inspecting its runtime GC kind (Map/Set/Array/string/iterable).
    // Returns a NaN-boxed array JSValue.
    module.declare_function("js_for_of_to_array", DOUBLE, &[DOUBLE]);
    module.declare_function("js_typed_array_for_of_admits", DOUBLE, &[DOUBLE]);

    declare_phase_b_objects(module);
}
