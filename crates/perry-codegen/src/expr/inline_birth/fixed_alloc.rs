//! Fixed births reuse the current nursery cursor. Refusal (including an
//! incremental mark's live birth color) takes the existing collecting helper.
//! No managed pointer crosses that helper except through its original ABI.
use crate::expr::FnCtx;
use crate::types::{I1, I8, I32, I64, PTR};

/// Keep the existing allocator on targets without a little-endian header
/// image and for cells outside the nursery's small-object contract. The
/// emitted fast path writes the target's header words (wasm32: 4-byte
/// pointers, the arena cell's i32 words).
pub(crate) fn eligible(target: &str, size: u64) -> bool {
    let arch = target.split('-').next().unwrap_or_default();
    // Packed header words use the shipped little-endian LP64 ABIs and the
    // wasm32 WASI lowering. Other targets keep the runtime's field-wise
    // initialization.
    // A native frontend host admits no emitted birth at all.
    crate::target_layout::inline_births_admitted(target)
        && (matches!(
            arch,
            "x86_64" | "x86_64h" | "amd64" | "aarch64" | "arm64" | "arm64e"
        ) && !crate::target_layout::target_is_ilp32(target)
            || crate::target_layout::wasm32_lowering(target))
        && size <= 16 * 1024
}

/// The birth's handle, and with `written` an `i1` that is true on the
/// emitted arm (which ran `initialize`) and false on the runtime arm.
fn allocate(
    ctx: &mut FnCtx<'_>,
    size: u64,
    admitted: Option<&str>,
    written: bool,
    initialize: impl FnOnce(&mut FnCtx<'_>, &str) -> String,
    slow: impl FnOnce(&mut FnCtx<'_>) -> String,
) -> (String, Option<String>) {
    let arena = crate::target_layout::inline_arena_layout(ctx.target_triple);
    let class_state = crate::expr::class_arena_state(ctx, size);
    let state = match &class_state {
        Some(state) => state.clone(),
        None => crate::expr::load_inline_arena_state(ctx),
    };
    let bump = crate::expr::arena_bump_bytes(size);
    let blk = ctx.block();
    let (offset_ptr, offset) = super::arena_load(blk, &arena, &state, arena.offset);
    let next = blk.add(I64, &offset, &bump.to_string());
    let (_, limit) = super::arena_load(blk, &arena, &state, arena.limit);
    // The runtime's canonical bump bound is zero during allocate-black.
    // Only descriptor admission remains a separate condition.
    let limit = if let Some(admitted) = admitted {
        blk.select(I1, admitted, I64, &limit, "0")
    } else {
        limit
    };
    let fits = blk.icmp_ule(I64, &next, &limit);
    let entry_pred = blk.label.clone();
    let fast = ctx.new_block("fixed_birth.fast");
    let refused = ctx.new_cold_block("fixed_birth.runtime");
    let merge = ctx.new_block("fixed_birth.ready");
    let fast_label = ctx.block_label(fast);
    let refused_label = ctx.block_label(refused);
    let merge_label = ctx.block_label(merge);
    ctx.block().cond_br(&fits, &fast_label, &refused_label);
    // With a class state the refused arm asks for the
    // next run (non-collecting) and tries the emitted arm once more; only a
    // state that stays closed (a trigger is due, the budget is spent, the
    // descriptor is not admitted) takes the runtime birth.
    let mut retry: Option<(String, String, String)> = None;
    if let Some(class_state) = &class_state {
        ctx.current_block = refused;
        ctx.block()
            .call_void("js_pheap_refill", &[(PTR, class_state)]);
        let blk = ctx.block();
        let (_, offset2) = super::arena_load(blk, &arena, &state, arena.offset);
        let next2 = blk.add(I64, &offset2, &bump.to_string());
        let (_, limit2) = super::arena_load(blk, &arena, &state, arena.limit);
        let limit2 = if let Some(admitted) = admitted {
            blk.select(I1, admitted, I64, &limit2, "0")
        } else {
            limit2
        };
        let fits2 = blk.icmp_ule(I64, &next2, &limit2);
        let retry_pred = blk.label.clone();
        let runtime = ctx.new_cold_block("fixed_birth.runtime_birth");
        let runtime_label = ctx.block_label(runtime);
        ctx.block().cond_br(&fits2, &fast_label, &runtime_label);
        retry = Some((offset2, next2, retry_pred));
        ctx.current_block = runtime;
    }
    let runtime_block = ctx.current_block;
    ctx.current_block = fast;
    let (offset, next) = match &retry {
        Some((offset2, next2, retry_pred)) => {
            let blk = ctx.block();
            let o = blk.phi(I64, &[(&offset, &entry_pred), (offset2, retry_pred)]);
            let n = blk.phi(I64, &[(&next, &entry_pred), (next2, retry_pred)]);
            (o, n)
        }
        None => (offset, next),
    };
    let blk = ctx.block();
    // The existing nursery cursor, no new allocator state.
    super::arena_store(blk, &arena, &next, &offset_ptr);
    let data = blk.load(PTR, &state);
    let raw = blk.gep(I8, &data, &[(I64, &offset)]);
    let fast_value = initialize(ctx, &raw);
    let fast_pred = ctx.block().label.clone();
    ctx.block().br(&merge_label);
    ctx.current_block = if class_state.is_some() {
        runtime_block
    } else {
        refused
    };
    let slow_value = slow(ctx);
    let slow_pred = ctx.block().label.clone();
    ctx.block().br(&merge_label);
    ctx.current_block = merge;
    let written = written.then(|| {
        ctx.block()
            .phi(I1, &[("true", &fast_pred), ("false", &slow_pred)])
    });
    let value = ctx
        .block()
        .phi(I64, &[(&fast_value, &fast_pred), (&slow_value, &slow_pred)]);
    (value, written)
}

/// The original runtime birth remains the slow arm, with its unchanged rooted
/// input contract. UNKNOWN scans tagged and raw box captures; empty closures
/// retain the runtime's POINTER_FREE state. Every slot is written before any
/// call or publication, so an idle nursery birth needs no insertion barrier.
pub(crate) fn closure(
    ctx: &mut FnCtx<'_>,
    info: &str,
    header: &str,
    words: &[String],
    own_slots: usize,
    slow: impl FnOnce(&mut FnCtx<'_>) -> String,
) -> String {
    let size = closure_size(ctx, words.len() + own_slots);
    if !eligible(ctx.target_triple, size) {
        return slow(ctx);
    }
    allocate(
        ctx,
        size,
        None,
        false,
        |ctx, raw| {
            closure_image(
                ctx,
                raw,
                ClosureImageHead {
                    size,
                    arena: true,
                    info,
                    header,
                },
                words,
                own_slots,
            )
        },
        slow,
    )
    .0
}

/// The cell size of a closure with `slots` capture and own slots.
fn closure_size(ctx: &FnCtx<'_>, slots: usize) -> u64 {
    let header_size = crate::target_layout::closure_header_size_bytes(ctx.target_triple);
    8 + header_size + slots as u64 * 8
}

/// FRAMECL S1 (gcaudit/DESIGN_frame_closures.md §1.1): the targets a frame
/// closure is born on. The LP64 native ABIs only: a shadow-stack target
/// (wasm32) links its stack below the handle band, where no closure address
/// may lie, and keeps the heap birth (a compile-time target property).
pub(crate) fn frame_eligible(target: &str) -> bool {
    let arch = target.split('-').next().unwrap_or_default();
    crate::target_layout::inline_births_admitted(target)
        && matches!(
            arch,
            "x86_64" | "x86_64h" | "amd64" | "aarch64" | "arm64" | "arm64e"
        )
        && !crate::target_layout::target_is_ilp32(target)
        && !crate::target_layout::wasm32_lowering(target)
}

/// FRAMECL S1/S2: a closure whose call drops it (the whole-program fate),
/// born in the creating function's frame: one entry slot per birth site,
/// rewritten at each birth (no reference survives the call). The image is
/// the heap birth's, with the arena flag clear. The value is
/// `POINTER_TAG | address`, as for any closure.
///
/// - Not `rooted` (S1): the capture words hold no pointer, and the header
///   words are inert by their encoding, so the slot is a plain alloca.
/// - `rooted` (S2): the slot is the function's entry root record
///   (`alloca_entry_root_record`, one native home range). Every statepoint
///   of the function lists its words while the frame lives, the whole call
///   that drops the closure included; a moving collection rewrites a capture
///   word in place, and the callee and the body read the capture through the
///   closure after their own safepoints. The header words sit in the range
///   too: [`HEADER_WORDS_INERT`] proves no tag decoder takes one for a
///   reference. Every word is written here, at birth, into the frame: no
///   write barrier (the words are roots, visited at every minor).
pub(crate) fn closure_frame(
    ctx: &mut FnCtx<'_>,
    info: &str,
    header: &str,
    words: &[String],
    rooted: bool,
) -> String {
    let size = closure_size(ctx, words.len());
    let slot = if rooted && !unrooted_sabotage() {
        assert!(
            words.len() as u64 <= FRAME_CAPTURE_WORDS,
            "frame closure capture cap"
        );
        ctx.func.alloca_entry_root_record((size / 8) as usize).0
    } else {
        ctx.func.alloca_entry_bytes_aligned(size as u32, 8)
    };
    closure_image(
        ctx,
        &slot,
        ClosureImageHead {
            size,
            arena: false,
            info,
            header,
        },
        words,
        0,
    )
}

/// The negative control of the S2 fixtures (`PERRY_FACTS_SABOTAGE=frame-unrooted`,
/// compile time only): a pointer-capturing frame closure takes the plain slot,
/// so no statepoint lists its words. A fixture whose captured young object a
/// moving minor relocates must then fail; that proves it sees the roots.
fn unrooted_sabotage() -> bool {
    static S: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *S.get_or_init(|| std::env::var("PERRY_FACTS_SABOTAGE").is_ok_and(|v| v == "frame-unrooted"))
}

/// The most capture words a frame closure holds: wpfacts `frame_closures`
/// admits 8 captures, plus the receiver and `new.target`.
const FRAME_CAPTURE_WORDS: u64 = 10;

/// FRAMECL S2 (gcaudit/DESIGN_frame_closures.md §1.2): a native root word is
/// decoded by its tag alone (`POINTER_TAG`, `STRING_TAG`, `BIGINT_TAG`;
/// runtime `gc::root_words::decode_tagged_root_word`). The four header words
/// of a frame closure in the root record never carry one:
/// - the GcHeader word is `size << 32` over the type and flag bytes: its tag
///   half is `size >> 16`, 0 for every frame closure;
/// - the closure header word is `capture_count | shape << 32`: its tag half
///   is the high half of a function-family layout word
///   (`FUNCTION_LAYOUT_WORD + row`, the rows the birth picks from);
/// - `props` is null at birth and stays null (an own-property write keeps
///   the closure on the heap);
/// - `info` is a static address of the image: a user-space address, its tag
///   half is 0.
///
/// An encoding change that breaks one of these fails the build here instead
/// of becoming a stale root.
const HEADER_WORDS_INERT: bool = {
    use crate::nanbox::{BIGINT_TAG, POINTER_TAG, STRING_TAG};
    const fn inert(word_tag_half: u64) -> bool {
        let tag = word_tag_half << 48;
        tag != POINTER_TAG && tag != STRING_TAG && tag != BIGINT_TAG
    }
    let largest = 8 + 24 + FRAME_CAPTURE_WORDS * 8;
    let gc_header = (largest << 32) >> 48;
    let mut shape = crate::runtime_abi::FUNCTION_LAYOUT_WORD as u64;
    let last = shape + crate::runtime_abi::FUNCTION_FAMILY_ROWS as u64;
    let mut shapes_inert = true;
    while shape < last {
        shapes_inert &= inert(shape >> 16);
        shape += 1;
    }
    inert(gc_header) && shapes_inert && inert(0)
};
const _: () = assert!(
    HEADER_WORDS_INERT,
    "a frame closure header word decodes as a root"
);

/// The head of a closure's image.
#[derive(Clone, Copy)]
pub(crate) struct ClosureImageHead<'a> {
    pub(crate) size: u64,
    pub(crate) arena: bool,
    pub(crate) info: &'a str,
    pub(crate) header: &'a str,
}

/// Writes a closure cell's whole image at `raw` (its GcHeader word) and
/// returns the user address as an `i64`: the heap birth's (`arena`: the
/// nursery cell) and the frame birth's.
fn closure_image(
    ctx: &mut FnCtx<'_>,
    raw: &str,
    ClosureImageHead {
        size,
        arena,
        info,
        header,
    }: ClosureImageHead<'_>,
    words: &[String],
    own_slots: usize,
) -> String {
    let header_size = crate::target_layout::closure_header_size_bytes(ctx.target_triple);
    let props_offset = crate::target_layout::closure_props_offset_bytes(ctx.target_triple);
    let info_offset = crate::target_layout::closure_info_offset_bytes(ctx.target_triple);
    let reserved = if words.is_empty() { 0x4000u64 } else { 0 };
    let arena_flag = if arena { 0x02u64 } else { 0 };
    let packed = u64::from(crate::runtime_abi::GC_TYPE_CLOSURE)
        | (arena_flag << 8)
        | (reserved << 16)
        | (size << 32);
    let blk = ctx.block();
    // GC_STORE_AUDIT(INIT): identical idle GcHeader and closure header image.
    blk.store(I64, &packed.to_string(), raw);
    let user = blk.gep(I8, raw, &[(I64, "8")]);
    blk.store(I64, header, &user);
    let body = blk.gep(I8, &user, &[(I64, &info_offset.to_string())]);
    blk.store(PTR, info, &body);
    let props = blk.gep(I8, &user, &[(I64, &props_offset.to_string())]);
    // GC_STORE_AUDIT(INIT): fresh closure's null own-property edge.
    blk.store(PTR, "null", &props);
    for (slot, word) in words.iter().enumerate() {
        let address = blk.gep(
            I8,
            &user,
            &[(I64, &(header_size + slot as u64 * 8).to_string())],
        );
        // GC_STORE_AUDIT(INIT): complete capture range of an idle nursery birth.
        blk.store(I64, word, &address);
    }
    // The body's own slots (`JsFunctionInfo::own_slots`) are born holes.
    for own in 0..own_slots {
        let address = blk.gep(
            I8,
            &user,
            &[(
                I64,
                &(header_size + (words.len() + own) as u64 * 8).to_string(),
            )],
        );
        blk.store(I64, crate::nanbox::TAG_HOLE_I64, &address);
    }
    blk.ptrtoint(&user, I64)
}

/// Only compiler-emitted ordinary layouts enter here: zero integrity, default
/// prototype, and key attributes either default or OPTIONAL. Their birth
/// record is exactly PLAIN_ORDINARY; slots (including optional keys) are holes.
/// The descriptor, registered before generated code runs, supplies the ShapeId.
pub(crate) fn layout(
    ctx: &mut FnCtx<'_>,
    form: crate::target_layout::HeaderForm,
    desc: &str,
    slots: u32,
    class: u32,
) -> String {
    layout_with(ctx, form, desc, slots, class, None).0
}

/// [`layout`], with a complete constructor prologue's values (`(slot, bits)`)
/// written in the emitted arm instead of their holes, as the class birth's
/// compact form does (`fixed_class`): the idle nursery birth is young and
/// unpublished, so they need no barrier. The `i1` is true on that arm; the
/// runtime arm's object holds holes and runs the constructor.
pub(crate) fn layout_with(
    ctx: &mut FnCtx<'_>,
    form: crate::target_layout::HeaderForm,
    desc: &str,
    slots: u32,
    class: u32,
    fields: Option<&[(u32, String)]>,
) -> (String, Option<String>) {
    let size = 8
        + crate::target_layout::object_slot_base_bytes(ctx.target_triple, form)
        + u64::from(slots) * 8;
    let slow = |ctx: &mut FnCtx<'_>| {
        let raw = ctx.block().call(PTR, "perry_alloc_layout", &[(PTR, desc)]);
        ctx.block().ptrtoint(&raw, I64)
    };
    if !eligible(ctx.target_triple, size) {
        return (slow(ctx), None);
    }
    let value = |slot: u32| {
        fields
            .and_then(|f| f.iter().find(|(s, _)| *s == slot))
            .map_or_else(|| crate::nanbox::TAG_HOLE.to_string(), |(_, v)| v.clone())
    };
    // Whole-image templates are immutable and the image plan is exactly
    // what emitted desc.layout_id. Consume that proof instead of reloading
    // and testing old registration sentinels for each object. An opaque or
    // ambiguous descriptor keeps the original checked admission.
    let template = desc
        .strip_prefix('@')
        .and_then(crate::layout_ordinals::descriptor_template_word);
    let (id, registered) = if let Some(word) = template {
        (word.signed(), None)
    } else {
        let id_ptr = ctx.block().gep(
            I8,
            desc,
            &[(I64, &crate::layout_desc::DESC_LAYOUT_ID_OFFSET.to_string())],
        );
        let id = ctx.block().load(I32, &id_ptr);
        let nonzero = ctx.block().icmp_ne(I32, &id, "0");
        let registered = ctx.block().icmp_ne(I32, &id, "-1");
        let registered = ctx.block().and(I1, &nonzero, &registered);
        (id, Some(registered))
    };
    let ilp32 = crate::target_layout::target_is_ilp32(ctx.target_triple);
    allocate(
        ctx,
        size,
        registered.as_deref(),
        fields.is_some(),
        |ctx, raw| {
            let blk = ctx.block();
            // GC_STORE_AUDIT(INIT): runtime mark_layout_object_facts for an ordinary
            // compiler descriptor: PLAIN_ORDINARY, no integrity or descriptor bits.
            let packed = 2u64 | (0x02 << 8) | (0x200 << 16) | (size << 32);
            blk.store(I64, &packed.to_string(), raw);
            let user = blk.gep(I8, raw, &[(I64, "8")]);
            blk.store(I32, &class.to_string(), &user);
            let shape_ptr = blk.gep(I8, &user, &[(I64, "4")]);
            blk.store(I32, &id, &shape_ptr);
            let meta = blk.gep(I8, &user, &[(I64, "8")]);
            if ilp32 {
                // GC_STORE_AUDIT(INIT): unpublished layout object: the ILP32
                // slot-alignment padding word and the meta pointer at 12,
                // both zero as the runtime's finish_layout_object writes them.
                blk.store(I64, "0", &meta);
            } else {
                // GC_STORE_AUDIT(INIT): unpublished layout object, no per-object meta.
                blk.store(PTR, "null", &meta);
            }
            if slots <= 8 || fields.is_some() {
                for slot in 0..slots {
                    let address = blk.gep(I8, &user, &[(I64, &(16 + slot * 8).to_string())]);
                    // GC_STORE_AUDIT(INIT): every declared slot begins absent, or
                    // holds its prologue value in an idle young birth.
                    blk.store(I64, &value(slot), &address);
                }
            } else {
                // A bounded loop avoids replicating a large layout's fill at each site.
                let before = blk.label.clone();
                let fill = ctx.new_block("fixed_birth.holes");
                let done = ctx.new_block("fixed_birth.filled");
                let fill_label = ctx.block_label(fill);
                let done_label = ctx.block_label(done);
                let next = ctx.block().next_reg();
                ctx.block().br(&fill_label);
                ctx.current_block = fill;
                let blk = ctx.block();
                let slot = blk.phi(I64, &[("0", &before), (&next, &fill_label)]);
                let fields = blk.gep(I8, &user, &[(I64, "16")]);
                let address = blk.gep(I64, &fields, &[(I64, &slot)]);
                // GC_STORE_AUDIT(INIT): complete hole fill, no safepoint in this loop.
                blk.store(I64, &crate::nanbox::TAG_HOLE.to_string(), &address);
                blk.emit_raw(format!("{next} = add i64 {slot}, 1"));
                let more = blk.icmp_ult(I64, &next, &slots.to_string());
                blk.cond_br(&more, &fill_label, &done_label);
                ctx.current_block = done;
            }
            ctx.block().ptrtoint(&user, I64)
        },
        slow,
    )
}
