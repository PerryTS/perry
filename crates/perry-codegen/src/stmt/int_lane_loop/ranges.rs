//! What one loop proves about its own integers, without a fact from outside.
//!
//! The proof is an induction over iterations. A state gives every local that
//! the loop writes an interval. [`Walk`] runs one iteration on a state and
//! answers an interval for each local at the back edge, or nothing when some
//! operation might leave the exact integers. [`plan`] looks for a state that
//! an iteration maps into itself; that state, tested at the loop's entry,
//! then holds at the head of every iteration.

use std::collections::{BTreeMap, BTreeSet};

use perry_hir::{BinaryOp, CompareOp, Expr, LogicalOp, Stmt, UnaryOp, UpdateOp};

/// Local ids.
type Ids = BTreeSet<u32>;

/// Up to here every integer is a Number, and sums and products of Numbers
/// that stay inside are exact.
const EXACT: i64 = (1 << 53) - 1;
/// Expression nodes beyond which a second copy of the loop is not worth it.
const MAX_NODES: usize = 400;
/// Iterations of the search. Widening reaches [`EXACT`] in far fewer.
const MAX_ROUNDS: usize = 200;
/// The first rounds keep the intervals that the loop's own masks give.
const EXACT_ROUNDS: usize = 6;

/// A closed interval of integers, none of them `-0`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Span {
    pub(super) lo: i64,
    pub(super) hi: i64,
}

impl Span {
    pub(super) const I32: Span = Span {
        lo: i32::MIN as i64,
        hi: i32::MAX as i64,
    };
    const U32: Span = Span {
        lo: 0,
        hi: u32::MAX as i64,
    };
    const LENGTH: Span = Span {
        lo: 0,
        hi: i32::MAX as i64,
    };

    fn new(lo: i64, hi: i64) -> Option<Span> {
        (lo <= hi && lo >= -EXACT && hi <= EXACT).then_some(Span { lo, hi })
    }

    pub(super) fn fits_i32(self) -> bool {
        self.within(Span::I32)
    }

    fn within(self, outer: Span) -> bool {
        self.lo >= outer.lo && self.hi <= outer.hi
    }

    fn join(self, other: Span) -> Span {
        Span {
            lo: self.lo.min(other.lo),
            hi: self.hi.max(other.hi),
        }
    }

    fn has_zero(self) -> bool {
        self.lo <= 0 && self.hi >= 0
    }

    /// The span of `ToInt32` of these integers.
    fn to_int32(self) -> Span {
        if self.fits_i32() { self } else { Span::I32 }
    }

    /// `ToInt32` keeps a span of non-negative int32 values.
    fn is_u31(self) -> bool {
        self.within(Span::LENGTH)
    }
}

/// The right side of the loop's `c < bound`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Bound {
    /// A local that the loop does not write.
    Local(u32),
    /// The length of a receiver.
    Length(u32),
    Literal(i64),
}

/// A loop that the clone can run, and what must hold when it starts.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Plan {
    /// Every local the loop writes, with the interval it stays in.
    pub(super) written: Vec<(u32, Span)>,
    /// Locals the loop reads and never writes: int32 at entry.
    pub(super) inputs: Vec<u32>,
    /// Locals used only as the string of `charCodeAt` or `length`.
    pub(super) receivers: Vec<u32>,
    /// The receivers of `charCodeAt`: at least `bound` long.
    pub(super) indexed: Vec<u32>,
    pub(super) bound: Bound,
    /// The local of every index.
    pub(super) counter: u32,
    /// The copy is the better loop for an ASCII string too. It is not when
    /// the counter has a step of its own and every local stays in 32 bits:
    /// the ordinary loop is integer code then, which can be vectorized. It is
    /// when a read steps the counter (`s.charCodeAt(i++)`), which the ordinary
    /// loop tests at every character, or a local takes more than 32 bits,
    /// which it keeps in a double.
    pub(super) ascii: bool,
}

/// `r.charCodeAt(i)` with `r` a local: `(r, i)`.
fn char_code_read(e: &Expr) -> Option<(u32, &Expr)> {
    let Expr::Call { callee, args, .. } = e else {
        return None;
    };
    let Expr::PropertyGet {
        object, property, ..
    } = callee.as_ref()
    else {
        return None;
    };
    match (object.as_ref(), args.as_slice()) {
        (Expr::LocalGet(receiver), [index]) if property == "charCodeAt" => Some((*receiver, index)),
        _ => None,
    }
}

/// `r.length` with `r` a local.
fn length_read(e: &Expr) -> Option<u32> {
    match e {
        Expr::PropertyGet {
            object, property, ..
        } if property == "length" => match object.as_ref() {
            Expr::LocalGet(receiver) => Some(*receiver),
            _ => None,
        },
        _ => None,
    }
}

/// An exact integer literal that is not `-0`.
fn integer_literal(e: &Expr) -> Option<i64> {
    let n = match e {
        Expr::Integer(n) => *n,
        Expr::Number(f) if f.trunc() == *f && f.abs() <= EXACT as f64 => {
            if *f == 0.0 && f.is_sign_negative() {
                return None;
            }
            *f as i64
        }
        _ => return None,
    };
    (-EXACT..=EXACT).contains(&n).then_some(n)
}

/// One operation of the clone.
pub(super) enum Node<'a> {
    CharCode { receiver: u32, index: &'a Expr },
    Length(u32),
    Literal(i64),
    Read(u32),
    Write(u32, &'a Expr),
    Step { id: u32, op: UpdateOp, prefix: bool },
    Sequence(&'a [Expr]),
    BitNot(&'a Expr),
    Imul(&'a Expr, &'a Expr),
    Binary(BinaryOp, &'a Expr, &'a Expr),
}

/// `e` as an operation of the clone. `None` for anything else, which leaves
/// the loop to its ordinary lowering.
pub(super) fn node(e: &Expr) -> Option<Node<'_>> {
    if let Some((receiver, index)) = char_code_read(e) {
        return Some(Node::CharCode { receiver, index });
    }
    if let Some(receiver) = length_read(e) {
        return Some(Node::Length(receiver));
    }
    if let Some(n) = integer_literal(e) {
        return Some(Node::Literal(n));
    }
    Some(match e {
        Expr::LocalGet(id) => Node::Read(*id),
        Expr::LocalSet(id, value) => Node::Write(*id, value),
        Expr::Update { id, op, prefix } => Node::Step {
            id: *id,
            op: *op,
            prefix: *prefix,
        },
        Expr::Sequence(items) if !items.is_empty() => Node::Sequence(items),
        Expr::Unary {
            op: UnaryOp::BitNot,
            operand,
        } => Node::BitNot(operand),
        Expr::MathImul(left, right) => Node::Imul(left, right),
        Expr::Binary {
            op, left, right, ..
        } => Node::Binary(*op, left, right),
        _ => return None,
    })
}

/// What the loop's text names.
#[derive(Default)]
struct Names {
    reads: Ids,
    written: Ids,
    receivers: Ids,
    indexed: Ids,
    /// The local of every `charCodeAt` index.
    indexes: Ids,
    nodes: usize,
    /// The text of a read steps its index: `s.charCodeAt(i++)`.
    stepped: bool,
}

impl Names {
    /// `None` for an expression that the clone cannot compute.
    fn value(&mut self, e: &Expr) -> Option<()> {
        self.nodes += 1;
        if self.nodes > MAX_NODES {
            return None;
        }
        match node(e)? {
            Node::CharCode { receiver, index } => {
                self.receivers.insert(receiver);
                self.indexed.insert(receiver);
                let id = match index {
                    Expr::LocalGet(id) => id,
                    Expr::Update {
                        id,
                        op: UpdateOp::Increment,
                        prefix: false,
                    } => {
                        self.stepped = true;
                        id
                    }
                    _ => return None,
                };
                self.indexes.insert(*id);
                self.value(index)?;
            }
            Node::Length(receiver) => {
                self.receivers.insert(receiver);
            }
            Node::Literal(_) => {}
            Node::Read(id) => {
                self.reads.insert(id);
            }
            Node::Write(id, value) => {
                self.written.insert(id);
                self.value(value)?;
            }
            Node::Step { id, .. } => {
                self.written.insert(id);
            }
            Node::Sequence(items) => items.iter().try_for_each(|item| self.value(item))?,
            Node::BitNot(operand) => self.value(operand)?,
            Node::Imul(left, right) => {
                self.value(left)?;
                self.value(right)?;
            }
            Node::Binary(op, left, right) => {
                if !matches!(
                    op,
                    BinaryOp::Add
                        | BinaryOp::Sub
                        | BinaryOp::Mul
                        | BinaryOp::BitAnd
                        | BinaryOp::BitOr
                        | BinaryOp::BitXor
                        | BinaryOp::Shl
                        | BinaryOp::Shr
                        | BinaryOp::UShr
                ) {
                    return None;
                }
                self.value(left)?;
                self.value(right)?;
            }
        }
        Some(())
    }

    /// A comparison of values that writes nothing.
    fn test(&mut self, e: &Expr) -> Option<()> {
        match e {
            Expr::Compare { left, right, .. } => {
                let written = std::mem::take(&mut self.written);
                self.value(left)?;
                self.value(right)?;
                let pure = self.written.is_empty();
                self.written = written;
                pure.then_some(())
            }
            Expr::Logical {
                op: LogicalOp::And | LogicalOp::Or,
                left,
                right,
                ..
            } => {
                self.test(left)?;
                self.test(right)
            }
            Expr::Unary {
                op: UnaryOp::Not,
                operand,
            } => self.test(operand),
            _ => None,
        }
    }

    fn stmts(&mut self, stmts: &[Stmt]) -> Option<()> {
        stmts.iter().try_for_each(|stmt| match stmt {
            Stmt::Expr(e) => self.value(e),
            Stmt::If {
                condition,
                then_branch,
                else_branch,
            } => {
                self.test(condition)?;
                self.stmts(then_branch)?;
                self.stmts(else_branch.as_deref().unwrap_or(&[]))
            }
            _ => None,
        })
    }
}

type State = BTreeMap<u32, Span>;

/// One iteration on intervals, in evaluation order.
struct Walk<'p> {
    written: &'p Ids,
    counter: u32,
    state: State,
    /// The counter is still the value that `c < bound` tested.
    fresh: bool,
    /// A local took a value that is neither an int32 nor a uint32.
    wide: bool,
}

impl Walk<'_> {
    fn local(&self, id: u32) -> Span {
        self.state.get(&id).copied().unwrap_or(Span::I32)
    }

    fn set(&mut self, id: u32, span: Span) {
        debug_assert!(self.written.contains(&id));
        self.state.insert(id, span);
        self.fresh &= id != self.counter;
        self.wide |= !span.fits_i32() && !span.within(Span::U32);
    }

    fn value(&mut self, e: &Expr) -> Option<Span> {
        match node(e)? {
            Node::CharCode { index, .. } => {
                // The index is the counter itself or its old value (`Names`).
                if !self.fresh || self.local(self.counter).lo < 0 {
                    return None;
                }
                self.value(index)?;
                // A UTF-16 code unit.
                Span::new(0, 0xffff)
            }
            Node::Length(_) => Some(Span::LENGTH),
            Node::Literal(n) => Span::new(n, n),
            Node::Read(id) => Some(self.local(id)),
            Node::Write(id, value) => {
                let span = self.value(value)?;
                self.set(id, span);
                Some(span)
            }
            Node::Step { id, op, prefix } => {
                let old = self.local(id);
                let step = match op {
                    UpdateOp::Increment => 1,
                    UpdateOp::Decrement => -1,
                };
                let new = Span::new(old.lo + step, old.hi + step)?;
                self.set(id, new);
                Some(if prefix { new } else { old })
            }
            Node::Sequence(items) => {
                let mut last = None;
                for item in items {
                    last = Some(self.value(item)?);
                }
                last
            }
            Node::BitNot(operand) => {
                let v = self.value(operand)?.to_int32();
                Span::new(!v.hi, !v.lo)
            }
            Node::Imul(left, right) => {
                self.value(left)?;
                self.value(right)?;
                Some(Span::I32)
            }
            Node::Binary(op, left, right) => {
                let l = self.value(left)?;
                let r = self.value(right)?;
                binary(op, l, r)
            }
        }
    }

    fn test(&mut self, e: &Expr) -> Option<()> {
        match e {
            Expr::Logical { left, right, .. } => {
                self.test(left)?;
                self.test(right)
            }
            Expr::Compare { left, right, .. } => {
                self.value(left)?;
                self.value(right)?;
                Some(())
            }
            Expr::Unary { operand, .. } => self.test(operand),
            _ => None,
        }
    }

    fn stmts(&mut self, stmts: &[Stmt]) -> Option<()> {
        for stmt in stmts {
            match stmt {
                Stmt::Expr(e) => {
                    self.value(e)?;
                }
                Stmt::If {
                    condition,
                    then_branch,
                    else_branch,
                } => {
                    self.test(condition)?;
                    let before = (self.state.clone(), self.fresh);
                    self.stmts(then_branch)?;
                    let after = std::mem::replace(&mut self.state, before.0);
                    let fresh = std::mem::replace(&mut self.fresh, before.1);
                    self.stmts(else_branch.as_deref().unwrap_or(&[]))?;
                    self.fresh &= fresh;
                    self.state = join(&self.state, &after);
                }
                _ => return None,
            }
        }
        Some(())
    }
}

fn join(a: &State, b: &State) -> State {
    a.iter().map(|(id, span)| (*id, span.join(b[id]))).collect()
}

fn binary(op: BinaryOp, l: Span, r: Span) -> Option<Span> {
    match op {
        BinaryOp::Add => return Span::new(l.lo + r.lo, l.hi + r.hi),
        BinaryOp::Sub => return Span::new(l.lo - r.hi, l.hi - r.lo),
        BinaryOp::Mul => {
            // `0 * -1` is `-0`, which no integer holds.
            if (l.has_zero() && r.lo < 0) || (r.has_zero() && l.lo < 0) {
                return None;
            }
            let ends = [
                l.lo.checked_mul(r.lo)?,
                l.lo.checked_mul(r.hi)?,
                l.hi.checked_mul(r.lo)?,
                l.hi.checked_mul(r.hi)?,
            ];
            return Span::new(*ends.iter().min()?, *ends.iter().max()?);
        }
        _ => {}
    }
    let shift = (r.lo == r.hi).then_some((r.lo & 31) as u32);
    let (l, r) = (l.to_int32(), r.to_int32());
    match op {
        // A non-negative operand clears the sign and bounds the result.
        BinaryOp::BitAnd => match (l.is_u31(), r.is_u31()) {
            (true, true) => Span::new(0, l.hi.min(r.hi)),
            (true, false) => Span::new(0, l.hi),
            (false, true) => Span::new(0, r.hi),
            (false, false) => Some(Span::I32),
        },
        BinaryOp::BitOr | BinaryOp::BitXor => {
            if l.is_u31() && r.is_u31() {
                Span::new(0, ones(l.hi.max(r.hi)))
            } else {
                Some(Span::I32)
            }
        }
        BinaryOp::Shl => Some(match shift {
            Some(k) => Span {
                lo: l.lo << k,
                hi: l.hi << k,
            }
            .to_int32(),
            None => Span::I32,
        }),
        BinaryOp::Shr => Some(match shift {
            Some(k) => Span {
                lo: l.lo >> k,
                hi: l.hi >> k,
            },
            None => Span::I32,
        }),
        BinaryOp::UShr => Some(match shift {
            Some(k) if l.is_u31() => Span {
                lo: l.lo >> k,
                hi: l.hi >> k,
            },
            Some(k) => Span {
                lo: 0,
                hi: i64::from(u32::MAX) >> k,
            },
            None => Span {
                lo: 0,
                hi: i64::from(u32::MAX),
            },
        }),
        _ => None,
    }
}

/// The least `2^k - 1` that is at least `n`, for `n >= 0`.
fn ones(n: i64) -> i64 {
    if n == 0 {
        0
    } else {
        i64::MAX >> (n.leading_zeros() - 1)
    }
}

/// An end that still moves goes to the next power of two, so the search ends.
fn widen(old: Span, new: Span) -> Option<Span> {
    let lo = if new.lo < old.lo {
        !ones(!new.lo.min(-1))
    } else {
        new.lo
    };
    let hi = if new.hi > old.hi {
        ones(new.hi.max(0))
    } else {
        new.hi
    };
    Span::new(lo, hi)
}

pub(super) fn plan(condition: &Expr, update: Option<&Expr>, body: &[Stmt]) -> Option<Plan> {
    let Expr::Compare {
        op: CompareOp::Lt,
        left,
        right,
        ..
    } = condition
    else {
        return None;
    };
    let Expr::LocalGet(counter) = left.as_ref() else {
        return None;
    };
    let mut names = Names::default();
    names.test(condition)?;
    names.stmts(body)?;
    if let Some(update) = update {
        names.value(update)?;
    }
    let bound = if let Expr::LocalGet(id) = right.as_ref() {
        Bound::Local(*id)
    } else if let Some(receiver) = length_read(right) {
        Bound::Length(receiver)
    } else {
        Bound::Literal(integer_literal(right)?)
    };
    let steady = match bound {
        Bound::Local(id) => !names.written.contains(&id),
        Bound::Length(_) => true,
        Bound::Literal(n) => (1..=i64::from(i32::MAX)).contains(&n),
    };
    // A string is only a receiver, and only the counter is an index.
    let separate = names
        .receivers
        .iter()
        .all(|id| !names.reads.contains(id) && !names.written.contains(id));
    // Whether a step of the counter is a statement or the loop's update.
    let steps = |e: &Expr| matches!(e, Expr::Update { id, .. } if id == counter);
    let own_step = update.is_some_and(steps)
        || body
            .iter()
            .any(|stmt| matches!(stmt, Stmt::Expr(e) if steps(e)));
    // A loop that reads no character is left alone: its copy was no faster.
    if !steady
        || !separate
        || names.indexed.is_empty()
        || !names.written.contains(counter)
        || names.indexes.iter().any(|id| id != counter)
    {
        return None;
    }
    let below = match bound {
        Bound::Literal(n) => n - 1,
        _ => i64::from(i32::MAX) - 1,
    };
    let mut head: State = names
        .written
        .iter()
        .map(|id| (*id, Span { lo: 0, hi: 0 }))
        .collect();
    for round in 0..MAX_ROUNDS {
        let mut walk = Walk {
            written: &names.written,
            counter: *counter,
            state: head.clone(),
            fresh: true,
            wide: false,
        };
        // The body runs only where `c < bound` held.
        let tested = walk.local(*counter);
        let tested = Span::new(tested.lo, tested.hi.min(below))?;
        walk.state.insert(*counter, tested);
        walk.stmts(body)?;
        if let Some(update) = update {
            walk.value(update)?;
        }
        let mut next = join(&head, &walk.state);
        if next == head {
            let written: Vec<(u32, Span)> = head.into_iter().collect();
            let inputs = names.reads.difference(&names.written).copied().collect();
            return Some(Plan {
                written,
                inputs,
                receivers: names.receivers.into_iter().collect(),
                indexed: names.indexed.into_iter().collect(),
                bound,
                counter: *counter,
                ascii: !own_step || names.stepped || walk.wide,
            });
        }
        if round >= EXACT_ROUNDS {
            for (id, span) in next.iter_mut() {
                *span = widen(head[id], *span)?;
            }
        }
        head = next;
    }
    None
}

#[cfg(test)]
#[path = "ranges_tests.rs"]
mod tests;
