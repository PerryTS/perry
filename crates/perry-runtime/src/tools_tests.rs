use super::*;
use crate::gc::RuntimeHandleScope;
use crate::object::ObjectHeader;
use crate::value::js_nanbox_pointer;

extern "C" fn add(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    a: f64,
    b: f64,
) -> f64 {
    a + b
}

extern "C" fn later(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    a: f64,
) -> f64 {
    js_nanbox_pointer(crate::promise::js_promise_resolved(a * 10.0) as i64)
}

extern "C" fn count_undefined(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    a: f64,
    b: f64,
    c: f64,
    d: f64,
) -> f64 {
    [a, b, c, d]
        .iter()
        .filter(|v| v.to_bits() == crate::value::TAG_UNDEFINED)
        .count() as f64
}

fn dispatch(id: &str, args: &str) -> String {
    let id = CString::new(id).unwrap();
    let args = CString::new(args).unwrap();
    unsafe {
        let json = perry_intent_dispatch(id.as_ptr(), args.as_ptr());
        let out = CStr::from_ptr(json).to_string_lossy().into_owned();
        perry_intent_free(json);
        out
    }
}

/// Registers `Calc.add`, `Calc.later` and `Calc.probe` as static tools of a fresh object
/// that only the table keeps alive.
fn register_calc() {
    let scope = RuntimeHandleScope::new();
    let calc = scope.root_raw_mut_ptr(crate::object::js_object_alloc(0, 3));
    for (name, method) in [
        (
            "probe",
            crate::closure::js_closure_alloc(crate::fn_info!(count_undefined, 4), 0),
        ),
        (
            "add",
            crate::closure::js_closure_alloc(crate::fn_info!(add, 2), 0),
        ),
        (
            "later",
            crate::closure::js_closure_alloc(crate::fn_info!(later, 1), 0),
        ),
    ] {
        let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
        calc.with_mut_ptr(|p: *mut ObjectHeader| {
            crate::object::js_object_set_field_by_name(p, key, js_nanbox_pointer(method as i64))
        });
    }
    let class = calc.with_mut_ptr(|p: *mut ObjectHeader| js_nanbox_pointer(p as i64));
    js_perry_tool_register(
        js_string("Calc.add"),
        class,
        js_string("add"),
        js_string("a,b"),
        f64::from_bits(TAG_TRUE),
        js_string(r#"{"name":"Calc-add","inputSchema":{"type":"object"}}"#),
    );
    js_perry_tool_register(
        js_string("Calc.later"),
        class,
        js_string("later"),
        js_string("n"),
        f64::from_bits(TAG_TRUE),
        js_string(r#"{"name":"Calc-later"}"#),
    );
    js_perry_tool_register(
        js_string("Calc.probe"),
        class,
        js_string("probe"),
        js_string("toString,constructor,valueOf,__proto__"),
        f64::from_bits(TAG_TRUE),
        js_string(""),
    );
}

#[test]
fn the_c_entry_calls_registered_tools_by_id() {
    register_calc();
    crate::gc::js_gc_collect();
    assert_eq!(dispatch("Calc.add", r#"{"a":2,"b":3}"#), r#"{"result":5}"#);
    assert_eq!(dispatch("Calc.later", r#"{"n":4}"#), r#"{"result":40}"#);
}

#[test]
fn the_c_entry_reports_errors_as_json() {
    register_calc();
    assert_eq!(
        dispatch("Calc.nope", "{}"),
        r#"{"error":"Error: unknown tool `Calc.nope`"}"#
    );
    assert_eq!(
        dispatch("Calc.add", "[1, 2]"),
        r#"{"error":"Error: tool arguments must be a JSON object"}"#
    );
    assert!(dispatch("Calc.add", "{bad").starts_with(r#"{"error":"SyntaxError: "#));
}

#[test]
fn arguments_come_only_from_own_properties() {
    register_calc();
    assert_eq!(dispatch("Calc.probe", "{}"), r#"{"result":4}"#);
    assert_eq!(
        dispatch("Calc.probe", r#"{"valueOf":1,"__proto__":2}"#),
        r#"{"result":2}"#
    );
}

#[cfg(unix)]
fn mcp(line: &str) -> Option<String> {
    super::mcp::reply(line)
}

#[cfg(unix)]
#[test]
fn the_mcp_server_initializes_and_lists_named_tools() {
    register_calc();
    let init = mcp(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26"}}"#).unwrap();
    assert!(init.contains(r#""protocolVersion":"2025-03-26""#), "{init}");
    assert!(init.contains(r#""capabilities":{"tools":{}}"#), "{init}");
    let newest = mcp(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"1999-01-01"}}"#).unwrap();
    assert!(
        newest.contains(r#""protocolVersion":"2025-06-18""#),
        "{newest}"
    );
    assert_eq!(
        mcp(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#),
        None
    );
    assert_eq!(
        mcp(r#"{"jsonrpc":"2.0","id":"l","method":"tools/list"}"#).unwrap(),
        r#"{"id":"l","jsonrpc":"2.0","result":{"tools":[{"inputSchema":{"type":"object"},"name":"Calc-add"},{"name":"Calc-later"}]}}"#
    );
}

#[cfg(unix)]
#[test]
fn the_mcp_server_calls_tools_through_the_table() {
    register_calc();
    let call = |params: &str| {
        mcp(&format!(
            r#"{{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{params}}}"#
        ))
        .unwrap()
    };
    assert_eq!(
        call(r#"{"name":"Calc-later","arguments":{"n":4}}"#),
        r#"{"id":7,"jsonrpc":"2.0","result":{"content":[{"text":"40","type":"text"}],"isError":false}}"#
    );
    assert_eq!(
        call(r#"{"name":"Calc-add","arguments":[1]}"#),
        r#"{"id":7,"jsonrpc":"2.0","result":{"content":[{"text":"Error: tool arguments must be a JSON object","type":"text"}],"isError":true}}"#
    );
    assert_eq!(
        call(r#"{"name":"Calc-probe"}"#),
        r#"{"error":{"code":-32602,"message":"unknown tool `Calc-probe`"},"id":7,"jsonrpc":"2.0"}"#
    );
    assert_eq!(
        mcp(r#"{"jsonrpc":"2.0","id":8,"method":"resources/list"}"#).unwrap(),
        r#"{"error":{"code":-32601,"message":"method not found"},"id":8,"jsonrpc":"2.0"}"#
    );
    assert!(mcp("{oops").unwrap().contains(r#""code":-32700"#));
    let invalid =
        r#"{"error":{"code":-32600,"message":"invalid request"},"id":null,"jsonrpc":"2.0"}"#;
    assert_eq!(mcp("42").unwrap(), invalid);
    assert_eq!(mcp(r#"{"jsonrpc":"2.0","id":9}"#).unwrap(), invalid);
    assert_eq!(
        mcp(r#"{"jsonrpc":"2.0","id":9,"method":3}"#).unwrap(),
        invalid
    );
    assert_eq!(
        mcp(r#"{"jsonrpc":"2.0","method":"notifications/cancelled"}"#),
        None
    );
}

#[test]
fn retiring_an_arena_removes_only_its_tool_receivers() {
    register_calc();
    let class = TOOLS.lock().unwrap()[0].class;
    let addr = (class.to_bits() & crate::value::POINTER_MASK) as usize;
    crate::arena::thread_exit::release_freed_ranges(&[(addr + 8, addr + 16)]);
    assert_eq!(TOOLS.lock().unwrap().len(), 3);
    crate::arena::thread_exit::release_freed_ranges(&[(addr, addr + 8)]);
    assert!(TOOLS.lock().unwrap().is_empty());
}
