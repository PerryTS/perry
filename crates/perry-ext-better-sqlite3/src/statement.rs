//! A prepared statement: its state, and when a call on it may run.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use perry_ffi::{Handle, TransientRootedNanbox};
use rusqlite::types::Value as SqliteValue;

use crate::error::Failure;
use crate::iterate::Cursor;
use crate::rows::{Mode, RowShape, owned_row};
use crate::{SqliteDbHandle, bind, database, js, prepare_statement, with_connection};

pub(crate) const DATABASE_NOT_OPEN: &str = "The database connection is not open";
pub(crate) const DATABASE_BUSY: &str = "This database connection is busy executing a query";
const STATEMENT_BUSY: &str = "This statement is busy executing a query";
const NOT_A_BOOLEAN: &str = "Expected first argument to be a boolean";

pub struct SqliteStmtHandle {
    pub(crate) source: Arc<Source>,
    pub db_handle: Handle,
    /// Keeps the id of a closed database from naming another database while
    /// this statement can still use it.
    _db_lease: Option<perry_ffi::NativeRegistrationLease>,
    state: Mutex<State>,
}

/// What SQLite tells about the SQL when it is prepared.
pub(crate) struct Source {
    pub(crate) sql: String,
    /// The parameters in order: a name without its prefix, or `None` for `?`.
    pub(crate) parameters: Vec<Option<String>>,
    pub(crate) reader: bool,
    pub(crate) readonly: bool,
}

struct State {
    mode: Mode,
    /// INTEGER columns come back as BigInt.
    safe_integers: bool,
    /// The values of `bind()`.
    bound: Option<Arc<Vec<SqliteValue>>>,
    /// An iteration is in progress.
    locked: bool,
    /// Its cursor, except during a step: a SQL function can read this state.
    cursor: Option<Cursor>,
    /// Which iterator the cursor belongs to.
    iteration: u32,
}

/// A copy of what a call needs, so that no lock is held while it runs JS.
pub(crate) struct Call {
    pub(crate) source: Arc<Source>,
    pub(crate) db_handle: Handle,
    pub(crate) mode: Mode,
    pub(crate) safe_integers: bool,
    bound: Option<Arc<Vec<SqliteValue>>>,
    locked: bool,
}

impl SqliteStmtHandle {
    pub(crate) fn new(source: Source, db_handle: Handle, safe_integers: bool) -> Self {
        Self {
            source: Arc::new(source),
            db_handle,
            _db_lease: perry_ffi::handle_registration(db_handle).and_then(|db| {
                perry_ffi::acquire_handle_registration(db, perry_ffi::NativeLeaseKind::Wrapper)
            }),
            state: Mutex::new(State {
                mode: Mode::Flat,
                safe_integers,
                bound: None,
                locked: false,
                cursor: None,
                iteration: 0,
            }),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn is_locked(&self) -> bool {
        self.state().locked
    }

    /// Lock the statement with `cursor` and return the number of its iterator.
    pub(crate) fn lock(&self, cursor: Cursor) -> Result<u32, Failure> {
        let mut state = self.state();
        // A getter among the arguments can have locked it since the call began.
        if state.locked {
            return Err(Failure::Type(STATEMENT_BUSY));
        }
        state.locked = true;
        state.cursor = Some(cursor);
        state.iteration = state.iteration.wrapping_add(1);
        Ok(state.iteration)
    }

    /// The cursor of iterator number `iteration`, if it is not done.
    pub(crate) fn take_cursor(&self, iteration: u32) -> Option<Cursor> {
        let mut state = self.state();
        if state.iteration != iteration {
            return None;
        }
        state.cursor.take()
    }

    pub(crate) fn put_cursor(&self, cursor: Cursor) {
        self.state().cursor = Some(cursor);
    }

    pub(crate) fn unlock(&self) {
        self.state().locked = false;
    }

    /// End an iteration that was left half way.
    pub(crate) fn abandon(&self) {
        let mut state = self.state();
        state.locked = false;
        state.cursor = None;
    }
}

pub(crate) fn call(stmt_handle: Handle) -> Result<Call, Failure> {
    perry_ffi::with_handle::<SqliteStmtHandle, _, _>(stmt_handle, |stmt| {
        let state = stmt.state();
        Call {
            source: stmt.source.clone(),
            db_handle: stmt.db_handle,
            mode: state.mode,
            safe_integers: state.safe_integers,
            bound: state.bound.clone(),
            locked: state.locked,
        }
    })
    .ok_or(Failure::Type(DATABASE_NOT_OPEN))
}

/// Refuse a call on a database that is closed or busy. An iteration in
/// progress refuses only a call that can write, and in unsafe mode none.
pub(crate) fn check_database(db_handle: Handle, writes: bool) -> Result<(), Failure> {
    with_connection(db_handle, |_| Ok(()))?;
    check_not_busy(db_handle, writes)
}

pub(crate) fn check_not_busy(db_handle: Handle, writes: bool) -> Result<(), Failure> {
    let busy = perry_ffi::with_handle::<SqliteDbHandle, _, _>(db_handle, |db| {
        db.is_busy() || writes && db.iterates() && !db.is_unsafe()
    });
    match busy {
        Some(true) => Err(Failure::Type(DATABASE_BUSY)),
        _ => Ok(()),
    }
}

/// Refuse a call that no iteration allows, in unsafe mode either.
pub(crate) fn check_idle(db_handle: Handle) -> Result<(), Failure> {
    check_database(db_handle, false)?;
    let iterates =
        perry_ffi::with_handle::<SqliteDbHandle, _, _>(db_handle, SqliteDbHandle::iterates);
    match iterates {
        Some(true) => Err(Failure::Type(DATABASE_BUSY)),
        _ => Ok(()),
    }
}

/// The argument of a mode: `true` when the call has none.
pub(crate) fn switch(args: &[f64]) -> Result<bool, Failure> {
    match args.first().copied().map(js) {
        None => Ok(true),
        Some(value) if value.is_bool() => Ok(value.to_bool()),
        Some(_) => Err(Failure::Type(NOT_A_BOOLEAN)),
    }
}

impl Call {
    fn check_unlocked(&self) -> Result<(), Failure> {
        if self.locked {
            return Err(Failure::Type(STATEMENT_BUSY));
        }
        Ok(())
    }

    /// Whether the statement can run now, and the values it runs with.
    fn start(
        &self,
        args: &[TransientRootedNanbox],
        writes: bool,
    ) -> Result<Arc<Vec<SqliteValue>>, Failure> {
        check_database(self.db_handle, false)?;
        self.check_unlocked()?;
        check_not_busy(self.db_handle, writes)?;
        match &self.bound {
            None => Ok(Arc::new(bind::bind(&self.source.parameters, args)?)),
            Some(bound) if args.is_empty() => Ok(bound.clone()),
            Some(_) => Err(Failure::Type("This statement already has bound parameters")),
        }
    }

    /// [`Self::start`] for a call that returns rows.
    pub(crate) fn start_reading(
        &self,
        args: &[TransientRootedNanbox],
    ) -> Result<Arc<Vec<SqliteValue>>, Failure> {
        if !self.source.reader {
            let message = "This statement does not return data. Use run() instead";
            return Err(Failure::Type(message));
        }
        self.start(args, false)
    }
}

/// `raw`, `pluck`, `expand` and `safeIntegers`; no argument turns the mode on.
pub(crate) fn toggle(stmt_handle: Handle, name: &str, args: &[f64]) -> Result<(), Failure> {
    let call = call(stmt_handle)?;
    let (mode, not_a_reader) = match name {
        "raw" => (
            Some(Mode::Raw),
            "The raw() method is only for statements that return data",
        ),
        "pluck" => (
            Some(Mode::Pluck),
            "The pluck() method is only for statements that return data",
        ),
        "expand" => (
            Some(Mode::Expand),
            "The expand() method is only for statements that return data",
        ),
        _ => (None, ""),
    };
    if mode.is_some() && !call.source.reader {
        return Err(Failure::Type(not_a_reader));
    }
    check_not_busy(call.db_handle, false)?;
    call.check_unlocked()?;
    let on = switch(args)?;
    perry_ffi::with_handle::<SqliteStmtHandle, _, _>(stmt_handle, |stmt| {
        let mut state = stmt.state();
        match mode {
            None => state.safe_integers = on,
            Some(mode) if on => state.mode = mode,
            Some(mode) if state.mode == mode => state.mode = Mode::Flat,
            Some(_) => {}
        }
    });
    Ok(())
}

/// `stmt.bind(...params)`: the values of every later run.
pub(crate) fn bind_once(
    stmt_handle: Handle,
    args: &[TransientRootedNanbox],
) -> Result<(), Failure> {
    let call = call(stmt_handle)?;
    if call.bound.is_some() {
        let message = "The bind() method can only be invoked once per statement object";
        return Err(Failure::Type(message));
    }
    let values = call.start(args, false)?;
    perry_ffi::with_handle::<SqliteStmtHandle, _, _>(stmt_handle, |stmt| {
        stmt.state().bound = Some(values);
    });
    Ok(())
}

/// Step the statement to its end: the rows changed, the last rowid and safe integers.
pub(crate) fn run(
    stmt_handle: Handle,
    args: &[TransientRootedNanbox],
) -> Result<(u64, i64, bool), Failure> {
    let call = call(stmt_handle)?;
    let values = call.start(args, true)?;
    let sql = &call.source.sql;
    database::log_statement(call.db_handle, sql, &values)?;
    with_connection(call.db_handle, |conn| {
        let before = conn.total_changes();
        let mut prepared = prepare_statement(conn, sql)?;
        let values = rusqlite::params_from_iter(values.iter());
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
        Ok((changes, conn.last_insert_rowid(), call.safe_integers))
    })
}

/// How to build the rows, the rows and safe integers.
pub(crate) type Rows = (RowShape, Vec<Vec<SqliteValue>>, bool);

/// The rows of `get` (the first one) and `all`.
pub(crate) fn query(
    stmt_handle: Handle,
    args: &[TransientRootedNanbox],
    first_only: bool,
) -> Result<Rows, Failure> {
    let call = call(stmt_handle)?;
    let values = call.start_reading(args)?;
    let sql = &call.source.sql;
    database::log_statement(call.db_handle, sql, &values)?;
    let (shape, rows) = with_connection(call.db_handle, |conn| {
        let mut prepared = prepare_statement(conn, sql)?;
        owned_rows(&mut prepared, &values, call.mode, first_only)
    })?;
    Ok((shape, rows, call.safe_integers))
}

/// The rows of a prepared statement and how to build them.
pub(crate) fn owned_rows(
    prepared: &mut rusqlite::Statement<'_>,
    values: &[SqliteValue],
    mode: Mode,
    first_only: bool,
) -> Result<(RowShape, Vec<Vec<SqliteValue>>), Failure> {
    let mut rows = prepared.query(rusqlite::params_from_iter(values))?;
    let mut result = Vec::new();
    // A step error aborts the result instead of returning the rows read so
    // far as if they were the whole answer.
    while let Some(row) = rows.next()? {
        result.push(owned_row(row, mode)?);
        if first_only {
            break;
        }
    }
    drop(rows);
    Ok((RowShape::of(mode, prepared), result))
}
