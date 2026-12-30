//! Homogeneous-array shape templates for `JSON.stringify`.
//!
//! When every element of an array shares the same `keys_array` pointer (same
//! shape), the key portion of each field can be pre-formatted once and reused
//! across every element. This module owns that template: its cache
//! (`SHAPE_CACHE`), the builder, and the per-element emitter. Split out of
//! `stringify.rs` to keep that file under the 2000-line lint gate.
//!
//! The single invariant everything here turns on: `keys_len` is the LOGICAL
//! property count and `field_count` is PHYSICAL (capped at the object's inline
//! slot allocation). Slots at or above `max(field_count, INLINE_SLOT_FLOOR)`
//! live in overflow storage, so they must be read through
//! `js_object_get_field`, never off the inline `fields_ptr` (#7264).

use super::stringify::{
    ToJson, arm_to_json_result_guard, is_closure_value, is_symbol_value, object_get_to_json,
    stringify_value_depth,
};
use super::*;
use crate::{JSValue, StringHeader};

/// Cached shape template for a homogeneous array of objects.
pub(crate) struct ShapeTemplate {
    /// The shape identity: the shared `keys_array` of every element that
    /// matches this template. A **GC-managed pointer**, visited (marked and
    /// rewritten) by `json::scan_parse_roots_mut` — see `SHAPE_CACHE`.
    ///
    /// `Cell`, not a bare pointer, and the choice is load-bearing rather than
    /// stylistic. `try_emit_shape_element` holds `&ShapeTemplate` across
    /// `stringify_value_depth`, which can run a user `toJSON` and therefore a
    /// collection that rewrites this slot. A plain field behind a shared
    /// reference is `noalias` + immutable to LLVM, so the read after the call
    /// could legally be folded into the read before it — the fix would compile
    /// away. `Cell`'s `UnsafeCell` withdraws exactly that permission.
    pub(crate) keys_arr: std::cell::Cell<*mut crate::ArrayHeader>,
    pub(crate) prefixes: Vec<String>,
    pub(crate) shape_fields: u32,
    /// True when element 0's fields are all primitives (no POINTER_TAG /
    /// UNDEFINED). Lets the emit path skip its per-element pre-scan.
    pub(crate) primitive_only: bool,
    /// Initial fields are primitives plus ordinary arrays. A per-element
    /// validation still proves that array contents cannot invoke callbacks.
    pub(crate) data_record_candidate: bool,
    /// The shared keys array contains neither `toJSON` nor a native marker
    /// that can expose a `toJSON` surface. Built once for all matching rows.
    pub(crate) own_keys_exclude_to_json: bool,
}

/// Look up (or build & insert) the shape template for an object. Returns
/// `None` if the object isn't templatable (no keys array, too many fields,
/// malformed key strings) or if the cache is full and missed.
///
/// Returns a raw pointer because lifetimes can't survive the TLS borrow.
/// The pointer stays valid until the call ends (`stringify_exit`) — within one
/// stringify traversal we only `push`, and
/// `Box`'s heap address is stable across `Vec` growth.
#[inline]
pub(crate) unsafe fn shape_template_for(obj_ptr: *const u8) -> Option<*const ShapeTemplate> {
    let obj = obj_ptr as *const crate::ObjectHeader;
    let keys_arr_view = crate::object::object_keys(obj);
    if crate::object::overflow::is_table(keys_arr_view.arr()) {
        return None;
    }
    let keys_arr = keys_arr_view.arr();
    if keys_arr.is_null() {
        return None;
    }

    // Fast path: linear scan from the back — recently-used entries
    // cluster there for typical traversal orders (shape A's elements
    // recurse into shape B repeatedly).
    //
    // #7268: the cache key is read out of the `Cell` rather than stored
    // alongside the template, so there is one copy of this pointer per entry: one copy
    // cannot drift from itself, and is one less slot for a root scanner to miss.
    let hit = with_shape_cache_frame(|frame| {
        for template in frame.iter().rev() {
            // A template is one key LIST: the array and the count. Lists on
            // one growth chain share an array (see `ObjectKeys`).
            if template.keys_arr.get() == keys_arr && template.shape_fields == keys_arr_view.count()
            {
                return Some(&**template as *const ShapeTemplate);
            }
        }
        None
    });
    if hit.is_some() {
        return hit;
    }
    if with_shape_cache_frame(|frame| frame.len() >= SHAPE_CACHE_CAP) {
        return None;
    }

    // Miss — build, insert, return raw pointer to the boxed template. The
    // build runs OUTSIDE the cache borrow: it allocates and can recurse.
    let elem_bits = make_pointer_bits(obj_ptr);
    let template = build_shape_prefix_template(elem_bits)?;
    with_shape_cache_frame(|frame| {
        // Re-check the cap after the build (a recursive call during the build
        // could have filled the frame).
        if frame.len() >= SHAPE_CACHE_CAP {
            return None;
        }
        frame.push(Box::pin(template));
        Some(&**frame.last().unwrap() as *const ShapeTemplate)
    })
}

/// Build a per-shape key-prefix template for a homogeneous array of objects.
///
/// When every element of an array shares the same `keys_array` pointer (same
/// shape), we can pre-format the key portion of each field once and reuse it
/// across every element — turning the per-field key lookup (load key f64,
/// extract pointer, `str_from_header`, 3 `push`/`push_str` calls) into a
/// single `push_str` of a cached prefix.
///
/// Prefix layout for N fields with keys k0..kN-1:
///   `prefixes[0]   = "{\"k0\":"`        (opening brace fused with first key)
///   `prefixes[f>0] = ",\"kf\":"`        (comma fused with key)
/// Close with `}`. This compresses ~7 per-field write ops down to ~2.
///
/// Returns `None` when the first element isn't a regular object, the keys
/// array is invalid, or any key string is malformed — callers fall back to
/// the generic slow path in that case.
pub(crate) unsafe fn build_shape_prefix_template(first_elem_bits: u64) -> Option<ShapeTemplate> {
    let tag = first_elem_bits & 0xFFFF_0000_0000_0000;
    let first_ptr = if tag == POINTER_TAG {
        (first_elem_bits & POINTER_MASK) as *const u8
    } else {
        return None;
    };
    // Issue #639: Buffer / Uint8Array have no GcHeader, so `gc_obj_type`
    // would read 8 bytes before the BufferHeader (unrelated memory) and
    // could randomly return GC_TYPE_OBJECT. Bail to the per-element
    // slow path which dispatches via `is_registered_buffer`.
    if crate::buffer::is_registered_buffer(first_ptr as usize) {
        return None;
    }
    if crate::gc_type_is_not_object!(gc_obj_type(first_ptr)) {
        return None;
    }
    let obj = first_ptr as *const crate::ObjectHeader;
    // A non-zero `class_id` means this object may resolve `toJSON` (or other
    // serialization-affecting methods) on its prototype / class vtable — which
    // the prefix-template emit path can't see (it only inspects own fields).
    // Bail to the per-element slow path (`stringify_object_inner`), which
    // probes the prototype chain via `object_get_to_json`. Plain data object
    // literals and `JSON.parse` output carry `class_id == 0`, so the
    // array-of-objects fast path is unaffected for them. (#321 — a homogeneous
    // array of `class { toJSON() {…} }` instances must honour the prototype
    // `toJSON`.)
    if !super::stringify_tojson_probe::object_is_plain_record(obj) {
        return None;
    }
    // #6519: a URL instance is a class_id-0 object but must serialize as its
    // `href` string (handled by `stringify_object_inner`'s URL branch), never
    // as a templated dump of its 12 internal fields (which would also walk the
    // `searchParams` back-reference and throw). Bail so an array whose first
    // element is a URL routes every element through the per-element slow path.
    if crate::object::url_layout::is_url_object_shape(obj as *mut crate::ObjectHeader) {
        return None;
    }
    let keys_arr_view = crate::object::object_keys(obj);
    // Templates read fields by key position: a layout with its own storage
    // slots, or an ordered overflow table, keeps the general walker.
    if crate::object::overflow::is_table(keys_arr_view.arr())
        || crate::object::key_attrs::keys_have_slots(keys_arr_view.arr(), keys_arr_view.count())
    {
        return None;
    }
    let keys_arr = keys_arr_view.arr();
    if keys_arr.is_null() {
        return None;
    }
    let shape_fields = keys_arr_view.count();
    crate::object::key_attrs::debug_assert_positional(keys_arr, shape_fields);
    if shape_fields == 0 || shape_fields > 32 {
        return None;
    }
    // #2438: array-index keys must enumerate first in ascending numeric order,
    // which the insertion-ordered prefix template can't express. Bail to the
    // generic slow path (`stringify_object_inner`), which reorders per spec.
    if crate::object::keys_contain_array_index(keys_arr_view) {
        return None;
    }
    // `keys_len` is authoritative — it is the LOGICAL property count, and the
    // only field that agrees with `Object.keys` / the slow object path.
    // `field_count` is a PHYSICAL count: it never exceeds the object's inline
    // slot allocation, so it under-counts any object grown past
    // `INLINE_SLOT_FLOOR` by name (`js_object_set_field_by_name` parks slots
    // ≥ `max(field_count, INLINE_SLOT_FLOOR)` in overflow storage and leaves
    // `field_count` pinned at the floor). `JSON.parse`'s tape materializer is
    // exactly that shape: it allocates with `js_object_alloc(0, 0)` and adds
    // every property by name, so a 6-key record reports `field_count == 4`.
    //
    // The old `min(keys_len, field_count)` therefore truncated EVERY element of
    // a homogeneous array to the first `INLINE_SLOT_FLOOR` properties with no
    // diagnostic — silent data loss in `JSON.stringify(JSON.parse(x))` (#7264).
    // Latent since the template landed (v0.5.65); exposed for ordinary
    // 5–8-field records when #6712 lowered `INLINE_SLOT_FLOOR` from 8 to 4
    // (#7916 then lowered it again to 2, which is why this must never go back
    // to reading `field_count`).
    //
    // `min` was never needed for the opposite skew either: a pre-sized object
    // (`js_object_alloc(0, 8)` holding 2 real keys) has `field_count > keys_len`,
    // and `keys_len` already stops at the last real key. Slots at or above the
    // inline limit are read through `template_field_bits`, which routes them to
    // `js_object_get_field`'s overflow fallback.
    let keys_elements =
        crate::array::array_elements_ptr(keys_arr as *const crate::ArrayHeader) as *const f64;
    let mut prefixes: Vec<String> = Vec::with_capacity(shape_fields as usize);
    let mut key_sso = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    let mut own_keys_exclude_to_json = true;
    for f in 0..shape_fields {
        let key_bits = (*keys_elements.add(f as usize)).to_bits();
        // A tombstoned key slot (#9029, flag-gated deletes): the hole's bits
        // are NOT a string header — the untagged-else below would deref them.
        // Holed shapes take the generic slow path, which skips holes; the
        // squeeze that removes them keeps the array's identity, so no stale
        // template can outlive the holes it declined to cache.
        if key_bits == crate::value::TAG_HOLE {
            return None;
        }
        let key_bytes =
            crate::string::js_string_key_bytes(JSValue::from_bits(key_bits), &mut key_sso)?;
        own_keys_exclude_to_json &=
            !super::stringify_tojson_probe::key_bytes_may_carry_to_json(key_bytes);
        let key_str = std::str::from_utf8(key_bytes).ok()?;
        let needs_escape = key_str.bytes().any(|b| b == b'"' || b == b'\\' || b < 0x20);
        let mut prefix = String::with_capacity(key_str.len() + 4);
        prefix.push(if f == 0 { '{' } else { ',' });
        if needs_escape {
            write_escaped_string(&mut prefix, key_str);
        } else {
            prefix.push('"');
            prefix.push_str(key_str);
            prefix.push('"');
        }
        prefix.push(':');
        prefixes.push(prefix);
    }

    // Sample first element to decide whether every field slot is already
    // a primitive (number/bool/null/string). When true, per-element emit
    // can skip the undefined/closure pre-scan.
    let mut primitive_only = true;
    for f in 0..shape_fields {
        let fb = template_field_bits(obj, f);
        if fb == TAG_UNDEFINED || (fb & 0xFFFF_0000_0000_0000) == POINTER_TAG {
            primitive_only = false;
            break;
        }
    }

    Some(ShapeTemplate {
        keys_arr: std::cell::Cell::new(keys_arr),
        prefixes,
        shape_fields,
        primitive_only,
        data_record_candidate: super::stringify_data_record::template_candidate(obj, shape_fields),
        own_keys_exclude_to_json,
    })
}

/// Physical inline-slot limit of `obj` — the number of field slots the
/// allocator actually reserved. Mirrors `stringify_object_inner`'s
/// `alloc_limit` and every other access path (`object/alloc.rs`); slots at or
/// above it live in overflow storage, not in the inline region.
#[inline]
unsafe fn object_alloc_limit(obj: *const crate::ObjectHeader) -> u32 {
    crate::object::object_inline_capacity(obj)
}

/// Read shape-template field slot `f` of `obj`: inline when it fits in the
/// physical allocation, overflow storage otherwise.
///
/// Reading `fields_ptr[f]` unconditionally is only correct while
/// `shape_fields <= alloc_limit`. It is not: a `JSON.parse` tape object is
/// allocated with `field_count = 0` and grown by name, so a 6-key record has
/// 4 inline slots and 2 overflow slots. Blind inline reads dropped those two
/// on every element of an array (#7264); worse, reading past the allocation
/// would walk into the adjacent arena object.
#[inline]
unsafe fn template_field_bits(obj: *const crate::ObjectHeader, f: u32) -> u64 {
    if f < object_alloc_limit(obj) {
        let fields_ptr =
            // A1_UNPROVEN: record-first: no proof of the object form at this slot read (kind-A/B question for S0f).
            crate::meta_slots_of!(crate::meta_obj_runtime_born!(obj as *mut _)) as *const f64;
        (*fields_ptr.add(f as usize)).to_bits()
    } else {
        crate::object::js_object_get_field(obj, f).bits()
    }
}

/// Record field `f`'s property name (from the shape template's shared
/// `keys_arr`) as the pending `toJSON` key before recursing into that field
/// (#5909). Mirrors the key decode in `build_shape_prefix_template`.
#[inline]
unsafe fn set_to_json_key_for_template_field(keys_arr: *mut crate::ArrayHeader, f: usize) {
    // #7268: `keys_arr` is passed in from the caller's ROOTED handle, freshly
    // read, not the copy in `template.keys_arr` captured before `stringify_value_depth` ran
    // a user `toJSON`. This function dereferences it (`str_from_header` on
    // each key), so a stale value is a read of retired from-space, not merely a
    // wrong identity.
    if keys_arr.is_null() {
        set_to_json_key_str("");
        return;
    }
    let keys_elements =
        crate::array::array_elements_ptr(keys_arr as *const crate::ArrayHeader) as *const f64;
    let key_bits = (*keys_elements.add(f)).to_bits();
    let mut key_sso = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    let key_str = crate::string::js_string_key_bytes(JSValue::from_bits(key_bits), &mut key_sso)
        .and_then(|bytes| std::str::from_utf8(bytes).ok())
        .unwrap_or("");
    set_to_json_key_str(key_str);
}

/// End the element that starts at `start`. Without its first member it starts
/// with the comma of the next one, or is empty.
#[inline]
fn close_element(buf: &mut String, start: usize) {
    match buf.as_bytes().get(start) {
        Some(b'{') => {}
        Some(_) => buf.replace_range(start..=start, "{"),
        None => buf.push('{'),
    }
    buf.push('}');
}

/// Write the heap-valued field `f` of an element, its prefix already in `buf` from
/// `start` on. A plain object that no `toJSON` can reach is walked at once, as in
/// the member loop of an object. For any other value SerializeJSONProperty step 2
/// comes first, and a result without a JSON text takes the prefix out again.
///
/// # Safety
/// `keys` is the template's live key list. Runs user code.
#[inline(never)]
unsafe fn emit_reference_field(
    keys: *mut crate::ArrayHeader,
    f: usize,
    value: f64,
    start: usize,
    buf: &mut String,
    depth: u32,
) {
    let mut proof = false;
    if let Some((ptr, member)) =
        super::stringify_tojson_probe::plain_object_member(value.to_bits(), &mut proof)
    {
        super::stringify_object::stringify_object_walk(
            ptr,
            buf,
            depth,
            true,
            Some(member),
            &mut proof,
        );
        return;
    }
    set_to_json_key_for_template_field(keys, f);
    let Some(value) = super::stringify_object::resolve_member(value) else {
        buf.truncate(start);
        return;
    };
    stringify_value_depth(value, TYPE_UNKNOWN, buf, depth);
    end_to_json_verdict();
}

/// The field at position `at` of the element, which user code gave another shape:
/// what its getter returns when it has one now, else its value. A key that was
/// deleted and added again is at another position than its slot.
///
/// # Safety
/// `elem` roots a live object with a key at `at`. Runs user code.
#[cold]
#[inline(never)]
unsafe fn field_or_getter(elem: &crate::gc::RuntimeHandle<'_>, at: usize) -> u64 {
    let key = elem.with_const_ptr(|obj: *const crate::ObjectHeader| {
        (crate::object::key_attrs::object_summary(obj) & crate::object::key_attrs::SUMMARY_ACCESSOR
            != 0)
            .then(|| f64::from_bits(crate::object::object_keys(obj).get(at as u32).bits()))
    });
    key.and_then(|key| elem.with_const_ptr(|obj| crate::object::json_object_getter_value(obj, key)))
        .map_or_else(
            || {
                elem.with_const_ptr(|obj| {
                    crate::object::field_get_set::js_object_get_key_field(obj, at as u32).bits()
                })
            },
            f64::to_bits,
        )
}

/// Fast emission path for an object element that matches the cached shape
/// template. Returns `true` when the element was emitted via the template;
/// `false` when the element diverges (different shape, skippable field, or
/// has a `toJSON` that must produce the replacement value). On `false` the
/// buffer is unchanged — the caller is responsible for falling back.
pub(crate) unsafe fn try_emit_shape_element(
    elem_bits: u64,
    template: &ShapeTemplate,
    buf: &mut String,
    depth: u32,
    array_index_key: Option<usize>,
    data_record_global_proof: &mut bool,
) -> bool {
    let tag = elem_bits & 0xFFFF_0000_0000_0000;
    let elem_ptr = if tag == POINTER_TAG {
        (elem_bits & POINTER_MASK) as *const u8
    } else {
        return false;
    };
    if crate::gc_type_is_not_object!(gc_obj_type(elem_ptr)) {
        return false;
    }
    // A later element can share the template's keys while carrying its own
    // getter or non-enumerable descriptor. Raw field slots cannot implement
    // either behavior. Decline before output so the generic object traversal
    // performs the required property reads and enumerable filtering.
    let header = crate::gc::header_from_trusted_user_ptr(elem_ptr);
    if (*header)._reserved & crate::gc::OBJ_FLAG_HAS_DESCRIPTORS != 0 {
        return false;
    }
    let obj = elem_ptr as *const crate::ObjectHeader;
    let Some((keys_arr, live_inline_slots)) = crate::object::object_keys_and_live_slots(obj) else {
        return false;
    };
    if keys_arr.arr() != template.keys_arr.get() || keys_arr.count() != template.shape_fields {
        return false;
    }
    crate::object::key_attrs::debug_assert_positional(keys_arr.arr(), keys_arr.count());

    if template.data_record_candidate && !*data_record_global_proof {
        *data_record_global_proof =
            super::stringify_tojson_probe::data_record_global_to_json_absent_without_gc();
    }
    if template.data_record_candidate
        && super::stringify_data_record::try_emit_with_live(
            obj,
            template,
            buf,
            depth,
            live_inline_slots,
            *data_record_global_proof,
        )
    {
        return true;
    }

    // The emit loops below read own fields only. An element can still inherit
    // a `toJSON` — from `Object.prototype`, its class (the template vetted only
    // element 0's), or an explicit `Object.setPrototypeOf` — and then it must
    // take the per-element walk, which probes (#10529). The stringify-wide
    // half of that proof is the same one the data-record emitter reuses.
    let global_to_json_absent = *data_record_global_proof
        || super::stringify_tojson_probe::data_record_global_to_json_absent_without_gc();

    // Everything below can recurse into a user callback. A callback can
    // mutate Object.prototype.toJSON, so the next data record must establish
    // a fresh stringify-wide proof before it emits raw fields.
    *data_record_global_proof = false;
    if !global_to_json_absent
        || !super::stringify_tojson_probe::object_is_plain_record(obj)
        || crate::object::prototype_chain::object_static_prototype_is_linked(obj as usize)
    {
        return false;
    }

    // ★ #7268: ROOT THE ELEMENT. The emit loops below call
    // `stringify_value_depth` for every pointer-valued field, and that can run
    // a user `toJSON` — allocating, reaching a safepoint, and taking an
    // evacuating minor with it. `elem_ptr` is a bare Rust local: no shadow
    // slot, no temp root, no registered scanner, and production resolves the
    // conservative native-stack scan to `SkipDisabled`. So a later `fields_ptr.add(f)` in the
    // SAME loop would read a forwarded or swept address.
    //
    // `stringify_object_inner` (json/stringify.rs) does the same: a handle and a re-derivation
    // on every access.
    let scope = crate::gc::RuntimeHandleScope::new();
    let elem_handle = scope.root_raw_const_ptr(elem_ptr);

    // ★ #7268, second holder: the TEMPLATE'S OWN `keys_arr`.
    //
    // Rooting the shape cache is not sufficient, because not every template
    // lives in the cache: `stringify_array_depth` builds one into a plain
    // `Option<ShapeTemplate>` Rust local and holds it across the whole element
    // loop. That local is invisible to every scanner. Rooting the pointer HERE
    // covers both holders with one mechanism, and writing the refreshed address
    // back into the `Cell` keeps whichever holder owns this template correct
    // for the next element too.
    //
    // `set_to_json_key_for_template_field` reads the property-name strings out
    // of this array AFTER `stringify_value_depth` has run — that read is the
    // one that dereferences retired from-space.
    let keys_handle = scope.root_raw_mut_ptr(template.keys_arr.get());
    let cur_keys = || {
        let keys = keys_handle.get_raw_mut_ptr::<crate::ArrayHeader>();
        template.keys_arr.set(keys);
        keys
    };

    let shape_fields = template.shape_fields;
    let prefixes = template.prefixes.as_slice();
    // Per ELEMENT, not per template: two objects can share a `keys_array`
    // (same shape) while one was pre-sized and the other grown by name, so the
    // inline/overflow split has to be re-derived from this element's own
    // header. Still hoisted out of the emit loops — the common case is
    // `shape_fields <= alloc_limit` and the branch is never taken. Hoisting it
    // stays sound across a collection because it is a COUNT, not an address:
    // `field_count` is copied verbatim when the object moves.
    // The shape probe above resolved this bound for the same receiver, and
    // nothing between it and here can allocate or change the shape.
    let alloc_limit = crate::object::object_inline_capacity(obj);
    let field_bits_at = |f: usize| -> u64 {
        // Re-derived per access, deliberately: a `fields_ptr` hoisted above the loop is exactly
        // the address a `toJSON` in an earlier field invalidates.
        let obj = elem_handle.get_raw_const_ptr::<crate::ObjectHeader>();
        if (f as u32) < alloc_limit {
            let fields_ptr =
                // A1_UNPROVEN: record-first: no proof of the object form at this slot read (kind-A/B question for S0f).
                crate::meta_slots_of!(crate::meta_obj_runtime_born!(obj as *mut _)) as *const f64;
            (*fields_ptr.add(f)).to_bits()
        } else {
            crate::object::js_object_get_field(obj, f as u32).bits()
        }
    };

    // A field's user code (its `toJSON`, a getter below it) can delete a
    // later sibling of this element. Once the element's keys are no longer
    // the template's, each template key is read where it is now and a deleted
    // one is left out (`member_position`).
    let moved_now = || {
        elem_handle.with_const_ptr(|obj: *const crate::ObjectHeader| {
            super::member_position::keys_if_moved(
                obj,
                crate::object::keys_array_dense_slots(cur_keys()).0,
            )
        })
    };
    let position = |f: usize, moved: Option<(crate::object::KeySlots, usize)>| -> Option<usize> {
        match moved {
            None => Some(f),
            Some(now) => {
                let key = (*crate::object::keys_array_dense_slots(cur_keys()).0.add(f)).to_bits();
                super::member_position::member_position_now(now, key, f as u32)
                    .map(|at| at as usize)
            }
        }
    };
    let mut moved = None;

    // Whether the element has another shape than it had: user code gave a member
    // a getter, or deleted or added one. With the same shape every position holds.
    let shape_now =
        || elem_handle.with_const_ptr(|obj: *const crate::ObjectHeader| (*obj).shape_word());
    let mut reshaped = false;

    // Where the element starts. The first prefix opens the object, and each
    // other one starts with a comma, so a first member that is left out leaves
    // a comma here (`close_element`).
    let save_pos = buf.len();
    // The shape before the first field that can run user code, or 0.
    let first_shape = std::cell::Cell::new(0);
    let before_call = || {
        if first_shape.get() == 0 {
            first_shape.set(shape_now());
            // The element had a shape record on entry, and no layout id is 0.
            debug_assert_ne!(first_shape.get(), 0);
        }
    };
    let reshaped_now = || shape_now() != first_shape.get();

    // Primitive-only fast path (common case for JSON.parse output): skip
    // the undefined/closure pre-scan and trust that the sampled element 0
    // was representative. The emit loop handles stray POINTER_TAG values
    // via `stringify_value_depth`; a stray UNDEFINED / closure / symbol is
    // rare enough that we save `buf.len()` pre-emit and roll back on
    // detection.
    if template.primitive_only {
        let mut called_out = false;
        for (f, prefix) in prefixes.iter().enumerate().take(shape_fields as usize) {
            let Some(at) = position(f, moved) else {
                continue;
            };
            let fb = if reshaped {
                let bits = field_or_getter(&elem_handle, at);
                moved = moved_now();
                bits
            } else {
                field_bits_at(at)
            };
            let field_val = f64::from_bits(fb);
            // UNDEFINED desyncs comma placement → roll back and let the
            // slow object path emit this element correctly.
            // Once a member's user code ran, the element is not written again:
            // such a member is left out here.
            if fb == TAG_UNDEFINED {
                if called_out {
                    continue;
                }
                buf.truncate(save_pos);
                return false;
            }
            // Same for a function- or symbol-valued property: SerializeJSONObject
            // OMITS the key entirely, and this loop would emit `"k":null` (the
            // `stringify_value_depth` rendering of a closure) with the key
            // prefix already written. Element 0 having been all-primitives says
            // nothing about element N — the general path below pre-scans for
            // exactly this and bails; the fast path did not, so a later element
            // that took a function value rendered a spurious `null` member.
            if (fb & 0xFFFF_0000_0000_0000) == POINTER_TAG
                && (is_closure_value(fb) || is_symbol_value(fb))
            {
                if called_out {
                    continue;
                }
                buf.truncate(save_pos);
                return false;
            }
            buf.push_str(prefix);
            let vtag = fb & 0xFFFF_0000_0000_0000;
            if fb == TAG_NULL {
                buf.push_str("null");
            } else if fb == TAG_TRUE {
                buf.push_str("true");
            } else if fb == TAG_FALSE {
                buf.push_str("false");
            } else if crate::value::is_heap_string_bits(fb) {
                let str_ptr = (fb & POINTER_MASK) as *const StringHeader;
                if !write_heap_string(buf, str_ptr) {
                    buf.push_str("null");
                }
            } else if crate::value::is_short_tag_bits(fb) {
                if crate::value::is_growing_string_bits(fb) {
                    write_growing_string(buf, fb);
                    continue;
                }
                let jsval = JSValue::from_bits(fb);
                let mut scratch = [0u8; crate::value::SHORT_STRING_MAX_LEN];
                let n = jsval.short_string_to_buf(&mut scratch);
                if let Ok(s) = std::str::from_utf8(&scratch[..n]) {
                    write_escaped_string(buf, s);
                } else {
                    buf.push_str("null");
                }
            } else if crate::value::is_reference_bits(vtag) {
                before_call();
                let start = buf.len() - prefix.len();
                emit_reference_field(cur_keys(), f, field_val, start, buf, depth + 1);
                called_out = true;
                reshaped = reshaped_now();
                moved = if reshaped { moved_now() } else { None };
            } else {
                // A BigInt field reaches `serialize_bigint` via `write_number`,
                // which reads the pending `toJSON` key — record it first (#5909).
                if vtag == BIGINT_TAG {
                    before_call();
                    set_to_json_key_for_template_field(cur_keys(), f);
                    called_out = true;
                }
                write_number(buf, field_val);
                if vtag == BIGINT_TAG {
                    reshaped = reshaped_now();
                    moved = if reshaped { moved_now() } else { None };
                }
            }
        }
        if called_out {
            close_element(buf, save_pos);
        } else {
            buf.push('}');
        }
        // No callback ran, so the stringify-wide proof still holds for the
        // next element.
        *data_record_global_proof = !called_out;
        return true;
    }

    // General path: template contains (or may contain) pointer/undefined
    // fields. Pre-scan to honor JSON spec (skip undefined, skip closures,
    // respect toJSON).
    let mut has_pointer_fields = false;
    for f in 0..shape_fields as usize {
        let fb = field_bits_at(f);
        if fb == TAG_UNDEFINED {
            return false;
        }
        if (fb & 0xFFFF_0000_0000_0000) == POINTER_TAG {
            has_pointer_fields = true;
            if is_closure_value(fb) || is_symbol_value(fb) {
                return false;
            }
        }
    }
    if has_pointer_fields {
        // The element's own `toJSON` is the one reader of its array-index key:
        // every field below publishes its own key before its value can call
        // user code, and a declined element is republished by the caller. So
        // the index is formatted only here, not for every templated element.
        if let Some(index) = array_index_key {
            set_to_json_key_index(index);
        }
        // Through the handle: the pre-scan above is allocation-free today, but
        // `elem_ptr` is the pre-collection address and there is no reason for a
        // second name for this object to exist (#7268).
        // `Absent`: the fields below are read through `elem_handle`, which
        // the collector updates as it does the lookup's own root, and the
        // keys are checked again (the lookup can run a getter).
        if let ToJson::Called(to_json_val) =
            elem_handle.with_const_ptr::<crate::ObjectHeader, _>(|elem_handle_ptr| {
                object_get_to_json(elem_handle_ptr as *const u8)
            })
        {
            arm_to_json_result_guard(to_json_val);
            stringify_value_depth(to_json_val, TYPE_UNKNOWN, buf, depth + 1);
            end_to_json_verdict();
            return true;
        }
        moved = moved_now();
    }
    // The lookup of the element's own `toJSON` ran no user code: an element with a
    // getter is declined above, and one with a function by the pre-scan.
    let mut called_out = false;
    for (f, prefix) in prefixes.iter().enumerate().take(shape_fields as usize) {
        let Some(at) = position(f, moved) else {
            continue;
        };
        let fb = if reshaped {
            let bits = field_or_getter(&elem_handle, at);
            moved = moved_now();
            bits
        } else {
            field_bits_at(at)
        };
        if called_out && (fb == TAG_UNDEFINED || is_closure_value(fb) || is_symbol_value(fb)) {
            continue;
        }
        let field_val = f64::from_bits(fb);
        let vtag = fb & 0xFFFF_0000_0000_0000;
        buf.push_str(prefix);
        if fb == TAG_NULL {
            buf.push_str("null");
        } else if fb == TAG_TRUE {
            buf.push_str("true");
        } else if fb == TAG_FALSE {
            buf.push_str("false");
        } else if crate::value::is_heap_string_bits(fb) {
            let str_ptr = (fb & POINTER_MASK) as *const StringHeader;
            if !write_heap_string(buf, str_ptr) {
                buf.push_str("null");
            }
        } else if crate::value::is_short_tag_bits(fb) {
            if crate::value::is_growing_string_bits(fb) {
                write_growing_string(buf, fb);
                continue;
            }
            let jsval = JSValue::from_bits(fb);
            let mut scratch = [0u8; crate::value::SHORT_STRING_MAX_LEN];
            let n = jsval.short_string_to_buf(&mut scratch);
            if let Ok(s) = std::str::from_utf8(&scratch[..n]) {
                write_escaped_string(buf, s);
            } else {
                buf.push_str("null");
            }
        } else if crate::value::is_reference_bits(vtag) {
            before_call();
            let start = buf.len() - prefix.len();
            emit_reference_field(cur_keys(), f, field_val, start, buf, depth + 1);
            called_out = true;
            reshaped = reshaped_now();
            moved = if reshaped { moved_now() } else { None };
        } else {
            // A BigInt field reaches `serialize_bigint` via `write_number`,
            // which reads the pending `toJSON` key — record it first (#5909).
            if vtag == BIGINT_TAG {
                before_call();
                set_to_json_key_for_template_field(cur_keys(), f);
                called_out = true;
            }
            write_number(buf, field_val);
            if vtag == BIGINT_TAG {
                reshaped = reshaped_now();
                moved = if reshaped { moved_now() } else { None };
            }
        }
    }
    if called_out {
        close_element(buf, save_pos);
    } else {
        buf.push('}');
    }
    true
}

#[cfg(test)]
#[path = "stringify_shape_template_tests.rs"]
mod tests;
