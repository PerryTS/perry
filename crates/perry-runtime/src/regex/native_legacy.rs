//! Constructor-owned legacy match state. No global roots or public carrier keys.
//! Capture zero remains the current constructor identity; capture one is private.
use super::{perex_api as api, perex_runtime::EngineError};
use crate::{
    closure::ClosureHeader,
    gc::{RuntimeHandle, RuntimeHandleScope},
    object::ObjectHeader,
};
use perex::{input::Position, span::Span, Budget};

pub(crate) const INPUT: u32 = 0;
pub(crate) const MATCH: u32 = 1;
pub(crate) const PAREN: u32 = 2;
pub(crate) const LEFT: u32 = 3;
pub(crate) const RIGHT: u32 = 4;
pub(crate) const CAPTURE1: u32 = 5;
// input, original subject, full pair, final capture pair, nine capture pairs.
// Spans are scalar UTF16 offsets; getters materialize only the requested text.
// This avoids copying the whole left/right context on every global match.
const FIELDS: u32 = 24;

fn empty() -> f64 {
    crate::value::js_nanbox_string(crate::string::js_string_from_bytes(b"".as_ptr(), 0) as i64)
}
fn set(holder: &RuntimeHandle<'_>, slot: u32, value: f64) {
    holder.with_mut_ptr::<ObjectHeader, _>(|holder| {
        crate::object::js_object_set_field(
            holder,
            slot,
            crate::value::JSValue::from_bits(value.to_bits()),
        )
    });
}
fn constructor_ptr(constructor: &RuntimeHandle<'_>) -> *mut ClosureHeader {
    crate::value::js_nanbox_get_pointer(constructor.get_nanbox_f64()) as *mut ClosureHeader
}
pub(crate) fn state(constructor: &RuntimeHandle<'_>) -> f64 {
    crate::closure::js_closure_get_capture_f64(constructor_ptr(constructor), 1)
}
pub(crate) fn initialize(constructor: &RuntimeHandle<'_>) {
    let scope = RuntimeHandleScope::new();
    let holder = scope.root_raw_mut_ptr(crate::object::js_object_alloc_null_proto(0, FIELDS));
    let empty = scope.root_nanbox_f64(empty());
    set(&holder, 0, empty.get_nanbox_f64());
    set(&holder, 1, empty.get_nanbox_f64());
    for i in 2..FIELDS {
        set(&holder, i, 0.0);
    }
    holder.with_mut_ptr::<ObjectHeader, _>(|holder| {
        crate::closure::js_closure_set_capture_f64(
            constructor_ptr(constructor),
            1,
            crate::value::js_nanbox_pointer(holder as i64),
        )
    });
}
pub(crate) fn get(constructor: &RuntimeHandle<'_>, slot: u32) -> f64 {
    let scope = RuntimeHandleScope::new();
    let holder = scope.root_raw_mut_ptr(
        crate::value::js_nanbox_get_pointer(state(constructor)) as *mut ObjectHeader
    );
    let read = |i| {
        f64::from_bits(
            holder
                .with_const_ptr::<ObjectHeader, _>(|holder| {
                    crate::object::js_object_get_field(holder, i)
                })
                .bits(),
        )
    };
    if slot == INPUT {
        return read(0);
    }
    let subject = scope.root_nanbox_f64(read(1));
    let input = scope.root_string_ptr(crate::value::js_get_string_pointer_unified(
        subject.get_nanbox_f64(),
    ) as *const crate::string::StringHeader);
    let length = input
        .with_const_ptr::<crate::string::StringHeader, _>(|p| unsafe { (*p).utf16_len as usize });
    let (start, end) = match slot {
        MATCH => (read(2) as usize, read(3) as usize),
        PAREN => (read(4) as usize, read(5) as usize),
        LEFT => (0, read(2) as usize),
        RIGHT => (read(3) as usize, length),
        CAPTURE1..=13 => {
            let pair = 6 + (slot - CAPTURE1) * 2;
            (read(pair) as usize, read(pair + 1) as usize)
        }
        _ => panic!("Invalid private legacy RegExp field"),
    };
    let span = Span::new(start, end).expect("Validated legacy capture span");
    let result = (|| {
        let subject = api::bind_heap_subject(input)?;
        api::caught(|| {
            super::perex_strings::copy_span_value_near(
                &subject,
                span,
                None,
                &mut Budget::new(api::WORK),
                api::OUTPUT_BYTES,
                api::QUANTUM,
                &mut super::perex_runtime::poll,
            )
        })?
    })();
    api::finish(result)
}
pub(crate) fn set_input(constructor: &RuntimeHandle<'_>, value: f64) {
    let scope = RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    // ToString may execute another RegExp. Resolve the current snapshot AFTER it.
    let text = scope.root_nanbox_f64(
        crate::object::global_this::host_string_intrinsics::to_string(value.get_nanbox_f64()),
    );
    let holder = scope.root_raw_mut_ptr(
        crate::value::js_nanbox_get_pointer(state(constructor)) as *mut ObjectHeader
    );
    set(&holder, INPUT, text.get_nanbox_f64());
}

/// Publish before the successful RegExpBuiltinExec lastIndex store, even when
/// that store throws. The scalar captures belong to the caller above its trap.
/// Only numeric spans and the original immutable subject are retained. Getters
/// use the existing bounded UTF16 span materializer when text is requested.
pub(crate) fn record(
    constructor: &RuntimeHandle<'_>,
    input: &RuntimeHandle<'_>,
    full: Span,
    captures: &[Option<Span>],
    _near: Option<Position>,
    _budget: &mut Budget,
    _poll: &mut impl FnMut() -> Result<(), EngineError>,
) -> Result<(), EngineError> {
    let scope = RuntimeHandleScope::new();
    let holder = scope.root_raw_mut_ptr(api::caught(|| {
        crate::object::js_object_alloc_null_proto(0, FIELDS)
    })?);
    let subject = input.with_const_ptr::<crate::string::StringHeader, _>(|p| {
        crate::value::js_nanbox_string(p as i64)
    });
    set(&holder, 0, subject);
    set(&holder, 1, subject);
    let last = captures
        .last()
        .copied()
        .flatten()
        .filter(|_| captures.len() > 1);
    for (slot, span) in [(2, Some(full)), (4, last)]
        .into_iter()
        .chain((0..9).map(|i| (6 + i as u32 * 2, captures.get(i + 1).copied().flatten())))
    {
        set(&holder, slot, span.map_or(0, |s| s.start()) as f64);
        set(&holder, slot + 1, span.map_or(0, |s| s.end()) as f64);
    }
    // All fields are valid before changing the sole private edge. JavaScript
    // cannot observe an intermediate snapshot, nor mutate its copied captures.
    holder.with_mut_ptr::<ObjectHeader, _>(|holder| {
        crate::closure::js_closure_set_capture_f64(
            constructor_ptr(constructor),
            1,
            crate::value::js_nanbox_pointer(holder as i64),
        )
    });
    Ok(())
}
