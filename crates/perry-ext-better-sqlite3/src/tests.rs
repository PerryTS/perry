use super::*;
use crate::bind::{limbs_to_i64, parameter_value, NO_SQLITE_TYPE};
use crate::rows::{sqlite_value_to_jsvalue_with, Record, RowShape};
use perry_ffi::{drop_handle, js_array_get, js_array_length, js_object_get_field};
use perry_ffi::{js_array_alloc, js_array_push};
use rusqlite::types::Value as SqliteValue;

fn make_in_memory_db() -> Handle {
    open(":memory:", bits(JsValue::UNDEFINED))
}

fn js_string(text: &str) -> f64 {
    bits(JsValue::from_string_ptr(alloc_string(text).as_raw()))
}

pub(crate) fn open(path: &str, options: f64) -> Handle {
    perry_ffi::initialize_runtime_fixture();
    unsafe { js_better_sqlite3_open(js_string(path), options) }
}

#[test]
fn open_in_memory_returns_valid_handle() {
    let h = make_in_memory_db();
    assert!(h > 0, "open returned {}", h);
}

#[test]
fn exec_create_then_insert() {
    let h = make_in_memory_db();
    let create = alloc_string("CREATE TABLE t (id INTEGER, name TEXT)");
    let r = unsafe { js_sqlite_exec(h, create.as_raw() as *const _) };
    assert_eq!(r, 1);
    let insert = alloc_string("INSERT INTO t VALUES (1, 'alice')");
    let r = unsafe { js_sqlite_exec(h, insert.as_raw() as *const _) };
    assert_eq!(r, 1);
}

#[test]
fn transactions() {
    let h = make_in_memory_db();
    let create = alloc_string("CREATE TABLE t (id INTEGER)");
    unsafe { js_sqlite_exec(h, create.as_raw() as *const _) };
    assert_eq!(js_sqlite_begin_transaction(h), 1);
    assert_eq!(js_sqlite_in_transaction(h), 1);
    assert_eq!(js_sqlite_commit(h), 1);
    assert_eq!(js_sqlite_in_transaction(h), 0);
}

/// `all()` (record and raw mode), `get()` and `columns()` build their
/// values, records and result arrays under transient roots; the results
/// must read back exactly as before.
#[test]
fn rows_and_columns_read_back_through_their_roots() {
    perry_ffi::initialize_runtime_fixture();
    let h = make_in_memory_db();
    for sql in [
        "CREATE TABLE people (ident INTEGER, label_text TEXT)",
        "INSERT INTO people VALUES (1, 'alice-row'), (2, 'bobby-row'), (3, 'carol-row')",
    ] {
        let sql = alloc_string(sql);
        assert_eq!(unsafe { js_sqlite_exec(h, sql.as_raw() as *const _) }, 1);
    }
    let sql = alloc_string("SELECT ident, label_text FROM people ORDER BY ident");
    let stmt = unsafe { js_sqlite_prepare(h, sql.as_raw() as *const _) };
    let text = |v: JsValue| {
        read_string(unsafe { JsString::from_raw(v.as_string_ptr()) }).map(str::to_owned)
    };
    unsafe {
        let all = js_sqlite_stmt_all(stmt, std::ptr::null());
        assert_eq!(js_array_length(all), 3);
        let row = js_array_get(all, 1).as_pointer::<ObjectHeader>();
        assert_eq!(
            text(js_object_get_field(row, 1)).as_deref(),
            Some("bobby-row")
        );

        let one = JsValue::from_bits(js_sqlite_stmt_get(stmt, std::ptr::null()).to_bits())
            .as_pointer::<ObjectHeader>();
        assert_eq!(js_object_get_field(one, 0).to_number(), 1.0);
        assert_eq!(
            text(js_object_get_field(one, 1)).as_deref(),
            Some("alice-row")
        );

        let columns = js_sqlite_stmt_columns(stmt);
        assert_eq!(js_array_length(columns), 2);
        let label = js_array_get(columns, 1).as_pointer::<ObjectHeader>();
        // COLUMN_KEYS order: name, column, table, database, type.
        assert_eq!(
            text(js_object_get_field(label, 0)).as_deref(),
            Some("label_text")
        );
        assert_eq!(
            text(js_object_get_field(label, 2)).as_deref(),
            Some("people")
        );

        js_sqlite_stmt_raw(stmt);
        let raw = js_sqlite_stmt_all(stmt, std::ptr::null());
        assert_eq!(js_array_length(raw), 3);
        let last = js_array_get(raw, 2).as_pointer::<ArrayHeader>();
        assert_eq!(js_array_length(last), 2);
        assert_eq!(text(js_array_get(last, 1)).as_deref(), Some("carol-row"));
    }
}

#[test]
fn close_drops_handle() {
    let h = make_in_memory_db();
    assert_eq!(js_sqlite_close(h), 1);
    // Second close is a no-op (handle already gone).
    assert_eq!(js_sqlite_close(h), 0);
}

// SQLite authorizes these simple statements during preparation, not execution.
// Keep the counter boxed until the authorizer has been detached, including on panic.
struct PrepareCounter {
    db: Handle,
    count: Box<AuthorizationCount>,
}

struct AuthorizationCount {
    value: std::sync::atomic::AtomicUsize,
    action: std::ffi::c_int,
}

unsafe extern "C" fn count_select_preparations(
    context: *mut std::ffi::c_void,
    action: std::ffi::c_int,
    _first: *const std::ffi::c_char,
    _second: *const std::ffi::c_char,
    _database: *const std::ffi::c_char,
    _trigger: *const std::ffi::c_char,
) -> std::ffi::c_int {
    unsafe {
        let count = &*context.cast::<AuthorizationCount>();
        if action == count.action {
            count.value.fetch_add(1, Ordering::Relaxed);
        }
        rusqlite::ffi::SQLITE_OK
    }
}

impl PrepareCounter {
    fn install(db: Handle) -> Self {
        Self::install_action(db, rusqlite::ffi::SQLITE_SELECT)
    }

    fn install_action(db: Handle, action: std::ffi::c_int) -> Self {
        let counter = Self {
            db,
            count: Box::new(AuthorizationCount {
                value: std::sync::atomic::AtomicUsize::new(0),
                action,
            }),
        };
        perry_ffi::with_handle::<SqliteDbHandle, _, _>(db, |db| {
            let conn = db.lock();
            let conn = conn.as_ref().unwrap();
            assert_eq!(
                unsafe {
                    rusqlite::ffi::sqlite3_set_authorizer(
                        conn.handle(),
                        Some(count_select_preparations),
                        (&*counter.count as *const AuthorizationCount)
                            .cast_mut()
                            .cast(),
                    )
                },
                rusqlite::ffi::SQLITE_OK
            );
        })
        .unwrap();
        counter
    }

    fn count(&self) -> usize {
        self.count.value.load(Ordering::Relaxed)
    }
}

impl Drop for PrepareCounter {
    fn drop(&mut self) {
        perry_ffi::with_handle::<SqliteDbHandle, _, _>(self.db, |db| {
            let conn = db.lock();
            let conn = conn.as_ref().unwrap();
            unsafe {
                rusqlite::ffi::sqlite3_set_authorizer(conn.handle(), None, std::ptr::null_mut());
            }
        });
    }
}

#[test]
fn sqlite_preparation_get_all_reuse_validation() {
    perry_ffi::initialize_runtime_fixture();
    let db = make_in_memory_db();
    let counter = PrepareCounter::install(db);
    let sql = alloc_string("SELECT 7 AS value");
    let stmt = unsafe { js_sqlite_prepare(db, sql.as_raw()) };
    assert!(stmt > 0);
    assert_eq!(counter.count(), 1, "public prepare must compile the SQL");
    unsafe {
        for _ in 0..3 {
            let one = JsValue::from_bits(js_sqlite_stmt_get(stmt, std::ptr::null()).to_bits());
            assert_eq!(js_object_get_field(one.as_pointer(), 0).to_number(), 7.0);
            let all = js_sqlite_stmt_all(stmt, std::ptr::null());
            assert_eq!(js_array_length(all), 1);
            assert_eq!(
                js_object_get_field(js_array_get(all, 0).as_pointer(), 0).to_number(),
                7.0
            );
        }
    }
    assert_eq!(
        counter.count(),
        1,
        "resident SQL must reuse validation for get/all"
    );
    drop(counter);
    assert_eq!(js_sqlite_close(db), 1);
    drop_handle(stmt);
}

fn prepare(db: Handle, sql: &str) -> Handle {
    let sql = alloc_string(sql);
    let stmt = unsafe { js_sqlite_prepare(db, sql.as_raw()) };
    assert!(stmt > 0);
    stmt
}

fn exec(db: Handle, sql: &str) {
    let sql = alloc_string(sql);
    assert_eq!(unsafe { js_sqlite_exec(db, sql.as_raw()) }, 1);
}

unsafe fn params(value: i32) -> *mut ArrayHeader {
    unsafe { js_array_push(js_array_alloc(1), JsValue::from_int32(value)) }
}

fn run_statement(stmt: Handle, args: &[f64]) -> Result<(u64, i64, bool), Failure> {
    let scope = TransientRootScope::enter();
    let args: Vec<_> = args.iter().map(|arg| scope.root_nanbox(*arg)).collect();
    statement::run(stmt, &args)
}

fn query(stmt: Handle, args: &[f64], first_only: bool) -> Result<Rows, Failure> {
    let scope = TransientRootScope::enter();
    let args: Vec<_> = args.iter().map(|arg| scope.root_nanbox(*arg)).collect();
    statement::query(stmt, &args, first_only)
}

/// How to build the rows of a result with these columns.
fn flat(names: &[&str]) -> RowShape {
    RowShape::Flat(Record::new(names.iter().copied().enumerate()))
}

fn too_few() -> Failure {
    Failure::Range("Too few parameter values were provided".into())
}

fn sqlite_failure(message: &str, code: i32) -> Failure {
    Failure::Sqlite {
        message: message.into(),
        code,
    }
}

unsafe fn get(stmt: Handle, params: *const ArrayHeader) -> JsValue {
    unsafe { JsValue::from_bits(js_sqlite_stmt_get(stmt, params).to_bits()) }
}

unsafe fn field_number(row: JsValue, index: u32) -> f64 {
    unsafe { js_object_get_field(row.as_pointer(), index).to_number() }
}

#[test]
fn sqlite_preparation_run_dml_reuses_validation_and_preserves_results() {
    perry_ffi::initialize_runtime_fixture();
    let db = make_in_memory_db();
    exec(db, "CREATE TABLE t (id INTEGER PRIMARY KEY, value INTEGER)");
    let counter = PrepareCounter::install_action(db, rusqlite::ffi::SQLITE_INSERT);
    let insert = prepare(db, "INSERT INTO t(value) VALUES (?)");
    unsafe {
        assert_eq!(run_statement(insert, &[]), Err(too_few()));
        for n in 1..=3 {
            let result = js_sqlite_stmt_run(insert, params(n * 10));
            assert!(!result.is_null());
            assert_eq!(js_object_get_field(result, 0).to_number(), 1.0);
            assert_eq!(js_object_get_field(result, 1).to_number(), n as f64);
        }
    }
    assert_eq!(counter.count(), 1);
    drop(counter);
    let select = prepare(db, "SELECT value FROM t ORDER BY id");
    let returning = prepare(db, "INSERT INTO t(value) VALUES (40) RETURNING id");
    unsafe {
        let result = js_sqlite_stmt_run(select, std::ptr::null());
        assert!(!result.is_null());
        assert_eq!(js_object_get_field(result, 0).to_number(), 0.0);
        assert_eq!(js_object_get_field(result, 1).to_number(), 3.0);
        let result = js_sqlite_stmt_run(returning, std::ptr::null());
        assert!(!result.is_null());
        assert_eq!(js_object_get_field(result, 0).to_number(), 1.0);
        assert_eq!(js_object_get_field(result, 1).to_number(), 4.0);
        assert_eq!(
            js_array_length(js_sqlite_stmt_all(select, std::ptr::null())),
            4
        );
    }
    assert_eq!(js_sqlite_close(db), 1);
    for stmt in [insert, select, returning] {
        drop_handle(stmt);
    }
}

#[test]
fn pluck_owns_only_the_first_column() {
    let db = make_in_memory_db();
    let stmt = prepare(db, "SELECT 7, zeroblob(1048576)");
    let blob_bytes = |row: &[SqliteValue]| match row.get(1) {
        Some(SqliteValue::Blob(blob)) => blob.len(),
        None => 0,
        _ => panic!("expected a blob"),
    };
    statement::toggle(stmt, "raw", &[]).unwrap();
    let (_, raw, _) = query(stmt, &[], false).unwrap();
    assert_eq!(blob_bytes(&raw[0]), 1048576);

    statement::toggle(stmt, "pluck", &[]).unwrap();
    for first_only in [true, false] {
        let (shape, rows, _) = query(stmt, &[], first_only).unwrap();
        assert_eq!(shape, RowShape::Pluck);
        assert_eq!(blob_bytes(&rows[0]), 0);
        assert_eq!(rows, [vec![SqliteValue::Integer(7)]]);
    }
    iterate::iterate(stmt, &[]).unwrap();
    let (_, row, _) = iterate::step(stmt, 1).unwrap().unwrap();
    assert_eq!(blob_bytes(&row), 0);
    assert_eq!(row, [SqliteValue::Integer(7)]);
    assert!(iterate::step(stmt, 1).unwrap().is_none());
    assert_eq!(js_sqlite_close(db), 1);
    drop_handle(stmt);
}

#[test]
fn pluck_still_reports_step_errors_in_discarded_columns() {
    let db = make_in_memory_db();
    let stmt = prepare(
        db,
        "SELECT 1, 0 UNION ALL SELECT 2, abs(-9223372036854775808)",
    );
    statement::toggle(stmt, "pluck", &[]).unwrap();
    assert_eq!(
        query(stmt, &[], true).unwrap().1,
        [vec![SqliteValue::Integer(1)]]
    );
    let overflow = sqlite_failure("integer overflow", 1);
    assert_eq!(query(stmt, &[], false).unwrap_err(), overflow);
    assert_eq!(js_sqlite_close(db), 1);
    drop_handle(stmt);
}

#[test]
fn sqlite_preparation_all_aborts_instead_of_returning_rows_read_before_an_error() {
    perry_ffi::initialize_runtime_fixture();
    let db = make_in_memory_db();
    // `abs` over the i64 minimum raises integer overflow on the second step:
    // the first row is produced, then the step fails.
    let stmt = prepare(
        db,
        "SELECT 1 AS a UNION ALL SELECT abs(-9223372036854775808) AS a",
    );
    let failure = query(stmt, &[], false).unwrap_err();
    assert_eq!(failure, sqlite_failure("integer overflow", 1));
    assert_eq!(js_sqlite_close(db), 1);
    drop_handle(stmt);
}

#[test]
fn sqlite_preparation_run_reports_step_errors_of_row_returning_statements() {
    perry_ffi::initialize_runtime_fixture();
    let db = make_in_memory_db();
    exec(db, "CREATE TABLE u (id INTEGER PRIMARY KEY)");
    exec(db, "INSERT INTO u VALUES (1)");
    let duplicate = prepare(db, "INSERT INTO u VALUES (1) RETURNING id");
    let count = prepare(db, "SELECT count(*) AS n FROM u");
    unsafe {
        // The drain must surface the failed step instead of reporting a
        // completed run, and the rejected row must not be stored.
        let unique = sqlite_failure("UNIQUE constraint failed: u.id", 1555);
        assert_eq!(run_statement(duplicate, &[]), Err(unique));
        let row = JsValue::from_bits(js_sqlite_stmt_get(count, std::ptr::null()).to_bits())
            .as_pointer::<ObjectHeader>();
        assert_eq!(js_object_get_field(row, 0).to_number(), 1.0);
    }
    assert_eq!(js_sqlite_close(db), 1);
    for stmt in [duplicate, count] {
        drop_handle(stmt);
    }
}

#[test]
fn sqlite_preparation_handles_keep_flags_and_reset_bindings_after_errors() {
    perry_ffi::initialize_runtime_fixture();
    let db = make_in_memory_db();
    let counter = PrepareCounter::install(db);
    let sql = "SELECT CAST(? AS INTEGER) AS value";
    let record = prepare(db, sql);
    let raw = prepare(db, sql);
    unsafe {
        js_sqlite_stmt_raw(raw);
        statement::toggle(raw, "safeIntegers", &[]).unwrap();
        assert_eq!(field_number(get(record, params(11)), 0), 11.0);
        // A refused call leaves no binding behind: the next one binds its own.
        for first_only in [true, false] {
            assert_eq!(query(record, &[], first_only), Err(too_few()));
        }
        assert_eq!(field_number(get(record, params(23)), 0), 23.0);
        let row = get(raw, params(31)).as_pointer::<ArrayHeader>();
        assert_eq!(js_array_length(row), 1);
        let integer = js_array_get(row, 0);
        let expected_tag = bigint_value(alloc_bigint_from_str("31")).bits() >> 48;
        assert_eq!(integer.bits() >> 48, expected_tag);
        assert_eq!(field_number(get(record, params(41)), 0), 41.0);
    }
    assert_eq!(counter.count(), 1);
    drop(counter);
    assert_eq!(js_sqlite_close(db), 1);
    drop_handle(record);
    drop_handle(raw);
}

#[test]
fn sqlite_preparation_early_get_resets_before_all_and_eviction_recompiles() {
    perry_ffi::initialize_runtime_fixture();
    let db = make_in_memory_db();
    exec(db, "CREATE TABLE t (value INTEGER)");
    exec(db, "INSERT INTO t VALUES (1), (2), (3)");
    perry_ffi::with_handle::<SqliteDbHandle, _, _>(db, |db| {
        let conn = db.lock();
        conn.as_ref()
            .unwrap()
            .set_prepared_statement_cache_capacity(1);
    })
    .unwrap();
    let counter = PrepareCounter::install(db);
    let a = prepare(db, "SELECT value FROM t ORDER BY value");
    unsafe {
        assert_eq!(field_number(get(a, std::ptr::null()), 0), 1.0);
        let all = js_sqlite_stmt_all(a, std::ptr::null());
        assert_eq!(js_array_length(all), 3);
        assert_eq!(field_number(js_array_get(all, 2), 0), 3.0);
    }
    assert_eq!(counter.count(), 1);
    let b = prepare(db, "SELECT 99 AS other");
    unsafe {
        assert_eq!(field_number(get(b, std::ptr::null()), 0), 99.0);
        assert_eq!(field_number(get(a, std::ptr::null()), 0), 1.0);
    }
    assert_eq!(counter.count(), 3, "capacity-one A/B/A must recompile A");
    drop(counter);
    assert_eq!(js_sqlite_close(db), 1);
    assert_eq!(js_sqlite_close(db), 0);
    // Statement handles retain owned SQL, not a borrowed connection/statement.
    assert_eq!(js_sqlite_is_stmt_handle(a), 1);
    drop_handle(a);
    drop_handle(b);
}

#[test]
fn sqlite_preparation_schema_reprepare_refreshes_rows_and_empty_metadata() {
    perry_ffi::initialize_runtime_fixture();
    let db = make_in_memory_db();
    exec(db, "CREATE TABLE t (first INTEGER)");
    exec(db, "INSERT INTO t VALUES (1)");
    let stmt = prepare(db, "SELECT * FROM t");
    unsafe {
        assert_eq!(field_number(get(stmt, std::ptr::null()), 0), 1.0);
    }
    exec(db, "ALTER TABLE t ADD COLUMN second INTEGER DEFAULT 2");
    unsafe {
        let row = get(stmt, std::ptr::null());
        assert_eq!(field_number(row, 1), 2.0);
        let columns = js_sqlite_stmt_columns(stmt);
        assert_eq!(js_array_length(columns), 2);
        let name = js_object_get_field(js_array_get(columns, 1).as_pointer(), 0);
        assert_eq!(
            read_string(JsString::from_raw(name.as_string_ptr())),
            Some("second")
        );
        js_sqlite_stmt_raw(stmt);
        let all = js_sqlite_stmt_all(stmt, std::ptr::null());
        assert_eq!(js_array_length(js_array_get(all, 0).as_pointer()), 2);
    }
    exec(db, "DELETE FROM t");
    exec(db, "ALTER TABLE t ADD COLUMN third TEXT");
    // Assert the very first empty completion, before another call can refresh it.
    statement::toggle(stmt, "raw", &[bits(JsValue::FALSE)]).unwrap();
    let (shape, rows, _) = query(stmt, &[], false).unwrap();
    assert_eq!(shape, flat(&["first", "second", "third"]));
    assert!(rows.is_empty());
    unsafe {
        assert!(get(stmt, std::ptr::null()).is_undefined());
        assert_eq!(
            js_array_length(js_sqlite_stmt_all(stmt, std::ptr::null())),
            0
        );
    }
    assert_eq!(js_sqlite_close(db), 1);
    drop_handle(stmt);
}

#[test]
fn sqlite_preparation_b1_rejects_unicode_boundaries_cold_and_warm() {
    perry_ffi::initialize_runtime_fixture();
    let db = make_in_memory_db();
    exec(db, "CREATE TABLE t (n INTEGER)");
    exec(db, "INSERT INTO t VALUES (17)");
    let mut accepted = Vec::new();
    for boundary in ['\u{00a0}', '\u{2003}', '\u{2028}'] {
        for sql in [
            format!("{boundary}SELECT n FROM t"),
            format!("SELECT n FROM t{boundary}"),
        ] {
            // SQLite's original lexer, not Rust's whitespace classification, is the oracle.
            perry_ffi::with_handle::<SqliteDbHandle, _, _>(db, |db| {
                assert!(db.lock().as_ref().unwrap().prepare(&sql).is_err());
            })
            .unwrap();
            for warm in [false, true] {
                perry_ffi::with_handle::<SqliteDbHandle, _, _>(db, |db| {
                    db.lock().as_ref().unwrap().flush_prepared_statement_cache();
                })
                .unwrap();
                if warm {
                    let stmt = prepare(db, "SELECT n FROM t");
                    unsafe {
                        assert_eq!(field_number(get(stmt, std::ptr::null()), 0), 17.0);
                    }
                    drop_handle(stmt);
                }
                if let Ok(stmt) = prepare_handle(db, Some(sql.clone())) {
                    accepted.push((sql.clone(), warm));
                    drop_handle(stmt);
                }
                let check = prepare(db, "SELECT n FROM t");
                unsafe {
                    let rows = js_sqlite_stmt_all(check, std::ptr::null());
                    assert_eq!(js_array_length(rows), 1);
                    assert_eq!(field_number(js_array_get(rows, 0), 0), 17.0);
                }
                drop_handle(check);
            }
        }
    }
    assert_eq!(js_sqlite_close(db), 1);
    assert!(
        accepted.is_empty(),
        "originally invalid SQL accepted: {accepted:?}"
    );
}

#[test]
fn sqlite_preparation_b1_preserves_unicode_aliases_comments_and_ascii_whitespace() {
    perry_ffi::initialize_runtime_fixture();
    let db = make_in_memory_db();
    let mut cases = vec![
        " \t\r\nSELECT 23 AS alias \t\r\n".to_owned(),
        "/* before */ SELECT 23 AS alias /* after */".to_owned(),
    ];
    for boundary in ['\u{00a0}', '\u{2003}', '\u{2028}'] {
        cases.push(format!("SELECT 23 AS alias{boundary}"));
        cases.push(format!("SELECT 23 AS alias -- trailing{boundary}"));
    }
    let mut mismatches = Vec::new();
    for sql in cases {
        let expected_names = perry_ffi::with_handle::<SqliteDbHandle, _, _>(db, |db| {
            let conn = db.lock();
            let conn = conn.as_ref().unwrap();
            let mut stmt = conn
                .prepare(&sql)
                .expect("positive control accepted by SQLite");
            let mut rows = stmt.query([]).unwrap();
            let row = rows.next().unwrap().unwrap();
            assert_eq!(row.get::<_, i64>(0).unwrap(), 23);
            let names = row
                .as_ref()
                .column_names()
                .map(str::to_owned)
                .collect::<Vec<_>>();
            assert!(rows.next().unwrap().is_none());
            names
        })
        .unwrap();
        let stmt = prepare(db, &sql);
        for first_only in [true, false] {
            // This is the actual owned producer used by public get/all, not fresh columns().
            let (shape, rows, _) = query(stmt, &[], first_only).unwrap();
            assert_eq!(rows, vec![vec![SqliteValue::Integer(23)]]);
            let expected: Vec<&str> = expected_names.iter().map(String::as_str).collect();
            if shape != flat(&expected) {
                mismatches.push((sql.clone(), first_only, shape, expected_names.clone()));
            }
        }
        drop_handle(stmt);
    }
    assert_eq!(js_sqlite_close(db), 1);
    assert!(
        mismatches.is_empty(),
        "cached SQL changed column names: {mismatches:?}"
    );
}

/// `typeof` and `quote` of the value each parameter binds.
fn bound(value: JsValue) -> (String, String) {
    let conn = Connection::open_in_memory().unwrap();
    conn.query_row(
        "SELECT typeof(v), quote(v) FROM (SELECT ? AS v)",
        [parameter_value(value).unwrap()],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
    .unwrap()
}

#[test]
fn a_string_binds_text_however_the_runtime_stores_it() {
    perry_ffi::initialize_runtime_fixture();
    // Up to five bytes after the tag 0x7FF9 and a length byte, low byte first.
    let inline = |text: &str| {
        let bytes = text.bytes().rev().fold(0, |all, b| all << 8 | u64::from(b));
        let value = JsValue::from_bits(0x7FF9 << 48 | (text.len() as u64) << 40 | bytes);
        assert!(value.is_short_string());
        assert_eq!(value.to_owned_string().as_deref(), Some(text));
        value
    };
    for text in ["", "x", "yes", "abcde", "\u{53f0}"] {
        let expected = ("text".to_string(), format!("'{text}'"));
        assert_eq!(bound(inline(text)), expected, "inline {text:?}");
        let heap = JsValue::from_string_ptr(alloc_string(text).as_raw());
        assert!(heap.is_string());
        assert_eq!(bound(heap), expected, "heap {text:?}");
    }
}

#[test]
fn bigints_and_buffers_bind_their_value() {
    perry_ffi::initialize_runtime_fixture();
    for n in [
        "0",
        "5",
        "-1",
        "9223372036854775807",
        "-9223372036854775808",
    ] {
        let value = bigint_value(alloc_bigint_from_str(n));
        assert_eq!(
            parameter_value(value),
            Ok(SqliteValue::Integer(n.parse().unwrap()))
        );
    }
    let bytes = perry_ffi::bytes::from_slice(perry_ffi::bytes::Brand::Buffer, b"ab");
    assert_eq!(
        parameter_value(bytes),
        Ok(SqliteValue::Blob(b"ab".to_vec()))
    );
    assert_eq!(limbs_to_i64(&[1 << 63, 0]), None);
    assert_eq!(limbs_to_i64(&[u64::MAX, 0]), None);
    assert_eq!(limbs_to_i64(&[0, u64::MAX]), None);
}

#[test]
fn a_number_binds_real_even_when_it_is_whole() {
    perry_ffi::initialize_runtime_fixture();
    for value in [JsValue::from_int32(5), JsValue::from_number(5.0)] {
        assert_eq!(bound(value), ("real".to_string(), "5.0".to_string()));
    }
}

#[test]
fn a_blob_reads_as_its_bytes() {
    perry_ffi::initialize_runtime_fixture();
    for blob in [&[1, 2, 255][..], &[]] {
        let value = sqlite_value_to_jsvalue_with(&SqliteValue::Blob(blob.to_vec()), false);
        assert_eq!(parameter_value(value), Ok(SqliteValue::Blob(blob.to_vec())));
    }
}

/// SQLite applies `foreign_keys` when it compiles the pragma.
#[test]
fn a_refused_second_statement_is_not_compiled() {
    let db = make_in_memory_db();
    exec(db, "PRAGMA foreign_keys = ON");
    let second = "user_version; PRAGMA foreign_keys = OFF";
    let more = Failure::from(rusqlite::Error::MultipleStatement);
    let undefined = bits(JsValue::UNDEFINED);
    let pragma = database::pragma_rows(db, js_string(second), undefined);
    assert_eq!(pragma.unwrap_err(), more);
    for sql in [
        format!("PRAGMA {second}"),
        format!("SELECT ';' /* ; */; -- ;\n;/* ; */ PRAGMA {second}"),
        "SELECT ';--'; PRAGMA foreign_keys = OFF".into(),
        "SELECT 1 AS \";--\"; PRAGMA foreign_keys = OFF".into(),
        "SELECT 1 AS `;/*`; PRAGMA foreign_keys = OFF".into(),
        "SELECT 1 AS [;--]; PRAGMA foreign_keys = OFF".into(),
        "PRAGMA user_version /* ; -- */; PRAGMA foreign_keys = OFF".into(),
    ] {
        assert_eq!(prepare_handle(db, Some(sql)).unwrap_err(), more);
    }
    assert!(prepare_handle(db, Some("SELECT ';'; -- ;\n /* ; */ ;".into())).is_ok());
    let on = with_connection(db, |conn| {
        Ok(conn.query_row("PRAGMA foreign_keys", [], |row| row.get::<_, i64>(0))?)
    });
    assert_eq!(on, Ok(1));
}

#[test]
fn a_value_without_a_sqlite_type_is_an_error() {
    perry_ffi::initialize_runtime_fixture();
    let array = JsValue::from_object_ptr(unsafe { js_array_alloc(0) });
    let buffer = perry_ffi::bytes::from_slice(perry_ffi::bytes::Brand::ArrayBuffer, b"ab");
    for value in [
        array,
        perry_ffi::alloc_object(),
        buffer,
        JsValue::TRUE,
        JsValue::FALSE,
    ] {
        assert_eq!(parameter_value(value), Err(Failure::Type(NO_SQLITE_TYPE)));
    }
}

#[test]
fn a_failed_call_names_its_error() {
    let db = make_in_memory_db();
    let syntax = sqlite_failure("near \"selec\": syntax error", 1);
    assert_eq!(prepare_handle(db, Some("selec".into())), Err(syntax));
    for sql in ["", "-- nothing"] {
        let empty = Failure::Range("The supplied SQL string contains no statements".into());
        assert_eq!(prepare_handle(db, Some(sql.into())), Err(empty));
    }
    let two = prepare(db, "SELECT ?, ?");
    assert_eq!(query(two, &[1.0], true), Err(too_few()));
    let many = Failure::Range("Too many parameter values were provided".into());
    assert_eq!(query(two, &[1.0, 1.0, 1.0], true), Err(many));
    assert_eq!(js_sqlite_close(db), 1);
    let closed = Failure::Type(DATABASE_NOT_OPEN);
    assert_eq!(query(two, &[], true), Err(closed));
    drop_handle(two);
}

/// An options object with one property.
fn option(key: &'static [u8], value: JsValue) -> f64 {
    let object = bits(perry_ffi::alloc_object());
    unsafe { perry_ffi::runtime_set(object, key, bits(value)) };
    object
}

fn temporary_file(name: &str) -> std::path::PathBuf {
    let name = format!("perry-better-{}-{name}", std::process::id());
    let path = std::env::temp_dir().join(name);
    let _ = std::fs::remove_file(&path);
    path
}

#[test]
fn a_readonly_database_is_never_written() {
    perry_ffi::initialize_runtime_fixture();
    let path = temporary_file("readonly.db");
    let file = path.to_str().unwrap();
    let writable = open(file, bits(JsValue::UNDEFINED));
    exec(writable, "CREATE TABLE t (a)");
    assert_eq!(js_sqlite_close(writable), 1);
    let before = std::fs::read(&path).unwrap();

    let db = open(file, option(b"readonly", JsValue::from_bool(true)));
    let refused = sqlite_failure("attempt to write a readonly database", 8);
    for sql in ["INSERT INTO t VALUES (1)", "DROP TABLE t"] {
        assert_eq!(database::exec(db, sql).as_ref(), Err(&refused));
    }
    let insert = prepare(db, "INSERT INTO t VALUES (1)");
    assert_eq!(run_statement(insert, &[]).as_ref(), Err(&refused));
    let write = database::pragma_rows(db, js_string("user_version = 3"), bits(JsValue::NULL));
    assert_eq!(write, Err(refused));
    assert_eq!(js_sqlite_close(db), 1);
    assert_eq!(std::fs::read(&path).unwrap(), before);
    std::fs::remove_file(&path).unwrap();
}

#[test]
fn a_failed_open_creates_no_file_and_names_its_error() {
    perry_ffi::initialize_runtime_fixture();
    let path = temporary_file("missing.db");
    for key in [&b"readonly"[..], b"fileMustExist"] {
        let options = option(key, JsValue::from_bool(true));
        let opened = database::open(js_string(path.to_str().unwrap()), options);
        let failure = sqlite_failure("unable to open database file", 14);
        assert_eq!(opened, Err(failure));
        assert!(!path.exists());
    }
}

/// A closed database keeps its properties, and its id is not given to another
/// database while a statement could still write through it.
#[test]
fn a_closed_database_is_not_replaced_under_its_statement() {
    let db = make_in_memory_db();
    let statement = prepare(db, "SELECT 1");
    assert_eq!(js_sqlite_close(db), 1);
    assert_eq!(js_sqlite_close(db), 0);
    let closed = Failure::Type(DATABASE_NOT_OPEN);
    assert_eq!(run_statement(statement, &[]), Err(closed));
    let identity = perry_ffi::handle_registration(db).unwrap();
    assert!(perry_ffi::release_reclaimed_payload(identity).is_some());
    perry_ffi::drain_quarantined_handles();
    let others: Vec<_> = (0..64).map(|_| make_in_memory_db()).collect();
    assert!(!others.contains(&db));
    drop_handle(statement);
}

/// How many iterations hold the database, and whether one holds the statement.
fn held(db: Handle, stmt: Handle) -> (u32, bool) {
    let iterators = perry_ffi::with_handle::<SqliteDbHandle, _, _>(db, |db| {
        db.iterators.load(Ordering::Relaxed)
    });
    let locked =
        perry_ffi::with_handle::<SqliteStmtHandle, _, _>(stmt, SqliteStmtHandle::is_locked);
    (iterators.unwrap(), locked.unwrap())
}

#[test]
fn an_iteration_holds_its_locks_until_it_ends() {
    let db = make_in_memory_db();
    let stmt = prepare(db, "SELECT 1 AS a UNION ALL SELECT 2");
    let busy = || Failure::Type(statement::DATABASE_BUSY);
    for steps in 0..=3 {
        let first = iterate::iterate(stmt, &[]).unwrap();
        assert!(js(first).is_reference());
        assert_eq!(held(db, stmt), (1, true));
        assert_eq!(database::exec(db, "CREATE TABLE t (a)"), Err(busy()));
        let iteration = steps + 1;
        for step in 1..=steps {
            let row = iterate::step(stmt, iteration).unwrap();
            assert_eq!(
                row.map(|(_, row, _)| row),
                match step {
                    3 => None,
                    n => Some(vec![SqliteValue::Integer(i64::from(n))]),
                }
            );
        }
        iterate::end(stmt, iteration).unwrap();
        assert_eq!(held(db, stmt), (0, false));
        // An iterator that is done leaves the locks of a later one alone.
        iterate::end(stmt, iteration).unwrap();
        assert_eq!(held(db, stmt), (0, false));
    }
    iterate::iterate(stmt, &[]).unwrap();
    iterate::end(stmt, 1).unwrap();
    assert!(iterate::step(stmt, 1).unwrap().is_none());
    assert_eq!(held(db, stmt), (1, true));
    iterate::end(stmt, 5).unwrap();
    assert_eq!(js_sqlite_close(db), 1);
    drop_handle(stmt);
}

#[test]
fn an_iteration_that_fails_releases_its_locks() {
    let db = make_in_memory_db();
    let sql = "SELECT 1 AS a UNION ALL SELECT abs(-9223372036854775808)";
    let stmt = prepare(db, sql);
    iterate::iterate(stmt, &[]).unwrap();
    assert!(iterate::step(stmt, 1).unwrap().is_some());
    let overflow = sqlite_failure("integer overflow", 1);
    assert_eq!(iterate::step(stmt, 1).unwrap_err(), overflow);
    assert_eq!(held(db, stmt), (0, false));
    let bound = prepare(db, "SELECT ?");
    assert_eq!(iterate::iterate(bound, &[]), Err(too_few()));
    assert_eq!(held(db, bound), (0, false));
    for stmt in [stmt, bound] {
        drop_handle(stmt);
    }
}
