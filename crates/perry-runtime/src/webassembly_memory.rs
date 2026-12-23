//! `WebAssembly.Memory` objects over the host's linear memories.
//!
//! A Memory object owns the `ArrayBuffer` it last published. An instance's
//! context (`wasm_instance_state`) holds the Memory objects of the instance's
//! memory index space, imported and exported alike, so a memory has one
//! object under every name that reaches it.

use super::*;
use crate::object::{owned_state_bag, ObjectHeader};

/// The current bytes of a host memory, or `None` when the host cannot report
/// them.
fn live_span(handle: usize) -> Option<(*mut u8, usize)> {
    let mut len = 0usize;
    let data = unsafe { perry_wasm_host_memory_span(handle as *mut c_void, &mut len) };
    // A `BufferHeader` length is an i32-domain byte count; a wasm32 memory can
    // in principle exceed that, and the excess simply stays invisible to JS
    // rather than wrapping the header's length.
    let len = len.min(crate::object::shape_rule3::MAX_PLUS_FOUR_WORD as usize);
    (!data.is_null()).then_some((data, len))
}

/// The address of the `ArrayBuffer` a Memory object last published, or 0.
fn published_buffer(memory: *mut ObjectHeader) -> usize {
    // A fresh object's slot holds `undefined`, whose tag bits are no address.
    let buffer =
        unsafe { owned_state_bag::load(memory as usize, owned_state_bag::WASM_MEMORY_BUFFER) };
    let buffer = JSValue::from_bits(buffer.to_bits());
    if buffer.is_pointer() {
        buffer.as_pointer::<u8>() as usize
    } else {
        0
    }
}

/// Publish a fresh `ArrayBuffer` over `data[..len]`, the host's own linear
/// memory, as the object's `buffer`, and detach the previous one: a JS view
/// captured before a grow reports `byteLength === 0` instead of aliasing a
/// freed allocation.
fn publish(memory: *mut ObjectHeader, data: *mut u8, len: usize) {
    let _no_move = crate::gc::GcSuppressScope::new();
    let previous = published_buffer(memory);
    let buffer = crate::buffer::store::store_alloc(
        crate::gc::GC_TYPE_BUFFER_ARRAY_BUFFER,
        len as u32,
        crate::buffer::store::Init::Foreign(data),
    );
    assert!(!buffer.is_null(), "a foreign ArrayBuffer cell");
    unsafe {
        crate::buffer::store::bag_set(
            buffer as usize,
            crate::buffer::store::WASM_MEMORY_KEY,
            1.0,
            true,
        );
    }
    let value = crate::value::js_nanbox_pointer(buffer as i64);
    let memory = set_memory_buffer(memory, value);
    unsafe {
        owned_state_bag::store(memory as usize, owned_state_bag::WASM_MEMORY_BUFFER, value);
    }
    if previous != 0 {
        crate::buffer::detach_array_buffer(previous);
    }
}

/// Bring a Memory object's `buffer` in line with the live span. A linear
/// memory only grows, so an unchanged span means no grow. False when the host
/// cannot report the span.
fn publish_if_stale(memory: f64) -> bool {
    let memory = unbox_pointer(memory) as *mut ObjectHeader;
    let Some((data, len)) =
        crate::object::registered_extern_handle(memory as usize, b"memory").and_then(live_span)
    else {
        return false;
    };
    let buffer = published_buffer(memory);
    let current = buffer != 0
        && unsafe {
            crate::buffer::store::data(buffer) == data
                && crate::buffer::store::raw_length(buffer) as usize == len
        };
    if !current {
        publish(memory, data, len);
    }
    true
}

/// The Memory object of a host memory that has none yet.
pub(super) fn make_memory_object(external: *mut c_void, receiver: f64) -> f64 {
    let Some((data, len)) = live_span(external as usize) else {
        return nanbox_undefined();
    };
    let scope = crate::gc::RuntimeHandleScope::new();
    let born = scope.root_nanbox_f64(wrapper_birth(b"Memory", receiver));
    let _no_move = crate::gc::GcSuppressScope::new();
    let object = unbox_pointer(born.get_nanbox_f64()) as *mut ObjectHeader;
    crate::object::register_wasm_extern_wrapper(object as usize, b"memory", external as usize);
    publish(object, data, len);
    born.get_nanbox_f64()
}

/// The Memory object of the memory an instance exports as `name`, whose index
/// in the module's memory index space is `index`. An imported memory and one
/// already exported under another name are in the context at that index.
pub(super) fn export_memory(inst: *mut c_void, name: &[u8], index: usize, context: f64) -> f64 {
    if let Some(memory) = crate::wasm_instance_state::memory(context, index) {
        return memory;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let context = scope.root_nanbox_f64(context);
    let external =
        unsafe { perry_wasm_host_instance_export_extern(inst, name.as_ptr().cast(), name.len()) };
    let memory = scope.root_nanbox_f64(make_memory_object(external, nanbox_undefined()));
    if JSValue::from_bits(memory.get_nanbox_f64().to_bits()).is_pointer() {
        crate::wasm_instance_state::set_memory(
            context.get_nanbox_f64(),
            index,
            memory.get_nanbox_f64(),
        );
    }
    memory.get_nanbox_f64()
}

crate::perry_thread_local! {
    /// The host's growth count when the Memory objects were last in line.
    static SYNCED_GROWTHS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Bring the `buffer` of every Memory object in line with its linear memory.
/// Runs wherever JS can next observe a memory wasm may have grown: after an
/// exported call or an instantiation, while its frame is still active, and
/// before an imported call (wasm-bindgen glue reads `memory.buffer` there,
/// #9611). Only code an active call can reach has run since the last time, so
/// the memories are those of the active contexts and everything they link to.
/// Without a grow, which is the rule, this is one compare.
pub(super) fn sync_active_memories() {
    let growths = unsafe { perry_wasm_host_memory_growths() };
    if SYNCED_GROWTHS.with(std::cell::Cell::get) == growths {
        return;
    }
    let _no_move = crate::gc::GcSuppressScope::new();
    let active = ACTIVE_WASM_INSTANCES.with(|stack| {
        let stack = stack.borrow();
        stack
            .iter()
            .map(|frame| crate::value::js_nanbox_pointer(frame.context as i64))
            .collect()
    });
    let mut in_line = true;
    for context in crate::wasm_instance_state::reachable(active) {
        for index in 0..crate::wasm_instance_state::memory_count(context) {
            if let Some(memory) = crate::wasm_instance_state::memory(context, index) {
                in_line &= publish_if_stale(memory);
            }
        }
    }
    if in_line {
        SYNCED_GROWTHS.with(|synced| synced.set(growths));
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_webassembly_memory_new(initial: u32, maximum: u32, receiver: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(receiver);
    let external = unsafe { perry_wasm_host_memory_new(initial, maximum) };
    if external.is_null() {
        crate::exception::throw_core(wasm_error_from_host(
            b"RuntimeError",
            std::ptr::null_mut(),
            "WebAssembly.Memory(): allocation failed",
        ));
    }
    make_memory_object(external, receiver.get_nanbox_f64())
}

#[unsafe(no_mangle)]
pub extern "C" fn js_webassembly_memory_grow(memory_value: f64, delta: u32) -> f64 {
    if !JSValue::from_bits(memory_value.to_bits()).is_pointer() {
        return -1.0;
    }
    let object = unbox_pointer(memory_value) as *mut ObjectHeader;
    let Some(handle) = crate::object::registered_extern_handle(object as usize, b"memory") else {
        return -1.0;
    };
    let old_pages = unsafe { perry_wasm_host_memory_grow(handle as *mut c_void, delta) };
    if old_pages < 0 {
        return -1.0;
    }
    // Every successful grow, also one by zero pages, refreshes the buffer.
    if let Some((data, len)) = live_span(handle) {
        publish(object, data, len);
    }
    old_pages as f64
}
