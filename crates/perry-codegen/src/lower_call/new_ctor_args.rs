//! Constructor-argument marshaling for `new` lowering (#6537 size-gate split
//! from `new.rs` — pure relocation, no behavior change).
//!
//! Holds the inline-ctor param binding/restore scope, the user-arg vs
//! synthesized `__perry_cap_<id>` tail split (`CaptureFill`,
//! `inline_constructor_param_values_with_class`), rest/`arguments` packing,
//! imported-ctor arg marshaling, and the standalone
//! `<class>_constructor`-symbol call path.
//!
//! #6538: the presence of appended cap forwards is now carried explicitly by
//! `Expr::New::cap_args_appended` (consumed in `new.rs::lower_new`), replacing
//! the former `new_site_args_carry_appended_caps` arg-shape heuristic.

use anyhow::Result;
use perry_hir::types::Type as HirType;
use perry_hir::{Expr, Param};

use super::new_helpers::effective_constructor_param_count;
use crate::expr::{lower_expr, nanbox_pointer_inline, FnCtx};
use crate::nanbox::double_literal;
use crate::rooting::{AccArray, RootedGroup};
use crate::types::{DOUBLE, I32, I64};

pub(crate) struct InlineConstructorScope {
    locals: std::collections::HashMap<u32, String>,
    local_types: std::collections::HashMap<u32, HirType>,
    proven_local_types: std::collections::HashMap<u32, HirType>,
    guarded_discriminant_aliases: std::collections::HashMap<u32, (u32, String)>,
    boxed_vars: std::collections::HashSet<u32>,
}

pub(crate) fn restore_inline_constructor_scope(ctx: &mut FnCtx<'_>, saved: InlineConstructorScope) {
    crate::expr::restore_locals(ctx, saved.locals);
    ctx.local_types = saved.local_types;
    ctx.proven_local_types = saved.proven_local_types;
    ctx.guarded_discriminant_aliases = saved.guarded_discriminant_aliases;
    ctx.boxed_vars = saved.boxed_vars;
}

pub(crate) fn bind_inline_constructor_params(
    ctx: &mut FnCtx<'_>,
    params: &[Param],
    lowered_args: &[String],
    source_args: &[Expr],
    capture_fill: Option<CaptureFill>,
) -> InlineConstructorScope {
    let saved = InlineConstructorScope {
        locals: ctx.locals.clone(),
        local_types: ctx.local_types.clone(),
        proven_local_types: ctx.proven_local_types.clone(),
        guarded_discriminant_aliases: ctx.guarded_discriminant_aliases.clone(),
        boxed_vars: ctx.boxed_vars.clone(),
    };

    // Snapshot initializer-derived evidence before installing constructor
    // bindings. Source annotations are intentionally ignored: an inline
    // parameter may inherit a representation only from the actual argument
    // expression evaluated at this call site. Synthesized capture/rest/
    // arguments-object parameters have different marshaling and stay boxed.
    let mut visible_index = 0usize;
    let param_proofs: Vec<Option<HirType>> = params
        .iter()
        .map(|param| {
            if perry_hir::cap_fields::is_cap_field_name(&param.name)
                || param.is_rest
                || param.arguments_object.is_some()
            {
                return None;
            }
            let proof = source_args
                .get(visible_index)
                .and_then(|arg| crate::type_analysis::proven_type_from_init(ctx, arg));
            visible_index += 1;
            proof
        })
        .collect();

    crate::codegen::arguments::add_arguments_mapped_boxes(params, None, &mut ctx.boxed_vars);
    let values =
        inline_constructor_param_values_with_class(ctx, params, lowered_args, capture_fill);
    for ((param, arg_val), proof) in params
        .iter()
        .zip(values.iter())
        .zip(param_proofs.into_iter())
    {
        // Spill all incoming values before any cell allocation can collect.
        store_inline_constructor_param(ctx, param, arg_val);
        crate::expr::emit_shadow_slot_bind_for_local(ctx, param.id);
        ctx.local_types.insert(param.id, param.ty.clone());
        ctx.proven_local_types.remove(&param.id);
        if let Some(proof) = proof.filter(|proof| ctx.admits_contents_proof(param.id, proof)) {
            ctx.proven_local_types.insert(param.id, proof);
        }
    }

    crate::expr::root_inlined_ctor_pointer_locals(ctx, params, &[]);
    box_inline_constructor_params(ctx, params);

    crate::codegen::arguments::materialize_arguments_object(
        ctx,
        params,
        None,
        crate::codegen::arguments::ArgumentsCallee::Undefined,
    );

    saved
}

/// Give `param` a slot in this frame and store its argument there.
/// [`box_inline_constructor_params`] follows once every parameter has one.
pub(crate) fn store_inline_constructor_param(ctx: &mut FnCtx<'_>, param: &Param, value: &str) {
    if ctx.scope_map.is_boxed_constructor_param(param.id) {
        ctx.boxed_vars.insert(param.id);
    }
    let seeded = crate::scope_env::is_seeded_param(ctx.scope_map, param.id);
    let boxed = ctx.boxed_vars.contains(&param.id) && param.arguments_object.is_none() && !seeded;
    if seeded {
        // A fresh value binding: the body's group statement moves it into
        // this activation's scope object.
        ctx.prealloc_boxes.remove(&param.id);
    }
    let slot = ctx.func.alloca_entry(if boxed { I64 } else { DOUBLE });
    ctx.block().store(DOUBLE, value, &slot);
    ctx.locals.insert(param.id, slot);
}

/// Move each parameter that a closure shares with the constructor body into
/// its cell: the slot holds the argument on entry and the cell afterwards.
pub(crate) fn box_inline_constructor_params(ctx: &mut FnCtx<'_>, params: &[Param]) {
    for param in params {
        if ctx.boxed_vars.contains(&param.id)
            && param.arguments_object.is_none()
            && !crate::scope_env::is_seeded_param(ctx.scope_map, param.id)
        {
            let slot = ctx.locals[&param.id].clone();
            let value = ctx.block().load(DOUBLE, &slot);
            let bits = ctx.block().bitcast_double_to_i64(&value);
            let cell = ctx.block().call(I64, "js_box_alloc_bits", &[(I64, &bits)]);
            ctx.block().store(I64, &cell, &slot);
        }
    }
}

/// Where a synthesized `__perry_cap_<id>` param's value comes from when the
/// `new` site did not supply it as an appended arg.
#[derive(Clone, Copy)]
pub(crate) struct CaptureFill {
    /// The constructing class's id, used to read its DECL-SITE capture
    /// snapshot (`js_class_capture_value(cid, slot)`).
    pub(crate) cid: u32,
    /// `true` when `lowered_args` does NOT contain appended cap values — the
    /// member-callee `new ns.C(...)` path. Then ALL `lowered_args` are user
    /// args and EVERY cap param fills from the snapshot. `false` for the
    /// bare-identifier `new C(...)` path, where the HIR appended the caps as
    /// trailing args (tail-split keeps binding them); the snapshot then only
    /// backfills a cap the HIR didn't append.
    pub(crate) caps_absent_from_args: bool,
}

impl CaptureFill {
    /// Snapshot-only BACKFILL for a cap param the caller's args did not
    /// supply: the `lowered_args` still carry their appended cap values
    /// (tail-split keeps binding them). Used by the `super(...)` inline path,
    /// which explicitly forwards parent caps as args.
    pub(crate) fn backfill(cid: u32) -> Self {
        CaptureFill {
            cid,
            caps_absent_from_args: false,
        }
    }
}

/// As [`inline_constructor_param_values`], but fills a synthesized
/// `__perry_cap_<id>` param that the `new` site did not supply from the
/// class's DECL-SITE capture snapshot (`js_class_capture_value(cid, slot)`)
/// instead of `undefined`.
///
/// #5437 (W6): a member-callee construct `new ns.C()` of a function-nested
/// class that captured an enclosing local is statically routed to
/// `lower_new("C", [])` (the `#740` object-field-alias arm in
/// `expr/new_dynamic.rs`) — the captures are NOT appended as trailing args
/// (that only happens for the bare-identifier `new C()` HIR arm). With no
/// cap args the cap params bound to `undefined` and every method reading a
/// captured local saw `undefined`. The bare-`new C()` HIR-append cannot be
/// reused for `new ns.C()`: at the outer (member) `new` site the captured
/// enclosing local is OUT OF SCOPE, so `LocalGet(cid)` would itself read
/// `undefined`. The decl-site snapshot (registered at the class's
/// declaration by `js_class_register_capture_values`) holds the correct
/// captured values. `fill = None` keeps the prior `undefined` fill (no
/// behavior change for non-capturing/unknown classes).
fn inline_constructor_param_values_with_class(
    ctx: &mut FnCtx<'_>,
    params: &[Param],
    lowered_args: &[String],
    capture_fill: Option<CaptureFill>,
) -> Vec<String> {
    let undef = double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
    // Synthesized `__perry_cap_<id>` capture params are always TRAILING
    // params, and `Expr::New` sites always append the capture values after
    // the user args — but the two sides need not agree on the USER arity.
    // A no-user-ctor capturing class has zero user params while the `new`
    // site may pass user args (`new ZodString({})` — the vendored-zod
    // bundle), so positional binding put the user arg into the capture
    // slot. Bind capture params from the args TAIL and user params from
    // the head.
    //
    // #5437: when a decl-site snapshot is available (`capture_fill = Some`),
    // EVERY synthesized cap param is filled from that snapshot — the
    // authoritative decl-site capture value — regardless of whether the `new`
    // site appended cap args. This is what closes W6: the bundle's bare-`new
    // uS(...)` appends a MIS-BOXED `uw` cap (the multi-level capture chain
    // materialized the wrong value), while `uS`'s decl-site snapshot holds the
    // correct module-exports object; preferring the snapshot makes
    // `new uw.SharedCacheControls` resolve.
    //
    // The split between user args and the (now ignored) appended cap args
    // still matters for the USER params:
    //   - member-callee `new ns.C(...)`: caps are NOT appended, so ALL
    //     `lowered_args` are user args → `n_caps = 0`. (`new ns.C("ARG")`
    //     binds the user param to `"ARG"`, the cap to the snapshot.)
    //   - bare-identifier `new C(...)`: the HIR appended the caps as trailing
    //     args, so strip them (tail-split) to recover the leading user args;
    //     the stripped cap values are discarded in favour of the snapshot.
    let caps_absent = matches!(
        capture_fill,
        Some(CaptureFill {
            caps_absent_from_args: true,
            ..
        })
    );
    let n_caps = if caps_absent {
        0
    } else {
        params
            .iter()
            .filter(|p| {
                perry_hir::cap_fields::is_cap_field_name(&p.name)
                    && !p.is_rest
                    && p.arguments_object.is_none()
            })
            .count()
            .min(lowered_args.len())
    };
    let user_len = lowered_args.len() - n_caps;
    let (user_args, cap_args) = lowered_args.split_at(user_len);
    let mut cap_iter = cap_args.iter();

    let mut out = Vec::with_capacity(params.len());
    let mut visible_index = 0usize;
    // The cap-slot index of the NEXT cap param: the index of the value in
    // the decl-site snapshot (registered in `captures_vec` / cap-param
    // declaration order, which is the same order they appear here).
    let mut cap_slot = 0u32;
    for param in params {
        if perry_hir::cap_fields::is_cap_field_name(&param.name)
            && !param.is_rest
            && param.arguments_object.is_none()
        {
            let slot = cap_slot;
            cap_slot += 1;
            // Consume the appended cap arg so the tail stays aligned. When a
            // decl-site snapshot is registered for `cid`, it is authoritative
            // (W6: the appended arg may be a mis-boxed multi-level capture);
            // otherwise (e.g. an inline anonymous class capturing a
            // `require(...)`-derived local — #5437 OTel `trace`) NO snapshot is
            // registered, so fall back to the appended cap arg rather than
            // dropping it to `undefined`.
            let appended = cap_iter.next();
            out.push(match capture_fill {
                Some(CaptureFill { cid, .. }) if env_slot(ctx, cid, slot).is_some() => {
                    // An unguarded class environment (a definition evaluated
                    // at most once): its evaluation and every snapshot refresh
                    // store this capture into slot `slot` with the value the
                    // decl-site snapshot gets (`static_field_meta`, one lowered
                    // value for both), and a write of the captured binding
                    // reaches the slot too. So the slot is the snapshot's
                    // value or newer: one load. As `js_class_capture_value_or`,
                    // an `undefined` slot yields the appended value, if any.
                    let global = env_slot(ctx, cid, slot).unwrap();
                    let v = ctx.block().load(DOUBLE, &global);
                    match appended {
                        Some(a) => {
                            let bits = ctx.block().bitcast_double_to_i64(&v);
                            let u = format!("{}", crate::nanbox::TAG_UNDEFINED as i64);
                            let absent = ctx.block().icmp_eq(I64, &bits, &u);
                            ctx.block().select(crate::types::I1, &absent, DOUBLE, a, &v)
                        }
                        None => v,
                    }
                }
                Some(CaptureFill { cid, .. }) => {
                    let fallback = appended.cloned().unwrap_or_else(|| undef.clone());
                    ctx.block().call(
                        DOUBLE,
                        "js_class_capture_value_or",
                        &[
                            (I32, &cid.to_string()),
                            (I32, &slot.to_string()),
                            (DOUBLE, &fallback),
                        ],
                    )
                }
                None => appended.cloned().unwrap_or_else(|| undef.clone()),
            });
        } else if param.arguments_object.is_some() {
            out.push(pack_lowered_args_array(ctx, user_args));
        } else if param.is_rest {
            let tail = if visible_index < user_args.len() {
                &user_args[visible_index..]
            } else {
                &[]
            };
            out.push(pack_lowered_args_array(ctx, tail));
        } else {
            out.push(
                user_args
                    .get(visible_index)
                    .cloned()
                    .unwrap_or_else(|| undef.clone()),
            );
            visible_index += 1;
        }
    }
    out
}

/// The class-environment slot global of class `cid`'s capture `index`, when
/// the class is unguarded (no state global: evaluated at most once) and this
/// module defines the slot.
fn env_slot(ctx: &FnCtx<'_>, cid: u32, index: u32) -> Option<String> {
    let class = ctx.classes.values().find(|c| c.id == cid)?;
    if ctx.class_ids.get(&class.name) != Some(&cid)
        || crate::expr::class_env::class_env_state_global(ctx, &class.name).is_some()
    {
        return None;
    }
    crate::expr::class_env::class_env_global(ctx, &class.name, index)
}

fn pack_lowered_args_array(ctx: &mut FnCtx<'_>, args: &[String]) -> String {
    let cap = (args.len() as u32).to_string();
    let mut current = ctx.block().call(I64, "js_array_alloc", &[(I32, &cap)]);
    for value in args {
        current = ctx.block().call(
            I64,
            "js_array_push_f64",
            &[(I64, &current), (DOUBLE, value.as_str())],
        );
    }
    nanbox_pointer_inline(ctx.block(), &current)
}

pub(super) fn lower_constructor_arg(ctx: &mut FnCtx<'_>, arg: &Expr) -> Result<String> {
    let prev_discard = ctx.discard_expr_value;
    ctx.discard_expr_value = false;
    let lowered = lower_expr(ctx, arg);
    ctx.discard_expr_value = prev_discard;
    lowered
}

/// Re-read constructor argument `i` from `group` **here**.
///
/// The re-read re-lowers a `Reload` operand, so it runs under the same
/// `discard_expr_value` suppression [`lower_constructor_arg`] applied to the
/// first lowering (#7590); `refresh_rooted_args` does the same for the whole
/// list.
pub(super) fn reread_constructor_arg(
    ctx: &mut FnCtx<'_>,
    group: &RootedGroup<'_>,
    i: usize,
) -> Result<String> {
    let prev_discard = ctx.discard_expr_value;
    ctx.discard_expr_value = false;
    let out = group.reread(ctx, i);
    ctx.discard_expr_value = prev_discard;
    out
}

/// One operand of an imported-constructor dispatch.
///
/// None of the arms holds a register. A positional argument is named by its
/// index in the caller's [`RootedGroup`] and an array by its group handle, so
/// the only way to turn either into an operand is [`ImportedCtorArg::reread`],
/// which re-reads it from its root at the point of use. Packing an array,
/// pushing into it and looking up the class value all collect between the
/// argument's lowering and the dispatch, and a register read before any of
/// them names from-space after a moving cycle.
pub(super) enum ImportedCtorArg {
    /// Index of the lowered `new`-site argument in the caller's group.
    Operand(usize),
    /// Padding for a missing fixed argument.
    Undefined,
    Array(AccArray),
}

impl ImportedCtorArg {
    /// Re-read this operand from its root **here**. Call it below the last
    /// collecting step before the dispatch that consumes the value.
    pub(super) fn reread(&self, ctx: &mut FnCtx<'_>, group: &RootedGroup<'_>) -> Result<String> {
        Ok(match self {
            Self::Operand(i) => reread_constructor_arg(ctx, group, *i)?,
            Self::Undefined => double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED)),
            Self::Array(acc) => {
                let handle = group.read_array(ctx, *acc);
                nanbox_pointer_inline(ctx.block(), &handle)
            }
        })
    }
}

/// Pack the group operands `args` into a fresh array rooted in `group`.
///
/// Each element is re-read from its root immediately before its push: the
/// array allocation and every earlier push collect, so a value read before
/// them would store a from-space pointer into the array.
fn pack_imported_args_array(
    ctx: &mut FnCtx<'_>,
    group: &mut RootedGroup<'_>,
    args: std::ops::Range<usize>,
) -> Result<AccArray> {
    let cap = args.len().to_string();
    let acc = group.begin_array(ctx, &cap);
    for i in args {
        let value = reread_constructor_arg(ctx, group, i)?;
        group.push_array(ctx, acc, &value);
    }
    Ok(acc)
}

/// Marshal the `new`-site args into the value list a cross-module imported
/// constructor symbol expects. The source module compiled the standalone
/// `<class>_constructor(this, p0, …)` with `ctor.param_count` explicit slots,
/// laid out as `[fixed..., user_rest?, arguments?]`. A user `...rest` slot
/// (`ctor.has_rest`) must receive a PACKED ARRAY of every trailing arg — not
/// the first trailing arg passed raw — and the synthesized `arguments` slot
/// (`ctor.has_synthetic_arguments`, #10484) a packed array of EVERY arg.
/// Mirrors the inline-ctor `inline_constructor_param_values` packing and the
/// `method_has_rest` path for imported methods (#672). Returns exactly
/// `ctor.param_count` operands; missing fixed args are padded with
/// `undefined`.
///
/// `arg_count` is the number of `new`-site arguments, which occupy group
/// indices `0..arg_count` in order. Every argument, positional or packed, is
/// read from its root at its use; packed arrays live in the caller's group
/// from allocation through dispatch.
pub(super) fn marshal_imported_ctor_args(
    ctx: &mut FnCtx<'_>,
    ctor: &crate::codegen::ImportedCtor,
    arg_count: usize,
    group: &mut RootedGroup<'_>,
) -> Result<Vec<ImportedCtorArg>> {
    let param_count = ctor.param_count;
    let positional = |i: usize| {
        if i < arg_count {
            ImportedCtorArg::Operand(i)
        } else {
            ImportedCtorArg::Undefined
        }
    };
    let trailing = usize::from(ctor.has_rest) + usize::from(ctor.has_synthetic_arguments);
    if trailing > 0 && param_count >= trailing {
        let n_positional = param_count - trailing;
        let mut out: Vec<_> = (0..n_positional).map(positional).collect();
        if ctor.has_rest {
            let tail = n_positional.min(arg_count)..arg_count;
            out.push(ImportedCtorArg::Array(pack_imported_args_array(
                ctx, group, tail,
            )?));
        }
        if ctor.has_synthetic_arguments {
            out.push(ImportedCtorArg::Array(pack_imported_args_array(
                ctx,
                group,
                0..arg_count,
            )?));
        }
        Ok(out)
    } else {
        // No rest: positional, padded to `param_count` with `undefined`.
        // #6537 review: a call site passing MORE args than the imported
        // ctor's fixed arity must not emit excess operands — the compiled
        // `<class>_constructor` symbol has exactly `param_count` post-`this`
        // params; JS ignores extra ctor args.
        Ok((0..param_count).map(positional).collect())
    }
}

/// Run imported constructor `ctor` on the instance in `this_slot`, as the
/// parent of the class under construction: Construct(func, args, NewTarget)
/// (ECMA-262 13.3.7.1 step 6). The arguments are packed as the constructor's
/// module compiled it. The result is what `this` becomes, an object it returns
/// or the instance (10.2.2 step 13); the caller binds and stores it. The
/// `arg_count` arguments are the first operands of `group`, each rooted across
/// the packing.
pub(crate) fn call_imported_parent_ctor(
    ctx: &mut FnCtx<'_>,
    ctor: &crate::codegen::ImportedCtor,
    arg_count: usize,
    group: &mut RootedGroup<'_>,
    this_slot: &str,
) -> Result<String> {
    let marshalled = marshal_imported_ctor_args(ctx, ctor, arg_count, group)?;
    let values = marshalled
        .iter()
        .map(|arg| arg.reread(ctx, group))
        .collect::<Result<Vec<_>>>()?;
    let this = ctx.block().load(DOUBLE, this_slot);
    let mut operands = vec![(DOUBLE, this.as_str())];
    operands.extend(values.iter().map(|value| (DOUBLE, value.as_str())));
    let types = operands.iter().map(|(ty, _)| *ty).collect();
    ctx.pending_declares
        .push((ctor.symbol.clone(), DOUBLE, types));
    let returned = ctx.block().call(DOUBLE, &ctor.symbol, &operands);
    let this = ctx.block().load(DOUBLE, this_slot);
    Ok(super::emit_ctor_return_override(
        ctx, &this, &returned, false,
    ))
}

/// The effective constructor arity for `new <class>(...)`: the class's own
/// ctor params, else — for a subclass with no own ctor — the closest
/// ancestor-with-a-ctor's param count (the synthesized default ctor forwards
/// `super(...args)`). Matches the standalone-ctor signature emitted in
/// `codegen/artifacts.rs`, so callers pass the right number of args.

/// Emit a call to the shared standalone `<class>_constructor` symbol and
/// return the raw value it produced. The standalone ctor function returns
/// `undefined` for an ordinary constructor (implicit `return this`) or the
/// explicitly-returned value for a `return <expr>` body — the caller applies
/// `js_ctor_return_override` to that raw value to honor ECMAScript's
/// constructor-return-override rule (a returned object/function replaces the
/// freshly-allocated `this`). Returns `None` when no standalone symbol exists.
pub(super) fn call_local_constructor_symbol(
    ctx: &mut FnCtx<'_>,
    class: &perry_hir::Class,
    obj_box: &str,
    args: &[Expr],
    lowered_args: &[String],
    caps_absent_from_args: bool,
) -> Option<String> {
    // A wide literal shape has no constructor function: the birth runs its
    // assignment loop over the values it holds (a chunked birth's head).
    let held = crate::expr::literal_chunks::held_len(args).min(lowered_args.len());
    if let Some(ret) =
        crate::codegen::literal_constructor::initialize(ctx, class, obj_box, &lowered_args[..held])
    {
        return Some(ret);
    }
    let ctor_method_name = format!("{}_constructor", class.name);
    let ctor_name = ctx
        .methods
        .get(&(class.name.clone(), ctor_method_name))
        .cloned()?;
    // The standalone `<class>_constructor` symbol's signature is the class's
    // OWN ctor params, OR — when the class has no own ctor — the closest
    // ancestor-with-a-ctor's params (codegen/artifacts.rs synthesizes the
    // default ctor `constructor(...args) { super(...args) }` with that adopted
    // signature). Mirror that here so we pass the constructor arguments through
    // this nested-construction path. Reading `param_count` from `class.constructor`
    // alone yielded 0 for a no-own-ctor subclass, so `new Sub(arg)` issued inside a
    // method of `Sub` (the recursion-guarded symbol-call path) dropped every arg —
    // the synthesized ctor's forwarded params then read uninitialized and the
    // inherited `this.x = arg` stored garbage. Pervasive in zod (`new ZodNumber({…})`
    // from `_addCheck`, where ZodNumber has no own ctor and ZodType does).
    let param_count = effective_constructor_param_count(ctx, class);
    let undef_lit = double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
    // When the ctor's signature is statically known, build per-param values
    // with the SAME packing rules the inline path uses — a rest param or the
    // synthesized `arguments` param receives a PACKED ARRAY, not a raw
    // positional value. Pre-fix, `new Kid({...})` from a method of Kid (the
    // recursion-guarded symbol-call path) shoved the user arg RAW into the
    // ctor's synthetic `arguments` slot; `super(...arguments)` then spread
    // an object with no `length` and the parent ctor saw zero args
    // (vendored zod's `z.number().int()` chain — `_addCheck` →
    // `new ZodNumber({…})` → `constructor(){ super(...arguments) }`).
    let effective_params: Option<Vec<perry_hir::Param>> = {
        let mut found = class.constructor.as_ref().map(|c| c.params.clone());
        if found.is_none() {
            let mut parent = class.extends_name.as_deref().map(|s| s.to_string());
            while let Some(pname) = parent {
                match ctx.classes.get(&pname).copied() {
                    Some(pc) => {
                        if let Some(pctor) = pc.constructor.as_ref() {
                            found = Some(pctor.params.clone());
                            break;
                        }
                        parent = pc.extends_name.as_deref().map(|s| s.to_string());
                    }
                    None => break,
                }
            }
        }
        found
    };
    let capture_fill = ctx
        .class_ids
        .get(&class.name)
        .copied()
        .map(|cid| CaptureFill {
            cid,
            caps_absent_from_args,
        });
    let mut ctor_values = if let Some(params) = effective_params {
        inline_constructor_param_values_with_class(ctx, &params, lowered_args, capture_fill)
    } else {
        let imported = ctx.imported_class_ctors;
        match crate::codegen::imported_parent_ctor(class, ctx.classes, imported)
            .and_then(|(_, ctor)| Some((ctor, ctor.fixed_params()?)))
        {
            Some((ctor, fixed)) => {
                let named = lowered_args.iter().take(fixed).cloned();
                let missing = std::iter::repeat_n(undef_lit.clone(), fixed);
                let mut values: Vec<String> = named.chain(missing).take(fixed).collect();
                if ctor.has_rest {
                    let rest = lowered_args.get(fixed..).unwrap_or_default();
                    values.push(pack_lowered_args_array(ctx, rest));
                }
                if ctor.has_synthetic_arguments {
                    values.push(pack_lowered_args_array(ctx, lowered_args));
                }
                values
            }
            None => lowered_args.to_vec(),
        }
    };
    ctor_values.truncate(param_count);
    while ctor_values.len() < param_count {
        ctor_values.push(undef_lit.clone());
    }

    let mut ctor_args: Vec<(crate::types::LlvmType, &str)> =
        Vec::with_capacity(1 + ctor_values.len());
    ctor_args.push((DOUBLE, obj_box));
    for arg in &ctor_values {
        ctor_args.push((DOUBLE, arg.as_str()));
    }
    Some(ctx.block().call(DOUBLE, &ctor_name, &ctor_args))
}
