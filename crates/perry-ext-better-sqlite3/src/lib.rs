//! Native bindings for the npm `better-sqlite3` package.
//!
//! First database driver port (Phase 5 step 10) and acceptance
//! test for perry-ffi's v0.5.x `JsValue` + object/array surface.
//! Every program that imports `better-sqlite3` links this crate; the copy in
//! `crates/perry-stdlib/src/sqlite/better.rs` only resolves the symbols of the
//! stdlib's own dispatch. A method that is missing here throws when called.
//!
//! This crate is also the canonical reference for #424 (Tursodb
//! port) — `perryts/tursodb-bindings` will look almost identical
//! once it lands, with `rusqlite::Connection` swapped for
//! `tursodb::Connection`.
#![deny(unsafe_op_in_unsafe_fn)]

mod database;
mod dispatch_ext;
mod error;

pub use database::{
    js_better_sqlite3_close, js_better_sqlite3_exec, js_better_sqlite3_open,
    js_better_sqlite3_pragma, js_sqlite_close,
};
use error::Failure;

use perry_ffi::{
    alloc_bigint_from_str, alloc_string, bigint_value, build_object_shape, js_array_alloc,
    js_array_push, js_object_alloc_with_shape, js_object_set_field, read_string, register_handle,
    ArrayHeader, ErrorKind, Handle, JsString, JsValue, ObjectHeader, StringHeader,
    TransientRootScope, TransientRootedNanbox,
};
use rusqlite::{
    types::{Value as SqliteValue, ValueRef},
    CachedStatement, Connection, Statement,
};
use std::ops::{Deref, DerefMut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};

const DATABASE_NOT_OPEN: &str = "The database connection is not open";

enum StatementLease<'conn> {
    Cached(CachedStatement<'conn>),
    Uncached(Statement<'conn>),
}

impl<'conn> Deref for StatementLease<'conn> {
    type Target = Statement<'conn>;

    fn deref(&self) -> &Self::Target {
        match self {
            Self::Cached(stmt) => stmt,
            Self::Uncached(stmt) => stmt,
        }
    }
}

impl DerefMut for StatementLease<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        match self {
            Self::Cached(stmt) => stmt,
            Self::Uncached(stmt) => stmt,
        }
    }
}

fn prepare_statement<'conn>(
    conn: &'conn Connection,
    sql: &str,
) -> rusqlite::Result<StatementLease<'conn>> {
    // rusqlite trims before lookup AND compilation. Only SQLite's five ASCII
    // whitespace characters may be removed without changing its lexer input.
    let sqlite_trimmed = sql.trim_matches(|c: char| matches!(c, ' ' | '\t' | '\n' | '\x0c' | '\r'));
    if sql.trim() == sqlite_trimmed {
        conn.prepare_cached(sql).map(StatementLease::Cached)
    } else {
        conn.prepare(sql).map(StatementLease::Uncached)
    }
}

#[cold]
fn throw_database_not_open() -> ! {
    perry_ffi::throw_with_code(DATABASE_NOT_OPEN, "", ErrorKind::TypeError)
}

fn require_database_open(db_handle: Handle) {
    if with_connection(db_handle, |_| Ok(())).is_err() {
        throw_database_not_open();
    }
}

fn statement_snapshot(handle: Handle) -> Option<(String, Handle, bool, bool)> {
    perry_ffi::with_handle::<SqliteStmtHandle, _, _>(handle, |stmt| {
        (
            stmt.sql.clone(),
            stmt.db_handle,
            stmt.raw_mode.load(Ordering::Relaxed),
            stmt.safe_integers.load(Ordering::Relaxed),
        )
    })
}

fn require_statement_database_open(stmt_handle: Handle) {
    let db_handle =
        perry_ffi::with_handle::<SqliteStmtHandle, _, _>(stmt_handle, |stmt| stmt.db_handle)
            .unwrap_or_else(|| throw_database_not_open());
    require_database_open(db_handle);
}

pub struct SqliteDbHandle {
    /// None once the database is closed.
    conn: Mutex<Option<Connection>>,
    name: String,
    memory: bool,
    readonly: bool,
    /// The function that gets each SQL string before it runs, or undefined.
    /// A GC root, visited by the scanner `open` registers.
    verbose: f64,
}

impl SqliteDbHandle {
    fn lock(&self) -> MutexGuard<'_, Option<Connection>> {
        self.conn
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// Run `f` on the locked connection of `db_handle`. `f` must not run JS: a
/// failure is returned, and the caller throws it once the lock is released.
fn with_connection<R>(
    db_handle: Handle,
    f: impl FnOnce(&Connection) -> Result<R, Failure>,
) -> Result<R, Failure> {
    perry_ffi::with_handle::<SqliteDbHandle, _, _>(db_handle, |db| db.lock().as_ref().map(f))
        .flatten()
        .unwrap_or(Err(Failure::Type(DATABASE_NOT_OPEN)))
}

pub struct SqliteStmtHandle {
    pub sql: String,
    pub db_handle: Handle,
    /// Keeps the id of a closed database from naming another database while
    /// this statement can still use it.
    _db_lease: Option<perry_ffi::NativeRegistrationLease>,
    /// Per-statement "raw" mode flag — `stmt.raw([toggle])` flips this.
    /// When true, `stmt.all(...)` returns row arrays instead of objects
    /// and `stmt.get(...)` returns a single row array. drizzle's
    /// `PreparedQuery.values()` (the standard with-fields path) calls
    /// `this.stmt.raw().all(...params)` to get raw rows for its own
    /// `mapResultRow(fields, row, joinsNotNullableMap)` mapping.
    pub raw_mode: AtomicBool,
    /// Per-statement "safe integers" flag — `stmt.safeIntegers([toggle])`
    /// flips this. When true, an INTEGER column comes back as a JS BigInt
    /// instead of a number, which is the only way to carry a value outside
    /// the double-safe range without losing bits. ActiveRecord's SQLite
    /// adapter turns it on for a statement whose declared column type
    /// matches /bigint/i (`_maybeEnableReadBigInts`).
    pub safe_integers: AtomicBool,
}

unsafe fn read_str(ptr: *const StringHeader) -> Option<String> {
    unsafe {
        let handle = JsString::from_raw(ptr as *mut StringHeader);
        read_string(handle).map(String::from)
    }
}

/// Convert a SQLite column value to a perry-ffi `JsValue`.
/// `safe_integers` reports an INTEGER column as a BigInt.
///
/// `from_number` loses bits above 2^53, so a statement that opted into safe
/// integers must not take that path for any integer, not only a large one:
/// better-sqlite3 returns BigInt for every INTEGER column once the flag is
/// set, and a caller that tests `typeof v === "bigint"` has to see it
/// uniformly.
fn sqlite_value_to_jsvalue_with(value: &SqliteValue, safe_integers: bool) -> JsValue {
    match value {
        SqliteValue::Null => JsValue::NULL,
        SqliteValue::Integer(n) => {
            if safe_integers {
                bigint_value(alloc_bigint_from_str(&n.to_string()))
            } else if *n >= i32::MIN as i64 && *n <= i32::MAX as i64 {
                JsValue::from_int32(*n as i32)
            } else {
                JsValue::from_number(*n as f64)
            }
        }
        SqliteValue::Real(n) => JsValue::from_number(*n),
        SqliteValue::Text(s) => JsValue::from_string_ptr(alloc_string(s).as_raw()),
        SqliteValue::Blob(b) => perry_ffi::bytes::from_slice(perry_ffi::bytes::Brand::Buffer, b),
    }
}

unsafe extern "C" {
    fn js_util_types_is_array_buffer_view(value: f64) -> f64;
}

/// The SQLite value a JS parameter binds. A value SQLite has no type for is
/// an error, never NULL: NULL would store a row without the value.
fn parameter_value(val: JsValue) -> Result<SqliteValue, Failure> {
    if val.is_null() || val.is_undefined() {
        return Ok(SqliteValue::Null);
    }
    if val.is_bool() {
        return Ok(SqliteValue::Integer(i64::from(val.to_bool())));
    }
    // An ASCII string of up to five bytes is inline, without a heap header.
    if let Some(text) = val.to_owned_string() {
        return Ok(SqliteValue::Text(text));
    }
    if val.bits() >> 48 == BIGINT_TAG {
        let limbs = perry_ffi::read_bigint_limbs((val.bits() & POINTER_MASK) as *const _);
        return match limbs.as_deref().and_then(limbs_to_i64) {
            Some(n) => Ok(SqliteValue::Integer(n)),
            None => Err(Failure::Range(
                "The bound string, buffer, or bigint is too big".into(),
            )),
        };
    }
    if val.is_number() {
        // REAL even for a whole number: with INTEGER, `? / 2` divides as integers.
        return Ok(SqliteValue::Real(val.to_number()));
    }
    let is_view = val.is_reference()
        && JsValue::from_bits(unsafe { js_util_types_is_array_buffer_view(bits(val)) }.to_bits())
            .to_bool();
    if !is_view {
        return Err(Failure::Type(NO_SQLITE_TYPE));
    }
    // The view of a detached buffer has no bytes.
    Ok(SqliteValue::Blob(perry_ffi::bytes::no_gc(|scope| {
        perry_ffi::bytes::borrow(val, scope).map_or(Vec::new(), <[u8]>::to_vec)
    })))
}

const NO_SQLITE_TYPE: &str = "SQLite3 can only bind numbers, strings, bigints, buffers, and null";
const BIGINT_TAG: u64 = 0x7FFA;
const POINTER_MASK: u64 = 0x0000_FFFF_FFFF_FFFF;

/// A little-endian two's-complement integer, when an `i64` holds it.
fn limbs_to_i64(limbs: &[u64]) -> Option<i64> {
    let (low, rest) = limbs.split_first()?;
    let value = *low as i64;
    let sign = if value < 0 { u64::MAX } else { 0 };
    rest.iter().all(|limb| *limb == sign).then_some(value)
}

/// Read parameters out of a JS array of mixed-type values. The
/// codegen pads omitted-arg slots with `TAG_UNDEFINED` bits which
/// look like a non-null pointer; treat any pointer with non-zero
/// upper-16 bits as "no params" (matches perry-stdlib's existing
/// behavior).
unsafe fn params_from_array(arr_ptr: *const ArrayHeader) -> Result<Vec<SqliteValue>, Failure> {
    if arr_ptr.is_null() || (arr_ptr as usize as u64) >> 48 != 0 {
        return Ok(Vec::new());
    }
    unsafe {
        (0..perry_ffi::js_array_length(arr_ptr))
            .map(|i| parameter_value(perry_ffi::js_array_get(arr_ptr, i)))
            .collect()
    }
}

/// better-sqlite3 refuses a call whose values do not match the parameters.
fn check_count(prepared: &Statement<'_>, values: &[SqliteValue]) -> Result<(), Failure> {
    let message = match values.len().cmp(&prepared.parameter_count()) {
        std::cmp::Ordering::Equal => return Ok(()),
        std::cmp::Ordering::Less
            if (1..=prepared.parameter_count()).any(|i| prepared.parameter_name(i).is_some()) =>
        {
            return Err(Failure::Type("Missing named parameters"));
        }
        std::cmp::Ordering::Less => "Too few parameter values were provided",
        std::cmp::Ordering::Greater => "Too many parameter values were provided",
    };
    Err(Failure::Range(message.into()))
}

/// `db.exec(sql)` — execute one or more SQL statements (no
/// parameters). Returns `1`, or throws a `SqliteError`.
///
/// # Safety
///
/// `sql_ptr` must be null or a Perry-runtime `StringHeader`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_sqlite_exec(db_handle: Handle, sql_ptr: *const StringHeader) -> i32 {
    let sql = unsafe { read_str(sql_ptr) };
    let done = match &sql {
        Some(sql) => database::exec(db_handle, sql),
        None => Err(Failure::Type(NOT_A_STRING)),
    };
    drop(sql);
    match done {
        Ok(()) => 1,
        Err(failure) => failure.throw(),
    }
}

const NOT_A_STRING: &str = "Expected first argument to be a string";

/// `db.prepare(sql)` — prepare a statement. Returns a Handle to
/// the statement, or throws a `SqliteError`.
///
/// # Safety
///
/// `sql_ptr` must be null or a Perry-runtime `StringHeader`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_sqlite_prepare(
    db_handle: Handle,
    sql_ptr: *const StringHeader,
) -> Handle {
    match prepare_handle(db_handle, unsafe { read_str(sql_ptr) }) {
        Ok(handle) => handle,
        Err(failure) => failure.throw(),
    }
}

fn prepare_handle(db_handle: Handle, sql: Option<String>) -> Result<Handle, Failure> {
    with_connection(db_handle, |conn| match &sql {
        Some(sql) => {
            database::check_one_statement(conn, sql)?;
            Ok(drop(prepare_statement(conn, sql)?))
        }
        None => Err(Failure::Type(NOT_A_STRING)),
    })?;
    Ok(register_handle(SqliteStmtHandle {
        sql: sql.unwrap_or_default(),
        db_handle,
        _db_lease: perry_ffi::handle_registration(db_handle).and_then(|db| {
            perry_ffi::acquire_handle_registration(db, perry_ffi::NativeLeaseKind::Wrapper)
        }),
        raw_mode: AtomicBool::new(false),
        safe_integers: AtomicBool::new(false),
    }))
}

/// `stmt.raw([toggle])` — toggle raw mode for the statement. Returns
/// the same statement handle so `stmt.raw().all(...)` chains. Raw mode
/// makes subsequent `stmt.all(...)` / `stmt.get(...)` return rows as
/// arrays of column values instead of objects keyed by column name.
///
/// drizzle's `PreparedQuery.values()` chains `this.stmt.raw().all(...)`
/// to get back row arrays it then maps via
/// `mapResultRow(fields, row, joinsNotNullableMap)` against declared
/// field projections. Without this method, `stmt.raw` is undefined and
/// `stmt.raw().all(...)` surfaces as `(number).all is not a function`
/// because perry's runtime returns a number sentinel when calling
/// `undefined()` instead of throwing immediately.
///
/// Argument handling: drizzle only ever calls `.raw()` with no arg —
/// real better-sqlite3 also accepts an explicit boolean to disable
/// raw mode (`.raw(false)`). We don't carry the toggle through the
/// codegen's NativeMethodCall dispatch yet (it requires an
/// `NA_F64`/`NA_BOOL` slot), so the no-arg form is the only path
/// exercised. Conservative behavior: always enable on call. If a
/// downstream use needs explicit `.raw(false)`, extend the dispatch
/// arg list and read the toggle here.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_sqlite_stmt_raw(stmt_handle: Handle) -> Handle {
    perry_ffi::with_handle::<SqliteStmtHandle, _, _>(stmt_handle, |stmt| {
        stmt.raw_mode.store(true, Ordering::Relaxed);
    });
    stmt_handle
}

/// `stmt.safeIntegers([toggle])` — read INTEGER columns as BigInt. Returns
/// the same statement handle so the call chains, as `stmt.raw()` does.
///
/// # Safety
///
/// `stmt_handle` must be a registry id; a foreign or dead one is ignored.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_sqlite_stmt_safe_integers(stmt_handle: Handle, toggle: f64) -> Handle {
    // better-sqlite3 defaults the argument to true: `safeIntegers()` with no
    // argument turns the mode ON, so an absent argument is not "off".
    let toggle = JsValue::from_bits(toggle.to_bits());
    let on = toggle.is_undefined() || toggle.to_bool();
    perry_ffi::with_handle::<SqliteStmtHandle, _, _>(stmt_handle, |stmt| {
        stmt.safe_integers.store(on, Ordering::Relaxed);
    });
    stmt_handle
}

/// `stmt.columns()` — one record per result column, with better-sqlite3's
/// five keys: `name`, `column`, `table`, `database`, `type`.
///
/// `name` is the column's name in the result set and `type` its declared
/// type; the other three name where the value came from and are null for a
/// column that is an expression rather than a table column, which is what
/// better-sqlite3 reports too. ActiveRecord's SQLite adapter reads `type` to
/// decide whether to turn on safe integers.
///
/// # Safety
///
/// `stmt_handle` must be a registry id; a foreign or dead one yields an
/// empty array.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_sqlite_stmt_columns(stmt_handle: Handle) -> *mut ArrayHeader {
    unsafe {
        require_statement_database_open(stmt_handle);
        let Some((sql, db_handle, _, _)) = statement_snapshot(stmt_handle) else {
            return js_array_alloc(0);
        };
        let metadata = with_connection(db_handle, |conn| {
            let prepared = conn.prepare(&sql)?;
            let decl_types: Vec<Option<String>> = prepared
                .columns()
                .map(|c| c.decl_type().map(str::to_string))
                .collect();
            let origins: Vec<(String, Option<String>, Option<String>, Option<String>)> = prepared
                .columns_with_metadata()
                .map(|c| {
                    (
                        c.name().to_string(),
                        c.database_name().map(str::to_string),
                        c.table_name().map(str::to_string),
                        c.origin_name().map(str::to_string),
                    )
                })
                .collect();
            Ok((decl_types, origins))
        });
        let Ok((decl_types, origins)) = metadata else {
            return js_array_alloc(0);
        };

        let shape = build_object_shape(&COLUMN_KEYS);
        let records_scope = TransientRootScope::enter();
        let records: Vec<TransientRootedNanbox> = origins
            .iter()
            .enumerate()
            .map(|(idx, (name, database, table, column))| {
                let decl_type = decl_types.get(idx).cloned().flatten();
                let scope = TransientRootScope::enter();
                // Slot order matches COLUMN_KEYS. Each string is rooted before
                // the next allocation, and the record is born after all five.
                let values: Vec<TransientRootedNanbox> = [
                    Some(name.as_str()),
                    column.as_deref(),
                    table.as_deref(),
                    database.as_deref(),
                    decl_type.as_deref(),
                ]
                .into_iter()
                .map(|value| {
                    scope.root_nanbox(bits(match value {
                        // better-sqlite3 reports an absent origin as null, not
                        // as undefined or an empty string.
                        None => JsValue::NULL,
                        Some(text) => JsValue::from_string_ptr(alloc_string(text).as_raw()),
                    }))
                })
                .collect();
                let record = record_from_rooted(&scope, &shape, &values);
                drop(scope);
                // Nothing allocates between the inner scope's exit and this root.
                records_scope.root_nanbox(bits(JsValue::from_object_ptr(record)))
            })
            .collect();
        array_from_rooted(&records)
    }
}

fn bits(value: JsValue) -> f64 {
    f64::from_bits(value.bits())
}

/// A shaped record over `values`, which the caller rooted before this birth.
/// The record is rooted in `scope` while its fields are written and re-read
/// for each store.
unsafe fn record_from_rooted(
    scope: &TransientRootScope,
    (packed_keys, shape_id): &(Vec<u8>, u32),
    values: &[TransientRootedNanbox],
) -> *mut ObjectHeader {
    unsafe {
        let record = scope.root_addr(js_object_alloc_with_shape(
            *shape_id,
            values.len() as u32,
            packed_keys.as_ptr(),
            packed_keys.len() as u32,
        ) as i64);
        for (field, value) in values.iter().enumerate() {
            js_object_set_field(
                record.get() as *mut ObjectHeader,
                field as u32,
                JsValue::from_bits(value.get().to_bits()),
            );
        }
        record.get() as *mut ObjectHeader
    }
}

/// One result row as JS values, each rooted before the next conversion (a
/// string, a BigInt or a Buffer column allocates).
fn rooted_row_values(
    scope: &TransientRootScope,
    row: &[SqliteValue],
    safe_ints: bool,
) -> Vec<TransientRootedNanbox> {
    row.iter()
        .map(|value| scope.root_nanbox(bits(sqlite_value_to_jsvalue_with(value, safe_ints))))
        .collect()
}

/// An array of rooted values in order. Each push returns the array to use
/// next and nothing else is held, so no earlier pointer outlives a push.
unsafe fn array_from_rooted(values: &[TransientRootedNanbox]) -> *mut ArrayHeader {
    unsafe {
        values
            .iter()
            .fold(js_array_alloc(values.len() as u32), |arr, v| {
                js_array_push(arr, JsValue::from_bits(v.get().to_bits()))
            })
    }
}

/// One row as better-sqlite3 returns it: an array in raw mode, else a record
/// keyed by column name.
unsafe fn row_value(
    row: &[SqliteValue],
    raw_or_shape: Option<&(Vec<u8>, u32)>,
    safe_ints: bool,
) -> JsValue {
    unsafe {
        let scope = TransientRootScope::enter();
        let values = rooted_row_values(&scope, row, safe_ints);
        match raw_or_shape {
            None => JsValue::from_object_ptr(array_from_rooted(&values)),
            Some(shape) => JsValue::from_object_ptr(record_from_rooted(&scope, shape, &values)),
        }
    }
}

/// The keys of a `Statement#columns()` record, in better-sqlite3's own
/// insertion order — `Object.keys()` on the result observes it, and node
/// reports `["name","column","table","database","type"]`.
///
/// Deliberately NOT the runtime's `SQLITE_COLUMN_METADATA` layout, which
/// perry-stdlib's same-named function uses: that one serves `node:sqlite`,
/// whose documented key order is alphabetical. The two APIs agree on the
/// five names and differ on their order, so each keeps its own.
const COLUMN_KEYS: [&str; 5] = ["name", "column", "table", "database", "type"];

/// Build better-sqlite3's `RunResult` — `{ changes, lastInsertRowid }`. Safe
/// integers make the rowid a BigInt.
unsafe fn run_result(changes: f64, last_id: i64, safe_ints: bool) -> *mut ObjectHeader {
    unsafe {
        let scope = TransientRootScope::enter();
        let last_id = scope.root_nanbox(if safe_ints {
            bits(bigint_value(alloc_bigint_from_str(&last_id.to_string())))
        } else {
            last_id as f64
        });
        let result = perry_ffi::runtime_layouts::RECORD_F0_0::alloc_record();
        js_object_set_field(result, 0, JsValue::from_number(changes));
        js_object_set_field(result, 1, JsValue::from_bits(last_id.get().to_bits()));
        result
    }
}

/// `stmt.run(...params)` — run the statement and report
/// `{ changes, lastInsertRowid }` as an ObjectHeader pointer. A failure
/// throws, so a write that did not happen is never reported as done.
///
/// better-sqlite3 accepts **any** statement here, including one that
/// returns rows: `run()` steps it to completion, discards the rows and
/// reports the connection's change count, so `select 1` gives
/// `{ changes: 0, lastInsertRowid: 0 }` on a fresh connection.
/// The cached statement is leased only while the connection is locked. Row-returning
/// statements are drained rather than passed to `Statement::execute`, which rejects
/// them with `ExecuteReturnedResults`.
///
/// # Safety
///
/// `params_arr` must be null or a Perry-runtime `ArrayHeader`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_sqlite_stmt_run(
    stmt_handle: Handle,
    params_arr: *const ArrayHeader,
) -> *mut ObjectHeader {
    require_statement_database_open(stmt_handle);
    let result = unsafe { params_from_array(params_arr) }
        .and_then(|values| run_statement(stmt_handle, &values));
    match result {
        Ok((changes, last_id, safe_ints)) => unsafe {
            run_result(changes as f64, last_id, safe_ints)
        },
        Err(failure) => failure.throw(),
    }
}

/// Step the statement to its end: the rows changed, the last rowid and safe integers.
fn run_statement(stmt_handle: Handle, values: &[SqliteValue]) -> Result<(u64, i64, bool), Failure> {
    let (sql, db_handle, _, safe_ints) =
        statement_snapshot(stmt_handle).ok_or(Failure::Type(DATABASE_NOT_OPEN))?;
    database::log_statement(db_handle, &sql, values)?;
    with_connection(db_handle, |conn| {
        let before = conn.total_changes();
        let mut prepared = prepare_statement(conn, &sql)?;
        check_count(&prepared, values)?;
        let values = rusqlite::params_from_iter(values);
        if prepared.column_count() == 0 {
            prepared.execute(values)?;
        } else {
            let mut rows = prepared.query(values)?;
            // A step error must not be reported as a completed run: a
            // `INSERT ... RETURNING` can fail after the row count moved.
            while rows.next()?.is_some() {}
        }
        // `changes()` leaves out the rows that triggers and foreign keys changed,
        // and keeps the count of an earlier statement when this one wrote none.
        let changes = if conn.total_changes() == before {
            0
        } else {
            conn.changes()
        };
        Ok((changes, conn.last_insert_rowid(), safe_ints))
    })
}

/// The column names, the rows, raw mode and safe integers.
type OwnedRows = (Vec<String>, Vec<Vec<SqliteValue>>, bool, bool);

fn query_owned_rows(
    stmt_handle: Handle,
    values: &[SqliteValue],
    first_only: bool,
) -> Result<OwnedRows, Failure> {
    let (sql, db_handle, raw, safe_ints) =
        statement_snapshot(stmt_handle).ok_or(Failure::Type(DATABASE_NOT_OPEN))?;
    database::log_statement(db_handle, &sql, values)?;
    let (names, rows) = with_connection(db_handle, |conn| {
        let mut prepared = prepare_statement(conn, &sql)?;
        check_count(&prepared, values)?;
        owned_rows(&mut prepared, values, first_only)
    })?;
    Ok((names, rows, raw, safe_ints))
}

/// SQLite does not check that TEXT is UTF-8. The invalid bytes read as U+FFFD.
fn column_value(row: &rusqlite::Row<'_>, idx: usize) -> rusqlite::Result<SqliteValue> {
    match row.get_ref(idx)? {
        ValueRef::Text(text) => Ok(SqliteValue::Text(
            String::from_utf8_lossy(text).into_owned(),
        )),
        _ => row.get(idx),
    }
}

/// The column names and the rows of a prepared statement.
fn owned_rows(
    prepared: &mut Statement<'_>,
    values: &[SqliteValue],
    first_only: bool,
) -> Result<(Vec<String>, Vec<Vec<SqliteValue>>), Failure> {
    let mut rows = prepared.query(rusqlite::params_from_iter(values))?;
    let mut result = Vec::new();
    // A step error aborts the result instead of returning the rows read so
    // far as if they were the whole answer.
    while let Some(row) = rows.next()? {
        result.push(
            (0..row.as_ref().column_count())
                .map(|idx| column_value(row, idx))
                .collect::<rusqlite::Result<_>>()?,
        );
        if first_only {
            break;
        }
    }
    drop(rows);
    // SQLite can recompile cached SQL on step, even when it returns no rows.
    let names = prepared
        .column_names()
        .map(|name| name.to_string())
        .collect();
    Ok((names, result))
}

/// [`query_owned_rows`] with a call's arguments; throws its failure.
///
/// # Safety
///
/// `params_arr` must be null or a Perry-runtime `ArrayHeader`.
unsafe fn query_call(
    stmt_handle: Handle,
    params_arr: *const ArrayHeader,
    first_only: bool,
) -> OwnedRows {
    require_statement_database_open(stmt_handle);
    let result = unsafe { params_from_array(params_arr) }
        .and_then(|values| query_owned_rows(stmt_handle, &values, first_only));
    match result {
        Ok(rows) => rows,
        Err(failure) => failure.throw(),
    }
}

/// `stmt.get(...params)` — return a single row, or `undefined`.
///
/// Returns `f64` carrying the NaN-boxed bits — perry-stdlib's
/// existing copy explains the SysV AMD64 ABI mismatch
/// (`#[repr(transparent)] u64` returns in RAX but the LLVM call
/// site expects `double` in XMM0). Same trick here.
///
/// # Safety
///
/// `params_arr` must be null or a Perry-runtime `ArrayHeader`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_sqlite_stmt_get(
    stmt_handle: Handle,
    params_arr: *const ArrayHeader,
) -> f64 {
    unsafe {
        let (names, rows, raw, safe_ints) = query_call(stmt_handle, params_arr, true);
        let Some(row) = rows.first() else {
            return bits(JsValue::UNDEFINED);
        };
        let refs = names.iter().map(String::as_str).collect::<Vec<_>>();
        let shape = (!raw).then(|| build_object_shape(&refs));
        bits(row_value(row, shape.as_ref(), safe_ints))
    }
}

/// `stmt.all(...params)` — return every row as an array of
/// objects.
///
/// # Safety
///
/// `params_arr` must be null or a Perry-runtime `ArrayHeader`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_sqlite_stmt_all(
    stmt_handle: Handle,
    params_arr: *const ArrayHeader,
) -> *mut ArrayHeader {
    unsafe {
        let (names, rows, raw, safe_ints) = query_call(stmt_handle, params_arr, false);
        rows_array(&names, &rows, raw, safe_ints)
    }
}

/// Every row, as [`row_value`] builds it.
unsafe fn rows_array(
    names: &[String],
    rows: &[Vec<SqliteValue>],
    raw: bool,
    safe_ints: bool,
) -> *mut ArrayHeader {
    unsafe {
        let scope = TransientRootScope::enter();
        let refs = names.iter().map(String::as_str).collect::<Vec<_>>();
        let shape = (!raw).then(|| build_object_shape(&refs));
        let built: Vec<_> = rows
            .iter()
            .map(|row| scope.root_nanbox(bits(row_value(row, shape.as_ref(), safe_ints))))
            .collect();
        array_from_rooted(&built)
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_sqlite_begin_transaction(db_handle: Handle) -> i32 {
    require_database_open(db_handle);
    let done = with_connection(db_handle, |conn| Ok(conn.execute("BEGIN TRANSACTION", [])?));
    i32::from(done.is_ok())
}

#[unsafe(no_mangle)]
pub extern "C" fn js_sqlite_commit(db_handle: Handle) -> i32 {
    require_database_open(db_handle);
    let done = with_connection(db_handle, |conn| Ok(conn.execute("COMMIT", [])?));
    i32::from(done.is_ok())
}

#[unsafe(no_mangle)]
pub extern "C" fn js_sqlite_rollback(db_handle: Handle) -> i32 {
    require_database_open(db_handle);
    let done = with_connection(db_handle, |conn| Ok(conn.execute("ROLLBACK", [])?));
    i32::from(done.is_ok())
}

#[unsafe(no_mangle)]
pub extern "C" fn js_sqlite_in_transaction(db_handle: Handle) -> i32 {
    with_connection(db_handle, |conn| Ok(i32::from(!conn.is_autocommit()))).unwrap_or(0)
}

/// Returns `1` if `handle` currently resolves to a `SqliteDbHandle` in
/// this crate's perry-ffi handle registry, `0` otherwise. Used by the
/// V8 bridge in `perry-jsruntime::bridge::native_object_to_v8` to
/// decide whether to materialize a `v8::Object` proxy with `prepare` /
/// `exec` / `pragma` / `close` / `transaction` method callbacks when a
/// sqlite Database crosses the native→V8 boundary (drizzle's
/// `BetterSQLiteSession` does `this.client.prepare(query.sql)` from
/// session.js — refs #1022).
#[unsafe(no_mangle)]
pub extern "C" fn js_sqlite_is_db_handle(handle: Handle) -> i32 {
    if perry_ffi::with_handle::<SqliteDbHandle, _, _>(handle, |_| ()).is_some() {
        1
    } else {
        0
    }
}

/// Returns `1` if `handle` currently resolves to a `SqliteStmtHandle`
/// in this crate's perry-ffi handle registry, `0` otherwise. Mirror
/// of `js_sqlite_is_db_handle` for the Statement side of the V8 proxy
/// materialization — drizzle's PreparedQuery calls `stmt.run(...)` /
/// `stmt.all(...)` / `stmt.get(...)` / `stmt.raw().all(...)` on the
/// handle returned from `client.prepare(...)`. Refs #1022.
#[unsafe(no_mangle)]
pub extern "C" fn js_sqlite_is_stmt_handle(handle: Handle) -> i32 {
    if perry_ffi::with_handle::<SqliteStmtHandle, _, _>(handle, |_| ()).is_some() {
        1
    } else {
        0
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod static_record_layout_tests {
    #[test]
    fn static_layout_binding_records_keep_all_declared_properties() {
        perry_ffi::initialize_runtime_fixture();
        let roots = perry_ffi::TransientRootScope::enter();
        let record =
            roots.root_addr(perry_ffi::runtime_layouts::RECORD_F0_0::alloc_record() as i64);
        for slot in 0..2 {
            assert_eq!(
                unsafe {
                    perry_ffi::js_object_get_field(
                        record.get() as *const perry_ffi::ObjectHeader,
                        slot,
                    )
                }
                .bits(),
                perry_ffi::JsValue::UNDEFINED.bits()
            );
        }
    }
}
