//! `%Iterator.prototype%`'s helper methods, their dispatch and the `Iterator`
//! statics. perry installs them unless the program can hold no iterator object
//! (`optimized_libs::features`).

use crate::feature_hooks::Hook;
use crate::object::ObjectHeader;
use crate::object::global_this::ConstructorStatics;

type Install = fn(*mut ObjectHeader, *mut ObjectHeader, *mut ObjectHeader);
type Call = unsafe fn(*mut ObjectHeader, &str, *const f64, usize) -> Option<f64>;
type CallAny = unsafe fn(*mut ObjectHeader, &str, *const f64, usize, bool) -> Option<f64>;

pub(crate) static PROTOTYPES: Hook<Install> = Hook::empty();
pub(crate) static STATICS: Hook<fn(&mut ConstructorStatics)> = Hook::empty();
pub(crate) static NEXT: Hook<unsafe fn(*mut ObjectHeader) -> f64> = Hook::empty();
pub(crate) type DispatchFn = unsafe fn(*mut ObjectHeader, &str, *const f64, usize) -> f64;
pub(crate) static DISPATCH: Hook<DispatchFn> = Hook::empty();
static ON_BUILTIN: Hook<Call> = Hook::empty();
static ON_ITERATOR: Hook<CallAny> = Hook::empty();

/// A helper method on a builtin iterator; `None` when `name` is not one.
pub(crate) unsafe fn on_builtin(
    obj: *mut ObjectHeader,
    name: &str,
    args: *const f64,
    len: usize,
) -> Option<f64> {
    ON_BUILTIN.get().and_then(|call| call(obj, name, args, len))
}

/// A helper method inherited by an ordinary object.
pub(crate) unsafe fn on_iterator(
    obj: *mut ObjectHeader,
    name: &str,
    args: *const f64,
    len: usize,
) -> Option<f64> {
    ON_ITERATOR
        .get()
        .and_then(|call| call(obj, name, args, len, false))
}

fn prototypes(shared: *mut ObjectHeader, helper: *mut ObjectHeader, wrap: *mut ObjectHeader) {
    super::install_prototype_methods(shared, helper);
    super::install_dispose(shared);
    super::install_wrap_prototype_methods(wrap);
}

pub(crate) fn install() {
    crate::perry_install_once!({
        PROTOTYPES.set(prototypes);
        STATICS.set(super::install_iterator_statics);
        NEXT.set(super::iterator_helper_next_builtin);
        DISPATCH.set(super::dispatch_iterator_helper_method);
        ON_BUILTIN.set(super::maybe_dispatch_helper_on_builtin_iterator);
        ON_ITERATOR.set(super::maybe_dispatch_helper_on_iterator);
    });
}
