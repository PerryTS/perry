//! The operations of `Request.prototype`, `Response.prototype` and
//! `FormData.prototype`. Their bodies live in perry-stdlib beside the fetch
//! registries they read; the runtime reaches them through this slot when it
//! builds a prototype, so a program that links no fetch names none of them.
use super::ObjectHeader;

/// Installs the operations of the named interface on its prototype.
pub type InstallFetchPrototype = fn(&str, *mut ObjectHeader);

static OPERATIONS: crate::feature_hooks::Hook<InstallFetchPrototype> =
    crate::feature_hooks::Hook::empty();

static FORM_DATA_NEW: crate::feature_hooks::Hook<extern "C" fn() -> f64> =
    crate::feature_hooks::Hook::empty();

pub fn register_fetch_prototypes(
    install: InstallFetchPrototype,
    form_data_new: extern "C" fn() -> f64,
) {
    OPERATIONS.set(install);
    FORM_DATA_NEW.set(form_data_new);
}

#[cfg(any(test, feature = "declaration-guard"))]
pub(crate) fn provider_linked() -> bool {
    OPERATIONS.get().is_some()
}

/// An empty native form: `super()` of `class X extends FormData`, and `new` of
/// the constructor's value.
pub(crate) fn new_form_data() -> Option<f64> {
    FORM_DATA_NEW.get().map(|new| new())
}

pub(crate) fn install_operations(interface: &str, proto: *mut ObjectHeader) {
    if let Some(install) = OPERATIONS.get() {
        install(interface, proto);
    }
}
