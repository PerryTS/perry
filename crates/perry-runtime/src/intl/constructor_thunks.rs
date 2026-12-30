//! The `Intl.*` constructor natives (split out of `intl.rs` for the
//! file-size gate; unchanged).

use super::*;

/// A call of the `[[Construct]]`-only `Intl.<name>`: a TypeError without `new`.
pub(super) fn construct_only_instance(
    name: &str,
    kind: &'static str,
    closure: *const ClosureHeader,
    rest: f64,
) -> f64 {
    let new_target = own_new_target(closure);
    require_new_target(name, new_target);
    make_instance_this(
        closure,
        crate::closure::JsThis::UNDEFINED,
        new_target,
        kind,
        rest_arg(rest, 0),
        rest_arg(rest, 1),
    )
}

pub(crate) extern "C" fn number_format_constructor_thunk(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    rest: f64,
) -> f64 {
    make_instance_this(
        closure,
        this,
        own_new_target(closure),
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
        own_new_target(closure),
        KIND_DATE_TIME,
        rest_arg(rest, 0),
        rest_arg(rest, 1),
    )
}

pub(crate) extern "C" fn collator_constructor_thunk(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    rest: f64,
) -> f64 {
    make_instance_this(
        closure,
        crate::closure::JsThis::UNDEFINED,
        own_new_target(closure),
        KIND_COLLATOR,
        rest_arg(rest, 0),
        rest_arg(rest, 1),
    )
}

pub(crate) extern "C" fn segmenter_constructor_thunk(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    rest: f64,
) -> f64 {
    construct_only_instance("Segmenter", KIND_SEGMENTER, closure, rest)
}

pub(crate) extern "C" fn list_format_constructor_thunk(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    rest: f64,
) -> f64 {
    construct_only_instance("ListFormat", KIND_LIST_FORMAT, closure, rest)
}

pub(crate) extern "C" fn relative_time_format_constructor_thunk(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    rest: f64,
) -> f64 {
    construct_only_instance("RelativeTimeFormat", KIND_RELATIVE_TIME, closure, rest)
}

pub(crate) extern "C" fn plural_rules_constructor_thunk(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    rest: f64,
) -> f64 {
    construct_only_instance("PluralRules", KIND_PLURAL_RULES, closure, rest)
}
