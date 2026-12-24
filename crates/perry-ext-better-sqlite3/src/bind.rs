//! What the arguments of a call bind, in the order better-sqlite3's `Binder`
//! reads them: positional values, arrays of values, and one plain object with
//! the named parameters.

use perry_ffi::{alloc_string, js_array_length, JsValue, TransientRootScope};
use perry_ffi::{ArrayHeader, TransientRootedNanbox};
use rusqlite::types::Value as SqliteValue;

use crate::error::Failure;
use crate::{bits, js, js_util_types_is_array_buffer_view, js_value_typeof_tag, truthy};
use crate::{POINTER_MASK, TYPEOF_FUNCTION, TYPEOF_OBJECT};

unsafe extern "C" {
    fn js_array_is_array(value: f64) -> f64;
    /// `value[key]`, for any value and key.
    fn js_dyn_index_get(value: f64, key: f64) -> f64;
    fn js_object_get_prototype_of(object: f64) -> f64;
    fn js_object_has_own(object: f64, key: f64) -> f64;
    fn js_util_types_is_proxy(value: f64) -> f64;
}

pub(crate) const NO_SQLITE_TYPE: &str =
    "SQLite3 can only bind numbers, strings, bigints, buffers, and null";
const BIGINT_TAG: u64 = 0x7FFA;

/// The SQLite value a JS parameter binds. A value SQLite has no type for is
/// an error, never NULL: NULL would store a row without the value.
pub(crate) fn parameter_value(val: JsValue) -> Result<SqliteValue, Failure> {
    if val.is_null() || val.is_undefined() {
        return Ok(SqliteValue::Null);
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
    if !is_buffer(val) {
        return Err(Failure::Type(NO_SQLITE_TYPE));
    }
    // The view of a detached buffer has no bytes.
    Ok(SqliteValue::Blob(perry_ffi::bytes::no_gc(|scope| {
        perry_ffi::bytes::borrow(val, scope).map_or(Vec::new(), <[u8]>::to_vec)
    })))
}

fn is_buffer(value: JsValue) -> bool {
    value.is_reference() && truthy(unsafe { js_util_types_is_array_buffer_view(bits(value)) })
}

/// A little-endian two's-complement integer, when an `i64` holds it.
pub(crate) fn limbs_to_i64(limbs: &[u64]) -> Option<i64> {
    let (low, rest) = limbs.split_first()?;
    let value = *low as i64;
    let sign = if value < 0 { u64::MAX } else { 0 };
    rest.iter().all(|limb| *limb == sign).then_some(value)
}

/// The value of each parameter. `names` has the parameters in order, a name
/// without its prefix and `None` for `?`. A getter or a proxy runs JS: no lock
/// may be held.
pub(crate) fn bind(
    names: &[Option<String>],
    args: &[TransientRootedNanbox],
) -> Result<Vec<SqliteValue>, Failure> {
    let mut binder = Binder {
        names,
        values: vec![SqliteValue::Null; names.len()],
        next: 0,
        count: 0,
        object: false,
    };
    // The trap keeps the values above from leaking when a getter throws.
    let bound = if args.iter().any(|arg| js(arg.get()).is_reference()) {
        perry_ffi::catch_throw(|| binder.arguments(args)).unwrap_or_else(|e| Err(Failure::Js(e)))
    } else {
        binder.arguments(args)
    };
    bound.map(|()| binder.values)
}

struct Binder<'a> {
    names: &'a [Option<String>],
    values: Vec<SqliteValue>,
    /// Where the search for the next `?` starts.
    next: usize,
    /// How many values were bound.
    count: usize,
    /// Whether the object with the named parameters was read.
    object: bool,
}

impl Binder<'_> {
    fn arguments(&mut self, args: &[TransientRootedNanbox]) -> Result<(), Failure> {
        for arg in args {
            self.argument(arg)?;
        }
        if self.count == self.names.len() {
            return Ok(());
        }
        if !self.object && self.has_names() {
            return Err(Failure::Type("Missing named parameters"));
        }
        let message = "Too few parameter values were provided";
        Err(Failure::Range(message.into()))
    }

    fn has_names(&self) -> bool {
        self.names.iter().any(Option::is_some)
    }

    fn argument(&mut self, arg: &TransientRootedNanbox) -> Result<(), Failure> {
        let kind = unsafe { js_value_typeof_tag(arg.get()) };
        let object = kind == TYPEOF_OBJECT && !js(arg.get()).is_null() || kind == TYPEOF_FUNCTION;
        if !object || is_buffer(js(arg.get())) {
            return self.positional(arg.get());
        }
        // Node-API does not take a proxy of an array for an array.
        if truthy(unsafe { js_array_is_array(arg.get()) })
            && !truthy(unsafe { js_util_types_is_proxy(arg.get()) })
        {
            let length = unsafe { js_array_length(js(arg.get()).as_pointer::<ArrayHeader>()) };
            for index in 0..length {
                self.positional(unsafe { js_dyn_index_get(arg.get(), f64::from(index)) })?;
            }
            return Ok(());
        }
        if is_plain(arg.get()) {
            return self.named(arg);
        }
        if self.has_names() {
            let message = "Named parameters can only be passed within plain objects";
            return Err(Failure::Type(message));
        }
        self.positional(arg.get())
    }

    /// Bind the next `?`.
    fn positional(&mut self, value: f64) -> Result<(), Failure> {
        let value = parameter_value(js(value))?;
        let free = (self.next..self.names.len()).find(|index| self.names[*index].is_none());
        let Some(index) = free else {
            let message = "Too many parameter values were provided";
            return Err(Failure::Range(message.into()));
        };
        self.set(index, value);
        self.next = index + 1;
        Ok(())
    }

    fn named(&mut self, object: &TransientRootedNanbox) -> Result<(), Failure> {
        if self.object {
            let message = "You cannot specify named parameters in two different objects";
            return Err(Failure::Type(message));
        }
        self.object = true;
        let names = self.names;
        for (index, name) in names.iter().enumerate() {
            let Some(name) = name else { continue };
            let scope = TransientRootScope::enter();
            let key =
                scope.root_nanbox(bits(JsValue::from_string_ptr(alloc_string(name).as_raw())));
            if !truthy(unsafe { js_object_has_own(object.get(), key.get()) }) {
                return Err(Failure::Range(format!(
                    "Missing named parameter \"{name}\""
                )));
            }
            let value = unsafe { js_dyn_index_get(object.get(), key.get()) };
            self.set(index, parameter_value(js(value))?);
        }
        Ok(())
    }

    fn set(&mut self, index: usize, value: SqliteValue) {
        self.values[index] = value;
        self.count += 1;
    }
}

/// Whether the prototype of an object is null or ends the prototype chain.
fn is_plain(object: f64) -> bool {
    let prototype = unsafe { js_object_get_prototype_of(object) };
    js(prototype).is_null() || js(unsafe { js_object_get_prototype_of(prototype) }).is_null()
}
