//! Builtin prototypes born on their declared layouts (CHAINIMG): the
//! `realm_decl!` birth branches of `birth_family` for the families whose
//! prototype is allocated on a static runtime layout and filled there.

use super::*;

/// The prototype of family `name` born on its declared layout, or None when
/// the family is born elsewhere (`birth_family`).
///
/// A family's layout is defined only in a program whose realm reaches it.
/// The runtime can still birth the family there indirectly (the realm core
/// attaches `Performance`, which extends `EventTarget`, in a program that
/// never names `EventTarget`): the family then takes the generic birth, and
/// its population defines its members (`decl_fill_of` is None off the layout).
pub(super) fn declared_layout_prototype(name: &str) -> Option<*mut ObjectHeader> {
    use crate::object::runtime_layouts as rl;
    if let Some(kind) = crate::byte_cell_support::kind_for_name(name) {
        // A typed-array kind prototype: born on its declared layout, linked to
        // `%TypedArray%.prototype` (built first, `birth_family`), which carries
        // the serial the layout names; filled by the population (R-DECL-FILL).
        let (_, desc) = rl::typed_array_kind_prototype_layout(kind)?;
        let desc = desc?;
        let parent = crate::object::TYPED_ARRAY_INTRINSIC_PROTO_PTR.load(Ordering::Acquire);
        // SAFETY: a registered runtime descriptor; the live intrinsic or null;
        // the realm bootstrap suppresses collection.
        return unsafe {
            crate::object::layout_desc::alloc_layout_prototype_linked(
                desc,
                parent as *mut ObjectHeader,
            )
        };
    }
    let defined = match name {
        "Map" => rl::MAP_PROTOTYPE::defined(),
        "Set" => rl::SET_PROTOTYPE::defined(),
        "RegExp" => rl::REGEXP_PROTOTYPE::defined(),
        "TextDecoder" => rl::TEXT_DECODER_PROTOTYPE::defined(),
        "EventTarget" => rl::EVENT_TARGET_PROTOTYPE::defined(),
        "Error" => rl::ERROR_PROTOTYPE::defined(),
        _ => true,
    };
    if !defined {
        return None;
    }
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
            ); realm { Map.prototype, members = { constructor; size = accessor(get = "Map.prototype.size.<get>"); clear; delete; entries; forEach; get; has; keys; set; values; getOrInsert; getOrInsertComputed; [Symbol.toStringTag] = "Map"; [Symbol.iterator] = ref(Map.prototype.entries); }; } }
        }
    } else if name == "Set" {
        // CHAINIMG P2: born on `runtime_layouts::SET_PROTOTYPE`, as Map.
        // SAFETY: a registered runtime descriptor with the default prototype.
        unsafe {
            crate::realm_decl! { birth crate::object::layout_desc::alloc_layout_prototype(
                crate::object::runtime_layouts::SET_PROTOTYPE::desc(),
                0,
            ); realm { Set.prototype, members = { constructor; size = accessor(get = "Set.prototype.size.<get>"); union; intersection; difference; symmetricDifference; isSubsetOf; isSupersetOf; isDisjointFrom; add; clear; delete; entries; forEach; has; keys; values = ref(Set.prototype.keys); [Symbol.toStringTag] = "Set"; [Symbol.iterator] = ref(Set.prototype.keys); }; } }
        }
    } else if name == "RegExp" {
        // CHAINIMG: born on `runtime_layouts::REGEXP_PROTOTYPE`; the regex
        // installer fills its slots (R-DECL-FILL).
        // SAFETY: a registered runtime descriptor with the default prototype.
        unsafe {
            crate::realm_decl! { birth crate::object::layout_desc::alloc_layout_prototype(
                crate::object::runtime_layouts::REGEXP_PROTOTYPE::desc(),
                0,
            ); realm { RegExp.prototype, members = { constructor; flags = accessor(get = "RegExp.prototype.flags.<get>"); source = accessor(get = "RegExp.prototype.source.<get>"); global = accessor(get = "RegExp.prototype.global.<get>"); ignoreCase = accessor(get = "RegExp.prototype.ignoreCase.<get>"); multiline = accessor(get = "RegExp.prototype.multiline.<get>"); dotAll = accessor(get = "RegExp.prototype.dotAll.<get>"); sticky = accessor(get = "RegExp.prototype.sticky.<get>"); unicode = accessor(get = "RegExp.prototype.unicode.<get>"); unicodeSets = accessor(get = "RegExp.prototype.unicodeSets.<get>"); hasIndices = accessor(get = "RegExp.prototype.hasIndices.<get>"); exec; test; compile; toString; [Symbol.match]; [Symbol.matchAll]; [Symbol.replace]; [Symbol.search]; [Symbol.split]; }; } }
        }
    } else if name == "TextDecoder" {
        // CHAINIMG: born on `runtime_layouts::TEXT_DECODER_PROTOTYPE`; its population fills its slots (R-DECL-FILL).
        // SAFETY: a registered runtime descriptor with the default prototype.
        unsafe {
            crate::realm_decl! { birth crate::object::layout_desc::alloc_layout_prototype(
                crate::object::runtime_layouts::TEXT_DECODER_PROTOTYPE::desc(),
                0,
            ); realm { TextDecoder.prototype, members = { constructor; decode, attrs = writable | enumerable | configurable; encoding = accessor(get = "TextDecoder.prototype.encoding.<get>"), attrs = enumerable | configurable; fatal = accessor(get = "TextDecoder.prototype.fatal.<get>"), attrs = enumerable | configurable; ignoreBOM = accessor(get = "TextDecoder.prototype.ignoreBOM.<get>"), attrs = enumerable | configurable; [Symbol.toStringTag] = "TextDecoder"; }; } }
        }
    } else if name == "EventTarget" {
        // CHAINIMG: born on `runtime_layouts::EVENT_TARGET_PROTOTYPE`; its population fills its slots (R-DECL-FILL).
        // SAFETY: a registered runtime descriptor with the default prototype.
        unsafe {
            crate::realm_decl! { birth crate::object::layout_desc::alloc_layout_prototype(
                crate::object::runtime_layouts::EVENT_TARGET_PROTOTYPE::desc(),
                0,
            ); realm { EventTarget.prototype, members = { constructor; addEventListener, attrs = writable | enumerable | configurable; removeEventListener, attrs = writable | enumerable | configurable; dispatchEvent, attrs = writable | enumerable | configurable; [Symbol.toStringTag] = "EventTarget"; }; } }
        }
    } else if name == "Error" {
        // CHAINIMG: born on `runtime_layouts::ERROR_PROTOTYPE`; `toString`, `name` and `message` fill its slots (R-DECL-FILL).
        // SAFETY: a registered runtime descriptor with the default prototype.
        unsafe {
            crate::realm_decl! { birth crate::object::layout_desc::alloc_layout_prototype(
                crate::object::runtime_layouts::ERROR_PROTOTYPE::desc(),
                0,
            ); realm { Error.prototype, members = { constructor; toString; name = "Error", attrs = writable | configurable; message = "", attrs = writable | configurable; }; } }
        }
    } else {
        return None;
    };
    Some(proto)
}
