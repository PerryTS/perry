//! R-DECL-FILL member values (CHAINIMG): the functions and values a builtin
//! prototype born on its declared layout receives, each stored into its
//! declared slot by [`DeclFill::fill`]. The layout already holds every key
//! and its attribute entry, so nothing here defines a key: each helper makes
//! the same function object the defining installer makes and fills it.

use super::layout_desc::DeclFill;
use crate::closure::{ClosureHeader, JsFunctionInfo};

fn boxed(closure: *mut ClosureHeader) -> f64 {
    if closure.is_null() {
        f64::from_bits(crate::value::TAG_UNDEFINED)
    } else {
        crate::value::js_nanbox_pointer(closure as i64)
    }
}

fn fill(f: DeclFill, pos: u32, value: f64) {
    // SAFETY: `pos` is a named position of `f`'s layout, filled once, in the
    // birth's no-move window.
    unsafe { f.fill(pos, value) };
}

/// A builtin method (`install_proto_method`'s function) at `pos`.
pub(crate) fn method(
    f: DeclFill,
    pos: u32,
    name: &str,
    info: *const JsFunctionInfo,
    arity: u32,
) -> f64 {
    let value = boxed(super::global_this::create_builtin_method(name, info, arity));
    fill(f, pos, value);
    value
}

/// A symbol-keyed builtin method named `name` (`"[Symbol.match]"`) at `pos`:
/// the function the symbol installers make (name and length, no other bag).
pub(crate) fn symbol_method(
    f: DeclFill,
    pos: u32,
    name: &str,
    info: *const JsFunctionInfo,
    arity: u32,
) {
    let _no_move = crate::gc::GcSuppressScope::new();
    let closure = crate::closure::js_closure_alloc(info, 0);
    if !closure.is_null() {
        super::native_module::set_bound_native_closure_name(closure, name);
        super::native_module::set_builtin_closure_length(closure as usize, arity);
    }
    fill(f, pos, boxed(closure));
}

/// How a getter's function is made: as the ECMA-262 installers make it
/// (`name`/`length` read-only attributes recorded) or as the WebIDL ones do
/// (not constructable).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Getter {
    Ecma,
    Web,
}

/// A getter-only accessor for key `key` at `pos`: its slot holds the
/// accessor pair, as every accessor key's slot does.
pub(crate) fn getter(f: DeclFill, pos: u32, key: &str, info: *const JsFunctionInfo, style: Getter) {
    unsafe {
        let _no_move = crate::gc::GcSuppressScope::new();
        let closure = crate::closure::js_closure_alloc(info, 0);
        if closure.is_null() {
            return;
        }
        // Its family first (a WebIDL getter has no `prototype`), then its
        // name and length.
        if style == Getter::Web {
            super::native_module::set_builtin_closure_non_constructable(closure as usize);
        }
        super::native_module::set_bound_native_closure_name(closure, &format!("get {key}"));
        super::native_module::set_builtin_closure_length(closure as usize, 0);
        match style {
            Getter::Web => {}
            // `name` and `length` already carry the intrinsic attributes
            // (`{ writable: false, enumerable: false, configurable: true }`),
            // in the bag the naming defined or, bag-less, from the family word.
            Getter::Ecma => {}
        }
        let pair = super::accessor_pair::pair_from(&super::AccessorDescriptor {
            get: crate::value::js_nanbox_pointer(closure as i64).to_bits(),
            set: 0,
        });
        let pair = super::accessor_pair::pair_new(pair);
        fill(f, pos, crate::value::js_nanbox_pointer(pair as i64));
    }
}

/// A string data value at `pos` (a `@@toStringTag`, `Error.prototype.name`).
pub(crate) fn string(f: DeclFill, pos: u32, text: &str) {
    let s = crate::string::js_string_from_bytes(text.as_ptr(), text.len() as u32);
    fill(
        f,
        pos,
        f64::from_bits(crate::js_nanbox_string(s as i64).to_bits()),
    );
}
