//! `read()` consumes the buffer in place: taking a chunk, or part of one,
//! copies neither the chunks behind it nor the rest of the head.
use super::rooted_values::ELEMENTS_COPIED;
use super::*;
use crate::gc::RuntimeHandleScope;

const CHUNKS: usize = 256;

fn readable(object_mode: bool, chunk: &[u8]) -> f64 {
    let scope = RuntimeHandleScope::new();
    let arr = scope.root_nanbox_f64(box_pointer(
        crate::array::js_array_alloc(0).cast_const().cast(),
    ));
    for _ in 0..CHUNKS {
        let buffer = scope.root_nanbox_f64(buffer_value_from_bytes(chunk));
        let arr_ptr = raw_ptr_from_value(arr.get_nanbox_f64()) as *mut crate::array::ArrayHeader;
        let grown = crate::array::js_array_push_f64(arr_ptr, buffer.get_nanbox_f64());
        arr.set_nanbox_f64(box_pointer(grown.cast_const().cast()));
    }
    let opts = scope.root_raw_mut_ptr(crate::object::js_object_alloc(0, 1));
    js_object_set_field_by_name(
        opts.get_raw_mut_ptr(),
        hidden_key(b"objectMode"),
        f64::from_bits(if object_mode { TAG_TRUE } else { TAG_FALSE }),
    );
    js_node_stream_readable_from_options(arr.get_nanbox_f64(), opts.with_const_ptr(box_pointer))
}

fn bytes_of(value: f64) -> Vec<u8> {
    let mut bytes = Vec::new();
    append_chunk_bytes(value, &mut bytes, 0);
    bytes
}

fn data_address(value: f64) -> usize {
    crate::buffer::bytes::no_gc(|scope| {
        crate::buffer::bytes::bytes(value, scope).map(|bytes| bytes.as_ptr() as usize)
    })
    .expect("a buffer")
}

fn head(stream: f64) -> f64 {
    let chunks = readable_hidden_chunks(stream).expect("chunks");
    crate::array::js_array_get_f64(raw_ptr_from_value(chunks) as *const _, 0)
}

/// Elements copied by `reads` reads of `size`, after one that may copy.
fn copied_by_reads(object_mode: bool, size: f64, reads: usize, expected: &[u8]) -> usize {
    let scope = RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(readable(object_mode, b"abcdefgh"));
    let handle = || raw_ptr_from_value(stream.get_nanbox_f64()) as i64;
    js_node_stream_method_read(handle(), size);
    let before = ELEMENTS_COPIED.with(|copied| copied.get());
    for i in 0..reads {
        let got = js_node_stream_method_read(handle(), size);
        if i % 2 == 1 {
            assert_eq!(bytes_of(got), expected);
        }
    }
    ELEMENTS_COPIED.with(|copied| copied.get()) - before
}

#[test]
fn object_mode_read_copies_no_buffered_chunk() {
    let undefined = f64::from_bits(TAG_UNDEFINED);
    assert_eq!(copied_by_reads(true, undefined, 100, b"abcdefgh"), 0);
}

#[test]
fn sized_read_copies_no_buffered_chunk() {
    assert_eq!(copied_by_reads(false, 8.0, 100, b"abcdefgh"), 0);
    assert_eq!(copied_by_reads(false, 4.0, 101, b"abcd"), 0);
}

#[test]
fn default_read_copies_no_buffered_chunk() {
    let undefined = f64::from_bits(TAG_UNDEFINED);
    assert_eq!(copied_by_reads(false, undefined, 100, b"abcdefgh"), 0);
}

#[test]
fn partial_read_leaves_a_view_of_the_head() {
    let scope = RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(readable(false, b"abcdefgh"));
    let read =
        |size| js_node_stream_method_read(raw_ptr_from_value(stream.get_nanbox_f64()) as i64, size);
    // The first read takes the chunk from the source.
    read(2.0);
    let start = data_address(head(stream.get_nanbox_f64())) - 2;
    for offset in [4, 6] {
        read(2.0);
        let rest = head(stream.get_nanbox_f64());
        assert_eq!(bytes_of(rest), b"abcdefgh"[offset..]);
        assert_eq!(data_address(rest), start + offset);
    }
}
