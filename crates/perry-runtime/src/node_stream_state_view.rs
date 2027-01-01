//! node:stream — live `_readableState` / `_writableState` views (#11197).
//!
//! Node gives every Readable a `ReadableState` and every Writable a
//! `WritableState`, and real stream code reads and writes them directly:
//! undici's `BodyReadable` runs `this._readableState.dataEmitted = false` in
//! its constructor and reads `endEmitted` / `closeEmitted` / `ended` /
//! `destroyed` / `errored` / `encoding` / `length` / `buffer` as live state.
//!
//! Public data fields are own properties on the state's validated birth
//! shape. Private flags remain in the stream's existing traced state record.
//! A state's traced native_state edge names its stream; no hidden string key
//! affects reflection or JSON. Prototype accessors project the private flags.
use super::*;
use crate::gc::{RuntimeHandle, RuntimeHandleScope};
use crate::object::runtime_layouts::{READABLE_STATE_PROTO, WRITABLE_STATE_PROTO};
use crate::object::{AccessorDescriptor, ObjectHeader, PropertyAttrs};
use std::cell::{Cell, RefCell};

pub(super) const STREAM_CLOSE_EMITTED_KEY: Slot = Slot::CloseEmitted;

const READABLE_KIND: usize = 0;
const WRITABLE_KIND: usize = 1;

type PairWriter = for<'scope> unsafe fn(
    &dyn Fn() -> crate::gc::RuntimeHandle<'scope>,
    &dyn Fn() -> crate::gc::RuntimeHandle<'scope>,
    &dyn Fn(AccessorDescriptor, PropertyAttrs, &dyn Fn(*mut ObjectHeader)),
);

/// `ReadableState.prototype` accessors, in Node's prototype order where it
/// has them. An accessor's closure captures its ordinal.
#[derive(Clone, Copy)]
#[repr(u8)]
enum ReadableField {
    ObjectMode,
    PipesCount,
    Flowing,
    Ended,
    EndEmitted,
    ReadableListening,
    ResumeScheduled,
    ErrorEmitted,
    EmitClose,
    AutoDestroy,
    Destroyed,
    Closed,
    CloseEmitted,
    DataEmitted,
    Errored,
    Encoding,
    ReadingMore,
}

const READABLE_FIELDS: &[(&str, ReadableField, PairWriter)] = &[
    (
        "objectMode",
        ReadableField::ObjectMode,
        READABLE_STATE_PROTO::A0::with_rooted_pair,
    ),
    (
        "pipesCount",
        ReadableField::PipesCount,
        READABLE_STATE_PROTO::A1::with_rooted_pair,
    ),
    (
        "flowing",
        ReadableField::Flowing,
        READABLE_STATE_PROTO::A2::with_rooted_pair,
    ),
    (
        "ended",
        ReadableField::Ended,
        READABLE_STATE_PROTO::A3::with_rooted_pair,
    ),
    (
        "endEmitted",
        ReadableField::EndEmitted,
        READABLE_STATE_PROTO::A4::with_rooted_pair,
    ),
    (
        "readableListening",
        ReadableField::ReadableListening,
        READABLE_STATE_PROTO::A5::with_rooted_pair,
    ),
    (
        "resumeScheduled",
        ReadableField::ResumeScheduled,
        READABLE_STATE_PROTO::A6::with_rooted_pair,
    ),
    (
        "errorEmitted",
        ReadableField::ErrorEmitted,
        READABLE_STATE_PROTO::A7::with_rooted_pair,
    ),
    (
        "emitClose",
        ReadableField::EmitClose,
        READABLE_STATE_PROTO::A8::with_rooted_pair,
    ),
    (
        "autoDestroy",
        ReadableField::AutoDestroy,
        READABLE_STATE_PROTO::A9::with_rooted_pair,
    ),
    (
        "destroyed",
        ReadableField::Destroyed,
        READABLE_STATE_PROTO::A10::with_rooted_pair,
    ),
    (
        "closed",
        ReadableField::Closed,
        READABLE_STATE_PROTO::A11::with_rooted_pair,
    ),
    (
        "closeEmitted",
        ReadableField::CloseEmitted,
        READABLE_STATE_PROTO::A12::with_rooted_pair,
    ),
    (
        "dataEmitted",
        ReadableField::DataEmitted,
        READABLE_STATE_PROTO::A13::with_rooted_pair,
    ),
    (
        "errored",
        ReadableField::Errored,
        READABLE_STATE_PROTO::A14::with_rooted_pair,
    ),
    (
        "encoding",
        ReadableField::Encoding,
        READABLE_STATE_PROTO::A15::with_rooted_pair,
    ),
    (
        "readingMore",
        ReadableField::ReadingMore,
        READABLE_STATE_PROTO::A60::with_rooted_pair,
    ),
];

/// `WritableState.prototype` accessors.
#[derive(Clone, Copy)]
#[repr(u8)]
enum WritableField {
    ObjectMode,
    FinalCalled,
    NeedDrain,
    Ending,
    Ended,
    Finished,
    Destroyed,
    DecodeStrings,
    ErrorEmitted,
    EmitClose,
    AutoDestroy,
    Closed,
    CloseEmitted,
    Errored,
    DefaultEncoding,
    Writable,
}

const WRITABLE_FIELDS: &[(&str, WritableField, PairWriter)] = &[
    (
        "objectMode",
        WritableField::ObjectMode,
        WRITABLE_STATE_PROTO::A0::with_rooted_pair,
    ),
    (
        "finalCalled",
        WritableField::FinalCalled,
        WRITABLE_STATE_PROTO::A16::with_rooted_pair,
    ),
    (
        "needDrain",
        WritableField::NeedDrain,
        WRITABLE_STATE_PROTO::A17::with_rooted_pair,
    ),
    (
        "ending",
        WritableField::Ending,
        WRITABLE_STATE_PROTO::A18::with_rooted_pair,
    ),
    (
        "ended",
        WritableField::Ended,
        WRITABLE_STATE_PROTO::A3::with_rooted_pair,
    ),
    (
        "finished",
        WritableField::Finished,
        WRITABLE_STATE_PROTO::A19::with_rooted_pair,
    ),
    (
        "destroyed",
        WritableField::Destroyed,
        WRITABLE_STATE_PROTO::A10::with_rooted_pair,
    ),
    (
        "decodeStrings",
        WritableField::DecodeStrings,
        WRITABLE_STATE_PROTO::A20::with_rooted_pair,
    ),
    (
        "errorEmitted",
        WritableField::ErrorEmitted,
        WRITABLE_STATE_PROTO::A7::with_rooted_pair,
    ),
    (
        "emitClose",
        WritableField::EmitClose,
        WRITABLE_STATE_PROTO::A8::with_rooted_pair,
    ),
    (
        "autoDestroy",
        WritableField::AutoDestroy,
        WRITABLE_STATE_PROTO::A9::with_rooted_pair,
    ),
    (
        "closed",
        WritableField::Closed,
        WRITABLE_STATE_PROTO::A11::with_rooted_pair,
    ),
    (
        "closeEmitted",
        WritableField::CloseEmitted,
        WRITABLE_STATE_PROTO::A12::with_rooted_pair,
    ),
    (
        "errored",
        WritableField::Errored,
        WRITABLE_STATE_PROTO::A14::with_rooted_pair,
    ),
    (
        "defaultEncoding",
        WritableField::DefaultEncoding,
        WRITABLE_STATE_PROTO::A21::with_rooted_pair,
    ),
    (
        "writable",
        WritableField::Writable,
        WRITABLE_STATE_PROTO::A22::with_rooted_pair,
    ),
];

crate::perry_thread_local! {
    /// NaN-boxed `ReadableState` / `WritableState` prototypes (0 = not built).
    // Keep stream TLS resolver records separate from unrelated merged globals.
    static STATE_PROTOS: RefCell<[u64; 2]> = const { RefCell::new([0, 0]) };
    static STATE_PROTO_SCANNER_REGISTERED: Cell<bool> = const { Cell::new(false) };
}

fn state_proto_root_scanner(visitor: &mut crate::gc::RuntimeRootVisitor<'_>) {
    STATE_PROTOS.with(|protos| {
        for slot in protos.borrow_mut().iter_mut() {
            if *slot != 0 {
                visitor.visit_nanbox_u64_slot(slot);
            }
        }
    });
}

fn ensure_state_proto_scanner() {
    STATE_PROTO_SCANNER_REGISTERED.with(|registered| {
        if !registered.get() {
            crate::gc::gc_register_mutable_root_scanner_named(
                "node_stream_state_protos",
                state_proto_root_scanner,
            );
            registered.set(true);
        }
    });
}

fn bool_bits(value: bool) -> f64 {
    f64::from_bits(if value { TAG_TRUE } else { TAG_FALSE })
}

/// The stream a state view belongs to, from the accessor's receiver.
fn view_owner(this: crate::closure::JsThis) -> Option<f64> {
    state_owner(object_ptr_from_value(this.as_f64())?)
}

/// The stream a state view `obj` belongs to (its traced native_state edge).
pub(super) fn state_owner(obj: *mut ObjectHeader) -> Option<f64> {
    // A1_UNPROVEN: record-first: stream object layout word (kind-A/B question for S0f).
    let meta = unsafe { crate::meta_read!(crate::meta_obj_runtime_born!(obj as *mut _)) };
    if meta.is_null() {
        return None;
    }
    let owner = unsafe { (*meta).native_state };
    crate::native_payload::is_payload_state_word(owner).then_some(f64::from_bits(owner))
}

/// Make `stream` the owner of the state view `obj`, which has a meta record.
pub(super) fn set_state_owner(obj: *mut ObjectHeader, stream: f64) {
    let owner = stream.to_bits();
    // The existing MetaOnly visitor traces every pointer-tagged native_state.
    unsafe {
        // A1_UNPROVEN: record-first: stream object layout word (kind-A/B question for S0f).
        let meta = crate::meta_read!(crate::meta_obj_runtime_born!(obj as *mut _));
        crate::gc::satb_pre_store(std::ptr::addr_of!((*meta).native_state));
        (*meta).native_state = owner;
        crate::gc::runtime_write_barrier_slot(
            meta as usize,
            std::ptr::addr_of_mut!((*meta).native_state) as usize,
            owner,
        );
    }
}

/// Whether `state` is the state view of `stream`.
pub(super) fn is_view_of(state: f64, stream: f64) -> bool {
    object_ptr_from_value(state)
        .and_then(state_owner)
        .is_some_and(|owner| owner.to_bits() == stream.to_bits())
}

fn hidden_array_or_empty(stream: f64, key: impl StateKey) -> f64 {
    match get_hidden_value(stream, key) {
        Some(value) if is_array_like_value(value) => value,
        _ => box_pointer(crate::array::js_array_alloc(0) as *const u8),
    }
}

fn array_len_value(value: f64) -> f64 {
    if !is_array_like_value(value) {
        return 0.0;
    }
    crate::array::js_array_length(raw_ptr_from_value(value) as *const crate::array::ArrayHeader)
        as f64
}

fn readable_field(stream: f64, field: &str) -> f64 {
    match field {
        "objectMode" => bool_bits(readable_object_mode(stream)),
        "highWaterMark" => {
            get_hidden_value(stream, hidden_hwm_key()).unwrap_or_else(|| default_hwm(false))
        }
        "buffer" => hidden_array_or_empty(stream, hidden_chunks_key()),
        "bufferIndex" => 0.0,
        "length" => get_hidden_value(stream, hidden_buffered_key()).unwrap_or(0.0),
        "pipes" => hidden_array_or_empty(stream, hidden_stream_pipes_key()),
        "pipesCount" => array_len_value(hidden_array_or_empty(stream, hidden_stream_pipes_key())),
        "flowing" => super::readable_from_iterator::reported_flowing(stream),
        // `ended` is "EOF was pushed"; `readableEnded` is the readable side's
        // own flag (a Duplex's writable `end()` must not set it).
        "ended" => bool_bits(has_truthy_hidden(stream, Slot::ReadableEnded)),
        "endEmitted" => bool_bits(has_truthy_hidden(stream, hidden_end_emitted_key())),
        "readableListening" => bool_bits(
            stream_listener_count_for_event(stream, literal_string_value(b"readable")) > 0,
        ),
        "resumeScheduled" => bool_bits(has_truthy_hidden(
            stream,
            hidden_readable_resume_scheduled_key(),
        )),
        "readingMore" => bool_bits(has_truthy_hidden(stream, Slot::ReadableReadingMore)),
        _ => common_field(stream, field),
    }
}

fn writable_field(stream: f64, field: &str) -> f64 {
    match field {
        "writable" => super::state_record::read_slot(stream, Slot::WritableOption)
            .unwrap_or(f64::from_bits(TAG_UNDEFINED)),
        "objectMode" => bool_bits(has_truthy_hidden(stream, hidden_writable_object_mode_key())),
        "highWaterMark" => {
            get_hidden_value(stream, StateData::WritableHwm).unwrap_or_else(|| default_hwm(false))
        }
        "length" => writable_length(stream),
        "corked" => writable_corked_count(stream),
        "finalCalled" => bool_bits(has_truthy_hidden(
            stream,
            hidden_writable_final_invoked_key(),
        )),
        "needDrain" => bool_bits(writable_need_drain(stream)),
        "ending" | "ended" => bool_bits(has_truthy_hidden(stream, Slot::WritableEnded)),
        "finished" => bool_bits(has_truthy_hidden(stream, hidden_finish_emitted_key())),
        "decodeStrings" => get_hidden_value(stream, hidden_writable_decode_strings_key())
            .unwrap_or_else(|| bool_bits(true)),
        "defaultEncoding" => get_hidden_value(stream, hidden_writable_default_encoding_key())
            .unwrap_or_else(|| literal_string_value(b"utf8")),
        "destroyed" => bool_bits(writable_destroyed(stream)),
        "closed" => bool_bits(has_truthy_hidden(stream, Slot::Closed)),
        "closeEmitted" => bool_bits(has_truthy_hidden(stream, STREAM_CLOSE_EMITTED_KEY)),
        "errored" => writable_errored_value(stream).unwrap_or(f64::from_bits(TAG_NULL)),
        "errorEmitted" => bool_bits(get_hidden_value(stream, hidden_error_key()).is_some()),
        _ => common_field(stream, field),
    }
}

/// Fields both states have. Perry keeps one copy for the two sides, as Node
/// keeps them in sync, until the readable side is given another state.
fn common_field(stream: f64, field: &str) -> f64 {
    match field {
        "destroyed" => bool_bits(stream_destroyed(stream)),
        "closed" => bool_bits(readable_side_flag(stream, Slot::Closed)),
        "closeEmitted" => bool_bits(readable_side_flag(stream, STREAM_CLOSE_EMITTED_KEY)),
        "errored" => errored_value(stream).unwrap_or(f64::from_bits(TAG_NULL)),
        "errorEmitted" => bool_bits(readable_hidden_error(stream).is_some()),
        "emitClose" => bool_bits(stream_emit_close_enabled(stream)),
        "autoDestroy" => bool_bits(stream_auto_destroy_enabled(stream)),
        // One flag with `readableDidRead` / `isDisturbed()`, as in Node.
        "dataEmitted" => bool_bits(has_truthy_hidden(stream, hidden_disturbed_key())),
        "encoding" => readable_encoding_value(stream),
        _ => f64::from_bits(TAG_UNDEFINED),
    }
}

fn field_name(kind: usize, ordinal: usize) -> Option<&'static str> {
    if kind == READABLE_KIND {
        READABLE_FIELDS.get(ordinal).map(|(name, _, _)| *name)
    } else {
        WRITABLE_FIELDS.get(ordinal).map(|(name, _, _)| *name)
    }
}

fn captured_field(closure: *const ClosureHeader, kind: usize) -> Option<&'static str> {
    if closure.is_null() {
        return None;
    }
    let ordinal = js_closure_get_capture_f64(closure, 0);
    if !(0.0..64.0).contains(&ordinal) {
        return None;
    }
    field_name(kind, ordinal as usize)
}

fn state_get(kind: usize, closure: *const ClosureHeader, this: crate::closure::JsThis) -> f64 {
    let Some(field) = captured_field(closure, kind) else {
        return f64::from_bits(TAG_UNDEFINED);
    };
    let Some(stream) = view_owner(this) else {
        return f64::from_bits(TAG_UNDEFINED);
    };
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    if kind == READABLE_KIND {
        readable_field(stream.get_nanbox_f64(), field)
    } else {
        writable_field(stream.get_nanbox_f64(), field)
    }
}

extern "C" fn readable_state_get(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    state_get(READABLE_KIND, closure, this)
}

extern "C" fn writable_state_get(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    state_get(WRITABLE_KIND, closure, this)
}

/// Only `ReadableState.dataEmitted` (the disturbed flag), `readingMore` and
/// `destroyed` write; every other state setter accepts and drops the value.
extern "C" fn readable_state_set(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    if captured_field(closure, READABLE_KIND) == Some("dataEmitted")
        && let Some(stream) = view_owner(this)
    {
        let scope = crate::gc::RuntimeHandleScope::new();
        let stream = scope.root_nanbox_f64(stream);
        let emitted = crate::value::js_is_truthy(value) != 0;
        let key = hidden_disturbed_key();
        set_hidden_value(stream.get_nanbox_f64(), key, bool_bits(emitted));
        set_visible_readable_did_read(stream.get_nanbox_f64(), emitted);
    }
    // node's setter: the kReadingMore bit takes the value's truthiness.
    if captured_field(closure, READABLE_KIND) == Some("readingMore")
        && let Some(stream) = view_owner(this)
    {
        let on = crate::value::js_is_truthy(value) != 0;
        set_hidden_value(stream, Slot::ReadableReadingMore, bool_bits(on));
    }
    if captured_field(closure, READABLE_KIND) == Some("destroyed")
        && let Some(stream) = view_owner(this)
    {
        let on = crate::value::js_is_truthy(value) != 0;
        super::state_record::set_state_destroyed(stream, on);
    }
    f64::from_bits(TAG_UNDEFINED)
}

extern "C" fn writable_state_set(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    _value: f64,
) -> f64 {
    f64::from_bits(TAG_UNDEFINED)
}

/// Build (once per thread) the prototype for `kind`, returning it NaN-boxed.
fn state_proto(kind: usize) -> f64 {
    let cached = STATE_PROTOS.with(|protos| protos.borrow()[kind]);
    if cached != 0 {
        return f64::from_bits(cached);
    }
    ensure_state_proto_scanner();
    let proto_obj = if kind == READABLE_KIND {
        unsafe {
            crate::realm_decl! { birth crate::object::layout_desc::alloc_layout_prototype(crate::object::runtime_layouts::READABLE_STATE_PROTO::desc(), 0); realm { "%ReadableStatePrototype%", members = layout; } }
        }
    } else {
        unsafe {
            crate::realm_decl! { birth crate::object::layout_desc::perry_alloc_layout(crate::object::runtime_layouts::WRITABLE_STATE_PROTO::desc()); realm { "%WritableStatePrototype%", members = layout; } }
        }
    };
    let fields: Vec<(&str, u8, PairWriter)> = if kind == READABLE_KIND {
        READABLE_FIELDS
            .iter()
            .map(|(n, f, write)| (*n, *f as u8, *write))
            .collect()
    } else {
        WRITABLE_FIELDS
            .iter()
            .map(|(n, f, write)| (*n, *f as u8, *write))
            .collect()
    };
    let proto_bits = crate::value::js_nanbox_pointer(proto_obj as i64).to_bits();
    // Publish before the accessor installs allocate: from here on the cache
    // slot is the root, and every use below re-reads it.
    STATE_PROTOS.with(|protos| protos.borrow_mut()[kind] = proto_bits);
    let current_proto = || {
        let bits = STATE_PROTOS.with(|protos| protos.borrow()[kind]);
        (bits & crate::value::POINTER_MASK) as *mut ObjectHeader
    };
    for (name, ordinal, write) in fields.iter().copied() {
        let scope = crate::gc::RuntimeHandleScope::new();
        let id = ordinal as f64;
        let (get_info, set_info) = if kind == READABLE_KIND {
            (
                crate::fn_info!(#[realm(realm_decl! { "%ReadableStatePrototype%.objectMode.<get>", provider = closure, capture = enum_property(ReadableField), effects = { returns(prim(bool)) }; "%ReadableStatePrototype%.pipesCount.<get>", provider = closure, capture = enum_property(ReadableField), effects = { returns(prim(num)) }; "%ReadableStatePrototype%.flowing.<get>", provider = closure, capture = enum_property(ReadableField), effects = { returns(islot(islot(this, stream), ReadableFlowing) | prim(bool | null)) }; "%ReadableStatePrototype%.ended.<get>", provider = closure, capture = enum_property(ReadableField), effects = { returns(prim(bool)) }; "%ReadableStatePrototype%.endEmitted.<get>", provider = closure, capture = enum_property(ReadableField), effects = { returns(prim(bool)) }; "%ReadableStatePrototype%.readableListening.<get>", provider = closure, capture = enum_property(ReadableField), effects = { returns(prim(bool)) }; "%ReadableStatePrototype%.resumeScheduled.<get>", provider = closure, capture = enum_property(ReadableField), effects = { returns(prim(bool)) }; "%ReadableStatePrototype%.errorEmitted.<get>", provider = closure, capture = enum_property(ReadableField), effects = { returns(prim(bool)) }; "%ReadableStatePrototype%.emitClose.<get>", provider = closure, capture = enum_property(ReadableField), effects = { returns(prim(bool)) }; "%ReadableStatePrototype%.autoDestroy.<get>", provider = closure, capture = enum_property(ReadableField), effects = { returns(prim(bool)) }; "%ReadableStatePrototype%.destroyed.<get>", provider = closure, capture = enum_property(ReadableField), effects = { returns(prim(bool)) }; "%ReadableStatePrototype%.closed.<get>", provider = closure, capture = enum_property(ReadableField), effects = { returns(prim(bool)) }; "%ReadableStatePrototype%.closeEmitted.<get>", provider = closure, capture = enum_property(ReadableField), effects = { returns(prim(bool)) }; "%ReadableStatePrototype%.dataEmitted.<get>", provider = closure, capture = enum_property(ReadableField), effects = { returns(prim(bool)) }; "%ReadableStatePrototype%.errored.<get>", provider = closure, capture = enum_property(ReadableField); "%ReadableStatePrototype%.encoding.<get>", provider = closure, capture = enum_property(ReadableField), effects = { returns(prim(str | null)) }; "%ReadableStatePrototype%.readingMore.<get>", provider = closure, capture = enum_property(ReadableField), effects = { returns(prim(bool)) }; })] export crate::node_stream::state_view::readable_state_get, 0; with_declared(0), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
                crate::fn_info!(#[realm(realm_decl! { "%ReadableStatePrototype%.objectMode.<set>", provider = closure, capture = enum_property(ReadableField), effects = { returns(prim(undefined)) }; "%ReadableStatePrototype%.flowing.<set>", provider = closure, capture = enum_property(ReadableField), effects = { returns(prim(undefined)) }; "%ReadableStatePrototype%.ended.<set>", provider = closure, capture = enum_property(ReadableField), effects = { returns(prim(undefined)) }; "%ReadableStatePrototype%.endEmitted.<set>", provider = closure, capture = enum_property(ReadableField), effects = { returns(prim(undefined)) }; "%ReadableStatePrototype%.readableListening.<set>", provider = closure, capture = enum_property(ReadableField), effects = { returns(prim(undefined)) }; "%ReadableStatePrototype%.resumeScheduled.<set>", provider = closure, capture = enum_property(ReadableField), effects = { returns(prim(undefined)) }; "%ReadableStatePrototype%.errorEmitted.<set>", provider = closure, capture = enum_property(ReadableField), effects = { returns(prim(undefined)) }; "%ReadableStatePrototype%.emitClose.<set>", provider = closure, capture = enum_property(ReadableField), effects = { returns(prim(undefined)) }; "%ReadableStatePrototype%.autoDestroy.<set>", provider = closure, capture = enum_property(ReadableField), effects = { returns(prim(undefined)) }; "%ReadableStatePrototype%.destroyed.<set>", provider = closure, capture = enum_property(ReadableField), effects = { returns(prim(undefined)) }; "%ReadableStatePrototype%.closed.<set>", provider = closure, capture = enum_property(ReadableField), effects = { returns(prim(undefined)) }; "%ReadableStatePrototype%.closeEmitted.<set>", provider = closure, capture = enum_property(ReadableField), effects = { returns(prim(undefined)) }; "%ReadableStatePrototype%.dataEmitted.<set>", provider = closure, capture = enum_property(ReadableField), effects = { returns(prim(undefined)) }; "%ReadableStatePrototype%.errored.<set>", provider = closure, capture = enum_property(ReadableField), effects = { returns(prim(undefined)) }; "%ReadableStatePrototype%.encoding.<set>", provider = closure, capture = enum_property(ReadableField), effects = { returns(prim(undefined)) }; "%ReadableStatePrototype%.readingMore.<set>", provider = closure, capture = enum_property(ReadableField), effects = { returns(prim(undefined)) }; })] export crate::node_stream::state_view::readable_state_set, 1; with_declared(1), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
            )
        } else {
            (
                crate::fn_info!(#[realm(realm_decl! { "%WritableStatePrototype%.objectMode.<get>", provider = closure, capture = enum_property(WritableField), effects = { returns(prim(bool)) }; "%WritableStatePrototype%.finalCalled.<get>", provider = closure, capture = enum_property(WritableField), effects = { returns(prim(bool)) }; "%WritableStatePrototype%.needDrain.<get>", provider = closure, capture = enum_property(WritableField), effects = { returns(prim(bool)) }; "%WritableStatePrototype%.ending.<get>", provider = closure, capture = enum_property(WritableField), effects = { returns(prim(bool)) }; "%WritableStatePrototype%.ended.<get>", provider = closure, capture = enum_property(WritableField), effects = { returns(prim(bool)) }; "%WritableStatePrototype%.finished.<get>", provider = closure, capture = enum_property(WritableField), effects = { returns(prim(bool)) }; "%WritableStatePrototype%.destroyed.<get>", provider = closure, capture = enum_property(WritableField), effects = { returns(prim(bool)) }; "%WritableStatePrototype%.decodeStrings.<get>", provider = closure, capture = enum_property(WritableField), effects = { returns(prim(bool)) }; "%WritableStatePrototype%.errorEmitted.<get>", provider = closure, capture = enum_property(WritableField), effects = { returns(prim(bool)) }; "%WritableStatePrototype%.emitClose.<get>", provider = closure, capture = enum_property(WritableField), effects = { returns(prim(bool)) }; "%WritableStatePrototype%.autoDestroy.<get>", provider = closure, capture = enum_property(WritableField), effects = { returns(prim(bool)) }; "%WritableStatePrototype%.closed.<get>", provider = closure, capture = enum_property(WritableField), effects = { returns(prim(bool)) }; "%WritableStatePrototype%.closeEmitted.<get>", provider = closure, capture = enum_property(WritableField), effects = { returns(prim(bool)) }; "%WritableStatePrototype%.errored.<get>", provider = closure, capture = enum_property(WritableField); "%WritableStatePrototype%.defaultEncoding.<get>", provider = closure, capture = enum_property(WritableField), effects = { returns(prim(str)) }; "%WritableStatePrototype%.writable.<get>", provider = closure, capture = enum_property(WritableField), effects = { returns(prim(bool | undefined)) }; })] export crate::node_stream::state_view::writable_state_get, 0; with_declared(0), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
                crate::fn_info!(#[realm(realm_decl! { "%WritableStatePrototype%.objectMode.<set>", provider = closure, capture = enum_property(WritableField), effects = { returns(prim(undefined)) }; "%WritableStatePrototype%.finalCalled.<set>", provider = closure, capture = enum_property(WritableField), effects = { returns(prim(undefined)) }; "%WritableStatePrototype%.needDrain.<set>", provider = closure, capture = enum_property(WritableField), effects = { returns(prim(undefined)) }; "%WritableStatePrototype%.ending.<set>", provider = closure, capture = enum_property(WritableField), effects = { returns(prim(undefined)) }; "%WritableStatePrototype%.ended.<set>", provider = closure, capture = enum_property(WritableField), effects = { returns(prim(undefined)) }; "%WritableStatePrototype%.finished.<set>", provider = closure, capture = enum_property(WritableField), effects = { returns(prim(undefined)) }; "%WritableStatePrototype%.destroyed.<set>", provider = closure, capture = enum_property(WritableField), effects = { returns(prim(undefined)) }; "%WritableStatePrototype%.decodeStrings.<set>", provider = closure, capture = enum_property(WritableField), effects = { returns(prim(undefined)) }; "%WritableStatePrototype%.errorEmitted.<set>", provider = closure, capture = enum_property(WritableField), effects = { returns(prim(undefined)) }; "%WritableStatePrototype%.emitClose.<set>", provider = closure, capture = enum_property(WritableField), effects = { returns(prim(undefined)) }; "%WritableStatePrototype%.autoDestroy.<set>", provider = closure, capture = enum_property(WritableField), effects = { returns(prim(undefined)) }; "%WritableStatePrototype%.closed.<set>", provider = closure, capture = enum_property(WritableField), effects = { returns(prim(undefined)) }; "%WritableStatePrototype%.closeEmitted.<set>", provider = closure, capture = enum_property(WritableField), effects = { returns(prim(undefined)) }; "%WritableStatePrototype%.errored.<set>", provider = closure, capture = enum_property(WritableField), effects = { returns(prim(undefined)) }; "%WritableStatePrototype%.defaultEncoding.<set>", provider = closure, capture = enum_property(WritableField), effects = { returns(prim(undefined)) }; "%WritableStatePrototype%.writable.<set>", provider = closure, capture = enum_property(WritableField), effects = { returns(prim(undefined)) }; })] export crate::node_stream::state_view::writable_state_set, 1; with_declared(1), with_flags(crate::closure::FN_NON_CONSTRUCTOR)),
            )
        };
        let capture = |info| {
            let closure = scope.root_raw_mut_ptr(js_closure_alloc(info, 1));
            closure.with_mut_ptr(|p| js_closure_set_capture_f64(p, 0, id));
            closure
        };
        unsafe {
            write(
                &|| capture(get_info),
                &|| capture(set_info),
                &|descriptor, attrs, install| {
                    if kind == READABLE_KIND {
                        install(current_proto());
                    } else {
                        crate::object::descriptor_state::with_fresh_accessor_property(
                            current_proto() as usize,
                            name.as_bytes(),
                            &descriptor,
                            attrs,
                            |_| install(current_proto()),
                        );
                    }
                },
            );
        }
    }
    let proto = f64::from_bits(STATE_PROTOS.with(|protos| protos.borrow()[kind]));
    // Built: the READABLE_STATE / WRITABLE_STATE layouts name this prototype.
    // `%ReadableStatePrototype%` keeps its declared layout (every accessor
    // slot filled in place) and is sealed with its serial: from here on every
    // write to it sets its shadow bit, so its unshadowed layout word proves
    // its accessors are the runtime's (`native_instance_layout::sealed_chain`,
    // [`set_reading_more_on_sealed_state`]). `%WritableStatePrototype%` is
    // named only.
    let proto_obj = crate::value::js_nanbox_get_pointer(proto) as *mut crate::object::ObjectHeader;
    unsafe {
        if kind == READABLE_KIND {
            crate::object::runtime_layouts::NodePrototype::of(
                crate::object::runtime_layouts::READABLE_STATE_PROTO::desc(),
            )
            .seal(
                proto_obj,
                crate::closure::shape::INTRINSIC_SERIAL_READABLE_STATE,
            );
        } else {
            crate::object::builtin_proto::name_runtime_prototype(
                proto_obj,
                crate::closure::shape::INTRINSIC_SERIAL_WRITABLE_STATE,
            );
        }
    }
    proto
}

/// `state.readingMore = value` when that `[[Set]]` is exactly
/// `%ReadableStatePrototype%`'s `readingMore` setter: `state` is on the
/// READABLE_STATE layout word itself (node's own data fields, no own
/// `readingMore`, no added key, no shadow bit) and its prototype chain is the
/// sealed, unwritten `%ReadableStatePrototype%` chain to a pristine
/// `%Object.prototype%`. Then the setter's action runs with `this = state`
/// (the owner stream's kReadingMore bit takes `ToBoolean(value)`) and the
/// answer is true. False changes nothing; the caller makes the ordinary
/// `[[Set]]`.
pub(crate) fn set_reading_more_on_sealed_state(state: f64, value: f64) -> bool {
    let Some(obj) = object_ptr_from_value(state) else {
        return false;
    };
    if !is_sealed_readable_state(obj) {
        return false;
    }
    if let Some(stream) = state_owner(obj) {
        let on = crate::value::js_is_truthy(value) != 0;
        set_hidden_value(stream, Slot::ReadableReadingMore, bool_bits(on));
    }
    true
}

/// `obj`, a live ordinary object, is a `_readableState` with no key but its own
/// data fields, and its prototypes are as the runtime made them.
pub(super) fn is_sealed_readable_state(obj: *mut ObjectHeader) -> bool {
    let word = crate::object::runtime_layouts::READABLE_STATE::WORD;
    // SAFETY: a live ordinary object; its word matched the layout, so the
    // layout was born and naming its descriptor defines nothing.
    unsafe {
        (*obj).parent_class_id == word
            && crate::object::native_instance_layout::sealed_chain(
                f64::from_bits(crate::object::shapes::object_prototype_word(obj)),
                crate::object::runtime_layouts::READABLE_STATE::desc(),
            )
    }
}

/// Internal reads use the very shape that birthed the public state. A changed
/// descriptor, deletion, key addition or replacement stops this proof; the
/// caller then performs the same ordinary Get through its existing read site.
/// Each side reads its declared layout id directly (a GC leaf: no call).
#[inline]
pub(super) fn read_birth_data(obj: *const ObjectHeader, data: StateData) -> Option<f64> {
    let index = birth_slot(obj, data)?;
    // This declared family has all its public data slots inline.
    let bits = unsafe {
        // A1_UNPROVEN: record-first: no proof of the object form at this slot read (kind-A/B question for S0f).
        let fields =
            crate::meta_slots_of!(crate::meta_obj_runtime_born!(obj as *mut _)) as *const u64;
        *fields.add(index)
    };
    Some(f64::from_bits(bits))
}

/// Store `data` under the same proof, when the state is not frozen either.
/// False changes nothing; the caller makes the ordinary Set.
#[inline]
pub(super) fn write_birth_data(obj: *mut ObjectHeader, data: StateData, value: f64) -> bool {
    let Some(index) = birth_slot(obj, data) else {
        return false;
    };
    // SAFETY: the caller validated this live ordinary state receiver, and the
    // layout has the slot inline.
    unsafe {
        let header = crate::gc::header_from_trusted_user_ptr(obj.cast());
        if (*header)._reserved & crate::gc::OBJ_FLAG_FROZEN != 0 {
            return false;
        }
        crate::object::store_object_field_slot(obj, index, value.to_bits());
    }
    true
}

/// The inline slot of `data` on the birth shape.
#[inline(always)]
pub(super) const fn data_slot(data: StateData) -> usize {
    use crate::object::runtime_layouts::{READABLE_STATE as read, WRITABLE_STATE as write};
    use crate::object::slot_value::LayoutKey;
    (match data {
        StateData::ReadableHwm => read::ATOM_0::SLOT,
        StateData::ReadableChunks => read::ATOM_1::SLOT,
        StateData::ReadableBuffered => read::ATOM_3::SLOT,
        StateData::Pipes => read::ATOM_4::SLOT,
        StateData::WritableHwm => write::ATOM_0::SLOT,
        StateData::WritableLength => write::ATOM_3::SLOT,
        StateData::WritableCorked => write::ATOM_6::SLOT,
        StateData::WritableWriteLen => write::ATOM_8::SLOT,
    }) as usize
}

/// The inline slot of `data` in a state on its birth shape.
#[inline]
fn birth_slot(obj: *const ObjectHeader, data: StateData) -> Option<usize> {
    let index = data_slot(data);
    // Identity is the layout's fixed word: a program that reaches no stream
    // defines neither state descriptor, and naming one is a birth.
    let word = if data.readable() {
        crate::object::runtime_layouts::READABLE_STATE::WORD
    } else {
        crate::object::runtime_layouts::WRITABLE_STATE::WORD
    };
    // SAFETY: the caller validated this live ordinary state receiver.
    (unsafe { (*obj).parent_class_id } == word).then_some(index)
}

/// `state.highWaterMark` of a `_readableState` still on its birth shape.
pub(crate) fn birth_high_water_mark(state: f64) -> Option<f64> {
    let obj = crate::object::field_get_set::runtime_read_site::object_receiver(state)?;
    read_birth_data(obj, StateData::ReadableHwm)
}

/// Node's own data properties are the state shape. Its owner is a traced
/// native_state edge, so reflection needs no hidden-key filter.
fn install_state_view(stream: f64, kind: usize, property: crate::runtime_state_key::NamedStateKey) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let view = new_state_view(stream.get_nanbox_f64(), kind);
    super::constructors::birth::stream_birth_field!(stream.get_nanbox_f64(), property, view);
}

/// Request birth still holds the record's inputs, rooted across view allocation.
pub(super) fn new_readable_state_view<'scope>(
    scope: &'scope RuntimeHandleScope,
    stream: &RuntimeHandle<'_>,
    hwm: f64,
    pipes: &RuntimeHandle<'_>,
    buffer: &RuntimeHandle<'_>,
) -> RuntimeHandle<'scope> {
    let view = allocate_state_view(scope, stream, READABLE_KIND);
    fill_readable_view(&view, hwm, pipes.get_nanbox_f64(), buffer.get_nanbox_f64());
    super::state_record::hold_readable_state(stream.get_nanbox_f64(), view.get_nanbox_f64());
    view
}

fn allocate_state_view<'scope>(
    scope: &'scope RuntimeHandleScope,
    stream: &RuntimeHandle<'_>,
    kind: usize,
) -> RuntimeHandle<'scope> {
    // Materialize the shared prototype identity before the newborn escapes.
    let _proto = scope.root_nanbox_f64(state_proto(kind));
    let desc = if kind == READABLE_KIND {
        crate::object::runtime_layouts::READABLE_STATE::desc()
    } else {
        crate::object::runtime_layouts::WRITABLE_STATE::desc()
    };
    let view = scope.root_nanbox_f64(box_pointer(unsafe {
        crate::object::layout_desc::perry_alloc_layout(desc).cast()
    }));
    let obj = object_ptr_from_value(view.get_nanbox_f64()).unwrap();
    unsafe {
        crate::object::object_meta_ensure(
            crate::meta_obj_runtime_born!(obj),
            crate::object::MetaReason::RuntimeHandle,
        )
    };
    let obj = object_ptr_from_value(view.get_nanbox_f64()).unwrap();
    set_state_owner(obj, stream.get_nanbox_f64());
    view
}

fn fill_readable_view(view: &RuntimeHandle<'_>, hwm: f64, pipes: f64, buffer: f64) {
    use crate::object::runtime_layouts::READABLE_STATE as read;
    use crate::object::slot_value::{LayoutKey, Num, Obj, SlotValue, Untyped};

    fn field<K: LayoutKey>(value: K::Value) -> (u32, u64) {
        (K::SLOT, value.bits().to_bits())
    }

    let obj = object_ptr_from_value(view.get_nanbox_f64()).unwrap();
    for (slot, bits) in [
        field::<read::ATOM_0>(Num(hwm)),
        field::<read::ATOM_1>(Obj::of(buffer)),
        field::<read::ATOM_2>(Num(0.0)),
        field::<read::ATOM_3>(Num(0.0)),
        field::<read::ATOM_31>(Untyped(f64::from_bits(TAG_NULL))),
        field::<read::ATOM_32>(Untyped(f64::from_bits(TAG_NULL))),
        field::<read::ATOM_33>(Untyped(f64::from_bits(TAG_NULL))),
        field::<read::ATOM_4>(Untyped(pipes)),
        field::<read::ATOM_5>(Untyped(f64::from_bits(TAG_NULL))),
    ] {
        // SAFETY: the unpublished READABLE_STATE has all declared slots
        // inline and live. No store can grow it or run a program hook.
        unsafe { crate::object::store_object_field_slot(obj, slot as usize, bits) }
    }
}

fn new_state_view(stream: f64, kind: usize) -> f64 {
    use crate::object::runtime_layouts::WRITABLE_STATE as write;
    use crate::object::slot_value::{Num, Untyped, init_key};
    let scope = RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let view = allocate_state_view(&scope, &stream, kind);
    if kind == READABLE_KIND {
        super::state_record::hold_readable_state(stream.get_nanbox_f64(), view.get_nanbox_f64());
        // The words the constructor stored; nothing after this one can collect.
        let buffer = super::state_record::constructor_data(
            stream.get_nanbox_f64(),
            StateData::ReadableChunks,
        )
        .unwrap_or_else(|| box_pointer(crate::array::js_array_alloc(0).cast()));
        let hwm =
            super::state_record::constructor_data(stream.get_nanbox_f64(), StateData::ReadableHwm)
                .unwrap_or(default_hwm(false));
        let pipes =
            super::state_record::constructor_data(stream.get_nanbox_f64(), StateData::Pipes)
                .unwrap_or(f64::from_bits(TAG_UNDEFINED));
        fill_readable_view(&view, hwm, pipes, buffer);
    } else {
        let callback =
            scope.root_raw_mut_ptr(js_closure_alloc(crate::fn_info!(state_onwrite, 1), 1));
        callback.with_mut_ptr::<ClosureHeader, _>(|c| {
            js_closure_set_capture_f64(c, 0, stream.get_nanbox_f64())
        });
        let hwm =
            super::state_record::constructor_data(stream.get_nanbox_f64(), StateData::WritableHwm)
                .unwrap_or(default_hwm(false));
        let onwrite = callback.with_mut_ptr::<ClosureHeader, _>(|p| box_pointer(p.cast()));
        let obj = object_ptr_from_value(view.get_nanbox_f64()).unwrap();
        // SAFETY: this branch allocated the WRITABLE_STATE view above.
        unsafe {
            init_key::<write::ATOM_0>(obj, Num(hwm));
            init_key::<write::ATOM_3>(obj, Num(0.0));
            init_key::<write::ATOM_6>(obj, Num(0.0));
            init_key::<write::ATOM_7>(obj, Untyped(onwrite));
            init_key::<write::ATOM_8>(obj, Num(0.0));
            init_key::<write::ATOM_9>(obj, Num(0.0));
            init_key::<write::ATOM_10>(obj, Num(0.0));
        }
    }
    view.get_nanbox_f64()
}

extern "C" fn state_onwrite(c: *const ClosureHeader, _: crate::closure::JsThis, err: f64) -> f64 {
    let stream = js_closure_get_capture_f64(c, 0);
    if super::steps::onwrite(stream, err) {
        return f64::from_bits(TAG_UNDEFINED);
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let err = scope.root_nanbox_f64(err);
    let len = get_hidden_value(stream.get_nanbox_f64(), StateData::WritableWriteLen).unwrap_or(0.0);
    let callback = get_hidden_value(stream.get_nanbox_f64(), Slot::WritableWriteCallback)
        .unwrap_or(f64::from_bits(TAG_UNDEFINED));
    super::write_state::complete_writable_write(
        stream.get_nanbox_f64(),
        len,
        callback,
        err.get_nanbox_f64(),
    );
    f64::from_bits(TAG_UNDEFINED)
}

pub(super) fn install_readable_state_view(stream: f64) {
    install_state_view(
        stream,
        READABLE_KIND,
        crate::runtime_state_key!(b"_readableState"),
    );
}

pub(super) fn install_writable_state_view(stream: f64) {
    install_state_view(
        stream,
        WRITABLE_KIND,
        crate::runtime_state_key!(b"_writableState"),
    );
}

/// Node sets `closeEmitted` right before `'close'` would be emitted, whether
/// or not `emitClose` lets the event itself out. The 'close' that follows 'end'
/// comes there before the program can react to 'end', so it is not one of a
/// state given to the stream since.
pub(super) fn note_close_emitted(stream: f64, after_end: bool) {
    if after_end && !stream_destroyed(stream) {
        if js_node_stream_has_writable_side(stream) {
            set_hidden_value(stream, STREAM_CLOSE_EMITTED_KEY, bool_bits(true));
        }
        return;
    }
    set_hidden_value(stream, STREAM_CLOSE_EMITTED_KEY, bool_bits(true));
    super::state_record::note_side_closed(stream, STREAM_CLOSE_EMITTED_KEY);
}

#[cfg(test)]
mod layout_tests {
    use super::*;

    #[test]
    fn static_layout_state_prototypes_keep_the_declared_shape_and_pairs() {
        crate::gc::initialize_runtime_fixture();
        let scope = crate::gc::RuntimeHandleScope::new();
        for (kind, desc, fields) in [
            (
                READABLE_KIND,
                crate::object::runtime_layouts::READABLE_STATE_PROTO::desc(),
                READABLE_FIELDS
                    .iter()
                    .map(|(n, _, _)| *n)
                    .collect::<Vec<_>>(),
            ),
            (
                WRITABLE_KIND,
                crate::object::runtime_layouts::WRITABLE_STATE_PROTO::desc(),
                WRITABLE_FIELDS
                    .iter()
                    .map(|(n, _, _)| *n)
                    .collect::<Vec<_>>(),
            ),
        ] {
            let proto = scope.root_nanbox_f64(state_proto(kind));
            assert_eq!(proto.get_nanbox_u64(), state_proto(kind).to_bits());
            let ptr =
                crate::value::js_nanbox_get_pointer(proto.get_nanbox_f64()) as *mut ObjectHeader;
            unsafe {
                assert_eq!(
                    (*ptr).parent_class_id,
                    (*desc).layout_id,
                    "accessor installation must not mint another shape"
                );
                assert_eq!(
                    crate::object::object_inline_capacity(ptr),
                    fields.len() as u32
                );
            }
            let stream = scope.root_nanbox_f64(if kind == READABLE_KIND {
                js_node_stream_readable_new(f64::from_bits(TAG_UNDEFINED))
            } else {
                js_node_stream_writable_new(f64::from_bits(TAG_UNDEFINED))
            });
            let state_key = if kind == READABLE_KIND {
                crate::runtime_state_key!(b"_readableState")
            } else {
                crate::runtime_state_key!(b"_writableState")
            };
            let state = scope.root_nanbox_f64(state_key.read_value(stream.get_nanbox_f64()));
            let holder = crate::object::js_object_get_prototype_of(state.get_nanbox_f64());
            assert_eq!(holder.to_bits(), proto.get_nanbox_u64());
            for name in fields {
                let key = crate::value::nanbox_string_key(crate::string::intern_ascii_literal(
                    name.as_bytes(),
                ));
                let desc =
                    scope.root_nanbox_f64(crate::object::js_object_get_own_property_descriptor(
                        proto.get_nanbox_f64(),
                        key,
                    ));
                for (half, present) in [
                    (crate::runtime_state_key!(b"get"), true),
                    (crate::runtime_state_key!(b"set"), name != "pipesCount"),
                ] {
                    let closure = half.read_value(desc.get_nanbox_f64());
                    if !present {
                        assert_eq!(closure.to_bits(), TAG_UNDEFINED, "{name} setter");
                        continue;
                    }
                    assert!(is_callable_value(closure), "{name}");
                    assert_eq!(
                        captured_field(raw_ptr_from_value(closure) as *const ClosureHeader, kind),
                        Some(name)
                    );
                }
                assert_eq!(
                    crate::runtime_state_key!(b"enumerable")
                        .read_value(desc.get_nanbox_f64())
                        .to_bits(),
                    TAG_FALSE
                );
                assert_eq!(
                    crate::runtime_state_key!(b"configurable")
                        .read_value(desc.get_nanbox_f64())
                        .to_bits(),
                    TAG_FALSE,
                    "{name}"
                );
            }
            crate::gc::js_gc_collect();
            assert_eq!(proto.get_nanbox_u64(), state_proto(kind).to_bits());
        }
    }
}
