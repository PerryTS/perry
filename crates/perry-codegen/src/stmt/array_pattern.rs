//! `const [x, , z] = a`: an array pattern that holds only names and elisions.
//!
//! The HIR (`perry_hir` `iterator_record`, `destructuring`) lowers it as
//!
//! ```text
//! let mode = arrayRecordNeedsIterator(s := s)
//! let i = 0; let p = payload(s); let next = …; let done = false
//! let v0 = undefined; if (done) { … } else { step 0 into v0 }
//! let x = v0
//! …                                      // one group per element
//! close(p, done); p = undefined; next = undefined
//! ```
//!
//! Each step checks the array again, because user code can run between two
//! steps. When `s` is an ordinary, unforwarded Array whose dense prefix covers
//! the last index, no user code runs between the reads: the elements are own
//! data properties, and there is no iterator to close. One check before the
//! first read is then enough (`guarded_array::emit_dense_prefix_elements`).
//! When it fails, the statements above run unchanged. When the whole-program
//! facts prove that `s` passes, neither the check nor those statements are
//! emitted.
//!
//! A name that the pattern declares is bound after the two paths join. On the
//! iterator path, `next` and `return` are user code that could read a name
//! before that, so a pattern is left alone when other code can reach one of
//! its names. A `var` exists since the function's entry and is still readable
//! after the iterator throws, with the names of the earlier steps bound
//! (ECMA-262 8.6.3), so the iterator path writes it right after its step.

use perry_hir::{CompareOp, Expr, Stmt};

use super::*;

/// One element of the pattern: the statement that declares its temporary, and
/// its iterator step.
struct Pull<'a> {
    value: &'a Stmt,
    value_id: u32,
    step: &'a Stmt,
    /// The `value := s[i]` of the step; `None` for an elision.
    read: Option<&'a Expr>,
    /// `let x = value`; `None` for an elision.
    name: Option<&'a Stmt>,
}

struct Pattern<'a> {
    source: u32,
    /// The declarations of the iterator record.
    head: &'a [Stmt],
    pulls: Vec<Pull<'a>>,
    /// IteratorClose, then the writes that clear the payload and `next`.
    tail: &'a [Stmt],
    len: usize,
}

fn runtime<'a>(e: &'a Expr, name: &str) -> Option<&'a [Expr]> {
    match e {
        Expr::NativeMethodCall {
            module,
            class_name: None,
            object: None,
            method,
            args,
            ..
        } if module == "__perry_runtime" && method == name => Some(args),
        _ => None,
    }
}

fn let_init(s: &Stmt) -> Option<(u32, &Expr)> {
    match s {
        Stmt::Let {
            id, init: Some(e), ..
        } => Some((*id, e)),
        _ => None,
    }
}

/// `local == true`.
fn is_set(e: &Expr, local: u32) -> bool {
    matches!(e, Expr::Compare { op: CompareOp::Eq, left, right, .. }
        if matches!(left.as_ref(), Expr::LocalGet(id) if *id == local)
            && matches!(right.as_ref(), Expr::Bool(true)))
}

/// The read `value := payload[arrayRecordIndex(i, position)]` that a step does
/// for an array, or `Some(None)` when the element is an elision.
fn step_read(
    step: &Stmt,
    mode: u32,
    payload: u32,
    done: u32,
    value: u32,
    position: usize,
) -> Option<Option<&Expr>> {
    let Stmt::If {
        condition,
        else_branch: Some(otherwise),
        ..
    } = step
    else {
        return None;
    };
    let [Stmt::Let {
        init:
            Some(Expr::Conditional {
                condition: by_mode,
                else_expr: on_array,
                ..
            }),
        ..
    }, Stmt::If { .. }] = otherwise.as_slice()
    else {
        return None;
    };
    let Expr::Conditional {
        then_expr: in_bounds,
        ..
    } = on_array.as_ref()
    else {
        return None;
    };
    let Expr::Sequence(success) = in_bounds.as_ref() else {
        return None;
    };
    let [pull, Expr::Update { .. }, Expr::Bool(false)] = success.as_slice() else {
        return None;
    };
    let (get, read) = match pull {
        Expr::LocalSet(id, get) if *id == value => (get.as_ref(), Some(get.as_ref())),
        get => (get, None),
    };
    let Expr::IndexGet { object, index, .. } = get else {
        return None;
    };
    let at = runtime(index, "arrayRecordIndex")?;
    (is_set(condition, done)
        && is_set(by_mode, mode)
        && matches!(object.as_ref(), Expr::LocalGet(id) if *id == payload)
        && matches!(at, [_, Expr::Integer(i)] if *i == position as i64))
    .then_some(read)
}

/// The pattern that starts at `stmts[0]`.
fn pattern(stmts: &[Stmt]) -> Option<Pattern<'_>> {
    let (mode, entry) = let_init(stmts.first()?)?;
    let [Expr::LocalSet(source, same)] = runtime(entry, "arrayRecordNeedsIterator")? else {
        return None;
    };
    if !matches!(same.as_ref(), Expr::LocalGet(id) if id == source) {
        return None;
    }
    let head = stmts.get(..5)?;
    let (_, index) = let_init(&head[1])?;
    let (payload, taken) = let_init(&head[2])?;
    let (next, _) = let_init(&head[3])?;
    let (done, Expr::Bool(false)) = let_init(&head[4])? else {
        return None;
    };
    runtime(index, "arrayRecordIndex")?;
    runtime(taken, "arrayRecordPayload")?;

    let mut pulls = Vec::new();
    let mut at = head.len();
    while let Some((value_id, Expr::Undefined)) = stmts.get(at).and_then(let_init) {
        let step = stmts.get(at + 1)?;
        let read = step_read(step, mode, payload, done, value_id, pulls.len())?;
        let name = stmts.get(at + 2).filter(
            |s| matches!(let_init(s), Some((_, Expr::LocalGet(from))) if *from == value_id),
        );
        if name.is_some() != read.is_some() {
            return None;
        }
        pulls.push(Pull {
            value: &stmts[at],
            value_id,
            step,
            read,
            name,
        });
        at += 2 + usize::from(name.is_some());
    }
    let tail = stmts.get(at..at + 3)?;
    let [Stmt::Expr(Expr::Conditional {
        condition,
        else_expr: close,
        ..
    }), Stmt::Expr(Expr::LocalSet(released, _)), Stmt::Expr(Expr::LocalSet(released_next, _))] =
        tail
    else {
        return None;
    };
    runtime(close, "arrayRecordClose")?;
    if pulls.is_empty()
        || !is_set(condition, mode)
        || *released != payload
        || *released_next != next
    {
        return None;
    }
    Some(Pattern {
        source: *source,
        head,
        pulls,
        tail,
        len: at + tail.len(),
    })
}

/// Whether only this function's own code can read `id`.
fn is_private(ctx: &FnCtx<'_>, id: u32) -> bool {
    !ctx.boxed_vars.contains(&id)
        && !ctx.module_globals.contains_key(&id)
        && !ctx.closure_captures.contains_key(&id)
        && !crate::scope_env::int_cell::is_int_cell(ctx, id)
        && crate::scope_env::access::slot(ctx, id).is_none()
}

/// Lowers the pattern that starts at `stmts[0]`, if there is one, and returns
/// how many statements it took.
pub(super) fn try_lower(ctx: &mut FnCtx<'_>, stmts: &[Stmt]) -> Result<Option<usize>> {
    let Some(p) = pattern(stmts) else {
        return Ok(None);
    };
    // Reading the elements directly skips the iterator steps. The program must
    // not be able to change array iteration or give the array iterator a
    // `return`. Check mode and the feedback builds observe the skipped steps.
    if crate::expr::array_iteration_facts(&ctx.wpfacts) != 0
        || !ctx.wpfacts.array_iterator_close_unwritten.get()
        || crate::expr::typed_feedback_emission_enabled()
        || crate::verify_facts::enabled()
        || ctx.array_stack_records.contains_key(&p.source)
    {
        return Ok(None);
    }
    let names = || p.pulls.iter().filter_map(|pull| pull.name);
    if !names().all(|s| let_init(s).is_some_and(|(id, _)| is_private(ctx, id))) {
        return Ok(None);
    }

    for pull in &p.pulls {
        lower_stmt(ctx, pull.value)?;
    }
    let source = crate::expr::lower_expr(ctx, &Expr::LocalGet(p.source))?;
    let reads = || {
        let pulls = p.pulls.iter().enumerate();
        pulls.filter_map(|(i, pull)| Some((i, pull.value_id, pull.read?)))
    };
    let positions: Vec<usize> = reads().map(|(i, ..)| i).collect();
    let proven = crate::expr::index_get::proven_array::in_floor_rep(ctx, &Expr::LocalGet(p.source))
        .filter(|rep| rep.floor as usize >= p.pulls.len());
    let mut protocol = None;
    let elements = if let Some(rep) = proven {
        positions
            .iter()
            .map(|at| {
                crate::expr::index_get::proven_array::lower_in_floor(
                    ctx,
                    &source,
                    &at.to_string(),
                    rep,
                    rep.floor,
                )
            })
            .collect()
    } else {
        let miss_idx = ctx.new_cold_block("apattern.miss");
        let miss = ctx.block_label(miss_idx);
        protocol = Some(miss_idx);
        let count = p.pulls.len();
        crate::expr::emit_dense_prefix_elements(ctx, &source, count, &positions, &miss)
    };
    for ((_, value_id, read), element) in reads().zip(&elements) {
        crate::expr::invalidate_local_write_facts(ctx, value_id);
        crate::expr::bind_lowered_value_to_local(ctx, value_id, element, read)?;
    }
    let (bound, declared): (Vec<_>, Vec<_>) =
        names().partition(|s| let_init(s).is_some_and(|(id, _)| ctx.locals.contains_key(&id)));
    let write_bound = |ctx: &mut FnCtx<'_>, name: &Stmt| -> Result<()> {
        if let Some((id, value)) = let_init(name) {
            crate::expr::lower_expr(ctx, &Expr::LocalSet(id, Box::new(value.clone())))?;
        }
        Ok(())
    };
    for name in &bound {
        write_bound(ctx, name)?;
    }
    crate::expr::lower_expr(ctx, &Expr::LocalSet(p.source, Box::new(Expr::Undefined)))?;

    if let Some(miss_idx) = protocol {
        let join_idx = ctx.new_block("apattern.join");
        let join = ctx.block_label(join_idx);
        ctx.block().br(&join);
        ctx.current_block = miss_idx;
        for stmt in p.head {
            lower_stmt(ctx, stmt)?;
        }
        for pull in &p.pulls {
            lower_stmt(ctx, pull.step)?;
            if let Some(name) = pull
                .name
                .filter(|s| bound.iter().any(|b| std::ptr::eq(*b, *s)))
            {
                write_bound(ctx, name)?;
            }
        }
        for stmt in p.tail {
            lower_stmt(ctx, stmt)?;
        }
        ctx.block().br(&join);
        ctx.current_block = join_idx;
    }
    let numbers = proven.is_some_and(|rep| rep.elem != crate::codegen::FactsElemRep::Boxed);
    for name in declared {
        lower_stmt(ctx, name)?;
        if let (true, Some((id, _))) = (numbers, let_init(name)) {
            ctx.proven_local_types
                .insert(id, perry_hir::types::Type::Number);
        }
    }
    Ok(Some(p.len))
}
