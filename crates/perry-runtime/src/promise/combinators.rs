//! Promise combinators — `Promise.all`, `Promise.race`, `Promise.any`,
//! `Promise.allSettled` — plus the executor entry, thenable
//! assimilation, the scheduled-resolve queue, and `is_promise` probes.

use super::*;

use super::assimilate::{
    assimilate_via_then_property, enqueue_thenable_job, get_then_action,
    promise_resolve_assimilating,
};

#[derive(Clone, Copy)]
pub(crate) struct PromiseAllState {
    pub result_promise: *mut Promise,
    pub results_arr: *mut crate::array::ArrayHeader,
    pub state_arr: *mut crate::array::ArrayHeader,
    pub index: u32,
}

/// Drain ALL `PromiseAllState` entries associated with `promise`.
///
/// A pending promise can be reused as an input to multiple
/// `Promise.all([...])` calls — e.g.:
///
/// ```js
/// const p = somePending();
/// Promise.all([p, x]);
/// Promise.all([p, y]);
/// ```
///
/// Each `Promise.all` call registers its own `PromiseAllState` keyed by
/// `p as usize`. When `p` settles we must complete every registered
/// state, not just the first one.
#[inline]
pub(crate) fn promise_all_take_all_handlers(promise: *mut Promise) -> Vec<PromiseAllState> {
    if promise.is_null() {
        return Vec::new();
    }
    unsafe {
        let list = owned_state::take_list(promise, owned_state::ALL_STATES);
        if list.is_null() {
            return Vec::new();
        }
        let len = (*list).length;
        (0..len / 4)
            .map(|i| PromiseAllState {
                result_promise: owned_state::pointer_at(list, i * 4),
                results_arr: owned_state::pointer_at(list, i * 4 + 1),
                state_arr: owned_state::pointer_at(list, i * 4 + 2),
                index: crate::array::js_array_get_f64(list, i * 4 + 3) as u32,
            })
            .collect()
    }
}

#[inline]
pub(super) fn promise_all_settle(state: PromiseAllState, value: f64, is_fulfilled: bool) {
    if is_fulfilled {
        promise_all_fulfill_direct(state, value);
    } else {
        promise_all_reject_direct(state.result_promise, state.state_arr, value);
    }
}

/// Attach the allocation-free `Promise.all` state used when every observable
/// combinator hook has been ruled out. Settled inputs become ordinary
/// microtasks; a pending input with an empty reaction slot holds the state in
/// that slot (`all_slot`); other pending inputs park it in the owner's GC
/// array that `js_promise_resolve` drains on settlement.
pub(super) fn attach_promise_all_state(promise: *mut Promise, state: PromiseAllState) {
    if promise.is_null() {
        return;
    }
    mark_rejection_handled(promise);
    // An earlier element reaction in the slot moves to the owned-state list
    // first, which keeps registration order (see `all_slot::yield_slot`).
    super::all_slot::yield_slot(promise);

    // The direct PromiseAllState list shares the Promise's ownership, but it is a
    // separate queue from the promise's ordinary reaction slot. If a reaction
    // is already registered, parking the state here would let Promise.all
    // overtake that earlier reaction when the promise settles. Join the
    // ordered overflow path in that uncommon case; a promise with no prior
    // reaction keeps the direct fast path below.
    let has_prior_reaction = unsafe {
        !(*promise).on_fulfilled.is_null()
            || !(*promise).on_rejected.is_null()
            || !(*promise).next.is_null()
    };
    if has_prior_reaction {
        attach_promise_all_after_prior_reaction(promise, state);
        return;
    }

    let mut queued = false;
    unsafe {
        match (*promise).state {
            PromiseState::Fulfilled => {
                TASK_QUEUE.with(|q| {
                    q.borrow_mut().enqueue_promise_job(Task::PromiseAll(
                        state,
                        (*promise).value,
                        true,
                        context_for_promise(promise),
                    ));
                });
                queued = true;
            }
            PromiseState::Rejected => {
                TASK_QUEUE.with(|q| {
                    q.borrow_mut().enqueue_promise_job(Task::PromiseAll(
                        state,
                        (*promise).reason,
                        false,
                        context_for_promise(promise),
                    ));
                });
                queued = true;
            }
            PromiseState::Pending => {
                if super::all_slot::try_attach(promise, state) {
                    super::operation_owner::observe(promise);
                } else {
                    park_all_state(promise, state);
                }
                set_promise_callback_context(promise);
            }
        }
    }
    if queued {
        crate::event_pump::js_notify_promise_progress();
    }
}

pub(crate) unsafe fn park_all_state(promise: *mut Promise, state: PromiseAllState) {
    owned_state::push_record(
        promise,
        owned_state::ALL_STATES,
        &[
            owned_state::pointer_word(state.result_promise),
            owned_state::pointer_word(state.results_arr),
            owned_state::pointer_word(state.state_arr),
            state.index as f64,
        ],
    );
}

/// Create a rejected promise with the given reason
#[unsafe(no_mangle)]
pub extern "C" fn js_promise_rejected(reason: f64) -> *mut Promise {
    // Creating the promise runs `promiseHooks` init hooks, which can collect.
    let scope = crate::gc::RuntimeHandleScope::new();
    let reason = scope.root_nanbox_f64(reason);
    let promise = js_promise_new();
    js_promise_reject(promise, reason.get_nanbox_f64());
    promise
}

fn string_header_to_string(ptr: *const crate::string::StringHeader) -> String {
    if ptr.is_null() || (ptr as usize) < 0x10000 {
        return String::new();
    }
    unsafe {
        let len = (*ptr).byte_len as usize;
        if len > 1 << 30 {
            return String::new();
        }
        let bytes_ptr = (ptr as *const u8).add(std::mem::size_of::<crate::string::StringHeader>());
        let bytes = std::slice::from_raw_parts(bytes_ptr, len);
        String::from_utf8_lossy(bytes).into_owned()
    }
}

fn promise_try_type_error_value(callback: f64) -> f64 {
    let type_name = string_header_to_string(crate::builtins::js_value_typeof(callback));
    let rendered = string_header_to_string(crate::value::js_jsvalue_to_string(callback));
    let message = match (type_name.as_str(), rendered.as_str()) {
        ("", "") => "value is not a function".to_string(),
        (_, "") => format!("{type_name} is not a function"),
        ("undefined", _) => "undefined is not a function".to_string(),
        _ => format!("{type_name} {rendered} is not a function"),
    };
    let message_ptr = crate::string::js_string_from_bytes(message.as_ptr(), message.len() as u32);
    let error = crate::error::js_typeerror_new(message_ptr);
    let bits = crate::value::JSValue::pointer(error as *const u8).bits();
    f64::from_bits(bits)
}

fn promise_try_closure_ptr(callback: f64) -> Option<*const crate::closure::ClosureHeader> {
    let ptr = crate::value::js_nanbox_get_pointer(callback) as usize;
    if crate::value::addr_class::is_handle_band(ptr) {
        return None;
    }
    crate::closure::is_closure_ptr(ptr).then_some(ptr as *const crate::closure::ClosureHeader)
}

fn promise_try_call(
    callback: f64,
    this: crate::closure::JsThis,
    args_ptr: *const f64,
    args_len: usize,
) -> Result<f64, f64> {
    let Some(closure) = promise_try_closure_ptr(callback) else {
        return Err(promise_try_type_error_value(callback));
    };

    crate::exception::catch_js_throw(|| unsafe {
        crate::closure::js_closure_call_array(closure as i64, this, args_ptr, args_len as i64)
    })
}

/// `Promise.try(fn, ...args)`: call `fn` with forwarded args and normalize the
/// result or synchronous throw into a Promise.
#[unsafe(no_mangle)]
pub extern "C" fn js_promise_try(
    callback: f64,
    args: *const crate::array::ArrayHeader,
) -> *mut Promise {
    promise_try_this(callback, crate::closure::plain_call_receiver(), args)
}

/// `js_promise_try` calling `callback` with `this` as its receiver
/// (`Array.fromAsync`'s `thisArg` for the map function).
pub(crate) fn promise_try_this(
    callback: f64,
    this: crate::closure::JsThis,
    args: *const crate::array::ArrayHeader,
) -> *mut Promise {
    let (args_ptr, args_len) = if args.is_null() {
        (std::ptr::null(), 0)
    } else {
        let len = unsafe { (*args).length as usize };
        let data = unsafe {
            crate::array::array_elements_ptr(args as *const crate::array::ArrayHeader) as *const f64
        };
        (data, len)
    };

    match promise_try_call(callback, this, args_ptr, args_len) {
        Ok(value) => js_promise_resolved(value),
        Err(reason) => js_promise_rejected(reason),
    }
}

/// Check if a value is a promise (by checking if it's a valid pointer)
/// This is a simplified check - in reality we'd need type tags
#[unsafe(no_mangle)]
pub extern "C" fn js_is_promise(ptr: *mut Promise) -> i32 {
    if ptr.is_null() {
        return 0;
    }
    // Basic sanity check - could be more sophisticated
    1
}

/// Safe `await`-side check: given a NaN-boxed JSValue, return 1 if it
/// points at a real Promise allocation and 0 otherwise. Used by the
/// LLVM backend's `Expr::Await` lowering so that `await <non-promise>`
/// doesn't dereference a garbage pointer as if it were a `Promise`.
///
/// Inspects the NaN-box tag and, when the value is a pointer, walks
/// back to the `GcHeader` to read the `obj_type`. Any non-POINTER_TAG
/// bits (primitives, strings, bigints, null, undefined) return 0.
#[unsafe(no_mangle)]
pub extern "C" fn js_value_is_promise(value: f64) -> i32 {
    const POINTER_TAG: u64 = 0x7FFD_0000_0000_0000;
    const TAG_MASK: u64 = 0xFFFF_0000_0000_0000;
    // #854: POINTER_MASK part of the NaN-boxing tag contract — referenced
    // by sibling helpers and kept here so the constants stay co-located.
    #[allow(dead_code)]
    const POINTER_MASK: u64 = 0x0000_FFFF_FFFF_FFFF;

    let bits = value.to_bits();
    let tag = bits & TAG_MASK;
    if tag != POINTER_TAG {
        return 0;
    }
    let ptr_usize = (bits & crate::value::POINTER_MASK) as usize;
    // Pointer-tagged native handles (Fetch/Headers/Timers/etc.) also carry
    // small payloads. They are not GC allocations and must not be probed as
    // Promise headers before the handle dispatch tables see them.
    if crate::value::addr_class::is_handle_band(ptr_usize) {
        return 0;
    }
    // Off-GC-heap header-less allocations (small typed arrays / buffers) are
    // never Promises and must not be header-probed (#5226).
    if crate::typedarray_hook_slots::is_offheap_sidetable_alloc(ptr_usize) {
        return 0;
    }
    unsafe {
        let gc_header =
            (ptr_usize as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
        let ot = (*gc_header).obj_type;
        if ot == crate::gc::GC_TYPE_PROMISE {
            1
        } else {
            0
        }
    }
}

/// Issue #2822: compute the Node-compatible prefix for the
/// "<x> is not iterable (cannot read property Symbol(Symbol.iterator))"
/// TypeError message for a non-iterable combinator argument.
///
/// Node's `%TypeError%` text varies by `typeof`:
///   number 1 / number -3.5 / boolean true → "<type> <value>"
///   object null                            → "object null"
///   undefined / object / symbol / function / bigint → "<type>"
fn not_iterable_prefix(value: f64) -> String {
    use crate::value::JSValue;
    let jsval = JSValue::from_bits(value.to_bits());
    if jsval.is_undefined() {
        return "undefined".to_string();
    }
    if jsval.is_null() {
        return "object null".to_string();
    }
    if jsval.is_number() {
        let s = crate::value::js_jsvalue_to_string(value);
        let num_str = crate::string::string_as_str(s);
        return format!("number {}", num_str);
    }
    if jsval.is_bool() {
        let b = value.to_bits() == crate::value::TAG_TRUE;
        return format!("boolean {}", b);
    }
    if jsval.is_bigint() {
        return "bigint".to_string();
    }
    if jsval.is_any_string() {
        // Strings ARE iterable; this branch should never be reached for
        // strings, but keep it defensive.
        return "string".to_string();
    }
    if jsval.is_pointer() {
        let raw = (value.to_bits() & 0x0000_FFFF_FFFF_FFFF) as usize;
        if crate::symbol::is_registered_symbol(raw) {
            return "symbol".to_string();
        }
        if crate::closure::is_closure_ptr(raw) {
            return "function".to_string();
        }
        return "object".to_string();
    }
    "object".to_string()
}

pub(super) fn combinator_catch_js<F: FnOnce() -> f64>(f: F) -> Result<f64, f64> {
    crate::exception::catch_js_throw(f)
}

/// Build the `TypeError: <prefix> is not iterable (cannot read property
/// Symbol(Symbol.iterator))` value — Node's exact message for a non-iterable
/// Promise-combinator argument (issue #2822).
pub(super) fn not_iterable_error_value(value: f64) -> f64 {
    let msg = format!(
        "{} is not iterable (cannot read property Symbol(Symbol.iterator))",
        not_iterable_prefix(value)
    );
    let msg_str = crate::string::js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
    let err_ptr = crate::error::js_typeerror_new(msg_str);
    let err_value = crate::value::JSValue::pointer(err_ptr as *const u8).bits();
    f64::from_bits(err_value)
}

/// Issue #2822: decide whether a boxed pointer value is iterable, and if so
/// return its elements as a flat array. Returns `Ok(arr)` for iterables
/// (arrays, Set, Map, strings, generators / objects with `[Symbol.iterator]`,
/// iterator objects with a `.next` field) and `Err(())` for everything else.
///
/// Reuses `js_array_clone`'s established iterable-collection path (the same
/// engine that backs spread / `Array.from`), but gates it behind an explicit
/// iterability probe so non-iterable primitives and plain objects reject with
/// a `TypeError` instead of silently coercing to `[]`.
pub(crate) fn combinator_iterable_to_array(
    value: f64,
) -> Result<*mut crate::array::ArrayHeader, f64> {
    match combinator_items(value, false)? {
        CombinatorItems::Listed(arr) => Ok(arr),
        CombinatorItems::Stepped => unreachable!("a drain lists every iterable"),
    }
}

/// The values a Promise combinator iterates.
pub(super) enum CombinatorItems {
    /// Listed up front: stepping the iterable runs no program code, so
    /// listing first is indistinguishable from stepping per value.
    Listed(*mut crate::array::ArrayHeader),
    /// A program `[Symbol.iterator]`: the combinator steps it one value at a
    /// time, running each value's steps before the next `next()` (#16410).
    Stepped,
}

/// [`combinator_iterable_to_array`], except that with `step_protocol` an
/// iterable whose iteration runs program code is answered
/// [`CombinatorItems::Stepped`] instead of drained.
pub(super) fn combinator_items(value: f64, step_protocol: bool) -> Result<CombinatorItems, f64> {
    use crate::value::JSValue;

    // Arrays and strings are always iterable. `GetIterator` performs
    // `Get(obj, @@iterator)` first (#5849), so an array with an own
    // `[Symbol.iterator]`, a throwing accessor included, is stepped through
    // `spread_values`; a throw longjmps to
    // `combinator_items_caught`'s setjmp. An array with no own
    // override pays one side-table probe and takes the raw clone.
    if crate::array::js_array_is_array(value).to_bits() == crate::value::TAG_TRUE {
        // `well_known_symbol` and `spread_values` allocate (and the latter can
        // run user code), so the array is re-read from a root rather than
        // carried across them in a register (#7497).
        let scope = crate::gc::RuntimeHandleScope::new();
        let value_h = scope.root_nanbox_f64(value);
        let iter_sym = crate::symbol::well_known_symbol("iterator");
        if !iter_sym.is_null() {
            let sym_f64 =
                f64::from_bits(crate::value::JSValue::pointer(iter_sym as *const u8).bits());
            // An own `[Symbol.iterator]` replaces the indexed walk: step it
            // through the iterator protocol, which performs the one `Get`
            // (and throws for a non-callable or throwing override). The
            // existence probe runs no getter.
            if unsafe { crate::symbol::has_own_symbol_property(value_h.get_nanbox_f64(), sym_f64) }
            {
                if step_protocol {
                    return Ok(CombinatorItems::Stepped);
                }
                return Ok(CombinatorItems::Listed(crate::array::spread_values(
                    value_h.get_nanbox_f64(),
                )));
            }
        }
        return Ok(CombinatorItems::Listed(crate::array::js_array_clone(
            crate::value::js_nanbox_get_pointer(value_h.get_nanbox_f64())
                as *const crate::array::ArrayHeader,
        )));
    }
    let jsval = JSValue::from_bits(value.to_bits());
    if jsval.is_any_string() {
        return Ok(CombinatorItems::Listed(crate::array::js_array_clone(
            crate::value::js_nanbox_get_pointer(value) as *const crate::array::ArrayHeader,
        )));
    }
    if !jsval.is_pointer() {
        return Err(not_iterable_error_value(value));
    }

    let raw = (value.to_bits() & 0x0000_FFFF_FFFF_FFFF) as usize;
    if crate::value::addr_class::is_handle_band(raw) {
        return Err(not_iterable_error_value(value));
    }

    // Side-table iterables.
    if crate::set::is_registered_set(raw) || crate::map::is_registered_map(raw) {
        return Ok(CombinatorItems::Listed(crate::array::js_array_clone(
            raw as *const crate::array::ArrayHeader,
        )));
    }
    if crate::buffer::is_registered_buffer(raw) {
        return Ok(CombinatorItems::Listed(crate::array::js_array_clone(
            raw as *const crate::array::ArrayHeader,
        )));
    }

    // Symbols / closures are not iterable.
    if crate::symbol::is_registered_symbol(raw) || crate::closure::is_closure_ptr(raw) {
        return Err(not_iterable_error_value(value));
    }

    // GC_TYPE_OBJECT: iterable only if it exposes `[Symbol.iterator]` or a
    // `.next` closure field (a bare iterator object).
    let obj_type = unsafe {
        if raw < crate::gc::GC_HEADER_SIZE + 0x1000 {
            return Err(not_iterable_error_value(value));
        }
        let hdr = (raw as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
        (*hdr).obj_type
    };
    if crate::gc_type_is_object!(obj_type) {
        // #7497 (CodeRabbit): `raw` was computed above and then carried across a
        // user `[Symbol.iterator]` getter and a `"next"` key allocation before
        // being dereferenced. Root the receiver and re-derive its address after
        // each of those.
        let scope = crate::gc::RuntimeHandleScope::new();
        let value_h = scope.root_nanbox_f64(value);
        let has_iterator = {
            let iter_sym = crate::symbol::well_known_symbol("iterator");
            if iter_sym.is_null() {
                false
            } else {
                let sym_f64 =
                    f64::from_bits(crate::value::JSValue::pointer(iter_sym as *const u8).bits());
                let iter_fn = unsafe {
                    crate::symbol::js_object_get_symbol_property(value_h.get_nanbox_f64(), sym_f64)
                };
                iter_fn.to_bits() != crate::value::TAG_UNDEFINED
            }
        };
        if has_iterator && step_protocol {
            return Ok(CombinatorItems::Stepped);
        }
        let has_next_field = {
            let next_key = crate::string::js_string_from_bytes(b"next".as_ptr(), 4);
            let next_val = crate::object::js_object_get_field_by_name(
                crate::value::js_nanbox_get_pointer(value_h.get_nanbox_f64())
                    as *const crate::object::ObjectHeader,
                next_key,
            );
            let next_ptr = crate::value::js_nanbox_get_pointer(f64::from_bits(next_val.bits()));
            !next_val.is_undefined() && crate::closure::is_closure_ptr(next_ptr as usize)
        };
        if has_iterator || has_next_field {
            return Ok(CombinatorItems::Listed(crate::array::js_array_clone(
                crate::value::js_nanbox_get_pointer(value_h.get_nanbox_f64())
                    as *const crate::array::ArrayHeader,
            )));
        }
    }

    Err(not_iterable_error_value(value))
}

/// [`combinator_items`], with a throw from the iterable's own code (an
/// `[Symbol.iterator]` getter, a drained iterator) returned as `Err`.
pub(super) fn combinator_items_caught(
    value: f64,
    step_protocol: bool,
) -> Result<CombinatorItems, f64> {
    crate::exception::catch_js_throw(|| combinator_items(value, step_protocol))
        .and_then(|items| items)
}

/// Unwrap a spec-combinator result (NaN-boxed native Promise pointer, since the
/// codegen direct-call path always uses the intrinsic `Promise` as `this`) back
/// to a `*mut Promise` for the codegen ABI.
#[inline]
fn spec_result_to_promise(result: f64) -> *mut Promise {
    crate::value::js_nanbox_get_pointer(result) as *mut Promise
}

/// Iterable-accepting entry for `Promise.all` (issue #2822 / #4521). Codegen's
/// direct-call path (`Promise.all([...])`) lands here with `this` = intrinsic
/// `Promise`; supply that constructor explicitly and delegate to the
/// spec-compliant combinator.
#[unsafe(no_mangle)]
pub extern "C" fn js_promise_all_iterable(value: f64) -> *mut Promise {
    let c = super::spec_combinators::default_promise_ctor();
    spec_result_to_promise(super::spec_combinators::js_promise_all_spec(c, value))
}

/// Iterable-accepting entry for `Promise.race` (issue #2822 / #4521).
#[unsafe(no_mangle)]
pub extern "C" fn js_promise_race_iterable(value: f64) -> *mut Promise {
    let c = super::spec_combinators::default_promise_ctor();
    spec_result_to_promise(super::spec_combinators::js_promise_race_spec(c, value))
}

/// Iterable-accepting entry for `Promise.allSettled` (issue #2822 / #4521).
#[unsafe(no_mangle)]
pub extern "C" fn js_promise_all_settled_iterable(value: f64) -> *mut Promise {
    let c = super::spec_combinators::default_promise_ctor();
    spec_result_to_promise(super::spec_combinators::js_promise_all_settled_spec(
        c, value,
    ))
}

/// Iterable-accepting entry for `Promise.any` (issue #2822 / #4521).
#[unsafe(no_mangle)]
pub extern "C" fn js_promise_any_iterable(value: f64) -> *mut Promise {
    let c = super::spec_combinators::default_promise_ctor();
    spec_result_to_promise(super::spec_combinators::js_promise_any_spec(c, value))
}

/// #2822/#3320: keepalive anchors so the whole-program LLVM (auto-optimize)
/// build does not dead-strip these codegen-only `#[unsafe(no_mangle)]` entry points.
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_PROMISE_ALL_ITERABLE: extern "C" fn(f64) -> *mut Promise = js_promise_all_iterable;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_PROMISE_RACE_ITERABLE: extern "C" fn(f64) -> *mut Promise = js_promise_race_iterable;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_PROMISE_ALL_SETTLED_ITERABLE: extern "C" fn(f64) -> *mut Promise =
    js_promise_all_settled_iterable;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_PROMISE_ANY_ITERABLE: extern "C" fn(f64) -> *mut Promise = js_promise_any_iterable;

/// One scheduled resolution: the promise and its value. The instrumented
/// cohort's entry also names the init that queued it (SNAPK4 census).
#[cfg(not(perry_gc_instruments))]
pub(in crate::promise) type ScheduledResolve = (*mut Promise, f64);
#[cfg(perry_gc_instruments)]
pub(in crate::promise) type ScheduledResolve = (*mut Promise, f64, u32);

// Queue for scheduled promise resolutions
crate::perry_thread_local! {
    pub(in crate::promise) static SCHEDULED_RESOLVES: RefCell<Vec<ScheduledResolve>> = const { RefCell::new(Vec::new()) };
}

/// Schedule a promise to be resolved with a value when microtasks run
/// This simulates an async operation completing
#[unsafe(no_mangle)]
pub extern "C" fn js_promise_schedule_resolve(promise: *mut Promise, value: f64) {
    SCHEDULED_RESOLVES.with(|q| {
        #[cfg(not(perry_gc_instruments))]
        q.borrow_mut().push((promise, value));
        #[cfg(perry_gc_instruments)]
        q.borrow_mut()
            .push((promise, value, crate::snap_census::job_owner()));
    });
}

/// Process scheduled resolutions (called by js_promise_run_microtasks)
pub(super) fn process_scheduled_resolves() -> i32 {
    let mut count = 0;
    loop {
        let item = SCHEDULED_RESOLVES.with(|q| q.borrow_mut().pop());
        match item {
            Some((promise, value, ..)) => {
                js_promise_resolve(promise, value);
                count += 1;
            }
            None => break,
        }
    }
    count
}

/// Create a new Promise with an executor callback.
/// The executor receives (resolve, reject) as arguments.
/// resolve and reject are closures that call js_promise_resolve/js_promise_reject.
///
/// Arguments:
/// - executor: A closure that takes 2 arguments (resolve_fn, reject_fn)
#[unsafe(no_mangle)]
pub extern "C" fn js_promise_new_with_executor(
    executor: *const crate::closure::ClosureHeader,
) -> *mut Promise {
    // #9587: the executor is ARBITRARY USER JS and it runs while this function
    // still owns the promise it is about to return. Claude Code's dialog helper
    // is the shape that exposed it:
    //
    //     new Promise((res) => { let z = (y) => void res(y); root.render(ui(z)) })
    //
    // — a whole ink/React render (megabytes of allocation) inside the executor.
    // The evacuating young collection that lands there MOVES the Promise. The
    // resolving closures survive it correctly (their capture slots are GC
    // slots, so the collector rewrites them), but pre-fix `promise`,
    // `resolve_closure` and `reject_closure` lived in bare Rust locals across
    // `js_closure_call2`, so this function handed the caller the
    // PRE-COLLECTION address. From-space is reset and reused at the end of the
    // same cycle, so the returned pointer names recycled memory, and `await`ing
    // it goes one of two ways — both observed on cc 2.1.112:
    //
    //   * the recycled header decodes as `Fulfilled`, so the `await` never
    //     suspends and resumes immediately with a garbage value (cc's setup
    //     screen advanced past the onboarding dialog nobody had answered); or
    //   * it still decodes as `Pending`, so the async step parks its
    //     continuation on the dead copy. `resolve()` then settles the LIVE
    //     promise — which has no reaction — and nothing ever resumes: a silent,
    //     permanent hang with no throw and no rejection (cc's trust dialog
    //     wedged 100% of the time on a fresh HOME).
    //
    // Root all three for the duration of the call and take every address back
    // out of a handle afterwards.
    // `executor` arrives as a bare pointer and is first USED after two
    // allocating steps (`js_promise_new`, `make_resolving_functions`), so it
    // needs the same treatment — `js_promise_subclass_init` already roots its
    // own executor for exactly this reason. Classify it BEFORE the first
    // allocation and root it only when it really is a closure: a non-callable
    // executor (`new Promise(42)`) is not a heap pointer at all, and handing
    // that to the root set would have the collector trace an address that was
    // never an object.
    let executor_is_closure = crate::closure::is_closure_ptr(executor as usize);
    let scope = crate::gc::RuntimeHandleScope::new();
    let executor_h = if executor_is_closure {
        Some(scope.root_nanbox_f64(crate::value::js_nanbox_pointer(executor as i64)))
    } else {
        None
    };
    let promise_h = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(js_promise_new() as i64));
    // A non-callable executor keeps its exact word: its call throws the
    // TypeError of step 2 without the word being treated as a heap pointer.
    let executor = executor_h
        .as_ref()
        .map_or_else(|| f64::from_bits(executor as u64), |h| h.get_nanbox_f64());
    execute_promise_executor(
        promise_h.get_nanbox_f64(),
        executor,
        executor_is_closure,
        false,
    )
}

/// The Promise constructor's steps 8-11 on a promise that already exists:
/// the resolving pair with its shared [[AlreadyResolved]] record, the executor
/// call, and the rejection of an abrupt completion. A native host realm runs
/// them after it has installed the promise's creation-realm prototype; its
/// executor is any callable (`general_callable`), called through the host.
pub(crate) fn execute_promise_executor(
    promise: f64,
    executor: f64,
    executor_is_closure: bool,
    general_callable: bool,
) -> *mut Promise {
    let run = super::api_hooks::EXECUTE_EXECUTOR.installed();
    run(promise, executor, executor_is_closure, general_callable)
}

pub(super) fn execute_installed_executor(
    promise: f64,
    executor: f64,
    executor_is_closure: bool,
    general_callable: bool,
) -> *mut Promise {
    let scope = crate::gc::RuntimeHandleScope::new();
    let ptr_of = |h: &crate::gc::RuntimeHandle<'_>| -> i64 {
        crate::value::js_nanbox_get_pointer(h.get_nanbox_f64())
    };
    let promise_h = scope.root_nanbox_f64(promise);
    let executor_h = executor_is_closure.then(|| scope.root_nanbox_f64(executor));
    let rooted_executor = || -> *const crate::closure::ClosureHeader {
        match &executor_h {
            Some(h) => ptr_of(h) as *const crate::closure::ClosureHeader,
            None => executor.to_bits() as usize as *const crate::closure::ClosureHeader,
        }
    };
    let invoke_executor = |resolve: f64, reject: f64| -> f64 {
        #[cfg(feature = "native-host-objects")]
        if general_callable {
            let args = [resolve, reject];
            return unsafe {
                crate::promise::host_calls::call_value_this(
                    crate::value::js_nanbox_pointer(rooted_executor() as i64),
                    crate::closure::plain_call_receiver(),
                    args.as_ptr(),
                    2,
                )
            };
        }
        let _ = general_callable;
        crate::promise::host_calls::call2(
            rooted_executor(),
            crate::closure::plain_call_receiver(),
            resolve,
            reject,
        )
    };

    // Create the resolve/reject pair sharing a [[AlreadyResolved]] guard, so
    // calling one disables the other (27.2.1.3 CreateResolvingFunctions). The
    // resolve fn also assimilates thenables/promises and rejects self-resolution.
    let (resolve_closure, reject_closure) =
        make_resolving_functions(ptr_of(&promise_h) as *mut Promise);
    let resolve_h = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(resolve_closure as i64));
    let reject_h = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(reject_closure as i64));

    // Call the executor with (resolve_closure, reject_closure) as proper
    // NaN-boxed POINTER_TAG closure values — so user code that *reflects* on
    // them (`resolve.length` === 1, `resolve.name` === "", `new resolve()`
    // throws, `Object.getOwnPropertyNames(resolve)`) sees a real function
    // object, not a bare number. The call path already accepts POINTER_TAG
    // closures (this mirrors `NewPromiseCapability`'s fast path, which has
    // always boxed them). test262 `resolve-function-*` / `reject-function-*`.
    // 27.2.3.1: a non-callable executor throws a TypeError SYNCHRONOUSLY at
    // step 2 (before/instead of being run) — that throw must propagate out of
    // `new Promise(...)`, not be converted into a rejection. Only a genuinely
    // callable executor's abrupt completion (step 10) is caught and rejected.
    if executor_is_closure {
        // Callable executor: catch a throw from its body and reject the promise
        // with the thrown value via the resolving `reject` function (so the
        // shared [[AlreadyResolved]] guard makes a throw AFTER a resolve/reject a
        // no-op). test262 reject-via-abrupt / exception-after-resolve-in-executor.
        if let Err(reason) = combinator_catch_js(|| {
            invoke_executor(resolve_h.get_nanbox_f64(), reject_h.get_nanbox_f64())
        }) {
            crate::promise::host_calls::call1(
                ptr_of(&reject_h) as *mut crate::closure::ClosureHeader,
                crate::closure::plain_call_receiver(),
                reason,
            );
        }
    } else {
        // Non-callable: preserve the prior synchronous TypeError (uncaught).
        crate::promise::host_calls::call2(
            rooted_executor(),
            crate::closure::plain_call_receiver(),
            resolve_h.get_nanbox_f64(),
            reject_h.get_nanbox_f64(),
        );
    }

    ptr_of(&promise_h) as *mut Promise
}

/// A resolving function's shared `[[AlreadyResolved]]` record. Per ECMA-262
/// 27.2.1.3 CreateResolvingFunctions, the resolve and reject functions handed to
/// a Promise executor share ONE boolean: once either fires, the other is a
/// no-op — *even while the promise itself is still pending* (e.g. `resolve` was
/// called with an unsettled thenable, so the promise stays pending while the
/// thenable job runs, but a later `reject(x)` must be ignored). The `state !=
/// Pending` guard inside `js_promise_resolve`/`js_promise_reject` is NOT enough
/// to model this; we need the explicit flag.
///
/// Stored as a 1-element array (slot 0: 0.0 = not resolved, 1.0 = resolved) so
/// the resolve and reject closures can both capture the same heap cell. A NULL
/// capture means "no shared guard" (legacy single-shot callers that rely solely
/// on the promise-state check).
fn alloc_already_resolved_guard() -> *mut crate::array::ArrayHeader {
    use crate::array::{js_array_alloc, js_array_set_f64};
    let guard = js_array_alloc(1);
    unsafe {
        (*guard).length = 1;
    }
    js_array_set_f64(guard, 0, 0.0);
    guard
}

/// Take the shared `[[AlreadyResolved]]` flag: returns true if this resolving
/// function may proceed (and marks it resolved), false if already consumed. A
/// NULL guard always proceeds.
#[inline]
fn take_already_resolved(guard: *mut crate::array::ArrayHeader) -> bool {
    use crate::array::{js_array_get_f64, js_array_set_f64};
    if guard.is_null() {
        return true;
    }
    if js_array_get_f64(guard, 0) != 0.0 {
        return false;
    }
    js_array_set_f64(guard, 0, 1.0);
    true
}

/// Wire a resolve/reject closure pair to a promise with a shared
/// `[[AlreadyResolved]]` guard. Returns `(resolve_closure, reject_closure)`.
pub(super) fn make_resolving_functions(
    promise: *mut Promise,
) -> (
    *mut crate::closure::ClosureHeader,
    *mut crate::closure::ClosureHeader,
) {
    super::api_hooks::RESOLVING_FUNCTIONS.installed()(promise)
}

pub(super) fn make_installed_resolving_functions(
    promise: *mut Promise,
) -> (
    *mut crate::closure::ClosureHeader,
    *mut crate::closure::ClosureHeader,
) {
    use crate::closure::js_closure_alloc;
    // #7497: four allocations follow, and `promise` / `guard` are STORED into
    // capture slots after them. Pre-fix all three lived in bare Rust locals, so
    // a copying minor here wrote pre-collection addresses into the two closures
    // — the from-space-publishing shape, not merely a stale read.
    let scope = crate::gc::RuntimeHandleScope::new();
    let promise_h = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(promise as i64));
    let guard_h = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(
        alloc_already_resolved_guard() as i64,
    ));
    let resolve_h = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(js_closure_alloc(
        &PROMISE_RESOLVE_FN_INFO,
        2,
    ) as i64));
    let reject_h = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(js_closure_alloc(
        &PROMISE_REJECT_FN_INFO,
        2,
    ) as i64));
    let ptr_of = |h: &crate::gc::RuntimeHandle<'_>| -> i64 {
        crate::value::js_nanbox_get_pointer(h.get_nanbox_f64())
    };
    for handle in [&resolve_h, &reject_h] {
        let f = ptr_of(handle) as *mut crate::closure::ClosureHeader;
        crate::closure::closure_set_capture_ref(f, 0, ptr_of(&promise_h));
        crate::closure::closure_set_capture_ref(f, 1, ptr_of(&guard_h));
    }
    // Spec 27.2.1.3: the resolving functions are anonymous built-in functions
    // with own `length` = 1, `name` = "" (both non-writable, non-enumerable,
    // configurable), and NO `[[Construct]]` (`new resolve()` throws). test262
    // `resolve-function-*` / `reject-function-*` assert all four.
    //
    // #10521: all four come from the bodies' static infos
    // (`PROMISE_RESOLVE_FN_INFO` / `PROMISE_REJECT_FN_INFO`), so nothing is
    // installed per closure. Each pair used to get a `name` string, a closure
    // dynamic-prop entry, a descriptor-table entry (whose install bumped the
    // global property-plan epoch, invalidating the `then`-probe verdict and
    // every inherited-read cache), a `length` entry and a non-constructable
    // entry, and the collector pruned all of it when the pair died: ~33k of
    // the ~47k instructions an awaited `new Promise(executor)` cost.
    (
        ptr_of(&resolve_h) as *mut crate::closure::ClosureHeader,
        ptr_of(&reject_h) as *mut crate::closure::ClosureHeader,
    )
}

/// `promise_resolve_fn`'s info: an anonymous built-in resolving function (ECMA-262
/// 27.2.1.3) — declared 1, so a zero-argument call pads to `undefined`, and
/// no `[[Construct]]`.
pub(super) static PROMISE_RESOLVE_FN_INFO: crate::closure::JsFunctionInfo =
    crate::closure::JsFunctionInfo::of(
        promise_resolve_fn as crate::codegen_abi::JsBody1<crate::closure::ClosureHeader>,
    )
    .with_declared(1)
    .with_flags(crate::closure::FN_NON_CONSTRUCTOR);

/// Internal resolve function for Promise executor callbacks.
/// Called when user calls resolve(value) inside the executor.
///
/// Implements ECMA-262 27.2.1.3.2 Promise Resolve Functions:
///   * honour the shared `[[AlreadyResolved]]` flag (capture slot 1);
///   * if `resolution` is the promise itself, reject with a TypeError;
///   * if `resolution` is a thenable/promise, assimilate it (enqueue a job)
///     rather than fulfilling with the thenable as a plain value.
pub(super) extern "C" fn promise_resolve_fn(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    let undef = f64::from_bits(crate::value::TAG_UNDEFINED);
    let promise_ptr = crate::closure::closure_capture_ref(closure, 0) as *mut Promise;
    let guard = crate::closure::closure_capture_ref(closure, 1) as *mut crate::array::ArrayHeader;
    if !take_already_resolved(guard) {
        return undef;
    }

    // Self-resolution: `resolve(thePromise)` rejects with a TypeError (27.2.1.3.2
    // step 6). Detect by comparing the resolution value's pointer to the promise.
    if !promise_ptr.is_null() {
        let bits = value.to_bits();
        if (bits & crate::value::TAG_MASK) == crate::value::POINTER_TAG {
            let ptr = (bits & crate::value::POINTER_MASK) as usize;
            if ptr == promise_ptr as usize {
                let msg = b"Chaining cycle detected for promise #<Promise>";
                let s = crate::string::js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
                let err_ptr = crate::error::js_typeerror_new(s);
                let err =
                    f64::from_bits(crate::value::JSValue::pointer(err_ptr as *const u8).bits());
                js_promise_reject(promise_ptr, err);
                return undef;
            }
        }
    }

    promise_resolve_assimilating(promise_ptr, value);
    undef // resolve returns undefined
}

/// `promise_reject_fn`'s info: an anonymous built-in resolving function (ECMA-262
/// 27.2.1.3) — declared 1, so a zero-argument call pads to `undefined`, and
/// no `[[Construct]]`.
pub(super) static PROMISE_REJECT_FN_INFO: crate::closure::JsFunctionInfo =
    crate::closure::JsFunctionInfo::of(
        promise_reject_fn as crate::codegen_abi::JsBody1<crate::closure::ClosureHeader>,
    )
    .with_declared(1)
    .with_flags(crate::closure::FN_NON_CONSTRUCTOR);

/// Internal reject function for Promise executor callbacks.
/// Called when user calls reject(reason) inside the executor.
pub(super) extern "C" fn promise_reject_fn(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    reason: f64,
) -> f64 {
    let undef = f64::from_bits(crate::value::TAG_UNDEFINED);
    let promise_ptr = crate::closure::closure_capture_ref(closure, 0) as *mut Promise;
    let guard = crate::closure::closure_capture_ref(closure, 1) as *mut crate::array::ArrayHeader;
    if !take_already_resolved(guard) {
        return undef;
    }
    js_promise_reject(promise_ptr, reason);
    undef // reject returns undefined
}

#[inline]
pub(super) fn callable_closure_value(value: f64) -> Option<*const crate::closure::ClosureHeader> {
    let bits = value.to_bits();
    let tag = bits & crate::value::TAG_MASK;
    let raw = if tag == crate::value::POINTER_TAG || tag == crate::value::STRING_TAG {
        (bits & crate::value::POINTER_MASK) as usize
    } else {
        bits as usize
    };
    if raw >= 0x10000
        && raw % std::mem::align_of::<u32>() == 0
        && crate::closure::is_closure_ptr(raw)
    {
        Some(raw as *const crate::closure::ClosureHeader)
    } else {
        None
    }
}

/// A GC pointer rooted in `scope` as a NaN-boxed handle.
fn rooted_ptr<'s, T>(
    scope: &'s crate::gc::RuntimeHandleScope,
    ptr: *const T,
) -> crate::gc::RuntimeHandle<'s> {
    scope.root_nanbox_f64(crate::value::js_nanbox_pointer(ptr as i64))
}

/// The pointer a [`rooted_ptr`] handle holds now. Valid until the next call
/// that can collect.
fn ptr_of<T>(handle: &crate::gc::RuntimeHandle<'_>) -> *mut T {
    crate::value::js_nanbox_get_pointer(handle.get_nanbox_f64()) as *mut T
}

/// A new array of `count` `undefined` slots.
fn undefined_slots(count: u32) -> *mut crate::array::ArrayHeader {
    let arr = crate::array::js_array_alloc(count);
    unsafe {
        (*arr).length = count;
    }
    for i in 0..count {
        crate::array::js_array_set_f64(arr, i, f64::from_bits(crate::value::TAG_UNDEFINED));
    }
    arr
}

/// `PromiseResolve` for one combinator input. Reading a thenable's `then`
/// can run a getter, and creating or settling the promise runs `promiseHooks`
/// (`init`, `settled`); any of them can collect, so the value, the `then`
/// action and the new promise are held in handles.
fn promise_resolve_for_combinator(value: f64) -> Result<*mut Promise, f64> {
    let value = adapt_foreign_promise_value(value);
    if js_value_is_promise(value) != 0 {
        let promise = crate::value::js_nanbox_get_pointer(value) as *mut Promise;
        if !promise.is_null() {
            return Ok(promise);
        }
    }

    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    match get_then_action(value.get_nanbox_f64()) {
        Ok(Some(then_action)) => {
            let then_action = scope.root_nanbox_f64(then_action);
            let promise = rooted_ptr(&scope, js_promise_new());
            enqueue_thenable_job(
                ptr_of(&promise),
                value.get_nanbox_f64(),
                then_action.get_nanbox_f64(),
            );
            return Ok(ptr_of(&promise));
        }
        Ok(None) => {}
        Err(reason) => {
            let reason = scope.root_nanbox_f64(reason);
            let promise = rooted_ptr(&scope, js_promise_new());
            js_promise_reject(ptr_of(&promise), reason.get_nanbox_f64());
            return Ok(ptr_of(&promise));
        }
    }

    let promise = rooted_ptr(&scope, js_promise_new());
    js_promise_resolve(ptr_of(&promise), value.get_nanbox_f64());
    Ok(ptr_of(&promise))
}

/// Promise.all - takes an array of promises and returns a promise that resolves
/// with an array of all resolved values, or rejects if any promise rejects.
///
/// Arguments:
/// - promises_arr: pointer to an ArrayHeader containing promise pointers (as NaN-boxed f64)
///
/// Returns: a new Promise that resolves with an array of results
#[unsafe(no_mangle)]
pub extern "C" fn js_promise_all(promises_arr: *const crate::array::ArrayHeader) -> *mut Promise {
    use crate::array::{js_array_get_f64, js_array_length, js_array_set_f64};

    // Each input's `then` lookup and every promise created or settled here can
    // run user code (getters, `promiseHooks`), so the inputs, the result
    // promise and both state arrays are held in handles.
    let scope = crate::gc::RuntimeHandleScope::new();
    let inputs = rooted_ptr(&scope, promises_arr);
    let result_promise = rooted_ptr(&scope, js_promise_new());
    let count = if promises_arr.is_null() {
        0
    } else {
        js_array_length(ptr_of(&inputs))
    };

    if count == 0 {
        let empty = crate::value::js_nanbox_pointer(undefined_slots(0) as i64);
        promise_resolve_assimilating(ptr_of(&result_promise), empty);
        return ptr_of(&result_promise);
    }

    let results_arr = rooted_ptr(&scope, undefined_slots(count));
    let state_arr = rooted_ptr(&scope, undefined_slots(super::all_slot::STATE_LEN));
    js_array_set_f64(ptr_of(&state_arr), 0, count as f64);
    js_array_set_f64(ptr_of(&state_arr), 1, 0.0);
    js_array_set_f64(
        ptr_of(&state_arr),
        super::all_slot::STATE_VALUES,
        results_arr.get_nanbox_f64(),
    );

    for i in 0..count {
        let input = js_array_get_f64(ptr_of(&inputs), i);
        let promise_ptr = match promise_resolve_for_combinator(input) {
            Ok(promise) => promise,
            Err(reason) => {
                promise_all_reject_direct(ptr_of(&result_promise), ptr_of(&state_arr), reason);
                break;
            }
        };
        let state = PromiseAllState {
            result_promise: ptr_of(&result_promise),
            results_arr: ptr_of(&results_arr),
            state_arr: ptr_of(&state_arr),
            index: i,
        };
        attach_promise_all_state(promise_ptr, state);
    }

    let remaining = js_array_get_f64(ptr_of(&state_arr), 0);
    if remaining == 0.0 {
        let arr_f64 = results_arr.get_nanbox_f64();
        promise_resolve_assimilating(ptr_of(&result_promise), arr_f64);
    }

    ptr_of(&result_promise)
}

/// Attach a Promise.all element after reactions already registered on the
/// input promise. The closures enter the same overflow list as later `.then`
/// calls, preserving registration order without penalizing the empty-slot fast
/// path above.
fn attach_promise_all_after_prior_reaction(promise: *mut Promise, state: PromiseAllState) {
    use crate::closure::{js_closure_alloc, js_closure_set_capture_f64};

    // Both closure allocations may collect. Root every pointer that is stored
    // afterwards, including the first closure across allocation of the second.
    let scope = crate::gc::RuntimeHandleScope::new();
    let promise_h = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(promise as i64));
    let result_h =
        scope.root_nanbox_f64(crate::value::js_nanbox_pointer(state.result_promise as i64));
    let results_h =
        scope.root_nanbox_f64(crate::value::js_nanbox_pointer(state.results_arr as i64));
    let state_h = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(state.state_arr as i64));
    let fulfill_h = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(js_closure_alloc(
        crate::fn_info!(promise_all_ordered_fulfill_handler, 1),
        4,
    ) as i64));
    let reject_h = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(js_closure_alloc(
        crate::fn_info!(promise_all_ordered_reject_handler, 1),
        2,
    ) as i64));

    let ptr_of =
        |h: &crate::gc::RuntimeHandle<'_>| crate::value::js_nanbox_get_pointer(h.get_nanbox_f64());
    let fulfill = ptr_of(&fulfill_h) as *mut crate::closure::ClosureHeader;
    crate::closure::closure_set_capture_ref(fulfill, 0, ptr_of(&result_h));
    crate::closure::closure_set_capture_ref(fulfill, 1, ptr_of(&results_h));
    crate::closure::closure_set_capture_ref(fulfill, 2, ptr_of(&state_h));
    js_closure_set_capture_f64(fulfill, 3, state.index as f64);

    let reject = ptr_of(&reject_h) as *mut crate::closure::ClosureHeader;
    crate::closure::closure_set_capture_ref(reject, 0, ptr_of(&result_h));
    crate::closure::closure_set_capture_ref(reject, 1, ptr_of(&state_h));

    js_promise_attach_handlers(ptr_of(&promise_h) as *mut Promise, fulfill, reject);
}

pub(super) extern "C" fn promise_all_ordered_fulfill_handler(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    use crate::closure::js_closure_get_capture_f64;
    promise_all_fulfill_direct(
        PromiseAllState {
            result_promise: crate::closure::closure_capture_ref(closure, 0) as *mut Promise,
            results_arr: crate::closure::closure_capture_ref(closure, 1)
                as *mut crate::array::ArrayHeader,
            state_arr: crate::closure::closure_capture_ref(closure, 2)
                as *mut crate::array::ArrayHeader,
            index: js_closure_get_capture_f64(closure, 3) as u32,
        },
        value,
    );
    0.0
}

pub(super) extern "C" fn promise_all_ordered_reject_handler(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    reason: f64,
) -> f64 {
    promise_all_reject_direct(
        crate::closure::closure_capture_ref(closure, 0) as *mut Promise,
        crate::closure::closure_capture_ref(closure, 1) as *mut crate::array::ArrayHeader,
        reason,
    );
    0.0
}

#[inline]
fn promise_all_fulfill_direct(state: PromiseAllState, value: f64) {
    use crate::array::{js_array_get_f64, js_array_set_f64};

    if state.result_promise.is_null() || state.results_arr.is_null() || state.state_arr.is_null() {
        return;
    }

    let rejected = js_array_get_f64(state.state_arr, 1);
    if rejected != 0.0 {
        return;
    }

    js_array_set_f64(state.results_arr, state.index, value);
    let remaining = js_array_get_f64(state.state_arr, 0) - 1.0;
    js_array_set_f64(state.state_arr, 0, remaining);

    if remaining == 0.0 {
        let arr_f64 = crate::value::js_nanbox_pointer(state.results_arr as i64);
        promise_resolve_assimilating(state.result_promise, arr_f64);
    }
}

#[inline]
fn promise_all_reject_direct(
    result_promise: *mut Promise,
    state_arr: *mut crate::array::ArrayHeader,
    reason: f64,
) {
    use crate::array::{js_array_get_f64, js_array_set_f64};

    if result_promise.is_null() || state_arr.is_null() {
        return;
    }

    let rejected = js_array_get_f64(state_arr, 1);
    if rejected != 0.0 {
        return;
    }

    js_array_set_f64(state_arr, 1, 1.0);
    js_promise_reject(result_promise, reason);
}

/// Promise.race - takes an array of promises and returns a promise that resolves
/// or rejects with the first promise that settles.
#[unsafe(no_mangle)]
pub extern "C" fn js_promise_race(promises_arr: *const crate::array::ArrayHeader) -> *mut Promise {
    use crate::array::{js_array_get_f64, js_array_length};
    use crate::closure::js_closure_alloc;

    // See `js_promise_all`: everything held across an input's resolution is
    // in a handle.
    let scope = crate::gc::RuntimeHandleScope::new();
    let inputs = rooted_ptr(&scope, promises_arr);
    let result_promise = rooted_ptr(&scope, js_promise_new());

    if promises_arr.is_null() {
        // Promise.race([]) — never settles (per spec), but return pending promise
        return ptr_of(&result_promise);
    }

    let count = js_array_length(ptr_of(&inputs));
    if count == 0 {
        return ptr_of(&result_promise);
    }

    // Both handlers capture only `result_promise` and don't depend on
    // the input index — so allocate once and share across all N inputs.
    // Saves (N-1) × 2 closure allocs per Promise.race call.
    let shared_resolve = js_closure_alloc(crate::fn_info!(promise_race_resolve_handler, 1), 1);
    crate::closure::closure_set_capture_ref(
        shared_resolve,
        0,
        ptr_of::<Promise>(&result_promise) as i64,
    );
    let shared_resolve = rooted_ptr(&scope, shared_resolve);
    let shared_reject = js_closure_alloc(crate::fn_info!(promise_race_reject_handler, 1), 1);
    crate::closure::closure_set_capture_ref(
        shared_reject,
        0,
        ptr_of::<Promise>(&result_promise) as i64,
    );
    let shared_reject = rooted_ptr(&scope, shared_reject);

    // Normalize each input with PromiseResolve semantics before attaching handlers.
    // This keeps plain values asynchronous and gives thenables a chance to settle
    // through the same guarded job path used by Promise.all/allSettled.
    for i in 0..count {
        let input = js_array_get_f64(ptr_of(&inputs), i);
        let promise_ptr = match promise_resolve_for_combinator(input) {
            Ok(promise) => promise,
            Err(reason) => js_promise_rejected(reason),
        };
        js_promise_attach_handlers(promise_ptr, ptr_of(&shared_resolve), ptr_of(&shared_reject));
    }

    ptr_of(&result_promise)
}

/// Handler for Promise.race fulfill — resolves the race promise with the first value
extern "C" fn promise_race_resolve_handler(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    let result_promise = crate::closure::closure_capture_ref(closure, 0) as *mut Promise;
    if result_promise.is_null() {
        return 0.0;
    }
    // Only settle if still pending (first one wins)
    if matches!(unsafe { (*result_promise).state }, PromiseState::Pending) {
        js_promise_resolve(result_promise, value);
    }
    0.0
}

/// Handler for Promise.race reject — rejects the race promise with the first reason
extern "C" fn promise_race_reject_handler(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    reason: f64,
) -> f64 {
    let result_promise = crate::closure::closure_capture_ref(closure, 0) as *mut Promise;
    if result_promise.is_null() {
        return 0.0;
    }
    if matches!(unsafe { (*result_promise).state }, PromiseState::Pending) {
        js_promise_reject(result_promise, reason);
    }
    0.0
}

/// Await any promise value.
/// In native-only mode (no V8), all promises are native POINTER_TAG promises.
/// The codegen-emitted busy-wait loop handles polling the promise state,
/// so we just return the value as-is.
/// In V8 mode (perry-jsruntime), this function is overridden by the V8-aware
/// version that can also handle JS_HANDLE_TAG promises.
#[unsafe(no_mangle)]
pub extern "C" fn js_await_any_promise(value: f64) -> f64 {
    value
}

/// ECMAScript thenable assimilation for `await`. Issue #586.
///
/// `await x` semantics: if `x` is an object with a callable `then` method,
/// the runtime should call `x.then(resolve, reject)` and resume with whatever
/// the underlying then implementation passes to `resolve`. Real Promises take
/// the fast path; thenables (e.g. drizzle-orm's `QueryPromise`) need this.
///
/// Behavior:
/// - Already a Promise → pass through unchanged (caller's await loop polls it).
/// - Object whose class chain contains a `then(onFulfilled, onRejected)` method
///   → allocate a fresh Promise, build resolve/reject closures bound to it,
///     invoke `value.then(resolve, reject)`, and return the new Promise (which
///     the await loop then polls). When the user's `then` calls `resolve(v)`,
///     our handler resolves the wrapper promise; the await loop sees Fulfilled
///     and returns `v`.
/// - Anything else (primitives, plain objects without a `then` method, Map /
///   Set / Buffer / handle values) → pass through unchanged so the await
///   resolves with the value itself per spec.
///
/// `then` is looked up only in the class vtable, not as an instance field.
/// Object literals with a `then: () => ...` arrow stored as a property are
/// uncommon in practice and would require a parallel `js_object_get_field_by_name`
/// probe — out of scope for this fix.
#[unsafe(no_mangle)]
pub extern "C" fn js_assimilate_thenable(value: f64) -> f64 {
    use crate::value::JSValue;

    bump(&MT_THENABLE_PROBE_COUNT);
    // Real Promise — caller's await loop already handles it, unless a
    // `class X extends Promise` declares its own `then`: PromiseResolve only
    // keeps a promise whose constructor is %Promise%, and otherwise the
    // thenable job calls that `then`.
    if js_value_is_promise(value) != 0 {
        let addr = (value.to_bits() & 0x0000_FFFF_FFFF_FFFF) as usize;
        let key = crate::string::js_string_from_bytes(b"then".as_ptr(), 4);
        let user_then = !key.is_null()
            && crate::object::prototype_chain::resolve_inherited_field(addr, key).is_some_and(
                |then| crate::array::value_is_own_user_method(f64::from_bits(then.bits()), "then"),
            );
        return if user_then {
            assimilate_via_then_property(value)
        } else {
            value
        };
    }

    let bits = value.to_bits();
    let jsval = JSValue::from_bits(bits);

    if !jsval.is_pointer() {
        return value;
    }

    let raw_ptr = (bits & 0x0000_FFFF_FFFF_FFFF) as usize;
    if crate::value::addr_class::is_handle_band(raw_ptr) {
        return value;
    }

    // Side-table-tracked heap types don't have ClassVTable entries; skip.
    // Off-GC-heap header-less allocations (small typed arrays / buffers) come
    // first: they have no GcHeader, so they must be excluded before any probe
    // that back-reads `raw_ptr - GC_HEADER_SIZE` — including the
    // `is_date_cell_addr` call in this very chain (#5226).
    if crate::typedarray_hook_slots::is_offheap_sidetable_alloc(raw_ptr)
        || crate::set::is_registered_set(raw_ptr)
        || crate::map::is_registered_map(raw_ptr)
        || crate::symbol::is_registered_symbol(raw_ptr)
        || crate::regex::regexp_data_of(crate::value::js_nanbox_pointer(
            (raw_ptr as *const u8) as i64,
        ))
        .is_some()
        || crate::date::is_date_cell_addr(raw_ptr)
    {
        return value;
    }

    let obj_ptr = jsval.as_pointer::<crate::object::ObjectHeader>();
    if obj_ptr.is_null() {
        return value;
    }

    // Verify GC type before reading class_id; reading garbage past random
    // pointers would either return a fake match or segfault.
    let class_id = unsafe {
        let gc_header =
            (obj_ptr as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
        let gc_type = (*gc_header).obj_type;
        if crate::gc_type_is_not_object!(gc_type) {
            return value;
        }
        (*obj_ptr).class_id
    };
    if class_id == 0 || !unsafe { crate::object::shapes::receiver_has_class_identity(obj_ptr) } {
        // Ordinary/native receivers without a class holder use the actual
        // `then` property. A plain literal (`{ then(resolve, reject) {…} }` / `{ get then()
        // {…} }`) has no class vtable, so the method-chain probe below can't see
        // its `then`. Per ECMA-262 PromiseResolveThenableJob the thenable check
        // is `Get(value, "then")` + IsCallable — independent of how `then` is
        // stored. Route object literals through the property-based fallback so
        // `await { then(r){ r(v) } }` and delegated async-iterator results (whose
        // `next()` returns object-literal promises — test262 yield-star-async-*)
        // assimilate instead of resolving with the thenable object itself.
        return assimilate_via_then_property(value);
    }

    // Probe the vtable chain for `then` (a class *method*). If that fails, fall
    // back to reading `then` as an own/inherited DATA property — object-literal
    // thenables (`{ then(resolve, reject) { … } }`, the common test262 and real-
    // world shape) carry `then` as a plain property, not a class method, so the
    // vtable probe alone never assimilates them. Per ECMA-262 PromiseResolve /
    // PromiseResolveThenableJob: `thenAction = Get(value, "then")`; if callable,
    // run `Call(thenAction, value, «resolve, reject»)`. Otherwise resolve plain
    // (return the value unchanged).
    let (then_func_ptr, then_param_count, _then_has_synthetic_arguments, _then_has_rest) =
        match crate::object::class_method_slot_target(class_id, "then") {
            Some(p) => p,
            None => return assimilate_via_then_property(value),
        };

    // Allocate the wrapper promise plus resolve/reject closures pointing at it.
    //
    // #9539: the vtable `then` below is user code, and with the moving nursery
    // (default-on) a loop safepoint inside it evacuates the young generation.
    // The wrapper survives — the closures' capture words are rewritten — but a
    // bare `*mut Promise` local is not a GC root, so reading it after the call
    // returns a retired from-space address. Hold every value the call outlives
    // in transient handles and re-read them through those handles.
    let scope = crate::gc::RuntimeHandleScope::new();
    let this_handle = scope.root_raw_const_ptr(obj_ptr);
    let promise_handle = scope.root_raw_mut_ptr(js_promise_new());

    let resolve_handle = scope.root_raw_mut_ptr(crate::closure::js_closure_alloc(
        &PROMISE_RESOLVE_FN_INFO,
        1,
    ));
    resolve_handle.with_mut_ptr(|resolve| {
        promise_handle.with_mut_ptr::<Promise, _>(|promise| {
            crate::closure::closure_set_capture_ref(resolve, 0, promise as i64);
        })
    });
    let reject_handle =
        scope.root_raw_mut_ptr(crate::closure::js_closure_alloc(&PROMISE_REJECT_FN_INFO, 1));
    reject_handle.with_mut_ptr(|reject| {
        promise_handle.with_mut_ptr::<Promise, _>(|promise| {
            crate::closure::closure_set_capture_ref(reject, 0, promise as i64);
        })
    });

    // Function-valued arguments obey the JSValue ABI, including when user
    // code saves them in an array or holds them across a moving collection.
    let resolve_f64 = resolve_handle
        .with_mut_ptr::<u8, _>(|resolve| crate::value::js_nanbox_pointer(resolve as i64));
    let reject_f64 = reject_handle
        .with_mut_ptr::<u8, _>(|reject| crate::value::js_nanbox_pointer(reject as i64));

    // Invoke `value.then(resolve, reject)` via the vtable. Mirrors
    // `call_vtable_method` in object.rs: NaN-box `this` with POINTER_TAG so
    // the method body sees a real instance pointer.
    let this_f64 = this_handle.with_mut_ptr::<crate::object::ObjectHeader, _>(|this| {
        f64::from_bits(JSValue::pointer(this as *mut u8).bits())
    });
    unsafe {
        match then_param_count {
            0 => {
                crate::closure::body_call::js_method_body_call!(
                    then_func_ptr as *const u8,
                    this_f64
                );
            }
            1 => {
                crate::closure::body_call::js_method_body_call!(
                    then_func_ptr as *const u8,
                    this_f64,
                    resolve_f64
                );
            }
            _ => {
                // 2+ params: pass resolve/reject; any extra slots arrive as NaN.
                crate::closure::body_call::js_method_body_call!(
                    then_func_ptr as *const u8,
                    this_f64,
                    resolve_f64,
                    reject_f64
                );
            }
        }
    }

    // Re-read the wrapper through its handle — see the #9539 note above.
    promise_handle
        .with_mut_ptr::<Promise, _>(|promise| crate::value::js_nanbox_pointer(promise as i64))
}

/// Assimilate an object-literal thenable whose `then` is an own/inherited DATA
/// property (not a class method). Reads `Get(value, "then")`; if it is callable,

/// Build a `{ status: "fulfilled", value: v }` object for Promise.allSettled.
fn build_settled_fulfilled(value: f64) -> f64 {
    crate::object::runtime_layouts::runtime_record!(obj, RECORD_F470_0);
    obj.set(1, crate::JSValue::from_bits(value.to_bits()));
    let status = crate::string::js_string_from_bytes(b"fulfilled".as_ptr(), 9);
    obj.set(
        0,
        crate::JSValue::from_bits(crate::value::js_nanbox_string(status as i64).to_bits()),
    );
    crate::value::js_nanbox_pointer(obj.finish() as i64)
}

/// Build a `{ status: "rejected", reason: r }` object for Promise.allSettled.
fn build_settled_rejected(reason: f64) -> f64 {
    crate::object::runtime_layouts::runtime_record!(obj, RECORD_F471_0);
    obj.set(1, crate::JSValue::from_bits(reason.to_bits()));
    let status = crate::string::js_string_from_bytes(b"rejected".as_ptr(), 8);
    obj.set(
        0,
        crate::JSValue::from_bits(crate::value::js_nanbox_string(status as i64).to_bits()),
    );
    crate::value::js_nanbox_pointer(obj.finish() as i64)
}

/// Promise.allSettled — never rejects; resolves with an array of result objects
/// where each entry is `{ status: "fulfilled", value }` or `{ status: "rejected", reason }`.
#[unsafe(no_mangle)]
pub extern "C" fn js_promise_all_settled(
    promises_arr: *const crate::array::ArrayHeader,
) -> *mut Promise {
    use crate::array::{js_array_get_f64, js_array_length, js_array_set_f64};
    use crate::closure::js_closure_set_capture_f64;

    // See `js_promise_all`: everything held across an input's resolution or a
    // handler allocation is in a handle.
    let scope = crate::gc::RuntimeHandleScope::new();
    let inputs = rooted_ptr(&scope, promises_arr);
    let result_promise = rooted_ptr(&scope, js_promise_new());
    let count = if promises_arr.is_null() {
        0
    } else {
        js_array_length(ptr_of(&inputs))
    };

    if count == 0 {
        let empty = crate::value::js_nanbox_pointer(undefined_slots(0) as i64);
        promise_resolve_assimilating(ptr_of(&result_promise), empty);
        return ptr_of(&result_promise);
    }

    let results_arr = rooted_ptr(&scope, undefined_slots(count));
    // state: [remaining_count]
    let state_arr = rooted_ptr(&scope, undefined_slots(1));
    js_array_set_f64(ptr_of(&state_arr), 0, count as f64);

    for i in 0..count {
        let input = js_array_get_f64(ptr_of(&inputs), i);
        let promise_ptr = match promise_resolve_for_combinator(input) {
            Ok(promise) => promise,
            Err(reason) => {
                js_promise_reject(ptr_of(&result_promise), reason);
                break;
            }
        };
        let promise = rooted_ptr(&scope, promise_ptr);

        // Fulfill: store {status:"fulfilled", value:v}; reject: store
        // {status:"rejected", reason:r}. Both capture the result promise, the
        // results and state arrays and the index.
        let handler = |info| {
            let closure = rooted_ptr(&scope, crate::closure::js_closure_alloc(info, 4));
            let c = ptr_of::<crate::closure::ClosureHeader>(&closure);
            let captures = [&result_promise, &results_arr, &state_arr];
            for (slot, capture) in captures.into_iter().enumerate() {
                crate::closure::closure_set_capture_ref(
                    c,
                    slot as u32,
                    ptr_of::<u8>(capture) as i64,
                );
            }
            js_closure_set_capture_f64(c, 3, i as f64);
            closure
        };
        let fulfill_closure = handler(crate::fn_info!(promise_all_settled_fulfill_handler, 1));
        let reject_closure = handler(crate::fn_info!(promise_all_settled_reject_handler, 1));

        js_promise_attach_handlers(
            ptr_of(&promise),
            ptr_of(&fulfill_closure),
            ptr_of(&reject_closure),
        );
    }

    // If all were already non-promises
    let remaining = js_array_get_f64(ptr_of(&state_arr), 0);
    if remaining == 0.0 {
        let arr_f64 = results_arr.get_nanbox_f64();
        promise_resolve_assimilating(ptr_of(&result_promise), arr_f64);
    }

    ptr_of(&result_promise)
}

extern "C" fn promise_all_settled_fulfill_handler(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    use crate::array::{js_array_get_f64, js_array_set_f64, ArrayHeader};
    use crate::closure::js_closure_get_capture_f64;

    // Build the entry first: it allocates, and the captures are read after.
    let scope = crate::gc::RuntimeHandleScope::new();
    let closure_h = rooted_ptr(&scope, closure);
    let wrapped = build_settled_fulfilled(value);
    let closure = ptr_of::<crate::closure::ClosureHeader>(&closure_h) as *const _;
    let result_promise = crate::closure::closure_capture_ref(closure, 0) as *mut Promise;
    let results_arr = crate::closure::closure_capture_ref(closure, 1) as *mut ArrayHeader;
    let state_arr = crate::closure::closure_capture_ref(closure, 2) as *mut ArrayHeader;
    if result_promise.is_null() || results_arr.is_null() || state_arr.is_null() {
        return 0.0;
    }
    let index = js_closure_get_capture_f64(closure, 3) as u32;

    js_array_set_f64(results_arr, index, wrapped);

    let remaining = js_array_get_f64(state_arr, 0) - 1.0;
    js_array_set_f64(state_arr, 0, remaining);

    if remaining == 0.0 {
        let arr_f64 = crate::value::js_nanbox_pointer(results_arr as i64);
        promise_resolve_assimilating(result_promise, arr_f64);
    }
    0.0
}

extern "C" fn promise_all_settled_reject_handler(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    reason: f64,
) -> f64 {
    use crate::array::{js_array_get_f64, js_array_set_f64, ArrayHeader};
    use crate::closure::js_closure_get_capture_f64;

    // Build the entry first: it allocates, and the captures are read after.
    let scope = crate::gc::RuntimeHandleScope::new();
    let closure_h = rooted_ptr(&scope, closure);
    let wrapped = build_settled_rejected(reason);
    let closure = ptr_of::<crate::closure::ClosureHeader>(&closure_h) as *const _;
    let result_promise = crate::closure::closure_capture_ref(closure, 0) as *mut Promise;
    let results_arr = crate::closure::closure_capture_ref(closure, 1) as *mut ArrayHeader;
    let state_arr = crate::closure::closure_capture_ref(closure, 2) as *mut ArrayHeader;
    if result_promise.is_null() || results_arr.is_null() || state_arr.is_null() {
        return 0.0;
    }
    let index = js_closure_get_capture_f64(closure, 3) as u32;

    js_array_set_f64(results_arr, index, wrapped);

    let remaining = js_array_get_f64(state_arr, 0) - 1.0;
    js_array_set_f64(state_arr, 0, remaining);

    if remaining == 0.0 {
        let arr_f64 = crate::value::js_nanbox_pointer(results_arr as i64);
        promise_resolve_assimilating(result_promise, arr_f64);
    }
    0.0
}

/// Promise.any — settles with the first FULFILLED promise. If all reject, rejects
/// with an `AggregateError` whose `errors` array carries the collected reasons
/// (constructed via `js_aggregate_error_new` in the all-rejected path below).
#[unsafe(no_mangle)]
pub extern "C" fn js_promise_any(promises_arr: *const crate::array::ArrayHeader) -> *mut Promise {
    use crate::array::{js_array_get_f64, js_array_length, js_array_set_f64};
    use crate::closure::{js_closure_alloc, js_closure_set_capture_f64};

    // See `js_promise_all`: everything held across an input's resolution or a
    // handler allocation is in a handle.
    let scope = crate::gc::RuntimeHandleScope::new();
    let inputs = rooted_ptr(&scope, promises_arr);
    let result_promise = rooted_ptr(&scope, js_promise_new());
    let count = if promises_arr.is_null() {
        0
    } else {
        js_array_length(ptr_of(&inputs))
    };

    if count == 0 {
        // Empty input — Promise.any rejects immediately with empty errors array
        let errors = crate::value::js_nanbox_pointer(undefined_slots(0) as i64);
        js_promise_reject(ptr_of(&result_promise), errors);
        return ptr_of(&result_promise);
    }

    let errors_arr = rooted_ptr(&scope, undefined_slots(count));
    // state: [remaining_rejections, settled_flag]
    let state_arr = rooted_ptr(&scope, undefined_slots(2));
    js_array_set_f64(ptr_of(&state_arr), 0, count as f64);
    js_array_set_f64(ptr_of(&state_arr), 1, 0.0);

    // Fulfill closure captures only `[result_promise, state_arr]` — no
    // per-index payload, so we share one across all N inputs (mirrors
    // the Promise.all reject-closure sharing in commit 7c89fcc6).
    // Reject still needs per-index since it must write its error into
    // the correct slot of `errors_arr` for the eventual AggregateError.
    let shared_fulfill = js_closure_alloc(crate::fn_info!(promise_any_fulfill_handler, 1), 2);
    crate::closure::closure_set_capture_ref(
        shared_fulfill,
        0,
        ptr_of::<u8>(&result_promise) as i64,
    );
    crate::closure::closure_set_capture_ref(shared_fulfill, 1, ptr_of::<u8>(&state_arr) as i64);
    let shared_fulfill = rooted_ptr(&scope, shared_fulfill);

    for i in 0..count {
        let input = js_array_get_f64(ptr_of(&inputs), i);
        let promise_ptr = match promise_resolve_for_combinator(input) {
            Ok(promise) => promise,
            Err(reason) => js_promise_rejected(reason),
        };
        let promise = rooted_ptr(&scope, promise_ptr);

        let reject_closure = js_closure_alloc(crate::fn_info!(promise_any_reject_handler, 1), 4);
        crate::closure::closure_set_capture_ref(
            reject_closure,
            0,
            ptr_of::<u8>(&result_promise) as i64,
        );
        crate::closure::closure_set_capture_ref(
            reject_closure,
            1,
            ptr_of::<u8>(&errors_arr) as i64,
        );
        crate::closure::closure_set_capture_ref(reject_closure, 2, ptr_of::<u8>(&state_arr) as i64);
        js_closure_set_capture_f64(reject_closure, 3, i as f64);

        js_promise_attach_handlers(ptr_of(&promise), ptr_of(&shared_fulfill), reject_closure);
    }

    ptr_of(&result_promise)
}

extern "C" fn promise_any_fulfill_handler(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    use crate::array::{js_array_get_f64, js_array_set_f64, ArrayHeader};

    let result_promise = crate::closure::closure_capture_ref(closure, 0) as *mut Promise;
    let state_arr = crate::closure::closure_capture_ref(closure, 1) as *mut ArrayHeader;
    if result_promise.is_null() || state_arr.is_null() {
        return 0.0;
    }

    let already_settled = js_array_get_f64(state_arr, 1);
    if already_settled != 0.0 {
        return 0.0;
    }
    js_array_set_f64(state_arr, 1, 1.0);

    js_promise_resolve(result_promise, value);
    0.0
}

extern "C" fn promise_any_reject_handler(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    reason: f64,
) -> f64 {
    use crate::array::{js_array_get_f64, js_array_set_f64, ArrayHeader};
    use crate::closure::js_closure_get_capture_f64;

    let result_promise = crate::closure::closure_capture_ref(closure, 0) as *mut Promise;
    let errors_arr = crate::closure::closure_capture_ref(closure, 1) as *mut ArrayHeader;
    let state_arr = crate::closure::closure_capture_ref(closure, 2) as *mut ArrayHeader;
    if result_promise.is_null() || errors_arr.is_null() || state_arr.is_null() {
        return 0.0;
    }
    let index = js_closure_get_capture_f64(closure, 3) as u32;

    let already_settled = js_array_get_f64(state_arr, 1);
    if already_settled != 0.0 {
        return 0.0;
    }

    js_array_set_f64(errors_arr, index, reason);

    let remaining = js_array_get_f64(state_arr, 0) - 1.0;
    js_array_set_f64(state_arr, 0, remaining);

    if remaining == 0.0 {
        // All rejected — create an AggregateError with the collected
        // errors array and reject the result promise with it.
        js_array_set_f64(state_arr, 1, 1.0);
        // The message and the error allocate: hold the arrays and the promise.
        let scope = crate::gc::RuntimeHandleScope::new();
        let result_promise = rooted_ptr(&scope, result_promise);
        let errors_arr = rooted_ptr(&scope, errors_arr);
        let msg = crate::string::js_string_from_bytes(b"All promises were rejected".as_ptr(), 26);
        let msg = scope.root_string_ptr(msg);
        let agg_err = msg.with_const_ptr(|msg: *const crate::string::StringHeader| {
            crate::error::js_aggregateerror_new(ptr_of(&errors_arr), msg as *mut _)
        });
        let err_f64 = crate::value::js_nanbox_pointer(agg_err as i64);
        js_promise_reject(ptr_of(&result_promise), err_f64);
    }
    0.0
}

#[cfg(test)]
#[path = "combinators_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "combinators_gc_tests.rs"]
pub(super) mod gc_tests;

// Exact current runtime endpoints and their real allocation capture layouts.
#[cfg(feature = "native-host-jobs")]
pub(crate) fn native_promise_internal_shape(code: *const u8, captures: u32) -> bool {
    (code == promise_all_ordered_fulfill_handler as *const u8 && captures == 4)
        || (code == promise_all_ordered_reject_handler as *const u8 && captures == 2)
        || (code == promise_resolve_fn as *const u8 && matches!(captures, 1 | 2))
        || (code == promise_reject_fn as *const u8 && matches!(captures, 1 | 2))
        || (code == promise_race_resolve_handler as *const u8 && matches!(captures, 1))
        || (code == promise_race_reject_handler as *const u8 && matches!(captures, 1))
        || (code == promise_all_settled_fulfill_handler as *const u8 && matches!(captures, 4))
        || (code == promise_all_settled_reject_handler as *const u8 && matches!(captures, 4))
        || (code == promise_any_fulfill_handler as *const u8 && matches!(captures, 2))
        || (code == promise_any_reject_handler as *const u8 && matches!(captures, 4))
}

#[cfg(test)]
#[path = "aggregate_order_tests.rs"]
mod aggregate_order_tests;
