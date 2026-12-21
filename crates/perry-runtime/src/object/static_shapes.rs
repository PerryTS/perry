//! Design step 4: compiler-assigned ("static") ShapeIds, adopted at the
//! ordinary mint.
//!
//! The driver assigns every compiler-nameable birth shape an id in the static
//! band ([`shapes::STATIC_SHAPE_ID_END`]) and generated code embeds it as an
//! immediate. These entry points are the SEEDS: each runs the same mint every
//! shape takes ([`shapes::shape_descriptor_ensure_with_holes`]) with the static
//! id passed as `requested`, so after a seed the facts <-> id pairing lives in
//! the shape record and nowhere else. There is no id-to-shape table.
//!
//! * A class shape (`proto_id = CLASS | class_id`) is seeded by the per-class
//!   mint at class registration, which precedes every instance of the class.
//! * A literal shape (`proto_id = 0`) is seeded before any user module's
//!   init runs, from the program's seed table (`PerryProgramTableV1::seeds`,
//!   WRT step 2): the driver emits each literal id's keys as atoms and its
//!   canonical key list as a cell of the realm image, and each agent links
//!   that list into its canonical keys trie and publishes the record
//!   ([`js_shape_run_static_seed`] — `main` right after `js_gc_init`, every
//!   other agent as it starts, `agent::enter_worker_agent`). A seed whose
//!   keys the driver could not image is minted from its key NAMES through
//!   the same trie. Either way the seeded record's keys ARE the node every
//!   later birth of that key list reaches.
//!
//! Agents: a static id means the same facts in every agent, and each agent's
//! slab gets its own record under it when that agent runs the seed. The
//! worker serializer carries keys and values, never a ShapeId, so an object
//! replayed into another agent is minted there BY FACTS on first sight; the
//! tests in `static_shapes_tests.rs` pin both orders.

use super::shapes;
use crate::array::ArrayHeader;

/// Seed (or find) the birth shape of a class's instances under the static id
/// `requested`. `live` is the class's birth live bound (`>= key_count` for a
/// class born wide, else `key_count`). `requested == 0` means the driver
/// assigned no static id. Returns the id instances are stamped with:
/// `requested` whenever this is the first mint of these facts in this agent,
/// which class registration guarantees. `rep` is the class's birth rep
/// (charter step 5, T1), part of the facts the static id names.
#[unsafe(no_mangle)]
pub extern "C" fn js_object_shape_id_for_class_keys_static(
    keys: u64,
    key_count: u32,
    live: u32,
    class_id: u32,
    requested: u32,
    rep: u64,
) -> u32 {
    let id = shapes::publish_shape_result(shapes::class_birth_shape_ensure(
        keys as usize as *const ArrayHeader,
        key_count,
        live,
        class_id,
        rep,
        Some(ShapeId(requested)).filter(|id| id.0 != 0),
    ));
    // SAFETY: `id` was resolved from this agent's live slab record above.
    unsafe { shapes::note_external_carrier_of_word((id).0) };
    let id = shapes::shape_record_for_word(id).map_or(0, |r| r.identity().0);
    note_static_request("class", requested, id);
    id
}

/// LLVM's `{ i32, ptr }` entry in the generated static seed unit. The
/// pointer names the defining body's one image-owned `JsFunctionInfo`, not a
/// closure object; fresh factory closures with the same body share it.
pub use crate::codegen_abi::ConstFnStaticEntry;
use crate::codegen_abi::{LayoutWord, ShapeId};

/// Seed the FINAL shape of a class with private elements (#11791) under the
/// static id `requested`: the class's birth keys (`keys`, `key_count`, the
/// keys global's canonical list) followed by the private fields' storage keys
/// (`private_packed`, NUL-terminated names in the order construction claims
/// them) as `ENTRY_PRIVATE` entries, the birth live bound `live`, the rep
/// (`F64` lanes of numeric fields, private ones included) and the sorted
/// brand list `brands`. Construction reaches these facts by its ordinary
/// transitions (each claim is a canonical keys edge, each brand a brand
/// transition, each lane the key-add rule), so a completed instance carries
/// this id. Only facts are minted here; no object is stamped.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn js_object_final_shape_id_for_class_keys_static_private(
    keys: u64,
    key_count: u32,
    live: u32,
    class_id: u32,
    requested: u32,
    rep: u64,
    private_packed: *const u8,
    private_len: u32,
    brands: *const u64,
    brand_count: u32,
) -> u32 {
    if private_packed.is_null() && private_len != 0 || brands.is_null() && brand_count != 0 {
        return 0;
    }
    let names: Vec<Vec<u8>> = if private_len == 0 {
        Vec::new()
    } else {
        // SAFETY: compiler-owned rodata of `private_len` bytes.
        let bytes = unsafe { std::slice::from_raw_parts(private_packed, private_len as usize) };
        crate::object::packed_key_names(bytes)
            .into_iter()
            .map(|name| name.to_vec())
            .collect()
    };
    let mut brand_list: Vec<u64> = if brand_count == 0 {
        Vec::new()
    } else {
        // SAFETY: compiler-owned rodata of `brand_count` words.
        unsafe { std::slice::from_raw_parts(brands, brand_count as usize) }.to_vec()
    };
    crate::cold_sort::sort_by(&mut brand_list, |a, b| a.cmp(b));
    brand_list.dedup();
    let scope = crate::gc::RuntimeHandleScope::new();
    let proof = super::canonical_keys::SharedLayout::shape_cache_entry();
    // The receiver's first claim extends the canonical form of its birth list
    // (`ensure_key_in_keys_array_inner`); so does this.
    // `list` is the canonical handle once this agent's trie answered for
    // the list (its node travels to the minted record); `None` keeps the
    // caller's keys word unchanged.
    let (mut list_root, mut count, mut list) = if names.is_empty() {
        (
            scope.root_raw_mut_ptr(keys as usize as *mut ArrayHeader),
            key_count,
            None,
        )
    } else {
        let base = unsafe {
            super::canonical_keys::canonicalize(
                &proof,
                keys as usize as *mut ArrayHeader,
                key_count,
            )
        };
        (
            scope.root_raw_mut_ptr(base.as_ptr()),
            base.len(),
            Some(base),
        )
    };
    for name in &names {
        let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
        let key = scope.root_string_ptr(key);
        let parent = list.expect("a nonempty name list canonicalized its base");
        let next = list_root.with_mut_ptr::<ArrayHeader, _>(|arr| {
            key.with_const_ptr::<crate::StringHeader, _>(|key| unsafe {
                super::canonical_keys::extend_key_with_entry(
                    &proof,
                    parent.rooted_at(arr),
                    key,
                    super::key_attrs::PRIVATE_FIELD_ENTRY,
                )
            })
        });
        count = next.len();
        list = Some(next);
        list_root = scope.root_raw_mut_ptr(next.as_ptr());
    }
    let id = list_root.with_const_ptr::<ArrayHeader, _>(|arr| {
        let summary = unsafe { super::key_attrs::keys_summary_checked(arr, count) };
        let shape_keys: shapes::ShapeKeys = match list {
            Some(list) => list.rooted_at(arr.cast_mut()).into(),
            None => arr.into(),
        };
        shapes::publish_shape_result(shapes::shape_descriptor_intern_with_special(
            shape_keys,
            count,
            live.max(count),
            0,
            shapes::ShapeObjectKind::Ordinary,
            0,
            shapes::class_proto_id(class_id),
            summary,
            rep,
            &[],
            &brand_list,
            Some(ShapeId(requested)).filter(|id| id.0 != 0),
            0,
        ))
    });
    // SAFETY: `id` was resolved from this agent's live slab record above.
    unsafe { shapes::note_external_carrier_of_word((id).0) };
    let id = shapes::shape_record_for_word(id).map_or(0, |r| r.identity().0);
    note_static_request("class-private", requested, id);
    id
}

/// Mint final class/literal facts without stamping an object. Class
/// registration seeds these facts separately from its Any/F64 allocation
/// shape, after all prototype registrations; `requested == 0` requests a dynamic id.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn js_object_final_shape_id_for_class_keys_static_constfn(
    keys: u64,
    key_count: u32,
    live: u32,
    class_id: u32,
    requested: u32,
    rep: u64,
    entries: *const ConstFnStaticEntry,
    entry_count: u32,
) -> u32 {
    let infos = checked_constfn_static_entries(entries, entry_count);
    let id = shapes::publish_shape_result(shapes::final_shape_ensure_constfn(
        keys as usize as *const ArrayHeader,
        key_count,
        live,
        class_id,
        rep,
        &infos,
        Some(ShapeId(requested)).filter(|id| id.0 != 0),
    ));
    // SAFETY: `id` was resolved from this agent's live slab record above.
    unsafe { shapes::note_external_carrier_of_word((id).0) };
    let id = shapes::shape_record_for_word(id).map_or(0, |r| r.identity().0);
    note_static_request("class-constfn", requested, id);
    id
}

/// Promote a completed ordinary object, never an allocation, to a static
/// ConstFn shape. Refusals leave the receiver untouched. Return the refreshed
/// object handle because minting/setup may move it. Keys, body infos and the
/// requested id are compiler-owned permanent-image facts.
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn js_object_finalize_constfn_static(
    object: u64,
    requested: u32,
    packed: *const u8,
    packed_len: u32,
    count: u32,
    live: u32,
    class_id: u32,
    rep: u64,
    entries: *const ConstFnStaticEntry,
    entry_count: u32,
) -> u64 {
    finalize_constfn_static(
        object,
        requested,
        packed,
        packed_len,
        count,
        live,
        class_id,
        rep,
        entries,
        entry_count,
        false,
    )
}

/// Thread reconstruction has completed all stores before this call. Unlike a
/// compiled allocation, its ordinary base rep may be Any; every F64 lane is
/// therefore validated from the current receiver before publishing final facts.
#[allow(clippy::too_many_arguments)]
pub(crate) fn finalize_constfn_static(
    object: u64,
    requested: u32,
    packed: *const u8,
    packed_len: u32,
    count: u32,
    live: u32,
    class_id: u32,
    rep: u64,
    entries: *const ConstFnStaticEntry,
    entry_count: u32,
    rebuilt: bool,
) -> u64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let root = scope.root_raw_mut_ptr(object as usize as *mut super::ObjectHeader);
    let requested = Some(requested).filter(|&id| id != 0);
    let existing =
        requested.and_then(|id| shapes::shape_descriptor_for_word(LayoutWord(id)).map(|d| (id, d)));
    if !rebuilt && existing.is_none() {
        return object;
    }

    // A seeded ShapeId already owns the complete body list and key prefix.
    // Packed names and ABI entries bootstrap an unseeded reconstruction;
    // reparsing them on every factory invocation duplicates shape authority.
    let parsed_infos;
    let infos = if let Some((_, record)) = &existing {
        if record.constfn_infos().is_empty() {
            return object;
        }
        record.constfn_infos()
    } else {
        let Some(parsed) = parse_constfn_static_entries(entries, entry_count) else {
            return object;
        };
        parsed_infos = parsed;
        &parsed_infos
    };
    if packed.is_null() || packed_len == 0 || count == 0 || live < count {
        return object;
    }
    // SAFETY: compiler-owned bytes for this call, containing exact key names.
    let packed = unsafe { std::slice::from_raw_parts(packed, packed_len as usize) };
    let Some(current) = root.with_mut_ptr::<super::ObjectHeader, _>(|obj| unsafe {
        finalized_constfn_facts(
            obj,
            packed,
            count,
            live,
            class_id,
            rep,
            infos,
            rebuilt,
            existing.as_ref().map(|(_, record)| record),
        )
    }) else {
        // Validation only reads inline data and Rust-owned metadata; it cannot collect.
        return object;
    };
    // A record already under the requested id (the seed's, or a worker's
    // installed seed) is the only shape this receiver may take under that
    // id. The mint would either hit it by facts or abort on the miss, and a
    // miss is reachable from an ordinary receiver: equal key NAMES in a
    // different keys array. Compare the complete record here instead; a match
    // is stamped without minting, anything else is a refusal that leaves the
    // receiver untouched.
    if let Some((id, existing)) = existing {
        return root.with_mut_ptr::<super::ObjectHeader, _>(|obj| {
            if final_record_names_receiver(&existing, &current, count, live, rep, infos) {
                // SAFETY: `obj` is the rooted receiver validated above;
                // nothing between that validation and here can collect.
                unsafe { shapes::stamp_object_shape_id_with_carrier_note(obj, LayoutWord(id)) };
                note_static_request("finalized-constfn", id, id);
            }
            obj as usize as u64
        });
    }
    // The mint must be treated as a collection point: the GC call-effects
    // classifier cannot prove it non-collecting (the key-attribute and
    // keys-array resolvers reach a collector). The receiver is therefore
    // rooted across it and re-read below. The raw keys argument is the rooted
    // receiver's keys array; if a collection inside the mint moved it, the
    // minted record names the old address, and the identity check after the
    // mint refuses instead of stamping it. No record sits under `requested`
    // (checked above), so the adoption cannot be refused.
    let (minted, obj) = root.across_mut::<super::ObjectHeader, _>(|| {
        shapes::final_shape_ensure_constfn(
            current.keys as usize as *const ArrayHeader,
            count,
            live,
            class_id,
            rep,
            infos,
            None,
        )
    });
    // Reload and revalidate after the mint; no closure address spans it.
    if let Some(current) = unsafe {
        finalized_constfn_facts(
            obj, packed, count, live, class_id, rep, infos, rebuilt, None,
        )
    } {
        if let Ok(id) = minted {
            // Still check the complete record here, including learned
            // deprecation, before publication.
            if shapes::shape_descriptor_for_word(id)
                .is_some_and(|d| final_record_names_receiver(&d, &current, count, live, rep, infos))
            {
                unsafe { shapes::stamp_object_shape_id_with_carrier_note(obj, id) };
                note_static_request("finalized-constfn", requested.unwrap_or(0), id.0);
            }
        }
    }
    obj as usize as u64
}

/// Whether the shape record `d` describes the validated receiver `current`
/// with the finalized ConstFn facts: the same keys array (identity, not just
/// equal names), bounds, prototype and kind, a birth record with no learned
/// deprecation, and exactly the requested bodies.
fn final_record_names_receiver(
    d: &shapes::ShapeDescriptor,
    current: &shapes::ShapeDescriptor,
    count: u32,
    live: u32,
    rep: u64,
    infos: &[shapes::ConstFnSlotInfo],
) -> bool {
    d.keys == current.keys
        && d.logical_key_count == count
        && d.live_inline_slot_count == live
        && d.proto_id == current.proto_id
        && d.object_kind == current.object_kind
        && d.semantic_generation == 0
        && d.hole_count == 0
        && d.summary == 0
        && d.rep == rep
        && !d.deprecation_pending()
        && d.special_constfn_mask
            == infos
                .iter()
                .filter(|i| i.slot < super::field_rep::REP_SLOTS)
                .fold(0, |mask, i| mask | (1 << i.slot))
        && d.constfn_infos() == infos
}

/// No getter, proxy, or user code runs during this validation. All slots are
/// read from the current rooted receiver and must be ordinary inline data.
unsafe fn finalized_constfn_facts(
    obj: *mut super::ObjectHeader,
    packed: &[u8],
    count: u32,
    live: u32,
    class_id: u32,
    rep: u64,
    infos: &[shapes::ConstFnSlotInfo],
    rebuilt: bool,
    expected: Option<&shapes::ShapeDescriptor>,
) -> Option<shapes::ShapeDescriptor> {
    // A1_UNPROVEN: record-first: obj layout word (kind-A/B question for S0f).
    if obj.is_null()
        || !shapes::shape_word_is_writable(obj)
        || !crate::meta_read!(crate::meta_obj_runtime_born!(obj as *mut _)).is_null()
        // A receiver whose shape names a recorded prototype keeps it: a
        // static class shape names the class's.
        || shapes::object_prototype_word(obj) != 0
    {
        return None;
    }
    let current = shapes::object_shape_descriptor(obj)?;
    if !current.object_kind.is_ordinary_layout()
        || current.logical_key_count != count
        || current.live_inline_slot_count != live
        || current.summary != 0
        || current.hole_count != 0
        || current.semantic_generation != 0
        || current.proto_id != shapes::class_proto_id(class_id)
        || (!rebuilt
            && current.rep
                != infos
                    .iter()
                    .fold(rep, |r, i| super::field_rep::without_lane(r, i.slot)))
        || current.has_constfn_lane()
    {
        return None;
    }
    if let Some(expected) = expected {
        // Identity proves every name and its position, including the logical
        // prefix of a shared backing. Equal text in another list is no proof.
        if current.keys != expected.keys {
            return None;
        }
    } else {
        #[cfg(test)]
        CONSTFN_BOOTSTRAP_NAME_SCANS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let names: Vec<&[u8]> = packed.strip_suffix(&[0])?.split(|&b| b == 0).collect();
        if names.len() != count as usize || names.iter().any(|n| n.is_empty()) {
            return None;
        }
        let (keys, len) =
            super::keys_array_dense_slots(current.keys as usize as *const ArrayHeader);
        if keys.is_null() || len < count as usize {
            return None;
        }
        for (slot, name) in names.iter().enumerate() {
            let mut short = [0; crate::value::SHORT_STRING_MAX_LEN];
            if crate::string::js_string_key_bytes(
                crate::JSValue::from_bits((*keys.add(slot)).to_bits()),
                &mut short,
            )? != *name
            {
                return None;
            }
        }
    }
    let fields = (obj as *const u8).add(std::mem::size_of::<super::ObjectHeader>()) as *const u64;
    if rebuilt {
        if super::field_rep::has_deprecated(rep) {
            return None;
        }
        for slot in 0..count.min(super::field_rep::REP_SLOTS) {
            if super::field_rep::slot_rep(rep, slot) == super::field_rep::REP_F64 {
                let bits = *fields.add(slot as usize);
                if super::field_rep::f64_slot_bits(bits) != Some(bits) {
                    return None;
                }
            }
        }
    }
    for entry in infos {
        // A body past word 0 has no bit in `rep`: the list entry is its lane.
        if entry.slot >= count
            || (entry.slot < super::field_rep::REP_SLOTS
                && super::field_rep::slot_rep(rep, entry.slot) != super::field_rep::REP_SPECIAL)
        {
            return None;
        }
        let bits = *fields.add(entry.slot as usize);
        if super::field_rep_store::constfn_store_info(bits)? != entry.info {
            return None;
        }
        let closure =
            (bits & crate::value::POINTER_MASK) as usize as *const crate::closure::ClosureHeader;
        let info = &*(*closure).info;
        // Arity is checked at method-site prime time. Every closure-specific
        // direct-call exclusion is checked now before making the shape claim.
        if info.code.is_null()
            || !matches!(
                crate::closure::resolve_strategy(info).kind(),
                crate::closure::DispatchKind::Arity(_)
            )
        {
            return None;
        }
        // FN_COMPILED_BODY is an immutable ABI fact: a compiler body is
        // never a native, bound or class constructor. Native permanent-image
        // fixtures keep the general admission check.
        if info.flags & crate::codegen_abi::FN_COMPILED_BODY == 0 {
            #[cfg(test)]
            CONSTFN_NATIVE_ADMISSION_PROBES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            if super::class_registry::is_class_object_value(f64::from_bits(bits))
                || super::global_this::is_function_prototype_object_value(f64::from_bits(bits))
                || super::native_module::bound_native_callable_module_and_method(f64::from_bits(
                    bits,
                ))
                .is_some()
                || info.code == super::global_this::global_this_builtin_noop_thunk as *const u8
                || info.code == super::global_this::global_this_array_thunk as *const u8
            {
                return None;
            }
        }
    }
    Some(current)
}

#[cfg(test)]
per_test_global! {
    static CONSTFN_BOOTSTRAP_NAME_SCANS: std::sync::atomic::AtomicU64 =
        std::sync::atomic::AtomicU64::new(0);
    static CONSTFN_NATIVE_ADMISSION_PROBES: std::sync::atomic::AtomicU64 =
        std::sync::atomic::AtomicU64::new(0);
}

fn checked_constfn_static_entries(
    entries: *const ConstFnStaticEntry,
    entry_count: u32,
) -> Vec<shapes::ConstFnSlotInfo> {
    parse_constfn_static_entries(entries, entry_count)
        .unwrap_or_else(|| invalid_constfn_static_seed())
}

pub(crate) fn parse_constfn_static_entries(
    entries: *const ConstFnStaticEntry,
    entry_count: u32,
) -> Option<Vec<shapes::ConstFnSlotInfo>> {
    if entries.is_null() || entry_count == 0 {
        return None;
    }
    // SAFETY: compiler-owned static data of `entry_count` ABI entries.
    let entries = unsafe { std::slice::from_raw_parts(entries, entry_count as usize) };
    let mut infos = Vec::with_capacity(entries.len());
    let mut previous = None;
    for entry in entries {
        if previous.is_some_and(|slot| entry.slot <= slot) || entry.info.is_null() {
            return None;
        }
        // SAFETY: codegen names a `JsFunctionInfo` in its permanent image.
        let info = unsafe { &*entry.info };
        if info.flags & crate::codegen_abi::FN_PERMANENT_IMAGE == 0 {
            return None;
        }
        infos.push(shapes::ConstFnSlotInfo {
            slot: entry.slot,
            info: entry.info as usize as u64,
        });
        previous = Some(entry.slot);
    }
    Some(infos)
}

#[cold]
fn invalid_constfn_static_seed() -> ! {
    eprintln!("Perry internal error: invalid ConstFn static seed facts");
    std::process::abort();
}

/// The static hit census (`PERRY_STATIC_SHAPE_CENSUS=1`): one stderr line per
/// static-id request — which mint (`seed`, `class`, `typed`), the id
/// requested, the id the mint returned. `requested != got` is a static MISS:
/// the facts were already minted under another id, so births of this content
/// stamp `got` while the guards compare the immediate `requested`. Requests
/// happen at seeds, module init and completed ConstFn reconstruction. A
/// reconstruction requests 0 (lookup by facts), so it must still report the
/// actual published id; other unassigned requests remain outside the census.
pub(crate) fn note_static_request(path: &str, requested: u32, got: u32) {
    static CENSUS_ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if (requested != 0 || path == "finalized-constfn")
        && *CENSUS_ENABLED.get_or_init(|| std::env::var_os("PERRY_STATIC_SHAPE_CENSUS").is_some())
    {
        print_static_request(path, requested, got);
    }
}

/// The census line, off the startup path: formatting is paid only with the knob on.
#[cold]
#[optimize(size)]
#[inline(never)]
fn print_static_request(path: &str, requested: u32, got: u32) {
    let verdict = if requested == got { "hit" } else { "miss" };
    eprintln!("perry-static-shape: {path} requested={requested:#x} got={got:#x} {verdict}");
}

/// Publish the program's static literal seeds in THIS agent: `main` calls
/// this right after `js_gc_init`, a worker before its module body, so every
/// static literal id is published before any user code can mint those facts
/// under a counter id. The seeds are data (`PerryProgramTableV1::seeds`): a
/// seed whose canonical key list is an image cell is linked into the agent's
/// trie and published without allocating; one whose keys the driver could
/// not image is minted from its names.
///
/// Once per agent ([`ShapeTable::claim_static_seed`]): an embedder runs it
/// when it sets up the agent's heap, before its native realm bootstrap
/// allocates, and the compiled entry it calls next (`perry_module_init`, a
/// browser `__eval_v2`) runs it again; the later call returns here. It must:
/// the first run keyed the function family records and adopted the band,
/// so the built-in records are no longer the ones table creation adopted.
///
/// Every call in one agent reads the same image, so the later call has
/// nothing left to publish:
/// - the program table is `layout_image().program` (below), the agent's
///   bound image: `bind_layout_image` (class_image.rs:700) stores it once
///   (`get_or_init`, :710) and asserts that a repeated bind names the same
///   image (:722), so a second entry of another program image aborts in its
///   own `js_gc_init_with_layouts` (gc/mod.rs:1336) before it reaches this
///   call; the one exception, a catalog-only image (`--native-dynamic-layouts`:
///   no seed, no lazy span, `is_catalog_only_image`), has nothing to seed. A
///   first seed run before any bind binds the runtime image the same way, so
///   a later program bind asserts too. The agent's slab is sized from that
///   same image (`ShapeSlab::new_agent`, shapes_store/slab.rs:22).
/// - the seed image and the static band are the link-time symbols
///   `PROGRAM_SEED_IMAGE` and `PROGRAM_STATIC_BAND` (below): one definition
///   per link, the same for every image linked into the binary.
#[unsafe(no_mangle)]
pub extern "C" fn js_shape_run_static_seed() {
    if !crate::state::state().shapes.claim_static_seed() {
        return;
    }
    // SAFETY: a valid layout image names the program's table (never null).
    let program = unsafe { &*super::class_image::layout_image().program };
    let walk_skipped;
    // R-KEYED-BUILTINS: the band this agent adopted, if any.
    let adopted_band;
    {
        // SEEDLINK S3 order (GC review): trace and evacuation decode an
        // object's slots from its record, so no collection runs in this agent
        // until its static-band records are born. A collection owed while
        // the atoms, the born records and the seeds that still publish go in
        // runs when this scope closes, after them.
        let _no_gc = crate::gc::GcSuppressScope::new();
        // Canonical image atoms must precede the seeds: an image list is
        // linked under its atoms, and a by-names mint stores the atoms the
        // pools find. Descriptors still follow the seeds and share their ids.
        super::layout_desc::seed_static_atoms();
        // R-STATIC-BAND S1: the primary agent adopts the program's band
        // (its trie's node column and edge index) in place; every other
        // agent births from the read-only seed image.
        let band = claim_static_band();
        // SAFETY: the program's table: `count` seeds follow its header.
        reserve_for_seeds(unsafe { program.seeds() }, band.is_none());
        // SEEDLINK S2: the seeds' lists are the agent's first trie nodes
        // (birth copies them from the image), so they go in before any other
        // list.
        let adopted = install_image_seeds(program, band);
        adopted_band = band.filter(|_| adopted);
        #[cfg(debug_assertions)]
        STATIC_RECORDS_BORN.with(|born| born.set(true));
        // R-STATIC-BAND S3 (R-DESC-ROW): the adopted band's descriptor rows
        // install from their band nodes; the walk below returns early for
        // each of them.
        walk_skipped = match (adopted, band) {
            (true, Some(band)) => {
                // SAFETY: this agent's adopted band, before the walk.
                let born = unsafe { super::layout_desc::birth_band_desc_rows(program, band) };
                band_completes_the_walk(program, band, born)
            }
            _ => false,
        };
    }
    // R-CLASS-DECL-IMAGE: the surfaced compiled classes' unbuilt holder words,
    // in every agent, before module init.
    super::class_registry::declarations::publish_image_holders(program);
    // The function family records take their info keys before any closure is
    // observed; no closure exists before the seeds are in.
    crate::state::state()
        .shapes
        .key_function_families(adopted_band);
    run_startup_walk(program, walk_skipped);
    crate::object::layout_probe::report_row_colours_verified();
}

/// R-STATIC-BAND S4.1 (R-BAND-COMPLETE): the startup walk has nothing left
/// to do in the primary agent that adopted `band` and installed `born` of
/// its descriptor rows: the driver marked the band complete (every other
/// descriptor of the walked section is one the walk leaves unchanged), the
/// program has no lazy span (whose walk goes around it), and every row is
/// installed (a row left out is the walk's to compute).
fn band_completes_the_walk(
    program: &crate::codegen_abi::PerryProgramTableV1,
    band: &crate::codegen_abi::PerryStaticBandV1,
    born: u32,
) -> bool {
    band.complete != 0 && program.lazy_count == 0 && born == band.desc_row_count
}

/// Object model step 0: atoms and compiler-owned layouts, after the
/// hash-band seeds (a by-facts hit keeps their ids). Skipped as a whole when
/// [`band_completes_the_walk`] (never row by row: a walk row that returns
/// without installing still pays its descriptor reads). Under
/// `PERRY_SEED_IMAGE_VERIFY` a skipped walk is checked: every row must be one
/// the walk leaves unchanged.
#[inline(always)]
fn run_startup_walk(program: &crate::codegen_abi::PerryProgramTableV1, walk_skipped: bool) {
    if !walk_skipped {
        super::layout_desc::register_static_layouts_in(program);
    } else if super::canonical_keys::seed_image_verifies() {
        super::layout_desc::verify_skipped_walk();
    }
}

#[cfg(debug_assertions)]
crate::perry_thread_local! {
    /// This agent's static-band seed records are born
    /// ([`js_shape_run_static_seed`] has installed its seeds).
    static STATIC_RECORDS_BORN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// SEEDLINK S3 order (GC review): an object stamped with a program static
/// row (a link-time row above the native rows: the seeds' and every other
/// compiler-assigned layout) is decoded from its record, so none is read,
/// traced or copied in an agent before that agent's static-band records are
/// born. Called where the decoder takes an object's record and where a
/// worker's realm copy reads a cell's word.
#[cfg(debug_assertions)]
pub(crate) fn debug_assert_static_row_born(word: u32) {
    use crate::codegen_abi::{LayoutWord, LAYOUT_TAG, NATIVE_LAYOUT_ROWS};
    let word = LayoutWord(word);
    if word.0 & LAYOUT_TAG == 0 || word.band() != 0 {
        return;
    }
    let row = word.row().0;
    if row < NATIVE_LAYOUT_ROWS || row >= super::class_image::layout_image().static_rows {
        return;
    }
    assert!(
        STATIC_RECORDS_BORN.with(|born| born.get()),
        "an object of static layout word {:#x} is decoded before this agent's static-band records are born",
        word.0
    );
}

/// R-SEED-IMAGE P1: the agent's layout state is sized from the program
/// table's counts before the seeds publish into it: one exact-facts entry per
/// seed, and at most one trie node (and edge) per key of an image list (a
/// list shares the nodes of its prefixes, so this bounds what the links add).
/// The atom table is already born at its full size (`AtomTable::born`).
pub(crate) fn reserve_for_seeds(seeds: &[crate::codegen_abi::PerryStaticSeedV1], nodes: bool) {
    // An adopted band brings its node column, edge index and exact-facts
    // index at their size.
    if nodes {
        let nodes: usize = seeds
            .iter()
            .filter(|seed| !seed.list.is_null())
            .map(|seed| seed.key_count as usize)
            .sum();
        super::canonical_keys::reserve_nodes(nodes);
        crate::state::state().shapes.reserve_facts(seeds.len());
    }
}

/// True when this agent adopted `band`.
fn install_image_seeds(
    program: &crate::codegen_abi::PerryProgramTableV1,
    band: Option<&'static crate::codegen_abi::PerryStaticBandV1>,
) -> bool {
    let mut band_adopted = false;
    // SAFETY: the program's table: `count` seeds follow its header.
    let seeds = unsafe { program.seeds() };
    #[cfg(all(feature = "wasm-image-selftest", target_family = "wasm"))]
    let before = SEED_BY_NAMES_MINTS.with(|count| count.get());
    match program_seed_image().filter(|image| image.seed_count as usize == seeds.len()) {
        Some(image) => {
            let verify = image.verify != 0;
            if verify {
                super::canonical_keys::set_seed_image_verifies();
                // R-STATIC-BAND S4.6: the built-in records table creation
                // adopted, before the family records take their keys.
                crate::state::state().shapes.verify_builtin_records();
            }
            // SAFETY: the program's seed image: its entries and nodes.
            let (entries, nodes) = unsafe { (image.seeds(), image.nodes()) };
            // Birth copies the image's nodes into the agent's trie; the seeds
            // then publish their lists on them. A trie that already holds a
            // list links each seed from its keys instead.
            // SEEDLINK S3: then the plain seeds' records are born from
            // their rows; the other seeds publish as before.
            let mut born_rows = vec![0u64; seeds.len().div_ceil(64)];
            let (born, records) = {
                let _no_gc = crate::gc::GcSuppressScope::new();
                // SAFETY: the program's seed image's nodes and rows; GC is
                // suppressed.
                unsafe {
                    // GC review C1: only the primary's claimed band is adopted;
                    // a worker (or a refused adoption) births its own trie
                    // from the read-only image rows `nodes`.
                    // The exact-facts index is adopted with the trie or not
                    // at all (checked first, so a refusal changes nothing).
                    let shapes = &crate::state::state().shapes;
                    let adopted = band.is_some_and(|band| {
                        shapes.band_facts_adoptable(band)
                            && super::canonical_keys::band::adopt_static_band(band, nodes.len())
                    });
                    if let (true, Some(band)) = (adopted, band) {
                        if !shapes.adopt_band_facts(band) {
                            super::canonical_keys::broken_seed_image(
                                "the band's exact-facts index was refused after its trie was adopted",
                            );
                        }
                    }
                    if adopted && verify {
                        if let Some(what) =
                            super::canonical_keys::band::adopted_band_differs(nodes, entries, seeds)
                        {
                            super::canonical_keys::broken_seed_image(&format!(
                                "the adopted static band differs from the computed trie: {what}"
                            ));
                        }
                        eprintln!(
                            "perry-static-band: verified ({} nodes, {} edges, {} facts buckets, image storage)",
                            nodes.len(),
                            band.map_or(0, |band| band.edge_len),
                            band.map_or(0, |band| band.facts_len)
                        );
                    }
                    band_adopted = adopted;
                    let born = adopted || super::canonical_keys::birth_seed_nodes(nodes);
                    let records = if born {
                        shapes::birth_seed_records(
                            seeds,
                            entries,
                            &mut born_rows,
                            adopted,
                            band.filter(|_| adopted)
                                .and_then(|band| shapes::BandRows::of(band, seeds.len())),
                        )
                    } else {
                        0
                    };
                    (born, records)
                }
            };
            for (i, (seed, entry)) in seeds.iter().zip(entries).enumerate() {
                if born_rows[i / 64] >> (i % 64) & 1 != 0 {
                    if seed.key_count == 0 {
                        // R-CLASS-ROW: the copied keyless record's indexes.
                        // SAFETY: as `birth_unbanded_row`; the record is in.
                        unsafe { shapes::index_keyless_class_row(seed, entry) };
                    }
                    // SAFETY: a born row's request, read for the census.
                    census_layout_request("seed", seed.request, unsafe {
                        (*seed.request).layout_word
                    });
                    continue;
                }
                // R-STATIC-BAND S4.4 (R-RECORD-IMAGE): an unbanded row's
                // record is the row's, born here in seed order.
                let unbanded =
                    crate::codegen_abi::SEED_RECORD_IMAGED | crate::codegen_abi::SEED_RECORD_UNBANDED;
                // SAFETY: the trie was born from this image (`born`); the
                // whole seed install runs with collection suppressed.
                if born
                    && entry.flags & unbanded == unbanded
                    && unsafe { shapes::birth_unbanded_row(seed, entry, band_adopted) }
                {
                    // SAFETY: a born row's request, read for the census.
                    census_layout_request("seed", seed.request, unsafe {
                        (*seed.request).layout_word
                    });
                    continue;
                }
                install_seed(seed, born.then_some(*entry));
            }
            if verify && band.is_some() && born {
                let (edges, edge_slots, edge_dist) =
                    super::canonical_keys::band::edge_index_stats();
                let (facts, facts_slots, facts_image, facts_dist) =
                    crate::state::state().shapes.facts_index_stats();
                eprintln!(
                    "perry-static-band: records verified (edges {edges}/{edge_slots} probe {edge_dist}, facts {facts}/{facts_slots} probe {facts_dist} image={facts_image})"
                );
            }
            #[cfg(debug_assertions)]
            shapes::verify_extras_owners();
            if verify {
                let (extended, image) = shapes::verify_extras_owners();
                crate::raw_stderr::Line::new()
                    .str("perry-seed-image: extension owners verified (")
                    .dec(u64::from(extended))
                    .str(" records, ")
                    .dec(u64::from(image))
                    .str(" in the image)")
                    .emit();
                eprintln!(
                    "perry-seed-image: seeds verified ({} seeds, {} nodes, born={}, {} plain lists, records born={})",
                    seeds.len(),
                    nodes.len(),
                    born,
                    super::canonical_keys::plain_lists_verified(),
                    records
                );
                if band_adopted {
                    let (plain, constfn) = shapes::copied_records_verified();
                    eprintln!(
                        "perry-seed-image: copied records verified ({plain} plain, {constfn} constfn)"
                    );
                }
            }
        }
        None => {
            for seed in seeds {
                install_image_seed(seed);
            }
        }
    }
    #[cfg(all(feature = "wasm-image-selftest", target_family = "wasm"))]
    {
        let by_names = SEED_BY_NAMES_MINTS.with(|count| count.get() - before);
        let unimageable = seeds
            .iter()
            .filter(|seed| seed.keys.is_null() || seed.list.is_null())
            .count();
        assert_eq!(
            by_names as usize, unimageable,
            "an imageable seed fell back to a by-names mint"
        );
        eprintln!(
            "wasm static seeds: {} seeds, {} image, {by_names} by-names mints",
            seeds.len(),
            seeds.len() - unimageable
        );
    }
    band_adopted
}

#[cfg(all(feature = "wasm-image-selftest", target_family = "wasm"))]
crate::perry_thread_local! {
    static SEED_BY_NAMES_MINTS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// A seed's image cell that is not the canonical list of its keys in this
/// agent (the link refused it, or another list holds its sequence): a broken
/// image. A test observes it as a panic.
#[cold]
#[inline(never)]
fn seed_list_not_canonical() -> ! {
    const MESSAGE: &str = "Perry internal error: a static seed's image key list is not the \
                           canonical list of its keys (seeds link first, one cell per key \
                           sequence, and the link must accept the cell)";
    #[cfg(test)]
    panic!("{MESSAGE}");
    #[cfg(not(test))]
    {
        eprintln!("{MESSAGE}");
        std::process::abort();
    }
}

/// The program's seed image: the driver's seed unit defines it, a runtime
/// without a program (or a dylib, a wasm or dynamic-layout image) has this
/// empty one.
#[cfg(not(target_family = "wasm"))]
#[used(linker)]
#[linkage = "weak"]
#[unsafe(export_name = "perry_program_seed_image")]
static PROGRAM_SEED_IMAGE: crate::codegen_abi::PerrySeedImageV1 =
    crate::codegen_abi::PerrySeedImageV1::EMPTY;

/// R-STATIC-BAND: the program's static band: the driver's seed unit defines
/// it (writable arrays, immutable header); a runtime without one has this
/// empty one.
#[cfg(not(target_family = "wasm"))]
#[used(linker)]
#[linkage = "weak"]
#[unsafe(export_name = "perry_program_static_band")]
static PROGRAM_STATIC_BAND: crate::codegen_abi::PerryStaticBandV1 =
    crate::codegen_abi::PerryStaticBandV1::EMPTY;

/// R-PROTO-STATIC: the program's static proto pages: the driver's seed unit
/// defines them (zero-filled writable pages, immutable header) when a band
/// descriptor row names a class prototype; a runtime without them has none.
#[cfg(not(target_family = "wasm"))]
#[used(linker)]
#[linkage = "weak"]
#[unsafe(export_name = "perry_program_proto_pages")]
static PROGRAM_PROTO_PAGES: crate::codegen_abi::PerryProtoPagesV1 =
    crate::codegen_abi::PerryProtoPagesV1::EMPTY;

/// Debug only: is `rows` the link-time program band's exact-facts array?
/// (A test-built band array never is: the weak symbol is EMPTY there.)
#[cfg(all(debug_assertions, not(target_family = "wasm")))]
pub(super) fn is_program_band_facts(rows: *const u8) -> bool {
    let band = std::hint::black_box(std::ptr::addr_of!(PROGRAM_STATIC_BAND));
    // SAFETY: the linker's definition of the symbol: an immutable header.
    let facts = unsafe { (*band).facts };
    !rows.is_null() && rows == facts.cast_const().cast::<u8>()
}

/// The band has been claimed (by the primary agent, once). Never reset, not
/// by `perry_image_restart_v1` either: the band's tables and the ConstFn
/// headers of its rows (`ShapeRecord::with_image_extras`) are the claiming
/// agent's writable state and keep what it learned. The seeds of the next
/// run find the first run's records present ([`install_seed`] returns on
/// `published_static_request`); one that is gone is published with a heap
/// extension. So no header ever gets a second record, and the order of
/// retirement and re-seeding does not matter.
static BAND_CLAIMED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// R-STATIC-BAND S1: the program's static band for THIS agent to adopt, or
/// `None`: off under external-gc (gc review Q-G1) and on wasm; only the
/// primary agent claims it, once (gc review C1: a worker, or any second
/// agent, never reads the adopted tables); the band's row layout must be the
/// runtime's (`perry_abi::static_band_fingerprint`), and the program must
/// have its seed image (the band is laid out from it).
fn claim_static_band() -> Option<&'static crate::codegen_abi::PerryStaticBandV1> {
    #[cfg(target_family = "wasm")]
    return None;
    #[cfg(not(target_family = "wasm"))]
    {
        if cfg!(feature = "external-gc")
            || crate::agent::current_agent() != crate::agent::PRIMARY_AGENT
        {
            return None;
        }
        let image = program_seed_image()?;
        let band = std::hint::black_box(std::ptr::addr_of!(PROGRAM_STATIC_BAND));
        // SAFETY: the linker's definition of the symbol: an immutable header.
        let band = unsafe { &*band };
        if band.fingerprint != perry_abi::static_band_fingerprint()
            || band.node_count != image.node_count + 1 + band.desc_nodes
        {
            return None;
        }
        // R-STATIC-BAND S3 (R-DESC-ROW): every descriptor row names a linked
        // descriptor with an image list and band nodes past the image's.
        let image_nodes = image.node_count + 1;
        // SAFETY: the band's descriptor rows: `desc_row_count` rows.
        let rows = unsafe { band.desc_rows() };
        if rows.iter().any(|row| {
            row.desc.is_null()
                // SAFETY: a linked descriptor of the program's image.
                || unsafe { (*row.desc.cast::<super::layout_desc::PerryLayoutDesc>()).image_keys }
                    .is_null()
                || row.node == 0
                || row.node >= band.node_count
                || row.first_new > row.end_new
                || (row.first_new < row.end_new
                    && (row.first_new < image_nodes || row.end_new > band.node_count))
        }) {
            return None;
        }
        if BAND_CLAIMED.swap(true, std::sync::atomic::Ordering::AcqRel) {
            return None;
        }
        // The descriptor nodes witness the image list of the first row
        // through them (their data `addr` is 0): filled once, by the one
        // agent that claimed the band, before its adoption reads them.
        for row in rows {
            // SAFETY: as above.
            let cell =
                unsafe { (*row.desc.cast::<super::layout_desc::PerryLayoutDesc>()).image_keys };
            for id in row.first_new..row.end_new {
                // SAFETY: a band node row (`id < node_count`), unread so far.
                unsafe { (*band.nodes.add(id as usize)).addr = cell as *const u8 };
            }
        }
        // R-PROTO-STATIC: the claim is the proof that this agent is the one
        // primary that keeps the program's compiled class identity words in
        // its static pages (the rows' prototype cells name them).
        let pages = std::hint::black_box(std::ptr::addr_of!(PROGRAM_PROTO_PAGES));
        // SAFETY: the linker's definition of the symbol: an immutable header
        // naming zero-filled writable pages, adopted by this agent only.
        let pages = unsafe { &*pages };
        // R-CLASS-ROW: the image rows of class contents hold the address of
        // their class's word in these pages, so an agent that does not keep
        // its words there cannot copy them: it births from the seed image.
        // SAFETY: as above; no class word of these pages is written yet.
        if pages.page_count != 0 && !unsafe { shapes::adopt_program_proto_pages(pages) } {
            return None;
        }
        Some(band)
    }
}

/// The seed image birth links from, if the program has one. Read through the
/// address (the definition is weak: the program's replaces it at link time).
///
/// SEEDSHAPE1: taken under external-gc too. The image is perry-abi rows (no
/// runtime struct is laid out in it), its list cells are static image cells
/// the host never owns, and birth puts its nodes and records into the agent's
/// trie and shape slab, never into the host heap. Only the static band
/// depends on the runtime (its fingerprint) and on the GC mode:
/// [`claim_static_band`] still refuses it under external-gc, so such an agent
/// births its trie from the read-only rows, as a worker does.
fn program_seed_image() -> Option<&'static crate::codegen_abi::PerrySeedImageV1> {
    #[cfg(target_family = "wasm")]
    return None;
    #[cfg(not(target_family = "wasm"))]
    {
        let image = std::hint::black_box(std::ptr::addr_of!(PROGRAM_SEED_IMAGE));
        // SAFETY: the linker's definition of the symbol: an immutable image.
        let image = unsafe { &*image };
        (image.seed_count != 0).then_some(image)
    }
}

/// R-CLASS-KEY-CELL B1: the program's empty key list cell (an immutable
/// image list of no keys), if its seed image names one. Read whatever the
/// seed count: a program can hold keys globals of no keys and no seed.
pub(crate) fn program_empty_list() -> Option<*mut ArrayHeader> {
    #[cfg(target_family = "wasm")]
    return None;
    #[cfg(not(target_family = "wasm"))]
    {
        let image = std::hint::black_box(std::ptr::addr_of!(PROGRAM_SEED_IMAGE));
        // SAFETY: the linker's definition of the symbol: an immutable image.
        let list = unsafe { (*image).empty_list };
        (!list.is_null()).then_some(list as *mut ArrayHeader)
    }
}

/// One seed: link its image key list and publish the record, or, without an
/// image list (the driver imaged no list, or the cell does not hold the
/// atoms' strings), mint by names.
pub(crate) fn install_image_seed(seed: &crate::codegen_abi::PerryStaticSeedV1) {
    install_seed(seed, None);
}

/// The computed link of an imaged seed must reach the list the image linked
/// and mint no node (`PERRY_SEED_IMAGE_VERIFY`): it re-validates the cell key
/// by key and probes every level.
///
/// # Safety
/// As [`super::canonical_keys::link_image_list`]; GC is suppressed.
#[cold]
#[inline(never)]
unsafe fn verify_seed_link(
    seed: &crate::codegen_abi::PerryStaticSeedV1,
    imaged: super::canonical_keys::CanonicalKeys,
) {
    let minted = super::canonical_keys::trie_minted();
    let keys = std::slice::from_raw_parts(
        seed.keys as *const super::layout_desc::PerryLayoutKey,
        seed.key_count as usize,
    );
    let computed = super::canonical_keys::link_image_list(
        &super::canonical_keys::SharedLayout::shape_cache_entry(),
        keys,
        seed.list as *mut ArrayHeader,
    );
    let same = computed.is_some_and(|c| {
        c.node() == imaged.node() && c.view().arr() as usize == imaged.view().arr() as usize
    });
    if !same || super::canonical_keys::trie_minted() != minted {
        super::canonical_keys::broken_seed_image("the computed link of a seed differs");
    }
}

fn install_seed(
    seed: &crate::codegen_abi::PerryStaticSeedV1,
    image: Option<crate::codegen_abi::PerrySeedImageEntryV2>,
) {
    let count = seed.key_count;
    let proto = shapes::seed_proto_id(seed);
    if count == 0 && seed.class_id != 0 {
        // R-CLASS-ROW: a class content without keys: no list to link.
        publish_layout_facts(
            "class",
            std::ptr::null::<ArrayHeader>().into(),
            0,
            seed.live,
            proto,
            seed.rep,
            &[],
            seed.request,
        );
        return;
    }
    if count == 0 || seed.packed.is_null() || seed.packed_len == 0 {
        return;
    }
    let path = if seed.class_id != 0 {
        "class"
    } else if seed.constfn_count == 0 {
        "seed"
    } else {
        "seed-constfn"
    };
    if let Some(word) = unsafe { shapes::published_static_request(seed.request, count) } {
        census_layout_request(path, seed.request, word);
        return;
    }
    let linked = if seed.keys.is_null() || seed.list.is_null() {
        None
    } else {
        // Linking allocates nothing from the heap, as layout registration.
        let _no_gc = crate::gc::GcSuppressScope::new();
        match image.filter(|entry| entry.node != crate::codegen_abi::SEED_IMAGE_NO_NODE) {
            // SAFETY: the agent's trie was born from the program's seed
            // image, which names this seed's list and node.
            Some(entry) => unsafe {
                let keys = super::canonical_keys::seed_image_node_keys(
                    &super::canonical_keys::SharedLayout::shape_cache_entry(),
                    entry.node,
                    seed.list as *mut ArrayHeader,
                    count,
                    entry.flags & crate::codegen_abi::SEED_KEYS_PLAIN != 0,
                );
                if super::canonical_keys::seed_image_verifies() {
                    verify_seed_link(seed, keys);
                }
                Some(keys)
            },
            // SAFETY: `keys` is `count` compiler-owned key records of this
            // program and `list` the user address of its image cell.
            None => unsafe {
                let keys = std::slice::from_raw_parts(
                    seed.keys as *const super::layout_desc::PerryLayoutKey,
                    count as usize,
                );
                super::canonical_keys::link_image_list(
                    &super::canonical_keys::SharedLayout::shape_cache_entry(),
                    keys,
                    seed.list as *mut ArrayHeader,
                )
            },
        }
    };
    let Some(keys) = linked else {
        // R-CLASS-KEYS-IMAGE: an image cell the driver emitted may already be
        // a class keys global's value; minting by names would give the
        // record another list than the objects born from that global.
        if !seed.list.is_null() {
            seed_list_not_canonical();
        }
        if seed.constfn_count == 0 {
            seed_plain_by_names(
                seed.request,
                seed.packed,
                seed.packed_len,
                count,
                seed.live,
                seed.rep,
            );
        } else {
            seed_plain_constfn_by_names(
                seed.request,
                seed.packed,
                seed.packed_len,
                count,
                seed.live,
                seed.rep,
                seed.constfn,
                seed.constfn_count,
            );
        }
        return;
    };
    let keys = keys.view();
    // R-CLASS-KEYS-IMAGE: a class keys global of this content holds the
    // seed's cell from the link on, so the cell must be the canonical list of
    // its key sequence in this agent. The seeds are linked before any other
    // list of the agent, and the driver emits one cell per key sequence, so a
    // linked seed always finds its own cell; anything else is a broken image.
    if keys.arr() as usize != seed.list as usize {
        seed_list_not_canonical();
    }
    // R-CLASS-KEY-CELL: a list-only row (a class content's key list; no
    // request) publishes no record: the class's own mint does, on the
    // prototype its class implies. R-CLASS-ROW: a class content with a
    // request is published here, on its class's identity.
    if seed.request.is_null() {
        return;
    }
    if seed.constfn_count == 0 {
        publish_layout_facts(
            path,
            keys.into(),
            count,
            seed.live,
            proto,
            seed.rep,
            &[],
            seed.request,
        );
    } else {
        final_layout_constfn(
            keys.into(),
            count,
            seed.live,
            0,
            seed.request,
            seed.rep,
            seed.constfn,
            seed.constfn_count,
        );
    }
}

/// The canonical keys node for `names`, built exactly as a class keys array
/// is (`js_build_class_keys_array`): a temporary list of the names,
/// then the canonical trie.
///
/// A seed runs before any module's pool; the builder mints each name's atom
/// first, so the canonical copy stores the atoms the pools find later
/// (`build_keys_source_array`).
///
/// # Safety
/// May collect; holds no caller object.
pub(crate) unsafe fn canonical_keys_for_names(names: &[&[u8]]) -> super::ObjectKeys {
    let arr = super::alloc::build_keys_source_array(std::ptr::null_mut(), 0, names);
    crate::gc::layout_init_all_pointer_slots(arr as *mut u8);
    super::canonical_keys::canonicalize(
        &super::canonical_keys::SharedLayout::shape_cache_entry(),
        arr,
        names.len() as u32,
    )
    .view()
}

/// The function family records' own keys `[length, name]`
/// (`length`, `name`, in that order), each non-writable,
/// non-enumerable and configurable: the keys node all nine family records
/// share. The atoms are image strings, so the canonical list is the one
/// allocation; `None` when the image does not carry them.
///
/// # Safety
/// The agent's shape table exists; collection is suppressed.
pub(crate) unsafe fn function_family_keys(constructing: bool) -> Option<super::ObjectKeys> {
    use super::key_attrs::{ENTRY_NON_CONFIGURABLE, ENTRY_NON_ENUMERABLE, ENTRY_NON_WRITABLE};
    use super::layout_desc::{layout_key_off, PerryLayoutKey, StaticAtom};
    use perry_abi::FUNCTION_FAMILY_KEYS as KEYS;
    // `length` and `name`: non-writable, non-enumerable; a constructing
    // family's `prototype`: writable, non-enumerable, non-configurable
    // (`closure::shape::FAMILY_PROTOTYPE_POS`).
    const _: () = assert!(
        KEYS[0].1 == ENTRY_NON_WRITABLE | ENTRY_NON_ENUMERABLE
            && KEYS[1].1 == ENTRY_NON_WRITABLE | ENTRY_NON_ENUMERABLE
            && KEYS[2].1 == ENTRY_NON_ENUMERABLE | ENTRY_NON_CONFIGURABLE
    );
    let key = |atom: *const StaticAtom, slot: u32| PerryLayoutKey {
        atom,
        slot,
        attrs: KEYS[slot as usize].1,
        _pad: 0,
        off: layout_key_off(slot),
    };
    let keys = [
        key(&raw const super::runtime_layouts::FAMILY_ATOM_LENGTH, 0),
        key(&raw const super::runtime_layouts::FAMILY_ATOM_NAME, 1),
        key(&raw const super::runtime_layouts::BP_ATOM_PROTOTYPE, 2),
    ];
    let keys = if constructing { &keys[..] } else { &keys[..2] };
    let shared = super::canonical_keys::SharedLayout::shape_cache_entry();
    // R-STATIC-BAND S3 (R-FAMILY-CELLS): the program's image cell of this
    // list, linked without allocating; a program without one (or a cell the
    // link refuses) builds the list.
    if let Some(cell) = program_family_list(constructing) {
        if let Some(linked) =
            super::canonical_keys::static_seed::link_image_list(&shared, keys, cell)
        {
            return Some(linked.view());
        }
    }
    super::canonical_keys::static_seed::from_static_layout(&shared, keys, false).map(|c| c.view())
}

/// R-STATIC-BAND S3: the program's function family key list cell (with
/// `prototype` when `constructing`), if its seed image names one. Read
/// whatever the seed count, as [`program_empty_list`].
fn program_family_list(constructing: bool) -> Option<*mut ArrayHeader> {
    #[cfg(target_family = "wasm")]
    return None;
    #[cfg(not(target_family = "wasm"))]
    {
        let image = std::hint::black_box(std::ptr::addr_of!(PROGRAM_SEED_IMAGE));
        // SAFETY: the linker's definition of the symbol: an immutable image.
        let list = unsafe { (*image).family_lists[usize::from(constructing)] };
        (!list.is_null()).then_some(list as *mut ArrayHeader)
    }
}

#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_OBJECT_SHAPE_ID_FOR_CLASS_KEYS_STATIC: extern "C" fn(
    u64,
    u32,
    u32,
    u32,
    u32,
    u64,
) -> u32 = js_object_shape_id_for_class_keys_static;

#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_OBJECT_FINAL_SHAPE_ID_FOR_CLASS_KEYS_STATIC_CONSTFN: extern "C" fn(
    u64,
    u32,
    u32,
    u32,
    u32,
    u64,
    *const ConstFnStaticEntry,
    u32,
) -> u32 = js_object_final_shape_id_for_class_keys_static_constfn;

#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_SHAPE_RUN_STATIC_SEED: extern "C" fn() = js_shape_run_static_seed;

#[cfg(test)]
#[path = "static_shapes_tests.rs"]
mod tests;

#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_OBJECT_FINALIZE_CONSTFN_STATIC: extern "C" fn(
    u64,
    u32,
    *const u8,
    u32,
    u32,
    u32,
    u32,
    u64,
    *const ConstFnStaticEntry,
    u32,
) -> u64 = js_object_finalize_constfn_static;

#[cfg(all(test, target_os = "linux"))]
#[path = "constfn_unload_tests.rs"]
mod unload_tests;

/// Reserve the owning declaration's identity without reading its Region row.
pub(crate) unsafe fn resolve_layout_request(
    request: *mut crate::codegen_abi::PerryStaticLayoutRequestV1,
    proto: u64,
) -> crate::codegen_abi::PublishedShape {
    assert!(!request.is_null(), "missing static layout request");
    resolve_layout_fields(
        std::sync::atomic::AtomicU32::from_ptr(std::ptr::addr_of_mut!((*request).shape_id)),
        LayoutWord((*request).layout_word),
        proto,
    )
}
pub(crate) unsafe fn resolve_layout_fields(
    identity: &std::sync::atomic::AtomicU32,
    word: LayoutWord,
    proto: u64,
) -> crate::codegen_abi::PublishedShape {
    use std::sync::atomic::Ordering;
    let mut id = identity.load(Ordering::Acquire);
    if id == 0 {
        let proposed = shapes::allocate_declared_layout_id(proto).0;
        id = match identity.compare_exchange(0, proposed, Ordering::AcqRel, Ordering::Acquire) {
            Ok(_) => proposed,
            Err(id) => id,
        };
    }
    crate::codegen_abi::PublishedShape {
        identity: ShapeId(id),
        word,
    }
}
/// The census line of one static layout request: `requested` is the
/// compiler-authored word the guards embed, `got` the word published for it.
fn census_layout_request(
    path: &str,
    request: *mut crate::codegen_abi::PerryStaticLayoutRequestV1,
    word: u32,
) -> u32 {
    if !request.is_null() {
        // SAFETY: a compiler-owned request; its static word is immutable.
        note_static_request(path, unsafe { (*request).layout_word }, word);
    }
    word
}

#[allow(clippy::too_many_arguments)]
fn publish_layout_facts(
    path: &str,
    list: shapes::ShapeKeys,
    count: u32,
    live: u32,
    proto: u64,
    rep: u64,
    infos: &[shapes::ConstFnSlotInfo],
    request: *mut crate::codegen_abi::PerryStaticLayoutRequestV1,
) -> u32 {
    if let Some(word) = unsafe { shapes::published_static_request(request, count) } {
        debug_assert!(
            unsafe { shapes::published_word_keys_match(word, list.arr(), count) },
            "static layout request {word:#x} reused for other keys"
        );
        return census_layout_request(path, request, word);
    }
    let keys = list.arr();
    let summary = unsafe { super::key_attrs::keys_summary_checked(keys, count) };
    let static_request = request;
    let request = unsafe { resolve_layout_request(request, proto) };
    let word = shapes::publish_shape_result(shapes::intern_static_layout(
        list,
        count,
        live,
        0,
        shapes::ShapeObjectKind::Ordinary,
        0,
        proto,
        summary,
        rep,
        infos,
        &[],
        request,
        0,
    ));
    census_layout_request(path, static_request, (word).0)
}

crate::cteval!(static);
#[unsafe(no_mangle)]
pub extern "C" fn js_object_layout_for_class_keys_static(
    keys: u64,
    key_count: u32,
    live: u32,
    class_id: u32,
    request: *mut crate::codegen_abi::PerryStaticLayoutRequestV1,
    rep: u64,
    node: u32,
) -> u32 {
    let lanes = if key_count >= super::field_rep::REP_SLOTS {
        u64::MAX
    } else {
        super::field_rep::lanes_below(key_count)
    };
    if rep & !lanes != 0 {
        return shapes::publish_shape_result(Err(shapes::ShapeDescriptorError::InvalidFacts)).0;
    }
    // An imaged list (R-CLASS-KEY-CELL) is the seed's cell, and the call
    // carries the node the seed births it on; a list module init built is in
    // the class's keys memo with its trie node.
    let arr = keys as usize as *mut ArrayHeader;
    let list: shapes::ShapeKeys = if node != super::canonical_keys::NO_NODE
        && super::canonical_keys::node_publishes(arr, key_count, node)
    {
        super::ObjectKeys::with_node(arr, key_count, node).into()
    } else {
        match super::alloc::registered_class_keys_array(class_id) {
            Some((view, _)) if view.arr() as usize as u64 == keys && view.count() == key_count => {
                view.into()
            }
            _ => (arr as *const ArrayHeader).into(),
        }
    };
    publish_layout_facts(
        "class",
        list,
        key_count,
        live.max(key_count),
        shapes::class_proto_id(class_id),
        rep,
        &[],
        request,
    )
}
/// Mint a literal seed from its key NAMES (`packed`, NUL-terminated): the
/// path of a seed without an image list, and of the test fixtures.
pub(crate) fn seed_plain_by_names(
    request: *mut crate::codegen_abi::PerryStaticLayoutRequestV1,
    packed: *const u8,
    packed_len: u32,
    count: u32,
    live: u32,
    rep: u64,
) -> u32 {
    if count == 0 || packed.is_null() || packed_len == 0 {
        return 0;
    }
    if let Some(word) = unsafe { shapes::published_static_request(request, count) } {
        return census_layout_request("seed", request, word);
    }
    #[cfg(all(feature = "wasm-image-selftest", target_family = "wasm"))]
    SEED_BY_NAMES_MINTS.with(|count| count.set(count.get() + 1));
    let names = crate::object::packed_key_names(unsafe {
        std::slice::from_raw_parts(packed, packed_len as usize)
    });
    if names.len() != count as usize {
        return 0;
    }
    let keys = unsafe { canonical_keys_for_names(&names) };
    publish_layout_facts(
        "seed",
        keys.into(),
        count,
        live,
        shapes::PROTO_ID_DEFAULT,
        rep,
        &[],
        request,
    )
}
/// [`seed_plain_by_names`] for a completed ConstFn content.
#[allow(clippy::too_many_arguments)]
pub(crate) fn seed_plain_constfn_by_names(
    request: *mut crate::codegen_abi::PerryStaticLayoutRequestV1,
    packed: *const u8,
    packed_len: u32,
    count: u32,
    live: u32,
    rep: u64,
    entries: *const ConstFnStaticEntry,
    entry_count: u32,
) -> u32 {
    if count == 0 || packed.is_null() || packed_len == 0 {
        invalid_constfn_static_seed();
    }
    if let Some(word) = unsafe { shapes::published_static_request(request, count) } {
        return census_layout_request("seed-constfn", request, word);
    }
    #[cfg(all(feature = "wasm-image-selftest", target_family = "wasm"))]
    SEED_BY_NAMES_MINTS.with(|count| count.set(count.get() + 1));
    let names = crate::object::packed_key_names(unsafe {
        std::slice::from_raw_parts(packed, packed_len as usize)
    });
    if names.len() != count as usize {
        invalid_constfn_static_seed();
    }
    let keys = unsafe { canonical_keys_for_names(&names) };
    final_layout_constfn(
        keys.into(),
        count,
        live,
        0,
        request,
        rep,
        entries,
        entry_count,
    )
}
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn js_object_final_layout_for_class_keys_static_constfn(
    keys: u64,
    key_count: u32,
    live: u32,
    class_id: u32,
    request: *mut crate::codegen_abi::PerryStaticLayoutRequestV1,
    rep: u64,
    entries: *const ConstFnStaticEntry,
    entry_count: u32,
) -> u32 {
    final_layout_constfn(
        (keys as usize as *const ArrayHeader).into(),
        key_count,
        live,
        class_id,
        request,
        rep,
        entries,
        entry_count,
    )
}

/// [`js_object_final_layout_for_class_keys_static_constfn`] for a holder that
/// may carry the list's trie node (a linked seed list).
#[allow(clippy::too_many_arguments)]
fn final_layout_constfn(
    list: shapes::ShapeKeys,
    key_count: u32,
    live: u32,
    class_id: u32,
    request: *mut crate::codegen_abi::PerryStaticLayoutRequestV1,
    rep: u64,
    entries: *const ConstFnStaticEntry,
    entry_count: u32,
) -> u32 {
    let keys = list.arr() as usize as u64;
    let infos = checked_constfn_static_entries(entries, entry_count);
    let lanes = if key_count >= super::field_rep::REP_SLOTS {
        u64::MAX
    } else {
        super::field_rep::lanes_below(key_count)
    };
    if infos.is_empty() || rep & !lanes != 0 || keys == 0 || key_count == 0 {
        return shapes::publish_shape_result(Err(shapes::ShapeDescriptorError::InvalidFacts)).0;
    }
    publish_layout_facts(
        "class-constfn",
        list,
        key_count,
        live.max(key_count),
        shapes::class_proto_id(class_id),
        rep,
        &infos,
        request,
    )
}

#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn js_object_final_layout_for_class_keys_static_private(
    keys: u64,
    key_count: u32,
    live: u32,
    class_id: u32,
    request: *mut crate::codegen_abi::PerryStaticLayoutRequestV1,
    rep: u64,
    private_packed: *const u8,
    private_len: u32,
    brands: *const u64,
    brand_count: u32,
) -> u32 {
    let requested = unsafe { resolve_layout_request(request, shapes::class_proto_id(class_id)) };
    if private_packed.is_null() && private_len != 0 || brands.is_null() && brand_count != 0 {
        return 0;
    }
    let names: Vec<Vec<u8>> = if private_len == 0 {
        Vec::new()
    } else {
        // SAFETY: compiler-owned rodata of `private_len` bytes.
        let bytes = unsafe { std::slice::from_raw_parts(private_packed, private_len as usize) };
        crate::object::packed_key_names(bytes)
            .into_iter()
            .map(|name| name.to_vec())
            .collect()
    };
    let mut brand_list: Vec<u64> = if brand_count == 0 {
        Vec::new()
    } else {
        // SAFETY: compiler-owned rodata of `brand_count` words.
        unsafe { std::slice::from_raw_parts(brands, brand_count as usize) }.to_vec()
    };
    crate::cold_sort::sort_by(&mut brand_list, |a, b| a.cmp(b));
    brand_list.dedup();
    let scope = crate::gc::RuntimeHandleScope::new();
    let proof = super::canonical_keys::SharedLayout::shape_cache_entry();
    // The receiver's first claim extends the canonical form of its birth list
    // (`ensure_key_in_keys_array_inner`); so does this.
    // `list` is the canonical handle once this agent's trie answered for
    // the list (its node travels to the minted record); `None` keeps the
    // caller's keys word unchanged.
    let (mut list_root, mut count, mut list) = if names.is_empty() {
        (
            scope.root_raw_mut_ptr(keys as usize as *mut ArrayHeader),
            key_count,
            None,
        )
    } else {
        let base = unsafe {
            super::canonical_keys::canonicalize(
                &proof,
                keys as usize as *mut ArrayHeader,
                key_count,
            )
        };
        (
            scope.root_raw_mut_ptr(base.as_ptr()),
            base.len(),
            Some(base),
        )
    };
    for name in &names {
        let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
        let key = scope.root_string_ptr(key);
        let parent = list.expect("a nonempty name list canonicalized its base");
        let next = list_root.with_mut_ptr::<ArrayHeader, _>(|arr| {
            key.with_const_ptr::<crate::StringHeader, _>(|key| unsafe {
                super::canonical_keys::extend_key_with_entry(
                    &proof,
                    parent.rooted_at(arr),
                    key,
                    super::key_attrs::PRIVATE_FIELD_ENTRY,
                )
            })
        });
        count = next.len();
        list = Some(next);
        list_root = scope.root_raw_mut_ptr(next.as_ptr());
    }
    let id = list_root.with_const_ptr::<ArrayHeader, _>(|arr| {
        let summary = unsafe { super::key_attrs::keys_summary_checked(arr, count) };
        let shape_keys: shapes::ShapeKeys = match list {
            Some(list) => list.rooted_at(arr.cast_mut()).into(),
            None => arr.into(),
        };
        shapes::publish_shape_result(shapes::intern_static_layout(
            shape_keys,
            count,
            live.max(count),
            0,
            shapes::ShapeObjectKind::Ordinary,
            0,
            shapes::class_proto_id(class_id),
            summary,
            rep,
            &[],
            &brand_list,
            requested,
            0,
        ))
    });
    // SAFETY: `id` was resolved from this agent's live slab record above.
    unsafe { shapes::note_external_carrier_of_word((id).0) };
    census_layout_request("class-private", request, (id).0)
}

#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_OBJECT_LAYOUT_FOR_CLASS_KEYS_STATIC: extern "C" fn(
    u64,
    u32,
    u32,
    u32,
    *mut crate::codegen_abi::PerryStaticLayoutRequestV1,
    u64,
    u32,
) -> u32 = js_object_layout_for_class_keys_static;

#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_OBJECT_FINAL_LAYOUT_FOR_CLASS_KEYS_STATIC_PRIVATE: extern "C" fn(
    u64,
    u32,
    u32,
    u32,
    *mut crate::codegen_abi::PerryStaticLayoutRequestV1,
    u64,
    *const u8,
    u32,
    *const u64,
    u32,
) -> u32 = js_object_final_layout_for_class_keys_static_private;

#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_OBJECT_FINAL_LAYOUT_FOR_CLASS_KEYS_STATIC_CONSTFN: extern "C" fn(
    u64,
    u32,
    u32,
    u32,
    *mut crate::codegen_abi::PerryStaticLayoutRequestV1,
    u64,
    *const ConstFnStaticEntry,
    u32,
) -> u32 = js_object_final_layout_for_class_keys_static_constfn;

#[cfg(test)]
#[path = "dense_layout_tests.rs"]
mod dense_layout_tests;

#[cfg(test)]
#[path = "static_layout_fixtures.rs"]
pub(crate) mod fixtures;
