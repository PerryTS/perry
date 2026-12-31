//! What a `Timeout` that fired keeps, so that `refresh()` in a later turn can
//! start it again: `[delay, refed, callback, ...args]`, a private edge of the
//! handle object. The store drops the entry, so the callback and its arguments
//! live exactly as long as the program holds the `Timeout`.

use super::handle_object::TIMEOUT_CLASS_ID;
use super::*;
use crate::array::ArrayHeader;
use crate::gc::RuntimeHandle;

const DELAY: u32 = 0;
const REFED: u32 = 1;
const CALLBACK: u32 = 2;
const ARGS: u32 = 3;

/// The private slot of a `Timeout`, with the record that owns it.
fn slot(timer: f64) -> Option<(usize, *mut u64)> {
    let (_, is_immediate) = timer_handle_parts(timer)?;
    if is_immediate {
        return None;
    }
    let obj = crate::value::js_nanbox_get_pointer(timer) as *mut crate::object::ObjectHeader;
    unsafe {
        debug_assert_eq!((*obj).class_id, TIMEOUT_CLASS_ID);
        let meta = crate::meta_read!(crate::meta_obj_runtime_born!(obj));
        Some((
            meta as usize,
            std::ptr::addr_of_mut!((*meta).boxed_primitive),
        ))
    }
}

/// The callback of `timer` and its microtasks ran, and nothing armed it again.
pub(super) fn keep(
    timer: &RuntimeHandle<'_>,
    callback: &RuntimeHandle<'_>,
    args: &[RuntimeHandle<'_>],
    delay_ms: u64,
    refed: bool,
) {
    // Nothing moves until the slot names the array.
    let _no_move = crate::gc::GcSuppressScope::new();
    let mut start = Vec::with_capacity(ARGS as usize + args.len());
    start.extend([
        delay_ms as f64,
        f64::from(u8::from(refed)),
        callback.get_nanbox_f64(),
    ]);
    start.extend(args.iter().map(RuntimeHandle::get_nanbox_f64));
    let start = crate::array::js_array_from_f64(start.as_ptr(), start.len() as u32);
    if let Some((meta, slot)) = slot(timer.get_nanbox_f64()) {
        let start = crate::value::js_nanbox_pointer(start as i64);
        crate::gc::runtime_store_gc_jsvalue_slot(meta, slot as usize, start.to_bits());
    }
}

/// Take what `timer` kept. A timer that is armed again has it in the store, and
/// one that was cleared never starts again. Any value may be asked.
pub(super) fn take(timer: f64) -> Option<*mut ArrayHeader> {
    let (meta, slot) = slot(timer)?;
    let start = unsafe { *slot };
    if start == 0 {
        return None;
    }
    crate::gc::runtime_store_gc_jsvalue_slot(meta, slot as usize, 0);
    Some(crate::value::js_nanbox_get_pointer(f64::from_bits(start)) as *mut ArrayHeader)
}

/// `timer.refresh()`. Returns the timer, which a collection may have moved.
pub(super) fn refresh(timer: f64, id: i64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let timer = scope.root_nanbox_f64(timer);
    if let Some(start) = take(timer.get_nanbox_f64()) {
        // The registry forgets old ids. While it knows this one, its answer is
        // newer: `ref()` and `unref()` work on a timer that fired.
        let refed = ref_states::recorded_ref_state(id)
            .unwrap_or(crate::array::js_array_get_f64(start, REFED) != 0.0);
        let delay_ms = crate::array::js_array_get_f64(start, DELAY) as u64;
        let mut entry = Entry::callback(
            Due {
                id,
                class: Class::Timeout,
                deadline: ensure_initialized(),
                delay_ms,
            },
            crate::value::js_nanbox_get_pointer(crate::array::js_array_get_f64(start, CALLBACK)),
            timer.get_nanbox_f64(),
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
        store::with_current(|timers| timers.restore_fired(entry));
    }
    js_timer_refresh(id);
    timer.get_nanbox_f64()
}
