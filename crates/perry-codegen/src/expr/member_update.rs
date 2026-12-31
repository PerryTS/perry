//! `o.f++` / `o.f--` / `a[i]++` / `--a[i]` — the member read-modify-write arms.
//!
//! Split out of `expr/instance_misc1.rs` in #7628, which pushed that file past
//! the 2000-line cap. The arm bodies are verbatim; the dispatch entry is
//! `lower`, called from that file's `Expr::PropertyUpdate | Expr::IndexUpdate`
//! arm.
//!
//! # The rooting story, and the part of #7628 that did not survive measurement
//!
//! Both arms consume their operands at four calls with collection points
//! between them:
//!
//! ```text
//! old     = <read>(obj, key)            ; a getter / Proxy trap
//! old_num = js_to_numeric(old)          ; a valueOf
//! new     = js_numeric_step(old_num, s) ; allocates only (#7198)
//!           <write>(obj, key, new)      ; a setter / Proxy trap
//! ```
//!
//! #7628 filed the group-wide single re-read as a live #7154 and asked for a
//! per-use-re-read combinator. Slice 6 had already built one (`RootedGroup`),
//! so both arms use it and no new primitive arrived with this caller — but the
//! operand half turned out **not to be a live bug**: `root_reload` (#7280)
//! rematerialises the slot load at every use a collection point can reach,
//! including through the `ptrtoint` + `and POINTER_MASK` handle derivation.
//! Collapsing the re-reads back to one leaves the emitted IR the same. The
//! per-use form is kept because it is free and removes the dependence on a pass
//! with a documented side condition; it is not the repair.
//!
//! The repair is the **result**. For a BigInt element `js_to_numeric` /
//! `js_numeric_step` hand back a heap `BigIntHeader`, and the one the
//! expression yields — `old_num` for postfix, `new` for prefix — is live across
//! the write, i.e. across a user setter, as a bare call result with **no slot**
//! for `root_reload` to reload from. `RootedGroup::adopt_emitted` closes it,
//! gated on `is_provably_not_bigint` so a typed-array `ta[i]++` pays nothing.
//! `expr/issue7628_rooting_tests.rs` carries the measurement and the sabotage
//! arms.

use crate::expr::typed_array_update::UpdateForm;
use anyhow::Result;
use perry_hir::{BinaryOp, Expr};

use crate::nanbox::POINTER_MASK_I64;
use crate::rooting::{self, Repr};
use crate::types::{DOUBLE, I32, I64};

use super::{FnCtx, emit_root_nanbox_store_on_block, lower_expr};

pub(crate) fn lower(ctx: &mut FnCtx<'_>, expr: &Expr) -> Result<String> {
    super::proto_key_guard::guarded(ctx, expr, |ctx| lower_unguarded(ctx, expr))
}

fn lower_unguarded(ctx: &mut FnCtx<'_>, expr: &Expr) -> Result<String> {
    // I32 at rest (PR C): an update of a key some class keeps in an I32 lane.
    if let Some(value) = crate::try_lower!(ctx, super::rest_fields::try_lower(ctx, expr))? {
        return Ok(value);
    }
    match expr {
        // -------- obj.field++ / obj.field-- (PropertyUpdate) --------
        // Lowered as: load → fadd/fsub 1.0 → store. Same as the
        // Update variant but for a property instead of a local.
        Expr::PropertyUpdate {
            object,
            property,
            op,
            prefix,
            strict,
            ..
        } => {
            // #8654: a statically-known class field has one canonical LLVM
            // global shared by its defining module and every importer.
            // `Class.field = value` already lowers through `StaticFieldSet`
            // and updates that global, but `Class.field++` used the generic
            // class-object side table instead. The two stores then diverged:
            // direct reads kept seeing the initialized global while the
            // update read `undefined` from (and wrote `NaN` to) the side
            // table. Perform the RMW on the shared global and mirror the new
            // value into the side table for genuinely dynamic reads.
            let static_class_name = match object.as_ref() {
                Expr::ClassRef(class_name) => Some(class_name),
                // Imported class bindings are represented as an extern ref
                // until codegen resolves their source-module metadata.
                Expr::ExternFuncRef { name, .. } => Some(name),
                _ => None,
            };
            if let Some(class_name) = static_class_name {
                let key = (class_name.clone(), property.clone());
                if let Some(global_name) = ctx.static_field_globals.get(&key).cloned() {
                    let global_ref = format!("@{global_name}");
                    // A detached alias takes the generic [[Get]] and [[Set]]: the
                    // property is an accessor, read-only or deleted.
                    let class_id = ctx.class_ids.get(class_name).copied();
                    let detachable = class_id.filter(|_| !property.starts_with('#'));
                    let old = ctx.block().load(DOUBLE, &global_ref);
                    let old = match detachable {
                        Some(id) => super::static_field_meta::emit_detached_static_get(
                            ctx, id, property, &old,
                        ),
                        None => old,
                    };
                    let old_num = ctx.block().call(DOUBLE, "js_to_numeric", &[(DOUBLE, &old)]);

                    // A postfix BigInt result remains live across the
                    // allocating numeric step and the runtime-table mirror.
                    // Keep it in a function-lifetime root: a temporary root
                    // cannot be released before its final load escapes this
                    // lowering, because `root_reload` may otherwise rederive
                    // that load after the pooled slot has been reused.
                    let postfix_result = if *prefix {
                        None
                    } else {
                        let old_bits = ctx.block().bitcast_double_to_i64(&old_num);
                        let top16 = ctx.block().lshr(I64, &old_bits, "48");
                        let is_bigint =
                            ctx.block()
                                .icmp_eq(I64, &top16, crate::nanbox::BIGINT_TAG_TOP16_I64);
                        let rooted_bits = ctx.block().select(
                            crate::types::I1,
                            &is_bigint,
                            I64,
                            &old_bits,
                            crate::nanbox::TAG_UNDEFINED_I64,
                        );
                        let slot = super::scalar_slot_root::rooted_entry_slot(ctx);
                        let rooted_value = ctx.block().bitcast_i64_to_double(&rooted_bits);
                        ctx.block().store(DOUBLE, &rooted_value, &slot);
                        Some((slot, is_bigint))
                    };

                    let step_arg = match op {
                        BinaryOp::Sub => "0",
                        _ => "1",
                    };
                    let new = ctx.block().call(
                        DOUBLE,
                        "js_numeric_step",
                        &[(DOUBLE, &old_num), (I32, step_arg)],
                    );
                    let detached = detachable.map(|id| {
                        super::static_field_meta::emit_detached_static_put(
                            ctx,
                            id,
                            property,
                            &global_name,
                            &new,
                        )
                    });
                    emit_root_nanbox_store_on_block(ctx.block(), &new, &global_ref);

                    if let Some(class_id) = class_id {
                        let field_idx = ctx.strings.intern(property);
                        let field = ctx.strings.entry(field_idx);
                        let bytes_ref = format!("@{}", field.bytes_global);
                        let byte_len = field.byte_len.to_string();
                        let class_id = class_id.to_string();
                        // Reload from the registered root after the root
                        // barrier: a moving collection may rewrite it.
                        let mirrored = ctx.block().load(DOUBLE, &global_ref);
                        ctx.block().call_void(
                            "js_class_register_static_field",
                            &[
                                (I32, &class_id),
                                (crate::types::PTR, &bytes_ref),
                                (I64, &byte_len),
                                (DOUBLE, &mirrored),
                                (crate::types::PTR, &global_ref),
                            ],
                        );
                    }

                    let mut stored = ctx.block().load(DOUBLE, &global_ref);
                    if let Some((join, kept, detached_end)) = detached {
                        let join_label = ctx.block_label(join);
                        let attached_end = ctx.current_block_label();
                        ctx.block().br(&join_label);
                        ctx.current_block = join;
                        stored = ctx
                            .block()
                            .phi(DOUBLE, &[(&kept, &detached_end), (&stored, &attached_end)]);
                    }

                    return Ok(if let Some((slot, is_bigint)) = postfix_result {
                        let rooted_result = ctx.block().load(DOUBLE, &slot);
                        ctx.block().select(
                            crate::types::I1,
                            &is_bigint,
                            DOUBLE,
                            &rooted_result,
                            &old_num,
                        )
                    } else {
                        stored
                    });
                }
            }
            // Scalar replacement: the update happens on the field's alloca,
            // with no heap traffic.
            if let Expr::LocalGet(id) = object.as_ref()
                && let Some(slot) = ctx
                    .scalar_replaced
                    .get(id)
                    .and_then(|fs| fs.get(property.as_str()))
                    .cloned()
            {
                return Ok(update_scalar_slot(ctx, &slot, op, *prefix));
            }
            if let Expr::This = object.as_ref()
                && let Some(slot) = ctx
                    .scalar_ctor_target
                    .last()
                    .and_then(|tid| ctx.scalar_replaced.get(tid))
                    .and_then(|fs| fs.get(property.as_str()))
                    .cloned()
            {
                return Ok(update_scalar_slot(ctx, &slot, op, *prefix));
            }
            // Representation-selection Phase 3b: `o.f++` on a shape-proven
            // Ptr<Shape> local whose field is numeric-proven — bare
            // load/fadd/store at the fixed offset, no by-name runtime calls.
            // The store keeps the raw-slot plain-finite discipline (an
            // Inf-crossing update side-exits to the by-name setter, which
            // performs the layout downgrade the GC scan relies on).
            // (Phase 5a's proven `this` never claims numeric fields, so this
            // site remains Phase-3b-local-only in practice.)
            // wpfacts slice 2: the same bare update for a receiver the
            // whole-program facts prove (non-null, a field that only ever
            // holds Numbers in an `F64` birth lane).
            if let Some(w) = super::wpfacts_access::prove_store(
                ctx,
                object,
                property,
                super::wpfacts_access::Access::Update,
            )
            .filter(|w| w.proof.raw_f64)
            {
                let slot = w.proof.slot;
                return emit_numeric_slot_update(
                    ctx,
                    object,
                    property,
                    slot,
                    *op,
                    *prefix,
                    Some(&w),
                );
            }
            {
                let fact = ctx.ptr_shape_store_fact(object.as_ref()).cloned();
                {
                    if let Some(fact) = fact
                        && fact.numeric_fields.contains(property.as_str())
                        && let Some(field_index) = crate::type_analysis::class_field_global_index(
                            ctx,
                            &fact.class_name,
                            property,
                        )
                    {
                        ctx.note_ptr_shape_consumed(object.as_ref(), "ptr_shape_update");
                        return emit_numeric_slot_update(
                            ctx,
                            object,
                            property,
                            field_index,
                            *op,
                            *prefix,
                            None,
                        );
                    }
                }
            }
            if let Some(v) = class_field_update(ctx, object, property, *op, *prefix, *strict)? {
                return Ok(v);
            }
            if let Some(v) = private_field_update(ctx, object, property, *op, *prefix, *strict)? {
                return Ok(v);
            }
            // #7628's scope note: the same read-modify-write skeleton as
            // `Expr::IndexUpdate`, and the same repair — with one extra shape
            // on top. The read derives a RAW `i64` handle before
            // `js_object_get_field_by_name_f64` (a getter) and `js_to_numeric`
            // (a `valueOf`), while the write consumes the boxed receiver again
            // through strict-aware `js_put_value_set`. Root the BOXED receiver
            // and re-read it below the collection window.
            //
            // `key_handle` is the same shape and needs no slot: it is derived
            // from a `__perry_init_strings_*` handle global, which is a
            // registered root the collector rewrites, and the literal is
            // immutable — so re-loading it below the window is `Reload`,
            // `operand_is_reloadable`'s exact argument, at two instructions.
            let private_site =
                super::private_field_site::private_field_site(ctx, object, property, 1)
                    .filter(|site| site.is_static);
            // Any other named receiver: evaluated once into a scoped temp,
            // then the same `[[Get]]`/`[[Set]]` lowerings `o.f = o.f + 1`
            // takes, rather than the by-name get and `js_put_value_set`.
            if private_site.is_none() && !property.starts_with('#') {
                let receiver = lower_expr(ctx, object)?;
                return crate::rooting::with_scoped_values(
                    ctx,
                    &[(receiver.as_str(), None)],
                    |ctx, reads| {
                        update_by_get_and_set(
                            ctx, &reads[0], &reads[0], property, *op, *prefix, *strict,
                        )
                    },
                );
            }
            let key_idx = ctx.strings.intern(property);
            let key_handle_global = format!("@{}", ctx.strings.entry(key_idx).handle_global);
            let field_read = Expr::property_get_unsited(object.clone(), property.clone());
            let result_may_be_heap =
                !crate::type_analysis::is_provably_not_bigint(ctx, &field_read);
            let strict_i32 = if *strict { "1" } else { "0" };
            rooting::with_rooted_group(ctx, 1, |ctx, group| {
                let receiver = private_site
                    .as_ref()
                    .map_or(object.as_ref(), |site| site.receiver);
                let obj = group.lower(ctx, receiver, true)?;
                let derive_handles = |ctx: &mut FnCtx<'_>, obj_box: &str| {
                    let blk = ctx.block();
                    let obj_bits = blk.bitcast_double_to_i64(obj_box);
                    // Only a heap pointer is masked: the low 48 bits of any
                    // other value (a Number above all) are no address.
                    let obj_handle =
                        super::index_get::classref_preserving_handle(blk, &obj_bits, false);
                    let key_box = blk.load(DOUBLE, &key_handle_global);
                    let key_bits = blk.bitcast_double_to_i64(&key_box);
                    let key_handle = blk.and(I64, &key_bits, POINTER_MASK_I64);
                    (obj_handle, key_handle)
                };
                let old = {
                    let obj_box = group.reread(ctx, obj)?;
                    if let Some(site) = &private_site {
                        super::private_field_site::lower_static_get_operands(ctx, site, &obj_box)?
                    } else {
                        let (obj_handle, key_handle) = derive_handles(ctx, &obj_box);
                        // The receiver is any value: a Number whose top 16
                        // bits are clear must not reach the handle entry,
                        // which reads it as a raw pointer.
                        let obj_bits = ctx.block().bitcast_double_to_i64(&obj_box);
                        super::index_get::named_get_on_unproven_receiver(
                            ctx,
                            &obj_bits,
                            &key_handle,
                            "0",
                            |ctx| {
                                ctx.block().call(
                                    DOUBLE,
                                    "js_object_get_field_by_name_f64",
                                    &[(I64, &obj_handle), (I64, &key_handle)],
                                )
                            },
                        )
                    }
                };
                // ToNumeric + Type(old)::add/sub(old, unit): a BigInt field stays a
                // BigInt (`var x = {y:0n}; ++x.y === 1n`), not the Number `1`. Mirrors
                // the identifier `Expr::Update` path. #4918 prefix/postfix bigint.
                let old_num = ctx.block().call(DOUBLE, "js_to_numeric", &[(DOUBLE, &old)]);
                let old_num_root =
                    group.adopt_emitted(ctx, Repr::Boxed, &old_num, result_may_be_heap && !*prefix);
                let step_arg = match op {
                    BinaryOp::Sub => "0",
                    _ => "1",
                };
                let new = ctx.block().call(
                    DOUBLE,
                    "js_numeric_step",
                    &[(DOUBLE, &old_num), (I32, step_arg)],
                );
                let new_root =
                    group.adopt_emitted(ctx, Repr::Boxed, &new, result_may_be_heap && *prefix);
                {
                    let obj_box = group.reread(ctx, obj)?;
                    let key_box = ctx.block().load(DOUBLE, &key_handle_global);
                    let new_arg = group.reread_emitted(ctx, new_root);
                    if let Some(site) = &private_site {
                        super::private_field_site::lower_set_operands(
                            ctx,
                            site,
                            property,
                            &field_read,
                            &obj_box,
                            &new_arg,
                        )?;
                    } else {
                        ctx.block().call(
                            DOUBLE,
                            "js_put_value_set",
                            &[
                                (DOUBLE, &obj_box),
                                (DOUBLE, &key_box),
                                (DOUBLE, &new_arg),
                                (DOUBLE, &obj_box),
                                (I32, strict_i32),
                            ],
                        );
                    }
                }
                Ok(if *prefix {
                    group.reread_emitted(ctx, new_root)
                } else {
                    group.reread_emitted(ctx, old_num_root)
                })
            })
        }

        // -------- arr[idx]++ / arr[idx]-- / ++arr[idx] / --arr[idx] --------
        //
        // Issue #957: lodash's `countBy` uses `++result[key]`. Lower as a tag-aware read through
        // `js_dyn_index_get`, then write through strict-aware `js_put_value_set`; both work for
        // arrays, plain objects, and TypedArrays without static type knowledge.
        // `object` and `index` lower once into SSA registers so side effects are
        // not re-evaluated.
        Expr::IndexUpdate {
            object,
            index,
            op,
            prefix,
            strict,
            element_offset,
            ..
        } => {
            // #7628. The operand pair is consumed by FOUR calls with collection
            // points between them:
            //
            //   old     = js_dyn_index_get(obj, idx)   ; a getter / Proxy trap
            //   old_num = js_to_numeric(old)           ; a valueOf
            //   new     = js_numeric_step(old_num, s)  ; allocates only (#7198)
            //             js_put_value_set(obj, idx, new, obj, strict)
            //                                                ; a setter / Proxy trap
            //
            // `with_operands_rooted` (#7615 slice 2) re-reads at exactly ONE
            // point, at the end of the operand list. `RootedGroup` (slice 6)
            // re-reads at any number of caller-chosen points, which is this
            // shape, so the operand pair is now re-read per use and no new
            // combinator arrives with this caller.
            //
            // ★ That half is belt-and-braces, NOT the repair — see the module
            // header. `root_reload` already rematerialises these slot loads at
            // each use; collapsing them back to one leaves the emitted IR the
            // same, measured.
            //
            // The repair is the RESULT, and it is not in the issue. For a
            // BigInt element `js_to_numeric` / `js_numeric_step` hand back a
            // heap `BigIntHeader`, and whichever of the two the expression
            // yields — `old_num` for postfix, `new` for prefix — is live across
            // `js_put_value_set`, i.e. across a user setter, as a bare call
            // result with no slot for `root_reload` to reload from. `protect`
            // is the element's own non-BigInt proof, so a typed-array `ta[i]++`
            // keeps the IR it had.
            let element_read = Expr::IndexGet {
                element_offset: 0,
                byte_offset: 0,
                byte_end: 0,
                object: object.clone(),
                index: index.clone(),
            };
            let result_may_be_heap =
                !crate::type_analysis::is_provably_not_bigint(ctx, &element_read);
            // A typed-array element: the explicit form's guarded inline read
            // and store around one IEEE step (`typed_array_update.rs`).
            if let Some(result) = super::typed_array_update::try_lower(
                ctx,
                object,
                index,
                UpdateForm {
                    op: *op,
                    prefix: *prefix,
                    strict: *strict,
                    result_may_be_heap,
                },
                *element_offset,
            )? {
                return Ok(result);
            }
            let strict_i32 = if *strict { "1" } else { "0" };
            rooting::with_rooted_group(ctx, 2, |ctx, group| {
                let obj = group.lower(ctx, object, true)?;
                let idx = group.lower(ctx, index, true)?;
                let old = {
                    let (obj_box, idx_box) = (group.reread(ctx, obj)?, group.reread(ctx, idx)?);
                    if !crate::type_analysis::is_array_expr(ctx, object)
                        || !crate::type_analysis::is_numeric_expr(ctx, index)
                    {
                        ctx.block().call(
                            DOUBLE,
                            "js_dyn_index_get",
                            &[(DOUBLE, &obj_box), (DOUBLE, &idx_box)],
                        )
                    } else {
                        let (Expr::IndexGet {
                            object: read_object,
                            index: read_index,
                            ..
                        }
                        | Expr::RegionOut {
                            object: read_object,
                            index: read_index,
                            ..
                        }) = &element_read
                        else {
                            unreachable!()
                        };
                        rooting::with_materialized_receiver(
                            ctx,
                            read_object.as_ref() as *const Expr as usize,
                            &obj_box,
                            |ctx| {
                                rooting::with_materialized_receiver(
                                    ctx,
                                    read_index.as_ref() as *const Expr as usize,
                                    &idx_box,
                                    |ctx| super::index_get::lower(ctx, &element_read),
                                )
                            },
                        )?
                    }
                };
                let plain = crate::codegen::emit_plain_number_test(ctx.block(), &old);
                let fast = ctx.new_block("index_update.number");
                let slow = ctx.new_block("index_update.numeric");
                let join = ctx.new_block("index_update.join");
                let fast_label = ctx.block_label(fast);
                let slow_label = ctx.block_label(slow);
                let join_label = ctx.block_label(join);
                ctx.block().cond_br(&plain, &fast_label, &slow_label);
                ctx.current_block = fast;
                let fast_new = if *op == BinaryOp::Sub {
                    ctx.block().fsub(&old, "1.0")
                } else {
                    ctx.block().fadd(&old, "1.0")
                };
                let fast_pred = ctx.block().label.clone();
                ctx.block().br(&join_label);
                ctx.current_block = slow;
                let slow_old = ctx.block().call(DOUBLE, "js_to_numeric", &[(DOUBLE, &old)]);
                let slow_root = group.adopt_emitted(
                    ctx,
                    Repr::Boxed,
                    &slow_old,
                    result_may_be_heap && !*prefix,
                );
                let step_arg = if *op == BinaryOp::Sub { "0" } else { "1" };
                let slow_new = ctx.block().call(
                    DOUBLE,
                    "js_numeric_step",
                    &[(DOUBLE, &slow_old), (I32, step_arg)],
                );
                let slow_old = group.reread_emitted(ctx, slow_root);
                let slow_pred = ctx.block().label.clone();
                ctx.block().br(&join_label);
                ctx.current_block = join;
                let old_num = ctx
                    .block()
                    .phi(DOUBLE, &[(&old, &fast_pred), (&slow_old, &slow_pred)]);
                let new = ctx
                    .block()
                    .phi(DOUBLE, &[(&fast_new, &fast_pred), (&slow_new, &slow_pred)]);
                let old_num_root =
                    group.adopt_emitted(ctx, Repr::Boxed, &old_num, result_may_be_heap && !*prefix);
                let new_root =
                    group.adopt_emitted(ctx, Repr::Boxed, &new, result_may_be_heap && *prefix);
                let (obj_box, idx_box) = (group.reread(ctx, obj)?, group.reread(ctx, idx)?);
                let new_arg = group.reread_emitted(ctx, new_root);
                super::proxy_reflect::lower_put_value_dyn_ic_inline(
                    ctx,
                    &obj_box,
                    &idx_box,
                    &new_arg,
                    strict_i32,
                    perry_hir::builtin_write_flag::is_named_key(index),
                )?;
                Ok(if *prefix {
                    group.reread_emitted(ctx, new_root)
                } else {
                    group.reread_emitted(ctx, old_num_root)
                })
            })
        }

        _ => unreachable!("expr/instance_misc1.rs dispatched a non-update variant here"),
    }
}

/// `o.f++` / `o.f--` on a receiver whose layout is proven and whose field
/// slot always holds a canonical double (a `Ptr<Shape>` numeric field, or a
/// wpfacts number-only field in an `F64` lane): bare load/fadd/store at the
/// fixed offset. The store keeps the raw-slot plain-finite discipline (an
/// Inf-crossing update side-exits to the by-name setter, which performs the
/// layout downgrade the GC scan relies on).
fn emit_numeric_slot_update(
    ctx: &mut FnCtx<'_>,
    object: &Expr,
    property: &str,
    field_index: u32,
    op: BinaryOp,
    prefix: bool,
    wpf: Option<&super::wpfacts_access::StoreProof>,
) -> Result<String> {
    let recv_box = lower_expr(ctx, object)?;
    // Addressed from the biased receiver (`wpfacts_access::emit_slot_ptr`);
    // the handle is derived only on the cold arm that needs it.
    let field_ptr = match wpf {
        Some(w) => super::wpfacts_access::emit_proof_slot_ptr(ctx, &recv_box, &w.proof),
        // No proof: a ptr-shape class receiver, whose instances have the meta word.
        None => super::wpfacts_access::emit_slot_ptr(
            ctx,
            &recv_box,
            crate::target_layout::HeaderForm::Meta,
            field_index,
        ),
    };
    let (old, new) = {
        let blk = ctx.block();
        let old = blk.load(DOUBLE, &field_ptr);
        let new = match op {
            BinaryOp::Sub => blk.fsub(&old, "1.0"),
            _ => blk.fadd(&old, "1.0"),
        };
        (old, new)
    };
    let store_idx = ctx.new_block("ptr_shape_update.raw_store");
    let cold_idx = ctx.new_block("ptr_shape_update.downgrade");
    let merge_idx = ctx.new_block("ptr_shape_update.merge");
    let store_label = ctx.block_label(store_idx);
    let cold_label = ctx.block_label(cold_idx);
    let merge_label = ctx.block_label(merge_idx);
    {
        let blk = ctx.block();
        let new_bits = blk.bitcast_double_to_i64(&new);
        let finite =
            crate::expr::class_field_inline_guard::emit_plain_finite_number_check(blk, &new_bits);
        blk.cond_br(&finite, &store_label, &cold_label);
    }
    ctx.current_block = store_idx;
    {
        // Reached only when the finite check above
        // proved `new`'s exponent is NOT all-ones;
        // every NaN-box tag (INT32/STRING/POINTER/
        // BIGINT) has an all-ones exponent.
        let blk = ctx.block();
        // GC_STORE_AUDIT(POINTER_FREE): a genuine
        // unboxed double by the proof above, never
        // a GC pointer — no edge, so no barrier.
        blk.store(DOUBLE, &new, &field_ptr);
        blk.br(&merge_label);
    }
    ctx.current_block = cold_idx;
    {
        let key_idx = ctx.strings.intern(property);
        let key_handle_global = format!("@{}", ctx.strings.entry(key_idx).handle_global);
        let blk = ctx.block();
        let key_box = blk.load(DOUBLE, &key_handle_global);
        let key_bits = blk.bitcast_double_to_i64(&key_box);
        let key_handle = blk.and(I64, &key_bits, POINTER_MASK_I64);
        let obj_bits = blk.bitcast_double_to_i64(&recv_box);
        let obj_handle = blk.and(I64, &obj_bits, POINTER_MASK_I64);
        blk.call_void(
            "js_object_set_field_by_name",
            &[(I64, &obj_handle), (I64, &key_handle), (DOUBLE, &new)],
        );
        blk.br(&merge_label);
    }
    ctx.current_block = merge_idx;
    if let Some(w) = wpf {
        super::wpfacts_access::emit_witness(
            ctx,
            &recv_box,
            &new,
            property,
            &w.proof,
            super::wpfacts_access::WPF_STORE,
            w.site,
        );
    }
    Ok(if prefix { new } else { old })
}

/// `o.f++` / `--o.f` on a class-instance receiver: the same read and store
/// routes `o.f = o.f + 1` takes, with `ToNumeric` and the step inline for a
/// plain double.
///
/// Before this arm, an update the facts could not prove into a raw-f64 lane
/// (most `this.count++` fields, whose birth lane is boxed) went through
/// `js_object_get_field_by_name_f64` + `js_to_numeric` + `js_numeric_step` +
/// `js_put_value_set`, by name, even in a proven-shape method clone,
/// while `this.count += 1` used the fixed-slot class-field routes.
///
/// Semantics are `[[Get]]`, `ToNumeric`, step, `[[Set]]`, in that order and
/// once each, as in the generic arm: the read and the store are the ordinary
/// `PropertyGet`/`PropertySet` lowerings, and anything that is not a plain
/// double (an INT32 box, a string, a BigInt, an object with `valueOf`) takes
/// the runtime `js_to_numeric`/`js_numeric_step` pair on a cold arm. The
/// receiver is re-evaluated for the store, so it must be `this` or a local
/// nothing between the read and the store can rebind (a `valueOf` can run
/// there): not boxed, not captured, not a module global.
fn class_field_update(
    ctx: &mut FnCtx<'_>,
    object: &Expr,
    property: &str,
    op: BinaryOp,
    prefix: bool,
    strict: bool,
) -> Result<Option<String>> {
    if std::env::var("PERRY_CLASS_FIELD_UPDATE").as_deref() == Ok("0") {
        return Ok(None);
    }
    if property.starts_with('#') {
        return Ok(None);
    }
    if !receiver_reads_one_value(ctx, object) {
        return Ok(None);
    }
    let Some(class_name) = crate::type_analysis::receiver_class_name(ctx, object) else {
        return Ok(None);
    };
    // A declared field at a fixed slot, with no accessor or private-element
    // layout in the way: the shapes the class-field read/store routes serve.
    if crate::type_analysis::class_field_global_index(ctx, &class_name, property).is_none()
        || super::property_get::class_has_evaluated_accessor(ctx, &class_name)
        || ctx
            .methods
            .contains_key(&(class_name.clone(), format!("__get_{property}")))
        || ctx
            .methods
            .contains_key(&(class_name.clone(), format!("__set_{property}")))
    {
        return Ok(None);
    }
    if super::private_field_site::private_field_site(ctx, object, property, 1).is_some() {
        return Ok(None);
    }
    update_by_get_and_set(ctx, object, object, property, op, prefix, strict).map(Some)
}

/// `this`, or a local nothing can rebind between an update's read and store.
fn receiver_reads_one_value(ctx: &FnCtx<'_>, object: &Expr) -> bool {
    match object {
        Expr::This => !ctx.is_static_class_this(object) && !ctx.this_stack.is_empty(),
        Expr::LocalGet(id) => {
            ctx.locals.contains_key(id)
                && !ctx.boxed_vars.contains(id)
                && !ctx.closure_captures.contains_key(id)
                && !ctx.module_globals.contains_key(id)
                && !ctx.scalar_replaced.contains_key(id)
        }
        _ => false,
    }
}

/// `recv.#f++` of an instance private field: the site lowerings of
/// `recv.#f` and `recv.#f = v`, each with its own brand check. The update's
/// object is the write guard around the read guard.
fn private_field_update(
    ctx: &mut FnCtx<'_>,
    object: &Expr,
    property: &str,
    op: BinaryOp,
    prefix: bool,
    strict: bool,
) -> Result<Option<String>> {
    let Expr::PrivateGuard {
        kind: 0,
        op: 1,
        object: read,
        ..
    } = object
    else {
        return Ok(None);
    };
    let Expr::PrivateGuard {
        kind: 0,
        op: 0,
        object: receiver,
        ..
    } = read.as_ref()
    else {
        return Ok(None);
    };
    let update = |ctx: &mut FnCtx<'_>, receiver: &Expr| {
        let on = |guard: &Expr| {
            let mut guard = guard.clone();
            if let Expr::PrivateGuard { object, .. } = &mut guard {
                **object = receiver.clone();
            }
            guard
        };
        update_by_get_and_set(ctx, &on(read), &on(object), property, op, prefix, strict)
    };
    if receiver_reads_one_value(ctx, receiver) {
        return update(ctx, receiver).map(Some);
    }
    let value = lower_expr(ctx, receiver)?;
    crate::rooting::with_scoped_values(ctx, &[(value.as_str(), None)], |ctx, reads| {
        update(ctx, &reads[0])
    })
    .map(Some)
}

/// `o.f++` / `--o.f` as `[[Get]]`, `ToNumeric`, step, `[[Set]]`, in that
/// order and once each, through the ordinary `PropertyGet`/`PropertySet`
/// lowerings of the receiver, with the step inline for a plain double and the
/// runtime `js_to_numeric`/`js_numeric_step` pair on a cold arm for anything
/// else (an INT32 box, a string, a BigInt, an object with `valueOf`).
/// `object` and `stored_to` name one receiver (a private field's guards
/// differ). It is read twice, so it must denote one value across a `valueOf`:
/// `this`, a local nothing can rebind, or a scoped temp.
fn update_by_get_and_set(
    ctx: &mut FnCtx<'_>,
    object: &Expr,
    stored_to: &Expr,
    property: &str,
    op: BinaryOp,
    prefix: bool,
    strict: bool,
) -> Result<String> {
    let field_read = Expr::PropertyGet {
        byte_end: 0,
        object: Box::new(object.clone()),
        property: property.to_string(),
        byte_offset: 0,
    };
    let not_bigint = crate::type_analysis::is_provably_not_bigint(ctx, &field_read);
    let old = lower_expr(ctx, &field_read)?;

    let is_num = crate::stmt::emit_js_value_is_number(ctx, &old);
    let fast_idx = ctx.new_block("field_update.number");
    let slow_idx = ctx.new_block("field_update.numeric");
    let merge_idx = ctx.new_block("field_update.merge");
    let fast_l = ctx.block_label(fast_idx);
    let slow_l = ctx.block_label(slow_idx);
    let merge_l = ctx.block_label(merge_idx);
    ctx.block().cond_br(&is_num, &fast_l, &slow_l);

    ctx.current_block = fast_idx;
    let fast_new = match op {
        BinaryOp::Sub => ctx.block().fsub(&old, "1.0"),
        _ => ctx.block().fadd(&old, "1.0"),
    };
    let fast_end = ctx.block_label(ctx.current_block);
    ctx.block().br(&merge_l);

    ctx.current_block = slow_idx;
    let slow_old = ctx.block().call(DOUBLE, "js_to_numeric", &[(DOUBLE, &old)]);
    let step_arg = match op {
        BinaryOp::Sub => "0",
        _ => "1",
    };
    let step = |ctx: &mut FnCtx<'_>, operand: &str| {
        ctx.block().call(
            DOUBLE,
            "js_numeric_step",
            &[(DOUBLE, operand), (I32, step_arg)],
        )
    };
    // A postfix update yields `old_num`, a heap BigInt on this arm, and
    // `js_numeric_step` allocates: root it across the step and read it back,
    // as the generic arm's `adopt_emitted` does.
    let (slow_old, slow_new) = if !prefix && !not_bigint {
        crate::rooting::with_scoped_values(ctx, &[(slow_old.as_str(), None)], |ctx, reads| {
            let new = step(ctx, &slow_old);
            Ok((lower_expr(ctx, &reads[0])?, new))
        })?
    } else {
        let new = step(ctx, &slow_old);
        (slow_old, new)
    };
    let slow_end = ctx.block_label(ctx.current_block);
    ctx.block().br(&merge_l);

    ctx.current_block = merge_idx;
    let old_num = ctx.block().phi(
        DOUBLE,
        &[
            (old.as_str(), fast_end.as_str()),
            (slow_old.as_str(), slow_end.as_str()),
        ],
    );
    let new = ctx.block().phi(
        DOUBLE,
        &[
            (fast_new.as_str(), fast_end.as_str()),
            (slow_new.as_str(), slow_end.as_str()),
        ],
    );

    // Both results may be BigInt heap values on the cold arm, and the store
    // can run a setter (a subclass accessor, a Proxy prototype) that
    // collects: bind them as rooted scoped temps for the store and the
    // result read.
    let proof = not_bigint.then_some(perry_hir::types::Type::Number);
    let mut values = vec![(new.as_str(), proof.clone())];
    if !prefix {
        values.push((old_num.as_str(), proof));
    }
    let out = crate::rooting::with_scoped_values(ctx, &values, |ctx, reads| {
        let store = Expr::property_set_unsited(
            Box::new(stored_to.clone()),
            property.to_string(),
            Box::new(reads[0].clone()),
        );
        super::property_set::lower(ctx, &store, strict)?;
        lower_expr(ctx, reads.last().expect("one value at least"))
    })?;
    Ok(out)
}

/// `++`/`--` on a scalar-replaced field slot. A plain double steps inline;
/// anything else takes ToNumeric and the numeric step, so a BigInt field stays
/// a BigInt instead of reaching ToNumber.
fn update_scalar_slot(ctx: &mut FnCtx<'_>, slot: &str, op: &BinaryOp, prefix: bool) -> String {
    let old = ctx.block().load(DOUBLE, slot);
    let plain = crate::codegen::emit_plain_number_test(ctx.block(), &old);
    let fast_idx = ctx.new_block("scalar_update.num.fast");
    let slow_idx = ctx.new_cold_block("scalar_update.num.slow");
    let merge_idx = ctx.new_block("scalar_update.num.merge");
    let fast_label = ctx.block_label(fast_idx);
    let slow_label = ctx.block_label(slow_idx);
    let merge_label = ctx.block_label(merge_idx);
    ctx.block().cond_br(&plain, &fast_label, &slow_label);

    ctx.current_block = fast_idx;
    let fast_new = match op {
        BinaryOp::Sub => ctx.block().fsub(&old, "1.0"),
        _ => ctx.block().fadd(&old, "1.0"),
    };
    let fast_end = ctx.block().label.clone();
    ctx.block().br(&merge_label);

    ctx.current_block = slow_idx;
    let slow_old = ctx.block().call(DOUBLE, "js_to_numeric", &[(DOUBLE, &old)]);
    let step = match op {
        BinaryOp::Sub => "0",
        _ => "1",
    };
    let (slow_old, slow_new) =
        super::scalar_slot_root::numeric_step_keeping_old(ctx, &slow_old, step, !prefix);
    let slow_end = ctx.block().label.clone();
    ctx.block().br(&merge_label);

    ctx.current_block = merge_idx;
    let old_num = ctx
        .block()
        .phi(DOUBLE, &[(&old, &fast_end), (&slow_old, &slow_end)]);
    let new = ctx
        .block()
        .phi(DOUBLE, &[(&fast_new, &fast_end), (&slow_new, &slow_end)]);
    ctx.block().store(DOUBLE, &new, slot);
    if prefix { new } else { old_num }
}
