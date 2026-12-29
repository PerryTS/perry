//! What `util.inspect` prints of a stream, a reader and a writer of the Web
//! Streams API.

use super::state::{
    ReaderRef, RsRef, TsRef, WriterRef, WsRef, rs_exists, with_reader, with_rs, with_ts,
    with_writer, with_ws,
};
use super::{
    Promise, ReadableState, TAG_UNDEFINED, WritableState, js_reader_closed, js_stream_handle_kind,
    js_writer_closed, js_writer_desired_size, js_writer_ready, objects, stream_id, stream_value,
};
use perry_runtime::builtins::NativeInspect;
use perry_runtime::gc::RuntimeHandleScope;
use perry_runtime::{JSValue, native_class_ids, object};

type Fields = fn(f64, &mut dyn FnMut(&str, f64));

pub(crate) fn describe(value: f64) -> Option<NativeInspect> {
    let id = stream_id(value);
    let (name, fields): (_, Fields) = if rs_exists(RsRef(id)) {
        ("ReadableStream", readable_fields)
    } else if perry_runtime::object::stream_handle_id(value).is_none() {
        // Any object of the heap comes here: its class id tells it.
        match objects::class_id_of(value) {
            native_class_ids::WEB_RS_DEFAULT_READER => {
                ("ReadableStreamDefaultReader", reader_fields)
            }
            native_class_ids::WEB_RS_BYOB_READER => ("ReadableStreamBYOBReader", reader_fields),
            object::CLASS_ID_COMPRESSION_STREAM => ("CompressionStream", |stream, emit| {
                own_fields(stream, &["readable", "writable"], emit)
            }),
            object::CLASS_ID_DECOMPRESSION_STREAM => ("DecompressionStream", |stream, emit| {
                own_fields(stream, &["readable", "writable"], emit)
            }),
            object::CLASS_ID_TEXT_ENCODER_STREAM => ("TextEncoderStream", |stream, emit| {
                own_fields(stream, &["encoding", "readable", "writable"], emit)
            }),
            object::CLASS_ID_TEXT_DECODER_STREAM => ("TextDecoderStream", |stream, emit| {
                let names = ["encoding", "fatal", "ignoreBOM", "readable", "writable"];
                own_fields(stream, &names, emit)
            }),
            _ => return None,
        }
    } else {
        match js_stream_handle_kind(id) {
            2 => ("WritableStream", writable_fields),
            4 => ("WritableStreamDefaultWriter", writer_fields),
            5 => ("TransformStream", transform_fields),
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

/// The transforms of another class keep their state in own properties.
fn own_fields(value: f64, names: &[&str], emit: &mut dyn FnMut(&str, f64)) {
    let scope = RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(value);
    for &name in names {
        let key = scope.root_nanbox_f64(string(name));
        // SAFETY: both are rooted.
        let field = unsafe {
            object::js_object_get_property_key(stream.get_nanbox_f64(), key.get_nanbox_f64())
        };
        emit(name, field);
    }
}

fn promise(promise: *mut Promise) -> f64 {
    perry_runtime::value::js_nanbox_pointer(promise as i64)
}

fn reader_fields(value: f64, emit: &mut dyn FnMut(&str, f64)) {
    let scope = RuntimeHandleScope::new();
    let reader = scope.root_nanbox_f64(value);
    let state = || {
        with_reader(ReaderRef::from_value(reader.get_nanbox_f64()), |r| {
            (r.locked.then_some(RsRef(r.stream_handle)), r.is_byob)
        })
    };
    let Some((stream, is_byob)) = state() else {
        return;
    };
    let requests = stream.and_then(|stream| {
        with_rs(stream, |s| {
            if is_byob {
                s.byob_extents.len()
            } else {
                s.read_request_count() as usize
            }
        })
    });
    let stream = stream.map_or(f64::from_bits(TAG_UNDEFINED), RsRef::value);
    emit("stream", stream);
    let name = if is_byob {
        "readIntoRequests"
    } else {
        "readRequests"
    };
    emit(name, requests.unwrap_or(0) as f64);
    // SAFETY: `reader` is a rooted reader.
    emit(
        "close",
        promise(unsafe { js_reader_closed(reader.get_nanbox_f64()) }),
    );
}

/// As Node, which reads the writer's own properties: `desiredSize` throws once
/// the writer released its stream.
fn writer_fields(value: f64, emit: &mut dyn FnMut(&str, f64)) {
    let stream = with_writer(WriterRef(stream_id(value)), |w| {
        w.locked.then(|| WsRef(w.stream_handle).value())
    });
    emit(
        "stream",
        stream.flatten().unwrap_or(f64::from_bits(TAG_UNDEFINED)),
    );
    // SAFETY: `value` is a writer, which is no heap object and does not move.
    unsafe {
        emit("close", promise(js_writer_closed(value)));
        emit("ready", promise(js_writer_ready(value)));
        emit("desiredSize", js_writer_desired_size(value));
    }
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
            WritableState::Writable => "writable",
            WritableState::Erroring => "erroring",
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
            // A buffered body stays readable until a read finds its end.
            ReadableState::Closed if s.chunks_empty() && (s.disturbed || !s.is_buffered) => {
                "closed"
            }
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
