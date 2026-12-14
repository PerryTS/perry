//! The ways into the native-module tables from generic code and from realm
//! construction, which builds `Buffer` and the `perf_hooks` globals in every
//! program. perry leaves this group out only of a program proven to read no
//! global, import no module and construct nothing but its own literals
//! (`optimized_libs::web_dom_is_closed`). There an empty slot answers
//! `undefined`, `false` or nothing.

use super::super::ObjectHeader;
use crate::feature_hooks::Hook;

type Dispatch = unsafe fn(*const ObjectHeader, &str, *const f64, usize) -> f64;
type Property = unsafe fn(*const u8, usize, *const u8, usize, bool) -> f64;
pub(in crate::object) static DISPATCH: Hook<Dispatch> = Hook::empty();
pub(super) static PROPERTY: Hook<Property> = Hook::empty();
pub(super) static NAMESPACE: Hook<fn(*const u8, usize) -> f64> = Hook::empty();
pub(super) static HAS_KEY: Hook<fn(&str, &str) -> bool> = Hook::empty();
pub(super) static KEYS: Hook<fn(&str) -> Option<&'static [&'static [u8]]>> = Hook::empty();

pub(super) static EXPORT_VALUE: Hook<fn(&str, &str) -> f64> = Hook::empty();
pub(super) static BUFFER_CONSTRUCTOR: Hook<fn() -> f64> = Hook::empty();
pub(super) static IS_CONSTRUCTOR_EXPORT: Hook<fn(&str, &str) -> bool> = Hook::empty();

pub(crate) fn install() {
    crate::perry_install_once!({
        EXPORT_VALUE.set(super::callable_exports::installed_export_value);
        BUFFER_CONSTRUCTOR.set(super::callable_exports::installed_buffer_constructor);
        IS_CONSTRUCTOR_EXPORT.set(super::constructor_exports::installed_is_constructor_export);
        DISPATCH.set(super::super::native_module_dispatch::installed_dispatch);
        PROPERTY.set(super::installed_property_by_name);
        NAMESPACE.set(super::installed_namespace);
        HAS_KEY.set(super::module_keys::installed_has_enumerable_key);
        KEYS.set(super::module_keys::installed_enumerable_keys);
        super::static_exports::install_export_begin();
    });
}

pub(in crate::object) fn undefined() -> f64 {
    f64::from_bits(crate::value::TAG_UNDEFINED)
}
