//! keys_array maintenance helpers shared by the descriptor-define paths:
//! `ensure_key_in_keys_array`, `install_builtin_getter`, `own_key_present`.
use super::*;
use crate::codegen_abi::LayoutWord;

/// Ensure a key appears in the object's keys_array. Used by `Object.defineProperty`
/// so the property is enumerable-filterable and discoverable by `getOwnPropertyNames`
/// even when the value is undefined or the property is an accessor (no underlying slot).
/// Claim a keys slot for `key` WITHOUT writing a value: an accessor install, a
/// built-in getter, a generic descriptor that only adjusts attributes.
///
/// Such a claim may not adopt or publish a transition edge whose slot lives in
/// the overflow region, because the overflow entry the edge implies is never
/// created — see [`ensure_key_in_keys_array_inner`].
pub(crate) unsafe fn ensure_key_in_keys_array(
    obj: *mut ObjectHeader,
    key: *const crate::StringHeader,
) {
    ensure_key_in_keys_array_inner(obj, key, false, 0, None)
}

/// Claim a keys slot for `key` together with its ATTRIBUTES
/// (`key_attrs.rs` entry, nonzero): an accessor install, a literal
/// `get`/`set`, `defineProperty` of a new key. One trie edge
/// (`canonical_keys::extend_key_with_entry`) — on the tip of an attribute
/// backing an in-place append, where adding the key and then changing its
/// attributes would copy the list once per key. The learned transition cache
/// is a default-attribute lattice, so this claim neither consults nor
/// teaches it.
///
/// # Safety
/// As [`ensure_key_in_keys_array`].
pub(crate) unsafe fn ensure_key_in_keys_array_with_entry(
    obj: *mut ObjectHeader,
    key: *const crate::StringHeader,
    entry: u8,
) {
    #[cfg(feature = "attr-census")]
    crate::object::attr_census::note_global("claim.with_entry");
    ensure_key_in_keys_array_inner(obj, key, false, entry, None)
}

/// [`ensure_key_in_keys_array`] for a claim the caller will follow with a value
/// store — `define_property_force_store_value`, the data-descriptor path.
///
/// #10868 lever (iii). `INLINE_SLOT_FLOOR` is 2 and #7916 documents it as a
/// pure FOOTPRINT dial ("a growth-headroom dial for objects that gain
/// properties by name after birth"), so a two-field literal allocates exactly
/// two slots and the first key added after birth lands in overflow. The
/// publication and adoption gates below both refused an overflow-located edge,
/// so every `Object.defineProperty` receiver forked onto a private keys array
/// and re-minted the whole chain: measured at 3 ids per object on `accd` and
/// 4 on `acc`, linear and unbounded, with the transition cache reporting
/// lookups and **zero** inserts.
///
/// The `[[Set]]` tail already publishes an overflow-located edge with no such
/// gate (`field_set_by_name/tail.rs`, the overflow arm), which is why the
/// `pool` control — the same objects grown by name instead — mints a constant
/// 4,534 ids however much work it does. This is the missing wiring, not a
/// missing capability.
///
/// The refusal was correct for a keys-only claim and over-broad for a data
/// one, which is exactly the distinction this split draws.
pub(crate) unsafe fn ensure_key_in_keys_array_for_value(
    obj: *mut ObjectHeader,
    key: *const crate::StringHeader,
    value: f64,
) {
    // A Number is a non-moving value. Carry its proof into the append, so
    // the shape is published together with its numeric slot, just as in [[Set]].
    let numeric = super::super::field_rep::f64_slot_bits(value.to_bits());
    ensure_key_in_keys_array_inner(obj, key, true, 0, numeric)
}

/// `refresh_define_property_roots!` re-reads BOTH roots at every allocation
/// boundary and some paths read only one of them before the next boundary, so
/// the dead writes are deliberate: making the refresh conditional would make
/// the GC idiom conditional. (The attribute sat on the pre-split entry point.)
#[allow(unused_assignments)]
unsafe fn ensure_key_in_keys_array_inner(
    obj: *mut ObjectHeader,
    key: *const crate::StringHeader,
    writes_value: bool,
    entry: u8,
    numeric: Option<u64>,
) {
    if obj.is_null() || (obj as usize) < 0x10000 || key.is_null() {
        return;
    }
    if crate::object::overflow::has_overflow(obj) {
        let keys = crate::object::object_keys(obj);
        if crate::object::keys_find_property_slot_by_key_ptr(keys, keys.count(), key).is_none() {
            crate::object::overflow::insert(obj, key, crate::value::TAG_UNDEFINED, entry);
        }
        return;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let obj_handle = scope.root_raw_mut_ptr(obj);
    let key_handle = scope.root_string_ptr(key);
    let mut obj = obj_handle.get_raw_mut_ptr::<ObjectHeader>();
    let mut key = key_handle.get_raw_const_ptr::<crate::StringHeader>();
    macro_rules! refresh_define_property_roots {
        () => {{
            obj = obj_handle.get_raw_mut_ptr::<ObjectHeader>();
            key = key_handle.get_raw_const_ptr::<crate::StringHeader>();
        }};
    }
    // If no keys array exists, create one with this key.
    let mut keys = crate::object::object_keys(obj);
    if keys.is_null() {
        // #9019: a reserved-layout iterator receiver seeds its floor of
        // tombstones first, so a defineProperty key (this arm also serves
        // accessor installs, which claim a keys slot with no data write)
        // can never take a raw internal field's index. The seeded receiver
        // then falls through to the ordinary existing-keys append below.
        if crate::object::reserved_slot_floor_for_object(obj) != 0 {
            let seeded = crate::object::ensure_reserved_floor_keys(obj);
            refresh_define_property_roots!();
            keys = crate::object::object_keys(obj);
            if !seeded && keys.is_null() {
                // Seed failed (allocation refused): drop the key claim
                // rather than let it take a raw internal field's index.
                return;
            }
        } else {
            // #10287: the FIRST key is the case that matters for a
            // function-constructed receiver (zod defines `_zod` before the
            // object has any key at all), and the `[[Set]]` tail already
            // learns these keyless→one-key edges. Try the shared edge before
            // minting a private array, and teach it otherwise.
            let transition_eligible_first =
                entry == 0 && define_append_transition_eligible(obj, keys.arr());
            let prev_shape_id = if transition_eligible_first {
                super::super::shapes::object_shape_stamp(obj)
            } else {
                LayoutWord(0)
            };
            let interned = if prev_shape_id != LayoutWord(0) {
                let interned = intern_define_key(&scope, key);
                refresh_define_property_roots!();
                interned
            } else {
                None
            };
            if let Some(handle) = interned.as_ref() {
                let probe = handle.with_const_ptr::<crate::StringHeader, _>(|interned_key| {
                    super::super::transition_cache_lookup_for_value(
                        prev_shape_id,
                        interned_key,
                        numeric,
                    )
                });
                if let Some((next_keys, slot_idx, target_shape_id)) = probe {
                    let live = crate::object::object_live_slot_count(obj);
                    let alloc_limit = crate::object::object_inline_capacity(obj);
                    if !next_keys.is_null()
                        && (writes_value || slot_idx < alloc_limit)
                        && cached_target_fits(target_shape_id, alloc_limit)
                    {
                        if let Some(bits) = numeric.filter(|_| slot_idx < alloc_limit) {
                            super::super::slot_store::store_object_field_slot(
                                obj,
                                slot_idx as usize,
                                bits,
                            );
                        }
                        if !super::super::shapes::install_cached_object_shape_transition(
                            obj,
                            prev_shape_id,
                            target_shape_id,
                            next_keys,
                        ) {
                            set_object_keys(obj, next_keys);
                        }
                        // Only an INLINE slot advances the live bound; see the
                        // same guard in the existing-keys arm below.
                        if slot_idx >= live && slot_idx < alloc_limit {
                            set_object_live_slot_count(obj, slot_idx + 1);
                        }
                        return;
                    }
                }
            }
            // The first definition uses the same canonical prefix as every
            // later append and the completed class layout. A private one-key
            // array would give an otherwise identical layout another identity.
            let new_keys = match crate::object::canonical_keys::SharedLayout::of_receiver(obj) {
                Some(proof) => crate::object::canonical_keys::extend_key_with_entry(
                    &proof,
                    crate::object::canonical_keys::CanonicalKeys::EMPTY,
                    key,
                    entry,
                )
                .view(),
                None if entry != 0 => return,
                None => {
                    let array = crate::array::js_array_alloc(4);
                    refresh_define_property_roots!();
                    let array =
                        crate::array::js_array_push(array, JSValue::string_ptr(key as *mut _));
                    crate::object::ObjectKeys::owned(array)
                }
            };
            refresh_define_property_roots!();
            publish_definition_keys(obj, new_keys, 0, numeric);
            refresh_define_property_roots!();
            if crate::object::object_live_slot_count(obj) == 0
                && crate::object::object_inline_capacity(obj) != 0
            {
                set_object_live_slot_count(obj, 1);
            }
            if let Some(handle) = interned.as_ref() {
                let target_shape_id = super::super::shapes::object_shape_stamp(obj);
                let published_keys = crate::object::object_keys(obj).arr();
                if target_shape_id != LayoutWord(0)
                    && target_shape_id != prev_shape_id
                    && !published_keys.is_null()
                {
                    handle.with_const_ptr::<crate::StringHeader, _>(|interned_key| {
                        super::super::transition_cache_insert(
                            std::ptr::null(),
                            prev_shape_id,
                            interned_key,
                            published_keys as usize,
                            0,
                            target_shape_id,
                        )
                    });
                }
            }
            return;
        }
    }
    let keys = keys;
    // Validate keys array pointer. The bare high-bits/low-address checks let
    // through values that are non-null and tag-free yet still not real heap
    // pointers (e.g. a stray `0x20_0000_0203` left in a miscompiled object's
    // keys_array slot), which then fault inside `js_array_length`'s GC-header
    // read. Gate on the arena-bounds predicate (same one `js_object_create`
    // uses for prototype validation) so a garbage slot is treated as "no keys
    // array" instead of crashing the process. (#321: defends against the
    // Effect `makeGenericTag` mis-tagged-receiver corruption.)
    let keys_ptr = keys.arr() as usize;
    if (keys_ptr as u64) >> 48 != 0
        || keys_ptr < 0x10000
        || !is_valid_obj_ptr(keys_ptr as *const u8)
    {
        return;
    }
    // Check if key already exists. Past the sidecar threshold, probe the same
    // key→slot hash index the [[Set]] fast path maintains instead of scanning:
    // repeated `Object.defineProperty` on one object (Babel-style
    // `exports` re-export modules install hundreds of getters) made this
    // linear dup-check O(N²) total — the dominant cost of pi's module init
    // under perry (a single @babel/types re-export module took ~292ms vs
    // node's 3ms). A sidecar miss is authoritative here exactly as it is for
    // the [[Set]] append path ("the sidecar would have found it if it
    // existed"), and the append below records the new key via
    // `keys_index_insert` so the index stays fresh across the loop.
    let key_count = keys.count() as usize;
    if key_count >= super::super::KEYS_INDEX_THRESHOLD as usize {
        let name_ptr = (key as *const u8).add(std::mem::size_of::<crate::StringHeader>());
        let name_len = (*key).byte_len as usize;
        let name_bytes = std::slice::from_raw_parts(name_ptr, name_len);
        let key_hash = super::super::key_bytes_hash(name_ptr, name_len);
        let existing = if super::super::key_attrs::entry_is_private(entry) {
            super::super::keys_find_private_slot_by_bytes(keys.arr(), key_count as u32, name_bytes)
        } else {
            super::super::keys_index_lookup_property(obj, keys, name_bytes, key_hash)
        };
        if existing.is_some() {
            return; // already present
        }
    } else {
        let (slots, slot_len) = keys.dense_slots();
        for i in 0..key_count.min(slot_len) {
            let stored = JSValue::from_bits((*slots.add(i)).to_bits());
            // #1781: SSO-aware match — pre-fix an existing inline-SSO key
            // wasn't seen here, so `Object.defineProperty(obj, "id", ...)`
            // on an object that already had `id` as an SSO key
            // double-inserted instead of overwriting.
            if crate::string::js_string_key_matches(stored, key)
                && super::super::key_attrs::entry_is_private(super::super::key_attrs::keys_entry(
                    keys.arr(),
                    i as u32,
                )) == super::super::key_attrs::entry_is_private(entry)
            {
                return; // already present
            }
        }
    }
    // #10287: `Object.defineProperty` adding a NEW key performs the same
    // STRUCTURAL append as an ordinary `[[Set]]`, so it can reuse the learned
    // shape transition instead of minting a private keys array per receiver.
    // Without this every zod schema instance — whose constructor defines
    // `_zod` before installing ~60 methods by assignment — starts a private
    // lineage on its first define and can never again share a shape, a
    // transition edge or a keys array with its siblings.
    //
    // The edge carries the ordered keys and data lanes. Descriptor semantics are published
    // separately by the caller's `set_property_attrs`, whose keyed semantic
    // transition gives every receiver performing the same install the same
    // successor shape.
    let transition_eligible = entry == 0 && define_append_transition_eligible(obj, keys.arr());
    let mut interned_handle = None;
    let mut prev_shape_id = 0u32;
    if transition_eligible {
        let interned = intern_define_key(&scope, key);
        refresh_define_property_roots!();
        if interned.is_some() {
            // Interning can collect, so the keys edge and the receiver's stamp
            // are re-read here rather than reused from above.
            if crate::object::object_keys(obj) == keys {
                prev_shape_id = super::super::shapes::object_shape_stamp(obj).0;
                interned_handle = interned;
            }
        }
    }
    if let (Some(handle), true) = (interned_handle.as_ref(), prev_shape_id != 0) {
        let probe = handle.with_const_ptr::<crate::StringHeader, _>(|interned| {
            super::super::transition_cache_lookup_for_value(
                LayoutWord(prev_shape_id),
                interned,
                numeric,
            )
        });
        if let Some((next_keys, slot_idx, target_shape_id)) = probe {
            let live = crate::object::object_live_slot_count(obj);
            let alloc_limit = crate::object::object_inline_capacity(obj);
            // An overflow target stays on the private path below for a
            // KEYS-ONLY install (an accessor claiming its slot): it writes no
            // value, so the overflow entry such an edge implies would never be
            // created. A data-descriptor claim does write it, so the objection
            // does not apply and refusing it forked every receiver (#10868).
            if !next_keys.is_null()
                && (writes_value || slot_idx < alloc_limit)
                && cached_target_fits(target_shape_id, alloc_limit)
            {
                if let Some(bits) = numeric.filter(|_| slot_idx < alloc_limit) {
                    super::super::slot_store::store_object_field_slot(obj, slot_idx as usize, bits);
                }
                if !super::super::shapes::install_cached_object_shape_transition(
                    obj,
                    LayoutWord(prev_shape_id),
                    target_shape_id,
                    next_keys,
                ) {
                    set_object_keys(obj, next_keys);
                }
                // Only an INLINE slot advances the live bound. An
                // overflow-located adoption must not, or the descriptor would
                // claim payload slots past the allocation and the collector
                // would trace them (`cached_target_fits`' hazard, from the
                // other side).
                if slot_idx >= live && slot_idx < alloc_limit {
                    set_object_live_slot_count(obj, slot_idx + 1);
                }
                return;
            }
        }
    }

    // #10868 step 2.5 stage 1b: the canonical successor for this ordered list
    // plus `key`. It never clones before appending: a clone is a fresh address per receiver,
    // which is a fresh LAYOUT per receiver, so a receiver that defines one key could never again
    // share a keys array with its siblings (the mechanism named in the #10287 comment above).
    // Two modes, as in the `[[Set]]` tail: an ordinary receiver's list is a
    // shared layout and interns; a latched receiver owns its list.
    let new_keys = match crate::object::canonical_keys::SharedLayout::of_receiver(obj) {
        Some(proof) => {
            let canonical_parent = crate::object::canonical_keys::canonicalize_keys(&proof, keys);
            refresh_define_property_roots!();
            crate::object::canonical_keys::extend_key_with_entry(
                &proof,
                canonical_parent,
                key,
                entry,
            )
            .view()
        }
        None => {
            // A dictionary receiver's list is its own: it grows in place, and
            // its attributes with it.
            let owned = scope.root_raw_mut_ptr(keys.arr());
            let grown = crate::array::js_array_push(keys.arr(), JSValue::string_ptr(key as *mut _));
            let _ = owned.get_raw_mut_ptr::<ArrayHeader>();
            let grown = crate::object::key_attrs::owned_note_append(grown, key_count as u32, entry);
            crate::object::ObjectKeys::owned(grown)
        }
    };
    refresh_define_property_roots!();
    publish_definition_keys(obj, new_keys, key_count as u32, numeric);
    refresh_define_property_roots!();
    // Keep the sidecar fresh (mirrors the [[Set]] append path): the entry is
    // keyed by the OBJECT address and length-stamped, so this contiguous
    // insert lets the next probe answer without a rebuild. No-op below the
    // index threshold or when no entry exists yet.
    {
        let name_ptr = (key as *const u8).add(std::mem::size_of::<crate::StringHeader>());
        let key_hash = super::super::key_bytes_hash(name_ptr, (*key).byte_len as usize);
        super::super::keys_index_insert(
            crate::object::object_keys(obj).arr(),
            key_count as u32 + 1,
            key_hash,
            key_count as u32,
        );
    }
    // `field_count` is the inline/overflow boundary consulted by the read path
    // (`js_object_get_field`: index < field_count ⇒ read inline slot, else the
    // overflow map). It must never exceed the object's physically-allocated
    // inline capacity, which is `max(field_count, 8)` (see `js_object_alloc`).
    // Only bump it when this key genuinely lands in an in-bounds inline slot.
    //
    // A keys-only entry — a built-in accessor like `Map.prototype.size`, or a
    // key whose data spilled to the overflow map — must NOT push field_count
    // past the inline region. Doing so reclassifies already-overflowed (or
    // out-of-bounds) slots as inline, so later reads dereference past the
    // allocation into adjacent-heap garbage. That is what made
    // `Map.prototype.set` / `.values` read back as raw non-pointer values and
    // crash the reflective `.call` dispatch (#4099): installing the `size`
    // getter here bumped field_count from 8 (the proto's physical capacity) to
    // 11, exposing the overflowed `values` slot and corrupting the boundary.
    let new_index = key_count as u32;
    // #8113: one bound probe, reused.
    let live_slots = crate::object::object_live_slot_count(obj);
    let inline_capacity = crate::object::object_inline_capacity(obj);
    if new_index < inline_capacity && new_index >= live_slots {
        set_object_live_slot_count(obj, new_index + 1);
    }
    // S5: a keys-only claim at a SPILL position gets real storage (holding
    // `undefined`), so the ShapeId it now carries proves where the value
    // lives for this receiver exactly as it does for a data-bearing sibling
    // of the same shape. A value-writing claim stores right after returning.
    // See `spill_reserve_claimed`.
    if !writes_value && new_index >= inline_capacity {
        crate::object::spill_reserve_claimed(obj as usize, new_index as usize);
        refresh_define_property_roots!();
    }
    // #10287: teach the edge this append just built, so the NEXT receiver with
    // the same predecessor shape takes the branch above instead of cloning a
    // private keys array of its own. Inline targets only, for the reason given
    // there. `transition_cache_insert` stamps `GC_FLAG_SHAPE_SHARED` on the
    // published array, so any later growth on either receiver clones first.
    #[cfg(feature = "shape-mint-diag")]
    crate::object::shape_mint_census::note_define_outcome(if interned_handle.is_none() {
        "no publish: no interned handle"
    } else if prev_shape_id == 0 {
        "no publish: prev_shape_id == 0"
    } else if new_index >= inline_capacity {
        "no publish: new_index >= inline_capacity"
    } else {
        "publish: reached the edge site"
    });
    if let (Some(handle), true) = (interned_handle.as_ref(), prev_shape_id != 0) {
        if writes_value || new_index < inline_capacity {
            let target_shape_id = super::super::shapes::object_shape_stamp(obj);
            let published_keys = crate::object::object_keys(obj).arr();
            #[cfg(feature = "shape-mint-diag")]
            crate::object::shape_mint_census::note_define_outcome(if target_shape_id == 0 {
                "no publish: target_shape_id == 0"
            } else if target_shape_id == prev_shape_id {
                "no publish: target == prev"
            } else if published_keys.is_null() {
                "no publish: published keys null"
            } else {
                "PUBLISHED an edge"
            });
            if target_shape_id != LayoutWord(0)
                && target_shape_id != LayoutWord(prev_shape_id)
                && !published_keys.is_null()
            {
                handle.with_const_ptr::<crate::StringHeader, _>(|interned_key| {
                    super::super::transition_cache_insert(
                        std::ptr::null(),
                        LayoutWord(prev_shape_id),
                        interned_key,
                        published_keys as usize,
                        new_index,
                        target_shape_id,
                    )
                });
            }
        }
    }
}

/// Publish an ordered definition through the same lane funnel as a key-add
/// store. Keys-only claims add an Any lane and retain preceding lanes. Numeric data claims prewrite the Number
/// before publishing F64, including the first definition on a keyless class.
unsafe fn publish_definition_keys(
    obj: *mut ObjectHeader,
    keys: crate::object::ObjectKeys,
    slot: u32,
    numeric: Option<u64>,
) {
    if numeric.is_some() {
        let rep = crate::object::field_rep_store::shape_rep(
            crate::object::shapes::object_shape_stamp(obj),
        );
        let inline = slot < crate::object::object_inline_capacity(obj);
        crate::object::field_rep_store::publish_key_add_edge(obj, keys, rep, slot, numeric, inline);
    } else {
        let live = crate::object::object_live_slot_count(obj);
        let pred = crate::object::field_rep_store::shape_rep(
            crate::object::shapes::object_shape_stamp(obj),
        );
        let rep = crate::object::field_rep_store::key_add_rep(pred, slot, None, false);
        crate::object::set_object_keys_with_live_rep(obj, keys, live, rep);
    }
}

/// Does the cached target's live inline-slot bound fit THIS receiver?
///
/// A transition edge is keyed by the predecessor SHAPE, and two receivers can
/// share a shape (notably the keyless birth shape) while holding different
/// physical inline capacities — the allocator sizes them from their birth
/// field count. Adopting a target whose bound exceeds this receiver's
/// allocation would publish payload slots past the end of the object: the
/// collector traces that range, so the next collection reads (and rewrites)
/// memory the object does not own. Keep such a receiver on the private append.
unsafe fn cached_target_fits(target_shape_id: LayoutWord, alloc_limit: u32) -> bool {
    super::super::shapes::shape_descriptor_for_word(target_shape_id)
        .is_some_and(|target| target.live_inline_slot_count <= alloc_limit)
}

/// Intern `key` for a transition-cache probe, rooted in the caller's scope.
/// Interning can collect, so the caller refreshes its own roots afterwards.
unsafe fn intern_define_key<'scope>(
    scope: &'scope crate::gc::RuntimeHandleScope,
    key: *const crate::StringHeader,
) -> Option<crate::gc::RuntimeHandle<'scope>> {
    let key_gc = (key as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
    let interned = if (*key_gc).gc_flags & crate::gc::GC_FLAG_INTERNED != 0 {
        key
    } else {
        let hash = super::super::key_content_hash(key);
        crate::string::js_string_intern(key, hash)
    };
    (!interned.is_null()).then(|| scope.root_string_ptr(interned))
}

/// Is `obj` an ordinary class-less receiver whose `defineProperty` key append
/// is exactly the append the `[[Set]]` transition lattice already models
/// (#10287)? Conservative: anything with its own layout rules — a class
/// instance or class object, a native-module receiver, a reserved-slot floor,
/// `Object.prototype`, a URL, a typed array, an exotic expando host, a
/// tombstoned or non-ordinary shape, or a keys edge that does not match the
/// receiver's published descriptor — keeps the private append.
unsafe fn define_append_transition_eligible(
    obj: *mut ObjectHeader,
    keys: *const ArrayHeader,
) -> bool {
    let Some(gc) = crate::value::addr_class::try_read_gc_header(obj as usize) else {
        #[cfg(feature = "shape-mint-diag")]
        crate::object::shape_mint_census::note_define_outcome("ineligible: no gc header");
        return false;
    };
    const BLOCKING: u16 = crate::gc::OBJ_FLAG_FROZEN
        | crate::gc::OBJ_FLAG_SEALED
        | crate::gc::OBJ_FLAG_NO_EXTEND
        | crate::gc::OBJ_FLAG_TYPED_ARRAY_PROTO
        | crate::gc::OBJ_FLAG_STABLE_TOMBSTONES;
    if crate::gc_type_is_not_object!(gc.obj_type)
        || gc.gc_flags & crate::gc::GC_FLAG_FORWARDED != 0
        || gc._reserved & BLOCKING != 0
        || !crate::object::object_is_regular(obj)
    {
        #[cfg(feature = "shape-mint-diag")]
        crate::object::shape_mint_census::note_define_outcome(
            if crate::gc_type_is_not_object!(gc.obj_type) {
                "ineligible: not GC_TYPE_OBJECT"
            } else if gc.gc_flags & crate::gc::GC_FLAG_FORWARDED != 0 {
                "ineligible: forwarded"
            } else if gc._reserved & BLOCKING != 0 {
                "ineligible: frozen/sealed/noextend/taproto/tombstones"
            } else {
                "ineligible: not object_is_regular"
            },
        );
        return false;
    }
    let class_id = crate::object::class_registry::member_class_id((*obj).class_id);
    // A class INSTANCE is eligible — the `[[Set]]` tail already learns and
    // replays transition edges for class receivers. A class OBJECT is not: its
    // writes must reach the `mirror_class_object_static_write` completions.
    if class_id == crate::object::NATIVE_MODULE_CLASS_ID
        || crate::object::class_registry::is_class_object_ptr(obj.cast())
        || crate::object::reserved_slot_floor_for_class_id(class_id) != 0
        || crate::array::object_prototype_addr_matches(obj as usize)
        || crate::object::url_layout::is_url_object_shape(obj)
        || crate::typedarray_hook_slots::lookup_typed_array_kind(obj as usize).is_some()
    {
        #[cfg(feature = "shape-mint-diag")]
        crate::object::shape_mint_census::note_define_outcome(
            "ineligible: class object / native / reserved / proto / url / TA",
        );
        return false;
    }
    let value = crate::value::js_nanbox_pointer(obj as i64);
    if crate::object::exotic_expando::exotic_expando_kind_of_value(value).is_some() {
        #[cfg(feature = "shape-mint-diag")]
        crate::object::shape_mint_census::note_define_outcome("ineligible: exotic expando");
        return false;
    }
    let verdict = match super::super::shapes::object_shape_descriptor(obj) {
        // A keyless receiver has no descriptor yet on some paths; the tail
        // learns its keyless→one-key edge from the same stamp.
        None => keys.is_null(),
        Some(shape) => shape.hole_count == 0 && shape.keys == keys as u64,
    };
    #[cfg(feature = "shape-mint-diag")]
    crate::object::shape_mint_census::note_define_outcome(if verdict {
        "eligible"
    } else {
        match super::super::shapes::object_shape_descriptor(obj) {
            None => "ineligible: no descriptor and keys non-null",
            Some(shape) if shape.hole_count != 0 => "ineligible: shape has holes",
            _ => "ineligible: shape.keys != receiver keys",
        }
    });
    verdict
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn define_property_key_growth_does_not_mutate_a_shared_shape_sibling() {
        let _lock = crate::gc::global_side_table_test_lock();
        unsafe {
            let packed = b"";
            let first =
                crate::object::js_object_alloc_with_shape(0x6B45_5901, 0, packed.as_ptr(), 0);
            let sibling =
                crate::object::js_object_alloc_with_shape(0x6B45_5901, 0, packed.as_ptr(), 0);
            assert_eq!(
                crate::object::object_keys(first).arr(),
                crate::object::object_keys(sibling).arr()
            );

            // A logical-field/key-count mismatch is not evidence that the
            // keys array is privately owned. This was the false assumption in
            // the old clone condition.
            set_object_live_slot_count(first, 1);
            let sibling_shape = (*sibling).shape_word();
            let key = crate::string::js_string_from_bytes(b"ALIAS_KEYS".as_ptr(), 10);
            ensure_key_in_keys_array(first, key);

            assert!(own_key_present(first, key));
            assert!(!own_key_present(sibling, key));
            assert_ne!(
                crate::object::object_keys(first).arr(),
                crate::object::object_keys(sibling).arr()
            );
            assert_ne!((*first).shape_word(), sibling_shape);
            let sibling_descriptor =
                crate::object::shapes::shape_descriptor_for_word(LayoutWord(sibling_shape))
                    .expect("sibling descriptor must remain installed");
            assert_eq!(
                sibling_descriptor.keys,
                crate::object::object_keys(sibling).arr() as u64
            );
            assert_eq!(sibling_descriptor.logical_key_count, 0);
            let first_descriptor =
                crate::object::shapes::shape_descriptor_of_receiver((*first).shape_word())
                    .expect("defineProperty growth must install an exact descriptor");
            assert_eq!(
                first_descriptor.keys,
                crate::object::object_keys(first).arr() as u64
            );
            assert_eq!(first_descriptor.logical_key_count, 1);
            assert_eq!(first_descriptor.live_inline_slot_count, 1);
        }
    }

    #[test]
    fn shared_shape_key_clone_stays_all_pointer_without_a_side_mask() {
        let _lock = crate::gc::global_side_table_test_lock();
        unsafe {
            const KEY_COUNT: usize = 32;
            let mut packed = Vec::new();
            for i in 0..KEY_COUNT {
                packed.extend_from_slice(format!("field_{i:02}").as_bytes());
                packed.push(0);
            }
            let first = crate::object::js_object_alloc_with_shape(
                0x6B45_5902,
                KEY_COUNT as u32,
                packed.as_ptr(),
                packed.len() as u32,
            );
            let sibling = crate::object::js_object_alloc_with_shape(
                0x6B45_5902,
                KEY_COUNT as u32,
                packed.as_ptr(),
                packed.len() as u32,
            );
            assert_eq!(
                crate::object::object_keys(first).arr(),
                crate::object::object_keys(sibling).arr()
            );

            // The canonical shape array may already own a permanent mask;
            // cloning it must not add another per-object layout record.
            let extra = crate::string::js_string_from_bytes(b"extra".as_ptr(), 5);
            ensure_key_in_keys_array(first, extra);

            let cloned = crate::object::object_keys(first).arr();
            assert_ne!(cloned, crate::object::object_keys(sibling).arr());
            assert_eq!((*cloned).length, KEY_COUNT as u32 + 1);
            assert!(own_key_present(first, extra));
            assert!(!own_key_present(sibling, extra));

            let header =
                (cloned as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
            assert_ne!(
                (*header)._reserved & crate::gc::GC_LAYOUT_ALL_POINTERS,
                0,
                "the cloned keys array must retain its compact all-pointer layout"
            );
        }
    }
}

/// Install a built-in *getter-only* accessor on a prototype object so that
/// `Object.getOwnPropertyDescriptor(proto, key)` reflects it as a real
/// accessor descriptor `{ get, set: undefined, enumerable, configurable }`.
///
/// `getter_bits` is the NaN-boxed `f64` bits of the getter closure (0 = none).
/// The descriptor is non-enumerable and configurable, matching the ECMA-262
/// shape for `%TypedArray%.prototype` accessors like `length` / `byteLength` /
/// `byteOffset` / `buffer`. Reflection-only: this does NOT flip the hot-path
/// descriptor gate (see `set_builtin_accessor_descriptor`). #2060.
pub(crate) unsafe fn install_builtin_getter(proto: *mut ObjectHeader, key: &str, getter_bits: u64) {
    install_builtin_accessor(proto, key, getter_bits, 0);
}

/// [`install_builtin_getter`] with a setter too (`setter_bits`, 0 = none), for
/// the few spec accessors that have one (`Iterator.prototype.constructor`).
pub(crate) unsafe fn install_builtin_accessor(
    proto: *mut ObjectHeader,
    key: &str,
    getter_bits: u64,
    setter_bits: u64,
) {
    install_builtin_accessor_with_attrs(proto, key, getter_bits, setter_bits, BUILTIN_GETTER_ATTRS);
}

/// [`install_builtin_accessor`] with the given attributes, for an interface
/// whose accessors are not ECMA-262's `{ enumerable: false }` (WebIDL
/// attributes are `{ enumerable: true, configurable: true }`).
pub(crate) unsafe fn install_builtin_accessor_with_attrs(
    proto: *mut ObjectHeader,
    key: &str,
    getter_bits: u64,
    setter_bits: u64,
    attrs: PropertyAttrs,
) {
    if proto.is_null() || (proto as usize) < 0x10000 {
        return;
    }
    let key_str = crate::string::js_string_from_bytes(key.as_ptr(), key.len() as u32);
    if key_str.is_null() {
        return;
    }
    // Make the key discoverable by `own_key_present` / `getOwnPropertyNames`,
    // claimed WITH the accessor's attributes (charter step 3): the key arrives
    // as one edge of the prototype's list instead of arriving default and being
    // rewritten. Mirrors `set_builtin_accessor_descriptor` below, which then
    // finds the entry already in place.
    let entry = crate::object::key_attrs::AttrsEdit::Data(&[], attrs.bits).apply(
        crate::object::key_attrs::AttrsEdit::Accessor(&[], getter_bits != 0, setter_bits != 0)
            .apply(0),
    );
    ensure_key_in_keys_array_with_entry(proto, key_str, entry);
    mark_builtin_accessor_functions_non_constructable(getter_bits, setter_bits);
    // The `.name` of the getter and of the setter (`"get " + key`) is static
    // data of their function records (`with_name`); nothing is named here.
    set_builtin_accessor_descriptor(
        proto as usize,
        key.to_string(),
        AccessorDescriptor {
            get: getter_bits,
            set: setter_bits,
        },
        attrs,
    );
}

/// The getter and setter of a built-in accessor are built-in functions that
/// are not constructors (ECMA-262 10.3: only the functions a spec step names
/// a constructor have `[[Construct]]` and an own `prototype`). Birth them in
/// the non-constructor family, as `Object.prototype.__proto__`'s pair already
/// is, so `Reflect.ownKeys(getter)` and `getOwnPropertyDescriptor` agree.
fn mark_builtin_accessor_functions_non_constructable(getter_bits: u64, setter_bits: u64) {
    for bits in [getter_bits, setter_bits] {
        if bits == 0 {
            continue;
        }
        let value = crate::value::JSValue::from_bits(bits);
        if !value.is_pointer() {
            continue;
        }
        let ptr = value.as_pointer::<u8>() as usize;
        // A body whose record carries FN_NON_CONSTRUCTOR already says so for
        // every closure of it (the realm declares it that way); only a shared
        // body without the bit needs the per-closure mark.
        if crate::closure::is_closure_ptr(ptr)
            && !crate::closure::closure_body_is_non_constructor(
                ptr as *const crate::closure::ClosureHeader,
            )
        {
            super::super::native_module::set_builtin_closure_non_constructable(ptr);
        }
    }
}

/// Install a built-in accessor as an OWN property of a freshly allocated
/// ordinary object (node's per-instance getters such as `db.isOpen`): the key
/// is claimed with the accessor's attributes and the pair lives in the key's
/// slot, exactly as [`install_builtin_getter`] does for a prototype. The
/// caller keeps the heap still (`GcSuppressScope`) and roots the object.
pub(crate) unsafe fn install_own_builtin_accessor(
    obj: *mut ObjectHeader,
    key_str: *const crate::StringHeader,
    key: &str,
    getter_bits: u64,
    setter_bits: u64,
    attrs: PropertyAttrs,
) {
    if !crate::value::addr_class::is_above_handle_band(obj as usize) || key_str.is_null() {
        return;
    }
    mark_builtin_accessor_functions_non_constructable(getter_bits, setter_bits);
    install_own_accessor(obj, key_str, key, getter_bits, setter_bits, attrs);
}

/// Install the pair without changing the functions' own constructability.
#[inline]
pub(crate) unsafe fn install_own_accessor(
    obj: *mut ObjectHeader,
    key_str: *const crate::StringHeader,
    key: &str,
    getter_bits: u64,
    setter_bits: u64,
    attrs: PropertyAttrs,
) {
    let entry = crate::object::key_attrs::AttrsEdit::Data(&[], attrs.bits).apply(
        crate::object::key_attrs::AttrsEdit::Accessor(&[], getter_bits != 0, setter_bits != 0)
            .apply(0),
    );
    ensure_key_in_keys_array_with_entry(obj, key_str, entry);
    set_builtin_accessor_descriptor(
        obj as usize,
        key.to_string(),
        AccessorDescriptor {
            get: getter_bits,
            set: setter_bits,
        },
        attrs,
    );
}

/// A builtin getter's attributes: writable is N/A for an accessor;
/// enumerable=false, configurable=true.
const BUILTIN_GETTER_ATTRS: PropertyAttrs = PropertyAttrs::new(true, false, true);

/// O(1) own-key presence via the [[Set]]-path sidecar, for the
/// `Object.defineProperty` flow (#6743). Returns `Some(present)` when the
/// sidecar is applicable — a genuine wide object (keys past
/// `KEYS_INDEX_THRESHOLD`) with a valid heap string key — using the same
/// authoritative-miss trust model as the fast [[Set]] append. Returns `None`
/// when not applicable (caller falls back to the linear `own_key_present` /
/// `obj_value_has_own_key`). Native-module namespaces expose VIRTUAL keys
/// that never live in `keys_array`, so they always fall back.
pub(crate) unsafe fn own_key_present_via_index(
    obj: *mut ObjectHeader,
    key: *const crate::StringHeader,
) -> Option<bool> {
    own_key_via_index(obj, key, false)
}

/// [`own_key_present_via_index`] for a PROPERTY: a key whose entry is a
/// private field (#11791) is an element of the receiver, not a property, so
/// it answers `false`. The entry is read at the position the lookup found:
/// a list without attributes pays one flag test, and no other lookup runs.
pub(crate) unsafe fn own_property_present_via_index(
    obj: *mut ObjectHeader,
    key: *const crate::StringHeader,
) -> Option<bool> {
    own_key_via_index(obj, key, true)
}

unsafe fn own_key_via_index(
    obj: *mut ObjectHeader,
    key: *const crate::StringHeader,
    properties_only: bool,
) -> Option<bool> {
    if obj.is_null() || key.is_null() {
        return None;
    }
    // Centralized address classification (rejects handle bands / non-heap /
    // header-less slab addrs without dereferencing) + GC-type brand check —
    // both for the receiver and for whatever the keys_array slot holds (a
    // corrupted slot must classify as "no keys array", not fault; #321/#3527).
    match crate::value::addr_class::try_read_gc_header(obj as usize) {
        Some(h) if crate::gc_type_is_object!(h.obj_type) => {}
        _ => return None,
    }
    if (*obj).class_id == super::super::native_module::NATIVE_MODULE_CLASS_ID {
        return None;
    }
    if super::super::string_wrapper::has_index_key(obj as usize, key) {
        return Some(true);
    }
    let keys = crate::object::object_keys(obj);
    let keys_view = keys;
    if crate::object::overflow::is_table(keys.arr()) {
        // Object model step 4: an object's overflow is its complete, hashed
        // key index (§3.4), so its answer is authoritative either way.
        let found = if properties_only {
            super::super::keys_find_property_slot_by_key_ptr(keys, keys.count(), key)
        } else {
            super::super::keys_find_slot_by_key_ptr(keys, keys.count(), key)
        };
        return Some(found.is_some());
    }
    match crate::value::addr_class::try_read_gc_header(keys.arr() as usize) {
        Some(h) if crate::gc_type_is_array!(h.obj_type) => {}
        _ => return None,
    }
    let key_count = keys.count();
    let keys = keys.arr();
    if key_count < super::super::KEYS_INDEX_THRESHOLD {
        return None;
    }
    let name_ptr = (key as *const u8).add(std::mem::size_of::<crate::StringHeader>());
    let name_len = (*key).byte_len as usize;
    let name_bytes = std::slice::from_raw_parts(name_ptr, name_len);
    let key_hash = super::super::key_bytes_hash(name_ptr, name_len);
    match super::super::shapes::shape_slot_lookup_verdict(
        keys_view, name_bytes, key_hash, key_count, true,
    ) {
        super::super::shapes::KeysIndexVerdict::Found(slot) => Some(
            (!properties_only || !slot_is_private_entry(keys, slot as u32))
                // Object model §3.2: an optional key whose slot holds the
                // hole is absent (`key_view`).
                && !crate::object::key_view::position_is_hole(obj, keys_view, slot as u32),
        ),
        super::super::shapes::KeysIndexVerdict::Absent => Some(false),
        // A shortened or otherwise incomplete index cannot prove absence.
        // Preserve the caller's exact fallback instead of turning a stale miss
        // into a false negative.
        super::super::shapes::KeysIndexVerdict::Unindexed => None,
    }
}

/// Helper: does `key` appear in `obj.keys_array`?
pub(crate) unsafe fn own_key_present(
    obj: *mut ObjectHeader,
    key: *const crate::StringHeader,
) -> bool {
    own_key_lookup(obj, key, false)
}

/// [`own_key_present`] for a PROPERTY (see [`own_property_present_via_index`]):
/// `hasOwnProperty`, `Object.hasOwn` and `in` ask it, so a private field's
/// entry answers `false` where the lookup finds it.
pub(crate) unsafe fn own_property_present(
    obj: *mut ObjectHeader,
    key: *const crate::StringHeader,
) -> bool {
    own_key_lookup(obj, key, true)
}

/// Is position `slot` of `keys` a private field's entry (#11791)?
#[inline]
unsafe fn slot_is_private_entry(keys: *const crate::array::ArrayHeader, slot: u32) -> bool {
    crate::object::key_attrs::entry_is_private(crate::object::key_attrs::keys_entry(keys, slot))
}

unsafe fn own_key_lookup(
    obj: *mut ObjectHeader,
    key: *const crate::StringHeader,
    properties_only: bool,
) -> bool {
    // Every GC allocation is `align.max(8)`-aligned, so a real object pointer
    // has its low 3 bits clear. Rejecting misaligned `obj` keeps a non-object
    // value (e.g. a native-module namespace sentinel reaching `hasOwnProperty`
    // via a caller that didn't route through `extract_obj_ptr`) from being
    // dereferenced as an ObjectHeader. (#3527)
    if obj.is_null() || (obj as usize) < 0x10000 || (obj as usize) & 0x7 != 0 || key.is_null() {
        return false;
    }
    if let Some(present) = crate::process::process_env_has_field(obj, key) {
        return present;
    }
    // Only a genuine `GC_TYPE_OBJECT` carries a ShapeId that can derive a keys
    // array. A non-object receiver that still cleared the alignment/range
    // guard above — most importantly a real `Map`/`Set`, whose 16-byte header
    // is only `size`/`capacity`/`entries` — has no such field, so reading
    // `crate::object::object_keys_array(obj)` loads 8 bytes past the header into the adjacent
    // allocation. A `Map` reaching `js_object_get_field_by_name`'s `.size`
    // fast path (an `any`-typed `map.size` dispatched by name) did exactly
    // that: the out-of-bounds word was a live neighbour's GC-header value,
    // which cleared the keys-pointer guard below and then SIGBUS'd on the
    // `[keys-8]` type-tag read. `try_read_gc_header` rejects header-less slab
    // allocations and non-heap addresses without dereferencing them. A
    // non-object has no own string keys, so answer false and let the caller
    // fall through to the type-specific tail (which serves e.g. `Map.size`).
    match crate::value::addr_class::try_read_gc_header(obj as usize) {
        Some(h) if crate::gc_type_is_object!(h.obj_type) => {}
        _ => return false,
    }
    if super::super::string_wrapper::has_index_key(obj as usize, key) {
        return true;
    }
    let keys_view = crate::object::object_keys(obj);
    if keys_view.is_null() {
        return false;
    }
    let keys = keys_view.arr();
    let keys_ptr = keys as usize;
    // Same alignment invariant for the derived keys-array pointer: when `obj` is not a
    // genuine object its would-be shape token is garbage that may land in the
    // address range yet be misaligned. Without this guard the `[keys-8]`
    // GcHeader read below SIGBUSes on that garbage. (#3527)
    if (keys_ptr as u64) >> 48 != 0 || keys_ptr < 0x10000 || keys_ptr & 0x7 != 0 {
        return false;
    }
    // Validate keys_array GC header
    let keys_gc = (keys as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
    if !matches!(
        (*keys_gc).obj_type,
        crate::gc_array_type_pat!() | crate::gc::GC_TYPE_OVERFLOW
    ) {
        return false;
    }
    let key_count = keys_view.count();
    // The shared helper distinguishes a complete index miss from an index that
    // cannot answer. Complete misses are authoritative, so Object.assign's
    // growing destination does not scan every preceding key before appending;
    // stale/incomplete indexes retain the dense-slot correctness fallback.
    // Slots and counts are u32 throughout, so there is no 65,536-key ceiling.
    let position = if properties_only {
        super::super::keys_find_property_slot_by_key_ptr(keys_view, key_count, key)
    } else {
        super::super::keys_find_slot_by_key_ptr(keys_view, key_count, key)
    };
    // Object model §3.2: an optional key whose slot holds the hole is absent
    // (`key_view`).
    position.is_some_and(|p| !crate::object::key_view::position_is_hole(obj, keys_view, p))
}
