//! Which Array bindings a packed numeric loop may version on.

use super::*;

/// #6011: element type of an array-typed local, accepting BOTH the
/// `Type::Array(elem)` spelling (`prices: number[]`) and the generic spelling
/// `Type::Generic { base: "Array", type_args: [elem] }` that `new
/// Array<number>(n)` declarations carry.
pub(in crate::stmt::loops) fn local_array_element_type<'t>(
    ctx: &'t FnCtx<'_>,
    local_id: u32,
) -> Option<&'t perry_hir::types::Type> {
    // This element type only selects versioned loop candidates. Every caller
    // validates the live receiver and element layout in a preheader guard
    // before entering the raw clone.
    match ctx.local_type_hint(&local_id) {
        Some(perry_hir::types::Type::Array(elem)) => Some(elem.as_ref()),
        Some(perry_hir::types::Type::Generic { base, type_args })
            if base == "Array" && type_args.len() == 1 =>
        {
            Some(&type_args[0])
        }
        _ => None,
    }
}

/// #6369: which *bindings* a packed-numeric loop may version on.
///
/// The lowered fast loop reads the array box out of the binding once per
/// iteration and then works on raw element slots, so the binding must be one
/// whose read is a plain load of the array value:
///
/// - a stack local (`ctx.locals`) — the original case; or
/// - a module-scope global (`@perry_global_*`) — the shape a bundle is made of
///   (`const rows: number[] = […]` at module scope, read from a function or an
///   arrow closure). Its read is a `load double, ptr @perry_global_*`, and the
///   matched loop body admits no call / `await` / closure, so nothing can rebind
///   the global or reshape the array between the entry guard and the last
///   iteration. Before this, a captured array was rejected here and fell to the
///   per-element guarded path (or, with no declared type reaching the body at
///   all, to fully generic `js_dyn_index_get`) — 27× slower than the identical
///   array passed as a parameter.
///
/// Still rejected: a BOXED stack slot (it holds a box pointer, not the array), a
/// closure-capture slot (its read is a `js_closure_get_capture_*` call, which the
/// raw-slot fast loop cannot host), a scalar-replaced array, and anything the
/// fact graph flagged with a materialization hazard.
///
/// The storage test mirrors `Expr::LocalGet`'s own precedence (capture slot →
/// box slot → alloca → module global) exactly, which is what makes the
/// module-global arm safe from the boxed set: `compile_closure` seeds
/// `ctx.boxed_vars` with the module-wide boxed UNION, so a module global that is
/// boxed *in some other scope* shows up as boxed here — while its read in this
/// body is still a plain `@perry_global_*` load, because the box slot arm needs
/// an alloca (`ctx.locals`) this body does not have. Reading the flag without
/// that distinction is what kept a captured `const rows: number[]` off the fast
/// loop in a closure while the same code in a plain function got it.
pub(in crate::stmt) fn packed_loop_array_binding_is_eligible(ctx: &FnCtx<'_>, arr_id: u32) -> bool {
    packed_loop_array_binding_storage_is_addressable(ctx, arr_id)
        && !ctx.scalar_replaced_arrays.contains_key(&arr_id)
        && !ctx.native_facts.has_materialization_hazard(arr_id)
}

/// The storage half of [`packed_loop_array_binding_is_eligible`]: the binding
/// read is a plain load (stack alloca or `@perry_global_*`), not a capture
/// slot or box.
pub(in crate::stmt) fn packed_loop_array_binding_storage_is_addressable(
    ctx: &FnCtx<'_>,
    arr_id: u32,
) -> bool {
    if ctx.closure_captures.contains_key(&arr_id) {
        false
    } else if ctx.locals.contains_key(&arr_id) {
        !ctx.boxed_vars.contains(&arr_id)
    } else {
        ctx.module_globals.contains_key(&arr_id)
    }
}

pub(in crate::stmt) fn local_is_number_array(ctx: &FnCtx<'_>, local_id: u32) -> bool {
    matches!(
        local_array_element_type(ctx, local_id),
        Some(perry_hir::types::Type::Number | perry_hir::types::Type::Int32)
    ) || matches!(
        local_array_element_type(ctx, local_id),
        Some(perry_hir::types::Type::Named(name)) if name == "PerryU32"
    )
}

/// #6750 follow-up: a binding whose static type gives the compiler nothing to
/// key on — an `any`/`unknown` function parameter (the bcryptjs S-box shape)
/// or a local with no recorded type at all. These are candidates for the
/// runtime-probed dense masked-window tiers: the loop-entry probes/guards
/// classify the ACTUAL runtime value (typed array kind, plain raw-f64
/// packedness, window bounds), so the missing static type only means we must
/// version the loop instead of proving anything at compile time. Known
/// non-array static types (string, object, declared non-number arrays) stay
/// ineligible — their guard chains would be dead weight.
pub(in crate::stmt) fn local_is_untyped_candidate(ctx: &FnCtx<'_>, local_id: u32) -> bool {
    matches!(
        ctx.stable_local_type_proof(&local_id),
        None | Some(perry_hir::types::Type::Any | perry_hir::types::Type::Unknown)
    )
}

/// #10718: a READ-only range-loop receiver whose static type carries no usable
/// element proof, but which is not known to be a non-array or a non-numeric
/// array.
///
/// Two shapes qualify, and the difference matters:
///
/// * [`local_is_untyped_candidate`] — no stable type proof at all, or
///   `any`/`unknown`. This is #6750's population (an `any` parameter).
/// * an ARRAY binding whose element type erases to `any`/`unknown`. This is
///   what `const a = new Array(n)`, `const a = []` and every untyped
///   JavaScript array infer, and it was the gate that kept ordinary JS off
///   every hoisted element tier: annotating the identical program
///   `const a: number[] = new Array(n)` cost 13.4 instructions per element
///   against 87 for the same source without the annotation (#10718).
///
/// Admitting these is a hint, never a claim: `packed_f64_array_loop_range_guard`
/// re-proves plain-array shape, forwarding, index descriptors, `Array.prototype`
/// / `Object.prototype` index pollution, a recorded custom array prototype,
/// frozen / sealed / non-extensible flags, the capacity/length sanity bounds,
/// the whole index window against the LIVE length, and raw-f64-or-holes
/// packedness of every slot, at every loop entry — and the matched body admits
/// no call, closure or await, so nothing can invalidate that between the guard
/// and the last iteration. A receiver that is not what the hint suggested fails
/// the guard and runs the unchanged slow loop.
///
/// A declared non-numeric array (`string[]`, `Foo[]`) and every known non-array
/// type stay excluded: their guard would be dead weight on every loop entry.
pub(in crate::stmt::loops) fn local_is_guardable_untyped_array(
    ctx: &FnCtx<'_>,
    local_id: u32,
) -> bool {
    local_is_untyped_candidate(ctx, local_id)
        || local_array_binding_element_type_is_erased(ctx, local_id)
}

/// True when the binding's type says "an Array" but says nothing usable about
/// its ELEMENT type.
///
/// `const a = new Array(n)` records `Generic { base: "Array", type_args: [] }`
/// — an `Array` with no type argument, i.e. `Array<any>`. `[]`, `any[]`,
/// `unknown[]`, `Array<any>` and `Array<unknown>` land here too. These are the
/// ordinary untyped-JavaScript array bindings; before #10718 every one of them
/// missed the hoisted element tiers, which is why `const a = new Array(400)`
/// cost 87 instructions per element and `const a: number[] = new Array(400)`
/// cost 13.4 on the identical program.
///
/// This reads `local_type_hint` rather than `stable_local_type_proof` on
/// purpose, and the read is a DISPATCH HINT ONLY: it selects which loops are
/// offered to the range tier, and every offered loop is admitted by
/// `js_typed_feedback_packed_f64_range_loop_guard`, which re-proves the live
/// receiver at loop entry (see [`local_is_guardable_untyped_array`]). A stale
/// or reassigned binding therefore fails the guard and runs the unchanged slow
/// loop; it can never produce a wrong element value.
fn element_type_is_erased(ty: &perry_hir::types::Type) -> bool {
    matches!(
        ty,
        perry_hir::types::Type::Any | perry_hir::types::Type::Unknown
    )
}

fn local_array_binding_element_type_is_erased(ctx: &FnCtx<'_>, local_id: u32) -> bool {
    match ctx.local_type_hint(&local_id) {
        Some(perry_hir::types::Type::Array(elem)) => element_type_is_erased(elem.as_ref()),
        Some(perry_hir::types::Type::Generic { base, type_args }) if base == "Array" => {
            type_args.is_empty() || (type_args.len() == 1 && element_type_is_erased(&type_args[0]))
        }
        _ => false,
    }
}

/// #10718 store side: may a WRITTEN range-loop receiver be admitted on the
/// strength of the loop-entry guard alone, with no declared element type and
/// no static fact-graph claim?
///
/// #10731 widened the READ admission to ordinary untyped JavaScript arrays and
/// took `Array` element reads from 87 instructions to 13.5. It deliberately
/// left the STORE side alone, because a raw slot store on an unproven element
/// type pulls in frozen/sealed, the write barrier and the pointer-free layout
/// note. Every one of those is discharged, and none of them by a static hint:
///
/// * **frozen / sealed / non-extensible** — `packed_f64_array_loop_range_guard`
///   reads `OBJ_FLAG_FROZEN | OBJ_FLAG_SEALED | OBJ_FLAG_NO_EXTEND` off the GC
///   header at every loop entry and declines. A store that must be ignored in
///   sloppy mode or throw in strict mode therefore never reaches the fast copy
///   at all; it runs the unchanged generic store in the slow loop.
/// * **index accessors / `defineProperty` descriptors** — the same guard
///   declines on the array's named layout (`ArrayHeader.named`).
/// * **a setter on `Array.prototype` / `Object.prototype`, or a recorded custom
///   array prototype** — declined by the three prototype-pollution flags in
///   `plain_array_index_guard`. This is what makes a store INTO A HOLE safe:
///   with no inherited index property, defining the element on an in-bounds
///   index is exactly what `[[Set]]` does.
/// * **the write barrier** — the fast store writes a value the per-store check
///   proved is a genuine double. A double carries no heap edge, so there is no
///   edge for the barrier to record. A NaN-boxed non-double side-exits to the
///   slow loop BEFORE the store, where the generic path runs barrier and all.
/// * **the pointer-free layout note** — the guard proved every slot in the
///   window is raw f64 or `TAG_HOLE`, and the fast store only ever writes a
///   double, so the array's numeric layout is an invariant of the fast copy
///   rather than something a note must maintain.
/// * **growing through the store, and out-of-bounds** — the guard proves the
///   loop's whole static index window against the LIVE `length`, so no admitted
///   index is `>= length` and the fast copy can never need to extend.
/// * **a proxied / subclassed / `arguments`-like receiver** — `GC_TYPE_ARRAY`
///   plus the forwarding-flag test in `plain_array_index_guard`; a Proxy is not
///   a `GC_TYPE_ARRAY` head.
/// * **anything changing mid-loop** — the matched body admits no call, closure
///   or await, so no user code can run between the guard and the last
///   iteration to freeze, seal, `defineProperty` or pollute a prototype.
///
/// So the binding test that remains is a DISPATCH HINT: which loops are worth
/// offering the guard. Being wrong costs one failed guard and the unchanged
/// slow loop, never a wrong store. What it must still enforce is the two
/// STORAGE facts the guard cannot see — the binding is read by a plain load
/// (not a closure cell or box) and has not been scalar-replaced — because
/// those decide whether the emitted code is looking at the array the guard
/// validated.
pub(in crate::stmt::loops) fn written_untyped_binding_is_guardable(
    ctx: &FnCtx<'_>,
    local_id: u32,
) -> bool {
    local_is_guardable_untyped_array(ctx, local_id)
        && packed_loop_array_binding_storage_is_addressable(ctx, local_id)
        && !ctx.scalar_replaced_arrays.contains_key(&local_id)
}

pub(in crate::stmt::loops) fn local_allows_packed_f64_loop_store(
    ctx: &FnCtx<'_>,
    local_id: u32,
) -> bool {
    matches!(
        local_array_element_type(ctx, local_id),
        Some(perry_hir::types::Type::Number)
    )
}

pub(super) fn local_is_int32_array(ctx: &FnCtx<'_>, local_id: u32) -> bool {
    matches!(
        local_array_element_type(ctx, local_id),
        Some(perry_hir::types::Type::Int32)
    )
}

pub(super) fn local_is_u32_array(ctx: &FnCtx<'_>, local_id: u32) -> bool {
    matches!(
        local_array_element_type(ctx, local_id),
        Some(perry_hir::types::Type::Named(name)) if name == "PerryU32"
    )
}
