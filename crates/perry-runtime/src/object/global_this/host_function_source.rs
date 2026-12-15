//! The native realm installs and admits the same source reader as Function.prototype.

use crate::closure::JsFunctionInfo;

pub(crate) static TO_STRING: &JsFunctionInfo = crate::fn_info!(
    reference import crate::object::global_this::array_error::function_prototype_to_string_thunk, 0;
    with_name("toString"), with_declared(0), with_flags(crate::closure::FN_BUILTIN | crate::closure::FN_NON_CONSTRUCTOR)
);
