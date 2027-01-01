//! `recv.m(...args)` and `f(...args)`: the plain call's dispatch with a
//! different argument producer (THR2, DESIGN 2b).
//!
//! The receiver is evaluated first and the method is **selected before the
//! arguments**, on the same selector the plain call uses (`selected`: the
//! proven class id or the cased-implementor index, `0` = no compiled body).
//! An argument that adds an own method or rewrites the prototype slot cannot
//! change the body this site calls: the verdict is an SSA value taken before
//! any operand runs. Receivers no compiled body claims read their method
//! through the split method site before the arguments, as a plain observing
//! call does.
//!
//! Two producers feed the same selected arm:
//!
//! * **stack form**: exactly one spread operand, in any position, and every
//!   operand after it order-free (it runs no user code, so reading the
//!   source's elements after it is the value the drain would have read).
//!   From the first one with an effect on, they are evaluated below the
//!   admission, or below the drain that a refused source takes.
//!   The source is admitted when nobody can observe its iteration: in a
//!   program with no iteration write, the guarded element read's own guard
//!   inline (an ordinary unforwarded Array whose needed slots lie in its
//!   dense prefix; `guarded_array::emit_spread_stack_admission`), else
//!   `js_array_destructure_needs_iterator(src) == 0`. Admitted, the
//!   parameters come straight from the source: `j < pre ? pre[j] : k < len ? src[k] : post[k - len]`.
//!   No copy, no allocation, no arity cap. A miss joins the vector form.
//! * **vector form**: one argument array built in source order with the one
//!   spread drain (`js_array_spread_append`), then the same selected arm reads
//!   its parameters from it; the generic arm applies the vector.
//!
//! Rest and `arguments` bodies take the generic arm (their direct ABI
//! allocates the bundles; the vector already is one).
//!
//! `f(...args)` on a module function is the same producer with one arm
//! ([`emit_function`]): a fixed-arity body takes the stack or vector form; a
//! rest or `arguments` body takes the vector form, so its arrays are the
//! drain's fresh copy and never the caller's source. A local that holds
//! exactly one known plain body is called the same way ([`emit_value`]); a
//! refused source that is its last operand is applied to the function object,
//! which reads an Array in place where the vector would copy it.

use crate::lower_call::property_get::dynamic_dispatch::tower::TowerOwner;
use anyhow::Result;
use perry_hir::{CallArg, Expr};

use crate::expr::{FnCtx, unbox_to_i64};
use crate::nanbox::double_literal;
use crate::rooting::{self, Arg, Repr};
use crate::types::{DOUBLE, I1, I32, I64};

use super::tower::{
    emit_tower_pshape_call, report_call_one, tower_layout_proven, tower_pshape_route,
};

pub(super) struct Site<'a> {
    pub object: &'a Expr,
    pub property: &'a str,
    pub args: &'a [CallArg],
    pub implementors: &'a [(u32, String)],
    /// `(has_rest, has_synthetic_arguments, has_user_rest, declared_count)`.
    pub impl_meta: &'a [(bool, bool, bool, usize)],
    pub impl_owner: &'a [Option<String>],
    pub cased: &'a [bool],
    pub proven: Option<&'a (Vec<(u32, usize)>, bool)>,
    pub split: bool,
    pub call_byte_offset: u32,
    /// The call's member expression (the CALL-ONE site report's key).
    pub member: &'a Expr,
}

fn arg_expr(a: &CallArg) -> &Expr {
    match a {
        CallArg::Expr(e) | CallArg::Spread(e) => e,
    }
}

/// The selected arms this site calls directly: cased, fixed-arity bodies.
fn direct_arms(s: &Site<'_>) -> Vec<bool> {
    (0..s.implementors.len())
        .map(|i| {
            let (has_rest, has_synth, _, _) = s.impl_meta[i];
            s.cased[i]
                && !has_rest
                && !has_synth
                && !s.implementors[i].1.starts_with("perry_static_")
        })
        .collect()
}

/// The stack form's spread position: exactly one spread operand, and every
/// operand after it order-free.
fn stack_position(ctx: &FnCtx<'_>, args: &[CallArg]) -> Option<usize> {
    let mut spreads = args
        .iter()
        .enumerate()
        .filter(|(_, a)| matches!(a, CallArg::Spread(_)));
    let (k, _) = spreads.next()?;
    if spreads.next().is_some() {
        return None;
    }
    // A class instance whose `[Symbol.iterator]` member the site proves is
    // never an admitted array: its drain is the vector form's.
    if crate::proto_constants::iterator_member_site(ctx, arg_expr(&args[k])).is_some() {
        return None;
    }
    let post: Vec<Expr> = args[k + 1..].iter().map(|a| arg_expr(a).clone()).collect();
    (!crate::expr::method_site::args_may_observe_lookup(ctx, &post)).then_some(k)
}

/// The slots of the source the admission proves plain: the `read` ones the
/// parameters take. The iteration reads every element, those past the last
/// parameter too, so a program that can give an element a getter needs all.
fn needed_slots(read: usize) -> usize {
    if crate::expr::array_proto_guard::program_writes_element_descriptors() {
        i32::MAX as usize
    } else {
        read
    }
}

/// A value its call evaluated before the arguments (the receiver, the method
/// read). The producer keeps it rooted across them and hands it back re-read.
#[derive(Clone, Copy)]
enum Held {
    Root(usize),
    Emitted(rooting::EmittedValue),
}

fn read_held(
    ctx: &mut FnCtx<'_>,
    roots: &rooting::RootedGroup<'_>,
    held: &[Held],
) -> Result<Vec<String>> {
    held.iter()
        .map(|h| match *h {
            Held::Root(i) => roots.reread(ctx, i),
            Held::Emitted(v) => Ok(roots.reread_emitted(ctx, v)),
        })
        .collect()
}

/// Test that nobody can observe the iteration of `src` and that its first
/// `need` slots are plain. Continues in block `hit_idx` with the array's
/// handle, its length and, from the inline test, its capacity; a miss goes to
/// `miss_l`. With no iteration write in the program the test is the guarded
/// element read's own guard, inline (no call on the admitted path); otherwise
/// it is the runtime's complete proof.
fn admit(
    ctx: &mut FnCtx<'_>,
    src: &str,
    source: Option<u32>,
    need: usize,
    hit_idx: usize,
    miss_l: &str,
) -> (String, String, Option<String>) {
    crate::expr::array_iteration::check_walk(ctx, src, source);
    let hit_l = ctx.block_label(hit_idx);
    if crate::expr::array_iteration_facts(&ctx.wpfacts) == 0
        && !crate::expr::typed_feedback_emission_enabled()
    {
        let asks = crate::expr::array_iteration::walk_asks(&ctx.wpfacts, source);
        let (h, l, c) = crate::expr::emit_spread_stack_admission(ctx, src, asks, need, miss_l);
        ctx.block().br(&hit_l);
        ctx.current_block = hit_idx;
        return (h, l, Some(c));
    }
    let needs = ctx
        .block()
        .call(I32, "js_array_destructure_needs_iterator", &[(DOUBLE, src)]);
    let admitted = ctx.block().icmp_eq(I32, &needs, "0");
    ctx.block().cond_br(&admitted, &hit_l, miss_l);
    ctx.current_block = hit_idx;
    let h = unbox_to_i64(ctx.block(), src);
    let l = ctx.block().call(I32, "js_array_length", &[(I64, &h)]);
    (h, l, None)
}

/// [`rooting::any_operand_may_collect`] for order-free operands, where an
/// update is the step of a proven Number local, which calls nothing, and
/// `this` is the load of a slot, whose one possible call throws.
fn late_may_collect(ctx: &FnCtx<'_>, late: &[&Expr]) -> bool {
    late.iter().any(|e| match e {
        Expr::Update { .. } => false,
        // An arrow asks the runtime for its constructor's binding; code with
        // no slot may coerce its receiver.
        Expr::This => ctx.this_stack.is_empty() || ctx.lexical_this_uses_derived_binding.is_some(),
        e => rooting::operand_may_collect(ctx, e),
    })
}

/// The operands of the call and where they are put.
#[derive(Clone, Copy)]
struct SpreadOperands<'r, 'a> {
    held: &'r [Held],
    args: &'a [CallArg],
    stack_at: Option<usize>,
    need: usize,
}

type RefusedLast<'f> = fn(&mut FnCtx<'f>, &[String], &[String], &Expr, &str) -> Result<String>;

/// The spread argument producer.
///
/// * **stack form** (`stack_at`): the source is admitted when nobody can
///   observe its iteration (`need` = the slots the direct consumer reads past
///   the leading operands). Admitted, `direct` gets the parameters' [`Parts`]
///   and returns its arms' phi inputs, each arm ending in a branch to `merge`;
///   its `default` label is the vector form.
/// * **vector form**: one argument array built in source order with the one
///   spread drain, then `vector`. The array is fresh: it is never the source.
/// * `refused_last`, when given, replaces the vector form of a refused source
///   that is the last operand. It gets the held values, the operands before
///   the source and the source.
///
/// The operands are evaluated in source order above the admission, up to the
/// first one after the spread with an effect. That one and the rest, the
/// `late` operands, must not run when the iteration throws, so each route
/// lowers them itself: below the admission, or below the drain of a refused
/// source. Exactly one of the two copies runs.
fn produce<'f, 'a>(
    ctx: &mut FnCtx<'f>,
    roots: &mut rooting::RootedGroup<'a>,
    SpreadOperands {
        held,
        args,
        stack_at,
        need,
    }: SpreadOperands<'_, 'a>,
    direct: impl FnOnce(
        &mut FnCtx<'f>,
        &[String],
        &Parts<'_>,
        &str,
        &str,
    ) -> Result<Vec<(String, String)>>,
    vector: impl Fn(&mut FnCtx<'f>, &[String], &str) -> Result<String>,
    refused_last: Option<RefusedLast<'f>>,
) -> Result<String> {
    let Some(k) = stack_at else {
        // Vector form: evaluating the operands in order is the drain.
        let roots = &*roots;
        return crate::expr::call_spread::bundle_args_rooted(ctx, args, false, |ctx, v| {
            let h = read_held(ctx, roots, held)?;
            vector(ctx, &h, v)
        });
    };
    let exprs: Vec<&'a Expr> = args.iter().map(arg_expr).collect();
    let late_at = exprs[k + 1..]
        .iter()
        .position(|e| crate::expr::method_site::writes_or_throws(e))
        .map_or(exprs.len(), |i| k + 1 + i);
    let late = &exprs[late_at..];
    let mut idxs = Vec::with_capacity(late_at);
    for (i, e) in exprs[..late_at].iter().enumerate() {
        let collects = rooting::any_operand_may_collect(ctx, exprs[i + 1..late_at].iter().copied())
            || late_may_collect(ctx, late);
        idxs.push(roots.lower(ctx, e, collects)?);
    }
    let read_vals = |ctx: &mut FnCtx<'f>, roots: &rooting::RootedGroup<'a>| {
        idxs.iter()
            .map(|&i| roots.reread(ctx, i))
            .collect::<Result<Vec<String>>>()
    };
    let mut held_v = read_held(ctx, roots, held)?;
    let mut vals = read_vals(ctx, roots)?;

    let stack_idx = ctx.new_block("sdispatch.stack");
    let vec_idx = ctx.new_block("sdispatch.vector");
    let merge_idx = ctx.new_block("sdispatch.merge");
    let vec_l = ctx.block_label(vec_idx);
    let merge_l = ctx.block_label(merge_idx);
    // The route of a refused source while the late operands are unevaluated,
    // with the values it starts from.
    let refused = (!late.is_empty()).then(|| {
        let idx = ctx.new_cold_block("sdispatch.refused");
        (idx, held_v.clone(), vals.clone())
    });
    let miss_l = refused
        .as_ref()
        .map_or_else(|| vec_l.clone(), |(idx, ..)| ctx.block_label(*idx));
    let source = match exprs[k] {
        Expr::LocalGet(id) => Some(*id),
        _ => None,
    };
    let (mut src_h, mut len, mut cap) = admit(ctx, &vals[k], source, need, stack_idx, &miss_l);

    if !late.is_empty() {
        let late_vals = rooting::with_rooted_group(ctx, late.len(), |ctx, group| {
            for (i, e) in late.iter().enumerate() {
                let collects = late_may_collect(ctx, &late[i + 1..]);
                group.lower(ctx, e, collects)?;
            }
            group.reread_all(ctx)
        })?;
        // No order-free operand changes the array, but one that collects may
        // have moved it. Otherwise the first answer stands.
        if late_may_collect(ctx, late) {
            held_v = read_held(ctx, roots, held)?;
            vals = read_vals(ctx, roots)?;
            let again_idx = ctx.new_block("sdispatch.stack_late");
            (src_h, len, cap) = admit(ctx, &vals[k], source, need, again_idx, &vec_l);
        }
        vals.extend(late_vals);
    }

    // Admitted: the parameters come straight from the source.
    let parts = Parts {
        pre: &vals[..k],
        src: &src_h,
        len: &len,
        cap: cap.as_deref(),
        prefix: None,
        post: &vals[k + 1..],
    };
    let mut phi = direct(ctx, &held_v, &parts, &vec_l, &merge_l)?;

    let mut vector_route =
        |ctx: &mut FnCtx<'f>, idx: usize, held: &[String], vals: &[String], late: &[&Expr]| {
            ctx.current_block = idx;
            let v = match refused_last {
                Some(call) if k + 1 == args.len() => {
                    call(ctx, held, &vals[..k], arg_expr(&args[k]), &vals[k])?
                }
                _ => vector_from_values(ctx, args, k, held, vals, late, &vector)?,
            };
            let after = ctx.block().label.clone();
            ctx.block().br(&merge_l);
            phi.push((v, after));
            anyhow::Ok(())
        };
    // Refused source, or an arm with no direct body, with every operand
    // evaluated. A function's one arm leaves this block without a predecessor
    // when the late operands kept the first answer.
    vector_route(ctx, vec_idx, &held_v, &vals, &[])?;
    if let Some((idx, held_v, vals)) = &refused {
        vector_route(ctx, *idx, held_v, vals, late)?;
    }

    ctx.current_block = merge_idx;
    let incoming: Vec<(&str, &str)> = phi.iter().map(|(v, l)| (v.as_str(), l.as_str())).collect();
    Ok(ctx.block().phi(DOUBLE, &incoming))
}

/// The vector form from the evaluated operands `vals`, the first ones of
/// `args`, of which `k` is the spread; `late`, the rest, are lowered below its
/// drain. The values are rooted on this route only.
fn vector_from_values<'f>(
    ctx: &mut FnCtx<'f>,
    args: &[CallArg],
    k: usize,
    held: &[String],
    vals: &[String],
    late: &[&Expr],
    vector: impl Fn(&mut FnCtx<'f>, &[String], &str) -> Result<String>,
) -> Result<String> {
    let mut fb = rooting::open_rooted_group(vals.len() + held.len());
    let r_held: Vec<_> = held
        .iter()
        .map(|v| fb.adopt_emitted(ctx, Repr::Boxed, v, true))
        .collect();
    let r_vals: Vec<_> = vals
        .iter()
        .map(|v| fb.adopt_emitted(ctx, Repr::Boxed, v, true))
        .collect();
    let cap = args.len().to_string();
    let acc0 = ctx.block().call(I64, "js_array_alloc", &[(I32, &cap)]);
    let v = rooting::with_rooted_accumulator(
        ctx,
        Repr::Ptr,
        &acc0,
        true,
        |ctx, acc| {
            for (i, r) in r_vals.iter().enumerate() {
                let v = fb.reread_emitted(ctx, *r);
                if i == k {
                    crate::expr::call_spread::emit_spread_append(ctx, acc, arg_expr(&args[k]), &v);
                } else {
                    acc.advance(ctx, "js_array_push_f64", &[Arg::Plain(DOUBLE, &v)]);
                }
            }
            for e in late {
                let v = crate::expr::lower_expr(ctx, e)?;
                acc.advance(ctx, "js_array_push_f64", &[Arg::Plain(DOUBLE, &v)]);
            }
            Ok(())
        },
        |ctx, vec| {
            let h: Vec<String> = r_held.iter().map(|r| fb.reread_emitted(ctx, *r)).collect();
            vector(ctx, &h, vec)
        },
    )?;
    fb.release(ctx);
    Ok(v)
}

pub(super) fn emit(ctx: &mut FnCtx<'_>, s: Site<'_>) -> Result<String> {
    let exprs: Vec<&Expr> = s.args.iter().map(arg_expr).collect();
    let stack_at = stack_position(ctx, s.args);
    let mut direct = direct_arms(&s);

    let mut roots = rooting::open_rooted_group(1 + exprs.len() + usize::from(s.split));
    // The vector form's operand evaluation is the drain, which allocates.
    let recv_collects = s.split
        || stack_at.is_none()
        || rooting::any_operand_may_collect(ctx, exprs.iter().copied());
    let recv_idx = roots.lower(ctx, s.object, recv_collects)?;
    let recv = roots.reread(ctx, recv_idx)?;
    let key_idx = ctx.strings.intern(s.property);
    let dispatch_global = ctx.strings.static_dispatch_global(key_idx);
    let method_id = crate::strings::emit_static_dispatch_id(ctx.block(), &dispatch_global);
    // `exact`: the arms whose only case value is their own class's id.
    let mut exact: Vec<usize> = Vec::new();
    let selected = if let Some((_, nullable)) = s.proven {
        crate::expr::wpfacts_access::emit_class_id(ctx, &recv, *nullable)
    } else if s.cased.contains(&true) {
        let (selected, arms, exact_arms) =
            super::select::select(ctx, &recv, s.property, s.implementors, s.cased);
        exact = exact_arms;
        // A selection names only an arm's answer implementor; the classes it
        // merged into that arm have no switch case of their own.
        for (i, d) in direct.iter_mut().enumerate() {
            *d &= arms.contains(&i);
        }
        selected
    } else {
        "0".to_string()
    };
    let claimed = ctx.block().icmp_ne(I32, &selected, "0");
    let pre_lookup = if s.split {
        crate::expr::calls::emit_call_location_at(ctx, s.call_byte_offset);
        let lookup = crate::expr::method_site::emit_method_site_lookup_unless(
            ctx,
            s.property,
            &recv,
            &method_id,
            &[],
            &claimed,
        );
        let protect =
            stack_at.is_none() || rooting::any_operand_may_collect(ctx, exprs.iter().copied());
        Some(roots.adopt_emitted(ctx, Repr::Boxed, &lookup.value, protect))
    } else {
        None
    };
    let undefined = double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
    let tower = Tower {
        s: &s,
        direct: &direct,
        exact: &exact,
        selected: &selected,
        claimed: &claimed,
        method_id: &method_id,
        undefined: &undefined,
    };
    let need = stack_at.map_or(0, |k| {
        let read = (0..s.implementors.len())
            .filter(|&i| direct[i])
            .map(|i| s.impl_meta[i].3.saturating_sub(k))
            .max();
        needed_slots(read.unwrap_or(0))
    });
    let mut held = vec![Held::Root(recv_idx)];
    held.extend(pre_lookup.map(Held::Emitted));
    let result = produce(
        ctx,
        &mut roots,
        SpreadOperands {
            held: &held,
            args: s.args,
            stack_at,
            need,
        },
        |ctx, h, parts, default_l, merge_l| {
            tower.emit_direct_switch(ctx, &h[0], parts, default_l, merge_l)
        },
        |ctx, h, vector| tower.emit_vector(ctx, &h[0], vector, h.get(1).map(String::as_str)),
        None,
    )?;
    roots.release(ctx);
    Ok(result)
}

/// `f(...args)` where the call names a module function `fname`: the plain
/// call with the same argument producer. `fixed` leading parameters, then a
/// `...rest` array (`rest`) and a synthetic `arguments` array (`arguments`).
///
/// A fixed-arity body reads its parameters from the admitted source or from
/// the vector. A rest or `arguments` body takes the vector form: its arrays
/// are the drain's fresh copy (a slice of it past the fixed parameters), so
/// the callee never holds the caller's source.
pub(crate) fn emit_function(
    ctx: &mut FnCtx<'_>,
    fname: &str,
    args: &[CallArg],
    fixed: usize,
    rest: bool,
    arguments: bool,
) -> Result<String> {
    let undefined = double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
    let call = |ctx: &mut FnCtx<'_>, values: &[String]| {
        let slices: Vec<(crate::types::LlvmType, &str)> =
            values.iter().map(|a| (DOUBLE, a.as_str())).collect();
        ctx.block().call(DOUBLE, fname, &slices)
    };
    if !rest && !arguments {
        let stack_at = stack_position(ctx, args);
        let need = stack_at.map_or(0, |k| needed_slots(fixed.saturating_sub(k)));
        let mut roots = rooting::open_rooted_group(args.len());
        let result = produce(
            ctx,
            &mut roots,
            SpreadOperands {
                held: &[],
                args,
                stack_at,
                need,
            },
            |ctx, _, parts, _, merge_l| {
                let values = params(ctx, parts, fixed, &undefined);
                let v = call(ctx, &values);
                let after = ctx.block().label.clone();
                ctx.block().br(merge_l);
                Ok(vec![(v, after)])
            },
            |ctx, _, vector| {
                let mut words = Default::default();
                let parts = vector_parts(ctx, vector, &mut words);
                let values = params(ctx, &parts, fixed, &undefined);
                Ok(call(ctx, &values))
            },
            None,
        )?;
        roots.release(ctx);
        return Ok(result);
    }
    // Leading operands that are fixed parameters are passed as themselves;
    // the vector starts at `cut`. `arguments` reflects every argument.
    let first_spread = args
        .iter()
        .position(|a| matches!(a, CallArg::Spread(_)))
        .unwrap_or(args.len());
    let cut = if arguments {
        0
    } else {
        first_spread.min(fixed)
    };
    let mut roots = rooting::open_rooted_group(cut + 1);
    for a in &args[..cut] {
        roots.lower(ctx, arg_expr(a), true)?;
    }
    let result =
        crate::expr::call_spread::bundle_args_rooted(ctx, &args[cut..], false, |ctx, vector| {
            // The rest slice allocates: the vector is re-read below it.
            let slicing = rest && (fixed > cut || arguments);
            let r_vec = roots.adopt_emitted(ctx, Repr::Ptr, vector, slicing);
            let slice = slicing.then(|| {
                let from = (fixed - cut).to_string();
                ctx.block().call(
                    I64,
                    "js_array_slice",
                    &[(I64, vector), (I32, &from), (I32, &i32::MAX.to_string())],
                )
            });
            let vector = roots.reread_emitted(ctx, r_vec);
            let mut values: Vec<String> = (0..cut)
                .map(|i| roots.reread(ctx, i))
                .collect::<Result<_>>()?;
            if fixed > cut {
                let mut words = Default::default();
                let parts = vector_parts(ctx, &vector, &mut words);
                values.extend(params(ctx, &parts, fixed - cut, &undefined));
            }
            if rest {
                let h = slice.as_deref().unwrap_or(&vector);
                values.push(crate::expr::nanbox_pointer_inline(ctx.block(), h));
            }
            if arguments {
                let marked =
                    ctx.block()
                        .call(I64, "js_array_mark_arguments_object", &[(I64, &vector)]);
                values.push(crate::expr::nanbox_pointer_inline(ctx.block(), &marked));
            }
            Ok(call(ctx, &values))
        })?;
    roots.release(ctx);
    Ok(result)
}

/// `f(...args)` where the local `f` holds the one plain body `body`: the call
/// of that body with the same argument producer. The function object is read
/// before the arguments.
pub(crate) fn emit_value(
    ctx: &mut FnCtx<'_>,
    callee: &Expr,
    body: &crate::lower_call::proven_call::SoleBody,
    args: &[CallArg],
) -> Result<String> {
    let undefined = double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
    let fixed = body.params;
    let stack_at = stack_position(ctx, args);
    let need = stack_at.map_or(0, |k| needed_slots(fixed.saturating_sub(k)));
    let mut roots = rooting::open_rooted_group(1 + args.len());
    let collects =
        stack_at.is_none() || rooting::any_operand_may_collect(ctx, args.iter().map(arg_expr));
    let callee_idx = roots.lower(ctx, callee, collects)?;
    let result = produce(
        ctx,
        &mut roots,
        SpreadOperands {
            held: &[Held::Root(callee_idx)],
            args,
            stack_at,
            need,
        },
        |ctx, held, parts, _, merge_l| {
            let values = params(ctx, parts, fixed, &undefined);
            let v = body.emit_call(ctx, &held[0], &values);
            let after = ctx.block().label.clone();
            ctx.block().br(merge_l);
            Ok(vec![(v, after)])
        },
        |ctx, held, vector| {
            let mut words = Default::default();
            let parts = vector_parts(ctx, vector, &mut words);
            let values = params(ctx, &parts, fixed, &undefined);
            Ok(body.emit_call(ctx, &held[0], &values))
        },
        Some(apply_last_spread),
    )?;
    roots.release(ctx);
    Ok(result)
}

/// `callee(...pre, ...source)` for a source the stack form refused, through
/// the function object.
fn apply_last_spread(
    ctx: &mut FnCtx<'_>,
    held: &[String],
    pre: &[String],
    operand: &Expr,
    source: &str,
) -> Result<String> {
    let mut group = rooting::open_rooted_group(1 + pre.len());
    let callee = group.adopt_emitted(ctx, Repr::Boxed, &held[0], true);
    let pre: Vec<_> = pre
        .iter()
        .map(|v| group.adopt_emitted(ctx, Repr::Boxed, v, true))
        .collect();
    let handle = crate::expr::call_spread::emit_last_spread_handle(ctx, operand, source);
    let callee = group.reread_emitted(ctx, callee);
    let pre: Vec<String> = pre.iter().map(|r| group.reread_emitted(ctx, *r)).collect();
    let result = crate::expr::call_spread::emit_closure_apply(
        ctx,
        &callee,
        crate::expr::body_call::JS_THIS_UNDEFINED,
        &pre,
        &handle,
    );
    group.release(ctx);
    Ok(result)
}

/// Where parameter `j` of a direct arm comes from.
struct Parts<'p> {
    pre: &'p [String],
    /// `i64` handle of the source array, and its `i32` length.
    src: &'p str,
    len: &'p str,
    /// The capacity of an inline-admitted source: its first `len` needed
    /// slots are dense-prefix slots, loaded directly. `None`: the element
    /// read is the runtime's.
    cap: Option<&'p str>,
    /// With `cap`, the source's dense prefix when the producer did not admit
    /// the needed slots into it (a fresh argument vector): a slot below it is
    /// loaded directly, any other is the runtime's element read.
    prefix: Option<&'p str>,
    post: &'p [String],
}

/// [`Parts`] of a finished argument vector (`vector`, the raw address of
/// the fresh array the drain built: a live, unforwarded Array with no
/// element descriptors): its length, capacity and dense prefix, read inline.
fn vector_parts<'p>(ctx: &mut FnCtx<'_>, vector: &'p str, words: &'p mut [String; 3]) -> Parts<'p> {
    let blk = ctx.block();
    let ptr = blk.inttoptr(I64, vector);
    words[0] = blk.load(I32, &ptr);
    let cap_ptr = blk.gep(crate::types::I8, &ptr, &[(I64, "4")]);
    words[1] = blk.load(I32, &cap_ptr);
    words[2] = blk.array_ek_prefix(vector);
    let words: &'p [String; 3] = words;
    let [len, cap, prefix] = words;
    Parts {
        pre: &[],
        src: vector,
        len,
        cap: Some(cap),
        prefix: Some(prefix),
        post: &[],
    }
}

/// Parameter `j < declared` of a fixed-arity body:
/// `j < pre ? pre[j] : k < len ? src[k] : post[k - len]`, else `undefined`.
/// The element read is branched, never speculated (an index past the
/// end would consult `Array.prototype`).
fn params(ctx: &mut FnCtx<'_>, p: &Parts<'_>, declared: usize, undefined: &str) -> Vec<String> {
    let mut out = Vec::with_capacity(declared);
    for j in 0..declared {
        if j < p.pre.len() {
            out.push(p.pre[j].clone());
            continue;
        }
        let k = (j - p.pre.len()).to_string();
        let read_idx = ctx.new_block("sdispatch.arg_read");
        let tail_idx = ctx.new_block("sdispatch.arg_tail");
        let join_idx = ctx.new_block("sdispatch.arg_join");
        let read_l = ctx.block_label(read_idx);
        let tail_l = ctx.block_label(tail_idx);
        let join_l = ctx.block_label(join_idx);
        let inb = ctx.block().icmp_ult(I32, &k, p.len);
        ctx.block().cond_br(&inb, &read_l, &tail_l);
        ctx.current_block = read_idx;
        let load = |ctx: &mut FnCtx<'_>, cap: &str| {
            let blk = ctx.block();
            let addr = blk.array_element_addr_with_capacity(p.src, cap, &k);
            let ptr = blk.inttoptr(I64, &addr);
            let bits = blk.load(I64, &ptr);
            blk.bitcast_i64_to_double(&bits)
        };
        let get = |ctx: &mut FnCtx<'_>| {
            ctx.block()
                .call(DOUBLE, "js_array_get_f64", &[(I64, p.src), (I32, &k)])
        };
        let (read, read_l) = match (p.cap, p.prefix) {
            (Some(cap), None) => (load(ctx, cap), read_l),
            (Some(cap), Some(prefix)) => {
                let dense_idx = ctx.new_block("sdispatch.arg_dense");
                let cold_idx = ctx.new_cold_block("sdispatch.arg_cold");
                let dense_l = ctx.block_label(dense_idx);
                let cold_l = ctx.block_label(cold_idx);
                let below = ctx.block().icmp_ult(I32, &k, prefix);
                ctx.block().cond_br(&below, &dense_l, &cold_l);
                ctx.current_block = dense_idx;
                let direct = load(ctx, cap);
                ctx.block().br(&join_l);
                ctx.current_block = cold_idx;
                let cold = get(ctx);
                ctx.block().br(&join_l);
                ctx.current_block = tail_idx;
                let tail = params_tail(ctx, p, &k, undefined);
                ctx.block().br(&join_l);
                ctx.current_block = join_idx;
                out.push(ctx.block().phi(
                    DOUBLE,
                    &[(&direct, &dense_l), (&cold, &cold_l), (&tail, &tail_l)],
                ));
                continue;
            }
            (None, _) => (get(ctx), read_l),
        };
        ctx.block().br(&join_l);
        ctx.current_block = tail_idx;
        let tail = params_tail(ctx, p, &k, undefined);
        ctx.block().br(&join_l);
        ctx.current_block = join_idx;
        out.push(
            ctx.block()
                .phi(DOUBLE, &[(&read, &read_l), (&tail, &tail_l)]),
        );
    }
    out
}

/// Parameter source slot `k >= len`: `post[k - len]`, else `undefined`.
fn params_tail(ctx: &mut FnCtx<'_>, p: &Parts<'_>, k: &str, undefined: &str) -> String {
    let mut tail = undefined.to_string();
    if !p.post.is_empty() {
        let t = ctx.block().sub(I32, k, p.len);
        for (m, v) in p.post.iter().enumerate().rev() {
            let hit = ctx.block().icmp_eq(I32, &t, &m.to_string());
            tail = ctx.block().select(I1, &hit, DOUBLE, v, &tail);
        }
    }
    tail
}

struct Tower<'t, 'a> {
    s: &'t Site<'a>,
    direct: &'t [bool],
    exact: &'t [usize],
    selected: &'t str,
    claimed: &'t str,
    method_id: &'t str,
    undefined: &'t str,
}

impl Tower<'_, '_> {
    /// `switch selected` over the direct arms; every other value goes to
    /// `default_l`. Returns the arms' `(value, block)` phi inputs, each arm
    /// ending in a branch to `merge_l`.
    fn emit_direct_switch(
        &self,
        ctx: &mut FnCtx<'_>,
        recv_box: &str,
        p: &Parts<'_>,
        default_l: &str,
        merge_l: &str,
    ) -> Result<Vec<(String, String)>> {
        let s = self.s;
        let arms: Vec<(usize, usize)> = (0..s.implementors.len())
            .filter(|&i| self.direct[i])
            .map(|i| (i, ctx.new_block(&format!("sdispatch.case{i}"))))
            .collect();
        let label_of = |ctx: &FnCtx<'_>, i: usize| {
            arms.iter()
                .find(|(j, _)| *j == i)
                .map(|&(_, b)| ctx.block_label(b))
        };
        let mut sw = format!("switch i32 {}, label %{default_l} [", self.selected);
        match s.proven {
            Some((map, _)) => {
                for &(cid, i) in map {
                    if let Some(l) = label_of(ctx, i) {
                        sw.push_str(&format!(" i32 {cid}, label %{l}"));
                    }
                }
            }
            None => {
                for &(i, b) in &arms {
                    sw.push_str(&format!(" i32 {}, label %{}", i + 1, ctx.block_label(b)));
                }
            }
        }
        sw.push_str(" ]");
        ctx.block().emit_raw(sw);
        ctx.block().mark_terminated();
        let mut phi = Vec::new();
        let mut call_one = (0usize, 0usize);
        for &(i, b) in &arms {
            ctx.current_block = b;
            let fname = s.implementors[i].1.clone();
            let mut call_args = vec![recv_box.to_string()];
            call_args.extend(params(ctx, p, s.impl_meta[i].3, self.undefined));
            let slices: Vec<(crate::types::LlvmType, &str)> =
                call_args.iter().map(|a| (DOUBLE, a.as_str())).collect();
            let v = match tower_pshape_route(
                ctx,
                s.impl_owner[i].as_deref(),
                s.property,
                &fname,
                &[],
            ) {
                Some(route) => {
                    let recv_handle = unbox_to_i64(ctx.block(), recv_box);
                    let owner = s.impl_owner[i].as_deref().unwrap_or_default();
                    // CALL-ONE: an exact arm's receiver is this class, as a
                    // proven site's is (`dynamic_dispatch.rs`).
                    let layout_proven = (s.proven.is_some() || self.exact.contains(&i))
                        && tower_layout_proven(ctx, owner, s.implementors[i].0);
                    if s.proven.is_none() {
                        call_one.1 += 1;
                        call_one.0 += usize::from(layout_proven);
                    }
                    emit_tower_pshape_call(
                        ctx,
                        i,
                        &route,
                        &recv_handle,
                        &slices,
                        layout_proven,
                        TowerOwner {
                            owner,
                            cid: s.implementors[i].0,
                        },
                    )
                }
                None => ctx.block().call(DOUBLE, &fname, &slices),
            };
            let after = ctx.block().label.clone();
            if !ctx.block().is_terminated() {
                ctx.block().br(merge_l);
            }
            phi.push((v, after));
        }
        let refused_cases = if s.proven.is_none() { arms.len() } else { 0 };
        report_call_one(ctx, s.member, s.property, call_one, refused_cases);
        Ok(phi)
    }

    /// The selected arm over a finished argument vector (`i64`); the generic
    /// arm applies it: by id, or the method read before the arguments.
    fn emit_vector(
        &self,
        ctx: &mut FnCtx<'_>,
        recv_box: &str,
        vector: &str,
        pre_value: Option<&str>,
    ) -> Result<String> {
        let generic_idx = ctx.new_cold_block("sdispatch.generic");
        let merge_idx = ctx.new_block("sdispatch.vmerge");
        let generic_l = ctx.block_label(generic_idx);
        let merge_l = ctx.block_label(merge_idx);
        let mut words = Default::default();
        let parts = vector_parts(ctx, vector, &mut words);
        let mut phi = self.emit_direct_switch(ctx, recv_box, &parts, &generic_l, &merge_l)?;
        ctx.current_block = generic_idx;
        let by_id = |ctx: &mut FnCtx<'_>| {
            let method_id = match pre_value {
                Some(_) => crate::expr::call_spread::looked_up_id(ctx, self.method_id),
                None => self.method_id.to_string(),
            };
            crate::expr::call_spread::emit_method_apply_by_id(ctx, recv_box, &method_id, vector)
        };
        let v = match pre_value {
            None => by_id(ctx),
            Some(value) => {
                // A claimed receiver's read was skipped (its body is a proven
                // prototype constant); a by-name answer is not a JS value.
                let bits = ctx.block().bitcast_double_to_i64(value);
                let either = ctx.block().or(I64, &bits, "2");
                let named = ctx.block().icmp_eq(
                    I64,
                    &either,
                    &crate::runtime_abi::METHOD_SITE_BY_NAME_DIRECT.to_string(),
                );
                let use_id = ctx.block().or(I1, &named, self.claimed);
                let id_idx = ctx.new_block("sdispatch.by_id");
                let val_idx = ctx.new_block("sdispatch.by_value");
                let join_idx = ctx.new_block("sdispatch.generic_join");
                let id_l = ctx.block_label(id_idx);
                let val_l = ctx.block_label(val_idx);
                let join_l = ctx.block_label(join_idx);
                ctx.block().cond_br(&use_id, &id_l, &val_l);
                ctx.current_block = id_idx;
                let a = by_id(ctx);
                let a_end = ctx.block().label.clone();
                ctx.block().br(&join_l);
                ctx.current_block = val_idx;
                let b = crate::lower_call::call_naming_callee(
                    ctx,
                    "js_method_call_value_apply",
                    &[(DOUBLE, value), (DOUBLE, recv_box), (I64, vector)],
                );
                let b_end = ctx.block().label.clone();
                ctx.block().br(&join_l);
                ctx.current_block = join_idx;
                ctx.block().phi(DOUBLE, &[(&a, &a_end), (&b, &b_end)])
            }
        };
        let after = ctx.block().label.clone();
        ctx.block().br(&merge_l);
        phi.push((v, after));
        ctx.current_block = merge_idx;
        let incoming: Vec<(&str, &str)> =
            phi.iter().map(|(v, l)| (v.as_str(), l.as_str())).collect();
        Ok(ctx.block().phi(DOUBLE, &incoming))
    }
}
