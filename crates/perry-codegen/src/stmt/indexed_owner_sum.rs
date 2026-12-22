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
    /// `const` locals of the body with their integer ranges.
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

impl Walk<'_> {
    /// An interval holding every value of `e`, all of them integers below
    /// 2^53 in magnitude; `None` when that is not known.
    fn range(&self, e: &Expr) -> Option<(f64, f64)> {
        let known = |r: (f64, f64)| (r.0 > -SAFE && r.1 < SAFE).then_some(r);
        match e {
            Expr::Integer(n) => known((*n as f64, *n as f64)),
            Expr::Number(n) if n.fract() == 0.0 => known((*n, *n)),
            Expr::IndexGet { object, .. }
            | Expr::Uint8ArrayGet { array: object, .. }
            | Expr::BufferIndexGet { buffer: object, .. } => {
                let Expr::LocalGet(id) = object.as_ref() else {
                    return None;
                };
                let root = self.p.aliases.get(id).unwrap_or(id);
                element_range(*self.p.arrays.get(root)?)
            }
            Expr::LocalGet(id) => match self.p.nested.get(id) {
                Some(n) => Some((0.0, (*n as f64 - 1.0).max(0.0))),
                None if *id == self.p.counter => Some((0.0, f64::from(i32::MAX))),
                None => self.ranges.get(id).copied(),
            },
            Expr::Binary {
                op, left, right, ..
            } => match op {
                BinaryOp::BitAnd
                | BinaryOp::BitOr
                | BinaryOp::BitXor
                | BinaryOp::Shl
                | BinaryOp::Shr => Some(match static_window(e) {
                    Some((lo, hi)) => (lo as f64, hi as f64),
                    None => (f64::from(i32::MIN), f64::from(i32::MAX)),
                }),
                BinaryOp::UShr => Some((0.0, f64::from(u32::MAX))),
                BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul => {
                    let (a, b) = self.range(left)?;
                    let (c, d) = self.range(right)?;
                    known(match op {
                        BinaryOp::Add => (a + c, b + d),
                        BinaryOp::Sub => (a - d, b - c),
                        _ => {
                            let v = [a * c, a * d, b * c, b * d];
                            (
                                v.iter().copied().fold(f64::INFINITY, f64::min),
                                v.iter().copied().fold(f64::NEG_INFINITY, f64::max),
                            )
                        }
                    })
                }
                _ => None,
            },
            Expr::Unary {
                op: UnaryOp::BitNot,
                ..
            } => Some((f64::from(i32::MIN), f64::from(i32::MAX))),
            Expr::Conditional {
                then_expr,
                else_expr,
                ..
            } => {
                let (a, b) = self.range(then_expr)?;
                let (c, d) = self.range(else_expr)?;
                Some((a.min(c), b.max(d)))
            }
            _ => None,
        }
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
                    if !*mutable {
                        if let Some(r) = self.range(init) {
                            self.ranges.insert(*id, r);
                        }
                    } else if let Expr::Integer(n) = init {
                        let trips = self.trips;
                        self.sums.insert(
                            *id,
                            Sum {
                                min: *n as f64,
                                max: *n as f64,
                                trips,
                            },
                        );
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
                && !p.writes.contains(id)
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
