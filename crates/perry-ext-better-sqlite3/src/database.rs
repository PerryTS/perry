//! `new Database(filename, options)`, `db.pragma()`, `db.close()` and the
//! `verbose` logger, with better-sqlite3's checks and messages.

use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, Once};
use std::time::Duration;

use perry_ffi::agent_post::current_agent;
use perry_ffi::handle_lifecycle::ParkedPayloadOwner;
use perry_ffi::{
    Handle, JsThis, JsValue, NativeRegistrationIdentity, TransientRootScope, TransientRootedNanbox,
    alloc_string, call_value, register_handle,
};
use rusqlite::{Connection, OpenFlags, config::DbConfig, ffi, types::Value as SqliteValue};

use crate::error::Failure;
use crate::rows::{Mode, RowShape};
use crate::statement::{DATABASE_BUSY, check_database, check_idle, owned_rows};
use crate::{
    NOT_A_STRING, Shared, SqliteDbHandle, SqliteStmtHandle, TYPEOF_FUNCTION, TYPEOF_OBJECT,
};
use crate::{bits, js, js_value_typeof_tag, prepare_statement, with_connection};

unsafe extern "C" {
    fn js_object_has_property(object: f64, key: f64) -> f64;
}

pub(crate) fn nullish(value: f64) -> bool {
    js(value).is_null() || js(value).is_undefined()
}

fn undefined() -> f64 {
    bits(JsValue::UNDEFINED)
}

pub(crate) const NOT_OPTIONS: &str = "Expected second argument to be an options object";

/// An options object, or none when the argument is null or undefined.
pub(crate) struct Options(Option<TransientRootedNanbox>);

impl Options {
    pub(crate) fn new(
        scope: &TransientRootScope,
        value: f64,
        not_an_object: &'static str,
    ) -> Result<Self, Failure> {
        if nullish(value) {
            return Ok(Self(None));
        }
        if unsafe { js_value_typeof_tag(value) } != TYPEOF_OBJECT {
            return Err(Failure::Type(not_an_object));
        }
        Ok(Self(Some(scope.root_nanbox(value))))
    }

    /// `key in options`
    pub(crate) fn has(&self, key: &str) -> bool {
        self.0.is_some_and(|object| {
            let key = bits(JsValue::from_string_ptr(alloc_string(key).as_raw()));
            js(unsafe { js_object_has_property(object.get(), key) }).to_bool()
        })
    }

    /// `options[key]` when the object has the key.
    pub(crate) fn get(&self, key: &'static str) -> Option<f64> {
        let object = self.0.filter(|_| self.has(key))?;
        Some(unsafe { perry_ffi::runtime_get(object.get(), key.as_bytes()) })
    }

    pub(crate) fn flag(
        &self,
        key: &'static str,
        not_a_boolean: &'static str,
    ) -> Result<bool, Failure> {
        match self.get(key).map(js) {
            None => Ok(false),
            Some(value) if value.is_bool() => Ok(value.to_bool()),
            Some(_) => Err(Failure::Type(not_a_boolean)),
        }
    }
}

/// `new Database(filename, options)`. Throws when the database cannot be
/// opened as asked, so a handle always stands for an open connection.
///
/// # Safety
/// Called on a JS agent with two live JS values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_better_sqlite3_open(filename: f64, options: f64) -> Handle {
    match open(filename, options) {
        Ok(handle) => handle,
        Err(failure) => failure.throw(),
    }
}

pub(crate) fn open(filename: f64, options: f64) -> Result<Handle, Failure> {
    let scope = TransientRootScope::enter();
    let filename = scope.root_nanbox(filename);
    let kind = js(filename.get());
    if kind.is_number() {
        let message = "Perry cannot open a better-sqlite3 database from a file descriptor";
        return Err(Failure::Type(message));
    }
    if unsafe { crate::js_util_types_is_array_buffer_view(filename.get()) }.to_bits()
        == JsValue::from_bool(true).bits()
    {
        let message = "Perry cannot open a better-sqlite3 database from a Buffer";
        return Err(Failure::Type(message));
    }
    if !nullish(filename.get()) && !kind.is_any_string() {
        return Err(Failure::Type(NOT_A_STRING));
    }

    let options = Options::new(&scope, options, NOT_OPTIONS)?;
    if options.has("readOnly") {
        let message = r#"Misspelled option "readOnly" should be "readonly""#;
        return Err(Failure::Type(message));
    }
    if options.has("memory") {
        let message = r#"Option "memory" was removed in v7.0.0 (use ":memory:" filename instead)"#;
        return Err(Failure::Type(message));
    }
    let readonly = options.flag(
        "readonly",
        r#"Expected the "readonly" option to be a boolean"#,
    )?;
    let must_exist = options.flag(
        "fileMustExist",
        r#"Expected the "fileMustExist" option to be a boolean"#,
    )?;
    let timeout = scope.root_nanbox(options.get("timeout").unwrap_or(5000.0));
    let verbose = scope.root_nanbox(options.get("verbose").unwrap_or_else(undefined));
    let binding = scope.root_nanbox(options.get("nativeBinding").unwrap_or_else(undefined));
    let journal = options.get("journalFd").unwrap_or_else(undefined);

    // The options are read, and no JS runs below: owned strings start here.
    let name = js(filename.get()).to_owned_string().unwrap_or_default();
    // What `String.prototype.trim` removes.
    let path = name.trim_matches(|c: char| c == '\u{feff}' || c.is_whitespace() && c != '\u{85}');
    let memory = path.is_empty() || path == ":memory:";
    if readonly && memory {
        let message = "In-memory/temporary databases cannot be readonly";
        return Err(Failure::Type(message));
    }
    let timeout = js(timeout.get());
    if !timeout.is_number() || timeout.to_number() < 0.0 || timeout.to_number().fract() != 0.0 {
        let message = r#"Expected the "timeout" option to be a positive integer"#;
        return Err(Failure::Type(message));
    }
    if timeout.to_number() > f64::from(i32::MAX) {
        let message = r#"Option "timeout" cannot be greater than 2147483647"#;
        return Err(Failure::Range(message.into()));
    }
    if !nullish(verbose.get()) && unsafe { js_value_typeof_tag(verbose.get()) } != TYPEOF_FUNCTION {
        let message = r#"Expected the "verbose" option to be a function"#;
        return Err(Failure::Type(message));
    }
    if !js(journal).is_undefined() {
        let message = r#"The "journalFd" option can only be used when opening a database from a file descriptor"#;
        return Err(Failure::Type(message));
    }
    if !nullish(binding.get()) {
        let message = r#"Perry does not support the "nativeBinding" option of better-sqlite3"#;
        return Err(Failure::Type(message));
    }
    let directory = Path::new(path).parent().filter(|p| *p != Path::new(""));
    if !memory && !path.starts_with("file:") && directory.is_some_and(|p| !p.exists()) {
        let message = "Cannot open database because the directory does not exist";
        return Err(Failure::Type(message));
    }

    let conn = connect(path, readonly, must_exist)?;
    conn.busy_timeout(Duration::from_millis(timeout.to_number() as u64))?;
    conn.set_db_config(DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true)?;
    crate::dispatch_ext::ensure_registered();
    close_with_the_thread();
    if !nullish(verbose.get()) {
        scan_roots();
    }
    Ok(register_handle(SqliteDbHandle {
        conn: Mutex::new(Some(Arc::new(Shared::new(conn)))),
        name,
        memory,
        readonly,
        verbose: verbose.get().to_bits().into(),
        agent: current_agent(),
        busy: false.into(),
        iterators: 0.into(),
        safe_integers: false.into(),
        unsafe_mode: false.into(),
        transactions: false.into(),
    }))
}

/// Let the collector of this thread see the JS values that its databases keep.
pub(crate) fn scan_roots() {
    perry_ffi::gc_register_mutable_root_scanner_named("perry-ext-better-sqlite3", |visitor| {
        let agent = current_agent();
        // Shared borrows: a query of another thread does not hold up this one.
        perry_ffi::iter_handles_of::<SqliteDbHandle, _>(|db| {
            // A database of another thread keeps values of that thread's heap.
            if db.agent == agent {
                let mut verbose = db.verbose();
                visitor.visit_nanbox_f64_slot(&mut verbose);
                db.set_verbose(verbose);
                if let Some(shared) = db.lock().as_ref() {
                    shared.roots.visit(|slot| {
                        visitor.visit_nanbox_f64_slot(slot);
                    });
                }
            }
        });
    });
}

/// A thread that ends closes the databases it opened, as in better-sqlite3.
fn close_with_the_thread() {
    static HOOK: Once = Once::new();
    HOOK.call_once(|| {
        perry_ffi::index_handle_type::<SqliteDbHandle>();
        perry_ffi::agent_post::register_retire_hook(close_databases_of);
    });
}

/// Runs no JS: the heap of `agent` is about to go.
extern "C" fn close_databases_of(agent: u64) {
    let mut databases = Vec::new();
    perry_ffi::iter_handle_ids_of::<SqliteDbHandle, _>(|handle| databases.push(handle));
    let of_agent = |db: &SqliteDbHandle| db.agent == agent;
    databases.retain(|&handle| perry_ffi::with_handle(handle, of_agent) == Some(true));
    if databases.is_empty() {
        return;
    }
    for &handle in &databases {
        perry_ffi::with_handle::<SqliteDbHandle, _, _>(handle, |db| {
            if let Some(shared) = db.lock().as_ref() {
                shared.roots.end();
            }
        });
    }
    // SQLite cannot close under the cursor of an iteration that was left half way.
    perry_ffi::iter_handles_of::<SqliteStmtHandle, _>(|statement| {
        if databases.contains(&statement.db_handle) {
            statement.abandon();
        }
    });
    for handle in databases {
        // No cursor is left: what still runs is a call that the thread ended in,
        // or what still holds the connection (SQLite calls functions to plan, too).
        let inside = perry_ffi::with_handle::<SqliteDbHandle, _, _>(handle, |db| {
            db.lock()
                .take_if(|shared| shared.is_running() || Arc::strong_count(shared) > 1)
        });
        if let Some(shared) = inside.flatten() {
            shared.abandon();
        }
        perry_ffi::drop_handle(handle);
    }
}

fn connect(path: &str, readonly: bool, must_exist: bool) -> Result<Connection, Failure> {
    let access = match (readonly, must_exist) {
        (true, _) => OpenFlags::SQLITE_OPEN_READ_ONLY,
        (false, true) => OpenFlags::SQLITE_OPEN_READ_WRITE,
        (false, false) => OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE,
    };
    let flags = access | OpenFlags::SQLITE_OPEN_URI | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    Connection::open_with_flags(path, flags).map_err(|error| match Failure::from(error) {
        // rusqlite adds the path to SQLite's message.
        Failure::Sqlite { mut message, code } => {
            if let Some(sqlite) = message.strip_suffix(&format!(": {path}")) {
                message.truncate(sqlite.len());
            }
            Failure::Sqlite { message, code }
        }
        failure => failure,
    })
}

struct ClosedDatabases;

impl ParkedPayloadOwner for ClosedDatabases {
    fn release(&self, identity: NativeRegistrationIdentity) {
        drop(perry_ffi::release_reclaimed_payload(identity));
    }

    fn edges(&self, _: Handle, _: &mut Vec<u64>) {}
}

/// `db.close()`: release the connection now. The handle stays, because
/// `db.open`, `db.name` and the others remain readable, until the collector
/// proves that no JS value names it.
#[unsafe(no_mangle)]
pub extern "C" fn js_sqlite_close(db_handle: Handle) -> i32 {
    if let Err(failure @ Failure::Type(DATABASE_BUSY)) = check_idle(db_handle) {
        failure.throw();
    }
    let conn = perry_ffi::with_handle_mut::<SqliteDbHandle, _, _>(db_handle, |db| {
        db.set_verbose(undefined());
        db.lock().take()
    })
    .flatten();
    if conn.is_none() {
        return 0;
    }
    perry_ffi::park_reclaimable_ffi(db_handle, &ClosedDatabases);
    1
}

/// `db.close()` as a call sees it: it returns the database.
#[unsafe(no_mangle)]
pub extern "C" fn js_better_sqlite3_close(db_handle: Handle) -> Handle {
    js_sqlite_close(db_handle);
    db_handle
}

/// `db.exec(sql)` as a call sees it: it returns the database.
///
/// # Safety
/// Called on a JS agent with a live JS value.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_better_sqlite3_exec(db_handle: Handle, sql: f64) -> Handle {
    let sql = js(sql).to_owned_string();
    let done = match &sql {
        Some(sql) => exec(db_handle, sql),
        None => Err(Failure::Type(NOT_A_STRING)),
    };
    drop(sql);
    match done {
        Ok(()) => db_handle,
        Err(failure) => failure.throw(),
    }
}

/// `db.pragma(source, options)`: the rows, or the first column of the first
/// row with `{ simple: true }`.
///
/// # Safety
/// Called on a JS agent with two live JS values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_better_sqlite3_pragma(
    db_handle: Handle,
    source: f64,
    options: f64,
) -> f64 {
    match pragma_rows(db_handle, source, options) {
        Ok((shape, rows, simple)) => unsafe {
            let safe_integers = crate::safe_integers(db_handle);
            if simple {
                let first = rows.first();
                bits(first.map_or(JsValue::UNDEFINED, |row| shape.value(row, safe_integers)))
            } else {
                bits(JsValue::from_object_ptr(shape.array(&rows, safe_integers)))
            }
        },
        Err(failure) => failure.throw(),
    }
}

pub(crate) type PragmaRows = (RowShape, Vec<Vec<SqliteValue>>, bool);

pub(crate) fn pragma_rows(
    db_handle: Handle,
    source: f64,
    options: f64,
) -> Result<PragmaRows, Failure> {
    let scope = TransientRootScope::enter();
    let source = scope.root_nanbox(source);
    if !js(source.get()).is_any_string() {
        return Err(Failure::Type(NOT_A_STRING));
    }
    let simple = Options::new(&scope, options, NOT_OPTIONS)?
        .flag("simple", r#"Expected the "simple" option to be a boolean"#)?;
    let source = js(source.get()).to_owned_string().unwrap_or_default();
    let sql = format!("PRAGMA {source}");
    check_database(db_handle, true)?;
    with_connection(db_handle, |conn| check_one_statement(conn, &sql))?;
    log(db_handle, &sql)?;
    let mode = if simple { Mode::Pluck } else { Mode::Flat };
    let (shape, rows) = with_connection(db_handle, |conn| {
        owned_rows(&mut conn.prepare(&sql)?, &[], mode, simple)
    })?;
    Ok((shape, rows, simple))
}

pub(crate) fn has_logger(db_handle: Handle) -> bool {
    perry_ffi::with_handle::<SqliteDbHandle, _, _>(db_handle, |db| !nullish(db.verbose()))
        .unwrap_or(false)
}

/// Call the `verbose` function with `sql`. It runs JS: no lock may be held.
/// Every call it makes on the database is refused.
pub(crate) fn log(db_handle: Handle, sql: &str) -> Result<(), Failure> {
    if !has_logger(db_handle) {
        return Ok(());
    }
    let sql = bits(JsValue::from_string_ptr(alloc_string(sql).as_raw()));
    // Read after the allocation: a collection moves the function.
    let logger = perry_ffi::with_handle::<SqliteDbHandle, _, _>(db_handle, |db| db.verbose());
    let logger = logger.unwrap_or_else(undefined);
    let logged = while_busy(db_handle, || unsafe {
        call_value(logger, JsThis::UNDEFINED, &[sql])
    });
    logged.map(|_| ()).map_err(Failure::Js)
}

/// What the JS that `call` runs returns or throws. Every other call on the
/// database is refused meanwhile. The value is not rooted.
pub(crate) fn while_busy(db_handle: Handle, call: impl FnOnce() -> f64) -> Result<f64, f64> {
    let set_busy = |busy| {
        perry_ffi::with_handle::<SqliteDbHandle, _, _>(db_handle, |db| {
            db.busy.store(busy, Ordering::Relaxed);
        });
    };
    set_busy(true);
    let result = perry_ffi::catch_throw(call);
    set_busy(false);
    result
}

/// Log a statement with its parameters in place, before it runs.
pub(crate) fn log_statement(
    db_handle: Handle,
    sql: &str,
    values: &[SqliteValue],
) -> Result<(), Failure> {
    if !has_logger(db_handle) {
        return Ok(());
    }
    let expanded = with_connection(db_handle, |conn| {
        let mut prepared = prepare_statement(conn, sql)?;
        for (index, value) in values.iter().enumerate() {
            prepared.raw_bind_parameter(index + 1, value)?;
        }
        Ok(prepared.expanded_sql().unwrap_or_default())
    })?;
    log(db_handle, &expanded)
}

/// `db.exec(sql)`. With a logger, one statement at a time: each is logged
/// before it runs, and a later one can need what an earlier one creates.
pub(crate) fn exec(db_handle: Handle, mut sql: &str) -> Result<(), Failure> {
    check_database(db_handle, true)?;
    while has_logger(db_handle) {
        // better-sqlite3 leaves these out of the logged text.
        sql = sql.trim_start_matches(SKIPPED);
        let (length, expanded) = with_connection(db_handle, |conn| first_statement(conn, sql))?;
        if let Some(expanded) = expanded {
            log(db_handle, &expanded)?;
        }
        let (statement, rest) = sql.split_at(length);
        with_connection(db_handle, |conn| Ok(conn.execute_batch(statement)?))?;
        if rest.is_empty() {
            return Ok(());
        }
        sql = rest;
    }
    with_connection(db_handle, |conn| Ok(conn.execute_batch(sql)?))
}

/// What better-sqlite3 skips around a statement.
const SKIPPED: [char; 7] = [' ', '\t', '\n', '\x0b', '\x0c', '\r', ';'];

/// Refuse SQL with a second statement without compiling that statement: SQLite
/// applies a flag pragma when it compiles it, and rusqlite compiles the rest of
/// the text to learn whether it holds a statement.
pub(crate) fn check_one_statement(conn: &Connection, sql: &str) -> Result<(), Failure> {
    // Only SQLite tells a semicolon that ends a statement from one in a string,
    // a name or a comment.
    if !sql.trim_end_matches(SKIPPED).contains(';') {
        return Ok(());
    }
    let (length, _) = first_statement(conn, sql)?;
    if has_statement(&sql[length..]) {
        return Err(rusqlite::Error::MultipleStatement.into());
    }
    Ok(())
}

/// Whether text after a statement has more than semicolons and comments.
fn has_statement(mut sql: &str) -> bool {
    loop {
        sql = sql.trim_start_matches(SKIPPED);
        let comment_end = if sql.starts_with("/*") {
            "*/"
        } else if sql.starts_with("--") {
            "\n"
        } else {
            return !sql.is_empty() && !sql.starts_with('\0');
        };
        sql = sql[2..]
            .split_once(comment_end)
            .map_or("", |(_, rest)| rest);
    }
}

/// The length of the first statement of `sql`, and its text to log. Text that
/// does not compile, or has no statement, is all of `sql` with nothing to log.
fn first_statement(conn: &Connection, sql: &str) -> Result<(usize, Option<String>), Failure> {
    let all = (sql.len(), None);
    let Ok(length) = i32::try_from(sql.len()) else {
        return Ok(all);
    };
    let mut statement = std::ptr::null_mut();
    let mut tail = std::ptr::null();
    let start = sql.as_ptr().cast();
    // SAFETY: the pointers cover `sql`, the connection is locked by the caller,
    // and the statement is finalized before it returns.
    unsafe {
        let code = ffi::sqlite3_prepare_v2(conn.handle(), start, length, &mut statement, &mut tail);
        if code != ffi::SQLITE_OK || statement.is_null() {
            return Ok(all);
        }
        let text = ffi::sqlite3_sql(statement);
        let text = std::ffi::CStr::from_ptr(text)
            .to_string_lossy()
            .into_owned();
        ffi::sqlite3_finalize(statement);
        Ok((tail.offset_from(start) as usize, Some(text)))
    }
}
