//! R-INT-OR-MISS: an element read of an integer-kind typed array is carried
//! as an exact integer plus the miss bit its own bounds test computes.
//!
//! **The proof.** An element read whose site the facts prove (R-TA-SITE:
//! every receiver value is a typed array of one integer kind, an owner or a
//! view, or `null` / `undefined`, which throw) and whose key is a Number on
//! every evaluation yields one of two things: the element, an exact integer
//! of the kind's range, or `undefined` (the key names no element). A Number
//! key is a canonical numeric string, so the access is TypedArrayGetElement
//! and never reaches a property. BigInt kinds are no integer kinds here.
//!
//! **A key that is a pair (R-TA-KEY-MISS).** At a site the facts list in
//! `ta_key_miss` the key may also be `undefined`: it is then the property
//! name "undefined" (7.1.19), which no receiver and no object of its chain
//! holds, so the read is `undefined` and runs no code. The key of such a
//! read may be a node of this module: a missed key is the integer -1, which
//! the read's own bounds test sends to its cold `[[Get]]` (the Number -1
//! names no element). No test and no block is added. The proofs about the
//! key's Numbers (in bounds, in range, a hoisted test) are off at such a
//! read: they say nothing of a missed key. **`v` of a missed read is 0**
//! (the cold arm), so every bound on `v` holds whether or not the bit is
//! set. Negative controls: `iomkeymiss` (the missed key reads element 0),
//! `iomkeybounds` (the key's proofs are kept).
//!
//! **The pair.** A tree over such reads is lowered as `(v: i64, miss: i1)`.
//! The element is sign-extended for Int8 / Int16 / Int32 and zero-extended
//! for Uint8 / Uint8Clamped / Uint16 / Uint32. `miss` is true exactly when
//! the JavaScript value is not the integer `v`; what it is then is static
//! per tree ([`Miss`]): `undefined` for a read no operator converted, NaN
//! after `+ - *`. Each operator gives the result the specification gives for
//! that value, with no test beside the read's own:
//!
//! | node | hit | miss |
//! |---|---|---|
//! | `a + b`, `a - b`, `k * a` (`k` a positive integer literal), below 2^53 | `add` / `sub` / `mul` | the operands' bits ORed; the value is NaN |
//! | `& \| ^ << >> >>>`, `~` | the int32 operation | the missed OPERAND is 0, then the operator runs; never a miss |
//! | `a < b` (`<= > >=`) | signed `icmp` | false (each operator directly, never as the negation of another) |
//! | `a \|\| c` | `a` when not 0, else `c` | `c` (the bit is `c`'s) |
//! | `a && c` | `c` when `a` is not 0, else 0 | `a` itself (the bit stays) |
//!
//! A multiply by a literal that is not positive, a unary minus, a division
//! are no nodes: their Number result can be `-0`, which no integer holds.
//!
//! **Locals.** A `let` / `const` whose every write is such a tree keeps the
//! pair in two entry slots beside its own slot. Every write stores both: the
//! pair, and into the binding's own slot the JavaScript value of the pair
//! (`undefined` or NaN on a miss, by the kind of THAT write). So the
//! binding's own slot is exact at every point, and any consumer this module
//! does not lower (`===`, a call argument, a return, a concatenation, a
//! store) reads it as before. A local whose writes have both miss kinds is
//! refused where such a consumer reads it: the pair has one bit, not two.
//! The binding has one declaration that runs ahead of every mention: a
//! `let` / `const`, or the head of a `for` with no mention outside that
//! statement. Excluded: a captured binding, one named inside a `try`
//! statement, a binding in an async or generator body.
//!
//! **What the program proves (R-IOM-FACTS).** Two leaves come from the
//! whole-program facts instead of a read. A write may be a binding every
//! value of which is an integer of an interval below 2^53 and which an
//! integer web holds (`hi = m`): a node without a miss. And a `let` may copy
//! a parameter that holds only such integers or `undefined` (`let p =
//! root`): the pair of its value is derived once, at the declaration.
//! `PERRY_IOM_FACTS=0` takes neither.
//!
//! A counter `for (let c = I; c < N; c++)` (or `<=`; `> >=` with `--`) whose
//! only writes are its declaration and that update is bounded by the
//! compare: `c <= max(I, N) + 1`. Inside the body and the update the compare
//! was true, so `c` is no miss there: its bit is known clear, it is an exact
//! integer, and it may be a key. A sum carried around a loop
//! (`x = x + step`) needs a trip-count bound and is refused here.
//!
//! **Not a guarded copy.** No code is duplicated and no test is added: the
//! bit is the result of the bounds test the read performs anyway, and a miss
//! is a result the consumer computes, not an exit.
//!
//! `PERRY_INT_OR_MISS=0` lowers nothing here (A/B arm). `PERRY_IOM_DUMP=1`
//! (or `PERRY_FACTS_DUMP`) prints one `# iom` line per local taken or
//! refused and per consumer. Negative controls, `PERRY_FACTS_SABOTAGE=`:
//! `iomrel` (a relational compare ignores the bit), `iombit` (a bitwise
//! operand is not zeroed on a miss), `iomadd` (a sum drops the bit),
//! `iomkind` (`undefined` and NaN swapped), `iomext` (a signed element is
//! zero-extended), `iomor` (`||` ignores the bit), `iomand` (`&&` yields
//! its right side on a miss), `iomcap` (a sum may pass 2^53), `iomstale` (a local a loop region
//! wrote keeps the pair it had before the loop), `iomparam` (a parameter's
//! copy starts one too large), `iomregion` (a loop region takes a missed
//! local as the integer 0).
//!
//! **R-INT-ADD.** Under a ToInt32 operator, or stored into an integer
//! element, such a tree needs no Number at all, with a local's pair or
//! without one: the `i64` sum, truncated, and 0 where any operand missed
//! ([`toint32_operand_bits`]).
//!
//! **R-ADD-NUMBER.** Beside an operand that is no node (`sum += t[i]`, `sum`
//! any Number), a read of a pair is a Number or `undefined`, so `+` cannot
//! concatenate and is one `fadd` of the two ToNumber values, with no tag test
//! and no dynamic arm ([`number_operand`], `facts_number::Operand::Pair`).
use std::collections::HashMap;

use anyhow::Result;
use perry_hir::{BinaryOp, CompareOp, Expr, LogicalOp, Stmt, UnaryOp, UpdateOp};

// The proof and emitter must agree on the operators admitted above a leaf.
enum LaneNode<'a> {
    Local(&'a u32),
    Binary(&'a BinaryOp, &'a Expr, &'a Expr),
    BitNot(&'a Expr),
    Logical(&'a LogicalOp, &'a Expr, &'a Expr),
    Other,
}

fn lane_node(e: &Expr) -> LaneNode<'_> {
    match e {
        Expr::LocalGet(id) => LaneNode::Local(id),
        Expr::Binary {
            op, left, right, ..
        } => LaneNode::Binary(op, left, right),
        Expr::Unary {
            op: UnaryOp::BitNot,
            operand,
        } => LaneNode::BitNot(operand),
        Expr::Logical {
            op: op @ (LogicalOp::Or | LogicalOp::And),
            left,
            right,
            ..
        } => LaneNode::Logical(op, left, right),
        _ => LaneNode::Other,
    }
}

use super::FnCtx;
use super::i32_fast_path::exact;
use crate::types::{DOUBLE, I1, I32, I64};

/// What a pair is when its bit is set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Miss {
    /// The bit is never set.
    Never,
    /// `undefined`: a read no operator converted.
    Undef,
    /// NaN: an arithmetic operator over a miss.
    Nan,
    /// A local written in both forms: the bit cannot tell them apart.
    Mixed,
}

fn join(a: Miss, b: Miss) -> Miss {
    match (a, b) {
        (Miss::Never, m) | (m, Miss::Never) => m,
        (a, b) if a == b => a,
        _ => Miss::Mixed,
    }
}

#[derive(Clone, Copy, Debug)]
struct Shape {
    /// `|v| < 2^bits`.
    bits: u32,
    miss: Miss,
}

/// A local with a pair.
#[derive(Clone, Debug)]
pub(crate) struct IomLocal {
    v: String,
    miss: String,
    bits: u32,
    kind: Miss,
    /// The body of the `for` whose compare bounds this counter, and its
    /// update: the bit is clear inside both.
    clear_body: usize,
    clear_update: usize,
}

/// One `x++` / `x--`.
#[derive(Clone, Copy, Debug)]
struct Upd {
    expr: usize,
    /// The condition of the `for` this is the update of (0: none).
    cond: usize,
    body: usize,
    inc: bool,
}

/// What one walk of the function body found about a binding.
#[derive(Clone, Debug, Default)]
struct Info {
    lets: u32,
    lexical: bool,
    /// Every mention of the binding (declaration, read, write, update).
    mentions: u32,
    /// The binding is the head declaration of a `for`: its mentions inside
    /// that statement. A head `let` has no mention outside it; a head `var`
    /// may, and is then no pair local (a read ahead of the declaration
    /// would see the pair before any write).
    for_head: Option<u32>,
    /// The values of its `LocalSet`s.
    writes: Vec<usize>,
    updates: Vec<Upd>,
    excluded: Option<&'static str>,
    /// A read outside a node position.
    other_reads: bool,
    /// A read inside an element key.
    key_reads: bool,
}

#[derive(Default)]
pub(crate) struct State {
    depth: u32,
    info: HashMap<u32, Info>,
    locals: HashMap<u32, IomLocal>,
    clear: Vec<u32>,
    /// The binding's own write is being lowered.
    raw_write: bool,
    /// Parameters that came as an integer or `undefined` in an `i64`
    /// (`codegen::int_arg`): the register.
    registers: HashMap<u32, String>,
}

impl State {
    pub(crate) fn with_registers(registers: HashMap<u32, String>) -> Self {
        Self {
            registers,
            ..Self::default()
        }
    }
}

pub(crate) fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        !matches!(
            std::env::var("PERRY_INT_OR_MISS").as_deref(),
            Ok("0") | Ok("off") | Ok("false")
        )
    })
}

fn sabotaged(rule: &str) -> bool {
    static V: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    V.get_or_init(|| {
        std::env::var("PERRY_FACTS_SABOTAGE")
            .map(|v| v.split(',').map(|r| r.trim().to_owned()).collect())
            .unwrap_or_default()
    })
    .iter()
    .any(|r| r == rule)
}

fn dump() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        std::env::var_os("PERRY_IOM_DUMP").is_some()
            || std::env::var_os("PERRY_FACTS_DUMP").is_some()
    })
}

fn note(ctx: &FnCtx<'_>, what: &str) {
    if dump() {
        eprintln!("# iom {} {}", ctx.func.name, what);
    }
}

// ---------------------------------------------------------------------
// The walk
// ---------------------------------------------------------------------

struct Walk {
    info: HashMap<u32, Info>,
    in_try: u32,
    in_key: u32,
}

impl Walk {
    fn of(&mut self, id: u32) -> &mut Info {
        let in_try = self.in_try > 0;
        let info = self.info.entry(id).or_default();
        info.mentions += 1;
        if in_try {
            info.excluded = Some("named inside try");
        }
        info
    }

    fn stmts(&mut self, stmts: &[Stmt]) {
        for s in stmts {
            self.stmt(s);
        }
    }

    fn stmt(&mut self, s: &Stmt) {
        match s {
            Stmt::Let {
                id, init, lexical, ..
            } => {
                let info = self.of(*id);
                info.lets += 1;
                info.lexical = *lexical;
                if let Some(init) = init {
                    self.expr(init, true);
                }
            }
            Stmt::Expr(e) | Stmt::Throw(e) => self.expr(e, false),
            Stmt::Return(e, _) => {
                if let Some(e) = e {
                    self.expr(e, false);
                }
            }
            Stmt::If {
                condition,
                then_branch,
                else_branch,
            } => {
                self.expr(condition, false);
                self.stmts(then_branch);
                if let Some(b) = else_branch {
                    self.stmts(b);
                }
            }
            Stmt::While { condition, body } | Stmt::DoWhile { condition, body } => {
                self.expr(condition, false);
                self.stmts(body);
            }
            Stmt::For {
                init,
                condition,
                update,
                body,
            } => {
                let head = match init.as_deref() {
                    Some(Stmt::Let { id, .. }) => {
                        Some((*id, self.info.get(id).map_or(0, |i| i.mentions)))
                    }
                    _ => None,
                };
                if let Some(init) = init {
                    self.stmt(init);
                }
                if let Some(c) = condition {
                    self.expr(c, false);
                }
                self.stmts(body);
                match update {
                    Some(u @ Expr::Update { id, op, .. }) => {
                        let upd = Upd {
                            expr: u as *const Expr as usize,
                            cond: condition.as_ref().map_or(0, |c| c as *const Expr as usize),
                            body: if body.is_empty() {
                                0
                            } else {
                                body.as_ptr() as usize
                            },
                            inc: *op == UpdateOp::Increment,
                        };
                        self.of(*id).updates.push(upd);
                    }
                    Some(u) => self.expr(u, false),
                    None => {}
                }
                if let Some((id, before)) = head {
                    let info = self.info.entry(id).or_default();
                    info.for_head = Some(info.mentions - before);
                }
            }
            Stmt::Labeled { body, .. } => self.stmt(body),
            Stmt::Try {
                body,
                catch,
                finally,
                ..
            } => {
                self.in_try += 1;
                self.stmts(body);
                if let Some(c) = catch {
                    self.stmts(&c.body);
                }
                if let Some(f) = finally {
                    self.stmts(f);
                }
                self.in_try -= 1;
            }
            Stmt::Switch {
                discriminant,
                cases,
                ..
            } => {
                self.expr(discriminant, false);
                for c in cases {
                    if let Some(t) = &c.test {
                        self.expr(t, false);
                    }
                    self.stmts(&c.body);
                }
            }
            _ => {}
        }
    }

    /// `node`: `e` stands where a pair is consumed as a pair.
    fn expr(&mut self, e: &Expr, node: bool) {
        match e {
            Expr::LocalGet(id) => {
                let in_key = self.in_key > 0;
                let info = self.of(*id);
                info.other_reads |= !node;
                info.key_reads |= in_key;
            }
            Expr::LocalSet(id, value) => {
                self.of(*id)
                    .writes
                    .push(value.as_ref() as *const Expr as usize);
                self.expr(value, true);
            }
            Expr::Update { id, op, .. } => {
                let upd = Upd {
                    expr: e as *const Expr as usize,
                    cond: 0,
                    body: 0,
                    inc: *op == UpdateOp::Increment,
                };
                self.of(*id).updates.push(upd);
            }
            Expr::Closure {
                captures,
                mutable_captures,
                params,
                ..
            } => {
                for id in captures.iter().chain(mutable_captures) {
                    self.info.entry(*id).or_default().excluded = Some("captured");
                }
                for p in params {
                    if let Some(d) = &p.default {
                        self.expr(d, false);
                    }
                }
            }
            Expr::Binary {
                op, left, right, ..
            } => {
                let node = is_sum(*op) || is_bitwise(*op);
                self.expr(left, node);
                self.expr(right, node);
            }
            Expr::Unary {
                op: UnaryOp::BitNot,
                operand,
            } => self.expr(operand, true),
            Expr::Compare {
                op: CompareOp::Lt | CompareOp::Le | CompareOp::Gt | CompareOp::Ge,
                left,
                right,
                ..
            } => {
                self.expr(left, true);
                self.expr(right, true);
            }
            Expr::Logical {
                op: LogicalOp::Or | LogicalOp::And,
                left,
                right,
                ..
            } => {
                self.expr(left, true);
                self.expr(right, true);
            }
            _ => {
                if let Some((object, index, _)) = read_parts(e) {
                    self.expr(object, false);
                    self.in_key += 1;
                    self.expr(index, true);
                    self.in_key -= 1;
                } else if let Some((object, index, value)) = store_parts(e) {
                    if let Expr::PutValueSet { receiver, .. } = e {
                        self.expr(receiver, false);
                    }
                    self.expr(object, false);
                    self.in_key += 1;
                    self.expr(index, false);
                    self.in_key -= 1;
                    self.expr(value, false);
                } else {
                    perry_hir::walker::walk_expr_children(e, &mut |c| self.expr(c, false));
                }
            }
        }
    }
}

/// A statement list begins. The outermost one of a body is walked once.
pub(crate) fn list_enter(ctx: &mut FnCtx<'_>, stmts: &[Stmt]) -> Option<u32> {
    if !enabled() {
        return None;
    }
    if ctx.iom.depth == 0 {
        let mut walk = Walk {
            info: HashMap::new(),
            in_try: 0,
            in_key: 0,
        };
        walk.stmts(stmts);
        ctx.iom.info = walk.info;
        ctx.iom.locals.clear();
        ctx.iom.clear.clear();
    }
    ctx.iom.depth += 1;
    // The body of a bounded counter's loop: its bit is clear here.
    let at = stmts.as_ptr() as usize;
    let id = (!stmts.is_empty())
        .then(|| {
            ctx.iom
                .locals
                .iter()
                .find(|(_, l)| l.clear_body == at)
                .map(|(id, _)| *id)
        })
        .flatten();
    if let Some(id) = id {
        ctx.iom.clear.push(id);
    }
    id
}

pub(crate) fn list_exit(ctx: &mut FnCtx<'_>, entered: Option<u32>) {
    if !enabled() {
        return;
    }
    if entered.is_some() {
        ctx.iom.clear.pop();
    }
    ctx.iom.depth -= 1;
    if ctx.iom.depth == 0 {
        ctx.iom.info.clear();
        ctx.iom.locals.clear();
        ctx.iom.clear.clear();
    }
}

// ---------------------------------------------------------------------
// Shapes
// ---------------------------------------------------------------------

fn is_sum(op: BinaryOp) -> bool {
    matches!(op, BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul)
}

fn is_bitwise(op: BinaryOp) -> bool {
    matches!(
        op,
        BinaryOp::BitAnd
            | BinaryOp::BitOr
            | BinaryOp::BitXor
            | BinaryOp::Shl
            | BinaryOp::Shr
            | BinaryOp::UShr
    )
}

/// An element read: `(object, index, element_offset)`.
fn read_parts(e: &Expr) -> Option<(&Expr, &Expr, u32)> {
    match e {
        Expr::IndexGet {
            object,
            index,
            element_offset,
            ..
        } => Some((object, index, *element_offset)),
        Expr::Uint8ArrayGet {
            array,
            index,
            element_offset,
            ..
        } => Some((array, index, *element_offset)),
        Expr::BufferIndexGet {
            buffer,
            index,
            element_offset,
            ..
        } => Some((buffer, index, *element_offset)),
        _ => None,
    }
}

/// An element store: `(object, index, value)`.
fn store_parts(e: &Expr) -> Option<(&Expr, &Expr, &Expr)> {
    match e {
        Expr::IndexSet {
            object,
            index,
            value,
            ..
        } => Some((object, index, value)),
        Expr::Uint8ArraySet {
            array,
            index,
            value,
            ..
        } => Some((array, index, value)),
        Expr::BufferIndexSet {
            buffer,
            index,
            value,
            ..
        } => Some((buffer, index, value)),
        Expr::PutValueSet {
            target, key, value, ..
        } => Some((target, key, value)),
        _ => None,
    }
}

/// An integer literal a double holds exactly (never `-0`).
fn literal(e: &Expr) -> Option<i64> {
    match e {
        Expr::Integer(n) if n.unsigned_abs() < (1u64 << 53) => Some(*n),
        Expr::Number(f)
            if f.fract() == 0.0
                && f.abs() < 9007199254740992.0
                && !(*f == 0.0 && f.is_sign_negative()) =>
        {
            Some(*f as i64)
        }
        _ => None,
    }
}

fn magnitude_bits(n: i64) -> u32 {
    64 - n.unsigned_abs().leading_zeros()
}

/// `|v| < 2^bits` for every element of integer kind `kind`.
fn kind_bits(kind: u8) -> u32 {
    match kind {
        // Int8 holds -128, Int16 -32768, Int32 -2^31.
        0 => 8,
        2 => 16,
        4 => 32,
        3 => 16,
        5 => 32,
        _ => 8,
    }
}

fn is_clear(ctx: &FnCtx<'_>, id: u32) -> bool {
    ctx.iom.clear.contains(&id)
}

/// A key that is a Number wherever it is evaluated, judged without anything
/// that holds at one program point only: a literal, a binding whose every
/// value is a Number, arithmetic over those.
fn key_static(ctx: &FnCtx<'_>, e: &Expr) -> bool {
    match e {
        Expr::Integer(_) => true,
        // Not `local_is_number`: its clone-scope set holds between two
        // program points only.
        Expr::LocalGet(id) => {
            ctx.number_by_construction_locals.contains(id)
                || ctx.exact_lane_locals.contains_key(id)
                || ctx.facts_number_locals.contains(id)
        }
        Expr::Binary {
            op, left, right, ..
        } => {
            (matches!(op, BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul) || is_bitwise(*op))
                && key_static(ctx, left)
                && key_static(ctx, right)
        }
        _ => false,
    }
}

/// The key of a read is a Number on every evaluation (`here`: as [`shape`]).
fn number_key(ctx: &FnCtx<'_>, index: &Expr, here: bool) -> bool {
    super::typed_element::iom_key_candidate(ctx, index)
        && if here {
            super::ta_element_read::key_is_number(ctx, index) || clear_node(ctx, index)
        } else {
            key_static(ctx, index)
        }
}

/// R-TA-KEY-MISS: the key of the read at `offset` is itself a pair. The
/// key's own [`shape`] proves it a Number or `undefined` (its element kinds
/// are integer kinds, never BigInt), and the fact proves that a read under
/// `undefined` finds no property "undefined" on any receiver or its chain
/// (`typed_element::iom_key_miss`), so the read is the element or
/// `undefined` whatever the key's bit says. A site fact: the same at every
/// program point; the key's own shape is judged as `here` says.
fn pair_key(ctx: &FnCtx<'_>, index: &Expr, offset: u32, here: bool) -> bool {
    super::typed_element::iom_key_miss(ctx, offset)
        && super::typed_element::iom_key_candidate(ctx, index)
        && contains_own(ctx, index)
        && shape(ctx, index, here).is_some()
}

/// The key of a [`pair_key`] read as the `i64` its bounds test compares,
/// and its bit: a missed key is -1, which is below no length, so the read's
/// own test sends it to the read's cold `[[Get]]`, whose Number key -1
/// names no element and no property (TypedArrayGetElement, 10.4.5.15).
pub(crate) fn lower_pair_key(ctx: &mut FnCtx<'_>, index: &Expr) -> Result<(String, String)> {
    let (v, miss) = lower(ctx, index)?;
    note(ctx, "pairkey");
    let key = if sabotaged("iomkeymiss") {
        v
    } else {
        ctx.block().select(I1, &miss, I64, "-1", &v)
    };
    Ok((key, miss))
}

/// Negative control `iomkeybounds`: a [`pair_key`] read claims its key in
/// bounds, so a missed key loads ahead of the elements; the in-bounds witness
/// of a verify build must catch it. (No proof of the key can stand here by
/// itself: a key that may be `undefined` has no interval.)
pub(crate) fn pair_key_bounds_sabotaged() -> bool {
    sabotaged("iomkeybounds")
}

/// `PERRY_IOM_FACTS=0`: no node rests on a whole-program fact of a binding.
fn fact_leaves() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        !matches!(
            std::env::var("PERRY_IOM_FACTS").as_deref(),
            Ok("0") | Ok("off") | Ok("false")
        )
    })
}

fn interval_bits(range: Option<&(i64, i64)>) -> Option<u32> {
    let &(lo, hi) = range?;
    let bits = magnitude_bits(lo).max(magnitude_bits(hi));
    (lo <= hi && bits <= 53).then_some(bits)
}

/// The magnitude of a binding an integer web holds: every value it has is
/// such an integer, at every program point.
fn web_bits(ctx: &FnCtx<'_>, id: u32) -> Option<u32> {
    use crate::codegen::FactsRep;
    if ctx.wpfacts_off || !fact_leaves() || !crate::codegen::facts_rep::enabled() {
        return None;
    }
    matches!(
        ctx.wpfacts.local_reps.get(&id),
        Some(FactsRep::I32 | FactsRep::I64)
    )
    .then(|| {
        let facts = &ctx.wpfacts;
        interval_bits(
            facts
                .integer_ranges
                .get(&id)
                .or_else(|| facts.int64_ranges.get(&id)),
        )
    })
    .flatten()
}

/// The magnitude of a parameter that holds an integer of a proven interval,
/// or also `undefined`, where `e` reads it.
fn param_bits(ctx: &FnCtx<'_>, e: &Expr) -> Option<u32> {
    let Expr::LocalGet(id) = e else {
        return None;
    };
    // A binding this body declares is no parameter.
    let declared = ctx.iom.info.get(id).is_some_and(|i| i.lets != 0);
    if declared || !fact_leaves() || !super::facts_number::undef_local(ctx, *id) {
        return None;
    }
    let facts = &ctx.wpfacts;
    interval_bits(
        facts
            .undef_integer_ranges
            .get(id)
            .or_else(|| facts.integer_ranges.get(id)),
    )
}

/// The shape of node `e`, or `None` when `e` is no node. `here`: `e` is
/// evaluated at the point being lowered, so what holds there may be used (a
/// counter's clear bit, the exact leaves of R-EXACT-SUM, the key's proof).
fn shape(ctx: &FnCtx<'_>, e: &Expr, here: bool) -> Option<Shape> {
    if let Some(n) = literal(e) {
        return Some(Shape {
            bits: magnitude_bits(n),
            miss: Miss::Never,
        });
    }
    if let Some((_, index, offset)) = read_parts(e) {
        let kind = super::typed_element::iom_site_kind(ctx, offset)?;
        let key = number_key(ctx, index, here) || pair_key(ctx, index, offset, here);
        return key.then_some(Shape {
            bits: kind_bits(kind),
            miss: Miss::Undef,
        });
    }
    let own = match lane_node(e) {
        LaneNode::Local(id) => ctx.iom.locals.get(id).map(|l| Shape {
            bits: l.bits,
            miss: if here && is_clear(ctx, *id) {
                Miss::Never
            } else {
                l.kind
            },
        }),
        LaneNode::Binary(op, left, right) if is_sum(*op) => (|| {
            let (l, r) = if *op == BinaryOp::Mul {
                // Only by a positive literal: `0 * -1` is `-0`.
                match (literal(left), literal(right)) {
                    (Some(k), _) if k > 0 => (
                        Shape {
                            bits: magnitude_bits(k),
                            miss: Miss::Never,
                        },
                        shape(ctx, right, here)?,
                    ),
                    (_, Some(k)) if k > 0 => (
                        shape(ctx, left, here)?,
                        Shape {
                            bits: magnitude_bits(k),
                            miss: Miss::Never,
                        },
                    ),
                    _ => return None,
                }
            } else {
                (shape(ctx, left, here)?, shape(ctx, right, here)?)
            };
            let bits = if *op == BinaryOp::Mul {
                l.bits + r.bits
            } else {
                l.bits.max(r.bits) + 1
            };
            let miss = if l.miss == Miss::Never && r.miss == Miss::Never {
                Miss::Never
            } else {
                Miss::Nan
            };
            (bits <= if sabotaged("iomcap") { 63 } else { 53 }).then_some(Shape { bits, miss })
        })(),
        LaneNode::Binary(op, left, right) if is_bitwise(*op) => {
            let nodes = shape(ctx, left, here).is_some() && shape(ctx, right, here).is_some();
            (nodes || (here && exact_bitwise(ctx, e))).then_some(Shape {
                bits: 32,
                miss: Miss::Never,
            })
        }
        LaneNode::BitNot(operand) => shape(ctx, operand, here).map(|_| Shape {
            bits: 32,
            miss: Miss::Never,
        }),
        LaneNode::Logical(op, left, right) if pure(ctx, right) => (|| {
            let (l, r) = (shape(ctx, left, here)?, shape(ctx, right, here)?);
            Some(Shape {
                bits: l.bits.max(r.bits),
                miss: if *op == LogicalOp::Or {
                    r.miss
                } else {
                    join(l.miss, r.miss)
                },
            })
        })(),
        LaneNode::Binary(..) | LaneNode::Logical(..) | LaneNode::Other => None,
    };
    if own.is_some() {
        return own;
    }
    if !here {
        let Expr::LocalGet(id) = e else {
            return None;
        };
        return web_bits(ctx, *id).map(|bits| Shape {
            bits,
            miss: Miss::Never,
        });
    }
    if contains_own(ctx, e) {
        return None;
    }
    // An exact integer of R-EXACT-SUM that is never `-0`.
    let bits = exact::int_bits(ctx, e)?;
    exact::never_neg_zero(ctx, e).then_some(Shape {
        bits,
        miss: Miss::Never,
    })
}

/// A bitwise node over operands that are no nodes (`t[d[i]] | 0`, whose key
/// may be `undefined`): its result is an int32 (`>>>`: a uint32) whatever
/// they are, never a miss, unless both may be BigInts. Its own lowering
/// computes it.
fn exact_bitwise(ctx: &FnCtx<'_>, e: &Expr) -> bool {
    int_add()
        && exact::enabled()
        && match e {
            // `>>>` of a BigInt throws.
            Expr::Binary {
                op: BinaryOp::UShr, ..
            } => true,
            Expr::Binary { op, .. } => is_bitwise(*op) && super::is_known_i32_range(ctx, e),
            _ => false,
        }
}

/// `e`, an operator node ([`shape`] is `Some`), is an exact integer that
/// its own lowering computes, not this module from its operands: an
/// R-EXACT-SUM form without a leaf of this module (a local with a pair may
/// still stand in the key of a read, `t[c] | 0`), or a bitwise node over an
/// operand that is no node ([`exact_bitwise`]).
fn is_foreign(ctx: &FnCtx<'_>, e: &Expr) -> bool {
    (!contains_own(ctx, e) && exact::int_bits(ctx, e).is_some())
        || matches!(e, Expr::Binary { op, left, right, .. } if is_bitwise(*op)
            && (shape(ctx, left, true).is_none() || shape(ctx, right, true).is_none()))
}

/// The right side of `||` / `&&`, which the pair evaluates where JavaScript
/// may skip it: a literal or a local with a pair (a load; no code runs).
fn pure(ctx: &FnCtx<'_>, e: &Expr) -> bool {
    literal(e).is_some() || matches!(e, Expr::LocalGet(id) if ctx.iom.locals.contains_key(id))
}

/// `e` has a read or a local of this module among its leaves.
fn contains_own(ctx: &FnCtx<'_>, e: &Expr) -> bool {
    if let Some((_, _, offset)) = read_parts(e) {
        return super::typed_element::iom_site_kind(ctx, offset).is_some();
    }
    match e {
        Expr::LocalGet(id) => ctx.iom.locals.contains_key(id),
        Expr::Binary { .. } | Expr::Logical { .. } | Expr::Unary { .. } => {
            perry_hir::walker::any_expr_child(e, |child| contains_own(ctx, child))
        }
        _ => false,
    }
}

/// `e` has a local with a pair among its leaves.
fn contains_local(ctx: &FnCtx<'_>, e: &Expr) -> bool {
    if let Some((_, index, _)) = read_parts(e) {
        return contains_local(ctx, index);
    }
    match e {
        Expr::LocalGet(id) => ctx.iom.locals.contains_key(id),
        Expr::Binary { .. } | Expr::Logical { .. } | Expr::Unary { .. } => {
            perry_hir::walker::any_expr_child(e, |child| contains_local(ctx, child))
        }
        _ => false,
    }
}

/// `e` has a [`pair_key`] read among its leaves.
fn contains_pair_key(ctx: &FnCtx<'_>, e: &Expr) -> bool {
    if ctx.wpfacts.ta_key_miss.is_empty() {
        return false;
    }
    if let Some((_, index, offset)) = read_parts(e) {
        return !number_key(ctx, index, true) && pair_key(ctx, index, offset, true);
    }
    match e {
        Expr::Binary { left, right, .. } | Expr::Logical { left, right, .. } => {
            contains_pair_key(ctx, left) || contains_pair_key(ctx, right)
        }
        Expr::Unary { operand, .. } => contains_pair_key(ctx, operand),
        _ => false,
    }
}

/// `PERRY_IOM_VALUE_READS=0`: only a local whose every read stands in a
/// node position takes a pair (A/B arm).
fn value_reads() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        !matches!(
            std::env::var("PERRY_IOM_VALUE_READS").as_deref(),
            Ok("0") | Ok("off") | Ok("false")
        )
    })
}

/// `e` is a node that is no miss here and has a leaf of this module: an
/// exact integer, so a Number key.
fn clear_node(ctx: &FnCtx<'_>, e: &Expr) -> bool {
    contains_own(ctx, e) && shape(ctx, e, true).is_some_and(|s| s.miss == Miss::Never)
}

/// R-INT-OR-MISS, key: `index` is an exact integer this module lowers.
pub(crate) fn clear_key(ctx: &FnCtx<'_>, index: &Expr) -> bool {
    enabled() && ctx.iom.depth > 0 && !ctx.iom.locals.is_empty() && clear_node(ctx, index)
}

/// `PERRY_IOM_KEYS=0`: a key that may be a miss is lowered as a Number, and
/// a binding proven a Number has no pair (A/B arm).
fn pair_keys() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        !matches!(
            std::env::var("PERRY_IOM_KEYS").as_deref(),
            Ok("0") | Ok("off") | Ok("false")
        )
    })
}

/// R-IOM-KEY: `index` is `+ - *` over at least one read or local of this
/// module: an exact integer, or NaN on a miss. A Number either way, so it
/// names an element exactly when its bit is clear and the integer is
/// unsigned-below the length. A bare read is no such key: its miss is
/// `undefined`, the property of that name ([`pair_key`] takes it where the
/// facts rule that property out).
pub(crate) fn nan_key(ctx: &FnCtx<'_>, index: &Expr) -> bool {
    enabled()
        && pair_keys()
        && ctx.iom.depth > 0
        && contains_own(ctx, index)
        && shape(ctx, index, true).is_some_and(|s| s.miss == Miss::Nan)
}

/// [`nan_key`] as its `(v: i64, miss: i1)`.
pub(crate) fn lower_nan_key(ctx: &mut FnCtx<'_>, index: &Expr) -> Result<(String, String)> {
    note(ctx, "nan key");
    lower(ctx, index)
}

/// The Number of a [`nan_key`].
pub(crate) fn nan_key_number(blk: &mut crate::block::LlBlock, v: &str, miss: &str) -> String {
    to_value(blk, v, miss, Miss::Nan)
}

/// [`clear_key`] as its `i64`.
pub(crate) fn try_lower_clear_key(ctx: &mut FnCtx<'_>, index: &Expr) -> Result<Option<String>> {
    if !clear_key(ctx, index) {
        return Ok(None);
    }
    note(ctx, "key");
    Ok(Some(lower(ctx, index)?.0))
}

// ---------------------------------------------------------------------
// Lowering
// ---------------------------------------------------------------------

fn or_bits(blk: &mut crate::block::LlBlock, a: &str, b: &str) -> String {
    match (a, b) {
        ("false", x) | (x, "false") => x.to_owned(),
        _ => blk.or(I1, a, b),
    }
}

/// The operand of a bitwise operator: ToInt32, 0 on a miss.
fn to_int32(blk: &mut crate::block::LlBlock, v: &str, miss: &str) -> String {
    let low = blk.trunc(I64, v, I32);
    if miss == "false" || sabotaged("iombit") {
        low
    } else {
        blk.select(I1, miss, I32, "0", &low)
    }
}

/// The JavaScript value of a pair whose miss is `kind`.
fn to_value(blk: &mut crate::block::LlBlock, v: &str, miss: &str, kind: Miss) -> String {
    let num = blk.sitofp(I64, v, DOUBLE);
    if miss == "false" || kind == Miss::Never {
        return num;
    }
    let undef = (kind == Miss::Undef) != sabotaged("iomkind");
    let missed = if undef {
        crate::nanbox::double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED))
    } else {
        "0x7FF8000000000000".to_owned()
    };
    blk.select(I1, miss, DOUBLE, &missed, &num)
}

fn load_local(ctx: &mut FnCtx<'_>, id: u32, local: &IomLocal) -> (String, String) {
    let v = ctx.block().load(I64, &local.v);
    let miss = if local.kind == Miss::Never || is_clear(ctx, id) {
        "false".to_owned()
    } else {
        ctx.block().load(I1, &local.miss)
    };
    if crate::verify_facts::enabled() {
        check_pair(ctx, id, &v, &miss);
    }
    (v, miss)
}

/// Check mode: the pair is the value of the binding's own slot.
fn check_pair(ctx: &mut FnCtx<'_>, id: u32, v: &str, miss: &str) {
    let Ok(own) = super::lower_expr(ctx, &Expr::LocalGet(id)) else {
        return;
    };
    let (want, none) = derive(ctx, &own);
    let blk = ctx.block();
    let equal = blk.icmp_eq(I64, v, &want);
    let value = blk.select(I1, &none, I1, "true", &equal);
    let bit = blk.icmp_eq(I1, miss, &none);
    let same = blk.and(I1, &value, &bit);
    super::exact_local::witness_that(ctx, id, &same, &own);
}

/// Lower node `e` (`shape(ctx, e, true)` is `Some`): `(v, miss)`.
fn lower(ctx: &mut FnCtx<'_>, e: &Expr) -> Result<(String, String)> {
    if let Some(n) = literal(e) {
        return Ok((n.to_string(), "false".to_owned()));
    }
    if let Some((object, index, offset)) = read_parts(e) {
        let pair = !number_key(ctx, index, true) && pair_key(ctx, index, offset, true);
        return super::typed_element::try_lower_read_iom(
            ctx,
            object,
            index,
            offset,
            sabotaged("iomext"),
            pair,
        )?
        .ok_or_else(|| anyhow::anyhow!("R-INT-OR-MISS: read declined after shape()"));
    }
    if is_foreign(ctx, e) {
        return Ok((exact::lower(ctx, e, exact::Width::I64)?, "false".to_owned()));
    }
    match lane_node(e) {
        LaneNode::Local(id) => {
            let Some(local) = ctx.iom.locals.get(id).cloned() else {
                anyhow::bail!("R-INT-OR-MISS: local {id} has no pair");
            };
            Ok(load_local(ctx, *id, &local))
        }
        LaneNode::Binary(op, left, right) if is_sum(*op) => {
            let (lv, lm) = lower(ctx, left)?;
            let (rv, rm) = lower(ctx, right)?;
            let blk = ctx.block();
            let v = match op {
                BinaryOp::Add => blk.add(I64, &lv, &rv),
                BinaryOp::Sub => blk.sub(I64, &lv, &rv),
                _ => blk.mul(I64, &lv, &rv),
            };
            let miss = if sabotaged("iomadd") {
                "false".to_owned()
            } else {
                or_bits(blk, &lm, &rm)
            };
            Ok((v, miss))
        }
        LaneNode::Binary(op, left, right) => {
            let (lv, lm) = lower(ctx, left)?;
            let (rv, rm) = lower(ctx, right)?;
            let blk = ctx.block();
            let a = to_int32(blk, &lv, &lm);
            let b = to_int32(blk, &rv, &rm);
            let count = |blk: &mut crate::block::LlBlock| blk.and(I32, &b, "31");
            let v = match op {
                BinaryOp::BitAnd => blk.and(I32, &a, &b),
                BinaryOp::BitOr => blk.or(I32, &a, &b),
                BinaryOp::BitXor => blk.xor(I32, &a, &b),
                BinaryOp::Shl => {
                    let c = count(blk);
                    blk.shl(I32, &a, &c)
                }
                BinaryOp::Shr => {
                    let c = count(blk);
                    blk.ashr(I32, &a, &c)
                }
                BinaryOp::UShr => {
                    let c = count(blk);
                    let v = blk.lshr(I32, &a, &c);
                    return Ok((blk.zext(I32, &v, I64), "false".to_owned()));
                }
                _ => anyhow::bail!("R-INT-OR-MISS: operator {op:?} is no node"),
            };
            Ok((blk.sext(I32, &v, I64), "false".to_owned()))
        }
        LaneNode::BitNot(operand) => {
            let (v, m) = lower(ctx, operand)?;
            let blk = ctx.block();
            let a = to_int32(blk, &v, &m);
            let v = blk.xor(I32, &a, "-1");
            Ok((blk.sext(I32, &v, I64), "false".to_owned()))
        }
        LaneNode::Logical(op, left, right) => {
            let (lv, lm) = lower(ctx, left)?;
            let (rv, rm) = lower(ctx, right)?;
            let blk = ctx.block();
            let nonzero = blk.icmp_ne(I64, &lv, "0");
            if *op == LogicalOp::Or {
                // A miss (`undefined`, NaN) is falsy.
                let truthy = if lm == "false" || sabotaged("iomor") {
                    nonzero
                } else {
                    let hit = blk.xor(I1, &lm, "true");
                    blk.and(I1, &nonzero, &hit)
                };
                let v = blk.select(I1, &truthy, I64, &lv, &rv);
                let miss = if rm == "false" {
                    rm
                } else {
                    blk.select(I1, &truthy, I1, "false", &rm)
                };
                Ok((v, miss))
            } else {
                // A miss is falsy: the result is the left side itself.
                let takes_right = if lm == "false" || sabotaged("iomand") {
                    nonzero
                } else {
                    let hit = blk.xor(I1, &lm, "true");
                    blk.and(I1, &nonzero, &hit)
                };
                let v = blk.select(I1, &takes_right, I64, &rv, &lv);
                let miss = if lm == rm {
                    lm
                } else {
                    let lm = if sabotaged("iomand") { "false" } else { &lm };
                    blk.select(I1, &takes_right, I1, &rm, lm)
                };
                Ok((v, miss))
            }
        }
        LaneNode::Other => anyhow::bail!("R-INT-OR-MISS: not a node"),
    }
}

/// `left <op> right` over two nodes, one of them with a leaf of this module:
/// one signed `icmp`, false when either side missed.
pub(crate) fn try_lower_relational(
    ctx: &mut FnCtx<'_>,
    op: CompareOp,
    left: &Expr,
    right: &Expr,
) -> Result<Option<String>> {
    if !enabled() || ctx.iom.depth == 0 {
        return Ok(None);
    }
    if ctx.iom.locals.is_empty() || (!contains_local(ctx, left) && !contains_local(ctx, right)) {
        return Ok(None);
    }
    if shape(ctx, left, true).is_none() || shape(ctx, right, true).is_none() {
        return Ok(None);
    }
    note(ctx, "rel");
    let (lv, lm) = lower(ctx, left)?;
    let (rv, rm) = lower(ctx, right)?;
    let blk = ctx.block();
    let cmp = match op {
        CompareOp::Lt => blk.icmp_slt(I64, &lv, &rv),
        CompareOp::Le => blk.icmp_sle(I64, &lv, &rv),
        CompareOp::Gt => blk.icmp_sgt(I64, &lv, &rv),
        CompareOp::Ge => blk.icmp_sge(I64, &lv, &rv),
        _ => anyhow::bail!("R-INT-OR-MISS: {op:?} is no relational operator"),
    };
    let missed = or_bits(blk, &lm, &rm);
    if missed == "false" || sabotaged("iomrel") {
        return Ok(Some(cmp));
    }
    let hit = blk.xor(I1, &missed, "true");
    Ok(Some(blk.and(I1, &cmp, &hit)))
}

/// R-INT-OR-MISS under a ToInt32 operator: `|ToInt32(v)| < 2^bits` for a
/// local with a pair.
pub(crate) fn local_toint32_bits(ctx: &FnCtx<'_>, e: &Expr) -> Option<u32> {
    let Expr::LocalGet(id) = e else {
        return None;
    };
    ctx.iom.locals.get(id).map(|l| l.bits.min(32))
}

/// ToInt32 of a local with a pair: the low 32 bits, 0 on a miss.
pub(crate) fn lower_local_toint32(ctx: &mut FnCtx<'_>, e: &Expr) -> Result<Option<String>> {
    let Expr::LocalGet(id) = e else {
        return Ok(None);
    };
    let Some(local) = ctx.iom.locals.get(id).cloned() else {
        return Ok(None);
    };
    note(ctx, "toint32");
    let (v, miss) = load_local(ctx, *id, &local);
    Ok(Some(to_int32(ctx.block(), &v, &miss)))
}

/// R-INT-ADD: `|ToInt32(e)| < 2^bits` for a `+`, `-`, `*` (by a positive
/// literal), `||` or `&&` node with an element read or a local with a pair
/// among its leaves, or for an exact integer sum (R-EXACT-SUM).
///
/// The sum is an `i64` below 2^53 ([`shape`] refuses a wider one), so it is
/// the mathematical one and its low 32 bits are ToInt32 of the Number. A miss
/// of ANY operand makes the whole sum NaN, whose ToInt32 is 0: the bits are
/// ORed over the tree and the result is zeroed once, at the top. Which of
/// `undefined` and NaN a miss is does not matter here: both convert to 0.
/// Every leaf is a Number or `undefined` (a string or BigInt is no node), so
/// ToNumeric runs no code and the conversion is not observable.
pub(crate) fn toint32_operand_bits(ctx: &FnCtx<'_>, e: &Expr) -> Option<u32> {
    if !enabled() || !int_add() {
        return None;
    }
    let sum = matches!(e, Expr::Binary { op, .. } if is_sum(*op));
    let select = matches!(
        e,
        Expr::Logical {
            op: LogicalOp::Or | LogicalOp::And,
            ..
        }
    );
    if !sum && !select {
        return None;
    }
    let bits = if contains_own(ctx, e) {
        shape(ctx, e, true)?.bits
    } else {
        exact::sum_bits(ctx, e)?
    };
    Some(bits.min(32))
}

/// [`toint32_operand_bits`], or a local with a pair: a value whose ToInt32
/// an integer element store takes.
pub(crate) fn toint32_value_bits(ctx: &FnCtx<'_>, e: &Expr) -> Option<u32> {
    if !int_add() {
        return None;
    }
    local_toint32_bits(ctx, e).or_else(|| toint32_operand_bits(ctx, e))
}

/// ToInt32 of a node [`toint32_value_bits`] admits.
pub(crate) fn lower_toint32_operand(ctx: &mut FnCtx<'_>, e: &Expr) -> Result<String> {
    note(ctx, "intadd");
    let (v, miss) = lower(ctx, e)?;
    Ok(to_int32(ctx.block(), &v, &miss))
}

/// `PERRY_INT_ADD=0` keeps the double form of such a tree (A/B arm).
fn int_add() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        !matches!(
            std::env::var("PERRY_INT_ADD").as_deref(),
            Ok("0") | Ok("off") | Ok("false")
        )
    })
}

/// A free id for a private binding that carries one value into the
/// binding's own declaration or assignment.
fn carrier_id(ctx: &FnCtx<'_>) -> u32 {
    let mut carrier = u32::MAX - 7;
    while ctx.locals.contains_key(&carrier)
        || ctx
            .scoped_temp_roots
            .iter()
            .any(|(bound, _)| *bound == carrier)
    {
        carrier -= 1;
    }
    carrier
}

/// The pair of `raw`, a value the admission proved an integer below 2^53,
/// `undefined` or NaN, where the tree that made it is no node at this point.
fn derive(ctx: &mut FnCtx<'_>, raw: &str) -> (String, String) {
    let blk = ctx.block();
    let miss = blk.fcmp("uno", raw, raw);
    let number = blk.select(I1, &miss, DOUBLE, "0.0", raw);
    (blk.fptosi(DOUBLE, &number, I64), miss)
}

pub(crate) fn has_pair(ctx: &FnCtx<'_>, id: u32) -> bool {
    ctx.iom.locals.contains_key(&id)
}

/// R-REGION-PAIR: a local with a pair where a loop region starts.
pub(crate) struct Entering {
    pub(crate) v: String,
    /// `None` where the bit is known clear.
    pub(crate) miss: Option<String>,
    /// The interval of `v` while the bit is clear.
    pub(crate) min: i64,
    pub(crate) max: i64,
}

/// The pair of local `id`, read where a loop region starts. While its bit is
/// clear the local is the exact integer `v`, never -0.
pub(crate) fn entering(ctx: &mut FnCtx<'_>, id: u32) -> Option<Entering> {
    let local = ctx.iom.locals.get(&id).cloned()?;
    let most = (1i64 << local.bits.min(53)) - 1;
    note(ctx, "region");
    let (v, miss) = load_local(ctx, id, &local);
    Some(Entering {
        v,
        miss: (miss != "false" && !sabotaged("iomregion")).then_some(miss),
        min: -most,
        max: most,
    })
}

/// A loop region wrote the integer `v` (`i64`, inside the local's bits) to
/// local `id`: its pair is that integer.
pub(crate) fn written_back_integer(ctx: &mut FnCtx<'_>, id: u32, v: &str) {
    let Some(local) = ctx.iom.locals.get(&id).cloned() else {
        return;
    };
    if !sabotaged("iomstale") {
        ctx.block().store(I64, v, &local.v);
        ctx.block().store(I1, "false", &local.miss);
    }
}

/// A loop tier stored the double `v` in `id`'s own slot, not through an
/// assignment this module lowers: at its exit, where it leaves for the
/// ordinary loop, or as the index an ordinary loop resumes at. Store the pair
/// of that value too. `v` is a value of one of the binding's own writes or
/// steps, so it is what [`derive`] takes. No code for a local without a pair.
pub(crate) fn written_back(ctx: &mut FnCtx<'_>, id: u32, v: &str) {
    if sabotaged("iomstale") {
        return;
    }
    let Some(local) = ctx.iom.locals.get(&id).cloned() else {
        return;
    };
    let (value, miss) = derive(ctx, v);
    ctx.block().store(I64, &value, &local.v);
    ctx.block().store(I1, &miss, &local.miss);
}

/// The store of a loop tier into a local's own slot: the Number `v`, and the
/// pair the local may have beside it ([`written_back`]). A tier that writes
/// `slot` directly leaves a pair behind that later reads take.
pub(crate) fn store_number(ctx: &mut FnCtx<'_>, id: u32, v: &str, slot: &str) {
    ctx.block().store(DOUBLE, v, slot);
    written_back(ctx, id, v);
}

/// Store the pair, then `js` into the binding's own slot by its own
/// assignment. Returns the assignment's value.
fn write(
    ctx: &mut FnCtx<'_>,
    id: u32,
    local: &IomLocal,
    v: &str,
    miss: &str,
    js: &str,
) -> Result<String> {
    ctx.block().store(I64, v, &local.v);
    ctx.block().store(I1, miss, &local.miss);
    let slot = ctx.func.alloca_entry(DOUBLE);
    ctx.block().store(DOUBLE, js, &slot);
    let carrier = carrier_id(ctx);
    ctx.locals.insert(carrier, slot);
    ctx.iom.raw_write = true;
    let stored = super::lower_expr(ctx, &Expr::LocalSet(id, Box::new(Expr::LocalGet(carrier))));
    ctx.iom.raw_write = false;
    ctx.locals.remove(&carrier);
    stored
}

/// The expressions this module lowers in a value context: an assignment or
/// update of a local with a pair, and an operator node with a leaf of this
/// module (its JavaScript value).
pub(crate) fn try_lower_expr(ctx: &mut FnCtx<'_>, e: &Expr) -> Result<Option<String>> {
    if ctx.iom.depth == 0
        || !enabled()
        || (ctx.iom.locals.is_empty() && ctx.wpfacts.ta_key_miss.is_empty())
    {
        return Ok(None);
    }
    match e {
        Expr::LocalSet(id, value) if !ctx.iom.raw_write => {
            let Some(local) = ctx.iom.locals.get(id).cloned() else {
                return Ok(None);
            };
            let (v, miss, js) = match shape(ctx, value, true) {
                Some(s) if s.miss != Miss::Mixed => {
                    let (v, miss) = lower(ctx, value)?;
                    let js = to_value(ctx.block(), &v, &miss, s.miss);
                    (v, miss, js)
                }
                _ => {
                    note(ctx, &format!("derived write local {id}"));
                    let raw = super::lower_expr(ctx, value)?;
                    let (v, miss) = derive(ctx, &raw);
                    (v, miss, raw)
                }
            };
            write(ctx, *id, &local, &v, &miss, &js).map(Some)
        }
        Expr::Update { id, op, prefix } if !ctx.iom.raw_write => {
            let Some(local) = ctx.iom.locals.get(id).cloned() else {
                return Ok(None);
            };
            let here = e as *const Expr as usize == local.clear_update;
            if here {
                ctx.iom.clear.push(*id);
            }
            let (v, miss) = load_local(ctx, *id, &local);
            if here {
                ctx.iom.clear.pop();
            }
            let blk = ctx.block();
            let next = if *op == UpdateOp::Increment {
                blk.add(I64, &v, "1")
            } else {
                blk.sub(I64, &v, "1")
            };
            // ToNumeric of a miss is NaN, and so is the sum.
            let old = to_value(blk, &v, &miss, Miss::Nan);
            let new = to_value(blk, &next, &miss, Miss::Nan);
            write(ctx, *id, &local, &next, &miss, &new)?;
            Ok(Some(if *prefix { new } else { old }))
        }
        Expr::Binary { op, .. } if is_sum(*op) || is_bitwise(*op) => value(ctx, e),
        Expr::Unary {
            op: UnaryOp::BitNot,
            ..
        }
        | Expr::Logical {
            op: LogicalOp::Or | LogicalOp::And,
            ..
        } => value(ctx, e),
        _ => Ok(None),
    }
}

/// The shape of the operator node `e` when [`value`] lowers it.
fn value_shape(ctx: &FnCtx<'_>, e: &Expr) -> Option<Shape> {
    // Only a tree over a local with a pair, or over a read whose key is a
    // pair: that read's own lowering makes the key a Number, tests that it
    // is an integer and converts it back. Any other tree of reads alone
    // keeps its own lowering.
    if !contains_local(ctx, e) && !contains_pair_key(ctx, e) {
        return None;
    }
    // A foreign node's own lowering is the caller's next step; [`lower`]
    // would ask for it through `lower_expr`, which asks here again.
    shape(ctx, e, true).filter(|s| s.miss != Miss::Mixed && !is_foreign(ctx, e))
}

/// R-ADD-NUMBER: `PERRY_ADD_NUMBER=0` keeps the tag test and the dynamic arm
/// of a `+` over a pair (A/B arm).
fn add_number() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        !matches!(
            std::env::var("PERRY_ADD_NUMBER").as_deref(),
            Ok("0") | Ok("off") | Ok("false")
        )
    })
}

/// R-ADD-NUMBER: `e` is a read of a local with a pair, or an element read
/// that is a node: a Number or `undefined`, whatever the bit says (a pair is
/// an integer, `undefined` or NaN). Never a string, a BigInt or an object,
/// so `+` over it is a Number addition (13.15.3) as soon as the other
/// operand is such a value or a Number.
pub(crate) fn number_operand(ctx: &FnCtx<'_>, e: &Expr) -> bool {
    if ctx.iom.depth == 0 || !enabled() || !add_number() {
        return false;
    }
    match e {
        Expr::LocalGet(id) => ctx.iom.locals.contains_key(id),
        _ => read_parts(e).is_some() && (shape(ctx, e, true).is_some() || sabotaged("addpair")),
    }
}

/// Negative control `addnum`.
pub(crate) fn number_claim_sabotaged(e: &Expr) -> bool {
    matches!(e, Expr::LocalGet(_)) && sabotaged("addnum")
}

/// `e` is an operator node [`try_lower_expr`] lowers as integers, its value a
/// Number: `+ - *` give NaN on a miss, a bitwise operator never misses.
pub(crate) fn number_node(ctx: &FnCtx<'_>, e: &Expr) -> bool {
    ctx.iom.depth != 0
        && enabled()
        && add_number()
        && !(ctx.iom.locals.is_empty() && ctx.wpfacts.ta_key_miss.is_empty())
        && matches!(e, Expr::Binary { op, .. } if is_sum(*op) || is_bitwise(*op))
        && value_shape(ctx, e).is_some()
}

/// ToNumber of the operand `e` ([`number_operand`]): the integer, or NaN
/// where it missed. `undefined` never enters the addition: its word is a
/// quiet NaN whose payload an IEEE operation would hand on. Check mode tests
/// the JavaScript value the pair stands for. Negative controls: `iomnum` (the
/// bit is dropped), `addpair` (any element read is claimed), `addnum` (any
/// local beside a pair is claimed a Number, `facts_number::operand`).
pub(crate) fn lower_number_operand(ctx: &mut FnCtx<'_>, e: &Expr) -> Result<String> {
    if crate::verify_facts::enabled() || sabotaged("addpair") {
        use super::facts_canonical::{Num, witness};
        let raw = super::lower_expr(ctx, e)?;
        witness(ctx, &raw, Num::NumberOrUndefined, "add operand")?;
        if !matches!(e, Expr::LocalGet(_)) {
            // An element read is lowered once: its value gives the pair.
            let (v, miss) = derive(ctx, &raw);
            let miss = if sabotaged("iomnum") { "false" } else { &miss };
            return Ok(to_value(ctx.block(), &v, miss, Miss::Nan));
        }
    }
    note(ctx, "number operand");
    let (v, miss) = lower(ctx, e)?;
    let miss = if sabotaged("iomnum") { "false" } else { &miss };
    Ok(to_value(ctx.block(), &v, miss, Miss::Nan))
}

fn value(ctx: &mut FnCtx<'_>, e: &Expr) -> Result<Option<String>> {
    let Some(s) = value_shape(ctx, e) else {
        return Ok(None);
    };
    note(ctx, "val");
    let (v, miss) = lower(ctx, e)?;
    Ok(Some(to_value(ctx.block(), &v, &miss, s.miss)))
}

fn refuse(ctx: &FnCtx<'_>, name: &str, id: u32, why: &str) -> Result<bool> {
    note(ctx, &format!("refused local {name} id={id}: {why}"));
    Ok(false)
}

/// `let id = init`: when every write of the binding is a node, lower the
/// declaration with its pair. `false`: nothing was emitted.
pub(crate) fn lower_let(
    ctx: &mut FnCtx<'_>,
    id: u32,
    name: &str,
    init: Option<&Expr>,
    ty: &perry_hir::types::Type,
    mutable: bool,
) -> Result<bool> {
    if !enabled() || ctx.iom.depth == 0 || ctx.iom.raw_write {
        return Ok(false);
    }
    ctx.iom.locals.remove(&id);
    let (Some(init), Some(info)) = (init, ctx.iom.info.get(&id).cloned()) else {
        return Ok(false);
    };
    // Only a declaration that reads an element or a local with a pair, or
    // copies a parameter the facts prove one.
    let param = param_bits(ctx, init).map(|bits| Shape {
        bits,
        miss: Miss::Undef,
    });
    if param.is_none() && !contains_own(ctx, init) {
        return Ok(false);
    }
    // One declaration, and no mention the declaration does not dominate: a
    // `let` / `const` (a read ahead of it throws), or the head of a `for`
    // with every mention inside that statement.
    if info.lets != 1 || !(info.lexical || info.for_head == Some(info.mentions)) {
        return refuse(ctx, name, id, "not one declaration ahead of every mention");
    }
    if let Some(why) = info.excluded {
        return refuse(ctx, name, id, why);
    }
    if ctx.is_async_fn
        || ctx.boxed_vars.contains(&id)
        || ctx.closure_captures.contains_key(&id)
        || ctx.repsel_closure_ref_locals.contains(&id)
        || ctx.module_globals.contains_key(&id)
        || ctx.strings.tdz_seeded.contains(&id)
    {
        return refuse(ctx, name, id, "captured, boxed, global or resumable");
    }
    // A binding another rule already holds as an integer or as a Number
    // keeps that rule. One proven a Number whose every miss is NaN has the
    // pair beside its double where a key reads it: the double is exact at
    // every point, so the Number rules still hold of it.
    let number = ctx.number_by_construction_locals.contains(&id);
    if ctx.i32_counter_slots.contains_key(&id)
        || ctx.i64_local_slots.contains_key(&id)
        || ctx.local_slot_reps.contains_key(&id)
        || ctx.numeric_accumulator_f64_slots.contains_key(&id)
        || (number && !(pair_keys() && info.key_reads))
        || ctx.u8_lane_locals.contains_key(&id)
        || ctx.exact_lane_locals.contains_key(&id)
        || crate::expr::int64_local::admits(ctx, id)
        || crate::expr::exact_local::may_take_int32_slot(ctx, id)
    {
        return refuse(ctx, name, id, "held by another integer or Number rule");
    }
    if info.other_reads && !value_reads() {
        return refuse(ctx, name, id, "read as a value (PERRY_IOM_VALUE_READS=0)");
    }
    let Some(first) = param.or_else(|| shape(ctx, init, true)) else {
        return refuse(ctx, name, id, "initializer is no node");
    };
    if first.miss == Miss::Mixed {
        return refuse(
            ctx,
            name,
            id,
            "copies a local written as undefined and as NaN",
        );
    }
    let (mut bits, mut kind) = (first.bits, first.miss);
    for w in &info.writes {
        // SAFETY: the pointer names an expression of the statement list
        // being lowered, which outlives its own lowering (`list_enter`).
        let value = unsafe { &*(*w as *const Expr) };
        let Some(s) = shape(ctx, value, false) else {
            return refuse(
                ctx,
                name,
                id,
                "a write is no node (or names itself: no trip-count bound)",
            );
        };
        if s.miss == Miss::Mixed {
            return refuse(
                ctx,
                name,
                id,
                "copies a local written as undefined and as NaN",
            );
        }
        bits = bits.max(s.bits);
        kind = join(kind, s.miss);
    }
    let (mut clear_body, mut clear_update) = (0, 0);
    match info.updates.as_slice() {
        [] => {}
        [u] if u.cond != 0 && info.writes.is_empty() => {
            // SAFETY: as above.
            let cond = unsafe { &*(u.cond as *const Expr) };
            let Expr::Compare {
                op, left, right, ..
            } = cond
            else {
                return refuse(ctx, name, id, "update without a relational exit");
            };
            let (bound, upward) = match (left.as_ref(), right.as_ref(), op) {
                (Expr::LocalGet(c), n, CompareOp::Lt | CompareOp::Le) if *c == id => (n, true),
                (Expr::LocalGet(c), n, CompareOp::Gt | CompareOp::Ge) if *c == id => (n, false),
                (n, Expr::LocalGet(c), CompareOp::Gt | CompareOp::Ge) if *c == id => (n, true),
                (n, Expr::LocalGet(c), CompareOp::Lt | CompareOp::Le) if *c == id => (n, false),
                _ => return refuse(ctx, name, id, "update without a relational exit"),
            };
            if upward != u.inc {
                return refuse(ctx, name, id, "update runs away from its bound");
            }
            let Some(n) = shape(ctx, bound, false) else {
                return refuse(ctx, name, id, "loop bound is no node");
            };
            bits = bits.max(n.bits) + 1;
            clear_body = u.body;
            clear_update = u.expr;
        }
        _ => return refuse(ctx, name, id, "update outside a bounded for"),
    }
    if kind == Miss::Never {
        return Ok(false);
    }
    if number && kind != Miss::Nan {
        return refuse(ctx, name, id, "held by another integer or Number rule");
    }
    if bits > 53 {
        return refuse(ctx, name, id, "magnitude may pass 2^53");
    }
    if kind == Miss::Mixed && info.other_reads {
        return refuse(
            ctx,
            name,
            id,
            "written as undefined and as NaN, and read as a value",
        );
    }
    let (v, miss, js) = if param.is_some() {
        let raw = super::lower_expr(ctx, init)?;
        crate::facts_consumed::used();
        let register = match init {
            Expr::LocalGet(p) => ctx.iom.registers.get(p).cloned(),
            _ => None,
        };
        let (mut v, miss) = match register {
            Some(register) => crate::codegen::int_arg::pair(ctx.block(), &register),
            None => derive(ctx, &raw),
        };
        if sabotaged("iomparam") {
            v = ctx.block().add(I64, &v, "1");
        }
        if crate::verify_facts::enabled() {
            // The value is `undefined` or exactly the derived integer.
            let blk = ctx.block();
            let bits = blk.bitcast_double_to_i64(&raw);
            let back = blk.sitofp(I64, &v, DOUBLE);
            let back = blk.bitcast_double_to_i64(&back);
            let number = blk.icmp_eq(I64, &back, &bits);
            let undef = (crate::nanbox::TAG_UNDEFINED as i64).to_string();
            let undef = blk.icmp_eq(I64, &bits, &undef);
            let same = blk.or(I1, &number, &undef);
            super::exact_local::witness_that(ctx, id, &same, &raw);
        }
        (v, miss, raw)
    } else {
        let (v, miss) = lower(ctx, init)?;
        let js = to_value(ctx.block(), &v, &miss, first.miss);
        (v, miss, js)
    };
    let v_slot = ctx.func.alloca_entry(I64);
    ctx.func.entry_allocas_push_store(I64, "0", &v_slot);
    let miss_slot = ctx.func.alloca_entry(I1);
    ctx.func.entry_allocas_push_store(I1, "false", &miss_slot);
    ctx.block().store(I64, &v, &v_slot);
    ctx.block().store(I1, &miss, &miss_slot);
    // The declaration proper, over a private binding that holds the value.
    let slot = ctx.func.alloca_entry(DOUBLE);
    ctx.block().store(DOUBLE, &js, &slot);
    let carrier = carrier_id(ctx);
    ctx.locals.insert(carrier, slot);
    ctx.iom.raw_write = true;
    let declared =
        crate::stmt::lower_let(ctx, id, name, Some(&Expr::LocalGet(carrier)), ty, mutable);
    ctx.iom.raw_write = false;
    ctx.locals.remove(&carrier);
    declared?;
    note(
        ctx,
        &format!(
            "local {name} id={id} bits={bits} miss={kind:?} writes={} counter={}",
            info.writes.len(),
            clear_update != 0
        ),
    );
    ctx.iom.locals.insert(
        id,
        IomLocal {
            v: v_slot,
            miss: miss_slot,
            bits,
            kind,
            clear_body,
            clear_update,
        },
    );
    Ok(true)
}
