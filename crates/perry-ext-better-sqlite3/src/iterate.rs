//! `stmt.iterate()`: an iterator that steps the statement once per row.
//!
//! The iterator locks its statement, and keeps the database from any write,
//! until it ends. One that is dropped half way keeps the locks, as in
//! better-sqlite3.

use std::rc::Rc;

use perry_ffi::{
    Handle, JsThis, JsValue, RawClosureHeader, TransientRootScope, TransientRootedNanbox,
    build_object_shape, js_function_info,
};
use rusqlite::types::Value as SqliteValue;
use rusqlite::{Connection, Statement};

use crate::error::Failure;
use crate::rows::{Mode, RowShape, owned_row, record_from_rooted};
use crate::statement::{SqliteStmtHandle, call, check_not_busy};
use crate::{Property, bits, database, js_symbol_well_known_iterator, method};
use crate::{SqliteDbHandle, define, settle, shared, with_connection};

/// A statement of its own, half way through its rows.
pub(crate) struct Cursor {
    /// Borrows `_connection`: declared first, so it is finalized first.
    statement: Statement<'static>,
    /// A second view of the database's connection, which does not close it.
    _connection: Rc<Connection>,
    shape: Option<Rc<RowShape>>,
    mode: Mode,
    safe_integers: bool,
    log_pending: bool,
}

// SAFETY: a cursor is used and dropped only by calls on its statement, which
// run on the thread that owns the database.
unsafe impl Send for Cursor {}

type Row = (Rc<RowShape>, Vec<SqliteValue>, bool);

impl Cursor {
    fn open(
        conn: &Connection,
        sql: &str,
        values: &[SqliteValue],
        mode: Mode,
        safe_integers: bool,
        log_pending: bool,
    ) -> Result<Self, Failure> {
        // SAFETY: the database refuses to close while it has a cursor, so the
        // connection outlives this view of it.
        let connection = Rc::new(unsafe { Connection::from_handle(conn.handle()) }?);
        // SAFETY: the `Rc` keeps the view in place for as long as the statement.
        let view: &'static Connection = unsafe { &*Rc::as_ptr(&connection) };
        let mut statement = view.prepare(sql)?;
        for (index, value) in values.iter().enumerate() {
            statement.raw_bind_parameter(index + 1, value)?;
        }
        Ok(Self {
            statement,
            _connection: connection,
            shape: None,
            mode,
            safe_integers,
            log_pending,
        })
    }

    /// The text to log before the first step.
    fn unlogged(&mut self) -> Option<String> {
        if !std::mem::take(&mut self.log_pending) {
            return None;
        }
        self.statement.expanded_sql()
    }

    /// The next row, or `None` at the end.
    fn step(&mut self) -> Result<Option<Row>, Failure> {
        let mut rows = self.statement.raw_query();
        let row = match rows.next()? {
            Some(row) => owned_row(row, self.mode)?,
            None => return Ok(None),
        };
        // Dropping `Rows` resets the statement to its first row.
        std::mem::forget(rows);
        let (mode, statement) = (self.mode, &self.statement);
        let shape = self
            .shape
            .get_or_insert_with(|| Rc::new(RowShape::of(mode, statement)));
        Ok(Some((shape.clone(), row, self.safe_integers)))
    }
}

/// `stmt.iterate(...params)`. The statement does not run before `next()`.
pub(crate) fn iterate(stmt_handle: Handle, args: &[TransientRootedNanbox]) -> Result<f64, Failure> {
    let call = call(stmt_handle)?;
    let values = call.start_reading(args)?;
    let log_pending = database::has_logger(call.db_handle);
    let cursor = with_connection(call.db_handle, |conn| {
        let sql = &call.source.sql;
        Cursor::open(
            conn,
            sql,
            &values,
            call.mode,
            call.safe_integers,
            log_pending,
        )
    })?;
    let iteration =
        perry_ffi::with_handle::<SqliteStmtHandle, _, _>(stmt_handle, |stmt| stmt.lock(cursor))
            .expect("the statement of a call in progress")?;
    perry_ffi::with_handle::<SqliteDbHandle, _, _>(call.db_handle, SqliteDbHandle::add_iterator);
    Ok(iterator(stmt_handle, iteration))
}

fn iterator(stmt_handle: Handle, iteration: u32) -> f64 {
    let scope = TransientRootScope::enter();
    let statement = bits(JsValue::from_handle(stmt_handle as u64));
    let captures = [
        scope.root_nanbox(statement),
        scope.root_nanbox(f64::from(iteration)),
    ];
    let object = scope.root_nanbox(bits(perry_ffi::alloc_object()));
    define(&object, Property::Name("statement"), &captures[0], true);
    for (name, info) in [
        ("next", js_function_info!(next, 0)),
        ("return", js_function_info!(return_, 0)),
    ] {
        let function = method(&scope, name, info, &captures);
        define(&object, Property::Name(name), &function, false);
    }
    let itself = method(
        &scope,
        "[Symbol.iterator]",
        js_function_info!(itself, 0),
        &[],
    );
    let symbol = scope.root_nanbox(unsafe { js_symbol_well_known_iterator() });
    define(&object, Property::Symbol(&symbol), &itself, false);
    object.get()
}

/// The statement and the number of the iterator whose method `closure` is.
unsafe fn captured(closure: *const RawClosureHeader) -> (Handle, u32) {
    let statement = unsafe { perry_ffi::closure_capture_f64(closure, 0) };
    let iteration = unsafe { perry_ffi::closure_capture_f64(closure, 1) };
    (crate::handle_id(statement), iteration as u32)
}

unsafe extern "C" fn next(closure: *const RawClosureHeader, _: JsThis) -> f64 {
    let (stmt_handle, iteration) = unsafe { captured(closure) };
    match step(stmt_handle, iteration) {
        Ok(None) => record(JsValue::UNDEFINED, true),
        Ok(Some((shape, row, safe_integers))) => {
            record(unsafe { shape.value(&row, safe_integers) }, false)
        }
        Err(failure) => failure.throw(),
    }
}

unsafe extern "C" fn return_(closure: *const RawClosureHeader, _: JsThis) -> f64 {
    let (stmt_handle, iteration) = unsafe { captured(closure) };
    match end(stmt_handle, iteration) {
        Ok(()) => record(JsValue::UNDEFINED, true),
        Err(failure) => failure.throw(),
    }
}

unsafe extern "C" fn itself(_: *const RawClosureHeader, this: JsThis) -> f64 {
    this.as_f64()
}

fn record(value: JsValue, done: bool) -> f64 {
    let scope = TransientRootScope::enter();
    let fields = [value, JsValue::from_bool(done)].map(|field| scope.root_nanbox(bits(field)));
    let shape = build_object_shape(&["value", "done"]);
    let record = unsafe { record_from_rooted(&scope, &shape, &fields) };
    bits(JsValue::from_object_ptr(record))
}

/// Run `f` on the cursor of an iterator, or `None` once it is done. No lock is
/// held: a SQL function runs JS in `f`.
fn with_cursor<R>(
    stmt_handle: Handle,
    iteration: u32,
    f: impl FnOnce(&mut Cursor) -> R,
) -> Option<R> {
    let mut cursor = take_cursor(stmt_handle, iteration)?;
    let result = f(&mut cursor);
    perry_ffi::with_handle::<SqliteStmtHandle, _, _>(stmt_handle, |stmt| stmt.put_cursor(cursor));
    Some(result)
}

fn take_cursor(stmt_handle: Handle, iteration: u32) -> Option<Cursor> {
    perry_ffi::with_handle::<SqliteStmtHandle, _, _>(stmt_handle, |stmt| {
        stmt.take_cursor(iteration)
    })
    .flatten()
}

pub(crate) fn step(stmt_handle: Handle, iteration: u32) -> Result<Option<Row>, Failure> {
    let db_handle = call(stmt_handle)?.db_handle;
    check_not_busy(db_handle, false)?;
    let logged = match with_cursor(stmt_handle, iteration, Cursor::unlogged).flatten() {
        Some(sql) => database::log(db_handle, &sql),
        None => Ok(()),
    };
    let row = logged.and_then(
        |()| match with_cursor(stmt_handle, iteration, Cursor::step) {
            Some(row) => settle(&*shared(db_handle)?, row),
            None => Ok(None),
        },
    );
    if !matches!(row, Ok(Some(_))) {
        end(stmt_handle, iteration)?;
    }
    row
}

/// Unlock the statement and the database, unless the iterator already did.
pub(crate) fn end(stmt_handle: Handle, iteration: u32) -> Result<(), Failure> {
    let db_handle = call(stmt_handle)?.db_handle;
    check_not_busy(db_handle, false)?;
    if let Some(cursor) = take_cursor(stmt_handle, iteration) {
        drop(cursor);
        perry_ffi::with_handle::<SqliteStmtHandle, _, _>(stmt_handle, SqliteStmtHandle::unlock);
        perry_ffi::with_handle::<SqliteDbHandle, _, _>(db_handle, SqliteDbHandle::remove_iterator);
        settle(&*shared(db_handle)?, Ok(()))?;
    }
    Ok(())
}

#[test]
fn an_iterator_expands_parameters_only_once_and_only_for_verbose() {
    use perry_ffi::bytes::{Brand, from_slice};

    perry_ffi::initialize_runtime_fixture();
    for verbose in [true, false] {
        let scope = TransientRootScope::enter();
        let options = scope.root_nanbox(bits(perry_ffi::alloc_object()));
        if verbose {
            let logger = method(&scope, "verbose", js_function_info!(itself, 0), &[]);
            define(&options, Property::Name("verbose"), &logger, true);
        }
        let db = crate::tests::open(":memory:", options.get());
        let stmt = crate::prepare_handle(db, Some("SELECT ?".into())).unwrap();
        let blob = vec![0x42; 1024 * 1024];
        let value = scope.root_nanbox(bits(from_slice(Brand::Buffer, &blob)));
        iterate(stmt, &[value]).unwrap();
        let pending = || with_cursor(stmt, 1, Cursor::unlogged).unwrap();
        let len = pending().map(|sql| sql.len());
        assert_eq!(len, verbose.then_some("SELECT x''".len() + blob.len() * 2));
        assert_eq!(pending(), None);
        end(stmt, 1).unwrap();
        assert_eq!(crate::js_sqlite_close(db), 1);
        perry_ffi::drop_handle(stmt);
    }
}
