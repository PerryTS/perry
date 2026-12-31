//! The JS-visible `Timeout` / `Immediate` handle object (#340/#341).
//!
//! Split out of `timer.rs` to keep that file under the 2000-line size gate
//! (`scripts/check/check_file_size.sh`). The boundary is the whole of the handle's
//! object model and nothing else: its two class ids, the packed
//! `ObjectMeta.native_state` word, the per-realm prototype singletons and
//! their GC root scan, the prototype/constructor installers, the receiver
//! plumbing every prototype method shares, and the allocator `timer_object`.
//!
//! What stays in `timer.rs` is the scheduler: the queues, the tick loops, the
//! `js_set_*` / `clear*` entry points and the mock-timer surface. The seam
//! between the two is deliberately narrow -- the scheduler calls
//! `timer_object(id, kind)` to wrap an id it has just minted, and reads an id
//! back out with `timer_handle_id` / `timer_handle_parts`.

use super::*;

// ===========================================================================
// Honest tags (#340/#341): a `Timeout` / `Immediate` handed to JS is an
// ORDINARY object.
//
// The value JS receives is a `GC_TYPE_OBJECT` with a family class id, a
// real ShapeId and a per-family prototype carrying `ref` / `unref` / `hasRef` /
// `refresh` / `close`, `Symbol.dispose` and (Timeout only, matching node)
// `Symbol.toPrimitive`. The registry id rides in `ObjectMeta.native_state`, so
// the id stays the runtime's internal currency.
//
// State word: bit 0 present, bit 1 immediate, bit 2 `unref()` was the last of
// `ref()` and `unref()`, bits 8.. the timer id.
// ===========================================================================

/// Class ids in the web-builtin block. `0x2401..=0x2406` are
/// AbortController/AbortSignal/Event/CustomEvent/DOMException/EventTarget and
/// `0x2407/8` are TextEncoder/TextDecoder.
pub(crate) const TIMEOUT_CLASS_ID: u32 = crate::native_class_ids::TIMEOUT;
pub(crate) const IMMEDIATE_CLASS_ID: u32 = crate::native_class_ids::IMMEDIATE;

const TIMER_STATE_PRESENT: u64 = 1;
const TIMER_STATE_IMMEDIATE: u64 = 1 << 1;
const TIMER_STATE_UNREF: u64 = 1 << 2;
const TIMER_STATE_ID_SHIFT: u32 = 8;

crate::perry_thread_local! {
    pub(crate) static TIMEOUT_PROTOTYPE_SLOT: AtomicI64 = const { AtomicI64::new(0) };
    pub(crate) static IMMEDIATE_PROTOTYPE_SLOT: AtomicI64 = const { AtomicI64::new(0) };
}

/// The two prototype singletons, one per realm. Every timer handle's
/// `[[Prototype]]` points at one of them, so they must outlive every timer —
/// the same rooting contract as the `%IteratorPrototype%` tower, and scanned
/// from the same place (`object::scan_object_cache_roots_mut`).
pub(crate) static TIMEOUT_PROTOTYPE_PTR: crate::object::RealmAtomicI64<TIMEOUT_PROTOTYPE_SLOT> =
    crate::object::RealmAtomicI64::new(&TIMEOUT_PROTOTYPE_SLOT);
pub(crate) static IMMEDIATE_PROTOTYPE_PTR: crate::object::RealmAtomicI64<IMMEDIATE_PROTOTYPE_SLOT> =
    crate::object::RealmAtomicI64::new(&IMMEDIATE_PROTOTYPE_SLOT);

/// GC roots for the prototype singletons. Called from
/// `object::scan_object_cache_roots_mut`, beside the iterator tower.
pub(crate) fn scan_timer_prototype_roots_mut(visitor: &mut crate::gc::RuntimeRootVisitor<'_>) {
    for slot in [
        TIMEOUT_PROTOTYPE_PTR.erase(),
        IMMEDIATE_PROTOTYPE_PTR.erase(),
    ] {
        slot.with_slot(|slot| {
            visitor.visit_atomic_i64_slot(slot, Ordering::Acquire, Ordering::Release);
        });
    }
}

fn timer_state_word(id: i64, kind: CallbackTimerKind) -> u64 {
    let mut word = TIMER_STATE_PRESENT | ((id as u64) << TIMER_STATE_ID_SHIFT);
    if matches!(kind, CallbackTimerKind::Immediate) {
        word |= TIMER_STATE_IMMEDIATE;
    }
    word
}

/// `(id, is_immediate)` for a timer handle, or `None` for anything else.
/// Gated on the class id in the object header, so a foreign receiver
/// (`Timeout.prototype.ref.call({})`) is refused rather than misread.
pub(crate) fn timer_handle_parts(value: f64) -> Option<(i64, bool)> {
    let bits = value.to_bits();
    if (bits & crate::value::TAG_MASK) != crate::value::POINTER_TAG {
        return None;
    }
    let addr = (bits & crate::value::POINTER_MASK) as usize;
    let header = unsafe { crate::value::addr_class::try_read_gc_header(addr)? };
    if crate::gc_type_is_not_object!(header.obj_type) {
        return None;
    }
    let obj = addr as *mut crate::object::ObjectHeader;
    unsafe {
        let class_id = (*obj).class_id;
        if class_id != TIMEOUT_CLASS_ID && class_id != IMMEDIATE_CLASS_ID {
            return None;
        }
        let meta = crate::meta_read!(crate::meta_obj_runtime_born!(obj as *mut _));
        if meta.is_null() {
            return None;
        }
        let word = (*meta).native_state;
        if word & TIMER_STATE_PRESENT == 0 {
            return None;
        }
        Some((
            (word >> TIMER_STATE_ID_SHIFT) as i64,
            word & TIMER_STATE_IMMEDIATE != 0,
        ))
    }
}

/// The metadata record of a value [`timer_handle_parts`] accepts.
pub(super) fn timer_state_ptr(value: f64) -> Option<*mut crate::object::ObjectMeta> {
    timer_handle_parts(value)?;
    let obj = (value.to_bits() & crate::value::POINTER_MASK) as *mut crate::object::ObjectHeader;
    // `timer_handle_parts` has read this record, so it is not null.
    Some(unsafe { crate::meta_read!(crate::meta_obj_runtime_born!(obj)) })
}

/// `ref()`/`unref()` through the handle. The handle remembers it too: the
/// registry forgets the id of a timer that ended after 65,536 others.
pub(crate) fn set_handle_ref(handle: f64, id: i64, has_ref: bool) {
    if let Some(meta) = timer_state_ptr(handle) {
        unsafe {
            if has_ref {
                (*meta).native_state &= !TIMER_STATE_UNREF;
            } else {
                (*meta).native_state |= TIMER_STATE_UNREF;
            }
        }
    }
    if has_ref {
        js_timer_ref(id);
    } else {
        js_timer_unref(id);
    }
}

pub(super) fn handle_has_ref(handle: f64, id: i64) -> bool {
    let unref = timer_state_ptr(handle)
        .is_some_and(|meta| unsafe { (*meta).native_state & TIMER_STATE_UNREF != 0 });
    !unref && js_timer_has_ref(id) != 0
}

/// Give a `Timeout` that starts again its new id. The ref state stays.
pub(super) fn set_timeout_id(handle: f64, id: i64) {
    if let Some(meta) = timer_state_ptr(handle) {
        unsafe {
            let unref = (*meta).native_state & TIMER_STATE_UNREF;
            (*meta).native_state = timer_state_word(id, CallbackTimerKind::Timeout) | unref;
        }
    }
}

/// The timer id behind a JS value, for `clearTimeout` and friends.
pub(super) fn timer_handle_id(value: f64) -> Option<i64> {
    timer_handle_parts(value).map(|(id, _)| id)
}

fn throw_timer_type_error(message: &[u8]) -> ! {
    let msg = crate::string::js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::type_error(msg))
}

/// The receiver of a prototype method and, when it is one of ours, its id.
///
/// Measured against node 26.8.1 rather than assumed, because these methods are
/// NOT WebIDL and node does not brand-check them:
///
/// ```text
/// Timeout.prototype.ref.call({})      -> the receiver  (no throw)
/// Timeout.prototype.unref.call({})    -> the receiver
/// Timeout.prototype.refresh.call({})  -> the receiver
/// Timeout.prototype.close.call({})    -> the receiver
/// Timeout.prototype.hasRef.call({})   -> undefined     (not `false`)
/// t[Symbol.toPrimitive].call({})      -> undefined
/// t[Symbol.dispose].call({})          -> undefined
/// ```
///
/// So a foreign receiver is answered, not refused — the opposite of the text
/// family, whose WebIDL accessors throw. Each thunk below returns node's answer
/// for `None` and never touches timer state in that case.
fn timer_receiver(this: crate::closure::JsThis) -> (f64, Option<i64>) {
    let this = this.as_f64();
    let id = timer_handle_id(this);
    (this, id)
}

extern "C" fn timer_proto_ref_thunk(
    _c: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let (this, id) = timer_receiver(_this);
    if let Some(id) = id {
        set_handle_ref(this, id, true);
    }
    this
}

extern "C" fn timer_proto_unref_thunk(
    _c: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let (this, id) = timer_receiver(_this);
    if let Some(id) = id {
        set_handle_ref(this, id, false);
    }
    this
}

extern "C" fn timer_proto_has_ref_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    let (this, id) = timer_receiver(this);
    match id {
        Some(id) if handle_has_ref(this, id) => {
            f64::from_bits(crate::value::JSValue::bool(true).bits())
        }
        Some(_) => f64::from_bits(crate::value::JSValue::bool(false).bits()),
        // node answers `undefined`, not `false`, for a foreign receiver.
        None => f64::from_bits(crate::value::TAG_UNDEFINED),
    }
}

extern "C" fn timer_proto_refresh_thunk(
    _c: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let (this, id) = timer_receiver(_this);
    match id {
        Some(id) => kept_start::refresh(this, id),
        None => this,
    }
}

/// `t._idleStart`: in Node an own field that `insert` writes. Next.js reads it
/// after `setTimeout` and gives a group of timers one start, so that nothing
/// runs between them; without a number there it warns and leaves them apart.
/// A timer that was cleared has none here.
/// An earlier start also runs the timer earlier; Node looks at it only when the
/// first timer of the same delay is due.
extern "C" fn timer_proto_idle_start_getter_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    let (this, id) = timer_receiver(this);
    id.and_then(|id| {
        let origin = ensure_initialized();
        store::with_current(|timers| timers.idle_start(id, origin))
            .or_else(|| kept_start::idle_start(this))
    })
    .unwrap_or(f64::from_bits(crate::value::TAG_UNDEFINED))
}

extern "C" fn timer_proto_idle_start_setter_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    let (_, id) = timer_receiver(this);
    let start = crate::value::JSValue::from_bits(value.to_bits());
    if let Some(id) = id
        && start.is_number()
        && value.is_finite()
    {
        let origin = ensure_initialized();
        if store::with_current(|timers| timers.set_idle_start(id, origin, value)) {
            sync_loop_timer();
        }
    }
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

/// One accessor on the prototype costs a timer nothing; an own field would.
fn install_idle_start(proto: *mut crate::object::ObjectHeader) {
    let get = crate::closure::js_closure_alloc(
        crate::fn_info!(timer_proto_idle_start_getter_thunk, 0; with_name("get _idleStart"), with_declared(0)),
        0,
    );
    let set = crate::closure::js_closure_alloc(
        crate::fn_info!(timer_proto_idle_start_setter_thunk, 1; with_name("set _idleStart"), with_declared(1)),
        0,
    );
    if get.is_null() || set.is_null() {
        return;
    }
    for (closure, name, length) in [(get, "get _idleStart", 0), (set, "set _idleStart", 1)] {
        crate::object::native_module::set_bound_native_closure_metadata(closure, name, length);
    }
    let bits = |closure| crate::value::js_nanbox_pointer(closure as i64).to_bits();
    unsafe { crate::object::install_builtin_accessor(proto, "_idleStart", bits(get), bits(set)) };
}

/// #10522: `t.ref()` / `t.unref()` / `t.hasRef()` / `t.refresh()` answered
/// without the generic dispatch tower, when the call provably resolves to the
/// native method this family installed.
///
/// A timer handle carries a `meta` record (its state word) and a recorded
/// prototype, so the class-vtable fast path (#7769) refuses it, and every call
/// walked the whole tower instead: primitive and handle probes, a by-name
/// prototype read that allocates the key string, then a closure rebind and a
/// call through the thunk. That walk was ~6.3 k instructions of a ~13.7 k
/// `setTimeout` + `unref` + `clearTimeout` round (rate-limiter-flexible's
/// `MemoryStorage` shape), more than the timer bookkeeping itself.
///
/// The fast path resolves the property itself, with no cache to go stale:
///
/// * the receiver is a timer handle whose `[[Prototype]]` is still its
///   family's prototype, with no own string keys, not in dictionary mode, and
///   no accessor recorded for the name — so the lookup reaches the prototype;
/// * the prototype holds the name as an own DATA property (no accessor; a
///   dictionary-mode prototype is not scanned) whose value is a closure over
///   exactly this method's thunk.
///
/// Any user change on either side — `t.unref = f`, `Object.setPrototypeOf`,
/// `Timeout.prototype.unref = f`, a getter via `defineProperty`, `delete` —
/// fails one of those checks and the call takes the tower as before. The
/// answer is the thunk's own, so the two paths cannot disagree.
pub(crate) unsafe fn try_timer_method_fast_dispatch(object: f64, name: &[u8]) -> Option<f64> {
    let thunk = match name {
        b"unref" => timer_proto_unref_thunk as *const u8,
        b"ref" => timer_proto_ref_thunk as *const u8,
        b"hasRef" => timer_proto_has_ref_thunk as *const u8,
        b"refresh" => timer_proto_refresh_thunk as *const u8,
        _ => return None,
    };
    let (id, is_immediate) = timer_handle_parts(object)?;
    let obj = (object.to_bits() & crate::value::POINTER_MASK) as *const crate::object::ObjectHeader;
    let slot = if is_immediate {
        IMMEDIATE_PROTOTYPE_PTR.erase()
    } else {
        TIMEOUT_PROTOTYPE_PTR.erase()
    };
    let proto = slot.load(Ordering::Acquire) as *const crate::object::ObjectHeader;
    if proto.is_null() {
        return None;
    }
    if crate::object::shapes::object_prototype_word(obj)
        != crate::value::js_nanbox_pointer(proto as i64).to_bits()
    {
        return None;
    }
    let name_str = std::str::from_utf8_unchecked(name);
    if crate::object::overflow::has_overflow(obj)
        || crate::object::shapes::object_shape_descriptor(obj)?.logical_key_count != 0
        || crate::object::descriptor_state::may_have_descriptor_entry(obj as usize, name_str, true)
    {
        return None;
    }
    if crate::object::overflow::has_overflow(proto)
        || crate::object::descriptor_state::may_have_descriptor_entry(
            proto as usize,
            name_str,
            true,
        )
    {
        return None;
    }
    let descriptor = crate::object::shapes::object_shape_descriptor(proto)?;
    let keys = descriptor.keys as usize as *const crate::array::ArrayHeader;
    if keys.is_null() || !crate::value::addr_class::is_above_handle_band(keys as usize) {
        return None;
    }
    let (slots, slot_len) = crate::object::keys_array_dense_slots_resolved(keys);
    let key_count = (descriptor.logical_key_count as usize).min(slot_len);
    let index = (0..key_count).find(|&i| {
        let key = crate::JSValue::from_bits((*slots.add(i)).to_bits());
        crate::string::js_string_key_matches_bytes(key, name)
    })?;
    let value = crate::object::js_object_get_field(proto, index as u32);
    if !value.is_pointer() {
        return None;
    }
    let closure = value.as_pointer::<crate::closure::ClosureHeader>();
    if !crate::closure::is_closure_ptr(closure as usize)
        || crate::closure::get_valid_func_ptr(closure) != thunk
    {
        return None;
    }
    // The thunks' bodies, with the receiver already in hand.
    Some(match name {
        b"unref" => {
            set_handle_ref(object, id, false);
            object
        }
        b"ref" => {
            set_handle_ref(object, id, true);
            object
        }
        b"hasRef" => f64::from_bits(crate::value::JSValue::bool(handle_has_ref(object, id)).bits()),
        _ => kept_start::refresh(object, id),
    })
}

fn clear_every_kind(timer: f64, id: i64) {
    kept_start::take(timer);
    clearTimeout(id);
    clearInterval(id);
    clearImmediate(id);
}

extern "C" fn timer_proto_close_thunk(
    _c: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let (this, id) = timer_receiver(_this);
    if let Some(id) = id {
        clear_every_kind(this, id);
    }
    this
}

/// `t[Symbol.dispose]()` — `using t = setTimeout(...)` clears the timer (#1213).
extern "C" fn timer_proto_dispose_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    let (this, id) = timer_receiver(this);
    if let Some(id) = id {
        clear_every_kind(this, id);
    }
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

/// `+timeout` — node's `Timeout[Symbol.toPrimitive]` yields the timer id.
/// Installed on `Timeout.prototype` ONLY: node's `Immediate` has no numeric
/// conversion, so `+setImmediate(...)` must stay `NaN` (#10542).
extern "C" fn timer_proto_to_primitive_thunk(
    _c: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
    _hint: f64,
) -> f64 {
    let (_, id) = timer_receiver(this);
    match id {
        Some(id) => id as f64,
        None => f64::from_bits(crate::value::TAG_UNDEFINED),
    }
}

/// `t.constructor` names `Timeout` / `Immediate` in node, and the constructor
/// is not usable directly. This stands in for it so `t.constructor.name` is
/// answered by an ordinary prototype property instead of the fabricated
/// `{ name }` object the handle path had to synthesize per read.
extern "C" fn timer_ctor_thunk(
    _c: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    _a: f64,
) -> f64 {
    throw_timer_type_error(b"Timeout is not a constructor")
}

fn install_timer_symbol_method(
    proto: *mut crate::object::ObjectHeader,
    symbol_name: &str,
    display_name: &str,
    info: *const crate::closure::JsFunctionInfo,
    arity: u32,
) {
    let sym = crate::symbol::well_known_symbol(symbol_name);
    if sym.is_null() {
        return;
    }
    let closure = crate::closure::js_closure_alloc(info, 0);
    if closure.is_null() {
        return;
    }
    // Its family first: the naming below keeps a function that has no
    // `prototype` bag-less when its info states name and length.
    crate::object::native_module::set_builtin_closure_non_constructable(closure as usize);
    crate::object::native_module::set_bound_native_closure_name(closure, display_name);
    crate::object::native_module::set_builtin_closure_length(closure as usize, arity);
    unsafe {
        crate::symbol::js_object_set_symbol_property(
            crate::value::js_nanbox_pointer(proto as i64),
            f64::from_bits(crate::value::JSValue::pointer(sym as *const u8).bits()),
            crate::value::js_nanbox_pointer(closure as i64),
        );
    }
    crate::symbol::set_symbol_property_attrs(
        proto as usize,
        sym as usize,
        crate::object::PropertyAttrs::new(true, false, true),
    );
}

fn install_timer_constructor(proto: *mut crate::object::ObjectHeader, name: &str) {
    let closure =
        crate::closure::js_closure_alloc(crate::fn_info!(timer_ctor_thunk, 1; with_declared(0)), 0);
    if closure.is_null() {
        return;
    }
    crate::object::native_module::set_bound_native_closure_name(closure, name);
    crate::object::native_module::set_builtin_closure_length(closure as usize, 0);
    let key = crate::string::js_string_from_bytes(b"constructor".as_ptr(), 11);
    // Spec shape for a `constructor` property: writable, NOT enumerable,
    // configurable — so it stays out of `Object.keys(proto)` and `for...in`.
    crate::object::define_builtin_data_property(
        proto,
        key,
        crate::value::js_nanbox_pointer(closure as i64),
        "constructor".to_string(),
        crate::object::PropertyAttrs::new(true, false, true),
    );
}

/// Build both prototypes into their rooted slots. Idempotent; lazy, because a
/// timer-free program must not pay for them.
fn build_timer_prototypes() {
    // Raw locals stay stable across the allocating installs below, exactly as
    // the iterator tower does (#7251).
    let _no_move = crate::gc::GcSuppressScope::new();
    for (name, slot, is_immediate) in [
        ("Timeout", TIMEOUT_PROTOTYPE_PTR.erase(), false),
        ("Immediate", IMMEDIATE_PROTOTYPE_PTR.erase(), true),
    ] {
        if slot.load(Ordering::Acquire) != 0 {
            continue;
        }
        let proto = crate::object::js_object_alloc(0, 0);
        if proto.is_null() {
            return;
        }
        crate::object::install_proto_method(
            proto,
            "ref",
            crate::fn_info!(timer_proto_ref_thunk, 0; with_name("ref"), with_declared(0), with_flags(crate::closure::FN_BUILTIN)),
            0,
        );
        crate::object::install_proto_method(
            proto,
            "unref",
            crate::fn_info!(timer_proto_unref_thunk, 0; with_name("unref"), with_declared(0), with_flags(crate::closure::FN_BUILTIN)),
            0,
        );
        crate::object::install_proto_method(
            proto,
            "hasRef",
            crate::fn_info!(timer_proto_has_ref_thunk, 0; with_name("hasRef"), with_declared(0), with_flags(crate::closure::FN_BUILTIN)),
            0,
        );
        // Measured against node 26.8.1: `Timeout.prototype` owns exactly
        // `close, constructor, hasRef, ref, refresh, unref`, while
        // `Immediate.prototype` owns only `constructor, hasRef, ref, unref` —
        // an Immediate has no `refresh` and no `close`, and no
        // `Symbol.toPrimitive` either (`+setImmediate(...)` is NaN, #10542).
        // Both carry `Symbol.dispose`.
        if !is_immediate {
            crate::object::install_proto_method(
                proto,
                "refresh",
                crate::fn_info!(timer_proto_refresh_thunk, 0; with_name("refresh"), with_declared(0), with_flags(crate::closure::FN_BUILTIN)),
                0,
            );
            crate::object::install_proto_method(
                proto,
                "close",
                crate::fn_info!(timer_proto_close_thunk, 0; with_name("close"), with_declared(0), with_flags(crate::closure::FN_BUILTIN)),
                0,
            );
        }
        install_timer_constructor(proto, name);
        if !is_immediate {
            install_idle_start(proto);
        }
        install_timer_symbol_method(
            proto,
            "dispose",
            "[Symbol.dispose]",
            crate::fn_info!(timer_proto_dispose_thunk, 0; with_name("[Symbol.dispose]"), with_declared(0)),
            0,
        );
        if !is_immediate {
            install_timer_symbol_method(
                proto,
                "toPrimitive",
                "[Symbol.toPrimitive]",
                crate::fn_info!(timer_proto_to_primitive_thunk, 1; with_name("[Symbol.toPrimitive]"), with_declared(1)),
                1,
            );
        }
        // No `Symbol.toStringTag`: node brands both as `[object Object]`.
        slot.store(proto as i64, Ordering::Release);
        // Built: the TIMEOUT / IMMEDIATE layouts name this prototype.
        let serial = if is_immediate {
            crate::closure::shape::INTRINSIC_SERIAL_IMMEDIATE
        } else {
            crate::closure::shape::INTRINSIC_SERIAL_TIMEOUT
        };
        unsafe { crate::object::builtin_proto::seal_runtime_prototype(proto, serial) };
    }
}

/// `Timeout.prototype` and `Immediate.prototype`, built on first use.
#[cfg(test)]
pub(crate) fn timer_prototypes_for_tests() -> [*mut crate::object::ObjectHeader; 2] {
    [
        timer_prototype(CallbackTimerKind::Timeout),
        timer_prototype(CallbackTimerKind::Immediate),
    ]
}

fn timer_prototype(kind: CallbackTimerKind) -> *mut crate::object::ObjectHeader {
    let slot = match kind {
        CallbackTimerKind::Immediate => IMMEDIATE_PROTOTYPE_PTR.erase(),
        _ => TIMEOUT_PROTOTYPE_PTR.erase(),
    };
    let existing = slot.load(Ordering::Acquire);
    if existing != 0 {
        return existing as *mut crate::object::ObjectHeader;
    }
    build_timer_prototypes();
    slot.load(Ordering::Acquire) as *mut crate::object::ObjectHeader
}

/// Wrap a freshly scheduled timer id in the JS-visible handle object. The id
/// itself stays the runtime's internal currency (every `CallbackTimer` record,
/// every `js_timer_*` entry point and every internal `unref` still speaks ids);
/// only what crosses into JS changes.
pub(super) fn timer_object(id: i64, kind: CallbackTimerKind) -> i64 {
    let class_id = match kind {
        CallbackTimerKind::Immediate => IMMEDIATE_CLASS_ID,
        _ => TIMEOUT_CLASS_ID,
    };
    let proto = timer_prototype(kind);
    assert!(
        !proto.is_null(),
        "timer prototype must exist before layout birth"
    );
    let desc = match kind {
        CallbackTimerKind::Immediate => crate::object::runtime_layouts::IMMEDIATE::desc(),
        _ => crate::object::runtime_layouts::TIMEOUT::desc(),
    };
    let scope = crate::gc::RuntimeHandleScope::new();
    let object = unsafe { crate::object::layout_desc::perry_alloc_layout(desc) };
    // GC_STORE_AUDIT(POINTER_FREE): timer family brand, published before escape.
    unsafe {
        (*object).class_id = class_id;
    }
    let handle = scope.root_raw_mut_ptr(object);
    handle.with_mut_ptr::<crate::object::ObjectHeader, _>(|obj| unsafe {
        let meta = crate::object::object_meta_ensure(
            crate::meta_obj_runtime_born!(obj),
            crate::object::MetaReason::RuntimeHandle,
        );
        debug_assert!(!meta.is_null(), "a timer handle must carry its meta");
        if !meta.is_null() {
            (*meta).native_state = timer_state_word(id, kind);
        }
    });
    handle.with_mut_ptr::<crate::object::ObjectHeader, _>(|obj| obj as i64)
}
