//! R-STDOUT-WRITE-UNBORN: the callee read answers the builtin from structure
//! and births nothing; any written `write` (own, or on the prototype the
//! stream links) is the ordinary read's.

use super::super::{
    js_process_stdout, process_stdio_prototype_bits, string_key, STDOUT_STREAM_SINGLETON,
};
use super::{js_process_stdout_write_callee, stdout_write_is_builtin};

const HOLE: u64 = crate::value::TAG_HOLE;

fn stdout_born() -> bool {
    STDOUT_STREAM_SINGLETON.with(|slot| *slot.borrow()) != 0
}

/// Each case runs on its own thread: the stream singleton is per thread.
fn fresh<F: FnOnce() + Send + 'static>(case: F) {
    std::thread::spawn(case).join().expect("case passes");
}

#[test]
fn an_unborn_stream_reads_the_builtin_write_without_a_birth() {
    fresh(|| {
        assert!(!stdout_born());
        assert!(stdout_write_is_builtin());
        assert_eq!(js_process_stdout_write_callee().to_bits(), HOLE);
        assert!(!stdout_born(), "the callee read births nothing");
    });
}

#[test]
fn a_born_stream_reads_the_builtin_write_from_its_chain() {
    fresh(|| {
        let _ = js_process_stdout();
        assert!(stdout_born());
        assert!(stdout_write_is_builtin());
        assert_eq!(js_process_stdout_write_callee().to_bits(), HOLE);
    });
}

#[test]
fn an_own_write_on_the_born_stream_is_the_read() {
    fresh(|| {
        let stream = js_process_stdout();
        let obj = crate::value::js_nanbox_get_pointer(stream) as *mut crate::object::ObjectHeader;
        crate::object::js_object_set_field_by_name(obj, string_key(b"write"), 7.0);
        assert!(!stdout_write_is_builtin());
        assert_eq!(js_process_stdout_write_callee(), 7.0);
    });
}

#[test]
fn a_written_prototype_write_is_the_read_of_an_unborn_stream() {
    if crate::tty::is_tty_fd(1) {
        return; // the tty prototype is the link then; the case is the stdio one
    }
    fresh(|| {
        let proto = process_stdio_prototype_bits();
        let proto = (proto & crate::value::POINTER_MASK) as *mut crate::object::ObjectHeader;
        crate::object::js_object_set_field_by_name(proto, string_key(b"write"), 9.0);
        assert!(!stdout_born());
        assert!(!stdout_write_is_builtin());
        assert_eq!(js_process_stdout_write_callee(), 9.0);
        assert!(stdout_born(), "the ordinary read births the stream");
    });
}
