//! Which chunks and states the steps of [`super::steps`] take, and that a step
//! keeps its stream while its own `_write` collects.
use super::*;
use crate::gc::RuntimeHandleScope;
use std::cell::Cell;

const UNDEFINED: f64 = f64::from_bits(TAG_UNDEFINED);

thread_local! {
    static WRITES: Cell<u32> = const { Cell::new(0) };
}

fn options(object_mode: bool, write: Option<*const crate::closure::JsFunctionInfo>) -> f64 {
    let scope = RuntimeHandleScope::new();
    let opts = scope.root_raw_mut_ptr(crate::object::js_object_alloc(0, 2));
    if object_mode {
        let on = f64::from_bits(TAG_TRUE);
        js_object_set_field_by_name(opts.get_raw_mut_ptr(), hidden_key(b"objectMode"), on);
    }
    if let Some(info) = write {
        let write = scope.root_nanbox_f64(box_pointer(js_closure_alloc(info, 0) as *const u8));
        let write = write.get_nanbox_f64();
        js_object_set_field_by_name(opts.get_raw_mut_ptr(), hidden_key(b"write"), write);
    }
    opts.with_const_ptr(box_pointer)
}

/// `(state.length, state.writing, state.sync)` of the writable side.
fn writable(stream: f64) -> (f64, bool, bool) {
    (
        writable_length(stream),
        writable_writing(stream),
        write_state::writable_sync(stream),
    )
}

fn write(stream: f64, chunk: f64) -> Option<u64> {
    let scope = RuntimeHandleScope::new();
    let (stream, chunk) = (scope.root_nanbox_f64(stream), scope.root_nanbox_f64(chunk));
    steps::write(&stream, &chunk).map(f64::to_bits)
}

#[test]
fn a_step_counts_an_object_as_one_and_a_buffer_as_its_bytes() {
    for (object_mode, units) in [(true, 1.0), (false, 8.0)] {
        let scope = RuntimeHandleScope::new();
        let stream = js_node_stream_passthrough_new(options(object_mode, None));
        let stream = scope.root_nanbox_f64(stream);
        let s = || stream.get_nanbox_f64();
        let chunk = || buffer_value_from_bytes(b"abcdefgh");
        assert_eq!(write(s(), chunk()), Some(TAG_TRUE));
        assert_eq!(read_more::buffered(s()), units);
        assert_eq!(writable(s()), (0.0, false, false));
        assert_eq!(steps::push(s(), chunk()).map(f64::to_bits), Some(TAG_TRUE));
        assert_eq!(read_more::buffered(s()), 2.0 * units);
        assert_eq!(pending_readable_chunk_count(s()), 2);
    }
}

#[test]
fn a_step_leaves_other_chunks_and_states_alone() {
    let scope = RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(js_node_stream_passthrough_new(options(false, None)));
    let s = || stream.get_nanbox_f64();
    let bytes = || buffer_value_from_bytes(b"abcdefgh");
    // A stream of bytes converts text, drops an empty chunk, ends with `null`
    // and refuses the rest.
    let empty = scope.root_nanbox_f64(buffer_value_from_bytes(b""));
    for chunk in [
        string_value(b"text"),
        empty.get_nanbox_f64(),
        f64::from_bits(TAG_NULL),
        UNDEFINED,
        7.0,
    ] {
        assert_eq!(write(s(), chunk), None);
        assert!(steps::push(s(), chunk).is_none());
    }
    let corked = |on| set_writable_corked_count(s(), on);
    corked(1.0);
    assert_eq!(write(s(), bytes()), None);
    corked(0.0);
    for state in [
        Slot::WritableWriting,
        Slot::WritableEnded,
        Slot::TransformEndPending,
        Slot::ConstructPending,
        Slot::Destroyed,
    ] {
        set_hidden_value(s(), state, f64::from_bits(TAG_TRUE));
        assert_eq!(write(s(), bytes()), None, "{state:?}");
        set_hidden_value(s(), state, f64::from_bits(TAG_FALSE));
    }
    for state in [Slot::Ended, Slot::Destroyed, Slot::ConstructPending] {
        set_hidden_value(s(), state, f64::from_bits(TAG_TRUE));
        assert!(steps::push(s(), bytes()).is_none(), "{state:?}");
        set_hidden_value(s(), state, f64::from_bits(TAG_FALSE));
    }
    assert_eq!(writable_length(s()), 0.0);
    assert_eq!(read_more::buffered(s()), 0.0);
    assert_eq!(write(s(), bytes()), Some(TAG_TRUE));
}

/// `write(chunk, encoding, done)`: a full collection, then `done()`.
extern "C" fn collecting_write(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    _chunk: f64,
    _encoding: f64,
    done: f64,
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let done = scope.root_nanbox_f64(done);
    crate::pheap::scan::test_force_scan();
    crate::gc::js_gc_collect();
    WRITES.with(|writes| writes.set(writes.get() + 1));
    unsafe {
        let plain = crate::closure::plain_call_receiver();
        crate::closure::js_native_call_value(done.get_nanbox_f64(), plain, std::ptr::null(), 0)
    }
}

#[test]
fn a_write_keeps_its_stream_while_the_sink_collects() {
    crate::gc::initialize_runtime_fixture();
    let scope = RuntimeHandleScope::new();
    let info = crate::fn_info!(collecting_write, 3; with_declared(3));
    let stream = js_node_stream_writable_new(options(false, Some(info)));
    let stream = scope.root_nanbox_f64(stream);
    for writes in 1..=3 {
        let chunk = scope.root_nanbox_f64(buffer_value_from_bytes(b"abcdefgh"));
        let answer = steps::write(&stream, &chunk).map(f64::to_bits);
        assert_eq!(
            WRITES.with(Cell::get),
            writes,
            "the sink must have collected"
        );
        assert_eq!(answer, Some(TAG_TRUE));
        assert_eq!(writable(stream.get_nanbox_f64()), (0.0, false, false));
    }
}

thread_local! {
    static GETS: Cell<u32> = const { Cell::new(0) };
}

extern "C" fn allocating_get(_closure: *const ClosureHeader, _this: crate::closure::JsThis) -> f64 {
    GETS.with(|gets| gets.set(gets.get() + 1));
    buffer_value_from_bytes(b"from the getter")
}

/// A PassThrough of objects that flows, with three chunks in its lists.
fn flowing_with_three() -> f64 {
    let scope = RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(js_node_stream_passthrough_new(options(true, None)));
    for _ in 0..3 {
        let chunk = buffer_value_from_bytes(b"abcdefgh");
        assert!(steps::push(stream.get_nanbox_f64(), chunk).is_some());
    }
    set_hidden_value(
        stream.get_nanbox_f64(),
        Slot::ReadableFlowing,
        f64::from_bits(TAG_TRUE),
    );
    stream.get_nanbox_f64()
}

fn takes_a_turn(stream: &crate::gc::RuntimeHandle<'_>) -> bool {
    let scope = RuntimeHandleScope::new();
    let chunk = scope.root_nanbox_f64(UNDEFINED);
    matches!(
        steps::flow(stream, &chunk, false, |_| false),
        steps::Turn::Done
    )
}

/// `Object.defineProperty(readable._readableState.buffer, 0, { get })`.
#[test]
fn a_flow_leaves_a_list_with_an_accessor_to_the_general_turn() {
    let scope = RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(flowing_with_three());
    let s = || stream.get_nanbox_f64();
    assert!(takes_a_turn(&stream));
    assert_eq!(read_more::buffered(s()), 2.0);

    let get = js_closure_alloc(crate::fn_info!(allocating_get, 0), 0) as *const u8;
    let get = box_pointer(get).to_bits();
    let list = raw_ptr_from_value(readable_hidden_chunks(s()).expect("a list of chunks"));
    let accessor = crate::object::AccessorDescriptor { get, set: 0 };
    crate::object::set_accessor_descriptor(list, "0".to_string(), accessor);
    assert!(!takes_a_turn(&stream));
    assert_eq!(GETS.with(Cell::get), 0, "a step runs no getter");
    assert_eq!(pending_readable_chunk_count(s()), 2);
    assert_eq!(read_more::buffered(s()), 2.0);
}

/// An index of `Array.prototype` shows through every list.
#[test]
fn a_flow_leaves_lists_under_an_indexed_prototype_to_the_general_turn() {
    crate::gc::initialize_runtime_fixture();
    let _no_collection = crate::gc::GcSuppressScope::new();
    crate::object::js_get_global_this();
    let scope = RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(flowing_with_three());
    assert!(takes_a_turn(&stream));
    let prototype = crate::array::array_prototype_addr() as *mut crate::array::ArrayHeader;
    // The runtime's own definition: a compiled program is refused this add.
    crate::object::own_override::as_builtin_definition(|| {
        crate::array::js_array_set_f64_extend(prototype, 7, 1.0);
    });
    assert!(crate::array::array_iteration_is_exotic(
        crate::array::js_array_alloc(0)
    ));
    assert!(!takes_a_turn(&stream));
    assert_eq!(pending_readable_chunk_count(stream.get_nanbox_f64()), 2);
    flush_pending_readable_chunks(stream.get_nanbox_f64());
    assert_eq!(pending_readable_chunk_count(stream.get_nanbox_f64()), 0);
    assert_eq!(read_more::buffered(stream.get_nanbox_f64()), 0.0);
}
