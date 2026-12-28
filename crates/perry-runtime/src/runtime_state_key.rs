//! Rust call sites read and write fixed public names with ordinary Get/Set
//! semantics through the same shape/slot memo as an emitted read. Fixed-key
//! macro expansions own shared atomic integer storage; no heap address or
//! getter value is retained.
use crate::object::ObjectHeader;

/// A fixed key of a Rust call site. Static bytes are not GC pointers.
#[derive(Clone, Copy)]
pub(crate) struct NamedStateKey {
    pub(crate) bytes: &'static [u8],
    /// `key_bytes_hash(bytes)`, computed when the site is compiled.
    pub(crate) hash: u64,
    pub(crate) memo: Option<fn() -> *mut crate::object::layout_probe::site_memo::ReadSiteMemo>,
}

/// `object::key_bytes_hash` (FNV-1a) as a `const fn`, for a fixed key.
pub(crate) const fn const_key_hash(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    let mut i = 0;
    while i < bytes.len() {
        h ^= bytes[i] as u64;
        h = h.wrapping_mul(0x100000001b3);
        i += 1;
    }
    h
}

#[macro_export]
macro_rules! runtime_state_key {
    ($key:expr_2021) => {{
        const KEY: &[u8] = $key;
        const HASH: u64 = $crate::runtime_state_key::const_key_hash(KEY);
        fn site_memo() -> *mut $crate::object::layout_probe::site_memo::ReadSiteMemo {
            // Process-shared storage: the primary image's (see
            // `class_image::process_shared_memo`).
            static MEMO: $crate::object::layout_probe::site_memo::ReadSiteMemo =
                $crate::object::layout_probe::site_memo::ReadSiteMemo::EMPTY;
            $crate::object::class_image::process_shared_memo(&MEMO)
        }
        $crate::runtime_state_key::NamedStateKey {
            bytes: KEY,
            hash: HASH,
            memo: Some(site_memo),
        }
    }};
}

impl NamedStateKey {
    /// Read and call this site's fixed method, preserving ordinary Get and
    /// the original receiver. Native handles keep their existing dispatch.
    /// # Safety
    /// `args` is readable for `argc` live JavaScript values.
    pub(crate) unsafe fn call_value(self, target: f64, args: *const f64, argc: usize) -> f64 {
        runtime_state_key_call_with_memo(
            target,
            self.bytes.as_ptr(),
            self.bytes.len(),
            args,
            argc,
            self.memo.map_or(std::ptr::null_mut(), |memo| memo()),
        )
    }

    /// Overwrite a proven own writable data slot found in the receiver's
    /// layout. Adds, accessors, and exotic receivers keep ordinary Set.
    pub(crate) fn write_value(self, target: f64, value: f64) {
        if let Some(obj) = crate::object::field_get_set::runtime_read_site::object_receiver(target)
        {
            if unsafe { self.write_existing(obj, value) || self.add_family(obj, value) } {
                return;
            }
        }
        let scope = crate::gc::RuntimeHandleScope::new();
        let target = scope.root_nanbox_f64(target);
        let value = scope.root_nanbox_f64(value);
        let key = crate::string::intern_ascii_literal(self.bytes);
        let key = crate::value::JSValue::string_ptr(key as *mut _);
        unsafe {
            crate::object::js_object_set_property_key(
                target.get_nanbox_f64(),
                f64::from_bits(key.bits()),
                value.get_nanbox_f64(),
            );
        }
    }

    /// The add of this key to a family object with no overflow, as the store
    /// entries make it (`layout_desc::family_store`: in key order into its
    /// slot, else through the overflow), when the add is plain (an extensible
    /// receiver, a chain that does not intercept it). `false`, having stored
    /// nothing, for every other receiver or add, and for a key text with no
    /// atom yet (no layout names it).
    pub(crate) unsafe fn add_family(self, obj: *mut ObjectHeader, value: f64) -> bool {
        // A family object, or a node instance layout naming the key (an
        // optional key whose slot holds the hole: node's lazy
        // `_eventsCount` on a stream).
        if crate::object::layout_desc::family_own_key_hashed(obj, self.bytes, Some(self.hash))
            .is_none()
            && !matches!(
                crate::stream_hooks::instance_layout_slot(obj, self.bytes, Some(self.hash),),
                Some(Some(_))
            )
        {
            return false;
        }
        let Some(atom) = crate::string::atom_lookup(self.bytes, self.hash)
            .filter(|&atom| crate::string::is_property_atom(atom))
        else {
            return false;
        };
        crate::object::layout_desc::family_store(
            obj,
            crate::value::STRING_TAG | atom as u64,
            self.bytes,
            value.to_bits(),
        )
    }

    pub(crate) unsafe fn write_existing(self, obj: *mut ObjectHeader, value: f64) -> bool {
        let Some(header) = crate::value::addr_class::try_read_gc_header(obj as usize) else {
            return false;
        };
        if header._reserved & crate::gc::OBJ_FLAG_FROZEN != 0 {
            return false;
        }
        // An object with an overflow keeps every present key there, with its
        // attributes (object model step 4): a live plain writable data entry
        // is overwritten in place, anything else takes the ordinary Set.
        let table = crate::object::overflow::table(obj);
        if !table.is_null() {
            let Some(entry) = crate::object::overflow::find_bytes(table, self.bytes) else {
                return false;
            };
            let attrs = crate::object::overflow::entry_attrs(
                table as *const crate::array::ArrayHeader,
                entry,
            );
            // A slot reference to a hole is an absent layout key: an add.
            return crate::object::key_attrs::entry_is_plain_writable_data(attrs)
                && crate::object::overflow::get_from(table, obj, entry)
                    .is_some_and(|bits| bits != crate::value::TAG_HOLE)
                && crate::object::overflow::store_index(obj, entry, value.to_bits());
        }
        if header._reserved & crate::gc::OBJ_FLAG_HAS_DESCRIPTORS != 0
            && !crate::object::key_attrs::attrs_live_in_keys(obj as usize)
        {
            return false;
        }
        let Some(shape) = crate::object::shapes::object_shape_descriptor(obj) else {
            return false;
        };
        if !shape.object_kind.is_ordinary_layout() {
            return false;
        }
        let keys = shape.keys as usize as *const crate::array::ArrayHeader;
        // A family object answers from its layout's index (its keys are
        // plain writable data); any other layout from its key list.
        let slot = match crate::object::layout_desc::family_own_key_hashed(
            obj,
            self.bytes,
            Some(self.hash),
        ) {
            Some(Some((_, slot))) => slot,
            Some(None) => return false,
            None => {
                // A request or response the program added keys to keeps its
                // layout's keys at their slots (its runtime base): the base
                // answers for them; a program key is in the key list.
                let lineage = crate::object::native_instance_layout::runtime_base_slot(
                    obj, self.bytes, self.hash,
                );
                let layout_slot = match lineage {
                    Some(_) => lineage,
                    None => {
                        crate::stream_hooks::instance_layout_slot(obj, self.bytes, Some(self.hash))
                    }
                };
                match layout_slot {
                    // A node instance layout's keys are plain writable data.
                    Some(Some(slot)) => slot,
                    Some(None) if lineage.is_none() => return false,
                    _ => {
                        let Some(position) = crate::object::keys_find_property_slot_by_bytes(
                            shape.keys_view(),
                            shape.logical_key_count,
                            self.bytes,
                        ) else {
                            return false;
                        };
                        let entry = crate::object::key_attrs::keys_entry(keys, position);
                        if entry
                            & (crate::object::key_attrs::ENTRY_NON_WRITABLE
                                | crate::object::key_attrs::ENTRY_ACCESSOR)
                            != 0
                        {
                            return false;
                        }
                        crate::object::key_attrs::key_storage_slot(keys, position)
                    }
                }
            }
        };
        if crate::object::object_field_at_with_live(obj, slot, shape.live_inline_slot_count).bits()
            == crate::value::TAG_HOLE
        {
            return false;
        }
        if slot < shape.live_inline_slot_count {
            crate::object::store_object_field_slot(obj, slot as usize, value.to_bits());
        } else {
            crate::object::overflow_set(obj as usize, slot as usize, value.to_bits());
        }
        true
    }

    pub(crate) fn read_value(self, value: f64) -> f64 {
        if let Some(obj) = crate::object::field_get_set::runtime_read_site::object_receiver(value) {
            return unsafe { self.read_object(obj) };
        }
        let scope = crate::gc::RuntimeHandleScope::new();
        let value = scope.root_nanbox_f64(value);
        let key = crate::string::intern_ascii_literal(self.bytes);
        let key = crate::value::JSValue::string_ptr(key as *mut _);
        unsafe {
            crate::object::js_object_get_property_key(
                value.get_nanbox_f64(),
                f64::from_bits(key.bits()),
            )
        }
    }

    /// Receiver is already checked by the module's existing receiver gate.
    pub(crate) unsafe fn read_object(self, obj: *mut ObjectHeader) -> f64 {
        match self.memo {
            Some(memo) => crate::object::field_get_set::runtime_read_site::get_with_memo(
                obj,
                self.bytes,
                memo(),
            ),
            None => crate::object::field_get_set::runtime_read_site::get(obj, self.bytes),
        }
    }

    /// `Get(obj, key)` when the layouts and this site's memo answer it: a
    /// leaf, no getter runs and nothing is allocated. `None` for the rest.
    pub(crate) unsafe fn probe_object(self, obj: *mut ObjectHeader) -> Option<f64> {
        let atom = crate::string::atom_lookup(self.bytes, self.hash)
            .filter(|&atom| crate::string::is_property_atom(atom))?;
        let value = crate::object::layout_probe::site_memo::perry_probe_get_memo(
            crate::object::shapes::ordinary_dir_addr(),
            (obj as usize).wrapping_sub(perry_abi::RECEIVER_HANDLE_FLOOR) as i64,
            crate::value::STRING_TAG | atom as u64,
            self.memo?(),
        );
        (value.to_bits() != crate::value::TAG_HOLE).then_some(value)
    }

    /// `obj.key = value` as an emitted static store makes it. Can collect.
    pub(crate) unsafe fn put_object(self, obj: *mut ObjectHeader, value: f64) {
        let scope = crate::gc::RuntimeHandleScope::new();
        let obj = scope.root_raw_mut_ptr(obj);
        let value = scope.root_nanbox_f64(value);
        let atom = match crate::string::atom_lookup(self.bytes, self.hash) {
            Some(atom) if crate::string::is_property_atom(atom) => atom,
            _ => crate::string::js_string_pool_atom(
                self.bytes.as_ptr(),
                self.bytes.len() as u32,
                self.hash,
                0,
            ) as *const crate::StringHeader,
        };
        obj.with_mut_ptr::<ObjectHeader, _>(|obj| {
            crate::object::layout_probe::perry_store_or_put(
                crate::object::shapes::ordinary_dir_addr(),
                crate::value::js_nanbox_pointer(obj as i64).to_bits(),
                crate::value::STRING_TAG | atom as u64,
                self.hash,
                value.get_nanbox_f64(),
                1,
            )
        });
    }

    /// Runtime-private state keeps own-only semantics, through the same word.
    pub(crate) unsafe fn read_own(self, obj: *mut ObjectHeader) -> Option<f64> {
        // An object with an overflow lists every own key there; a deleted
        // layout key's slot holds the hole marker (object model step 4).
        let table = crate::object::overflow::table(obj);
        if !table.is_null() {
            let entry = crate::object::overflow::find_bytes(table, self.bytes)?;
            if crate::object::overflow::entry_attrs(table.cast(), entry)
                & crate::object::key_attrs::ENTRY_ACCESSOR
                != 0
            {
                return None;
            }
            return crate::object::overflow::get_from(table, obj, entry)
                .filter(|&bits| bits != crate::value::TAG_HOLE)
                .map(f64::from_bits);
        }
        let slot = self.own_layout_slot(obj)?;
        let live = crate::object::object_live_slot_count(obj);
        // A slot holding the hole is an absent optional key (`key_view`).
        let bits = crate::object::object_field_at_with_live(obj, slot, live).bits();
        (bits != crate::value::TAG_HOLE).then_some(f64::from_bits(bits))
    }

    /// The inline slot of this own data key in the layout of `obj`, an object
    /// without an overflow.
    pub(crate) unsafe fn own_inline_slot(self, obj: *mut ObjectHeader) -> Option<u32> {
        self.own_layout_slot(obj)
            .filter(|&slot| slot < crate::object::object_live_slot_count(obj))
    }

    unsafe fn own_layout_slot(self, obj: *mut ObjectHeader) -> Option<u32> {
        let shape = crate::object::shapes::object_shape_descriptor(obj)?;
        let keys = shape.keys as usize as *const crate::array::ArrayHeader;
        Some(
            match crate::object::layout_desc::family_own_key_hashed(
                obj,
                self.bytes,
                Some(self.hash),
            ) {
                Some(found) => found?.1,
                None => {
                    match crate::stream_hooks::instance_layout_slot(
                        obj,
                        self.bytes,
                        Some(self.hash),
                    ) {
                        Some(found) => found?,
                        None => {
                            let position = crate::object::keys_find_property_slot_by_bytes(
                                shape.keys_view(),
                                shape.logical_key_count,
                                self.bytes,
                            )?;
                            if crate::object::key_attrs::key_is_accessor_at(keys, position) {
                                return None;
                            }
                            crate::object::key_attrs::key_storage_slot(keys, position)
                        }
                    }
                }
            },
        )
    }
}

/// Dynamic event names and symbols retain their existing computed-key Get.
/// Only fixed names go through this module.
pub(crate) fn read_computed(value: f64, key: f64) -> f64 {
    unsafe { crate::object::js_object_get_property_key(value, key) }
}

/// Ordinary fixed-key Get for an extension's call site.
/// # Safety
/// `key` is the site's fixed name, readable for `len` bytes for the duration
/// of this call.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_runtime_state_key_get(
    value: f64,
    key: *const u8,
    len: usize,
) -> f64 {
    let bytes = std::slice::from_raw_parts(key, len);
    if let Some(obj) = crate::object::field_get_set::runtime_read_site::object_receiver(value) {
        return crate::object::field_get_set::runtime_read_site::get(obj, bytes);
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let key = crate::string::intern_ascii_literal(bytes);
    let key = crate::value::JSValue::string_ptr(key as *mut _);
    crate::object::js_object_get_property_key(value.get_nanbox_f64(), f64::from_bits(key.bits()))
}

/// `Reflect.get(value, key, receiver)` for an extension's call site.
/// # Safety
/// As js_runtime_state_key_get; `receiver` is a live JavaScript value too.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_runtime_state_key_get_for(
    value: f64,
    key: *const u8,
    len: usize,
    receiver: f64,
) -> f64 {
    use crate::object::field_get_set::runtime_read_site;
    let bytes = std::slice::from_raw_parts(key, len);
    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let receiver = scope.root_nanbox_f64(receiver);
    if let Some(found) =
        runtime_read_site::object_receiver(value.get_nanbox_f64()).and_then(|obj| {
            let receiver = receiver.get_nanbox_f64();
            runtime_read_site::get_with_receiver(obj, bytes, std::ptr::null(), receiver)
        })
    {
        return found;
    }
    let key = crate::JSValue::string_ptr(crate::string::intern_ascii_literal(bytes) as *mut _);
    crate::object::property_ops::reflect::js_reflect_get(
        value.get_nanbox_f64(),
        f64::from_bits(key.bits()),
        receiver.get_nanbox_f64(),
    )
}

/// Fixed-key Set for an extension's call site: node's `this.<key> = value`
/// in a native constructor or method. An own writable data slot is
/// overwritten in place; adds use the by-name store, whose layout proof and
/// ordinary interception walk honor inherited setters and read-only data.
/// # Safety
/// As js_runtime_state_key_get; `value` and `v` are live JavaScript values.
#[unsafe(no_mangle)]
#[inline(never)]
pub unsafe extern "C-unwind" fn js_runtime_state_key_set(
    value: f64,
    key: *const u8,
    len: usize,
    v: f64,
) {
    // SAFETY: the key is only read for the duration of this call.
    let bytes: &'static [u8] = std::mem::transmute(std::slice::from_raw_parts(key, len));
    let named = NamedStateKey {
        bytes,
        hash: const_key_hash(bytes),
        memo: None,
    };
    let Some(obj) = crate::object::field_get_set::runtime_read_site::object_receiver(value) else {
        named.write_value(value, v);
        return;
    };
    if named.write_existing(obj, v) {
        return;
    }
    // Interning allocates nothing for a key a layout or earlier store named;
    // the receiver is re-read after it either way.
    let scope = crate::gc::RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(value);
    let v = scope.root_nanbox_f64(v);
    let interned = crate::string::intern_ascii_literal(bytes);
    let Some(obj) =
        crate::object::field_get_set::runtime_read_site::object_receiver(target.get_nanbox_f64())
    else {
        return;
    };
    crate::object::js_object_set_field_by_name(obj, interned, v.get_nanbox_f64());
}

/// Call the method `key` of `value`, with the receiver as `this`. Exotic
/// method receivers keep the existing dispatch.
/// # Safety
/// As js_runtime_state_key_get; args is readable for argc values.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_runtime_state_key_call(
    value: f64,
    key: *const u8,
    len: usize,
    args: *const f64,
    argc: usize,
) -> f64 {
    runtime_state_key_call_with_memo(value, key, len, args, argc, std::ptr::null_mut())
}

unsafe fn runtime_state_key_call_with_memo(
    value: f64,
    key: *const u8,
    len: usize,
    args: *const f64,
    argc: usize,
    memo: *mut crate::object::layout_probe::site_memo::ReadSiteMemo,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let args = if argc == 0 {
        &[]
    } else {
        // The handle iterator takes the raw NaN-box words. Every f64 bit
        // pattern is a valid u64 and the caller guarantees f64 alignment.
        const { assert!(std::mem::align_of::<f64>() >= std::mem::align_of::<u64>()) };
        std::slice::from_raw_parts(args.cast::<u64>(), argc)
    };
    let roots = scope.root_nanbox_u64_slice_iter(args);
    let method =
        crate::object::field_get_set::runtime_read_site::object_receiver(value.get_nanbox_f64())
            .map(|obj| {
                crate::object::field_get_set::runtime_read_site::get_with_memo(
                    obj,
                    std::slice::from_raw_parts(key, len),
                    memo,
                )
            });

    // A getter can move every argument. Read the handles only after Get.
    let mut inline = [0.0; 4];
    let overflow;
    let live = if argc <= inline.len() {
        for (slot, bits) in inline.iter_mut().zip(roots) {
            *slot = f64::from_bits(bits);
        }
        &inline[..argc]
    } else {
        overflow = roots.map(f64::from_bits).collect::<Vec<_>>();
        overflow.as_slice()
    };
    if let Some(method) = method {
        return crate::closure::native_call_value_this(
            method,
            crate::closure::JsThis::from_f64(value.get_nanbox_f64()),
            live.as_ptr(),
            live.len(),
        );
    }
    crate::object::js_native_call_method(
        value.get_nanbox_f64(),
        key as *const i8,
        len,
        live.as_ptr(),
        live.len(),
    )
}

#[cfg(test)]
#[path = "runtime_state_key_tests.rs"]
mod tests;
