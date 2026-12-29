//! SQLite operations shared by native owners. Conversion policy, exception
//! mapping and statement lifetimes belong to the caller.
use super::string_value;
use perry_runtime::{
    BigIntHeader, JSValue, ObjectHeader, StringHeader, js_get_string_pointer_unified,
    js_object_alloc, js_object_set_field_by_name, js_string_from_bytes,
    native_payload::{self, CallbackSite, OwnerLink},
};
use rusqlite::ffi;
use std::ffi::{CStr, c_char, c_int, c_void};

pub(super) fn open_flags(read_only: bool, read_write: bool, create: bool) -> c_int {
    let mut flags = ffi::SQLITE_OPEN_URI | ffi::SQLITE_OPEN_NOMUTEX;
    if read_only {
        flags |= ffi::SQLITE_OPEN_READONLY;
    }
    if read_write {
        flags |= ffi::SQLITE_OPEN_READWRITE;
    }
    if create {
        flags |= ffi::SQLITE_OPEN_CREATE;
    }
    flags
}

unsafe extern "C" {
    // In the bundled SQLite; libsqlite3-sys does not bind it.
    fn sqlite3_close_v2(db: *mut ffi::sqlite3) -> c_int;
}

/// The owner has invalidated all statement handles and released sessions.
pub(super) unsafe fn finalize_and_close(db: *mut ffi::sqlite3) {
    loop {
        let stmt = ffi::sqlite3_next_stmt(db, std::ptr::null_mut());
        if stmt.is_null() {
            break;
        }
        ffi::sqlite3_finalize(stmt);
    }
    sqlite3_close_v2(db);
}

/// SQLite copies these bytes with SQLITE_TRANSIENT. Consume before the next
/// allocation, and preserve embedded NULs in both directions.
pub(super) unsafe fn utf8_parts(value: f64) -> Option<(*const c_char, c_int)> {
    let ptr = js_get_string_pointer_unified(value) as *const StringHeader;
    let header = ptr.as_ref()?;
    Some((ptr.add(1).cast(), header.byte_len as c_int))
}

pub(super) unsafe fn sqlite_text(ptr: *const u8, len: impl FnOnce() -> c_int) -> JSValue {
    if ptr.is_null() {
        return JSValue::null();
    }
    JSValue::string_ptr(js_string_from_bytes(ptr, len() as u32))
}

pub(super) unsafe fn column_text(stmt: *mut ffi::sqlite3_stmt, index: c_int) -> JSValue {
    sqlite_text(ffi::sqlite3_column_text(stmt, index), || {
        ffi::sqlite3_column_bytes(stmt, index)
    })
}

pub(super) struct ColumnMetadata {
    pub column: *const c_char,
    pub database: *const c_char,
    pub name: *const c_char,
    pub table: *const c_char,
    pub declared_type: *const c_char,
}

/// Borrowed until SQLite finalizes or reprepares the statement. Each
/// owner chooses its own key order and record prototype.
pub(super) unsafe fn column_metadata(stmt: *mut ffi::sqlite3_stmt, i: c_int) -> ColumnMetadata {
    ColumnMetadata {
        column: ffi::sqlite3_column_origin_name(stmt, i),
        database: ffi::sqlite3_column_database_name(stmt, i),
        name: ffi::sqlite3_column_name(stmt, i),
        table: ffi::sqlite3_column_table_name(stmt, i),
        declared_type: ffi::sqlite3_column_decltype(stmt, i),
    }
}

pub(super) unsafe fn with_serialized_image<T>(
    db: *mut ffi::sqlite3,
    schema: &CStr,
    copy: impl FnOnce(&[u8]) -> T,
) -> Option<T> {
    let mut size = 0;
    let image = ffi::sqlite3_serialize(db, schema.as_ptr(), &mut size, 0);
    if image.is_null() {
        return None;
    }
    let result = usize::try_from(size)
        .ok()
        .map(|len| copy(std::slice::from_raw_parts(image, len)));
    ffi::sqlite3_free(image.cast());
    result
}

pub(super) unsafe fn backup_step(
    backup: *mut ffi::sqlite3_backup,
    pages: c_int,
) -> (c_int, c_int, c_int) {
    let rc = ffi::sqlite3_backup_step(backup, pages);
    (
        rc,
        ffi::sqlite3_backup_pagecount(backup),
        ffi::sqlite3_backup_remaining(backup),
    )
}

pub(super) unsafe fn sqlite_c_string_value(ptr: *const c_char) -> JSValue {
    if ptr.is_null() {
        return JSValue::null();
    }
    let value = CStr::from_ptr(ptr).to_string_lossy();
    string_value(&value)
}

pub(super) unsafe fn sqlite_errmsg_raw(db: *mut ffi::sqlite3) -> String {
    CStr::from_ptr(ffi::sqlite3_errmsg(db))
        .to_string_lossy()
        .into_owned()
}

/// `sqlite3_expanded_sql` as an owned string (empty when unavailable).
pub(super) unsafe fn expanded_sql_of(raw_stmt: *mut ffi::sqlite3_stmt) -> String {
    let expanded = ffi::sqlite3_expanded_sql(raw_stmt);
    if expanded.is_null() {
        String::new()
    } else {
        let text = CStr::from_ptr(expanded).to_string_lossy().into_owned();
        ffi::sqlite3_free(expanded.cast::<c_void>());
        text
    }
}

pub(super) fn bigint_to_i64(ptr: *const BigIntHeader) -> Option<i64> {
    if ptr.is_null() {
        return None;
    }
    let limbs = unsafe { BigIntHeader::all_limbs(ptr) };
    let lo = limbs[0];
    let fill = if (lo >> 63) == 0 { 0 } else { u64::MAX };
    if limbs[1..].iter().all(|limb| *limb == fill) {
        Some(lo as i64)
    } else {
        None
    }
}

/// Set in a site's index when the registration asked for
/// `useBigIntArguments` (the site's plain data; the array index is below it).
pub(super) const SITE_BIGINT_ARGS: u32 = 1 << 31;

/// A userdata site whose owner is open on this thread.
#[derive(Clone, Copy)]
pub(super) struct Target {
    pub link: OwnerLink,
    pub index: u32,
    pub use_bigints: bool,
}

impl Target {
    /// The site's link and decoded index, unchecked.
    #[inline]
    pub fn of(site: &CallbackSite) -> Self {
        Target {
            link: site.link,
            index: site.index & !SITE_BIGINT_ARGS,
            use_bigints: site.index & SITE_BIGINT_ARGS != 0,
        }
    }

    /// The owner now (the GC may have moved it since the last look);
    /// `None` once a callback closed the database.
    ///
    /// # Safety
    /// The link is that of a statement or a session whose finalizer has not run.
    pub unsafe fn owner(self) -> Option<f64> {
        native_payload::link_owner(self.link)
    }

    /// The callback at `index + offset`, read now.
    ///
    /// # Safety
    /// The link is that of a statement or a session whose finalizer has not run, and that
    /// object still has its callbacks.
    #[inline]
    pub unsafe fn callback(self, offset: u32) -> f64 {
        native_payload::callback_from_link(self.link, self.index + offset)
    }

    /// Park `error` on the owner (the first pending exception wins).
    ///
    /// # Safety
    /// The link is that of a statement or a session whose finalizer has not run, and `error`
    /// is a live value of the calling agent.
    pub unsafe fn park(self, error: f64) {
        if let Some(owner) = self.owner() {
            let _ = native_payload::set_pending_exception(owner, error);
        }
    }
}

/// The site a userdata pointer names; `None` once the database is closing,
/// closed or finalizing, or on a foreign thread.
pub(super) unsafe fn site_target(user_data: *mut c_void) -> Option<Target> {
    if user_data.is_null() {
        return None;
    }
    let site = &*(user_data as *const CallbackSite);
    native_payload::link_owner(site.link)?;
    Some(Target::of(site))
}

pub(super) unsafe fn result_error_pending(ctx: *mut ffi::sqlite3_context) {
    // The message never reaches JS: the parked exception is what the entry
    // throws.
    ffi::sqlite3_result_error(ctx, c"JavaScript callback threw".as_ptr(), -1);
}

pub(super) fn sqlite_errstr(code: i32) -> String {
    unsafe {
        CStr::from_ptr(ffi::sqlite3_errstr(code))
            .to_string_lossy()
            .into_owned()
    }
}

/// The `{ totalPages, remainingPages }` argument of a backup progress call.
pub(super) unsafe fn backup_progress_info(total_pages: i32, remaining_pages: i32) -> f64 {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let info = scope.root_raw_mut_ptr(js_object_alloc(0, 2));
    let total_key = js_string_from_bytes(b"totalPages".as_ptr(), "totalPages".len() as u32);
    js_object_set_field_by_name(
        info.get_raw_mut_ptr::<ObjectHeader>(),
        total_key,
        f64::from_bits(JSValue::number(total_pages as f64).bits()),
    );
    let remaining_key =
        js_string_from_bytes(b"remainingPages".as_ptr(), "remainingPages".len() as u32);
    js_object_set_field_by_name(
        info.get_raw_mut_ptr::<ObjectHeader>(),
        remaining_key,
        f64::from_bits(JSValue::number(remaining_pages as f64).bits()),
    );
    f64::from_bits(JSValue::object_ptr(info.get_raw_mut_ptr::<ObjectHeader>() as *mut u8).bits())
}

#[cfg(test)]
mod tests {
    use super::*;
    use perry_runtime::bigint::{js_bigint_from_i64, js_bigint_from_i128_parts};

    #[test]
    fn signed_bigint_requires_sign_extension() {
        for n in [i64::MIN, -1, 0, i64::MAX] {
            assert_eq!(bigint_to_i64(js_bigint_from_i64(n)), Some(n));
        }
        assert_eq!(bigint_to_i64(js_bigint_from_i128_parts(1 << 63, 0)), None);
        assert_eq!(
            bigint_to_i64(js_bigint_from_i128_parts(i64::MAX as u64, -1)),
            None
        );
    }

    #[test]
    fn text_binding_and_read_preserve_embedded_nul_and_utf8() {
        let db = rusqlite::Connection::open_in_memory().unwrap();
        let mut stmt = std::ptr::null_mut();
        let input = "π\0λ";
        unsafe {
            assert_eq!(
                ffi::sqlite3_prepare_v2(
                    db.handle(),
                    c"SELECT ? AS label".as_ptr(),
                    -1,
                    &mut stmt,
                    std::ptr::null_mut()
                ),
                ffi::SQLITE_OK
            );
            let (ptr, len) = utf8_parts(f64::from_bits(string_value(input).bits())).unwrap();
            assert_eq!(
                ffi::sqlite3_bind_text(stmt, 1, ptr, len, ffi::SQLITE_TRANSIENT()),
                ffi::SQLITE_OK
            );
            assert!(expanded_sql_of(stmt).starts_with("SELECT 'π"));
            assert_eq!(ffi::sqlite3_step(stmt), ffi::SQLITE_ROW);
            let meta = column_metadata(stmt, 0);
            assert_eq!(CStr::from_ptr(meta.name), c"label");
            assert!(
                meta.column.is_null()
                    && meta.table.is_null()
                    && meta.database.is_null()
                    && meta.declared_type.is_null()
            );
            let text = column_text(stmt, 0);
            assert_eq!(ffi::sqlite3_finalize(stmt), ffi::SQLITE_OK);
            assert_eq!(
                super::super::string_key_from_js_value(text).as_deref(),
                Some(input)
            );
        }
    }

    #[test]
    fn one_page_backup_and_image_use_the_selected_schema() {
        let source = rusqlite::Connection::open_in_memory().unwrap();
        let destination = rusqlite::Connection::open_in_memory().unwrap();
        source
            .execute_batch("CREATE TABLE t(x); INSERT INTO t VALUES (42)")
            .unwrap();
        unsafe {
            let backup = ffi::sqlite3_backup_init(
                destination.handle(),
                c"main".as_ptr(),
                source.handle(),
                c"main".as_ptr(),
            );
            assert!(!backup.is_null());
            let (rc, total, remaining) = backup_step(backup, 1);
            assert_eq!(rc, ffi::SQLITE_OK);
            assert_eq!(total, remaining + 1);
            assert_eq!(backup_step(backup, -1), (ffi::SQLITE_DONE, total, 0));
            assert_eq!(ffi::sqlite3_backup_finish(backup), ffi::SQLITE_OK);
            assert_eq!(
                with_serialized_image(destination.handle(), c"main", |bytes| bytes
                    .starts_with(b"SQLite format 3\0")),
                Some(true)
            );
        }
        assert_eq!(
            destination
                .query_row("SELECT x FROM t", [], |row| row.get::<_, i64>(0))
                .unwrap(),
            42
        );
    }
}
