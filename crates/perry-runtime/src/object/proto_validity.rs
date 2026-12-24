//! Prototype identity: which objects are prototypes, and their serials.
//!
//! An object becomes a marked prototype when something inherits from it; the
//! mark gives it a stable serial that receiver ShapeIds name as their
//! [[Prototype]] identity. Marks are identity, not validity: no global word
//! records or invalidates anything about prototype contents (object model
//! step 3 deleted `PERRY_PROTO_VALIDITY`; key adds walk unknown chains,
//! method calls bind compile-time prototype constants).

use std::sync::atomic::{AtomicBool, Ordering};

per_test_global! {
    // #10944: a test asserts this counter's value, and libtest runs tests
    // in one process — any sibling touching the same path made the
    // assertion fail by one. `per_test_global!` gives each test thread its
    // own instance in a TEST build and expands to the plain `static`,
    // byte for byte, outside one.
    /// Has any object ever been marked as a prototype? Until it has,
    /// [`note_object_shape_stamped`] cannot possibly need to bump, so it does not
    /// read the object's `GcHeader` at all.
    static ANY_PROTOTYPE_MARKED: AtomicBool = AtomicBool::new(false);
}

/// Whether anything has been marked. Exposed for the shape hook's gate and
/// for tests.
#[inline]
pub(crate) fn any_prototype_marked() -> bool {
    ANY_PROTOTYPE_MARKED.load(Ordering::Relaxed)
}

/// Mark `obj` as an object somebody inherits from, so a later structural
/// mutation of it invalidates cached inherited reads.
///
/// Set-only, and monotone for an allocation: a prototype that stops being one
/// keeps the mark and costs one extra counter bump per structural mutation,
/// which is conservative in the safe direction. A FRESH allocation's
/// `_reserved` is zero, so an address recycled by the collector does not
/// inherit the mark of whatever lived there before.
///
/// The latch is stored BEFORE the bit, so any thread that can observe the bit
/// can already observe the latch, and a mutation that reads the latch as
/// `false` is one that happened before this object could be in any cache
/// entry — where the chain walk itself, not the counter, is what sees it.
///
/// # Safety
/// `obj` must be a live heap address whose `GcHeader` precedes it; callers
/// have already read that header to classify the object.
///
/// Returns the prototype's stable serial (#10868 lever iv), assigning one on
/// first mark. It is read from the meta pointer `ensure_meta_for_mark` returns
/// AFTER its allocation, so a caller can carry it as a plain `u64` without
/// re-reading through a pointer the allocation may have moved.
#[inline]
pub(crate) unsafe fn mark_object_as_prototype(obj: usize) -> Option<u64> {
    // SNAP census: the whole prototype mark (the record, its flag, the
    // serial, the private lineage, never-move) is representation (design
    // §2.10.11); the image re-applies it lazily on first use.
    #[cfg(perry_gc_instruments)]
    let _census = crate::snap_census::representation();
    if let Some(meta) = ensure_meta_for_mark(obj, crate::object::OBJECT_META_FLAG_IS_PROTOTYPE) {
        ANY_PROTOTYPE_MARKED.store(true, Ordering::Relaxed);
        // GC_STORE_AUDIT(POINTER_FREE): scalar classification bit in the meta
        // record's flags word, never a heap reference.
        (*meta).flags |= crate::object::OBJECT_META_FLAG_IS_PROTOTYPE;
        // GC_STORE_AUDIT(POINTER_FREE): a scalar serial, never a reference.
        if (*meta).proto_serial == 0 {
            (*meta).proto_serial = PROTOTYPE_SERIAL_NEXT.fetch_add(1, Ordering::Relaxed);
        }
        let serial = (*meta).proto_serial;
        #[cfg(feature = "shape-mint-diag")]
        crate::object::shape_mint_census::note_event("object marked prototype");
        return Some(serial);
    }
    None
}

/// Mark `obj`, a newborn on a builtin prototype's declared layout
/// (`layout_desc::alloc_layout_prototype`), as a prototype. Every object born
/// on such a layout is one, so "is a prototype" is already a fact of the
/// layout: no private lineage is minted, and the object stays on its
/// declared layout id.
///
/// # Safety
/// `obj` is a live, unpublished `GC_TYPE_OBJECT` newborn, old and never
/// moving; collection is suppressed by the caller.
///
/// The birth is the 0 -> 1 transition, so the caller establishes the chain
/// node (`chain_glue::establish`): at once for a layout whose population
/// defines its members, after the last fill for one filled slot by slot
/// (R-DECL-FILL). False when no meta record could be made.
pub(crate) unsafe fn mark_born_prototype(obj: *mut crate::object::ObjectHeader) -> bool {
    let meta = crate::object::object_meta_ensure(
        crate::meta_obj_runtime_born!(obj),
        crate::object::MetaReason::BecomesPrototype,
    );
    if meta.is_null() {
        return false;
    }
    ANY_PROTOTYPE_MARKED.store(true, Ordering::Relaxed);
    crate::gc::never_move::request_never_move(obj as usize);
    // GC_STORE_AUDIT(POINTER_FREE): scalar classification bit.
    (*meta).flags |= crate::object::OBJECT_META_FLAG_IS_PROTOTYPE;
    keep_prototype_in_record(obj, meta);
    true
}

/// Serials below this are reserved for INTRINSIC prototypes, assigned at
/// creation (`assign_intrinsic_prototype_serial`) so a receiver kind's base
/// shape can name its prototype before that object exists
/// (`closure::shape::INTRINSIC_SERIAL_*`).
pub(crate) use perry_abi::intrinsic_serials::FIRST_DYNAMIC_PROTOTYPE_SERIAL;

/// Next prototype serial. 0 means "none assigned"; `1..64` are intrinsic; a
/// `u64` counter cannot be exhausted by any real program.
static PROTOTYPE_SERIAL_NEXT: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(FIRST_DYNAMIC_PROTOTYPE_SERIAL);

/// Image run: the next prototype serial now.
#[cfg(any(
    test,
    all(target_os = "linux", target_arch = "x86_64", target_env = "gnu")
))]
pub(crate) fn snap_image_prototype_serial_next() -> u64 {
    PROTOTYPE_SERIAL_NEXT.load(Ordering::Relaxed)
}

/// Reserve the image's serial interval before any dynamic prototype can be
/// born. The existing allocator remains the one authority for later serials.
pub(crate) fn reserve_image_prototype_serials(end: u64) {
    if end > FIRST_DYNAMIC_PROTOTYPE_SERIAL {
        PROTOTYPE_SERIAL_NEXT.fetch_max(end, Ordering::Relaxed);
    }
    // Image prototypes already carry their mark in metadata. Mutations must
    // enter the same notification path as heap-born marked prototypes.
    ANY_PROTOTYPE_MARKED.store(true, Ordering::Relaxed);
}

/// Give a shared evaluation holder an identity without declaring it a
/// prototype or invalidating prototype-chain caches. The existing identity
/// word directory uses this same serial namespace.
pub(crate) unsafe fn ensure_object_identity_serial(obj: *mut crate::object::ObjectHeader) -> u64 {
    // A1_UNPROVEN: ensure_object_identity_serial(obj) parameter, no type test (kind-A/B question for S0b-S0e).
    let meta = crate::object::object_meta_ensure(
        crate::meta_obj_runtime_born!(obj),
        crate::object::MetaReason::BecomesPrototype,
    );
    // GC_STORE_AUDIT(POINTER_FREE): a scalar identity, never a heap reference.
    if (*meta).proto_serial == 0 {
        (*meta).proto_serial = PROTOTYPE_SERIAL_NEXT.fetch_add(1, Ordering::Relaxed);
    }
    (*meta).proto_serial
}

/// Mark the freshly created intrinsic prototype `obj` and give it the
/// reserved `serial` (below [`FIRST_DYNAMIC_PROTOTYPE_SERIAL`]). Every shape
/// minted for a receiver inheriting from it — a base Function shape minted
/// before `obj` existed, or an ordinary object whose `meta.prototype` is
/// `obj` — then names the same `proto_id`.
///
/// # Safety
/// `obj` is a live `ObjectHeader` with no serial assigned yet.
pub(crate) unsafe fn assign_intrinsic_prototype_serial(obj: usize, serial: u64) {
    debug_assert!(serial != 0 && serial < FIRST_DYNAMIC_PROTOTYPE_SERIAL);
    if let Some(meta) = ensure_meta_for_mark(obj, crate::object::OBJECT_META_FLAG_IS_PROTOTYPE) {
        ANY_PROTOTYPE_MARKED.store(true, Ordering::Relaxed);
        // GC_STORE_AUDIT(POINTER_FREE): scalar classification bit.
        (*meta).flags |= crate::object::OBJECT_META_FLAG_IS_PROTOTYPE;
        debug_assert!(
            (*meta).proto_serial == 0 || (*meta).proto_serial == serial,
            "intrinsic prototype already carried serial {}",
            (*meta).proto_serial
        );
        // GC_STORE_AUDIT(POINTER_FREE): a scalar serial, never a reference.
        (*meta).proto_serial = serial;
    }
}

/// A fresh prototype serial from the dynamic counter. Object model step 1:
/// a family prototype's serial (`layout_desc::PerryProtoFamily`) is drawn
/// here once, at layout registration, before any user code runs.
pub(crate) fn next_prototype_serial() -> u64 {
    PROTOTYPE_SERIAL_NEXT.fetch_add(1, Ordering::Relaxed)
}

/// Mark `obj`, born as the singleton prototype of a compile-time family, as
/// a prototype carrying that family's `serial`: exactly
/// [`mark_object_as_prototype`], with the family's serial in place of a
/// counter draw. An object already carrying a serial keeps it. Returns the
/// object's serial.
///
/// # Safety
/// As [`mark_object_as_prototype`]: allocates, and may move the owner.
pub(crate) unsafe fn mark_object_as_prototype_with_serial(obj: usize, serial: u64) -> Option<u64> {
    debug_assert!(serial >= FIRST_DYNAMIC_PROTOTYPE_SERIAL);
    // SNAP census: the whole prototype mark (the record, its flag, the
    // serial, the private lineage, never-move) is representation (design
    // §2.10.11); the image re-applies it lazily on first use.
    #[cfg(perry_gc_instruments)]
    let _census = crate::snap_census::representation();
    let meta = ensure_meta_for_mark(obj, crate::object::OBJECT_META_FLAG_IS_PROTOTYPE)?;
    ANY_PROTOTYPE_MARKED.store(true, Ordering::Relaxed);
    // GC_STORE_AUDIT(POINTER_FREE): scalar classification bit.
    (*meta).flags |= crate::object::OBJECT_META_FLAG_IS_PROTOTYPE;
    if (*meta).proto_serial == 0 {
        // GC_STORE_AUDIT(POINTER_FREE): a scalar serial, never a reference.
        (*meta).proto_serial = serial;
    }
    Some((*meta).proto_serial)
}

/// The serial a `[[Prototype]]` of NULL stands for. Distinct from every
/// assigned serial, and from 0 ("none").
pub(crate) const NULL_PROTOTYPE_SERIAL: u64 = u64::MAX;

/// Mark a receiver a shape-keyed read cache must refuse whatever its ShapeId
/// says: `process.env` or an `arguments` object, whose reads are answered by
/// something other than the object's shape. Called from the single writer of
/// each of those two facts (the `process.env` registry insert, the
/// `ObjectMeta::arguments` store), in the same breath as it records them, so
/// "is one" and "carries the flag" are one statement, not two that can drift.
///
/// # Safety
/// As [`mark_object_as_prototype`]: allocates, and may move the owner.
pub(crate) unsafe fn mark_exotic_read_receiver(obj: usize) {
    mark_exotic_read_receiver_then(obj, |object| {
        crate::object::shapes::restamp_object_proto_id(object);
    });
}

/// [`mark_exotic_read_receiver`] with `restamp` moving the marked receiver to
/// its `PROTO_ID_PER_OBJECT` shape: a birth site that recorded the shape the
/// transition reaches stamps it directly.
///
/// # Safety
/// As [`mark_exotic_read_receiver`]; `restamp` must leave the receiver in the
/// shape `shapes::restamp_object_proto_id` would.
pub(crate) unsafe fn mark_exotic_read_receiver_then(
    obj: usize,
    restamp: impl FnOnce(*mut crate::object::ObjectHeader),
) {
    if obj == 0 || !crate::value::addr_class::is_plausible_heap_addr(obj) {
        return;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let handle = scope.root_raw_mut_ptr(obj as *mut crate::object::ObjectHeader);
    let (meta, object) = handle.across_mut::<crate::object::ObjectHeader, _>(|| {
        ensure_meta_for_mark(obj, crate::object::OBJECT_META_FLAG_EXOTIC_READ_RECEIVER)
    });
    if let Some(meta) = meta {
        // The receiver is leaving every shape that can name its prototype
        // (`PROTO_ID_PER_OBJECT`): its meta record becomes the authority, so
        // copy the shape's word there first.
        if (*meta).prototype == 0 {
            let word = crate::object::shapes::shape_prototype_word(
                crate::object::shapes::object_shape_stamp(object),
            );
            if word != 0 {
                crate::gc::satb_pre_store(std::ptr::addr_of!((*meta).prototype) as *const u64);
                (*meta).prototype = word;
                // GC_STORE_AUDIT(BARRIERED): meta-record prototype slot store
                // (parent = the meta record), as in the prototype funnel.
                crate::gc::runtime_write_barrier_slot(
                    meta as usize,
                    &(*meta).prototype as *const u64 as usize,
                    word,
                );
            }
        }
        // GC_STORE_AUDIT(POINTER_FREE): scalar classification bit.
        (*meta).flags |= crate::object::OBJECT_META_FLAG_EXOTIC_READ_RECEIVER;
        // The flag makes the receiver's [[Prototype]] identity its own
        // (`shapes::object_proto_id`), and the identity is part of the shape:
        // move it to a shape that says so. That makes "its reads are not
        // answered by its shape" a SHAPE fact for a memo keyed on the
        // receiver's ShapeId alone (`method_site::read_holder`).
        let _ = handle.across_mut::<crate::object::ObjectHeader, _>(|| restamp(object));
    }
}

/// Does this object carry [`mark_exotic_read_receiver`]'s flag? For the
/// `debug_assert`s that keep the flag and the two facts it summarizes from
/// drifting apart; a read cache that has already loaded `meta` tests the bit directly.
///
/// # Safety
/// `obj` is a live heap address, or 0.
#[inline]
pub(crate) unsafe fn object_is_exotic_read_receiver(obj: usize) -> bool {
    if let Some(header) = crate::value::addr_class::try_read_gc_header(obj) {
        if crate::object_has_meta_word!(header.obj_type)
            && header._reserved & crate::gc::OBJ_FLAG_ARGUMENTS != 0
        {
            return true;
        }
    }
    meta_flag_is_set(obj, crate::object::OBJECT_META_FLAG_EXOTIC_READ_RECEIVER)
}

/// Get (allocating if needed) the meta record that carries this module's two
/// classification flags.
///
/// These dynamically installed flags live in `ObjectMeta::flags`. Arguments
/// instead have an allocation-owned brand in the OBJECT namespace of the GC
/// header; the complete, kind-specific map is on
/// `gc::OBJ_FLAG_RESERVED_BIT_MAP_SEE_DOC`. Array and closure layout bits must
/// never be interpreted as these object facts.
///
/// A receiver that does not yet carry `flag` first moves onto a PRIVATE shape
/// lineage (`transition_object_shape_semantics`: a counter-unique semantic
/// generation, which every later append, delete and descriptor transition
/// inherits). "This object is a prototype" and "this object's reads are not
/// answered by its shape" are thereby facts of its SHAPE: no ShapeId a marked
/// object carries is ever carried by an unmarked one, so a shape-keyed site
/// memo primed on an unmarked receiver can never match a marked one, and one
/// that refuses to prime on a marked receiver never learns a marked shape.
/// The transition runs BEFORE the flag is set, so the stamp funnel does not
/// count it as a structural change of a marked prototype: nothing recorded a
/// verdict through this object yet, so no validity word needs to move.
///
/// # Safety
/// `obj` is a live heap address, or 0. This ALLOCATES and may move the owner,
/// so callers must not be holding bare pointers across it.
unsafe fn ensure_meta_for_mark(obj: usize, flag: u64) -> Option<*mut crate::object::ObjectMeta> {
    if obj == 0 || !crate::value::addr_class::is_plausible_heap_addr(obj) {
        return None;
    }
    let header = crate::value::addr_class::try_read_gc_header(obj)?;
    if crate::object_lacks_meta_word!(header.obj_type) {
        return None;
    }
    let object = obj as *mut crate::object::ObjectHeader;
    // Marking is idempotent. The existing owner record already carries a
    // completed mark, so no allocation or semantic transition remains. Do
    // not reopen handles and enter object_meta_ensure for that same record.
    let meta = crate::meta_read!(crate::meta_obj_from_type!(
        object as *mut _,
        header.obj_type
    ));
    if !meta.is_null() && (*meta).flags & flag != 0 {
        return Some(meta);
    }
    // SNAP census: the mark (an empty record, its flag, the private shape
    // lineage) classifies an object the program already holds; no program
    // operation observes it (design §2.10.11).
    #[cfg(perry_gc_instruments)]
    let _census = crate::snap_census::representation();
    let scope = crate::gc::RuntimeHandleScope::new();
    let handle = scope.root_raw_mut_ptr(object);
    let (meta, object) = handle
        // A1_UNPROVEN: object parameter, no type test (kind-A/B question for S0b-S0e).
        .across_mut::<crate::object::ObjectHeader, _>(|| {
            crate::object::object_meta_ensure(
                crate::meta_obj_runtime_born!(object),
                crate::object::MetaReason::BecomesPrototype,
            )
        });
    if meta.is_null() {
        return None;
    }
    if (*meta).flags & flag == 0 && flag != crate::object::OBJECT_META_FLAG_EXOTIC_READ_RECEIVER {
        if flag == crate::object::OBJECT_META_FLAG_IS_PROTOTYPE {
            // I1 (`gc::never_move`): a prototype is what site memos name, so
            // it is promoted at its next survival and never moves once old.
            // Requested once, at the first mark (the bit is set-only and
            // travels with the object if the transition below moves it).
            crate::gc::never_move::request_never_move(object as usize);
        }
        // An exotic read receiver needs no private lineage: its caller
        // restamps the [[Prototype]] identity to `PROTO_ID_PER_OBJECT`, a
        // value no ordinary receiver's shape carries, so every shape a marked
        // object can carry is already disjoint from every unmarked one. A
        // counter-unique generation per arguments object minted one shape
        // family per call (#10509).
        //
        // The transition may allocate a descriptor, and so move the owner;
        // the meta record is reached through the owner again afterwards.
        // A prototype mark changes no slot and no descriptor, so the new
        // shape keeps the ConstFn lanes the object still satisfies.
        //
        // A runtime intrinsic prototype holder born on the born-prototype
        // lineage (`shapes::stamp_born_prototype_root`) already carries a
        // shape no ordinary object carries, and nothing has seen it yet: the
        // private lineage the transition would mint is the one it has.
        // An inherited read walks layouts: a prototype keeps its index keys
        // in its layout, so a plain elements store moves there first.
        let (_, object) = handle.across_mut::<crate::object::ObjectHeader, _>(|| {
            if flag == crate::object::OBJECT_META_FLAG_IS_PROTOTYPE {
                crate::array::plain_elements::leave(object);
            }
        });
        let born = flag == crate::object::OBJECT_META_FLAG_IS_PROTOTYPE
            && crate::object::shapes::object_on_born_prototype_lineage(object);
        let before = crate::layout_slot::verifying()
            .then(|| crate::object::shapes::object_shape_stamp(object));
        let (_, object) = handle.across_mut::<crate::object::ObjectHeader, _>(|| {
            if born {
                crate::object::shapes::object_shape_stamp(object)
            } else if flag == crate::object::OBJECT_META_FLAG_IS_PROTOTYPE {
                crate::object::shapes::transition_object_shape_semantics_keeping_constfn(object)
            } else {
                crate::object::shapes::transition_object_shape_semantics(object)
            }
        });
        if let Some(before) = before {
            crate::object::shapes::note_mark_step(
                before,
                crate::object::shapes::object_shape_stamp(object),
            );
        }
        let meta = crate::meta_read!(crate::meta_obj_from_type!(
            object as *mut _,
            header.obj_type
        ));
        if meta.is_null() {
            return None;
        }
        if flag == crate::object::OBJECT_META_FLAG_IS_PROTOTYPE {
            keep_prototype_in_record(object, meta);
            // The 0 -> 1 transition gives the prototype its chain node, here,
            // where every marking writer passes (the caller's flag store
            // follows; no mutation hook runs in between). A repeat mark
            // (`new F` re-marks F.prototype) returns above and runs no chain
            // code.
            crate::object::layout_probe::chain_glue::establish(object as usize);
        }
        return Some(meta);
    }
    Some(meta)
}

/// A prototype is read on every inherited walk through it, so it keeps its
/// own [[Prototype]] bits in its meta record, the cheaper read
/// (`shapes::object_prototype_word`). The prototype funnel writes both while
/// a record exists; an object linked before it had one (a class declaration
/// prototype, linked to its parent's when it is created) starts its record
/// from the shape's word when it becomes a prototype. Only a linked
/// identity has a word.
///
/// # Safety
/// `object` is a live `ObjectHeader` and `meta` its record.
unsafe fn keep_prototype_in_record(
    object: *mut crate::object::ObjectHeader,
    meta: *mut crate::object::ObjectMeta,
) {
    if (*meta).prototype != 0
        || !crate::object::shapes::shape_word_may_be_linked((*object).shape_word())
    {
        return;
    }
    let word = crate::object::shapes::object_prototype_word(object);
    // A null identity answers from the shape word inline: there is no word
    // to keep. A property holder's record slot is its owner's [[Prototype]]
    // (`prototype_chain::object_static_prototype`), never the bag's own null.
    if word != 0 && word != crate::value::TAG_NULL {
        crate::gc::satb_pre_store(std::ptr::addr_of!((*meta).prototype) as *const u64);
        (*meta).prototype = word;
        // GC_STORE_AUDIT(BARRIERED): meta-record prototype slot store (parent
        // = the meta record), as in the prototype funnel.
        crate::gc::runtime_write_barrier_slot(
            meta as usize,
            &(*meta).prototype as *const u64 as usize,
            word,
        );
    }
}

/// # Safety
/// `obj` is a live heap address, or 0.
#[inline]
unsafe fn meta_flag_is_set(obj: usize, flag: u64) -> bool {
    if obj == 0 || !crate::value::addr_class::is_plausible_heap_addr(obj) {
        return false;
    }
    match crate::value::addr_class::try_read_gc_header(obj) {
        Some(header) if crate::object_has_meta_word!(header.obj_type) => {
            let meta = crate::meta_read!(crate::meta_obj_from_type!(
                obj as *const crate::object::ObjectHeader as *mut _,
                header.obj_type,
            ));
            !meta.is_null() && (*meta).flags & flag != 0
        }
        _ => false,
    }
}

/// Is `obj` marked? Only meaningful for a `GC_TYPE_OBJECT`.
///
/// # Safety
/// As [`mark_object_as_prototype`].
#[inline]
pub(crate) unsafe fn object_is_marked_prototype(obj: usize) -> bool {
    meta_flag_is_set(obj, crate::object::OBJECT_META_FLAG_IS_PROTOTYPE)
}

/// The hook in the structural-mutation publication funnel
/// (`shapes::stamp_object_shape_id_with_carrier_note`): a shape word that
/// CHANGED on a MARKED object invalidates every cached chain-store verdict.
///
/// `previous == published` is the re-publication of an unchanged descriptor —
/// the read-side `lookup_ways` restamp, and a birth stamp that agrees with the
/// allocator — and changes nothing a cached entry claims.
///
/// # Safety
/// `obj` is the receiver the funnel has just stamped, so its `GcHeader`
/// precedes it.
#[inline]
pub(crate) unsafe fn note_object_shape_stamped(obj: usize, previous: u32, published: u32) {
    if previous == published || !any_prototype_marked() {
        return;
    }
    if object_is_marked_prototype(obj) {
        note_marked_object_shape_stamped(obj);
    }
}

/// [`note_object_shape_stamped`]'s first half, run BEFORE the stamp
/// (`shapes::stamp_object_shape_id_with_carrier_note_impl`): is `obj` a
/// marked prototype whose word is about to change? A sealed builtin prototype
/// is always marked, so its structural mutations (key add, delete, descriptor
/// and attribute changes, `[[Prototype]]` relinks) all reach this report
/// while its layout is still in place, which is where DEC 250 refuses an
/// image write (`builtin_proto::note_write`). `added_key` is the key a
/// key-add stamp appends. The caller publishes the second half after the
/// stamp when this returns true.
///
/// # Safety
/// `obj` is the receiver the funnel is about to stamp, so its `GcHeader`
/// precedes it.
#[inline(always)]
pub(crate) unsafe fn note_object_shape_stamping(
    obj: usize,
    previous: u32,
    published: u32,
    added_key: Option<*const crate::StringHeader>,
) -> bool {
    if previous == published || !any_prototype_marked() {
        return false;
    }
    if !object_is_marked_prototype(obj) {
        return false;
    }
    note_marked_object_shape_stamping(obj, published, added_key);
    true
}

// The marked-object report stays outside the inlined admission guards.
#[cold]
#[inline(never)]
unsafe fn note_marked_object_shape_stamping(
    obj: usize,
    published: u32,
    added_key: Option<*const crate::StringHeader>,
) {
    use crate::object::builtin_proto::{Key, Mutation};
    crate::object::builtin_proto::note_write(
        obj as *const crate::object::ObjectHeader,
        match added_key {
            Some(key) => Mutation::Add(Key::Str(key)),
            None => Mutation::Stamp(published),
        },
        "shape stamp",
    );
}

/// [`note_object_shape_stamped`]'s second half for a marked prototype, run
/// AFTER the stamp: the interpreter hook and the shadow bit (which must
/// follow the stamp: the publication carries it from the previous word).
///
/// # Safety
/// `obj` is a live object with a `GcHeader`.
#[inline]
pub(crate) unsafe fn note_marked_object_shape_stamped(obj: usize) {
    crate::object::layout_probe::chain_glue::on_mutation(obj);
    crate::object::builtin_proto::note_write(
        obj as *const crate::object::ObjectHeader,
        crate::object::builtin_proto::Mutation::Publication,
        "shape publication",
    );
}

/// An own-key change that publishes no new layout word: an overflow entry
/// appended or deleted. The object's own shadow bit already records it
/// (`overflow::install` sets bit 30); on a sealed builtin prototype it is
/// also the family write builtin sites test.
///
/// # Safety
/// `obj` is a live object with a `GcHeader`.
#[inline]
pub(crate) unsafe fn note_object_own_keys_changed(obj: usize) {
    if any_prototype_marked() && object_is_marked_prototype(obj) {
        crate::object::layout_probe::chain_glue::on_mutation(obj);
        crate::object::builtin_proto::note_write(
            obj as *const crate::object::ObjectHeader,
            crate::object::builtin_proto::Mutation::Publication,
            "overflow key change",
        );
    }
}

#[cfg(test)]
#[path = "proto_validity_tests.rs"]
mod tests;

/// Image replay (R1): position the prototype-serial counter so that the next draw is `next`.
#[cfg(test)]
pub(crate) fn snap_image_set_prototype_serial_next(next: u64) {
    PROTOTYPE_SERIAL_NEXT.store(next, Ordering::Relaxed);
}

/// Image replay (R1): the address of the prototype-serial counter.
#[cfg(test)]
pub(crate) fn snap_image_prototype_serial_cell() -> usize {
    PROTOTYPE_SERIAL_NEXT.as_ptr() as usize
}
