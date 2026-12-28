//! Members of builtins that are installed only in a program that can reach them.
//!
//! The realm creates every constructor and prototype, and each of them is
//! reachable from a value: `(1).constructor`. Its members need the program to
//! name a member, the constructor or `constructor`, so the feature that proves
//! the opposite leaves the slot empty and no code names the member's body.

use super::ConstructorStatics;
use crate::feature_hooks::Hook;
use crate::object::ObjectHeader;

pub(crate) struct Members<F: Copy>(Hook<F>);

impl<F: Copy> Members<F> {
    const fn empty() -> Self {
        Members(Hook::empty())
    }
    pub(super) fn fill(&self, install: impl FnOnce(F)) {
        if let Some(members) = self.0.get() {
            install(members);
        }
    }
}

type Statics = fn(&mut ConstructorStatics);

pub(super) static OBJECT_STATICS: Members<Statics> = Members::empty();
pub(super) static DATE_STATICS: Members<Statics> = Members::empty();
pub(super) static UINT8_STATICS: Members<Statics> = Members::empty();
pub(super) static DATE_PROTOTYPE: Members<fn(*mut ObjectHeader)> = Members::empty();
pub(super) static STRING_PROTOTYPE: Members<fn(&str, *mut ObjectHeader) -> bool> = Members::empty();
/// `ArrayBuffer`, `SharedArrayBuffer` and `DataView`.
pub(super) static BYTES_PROTOTYPE: Members<fn(&str, *mut ObjectHeader)> = Members::empty();

/// The `object_statics` install.
pub(crate) fn install_object() {
    OBJECT_STATICS
        .0
        .set(super::install_static::install_object_statics);
}

/// Part of the `string_dispatch` install.
pub(crate) fn install_string() {
    STRING_PROTOTYPE
        .0
        .set(crate::object::string_proto_thunks::install_string_proto_methods);
}

/// Part of the `date` install.
pub(crate) fn install_date() {
    DATE_STATICS
        .0
        .set(crate::object::date_proto_thunks::install_date_constructor_statics);
    DATE_PROTOTYPE
        .0
        .set(super::proto_methods::install_date_prototype);
}

/// Part of the `typedarray` install.
pub(crate) fn install_bytes() {
    UINT8_STATICS
        .0
        .set(super::install_static::install_uint8_statics);
    BYTES_PROTOTYPE
        .0
        .set(super::proto_methods::install_bytes_prototype);
}
