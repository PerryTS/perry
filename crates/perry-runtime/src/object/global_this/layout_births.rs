//! Builtin prototypes born on their declared layouts (CHAINIMG): the
//! `realm_decl!` birth branches of `birth_family` for the families whose
//! prototype is allocated on a static runtime layout and filled there.

use super::*;

/// The prototype of family `name` born on its declared layout, or None when
/// the family is born elsewhere (`birth_family`).
pub(super) fn declared_layout_prototype(name: &str) -> Option<*mut ObjectHeader> {
    let proto = if name == "Function" {
        // Born on its static layout (`runtime_layouts::FUNCTION_PROTOTYPE`,
        // a callable ordinary kind); the population fills its slots.
        // SAFETY: a registered runtime descriptor with the default prototype.
        unsafe {
            crate::realm_decl! { birth crate::object::layout_desc::alloc_layout_prototype(
                crate::object::runtime_layouts::FUNCTION_PROTOTYPE::desc(),
                0,
            ); realm { Function.prototype, members = { length = 0.0, attrs = configurable; name = "", attrs = configurable; constructor; apply; bind; call; toString; arguments = accessor(get = "Function.prototype.arguments.<get>", set = "Function.prototype.arguments.<set>"); caller = accessor(get = "Function.prototype.caller.<get>", set = "Function.prototype.caller.<set>"); [Symbol.hasInstance], attrs = none; }; } }
        }
    } else if name == "Map" {
        // CHAINIMG P2: born on its static layout
        // (`runtime_layouts::MAP_PROTOTYPE`); the population fills its
        // slots and its chain desc is a copy of the build-time chain image.
        // SAFETY: a registered runtime descriptor with the default prototype.
        unsafe {
            crate::realm_decl! { birth crate::object::layout_desc::alloc_layout_prototype(
                crate::object::runtime_layouts::MAP_PROTOTYPE::desc(),
                0,
            ); realm { Map.prototype, members = { constructor; size = accessor(get = "Map.prototype.size.<get>"); clear; delete; entries; forEach; get; has; keys; set; values; [Symbol.iterator] = ref(Map.prototype.entries); [Symbol.toStringTag] = "Map"; }; } }
        }
    } else if name == "Set" {
        // CHAINIMG P2: born on `runtime_layouts::SET_PROTOTYPE`, as Map.
        // SAFETY: a registered runtime descriptor with the default prototype.
        unsafe {
            crate::realm_decl! { birth crate::object::layout_desc::alloc_layout_prototype(
                crate::object::runtime_layouts::SET_PROTOTYPE::desc(),
                0,
            ); realm { Set.prototype, members = { constructor; size = accessor(get = "Set.prototype.size.<get>"); union; intersection; difference; symmetricDifference; isSubsetOf; isSupersetOf; isDisjointFrom; add; clear; delete; entries; forEach; has; keys; values = ref(Set.prototype.keys); [Symbol.iterator] = ref(Set.prototype.keys); [Symbol.toStringTag] = "Set"; }; } }
        }
    } else {
        return None;
    };
    Some(proto)
}
