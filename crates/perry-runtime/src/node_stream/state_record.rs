//! The runtime's stream state record (decision 91 follow-up to #12104 G1/G2).
//!
//! Every runtime stream (Readable, Writable, Duplex, Transform, PassThrough,
//! their subclasses and the native-payload stream families) keeps its
//! private state in one fixed record of NaN-boxed words (a runtime-owned
//! array no JS code can reach), found from the object itself: a plain
//! stream's `meta.native_state` names the record; a stream family's
//! `meta.native_state` names its payload cell, whose one record word names
//! it. A slot is a fixed index, so reading or writing state is a few
//! dependent loads plus the array's write barrier: no key interning, no
//! own-key scan, no shape transition, and nothing of it is an own property
//! of the stream. The record is an ordinary young arena object, so a
//! short-lived stream's state dies in the minor that finds the stream dead.
//!
//! What node shows (`_readableState`, `_writableState`, `destroyed`,
//! `readableEnded`, …) stays ordinary properties; only the runtime's private
//! bookkeeping lives here. An absent slot reads `undefined`, exactly as the
//! old absent hidden key did, so every reader keeps its meaning.
//!
//! Both edges (the meta record's `native_state`, the cell's record word) are
//! traced and rewritten by their GC descriptors (`gc/layout_slot_visit.rs`);
//! the record is reachable only through its stream. There is no side table,
//! address map or registry.

use super::*;
use crate::array::ArrayHeader;
use crate::object::ObjectHeader;

macro_rules! stream_slots {
    ($($(#[$doc:meta])* $name:ident),* $(,)?) => {
        /// One word of a stream's state record.
        #[derive(Clone, Copy, PartialEq, Eq, Debug)]
        #[repr(u16)]
        pub(crate) enum Slot {
            $($(#[$doc])* $name,)*
        }

        /// Private words in every stream record.
        const SLOT_COUNT: usize = [$(Slot::$name),*].len();

        /// Slot names, for the `enumerable_state` sabotage only.
        #[cfg(test)]
        const SLOT_NAMES: &[&str] = &[$(stringify!($name)),*];
    };
}

stream_slots! {
    /// The object's native-this alias word (`object::native_this_alias`, its
    /// traced record encoding) when the stream is also an aliased native
    /// construction: one `native_state` word, one owner.
    NativeAlias,
    Destroyed,
    Closed,
    ReadableAborted,
    ReadableFlowing,
    Readable,
    ReadableEnded,
    ReadableEncoding,
    Writable,
    WritableEnded,
    WritableFinished,
    ReadableFlag,
    WritableFlag,
    /// A Transform (direct, subclass, PassThrough, or a native-payload family).
    TransformFlag,
    ReadableSourceIterator,
    /// What `return()` of the source gave to `destroy()`, until node would
    /// emit 'close'.
    SourceReturn,
    /// The record of the last iterator that read the source.
    SourceRead,
    /// `true` once an iterator takes the buffer of the stream with `read()`: 'end'
    /// then waits for a tick, behind the last chunk. It stays when the iterator
    /// leaves, because that tick is what node gives every stream.
    LoopReadsBuffer,
    /// `true` once a call of an iterator of the stream was queued behind another.
    IteratorCallsQueued,
    ReadableError,
    /// The error `destroy(err)` was given, until 'error' is emitted: `errored`
    /// reads it, and whoever waits for the event does not see it yet.
    DestroyError,
    ReadableSignal,
    ReadableRead,
    ReadableReadInvoked,
    /// node's `kSync`: the stream's `_read` is running.
    ReadableSync,
    /// node's `kReadingMore`: a `maybeReadMore` tick is queued.
    ReadableReadingMore,
    /// A flow tick for chunks a synchronous `_read` buffered is queued.
    ReadableFlowScheduled,
    ReadableDefaultReadError,
    ReadableObjectMode,
    /// `true` once node's IncomingMessage constructor ran on the stream: no
    /// change to its keys, class or prototype takes that away.
    HttpIncoming,
    /// HTTP response JS state, traced with the payload and native alias.
    HttpResponseState,
    ReadablePending,
    ReadableResumeScheduled,
    ReadableBase64Remainder,
    /// #9490: the incomplete trailing UTF-8 sequence between `push()` calls.
    ReadableUtf8Remainder,
    ReadableFromPromisePending,
    DrainScheduled,
    ReadableScheduled,
    EndScheduled,
    EndEmitted,
    Ended,
    Disturbed,
    PipeNoEnd,
    /// The 'drain' listeners of the pipes, each of which says whether its
    /// destination is full.
    PipeDrainListeners,
    /// `true` when the first pipe came before any 'data' listener.
    PipesBeforeData,
    PipeEndPending,
    AutoDestroy,
    EmitClose,
    PipelineCallbackDone,
    ReadableLivePush,
    CloseEmitted,
    /// `destroy()` queued the 'close', and jobs that node runs before it can
    /// still give the stream another readable state.
    CloseScheduled,
    Construct,
    ConstructEvent,
    ConstructPending,
    /// A `destroy()` that waits for `_construct` to call back.
    DestroyWaits,
    Destroy,
    WritableWrite,
    WritableWritev,
    FinishScheduled,
    FinishEmitted,
    WritableBuffered,
    WritableNeedDrain,
    WritableObjectMode,
    WritableDecodeStrings,
    WritableDefaultEncoding,
    WritablePendingFinishCallback,
    WritableFinal,
    WritableFinalInvoked,
    WritableFinalPending,
    WritableOption,
    WritableWriteCallback,
    WritableWriting,
    WritableSync,
    /// The job that follows writes without a callback is queued.
    AfterWriteQueued,
    WritableBufferProcessing,
    WritableCustomSink,
    /// The id of the file state behind a stream of `node:fs`.
    FileStreamId,
    DuplexPairPeer,
    TransformCallback,
    TransformFlush,
    TransformPassThrough,
    TransformFinishing,
    /// `end()` ran on a Transform with writes still in flight (node's `ending`).
    TransformEndPending,
    /// A LazyTransform's constructor options, until its first stream use.
    NativeStreamOptions,
    NativeOp,
    NativeChunk,
    NativeLen,
    NativeCb,
    NativeConsumed,
    NativeFlushKind,
    /// The record's input is consumed but its completion is held because the
    /// readable side is full (node's Transform `kCallback`).
    NativeDone,
    NativeParked,
    NativeScheduled,
    NativeRunning,
    /// The `_readableState` object whose flags the record holds.
    HeldReadableState,
    /// Where a stream of a program's class has that object:
    /// `(layout word << 16) | slot`.
    HeldReadableStatePlace,
    /// [`ReadableSide`] of a stream with a writable side, while the state its
    /// readable side was given differs from the flags both sides share.
    ReadableSideFlags,
    ReadableSideError,
    ReadableSideDestroyError,
}

/// The live ordinary object `value` names: `object_receiver` for a boxed value,
/// whose tag alone proves the header.
#[inline(always)]
fn boxed_object(value: f64) -> Option<*mut ObjectHeader> {
    let bits = value.to_bits();
    let header = crate::value::addr_class::pointer_value_header(bits)?;
    (crate::gc_type_is_object!(header.obj_type)
        && header.gc_flags & crate::gc::GC_FLAG_FORWARDED == 0)
        .then_some((bits & crate::value::POINTER_MASK) as *mut ObjectHeader)
}

/// `stream`'s record, when it has one. Never allocates.
#[inline]
fn record_of(stream: f64) -> Option<*mut ArrayHeader> {
    let obj = boxed_object(stream)?;
    // SAFETY: a live ordinary object (checked above).
    unsafe { record_of_object(obj) }
}

/// # Safety
/// `obj` is a live ordinary object.
#[inline(always)]
unsafe fn record_of_object(obj: *mut ObjectHeader) -> Option<*mut ArrayHeader> {
    unsafe {
        // A1_UNPROVEN: record-first: stream object layout word (kind-A/B question for S0f).
        let meta = crate::meta_read!(crate::meta_obj_runtime_born!(obj as *mut _));
        if meta.is_null() {
            return None;
        }
        record_in_word((*meta).native_state)
    }
}

/// The record a `native_state` word names, when it names one.
#[inline(always)]
fn record_in_word(word: u64) -> Option<*mut ArrayHeader> {
    is_stream_record_word(word).then_some((word & crate::value::POINTER_MASK) as *mut ArrayHeader)
}

/// Is `word` (an `ObjectMeta.native_state`) the fixed-size stream record?
/// The shorter native-this alias record uses the same traced array encoding.
#[inline]
pub(crate) fn is_stream_record_word(word: u64) -> bool {
    crate::native_payload::is_payload_state_word(word)
        // SAFETY: a pointer-tagged `native_state` word is a traced edge to a
        // live GC cell.
        && unsafe { gc_type_for_ptr((word & crate::value::POINTER_MASK) as usize) }
            == Some(crate::gc_array_type_pat!())
        && unsafe { (*((word & crate::value::POINTER_MASK) as *const ArrayHeader)).length as usize } == STREAM_RECORD_SLOT_COUNT
}

/// The native-this alias word the record `native_state` names carries, or 0
/// (no record, or no alias).
#[inline]
pub(crate) fn record_alias_word(native_state: u64) -> u64 {
    let Some(record) = record_in_word(native_state) else {
        return 0;
    };
    // SAFETY: a live record of the fixed length.
    let bits = unsafe { *crate::array::array_elements_ptr(record).add(Slot::NativeAlias as usize) };
    if bits == crate::value::TAG_UNDEFINED {
        0
    } else {
        bits
    }
}

/// Store the traced native-this alias record in the stream record. The array
/// store supplies the barrier for this child edge.
pub(crate) fn store_record_alias_word(native_state: u64, alias: u64) -> bool {
    let Some(record) = record_in_word(native_state) else {
        return false;
    };
    store(record, Slot::NativeAlias as usize, f64::from_bits(alias));
    true
}

/// A stream's public state datum: an own data property of its
/// `_readableState` / `_writableState` object, whose birth shape fixes its
/// slot. The record keeps one word per datum, after the private slots, used
/// only until that side's state object is published (the constructor's
/// normalization stores precede it) and for a stream that has none. A
/// distinct type from [`Slot`], so a
/// record read ([`read_slot`]) can never name a public datum and never
/// reaches an ordinary property Get: the record getters stay GC leaves by
/// construction, and only the readers of a public datum carry the Get's
/// effect.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u16)]
pub(crate) enum StateData {
    ReadableHwm,
    ReadableChunks,
    ReadableBuffered,
    Pipes,
    WritableHwm,
    WritableLength,
    WritableCorked,
    WritableWriteLen,
}

/// Words in every stream record: the private slots, then one word per
/// [`StateData`] (its value until the state object is published).
pub(crate) const STREAM_RECORD_SLOT_COUNT: usize = SLOT_COUNT + STATE_DATA_COUNT;
const STATE_DATA_COUNT: usize = STATE_DATA.len();
const STATE_DATA: [StateData; 8] = [
    StateData::ReadableHwm,
    StateData::ReadableChunks,
    StateData::ReadableBuffered,
    StateData::Pipes,
    StateData::WritableHwm,
    StateData::WritableLength,
    StateData::WritableCorked,
    StateData::WritableWriteLen,
];

impl StateData {
    /// The record word that holds the datum before publication.
    #[inline]
    const fn record_index(self) -> usize {
        SLOT_COUNT + self as usize
    }

    #[inline]
    pub(crate) const fn readable(self) -> bool {
        matches!(
            self,
            StateData::ReadableHwm
                | StateData::ReadableChunks
                | StateData::ReadableBuffered
                | StateData::Pipes
        )
    }

    /// The datum's property name on its state object.
    fn field(self) -> crate::runtime_state_key::NamedStateKey {
        match self {
            StateData::ReadableHwm | StateData::WritableHwm => {
                crate::runtime_state_key!(b"highWaterMark")
            }
            StateData::ReadableChunks => crate::runtime_state_key!(b"buffer"),
            StateData::ReadableBuffered | StateData::WritableLength => {
                crate::runtime_state_key!(b"length")
            }
            StateData::Pipes => crate::runtime_state_key!(b"pipes"),
            StateData::WritableCorked => crate::runtime_state_key!(b"corked"),
            StateData::WritableWriteLen => crate::runtime_state_key!(b"writelen"),
        }
    }
}

/// `stream`'s own `_readableState` / `_writableState` object, read from its
/// layout.
#[inline]
fn state_data_object(stream: f64, readable: bool) -> Option<*mut ObjectHeader> {
    // SAFETY: a live ordinary object.
    unsafe { state_object_of(boxed_object(stream)?, readable) }
}

/// [`state_data_object`] of a stream that is known to be an object.
///
/// # Safety
/// `object` is a live ordinary object.
#[inline]
unsafe fn state_object_of(object: *mut ObjectHeader, readable: bool) -> Option<*mut ObjectHeader> {
    #[inline(always)]
    fn own(
        object: *mut ObjectHeader,
        side: crate::runtime_state_key::NamedStateKey,
    ) -> Option<f64> {
        unsafe { side.read_own(object) }
    }
    // A stream born on its instance layout holds the state at a fixed slot.
    // SAFETY: a live ordinary object (checked above).
    if let Some(slot) =
        unsafe { super::constructors::instance_birth::state_object_slot(object, readable) }
    {
        // SAFETY: the layout's slots are inline storage of the live object.
        let bits = unsafe {
            // A1_UNPROVEN: record-first: no proof of the object form at this slot read (kind-A/B question for S0f).
            *(crate::meta_slots_of!(crate::meta_obj_runtime_born!(object as *mut _)) as *const u64)
                .add(slot as usize)
        };
        if bits == crate::value::TAG_HOLE {
            return None;
        }
        return boxed_object(f64::from_bits(bits));
    }
    let value = if readable {
        own(object, crate::runtime_state_key!(b"_readableState"))
    } else {
        own(object, crate::runtime_state_key!(b"_writableState"))
    }?;
    boxed_object(value)
}

/// The value in `slot`, `None` when absent (`undefined`) or when `stream`
/// has no record. A direct load behind the record check: no property read,
/// no call that can collect or reenter.
#[inline(never)]
pub(crate) fn read_slot(stream: f64, slot: Slot) -> Option<f64> {
    record_word(stream, slot as usize)
}

/// Snapshot private words under one record check. An ordinary state Get
/// can reenter JS, so callers take a new snapshot after any such access.
#[inline]
pub(super) fn read_slots<const N: usize>(stream: f64, slots: [Slot; N]) -> [f64; N] {
    let Some(record) = record_of(stream) else {
        return [f64::from_bits(TAG_UNDEFINED); N];
    };
    // SAFETY: every Slot is inside the checked record; no call can move it.
    unsafe {
        let words = crate::array::array_elements_ptr(record);
        slots.map(|slot| f64::from_bits(*words.add(slot as usize)))
    }
}

/// One look at the state of a stream, for one step of a flow. Good until the
/// next call that can collect or run code of the program: a step takes a new
/// one after such a call.
#[derive(Clone, Copy)]
pub(super) struct Look {
    object: *mut ObjectHeader,
    words: *mut u64,
}

impl Look {
    #[inline(always)]
    pub(super) fn at(stream: f64) -> Option<Look> {
        let object = boxed_object(stream)?;
        // SAFETY: a live ordinary object, and its live record.
        unsafe {
            let record = record_of_object(object)?;
            let flags = (*crate::gc::header_from_trusted_user_ptr(record.cast()))._reserved;
            (flags & NOTED_LAYOUT == 0).then(|| Look {
                object,
                words: crate::array::array_elements_ptr(record),
            })
        }
    }

    #[inline(always)]
    pub(super) fn bits(self, slot: Slot) -> u64 {
        // SAFETY: a Slot is inside the record's fixed span.
        unsafe { *self.words.add(slot as usize) }
    }

    #[inline(always)]
    pub(super) fn given(self, slot: Slot) -> bool {
        self.bits(slot) != TAG_UNDEFINED
    }

    #[inline(always)]
    pub(super) fn on(self, slot: Slot) -> bool {
        let bits = self.bits(slot);
        bits == TAG_TRUE
            || !matches!(bits, TAG_FALSE | TAG_UNDEFINED | TAG_NULL)
                && crate::value::js_is_truthy(f64::from_bits(bits)) != 0
    }

    /// Store `true`, `false` or `undefined`.
    #[inline(always)]
    pub(super) fn flag(self, slot: Slot, bits: u64) {
        debug_assert!(is_flag_value(f64::from_bits(bits)));
        // SAFETY: as in `store`: the record's layout claims nothing.
        unsafe {
            let word = self.words.add(slot as usize);
            crate::gc::satb_pre_store(word);
            // GC_STORE_AUDIT(POINTER_FREE): a flag is no heap edge.
            *word = bits;
        }
    }

    /// The public data of one side, when its state object is on its birth shape
    /// and writable.
    #[inline(always)]
    pub(super) fn data(self, readable: bool) -> Option<Data> {
        use crate::object::runtime_layouts::{READABLE_STATE, WRITABLE_STATE};
        let word = if readable {
            READABLE_STATE::WORD
        } else {
            WRITABLE_STATE::WORD
        };
        // SAFETY: a live ordinary object; the layout's slots are inline.
        unsafe {
            let state = state_object_of(self.object, readable)?;
            let header = crate::gc::header_from_trusted_user_ptr(state.cast());
            let meta = crate::meta_read!(crate::meta_obj_runtime_born!(state));
            ((*state).parent_class_id == word
                && (*header)._reserved & crate::gc::OBJ_FLAG_FROZEN == 0
                && (meta.is_null()
                    || (*meta).flags & crate::object::OBJECT_META_FLAG_IS_PROTOTYPE == 0))
                .then(|| Data {
                    slots: crate::meta_slots_of!(crate::meta_obj_runtime_born!(state)),
                })
        }
    }
}

/// See [`Look::data`]; good for as long as its look.
#[derive(Clone, Copy)]
pub(super) struct Data {
    slots: *mut u64,
}

impl Data {
    #[inline(always)]
    pub(super) fn bits(self, data: StateData) -> u64 {
        // SAFETY: a slot of the birth shape, which has them inline.
        unsafe { *self.slots.add(super::state_view::data_slot(data)) }
    }

    /// The datum, when it is a plain number.
    #[inline(always)]
    pub(super) fn number(self, data: StateData) -> Option<f64> {
        let value = f64::from_bits(self.bits(data));
        (!value.is_nan()).then_some(value)
    }

    /// Store a plain number over the datum.
    #[inline(always)]
    pub(super) fn set_number(self, data: StateData, value: f64) {
        debug_assert!(!value.is_nan());
        // SAFETY: as above. The layout is `untyped`: every slot holds any
        // value as its bits.
        unsafe {
            let slot = self.slots.add(super::state_view::data_slot(data));
            crate::gc::satb_pre_store(slot);
            // GC_STORE_AUDIT(POINTER_FREE): a number is no heap edge.
            *slot = value.to_bits();
        }
    }
}

/// Whether the slots of `stream` keep what is written to them.
#[inline]
pub(super) fn has_record(stream: f64) -> bool {
    record_of(stream).is_some()
}

#[inline]
fn record_word(stream: f64, index: usize) -> Option<f64> {
    let record = record_of(stream)?;
    // SAFETY: `index` is a Slot or StateData word of the record's fixed span.
    let bits = unsafe { *crate::array::array_elements_ptr(record).add(index) };
    (bits != crate::value::TAG_UNDEFINED).then(|| f64::from_bits(bits))
}

/// The public datum `data`, `None` when it is `undefined`. On the state's
/// birth shape it is one slot load; any other layout (a key added, deleted
/// or redefined) takes the ordinary Get node performs.
#[inline(never)]
pub(crate) fn read_state_data(stream: f64, data: StateData) -> Option<f64> {
    let Some(state) = state_data_object(stream, data.readable()) else {
        return record_word(stream, data.record_index());
    };
    let value = super::state_view::read_birth_data(state, data)
        .unwrap_or_else(|| state_data_get(state, data));
    (value.to_bits() != crate::value::TAG_UNDEFINED).then_some(value)
}

/// The ordinary `Get(state, name)` for a state off its birth shape: an own
/// accessor or an inherited value runs as in node.
#[cold]
#[optimize(size)]
#[inline(never)]
fn state_data_get(state: *mut ObjectHeader, data: StateData) -> f64 {
    // SAFETY: `state` was checked by `object_receiver`, nothing ran since.
    unsafe { data.field().read_object(state) }
}

/// `_readableState.sync` is what node's prototype has, not what a program set:
/// nobody added a key to the state object or wrote to its prototype.
pub(super) fn state_has_no_sync(stream: f64) -> bool {
    state_data_object(stream, true).is_some_and(super::state_view::is_sealed_readable_state)
}

/// Store the public datum `data`: an ordinary Set on the published state
/// object, else its record word.
pub(crate) fn write_state_data(stream: f64, data: StateData, value: f64) {
    if let Some(state) = state_data_object(stream, data.readable()) {
        if super::state_view::write_birth_data(state, data, value) {
            return;
        }
        data.field().write_value(box_pointer(state.cast()), value);
        return;
    }
    write_record(stream, data.record_index(), value);
}

/// `true`, `false`, `null` and `undefined`, which are most of what is stored.
#[inline(always)]
fn is_flag_value(value: f64) -> bool {
    matches!(
        value.to_bits(),
        TAG_TRUE | TAG_FALSE | TAG_NULL | TAG_UNDEFINED
    )
}

/// What a record's header can claim about its slots that a stored flag would
/// make false. [`allocate_record`] claims nothing, so every slot is traced.
const NOTED_LAYOUT: u16 = crate::gc::GC_LAYOUT_STATE_MASK
    | crate::gc::GC_LAYOUT_ALL_POINTERS
    | crate::gc::GC_ARRAY_ELEMENT_SHAPE
    | crate::gc::GC_ARRAY_RAW_F64_LAYOUT
    | crate::gc::GC_ARRAY_RAW_F64_HOLES;

#[inline(never)]
fn store(record: *mut ArrayHeader, slot: usize, value: f64) {
    #[cfg(test)]
    if super::native_hooks::stream_sabotage("record_barrier") {
        // SAFETY: as below, minus the barrier.
        unsafe { *crate::array::array_elements_ptr(record).add(slot) = value.to_bits() };
        return;
    }
    // SAFETY: record_of/ensure_record proved this caller-owned plain array,
    // and Slot indexes its exact fixed span. Keep the canonical slot store,
    // numeric-layout note, string aliasing and complete write barrier. The
    // traced edge was reloaded below the last collection; no safepoint occurs
    // between record_of/ensure_record and the live header flag read.
    unsafe {
        let flags = (*crate::gc::header_from_trusted_user_ptr(record.cast()))._reserved;
        if is_flag_value(value) && flags & NOTED_LAYOUT == 0 {
            let word = crate::array::array_elements_ptr(record).add(slot);
            crate::gc::satb_pre_store(word as *const u64);
            // GC_STORE_AUDIT(POINTER_FREE): a flag is no heap edge, and the
            // record's layout claims nothing about its slots.
            *word = value.to_bits();
            return;
        }
        crate::array::store_array_slot_resolved(record, slot, value, flags);
    };
}

/// Store `value` in `slot`, giving `stream` a record first if it has none.
/// An object whose `native_state` already belongs to another family (a
/// non-stream payload, a timer id, …) cannot carry stream state; the store
/// is dropped there, as a store to a non-object always was.
pub(crate) fn write_slot(stream: f64, slot: Slot, value: f64) {
    write_record(stream, slot as usize, value);
}

fn write_record(stream: f64, slot: usize, value: f64) {
    #[cfg(test)]
    if super::native_hooks::stream_sabotage("enumerable_state") {
        enumerable_state_sabotage(stream, slot, value);
    }
    if let Some(record) = record_of(stream) {
        store(record, slot, value);
        return;
    }
    if value.to_bits() == crate::value::TAG_UNDEFINED {
        // Absent already.
        return;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let value = scope.root_nanbox_f64(value);
    ensure_record(stream.get_nanbox_f64());
    if let Some(record) = record_of(stream.get_nanbox_f64()) {
        store(record, slot, value.get_nanbox_f64());
    }
}

/// Constructor normalization fills one already-owned record through its
/// slots, without re-resolving the receiver for every field.
///
/// Every stream constructor runs this or [`create_incoming_record`]. Never
/// inlined: the byte-cell births check finds the natives that make a stream by
/// their call of the two (`scripts/gc_call_effects/byte_cell_births.txt`).
#[inline(never)]
pub(crate) fn initialize_slots(stream: f64, slots: &[(Slot, f64)], data: &[(StateData, f64)]) {
    let Some(record) = record_of(stream) else {
        return;
    };
    let _no_move = crate::gc::GcSuppressScope::new();
    let words = slots
        .iter()
        .map(|&(slot, value)| (slot as usize, value))
        .chain(
            data.iter()
                .map(|&(data, value)| (data.record_index(), value)),
        );
    for (slot, value) in words {
        #[cfg(test)]
        if super::native_hooks::stream_sabotage("enumerable_state") {
            enumerable_state_sabotage(stream, slot, value);
        }
        #[cfg(test)]
        if super::native_hooks::stream_sabotage("record_barrier") {
            store(record, slot, value);
            continue;
        }
        // The canonical bulk-fill protocol keeps the layout note and every
        // born-old remembered edge. The receiver's owned record is resolved
        // once, and the scope prevents any safepoint across this fill.
        unsafe {
            crate::array::note_array_slot_layout_only(record, slot, value.to_bits());
            // The record may already be live with a prefix, and the
            // layout-only helper does no EK work: a hole leaves the prefix.
            if value.to_bits() == crate::value::TAG_HOLE {
                crate::array::ek_lower_prefix(record, slot as u32);
            }
        }
    }
}

/// The private words of the state node keeps in `_readableState`. A queued
/// tick is not one of them: it runs for the stream it was queued for.
const READABLE_STATE_SLOTS: [Slot; 14] = [
    Slot::ReadableFlowing,
    Slot::ReadableReadInvoked,
    Slot::Readable,
    Slot::ReadableEnded,
    Slot::ReadableEncoding,
    Slot::ReadableObjectMode,
    Slot::ReadablePending,
    Slot::ReadableBase64Remainder,
    Slot::ReadableUtf8Remainder,
    Slot::ReadableLivePush,
    Slot::ReadableAborted,
    Slot::Ended,
    Slot::EndEmitted,
    Slot::Disturbed,
];

/// What `destroy()` leaves in the state of the readable side. A stream with a
/// writable side has one such set for both sides, as node keeps the two in
/// step, until its readable side is given the state of another stream.
#[derive(Clone, Copy)]
struct ReadableSide {
    /// [`SIDE_DESTROYED`] and the two after it.
    flags: u64,
    /// The bits of the emitted error and of the one given to `destroy()`.
    errors: [u64; 2],
}

const SIDE_DIFFERS: u64 = 1;
const SIDE_DESTROYED: u64 = 2;
const SIDE_CLOSED: u64 = 4;
const SIDE_CLOSE_EMITTED: u64 = 8;
/// `emitClose: false`.
const SIDE_KEEPS_CLOSE: u64 = 16;

/// `flag`, one of those `destroy()` sets, on the readable side of the stream
/// whose record has `shared` for it and `side` in `ReadableSideFlags`.
#[inline]
pub(super) fn side_has(flag: Slot, shared: f64, side: f64) -> bool {
    if side.to_bits() == TAG_UNDEFINED {
        // The flag of nearly every live stream, asked for each chunk.
        return shared.to_bits() != TAG_FALSE && crate::value::js_is_truthy(shared) != 0;
    }
    let bit = match flag {
        Slot::Closed => SIDE_CLOSED,
        Slot::CloseEmitted => SIDE_CLOSE_EMITTED,
        _ => SIDE_DESTROYED,
    };
    side as u64 & bit != 0
}

/// [`side_has`] for a stream whose record was not read yet.
#[inline]
pub(super) fn readable_side_flag(stream: f64, flag: Slot) -> bool {
    let [shared, side] = read_slots(stream, [flag, Slot::ReadableSideFlags]);
    side_has(flag, shared, side)
}

/// The error the readable side emitted, and the one given to `destroy()`.
#[inline]
pub(super) fn readable_side_errors(stream: f64) -> [Option<f64>; 2] {
    let [side, emitted, given] = read_slots(
        stream,
        [
            Slot::ReadableSideFlags,
            Slot::ReadableError,
            Slot::DestroyError,
        ],
    );
    let errors = if side.to_bits() == TAG_UNDEFINED {
        [emitted, given]
    } else {
        read_slots(
            stream,
            [Slot::ReadableSideError, Slot::ReadableSideDestroyError],
        )
    };
    errors.map(|err| (err.to_bits() != TAG_UNDEFINED).then_some(err))
}

/// The readable side of `stream` was given a state with other flags than those
/// of the writable side.
#[inline]
pub(super) fn sides_differ(stream: f64) -> bool {
    read_slot(stream, Slot::ReadableSideFlags).is_some()
}

/// The state given to the readable side wants 'close': one side is enough.
pub(super) fn given_state_emits_close(stream: f64) -> bool {
    sides_differ(stream) && readable_side(stream).flags & SIDE_KEEPS_CLOSE == 0
}

/// `stream` was destroyed, but its readable side has a state that was not.
#[inline]
pub(super) fn readable_side_renewed(stream: f64) -> bool {
    writable_destroyed(stream) && !readable_side_flag(stream, Slot::Destroyed)
}

/// Such a stream before its queued 'close', or [`reads_after_close`]: node's
/// loop reads what is buffered and is done.
pub(super) fn loop_reads_the_rest(stream: f64) -> bool {
    reads_after_close(stream)
        || has_truthy_hidden(stream, Slot::CloseScheduled) && readable_side_renewed(stream)
}

/// Set `flag` of a readable side that has its own.
fn set_side_flag(stream: f64, flag: u64, on: bool) {
    let Some(side) = read_slot(stream, Slot::ReadableSideFlags) else {
        return;
    };
    let side = side as u64;
    let side = if on { side | flag } else { side & !flag };
    write_slot(stream, Slot::ReadableSideFlags, side as f64);
}

/// The readable side follows `Slot::Destroyed`.
pub(super) fn set_side_destroyed(stream: f64, destroyed: bool) {
    set_side_flag(stream, SIDE_DESTROYED, destroyed);
}

/// `_readableState.destroyed = on`: the writable side keeps its own flag.
pub(super) fn set_state_destroyed(stream: f64, on: bool) {
    let mut side = readable_side(stream);
    side.flags = side.flags & !SIDE_DESTROYED | if on { SIDE_DESTROYED } else { 0 };
    set_readable_side(stream, side);
}

/// `_destroy` called back, with `err` if it failed: node's `onDestroy` notes
/// that in the state the stream has now.
pub(super) fn note_destroy_done(stream: f64, err: f64) {
    follow_replaced_state(stream);
    if sides_differ(stream) {
        set_side_flag(stream, SIDE_CLOSED, true);
    }
    if crate::value::js_is_truthy(err) != 0 {
        note_destroy_error(stream, err);
    }
}

/// 'close' was emitted, but the readable side has a state that is not
/// destroyed. node's `read()` hands its chunks out, without 'data' and 'end'.
/// The 'close' of a request can come before the new data is read.
#[inline]
pub(super) fn reads_after_close(stream: f64) -> bool {
    let [emitted, destroyed, side] = read_slots(
        stream,
        [Slot::CloseEmitted, Slot::Destroyed, Slot::ReadableSideFlags],
    );
    side_has(Slot::CloseEmitted, emitted, side)
        && !side_has(Slot::Destroyed, destroyed, side)
        && !super::http_incoming::is_incoming_message(stream)
}

/// The destruction of `stream` got as far as `flag`. A side given to it since
/// was not destroyed, but 'close' is emitted for it too.
pub(super) fn note_side_closed(stream: f64, flag: Slot) {
    if flag == Slot::CloseEmitted || stream_destroyed(stream) {
        let bit = if flag == Slot::Closed {
            SIDE_CLOSED
        } else {
            SIDE_CLOSE_EMITTED
        };
        set_side_flag(stream, bit, true);
    }
}

/// node's `destroy(err)`: each side keeps the first error it was given.
pub(super) fn note_destroy_error(stream: f64, err: f64) {
    if writable_errored_value(stream).is_none() {
        write_slot(stream, Slot::DestroyError, err);
    }
    if read_slot(stream, Slot::ReadableSideFlags).is_some() && errored_value(stream).is_none() {
        write_slot(stream, Slot::ReadableSideDestroyError, err);
    }
}

/// 'error' is emitted with `err`: for a readable side with an own error, that
/// one. A side given to the stream since `destroy()` did not fail.
pub(super) fn note_side_error_emitted(stream: f64, err: f64) {
    if stream_destroyed(stream) {
        note_destroy_error(stream, err);
    }
    if let Some(err) = read_slot(stream, Slot::ReadableSideDestroyError) {
        write_slot(stream, Slot::ReadableSideError, err);
    }
}

/// Both sides of `stream` have the same flags again.
pub(super) fn join_sides(stream: f64) {
    let undefined = f64::from_bits(TAG_UNDEFINED);
    for slot in [
        Slot::ReadableSideFlags,
        Slot::ReadableSideError,
        Slot::ReadableSideDestroyError,
    ] {
        write_slot(stream, slot, undefined);
    }
}

fn shared_side(stream: f64) -> ReadableSide {
    let bits = |slot| read_slot(stream, slot).map_or(TAG_UNDEFINED, f64::to_bits);
    let flag = |slot, flag| {
        if has_truthy_hidden(stream, slot) {
            flag
        } else {
            0
        }
    };
    ReadableSide {
        flags: flag(Slot::Destroyed, SIDE_DESTROYED)
            | flag(Slot::Closed, SIDE_CLOSED)
            | flag(Slot::CloseEmitted, SIDE_CLOSE_EMITTED)
            | if read_slot(stream, Slot::EmitClose).is_some_and(|v| v.to_bits() == TAG_FALSE) {
                SIDE_KEEPS_CLOSE
            } else {
                0
            },
        errors: [bits(Slot::ReadableError), bits(Slot::DestroyError)],
    }
}

fn readable_side(stream: f64) -> ReadableSide {
    match read_slot(stream, Slot::ReadableSideFlags) {
        None => shared_side(stream),
        Some(flags) => {
            let bits = |slot| read_slot(stream, slot).map_or(TAG_UNDEFINED, f64::to_bits);
            ReadableSide {
                flags: flags as u64 & !SIDE_DIFFERS,
                errors: [
                    bits(Slot::ReadableSideError),
                    bits(Slot::ReadableSideDestroyError),
                ],
            }
        }
    }
}

fn set_readable_side(stream: f64, side: ReadableSide) {
    let [error, destroy_error] = side.errors.map(f64::from_bits);
    if read_slot(stream, Slot::WritableFlag).is_none() {
        let flag = |flag| {
            f64::from_bits(if side.flags & flag != 0 {
                TAG_TRUE
            } else {
                TAG_FALSE
            })
        };
        write_slot(stream, Slot::Destroyed, flag(SIDE_DESTROYED));
        write_slot(stream, Slot::Closed, flag(SIDE_CLOSED));
        write_slot(stream, Slot::CloseEmitted, flag(SIDE_CLOSE_EMITTED));
        let emits = if side.flags & SIDE_KEEPS_CLOSE == 0 {
            TAG_TRUE
        } else {
            TAG_FALSE
        };
        write_slot(stream, Slot::EmitClose, f64::from_bits(emits));
        write_slot(stream, Slot::ReadableError, error);
        write_slot(stream, Slot::DestroyError, destroy_error);
        return;
    }
    let shared = shared_side(stream);
    if (side.flags, side.errors) == (shared.flags, shared.errors) {
        join_sides(stream);
        return;
    }
    let flags = (side.flags | SIDE_DIFFERS) as f64;
    write_slot(stream, Slot::ReadableSideFlags, flags);
    write_slot(stream, Slot::ReadableSideError, error);
    write_slot(stream, Slot::ReadableSideDestroyError, destroy_error);
}

/// The `_readableState` whose flags are in the record of `stream`.
pub(super) fn held_readable_state(stream: f64) -> f64 {
    read_slots(stream, [Slot::HeldReadableState])[0]
}

/// Name the `_readableState` made for `stream` in its record.
pub(super) fn hold_readable_state(stream: f64, state: f64) {
    write_slot(stream, Slot::HeldReadableState, state);
}

/// A program can give a stream the `_readableState` of another one (Next puts
/// a buffered copy of a request's body back this way), swap two, or put one
/// back. In node the flags are in the state object. Here each state's flags
/// are in the record of one stream, its owner, so the first use of a stream
/// that has another state now exchanges the flags with that state's owner.
/// Allocates nothing. Answers whether an exchange took place.
#[inline]
pub(crate) fn follow_replaced_state(stream: f64) -> bool {
    let Some(object) = crate::object::field_get_set::runtime_read_site::object_receiver(stream)
    else {
        return false;
    };
    // SAFETY: a live ordinary object (checked above), its record, and no call
    // that can move either.
    unsafe {
        let Some(record) = record_of_object(object) else {
            return false;
        };
        let words = crate::array::array_elements_ptr(record);
        let word = |slot: Slot| *words.add(slot as usize);
        if word(Slot::ReadableFlag) == crate::value::TAG_UNDEFINED {
            return false;
        }
        // The same layout has the property at the same slot.
        let place = f64::from_bits(word(Slot::HeldReadableStatePlace)) as u64;
        let slot = if place >> 16 == u64::from((*object).parent_class_id) {
            place as usize & 0xffff
        } else if let Some(slot) =
            super::constructors::instance_birth::state_object_slot(object, true)
        {
            slot as usize
        } else {
            return look_for_replaced_state(stream, object);
        };
        if *(crate::meta_slots_of!(crate::meta_obj_runtime_born!(object as *mut _)) as *const u64)
            .add(slot)
            == word(Slot::HeldReadableState)
        {
            return false;
        }
    }
    look_for_replaced_state(stream, object)
}

#[inline(never)]
fn look_for_replaced_state(stream: f64, object: *mut ObjectHeader) -> bool {
    let Some(state) = state_data_object(stream, true) else {
        return false;
    };
    let Some(owner) = super::state_view::state_owner(state) else {
        return false;
    };
    if !same_object(owner, stream) {
        return exchange_states(stream, state, owner);
    }
    // SAFETY: a live ordinary object, checked by the caller; nothing ran since.
    unsafe {
        let layout = (*object).parent_class_id;
        if crate::object::shapes::is_layout_word(layout)
            && let Some(slot) = crate::runtime_state_key!(b"_readableState").own_inline_slot(object)
            && slot <= 0xffff
        {
            let place = u64::from(layout) << 16 | u64::from(slot);
            write_slot(stream, Slot::HeldReadableStatePlace, place as f64);
        }
    }
    false
}

/// Another stream reads from the state of `stream`, or `stream` was given one
/// that it did not look at yet.
pub(crate) fn state_is_of_another(stream: f64) -> bool {
    state_data_object(stream, true)
        .and_then(super::state_view::state_owner)
        .is_some_and(|owner| !same_object(owner, stream))
}

/// `state` is one the stream had before, and its 'end' was emitted.
pub(super) fn is_ended_former_state(stream: f64, state: f64) -> bool {
    if read_slot(stream, Slot::HeldReadableState).is_none_or(|held| same_object(held, state)) {
        return false;
    }
    crate::object::field_get_set::runtime_read_site::object_receiver(state)
        .and_then(super::state_view::state_owner)
        .is_some_and(|owner| has_truthy_hidden(owner, Slot::EndEmitted))
}

#[inline]
fn same_object(a: f64, b: f64) -> bool {
    (a.to_bits() ^ b.to_bits()) & crate::value::POINTER_MASK == 0
}

#[cold]
#[inline(never)]
fn exchange_states(stream: f64, state: *mut ObjectHeader, owner: f64) -> bool {
    // A `_writableState` is held by no record.
    let Some(held) = read_slot(owner, Slot::HeldReadableState)
        .filter(|held| same_object(*held, f64::from_bits(state as u64)))
    else {
        return false;
    };
    if read_slot(stream, Slot::ReadableFlag).is_none() {
        return false;
    }
    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
    let word = |of, slot| read_slot(of, slot).unwrap_or(undefined);
    let exchange = |slot| {
        let (own, given) = (word(stream, slot), word(owner, slot));
        write_slot(stream, slot, given);
        write_slot(owner, slot, own);
    };
    READABLE_STATE_SLOTS.into_iter().for_each(exchange);
    let (own, given) = (readable_side(stream), readable_side(owner));
    set_readable_side(stream, given);
    set_readable_side(owner, own);
    if read_slot(stream, Slot::WritableFlag).is_none() {
        if read_slot(owner, Slot::WritableFlag).is_none() {
            exchange(Slot::AutoDestroy);
        } else {
            // The owner's writable side keeps it.
            write_slot(stream, Slot::AutoDestroy, word(owner, Slot::AutoDestroy));
        }
    }
    let displaced = word(stream, Slot::HeldReadableState);
    write_slot(stream, Slot::HeldReadableState, held);
    super::state_view::set_state_owner(state, stream);
    write_slot(owner, Slot::HeldReadableState, displaced);
    if let Some(displaced) =
        crate::object::field_get_set::runtime_read_site::object_receiver(displaced)
    {
        super::state_view::set_state_owner(displaced, owner);
    }
    true
}

/// The normalized value of `data` the constructor stored before publishing
/// the state object.
pub(crate) fn constructor_data(stream: f64, data: StateData) -> Option<f64> {
    record_word(stream, data.record_index())
}

/// Give a stream being constructed its record: a fixed array of
/// [`STREAM_RECORD_SLOT_COUNT`] words, every one absent, held in the stream's
/// own `native_state` (a stream family's payload cell is the object's
/// payload slot, not meta state). A native-this alias (`http.ServerResponse.call(this, req)` on an object
/// the runtime also keeps stream state for) moves into
/// [`Slot::NativeAlias`]. An object whose `native_state` belongs to another
/// kind (a weak collection's storage, a packed scalar) gets none.
pub(crate) fn ensure_record(stream: f64) -> bool {
    record_of(stream).is_some() || allocate_record(stream, &EMPTY_RECORD)
}

const EMPTY_RECORD: [u64; STREAM_RECORD_SLOT_COUNT] = [TAG_UNDEFINED; STREAM_RECORD_SLOT_COUNT];

/// Seed the pointer-free defaults of a request's Readable in the record's
/// initial fill. An already-owned record needs the general constructor.
#[inline(never)]
pub(super) fn create_incoming_record(stream: f64) -> bool {
    const READABLE: [u64; STREAM_RECORD_SLOT_COUNT] = {
        let mut words = EMPTY_RECORD;
        words[Slot::Destroyed as usize] = TAG_FALSE;
        words[Slot::Closed as usize] = TAG_FALSE;
        words[Slot::ReadableFlag as usize] = TAG_TRUE;
        words[Slot::ReadableLivePush as usize] = TAG_TRUE;
        words[Slot::ReadableAborted as usize] = TAG_FALSE;
        words[Slot::ReadableObjectMode as usize] = TAG_FALSE;
        words[Slot::ReadableFlowing as usize] = TAG_NULL;
        words[Slot::Readable as usize] = TAG_TRUE;
        words[Slot::ReadableEnded as usize] = TAG_FALSE;
        words[Slot::EndEmitted as usize] = TAG_FALSE;
        words[Slot::Disturbed as usize] = TAG_FALSE;
        words[Slot::ReadableEncoding as usize] = TAG_NULL;
        words[Slot::EmitClose as usize] = TAG_TRUE;
        words[Slot::AutoDestroy as usize] = TAG_TRUE;
        words[Slot::HttpIncoming as usize] = TAG_TRUE;
        words[StateData::ReadableBuffered.record_index()] = 0.0f64.to_bits();
        words
    };
    allocate_record(stream, &READABLE)
}

/// Mark a stream the general Readable constructor initialized. A receiver
/// that is no stream has no record, and gets none here.
pub(crate) fn mark_http_incoming(stream: f64) {
    if let Some(record) = record_of(stream) {
        store(
            record,
            Slot::HttpIncoming as usize,
            f64::from_bits(TAG_TRUE),
        );
    }
}

fn allocate_record(stream: f64, initial: &'static [u64; STREAM_RECORD_SLOT_COUNT]) -> bool {
    let Some(obj) = object_ptr_from_value(stream) else {
        return false;
    };
    let scope = crate::gc::RuntimeHandleScope::new();
    let obj = scope.root_raw_mut_ptr(obj);
    let meta =
        // A1_UNPROVEN: object_ptr_from_value(stream): a JS value, no type test (record-first: the receiver layout word; kind-A/B question for S0f).
        obj.with_mut_ptr::<ObjectHeader, _>(|o| unsafe { crate::object::object_meta_ensure(crate::meta_obj_runtime_born!(o), crate::object::MetaReason::RuntimeHandle) });
    if meta.is_null() {
        return false;
    }
    let word = unsafe { (*meta).native_state };
    let alias = crate::object::native_this_alias::is_alias_word(word);
    #[cfg(test)]
    if alias && super::native_hooks::stream_sabotage("record_displaces_alias") {
        return false;
    }
    if word != 0 && !alias {
        return false;
    }
    let previous = scope.root_nanbox_f64(f64::from_bits(word));
    let record = crate::array::js_array_alloc_with_length_exact(STREAM_RECORD_SLOT_COUNT as u32);
    // SAFETY: the fresh array spans the entire pointer-free template.
    unsafe {
        let elements = crate::array::array_elements_ptr(record);
        // GC_STORE_AUDIT(POINTER_FREE): undefined, booleans, null and zero only.
        std::ptr::copy_nonoverlapping(initial.as_ptr(), elements, STREAM_RECORD_SLOT_COUNT);
        crate::gc::layout_mark_unknown(record.cast());
    }
    if alias {
        store(
            record,
            Slot::NativeAlias as usize,
            previous.get_nanbox_f64(),
        );
    }
    let record_word = crate::value::JSValue::pointer(record as *const u8).bits();
    obj.with_mut_ptr::<ObjectHeader, _>(|o| unsafe {
        // A1_UNPROVEN: record-first: stream object layout word (kind-A/B question for S0f).
        let meta = crate::meta_read!(crate::meta_obj_runtime_born!(o as *mut _));
        crate::gc::satb_pre_store(std::ptr::addr_of!((*meta).native_state));
        (*meta).native_state = record_word;
        crate::gc::runtime_write_barrier_slot(
            meta as usize,
            &(*meta).native_state as *const _ as usize,
            record_word,
        );
    });
    true
}

/// `enumerable_state` sabotage: the pre-record shape, where runtime state was
/// an enumerable own property of the stream.
#[cfg(test)]
fn enumerable_state_sabotage(stream: f64, slot: usize, value: f64) {
    let Some(obj) = object_ptr_from_value(stream) else {
        return;
    };
    let data_name;
    let name = match SLOT_NAMES.get(slot) {
        Some(name) => *name,
        None => {
            data_name = format!("{:?}", STATE_DATA[slot - SLOT_COUNT]);
            data_name.as_str()
        }
    };
    let scope = crate::gc::RuntimeHandleScope::new();
    let obj = scope.root_raw_mut_ptr(obj);
    let value = scope.root_nanbox_f64(value);
    let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
    crate::object::js_object_set_field_by_name(
        obj.get_raw_mut_ptr::<ObjectHeader>(),
        key,
        value.get_nanbox_f64(),
    );
}

/// Test seam: every word of `stream`'s record, raw.
#[cfg(test)]
pub(crate) fn test_record_slot_bits(stream: f64) -> Option<Vec<u64>> {
    let record = record_of(stream)?;
    let elements = unsafe { crate::array::array_elements_ptr(record) };
    Some(
        (0..STREAM_RECORD_SLOT_COUNT)
            .map(|i| unsafe { *elements.add(i) })
            .collect(),
    )
}

/// Test seams: a slot no runtime path reads while a stream is idle.
#[cfg(test)]
pub(crate) fn test_write_inert_slot(stream: f64, value: f64) {
    write_slot(stream, Slot::NativeStreamOptions, value);
}

#[cfg(test)]
pub(crate) fn test_read_inert_slot(stream: f64) -> f64 {
    read_slot(stream, Slot::NativeStreamOptions)
        .unwrap_or(f64::from_bits(crate::value::TAG_UNDEFINED))
}

/// The state a response was born with, in its layout's private slot: `Some` on
/// the layout (the hole when it has none) and on a shape that descends from it
/// by key adds; on any other shape while the private key holds one.
pub(crate) fn response_own_state(obj: *const ObjectHeader) -> Option<u64> {
    use crate::object::{layout_desc::layout_id_of_word, runtime_layouts as rl};
    // SAFETY: a live object; a word naming the layout proves its fixed slots.
    unsafe {
        let layout = layout_id_of_word((*obj).parent_class_id);
        if crate::object::shapes::runtime_base_of_word(layout) == rl::SERVER_RESPONSE::WORD {
            let fields = (obj as *const u8).add(std::mem::size_of::<ObjectHeader>()) as *const u64;
            return Some(*fields.add(rl::response_slot::STATE as usize));
        }
        let key = rl::bound_runtime_symbol(&rl::NP_SYMBOL_HTTP_RESPONSE_STATE)?;
        crate::object::shaped_symbols::own_private(obj, key)
    }
}
/// The response's private state. Any other carrier (a subclass instance,
/// `ServerResponse.call(this, req)`) holds it in its traced record.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_response_state_get(owner: f64) -> f64 {
    crate::object::field_get_set::runtime_read_site::object_receiver(owner)
        .and_then(|obj| response_own_state(obj))
        .filter(|bits| *bits != crate::value::TAG_HOLE)
        .map(f64::from_bits)
        .or_else(|| read_slot(owner, Slot::HttpResponseState))
        .unwrap_or_else(|| f64::from_bits(TAG_UNDEFINED))
}
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_response_state_set(owner: f64, state: f64) {
    use crate::object::{layout_desc::layout_id_of_word, runtime_layouts as rl};
    let obj = crate::object::field_get_set::runtime_read_site::object_receiver(owner);
    // SAFETY: a live object; a word naming the layout proves its inline slot.
    unsafe {
        if let Some(obj) = obj
            && layout_id_of_word((*obj).parent_class_id) == rl::SERVER_RESPONSE::WORD
        {
            crate::object::store_object_field_slot(
                obj,
                rl::response_slot::STATE as usize,
                state.to_bits(),
            );
            return;
        }
    }
    write_slot(owner, Slot::HttpResponseState, state);
}

/// The private flags of a server request that has no native payload (its
/// object is its only state), else `undefined`.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_request_lean_flags(request: f64) -> f64 {
    let undefined = f64::from_bits(TAG_UNDEFINED);
    let Some(obj) = crate::object::field_get_set::runtime_read_site::object_receiver(request)
    else {
        return undefined;
    };
    // SAFETY: a live ordinary object.
    if unsafe { crate::native_payload::payload_cell_of_object(obj) }.is_some() {
        return undefined;
    }
    // A response keeps an array in this slot; only a request keeps a number.
    read_slot(request, Slot::HttpResponseState)
        .filter(|flags| crate::value::JSValue::from_bits(flags.to_bits()).is_number())
        .unwrap_or(undefined)
}
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_request_set_lean_flags(request: f64, flags: f64) {
    write_slot(request, Slot::HttpResponseState, flags);
}

#[test]
fn http_receivers_without_payloads_keep_distinct_lean_state() {
    use crate::object::node_http_prototypes as http;
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    let undef = f64::from_bits(TAG_UNDEFINED);
    let request = unsafe { http::js_node_http_incoming_message_create(undef) };
    unsafe { http::js_node_http_incoming_message_init(request, undef) };
    js_node_http_request_set_lean_flags(request, 3.0);
    assert_eq!(js_node_http_request_lean_flags(request), 3.0);
    assert_eq!(http::js_node_http_response_layout_receiver(request), 0);

    let response = unsafe { http::js_node_http_server_response_birth(undef, request) };
    let state = box_pointer(crate::array::js_array_alloc(0).cast());
    js_node_http_response_state_set(response, state);
    assert_eq!(http::js_node_http_response_layout_receiver(response), 1);
    assert_eq!(
        http::js_node_http_response_lean_state(response).to_bits(),
        state.to_bits()
    );
    assert_eq!(
        js_node_http_request_lean_flags(response).to_bits(),
        TAG_UNDEFINED
    );
}
