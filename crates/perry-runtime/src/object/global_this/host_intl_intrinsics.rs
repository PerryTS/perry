//! Realm-owned `Intl` namespace for a native host.
//!
//! Reuses the runtime's complete ECMA-402 implementation (`crate::intl`):
//! every constructor resolves its instances' prototype from its own
//! `prototype` property (or newTarget's), so the namespace is self-contained.
//! Allocated inside the entered realm, every node carries that realm's
//! creation metadata and inherits the realm's Object/Function prototypes.
use super::host_core_intrinsics::{completion, protected};
use crate::{gc::RuntimeHandleScope, object::host_objects::HostObjectResult};

#[unsafe(no_mangle)]
pub extern "C" fn perry_host_intl_namespace_new_v1(object_proto: u64) -> HostObjectResult {
    completion(protected(|| {
        assert!(crate::gc::host_active());
        crate::feature_hooks::js_runtime_install_intl_namespace();
        #[cfg(feature = "intl-datetime")]
        crate::feature_hooks::js_runtime_install_intl_datetime();
        let scope = RuntimeHandleScope::new();
        let parent = scope.root_nanbox_u64(object_proto);
        let namespace = scope.root_raw_mut_ptr(crate::object::js_object_alloc_null_proto(0, 0));
        let value =
            scope.root_nanbox_f64(namespace.with_mut_ptr(|raw: *mut crate::ObjectHeader| {
                crate::value::js_nanbox_pointer(raw as i64)
            }));
        let linked = crate::object::js_object_set_prototype_of(
            value.get_nanbox_f64(),
            parent.get_nanbox_f64(),
        );
        assert_eq!(
            linked.to_bits(),
            value.get_nanbox_u64(),
            "Intl parent link failed"
        );
        {
            // The installer threads raw intrinsic pointers across its own
            // allocations (as the stock bootstrap does): no collection inside.
            let _no_move = crate::gc::GcSuppressScope::new();
            namespace.with_mut_ptr(|raw| crate::intl::install_intl_namespace(raw));
        }
        let tag = crate::string::js_string_from_bytes(b"Intl".as_ptr(), 4);
        let tag = scope.root_nanbox_f64(crate::value::js_nanbox_string(tag as i64));
        super::host_function_kind_intrinsics::define_symbol_data(
            value.get_nanbox_u64(),
            "toStringTag",
            tag.get_nanbox_u64(),
            false,
        );
        value.get_nanbox_f64()
    }))
}
