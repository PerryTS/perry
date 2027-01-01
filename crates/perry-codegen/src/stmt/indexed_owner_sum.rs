//! R-REGION-SUM: a scalar an indexed-owner region sums integers into, held as
//! an exact i64.
//!
//! `let acc = 0; for (let j = 0; j < 1024; j++) if (a[j] > t) acc += a[j];`
//! adds in double, one element after the other: LLVM may not reorder a strict
//! `fadd`. When every value `acc` can hold is an integer below 2^53 in
//! magnitude, each double addition is exact and equals the i64 one, which it
//! may. [`sums`] proves that from the source alone: the binding is declared
//! in the region's body with an integer literal, every write adds an integer
//! of a known range to it or subtracts one, and the ranges times the trips of
//! the fixed-bound loops between the declaration and the write stay below
//! 2^53. Such a sum is never `-0`: it starts at `+0` or an integer, and `x +
//! y` rounds to `-0` only for two zeros of negative sign.
use super::*;

/// Doubles are exact integers up to here.
const SAFE: f64 = (1u64 << 53) as f64;

/// `PERRY_REGION_SUM=0` keeps every such sum a double.
fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| super::switch_on("PERRY_REGION_SUM"))
}

/// `value` as `id + e`, `e + id` or `id - e`: `e` and whether it is added.
fn step(id: u32, value: &Expr) -> Option<(&Expr, bool)> {
    let own = |e: &Expr| matches!(e, Expr::LocalGet(l) if *l == id);
    match value {
        Expr::Binary {
            op: BinaryOp::Add,
            left,
            right,
            ..
        } if own(left) => Some((right, true)),
        Expr::Binary {
            op: BinaryOp::Add,
            left,
            right,
            ..
        } if own(right) => Some((left, true)),
        Expr::Binary {
            op: BinaryOp::Sub,
            left,
            right,
            ..
        } if own(left) => Some((right, false)),
        _ => None,
    }
}

struct Sum {
    min: f64,
    max: f64,
    /// Trips of the loops enclosing the declaration.
    trips: f64,
}

struct Walk<'a> {
    p: &'a Plan,
    sums: BTreeMap<u32, Sum>,
    refused: BTreeSet<u32>,
    /// Locals of the body that keep one value, with their integer ranges.
    ranges: BTreeMap<u32, (f64, f64)>,
    trips: f64,
}

/// The integer range of `kind`'s elements; `None` where an element may be
/// fractional or a BigInt.
fn element_range(kind: u8) -> Option<(f64, f64)> {
    Some(match kind {
        0 => (-128.0, 127.0),
        1 | 8 => (0.0, 255.0),
        2 => (-32768.0, 32767.0),
        3 => (0.0, 65535.0),
        4 => (f64::from(i32::MIN), f64::from(i32::MAX)),
        5 => (0.0, f64::from(u32::MAX)),
        _ => return None,
    })
}

/// The forms of an added value whose range [`Walk::range`] knows.
enum Term<'a> {
    /// An integer in this interval.
    Within(f64, f64),
    Add(&'a Expr, &'a Expr),
    Sub(&'a Expr, &'a Expr),
    Mul(&'a Expr, &'a Expr),
    /// One of the two.
    Either(&'a Expr, &'a Expr),
}

const INT32: Term<'static> = Term::Within(i32::MIN as f64, i32::MAX as f64);
const UINT32: Term<'static> = Term::Within(0.0, u32::MAX as f64);

impl Walk<'_> {
    /// The form of `e`; `None` for a value that may not be an integer or
    /// whose range is not known.
    fn term<'a>(&self, e: &'a Expr) -> Option<Term<'a>> {
        if let Some(a) = self.p.view_read(e) {
            // The integer kinds have the codes of the typed-array kinds.
            let (lo, hi) = element_range(a.kind as u8)?;
            return Some(Term::Within(lo, hi));
        }
        Some(match e {
            Expr::Integer(n) => Term::Within(*n as f64, *n as f64),
            Expr::Number(n) if n.fract() == 0.0 => Term::Within(*n, *n),
            Expr::IndexGet { object, .. }
            | Expr::Uint8ArrayGet { array: object, .. }
            | Expr::BufferIndexGet { buffer: object, .. } => {
                let Expr::LocalGet(id) = object.as_ref() else {
                    return None;
                };
                let root = self.p.aliases.get(id).unwrap_or(id);
                let (lo, hi) = element_range(*self.p.arrays.get(root)?)?;
                Term::Within(lo, hi)
            }
            Expr::LocalGet(id) => {
                let (lo, hi) = match self.p.nested.get(id) {
                    Some(n) => (0.0, (*n as f64 - 1.0).max(0.0)),
                    None if *id == self.p.counter => (0.0, f64::from(i32::MAX)),
                    None => *self.ranges.get(id)?,
                };
                Term::Within(lo, hi)
            }
            Expr::Binary {
                op, left, right, ..
            } => match op {
                BinaryOp::BitAnd
                | BinaryOp::BitOr
                | BinaryOp::BitXor
                | BinaryOp::Shl
                | BinaryOp::Shr => match static_window(e) {
                    Some((lo, hi)) => Term::Within(lo as f64, hi as f64),
                    None => INT32,
                },
                BinaryOp::UShr => UINT32,
                BinaryOp::Add => Term::Add(left, right),
                BinaryOp::Sub => Term::Sub(left, right),
                BinaryOp::Mul => Term::Mul(left, right),
                BinaryOp::Div | BinaryOp::Mod | BinaryOp::Pow => return None,
            },
            Expr::MathImul(..)
            | Expr::Unary {
                op: UnaryOp::BitNot,
                ..
            } => INT32,
            Expr::Conditional {
                then_expr,
                else_expr,
                ..
            } => Term::Either(then_expr, else_expr),
            _ => return None,
        })
    }

    /// An interval holding every value of `e`, all of them integers below
    /// 2^53 in magnitude; `None` when that is not known.
    fn range(&self, e: &Expr) -> Option<(f64, f64)> {
        let both = |l: &Expr, r: &Expr| self.range(l).zip(self.range(r));
        let (lo, hi) = match self.term(e)? {
            Term::Within(lo, hi) => (lo, hi),
            Term::Add(l, r) => {
                let ((a, b), (c, d)) = both(l, r)?;
                (a + c, b + d)
            }
            Term::Sub(l, r) => {
                let ((a, b), (c, d)) = both(l, r)?;
                (a - d, b - c)
            }
            Term::Mul(l, r) => {
                let ((a, b), (c, d)) = both(l, r)?;
                let v = [a * c, a * d, b * c, b * d];
                (
                    v.iter().copied().fold(f64::INFINITY, f64::min),
                    v.iter().copied().fold(f64::NEG_INFINITY, f64::max),
                )
            }
            Term::Either(l, r) => {
                let ((a, b), (c, d)) = both(l, r)?;
                (a.min(c), b.max(d))
            }
        };
        (lo > -SAFE && hi < SAFE).then_some((lo, hi))
    }

    fn write(&mut self, id: u32, delta: Option<(f64, f64)>) {
        let trips = self.trips;
        match (self.sums.get_mut(&id), delta) {
            (Some(sum), Some((lo, hi))) => {
                let trips = trips / sum.trips;
                sum.min += lo.min(0.0) * trips;
                sum.max += hi.max(0.0) * trips;
            }
            _ => {
                self.refused.insert(id);
            }
        }
    }

    fn body(&mut self, body: &[Stmt]) {
        for stmt in body {
            match stmt {
                Stmt::Let {
                    id,
                    init: Some(init),
                    mutable,
                    ..
                } => {
                    if !*mutable || self.p.fixed.contains(id) {
                        if let Some(r) = self.range(init) {
                            self.ranges.insert(*id, r);
                        }
                    } else if let Expr::Integer(n) = init {
                        let trips = self.trips;
                        // A `var` declared twice starts over: not one sum.
                        let again = self.sums.insert(
                            *id,
                            Sum {
                                min: *n as f64,
                                max: *n as f64,
                                trips,
                            },
                        );
                        if again.is_some() {
                            self.refused.insert(*id);
                        }
                    } else {
                        self.refused.insert(*id);
                    }
                }
                Stmt::Expr(Expr::Update { id, op, .. }) => {
                    let by = if matches!(op, UpdateOp::Increment) {
                        1.0
                    } else {
                        -1.0
                    };
                    self.write(*id, Some((by, by)));
                }
                Stmt::Expr(Expr::LocalSet(id, value)) => {
                    let delta = step(*id, value).and_then(|(e, added)| {
                        let (lo, hi) = self.range(e)?;
                        Some(if added { (lo, hi) } else { (-hi, -lo) })
                    });
                    self.write(*id, delta);
                }
                Stmt::If {
                    then_branch,
                    else_branch,
                    ..
                } => {
                    // Both arms count: an upper bound of either.
                    self.body(then_branch);
                    if let Some(b) = else_branch {
                        self.body(b);
                    }
                }
                Stmt::For {
                    init: Some(init),
                    body,
                    ..
                } => {
                    let Stmt::Let { id, .. } = init.as_ref() else {
                        continue;
                    };
                    let outer = self.trips;
                    self.trips *= self.p.nested.get(id).map_or(f64::INFINITY, |n| *n as f64);
                    self.body(body);
                    self.trips = outer;
                }
                _ => {}
            }
        }
    }
}

/// The body's scalars held as exact i64 sums, with the interval their every
/// value lies in. The region's grammar ([`Plan::body`]) admits no other
/// statement that writes a scalar.
pub(super) fn sums(p: &Plan, body: &[Stmt]) -> BTreeMap<u32, (f64, f64)> {
    if !enabled() || p.carried.is_empty() {
        return BTreeMap::new();
    }
    let mut walk = Walk {
        p,
        sums: BTreeMap::new(),
        refused: BTreeSet::new(),
        ranges: BTreeMap::new(),
        trips: 1.0,
    };
    walk.body(body);
    let Walk { sums, refused, .. } = walk;
    sums.into_iter()
        .filter(|(id, sum)| {
            p.carried.contains(id)
                && (!p.writes.contains(id) || (super::nested_vars() && p.vars.contains(id)))
                && !refused.contains(id)
                && sum.min > -SAFE
                && sum.max < SAFE
        })
        .map(|(id, sum)| (id, (sum.min, sum.max)))
        .collect()
}

/// The new value of the sum `id`: its i64 plus or minus the added integer.
/// `None` for any other scalar.
pub(super) fn add(
    ctx: &mut FnCtx<'_>,
    p: &Plan,
    id: u32,
    value: &Expr,
    values: &mut BTreeMap<u32, Number>,
    storage: &BTreeMap<u32, Storage>,
) -> Option<Number> {
    let (min, max) = *p.sums.get(&id)?;
    let (e, added) = step(id, value)?;
    let by = numeric(ctx, p, e, values, storage).wide(ctx);
    let old = values[&id].wide(ctx);
    let wide = if added {
        ctx.block().add(I64, &old, &by)
    } else {
        ctx.block().sub(I64, &old, &by)
    };
    let low = ctx.block().trunc(I64, &wide, I32);
    Some(Number::Wide {
        wide,
        low,
        min,
        max,
    })
}

/// The scalars of the region whose `acc += bytes[i]` may be reordered, a sum
/// of integers that stays exact (`collectors/loop_bounded_i32.rs`). That bound
/// takes a declaration for the array's kind, so every byte read of the region
/// must be of an array it admits as bytes, and [`admit_byte_sums`] tests what
/// the reads before the region left in `acc`. A region without an entry test
/// (`proof_only`) keeps the sums that need none.
pub(super) fn byte_sums(
    ctx: &FnCtx<'_>,
    p: &Plan,
    body: &[Stmt],
    proof_only: bool,
) -> BTreeSet<u32> {
    let mut bytes = true;
    perry_hir::tdz_check::for_each_stmts_expr(body, &mut |e| {
        if let Some(Expr::LocalGet(id)) = crate::collectors::byte_receiver(e) {
            let kind = p.arrays.get(p.aliases.get(id).unwrap_or(id));
            bytes &= kind.is_some_and(|k| crate::expr::typed_element::is_unsigned_byte(*k));
        }
    });
    let bounded = ctx.native_facts.reassociable_f64_accumulators();
    p.writes
        .union(&p.carried)
        .filter(|id| bytes && bounded.contains_key(id))
        .filter(|id| !proof_only || crate::expr::binary::byte_sum_is_proven(ctx, **id))
        .copied()
        .collect()
}

/// Each of [`byte_sums`] enters the region as an integer that what the region
/// adds keeps below 2^53, or the original loop runs.
pub(super) fn admit_byte_sums(
    ctx: &mut FnCtx<'_>,
    p: &Plan,
    values: &BTreeMap<u32, Number>,
    slow: &str,
) {
    for id in &p.byte_sums {
        let Some(start) = values.get(id) else {
            continue;
        };
        if crate::expr::binary::byte_sum_is_proven(ctx, *id) {
            continue;
        }
        let v = start.f64(ctx);
        let limit = crate::nanbox::double_literal(crate::collectors::REASSOC_LIMIT as f64);
        let blk = ctx.block();
        let size = blk.call(DOUBLE, "llvm.fabs.f64", &[(DOUBLE, &v)]);
        let small = blk.fcmp("ole", &size, &limit);
        let floor = blk.call(DOUBLE, "llvm.floor.f64", &[(DOUBLE, &v)]);
        let whole = blk.fcmp("oeq", &floor, &v);
        let exact = blk.and(I1, &small, &whole);
        branch_guard(ctx, &exact, slow);
    }
}
