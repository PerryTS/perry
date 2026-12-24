//! `db.transaction(fn)`: a port of better-sqlite3's `lib/methods/transaction.js`.

use perry_ffi::{
    call_value, js_array_get, js_array_length, js_function_info, ArrayHeader, Handle, JsThis,
    JsValue, RawClosureHeader, TransientRootScope, TransientRootedNanbox,
};

use crate::error::Failure;
use crate::statement::check_database;
use crate::{bits, database, define, handle_id, js, js_value_typeof_tag, method, with_connection};
use crate::{Property, SqliteDbHandle, TYPEOF_FUNCTION};

const KINDS: [(&str, &str); 4] = [
    ("default", "BEGIN"),
    ("deferred", "BEGIN DEFERRED"),
    ("immediate", "BEGIN IMMEDIATE"),
    ("exclusive", "BEGIN EXCLUSIVE"),
];
const SAVEPOINT: &str = "SAVEPOINT `\t_bs3.\t`";
const RELEASE: &str = "RELEASE `\t_bs3.\t`";
const ROLLBACK_TO: &str = "ROLLBACK TO `\t_bs3.\t`";

/// The function that runs `function` in a transaction. Each of its versions
/// has the others as properties.
pub(crate) fn transaction(db_handle: Handle, function: f64) -> Result<f64, Failure> {
    if unsafe { js_value_typeof_tag(function) } != TYPEOF_FUNCTION {
        let message = "Expected first argument to be a function";
        return Err(Failure::Type(message));
    }
    // The first call prepares the statements that every later one shares.
    let prepared = perry_ffi::with_handle::<SqliteDbHandle, _, _>(db_handle, |db| {
        db.transactions.load(std::sync::atomic::Ordering::Relaxed)
    });
    if prepared != Some(true) {
        check_database(db_handle, false)?;
        perry_ffi::with_handle::<SqliteDbHandle, _, _>(db_handle, |db| {
            db.transactions
                .store(true, std::sync::atomic::Ordering::Relaxed)
        });
    }
    let scope = TransientRootScope::enter();
    let function = scope.root_nanbox(function);
    let database = scope.root_nanbox(bits(JsValue::from_handle(db_handle as u64)));
    let info = js_function_info!(run, 1; with_rest(0), with_length(0));
    let versions = [0, 1, 2, 3].map(|kind| {
        let kind = scope.root_nanbox(f64::from(kind));
        method(
            &scope,
            "sqliteTransaction",
            info,
            &[database, function, kind],
        )
    });
    for version in &versions {
        for ((name, _), other) in KINDS.iter().zip(&versions) {
            define(version, Property::Name(name), other, false);
        }
        define(version, Property::Name("database"), &database, true);
    }
    Ok(versions[0].get())
}

fn in_transaction(db_handle: Handle) -> bool {
    with_connection(db_handle, |conn| Ok(!conn.is_autocommit())).unwrap_or(false)
}

/// Run one of the statements above as `stmt.run()` does.
fn control(db_handle: Handle, sql: &str) -> Result<(), Failure> {
    check_database(db_handle, true)?;
    database::log(db_handle, sql)?;
    with_connection(db_handle, |conn| {
        conn.prepare_cached(sql)?.execute([])?;
        Ok(())
    })
}

unsafe extern "C" fn run(closure: *const RawClosureHeader, this: JsThis, rest: f64) -> f64 {
    let scope = TransientRootScope::enter();
    let capture = |slot| unsafe { perry_ffi::closure_capture_f64(closure, slot) };
    let db_handle = handle_id(capture(0));
    let function = scope.root_nanbox(capture(1));
    let (_, begin) = KINDS[capture(2) as usize];
    let this = scope.root_nanbox(this.as_f64());
    let rest = scope.root_nanbox(rest);
    match run_in(&scope, db_handle, begin, &function, &this, &rest) {
        Ok(result) => result.get(),
        Err(failure) => failure.throw(),
    }
}

fn run_in(
    scope: &TransientRootScope,
    db_handle: Handle,
    begin: &str,
    function: &TransientRootedNanbox,
    this: &TransientRootedNanbox,
    rest: &TransientRootedNanbox,
) -> Result<TransientRootedNanbox, Failure> {
    let nested = in_transaction(db_handle);
    let (before, after, undo) = if nested {
        (SAVEPOINT, RELEASE, ROLLBACK_TO)
    } else {
        (begin, "COMMIT", "ROLLBACK")
    };
    control(db_handle, before)?;
    let rest = js(rest.get()).as_pointer::<ArrayHeader>();
    let args: Vec<f64> = (0..unsafe { js_array_length(rest) })
        .map(|index| bits(unsafe { js_array_get(rest, index) }))
        .collect();
    let outcome = perry_ffi::catch_throw(|| {
        let result = unsafe { call_value(function.get(), JsThis::from_f64(this.get()), &args) };
        let result = scope.root_nanbox(result);
        if js(result.get()).is_reference() {
            let then = unsafe { perry_ffi::runtime_get(result.get(), b"then") };
            if unsafe { js_value_typeof_tag(then) } == TYPEOF_FUNCTION {
                let message = "Transaction function cannot return a promise";
                return Err(Failure::Type(message));
            }
        }
        control(db_handle, after)?;
        Ok(result)
    });
    let failure = match outcome {
        Ok(Ok(result)) => return Ok(result),
        Ok(Err(failure)) => failure,
        Err(thrown) => Failure::Js(thrown),
    };
    // The logger can run JS below, and with it a collection.
    let thrown = match failure {
        Failure::Js(value) => Some(scope.root_nanbox(value)),
        _ => None,
    };
    if in_transaction(db_handle) {
        control(db_handle, undo)?;
        if nested {
            control(db_handle, after)?;
        }
    }
    Err(thrown.map_or(failure, |value| Failure::Js(value.get())))
}
