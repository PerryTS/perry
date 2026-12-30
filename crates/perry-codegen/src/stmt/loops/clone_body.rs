//! The one question every loop copy behind an entry guard asks about its
//! body: can running it invalidate what the guard proved?
//!
//! A packed copy tests its arrays ONCE, before the loop, and then reads and
//! writes raw element words. The test stands for four contracts, each of
//! which must hold until the copy is left:
//!
//! * **(a) elements** no pointer, and nothing but the proven numeric kind (or
//!   a hole, where the tier's loads test for one), enters the tested window;
//! * **(b) extent** the array's length and capacity do not change;
//! * **(c) integrity** the array stays an ordinary array: not frozen, sealed
//!   or non-extensible, no accessor or descriptor on an element, not
//!   rebound;
//! * **(d) no collection** the copy holds the raw element base (and no poll
//!   is emitted in it), so nothing in it may allocate or collect.
//!
//! The only code that could break (a), (b) or (c) is a store of the body
//! itself (each tier admits only an in-window store of a proven Number) or
//! program code the body calls IMPLICITLY: `valueOf`, `toString` and
//! `Symbol.toPrimitive` of an operand that is an object, a getter, a Proxy
//! trap, an iterator. Program code also breaks (d), as does an operator that
//! makes a heap value (`+` on a string, any operator on a BigInt).
//!
//! [`expression_proof`] is therefore an allowlist over the whole expression
//! tree, and [`statements_are_proven`] the same over statements. What is
//! admitted, and why it runs no program code and allocates nothing:
//!
//! | form | why |
//! |---|---|
//! | number, boolean, `null`, `undefined` literals | constants |
//! | `a[index]` of an array the guard tested (`arrays`) | a raw load of a tested slot (or a side exit before any value exists); the INDEX tree must pass this proof itself |
//! | `v[index]` of a local proven to be an integer typed array, with an int32 index | an integer load; out of bounds it is `undefined`, so *inert* and not a Number |
//! | `a.length` of such an array | a header load; (b) keeps it constant |
//! | `this.f` on a proven raw-f64 lane | a field load: no getter, no Proxy |
//! | a read of a local | copies a word, converts nothing; its value may be an object, so it is *inert* only with a proof (below) |
//! | arithmetic, bitwise and shift operators, `+x`, `-x`, `~x`, `x++` | every operand is inert: ToPrimitive and ToNumeric of a non-heap primitive are conversions of the word itself |
//! | `+` | every operand is a *Number*: no concatenation |
//! | `<`, `<=`, `>`, `>=`, `==`, `!=` | every operand is inert (these convert like arithmetic does) |
//! | `===`, `!==`, `!x`, `void x`, `&&`, `||`, `??`, `?:` | convert no object: ToBoolean of an object is `true` without a call |
//! | `typeof x` | one of the interned strings; a string, so not inert |
//! | `Math.*` of the list below | every operand is inert |
//! | `local = e`, `let local = e`, `local++` | a store to the local's own slot, under the write rule below |
//! | `this.f = e` on a proven raw-f64 lane | a plain field store of a Number |
//! | `a[index] = e`, `v[index] = e` | statements only: `a` was tested, `v` is proven; a typed array converts `e`, so there `e` is inert |
//!
//! A write to a local may not undo what the entry test said about it
//! ([`CloneScope::admits_write`]): an array in `arrays` is never written (the
//! local would name an object nobody tested), the counter is never written by
//! the body, and a local in `numbers` is written with a Number only.
//!
//! Anything else is refused: a property read (a getter), an element read of
//! an array no guard tested (a Proxy, an accessor), a string operand, a
//! template, a call, `new`, an array or object literal, a closure, `await`.
//!
//! A local's value is *inert* (a number, boolean, `null` or `undefined`)
//! only by proof: the values the function writes to it, a whole-program
//! fact, or the copy's own entry test (`numbers`). A declared type such as
//! `x: number` is NOT a proof: nothing checks it at run time, so `x` can hold
//! an object with a `valueOf`.
//!
//! Contract (d) is also read off the emitted copy ([`enter_only_if_leaf`]):
//! a copy whose loop holds a call that is not a leaf of the gc-effects table
//! is not entered.
//!
//! A `throw` or `return` ends the copy. What it evaluates last is judged by
//! the tier (`packed_numeric::body_safety`): no guarded access follows it.

use crate::stmt::stable_packed_accumulator::ProvenReads;
use std::collections::BTreeSet;

use super::*;
use crate::inst::LlInst;

/// What a tier's entry guard has proved when the copy is entered.
pub(in crate::stmt) struct CloneScope<'a> {
    /// The arrays the guard tested: the only locals the body may index.
    pub(in crate::stmt) arrays: &'a BTreeSet<u32>,
    /// The loop counter, which no body writes.
    pub(in crate::stmt) counter: Option<u32>,
    /// The arrays whose `.length` the copy may read as a header word.
    pub(in crate::stmt) length_of: &'a [u32],
    /// Locals that hold a Number at every read in the copy: the counter, the
    /// accumulators the preheader tests, the element bindings.
    pub(in crate::stmt) numbers: &'a BTreeSet<u32>,
}

impl CloneScope<'_> {
    /// Whether the copy may write a value to local `id` (module docs).
    fn admits_write(&self, id: u32, numeric: bool) -> bool {
        !self.arrays.contains(&id)
            && self.counter != Some(id)
            && (numeric || !self.numbers.contains(&id))
    }
}

/// An int32-indexed read or write of `object`, a local proven to hold an
/// integer typed array whose storage the analysis already trusts.
fn is_proven_view_access(
    ctx: &FnCtx<'_>,
    object: &perry_hir::Expr,
    index: &perry_hir::Expr,
) -> bool {
    matches!(object, perry_hir::Expr::LocalGet(id)
        if crate::expr::local_is_proven_int_store_view(ctx, *id))
        && crate::expr::index_is_exact_i32_shape(ctx, index)
}

/// Facts about a value whose evaluation runs no program code and allocates
/// nothing.
#[derive(Clone, Copy)]
pub(in crate::stmt) struct ExpressionProof {
    /// A non-heap primitive: converting it runs no program code either.
    pub(in crate::stmt) inert: bool,
    /// A Number: `+` of two of them is an addition.
    pub(in crate::stmt) numeric: bool,
}

const fn proof(inert: bool, numeric: bool) -> Option<ExpressionProof> {
    Some(ExpressionProof { inert, numeric })
}

/// The proof (module docs) for `expr`, or `None` when evaluating it may run
/// program code or allocate. The tier's structural walk decides separately
/// that each element read is one of its tested windows.
pub(in crate::stmt) fn expression_proof(
    ctx: &FnCtx<'_>,
    expr: &perry_hir::Expr,
    scope: &CloneScope<'_>,
) -> Option<ExpressionProof> {
    use perry_hir::{BinaryOp, CompareOp, Expr, UnaryOp};
    let inert_operands = |operands: &[&Expr]| -> Option<()> {
        operands
            .iter()
            .all(|e| expression_proof(ctx, e, scope).is_some_and(|p| p.inert))
            .then_some(())
    };
    match expr {
        Expr::IndexGet { object, index, .. } | Expr::RegionOut { object, index, .. } => {
            expression_proof(ctx, index, scope)?;
            if matches!(object.as_ref(), Expr::LocalGet(id) if scope.arrays.contains(id)) {
                return proof(true, true);
            }
            is_proven_view_access(ctx, object, index).then_some(ExpressionProof {
                inert: true,
                numeric: false,
            })
        }
        Expr::Number(_) | Expr::Integer(_) => proof(true, true),
        Expr::PropertyGet {
            object, property, ..
        } => match object.as_ref() {
            Expr::This if packed_range::this_raw_f64_field(ctx, property) => proof(true, true),
            Expr::LocalGet(id) if property == "length" && scope.length_of.contains(id) => {
                proof(true, true)
            }
            _ => None,
        },
        Expr::Bool(_) | Expr::Null | Expr::Undefined => proof(true, false),
        Expr::LocalGet(id) => {
            if scope.numbers.contains(id) {
                return proof(true, true);
            }
            let inert = crate::rooting::expr_is_inert_primitive(ctx, expr);
            proof(
                inert,
                inert && crate::type_analysis::is_numeric_expr(ctx, expr),
            )
        }
        // `++` / `--` execute ToNumeric before they write their local.
        Expr::Update { id, .. } => (scope.admits_write(*id, true)
            && (scope.numbers.contains(id) || crate::rooting::expr_is_inert_primitive(ctx, expr)))
        .then_some(ExpressionProof {
            inert: true,
            numeric: true,
        }),
        Expr::LocalSet(id, value) => {
            let value = expression_proof(ctx, value, scope)?;
            scope.admits_write(*id, value.numeric).then_some(value)
        }
        Expr::Binary {
            op, left, right, ..
        } => {
            let left = expression_proof(ctx, left, scope)?;
            let right = expression_proof(ctx, right, scope)?;
            let admitted = if matches!(op, BinaryOp::Add) {
                left.numeric && right.numeric
            } else {
                left.inert && right.inert
            };
            admitted.then_some(ExpressionProof {
                inert: true,
                numeric: true,
            })
        }
        Expr::Compare {
            op, left, right, ..
        } => {
            let left = expression_proof(ctx, left, scope)?;
            let right = expression_proof(ctx, right, scope)?;
            if !matches!(op, CompareOp::Eq | CompareOp::Ne) && (!left.inert || !right.inert) {
                return None;
            }
            proof(true, false)
        }
        Expr::Unary { op, operand } => {
            let operand = expression_proof(ctx, operand, scope)?;
            if !matches!(op, UnaryOp::Not) && !operand.inert {
                return None;
            }
            proof(true, !matches!(op, UnaryOp::Not))
        }
        Expr::Logical { left, right, .. } => {
            let left = expression_proof(ctx, left, scope)?;
            let right = expression_proof(ctx, right, scope)?;
            proof(left.inert && right.inert, left.numeric && right.numeric)
        }
        Expr::Conditional {
            condition,
            then_expr,
            else_expr,
            ..
        } => {
            expression_proof(ctx, condition, scope)?;
            let then_expr = expression_proof(ctx, then_expr, scope)?;
            let else_expr = expression_proof(ctx, else_expr, scope)?;
            proof(
                then_expr.inert && else_expr.inert,
                then_expr.numeric && else_expr.numeric,
            )
        }
        Expr::Void(value) | Expr::BooleanCoerce(value) => {
            expression_proof(ctx, value, scope)?;
            proof(true, false)
        }
        Expr::TypeOf(value) => {
            expression_proof(ctx, value, scope)?;
            proof(false, false)
        }
        Expr::MathImul(left, right) | Expr::MathPow(left, right) => {
            inert_operands(&[left, right])?;
            proof(true, true)
        }
        Expr::MathMin(values) | Expr::MathMax(values) => {
            inert_operands(&values.iter().collect::<Vec<_>>())?;
            proof(true, true)
        }
        Expr::NumberCoerce(value)
        | Expr::MathAbs(value)
        | Expr::MathSqrt(value)
        | Expr::MathFloor(value)
        | Expr::MathCeil(value)
        | Expr::MathRound(value)
        | Expr::MathTrunc(value)
        | Expr::MathSign(value)
        | Expr::MathF16round(value) => {
            inert_operands(&[value])?;
            proof(true, true)
        }
        _ => None,
    }
}

/// [`expression_proof`] over a tier's statements. An element store's value is
/// judged here (evaluating it runs no program code); that the store itself
/// keeps contract (a) is the tier's rule. `throw` is the tier's question.
pub(in crate::stmt) fn statements_are_proven(
    ctx: &FnCtx<'_>,
    stmts: &[Stmt],
    scope: &CloneScope<'_>,
) -> bool {
    let quiet = |e: &perry_hir::Expr| expression_proof(ctx, e, scope).is_some();
    stmts.iter().all(|stmt| match stmt {
        Stmt::Expr(perry_hir::Expr::PropertySet {
            object,
            property,
            value,
            ..
        }) => {
            matches!(object.as_ref(), perry_hir::Expr::This)
                && packed_range::this_raw_f64_field(ctx, property)
                && expression_proof(ctx, value, scope).is_some_and(|p| p.inert && p.numeric)
        }
        Stmt::Expr(expr) => match match_indexed_store_shape(expr) {
            Some((object, index, value)) => {
                let Some(stored) = expression_proof(ctx, value, scope) else {
                    return false;
                };
                let tested = matches!(object, perry_hir::Expr::LocalGet(id)
                    if scope.arrays.contains(id));
                quiet(index)
                    && (tested || (stored.inert && is_proven_view_access(ctx, object, index)))
            }
            None => quiet(expr),
        },
        Stmt::Let { id, init, .. } => {
            let numeric = match init {
                None => false,
                Some(init) => match expression_proof(ctx, init, scope) {
                    Some(p) => p.numeric,
                    None => return false,
                },
            };
            scope.admits_write(*id, numeric)
        }
        Stmt::If {
            condition,
            then_branch,
            else_branch,
        } => {
            quiet(condition)
                && statements_are_proven(ctx, then_branch, scope)
                && else_branch
                    .as_ref()
                    .is_none_or(|b| statements_are_proven(ctx, b, scope))
        }
        Stmt::Labeled { body, .. } => {
            statements_are_proven(ctx, std::slice::from_ref(body.as_ref()), scope)
        }
        Stmt::Return(value, _) => value.as_ref().is_none_or(quiet),
        Stmt::Break | Stmt::Continue | Stmt::Throw(_) => true,
        _ => false,
    })
}

/// The Numbers of a copy over `arrays`: the counter, and the accumulators and
/// element bindings its preheader admits
/// ([`emit_packed_numeric_accumulator_admission`];
/// [`assert_tested_as_judged`] compares the two).
pub(in crate::stmt) fn clone_numbers(
    ctx: &FnCtx<'_>,
    body: &[Stmt],
    arrays: &BTreeSet<u32>,
    counter_id: u32,
    ProvenReads {
        offset_reads_inlined,
        masked_reads_validated,
        affine_reads,
        foreign_reads_tested,
    }: ProvenReads,
) -> BTreeSet<u32> {
    let mut numbers = super::stable_packed_accumulator::collect_numeric_element_lets(
        ctx, body, arrays, counter_id,
    );
    numbers.extend(
        super::stable_packed_accumulator::collect_numeric_accumulators_over(
            ctx,
            body,
            arrays,
            counter_id,
            ProvenReads {
                offset_reads_inlined,
                masked_reads_validated,
                affine_reads,
                foreign_reads_tested,
            },
            &numbers.clone(),
        ),
    );
    numbers.insert(counter_id);
    numbers
}

/// The preheader's Number scope must be the set the matcher judged the body
/// with ([`clone_numbers`]): a local missing from it is read as a raw double
/// that nobody tested.
pub(in crate::stmt) fn assert_tested_as_judged(
    tested: &[u32],
    counter_id: u32,
    judged: &BTreeSet<u32>,
) {
    debug_assert_eq!(
        &tested
            .iter()
            .copied()
            .chain([counter_id])
            .collect::<BTreeSet<u32>>(),
        judged,
        "a packed copy tests other locals than its body was judged with"
    );
}

/// `PERRY_PACKED_LOOP_TRACE=1`.
fn trace_enabled() -> bool {
    use std::sync::OnceLock;
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("PERRY_PACKED_LOOP_TRACE").as_deref() == Ok("1"))
}

/// Report a loop whose shape a packed tier takes but whose operands lack a
/// proof.
pub(in crate::stmt) fn trace_unproven(ctx: &FnCtx<'_>, tier: &str, counter_id: u32) {
    if trace_enabled() {
        eprintln!(
            "[packed-loop] unproven operand: tier={tier} fn={} counter={counter_id}",
            ctx.func.name
        );
    }
}

/// [`trace_unproven`] for a straight-line region cut at a statement.
pub(in crate::stmt) fn trace_unproven_region(ctx: &FnCtx<'_>) {
    if trace_enabled() {
        eprintln!(
            "[packed-loop] unproven operand: tier=region fn={}",
            ctx.func.name
        );
    }
}

/// A copy being lowered: the block that enters its loop and the first block
/// made for it.
pub(in crate::stmt) struct EmittedCopy {
    entry: usize,
    first: usize,
    call_free_tier_loops: u32,
    /// A run of statements without a back edge.
    straight: bool,
}

/// Call with the preheader complete, right before the copy's loop is lowered.
pub(in crate::stmt) fn begin_copy(ctx: &FnCtx<'_>) -> EmittedCopy {
    EmittedCopy {
        entry: ctx.current_block,
        first: ctx.func.num_blocks(),
        call_free_tier_loops: ctx.call_free_tier_loops,
        straight: false,
    }
}

/// Lower the body of a copy that [`enter_only_if_leaf`] checks next. While
/// `lower` runs, the copy counts in `leaf_checked_copy_depth`; the count is
/// restored on every exit, an error included.
pub(in crate::stmt) fn lower_checked_copy<T>(
    ctx: &mut FnCtx<'_>,
    lower: impl FnOnce(&mut FnCtx<'_>) -> anyhow::Result<T>,
) -> anyhow::Result<T> {
    ctx.leaf_checked_copy_depth += 1;
    let lowered = lower(ctx);
    ctx.leaf_checked_copy_depth -= 1;
    lowered
}

/// [`begin_copy`] for a copy of straight-line statements, which starts in its
/// preheader: gives it a first block of its own, so the preheader ends in the
/// branch [`enter_only_if_leaf`] decides.
pub(in crate::stmt) fn begin_straight_copy(ctx: &mut FnCtx<'_>, name: &str) -> EmittedCopy {
    let copy = EmittedCopy {
        straight: true,
        ..begin_copy(ctx)
    };
    let body = ctx.new_block(name);
    let label = ctx.block_label(body);
    ctx.block().br(&label);
    ctx.current_block = body;
    copy
}

/// Contract (d), read off the emitted blocks: the copy is entered only when
/// every call its loop can make is a leaf of the gc-effects table (reaches no
/// allocation, no poll, no program code). [`expression_proof`] admits only
/// operators that need no other call, so this decides nothing for the bodies
/// it knows; it is what keeps a lowering that falls back to a runtime helper
/// for one of them (a new route, an operand whose proof the lowering does not
/// read) from running under the guard. It is a compile-time decision: the
/// entry goes to the ordinary loop and the copy is unreachable.
///
/// A block that cannot come back to the loop (a `throw`'s message, a
/// `return`) is not part of it. In a straight-line copy every block counts.
pub(in crate::stmt) fn enter_only_if_leaf(
    ctx: &mut FnCtx<'_>,
    copy: EmittedCopy,
    tier: &str,
    counter_id: u32,
    slow_label: &str,
) {
    let found = collecting_calls_in_copy(ctx, copy.first, copy.straight);
    if trace_enabled() {
        eprintln!(
            "[packed-loop] copy: tier={tier} fn={} counter={counter_id} entered={}",
            ctx.func.name,
            found.is_empty()
        );
        for (block, callee) in &found {
            eprintln!(
                "[packed-loop] collecting call in copy: tier={tier} fn={} counter={counter_id} \
                 block={block} callee={callee}",
                ctx.func.name
            );
        }
    }
    if found.is_empty() {
        return;
    }
    // The loop has no call-free copy after all (`nopoll_clone` asks).
    ctx.call_free_tier_loops = copy.call_free_tier_loops;
    match ctx.func.blocks_mut()[copy.entry].insts_mut().last_mut() {
        Some(LlInst::Br { label, .. }) => *label = slow_label.to_string(),
        Some(LlInst::CondBr { t, f, .. }) => {
            *t = slow_label.to_string();
            *f = slow_label.to_string();
        }
        _ => unreachable!("a packed copy's preheader ends in a branch"),
    }
}

/// Helpers the module defines itself, so the archive's gc-effects table does
/// not name them: integer arithmetic over raw words, with at most a runtime
/// leaf (`js_number_mod`) behind it.
pub(super) const MODULE_LEAVES: [&str; 2] = [
    crate::codegen::numeric_remainder::CHECKED_NUMBER_REMAINDER,
    "perry_array_index_normalize_i32",
];

/// `(block, callee)` of each non-leaf call in a block made since `first`: of a
/// `straight` copy in any of them, of a loop in one that can reach the loop
/// again.
fn collecting_calls_in_copy(
    ctx: &FnCtx<'_>,
    first: usize,
    straight: bool,
) -> Vec<(String, String)> {
    let effects = ctx.func.gc_effects();
    let blocks = &ctx.func.blocks()[first..];
    let calls: Vec<(usize, String)> = blocks
        .iter()
        .enumerate()
        .filter_map(|(i, b)| {
            Some((
                i,
                bounded_poll::collecting_call(b, &effects, &MODULE_LEAVES)?,
            ))
        })
        .collect();
    if calls.is_empty() {
        return Vec::new();
    }
    let index: std::collections::HashMap<&str, usize> = blocks
        .iter()
        .enumerate()
        .map(|(i, b)| (b.label.as_str(), i))
        .collect();
    let next: Vec<Vec<usize>> = blocks
        .iter()
        .map(|b| {
            nopoll_clone::successors(b)
                .iter()
                .filter_map(|l| index.get(l.as_str()).copied())
                .collect()
        })
        .collect();
    let reached = |from: usize| -> BTreeSet<usize> {
        let mut seen = BTreeSet::new();
        let mut work = next[from].clone();
        while let Some(b) = work.pop() {
            if seen.insert(b) {
                work.extend(&next[b]);
            }
        }
        seen
    };
    let on_cycle: Vec<bool> = (0..blocks.len()).map(|b| reached(b).contains(&b)).collect();
    calls
        .into_iter()
        .filter(|(b, _)| straight || on_cycle[*b] || reached(*b).iter().any(|s| on_cycle[*s]))
        .map(|(b, callee)| (blocks[b].label.clone(), callee))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::module::LlModule;
    use crate::types::DOUBLE;

    /// [`MODULE_LEAVES`] is a claim about two bodies this crate writes: no
    /// call in them is anything but a leaf, asked WITHOUT the exemption.
    #[test]
    fn the_module_leaves_make_no_collecting_call() {
        let mut module = LlModule::new("x86_64-unknown-linux-gnu");
        let f = module.define_function("f", DOUBLE, vec![(DOUBLE, "%a".into())]);
        let entry = f.create_block("entry");
        let r = entry.call(DOUBLE, MODULE_LEAVES[0], &[(DOUBLE, "%a"), (DOUBLE, "%a")]);
        entry.ret(DOUBLE, &r);
        crate::codegen::numeric_remainder::define_checked_number_remainder_if_used(&mut module);
        let normalize = crate::expr::index_key::normalize_helper();
        let effects = crate::gc_call_effects::test_effects();
        let mut calls = 0;
        for name in MODULE_LEAVES {
            let helper = module
                .diagnostic_functions()
                .find(|f| f.name == name)
                .or((normalize.name == name).then_some(&normalize))
                .unwrap_or_else(|| panic!("{name} is not defined by the module"));
            for block in helper.blocks() {
                assert_eq!(
                    bounded_poll::collecting_call(block, effects, &[]),
                    None,
                    "{name}"
                );
                calls += block
                    .insts()
                    .iter()
                    .filter(
                        |i| matches!(i, LlInst::Call { callee, .. } if callee == "js_number_mod"),
                    )
                    .count();
            }
        }
        // The scan saw the one runtime call there is.
        assert_eq!(calls, 1);
    }

    /// Contracts (a) and (c) for the locals the entry test was about.
    #[test]
    fn a_write_may_not_undo_the_entry_test() {
        const ARRAY: u32 = 1;
        const COUNTER: u32 = 2;
        const TOTAL: u32 = 3;
        const OTHER: u32 = 4;
        let scope = CloneScope {
            arrays: &BTreeSet::from([ARRAY]),
            counter: Some(COUNTER),
            length_of: &[ARRAY],
            numbers: &BTreeSet::from([COUNTER, TOTAL]),
        };
        for numeric in [false, true] {
            assert!(!scope.admits_write(ARRAY, numeric));
            assert!(!scope.admits_write(COUNTER, numeric));
            assert_eq!(scope.admits_write(TOTAL, numeric), numeric);
            assert!(scope.admits_write(OTHER, numeric));
        }
    }
}
