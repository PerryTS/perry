//! What `util.inspect` prints of a `ReadableStream`.

use super::state::{rs_exists, with_rs, RsRef};
use super::{stream_id, ReadableState};
use perry_runtime::builtins::NativeInspect;
use perry_runtime::JSValue;

pub(crate) fn describe(value: f64) -> Option<NativeInspect> {
    rs_exists(RsRef(stream_id(value))).then_some(NativeInspect {
        name: "ReadableStream",
        // Node's method returns nothing past the limit, and that is printed.
        past_depth: Some("undefined"),
        fields,
    })
}

fn fields(value: f64, emit: &mut dyn FnMut(&str, f64)) {
    let state = with_rs(RsRef(stream_id(value)), |s| {
        let state = match s.state {
            // A buffered body is closed at birth, with its bytes still queued.
            ReadableState::Closed if s.chunks_empty() => "closed",
            ReadableState::Errored => "errored",
            _ => "readable",
        };
        (s.reader_handle().is_some(), state, s.is_byte_stream)
    });
    let Some((locked, state, is_byte_stream)) = state else {
        return;
    };
    let boolean = |b: bool| f64::from_bits(JSValue::bool(b).bits());
    emit("locked", boolean(locked));
    let state = perry_runtime::js_string_from_bytes(state.as_ptr(), state.len() as u32);
    emit("state", f64::from_bits(JSValue::string_ptr(state).bits()));
    emit("supportsBYOB", boolean(is_byte_stream));
}
