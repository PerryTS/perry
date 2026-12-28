//! A shape's own key-add steps (object model §3.7): record S holds its
//! outgoing edges S --key--> T, and the store probe's named add follows them.
//!
//! An edge is structure of S, not a cache: it is written where S's successor
//! is published by its call-free mint (`transition_cache_insert`, owned
//! targets only), it lives and dies with S's extension, and it holds no heap
//! pointer: the atom's stored hash selects it and T's own key list proves the
//! key. A retired T is absent from the slab (retired rows are never reissued),
//! so its edge is ignored and overwritten at the next publication on S.
//!
//! What the step does not re-derive, each with the reason it is decided
//! already: the receiver's record is `r`, the probe's own (`own_set` /
//! `set_plan`: an ordinary record, no frozen receiver, no prototype role);
//! nothing allocates between the probe and the stamp (GC leaf), so the
//! predecessor is still the receiver's layout; an ordinary record carries no
//! numeric proof (only an `OrdinaryNumericProof` record does), so there is no
//! proof to retire; the add verdict refused a marked prototype and a sealed
//! intrinsic (`IS_PROTOTYPE` / `SEALED_INTRINSIC` meta), so there is no
//! prototype-validity report and no sealed-write note; the shadow-name mask is
//! the program's constant descriptor, so its answer for the key is computed
//! once, when the edge is written.

use super::{ShapeRecord, ShapeSlab};
use crate::codegen_abi::LayoutWord;
use crate::object::shapes::ShapeObjectKind;
use crate::object::{ObjectHeader, field_rep, shadow};

/// Edge flag: the shadow-name mask rejects the key for a receiver whose class
/// may declare no member (`any_member` false).
const SHADOW_CLEAR_CLASS: u32 = 1;
/// Edge flag: the same for a receiver that admits any member name.
const SHADOW_CLEAR_ANY: u32 = 2;

/// One key-add step: the low half of the atom's stored hash, the target's
/// layout word (0 = an empty slot) and the `SHADOW_CLEAR_*` flags.
#[derive(Clone, Copy, Debug, Default)]
struct Edge {
    hash: u32,
    target: u32,
    flags: u32,
}

/// The key-add edges of one record: an open-addressed table (power-of-two
/// length, load at most one half), keyed by the atom's hash. `owner` is the
/// layout word of the record the edges leave from: an extension that moves to
/// another record (a rekey keeps the box) does not carry them.
#[derive(Debug, Default)]
pub(in crate::object) struct KeyAddEdges {
    slots: Box<[Edge]>,
    owner: u32,
    len: u32,
}

impl KeyAddEdges {
    #[inline(always)]
    fn find(&self, owner: u32, hash: u32) -> Option<Edge> {
        let n = self.slots.len();
        if n == 0 || self.owner != owner {
            return None;
        }
        let mask = n - 1;
        let mut i = hash as usize & mask;
        loop {
            // SAFETY: `i` is masked to the table's power-of-two length.
            let e = unsafe { *self.slots.get_unchecked(i) };
            if e.target == 0 {
                return None;
            }
            if e.hash == hash {
                return Some(e);
            }
            i = (i + 1) & mask;
        }
    }

    fn place(&mut self, e: Edge) {
        let mask = self.slots.len() - 1;
        let mut i = e.hash as usize & mask;
        loop {
            let slot = &mut self.slots[i];
            if slot.target == 0 || slot.hash == e.hash {
                if slot.target == 0 {
                    self.len += 1;
                }
                *slot = e;
                return;
            }
            i = (i + 1) & mask;
        }
    }

    /// Write `e` (two atoms with one hash: the later edge wins; the step
    /// proves the key by the target's list either way).
    fn insert(&mut self, owner: u32, e: Edge) {
        if self.owner != owner {
            *self = Self {
                owner,
                ..Self::default()
            };
        }
        if (self.len as usize + 1) * 2 > self.slots.len() {
            // Grow, dropping the edges whose target has retired.
            let live: Vec<Edge> = self
                .slots
                .iter()
                .copied()
                .filter(|x| {
                    x.target != 0
                        && ShapeSlab::agent_record_for_word_present(LayoutWord(x.target)).is_some()
                })
                .collect();
            let cap = ((live.len() + 1) * 2).next_power_of_two().max(4);
            self.slots = vec![Edge::default(); cap].into_boxed_slice();
            self.len = 0;
            for x in live {
                self.place(x);
            }
        }
        self.place(e);
    }

    /// Native bytes owned by the edges (the heap census).
    pub(in crate::object) fn bytes(&self) -> usize {
        std::mem::size_of_val(self.slots.as_ref())
    }

    #[cfg(test)]
    pub(in crate::object) fn len(&self) -> usize {
        self.len as usize
    }
}

/// Publish the edge `prev --key--> target` on `prev`'s record, from the
/// call-free mint's publication of an owned target. Only an ordinary record
/// whose target appends exactly this atom gets one.
///
/// # Safety
/// `key` is null or a live string.
pub(crate) unsafe fn publish(
    prev: LayoutWord,
    key: *const crate::StringHeader,
    target: LayoutWord,
) {
    if key.is_null() || !crate::string::is_property_atom(key) {
        return;
    }
    let Some(s) = ShapeSlab::agent_record_for_word_present(prev) else {
        return;
    };
    if !(*s).kind_is(ShapeObjectKind::Ordinary) {
        return;
    }
    let hash = crate::string::property_atom_hash(key) as u32;
    let owner = (*s).layout_word.0;
    // Republished (the mint path writes the cache at every such add): the
    // edge stands.
    if (*s)
        .key_add_edges()
        .and_then(|edges| edges.find(owner, hash))
        .is_some_and(|e| e.target == target.0)
    {
        return;
    }
    let Some(t) = ShapeSlab::agent_record_for_word_present(target) else {
        return;
    };
    let slot = (*s).logical_key_count;
    if !target_appends(t, slot, crate::value::STRING_TAG | key as u64) {
        return;
    }
    // The target has the slots of `s`, and one more when the new slot is past
    // them (`step` compares the count with the object it adds to).
    debug_assert!(
        (*t).live_inline_slot_count <= (*s).live_inline_slot_count.max(slot + 1),
        "a key add adds at most its own slot"
    );
    let bytes =
        std::slice::from_raw_parts(crate::string::string_data(key), (*key).byte_len as usize);
    let flags = if shadow::key_add_mask_rejects(bytes, false) {
        SHADOW_CLEAR_CLASS
    } else {
        0
    } | if shadow::key_add_mask_rejects(bytes, true) {
        SHADOW_CLEAR_ANY
    } else {
        0
    };
    (*s).key_add_edges_mut().insert(
        owner,
        Edge {
            hash,
            target: target.0,
            flags,
        },
    );
}

/// Does record `t` append `key_bits` at list position `slot`, as the one key
/// past a predecessor of `slot` keys?
#[inline(always)]
unsafe fn target_appends(t: *const ShapeRecord, slot: u32, key_bits: u64) -> bool {
    (*t).logical_key_count == slot.wrapping_add(1)
        && (*t).keys != 0
        && *(crate::array::array_elements_ptr((*t).keys as usize as *const _) as *const u64)
            .add(slot as usize)
            == key_bits
}

/// The store probe's named add by `r`'s own edge: `obj` (record `r`, which
/// proves the atom `key_bits` absent from a complete own list, no overflow)
/// takes the key as a new own data property at the inline slot its edge's
/// target names, after the add verdict admitted the add. One stamp and one
/// barriered store; `false`, having changed nothing, when `r` has no live
/// edge for the key, the slot is not inline, or the target's lane does not
/// take the value (the caller's add path decides).
///
/// GC leaf: no allocation on the heap, no collection, no user code.
///
/// # Safety
/// As for `layout_probe::probe_add`: `r` is the record of `obj`'s layout,
/// `hash` the atom's stored hash, and nothing since the probe allocated.
/// Out of line: the probe's add frame stays the one its verdicts need.
#[inline(never)]
pub(crate) unsafe fn step(
    obj: *mut ObjectHeader,
    r: *const ShapeRecord,
    key_bits: u64,
    hash: u64,
    bits: u64,
) -> bool {
    let Some(edges) = (*r).key_add_edges() else {
        return false;
    };
    let Some(e) = edges.find((*r).layout_word.0, hash as u32) else {
        return false;
    };
    let Some(t) = ShapeSlab::agent_record_for_word_present(LayoutWord(e.target)) else {
        return false;
    };
    let slot = (*r).logical_key_count;
    if !target_appends(t, slot, key_bits)
        || slot >= (*t).live_inline_slot_count
        || (*t).live_inline_slot_count > crate::object::object_inline_capacity(obj)
    {
        return false;
    }
    let Some(slot_bits) = lane_bits((*t).rep, slot, bits) else {
        return false;
    };
    stamp(obj, LayoutWord(e.target), e.flags, key_bits, t);
    let fields = (obj as *const u8).add(std::mem::size_of::<ObjectHeader>()) as *const u64;
    let _ = crate::gc::runtime_store_jsvalue_slot_layout_deferred(
        obj as usize,
        fields.add(slot as usize) as usize,
        slot as usize,
        slot_bits,
    );
    true
}

/// The word target lane `slot` of `rep` stores for `bits`, or `None` when the
/// lane does not take it (a deprecated rep, a `Special` lane, a non-double
/// into an `F64` lane): the op's own type dispatch.
#[inline(always)]
fn lane_bits(rep: u64, slot: u32, bits: u64) -> Option<u64> {
    if rep == field_rep::REP_ANY {
        return Some(bits);
    }
    if field_rep::has_deprecated(rep) {
        return None;
    }
    match field_rep::slot_rep(rep, slot) {
        field_rep::REP_ANY => Some(bits),
        field_rep::REP_F64 => field_rep::f64_slot_bits(bits),
        _ => None,
    }
}

/// The key add's stamp of `target` on `obj` (the funnel's `KeyAdd`
/// publication, less what the module doc proves decided).
#[inline(always)]
unsafe fn stamp(
    obj: *mut ObjectHeader,
    target: LayoutWord,
    flags: u32,
    key_bits: u64,
    t: *const ShapeRecord,
) {
    let previous = (*obj).parent_class_id;
    crate::object::layout_desc::debug_assert_word_admits(obj, previous, target);
    let any_member = (*obj).class_id == 0
        || (*obj).class_id >= crate::object::class_registry::SYNTHETIC_CLASS_ID_BASE;
    let clear = if any_member {
        SHADOW_CLEAR_ANY
    } else {
        SHADOW_CLEAR_CLASS
    };
    (*obj).parent_class_id = if flags & clear != 0 {
        crate::object::layout_desc::carry_shadow(previous, target)
    } else {
        shadow::publish_key_add_word(
            obj,
            previous,
            target,
            (key_bits & crate::value::POINTER_MASK) as *const crate::StringHeader,
        )
    }
    .0;
    // As the funnel's stamp.
    crate::object::shapes::log_stamped_shape_keys(target.0);
    if !crate::arena::pointer_in_nursery(obj as usize) {
        note_old_carrier(target, (*t).keys);
        // As the funnel: a program image cell on this record is remembered.
        crate::gc::image_cells::note_program_cell_restamped(obj as usize);
    }
    crate::object::shapes::store_kind::check_store_facts(obj);
}

/// The header store made an old-generation `obj` a carrier of `target`.
#[cold]
#[inline(never)]
pub(in crate::object) unsafe fn note_old_carrier(target: LayoutWord, keys: u64) {
    use crate::object::shapes;
    shapes::note_old_generation_carrier(shapes::shape_record_of_receiver(target.0));
    shapes::note_shape_carrier_candidate(keys);
}

#[cfg(test)]
#[path = "key_add_edge_tests.rs"]
mod tests;
