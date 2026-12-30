//! The packed words of a loop region: whether one guard admits every named key
//! of a shape, and where those keys live.

use super::*;

/// Step 4b loop regions: where objects of an ORDINARY, generation-0,
/// tombstone-free shape (the caller checked all three) keep `key` — `(false,
/// slot)`, the key's storage slot, in the inline block, or `(true, position)` in the spill buffer: a
/// position at or past the live inline bound IS the key's index in the
/// buffer. Answered the inline range front to back, then the spill range
/// back to front (#10595: a
/// shadowed field's most-derived position wins). The list is bounded by the
/// shape's own key count, never its backing's length (#10969).
/// Allocation-free; never calls user code.
#[inline(never)]
#[optimize(size)]
pub(super) fn region_key_location(
    keys: u64,
    count: u32,
    inline: u32,
    key_bits: u64,
) -> Option<(bool, usize)> {
    let mut wanted_buf = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    let mut stored_buf = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    unsafe {
        let wanted = crate::string::js_string_key_bytes(
            crate::JSValue::from_bits(key_bits),
            &mut wanted_buf,
        )?;
        let (slots, len) =
            crate::object::keys_array_dense_slots_resolved(keys as usize as *const ArrayHeader);
        if slots.is_null() {
            return None;
        }
        let hi = len.min(count as usize);
        let lo = hi.min(inline as usize);
        let mut matches = |i: usize| {
            let stored = crate::JSValue::from_bits((*slots.add(i)).to_bits());
            stored.bits() == key_bits
                || crate::string::js_string_key_bytes(stored, &mut stored_buf) == Some(wanted)
        };
        // A key list with attributes keeps each key's storage slot apart from
        // its position (a class family instance whose keys were stored out of
        // declaration order lists them in insertion order over the family's
        // slots): the word names the storage slot. A spill key is addressed
        // by its position, so a list that moved one is not served.
        let list = keys as usize as *const ArrayHeader;
        if let Some(i) = (0..lo).find(|&i| matches(i)) {
            let slot = crate::object::key_attrs::key_storage_slot(list, i as u32) as usize;
            return (slot < inline as usize).then_some((false, slot));
        }
        let i = (lo..hi).rev().find(|&i| matches(i))?;
        (crate::object::key_attrs::key_storage_slot(list, i as u32) as usize == i)
            .then_some((true, i))
    }
}

/// The empty region guard word: its low 32 bits are `u32::MAX`, which is never
/// a live ShapeId, so an unprimed region's shape compare can only miss.
pub const REGION_GUARD_WORD_EMPTY: u64 = 0xFFFF_FFFF;
/// Most distinct keys one region word can carry (6 bits each above the id).
pub const REGION_GUARD_MAX_KEYS: u32 = 5;
const REGION_GUARD_SLOT_BITS: u32 = 6;

/// Step 4b loop regions: pack a LOOP region's word, which licenses bare
/// STORES as well as bare reads, or return [`REGION_GUARD_WORD_EMPTY`].
///
/// The loop guard proves each key is an ordinary own slot of `shape_id`
/// (ordinary kind, semantic generation 0, no tombstones). A store additionally
/// needs every covered key to be a WRITABLE DATA
/// property, which is the shape's attribute summary: zero means every key the
/// shape names carries default attributes (data, writable, enumerable,
/// configurable). A nonzero summary refuses the whole word; the loop then runs
/// its generic body, which is today's code. Refusing is always correct.
///
/// The per-object store facts that are NOT shape facts yet (receiver kind,
/// Array-subclass numeric proof: DESIGN §6.5a) are tested by the emitted
/// guard itself, on the object, not here.
///
/// SPILL-located keys (the S5 facts): a key at or past the shape's live
/// inline bound lives at index `position` of the object's spill buffer,
/// and every carrier of the shape
/// has that storage — the same claim
/// the emitted `pic.spill.hit` rests on, published under the same conditions
/// (object-owned spill storage, an index it can address). Such a word carries
/// the ShapeId with `PACKED_SPILL_FLIP` flipped into it — the S5 convention —
/// so the guard's plain compare admits only all-inline words and a second
/// compare, on its miss side, selects the region's spill copy. A spill key is
/// served to READS only: a key in `stored_mask` must be inline (a spill store
/// owes the buffer's own GC bookkeeping, which the bare store does not do).
///
/// A key in `boxed_mask` is one a bare store may write a value the compiler
/// did not prove a canonical double (charter step 5): the bare store runs no
/// field-representation check, so its slot must be an `Any` lane of the
/// shape. A proven canonical double is valid for `Any` and `F64` lanes.
/// Any stored SPECIAL lane is refused: a ConstFn body change requires the
/// checked slot funnel even when the new value is a canonical Number.
/// A read-only numeric region may also use `OrdinaryUnmarked`: the missing
/// birth mark withdraws store permission, not the own-data slot layout.
/// Receivers with virtual read semantics remain refused by their prototype
/// classification, and every covered key must be requested as an inline
/// Number read. A Number read (R) on a lane that is not an identity F64 lane
/// sets [`REGION_LOOP_WORD_VALUE_TEST`]: the guard then tests the value.
/// A layout whose keys may hold the hole sets
/// [`REGION_LOOP_WORD_PRESENCE_TEST`]: the guard then tests each key's slot.
#[unsafe(no_mangle)]
pub extern "C" fn js_region_loop_pack(
    shape_id: u32,
    n: u32,
    k0: u64,
    k1: u64,
    k2: u64,
    k3: u64,
    k4: u64,
    stored_mask: u32,
    boxed_mask: u32,
) -> u64 {
    let shape_id = LayoutWord(shape_id);
    region_loop_pack(
        shape_id,
        n,
        [k0, k1, k2, k3, k4],
        stored_mask,
        boxed_mask,
        0,
    )
    .unwrap_or(REGION_GUARD_WORD_EMPTY)
}

/// Why [`js_region_loop_pack`] refused a shape — the route census's refusal
/// histogram (DESIGN §9.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RegionRefusal {
    /// Not an ordinary-band ShapeId (dictionary / exotic), or a bad key count.
    Band,
    /// A key is an accessor, private, or not writable/enumerable/configurable
    /// data (a key that may hold the hole is served with a presence test).
    Summary,
    /// Ineligible receiver/read kind, non-zero semantic generation, or tombstones.
    Kind,
    /// A key is not in the shape at all (inherited, or absent).
    Absent,
    /// A key the body STORES is spill-located.
    SpillStored,
    /// A spill-located key the S5 path could not serve (storage disabled,
    /// index past `SPILL_MAX_FIELD_INDEX`, or past the word's 6-bit field).
    SpillUnservable,
    /// An inline slot past the word's 6-bit field (>= 32).
    Range,
    /// A key a bare store may write a non-double into is not an `Any` lane.
    F64Stored,
    /// A requested Number read is spill-located, on a SPECIAL lane, or on a
    /// non-identity lane a bare store may write a non-Number into; or a bare
    /// store targets a SPECIAL lane that requires the checked slot funnel.
    Rep,
}

#[inline(never)]
#[optimize(size)]
pub(super) fn region_loop_pack(
    shape_id: LayoutWord,
    n: u32,
    keys: [u64; 5],
    stored_mask: u32,
    boxed_mask: u32,
    r_mask: u32,
) -> Result<u64, RegionRefusal> {
    use RegionRefusal::*;
    if !is_site_matchable_layout_word(shape_id.0) || n == 0 || n > REGION_GUARD_MAX_KEYS {
        return Err(Band);
    }
    let record = shape_record_for_word(shape_id).ok_or(Band)?;
    // A layout whose keys may hold the hole (every class family's, for life)
    // is served: the shape says "may have holes", the object proves "has this
    // key" (object model §3.2, `key_view`). The word then carries
    // `REGION_LOOP_WORD_PRESENCE_TEST` and the emitted guard tests each key's
    // slot on the object. Every other summary bit still refuses.
    let holes = match record.summary() {
        0 => false,
        crate::object::key_attrs::SUMMARY_HOLES => true,
        _ => return Err(Summary),
    };
    // Borrow the same record throughout priming; no descriptor clone or
    // second slab probe, and no allocation/callback in this operation.
    let descriptor = unsafe { &*record.0.as_ptr() };
    let unmarked_numeric_read = descriptor.kind_is(ShapeObjectKind::OrdinaryUnmarked)
        && stored_mask == 0
        && boxed_mask == 0
        && r_mask == (1 << n) - 1;
    if (!descriptor.kind_is(ShapeObjectKind::Ordinary) && !unmarked_numeric_read)
        || descriptor.proto_id == PROTO_ID_PER_OBJECT
        || descriptor.semantic_generation != 0
        || descriptor.hole_count != 0
    {
        return Err(Kind);
    }
    // (spilled, inline slot or spill index) per key.
    let mut at = [(false, 0usize); REGION_GUARD_MAX_KEYS as usize];
    let mut any_spill = false;
    for (i, &key) in keys.iter().enumerate().take(n as usize) {
        let (spilled, position) = region_key_location(
            descriptor.keys,
            descriptor.logical_key_count,
            descriptor.live_inline_slot_count,
            key,
        )
        .ok_or(Absent)?;
        if spilled {
            if stored_mask & (1 << i) != 0 {
                return Err(SpillStored);
            }
            // The guard's presence test reads inline slots only.
            if holes {
                return Err(SpillUnservable);
            }
            if position >= crate::object::spill::SPILL_MAX_FIELD_INDEX {
                return Err(SpillUnservable);
            }
            any_spill = true;
        }
        at[i] = (spilled, position);
    }
    // Every field is `slot` (< 32) or `32 + spill index` (< 63), in BOTH
    // kinds of word: a region with two receivers may run its spill copy for
    // one receiver's spill word while the other's word is all-inline, and
    // that copy reads each field the same way.
    let id = if any_spill {
        shape_id.0 ^ crate::object::field_get_set::PACKED_SPILL_FLIP
    } else {
        shape_id.0
    };
    let mut word = u64::from(id);
    // An R key's value test rejects the hole too, so on a holey layout every
    // R key is value-tested, whatever its lane.
    let mut value_test = holes && r_mask & ((1u32 << n) - 1) != 0;
    for (i, &(spilled, n_at)) in at.iter().enumerate().take(n as usize) {
        // A canonical Number cannot preserve a ConstFn body identity. Every
        // SPECIAL write must use the checked slot funnel before storing;
        // numeric writes to other lanes and read-only SPECIAL keys are safe.
        if !spilled
            && stored_mask & (1 << i) != 0
            && descriptor.lane(n_at as u32) == crate::object::field_rep::REP_SPECIAL
        {
            return Err(Rep);
        }
        if r_mask & (1 << i) != 0 {
            // R wants the slot's raw bits to be a canonical Number. An inline
            // identity F64 lane guarantees it for every carrier. Any other
            // inline lane that is not SPECIAL (Any, or a deprecated F64) can
            // hold it per OBJECT: the word then carries
            // `REGION_LOOP_WORD_VALUE_TEST` and the emitted guard tests each
            // R slot's value on the object before F runs (and again on every
            // re-check). Inside F nothing writes such a slot except a bare
            // store, so a key a bare store may write a non-Number into
            // (`boxed_mask`) cannot be R.
            if spilled || n_at >= crate::object::field_rep::REP_SLOTS as usize {
                return Err(Rep);
            }
            match crate::object::field_rep::slot_rep(descriptor.rep, n_at as u32) {
                crate::object::field_rep::REP_F64 => {}
                crate::object::field_rep::REP_SPECIAL => return Err(Rep),
                _ if boxed_mask & (1 << i) != 0 => return Err(Rep),
                _ => value_test = true,
            }
        }
        if !spilled
            && boxed_mask & (1 << i) != 0
            && descriptor.lane(n_at as u32) != crate::object::field_rep::REP_ANY
        {
            return Err(F64Stored);
        }
        let field = match spilled {
            false if n_at < 32 => n_at,
            true if n_at < 31 => 32 + n_at,
            false => return Err(Range),
            true => return Err(SpillUnservable),
        };
        word |= (field as u64) << (32 + REGION_GUARD_SLOT_BITS * i as u32);
    }
    if value_test {
        word |= REGION_LOOP_WORD_VALUE_TEST;
    }
    if holes {
        word |= REGION_LOOP_WORD_PRESENCE_TEST;
    }
    Ok(word)
}

/// The word a loop region's site holds once its last bounded prime attempt
/// was refused: all ones. Its id half is `REGION_GUARD_WORD_EMPTY`'s, which no
/// object carries, so it can never match; the emitted guard tests for it
/// FIRST and skips the receiver test (DESIGN §4.3).
pub const REGION_LOOP_WORD_RETIRED: u64 = u64::MAX;

/// Bit 63 of a published loop-region word: some key the region reads as a
/// Number (R) sits on a lane that does not guarantee one for every carrier
/// (an `Any` or deprecated lane), so the emitted guard must test each R
/// slot's value on the object itself before F runs. Field indices occupy
/// bits 32..62 at most (five 6-bit fields), so the bit is free; the word's
/// id half is a ShapeId, so a word carrying it is never
/// [`REGION_LOOP_WORD_RETIRED`].
pub const REGION_LOOP_WORD_VALUE_TEST: u64 = 1 << 63;

/// Bit 62 of a published loop-region word: the shape's keys may hold the
/// hole (`SUMMARY_HOLES`, every class family's layout), so the emitted guard
/// tests, on the object, that each key it does not value-test holds no
/// `TAG_HOLE` before F runs (an R key's value test already rejects it).
/// Field indices end at bit 61, so the bit is free.
///
/// The guard proves presence once, and inside F no JS runs. A present key of
/// a holey layout becomes absent only through a delete, which moves the
/// object to its overflow and so changes its word (`overflow::delete` sets
/// the shadow bit). A re-check after JS does not re-test presence: a word
/// with this bit fails the re-check (as a value-tested learned word does),
/// so F is entered only through the full guard.
pub const REGION_LOOP_WORD_PRESENCE_TEST: u64 = 1 << 62;

crate::cteval!(pure);
/// Compute a loop region's word ([`js_region_loop_pack`]) and publish it; the
/// loop-region publisher, with a single atomic word for the id and slots.
/// `last` is non-zero on the site's final bounded attempt: a refusal then
/// publishes [`REGION_LOOP_WORD_RETIRED`].
///
/// # Safety
///
/// `word` must be null or point to a live, 8-byte-aligned `AtomicU64`, and
/// the first `n` keys must be the bits of live strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_region_loop_prime(
    word: *const core::sync::atomic::AtomicU64,
    shape_id: u32,
    n: u32,
    k0: u64,
    k1: u64,
    k2: u64,
    k3: u64,
    k4: u64,
    last: u32,
    stored_mask: u32,
    boxed_mask: u32,
    r_mask: u32,
) -> u64 {
    let shape_id = LayoutWord(shape_id);

    let verdict = region_loop_pack(
        shape_id,
        n,
        [k0, k1, k2, k3, k4],
        stored_mask,
        boxed_mask,
        r_mask,
    );
    region_loop_prime_census(verdict);
    let packed = verdict.unwrap_or(REGION_GUARD_WORD_EMPTY);
    if word.is_null() {
        return REGION_GUARD_WORD_EMPTY;
    }
    if packed == REGION_GUARD_WORD_EMPTY {
        if last != 0 {
            (*word).store(
                REGION_LOOP_WORD_RETIRED,
                core::sync::atomic::Ordering::Relaxed,
            );
            crate::hot_diag::recv_route_note_runtime(crate::hot_diag::RT_ROUTE_RLOOP_RETIRE);
        }
        return REGION_GUARD_WORD_EMPTY;
    }
    (*word).store(packed, core::sync::atomic::Ordering::Relaxed);
    packed
}

/// The route census's verdict on one loop-region prime (a relaxed load and a
/// not-taken branch outside a census build): accepted, or WHY it was refused
/// ([`RegionRefusal`]).
fn region_loop_prime_census(verdict: Result<u64, RegionRefusal>) {
    use crate::hot_diag::{
        RT_ROUTE_RLOOP_PRIME_OK, RT_ROUTE_RLOOP_REFUSE_ABSENT, RT_ROUTE_RLOOP_REFUSE_BAND,
        RT_ROUTE_RLOOP_REFUSE_F64_STORED, RT_ROUTE_RLOOP_REFUSE_KIND, RT_ROUTE_RLOOP_REFUSE_RANGE,
        RT_ROUTE_RLOOP_REFUSE_REP, RT_ROUTE_RLOOP_REFUSE_SPILL_STORED,
        RT_ROUTE_RLOOP_REFUSE_SPILL_UNSERVABLE, RT_ROUTE_RLOOP_REFUSE_SUMMARY,
        recv_route_note_runtime,
    };
    let route = match verdict {
        Ok(_) => RT_ROUTE_RLOOP_PRIME_OK,
        Err(RegionRefusal::Band) => RT_ROUTE_RLOOP_REFUSE_BAND,
        Err(RegionRefusal::Summary) => RT_ROUTE_RLOOP_REFUSE_SUMMARY,
        Err(RegionRefusal::Kind) => RT_ROUTE_RLOOP_REFUSE_KIND,
        Err(RegionRefusal::Absent) => RT_ROUTE_RLOOP_REFUSE_ABSENT,
        Err(RegionRefusal::SpillStored) => RT_ROUTE_RLOOP_REFUSE_SPILL_STORED,
        Err(RegionRefusal::SpillUnservable) => RT_ROUTE_RLOOP_REFUSE_SPILL_UNSERVABLE,
        Err(RegionRefusal::Range) => RT_ROUTE_RLOOP_REFUSE_RANGE,
        Err(RegionRefusal::F64Stored) => RT_ROUTE_RLOOP_REFUSE_F64_STORED,
        Err(RegionRefusal::Rep) => RT_ROUTE_RLOOP_REFUSE_REP,
    };
    recv_route_note_runtime(route);
}

/// Keepalive anchor — `js_region_loop_prime` is called only from generated
/// code (a loop region's entry miss).
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_REGION_LOOP_PRIME: unsafe extern "C" fn(
    *const core::sync::atomic::AtomicU64,
    u32,
    u32,
    u64,
    u64,
    u64,
    u64,
    u64,
    u32,
    u32,
    u32,
    u32,
) -> u64 = js_region_loop_prime;
