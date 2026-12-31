//! In-crate unit tests for the #6559 interpreter: subset semantics + the
//! host bridge in both directions. The heavier end-to-end proof (real ajv /
//! fast-json-stringify / find-my-way through a compiled binary) lives in
//! `crates/perry/tests/issue_6559_*.rs`.

use super::*;

fn dyn_fn(args: &[&str]) -> f64 {
    let owned: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    dyn_function_from_strings(&owned)
}

fn call(f: f64, args: &[f64]) -> f64 {
    unsafe {
        crate::closure::js_native_call_value(
            f,
            crate::closure::plain_call_receiver(),
            args.as_ptr(),
            args.len(),
        )
    }
}

fn num(n: f64) -> f64 {
    f64::from_bits(crate::value::JSValue::number(n).bits())
}

fn string(s: &str) -> f64 {
    super::bridge::make_string(s)
}

fn as_str(v: f64) -> String {
    super::bridge::read_string(v).expect("expected a string value")
}

fn as_num(v: f64) -> f64 {
    let jv = crate::value::JSValue::from_bits(v.to_bits());
    {
        assert!(
            jv.is_number(),
            "expected a number, got bits {:x}",
            v.to_bits()
        );
        v
    }
}

fn truthy(v: f64) -> bool {
    crate::value::js_is_truthy(v) != 0
}

/// Run `f` under a Rust-side landing pad; `Err(exception)` when it throws.
/// Same setjmp idiom as the interpreter's own try/catch.
fn catch_throw(f: impl FnOnce() -> f64) -> Result<f64, f64> {
    crate::exception::catch_js_throw(f)
}

fn error_message(exc: f64) -> String {
    let msg = super::bridge::get_member(exc, "message");
    super::bridge::read_string(msg).unwrap_or_default()
}

// ── core evaluation ────────────────────────────────────────────────────────

#[test]
fn returns_arithmetic_on_parameters() {
    let f = dyn_fn(&["a", "b", "return a * 10 + b"]);
    let r = call(f, &[num(4.0), num(2.0)]);
    assert_eq!(as_num(r), 42.0);
}

/// #10424: a rest parameter collects the trailing arguments — on the
/// constructed function and on a function declared inside its body. The
/// interpreter used to refuse it at construction.
#[test]
fn rest_parameters_collect_trailing_arguments() {
    let f = dyn_fn(&["a", "...rest", "return a + rest.length * 10 + rest[1]"]);
    let r = call(f, &[num(1.0), num(2.0), num(3.0), num(4.0)]);
    assert_eq!(as_num(r), 34.0);
    let r = call(f, &[num(1.0)]);
    assert!(as_num(r).is_nan(), "rest is empty, so rest[1] is undefined");

    let inner = dyn_fn(&["return ((...xs) => xs.length)(7, 8, 9)"]);
    assert_eq!(as_num(call(inner, &[])), 3.0);
}

#[test]
fn empty_body_returns_undefined_zod_probe() {
    // zod's JIT probe is `new Function("")` — it must now SUCCEED and yield a
    // callable that returns undefined.
    let f = dyn_fn(&[""]);
    let r = call(f, &[]);
    assert!(crate::value::JSValue::from_bits(r.to_bits()).is_undefined());
}

#[test]
fn loops_conditionals_and_compound_assignment() {
    let f = dyn_fn(&[
        "n",
        r#"
        let total = 0;
        for (let i = 0; i < n; i++) {
            if (i % 2 === 0) { total += i; } else { total -= 1; }
        }
        let j = n;
        while (j > 0) { j--; total += 1; }
        do { total += 100; } while (false);
        return total;
        "#,
    ]);
    // n=5: evens 0+2+4=6, odds -1*2=-2, +5 (while), +100 → 109
    let r = call(f, &[num(5.0)]);
    assert_eq!(as_num(r), 109.0);
}

#[test]
fn string_concat_and_template_literals() {
    let f = dyn_fn(&[
        "name",
        "n",
        r#"return `hello ${name}, you have ${n + 1} items` + "!";"#,
    ]);
    let r = call(f, &[string("ada"), num(2.0)]);
    assert_eq!(as_str(r), "hello ada, you have 3 items!");
}

#[test]
fn object_and_array_literals_with_member_access() {
    let f = dyn_fn(&[
        "k",
        r#"
        const obj = { a: 1, ["dyn" + "amic"]: 2, nested: { deep: [10, 20, 30] } };
        const arr = [obj.a, obj.dynamic, obj.nested.deep[k]];
        return arr[0] + arr[1] + arr[2];
        "#,
    ]);
    let r = call(f, &[num(2.0)]);
    assert_eq!(as_num(r), 33.0);
}

#[test]
fn shorthand_props_and_spread() {
    let f = dyn_fn(&[
        "iss",
        r#"
        const path = ["name"];
        const copy = { ...iss, path: ["prefix", ...path] };
        return copy.code + ":" + copy.path.join("/");
        "#,
    ]);
    let obj_idx = root_push(super::bridge::object_new());
    super::bridge::set_member(root_get(obj_idx), "code", string("invalid_type"));
    let r = call(f, &[root_get(obj_idx)]);
    roots_truncate(obj_idx);
    assert_eq!(as_str(r), "invalid_type:prefix/name");
}

#[test]
fn switch_with_fallthrough_and_default() {
    let f = dyn_fn(&[
        "x",
        r#"
        let out = "";
        switch (x) {
            case 1: out += "one ";
            case 2: out += "two"; break;
            case 3: out += "three"; break;
            default: out += "other";
        }
        return out;
        "#,
    ]);
    assert_eq!(as_str(call(f, &[num(1.0)])), "one two");
    let f2 = dyn_fn(&[
        "x",
        r#"
        switch (x) { case 3: return "three"; default: return "other"; }
        "#,
    ]);
    assert_eq!(as_str(call(f2, &[num(9.0)])), "other");
}

#[test]
fn labeled_break_out_of_nested_loops() {
    // ajv's uniqueItems duplicate scan: `outer0: for(;i--;){ for(j=i;j--;) {
    // … break outer0; } }`.
    let f = dyn_fn(&[
        "arr",
        r#"
        let i = arr.length;
        let j;
        let dup = -1;
        outer0:
        for (; i--;) {
            for (j = i; j--;) {
                if (arr[i] === arr[j]) { dup = i; break outer0; }
            }
        }
        return dup;
        "#,
    ]);
    let arr_idx = root_push(super::bridge::array_new());
    for v in ["a", "b", "a", "c"] {
        super::bridge::array_push_rooted(arr_idx, string(v));
    }
    let r = call(f, &[root_get(arr_idx)]);
    roots_truncate(arr_idx);
    assert_eq!(as_num(r), 2.0);
}

#[test]
fn for_in_enumerates_own_keys() {
    let f = dyn_fn(&[
        "data",
        r#"
        let out = "";
        for (const key in data) {
            if (!(key === "street" || key === "zip")) { out += key + ";"; }
        }
        return out;
        "#,
    ]);
    let obj_idx = root_push(super::bridge::object_new());
    super::bridge::set_member(root_get(obj_idx), "street", string("main"));
    super::bridge::set_member(root_get(obj_idx), "extra", num(1.0));
    super::bridge::set_member(root_get(obj_idx), "zip", string("12345"));
    let r = call(f, &[root_get(obj_idx)]);
    roots_truncate(obj_idx);
    assert_eq!(as_str(r), "extra;");
}

#[test]
fn typeof_equality_and_logical_ops() {
    let f = dyn_fn(&[
        "data",
        r#"
        return (typeof data == "number") && (!(data % 1) && !isNaN(data)) && isFinite(data);
        "#,
    ]);
    assert!(truthy(call(f, &[num(7.0)])));
    assert!(!truthy(call(f, &[num(7.5)])));
    assert!(!truthy(call(f, &[string("7")])));
}

#[test]
fn typeof_of_undeclared_identifier_does_not_throw() {
    let f = dyn_fn(&["return typeof totallyMissingIdent"]);
    assert_eq!(as_str(call(f, &[])), "undefined");
}

#[test]
fn ternary_nullish_and_optional_chaining() {
    let f = dyn_fn(&[
        "o",
        r#"return (o?.x ?? "fallback") + ":" + (o ? "y" : "n");"#,
    ]);
    let r = call(f, &[f64::from_bits(crate::value::TAG_NULL)]);
    assert_eq!(as_str(r), "fallback:n");
    let obj_idx = root_push(super::bridge::object_new());
    super::bridge::set_member(root_get(obj_idx), "x", string("val"));
    let r2 = call(f, &[root_get(obj_idx)]);
    roots_truncate(obj_idx);
    assert_eq!(as_str(r2), "val:y");
}

// ── functions, closures, recursion ─────────────────────────────────────────

#[test]
fn named_function_expression_recursion_and_expando() {
    // ajv's exact shape: `return function validateN(...) { …
    // validateN.errors = …; return … }` — the name binds inside the body and
    // expando properties stick on the returned closure.
    let f = dyn_fn(&[r#"
        return function fact(n) {
            if (n <= 1) { fact.calls = (fact.calls || 0) + 1; return 1; }
            return n * fact(n - 1);
        };
        "#]);
    let fact_idx = root_push(call(f, &[]));
    let r = call(root_get(fact_idx), &[num(5.0)]);
    assert_eq!(as_num(r), 120.0);
    let calls = super::bridge::get_member(root_get(fact_idx), "calls");
    roots_truncate(fact_idx);
    assert_eq!(as_num(calls), 1.0);
}

#[test]
fn interpreted_functions_and_classes_keep_their_declared_names() {
    for (source, expected) in [
        ("return function Named() {};", "Named"),
        ("function Declared() {} return Declared;", "Declared"),
        ("return class Widget {};", "Widget"),
    ] {
        let factory = dyn_fn(&[source]);
        let value_idx = root_push(call(factory, &[]));
        let name = bridge::get_member(root_get(value_idx), "name");
        assert_eq!(as_str(name), expected, "source: {source}");
        roots_truncate(value_idx);
    }
}

#[test]
fn closures_capture_interpreter_scope() {
    let f = dyn_fn(&[r#"
        let count = 0;
        const inc = function () { count += 1; return count; };
        inc(); inc();
        const get = () => count;
        return get();
        "#]);
    assert_eq!(as_num(call(f, &[])), 2.0);
}

#[test]
fn function_declarations_hoist() {
    let f = dyn_fn(&[
        "x",
        r#"
        return helper(x) + 1;
        function helper(v) { return v * 2; }
        "#,
    ]);
    assert_eq!(as_num(call(f, &[num(10.0)])), 21.0);
}

#[test]
fn default_and_destructured_parameters() {
    // The exact ajv validator signature shape:
    // `(data, {instancePath="", rootData=data} = {})`.
    let f = dyn_fn(&[
        "data",
        r#"{instancePath="", rootData=data}={}"#,
        r#"return instancePath + "|" + rootData;"#,
    ]);
    // Called with only `data` — the whole options object defaults.
    let r = call(f, &[string("D")]);
    assert_eq!(as_str(r), "|D");
    // Called with explicit options.
    let opts_idx = root_push(super::bridge::object_new());
    super::bridge::set_member(root_get(opts_idx), "instancePath", string("/name"));
    let r2 = call(f, &[string("D"), root_get(opts_idx)]);
    roots_truncate(opts_idx);
    assert_eq!(as_str(r2), "/name|D");
}

#[test]
fn var_hoisting_across_sibling_blocks() {
    // ajv re-`var`s `_valid0` in sibling blocks and reads it across them.
    let f = dyn_fn(&[
        "a",
        r#"
        if (a) { var _valid0 = "yes"; }
        else { var _valid0 = "no"; }
        return _valid0;
        "#,
    ]);
    assert_eq!(
        as_str(call(f, &[f64::from_bits(crate::value::TAG_TRUE)])),
        "yes"
    );
}

#[test]
fn sloppy_assignment_to_undeclared_identifier() {
    // find-my-way's generated matcher assigns the never-declared `value`.
    let f = dyn_fn(&[
        "c",
        r#"
        value = c + 1;
        return value * 2;
        "#,
    ]);
    assert_eq!(as_num(call(f, &[num(20.0)])), 42.0);
}

// ── exceptions ─────────────────────────────────────────────────────────────

#[test]
fn try_catch_finally_inside_interpreted_code() {
    let f = dyn_fn(&[
        "mode",
        r#"
        let log = "";
        try {
            log += "t";
            if (mode === 1) { throw new TypeError("boom"); }
            log += "T";
        } catch (e) {
            log += "c:" + e.message;
        } finally {
            log += "f";
        }
        return log;
        "#,
    ]);
    assert_eq!(as_str(call(f, &[num(0.0)])), "tTf");
    assert_eq!(as_str(call(f, &[num(1.0)])), "tc:boomf");
}

#[test]
fn interpreted_throw_escapes_to_host_catch() {
    let f = dyn_fn(&["throw new Error(\"escaped\")"]);
    let result = catch_throw(|| call(f, &[]));
    let exc = result.expect_err("interpreted throw must reach the host trap");
    assert_eq!(error_message(exc), "escaped");
}

#[test]
fn parse_error_throws_syntax_error() {
    // The #5206 fixture shape: `new Function("return (not json)")` — invalid
    // source must throw a catchable error at CONSTRUCTION time, like Node.
    let result = catch_throw(|| dyn_fn(&["return (not json)"]));
    let exc = result.expect_err("invalid source must throw");
    let name = super::bridge::get_member(exc, "name");
    assert_eq!(as_str(name), "SyntaxError");
}

#[test]
fn unsupported_construct_diagnostic_names_the_construct() {
    // A class getter is outside the interpreted class subset.
    let result = catch_throw(|| {
        let f = dyn_fn(&["return class { get x() { return 1; } }"]);
        call(f, &[])
    });
    let exc = result.expect_err("class getter must be rejected");
    let msg = error_message(exc);
    assert!(
        msg.contains("unsupported construct") && msg.contains("class"),
        "diagnostic must name the construct; got: {msg}"
    );
}

#[test]
fn generator_body_rejected_at_construction() {
    let result = catch_throw(|| dyn_fn(&["return function* g() { yield 1; }"]));
    // Lazy or eager, it must throw with the construct named. (Nested fn
    // expressions are checked at evaluation.)
    let exc = match result {
        Err(e) => e,
        Ok(f) => catch_throw(|| call(f, &[])).expect_err("generator must be rejected"),
    };
    let msg = error_message(exc);
    assert!(msg.contains("generator"), "got: {msg}");
}

#[test]
fn a_named_member_is_the_computed_one() {
    for (value, names) in [
        (
            "new TypeError('a')",
            "toString constructor hasOwnProperty message length",
        ),
        ("Promise.resolve(1)", "then constructor toString length"),
        ("1", "toFixed constructor valueOf length"),
        ("true", "toString constructor length"),
        ("'abc'", "slice constructor length"),
        ("[1, 2]", "map constructor length"),
        ("new ArrayBuffer(4)", "slice byteLength constructor length"),
        ("new Map()", "get size constructor length"),
        ("({ length: 'own' })", "length toString"),
    ] {
        for name in names.split(' ') {
            let source = format!("var v = {value}; return v.{name} === v['{name}']");
            let same = call(dyn_fn(&[source.as_str()]), &[]);
            assert!(bridge::truthy(same), "{value}.{name}");
        }
    }
}

// ── host bridging: interpreted → host ──────────────────────────────────────

extern "C" fn host_double_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    v: f64,
) -> f64 {
    num(as_num_raw(v) * 2.0)
}

fn as_num_raw(v: f64) -> f64 {
    v
}

fn host_double_fn() -> f64 {
    let fp = crate::fn_info!(host_double_thunk, 1; with_declared(1));
    let closure = crate::closure::js_closure_alloc_singleton(fp);
    crate::value::js_nanbox_pointer(closure as i64)
}

#[test]
fn interpreted_code_calls_host_function_parameter() {
    // The ajv scope pattern: generated code calls real host functions handed
    // in through the constructor parameters (format validators, func2, …).
    let f = dyn_fn(&["dbl", "x", "return dbl(x) + dbl(2)"]);
    let r = call(f, &[host_double_fn(), num(20.0)]);
    assert_eq!(as_num(r), 44.0);
}

#[test]
fn interpreted_code_calls_host_object_methods() {
    // scope.schema[i] / vErrors.push(err) / key.replace(...) shapes: method
    // dispatch on host arrays and strings.
    let f = dyn_fn(&[
        "scope",
        r#"
        const arr = scope.list;
        arr.push("x");
        const joined = arr.join(",");
        return joined.replace("b", "B") + "|" + scope.list.length;
        "#,
    ]);
    let scope_idx = root_push(super::bridge::object_new());
    let list_idx = root_push(super::bridge::array_new());
    super::bridge::array_push_rooted(list_idx, string("a"));
    super::bridge::array_push_rooted(list_idx, string("b"));
    super::bridge::set_member(root_get(scope_idx), "list", root_get(list_idx));
    let r = call(f, &[root_get(scope_idx)]);
    roots_truncate(scope_idx);
    assert_eq!(as_str(r), "a,B,x|3");
}

#[test]
fn interpreted_code_constructs_host_class_parameter() {
    // find-my-way: `new Function('NullObject', 'const fn = function
    // _createParamsObject(paramsArray){ const params = new NullObject(); … }')`
    // — `new` on a host value received as a parameter. Host stand-in: a
    // closure used as a constructor via the runtime's construct path is out
    // of unit-test scope (needs codegen class metadata), so this exercises
    // the interpreted-constructor path instead: `new` on an *interpreted*
    // function parameter.
    let make_ctor = dyn_fn(&[r#"
        return function Pair(a, b) { this.a = a; this.b = b; };
    "#]);
    let ctor_idx = root_push(call(make_ctor, &[]));
    let f = dyn_fn(&[
        "Ctor",
        r#"
        const p = new Ctor(1, 2);
        return p.a + p.b;
        "#,
    ]);
    let r = call(f, &[root_get(ctor_idx)]);
    roots_truncate(ctor_idx);
    assert_eq!(as_num(r), 3.0);
}

#[test]
fn regex_literal_and_string_replace() {
    // ajv: `key.replace(/~/g, "~0").replace(/\//g, "~1")`.
    let f = dyn_fn(&[
        "key",
        r#"return key.replace(/~/g, "~0").replace(/\//g, "~1");"#,
    ]);
    let r = call(f, &[string("a~b/c~d")]);
    assert_eq!(as_str(r), "a~0b~1c~0d");
}

#[test]
fn charcodeat_prefix_matcher_find_my_way_shape() {
    // Verbatim find-my-way matchPrefix codegen.
    let f = dyn_fn(&[
        "path",
        "i",
        "return path.charCodeAt(i + 1) === 115 && path.charCodeAt(i + 2) === 101",
    ]);
    assert!(truthy(call(f, &[string("/se/x"), num(0.0)])));
    assert!(!truthy(call(f, &[string("/xx/x"), num(0.0)])));
}

// ── host bridging: host → interpreted ──────────────────────────────────────

#[test]
fn host_calls_interpreted_function_stored_as_property() {
    // ajv root0.validate pattern: an interpreted closure stored as a host
    // object property, invoked as a method → `this` = receiver.
    let make = dyn_fn(&[r#"
        return function () { return this.tag + "!"; };
    "#]);
    let m_idx = root_push(call(make, &[]));
    let obj_idx = root_push(super::bridge::object_new());
    super::bridge::set_member(root_get(obj_idx), "tag", string("recv"));
    super::bridge::set_member(root_get(obj_idx), "speak", root_get(m_idx));
    // Host-style method dispatch (what compiled `obj.speak()` lowers to).
    let r = super::bridge::call_method(root_get(obj_idx), "speak", &[]);
    roots_truncate(m_idx);
    assert_eq!(as_str(r), "recv!");
}

#[test]
fn interpreted_this_binding_via_call() {
    // find-my-way getMatchingHandler shape: `return this.handlers[...]`,
    // invoked with an explicit receiver.
    let f = dyn_fn(&["i", "return this.handlers[i]"]);
    let obj_idx = root_push(super::bridge::object_new());
    let handlers_idx = root_push(super::bridge::array_new());
    super::bridge::array_push_rooted(handlers_idx, string("h0"));
    super::bridge::array_push_rooted(handlers_idx, string("h1"));
    super::bridge::set_member(root_get(obj_idx), "handlers", root_get(handlers_idx));
    super::bridge::set_member(root_get(obj_idx), "pick", f);
    let r = super::bridge::call_method(root_get(obj_idx), "pick", &[num(1.0)]);
    roots_truncate(obj_idx);
    assert_eq!(as_str(r), "h1");
}

#[test]
fn math_and_bitwise_find_my_way_constrainer_shape() {
    // Verbatim deriveSyncConstraints/getMatchingHandler arithmetic:
    // `31 - Math.clz32(candidates)`, `candidates &= mask`.
    let f = dyn_fn(&[
        "n",
        r#"
        let candidates = n;
        let mask = -2;
        candidates &= mask;
        return 31 - Math.clz32(candidates);
        "#,
    ]);
    let r = call(f, &[num(5.0)]);
    // 5 & -2 = 4; clz32(4) = 29; 31-29 = 2.
    assert_eq!(as_num(r), 2.0);
}

#[test]
fn multiple_param_decls_in_one_string() {
    // `new Function("a, b", "c", body)` — V8 joins parameter strings.
    let f = dyn_fn(&["a, b", "c", "return a + b + c"]);
    assert_eq!(as_num(call(f, &[num(1.0), num(2.0), num(3.0)])), 6.0);
}

#[test]
fn depd_fast_path_still_intact() {
    // The depd wrapper shape must keep its non-interpreted fast path (it
    // uses `arguments`, which the interpreter deliberately rejects) — guard
    // that the interpreter path doesn't regress it by checking `arguments`
    // stays a named diagnostic.
    let f = dyn_fn(&[
        "fn",
        "return function () { return fn.apply(this, arguments); }",
    ]);
    let wrapper_maker_result = catch_throw(|| {
        let wrapped_idx = root_push(call(f, &[host_double_fn()]));
        let r = call(root_get(wrapped_idx), &[num(21.0)]);
        roots_truncate(wrapped_idx);
        r
    });
    match wrapper_maker_result {
        Ok(v) => assert_eq!(as_num(v), 42.0),
        Err(exc) => {
            let msg = error_message(exc);
            assert!(msg.contains("arguments"), "got: {msg}");
        }
    }
}

#[test]
fn probe_concat_minimal() {
    let f = dyn_fn(&[r#"return "a" + "b";"#]);
    let r = call(f, &[]);
    assert_eq!(as_str(r), "ab");
}

#[test]
fn probe_concat_var() {
    let f = dyn_fn(&[r#"let s = ""; s += "x"; s = s + "y"; return s;"#]);
    let r = call(f, &[]);
    assert_eq!(as_str(r), "xy");
}

#[test]
fn finally_runs_when_catch_throws() {
    let f = dyn_fn(&[
        "log",
        r#"
        try {
            try { throw new Error("first"); }
            catch (e) { log.push("catch"); throw new Error("second"); }
            finally { log.push("finally"); }
        } catch (e2) {
            log.push("outer:" + e2.message);
        }
        return log.join(",");
        "#,
    ]);
    let log_idx = root_push(super::bridge::array_new());
    let r = call(f, &[root_get(log_idx)]);
    roots_truncate(log_idx);
    assert_eq!(as_str(r), "catch,finally,outer:second");
}

#[test]
fn try_finally_without_catch_reruns_finalizer_then_rethrows() {
    let f = dyn_fn(&[
        "log",
        r#"
        try {
            try { throw new Error("boom"); }
            finally { log.push("cleanup"); }
        } catch (e) {
            log.push("caught:" + e.message);
        }
        return log.join(",");
        "#,
    ]);
    let log_idx = root_push(super::bridge::array_new());
    let r = call(f, &[root_get(log_idx)]);
    roots_truncate(log_idx);
    assert_eq!(as_str(r), "cleanup,caught:boom");
}

#[test]
fn probe_all_readers_of_null_closure_expando() {
    let f = dyn_fn(&[r#"
        const g = function v() { v.errors = null; return true; };
        g();
        return g;
    "#]);
    let g_idx = root_push(call(f, &[]));
    let g = root_get(g_idx);
    let ptr = crate::value::js_nanbox_get_pointer(g) as *const crate::object::ObjectHeader;
    let key = crate::string::js_string_from_bytes("errors".as_ptr(), 6);

    let deep = crate::object::js_object_get_field_by_name(ptr, key);
    eprintln!("deep getter bits:  {:016x}", deep.bits());

    let key2 = crate::string::js_string_from_bytes("errors".as_ptr(), 6);
    let f64r = crate::object::js_object_get_field_by_name_f64(ptr, key2);
    eprintln!("ic_miss bits:      {:016x}", f64r.to_bits());

    let key_v = super::bridge::make_string("errors");
    let dyn_r = crate::value::js_dyn_index_get(root_get(g_idx), key_v);
    eprintln!("dyn_index bits:    {:016x}", dyn_r.to_bits());

    let prop_r =
        unsafe { crate::value::js_get_property(root_get(g_idx), "errors".as_ptr() as i64, 6) };
    eprintln!("get_property bits: {:016x}", prop_r.to_bits());
    roots_truncate(g_idx);

    for (name, bits) in [
        ("deep", deep.bits()),
        ("ic_miss", f64r.to_bits()),
        ("dyn_index", dyn_r.to_bits()),
        ("get_property", prop_r.to_bits()),
    ] {
        assert_eq!(
            bits,
            crate::value::TAG_NULL,
            "{name} reader must yield canonical null"
        );
    }
}

// ── #6693 perf-optimization parity ─────────────────────────────────────────
// The parse cache (source → prepared `InterpFn`) and the get-first `env::lookup`
// must be pure speedups: identical source cached vs fresh yields identical
// behavior, distinct sources never collide, each `new Function` still gets its
// own instance environment, and a binding whose value is exactly `undefined`
// is still resolved (not skipped past as if absent).

#[test]
fn parse_cache_same_source_identical_result() {
    // The 2nd construction of an identical source is a parse-cache HIT (reuses
    // the registered `InterpFn`); both closures must compute the same thing.
    let src = "return a * 3 + b - 1";
    let f1 = dyn_fn(&["a", "b", src]);
    let f2 = dyn_fn(&["a", "b", src]);
    assert_eq!(as_num(call(f1, &[num(4.0), num(5.0)])), 16.0);
    assert_eq!(as_num(call(f2, &[num(4.0), num(5.0)])), 16.0);
    // And a fresh, larger identical-source run still matches (cache stable
    // across many hits).
    for _ in 0..50 {
        let f = dyn_fn(&["a", "b", src]);
        assert_eq!(as_num(call(f, &[num(2.0), num(7.0)])), 12.0);
    }
}

#[test]
fn parse_cache_distinct_sources_do_not_collide() {
    let f_add = dyn_fn(&["a", "b", "return a + b"]);
    let f_mul = dyn_fn(&["a", "b", "return a * b"]);
    let f_sub = dyn_fn(&["a", "b", "return a - b"]);
    assert_eq!(as_num(call(f_add, &[num(3.0), num(4.0)])), 7.0);
    assert_eq!(as_num(call(f_mul, &[num(3.0), num(4.0)])), 12.0);
    assert_eq!(as_num(call(f_sub, &[num(3.0), num(4.0)])), -1.0);
    // Interleaved re-construction of each (mix of cache hits) stays correct.
    let f_add2 = dyn_fn(&["a", "b", "return a + b"]);
    assert_eq!(as_num(call(f_add2, &[num(10.0), num(1.0)])), 11.0);
    assert_eq!(as_num(call(f_mul, &[num(6.0), num(6.0)])), 36.0);
}

#[test]
fn parse_cache_hit_keeps_independent_instance_environments() {
    // Sloppy assignment to an undeclared name lands on THIS `new Function`
    // instance's private root env and persists across its own calls. Two
    // instances of the SAME source (2nd is a cache hit — same `InterpFn`) must
    // NOT share that env; the cache reuses the parsed body, never the scope.
    let src = "count = (typeof count === 'undefined' ? 0 : count) + 1; return count";
    let f1 = dyn_fn(&[src]);
    let f2 = dyn_fn(&[src]); // parse-cache hit
    assert_eq!(as_num(call(f1, &[])), 1.0);
    assert_eq!(as_num(call(f1, &[])), 2.0); // f1's own root env accumulates
    assert_eq!(as_num(call(f2, &[])), 1.0); // f2 is independent → starts fresh
    assert_eq!(as_num(call(f1, &[])), 3.0); // f1 unaffected by f2
}

#[test]
fn get_first_lookup_resolves_declared_undefined_binding() {
    // The get-first `env::lookup` reads the field before checking presence.
    // An inner block binding of exactly `undefined` must still SHADOW the
    // outer binding — the read must resolve to the inner `undefined`, not walk
    // past it (the `has_own` disambiguation branch).
    let f = dyn_fn(&["let x = 1; { let x; return x === undefined ? 'inner' : 'outer'; }"]);
    assert_eq!(as_str(call(f, &[])), "inner");
    // A param bound to an explicit `undefined` argument is likewise found as
    // its own binding, not resolved to a same-named outer/global.
    let g = dyn_fn(&["p", "return typeof p"]);
    assert_eq!(as_str(call(g, &[bridge::undefined()])), "undefined");
}

// ── VM target-global / object-environment adapter ─────────────────────────

fn object_with(fields: &[(&str, f64)]) -> f64 {
    let value = bridge::object_new();
    for (name, field) in fields {
        bridge::set_member(value, name, *field);
    }
    value
}

#[test]
fn script_adapter_mutates_target_and_persists_lexicals() {
    let global = object_with(&[("seed", num(2.0))]);
    let lexical = script_environment(global, &[]);

    let first = eval_script_in(
        "seed += 5; let lexicalValue = 3; const fixed = 4; lexicalValue + fixed",
        global,
        global,
        lexical,
    );
    assert_eq!(as_num(first), 7.0);
    assert_eq!(as_num(bridge::get_member(global, "seed")), 7.0);
    assert!(!bridge::global_has_property(global, "lexicalValue"));

    let second = eval_script_in(
        "lexicalValue += 2; created = lexicalValue + fixed; created",
        global,
        global,
        lexical,
    );
    assert_eq!(as_num(second), 9.0);
    assert_eq!(as_num(bridge::get_member(global, "created")), 9.0);
}

#[test]
fn script_adapter_uses_target_global_for_nested_functions() {
    let global = object_with(&[("marker", num(7.0))]);
    let lexical = script_environment(global, &[]);
    let result = eval_script_in(
        "function readMarker() { return globalThis.marker; } readMarker()",
        global,
        global,
        lexical,
    );
    assert_eq!(as_num(result), 7.0);
    assert_eq!(
        as_num(call(bridge::get_member(global, "readMarker"), &[])),
        7.0
    );
}

#[test]
fn function_adapter_reads_live_object_environments_in_precedence_order() {
    let global = object_with(&[("fallback", string("context"))]);
    let first = object_with(&[("left", string("left")), ("shared", string("first"))]);
    let second = object_with(&[("right", string("right")), ("shared", string("second"))]);
    let args = vec![
        "arg".to_string(),
        "return left + ':' + shared + ':' + right + ':' + fallback + ':' + arg".to_string(),
    ];
    let function = function_from_strings_in(&args, global, global, &[first, second]);

    assert_eq!(
        as_str(call(function, &[string("one")])),
        "left:second:right:context:one"
    );
    bridge::set_member(second, "shared", string("changed"));
    assert_eq!(
        as_str(call(function, &[string("two")])),
        "left:changed:right:context:two"
    );
}

fn intrinsic_constructor(prototype: f64, fields: &[(&str, f64)]) -> f64 {
    let constructor = object_with(fields);
    bridge::set_member(constructor, "prototype", prototype);
    constructor
}

fn test_intrinsics() -> (f64, f64, f64, f64) {
    let object_prototype = bridge::object_new();
    let array_prototype = bridge::object_new();
    let type_error_prototype = bridge::object_new();
    let intrinsics = object_with(&[
        (
            "Object",
            intrinsic_constructor(object_prototype, &[("marker", string("intrinsic"))]),
        ),
        ("Array", intrinsic_constructor(array_prototype, &[])),
        (
            "TypeError",
            intrinsic_constructor(type_error_prototype, &[]),
        ),
    ]);
    (
        intrinsics,
        object_prototype,
        array_prototype,
        type_error_prototype,
    )
}

fn recorded_prototype(value: f64) -> f64 {
    let owner = crate::value::js_nanbox_get_pointer(value) as usize;
    f64::from_bits(
        crate::object::prototype_chain::object_static_prototype(owner)
            .expect("value should retain its creation-realm prototype"),
    )
}

#[test]
fn script_adapter_separates_global_this_from_intrinsic_lookup() {
    let global_this = object_with(&[("marker", string("receiver"))]);
    let (intrinsics, _, _, _) = test_intrinsics();
    let lexical = script_environment(global_this, &[]);

    let result = eval_script_in(
        "globalThis.marker + ':' + Object.marker",
        global_this,
        intrinsics,
        lexical,
    );
    assert_eq!(as_str(result), "receiver:intrinsic");
}

/// Containment for the ONE unit test that gives a REAL array a non-default
/// `[[Prototype]]`.
///
/// That record is correct — a cross-realm array literal genuinely has the
/// other realm's `Array.prototype` — but `object_set_static_prototype` latches
/// the process-wide `ARRAY_TARGET_PROTO_RECORDED` flag and the summary byte
/// generated code reads, which stand `plain_array_index_guard` down for the
/// REST OF THE BINARY. Every later `typed_feedback` / `proxy` guard test then
/// fails, in a different module, for a reason invisible at its own site;
/// `gc::tests::dead_owner_side_tables` documents the same hazard and dodges it
/// by not using a real array.
///
/// So: take the guard-test mutex so no test that reads those flags can run in
/// the window (`--test-threads` > 1 included), and put both process-globals
/// back. Restoring is not a lie — once this test's array is unreachable the
/// latch's claim is no longer true, exactly the correction #7737 made for the
/// owned-prototype routing.
struct ArrayPrototypeLatchGuard {
    _guard_tests: std::sync::MutexGuard<'static, ()>,
    latch: bool,
    invalidated: u8,
}

impl ArrayPrototypeLatchGuard {
    fn new() -> Self {
        let _guard_tests = crate::typed_feedback::typed_feedback_test_lock();
        Self {
            _guard_tests,
            latch: crate::object::prototype_chain::array_static_proto_recorded(),
            invalidated: crate::array::PERRY_ARRAY_INDEX_FAST_PATH_INVALIDATED
                .load(std::sync::atomic::Ordering::Relaxed),
        }
    }
}

impl Drop for ArrayPrototypeLatchGuard {
    fn drop(&mut self) {
        crate::object::prototype_chain::test_swap_array_static_proto_recorded(self.latch);
        crate::array::test_swap_array_index_fast_path_invalidated(self.invalidated);
    }
}

#[test]
fn script_literals_and_errors_retain_intrinsic_prototypes() {
    let _latch = ArrayPrototypeLatchGuard::new();
    let global_this = object_with(&[]);
    let (intrinsics, object_prototype, array_prototype, type_error_prototype) = test_intrinsics();
    let lexical = script_environment(global_this, &[]);

    let object = eval_script_in("({ value: 1 })", global_this, intrinsics, lexical);
    let array = eval_script_in("[1, 2]", global_this, intrinsics, lexical);
    let error = eval_script_in("new TypeError('boom')", global_this, intrinsics, lexical);

    assert_eq!(
        recorded_prototype(object).to_bits(),
        object_prototype.to_bits()
    );
    assert_eq!(
        recorded_prototype(array).to_bits(),
        array_prototype.to_bits()
    );
    assert_eq!(
        recorded_prototype(error).to_bits(),
        type_error_prototype.to_bits()
    );
}

#[test]
fn script_literals_use_fresh_populated_realm_prototypes() {
    let _ = crate::object::js_get_global_this();
    let outer_object_constructor =
        crate::object::js_get_global_this_builtin_value(b"Object".as_ptr(), "Object".len());
    let outer_object_prototype = crate::object::builtin_prototype_value("Object");
    let scope = crate::gc::RuntimeHandleScope::new();
    let intrinsics = scope.root_raw_mut_ptr(crate::object::js_object_alloc(0, 0));
    intrinsics.with_mut_ptr::<crate::object::ObjectHeader, _>(|intrinsics| {
        crate::object::populate_global_this_builtins(intrinsics)
    });
    let intrinsics = intrinsics.with_mut_ptr::<crate::object::ObjectHeader, _>(|intrinsics| {
        crate::value::js_nanbox_pointer(intrinsics as i64)
    });
    let realm_object_prototype = bridge::intrinsic_prototype(intrinsics, "Object");
    assert_ne!(
        realm_object_prototype.to_bits(),
        outer_object_prototype.to_bits()
    );

    let global = bridge::object_new();
    let lexical = script_environment(global, &[]);
    let value = eval_script_in("({ value: 1 })", global, intrinsics, lexical);
    assert_eq!(
        crate::object::js_object_get_prototype_of(value).to_bits(),
        realm_object_prototype.to_bits(),
    );
    let descriptor = eval_script_in(
        "Object.getOwnPropertyDescriptor({ value: 1 }, 'value')",
        global,
        intrinsics,
        lexical,
    );
    assert_eq!(
        crate::object::js_object_get_prototype_of(descriptor).to_bits(),
        realm_object_prototype.to_bits(),
    );
    assert_ne!(
        bridge::call_method(outer_object_constructor, "getPrototypeOf", &[descriptor]).to_bits(),
        bridge::get_member(outer_object_constructor, "prototype").to_bits(),
    );
    let error = eval_script_in("new TypeError('boom')", global, intrinsics, lexical);
    assert_eq!(
        crate::object::js_instanceof(error, crate::error::CLASS_ID_TYPE_ERROR).to_bits(),
        crate::value::TAG_FALSE,
    );
    let promise = eval_script_in("Promise.resolve(1)", global, intrinsics, lexical);
    assert_eq!(
        crate::object::js_instanceof(promise, 0xFFFF_0027).to_bits(),
        crate::value::TAG_FALSE,
    );
}

/// Base-realm variant: `intrinsics` IS `globalThis`, so `Promise.resolve`'s
/// result must OBSERVABLY carry `Promise.prototype`.
///
/// Asserted through `js_object_get_prototype_of`, deliberately NOT through
/// `recorded_prototype`. In the base realm the value already resolves to that
/// prototype with no registry entry at all, and `attach_intrinsic_prototype`
/// skips the record precisely so it does not pay
/// `object_set_static_prototype`'s process-wide invalidation for a no-op (see
/// its doc comment). Asserting the registry entry instead of the observable
/// chain is what pinned that de-optimisation in place. The cross-realm case,
/// where the record is real and required, is
/// `script_literals_use_fresh_populated_realm_prototypes`.
#[test]
fn promise_static_result_retains_intrinsic_prototype() {
    let global_this = object_with(&[]);
    let intrinsics = crate::object::js_get_global_this();
    let lexical = script_environment(global_this, &[]);
    let promise = eval_script_in("Promise.resolve(7)", global_this, intrinsics, lexical);

    assert_ne!(crate::promise::js_value_is_promise(promise), 0);
    assert_eq!(
        crate::object::js_object_get_prototype_of(promise).to_bits(),
        bridge::intrinsic_prototype(intrinsics, "Promise").to_bits()
    );
    assert!(
        crate::object::prototype_chain::object_static_prototype(
            crate::value::js_nanbox_get_pointer(promise) as usize
        )
        .is_none(),
        "a base-realm intrinsic prototype is the value's default — recording it \
         buys nothing and costs a process-wide fast-path invalidation"
    );
}

// ── class expressions (#10661) ──────────────────────────────────────────────
//
// mysql2's row parsers (`lib/parsers/text_parser.js` /
// `binary_parser.js`, via `generate-function`) build EXACTLY this shape at
// runtime — captured verbatim from a live `mysql2` `SELECT` against a real
// server (`Function.apply(null, keys.concat(src)).apply(null, vals)`,
// `generate-function/index.js:172`):
//
//   (function anonymous() {
//     return ((function () {
//       return class TextRow {
//         constructor(fields) {}
//         next(packet, fields, options) {
//           this.packet = packet;
//           const result = {};
//           result["val"] = packet.readLengthCodedString(fields[0].encoding);
//           return result;
//         }
//       };
//     })())
//   })
//
// The tests below exercise that shape (minus the host `packet` receiver,
// which is out of unit-test scope the same way
// `interpreted_code_constructs_host_class_parameter` above notes) plus the
// rest of the documented subset, and confirm the documented boundary
// (derived constructors, getters/setters, private members, computed keys, class fields,
// static blocks) still throws the #6559 diagnostic.

#[test]
fn class_expression_mysql2_row_parser_shape() {
    let f = dyn_fn(&[r#"
        return (function () {
          return class TextRow {
            constructor(fields) {
              this.fields = fields;
            }
            next(extra) {
              return this.fields + extra;
            }
          };
        })();
    "#]);
    let ctor_idx = root_push(call(f, &[]));
    let inst = super::bridge::construct(root_get(ctor_idx), &[num(3.0)]);
    let inst_idx = root_push(inst);
    let result = super::bridge::call_method(root_get(inst_idx), "next", &[num(4.0)]);
    roots_truncate(ctor_idx);
    assert_eq!(as_num(result), 7.0);
}

#[test]
fn class_expression_default_constructor_and_instance_state() {
    // No explicit constructor: synthesized empty one, matching a class with
    // no `constructor(...)` member.
    let f = dyn_fn(&[r#"
        return class Empty {
          set(v) { this.v = v; return this; }
          get() { return this.v; }
        };
    "#]);
    let ctor_idx = root_push(call(f, &[]));
    let inst = super::bridge::construct(root_get(ctor_idx), &[]);
    let inst_idx = root_push(inst);
    super::bridge::call_method(root_get(inst_idx), "set", &[num(9.0)]);
    let result = super::bridge::call_method(root_get(inst_idx), "get", &[]);
    roots_truncate(ctor_idx);
    assert_eq!(as_num(result), 9.0);
}

#[test]
fn class_expression_static_method_and_string_numeric_keys() {
    let f = dyn_fn(&[r#"
        return class Keyed {
          static make() { return new Keyed(); }
          "str-key"() { return "s"; }
          0() { return "n"; }
        };
    "#]);
    let ctor_idx = root_push(call(f, &[]));
    let made = super::bridge::call_method(root_get(ctor_idx), "make", &[]);
    let made_idx = root_push(made);
    assert_eq!(
        as_str(super::bridge::call_method(
            root_get(made_idx),
            "str-key",
            &[]
        )),
        "s"
    );
    assert_eq!(
        as_str(super::bridge::call_method(root_get(made_idx), "0", &[])),
        "n"
    );
    roots_truncate(ctor_idx);
}

#[test]
fn class_expression_two_instances_do_not_share_state() {
    let f = dyn_fn(&[r#"
        return class Counter {
          constructor() { this.n = 0; }
          inc() { this.n = this.n + 1; return this.n; }
        };
    "#]);
    let ctor_idx = root_push(call(f, &[]));
    let a = super::bridge::construct(root_get(ctor_idx), &[]);
    let a_idx = root_push(a);
    let b = super::bridge::construct(root_get(ctor_idx), &[]);
    let b_idx = root_push(b);
    super::bridge::call_method(root_get(a_idx), "inc", &[]);
    super::bridge::call_method(root_get(a_idx), "inc", &[]);
    let a_result = super::bridge::call_method(root_get(a_idx), "inc", &[]);
    let b_result = super::bridge::call_method(root_get(b_idx), "inc", &[]);
    roots_truncate(ctor_idx);
    assert_eq!(as_num(a_result), 3.0);
    assert_eq!(as_num(b_result), 1.0);
}

#[test]
fn class_expression_named_self_reference() {
    // A named class expression sees its own name inside its body, same as a
    // named function expression.
    let f = dyn_fn(&[r#"
        return (class Self {
          static describe() { return typeof Self; }
        }).describe();
    "#]);
    let r = call(f, &[]);
    assert_eq!(as_str(r), "function");
}

/// #15045: test262's `resizableArrayBufferUtils.js` builds its TypedArray
/// subclasses as `new Function('return class MyUint8Array extends Uint8Array {}')()`.
#[test]
fn class_expression_extends_builtin_constructor() {
    let f = dyn_fn(&[r#"
        var S = class MyUint8Array extends Uint8Array {};
        var a = new S(new ArrayBuffer(4));
        return [a instanceof S, a instanceof Uint8Array, a.length, S.BYTES_PER_ELEMENT,
                Object.getPrototypeOf(S) === Uint8Array, a.constructor === S, S.name].join();
    "#]);
    assert_eq!(as_str(call(f, &[])), "true,true,4,1,true,true,MyUint8Array");
}

#[test]
fn class_expression_extends_function_inherits_methods() {
    let f = dyn_fn(&[r#"
        function B(v) { this.v = v; }
        B.prototype.get = function () { return this.v; };
        var D = class extends B { twice() { return this.get() * 2; } };
        return new D(21).twice();
    "#]);
    assert_eq!(as_num(call(f, &[])), 42.0);
}

#[test]
fn interpreted_function_has_default_prototype() {
    let f = dyn_fn(&[r#"
        function B() {}
        B.prototype.get = function () { return 7; };
        return new B().get() + " " + (B.prototype.constructor === B);
    "#]);
    assert_eq!(as_str(call(f, &[])), "7 true");
}

#[test]
fn class_heritage_sees_its_own_name_uninitialized() {
    let f = dyn_fn(&["function C() {} return class C extends C {};"]);
    let err = catch_throw(|| call(f, &[])).expect_err("the class name is in its TDZ");
    assert_eq!(
        error_message(err),
        "Cannot access 'C' before initialization"
    );
}

#[test]
fn class_members_are_defined_not_assigned_through_the_parent() {
    let f = dyn_fn(&[r#"
        var hit = 0;
        function B() {}
        Object.defineProperty(B.prototype, "m", { value: function () { return 1; }, writable: false });
        Object.defineProperty(B, "s", { set: function (v) { hit++; } });
        var D = class extends B { m() { return 2; } static s() { return 3; } };
        return [new D().m(), D.s(), hit,
                Object.getOwnPropertyDescriptor(D.prototype, "m").enumerable].join();
    "#]);
    assert_eq!(as_str(call(f, &[])), "2,3,0,false");
}

#[test]
fn derived_class_construct_reads_new_target_prototype_once() {
    let f = dyn_fn(&[r#"
        var reads = 0;
        function B() { this.v = 1; }
        var D = class extends B {};
        var NT = new Proxy(function () {}, {
            get: function (t, k) { if (k === "prototype") reads++; return t[k]; }
        });
        var o = Reflect.construct(D, [], NT);
        return reads + " " + o.v;
    "#]);
    assert_eq!(as_str(call(f, &[])), "1 1");
}

#[test]
fn derived_class_constructs_its_current_parent() {
    let f = dyn_fn(&[r#"
        function B() { this.v = "B"; }
        function O() { this.v = "O"; }
        var D = class extends B {};
        Object.setPrototypeOf(D, O);
        return new D().v;
    "#]);
    assert_eq!(as_str(call(f, &[])), "O");
    let f = dyn_fn(&[r#"
        function B() {}
        var D = class D extends B {};
        Object.setPrototypeOf(D, {});
        return new D();
    "#]);
    let err = catch_throw(|| call(f, &[])).expect_err("a non-constructor parent must throw");
    let message = error_message(err);
    assert!(
        message.starts_with("Super constructor ")
            && message.ends_with(" of D is not a constructor"),
        "unexpected message: {message}"
    );
}

#[test]
fn derived_class_expression_without_new_throws() {
    let f = dyn_fn(&["var D = class D extends Array {}; return D();"]);
    let err = catch_throw(|| call(f, &[])).expect_err("a class constructor needs new");
    assert_eq!(
        error_message(err),
        "Class constructor D cannot be invoked without 'new'"
    );
}

#[test]
fn class_expression_extends_non_constructor_throws() {
    let f = dyn_fn(&["return class extends 5 {};"]);
    let err = catch_throw(|| call(f, &[])).expect_err("extends 5 must throw");
    assert_eq!(
        error_message(err),
        "Class extends value 5 is not a constructor or null"
    );
}

#[test]
fn derived_class_expression_constructor_is_unsupported() {
    let f = dyn_fn(&["return class D extends Array { constructor() { super(); } };"]);
    let err = catch_throw(|| call(f, &[])).expect_err("derived constructor must throw");
    assert!(
        error_message(err).contains("derived class constructor"),
        "unexpected message: {}",
        error_message(err)
    );
}

#[test]
fn class_expression_getter_is_unsupported() {
    let f = dyn_fn(&["return class G { get x() { return 1; } };"]);
    let err = catch_throw(|| call(f, &[])).expect_err("getter must throw");
    assert!(error_message(err).contains("getter/setter in class body"));
}

#[test]
fn class_expression_field_is_unsupported() {
    let f = dyn_fn(&["return class F { x = 1; };"]);
    let err = catch_throw(|| call(f, &[])).expect_err("class field must throw");
    assert!(error_message(err).contains("class field"));
}

#[test]
fn class_expression_computed_key_is_unsupported() {
    let f = dyn_fn(&[r#"
        const k = "m";
        return class C { [k]() { return 1; } };
    "#]);
    let err = catch_throw(|| call(f, &[])).expect_err("computed key must throw");
    assert!(error_message(err).contains("computed method name in class body"));
}

#[test]
fn class_declaration_statement_remains_unsupported() {
    // Only the class EXPRESSION form is in scope for #10661; a class
    // declaration statement is untouched.
    let f = dyn_fn(&["class D {} return D;"]);
    let err = catch_throw(|| call(f, &[])).expect_err("class declaration must throw");
    assert!(error_message(err).contains("class declaration"));
}

#[path = "block_scope_tests.rs"]
mod block_scope_tests;

/// A source of up to five ASCII bytes is an inline string, and direct eval
/// runs it like any other.
#[test]
fn direct_eval_runs_an_inline_source() {
    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
    let source = f64::from_bits(
        crate::value::JSValue::try_short_string(b"1+1")
            .unwrap()
            .bits(),
    );
    let own = f64::from_bits(
        crate::value::JSValue::pointer(crate::object::js_object_alloc(0, 0).cast()).bits(),
    );
    let run = |v| js_eval_in_scope(v, own, undefined, undefined, undefined, undefined);
    assert_eq!(run(source), 2.0);
    assert_eq!(run(num(5.0)), 5.0);
}

/// A call builds `arguments` only for a text that can read it, and binds the
/// plain parameters and the `var`s at the birth of its scope.
#[test]
fn the_text_decides_what_a_call_sets_up() {
    let prologue = |args: &[&str]| {
        let owned: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        lookup_fn(prepare_function_args(&owned)).expect("prepared")
    };
    let plain = prologue(&["a", "b", "var c = a, a; return o.arguments + b"]);
    assert!(!plain.prologue.reads_arguments);
    assert!(!plain.prologue.may_eval);
    assert_eq!(
        plain.prologue.names.as_deref().unwrap(),
        [
            ("a".to_string(), Some(0)),
            ("b".to_string(), Some(1)),
            ("c".to_string(), None)
        ]
    );
    let twice = prologue(&["a", "a", "return a"]);
    assert_eq!(
        twice.prologue.names.as_deref().unwrap(),
        [("a".to_string(), Some(1))]
    );
    for text in [
        "return arguments",
        "return () => arguments",
        "return { arguments }",
        "arguments = 1",
        "var { x = arguments } = {}",
    ] {
        let reads = prologue(&[text]);
        assert!(reads.prologue.reads_arguments, "{text}");
        assert!(!reads.prologue.may_eval, "{text}");
    }
    assert!(
        !prologue(&["arguments", "return arguments"])
            .prologue
            .reads_arguments
    );
    assert!(
        prologue(&["var arguments; return arguments"])
            .prologue
            .reads_arguments
    );
    let eval = prologue(&["return (() => eval('arguments'))()"]);
    assert!(eval.prologue.reads_arguments && eval.prologue.may_eval);
    // A default runs code before later parameters are bound.
    assert!(prologue(&["a = b", "b", ""]).prologue.names.is_none());
}
