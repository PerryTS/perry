//! `util.inspect` / `console.log` formatting for the collection types that
//! the generic object/array formatter can't render from a keys array: `Map`,
//! `Set`, `Promise`, `Date` and `RegExp`. Node prints these as `Map(2) { 'a' => 1 }`,
//! `Set(3) { 1, 2, 3 }`, and `/ab+c/gi` respectively — see #800.
//!
//! Kept in a sibling submodule so the (already ~2000-line) parent
//! `formatting.rs` stays under the file-size gate. Reaches back into the
//! parent for `format_jsvalue` and the circular-reference bookkeeping via
//! `super::`.

use super::colors::{special, styled};
use super::format_jsvalue;
use super::value_repr::more_items_label;
use crate::gc::RuntimeHandle;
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

/// Whether `value` has an own property that prints: any under `showHidden`.
pub(super) unsafe fn has_shown_key(value: &RuntimeHandle<'_>) -> bool {
    let names = if super::inspect_settings().show_hidden {
        let names = crate::object::js_object_get_own_property_names(value.get_nanbox_f64());
        crate::value::js_nanbox_get_pointer(names) as *const crate::array::ArrayHeader
    } else {
        crate::object::js_object_keys_value(value.get_nanbox_f64()).cast_const()
    };
    crate::array::js_array_length(names) > 0 || super::boxed_primitives::has_shown_symbol(value)
}

/// The Map or Set that `container` roots, with `size` members: `entry` gives
/// the member at a raw index, `Some(None)` where one was deleted.
///
/// A member's inspect hook can move the container or change it, so `entry`
/// reads it through the root at each step. As in Node, at most the `size`
/// members it began with are shown, or a hook that adds one on each call would
/// never end the walk.
unsafe fn format_collection(
    container: &RuntimeHandle<'_>,
    builtin: &str,
    size: usize,
    depth: usize,
    entry: impl Fn(usize) -> Option<Option<String>>,
) -> String {
    let count = format!("({size})");
    let name = super::tag::builtin_name(container, builtin, &count)
        .unwrap_or_else(|| format!("{builtin}{count}"));
    if super::past_depth(depth) && (size > 0 || has_shown_key(container)) {
        return special(super::tag::name_past_depth(container, builtin));
    }
    let (shown, rest) = super::settings::shown_items(size);
    let mut parts: Vec<String> = Vec::with_capacity(shown);
    let mut i = 0;
    while parts.len() < shown
        && let Some(member) = entry(i)
    {
        i += 1;
        parts.extend(member);
    }
    parts.extend(more_items_label(rest));
    parts.extend(super::own_entries(container, depth));
    if parts.is_empty() {
        return format!("{name} {{}}");
    }
    super::props_body(name, parts, depth, 2)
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
    let scope = crate::gc::RuntimeHandleScope::new();
    let map = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(map as i64));
    format_collection(&map, "Map", size, depth, |i| {
        let live = crate::value::js_nanbox_get_pointer(map.get_nanbox_f64())
            as *const crate::map::MapHeader;
        // The indices run to `used`, past `size`: a deleted entry keeps its slot.
        if (*live).entries.is_null() || i >= crate::map::map_used_entries(live) as usize {
            return None;
        }
        let slot = (*live).entries.add(i * 2);
        let (key, value) = (*slot, *slot.add(1));
        if key.to_bits() == crate::map::MAP_HOLE_KEY_BITS {
            return Some(None);
        }
        let scope = crate::gc::RuntimeHandleScope::new();
        let value = scope.root_nanbox_f64(value);
        let mut entry = format_member(key, depth);
        entry.push_str(" => ");
        entry.push_str(&format_member(value.get_nanbox_f64(), depth));
        Some(Some(entry))
    })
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
    let scope = crate::gc::RuntimeHandleScope::new();
    let set = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(set as i64));
    format_collection(&set, "Set", size, depth, |i| {
        let live = crate::value::js_nanbox_get_pointer(set.get_nanbox_f64())
            as *const crate::set::SetHeader;
        // Bounded as in `format_map`.
        if (*live).elements.is_null() || i >= crate::set::set_used_entries(live) as usize {
            return None;
        }
        let value = *(*live).elements.add(i);
        let is_hole = value.to_bits() == crate::set::SET_HOLE_VALUE_BITS;
        Some((!is_hole).then(|| format_member(value, depth)))
    })
}

/// Render `owner`, whose state is in the cell `promise`: itself, or the cell
/// behind an instance of a subclass.
///
/// # Safety
/// `promise` is the live cell of `owner`.
pub(super) unsafe fn format_promise(
    owner: f64,
    promise: *const crate::promise::Promise,
    depth: usize,
) -> String {
    let addr = crate::value::js_nanbox_get_pointer(owner) as usize;
    if let Err(back_edge) = super::circular::enter(addr) {
        return back_edge;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let owner = scope.root_nanbox_f64(owner);
    let (is_rejected, settled) = match (*promise).state {
        crate::promise::PromiseState::Pending => (false, None),
        crate::promise::PromiseState::Fulfilled => (false, Some((*promise).value)),
        crate::promise::PromiseState::Rejected => (true, Some((*promise).reason)),
    };
    let settled = settled.map(|value| scope.root_nanbox_f64(value));
    if super::past_depth(depth) {
        return super::circular::finish(special(super::tag::name_past_depth(&owner, "Promise")));
    }
    let name = super::tag::builtin_name(&owner, "Promise", "");
    let state = match settled {
        None => special("<pending>"),
        Some(value) => {
            let text = super::format_jsvalue_for_json(value.get_nanbox_f64(), depth + 1);
            if is_rejected {
                format!("{} {text}", special("<rejected>"))
            } else {
                text
            }
        }
    };
    let mut parts = vec![state];
    parts.extend(super::own_entries(&owner, depth));
    let name = name.unwrap_or_else(|| "Promise".to_string());
    super::circular::finish(super::props_body(name, parts, depth, 2))
}

/// A Date or RegExp, whose `text` stands before its own properties.
pub(super) unsafe fn format_leaf(
    value: &RuntimeHandle<'_>,
    builtin: &str,
    text: &str,
    depth: usize,
) -> String {
    let base = match super::tag::builtin_name(value, builtin, "") {
        Some(name) if name != builtin => format!("{name} {text}"),
        _ => text.to_string(),
    };
    let is_date = builtin == "Date";
    if !has_shown_key(value) || !is_date && super::past_depth(depth) {
        return styled(base, if is_date { "date" } else { "regexp" });
    }
    let addr = crate::value::js_nanbox_get_pointer(value.get_nanbox_f64()) as usize;
    if let Err(back_edge) = super::circular::enter(addr) {
        return back_edge;
    }
    if super::past_depth(depth) {
        return super::circular::finish(special(super::tag::name_past_depth(value, builtin)));
    }
    let base = if is_date {
        base
    } else {
        styled(base, "regexp")
    };
    let parts = super::own_entries(value, depth);
    super::circular::finish(super::props_body(base, parts, depth, 1))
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
pub(super) unsafe fn format_regexp(re: *const crate::regex::RegExpHeader, depth: usize) -> String {
    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(re as i64));
    let source = read_string_header(crate::regex::js_regexp_get_source(re));
    let flags = read_string_header(crate::regex::original_flags(re));
    let source = if source.is_empty() {
        "(?:)".to_string()
    } else {
        source
    };
    format_leaf(&value, "RegExp", &format!("/{source}/{flags}"), depth)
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
