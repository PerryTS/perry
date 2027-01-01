//! fsync and fdatasync report the OS error to their caller; they do not turn
//! it into success. The fault comes from the test-only `SYNC_FAULT_ERRNO` seam
//! because no portable fd fails fsync deterministically.
use super::*;

/// What the OS reports for a device fault, and the errno Node gives it. Error 5
/// is "access denied" on Windows, where a device fault is `ERROR_IO_DEVICE`.
const EIO: i32 = if cfg!(windows) { 1117 } else { 5 };
const EIO_ERRNO: f64 = if cfg!(windows) { -4070.0 } else { -5.0 };

fn boxed(text: &str) -> f64 {
    crate::value::js_nanbox_string(js_string_from_bytes(text.as_ptr(), text.len() as u32) as i64)
}

fn undefined() -> f64 {
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

/// Open a scratch file for writing: Windows flushes no read-only handle.
fn open_scratch() -> (tempfile::TempDir, i32) {
    let dir = tempfile::tempdir().expect("scratch folder");
    let path = dir.path().join("data");
    std::fs::write(&path, b"data").expect("scratch file");
    let path_text = path.to_string_lossy().into_owned();
    let fd = unsafe { fs_open_sync_result(boxed(&path_text), boxed("r+")) };
    (dir, fd.expect("scratch file opens"))
}

fn inject(errno: i32) {
    fd_sync_ops::SYNC_FAULT_ERRNO.with(|c| c.set(Some(errno)));
}

fn assert_eio(err: f64, syscall: &str) {
    unsafe {
        assert_eq!(options_string_field(err, b"code").as_deref(), Some("EIO"));
        assert_eq!(options_number_field(err, b"errno"), Some(EIO_ERRNO));
        assert_eq!(
            options_string_field(err, b"syscall").as_deref(),
            Some(syscall)
        );
    }
}

#[test]
fn fsync_result_reports_the_injected_eio() {
    let _global = crate::gc::global_side_table_test_lock();
    let (_dir, fd) = open_scratch();
    inject(EIO);
    let err = unsafe { fsync_result(fd) }.expect_err("fsync must fail with EIO");
    assert_eio(err.value(), "fsync");
    assert!(unsafe { fsync_result(fd) }.is_ok(), "fault is one-shot");
    js_fs_close_sync(fd as f64);
}

#[test]
fn fdatasync_result_reports_the_injected_eio() {
    let _global = crate::gc::global_side_table_test_lock();
    let (_dir, fd) = open_scratch();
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
    let (_dir, fd) = open_scratch();
    assert!(unsafe { fsync_result(fd) }.is_err());
    js_fs_close_sync(fd as f64);
}

/// An agent of the test's own: its loop, timers and pool jobs belong to no
/// other test of this process.
struct OwnAgent(crate::agent::AgentId);

impl OwnAgent {
    fn enter() -> Self {
        let agent = crate::agent::enter_worker_agent();
        crate::feature_hooks::js_runtime_install_turnloop();
        Self(agent)
    }
}

impl Drop for OwnAgent {
    fn drop(&mut self) {
        crate::agent::retire_agent(self.0);
    }
}

/// What the request answered: `None` while it is in flight.
type Answer = std::rc::Rc<std::cell::RefCell<Option<Option<f64>>>>;

fn request(fd: i32, data_only: bool) -> Answer {
    let answer = Answer::default();
    let into = answer.clone();
    request_sync(fd, data_only, undefined(), move |_, error| {
        *into.borrow_mut() = Some(error);
    });
    answer
}

fn wait_for(answer: &Answer) {
    for _ in 0..1000 {
        if answer.borrow().is_some() {
            return;
        }
        crate::turnloop_pool::turn(10);
    }
    panic!("the sync was never delivered");
}

#[test]
fn a_requested_sync_runs_on_the_pool_and_survives_a_close() {
    let _global = crate::gc::global_side_table_test_lock();
    let _agent = OwnAgent::enter();
    for data_only in [false, true] {
        let (_dir, fd) = open_scratch();
        let before = crate::turnloop_pool::outstanding();
        let answer = request(fd, data_only);
        assert_eq!(crate::turnloop_pool::outstanding(), before + 1);
        assert!(answer.borrow().is_none(), "answered before the pool ran it");
        js_fs_close_sync(fd as f64);
        wait_for(&answer);
        assert!(answer.borrow().unwrap().is_none(), "the sync failed");
    }
}

#[test]
fn a_requested_sync_reports_the_injected_eio() {
    let _global = crate::gc::global_side_table_test_lock();
    let _agent = OwnAgent::enter();
    for (data_only, syscall) in [(false, "fsync"), (true, "fdatasync")] {
        let (_dir, fd) = open_scratch();
        inject(EIO);
        let answer = request(fd, data_only);
        wait_for(&answer);
        assert_eio(answer.borrow().unwrap().expect("must fail"), syscall);
        js_fs_close_sync(fd as f64);
    }
}
