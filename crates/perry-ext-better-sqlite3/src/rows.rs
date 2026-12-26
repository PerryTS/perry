//! Result rows as JS values, in the four forms of better-sqlite3.

use perry_ffi::{
    alloc_bigint_from_str, alloc_string, bigint_value, build_object_shape, js_array_alloc,
    js_array_push, js_object_alloc_with_shape, js_object_set_field, ArrayHeader, JsValue,
    ObjectHeader, TransientRootScope, TransientRootedNanbox,
};
use rusqlite::types::{Value as SqliteValue, ValueRef};
use rusqlite::Statement;

use crate::bits;
use crate::error::Failure;

/// The form of a row: an object, its first column (`pluck()`), an object per
/// table (`expand()`) or an array (`raw()`). Each excludes the others.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Mode {
    Flat,
    Pluck,
    Expand,
    Raw,
}

pub(crate) type ObjectShape = (Vec<u8>, u32);

/// An object with a property per column name. Columns with the same name share
/// one property, which has the value of the last.
#[derive(Debug, PartialEq)]
pub(crate) struct Record {
    shape: ObjectShape,
    /// The column of each property.
    columns: Vec<usize>,
}

impl Record {
    pub(crate) fn new<'a>(named: impl IntoIterator<Item = (usize, &'a str)>) -> Self {
        let mut keys: Vec<&str> = Vec::new();
        let mut columns = Vec::new();
        for (column, name) in named {
            match keys.iter().position(|key| *key == name) {
                Some(property) => columns[property] = column,
                None => {
                    keys.push(name);
                    columns.push(column);
                }
            }
        }
        Self {
            shape: build_object_shape(&keys),
            columns,
        }
    }

    unsafe fn value(&self, row: &[SqliteValue], safe_integers: bool) -> JsValue {
        let scope = TransientRootScope::enter();
        let values: Vec<_> = self
            .columns
            .iter()
            .map(|column| rooted_value(&scope, &row[*column], safe_integers))
            .collect();
        JsValue::from_object_ptr(unsafe { record_from_rooted(&scope, &self.shape, &values) })
    }
}

/// How to build each row of one result.
#[derive(Debug, PartialEq)]
pub(crate) enum RowShape {
    Flat(Record),
    Pluck,
    Expand(ObjectShape, Vec<Record>),
    Raw,
}

impl RowShape {
    /// Read after a step: SQLite can compile the statement again there, with
    /// other columns.
    pub(crate) fn of(mode: Mode, prepared: &Statement<'_>) -> Self {
        match mode {
            Mode::Flat => Self::Flat(Record::new(prepared.column_names().into_iter().enumerate())),
            Mode::Pluck => Self::Pluck,
            Mode::Raw => Self::Raw,
            Mode::Expand => {
                let columns: Vec<_> = prepared.columns_with_metadata().collect();
                let mut tables: Vec<(&str, Vec<(usize, &str)>)> = Vec::new();
                for (index, column) in columns.iter().enumerate() {
                    let table = column.table_name().unwrap_or("$");
                    let position = tables.iter().position(|(name, _)| *name == table);
                    let position = position.unwrap_or_else(|| {
                        tables.push((table, Vec::new()));
                        tables.len() - 1
                    });
                    tables[position].1.push((index, column.name()));
                }
                let names: Vec<&str> = tables.iter().map(|(name, _)| *name).collect();
                let shape = build_object_shape(&names);
                let records = tables.into_iter().map(|(_, named)| Record::new(named));
                Self::Expand(shape, records.collect())
            }
        }
    }

    pub(crate) unsafe fn value(&self, row: &[SqliteValue], safe_integers: bool) -> JsValue {
        let scope = TransientRootScope::enter();
        match self {
            Self::Flat(record) => unsafe { record.value(row, safe_integers) },
            Self::Pluck => row.first().map_or(JsValue::UNDEFINED, |value| {
                sqlite_value_to_jsvalue_with(value, safe_integers)
            }),
            Self::Raw => {
                let values: Vec<_> = row
                    .iter()
                    .map(|value| rooted_value(&scope, value, safe_integers))
                    .collect();
                JsValue::from_object_ptr(unsafe { array_from_rooted(&values) })
            }
            Self::Expand(shape, records) => {
                let tables: Vec<_> = records
                    .iter()
                    .map(|record| {
                        scope.root_nanbox(bits(unsafe { record.value(row, safe_integers) }))
                    })
                    .collect();
                JsValue::from_object_ptr(unsafe { record_from_rooted(&scope, shape, &tables) })
            }
        }
    }

    /// Every row, as [`Self::value`] builds it.
    pub(crate) unsafe fn array(
        &self,
        rows: &[Vec<SqliteValue>],
        safe_integers: bool,
    ) -> *mut ArrayHeader {
        let scope = TransientRootScope::enter();
        let built: Vec<_> = rows
            .iter()
            .map(|row| scope.root_nanbox(bits(unsafe { self.value(row, safe_integers) })))
            .collect();
        unsafe { array_from_rooted(&built) }
    }
}

/// Own only the columns the row shape consumes.
pub(crate) fn owned_row(row: &rusqlite::Row<'_>, mode: Mode) -> Result<Vec<SqliteValue>, Failure> {
    let count = row.as_ref().column_count();
    let count = if mode == Mode::Pluck {
        count.min(1)
    } else {
        count
    };
    Ok((0..count)
        .map(|idx| column_value(row, idx))
        .collect::<rusqlite::Result<_>>()?)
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

/// Convert a SQLite column value to a perry-ffi `JsValue`.
/// `safe_integers` reports an INTEGER column as a BigInt.
///
/// `from_number` loses bits above 2^53, so a statement that opted into safe
/// integers must not take that path for any integer, not only a large one:
/// better-sqlite3 returns BigInt for every INTEGER column once the flag is
/// set, and a caller that tests `typeof v === "bigint"` has to see it
/// uniformly.
pub(crate) fn sqlite_value_to_jsvalue_with(value: &SqliteValue, safe_integers: bool) -> JsValue {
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

/// Rooted before the next conversion: a string, a BigInt or a Buffer allocates.
fn rooted_value(
    scope: &TransientRootScope,
    value: &SqliteValue,
    safe_integers: bool,
) -> TransientRootedNanbox {
    scope.root_nanbox(bits(sqlite_value_to_jsvalue_with(value, safe_integers)))
}

/// A shaped record over `values`, which the caller rooted before this birth.
/// The record is rooted in `scope` while its fields are written and re-read
/// for each store.
pub(crate) unsafe fn record_from_rooted(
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

/// An array of rooted values in order. Each push returns the array to use
/// next and nothing else is held, so no earlier pointer outlives a push.
pub(crate) unsafe fn array_from_rooted(values: &[TransientRootedNanbox]) -> *mut ArrayHeader {
    unsafe {
        values
            .iter()
            .fold(js_array_alloc(values.len() as u32), |arr, v| {
                js_array_push(arr, JsValue::from_bits(v.get().to_bits()))
            })
    }
}
