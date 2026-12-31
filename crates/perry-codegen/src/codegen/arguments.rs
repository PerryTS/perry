use std::collections::HashSet;

use perry_hir::{Expr, Param, Stmt};

use crate::block::LlBlock;
use crate::expr::{FnCtx, nanbox_pointer_inline};
use crate::nanbox::double_literal;
use crate::types::{DOUBLE, I8, I32, I64, PTR};

/// Internal-only declared type used by the direct-call clone whose trailing
/// synthetic `arguments` slot carries the already boxed argument count.
/// Source HIR can never name this type: the marker is attached only to a
/// cloned method immediately before codegen.
pub(crate) const SYNTHETIC_ARGUMENTS_LENGTH_TYPE: &str = "__perry_arguments_length_scalar";

/// Additive direct-call ABI for methods proved to observe `arguments` only
/// through exact `.length` reads. The public method keeps its ordinary marked
/// Array/Arguments ABI for runtime dispatch and reflection.
pub(crate) fn arguments_length_method_name(public_name: &str) -> String {
    format!("{public_name}$arguments_length")
}

pub(crate) enum ArgumentsCallee<'a> {
    Undefined,
    FunctionWrapper(&'a str),
    CurrentClosure,
}

/// What the trailing slot of a body holds instead of the argument bundle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArgumentSlot {
    /// R-ARGC: the argument count, a Number.
    Count,
    /// R-ARGV: the address, in the bits of a double, of `1 + width` words in
    /// the caller's frame: the argument count and the first `width` arguments,
    /// `undefined` where the call passed fewer. The body copies them into
    /// roots of its own before anything can collect
    /// ([`unpack_argument_values`]).
    Values(u32),
}

/// The plain functions whose body takes no bundle, by FuncId.
pub(crate) type ArgumentSlots = std::collections::HashMap<u32, ArgumentSlot>;

/// The most leading arguments a call hands over by value.
const MAX_ARGUMENT_VALUES: u32 = 8;

/// The roots of a body that takes [`ArgumentSlot::Values`].
#[derive(Clone, Debug)]
pub(crate) struct ArgumentValues {
    /// The argument count, a Number.
    count: String,
    /// One rooted slot per leading argument.
    slots: Vec<String>,
}

/// Every compiler-selected arguments length representation uses the same
/// lowering. The object form validates the live birth shape at each read.
pub(crate) fn lower_arguments_length(
    ctx: &mut FnCtx<'_>,
    object: &Expr,
    property: &str,
) -> anyhow::Result<Option<String>> {
    if property != "length" {
        return Ok(None);
    }
    if let Expr::LocalGet(id) = object {
        if slot_is_argument_count(ctx, *id) {
            return crate::expr::lower_expr(ctx, object).map(Some);
        }
        if let Some(length) = lower_elided_arguments_length(ctx, *id) {
            return Ok(Some(length));
        }
    }
    if matches!(crate::type_analysis::static_type_of(ctx, object), Some(perry_hir::types::Type::Named(name)) if name == "__perry_arguments_object")
    {
        use crate::expr::index_get::arguments_rep;
        let args = crate::expr::lower_expr(ctx, object)?;
        // R-ARGS-REP: a receiver the facts pick reads named slot 0 while it
        // keeps its birth word; the miss is the runtime length read.
        let arm =
            arguments_rep::picked(ctx, object).then(|| arguments_rep::begin_length(ctx, &args));
        let length = ctx
            .block()
            .call(DOUBLE, "js_arguments_length_value", &[(DOUBLE, &args)]);
        return Ok(Some(match arm {
            Some(arm) => arguments_rep::finish(ctx, arm, &length),
            None => length,
        }));
    }
    Ok(None)
}

/// Body metadata selects the synthetic object ABI. The ordinary Array ABI
/// remains for elided reads and for bodies with an explicit user rest Array.
pub(crate) fn arguments_object_flags(params: &[Param], body: &[Stmt]) -> u32 {
    let Some(param) = params.iter().find(|p| p.arguments_object.is_some()) else {
        return 0;
    };
    let meta = param.arguments_object.as_ref().unwrap();
    if params
        .iter()
        .any(|p| p.is_rest && p.arguments_object.is_none())
        || arguments_elision(params, body).is_some()
        || !arguments_observed_on_every_path(body, param.id, meta.mapped_parameter_ids.is_empty())
    {
        return 0;
    }
    // Every successful body path necessarily observes the binding. Runtime
    // dispatch may therefore birth the final object straight from its rooted
    // values, avoiding an intermediate Array and its snapshot copy. Bodies
    // with a path avoiding observation retain lazy snapshot admission.
    crate::runtime_abi::FN_ARGUMENTS_OBJECT
        | if meta.restricted_callee {
            crate::runtime_abi::FN_ARGUMENTS_RESTRICTED
        } else {
            0
        }
        | if !meta.mapped_parameter_ids.is_empty() {
            crate::runtime_abi::FN_ARGUMENTS_MAPPED
        } else {
            0
        }
}

fn arguments_observed_on_every_path(body: &[Stmt], id: u32, defer_apply: bool) -> bool {
    fn observes(expr: &Expr, id: u32, defer_apply: bool) -> bool {
        let observes = |e: &Expr, id: u32| observes(e, id, defer_apply);
        match expr {
            // G8: a forwarding apply reads the binding at the site itself,
            // where an unborn object is answered by its bundle
            // ([`deferred_forward_apply_binding`]).
            Expr::Call { callee, args, .. } | Expr::RegionCall { callee, args, .. }
                if defer_apply && is_forward_apply_of(expr, id) =>
            {
                observes(callee, id) || observes(&args[0], id)
            }
            Expr::LocalGet(local) => *local == id,
            Expr::PropertyGet { object, .. } => observes(object, id),
            Expr::IndexGet { object, index, .. } | Expr::RegionOut { object, index, .. } => {
                observes(object, id) || observes(index, id)
            }
            Expr::Unary { operand, .. } => observes(operand, id),
            Expr::Binary { left, right, .. } | Expr::Compare { left, right, .. } => {
                observes(left, id) || observes(right, id)
            }
            Expr::Logical { left, .. } => observes(left, id),
            Expr::Conditional {
                condition,
                then_expr,
                else_expr,
                ..
            } => observes(condition, id) || (observes(then_expr, id) && observes(else_expr, id)),
            Expr::Sequence(exprs) => exprs.iter().any(|expr| observes(expr, id)),
            Expr::Call { callee, args, .. } | Expr::RegionCall { callee, args, .. } => {
                observes(callee, id) || args.iter().any(|arg| observes(arg, id))
            }
            Expr::CallSpread { callee, args, .. } => {
                observes(callee, id)
                    || args.iter().any(|arg| match arg {
                        perry_hir::CallArg::Expr(expr) | perry_hir::CallArg::Spread(expr) => {
                            observes(expr, id)
                        }
                    })
            }
            Expr::NativeMethodCall { object, args, .. } => {
                object.as_deref().is_some_and(|object| observes(object, id))
                    || args.iter().any(|arg| observes(arg, id))
            }
            Expr::StaticMethodCall { args, .. } | Expr::SuperMethodCall { args, .. } => {
                args.iter().any(|arg| observes(arg, id))
            }
            Expr::Closure { captures, .. } => captures.contains(&id),
            _ => false,
        }
    }

    // Track only paths which have not observed the binding: a fallthrough
    // can reach a later observation, while an exit cannot. Observed paths
    // need no further analysis. Unknown control flow fails closed.
    const FALLTHROUGH: u8 = 1;
    const EXIT: u8 = 2;
    fn unobserved_paths(body: &[Stmt], id: u32, defer_apply: bool) -> u8 {
        let observes = |e: &Expr, id: u32| observes(e, id, defer_apply);
        let unobserved_paths = |b: &[Stmt], id: u32| unobserved_paths(b, id, defer_apply);
        let mut paths = FALLTHROUGH;
        for stmt in body {
            if paths & FALLTHROUGH == 0 {
                break;
            }
            let next = match stmt {
                Stmt::Expr(expr) => {
                    if observes(expr, id) {
                        0
                    } else {
                        FALLTHROUGH
                    }
                }
                Stmt::Let { init, .. } => {
                    if init.as_ref().is_some_and(|expr| observes(expr, id)) {
                        0
                    } else {
                        FALLTHROUGH
                    }
                }
                Stmt::PreallocateBoxes(_) | Stmt::PreallocateTdzBoxes(_) => FALLTHROUGH,
                Stmt::Return(expr, _) => {
                    if expr.as_ref().is_some_and(|expr| observes(expr, id)) {
                        0
                    } else {
                        EXIT
                    }
                }
                Stmt::Throw(expr) => {
                    if observes(expr, id) {
                        0
                    } else {
                        EXIT
                    }
                }
                Stmt::If {
                    condition,
                    then_branch,
                    else_branch,
                } => {
                    if observes(condition, id) {
                        0
                    } else {
                        unobserved_paths(then_branch, id)
                            | else_branch
                                .as_ref()
                                .map_or(FALLTHROUGH, |body| unobserved_paths(body, id))
                    }
                }
                _ => FALLTHROUGH | EXIT,
            };
            paths = (paths & EXIT) | next;
        }
        paths
    }
    unobserved_paths(body, id, defer_apply) == 0
}

/// A mapped parameter is boxed so the sloppy-mode object and the parameter
/// share one cell. An elided object aliases nothing, so its parameters keep
/// ordinary slots — `body` is the same proof input
/// [`materialize_arguments_object`] receives (`None` never elides).
pub(crate) fn add_arguments_mapped_boxes(
    params: &[Param],
    body: Option<&[Stmt]>,
    boxed_vars: &mut HashSet<u32>,
) {
    if body.is_some_and(|body| arguments_elision(params, body).is_some()) {
        return;
    }
    for (_, param_id) in mapped_arguments_params(params) {
        boxed_vars.insert(param_id);
    }
}

pub(crate) fn store_param_slot(
    blk: &mut LlBlock,
    param: &Param,
    boxed_vars: &HashSet<u32>,
    scope_map: &crate::scope_env::ScopeMap,
    arg_name: &str,
) -> String {
    let boxed_param = boxed_vars.contains(&param.id)
        && param.arguments_object.is_none()
        && !crate::scope_env::is_seeded_param(scope_map, param.id);
    let slot = blk.alloca(if boxed_param { I64 } else { DOUBLE });
    // Incoming arguments are JSValues, including homes that will later
    // hold a raw cell pointer. Access encoding follows each write/read.
    blk.store(DOUBLE, arg_name, &slot);
    slot
}

/// After every incoming parameter has a root slot, replace boxed parameters'
/// value words with freshly allocated GC cells. An allocation can collect, so
/// boxing during the initial spill loop would lose the later arguments.
/// Returns the boxed parameters: their roots hold a cell from entry on. A
/// parameter that joins a scope group keeps its value; the group statement
/// moves it into the object (`crate::scope_env`).
pub(crate) fn box_rooted_parameter_slots(
    lf: &mut crate::function::LlFunction,
    params: &[Param],
    boxed_vars: &HashSet<u32>,
    scope_map: &crate::scope_env::ScopeMap,
    slots: &std::collections::HashMap<u32, String>,
) -> Vec<u32> {
    let mut boxed = Vec::new();
    for p in params {
        if !boxed_vars.contains(&p.id)
            || p.arguments_object.is_some()
            || crate::scope_env::is_seeded_param(scope_map, p.id)
        {
            continue;
        }
        if let Some(slot) = slots.get(&p.id) {
            // All incoming arguments are rooted before the first allocation.
            let blk = lf.block_mut(0).expect("parameter entry");
            let value = blk.load(DOUBLE, slot);
            let bits = blk.bitcast_double_to_i64(&value);
            let cell = blk.call(I64, "js_box_alloc_bits", &[(I64, &bits)]);
            blk.store(I64, &cell, slot);
            boxed.push(p.id);
        }
    }
    boxed
}

pub(crate) fn materialize_arguments_object(
    ctx: &mut FnCtx<'_>,
    params: &[Param],
    body: Option<&[Stmt]>,
    callee: ArgumentsCallee<'_>,
    values: Option<ArgumentValues>,
) {
    let Some(synth_param) = params.iter().find(|p| p.arguments_object.is_some()) else {
        return;
    };
    let Some(meta) = synth_param.arguments_object.as_ref() else {
        return;
    };
    // Call lowering has already bundled every supplied argument into the
    // synthesized slot as a marked Array. When the body only reads
    // `arguments.length` and `arguments[k]`, that bundle answers both and a
    // full ECMAScript Arguments object would only add allocation, descriptor
    // and registry bookkeeping, and GC pressure (#8807, #10509). Keep the
    // existing conservative materialization path for every other use
    // (including callers that cannot provide a body).
    if body.is_some_and(|body| arguments_elision(params, body).is_some()) {
        // The direct-call clone's slot already carries the scalar count, and
        // property lowering reads it straight off that slot.
        if matches!(
            &synth_param.ty,
            perry_hir::types::Type::Named(name) if name == SYNTHETIC_ARGUMENTS_LENGTH_TYPE
        ) {
            if let Some(values) = values {
                ctx.elided_arguments.insert(
                    synth_param.id,
                    ElidedArguments {
                        restricted_callee: meta.restricted_callee,
                        callee: callee.into(),
                        length_slot: values.count.clone(),
                        deferred: None,
                        values: Some(values),
                    },
                );
            }
            return;
        }
        let Some(arguments_slot) = ctx.locals.get(&synth_param.id).cloned() else {
            return;
        };
        // The bundle is private to this call and nothing below can write it
        // (that is the proof), so its length is read once, here.
        let raw_args = ctx.block().load(DOUBLE, &arguments_slot);
        let raw_bits = ctx.block().bitcast_double_to_i64(&raw_args);
        let len = crate::expr::array_length::emit_array_length_i32(ctx, &raw_bits);
        let len = ctx.block().uitofp(I32, &len, DOUBLE);
        let length_slot = ctx.func.alloca_entry(DOUBLE);
        ctx.block().store(DOUBLE, &len, &length_slot);
        ctx.elided_arguments.insert(
            synth_param.id,
            ElidedArguments {
                restricted_callee: meta.restricted_callee,
                callee: callee.into(),
                length_slot,
                deferred: None,
                values: None,
            },
        );
        return;
    }
    if body.is_some_and(|body| {
        arguments_observed_on_every_path(body, synth_param.id, meta.mapped_parameter_ids.is_empty())
    }) {
        // The same proof selects direct object birth in JsFunctionInfo.
        // No readiness state or collecting LocalGet is needed once entry
        // materialization has established the binding's final identity.
        emit_arguments_object(ctx, params, callee);
        return;
    }
    let ready = ctx.func.alloca_entry(I8);
    // An inline constructor shares its caller's native frame, so reset at
    // this dynamic entry too (a constructor site may execute in a loop).
    ctx.block().store(I8, "0", &ready);
    ctx.elided_arguments.insert(
        synth_param.id,
        ElidedArguments {
            restricted_callee: meta.restricted_callee,
            callee: callee.into(),
            length_slot: String::new(),
            values: None,
            deferred: Some(DeferredArguments {
                params: params.to_vec(),
                ready,
            }),
        },
    );
    if body.is_some_and(crate::codegen::helpers::body_has_fixed_generator_state) {
        // Iterator state retains the incoming parameter binding beyond this
        // call. Materialize at that escape even before a resumed body reads it.
        ensure_arguments_object(ctx, synth_param.id);
    }
}

pub(crate) fn arguments_read_may_collect(ctx: &FnCtx<'_>, id: u32) -> bool {
    ctx.elided_arguments
        .get(&id)
        .is_some_and(|binding| binding.deferred.is_some())
}

/// Read/escape is the only birth point. The caller's snapshot and mapped
/// parameter cells already occupy ordinary statepoint roots. A closure birth
/// calls this before capturing the binding, so no deferred frame can escape.
pub(crate) fn ensure_arguments_object(ctx: &mut FnCtx<'_>, id: u32) {
    let Some(binding) = ctx.elided_arguments.get(&id).cloned() else {
        return;
    };
    let Some(deferred) = binding.deferred else {
        return;
    };
    let birth_idx = ctx.new_block("arguments.birth");
    let ready_idx = ctx.new_block("arguments.ready");
    let birth_label = ctx.block_label(birth_idx);
    let ready_label = ctx.block_label(ready_idx);
    let ready = ctx.block().load(I8, &deferred.ready);
    let ready = ctx.block().icmp_ne(I8, &ready, "0");
    ctx.block().cond_br(&ready, &ready_label, &birth_label);
    ctx.current_block = birth_idx;
    let callee = match &binding.callee {
        ElidedArgumentsCallee::Undefined => ArgumentsCallee::Undefined,
        ElidedArgumentsCallee::FunctionWrapper(wrapper) => {
            ArgumentsCallee::FunctionWrapper(wrapper)
        }
        ElidedArgumentsCallee::CurrentClosure => ArgumentsCallee::CurrentClosure,
    };
    emit_arguments_object(ctx, &deferred.params, callee);
    ctx.block().store(I8, "1", &deferred.ready);
    ctx.block().br(&ready_label);
    ctx.current_block = ready_idx;
}

/// G8: `X.apply(y, arguments)` with exactly these two arguments, the second
/// the local `id`.
pub(crate) fn is_forward_apply_of(expr: &Expr, id: u32) -> bool {
    matches!(expr, Expr::Call { callee, args, .. } | Expr::RegionCall { callee, args, .. }
        if args.len() == 2
            && matches!(&args[1], Expr::LocalGet(l) if *l == id)
            && matches!(callee.as_ref(), Expr::PropertyGet { property, .. } if property == "apply"))
}

/// G8: the deferred binding `operand` names when a forwarding apply may hand
/// an unborn object's bundle to the intrinsic `Function.prototype.apply`: the
/// binding is deferred (its slot holds the caller's bundle until the birth)
/// and maps no parameter, so until the birth the bundle holds exactly the
/// object's elements, nothing writes it and nothing has observed the object.
/// CreateListFromArrayLike of the bundle is then the object's list. The site
/// births the object only when `apply` is not the intrinsic
/// ([`ensure_arguments_object`]); a born object is passed as itself.
pub(crate) fn deferred_forward_apply_binding(ctx: &FnCtx<'_>, operand: &Expr) -> Option<u32> {
    let Expr::LocalGet(id) = operand else {
        return None;
    };
    let deferred = ctx.elided_arguments.get(id)?.deferred.as_ref()?;
    let synth = deferred
        .params
        .iter()
        .find(|p| p.arguments_object.is_some())?;
    synth
        .arguments_object
        .as_ref()?
        .mapped_parameter_ids
        .is_empty()
        .then_some(*id)
}

/// The deferred binding's slot as it stands: the bundle while the object is
/// unborn, the object after its birth.
pub(crate) fn emit_deferred_binding_value(ctx: &mut FnCtx<'_>, id: u32) -> String {
    let slot = ctx
        .locals
        .get(&id)
        .cloned()
        .expect("a deferred arguments binding has its slot");
    ctx.block().load(DOUBLE, &slot)
}

/// Assignment replaces the binding without needing its previous value.
pub(crate) fn note_arguments_assignment(ctx: &mut FnCtx<'_>, id: u32) {
    let ready = ctx
        .elided_arguments
        .get(&id)
        .and_then(|binding| binding.deferred.as_ref())
        .map(|deferred| deferred.ready.clone());
    if let Some(ready) = ready {
        ctx.block().store(I8, "1", &ready);
    }
}

fn emit_arguments_object(ctx: &mut FnCtx<'_>, params: &[Param], callee: ArgumentsCallee<'_>) {
    let synth_param = params
        .iter()
        .find(|p| p.arguments_object.is_some())
        .unwrap();
    let meta = synth_param.arguments_object.as_ref().unwrap();
    let Some(arguments_slot) = ctx.locals.get(&synth_param.id).cloned() else {
        return;
    };
    let restricted = if meta.restricted_callee { "1" } else { "0" };
    let raw_args = ctx.block().load(DOUBLE, &arguments_slot);
    let callee_value = if meta.restricted_callee {
        double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED))
    } else {
        match callee {
            ArgumentsCallee::Undefined => {
                double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED))
            }
            ArgumentsCallee::FunctionWrapper(wrapper) => {
                let wrap_info = ctx.block().fn_info_ref(wrapper);
                let closure_ptr =
                    ctx.block()
                        .call(I64, "js_closure_alloc_singleton", &[(PTR, &wrap_info)]);
                nanbox_pointer_inline(ctx.block(), &closure_ptr)
            }
            ArgumentsCallee::CurrentClosure => {
                // #7055: through the shadow-rooted slot when there is one — the
                // raw `%this_closure` register is not a GC root.
                let ptr = crate::expr::try_current_closure_ptr_value(ctx)
                    .unwrap_or_else(|| "%this_closure".to_string());
                nanbox_pointer_inline(ctx.block(), &ptr)
            }
        }
    };
    let mapped = mapped_arguments_params(params);
    // #11506: a mapped object is born with room for its parameter aliases, so
    // the `map_index` calls below only store into it. They must not be able
    // to collect: `args_obj` is a bare register across them.
    let mapped_count = mapped.iter().map(|&(index, _)| index + 1).max();
    let args_obj = match mapped_count {
        Some(mapped_count) if !meta.restricted_callee => ctx.block().call(
            I64,
            "js_arguments_object_alloc_mapped",
            &[
                (DOUBLE, &raw_args),
                (DOUBLE, &callee_value),
                (I32, &mapped_count.to_string()),
            ],
        ),
        _ => ctx.block().call(
            I64,
            "js_arguments_object_alloc",
            &[
                (DOUBLE, &raw_args),
                (DOUBLE, &callee_value),
                (I32, restricted),
            ],
        ),
    };
    for (arg_index, param_id) in mapped {
        if let Some(param_slot) = ctx.locals.get(&param_id).cloned() {
            // #10464: the object aliases the cell for its own lifetime.
            let box_ptr = ctx.block().load(I64, &param_slot);
            ctx.block().call_void(
                "js_arguments_object_map_index",
                &[
                    (I64, &args_obj),
                    (I32, &arg_index.to_string()),
                    (I64, &box_ptr),
                ],
            );
        }
    }
    let boxed_args = nanbox_pointer_inline(ctx.block(), &args_obj);
    ctx.block().store(DOUBLE, &boxed_args, &arguments_slot);
}

/// How far the synthesized Arguments object can be replaced by the raw
/// argument bundle call lowering already stores in its slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ArgumentsElision {
    /// Every use is an exact `arguments.length` read (#8807).
    LengthOnly,
    /// Every use is an `arguments.length` read, an `arguments[k]` value read
    /// (#10509) or a `...arguments` operand of a call (G8), no closure
    /// captures the binding, and no parameter a sloppy mapped object would
    /// alias can change. Reads lower through
    /// [`try_lower_elided_arguments_index_get`], spreads through
    /// [`emit_elided_arguments_spread_append`] and the stack form's admission.
    Reads,
}

/// The callee a cold `arguments[k]` read rebuilds the object with — the
/// owned form of [`ArgumentsCallee`] the prologue was handed.
#[derive(Clone, Debug)]
pub(crate) enum ElidedArgumentsCallee {
    Undefined,
    FunctionWrapper(String),
    CurrentClosure,
}

impl From<ArgumentsCallee<'_>> for ElidedArgumentsCallee {
    fn from(callee: ArgumentsCallee<'_>) -> Self {
        match callee {
            ArgumentsCallee::Undefined => Self::Undefined,
            ArgumentsCallee::FunctionWrapper(wrapper) => Self::FunctionWrapper(wrapper.into()),
            ArgumentsCallee::CurrentClosure => Self::CurrentClosure,
        }
    }
}

/// A function-local `arguments` binding whose slot holds the raw bundle
/// instead of an Arguments object (either [`ArgumentsElision`]).
#[derive(Clone, Debug)]
pub(crate) struct ElidedArguments {
    pub(crate) restricted_callee: bool,
    pub(crate) callee: ElidedArgumentsCallee,
    /// Entry-block `double` slot holding the bundle's length, stored once by
    /// the prologue.
    pub(crate) length_slot: String,
    pub(crate) deferred: Option<DeferredArguments>,
    /// R-ARGV: the arguments themselves; the binding has no bundle.
    values: Option<ArgumentValues>,
}

#[derive(Clone, Debug)]
pub(crate) struct DeferredArguments {
    params: Vec<Param>,
    ready: String,
}

/// Prove that replacing the synthesized Arguments object with its raw argument
/// bundle cannot be observed. The proof is deliberately fail-closed:
///
/// * HIR's canonical local-reference collector counts every use of the
///   synthetic local, including specialized local-bearing expressions such as
///   `ArrayPop(id)`, and that count must equal the `LocalGet`s the generic
///   expression traversal meets — so no use hides in a form this proof does
///   not model, and a traversal blind spot rejects rather than admits.
/// * Every one of those `LocalGet`s must be the receiver of an exact
///   `arguments.length` read or an `arguments[k]` read in value position. A
///   read in reference position — `delete arguments[k]`, or a call whose
///   callee is `arguments[k]` and so receives the object as `this` — rejects.
/// * Index reads additionally need the binding uncaptured (a closure body is
///   lowered without this function's elision state) and, for a sloppy mapped
///   object, every aliased parameter provably still holding its incoming value.
///
/// Parameter defaults are scanned with the body: they evaluate in the
/// function's scope and see the same binding.
pub(crate) fn arguments_elision(params: &[Param], body: &[Stmt]) -> Option<ArgumentsElision> {
    classify_arguments(params, body).map(|(elision, _)| elision)
}

/// [`arguments_elision`] with the uses it rests on.
fn classify_arguments(params: &[Param], body: &[Stmt]) -> Option<(ArgumentsElision, LocalUses)> {
    if crate::codegen::helpers::body_has_fixed_generator_state(body) {
        return None;
    }
    let synth_param = params.iter().find(|p| p.arguments_object.is_some())?;
    let meta = synth_param.arguments_object.as_ref()?;
    let uses = LocalUses::scan(body, params, synth_param.id);
    if !uses.only_value_reads() {
        return None;
    }
    if uses.index_reads == 0 && uses.spread_reads == 0 {
        return Some((ArgumentsElision::LengthOnly, uses));
    }
    if uses.captured {
        return None;
    }
    if !meta.mapped_parameter_ids.is_empty() {
        let rebound = crate::collectors::rebound_locals(body);
        for (_, param_id) in &meta.mapped_parameter_ids {
            let param_uses = LocalUses::scan(body, params, *param_id);
            if rebound.contains(param_id) || param_uses.refs != param_uses.local_gets {
                return None;
            }
        }
    }
    Some((ArgumentsElision::Reads, uses))
}

/// Syntactic uses of one local, as [`arguments_elision`] classifies them.
#[derive(Default)]
struct LocalUses {
    /// Every reference the canonical collector sees, including id-bearing
    /// forms (`LocalSet`, `Update`, `ArrayPop`, …) that are not `LocalGet`s.
    refs: usize,
    /// `LocalGet(id)` nodes met by the expression traversal.
    local_gets: usize,
    /// `id.length` reads.
    length_reads: usize,
    /// `id[k]` reads.
    index_reads: usize,
    /// How many leading arguments the `id[k]` reads name, `None` once one of
    /// them has a key that is not an integer literal.
    indexed: Option<u32>,
    /// `...id` operands directly in an `Expr::CallSpread`'s argument list.
    /// Every other spread form (`[...id]`, `new F(...id)`, `super(...id)`,
    /// `Math.max(...id)`, `a.push(...id)`) is an unclassified use.
    spread_reads: usize,
    /// `delete id[k]` / `delete id.p`, or a call whose callee is `id[k]` /
    /// `id.p` (the object becomes `this`).
    reference_uses: usize,
    /// A closure captures or references the local.
    captured: bool,
}

impl LocalUses {
    fn scan(body: &[Stmt], params: &[Param], id: u32) -> Self {
        let defaults: Vec<Stmt> = params
            .iter()
            .filter_map(|p| p.default.clone().map(Stmt::Expr))
            .collect();
        let mut uses = Self {
            indexed: Some(0),
            ..Self::default()
        };
        let mut refs = Vec::new();
        let mut visited_closures = HashSet::new();
        for stmt in body.iter().chain(&defaults) {
            perry_hir::collect_local_refs_stmt(stmt, &mut refs, &mut visited_closures);
        }
        uses.refs = refs.iter().filter(|r| **r == id).count();
        let mut note = |expr: &Expr| uses.note(expr, id);
        crate::collectors::for_each_expr_in_stmts(body, &mut note);
        crate::collectors::for_each_expr_in_stmts(&defaults, &mut note);
        uses
    }

    fn note(&mut self, expr: &Expr, id: u32) {
        let is_local = |e: &Expr| matches!(e, Expr::LocalGet(l) if *l == id);
        if let Expr::CallSpread { args, .. } = expr {
            self.spread_reads += args
                .iter()
                .filter(|a| matches!(a, perry_hir::CallArg::Spread(e) if is_local(e)))
                .count();
        }
        let is_member = |e: &Expr| {
            matches!(
                e,
                Expr::PropertyGet { object, .. } | Expr::IndexGet { object, .. } | Expr::RegionOut { object, .. }
                    if is_local(object)
            )
        };
        match expr {
            Expr::LocalGet(l) if *l == id => self.local_gets += 1,
            Expr::PropertyGet {
                object, property, ..
            } if property == "length" && is_local(object) => self.length_reads += 1,
            Expr::IndexGet { object, index, .. } | Expr::RegionOut { object, index, .. }
                if is_local(object) =>
            {
                self.index_reads += 1;
                self.indexed = self
                    .indexed
                    .zip(literal_index(index))
                    .map(|(width, k)| width.max(k + 1));
            }
            Expr::Delete(target) if is_member(target) => self.reference_uses += 1,
            Expr::Call { callee, .. }
            | Expr::RegionCall { callee, .. }
            | Expr::CallSpread { callee, .. }
                if is_member(callee) =>
            {
                self.reference_uses += 1
            }
            Expr::Closure { captures, body, .. } => {
                let mut refs = Vec::new();
                let mut visited_closures = HashSet::new();
                for stmt in body {
                    perry_hir::collect_local_refs_stmt(stmt, &mut refs, &mut visited_closures);
                }
                self.captured |= captures.contains(&id) || refs.contains(&id);
            }
            _ => {}
        }
    }

    fn only_value_reads(&self) -> bool {
        let reads = self.length_reads + self.index_reads + self.spread_reads;
        reads > 0
            && self.refs == self.local_gets
            && self.local_gets == reads
            && self.reference_uses == 0
    }
}

#[cfg(test)]
fn arguments_used_only_for_length(body: &[Stmt], arguments_id: u32) -> bool {
    let uses = LocalUses::scan(body, &[], arguments_id);
    uses.only_value_reads() && uses.index_reads == 0 && uses.spread_reads == 0
}

/// `arguments.length` on an elided binding: the bundle length the prologue
/// stored, instead of the property-IC miss a dynamic `.length` would take.
pub(crate) fn lower_elided_arguments_length(ctx: &mut FnCtx<'_>, id: u32) -> Option<String> {
    let binding = ctx.elided_arguments.get(&id)?;
    if binding.deferred.is_some() {
        return None;
    }
    let slot = binding.length_slot.clone();
    Some(ctx.block().load(DOUBLE, &slot))
}

/// Whether `expr` is an `arguments[k]` read [`try_lower_elided_arguments_index_get`]
/// owns — number-context tiers that would otherwise claim an untyped local's
/// element read must defer to it.
pub(crate) fn is_elided_arguments_index_get(ctx: &FnCtx<'_>, expr: &Expr) -> bool {
    matches!(
        expr,
        Expr::IndexGet { object, .. } | Expr::RegionOut { object, .. }
            if matches!(object.as_ref(), Expr::LocalGet(id) if ctx.elided_arguments.get(id).is_some_and(|binding| binding.deferred.is_none()))
    )
}

/// #10509: `arguments[k]` against an elided Arguments object
/// ([`ArgumentsElision::Reads`]). The slot holds the caller's marked Array, so
/// an own element is one runtime read. Any other key — `"callee"`, a symbol,
/// an inherited name, an out-of-range or fractional number — answers
/// `TAG_HOLE` and takes a cold call that builds the object the prologue would
/// have built and performs an ordinary `[[Get]]` on it, so the result is the
/// same value the materialized object would have produced.
pub(crate) fn try_lower_elided_arguments_index_get(
    ctx: &mut FnCtx<'_>,
    object: &Expr,
    index: &Expr,
) -> anyhow::Result<Option<String>> {
    let Expr::LocalGet(id) = object else {
        return Ok(None);
    };
    let Some(elided) = ctx.elided_arguments.get(id).cloned() else {
        return Ok(None);
    };
    if elided.deferred.is_some() {
        return Ok(None);
    }
    if let Some(values) = &elided.values {
        // An index the call did not pass is an ordinary `[[Get]]` on the
        // Arguments object, whose prototype `%Object.prototype%` never gains
        // an index (DEC 250): `undefined`, as its slot holds.
        let k = literal_index(index).expect("a body takes its arguments by value for literal keys");
        return Ok(Some(ctx.block().load(DOUBLE, &values.slots[k as usize])));
    }
    crate::rooting::with_operands_rooted(ctx, &[object, index], |ctx, vals| {
        let (raw_args, key) = (vals[0].clone(), vals[1].clone());
        let own = ctx.block().call(
            DOUBLE,
            "js_arguments_bundle_index_get",
            &[(DOUBLE, &raw_args), (DOUBLE, &key)],
        );
        let own_bits = ctx.block().bitcast_double_to_i64(&own);
        let not_own = ctx
            .block()
            .icmp_eq(I64, &own_bits, crate::nanbox::TAG_HOLE_I64);
        let slow_idx = ctx.new_cold_block("arguments_bundle.slow");
        let merge_idx = ctx.new_block("arguments_bundle.merge");
        let slow_label = ctx.block_label(slow_idx);
        let merge_label = ctx.block_label(merge_idx);
        let own_end = ctx.block().label.clone();
        ctx.block().cond_br(&not_own, &slow_label, &merge_label);

        ctx.current_block = slow_idx;
        let undefined = double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
        let (callee, wrapper) = if elided.restricted_callee {
            (undefined, "null".to_string())
        } else {
            match &elided.callee {
                ElidedArgumentsCallee::Undefined => (undefined, "null".to_string()),
                // The runtime materializes the singleton (from the wrapper's
                // `JsFunctionInfo`) after rooting its operands, so no
                // allocation sits between `key` and the call.
                ElidedArgumentsCallee::FunctionWrapper(wrapper) => {
                    (undefined, ctx.block().fn_info_ref(wrapper))
                }
                ElidedArgumentsCallee::CurrentClosure => {
                    let ptr = crate::expr::try_current_closure_ptr_value(ctx)
                        .unwrap_or_else(|| "%this_closure".to_string());
                    (nanbox_pointer_inline(ctx.block(), &ptr), "null".to_string())
                }
            }
        };
        let restricted = if elided.restricted_callee { "1" } else { "0" };
        let slow = ctx.block().call(
            DOUBLE,
            "js_arguments_bundle_get_slow",
            &[
                (DOUBLE, &raw_args),
                (DOUBLE, &key),
                (DOUBLE, &callee),
                (PTR, &wrapper),
                (I32, restricted),
            ],
        );
        let slow_end = ctx.block().label.clone();
        ctx.block().br(&merge_label);

        ctx.current_block = merge_idx;
        Ok(Some(
            ctx.block()
                .phi(DOUBLE, &[(&own, &own_end), (&slow, &slow_end)]),
        ))
    })
}

/// Write the words of [`ArgumentSlot::Values`] into `buffer`.
pub(crate) fn write_argument_values(
    blk: &mut LlBlock,
    buffer: &str,
    count: &str,
    values: &[String],
) {
    blk.store(DOUBLE, count, buffer);
    for (i, value) in values.iter().enumerate() {
        let word = blk.gep(DOUBLE, buffer, &[(I64, &(i + 1).to_string())]);
        blk.store(DOUBLE, value, &word);
    }
}

/// The slot value that names `buffer` ([`ArgumentSlot::Values`]).
pub(crate) fn argument_values_slot(blk: &mut LlBlock, buffer: &str) -> String {
    let address = blk.ptrtoint(buffer, I64);
    blk.bitcast_i64_to_double(&address)
}

/// The trailing slot of a direct call that passes `args` to a body which takes
/// `slot`. Nothing may collect between this and the call.
pub(crate) fn pass_argument_slot(
    ctx: &mut FnCtx<'_>,
    slot: ArgumentSlot,
    args: &[String],
) -> String {
    let count = double_literal(args.len() as f64);
    let ArgumentSlot::Values(width) = slot else {
        return count;
    };
    let mut values: Vec<String> = args.iter().take(width as usize).cloned().collect();
    let undefined = double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
    values.resize(width as usize, undefined);
    let buffer = ctx.func.alloca_entry_array(DOUBLE, values.len() + 1);
    let blk = ctx.block();
    write_argument_values(blk, &buffer, &count, &values);
    argument_values_slot(blk, &buffer)
}

/// The shadow roots [`unpack_argument_values`] binds.
pub(crate) fn value_roots(slot: Option<ArgumentSlot>) -> u32 {
    match slot {
        Some(ArgumentSlot::Values(width)) => width,
        _ => 0,
    }
}

/// R-ARGV: copy the caller's words into roots of this body, the first at
/// shadow index `first_root`, and leave the count in the trailing slot. It
/// belongs to the entry block, ahead of the first operation that can collect:
/// the caller's words are not roots.
pub(crate) fn unpack_argument_values(
    lf: &mut crate::function::LlFunction,
    params: &[Param],
    slot: Option<ArgumentSlot>,
    locals: &std::collections::HashMap<u32, String>,
    first_root: u32,
) -> Option<ArgumentValues> {
    let Some(ArgumentSlot::Values(width)) = slot else {
        return None;
    };
    let param = locals.get(&params.last()?.id)?;
    let blk = lf.block_mut(0).expect("parameter entry");
    let address = blk.load(DOUBLE, param);
    let address = blk.bitcast_double_to_i64(&address);
    let words = blk.inttoptr(I64, &address);
    let count = blk.load(DOUBLE, &words);
    blk.store(DOUBLE, &count, param);
    let values: Vec<String> = (1..=width)
        .map(|i| {
            let word = blk.gep(DOUBLE, &words, &[(I64, &i.to_string())]);
            blk.load(DOUBLE, &word)
        })
        .collect();
    let slots = values
        .iter()
        .enumerate()
        .map(|(i, value)| {
            let slot = blk.alloca(DOUBLE);
            blk.store(DOUBLE, value, &slot);
            if crate::codegen::helpers::precise_root_analysis_enabled() {
                let root = (first_root + i as u32).to_string();
                blk.call_void("js_shadow_slot_bind", &[(I32, &root), (PTR, &slot)]);
            }
            slot
        })
        .collect();
    Some(ArgumentValues {
        count: param.clone(),
        slots,
    })
}

/// G8: `...arguments` where the binding is elided ([`ArgumentsElision::Reads`]):
/// the operand lowers to the caller's private argument bundle, which holds
/// exactly the values the Arguments object would have held (no mapped
/// parameter changes, nothing can write the bundle).
pub(crate) fn is_elided_arguments_spread(ctx: &FnCtx<'_>, operand: &Expr) -> bool {
    matches!(operand, Expr::LocalGet(id)
        if ctx.elided_arguments.get(id).is_some_and(|binding| binding.deferred.is_none()))
}

/// Spreading an Arguments object runs its own `@@iterator`, which is
/// %Array.prototype.values% from birth (nothing can replace it on an elided
/// object), so only `%ArrayIteratorPrototype%.next` can make the walk
/// observable. `None`: the program never names that prototype (array
/// iteration facts bit 1), so the walk is the element copy unconditionally.
/// Otherwise an `i1` that is true when the copy is exact: the bundle passes
/// the complete array-spread proof (`js_array_destructure_needs_iterator`),
/// which includes `next` being the builtin (and conservatively also
/// `%Array.prototype%`'s iterator member, which an Arguments object never
/// reads; a refusal only takes the generic walk).
pub(crate) fn emit_elided_spread_admitted(ctx: &mut FnCtx<'_>, bundle: &str) -> Option<String> {
    if crate::expr::array_iteration_facts(&ctx.wpfacts) & 2 == 0 {
        return None;
    }
    let needs = ctx.block().call(
        I32,
        "js_array_destructure_needs_iterator",
        &[(DOUBLE, bundle)],
    );
    Some(ctx.block().icmp_eq(I32, &needs, "0"))
}

/// The generic walk's operand for an elided `...arguments`: the Arguments
/// object the prologue would have built, from the bundle. It is never kept
/// and its identity, `callee` and mapping are unobservable to the walk (an
/// iterator's [[IteratedObject]] is internal; mapped parameters are unchanged
/// by the elision proof), so an unmapped object with an undefined `callee`
/// iterates identically.
pub(crate) fn emit_elided_arguments_object(ctx: &mut FnCtx<'_>, bundle: &str) -> String {
    let undefined = double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
    let obj = ctx.block().call(
        I64,
        "js_arguments_object_alloc",
        &[(DOUBLE, bundle), (DOUBLE, &undefined), (I32, "0")],
    );
    nanbox_pointer_inline(ctx.block(), &obj)
}

/// G8: append an elided `...arguments` (its bundle `bundle`) to the rooted
/// argument accumulator: the bundle's elements when the walk is the element
/// copy ([`emit_elided_spread_admitted`]), else the complete drain over the
/// rebuilt object. The bundle itself never reaches the generic drain, which
/// would iterate it as an Array (through `%Array.prototype%[@@iterator]`).
pub(crate) fn emit_elided_arguments_spread_append(
    ctx: &mut FnCtx<'_>,
    acc: &mut crate::rooting::RootedAcc,
    bundle: &str,
) {
    use crate::rooting::Arg;
    let Some(admitted) = emit_elided_spread_admitted(ctx, bundle) else {
        let handle = crate::expr::unbox_to_i64(ctx.block(), bundle);
        acc.advance(ctx, "js_array_concat", &[Arg::Plain(I64, &handle)]);
        return;
    };
    if !acc.is_rooted() {
        // An un-rooted accumulator cannot be advanced on two arms; the
        // complete drain is exact on its own.
        let obj = emit_elided_arguments_object(ctx, bundle);
        acc.advance(ctx, "js_array_spread_append", &[Arg::Plain(DOUBLE, &obj)]);
        return;
    }
    let fast = ctx.new_block("argspread.copy");
    let slow = ctx.new_block("argspread.walk");
    let merge = ctx.new_block("argspread.merge");
    let fast_l = ctx.block_label(fast);
    let slow_l = ctx.block_label(slow);
    let merge_l = ctx.block_label(merge);
    ctx.block().cond_br(&admitted, &fast_l, &slow_l);
    ctx.current_block = fast;
    let handle = crate::expr::unbox_to_i64(ctx.block(), bundle);
    acc.advance(ctx, "js_array_concat", &[Arg::Plain(I64, &handle)]);
    ctx.block().br(&merge_l);
    ctx.current_block = slow;
    let obj = emit_elided_arguments_object(ctx, bundle);
    acc.advance(ctx, "js_array_spread_append", &[Arg::Plain(DOUBLE, &obj)]);
    ctx.block().br(&merge_l);
    ctx.current_block = merge;
}

/// Whether a method may expose the scalar-count direct-call clone.
///
/// This is deliberately stricter than the materialization elision above. A
/// user rest parameter still needs its own array, and a nested closure may
/// outlive the direct call, so both shapes remain on the public ABI even when
/// every syntactic use happens to be a `.length` read.
pub(crate) fn method_supports_arguments_length_direct_abi(method: &perry_hir::Function) -> bool {
    reads_only_argument_count(&method.params, &method.body)
}

/// R-ARGC: whether the only thing this body (parameter defaults included)
/// does with `arguments` is read `.length`, so its trailing slot can carry
/// the call's argument count itself. A user rest parameter keeps its own
/// array, a closure that captures the binding can outlive the call, and any
/// other use needs the arguments: those bodies keep the bundle.
pub(crate) fn reads_only_argument_count(params: &[Param], body: &[Stmt]) -> bool {
    argument_slot(params, body) == Some(ArgumentSlot::Count)
}

/// The form in which a body takes `arguments` when its trailing slot needs no
/// bundle: the count alone, or with it the leading arguments when every
/// `arguments[k]` it reads names one of them by a literal. A user rest
/// parameter keeps its own array, and `...arguments` needs all of them.
pub(crate) fn argument_slot(params: &[Param], body: &[Stmt]) -> Option<ArgumentSlot> {
    params.last().filter(|p| p.arguments_object.is_some())?;
    if params
        .iter()
        .any(|p| p.is_rest && p.arguments_object.is_none())
    {
        return None;
    }
    let (elision, uses) = classify_arguments(params, body)?;
    if elision == ArgumentsElision::LengthOnly {
        return (!uses.captured).then_some(ArgumentSlot::Count);
    }
    let width = uses.indexed.filter(|_| uses.spread_reads == 0)?;
    (width <= MAX_ARGUMENT_VALUES).then_some(ArgumentSlot::Values(width))
}

/// The element an integer literal key names, if it can be passed by value.
fn literal_index(key: &Expr) -> Option<u32> {
    match key {
        Expr::Integer(k) => u32::try_from(*k).ok(),
        Expr::Number(k)
            if k.fract() == 0.0 && (0.0..f64::from(MAX_ARGUMENT_VALUES)).contains(k) =>
        {
            Some(*k as u32)
        }
        _ => None,
    }
    .filter(|k| *k < MAX_ARGUMENT_VALUES)
}

/// The parameters of a body [`argument_slot`] admits, its
/// trailing slot typed as the count.
pub(crate) fn count_params(params: &[Param]) -> Vec<Param> {
    let mut params = params.to_vec();
    params
        .last_mut()
        .expect("a counting body has a synthetic parameter")
        .ty = perry_hir::types::Type::Named(SYNTHETIC_ARGUMENTS_LENGTH_TYPE.to_string());
    params
}

/// Whether the slot of local `id` holds the call's argument count itself
/// ([`count_params`]; [`unpack_argument_values`] leaves it there):
/// `id.length` is the slot's value.
pub(crate) fn slot_is_argument_count(ctx: &FnCtx<'_>, id: u32) -> bool {
    matches!(ctx.local_type_hint(&id), Some(perry_hir::types::Type::Named(name)) if name == SYNTHETIC_ARGUMENTS_LENGTH_TYPE)
}

/// Whether `id.length` on this local is the argument count an elided
/// `arguments` binding answers: a Number, whatever form its slot has.
pub(crate) fn local_length_is_argument_count(ctx: &FnCtx<'_>, id: u32) -> bool {
    slot_is_argument_count(ctx, id)
        || ctx
            .elided_arguments
            .get(&id)
            .is_some_and(|binding| binding.deferred.is_none())
}

pub(crate) fn mapped_arguments_params(params: &[Param]) -> Vec<(u32, u32)> {
    params
        .iter()
        .filter_map(|p| p.arguments_object.as_ref())
        .flat_map(|meta| meta.mapped_parameter_ids.iter().copied())
        .collect()
}

#[cfg(test)]
mod length_only_tests {
    use super::arguments_used_only_for_length;
    use perry_hir::{Expr, Stmt};

    const ARGUMENTS: u32 = 17;

    fn length() -> Expr {
        Expr::PropertyGet {
            byte_end: 0,
            object: Box::new(Expr::LocalGet(ARGUMENTS)),
            property: "length".to_string(),
            byte_offset: 0,
        }
    }

    #[test]
    fn accepts_exact_length_reads_at_arbitrary_depth() {
        let body = vec![Stmt::Return(
            Some(Expr::Binary {
                byte_offset: 0,
                op: perry_hir::BinaryOp::Add,
                left: Box::new(Expr::Integer(1)),
                right: Box::new(length()),
            }),
            0,
        )];
        assert!(arguments_used_only_for_length(&body, ARGUMENTS));
    }

    #[test]
    fn rejects_identity_index_and_mixed_uses() {
        assert!(!arguments_used_only_for_length(
            &[Stmt::Return(Some(Expr::LocalGet(ARGUMENTS)), 0)],
            ARGUMENTS
        ));
        assert!(!arguments_used_only_for_length(
            &[Stmt::Return(
                Some(Expr::IndexGet {
                    element_offset: 0,
                    byte_offset: 0,
                    byte_end: 0,
                    object: Box::new(Expr::LocalGet(ARGUMENTS)),
                    index: Box::new(Expr::Integer(0)),
                }),
                0
            )],
            ARGUMENTS
        ));
        assert!(!arguments_used_only_for_length(
            &[
                Stmt::Expr(length()),
                Stmt::Return(Some(Expr::LocalGet(ARGUMENTS)), 0),
            ],
            ARGUMENTS
        ));
    }

    #[test]
    fn rejects_specialized_local_bearing_operations() {
        let body = vec![
            Stmt::Expr(length()),
            Stmt::Return(Some(Expr::ArrayPop(ARGUMENTS)), 0),
        ];
        assert!(!arguments_used_only_for_length(&body, ARGUMENTS));
    }
}

#[cfg(test)]
mod elision_tests {
    use super::{
        ArgumentSlot, ArgumentsElision, MAX_ARGUMENT_VALUES, argument_slot, arguments_elision,
        reads_only_argument_count,
    };
    use perry_hir::types::Type;
    use perry_hir::{ArgumentsObjectMeta, Expr, Param, Stmt};

    const A: u32 = 3;
    const ARGUMENTS: u32 = 17;

    fn param(id: u32, name: &str) -> Param {
        Param {
            byte_offset: 0,
            id,
            name: name.to_string(),
            ty: Type::Any,
            default: None,
            decorators: Vec::new(),
            is_rest: false,
            optional: false,
            arguments_object: None,
        }
    }

    /// `(a, arguments)`; `mapped` makes it the sloppy simple-list shape whose
    /// object aliases `a`.
    fn params(mapped: bool) -> Vec<Param> {
        let mut synth = param(ARGUMENTS, "arguments");
        synth.is_rest = true;
        synth.arguments_object = Some(ArgumentsObjectMeta {
            strict: !mapped,
            simple_parameters: true,
            mapped_parameter_ids: if mapped { vec![(0, A)] } else { Vec::new() },
            restricted_callee: !mapped,
        });
        vec![param(A, "a"), synth]
    }

    fn args() -> Box<Expr> {
        Box::new(Expr::LocalGet(ARGUMENTS))
    }

    fn index(i: i64) -> Expr {
        Expr::IndexGet {
            element_offset: 0,
            byte_offset: 0,
            byte_end: 0,
            object: args(),
            index: Box::new(Expr::Integer(i)),
        }
    }

    fn length() -> Expr {
        Expr::PropertyGet {
            byte_end: 0,
            object: args(),
            property: "length".to_string(),
            byte_offset: 0,
        }
    }

    fn reads() -> Vec<Stmt> {
        vec![
            Stmt::Expr(length()),
            Stmt::Return(
                Some(Expr::IndexGet {
                    element_offset: 0,
                    byte_offset: 0,
                    byte_end: 0,
                    object: args(),
                    index: Box::new(Expr::Binary {
                        byte_offset: 0,
                        op: perry_hir::BinaryOp::Sub,
                        left: Box::new(length()),
                        right: Box::new(index(0)),
                    }),
                }),
                0,
            ),
        ]
    }

    #[test]
    fn a_body_takes_the_arguments_its_literal_keys_name() {
        let slot = |params: &[Param], reads: Vec<Expr>| {
            argument_slot(
                params,
                &reads.into_iter().map(Stmt::Expr).collect::<Vec<_>>(),
            )
        };
        let last = i64::from(MAX_ARGUMENT_VALUES) - 1;
        assert_eq!(
            slot(&params(false), vec![length()]),
            Some(ArgumentSlot::Count)
        );
        assert_eq!(
            slot(&params(false), vec![index(2), length(), index(0)]),
            Some(ArgumentSlot::Values(3))
        );
        assert_eq!(
            slot(&params(true), vec![index(last)]),
            Some(ArgumentSlot::Values(MAX_ARGUMENT_VALUES))
        );
        // Any key that is not one of the leading arguments needs the bundle.
        for key in [last + 1, -1] {
            assert_eq!(slot(&params(false), vec![index(0), index(key)]), None);
        }
        assert_eq!(argument_slot(&params(false), &reads()), None);
        // So does the binding itself, and a user rest parameter.
        let escapes = vec![index(0), Expr::LocalGet(ARGUMENTS)];
        assert_eq!(slot(&params(false), escapes), None);
        let mut with_rest = params(false);
        with_rest[0].is_rest = true;
        assert_eq!(slot(&with_rest, vec![index(0)]), None);
    }

    #[test]
    fn a_counting_body_reads_only_the_length_in_body_and_defaults() {
        let length = || Expr::PropertyGet {
            byte_end: 0,
            object: Box::new(Expr::LocalGet(ARGUMENTS)),
            property: "length".to_string(),
            byte_offset: 0,
        };
        let body = vec![Stmt::Return(Some(length()), 0)];
        assert!(reads_only_argument_count(&params(true), &body));
        assert!(reads_only_argument_count(&params(false), &body));
        // A default reads the same binding.
        let mut with_default = params(false);
        with_default[0].default = Some(length());
        assert!(reads_only_argument_count(&with_default, &body));
        with_default[0].default = Some(Expr::LocalGet(ARGUMENTS));
        assert!(!reads_only_argument_count(&with_default, &body));
        // A user rest parameter keeps its own array.
        let mut with_rest = params(false);
        with_rest[0].is_rest = true;
        assert!(!reads_only_argument_count(&with_rest, &body));
        // No use at all, or any other use, is not a count.
        assert!(!reads_only_argument_count(&params(false), &[]));
        let escapes = vec![Stmt::Return(Some(Expr::LocalGet(ARGUMENTS)), 0)];
        assert!(!reads_only_argument_count(&params(false), &escapes));
    }

    #[test]
    fn birth_abi_follows_materialization_and_parameter_mapping() {
        use super::arguments_object_flags;
        let escape = vec![Stmt::Return(Some(*args()), 0)];
        assert_eq!(arguments_object_flags(&params(false), &reads()), 0);
        assert_eq!(
            arguments_object_flags(&params(false), &escape),
            crate::runtime_abi::FN_ARGUMENTS_OBJECT | crate::runtime_abi::FN_ARGUMENTS_RESTRICTED
        );
        assert_eq!(
            arguments_object_flags(&params(true), &escape),
            crate::runtime_abi::FN_ARGUMENTS_OBJECT | crate::runtime_abi::FN_ARGUMENTS_MAPPED
        );
        let cold = vec![Stmt::If {
            condition: Expr::Bool(false),
            then_branch: escape.clone(),
            else_branch: Some(vec![Stmt::Return(Some(Expr::Number(1.0)), 0)]),
        }];
        assert_eq!(arguments_object_flags(&params(false), &cold), 0);
        let mut rest = params(false);
        rest[0].is_rest = true;
        assert_eq!(arguments_object_flags(&rest, &escape), 0);
    }

    #[test]
    fn guaranteed_observation_crosses_setup_and_both_branches() {
        use super::arguments_object_flags;
        let object =
            crate::runtime_abi::FN_ARGUMENTS_OBJECT | crate::runtime_abi::FN_ARGUMENTS_RESTRICTED;
        let observe = Stmt::Return(Some(*args()), 0);
        let setup = vec![Stmt::Expr(Expr::Number(1.0)), observe.clone()];
        assert_eq!(arguments_object_flags(&params(false), &setup), object);
        let branches = vec![Stmt::If {
            condition: Expr::LocalGet(A),
            then_branch: vec![observe.clone()],
            else_branch: Some(vec![observe.clone()]),
        }];
        assert_eq!(arguments_object_flags(&params(false), &branches), object);
        let early_exit = vec![
            Stmt::If {
                condition: Expr::LocalGet(A),
                then_branch: vec![Stmt::Return(Some(Expr::Number(0.0)), 0)],
                else_branch: None,
            },
            observe,
        ];
        assert_eq!(arguments_object_flags(&params(false), &early_exit), 0);
        let conditional = vec![Stmt::Return(
            Some(Expr::Logical {
                byte_offset: 0,
                op: perry_hir::LogicalOp::And,
                left: Box::new(Expr::Bool(false)),
                right: args(),
            }),
            0,
        )];
        assert_eq!(arguments_object_flags(&params(false), &conditional), 0);
    }

    #[test]
    fn length_and_index_reads_elide() {
        assert_eq!(
            arguments_elision(&params(false), &[Stmt::Return(Some(length()), 0)]),
            Some(ArgumentsElision::LengthOnly)
        );
        assert_eq!(
            arguments_elision(&params(false), &reads()),
            Some(ArgumentsElision::Reads)
        );
    }

    #[test]
    fn reference_positions_keep_the_object() {
        // `delete arguments[0]`, `delete arguments.length`: the raw bundle has
        // different own-property attributes.
        for target in [index(0), length()] {
            let mut body = reads();
            body.push(Stmt::Expr(Expr::Delete(Box::new(target))));
            assert_eq!(arguments_elision(&params(false), &body), None);
        }
        // `arguments[0]()`: the object is the callee's `this`.
        let mut body = reads();
        body.push(Stmt::Expr(Expr::Call {
            byte_end: 0,
            callee: Box::new(index(0)),
            args: Vec::new(),
            type_args: Vec::new(),
            byte_offset: 0,
            callee_text: None,
        }));
        assert_eq!(arguments_elision(&params(false), &body), None);
        // Identity escapes.
        let mut body = reads();
        body.push(Stmt::Expr(Expr::LocalGet(ARGUMENTS)));
        assert_eq!(arguments_elision(&params(false), &body), None);
    }

    /// `f(...arguments)` and `f(x, ...arguments, y)`.
    fn forward(regular: bool) -> Expr {
        let mut call_args = vec![perry_hir::CallArg::Spread(*args())];
        if regular {
            call_args.insert(0, perry_hir::CallArg::Expr(Expr::Integer(1)));
            call_args.push(perry_hir::CallArg::Expr(Expr::Integer(2)));
        }
        Expr::CallSpread {
            callee: Box::new(Expr::LocalGet(A)),
            args: call_args,
            type_args: Vec::new(),
            byte_offset: 0,
            byte_end: 0,
            callee_text: None,
        }
    }

    #[test]
    fn call_spread_forwarding_elides_as_reads() {
        // G8: a `...arguments` call operand is a read of every element, so it
        // needs the Reads proof (uncaptured, mapped parameters unchanged),
        // never the length-only one.
        for regular in [false, true] {
            let body = vec![Stmt::Return(Some(forward(regular)), 0)];
            assert_eq!(
                arguments_elision(&params(false), &body),
                Some(ArgumentsElision::Reads)
            );
            let mut mixed = reads();
            mixed.insert(0, Stmt::Expr(forward(regular)));
            assert_eq!(
                arguments_elision(&params(false), &mixed),
                Some(ArgumentsElision::Reads)
            );
        }
        assert!(!super::arguments_used_only_for_length(
            &[Stmt::Expr(length()), Stmt::Return(Some(forward(false)), 0)],
            ARGUMENTS
        ));
        // A written mapped parameter is visible through the object.
        let written = vec![
            Stmt::Expr(Expr::LocalSet(A, Box::new(Expr::Integer(9)))),
            Stmt::Return(Some(forward(false)), 0),
        ];
        assert_eq!(arguments_elision(&params(true), &written), None);
        assert_eq!(
            arguments_elision(&params(true), &written[1..]),
            Some(ArgumentsElision::Reads)
        );
    }

    #[test]
    fn other_spread_forms_keep_the_object() {
        // `[...arguments]`, `new F(...arguments)`, `super(...arguments)` and
        // a spread nested in an argument are not call-spread operands.
        let spread = perry_hir::CallArg::Spread(*args());
        for body in [
            vec![Stmt::Return(
                Some(Expr::NewDynamicSpread {
                    callee: Box::new(Expr::LocalGet(A)),
                    args: vec![spread.clone()],
                    byte_offset: 0,
                    byte_end: 0,
                    callee_text: None,
                }),
                0,
            )],
            vec![Stmt::Expr(Expr::SuperCallSpread(vec![spread.clone()]))],
            vec![Stmt::Return(
                Some(Expr::CallSpread {
                    callee: Box::new(Expr::LocalGet(A)),
                    args: vec![perry_hir::CallArg::Expr(*args())],
                    type_args: Vec::new(),
                    byte_offset: 0,
                    byte_end: 0,
                    callee_text: None,
                }),
                0,
            )],
        ] {
            assert_eq!(arguments_elision(&params(false), &body), None);
        }
    }

    #[test]
    fn a_parameter_default_is_part_of_the_proof() {
        let mut params = params(false);
        params[0].default = Some(Expr::LocalGet(ARGUMENTS));
        assert_eq!(arguments_elision(&params, &reads()), None);
        params[0].default = Some(index(1));
        assert_eq!(
            arguments_elision(&params, &reads()),
            Some(ArgumentsElision::Reads)
        );
    }

    #[test]
    fn a_mapped_parameter_must_keep_its_incoming_value() {
        let with = |extra: Stmt| {
            let mut body = vec![extra];
            body.extend(reads());
            arguments_elision(&params(true), &body)
        };
        assert_eq!(
            with(Stmt::Expr(Expr::LocalGet(A))),
            Some(ArgumentsElision::Reads)
        );
        assert_eq!(
            with(Stmt::Expr(Expr::LocalSet(A, Box::new(Expr::Integer(9))))),
            None
        );
        // `var a = 5` re-declaring the parameter reuses its id.
        assert_eq!(
            with(Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: A,
                name: "a".to_string(),
                ty: Type::Any,
                mutable: true,
                init: Some(Expr::Integer(5)),
            }),
            None
        );
        // Length reads never observe the aliasing.
        assert_eq!(
            arguments_elision(
                &params(true),
                &[
                    Stmt::Expr(Expr::LocalSet(A, Box::new(Expr::Integer(9)))),
                    Stmt::Return(Some(length()), 0),
                ]
            ),
            Some(ArgumentsElision::LengthOnly)
        );
    }
}

/// Does `property`, resolved against `class_name`'s ancestry, declare a USER
/// `...rest` parameter — as opposed to (or in addition to) the trailing
/// `arguments` slot #677 synthesizes?
///
/// #8040/#8162. Both spellings lower as `Param { is_rest: true }`, so
/// `method_has_rest` is true for either, and `method_has_synthetic_arguments`
/// only names the synthesized slot — the PAIR still cannot distinguish
/// "synthesized `arguments` only" from "user rest AND synthesized `arguments`",
/// and those fill a different number of trailing slots (`m(a, ...rest)` with an
/// `arguments` read is `[a, rest, arguments]`: TWO arrays, from two offsets).
/// The discriminator is `arguments_object`, which the synthesized parameter
/// carries and nothing else does.
///
/// Read off the class HIR, so a class the current module has no HIR for (an
/// imported class) reports `false`, leaving those call sites on the
/// one-trailing-slot behavior they had — `method_has_synthetic_arguments`
/// still covers the imported synth-only shape via its interface bit.
pub(crate) fn method_has_user_rest(
    ctx: &crate::expr::FnCtx<'_>,
    class_name: &str,
    property: &str,
) -> bool {
    let mut walk = Some(class_name.to_string());
    while let Some(cur) = walk {
        let class = ctx.classes.get(&cur);
        if let Some(f) = class.and_then(|c| c.methods.iter().find(|m| m.name == *property)) {
            return f
                .params
                .iter()
                .any(|p| p.is_rest && p.arguments_object.is_none());
        }
        walk = class.and_then(|c| c.extends_name.clone());
    }
    false
}
