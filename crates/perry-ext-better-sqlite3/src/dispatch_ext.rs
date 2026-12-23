//! Handle-dispatch extension for better-sqlite3 `Database` and `Statement`.
//!
//! `new Database(path)` and `db.prepare(sql)` return native handle ids. A call
//! on a statically typed receiver is lowered through the native table
//! (`native_table/databases.rs`). A call whose receiver type was erased (`any`,
//! an object field, a Map value) reaches the runtime's handle-method dispatch,
//! which asks each registered extension in turn. This one claims only ids that
//! are live `SqliteDbHandle` / `SqliteStmtHandle` entries of THIS crate and
//! only the methods the typed table supports, with the same argument
//! conventions: `run`/`get`/`all` take their variadic parameters as one array.
//! Everything else is left unclaimed so a user object keeps its own methods.

use std::sync::Once;

use perry_ffi::{
    alloc_string, js_array_alloc, js_array_push, ArrayHeader, ErrorKind, Handle, JsValue,
    StringHeader, TransientRootScope, TransientRootedNanbox,
};

use crate::{database, SqliteDbHandle, SqliteStmtHandle};

unsafe extern "C" {
    fn js_register_handle_method_dispatch_extension(
        f: unsafe extern "C" fn(i64, *const u8, usize, *const f64, usize, *mut f64) -> i32,
    );
    fn js_register_handle_property_dispatch_extension(
        f: unsafe extern "C" fn(i64, *const u8, usize, *mut f64) -> i32,
    );
    /// Bind a method of a handle-backed receiver as a value, so
    /// `const f = stmt.get` and `typeof stmt.get === "function"` behave as
    /// they do in node. `perry-ext-ws` uses this for the same reason.
    fn js_class_method_bind(receiver: f64, name: *const u8, len: usize) -> f64;
}

/// The methods the typed table and the method dispatch above serve. A read of
/// one of these names yields the bound method rather than `undefined`.
const STMT_METHODS: &[&str] = &["run", "get", "all", "raw", "columns", "safeIntegers"];
const DB_METHODS: &[&str] = &["prepare", "exec", "close", "pragma"];

/// The methods of better-sqlite3 that Perry does not have. A call throws: an
/// `undefined` result would let the program go on as if it had worked. A read
/// is `undefined`, so a program can test for them.
const MISSING_STMT_METHODS: &[&str] = &["iterate", "bind", "pluck", "expand"];
const MISSING_DB_METHODS: &[&str] = &[
    "transaction",
    "explain",
    "backup",
    "serialize",
    "function",
    "aggregate",
    "table",
    "loadExtension",
    "defaultSafeIntegers",
    "unsafeMode",
];

fn throw_missing(class: &str, name: &str) -> ! {
    let message = format!("Perry does not support {class}.{name}() of better-sqlite3");
    let error = perry_ffi::error_value_with_code(&message, "", ErrorKind::TypeError);
    // A throw runs no destructors.
    drop(message);
    perry_ffi::throw_program_value(bits(error))
}

/// Idempotent; called from `js_better_sqlite3_open`, so it runs before any method call
/// on a Database can be made.
pub(crate) fn ensure_registered() {
    static REGISTER: Once = Once::new();
    REGISTER.call_once(|| {
        // SAFETY: a plain registration with a `'static` function pointer.
        unsafe { js_register_handle_method_dispatch_extension(sqlite_method_dispatch_ext) };
        // Without this, every documented data property on a Database or a
        // Statement reads `undefined`: method calls have both the typed table
        // and the dispatch above, and property reads had neither.
        unsafe { js_register_handle_property_dispatch_extension(sqlite_property_dispatch_ext) };
    });
}

/// The parameter array for a statement call. Each push returns the array to
/// use next and nothing else is held, so no earlier pointer outlives a push.
unsafe fn rooted_params_array(rooted: &[TransientRootedNanbox]) -> *mut ArrayHeader {
    unsafe {
        rooted
            .iter()
            .fold(js_array_alloc(rooted.len() as u32), |arr, v| {
                js_array_push(arr, JsValue::from_bits(v.get().to_bits()))
            })
    }
}

fn bits(v: JsValue) -> f64 {
    f64::from_bits(v.bits())
}

fn arg(args: &[f64], i: usize) -> f64 {
    args.get(i)
        .copied()
        .unwrap_or_else(|| bits(JsValue::UNDEFINED))
}

/// A heap `StringHeader` for a string argument (short or heap), or null.
fn string_ptr(value: f64) -> *const StringHeader {
    match JsValue::from_bits(value.to_bits()).to_owned_string() {
        Some(s) => alloc_string(&s).as_raw() as *const StringHeader,
        None => std::ptr::null(),
    }
}

/// Dispatch one method; `None` means "not claimed".
unsafe fn call(handle: Handle, name: &str, args: &[f64]) -> Option<f64> {
    unsafe {
        if perry_ffi::with_handle::<SqliteDbHandle, _, _>(handle, |_| ()).is_some() {
            return Some(match name {
                "prepare" => {
                    let stmt = crate::js_sqlite_prepare(handle, string_ptr(arg(args, 0)));
                    bits(JsValue::from_handle(stmt as u64))
                }
                "exec" => {
                    let db = database::js_better_sqlite3_exec(handle, arg(args, 0));
                    bits(JsValue::from_handle(db as u64))
                }
                "close" => {
                    let db = database::js_better_sqlite3_close(handle);
                    bits(JsValue::from_handle(db as u64))
                }
                "pragma" => database::js_better_sqlite3_pragma(handle, arg(args, 0), arg(args, 1)),
                _ if MISSING_DB_METHODS.contains(&name) => throw_missing("Database", name),
                _ => return None,
            });
        }
        if perry_ffi::with_handle::<SqliteStmtHandle, _, _>(handle, |_| ()).is_some() {
            return Some(match name {
                "raw" => {
                    crate::js_sqlite_stmt_raw(handle);
                    bits(JsValue::from_handle(handle as u64))
                }
                // Both return the statement, so they chain like `raw()`.
                "safeIntegers" => {
                    crate::js_sqlite_stmt_safe_integers(handle, arg(args, 0));
                    bits(JsValue::from_handle(handle as u64))
                }
                "columns" => bits(JsValue::from_object_ptr(crate::js_sqlite_stmt_columns(
                    handle,
                ))),
                "run" | "get" | "all" => {
                    let scope = TransientRootScope::enter();
                    // Short strings become heap strings first (the parameter
                    // reader only knows heap ones); every value stays rooted
                    // while later ones allocate, then the array is filled
                    // without allocating (capacity is exact).
                    let rooted: Vec<_> = args
                        .iter()
                        .map(|v| {
                            let jv = JsValue::from_bits(v.to_bits());
                            let v = if jv.is_short_string() {
                                bits(JsValue::from_string_ptr(
                                    alloc_string(&jv.to_owned_string().unwrap_or_default())
                                        .as_raw(),
                                ))
                            } else {
                                *v
                            };
                            scope.root_nanbox(v)
                        })
                        .collect();
                    let params = rooted_params_array(&rooted);
                    // A throw out of the call runs no destructors.
                    drop(rooted);
                    match name {
                        "run" => bits(JsValue::from_object_ptr(crate::js_sqlite_stmt_run(
                            handle, params,
                        ))),
                        "get" => crate::js_sqlite_stmt_get(handle, params),
                        _ => bits(JsValue::from_object_ptr(crate::js_sqlite_stmt_all(
                            handle, params,
                        ))),
                    }
                }
                _ if MISSING_STMT_METHODS.contains(&name) => throw_missing("Statement", name),
                _ => return None,
            });
        }
        None
    }
}

/// # Safety
/// Called by the runtime's composite dispatcher with a live name and argument
/// slice, and an `out` pointer for one `f64`.
unsafe extern "C" fn sqlite_method_dispatch_ext(
    handle: i64,
    name_ptr: *const u8,
    name_len: usize,
    args_ptr: *const f64,
    args_len: usize,
    out: *mut f64,
) -> i32 {
    unsafe {
        if handle <= 0 || name_ptr.is_null() || name_len == 0 || out.is_null() {
            return 0;
        }
        let Ok(name) = std::str::from_utf8(std::slice::from_raw_parts(name_ptr, name_len)) else {
            return 0;
        };
        let args: &[f64] = if args_len == 0 || args_ptr.is_null() {
            &[]
        } else {
            std::slice::from_raw_parts(args_ptr, args_len)
        };
        match call(handle as Handle, name, args) {
            Some(value) => {
                *out = value;
                1
            }
            None => 0,
        }
    }
}

/// Read one property; `None` means "not claimed".
///
/// better-sqlite3 exposes these as data properties on the Database and the
/// Statement. Perry hands both to JS as handle ids, so a property read has no
/// object to find them on and arrives here instead.
unsafe fn property_of(handle: Handle, name: &str) -> Option<f64> {
    unsafe {
        let database = perry_ffi::with_handle::<SqliteDbHandle, _, _>(handle, |db| {
            let conn = db.lock();
            let in_transaction = conn.as_ref().is_some_and(|conn| !conn.is_autocommit());
            (
                db.name.clone(),
                conn.is_some(),
                in_transaction,
                db.memory,
                db.readonly,
            )
        });
        if let Some((name_given, open, in_transaction, memory, readonly)) = database {
            return Some(match name {
                "name" => bits(JsValue::from_string_ptr(alloc_string(&name_given).as_raw())),
                "open" => bits(JsValue::from_bool(open)),
                "inTransaction" => bits(JsValue::from_bool(in_transaction)),
                "memory" => bits(JsValue::from_bool(memory)),
                "readonly" => bits(JsValue::from_bool(readonly)),
                _ if DB_METHODS.contains(&name) => js_class_method_bind(
                    bits(JsValue::from_handle(handle as u64)),
                    name.as_ptr(),
                    name.len(),
                ),
                _ => return None,
            });
        }
        if let Some((sql, db_handle, _, _)) = crate::statement_snapshot(handle) {
            return Some(match name {
                "source" => bits(JsValue::from_string_ptr(alloc_string(&sql).as_raw())),
                "reader" | "readonly" => {
                    let value = crate::with_connection(db_handle, |conn| {
                        let prepared = conn.prepare(&sql)?;
                        Ok(if name == "reader" {
                            prepared.column_count() > 0
                        } else {
                            prepared.readonly()
                        })
                    })
                    .ok()?;
                    bits(JsValue::from_bool(value))
                }
                "busy" => bits(JsValue::from_bool(false)),
                "database" => bits(JsValue::from_handle(db_handle as u64)),
                _ if STMT_METHODS.contains(&name) => js_class_method_bind(
                    bits(JsValue::from_handle(handle as u64)),
                    name.as_ptr(),
                    name.len(),
                ),
                _ => return None,
            });
        }
        None
    }
}

unsafe extern "C" fn sqlite_property_dispatch_ext(
    handle: i64,
    name_ptr: *const u8,
    name_len: usize,
    out: *mut f64,
) -> i32 {
    unsafe {
        if handle <= 0 || name_ptr.is_null() || name_len == 0 || out.is_null() {
            return 0;
        }
        let Ok(name) = std::str::from_utf8(std::slice::from_raw_parts(name_ptr, name_len)) else {
            return 0;
        };
        match property_of(handle as Handle, name) {
            Some(value) => {
                *out = value;
                1
            }
            None => 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dispatch(handle: i64, name: &[u8]) -> i32 {
        let mut out = 0.0;
        unsafe {
            sqlite_method_dispatch_ext(
                handle,
                name.as_ptr(),
                name.len(),
                std::ptr::null(),
                0,
                &mut out,
            )
        }
    }

    #[test]
    fn unknown_methods_and_foreign_handles_are_unclaimed() {
        let db = crate::tests::open(":memory:", bits(JsValue::UNDEFINED));
        assert_eq!(dispatch(db, b"nope"), 0);
        let foreign = perry_ffi::register_handle(String::from("another registry type"));
        assert_eq!(dispatch(foreign, b"exec"), 0);
    }

    #[test]
    fn statement_flags_use_metadata_without_stepping() {
        perry_ffi::initialize_runtime_fixture();
        let db = crate::tests::open(":memory:", bits(JsValue::UNDEFINED));
        assert_eq!(
            unsafe { crate::js_sqlite_exec(db, alloc_string("CREATE TABLE t(v)").as_raw()) },
            1
        );
        for (sql, reader, readonly) in [
            ("SELECT v FROM t", true, true),
            ("INSERT INTO t VALUES(1)", false, false),
            ("INSERT INTO t VALUES(2) RETURNING v", true, false),
        ] {
            let stmt =
                unsafe { crate::js_sqlite_prepare(db, alloc_string(sql).as_raw() as *const _) };
            for (key, expected) in [("reader", reader), ("readonly", readonly)] {
                let mut out = 0.0;
                assert_eq!(
                    unsafe {
                        sqlite_property_dispatch_ext(stmt, key.as_ptr(), key.len(), &mut out)
                    },
                    1
                );
                assert_eq!(out.to_bits(), JsValue::from_bool(expected).bits());
            }
            perry_ffi::drop_handle(stmt);
        }
        let rows = perry_ffi::with_handle::<SqliteDbHandle, _, _>(db, |h| {
            h.lock()
                .as_ref()
                .unwrap()
                .query_row("SELECT count(*) FROM t", [], |r| r.get::<_, i64>(0))
                .unwrap()
        });
        assert_eq!(rows, Some(0));
        assert_eq!(crate::js_sqlite_close(db), 1);
    }

    #[test]
    fn database_close_is_claimed() {
        let db = crate::tests::open(":memory:", bits(JsValue::UNDEFINED));
        assert_eq!(dispatch(db, b"close"), 1);
        assert_eq!(
            perry_ffi::with_handle::<SqliteDbHandle, _, _>(db, |db| db.lock().is_some()),
            Some(false)
        );
    }
}
