//! `db.function()` and `db.aggregate()`: SQL functions that call JS.
//!
//! SQLite calls them in the middle of a step. No lock is held there, and a JS
//! throw does not leave the callback: the database keeps the thrown value, and
//! the call that runs the SQL throws it.

use std::ffi::{CStr, c_int, c_void};
use std::num::NonZeroUsize;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use perry_ffi::{ErrorKind, Handle, JsThis, JsValue, TransientRootScope, call_value};
use rusqlite::ffi::{self, sqlite3_context, sqlite3_value};
use rusqlite::types::Value as SqliteValue;

use crate::bind::parameter_value;
use crate::database::{NOT_OPTIONS, Options, nullish, scan_roots, while_busy};
use crate::error::Failure;
use crate::rows::sqlite_value_to_jsvalue_with;
use crate::settings::c_string;
use crate::statement::check_idle;
use crate::{NOT_A_STRING, TYPEOF_FUNCTION, TYPEOF_OBJECT, bits, js, js_value_typeof_tag, shared};

/// The JS values that the functions of a database keep. The scanner of the
/// databases visits them: never allocate a JS value while they are locked.
#[derive(Default)]
pub(crate) struct Roots(Mutex<Values>);

#[derive(Default)]
struct Values {
    /// `None` is free.
    kept: Vec<Option<f64>>,
    /// What a callback threw.
    thrown: Option<f64>,
}

/// The position of a kept value, counted from 1.
type Position = NonZeroUsize;

impl Roots {
    fn values(&self) -> MutexGuard<'_, Values> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn visit(&self, visit: impl FnMut(&mut f64)) {
        let mut values = self.values();
        let Values { kept, thrown } = &mut *values;
        kept.iter_mut().flatten().chain(thrown).for_each(visit);
    }

    /// What a callback threw since the last call of this method.
    pub(crate) fn take_thrown(&self) -> Option<f64> {
        self.values().thrown.take()
    }

    /// From here on an aggregate that SQLite ends calls no JS, as after a throw.
    pub(crate) fn end(&self) {
        self.values().thrown = Some(bits(JsValue::UNDEFINED));
    }

    fn keep(&self, value: f64) -> Position {
        let kept = &mut self.values().kept;
        let free = kept.iter().position(Option::is_none);
        let index = free.unwrap_or(kept.len());
        if index == kept.len() {
            kept.push(None);
        }
        kept[index] = Some(value);
        Position::MIN.saturating_add(index)
    }

    fn get(&self, position: Position) -> f64 {
        let value = self.values().kept[position.get() - 1];
        value.unwrap_or_else(|| bits(JsValue::UNDEFINED))
    }

    fn set(&self, position: Position, value: Option<f64>) {
        self.values().kept[position.get() - 1] = value;
    }
}

/// A value that is kept as long as this is.
struct Kept {
    roots: Arc<Roots>,
    position: Position,
}

impl Kept {
    fn new(roots: &Arc<Roots>, value: f64) -> Self {
        let position = roots.keep(value);
        let roots = roots.clone();
        Self { roots, position }
    }

    fn get(&self) -> f64 {
        self.roots.get(self.position)
    }
}

impl Drop for Kept {
    fn drop(&mut self) {
        self.roots.set(self.position, None);
    }
}

/// The data of one SQL function. SQLite owns it, and frees it when the function
/// is replaced or the database closes.
struct Function {
    name: String,
    db_handle: Handle,
    safe_integers: bool,
    roots: Arc<Roots>,
    /// `step`, for an aggregate.
    function: Kept,
    /// For an aggregate: a function that returns the first value, or that value.
    start: Option<Kept>,
    inverse: Option<Kept>,
    result: Option<Kept>,
}

/// One use of an aggregate, in memory that SQLite allocates as zeros.
#[repr(C)]
struct Accumulator {
    started: bool,
    /// SQLite read a value before the end: the end returns none.
    window: bool,
    /// `None` after the end or an error.
    value: Option<Position>,
}

impl Function {
    /// The function of a callback.
    ///
    /// # Safety
    /// `context` belongs to a function that `create` made. The result is valid
    /// for the callback: the busy database refuses to replace a function.
    unsafe fn of<'a>(context: *mut sqlite3_context) -> &'a Self {
        unsafe { &*ffi::sqlite3_user_data(context).cast::<Self>() }
    }

    /// `function(first, ...rest)`, or what it throws. The value is not rooted.
    fn call(
        &self,
        function: &Kept,
        first: Option<Position>,
        rest: &[SqliteValue],
    ) -> Result<f64, f64> {
        call_trapped(self.db_handle, function, |scope| {
            let convert = |value| bits(sqlite_value_to_jsvalue_with(value, self.safe_integers));
            let rest: Vec<_> = rest
                .iter()
                .map(|value| scope.root_nanbox(convert(value)))
                .collect();
            let first = first.map(|first| self.roots.get(first));
            let rest = rest.iter().map(|value| value.get());
            first.into_iter().chain(rest).collect()
        })
    }

    /// End the statement: the call that runs it throws `error`.
    unsafe fn fail(&self, context: *mut sqlite3_context, error: f64) {
        self.roots.values().thrown = Some(error);
        unsafe { ffi::sqlite3_result_error(context, c"".as_ptr(), 0) };
    }

    /// Give SQLite the value of the function.
    unsafe fn set_result(&self, context: *mut sqlite3_context, value: f64) {
        let value = match parameter_value(js(value)) {
            Ok(value) => value,
            Err(failure) => {
                let (problem, kind) = match failure {
                    Failure::Range(_) => ("a bigint that was too big", ErrorKind::RangeError),
                    _ => ("an invalid value", ErrorKind::TypeError),
                };
                let name = &self.name;
                let message = format!("User-defined function {name}() returned {problem}");
                let error = perry_ffi::error_value_with_code(&message, "", kind);
                return unsafe { self.fail(context, bits(error)) };
            }
        };
        let copy = ffi::SQLITE_TRANSIENT();
        // SAFETY: SQLite copies the bytes before the call returns.
        unsafe {
            match value {
                SqliteValue::Null => ffi::sqlite3_result_null(context),
                SqliteValue::Integer(value) => ffi::sqlite3_result_int64(context, value),
                SqliteValue::Real(value) => ffi::sqlite3_result_double(context, value),
                SqliteValue::Text(text) => {
                    let encoding = ffi::SQLITE_UTF8 as u8;
                    let length = text.len() as u64;
                    ffi::sqlite3_result_text64(
                        context,
                        text.as_ptr().cast(),
                        length,
                        copy,
                        encoding,
                    )
                }
                SqliteValue::Blob(bytes) => {
                    let length = bytes.len() as u64;
                    ffi::sqlite3_result_blob64(context, bytes.as_ptr().cast(), length, copy)
                }
            }
        }
    }

    /// The accumulator of a callback and its value, unless an error ended it.
    /// The first use sets the value of `start`.
    ///
    /// SQLite owns the memory of the accumulator, so its lifetime is not that of
    /// `self`: `'a` ends with the callback that got `context`.
    unsafe fn accumulator<'a>(
        &self,
        context: *mut sqlite3_context,
    ) -> Option<(&'a mut Accumulator, Position)> {
        let size = size_of::<Accumulator>() as c_int;
        let accumulator = unsafe {
            let memory = ffi::sqlite3_aggregate_context(context, size);
            memory.cast::<Accumulator>().as_mut()
        }?;
        // SQLite ends every aggregate of a statement that failed.
        if self.roots.values().thrown.is_some() {
            self.end(accumulator);
            return None;
        }
        if !std::mem::replace(&mut accumulator.started, true) {
            let start = self.start.as_ref()?;
            let value = if is_function(start.get()) {
                self.call(start, None, &[])
            } else {
                Ok(start.get())
            };
            match value {
                Ok(value) => accumulator.value = Some(self.roots.keep(value)),
                Err(error) => unsafe { self.fail(context, error) },
            }
        }
        accumulator.value.map(|value| (accumulator, value))
    }

    fn end(&self, accumulator: &mut Accumulator) {
        if let Some(position) = accumulator.value.take() {
            self.roots.set(position, None);
        }
    }

    /// `step` or `inverse`.
    unsafe fn step(
        &self,
        context: *mut sqlite3_context,
        function: &Kept,
        count: c_int,
        values: *mut *mut sqlite3_value,
    ) {
        let Some((accumulator, position)) = (unsafe { self.accumulator(context) }) else {
            return;
        };
        let values = unsafe { arguments(count, values) };
        match self.call(function, Some(position), &values) {
            Ok(value) if js(value).is_undefined() => {}
            Ok(value) => self.roots.set(position, Some(value)),
            Err(error) => {
                self.end(accumulator);
                unsafe { self.fail(context, error) };
            }
        }
    }

    /// The value of an aggregate: of a window, or the last one.
    unsafe fn value(&self, context: *mut sqlite3_context, last: bool) {
        let Some((accumulator, position)) = (unsafe { self.accumulator(context) }) else {
            return;
        };
        if last && accumulator.window {
            return self.end(accumulator);
        }
        accumulator.window |= !last;
        let value = match &self.result {
            Some(result) => self.call(result, Some(position), &[]),
            None => Ok(self.roots.get(position)),
        };
        match value {
            Ok(value) => unsafe { self.set_result(context, value) },
            Err(error) => unsafe { self.fail(context, error) },
        }
        if last || self.roots.values().thrown.is_some() {
            self.end(accumulator);
        }
    }
}

/// `function(...arguments())`, or what either throws. A text that is too long
/// for a JS string makes `arguments` throw, which must not pass SQLite either.
fn call_trapped(
    db_handle: Handle,
    function: &Kept,
    arguments: impl FnOnce(&TransientRootScope) -> Vec<f64>,
) -> Result<f64, f64> {
    let scope = TransientRootScope::enter();
    while_busy(db_handle, || {
        let arguments = arguments(&scope);
        unsafe { call_value(function.get(), JsThis::UNDEFINED, &arguments) }
    })
}

/// The arguments of a SQL function, copied.
unsafe fn arguments(count: c_int, values: *mut *mut sqlite3_value) -> Vec<SqliteValue> {
    let bytes = |value, start: *const u8| {
        let length = unsafe { ffi::sqlite3_value_bytes(value) } as usize;
        if start.is_null() || length == 0 {
            return Vec::new();
        }
        unsafe { std::slice::from_raw_parts(start, length) }.to_vec()
    };
    (0..count as usize)
        .map(|index| unsafe {
            let value = *values.add(index);
            match ffi::sqlite3_value_type(value) {
                ffi::SQLITE_INTEGER => SqliteValue::Integer(ffi::sqlite3_value_int64(value)),
                ffi::SQLITE_FLOAT => SqliteValue::Real(ffi::sqlite3_value_double(value)),
                ffi::SQLITE_TEXT => {
                    let text = bytes(value, ffi::sqlite3_value_text(value));
                    SqliteValue::Text(String::from_utf8_lossy(&text).into_owned())
                }
                ffi::SQLITE_BLOB => {
                    SqliteValue::Blob(bytes(value, ffi::sqlite3_value_blob(value).cast()))
                }
                _ => SqliteValue::Null,
            }
        })
        .collect()
}

type Step = unsafe extern "C" fn(*mut sqlite3_context, c_int, *mut *mut sqlite3_value);
type Value = unsafe extern "C" fn(*mut sqlite3_context);

unsafe extern "C" fn x_function(
    context: *mut sqlite3_context,
    count: c_int,
    values: *mut *mut sqlite3_value,
) {
    unsafe {
        let function = Function::of(context);
        match function.call(&function.function, None, &arguments(count, values)) {
            Ok(value) => function.set_result(context, value),
            Err(error) => function.fail(context, error),
        }
    }
}

unsafe extern "C" fn x_step(
    context: *mut sqlite3_context,
    count: c_int,
    values: *mut *mut sqlite3_value,
) {
    unsafe {
        let function = Function::of(context);
        function.step(context, &function.function, count, values);
    }
}

unsafe extern "C" fn x_inverse(
    context: *mut sqlite3_context,
    count: c_int,
    values: *mut *mut sqlite3_value,
) {
    unsafe {
        let function = Function::of(context);
        if let Some(inverse) = &function.inverse {
            function.step(context, inverse, count, values);
        }
    }
}

unsafe extern "C" fn x_value(context: *mut sqlite3_context) {
    unsafe { Function::of(context).value(context, false) }
}

unsafe extern "C" fn x_final(context: *mut sqlite3_context) {
    unsafe { Function::of(context).value(context, true) }
}

unsafe extern "C" fn x_destroy(function: *mut c_void) {
    drop(unsafe { Box::from_raw(function.cast::<Function>()) });
}

fn is_function(value: f64) -> bool {
    unsafe { js_value_typeof_tag(value) == TYPEOF_FUNCTION }
}

/// `function.length`, when it is a number of SQL parameters.
fn length(function: f64) -> Result<f64, Failure> {
    let length = js(unsafe { perry_ffi::runtime_get(function, b"length") });
    if length.is_number() {
        let length = length.to_number();
        if length >= 0.0 && length.is_finite() && length.fract() == 0.0 {
            return Ok(length);
        }
    }
    let message = "Expected function.length to be a positive integer";
    Err(Failure::Type(message))
}

fn parameter_count(count: f64) -> Result<c_int, Failure> {
    if count > 100.0 {
        let message = "User-defined functions cannot have more than 100 arguments";
        return Err(Failure::Range(message.into()));
    }
    Ok(count as c_int)
}

/// The options that both methods take.
struct Flags {
    safe_integers: Option<bool>,
    encoding: c_int,
    varargs: bool,
}

impl Flags {
    fn read(options: &Options) -> Result<Self, Failure> {
        let message = r#"Expected the "safeIntegers" option to be a boolean"#;
        let safe_integers = options.has("safeIntegers");
        let safe_integers = safe_integers.then(|| options.flag("safeIntegers", message));
        let safe_integers = safe_integers.transpose()?;
        let mut encoding = ffi::SQLITE_UTF8;
        let message = r#"Expected the "deterministic" option to be a boolean"#;
        if options.flag("deterministic", message)? {
            encoding |= ffi::SQLITE_DETERMINISTIC;
        }
        let message = r#"Expected the "directOnly" option to be a boolean"#;
        if options.flag("directOnly", message)? {
            encoding |= ffi::SQLITE_DIRECTONLY;
        }
        let message = r#"Expected the "varargs" option to be a boolean"#;
        let varargs = options.flag("varargs", message)?;
        Ok(Self {
            safe_integers,
            encoding,
            varargs,
        })
    }
}

fn check_name(name: f64) -> Result<(), Failure> {
    if js(name)
        .to_owned_string()
        .is_some_and(|name| name.is_empty())
    {
        let message = "User-defined function name cannot be an empty string";
        return Err(Failure::Type(message));
    }
    Ok(())
}

/// `db.function(name, options, function)`.
pub(crate) fn function(db_handle: Handle, args: &[f64]) -> Result<(), Failure> {
    let scope = TransientRootScope::enter();
    let arg = |index| {
        let undefined = bits(JsValue::UNDEFINED);
        scope.root_nanbox(args.get(index).copied().unwrap_or(undefined))
    };
    let (name, mut options, mut function) = (arg(0), arg(1), arg(2));
    if is_function(options.get()) {
        function = options;
        options = scope.root_nanbox(bits(JsValue::UNDEFINED));
    }
    if !js(name.get()).is_any_string() {
        return Err(Failure::Type(NOT_A_STRING));
    }
    if !is_function(function.get()) {
        let message = "Expected last argument to be a function";
        return Err(Failure::Type(message));
    }
    let options = Options::new(&scope, options.get(), NOT_OPTIONS)?;
    check_name(name.get())?;
    let flags = Flags::read(&options)?;
    let count = if flags.varargs {
        -1
    } else {
        parameter_count(length(function.get())?)?
    };
    create(db_handle, name.get(), function.get(), None, count, &flags)
}

/// `db.aggregate(name, options)`.
pub(crate) fn aggregate(db_handle: Handle, name: f64, options: f64) -> Result<(), Failure> {
    let scope = TransientRootScope::enter();
    let name = scope.root_nanbox(name);
    if !js(name.get()).is_any_string() {
        return Err(Failure::Type(NOT_A_STRING));
    }
    if nullish(options) || unsafe { js_value_typeof_tag(options) } != TYPEOF_OBJECT {
        return Err(Failure::Type(NOT_OPTIONS));
    }
    let options = Options::new(&scope, options, NOT_OPTIONS)?;
    check_name(name.get())?;
    let null = bits(JsValue::NULL);
    let option = |key| scope.root_nanbox(options.get(key).unwrap_or(null));
    let method = |key, message| {
        let value = option(key);
        if is_function(value.get()) {
            return Ok(Some(value));
        }
        if nullish(value.get()) {
            return Ok(None);
        }
        Err(Failure::Type(message))
    };
    let start = option("start");
    let step = method("step", r#"Expected the "step" option to be a function"#)?;
    let Some(step) = step else {
        let message = r#"Missing required option "step""#;
        return Err(Failure::Type(message));
    };
    let inverse = method(
        "inverse",
        r#"Expected the "inverse" option to be a function"#,
    )?;
    let result = method("result", r#"Expected the "result" option to be a function"#)?;
    let flags = Flags::read(&options)?;
    let count = if flags.varargs {
        -1
    } else {
        let mut count = length(step.get())?;
        if let Some(inverse) = &inverse {
            count = count.max(length(inverse.get())?);
        }
        // The first parameter is the accumulator.
        parameter_count((count - 1.0).max(0.0))?
    };
    let methods = AggregateMethods {
        start: start.get(),
        inverse: inverse.map(|inverse| inverse.get()),
        result: result.map(|result| result.get()),
    };
    let step = step.get();
    create(db_handle, name.get(), step, Some(methods), count, &flags)
}

/// The methods of an aggregate, next to `step`. No value is rooted.
struct AggregateMethods {
    start: f64,
    inverse: Option<f64>,
    result: Option<f64>,
}

/// Add a function to the database. It allocates no JS value: none is rooted.
fn create(
    db_handle: Handle,
    name: f64,
    function: f64,
    aggregate: Option<AggregateMethods>,
    count: c_int,
    flags: &Flags,
) -> Result<(), Failure> {
    check_idle(db_handle)?;
    let shared = shared(db_handle)?;
    scan_roots();
    let name = js(name).to_owned_string().unwrap_or_default();
    let keep = |value| Kept::new(&shared.roots, value);
    let default = || crate::safe_integers(db_handle);
    let is_aggregate = aggregate.is_some();
    let (start, inverse, result) = match aggregate {
        Some(methods) => (
            Some(keep(methods.start)),
            methods.inverse.map(keep),
            methods.result.map(keep),
        ),
        None => (None, None, None),
    };
    let (x_value, x_inverse): (Option<Value>, Option<Step>) = if inverse.is_some() {
        (Some(x_value), Some(x_inverse))
    } else {
        (None, None)
    };
    let data = Box::new(Function {
        name: name.clone(),
        db_handle,
        safe_integers: flags.safe_integers.unwrap_or_else(default),
        roots: shared.roots.clone(),
        function: keep(function),
        start,
        inverse,
        result,
    });
    let name = c_string(name);
    let (db, name, data) = (shared.raw, name.as_ptr(), Box::into_raw(data).cast());
    // SAFETY: the connection is open. SQLite frees the data, on an error too.
    unsafe {
        let code = if is_aggregate {
            ffi::sqlite3_create_window_function(
                db,
                name,
                count,
                flags.encoding,
                data,
                Some(x_step),
                Some(x_final),
                x_value,
                x_inverse,
                Some(x_destroy),
            )
        } else {
            ffi::sqlite3_create_function_v2(
                db,
                name,
                count,
                flags.encoding,
                data,
                Some(x_function),
                None,
                None,
                Some(x_destroy),
            )
        };
        if code == ffi::SQLITE_OK {
            return Ok(());
        }
        let message = CStr::from_ptr(ffi::sqlite3_errmsg(db));
        Err(Failure::Sqlite {
            message: message.to_string_lossy().into_owned(),
            code: ffi::sqlite3_extended_errcode(db),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_throw_from_the_arguments_ends_in_the_trap() {
        let db = crate::tests::open(":memory:", bits(JsValue::UNDEFINED));
        // Never called: the arguments throw first.
        let function = Kept::new(&Arc::default(), bits(JsValue::UNDEFINED));
        let thrown = call_trapped(db, &function, |_| {
            perry_ffi::throw_with_code("too long", "", ErrorKind::RangeError)
        });
        let message = unsafe { perry_ffi::runtime_get(thrown.unwrap_err(), b"message") };
        assert_eq!(js(message).to_owned_string().as_deref(), Some("too long"));
        assert!(check_idle(db).is_ok(), "the database stays busy");
    }
}
