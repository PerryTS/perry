//! Node's internal/cluster/child keeps one indexes Map for the worker module.
//! The private slot is the only owning edge to that GC-managed Map. Its
//! entries contain the next index and a Set of live indices for one bind key.
use super::{box_ptr, box_string};
use crate::gc::RuntimeHandleScope;
use crate::map::{js_map_alloc, js_map_delete, js_map_get, js_map_set};
use crate::object::property_ops::set::create_data_property;
use crate::object::{
    js_object_alloc, js_object_get_field_by_name_f64, js_object_set_field_by_name,
};
use crate::set::{js_set_add, js_set_alloc, js_set_delete, js_set_size};
use crate::value::JSValue;

const NEXT_INDEX: &str = "nextIndex";
const SET: &str = "set";

fn pointer<T>(value: f64) -> *mut T {
    JSValue::from_bits(value.to_bits())
        .as_pointer::<T>()
        .cast_mut()
}

/// Install the module's private edge at birth, before it can be frozen or exposed.
pub(crate) fn initialize_module(module: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let module = scope.root_nanbox_f64(module);
    let table = scope.root_nanbox_f64(box_ptr(js_map_alloc(0).cast()));
    // The cluster worker namespace is a runtime-born object. Its private
    // native_state word is traced and relocated by ObjectMeta's descriptor.
    unsafe {
        let meta = crate::object::object_meta_ensure(
            crate::meta_obj_runtime_born!(pointer(module.get_nanbox_f64())),
            crate::object::MetaReason::ClusterWorkerModule,
        );
        crate::gc::runtime_store_gc_jsvalue_slot(
            meta as usize,
            std::ptr::addr_of_mut!((*meta).native_state) as usize,
            table.get_nanbox_u64(),
        );
    }
    module.get_nanbox_f64()
}

fn indexes() -> f64 {
    let module = crate::object::js_create_native_module_namespace(
        b"cluster.default".as_ptr(),
        "cluster.default".len(),
    );
    // The cached child namespace was initialized before publication.
    unsafe {
        let meta = crate::meta_read!(crate::meta_obj_runtime_born!(pointer(module)));
        f64::from_bits((*meta).native_state)
    }
}

/// Owned by one listener, including while its query is in flight. All GC
/// values stay in the module; this token can be moved with the transport.
pub(crate) struct ListenIndex {
    bind_key: String,
    index: f64,
}

impl ListenIndex {
    pub(crate) fn acquire(address: &str, port: i32, address_type: i32, fd: Option<i32>) -> Self {
        // Array#join spells a missing fd as the empty final component.
        let fd = fd.map(|value| value.to_string()).unwrap_or_default();
        let bind_key = format!("{address}:{port}:{address_type}:{fd}");
        let scope = RuntimeHandleScope::new();
        let table = scope.root_nanbox_f64(indexes());
        let key = scope.root_nanbox_f64(box_string(&bind_key));
        let next = scope.root_nanbox_f64(box_string(NEXT_INDEX));
        let set = scope.root_nanbox_f64(box_string(SET));
        let current = js_map_get(pointer(table.get_nanbox_f64()), key.get_nanbox_f64());
        let group = if JSValue::from_bits(current.to_bits()).is_undefined() {
            let group = scope.root_nanbox_f64(box_ptr(js_object_alloc(0, 0).cast()));
            let live = scope.root_nanbox_f64(box_ptr(js_set_alloc(0).cast()));
            create_data_property(group.get_nanbox_f64(), next.get_nanbox_f64(), 0.0);
            create_data_property(
                group.get_nanbox_f64(),
                set.get_nanbox_f64(),
                live.get_nanbox_f64(),
            );
            js_map_set(
                pointer(table.get_nanbox_f64()),
                key.get_nanbox_f64(),
                group.get_nanbox_f64(),
            );
            group
        } else {
            scope.root_nanbox_f64(current)
        };
        let next_key = || JSValue::from_bits(next.get_nanbox_u64()).as_string_ptr();
        let index = js_object_get_field_by_name_f64(pointer(group.get_nanbox_f64()), next_key());
        let live = js_object_get_field_by_name_f64(
            pointer(group.get_nanbox_f64()),
            JSValue::from_bits(set.get_nanbox_u64()).as_string_ptr(),
        );
        js_set_add(pointer(live), index);
        js_object_set_field_by_name(pointer(group.get_nanbox_f64()), next_key(), index + 1.0);
        Self { bind_key, index }
    }

    pub(crate) fn key_capacity(&self) -> usize {
        self.bind_key.capacity()
    }

    pub(crate) fn registration_key(&self) -> String {
        format!("{}:{}", self.bind_key, self.index)
    }

    /// Consuming the listener's token makes closing an incarnation one-shot.
    pub(crate) fn release(self) {
        let scope = RuntimeHandleScope::new();
        let table = scope.root_nanbox_f64(indexes());
        let key = scope.root_nanbox_f64(box_string(&self.bind_key));
        let set = scope.root_nanbox_f64(box_string(SET));
        let group = js_map_get(pointer(table.get_nanbox_f64()), key.get_nanbox_f64());
        let live = scope.root_nanbox_f64(js_object_get_field_by_name_f64(
            pointer(group),
            JSValue::from_bits(set.get_nanbox_u64()).as_string_ptr(),
        ));
        js_set_delete(pointer(live.get_nanbox_f64()), self.index);
        if js_set_size(pointer(live.get_nanbox_f64())) == 0 {
            js_map_delete(pointer(table.get_nanbox_f64()), key.get_nanbox_f64());
        }
    }
}
