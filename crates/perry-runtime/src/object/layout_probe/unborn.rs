//! The hop past `%Function.prototype%` before the realm has born it.
//!
//! A function's [[Prototype]] is its family record's identity, the reserved
//! serial of `%Function.prototype%`. The realm writes that identity's word
//! when it births the object on its static layout
//! (`runtime_layouts::FUNCTION_PROTOTYPE`) and fills exactly the layout's
//! keys before program code runs again. A word that names no object
//! therefore names an object no program write has reached, whose own keys
//! will be exactly that layout's: a key the layout does not list is no own
//! key of it, and the read continues at its [[Prototype]],
//! `%Object.prototype%`, as the hop walk would from the born object. The
//! same holds one hop further for an unborn `%Object.prototype%`
//! (`runtime_layouts::OBJECT_PROTOTYPE`), whose [[Prototype]] is null.
//!
//! The ordinary walk takes the same step at an object whose link is the realm
//! default while `%Object.prototype%` is unborn (R-UNBORN-PROTO-MISS,
//! [`past_object_default`]).

use super::*;

/// Where a walk continues past an unborn `%Function.prototype%`.
pub(in super::super) enum Past {
    /// At this object, the born `%Object.prototype%`.
    At(*const ObjectHeader),
    /// Nowhere: `%Object.prototype%` is not born either and lists no key of
    /// the hash, so the key is absent.
    End,
}

/// Does static layout `atoms` list a key of hash `hash`? A hash it lists
/// may be its key; one it does not list is none of its keys.
#[inline(always)]
fn lists(atoms: &[crate::object::runtime_layouts::LayoutAtom], hash: u64) -> bool {
    atoms.iter().any(|atom| atom.1 == hash)
}

/// Where a walk for key `key_bits` (hash `hash`) continues past identity
/// `serial`, when `serial` is `%Function.prototype%`'s, the key is a string
/// and the static layout lists no key of its hash. `None` otherwise (another
/// identity, a listed hash, a symbol key, an `%Object.prototype%` that is
/// neither born nor provably absent): the caller declines as before.
///
/// Called only where the identity's word named no object
/// (`intrinsic_prototype`). `%Function.prototype%`'s word is only ever
/// written with the born object, so for its serial that is an unwritten word:
/// the object is not born.
///
/// # Safety
/// `dir` is this thread's ordinary directory.
#[cold]
#[inline(never)]
pub(super) unsafe fn past_function_prototype(
    dir: *const u8,
    serial: u64,
    key_bits: u64,
    hash: u64,
) -> Option<Past> {
    if serial != crate::closure::shape::INTRINSIC_SERIAL_FUNCTION
        || !crate::value::is_heap_string_bits(key_bits)
        || lists(
            crate::object::runtime_layouts::FUNCTION_PROTOTYPE::ATOMS,
            hash,
        )
    {
        return None;
    }
    debug_assert_eq!(
        crate::closure::shape::FUNCTION_PROTOTYPE_PTR.load(std::sync::atomic::Ordering::Acquire),
        0,
        "no object under %Function.prototype%'s identity: it is not born"
    );
    if let Some(op) = object_prototype(dir) {
        return Some(Past::At(op));
    }
    // `%Object.prototype%` not born either (no stand-in either): its own
    // keys will be its layout's, its [[Prototype]] null.
    (crate::object::OBJECT_INTRINSIC_PROTO_PTR.load(std::sync::atomic::Ordering::Acquire) == 0
        && !lists(
            crate::object::runtime_layouts::OBJECT_PROTOTYPE::ATOMS,
            hash,
        ))
    .then_some(Past::End)
}

/// The read of key `key_bits` (hash `hash`) past identity `serial`, whose
/// word named no object: the chain past an unborn `%Function.prototype%`
/// ([`past_function_prototype`]), else the hole (the complete read answers).
#[inline(always)]
pub(super) unsafe fn read<const ABSENT: bool>(
    dir: *const u8,
    serial: u64,
    key_bits: u64,
    hash: u64,
) -> f64 {
    match past_function_prototype(dir, serial, key_bits, hash) {
        Some(Past::At(p)) => super::exotic_chain::<ABSENT>(dir, p, key_bits, hash),
        Some(Past::End) => super::super::inherited::chain_absent::<ABSENT>(),
        None => hole(),
    }
}

/// R-UNBORN-PROTO-MISS in the walk: the read of key `key_bits` (hash `hash`)
/// past `cur` (record `rc`), whose link is the realm default
/// `%Object.prototype%` while that prototype is unborn. Every route to a
/// reference of the prototype births it first, so an unborn one is
/// unwritten: its own keys will be exactly its static layout's
/// (`runtime_layouts::OBJECT_PROTOTYPE`) and its [[Prototype]] is null. A
/// string key of a hash the layout does not list is absent on the rest of
/// the chain. Anything else (a born or stand-in prototype in the cell, a
/// listed hash, a symbol key, another link) declines as before.
///
/// Under a host the default link is the object's creation realm's, which
/// this thread's words do not describe: it declines there.
///
/// # Safety
/// `dir` is this thread's ordinary directory; `cur` is a live object whose
/// record is `rc`.
#[cold]
#[inline(never)]
pub(in super::super) unsafe fn past_object_default<const ABSENT: bool>(
    dir: *const u8,
    cur: *const ObjectHeader,
    rc: *const ShapeRecord,
    key_bits: u64,
    hash: u64,
) -> f64 {
    #[cfg(feature = "native-host-objects")]
    {
        let _ = (dir, cur, rc, key_bits, hash);
        return hole();
    }
    #[cfg(not(feature = "native-host-objects"))]
    {
        if !crate::value::is_heap_string_bits(key_bits)
            || crate::object::OBJECT_INTRINSIC_PTR.load(std::sync::atomic::Ordering::Acquire) != 0
            || object_prototype(dir).is_some()
            || !realm_default_link(cur, rc)
            || lists(
                crate::object::runtime_layouts::OBJECT_PROTOTYPE::ATOMS,
                hash,
            )
        {
            return hole();
        }
        super::super::inherited::chain_absent::<ABSENT>()
    }
}
