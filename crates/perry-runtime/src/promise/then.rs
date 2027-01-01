//! Promise allocation, settlement (resolve/reject), and chaining
//! (`then`/`catch`/`finally`). See `super` for the shared task queue
//! and Promise type, and `super::reactions` for the settle-listener /
//! overflow-reaction side tables.

use super::reactions::{
    enqueue_overflow_reactions, promise_take_overflow_reactions, promise_take_settle_listeners,
    push_overflow_reaction,
};
use super::*;

#[inline]
pub(super) unsafe fn store_promise_jsvalue_slot(promise: *mut Promise, slot: *mut f64, value: f64) {
    // The caller holds the live promise: its header carries the generation proof.
    crate::gc::runtime_store_resolved_gc_heap_word_slot(
        promise as usize,
        slot as usize,
        value.to_bits(),
    );
}

/// Gives rejected `promise`, which no reaction has read yet, another reason.
///
/// # Safety
/// `promise` is a live rejected Promise.
pub(crate) unsafe fn replace_reason(promise: *mut Promise, reason: f64) {
    store_promise_jsvalue_slot(promise, std::ptr::addr_of_mut!((*promise).reason), reason);
}

#[inline]
pub(super) unsafe fn store_promise_closure_slot(
    promise: *mut Promise,
    slot: *mut ClosurePtr,
    value: ClosurePtr,
) {
    // GC_STORE_AUDIT(BARRIERED): Promise raw closure fields are GC heap words.
    // Pointer-width: `on_fulfilled`, `on_rejected` and `next` are adjacent
    // four-byte fields on wasm32.
    crate::gc::runtime_store_resolved_gc_ptr_slot(promise as usize, slot as usize, value as usize);
}

#[inline]
pub(super) unsafe fn store_promise_next_slot(
    promise: *mut Promise,
    slot: *mut *mut Promise,
    value: *mut Promise,
) {
    // GC_STORE_AUDIT(BARRIERED): Promise raw next fields are GC heap words.
    crate::gc::runtime_store_resolved_gc_ptr_slot(promise as usize, slot as usize, value as usize);
}

// Unhandled-rejection tracking (HostPromiseRejectionTracker) lives in
// `super::rejection`: the reject path calls `track_unhandled_rejection`, every
// reaction-attaching path calls `mark_rejection_handled`, and codegen drives
// the per-checkpoint report (`js_promise_process_rejections`).
use super::rejection::{is_internally_handled, mark_rejection_handled, track_unhandled_rejection};

/// Allocate a new Promise
#[unsafe(no_mangle)]
pub extern "C" fn js_promise_new() -> *mut Promise {
    js_promise_new_with_parent(ptr::null_mut())
}

/// Allocate a new Promise, recording `parent` so `v8.promiseHooks` `init`
/// callbacks (#3139) receive the parent promise.
pub(crate) fn js_promise_new_with_parent(parent: *mut Promise) -> *mut Promise {
    js_promise_new_with_parent_impl(parent, false)
}

/// Allocate a Promise that will cross a thread boundary as a raw address
/// (`spawn`, `Atomics.waitAsync`, every stdlib `fetch`/db/ws request that
/// settles through the stdlib pump): referenced only by a `usize` inside a
/// worker future or a pending-result queue, which no root scanner visits.
///
/// Two properties follow, and this constructor owns both (#9552):
///
///   * **Non-moving.** A nursery resident is destroyed by the copied-minor
///     from-space flip regardless of its PIN flag (the flip resets
///     eden/survivor blocks wholesale; only root-reachable pins force the
///     fallback). Malloc space is non-moving, so these promises are
///     allocated there unconditionally.
///   * **Rooted until it settles.** Nothing on the JS side points AT a
///     pending promise whose only consumer is an `await` continuation —
///     `P.on_fulfilled = step` and `P.next = N` are edges OUT of `P`, and the
///     worker's `usize` is invisible to the collector. Both sweep paths honor
///     `GC_FLAG_PINNED`, so the constructor pins here and the settlement
///     paths (`js_promise_resolve` / `js_promise_reject`) release the pin the
///     moment the native side is done with the address. Before this lived
///     here, the pin was the CALLER's job, and ~110 stdlib call sites
///     (`fetch` among them) never took it: a full collection landing while a
///     request was in flight freed the promise, and the completion then
///     resolved whatever the allocator had put in its place.
///
/// The pin is one flag bit on an object this function is already writing,
/// and the release is one byte test on the settlement path; neither touches
/// the young-pin latch that pessimises copying minors (malloc residents are
/// never young-arena).
#[unsafe(no_mangle)]
pub extern "C" fn js_promise_new_cross_thread() -> *mut Promise {
    js_promise_new_with_parent_impl(ptr::null_mut(), true)
}

/// The one place perry creates a Promise: every constructor above, and every
/// runtime path that mints a promise (async-function results, adoption jobs,
/// `then` children, `Promise.resolve`/`reject`, combinators, cross-thread
/// completions), ends here. A native-host-rejections build announces the
/// birth to the host on this function's only exit, so the host sees the
/// creation event for a promise before any rejection event can name it,
/// whichever allocation arm `allocate_promise` took.
fn js_promise_new_with_parent_impl(parent: *mut Promise, force_malloc: bool) -> *mut Promise {
    let (promise, parent) = allocate_promise(parent, force_malloc);
    // Nothing between the allocation's last rooted step and this call can
    // collect, so both addresses are current.
    #[cfg(feature = "native-host-rejections")]
    super::host_rejections::notify_creation(promise, parent);
    let _ = parent;
    promise
}

/// Allocates and initialises a Promise. Returns it with the parent's current
/// address (null when there is none). Announces nothing: its only caller,
/// `js_promise_new_with_parent_impl`, does, so an early return here cannot
/// skip the host's creation event.
#[inline(always)]
fn allocate_promise(parent: *mut Promise, force_malloc: bool) -> (*mut Promise, *mut Promise) {
    bump(&MT_PROMISE_NEW_COUNT);
    let async_hooks_active = crate::async_hook_slots::promise_hooks_active();
    let lifecycle_hooks_active = async_hooks_active || crate::v8::promise_hooks_active();
    if parent.is_null() && !lifecycle_hooks_active && !force_malloc {
        // Leaf arm (the await and Promise-combinator common case): no parent to
        // keep rooted across the allocation, no hook to run after it, no
        // malloc/pin step. The only calls after the allocation are a plain
        // field initialisation and the id reservation, which neither allocate
        // nor collect, so the fresh address needs no handle scope.
        let promise = crate::arena::arena_alloc_gc(
            std::mem::size_of::<Promise>(),
            std::mem::align_of::<Promise>(),
            crate::gc::GC_TYPE_PROMISE,
        ) as *mut Promise;
        // SAFETY: `promise` is freshly allocated, correctly sized and aligned
        // storage that nothing else can reach yet.
        unsafe {
            // GC_STORE_AUDIT(INIT): initializes freshly allocated Promise storage before the promise is published.
            ptr::write(promise, Promise::new());
            let ids = crate::async_hook_slots::reserve_resource_ids(
                crate::async_hook_slots::execution_async_id_u64(),
            );
            (*promise).async_id = ids.async_id;
            (*promise).trigger_async_id = ids.trigger_async_id;
        }
        return (promise, ptr::null_mut());
    }
    // Root the parent before allocating the child. The allocation itself may
    // move an arena-resident Promise that predates hook enablement; rooting it
    // afterwards records the retired address and gives the child a stale
    // parent/trigger id.
    let scope = crate::gc::RuntimeHandleScope::new();
    let parent_handle = scope.root_raw_mut_ptr(parent);
    let raw = if lifecycle_hooks_active || force_malloc {
        crate::gc::gc_malloc(std::mem::size_of::<Promise>(), crate::gc::GC_TYPE_PROMISE)
    } else {
        crate::arena::arena_alloc_gc(
            std::mem::size_of::<Promise>(),
            std::mem::align_of::<Promise>(),
            crate::gc::GC_TYPE_PROMISE,
        )
    };
    let promise = raw as *mut Promise;
    let promise_handle = scope.root_raw_mut_ptr(promise);
    unsafe {
        // GC_STORE_AUDIT(INIT): initializes freshly allocated Promise storage before the promise is published.
        ptr::write(promise, Promise::new());
        if force_malloc {
            // #9552: see `js_promise_new_cross_thread`. The object is
            // malloc-resident (never young-arena), so the non-young pin is
            // the right one — it must not arm the copying minor's young-pin
            // latch.
            crate::gc::pin_user_ptr_non_young(promise as *mut u8);
            (*promise).native_pinned = 1;
        }
        let trigger_async_id = parent_handle.with_mut_ptr::<Promise, _>(|parent| {
            if parent.is_null() {
                crate::async_hook_slots::execution_async_id_u64()
            } else {
                (*parent).async_id
            }
        });
        if async_hooks_active {
            let ids = promise_handle.with_mut_ptr::<Promise, _>(|promise| {
                let resource = f64::from_bits(
                    0x7FFD_0000_0000_0000 | (promise as u64 & 0x0000_FFFF_FFFF_FFFF),
                );
                crate::async_hook_slots::init_resource_with_trigger(
                    "PROMISE",
                    resource,
                    false,
                    trigger_async_id,
                )
            });
            promise_handle.with_mut_ptr::<Promise, _>(|promise| {
                (*promise).async_id = ids.async_id;
                (*promise).trigger_async_id = ids.trigger_async_id;
            });
        } else {
            // Node assigns every Promise an id, not only promises created
            // while an observer is enabled. Keep this reservation out of the
            // resource table so an unobserved promise is not made immortal by
            // a strong resource root.
            let ids = crate::async_hook_slots::reserve_resource_ids(trigger_async_id);
            promise_handle.with_mut_ptr::<Promise, _>(|promise| {
                (*promise).async_id = ids.async_id;
                (*promise).trigger_async_id = ids.trigger_async_id;
            });
        }
    }
    let (((), parent), promise) = promise_handle.across_mut::<Promise, _>(|| {
        parent_handle.across_mut::<Promise, _>(|| {
            promise_handle.with_mut_ptr::<Promise, _>(|promise| {
                parent_handle.with_mut_ptr::<Promise, _>(|parent| {
                    crate::v8::promise_hook_init(promise, parent);
                });
            });
        })
    });
    (promise, parent)
}

/// Get promise state (0=pending, 1=fulfilled, 2=rejected)
#[unsafe(no_mangle)]
pub extern "C" fn js_promise_state(promise: *mut Promise) -> i32 {
    if promise.is_null() {
        return -1;
    }
    unsafe { (*promise).state as i32 }
}

/// Get promise value (if fulfilled)
#[unsafe(no_mangle)]
pub extern "C" fn js_promise_value(promise: *mut Promise) -> f64 {
    if promise.is_null() {
        return 0.0;
    }

    unsafe { (*promise).value }
}

/// Get promise reason (if rejected)
#[unsafe(no_mangle)]
pub extern "C" fn js_promise_reason(promise: *mut Promise) -> f64 {
    if promise.is_null() {
        return 0.0;
    }
    // Reading a promise's rejection reason to consume it (the codegen `await`
    // lowering does exactly this on an already-settled promise) counts as
    // handling the rejection. Marking here is the robust catch-all for the
    // await consume path, which reads the reason directly instead of attaching
    // a reject reaction. Eager marking is safe: it can only suppress a report,
    // never produce a spurious one.
    mark_rejection_handled(promise);
    unsafe { (*promise).reason }
}

/// Get promise result (value if fulfilled, reason if rejected)
/// This is what await should use to get the result of a promise.
/// For fulfilled promises, returns the resolved value.
/// For rejected promises, returns the rejection reason.
/// For pending promises (should not happen in normal use), returns 0.0.
#[unsafe(no_mangle)]
pub extern "C" fn js_promise_result(promise: *mut Promise) -> f64 {
    if promise.is_null() {
        return 0.0;
    }
    // `await`/async-step consumes the settled result here — observing a
    // rejection's reason counts as handling it (see `js_promise_reason`).
    mark_rejection_handled(promise);
    unsafe {
        match (*promise).state {
            PromiseState::Fulfilled => (*promise).value,
            PromiseState::Rejected => (*promise).reason,
            PromiseState::Pending => 0.0,
        }
    }
}

/// Resolve a promise with a value
/// #9552 — release the cross-thread pin `js_promise_new_cross_thread` took,
/// if this promise holds one. Called from every state transition out of
/// `Pending` and from the token registry when a token is dropped without a
/// settlement. Idempotent: the byte is cleared with the pin, so a second call
/// is one load and a not-taken branch. Ordinary (arena) promises pay exactly
/// that load; the byte shares `state`'s cache line.
#[inline]
pub(crate) unsafe fn release_native_pin(promise: *mut Promise) {
    if (*promise).native_pinned != 0 {
        (*promise).native_pinned = 0;
        crate::gc::unpin_user_ptr(promise as *mut u8);
    }
}

/// A `promiseResolve` or `settled` hook observes settlements.
#[inline(always)]
fn settle_hooks_active() -> bool {
    crate::async_hook_slots::promise_hooks_active() || crate::v8::promise_hooks_active()
}

/// Runs the settlement hooks of a promise whose state and `result` are already
/// stored. They are user code, so they can collect: a promise older than the
/// hooks is in the arena and moves, and a younger one is malloc-resident and
/// is freed when only the settling native code holds it. Returns the current
/// addresses of the promise and its result.
#[cold]
#[inline(never)]
unsafe fn run_settle_hooks(promise: *mut Promise, result: f64) -> (*mut Promise, f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let promise_h = scope.root_raw_mut_ptr(promise);
    let result_h = scope.root_nanbox_f64(result);
    // The promise owns the state cell its id names, so the id stays valid
    // while every hook runs.
    crate::async_hook_slots::promise_resolve((*promise).async_id);
    let (((), result), promise) = promise_h.across_mut::<Promise, _>(|| {
        result_h.across_nanbox(|| {
            promise_h.with_mut_ptr::<Promise, _>(crate::v8::promise_hook_settled);
        })
    });
    (promise, result)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_promise_resolve(mut promise: *mut Promise, value: f64) {
    if promise.is_null() {
        return;
    }
    unsafe {
        if (*promise).state != PromiseState::Pending {
            return; // Already settled
        }
        if super::await_reaction::try_fulfil_plain(promise, value) {
            return;
        }
        let mut value = match (*promise).vf_payload {
            0 => value,
            _ => crate::wpfacts_check::native_promise_settles(promise, value, true),
        };
        super::async_step::trace_async_settle(promise, "fulfill");
        let await_token = super::await_reaction::take_token(promise);
        let all_index = match await_token {
            None => super::all_slot::take_index(promise),
            Some(_) => None,
        };
        (*promise).state = PromiseState::Fulfilled;
        release_native_pin(promise);
        store_promise_jsvalue_slot(promise, std::ptr::addr_of_mut!((*promise).value), value);
        if settle_hooks_active() {
            (promise, value) = run_settle_hooks(promise, value);
        }

        // Schedule callbacks. Push to TASK_QUEUE whenever there's anything
        // for the microtask runner to do — either invoke the user callback,
        // or propagate the value to the chained `next` promise. Issue #236:
        // pre-fix the queue push only fired when `on_fulfilled` was non-null,
        // so `.then(console.log)` (where `console.log`-as-value lowers to
        // a NULL ClosurePtr sentinel — see expr.rs:GlobalGet→PropertyGet
        // value path) skipped the queue entirely; the chained promise then
        // never settled and `await chained` busy-waited forever.
        let settle_listeners = promise_take_settle_listeners(promise);
        let has_settle_listeners = !settle_listeners.is_empty();
        let promise_all_states = combinators::promise_all_take_all_handlers(promise);
        let overflow_reactions = promise_take_overflow_reactions(promise);
        let has_overflow = !overflow_reactions.is_empty();
        let has_normal_handler = all_index.is_none()
            && (!(*promise).on_fulfilled.is_null() || !(*promise).next.is_null());
        if has_settle_listeners
            || !promise_all_states.is_empty()
            || has_normal_handler
            || all_index.is_some()
            || has_overflow
        {
            let task_context = context_for_promise(promise);
            TASK_QUEUE.with(|q| {
                let mut q = q.borrow_mut();
                for listener in settle_listeners {
                    if !listener.on_fulfilled.is_null() {
                        q.enqueue_promise_job(Task::Inline(
                            listener.on_fulfilled,
                            value,
                            ptr::null_mut(),
                            true,
                            listener.context,
                        ));
                    }
                }
                for all_state in promise_all_states {
                    q.enqueue_promise_job(Task::PromiseAll(
                        all_state,
                        value,
                        true,
                        task_context.clone(),
                    ));
                }
                if let Some(token) = await_token {
                    super::await_reaction::enqueue_resume(
                        &mut q,
                        promise,
                        value,
                        true,
                        task_context,
                        token,
                    );
                } else if let Some(index) = all_index {
                    super::all_slot::enqueue(&mut q, promise, index, value, true, task_context);
                    clear_promise_context(promise);
                } else if has_normal_handler {
                    q.enqueue_promise_job(Task::Promise(promise, value, true, task_context));
                } else {
                    clear_promise_context(promise);
                }
                // Replay 2nd+ reactions in registration order, after the slot.
                enqueue_overflow_reactions(overflow_reactions, value, true, &mut q);
            });
        }
    }
    unsafe {
        super::step_completion::complete_step(promise, true);
    }
    // Issue #84: an `await` busy-wait that called `js_timer_tick` (or any
    // tick fn) which then resolved this promise needs to skip the
    // following `js_wait_for_event` sleep — otherwise it blocks for the
    // 1 s idle cap before the loop re-checks promise state. The notify
    // sets the flag so the immediately-following wait returns at once.
    crate::event_pump::js_notify_promise_progress();
}

/// Resolve a promise with another promise (Promise chaining/unwrapping)
/// When the inner promise resolves, the outer promise adopts its value
#[unsafe(no_mangle)]
pub extern "C" fn js_promise_resolve_with_promise(outer: *mut Promise, inner: *mut Promise) {
    if outer.is_null() || inner.is_null() {
        return;
    }
    // `outer` is adopting `inner`'s eventual state — `inner`'s rejection (now or
    // later) is consumed by `outer`, so `inner` is no longer an unhandled
    // rejection (HostPromiseRejectionTracker "handle"). Without this, a thenable
    // assimilated synchronously (`assimilate_via_then_property` rejects its
    // wrapper before chaining) would leave that wrapper flagged unhandled even
    // though its rejection flows into `outer`. Tracking moves to `outer`.
    mark_rejection_handled(inner);

    unsafe {
        if (*outer).state != PromiseState::Pending {
            return; // Already settled
        }

        // Check inner promise state
        match (*inner).state {
            PromiseState::Fulfilled => {
                // Inner already resolved - resolve outer with inner's value
                js_promise_resolve(outer, (*inner).value);
            }
            PromiseState::Rejected => {
                // Inner already rejected - reject outer with inner's reason
                js_promise_reject(outer, (*inner).reason);
            }
            PromiseState::Pending => {
                // Inner is pending.
                //
                // Perf fast path: if inner has no callbacks AND no
                // chained `next` already, we can simply chain outer
                // as inner's next. When inner settles, the microtask
                // runner's "callback null but next non-null" arm at
                // `js_promise_run_microtasks` will propagate the
                // value/reason to outer directly — same observable
                // semantics as forward_resolve/forward_reject but
                // skips two closure allocations AND a microtask hop.
                //
                // This is the steady-state shape inside the async-
                // step driver: each await's `step()` returns a fresh
                // promise from `Promise.resolve(v).then(...)` whose
                // `next` is null and whose callbacks were just set
                // on the inner source — the returned outer wrapper
                // itself is callback-less. Eliminating that hop is
                // the largest single win in the per-await steady
                // state.
                if (*inner).on_fulfilled.is_null()
                    && (*inner).on_rejected.is_null()
                    && (*inner).next.is_null()
                {
                    store_promise_next_slot(inner, std::ptr::addr_of_mut!((*inner).next), outer);
                    return;
                }

                // Slow path: inner already has callbacks or a chained
                // `next`. Fall back to the forwarding-closure shape
                // so we don't clobber existing wiring.
                let outer_i64 = outer as i64;

                // Create a resolve forwarding closure
                let resolve_closure = crate::closure::js_closure_alloc(
                    crate::fn_info!(promise_forward_resolve, 1),
                    1,
                );
                crate::closure::closure_set_capture_ref(resolve_closure, 0, outer_i64);

                // Create a reject forwarding closure
                let reject_closure =
                    crate::closure::js_closure_alloc(crate::fn_info!(promise_forward_reject, 1), 1);
                crate::closure::closure_set_capture_ref(reject_closure, 0, outer_i64);

                // #5437 bug#2: add the forwarding callbacks as an OVERFLOW
                // reaction rather than OVERWRITING inner's inline
                // on_fulfilled/on_rejected. The previous `store_promise_closure_slot`
                // writes clobbered any existing reaction — e.g. an async-step
                // awaiter's resume thunk registered by an earlier `await inner` —
                // so when `inner` settled it fired only the forwarder and the
                // awaiter hung forever (Next.js SSR render deadlock). Both the
                // existing inline reaction AND this forwarder now fire when inner
                // settles: the awaiter resumes AND `outer` adopts inner's state.
                push_overflow_reaction(
                    inner,
                    resolve_closure,
                    reject_closure,
                    ptr::null_mut(),
                    capture_context(),
                );
                // #5941: null `inner.next` ONLY when it already points at
                // `outer` — the re-adoption case where leaving it would have
                // the runner's settle propagation resolve `outer` on top of
                // the forwarder ("Chaining cycle detected"). Any OTHER
                // promise in `inner.next` is an EARLIER dependent's chain —
                // a prior adoption's fast-path edge (the `store_promise_next_slot`
                // above) or a `.then` child — and the old unconditional null
                // severed it: with two dependents adopting one shared inner
                // promise (Next.js RSC render, shared React work promises),
                // the second adoption orphaned the first dependent, its
                // async-step machine's result never settled, and the render
                // parked forever (the #5437/#5941 dynamic-route deadlock).
                if outer == (*inner).next {
                    store_promise_next_slot(
                        inner,
                        std::ptr::addr_of_mut!((*inner).next),
                        ptr::null_mut(),
                    );
                }
            }
        }
    }
}

/// Internal callback for forwarding resolve from inner to outer promise
extern "C" fn promise_forward_resolve(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    let outer_ptr = crate::closure::closure_capture_ref(closure, 0) as *mut Promise;
    js_promise_resolve(outer_ptr, value);
    0.0
}

/// Internal callback for forwarding reject from inner to outer promise
extern "C" fn promise_forward_reject(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    reason: f64,
) -> f64 {
    let outer_ptr = crate::closure::closure_capture_ref(closure, 0) as *mut Promise;
    js_promise_reject(outer_ptr, reason);
    0.0
}

/// Reject a promise with a reason
#[unsafe(no_mangle)]
pub extern "C" fn js_promise_reject(mut promise: *mut Promise, reason: f64) {
    if promise.is_null() {
        return;
    }
    unsafe {
        if (*promise).state != PromiseState::Pending {
            return; // Already settled
        }
        let mut reason = match (*promise).vf_payload {
            0 => reason,
            _ => crate::wpfacts_check::native_promise_settles(promise, reason, false),
        };
        super::async_step::trace_async_settle(promise, "reject");
        // The Await reaction's token leaves the fulfillment word before the
        // pending completion moves into it.
        let await_token = super::await_reaction::take_token(promise);
        let all_index = match await_token {
            None => super::all_slot::take_index(promise),
            Some(_) => None,
        };
        // Preserve the pending completion (or a Promise.all slot reaction's
        // state array) in the now-unused fulfillment word before reason
        // becomes the rejection result.
        if (*promise).reason.to_bits() != 0 {
            store_promise_jsvalue_slot(
                promise,
                std::ptr::addr_of_mut!((*promise).value),
                (*promise).reason,
            );
        }
        (*promise).state = PromiseState::Rejected;
        release_native_pin(promise);
        store_promise_jsvalue_slot(promise, std::ptr::addr_of_mut!((*promise).reason), reason);
        if settle_hooks_active() {
            (promise, reason) = run_settle_hooks(promise, reason);
        }

        // Schedule callbacks. Same propagation rule as `js_promise_resolve`
        // (#236): push to the queue whenever there's a callback to invoke
        // OR a chained `next` promise to forward to.
        let settle_listeners = promise_take_settle_listeners(promise);
        let has_settle_listeners = !settle_listeners.is_empty();
        let promise_all_states = combinators::promise_all_take_all_handlers(promise);
        let overflow_reactions = promise_take_overflow_reactions(promise);
        let has_overflow = !overflow_reactions.is_empty();
        let has_normal_handler = all_index.is_none()
            && (!(*promise).on_rejected.is_null() || !(*promise).next.is_null());
        if !has_settle_listeners
            && promise_all_states.is_empty()
            && !has_normal_handler
            && all_index.is_none()
            && !has_overflow
        {
            // No reaction attached at rejection time → currently unhandled.
            // A later `then`/`catch`/`await`/settle-listener removes it. If
            // a `.then(onFulfilled)` (no reject handler) is attached, `next`
            // is non-null so `has_normal_handler` is true here and the
            // rejection propagates to `next`, whose own settlement re-runs
            // this check — the leaf unhandled promise is the one tracked.
            // Promises the runtime marked internally handled (stream `closed`
            // promises, etc.) are never reported (#1545).
            if !is_internally_handled(promise) {
                track_unhandled_rejection(promise);
            }
        }
        if has_settle_listeners
            || !promise_all_states.is_empty()
            || has_normal_handler
            || all_index.is_some()
            || has_overflow
        {
            let task_context = context_for_promise(promise);
            TASK_QUEUE.with(|q| {
                let mut q = q.borrow_mut();
                for listener in settle_listeners {
                    if !listener.on_rejected.is_null() {
                        q.enqueue_promise_job(Task::Inline(
                            listener.on_rejected,
                            reason,
                            ptr::null_mut(),
                            false,
                            listener.context,
                        ));
                    }
                }
                for all_state in promise_all_states {
                    q.enqueue_promise_job(Task::PromiseAll(
                        all_state,
                        reason,
                        false,
                        task_context.clone(),
                    ));
                }
                if let Some(token) = await_token {
                    super::await_reaction::enqueue_resume(
                        &mut q,
                        promise,
                        reason,
                        false,
                        task_context,
                        token,
                    );
                } else if let Some(index) = all_index {
                    super::all_slot::enqueue(&mut q, promise, index, reason, false, task_context);
                    clear_promise_context(promise);
                } else if has_normal_handler {
                    q.enqueue_promise_job(Task::Promise(promise, reason, false, task_context));
                } else {
                    clear_promise_context(promise);
                }
                // Replay 2nd+ reactions in registration order, after the slot.
                enqueue_overflow_reactions(overflow_reactions, reason, false, &mut q);
            });
        }
    }
    unsafe {
        super::step_completion::complete_step(promise, false);
    }
    // Issue #84: see js_promise_resolve — same wake reasoning.
    crate::event_pump::js_notify_promise_progress();
}

/// Register fulfillment callback, returns a new promise for chaining
#[unsafe(no_mangle)]
pub extern "C" fn js_promise_then(
    promise: *mut Promise,
    on_fulfilled: ClosurePtr,
    on_rejected: ClosurePtr,
) -> *mut Promise {
    bump(&MT_PROMISE_THEN_COUNT);
    if promise.is_null() {
        return ptr::null_mut();
    }
    // Attaching a reaction (`then`/`catch`/`finally`/`await`) marks any prior
    // rejection on `promise` as handled, per HostPromiseRejectionTracker.
    mark_rejection_handled(promise);
    super::operation_owner::observe(promise);

    // `js_promise_new_with_parent` can allocate via the GC and fire
    // `v8.promiseHooks` `init` callbacks (running JS), so root the inputs across
    // it before threading them into the chained promise.
    let scope = crate::gc::RuntimeHandleScope::new();
    let promise_handle = scope.root_raw_mut_ptr(promise);
    let on_fulfilled_handle = scope.root_raw_const_ptr(on_fulfilled);
    let on_rejected_handle = scope.root_raw_const_ptr(on_rejected);
    // `across_mut` runs the allocating call and returns the post-collection
    // address, so the receiver is never bound stale in between (#7341).
    let (((next, promise), on_fulfilled), on_rejected) =
        on_rejected_handle.across_const::<crate::closure::ClosureHeader, _>(|| {
            on_fulfilled_handle.across_const::<crate::closure::ClosureHeader, _>(|| {
                promise_handle.across_mut::<Promise, _>(|| js_promise_new_with_parent(promise))
            })
        });

    unsafe {
        // A promise may carry MULTIPLE reactions (`p.then(a); p.then(b)`, or a
        // user `.then` racing a combinator's per-element `.then` when
        // `Promise.resolve(p) === p`). The inline slot holds the FIRST reaction;
        // 2nd+ reactions overflow into a side table and replay in registration
        // order. Occupancy = any of the two reaction closures OR `next`: a
        // degenerate no-arg `then()` parks with BOTH closures null and only
        // `next` set, and overwriting that `next` here stranded its chained
        // promise (the spec combinators attach per-element reactions through
        // this very path via `invoke_then`, so `const c = p.then();
        // Promise.all([p])` lost `c`). `.finally` deliberately nulls `next`
        // but always sets both wrapper closures, so it is still detected.
        // A Promise.all element reaction yields the slot when it can do so
        // without reordering (`all_slot::yield_slot`).
        let slot_occupied = (!(*promise).on_fulfilled.is_null()
            || !(*promise).on_rejected.is_null()
            || !(*promise).next.is_null())
            && !super::all_slot::yield_slot(promise);

        if !slot_occupied {
            // Fast path: first reaction uses the inline slot (unchanged behavior).
            store_promise_closure_slot(
                promise,
                std::ptr::addr_of_mut!((*promise).on_fulfilled),
                on_fulfilled,
            );
            store_promise_closure_slot(
                promise,
                std::ptr::addr_of_mut!((*promise).on_rejected),
                on_rejected,
            );
            store_promise_next_slot(promise, std::ptr::addr_of_mut!((*promise).next), next);
            set_promise_callback_context(promise);

            // If already settled, schedule callback immediately. Same
            // propagation rule as `js_promise_resolve`/`js_promise_reject`
            // (#236): push to the queue when there's either a callback to invoke
            // OR a chained `next` promise to forward to. `next` is always
            // non-null here (we just created it), so this is effectively
            // unconditional — the explicit checks document the intent.
            match (*promise).state {
                PromiseState::Fulfilled => {
                    if !on_fulfilled.is_null() || !next.is_null() {
                        TASK_QUEUE.with(|q| {
                            q.borrow_mut().enqueue_promise_job(Task::Promise(
                                promise,
                                (*promise).value,
                                true,
                                context_for_promise(promise),
                            ));
                        });
                    }
                }
                PromiseState::Rejected => {
                    if !on_rejected.is_null() || !next.is_null() {
                        TASK_QUEUE.with(|q| {
                            q.borrow_mut().enqueue_promise_job(Task::Promise(
                                promise,
                                (*promise).reason,
                                false,
                                context_for_promise(promise),
                            ));
                        });
                    }
                }
                PromiseState::Pending => {}
            }
        } else {
            // Overflow path: 2nd+ reaction. Carries its own `next` + context and
            // dispatches via `Task::Inline` (which handles the null-callback
            // pass-through), so the chained promise still settles correctly.
            let context = capture_context();
            match (*promise).state {
                PromiseState::Pending => {
                    push_overflow_reaction(promise, on_fulfilled, on_rejected, next, context);
                }
                PromiseState::Fulfilled => {
                    let value = (*promise).value;
                    TASK_QUEUE.with(|q| {
                        q.borrow_mut().enqueue_promise_job(Task::Inline(
                            on_fulfilled,
                            value,
                            next,
                            true,
                            context,
                        ));
                    });
                }
                PromiseState::Rejected => {
                    let reason = (*promise).reason;
                    TASK_QUEUE.with(|q| {
                        q.borrow_mut().enqueue_promise_job(Task::Inline(
                            on_rejected,
                            reason,
                            next,
                            false,
                            context,
                        ));
                    });
                }
            }
        }
    }

    next
}

/// Like `js_promise_then` but skips the allocation of a chained `next`
/// promise. Used by callers that only need the side effect of running
/// the handler (Promise.all, Promise.race, internal forwarders), not
/// the chained promise. Saves one Promise alloc per call — material on
/// Promise.all of N inputs which today allocates N never-used `next`
/// promises.
pub(crate) fn js_promise_attach_handlers(
    promise: *mut Promise,
    on_fulfilled: ClosurePtr,
    on_rejected: ClosurePtr,
) {
    if promise.is_null() {
        return;
    }
    mark_rejection_handled(promise);
    super::operation_owner::observe(promise);
    unsafe {
        // The inline handler slots are single-valued. Combinators reach here
        // with USER promises (`promise_resolve_for_combinator` returns the
        // input promise identity), so an unconditional store clobbered any
        // reaction attached earlier: `p.then(cb); Promise.all([p])` lost
        // `cb`, and two combinators sharing one pending input destroyed each
        // other's forwarder — the loser's remaining-count never reached zero,
        // a permanent hang on shared chunk promises (#5437 family). Mirror
        // `js_promise_then`: the first reaction takes the slot, later ones
        // divert to the overflow table (pending) or dispatch as their own
        // inline task (settled). `next` stays null throughout — these
        // callers own their settlement.
        //
        // `next` counts as occupancy too: a degenerate no-arg `p.then()`
        // parks with BOTH handler slots null and only `next` set, and its
        // chained promise must still resolve with the pass-through value —
        // storing handlers next to it would resolve that chain with the
        // handler's return instead.
        let slot_occupied = !(*promise).on_fulfilled.is_null()
            || !(*promise).on_rejected.is_null()
            || !(*promise).next.is_null();
        if slot_occupied {
            let context = capture_context();
            match (*promise).state {
                PromiseState::Pending => {
                    push_overflow_reaction(
                        promise,
                        on_fulfilled,
                        on_rejected,
                        ptr::null_mut(),
                        context,
                    );
                }
                PromiseState::Fulfilled => {
                    if !on_fulfilled.is_null() {
                        let value = (*promise).value;
                        TASK_QUEUE.with(|q| {
                            q.borrow_mut().enqueue_promise_job(Task::Inline(
                                on_fulfilled,
                                value,
                                ptr::null_mut(),
                                true,
                                context,
                            ));
                        });
                    }
                }
                PromiseState::Rejected => {
                    if !on_rejected.is_null() {
                        let reason = (*promise).reason;
                        TASK_QUEUE.with(|q| {
                            q.borrow_mut().enqueue_promise_job(Task::Inline(
                                on_rejected,
                                reason,
                                ptr::null_mut(),
                                false,
                                context,
                            ));
                        });
                    }
                }
            }
            return;
        }

        store_promise_closure_slot(
            promise,
            std::ptr::addr_of_mut!((*promise).on_fulfilled),
            on_fulfilled,
        );
        store_promise_closure_slot(
            promise,
            std::ptr::addr_of_mut!((*promise).on_rejected),
            on_rejected,
        );
        set_promise_callback_context(promise);
        // No next — caller doesn't want a chained promise.

        match (*promise).state {
            PromiseState::Fulfilled => {
                if !on_fulfilled.is_null() {
                    TASK_QUEUE.with(|q| {
                        q.borrow_mut().enqueue_promise_job(Task::Promise(
                            promise,
                            (*promise).value,
                            true,
                            context_for_promise(promise),
                        ));
                    });
                }
            }
            PromiseState::Rejected => {
                if !on_rejected.is_null() {
                    TASK_QUEUE.with(|q| {
                        q.borrow_mut().enqueue_promise_job(Task::Promise(
                            promise,
                            (*promise).reason,
                            false,
                            context_for_promise(promise),
                        ));
                    });
                }
            }
            PromiseState::Pending => {}
        }
    }
}

/// Register rejection callback, returns a new promise for chaining
/// This is equivalent to .catch(onRejected) in JavaScript
#[unsafe(no_mangle)]
pub extern "C" fn js_promise_catch(promise: *mut Promise, on_rejected: ClosurePtr) -> *mut Promise {
    js_promise_then(promise, ptr::null(), on_rejected)
}

/// Register finally callback, returns a new promise for chaining.
/// This is equivalent to .finally(onFinally) in JavaScript.
///
/// Per spec, `.finally(cb)` must:
///   - Call `cb()` (ignoring its return value)
///   - Propagate the upstream fulfilled VALUE (not cb's return) to `next`
///   - Re-reject with the upstream rejection REASON if the upstream rejected
///
/// The spec (and Node.js) requires `.finally(cb)` to take ONE more microtask
/// tick than a plain `.then(cb)`.  We achieve this by setting `promise.next =
/// null` so the microtask runner does NOT resolve `next` after invoking the
/// wrapper callback — the wrappers resolve `next` themselves, via an extra
/// `js_promise_then(resolved_promise, passthrough)` hop that adds one queue
/// entry before `next` settles.
///
/// Capture layout for each wrapper: [on_finally, next_promise_ptr]
/// Capture layout for passthrough closures: [next_promise_ptr, value_or_reason]
#[unsafe(no_mangle)]
pub extern "C" fn js_promise_finally(
    promise: *mut Promise,
    on_finally: ClosurePtr,
) -> *mut Promise {
    use crate::closure::js_closure_alloc;

    // `.finally()` is a reaction — it marks any prior rejection on `promise`
    // handled, even though it wires the wrapper handlers via direct field
    // stores below (not `js_promise_then`). Without this, `Promise.reject(x)
    // .finally(cb)` leaves the source promise flagged as an unhandled
    // rejection. Done before the GC alloc; promise objects are stable
    // malloc-GC payloads so the address used as the tracking key is unchanged.
    mark_rejection_handled(promise);

    // Create the `next` promise that callers chain off. Root inputs across the
    // allocation since `v8.promiseHooks` `init` may run JS (#3139).
    let scope = crate::gc::RuntimeHandleScope::new();
    let promise_handle = scope.root_raw_mut_ptr(promise);
    let on_finally_handle = scope.root_raw_const_ptr(on_finally);
    // See the sibling in `then`: the allocating call and the re-read are one
    // combinator so the order cannot drift apart (#7341).
    let (next, _) = promise_handle.across_mut::<Promise, _>(|| js_promise_new_with_parent(promise));
    // #11821: each wrapper allocation can collect; `next`, the callback, the
    // receiver and the first wrapper are re-read from roots after each one.
    let next_handle = scope.root_raw_mut_ptr(next);

    // Build the fulfilled wrapper: captures [on_finally, next].
    let (fulfill_wrap, on_finally) = on_finally_handle
        .across_const::<crate::closure::ClosureHeader, _>(|| {
            js_closure_alloc(crate::fn_info!(finally_fulfill_wrapper, 1), 2)
        });
    crate::closure::closure_set_capture_ref(fulfill_wrap, 0, on_finally as i64);
    next_handle.with_mut_ptr::<Promise, _>(|next| {
        crate::closure::closure_set_capture_ref(fulfill_wrap, 1, next as i64)
    });
    let fulfill_handle = scope.root_raw_mut_ptr(fulfill_wrap);

    // Build the rejected wrapper: captures [on_finally, next].
    let (reject_wrap, on_finally) = on_finally_handle
        .across_const::<crate::closure::ClosureHeader, _>(|| {
            js_closure_alloc(crate::fn_info!(finally_reject_wrapper, 1), 2)
        });
    crate::closure::closure_set_capture_ref(reject_wrap, 0, on_finally as i64);
    next_handle.with_mut_ptr::<Promise, _>(|next| {
        crate::closure::closure_set_capture_ref(reject_wrap, 1, next as i64)
    });

    // Register wrappers on `promise`.  Crucially, set `promise.next = null`
    // so the microtask runner does NOT attempt to resolve `next` after calling
    // the wrapper — each wrapper handles `next` settlement itself via the
    // extra-tick passthrough pattern.
    //
    // ALREADY-SETTLED promises must NOT go through the slot stores: the
    // handler slots are single-valued, and a queued `Task::Promise` re-reads
    // them at drain time. Attaching `.finally()` to a settled promise that
    // already queued another reaction (`p.catch(cb); p.finally(end)`) — or
    // attaching several `.finally()`s to one settled promise (Turbopack's
    // `loadChunkAsync` returns a shared pre-fulfilled `loadedChunk` constant,
    // and Next's CacheSignal does `chunkPromise.finally(endRead)` per load) —
    // overwrote the slot, so WHICHEVER wrapper was stored last ran once per
    // queued task: one callback fired twice (or N times) while the others
    // never ran. Next.js's cache-read count went negative, `cacheReady()`
    // never resolved, the prerender was never aborted, and the dynamic-SSR
    // routes hung forever (#5437). Dispatch each settled attach as a
    // `Task::Inline` carrying ITS OWN wrapper instead; the slots stay
    // untouched.
    // #11821 tail: `fulfill_wrap` and `promise` are read from their roots in
    // argument position, and `next` is the post-registration address.
    let ((), next) = next_handle.across_mut::<Promise, _>(|| {
        fulfill_handle.with_mut_ptr::<crate::closure::ClosureHeader, _>(|fulfill_wrap| {
            promise_handle.with_mut_ptr::<Promise, _>(|promise| unsafe {
                register_finally_reactions(promise, fulfill_wrap, reject_wrap)
            })
        })
    });

    next
}

/// Attach `.finally()`'s two wrappers to `promise` (split out of
/// `js_promise_finally` so its rooted pointers are passed in argument position).
///
/// # Safety
/// `promise`, `fulfill_wrap` and `reject_wrap` must be live, current pointers.
unsafe fn register_finally_reactions(
    promise: *mut Promise,
    fulfill_wrap: *mut crate::closure::ClosureHeader,
    reject_wrap: *mut crate::closure::ClosureHeader,
) {
    match (*promise).state {
        PromiseState::Pending => {
            // The slots are single-valued: if a reaction is already
            // registered (`p.then(cb); p.finally(end)` while pending, or
            // two pending `.finally()`s), the old unconditional store
            // overwrote its wrapper AND nulled `promise.next`, so the
            // earlier callback never ran and its chained promise never
            // settled. Divert later reactions to the overflow table; the
            // wrapper owns its `next` (null here), matching the settled
            // arms below.
            //
            // A non-null `next` also counts as occupancy: a degenerate
            // no-arg `p.then()` parks with both handler slots null and
            // only `next` set — nulling that `next` here would strand its
            // chained promise forever.
            let slot_occupied = !(*promise).on_fulfilled.is_null()
                || !(*promise).on_rejected.is_null()
                || !(*promise).next.is_null();
            if slot_occupied {
                push_overflow_reaction(
                    promise,
                    fulfill_wrap,
                    reject_wrap,
                    ptr::null_mut(),
                    capture_context(),
                );
            } else {
                store_promise_closure_slot(
                    promise,
                    std::ptr::addr_of_mut!((*promise).on_fulfilled),
                    fulfill_wrap,
                );
                store_promise_closure_slot(
                    promise,
                    std::ptr::addr_of_mut!((*promise).on_rejected),
                    reject_wrap,
                );
                // Wrappers own next; runner must not touch it.
                store_promise_next_slot(
                    promise,
                    std::ptr::addr_of_mut!((*promise).next),
                    ptr::null_mut(),
                );
                set_promise_callback_context(promise);
            }
        }
        PromiseState::Fulfilled => {
            // Capture the attach-time async context: these arms no longer
            // store into the promise's context slot, so
            // `context_for_promise` could hand back a context stored by
            // an EARLIER reaction on the same promise.
            let context = capture_context();
            TASK_QUEUE.with(|q| {
                q.borrow_mut().enqueue_promise_job(Task::Inline(
                    fulfill_wrap,
                    (*promise).value,
                    ptr::null_mut(),
                    true,
                    context,
                ));
            });
        }
        PromiseState::Rejected => {
            let context = capture_context();
            TASK_QUEUE.with(|q| {
                q.borrow_mut().enqueue_promise_job(Task::Inline(
                    reject_wrap,
                    (*promise).reason,
                    ptr::null_mut(),
                    false,
                    context,
                ));
            });
        }
    }
}

// ── #1545: bound then/catch/finally for promise *value-reads* ────────────────
//
// `promise.then(cb)` as a call is lowered specially by codegen
// (lower_call/property_get.rs), but a *value-read* — `typeof p.then`,
// `const f = p.then`, passing `p.then` as a callback — fell through to the
// generic property getter and returned `undefined`. These thunks let the
// generic getter (`js_dynamic_object_get_property`) hand back a real bound
// function that forwards to `js_promise_then` / `catch` / `finally`, so
// `typeof p.then === "function"` and a deferred `p.then(cb)` both behave.

/// A `then` / `catch` / `finally` handler, or null ("no handler") for a value
/// that is not callable: ECMA-262 27.2.5.4.1 ignores such a value.
#[inline]
pub(crate) fn arg_to_closure(v: f64) -> ClosurePtr {
    let value = crate::value::JSValue::from_bits(v.to_bits());
    if !value.is_pointer() {
        return ptr::null();
    }
    let handler = value.as_pointer::<crate::closure::ClosureHeader>();
    if crate::closure::closure_info(handler).is_some()
        || crate::proxy_hooks::proxy_wraps_callable(v)
    {
        handler
    } else {
        ptr::null()
    }
}

#[inline]
pub(crate) fn box_promise_ptr(p: *mut Promise) -> f64 {
    f64::from_bits(crate::value::JSValue::pointer(p as *const u8).bits())
}

fn throw_promise_prototype_incompatible_receiver(method: &str, receiver: f64) -> ! {
    let jsval = crate::value::JSValue::from_bits(receiver.to_bits());
    let label = if jsval.is_undefined() {
        "undefined".to_string()
    } else if jsval.is_null() {
        "null".to_string()
    } else if jsval.is_pointer() {
        "#<Object>".to_string()
    } else {
        crate::string::string_as_str(crate::value::js_jsvalue_to_string(receiver)).to_string()
    };
    let msg = format!("Method Promise.prototype.{method} called on incompatible receiver {label}");
    let msg_str = crate::string::js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::type_error(msg_str))
}

/// ECMA-262 Invoke(receiver, "then", args): read the `then` property and call it.
/// Unlike `js_native_call_method`, this reads the own/inherited `then` property
/// first (invoking accessor getters) and throws TypeError if it is not callable —
/// correctly propagating overridden `then` properties on Promise instances.
fn call_receiver_then(receiver: f64, args: &[f64]) -> f64 {
    let receiver_bits = receiver.to_bits();
    if receiver_bits == crate::value::TAG_NULL || receiver_bits == crate::value::TAG_UNDEFINED {
        let kind = if receiver_bits == crate::value::TAG_NULL {
            "null"
        } else {
            "undefined"
        };
        throw_type_error_thunk(&format!(
            "Cannot read properties of {kind} (reading 'then')"
        ));
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(receiver);
    let arguments: crate::gc::RootedSlice<'_> =
        args.iter().map(|&arg| scope.root_nanbox_f64(arg)).collect();
    let then_fn = scope.root_nanbox_f64(super::assimilate::get_then_collecting(
        receiver.get_nanbox_f64(),
    ));
    if !super::spec_combinators::is_callable_value(then_fn.get_nanbox_f64()) {
        let msg = b"receiver.then is not a function";
        let msg_str = crate::string::js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
        crate::exception::throw_core(crate::error::CoreError::type_error(msg_str));
    }
    let arguments = crate::gc::RuntimeHandleScope::refreshed_nanbox_f64_slice(&arguments);
    unsafe {
        crate::promise::host_calls::call_value_this(
            then_fn.get_nanbox_f64(),
            crate::closure::JsThis::from_f64(receiver.get_nanbox_f64()),
            arguments.as_ptr(),
            arguments.len(),
        )
    }
}

fn throw_promise_finally_non_object() -> ! {
    let msg = b"Promise.prototype.finally called on non-object";
    let msg_str = crate::string::js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::type_error(msg_str))
}

fn throw_type_error_thunk(msg: &str) -> ! {
    let s = crate::string::js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::type_error(s))
}

// True iff `value` is a JavaScript Object (heap-pointer tagged, not a Symbol or
// handle). A user-class constructor (`p.constructor` for a `class X extends
// Promise` instance) is an INT32-tagged ClassRef but is still an Object per spec,
// so accept any constructor value too — needed by SpeciesConstructor.
fn is_promise_species_object(value: f64) -> bool {
    let bits = value.to_bits();
    if (bits & crate::value::TAG_MASK) != crate::value::POINTER_TAG {
        return crate::object::js_value_is_constructor(value);
    }
    let raw = (bits & crate::value::POINTER_MASK) as usize;
    if crate::value::addr_class::is_handle_band(raw) {
        // Proxies are encoded as handle-band values but are valid objects.
        return crate::proxy_hooks::proxy_is_proxy(value) != 0;
    }
    !crate::symbol::is_registered_symbol(raw)
}

fn get_intrinsic_promise() -> f64 {
    #[cfg(feature = "native-host-objects")]
    assert!(
        !crate::gc::host_active(),
        "native Promise requires an actual creation-realm owner"
    );
    crate::object::builtin_constructor_value("Promise")
}

/// Return the `Promise.prototype[name]` closure (then/catch/finally), or `None`.
/// Used by the dynamic dispatch path to route spec-path calls when a promise has
/// own properties that modify observable behavior.
pub(crate) fn promise_proto_method(name: &str) -> Option<f64> {
    unsafe { js_promise_bound_method(std::ptr::null_mut(), name) }
}

/// The shape answers `Get(p, "then")` and `Get(p, "constructor")` for a native
/// promise: its meta record holds every own key, accessor and its own
/// `[[Prototype]]`, so a promise without one has none of them and inherits from
/// %Promise.prototype%, whose `then` and `constructor` are locked built-in
/// members (a compiled program cannot replace or delete them). Such a promise's
/// `then` is the intrinsic and its `constructor` is %Promise%: one load, no
/// by-name read. `promise_addr` names a live native Promise cell.
#[inline(always)]
pub(crate) fn promise_has_intrinsic_layout(promise_addr: usize) -> bool {
    // SAFETY: the caller proved `promise_addr` is a live Promise cell.
    unsafe { crate::object::cell_meta::promise_cell_meta(promise_addr as *const Promise).is_null() }
}

/// True iff the given promise has an own "constructor" expando property.
/// Used by primitive_methods.rs to decide whether SpeciesConstructor must run.
pub(crate) fn promise_has_own_constructor(promise_addr: usize) -> bool {
    crate::object::exotic_expando::exotic_has_own_property(
        crate::object::exotic_expando::ExoticKind::Promise,
        promise_addr,
        "constructor",
    )
}

/// A `then` that a `class X extends Promise` declares (or inherits from a
/// user ancestor). PromiseResolve keeps a promise only when its constructor is
/// %Promise%, and `await`/`resolve` otherwise call this `then` as a thenable.
/// A promise with no recorded prototype is a plain intrinsic one: one load.
pub(crate) fn promise_inherited_user_then(promise_addr: usize) -> Option<f64> {
    if promise_has_intrinsic_layout(promise_addr) {
        return None;
    }
    crate::object::prototype_chain::object_static_prototype(promise_addr)?;
    let key = crate::string::js_string_from_bytes(b"then".as_ptr(), 4);
    if key.is_null() {
        return None;
    }
    let then = crate::object::prototype_chain::resolve_inherited_field(promise_addr, key)?;
    let then = f64::from_bits(then.bits());
    crate::array::value_is_own_user_method(then, "then").then_some(then)
}

/// True iff the given promise has an own property with the given name.
/// Used by primitive_methods.rs to decide whether to bypass the fast path.
pub(crate) fn promise_has_own_property(promise_addr: usize, name: &str) -> bool {
    crate::object::exotic_expando::exotic_has_own_property(
        crate::object::exotic_expando::ExoticKind::Promise,
        promise_addr,
        name,
    )
}

/// `Get(promise, "constructor")`, for a promise or a subclass instance. Can run
/// a getter, throw and collect.
pub(super) fn constructor_of(promise: f64) -> f64 {
    match crate::object::field_get_set::runtime_read_site::object_receiver(promise) {
        // SAFETY: a live ordinary object (a subclass instance).
        Some(obj) => unsafe { crate::runtime_state_key!(b"constructor").read_object(obj) },
        None => unsafe {
            crate::value::js_dynamic_object_get_property(
                promise,
                b"constructor".as_ptr() as *const i8,
                11,
            )
        },
    }
}

// True iff `c` is the intrinsic `Promise` or a `class … extends Promise`
// constructor — the constructors that inherit the standard
// `Promise[Symbol.species]` getter (which returns `this`). Used by
// `promise_species_constructor` to decide whether an absent `@@species` read
// should emulate that getter (return `C`) or fall back to the `%Promise%`
// default.
fn is_promise_brand_constructor(c: f64) -> bool {
    if super::spec_combinators::is_default_promise_constructor(c) {
        return true;
    }
    match crate::object::class_ref_id(c) {
        Some(class_id) => crate::object::promise_parent_in_chain(class_id),
        None => false,
    }
}

// SpeciesConstructor(promiseReceiver, %Promise%) per ECMA-262 §7.3.25.
// Reads `this.constructor` once, then `C[@@species]`, returns the resolved constructor.
// Throws TypeError for null/non-object constructor, non-constructor species, or getter throws.
///
/// `method_owner` is the running `then`/`finally` function: a native realm
/// resolves the default constructor in that function's creation realm.
fn promise_species_constructor(receiver: f64, method_owner: f64) -> f64 {
    #[cfg(feature = "native-host-objects")]
    if crate::gc::host_active() {
        return crate::object::global_this::host_promise_intrinsics::species_constructor(
            receiver,
            method_owner,
        );
    }
    let _ = method_owner;
    use crate::value::{TAG_NULL, TAG_UNDEFINED};

    // Step 1: Get(receiver, "constructor") — getter throws → propagate via longjmp.
    let c = constructor_of(receiver);

    // Step 2: undefined → use intrinsic %Promise%.
    if c.to_bits() == TAG_UNDEFINED {
        return get_intrinsic_promise();
    }

    // Step 3: Type(C) not Object → TypeError.
    if !is_promise_species_object(c) {
        throw_type_error_thunk("Promise.prototype.then: constructor property is not an object");
    }

    // Step 4: S = Get(C, @@species) — getter throws → propagate. A user
    // `@@species` accessor runs arbitrary code that can allocate and evacuate
    // the (movable, heap-pointer) constructor, so root `C` across the read and
    // reload it from the rewritten handle before any later reuse below.
    let scope = crate::gc::RuntimeHandleScope::new();
    let c_handle = scope.root_nanbox_f64(c);
    if crate::object::default_derived_constructor::has_promise_species(c) {
        return c_handle.get_nanbox_f64();
    }
    let c = c_handle.get_nanbox_f64();
    let sp = crate::symbol::well_known_symbol("species");
    let s = if sp.is_null() {
        f64::from_bits(TAG_UNDEFINED)
    } else {
        let sym_val = f64::from_bits(crate::value::JSValue::pointer(sp as *const u8).bits());
        unsafe { crate::symbol::js_object_get_symbol_property(c, sym_val) }
    };
    let c = c_handle.get_nanbox_f64();

    // Step 5: `null` species → spec default (%Promise%).
    if s.to_bits() == TAG_NULL {
        return get_intrinsic_promise();
    }

    // Step 5 (cont.): `undefined` species. Perry does not install the standard
    // `Promise[Symbol.species]` accessor — an inherited getter that returns
    // `this` — so `Get(C, @@species)` genuinely reads `undefined` for the
    // intrinsic `Promise` and every subclass of it (a user override, if any,
    // is stored and surfaces above). Emulate that getter: an `undefined`
    // species resolves to `C` itself, the value real engines observe. For the
    // intrinsic `Promise`, `C` IS `%Promise%`, so plain promises keep the
    // native fast path unchanged; for a `class X extends Promise`, `C` is the
    // subclass, so `X.prototype.{then,catch,finally}` chain a subclass promise
    // through `NewPromiseCapability(X)` (ECMA-262 27.2.5.4.1) instead of
    // silently collapsing to the intrinsic fast path. The standard getter is
    // inherited only by `Promise` and its subclasses, so restrict the emulation
    // to Promise-branded constructors — a non-Promise `constructor` reassigned
    // onto the receiver carries no such getter and keeps the `%Promise%`
    // default.
    if s.to_bits() == TAG_UNDEFINED {
        if is_promise_brand_constructor(c) {
            return c;
        }
        return get_intrinsic_promise();
    }

    // Step 6: IsConstructor(S) → return S.
    if crate::object::js_value_is_constructor(s) {
        return s;
    }

    // Step 7: throw TypeError.
    throw_type_error_thunk("Promise.prototype.then: species is not a constructor")
}

// ---------------------------------------------------------------------------
// PerformPromiseThen with custom capability (ECMA-262 §27.2.5.4 steps 4-12)
//
// When SpeciesConstructor returns a non-default constructor C, we create a
// PromiseCapability via NewPromiseCapability(C) and attach wrapper reactions to
// `promise` that settle cap.promise. js_promise_then is still used to get the
// native-promise side-effects (overflow-reaction tracking, already-settled
// dispatch), but the returned native `next` is discarded — cap.promise is the
// observable result.
// ---------------------------------------------------------------------------

// Reaction wrappers for PerformPromiseThen with capability.
// Captures: [handler_f64, cap_resolve_f64, cap_reject_f64]
extern "C" fn then_cap_fulfill_fn(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    run_reaction_with_cap(closure, value, false)
}

extern "C" fn then_cap_reject_fn(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    reason: f64,
) -> f64 {
    run_reaction_with_cap(closure, reason, true)
}

/// Call the handler with `argument` and settle the capability with the
/// outcome. Without a handler the argument passes through; `rejected` says as
/// what.
fn run_reaction_with_cap(
    closure: *const crate::closure::ClosureHeader,
    argument: f64,
    rejected: bool,
) -> f64 {
    use crate::closure::js_closure_get_capture_f64;
    // The handler is user code: the capability is read from the rooted
    // wrapper after it returns.
    let scope = crate::gc::RuntimeHandleScope::new();
    let wrapper = scope.root_raw_const_ptr(closure);
    let handler = js_closure_get_capture_f64(closure, 0);
    let handler = if super::spec_combinators::is_callable_value(handler) {
        arg_to_closure(handler)
    } else {
        ptr::null()
    };
    let (result, threw) = if handler.is_null() {
        (argument, rejected)
    } else {
        match crate::exception::catch_js_throw(|| {
            crate::promise::host_calls::call1(
                handler,
                crate::closure::plain_call_receiver(),
                argument,
            )
        }) {
            Ok(ret) => (ret, false),
            Err(exc) => (exc, true),
        }
    };

    let settle = wrapper
        .with_const_ptr(|wrapper| js_closure_get_capture_f64(wrapper, if threw { 2 } else { 1 }));
    let args = [result];
    let _ = unsafe {
        crate::promise::host_calls::call_value_this(
            settle,
            crate::closure::plain_call_receiver(),
            args.as_ptr(),
            1,
        )
    };
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

// PerformPromiseThen with a custom capability (species path).
fn perform_promise_then_with_cap(
    promise: *mut Promise,
    on_fulfilled: f64,
    on_rejected: f64,
    cap_resolve: f64,
    cap_reject: f64,
    cap_promise: f64,
) -> f64 {
    use crate::closure::{js_closure_alloc, js_closure_set_capture_f64};
    // #7497 (CodeRabbit): the SAME publishing shape as `make_resolving_functions`
    // and `build_element_closure`. Pre-fix this filled `ful_wrap`'s captures, then
    // allocated `rej_wrap` — so a copying minor at that second allocation left
    // `promise`, `ful_wrap` and the four capability/handler values naming
    // from-space, and the addresses written into `rej_wrap` afterwards were
    // pre-collection. Allocate BOTH wrappers first, root everything, then write
    // every capture at a post-collection address.
    let scope = crate::gc::RuntimeHandleScope::new();
    let promise_h = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(promise as i64));
    let on_fulfilled_h = scope.root_nanbox_f64(on_fulfilled);
    let on_rejected_h = scope.root_nanbox_f64(on_rejected);
    let cap_resolve_h = scope.root_nanbox_f64(cap_resolve);
    let cap_reject_h = scope.root_nanbox_f64(cap_reject);
    let cap_promise_h = scope.root_nanbox_f64(cap_promise);

    let ful_wrap_h = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(js_closure_alloc(
        crate::fn_info!(then_cap_fulfill_fn, 1; with_declared(1)),
        3,
    ) as i64));
    let rej_wrap_h = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(js_closure_alloc(
        crate::fn_info!(then_cap_reject_fn, 1; with_declared(1)),
        3,
    ) as i64));

    let ful_wrap = crate::value::js_nanbox_get_pointer(ful_wrap_h.get_nanbox_f64())
        as *mut crate::closure::ClosureHeader;
    js_closure_set_capture_f64(ful_wrap, 0, on_fulfilled_h.get_nanbox_f64());
    js_closure_set_capture_f64(ful_wrap, 1, cap_resolve_h.get_nanbox_f64());
    js_closure_set_capture_f64(ful_wrap, 2, cap_reject_h.get_nanbox_f64());

    let rej_wrap = crate::value::js_nanbox_get_pointer(rej_wrap_h.get_nanbox_f64())
        as *mut crate::closure::ClosureHeader;
    js_closure_set_capture_f64(rej_wrap, 0, on_rejected_h.get_nanbox_f64());
    js_closure_set_capture_f64(rej_wrap, 1, cap_resolve_h.get_nanbox_f64());
    js_closure_set_capture_f64(rej_wrap, 2, cap_reject_h.get_nanbox_f64());

    // Attach handlers; discard the returned native next promise.
    let _ = js_promise_then(
        crate::value::js_nanbox_get_pointer(promise_h.get_nanbox_f64()) as *mut Promise,
        crate::value::js_nanbox_get_pointer(ful_wrap_h.get_nanbox_f64())
            as *mut crate::closure::ClosureHeader,
        crate::value::js_nanbox_get_pointer(rej_wrap_h.get_nanbox_f64())
            as *mut crate::closure::ClosureHeader,
    );
    cap_promise_h.get_nanbox_f64()
}

// ---------------------------------------------------------------------------
// Spec-compliant finally closures (ECMA-262 §27.2.5.3 steps 6a–b)
//
// thenFinally(value): call onFinally(), return C.resolve(result).then(valueThunk)
// catchFinally(reason): call onFinally(), return C.resolve(result).then(thrower)
// ---------------------------------------------------------------------------

// Captures [value_f64]: ignores its argument and returns the captured value.
extern "C" fn spec_value_return_fn(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    _arg: f64,
) -> f64 {
    crate::closure::js_closure_get_capture_f64(closure, 0)
}

// Captures [reason_f64]: ignores its argument and throws the captured reason.
extern "C" fn spec_reason_thrower_fn(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    _arg: f64,
) -> f64 {
    let reason = crate::closure::js_closure_get_capture_f64(closure, 0);
    // The rejection slot has program, caught and runtime-built error writers.
    crate::exception::throw_open(reason)
}

// thenFinally: captures [C_f64, on_finally_f64], called with fulfilled value.
extern "C" fn spec_then_finally_fn(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    use crate::closure::{
        js_closure_alloc, js_closure_get_capture_f64, js_closure_set_capture_f64,
    };
    // Both onFinally and PromiseResolve can collect. In particular, losing the
    // continuation here would forward the cleanup result instead of `value`.
    let scope = crate::gc::RuntimeHandleScope::new();
    let closure = scope.root_raw_const_ptr(closure);
    let value = scope.root_nanbox_f64(value);
    let c = scope.root_nanbox_f64(closure.with_const_ptr(|c| js_closure_get_capture_f64(c, 0)));
    let on_finally =
        scope.root_nanbox_f64(closure.with_const_ptr(|c| js_closure_get_capture_f64(c, 1)));
    let undef = f64::from_bits(crate::value::TAG_UNDEFINED);

    // Call on_finally() with zero args; if it throws, propagate.
    let on_finally_cl = if super::spec_combinators::is_callable_value(on_finally.get_nanbox_f64()) {
        arg_to_closure(on_finally.get_nanbox_f64())
    } else {
        ptr::null()
    };
    let result = scope.root_nanbox_f64(if on_finally_cl.is_null() {
        undef
    } else {
        crate::promise::host_calls::call0(on_finally_cl, crate::closure::plain_call_receiver())
    });

    // Build valueThunk = () => value
    let value_thunk_cl = js_closure_alloc(
        crate::fn_info!(spec_value_return_fn, 1; with_declared(1)),
        1,
    );
    js_closure_set_capture_f64(value_thunk_cl, 0, value.get_nanbox_f64());
    let value_thunk = scope.root_nanbox_f64(f64::from_bits(
        crate::value::JSValue::pointer(value_thunk_cl as *const u8).bits(),
    ));

    // C.resolve(result) then valueThunk
    let c_resolved =
        scope.root_nanbox_f64(crate::promise::spec_combinators::js_promise_resolve_spec(
            c.get_nanbox_f64(),
            result.get_nanbox_f64(),
        ));
    call_receiver_then(c_resolved.get_nanbox_f64(), &[value_thunk.get_nanbox_f64()])
}

// catchFinally: captures [C_f64, on_finally_f64], called with rejection reason.
extern "C" fn spec_catch_finally_fn(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    reason: f64,
) -> f64 {
    use crate::closure::{
        js_closure_alloc, js_closure_get_capture_f64, js_closure_set_capture_f64,
    };
    // Preserve the rejection continuation through callback and capability GC.
    let scope = crate::gc::RuntimeHandleScope::new();
    let closure = scope.root_raw_const_ptr(closure);
    let reason = scope.root_nanbox_f64(reason);
    let c = scope.root_nanbox_f64(closure.with_const_ptr(|c| js_closure_get_capture_f64(c, 0)));
    let on_finally =
        scope.root_nanbox_f64(closure.with_const_ptr(|c| js_closure_get_capture_f64(c, 1)));
    let undef = f64::from_bits(crate::value::TAG_UNDEFINED);

    // Call on_finally() with zero args; if it throws, propagate.
    let on_finally_cl = if super::spec_combinators::is_callable_value(on_finally.get_nanbox_f64()) {
        arg_to_closure(on_finally.get_nanbox_f64())
    } else {
        ptr::null()
    };
    let result = scope.root_nanbox_f64(if on_finally_cl.is_null() {
        undef
    } else {
        crate::promise::host_calls::call0(on_finally_cl, crate::closure::plain_call_receiver())
    });

    // Build thrower = () => { throw reason; }
    let thrower_cl = js_closure_alloc(
        crate::fn_info!(spec_reason_thrower_fn, 1; with_declared(1)),
        1,
    );
    js_closure_set_capture_f64(thrower_cl, 0, reason.get_nanbox_f64());
    let thrower = scope.root_nanbox_f64(f64::from_bits(
        crate::value::JSValue::pointer(thrower_cl as *const u8).bits(),
    ));

    // C.resolve(result) then thrower
    let c_resolved =
        scope.root_nanbox_f64(crate::promise::spec_combinators::js_promise_resolve_spec(
            c.get_nanbox_f64(),
            result.get_nanbox_f64(),
        ));
    call_receiver_then(c_resolved.get_nanbox_f64(), &[thrower.get_nanbox_f64()])
}

// ---------------------------------------------------------------------------
// Promise.prototype.then (ECMA-262 §27.2.5.4) — SpeciesConstructor-aware
// ---------------------------------------------------------------------------

/// The standalone `then` fast path; a native realm always builds the derived
/// promise through its species capability.
fn standalone_default_capability(c: f64) -> bool {
    #[cfg(feature = "native-host-objects")]
    if crate::gc::host_active() {
        return false;
    }
    super::spec_combinators::is_default_promise_constructor(c)
}

pub(crate) extern "C" fn promise_prototype_then_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    on_fulfilled: f64,
    on_rejected: f64,
) -> f64 {
    let receiver = this.as_f64();
    let promise = if js_value_is_promise(receiver) != 0 {
        crate::value::js_nanbox_get_pointer(receiver) as *mut Promise
    } else if let Some(backing) = super::subclass::own_backing_promise(receiver) {
        // `class X extends Promise` instance: dispatch against its backing cell,
        // but keep `receiver` for SpeciesConstructor (`receiver.constructor` is
        // the subclass, so the slow path chains a subclass promise per spec).
        backing
    } else {
        throw_promise_prototype_incompatible_receiver("then", receiver);
    };

    // #7497: `promise_species_constructor` reads `receiver.constructor` and
    // `is_default_promise_constructor` performs a `globalThis.Promise` lookup
    // that allocates a fresh key string — the receiver promise and both handler
    // arguments are live across both, and `promise` is the receiver of the
    // `then` that follows.
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver_h = scope.root_nanbox_f64(receiver);
    let promise_h = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(promise as i64));
    let on_fulfilled_h = scope.root_nanbox_f64(on_fulfilled);
    let on_rejected_h = scope.root_nanbox_f64(on_rejected);

    // SpeciesConstructor(promise, %Promise%) — reads this.constructor once.
    let c = promise_species_constructor(
        receiver_h.get_nanbox_f64(),
        crate::value::js_nanbox_pointer(_closure as i64),
    );
    let c_h = scope.root_nanbox_f64(c);

    then_with_constructor(
        promise_h.get_nanbox_f64(),
        on_fulfilled_h.get_nanbox_f64(),
        on_rejected_h.get_nanbox_f64(),
        c_h.get_nanbox_f64(),
    )
}

/// `Promise.prototype.then` past its SpeciesConstructor step: the reactions
/// of the native `promise`, with a derived promise made by `c`.
fn then_with_constructor(promise: f64, on_fulfilled: f64, on_rejected: f64, c: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let promise_h = scope.root_nanbox_f64(promise);
    let on_fulfilled_h = scope.root_nanbox_f64(on_fulfilled);
    let on_rejected_h = scope.root_nanbox_f64(on_rejected);
    let c_h = scope.root_nanbox_f64(c);
    if standalone_default_capability(c_h.get_nanbox_f64()) {
        // Fast path: native then.
        let promise =
            crate::value::js_nanbox_get_pointer(promise_h.get_nanbox_f64()) as *mut Promise;
        return box_promise_ptr(js_promise_then(
            promise,
            arg_to_closure(on_fulfilled_h.get_nanbox_f64()),
            arg_to_closure(on_rejected_h.get_nanbox_f64()),
        ));
    }

    // The derived instance is the native derived promise with C's prototype.
    // Without a fulfillment handler the value itself resolves it, and its
    // `then` is read again: only the capability's `resolve` does that.
    if super::spec_combinators::is_callable_value(on_fulfilled_h.get_nanbox_f64())
        && super::subclass::makes_plain_instances(c_h.get_nanbox_f64())
    {
        let next = js_promise_then(
            crate::value::js_nanbox_get_pointer(promise_h.get_nanbox_f64()) as *mut Promise,
            arg_to_closure(on_fulfilled_h.get_nanbox_f64()),
            arg_to_closure(on_rejected_h.get_nanbox_f64()),
        );
        return super::subclass::instance_over(c_h.get_nanbox_f64(), next);
    }

    // Slow path: NewPromiseCapability(C) + PerformPromiseThen.
    let cap = super::spec_combinators::new_promise_capability(c_h.get_nanbox_f64());
    let promise = crate::value::js_nanbox_get_pointer(promise_h.get_nanbox_f64()) as *mut Promise;
    perform_promise_then_with_cap(
        promise,
        on_fulfilled_h.get_nanbox_f64(),
        on_rejected_h.get_nanbox_f64(),
        cap.resolve,
        cap.reject,
        cap.promise,
    )
}

/// How the thenable job calls the intrinsic `then` of a Promise subclass
/// instance, whose result nobody receives.
pub(super) enum AdoptThen {
    /// The derived promise is not made: making it runs no code of the program
    /// and no async hook reports it. The value is the instance's native promise.
    Direct(f64),
    /// The whole algorithm from its SpeciesConstructor answer on: the native
    /// promise and the constructor.
    With(f64, f64),
}

/// Is `then_action` this realm's %Promise.prototype.then%? A native realm has
/// its own.
pub(super) fn is_intrinsic_then(then_action: f64) -> bool {
    #[cfg(feature = "native-host-objects")]
    if crate::gc::host_active() {
        return false;
    }
    let then = crate::value::JSValue::from_bits(then_action.to_bits());
    then.is_pointer()
        && crate::closure::closure_info(then.as_pointer())
            .is_some_and(|info| info.code == promise_prototype_then_thunk as *const u8)
}

/// Whether a promise the intrinsic `then` makes for nobody would be reported.
fn derived_promise_is_observed() -> bool {
    #[cfg(feature = "native-host-objects")]
    if crate::gc::host_active() {
        return true;
    }
    crate::async_hook_slots::promise_hooks_active() || crate::v8::promise_hooks_active()
}

/// [`AdoptThen::Direct`] of a subclass instance, when its layouts answer
/// `constructor` and the classes `@@species`: no getter runs, nothing throws.
pub(super) fn adopt_plain_instance(thenable: f64) -> Option<f64> {
    if derived_promise_is_observed() {
        return None;
    }
    let obj = crate::object::field_get_set::runtime_read_site::object_receiver(thenable)?;
    // SAFETY: a live ordinary object.
    let c = unsafe { crate::runtime_state_key!(b"constructor").probe_object(obj) }?;
    let scope = crate::gc::RuntimeHandleScope::new();
    let thenable = scope.root_nanbox_f64(thenable);
    if !crate::object::default_derived_constructor::constructs_only_promise(c)
        || !crate::object::default_derived_constructor::has_promise_species(c)
    {
        return None;
    }
    let backing = super::subclass::own_backing_promise(thenable.get_nanbox_f64())?;
    Some(crate::value::js_nanbox_pointer(backing as i64))
}

/// The reads of %Promise.prototype.then% on a subclass instance:
/// `constructor` and its `@@species`, once each and in order (either can
/// throw). `None`, having read nothing, for every other call.
pub(super) fn adopt_subclass_instance(thenable: f64) -> Option<AdoptThen> {
    let backing = super::subclass::own_backing_promise(thenable)?;
    if derived_promise_is_observed() {
        return None;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let backing = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(backing as i64));
    let c = scope.root_nanbox_f64(promise_species_constructor(
        thenable,
        f64::from_bits(crate::value::TAG_UNDEFINED),
    ));
    let direct = standalone_default_capability(c.get_nanbox_f64())
        || crate::object::default_derived_constructor::constructs_only_promise(c.get_nanbox_f64());
    Some(if direct {
        AdoptThen::Direct(backing.get_nanbox_f64())
    } else {
        AdoptThen::With(backing.get_nanbox_f64(), c.get_nanbox_f64())
    })
}

impl AdoptThen {
    pub(super) fn root(self, scope: &crate::gc::RuntimeHandleScope) -> RootedAdoptThen<'_> {
        let (promise, constructor) = match self {
            AdoptThen::Direct(promise) => (promise, None),
            AdoptThen::With(promise, c) => (promise, Some(scope.root_nanbox_f64(c))),
        };
        RootedAdoptThen {
            promise: scope.root_nanbox_f64(promise),
            constructor,
        }
    }
}

/// An [`AdoptThen`] held across the birth of the job's resolving functions.
pub(super) struct RootedAdoptThen<'scope> {
    promise: crate::gc::RuntimeHandle<'scope>,
    constructor: Option<crate::gc::RuntimeHandle<'scope>>,
}

impl RootedAdoptThen<'_> {
    pub(super) fn run(&self, on_fulfilled: f64, on_rejected: f64) {
        let promise = self.promise.get_nanbox_f64();
        match &self.constructor {
            Some(c) => {
                then_with_constructor(promise, on_fulfilled, on_rejected, c.get_nanbox_f64());
            }
            None => {
                js_promise_then(
                    crate::value::js_nanbox_get_pointer(promise) as *mut Promise,
                    arg_to_closure(on_fulfilled),
                    arg_to_closure(on_rejected),
                );
            }
        }
    }
}

pub(crate) extern "C" fn promise_prototype_catch_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    on_rejected: f64,
) -> f64 {
    let receiver = this.as_f64();
    let args = [f64::from_bits(crate::value::TAG_UNDEFINED), on_rejected];
    call_receiver_then(receiver, &args)
}

// ---------------------------------------------------------------------------
// Promise.prototype.finally (ECMA-262 §27.2.5.3) — spec-compliant
// ---------------------------------------------------------------------------

pub(crate) extern "C" fn promise_prototype_finally_thunk(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    on_finally: f64,
) -> f64 {
    use crate::closure::{js_closure_alloc, js_closure_set_capture_f64};

    let receiver = this.as_f64();

    // receiver must be a JS Object — pointer-tagged, not a registered symbol, not a handle.
    if !is_promise_species_object(receiver) {
        throw_promise_finally_non_object();
    }

    // All observable constructor/species reads and continuation births may
    // collect. Keep the public receiver and actual immutable method owner.
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver_h = scope.root_nanbox_f64(receiver);
    let on_finally_h = scope.root_nanbox_f64(on_finally);
    let c = promise_species_constructor(
        receiver_h.get_nanbox_f64(),
        crate::value::js_nanbox_pointer(_closure as i64),
    );
    let c = scope.root_nanbox_f64(c);

    let (then_finally, catch_finally) =
        if !super::spec_combinators::is_callable_value(on_finally_h.get_nanbox_f64()) {
            // Not callable: pass on_finally as both args (§27.2.5.3 step 5).
            (on_finally_h.get_nanbox_f64(), on_finally_h.get_nanbox_f64())
        } else {
            // Build spec-compliant thenFinally and catchFinally closures.
            let tf = scope.root_raw_mut_ptr(js_closure_alloc(
                crate::fn_info!(spec_then_finally_fn, 1; with_declared(1)),
                2,
            ));
            tf.with_mut_ptr(|p| js_closure_set_capture_f64(p, 0, c.get_nanbox_f64()));
            tf.with_mut_ptr(|p| js_closure_set_capture_f64(p, 1, on_finally_h.get_nanbox_f64()));

            let cf = scope.root_raw_mut_ptr(js_closure_alloc(
                crate::fn_info!(spec_catch_finally_fn, 1; with_declared(1)),
                2,
            ));
            cf.with_mut_ptr(|p| js_closure_set_capture_f64(p, 0, c.get_nanbox_f64()));
            cf.with_mut_ptr(|p| js_closure_set_capture_f64(p, 1, on_finally_h.get_nanbox_f64()));

            let tf_f = f64::from_bits(
                tf.with_mut_ptr(|p: *mut crate::closure::ClosureHeader| {
                    crate::value::JSValue::pointer(p as *const u8)
                })
                .bits(),
            );
            let cf_f = f64::from_bits(
                cf.with_mut_ptr(|p: *mut crate::closure::ClosureHeader| {
                    crate::value::JSValue::pointer(p as *const u8)
                })
                .bits(),
            );
            (tf_f, cf_f)
        };

    // Invoke(receiver, "then", [thenFinally, catchFinally]).
    let args = [then_finally, catch_finally];
    call_receiver_then(receiver_h.get_nanbox_f64(), &args)
}

/// Return the `Promise.prototype[property]` closure for a promise's
/// `then`/`catch`/`finally` value-read, or `None` for any other property.
/// Returns the shared prototype method so `p.then === Promise.prototype.then`
/// (spec-required identity) and `.call(receiver)` properly receives the caller's
/// `this` as its receiver parameter rather than a captured pointer.
pub(crate) unsafe fn js_promise_bound_method(
    _promise: *mut Promise,
    property: &str,
) -> Option<f64> {
    #[cfg(feature = "native-host-objects")]
    if crate::gc::host_active() {
        assert!(
            !_promise.is_null(),
            "native Promise method lookup requires its actual receiver"
        );
        return Some(
            crate::object::global_this::host_promise_intrinsics::property(
                crate::value::js_nanbox_pointer(_promise as i64),
                property,
            ),
        );
    }
    if !matches!(property, "then" | "catch" | "finally") {
        return None;
    }
    let ctor = get_intrinsic_promise();
    let ctor_bits = ctor.to_bits();
    if (ctor_bits & crate::value::TAG_MASK) != crate::value::POINTER_TAG {
        return None;
    }
    let ctor_ptr = (ctor_bits & crate::value::POINTER_MASK) as usize;
    if ctor_ptr == 0 {
        return None;
    }
    let proto_val = crate::closure::closure_get_dynamic_prop(ctor_ptr, "prototype");
    if proto_val.to_bits() == crate::value::TAG_UNDEFINED {
        return None;
    }
    let method = crate::value::js_dynamic_object_get_property(
        proto_val,
        property.as_ptr() as *const i8,
        property.len(),
    );
    if method.to_bits() == crate::value::TAG_UNDEFINED {
        return None;
    }
    Some(method)
}

/// Fulfilled-path wrapper for `.finally()`.
/// Captures [on_finally, next_promise].
/// Called with the upstream fulfilled `value`.
extern "C" fn finally_fulfill_wrapper(
    closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    super::api_hooks::FINALLY_FULFILL.installed()(closure, this, value)
}

pub(super) extern "C" fn finally_fulfill_installed(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    finally_wrapper_common(closure, value, true)
}

/// Rejected-path wrapper for `.finally()`.
/// Captures [on_finally, next_promise].
/// Called with the upstream rejection `reason`.
extern "C" fn finally_reject_wrapper(
    closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    reason: f64,
) -> f64 {
    super::api_hooks::FINALLY_REJECT.installed()(closure, this, reason)
}

pub(super) extern "C" fn finally_reject_installed(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    reason: f64,
) -> f64 {
    finally_wrapper_common(closure, reason, false)
}

/// Shared body for both `.finally()` wrappers (issue #2825).
///
/// Node's `Promise.prototype.finally(onFinally)` semantics:
///   - `onFinally()` is called with no arguments.
///   - If it **throws**, the chained promise (`next`) rejects with the thrown
///     value, OVERRIDING the upstream outcome.
///   - If it returns a **Promise/thenable**, the chained promise waits for it:
///       * cleanup fulfilled → settle `next` with the ORIGINAL outcome
///         (the cleanup's fulfillment value is ignored).
///       * cleanup rejected → reject `next` with the CLEANUP reason
///         (overriding the upstream outcome).
///   - Otherwise (non-thenable return / non-callable onFinally), settle `next`
///     with the original outcome after one extra microtask hop (matching
///     Node's `.finally()` microtask depth).
///
/// `orig` is the upstream value (fulfilled) or reason (rejected); `is_fulfilled`
/// selects which.
fn finally_wrapper_common(
    closure: *const crate::closure::ClosureHeader,
    orig: f64,
    is_fulfilled: bool,
) -> f64 {
    use crate::closure::{js_closure_alloc, js_closure_set_capture_f64};

    let on_finally =
        crate::closure::closure_capture_ref(closure, 0) as *const crate::closure::ClosureHeader;
    let next = crate::closure::closure_capture_ref(closure, 1) as *mut Promise;
    // #11821: `onFinally()` is user code and the continuations below allocate;
    // any of them can run a moving minor. The original outcome (`orig`) and
    // `next` were Rust locals across those calls, so `next` settled with a
    // pre-move address — `await p.finally(cleanup)` resumed with a dangling
    // value. Every later read comes from these roots.
    let scope = crate::gc::RuntimeHandleScope::new();
    let orig_handle = scope.root_nanbox_f64(orig);
    let next_handle = scope.root_raw_mut_ptr(next);

    // Non-callable onFinally (e.g. `.finally(1)`): act like `.then(undefined,
    // undefined)` — pass the original outcome through after one extra hop.
    if on_finally.is_null() {
        finally_settle_next_with_extra_hop(next, orig, is_fulfilled);
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }

    // Call `onFinally()` under a dedicated try-frame so a throw from the
    // callback rejects `next` (overriding the upstream outcome) instead of
    // unwinding past us to the microtask runner's trap — whose `(*cur).next`
    // is null here (js_promise_finally clears it), so a throw would otherwise
    // be swallowed.
    let undef = f64::from_bits(crate::value::TAG_UNDEFINED);
    // Spec (Promise.prototype.finally): `onFinally` is invoked with NO
    // arguments. Calling it with a single `undefined` made `arguments.length`
    // report 1, failing every finally test that asserts a zero-arg invocation.
    // (Armed in a C trampoline frame, #9305; the rejection below runs after
    // the trap is popped, as before.)
    let ret = match crate::exception::catch_js_throw(|| {
        crate::promise::host_calls::call0(on_finally, crate::closure::plain_call_receiver())
    }) {
        Ok(ret) => ret,
        Err(exc) => {
            // onFinally threw — reject `next` with the thrown value.
            next_handle.with_mut_ptr::<Promise, _>(|next| {
                if !next.is_null() {
                    js_promise_reject(next, exc);
                }
            });
            return undef;
        }
    };

    // If onFinally returned a Promise/thenable, adopt it: wait for it before
    // settling `next`. `js_assimilate_thenable` returns a native Promise for
    // both real Promises and user thenables, or the value unchanged otherwise.
    let cleanup = js_assimilate_thenable(ret);
    if js_value_is_promise(cleanup) != 0 {
        let inner = crate::value::js_nanbox_get_pointer(cleanup) as *mut Promise;
        if !inner.is_null() {
            let cleanup_handle = scope.root_nanbox_f64(cleanup);
            // On cleanup fulfillment: settle `next` with the original outcome.
            let on_ok = js_closure_alloc(crate::fn_info!(finally_cleanup_fulfill, 1), 3);
            next_handle.with_mut_ptr::<Promise, _>(|next| {
                crate::closure::closure_set_capture_ref(on_ok, 0, next as i64)
            });
            js_closure_set_capture_f64(on_ok, 1, orig_handle.get_nanbox_f64());
            js_closure_set_capture_f64(
                on_ok,
                2,
                f64::from_bits(if is_fulfilled {
                    crate::value::TAG_TRUE
                } else {
                    crate::value::TAG_FALSE
                }),
            );
            let on_ok_handle = scope.root_raw_mut_ptr(on_ok);
            // On cleanup rejection: reject `next` with the cleanup reason.
            // (`on_ok` is re-read after the allocation; the capture store
            // below does not allocate.)
            let (on_err, on_ok) =
                on_ok_handle.across_mut::<crate::closure::ClosureHeader, _>(|| {
                    js_closure_alloc(crate::fn_info!(finally_cleanup_reject, 1), 1)
                });
            next_handle.with_mut_ptr::<Promise, _>(|next| {
                crate::closure::closure_set_capture_ref(on_err, 0, next as i64)
            });
            let cleanup = cleanup_handle.get_nanbox_f64();
            // Use Invoke(cleanup, "then", …) to respect any user-installed own
            // `then` property on the cleanup promise (observable-then-calls tests).
            // Wrap in a try-frame: call_receiver_then can throw (e.g. non-callable
            // `then`, or a getter that throws) after the earlier frame has ended.
            let on_ok_f = f64::from_bits(crate::value::JSValue::pointer(on_ok as *const u8).bits());
            let on_err_f =
                f64::from_bits(crate::value::JSValue::pointer(on_err as *const u8).bits());
            let args = [on_ok_f, on_err_f];
            match crate::exception::catch_js_throw(|| {
                call_receiver_then(cleanup, &args);
            }) {
                Ok(()) => {}
                Err(exc) => {
                    next_handle.with_mut_ptr::<Promise, _>(|next| {
                        if !next.is_null() {
                            js_promise_reject(next, exc);
                        }
                    });
                }
            }
            return undef;
        }
    }

    // Plain (non-thenable) return value: pass the original outcome through
    // after one extra microtask hop.
    // `finally_settle_next_with_extra_hop` roots `next` before it allocates.
    next_handle.with_mut_ptr::<Promise, _>(|next| {
        finally_settle_next_with_extra_hop(next, orig_handle.get_nanbox_f64(), is_fulfilled)
    });
    undef
}

/// Settle `next` with the original outcome after one extra microtask hop,
/// matching Node's `.finally()` microtask depth.
fn finally_settle_next_with_extra_hop(next: *mut Promise, orig: f64, is_fulfilled: bool) {
    use crate::closure::{js_closure_alloc, js_closure_set_capture_f64};
    if next.is_null() {
        return;
    }
    let pass_fn = if is_fulfilled {
        crate::fn_info!(finally_passthrough_fulfill, 1)
    } else {
        crate::fn_info!(finally_passthrough_reject, 1)
    };
    // #11821: both allocations below can collect.
    let scope = crate::gc::RuntimeHandleScope::new();
    let next_handle = scope.root_raw_mut_ptr(next);
    let orig_handle = scope.root_nanbox_f64(orig);
    let pass = js_closure_alloc(pass_fn, 2);
    next_handle.with_mut_ptr::<Promise, _>(|next| {
        crate::closure::closure_set_capture_ref(pass, 0, next as i64)
    });
    js_closure_set_capture_f64(pass, 1, orig_handle.get_nanbox_f64());
    let pass_handle = scope.root_raw_mut_ptr(pass);
    let (undef_promise, pass) = pass_handle.across_mut::<crate::closure::ClosureHeader, _>(|| {
        js_promise_resolved(f64::from_bits(crate::value::TAG_UNDEFINED))
    });
    // js_promise_then's side-effect is enqueuing `pass` to run next iteration.
    js_promise_then(undef_promise, pass, ptr::null());
}

/// Cleanup-fulfilled handler: settle `next` with the ORIGINAL outcome.
/// Captures [next_promise_ptr (i64), orig (f64), is_fulfilled (TAG_TRUE/FALSE)].
extern "C" fn finally_cleanup_fulfill(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    _cleanup_value: f64,
) -> f64 {
    use crate::closure::js_closure_get_capture_f64;
    let next = crate::closure::closure_capture_ref(closure, 0) as *mut Promise;
    let orig = js_closure_get_capture_f64(closure, 1);
    let is_fulfilled = js_closure_get_capture_f64(closure, 2).to_bits() == crate::value::TAG_TRUE;
    if !next.is_null() {
        if is_fulfilled {
            js_promise_resolve(next, orig);
        } else {
            js_promise_reject(next, orig);
        }
    }
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

/// Cleanup-rejected handler: reject `next` with the CLEANUP reason (overrides
/// the upstream outcome). Captures [next_promise_ptr (i64)].
pub(crate) extern "C" fn finally_cleanup_reject(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    cleanup_reason: f64,
) -> f64 {
    let next = crate::closure::closure_capture_ref(closure, 0) as *mut Promise;
    if !next.is_null() {
        js_promise_reject(next, cleanup_reason);
    }
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

/// Passthrough closure for the extra hop in the fulfilled path.
/// Captures [next_promise_ptr (i64), value (f64)].
extern "C" fn finally_passthrough_fulfill(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    _: f64,
) -> f64 {
    use crate::closure::js_closure_get_capture_f64;
    let next = crate::closure::closure_capture_ref(closure, 0) as *mut Promise;
    let value = js_closure_get_capture_f64(closure, 1);
    if !next.is_null() {
        // V8 hop parity: `.finally(cb).then(X)` fires `X` on the FOURTH tick
        // in Node (hops.js `finally-then`: t0 t1 t2 t3 X) — the spec's
        // ThenFinally resolves `next` through `promiseResolve(C, cb()).then(
        // () => value)`, whose then-return propagation costs one more tick
        // than this passthrough's old direct `js_promise_resolve(next, v)`.
        // Settle `next` via a propagation task instead.
        let scope = crate::gc::RuntimeHandleScope::new();
        let next_handle = scope.root_raw_mut_ptr(next);
        let value_handle = scope.root_nanbox_f64(value);
        let context = capture_context();
        let ((async_id, trigger_async_id), next) = next_handle.across_mut::<Promise, _>(|| {
            next_handle.with_mut_ptr::<Promise, _>(|next| unsafe {
                ((*next).async_id, (*next).trigger_async_id)
            })
        });
        TASK_QUEUE.with(|q| {
            q.borrow_mut().enqueue_promise_job(Task::AsyncStep(
                std::ptr::null(),
                value_handle.get_nanbox_f64(),
                next,
                false,
                context,
                std::ptr::null_mut(),
                async_id,
                trigger_async_id,
            ));
        });
        crate::event_pump::js_notify_promise_progress();
    }
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

/// Passthrough closure for the extra hop in the rejected path.
/// Captures [next_promise_ptr (i64), reason (f64)].
extern "C" fn finally_passthrough_reject(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    _: f64,
) -> f64 {
    use crate::closure::js_closure_get_capture_f64;
    let next = crate::closure::closure_capture_ref(closure, 0) as *mut Promise;
    let reason = js_closure_get_capture_f64(closure, 1);
    if !next.is_null() {
        // Same extra tick as the fulfilled passthrough (V8 hop parity).
        let scope = crate::gc::RuntimeHandleScope::new();
        let next_handle = scope.root_raw_mut_ptr(next);
        let reason_handle = scope.root_nanbox_f64(reason);
        let context = capture_context();
        let ((async_id, trigger_async_id), next) = next_handle.across_mut::<Promise, _>(|| {
            next_handle.with_mut_ptr::<Promise, _>(|next| unsafe {
                ((*next).async_id, (*next).trigger_async_id)
            })
        });
        TASK_QUEUE.with(|q| {
            q.borrow_mut().enqueue_promise_job(Task::AsyncStep(
                std::ptr::null(),
                reason_handle.get_nanbox_f64(),
                next,
                true,
                context,
                std::ptr::null_mut(),
                async_id,
                trigger_async_id,
            ));
        });
        crate::event_pump::js_notify_promise_progress();
    }
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

#[cfg(test)]
mod leaf_arm_tests {
    use super::*;

    fn on_fresh_thread(f: impl FnOnce() + Send + 'static) {
        std::thread::spawn(move || {
            crate::gc::gc_init();
            let _no_move = crate::gc::GcSuppressScope::new();
            f();
        })
        .join()
        .unwrap();
    }

    #[test]
    fn leaf_arm_builds_a_pending_unpinned_promise_with_fresh_ids() {
        on_fresh_thread(|| {
            let first = js_promise_new();
            let second = js_promise_new();
            unsafe {
                assert!(matches!((*first).state, PromiseState::Pending));
                assert!(crate::object::cell_meta::promise_cell_meta(first).is_null());
                assert_eq!((*first).native_pinned, 0);
                assert!((*second).async_id > (*first).async_id);
                assert_eq!(
                    (*first).trigger_async_id,
                    crate::async_hook_slots::execution_async_id_u64()
                );
            }
        });
    }

    #[test]
    fn a_parent_keeps_the_rooted_arm_and_its_trigger_id() {
        on_fresh_thread(|| {
            let parent = js_promise_new();
            unsafe { (*parent).async_id = 4242 };
            let child = js_promise_new_with_parent_impl(parent, false);
            unsafe {
                assert_eq!((*child).trigger_async_id, 4242);
            }
        });
    }

    #[test]
    fn force_malloc_keeps_the_pinned_arm() {
        on_fresh_thread(|| {
            let promise = js_promise_new_with_parent_impl(std::ptr::null_mut(), true);
            unsafe {
                assert_eq!((*promise).native_pinned, 1);
            }
        });
    }
}

// Exact current runtime endpoints and their real allocation capture layouts.
#[cfg(feature = "native-host-jobs")]
pub(crate) fn native_promise_internal_shape(code: *const u8, captures: u32) -> bool {
    (code == promise_forward_resolve as *const u8 && matches!(captures, 1))
        || (code == promise_forward_reject as *const u8 && matches!(captures, 1))
        || (code == then_cap_fulfill_fn as *const u8 && matches!(captures, 3))
        || (code == then_cap_reject_fn as *const u8 && matches!(captures, 3))
        || (code == spec_value_return_fn as *const u8 && matches!(captures, 1))
        || (code == spec_reason_thrower_fn as *const u8 && matches!(captures, 1))
        || (code == spec_then_finally_fn as *const u8 && matches!(captures, 2))
        || (code == spec_catch_finally_fn as *const u8 && matches!(captures, 2))
        || (code == finally_fulfill_wrapper as *const u8 && matches!(captures, 2))
        || (code == finally_reject_wrapper as *const u8 && matches!(captures, 2))
        || (code == finally_cleanup_fulfill as *const u8 && matches!(captures, 3))
        || (code == finally_cleanup_reject as *const u8 && matches!(captures, 1))
        || (code == finally_passthrough_fulfill as *const u8 && matches!(captures, 2))
        || (code == finally_passthrough_reject as *const u8 && matches!(captures, 2))
}
