//! `[util.inspect.custom]` hooks inside a Proxy whose own hook returned it.

use super::format_jsvalue;
use crate::closure::{js_closure_alloc, ClosureHeader};
use crate::codegen_abi::JsThis;
use crate::gc::RuntimeHandleScope;

extern "C" fn return_this(
    _closure: *const ClosureHeader,
    this: JsThis,
    _depth: f64,
    _options: f64,
    _inspect: f64,
) -> f64 {
    this.as_f64()
}

extern "C" fn print_money(
    _closure: *const ClosureHeader,
    _this: JsThis,
    _depth: f64,
    _options: f64,
    _inspect: f64,
) -> f64 {
    let text = "Money<5>";
    let text = crate::string::js_string_from_bytes(text.as_ptr(), text.len() as u32);
    crate::value::js_nanbox_string(text as i64)
}

/// The target's hook is skipped once; the hook of a value it holds still runs.
#[test]
fn a_nested_hook_runs_when_the_target_hook_returns_the_proxy() {
    let _live = crate::gc::GcSuppressScope::new();
    let scope = RuntimeHandleScope::new();
    let object = || crate::value::js_nanbox_pointer(crate::object::js_object_alloc(0, 1) as i64);
    let name = "nodejs.util.inspect.custom";
    let name = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
    // SAFETY: the argument is a string.
    let custom =
        unsafe { crate::symbol::js_symbol_for(crate::value::js_nanbox_string(name as i64)) };
    let put_hook = |object: f64, info| {
        let hook = crate::value::js_nanbox_pointer(js_closure_alloc(info, 0) as i64);
        // SAFETY: a live object, a registered symbol and a live closure.
        unsafe { crate::symbol::js_object_set_symbol_property(object, custom, hook) };
    };

    let money = scope.root_nanbox_f64(object());
    put_hook(
        money.get_nanbox_f64(),
        crate::fn_info!(print_money, 3; with_declared(3)),
    );
    let target = scope.root_nanbox_f64(object());
    let key = crate::string::js_string_from_bytes("price".as_ptr(), 5);
    crate::object::js_object_set_field_by_name(
        crate::value::js_nanbox_get_pointer(target.get_nanbox_f64()) as *mut _,
        key,
        money.get_nanbox_f64(),
    );
    put_hook(
        target.get_nanbox_f64(),
        crate::fn_info!(return_this, 3; with_declared(3)),
    );

    let proxy = crate::proxy::js_proxy_new(target.get_nanbox_f64(), object());
    let text = format_jsvalue(proxy, 0);
    assert!(text.starts_with("Proxy({"), "got {text}");
    assert!(text.contains("price: Money<5>"), "got {text}");
}
