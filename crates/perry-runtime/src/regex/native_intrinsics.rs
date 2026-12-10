//! Native RegExp adapters preserve the current Perex compiler/executor.
use super::{
    perex_api as api, perex_dispatch as dispatch,
    perex_runtime::{self as host, EngineError},
};
use crate::{
    gc::{RuntimeHandle, RuntimeHandleScope},
    value::{js_nanbox_pointer, js_nanbox_string, TAG_UNDEFINED},
};

/// The native constructor's source/flags access precedes newTarget.prototype;
/// their ToString follows it. Plain call reuse compares the actual called ctor.
pub(crate) fn construct(function: f64, args: &[f64], new_target: Option<f64>) -> f64 {
    let scope = RuntimeHandleScope::new();
    let function = scope.root_nanbox_f64(function);
    let new_target = scope.root_nanbox_f64(new_target.unwrap_or(function.get_nanbox_f64()));
    let pattern = scope.root_nanbox_f64(
        args.first()
            .copied()
            .unwrap_or(f64::from_bits(TAG_UNDEFINED)),
    );
    let flags = scope.root_nanbox_f64(
        args.get(1)
            .copied()
            .unwrap_or(f64::from_bits(TAG_UNDEFINED)),
    );
    let regexp_like = api::finish(dispatch::is_regexp(&pattern));
    construct_selected(
        &scope,
        &function,
        &new_target,
        &pattern,
        &flags,
        regexp_like,
        false,
    )
}
pub(crate) fn call(function: f64, pattern: f64, flags: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let function = scope.root_nanbox_f64(function);
    let pattern = scope.root_nanbox_f64(pattern);
    let flags = scope.root_nanbox_f64(flags);
    let regexp_like = api::finish(dispatch::is_regexp(&pattern));
    construct_selected(
        &scope,
        &function,
        &function,
        &pattern,
        &flags,
        regexp_like,
        true,
    )
}
fn construct_selected(
    scope: &RuntimeHandleScope,
    function: &RuntimeHandle<'_>,
    new_target: &RuntimeHandle<'_>,
    pattern: &RuntimeHandle<'_>,
    flags: &RuntimeHandle<'_>,
    regexp_like: bool,
    called: bool,
) -> f64 {
    if called && regexp_like && flags.get_nanbox_u64() == TAG_UNDEFINED {
        let constructor =
            scope.root_nanbox_f64(api::finish(dispatch::get(pattern, b"constructor")));
        if constructor.get_nanbox_u64() == function.get_nanbox_u64() {
            return pattern.get_nanbox_f64();
        }
    }
    let source = scope.root_nanbox_f64(pattern.get_nanbox_f64());
    let selected_flags = scope.root_nanbox_f64(flags.get_nanbox_f64());
    if let Some(data) = super::regexp_data_of(pattern.get_nanbox_f64()) {
        unsafe {
            source.set_nanbox_f64(js_nanbox_string((*data).pattern_ptr as i64));
            if selected_flags.get_nanbox_u64() == TAG_UNDEFINED {
                selected_flags.set_nanbox_f64(js_nanbox_string((*data).flags_ptr as i64));
            }
        }
    } else if regexp_like {
        source.set_nanbox_f64(api::finish(dispatch::get(pattern, b"source")));
        if selected_flags.get_nanbox_u64() == TAG_UNDEFINED {
            selected_flags.set_nanbox_f64(api::finish(dispatch::get(pattern, b"flags")));
        }
    }
    let prototype = scope.root_nanbox_f64(
        crate::object::global_this::host_core_intrinsics::get_prototype_from_constructor(
            new_target.get_nanbox_f64(),
            28,
        ),
    );
    let source = scope.root_string_ptr(if source.get_nanbox_u64() == TAG_UNDEFINED {
        crate::string::js_string_from_bytes(b"".as_ptr(), 0)
    } else {
        api::finish::<*mut crate::string::StringHeader>(dispatch::to_string(&source)).cast_const()
    });
    let flags = scope.root_string_ptr(if selected_flags.get_nanbox_u64() == TAG_UNDEFINED {
        crate::string::js_string_from_bytes(b"".as_ptr(), 0)
    } else {
        api::finish::<*mut crate::string::StringHeader>(dispatch::to_string(&selected_flags))
            .cast_const()
    });
    let data = api::finish(source.with_const_ptr(|source| {
        flags.with_const_ptr(|flags| super::perex_construct::new_data(scope, source, flags))
    }));
    js_nanbox_pointer(super::instance::new_with_prototype(&data, prototype.get_nanbox_f64()) as i64)
}

/// Actual builtin exec; a custom public exec is intentionally not looked up.
pub(crate) fn exec(function: f64, receiver: f64, argument: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let function = scope.root_nanbox_f64(function);
    let receiver = scope.root_nanbox_f64(receiver);
    let argument = scope.root_nanbox_f64(argument);
    if super::regexp_data_of(receiver.get_nanbox_f64()).is_none() {
        crate::object::throw_object_type_error(b"RegExp exec requires a RegExp matcher");
    }
    let input = scope.root_string_ptr(
        api::finish::<*mut crate::string::StringHeader>(dispatch::to_string(&argument))
            .cast_const(),
    );
    let constructor = scope.root_nanbox_f64(
        crate::object::global_this::host_regexp_intrinsics::owner_prototype(
            function.get_nanbox_f64(),
            128,
        ),
    );
    let found = api::finish(api::execute_rooted_observed(
        &receiver,
        &input,
        api::ExecOutput::Object,
        &mut perex::Budget::new(api::WORK),
        &super::perex_memory::MemoryBudget::new(api::SCRATCH_BYTES),
        &mut host::poll,
        None,
        Some(&constructor),
    ));
    found.map_or(f64::from_bits(crate::value::TAG_NULL), |found| {
        js_nanbox_pointer(found.array as i64)
    })
}
pub(crate) fn recompile(receiver: f64, pattern: f64, flags: f64) -> f64 {
    if super::regexp_data_of(receiver).is_none() {
        crate::object::throw_object_type_error(b"RegExp compile requires a RegExp matcher");
    }
    super::perex_construct::recompile(
        crate::value::js_nanbox_get_pointer(receiver) as *mut super::RegExpHeader,
        pattern,
        flags,
    )
}
pub(crate) fn legacy_initialize(constructor: &RuntimeHandle<'_>) {
    super::native_legacy::initialize(constructor);
}
pub(crate) fn legacy_get(constructor: &RuntimeHandle<'_>, slot: u32) -> f64 {
    super::native_legacy::get(constructor, slot)
}
pub(crate) fn legacy_set(constructor: &RuntimeHandle<'_>, value: f64) {
    super::native_legacy::set_input(constructor, value);
}
pub(crate) fn match_all(owner: f64, receiver: f64, arg: f64) -> Result<f64, EngineError> {
    super::match_all::regexp_owned(receiver, arg, Some(owner))
}
pub(crate) fn split(owner: f64, receiver: f64, arg: f64, limit: f64) -> Result<f64, EngineError> {
    super::perex_split::regexp_owned(receiver, arg, limit, Some(owner))
}
