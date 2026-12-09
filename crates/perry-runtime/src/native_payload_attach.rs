//! Shared payload attachment for in-tree and binding families.

use super::*;

/// Attach a payload to an existing ordinary object. This is the `super()`
/// half of the pattern: a source-compiled subclass keeps its own class id and
/// prototype, while its payload slot owns the same typed cell as a direct
/// instance.
pub fn attach_to_object<T: 'static>(
    value: f64,
    family: &'static NativePayloadFamily,
    payload: T,
    external_bytes: usize,
) -> bool {
    attach_to_object_with(value, family, payload, plain_vtable::<T>(), external_bytes)
}

/// [`attach_to_object`] for a stream family (`super()` of
/// `class X extends zlib.Gzip`): the cell's vtable carries `T::HOOKS`.
pub fn attach_stream_to_object<T: StreamPayload>(
    value: f64,
    family: &'static NativePayloadFamily,
    payload: T,
    external_bytes: usize,
) -> bool {
    attach_to_object_with(value, family, payload, hooked_vtable::<T>(), external_bytes)
}

pub(super) fn attach_to_object_with<T: 'static>(
    value: f64,
    family: &'static NativePayloadFamily,
    payload: T,
    vtable: &'static PayloadVTable,
    external_bytes: usize,
) -> bool {
    let Some(obj) = any_object(value) else {
        return false;
    };
    // SAFETY: a live ordinary object (checked by `any_object`).
    if let Some(cell) = unsafe { payload_cell_of_object(obj) } {
        return attach_cell(value, cell, family, payload, vtable, external_bytes).is_ok();
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let obj = scope.root_raw_mut_ptr(obj);
    attach_rooted(&obj, family, Some(payload), vtable, external_bytes);
    true
}

pub(super) fn attach_rooted<T: 'static>(
    obj: &crate::gc::RuntimeHandle<'_>,
    family: &'static NativePayloadFamily,
    payload: Option<T>,
    vtable: &'static PayloadVTable,
    external_bytes: usize,
) {
    // A closed cell has no Rust layout yet. Its first attach establishes T.
    let type_id = if payload.is_some() {
        type_tag::<T>(family.class_id)
    } else {
        family.class_id as u64
    };
    let resource = payload.map_or(std::ptr::null_mut(), |p| {
        Box::into_raw(Box::new(p)) as *mut c_void
    });
    attach_external_rooted(
        obj,
        resource,
        type_id,
        vtable,
        family.name,
        family.links_owner,
        external_bytes,
    );
}

/// Shared attachment for in-tree and C-ABI families; the caller owns the
/// resource until this call transfers it to the object's traced cell.
pub(crate) fn attach_external_rooted(
    obj: &crate::gc::RuntimeHandle<'_>,
    resource: *mut c_void,
    type_id: u64,
    vtable: &'static PayloadVTable,
    name: &str,
    links_owner: bool,
    external_bytes: usize,
) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let cell = new_external_cell(resource, type_id, vtable, name, links_owner);
    let cell = cell.root(&scope);
    store_payload_word(obj, cell.get());
    link_cell(obj, cell.get(), external_bytes);
}

/// Attach HTTP's net transport. The cell lives on a private record when
/// the receiver already has a primary family. Completions always name the
/// constructor receiver. Both the record and receiver stay live across GC.
pub(crate) fn attach_transport_rooted(
    owner: &crate::gc::RuntimeHandle<'_>,
    holder: &crate::gc::RuntimeHandle<'_>,
    resource: *mut c_void,
    type_id: u64,
    vtable: &'static PayloadVTable,
    bytes: usize,
) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let cell = new_external_cell(resource, type_id, vtable, "Server", true).root(&scope);
    store_payload_word(holder, cell.get());
    link_cell_with_callbacks(owner, cell.get(), bytes, false);
}

/// The encoded native handle stored under a layout's private payload key.
#[derive(Clone, Copy)]
pub struct PayloadCell(u64);

impl crate::object::slot_value::SlotValue for PayloadCell {
    fn bits(self) -> f64 {
        f64::from_bits(self.0)
    }
}

impl PayloadCell {
    pub(super) fn root(self, scope: &crate::gc::RuntimeHandleScope) -> RootedPayloadCell<'_> {
        RootedPayloadCell(scope.root_nanbox_u64(self.0))
    }
}

pub(super) struct RootedPayloadCell<'scope>(crate::gc::RuntimeHandle<'scope>);

impl RootedPayloadCell<'_> {
    pub(super) fn get(&self) -> PayloadCell {
        PayloadCell(self.0.get_nanbox_u64())
    }
}

/// [`new_external_cell`] for an in-tree family's Rust payload (`None`: a
/// closed cell, whose first attach establishes `T`).
pub(super) fn new_cell<T: 'static>(
    family: &'static NativePayloadFamily,
    payload: Option<T>,
    vtable: &'static PayloadVTable,
) -> PayloadCell {
    let type_id = if payload.is_some() {
        type_tag::<T>(family.class_id)
    } else {
        family.class_id as u64
    };
    let resource = payload.map_or(std::ptr::null_mut(), |p| {
        Box::into_raw(Box::new(p)) as *mut c_void
    });
    new_external_cell(resource, type_id, vtable, family.name, family.links_owner)
}

fn new_external_cell(
    resource: *mut c_void,
    type_id: u64,
    vtable: &'static PayloadVTable,
    name: &str,
    links_owner: bool,
) -> PayloadCell {
    let cell = unsafe {
        crate::native_handle::native_handle_new_rust_payload(
            resource,
            type_id,
            vtable,
            name,
            links_owner,
        )
    };
    #[cfg(feature = "native-payload-test-census")]
    super::test_census::created(unsafe { (*cell).type_id });
    PayloadCell(crate::value::JSValue::pointer(cell as *const u8).bits())
}

/// Make the cell `word` names `obj`'s payload slot: an own data property
/// under the private [`payload_key`]. A layout that lists the key holds its
/// slot as a hole, and the attach is one store into it (the object stays on
/// its layout); otherwise the key is defined (the first key of a born
/// instance, so slot 0; a later attach takes the canonical key-add
/// transition).
pub(super) fn store_payload_word(obj: &crate::gc::RuntimeHandle<'_>, cell: PayloadCell) {
    let word = cell.0;
    #[cfg(test)]
    if callback_sabotage("payload_slot") {
        return;
    }
    let key = payload_key();
    let stored = obj.with_mut_ptr::<ObjectHeader, _>(|obj| unsafe {
        (!listed_slot_sabotage()
            && crate::object::shaped_symbols::fill_listed_hole(obj, key, word, PAYLOAD_ENTRY))
            || crate::object::shaped_symbols::define(obj as usize, key, word, PAYLOAD_ENTRY)
    });
    debug_assert!(stored, "an ordinary object takes its payload slot");
}

#[inline(always)]
fn listed_slot_sabotage() -> bool {
    #[cfg(test)]
    {
        callback_sabotage("payload_listed_slot")
    }
    #[cfg(not(test))]
    {
        false
    }
}

/// The owner half of an attach, once the cell is `obj`'s payload slot: the
/// cell's traced owner edge and callback storage, then the native bytes it
/// retains.
pub(super) fn link_cell(
    obj: &crate::gc::RuntimeHandle<'_>,
    payload: PayloadCell,
    external_bytes: usize,
) {
    link_cell_with_callbacks(obj, payload, external_bytes, true);
}

fn link_cell_with_callbacks(
    obj: &crate::gc::RuntimeHandle<'_>,
    payload: PayloadCell,
    external_bytes: usize,
    owner_callbacks: bool,
) {
    let cell =
        (payload.0 & crate::value::POINTER_MASK) as *mut crate::native_handle::NativeHandleHeader;
    let links_owner = unsafe { (*cell).flags } & crate::native_payload::CALLBACK_STORAGE != 0;
    if links_owner {
        obj.with_mut_ptr::<ObjectHeader, _>(|obj| unsafe {
            let owner = crate::value::js_nanbox_pointer(obj as i64).to_bits();
            crate::gc::satb_pre_store(std::ptr::addr_of!((*cell).owner) as *const u64);
            // GC_STORE_AUDIT(BARRIERED): malloc cell -> nursery owner.
            (*cell).owner = owner;
            if owner_callbacks {
                if let Some(state) = raw_js_state(obj) {
                    store_callbacks(cell, raw_field(state, b"callbacks"));
                }
            }
            #[cfg(test)]
            if callback_sabotage("barrier") {
                return;
            }
            crate::gc::runtime_write_barrier_external_slot(
                cell as usize,
                &(*cell).owner as *const _ as usize,
                owner,
            );
        });
    }
    // Only now, with the cell reachable from the rooted object: reporting the
    // bytes can start a collection.
    if external_bytes != 0 {
        unsafe { crate::native_handle::native_handle_set_external_bytes(cell, external_bytes) };
    }
}

/// `obj[key] = value` for a runtime-owned ASCII key, with the key rooted
/// across the store (the store may allocate a shape transition).
pub(crate) fn set_own(
    scope: &crate::gc::RuntimeHandleScope,
    obj: &crate::gc::RuntimeHandle<'_>,
    key: &[u8],
    value: f64,
) {
    let value = scope.root_nanbox_f64(value);
    let key = scope.root_string_ptr(crate::string::intern_ascii_literal(key));
    key.with_const_ptr::<crate::StringHeader, _>(|key| {
        obj.with_mut_ptr::<ObjectHeader, _>(|obj| {
            crate::object::js_object_set_field_by_name(obj, key, value.get_nanbox_f64())
        })
    });
}

/// Read the field `key` of an instance's JS state (`undefined` when the
/// instance has no state or no such field). Never runs JS.
pub fn state_get(value: f64, family: &NativePayloadFamily, key: &[u8]) -> f64 {
    let state = js_state(value, family, false);
    if !crate::value::JSValue::from_bits(state.to_bits()).is_pointer() {
        return undefined();
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let state = root_pointer::<ObjectHeader>(&scope, state);
    state_field(&state, key)
}

/// Store `v` as the field `key` of an instance's JS state (created on
/// demand). An own data slot is defined directly; no setter can run.
pub fn state_set(value: f64, family: &NativePayloadFamily, key: &[u8], v: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let v = scope.root_nanbox_f64(v);
    let owner = scope.root_nanbox_f64(value);
    let state = js_state(owner.get_nanbox_f64(), family, true);
    if !crate::value::JSValue::from_bits(state.to_bits()).is_pointer() {
        return;
    }
    let state = root_pointer::<ObjectHeader>(&scope, state);
    set_state_field(&scope, &state, key, v.get_nanbox_f64());
    sync_callbacks(owner.get_nanbox_f64(), family, key, v.get_nanbox_f64());
}

/// Define an own accessor on an instance, for families whose node objects
/// carry own (not prototype) getters such as `db.isOpen`. The getter and
/// setter are per-realm singleton closures of `get` / `set`.
pub fn define_own_accessor(
    value: f64,
    name: &str,
    get: *const crate::closure::JsFunctionInfo,
    set: Option<*const crate::closure::JsFunctionInfo>,
    enumerable: bool,
    configurable: bool,
) {
    let Some(obj) = any_object(value) else {
        return;
    };
    // The key is an interned literal and the closures are realm singletons;
    // keep the heap still across the shape transition and the pair install.
    let _no_move = crate::gc::GcSuppressScope::new();
    let getter = crate::closure::js_closure_alloc_singleton(get);
    let getter_bits = crate::value::js_nanbox_pointer(getter as i64).to_bits();
    let setter_bits = set.map_or(0, |info| {
        let setter = crate::closure::js_closure_alloc_singleton(info);
        crate::value::js_nanbox_pointer(setter as i64).to_bits()
    });
    let key = crate::string::intern_ascii_literal(name.as_bytes());
    unsafe {
        crate::object::install_own_builtin_accessor(
            obj,
            key,
            name,
            getter_bits,
            setter_bits,
            crate::object::PropertyAttrs::new(true, enumerable, configurable),
        );
    }
}

/// `%IteratorPrototype%` of this realm, for a family prototype to inherit.
pub fn iterator_prototype() -> f64 {
    crate::object::iterator_prototypes::ensure_iterator_prototypes();
    let ptr = crate::object::iterator_prototypes::ITERATOR_PROTOTYPE_PTR.load(Ordering::Acquire);
    if ptr == 0 {
        undefined()
    } else {
        crate::value::js_nanbox_pointer(ptr)
    }
}

/// A `{ done, value }` iterator result in node:sqlite's key order.
pub fn iter_result_done_value(done: bool, value: f64) -> f64 {
    unsafe {
        crate::iter_result::make_sqlite_iter_result(
            crate::value::JSValue::from_bits(value.to_bits()),
            done,
        )
    }
}

/// The family's per-realm prototype, materialized now. A family whose
/// constructor is a module export calls this when the export is created, so
/// `Export.prototype` carries the methods before any instance exists.
pub fn prototype(family: &NativePayloadFamily) -> f64 {
    let proto = family_prototype(family);
    if proto.is_null() {
        undefined()
    } else {
        crate::value::js_nanbox_pointer(proto as i64)
    }
}

/// The ordinary object `value` names, or `None`. Every payload entry point
/// funnels an ARBITRARY receiver through here (a handle dispatcher's re-boxed
/// `i64`, a TLS option, a foreign value), so the header read is the
/// ownership-proving one: the allocator must own `addr` before a header byte
/// is touched, and every id band is rejected first.
#[inline]
pub(crate) fn any_object(value: f64) -> Option<*mut ObjectHeader> {
    let bits = value.to_bits();
    // A POINTER_TAG word names a GC-headed object (honest pointers): the
    // header kind is the whole proof.
    let header = crate::value::addr_class::pointer_value_header(bits)?;
    (crate::gc_type_is_object!(header.obj_type)
        && header.gc_flags & crate::gc::GC_FLAG_FORWARDED == 0)
        .then_some((bits & crate::value::POINTER_MASK) as *mut ObjectHeader)
}
