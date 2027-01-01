//! The steps of a flow, each with one look at the state of its stream
//! ([`Look`]) between two calls that can run code of the program.
//!
//! A step does what the general functions do for the state that nearly every
//! chunk meets: an object, or a Buffer of a stream of bytes, and no error, no
//! encoding, nothing corked, no write in flight and no write callback. It
//! decides that before it changes anything, and answers `None`, `false` or
//! [`Turn::General`] otherwise; the general function then runs.
use super::state_record::{Data, Look};
use super::*;
use crate::array::ArrayHeader;
use crate::gc::{RuntimeHandle, RuntimeHandleScope};

const UNDEFINED: f64 = f64::from_bits(TAG_UNDEFINED);

#[inline(always)]
fn any<const N: usize>(look: Look, flags: [Slot; N]) -> bool {
    flags.into_iter().any(|flag| look.on(flag))
}

#[inline(always)]
fn boolean(value: bool) -> f64 {
    f64::from_bits(if value { TAG_TRUE } else { TAG_FALSE })
}

/// The live array that `bits` names.
#[inline(always)]
fn list(bits: u64) -> Option<*mut ArrayHeader> {
    let header = crate::value::addr_class::pointer_value_header(bits)?;
    (crate::gc_type_is_array!(header.obj_type)
        && header.gc_flags & crate::gc::GC_FLAG_FORWARDED == 0)
        .then_some((bits & crate::value::POINTER_MASK) as *mut ArrayHeader)
}

/// The number of chunks in a list, 0 for one that was never made.
#[inline(always)]
fn count(bits: u64) -> Option<u32> {
    if bits == TAG_UNDEFINED {
        return Some(0);
    }
    // SAFETY: a live array.
    list(bits).map(|list| unsafe { (*list).length })
}

/// What `chunk` counts for: one in object mode, else the bytes of a Buffer.
/// `None` for the end, and for what a stream of bytes converts or refuses.
#[inline(always)]
fn units(object_mode: bool, chunk: f64) -> Option<f64> {
    if object_mode {
        return (chunk.to_bits() != TAG_NULL).then_some(1.0);
    }
    if JSValue::from_bits(chunk.to_bits()).is_any_string() || !write_state::is_plain_chunk(chunk) {
        return None;
    }
    let bytes = chunk_byte_len(chunk);
    (bytes > 0).then_some(bytes as f64)
}

// ─── Writable ────────────────────────────────────────────────────────────────

/// `write(chunk)` without encoding and callback: node's `_write`,
/// `writeOrBuffer` and `doWrite` for a chunk that is written at once.
pub(super) fn write(dest: &RuntimeHandle<'_>, chunk: &RuntimeHandle<'_>) -> Option<f64> {
    let look = Look::at(dest.get_nanbox_f64())?;
    // A codec takes its chunks itself.
    if native_hooks::hooks_of(dest.get_nanbox_f64()).is_some() {
        return None;
    }
    let state = look.data(false)?;
    let object_mode = look.on(Slot::WritableObjectMode);
    let len = units(object_mode, chunk.get_nanbox_f64())?;
    let refused = [
        Slot::WritableEnded,
        Slot::TransformEndPending,
        Slot::TransformFinishing,
        Slot::Destroyed,
        Slot::WritableWriting,
        Slot::ConstructPending,
    ];
    if !look.given(Slot::WritableFlag)
        || any(look, refused)
        || look.given(Slot::DestroyError)
        || look.given(Slot::ReadableError)
        || state.number(StateData::WritableCorked)? != 0.0
    {
        return None;
    }
    let length = state.number(StateData::WritableLength)?;
    state.number(StateData::WritableHwm)?;
    let transform = any(look, [Slot::TransformFlag, Slot::TransformPassThrough])
        || look.given(Slot::TransformCallback)
        || look.given(Slot::TransformFlush);
    state.set_number(StateData::WritableLength, length + len);
    look.flag(Slot::WritableWriting, TAG_TRUE);
    look.flag(Slot::WritableSync, TAG_TRUE);
    let encoding = if object_mode {
        UNDEFINED
    } else {
        literal_string_value(b"buffer")
    };
    let (stream, value) = (dest.get_nanbox_f64(), chunk.get_nanbox_f64());
    if transform {
        write_state::invoke_transform_write(stream, value, encoding, len, UNDEFINED);
    } else {
        invoke_writable_write(stream, value, encoding, len, UNDEFINED);
        emit_writable_chunk(dest.get_nanbox_f64(), chunk.get_nanbox_f64());
    }
    Some(end_write(dest.get_nanbox_f64()))
}

/// What `write()` answers, after `_write` returned.
#[inline(always)]
fn end_write(stream: f64) -> f64 {
    let numbers = Look::at(stream).and_then(|look| {
        let state = look.data(false)?;
        let length = state.number(StateData::WritableLength)?;
        Some((look, length, state.number(StateData::WritableHwm)?))
    });
    let Some((look, length, limit)) = numbers else {
        write_state::set_writable_sync(stream, false);
        return write_state::write_answer(stream);
    };
    look.flag(Slot::WritableSync, TAG_FALSE);
    let room = length < limit || length == 0.0;
    if !room {
        look.flag(Slot::WritableNeedDrain, TAG_TRUE);
    }
    let failed = look.on(Slot::Destroyed)
        || look.given(Slot::ReadableError)
        || look.given(Slot::DestroyError);
    boolean(room && !failed)
}

/// node's `onwrite(err)`, as the callback given to `_write`.
#[inline]
pub(super) fn onwrite(stream: f64, err: f64) -> bool {
    let Some(look) = Look::at(stream) else {
        return false;
    };
    let len = look
        .data(false)
        .and_then(|state| state.number(StateData::WritableWriteLen));
    !look.given(Slot::WritableWriteCallback)
        && len.is_some_and(|len| succeeded(err) && complete_seen(look, len))
}

/// node's `onwrite`: a write of `len` units without a callback completed in
/// the call of `_write`, and nothing has to follow it: no buffered write, no
/// 'drain', no `end()`, or their job is queued already.
#[inline]
pub(super) fn complete(stream: f64, len: f64, err: f64) -> bool {
    succeeded(err) && Look::at(stream).is_some_and(|look| complete_seen(look, len))
}

#[inline(always)]
fn succeeded(err: f64) -> bool {
    matches!(err.to_bits(), TAG_UNDEFINED | TAG_NULL)
}

#[inline(always)]
fn complete_seen(look: Look, len: f64) -> bool {
    if !look.on(Slot::WritableWriting)
        || !look.on(Slot::WritableSync)
        || count(look.bits(Slot::WritableBuffered)) != Some(0)
    {
        return false;
    }
    let Some(state) = look.data(false) else {
        return false;
    };
    let Some(length) = state.number(StateData::WritableLength) else {
        return false;
    };
    let left = (length - len).max(0.0);
    let queued = look.on(Slot::AfterWriteQueued);
    let settled = if look.on(Slot::WritableObjectMode) {
        queued
    } else {
        let ending = [
            Slot::WritableEnded,
            Slot::PipeEndPending,
            Slot::TransformEndPending,
        ];
        (queued || left != 0.0 || !look.on(Slot::WritableNeedDrain)) && !any(look, ending)
    };
    if !settled {
        return false;
    }
    look.flag(Slot::WritableWriting, TAG_FALSE);
    state.set_number(StateData::WritableLength, left);
    state.set_number(StateData::WritableWriteLen, 0.0);
    look.flag(Slot::WritableWriteCallback, TAG_UNDEFINED);
    true
}

/// Note the write in flight, which has no callback, before `_write` runs.
#[inline]
pub(super) fn note_write(stream: f64, len: f64) -> bool {
    let seen = Look::at(stream).and_then(|look| Some((look, look.data(false)?)));
    let Some((look, state)) = seen else {
        return false;
    };
    state.set_number(StateData::WritableWriteLen, len);
    look.flag(Slot::WritableWriteCallback, TAG_UNDEFINED);
    true
}

/// The end of a Transform's `_write`, after its value was pushed: completes
/// the write unless the readable side is full or ended.
#[inline]
pub(super) fn transform_wrote(stream: f64, len: f64, before: f64) -> bool {
    let Some(look) = Look::at(stream) else {
        return false;
    };
    let numbers = look.data(true).and_then(|state| {
        let length = state.number(StateData::ReadableBuffered)?;
        Some((length, state.number(StateData::ReadableHwm)?))
    });
    numbers.is_some_and(|(length, limit)| {
        !look.on(Slot::ReadableEnded)
            && (look.on(Slot::Ended) || before == length || length < limit)
            && complete_seen(look, len)
    })
}

// ─── Readable ────────────────────────────────────────────────────────────────

/// Does the readable side deliver chunks as they are: nothing ended, failed,
/// decoded or waited for?
#[inline(always)]
fn delivers(look: Look) -> bool {
    let stopped = [
        Slot::Destroyed,
        Slot::CloseEmitted,
        Slot::Ended,
        Slot::ConstructPending,
    ];
    !look.given(Slot::ReadableSideFlags)
        && !look.given(Slot::SourceRead)
        && !any(look, stopped)
        && !JSValue::from_bits(look.bits(Slot::ReadableEncoding)).is_any_string()
        && matches!(
            look.bits(Slot::ReadableReadInvoked),
            TAG_UNDEFINED | TAG_TRUE
        )
}

/// `stream.push(chunk)`: node's `addChunk`, then `maybeReadMore`.
pub(super) fn push(stream: f64, chunk: f64) -> Option<f64> {
    let look = Look::at(stream)?;
    let added = units(look.on(Slot::ReadableObjectMode), chunk)?;
    if !delivers(look) {
        return None;
    }
    let state = look.data(true)?;
    let length = state.number(StateData::ReadableBuffered)?;
    state.number(StateData::ReadableHwm)?;
    let waiting = count(look.bits(Slot::ReadablePending))?;
    let held = count(state.bits(StateData::ReadableChunks))?;
    // `should_defer_initial_data_emit` asks more only of a stream that has no
    // writable side. A Transform behind a source that flows in one tick has its
    // own resume waiting all that time.
    if look.on(Slot::ReadableResumeScheduled) && !look.given(Slot::WritableFlag) {
        return None;
    }
    let flowing = look.bits(Slot::ReadableFlowing) == TAG_TRUE;
    let live = flowing && !look.on(Slot::ReadableSync) && waiting == 0;
    if live && (length != 0.0 || held != 0) {
        return None;
    }
    let answered = look.bits(Slot::ReadableReadInvoked) == TAG_TRUE;
    if answered {
        look.flag(Slot::ReadableReadInvoked, TAG_UNDEFINED);
    }
    look.flag(Slot::ReadableLivePush, TAG_TRUE);
    let total = length + added;
    let scope = RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let chunk = scope.root_nanbox_f64(chunk);
    if live {
        queue_readable_event(stream.get_nanbox_f64());
        emit_readable_data(stream.get_nanbox_f64(), chunk.get_nanbox_f64());
    } else {
        state.set_number(StateData::ReadableBuffered, total);
        push_readable_buffered_chunk(stream.get_nanbox_f64(), chunk.get_nanbox_f64());
        queue_readable_event(stream.get_nanbox_f64());
        buffer_pending_readable_chunk(stream.get_nanbox_f64(), chunk.get_nanbox_f64());
        if flowing {
            read_more::schedule_flow(stream.get_nanbox_f64());
        }
    }
    let reads = |look: Look| {
        look.bits(Slot::ReadableReadInvoked) == TAG_TRUE
            || any(look, [Slot::ReadableReadingMore, Slot::ConstructPending])
    };
    if !Look::at(stream.get_nanbox_f64()).is_some_and(reads) {
        maybe_read_more(stream.get_nanbox_f64(), answered);
    }
    Some(push_chunk_backpressure_result(
        stream.get_nanbox_f64(),
        total,
    ))
}

/// How far [`flow`] came with one turn of `flow_buffered`'s loop.
pub(super) enum Turn {
    /// Nowhere: the general turn runs.
    General,
    /// `_read` was asked for more; the rest of the general turn runs.
    Read,
    /// The head of the buffer went out.
    Done,
}

/// The lists of a stream that flows, its state, and the units of its head.
struct Head {
    look: Look,
    state: Data,
    pending: *mut ArrayHeader,
    chunks: *mut ArrayHeader,
    units: f64,
}

#[inline(always)]
fn head(stream: f64) -> Option<Head> {
    let look = Look::at(stream)?;
    if !delivers(look) || look.bits(Slot::ReadableFlowing) != TAG_TRUE {
        return None;
    }
    let state = look.data(true)?;
    let pending = list(look.bits(Slot::ReadablePending))?;
    let chunks = list(state.bits(StateData::ReadableChunks))?;
    // A program reaches `state.buffer` and `Array.prototype`: a list with an
    // accessor runs its code when it is read or shifted.
    // SAFETY: live arrays.
    let plain = |list: *mut ArrayHeader| unsafe {
        (*list).length != 0 && crate::array::shift_is_dense(list)
    };
    if std::ptr::eq(pending, chunks) || !plain(pending) || !plain(chunks) {
        return None;
    }
    let first = crate::array::js_array_get_f64(pending, 0);
    let units = units(look.on(Slot::ReadableObjectMode), first)?;
    Some(Head {
        look,
        state,
        pending,
        chunks,
        units,
    })
}

/// One turn of node's `flow()`: `read()`, which asks `_read` for more first,
/// and the chunk goes out. `first` is the first turn of a flow.
pub(super) fn flow(
    stream: &RuntimeHandle<'_>,
    chunk: &RuntimeHandle<'_>,
    first: bool,
    has_hook: impl FnOnce(f64) -> bool,
) -> Turn {
    let Some(mut at) = head(stream.get_nanbox_f64()) else {
        return Turn::General;
    };
    let mut turn = Turn::General;
    if at.look.bits(Slot::ReadableReadInvoked) != TAG_TRUE {
        // SAFETY: a live array of the runtime.
        let alone = first && unsafe { (*at.pending).length } == 1;
        // A throw of `_read` loses the only chunk of a stream of bytes.
        if alone && !at.look.on(Slot::ReadableObjectMode) {
            return turn;
        }
        let numbers = (
            at.state.number(StateData::ReadableBuffered),
            at.state.number(StateData::ReadableHwm),
        );
        let (Some(length), Some(limit)) = numbers else {
            return turn;
        };
        if length == 0.0 || length - at.units < limit {
            if has_hook(stream.get_nanbox_f64()) && !ask_for_more(stream) {
                return turn;
            }
            turn = Turn::Read;
            let Some(again) = head(stream.get_nanbox_f64()) else {
                return turn;
            };
            at = again;
        }
    }
    let Some(length) = at.state.number(StateData::ReadableBuffered) else {
        return turn;
    };
    // SAFETY: `head` saw that both lists are live, dense and not empty, and
    // nothing ran since. A dense shift does not collect.
    let emptied = unsafe {
        chunk.set_nanbox_f64(crate::array::shift_dense(at.pending));
        crate::array::shift_dense(at.chunks);
        (*at.chunks).length == 0
    };
    let left = if emptied {
        0.0
    } else {
        (length - at.units).max(0.0)
    };
    at.state.set_number(StateData::ReadableBuffered, left);
    emit_readable_data_unchecked(stream.get_nanbox_f64(), chunk.get_nanbox_f64());
    Turn::Done
}

/// `invoke_read_once` for a side that [`delivers`] and has no `_read` in
/// flight. False when nothing was called.
#[inline(always)]
fn ask_for_more(stream: &RuntimeHandle<'_>) -> bool {
    let Some(read) = resolve_read_callback(stream.get_nanbox_f64()) else {
        return false;
    };
    let Some(look) = Look::at(stream.get_nanbox_f64()) else {
        return false;
    };
    look.flag(Slot::ReadableReadInvoked, TAG_TRUE);
    look.flag(Slot::ReadableSync, TAG_TRUE);
    // An accessor `_read` can change the mark while it is looked up.
    let limit = look
        .data(true)
        .and_then(|state| state.number(StateData::ReadableHwm))
        .or_else(|| get_hidden_value(stream.get_nanbox_f64(), hidden_hwm_key()))
        .unwrap_or_else(|| default_hwm(false));
    call_read(stream, read, limit);
    true
}

/// Call `_read`, whose flags are set, and clear `kSync` behind it.
pub(super) fn call_read(s: &RuntimeHandle<'_>, read: f64, size: f64) {
    let args = [size];
    let result = crate::exception::catch_js_throw(|| unsafe {
        crate::closure::native_call_value_this(
            read,
            crate::closure::JsThis::from_f64(s.get_nanbox_f64()),
            args.as_ptr(),
            1,
        )
    });
    if let Err(error) = result {
        // A falsy value is no error: with `autoDestroy: false` nothing happens.
        if stream_auto_destroy_enabled(s.get_nanbox_f64()) || crate::value::js_is_truthy(error) != 0
        {
            read_more::mark_read_failed(s.get_nanbox_f64());
        }
        proto_methods::error_or_destroy(s.get_nanbox_f64(), error);
    }
    set_hidden_value(
        s.get_nanbox_f64(),
        Slot::ReadableSync,
        f64::from_bits(TAG_FALSE),
    );
}
