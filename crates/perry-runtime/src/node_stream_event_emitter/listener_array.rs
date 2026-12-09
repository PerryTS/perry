//! Node tracks active emits on the listener array itself
//! (`handler[kEmitting]++` before the walk, `--` in its `finally`). A
//! listener may alias that array from another event map or inspect it
//! through a setter; `_addListener` and `removeListener` copy a list whose
//! count is above zero (`ensure_mutable_listener_array`).
use super::*;
use crate::gc::RuntimeHandle;

pub(super) fn step_emitting(list: &RuntimeHandle<'_>, increment: bool) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let key = scope.root_nanbox_f64(k_emitting());
    unsafe {
        let count = crate::symbol::js_object_get_symbol_property(
            list.get_nanbox_f64(),
            key.get_nanbox_f64(),
        );
        let numeric = crate::value::js_to_numeric(count);
        let new_count = crate::value::js_numeric_step(numeric, i32::from(increment));
        crate::symbol::set_symbol_property_with_strictness(
            list.get_nanbox_f64(),
            key.get_nanbox_f64(),
            new_count,
            1,
        );
    }
}
