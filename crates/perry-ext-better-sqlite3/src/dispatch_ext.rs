//! Handle-dispatch extension for better-sqlite3 `Database` and `Statement`.
//!
//! `new Database(path)` and `db.prepare(sql)` return native handle ids. A call
//! on a statically typed receiver is lowered through the native table
//! (`native_table/databases.rs`). A call whose receiver type was erased (`any`,
//! an object field, a Map value), or of a method without a row there, reaches
//! the runtime's handle-method dispatch, which asks each registered extension
//! in turn. This one claims only ids that are live `SqliteDbHandle` /
//! `SqliteStmtHandle` entries of THIS crate and only the methods below.
//! Everything else is left unclaimed so a user object keeps its own methods.

use std::sync::Once;

use perry_ffi::{ErrorKind, Handle, JsValue, StringHeader, TransientRootScope, alloc_string};

use crate::error::Failure;
use crate::{SqliteDbHandle, SqliteStmtHandle};
use crate::{bits, database, functions, iterate, settings, statement, transaction};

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

/// The methods of a statement and a database. A read of
/// one of these names yields the bound method rather than `undefined`.
const STMT_METHODS: &[&str] = &[
    "run",
    "get",
    "all",
    "iterate",
    "bind",
    "raw",
    "pluck",
    "expand",
    "safeIntegers",
    "columns",
];
const DB_METHODS: &[&str] = &[
    "prepare",
    "exec",
    "close",
    "pragma",
    "transaction",
    "function",
    "aggregate",
    "serialize",
    "loadExtension",
    "defaultSafeIntegers",
    "unsafeMode",
];

/// The methods of better-sqlite3 that Perry does not have. A call throws: an
/// `undefined` result would let the program go on as if it had worked. A read
/// is `undefined`, so a program can test for them.
const MISSING_DB_METHODS: &[&str] = &["explain", "backup", "table"];

fn throw_missing(name: &str) -> ! {
    let message = format!("Perry does not support Database.{name}() of better-sqlite3");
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

fn arg(args: &[f64], i: usize) -> f64 {
    args.get(i)
        .copied()
        .unwrap_or_else(|| bits(JsValue::UNDEFINED))
}

fn object<T>(ptr: *mut T) -> f64 {
    bits(JsValue::from_object_ptr(ptr))
}

/// The value of a call, or the throw of its failure.
fn value(result: Result<f64, Failure>) -> f64 {
    result.unwrap_or_else(|failure| failure.throw())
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
            let this = bits(JsValue::from_handle(handle as u64));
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
                "transaction" => value(transaction::transaction(handle, arg(args, 0))),
                "function" => value(functions::function(handle, args).map(|()| this)),
                "aggregate" => {
                    let added = functions::aggregate(handle, arg(args, 0), arg(args, 1));
                    value(added.map(|()| this))
                }
                "serialize" => value(settings::serialize(handle, arg(args, 0))),
                "loadExtension" => value(settings::load_extension(handle, args).map(|()| this)),
                "defaultSafeIntegers" => {
                    value(settings::default_safe_integers(handle, args).map(|()| this))
                }
                "unsafeMode" => value(settings::unsafe_mode(handle, args).map(|()| this)),
                _ if MISSING_DB_METHODS.contains(&name) => throw_missing(name),
                _ => return None,
            });
        }
        if perry_ffi::with_handle::<SqliteStmtHandle, _, _>(handle, |_| ()).is_some() {
            let this = bits(JsValue::from_handle(handle as u64));
            return Some(match name {
                // These return the statement, so they chain.
                "raw" | "pluck" | "expand" | "safeIntegers" => {
                    value(statement::toggle(handle, name, args).map(|()| this))
                }
                "columns" => bits(JsValue::from_object_ptr(crate::js_sqlite_stmt_columns(
                    handle,
                ))),
                "run" | "get" | "all" | "iterate" | "bind" => {
                    let scope = TransientRootScope::enter();
                    let args: Vec<_> = args.iter().map(|arg| scope.root_nanbox(*arg)).collect();
                    // A throw out of the call runs no destructors.
                    match name {
                        "run" => {
                            let result = statement::run(handle, &args);
                            drop(args);
                            value(result.map(|(changes, id, safe)| {
                                object(crate::run_result(changes as f64, id, safe))
                            }))
                        }
                        "get" | "all" => {
                            let first_only = name == "get";
                            let result = statement::query(handle, &args, first_only);
                            drop(args);
                            value(result.map(|(shape, rows, safe)| {
                                if !first_only {
                                    return object(shape.array(&rows, safe));
                                }
                                let first = rows.first();
                                bits(first.map_or(JsValue::UNDEFINED, |row| shape.value(row, safe)))
                            }))
                        }
                        "iterate" => {
                            let result = iterate::iterate(handle, &args);
                            drop(args);
                            value(result)
                        }
                        _ => {
                            let result = statement::bind_once(handle, &args);
                            drop(args);
                            value(result.map(|()| this))
                        }
                    }
                }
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
            let in_transaction = conn.as_ref().is_some_and(|conn| conn.in_transaction());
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
        let statement = perry_ffi::with_handle::<SqliteStmtHandle, _, _>(handle, |stmt| {
            (stmt.source.clone(), stmt.db_handle, stmt.is_locked())
        });
        if let Some((source, db_handle, locked)) = statement {
            return Some(match name {
                "source" => bits(JsValue::from_string_ptr(alloc_string(&source.sql).as_raw())),
                "reader" => bits(JsValue::from_bool(source.reader)),
                "readonly" => bits(JsValue::from_bool(source.readonly)),
                "busy" => bits(JsValue::from_bool(locked)),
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
