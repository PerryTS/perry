use super::*;

extern "C" fn step(
    _: *const crate::closure::ClosureHeader,
    _: crate::closure::JsThis,
    value: f64,
    _: f64,
) -> f64 {
    value
}

