use super::*;

struct Hook<'a>(crate::gc::RuntimeHandle<'a>);
impl Drop for Hook<'_> {
    fn drop(&mut self) {
        crate::async_hooks::js_async_hook_disable(crate::value::js_nanbox_get_pointer(
            self.0.get_nanbox_f64(),
        ));
        crate::async_hooks::reset_for_tests();
    }
}
extern "C-unwind" fn canonical_loan_promise_init(
    closure: *const crate::closure::ClosureHeader,
    _: crate::closure::JsThis,
    _: f64,
    kind: f64,
    _: f64,
    _: f64,
) -> f64 {
    if string(kind) != "PROMISE" {
        return undefined();
    }
    let scope = RuntimeHandleScope::new();
    let mode = crate::closure::js_closure_get_capture_f64(closure, 0);
    let value = scope.root_nanbox_f64(crate::closure::js_closure_get_capture_f64(closure, 1));
    if mode == 1.0 {
        method(value.get_nanbox_f64(), b"dispose");
    }
    crate::gc::gc_collect_minor();
    if mode == 0.0 {
        crate::exception::test_throw(value.get_nanbox_f64());
    }
    undefined()
}
fn install_loan_init_hook<'a>(scope: &'a RuntimeHandleScope, mode: f64, value: f64) -> Hook<'a> {
    let value = scope.root_nanbox_f64(value);
    let callback = scope.root_raw_mut_ptr(crate::closure::js_closure_alloc(
        crate::fn_info!(unwind canonical_loan_promise_init, 4),
        2,
    ));
    crate::closure::js_closure_set_capture_f64(callback.get_raw_mut_ptr(), 0, mode);
    crate::closure::js_closure_set_capture_f64(
        callback.get_raw_mut_ptr(),
        1,
        value.get_nanbox_f64(),
    );
    let options = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(
        crate::object::js_object_alloc(0, 0) as i64,
    ));
    set_field(
        options.get_nanbox_f64(),
        b"init",
        crate::value::js_nanbox_pointer(
            callback.get_raw_mut_ptr::<crate::closure::ClosureHeader>() as i64,
        ),
    );
    let hook = scope.root_nanbox_f64(crate::async_hooks::js_async_hooks_create_hook(
        options.get_nanbox_f64(),
    ));
    crate::async_hooks::js_async_hook_enable(crate::value::js_nanbox_get_pointer(
        hook.get_nanbox_f64(),
    ));
    Hook(hook)
}
