//! Check mode, −0 tolerance (wpfacts PR D, `internals/representation.md` §3).
//!
//! A local the facts make I32 by tolerance (`ElisionFacts::zero_tolerant_locals`)
//! may hold a `-0` that its i32 slot keeps as `0`. The facts claim that no
//! use of it observes the sign of a zero, so a sign-observing operation
//! (`/` and `**` of either operand, `%` of its dividend, `Math.sign`,
//! `Math.min`/`max`, `Math.pow`, `Math.atan2`, `Object.is`) never reads one.
//! Such a read, when it runs, is a false proof: the witness exits 86. With
//! a sound analysis this code is never emitted (the operation is a
//! zero-sign seed of the local); the negative control `zerosign` drops the
//! seeds of a division and of `Math.min`/`max` and must be caught here. The read may sit below
//! operations that carry the sign of a zero to their value (`x * 0.5`,
//! `-x`, `Math.floor(x)`, `sign_carriers`); the negative control
//! `zerosign-top` lets a ⊤ product absorb the sign and must be caught here.
use perry_hir::{BinaryOp, Expr, UnaryOp};

use crate::expr::FnCtx;
use crate::types::{DOUBLE, I1, I32, I64, LlvmType};

/// The operands of `e` whose zero sign the operation observes.
fn observed(e: &Expr) -> Vec<&Expr> {
    match e {
        Expr::Binary {
            op: BinaryOp::Div | BinaryOp::Pow,
            left,
            right,
            ..
        } => vec![left.as_ref(), right.as_ref()],
        Expr::Binary {
            op: BinaryOp::Mod,
            left,
            ..
        } => vec![left.as_ref()],
        Expr::MathSign(x) => vec![x.as_ref()],
        Expr::MathPow(a, b) | Expr::MathAtan2(a, b) | Expr::ObjectIs(a, b) => {
            vec![a.as_ref(), b.as_ref()]
        }
        Expr::MathMin(xs) | Expr::MathMax(xs) => xs.iter().collect(),
        _ => Vec::new(),
    }
}

/// The locals whose zero sign reaches the value of `e` whenever they may
/// hold `-0`: `e` itself, through `*` (either operand: `-0 * y` and `0 * y`
/// differ in sign for every finite `y`), unary `-` and `+`, `Number(x)`, the
/// roundings, a conditional's branches and a sequence's value. The facts'
/// integer rules give each of these a result with the `-0` bit or ⊤ when an
/// operand has the bit, and pass its zero-sign demand on (wpfacts
/// `zero_sign::classify`), so with a sound analysis no tolerated local is
/// found below a sign-observing operation. `+` and `-` are left out: their
/// result is `-0` only for some other operands, which the facts may prove.
fn sign_carriers<'e>(e: &'e Expr, out: &mut Vec<&'e Expr>) {
    match e {
        Expr::LocalGet(_) => out.push(e),
        Expr::Binary {
            op: BinaryOp::Mul,
            left,
            right,
            ..
        } => {
            sign_carriers(left, out);
            sign_carriers(right, out);
        }
        Expr::Unary {
            op: UnaryOp::Neg | UnaryOp::Pos,
            operand,
        } => sign_carriers(operand, out),
        Expr::MathFloor(x)
        | Expr::MathCeil(x)
        | Expr::MathRound(x)
        | Expr::MathTrunc(x)
        | Expr::NumberCoerce(x) => sign_carriers(x, out),
        Expr::Conditional {
            then_expr,
            else_expr,
            ..
        } => {
            sign_carriers(then_expr, out);
            sign_carriers(else_expr, out);
        }
        Expr::Sequence(xs) => {
            if let Some(x) = xs.last() {
                sign_carriers(x, out);
            }
        }
        _ => {}
    }
}

/// Check mode: before `e` runs, a tolerated local whose zero sign reaches
/// one of its sign-observed operands (`sign_carriers`) is a false proof.
pub(crate) fn witness(ctx: &mut FnCtx<'_>, e: &Expr) {
    if !super::enabled() || ctx.wpfacts.zero_tolerant_locals.is_empty() {
        return;
    }
    let mut reads = Vec::new();
    for o in observed(e) {
        sign_carriers(o, &mut reads);
    }
    for o in reads {
        let Expr::LocalGet(id) = o else {
            continue;
        };
        if !ctx.wpfacts.zero_tolerant_locals.contains(id) {
            continue;
        }
        super::covered(super::Fact::ZeroSign, || serde_json::json!({ "local": id }));
        let site = super::site_arg(
            ctx,
            &format!("zero sign of local {id}: observed by a tolerated read"),
            super::Fact::ZeroSign,
            &[],
        );
        let _ = super::check(
            ctx,
            I32,
            "perry_wpfacts_check_miss",
            &[(DOUBLE, "0.0")],
            &site,
        );
    }
}

/// Offset, operation and nesting of a claim.
type ZeroKey = (u32, u8, u8);

/// The key of a `+`, `-` or `*` site (wpfacts `zero_absorbs::key`, the same
/// computation): its byte offset, the operator (`+` 0, `-` 1, `*` 2) and the
/// directly left-nested `Binary`s that start at the same offset.
fn absorb_key(e: &Expr) -> Option<ZeroKey> {
    let Expr::Binary {
        op, byte_offset, ..
    } = e
    else {
        return None;
    };
    let code = match op {
        BinaryOp::Add => 0,
        BinaryOp::Sub => 1,
        BinaryOp::Mul => 2,
        _ => return None,
    };
    if *byte_offset == 0 {
        return None;
    }
    let mut nest = 0u8;
    let mut cur = e;
    while let Expr::Binary {
        left, byte_offset, ..
    } = cur
    {
        match left.as_ref() {
            Expr::Binary { byte_offset: o, .. } if o == byte_offset => {
                nest = nest.saturating_add(1);
                cur = left;
            }
            _ => break,
        }
    }
    Some((*byte_offset, code, nest))
}

type Absorbs = std::collections::BTreeMap<(String, ZeroKey), bool>;

/// Accounting: every absorb claim of the program's modules, by
/// `(module, key)`, and whether a check was emitted for it.
static ABSORBS: std::sync::Mutex<Absorbs> =
    std::sync::Mutex::new(std::collections::BTreeMap::new());

/// Check mode, at the start of a module: register its absorb claims
/// (`ElisionFacts::zero_absorbs`) for the accounting (`report`).
pub(crate) fn claims(view: &crate::codegen::ProgramFactsView) {
    if !super::enabled() || view.elision.zero_absorbs.is_empty() {
        return;
    }
    let module = super::module_name();
    let mut all = ABSORBS.lock().expect("zero-sign accounting poisoned");
    for key in view.elision.zero_absorbs.keys() {
        all.entry((module.clone(), *key)).or_insert(false);
    }
}

/// Check mode (VFZERO1, wpfacts `zero_absorbs`): the `+`, `-` or `*` `e`
/// with operand doubles `l` and `r` is a site whose result the zero-sign
/// solve claimed never `-0` over a tolerated operand (one that may hold a
/// `-0` codegen has already turned into `0`). The claim holds for every
/// value of the operands, so the operation evaluated with each flagged
/// operand's zero taken as `-0` must not give `-0`; one that does is a false
/// proof and exits 86. The operation's own result is untouched.
pub(crate) fn absorb(ctx: &mut FnCtx<'_>, e: &Expr, l: &str, r: &str) {
    if let Expr::Binary { left, right, .. } = e {
        absorb_ops(ctx, left, right, l, r);
    }
}

std::thread_local! {
    /// The flagged `+`/`-`/`*` sites being lowered (`enter`), innermost
    /// last: their operand expressions' addresses, key and side mask.
    static PENDING: std::cell::RefCell<Vec<(usize, usize, ZeroKey, u8)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// Pops a site `enter` pushed.
pub(crate) struct Pending;
impl Drop for Pending {
    fn drop(&mut self) {
        PENDING.with(|p| p.borrow_mut().pop());
    }
}

/// Check mode, at the start of `e`'s lowering (`lower_expr`): a flagged
/// site (`ElisionFacts::zero_absorbs`) is pending until its lowering ends,
/// so whichever emitter computes its IEEE operation from the operands'
/// doubles (`absorb_ops`) tests the claim.
pub(crate) fn enter(ctx: &FnCtx<'_>, e: &Expr) -> Option<Pending> {
    if !super::enabled() || ctx.wpfacts.zero_absorbs.is_empty() {
        return None;
    }
    let Expr::Binary { left, right, .. } = e else {
        return None;
    };
    let key = absorb_key(e)?;
    let mask = *ctx.wpfacts.zero_absorbs.get(&key)?;
    let (l, r) = (
        left.as_ref() as *const Expr as usize,
        right.as_ref() as *const Expr as usize,
    );
    PENDING.with(|p| p.borrow_mut().push((l, r, key, mask)));
    Some(Pending)
}

/// Check mode: an emitter computes `left op right` from the operand doubles
/// `l` and `r`; when that operation is a pending flagged site, test its
/// absorb claim (`absorb`).
pub(crate) fn absorb_ops(ctx: &mut FnCtx<'_>, left: &Expr, right: &Expr, l: &str, r: &str) {
    if !super::enabled() {
        return;
    }
    let (lp, rp) = (left as *const Expr as usize, right as *const Expr as usize);
    let Some((key, mask)) = PENDING.with(|p| {
        p.borrow()
            .iter()
            .rev()
            .find(|e| e.0 == lp && e.1 == rp)
            .map(|e| (e.2, e.3))
    }) else {
        return;
    };
    emit_absorb(ctx, key, mask, l, r);
}

/// Check mode: the i32 lowering of `e` (`expr::i32_fast_path`) computes a
/// flagged `+`/`-`/`*` from the operands' int32 words `l` and `r`; the
/// claim is tested on their doubles (`absorb`).
pub(crate) fn absorb_i32(ctx: &mut FnCtx<'_>, e: &Expr, l: &str, r: &str) {
    absorb_int(ctx, e, I32, l, r);
}

/// [`absorb_i32`] for operands that are integers of type `ty`: the exact
/// chain (`expr::i32_fast_path::exact`) computes in `i32` or in `i64`. Its
/// operands are below 2^53, so their doubles are exact.
pub(crate) fn absorb_int(ctx: &mut FnCtx<'_>, e: &Expr, ty: LlvmType, l: &str, r: &str) {
    if !super::enabled() || ctx.wpfacts.zero_absorbs.is_empty() {
        return;
    }
    let Some(key) = absorb_key(e) else {
        return;
    };
    let Some(&mask) = ctx.wpfacts.zero_absorbs.get(&key) else {
        return;
    };
    let lf = ctx.block().sitofp(ty, l, DOUBLE);
    let rf = ctx.block().sitofp(ty, r, DOUBLE);
    emit_absorb(ctx, key, mask, &lf, &rf);
}

/// The test of a flagged site `key` (`absorb`): each operand of `mask`
/// whose double is zero is taken as `-0`, the operation must not give `-0`.
fn emit_absorb(ctx: &mut FnCtx<'_>, key: ZeroKey, mask: u8, l: &str, r: &str) {
    const NEG_ZERO: &str = "0x8000000000000000";
    let blk = ctx.block();
    let mut zeroed = |v: &str, on: bool| {
        if on {
            let z = blk.fcmp("oeq", v, "0.0");
            blk.select(I1, &z, DOUBLE, NEG_ZERO, v)
        } else {
            v.to_string()
        }
    };
    let l2 = zeroed(l, mask & 1 != 0);
    let r2 = zeroed(r, mask & 2 != 0);
    let (v, sym) = match key.1 {
        0 => (blk.fadd(&l2, &r2), "+"),
        1 => (blk.fsub(&l2, &r2), "-"),
        _ => (blk.fmul(&l2, &r2), "*"),
    };
    let bits = blk.bitcast_double_to_i64(&v);
    let negative_zero = blk.icmp_eq(I64, &bits, "-9223372036854775808");
    super::tick(ctx);
    let miss = ctx.new_block("zero_sign.absorb_miss");
    let next = ctx.new_block("zero_sign.absorb_ok");
    let miss_l = ctx.block_label(miss);
    let next_l = ctx.block_label(next);
    ctx.block().cond_br(&negative_zero, &miss_l, &next_l);
    ctx.current_block = miss;
    let side = match mask {
        1 => "left operand",
        2 => "right operand",
        _ => "operands",
    };
    super::covered(
        super::Fact::ZeroSign,
        || serde_json::json!({ "absorb": key.0, "op": sym, "nest": key.2, "mask": mask }),
    );
    let site = super::site_arg(
        ctx,
        &format!(
            "zero sign: `{sym}` @{} is claimed never -0 over the -0 of its tolerated {side}",
            key.0
        ),
        super::Fact::ZeroSign,
        &[],
    );
    let _ = super::check(
        ctx,
        I32,
        "perry_wpfacts_check_miss",
        &[(DOUBLE, v.as_str())],
        &site,
    );
    ctx.block().unreachable();
    ctx.current_block = next;
    let module = super::module_name();
    if let Some(c) = ABSORBS
        .lock()
        .expect("zero-sign accounting poisoned")
        .get_mut(&(module, key))
    {
        *c = true;
    }
}

/// Check mode, after the link: the absorb claims, one JSON row each, in
/// `<exe>.zero-sign.jsonl` (`checked` false for a claim no lowering path
/// checked); with `PERRY_VERIFY_ZERO_SIGN_REPORT=1` also the totals and each
/// unchecked claim on stderr.
pub(crate) fn write_report(exe: &std::path::Path) -> std::io::Result<()> {
    let rows = report();
    let path = std::path::PathBuf::from(format!("{}.zero-sign.jsonl", exe.display()));
    std::fs::write(
        path,
        rows.iter().map(|r| r.clone() + "\n").collect::<String>(),
    )
}

fn report() -> Vec<String> {
    let all = std::mem::take(&mut *ABSORBS.lock().expect("zero-sign accounting poisoned"));
    let checked = all.values().filter(|&&c| c).count();
    let print = std::env::var_os("PERRY_VERIFY_ZERO_SIGN_REPORT").is_some();
    if print {
        eprintln!(
            "verify-facts zero-sign absorbs: claims {} checked {} unchecked {}",
            all.len(),
            checked,
            all.len() - checked
        );
    }
    all.into_iter()
        .map(|((module, (offset, op, nest)), c)| {
            if print && !c {
                eprintln!("verify-facts zero-sign absorb unchecked: {module} @{offset} op {op} nest {nest}");
            }
            serde_json::json!({
                "module": module, "byte_offset": offset, "op": op, "nest": nest, "checked": c,
            })
            .to_string()
        })
        .collect()
}
