//! `Pristine(family)` for an embedder whose realms the host builds (external
//! GC host, e.g. a browser renderer or worker thread).
//!
//! An agent that runs `populate_global_this_builtins` seals its own intrinsic
//! prototypes ([`super::builtin_proto::seal_realm`]) and publishes them into
//! its agent slots. An embedder realm is built by the host instead, through
//! the host intrinsic factories, and a primitive's method lookup resolves
//! through the CURRENT realm's prototypes (`host_string_intrinsics::current`).
//! The agent slots must then name exactly those prototypes, or every slot must
//! name the patched stand-in (every checked entry takes its generic arm).
//!
//! The host publishes a realm's prototypes once that realm's intrinsics are
//! complete and before any of its author code runs
//! ([`perry_host_realm_publish_pristine_v1`]). Publishing is only exact while
//! the realm is the only one whose code can run on the thread: the slots are
//! per agent (thread), the realm is not. So the host withdraws every slot
//! ([`perry_host_realm_withdraw_pristine_v1`]) as soon as a second realm is
//! created on the thread, and a second publish on the same thread withdraws
//! too. Withdrawal is never undone.
//!
//! The prototypes were built by the host's intrinsic factories, not under
//! `own_override::as_builtin_definition`, so their shadow bits may be set by
//! those builtin definitions; publication clears them (no author code of the
//! realm has run yet), as runtime-populated prototypes do at birth.
//!
//! Publication is the runtime's own builtin definition route: it runs inside
//! `own_override::as_builtin_definition` and seals each prototype with
//! [`super::builtin_proto::seal_object_family`], exactly as `seal_realm` seals
//! an agent's own intrinsics. Every member the host installs on these
//! prototypes is installed before publication. From then on the prototype is
//! a sealed intrinsic of its family under DEC 250: the realm's code (the
//! compiled program, and eval) never writes an image member, so such a write
//! throws its `TypeError` before anything changes; a write the lock admits
//! (an added member where adds are allowed, `constructor`) sets the object's
//! shadow bit, and the next checked entry takes the generic path.
//!
//! Publication also binds the thread realm's intrinsic cells (`%Object%`,
//! `%Object.prototype%`, `%Array.prototype%`) to the realm's
//! ([`bind_thread_realm_cells`]). While the realm is the thread's only one
//! (state 1) a default prototype link is that cell; before publication and
//! after withdrawal a default link resolves through the object's creation
//! realm (the host's allocation metadata). Withdrawal leaves the cells naming
//! the first realm, whose objects keep linking there, until the realm ends.

use super::builtin_proto::{seal_object_family, BuiltinProto, FAMILIES};
use super::ObjectHeader;

crate::perry_thread_local! {
    /// 0: nothing published on this thread (or its realm ended); 1: one
    /// realm published; 2: withdrawn (every slot patched until the realm
    /// ends, [`perry_host_realm_end_v1`]).
    /// [`CELLS_BOUND`] is set with 1 when the thread realm's cells name the
    /// published realm's intrinsics ([`bind_thread_realm_cells`]).
    static HOST_REALM_PRISTINE: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
}

/// Bit of [`HOST_REALM_PRISTINE`]: the one published realm's `%Object%` pair
/// is the thread realm's (state 1 only; withdrawal clears it).
const CELLS_BOUND: u8 = 4;
/// Bit of [`HOST_REALM_PRISTINE`], only with [`CELLS_BOUND`]: the realm also
/// published an Array exotic `%Array.prototype%`, and the thread realm's
/// `%Array.prototype%` row is that array.
const ARRAY_CELL_BOUND: u8 = 8;
const STATE: u8 = 3;

fn withdraw_all() {
    for family in 0..FAMILIES {
        crate::agent_ptrs::publish_patched_intrinsic(family);
    }
    HOST_REALM_PRISTINE.with(|state| state.set(2));
}

/// Publish one prototype into `family`'s slot: an ordinary object is sealed
/// and published; an Array exotic publishes its (materialised) property bag,
/// as `seal_realm` does; anything else (absent, a non-object) patches the slot.
unsafe fn publish_one(family: usize, bits: u64) {
    if bits & !crate::value::POINTER_MASK != crate::value::POINTER_TAG {
        crate::agent_ptrs::publish_patched_intrinsic(family);
        return;
    }
    let addr = (bits & crate::value::POINTER_MASK) as usize;
    let Some(header) = crate::value::addr_class::try_read_gc_header(addr) else {
        crate::agent_ptrs::publish_patched_intrinsic(family);
        return;
    };
    match header.obj_type {
        crate::gc_object_type_pat!() => {
            let proto = addr as *mut ObjectHeader;
            // The host built this prototype with its intrinsic factories, outside
            // `own_override::as_builtin_definition`, so adding builtin names may have
            // set its shadow bit. No author code of the realm has run yet (the
            // publication contract), so every write so far was the realm's builtin
            // definition: the word starts unshadowed, exactly as for a prototype the
            // runtime populates itself (`node_prototype_birth`), unless an overflow
            // holds keys (the bit names it; the family stays withdrawn).
            if crate::object::overflow::has_overflow(proto) {
                crate::agent_ptrs::publish_patched_intrinsic(family);
                return;
            }
            (*proto).parent_class_id &= !crate::object::layout_desc::LAYOUT_SHADOW_BIT;
            super::builtin_proto::trace_seal_family(family, (*proto).parent_class_id);
            seal_object_family(proto, family);
            crate::agent_ptrs::publish_intrinsic_proto(family, proto);
        }
        crate::gc_array_type_pat!() => {
            let bag =
                crate::array::array_property_bag_ensure(addr as *mut crate::array::ArrayHeader);
            if bag.is_null() {
                crate::agent_ptrs::publish_patched_intrinsic(family);
            } else if crate::object::overflow::has_overflow(bag) {
                crate::agent_ptrs::publish_patched_intrinsic(family);
            } else {
                (*bag).parent_class_id &= !crate::object::layout_desc::LAYOUT_SHADOW_BIT;
                seal_object_family(bag, family);
                crate::agent_ptrs::publish_intrinsic_proto(family, bag);
            }
        }
        _ => crate::agent_ptrs::publish_patched_intrinsic(family),
    }
}

/// Publish the realm's intrinsic prototypes, one NaN-boxed word per
/// [`BuiltinProto`] family in ABI order. `count` is [`FAMILIES`], or
/// [`BuiltinProto::REALM_INTRINSICS`] for a realm that supplies only the
/// ECMA-262 intrinsic families (a browser realm has no node `Buffer`); a
/// family past `count`, a 0 word or any non-object leaves that family withdrawn. Returns 1 when
/// published, 2 when this thread already published a realm (every slot is
/// then withdrawn), 0 for an invalid call.
///
/// # Safety
/// `protos` points at `count` words; each non-zero word is a live value of
/// this thread's heap. Called before any author code of the realm runs.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn perry_host_realm_publish_pristine_v1(
    protos: *const u64,
    count: u32,
) -> u32 {
    let count = count as usize;
    if protos.is_null() || (count != FAMILIES && count != BuiltinProto::REALM_INTRINSICS) {
        return 0;
    }
    match HOST_REALM_PRISTINE.with(|state| state.get()) & STATE {
        0 => {}
        1 => {
            withdraw_all();
            return 2;
        }
        _ => return 2,
    }
    let _no_move = crate::gc::GcSuppressScope::new();
    let words = std::slice::from_raw_parts(protos, count);
    super::own_override::as_builtin_definition(|| {
        for family in 0..FAMILIES {
            publish_one(family, words.get(family).copied().unwrap_or(0));
        }
    });
    // The thread's realm cells become this realm's: from here on, while it is
    // the only realm, a default prototype link is the cell (no host call). A
    // realm that publishes no `%Object.prototype%` keeps the creation-realm
    // resolution.
    let bound = bind_thread_realm_cells(words);
    HOST_REALM_PRISTINE.with(|state| state.set(1 | bound));
    1
}

/// Withdraw every family on this thread (a second realm exists) until the
/// thread's realms end ([`perry_host_realm_end_v1`]).
#[unsafe(no_mangle)]
pub extern "C" fn perry_host_realm_withdraw_pristine_v1() {
    withdraw_all();
}

/// The thread's host realm has ended (the host disposed of it: a document
/// realm at its image restore). Each "resolve once" cell that publication
/// bound to that realm goes back to unresolved, so nothing of the dead realm
/// stays reachable through the runtime: the thread realm's `%Object%` pair
/// and its prototype rows, the agent's intrinsic and global binding slots, the
/// cached `%Error%` and the JSON stringify `%Object.prototype%`. The state
/// returns to 0: the next realm is under construction until it publishes, and
/// as the thread's sole realm it binds the cells again (state 1).
///
/// Call it with no code of the ended realm on the stack.
#[unsafe(no_mangle)]
pub extern "C" fn perry_host_realm_end_v1() {
    use std::sync::atomic::Ordering;
    crate::object::OBJECT_INTRINSIC_PTR.store(0, Ordering::Release);
    crate::object::OBJECT_INTRINSIC_PROTO_PTR.store(0, Ordering::Release);
    crate::array::forget_host_realm_prototype_rows();
    crate::agent_ptrs::forget_realm_slots();
    crate::object::ERROR_CONSTRUCTOR_PTR.with(|cell| cell.set(0));
    crate::json::CACHED_OBJECT_PROTO_BITS.with(|cell| cell.set(0));
    HOST_REALM_PRISTINE.with(|state| state.set(0));
}

/// A host realm owns this thread's agent slots: one is published (state 1)
/// or they are withdrawn (2), until the realm ends
/// ([`perry_host_realm_end_v1`]). The runtime realm's own seals then leave
/// the slots alone (`builtin_proto::publish_realm_prototype`).
#[inline]
pub(crate) fn host_realm_owns_slots() -> bool {
    HOST_REALM_PRISTINE.with(|state| state.get()) & STATE != 0
}

/// One realm is published on this thread (state 1) and the thread realm's
/// cells name that realm's intrinsics ([`bind_thread_realm_cells`]); every
/// object on the thread was born in it, so a default prototype link is the
/// cell. While the realm is under construction (0) and once a second realm
/// exists (2), a default link resolves through the object's creation realm.
#[inline(always)]
pub(crate) fn host_realm_cells_bound() -> bool {
    HOST_REALM_PRISTINE.with(|state| state.get()) & (STATE | CELLS_BOUND) == 1 | CELLS_BOUND
}

/// [`host_realm_cells_bound`], and the thread realm's `%Array.prototype%` row
/// is the published realm's Array exotic: an Array born now has that row as
/// its default `[[Prototype]]`, exactly as an Array born off host has the
/// runtime realm's. The host heap's Array birth reads it
/// (`gc::external::host_allocate`).
#[inline(always)]
pub(crate) fn host_array_default_is_the_cell() -> bool {
    HOST_REALM_PRISTINE.with(|state| state.get()) == 1 | CELLS_BOUND | ARRAY_CELL_BOUND
}

/// Bind this thread realm's intrinsic record to the published realm: the
/// `%Object%` / `%Object.prototype%` pair (its roots and the prototype-address
/// row) and the `%Array.prototype%` row (the array itself, not its bag). The
/// cells are the thread realm's one record; a host-built realm fills them here
/// (a runtime-built pair that existed before is no longer the thread's). False
/// when the Object word is not an ordinary object whose own `constructor` is
/// a function: default links then keep resolving through the creation realm.
/// Returns the state bits: 0, [`CELLS_BOUND`], or with [`ARRAY_CELL_BOUND`]
/// when the Array row was bound too.
unsafe fn bind_thread_realm_cells(words: &[u64]) -> u8 {
    use crate::value::{POINTER_MASK, POINTER_TAG};
    let word = |family: BuiltinProto| words.get(family as usize).copied().unwrap_or(0);
    let object = word(BuiltinProto::Object);
    if object & !POINTER_MASK != POINTER_TAG {
        return 0;
    }
    let proto = (object & POINTER_MASK) as usize;
    if !matches!(
        crate::value::addr_class::try_read_gc_header(proto).map(|h| h.obj_type),
        Some(crate::gc_object_type_pat!())
    ) {
        return 0;
    }
    let ctor = crate::object::js_object_get_field_by_name(
        proto as *const ObjectHeader,
        crate::string::static_key_atom(b"constructor"),
    )
    .bits();
    if ctor & !POINTER_MASK != POINTER_TAG
        || !crate::closure::is_closure_ptr((ctor & POINTER_MASK) as usize)
    {
        return 0;
    }
    crate::object::OBJECT_INTRINSIC_PTR.store(
        (ctor & POINTER_MASK) as i64,
        std::sync::atomic::Ordering::Release,
    );
    crate::object::OBJECT_INTRINSIC_PROTO_PTR
        .store(proto as i64, std::sync::atomic::Ordering::Release);
    crate::array::note_object_prototype_intrinsic(proto);
    let array = word(BuiltinProto::Array);
    let array_addr = (array & POINTER_MASK) as usize;
    if array & !POINTER_MASK == POINTER_TAG
        && crate::value::addr_class::try_read_gc_header(array_addr)
            .is_some_and(|h| crate::gc_type_is_array!(h.obj_type))
    {
        crate::array::note_array_prototype_intrinsic(array_addr);
        return CELLS_BOUND | ARRAY_CELL_BOUND;
    }
    CELLS_BOUND
}

/// Test view: 0 unpublished, 1 published, 2 withdrawn.
#[cfg(test)]
pub(crate) fn host_realm_pristine_state() -> u8 {
    HOST_REALM_PRISTINE.with(|state| state.get()) & STATE
}

#[cfg(test)]
pub(crate) fn reset_host_realm_pristine_for_test() {
    HOST_REALM_PRISTINE.with(|state| state.set(0));
}

#[allow(dead_code)]
const _: () = assert!(BuiltinProto::String as usize == 3);

#[cfg(test)]
#[path = "builtin_proto_host_tests.rs"]
mod tests;

#[cfg(all(test, feature = "native-host-objects"))]
#[path = "host_realm_drop_tests.rs"]
mod host_realm_drop_tests;
