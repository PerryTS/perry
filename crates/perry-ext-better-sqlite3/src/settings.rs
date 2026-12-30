//! `db.defaultSafeIntegers()`, `db.unsafeMode()`, `db.serialize()` and
//! `db.loadExtension()`.

use std::ffi::{CStr, CString, c_int};
use std::sync::atomic::Ordering;

use perry_ffi::bytes::{Brand, from_slice};
use perry_ffi::{Handle, TransientRootScope};
use rusqlite::ffi;

use crate::database::Options;
use crate::error::Failure;
use crate::statement::{check_idle, switch};
use crate::{NOT_A_STRING, SqliteDbHandle, bits, js, shared, with_connection};

/// The mode of the statements prepared later. It needs no open connection.
pub(crate) fn default_safe_integers(db_handle: Handle, args: &[f64]) -> Result<(), Failure> {
    let on = switch(args)?;
    perry_ffi::with_handle::<SqliteDbHandle, _, _>(db_handle, |db| {
        db.safe_integers.store(on, Ordering::Relaxed);
    });
    Ok(())
}

/// Whether statements can write during an iteration, and SQL can change
/// SQLite's own tables.
pub(crate) fn unsafe_mode(db_handle: Handle, args: &[f64]) -> Result<(), Failure> {
    let shared = shared(db_handle)?;
    let on = switch(args)?;
    let (setting, defensive) = (ffi::SQLITE_DBCONFIG_DEFENSIVE, c_int::from(!on));
    let result = std::ptr::null_mut::<c_int>();
    // SAFETY: the connection is open.
    unsafe { ffi::sqlite3_db_config(shared.raw, setting, defensive, result) };
    perry_ffi::with_handle::<SqliteDbHandle, _, _>(db_handle, |db| {
        db.unsafe_mode.store(on, Ordering::Relaxed);
    });
    Ok(())
}

/// The bytes of a database, in memory of SQLite.
struct Image {
    data: *mut u8,
    length: usize,
}

impl Drop for Image {
    fn drop(&mut self) {
        // SAFETY: SQLite allocated it, and takes null.
        unsafe { ffi::sqlite3_free(self.data.cast()) };
    }
}

/// `db.serialize({ attached })` as a Buffer.
pub(crate) fn serialize(db_handle: Handle, options: f64) -> Result<f64, Failure> {
    let scope = TransientRootScope::enter();
    let message = "Expected first argument to be an options object";
    let attached = Options::new(&scope, options, message)?.get("attached");
    let name = attached.map_or(Some("main".into()), |name| js(name).to_owned_string());
    let Some(name) = name else {
        let message = r#"Expected the "attached" option to be a string"#;
        return Err(Failure::Type(message));
    };
    if name.is_empty() {
        let message = r#"The "attached" option cannot be an empty string"#;
        return Err(Failure::Type(message));
    }
    check_idle(db_handle)?;
    let name = c_string(name);
    let image = with_connection(db_handle, |conn| {
        let mut length = -1;
        // SAFETY: the name ends with NUL, and the image frees the bytes.
        let data = unsafe { ffi::sqlite3_serialize(conn.handle(), name.as_ptr(), &mut length, 0) };
        if data.is_null() && length != 0 {
            return Err(Failure::Error("Out of memory"));
        }
        let length = length as usize;
        Ok(Image { data, length })
    })?;
    let bytes: &[u8] = if image.data.is_null() {
        &[]
    } else {
        // SAFETY: SQLite wrote `length` bytes there.
        unsafe { std::slice::from_raw_parts(image.data, image.length) }
    };
    Ok(bits(from_slice(Brand::Buffer, bytes)))
}

/// `db.loadExtension(path, entryPoint)`.
pub(crate) fn load_extension(db_handle: Handle, args: &[f64]) -> Result<(), Failure> {
    let text = |value: &f64| js(*value).to_owned_string().map(c_string);
    let Some(path) = args.first().and_then(text) else {
        return Err(Failure::Type(NOT_A_STRING));
    };
    let entry_point = args.get(1).map(text);
    if matches!(entry_point, Some(None)) {
        let message = "Expected second argument to be a string";
        return Err(Failure::Type(message));
    }
    let entry_point = entry_point.flatten();
    check_idle(db_handle)?;
    with_connection(db_handle, |conn| {
        let mut error = std::ptr::null_mut();
        // SAFETY: the strings end with NUL. The setting allows this function
        // only, not `load_extension()` in SQL.
        let code = unsafe {
            let setting = ffi::SQLITE_DBCONFIG_ENABLE_LOAD_EXTENSION;
            let result = std::ptr::null_mut::<c_int>();
            ffi::sqlite3_db_config(conn.handle(), setting, 1, result);
            let entry_point = entry_point
                .as_deref()
                .map_or(std::ptr::null(), CStr::as_ptr);
            crate::js_process_note_foreign_code();
            ffi::sqlite3_load_extension(conn.handle(), path.as_ptr(), entry_point, &mut error)
        };
        if code == ffi::SQLITE_OK {
            return Ok(());
        }
        // SAFETY: the message is null or a string that the caller frees.
        let message = unsafe {
            let text = if error.is_null() {
                ffi::sqlite3_errstr(code)
            } else {
                error.cast_const()
            };
            let message = CStr::from_ptr(text).to_string_lossy().into_owned();
            ffi::sqlite3_free(error.cast());
            message
        };
        Err(Failure::Sqlite { message, code })
    })
}

/// `text` for SQLite, which reads it up to the first NUL.
pub(crate) fn c_string(text: String) -> CString {
    let mut bytes = text.into_bytes();
    let end = bytes.iter().position(|byte| *byte == 0);
    bytes.truncate(end.unwrap_or(bytes.len()));
    CString::new(bytes).unwrap_or_default()
}
