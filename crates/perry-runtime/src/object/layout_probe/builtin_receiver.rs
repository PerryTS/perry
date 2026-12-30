//! The probe's read of a built-in value that is no ordinary object: a Map, a
//! Set, a Date or a Promise cell, or a primitive. Such a value has no layout
//! word that names its [[Prototype]]. Its kind does, the realm's intrinsic
//! prototype of that kind, unless a cell records another, and the chain goes on
//! from there as from any prototype.
//!
//! Only a property that is found is answered. A miss declines, never
//! `undefined`: a name the value answers itself (a string's `length` or index)
//! is no key of any list read here.
//!
//! Under a host the prototype is the value's creation realm's, which the kind
//! does not name: every read declines.

use super::chain_glue::{self, ChainNode};
use super::*;
use crate::object::BuiltinConstructorIdentity as Identity;
use crate::object::builtin_proto::{BuiltinProto, FAMILIES, primitive_family};
use std::cell::Cell;

/// The chain node of each family's prototype, null until a read has asked for
/// the born prototype. A node's address is stable for its life, which is the
/// prototype's ([`forget_node`]). Named only by [`nodes`] and
/// [`nodes_hot_addr`].
#[thread_local]
static NODES: Nodes = [const { Cell::new(std::ptr::null_mut()) }; FAMILIES];

type Nodes = [Cell<*mut ChainNode>; FAMILIES];

/// This thread's [`NODES`], without a TLV call on Darwin
/// ([`crate::native_tls_addr`]).
#[inline(always)]
fn nodes() -> &'static Nodes {
    let addr = crate::native_tls_addr!(NODES, Nodes, |hot| hot.builtin_prototype_nodes);
    // SAFETY: this thread's const-initialised, non-dropping static (or the
    // cache's copy of its address), valid for the thread's life.
    unsafe { &*addr }
}

/// [`NODES`]'s address on this thread, for `HotTls::fill`.
pub(crate) fn nodes_hot_addr() -> *mut u8 {
    std::ptr::addr_of!(NODES) as *mut u8
}

/// `node` is about to be freed with its prototype.
pub(super) fn forget_node(node: *mut ChainNode) {
    for cell in nodes().iter().filter(|cell| cell.get() == node) {
        cell.set(std::ptr::null_mut());
    }
}

/// The family of a cell that keeps its own properties and [[Prototype]] in its
/// bag (`cell_meta`).
#[inline(always)]
fn cell_family(obj_type: u8) -> Option<BuiltinProto> {
    Some(match obj_type {
        crate::gc::GC_TYPE_MAP => BuiltinProto::Map,
        crate::gc::GC_TYPE_SET => BuiltinProto::Set,
        crate::gc::GC_TYPE_DATE_CELL => BuiltinProto::Date,
        crate::gc::GC_TYPE_PROMISE => BuiltinProto::Promise,
        _ => return None,
    })
}

/// The family of an array and of a value this module reads.
#[inline]
pub(crate) fn family_of(value: f64) -> Option<BuiltinProto> {
    if cfg!(feature = "native-host-objects") {
        return None;
    }
    match crate::value::addr_class::pointer_value_header(value.to_bits()) {
        Some(header) if crate::gc_type_is_array!(header.obj_type) => Some(BuiltinProto::Array),
        Some(header) => cell_family(header.obj_type),
        None => primitive_family(value.to_bits()),
    }
}

/// The realm's prototype of `family`, 0 before it is born; with `birth`, born
/// now.
#[cold]
#[inline(never)]
pub(crate) fn family_prototype(family: BuiltinProto, birth: bool) -> usize {
    let node = nodes()[family as usize].get();
    if !node.is_null() {
        // SAFETY: a kept node lives as long as its prototype.
        return unsafe { chain_glue::obj_of(node) } as usize;
    }
    let Some(identity) = Identity::for_name(BuiltinProto::ALL[family as usize].1) else {
        return 0;
    };
    if birth {
        crate::array::intrinsic_prototype_addr(identity)
    } else {
        crate::array::intrinsic_prototype_addr_if_bound(identity)
    }
}

/// The data property `key_bits` that `family`'s prototype, or an object its
/// chain leads to, holds; the hole when none does or the prototype is unborn.
#[inline(always)]
unsafe fn family_read(family: BuiltinProto, dir: *const u8, key_bits: u64, hash: u64) -> f64 {
    let node = nodes()[family as usize].get();
    if node.is_null() {
        return first_read(family, dir, key_bits, hash);
    }
    let proto = chain_glue::obj_of(node);
    chain_glue::read_found(dir, proto, (*node).desc, key_bits, hash)
}

/// [`family_read`] before a node is known: keeps it, once there is one.
#[cold]
#[inline(never)]
unsafe fn first_read(family: BuiltinProto, dir: *const u8, key_bits: u64, hash: u64) -> f64 {
    let proto = family_prototype(family, false) as *const ObjectHeader;
    if proto.is_null() {
        return hole();
    }
    nodes()[family as usize].set(chain_glue::node_of(proto));
    found_or_hole(chain_from(dir, std::ptr::null(), proto, key_bits, hash))
}

/// The read of the cell `obj`; the hole for a kind that has no arm here.
#[inline(never)]
pub(super) unsafe fn cell_get(
    dir: *const u8,
    obj: *const ObjectHeader,
    key_bits: u64,
    hash: u64,
) -> f64 {
    let header = &*crate::gc::header_from_trusted_user_ptr(obj.cast());
    if cfg!(feature = "native-host-objects") || header.gc_flags & crate::gc::GC_FLAG_FORWARDED != 0
    {
        return hole();
    }
    let Some(family) = cell_family(header.obj_type) else {
        return hole();
    };
    let Some(meta) = crate::object::cell_meta::cell_meta_slot_for_header(obj as usize, header)
    else {
        return hole();
    };
    let meta = *meta;
    if !meta.is_null() && (*meta).expando != 0 {
        let bag = ((*meta).expando & POINTER_MASK) as *const ObjectHeader;
        return bagged_get(dir, family, bag, key_bits, hash);
    }
    family_read(family, dir, key_bits, hash)
}

/// [`cell_get`] for a cell of `family` with bag `bag`: its own property, then
/// its [[Prototype]], a subclass's or one that `Object.setPrototypeOf` gave it
/// when the bag's record names one (`prototype_chain::holder_prototype`). Out
/// of line, so a cell without a bag is read in a leaf that saves no register.
#[inline(never)]
unsafe fn bagged_get(
    dir: *const u8,
    family: BuiltinProto,
    bag: *const ObjectHeader,
    key_bits: u64,
    hash: u64,
) -> f64 {
    match named_own(dir, bag, key_bits, hash) {
        Ok(v) => return v,
        Err(true) => {}
        Err(false) => return hole(),
    }
    let record = crate::meta_read!(crate::meta_obj_runtime_born!(bag as *mut _));
    if record.is_null() || (*record).prototype == 0 {
        return family_read(family, dir, key_bits, hash);
    }
    let link = (*record).prototype;
    let proto = (link & POINTER_MASK) as usize;
    if link & TAG_MASK != POINTER_TAG || proto < perry_abi::RECEIVER_HANDLE_FLOOR {
        return hole();
    }
    found_or_hole(chain_from(
        dir,
        std::ptr::null(),
        proto as *const _,
        key_bits,
        hash,
    ))
}

/// The read of the primitive `bits`; the hole for `undefined`, `null` and a
/// word that is no primitive.
pub(super) unsafe fn primitive_get(dir: *const u8, bits: u64, key_bits: u64, hash: u64) -> f64 {
    if cfg!(feature = "native-host-objects") {
        return hole();
    }
    match primitive_family(bits) {
        Some(BuiltinProto::String) if hash == LENGTH_HASH || may_be_index(key_bits) => hole(),
        Some(family) => family_read(family, dir, key_bits, hash),
        None => hole(),
    }
}

/// Can `key_bits` be an array index, which a string answers from its text? A
/// key held inline (`SHORT_STRING_TAG`) counts as one: it is no atom, and no
/// list read here holds it.
#[inline(always)]
unsafe fn may_be_index(key_bits: u64) -> bool {
    crate::value::JSValue::from_bits(key_bits).is_short_string()
        || crate::value::is_heap_string_bits(key_bits) && {
            let key = (key_bits & POINTER_MASK) as *const crate::StringHeader;
            (*key).byte_len != 0 && (*crate::string::string_data(key)).is_ascii_digit()
        }
}

#[cfg(all(test, not(feature = "native-host-objects")))]
#[path = "builtin_receiver_tests.rs"]
mod tests;
