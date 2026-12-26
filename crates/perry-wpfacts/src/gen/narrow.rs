//! Loop-test narrowing of a counter's interval (`model::range`).
//!
//! In `for (let i = a; i < e; u) body`, every read of `i` in `body` before
//! the body writes `i` sees a value that passed the test: it reads the
//! narrowed node `start`, which holds `i`'s values with the interval the test
//! leaves (`RangeOp::Clip`). From the body's first write on, and in the
//! update, `i` holds the start value or a value the body wrote: those reads
//! see `end`, the join of `start` and every body write. The counter's own
//! node is the join of the init and the update's writes, so the cycle
//! `i -> start -> end -> update -> i` stops at the test bound instead of
//! widening away.
//!
//! ## Guards
//!
//! The same split narrows a local by any comparison that guards code
//! (`narrow_guard`): an `if`'s branches, a `while` body, the right operand of
//! `&&`/`||`, the arms of `?:`, and the statements after an `if` whose branch
//! always leaves the block (`return`, `throw`, `break`, `continue`). A
//! condition implies the clips of its ordered comparisons of a local with a
//! bound through `&&` (true), `||` (false) and `!`. A negated comparison is
//! sound for the interval: a Number in a proper interval is an integer, never
//! NaN, so `!(x < b)` is `x >= b` for it; a ⊤ host or bound clips nothing.
//! Only a local of the body being walked that no closure captures mutably
//! (and no hoisted box holds) is narrowed (`scope_locals`), and the cells of
//! rule R-CELL-GUARD below.
//!
//! Rule R-CELL-GUARD: a cell of the body being walked (a binding it
//! captures, or one it declares that a closure writes or a hoisted box
//! holds) is narrowed by a test `x OP literal` alone (under any `!`), as a
//! local is, **up to the first interleaving point**: the first expression
//! whose own step may run code outside the body's text (a call, `new`, a
//! property read or write, `await`/`yield`, a ToPrimitive of a value that may
//! be an object, every kind `pure_step` does not list), and the entry of a
//! nested loop (a later run follows the calls of the one before). Until
//! then no code but the body's own has run since the test (one thread: a
//! scope object reaches a worker as a copy), so only the body's own writes
//! can change the cell, and they join the end node as a local's do. The
//! test runs no code between its read and the branch but the cell's own
//! ToPrimitive, and a cell that may hold an object has a ⊤ interval (no
//! clip, `range_input`). A module's top-level body has no cells.
//! `PERRY_FACTS_CELL_GUARD=0` turns it off; `PERRY_FACTS_SABOTAGE=cellguard`
//! narrows past every interleaving point.
//!
//! Rule R-SUM-GUARD (the stream-base guard `if (next + n > C) { ..; next =
//! K; } base = next;` of a module binding `next`). Three extensions of
//! R-CELL-GUARD, each under its argument:
//! - **Module bindings are cells.** A binding the module's top-level body
//!   declares is a cell of every function body of the module that names it
//!   (`Gen::module_bindings`). R-CELL-GUARD's argument does not ask who else
//!   may write the binding: up to the first interleaving point no code but
//!   the body's own text has run since the test (one thread; an importer
//!   cannot write an imported binding, and no perry API shares one across
//!   threads). The top-level body itself is unchanged (its bindings are its
//!   scope locals where no function writes them).
//! - **The test `x + e OP c`** (`x - e`, `e + x`; under any `!`), `e` a
//!   Number literal or another local and `c` Number literals and locals
//!   under `+` and `-` (`0x7fffffff - WINDOW`), is a cell test of `x` (`cell_test`),
//!   with rule R-OFFSET-CLIP's bound (`Bound::Offset`: exact only while the
//!   sum is inside ±2^53, else no clip). ECMA-262 13.8.1 / 13.15.3
//!   ApplyStringOrNumericBinaryOperator: both operands are read, then
//!   converted (ToPrimitive of `x`, then of `e`), then added; 13.10.1: the
//!   literal converts nothing. Code runs between the read of `x` and the
//!   branch only when `x` or `e` may hold an object, and then that operand's
//!   interval is ⊤ (`range_input`: only a node of Numbers alone has one), so
//!   the bound is ⊤ and nothing is clipped; the same for a String operand
//!   (the `+` concatenates). The bound takes `e`'s interval as it is (a
//!   negative `e` moves the bound up).
//! - **Rule DA-G for a cell** (`typeof_da::cell_half`): `if (test) { ..; x =
//!   v; }` with no `else`, `test` a cell test of `x` that does not write it,
//!   the arm's **last statement** the write `x = v;` and every other write
//!   of `x` in the arm a statement of the arm's own list. After the `if`
//!   `x` holds what the false test leaves it (nothing ran since the test) or
//!   a `v` (the arm's last step stored it: 13.15.2 evaluates `v` before
//!   PutValue, and nothing runs after it). That version is a cell narrowing:
//!   it ends at the first interleaving point after the `if`.
//!
//! Rule R-DIFF-CLIP (a guard of a difference: `const r = n - pos; if (r < 4)
//! return 0;`). `d - x OP y` implies `x OP' d - y`, `OP'` the mirrored
//! comparison, for a local `x`, a literal or local `d` and a bound `y`
//! (`Bound::Diff`, gated in `Gen::bound_node`); with `let v = d - x` in the
//! run right before an early-exit guard (`guard_aliases`) a fact `v OP y`
//! of the guard is that fact of the difference (`Gen::narrow_guard_skip`).
//! `x` is a scope local, never a cell. `PERRY_FACTS_DIFF_CLIP=0` turns it
//! off; `PERRY_FACTS_SABOTAGE=diffclip-gate|diffclip-mirror|diffclip-run|
//! diffclip-v` are its negative controls (`DiffSab`).
//! `PERRY_FACTS_SUM_GUARD=0` turns the three off; the `cellguard` sabotage
//! is their negative control too.
//!
//! The same conditions narrow a local by presence (`Implied::Present`): a
//! truthy test of it (`x`, `!x` false), `x != null` true or `x == null`
//! false leave its values but `null` and `undefined` (`Cons::NotNullish`),
//! and `x !== undefined` true or `x === undefined` false leave its values
//! but `undefined` (`Cons::NotUndefined`). It is one predicate with the
//! clips: what an `if` implies, `&&`, `||`, `?:`, a `while` and an early
//! exit imply alike, and a write in the guarded code joins the written
//! value back (the end node). `PERRY_FACTS_GUARD_PRESENCE=0` turns it off.
//! Rule G2: a truthy test of a
//! local's property (`x.f`, `!x.f` false) leaves its values but
//! `null`/`undefined` and the objects whose read of `f` holds only
//! `undefined`/`null` (`Cons::FieldTruthy`, solved per token). Rule
//! G2-false: a falsy test of it (`x.f` false, `!x.f` true, in every form
//! G2 takes: the `else` arm, `?:`, `&&`/`||`, an early exit) leaves its
//! values but `null`/`undefined` and the objects whose read of `f` cannot
//! be falsy (ECMA-262 7.1.2 ToBoolean: `guard::FALSY`; an object is never
//! falsy); a non-nullish primitive stays (its wrapper's read is not judged).
//! Rule G3: where `x.f === lit` is true (a String, Number, `null` or
//! `undefined` literal), and in a `switch (x.f)` clause that only `case`
//! tests of such literals of one type select (`Gen::case_narrow`), `x`
//! holds only the values whose read of `f` may yield a value of the
//! literal's type (ECMA-262 7.2.16 step 1, 14.12.2 CaseClauseIsSelected).
//! Rule G4: where `typeof x.f === s` is true (`!==` false), `s` the String
//! "number", "string" or "undefined", `x` holds only the values whose read
//! of `f` may yield a value of that type: the G3 test of a literal of the
//! type (ECMA-262 13.5.3 typeof table, 7.2.15 IsStrictlyEqual of Strings).
//! The other `typeof` results have no exact test; the false side implies
//! nothing.
//! Rule CASE-TYPEOF: in a `switch (typeof x)` clause (x a local) that only
//! `case` tests of one String "string", "number", "boolean" or "undefined"
//! select (`Gen::case_narrow`), `x` holds only values of that type, as
//! rule T6 narrows `typeof x === s` (ECMA-262 14.12.2
//! CaseClauseIsSelected). `PERRY_FACTS_CASE_TYPEOF=0` turns it off.
//! Rule TYPEOF-OBJECT: `typeof x === "object"` true leaves `x` its objects
//! and `null`, "function" its objects (13.5.3 typeof table: every other
//! primitive type has its own result), also as a CASE-TYPEOF clause.
//! `PERRY_FACTS_TYPEOF_OBJECT=0` turns it off.
//! Rule TYPEOF-CALL: of the objects, "object" keeps those without [[Call]]
//! and "function" those with it (13.5.3; `Cons::TypeofObject`). A value
//! that passed `typeof x === "object"` is no function, so
//! `Object.getPrototypeOf(x)` there is not `Function.prototype`.
//! `PERRY_FACTS_TYPEOF_CALL=0` turns it off.
//!
//! Rule AND-JOIN: `a && b` false and `a || b` true tell that one of the
//! two operands had that outcome (ECMA-262 13.13: `a && b` is falsy only
//! when `a` is, or `a` is truthy and `b` is falsy). A local both operands
//! narrow by presence then holds a value that passes the left operand's
//! filters or the right one's: one narrowing whose node takes both filtered
//! sets (`Presence::Either`, `join_sides`). A falsy local is a filter here
//! (7.1.2 ToBoolean: no object is falsy, `Presence::Falsy`), so `x && x.f
//! === true` false leaves `x` its falsy values and the values whose read of
//! `f` may be anything but `true` (rule G1's `NOT_TRUE`). A local only one
//! operand speaks of is told nothing.
//! `PERRY_FACTS_SABOTAGE=andjoin` takes the right operand's side alone
//! and `g1true` reads a failed `=== true` as a falsy read (the negative
//! controls).
//!
//! Rule R-ELEM-GUARD: the element read `p[c]` of a rest parameter `p` at
//! an array index literal `c` is a subject of every presence rule above,
//! as a local is, while the array is the body's own. ECMA-262 10.2.11
//! FunctionDeclarationInstantiation makes the rest array fresh for the call
//! (step 27, 15.1 IteratorBindingInitialization of a rest element): until
//! the body hands it on, no other code holds it, so only the body's own
//! text can write its elements. A read is *clean* when no use of `p` can
//! have run before it (`clean_stmts`): a use is every mention of `p` but
//! the element reads at an index literal and `p.length` (a call argument,
//! a store, a method call on it, an assignment of `p`, a closure naming
//! it), and a body with a closure that names `p` has no clean read. The
//! test's reads and the guarded read being clean, the element was written
//! by nobody between them: code they run outside the body (a getter of
//! `p[c].f`) holds no reference to `p`, and the read itself runs none (an
//! index below the length is an own data property; above it the chain has
//! no index key, the runtime refuses one on a built-in prototype). The
//! guarded read takes the narrowing's node (`Gen::elem_read`); a read
//! after a use reads the element as before.
//! `PERRY_FACTS_SABOTAGE=elemguard` takes every element read
//! for a clean one (the negative control).
//!
//! The bound is a literal, a local, or a local's `length` (an Array's
//! carries its length interval, `solve::arr_len`).
//!
//! ## The arm that completes (rule EXIT-ARM)
//!
//! After `if (c) A else B` with exactly one arm that always leaves, the
//! statements that follow run when the test selected the other arm, after
//! that arm ran (ECMA-262 14.6.2: the test is evaluated once, then the
//! selected arm; 14.2.2: the next statement of the list runs when it
//! completes normally). A local that arm does not write still holds the
//! value the test saw: the early-exit narrowing's start. A local it may
//! write holds that value or a value one of its writes produced: its
//! narrowing is pushed already written, so every read after the `if` sees
//! the end node, the clipped value joined with the writes the `if` made (a
//! collector registered before the `if` is walked, as rule DA's;
//! `Gen::exit_arm_begin`). The test's bound says nothing of a written
//! value, so such a narrowing carries no `below_length`/`below_local`
//! use (`Narrow::unwritten`). `PERRY_FACTS_SABOTAGE=exitnarrow` pushes the
//! narrowing unwritten again (the negative control).
//!
//! A cell the guard narrows (rules R-CELL-GUARD, R-SUM-GUARD: a captured
//! local or a module binding) takes the same collector for the arm's own
//! writes. Code the arm runs outside the body's text (a call, a getter, a
//! `valueOf`) may write any cell, and no collector sees that write: when
//! some step of the arm is not one `pure_step` admits (the step test rule
//! R-CELL-GUARD applies while a cell narrowing is live), the guard narrows
//! no cell but one every step is pure for (`arm_cells_kept`). The
//! `exitnarrow` control drops this too.
//!
//! ## Writes in an argument list (rule ARG-WRITE)
//!
//! A call evaluates its callee, then its arguments left to right, then
//! runs the body (ECMA-262 13.3.6.1 EvaluateCall, 13.3.8.1
//! ArgumentListEvaluation). What an asserting call (rule ASSERT-CALL) or a
//! predicate call implies, it implies of the values the arguments had
//! when each was evaluated. A local that a later argument writes no longer
//! holds that value when the call completes: after `chk(i, i = i + 1000)`
//! the guard `x >= 10` of `chk` was false of the old `i`, and `i` holds
//! the new one. So a fact of the call is kept only where the argument
//! list writes neither its local nor a local its bound reads
//! (`holds_past_args`; every form of a write, `written_local`). The
//! callee of such a call is a function reference: it writes nothing, and
//! a callee expression that could write runs before every argument.
//! `PERRY_FACTS_SABOTAGE=assertw` keeps those facts again (the negative
//! control).
//!
//! ## Writes on a leaving path
//!
//! A write ends the start reads for the code it can reach, not for the
//! program text after it. A branch of an `if` that always leaves
//! (`always_exits`) reaches the code after the `if` only through its jumps,
//! so after the branch each narrowing's `written` is what it was before it
//! when every way out of the branch lands outside the narrowing's code
//! (`jumps_leave`):
//! - an unlabeled `break`/`continue` out of the branch, with no loop or
//!   `switch` between the `if` and the narrowing (`Gen::jumps`): it lands at
//!   the narrowed loop's update (which reads the end node) or past the
//!   guarded code;
//! - a `return` or `throw`, and any exception, with no `try` between them
//!   (`Gen::tries`): no `catch` or `finally` of the narrowing's code runs
//!   after it;
//! - no labeled jump (where it lands is not followed).
//!
//! The write still reaches the end node and the local, so the update and
//! every read the jump reaches see it. `PERRY_FACTS_LEAVING_WRITES=0` ends
//! the start reads at the first write in the text again.
//!
//! The rule only applies where no other code can write `i` during the loop:
//! `i` is declared by the loop's `init` and no closure appears in the loop.
//! A nested loop that writes `i` ends the start reads before it (its body
//! reads may run after its own write). Reads in another function body
//! (a closure walked meanwhile) are never substituted.
//!
//! ## The update of a `for` (rule LOOP-STEP)
//!
//! `for (init; test; update) body` runs test, body, update per iteration
//! (ECMA-262 14.7.4.3 ForBodyEvaluation), and the update's operands run
//! left to right (13.16.1 the comma operator, 13.15.2 assignment). The
//! update is walked with the loop's narrowings: its reads see the end node
//! (the value the test saw, or a write of the body). The update's own write
//! of a narrowed local stays out of that end node (the next test clips it
//! again), so the reads the update makes after the write are reads of a
//! value no test has seen: from that write to the end of the update the
//! narrowing is `stepped` and narrows nothing; the read sees an enclosing
//! narrowing the write reached, else the local's own node. In `i--, j = i`
//! the `j` holds `i - 1`, not the test's `i >= 0`; in `j = i, i--` the read
//! runs first and keeps the test's fact. The flag is not undone by an arm
//! of `?:`, `&&` or `||` that runs instead of the writing one: the local's
//! node holds every value the end node does.
//! `PERRY_FACTS_SABOTAGE=loopstep` never sets it (the negative control).
//!
//! ## Arms that run instead of each other
//!
//! The branches of an `if`, of `?:` and the cases of a `switch` that no
//! case falls into are walked one after the other, but at run time one runs
//! instead of the other. The arm walked second starts from the `written`
//! flags as they were before the first (`narrow_arm_start`): a write in the
//! then branch (`pos = end`) does not make the else branch's read (`pos++`)
//! read the end node, which would join the else branch's own write into a
//! cycle the loop test does not clip. After the statement a narrowing is
//! written when any arm wrote it (`narrow_arms_join`), each arm after its own
//! leaving rule (`narrow_leave`). A case entered by falling through from the
//! one before it (one that does not always exit) also starts from that
//! case's state. `PERRY_FACTS_SABOTAGE=narrowelse` keeps only the last
//! arm's flags after the statement (the negative control).

use super::*;
use perry_hir::{CompareOp, Expr, Stmt};

mod typeof_da;
pub(crate) use self::typeof_da::*;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Narrow {
    mi: u32,
    id: u32,
    f: FnIdx,
    start: NodeId,
    end: NodeId,
    written: bool,
    /// The update is walked: it reads the end node, and its write (which
    /// runs after the body) reaches only the counter.
    in_update: bool,
    /// Rule LOOP-STEP: the update being walked wrote the local; the
    /// narrowing says nothing of the reads the update makes after it
    /// (`narrowed_write_web`).
    stepped: bool,
    /// `Gen::jumps` and `Gen::tries` where the narrowed code starts (for a
    /// loop, inside it): "Writes on a leaving path".
    jumps: u32,
    tries: u32,
    /// The test implies `local < a.length` for this local `a`
    /// (`gen/in_bounds.rs`).
    below_length: Option<u32>,
    /// The test implies `local < b` for this local `b` (rule CU,
    /// `Gen::code_unit_read`).
    below_local: Option<u32>,
    /// Pushed by an assignment (`Gen::narrow_assigned`), not by a test:
    /// it implies no interval or presence of the local.
    assigned: bool,
    /// Rule FOR-ASSIGN: the loop head of a counter its `for` init assigns
    /// (`Gen::narrow_for`): every write of the local in the loop, the
    /// update's too, reaches it (`narrowed_write`). `NO_NODE` otherwise.
    head: NodeId,
    /// Rule WEB (`gen/webs.rs`): the def-use web (with a node) of the
    /// local's read the test saw (its start clips that web's node), or of
    /// the def the version holds. `None`: no one such web (the local is not
    /// split here; a def outside every web node: a dead def, one of a web
    /// without a node; a test reading several webs). It applies to the
    /// reads that see the local's node and to the reads of its own web; a
    /// read of another web reads that web's node, which holds every def
    /// reaching the read (a def of another web does not reach it).
    web: Option<u32>,
    /// Rule R-CELL-GUARD: the narrowed binding is a cell (captured, or
    /// declared here and written by a closure); the narrowing ends at the
    /// first interleaving point (`dead`).
    cell: bool,
    /// A cell narrowing past an interleaving point: it narrows nothing more.
    dead: bool,
}

impl Narrow {
    /// (module, local, function body).
    pub(crate) fn key(&self) -> (u32, u32, FnIdx) {
        (self.mi, self.id, self.f)
    }

    /// A read of the local in this narrowing's web (`web_of`) still yields
    /// the value the test saw; a read of another web may not.
    pub(crate) fn unwritten(&self) -> bool {
        !self.written && !self.assigned && !self.dead
    }

    /// The web a read must be of for the narrowing to say anything of it.
    pub(crate) fn web_of(&self) -> Option<u32> {
        self.web
    }

    pub(crate) fn below_length_of(&self) -> Option<u32> {
        self.below_length
    }

    pub(crate) fn below_local_of(&self) -> Option<u32> {
        self.below_local
    }
}

/// The local `b` of a clip `< b`.
fn below_local(kind: u8, bound: &Bound) -> Option<u32> {
    match bound {
        Bound::Local(b) if kind == crate::model::range::CLIP_LT => Some(*b),
        _ => None,
    }
}

/// The local `a` of a clip `< a.length`.
fn below_length(kind: u8, bound: &Bound) -> Option<u32> {
    match bound {
        Bound::Length(a) if kind == crate::model::range::CLIP_LT => Some(*a),
        _ => None,
    }
}

fn expr_has(e: &Expr, p: &mut impl FnMut(&Expr) -> bool) -> bool {
    if p(e) {
        return true;
    }
    let mut hit = false;
    perry_hir::walker::walk_expr_children(e, &mut |c| {
        if !hit && expr_has(c, p) {
            hit = true;
        }
    });
    hit
}

fn stmt_has(s: &Stmt, p: &mut impl FnMut(&Expr) -> bool) -> bool {
    perry_hir::walker::stmt_any_expr(s, &mut |e| expr_has(e, p))
}

/// What `Gen::exit_arm_begin` started for one `if` (`Gen::exit_arm_end`):
/// `k` collectors, and the cells the completing arm leaves narrowable
/// (`arm_cells_kept`; `None`: all of them).
pub(crate) struct ExitArm {
    k: usize,
    cells: Option<Vec<u32>>,
}

/// Rule EXIT-ARM for cells (module docs, "The arm that completes"): `None`
/// when every step of the completing arm `arm` runs no code outside the
/// body's text (`pure_step`), so only the arm's own writes change a cell
/// and they reach its collector. Otherwise some step may run other code (a
/// call, a getter, a `valueOf`), which may write any cell where no
/// collector sees it: `Some(kept)`, the cells `x` for which every step is
/// pure with `only = x` (its own ToNumeric, as in rule R-CELL-GUARD).
/// Fail-closed: a step `pure_step` does not list is such code.
fn arm_cells_kept(arm: &[Stmt]) -> Option<Vec<u32>> {
    let mut cand: Option<Vec<u32>> = None;
    for s in arm {
        stmt_has(s, &mut |e| {
            if !pure_step(e, None) {
                // Only a cell the step reads or updates can make it pure
                // (`pure_step` with `only`).
                let mut ids = Vec::new();
                expr_has(e, &mut |c| {
                    if let Expr::LocalGet(x) | Expr::Update { id: x, .. } = c {
                        ids.push(*x);
                    }
                    false
                });
                cand = Some(ids);
            }
            cand.is_some()
        });
        if cand.is_some() {
            break;
        }
    }
    let mut kept = cand?;
    kept.sort_unstable();
    kept.dedup();
    kept.retain(|&x| {
        !arm.iter()
            .any(|s| stmt_has(s, &mut |e| !pure_step(e, Some(x))))
    });
    Some(kept)
}

/// The write scan of this module: every test for "writes a local" goes
/// through it. The local the expression `e` itself writes (its operands not
/// looked at), in every form a write of a local has in the HIR: `LocalSet`
/// (assignment; the compound and logical assignments, destructuring
/// targets and `for-in` / `for-of` heads lower to it), `Update`, and the
/// local a `with` statement's assignment falls back to when the object has
/// no such property (`WithSet`).
pub(crate) fn written_local(e: &Expr) -> Option<u32> {
    match e {
        Expr::LocalSet(l, _) | Expr::Update { id: l, .. } => Some(*l),
        Expr::WithSet {
            fallback:
                perry_hir::WithSetFallback::Local(l) | perry_hir::WithSetFallback::SloppyImplicit(l),
            ..
        } => Some(*l),
        _ => None,
    }
}

fn writes(e: &Expr, id: u32) -> bool {
    written_local(e) == Some(id)
}

/// Rule ARG-WRITE (module docs, "Writes in an argument list"): whether
/// the fact `f` a call implies of its arguments' values still holds when
/// the call has completed: no argument writes the fact's local, nor a
/// local its bound reads (closure bodies not entered: a local a closure
/// writes is outside the narrowing scope, `scope_locals`).
pub(crate) fn holds_past_args(f: &Implied, args: &[Expr]) -> bool {
    !args.iter().any(|a| {
        expr_has(a, &mut |e| {
            written_local(e).is_some_and(|w| match f {
                Implied::Present(id, _) => w == *id,
                Implied::Clip(id, _, b) => w == *id || b.reads(w),
            })
        })
    })
}

/// Whether running `s` may write local `id` (closure bodies not entered):
/// an assignment, an update or a `with` fallback write in one of its
/// expressions (`writes`), or a
/// declaration of `id` in it or in a statement nested in it. A function's
/// `var` is one binding for the whole body (ECMA-262 10.2.11
/// FunctionDeclarationInstantiation: `undefined` at entry); the HIR
/// declares it once more where each declarator stands, as a `Stmt::Let`
/// of the same local, and that declarator stores its initializer into the
/// existing binding (14.3.2.1 `VariableDeclaration : BindingIdentifier
/// Initializer`: PutValue), a write like `x = e`. A `Let` without an
/// initializer and a `catch` parameter bind the local afresh: counted too.
pub(crate) fn stmt_writes(s: &Stmt, id: u32) -> bool {
    fn declares(s: &Stmt, id: u32) -> bool {
        let own = match s {
            Stmt::Let { id: l, .. } => *l == id,
            Stmt::Try { catch: Some(c), .. } => c.param.as_ref().is_some_and(|(l, _)| *l == id),
            _ => false,
        };
        let mut hit = own;
        perry_hir::walker::stmt_for_each_child(s, &mut |c| hit = hit || declares(c, id));
        hit
    }
    declares(s, id) || stmt_has(s, &mut |e| writes(e, id))
}

/// The locals running `s` may write (closure bodies not entered): the
/// ones `stmt_writes` holds of, a write in one of its expressions
/// (`written_local`) or a declaration in it or in a statement nested in
/// it.
pub(crate) fn written_locals(s: &Stmt, out: &mut Vec<u32>) {
    fn declared(s: &Stmt, out: &mut Vec<u32>) {
        match s {
            Stmt::Let { id, .. } => out.push(*id),
            Stmt::Try { catch: Some(c), .. } => out.extend(c.param.as_ref().map(|(l, _)| *l)),
            _ => {}
        }
        perry_hir::walker::stmt_for_each_child(s, &mut |c| declared(c, out));
    }
    declared(s, out);
    stmt_has(s, &mut |e| {
        out.extend(written_local(e));
        false
    });
}

/// Rule FOR-ASSIGN on (`PERRY_FACTS_FOR_ASSIGN=0`: a counter its `for` init
/// assigns is narrowed from the local's node, the join of all its writes).
fn for_assign_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("PERRY_FACTS_FOR_ASSIGN").as_deref() != Ok("0"))
}

impl<'a> Gen<'a> {
    /// Start narrowing the counter of a `for` loop (see the module docs);
    /// whether it did. Called after the test is walked, before the update
    /// and the body.
    pub(crate) fn narrow_for(
        &mut self,
        fx: &Fx,
        init: Option<&Stmt>,
        init_set: Option<(u32, u32, NodeId, Option<(NodeId, u8)>)>,
        condition: Option<&Expr>,
        update: Option<&Expr>,
        body: &[Stmt],
    ) -> Option<u32> {
        if !self.int_ranges {
            return None;
        }
        // The counter: declared by the init (`for (let i = a; ...)`), or
        // (rule FOR-ASSIGN) assigned by it (`for (i = a; ...)`), its value
        // node `init_set` (the init's write, `last_local_set`).
        let (id, assigned) = match init {
            Some(Stmt::Let { id, .. }) => (*id, None),
            Some(Stmt::Expr(Expr::LocalSet(id, _))) if for_assign_on() => match init_set {
                Some((m, l, vn, guard)) if m == fx.module && l == *id => (*id, Some((vn, guard))),
                _ => return None,
            },
            _ => return None,
        };
        // Every comparison of the counter the test implies (`implied`:
        // through `&&`, predicates, pure bound expressions).
        let Some(cond) = condition else {
            return None;
        };
        let module: &'a perry_hir::Module = self.modules[fx.module as usize].1;
        let pred = |fid: u32| -> Option<Predicate<'a>> {
            module
                .functions
                .iter()
                .find(|f| f.id == fid)
                .and_then(predicate_of)
        };
        let mut facts = Vec::new();
        implied(cond, true, &|l| Some(Bound::Local(l)), &pred, 0, &mut facts);
        // Without guard ranges (`FactsConfig::no_guard_ranges`) only a test
        // that is one comparison with a literal, a local or a `length`.
        let simple = self.guard_ranges || matches!(cond, Expr::Compare { .. });
        let clips: Vec<(u8, Bound)> = facts
            .into_iter()
            .filter_map(|f| match f {
                Implied::Clip(l, k, b) => Some((l, k, b)),
                Implied::Present(..) => None,
            })
            .filter(|(l, _, b)| {
                *l == id
                    && !matches!(b, Bound::Char(_))
                    && (self.guard_ranges
                        || !matches!(b, Bound::Op(..) | Bound::Offset { .. } | Bound::Diff { .. }))
            })
            .filter(|_| simple)
            .map(|(_, k, b)| (k, b))
            .collect();
        if clips.is_empty() {
            return None;
        }
        let closure = &mut |e: &Expr| matches!(e, Expr::Closure { .. });
        if body.iter().any(|s| stmt_has(s, closure))
            || update.is_some_and(|u| expr_has(u, closure))
            || expr_has(cond, closure)
        {
            return None;
        }
        let mi = fx.module;
        let i = self.local(mi, id);
        // Rule FOR-ASSIGN (ECMA-262 14.7.4.2 ForLoopEvaluation, 14.7.4.3
        // ForBodyEvaluation): `for (i = a; c; u) B` runs `i = a`, then test,
        // body and increment per iteration. Where no other code writes `i`
        // while the loop runs (a local of this body no closure writes and no
        // box holds, `scope_locals`; no closure in the loop, above; not a
        // parameter a sloppy mapped `arguments` aliases, 10.4.4.7) and the
        // test writes no `i`, an iteration starts with `a`'s value or the
        // last write of `i` in the loop: the head joins those (the init's
        // value here, the loop's writes in `narrowed_write`). The local's
        // node, the join of every write of `i` in the body, stays what the
        // reads after the loop see.
        let mut head = NO_NODE;
        if let Some((vn, guard)) = assigned {
            let own = self
                .narrow_scope
                .as_ref()
                .is_some_and(|(f, ls)| *f == fx.f && ls.contains(&id));
            let mapped = self
                .mapped_params
                .as_ref()
                .is_some_and(|(f, ps)| *f == fx.f && ps.contains(&id));
            if !own || mapped || expr_has(cond, &mut |e| writes(e, id)) {
                return None;
            }
            head = self.tmp("for-assign head");
            self.zs_carrier(head);
            match guard {
                None => self.m.edge(vn, head),
                Some((t, test)) => self.m.cons(
                    t,
                    Cons::Guard {
                        test,
                        from: vn,
                        dst: head,
                    },
                ),
            }
            self.named_reads(i, &[head]);
        }
        // Rule WEB: the counter's web at the test. Where FOR-ASSIGN built a
        // head (gated; simplified in WEB1 P4) the head stays the start.
        let webs = self.webs_read_in(mi, cond);
        let web = webs.get(&id).copied().flatten();
        // One clip per comparison, chained: the reads see their meet.
        let mut start = if head != NO_NODE {
            head
        } else {
            match web {
                Some(k) => self.web_node(mi, id, k),
                None => i,
            }
        };
        let mut below = None;
        let mut below_l = None;
        for (kind, bound) in clips {
            below = below.or(below_length(kind, &bound));
            below_l = below_l.or(below_local(kind, &bound));
            let b = self.bound_node(mi, bound, &webs);
            let dst = self.tmp("narrow");
            self.zs_carrier(dst);
            self.m.edge(start, dst);
            self.range_rule(crate::model::RangeOp::Clip(kind), start, Some(b), dst);
            start = dst;
        }
        let end = self.tmp("narrow-end");
        self.zs_carrier(end);
        self.m.edge(start, end);
        self.end_relay_of(end);
        self.named_reads(i, &[start, end]);
        self.narrow.push(Narrow {
            mi,
            id,
            f: self.m.cur_fn,
            start,
            end,
            written: false,
            in_update: false,
            stepped: false,
            jumps: self.jumps,
            tries: self.tries,
            below_length: below,
            below_local: below_l,
            assigned: false,
            head,
            web,
            cell: false,
            dead: false,
        });
        Some(id)
    }

    /// Walking the update (`true`) or the body (`false`) of the `n`
    /// innermost narrowings (the ones a `for` loop pushed).
    pub(crate) fn narrow_in_update(&mut self, n: usize, on: bool) {
        let len = self.narrow.len();
        for x in &mut self.narrow[len - n..] {
            x.in_update = on;
            x.written = on;
            x.stepped = false;
        }
    }

    pub(crate) fn narrow_end(&mut self) {
        self.narrow.pop();
    }

    /// Rule R-END-RELAY: the `end` node of a narrowing no write of the
    /// narrowed code reaches is a relay of its `start` (`Node::relay`).
    ///
    /// Until `narrowed_write_web` adds a write, `start -> end` is the one
    /// edge into `end` (this module makes no other; a summary instance
    /// copies the node with its edges), so `end` holds exactly its start's
    /// values and its interval is its start's, not that interval widened a
    /// second time. The second widening is what cost a rung: below a uint32
    /// length the clip leaves `[0, 2^32 - 2]`, no ladder threshold, so the
    /// copy target `end` jumped to `2^32 - 1`, the update's `+ 1` gave
    /// `2^32`, and the counter climbed to the next rung (`2^33 - 1`; `2^32 -
    /// 1` below an int32 bound, where the exact `2^31 - 1` is an int32).
    ///
    /// Sound: a relay holds the join of every interval delivered to it
    /// (`solve::grow_rule_range`), which covers every value it holds;
    /// widening only ever added to that join. Termination is unchanged:
    /// every cycle through such an `end` enters it from `start`, and no
    /// cycle is cut at `end` alone, since `end` adds no value of its own
    /// (R-GATE-RANGE's argument for a one-source relay); the first write
    /// that reaches `end` makes it a widening copy target again, because
    /// `end -> write -> end` is then a cycle that may pass no other one.
    /// `PERRY_FACTS_END_RELAY=0` turns the rule off;
    /// `PERRY_FACTS_SABOTAGE=endrelay` keeps the write out of `end`.
    fn end_relay_of(&mut self, end: NodeId) {
        if self.end_relay {
            self.m.nodes[end as usize].set_relay(true);
        }
    }

    /// `reads` are what narrowed reads of the local with node `local` see
    /// (`Model::name_of`).
    fn named_reads(&mut self, local: NodeId, reads: &[NodeId]) {
        for &r in reads {
            if r != local {
                self.m.name_of.insert(r, local);
            }
        }
    }

    /// The node a read of local `id` sees under a narrowing, if any.
    ///
    /// An outlined for-in body (`Gen::for_in_body`) runs in place, between
    /// the enclosing loops' tests and their updates: its read of the
    /// enclosing function's local sees that function's narrowings, as its
    /// write reaches them (`narrowed_write`, `write_fns`), as a capture of
    /// the narrowed node.
    ///
    /// `web`: the read's def-use web (rule WEB), `None` when the read is of
    /// no one web with a node (a local no web splits, `this`, the global
    /// object, an element id): only a narrowing of that very web, or for
    /// `None` one of no web, applies (`Narrow::web`). A def of web `k` stays
    /// out of a narrowing of web `j` (`narrowed_write_web`), so after
    /// `if (d > 20) return; use(d); d = 1000` the narrowing `d <= 20` is
    /// still on the stack, unwritten, and holds of no later read of `d`.
    pub(crate) fn narrowed_read(&mut self, mi: u32, id: u32, web: Option<u32>) -> Option<NodeId> {
        if self.bound_web_sabotage && web.is_none() {
            return self.narrowed_read_any_web(mi, id);
        }
        self.narrowed_node(mi, id, |n| n.web == web)
    }

    /// `narrowed_read` that takes the innermost narrowing of any web: no
    /// fact about any read of a split local. Only the negative control
    /// `PERRY_FACTS_SABOTAGE=boundweb` asks for it.
    fn narrowed_read_any_web(&mut self, mi: u32, id: u32) -> Option<NodeId> {
        self.narrowed_node(mi, id, |_| true)
    }

    /// What a read of local `id` at the current point sees when the caller
    /// knows its web (rule WEB), `None` a local no web splits or a read of
    /// no one web: the narrowing of that very web, else the web's node,
    /// else the local's (the join of all its webs).
    pub(crate) fn web_read(&mut self, mi: u32, id: u32, web: Option<u32>) -> NodeId {
        if self.bound_web_sabotage {
            return match self.narrowed_read_any_web(mi, id) {
                Some(n) => n,
                None => self.local(mi, id),
            };
        }
        match (self.narrowed_read(mi, id, web), web) {
            (Some(n), _) => n,
            (None, Some(k)) => self.web_node(mi, id, k),
            (None, None) => self.local(mi, id),
        }
    }

    /// The node of the innermost live narrowing of local `id` that `of`
    /// admits, as a read at the current point sees it.
    fn narrowed_node(&mut self, mi: u32, id: u32, of: impl Fn(&Narrow) -> bool) -> Option<NodeId> {
        let cur = self.m.cur_fn;
        let fs = self.write_fns(cur);
        let n = self
            .narrow
            .iter()
            .rev()
            .find(|n| {
                !n.dead && !n.stepped && n.mi == mi && n.id == id && fs.contains(&n.f) && of(n)
            })
            .map(|n| if n.written { n.end } else { n.start })?;
        if cur != NO_FN && self.m.node_fn[n as usize] != cur {
            self.m.captures.insert((n, cur));
        }
        Some(n)
    }

    /// A write of `vn` into local `id`: it reaches every narrowing's end
    /// node, and later reads see the end.
    ///
    /// An outlined for-in body (`Gen::for_in_body`) is its own function but
    /// runs the enclosing function's statements: its write of the enclosing
    /// function's local reaches that function's narrowings and collectors
    /// too, as a capture of their nodes (the body's runs copy them per run
    /// of the enclosing function, as they do the local's node).
    pub(crate) fn narrowed_write(&mut self, mi: u32, id: u32, vn: NodeId) {
        self.narrowed_write_web(mi, id, vn, None);
    }

    /// `narrowed_write` of a def whose web (rule WEB) is `web`: a
    /// narrowing of another web is read only by reads of that web, which
    /// this def does not reach (each read's web holds every def reaching
    /// it), so the def neither reaches its end node nor ends its start
    /// reads (rule R-GUARD-BACKEDGE needs it: a loop's raw def stays out
    /// of the loop-head web's version). A narrowing of no one web
    /// (`Narrow::web` `None`) still takes it.
    pub(crate) fn narrowed_write_web(&mut self, mi: u32, id: u32, vn: NodeId, web: Option<u32>) {
        let cur = self.m.cur_fn;
        let fs = self.write_fns(cur);
        let step = !self.loop_step_sabotage;
        let ends: Vec<NodeId> = self
            .narrow
            .iter_mut()
            .filter(|n| n.mi == mi && n.id == id && fs.contains(&n.f))
            .filter(|n| web.is_none() || n.web.is_none() || n.web == web)
            .filter_map(|n| {
                if n.in_update {
                    // Rule LOOP-STEP (module docs): the update's write
                    // stays out of the end node and ends the narrowing
                    // for the rest of the update.
                    n.stepped = step;
                    return None;
                }
                n.written = true;
                Some(n.end)
            })
            .collect();
        // R-END-RELAY: an end a write reaches joins and widens again. The
        // negative control keeps the write out and the end a relay.
        let ends = if self.end_relay_sabotage {
            Vec::new()
        } else {
            ends
        };
        for &e in &ends {
            self.m.nodes[e as usize].set_relay(false);
        }
        // Rule FOR-ASSIGN: a write in the loop of a counter its init assigns
        // (the update's too) reaches the loop head.
        let heads: Vec<NodeId> = self
            .narrow
            .iter()
            .filter(|n| n.mi == mi && n.id == id && fs.contains(&n.f) && n.head != NO_NODE)
            .map(|n| n.head)
            .collect();
        // Rule DA: the write reaches the collector of every `if`/`switch`
        // being walked that writes the local on each normal completion.
        let cs: Vec<NodeId> = self
            .def_collect
            .iter()
            .filter(|c| c.0 == mi && c.1 == id && fs.contains(&c.2))
            .map(|c| c.3)
            .collect();
        for e in ends.into_iter().chain(heads).chain(cs) {
            if self.m.node_fn[e as usize] != cur {
                self.m.captures.insert((e, cur));
            }
            self.m.edge(vn, e);
        }
    }

    /// The functions whose locals a write in `f` writes: `f`, and while `f`
    /// is an outlined for-in body being walked, the function enclosing it.
    fn write_fns(&self, mut f: crate::model::FnIdx) -> Vec<crate::model::FnIdx> {
        let mut fs = vec![f];
        while f != NO_FN
            && self
                .for_in_key
                .iter()
                .any(|&(_, _, k, _)| self.m.node_fn[k as usize] == f)
        {
            f = self.m.funcs[f as usize].parent;
            fs.push(f);
        }
        fs
    }

    /// Rule FORIN-NARROW: whether the walked body `f` runs the statements
    /// of the body whose narrowing scope is entered. An outlined for-in body
    /// (`Gen::for_in_body`) is its own function but runs the enclosing
    /// function's statements in place, once per key, as the loop does
    /// (ECMA-262 14.7.5.7 ForIn/OfBodyEvaluation): a guard in it narrows the
    /// enclosing body's locals as the same guard in a loop body does
    /// (`write_fns`, as for its writes). `PERRY_FACTS_FORIN_NARROW=0` turns
    /// it off: only the scope's own function narrows.
    pub(crate) fn narrow_scope_covers(&self, f: crate::model::FnIdx) -> bool {
        let Some((sf, _)) = self.narrow_scope.as_ref() else {
            return false;
        };
        *sf == f || (forin_narrow_on() && self.write_fns(f).contains(sf))
    }

    /// The functions whose narrowings a nested loop walked in `f` may
    /// write (`narrow_enter_loop`): `f`, and under FORIN-NARROW the bodies
    /// an outlined for-in body runs the statements of (`write_fns`).
    fn loop_fns(&self, f: crate::model::FnIdx) -> Vec<crate::model::FnIdx> {
        if forin_narrow_on() {
            self.write_fns(f)
        } else {
            vec![f]
        }
    }

    /// Exclusive arms (the branches of an `if`, of `?:`, the cases of a
    /// `switch` one reaches only by its own test): every narrowing's
    /// `written` now, whatever the leaving-write knob.
    pub(crate) fn narrow_written_all(&self) -> Vec<bool> {
        self.narrow.iter().map(|n| n.written).collect()
    }

    /// An arm that runs instead of the one walked before it starts from
    /// `start` (taken before that arm), not from the state it left. A
    /// narrowing pushed or popped since (`len` differs) leaves the state
    /// as it is: the walk then keeps the arms in sequence, as before.
    pub(crate) fn narrow_arm_start(&mut self, start: &[bool]) {
        if start.len() != self.narrow.len() {
            return;
        }
        for (n, &w) in self.narrow.iter_mut().zip(start) {
            n.written = w;
        }
    }

    /// After exclusive arms: a narrowing is written when any arm wrote it
    /// (`arms` are the states the arms ended in, each after its own
    /// `narrow_leave`). The sabotage `narrowelse` keeps the last arm only.
    pub(crate) fn narrow_arms_join(&mut self, arms: &[Vec<bool>]) {
        let n = self.narrow.len();
        if arms.iter().any(|a| a.len() != n) {
            return;
        }
        let arms = if self.narrow_else_sabotage {
            &arms[arms.len() - 1..]
        } else {
            arms
        };
        for (i, x) in self.narrow.iter_mut().enumerate() {
            x.written = arms.iter().any(|a| a[i]);
        }
    }

    /// Before walking a branch of an `if`: each narrowing's `written`.
    pub(crate) fn narrow_snapshot(&self) -> Vec<bool> {
        if !self.leaving_writes {
            return Vec::new();
        }
        self.narrow.iter().map(|n| n.written).collect()
    }

    /// After walking `branch` (`pre` from `narrow_snapshot` before it): a
    /// write in a branch that always leaves past a narrowing's code does
    /// not reach the reads after the `if` (module docs, "Writes on a
    /// leaving path").
    pub(crate) fn narrow_leave(&mut self, branch: &[Stmt], pre: Vec<bool>) {
        if pre.is_empty() {
            return;
        }
        if self.branch_writes_reach_after(branch) {
            return;
        }
        let sabotage = self.leaving_write_sabotage;
        let (f, jumps, tries) = (self.m.cur_fn, self.jumps, self.tries);
        for (n, w) in self.narrow.iter_mut().zip(pre) {
            if n.f == f && (sabotage || (n.jumps == jumps && n.tries == tries)) {
                n.written = w;
            }
        }
    }

    /// The leaving-write rule's verdict on `branch` of an `if`: whether its
    /// writes reach the reads after the `if` (module docs, "Writes on a
    /// leaving path"). They do not when it always leaves and every way out
    /// lands outside the narrowings' code (`jumps_leave`); under the
    /// `leavingwrite` sabotage no branch's writes do. `narrow_leave` and
    /// rule DA-G (`da_half`) both take this verdict.
    pub(crate) fn branch_writes_reach_after(&self, branch: &[Stmt]) -> bool {
        if !self.leaving_writes {
            return true;
        }
        !self.leaving_write_sabotage && !(always_exits(branch) && jumps_leave(branch))
    }

    /// Rule EXIT-ARM (module docs, "The arm that completes"). Before the
    /// statement `s` of a list is walked: when `s` is an `if` with exactly
    /// one arm that always leaves, one collector per local of the body
    /// (`scope_locals`) that the other arm may write (`stmt_writes`: an
    /// assignment, an update or a `var` declarator anywhere in it, nested
    /// statements and loops included; no closure writes such a local).
    /// Every write of the local while the `if` is walked reaches its
    /// collector (`narrowed_write`); the test's and the leaving arm's
    /// writes reach it too, which only widens it. A cell of the body
    /// (`Gen::narrow_cells`) the arm may write takes a collector too, and
    /// `arm_cells_kept` says which cells the arm's other code leaves
    /// narrowable. What it pushed (`exit_arm_end`).
    pub(crate) fn exit_arm_begin(&mut self, fx: &Fx, s: &Stmt) -> ExitArm {
        let none = ExitArm { k: 0, cells: None };
        let Stmt::If {
            then_branch,
            else_branch,
            ..
        } = s
        else {
            return none;
        };
        if self.exit_narrow_sabotage || !self.narrow_scope_covers(fx.f) {
            return none;
        }
        let then_exits = always_exits(then_branch);
        let else_exits = else_branch.as_deref().is_some_and(always_exits);
        let arm: &[Stmt] = match (then_exits, else_exits) {
            (true, false) => else_branch.as_deref().unwrap_or(&[]),
            (false, true) => then_branch,
            _ => return none,
        };
        let Some((_, scope)) = self.narrow_scope.as_ref() else {
            return none;
        };
        // Rule R-CELL-GUARD's cells of this body (`narrow_guard_facts`
        // narrows only those).
        let cells = self
            .narrow_cells
            .as_ref()
            .filter(|(cf, _)| *cf == fx.f)
            .map(|(_, cs)| cs);
        let mut ids: Vec<u32> = Vec::new();
        for a in arm {
            written_locals(a, &mut ids);
        }
        ids.retain(|x| scope.contains(x) || cells.is_some_and(|cs| cs.contains(x)));
        let cells = cells.and_then(|_| arm_cells_kept(arm));
        ids.sort_unstable();
        ids.dedup();
        let prev = std::mem::replace(&mut self.m.cur_fn, fx.f);
        for &x in &ids {
            let c = self.tmp("exit-arm");
            self.zs_carrier(c);
            self.def_collect.push((fx.module, x, fx.f, c));
            self.def_collect_web.push(None);
        }
        self.m.cur_fn = prev;
        ExitArm {
            k: ids.len(),
            cells,
        }
    }

    /// After the `if` (`exit_arm_begin`): the written locals and cells
    /// with their collectors, and the cells the arm leaves narrowable, for
    /// the early-exit guard's narrowings (`Gen::exit_arm_written`,
    /// `Gen::exit_arm_cells`, `narrow_guard_facts`).
    pub(crate) fn exit_arm_end(&mut self, a: ExitArm) -> (Vec<(u32, NodeId)>, Option<Vec<u32>>) {
        let at = self.def_collect.len() - a.k;
        self.def_collect_web.truncate(at);
        let written = self
            .def_collect
            .drain(at..)
            .map(|(_, id, _, c)| (id, c))
            .collect();
        (written, a.cells)
    }

    /// Before walking a loop: a narrowed local it writes is read through the
    /// end node inside it (a read there may follow the write: in the next
    /// iteration, through the back edge). Every write counts, a `var`
    /// declarator included (`stmt_writes`).
    pub(crate) fn narrow_enter_loop(&mut self, s: &Stmt) {
        if self.narrow.is_empty() {
            return;
        }
        // R-CELL-GUARD: a later run of the loop body follows whatever the
        // run before it called, so a cell narrowing ends at the loop.
        self.cell_kill();
        let fs = self.loop_fns(self.m.cur_fn);
        let sabotage = self.var_decl_write_sabotage;
        for i in 0..self.narrow.len() {
            let n = self.narrow[i];
            let w = if sabotage {
                stmt_has(s, &mut |e| writes(e, n.id))
            } else {
                stmt_writes(s, n.id)
            };
            if fs.contains(&n.f) && !n.written && w {
                self.narrow[i].written = true;
            }
        }
    }
}

/// The locals of a function body (its parameters and every `let` outside
/// nested function bodies) that no code but the body itself can write: not
/// captured mutably by a closure in it, not in a hoisted box, not a
/// parameter a mapped `arguments` object aliases (`mapped_params`).
pub(crate) fn scope_locals(
    params: &[perry_hir::Param],
    body: &[Stmt],
) -> crate::pts::FxHashSet<u32> {
    let mut decl = crate::pts::FxHashSet::default();
    let mut excl = crate::pts::FxHashSet::default();
    for p in params {
        decl.insert(p.id);
    }
    excl.extend(mapped_params(params));
    scan_stmts(body, &mut decl, &mut excl);
    decl.retain(|id| !excl.contains(id));
    decl
}

/// Rule ARGALIAS: the parameters a sloppy function with a simple parameter
/// list binds to its `arguments` object (ECMA-262 10.4.4.7
/// CreateMappedArgumentsObject; the HIR lists them in
/// `ArgumentsObjectMeta::mapped_parameter_ids`). A write of `arguments[i]`
/// (10.4.4.2 [[DefineOwnProperty]], 10.4.4.4 [[Set]]) writes the parameter
/// at no write of it in the text: in the body, in a callee handed the
/// object, or in any code the object escaped to. So no code point of the
/// body is known to keep such a parameter unwritten, and none of its
/// narrowings (guards, assignment versions, rule DA, the in-bounds proof)
/// may hold. The parameter's own node takes every such write (`gen.rs`,
/// the mapped edges). Strict code (10.4.4.6) and a non-simple parameter
/// list map nothing; an arrow has no `arguments` of its own.
/// `PERRY_FACTS_ARGALIAS=0` turns the rule off (sabotage).
pub(crate) fn mapped_params(params: &[perry_hir::Param]) -> impl Iterator<Item = u32> + '_ {
    params
        .iter()
        .filter_map(|p| p.arguments_object.as_ref())
        .filter(|a| arg_alias_on() && !a.strict && a.simple_parameters)
        .flat_map(|a| a.mapped_parameter_ids.iter().map(|&(_, l)| l))
}

fn arg_alias_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("PERRY_FACTS_ARGALIAS").as_deref() != Ok("0"))
}

/// Rule PARAM-ENTRY: the parameters of a body that get an entry version
/// (`Gen::narrow_enter`): plain ones (no default, not rest, not
/// `arguments`) the body writes, in its `scope_locals`. None when a sloppy
/// mapped `arguments` aliases the parameters (ECMA-262 10.4.4.7: a write of
/// `arguments[i]` writes the parameter at no write of it in the text).
/// None for a parameter that an initializer of the list assigns (it is
/// written between its binding and the body).
/// `PERRY_FACTS_PARAM_ENTRY=0` turns the rule off.
pub(crate) fn entry_params(
    params: &[perry_hir::Param],
    body: &[Stmt],
) -> crate::pts::FxHashSet<u32> {
    let mut out = crate::pts::FxHashSet::default();
    if !param_entry_on()
        || params
            .iter()
            .any(|p| p.arguments_object.as_ref().is_some_and(|a| !a.strict))
    {
        return out;
    }
    let plain: crate::pts::FxHashSet<u32> = params
        .iter()
        .filter(|p| p.default.is_none() && !p.is_rest && p.arguments_object.is_none())
        .map(|p| p.id)
        .collect();
    if plain.is_empty() {
        return out;
    }
    out = assigned(&plain, body);
    if !out.is_empty() {
        let ls = scope_locals(params, body);
        out.retain(|id| ls.contains(id));
    }
    if !out.is_empty() {
        // The initializers of the list run during the binding, in order
        // (ECMA-262 10.2.11 steps 24-26, 8.6.3
        // IteratorBindingInitialization): one that assigns a parameter,
        // `(a, b = (a = x))`, changes it after it was bound and before the
        // body's first statement, so what the body's first read sees is
        // not the bound value. Such a parameter has no entry version.
        let mut by_default = crate::pts::FxHashSet::default();
        for p in params {
            if let Some(d) = &p.default {
                perry_hir::tdz_check::for_each_expr_in(d, &mut |e| {
                    if let Expr::LocalSet(l, _) | Expr::Update { id: l, .. } = e {
                        by_default.insert(*l);
                    }
                });
            }
        }
        out.retain(|id| !by_default.contains(id));
    }
    out
}

/// Rule R-REST-OWN: the rest and `arguments` locals of a body that an
/// assignment in it, or in a function nested in it, gives another value.
pub(crate) fn rebound_lists(
    params: &[perry_hir::Param],
    body: &[Stmt],
) -> crate::pts::FxHashSet<u32> {
    let lists: crate::pts::FxHashSet<u32> = params
        .iter()
        .filter(|p| p.is_rest || p.arguments_object.is_some())
        .map(|p| p.id)
        .collect();
    if lists.is_empty() {
        return lists;
    }
    let mut written = assigned(&lists, body);
    for s in body {
        perry_hir::walker::stmt_any_expr(s, &mut |e| {
            closure_writes(e, &mut written);
            false
        });
    }
    written.retain(|id| lists.contains(id));
    written
}

/// The locals of `ids` that the text of `body` assigns, outside the
/// functions nested in it.
fn assigned(ids: &crate::pts::FxHashSet<u32>, body: &[Stmt]) -> crate::pts::FxHashSet<u32> {
    let mut out = crate::pts::FxHashSet::default();
    for s in body {
        let _ = stmt_has(s, &mut |e| {
            if let Expr::LocalSet(l, _) | Expr::Update { id: l, .. } = e {
                if ids.contains(l) {
                    out.insert(*l);
                }
            }
            false
        });
    }
    out
}

fn param_entry_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("PERRY_FACTS_PARAM_ENTRY").as_deref() != Ok("0"))
}

fn scan_stmts(
    ss: &[Stmt],
    decl: &mut crate::pts::FxHashSet<u32>,
    excl: &mut crate::pts::FxHashSet<u32>,
) {
    for s in ss {
        scan_stmt(s, decl, excl);
    }
}

fn scan_stmt(
    s: &Stmt,
    decl: &mut crate::pts::FxHashSet<u32>,
    excl: &mut crate::pts::FxHashSet<u32>,
) {
    match s {
        Stmt::Let { id, .. } => {
            decl.insert(*id);
        }
        Stmt::If {
            then_branch,
            else_branch,
            ..
        } => {
            scan_stmts(then_branch, decl, excl);
            if let Some(e) = else_branch {
                scan_stmts(e, decl, excl);
            }
        }
        Stmt::While { body, .. } | Stmt::DoWhile { body, .. } => scan_stmts(body, decl, excl),
        Stmt::For { init, body, .. } => {
            if let Some(i) = init {
                scan_stmt(i, decl, excl);
            }
            scan_stmts(body, decl, excl);
        }
        Stmt::Labeled { body, .. } => scan_stmt(body, decl, excl),
        Stmt::Try {
            body,
            catch,
            finally,
            ..
        } => {
            scan_stmts(body, decl, excl);
            if let Some(c) = catch {
                scan_stmts(&c.body, decl, excl);
            }
            if let Some(f) = finally {
                scan_stmts(f, decl, excl);
            }
        }
        Stmt::Switch { cases, .. } => {
            for c in cases {
                scan_stmts(&c.body, decl, excl);
            }
        }
        Stmt::PreallocateBoxes(ids) | Stmt::PreallocateTdzBoxes(ids) => {
            excl.extend(ids.iter().copied());
        }
        _ => {}
    }
    perry_hir::walker::stmt_any_expr(s, &mut |e| {
        closure_writes(e, excl);
        false
    });
}

/// Every local a closure in `e` (or nested in one) may write.
fn closure_writes(e: &Expr, excl: &mut crate::pts::FxHashSet<u32>) {
    let _ = expr_has(e, &mut |x| {
        if let Expr::Closure {
            mutable_captures,
            body,
            ..
        } = x
        {
            excl.extend(mutable_captures.iter().copied());
            let mut inner = crate::pts::FxHashSet::default();
            scan_stmts(body, &mut inner, excl);
        }
        false
    });
}

/// The `const` bindings a body declares itself (`Stmt::Let` with an
/// initializer and no `mutable`), outside its nested function bodies (each
/// adds its own when walked). A const is written once, by its
/// initialization, and a read before it throws (TDZ): every read sees the
/// one value, in this body and in every closure that captures it.
fn own_consts(ss: &[Stmt], out: &mut Vec<u32>) {
    for s in ss {
        match s {
            Stmt::Let {
                id,
                mutable: false,
                init: Some(_),
                ..
            } => out.push(*id),
            Stmt::If {
                then_branch,
                else_branch,
                ..
            } => {
                own_consts(then_branch, out);
                if let Some(e) = else_branch {
                    own_consts(e, out);
                }
            }
            Stmt::While { body, .. } | Stmt::DoWhile { body, .. } => own_consts(body, out),
            Stmt::For { init, body, .. } => {
                if let Some(i) = init {
                    own_consts(std::slice::from_ref(i), out);
                }
                own_consts(body, out);
            }
            Stmt::Labeled { body, .. } => own_consts(std::slice::from_ref(body), out),
            Stmt::Try {
                body,
                catch,
                finally,
                ..
            } => {
                own_consts(body, out);
                if let Some(c) = catch {
                    own_consts(&c.body, out);
                }
                if let Some(f) = finally {
                    own_consts(f, out);
                }
            }
            Stmt::Switch { cases, .. } => {
                for c in cases {
                    own_consts(&c.body, out);
                }
            }
            _ => {}
        }
    }
}

/// What a guard may narrow in the body walked next: its own locals
/// (`scope_locals`) and the consts of the bodies around it that it
/// captures (`Gen::narrow_consts`). `exit` restores the walk's state.
pub(crate) struct Scope {
    saved: Option<(FnIdx, crate::pts::FxHashSet<u32>)>,
    saved_cells: Option<(FnIdx, crate::pts::FxHashSet<u32>)>,
    saved_mapped: Option<(FnIdx, crate::pts::FxHashSet<u32>)>,
    mi: u32,
    own: Vec<u32>,
    /// The parameters' entry versions it pushed (rule PARAM-ENTRY).
    entry: usize,
    /// The enclosing body's capped increments (R-TRIP-BOUND).
    saved_caps: super::trip_bound::TripCaps,
    /// The enclosing body's in-bounds state (`gen/in_bounds.rs`).
    in_bounds: (
        Option<super::in_bounds::BodyLocals>,
        Vec<super::in_bounds::Derived>,
    ),
    /// Rule R-ELEM-GUARD: the body's clean element reads (`Gen::elem_clean`).
    elem_clean: Vec<usize>,
}

impl<'a> Gen<'a> {
    pub(crate) fn narrow_enter_body(
        &mut self,
        mi: u32,
        f: FnIdx,
        params: &[perry_hir::Param],
        body: &[Stmt],
        captures: &[u32],
        resumable: bool,
    ) -> Scope {
        self.narrow_enter(mi, f, params, body, captures, None, resumable)
    }

    /// A module's top-level body (`init_fn`): its locals are the top-level
    /// `let`s, which the module's functions and class members name too, so
    /// a local one of them writes is not the body's own.
    pub(crate) fn narrow_enter_top(&mut self, mi: u32, f: FnIdx) -> Scope {
        let m = self.modules[mi as usize].1;
        let mut outside = crate::pts::FxHashSet::default();
        let mut note = |e: &Expr| {
            outside.extend(written_local(e));
        };
        for func in &m.functions {
            perry_hir::tdz_check::for_each_function_expr(func, &mut note);
        }
        for c in &m.classes {
            perry_hir::tdz_check::for_each_class_expr(c, &mut note);
        }
        self.narrow_enter(mi, f, &[], &m.init, &[], Some(&outside), true)
    }

    fn narrow_enter(
        &mut self,
        mi: u32,
        f: FnIdx,
        params: &[perry_hir::Param],
        body: &[Stmt],
        captures: &[u32],
        outside: Option<&crate::pts::FxHashSet<u32>>,
        resumable: bool,
    ) -> Scope {
        let mut own = Vec::new();
        let scope = (self.int_ranges || self.guard_presence).then(|| {
            let mut ls = scope_locals(params, body);
            if let Some(outside) = outside {
                ls.retain(|id| !outside.contains(id));
            }
            // `this` of a body with its own binding (not an arrow's, which
            // is its enclosing body's).
            // PERRY_WPF_NO_THIS_HOST: diagnostic switch (default off) that
            // leaves `this` out of the narrowing hosts.
            if !self.m.funcs[f as usize].lexical_this
                && std::env::var_os("PERRY_WPF_NO_THIS_HOST").is_none()
            {
                ls.insert(THIS_LOCAL);
            }
            ls.extend(
                captures
                    .iter()
                    .filter(|c| self.narrow_consts.contains(&(mi, **c)))
                    .copied(),
            );
            own_consts(body, &mut own);
            self.narrow_consts.extend(own.iter().map(|&c| (mi, c)));
            (f, ls)
        });
        let in_bounds = self.in_bounds_enter_body(f, params, body);
        // Rule R-CELL-GUARD: the cells of the body (a module's top-level
        // body has none: its bindings are the module's).
        let cells = (self.cell_guard_on && outside.is_none() && scope.is_some()).then(|| {
            let ls = &scope.as_ref().expect("scope").1;
            let mut cs: crate::pts::FxHashSet<u32> = captures.iter().copied().collect();
            let mut decl = crate::pts::FxHashSet::default();
            let mut excl = crate::pts::FxHashSet::default();
            scan_stmts(body, &mut decl, &mut excl);
            cs.extend(decl);
            cs.extend(params.iter().map(|p| p.id));
            // Rule R-SUM-GUARD: the module's top-level bindings.
            if self.sum_guard_on {
                cs.extend(self.module_bindings(mi).iter().copied());
            }
            for id in mapped_params(params) {
                cs.remove(&id);
            }
            cs.retain(|id| !ls.contains(id) && *id != THIS_LOCAL && *id != GLOBAL_LOCAL);
            (f, cs)
        });
        let saved_cells = std::mem::replace(&mut self.narrow_cells, cells);
        // Rule R-TRIP-BOUND: the body's capped increments.
        let caps = match &scope {
            Some((_, ls)) if self.int_ranges && self.trip_bound => {
                super::trip_bound::trip_caps(body, ls, resumable)
            }
            _ => Default::default(),
        };
        let saved_caps = std::mem::replace(&mut self.trip_caps, caps);
        let saved = std::mem::replace(&mut self.narrow_scope, scope);
        let mapped: crate::pts::FxHashSet<u32> = if params
            .iter()
            .any(|p| p.arguments_object.as_ref().is_some_and(|a| !a.strict))
        {
            params.iter().map(|p| p.id).collect()
        } else {
            Default::default()
        };
        let saved_mapped = std::mem::replace(&mut self.mapped_params, Some((f, mapped)));
        // Rule PARAM-ENTRY: ECMA-262 10.2.11 FunctionDeclarationInstantiation
        // binds each parameter to its argument (steps 24-26) before the
        // body's first statement runs, so a parameter is a `let p = arg;`
        // at the head of the body: until the body's first write of it on
        // the way a read sees only what the calls pass (`register_fn` gives
        // a parameter the body writes its own argument node), as after
        // `narrow_assigned`'s statement write.
        let elem_clean = self.elem_enter(mi, params, body);
        let mut entry = 0;
        for p in params {
            let Some(&a) = self.entry_args.get(&(mi, p.id)) else {
                continue;
            };
            if self
                .narrow_scope
                .as_ref()
                .is_some_and(|(sf, ls)| *sf == f && ls.contains(&p.id))
            {
                let web = self.def_web(mi, crate::r#gen::webs::Site::param(p), p.id);
                entry += self.push_version(mi, p.id, f, a, None, web);
            }
        }
        Scope {
            saved,
            saved_cells,
            saved_mapped,
            mi,
            own,
            entry,
            saved_caps,
            in_bounds,
            elem_clean,
        }
    }

    /// Rule R-SUM-GUARD: the bindings module `mi`'s top-level body declares
    /// (every `let` outside nested function bodies), cells of the module's
    /// function bodies.
    fn module_bindings(&mut self, mi: u32) -> std::rc::Rc<crate::pts::FxHashSet<u32>> {
        if let Some(s) = self.module_lets.get(&mi) {
            return s.clone();
        }
        let mut decl = crate::pts::FxHashSet::default();
        let mut excl = crate::pts::FxHashSet::default();
        scan_stmts(&self.modules[mi as usize].1.init, &mut decl, &mut excl);
        let s = std::rc::Rc::new(decl);
        self.module_lets.insert(mi, s.clone());
        s
    }

    pub(crate) fn narrow_exit_body(&mut self, s: Scope) {
        self.narrow_pop(s.entry);
        self.in_bounds_exit_body(s.in_bounds);
        for a in &s.elem_clean {
            self.elem_clean.remove(a);
        }
        for &id in &s.own {
            self.narrow_consts.remove(&(s.mi, id));
        }
        self.narrow_scope = s.saved;
        self.narrow_cells = s.saved_cells;
        self.mapped_params = s.saved_mapped;
        self.trip_caps = s.saved_caps;
    }
}

/// Rule R-ELEM-GUARD: the first narrowing id of an element (`Gen::elem_ids`
/// counts down from it), below the ids of `this` and the global object.
const ELEM_LOCAL_TOP: u32 = u32::MAX - 3;

/// Rule R-ELEM-GUARD: `e` as the read `p[c]` of a local `p` at an array
/// index literal `c` (ECMA-262 6.1.7: an integer below 2^32 - 1): `(p, c)`.
fn rest_elem(e: &Expr) -> Option<(u32, u32)> {
    let Expr::IndexGet { object, index, .. } = e else {
        return None;
    };
    match (object.as_ref(), index.as_ref()) {
        (Expr::LocalGet(p), Expr::Integer(c)) => u32::try_from(*c)
            .ok()
            .filter(|c| *c < u32::MAX)
            .map(|c| (*p, c)),
        _ => None,
    }
}

/// Rule R-ELEM-GUARD: a read of the rest array `p` that hands the array to
/// no code and writes nothing: an element read at an array index literal
/// (`rest_elem`) or its `length`. Both are own data properties of an Array
/// while the index is below the length; above it the read walks the
/// prototype chain, which holds no index key (the runtime refuses an index
/// key on a built-in prototype), so no getter runs with the array as its
/// receiver.
fn rest_plain_read(e: &Expr, p: u32) -> bool {
    match e {
        Expr::IndexGet { .. } => rest_elem(e).is_some_and(|(a, _)| a == p),
        Expr::PropertyGet {
            object, property, ..
        } => property == "length" && matches!(object.as_ref(), Expr::LocalGet(a) if *a == p),
        _ => false,
    }
}

/// How often `e` names local `p` (`perry_hir::analysis`, the HIR's own
/// list of the expressions that carry a local: reads, writes, the Array
/// operations on a local, closure bodies), and how many of those are plain
/// reads (`rest_plain_read`) outside every closure.
fn rest_names(e: &Expr, p: u32) -> (usize, usize) {
    let mut refs = Vec::new();
    perry_hir::analysis::collect_local_refs_expr(e, &mut refs, &mut Default::default());
    let named = refs.iter().filter(|r| **r == p).count();
    let mut plain = 0;
    let _ = expr_has(e, &mut |x| {
        plain += rest_plain_read(x, p) as usize;
        false
    });
    (named, plain)
}

/// Rule R-ELEM-GUARD: `e` uses the rest array `p`: it names `p` anywhere
/// but in a plain read (a call argument, a store into it, a method call
/// on it, a closure that names it, a write of the binding: every form
/// the HIR has, known or not).
fn rest_use(e: &Expr, p: u32) -> bool {
    let (named, plain) = rest_names(e, p);
    named != plain || expr_has(e, &mut |x| writes(x, p))
}

fn rest_use_stmt(s: &Stmt, p: u32) -> bool {
    let mut refs = Vec::new();
    perry_hir::analysis::collect_local_refs_stmt(s, &mut refs, &mut Default::default());
    let named = refs.iter().filter(|r| **r == p).count();
    let mut plain = 0;
    let mut written = false;
    perry_hir::walker::stmt_any_expr(s, &mut |e| {
        let _ = expr_has(e, &mut |x| {
            plain += rest_plain_read(x, p) as usize;
            written |= writes(x, p);
            false
        });
        false
    });
    named != plain || written
}

/// The element reads of `p` in `e` (`rest_elem`), by address.
fn rest_reads(e: &Expr, p: u32, out: &mut Vec<usize>) {
    let _ = expr_has(e, &mut |x| {
        if rest_elem(x).is_some_and(|(a, _)| a == p) {
            out.push(x as *const Expr as usize);
        }
        false
    });
}

/// Rule R-ELEM-GUARD: the element reads of the rest array `p` in `ss` that
/// run before any use of `p` (`rest_use`), into `clean`. `used`: a use may
/// have run. A statement without a use adds its reads while none has run.
/// One with a use is followed only through the forms whose order of
/// evaluation is the order of their parts: an expression statement, a
/// `let`, `return` and `throw`, and an `if` (its test, then one branch:
/// 14.6.2); a loop with a use in it (a later run follows the use), a `try`,
/// a `switch` and every other statement end the clean reads.
fn clean_stmts(ss: &[Stmt], p: u32, used: &mut bool, clean: &mut Vec<usize>) {
    for s in ss {
        if *used {
            return;
        }
        if !rest_use_stmt(s, p) {
            perry_hir::walker::stmt_any_expr(s, &mut |e| {
                rest_reads(e, p, clean);
                false
            });
            continue;
        }
        match s {
            Stmt::Expr(e)
            | Stmt::Throw(e)
            | Stmt::Let { init: Some(e), .. }
            | Stmt::Return(Some(e), _) => clean_expr(e, p, used, clean),
            Stmt::If {
                condition,
                then_branch,
                else_branch,
            } => {
                clean_expr(condition, p, used, clean);
                let at_test = *used;
                clean_stmts(then_branch, p, used, clean);
                let after_then = std::mem::replace(used, at_test);
                if let Some(eb) = else_branch {
                    clean_stmts(eb, p, used, clean);
                }
                *used |= after_then;
            }
            _ => *used = true,
        }
    }
}

/// `clean_stmts` for an expression with a use of `p` in it: followed only
/// through `?:` (its test, then one arm: 13.14), `&&`/`||`/`??` (left, then
/// maybe right: 13.13), `!` and an assignment to a local (its value, then
/// the write: 13.15.2). In any other expression the use ends the clean
/// reads at once (its parts are not ordered here).
fn clean_expr(e: &Expr, p: u32, used: &mut bool, clean: &mut Vec<usize>) {
    if *used {
        return;
    }
    if !rest_use(e, p) {
        rest_reads(e, p, clean);
        return;
    }
    match e {
        Expr::Conditional {
            condition,
            then_expr,
            else_expr,
            ..
        } => {
            clean_expr(condition, p, used, clean);
            let at_test = *used;
            clean_expr(then_expr, p, used, clean);
            let after_then = std::mem::replace(used, at_test);
            clean_expr(else_expr, p, used, clean);
            *used |= after_then;
        }
        Expr::Logical { left, right, .. } => {
            clean_expr(left, p, used, clean);
            let at_left = *used;
            clean_expr(right, p, used, clean);
            *used |= at_left;
        }
        Expr::Unary {
            op: perry_hir::UnaryOp::Not,
            operand,
        } => clean_expr(operand, p, used, clean),
        Expr::LocalSet(id, value) => {
            clean_expr(value, p, used, clean);
            *used |= *id == p;
        }
        _ => *used = true,
    }
}

impl<'a> Gen<'a> {
    /// Rule R-ELEM-GUARD, entering a body: the clean element reads of each
    /// rest parameter no closure of the body names (a nested function may
    /// run before its place in the text: a declaration is hoisted). What
    /// it added to `Gen::elem_clean`.
    fn elem_enter(&mut self, mi: u32, params: &[perry_hir::Param], body: &[Stmt]) -> Vec<usize> {
        let mut added = Vec::new();
        if !self.guard_presence {
            return added;
        }
        for p in params.iter().filter(|p| p.is_rest) {
            let id = p.id;
            let in_closure = |e: &Expr| {
                expr_has(e, &mut |x| {
                    matches!(x, Expr::Closure { .. }) && rest_names(x, id).0 != 0
                })
            };
            if body
                .iter()
                .any(|s| perry_hir::walker::stmt_any_expr(s, &mut |e| in_closure(e)))
            {
                continue;
            }
            self.elem_nodes.retain(|k, _| !(k.0 == mi && k.1 == id));
            if self.elem_guard_sabotage {
                // The negative control: every element read is clean.
                for s in body {
                    perry_hir::walker::stmt_any_expr(s, &mut |e| {
                        rest_reads(e, id, &mut added);
                        false
                    });
                }
                continue;
            }
            clean_stmts(body, id, &mut false, &mut added);
        }
        self.elem_clean.extend(added.iter().copied());
        added
    }

    /// Rule R-ELEM-GUARD: the element `(module, p, c)` narrowing id `id`
    /// names.
    fn elem_of(&self, id: u32) -> Option<(u32, u32, u32)> {
        if self.elem_ids.is_empty() || id > ELEM_LOCAL_TOP {
            return None;
        }
        self.elem_ids
            .iter()
            .find(|(_, v)| **v == id)
            .map(|(k, _)| *k)
    }

    fn bound_reads_elem(&self, b: &Bound) -> bool {
        if self.elem_ids.is_empty() {
            return false;
        }
        self.elem_ids.values().any(|id| b.reads(*id))
    }

    /// Rule R-ELEM-GUARD: `cond` with each clean element read `p[c]` of a
    /// rest array written as a read of the element's narrowing id, so the
    /// one rule of every guard reads it as a local's test. An element with
    /// a read in `cond` that is not clean keeps all its reads. `None`:
    /// `cond` has no such read.
    fn elem_named(&mut self, mi: u32, cond: &Expr) -> Option<Expr> {
        if self.elem_clean.is_empty() {
            return None;
        }
        let mut reads: Vec<((u32, u32), bool)> = Vec::new();
        let _ = expr_has(cond, &mut |x| {
            if let Some(k) = rest_elem(x) {
                reads.push((k, self.elem_clean.contains(&(x as *const Expr as usize))));
            }
            false
        });
        let keys: Vec<(u32, u32)> = reads
            .iter()
            .filter(|(k, _)| reads.iter().all(|(o, clean)| o != k || *clean))
            .map(|(k, _)| *k)
            .collect();
        if keys.is_empty() {
            return None;
        }
        for &(p, c) in &keys {
            let next = ELEM_LOCAL_TOP - self.elem_ids.len() as u32;
            self.elem_ids.entry((mi, p, c)).or_insert(next);
        }
        fn name(e: &mut Expr, of: &dyn Fn(&Expr) -> Option<u32>) {
            if let Some(id) = of(e) {
                *e = Expr::LocalGet(id);
                return;
            }
            perry_hir::walker::walk_expr_children_mut(e, &mut |c| name(c, of));
        }
        let mut named = cond.clone();
        let ids = &self.elem_ids;
        name(&mut named, &|e| {
            let (p, c) = rest_elem(e)?;
            keys.contains(&(p, c))
                .then(|| ids.get(&(mi, p, c)).copied())
                .flatten()
        });
        Some(named)
    }

    /// Rule R-ELEM-GUARD: the value of the read `e` (node `n`): where `e`
    /// is a clean element read of a rest array and a guard of that element
    /// is live, the guard's node.
    pub(crate) fn elem_read(&mut self, fx: &Fx, e: &Expr, n: NodeId) -> NodeId {
        if self.elem_clean.is_empty() || !self.elem_clean.contains(&(e as *const Expr as usize)) {
            return n;
        }
        let Some((p, c)) = rest_elem(e) else {
            return n;
        };
        let key = (fx.module, p, c);
        self.elem_nodes.insert(key, n);
        match self.elem_ids.get(&key).copied() {
            Some(id) => self.narrowed_read(fx.module, id, None).unwrap_or(n),
            None => n,
        }
    }
}

/// Whether `ss` always leaves the enclosing statement list.
pub(crate) fn always_exits(ss: &[Stmt]) -> bool {
    matches!(
        ss.last(),
        Some(
            Stmt::Return(_, _)
                | Stmt::Throw(_)
                | Stmt::Break
                | Stmt::Continue
                | Stmt::LabeledBreak(_)
                | Stmt::LabeledContinue(_)
        )
    )
}

/// Whether every jump out of `ss` lands where an unlabeled jump at the
/// statement around `ss` lands, or leaves the function: no labeled `break`
/// or `continue` (where it lands is not followed). A `break` inside a loop
/// or `switch` of `ss`, and a `continue` inside a loop of it, stay in `ss`.
/// Nested function bodies are expressions: not walked.
pub(crate) fn jumps_leave(ss: &[Stmt]) -> bool {
    ss.iter().all(|s| match s {
        Stmt::LabeledBreak(_) | Stmt::LabeledContinue(_) => false,
        Stmt::If {
            then_branch,
            else_branch,
            ..
        } => jumps_leave(then_branch) && else_branch.as_deref().is_none_or(jumps_leave),
        Stmt::While { body, .. } | Stmt::DoWhile { body, .. } | Stmt::For { body, .. } => {
            jumps_leave(body)
        }
        Stmt::Switch { cases, .. } => cases.iter().all(|c| jumps_leave(&c.body)),
        Stmt::Try {
            body,
            catch,
            finally,
            ..
        } => {
            jumps_leave(body)
                && catch.as_ref().is_none_or(|c| jumps_leave(&c.body))
                && finally.as_deref().is_none_or(jumps_leave)
        }
        Stmt::Labeled { body, .. } => jumps_leave(std::slice::from_ref(body)),
        _ => true,
    })
}

/// Whether running `ss` may reach its end: a function body that does
/// returns `undefined` there. Conservative: a `return` or `throw` on every
/// path (through `if`/`else`, `try`, a `switch` with a `default` and an
/// infinite loop, none of them broken out of) ends it abruptly; anything
/// else may complete.
pub(crate) fn may_complete(ss: &[Stmt]) -> bool {
    !ss.iter().any(|s| match s {
        Stmt::Switch { cases, .. } => {
            cases.iter().any(|c| c.test.is_none())
                && !cases.iter().any(|c| breaks_out(&c.body))
                && cases.last().is_some_and(|c| !may_complete(&c.body))
        }
        Stmt::While {
            condition: Expr::Bool(true),
            body,
        }
        | Stmt::DoWhile {
            condition: Expr::Bool(true),
            body,
        }
        | Stmt::For {
            condition: None,
            body,
            ..
        } => !breaks_out(body),
        Stmt::Return(_, _) | Stmt::Throw(_) => true,
        Stmt::If {
            then_branch,
            else_branch: Some(else_branch),
            ..
        } => !may_complete(then_branch) && !may_complete(else_branch),
        Stmt::Try {
            body,
            catch,
            finally,
            ..
        } => {
            finally.as_deref().is_some_and(|f| !may_complete(f))
                || (!may_complete(body) && catch.as_ref().is_none_or(|c| !may_complete(&c.body)))
        }
        _ => false,
    })
}

/// Rule R-SWITCH-TOTAL: the `switch` a body `ss` that may complete
/// normally (`may_complete`) completes only by leaving unmatched: its last
/// statement, so nothing runs after it, and
/// (i) without a `default` clause;
/// (ii) every case test a String, Boolean, `null` or `undefined` literal
///      (a Number test is `===` over Numbers, not this rule's test);
/// (iii) no clause leaves it but by `return` or `throw`: none breaks out
///      (`breaks_out`: its own `break`, any labeled `break`) or continues
///      an outer statement, none holds a `finally` that may complete
///      normally (a `return` under it is then decided by that block), and
///      the last clause cannot complete normally, so every clause entered
///      falls through to one that returns or throws (ECMA-262 14.12.2).
/// Then the body completes normally exactly when no clause is selected.
pub(crate) fn completes_only_past_switch(ss: &[Stmt]) -> Option<&Stmt> {
    // A `continue` that leaves `ss` (any labeled one counts), or a
    // `finally` in it that may complete normally.
    fn leaves(ss: &[Stmt], in_loop: bool) -> bool {
        ss.iter().any(|s| match s {
            Stmt::Continue => !in_loop,
            Stmt::LabeledContinue(_) => true,
            Stmt::If {
                then_branch,
                else_branch,
                ..
            } => {
                leaves(then_branch, in_loop)
                    || else_branch.as_deref().is_some_and(|e| leaves(e, in_loop))
            }
            Stmt::While { body, .. } | Stmt::DoWhile { body, .. } | Stmt::For { body, .. } => {
                leaves(body, true)
            }
            Stmt::Switch { cases, .. } => cases.iter().any(|c| leaves(&c.body, in_loop)),
            Stmt::Try {
                body,
                catch,
                finally,
                ..
            } => {
                finally
                    .as_deref()
                    .is_some_and(|f| may_complete(f) || leaves(f, in_loop))
                    || leaves(body, in_loop)
                    || catch.as_ref().is_some_and(|c| leaves(&c.body, in_loop))
            }
            Stmt::Labeled { body, .. } => leaves(std::slice::from_ref(body), in_loop),
            _ => false,
        })
    }
    let w = ss.last()?;
    let Stmt::Switch { cases, .. } = w else {
        return None;
    };
    let literal = |c: &perry_hir::SwitchCase| {
        matches!(
            c.test,
            Some(Expr::Undefined | Expr::Null | Expr::Bool(_) | Expr::String(_))
        )
    };
    (cases.iter().all(literal)
        && !cases
            .iter()
            .any(|c| breaks_out(&c.body) || leaves(&c.body, false))
        && cases.last().is_some_and(|c| !may_complete(&c.body))
        && may_complete(ss))
    .then_some(w)
}

/// Whether `ss` may leave the loop or `switch` it is the body of by a
/// `break` (any labeled `break` counts, wherever it is).
pub(crate) fn breaks_out(ss: &[Stmt]) -> bool {
    fn labeled(ss: &[Stmt]) -> bool {
        ss.iter().any(|s| match s {
            Stmt::LabeledBreak(_) => true,
            Stmt::If {
                then_branch,
                else_branch,
                ..
            } => labeled(then_branch) || else_branch.as_deref().is_some_and(labeled),
            Stmt::While { body, .. } | Stmt::DoWhile { body, .. } | Stmt::For { body, .. } => {
                labeled(body)
            }
            Stmt::Switch { cases, .. } => cases.iter().any(|c| labeled(&c.body)),
            Stmt::Try {
                body,
                catch,
                finally,
                ..
            } => {
                labeled(body)
                    || catch.as_ref().is_some_and(|c| labeled(&c.body))
                    || finally.as_deref().is_some_and(labeled)
            }
            Stmt::Labeled { body, .. } => labeled(std::slice::from_ref(body)),
            _ => false,
        })
    }
    ss.iter().any(|s| match s {
        Stmt::Break | Stmt::LabeledBreak(_) => true,
        Stmt::If {
            then_branch,
            else_branch,
            ..
        } => breaks_out(then_branch) || else_branch.as_deref().is_some_and(breaks_out),
        Stmt::Try {
            body,
            catch,
            finally,
            ..
        } => {
            breaks_out(body)
                || catch.as_ref().is_some_and(|c| breaks_out(&c.body))
                || finally.as_deref().is_some_and(breaks_out)
        }
        Stmt::Labeled { body, .. } => breaks_out(std::slice::from_ref(body)),
        // An inner loop's or switch's own `break` stays inside it.
        Stmt::While { body, .. } | Stmt::DoWhile { body, .. } | Stmt::For { body, .. } => {
            labeled(body)
        }
        Stmt::Switch { cases, .. } => cases.iter().any(|c| labeled(&c.body)),
        _ => false,
    })
}

/// A clip's bound: a literal, a local, a local's `length`, or a pure
/// integer expression of those.
#[derive(Clone, Debug)]
pub(crate) enum Bound {
    Lit(f64),
    Local(u32),
    Length(u32),
    /// A one-unit String literal (its code; `""` is -1): the clip is of
    /// the local's Strings (`RangeOp::SClip`).
    Char(i64),
    /// `op` over bounds (`Math.min(7, file + 1)`): its node is the rules'
    /// result, so an operand that may be anything but a Number makes it ⊤
    /// (no clip).
    Op(crate::model::RangeOp, std::rc::Rc<(Bound, Option<Bound>)>),
    /// Rule R-OFFSET-CLIP: the bound of local `x` in `x + e OP y` (`sub`
    /// false) or `x - e OP y` (`sub` true): `y - e` (`y + e`). Exact only
    /// while the sum `x ± e` is exact, so its node is the bound gated by
    /// the sum's interval (`RangeOp::Gate`): ⊤ (no clip) once the sum may
    /// leave ±2^53, where `x ± e` may round.
    Offset {
        x: u32,
        sub: bool,
        ey: std::rc::Rc<(Bound, Bound)>,
    },
    /// Rule R-DIFF-CLIP: the bound of local `x` in `d - x OP y`: `d - y`
    /// (the comparison mirrored), `dy` = `(d, y)`, `d` a literal or a
    /// local. Its node is ⊤ (no clip) unless `d` holds only integers
    /// inside ±2^53 and `y` only integers strictly inside (`bound_node`).
    /// `whole_d`: `d` is read off the local's own node (every value it
    /// ever holds), never off a narrowed one (`narrow_guard_skip`).
    Diff {
        x: u32,
        whole_d: bool,
        dy: std::rc::Rc<(Bound, Bound)>,
    },
}

/// The web of each split local read in a test (`Gen::webs_read_in`).
type BoundWebs = crate::pts::FxHashMap<u32, Option<u32>>;

/// The negative controls of rule R-DIFF-CLIP
/// (`PERRY_FACTS_SABOTAGE=diffclip-<kind>`), one per condition.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum DiffSab {
    #[default]
    Off,
    /// `diffclip-gate`: the bound is not gated by `d` and `y`.
    Gate,
    /// `diffclip-mirror`: the subtrahend takes the comparison unmirrored.
    Mirror,
    /// `diffclip-run`: the difference alias is taken across statements
    /// that are no part of the guard run (a write of `x` or `v` between).
    Run,
    /// `diffclip-v`: the difference local need not be a scope local.
    V,
}

impl DiffSab {
    pub fn of(spec: Option<&str>) -> DiffSab {
        match spec {
            Some("diffclip-gate") => DiffSab::Gate,
            Some("diffclip-mirror") => DiffSab::Mirror,
            Some("diffclip-run") => DiffSab::Run,
            Some("diffclip-v") => DiffSab::V,
            _ => DiffSab::Off,
        }
    }
}

/// Rule R-DIFF-CLIP is on unless `PERRY_FACTS_DIFF_CLIP=0`.
pub(crate) fn diff_clip_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("PERRY_FACTS_DIFF_CLIP").as_deref() != Ok("0"))
}

/// The clip kind of the mirrored comparison (`<` and `>`, `<=` and `>=`).
fn mirror_kind(kind: u8) -> u8 {
    use crate::model::range::{CLIP_GE, CLIP_GT, CLIP_LE, CLIP_LT};
    match kind {
        CLIP_LT => CLIP_GT,
        CLIP_LE => CLIP_GE,
        CLIP_GT => CLIP_LT,
        CLIP_GE => CLIP_LE,
        k => k,
    }
}

impl Bound {
    /// Whether the bound reads local `id`.
    fn reads(&self, id: u32) -> bool {
        match self {
            Bound::Local(l) | Bound::Length(l) => *l == id,
            Bound::Lit(_) | Bound::Char(_) => false,
            Bound::Op(_, ab) => ab.0.reads(id) || ab.1.as_ref().is_some_and(|b| b.reads(id)),
            Bound::Offset { x, ey, .. } => *x == id || ey.0.reads(id) || ey.1.reads(id),
            Bound::Diff { x, dy, .. } => *x == id || dy.0.reads(id) || dy.1.reads(id),
        }
    }
}

/// A predicate function: one `return <expr>` over its plain parameters.
pub(crate) type Predicate<'e> = (&'e [perry_hir::Param], &'e Expr);

/// How `implied_w` reads a condition: the switches and negative controls
/// of its rules.
#[derive(Clone, Copy)]
pub(crate) struct Ctl {
    /// Rule ARG-WRITE on (off: `PERRY_FACTS_SABOTAGE=assertw`).
    arg_writes: bool,
    /// `PERRY_FACTS_SABOTAGE=andjoin`: rule AND-JOIN takes the right
    /// operand's side alone.
    join_sabotage: bool,
    /// `PERRY_FACTS_SABOTAGE=g1true`: a failed `x.f === true` read as a
    /// falsy `x.f`.
    g1_falsy: bool,
}

impl Ctl {
    fn plain() -> Ctl {
        Ctl {
            arg_writes: true,
            join_sabotage: false,
            g1_falsy: false,
        }
    }
}

/// Rule AND-JOIN: what `a && b` false (`a || b` true) implies of each local
/// both operands speak of. `l`: what `a` false (true) implies; `r`: what `b`
/// false (true) implies. The condition has that outcome only when one of
/// the two operands has it (ECMA-262 13.13), so a local holds a value that
/// passes every filter of `l` or every filter of `r`: `Presence::Either`.
/// A local only one side speaks of is told nothing (the other side leaves
/// it every value), and a clip is not joined.
fn join_sides(l: Vec<Implied>, r: Vec<Implied>, out: &mut Vec<Implied>) {
    let of = |v: &[Implied], id: u32| -> Vec<Presence> {
        v.iter()
            .filter_map(|f| match f {
                Implied::Present(i, p) if *i == id => Some(p.clone()),
                _ => None,
            })
            .collect()
    };
    let mut done: Vec<u32> = Vec::new();
    for f in &l {
        let Implied::Present(id, _) = f else {
            continue;
        };
        if done.contains(id) || matches!(*id, THIS_LOCAL | GLOBAL_LOCAL) {
            continue;
        }
        done.push(*id);
        let (a, b) = (of(&l, *id), of(&r, *id));
        if !b.is_empty() {
            out.push(Implied::Present(
                *id,
                Presence::Either(std::rc::Rc::new((a, b))),
            ));
        }
    }
}

/// What a guard's outcome implies of one local.
#[derive(Clone, Debug)]
pub(crate) enum Implied {
    /// `(local, clip kind, bound)`: an ordered comparison of the local.
    Clip(u32, u8, Bound),
    /// The local holds no value the presence excludes: a truthy test of
    /// it, or a failed (passed) comparison of it with `null`/`undefined`.
    Present(u32, Presence),
}

/// The values a guard proves a local is not.
#[derive(Clone, Debug)]
pub(crate) enum Presence {
    /// Neither `null` nor `undefined` (`Cons::NotNullish`): a truthy value,
    /// or one that is not `== null`.
    NotNullish,
    /// Not `undefined` (`Cons::NotUndefined`): one that is not
    /// `=== undefined`.
    NotUndefined,
    /// Not `null` (`Cons::NotNull`, rule T1): one that is not `=== null`.
    NotNull,
    /// Rule T6 (`Cons::TypeIs`): only the primitives of the mask, the one
    /// type whose `typeof` the guard compared with.
    TypeIs(u16),
    /// Rule TYPEOF-OBJECT (`Cons::TypeofObject`, `Cons::TypeIs`): the
    /// objects without [[Call]] ("object") or with it ("function", rule
    /// TYPEOF-CALL), and of the primitives only those of the mask: `null`
    /// for `typeof x === "object"`, none for "function".
    ObjectOr(u16),
    /// `local.key` decided by a test of the read (`Cons::FieldTruthy`):
    /// rule G2 `guard::TRUTHY` (truthy), rule G1 `guard::IS_FALSE`/
    /// `NOT_FALSE`/`IS_TRUE`/`NOT_TRUE` (`=== false`/`true` decided). Neither
    /// `null`/`undefined` (the read would throw) nor an object whose read
    /// of `key` cannot pass the test.
    FieldTruthy(String, u8),
    /// `local instanceof ArrayBuffer` (`true`: `SharedArrayBuffer`) failed,
    /// the bare global name (`Cons::NotBuffer`): no built-in buffer object
    /// of that kind, while the global holds the intrinsic constructor.
    NotBuffer(bool),
    /// Rule T7: `local !== Object.prototype` true, the bare global name
    /// (`Cons::NotObjectProto`): not `%Object.prototype%`, while the global
    /// holds the intrinsic constructor.
    NotObjectProto,
    /// Rule NOT-ERROR: `local instanceof Error` failed, the bare global
    /// name (`Cons::NotInstance`): no value whose prototype chain surely
    /// reaches `%Error.prototype%`, while the global holds the intrinsic
    /// constructor. Rule NOT-INSTANCE: the same for `Array` and `Date`
    /// (`ns`).
    NotInstance(&'static crate::model::BuiltinNs),
    /// Rule R-IDX-MEMBER (`Cons::MemberOf`): `A.indexOf(local)` found an
    /// index, or `A.includes(local)` (`true`) was true: one of the values
    /// an index read of the binding `A` gives.
    Member(std::rc::Rc<Expr>, bool),
    /// Rule RP2: `arrayRecordNeedsIterator(local)` true (`Cons::RecordEntry`):
    /// no Array the runtime takes the array arm for.
    RecordProtocol,
    /// Rule RP2-false: `arrayRecordNeedsIterator(local)` false
    /// (`Cons::ArrayRecordEntry`): only a value the runtime may take the
    /// array arm for.
    ArrayRecord,
    /// A falsy local (ECMA-262 7.1.2 ToBoolean): only the primitives that
    /// have a falsy value, no object (`Cons::TypeIs` of `guard::FALSY`'s
    /// kinds). It is one side of a join (`Either`); alone it narrows
    /// nothing (`Gen::narrow_facts_apply`).
    Falsy,
    /// Rule AND-JOIN (`join_sides`): a value that passes every filter of
    /// the first list or every filter of the second.
    Either(std::rc::Rc<(Vec<Presence>, Vec<Presence>)>),
}

/// `PERRY_FACTS_IDX_MEMBER=0`: rule R-IDX-MEMBER off.
fn idx_member_on() -> bool {
    crate::provenance::env("PERRY_FACTS_IDX_MEMBER").as_deref() != Some("0")
}

/// The search call `e` is: `A.indexOf(x[, from])` (`includes` when asked),
/// folded by the HIR or a plain method call: `(A, x, from)`.
fn search_call(e: &Expr, includes: bool) -> Option<(&Expr, &Expr, Option<&Expr>)> {
    let name = match includes {
        true => "includes",
        false => "indexOf",
    };
    match e {
        Expr::ArrayIndexOf {
            array,
            value,
            from_index,
        } if !includes => Some((array, value, from_index.as_deref())),
        Expr::ArrayIncludes {
            array,
            value,
            from_index,
        } if includes => Some((array, value, from_index.as_deref())),
        Expr::Call { callee, args, .. } if matches!(args.len(), 1 | 2) => match callee.as_ref() {
            Expr::PropertyGet {
                object, property, ..
            } if property == name => Some((object, &args[0], args.get(1))),
            _ => None,
        },
        _ => None,
    }
}

/// Rule R-IDX-MEMBER: `c` decided `positive` says the search found the
/// value: `(A, x, from, includes)`. `indexOf` returns an integral Number
/// >= -1 (ECMA-262 23.1.3.17 steps 4, 10.b, 11), so the index is found
/// exactly where `!== -1` / `!= -1` / `> -1` / `>= 0` is true, `=== -1` /
/// `== -1` / `<= -1` / `< 0` is false, and `~i` is truthy (13.5.6: `~-1` is
/// 0, no other index gives 0); `includes` returns the Boolean itself.
fn member_test(c: &Expr, positive: bool) -> Option<(&Expr, &Expr, Option<&Expr>, bool)> {
    use perry_hir::UnaryOp;
    fn num(e: &Expr) -> Option<f64> {
        match e {
            Expr::Integer(v) => Some(*v as f64),
            Expr::Number(v) => Some(*v),
            Expr::Unary {
                op: UnaryOp::Neg,
                operand,
            } => num(operand).map(|v| -v),
            _ => None,
        }
    }
    match c {
        Expr::Unary {
            op: UnaryOp::BitNot,
            operand,
        } if positive => search_call(operand, false).map(|(a, v, f)| (a, v, f, false)),
        Expr::Compare {
            op, left, right, ..
        } => {
            let (call, lit, op) = match (search_call(left, false), num(right)) {
                (Some(s), Some(v)) => (s, v, *op),
                _ => match (search_call(right, false), num(left)) {
                    (Some(s), Some(v)) => (
                        s,
                        v,
                        match op {
                            CompareOp::Lt => CompareOp::Gt,
                            CompareOp::Gt => CompareOp::Lt,
                            CompareOp::Le => CompareOp::Ge,
                            CompareOp::Ge => CompareOp::Le,
                            o => *o,
                        },
                    ),
                    _ => return None,
                },
            };
            let found = match (op, positive) {
                (CompareOp::Ne | CompareOp::LooseNe, true)
                | (CompareOp::Eq | CompareOp::LooseEq, false)
                | (CompareOp::Gt, true)
                | (CompareOp::Le, false) => lit == -1.0,
                (CompareOp::Ge, true) | (CompareOp::Lt, false) => lit == 0.0,
                _ => false,
            };
            found.then_some((call.0, call.1, call.2, false))
        }
        _ if positive => search_call(c, true).map(|(a, v, f)| (a, v, f, true)),
        _ => None,
    }
}

/// What `arrayRecordNeedsIterator(t)` decided `needs` tells of `t`: rule
/// RP2 (true) or RP2-false (false).
fn record_presence(needs: bool) -> Presence {
    match needs {
        true => Presence::RecordProtocol,
        false => Presence::ArrayRecord,
    }
}

/// The source of a record's mode local: `arrayRecordNeedsIterator(s = s)`
/// (`perry-hir` `IteratorRecord::new`; a counted consumer adds a second,
/// Boolean argument), the private source local `s`.
pub(crate) fn needs_iterator_source(e: &Expr) -> Option<u32> {
    let Expr::NativeMethodCall {
        module,
        method,
        object: None,
        args,
        ..
    } = e
    else {
        return None;
    };
    if module != "__perry_runtime" || method != "arrayRecordNeedsIterator" {
        return None;
    }
    match args.first()? {
        Expr::LocalSet(s, v) if matches!(v.as_ref(), Expr::LocalGet(x) if x == s) => Some(*s),
        _ => None,
    }
}

/// A test of a record's mode local `u`: `u == b`, `u != b` or a bare `u`,
/// and the `arrayRecordNeedsIterator` answer it decides when it is
/// `positive`ly true (false).
fn needs_local_test(c: &Expr, positive: bool) -> Option<(u32, bool)> {
    match c {
        Expr::LocalGet(u) => Some((*u, positive)),
        Expr::Compare {
            op: op @ (CompareOp::Eq | CompareOp::Ne),
            left,
            right,
            ..
        } => match (left.as_ref(), right.as_ref()) {
            (Expr::LocalGet(u), Expr::Bool(b)) => {
                Some((*u, *b == ((*op == CompareOp::Eq) == positive)))
            }
            _ => None,
        },
        _ => None,
    }
}

/// The source local of `arrayRecordNeedsIterator(t)`: the test of a guarded
/// for-of (`perry-hir` `lower/for_of_guard.rs` `source_for_of`), whose
/// IteratorRecord arm runs only when it is true.
fn needs_iterator_of(e: &Expr) -> Option<&Expr> {
    match e {
        Expr::NativeMethodCall {
            module,
            method,
            object: None,
            args,
            ..
        } if module == "__perry_runtime"
            && method == "arrayRecordNeedsIterator"
            && args.len() == 1 =>
        {
            args.first()
        }
        _ => None,
    }
}

/// What condition `c` implies when it is `positive`ly true (false): a clip
/// for each ordered comparison of a local, and a presence for each truthy
/// test of a local or nullish comparison it decides. Both go through `&&`
/// (true), `||` (false), `!` and predicates alike, the one rule of every
/// guard (module docs, "Guards"). `pred` resolves a called function to its
/// predicate body (`subst` maps its parameters to the caller's locals and
/// literals).
fn implied<'p>(
    c: &Expr,
    positive: bool,
    subst: &dyn Fn(u32) -> Option<Bound>,
    pred: &dyn Fn(u32) -> Option<Predicate<'p>>,
    depth: u8,
    out: &mut Vec<Implied>,
) {
    implied_w(c, positive, subst, pred, depth, Ctl::plain(), out)
}

/// `implied`; `arg_writes` off is the negative control of rule ARG-WRITE
/// (`Gen::arg_write_sabotage`): a predicate call's facts are kept past the
/// writes of its argument list.
fn implied_w<'p>(
    c: &Expr,
    positive: bool,
    subst: &dyn Fn(u32) -> Option<Bound>,
    pred: &dyn Fn(u32) -> Option<Predicate<'p>>,
    depth: u8,
    ctl: Ctl,
    out: &mut Vec<Implied>,
) {
    use crate::model::range::{CLIP_GE, CLIP_GT, CLIP_LE, CLIP_LT};
    use perry_hir::{LogicalOp, UnaryOp};
    match c {
        // Rule R-IDX-MEMBER: the test says `A.indexOf(x)` found an index
        // (`A.includes(x)` is true), `A` a binding read and `x` a local
        // the `fromIndex` argument does not write, nor the array binding (the
        // filter reads `A` after the test ran).
        _ if depth == 0 && member_test(c, positive).is_some() => {
            let Some((array, value, from, includes)) = member_test(c, positive) else {
                return;
            };
            let Expr::LocalGet(id) = value else {
                return;
            };
            let Expr::LocalGet(arr) = array else {
                return;
            };
            if !from.is_some_and(|f| expr_has(f, &mut |e| writes(e, *id) || writes(e, *arr))) {
                out.push(Implied::Present(
                    *id,
                    Presence::Member(std::rc::Rc::new(array.clone()), includes),
                ));
            }
        }
        Expr::Logical {
            op: LogicalOp::And,
            left,
            right,
            ..
        } if positive => {
            let mut l = Vec::new();
            implied_w(left, true, subst, pred, depth, ctl, &mut l);
            out.extend(l.into_iter().filter(|f| holds_past(f, right)));
            implied_w(right, true, subst, pred, depth, ctl, out);
        }
        Expr::Logical {
            op: LogicalOp::Or,
            left,
            right,
            ..
        } if !positive => {
            let mut l = Vec::new();
            implied_w(left, false, subst, pred, depth, ctl, &mut l);
            out.extend(l.into_iter().filter(|f| holds_past(f, right)));
            implied_w(right, false, subst, pred, depth, ctl, out);
        }
        // Rule AND-JOIN: `a && b` false, `a || b` true (the arms above take
        // the other outcomes): one operand had that outcome (13.13). The
        // left one's facts are of the values the test saw when the right
        // one did not run; the right one's are of the values it saw.
        Expr::Logical {
            op: LogicalOp::And | LogicalOp::Or,
            left,
            right,
            ..
        } => {
            let (mut l, mut r) = (Vec::new(), Vec::new());
            implied_w(left, positive, subst, pred, depth, ctl, &mut l);
            implied_w(right, positive, subst, pred, depth, ctl, &mut r);
            match ctl.join_sabotage {
                // The negative control: the right operand's side alone.
                true => out.extend(r),
                false => join_sides(l, r, out),
            }
        }
        Expr::Unary {
            op: UnaryOp::Not,
            operand,
        } => implied_w(operand, !positive, subst, pred, depth, ctl, out),
        // A falsy local: one side of rule AND-JOIN.
        Expr::LocalGet(_) if !positive => {
            if let Some(Bound::Local(id)) = bound_of(c, subst) {
                out.push(Implied::Present(id, Presence::Falsy));
            }
        }
        // A predicate's result is its body's: what the body implies of its
        // parameters, it implies of the arguments that are locals.
        Expr::Call { callee, args, .. } | Expr::RegionCall { callee, args, .. } if depth < 2 => {
            let Expr::FuncRef(fid) = callee.as_ref() else {
                return;
            };
            let Some((params, body)) = pred(*fid) else {
                return;
            };
            if params.len() != args.len() {
                return;
            }
            let actual: Vec<Option<Bound>> = args.iter().map(|a| bound_of(a, subst)).collect();
            let inner = |id: u32| {
                params
                    .iter()
                    .position(|p| p.id == id)
                    .and_then(|i| actual[i].clone())
            };
            let mut found = Vec::new();
            implied_w(body, positive, &inner, pred, depth + 1, ctl, &mut found);
            // Only a fact of a parameter that the call binds to a local.
            // Rule ARG-WRITE: and of a local that still holds the value
            // the call saw.
            if ctl.arg_writes {
                found.retain(|f| holds_past_args(f, args));
            }
            out.extend(found);
        }
        // Rule RP2: `arrayRecordNeedsIterator(t)` decided true, bare or
        // compared with a Boolean constant (ECMA-262 7.2.16: only `b` is
        // `b`): what runs there never sees `t` an Array the runtime takes
        // the array arm for. Rule RP2-false: decided false, what runs there
        // sees `t` only as a value the runtime answers false for, an Array
        // object (`js_array_record_needs_iterator`).
        Expr::Compare {
            op: op @ (CompareOp::Eq | CompareOp::Ne),
            left,
            right,
            ..
        } if needs_iterator_of(left).is_some() && matches!(right.as_ref(), Expr::Bool(_)) => {
            let Expr::Bool(b) = right.as_ref() else {
                return;
            };
            let needs = *b == ((*op == CompareOp::Eq) == positive);
            if let Some(id) = needs_iterator_of(left).and_then(|t| host_of(t, subst, depth)) {
                out.push(Implied::Present(id, record_presence(needs)));
            }
        }
        Expr::NativeMethodCall { .. } if needs_iterator_of(c).is_some() => {
            if let Some(id) = needs_iterator_of(c).and_then(|t| host_of(t, subst, depth)) {
                out.push(Implied::Present(id, record_presence(positive)));
            }
        }
        // Rule G2: a truthy `local.key` (module docs, "Guards"); rule
        // G2-false: a falsy one, through the same forms negated.
        Expr::PropertyGet {
            object, property, ..
        } => {
            let test = match positive {
                true => crate::model::guard::TRUTHY,
                false => crate::model::guard::FALSY,
            };
            if let Some(id) = host_of(object, subst, depth) {
                out.push(Implied::Present(
                    id,
                    Presence::FieldTruthy(property.clone(), test),
                ));
            }
        }
        // Rule G1: `local.key === b` (`!==`) with `b` a Boolean constant,
        // decided (ECMA-262 7.2.16 IsStrictlyEqual: only `b` is `b`).
        Expr::Compare {
            op: op @ (CompareOp::Eq | CompareOp::Ne),
            left,
            right,
            ..
        } if matches!(
            (left.as_ref(), right.as_ref()),
            (Expr::Bool(_), Expr::PropertyGet { .. }) | (Expr::PropertyGet { .. }, Expr::Bool(_))
        ) =>
        {
            use crate::model::guard;
            let ((
                Expr::Bool(b),
                Expr::PropertyGet {
                    object, property, ..
                },
            )
            | (
                Expr::PropertyGet {
                    object, property, ..
                },
                Expr::Bool(b),
            )) = (left.as_ref(), right.as_ref())
            else {
                return;
            };
            // The read is `b` where `===` is true.
            let is = matches!(op, CompareOp::Eq) == positive;
            let test = match (is, *b) {
                (true, false) => guard::IS_FALSE,
                (false, false) => guard::NOT_FALSE,
                (true, true) => guard::IS_TRUE,
                (false, true) => guard::NOT_TRUE,
            };
            let test = match ctl.g1_falsy && test == guard::NOT_TRUE {
                true => guard::FALSY,
                false => test,
            };
            if let Some(id) = host_of(object, subst, depth) {
                out.push(Implied::Present(
                    id,
                    Presence::FieldTruthy(property.clone(), test),
                ));
            }
        }
        // A failed `local instanceof ArrayBuffer` (`SharedArrayBuffer`),
        // the right-hand side the global name's live binding: the runtime
        // answers the intrinsic by the buffer brand, so no built-in buffer
        // of that kind is the local. A local, a program class or any other
        // right-hand side decides nothing here.
        Expr::InstanceOf {
            expr,
            ty_expr: Some(rhs),
            ..
        } if !positive => {
            // Rule NOT-ERROR: `Error` the same way; the runtime answers a
            // native Error by its brand and any other object by its chain
            // (`Cons::NotInstance`).
            let presence = match rhs.as_ref() {
                Expr::PropertyGet {
                    object, property, ..
                } if matches!(object.as_ref(), Expr::GlobalGet(0)) => match property.as_str() {
                    "ArrayBuffer" => Some(Presence::NotBuffer(false)),
                    "SharedArrayBuffer" => Some(Presence::NotBuffer(true)),
                    "Error" => Some(Presence::NotInstance(&BuiltinNs::Error)),
                    "Array" if not_instance_on() => Some(Presence::NotInstance(&BuiltinNs::Array)),
                    "Date" if not_instance_on() => Some(Presence::NotInstance(&BuiltinNs::Date)),
                    _ => None,
                },
                _ => None,
            };
            if let (Some(presence), Some(Bound::Local(id))) = (presence, bound_of(expr, subst)) {
                out.push(Implied::Present(id, presence));
            }
        }
        // Rule T7: `local !== Object.prototype` true (`===` false; `!=`
        // true, `==` false), the right-hand side the `prototype` read of the
        // bare global `Object`: the local is not `%Object.prototype%`. The
        // intrinsic constructor's `prototype` is non-writable and
        // non-configurable (ECMA-262 20.1.2.21); an object equals an object
        // only when it is that object (7.2.15 step 1, 7.2.16 step 2). The
        // global's other values let every value through
        // (`guard::NOT_OBJECT_CTOR`).
        Expr::Compare {
            op, left, right, ..
        } if object_prototype(left) || object_prototype(right) => {
            let x = if object_prototype(right) { left } else { right };
            let holds = matches!(
                (op, positive),
                (CompareOp::Ne | CompareOp::LooseNe, true)
                    | (CompareOp::Eq | CompareOp::LooseEq, false)
            );
            if let (true, Some(Bound::Local(id))) = (holds, bound_of(x, subst)) {
                out.push(Implied::Present(id, Presence::NotObjectProto));
            }
        }
        // Rule T7: `local !== Object.prototype` true (`===` false; `!=`
        // true, `==` false), the right-hand side the `prototype` read of the
        // bare global `Object`: the local is not `%Object.prototype%`. The
        // intrinsic constructor's `prototype` is non-writable and
        // non-configurable (ECMA-262 20.1.2.21); an object equals an object
        // only when it is that object (7.2.15 step 1, 7.2.16 step 2). The
        // global's other values let every value through
        // (`guard::NOT_OBJECT_CTOR`).
        Expr::Compare {
            op, left, right, ..
        } if object_prototype(left) || object_prototype(right) => {
            let x = if object_prototype(right) { left } else { right };
            let holds = matches!(
                (op, positive),
                (CompareOp::Ne | CompareOp::LooseNe, true)
                    | (CompareOp::Eq | CompareOp::LooseEq, false)
            );
            if let (true, Some(Bound::Local(id))) = (holds, bound_of(x, subst)) {
                out.push(Implied::Present(id, Presence::NotObjectProto));
            }
        }
        // A truthy local is neither `null` nor `undefined`.
        Expr::LocalGet(_) if positive => {
            if let Some(Bound::Local(id)) = bound_of(c, subst) {
                out.push(Implied::Present(id, Presence::NotNullish));
            }
        }
        // Rule G3: `local.key === lit` true (`!==` false), `lit` a String,
        // Number, `null` or `undefined` literal: the read is of its type.
        Expr::Compare {
            op: op @ (CompareOp::Eq | CompareOp::Ne),
            left,
            right,
            ..
        } if (matches!(op, CompareOp::Eq) == positive)
            && match (left.as_ref(), right.as_ref()) {
                (Expr::PropertyGet { .. }, l) | (l, Expr::PropertyGet { .. }) => {
                    literal_type_test(l).is_some()
                }
                _ => false,
            } =>
        {
            let ((
                Expr::PropertyGet {
                    object, property, ..
                },
                l,
            )
            | (
                l,
                Expr::PropertyGet {
                    object, property, ..
                },
            )) = (left.as_ref(), right.as_ref())
            else {
                return;
            };
            if let (Some(test), Some(id)) = (literal_type_test(l), host_of(object, subst, depth)) {
                out.push(Implied::Present(
                    id,
                    Presence::FieldTruthy(property.clone(), test),
                ));
            }
        }
        // Rule T5: `typeof NAME !== "undefined"` true (`=== "undefined"`
        // false), NAME an identifier with no binding in any enclosing scope
        // or module and no host global the HIR knows (HIR lowers the operand
        // to `js_global_get_optional("NAME")`, `lower_expr/arm_unary.rs`).
        // 13.5.3 step 2: an unresolvable reference gives "undefined"; else
        // the reference is the global environment's, whose object record
        // reads `[[Get]](globalThis, NAME)` (9.1.1.4, 9.1.1.2.6), and
        // `typeof v` is "undefined" iff `v` is `undefined` (13.5.3 table;
        // the runtime has no [[IsHTMLDDA]] object). So the test narrows the
        // global object (rule T2's host form, `GLOBAL_LOCAL`): it passes
        // only if its read of NAME may give a value other than `undefined`,
        // and that read is the solver's own load of the key (the realm's
        // declarations of `%Global%` and `Object.prototype`, every store
        // into either object under NAME or an unknown key, and ⊤ once
        // unknown code holds them, `builtins::loads::tok_load`).
        // CLOSED-WORLD PREMISE (owner 2026-11-14): no dynamic code creates
        // the global.
        Expr::Compare {
            op: op @ (CompareOp::Eq | CompareOp::Ne),
            left,
            right,
            ..
        } if typeof_unbound_global(left, right).is_some() => {
            use crate::model::guard;
            let Some(name) = typeof_unbound_global(left, right) else {
                return;
            };
            let test = match matches!(op, CompareOp::Eq) == positive {
                true => guard::UNDEF,
                false => guard::NOT_UNDEF,
            };
            out.push(Implied::Present(
                GLOBAL_LOCAL,
                Presence::FieldTruthy(name.clone(), test),
            ));
        }
        // Rule G4: `typeof local.key === s` true (`!==` false), `s` a String
        // whose type has a G3 test: the read is of that type.
        Expr::Compare {
            op: op @ (CompareOp::Eq | CompareOp::Ne),
            left,
            right,
            ..
        } if (matches!(op, CompareOp::Eq) == positive)
            && typeof_member_test(left, right).is_some() =>
        {
            let Some((object, property, test)) = typeof_member_test(left, right) else {
                return;
            };
            if let Some(id) = host_of(object, subst, depth) {
                out.push(Implied::Present(
                    id,
                    Presence::FieldTruthy(property.clone(), test),
                ));
            }
        }
        // Rule T6: `typeof local === s` true (`!==` false), `s` "string",
        // "number", "boolean", "symbol" or "undefined": the local holds a value of
        // that one type (13.5.3 typeof table; 7.2.15 IsStrictlyEqual of
        // Strings), through `&&` (13.13: the right operand runs only when
        // the left is true) like every guard here. The local's binding is
        // the narrowing's (`narrowed_read`), as for rule T1.
        Expr::Compare {
            op: op @ (CompareOp::Eq | CompareOp::Ne),
            left,
            right,
            ..
        } if (matches!(op, CompareOp::Eq) == positive)
            && typeof_local_mask(left, right).is_some() =>
        {
            let Some((x, presence)) = typeof_local_mask(left, right) else {
                return;
            };
            if let Some(Bound::Local(id)) = bound_of(x, subst) {
                out.push(Implied::Present(id, presence));
            }
        }
        // Rule T2: `host.key !== null` true (`=== null` false), `!==
        // undefined`, `!= null` (`undefined`) true (`==` false): the host
        // holds only the values whose read of `key` may yield a value the
        // comparison passes (ECMA-262 7.2.16 step 1; 7.2.15 steps 2-3: `==
        // null` holds for `null` and `undefined` only, an object is never
        // loosely equal to them, no conversion runs). It narrows the host
        // (an object whose read of `key` never passes never runs the
        // guarded code), not the value a later read gives: a store, call or
        // getter between the test and a later `host.key` read changes
        // nothing here, that read takes every value of the key.
        Expr::Compare {
            op: op @ (CompareOp::Eq | CompareOp::Ne | CompareOp::LooseEq | CompareOp::LooseNe),
            left,
            right,
            ..
        } if (matches!(op, CompareOp::Ne | CompareOp::LooseNe) == positive)
            && matches!(
                (left.as_ref(), right.as_ref()),
                (Expr::PropertyGet { .. }, Expr::Null | Expr::Undefined)
                    | (Expr::Null | Expr::Undefined, Expr::PropertyGet { .. })
            ) =>
        {
            use crate::model::guard;
            let ((
                Expr::PropertyGet {
                    object, property, ..
                },
                nil,
            )
            | (
                nil,
                Expr::PropertyGet {
                    object, property, ..
                },
            )) = (left.as_ref(), right.as_ref())
            else {
                return;
            };
            let test = match (op, nil) {
                (CompareOp::LooseEq | CompareOp::LooseNe, _) => guard::NOT_NULLISH,
                (_, Expr::Null) => guard::NOT_NULL,
                _ => guard::NOT_UNDEF,
            };
            if let Some(id) = host_of(object, subst, depth) {
                out.push(Implied::Present(
                    id,
                    Presence::FieldTruthy(property.clone(), test),
                ));
            }
        }
        // `local == null` (`undefined`) false, `local != null` true: not
        // nullish. `local === undefined` false, `!==` true: not
        // `undefined`. Rule T1: `local === null` false, `!==` true: not
        // `null` (7.2.16: only `null` is strictly equal to `null`;
        // `undefined` passes). `!= null` excludes both (7.2.15 steps 2-3).
        Expr::Compare {
            op, left, right, ..
        } if matches!(left.as_ref(), Expr::Undefined | Expr::Null)
            || matches!(right.as_ref(), Expr::Undefined | Expr::Null) =>
        {
            let (x, nil) = match (left.as_ref(), right.as_ref()) {
                (n @ (Expr::Undefined | Expr::Null), x) => (x, n),
                (x, n) => (x, n),
            };
            let presence = match (op, positive) {
                (CompareOp::LooseEq, false) | (CompareOp::LooseNe, true) => {
                    Some(Presence::NotNullish)
                }
                (CompareOp::Eq, false) | (CompareOp::Ne, true)
                    if matches!(nil, Expr::Undefined) =>
                {
                    Some(Presence::NotUndefined)
                }
                (CompareOp::Eq, false) | (CompareOp::Ne, true) => Some(Presence::NotNull),
                _ => None,
            };
            if let (Some(p), Some(Bound::Local(id))) = (presence, bound_of(x, subst)) {
                out.push(Implied::Present(id, p));
            }
        }
        Expr::Compare {
            op, left, right, ..
        } => {
            // The clip of `local OP bound`, `OP` read for a true comparison.
            let k = |op: &CompareOp, positive: bool| -> Option<u8> {
                Some(match (op, positive) {
                    (CompareOp::Lt, true) | (CompareOp::Ge, false) => CLIP_LT,
                    (CompareOp::Le, true) | (CompareOp::Gt, false) => CLIP_LE,
                    (CompareOp::Gt, true) | (CompareOp::Le, false) => CLIP_GT,
                    (CompareOp::Ge, true) | (CompareOp::Lt, false) => CLIP_GE,
                    (CompareOp::Ne | CompareOp::LooseNe, true)
                    | (CompareOp::Eq | CompareOp::LooseEq, false) => crate::model::range::CLIP_NE,
                    _ => return None,
                })
            };
            let mirror = |op: &CompareOp| match op {
                CompareOp::Lt => CompareOp::Gt,
                CompareOp::Le => CompareOp::Ge,
                CompareOp::Gt => CompareOp::Lt,
                CompareOp::Ge => CompareOp::Le,
                o => o.clone(),
            };
            let (l, r) = (bound_of(left, subst), bound_of(right, subst));
            let ne_char = |kind: u8, b: &Bound| {
                kind == crate::model::range::CLIP_NE && matches!(b, Bound::Char(_))
            };
            if let (Some(Bound::Local(id)), Some(b)) = (&l, &r) {
                if !b.reads(*id) {
                    if let Some(kind) = k(op, positive).filter(|&kd| !ne_char(kd, b)) {
                        out.push(Implied::Clip(*id, kind, b.clone()));
                    }
                }
            }
            if let (Some(Bound::Local(id)), Some(b)) = (&r, &l) {
                if !b.reads(*id) {
                    if let Some(kind) = k(&mirror(op), positive).filter(|&kd| !ne_char(kd, b)) {
                        out.push(Implied::Clip(*id, kind, b.clone()));
                    }
                }
            }
            // Rule R-OFFSET-CLIP: `x + e OP y` is `x OP y - e` (`x - e OP
            // y` is `x OP y + e`) for a local `x` and bounds `e`, `y` that
            // do not read it, while `x ± e` is exact (`Bound::Offset`).
            if let (Some((id, sub, e)), Some(y)) = (offset_of(left, subst), &r) {
                if !y.reads(id) && !matches!(y, Bound::Char(_)) {
                    if let Some(kind) = k(op, positive) {
                        out.push(Implied::Clip(id, kind, offset(id, sub, e, y.clone())));
                    }
                }
            }
            if let (Some((id, sub, e)), Some(y)) = (offset_of(right, subst), &l) {
                if !y.reads(id) && !matches!(y, Bound::Char(_)) {
                    if let Some(kind) = k(&mirror(op), positive) {
                        out.push(Implied::Clip(id, kind, offset(id, sub, e, y.clone())));
                    }
                }
            }
            // Rule R-DIFF-CLIP: `d - x OP y` is `x OP' d - y`, `OP'` the
            // mirrored comparison, for a local `x`, a literal or local `d`
            // and a bound `y` that do not read it (`Bound::Diff`: no clip
            // unless `d` and `y` are integers inside ±2^53, `y` strictly).
            // ECMA-262 6.1.6.1.8 Number::subtract rounds the exact
            // difference t = D - X to nearest; rounding is monotone and
            // leaves every integer up to 2^53 in magnitude as it is, so
            // with |Y| < 2^53 the rounded t compares with Y as t does
            // (7.2.13 IsLessThan), whatever integer X is (it may be past
            // 2^53). Ordered comparisons only.
            let ordered = |kind: &u8| *kind != crate::model::range::CLIP_NE;
            if let (true, Some((d, id)), Some(y)) = (diff_clip_on(), diff_of(left, subst), &r) {
                if !y.reads(id) && !matches!(y, Bound::Char(_)) {
                    if let Some(kind) = k(&mirror(op), positive).filter(ordered) {
                        out.push(Implied::Clip(id, kind, diff(id, false, d, y.clone())));
                    }
                }
            }
            if let (true, Some((d, id)), Some(y)) = (diff_clip_on(), diff_of(right, subst), &l) {
                if !y.reads(id) && !matches!(y, Bound::Char(_)) {
                    if let Some(kind) = k(op, positive).filter(ordered) {
                        out.push(Implied::Clip(id, kind, diff(id, false, d, y.clone())));
                    }
                }
            }
        }
        _ => {}
    }
}

/// Rule R-DIFF-CLIP: `e` as `d - x` of a local `x` and a literal or
/// another local `d`: `(d, x)`.
fn diff_of(e: &Expr, subst: &dyn Fn(u32) -> Option<Bound>) -> Option<(Bound, u32)> {
    let Expr::Binary {
        op: perry_hir::BinaryOp::Sub,
        left,
        right,
        ..
    } = e
    else {
        return None;
    };
    let Some(Bound::Local(x)) = bound_of(right, subst) else {
        return None;
    };
    match bound_of(left, subst)? {
        d @ Bound::Lit(_) => Some((d, x)),
        Bound::Local(l) if l != x => Some((Bound::Local(l), x)),
        _ => None,
    }
}

/// The bound of `x` in `d - x OP y` (`diff_of`).
fn diff(x: u32, whole_d: bool, d: Bound, y: Bound) -> Bound {
    Bound::Diff {
        x,
        whole_d,
        dy: std::rc::Rc::new((d, y)),
    }
}

/// Rule R-OFFSET-CLIP: `e` as `x + d`, `d + x` or `x - d` of a local `x`
/// and a bound `d` that does not read it: `(x, subtracted, d)`.
fn offset_of(e: &Expr, subst: &dyn Fn(u32) -> Option<Bound>) -> Option<(u32, bool, Bound)> {
    use perry_hir::BinaryOp;
    let Expr::Binary {
        op, left, right, ..
    } = e
    else {
        return None;
    };
    let local = |x: &Expr| match bound_of(x, subst) {
        Some(Bound::Local(id)) => Some(id),
        _ => None,
    };
    let other = |id: u32, d: &Expr| {
        bound_of(d, subst).filter(|b| !matches!(b, Bound::Char(_)) && !b.reads(id))
    };
    match op {
        BinaryOp::Add => {
            if let Some(id) = local(left) {
                if let Some(d) = other(id, right) {
                    return Some((id, false, d));
                }
            }
            let id = local(right)?;
            Some((id, false, other(id, left)?))
        }
        BinaryOp::Sub => {
            let id = local(left)?;
            Some((id, true, other(id, right)?))
        }
        _ => None,
    }
}

/// The bound of `x` in `x ± e OP y` (`offset_of`).
fn offset(x: u32, sub: bool, e: Bound, y: Bound) -> Bound {
    Bound::Offset {
        x,
        sub,
        ey: std::rc::Rc::new((e, y)),
    }
}

/// `e` as a bound: a literal, a local (through `subst` inside a
/// predicate's body), or a local's `length`.
/// The narrowing id of `this` (`Gen::narrow_enter_body` puts it in scope
/// for a body with its own `this` binding; no local has this id).
pub(crate) const THIS_LOCAL: u32 = u32::MAX - 1;
/// The narrowing id of the global object (rule T5): a read of an unbound
/// identifier (`js_global_get_or_throw_unresolved`,
/// `js_global_get_optional`) reads off its narrowed node. The binding
/// never changes (the global object is one object for the whole run), so
/// it is in scope in every body, the module's top level included.
pub(crate) const GLOBAL_LOCAL: u32 = u32::MAX - 2;

impl<'a> Gen<'a> {
    /// Rule ASSERT-CALL: the expression statement `f(a0, .., an)` (`f` a
    /// function declaration; a spread call is `CallSpread`, not taken) narrows, for the statements after
    /// it, each argument that is a local as `if (C) throw` written here
    /// would, for every leading guard `C` of `f` (`asserts_of`): the code
    /// after the statement runs only when each `C` was false of the
    /// argument values. A local the argument list writes is not narrowed
    /// (rule ARG-WRITE). How many narrowings to pop after the block.
    pub(crate) fn narrow_asserts(&mut self, fx: &Fx, e: &Expr) -> usize {
        if !self.guard_ranges && !self.guard_presence {
            return 0;
        }
        let (Expr::Call { callee, args, .. } | Expr::RegionCall { callee, args, .. }) = e else {
            return 0;
        };
        let Expr::FuncRef(fid) = callee.as_ref() else {
            return 0;
        };
        let module: &'a perry_hir::Module = self.modules[fx.module as usize].1;
        let Some((params, guards)) = module
            .functions
            .iter()
            .find(|f| f.id == *fid)
            .and_then(asserts_of)
        else {
            return 0;
        };
        let here = |l: u32| Some(Bound::Local(l));
        let actual: Vec<Option<Bound>> = args.iter().map(|a| bound_of(a, &here)).collect();
        let inner = |id: u32| {
            params
                .iter()
                .position(|p| p.id == id)
                .and_then(|i| actual.get(i).cloned().flatten())
        };
        let pred = |fid: u32| -> Option<Predicate<'a>> {
            module
                .functions
                .iter()
                .find(|f| f.id == fid)
                .and_then(predicate_of)
        };
        let mut facts = Vec::new();
        for c in guards {
            implied(c, false, &inner, &pred, 1, &mut facts);
        }
        // Only facts of the argument locals: a guard of the global object
        // or of `this` held at the guard, and the callee's body runs on.
        facts.retain(|x| {
            let (Implied::Clip(id, ..) | Implied::Present(id, _)) = x;
            actual
                .iter()
                .any(|a| matches!(a, Some(Bound::Local(l)) if l == id))
        });
        // Rule ARG-WRITE: an argument evaluated after the local was passed
        // may have written it (or a local the bound reads); the guards
        // held of the values passed.
        if !self.arg_write_sabotage {
            facts.retain(|f| holds_past_args(f, args));
        }
        let webs = self.webs_read_in(fx.module, e);
        self.narrow_facts_apply(fx, facts, None, &webs)
    }

    /// The node of bound `b` as read here.
    /// `webs`: the web of each split local where the bound is read (rule
    /// WEB, `webs_read_in` of the test): a guard of an earlier value of a
    /// local bounds nothing a later write stored (`web_read`).
    fn bound_node(&mut self, mi: u32, b: Bound, webs: &BoundWebs) -> NodeId {
        match b {
            Bound::Op(op, ab) => {
                let (a, b2) = (*ab).clone();
                let an = self.bound_node(mi, a, webs);
                let bn = b2.map(|b2| self.bound_node(mi, b2, webs));
                let dst = self.tmp("narrow-bound");
                self.zs_carrier(dst);
                self.range_rule(op, an, bn, dst);
                self.m.add_prim(dst, prim::NUM);
                dst
            }
            // `y - e` (`y + e` as `y - (0 - e)`: every operand a Number
            // alone, `range_input`), gated by the interval of `x ± e`.
            Bound::Offset { x, sub, ey } => {
                use crate::model::RangeOp;
                let (e, y) = (*ey).clone();
                let en = self.bound_node(mi, e, webs);
                let yn = self.bound_node(mi, y, webs);
                let xn = self.bound_node(mi, Bound::Local(x), webs);
                let rule = |g: &mut Self, op: RangeOp, l: NodeId, r: NodeId| {
                    let dst = g.tmp("narrow-bound");
                    g.zs_carrier(dst);
                    g.range_rule(op, l, Some(r), dst);
                    g.m.add_prim(dst, prim::NUM);
                    dst
                };
                let (d, sum) = if sub {
                    let zero = self.num_literal(0.0);
                    let neg = rule(self, RangeOp::Sub, zero, en);
                    (neg, rule(self, RangeOp::Sub, xn, en))
                } else {
                    (en, rule(self, RangeOp::Add, xn, en))
                };
                let b = rule(self, RangeOp::Sub, yn, d);
                rule(self, RangeOp::Gate, b, sum)
            }
            // Rule R-DIFF-CLIP: `d - y`, gated twice. By `|y| + 1`: ⊤ once
            // `y` may be anything but an integer strictly inside ±2^53 (at
            // `y` = ±2^53 the rounded difference no longer compares as the
            // exact one). By `d`: ⊤ once `d` may be anything but an integer
            // inside ±2^53 (its bound is then not the exact integer).
            // `x` is not gated: it may be `BIG`. `y` is read as it is at
            // the test (a narrowed node where it has one: the test reads
            // `y` there). So is `d` in the direct form `d - x OP y`. In the
            // alias form (`let v = d - x`, tested later) a narrowing of `d`
            // found at the test speaks of the value the let read only if
            // nothing wrote `d` in between: `d` is then read narrowed only
            // when it is a scope local (the run holds no write of the
            // body's own, and no other code writes a scope local), else
            // off the local's own node (`whole_d`).
            Bound::Diff { whole_d, dy, .. } => {
                use crate::model::RangeOp;
                let (d, y) = (*dy).clone();
                let dn = match (&d, whole_d) {
                    (Bound::Local(l), true) => self.local(mi, *l),
                    _ => self.bound_node(mi, d, webs),
                };
                let yn = self.bound_node(mi, y, webs);
                let rule = |g: &mut Self, op: RangeOp, l: NodeId, r: Option<NodeId>| {
                    let dst = g.tmp("narrow-bound");
                    g.zs_carrier(dst);
                    g.range_rule(op, l, r, dst);
                    g.m.add_prim(dst, prim::NUM);
                    dst
                };
                let b = rule(self, RangeOp::Sub, dn, Some(yn));
                if self.diff_clip_sabotage == DiffSab::Gate {
                    return b;
                }
                let one = self.num_literal(1.0);
                let abs = rule(self, RangeOp::Abs, yn, None);
                let past = rule(self, RangeOp::Add, abs, Some(one));
                let gated = rule(self, RangeOp::Gate, b, Some(past));
                rule(self, RangeOp::Gate, gated, Some(dn))
            }
            Bound::Lit(v) => self.num_literal(v),
            Bound::Char(c) => {
                let s = if c < 0 {
                    String::new()
                } else {
                    String::from_utf16_lossy(&[c as u16])
                };
                self.str_literal(&s)
            }
            Bound::Local(l) => self.web_read(mi, l, webs.get(&l).copied().flatten()),
            Bound::Length(o) => {
                let on = self.web_read(mi, o, webs.get(&o).copied().flatten());
                let len = self.tmp("narrow-length");
                self.zs_carrier(len);
                let key = crate::model::Key::Named(self.m.atom("length"));
                self.m.cons(
                    on,
                    crate::model::Cons::Load {
                        key,
                        dst: len,
                        region: self.region(),
                    },
                );
                len
            }
        }
    }

    /// Narrow the locals `cond` bounds while it is `positive`ly true
    /// (false) for the code walked next (module docs, "Guards"); how many
    /// narrowings to pop after it (`narrow_pop`).
    pub(crate) fn narrow_guard(&mut self, fx: &Fx, cond: &Expr, positive: bool) -> usize {
        self.narrow_guard_skip(fx, cond, positive, None)
    }

    /// `narrow_guard` without the facts of local `skip` (a `for` counter
    /// `narrow_for` narrows).
    pub(crate) fn narrow_guard_skip(
        &mut self,
        fx: &Fx,
        cond: &Expr,
        positive: bool,
        skip: Option<u32>,
    ) -> usize {
        if !self.guard_ranges && !self.guard_presence {
            return 0;
        }
        let mut facts = Vec::new();
        let module: &'a perry_hir::Module = self.modules[fx.module as usize].1;
        let pred = |fid: u32| -> Option<Predicate<'a>> {
            module
                .functions
                .iter()
                .find(|f| f.id == fid)
                .and_then(predicate_of)
        };
        let ctl = Ctl {
            arg_writes: !self.arg_write_sabotage,
            join_sabotage: self.and_join_sabotage,
            g1_falsy: self.g1_sabotage,
        };
        // Rule R-ELEM-GUARD: the test with its guarded element reads named
        // as locals.
        let named = self.elem_named(fx.module, cond);
        implied_w(
            named.as_ref().unwrap_or(cond),
            positive,
            &|l| Some(Bound::Local(l)),
            &pred,
            0,
            ctl,
            &mut facts,
        );
        if !idx_member_on() {
            facts.retain(|f| !matches!(f, Implied::Present(_, Presence::Member(..))));
        }
        // Rule RP2 / RP2-false through the record's mode local: `use == b`
        // (or a bare `use`) decides `arrayRecordNeedsIterator(s)` of the
        // source `s` it was computed from. Both locals are the record's
        // own (`perry-hir` `IteratorRecord`): `use` is immutable and `s` is
        // written only by the payload step after the record's last test of
        // the entry, so the value tested is the value each arm reads.
        if let Some((u, needs)) = needs_local_test(cond, positive) {
            if let Some(&s) = self.needs_iter_locals.get(&(fx.module, u)) {
                facts.push(Implied::Present(s, record_presence(needs)));
            }
        }
        let sab = self.diff_clip_sabotage;
        if sab == DiffSab::Mirror {
            for f in &mut facts {
                if let Implied::Clip(_, kind, Bound::Diff { .. }) = f {
                    *kind = mirror_kind(*kind);
                }
            }
        }
        // Rule ALIAS-GUARD (`guard_aliases`): a fact of `v` holds of `x`,
        // through a chain of such lets too.
        let mut k = 0;
        let mut diff_webs: Vec<(u32, Option<u32>)> = Vec::new();
        let cap = facts.len() * (1 + self.guard_aliases.len() + self.guard_diffs.len());
        while k < facts.len().min(cap) {
            let (Implied::Clip(v, ..) | Implied::Present(v, _)) = &facts[k];
            let v = *v;
            // Rule R-DIFF-CLIP through a named difference (`guard_aliases`'
            // second list): an ordered fact `v OP b` of `let v = d - x` is
            // `x OP' d - b`. Judged here, at the test: `v` must be a scope
            // local (a closure called by a test of the run could write it
            // otherwise, and the test would read that value, not the
            // difference); `x` is checked as every clipped host is
            // (`narrow_guard_facts`: a `Diff` bound narrows no cell); `d`
            // is read narrowed only as a scope local (`bound_node`).
            if let Implied::Clip(_, kind, b) = &facts[k] {
                let (kind, b) = (*kind, b.clone());
                let scoped = |g: &Self, id: u32| {
                    g.narrow_scope
                        .as_ref()
                        .is_some_and(|(_, ls)| ls.contains(&id))
                };
                let ordered = kind != crate::model::range::CLIP_NE && !matches!(b, Bound::Char(_));
                let v_ok = sab == DiffSab::V || scoped(self, v);
                if ordered && v_ok {
                    for (a, d, x, lw) in self.guard_diffs.clone() {
                        if a != v || x == v || b.reads(x) {
                            continue;
                        }
                        let whole_d = matches!(&d, Bound::Local(l) if !scoped(self, *l));
                        let kd = match sab {
                            DiffSab::Mirror => kind,
                            _ => mirror_kind(kind),
                        };
                        facts.push(Implied::Clip(x, kd, diff(x, whole_d, d, b.clone())));
                        diff_webs.extend(lw);
                    }
                }
            }
            for &(a, x) in &self.guard_aliases {
                if a != v || x == v {
                    continue;
                }
                let f = match &facts[k] {
                    Implied::Clip(_, kind, b) => Implied::Clip(x, *kind, b.clone()),
                    Implied::Present(_, p) => Implied::Present(x, p.clone()),
                };
                facts.push(f);
            }
            k += 1;
        }
        let mut webs = self.webs_read_in(fx.module, cond);
        for (x, w) in diff_webs {
            webs.entry(x).or_insert(w);
        }
        let prev = std::mem::replace(
            &mut self.cell_guard,
            self.cell_guard_on
                .then(|| cell_test(cond, self.sum_guard_on))
                .flatten(),
        );
        let pushed = self.narrow_facts_apply(fx, facts, skip, &webs);
        self.cell_guard = prev;
        pushed
    }

    /// Push the narrowings of `facts` (`narrow_guard`, `narrow_asserts`)
    /// but those of local `skip`; how many to pop.
    fn narrow_facts_apply(
        &mut self,
        fx: &Fx,
        mut facts: Vec<Implied>,
        skip: Option<u32>,
        webs: &crate::pts::FxHashMap<u32, Option<u32>>,
    ) -> usize {
        // The body being walked (`stmts` runs outside `stmt`'s `cur_fn`).
        let f = fx.f;
        let local_scope = self.narrow_scope_covers(f);
        // Without guard ranges (`FactsConfig::no_guard_ranges`) no clip;
        // without guard presence (`FactsConfig::no_guard_presence`) no
        // presence.
        // The global object (rule T5) is a host in every body, whole-program
        // only (a unit does not see the other units' stores into it).
        let unit_mode = self.m.unit_mode;
        facts.retain(|x| match x {
            Implied::Clip(id, ..) | Implied::Present(id, _) if Some(*id) == skip => false,
            // A falsy local alone is not narrowed: it is a side of rule
            // AND-JOIN only.
            Implied::Present(_, Presence::Falsy) => false,
            // Rule R-ELEM-GUARD: an element is narrowed by presence only,
            // and is no bound of a clip (it has no local node).
            Implied::Clip(id, _, b) if self.elem_of(*id).is_some() || self.bound_reads_elem(b) => {
                false
            }
            Implied::Clip(..) => self.guard_ranges && local_scope,
            Implied::Present(GLOBAL_LOCAL, _) => self.guard_presence && !unit_mode,
            Implied::Present(..) => self.guard_presence && local_scope,
        });
        if facts.is_empty() {
            return 0;
        }
        // Its nodes belong to the body (`stmts` calls this outside `stmt`).
        let prev = std::mem::replace(&mut self.m.cur_fn, f);
        let pushed = self.narrow_guard_facts(fx, facts, webs);
        self.m.cur_fn = prev;
        pushed
    }

    fn narrow_guard_facts(
        &mut self,
        fx: &Fx,
        facts: Vec<Implied>,
        webs: &crate::pts::FxHashMap<u32, Option<u32>>,
    ) -> usize {
        let f = fx.f;
        let mi = fx.module;
        let mut pushed = 0;
        for fact in facts {
            let id = match &fact {
                Implied::Clip(id, ..) | Implied::Present(id, _) => *id,
            };
            // Rule R-CELL-GUARD: a cell of this body, narrowed by a test
            // `x OP literal` alone (`Gen::cell_guard`), or (rule
            // R-SUM-GUARD) `x ± e OP literal`.
            // Rule R-ELEM-GUARD: an element of a rest array (`elem_named`).
            let elem = self.elem_of(id);
            let cell = id != GLOBAL_LOCAL
                && elem.is_none()
                && !self
                    .narrow_scope
                    .as_ref()
                    .is_some_and(|(_, ls)| ls.contains(&id));
            fn fixed(b: &Bound) -> bool {
                match b {
                    Bound::Lit(_) | Bound::Local(_) => true,
                    Bound::Op(crate::model::RangeOp::Add | crate::model::RangeOp::Sub, ab) => {
                        fixed(&ab.0) && ab.1.as_ref().is_some_and(fixed)
                    }
                    _ => false,
                }
            }
            let cell_bound = |b: &Bound| match b {
                Bound::Lit(_) => true,
                Bound::Offset { x, ey, .. } => {
                    self.sum_guard_on
                        && *x == id
                        && matches!(ey.0, Bound::Lit(_) | Bound::Local(_))
                        && fixed(&ey.1)
                }
                _ => false,
            };
            // Rule EXIT-ARM for cells: code the completing arm ran may
            // have written the cell (`arm_cells_kept`).
            if cell
                && self
                    .exit_arm_cells
                    .as_ref()
                    .is_some_and(|kept| !kept.contains(&id))
            {
                continue;
            }
            if cell
                && !(self.cell_guard == Some(id)
                    && matches!(&fact, Implied::Clip(_, _, b) if cell_bound(b))
                    && self
                        .narrow_cells
                        .as_ref()
                        .is_some_and(|(cf, cs)| *cf == f && cs.contains(&id)))
            {
                continue;
            }
            // `this` is a host of rule G1 (`this.f === b`) only, not of
            // rule G2 (`if (this.f)`), unless `PERRY_WPF_THIS_HOST=all`.
            if id == THIS_LOCAL
                && matches!(&fact, Implied::Present(_, Presence::FieldTruthy(_, test))
                    if matches!(*test, crate::model::guard::TRUTHY | crate::model::guard::FALSY))
                && this_host_bool()
            {
                continue;
            }
            // Rule WEB: the web of the local's reads in the test.
            let web = webs.get(&id).copied().flatten();
            let src = match self.narrowed_read(mi, id, web) {
                Some(n) => n,
                // The test's own read of the element (`elem_read`).
                None if elem.is_some() => match elem.and_then(|k| self.elem_nodes.get(&k)) {
                    Some(&n) => n,
                    None => continue,
                },
                None if id == THIS_LOCAL => fx.this,
                None if id == GLOBAL_LOCAL => {
                    let t = self.m.tok(TokKind::Builtin(BuiltinNs::GlobalThis));
                    self.tok_node(t)
                }
                None => match web {
                    Some(k) => self.web_node(mi, id, k),
                    None => self.local(mi, id),
                },
            };
            let start = self.tmp("guard");
            self.zs_carrier(start);
            let mut below = None;
            let mut below_l = None;
            match fact {
                Implied::Clip(_, kind, bound) => {
                    below = below_length(kind, &bound);
                    below_l = below_local(kind, &bound);
                    let is_char = matches!(bound, Bound::Char(_));
                    let b = self.bound_node(mi, bound, webs);
                    let op = match is_char {
                        true => crate::model::RangeOp::SClip(kind),
                        false => crate::model::RangeOp::Clip(kind),
                    };
                    self.m.edge(src, start);
                    self.range_rule(op, src, Some(b), start);
                }
                Implied::Present(_, presence) => self.presence_cons(fx, src, presence, start),
            }
            let end = self.tmp("guard-end");
            self.zs_carrier(end);
            self.m.edge(start, end);
            // Rule EXIT-ARM: the arm that completed may have written the
            // local since the test: the reads see the end, which holds the
            // writes the `if` made.
            let arm_writes = self
                .exit_arm_written
                .iter()
                .find(|w| w.0 == id)
                .map(|w| w.1);
            // R-END-RELAY: `end` is a relay of `start` only while
            // `start -> end` is its one edge; a write of the completing arm
            // makes it a widening copy target again (`c -> end -> .. -> c`
            // may be a cycle through no other one).
            match arm_writes {
                Some(c) => self.m.edge(c, end),
                None => self.end_relay_of(end),
            }
            if self.m.named_lengths && elem.is_none() {
                let local = self.local(mi, id);
                self.named_reads(local, &[start, end]);
            }
            self.narrow.push(Narrow {
                mi,
                id,
                f,
                start,
                end,
                written: arm_writes.is_some(),
                in_update: false,
                stepped: false,
                jumps: self.jumps,
                tries: self.tries,
                below_length: below,
                below_local: below_l,
                assigned: false,
                head: NO_NODE,
                web,
                cell,
                dead: false,
            });
            pushed += 1;
        }
        pushed
    }

    /// The filter of `presence` from `src` into `dst`: the local's values
    /// but the ones the guard excludes. A filter of the program text, so a
    /// summary replays it.
    fn presence_cons(&mut self, fx: &Fx, src: NodeId, presence: Presence, dst: NodeId) {
        match presence {
            // The local's values but the ones the guard excludes: a
            // filter of the program text, so a summary replays it.
            Presence::NotNullish => self.m.cons(src, Cons::NotNullish { dst }),
            Presence::NotUndefined => self.m.cons(src, Cons::NotUndefined { dst }),
            Presence::NotNull => self.m.cons(src, Cons::NotNull { dst }),
            Presence::RecordProtocol => self.m.cons(
                src,
                Cons::RecordEntry {
                    dst,
                    of: RecordOf::Array,
                },
            ),
            Presence::ArrayRecord => self.m.cons(src, Cons::ArrayRecordEntry { dst }),
            Presence::TypeIs(mask) => self.m.cons(src, Cons::TypeIs { mask, dst }),
            // Rule TYPEOF-OBJECT: the objects, and the primitives of
            // the mask (`null` under "object").
            // Rule TYPEOF-CALL: of the objects, those without [[Call]]
            // ("object", `null` in the mask) or with it ("function").
            Presence::ObjectOr(mask) => {
                if typeof_call_on() {
                    let function = mask & crate::model::prim::NULL == 0;
                    self.m.cons(src, Cons::TypeofObject { function, dst });
                } else {
                    self.m.cons(src, Cons::Objects { dst });
                }
                if mask != 0 {
                    self.m.cons(src, Cons::TypeIs { mask, dst });
                }
            }
            // Rule R-IDX-MEMBER: the method the receiver finds, and
            // what a read of any index of it gives (the Get of
            // 23.1.3.17 step 10.b.i: elements, getters, the chain).
            Presence::Member(array, includes) => {
                let arr = self.expr(fx, array.as_ref());
                let name = match includes {
                    true => "includes",
                    false => "indexOf",
                };
                let region = self.region();
                let callee = self.tmp("member-callee");
                let key = Key::Named(self.m.atom(name));
                self.m.cons(
                    arr,
                    Cons::Load {
                        key,
                        dst: callee,
                        region,
                    },
                );
                let idx = self.tmp("member-index");
                self.m.add_prim(idx, prim::NUM);
                let elems = self.tmp("member-elems");
                self.m.cons(
                    arr,
                    Cons::IdxLoad {
                        idx,
                        dst: elems,
                        shape: 0,
                        enumerable: false,
                        kept: false,
                        conv: false,
                        region,
                    },
                );
                let rule = Cons::MemberOf {
                    src,
                    arr,
                    callee,
                    elems,
                    dst,
                    includes,
                };
                for n in [src, arr, callee, elems] {
                    self.m.cons(n, rule);
                }
            }
            Presence::NotBuffer(shared) => {
                self.m.cons(src, Cons::NotBuffer { shared, dst });
                // The global's value (`globalThis.ArrayBuffer`, the
                // read the right-hand side makes): any value but the
                // intrinsic constructor lets every value through.
                let name = match shared {
                    true => "SharedArrayBuffer",
                    false => "ArrayBuffer",
                };
                let global = self.expr(fx, &Expr::GlobalGet(0));
                let ctor = self.tmp("instanceof-ctor");
                let key = Key::Named(self.m.atom(name));
                self.m.cons(
                    global,
                    Cons::Load {
                        key,
                        dst: ctor,
                        region: self.region(),
                    },
                );
                let test = match shared {
                    true => crate::model::guard::NOT_SHARED_BUFFER_CTOR,
                    false => crate::model::guard::NOT_BUFFER_CTOR,
                };
                self.m.cons(
                    ctor,
                    Cons::Guard {
                        test,
                        from: src,
                        dst,
                    },
                );
            }
            Presence::NotObjectProto => {
                self.m.cons(src, Cons::NotObjectProto { dst });
                // The global's value (`globalThis.Object`, the read the
                // right-hand side makes): any value but the intrinsic
                // constructor lets every value through.
                let global = self.expr(fx, &Expr::GlobalGet(0));
                let ctor = self.tmp("object-ctor");
                let key = Key::Named(self.m.atom("Object"));
                self.m.cons(
                    global,
                    Cons::Load {
                        key,
                        dst: ctor,
                        region: self.region(),
                    },
                );
                self.m.cons(
                    ctor,
                    Cons::Guard {
                        test: crate::model::guard::NOT_OBJECT_CTOR,
                        from: src,
                        dst,
                    },
                );
            }
            Presence::NotInstance(ns) => {
                // The global's value (`globalThis.Error`, the read the
                // right-hand side makes): any value but the intrinsic
                // constructor lets every value through. `hook`: what
                // `GetMethod(Error, @@hasInstance)` may find (13.10.2
                // step 2); a program-installed one lets every value
                // through as well (`Model::not_instance_drops`).
                let global = self.expr(fx, &Expr::GlobalGet(0));
                let ctor = self.tmp("instanceof-ctor");
                let key = Key::Named(self.m.atom(&format!("{ns:?}")));
                self.m.cons(
                    global,
                    Cons::Load {
                        key,
                        dst: ctor,
                        region: self.region(),
                    },
                );
                let hook = self.tmp("instanceof-hook");
                let hk = Key::Named(self.m.atom(crate::model::WK_HAS_INSTANCE));
                self.m.cons(
                    ctor,
                    Cons::Load {
                        key: hk,
                        dst: hook,
                        region: self.region(),
                    },
                );
                self.m.cons(src, Cons::NotInstance { ns, hook, dst });
                let test = match ns {
                    BuiltinNs::Array => crate::model::guard::NOT_ARRAY_CTOR,
                    BuiltinNs::Date => crate::model::guard::NOT_DATE_CTOR,
                    _ => crate::model::guard::NOT_ERROR_CTOR,
                };
                self.m.cons(
                    ctor,
                    Cons::Guard {
                        test,
                        from: src,
                        dst,
                    },
                );
            }
            Presence::FieldTruthy(property, test) => {
                let key = Key::Named(self.m.atom(&property));
                self.m.cons(src, Cons::FieldTruthy { key, test, dst })
            }

            Presence::Falsy => {
                let mask = crate::model::guard::prims(crate::model::guard::FALSY);
                self.m.cons(src, Cons::TypeIs { mask, dst })
            }
            // Rule AND-JOIN: each side's filters in a row (a value passes
            // the side when it passes each), both sides into `dst`.
            Presence::Either(sides) => {
                for side in [&sides.0, &sides.1] {
                    let mut cur = src;
                    for (i, p) in side.iter().enumerate() {
                        let to = match i + 1 == side.len() {
                            true => dst,
                            false => {
                                let t = self.tmp("guard-side");
                                self.zs_carrier(t);
                                t
                            }
                        };
                        self.presence_cons(fx, cur, p.clone(), to);
                        cur = to;
                    }
                }
            }
        }
    }

    /// Rule G3 for clause `i` of `switch (disc)`, `disc` a property read:
    /// the clauses `j..=i` whose bodies before `i` are empty, entered only
    /// by their tests (`j` first, or clause `j - 1` leaves), all `case`
    /// literals of one type (no `default`: 14.12.4 enters it when no test
    /// is equal), narrow as `disc === test_i` true; any other clause none.
    /// Rule CASE-TYPEOF: `disc` may be `typeof local`; the clauses `j..=i`
    /// then test one same String, "string", "number", "boolean" or
    /// "undefined", and narrow as rule T6 (`typeof local === s` true), or
    /// "object" or "function" (rule TYPEOF-OBJECT).
    pub(crate) fn case_narrow(
        &mut self,
        fx: &Fx,
        disc: &Expr,
        cases: &[perry_hir::SwitchCase],
        i: usize,
        byte_offset: u32,
    ) -> usize {
        // Rule CASE-TYPEOF: `switch (typeof local)` (`case_typeof_on`).
        let by_typeof = case_typeof_on()
            && matches!(disc, Expr::TypeOf(o) if matches!(o.as_ref(), Expr::LocalGet(_)));
        if !matches!(disc, Expr::PropertyGet { .. }) && !by_typeof {
            return 0;
        }
        let mut j = i;
        while j > 0 && cases[j - 1].body.is_empty() {
            j -= 1;
        }
        if j > 0 && !case_leaves(&cases[j - 1]) {
            return 0;
        }
        // Under CASE-TYPEOF every test of the run is the same String, one of
        // the `typeof` results rule T6 (or TYPEOF-OBJECT) narrows by: the clause is entered
        // exactly when `typeof local === s` (14.12.2 CaseClauseIsSelected,
        // 7.2.15 IsStrictlyEqual of Strings, 13.5.3 typeof table).
        if by_typeof {
            let Some(Expr::String(s)) = cases[i].test.as_ref() else {
                return 0;
            };
            let same =
                |c: &perry_hir::SwitchCase| matches!(&c.test, Some(Expr::String(t)) if t == s);
            if !cases[j..=i].iter().all(same)
                || typeof_local_mask(disc, cases[i].test.as_ref().unwrap()).is_none()
            {
                return 0;
            }
        }
        let mut test = None;
        for c in &cases[j..=i] {
            let Some(k) = c.test.as_ref().and_then(literal_type_test) else {
                return 0;
            };
            if test.is_some_and(|t| t != k) {
                return 0;
            }
            test = Some(k);
        }
        let Some(lit) = cases[i].test.as_ref() else {
            return 0;
        };
        let cond = Expr::Compare {
            byte_offset,
            op: CompareOp::Eq,
            left: Box::new(disc.clone()),
            right: Box::new(lit.clone()),
        };
        self.narrow_guard(fx, &cond, true)
    }

    /// After statement `s` of a statement list is walked: when `s` is a
    /// direct write of a local of the body being walked that no other code
    /// can write (`scope_locals`), `x = e;` or `let x = e;`, the statements
    /// after it in the same list are reached only by falling through `s`
    /// (ECMA-262 14.2.2 StatementList evaluation: a jump lands at a loop's
    /// next iteration, past a statement, or in a `catch`/`finally`, never
    /// in the middle of a list). So until the next write of `x` on the way
    /// (`narrowed_write`, `narrow_enter_loop`) a read of `x` there sees the
    /// value `e` produced: the narrowing's start is that value's node. A
    /// write in a nested statement reaches the end node, and later reads in
    /// the list see the end (the start joined with every such write), as
    /// for a test's narrowing; the list's end pops it. The local's own node
    /// stays the join of all its writes for every other read. Whether it
    /// pushed one.
    pub(crate) fn narrow_assigned(&mut self, fx: &Fx, s: &Stmt) -> usize {
        let target = match s {
            Stmt::Expr(Expr::LocalSet(l, _)) => Some(*l),
            Stmt::Let {
                id: l,
                init: Some(_),
                ..
            } => Some(*l),
            _ => None,
        };
        self.narrow_assigned_to(fx, target)
    }

    /// After element `e` of a comma expression is walked (`Expr::Sequence`):
    /// when `e` is a direct write `x = v` of a local `narrow_assigned`
    /// admits, the later elements of the sequence read `v`'s node until the
    /// next write of `x` on the way. The elements run in order and no jump
    /// lands between two of them (ECMA-262 13.16.1: the comma operator
    /// evaluates its left operand, then its right one), so they are a
    /// statement list for this purpose. The caller pops what this pushed
    /// when the sequence ends. Whether it pushed one.
    pub(crate) fn narrow_assigned_expr(&mut self, fx: &Fx, e: &Expr) -> usize {
        let target = match e {
            Expr::LocalSet(l, _) => Some(*l),
            _ => None,
        };
        self.narrow_assigned_to(fx, target)
    }

    fn narrow_assigned_to(&mut self, fx: &Fx, target: Option<u32>) -> usize {
        let Some((mi, id, vn, guard)) = self.last_local_set.take() else {
            return 0;
        };
        let web = self.last_local_set_web.take();
        let direct = target == Some(id);
        if !direct
            || mi != fx.module
            || !self.narrow_scope_covers(fx.f)
            || !self
                .narrow_scope
                .as_ref()
                .is_some_and(|(_, ls)| ls.contains(&id))
        {
            return 0;
        }
        self.push_version(mi, id, fx.f, vn, guard, web)
    }

    /// A version of local `id` of body `f` holding `vn` (through `guard`):
    /// the reads that follow see it until the next write of the local on
    /// the way, then the end node. Whether it pushed one.
    ///
    /// Rule R-WEB-DERIVED: the start is a relay (`Node::relay`, the flag of
    /// R-GATE-RANGE). Its input here is the written value `vn` (an edge or
    /// one `Cons::Guard`); a read returns `start` itself, so a call's
    /// binding may add inputs to it later (instance slots that write back
    /// into an argument's node), as it does to a gate relay. A relay keeps
    /// every value that arrives (only its interval's widening changes), so
    /// its interval is the join of what arrives, not that join widened.
    ///
    /// Termination. A cycle through `start` may consist of relays only: the
    /// instance slots of a called summary write back into `start`, and an
    /// instance of a relay is a relay (`summary/bind.rs`, R-GATE-RANGE), so
    /// nothing guarantees a widening copy target on the cycle. It needs none:
    /// a cycle of copies (edges, guards) only moves intervals that are
    /// already there, and each relay keeps the join of its inputs, so such a
    /// cycle reaches its join in finitely many steps and cannot grow it.
    /// Growth past every input needs a `Range` rule on the cycle (a step, an
    /// arithmetic result); a rule's result goes through `grow_rule_range`,
    /// which counts its growths and past `WIDEN_LIMIT` (80) widens it up the
    /// finite threshold ladder to ⊤. So every cycle settles, at the cost of
    /// up to `WIDEN_LIMIT` rounds per rule node on it where a copy target
    /// would widen after a few. Which reads see the version is unchanged
    /// (R-ASSIGNED); only how its interval is computed. The `end` node and
    /// the local's node stay copy targets. `PERRY_FACTS_VERSION_RELAY=0`
    /// turns it off.
    fn push_version(
        &mut self,
        mi: u32,
        id: u32,
        f: FnIdx,
        vn: NodeId,
        guard: Option<(NodeId, u8)>,
        web: Option<u32>,
    ) -> usize {
        // In an `if` branch the write reaches the local only when the test
        // can select the branch (`Fx::guard`): the start holds what the
        // write gives the local, through the same test. The version nodes
        // are the body's own, as the nodes of its statements are
        // (`Gen::stmt`): this runs between two statements, where
        // `Model::cur_fn` is the caller's, so each summary run copies them
        // like the local's node and one run's version holds only that run's
        // value.
        let prev = std::mem::replace(&mut self.m.cur_fn, f);
        let start = self.tmp("assigned");
        self.zs_carrier(start);
        if self.version_relay {
            self.m.nodes[start as usize].set_relay(true);
        }
        match guard {
            None => self.m.edge(vn, start),
            Some((t, test)) => self.m.cons(
                t,
                Cons::Guard {
                    test,
                    from: vn,
                    dst: start,
                },
            ),
        }
        let end = self.tmp("assigned-end");
        self.zs_carrier(end);
        self.m.edge(start, end);
        self.end_relay_of(end);
        let i = self.local(mi, id);
        self.named_reads(i, &[start, end]);
        // U8: a local holding a ToPropertyKey result holds its key
        // (`Gen::prop_key_of`).
        if let Some(&k) = self.prop_key_of.get(&vn) {
            self.prop_key_of.insert(start, k);
            self.prop_key_of.insert(end, k);
        }
        self.m.cur_fn = prev;
        self.narrow.push(Narrow {
            mi,
            id,
            f,
            start,
            end,
            written: false,
            in_update: false,
            stepped: false,
            jumps: self.jumps,
            tries: self.tries,
            below_length: None,
            below_local: None,
            assigned: true,
            head: NO_NODE,
            web,
            cell: false,
            dead: false,
        });
        1
    }

    pub(crate) fn narrow_pop(&mut self, k: usize) {
        for _ in 0..k {
            self.narrow.pop();
        }
    }

    /// Rule R-CELL-GUARD: every live cell narrowing ends here.
    pub(crate) fn cell_kill(&mut self) {
        if self.cell_guard_sabotage {
            return;
        }
        for n in &mut self.narrow {
            if n.cell {
                n.dead = true;
            }
        }
    }

    /// Rule R-CELL-GUARD: after `e` is walked (its operands first), end the
    /// live cell narrowings unless `e`'s own step runs no code outside the
    /// body's text (`pure_step`). Fail-closed: every kind not listed there
    /// is an interleaving point.
    pub(crate) fn cell_step(&mut self, e: &Expr) {
        let mut live = self
            .narrow
            .iter()
            .filter(|n| n.cell && !n.dead)
            .map(|n| n.id);
        let Some(first) = live.next() else {
            return;
        };
        let only = live.all(|id| id == first).then_some(first);
        if !pure_step(e, only) {
            self.cell_kill();
        }
    }
}

/// Rule R-CELL-GUARD: the local `x` a test `x OP literal` (or `literal OP
/// x`, under any `!`) reads, a Number literal on the other side: such a test
/// runs no code between its read of `x` and the branch but `x`'s own
/// ToPrimitive, and an `x` that may hold an object is not clipped (its
/// interval is ⊤, `range_input`).
///
/// Rule R-SUM-GUARD (`sum`): also the `x` of `x + e OP c`, `x - e OP c` or
/// `e + x OP c` (`c`: `fixed` below; the local rule R-OFFSET-CLIP bounds,
/// `offset_of`: the left operand of a sum of two locals), `e` a Number
/// literal or another local. Such a test runs code between its read of `x`
/// and the branch only in the ToPrimitive of `x` or `e`, and an operand
/// that may hold anything but a Number has a ⊤ interval: no clip.
pub(crate) fn cell_test(cond: &Expr, sum: bool) -> Option<u32> {
    use perry_hir::BinaryOp;
    let lit = |e: &Expr| matches!(e, Expr::Integer(_) | Expr::Number(_));
    let summed = |e: &Expr| -> Option<u32> {
        let Expr::Binary {
            op: op @ (BinaryOp::Add | BinaryOp::Sub),
            left,
            right,
            ..
        } = e
        else {
            return None;
        };
        match (left.as_ref(), right.as_ref()) {
            (Expr::LocalGet(x), Expr::LocalGet(l)) if x != l => Some(*x),
            (Expr::LocalGet(x), e) if lit(e) => Some(*x),
            (e, Expr::LocalGet(x)) if lit(e) && matches!(op, BinaryOp::Add) => Some(*x),
            _ => None,
        }
    };
    // The other side of a sum test: Number literals and locals under `+`
    // and `-` (`0x7fffffff - WINDOW`). It is evaluated after the sum; it
    // runs code only in the ToPrimitive of a local that may hold an object,
    // whose interval is then ⊤ (no clip), and it writes nothing.
    fn fixed(e: &Expr) -> bool {
        match e {
            Expr::Integer(_) | Expr::Number(_) | Expr::LocalGet(_) => true,
            Expr::Binary {
                op: BinaryOp::Add | BinaryOp::Sub,
                left,
                right,
                ..
            } => fixed(left) && fixed(right),
            _ => false,
        }
    }
    match cond {
        Expr::Unary {
            op: perry_hir::UnaryOp::Not,
            operand,
        } => cell_test(operand, sum),
        Expr::Compare { left, right, .. } => match (left.as_ref(), right.as_ref()) {
            (Expr::LocalGet(id), l) | (l, Expr::LocalGet(id)) if lit(l) => Some(*id),
            (s, l) | (l, s) if sum && fixed(l) => summed(s),
            _ => None,
        },
        _ => None,
    }
}

/// Rule R-CELL-GUARD: `e`'s own step (its operands already evaluated) runs
/// no code outside the body's text. `only`: the one cell every live cell
/// narrowing is of, if they are all of one: its own ToNumeric (`x--`,
/// `x >> 1`) may run an object's `valueOf`, which can write only cells, and
/// a cell that may hold an object has no clip to lose.
fn pure_step(e: &Expr, only: Option<u32>) -> bool {
    match e {
        Expr::Undefined
        | Expr::Null
        | Expr::Bool(_)
        | Expr::Number(_)
        | Expr::Integer(_)
        | Expr::String(_)
        | Expr::LocalGet(_)
        | Expr::LocalSet(..)
        | Expr::TypeOf(_)
        | Expr::Void(_)
        | Expr::Logical { .. }
        | Expr::Conditional { .. }
        | Expr::Unary {
            op: perry_hir::UnaryOp::Not,
            ..
        } => true,
        Expr::Update { id, .. } => only == Some(*id),
        Expr::Unary { operand, .. } => prim_valued(operand, only),
        Expr::Binary { left, right, .. } | Expr::Compare { left, right, .. } => {
            prim_valued(left, only) && prim_valued(right, only)
        }
        _ => false,
    }
}

/// `e`'s value is never an object (so its ToPrimitive runs no code), or it
/// is a read of cell `only` (see `pure_step`).
fn prim_valued(e: &Expr, only: Option<u32>) -> bool {
    match e {
        Expr::Undefined
        | Expr::Null
        | Expr::Bool(_)
        | Expr::Number(_)
        | Expr::Integer(_)
        | Expr::String(_)
        | Expr::Binary { .. }
        | Expr::Compare { .. }
        | Expr::Unary { .. }
        | Expr::Update { .. }
        | Expr::TypeOf(_)
        | Expr::Void(_) => true,
        Expr::LocalGet(id) => only == Some(*id),
        Expr::Logical { left, right, .. } => prim_valued(left, only) && prim_valued(right, only),
        Expr::Conditional {
            then_expr,
            else_expr,
            ..
        } => prim_valued(then_expr, only) && prim_valued(else_expr, only),
        _ => false,
    }
}
