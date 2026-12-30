//! The ways into the native-module tables from generic code and from realm
//! construction, which builds `Buffer` and the `perf_hooks` globals in every
//! program. perry leaves this group out only of a program proven to read no
//! global, import no module and construct nothing but its own literals
//! (`optimized_libs::web_dom_is_closed`). There an empty slot answers
//! `undefined`, `false` or nothing.

use super::super::ObjectHeader;
use crate::feature_hooks::Hook;

/// A [`Hook`] whose unit-test fallback fills this group alone: installing every
/// feature, as [`Hook::get`] does there, changes how a namespace is born.
pub(in crate::object) struct Slot<F: Copy>(Hook<F>);

impl<F: Copy> Slot<F> {
    pub(super) const fn empty() -> Self {
        Slot(Hook::empty())
    }

    pub(super) fn set(&self, hook: F) {
        self.0.set(hook);
    }

    pub(in crate::object) fn get(&self) -> Option<F> {
        // Standalone extension tests link this crate as a dependency, without
        // cfg(test) or a generated main to install the native constructors.
        #[cfg(any(test, feature = "test-layout-descriptors"))]
        if self.0.peek().is_none() {
            install();
        }
        self.0.peek()
    }
}

type Dispatch = unsafe fn(*const ObjectHeader, &str, *const f64, usize) -> f64;
type Property = unsafe fn(*const u8, usize, *const u8, usize, bool) -> f64;
pub(in crate::object) static DISPATCH: Slot<Dispatch> = Slot::empty();
pub(super) static PROPERTY: Slot<Property> = Slot::empty();
type Namespace = fn(*const u8, usize, Option<&str>) -> f64;
pub(super) static NAMESPACE: Slot<Namespace> = Slot::empty();
pub(super) static HAS_KEY: Slot<fn(&str, &str) -> bool> = Slot::empty();
pub(super) type KeysFn = fn(&str) -> Option<&'static [&'static [u8]]>;
pub(super) static KEYS: Slot<KeysFn> = Slot::empty();

pub(super) static EXPORT_VALUE: Slot<fn(&str, &str) -> f64> = Slot::empty();
pub(super) static BUFFER_CONSTRUCTOR: Slot<fn() -> f64> = Slot::empty();
pub(super) static IS_CONSTRUCTOR_EXPORT: Slot<fn(&str, &str) -> bool> = Slot::empty();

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
