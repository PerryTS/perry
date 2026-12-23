//! What `util.inspect` prints of a `ReadableStream`, `WritableStream` or
//! `TransformStream`.

use super::state::{rs_exists, with_rs, with_ts, with_ws, RsRef, TsRef, WsRef};
use super::{js_stream_handle_kind, stream_id, stream_value, ReadableState, WritableState};
use perry_runtime::builtins::NativeInspect;
use perry_runtime::JSValue;

pub(crate) fn describe(value: f64) -> Option<NativeInspect> {
    let id = stream_id(value);
    let (name, fields): (_, fn(f64, &mut dyn FnMut(&str, f64))) = if rs_exists(RsRef(id)) {
        ("ReadableStream", readable_fields)
    } else {
        // The others are registry handles; a heap object is none of them.
        perry_runtime::object::stream_handle_id(value)?;
        match js_stream_handle_kind(id) {
            2 => ("WritableStream", writable_fields),
            // `CompressionStream` and the like are transforms of another class.
            5 if with_ts(TsRef(id), |t| t.native.is_none())? => {
                ("TransformStream", transform_fields)
            }
            _ => return None,
        }
    };
    Some(NativeInspect {
        name,
        // Node's method returns nothing past the limit, and that is printed.
        past_depth: Some("undefined"),
        fields,
    })
}

fn boolean(value: bool) -> f64 {
    f64::from_bits(JSValue::bool(value).bits())
}

fn string(text: &str) -> f64 {
    let text = perry_runtime::js_string_from_bytes(text.as_ptr(), text.len() as u32);
    f64::from_bits(JSValue::string_ptr(text).bits())
}

fn writable_fields(value: f64, emit: &mut dyn FnMut(&str, f64)) {
    let state = with_ws(WsRef(stream_id(value)), |s| {
        let state = match s.state {
            // Node reports a close still waiting for its writes as writable.
            WritableState::Writable | WritableState::Closing => "writable",
            WritableState::Closed => "closed",
            WritableState::Errored => "errored",
        };
        (s.writer_handle.is_some(), state)
    });
    if let Some((locked, state)) = state {
        emit("locked", boolean(locked));
        emit("state", string(state));
    }
}

fn transform_fields(value: f64, emit: &mut dyn FnMut(&str, f64)) {
    let id = TsRef(stream_id(value));
    if let Some(readable) = with_ts(id, |t| t.readable_handle()) {
        emit("readable", stream_value(readable));
    }
    if let Some((writable, backpressure)) = with_ts(id, |t| (t.writable_handle, t.backpressure)) {
        emit("writable", stream_value(writable));
        emit("backpressure", boolean(backpressure));
    }
}

fn readable_fields(value: f64, emit: &mut dyn FnMut(&str, f64)) {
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
    emit("locked", boolean(locked));
    emit("state", string(state));
    emit("supportsBYOB", boolean(is_byte_stream));
}
