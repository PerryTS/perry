//! Scalar replacement of a non-escaping `let x = new C(...)` binding: one
//! stack alloca per field, with the constructor body inlined into those
//! allocas. Split out of `let_stmt.rs` to keep it under the 2,000-line cap
//! (#10750); the body is unchanged apart from reporting "handled" as
//! `Ok(true)` instead of returning from `lower_let` directly.

use super::let_stmt_facts::{collect_scalar_class_data, note_ptr_shape_scalar_replaced};
use super::unused_expr::lower_unused_expr;
use super::*;
use crate::expr::record_value::AccessRecord;
use crate::native_value::{NativeRep, SemanticKind};

/// Returns `Ok(true)` when the binding was scalar-replaced and `lower_let`
/// must return; `Ok(false)` falls through to the ordinary lowering.
pub(super) fn try_lower_scalar_replaced_new(
    ctx: &mut FnCtx<'_>,
    id: u32,
    name: &str,
    init: Option<&perry_hir::Expr>,
    refined_ty: &perry_hir::types::Type,
) -> Result<bool> {
    // Scalar replacement: if this Let binds a non-escaping New,
    // skip the heap allocation entirely. Create a stack alloca
    // per field and inline the constructor stores into those allocas.
    //
    // Imported classes are excluded: their constructor bodies live
    // in the source module's .o and aren't available here, so
    // inlining produces a zero-initialized stub-shaped object with
    // no fields populated. The call must go through the standard
    // heap-allocation path so `lower_new` emits the cross-module
    // `<prefix>__<class>_constructor` call.
    if let Some(
        literal @ perry_hir::Expr::New {
            class_name, args, ..
        },
    ) = init
    {
        let is_imported = ctx.imported_class_ctors.contains_key(class_name);
        // The inlined construction runs the named parent chain: only a
        // chain proven unrelinked may stand for the live `super()` edges.
        let chain_static = ctx
            .classes
            .get(class_name)
            .is_some_and(|class| crate::expr::super_constructor::chain_is_static(ctx, class));
        if ctx.non_escaping_news.contains_key(&id) && !is_imported && chain_static {
            // Extract all class data we need (field names + ctor) before
            // taking mutable borrows on ctx. Clone out of the shared
            // `classes` map so we release the immutable borrow early.
            let scalar_data = collect_scalar_class_data(ctx, class_name);

            if let Some((all_fields, ctor)) = scalar_data {
                // #7106 follow-up, mechanism 3: this binding is about to stop
                // being an object at all. If `Ptr<Shape>` also proved it, the
                // report already counted a promotion that cannot emit
                // anything — no property access will ever reach a
                // representation-selection lowering, because there is no
                // property access left. On `07_object_create` and
                // `12_binary_trees` that is literally the case: `--opt-report`
                // says `selected=1` while both arms of a
                // PERRY_PTR_SHAPE_LOCALS A/B emit byte-identical objects.
                //
                // Scalar replacement winning here is the BETTER outcome, not a
                // defect; the defect is that it was indistinguishable in the
                // report from a proof that was simply wasted.
                if crate::opt_report::enabled() {
                    note_ptr_shape_scalar_replaced(ctx, id, name);
                }
                // Create per-field allocas. For synthetic anonymous-shape
                // classes, scalar replacement may only need fields that are
                // observed after construction; unused constructor stores still
                // evaluate their RHS below but get discarded in property_set.
                let stored_fields: Vec<String> = if class_name.starts_with("__AnonShape_") {
                    if let Some(used_fields) = ctx.non_escaping_new_used_fields.get(&id) {
                        all_fields
                            .iter()
                            .filter(|fname| used_fields.contains(*fname))
                            .cloned()
                            .collect()
                    } else {
                        Vec::new()
                    }
                } else {
                    all_fields.clone()
                };
                let existing = ctx.scalar_replaced.get(&id).cloned();
                let mut field_slots: std::collections::HashMap<String, String> =
                    std::collections::HashMap::new();
                for fname in &stored_fields {
                    let slot = scalar_slot(ctx, existing.as_ref().and_then(|m| m.get(fname)));
                    field_slots.insert(fname.clone(), slot);
                }

                ctx.scalar_replaced.insert(id, field_slots);

                // Register type + dummy slot so LocalGet doesn't fail
                let actual = perry_hir::types::Type::Object(Default::default());
                ctx.local_types
                    .insert(id, replaced_type(refined_ty.clone(), actual));
                if !ctx.locals.contains_key(&id) {
                    let dummy_slot = ctx.func.alloca_entry(DOUBLE);
                    ctx.locals.insert(id, dummy_slot);
                }

                // Anonymous-shape classes are synthesized for object
                // literals. Their constructor is a straight field-assigner,
                // so scalar replacement can bypass parameter allocas and the
                // inlined ctor body: evaluate args in order, store only the
                // observed fields, and discard the rest.
                if class_name.starts_with("__AnonShape_") {
                    for (idx, arg) in args.iter().enumerate() {
                        let slot = all_fields.get(idx).and_then(|fname| {
                            ctx.scalar_replaced
                                .get(&id)
                                .and_then(|fields| fields.get(fname))
                                .cloned()
                        });
                        // SNAP census: the argument's parent is the literal.
                        let unused = slot.is_none()
                            && crate::expr::snap_env_site::operand_of(ctx, literal, |ctx| {
                                lower_unused_expr(ctx, arg)
                            })?;
                        if unused {
                            continue;
                        }
                        let arg_val =
                            crate::expr::snap_env_site::operand_of(ctx, literal, |ctx| {
                                lower_expr(ctx, arg)
                            })?;
                        if let Some(slot) = slot {
                            ctx.block().store(DOUBLE, &arg_val, &slot);
                            // #6968: anonymous-shape scalar replacement stores
                            // constructor arguments straight into per-field
                            // allocas — same unrooted-heap-value hole.
                            crate::expr::root_scalar_replaced_slot(ctx, &slot, arg);
                            let lowered = LoweredValue {
                                semantic: SemanticKind::JsValue,
                                rep: NativeRep::JsValue,
                                llvm_ty: DOUBLE,
                                value: arg_val,
                            };
                            let field_note = all_fields
                                .get(idx)
                                .map(|fname| format!("field={}", fname))
                                .unwrap_or_else(|| format!("field_index={}", idx));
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
                                    notes: vec![field_note],
                                },
                            );
                        }
                    }
                    return Ok(true);
                }

                // Preserve only initializer-derived argument evidence for
                // the inlined constructor parameters. Their declarations are
                // metadata, but the already-evaluated argument value can
                // legitimately establish a call-site-scoped runtime kind.
                let arg_proofs: Vec<Option<perry_hir::types::Type>> = args
                    .iter()
                    .map(|arg| crate::type_analysis::proven_type_from_init(ctx, arg))
                    .collect();

                // Lower args first, into a rooted group. Each one is live
                // until the parameter stores below: across the later
                // arguments, the class value read for `new.target` (its
                // first read builds the class object) and the field
                // initializers that run before the constructor body. A
                // `double` register is not a statepoint root, so a moving
                // collection anywhere in that window would leave the
                // parameter naming from-space.
                let mut args_group = crate::rooting::open_rooted_group(args.len());
                for a in args {
                    args_group.lower(ctx, a, true)?;
                }
                let mut args_group = Some(args_group);

                // Push scalar ctor target so PropertySet on `this` routes to allocas
                ctx.scalar_ctor_target.push(id);
                ctx.class_stack.push(class_name.clone());
                let outer_static_member = std::mem::replace(&mut ctx.in_static_member, false);
                // A dummy this_stack entry — the ctor body references Expr::This
                // but scalar-replaced PropertySet intercepts it before loading
                let dummy_this = ctx.func.alloca_entry(DOUBLE);
                ctx.this_stack.push(dummy_this);

                // #2768/new.target: scalar replacement inlines the (own or
                // inherited) constructor here without going through
                // `lower_new`, so mirror its `new_target_stack` setup — bind
                // `new.target` in the inlined body to this leaf class's
                // constructor function object. Without this a `new.target` read in
                // the ctor (notably `const t = new.target`) fell through to the
                // runtime cell, which this path never sets, yielding undefined.
                let new_target_value = match ctx.class_ids.get(class_name).copied() {
                    Some(cid) => crate::expr::emit_class_value_cached(ctx, cid),
                    None => {
                        crate::nanbox::double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED))
                    }
                };
                let new_target_slot = ctx.func.alloca_entry(DOUBLE);
                ctx.block()
                    .store(DOUBLE, &new_target_value, &new_target_slot);
                ctx.new_target_stack.push(new_target_slot);

                // Stage field initializers around any parent body chain.
                // Refs #420: leaf field inits may reference state set by
                // parent body (e.g. drizzle's
                // `class PgText extends PgColumn { enumValues = this.config.enumValues }`),
                // so apply ancestors' fields first, then run the parent
                // body when the leaf has no own ctor, then leaf-self
                // fields. For own-ctor case, leaf-self runs at the
                // SuperCall site inside the body.
                let class_has_extends = ctx
                    .classes
                    .get(class_name)
                    .map(|c| c.extends_name.is_some())
                    .unwrap_or(false);
                // Issue #631-followup: for the no-own-ctor case,
                // only apply fields up to the inherited-ctor class
                // before the body inline. Intermediate classes
                // between the inherited-ctor and the leaf get
                // their fields after the body returns (their
                // initializers may depend on parent body state).
                // #12668: the inherited body comes from the same resolver the
                // escape check (`class_uses_this_as_value`) proved safe, so
                // the body inlined here is the body that was checked.
                let classes = ctx.classes;
                let inherited_ctor: Option<(&str, &perry_hir::Function)> =
                    if ctor.is_none() && class_has_extends {
                        classes
                            .get(class_name)
                            .and_then(|c| crate::collectors::inlined_constructor(c, classes))
                    } else {
                        None
                    };
                let inherited_ctor_class: Option<String> =
                    inherited_ctor.map(|(pname, _)| pname.to_string());
                let init_mode = if let Some(stop_at) = inherited_ctor_class.clone() {
                    crate::lower_call::FieldInitMode::UpToInclusive(stop_at)
                } else if class_has_extends {
                    crate::lower_call::FieldInitMode::AncestorsOnly
                } else {
                    crate::lower_call::FieldInitMode::All
                };
                crate::lower_call::apply_field_initializers_recursive(ctx, class_name, init_mode)?;

                // Inline constructor body if present (own-ctor case).
                if let Some(ctor) = &ctor {
                    let saved_locals = ctx.locals.clone();
                    let saved_local_types = ctx.local_types.clone();
                    let saved_proven_local_types = ctx.proven_local_types.clone();
                    let group = args_group.take().expect("arguments are stored once");
                    let lowered_args = group.reread_all(ctx)?;
                    for (index, param) in ctor.params.iter().enumerate() {
                        let value = lowered_args.get(index).cloned().unwrap_or_else(|| {
                            crate::nanbox::double_literal(f64::from_bits(
                                crate::nanbox::TAG_UNDEFINED,
                            ))
                        });
                        crate::lower_call::store_inline_constructor_param(ctx, param, &value);
                        ctx.local_types.insert(param.id, param.ty.clone());
                        ctx.proven_local_types.remove(&param.id);
                        if let Some(Some(proof)) = arg_proofs.get(index)
                            && ctx.admits_contents_proof(param.id, proof)
                        {
                            ctx.proven_local_types.insert(param.id, proof.clone());
                        }
                    }
                    // The parameter slots hold the arguments from here on.
                    group.release(ctx);
                    // #9081: the body is spliced into the enclosing frame,
                    // whose slot map never saw the ctor's locals.
                    crate::expr::root_inlined_ctor_pointer_locals(ctx, &ctor.params, &ctor.body);
                    crate::lower_call::box_inline_constructor_params(ctx, &ctor.params);
                    crate::stmt::lower_stmts(ctx, &ctor.body)?;
                    crate::expr::restore_locals(ctx, saved_locals);
                    ctx.local_types = saved_local_types;
                    ctx.proven_local_types = saved_proven_local_types;
                } else if class_has_extends {
                    // No own ctor — JS spec defaults to
                    // `constructor(...args) { super(...args); }`: inline
                    // the nearest ancestor's body (`inherited_ctor`,
                    // forwarding args). Refs #420.
                    if let Some((pname, parent_ctor)) = inherited_ctor {
                        let saved_locals = ctx.locals.clone();
                        let saved_local_types = ctx.local_types.clone();
                        let saved_proven_local_types = ctx.proven_local_types.clone();
                        let group = args_group.take().expect("arguments are stored once");
                        let lowered_args = group.reread_all(ctx)?;
                        for (i, param) in parent_ctor.params.iter().enumerate() {
                            let value = lowered_args.get(i).cloned().unwrap_or_else(|| {
                                crate::nanbox::double_literal(f64::from_bits(
                                    crate::nanbox::TAG_UNDEFINED,
                                ))
                            });
                            crate::lower_call::store_inline_constructor_param(ctx, param, &value);
                            ctx.local_types.insert(param.id, param.ty.clone());
                            ctx.proven_local_types.remove(&param.id);
                            if let Some(Some(proof)) = arg_proofs.get(i)
                                && ctx.admits_contents_proof(param.id, proof)
                            {
                                ctx.proven_local_types.insert(param.id, proof.clone());
                            }
                        }
                        group.release(ctx);
                        ctx.class_stack.pop();
                        ctx.class_stack.push(pname.to_string());
                        // #9081: same frame-splice rooting as the
                        // own-ctor inline above.
                        crate::expr::root_inlined_ctor_pointer_locals(
                            ctx,
                            &parent_ctor.params,
                            &parent_ctor.body,
                        );
                        crate::lower_call::box_inline_constructor_params(ctx, &parent_ctor.params);
                        crate::stmt::lower_stmts(ctx, &parent_ctor.body)?;
                        ctx.class_stack.pop();
                        ctx.class_stack.push(class_name.clone());
                        crate::expr::restore_locals(ctx, saved_locals);
                        ctx.local_types = saved_local_types;
                        ctx.proven_local_types = saved_proven_local_types;
                    }
                    // Apply leaf's own field initializers AFTER the
                    // parent body chain has run. Issue #631-followup:
                    // also include intermediate-class fields between
                    // the inherited-ctor and the leaf (per JS spec
                    // each default-ctor class's field inits run after
                    // its super() returns).
                    let post_mode = if let Some(stop_at) = inherited_ctor_class.clone() {
                        crate::lower_call::FieldInitMode::BetweenExclusiveTo(stop_at)
                    } else {
                        crate::lower_call::FieldInitMode::SelfOnly
                    };
                    crate::lower_call::apply_field_initializers_recursive(
                        ctx, class_name, post_mode,
                    )?;
                }

                // No constructor body took the arguments: they were
                // evaluated for their effects only.
                if let Some(group) = args_group.take() {
                    group.release(ctx);
                }

                ctx.new_target_stack.pop();
                ctx.this_stack.pop();
                ctx.class_stack.pop();
                ctx.in_static_member = outer_static_member;
                ctx.scalar_ctor_target.pop();

                return Ok(true);
            }
        }
    }
    Ok(false)
}

/// Is this declaration a second lowering of a binding that is already
/// scalar-replaced, whose initializer takes the same scalar path again?
/// A loop region lowers its body twice (F-body, then G-body), and the
/// first lowering leaves a dummy `ctx.locals` entry that would otherwise
/// route the second one through the `var`-redeclaration `LocalSet`.
pub(super) fn scalar_rebind(ctx: &FnCtx<'_>, id: u32, init: Option<&perry_hir::Expr>) -> bool {
    match init {
        Some(perry_hir::Expr::Object(_)) => {
            ctx.scalar_replaced.contains_key(&id)
                && ctx.non_escaping_object_literals.contains_key(&id)
        }
        Some(perry_hir::Expr::New { class_name, .. }) => {
            ctx.scalar_replaced.contains_key(&id)
                && ctx.non_escaping_news.contains_key(&id)
                && !ctx.imported_class_ctors.contains_key(class_name)
        }
        Some(perry_hir::Expr::Array(..)) => {
            ctx.scalar_replaced_arrays.contains_key(&id)
                && ctx.non_escaping_arrays.contains_key(&id)
        }
        // Only the split the scalar path takes: any other call initializes
        // ordinary storage, so it must take the redeclaration store.
        Some(
            perry_hir::Expr::Call { callee, args, .. }
            | perry_hir::Expr::RegionCall { callee, args, .. },
        ) => {
            ctx.scalar_replaced_arrays.contains_key(&id)
                && ctx.non_escaping_arrays.contains_key(&id)
                && is_scalar_split(ctx, callee, args)
        }
        _ => false,
    }
}

/// The field slot of a scalar-replaced binding: the existing one when the
/// binding was already scalar-replaced (see [`scalar_rebind`]), else a fresh
/// entry alloca initialized to `undefined`.
pub(super) fn scalar_slot(ctx: &mut FnCtx<'_>, existing: Option<&String>) -> String {
    if let Some(slot) = existing {
        return slot.clone();
    }
    let undef = crate::nanbox::double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
    let slot = ctx.func.alloca_entry(DOUBLE);
    ctx.func.entry_allocas_push_store(DOUBLE, &undef, &slot);
    slot
}

/// `s.split("sep")` on a string local with a non-empty literal separator: the
/// call shape `lower_let` scalar-replaces when its result does not escape.
/// The type recorded for a binding whose array or object lives in slots of its
/// own: `declared`, unless that names a typed array. The value is known here
/// and is none, and the binding's own slot never receives it, so a read or store
/// selected by the declaration (`const u: Int32Array = ["12"] as any`) would
/// test an unwritten slot; `actual` selects the element slots.
pub(super) fn replaced_type(
    declared: perry_hir::types::Type,
    actual: perry_hir::types::Type,
) -> perry_hir::types::Type {
    use perry_hir::types::Type;
    fn names_typed_array(ty: &Type) -> bool {
        match ty {
            Type::Union(types) => types.iter().any(names_typed_array),
            Type::Named(name) if name == "Buffer" => true,
            _ => crate::expr::typed_element::type_kind(ty).is_some(),
        }
    }
    if names_typed_array(&declared) {
        actual
    } else {
        declared
    }
}

pub(super) fn is_scalar_split(
    ctx: &FnCtx<'_>,
    callee: &perry_hir::Expr,
    args: &[perry_hir::Expr],
) -> bool {
    matches!(args, [perry_hir::Expr::String(s)] if !s.is_empty())
        && matches!(
            callee,
            perry_hir::Expr::PropertyGet { object, property, .. }
                if crate::type_analysis::is_string_expr(ctx, object)
                    && matches!(object.as_ref(), perry_hir::Expr::LocalGet(_))
                    && property == "split"
        )
}
