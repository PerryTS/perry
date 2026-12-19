//! Forgetting a class-id range's per-agent class state.
//!
//! An embedder that starts an image afresh in a new realm of the same heap (a
//! new document of the same page in one process, after restoring the image's
//! writable static state) evaluates the image's class declarations again. The
//! class registry keeps, per class id, objects of the realm that first used
//! the class: the class function object (and on it the prototype link, the
//! kept method values and the static properties), registered prototype
//! objects, the identity word naming the prototype, parent closures and
//! values, per-evaluation class objects, capture snapshots and guarded class
//! environment owners. Reused in the new realm, those hand out methods whose
//! creation realm is gone. [`perry_class_registry_forget_range_v1`] forgets
//! them for one class-id range, so each class is minted afresh on its next
//! use. The static declaration tables (code addresses, names, lengths, member
//! orders of string keys) belong to the image and stay.

use super::*;
use std::collections::HashMap;

fn remove_range_from_map<V>(
    table: &std::sync::RwLock<Option<HashMap<u32, V>>>,
    begin: u32,
    end: u32,
) -> Vec<(u32, V)> {
    let Ok(mut guard) = table.write() else {
        return Vec::new();
    };
    let Some(map) = guard.as_mut() else {
        return Vec::new();
    };
    let ids: Vec<u32> = map
        .keys()
        .copied()
        .filter(|&id| id >= begin && id < end)
        .collect();
    ids.into_iter()
        .filter_map(|id| map.remove(&id).map(|v| (id, v)))
        .collect()
}

/// Clear the CLASS identity word of `class_id` (the word naming its
/// prototype holder), if one was ever written.
pub(crate) fn clear_class_identity_word(class_id: u32) {
    let proto_id = crate::object::shapes::PROTO_ID_CLASS | u64::from(class_id);
    if let Some(slot) = crate::object::shapes::identity_word_slot(proto_id) {
        // The class's birth word (R-CLASS-DECL-IMAGE): an unbuilt holder for
        // a surfaced declaration, else the empty word.
        let birth = super::declarations::class_identity_birth_word(class_id);
        // SAFETY: a stable word of this agent's identity pages. The dropped
        // holder may be reachable in the open mark's snapshot only through
        // this word (its carriers trace it): log it first (SATB), then write
        // the birth word.
        unsafe {
            crate::gc::satb_pre_store(slot as *const u64);
            *slot = birth
        };
    }
}

/// Embedder FFI: forget this agent's per-class realm state for the class ids
/// in `[begin, end)`. See the module documentation. The prototype objects
/// that were linked or registered take a semantic shape transition (as a
/// displaced prototype does), so no site trained on them trusts them again;
/// objects already handed out stay valid objects of their realm. Returns how
/// many entries were forgotten.
///
/// Call it between documents, with no frame of the range's code on the stack.
#[unsafe(no_mangle)]
pub extern "C" fn perry_class_registry_forget_range_v1(begin: u32, end: u32) -> usize {
    if begin >= end {
        return 0;
    }
    let _no_collect = crate::gc::GcSuppressScope::new();
    let mut forgotten = 0usize;
    let mut retired: Vec<*mut ObjectHeader> = Vec::new();
    let mut identity_ids: Vec<u32> = Vec::new();

    // Class function objects; their prototype links go with them.
    for (class_id, _closure, proto) in
        crate::object::class_value::forget_class_values_in_range(begin, end)
    {
        forgotten += 1;
        identity_ids.push(class_id);
        if !proto.is_null() {
            retired.push(proto);
        }
    }

    // Registered prototype objects (and their inverse address index).
    let registered = CLASS_PROTOTYPE_OBJECTS.with(|table| remove_range_from_map(table, begin, end));
    for (class_id, addr) in registered {
        forgotten += 1;
        identity_ids.push(class_id);
        if addr == 0 {
            continue;
        }
        class_prototype_object_addr_index_rekey(addr, 0);
        // SAFETY: the registry held `addr` as a live root until the removal.
        unsafe {
            super::construct::forget_birth_record_of_class(addr as *mut ObjectHeader, class_id)
        };
        retired.push(addr as *mut ObjectHeader);
    }

    // The identity words naming the range's prototype holders: a word is
    // written only with a class object's link or a registered prototype.
    identity_ids.sort_unstable();
    identity_ids.dedup();
    for class_id in identity_ids {
        clear_class_identity_word(class_id);
    }

    forgotten += CLASS_PARENT_CLOSURES.with(|table| remove_range_from_map(table, begin, end).len());
    forgotten +=
        CLASS_DYNAMIC_PARENT_VALUE.with(|table| remove_range_from_map(table, begin, end).len());
    forgotten += CLASS_OBJECT_VALUES.with(|table| remove_range_from_map(table, begin, end).len());
    forgotten +=
        crate::object::class_constructors::forget_class_capture_values_in_range(begin, end);
    forgotten += crate::object::class_env::forget_class_env_owners_in_range(begin, end);

    retired.sort_unstable();
    retired.dedup();
    for proto in retired {
        retire_displaced_decl_prototype(proto);
    }
    forgotten
}
