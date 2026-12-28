use super::*;
use perry_abi::component_host::{ASYNC_PENDING, WakeCallback};
static PRESERVE: AtomicBool = AtomicBool::new(false);
static COMPLETED: AtomicBool = AtomicBool::new(false);
unsafe extern "C" fn start(
    _: *mut c_void,
    request: *mut c_void,
    _: *const u8,
    _: usize,
    _: u64,
    _: u64,
    _: Option<WakeCallback>,
    _: u64,
    out: *mut Buffer,
) -> i32 {
    assert_eq!(
        DROPS.load(Ordering::Acquire),
        0,
        "the handoff retains its native accept owner"
    );
    (*request.cast::<Exchange>()).invoked = true;
    CALLS.fetch_add(1, Ordering::Relaxed);
    *out = Buffer::default();
    ASYNC_PENDING
}
unsafe extern "C" fn poll(
    _: *mut c_void,
    primary: u64,
    _: u64,
    _: Option<WakeCallback>,
    _: u64,
    out: *mut Buffer,
) -> i32 {
    *out = Buffer::default();
    if !COMPLETED.load(Ordering::Acquire) {
        return ASYNC_PENDING;
    }
    crate::gc::gc_collect_minor();
    if FAIL.load(Ordering::Acquire) {
        if PRESERVE.load(Ordering::Acquire) {
            reply(out, b"HTTP request denied");
            return perry_abi::component_host::HTTP_FAILURE;
        }
        let frame = &*(primary as usize as *const callback::Frame<'_>);
        frame.capture(crate::exception::test_caught(field(
            context::imports(frame.owner.get_nanbox_f64()),
            b"expected",
        )));
        reply(out, b"P3 primary failure");
        RELEASED_ERROR
    } else {
        reply(out, br#"{"returned":false}"#);
        OK
    }
}
static ASYNC_OPS: ComponentHostOps = ComponentHostOps {
    perry_component_http_handle_async_start: start,
    perry_component_host_call_async_poll: poll,
    ..OPS
};
struct Lease(*mut context::Context);
impl Drop for Lease {
    fn drop(&mut self) {
        unsafe { (*self.0).host = std::ptr::null_mut() }
    }
}
