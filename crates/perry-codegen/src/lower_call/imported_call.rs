//! A call of another module's exported function, whatever names it: a named
//! import (`f(…)`), a namespace member (`ns.f(…)`, and the same call behind an
//! uppercase local or an `export * as` barrel), with or without a spread.
//!
//! This is the one place that knows the cross-module calling convention. Each
//! of those call forms used to spell it out for itself, and the copies had
//! drifted: only the named-import one filled a callee's `arguments` from the
//! whole argument list, and none passed the namespace as the receiver.
//!
//! * A variable export's `perry_fn_*` symbol is the zero-argument getter of
//!   its value: read it, evaluate the arguments, call the value.
//! * A declared function's symbol is its body. A trailing `...rest` slot takes
//!   the arguments from its position on, an `arguments` slot takes all of
//!   them, and missing parameters are `undefined`.
//! * `ns.f(…)` is a method call: the namespace is the receiver. Only a callee
//!   that can read it gets it ([`ExportReceiver`], decided by the driver from
//!   the exporting module's HIR), and a declared function takes it through its
//!   value wrapper, the entry that has a receiver parameter.

use anyhow::Result;
use perry_hir::Expr;

use crate::codegen::ExportReceiver;
use crate::expr::body_call::{JS_THIS_UNDEFINED, js_body_param_types};
use crate::expr::{FnCtx, unbox_to_i64};
use crate::nanbox::double_literal;
use crate::rooting::RootedGroup;
use crate::types::{DOUBLE, I64};

/// An imported function as a call names it.
pub(crate) struct ImportedCallee {
    /// `perry_fn_<origin>__<name>`.
    pub symbol: String,
    /// The symbol is a variable export's value getter.
    pub is_var: bool,
    /// A namespace receiver fact for a variable export proves a const closure.
    known_closure: bool,
    /// What the `imported_func_*` tables file the callee's signature under.
    signature_key: String,
    /// What the callee does with the namespace it is called on; `None` when
    /// it gets no receiver.
    receiver: Option<ExportReceiver>,
}

impl ImportedCallee {
    /// A named import called by its local name: no receiver.
    pub(crate) fn named(ctx: &FnCtx<'_>, name: &str, symbol: String) -> Self {
        ImportedCallee {
            symbol,
            is_var: ctx.imported_vars.contains(name),
            known_closure: false,
            signature_key: name.to_string(),
            receiver: None,
        }
    }

    /// The export `namespace.member` names, or `None` when no compiled module
    /// backs it.
    ///
    /// The per-namespace maps come first (#680, #5922, #5924): two namespaces
    /// of one file can export the same bare name, and the flat maps then hold
    /// only one of them. They remain the fallback for a namespace that is no
    /// compiled module: a compiled one files every member it has.
    pub(crate) fn namespace_member(ctx: &FnCtx<'_>, namespace: &str, member: &str) -> Option<Self> {
        let source_prefix = ctx
            .namespace_member_prefixes
            .get(&(namespace.to_string(), member.to_string()))
            .or_else(|| {
                (!ctx.namespace_source_prefixes.contains_key(namespace))
                    .then(|| ctx.import_function_prefixes.get(member))
                    .flatten()
            })?;
        let origin_suffix = crate::expr::import_origin_suffix_ns(
            ctx.import_function_origin_names,
            ctx.namespace_member_origin_names,
            namespace,
            member,
        );
        let is_var = ctx
            .imported_vars
            .contains(&crate::namespace_member_var_key(namespace, member));
        let scoped_key = crate::namespace_member_func_key(namespace, member);
        let receiver_fact = ctx.imported_func_receivers.get(&scoped_key);
        let receiver = match receiver_fact {
            Some(ExportReceiver::Ignored) => None,
            Some(used) => Some(*used),
            // A variable export holds whatever its module put there. A symbol
            // that is no known function has no wrapper to take a receiver.
            None => is_var.then_some(ExportReceiver::Bound),
        };
        Some(ImportedCallee {
            symbol: crate::symbol_names::function(source_prefix, origin_suffix),
            is_var,
            known_closure: receiver_fact.is_some(),
            signature_key: if ctx.imported_func_param_counts.contains_key(&scoped_key) {
                scoped_key
            } else {
                member.to_string()
            },
            receiver,
        })
    }

    /// Whether the call passes the namespace as `this`.
    pub(crate) fn takes_receiver(&self) -> bool {
        self.receiver.is_some()
    }

    /// The callee's one declared slot is an array of every argument (a first
    /// `...rest`, or `arguments` with no parameters), so a spread call can
    /// hand its source-ordered argument array over as it is.
    pub(crate) fn takes_only_a_bundle(&self, ctx: &FnCtx<'_>) -> bool {
        !self.is_var
            && self.receiver.is_none()
            && ctx.imported_func_has_rest.contains(&self.signature_key)
            && ctx
                .imported_func_param_counts
                .get(&self.signature_key)
                .is_none_or(|&count| count == 1)
    }
}

/// The local of a namespace import, as the expression that reads the
/// namespace object.
pub(crate) fn namespace_local(name: &str) -> Expr {
    Expr::ExternFuncRef {
        name: name.to_string(),
        param_types: Vec::new(),
        return_type: perry_hir::types::Type::Any,
    }
}

/// Call `callee` with `args`. `namespace` is the expression the callee was
/// read from; it is evaluated, first, only when the callee takes a receiver.
pub(crate) fn lower_imported_call(
    ctx: &mut FnCtx<'_>,
    callee: &ImportedCallee,
    namespace: Option<&Expr>,
    args: &[Expr],
) -> Result<String> {
    if let Some(native) = native_function(ctx, callee, args)
        && let Some(result) = super::extern_func::try_lower_extern_func_call(ctx, &native, args)?
    {
        return Ok(result);
    }
    let mut receiver_group = crate::rooting::open_rooted_group(1);
    let receiver = match (callee.receiver, namespace) {
        (Some(used), Some(namespace)) => Some((used, receiver_group.lower(ctx, namespace, true)?)),
        _ => None,
    };
    let result = if callee.is_var {
        call_variable_export(ctx, callee, &receiver_group, receiver.map(|(_, i)| i), args)?
    } else {
        call_declared_export(ctx, callee, &receiver_group, receiver, args)?
    };
    receiver_group.release(ctx);
    Ok(result)
}

/// The function of a native file that `callee` only converts arguments for,
/// when `args` are as many as it takes: the call converts them itself. Any
/// other call goes through the callee, which fills up or drops.
fn native_function(ctx: &FnCtx<'_>, callee: &ImportedCallee, args: &[Expr]) -> Option<Expr> {
    if callee.is_var || callee.receiver.is_some() {
        return None;
    }
    let symbol = ctx.ffi_aliases.get(&callee.symbol)?;
    let (params, _) = ctx.ffi_signatures.get(symbol)?;
    (params.len() == args.len()).then(|| namespace_local(symbol))
}

/// The bits a callee gets as `this`, read below every collection point.
fn receiver_bits(
    ctx: &mut FnCtx<'_>,
    group: &RootedGroup<'_>,
    receiver: Option<usize>,
) -> Result<String> {
    let Some(i) = receiver else {
        return Ok(JS_THIS_UNDEFINED.to_string());
    };
    let value = group.reread(ctx, i)?;
    Ok(ctx.block().bitcast_double_to_i64(&value))
}

fn call_variable_export(
    ctx: &mut FnCtx<'_>,
    callee: &ImportedCallee,
    receiver_group: &RootedGroup<'_>,
    receiver: Option<usize>,
    args: &[Expr],
) -> Result<String> {
    ctx.pending_declares
        .push((callee.symbol.clone(), DOUBLE, vec![]));
    // The getter runs before the arguments: it is the callee reference, and an
    // argument may reassign the binding (#8036: the value then has to stay
    // rooted across them). It is rooted boxed, not as an address: an export
    // that is not callable has no address in its payload bits.
    let closure_box = ctx.block().call(DOUBLE, &callee.symbol, &[]);
    let arg_refs: Vec<&Expr> = args.iter().collect();
    let lowered_args = std::cell::RefCell::new(Vec::<String>::new());
    crate::rooting::with_rooted_accumulator(
        ctx,
        crate::rooting::Repr::Boxed,
        &closure_box,
        crate::rooting::any_operand_may_collect(ctx, args.iter()),
        |ctx, _closure| {
            crate::rooting::with_operands_rooted(ctx, &arg_refs, |_ctx, vals| {
                *lowered_args.borrow_mut() = vals.to_vec();
                Ok(())
            })
        },
        |ctx, closure_box| {
            let this = receiver_bits(ctx, receiver_group, receiver)?;
            // The getter can return a primitive. Check the boxed value after
            // evaluating the arguments, before its payload can reach a header read.
            let closure_handle = if callee.known_closure {
                unbox_to_i64(ctx.block(), closure_box)
            } else {
                crate::expr::ic_fast_split::emit_checked_callee_unbox(ctx, closure_box)
            };
            Ok(super::emit_closure_handle_call_this(
                ctx,
                &closure_handle,
                &this,
                &lowered_args.borrow(),
            ))
        },
    )
}

fn call_declared_export(
    ctx: &mut FnCtx<'_>,
    callee: &ImportedCallee,
    receiver_group: &RootedGroup<'_>,
    receiver: Option<(ExportReceiver, usize)>,
    args: &[Expr],
) -> Result<String> {
    let key = &callee.signature_key;
    let declared_count = ctx
        .imported_func_param_counts
        .get(key)
        .copied()
        .unwrap_or(args.len());
    let has_rest = ctx.imported_func_has_rest.contains(key);
    let only_arguments = ctx.imported_func_synthetic_arguments.contains(key);
    let rest_and_arguments = ctx.imported_func_rest_and_arguments.contains(key);
    let argument_slot = match receiver {
        Some((ExportReceiver::BoundCounted(slot), _)) => Some(slot),
        _ => None,
    };

    let (values, arg_group) = if has_rest && argument_slot.is_none() {
        let (fixed_count, mut bundles) =
            super::rest_param_bundles(declared_count, rest_and_arguments);
        if only_arguments {
            // #1816: the trailing slot is `arguments`, not a `...rest`.
            bundles[0] = super::RestBundle {
                from: 0,
                mark_arguments_object: true,
            };
        }
        super::lower_rest_call_args_rooted(ctx, args, fixed_count, &bundles)?
    } else {
        let (mut values, group) = super::lower_call_args_rooted(ctx, args)?;
        let undefined = double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
        if let Some(slot) = argument_slot {
            // R-ARGC, R-ARGV: the trailing slot is no bundle.
            let trailing = crate::codegen::arguments::pass_argument_slot(ctx, slot, &values);
            values.resize(declared_count.saturating_sub(1), undefined);
            values.push(trailing);
        } else {
            values.resize(values.len().max(declared_count), undefined);
        }
        (values, group)
    };

    let Some((_, receiver)) = receiver else {
        let types = std::iter::repeat_n(DOUBLE, values.len()).collect();
        ctx.pending_declares
            .push((callee.symbol.clone(), DOUBLE, types));
        return Ok(super::emit_rooted_call(
            ctx,
            &callee.symbol,
            &values,
            arg_group,
        ));
    };
    let this = receiver_bits(ctx, receiver_group, Some(receiver))?;
    let wrapper = format!("__perry_wrap_{}", callee.symbol);
    ctx.pending_declares
        .push((wrapper.clone(), DOUBLE, js_body_param_types(values.len())));
    // A declared function has no captures: its wrapper ignores the closure.
    let mut call_args = vec![(I64, "0"), (I64, this.as_str())];
    call_args.extend(values.iter().map(|v| (DOUBLE, v.as_str())));
    let result = ctx.block().call(DOUBLE, &wrapper, &call_args);
    arg_group.release(ctx);
    Ok(result)
}
