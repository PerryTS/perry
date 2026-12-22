//! `PERRY_VERIFY_FACTS=1` witness of a proven typed-array element site
//! (R-TA-SITE, R-TA-VIEW) and of a held extent (R-TA-HOLD /
//! R-TA-VIEW-HOLD, `expr::ta_hold`). A proven site skips the header test, and
//! a held site reads the length and element base its loop holds, so a false
//! fact is a wrong read or store, not a miss. At such a site a verify build
//! re-derives the receiver from the live value's header
//! (`byte_cell::resolve`: an owner of the site's brands, or a non-tracking
//! view of them over a plain, attached, non-resizable, non-shared owner):
//! - an owner site (`Proof::Owner`, `Proof::OwnerOrNullish`) must see an
//!   owner;
//! - a view site (`Proof::OwnerOrView`, `Proof::OwnerOrViewOrNullish`) may
//!   also see such a view;
//! - a held nullish site (R-TA-HOLD-NULLISH: `Proof::OwnerOrNullish`,
//!   `Proof::OwnerOrViewOrNullish`) may also see `null` or `undefined` while
//!   its held length is 0 (its access then takes the exit, which throws); an
//!   unheld one is checked past its receiver test;
//! - a held site's held length must be the live length, and its held base
//!   the live base while that length is not 0 (no site addresses it then).
//!
//! Anything else is a false fact and exits 86 (`perry_wpfacts_check_miss`):
//! a value of another kind, a view the facts took for an owner, a view whose
//! buffer the program detached, transferred, resized or re-wrapped, a held
//! extent gone stale. Nothing is emitted outside a verify build.
use super::typed_element::Proof;
use super::FnCtx;
use crate::types::{DOUBLE, I1, I32, I64};

/// The check before a proven site addresses its element. `boxed`: the
/// site's receiver value; `kind`: its element kind; `proven`: the site's
/// proof (`Proof::Brand` proves nothing and is not checked); `held`: the
/// binding's (length slot, base slot) when the loop holds it.
pub(crate) fn verify(
    ctx: &mut FnCtx<'_>,
    boxed: &str,
    kind: u8,
    proven: Proof,
    held: Option<&(String, String)>,
) {
    if !crate::verify_facts::enabled() || proven == Proof::Brand {
        return;
    }
    let view = proven.view();
    let fact = if held.is_some() {
        crate::verify_facts::Fact::HeldExtent
    } else {
        crate::verify_facts::Fact::TypedOwner
    };
    crate::verify_facts::covered(
        fact,
        || serde_json::json!({ "kind": kind, "view": view, "held": held.is_some() }),
    );
    crate::verify_facts::tick(ctx);
    let miss = ctx.new_cold_block("taheld.verify_miss");
    let next = ctx.new_block("taheld.admitted");
    let (miss_l, next_l) = (ctx.block_label(miss), ctx.block_label(next));
    if let (true, Some((len_slot, _))) = (proven.nullish(), held) {
        // R-TA-HOLD-NULLISH: `null` / `undefined` with held length 0.
        let cell = ctx.new_block("taheld.cell");
        let nullish = ctx.new_block("taheld.nullish");
        let (cell_l, nullish_l) = (ctx.block_label(cell), ctx.block_label(nullish));
        let blk = ctx.block();
        let bits = blk.bitcast_double_to_i64(boxed);
        let is_undef = blk.icmp_eq(I64, &bits, crate::nanbox::TAG_UNDEFINED_I64);
        let is_null = blk.icmp_eq(I64, &bits, crate::nanbox::TAG_NULL_I64);
        let is_nullish = blk.or(I1, &is_undef, &is_null);
        blk.cond_br(&is_nullish, &nullish_l, &cell_l);
        ctx.current_block = nullish;
        let blk = ctx.block();
        let held_len = blk.load(I32, len_slot);
        let empty = blk.icmp_eq(I32, &held_len, "0");
        blk.cond_br(&empty, &next_l, &miss_l);
        ctx.current_block = cell;
    }
    let brand = [super::byte_cell::brand_for_kind(kind)];
    let brands: &[u8] = if kind == 1 {
        &super::u8_buffer_read::U8_BRANDS
    } else {
        &brand
    };
    let access = super::byte_cell::resolve(
        ctx,
        boxed,
        brands,
        super::byte_cell::Owners::Unshared,
        &miss_l,
    );
    let blk = ctx.block();
    let mut ok = if view {
        "true".to_string()
    } else {
        blk.icmp_eq(I64, &access.owner, &access.raw)
    };
    if let Some((len_slot, data_slot)) = held {
        let held_len = blk.load(I32, len_slot);
        let held_data = blk.load(I64, data_slot);
        let same_len = blk.icmp_eq(I32, &held_len, &access.len);
        let same_data = blk.icmp_eq(I64, &held_data, &access.data);
        let empty = blk.icmp_eq(I32, &held_len, "0");
        let data_ok = blk.or(I1, &empty, &same_data);
        let extent = blk.and(I1, &same_len, &data_ok);
        // A held owner-only hold gives a view length 0: the view must then
        // be a view site, and its live extent the held one.
        ok = if view {
            extent
        } else {
            blk.and(I1, &ok, &extent)
        };
    }
    blk.cond_br(&ok, &next_l, &miss_l);
    ctx.current_block = miss;
    let site = crate::verify_facts::site_arg(
        ctx,
        &format!(
            "typed-array element site kind {kind}{}{}",
            if view { " view" } else { "" },
            if held.is_some() { " held" } else { "" }
        ),
        fact,
        &[],
    );
    let _ = crate::verify_facts::check(
        ctx,
        I32,
        "perry_wpfacts_check_miss",
        &[(DOUBLE, boxed)],
        &site,
    );
    ctx.block().unreachable();
    ctx.current_block = next;
}
