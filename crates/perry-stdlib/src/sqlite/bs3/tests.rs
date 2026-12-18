use super::*;
fn method(o: f64, k: &str, args: &[f64]) -> f64 {
    call(get(o, k), o, args)
}
#[test]
fn smoke() {
    let db = construct(database::constructor(), &[key(":memory:")]);
    let stmt = method(db, "prepare", &[key("select 1 as n")]);
    assert_eq!(get(method(stmt, "get", &[]), "n"), 1.);
    method(db, "close", &[]);
}
fn text(v: f64) -> String {
    rt::string::with_string_value_bytes(v, |bytes| String::from_utf8_lossy(bytes).into_owned())
        .unwrap_or_else(|| panic!("expected string, got {:x}", v.to_bits()))
}
fn same(a: f64, b: f64) {
    assert_eq!(a.to_bits(), b.to_bits())
}
fn yes(v: f64) -> bool {
    assert!(js(v).is_bool());
    js(v).as_bool()
}
fn desc(v: f64, k: &str) -> f64 {
    object::js_object_get_own_property_descriptor(v, key(k))
}
fn keys(v: f64) -> Vec<String> {
    let keys = object::js_object_get_own_property_names(v);
    (0..length(keys)).map(|i| text(at(keys, i))).collect()
}
fn db() -> f64 {
    construct(database::constructor(), &[key(":memory:")])
}
fn prep(db: f64, sql: &str) -> f64 {
    method(db, "prepare", &[key(sql)])
}
fn expect(kind: &str, message: &str, body: impl FnOnce() -> f64) -> f64 {
    let err = rt::exception::catch_js_throw(body).expect_err(message);
    assert_eq!(text(get(err, "name")), kind, "{message}");
    assert_eq!(text(get(err, "message")), message);
    err
}
fn ty(message: &str, body: impl FnOnce() -> f64) {
    expect("TypeError", message, body);
}
fn symbol(v: f64) -> f64 {
    let keys = owner::own_keys(v);
    assert_eq!(length(keys), self::keys(v).len() as u32 + 1);
    let sym = at(keys, length(keys) - 1);
    assert_ne!(unsafe { rt::symbol::js_is_symbol(sym) }, 0);
    sym
}
fn getter(v: f64, k: &str) -> f64 {
    get(desc(v, k), "get")
}
fn attrs(v: f64, k: &str, w: bool, e: bool, c: bool) {
    let d = desc(v, k);
    assert_eq!(yes(get(d, "writable")), w, "{k}");
    assert_eq!(yes(get(d, "enumerable")), e, "{k}");
    assert_eq!(yes(get(d, "configurable")), c, "{k}");
}
#[test]
fn class_surface() {
    let d = database::constructor();
    let a = db();
    let b = call(d, undef(), &[]);
    same(database::constructor(), d);
    assert_eq!(text(get(d, "name")), "Database");
    assert_eq!(get(d, "length"), 2.);
    assert!(yes(object::js_instanceof_dynamic(a, d)));
    assert!(yes(object::js_instanceof_dynamic(b, d)));
    attrs(d, "prototype", true, false, false);
    attrs(d, "SqliteError", true, true, true);
    let p = get(d, "prototype");
    assert_eq!(keys(p), ["constructor", "prepare", "exec", "close"]);
    attrs(p, "constructor", true, false, true);
    attrs(p, "prepare", true, true, true);
    assert_eq!(get(get(p, "prepare"), "length"), 1.);
    assert_eq!(
        keys(a),
        ["name", "open", "inTransaction", "readonly", "memory"]
    );
    for k in keys(a) {
        same(getter(a, &k), getter(b, &k));
        assert_eq!(text(get(getter(a, &k), "name")), k);
        assert!(yes(get(desc(a, &k), "enumerable")));
        assert!(!yes(get(desc(a, &k), "configurable")));
    }
    same(symbol(a), symbol(b));
    let sym = object::js_object_get_own_property_descriptor(a, symbol(a));
    for k in ["writable", "configurable", "enumerable"] {
        assert!(!yes(get(sym, k)))
    }
}
#[test]
fn statement_class_surface() {
    let a = db();
    let s = prep(a, "select 1");
    let other = prep(a, "select 1");
    assert_eq!(
        keys(s),
        ["reader", "readonly", "source", "database", "busy"]
    );
    for k in ["reader", "readonly", "source", "database"] {
        attrs(s, k, false, true, false);
    }
    same(get(s, "database"), a);
    assert!(yes(get(s, "reader")) && yes(get(s, "readonly")) && !yes(get(s, "busy")));
    assert_ne!(getter(s, "busy").to_bits(), getter(other, "busy").to_bits());
    assert!(yes(get(desc(s, "busy"), "enumerable")));
    assert!(!yes(get(desc(s, "busy"), "configurable")));
    ty("Illegal invocation", || call(getter(s, "busy"), a, &[]));
    let ctor = get(s, "constructor");
    attrs(ctor, "prototype", true, false, false);
    assert!(yes(object::js_instanceof_dynamic(s, ctor)));
    let proto = get(ctor, "prototype");
    assert_eq!(
        keys(proto),
        [
            "run",
            "get",
            "all",
            "raw",
            "safeIntegers",
            "columns",
            "constructor"
        ]
    );
    for k in ["run", "get", "all", "raw", "safeIntegers", "columns"] {
        attrs(proto, k, true, true, true);
        assert_eq!(get(get(proto, k), "length"), 0.);
        same(get(s, k), get(other, k));
        ty("Illegal invocation", || call(get(s, k), record(0), &[]));
    }
    ty("Class constructors cannot be invoked without 'new'", || {
        call(ctor, undef(), &[])
    });
    ty(
        "Statements can only be constructed by the db.prepare() method",
        || construct(ctor, &[]),
    );
    ty("Illegal invocation", || construct(get(s, "get"), &[]));
}
extern "C" fn replaced(_: *const FnObject, this: JsThis) -> f64 {
    this.as_f64()
}
#[test]
fn method_replacement_and_receivers() {
    let db = db();
    let prepare = get(db, "prepare");
    let stmt = prep(db, "select 1 as n");
    let proto = get(get(stmt, "constructor"), "prototype");
    let original = get(proto, "get");
    let replacement = payload::ordinary_function("replacement", info!(replaced, 0), 0);
    assert_eq!(get(method(stmt, "get", &[]), "n"), 1.);
    owner::data(db, "prepare", replacement, true);
    same(method(db, "prepare", &[]), db);
    owner::data(proto, "get", replacement, true);
    same(method(stmt, "get", &[]), stmt);
    owner::data(proto, "get", original, true);
    let core = owner::get_key(db, symbol(db));
    owner::data(core, "prepare", replacement, true);
    same(call(prepare, db, &[key("select 2")]), core);
    for (receiver, msg) in [
        (
            undef(),
            "Cannot read properties of undefined (reading 'Symbol()')",
        ),
        (
            null_f64(),
            "Cannot read properties of null (reading 'Symbol()')",
        ),
        (
            record(0),
            "Cannot read properties of undefined (reading 'prepare')",
        ),
    ] {
        ty(msg, || call(prepare, receiver, &[]));
    }
}
#[test]
fn returning_safe_raw_columns_and_bindings() {
    let db = db();
    same(
        method(db, "exec", &[key("create table t(n INTEGER unique);begin")]),
        db,
    );
    assert!(yes(get(db, "inTransaction")));
    let insert = prep(db, "insert into t values (?) returning n");
    assert!(yes(get(insert, "reader")) && !yes(get(insert, "readonly")));
    same(method(insert, "safeIntegers", &[]), insert);
    let big = f64_from_jsvalue(JSValue::bigint_ptr(rt::bigint::js_bigint_from_i64(
        i64::MAX,
    )));
    let out = method(insert, "run", &[big]);
    assert_eq!(get(out, "changes"), 1.);
    assert_eq!(
        bigint_to_i64(js(get(out, "lastInsertRowid")).as_bigint_ptr()),
        Some(1)
    );
    let query = prep(db, "select n as x, 1 + 1 as y from t");
    let cols = method(query, "columns", &[]);
    let c = at(cols, 0);
    assert_eq!(keys(c), ["name", "column", "table", "database", "type"]);
    for (k, v) in [
        ("name", "x"),
        ("column", "n"),
        ("table", "t"),
        ("database", "main"),
        ("type", "INTEGER"),
    ] {
        assert_eq!(text(get(c, k)), v);
    }
    assert!(js(get(at(cols, 1), "column")).is_null());
    same(method(query, "raw", &[]), query);
    assert_eq!(at(method(query, "get", &[]), 0), i64::MAX as f64);
    method(query, "safeIntegers", &[bool_f64(true)]);
    method(query, "raw", &[bool_f64(false)]);
    let row = at(method(query, "all", &[]), 0);
    assert_eq!(
        bigint_to_i64(js(get(row, "x")).as_bigint_ptr()),
        Some(i64::MAX)
    );
    let mix = prep(db, "select ? as a, :x as b, ? as c, typeof(?) as d, ? as e");
    let obj = record(1);
    owner::data(obj, "x", key("ok"), true);
    let s = Scope::new();
    let arr = s.root_nanbox_f64(boxed(rt::js_array_alloc(2)));
    push(&arr, 3.);
    push(&arr, 4.);
    let row = method(mix, "get", &[1., obj, arr.get_nanbox_f64(), undef()]);
    assert_eq!(get(row, "a"), 1.);
    assert_eq!(text(get(row, "b")), "ok");
    assert_eq!(get(row, "c"), 3.);
    assert_eq!(text(get(row, "d")), "real");
    assert!(js(get(row, "e")).is_null());
    assert_eq!(
        get(method(prep(db, "select 1 as a,2 as a"), "get", &[]), "a"),
        2.
    );
    let blob = rt::buffer::bytes::from_slice(rt::buffer::bytes::Brand::Buffer, &[0, 255, 1]);
    assert!(buffer(get(
        method(prep(db, "select ? as b"), "get", &[blob]),
        "b"
    )));
    method(db, "exec", &[key("rollback")]);
}
#[test]
fn sql_errors_and_reuse() {
    let db = db();
    for sql in ["", "; -- no statement"] {
        expect(
            "RangeError",
            "The supplied SQL string contains no statements",
            || prep(db, sql),
        );
    }
    expect(
        "RangeError",
        "The supplied SQL string contains more than one statement",
        || prep(db, "select 1;/*c*/;select 2"),
    );
    let sql = "select 1 as n;/*c*/;--ok\n\0select 3;";
    let stmt = prep(db, sql);
    assert_eq!(text(get(stmt, "source")), sql);
    let e = get(database::constructor(), "SqliteError");
    attrs(e, "prototype", false, false, false);
    ty("Expected second argument to be a string", || {
        construct(e, &[1., 2.])
    });
    let typed = construct(e, &[123., key("SQLITE_ERROR")]);
    assert_eq!(text(get(typed, "message")), "123");
    let err = expect("SqliteError", "no such table: absent", || {
        prep(db, "select * from absent")
    });
    assert!(yes(object::js_instanceof_dynamic(err, e)));
    assert!(yes(object::js_instanceof_dynamic(
        err,
        object::builtin_constructor_value("Error")
    )));
    assert_eq!(text(get(err, "code")), "SQLITE_ERROR");
    method(db, "exec", &[key("create table t(x unique)")]);
    let ins = prep(db, "insert into t values(?)");
    method(ins, "run", &[1.]);
    let err = expect("SqliteError", "UNIQUE constraint failed: t.x", || {
        method(ins, "run", &[1.])
    });
    assert_eq!(text(get(err, "code")), "SQLITE_CONSTRAINT_UNIQUE");
    assert_eq!(get(method(ins, "run", &[2.]), "changes"), 1.);
}
#[test]
fn validation_order() {
    let db = db();
    let s = prep(db, "select :x, ?");
    ty("Missing named parameters", || method(s, "get", &[1.]));
    expect("RangeError", "Missing named parameter \"x\"", || {
        method(s, "get", &[record(0), 1.])
    });
    let q = prep(db, "select ?");
    for (args, message) in [
        (&[][..], "Too few parameter values were provided"),
        (&[1., 2.][..], "Too many parameter values were provided"),
    ] {
        expect("RangeError", message, || method(q, "all", args));
    }
    ty(
        "SQLite3 can only bind numbers, strings, bigints, buffers, and null",
        || method(q, "get", &[bool_f64(true)]),
    );
    ty(
        "You cannot specify named parameters in two different objects",
        || method(q, "get", &[record(0), record(0)]),
    );
    let write = prep(db, "create table w(x)");
    same(method(db, "close", &[]), db);
    same(method(db, "close", &[]), db);
    assert!(!yes(get(db, "open")) && !yes(get(db, "inTransaction")));
    assert!(yes(get(db, "memory")));
    for m in ["get", "all"] {
        ty(
            "This statement does not return data. Use run() instead",
            || method(write, m, &[]),
        );
    }
    for m in ["raw", "columns"] {
        ty(
            &format!("The {m}() method is only for statements that return data"),
            || method(write, m, &[]),
        );
    }
    for m in ["prepare", "exec"] {
        ty("Expected first argument to be a string", || {
            method(db, m, &[1.])
        });
        ty("The database connection is not open", || {
            method(db, m, &[key("bogus")])
        });
    }
    for m in ["get", "run", "all", "columns"] {
        ty("The database connection is not open", || method(s, m, &[]));
    }
    for m in ["safeIntegers", "raw"] {
        same(method(s, m, &[]), s);
        ty("Expected first argument to be a boolean", || {
            method(s, m, &[undef()])
        });
    }
}
#[test]
fn option_order() {
    let d = database::constructor();
    ty("Expected first argument to be a string", || {
        construct(d, &[bool_f64(false), 1.])
    });
    ty("Expected second argument to be an options object", || {
        construct(d, &[undef(), 1.])
    });
    let o = record(2);
    owner::data(o, "memory", bool_f64(false), true);
    owner::data(o, "readOnly", undef(), true);
    ty(
        r#"Misspelled option "readOnly" should be "readonly""#,
        || construct(d, &[undef(), o]),
    );
    let option = |k: &str, v: f64| {
        let o = record(1);
        owner::data(o, k, v, true);
        o
    };
    for (k, v, msg) in [
        (
            "memory",
            undef(),
            r#"Option "memory" was removed in v7.0.0 (use ":memory:" filename instead)"#,
        ),
        (
            "readonly",
            bool_f64(true),
            "In-memory/temporary databases cannot be readonly",
        ),
        (
            "readonly",
            1.,
            r#"Expected the "readonly" option to be a boolean"#,
        ),
        (
            "fileMustExist",
            1.,
            r#"Expected the "fileMustExist" option to be a boolean"#,
        ),
        (
            "verbose",
            1.,
            r#"Expected the "verbose" option to be a function"#,
        ),
        (
            "timeout",
            -1.,
            r#"Expected the "timeout" option to be a positive integer"#,
        ),
        (
            "journalFd",
            1.,
            r#"The "journalFd" option can only be used when opening a database from a file descriptor"#,
        ),
        (
            "nativeBinding",
            1.,
            r#"Expected the "nativeBinding" option to be a string or addon object"#,
        ),
    ] {
        ty(msg, || construct(d, &[null_f64(), option(k, v)]));
    }
    expect(
        "RangeError",
        r#"Option "timeout" cannot be greater than 2147483647"#,
        || construct(d, &[undef(), option("timeout", 2147483648.)]),
    );
    ty(
        "Expected the file descriptor to be a non-negative 32-bit integer",
        || construct(d, &[-1.]),
    );
    ty(
        r#"The "journalFd" option is required when opening a database from a file descriptor"#,
        || construct(d, &[1.]),
    );
    ty(
        r#"Expected the "journalFd" option to be a non-negative 32-bit integer"#,
        || construct(d, &[1., option("journalFd", -1.)]),
    );
    let a = construct(d, &[key("  :memory: ")]);
    assert_eq!(text(get(a, "name")), "  :memory: ");
    assert!(yes(get(a, "memory")));
}

#[test]
fn forwarded_owner_survives_collection_and_close() {
    let scope = Scope::new();
    let stmt = scope.root_nanbox_f64({
        let db = db();
        let core = owner::get_key(db, symbol(db));
        // An independent wrapper has no reference to the real core.
        let receiver = record(0);
        let stmt = method(
            core,
            "prepare",
            &[
                key("select 7 as n"),
                receiver,
                bool_f64(false),
                bool_f64(false),
            ],
        );
        same(get(stmt, "database"), receiver);
        stmt
    });
    for _ in 0..3 {
        rt::gc::js_gc_collect();
    }
    let v = stmt.get_nanbox_f64();
    assert_eq!(get(method(v, "get", &[]), "n"), 7.);
    let core = payload::js_state(stmt.get_nanbox_f64(), &statement::FAMILY, false);
    method(core, "close", &[]);
    rt::gc::js_gc_collect();
    ty("The database connection is not open", || {
        method(stmt.get_nanbox_f64(), "get", &[])
    });
}

#[test]
fn reset_after_step_error() {
    let db = db();
    let stmt = prep(db, "select abs(?) as n");
    let min = f64_from_jsvalue(JSValue::bigint_ptr(rt::bigint::js_bigint_from_i64(
        i64::MIN,
    )));
    expect("SqliteError", "integer overflow", || {
        method(stmt, "get", &[min])
    });
    assert_eq!(get(method(stmt, "get", &[-42.]), "n"), 42.);
    let wide = f64_from_jsvalue(JSValue::bigint_ptr(rt::bigint::js_bigint_from_u64(
        u64::MAX,
    )));
    expect(
        "RangeError",
        "The bound string, buffer, or bigint is too big",
        || method(stmt, "get", &[wide]),
    );
}
extern "C" fn logger(c: *const FnObject, _: JsThis, sql: f64) -> f64 {
    let holder = capture(c, 0);
    owner::data(holder, "sql", sql, true);
    method(get(holder, "db"), "close", &[])
}
#[test]
fn verbose_exception_unlocks_database() {
    let holder = record(2);
    let opts = record(1);
    owner::data(
        opts,
        "verbose",
        owner::function_with_captures("logger", info!(logger, 1), 1, &[holder]),
        true,
    );
    let db = construct(database::constructor(), &[key(":memory:"), opts]);
    owner::data(holder, "db", db, true);
    let st = prep(db, "select ? as n");
    ty("This database connection is busy executing a query", || {
        method(st, "get", &[key("abc")])
    });
    assert_eq!(text(get(holder, "sql")), "select 'abc' as n");
    ty("This database connection is busy executing a query", || {
        method(db, "exec", &[key("select 1")])
    });
    same(method(db, "close", &[]), db);
}
#[test]
fn source_identity_and_surrogate_replacement() {
    let db = db();
    let bytes = b"select '\xed\xa0\x80' as n";
    let source = f64_from_jsvalue(JSValue::string_ptr(rt::string::js_string_from_wtf8_bytes(
        bytes.as_ptr(),
        bytes.len() as u32,
    )));
    let stmt = method(db, "prepare", &[source]);
    same(get(stmt, "source"), source);
    assert_eq!(text(get(method(stmt, "get", &[]), "n")), "\u{fffd}");
}

#[test]
fn locks_and_bindings() {
    let a = db();
    let stmt = prep(a, "select ? as n");
    let core = owner::get_key(a, symbol(a));
    // Set the same lock state a live iterator would hold without exposing
    // the iterator API or its constructor in this slice.
    unsafe {
        database::db(core).iterators = 1;
        statement::set_locked(stmt, true);
    }
    assert!(yes(get(stmt, "busy")));
    for m in ["get", "all", "run", "safeIntegers", "raw"] {
        ty("This statement is busy executing a query", || {
            method(stmt, m, &[])
        });
    }
    assert_eq!(length(method(stmt, "columns", &[])), 1);
    let read = prep(a, "select 123 as n");
    assert_eq!(get(method(read, "get", &[]), "n"), 123.);
    ty("This database connection is busy executing a query", || {
        method(read, "run", &[])
    });
    ty("This database connection is busy executing a query", || {
        method(a, "exec", &[key("select 1")])
    });
    ty("This database connection is busy executing a query", || {
        method(a, "close", &[])
    });
    unsafe {
        database::db(core).iterators = 0;
        statement::set_locked(stmt, false);
    }
    // Exercise permanent VM bindings without adding a public bind method.
    let scope = Scope::new();
    let args = scope.root_nanbox_f64(boxed(rt::js_array_alloc(1)));
    push(&args, 42.);
    unsafe {
        statement::bind_once(stmt, &args);
    }
    ty(
        "The bind() method can only be invoked once per statement object",
        || unsafe {
            statement::bind_once(stmt, &args);
            undef()
        },
    );
    for _ in 0..2 {
        assert_eq!(get(method(stmt, "get", &[]), "n"), 42.);
        ty("This statement already has bound parameters", || {
            method(stmt, "get", &[2.])
        });
    }
    method(a, "close", &[]);
}

#[test]
fn prototype_replacement() {
    let a = db();
    let stmt = prep(a, "select 1");
    let ctor = get(stmt, "constructor");
    let proto = get(ctor, "prototype");
    unsafe {
        object::js_object_set_property_key(ctor, key("prototype"), record(0));
    }
    let next = prep(a, "select 2");
    same(object::js_object_get_prototype_of(next), proto);
    assert!(!yes(object::js_instanceof_dynamic(next, ctor)));
    unsafe {
        object::js_object_set_property_key(ctor, key("prototype"), proto);
    }
    assert_eq!(text(get(getter(stmt, "busy"), "name")), "");
    assert_eq!(length(owner::own_keys(stmt)), 5);
}
