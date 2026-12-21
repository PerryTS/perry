//! fsync and fdatasync report the OS error to their caller; they do not turn
//! it into success. The fault comes from the test-only `SYNC_FAULT_ERRNO` seam
//! because no portable fd fails fsync deterministically.
use super::*;

const EIO: i32 = 5;

fn boxed(text: &str) -> f64 {
    crate::value::js_nanbox_string(js_string_from_bytes(text.as_ptr(), text.len() as u32) as i64)
}

fn undefined() -> f64 {
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

/// Open a scratch file read-only; fsync needs no write permission.
fn open_scratch(name: &str) -> i32 {
    let path = std::env::temp_dir().join(format!("perry-fd-sync-{}-{name}", std::process::id()));
    std::fs::write(&path, b"data").expect("scratch file");
    let path_text = path.to_string_lossy().into_owned();
    unsafe { fs_open_sync_result(boxed(&path_text), undefined()) }.expect("scratch file opens")
}

fn inject(errno: i32) {
    fd_sync_ops::SYNC_FAULT_ERRNO.with(|c| c.set(Some(errno)));
}

fn assert_eio(err: f64, syscall: &str) {
    unsafe {
        assert_eq!(options_string_field(err, b"code").as_deref(), Some("EIO"));
        assert_eq!(options_number_field(err, b"errno"), Some(-(EIO as f64)));
        assert_eq!(
            options_string_field(err, b"syscall").as_deref(),
            Some(syscall)
        );
    }
}

#[test]
fn fsync_result_reports_the_injected_eio() {
    let _global = crate::gc::global_side_table_test_lock();
    let fd = open_scratch("fsync");
    inject(EIO);
    let err = unsafe { fsync_result(fd) }.expect_err("fsync must fail with EIO");
    assert_eio(err.value(), "fsync");
    assert!(unsafe { fsync_result(fd) }.is_ok(), "fault is one-shot");
    js_fs_close_sync(fd as f64);
}

#[test]
fn fdatasync_result_reports_the_injected_eio() {
    let _global = crate::gc::global_side_table_test_lock();
    let fd = open_scratch("fdatasync");
    inject(EIO);
    let err = unsafe { fdatasync_result(fd) }.expect_err("fdatasync must fail with EIO");
    assert_eio(err.value(), "fdatasync");
    js_fs_close_sync(fd as f64);
}

#[test]
fn unregistered_fd_is_a_no_op_without_a_syscall() {
    let _global = crate::gc::global_side_table_test_lock();
    inject(EIO);
    assert!(unsafe { fsync_result(-1) }.is_ok());
    assert!(unsafe { fdatasync_result(-1) }.is_ok());
    // Neither call reached the syscall, so the injected fault is still armed.
    let fd = open_scratch("unregistered");
    assert!(unsafe { fsync_result(fd) }.is_err());
    js_fs_close_sync(fd as f64);
}
