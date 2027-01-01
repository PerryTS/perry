use super::let_buffer_views::{math_min_length_buffer_ids, register_noalias_buffer_view};
use super::let_object_facts::record_imported_object_alias;
use super::let_scalar_new::{is_scalar_split, replaced_type, scalar_rebind, scalar_slot};
use super::let_stmt_facts::{
    buffer_local_alias_source, is_global_this_value, native_i32_alias_source,
    pod_view_count_source, record_array_length_snapshot, record_pod_rejection,
    record_scalar_aggregate_field,
};
use super::unused_expr::lower_unused_expr;
use super::*;
use crate::expr::i32_fast_path::I32LoweringFacts;
use crate::expr::record_value::AccessRecord;
use crate::expr::record_value::ValueRecord;
use crate::expr::{
    box_i1_for_compat_shadow, emit_root_nanbox_store_for_expr, lower_expr_value,
    lower_expr_with_expected_type, unbox_str_handle,
};
use crate::native_value::{
    ExpectedNativeRep, LoweredValue, MaterializationReason, NativeRep, PodLayoutDecision, PodLocal,
    SemanticKind,
};
use crate::type_analysis::is_string_expr;
use crate::types::{DOUBLE, I1, I8, I32, I64, PTR};

pub(crate) fn lower_let(
    ctx: &mut FnCtx<'_>,
    id: u32,
    name: &str,
    init: Option<&perry_hir::Expr>,
    ty: &perry_hir::types::Type,
    mutable: bool,
) -> Result<()> {
    // A loop-local const can bind a different view on each iteration even
    // when the initializer emits no call. Invalidate its existing proof at
    // the binding, then use the same receiver-invariance proof as parameters.
    let immutable = !mutable && !ctx.reassigned_locals.contains(&id);
    // R-U8-ARITH: a `const` of lane arithmetic read only inside lanes keeps
    // the integer pair; this declaration then stores the pair's value.
    if ctx.u8_lane_let.take() == Some(id)
        && immutable
        && let Some(init) = init
        && crate::expr::u8_arith::lower_let(ctx, id, name, init, ty, mutable)?
    {
        return Ok(());
    }
    // R-U32-LANE: a `const` of an exact integer wider than int32 keeps the
    // integer in an i64 slot beside its own.
    if immutable
        && let Some(init) = init
        && crate::expr::exact_local::lower_let(ctx, id, name, init, ty, mutable)?
    {
        return Ok(());
    }
    // R-INT-OR-MISS: a binding whose every write is an integer-or-miss node
    // keeps the pair beside its own slot.
    if crate::expr::int_or_miss::lower_let(ctx, id, name, init, ty, mutable)? {
        return Ok(());
    }
    // DYNP E13: a for-in desugar's keys binding; its begin call then takes a
    // bound slot, read by the desugar's `let __n = __keys.length`. The keys in
    // place are read with the offset and mask of this activation's slots, so a
    // loop that a suspension splits (its keys are a capture of the resumed
    // body) takes a snapshot instead.
    if let Some(perry_hir::Expr::ForInKeys(recv)) = init
        && let (perry_hir::Expr::LocalGet(recv), true) = (
            recv.as_ref(),
            immutable && !ctx.closure_captures.contains_key(&id),
        )
    {
        ctx.for_in_keys_locals.insert(id, *recv);
    }
    // DYNP2 R4: the receiver copy and the loop key a body `o[k]` names.
    crate::expr::logical_collections::for_in_slot::note_let(ctx, id, init, immutable);
    for state in ctx
        .receiver_descriptors
        .byte_receiver_binding(id, immutable)
    {
        ctx.block().store(I8, "0", &state);
    }
    if crate::array_record_stack::bind_field(ctx, id, name, init, ty)? {
        return Ok(());
    }
    // #7771 / #10123: inside an element-shape fast clone the body's `const`
    // binding is VIRTUAL — the element binding emits nothing and the derived
    // index emits one `srem`. Both live with the clone, which is where their
    // soundness arguments and the preheader that validated them are.
    if super::element_shape_loop::lower_virtual_clone_binding(ctx, id)? {
        return Ok(());
    }
    // Inside a packed clone an element binding (`const x = a[k]`,
    // `stable_packed_accumulator::collect_numeric_element_lets`) is a Number
    // in a plain F64 alloca: no root slot, no barrier. Accumulators, the
    // map's other entries, are declared outside the clone, so a `Let` found
    // here is always one of those bindings.
    if let Some(slot) = ctx.numeric_accumulator_f64_slots.get(&id).cloned()
        && let Some(init) = init
    {
        let value = crate::expr::lower_expr(ctx, init)?;
        ctx.block().store(crate::types::DOUBLE, &value, &slot);
        return Ok(());
    }
    // `let C = SomeClass` aliases the local `C` to the class
    // `SomeClass` for `new C()` site rerouting. The HIR lowers
    // class identifiers referenced as values to `Expr::ClassRef`,
    // so we just check whether the init is a ClassRef and stash
    // the (let_name → class_name) mapping in `ctx.local_class_aliases`.
    // The map is consulted by `lower_new` when its
    // `ctx.classes.get(class_name)` lookup misses — without
    // this, `new C()` falls back to the empty-object placeholder.
    // Record the (id → name) mapping unconditionally so the
    // class-alias chain resolution below (and any other site
    // that needs id → name) can use it.
    ctx.local_id_to_name.insert(id, name.to_string());
    crate::expr::iterated_text::note_temporary(ctx, id, name, init);
    if let Some(perry_hir::Expr::ClassMethodHome {
        class_name,
        is_static,
    }) = init
    {
        if ctx.method_home_local == Some((id, true)) {
            // Read only by proven `super.m()` sites: no home value is needed.
            return Ok(());
        }
        if !mutable
            && *is_static == ctx.in_static_member
            && ctx.class_stack.last() == Some(class_name)
        {
            ctx.method_home_local = Some((id, false));
        }
    }
    if !mutable
        && !ctx.reassigned_locals.contains(&id)
        && let Some(perry_hir::Expr::FuncRef(func_id)) = init
    {
        ctx.local_func_ref_ids.insert(id, *func_id);
    }
    record_imported_object_alias(ctx, id, init, mutable);
    // Record immutable literal metadata before the module-global and boxed
    // storage paths return. The loop/PIC matchers reason from the HIR local id,
    // so the storage representation does not change the const proof.
    if !mutable && let Some(init_expr) = init {
        if let perry_hir::Expr::String(value) = init_expr {
            ctx.const_string_locals.insert(id, value.clone());
        }
        if let Some(value) = match init_expr {
            perry_hir::Expr::Integer(value) => Some(*value as f64),
            perry_hir::Expr::Number(value) if value.is_finite() => Some(*value),
            _ => None,
        } {
            ctx.const_number_locals.insert(id, value);
        }
        // A bound option literal: its fields when no code can write the
        // object before a call reads it, else `None` (an alias of one is
        // the same object).
        let bound = match init_expr {
            perry_hir::Expr::LocalGet(other) => ctx.option_object_locals.get(other).cloned(),
            e => crate::lower_call::extract_options_fields(ctx, e).map(Some),
        };
        if let Some(props) = bound {
            let stable = ctx.option_stable_bindings.contains(&id);
            ctx.option_object_locals
                .insert(id, props.filter(|_| stable));
        }
        // Structural allocation provenance, independent of annotations.
        // Do not recognize factories by a parameter name or first argument:
        // an arbitrary factory can return an array or other forwarded value.
        if crate::expr::ordinary_object_allocation(ctx, init_expr) {
            ctx.object_literal_locals.insert(id);
        }
        if let Some(kind) = crate::expr::collection_receiver::constructed_kind(ctx, init_expr) {
            ctx.constructed_kind_locals.insert(id, kind);
        }
    }
    if let Some(init_expr) = init {
        super::stable_packed_loop::record_derived_local(ctx, id, init_expr, mutable);
        crate::expr::record_local_value_alias_for_write(ctx, id, init_expr);
        record_array_length_snapshot(ctx, id, init_expr);
        ctx.guarded_discriminant_aliases.remove(&id);
        if !mutable
            && !ctx.reassigned_locals.contains(&id)
            && let perry_hir::Expr::PropertyGet {
                object, property, ..
            } = init_expr
            && let perry_hir::Expr::LocalGet(owner_id) = object.as_ref()
        {
            ctx.guarded_discriminant_aliases
                .insert(id, (*owner_id, property.clone()));
        }
        if let Some(source_id) = native_i32_alias_source(init_expr) {
            ctx.native_i32_aliases.insert(id, source_id);
        }
        if let Some(buffer_ids) = math_min_length_buffer_ids(init_expr) {
            ctx.min_length_bounds.insert(id, buffer_ids);
        }
    } else {
        ctx.local_value_aliases.remove(&id);
        ctx.array_length_snapshots.remove(&id);
        ctx.guarded_discriminant_aliases.remove(&id);
    }
    crate::expr::record_int_facts_for_let(ctx, id, init, mutable);
    // Class alias detection. Two shapes:
    //
    //   (a) `let C = SomeClass` — init is `Expr::ClassRef("SomeClass")`
    //       (the HIR's `lower.rs::ast::Expr::Ident` lifts class
    //       names referenced as values to ClassRef). We register
    //       `local_class_aliases["C"] = "SomeClass"`.
    //
    //   (b) `let B = A` where A is itself a class alias —
    //       init is `Expr::LocalGet(other_id)`. We look up
    //       other_id's name via `local_id_to_name`, then check
    //       if that name is in `local_class_aliases`, and
    //       propagate the resolved class name. This handles
    //       chains like `let A = X; let B = A; let C = B; new C()`.
    //
    // Both cases let `lower_new("C", args)` reroute through
    // `lower_new("X", args)` instead of falling back to the
    // empty-object placeholder when the class name turns out to
    // be a local-bound alias rather than a real class identifier.
    match init {
        Some(perry_hir::Expr::ClassRef(class_name)) => {
            ctx.local_class_aliases
                .insert(name.to_string(), class_name.clone());
        }
        // #1787: `const C = make(...)` where the factory body is a class
        // EXPRESSION (lowered to `ClassExprFresh`, often inlined into the
        // Let init). Register `C` as an alias of the compile-time template
        // so a later `C.staticMethod(...)` resolves through the template's
        // static chain; the static-dispatch site uses the actual object
        // value as `this`, so `this.<field>` reads this evaluation's own
        // static field.
        Some(perry_hir::Expr::ClassExprFresh { template, .. }) => {
            ctx.local_class_aliases
                .insert(name.to_string(), template.clone());
        }
        Some(perry_hir::Expr::LocalGet(other_id)) => {
            if let Some(other_name) = ctx.local_id_to_name.get(other_id).cloned()
                && let Some(resolved) = ctx.local_class_aliases.get(&other_name).cloned()
            {
                ctx.local_class_aliases.insert(name.to_string(), resolved);
            }
            // Also propagate the per-object field-class map: `let
            // O2 = O` should carry `O`'s known field→class
            // bindings forward (otherwise `new O2.Inner(...)`
            // can't resolve back to the class). Refs #740.
            if let Some(fields) = ctx.local_class_field_aliases.get(other_id).cloned() {
                ctx.local_class_field_aliases.insert(id, fields);
            }
        }
        // Refs #740: `let X = O.Inner` where `O` is an object
        // literal that holds a class ref under "Inner" — promote
        // X to a class alias so `new X(args)` dispatches to the
        // real class instead of the empty-object placeholder.
        Some(perry_hir::Expr::PropertyGet {
            object, property, ..
        }) => {
            if is_global_this_value(object.as_ref())
                && matches!(
                    property.as_str(),
                    "URL"
                        | "URLSearchParams"
                        | "URLPattern"
                        | "TextEncoder"
                        | "TextDecoder"
                        | "TextEncoderStream"
                        | "TextDecoderStream"
                        | "CompressionStream"
                        | "DecompressionStream"
                        | "File"
                        | "WebSocket"
                )
            {
                ctx.local_class_aliases
                    .insert(name.to_string(), property.clone());
            }
            if let perry_hir::Expr::LocalGet(other_id) = object.as_ref()
                && let Some(fields) = ctx.local_class_field_aliases.get(other_id)
                && let Some(class_name) = fields.get(property)
            {
                ctx.local_class_aliases
                    .insert(name.to_string(), class_name.clone());
            }
        }
        _ => {}
    }

    // Refs #740: object literal embeds class refs. When `init` is
    // `Expr::New { class_name (an __AnonShape), args }`, walk the
    // class's fields and the args in parallel — any `ClassRef`
    // arg becomes a `(local_id, field_name) → class_name` entry
    // in `local_class_field_aliases`. This lets later reads
    // (`O.Inner` / `let C = O.Inner`) recover the underlying
    // class. Mirrors the shape-fields ordering produced by
    // `synthesize_anon_shape_class` in the HIR lowering.
    if let Some(perry_hir::Expr::New {
        class_name: shape_name,
        args,
        ..
    }) = init
        && let Some(class) = ctx.classes.get(shape_name).copied()
    {
        let mut field_map: std::collections::HashMap<String, String> =
            std::collections::HashMap::new();
        for (field, arg) in class.fields.iter().zip(args.iter()) {
            if let perry_hir::Expr::ClassRef(class_name_ref) = arg {
                field_map.insert(field.name.clone(), class_name_ref.clone());
            }
        }
        if !field_map.is_empty() {
            ctx.local_class_field_aliases.insert(id, field_map);
        }
    }

    // Issue #50: row-alias detection. When `let krow = X[i]` where
    // `X` is a folded flat-const 2D int array, evaluate the row `i`
    // here (once, before anything can change its operands) and record
    // `krow_id → (X_id, row slot)` so a later `krow[j]` can lower
    // through the same flat `[N x i32]` load path as an inline
    // `X[i][j]`. Only fires for non-mutable lets (reassignment would
    // invalidate the alias relationship).
    if !mutable
        && let Some(
            perry_hir::Expr::IndexGet { object, index, .. }
            | perry_hir::Expr::RegionOut { object, index, .. },
        ) = init
        && let perry_hir::Expr::LocalGet(const_id) = object.as_ref()
        && ctx.flat_const_arrays.contains_key(const_id)
    {
        crate::expr::bind_flat_const_row(ctx, id, *const_id, index)?;
    }
    // Refine the declared type from the initializer when the
    // declared type is Any. The HIR's destructuring lowering
    // declares synthetic `__destruct_*` lets as `ty: Any` even
    // when the init is obviously an Array literal — that breaks
    // is_array_expr at later use sites that depend on
    // `local_types[id]` to dispatch to the array fast path.
    //
    // We only refine Any → something more specific; we don't
    // override declared types because the user may have written
    // `let x: Object = ...` deliberately.
    let refined_ty = if matches!(ty, perry_hir::types::Type::Any) {
        init.and_then(|e| crate::type_analysis::refine_type_from_init(ctx, e))
            // A local proven integer-valued (a loop counter, or an
            // `int_valued_ta` Feistel accumulator whose init `lr[off]` the
            // structural refiner can't type) is still definitely a clean
            // Number — never a heap pointer. When the structural refiner can't
            // pin it down, fall back to Number so the numeric Let/LocalSet
            // lowering (i32 shadow slot, no conservative Any boxing, no GC
            // shadow-slot pointer tracking) fires — matching a source `| 0`.
            // Without this the accumulator stays `Any`, its f64 mirror is kept
            // live across the loop, and `-O3` cannot collapse the residual
            // `sitofp`/`fptosi` round-trips.
            .or_else(|| {
                ctx.integer_locals
                    .contains(&id)
                    .then_some(perry_hir::types::Type::Number)
            })
            .unwrap_or_else(|| ty.clone())
    } else if matches!(ty, perry_hir::types::Type::Array(elem) if matches!(**elem, perry_hir::types::Type::Any))
    {
        // Also refine Array<Any> when the init provides more
        // specific element type info. Object.keys() returns
        // Array<string> but the HIR often declares Array<Any>.
        init.and_then(|e| crate::type_analysis::refine_type_from_init(ctx, e))
            .unwrap_or_else(|| ty.clone())
    } else {
        ty.clone()
    };

    // `new C()` where a constructor on C's chain returns a value yields an
    // object that is not laid out as C: the binding keeps no class identity.
    let refined_ty = match (init, &refined_ty) {
        (Some(perry_hir::Expr::New { class_name, .. }), perry_hir::types::Type::Named(named))
            if crate::lower_call::ctor_chain_has_value_return(ctx.classes, named)
                || crate::lower_call::ctor_chain_has_value_return(ctx.classes, class_name) =>
        {
            perry_hir::types::Type::Object(Default::default())
        }
        _ => refined_ty,
    };

    // A row alias of a folded constant table is read from the table and its own
    // slot holds `undefined`, so a typed-array annotation must not select it.
    let refined_ty = if ctx.array_row_aliases.contains_key(&id) {
        replaced_type(refined_ty, perry_hir::types::Type::Any)
    } else {
        refined_ty
    };

    // Keep runtime-derived evidence separate from the erased declaration.
    // A binding such as `const n: number = ({} as any)` therefore records an
    // Object proof (or no proof), never Number. The accessor additionally
    // rejects every id written anywhere in this region, so this initializer
    // fact cannot survive a non-dominating assignment (#7846).
    ctx.proven_local_types.remove(&id);
    if let Some(proven) = init.and_then(|expr| {
        crate::lower_call::guarded_call_return_proof(ctx, expr)
            .or_else(|| crate::lower_call::guarded_expr_proof(ctx, expr, ty))
            .or_else(|| crate::type_analysis::proven_type_from_init(ctx, expr))
    }) {
        // A constructor chain that returns a value yields an object that is
        // not laid out as the class: no class identity is proven.
        let value_returning_new = matches!(
            init,
            Some(perry_hir::Expr::New { class_name, .. })
                if crate::lower_call::ctor_chain_has_value_return(ctx.classes, class_name)
        );
        let proven = if value_returning_new && matches!(proven, perry_hir::types::Type::Named(_)) {
            perry_hir::types::Type::Object(Default::default())
        } else {
            proven
        };
        if ctx.admits_contents_proof(id, &proven) {
            ctx.proven_local_types.insert(id, proven);
        }
    }

    // #7773/#7506: a numeric local inherits a DECLARED-ONLY proof from its
    // initializer. `const v = o.x` reaches this as `Any` refined to `Number`,
    // while TypeScript's inferred `const sum = o.x + o.y` already reaches the
    // HIR as `Number`; neither form proves what the runtime slots contain.
    // Record both as violable so a later arithmetic consumer re-checks the
    // local instead of laundering a possibly boxed value through its type.
    // A non-numeric initializer of an explicitly numeric local is the direct
    // form of the same erased-annotation hazard (`let n: number = "4" as
    // any`), so it must seed the bit even without a declared-only read below
    // it.
    if matches!(
        refined_ty,
        perry_hir::types::Type::Number | perry_hir::types::Type::Int32
    ) && init.is_some_and(|e| {
        !crate::type_analysis::is_numeric_expr(ctx, e)
            || crate::type_analysis::numeric_proof_is_declared_only(ctx, e)
    }) {
        ctx.declared_only_numeric_locals.insert(id);
    }

    // (#7854 also recorded the array/string half of this — a local whose
    // `Array`/`String` type came only from the RECEIVER'S ANNOTATION — in
    // `declared_only_array_locals`, so the `.length` fast arm could refuse it.
    // #7862 gave that arm a property-semantic fallback, which is what the
    // refusal existed to avoid, so both the set and its one consumer are gone;
    // see the `.length` arm in `expr/property_get.rs`. The NUMERIC half above
    // stays: its consumer is an arithmetic op with no guarded fallback.)

    // Track closure func_id → local_id mapping so the closure
    // call site in lower_call can look up rest param info.
    if let Some(perry_hir::Expr::Closure {
        func_id: cfid,
        params,
        body,
        captures,
        ..
    }) = init
    {
        ctx.local_closure_func_ids.insert(id, *cfid);
        ctx.local_closure_param_counts.insert(id, params.len());
        let auto_captures =
            crate::type_analysis::compute_auto_captures(ctx, params, body, captures);
        for cap_id in auto_captures {
            if ctx.receiver_descriptors.contains_buffer_view(cap_id)
                || ctx.known_noalias_buffer_locals.contains(&cap_id)
            {
                crate::expr::downgrade_buffer_alias(
                    ctx,
                    cap_id,
                    MaterializationReason::ClosureCapture,
                );
            }
        }
    }

    // #1803: hoisted `var` redeclaration. A `var x` that appears more
    // than once in a function (the canonical shape being `if (...) { var
    // x = a } else { var x = b }`) lowers to multiple `Stmt::Let` that
    // share the SAME hoisted HIR id, because `var` is function-scoped.
    // The first occurrence allocated the slot and registered `id → slot`
    // in `ctx.locals`. Re-running the allocation paths below for a later
    // occurrence would `alloca` a FRESH slot and overwrite that map entry,
    // so a read after the merge point binds to whichever branch was
    // lowered LAST. At runtime only one branch executes, so the read sees
    // an uninitialized slot whenever the *other* branch ran — silently
    // returning undefined. This is what makes ajv's `standalone`
    // per-property type guards (`var valid0 = ...` redeclared per branch,
    // then `if (valid0) ...`) accept invalid input.
    //
    // Reuse the existing slot: route the redeclaration through `LocalSet`,
    // the canonical write path that maintains every shadow (boxed cell,
    // i32 mirror, GC shadow slot, closure capture). A redeclaration with
    // no initializer (`var x;`) keeps the prior value, matching JS.
    //
    // Repsel Phase 1: a canonical-i32 local has NO `ctx.locals` entry — its
    // storage is the i32 slot tracked through `local_slot_reps` — so the
    // reuse guard must consider the rep map too, or a redeclaration would
    // re-run the allocation path and leave the local with two slots.
    //
    // A binding that lives in an enclosing activation reaches here too: the
    // async/generator state machine keeps a hoisted binding's declaration in
    // its state body, and in the step closure the binding is a capture (its
    // cell is the activation's). The declaration initializes that cell, the
    // same `LocalSet` store every write of the capture takes; a fresh slot
    // would shadow the cell the other states and closures read.
    //
    // A scalar-replaced binding is the exception. Its `ctx.locals` entry is
    // a dummy, and its fields live in `scalar_replaced` /
    // `scalar_replaced_arrays`, which every read resolves through first. A
    // second lowering of the same declaration, such as a loop region's G-body
    // after its F-body, must store into those slots again. Routing it through
    // `LocalSet` would heap-allocate into the dummy while the reads kept
    // loading the field slots, which only the first copy wrote, so they read
    // `undefined`. The scalar paths below reuse the existing slots.
    if local_is_bound(ctx, id) && !scalar_rebind(ctx, id, init) {
        // A birth table already bore this declaration's closure and stored it
        // in the binding's scope slot (`closure_births`). Record what the
        // store records; the binding is a preallocated cell, so its type
        // stays the cell's.
        if ctx.born_let == Some(id) {
            ctx.born_let = None;
            if let Some(init_expr) = init {
                ctx.tdz_boxes.remove(&id);
                crate::expr::note_born_local_write(ctx, id, init_expr);
            }
            return Ok(());
        }
        // #10048: materialize a missing continuation cell before its initializer.
        super::boxed_local_init::ensure_reused_box_is_initialized(ctx, id);
        if let Some(init_expr) = init {
            // The binding's OWN declaration ends its Temporal Dead Zone: the
            // reused-slot write below (plain, unchecked) overwrites any TAG_TDZ
            // sentinel with the real value.
            ctx.tdz_boxes.remove(&id);
            let set = perry_hir::Expr::LocalSet(id, Box::new(init_expr.clone()));
            // A region's plan names the original initializer (step 4b).
            let lowered = crate::expr::lower_expr(ctx, &set);
            lowered?;
            // #10488: a hoisted `var`'s real declaration reaches this branch
            // (#1803 predefine-then-declare) and returns before the
            // fresh-declaration path's `insert` runs, desyncing
            // `is_numeric_expr` from the `local_types` readers. Refresh here.
            //
            // #10727: but NOT when the storage is a box. A captured local
            // reaches this branch with no source redeclaration --
            // `PreallocateBoxes` registers the id up front -- and the refined
            // type then describes the VALUE while the slot holds a box
            // pointer, so reads lower as raw local loads instead of
            // `js_box_get_bits`: the declaring scope read `undefined` while a
            // closure over the same binding saw the real value. A hoisted
            // `var` is unboxed unless captured, so #10488 keeps its fix.
            if !ctx.boxed_vars.contains(&id) {
                ctx.local_types.insert(id, refined_ty.clone());
            }
        } else if ctx.tdz_boxes.remove(&id) {
            // No-init reuse (`let x;`) of a TDZ-seeded box must still end the
            // dead zone by clearing the sentinel to `undefined`; otherwise a
            // later legitimate read of `x` would wrongly throw.
            super::boxed_local_init::end_dead_zone(ctx, id)?;
        }
        return Ok(());
    }

    if let Some(init_expr) = init {
        let copied = match init_expr {
            perry_hir::Expr::LocalGet(source_id) if !ctx.boxed_vars.contains(&id) => {
                crate::expr::copy_pod_local(ctx, id, *source_id, &refined_ty)?
            }
            _ => None,
        };
        if let Some(copied) = copied {
            ctx.local_types.insert(id, refined_ty.clone());
            ctx.locals.insert(id, copied.materialized_slot.clone());
            ctx.pod_records.insert(id, copied);
            if ctx.module_globals.contains_key(&id) {
                let _ = crate::expr::materialize_pod_local(
                    ctx,
                    id,
                    MaterializationReason::PodMaterialization,
                )?;
            }
            return Ok(());
        }
        match crate::native_value::layout_decision_for_type(ctx, &refined_ty) {
            PodLayoutDecision::Layout(_)
                if ctx.boxed_vars.contains(&id) && !ctx.module_globals.contains_key(&id) =>
            {
                record_pod_rejection(
                    ctx,
                    id,
                    "boxed_capture_requires_js_object_storage".to_string(),
                );
            }
            PodLayoutDecision::Layout(layout) => {
                match crate::native_value::collect_pod_init_fields(ctx, init_expr, &layout)
                    .and_then(|fields| {
                        crate::native_value::validate_exact_init(&layout, &fields)?;
                        Ok(fields)
                    }) {
                    Ok(init_fields) => {
                        let data_slot = ctx
                            .func
                            .alloca_entry_bytes_aligned(layout.size, layout.alignment);
                        let materialized_slot = crate::expr::new_materialized_slot(ctx);
                        ctx.local_types.insert(id, refined_ty.clone());
                        ctx.locals.insert(id, materialized_slot.clone());

                        for ((_, value_expr), field) in
                            init_fields.fields.iter().zip(layout.fields.iter())
                        {
                            crate::expr::lower_and_store_initial_pod_field(
                                ctx, id, &data_slot, field, value_expr,
                            )?;
                        }

                        let lowered = LoweredValue {
                            semantic: SemanticKind::PodRecord,
                            rep: NativeRep::PodRecord {
                                layout_id: layout.layout_id.clone(),
                                size: layout.size,
                                alignment: layout.alignment,
                            },
                            llvm_ty: PTR,
                            value: data_slot.clone(),
                        };
                        ctx.record_lowered_value(
                            "PodRecordLiteralInit",
                            Some(id),
                            "pod_record_stack_alloc",
                            &lowered,
                            ValueRecord {
                                bounds_state: None,
                                alias_state: None,
                                materialization_reason: None,
                                emitted_inbounds: false,
                                emitted_noalias: false,
                                notes: vec![
                                    format!("layout_id={}", layout.layout_id),
                                    "endian=native".to_string(),
                                    "packing=c".to_string(),
                                ],
                            },
                        );
                        if let Some(record) = ctx.native_rep_records.last_mut() {
                            record.pod_layout = Some(layout.clone());
                        }
                        ctx.pod_records.insert(
                            id,
                            PodLocal {
                                layout,
                                data_slot,
                                materialized_slot,
                            },
                        );
                        if ctx.module_globals.contains_key(&id) {
                            let _ = crate::expr::materialize_pod_local(
                                ctx,
                                id,
                                MaterializationReason::PodMaterialization,
                            )?;
                        }
                        return Ok(());
                    }
                    Err(reason) => record_pod_rejection(ctx, id, reason),
                }
            }
            PodLayoutDecision::Rejected(reason) => record_pod_rejection(ctx, id, reason),
            PodLayoutDecision::NotPod => {}
        }
    }

    // Keep non-escaping uppercase results virtual for fused consumers while
    // snapshotting the receiver against later source-local writes.
    if let Some(
        perry_hir::Expr::Call { callee, args, .. }
        | perry_hir::Expr::RegionCall { callee, args, .. },
    ) = init
        && ctx.fusible_uppercase_locals.contains(&id)
        && args.is_empty()
        && matches!(
            callee.as_ref(),
            perry_hir::Expr::PropertyGet { object, property, .. }
                if is_string_expr(ctx, object) && property == "toUpperCase"
        )
    {
        let perry_hir::Expr::PropertyGet { object, .. } = callee.as_ref() else {
            unreachable!();
        };
        let source = lower_expr(ctx, object)?;
        let source_slot = ctx.func.alloca_entry(DOUBLE);
        // See the array-element slots below: the root bind is hoisted to
        // function entry, so this alloca is a live root before the store
        // below runs. Give it a decodable `undefined` first.
        let source_undef =
            crate::nanbox::double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
        ctx.func
            .entry_allocas_push_store(DOUBLE, &source_undef, &source_slot);
        ctx.block().store(DOUBLE, &source, &source_slot);
        // #6968: the whole point of capturing the receiver here is that the
        // source local may be overwritten afterwards — at which moment this
        // alloca holds the ONLY reference to that string, across every
        // collection until the fused consumer reads it. Same unrooted-alloca
        // hole as the object/array field slots below.
        crate::expr::root_scalar_replaced_slot(ctx, &source_slot, object);
        let dummy_slot = ctx.func.alloca_entry(DOUBLE);
        let undef = crate::nanbox::double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
        ctx.func
            .entry_allocas_push_store(DOUBLE, &undef, &dummy_slot);
        ctx.scalar_replaced_uppercase_sources
            .insert(id, source_slot);
        ctx.local_types.insert(id, refined_ty);
        ctx.locals.insert(id, dummy_slot);
        return Ok(());
    }

    // Scalar replacement: a literal-separator split whose result only has
    // small constant-index reads does not need an ArrayHeader or unobserved
    // substring allocations. The escape collector admits this exact shape and
    // rejects `.length`, mutation, captures, and dynamic indices.
    if let Some(
        perry_hir::Expr::Call { callee, args, .. }
        | perry_hir::Expr::RegionCall { callee, args, .. },
    ) = init
        && ctx.non_escaping_arrays.contains_key(&id)
        && is_scalar_split(ctx, callee, args)
    {
        let perry_hir::Expr::PropertyGet { object, .. } = callee.as_ref() else {
            unreachable!();
        };
        let used_indices = ctx
            .non_escaping_array_used_indices
            .get(&id)
            .cloned()
            .unwrap_or_default();
        let slot_count = used_indices
            .iter()
            .max()
            .map_or(0usize, |index| *index as usize + 1);
        let existing = ctx.scalar_replaced_arrays.get(&id).cloned();
        let mut slots = Vec::with_capacity(slot_count);
        for i in 0..slot_count {
            let slot = scalar_slot(ctx, existing.as_ref().and_then(|v| v.get(i)));
            slots.push(slot);
        }

        let uppercase_source_slot = match object.as_ref() {
            perry_hir::Expr::LocalGet(id) => ctx.scalar_replaced_uppercase_sources.get(id).cloned(),
            _ => None,
        };
        let receiver_box = if let Some(source_slot) = &uppercase_source_slot {
            ctx.block().load(DOUBLE, source_slot)
        } else {
            lower_expr(ctx, object)?
        };
        let delimiter_box = lower_expr(ctx, &args[0])?;
        let receiver = {
            let blk = ctx.block();
            unbox_str_handle(blk, &receiver_box)
        };
        let delimiter = {
            let blk = ctx.block();
            unbox_str_handle(blk, &delimiter_box)
        };
        let length_only_indices = ctx
            .non_escaping_array_length_only_indices
            .get(&id)
            .cloned()
            .unwrap_or_default();
        debug_assert!(
            uppercase_source_slot.is_none()
                || used_indices
                    .iter()
                    .all(|index| length_only_indices.contains(index)),
            "virtual uppercase split may only feed direct part-length reads"
        );
        let mut length_slots = std::collections::HashMap::new();
        for index in used_indices {
            if length_only_indices.contains(&index) {
                let runtime_fn = if uppercase_source_slot.is_some() {
                    "js_string_to_upper_case_split_part_utf16_length"
                } else {
                    "js_string_split_part_utf16_length"
                };
                let length = ctx.block().call(
                    DOUBLE,
                    runtime_fn,
                    &[
                        (I64, &receiver),
                        (I64, &delimiter),
                        (I32, &index.to_string()),
                    ],
                );
                let length_slot = ctx.func.alloca_entry(DOUBLE);
                ctx.block().store(DOUBLE, &length, &length_slot);
                length_slots.insert(index, length_slot);
            } else {
                let value = ctx.block().call(
                    DOUBLE,
                    "js_string_split_part_value",
                    &[
                        (I64, &receiver),
                        (I64, &delimiter),
                        (I32, &index.to_string()),
                    ],
                );
                let part_slot = slots[index as usize].clone();
                ctx.block().store(DOUBLE, &value, &part_slot);
                // #6968: `js_string_split_part_value` hands back a fresh
                // heap string whose only reference is this alloca. There
                // is no HIR expression to gate on — the value is
                // synthesized by codegen — and it is always a string.
                crate::expr::root_scalar_replaced_slot_unconditional(ctx, &part_slot);
            }
        }
        ctx.scalar_replaced_arrays.insert(id, slots);
        if !length_slots.is_empty() {
            ctx.scalar_replaced_split_part_lengths
                .insert(id, length_slots);
        }
        let actual = perry_hir::types::Type::Array(Box::new(perry_hir::types::Type::Any));
        ctx.local_types
            .insert(id, replaced_type(refined_ty, actual));
        if !ctx.locals.contains_key(&id) {
            let dummy_slot = ctx.func.alloca_entry(DOUBLE);
            ctx.locals.insert(id, dummy_slot);
        }
        return Ok(());
    }

    // Scalar replacement: if this Let binds a non-escaping array
    // literal, skip the heap allocation entirely. Each element gets
    // its own stack alloca; constant-index reads in the Let's scope
    // load directly from the corresponding slot. See the
    // `collect_non_escaping_arrays` pass in collectors.rs for the
    // escape criteria.
    if let Some(literal @ perry_hir::Expr::Array(elements, _)) = init
        && ctx.non_escaping_arrays.contains_key(&id)
    {
        let n = elements.len();
        let mut slots: Vec<String> = Vec::with_capacity(n);
        // Initialize to `undefined` in the entry block, like the
        // object-literal field slots below. `root_scalar_replaced_slot`
        // binds a pointer-capable element's alloca as a GC root once at
        // function entry, which makes the collector dereference it from
        // entry onward — before the element store runs, and on paths where
        // it never runs at all. An uninitialized alloca would feed the
        // root-word decoder stack garbage.
        let existing = ctx.scalar_replaced_arrays.get(&id).cloned();
        for i in 0..n {
            let slot = scalar_slot(ctx, existing.as_ref().and_then(|v| v.get(i)));
            slots.push(slot);
        }
        // Evaluate each element expression first; store the
        // result into its slot. Order matches source, so any
        // side effects stay observable in the same sequence the
        // heap-allocating path would have produced.
        let used_indices = ctx
            .non_escaping_array_used_indices
            .get(&id)
            .cloned()
            .unwrap_or_default();
        for (i, elem) in elements.iter().enumerate() {
            let index_is_observed = used_indices.contains(&(i as u32));
            // SNAP census: the element's parent is the literal.
            let unused = !index_is_observed
                && crate::expr::snap_env_site::operand_of(ctx, literal, |ctx| {
                    lower_unused_expr(ctx, elem)
                })?;
            if unused {
                continue;
            }
            let v =
                crate::expr::snap_env_site::operand_of(ctx, literal, |ctx| lower_expr(ctx, elem))?;
            ctx.block().store(DOUBLE, &v, &slots[i]);
            // #6968: same rooting hole as the object-literal fields —
            // the element alloca is the only reference to a heap value
            // stored here, and no HIR local names it.
            let elem_slot = slots[i].clone();
            crate::expr::root_scalar_replaced_slot(ctx, &elem_slot, elem);
            let lowered = LoweredValue {
                semantic: SemanticKind::JsValue,
                rep: NativeRep::JsValue,
                llvm_ty: DOUBLE,
                value: v,
            };
            ctx.record_lowered_value_with_access_mode(
                "ScalarArrayLiteralInit",
                Some(id),
                "scalar_array_element_store",
                &lowered,
                AccessRecord {
                    bounds_state: None,
                    alias_state: None,
                    access_mode: None,
                    materialization_reason: None,
                    emitted_inbounds: false,
                    emitted_noalias: false,
                    notes: vec![format!("index={}", i)],
                },
            );
        }
        ctx.scalar_replaced_arrays.insert(id, slots);

        // Register the local's type + a dummy slot so any surviving
        // LocalGet (e.g. debug instrumentation, unrecognized
        // expression shapes the collector conservatively rejected)
        // still resolves; the actual scalar-replaced reads short-
        // circuit before hitting this slot.
        let actual = perry_hir::types::Type::Array(Box::new(perry_hir::types::Type::Any));
        ctx.local_types
            .insert(id, replaced_type(refined_ty, actual));
        if !ctx.locals.contains_key(&id) {
            let dummy_slot = ctx.func.alloca_entry(DOUBLE);
            ctx.locals.insert(id, dummy_slot);
        }
        return Ok(());
    }

    // Scalar replacement: if this Let binds a non-escaping object
    // literal, skip the heap allocation entirely. One alloca per
    // unique field; PropertyGet/Set already resolve through
    // `ctx.scalar_replaced`, so no additional read path is needed.
    // See `collect_non_escaping_object_literals` in collectors.rs.
    if let Some(literal @ perry_hir::Expr::Object(props)) = init
        && let Some(field_order) = ctx.non_escaping_object_literals.get(&id).cloned()
    {
        let existing = ctx.scalar_replaced.get(&id).cloned();
        let mut field_slots: std::collections::HashMap<String, String> =
            std::collections::HashMap::with_capacity(field_order.len());
        for fname in &field_order {
            let slot = scalar_slot(ctx, existing.as_ref().and_then(|m| m.get(fname)));
            field_slots.insert(fname.clone(), slot);
        }

        // Evaluate and store each property expression in source
        // order — duplicate keys naturally do last-write-wins
        // because they share a slot. Side effects of each value
        // expression stay observable in declaration order.
        let used_fields = ctx
            .non_escaping_object_literal_used_fields
            .get(&id)
            .cloned()
            .unwrap_or_default();
        for (key, value_expr) in props {
            // SNAP census: the field value's parent is the literal.
            let unused = !used_fields.contains(key)
                && crate::expr::snap_env_site::operand_of(ctx, literal, |ctx| {
                    lower_unused_expr(ctx, value_expr)
                })?;
            if unused {
                continue;
            }
            let v = crate::expr::snap_env_site::operand_of(ctx, literal, |ctx| {
                lower_expr(ctx, value_expr)
            })?;
            if let Some(slot) = field_slots.get(key).cloned() {
                ctx.block().store(DOUBLE, &v, &slot);
                // #6968: the field alloca is this heap value's only
                // reference — there is no object for #6951/#6972's
                // handle rooting to cover — so bind it as a precise root.
                crate::expr::root_scalar_replaced_slot(ctx, &slot, value_expr);
                let lowered = LoweredValue {
                    semantic: SemanticKind::JsValue,
                    rep: NativeRep::JsValue,
                    llvm_ty: DOUBLE,
                    value: v,
                };
                ctx.record_lowered_value_with_access_mode(
                    "ScalarObjectLiteralInit",
                    Some(id),
                    "scalar_object_field_store",
                    &lowered,
                    AccessRecord {
                        bounds_state: None,
                        alias_state: None,
                        access_mode: None,
                        materialization_reason: None,
                        emitted_inbounds: false,
                        emitted_noalias: false,
                        notes: vec![format!("field={}", key)],
                    },
                );
            }
        }

        ctx.scalar_replaced.insert(id, field_slots);

        // Register type + dummy slot so any surviving LocalGet
        // (conservative collector rejects are possible) resolves
        // — the scalar-replaced PropertyGet/Set paths short-
        // circuit before loading this slot.
        let actual = perry_hir::types::Type::Object(Default::default());
        ctx.local_types
            .insert(id, replaced_type(refined_ty, actual));
        if !ctx.locals.contains_key(&id) {
            let dummy_slot = ctx.func.alloca_entry(DOUBLE);
            ctx.locals.insert(id, dummy_slot);
        }
        return Ok(());
    }

    if super::let_scalar_new::try_lower_scalar_replaced_new(ctx, id, name, init, &refined_ty)? {
        return Ok(());
    }

    // CRITICAL: register the local's storage BEFORE lowering
    // the init expression. Self-recursive closures (`let f = (n)
    // => f(n-1) ...`) reference the let-bound name from inside
    // their own body, and the closure's auto-capture pass needs
    // to find the slot or global. Lowering the init first means
    // the body sees `LocalGet(7)` with no entry in ctx.locals.
    //
    // For module globals we register first, then lower init,
    // then store. Same for stack-local lets.
    if let Some(global_name) = ctx.module_globals.get(&id).cloned() {
        ctx.local_types.insert(id, refined_ty.clone());
        // A function binding initialized at link time already holds its
        // function, or whatever a cycle partner made the module assign since.
        if let Some(perry_hir::Expr::FuncRef(func)) = init
            && ctx
                .strings
                .link_function_bindings
                .get(&id)
                .is_some_and(|(linked, _, _)| linked == func)
        {
            return Ok(());
        }
        if let Some(init_expr) = init {
            let v = lower_expr_with_expected_type(ctx, init_expr, Some(&refined_ty))?;
            // R-NUM-GLOBAL: the declarator is a store of the binding.
            let v = crate::codegen::facts_number_locals::accept_let_value(ctx, id, init_expr, v);
            let g_ref = format!("@{}", global_name);
            emit_root_nanbox_store_for_expr(ctx, &v, &g_ref, init_expr);

            // Buffer data-pointer slot: when the HIR facts identify a fresh
            // immutable u8 buffer, pre-compute the data base pointer (handle +
            // 8, past BufferHeader) and store it in a ptr alloca.
            // Uint8ArrayGet/Set then uses `getelementptr inbounds` from this
            // pointer instead of the inttoptr chain.
            if ctx.known_noalias_buffer_locals.contains(&id) {
                register_noalias_buffer_view(ctx, id, init_expr, &v);
            }
            if let Some(source_id) = buffer_local_alias_source(init_expr) {
                crate::expr::alias_buffer_view_slot(
                    ctx,
                    id,
                    source_id,
                    MaterializationReason::UnknownAlias,
                );
            }
        }
        return Ok(());
    }
    // Boxed local: allocate a heap box and store its pointer
    // in the slot. `LocalGet` / `LocalSet` / `Update` on this
    // id all dereference through the box. See `boxed_vars` on
    // FnCtx for why this exists.
    //
    // CRITICAL: register the local's slot BEFORE lowering the
    // init expression — same as the non-boxed path. Self-
    // recursive closures (`let fib = (n) => fib(n-1)`) need
    // to find the slot during their capture pass. Without
    // this, the capture reads 0.0 from the soft fallback
    // instead of the box pointer.
    if ctx.boxed_vars.contains(&id) {
        // Issue #569: if `Stmt::PreallocateBoxes` already alloca'd
        // a slot+box for this id at function-body entry, skip the
        // fresh alloc and just `js_box_set_bits` the init value into
        // the existing box. The slot is already registered in
        // `ctx.locals` from the prealloc pass.
        if ctx.prealloc_boxes.contains(&id) {
            ctx.local_types.insert(id, refined_ty.clone());
            if let Some(init_expr) = init {
                let slot_clone = ctx.locals[&id].clone();
                let blk = ctx.block();
                let bptr = blk.load(I64, &slot_clone);
                if crate::expr::is_compiler_private_async_i32_control_local(ctx, id) {
                    let init_i32 = crate::expr::lower_i32_control_store_value(ctx, init_expr)?;
                    crate::expr::store_async_i32_control_cell(ctx, &bptr, &init_i32);
                } else if crate::expr::is_compiler_private_async_i1_control_local(ctx, id) {
                    let init_i1 = crate::expr::lower_i1_control_store_value(ctx, init_expr)?;
                    crate::expr::store_async_i1_control_cell(ctx, &bptr, &init_i1);
                } else {
                    let init_val =
                        lower_expr_with_expected_type(ctx, init_expr, Some(&refined_ty))?;
                    let init_bits = ctx.block().bitcast_double_to_i64(&init_val);
                    let bptr = ctx.block().load(I64, &slot_clone);
                    ctx.block().call_void(
                        "js_box_set_bits",
                        &[(crate::types::I64, &bptr), (I64, &init_bits)],
                    );
                }
            } else if ctx.tdz_boxes.contains(&id) {
                // TDZ box with a no-init declaration (`let x;`): the box was
                // seeded with TAG_TDZ at scope entry; running the declaration
                // ends the dead zone by initializing the binding to
                // `undefined`. Without this the sentinel would survive and a
                // later legitimate read of `x` would wrongly throw.
                super::boxed_local_init::end_dead_zone(ctx, id)?;
            }
            return Ok(());
        }
        // Slot must live in the entry block — closures from sibling
        // branches may capture this id later, and an alloca placed
        // here would not dominate those branches' loads.
        let slot = ctx.func.alloca_entry(I64);
        // perry#4926 (source bug behind the #4898 SIGBUS): the alloca
        // dominates every use, but the store of the box pointer below
        // only runs when this `Let` executes. A boxed read/write on a
        // path that skips the Let (sibling-branch closure capture,
        // switch fallthrough, hoisted-`var` use in a minified function)
        // loads an uninitialized slot — LLVM folds that load to `undef`
        // and regalloc substitutes whatever register happens to be live,
        // handing `js_box_set_bits`/`js_box_get_bits` an arbitrary "plausible"
        // pointer. Initialize the raw-pointer home to null in the entry
        // block so skipped-init paths read a defined empty cell. JSValue
        // sentinels belong in the cell's value, not its pointer home.
        ctx.func.entry_allocas_push_store(I64, "0", &slot);
        // Step 1: allocate the box (#10464: released by this frame).
        let box_ptr = super::boxed_frame_release::mint_frame_cell(
            ctx,
            &slot,
            "js_box_alloc_bits",
            &[(I64, crate::nanbox::TAG_UNDEFINED_I64)],
        );
        super::record_boxed_slot_js_value_bits(ctx, id, &box_ptr, "boxed_let.box_ptr_slot");
        ctx.ready_cell_roots.note_stored(id);
        // Step 2: register BEFORE lowering init.
        ctx.locals.insert(id, slot);
        ctx.local_types.insert(id, refined_ty.clone());
        crate::expr::emit_shadow_slot_bind_for_local(ctx, id);
        // Step 3: lower init and store into the box.
        if let Some(init_expr) = init {
            let init_val = lower_expr_with_expected_type(ctx, init_expr, Some(&refined_ty))?;
            // Read the box pointer back from the slot and
            // js_box_set_bits the real init value.
            let slot_clone = ctx.locals[&id].clone();
            let blk = ctx.block();
            let bptr = blk.load(I64, &slot_clone);
            let init_bits = blk.bitcast_double_to_i64(&init_val);
            blk.call_void(
                "js_box_set_bits",
                &[(crate::types::I64, &bptr), (I64, &init_bits)],
            );
        }
        return Ok(());
    }
    // Re-declaration of an already-canonical local: `var n, l = lr[off]`
    // hoisting lowers as TWO `Stmt::Let`s for the same id (an `undefined`
    // seed, then the real init). The first Let selected canonical-i32
    // storage; the second must route its init into the SAME canonical slot —
    // falling through to the plain path would allocate a double slot that
    // shadows the canonical one (reads through `local_slot_reps` would see a
    // stale 0). Mirrors the canonical branch's init lowering exactly.
    //
    // Phase 3a: canonical-Str locals are NOT routed here — their storage is
    // the ordinary `ctx.locals` double slot, so a re-declaration must take
    // exactly the pre-phase plain path below (`local_rep_is_canonical_i32`
    // is false for `SlotRep::Str`).
    // INT64D: a local the facts give `I64` lives in an i64 slot, its only
    // storage (`expr::int64_local`); a re-declaration stores into the same.
    if crate::expr::int64_local::lower_let(ctx, id, init)? {
        ctx.local_types.insert(id, refined_ty.clone());
        return Ok(());
    }
    if crate::expr::local_rep_is_canonical_i32(ctx, id) {
        if let Some(init_expr) = init {
            let i32_slots = ctx.i32_counter_slots.clone();
            let flat_ca = ctx.flat_const_arrays.clone();
            let ara = ctx.array_row_aliases.clone();
            let int_locals = ctx.integer_locals.clone();
            // Check mode witnesses a proven int32 local's stores on the
            // double path (`facts_int32_locals::checked`).
            if !crate::codegen::facts_int32_locals::checked(ctx, id)
                && (crate::expr::selection_lowers_as_i32(ctx, init_expr)
                    || crate::expr::can_lower_expr_as_i32(
                        init_expr,
                        I32LoweringFacts {
                            i32_slots: &i32_slots,
                            flat_const_arrays: &flat_ca,
                            array_row_aliases: &ara,
                            integer_locals: &int_locals,
                            const_number_locals: &ctx.const_number_locals,
                            clamp3_fns: ctx.clamp3_functions,
                            clamp_u8_fns: ctx.clamp_u8_functions,
                            integer_returning_fns: ctx.integer_returning_functions,
                            i32_identity_fns: ctx.i32_identity_functions,
                            unsigned_locals: ctx.unsigned_i32_locals,
                        },
                    ))
            {
                let v_i32 = crate::expr::lower_expr_as_i32(ctx, init_expr)?;
                let slot = ctx
                    .i32_counter_slots
                    .get(&id)
                    .cloned()
                    .expect("canonical local must have an i32 slot");
                ctx.block().store(I32, &v_i32, &slot);
            } else {
                let v = lower_expr_with_expected_type(ctx, init_expr, Some(&refined_ty))?;
                crate::expr::store_canonical_local_from_double(ctx, id, &v, Some(init_expr));
            }
        }
        return Ok(());
    }
    // Int32 eligibility (issue #48 / #436 / repsel Phase 1). Computed BEFORE
    // any storage is allocated so the canonical-i32 path can skip the double
    // slot entirely. See the block comments below (kept at their historical
    // position) for the full gate rationale.
    let init_in_i32_range = match init {
        Some(perry_hir::Expr::Integer(n)) => i32::try_from(*n).is_ok(),
        _ => true, // non-Integer init: writes will always go via i32-coercing paths
    };
    let is_unsigned_i32_local = ctx.unsigned_i32_locals.contains(&id);
    let i32_safe_local = ctx.index_used_locals.contains(&id)
        || ctx.strictly_i32_bounded_locals.contains(&id)
        || is_unsigned_i32_local;
    let needs_i32_slot = (ctx.integer_locals.contains(&id) || is_unsigned_i32_local)
        && i32_safe_local
        && init_in_i32_range
        && !matches!(refined_ty, perry_hir::types::Type::BigInt)
        && !ctx.boxed_vars.contains(&id)
        && !ctx.module_globals.contains_key(&id)
        && !ctx.i32_counter_slots.contains_key(&id);

    // Representation-selection Phase 1: for an eligible local in a context
    // that allows it, the i32 slot IS the canonical (and only) storage — no
    // double slot, no dual writes, no shadow-stack GC binding. Excluded (stay
    // on the parallel-shadow / boxed model): closure-referenced locals (the
    // capture machinery snapshots the double slot), flat-const row aliases
    // (array-valued), and async/generator contexts (gated at FnCtx build).
    // See `expr/slot_rep.rs` for the mechanism and range-soundness audit.
    //
    // Canonical-only safety terms. The parallel-shadow gate (`needs_i32_slot`
    // above) is deliberately NOT widened by either, so the flag-off model stays
    // exactly the pre-phase one.
    //
    // * `int_valued_ta_locals` (#6898): every write i32-producing or an int-kind
    //   TA read, every observation ToInt32-coercing — which makes canonical-i32
    //   storage output-invariant with the NaN-safe entry conversion.
    // * `loop_bounded_i32_locals` (#7110/#7123): either a monotone induction
    //   variable whose whole reachable interval is a pair of compile-time i32
    //   constants, or an accumulator whose entry magnitude plus every bounded
    //   loop trip count times every bounded step magnitude fits i32. This term
    //   admits both a plain `for (let i = 0; i < 1000000; i++)` counter and a
    //   soundly bounded `sum = sum + 1`; neither satisfies `index_used_locals`
    //   or `strictly_i32_bounded_locals`. See the collector for the proof and
    //   the deliberately small accepted step-expression set.
    let canonical_safe_local = i32_safe_local
        || ctx.native_facts.int_valued_ta_locals().contains(&id)
        || ctx.native_facts.loop_bounded_i32_locals().contains(&id);
    // "Should we?" is the whole-program facts' answer (`internals/representation.md`
    // §3, P1; `codegen/facts_rep.rs`): a local they cover takes an i32
    // slot exactly when they give it `I32`, which carries int demand (an
    // index, a bitwise operand, `Math.imul` reached along copies). A counter
    // that only feeds double arithmetic (#7128, `15_mandelbrot`) is `F64`
    // there and stays out. A local the facts do not cover keeps the
    // collectors' value proof.
    let facts_rep = crate::codegen::facts_rep::local(ctx, id);
    let no_int_demand = !matches!(facts_rep, None | Some(crate::codegen::FactsRep::I32));
    // Split into the VALUE-level proof and the CONTEXT gate so a context-level
    // exclusion can be reported (#7106). `canonical_i32` is the conjunction, so
    // selection behaviour is unchanged.
    // A local the facts give `I32` is proven int32 (never -0) on every
    // write by the whole-program interval: that proof is the value-level
    // admission, and the per-function collectors' proofs are not needed.
    let facts_i32 = matches!(facts_rep, Some(crate::codegen::FactsRep::I32));
    let collectors_value_proof = (ctx.integer_locals.contains(&id) || is_unsigned_i32_local)
        && canonical_safe_local
        && !no_int_demand
        && init_in_i32_range;
    let canonical_i32_value_eligible = (facts_i32 || collectors_value_proof)
        && !matches!(refined_ty, perry_hir::types::Type::BigInt)
        && !ctx.boxed_vars.contains(&id)
        && !ctx.module_globals.contains_key(&id)
        && !ctx.i32_counter_slots.contains_key(&id)
        && !ctx.repsel_closure_ref_locals.contains(&id)
        && !ctx.array_row_aliases.contains_key(&id);
    let canonical_i32 = canonical_i32_value_eligible && ctx.repsel_context_allows_canonical_i32;
    // #7106: name the rule for every PROVEN-INTEGER local that stayed boxed.
    //
    // A local that satisfied every value-level rule and lost only to the
    // context used to produce no report entry at all, which is
    // indistinguishable from "no candidate existed" — the exact ambiguity the
    // promotion census was built to remove, one stage upstream. So did a local
    // that failed a value-level rule: the analysis had a proof obligation and a
    // verdict, and the report threw the verdict away.
    //
    // Scoped to `integer_locals ∪ unsigned_i32_locals` — locals Perry has
    // already PROVEN integer-valued — so this reports near-misses, not every
    // binding in the program.
    if !canonical_i32
        && (ctx.integer_locals.contains(&id) || is_unsigned_i32_local)
        && !ctx.i32_counter_slots.contains_key(&id)
        && crate::expr::canonical_i32_locals_enabled()
        && crate::opt_report::enabled()
    {
        crate::expr::deny_canonical_i32(
            ctx,
            id,
            name,
            crate::expr::CanonicalI32Denial {
                // Ordered most- to least-actionable; the FIRST failing rule is
                // the one reported, so a local with two problems names the one
                // worth fixing first.
                bigint: matches!(refined_ty, perry_hir::types::Type::BigInt),
                init_out_of_range: !init_in_i32_range,
                boxed_var: ctx.boxed_vars.contains(&id),
                module_global: ctx.module_globals.contains_key(&id),
                closure_referenced: ctx.repsel_closure_ref_locals.contains(&id),
                array_row_alias: ctx.array_row_aliases.contains_key(&id),
                not_index_used_or_bounded: !canonical_safe_local,
                no_i32_consuming_use: no_int_demand,
                context: ctx.repsel_context_denial,
            },
        );
    }
    if canonical_i32 {
        let rep = if is_unsigned_i32_local {
            crate::expr::SlotRep::U32
        } else {
            crate::expr::SlotRep::I32
        };
        // Entry-block alloca, zero-initialized: a branch-skipped `Let` (switch
        // fallthrough, hoisted `var`) reads 0 — identical to the parallel-
        // shadow model, whose reads already preferred the 0-seeded i32 slot.
        let i32_slot = ctx.func.alloca_entry(I32);
        ctx.func.entry_allocas_push_store(I32, "0", &i32_slot);
        ctx.i32_counter_slots.insert(id, i32_slot.clone());
        ctx.local_slot_reps.insert(id, rep);
        ctx.local_types.insert(id, refined_ty.clone());
        crate::expr::note_canonical_local(ctx, id, name, rep, true);
        if let Some(init_expr) = init {
            let i32_slots = ctx.i32_counter_slots.clone();
            let flat_ca = ctx.flat_const_arrays.clone();
            let ara = ctx.array_row_aliases.clone();
            let int_locals = ctx.integer_locals.clone();
            // Check mode witnesses a proven int32 local's stores on the
            // double path (`facts_int32_locals::checked`).
            if !crate::codegen::facts_int32_locals::checked(ctx, id)
                && (crate::expr::selection_lowers_as_i32(ctx, init_expr)
                    || crate::expr::can_lower_expr_as_i32(
                        init_expr,
                        I32LoweringFacts {
                            i32_slots: &i32_slots,
                            flat_const_arrays: &flat_ca,
                            array_row_aliases: &ara,
                            integer_locals: &int_locals,
                            const_number_locals: &ctx.const_number_locals,
                            clamp3_fns: ctx.clamp3_functions,
                            clamp_u8_fns: ctx.clamp_u8_functions,
                            integer_returning_fns: ctx.integer_returning_functions,
                            i32_identity_fns: ctx.i32_identity_functions,
                            unsigned_locals: ctx.unsigned_i32_locals,
                        },
                    ))
            {
                // i32-native init: compute directly in i32, single store.
                let v_i32 = crate::expr::lower_expr_as_i32(ctx, init_expr)?;
                ctx.block().store(I32, &v_i32, &i32_slot);
            } else {
                // Boxed init entering the i32 slot: NaN-safe conversion (the
                // #6898 trap — an OOB int-typed-array read is a NaN-boxed
                // `undefined`; raw fptosi of it is poison on x86-64).
                let v = lower_expr_with_expected_type(ctx, init_expr, Some(&refined_ty))?;
                crate::expr::store_canonical_local_from_double(ctx, id, &v, Some(init_expr));
            }
        }
        if !mutable
            && let Some(value) = init.and_then(|expr| match expr {
                perry_hir::Expr::Integer(value) => Some(*value as f64),
                perry_hir::Expr::Number(value) if value.is_finite() => Some(*value),
                _ => None,
            })
        {
            ctx.const_number_locals.insert(id, value);
        }
        return Ok(());
    }

    // Representation-selection Phase 3a: canonical-Str selection
    // (tagged-at-rest). Unlike canonical-i32, this does NOT change storage:
    // the local keeps the ordinary `ctx.locals` double slot allocated below,
    // its shadow-slot GC binding, and every alias/refcount demote — the
    // NaN-box string bits at rest ARE the canonical representation. The rep
    // entry is a compile-time proof consumed by the string-op lowerings
    // (`+=` self-append, `.length`, `===`/`<`, `charCodeAt`-family), which
    // tag-dispatch on the slot bits inline instead of routing operands
    // through `js_get_string_pointer_unified`. See `expr/slot_rep.rs`.
    // Value-level proof and context gate split, as for canonical-i32 (#7106).
    let canonical_str_value_eligible = matches!(
        refined_ty,
        perry_hir::types::Type::String | perry_hir::types::Type::StringLiteral(_)
    ) && !ctx.local_slot_reps.contains_key(&id)
        && !ctx.boxed_vars.contains(&id)
        && !ctx.module_globals.contains_key(&id)
        && !ctx.repsel_closure_ref_locals.contains(&id)
        && !ctx.repsel_str_ineligible_locals.contains(&id)
        && !ctx.i32_counter_slots.contains_key(&id);
    let canonical_str = canonical_str_value_eligible && ctx.repsel_context_allows_canonical_str;
    if canonical_str_value_eligible
        && !canonical_str
        && crate::expr::canonical_str_locals_enabled()
        && let Some(rule) = ctx.repsel_context_denial
    {
        crate::expr::deny_canonical_context(ctx, id, name, rule, crate::expr::SlotRep::Str);
    }
    if canonical_str {
        ctx.local_slot_reps.insert(id, crate::expr::SlotRep::Str);
        // The selection rests on the static type; the report's `string` needs
        // the value itself (a user `toString` returns anything).
        let proven =
            init.is_some_and(|e| crate::type_analysis::string_value_is_runtime_guaranteed(ctx, e));
        crate::expr::note_canonical_local(ctx, id, name, crate::expr::SlotRep::Str, proven);
        // Fall through: storage, init lowering, aliasing demotes, and GC
        // binding are exactly the plain path's.
    }

    // Slot must live in the entry block — see the boxed-var case
    // above. Putting allocas inside an `if` arm causes verifier
    // failures the moment a closure in another branch captures
    // this local, because the alloca block doesn't dominate the
    // closure-capture site.
    let slot = ctx.func.alloca_entry(DOUBLE);
    // Initialize to TAG_UNDEFINED so that if a try/catch path
    // skips the real init, reads from this slot produce undefined
    // (which runtime functions handle safely) rather than 0.0
    // (which looks like a null pointer when NaN-unboxed).
    {
        let undef = crate::nanbox::double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
        ctx.func.entry_allocas_push_store(DOUBLE, &undef, &slot);
    }
    ctx.locals.insert(id, slot.clone());
    ctx.local_types.insert(id, refined_ty.clone());
    if !mutable && let Some(init_expr) = init {
        crate::expr::enable_persistent_shadow_slot_for_array_alias(ctx, id, init_expr);
    }
    // Int32 specialization (issue #48): if this local qualifies as
    // integer-valued (all writes are `| 0` / `>>> 0` / bitwise / int
    // literal / ++/--), allocate a parallel i32 slot. Update/LocalSet
    // mirror writes to it; IndexGet and hot-loop consumers prefer it
    // over the double slot — skipping the `fadd → fcvtzs → scvtf`
    // round-trip per iteration of `sum = (sum + i) | 0`.
    //
    // Only fire on `mutable` locals: an immutable `const SEED = 0xDEAD_BEEF`
    // never benefits from i32 specialization (no per-iteration cost), and
    // its initializer may legitimately exceed i32 range (e.g. 0x9E3779B9
    // = 2654435769 > INT32_MAX) — fptosi'ing it saturates to INT32_MAX
    // and silently corrupts every read of the i32 slot. Mutable locals
    // are always written through paths we control (Update, `(expr) | 0`)
    // which produce in-range int32 values per JS ToInt32 semantics.
    // (`init_in_i32_range` is computed once, above the canonical-i32 branch.)
    // Issue #140 follow-up + #435 fix: gate the Let-site i32
    // shadow on `index_used_locals` (with transitive closure —
    // see `collect_index_used_locals` in collectors.rs).  The
    // original v0.5.164 gate dropped the shadow for image-
    // convolution's transitively-index-used locals (`xx → idx
    // → array[idx]`) because the analysis was direct-only; the
    // comment said dropping the gate was "fine" because
    // `is_int32_producing_expr` would keep the right locals
    // off the shadow path.  That claim was wrong:
    // `is_int32_producing_expr` accepts `Add | Sub | Mul`
    // over int-stable operands, so pure accumulators like
    // `let sum = 0; for (...) sum = sum + compute(i)` (the
    // canonical 14_closure shape) ended up with an i32 shadow
    // whose reads truncated 64-bit sums to 32-bit signed
    // integers — silent-correctness bug, exit 0, no
    // diagnostics.  The gate-with-transitive-closure restores
    // both invariants: image_conv's chain stays on the i32
    // path (xx is transitively index-used through idx), and
    // accumulators that never reach an array index stay off
    // it.
    //
    // Drop the `*mutable` gate: immutable integer-stable Lets
    // also benefit from an i32 shadow when they participate in
    // an integer-arithmetic chain (`const row = yy * W;` then
    // `idx = (row + xx) * 3` in a hot inner loop). The
    // saturation concern in the original v0.5.164 comment was
    // about `const SEED = 0x9E3779B9 >>> 0` whose value
    // exceeds INT32_MAX — but that's a u32 (`>>> 0`), and
    // `>>> 0` is intentionally not seeded into signed integer_locals
    // (see collect_integer_let_ids). Mutable u32 recurrences are handled
    // separately through unsigned_i32_locals so ordinary JS reads use
    // `uitofp` instead of signed `sitofp`.
    // (Issue #436) Allow the i32 fast path when the local is
    // either index-used (existing #435 path) OR
    // strictly-i32-bounded by every write (new path that
    // recovers the FNV-1a `h` accumulator and similar
    // explicit-i32-coerce shapes without reintroducing #435's
    // accumulator overflow).
    // (`needs_i32_slot` and its inputs are computed once, above the
    // canonical-i32 branch; when that branch fires this parallel-shadow
    // allocation is skipped entirely.)
    if needs_i32_slot {
        let i32_slot = ctx.func.alloca_entry(I32);
        ctx.func.entry_allocas_push_store(I32, "0", &i32_slot);
        ctx.i32_counter_slots.insert(id, i32_slot);
    }
    if init.is_some()
        && matches!(refined_ty, perry_hir::types::Type::Boolean)
        && !ctx.boxed_vars.contains(&id)
        && !ctx.module_globals.contains_key(&id)
        && !ctx.i1_local_slots.contains_key(&id)
    {
        let i1_slot = ctx.func.alloca_entry(I1);
        ctx.func.entry_allocas_push_store(I1, "false", &i1_slot);
        ctx.i1_local_slots.insert(id, i1_slot);
    }
    // Issue #50 follow-up: when this local is a row alias of a
    // flat-const 2D int array, `try_lower_flat_const_index_get` will
    // intercept every `LocalGet(this).at(j)` access at lowering time
    // and emit a direct GEP into the `[N x i32]` global — the slot
    // value is never read. Skip lowering the init expression
    // (`let krow = KERNEL[ky+2]` would otherwise emit a generic
    // IndexGet with the v0.5.357 lazy/forwarded cond_br guard,
    // serializing the inner conv loop through `js_array_get_f64`
    // and blocking SIMD on `image_convolution`'s 5×5 blur kernel).
    // Park TAG_UNDEFINED in the slot so any pathological non-alias
    // read (`console.log(krow)`) gets `undefined` rather than
    // garbage; DCE removes the dummy store when no such reader
    // exists.
    if init.is_some() && ctx.array_row_aliases.contains_key(&id) {
        let undef = crate::nanbox::double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
        ctx.block().store(DOUBLE, &undef, &slot);
    } else if let Some(init_expr) = init {
        // Issue #49 follow-up: i32-native init path. If this local
        // has an i32 shadow slot AND the init expression can be
        // lowered straight to i32 (Add/Sub/Mul/bitwise on i32
        // operands, clamp call, MathImul, Integer literal,
        // Buffer/Uint8ArrayGet, …), compute the init in i32
        // directly and `sitofp` to seed the double slot. This
        // avoids the `fadd → fmul → fptosi` round-trip that
        // image_convolution's `let row = yy * W` would otherwise
        // emit when both operands have i32 slots.
        let used_i32_init = if let Some(i32_slot) = ctx.i32_counter_slots.get(&id).cloned() {
            let i32_slots = ctx.i32_counter_slots.clone();
            let flat_ca = ctx.flat_const_arrays.clone();
            let ara = ctx.array_row_aliases.clone();
            let int_locals = ctx.integer_locals.clone();
            // Check mode witnesses a proven int32 local's stores on the
            // double path (`facts_int32_locals::checked`).
            if !crate::codegen::facts_int32_locals::checked(ctx, id)
                && (crate::expr::selection_lowers_as_i32(ctx, init_expr)
                    || crate::expr::can_lower_expr_as_i32(
                        init_expr,
                        I32LoweringFacts {
                            i32_slots: &i32_slots,
                            flat_const_arrays: &flat_ca,
                            array_row_aliases: &ara,
                            integer_locals: &int_locals,
                            const_number_locals: &ctx.const_number_locals,
                            clamp3_fns: ctx.clamp3_functions,
                            clamp_u8_fns: ctx.clamp_u8_functions,
                            integer_returning_fns: ctx.integer_returning_functions,
                            i32_identity_fns: ctx.i32_identity_functions,
                            unsigned_locals: ctx.unsigned_i32_locals,
                        },
                    ))
            {
                let i32_v = crate::expr::lower_expr_as_i32(ctx, init_expr)?;
                let unsigned_i32 = ctx.unsigned_i32_locals.contains(&id);
                let blk = ctx.block();
                blk.store(I32, &i32_v, &i32_slot);
                let v = if unsigned_i32 {
                    blk.uitofp(I32, &i32_v, DOUBLE)
                } else {
                    blk.sitofp(I32, &i32_v, DOUBLE)
                };
                blk.store(DOUBLE, &v, &slot);
                true
            } else {
                false
            }
        } else {
            false
        };
        let v = if !used_i32_init {
            let derived_u32 =
                crate::stmt::stable_packed_loop::u32_view_derived_local_slot(ctx, id).is_some();
            let native_init = if derived_u32 {
                Some(crate::expr::lower_expr_native(
                    ctx,
                    init_expr,
                    ExpectedNativeRep::U32,
                )?)
            } else if crate::codegen::facts_int32_locals::checked_init(ctx, id) {
                // Check mode: a proven local's initializer is lowered as a
                // value and witnessed below (`accept_let_value`).
                None
            } else if matches!(
                refined_ty,
                perry_hir::types::Type::Number | perry_hir::types::Type::Int32
            ) || (matches!(refined_ty, perry_hir::types::Type::Boolean)
                && ctx.i1_local_slots.contains_key(&id))
            {
                lower_expr_value(ctx, init_expr)?
            } else {
                None
            };
            let v = if let Some(lowered) = native_init {
                if matches!(lowered.rep, NativeRep::F64) {
                    ctx.block().store(DOUBLE, &lowered.value, &slot);
                    ctx.record_lowered_value(
                        "Let",
                        Some(id),
                        "ordinary_expr_value.let_init_f64",
                        &lowered,
                        ValueRecord {
                            bounds_state: None,
                            alias_state: None,
                            materialization_reason: None,
                            emitted_inbounds: false,
                            emitted_noalias: false,
                            notes: vec![format!("local={name}")],
                        },
                    );
                    lowered.value
                } else if matches!(lowered.rep, NativeRep::I32) {
                    let v = ctx.block().sitofp(I32, &lowered.value, DOUBLE);
                    ctx.block().store(DOUBLE, &v, &slot);
                    ctx.record_lowered_value(
                        "Let",
                        Some(id),
                        "ordinary_expr_value.let_init_i32",
                        &lowered,
                        ValueRecord {
                            bounds_state: None,
                            alias_state: None,
                            materialization_reason: None,
                            emitted_inbounds: false,
                            emitted_noalias: false,
                            notes: vec![format!("local={name}")],
                        },
                    );
                    v
                } else if matches!(lowered.rep, NativeRep::U32 | NativeRep::BufferLen) {
                    if let Some(native_slot) =
                        crate::stmt::stable_packed_loop::u32_view_derived_local_slot(ctx, id)
                    {
                        ctx.block().store(I32, &lowered.value, &native_slot);
                    }
                    let v = ctx.block().uitofp(I32, &lowered.value, DOUBLE);
                    ctx.block().store(DOUBLE, &v, &slot);
                    ctx.record_lowered_value(
                        "Let",
                        Some(id),
                        "ordinary_expr_value.let_init_u32",
                        &lowered,
                        ValueRecord {
                            bounds_state: None,
                            alias_state: None,
                            materialization_reason: None,
                            emitted_inbounds: false,
                            emitted_noalias: false,
                            notes: vec![format!("local={name}")],
                        },
                    );
                    v
                } else if matches!(lowered.rep, NativeRep::U8) {
                    let widened = ctx.block().zext(I8, &lowered.value, I32);
                    let v = ctx.block().uitofp(I32, &widened, DOUBLE);
                    ctx.block().store(DOUBLE, &v, &slot);
                    ctx.record_lowered_value(
                        "Let",
                        Some(id),
                        "ordinary_expr_value.let_init_u8",
                        &lowered,
                        ValueRecord {
                            bounds_state: None,
                            alias_state: None,
                            materialization_reason: None,
                            emitted_inbounds: false,
                            emitted_noalias: false,
                            notes: vec![format!("local={name}")],
                        },
                    );
                    v
                } else if matches!(lowered.rep, NativeRep::I1) {
                    if let Some(i1_slot) = ctx.i1_local_slots.get(&id).cloned() {
                        ctx.block().store(I1, &lowered.value, &i1_slot);
                    }
                    let shadow = box_i1_for_compat_shadow(ctx, &lowered.value);
                    ctx.block().store(DOUBLE, &shadow, &slot);
                    ctx.record_lowered_value(
                        "Let",
                        Some(id),
                        "ordinary_expr_value.let_init_i1",
                        &lowered,
                        ValueRecord {
                            bounds_state: None,
                            alias_state: None,
                            materialization_reason: None,
                            emitted_inbounds: false,
                            emitted_noalias: false,
                            notes: vec![format!("local={name}")],
                        },
                    );
                    shadow
                } else {
                    // The initializer is emitted: lowering it here would
                    // evaluate it again.
                    ctx.i1_local_slots.remove(&id);
                    let v = crate::native_value::materialize_js_value(
                        ctx,
                        lowered,
                        crate::native_value::MaterializationReason::RuntimeApi,
                    );
                    let v = crate::codegen::facts_number_locals::accept_let_value(
                        ctx, id, init_expr, v,
                    );
                    ctx.block().store(DOUBLE, &v, &slot);
                    v
                }
            } else {
                ctx.i1_local_slots.remove(&id);
                let v = lower_expr_with_expected_type(ctx, init_expr, Some(&refined_ty))?;
                let v =
                    crate::codegen::facts_number_locals::accept_let_value(ctx, id, init_expr, v);
                ctx.block().store(DOUBLE, &v, &slot);
                v
            };
            if !mutable {
                if let perry_hir::Expr::NativePodView {
                    count, view_type, ..
                } = init_expr
                {
                    let layout = match crate::native_value::layout_for_pod_view_type(ctx, &refined_ty) {
                        Ok(layout) => layout,
                        Err(_)
                            if view_type.is_some()
                                && matches!(
                                    refined_ty,
                                    perry_hir::types::Type::Any | perry_hir::types::Type::Unknown
                                ) =>
                        {
                            crate::native_value::layout_for_pod_view_type(
                                ctx,
                                view_type.as_ref().unwrap(),
                            )
                            .map_err(|reason| {
                                anyhow::anyhow!(
                                    "__perry_native_pod_view requires PerryPodView<T> where T resolves to PerryPod<...>: {}",
                                    reason
                                )
                            })?
                        }
                        Err(reason) => {
                            return Err(anyhow::anyhow!(
                                "__perry_native_pod_view requires PerryPodView<T> where T resolves to PerryPod<...>: {}",
                                reason
                            ));
                        }
                    };
                    ctx.pod_views.insert(
                        id,
                        crate::native_value::PodViewLocal {
                            layout,
                            view_slot: slot.clone(),
                            count_source: pod_view_count_source(ctx, count),
                        },
                    );
                } else if let perry_hir::Expr::LocalGet(source_id) = init_expr {
                    // An immutable local-to-local assignment preserves the
                    // exact NativePodView value. Carry its provenance to the
                    // alias so `.length` and native pod+count boundaries keep
                    // using validating helpers instead of the object PIC.
                    if let Some(source_view) = ctx.pod_views.get(source_id).cloned() {
                        ctx.pod_views.insert(
                            id,
                            crate::native_value::PodViewLocal {
                                view_slot: slot.clone(),
                                ..source_view
                            },
                        );
                    }
                }
            }
            record_scalar_aggregate_field(ctx, id, name, &v);
            v
        } else {
            String::new() // unused below; cleanup blocks check used_i32_init
        };
        // Gen-GC Phase A sub-phase 3b: if this local has a
        // shadow-frame slot, mirror the store into the
        // frame. Bitcast double → i64 (NaN-box bits) then
        // call js_shadow_slot_set. LLVM will fold the
        // redundant double-alloca and i64-pass through
        // mem2reg/SROA in many cases; when it can't, the
        // cost is one bitcast + one call per pointer-typed
        // Let — measured noise on bench_json_roundtrip.
        // Only platforms without native stack maps populate this map.
        if !used_i32_init {
            if ctx.shadow_slot_map.contains_key(&id)
                && !crate::expr::expr_is_known_non_pointer_shadow_value(ctx, init_expr)
            {
                crate::expr::emit_shadow_slot_update_for_expr(ctx, id, &v, init_expr);
            }
            // Seed the i32 slot from the init value when the local has one.
            // Use fptosi→i64 + trunc→i32 instead of direct fptosi→i32
            // to handle unsigned values (e.g. `let s = 0x9E3779B9 >>> 0`
            // where the double exceeds INT32_MAX). Direct fptosi→i32 is
            // UB for such values; going through i64 then truncating gives
            // the correct bit pattern.
            if let Some(i32_slot) = ctx.i32_counter_slots.get(&id).cloned() {
                // A possibly-non-finite init (`let l = lr[off]` — an int
                // typed-array read that yields `undefined` = a NaN-boxed double
                // on an out-of-bounds/fractional index) must seed the slot with
                // spec ToInt32, which is `0` for NaN/±Infinity. A raw
                // `fptosi(NaN)` is LLVM poison — 0 on aarch64 but a garbage
                // sentinel on x86-64 — so it is NOT portable. `int_valued_ta`
                // locals (and any other i32-shadow local with a non-known-finite
                // init) are only ever observed through ToInt32, so seeding with
                // the exact ToInt32 keeps every arm identical. Proven-i32-range
                // inits keep the cheaper `fptosi→i64→trunc`, so existing
                // i32-shadow locals are unchanged.
                let v_i32 = if crate::expr::is_known_i32_range(ctx, init_expr) {
                    let v_i64 = ctx.block().fptosi(DOUBLE, &v, crate::types::I64);
                    ctx.block().trunc(crate::types::I64, &v_i64, I32)
                } else {
                    ctx.toint32_wrap(&v)
                };
                ctx.block().store(I32, &v_i32, &i32_slot);
            }
        }
        crate::expr::record_native_arena_owner_assignment(ctx, id, init_expr);
        // #7469: `const out = []` whose every store this region proved a
        // by-construction pointer push declares its element layout ONCE here,
        // instead of maintaining a per-array pointer bitmap one
        // `js_gc_note_slot_layout` call per push.
        if !used_i32_init {
            crate::expr::emit_all_pointer_array_declaration(ctx, id, init_expr, &v);
        }
        // Buffer data-pointer slot for local (non-global) const buffers. The
        // HIR fact layer owns the source-shape decision; lowering only consumes
        // the stable local-id fact and emits the ptr slot used by
        // Uint8ArrayGet/Set.
        //
        // Only relevant on the f64-init path (BufferAlloc isn't
        // i32-able, so used_i32_init is always false here, but
        // gate explicitly to keep the invariant readable).
        if !used_i32_init && ctx.known_noalias_buffer_locals.contains(&id) {
            register_noalias_buffer_view(ctx, id, init_expr, &v);
        }
        if let Some(source_id) = buffer_local_alias_source(init_expr) {
            crate::expr::alias_buffer_view_slot(
                ctx,
                id,
                source_id,
                MaterializationReason::UnknownAlias,
            );
        }
    } else if let Some(cv) = ctx.compile_time_constants.get(&id) {
        // Compile-time constants (e.g. `declare const __platform__: number`)
        // have no init expression but their value is known. Store the
        // constant value so runtime reads get the correct number instead
        // of TAG_UNDEFINED (a NaN that fails all numeric comparisons).
        let lit = crate::nanbox::double_literal(*cv);
        ctx.block().store(DOUBLE, &lit, &slot);
    }
    Ok(())
}

/// Whether local `id` already has its binding in this function (a slot, an
/// i32 representation or a closure cell), so a `Stmt::Let` of it stores into
/// that binding (a hoisted `var`'s declarator, #1803) instead of making one.
pub(crate) fn local_is_bound(ctx: &FnCtx<'_>, id: u32) -> bool {
    ctx.locals.contains_key(&id)
        || ctx.local_slot_reps.contains_key(&id)
        || ctx.closure_captures.contains_key(&id)
}
