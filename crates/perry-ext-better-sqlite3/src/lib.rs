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

mod bind;
mod database;
mod dispatch_ext;
mod error;
mod functions;
mod iterate;
mod rows;
mod settings;
mod statement;
mod transaction;

pub use database::{
    js_better_sqlite3_close, js_better_sqlite3_exec, js_better_sqlite3_open,
    js_better_sqlite3_pragma, js_sqlite_close,
};
use error::Failure;
use rows::{array_from_rooted, record_from_rooted};
pub use statement::SqliteStmtHandle;
use statement::{DATABASE_NOT_OPEN, Rows, Source, check_database};

use perry_ffi::{
    ArrayHeader, ErrorKind, Handle, JsString, JsValue, ObjectHeader, StringHeader,
    TransientRootScope, TransientRootedNanbox, alloc_bigint_from_str, alloc_string, bigint_value,
    build_object_shape, js_object_set_field, read_string, register_handle,
};
use rusqlite::{CachedStatement, Connection, Statement, ffi};
use std::ops::{Deref, DerefMut};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

unsafe extern "C" {
    fn js_object_define_property(object: f64, key: f64, descriptor: f64) -> f64;
    fn js_symbol_well_known_iterator() -> f64;
    /// A library was loaded that can write the environment itself.
    fn js_process_note_foreign_code();
    fn js_util_types_is_array_buffer_view(value: f64) -> f64;
    fn js_value_typeof_tag(value: f64) -> u32;
}

// `ValueTypeofTag` in perry-runtime.
const TYPEOF_OBJECT: u32 = 1;
const TYPEOF_FUNCTION: u32 = 5;

const POINTER_MASK: u64 = 0x0000_FFFF_FFFF_FFFF;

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

/// An open connection.
struct Shared {
    connection: Connection,
    /// The connection for a call that a SQL function can make: `connection` can
    /// be borrowed there, and panics.
    raw: *mut ffi::sqlite3,
    /// The JS values of its SQL functions.
    roots: Arc<functions::Roots>,
}

// SAFETY: every call on a database runs on the thread that owns it.
unsafe impl Send for Shared {}
unsafe impl Sync for Shared {}

impl Shared {
    fn new(connection: Connection) -> Self {
        // SAFETY: the pointer is not used after the connection.
        let raw = unsafe { connection.handle() };
        Self {
            connection,
            raw,
            roots: Arc::default(),
        }
    }

    /// Whether a statement is in the middle of a step.
    fn is_running(&self) -> bool {
        !self.running_statement().is_null()
    }

    fn running_statement(&self) -> *mut ffi::sqlite3_stmt {
        let mut statement = std::ptr::null_mut();
        // SAFETY: the connection is open.
        unsafe {
            loop {
                statement = ffi::sqlite3_next_stmt(self.raw, statement);
                if statement.is_null() || ffi::sqlite3_stmt_busy(statement) != 0 {
                    return statement;
                }
            }
        }
    }

    /// End what a thread left running when it ended inside a SQL function: roll
    /// back and release the locks. The Rust frames of the call are gone without
    /// their destructors, and nothing says which statements they owned (a
    /// virtual table owns some too), so the connection itself is leaked.
    fn abandon(self: Arc<Self>) {
        // SAFETY: the connection is open, and the thread runs no other call on it.
        unsafe {
            loop {
                let statement = self.running_statement();
                if statement.is_null() {
                    break;
                }
                // An interrupted statement fails, and undoes its own writes.
                ffi::sqlite3_interrupt(self.raw);
                if ffi::sqlite3_step(statement) == ffi::SQLITE_ROW {
                    break;
                }
            }
            if self.in_transaction() {
                let (sql, null) = (c"ROLLBACK".as_ptr(), std::ptr::null_mut());
                ffi::sqlite3_exec(self.raw, sql, None, null, null.cast());
            }
        }
        std::mem::forget(self);
    }

    fn in_transaction(&self) -> bool {
        // SAFETY: the connection is open.
        unsafe { ffi::sqlite3_get_autocommit(self.raw) == 0 }
    }
}

impl Deref for Shared {
    type Target = Connection;

    fn deref(&self) -> &Connection {
        &self.connection
    }
}

pub struct SqliteDbHandle {
    /// None once the database is closed.
    conn: Mutex<Option<Arc<Shared>>>,
    name: String,
    memory: bool,
    readonly: bool,
    /// The function that gets each SQL string before it runs, or undefined.
    /// A GC root, visited by the scanner `open` registers.
    verbose: AtomicU64,
    /// The JS thread that opened the database: only its collector visits its values.
    agent: u64,
    /// A call runs the logger or a SQL function: every other call on the database is refused.
    busy: AtomicBool,
    /// Iterations in progress: a call that can write is refused.
    iterators: AtomicU32,
    /// `defaultSafeIntegers()`: the mode of a new statement.
    safe_integers: AtomicBool,
    /// `unsafeMode()`: an iteration does not refuse writes.
    unsafe_mode: AtomicBool,
    /// `transaction()` was called.
    transactions: AtomicBool,
}

impl SqliteDbHandle {
    fn verbose(&self) -> f64 {
        f64::from_bits(self.verbose.load(Ordering::Relaxed))
    }

    fn set_verbose(&self, function: f64) {
        self.verbose.store(function.to_bits(), Ordering::Relaxed);
    }

    fn is_busy(&self) -> bool {
        self.busy.load(Ordering::Relaxed)
    }

    fn safe_integers(&self) -> bool {
        self.safe_integers.load(Ordering::Relaxed)
    }

    fn is_unsafe(&self) -> bool {
        self.unsafe_mode.load(Ordering::Relaxed)
    }

    fn iterates(&self) -> bool {
        self.iterators.load(Ordering::Relaxed) != 0
    }

    fn add_iterator(&self) {
        self.iterators.fetch_add(1, Ordering::Relaxed);
    }

    fn remove_iterator(&self) {
        self.iterators.fetch_sub(1, Ordering::Relaxed);
    }

    fn lock(&self) -> MutexGuard<'_, Option<Arc<Shared>>> {
        self.conn
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// The connection of `db_handle`. No lock is held while the caller uses it.
fn shared(db_handle: Handle) -> Result<Arc<Shared>, Failure> {
    perry_ffi::with_handle::<SqliteDbHandle, _, _>(db_handle, |db| db.lock().clone())
        .flatten()
        .ok_or(Failure::Type(DATABASE_NOT_OPEN))
}

/// Run `f` on the connection of `db_handle`. Only a SQL function runs JS in
/// `f`, and what it throws is the failure of the call.
fn with_connection<R>(
    db_handle: Handle,
    f: impl FnOnce(&Connection) -> Result<R, Failure>,
) -> Result<R, Failure> {
    let shared = shared(db_handle)?;
    let result = f(&shared);
    settle(&shared, result)
}

/// The result of a call that ran SQL, or what a SQL function threw in it.
fn settle<R>(shared: &Shared, result: Result<R, Failure>) -> Result<R, Failure> {
    match shared.roots.take_thrown() {
        Some(thrown) => Err(Failure::Js(thrown)),
        None => result,
    }
}

fn safe_integers(db_handle: Handle) -> bool {
    perry_ffi::with_handle::<SqliteDbHandle, _, _>(db_handle, SqliteDbHandle::safe_integers)
        .unwrap_or(false)
}

unsafe fn read_str(ptr: *const StringHeader) -> Option<String> {
    unsafe {
        let handle = JsString::from_raw(ptr as *mut StringHeader);
        read_string(handle).map(String::from)
    }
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
    let sql = sql.ok_or(Failure::Type(NOT_A_STRING))?;
    check_database(db_handle, false)?;
    let source = with_connection(db_handle, |conn| {
        database::check_one_statement(conn, &sql)?;
        let prepared = prepare_statement(conn, &sql)?;
        let parameters = 1..=prepared.parameter_count();
        Ok(Source {
            parameters: parameters
                .map(|index| prepared.parameter_name(index).map(|name| name[1..].into()))
                .collect(),
            reader: prepared.column_count() > 0,
            readonly: prepared.readonly(),
            sql: sql.clone(),
        })
    })?;
    let safe_integers = safe_integers(db_handle);
    let statement = SqliteStmtHandle::new(source, db_handle, safe_integers);
    Ok(register_handle(statement))
}

/// `stmt.raw()` for the callers that find this crate by its C symbols. A call
/// in JS goes through the method dispatch, which can also turn the mode off.
#[unsafe(no_mangle)]
pub extern "C" fn js_sqlite_stmt_raw(stmt_handle: Handle) -> Handle {
    match statement::toggle(stmt_handle, "raw", &[]) {
        Ok(()) => stmt_handle,
        Err(failure) => failure.throw(),
    }
}

/// Where the value of a result column comes from; an expression has only a name.
struct ColumnOrigin {
    name: String,
    database: Option<String>,
    table: Option<String>,
    column: Option<String>,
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
/// `stmt_handle` must be a registry id; a foreign or dead one throws.
#[unsafe(no_mangle)]
pub extern "C" fn js_sqlite_stmt_columns(stmt_handle: Handle) -> *mut ArrayHeader {
    unsafe {
        let call = match columns_call(stmt_handle) {
            Ok(call) => call,
            Err(failure) => failure.throw(),
        };
        let metadata = with_connection(call.db_handle, |conn| {
            let prepared = conn.prepare(&call.source.sql)?;
            let decl_types: Vec<Option<String>> = prepared
                .columns()
                .map(|c| c.decl_type().map(str::to_string))
                .collect();
            let origins: Vec<ColumnOrigin> = prepared
                .columns_with_metadata()
                .map(|c| ColumnOrigin {
                    name: c.name().to_string(),
                    database: c.database_name().map(str::to_string),
                    table: c.table_name().map(str::to_string),
                    column: c.origin_name().map(str::to_string),
                })
                .collect();
            Ok((decl_types, origins))
        });
        // A throw runs no destructors.
        drop(call);
        let (decl_types, origins) = match metadata {
            Ok(metadata) => metadata,
            Err(failure) => failure.throw(),
        };

        let shape = build_object_shape(&COLUMN_KEYS);
        let records_scope = TransientRootScope::enter();
        let records: Vec<TransientRootedNanbox> = origins
            .iter()
            .enumerate()
            .map(|(idx, origin)| {
                let decl_type = decl_types.get(idx).cloned().flatten();
                let scope = TransientRootScope::enter();
                // Slot order matches COLUMN_KEYS. Each string is rooted before
                // the next allocation, and the record is born after all five.
                let values: Vec<TransientRootedNanbox> = [
                    Some(origin.name.as_str()),
                    origin.column.as_deref(),
                    origin.table.as_deref(),
                    origin.database.as_deref(),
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

fn columns_call(stmt_handle: Handle) -> Result<statement::Call, Failure> {
    let call = statement::call(stmt_handle)?;
    if !call.source.reader {
        let message = "The columns() method is only for statements that return data";
        return Err(Failure::Type(message));
    }
    check_database(call.db_handle, false)?;
    Ok(call)
}

fn bits(value: JsValue) -> f64 {
    f64::from_bits(value.bits())
}

fn js(value: f64) -> JsValue {
    JsValue::from_bits(value.to_bits())
}

/// The registry id of a Database or a Statement value.
fn handle_id(value: f64) -> Handle {
    (value.to_bits() & POINTER_MASK) as Handle
}

/// Whether a runtime predicate answered `true`.
fn truthy(answer: f64) -> bool {
    js(answer).to_bool()
}

enum Property<'a> {
    Name(&'a str),
    Symbol(&'a TransientRootedNanbox),
}

/// Define a property that is not writable.
fn define(
    object: &TransientRootedNanbox,
    property: Property<'_>,
    value: &TransientRootedNanbox,
    enumerable: bool,
) {
    let scope = TransientRootScope::enter();
    let key = match property {
        Property::Name(name) => {
            scope.root_nanbox(bits(JsValue::from_string_ptr(alloc_string(name).as_raw())))
        }
        Property::Symbol(symbol) => *symbol,
    };
    let enumerable = scope.root_nanbox(bits(JsValue::from_bool(enumerable)));
    let shape = build_object_shape(&["value", "enumerable"]);
    let descriptor = unsafe { record_from_rooted(&scope, &shape, &[*value, enumerable]) };
    let descriptor = bits(JsValue::from_object_ptr(descriptor));
    unsafe { js_object_define_property(object.get(), key.get(), descriptor) };
}

/// A function called `name` that captures `captures`.
fn method(
    scope: &TransientRootScope,
    name: &str,
    info: &'static perry_ffi::JsFunctionInfo,
    captures: &[TransientRootedNanbox],
) -> TransientRootedNanbox {
    let closure = perry_ffi::alloc_closure(info, captures.len() as u32);
    for (slot, value) in captures.iter().enumerate() {
        unsafe { perry_ffi::set_closure_capture_f64(closure, slot as u32, value.get()) };
    }
    let function = scope.root_nanbox(bits(JsValue::from_object_ptr(closure)));
    let name_value = JsValue::from_string_ptr(alloc_string(name).as_raw());
    let name_value = scope.root_nanbox(bits(name_value));
    define(&function, Property::Name("name"), &name_value, false);
    function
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
        let result = perry_ffi::runtime_layouts::RECORD_F0_0.alloc_record();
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
    let scope = TransientRootScope::enter();
    let args = unsafe { rooted_args(&scope, params_arr) };
    let result = statement::run(stmt_handle, &args);
    drop(args);
    match result {
        Ok((changes, last_id, safe_ints)) => unsafe {
            run_result(changes as f64, last_id, safe_ints)
        },
        Err(failure) => failure.throw(),
    }
}

/// The arguments of a call. A null pointer, or the bits of an argument the
/// call leaves out, is no arguments.
unsafe fn rooted_args(
    scope: &TransientRootScope,
    params_arr: *const ArrayHeader,
) -> Vec<TransientRootedNanbox> {
    if params_arr.is_null() || (params_arr as usize as u64) >> 48 != 0 {
        return Vec::new();
    }
    (0..unsafe { perry_ffi::js_array_length(params_arr) })
        .map(|i| scope.root_nanbox(bits(unsafe { perry_ffi::js_array_get(params_arr, i) })))
        .collect()
}

/// [`statement::query`] with a call's arguments; throws its failure.
///
/// # Safety
///
/// `params_arr` must be null or a Perry-runtime `ArrayHeader`.
unsafe fn query_call(
    stmt_handle: Handle,
    params_arr: *const ArrayHeader,
    first_only: bool,
) -> Rows {
    let scope = TransientRootScope::enter();
    let args = unsafe { rooted_args(&scope, params_arr) };
    let result = statement::query(stmt_handle, &args, first_only);
    drop(args);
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
        let (shape, rows, safe_ints) = query_call(stmt_handle, params_arr, true);
        bits(
            rows.first()
                .map_or(JsValue::UNDEFINED, |row| shape.value(row, safe_ints)),
        )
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
        let (shape, rows, safe_ints) = query_call(stmt_handle, params_arr, false);
        shape.array(&rows, safe_ints)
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
        let record = roots.root_addr(perry_ffi::runtime_layouts::RECORD_F0_0.alloc_record() as i64);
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
