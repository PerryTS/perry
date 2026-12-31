//! What a `Timeout` that fired keeps, so that `refresh()` can start it again
//! once its callback is over: `[delay, idleStart, callback, ...args]`, a private
//! edge of the handle object. The store drops the entry, so the callback and its
//! arguments live exactly as long as the program holds the `Timeout`.

use super::handle_object::{handle_has_ref, set_timeout_id, timer_state_ptr};
use super::*;
use crate::array::ArrayHeader;
use crate::gc::RuntimeHandle;

const DELAY: u32 = 0;
const IDLE_START: u32 = 1;
const CALLBACK: u32 = 2;
const ARGS: u32 = 3;

/// The private slot of a `Timeout`, with the record that owns it.
fn slot(timer: f64) -> Option<(usize, *mut u64)> {
    let (_, is_immediate) = timer_handle_parts(timer)?;
    if is_immediate {
        return None;
    }
    let meta = timer_state_ptr(timer)?;
    Some((meta as usize, unsafe {
        std::ptr::addr_of_mut!((*meta).boxed_primitive)
    }))
}

fn kept(slot: *mut u64) -> Option<*mut ArrayHeader> {
    let start = unsafe { *slot };
    (start != 0)
        .then(|| crate::value::js_nanbox_get_pointer(f64::from_bits(start)) as *mut ArrayHeader)
}

/// The callback of `timer` is over, and nothing in it armed the timer again.
pub(super) fn keep(
    timer: &RuntimeHandle<'_>,
    callback: &RuntimeHandle<'_>,
    args: &[RuntimeHandle<'_>],
    entry: &Entry,
) {
    // Nothing moves until the slot names the array.
    let _no_move = crate::gc::GcSuppressScope::new();
    let mut start = Vec::with_capacity(ARGS as usize + args.len());
    start.extend([
        entry.delay_ms as f64,
        entry.idle_start(ensure_initialized()),
        callback.get_nanbox_f64(),
    ]);
    start.extend(args.iter().map(RuntimeHandle::get_nanbox_f64));
    let start = crate::array::js_array_from_f64(start.as_ptr(), start.len() as u32);
    if let Some((meta, slot)) = slot(timer.get_nanbox_f64()) {
        let start = crate::value::js_nanbox_pointer(start as i64);
        crate::gc::runtime_store_gc_jsvalue_slot(meta, slot as usize, start.to_bits());
    }
}

/// `_idleStart` of a timer that fired.
pub(super) fn idle_start(timer: f64) -> Option<f64> {
    let (_, slot) = slot(timer)?;
    Some(crate::array::js_array_get_f64(kept(slot)?, IDLE_START))
}

/// Take what `timer` kept. A timer that is armed again has it in the store, and
/// one that was cleared never starts again. Any value may be asked.
pub(super) fn take(timer: f64) -> Option<*mut ArrayHeader> {
    let (meta, slot) = slot(timer)?;
    let start = kept(slot)?;
    crate::gc::runtime_store_gc_jsvalue_slot(meta, slot as usize, 0);
    Some(start)
}

/// `timer.refresh()`. Returns the timer, which a collection may have moved.
pub(super) fn refresh(timer: f64, id: i64) -> f64 {
    let Some(start) = take(timer) else {
        js_timer_refresh(id);
        return timer;
    };
    // Its callback is over: Node makes it a new async resource, and the number
    // of a `Timeout` is the id of that. The old one names nothing any more.
    let refed = handle_has_ref(timer, id);
    let id = next_timer_id();
    set_timeout_id(timer, id);
    let delay_ms = crate::array::js_array_get_f64(start, DELAY) as u64;
    let mut entry = Entry::callback(
        Due {
            id,
            class: Class::Timeout,
            deadline: loop_now(ensure_initialized()) + Duration::from_millis(delay_ms),
            delay_ms,
        },
        crate::value::js_nanbox_get_pointer(crate::array::js_array_get_f64(start, CALLBACK)),
        timer,
        (ARGS..unsafe { (*start).length })
            .map(|index| crate::array::js_array_get_f64(start, index))
            .collect(),
        crate::async_context::AsyncContextSnapshot::default(),
        crate::async_hook_slots::AsyncResourceIds {
            async_id: 0,
            trigger_async_id: 0,
        },
        Some(register_scheduled_timer(id)),
    );
    entry.refed = refed;
    record_timer_ref_state(id, refed);
    // Armed first: an `init` hook can clear it.
    store::with_current(|timers| timers.insert_timer(entry));

    let scope = crate::gc::RuntimeHandleScope::new();
    let timer = scope.root_nanbox_f64(timer);
    let ids =
        crate::async_hook_slots::init_scheduled_resource("Timeout", timer.get_nanbox_f64(), None);
    // Nothing but this scope holds the new state until the store has it.
    if let Some(state) = crate::async_hook_slots::resource_state::get(ids.async_id) {
        let _kept = scope.root_raw_mut_ptr(state);
    }
    let async_id = ids.async_id;
    let context = crate::async_context::capture_context();
    if !store::with_current(|timers| timers.set_resource(id, context, ids)) {
        enqueue_destroy_ids([Some(async_id), None]);
    }
    sync_loop_timer();
    timer.get_nanbox_f64()
}
