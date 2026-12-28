//! A `fetch` whose body is a stream: the engine sends a body whole, so the
//! request is dispatched once the stream has ended.

use super::abort_bridge::with_uploads;
use super::*;
use perry_runtime::closure::{ClosureHeader, js_closure_alloc, js_closure_set_capture_f64};
use perry_runtime::gc::{RuntimeHandle, RuntimeHandleScope};

struct Upload {
    inputs: request_handle::FetchInputs,
    /// Value bits of the body's stream: a network source is cancelled once
    /// nothing reaches its stream.
    stream: u64,
    /// Value bits of the AbortSignal, 0 for none.
    signal: u64,
    /// The fetch's pinned cross-thread promise.
    promise: usize,
}

#[derive(Default)]
pub(super) struct Uploads {
    next: u64,
    active: HashMap<u64, Upload>,
}

impl Uploads {
    // IDs travel through a JS number in the failure continuation.
    fn issue(&mut self) -> u64 {
        loop {
            self.next = (self.next + 1) & ((1 << 53) - 1);
            if !self.active.contains_key(&self.next) {
                return self.next;
            }
        }
    }

    pub(super) fn visit<V: gc::FetchRootVisitor>(&mut self, visitor: &mut V) {
        for upload in self.active.values_mut() {
            visitor.visit_nanbox_u64_slot(&mut upload.stream);
            if upload.signal != 0 {
                visitor.visit_nanbox_u64_slot(&mut upload.signal);
            }
        }
    }
}

fn take(id: u64) -> Option<Upload> {
    with_uploads(|uploads| uploads.active.remove(&id))
}

pub(super) fn start(
    stream: crate::streams::RsRef,
    inputs: request_handle::FetchInputs,
    signal: Option<&RuntimeHandle<'_>>,
    promise: usize,
) {
    gc::ensure_gc_registered();
    let scope = RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream.value());
    let id = with_uploads(Uploads::issue);
    let failed = scope.root_raw_mut_ptr(js_closure_alloc(
        perry_runtime::fn_info!(upload_failed, 1; with_declared(1)),
        1,
    ));
    failed.with_mut_ptr(|failed| js_closure_set_capture_f64(failed, 0, id as f64));
    let read = scope.root_raw_mut_ptr(perry_runtime::js_promise_new());
    read.with_mut_ptr(|read| {
        failed.with_const_ptr(|failed| {
            perry_runtime::promise::js_promise_then(read, std::ptr::null(), failed)
        })
    });
    let signal = signal.map_or(0, |signal| {
        signal.with_mut_ptr(|signal: *mut u8| JSValue::pointer(signal).bits())
    });
    let upload = Upload {
        inputs,
        stream: stream.get_nanbox_u64(),
        signal,
        promise,
    };
    with_uploads(|uploads| uploads.active.insert(id, upload));
    let stream = crate::streams::RsRef::from_value(stream.get_nanbox_f64());
    read.with_mut_ptr(|read| unsafe {
        crate::streams::collect_body(
            stream,
            read,
            id.to_string(),
            crate::streams::upload_chunk,
            send,
        )
    });
}

/// The stream ended: send its bytes. An aborted fetch is no longer here.
fn send(body: Vec<u8>, id: String) -> Result<f64, f64> {
    if let Some(mut upload) = id.parse().ok().and_then(take) {
        upload.inputs.body = Some(body);
        let scope = RuntimeHandleScope::new();
        let signal = JSValue::from_bits(upload.signal);
        let signal = (upload.signal != 0)
            .then(|| scope.root_raw_mut_ptr(signal.as_pointer::<u8>().cast_mut()));
        turnloop_bridge::dispatch_inputs(upload.inputs, signal.as_ref(), upload.promise);
    }
    Ok(f64::from_bits(TAG_UNDEFINED))
}

extern "C" fn upload_failed(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
    reason: f64,
) -> f64 {
    let id = perry_runtime::closure::js_closure_get_capture_f64(closure, 0) as u64;
    if let Some(upload) = take(id) {
        let scope = RuntimeHandleScope::new();
        let reason = scope.root_nanbox_f64(reason);
        unsafe { crate::streams::cancel_body(crate::streams::RsRef::from_bits(upload.stream)) };
        let error = transport_error::fetch_failed_bits(reason.get_nanbox_f64());
        queue_promise_resolution(upload.promise, false, error);
    }
    f64::from_bits(TAG_UNDEFINED)
}

/// Reject the fetches of `signal` whose body is still being read.
pub(super) fn abort(signal: *mut perry_runtime::ObjectHeader, reason: u64) {
    let signal = JSValue::pointer(signal.cast()).bits();
    let aborted: Vec<u64> = with_uploads(|uploads| {
        let of_signal = uploads
            .active
            .iter()
            .filter(|(_, upload)| upload.signal == signal);
        of_signal.map(|(id, _)| *id).collect()
    });
    for upload in aborted.into_iter().filter_map(take) {
        crate::streams::discard_body(crate::streams::RsRef::from_bits(upload.stream));
        queue_promise_resolution(upload.promise, false, reason);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The signal of a fetch still reading its body is a GC root, and its abort
    /// ends only the fetches bound to it.
    #[test]
    fn an_abort_ends_only_the_uploads_of_its_signal() {
        crate::test_runtime::initialize();
        let scope = RuntimeHandleScope::new();
        let signals =
            [0, 1].map(|_| scope.root_raw_mut_ptr(perry_runtime::object::js_object_alloc(0, 0)));
        let undefined = f64::from_bits(TAG_UNDEFINED);
        let stream = scope.root_nanbox_f64(unsafe {
            crate::streams::js_readable_stream_new(undefined, undefined, undefined, 1.0)
        });
        let source = || crate::streams::RsRef::from_value(stream.get_nanbox_f64());
        let read = scope.root_raw_mut_ptr(perry_runtime::js_promise_new());
        read.with_mut_ptr(|read| unsafe {
            crate::streams::collect_body(
                source(),
                read,
                String::new(),
                crate::streams::upload_chunk,
                send,
            );
            crate::streams::native_enqueue(source(), b"before");
        });
        assert_eq!(crate::streams::collected_len(source()), Some(6));
        let ids = [(1 << 40, &signals[0]), ((1 << 40) + 1, &signals[1])];
        for (id, signal) in ids {
            let upload = Upload {
                inputs: request_handle::FetchInputs {
                    url: String::new(),
                    method: String::new(),
                    body: None,
                    body_stream: None,
                    custom_headers: Vec::new(),
                    redirect: FetchRedirectMode::Follow,
                },
                stream: stream.get_nanbox_u64(),
                signal: signal.with_mut_ptr(|signal: *mut u8| JSValue::pointer(signal).bits()),
                promise: perry_runtime::js_promise_new_cross_thread() as usize,
            };
            with_uploads(|uploads| uploads.active.insert(id, upload));
        }
        let bits =
            |i: usize| signals[i].with_mut_ptr(|signal: *mut u8| JSValue::pointer(signal).bits());
        let mut roots = Vec::new();
        gc::scan_fetch_roots(&mut |value| roots.push(value.to_bits()));
        assert!(roots.contains(&bits(0)) && roots.contains(&bits(1)));

        abort(signals[0].get_raw_mut_ptr(), TAG_UNDEFINED);
        assert!(take(ids[0].0).is_none(), "the aborted fetch is gone");
        assert!(take(ids[1].0).is_some(), "another signal's fetch goes on");
        unsafe { crate::streams::native_enqueue(source(), b"after") };
        assert_eq!(
            crate::streams::collected_len(source()),
            Some(0),
            "an aborted fetch keeps no bytes of its body"
        );
    }
}
