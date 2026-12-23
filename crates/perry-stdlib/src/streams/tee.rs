//! #5989 `readable.tee()` — Web Streams `ReadableStreamTee`. Split out of
//! `streams.rs` to keep that file under the file-size gate.
//!
//! A tee'd source stream stays LIVE and is driven lazily by reads on its two
//! branches: a branch read with an empty queue pulls the source (`maybe_pull`
//! routes tee-branch pulls to the source), and each chunk the source enqueues
//! fans out to BOTH branches (see the hooks in `controller_enqueue` /
//! `controller_close` / `controller_error`).

use super::state::{alloc_rs, rs_rec, with_rs, RsRef};
use super::{
    build_iter_result, byob, close_pending, js_promise_resolve, readable_clear_algorithms,
    stream_id, stream_value, throw_type_error, ReadableState, ReadableStreamData,
};
use perry_runtime::array::{js_array_alloc, js_array_push};
use perry_runtime::closure::ClosureHeader;
use perry_runtime::value::JSValue;

/// Sentinel `reader_handle` stamped on a tee'd source so it can't be read
/// directly (spec: `tee()` acquires a reader on the source). It is never a real
/// reader record, so reader lookups against it resolve to `None`.
const TEE_LOCK_SENTINEL: usize = usize::MAX;

pub(super) fn tee_branches_of(source: usize) -> Option<(usize, usize)> {
    with_rs(RsRef(source), |s| s.tee_branches()).flatten()
}

pub(super) fn tee_source_of(branch: usize) -> Option<usize> {
    with_rs(RsRef(branch), |s| s.tee_source()).flatten()
}

/// Deliver one chunk to a single tee branch: hand it to a parked read if one is
/// waiting, else queue it. Mirrors the default-reader path of
/// `js_readable_stream_controller_enqueue`.
pub(super) unsafe fn tee_deliver(branch: usize, chunk_bits: u64, is_byte: bool) {
    if super::native::collect_chunk(branch, chunk_bits)
        || tee_source_enqueue(branch, f64::from_bits(chunk_bits), chunk_bits, is_byte)
    {
        return;
    }
    // A parked BYOB read takes the bytes directly (mirrors the
    // default-reader-vs-BYOB order in `js_readable_stream_controller_enqueue`).
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let held = super::state::Held::new(&scope, branch);
    if is_byte && byob::service_pending_with_chunk(branch, chunk_bits) {
        if byob::has_pending(held.id()) {
            super::maybe_pull(held.id());
        }
        return;
    }
    let popped = {
        match rs_rec(RsRef(branch)).as_deref_mut() {
            Some(s) if s.state == ReadableState::Readable => {
                if let Some(p) = s.shift_read_request() {
                    Some(p)
                } else {
                    let size = if is_byte {
                        byob::chunk_byte_length(chunk_bits)
                    } else {
                        1.0
                    };
                    s.push_chunk(chunk_bits, size);
                    None
                }
            }
            _ => None,
        }
    };
    if let Some(p) = popped {
        let scope = perry_runtime::gc::RuntimeHandleScope::new();
        let promise = scope.root_raw_mut_ptr(p);
        let result = build_iter_result(chunk_bits, false);
        js_promise_resolve(promise.get_raw_mut_ptr(), f64::from_bits(result));
    }
}

/// A branch has live read demand: a parked default read, a parked BYOB read, or
/// a read on a tee of the branch itself.
fn tee_branch_demand(a: usize, b: usize) -> bool {
    if [a, b].iter().any(|&id| {
        with_rs(RsRef(id), |s| {
            !(s.read_request_count() == 0) || s.body_consumer.is_some()
        })
        .unwrap_or(false)
    }) {
        return true;
    }
    [a, b]
        .iter()
        .any(|&id| byob::has_pending(id) || tee_source_read_waits(id))
}

/// The tee of `source` has a read parked on it: a branch waits and no queued
/// chunk is on its way there.
pub(super) fn tee_source_read_waits(source: usize) -> bool {
    tee_branches_of(source).is_some_and(|(a, b)| {
        with_rs(RsRef(source), |s| s.chunks_empty()) == Some(true) && tee_branch_demand(a, b)
    })
}

/// `source`, or a branch of it that is itself a tee's source, holds a chunk
/// that its waiting branches have not received yet.
pub(super) fn tee_delivery_pending(source: usize) -> bool {
    tee_branches_of(source).is_some_and(|(a, b)| {
        with_rs(RsRef(source), |s| !s.chunks_empty()) == Some(true) && tee_branch_demand(a, b)
            || tee_delivery_pending(a)
            || tee_delivery_pending(b)
    })
}

/// The tee'd source closed — close both branches (each drains its queue first,
/// per `js_reader_read`'s close-after-last-chunk handling) and drop the links.
pub(super) unsafe fn tee_close_branches(source: usize) {
    let Some((a, b)) = tee_branches_of(source) else {
        return;
    };
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let [source, a, b] = [source, a, b].map(|id| super::state::Held::new(&scope, id));
    for branch in [&a, &b] {
        if byob::parked_filled(branch.id()) > 0 {
            let _ = byob::error_partial_read(branch.id(), byob::PARTIAL_READ);
            continue;
        }
        let branch = branch.id();
        let queue_empty = {
            match rs_rec(RsRef(branch)).as_deref_mut() {
                Some(s) => {
                    if s.state == ReadableState::Readable {
                        s.state = ReadableState::Closed;
                    }
                    s.chunks_empty()
                }
                None => true,
            }
        };
        if tee_branches_of(branch).is_some() {
            // The branch is itself a tee's source: its branches find the close.
            tee_schedule_pull(branch);
        } else if queue_empty {
            let scope = perry_runtime::gc::RuntimeHandleScope::new();
            let branch = super::state::Held::new(&scope, branch);
            byob::resolve_reader_closed(branch.id());
            close_pending(branch.id());
        }
    }
    settle_cancellations(&a, &b);
    tee_unlink(source.id(), a.id(), b.id());
}

/// The tee'd source errored: error both branches and drop the links.
pub(super) unsafe fn tee_error_branches(source: usize, reason_bits: u64) {
    let Some((a, b)) = tee_branches_of(source) else {
        return;
    };
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let reason = scope.root_nanbox_u64(reason_bits);
    let [source, a, b] = [source, a, b].map(|id| super::state::Held::new(&scope, id));
    for branch in [&a, &b] {
        super::controller::error_if_open(branch.id(), reason.get_nanbox_f64());
    }
    settle_cancellations(&a, &b);
    tee_unlink(source.id(), a.id(), b.id());
}

fn tee_unlink(source: usize, a: usize, b: usize) {
    with_rs(RsRef(source), |s| {
        s.set_tee_branches(None);
        s.tee_started = false;
    });
    for branch in [a, b] {
        with_rs(RsRef(branch), |s| s.set_tee_source(None));
    }
    // #6602: the unlinked source is terminal (close flow: Closed and drained
    // by pull discovery; error flow: stamped Errored above) — retire its id.
    // Its `TEE_LOCK_SENTINEL` reader_handle matches no reader record.
    // Terminal source (closed and drained, errored, or canceled through both
    // branches): its controller's ClearAlgorithms step.
    readable_clear_algorithms(source);
}

/// Enqueue on a tee'd SOURCE: the chunk stays in the source queue (spec size
/// accounting included) and branches receive it only through the demand-driven
/// pull cycle. The old eager fan-out pre-filled both branch queues at
/// producer-flush time, so consumer reads resolved at attach with zero pull
/// ticks — reordering promise chains racing the stream (Next.js cold-start
/// head reorder). Returns false when the stream is not a tee source.
pub(super) unsafe fn tee_source_enqueue(
    id: usize,
    chunk: f64,
    chunk_bits: u64,
    is_byte_stream: bool,
) -> bool {
    if tee_branches_of(id).is_none() {
        return false;
    }
    // Per spec the strategy's size(chunk) runs once at enqueue time (same
    // accounting as the non-tee enqueue path).
    let size_cb = {
        rs_rec(RsRef(id))
            .as_deref()
            .map(|s| s.strategy_size_cb())
            .unwrap_or(0)
    };
    let (size, id, chunk_bits) = if size_cb != 0 {
        // size() is JS: the source and the chunk are rooted across it.
        let scope = perry_runtime::gc::RuntimeHandleScope::new();
        let held = super::state::Held::new(&scope, id);
        let chunk_root = scope.root_nanbox_u64(chunk_bits);
        let size =
            super::readable_strategy_size_to_number(perry_runtime::closure::js_closure_call1(
                size_cb as *const ClosureHeader,
                perry_runtime::closure::plain_call_receiver(),
                chunk,
            ));
        if size.is_nan() || size < 0.0 || size.is_infinite() {
            super::throw_invalid_readable_strategy_size(held.id(), size);
        }
        (size, held.id(), chunk_root.get_nanbox_u64())
    } else if is_byte_stream {
        (byob::chunk_byte_length(chunk_bits), id, chunk_bits)
    } else {
        (1.0, id, chunk_bits)
    };
    {
        if let Some(s) = rs_rec(RsRef(id)).as_deref_mut() {
            if s.state == ReadableState::Readable {
                s.push_chunk(chunk_bits, size);
            }
        }
    }
    tee_schedule_pull(id);
    true
}

/// Schedule ONE tee pull cycle as a microtask job. Spec/Node tick parity
/// (streamhops.js): every chunk — including chunks already buffered in the
/// source at `tee()` time — travels `sourceReader.read().then(fanout)`, a real
/// promise-reaction cycle, before a branch read resolves. Resolving branch
/// reads synchronously, a tick early, reorders promise chains racing the stream.
/// Mark a pull cycle of tee `source` as queued; false when one already is
/// (one job per source at a time).
fn tee_begin_pull(source: usize) -> bool {
    with_rs(RsRef(source), |s| {
        !std::mem::replace(&mut s.tee_pulling, true)
    })
    .unwrap_or(true)
}

pub(super) unsafe fn tee_schedule_pull(source: usize) {
    if !tee_begin_pull(source) {
        return;
    }
    let job = perry_runtime::closure::js_closure_alloc(
        perry_runtime::fn_info!(tee_pull_microtask, 0; with_declared(0)),
        1,
    );
    super::capture_stream(job, 0, source);
    perry_runtime::builtins::js_queue_microtask(job as i64);
}

/// Demand-initiated pull entry — a branch read parked against an empty branch
/// queue (`maybe_pull` routing). On a COLD, UNBUFFERED pipeline Node pays TWO
/// microtask hops before that read resolves: the `sourceReader.read()` promise
/// resolution plus the `.then(fanout)` reaction (streamsuite first-delivery
/// cadence: node's first chunk lands after t2, Perry's landed after t1 — the
/// one-hop-short residual behind the Next.js RSC Flight row-reorder). Once
/// the pipeline has delivered, Node's stages overlap and a mid-stream re-park
/// resolves on the one-hop cadence — so only the cold-start entry pays the
/// extra hop. CHAINED cycles and producer-side arrivals keep their existing
/// calibrated cadence throughout.
pub(super) unsafe fn tee_schedule_pull_demand(source: usize) {
    if with_rs(RsRef(source), |s| s.tee_started).unwrap_or(false) {
        tee_schedule_pull(source);
        return;
    }
    // A source that was already buffered before `tee()` is not a cold pull
    // pipeline: `sourceReader.read()` can consume its first chunk immediately,
    // so Node pays only the queued fanout/reaction cycle. Sending that case
    // through `tee_demand_hop` added a third observable promise generation
    // (test_gap_stream_tee_tick_parity: first delivery after t2 instead of
    // Node's t1). Keep the extra cold-start hop only for an empty source whose
    // producer still has to run; that is the Flight cadence #6657 calibrated.
    let has_buffered_chunk = rs_rec(RsRef(source))
        .as_deref()
        .map(|s| !s.chunks_empty())
        .unwrap_or(false);
    if has_buffered_chunk {
        tee_schedule_pull(source);
        return;
    }
    tee_start_pull(source);
}

fn tee_start_pull(source: usize) {
    if !tee_begin_pull(source) {
        return;
    }
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let source = super::state::Held::new(&scope, source);
    let job = perry_runtime::closure::js_closure_alloc(
        perry_runtime::fn_info!(tee_demand_hop, 0; with_declared(0)),
        1,
    );
    super::capture_stream(job, 0, source.id());
    perry_runtime::builtins::js_queue_microtask(job as i64);
}

/// The extra demand-entry hop: hand off to the real pull job one microtask
/// later. `tee_pulling` stays set across the hop (single-threaded microtask
/// dispatch — the remove+insert below has no interleaving window), so
/// coalescing against enqueue/close reroutes keeps working.
extern "C" fn tee_demand_hop(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
) -> f64 {
    unsafe {
        let source = super::captured_stream(closure, 0);
        with_rs(RsRef(source), |s| s.tee_pulling = false);
        tee_schedule_pull(source);
    }
    f64::from_bits(0x7FFC_0000_0000_0001) // TAG_UNDEFINED
}

/// The extra tick a byte-stream tee's CHAINED pull pays before the next
/// cycle (see the chain decision in `tee_pull_microtask`).
extern "C" fn tee_byte_chain_hop(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
) -> f64 {
    unsafe {
        let source = super::captured_stream(closure, 0);
        tee_schedule_pull(source);
    }
    f64::from_bits(0x7FFC_0000_0000_0001) // TAG_UNDEFINED
}

extern "C" fn tee_close_tick(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
) -> f64 {
    unsafe {
        let source = super::captured_stream(closure, 0);
        tee_close_branches(source);
    }
    f64::from_bits(0x7FFC_0000_0000_0001) // TAG_UNDEFINED
}

extern "C" fn tee_pull_microtask(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
) -> f64 {
    let undef = f64::from_bits(0x7FFC_0000_0000_0001); // TAG_UNDEFINED
    unsafe {
        let source = super::captured_stream(closure, 0);
        with_rs(RsRef(source), |s| s.tee_pulling = false);
        let Some((a, b)) = tee_branches_of(source) else {
            return undef;
        };
        // Deliver ONLY when a branch actually has a parked read: a consumer
        // busy with synchronous work between reads must find its next read
        // PENDING at attach (paying the pull cycle, like Node) — never a
        // pre-filled queue. A fast consumer parks before the next cycle runs,
        // keeping Node's one-chunk-per-tick cadence.
        if !tee_branch_demand(a, b) {
            // The outermost source may hold an error that waited for the chunk
            // just delivered here.
            let mut outer = source;
            while let Some(next) = tee_source_of(outer) {
                outer = next;
            }
            super::pull::raise_error_after_chunks(outer);
            return undef;
        }
        // The delivery below allocates and settles reads: the source and its
        // branches are read back from their roots.
        let scope = perry_runtime::gc::RuntimeHandleScope::new();
        let [source, a, b] = [source, a, b].map(|id| super::state::Held::new(&scope, id));
        // Pop ONE chunk per cycle — per-chunk reaction cadence, like the
        // spec's per-read pull loop.
        let (chunk, closed, is_byte) = {
            match rs_rec(RsRef(source.id())).as_deref_mut() {
                Some(s) => (
                    s.pop_chunk(),
                    s.state == ReadableState::Closed,
                    s.is_byte_stream,
                ),
                None => (None, true, false),
            }
        };
        let chunk = chunk.map(|bits| scope.root_nanbox_u64(bits));
        // A tee source read is consumer progress, including a pending read
        // on an empty transform output. Use the same backpressure release as
        // default/BYOB readers and pipeTo so parked transform writes can run.
        super::transform::transform_release_writes(source.id());
        match chunk {
            Some(bits) => {
                // Pipeline is warm from the first delivery on — later
                // demand entries skip the cold-start hop.
                with_rs(RsRef(source.id()), |s| s.tee_started = true);
                // Spec order: branch-a sees the chunk before branch-b,
                // regardless of which branch's read triggered the pull.
                // Byte tees clone the chunk for branch-b (CloneAsUint8Array)
                // so the two branches never share a mutable buffer.
                let b_bits = if is_byte {
                    byob::clone_byte_chunk(bits.get_nanbox_u64())
                } else {
                    bits.get_nanbox_u64()
                };
                let b_bits = scope.root_nanbox_u64(b_bits);
                tee_deliver(a.id(), bits.get_nanbox_u64(), is_byte);
                tee_deliver(b.id(), b_bits.get_nanbox_u64(), is_byte);
                // Chain the next cycle while the source has backlog or a
                // pending close; the demand gate at the cycle's entry keeps
                // pre-fill from ever happening.
                let (empty, closed) = rs_rec(RsRef(source.id()))
                    .as_deref()
                    .map(|s| (s.chunks_empty(), s.state == ReadableState::Closed))
                    .unwrap_or((true, false));
                if !empty || closed || tee_branch_demand(a.id(), b.id()) {
                    if is_byte && !(empty && closed) {
                        // Byte-stream tee (bytetee.js): Node's CHAINED pulls
                        // pay one extra tick per cycle (the byte path's
                        // clone/view hop); the first demand pull does not,
                        // and neither does the CLOSE-discovery cycle after
                        // the last chunk (node's done lands one tick after
                        // the final delivery pair). Each extra hop cedes a
                        // task-generation to racing promise cascades (the
                        // Next.js module-require chain must win that race).
                        let job = perry_runtime::closure::js_closure_alloc(
                            perry_runtime::fn_info!(tee_byte_chain_hop, 0; with_declared(0)),
                            1,
                        );
                        super::capture_stream(job, 0, source.id());
                        perry_runtime::builtins::js_queue_microtask(job as i64);
                    } else {
                        tee_schedule_pull(source.id());
                    }
                }
                // The read took a chunk: the source may want another.
                super::maybe_pull(source.id());
            }
            None if closed => {
                if is_byte {
                    // Byte-stream tee: Node closes the branches PROMPTLY
                    // (bytetee.js: done right after the last chunk), unlike
                    // the default-stream tee below.
                    tee_close_branches(source.id());
                    return undef;
                }
                // Node tick parity: the DEFAULT tee branch close lands only
                // after ALL currently-pending promise microtasks (teedone.js:
                // DONE scales with metronome length — t5/t11/t19 for
                // 6/12/20-tick chains), i.e. it travels the nextTick queue,
                // which runs when the microtask queue exhausts. A plain
                // (non-tee) stream's close stays prompt. Defer via nextTick.
                let job = perry_runtime::closure::js_closure_alloc(
                    perry_runtime::fn_info!(tee_close_tick, 0; with_declared(0)),
                    1,
                );
                super::capture_stream(job, 0, source.id());
                perry_runtime::builtins::js_queue_next_tick(job as i64);
            }
            None => super::maybe_pull(source.id()),
        }
    }
    undef
}

/// `readable.tee()` — Web Streams `ReadableStreamTee`. The source stays LIVE and
/// is pulled lazily by reads on the two returned branches: a branch read with an
/// empty queue pulls the source (`maybe_pull` routes tee-branch pulls to the
/// source), and each chunk the source enqueues fans out to BOTH branches. The
/// previous implementation snapshot-drained the source's current buffer and
/// closed it, which yielded two empty branches for a pull-driven source (e.g.
/// react-server-dom's RSC flight producer, which only produces on pull) — #5989.
pub(crate) unsafe fn tee_readable_stream(source: RsRef) -> (RsRef, RsRef) {
    let (a, b) = tee_readable_stream_ids(source.0);
    (RsRef(a), RsRef(b))
}

unsafe fn tee_readable_stream_ids(id: usize) -> (usize, usize) {
    let mut was_locked = false;
    let mut is_byte_stream = false;
    let mut source_state = ReadableState::Readable;
    {
        match rs_rec(RsRef(id)).as_deref_mut() {
            Some(s) if s.reader_handle().is_none() => {
                is_byte_stream = s.is_byte_stream;
                source_state = s.state;
                // Keep the source LIVE — lock it against direct reads but leave
                // its state + queue + pull_cb intact so branch reads can drive
                // it. Buffered chunks are NOT copied into the branches: each
                // travels a tee pull cycle (see `tee_schedule_pull`) so branch
                // reads resolve with Node's tick cadence.
                s.set_reader_handle(Some(TEE_LOCK_SENTINEL));
            }
            Some(_) => {
                was_locked = true;
            }
            None => {}
        }
    };
    if was_locked {
        throw_type_error("ReadableStream is locked");
    }

    // Only an errored source yields terminal branches immediately. A CLOSED
    // source still has its buffered chunks delivered through pull cycles; the
    // close is discovered by the pull that finds the queue empty.
    let errored = source_state == ReadableState::Errored;
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let source = super::state::Held::new(&scope, id);
    let [a, b] = [(); 2].map(|()| {
        // No own pull_cb: a branch read pulls the SOURCE via the tee link
        // (see `maybe_pull`). highWaterMark 0 so every read that finds an
        // empty queue triggers a source pull.
        let mut branch = ReadableStreamData::new(0.0, is_byte_stream);
        branch.started = true;
        if errored {
            branch.state = ReadableState::Errored;
        }
        super::state::Held::new(&scope, alloc_rs(branch, [0; 4]).0)
    });
    if errored {
        // An errored source's branches must carry its rejection reason.
        if let Some(error) = with_rs(RsRef(source.id()), |s| s.error_value()) {
            for branch in [&a, &b] {
                with_rs(RsRef(branch.id()), |s| s.set_error_value(error));
            }
        }
        return (a.id(), b.id());
    }
    with_rs(RsRef(source.id()), |s| {
        s.set_tee_branches(Some((a.id(), b.id())))
    });
    for branch in [&a, &b] {
        with_rs(RsRef(branch.id()), |s| s.set_tee_source(Some(source.id())));
    }

    // A buffered default tee starts pulling in the branches' startup
    // reaction. Byte branches wait for demand, and an empty source
    // already pays the startup hop when the first read parks.
    if !is_byte_stream && rs_rec(RsRef(source.id())).is_some_and(|s| !s.chunks_empty()) {
        tee_start_pull(source.id());
    }
    (a.id(), b.id())
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_readable_stream_tee(stream_handle: f64) -> f64 {
    let (a, b) = tee_readable_stream_ids(stream_id(stream_handle));
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let branches = [a, b].map(|id| super::state::Held::new(&scope, id));
    let arr = scope.root_raw_mut_ptr(js_array_alloc(2));
    for branch in &branches {
        js_array_push(
            arr.get_raw_mut_ptr(),
            JSValue::from_bits(stream_value(branch.id()).to_bits()),
        );
    }
    f64::from_bits(JSValue::object_ptr(arr.get_raw_mut_ptr()).bits())
}

/// A cancelled branch leaves its sibling live. Only cancelling both branches
/// cancels the source, with both reasons, and both promises then follow the
/// source's cancel(). False when `branch` is no tee branch.
pub(super) unsafe fn tee_cancel_branch(
    branch: usize,
    promise: *mut super::Promise,
    reason: f64,
) -> bool {
    let Some(source) = tee_source_of(branch) else {
        return false;
    };
    let Some((a, b)) = tee_branches_of(source) else {
        return false;
    };
    with_rs(RsRef(branch), |s| {
        s.set_tee_cancel_promise(Some(promise));
        s.set_tee_cancel_reason(reason);
    });
    if ![a, b]
        .iter()
        .all(|&id| with_rs(RsRef(id), |s| s.canceled).unwrap_or(true))
    {
        return true;
    }
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let [source, a, b] = [source, a, b].map(|id| super::state::Held::new(&scope, id));
    let reasons = scope.root_raw_mut_ptr(js_array_alloc(2));
    for branch in [&a, &b] {
        let reason = with_rs(RsRef(branch.id()), |s| s.tee_cancel_reason())
            .unwrap_or(f64::from_bits(super::TAG_UNDEFINED));
        js_array_push(
            reasons.get_raw_mut_ptr(),
            JSValue::from_bits(reason.to_bits()),
        );
    }
    let cancelled = scope.root_raw_mut_ptr(super::js_readable_stream_cancel_inner(
        stream_value(source.id()),
        f64::from_bits(JSValue::object_ptr(reasons.get_raw_mut_ptr()).bits()),
        true,
    ));
    for branch in [&a, &b] {
        if let Some(promise) = take_cancel_promise(branch.id()) {
            super::js_promise_resolve_with_promise(promise, cancelled.get_raw_mut_ptr());
        }
    }
    tee_unlink(source.id(), a.id(), b.id());
    true
}

fn take_cancel_promise(branch: usize) -> Option<*mut super::Promise> {
    with_rs(RsRef(branch), |s| {
        let promise = s.tee_cancel_promise();
        s.set_tee_cancel_promise(None);
        promise
    })
    .flatten()
}

/// The source ended: a branch cancelled alone has nothing left to wait for.
unsafe fn settle_cancellations(a: &super::state::Held<'_>, b: &super::state::Held<'_>) {
    for branch in [a, b] {
        if let Some(promise) = take_cancel_promise(branch.id()) {
            js_promise_resolve(promise, f64::from_bits(super::TAG_UNDEFINED));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tee_read_releases_transform_backpressure() {
        let _serial = super::super::tests::serial_guard();
        let undefined = f64::from_bits(super::super::TAG_UNDEFINED);
        unsafe {
            let transform = super::super::js_transform_stream_new(
                undefined, undefined, undefined, undefined, undefined,
            );
            let source =
                super::super::stream_id(super::super::js_transform_stream_readable(transform));
            let writable =
                super::super::stream_id(super::super::js_transform_stream_writable(transform));
            let (first, second) = tee_readable_stream_ids(source);
            let first =
                super::super::js_readable_stream_get_reader(super::super::stream_value(first));
            let second =
                super::super::js_readable_stream_get_reader(super::super::stream_value(second));

            let write = super::super::transform::transform_write(writable, 1.0);
            perry_runtime::promise::js_promise_run_microtasks();
            assert_eq!(perry_runtime::promise::js_promise_state(write), 0);

            let first_read = super::super::js_reader_read(first);
            perry_runtime::promise::js_promise_run_microtasks();
            assert_eq!(perry_runtime::promise::js_promise_state(first_read), 1);
            assert_eq!(perry_runtime::promise::js_promise_state(write), 1);

            let second_read = super::super::js_reader_read(second);
            perry_runtime::promise::js_promise_run_microtasks();
            assert_eq!(perry_runtime::promise::js_promise_state(second_read), 1);

            let write = super::super::transform::transform_write(writable, 2.0);
            perry_runtime::promise::js_promise_run_microtasks();
            assert_eq!(perry_runtime::promise::js_promise_state(write), 0);
            let first_read = super::super::js_reader_read(first);
            perry_runtime::promise::js_promise_run_microtasks();
            assert_eq!(perry_runtime::promise::js_promise_state(first_read), 1);
            assert_eq!(perry_runtime::promise::js_promise_state(write), 1);

            let second_read = super::super::js_reader_read(second);
            perry_runtime::promise::js_promise_run_microtasks();
            assert_eq!(perry_runtime::promise::js_promise_state(second_read), 1);
            super::super::js_reader_cancel(first, undefined);
            super::super::js_reader_cancel(second, undefined);
            perry_runtime::promise::js_promise_run_microtasks();
        }
    }
}
