//! R-TA-LEN-CONST: what the facts fix about an owner for its whole life.
//!
//! A binding whose every value is an owner of one kind (`Proof::Owner`,
//! `wpfacts.indexed_owners`) with the same birth length `L`
//! (`FactsIndexedOwner::exact_len`) that no value ever loses
//! (`fixed_len`, rule TA-LEN: neither detached nor transferred, resized,
//! escaped nor its buffer exposed) has length `L` at every access. The length
//! is a constant: no load of it, and no test that the owner is attached.
//!
//! The place of its elements is fixed too. The runtime puts a new typed array
//! of at most `BYTES_INLINE_MAX` bytes behind its own header and a larger one
//! in a native block (`gc::byte_store_placement`), and moves neither later.
//! Three exceptions keep the header test:
//! - a program for a native host (`native-frontend-host`): the host decides
//!   where a small Uint8Array is and may replace a native block;
//! - a small Uint8Array, for a runtime that such a host shares;
//! - an image holds a large array behind its header too (the runtime's
//!   `snap_image`). Compile-time evaluation (`codegen::cteval`) images what
//!   the code of a pure module makes, and the entry module's own only through
//!   an import cycle. So where it is on a large array's place is known only
//!   when the entry module gives birth to it and no module imports the entry
//!   (`FactsIndexedOwner::entry_born`).
//!
//! The cell itself never moves either (`BYTE_CELLS_MOVE`). The base is still
//! formed at each access, from the binding, because that read is also what
//! keeps the array alive across a collection.
//!
//! `PERRY_TA_LEN_CONST=0` turns both off, `PERRY_TA_PLACE_CONST=0` the second.
//! Check mode (`PERRY_VERIFY_FACTS=1`) compares both with the live header at
//! every access and aborts on a difference.

use super::receiver_range::{emit_field_ptr, HANDLE_FLOOR};
use super::FnCtx;
use crate::types::{DOUBLE, I1, I16, I32, I64};

const _: () = assert!(!crate::runtime_abi::BYTE_CELLS_MOVE);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FixedOwner {
    pub(crate) len: u32,
    /// Whether the elements are in a native block, where the birth decides.
    pub(crate) native: Option<bool>,
}

fn on(name: &str) -> bool {
    !matches!(
        std::env::var(name).as_deref(),
        Ok("0") | Ok("off") | Ok("false")
    )
}

/// Negative controls: `PERRY_FACTS_SABOTAGE=lenconst` (one element too many)
/// and `placeconst` (the other place). Check mode must stop on both, and on
/// `imageplace` (an image's arrays count as fresh ones) in a program with an
/// imaged large array.
fn sabotaged(rule: &str) -> bool {
    std::env::var("PERRY_FACTS_SABOTAGE").as_deref() == Ok(rule)
}

/// What is fixed about every value of binding `id`, an owner of `kind`.
pub(crate) fn of(ctx: &FnCtx<'_>, id: u32, kind: u8) -> Option<FixedOwner> {
    static LEN: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    static PLACE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if !*LEN.get_or_init(|| on("PERRY_TA_LEN_CONST")) {
        return None;
    }
    let owner = ctx.wpfacts.indexed_owners.get(&id)?;
    let len = owner.exact_len.filter(|_| owner.kind == kind)?;
    if owner.fixed_len != Some(len) {
        return None;
    }
    let len = len + u32::from(sabotaged("lenconst"));
    let place = *PLACE.get_or_init(|| {
        on("PERRY_TA_PLACE_CONST")
            && !cfg!(feature = "native-frontend-host")
            && std::env::var_os("PERRY_SNAP_IMAGE_RUN").is_none()
    });
    let imaged =
        !owner.entry_born && crate::codegen::cteval::session_active() && !sabotaged("imageplace");
    let native = place
        .then(|| place_of(kind, len))
        .flatten()
        .filter(|&native| !(native && imaged))
        .map(|n| n != sabotaged("placeconst"));
    Some(FixedOwner { len, native })
}

fn place_of(kind: u8, len: u32) -> Option<bool> {
    let native = crate::runtime_abi::typed_array_born_out_of_line(
        super::byte_cell::brand_for_kind(kind),
        len,
    );
    (native || kind != super::typed_element::KIND_UINT8).then_some(native)
}

/// The element base of an owner whose place is `native`.
pub(crate) fn data_base(blk: &mut crate::block::LlBlock, biased: &str, native: bool) -> String {
    let store = crate::runtime_abi::BYTES_STORE as i64;
    if native {
        let slot = emit_field_ptr(blk, biased, store);
        return blk.load(I64, &slot);
    }
    blk.add(I64, biased, &(HANDLE_FLOOR as i64 + store).to_string())
}

/// Check mode: the live header of `boxed` says what the facts do. The header
/// is read only of a value proven to be an owner of `kind` here: with a false
/// owner fact the value may be `undefined` or no cell at all.
pub(crate) fn verify(ctx: &mut FnCtx<'_>, boxed: &str, kind: u8, fixed: FixedOwner) {
    if !crate::verify_facts::enabled() {
        return;
    }
    super::held_extent::verify(ctx, boxed, kind, super::typed_element::Proof::Owner, None);
    crate::verify_facts::covered(
        crate::verify_facts::Fact::ExactExtent,
        || serde_json::json!({ "length": fixed.len, "native": fixed.native }),
    );
    let raw = super::unbox_to_i64(ctx.block(), boxed);
    let blk = ctx.block();
    let len_ptr = blk.inttoptr(I64, &raw);
    let live = blk.load(I32, &len_ptr);
    let mut same = blk.icmp_eq(I32, &live, &fixed.len.to_string());
    if let Some(native) = fixed.native {
        let flags = blk.sub(
            I64,
            &raw,
            &(crate::runtime_abi::GC_HEADER_SIZE - 2).to_string(),
        );
        let flags = blk.inttoptr(I64, &flags);
        let flags = blk.load(I16, &flags);
        let bit = blk.and(
            I16,
            &flags,
            &(crate::runtime_abi::BYTES_OUT_OF_LINE as i16).to_string(),
        );
        let place = blk.icmp_eq(I16, &bit, "0");
        let place = blk.icmp_eq(I1, &place, if native { "false" } else { "true" });
        same = blk.and(I1, &same, &place);
    }
    crate::verify_facts::tick(ctx);
    let miss = ctx.new_cold_block("fixed.owner.verify_miss");
    let next = ctx.new_block("fixed.owner.verified");
    let (miss_l, next_l) = (ctx.block_label(miss), ctx.block_label(next));
    ctx.block().cond_br(&same, &next_l, &miss_l);
    ctx.current_block = miss;
    let site = crate::verify_facts::site_arg(
        ctx,
        &format!("typed array of fixed length {}", fixed.len),
        crate::verify_facts::Fact::ExactExtent,
        &[],
    );
    let length = ctx.block().uitofp(I32, &live, DOUBLE);
    let _ = crate::verify_facts::check(
        ctx,
        I32,
        "perry_wpfacts_check_miss",
        &[(DOUBLE, &length)],
        &site,
    );
    ctx.block().unreachable();
    ctx.current_block = next;
}
