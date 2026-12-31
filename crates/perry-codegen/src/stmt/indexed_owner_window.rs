//! The index windows of an indexed-owner region (`indexed_owner_loop`): the
//! interval every value of an index expression lies in, tested once at entry
//! against the receiver's length.
//!
//! An index is an affine form: integer literals, bitwise results with a
//! static window, the loop counter, nested counters and loop-invariant
//! locals, joined by `+`, `-` and `*` with an integer literal (R-REGION-SCALE:
//! `g + 4 + 2 * j`). Each invariant leaf is tested once to be an int32, so
//! every node is an integer. [`Plan::window`] bounds each node's magnitude
//! below 2^52, so the double arithmetic of the source is exact and the i64
//! arithmetic here computes the same integers; a negative intermediate (`2 *
//! (j - 1)` at `j = 0`) needs no test of its own, only the final interval
//! does.
use super::*;

/// Every node of an admitted index stays below 2^52 in magnitude.
const MAX_BITS: u32 = 52;

/// `PERRY_REGION_SCALE=0` admits no scaled index (`2 * j`, `(i & m) << k`).
fn scale_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| super::switch_on("PERRY_REGION_SCALE"))
}

/// R-REGION-ADDRESS; `PERRY_REGION_ADDRESS=0` leaves every element address
/// plain wrapping arithmetic, and so does a target with 32-bit addresses: its
/// offsets are cut to 32 bits, and low addresses are ordinary memory there.
pub(super) fn address_enabled(ctx: &FnCtx<'_>) -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| super::switch_on("PERRY_REGION_ADDRESS"))
        && !crate::target_layout::target_is_ilp32(ctx.target_triple)
}

/// No 64-bit target allocates in the first page of memory.
const FIRST_PAGE: u64 = 4096;

/// The bytes of an address's last step, `constant` elements of `1 << shift`
/// bytes, if the step to the proven element cannot wrap. The element lies at
/// `end >= FIRST_PAGE` and the step starts at `end - bytes`. A positive step
/// starts at 0 or above, because it is no longer than that page. A negative
/// one starts at most a page above an element, far below 2^64. The step is
/// signed either way, so the mark is `nusw`, not `nuw`.
fn last_step(constant: i64, shift: u32) -> Option<i64> {
    let bytes = constant.checked_mul(1 << shift)?;
    (bytes != 0 && bytes.unsigned_abs() <= FIRST_PAGE).then_some(bytes)
}

/// Check mode: `idx`, whose address says it does not wrap, is below the
/// length the entry window tested.
pub(super) fn witness(ctx: &mut FnCtx<'_>, storage: &Storage, idx: &str) {
    if !crate::verify_facts::enabled() {
        return;
    }
    let miss = ctx.new_cold_block("indexed.owner.address_miss");
    let next = ctx.new_block("indexed.owner.address");
    let (miss_l, next_l) = (ctx.block_label(miss), ctx.block_label(next));
    crate::verify_facts::tick(ctx);
    let len = ctx.block().zext(I32, &storage.len, I64);
    let ok = ctx.block().icmp_ult(I64, idx, &len);
    ctx.block().cond_br(&ok, &next_l, &miss_l);
    ctx.current_block = miss;
    let site = crate::verify_facts::site_arg(
        ctx,
        "an element address of a loop region",
        crate::verify_facts::Fact::MinimumExtent,
        &[],
    );
    let at = ctx.block().sitofp(I64, idx, DOUBLE);
    let _ = crate::verify_facts::check(
        ctx,
        I32,
        "perry_wpfacts_check_miss",
        &[(DOUBLE, &at)],
        &site,
    );
    ctx.block().unreachable();
    ctx.current_block = next;
}

fn literal(e: &Expr) -> Option<i64> {
    match e {
        Expr::Integer(n) => Some(*n),
        Expr::Number(n) if n.fract() == 0.0 && n.abs() < (1u64 << 52) as f64 => Some(*n as i64),
        _ => None,
    }
}

/// `x * c` or `c * x` with an integer literal `c >= 0`: `(x, c)`.
pub(super) fn scaled(e: &Expr) -> Option<(&Expr, i64)> {
    let Expr::Binary {
        op: BinaryOp::Mul,
        left,
        right,
        ..
    } = e
    else {
        return None;
    };
    if !scale_enabled() {
        return None;
    }
    let factor = |e: &Expr| literal(e).filter(|n| (0..=i64::from(i32::MAX)).contains(n));
    factor(right)
        .map(|c| (left.as_ref(), c))
        .or_else(|| factor(left).map(|c| (right.as_ref(), c)))
}

/// A scaled term on the affine spine of the index `e`.
pub(super) fn has_scaled(e: &Expr) -> bool {
    match e {
        _ if scaled(e).is_some() => true,
        Expr::Binary {
            op: BinaryOp::Add | BinaryOp::Sub,
            left,
            right,
            ..
        } => has_scaled(left) || has_scaled(right),
        _ => false,
    }
}

/// `Σ factor * term + constant` of an admitted index, in wrapping i64
/// arithmetic. A term is a node [`Plan::window`] does not take apart.
#[derive(Default)]
pub(super) struct Linear {
    pub terms: Vec<(Expr, i64)>,
    pub constant: i64,
}

impl Linear {
    pub(super) fn add(&mut self, e: &Expr, factor: i64) {
        if let Some(c) = literal(e) {
            self.constant = self.constant.wrapping_add(c.wrapping_mul(factor));
            return;
        }
        if let Some((x, c)) = scaled(e) {
            return self.add(x, factor.wrapping_mul(c));
        }
        match e {
            Expr::Binary {
                op: op @ (BinaryOp::Add | BinaryOp::Sub),
                left,
                right,
                ..
            } => {
                self.add(left, factor);
                let sub = matches!(op, BinaryOp::Sub);
                self.add(right, if sub { factor.wrapping_neg() } else { factor });
            }
            Expr::LocalGet(id) => {
                let same = |(t, _): &&mut (Expr, i64)| matches!(t, Expr::LocalGet(x) if x == id);
                match self.terms.iter_mut().find(same) {
                    Some((_, f)) => *f = f.wrapping_add(factor),
                    None => self.terms.push((e.clone(), factor)),
                }
            }
            _ => self.terms.push((e.clone(), factor)),
        }
    }
}

/// `Σ factor * term` of `terms`, or `None` for no term.
fn sum_of(
    ctx: &mut FnCtx<'_>,
    p: &Plan,
    terms: &[(Expr, i64)],
    values: &mut BTreeMap<u32, Number>,
    storage: &BTreeMap<u32, Storage>,
) -> Option<String> {
    let mut sum: Option<String> = None;
    for (leaf, factor) in terms.iter().filter(|(_, f)| *f != 0) {
        let mut term = index_value(ctx, p, leaf, values, storage);
        if *factor != 1 {
            term = ctx.block().mul(I64, &term, &factor.to_string());
        }
        sum = Some(match sum {
            Some(sum) => ctx.block().add(I64, &sum, &term),
            None => term,
        });
    }
    sum
}

/// The value of an index with a scaled term.
pub(super) fn linear_value(
    ctx: &mut FnCtx<'_>,
    p: &Plan,
    e: &Expr,
    values: &mut BTreeMap<u32, Number>,
    storage: &BTreeMap<u32, Storage>,
) -> String {
    let mut form = Linear::default();
    form.add(e, 1);
    let constant = form.constant.to_string();
    match sum_of(ctx, p, &form.terms, values, storage) {
        Some(sum) => ctx.block().add(I64, &sum, &constant),
        None => constant,
    }
}

/// The element address of an index with a scaled term, stepped from the
/// receiver's data by its loop-invariant terms (LICM hoists that step), then
/// its varying terms, then its constant. `g + 4 + 2 * j` and `g + 5 + 2 * (j -
/// 1)` then share all but a constant offset, the form in which LLVM sees one
/// group of adjacent elements. A bisection reads once per step and waits for
/// each read: there the constant joins the invariant step. Address arithmetic
/// wraps, so the order does not change the address, and the entry window
/// proves it inside the receiver.
///
/// The last step of a counting loop, its constant, says that it does not wrap
/// (R-REGION-ADDRESS): it ends at the element, which the entry window puts
/// inside the storage ([`last_step`]). The steps before may lie anywhere and
/// say nothing. LLVM then vectorizes without testing the addresses.
pub(super) fn linear_address(
    ctx: &mut FnCtx<'_>,
    p: &Plan,
    receiver: &Storage,
    e: &Expr,
    values: &mut BTreeMap<u32, Number>,
    storage: &BTreeMap<u32, Storage>,
) -> String {
    let mut form = Linear::default();
    form.add(e, 1);
    let (fixed, varying): (Vec<_>, Vec<_>) =
        form.terms.drain(..).partition(|(t, _)| p.invariant(t));
    let constant = (form.constant != 0).then(|| form.constant.to_string());
    let fixed = sum_of(ctx, p, &fixed, values, storage);
    let varying = sum_of(ctx, p, &varying, values, storage);
    let steps = if p.single_step {
        [fixed, constant, varying]
    } else {
        [fixed, varying, constant]
    };
    let marked = address_enabled(ctx) && !p.single_step;
    if marked {
        let mut all = steps.iter().flatten().cloned();
        let first = all.next().unwrap_or_else(|| "0".to_string());
        let rest: Vec<_> = all.collect();
        if rest.is_empty() {
            return address(ctx, receiver, &first);
        }
        if crate::verify_facts::enabled() {
            let mut whole = first;
            for step in &rest {
                whole = ctx.block().add(I64, &whole, step);
            }
            witness(ctx, receiver, &whole);
        }
    }
    let last = marked
        .then(|| last_step(form.constant, super::shift(receiver)))
        .flatten();
    let mut ptr = ctx.block().inttoptr(I64, &receiver.data);
    for step in steps
        .iter()
        .take(if last.is_some() { 2 } else { 3 })
        .flatten()
    {
        ptr = advance(ctx, receiver, &ptr, step);
    }
    if let Some(bytes) = last {
        let end = ctx.block().fresh_reg();
        ctx.block().emit_raw(format!(
            "{end} = getelementptr nusw i8, ptr {ptr}, i64 {bytes}"
        ));
        return end;
    }
    ptr
}

/// `collectors::static_index_window`, and `x << k` of a window that stays a
/// non-negative int32 when shifted: ToInt32 of `x` is `x`, and no bit is lost.
pub(super) fn static_window(e: &Expr) -> Option<(i64, i64)> {
    if let Some(w) = crate::collectors::static_index_window(e) {
        return Some(w);
    }
    let Expr::Binary {
        op: BinaryOp::Shl,
        left,
        right,
        ..
    } = e
    else {
        return None;
    };
    if !scale_enabled() {
        return None;
    }
    let shift = literal(right).filter(|k| (0..32).contains(k))?;
    let (lo, hi) = static_window(left)?;
    (lo >= 0 && hi <= i64::from(i32::MAX) >> shift).then_some((lo << shift, hi << shift))
}

fn bits_of(v: i64) -> u32 {
    64 - v.unsigned_abs().leading_zeros()
}

/// One node of an admitted index: the only forms [`Plan::window`] bounds and
/// [`Windows::interval`] tests.
enum Node<'a> {
    /// Every value lies in this window.
    Static(i64, i64),
    /// `x * c` with a literal `c >= 0`.
    Scaled(&'a Expr, i64),
    Counter,
    /// A nested counter with this bound.
    Nested(i64),
    /// An invariant local.
    Local(u32),
    /// `x & m` or `m & x` with an invariant local `m`: in `0..=m` where `m`
    /// is no negative int32.
    Masked(u32),
    /// `left + right`, or `left - right` when `minus`.
    Sum {
        left: &'a Expr,
        right: &'a Expr,
        minus: bool,
    },
    /// Another invariant: `index_value` computes it as this double.
    Opaque,
}

impl Plan {
    /// The form of the index node `e`; `None` when no index may hold it.
    fn node<'a>(&self, e: &'a Expr) -> Option<Node<'a>> {
        if let Some((lo, hi)) = static_window(e) {
            return Some(Node::Static(lo, hi));
        }
        if let Some((x, c)) = scaled(e) {
            return Some(Node::Scaled(x, c));
        }
        match e {
            Expr::LocalGet(id) if *id == self.counter => Some(Node::Counter),
            Expr::LocalGet(id) => match self.nested.get(id) {
                Some(n) => Some(Node::Nested(*n)),
                None => self.invariant(e).then_some(Node::Local(*id)),
            },
            Expr::Binary {
                op: op @ (BinaryOp::Add | BinaryOp::Sub),
                left,
                right,
                ..
            } => Some(Node::Sum {
                left,
                right,
                minus: matches!(op, BinaryOp::Sub),
            }),
            Expr::Binary {
                op: BinaryOp::BitAnd,
                left,
                right,
                ..
            } => [right, left].into_iter().find_map(|m| match m.as_ref() {
                Expr::LocalGet(id) if self.invariant(m) => Some(Node::Masked(*id)),
                _ => None,
            }),
            Expr::Binary {
                op: BinaryOp::Mul, ..
            }
            | Expr::MathMin(_)
            | Expr::MathMax(_) => self.invariant(e).then_some(Node::Opaque),
            _ => None,
        }
    }

    /// The magnitude bound, in bits, of every value of the index `e` once the
    /// entry tests of [`Windows::interval`] pass; `None` when `e` is not
    /// admitted.
    pub(super) fn window(&self, e: &Expr) -> Option<u32> {
        let bits = match self.node(e)? {
            Node::Static(lo, hi) => bits_of(lo).max(bits_of(hi)),
            Node::Scaled(x, c) => self.window(x)? + bits_of(c),
            Node::Counter | Node::Nested(_) | Node::Local(_) | Node::Masked(_) | Node::Opaque => 32,
            Node::Sum { left, right, .. } => self.window(left)?.max(self.window(right)?) + 1,
        };
        (bits <= MAX_BITS).then_some(bits)
    }
}

/// `n` as the int32 it is, or the original loop.
pub(super) fn exact_i32(ctx: &mut FnCtx<'_>, n: &str, slow: &str) -> String {
    let converted = ctx.block().fptosi(DOUBLE, n, I32);
    let int = ctx.block().freeze(I32, &converted);
    let back = ctx.block().sitofp(I32, &int, DOUBLE);
    let exact = ctx.block().fcmp("oeq", n, &back);
    branch_guard(ctx, &exact, slow);
    int
}

/// The entry tests of the region's index windows.
pub(super) struct Windows<'a> {
    pub values: &'a BTreeMap<u32, Number>,
    /// The least and the greatest value of the counter, as i64.
    pub counter: (String, String),
    /// Invariant locals already admitted as int32, as i64.
    pub leaves: BTreeMap<u32, String>,
    pub slow: &'a str,
}

impl Windows<'_> {
    /// The interval of the admitted index `e` ([`Plan::window`]), as i64.
    pub(super) fn interval(&mut self, ctx: &mut FnCtx<'_>, p: &Plan, e: &Expr) -> (String, String) {
        match p.node(e).expect("an admitted index") {
            Node::Static(lo, hi) => (lo.to_string(), hi.to_string()),
            Node::Scaled(x, c) => {
                let (lo, hi) = self.interval(ctx, p, x);
                let c = c.to_string();
                (ctx.block().mul(I64, &lo, &c), ctx.block().mul(I64, &hi, &c))
            }
            Node::Counter => self.counter.clone(),
            Node::Nested(n) => ("0".into(), n.saturating_sub(1).to_string()),
            Node::Local(id) => {
                let v = self.leaf(ctx, id);
                (v.clone(), v)
            }
            Node::Masked(id) => {
                let mask = self.leaf(ctx, id);
                let ok = ctx.block().icmp_sge(I64, &mask, "0");
                branch_guard(ctx, &ok, self.slow);
                ("0".into(), mask)
            }
            Node::Sum { left, right, minus } => {
                let (ll, lh) = self.interval(ctx, p, left);
                let (rl, rh) = self.interval(ctx, p, right);
                if minus {
                    (
                        ctx.block().sub(I64, &ll, &rh),
                        ctx.block().sub(I64, &lh, &rl),
                    )
                } else {
                    (
                        ctx.block().add(I64, &ll, &rl),
                        ctx.block().add(I64, &lh, &rh),
                    )
                }
            }
            Node::Opaque => {
                let n = invariant_value(ctx, e, self.values);
                let v = exact_i32(ctx, &n, self.slow);
                let v = ctx.block().sext(I32, &v, I64);
                (v.clone(), v)
            }
        }
    }

    /// The invariant local `id` as i64, tested once to be an int32.
    fn leaf(&mut self, ctx: &mut FnCtx<'_>, id: u32) -> String {
        if let Some(v) = self.leaves.get(&id) {
            return v.clone();
        }
        // R-REGION-INT-REP: a leaf held as an integer is an int32 by
        // its range, or its i64 is compared with its own low word.
        let v = if let Some((min, max)) = self.values[&id].integer_range() {
            let wide = self.values[&id].wide(ctx);
            if min < f64::from(i32::MIN) || max > f64::from(i32::MAX) {
                let low = ctx.block().trunc(I64, &wide, I32);
                let back = ctx.block().sext(I32, &low, I64);
                let exact = ctx.block().icmp_eq(I64, &wide, &back);
                branch_guard(ctx, &exact, self.slow);
            }
            wide
        } else {
            let n = self.values[&id].f64(ctx);
            let v = exact_i32(ctx, &n, self.slow);
            ctx.block().sext(I32, &v, I64)
        };
        self.leaves.insert(id, v.clone());
        v
    }

    /// Every value of `index`, and the `reach` elements past it, address an
    /// element of a receiver of `len` elements, or the original loop runs.
    pub(super) fn guard(
        &mut self,
        ctx: &mut FnCtx<'_>,
        p: &Plan,
        index: &Expr,
        reach: u32,
        len: &str,
    ) {
        let (lo, mut hi) = self.interval(ctx, p, index);
        if reach != 0 {
            hi = ctx.block().add(I64, &hi, &reach.to_string());
        }
        let mut len = ctx.block().zext(I32, len, I64);
        // Negative control: the window admits one element too many.
        if std::env::var("PERRY_FACTS_SABOTAGE").as_deref() == Ok("regionaddress") {
            len = ctx.block().add(I64, &len, "1");
        }
        let low = ctx.block().icmp_sge(I64, &lo, "0");
        let high = ctx.block().icmp_slt(I64, &hi, &len);
        let ok = ctx.block().and(I1, &low, &high);
        branch_guard(ctx, &ok, self.slow);
    }
}

#[cfg(test)]
mod tests {
    use super::last_step;

    #[test]
    fn a_last_step_of_at_most_a_page_does_not_wrap() {
        assert_eq!(last_step(4, 2), Some(16));
        assert_eq!(last_step(-1, 3), Some(-8));
        assert_eq!(last_step(4096, 0), Some(4096));
        assert_eq!(last_step(-512, 3), Some(-4096));
        assert_eq!(last_step(513, 3), None);
        assert_eq!(last_step(-4097, 0), None);
        assert_eq!(last_step(0, 2), None);
        assert_eq!(last_step(i64::MAX, 3), None);
        assert_eq!(last_step(i64::MIN, 0), None);
    }
}
