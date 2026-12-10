//! Megamorphic stub cache for dynamic string-keyed property READS.
//!
//! The read twin of the dynamic-write stub in `proxy::put_value`, and it exists
//! for the same reason: a site that rotates more keys than a per-site cache can
//! hold gets no benefit from one, so the cache has to be keyed on the PROGRAM's
//! live `(shape, key)` pairs instead of on a site.
//!
//! What a hit skips is the point. `js_object_get_field_by_name`'s fast lane
//! re-proves a long chain on every read — address-class checks, the interned-key
//! flag, arena classification, header type/flags/class, keys-array validation —
//! and then consults the read-plan cache, whose epoch is bumped by the
//! incremental collector at loop-poll cadence, so on a plain read loop it is
//! repeatedly cold and falls through to a shape-index hash lookup. A stub hit
//! replaces all of that with a handful of loads and compares.
//!
//! # Why entries cannot go stale dangerously
//!
//! Every hit re-validates the receiver's CURRENT state: heap-object type, not
//! forwarded, none of the blocking flags, a real class id, and — decisively —
//! the receiver's current shape token. The token identifies the exact key set
//! AND order, so a matching token means the cached slot still names this key.
//! A stale entry therefore misses; it cannot resolve to the wrong property.
//!
//! The same guard runs before an entry is INSTALLED, and it is one function
//! ([`stub_receiver_token`]), not two copies (#10768). The prime's copy had
//! lost the `GC_FLAG_FORWARDED` test, and the probe's test does not cover for
//! it: see that function for why.
//!
//! The token also carries the slot word's inline-versus-overflow verdict,
//! which is decided at prime time and never re-derived. That holds because a
//! ShapeId pins `max(live_inline_slot_count, INLINE_SLOT_FLOOR)`: an ordinary
//! bound change mints a new id, and the one in-place writer —
//! `shapes::try_update_stable_tombstone_shape{,_cached}` for #9064's
//! stable-tombstone receivers — refuses any update that would move it.
//!
//! Entries hold no roots and no addresses: the key is stored as CONTENT bits
//! (an SSO immediate, or a short ASCII heap string folded to the bits its
//! content would encode as), so a key that dies and has its address recycled
//! cannot produce a false hit. Keys that do not fit the inline form are simply
//! not cached — the same rule the write stub follows, and for the same reason.
//!
//! # Two ways, not one
//!
//! Direct-mapped was measured on the write side and it is a trap: a colliding
//! pair evicts each other on every rotation through the key set, so both miss
//! FOREVER — the miss is permanent, not probabilistic. Making that table 2-way
//! at equal capacity was worth 50% on the write loop (#8977). This one starts
//! 2-way for that reason.

use crate::codegen_abi::LayoutWord;
use crate::object::ObjectHeader;

const READ_STUB_BUCKETS: usize = 2048;
const READ_STUB_ASSOC: usize = 2;

/// One way of a bucket: `(token, key_bits, word)`; `token == 0` is empty.
#[derive(Clone, Copy)]
struct StubWay {
    token: u64,
    key_bits: u64,
    word: u64,
}

#[derive(Clone, Copy)]
struct StubBucket([StubWay; READ_STUB_ASSOC]);

// SAFETY: integer fields only; a zero token is the empty way, and a probe
// never matches it.
unsafe impl crate::zeroed_cache::ZeroEmpty for StubBucket {}

crate::perry_thread_local! {
    // Off-TLS zero pages: the 98 KB table used to sit in every thread's
    // static TLS block, which each thread's start copies and zeroes, JS or
    // not. Buckets come from a live prefix that grows with the entries filed
    // (`zeroed_cache::PrefixPages`).
    static READ_STUB: crate::zeroed_cache::PrefixPages<StubBucket, READ_STUB_BUCKETS> =
        const { crate::zeroed_cache::PrefixPages::new() };
}

/// Content bits for a key, or `None` when it must not be cached.
///
/// Only keys representable inline are admitted, so an entry names a STRING
/// VALUE and never an address. See the module note on staleness.
#[inline(always)]
pub(crate) fn read_stub_key_bits(key: *const crate::StringHeader) -> Option<u64> {
    unsafe { crate::string::short_ascii_sso_bits(key) }
}

#[inline(always)]
fn bucket_of(token: u64, key_bits: u64, bits: u32) -> usize {
    // Multiplicative mixing taking the TOP bits of the product. An SSO key's
    // LOW bits are its first byte, so a low-bit index collapses a whole key
    // family onto a few buckets — measured on the write side before #8977.
    // The token is mixed BEFORE it meets the key: layout words of one program
    // are consecutive rows and short keys differ in their first byte's low
    // bits, so a bare `token ^ key_bits` maps (row r, key k) and (row r ^ d,
    // key k ^ d) to one bucket. Three such pairs thrash a two-way bucket, and
    // which pairs meet moved with every program's row numbering.
    // The index is the product's TOP bits, a single shift with no mask, so
    // the token's own multiply costs nothing over the old `token ^ key` hash.
    let h =
        (token.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ key_bits).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    (h >> (64 - bits)) as usize
}

/// An entry word with this bit set is a CONFIRMED ABSENCE, not a slot: an
/// ordinary Get of the key on a receiver of the entry's shape answers
/// `undefined`, as long as the terminal object still has the ShapeId in the
/// word's low 32 bits (0: the shape's [[Prototype]] is null, there is no
/// terminal to check). See [`read_stub_prime_absent`].
const ABSENT_ENTRY: u64 = 1 << 63;

#[inline(always)]
fn read_stub_probe(token: u64, key_bits: u64) -> Option<u64> {
    // `try_with`: the table has a destructor (it unmaps its pages), and a
    // read from a later TLS destructor must miss, not panic.
    READ_STUB
        .try_with(|t| {
            let bucket = unsafe { &(*t.get())[bucket_of(token, key_bits, t.bits())] };
            for way in bucket.0.iter() {
                if way.token == token && way.key_bits == key_bits && way.token != 0 {
                    return Some(way.word);
                }
            }
            None
        })
        .ok()
        .flatten()
}

#[inline(always)]
fn read_stub_insert(token: u64, key_bits: u64, slot: u64) {
    // A stub entry answers for a shape like a site word does: never for a
    // dictionary shape (`shapes::SITE_SHAPE_ID_END`).
    if !crate::object::shapes::is_site_matchable_token(token) || key_bits == 0 {
        return;
    }
    // Admission belongs to publication. Alias registration changes the shape,
    // so a hit on an admitted shape needs no second shape-kind lookup.
    if crate::object::shapes::shape_object_kind_for_word(LayoutWord(token as u32))
        .is_some_and(crate::object::shapes::ShapeObjectKind::is_native_alias)
    {
        return;
    }
    // As the probe: after the table's destructor ran, filing is skipped.
    let _ = READ_STUB.try_with(|t| {
        let entry = StubWay {
            token,
            key_bits,
            word: slot,
        };
        if read_stub_file(t, entry) {
            // Re-file every entry under the doubled width.
            t.grow(|old| {
                for way in old.0 {
                    if way.token != 0 {
                        read_stub_file(t, way);
                    }
                }
            });
        }
    });
}

/// Write `entry` into its bucket: over its own way, else into an empty way,
/// else into way 0 after shifting the others down. True when the table
/// should grow now.
#[inline(always)]
fn read_stub_file(
    t: &crate::zeroed_cache::PrefixPages<StubBucket, READ_STUB_BUCKETS>,
    entry: StubWay,
) -> bool {
    let bucket = unsafe { &mut (*t.get())[bucket_of(entry.token, entry.key_bits, t.bits())].0 };
    for way in bucket.iter_mut() {
        if way.token == entry.token && way.key_bits == entry.key_bits {
            *way = entry;
            return false;
        }
    }
    for way in bucket.iter_mut() {
        if way.token == 0 {
            *way = entry;
            return t.note_filled();
        }
    }
    for i in (1..READ_STUB_ASSOC).rev() {
        bucket[i] = bucket[i - 1];
    }
    bucket[0] = entry;
    false
}

/// The receiver's shape token, or `None` when it has no live shape.
///
/// Same discriminated form the write ICs use, so the two caches agree on what
/// "this shape" means.
#[inline(always)]
unsafe fn receiver_shape_token(obj: *const ObjectHeader) -> Option<u64> {
    let stamp = crate::object::shapes::object_shape_stamp(obj);
    if stamp == LayoutWord(0) {
        return None;
    }
    Some(crate::object::shapes::PIC_ID_TOKEN_BIT | stamp.0 as u64)
}

/// The stub's receiver guard: the token to file or look up an entry under, or
/// `None` when the stub must not answer for this receiver at all.
///
/// Heap-object type, not forwarded, none of the blocking flags, a real class
/// id, a live shape. The probe ([`read_stub_lookup`]) and the prime
/// ([`read_stub_prime`]) both call this, and the table accessors are private,
/// so the two arms cannot drift apart again (#10768).
///
/// They had. The prime's copy of this chain skipped `GC_FLAG_FORWARDED`, and
/// the probe's copy of the check does not cover for that: a later hit on an
/// entry comes from some other, live receiver, not from the forwarded one.
/// What has kept it harmless is layout, not a guard. An evacuating copy
/// writes the forwarding address over the first payload word
/// (`gc::set_forwarding_address`), which on an `ObjectHeader` is `class_id`
/// plus the ShapeId word. On a 64-bit host the ShapeId word then holds the
/// address's upper half, which can never reach `SHAPE_ID_BASE`, so the stamp
/// reads as absent and no token comes back. On ILP32 the forwarding word
/// covers `class_id` alone. Both are facts about the id range and the header
/// layout, and neither says anything about the stub, so the stub checks the
/// flag itself.
///
/// # Safety
/// `obj` must be a plausible heap address or arbitrary non-pointer bits;
/// nothing is dereferenced before the GC header read classifies it.
#[inline(always)]
unsafe fn stub_receiver_token(obj: *const ObjectHeader) -> Option<u64> {
    let gc = crate::value::addr_class::try_read_gc_header(obj as usize)?;
    const STUB_BLOCKING: u16 =
        crate::gc::OBJ_FLAG_HAS_DESCRIPTORS | crate::gc::OBJ_FLAG_TYPED_ARRAY_PROTO;
    if crate::gc_type_is_not_object!(gc.obj_type)
        || gc.gc_flags & crate::gc::GC_FLAG_FORWARDED != 0
        || gc._reserved & STUB_BLOCKING != 0
    {
        return None;
    }
    let class_id = (*obj).class_id;
    if class_id == 0 || class_id == crate::object::NATIVE_MODULE_CLASS_ID {
        return None;
    }
    receiver_shape_token(obj)
}

/// Answer a read of `key_bits` on `obj` from the stub, or `None` to take the
/// caller's normal route.
///
/// # Safety
/// As [`stub_receiver_token`].
#[inline(always)]
pub(crate) unsafe fn read_stub_lookup(obj: *const ObjectHeader, key_bits: u64) -> Option<f64> {
    let token = stub_receiver_token(obj)?;
    let word = read_stub_probe(token, key_bits)?;
    if word & ABSENT_ENTRY != 0 {
        return None;
    }
    read_slot_by_tag(obj, obj as usize, word as u32)
}

/// [`read_stub_lookup`] for the computed-key read (`object::dynamic_key_read`),
/// which also takes an ABSENT entry's answer: `undefined`, once the terminal
/// object named in the entry still has the ShapeId it was confirmed under.
///
/// The receiver's own token is half the proof: a ShapeId pins the exact own
/// key set, that no own key is an accessor (a descriptor change transitions
/// it, #10824) and the [[Prototype]] identity, so a receiver that matches
/// lacks the key exactly as the primed one did and links where it did. The
/// other half is the terminal's ShapeId: `%Object.prototype%` lacked the key
/// at that id, and any key add, delete or descriptor change on it moves it.
///
/// # Safety
/// As [`stub_receiver_token`].
#[inline(always)]
pub(crate) unsafe fn read_stub_lookup_or_absent(
    obj: *const ObjectHeader,
    key_bits: u64,
) -> Option<f64> {
    let token = stub_receiver_token(obj)?;
    let word = read_stub_probe(token, key_bits)?;
    if word & ABSENT_ENTRY == 0 {
        return read_slot_by_tag(obj, obj as usize, word as u32);
    }
    let terminal = word as u32;
    if terminal != 0 {
        // The receiver's own default: its creation realm's (one realm off-host).
        let proto = crate::object::prototype_chain::realm_default_prototype_addr(obj as usize);
        if proto == 0
            || crate::object::shapes::object_shape_stamp(proto as *const ObjectHeader)
                != LayoutWord(terminal)
        {
            return None;
        }
    }
    Some(f64::from_bits(crate::value::TAG_UNDEFINED))
}

/// Record that a Get of `key_bits` on a receiver with `token`'s shape answers
/// `undefined` while `%Object.prototype%` has ShapeId `terminal` (0: the shape
/// links to null). Only `dynamic_key_read` calls this, after the generic Get
/// returned `undefined` for a receiver whose shapes it had proved lack the key
/// (`method_site::read_holder::dynamic_absent_terminal`), the A2 holder's own
/// discipline: shape facts, confirmed by the getter, before anything is filed.
///
/// `token` is the one [`stub_receiver_token`] returned for that receiver
/// before the Get, so the entry names the shape the facts were proved on.
pub(crate) fn read_stub_prime_absent(token: u64, key_bits: u64, terminal: u32) {
    read_stub_insert(token, key_bits, ABSENT_ENTRY | u64::from(terminal));
}

/// The stub token for `obj`, or `None` when the stub must not answer for it
/// (see [`stub_receiver_token`]); what [`read_stub_prime_absent`] files under.
///
/// # Safety
/// As [`stub_receiver_token`].
#[inline]
pub(crate) unsafe fn read_stub_token(obj: *const ObjectHeader) -> Option<u64> {
    stub_receiver_token(obj).filter(|&t| crate::object::shapes::is_site_matchable_token(t))
}

/// Record that `key_bits` lives at `slot_word` (carrying
/// `IC_SLOT_OVERFLOW_BIT` when it is an overflow slot) on `obj`'s CURRENT
/// shape. A receiver the lookup would refuse is not recorded.
///
/// # Safety
/// As [`stub_receiver_token`].
#[inline]
pub(crate) unsafe fn read_stub_prime(obj: *const ObjectHeader, key_bits: u64, slot_word: u32) {
    if let Some(token) = stub_receiver_token(obj) {
        read_stub_insert(token, key_bits, u64::from(slot_word));
    }
}

/// Resolve an own data slot straight from an SSO key's CONTENT bits, without
/// building a `StringHeader` for it at all.
///
/// The computed-read lowering hands the key to `js_get_string_pointer_unified`
/// before calling the by-name entry, because that entry's signature wants a
/// `*const StringHeader`. For an SSO key that means materialising inline bytes
/// onto the heap — an intern hash and table probe — on EVERY read, purely to
/// satisfy a pointer signature. On the combined overwrite loop
/// `intern_dispatch_bytes` is 5.5% of self time, all of it that.
///
/// Validation is the read stub's usual one ([`stub_receiver_token`]), so this
/// can only answer for a receiver the stub was primed from. Anything else
/// returns `None` and the caller takes its normal route.
///
/// # Safety
/// `obj` must be a plausible heap address or null; nothing is dereferenced
/// before the GC header read classifies it.
pub(crate) unsafe fn try_read_by_content_bits(
    obj: *const ObjectHeader,
    key_bits: u64,
) -> Option<f64> {
    read_stub_lookup(obj, key_bits)
}

/// Read the value a bit-tagged cached slot names. The inline/overflow verdict
/// was decided at prime time (`IC_SLOT_OVERFLOW_BIT`, see `proxy::put_value`)
/// under the exact shape id the caller's token match just re-proved, so no
/// bound is fetched here. #9064's private stable-tombstone state is the one
/// mutable shape epoch: its deleted slot contains `TAG_HOLE`, which must miss
/// so the ordinary lookup can continue through the prototype chain. The same
/// miss covers an optional layout key absent on this object (`key_view`), so
/// an own-slot entry primed on one object of a layout that can have holes
/// never answers for another whose slot is a hole.
#[inline(always)]
unsafe fn read_slot_by_tag(obj: *const ObjectHeader, addr: usize, slot: u32) -> Option<f64> {
    use crate::proxy::IC_SLOT_OVERFLOW_BIT;
    if slot & IC_SLOT_OVERFLOW_BIT != 0 {
        return crate::object::overflow_get(addr, (slot & !IC_SLOT_OVERFLOW_BIT) as usize)
            .filter(|&bits| bits != crate::value::TAG_HOLE)
            .map(f64::from_bits);
    }
    let fields_ptr =
        (obj as *const u8).add(std::mem::size_of::<ObjectHeader>()) as *const crate::JSValue;
    let val = *fields_ptr.add(slot as usize);
    // Same null-POINTER_TAG guard as `js_object_get_field`'s inline half: the
    // pattern is never a legitimate stored value.
    if val.bits() == 0x7FFD_0000_0000_0000 {
        return Some(f64::from_bits(crate::value::TAG_UNDEFINED));
    }
    if val.bits() == crate::value::TAG_HOLE {
        return None;
    }
    Some(f64::from_bits(val.bits()))
}

#[cfg(test)]
#[path = "read_stub_tests.rs"]
mod tests;

#[cfg(test)]
mod bucket_mix_tests {
    use super::{bucket_of, READ_STUB_BUCKETS};

    /// Consecutive layout rows with one-byte keys that differ in the same low
    /// bits must not share buckets by construction (`token ^ key` did: every
    /// pair below collided).
    #[test]
    fn row_and_key_low_bits_do_not_cancel() {
        let mut pairs = 0;
        let mut same = 0;
        for row in 0x8000_0080u64..0x8000_00A0 {
            for k in 0x61u64..0x67 {
                for d in 1u64..8 {
                    pairs += 1;
                    let bits = READ_STUB_BUCKETS.trailing_zeros();
                    same += usize::from(bucket_of(row, k, bits) == bucket_of(row ^ d, k ^ d, bits));
                }
            }
        }
        assert_eq!(pairs, 1344);
        assert!(
            same <= 8,
            "{same} of {pairs} cancelling pairs share a bucket"
        );
    }
}
