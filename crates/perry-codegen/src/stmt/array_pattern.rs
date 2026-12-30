//! Array patterns that only bind names: `const [x, , z] = a`,
//! `const [x = 1] = a` and `[x, y] = a`.
//!
//! The HIR (`perry_hir` `iterator_record`, `destructuring`) lowers one as
//!
//! ```text
//! let mode = arrayRecordNeedsIterator(s := s)
//! let i = 0; let p = payload(s); let next = …; let done = false
//! let v0 = undefined; if (done) { … } else { step 0 into v0 }
//! let x = v0                             // or `v0 === undefined ? D : v0`,
//! …                                      // or an assignment `x = …`
//! close(p, done); p = undefined; next = undefined
//! ```
//!
//! with the groups in a `try` that closes the iterator when the pattern has a
//! default or assigns.
//!
//! Each step checks the array again, because user code can run between two
//! steps. When `s` is an ordinary, unforwarded Array whose read elements are
//! all present, no user code runs between the reads: the elements are own data
//! properties, and there is no iterator to close. One check before the first
//! read is then enough (`guarded_array::emit_dense_prefix_elements`). A default
//! that runs no user code is evaluated behind it; an `undefined` element with
//! any other default fails the check as well. When it fails, the statements
//! above run unchanged. Where nothing can fail, they are not emitted.

use perry_hir::{CompareOp, Expr, Stmt};

use super::iterator_record::{guarded_body, is_set, let_init, runtime};
use super::*;

/// One element of the pattern: the statement that declares its temporary, and
/// its binding.
struct Pull<'a> {
    value: &'a Stmt,
    value_id: u32,
    /// The `value := s[i]` of the step; `None` for an elision.
    read: Option<&'a Expr>,
    /// `None` for an elision.
    bind: Option<Bind<'a>>,
}

/// `let x = value` or `x = value`.
#[derive(Clone, Copy)]
struct Bind<'a> {
    stmt: &'a Stmt,
    name: u32,
    /// D, where the bound expression is `value === undefined ? D : value`.
    default: Option<&'a Expr>,
}

impl Bind<'_> {
    fn declares(&self) -> bool {
        matches!(self.stmt, Stmt::Let { .. })
    }

    /// The statement for a `value` that needs no default.
    fn of_value(&self, value: u32) -> Stmt {
        let mut stmt = self.stmt.clone();
        match &mut stmt {
            Stmt::Let { init, .. } => *init = Some(Expr::LocalGet(value)),
            Stmt::Expr(Expr::LocalSet(_, bound)) => **bound = Expr::LocalGet(value),
            _ => unreachable!("`bind` admits no other statement"),
        }
        stmt
    }
}

struct Pattern<'a> {
    source: u32,
    /// All statements of the iterator path.
    protocol: &'a [Stmt],
    pulls: Vec<Pull<'a>>,
}

/// Whether `body` does nothing but write `done`.
fn only_marks(body: &[Stmt], done: u32) -> bool {
    body.iter().all(|stmt| {
        matches!(stmt, Stmt::Expr(Expr::LocalSet(id, mark))
            if *id == done && matches!(mark.as_ref(), Expr::Bool(_)))
    })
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
    // The pulls of a pattern with a `try` mark the iterator done around them.
    let (pull, finish) = match otherwise.as_slice() {
        [pull, finish] => (pull, finish),
        [Stmt::Expr(Expr::LocalSet(id, mark)), pull, finish]
            if *id == done && matches!(mark.as_ref(), Expr::Bool(true)) =>
        {
            (pull, finish)
        }
        _ => return None,
    };
    let Stmt::If {
        then_branch,
        else_branch,
        ..
    } = finish
    else {
        return None;
    };
    let otherwise = else_branch.as_deref().unwrap_or_default();
    if !only_marks(then_branch, done) || !only_marks(otherwise, done) {
        return None;
    }
    let (
        _,
        Expr::Conditional {
            condition: by_mode,
            else_expr: on_array,
            ..
        },
    ) = let_init(pull)?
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

/// The binding of `value`, if `stmt` is one.
fn bind(stmt: &Stmt, value: u32) -> Option<Bind<'_>> {
    let (name, bound) = match stmt {
        Stmt::Expr(Expr::LocalSet(id, bound)) => (*id, bound.as_ref()),
        stmt => let_init(stmt)?,
    };
    let is_value = |e: &Expr| matches!(e, Expr::LocalGet(id) if *id == value);
    let default = match bound {
        Expr::Conditional {
            condition,
            then_expr,
            else_expr,
            ..
        } => {
            if !matches!(condition.as_ref(), Expr::Compare { op: CompareOp::Eq, left, right, .. }
                if is_value(left) && matches!(right.as_ref(), Expr::Undefined))
                || !is_value(else_expr)
            {
                return None;
            }
            Some(then_expr.as_ref())
        }
        bound if is_value(bound) => None,
        _ => return None,
    };
    Some(Bind {
        stmt,
        name,
        default,
    })
}

/// Whether `e` is a literal without parts, or the name of a local.
fn is_literal_or_local(e: &Expr) -> bool {
    matches!(
        e,
        Expr::Undefined
            | Expr::Null
            | Expr::Bool(_)
            | Expr::Number(_)
            | Expr::Integer(_)
            | Expr::String(_)
            | Expr::LocalGet(_)
    )
}

/// Whether evaluating `default` runs no user code. A binding in its dead zone
/// throws, which ends the pattern and leaves nothing to close.
fn is_quiet(default: &Expr) -> bool {
    match default {
        Expr::Array(elements, _) => elements.iter().all(is_literal_or_local),
        Expr::Object(fields) => fields.is_empty(),
        default => is_literal_or_local(default),
    }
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

    let guarded = stmts.get(5).and_then(|s| guarded_body(s, mode));
    let (groups, mut at) = match guarded {
        // A completion flag of the `try` precedes the groups.
        Some(body) => {
            let flags = body
                .iter()
                .take_while(|s| matches!(let_init(s), Some((_, Expr::Bool(false)))));
            (body, flags.count())
        }
        None => (&stmts[5..], 0),
    };
    let mut pulls = Vec::new();
    while let Some((value_id, Expr::Undefined)) = groups.get(at).and_then(let_init) {
        let step = groups.get(at + 1)?;
        let read = step_read(step, mode, payload, done, value_id, pulls.len())?;
        let bind = groups.get(at + 2).and_then(|s| bind(s, value_id));
        if bind.is_some() != read.is_some() {
            return None;
        }
        pulls.push(Pull {
            value: &groups[at],
            value_id,
            read,
            bind,
        });
        at += 2 + usize::from(bind.is_some());
    }
    let tail = if guarded.is_some() {
        if at != groups.len() {
            return None;
        }
        6
    } else {
        5 + at
    };
    let len = tail + 3;
    let [
        Stmt::Expr(Expr::Conditional {
            condition,
            else_expr: close,
            ..
        }),
        Stmt::Expr(Expr::LocalSet(released, _)),
        Stmt::Expr(Expr::LocalSet(released_next, _)),
    ] = stmts.get(tail..len)?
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
        protocol: &stmts[..len],
        pulls,
    })
}

/// The source local of an `arrayRecordNeedsIterator(s := s)` entry at `stmts[0]`.
fn entered_source(stmts: &[Stmt]) -> Option<u32> {
    let (_, entry) = let_init(stmts.first()?)?;
    let [Expr::LocalSet(source, same)] = runtime(entry, "arrayRecordNeedsIterator")? else {
        return None;
    };
    matches!(same.as_ref(), Expr::LocalGet(id) if id == source).then_some(*source)
}

/// Whether `pull` has a default expression that may run user code.
fn runs_code(pull: &Pull<'_>) -> bool {
    let default = pull.bind.and_then(|bind| bind.default);
    default.is_some_and(|default| !is_quiet(default))
}

/// Whether `stmts` starts with an array pattern over `source` that this module
/// lowers by reading elements directly without allocating a pair.
pub(crate) fn binds_elements_directly(ctx: &FnCtx<'_>, stmts: &[Stmt], source: u32) -> bool {
    pattern(stmts).is_some_and(|p| p.source == source && reads_directly(ctx, &p))
}

/// Whether only this function's own code can read `id`.
pub(crate) fn is_private(ctx: &FnCtx<'_>, id: u32) -> bool {
    !ctx.boxed_vars.contains(&id)
        && !ctx.module_globals.contains_key(&id)
        && !ctx.closure_captures.contains_key(&id)
        && !crate::scope_env::int_cell::is_int_cell(ctx, id)
        && crate::scope_env::access::slot(ctx, id).is_none()
}

fn reads_directly(ctx: &FnCtx<'_>, p: &Pattern<'_>) -> bool {
    if crate::expr::array_iteration_facts(&ctx.wpfacts) != 0
        || !ctx.wpfacts.array_iterator_close_unwritten.get()
        || crate::expr::typed_feedback_emission_enabled()
        || crate::verify_facts::enabled()
    {
        return false;
    }
    let binds = || p.pulls.iter().filter_map(|pull| pull.bind);
    !ctx.array_stack_records.contains_key(&p.source)
        && !binds().any(|bind| bind.declares() && !is_private(ctx, bind.name))
        && !p
            .pulls
            .iter()
            .any(|pull| ctx.boxed_vars.contains(&pull.value_id))
}

/// Lowers the pattern that starts at `stmts[0]`, if there is one, and returns
/// how many statements it took.
pub(super) fn try_lower(ctx: &mut FnCtx<'_>, stmts: &[Stmt]) -> Result<Option<usize>> {
    let Some(p) = pattern(stmts).filter(|p| reads_directly(ctx, p)) else {
        if let Some(source) = entered_source(stmts) {
            crate::collection_record::pair_entry(ctx, source)?;
        }
        return Ok(None);
    };
    let binds = || p.pulls.iter().filter_map(|pull| pull.bind);

    // Before the loads: an element stays in a register until its temp has it.
    for pull in &p.pulls {
        lower_stmt(ctx, pull.value)?;
    }
    let source = crate::expr::lower_expr(ctx, &Expr::LocalGet(p.source))?;
    let reads = || {
        let pulls = p.pulls.iter().enumerate();
        pulls.filter_map(|(i, pull)| Some((i, pull, pull.read?)))
    };
    let positions: Vec<usize> = reads().map(|(i, ..)| i).collect();
    let asks = crate::expr::array_iteration::walk_asks(&ctx.wpfacts, Some(p.source));
    let proven = crate::expr::index_get::proven_array::in_floor_rep(ctx, &Expr::LocalGet(p.source))
        .filter(|_| !asks)
        .filter(|rep| rep.floor as usize >= p.pulls.len());
    let numbers = proven.is_some_and(|rep| rep.elem != crate::codegen::FactsElemRep::Boxed);
    let tests_defaults = !numbers && p.pulls.iter().any(runs_code);
    let miss = (proven.is_none() || tests_defaults).then(|| {
        let idx = ctx.new_cold_block("apattern.miss");
        (idx, ctx.block_label(idx))
    });
    let mut unread = miss.as_ref().map(|(_, miss)| miss.clone());
    let entry = crate::collection_record::take_entry(ctx, p.source).map(|entry| {
        let (array_idx, otherwise) = if proven.is_none() {
            let tested_idx = ctx.current_block;
            ctx.current_block = ctx.new_cold_block("apattern.unread");
            let label = ctx.block().label.clone();
            let miss = unread.replace(label);
            (tested_idx, miss.expect("an unproven source has a test"))
        } else {
            let idx = ctx.new_block("apattern.array");
            (idx, ctx.block_label(idx))
        };
        let entry_idx = ctx.new_cold_block("apattern.entry");
        let read_idx = ctx.new_block("apattern.read");
        let (entry_label, read_label) = (ctx.block_label(entry_idx), ctx.block_label(read_idx));
        ctx.block()
            .cond_br(&entry.is_pair, &entry_label, &otherwise);
        ctx.current_block = entry_idx;
        let blk = ctx.block();
        let mut read = |word: &str| {
            if numbers {
                return blk.load_volatile(DOUBLE, word);
            }
            let bits = blk.load_volatile(crate::types::I64, word);
            blk.bitcast_i64_to_double(&bits)
        };
        let words = [read(&entry.key_word), read(&entry.value_word)];
        blk.br(&read_label);
        ctx.current_block = array_idx;
        (entry_label, words, read_idx)
    });
    let mut elements: Vec<String> = match (proven, &unread) {
        (None, Some(unread)) => crate::expr::emit_dense_prefix_elements(
            ctx,
            &source,
            asks,
            p.pulls.len(),
            &positions,
            unread,
        ),
        (Some(rep), _) => positions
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
            .collect(),
        (None, None) => unreachable!("an unproven source has a test"),
    };
    if let Some((entry_label, words, read_idx)) = entry {
        let array_label = ctx.block().label.clone();
        let read_label = ctx.block_label(read_idx);
        ctx.block().br(&read_label);
        ctx.current_block = read_idx;
        let undefined = crate::nanbox::double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
        for (at, element) in positions.iter().zip(&mut elements) {
            let word = words.get(*at).unwrap_or(&undefined);
            let incoming = [
                (word.as_str(), entry_label.as_str()),
                (element.as_str(), array_label.as_str()),
            ];
            *element = ctx.block().phi(DOUBLE, &incoming);
        }
    }
    if let (true, Some((_, miss))) = (tests_defaults, &miss) {
        for ((_, pull, _), element) in reads().zip(&elements) {
            if runs_code(pull) {
                let present_idx = ctx.new_block("apattern.present");
                let present = ctx.block_label(present_idx);
                let bits = ctx.block().bitcast_double_to_i64(element);
                let undefined = crate::nanbox::TAG_UNDEFINED_I64;
                let missing = ctx.block().icmp_eq(crate::types::I64, &bits, undefined);
                ctx.block().cond_br(&missing, miss, &present);
                ctx.current_block = present_idx;
            }
        }
    }

    for ((_, pull, read), element) in reads().zip(&elements) {
        crate::expr::invalidate_local_write_facts(ctx, pull.value_id);
        crate::expr::bind_lowered_value_to_local(ctx, pull.value_id, element, read)?;
    }
    crate::expr::lower_expr(ctx, &Expr::LocalSet(p.source, Box::new(Expr::Undefined)))?;
    for pull in &p.pulls {
        if let Some(bind) = pull.bind {
            if numbers || runs_code(pull) {
                lower_stmt(ctx, &bind.of_value(pull.value_id))?;
            } else {
                lower_stmt(ctx, bind.stmt)?;
            }
        }
    }

    if let Some((miss_idx, _)) = miss {
        let join_idx = ctx.new_block("apattern.join");
        let join = ctx.block_label(join_idx);
        ctx.block().br(&join);
        ctx.current_block = miss_idx;
        for stmt in p.protocol {
            lower_stmt(ctx, stmt)?;
        }
        ctx.block().br(&join);
        ctx.current_block = join_idx;
    } else if numbers {
        for bind in binds().filter(|bind| bind.declares()) {
            ctx.proven_local_types
                .insert(bind.name, perry_hir::types::Type::Number);
        }
    }
    Ok(Some(p.protocol.len()))
}
