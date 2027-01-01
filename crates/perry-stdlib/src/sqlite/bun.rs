use super::*;
use crate::common::{Handle, get_handle};
use perry_runtime::{
    ArrayHeader, JSValue, ObjectHeader, StringHeader,
    closure::{
        ClosureHeader, js_closure_alloc, js_closure_call_array, js_closure_get_capture_f64,
        js_closure_set_capture_f64,
    },
    js_array_alloc, js_array_get, js_array_length, js_array_push, js_nanbox_get_pointer,
    js_string_from_bytes,
};
use rusqlite::ffi;
use std::sync::atomic::Ordering;

#[unsafe(no_mangle)]
pub extern "C" fn js_bun_sqlite_database_call(_path_value: f64, _options_value: f64) -> Handle {
    throw_plain_type("Cannot call a class constructor Database without |new|")
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_bun_sqlite_database_new(
    path_value: f64,
    options_value: f64,
) -> Handle {
    let path = if value_from_f64(path_value).is_undefined() {
        ":memory:".to_string()
    } else {
        let value = node_sqlite_database_path(path_value);
        if value.is_empty() {
            ":memory:".to_string()
        } else {
            value
        }
    };

    let mut options = NodeSqliteOptions::default();
    let explicit_options = !value_from_f64(options_value).is_undefined();
    if explicit_options {
        validate_optional_object(options_value);
        options.read_only = bool_option(options_value, "readonly", false);
        options.read_write = bool_option(options_value, "readwrite", false);
        options.create = bool_option(options_value, "create", false);
        if options.read_only && options.read_write {
            throw_plain_type(
                "flags must not include both SQLITE_OPEN_READONLY and SQLITE_OPEN_READWRITE",
            );
        }
        if !options.read_only && !options.read_write && !options.create {
            throw_sqlite_error("flags must include SQLITE_OPEN_READONLY or SQLITE_OPEN_READWRITE");
        }
        // Bun's strict mode accepts bare named keys and rejects unknown ones.
        let strict = bool_option(options_value, "strict", false);
        options.allow_bare_named_parameters = strict;
        options.allow_unknown_named_parameters = !strict;
        options.read_bigints = bool_option(options_value, "safeIntegers", false);
    }
    options.enable_foreign_keys = false;
    options.allow_extension = true;
    options.defensive = false;
    register_bun_sqlite_database(path, options, "bun:sqlite")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BunSqliteOpenMode {
    ReadOnly,
    ReadWrite,
    Create,
}

impl BunSqliteOpenMode {
    fn flags(self) -> (bool, bool, bool) {
        match self {
            Self::ReadOnly => (true, false, false),
            Self::ReadWrite => (false, true, false),
            Self::Create => (false, true, true),
        }
    }
}

/// Open the SQLite adapter used by Bun's unified `SQL` client.
///
/// `bun:sqlite` treats an explicit options object as a raw SQLite flag set,
/// while `Bun.SQL` starts from read/write/create defaults and selectively
/// overrides them.  Keeping this adapter constructor beside the existing Bun
/// facade lets both APIs share the same handle and statement implementation
/// without making `NodeSqliteOptions` part of the crate-wide public surface.
pub(crate) unsafe fn open_bun_sqlite_database(
    path: String,
    options_value: f64,
    url_mode: Option<BunSqliteOpenMode>,
) -> Handle {
    let mut options = NodeSqliteOptions::default();
    if let Some(mode) = url_mode {
        (options.read_only, options.read_write, options.create) = mode.flags();
    }
    if !value_from_f64(options_value).is_undefined() {
        validate_optional_object(options_value);
        options.read_only = bool_option(options_value, "readonly", options.read_only);
        options.read_write = bool_option(
            options_value,
            "readwrite",
            if options.read_only {
                false
            } else {
                options.read_write
            },
        );
        options.create = bool_option(
            options_value,
            "create",
            if options.read_only {
                false
            } else {
                options.create
            },
        );
        if options.read_only && options.read_write {
            throw_plain_type(
                "flags must not include both SQLITE_OPEN_READONLY and SQLITE_OPEN_READWRITE",
            );
        }
        let strict = bool_option(options_value, "strict", false);
        options.allow_bare_named_parameters = strict;
        options.allow_unknown_named_parameters = !strict;
        options.read_bigints = bool_option(options_value, "safeIntegers", false);
    }
    options.enable_foreign_keys = false;
    options.allow_extension = true;
    options.defensive = false;
    register_bun_sqlite_database(path, options, "bun")
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_bun_sqlite_database_query(
    db_handle: Handle,
    sql_value: f64,
) -> Handle {
    bun_sqlite_database_prepare(db_handle, sql_value)
}

pub(crate) unsafe fn with_temporary_bun_statement<R>(
    db_handle: Handle,
    sql_value: f64,
    run: impl FnOnce(Handle) -> R,
) -> R {
    let statement = js_bun_sqlite_database_query(db_handle, sql_value);
    let result = perry_runtime::exception::catch_thrown(|| run(statement));
    // Unlike a public statement, this handle never escapes to JS. Finalizing
    // alone removes it from the database but keeps its SQL in the registry.
    finalize_bun_sqlite_statement_handle(statement);
    crate::common::drop_handle(statement);
    result.unwrap_or_else(|error| perry_runtime::exception::rethrow_caught(error))
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_bun_sqlite_database_run(
    db_handle: Handle,
    sql_value: f64,
    params: *const ArrayHeader,
) -> *mut ObjectHeader {
    with_temporary_bun_statement(db_handle, sql_value, |statement| {
        js_bun_sqlite_statement_run(statement, params)
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn js_bun_sqlite_database_filename(db_handle: Handle) -> *mut StringHeader {
    let db = get_handle::<BunSqliteDbHandle>(db_handle)
        .unwrap_or_else(|| throw_invalid_state("database is not open"));
    js_string_from_bytes(db.path.as_ptr(), db.path.len() as u32)
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_bun_sqlite_statement_values(
    stmt_handle: Handle,
    params: *const ArrayHeader,
) -> *mut ArrayHeader {
    with_bun_sqlite_statement(stmt_handle, params, |conn, flags, raw_stmt| {
        let scope = perry_runtime::gc::RuntimeHandleScope::new();
        let rows = js_array_alloc(0);
        let rows_handle = scope.root_raw_mut_ptr(rows);
        let row_handle = scope.root_nanbox_u64(JSValue::undefined().bits());
        loop {
            match ffi::sqlite3_step(raw_stmt) {
                ffi::SQLITE_ROW => {
                    let row = node_sqlite_row_value_with_mode(flags, raw_stmt, true);
                    row_handle.set_nanbox_u64(row.bits());
                    let rows = js_array_push(
                        rows_handle.get_raw_mut_ptr(),
                        JSValue::from_bits(row_handle.get_nanbox_u64()),
                    );
                    rows_handle.set_raw_mut_ptr(rows);
                }
                ffi::SQLITE_DONE => break,
                _ => throw_sqlite_error_from_conn(conn),
            }
        }
        rows_handle.get_raw_mut_ptr()
    })
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_bun_sqlite_statement_safe_integers(
    stmt_handle: Handle,
    enabled_value: f64,
) -> f64 {
    let stmt = get_handle::<BunSqliteStmtHandle>(stmt_handle)
        .unwrap_or_else(|| throw_invalid_state("statement has been finalized"));
    if stmt.finalized.load(Ordering::Relaxed) {
        throw_invalid_state("statement has been finalized");
    }
    let enabled = value_from_f64(enabled_value);
    if enabled.is_undefined() {
        return bool_f64(stmt.read_bigints.load(Ordering::Relaxed));
    }
    stmt.read_bigints
        .store(enabled.to_bool(), Ordering::Relaxed);
    perry_runtime::value::js_nanbox_handle(stmt_handle)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_bun_sqlite_statement_finalize(stmt_handle: Handle) {
    unsafe {
        finalize_bun_sqlite_statement_handle(stmt_handle);
    }
}

unsafe extern "C" fn bun_sqlite_transaction_wrapper(
    wrapper: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
    rest_value: f64,
) -> f64 {
    let db_handle = js_closure_get_capture_f64(wrapper, 0) as Handle;
    let callback = perry_runtime::closure::closure_capture_ref(wrapper, 1) as *const ClosureHeader;
    let rest = js_nanbox_get_pointer(rest_value) as *const ArrayHeader;
    let arg_count = js_array_length(rest);
    let args: perry_runtime::gc::HeldValues = (0..arg_count)
        .map(|index| f64_from_jsvalue(js_array_get(rest, index)))
        .collect();
    let nested = with_open_bun_connection(db_handle, |conn| !conn.is_autocommit());
    let begin = if nested {
        "SAVEPOINT `bun:sqlite transaction`"
    } else {
        "BEGIN"
    };
    with_open_bun_connection(db_handle, |conn| {
        if let Err((message, code)) = node_sqlite_exec_batch(conn, begin) {
            throw_sqlite_error_ext(&message, code);
        }
    });

    match perry_runtime::exception::catch_thrown(|| {
        js_closure_call_array(
            callback as i64,
            perry_runtime::closure::plain_call_receiver(),
            if args.is_empty() {
                std::ptr::null()
            } else {
                args.as_ptr()
            },
            args.len() as i64,
        )
    }) {
        Ok(value) => {
            let finish = if nested {
                "RELEASE `bun:sqlite transaction`"
            } else {
                "COMMIT"
            };
            with_open_bun_connection(db_handle, |conn| {
                if let Err((message, code)) = node_sqlite_exec_batch(conn, finish) {
                    throw_sqlite_error_ext(&message, code);
                }
            });
            value
        }
        Err(error) => {
            let rollback = if nested {
                "ROLLBACK TO `bun:sqlite transaction`; RELEASE `bun:sqlite transaction`"
            } else {
                "ROLLBACK"
            };
            with_open_bun_connection(db_handle, |conn| {
                let _ = node_sqlite_exec_batch(conn, rollback);
            });
            perry_runtime::exception::rethrow_caught(error)
        }
    }
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_bun_sqlite_database_transaction(
    db_handle: Handle,
    callback_value: f64,
) -> *mut ClosureHeader {
    let callback = closure_ptr_from_value(callback_value)
        .unwrap_or_else(|| throw_plain_type("Expected a function"));
    // The wrapper has no fixed arguments and receives every invocation
    // argument in its rest array (its info). This preserves Bun's
    // `transaction(fn)(...args)` forwarding for arbitrary callback arity.
    let wrapper = js_closure_alloc(
        perry_runtime::fn_info!(bun_sqlite_transaction_wrapper, 1; with_rest(0)),
        2,
    );
    js_closure_set_capture_f64(wrapper, 0, db_handle as f64);
    perry_runtime::closure::closure_set_capture_ref(wrapper, 1, callback as i64);
    wrapper
}
