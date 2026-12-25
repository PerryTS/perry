//! Sums in loops. `sum += value` leaves the integers a double holds exactly
//! only after enough rounds. Where the loops around it end before that, `sum`
//! stays in an integer register, which LLVM can vectorize.

use anyhow::Result;
use std::collections::HashMap;

use super::body::Body;
use super::expr::Use;
use super::ir::BinaryOp as Op;
use super::number::{self, Kind, Range, Typed};
use crate::types::LocalId;
use crate::{BinaryOp, CompareOp, Expr, LogicalOp, UpdateOp};

#[derive(Default)]
pub(super) struct Sums {
    /// How many jump targets were open where a local was declared.
    pub depths: HashMap<LocalId, usize>,
    /// What a local is set to other than by adding to it.
    starts: HashMap<LocalId, Range>,
    /// The most that this pass has seen added since the last such value.
    added: HashMap<LocalId, Range>,
}

impl Sums {
    pub(super) fn start_pass(&mut self) {
        self.added.clear();
    }

    pub(super) fn start(&mut self, id: LocalId, range: Range) {
        let all = self.starts.entry(id).or_insert(range);
        *all = all.join(range);
    }

    /// The values a local can have, as far as this pass knows.
    fn all(&self, id: LocalId) -> Option<Range> {
        let (start, added) = (self.starts.get(&id)?, self.added.get(&id)?);
        let all = Range::new(
            start.lo.checked_add(added.lo)?,
            start.hi.checked_add(added.hi)?,
        );
        Some(all.join(*start)).filter(|all| all.is_in(Range::UNIQUE))
    }
}

/// The local a loop moves by the same amount each round, and that amount.
fn step(update: &Expr) -> Option<(LocalId, i128)> {
    match update {
        Expr::Update { id, op, .. } => Some((*id, if *op == UpdateOp::Increment { 1 } else { -1 })),
        Expr::LocalSet(id, value) => match &**value {
            Expr::Binary {
                op, left, right, ..
            } => match (op, &**left, &**right) {
                (BinaryOp::Add, Expr::LocalGet(from), Expr::Integer(by)) if from == id => {
                    Some((*id, *by as i128))
                }
                (BinaryOp::Sub, Expr::LocalGet(from), Expr::Integer(by)) if from == id => {
                    Some((*id, -(*by as i128)))
                }
                _ => None,
            },
            _ => None,
        },
        _ => None,
    }
}

impl Body<'_> {
    /// The most rounds a loop takes. Its body does not set `step.0`, which has
    /// a value of `from` before the first round.
    pub(super) fn rounds(
        &mut self,
        test: &Expr,
        (id, by): (LocalId, i128),
        from: Range,
    ) -> Result<Option<i128>> {
        match test {
            Expr::Logical {
                op: LogicalOp::And,
                left,
                right,
                ..
            } => match self.rounds(left, (id, by), from)? {
                None => self.rounds(right, (id, by), from),
                rounds => Ok(rounds),
            },
            Expr::Compare {
                op, left, right, ..
            } if matches!(&**left, Expr::LocalGet(other) if *other == id) => {
                let Some(limit) = self.range_of(right)? else {
                    return Ok(None);
                };
                let way = match op {
                    CompareOp::Lt if by > 0 => limit.hi - 1 - from.lo,
                    CompareOp::Le if by > 0 => limit.hi - from.lo,
                    CompareOp::Gt if by < 0 => from.hi - 1 - limit.lo,
                    CompareOp::Ge if by < 0 => from.hi - limit.lo,
                    _ => return Ok(None),
                };
                Ok(Some(if way < 0 { 0 } else { way / by.abs() + 1 }))
            }
            _ => Ok(None),
        }
    }

    /// The step of a loop and the values its local starts with.
    pub(super) fn first_round(&self, update: Option<&Expr>) -> Option<((LocalId, i128), Range)> {
        let (id, by) = step(update?).filter(|(_, by)| *by != 0)?;
        let Some(Kind::Int(all)) = self.kinds.get(&id) else {
            return None;
        };
        let from = self.facts.get(&id).map_or(*all, |known| all.meet(*known));
        Some(((id, by), from))
    }

    /// `id = id + value` or `id = id - value` for a local without a declared
    /// type whose sum stays exact; `None` for anything else.
    pub(super) fn add_to(&mut self, id: LocalId, value: &Expr) -> Result<Option<Typed>> {
        let Expr::Binary {
            op: op @ (BinaryOp::Add | BinaryOp::Sub),
            left,
            right,
            byte_offset,
        } = value
        else {
            return Ok(None);
        };
        let is_sum = matches!(&**left, Expr::LocalGet(from) if *from == id);
        if !is_sum || !matches!(self.kinds.get(&id), Some(Kind::Int(_))) {
            return Ok(None);
        }
        let Some(rounds) = self.rounds_since(id) else {
            return Ok(None);
        };
        let mut is_used = false;
        crate::tdz_check::for_each_expr_in(right, &mut |expr| {
            is_used |= matches!(
                expr,
                Expr::LocalGet(other) | Expr::LocalSet(other, _) | Expr::Update { id: other, .. }
                    if *other == id
            );
        });
        if is_used || self.is_big(right) {
            return Ok(None);
        }
        self.at = *byte_offset;
        let added = self.expr(right, Use::Exact)?;
        self.at = *byte_offset;
        let Kind::Int(range) = added.kind else {
            return Ok(None);
        };
        let (op, range) = match op {
            BinaryOp::Add => (Op::Add, range),
            _ => (Op::Sub, Range::new(-range.hi, -range.lo)),
        };
        let most = |value: i128| value.checked_mul(rounds);
        let (Some(lo), Some(hi)) = (most(range.lo.min(0)), most(range.hi.max(0))) else {
            return Ok(None);
        };
        let before = self.sums.added.get(&id).copied();
        let before = before.unwrap_or(Range::new(0, 0));
        let (Some(lo), Some(hi)) = (before.lo.checked_add(lo), before.hi.checked_add(hi)) else {
            return Ok(None);
        };
        self.sums.added.insert(id, Range::new(lo, hi));
        let Some(all) = self.sums.all(id) else {
            return Ok(None);
        };
        let Kind::Int(all) = self.grow(id, Kind::Int(all), false)? else {
            return Ok(None);
        };
        let old = self.read(id)?;
        Ok(number::trusted_arithmetic(op, old, added, all, false))
    }

    /// Lets the kinds of all sums hold what this pass has found.
    pub(super) fn finish_sums(&mut self) -> Result<()> {
        let ids: Vec<LocalId> = self.sums.added.keys().copied().collect();
        for id in ids {
            let kind = self.sums.all(id).map_or(Kind::Float, Kind::Int);
            if self.kinds.get(&id) != Some(&Kind::Float) {
                self.grow(id, kind, false)?;
            }
        }
        Ok(())
    }

    /// The most rounds of the loops between a local's declaration and here.
    fn rounds_since(&self, id: LocalId) -> Option<i128> {
        let depth = *self.sums.depths.get(&id)?;
        let loops = self.jumps[depth..].iter().filter(|jump| jump.is_loop);
        loops
            .map(|jump| jump.rounds)
            .try_fold(1i128, |all, rounds| all.checked_mul(rounds?))
    }
}
