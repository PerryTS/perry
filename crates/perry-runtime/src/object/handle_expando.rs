//! Native handles own an ordinary property bag through their existing
//! native payload record. Its shape entries carry attributes and accessor identity;
//! its slots carry data values and getter/setter pairs. The registered root
//! owner scanner traces that bag edge, and releasing its record drops it.

use super::descriptor_state::{
    PropertyAttrs, get_handle_accessor_descriptor, get_handle_property_attrs,
};
/// The error of a closed socket in the bag of its handle, which no reflection
/// names. The bag traces it, so it goes with the socket, cycles included.
pub const CLOSE_ERROR_KEY: &str = "#<perry:close-error>";

/// Store an arbitrary own property `name = value` on the handle `handle`.
/// Mirrors `closure_set_dynamic_prop`. The native owner traces its bag; a write barrier publishes it for
/// incremental and young marking.
pub fn handle_expando_set(handle: i64, name: &str, value: f64) {
    if handle == 0 {
        return;
    }
    let _no_move = crate::gc::GcSuppressScope::new();
    unsafe {
        let bag = handle_property_bag_ensure(handle);
        let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
        crate::object::object_ops::define_property_force_store_value(bag, key, value);
    }
}

/// Drop every expando property stored under `handle`.
///
/// Releasing or reusing an existing native payload drops its bag word. The
/// replacement record starts without a bag, so descriptor and data state
/// cannot cross handle generations.

pub fn handle_expando_clear(handle: i64) {
    if handle == 0 {
        return;
    }
    unsafe {
        super::class_handles::native_property_bag_access(handle, 1, 0);
    }
}

/// Read back an own property previously stored via `handle_expando_set`.
/// Returns `None` when no such property exists (caller falls through to its
/// `undefined` default). Mirrors `closure_get_own_dynamic_prop`.
///
/// #6363: an own property installed by `Object.defineProperty(handle, k, {get})`
/// has no stored value — the getter must run instead. This is the single choke
/// point every handle read funnels through (perry-stdlib's
/// `js_handle_property_dispatch` consults it after every typed property misses),
/// so resolving the accessor here makes `handle.accessorProp` work on every read
/// path at once.
pub fn handle_expando_get(handle: i64, name: &str) -> Option<f64> {
    if handle == 0 {
        return None;
    }
    // One owner-record probe answers both the accessor and the data read.
    let bag = handle_property_bag(handle);
    if bag.is_null() {
        return None;
    }
    let accessor = unsafe {
        crate::object::accessor_pair::own_accessor(bag as usize, name.as_bytes())
            .map(crate::object::accessor_pair::descriptor_from)
    };
    if let Some(acc) = accessor {
        if acc.get == 0 {
            // Setter-only accessor: reads yield `undefined`, they do NOT fall
            // through to a stale data value.
            return Some(f64::from_bits(crate::value::TAG_UNDEFINED));
        }
        let closure =
            (acc.get & crate::value::POINTER_MASK) as *const crate::closure::ClosureHeader;
        if closure.is_null() {
            return Some(f64::from_bits(crate::value::TAG_UNDEFINED));
        }
        return Some(crate::closure::js_closure_call0(
            closure,
            crate::closure::JsThis::from_f64(super::field_get_set::accessor_receiver_or(
                crate::value::js_nanbox_handle(handle),
            )),
        ));
    }
    unsafe { bag_data_get(bag, name) }
}

/// The stored data value for `name` in an owner's bag.
unsafe fn bag_data_get(bag: *mut super::ObjectHeader, name: &str) -> Option<f64> {
    let keys = crate::object::object_keys(bag);
    let slot =
        crate::object::keys_find_property_slot_by_bytes(keys, keys.count(), name.as_bytes())?;
    Some(crate::object::key_attrs::object_slot_data_f64(bag, slot))
}

/// The stored DATA value for `(handle, name)`, ignoring any accessor. Used by
/// `getOwnPropertyDescriptor` (which must report the descriptor without running
/// the getter) and by the accessor-aware [`handle_expando_get`] above.
pub(crate) fn handle_expando_data_get(handle: i64, name: &str) -> Option<f64> {
    unsafe {
        let bag = handle_property_bag(handle);
        if bag.is_null() {
            return None;
        }
        bag_data_get(bag, name)
    }
}

/// The accessor pair installed on `(handle, name)` by a `defineProperty`
/// accessor descriptor, if any.
pub(crate) fn handle_expando_accessor(
    handle: i64,
    name: &str,
) -> Option<super::descriptor_state::AccessorDescriptor> {
    if handle == 0 {
        return None;
    }
    get_handle_accessor_descriptor(handle as usize, name)
}

/// The attributes of the own expando `(handle, name)`. A plain
/// `handle.foo = v` write records no entry, so it defaults — like any ordinary
/// JS assignment — to `{writable, enumerable, configurable}: true`.
pub(crate) fn handle_expando_attrs(handle: i64, name: &str) -> PropertyAttrs {
    get_handle_property_attrs(handle as usize, name).unwrap_or(PropertyAttrs::new(true, true, true))
}

/// `[[Set]]` on an own property of `handle` that is no plain writable value:
/// a setter runs with the handle as its receiver; a read-only value and an
/// accessor without a setter refuse the write (`Some(false)`). `None`: the
/// write is the caller's to store.
pub(crate) fn handle_expando_special_set(handle: i64, name: &str, value: f64) -> Option<bool> {
    if !handle_expando_has(handle, name) {
        return None;
    }
    if let Some(accessor) = handle_expando_accessor(handle, name) {
        let setter =
            (accessor.set & crate::value::POINTER_MASK) as *const crate::closure::ClosureHeader;
        if setter.is_null() {
            return Some(false);
        }
        crate::closure::js_closure_call1(
            setter,
            crate::closure::JsThis::from_f64(crate::value::js_nanbox_handle(handle)),
            value,
        );
        return Some(true);
    }
    (!handle_expando_attrs(handle, name).writable()).then_some(false)
}

/// True when `name` is an own expando property of `handle` (data OR accessor).
pub(crate) fn handle_expando_has(handle: i64, name: &str) -> bool {
    handle_expando_data_get(handle, name).is_some()
}

/// Own expando property names of `handle`, in insertion order. When
/// `enumerable_only`, non-enumerable entries (a `defineProperty` default) are
/// filtered out — that is the `Object.keys` / `for-in` / spread surface;
/// `Object.getOwnPropertyNames` passes `false`.
pub(crate) fn handle_expando_own_keys(handle: i64, enumerable_only: bool) -> Vec<String> {
    let mut names = unsafe {
        super::descriptor_state::holder_key_names(handle_property_bag(handle), enumerable_only)
    };
    names.retain(|name| name != CLOSE_ERROR_KEY);
    names
}

/// Remove the own expando `(handle, name)` and its descriptor state. Returns
/// `false` when the property exists but is non-configurable (`[[Delete]]`
/// rejects it), `true` otherwise — the same contract as an ordinary object's
/// `[[Delete]]`, so `delete handle.absent` still reports `true`.
pub(crate) fn handle_expando_delete(handle: i64, name: &str) -> bool {
    let _no_move = crate::gc::GcSuppressScope::new();
    let bag = handle_property_bag(handle);
    if bag.is_null() {
        return true;
    }
    let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
    crate::object::js_object_delete_field(bag, key) != 0
}

/// Ordinary [[Get]] order for a native handle: an own property in the
/// handle's bag shadows every prototype member the typed handle dispatchers
/// answer (`res.writeHead = hook` must read back `hook`, not the intrinsic).
/// `None` when the bag has no such own property.
///
/// # Safety
/// `name_ptr` must point at `name_len` readable bytes (or be null).
pub unsafe fn handle_own_property_get(
    handle: i64,
    name_ptr: *const u8,
    name_len: usize,
) -> Option<f64> {
    if name_ptr.is_null() || name_len == 0 || !super::class_handles::native_property_bag_published()
    {
        return None;
    }
    let name = std::str::from_utf8(std::slice::from_raw_parts(name_ptr, name_len)).ok()?;
    handle_expando_get(handle, name)
}

/// True when the handle has at least one user-assigned expando property.
pub fn handle_expando_has_any(handle: i64) -> bool {
    let bag = handle_property_bag(handle);
    !bag.is_null() && unsafe { crate::object::object_keys(bag).count() != 0 }
}

/// Whether every property in `bag`, the bag of a native handle, holds its event
/// listeners. Any other name then reads from the handle's record or prototype.
///
/// # Safety
/// `bag` is a live object.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_handle_bag_holds_only_listeners(
    bag: *const super::ObjectHeader,
) -> i32 {
    let mut sso = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    // SAFETY: the caller's live object; nothing here allocates.
    unsafe {
        let keys = crate::object::object_keys(bag);
        (0..keys.count()).all(|index| {
            matches!(
                crate::string::js_string_key_bytes(keys.get(index), &mut sso),
                Some(b"_events" | b"_eventsCount" | b"_maxListeners")
            )
        }) as i32
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::TestNativeOwner;
    use super::*;

    #[test]
    fn set_get_roundtrip() {
        let native = TestNativeOwner::new();
        let h = native.handle();
        assert!(handle_expando_get(h, "colors").is_none());
        let v = f64::from_bits(0x7FFD_AAAA_BBBB_CCCC);
        handle_expando_set(h, "colors", v);
        assert_eq!(
            handle_expando_get(h, "colors").map(|x| x.to_bits()),
            Some(v.to_bits())
        );
        assert!(handle_expando_has_any(h));
        // cleanup
        handle_expando_clear(h);
    }

    #[test]
    fn the_error_of_a_closed_socket_is_no_property_of_it() {
        let native = TestNativeOwner::new();
        let h = native.handle();
        handle_expando_set(h, CLOSE_ERROR_KEY, 1.0);
        handle_expando_set(h, "a", 2.0);
        assert_eq!(handle_expando_get(h, CLOSE_ERROR_KEY), Some(1.0));
        assert_eq!(handle_expando_own_keys(h, false), vec!["a"]);
        assert_eq!(handle_expando_own_keys(h, true), vec!["a"]);
        handle_expando_clear(h);
    }

    #[test]
    fn clear_drops_all_props() {
        // #6710: a recycled handle id must not carry the prior owner's props.
        let native = TestNativeOwner::new();
        let h = native.handle();
        handle_expando_set(h, "a", f64::from_bits(0x7FFD_0000_0000_0011));
        handle_expando_set(h, "b", f64::from_bits(0x7FFD_0000_0000_0022));
        assert!(handle_expando_has_any(h));
        handle_expando_clear(h);
        assert!(
            !handle_expando_has_any(h),
            "clear must drop the owner entry"
        );
        assert!(handle_expando_get(h, "a").is_none());
        assert!(handle_expando_get(h, "b").is_none());
        // Clearing an absent id and the null id (0) are no-ops, not panics.
        handle_expando_clear(0x9_9999i64);
        handle_expando_clear(0);
    }

    #[test]
    fn clear_drops_handle_descriptors() {
        // #6710: a handle that received a `defineProperty` descriptor must also
        // have it cleared on recycle — exercises the HANDLE_HAS_DESCRIPTORS-gated
        // path in `clear_object_descriptors`.
        use super::super::descriptor_state::{
            PropertyAttrs, get_property_attrs, set_property_attrs,
        };
        let native = TestNativeOwner::new();
        let h = native.handle();
        set_property_attrs(
            h as usize,
            "d".to_string(),
            PropertyAttrs::new(false, true, true),
        );
        assert!(get_property_attrs(h as usize, "d").is_some());
        handle_expando_clear(h);
        assert!(
            get_property_attrs(h as usize, "d").is_none(),
            "clear must drop the handle's property descriptor"
        );
    }

    /// #6363: own keys come back in INSERTION order (`Object.keys(handle)` /
    /// `{...handle}` are ordered in JS), and a re-set of an existing key must
    /// update in place rather than move it to the back.
    #[test]
    fn own_keys_preserve_insertion_order() {
        let native = TestNativeOwner::new();
        let h = native.handle();
        for name in ["b", "a", "c"] {
            handle_expando_set(h, name, f64::from_bits(crate::value::TAG_TRUE));
        }
        handle_expando_set(h, "b", f64::from_bits(crate::value::TAG_FALSE));
        assert_eq!(handle_expando_own_keys(h, false), vec!["b", "a", "c"]);
        handle_expando_clear(h);
    }

    /// #6363: a `defineProperty` default descriptor is NON-enumerable, so it
    /// stays out of the `Object.keys` surface but is still an own property —
    /// and being non-configurable, `[[Delete]]` must reject it.
    #[test]
    fn non_enumerable_define_hides_from_keys_and_rejects_delete() {
        let native = TestNativeOwner::new();
        let h = native.handle();
        handle_expando_set(h, "vis", f64::from_bits(crate::value::TAG_TRUE));
        handle_expando_set(h, "hid", f64::from_bits(crate::value::TAG_TRUE));
        super::super::descriptor_state::set_property_attrs(
            h as usize,
            "hid".to_string(),
            PropertyAttrs::new(false, false, false),
        );

        assert!(handle_expando_has(h, "hid"));
        assert_eq!(handle_expando_own_keys(h, false), vec!["vis", "hid"]);
        assert_eq!(handle_expando_own_keys(h, true), vec!["vis"]);

        // Non-configurable → delete rejects, property survives.
        assert!(!handle_expando_delete(h, "hid"));
        assert!(handle_expando_has(h, "hid"));
        // Absent key → delete reports success (Node: `delete x.__nope` is true).
        assert!(handle_expando_delete(h, "__nope"));
        // Plain-write default is fully configurable → delete removes it.
        assert!(handle_expando_delete(h, "vis"));
        assert!(!handle_expando_has(h, "vis"));

        handle_expando_clear(h);
        crate::object::descriptor_state::clear_property_attrs(h as usize, "hid");
    }

    /// #11338: an `AsyncResource` backing is a native `Box` used as a handle
    /// owner. The descriptor probes must not read `owner - 8` as a `GcHeader`
    /// and follow the "meta" word after it: whatever the allocator placed in
    /// front of the `Box` can pass that check, and the word past it is not a
    /// pointer (the CI abort dereferenced the string bytes `0x3630312030203933`).
    /// The fixture spoofs exactly that shape; every probe must answer from the
    /// tables alone.
    #[test]
    fn box_owner_probes_never_read_a_spoofed_cell_header() {
        let mut words = Box::new([0x3630_3120_3020_3933u64; 16]);
        words[0] = crate::gc::GC_TYPE_OBJECT as u64 | ((16 * 8) << 32);
        let owner = &words[1] as *const u64 as usize;
        // Precondition: the old meta-summary path WOULD classify this owner
        // as an object cell and dereference its `meta` field. Without it the
        // test proves nothing.
        let hdr = unsafe { crate::value::addr_class::try_read_gc_header(owner) };
        assert_eq!(
            hdr.map(|h| h.obj_type),
            Some(crate::gc::GC_TYPE_OBJECT),
            "fixture must look like an object cell to the magnitude-checked reader"
        );
        let h = owner as i64;
        assert_eq!(handle_expando_get(h, "eventEmitter"), None);
        assert!(handle_expando_accessor(h, "eventEmitter").is_none());
        assert!(!handle_expando_has(h, "eventEmitter"));
        assert!(handle_expando_attrs(h, "eventEmitter").enumerable());
        assert!(handle_expando_own_keys(h, true).is_empty());
        let original = *words;
        assert!(
            crate::exception::js_call_catching(|| {
                handle_expando_set(h, "eventEmitter", 42.0);
                0.0
            })
            .is_err()
        );
        assert_eq!(handle_expando_get(h, "eventEmitter"), None);
        handle_expando_clear(h);
        assert!(
            handle_property_bag(h).is_null(),
            "recycle must drop the holder edge"
        );
        assert_eq!(
            *words, original,
            "recycle must never interpret native bytes as a cell"
        );
        drop(words);
    }
}

/// The existing native owner record contains the ordinary property bag word.
pub(crate) fn handle_property_bag(handle: i64) -> *mut super::ObjectHeader {
    if !super::class_handles::native_property_bag_published() {
        return std::ptr::null_mut();
    }
    let bits = unsafe { super::class_handles::native_property_bag_access(handle, 0, 0) };
    bits.map_or(std::ptr::null_mut(), |bits| {
        (bits & crate::value::POINTER_MASK) as *mut super::ObjectHeader
    })
}
pub(crate) unsafe fn handle_property_bag_ensure(handle: i64) -> *mut super::ObjectHeader {
    let Some(bits) = super::class_handles::native_property_bag_access(handle, 0, 0) else {
        crate::collection_iter::throw_type_error("Invalid native property owner");
    };
    if bits != 0 {
        return (bits & crate::value::POINTER_MASK) as *mut super::ObjectHeader;
    }
    let _publication = crate::gc::GcSuppressScope::new();
    let bag = super::js_object_alloc(0, 0);
    let bits = crate::value::js_nanbox_pointer(bag as i64).to_bits();
    if super::class_handles::native_property_bag_access(handle, 1, bits).is_none() {
        crate::collection_iter::throw_type_error("Native property owner was released");
    }
    crate::gc::runtime_write_barrier_external_slot(0, 0, bits);
    bag
}

#[cfg(test)]
pub(crate) mod test_support;
