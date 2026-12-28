//! The public generator is the sole root of its resume record and captures,
//! including the record's prototype control (its owner function while the
//! original prototype is unmaterialized).
use super::*;

extern "C" fn owner_body(
    _: *const crate::closure::ClosureHeader,
    _: crate::closure::JsThis,
) -> f64 {
    f64::from_bits(crate::value::TAG_UNDEFINED)
}
extern "C" fn resume_body(
    c: *const crate::closure::ClosureHeader,
    _: crate::closure::JsThis,
    _: f64,
    _: f64,
) -> f64 {
    crate::closure::js_closure_get_capture_f64(c, CHILD)
}

/// The first user capture after the six record controls.
const CHILD: u32 = 6;
/// The record's prototype control (`generator_state::PROTO_SLOT`).
const PROTO: u32 = 5;

fn make_generator() -> f64 {
    let scope = RuntimeHandleScope::new();
    let owner = scope.root_raw_mut_ptr(crate::closure::js_closure_alloc(
        crate::fn_info!(owner_body, 0; with_flags(crate::closure::FN_GENERATOR)),
        0,
    ));
    let state = scope.root_raw_mut_ptr(crate::closure::js_closure_alloc(
        crate::fn_info!(resume_body, 2),
        7,
    ));
    let child = crate::object::js_object_alloc(0, 1);
    crate::object::js_object_set_field(child, 0, crate::value::JSValue::number(42.0));
    state.with_mut_ptr(|state| {
        crate::closure::js_closure_set_capture_f64(
            state,
            CHILD,
            crate::value::js_nanbox_pointer(child as i64),
        )
    });
    state.with_mut_ptr::<crate::closure::ClosureHeader, _>(|state| {
        owner.with_const_ptr::<crate::closure::ClosureHeader, _>(|owner| {
            crate::object::js_generator_create(crate::value::js_nanbox_pointer(state as i64), owner)
        })
    })
}
