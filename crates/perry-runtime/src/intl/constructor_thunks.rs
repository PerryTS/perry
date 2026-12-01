//! The `Intl.*` constructor natives (split out of `intl.rs` for the
//! file-size gate; unchanged).

use super::*;

/// A call of the `[[Construct]]`-only `Intl.<name>`: a TypeError without `new`.
pub(super) fn construct_only_instance(
    name: &str,
    kind: &str,
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    rest: f64,
) -> f64 {
    let scope = gc::RuntimeHandleScope::new();
    let closure = scope.root_raw_const_ptr(closure);
    let this = scope.root_nanbox_f64(this.as_f64());
    let rest = scope.root_nanbox_f64(rest);
    closure.with_const_ptr(|closure| require_new_target(name, closure, this.get_nanbox_f64()));
    closure.with_const_ptr(|closure| {
        make_instance_this(
            closure,
            crate::closure::JsThis::from_f64(this.get_nanbox_f64()),
            kind,
            rest_arg(rest.get_nanbox_f64(), 0),
            rest_arg(rest.get_nanbox_f64(), 1),
        )
    })
}

pub(crate) extern "C" fn number_format_constructor_thunk(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    rest: f64,
) -> f64 {
    make_instance_this(
        closure,
        this,
        KIND_NUMBER,
        rest_arg(rest, 0),
        rest_arg(rest, 1),
    )
}

pub(crate) extern "C" fn date_time_format_constructor_thunk(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    rest: f64,
) -> f64 {
    make_instance_this(
        closure,
        this,
        KIND_DATE_TIME,
        rest_arg(rest, 0),
        rest_arg(rest, 1),
    )
}

pub(crate) extern "C" fn collator_constructor_thunk(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    rest: f64,
) -> f64 {
    make_instance_this(
        closure,
        this,
        KIND_COLLATOR,
        rest_arg(rest, 0),
        rest_arg(rest, 1),
    )
}

pub(crate) extern "C" fn segmenter_constructor_thunk(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    rest: f64,
) -> f64 {
    construct_only_instance("Segmenter", KIND_SEGMENTER, closure, this, rest)
}

pub(crate) extern "C" fn list_format_constructor_thunk(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    rest: f64,
) -> f64 {
    construct_only_instance("ListFormat", KIND_LIST_FORMAT, closure, this, rest)
}

pub(crate) extern "C" fn relative_time_format_constructor_thunk(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    rest: f64,
) -> f64 {
    construct_only_instance(
        "RelativeTimeFormat",
        KIND_RELATIVE_TIME,
        closure,
        this,
        rest,
    )
}

pub(crate) extern "C" fn plural_rules_constructor_thunk(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    rest: f64,
) -> f64 {
    construct_only_instance("PluralRules", KIND_PLURAL_RULES, closure, this, rest)
}
