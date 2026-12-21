//! BigInt values that fit 64 bits (`expr::bigint64`): the interval proof,
//! shared by the codegen lowering and the local admission below.
//!
//! [`fit`] answers "every evaluation of this expression that completes
//! yields a BigInt inside this interval, and the interval lies in one of the
//! two 64-bit carriers" (`[0, 2^64)` read unsigned, `[-2^63, 2^63)` read
//! signed). [`wraps`] answers the weaker "the low 64 bits of the exact value
//! are computable by wrapping `i64` arithmetic over the operands' low 64
//! bits": `+ - * & | ^`, `-`, `~` and `<<` by a small literal commute with
//! reduction mod 2^64, so `BigInt.asUintN(64, a * b)` needs only that `a * b`
//! wraps, not that the product fits.
//!
//! Leaves are the shapes that yield a BigInt without running user code:
//! literals, `BigInt(n)` of an integral Number ([`Env::int_number`]), the
//! `asUintN`/`asIntN` statics, and locals the environment holds (a 64-bit
//! slot). Every operator over such leaves is BigInt-only, so no `TypeError`
//! for mixing and no `RangeError` can arise; the leaves' own operands are
//! lowered generically, in order, and keep their effects.
//!
//! [`collect`] admits a function's local to a 64-bit slot when every write
//! (its `let` initializer and every assignment) [`fit`]s under the others'
//! admissions: an optimistic fixed point over the three carrier kinds. A
//! local read before its write, updated by `++`, bound by `catch`, captured
//! by a closure or named by an expression that takes a binding (a push
//! target) is never admitted.

use std::collections::{HashMap, HashSet};

use perry_hir::{BinaryOp, Expr, Stmt, UnaryOp};

const I64_MIN: i128 = i64::MIN as i128;
const I64_MAX: i128 = i64::MAX as i128;
const U64_MAX: i128 = u64::MAX as i128;
/// Integral Numbers whose `BigInt(n)` the lowering converts exactly.
const SAFE: i64 = (1 << 53) - 1;

/// An interval of BigInt values held in a 64-bit carrier: unsigned when it
/// has no negative value, signed when it has none at or above 2^63 (both for
/// `[0, 2^63)`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Fit {
    pub lo: i128,
    pub hi: i128,
}

impl Fit {
    pub(crate) const U63: Fit = Fit { lo: 0, hi: I64_MAX };
    pub(crate) const U64: Fit = Fit { lo: 0, hi: U64_MAX };
    pub(crate) const I64: Fit = Fit {
        lo: I64_MIN,
        hi: I64_MAX,
    };

    pub(crate) fn new(lo: i128, hi: i128) -> Option<Fit> {
        (lo <= hi && lo >= I64_MIN && hi <= U64_MAX && (lo >= 0 || hi <= I64_MAX))
            .then_some(Fit { lo, hi })
    }

    /// The carrier's bits read zero-extended.
    pub(crate) fn unsigned(self) -> bool {
        self.lo >= 0
    }

    /// The carrier's bits read sign-extended.
    pub(crate) fn signed(self) -> bool {
        self.hi <= I64_MAX
    }

    fn join(self, other: Fit) -> Option<Fit> {
        Fit::new(self.lo.min(other.lo), self.hi.max(other.hi))
    }

    /// The carrier kind holding the interval: the widening a local takes.
    fn kind(self) -> Fit {
        if self.unsigned() && self.signed() {
            Fit::U63
        } else if self.unsigned() {
            Fit::U64
        } else {
            Fit::I64
        }
    }
}

/// What a proof may assume about the expressions around it.
pub(crate) trait Env {
    /// The interval of local `id` when it lives in a 64-bit slot.
    fn local(&self, id: u32) -> Option<Fit>;
    /// The interval of local `id` when it holds an integer Number at every
    /// read (`integer_locals`, or the whole-program interval of
    /// [`program_int_range`]).
    fn int_local(&self, id: u32) -> Option<(i64, i64)>;
    /// The proof is about values only, not about a native lowering: the
    /// admission's environment. `BigInt.asUintN(n, x)` is in `[0, 2^n)`
    /// whatever `x` is (ToBigInt throws for a non-BigInt), while the lowering
    /// can compute it in a register only when `x` wraps.
    fn value_only(&self) -> bool {
        false
    }
    /// `object` is a BigInt64Array (`Fit::I64`) or BigUint64Array
    /// (`Fit::U64`) at every evaluation: an element read gives a BigInt of
    /// the carrier, or `undefined` past the end.
    fn elements(&self, object: &Expr) -> Option<Fit>;
    /// `e` gives a BigInt of the carrier or throws, and is lowered as a
    /// JavaScript value: `DataView.prototype.getBigInt64` / `getBigUint64`
    /// at a site proven to call the intrinsic.
    fn opaque(&self, _e: &Expr) -> Option<Fit> {
        None
    }
}

/// The value of a BigInt literal, when it is valid.
pub(crate) fn literal(raw: &str) -> Option<i128> {
    let normalized = raw.replace('_', "");
    let s = normalized.strip_suffix('n').unwrap_or(&normalized);
    let (negative, digits) = match s.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, s.strip_prefix('+').unwrap_or(s)),
    };
    let (radix, digits) = match digits.get(..2) {
        Some("0x" | "0X") => (16, &digits[2..]),
        Some("0o" | "0O") => (8, &digits[2..]),
        Some("0b" | "0B") => (2, &digits[2..]),
        _ => (10, digits),
    };
    if digits.is_empty() {
        return None;
    }
    let magnitude = i128::from_str_radix(digits, radix).ok()?;
    if negative {
        magnitude.checked_neg()
    } else {
        Some(magnitude)
    }
}

fn literal_of(e: &Expr) -> Option<i128> {
    match e {
        Expr::BigInt(raw) => literal(raw),
        _ => None,
    }
}

/// `BigInt.asUintN(bits, value)` / `BigInt.asIntN(bits, value)` with a
/// literal width of at most 64: `(signed, bits, value)`.
pub(crate) fn as_n(e: &Expr) -> Option<(bool, u32, &Expr)> {
    let Expr::NativeMethodCall {
        module,
        object: None,
        method,
        args,
        ..
    } = e
    else {
        return None;
    };
    if module != "bigint" || args.len() != 2 {
        return None;
    }
    let signed = match method.as_str() {
        "asIntN" => true,
        "asUintN" => false,
        _ => return None,
    };
    let bits = match &args[0] {
        Expr::Integer(n) => u32::try_from(*n).ok()?,
        Expr::Number(n) if n.fract() == 0.0 && *n >= 0.0 => *n as u32,
        _ => return None,
    };
    (bits <= 64).then_some((signed, bits, &args[1]))
}

/// A BigInt shift count given as a literal.
pub(crate) fn shift_count(e: &Expr) -> Option<i128> {
    literal_of(e)
}

/// `n` is an integral Number of magnitude below 2^53 whenever its evaluation
/// completes: its interval.
pub(crate) fn int_number(env: &dyn Env, e: &Expr) -> Option<(i64, i64)> {
    const I32: (i64, i64) = (i32::MIN as i64, i32::MAX as i64);
    let number_literal = |e: &Expr| match e {
        Expr::Integer(n) => Some(*n),
        Expr::Number(n) if n.fract() == 0.0 && n.abs() <= SAFE as f64 => Some(*n as i64),
        _ => None,
    };
    if let Some(n) = number_literal(e) {
        return (-SAFE..=SAFE).contains(&n).then_some((n, n));
    }
    match e {
        Expr::LocalGet(id) => env.int_local(*id),
        // A Number operand makes the operator ToInt32 / ToUint32 both sides,
        // or throw on a BigInt: the value is an int32 Number.
        Expr::Binary {
            op, left, right, ..
        } => {
            let lit = number_literal(left).or_else(|| number_literal(right));
            match op {
                BinaryOp::UShr => Some((0, u32::MAX as i64)),
                BinaryOp::BitAnd => {
                    let mask = lit?;
                    let low = mask as i32;
                    Some(if low >= 0 { (0, low as i64) } else { I32 })
                }
                BinaryOp::BitOr | BinaryOp::BitXor | BinaryOp::Shl | BinaryOp::Shr => {
                    lit.map(|_| I32)
                }
                _ => None,
            }
        }
        _ => None,
    }
}

/// The interval of `e` when it fits a carrier.
pub(crate) fn fit(env: &dyn Env, e: &Expr) -> Option<Fit> {
    let s = shape(env, e);
    s.fit.filter(|_| !s.undefined)
}

/// The low 64 bits of `e` are computable by wrapping `i64` arithmetic.
pub(crate) fn wraps(env: &dyn Env, e: &Expr) -> bool {
    let s = shape(env, e);
    s.wraps && !s.undefined
}

/// An element read of a proven BigInt typed array, which [`fit`]s as an
/// operand of an operator that throws on `undefined` (every BigInt binary
/// operator and the `asUintN` / `asIntN` statics), never alone.
pub(crate) fn element<'e>(env: &dyn Env, e: &'e Expr) -> Option<(Fit, &'e Expr, &'e Expr)> {
    let Expr::IndexGet { object, index, .. } = e else {
        return None;
    };
    Some((env.elements(object)?, object, index))
}

/// Both answers for one node, computed bottom-up in one walk.
#[derive(Clone, Copy)]
struct Shape {
    fit: Option<Fit>,
    wraps: bool,
    /// The value may be `undefined` rather than a BigInt ([`element`]).
    undefined: bool,
}

impl Shape {
    const NONE: Shape = Shape {
        fit: None,
        wraps: false,
        undefined: false,
    };

    fn of(fit: Option<Fit>) -> Shape {
        Shape {
            fit,
            wraps: fit.is_some(),
            undefined: false,
        }
    }
}

fn shape(env: &dyn Env, e: &Expr) -> Shape {
    if let Some((f, ..)) = element(env, e) {
        return Shape {
            undefined: true,
            ..Shape::of(Some(f))
        };
    }
    if let Some(f) = env.opaque(e) {
        return Shape::of(Some(f));
    }
    if let Some((signed, bits, value)) = as_n(e) {
        if !env.value_only() && !shape(env, value).wraps {
            return Shape::NONE;
        }
        return Shape::of(match (signed, bits) {
            (_, 0) => Fit::new(0, 0),
            (false, n) => Fit::new(0, (1i128 << n) - 1),
            (true, n) => Fit::new(-(1i128 << (n - 1)), (1i128 << (n - 1)) - 1),
        });
    }
    match e {
        Expr::Unary {
            op: op @ (UnaryOp::Neg | UnaryOp::BitNot),
            operand,
        } => {
            let a = shape(env, operand);
            // `-undefined` is NaN and `~undefined` is -1: no throw.
            if a.undefined {
                return Shape::NONE;
            }
            let fit = a.fit.and_then(|a| match op {
                UnaryOp::Neg => Fit::new(-a.hi, -a.lo),
                _ => Fit::new(-a.hi - 1, -a.lo - 1),
            });
            Shape {
                fit,
                wraps: a.wraps,
                undefined: false,
            }
        }
        Expr::Binary {
            op, left, right, ..
        } => binary_shape(env, *op, left, right),
        _ => Shape::of(leaf(env, e)),
    }
}

/// The interval of an operand-free value: a literal, a 64-bit local or
/// `BigInt` of an integral Number. Any other expression is unproven.
pub(crate) fn leaf(env: &dyn Env, e: &Expr) -> Option<Fit> {
    match e {
        Expr::BigInt(raw) => literal(raw).and_then(|v| Fit::new(v, v)),
        Expr::LocalGet(id) => env.local(*id),
        Expr::BigIntCoerce(arg) => {
            int_number(env, arg).and_then(|(lo, hi)| Fit::new(lo.into(), hi.into()))
        }
        _ => None,
    }
}

fn binary_shape(env: &dyn Env, op: BinaryOp, left: &Expr, right: &Expr) -> Shape {
    if matches!(op, BinaryOp::Shr | BinaryOp::Shl) {
        let Some(c) = shift_count(right) else {
            return Shape::NONE;
        };
        let a = shape(env, left);
        if op == BinaryOp::Shr {
            // The high bits of an operand that does not fit decide the
            // result's low bits: no wrapping form.
            let fit = a.fit.filter(|_| c >= 0).and_then(|a| {
                let c = c.min(127) as u32;
                Fit::new(a.lo >> c, a.hi >> c)
            });
            return Shape::of(fit);
        }
        if !(0..=63).contains(&c) {
            return Shape::NONE;
        }
        let fit = a.fit.and_then(|a| Fit::new(a.lo << c, a.hi << c));
        return Shape {
            fit,
            wraps: a.wraps,
            undefined: false,
        };
    }
    let (l, r) = (shape(env, left), shape(env, right));
    // The operator throws for `undefined` only beside a BigInt:
    // `undefined ^ undefined` is the Number 0.
    if l.undefined && r.undefined {
        return Shape::NONE;
    }
    let wraps = l.wraps
        && r.wraps
        && matches!(
            op,
            BinaryOp::Add
                | BinaryOp::Sub
                | BinaryOp::Mul
                | BinaryOp::BitAnd
                | BinaryOp::BitOr
                | BinaryOp::BitXor
        );
    let fit = match op {
        // A non-negative side bounds the result by itself; the other side
        // only has to wrap: `(a * b) & 0xffffffffffffffffn`.
        BinaryOp::BitAnd if wraps => {
            let bound = [l.fit, r.fit]
                .into_iter()
                .flatten()
                .filter(|f| f.unsigned())
                .map(|f| f.hi)
                .min();
            match (bound, l.fit, r.fit) {
                (Some(bound), _, _) => Fit::new(0, bound),
                (None, Some(_), Some(_)) => Some(Fit::I64),
                _ => None,
            }
        }
        BinaryOp::BitOr | BinaryOp::BitXor => match (l.fit, r.fit) {
            (Some(a), Some(b)) if a.unsigned() && b.unsigned() => {
                let width = 128 - a.hi.max(b.hi).leading_zeros();
                Fit::new(0, (1i128 << width) - 1)
            }
            (Some(a), Some(b)) if a.signed() && b.signed() => Some(Fit::I64),
            _ => None,
        },
        BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul => match (l.fit, r.fit) {
            (Some(a), Some(b)) => match op {
                BinaryOp::Add => Fit::new(a.lo + b.lo, a.hi + b.hi),
                BinaryOp::Sub => Fit::new(a.lo - b.hi, a.hi - b.lo),
                _ => {
                    let products = [
                        a.lo.checked_mul(b.lo),
                        a.lo.checked_mul(b.hi),
                        a.hi.checked_mul(b.lo),
                        a.hi.checked_mul(b.hi),
                    ];
                    products
                        .iter()
                        .copied()
                        .collect::<Option<Vec<i128>>>()
                        .and_then(|p| Fit::new(*p.iter().min()?, *p.iter().max()?))
                }
            },
            _ => None,
        },
        _ => None,
    };
    Shape {
        fit,
        wraps: wraps || fit.is_some(),
        undefined: false,
    }
}

/// The environment of the admission fixed point.
struct Admission<'a> {
    fits: &'a HashMap<u32, Fit>,
    int32: &'a HashSet<u32>,
    program: Option<&'a crate::codegen::ElisionFacts>,
    arrays: &'a HashMap<u32, Fit>,
}

impl Env for Admission<'_> {
    fn local(&self, id: u32) -> Option<Fit> {
        self.fits.get(&id).copied()
    }
    fn int_local(&self, id: u32) -> Option<(i64, i64)> {
        if self.int32.contains(&id) {
            return Some((i32::MIN.into(), i32::MAX.into()));
        }
        program_int_range(self.program?, id)
    }
    fn value_only(&self) -> bool {
        true
    }
    fn elements(&self, object: &Expr) -> Option<Fit> {
        match object {
            Expr::LocalGet(id) => self.arrays.get(id).copied(),
            _ => None,
        }
    }
}

/// The whole-program interval of binding `id` when every value it holds is
/// an integer Number: an int32 input (`int32_ranges`) or a binding the facts
/// give `I64` (`int64_ranges`, inside ±(2^53 - 1)).
pub(crate) fn program_int_range(
    facts: &crate::codegen::ElisionFacts,
    id: u32,
) -> Option<(i64, i64)> {
    if !crate::codegen::facts_rep::enabled() {
        return None;
    }
    if facts.int32_inputs.contains(&id) {
        return Some(
            facts
                .int32_ranges
                .get(&id)
                .copied()
                .unwrap_or((i32::MIN.into(), i32::MAX.into())),
        );
    }
    if facts.local_reps.get(&id) != Some(&crate::codegen::FactsRep::I64) {
        return None;
    }
    let &(lo, hi) = facts.int64_ranges.get(&id)?;
    (lo <= hi && lo >= -SAFE && hi <= SAFE).then_some((lo, hi))
}

/// Re-admits the body's BigInt locals with the whole-program integer
/// intervals, which make `BigInt(n)` of a Number binding exact.
pub(crate) fn refine(
    graph: &mut super::NativeRegionFactGraph,
    stmts: &[Stmt],
    params: &[perry_hir::Param],
    program: &crate::codegen::ElisionFacts,
) {
    let fits = collect(stmts, params, graph.integer_locals(), Some(program));
    graph.representation.bigint64_locals = fits;
}

/// The locals of a body that hold only BigInts of one 64-bit carrier, with
/// the carrier's interval (`Fit::U63`, `Fit::U64` or `Fit::I64`). `program`
/// adds the whole-program integer intervals of the body's Number bindings.
pub(crate) fn collect(
    stmts: &[Stmt],
    params: &[perry_hir::Param],
    int32_locals: &HashSet<u32>,
    program: Option<&crate::codegen::ElisionFacts>,
) -> HashMap<u32, Fit> {
    let mut writes: HashMap<u32, Vec<&Expr>> = HashMap::new();
    let mut barred: HashSet<u32> = params.iter().map(|p| p.id).collect();
    let mut declared: HashSet<u32> = HashSet::new();
    for s in stmts {
        scan_stmt(s, &mut writes, &mut declared, &mut barred);
    }
    let own = |id: &u32| declared.contains(id) && !barred.contains(id);
    // A binding whose one write is the construction of a BigInt typed array.
    let arrays: HashMap<u32, Fit> = writes
        .iter()
        .filter(|(id, w)| own(id) && w.len() == 1)
        .filter_map(|(&id, w)| match w[0] {
            Expr::TypedArrayNew { kind, .. } if *kind == perry_hir::TYPED_ARRAY_KIND_BIGINT64 => {
                Some((id, Fit::I64))
            }
            Expr::TypedArrayNew { kind, .. } if *kind == perry_hir::TYPED_ARRAY_KIND_BIGUINT64 => {
                Some((id, Fit::U64))
            }
            _ => None,
        })
        .collect();
    let mut fits: HashMap<u32, Fit> = writes
        .keys()
        .filter(|id| own(id))
        .map(|&id| (id, Fit::U63))
        .collect();
    loop {
        let env = Admission {
            fits: &fits,
            int32: int32_locals,
            program,
            arrays: &arrays,
        };
        let mut next: HashMap<u32, Fit> = HashMap::new();
        for (&id, &current) in &fits {
            let joined = writes[&id].iter().try_fold(current, |acc, w| {
                fit(&env, w).and_then(|f| acc.join(f.kind()))
            });
            if let Some(f) = joined {
                next.insert(id, f.kind());
            }
        }
        if next == fits {
            return fits;
        }
        fits = next;
    }
}

fn scan_stmt<'a>(
    stmt: &'a Stmt,
    writes: &mut HashMap<u32, Vec<&'a Expr>>,
    declared: &mut HashSet<u32>,
    barred: &mut HashSet<u32>,
) {
    match stmt {
        Stmt::Let { id, init, .. } => match init {
            Some(init) => {
                declared.insert(*id);
                writes.entry(*id).or_default().push(init);
            }
            // `let x;` holds `undefined`.
            None => {
                barred.insert(*id);
            }
        },
        Stmt::Try { catch: Some(c), .. } => {
            if let Some((id, _)) = c.param {
                barred.insert(id);
            }
        }
        Stmt::PreallocateBoxes(ids) | Stmt::PreallocateTdzBoxes(ids) => {
            barred.extend(ids.iter().copied());
        }
        _ => {}
    }
    perry_hir::walker::stmt_for_each_child(stmt, &mut |child| {
        scan_stmt(child, writes, declared, barred)
    });
    // `stmt_any_expr` visits nested statements' expressions as well: only
    // the statement's own expressions here, the children recurse above.
    let own: Vec<&'a Expr> = match stmt {
        Stmt::Let { init, .. } | Stmt::Return(init, _) => init.iter().collect(),
        Stmt::Expr(e) | Stmt::Throw(e) => vec![e],
        Stmt::If { condition, .. }
        | Stmt::While { condition, .. }
        | Stmt::DoWhile { condition, .. } => vec![condition],
        Stmt::For {
            condition, update, ..
        } => condition.iter().chain(update.iter()).collect(),
        Stmt::Switch {
            discriminant,
            cases,
            ..
        } => std::iter::once(discriminant)
            .chain(cases.iter().filter_map(|c| c.test.as_ref()))
            .collect(),
        _ => Vec::new(),
    };
    for e in own {
        scan_expr(e, writes, barred);
    }
}

fn scan_expr<'a>(e: &'a Expr, writes: &mut HashMap<u32, Vec<&'a Expr>>, barred: &mut HashSet<u32>) {
    match e {
        Expr::LocalSet(id, value) => writes.entry(*id).or_default().push(value),
        Expr::Closure { .. } => {
            let mut refs = HashSet::new();
            super::collect_ref_ids_in_expr(e, &mut refs);
            barred.extend(refs);
        }
        _ => barred.extend(binding_operands(e)),
    }
    perry_hir::walker::walk_expr_children(e, &mut |child| scan_expr(child, writes, barred));
}

/// The locals an expression names other than by reading or assigning them.
fn binding_operands(e: &Expr) -> Vec<u32> {
    match e {
        Expr::Update { id, .. }
        | Expr::ScopedTemp { id, .. }
        | Expr::ArrayPop(id)
        | Expr::ArrayShift(id)
        | Expr::ArrayPush { array_id: id, .. }
        | Expr::ArrayPushSpread { array_id: id, .. }
        | Expr::ArrayUnshift { array_id: id, .. }
        | Expr::ArraySplice { array_id: id, .. }
        | Expr::ArrayCopyWithin { array_id: id, .. }
        | Expr::SetAdd { set_id: id, .. }
        | Expr::AwaitSite { site: id, .. } => vec![*id],
        Expr::WithSet {
            fallback:
                perry_hir::WithSetFallback::Local(id) | perry_hir::WithSetFallback::SloppyImplicit(id),
            ..
        } => vec![*id],
        Expr::LinkGeneratorPrototype {
            i32_controls,
            i1_controls,
            ..
        } => i32_controls.iter().chain(i1_controls).copied().collect(),
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct NoEnv;
    impl Env for NoEnv {
        fn local(&self, _: u32) -> Option<Fit> {
            None
        }
        fn int_local(&self, _: u32) -> Option<(i64, i64)> {
            None
        }
        fn elements(&self, _: &Expr) -> Option<Fit> {
            None
        }
    }

    fn big(v: &str) -> Expr {
        Expr::BigInt(v.to_string())
    }

    fn bin(op: BinaryOp, l: Expr, r: Expr) -> Expr {
        Expr::Binary {
            byte_offset: 0,
            op,
            left: Box::new(l),
            right: Box::new(r),
        }
    }

    fn as_uint(bits: i64, value: Expr) -> Expr {
        Expr::NativeMethodCall {
            module: "bigint".into(),
            class_name: None,
            object: None,
            method: "asUintN".into(),
            args: vec![Expr::Integer(bits), value],
            byte_offset: 0,
        }
    }

    #[test]
    fn literals_take_the_carrier_their_value_fits() {
        assert_eq!(
            fit(&NoEnv, &big("0xffffffffffffffffn")),
            Fit::new(U64_MAX, U64_MAX)
        );
        assert_eq!(
            fit(&NoEnv, &big("-9223372036854775808")),
            Fit::new(I64_MIN, I64_MIN)
        );
        assert_eq!(fit(&NoEnv, &big("0x10000000000000000")), None);
        assert_eq!(fit(&NoEnv, &big("-9223372036854775809")), None);
    }

    #[test]
    fn an_unwrapped_product_wraps_but_does_not_fit() {
        let p = bin(
            BinaryOp::Mul,
            big("0xffffffffffffffff"),
            big("0x100000001b3"),
        );
        assert!(fit(&NoEnv, &p).is_none());
        assert!(wraps(&NoEnv, &p));
        assert_eq!(fit(&NoEnv, &as_uint(64, p.clone())), Some(Fit::U64));
        let masked = bin(BinaryOp::BitAnd, p, big("0xffffffff"));
        assert_eq!(fit(&NoEnv, &masked), Fit::new(0, 0xffff_ffff));
    }

    #[test]
    fn right_shift_needs_the_exact_operand() {
        let p = bin(BinaryOp::Mul, big("0xffffffffffffffff"), big("3"));
        assert!(!wraps(&NoEnv, &bin(BinaryOp::Shr, p, big("3"))));
        let neg = bin(BinaryOp::Shr, big("-5"), big("1"));
        assert_eq!(fit(&NoEnv, &neg), Fit::new(-3, -3));
        let far = bin(BinaryOp::Shr, big("-5"), big("1000"));
        assert_eq!(fit(&NoEnv, &far), Fit::new(-1, -1));
    }

    #[test]
    fn mixed_carriers_do_not_fit_one() {
        let x = bin(BinaryOp::BitXor, big("0xffffffffffffffff"), big("-1"));
        assert!(fit(&NoEnv, &x).is_none());
        assert!(wraps(&NoEnv, &x));
    }

    #[test]
    fn bigint_of_a_number_needs_an_integral_operand() {
        let masked = bin(BinaryOp::BitAnd, Expr::LocalGet(7), Expr::Integer(255));
        assert_eq!(
            fit(&NoEnv, &Expr::BigIntCoerce(Box::new(masked))),
            Fit::new(0, 255)
        );
        assert!(fit(&NoEnv, &Expr::BigIntCoerce(Box::new(Expr::LocalGet(7)))).is_none());
        assert!(fit(&NoEnv, &Expr::BigIntCoerce(Box::new(Expr::Number(0.5)))).is_none());
    }

    /// Local 9 is a BigUint64Array.
    struct ArrayEnv;
    impl Env for ArrayEnv {
        fn local(&self, _: u32) -> Option<Fit> {
            None
        }
        fn int_local(&self, _: u32) -> Option<(i64, i64)> {
            None
        }
        fn elements(&self, object: &Expr) -> Option<Fit> {
            matches!(object, Expr::LocalGet(9)).then_some(Fit::U64)
        }
    }

    fn element(index: i32) -> Expr {
        Expr::IndexGet {
            object: Box::new(Expr::LocalGet(9)),
            index: Box::new(Expr::Integer(index.into())),
            byte_offset: 0,
            byte_end: 0,
            element_offset: 0,
        }
    }

    #[test]
    fn an_element_read_counts_only_beside_a_bigint() {
        let one = bin(BinaryOp::BitXor, element(8), big("1"));
        assert_eq!(fit(&ArrayEnv, &one), Fit::new(0, u64::MAX as i128));
        // `undefined ^ undefined` is 0, a Number: no BigInt operator.
        let both = bin(BinaryOp::BitXor, element(8), element(8));
        assert!(!wraps(&ArrayEnv, &both));
        // `-undefined` is NaN.
        let neg = Expr::Unary {
            op: UnaryOp::Neg,
            operand: Box::new(element(0)),
        };
        assert!(!wraps(&ArrayEnv, &neg));
        assert!(
            fit(&ArrayEnv, &element(0)).is_none(),
            "alone it may be undefined"
        );
    }

    fn let_(id: u32, init: Expr) -> Stmt {
        Stmt::Let {
            id,
            name: format!("l{id}"),
            ty: perry_hir::types::Type::Any,
            mutable: true,
            init: Some(init),
            byte_offset: 0,
            lexical: true,
        }
    }

    #[test]
    fn admission_widens_to_the_carrier_and_drops_unproven_writes() {
        // h = asUintN(64, h * p); g = g + 1n; k = 1n then k = q (unknown).
        let stmts = vec![
            let_(1, big("1")),
            let_(2, big("0x100000001b3")),
            Stmt::Expr(Expr::LocalSet(
                1,
                Box::new(as_uint(
                    64,
                    bin(BinaryOp::Mul, Expr::LocalGet(1), Expr::LocalGet(2)),
                )),
            )),
            let_(3, big("1")),
            Stmt::Expr(Expr::LocalSet(
                3,
                Box::new(bin(BinaryOp::Add, Expr::LocalGet(3), big("1"))),
            )),
            let_(4, big("1")),
            Stmt::Expr(Expr::LocalSet(4, Box::new(Expr::LocalGet(9)))),
            let_(5, Expr::LocalGet(1)),
        ];
        let got = collect(&stmts, &[], &HashSet::new(), None);
        assert_eq!(got.get(&1), Some(&Fit::U64));
        assert_eq!(got.get(&2), Some(&Fit::U63));
        assert_eq!(got.get(&3), None, "an unbounded sum leaves every carrier");
        assert_eq!(got.get(&4), None);
        assert_eq!(got.get(&5), Some(&Fit::U64));
    }
}
