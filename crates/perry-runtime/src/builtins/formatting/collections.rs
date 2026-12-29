//! `util.inspect` / `console.log` formatting for the collection types that
//! the generic object/array formatter can't render from a keys array: `Map`,
//! `Set`, and `RegExp`. Node prints these as `Map(2) { 'a' => 1 }`,
//! `Set(3) { 1, 2, 3 }`, and `/ab+c/gi` respectively — see #800.
//!
//! Kept in a sibling submodule so the (already ~2000-line) parent
//! `formatting.rs` stays under the file-size gate. Reaches back into the
//! parent for `format_jsvalue` and the circular-reference bookkeeping via
//! `super::`.

use super::colors::{special, styled};
use super::format_jsvalue;
use super::value_repr::more_items_label;
use crate::string::StringHeader;

/// Format a single Map key/value or Set element the way Node's `util.inspect`
/// does *inside* a container: strings are quoted and escaped, everything else
/// uses the normal `format_jsvalue` rendering.
fn format_member(value: f64, depth: usize) -> String {
    if crate::validators::is_string(value) {
        let text = super::jsvalue_string_wtf8(value).unwrap_or_default();
        super::array_layout::inspect_wtf8_value(&text, depth + 1)
    } else {
        format_jsvalue(value, depth + 1)
    }
}

/// Whether the Map or Set at `container` has an own property that prints: any
/// under `showHidden`.
unsafe fn has_shown_key(container: *const u8) -> bool {
    let scope = crate::gc::RuntimeHandleScope::new();
    let container = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(container as i64));
    let names = if super::inspect_settings().show_hidden {
        let names = crate::object::js_object_get_own_property_names(container.get_nanbox_f64());
        crate::value::js_nanbox_get_pointer(names) as *const crate::array::ArrayHeader
    } else {
        crate::object::js_object_keys_value(container.get_nanbox_f64()).cast_const()
    };
    crate::array::js_array_length(names) > 0
        || super::boxed_primitives::has_shown_symbol(&container)
}

/// Render a `Map` as `Map(size) { key => value, ... }`.
///
/// # Safety
/// `map` must be a live `MapHeader` (callers gate on `GC_TYPE_MAP`).
pub(super) unsafe fn format_map(map: *const crate::map::MapHeader, depth: usize) -> String {
    if map.is_null() {
        return "Map(0) {}".to_string();
    }
    let size = (*map).size as usize;
    if size == 0 || (*map).entries.is_null() {
        if super::past_depth(depth) && has_shown_key(map.cast()) {
            return special("[Map]");
        }
        return "Map(0) {}".to_string();
    }
    if super::past_depth(depth) {
        return special("[Map]");
    }
    // #9415: `size` is the LIVE count, but the raw entry indices run `0..used`
    // — a tombstoned `delete` writes `MAP_HOLE_KEY_BITS` (`TAG_HOLE`) over the
    // slot, decrements `size`, and leaves `used` alone. Walking `0..size` both
    // rendered the tombstone (whose key bits read back as a NaN, so
    // `new Map([["a",1],["b",2]])` after `delete "a"` printed
    // `Map(1) { NaN => undefined }`) and stopped short of the live tail. Bound
    // by `used` and skip the holes, exactly as the Map iterator object does.
    //
    // A member's inspect hook can move the Map or change it: the bound and the
    // entry are read through the root at each step. As in Node, at most the
    // `size` members it began with are shown, or a hook that adds one on each
    // call would never end the walk.
    let scope = crate::gc::RuntimeHandleScope::new();
    let map = scope.root_raw_const_ptr(map);
    let entry_at = |i: usize| {
        map.with_const_ptr(|map: *const crate::map::MapHeader| {
            (i < crate::map::map_used_entries(map) as usize).then(|| {
                let entry = (*map).entries.add(i * 2);
                (*entry, *entry.add(1))
            })
        })
    };
    let shown = size.min(super::settings::max_array_length());
    let mut parts: Vec<String> = Vec::with_capacity(shown);
    let mut i = 0;
    while parts.len() < shown
        && let Some((key, value)) = entry_at(i)
    {
        i += 1;
        if key.to_bits() == crate::map::MAP_HOLE_KEY_BITS {
            continue;
        }
        let entry_scope = crate::gc::RuntimeHandleScope::new();
        let value = entry_scope.root_nanbox_f64(value);
        let mut entry = format_member(key, depth);
        entry.push_str(" => ");
        entry.push_str(&format_member(value.get_nanbox_f64(), depth));
        parts.push(entry);
    }
    parts.extend(more_items_label(size - shown));
    super::props_body(format!("Map({size})"), parts, depth, 2)
}

/// Render a `Set` as `Set(size) { value, ... }`.
///
/// # Safety
/// `set` must be a live `SetHeader` (callers gate on `GC_TYPE_SET`).
pub(super) unsafe fn format_set(set: *const crate::set::SetHeader, depth: usize) -> String {
    if set.is_null() {
        return "Set(0) {}".to_string();
    }
    let size = (*set).size as usize;
    if size == 0 || (*set).elements.is_null() {
        if super::past_depth(depth) && has_shown_key(set.cast()) {
            return special("[Set]");
        }
        return "Set(0) {}".to_string();
    }
    if super::past_depth(depth) {
        return special("[Set]");
    }
    // #9415: same tombstone bound as `format_map` above — `new Set([1,2,3])`
    // after `delete 1` printed `Set(2) { NaN, 2 }`, both rendering the hole and
    // never reaching the live `3`. Read and bounded as in `format_map`.
    let scope = crate::gc::RuntimeHandleScope::new();
    let set = scope.root_raw_const_ptr(set);
    let value_at = |i: usize| {
        set.with_const_ptr(|set: *const crate::set::SetHeader| {
            (i < crate::set::set_used_entries(set) as usize).then(|| *(*set).elements.add(i))
        })
    };
    let shown = size.min(super::settings::max_array_length());
    let mut parts: Vec<String> = Vec::with_capacity(shown);
    let mut i = 0;
    while parts.len() < shown
        && let Some(value) = value_at(i)
    {
        i += 1;
        if value.to_bits() == crate::set::SET_HOLE_VALUE_BITS {
            continue;
        }
        parts.push(format_member(value, depth));
    }
    parts.extend(more_items_label(size - shown));
    super::props_body(format!("Set({size})"), parts, depth, 2)
}

/// `format_map` wrapped in the parent's circular-reference bookkeeping so a
/// self-referential Map prints `[Circular *N]` instead of recursing forever.
///
/// # Safety
/// `ptr` must point at a live `MapHeader` (callers gate on `GC_TYPE_MAP`).
pub(super) unsafe fn format_map_with_cycle(
    ptr: *const crate::array::ArrayHeader,
    depth: usize,
) -> String {
    match super::circular::enter(ptr as usize) {
        Err(back_edge) => back_edge,
        Ok(()) => super::circular::finish(format_map(ptr as *const crate::map::MapHeader, depth)),
    }
}

/// `format_set` wrapped in the parent's circular-reference bookkeeping.
///
/// # Safety
/// `ptr` must point at a live `SetHeader` (callers gate on `GC_TYPE_SET`).
pub(super) unsafe fn format_set_with_cycle(
    ptr: *const crate::array::ArrayHeader,
    depth: usize,
) -> String {
    match super::circular::enter(ptr as usize) {
        Err(back_edge) => back_edge,
        Ok(()) => super::circular::finish(format_set(ptr as *const crate::set::SetHeader, depth)),
    }
}

/// If `value` is a RAW (non-NaN-boxed) heap pointer to a TypedArray or
/// Buffer — the bit pattern Perry uses for those object fields — render it
/// via the main `format_jsvalue` and return `Some`. Returns `None` for an
/// ordinary number. Mirrors `format_jsvalue`'s own raw-pointer probe so the
/// JSON-ish field formatter doesn't print the pointer bits as a float.
pub(super) fn raw_heap_pointer_display(value: f64, depth: usize) -> Option<String> {
    let raw_bits = value.to_bits();
    if raw_bits > 0x1000
        && (raw_bits >> 48) == 0
        // #10694: allocator-owned before the brand probes read the header.
        && crate::buffer::header_is_owned(raw_bits as usize)
        && (crate::typedarray_hook_slots::lookup_typed_array_kind(raw_bits as usize).is_some()
            || crate::buffer::is_registered_buffer(raw_bits as usize))
    {
        Some(super::format_jsvalue(value, depth))
    } else {
        None
    }
}

/// Read a `StringHeader` into an owned `String` (empty on null).
unsafe fn read_string_header(s: *const StringHeader) -> String {
    if s.is_null() {
        return String::new();
    }
    let len = (*s).byte_len as usize;
    let data = (s as *const u8).add(std::mem::size_of::<StringHeader>());
    let bytes = std::slice::from_raw_parts(data, len);
    std::str::from_utf8(bytes).unwrap_or("").to_string()
}

/// Render a `RegExp` literal as `/source/flags` (Node prints an empty source
/// as `/(?:)/` so the result always re-parses as a regex).
///
/// # Safety
/// `re` must be a registered `RegExpHeader` (callers gate on
/// `crate::regex::is_registered_regex`).
pub(super) unsafe fn format_regexp(re: *const crate::regex::RegExpHeader) -> String {
    let source = read_string_header(crate::regex::js_regexp_get_source(re));
    let flags = read_string_header(crate::regex::original_flags(re));
    let source = if source.is_empty() {
        "(?:)".to_string()
    } else {
        source
    };
    styled(format!("/{}/{}", source, flags), "regexp")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn map_formats_entries_with_size_prefix() {
        unsafe {
            let mut m = crate::map::js_map_alloc(4);
            m = crate::map::js_map_set(m, 1.0, 2.0);
            m = crate::map::js_map_set(m, 3.0, 4.0);
            let out = format_map(m as *const crate::map::MapHeader, 1);
            assert_eq!(out, "Map(2) { 1 => 2, 3 => 4 }");
        }
    }

    #[test]
    fn empty_map_and_set_use_zero_prefix() {
        unsafe {
            let m = crate::map::js_map_alloc(0);
            assert_eq!(
                format_map(m as *const crate::map::MapHeader, 1),
                "Map(0) {}"
            );
            let s = crate::set::js_set_alloc(0);
            assert_eq!(
                format_set(s as *const crate::set::SetHeader, 1),
                "Set(0) {}"
            );
        }
    }

    #[test]
    fn set_formats_elements_with_size_prefix() {
        unsafe {
            let mut s = crate::set::js_set_alloc(4);
            s = crate::set::js_set_add(s, 1.0);
            s = crate::set::js_set_add(s, 2.0);
            s = crate::set::js_set_add(s, 3.0);
            let out = format_set(s as *const crate::set::SetHeader, 1);
            assert_eq!(out, "Set(3) { 1, 2, 3 }");
        }
    }

    #[test]
    fn deep_nesting_collapses_to_type_label() {
        unsafe {
            // Past the inspect depth limit, Node prints `[Map]` / `[Set]`, but
            // an empty one as at any depth.
            let m = crate::map::js_map_alloc(1);
            assert_eq!(format_map(m, 99), "Map(0) {}");
            let m = crate::map::js_map_set(m, 1.0, 2.0);
            assert_eq!(format_map(m, 99), "[Map]");
            let s = crate::set::js_set_alloc(1);
            assert_eq!(format_set(s, 99), "Set(0) {}");
            let s = crate::set::js_set_add(s, 1.0);
            assert_eq!(format_set(s, 99), "[Set]");
        }
    }
}
