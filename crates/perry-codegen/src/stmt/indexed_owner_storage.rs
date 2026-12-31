//! The receivers of an indexed-owner region: how each is admitted once at
//! entry, and how the copy loads and stores their elements.

use super::*;

pub(super) struct Storage {
    pub(super) raw: String,
    /// The owner cell: `raw` itself unless `raw` is a view.
    pub(super) owner: String,
    pub(super) data: String,
    pub(super) len: String,
    pub(super) kind: u8,
    pub(super) metadata: String,
    /// i1: the owner is a SharedArrayBuffer; `None` where it cannot be one.
    pub(super) shared: Option<String>,
    /// The order of the non-`Atomics` accesses in the copy being emitted.
    pub(super) mem: LaneMem,
}

pub(super) fn admit_owner(ctx: &mut FnCtx<'_>, id: u32, kind: u8, slow: &str) -> Storage {
    let boxed = boxed_binding(ctx, id);
    let proven = owner_proof(ctx, id, kind).is_some();
    if !proven && admit_views() {
        return admit_cell(ctx, id, &boxed, kind, slow);
    }
    // A check build tests what the facts claim of a proven owner: the brand
    // here, the extents below.
    let verify = proven && crate::verify_facts::enabled();
    let (raw, ok) = if verify {
        proven_owner_guard(ctx, &boxed, kind)
    } else if proven {
        (
            crate::expr::unbox_to_i64(ctx.block(), &boxed),
            "true".to_owned(),
        )
    } else {
        crate::expr::byte_cell::owner_guard(
            ctx,
            &boxed,
            crate::expr::byte_cell::brand_for_kind(kind),
        )
    };
    if verify {
        verify_claim(
            ctx,
            &ok,
            crate::verify_facts::Fact::OwnerBrand,
            &format!("indexed owner local {id}: not a plain owner of kind {kind}"),
            &boxed,
            serde_json::json!({"local":id,"kind":kind}),
        );
    } else if !proven {
        branch_guard(ctx, &ok, slow);
    }
    let word = crate::expr::byte_cell::header_word(ctx.block(), &raw);
    // Admit only an ordinary owner, never a view, resizable/shared owner or
    // native arena. Detachment also clears its length. Preserve frozen writes.
    let disallowed = ctx.block().and(
        I64,
        &word,
        &((1u64 << 16) | (1 << 24) | (1 << 30)).to_string(),
    );
    let plain = ctx.block().icmp_eq(I64, &disallowed, "0");
    if !proven {
        branch_guard(ctx, &plain, slow);
    }
    let extents = owner_proof(ctx, id, kind).map(|o| (o.min_len, o.exact_len));
    // R-REGION-HEADER: a proven owner's length and data pointer are read the
    // way an element access reads them, so an access in front of the loop
    // and the entry share the loads. The data word is only read of an owner
    // with an element.
    let shared =
        (proven && !verify && region_header() && extents.is_some_and(|(min_len, _)| min_len > 0))
            .then(|| crate::expr::typed_element::owner_address(ctx.block(), &boxed));
    let live = match &shared {
        Some(address) => crate::expr::typed_element::emit_live_len(ctx, address),
        None => {
            let ptr = ctx.block().inttoptr(I64, &raw);
            ctx.block().load(I32, &ptr)
        }
    };
    // The facts' extents (`min_len`, `exact_len`) are birth lengths. A
    // detach clears the live length to 0 and frees out-of-line bytes, and
    // these two do not say whether one can happen (`fixed_len` does). A
    // proven owner is never resizable, so its birth extents hold exactly
    // while the live length still reaches the proven minimum: test that once
    // at entry.
    // R-TA-LEN-CONST: an owner that never loses its birth length needs
    // neither the test nor the load.
    let fixed = crate::expr::fixed_owner::of(ctx, id, kind).filter(|_| proven);
    if let Some(fixed) = fixed {
        crate::expr::fixed_owner::verify(ctx, &boxed, kind, fixed);
    }
    let len = match extents {
        Some(_) if fixed.is_some() => fixed.expect("fixed").len.to_string(),
        Some((min_len, exact_len)) => {
            if verify {
                // A detach clears the length to 0 (the region's own exit
                // below); any other length under the minimum is a false claim.
                let reaches = ctx.block().icmp_uge(I32, &live, &min_len.to_string());
                let cleared = ctx.block().icmp_eq(I32, &live, "0");
                let holds = ctx.block().or(I1, &reaches, &cleared);
                let length = ctx.block().uitofp(I32, &live, DOUBLE);
                verify_claim(
                    ctx,
                    &holds,
                    crate::verify_facts::Fact::MinimumExtent,
                    &format!("indexed owner local {id}: live length below the minimum {min_len}"),
                    &length,
                    serde_json::json!({"local":id,"length":min_len}),
                );
            }
            if min_len > 0 {
                let attached = ctx.block().icmp_uge(I32, &live, &min_len.to_string());
                let next = ctx.new_block("indexed.owner.attached");
                let next_l = ctx.block_label(next);
                // The miss goes through its own block: a proof-only region
                // (R-REGION-ASSIGN) keeps this one test while no fact proves
                // the owner never detached (`lower`, `entry_checked`).
                let detached = ctx.new_cold_block("indexed.owner.detached");
                let detached_l = ctx.block_label(detached);
                ctx.block().cond_br(&attached, &next_l, &detached_l);
                ctx.current_block = detached;
                ctx.block().br(slow);
                ctx.current_block = next;
            }
            if let Some(n) = exact_len.filter(|_| verify) {
                // Past the entry test the owner is attached: its length is
                // the birth length the region uses as a constant.
                let same = ctx.block().icmp_eq(I32, &live, &n.to_string());
                let length = ctx.block().uitofp(I32, &live, DOUBLE);
                verify_claim(
                    ctx,
                    &same,
                    crate::verify_facts::Fact::ExactExtent,
                    &format!("indexed owner local {id}: live length is not the exact length {n}"),
                    &length,
                    serde_json::json!({"local":id,"length":n}),
                );
            }
            exact_len.map(|n| n.to_string()).unwrap_or(live)
        }
        None => live,
    };
    let resolved = proven
        .then(|| crate::expr::ta_resolve::slots(ctx, id, kind))
        .flatten();
    let data = match (fixed.and_then(|f| f.native), &shared) {
        // R-TA-RESOLVE-ONCE: known since the binding was made.
        _ if resolved.is_some() => {
            let (_, data_slot) = resolved.expect("resolved");
            ctx.block().load(I64, &data_slot)
        }
        (Some(native), _) => {
            let address = crate::expr::typed_element::owner_address(ctx.block(), &boxed);
            crate::expr::fixed_owner::data_base(ctx.block(), &address, native)
        }
        (None, Some(address)) => crate::expr::typed_element::emit_data_base(ctx.block(), address),
        (None, None) => crate::expr::byte_cell::owner_data(ctx, &raw, &word, "indexed.owner.data"),
    };
    Storage {
        owner: raw.clone(),
        raw,
        data,
        len,
        kind,
        metadata: String::new(),
        shared: None,
        mem: LaneMem::Plain,
    }
}

/// A check build: is `boxed` a plain owner the facts may claim with `kind`?
/// The facts give `Buffer.alloc` kind 1, and its cell has the Buffer brand.
fn proven_owner_guard(ctx: &mut FnCtx<'_>, boxed: &str, kind: u8) -> (String, String) {
    use crate::expr::byte_cell::owner_guard;
    let brands = admitted_brands(kind);
    let (raw, mut ok) = owner_guard(ctx, boxed, brands[0]);
    for brand in &brands[1..] {
        let (_, other) = owner_guard(ctx, boxed, *brand);
        ok = ctx.block().or(I1, &ok, &other);
    }
    (raw, ok)
}

/// The brands of a cell that is a receiver of `kind`. A Node `Buffer` is a
/// Uint8Array cell with another prototype, and an integer index never reaches
/// a prototype. The element accesses of such a binding hoist their proof for
/// the same pair of brands.
fn admitted_brands(kind: u8) -> Vec<u8> {
    if kind == 1 {
        crate::expr::u8_buffer_read::U8_BRANDS.to_vec()
    } else {
        vec![crate::expr::byte_cell::brand_for_kind(kind)]
    }
}

/// `PERRY_REGION_HEADER=0` reads a proven owner's header at a region entry
/// through the plain address, apart from the element accesses around it.
fn region_header() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| switch_on("PERRY_REGION_HEADER"))
}

/// `PERRY_REGION_PROOF=0` resolves an unproven receiver at every region
/// entry, also where a hoisted access proof of it is live.
pub(super) fn proof_reuse() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| switch_on("PERRY_REGION_PROOF"))
}

/// `PERRY_REGION_VIEWS=0` admits only owners at an unproven receiver and
/// keeps the packed-Array tiers ahead of the region for declared typed
/// arrays (the lowering before views reached the region).
pub(super) fn admit_views() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| perry_hir::fact_flags::switch_on("PERRY_REGION_VIEWS"))
}

/// An unproven receiver: the cell's header admits an owner of `kind`, or a
/// fixed-length view of `kind` over a plain owner (`byte_cell::resolve`:
/// neither resizable, detached nor a native arena, so the view's length
/// word is its exact length and its bytes cannot move or shrink while the
/// call-free region runs). A fixed-length SharedArrayBuffer is such an
/// owner too (R-SAB-VIEW, `Storage::shared`): `lower` runs a second copy of
/// the loop for it whose lanes are `unordered`, so the first copy keeps plain
/// lanes LLVM may vectorize. A frozen, resizable or detached cell misses.
///
/// A binding with a hoisted access proof (`byte_cell::materialize_param`)
/// answers from it: the proof is the same resolution, kept across the
/// iterations of an enclosing loop and dropped by every call.
pub(super) fn admit_cell(
    ctx: &mut FnCtx<'_>,
    id: u32,
    boxed: &str,
    kind: u8,
    slow: &str,
) -> Storage {
    let brands = &admitted_brands(kind);
    let proof = proof_reuse()
        .then(|| {
            ctx.receiver_descriptors
                .byte_view_access(id, brands)
                .cloned()
        })
        .flatten();
    let access = match &proof {
        Some(proof) => crate::expr::byte_cell::proven_access(ctx, proof, boxed, slow),
        None => crate::expr::byte_cell::resolve(ctx, boxed, brands, Owners::MaybeShared, slow),
    };
    let disallowed = ctx.block().and(
        I64,
        &access.word,
        &((1u64 << 16) | (1 << 24) | (1 << 30)).to_string(),
    );
    let plain = ctx.block().icmp_eq(I64, &disallowed, "0");
    branch_guard(ctx, &plain, slow);
    Storage {
        raw: access.raw,
        owner: access.owner,
        data: access.data,
        len: access.len,
        kind,
        metadata: String::new(),
        shared: shared_views().then_some(access.shared),
        mem: LaneMem::Plain,
    }
}

pub(super) fn lane_load(
    ctx: &mut FnCtx<'_>,
    ty: crate::types::LlvmType,
    ptr: &str,
    s: &Storage,
) -> String {
    let metadata = &s.metadata;
    if metadata.is_empty() {
        return crate::expr::byte_cell::lane_load(ctx.block(), s.mem, ty, ptr);
    }
    let value = ctx.block().fresh_reg();
    ctx.block().emit_raw(match s.mem {
        LaneMem::Plain => format!("{value} = load {ty}, ptr {ptr}{metadata}"),
        LaneMem::Unordered => format!(
            "{value} = load atomic {ty}, ptr {ptr} unordered, align {}{metadata}",
            lane_align(ty)
        ),
    });
    value
}
/// A `seq_cst` lane load (R-ATOMICS-REGION), aligned to its width: every
/// owner store is 8-aligned and a view's offset is a multiple of its element
/// size. The region admits only those (`admit_owner` / `admit_cell`), never
/// a host-supplied backing.
pub(super) fn atomic_lane_load(
    ctx: &mut FnCtx<'_>,
    ty: crate::types::LlvmType,
    ptr: &str,
    metadata: &str,
) -> String {
    let align = lane_align(ty);
    let value = ctx.block().fresh_reg();
    ctx.block().emit_raw(format!(
        "{value} = load atomic {ty}, ptr {ptr} seq_cst, align {align}{metadata}"
    ));
    value
}
pub(super) fn lane_store(
    ctx: &mut FnCtx<'_>,
    ty: crate::types::LlvmType,
    value: &str,
    ptr: &str,
    s: &Storage,
) {
    let metadata = &s.metadata;
    if metadata.is_empty() {
        crate::expr::byte_cell::lane_store(ctx.block(), s.mem, ty, value, ptr);
        return;
    }
    // GC_STORE_AUDIT(POINTER_FREE): typed-array numeric lane, never a managed pointer.
    ctx.block().emit_raw(match s.mem {
        LaneMem::Plain => format!("store {ty} {value}, ptr {ptr}{metadata}"),
        LaneMem::Unordered => format!(
            "store atomic {ty} {value}, ptr {ptr} unordered, align {}{metadata}",
            lane_align(ty)
        ),
    });
}

/// `e` reads an element. Lowering such an expression twice would read twice.
pub(super) fn reads_lane(ctx: &FnCtx<'_>, e: &Expr) -> bool {
    let mut found = false;
    perry_hir::tdz_check::for_each_expr_in(e, &mut |e| {
        found |= matches!(
            e,
            Expr::IndexGet { .. }
                | Expr::RegionOut { .. }
                | Expr::Uint8ArrayGet { .. }
                | Expr::BufferIndexGet { .. }
        ) || crate::lower_call::atomics_inline::region_load(ctx, e).is_some()
            || crate::lower_call::dataview_intrinsic::view_access(e).is_some();
    });
    found
}

pub(super) fn disjoint_storage(
    ctx: &mut FnCtx<'_>,
    storage: &mut BTreeMap<u32, Storage>,
    slow: &str,
) {
    if storage.len() < 2 {
        return;
    }
    let mut spans = Vec::new();
    for (id, s) in storage.iter() {
        let wide = ctx.block().zext(I32, &s.len, I64);
        let shift = match s.kind {
            0 | 1 | 8 | STRING_KIND | DATA_VIEW_KIND => 0,
            2 | 3 | 11 => 1,
            4..=6 => 2,
            _ => 3,
        };
        let bytes = ctx.block().shl(I64, &wide, &shift.to_string());
        let end = ctx.block().add(I64, &s.data, &bytes);
        spans.push((*id, s.data.clone(), end));
    }
    for (i, (id, start, end)) in spans.iter().enumerate() {
        for (other, other_start, other_end) in &spans[..i] {
            let separate = owner_proof(ctx, *id, storage[id].kind)
                .zip(owner_proof(ctx, *other, storage[other].kind))
                .is_some_and(|(a, b)| {
                    !a.allocations.is_empty()
                        && !b.allocations.is_empty()
                        && a.allocations.iter().all(|x| !b.allocations.contains(x))
                });
            let verify = separate && crate::verify_facts::enabled();
            if separate && !verify {
                continue;
            }
            let before = ctx.block().icmp_ule(I64, end, other_start);
            let after = ctx.block().icmp_ule(I64, other_end, start);
            let disjoint = ctx.block().or(I1, &before, &after);
            if verify {
                // The allocation sets claim what the span test would prove.
                for local in [*id, *other] {
                    let allocations = owner_fact(ctx, local, storage[&local].kind)
                        .map(|o| o.allocations.clone())
                        .unwrap_or_default();
                    verify_claim(
                        ctx,
                        &disjoint,
                        crate::verify_facts::Fact::Separation,
                        &format!("indexed owners local {id} and local {other}: storage overlaps"),
                        "0.0",
                        serde_json::json!({"local":local,"allocations":allocations}),
                    );
                }
                continue;
            }
            branch_guard(ctx, &disjoint, slow);
        }
    }
    // A region-local domain: never join the sealed-allocation alias domain.
    // The same owner can occur in another region or under a sealed proof.
    let domain = format!("indexed.owner.{}.{}", ctx.func.name, ctx.func.num_blocks())
        .replace('\\', "\\5C")
        .replace('"', "\\22");
    let scope = |id: u32| format!("!{{!\"owner.{id}\", !{{!\"{domain}\"}}}}");
    let ids: Vec<_> = storage.keys().copied().collect();
    for id in &ids {
        let declaration = format!("!{{{}}}", scope(*id));
        ctx.block().call_void(
            "llvm.experimental.noalias.scope.decl",
            &[("metadata", &declaration)],
        );
    }
    for (id, s) in storage.iter_mut() {
        let others = ids
            .iter()
            .filter(|other| *other != id)
            .map(|id| scope(*id))
            .collect::<Vec<_>>()
            .join(", ");
        s.metadata = format!(", !alias.scope !{{{}}}, !noalias !{{{others}}}", scope(*id));
    }
}
