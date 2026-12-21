//! `Atomics` namespace operations for integer TypedArray views. Element
//! access is a hardware atomic from [`crate::atomics_cell`].

use crate::atomics_cell::{self, Fail, Op};
use crate::closure::ClosureHeader;
use crate::typedarray_hook_slots::{
    clean_ta_ptr, elem_size_for_kind, lookup_typed_array_kind, TypedArrayHeader, KIND_BIGINT64,
    KIND_BIGUINT64, KIND_INT16, KIND_INT32, KIND_INT8, KIND_UINT16, KIND_UINT32, KIND_UINT8,
};
use crate::value::JSValue;

fn nanbox_bool(value: bool) -> f64 {
    f64::from_bits(JSValue::bool(value).bits())
}

fn string_value(bytes: &[u8]) -> f64 {
    let ptr = crate::string::js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32);
    crate::value::js_nanbox_string(ptr as i64)
}

fn object_key(bytes: &[u8]) -> *const crate::StringHeader {
    crate::string::js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32)
}

fn throw_type_error(message: &[u8]) -> ! {
    let msg = crate::string::js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::type_error(msg))
}

fn throw_range_error(message: &[u8]) -> ! {
    let msg = crate::string::js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::range_error(msg))
}

fn numeric_integer_kind(kind: u8) -> bool {
    matches!(
        kind,
        KIND_INT8 | KIND_UINT8 | KIND_INT16 | KIND_UINT16 | KIND_INT32 | KIND_UINT32
    )
}

fn bigint_integer_kind(kind: u8) -> bool {
    matches!(kind, KIND_BIGINT64 | KIND_BIGUINT64)
}

fn supported_integer_kind(kind: u8) -> bool {
    numeric_integer_kind(kind) || bigint_integer_kind(kind)
}

/// Translate an already-`ToNumber`'d Atomics timeout (milliseconds) into a
/// futex deadline. Per spec: `undefined`/`NaN` and `+Infinity` mean "block
/// forever" (`None`); a non-positive value means "poll, return immediately"
/// (`Some(ZERO)`); otherwise the millisecond duration. Absurdly large finite
/// timeouts that would overflow `Duration` are treated as infinite.
fn timeout_to_deadline(timeout_ms: f64) -> Option<std::time::Duration> {
    if timeout_ms.is_nan() || timeout_ms == f64::INFINITY {
        return None;
    }
    if timeout_ms <= 0.0 {
        return Some(std::time::Duration::ZERO);
    }
    let secs = timeout_ms / 1000.0;
    if secs > 1.0e9 {
        return None;
    }
    Some(std::time::Duration::from_secs_f64(secs))
}

/// `Atomics.notify` count argument → number of waiters to wake. `undefined`
/// means `+Infinity` (wake all). Otherwise `ToIntegerOrInfinity` clamped to
/// `[0, usize::MAX]`. `number_arg` runs the full `ToNumber` (object `valueOf`,
/// BigInt → TypeError) before truncation.
fn notify_count_arg(count: f64) -> usize {
    if JSValue::from_bits(count.to_bits()).is_undefined() {
        return usize::MAX;
    }
    let n = number_arg(count);
    if n.is_nan() {
        0
    } else if n == f64::INFINITY {
        usize::MAX
    } else if n <= 0.0 {
        0
    } else if n >= usize::MAX as f64 {
        usize::MAX
    } else {
        n.trunc() as usize
    }
}

enum AtomicView {
    TypedArray {
        ptr: *mut TypedArrayHeader,
        kind: u8,
    },
    Uint8ArrayBuffer(*mut crate::buffer::BufferHeader),
}

impl AtomicView {
    fn kind(&self) -> u8 {
        match self {
            AtomicView::TypedArray { kind, .. } => *kind,
            AtomicView::Uint8ArrayBuffer(_) => KIND_UINT8,
        }
    }

    fn is_bigint(&self) -> bool {
        bigint_integer_kind(self.kind())
    }

    fn value(&self) -> f64 {
        match self {
            AtomicView::TypedArray { ptr, .. } => crate::value::js_nanbox_pointer(*ptr as i64),
            AtomicView::Uint8ArrayBuffer(ptr) => crate::value::js_nanbox_pointer(*ptr as i64),
        }
    }

    fn has_shared_backing(&self) -> bool {
        match self {
            AtomicView::TypedArray { ptr, .. } => {
                crate::typedarray_hook_slots::typed_array_has_shared_backing(*ptr)
            }
            AtomicView::Uint8ArrayBuffer(ptr) => {
                crate::buffer::is_shared_array_buffer(*ptr as usize)
            }
        }
    }

    /// ValidateIntegerTypedArray's liveness half: a disposed native view, a
    /// detached buffer or an out-of-bounds view throws `TypeError`. Returns
    /// the current element count.
    fn checked_length(&self) -> i32 {
        revalidate_native_view(self.value());
        match crate::buffer::bytes::no_gc(|_| {
            crate::buffer::bytes::span(self.value(), false)
                .map(|span| span.len / elem_size_for_kind(self.kind()))
        }) {
            Ok(len) => len.min(i32::MAX as usize) as i32,
            Err(_) => throw_type_error(DETACHED),
        }
    }
}

const DETACHED: &[u8] =
    b"Cannot perform Atomics operation on a detached or out-of-bounds ArrayBuffer";

/// A native-arena view throws `TypeError` once its arena is disposed.
fn revalidate_native_view(view: f64) {
    let ta = clean_ta_ptr(JSValue::from_bits(view.to_bits()).as_pointer::<TypedArrayHeader>());
    if !ta.is_null() && crate::native_arena::is_native_typed_view(ta) {
        unsafe {
            crate::native_arena::validate_view_alive(
                crate::native_arena::native_view_from_typed_array(ta),
            );
        }
    }
}

fn atomics_view_arg(value: f64) -> AtomicView {
    let js = JSValue::from_bits(value.to_bits());
    if !js.is_pointer() {
        throw_type_error(b"Atomics operation requires an integer typed array");
    }
    let raw = clean_ta_ptr(js.as_pointer::<TypedArrayHeader>()) as usize;
    if raw == 0 {
        throw_type_error(b"Atomics operation requires an integer typed array");
    }
    if let Some(kind) = lookup_typed_array_kind(raw) {
        if !supported_integer_kind(kind) {
            throw_type_error(b"Atomics operation requires an integer typed array");
        }
        return AtomicView::TypedArray {
            ptr: raw as *mut TypedArrayHeader,
            kind,
        };
    }
    // A Node `Buffer` misses the typed-array lookup above but is a `Uint8Array`.
    if crate::buffer::is_uint8_view_buffer(raw) {
        return AtomicView::Uint8ArrayBuffer(raw as *mut crate::buffer::BufferHeader);
    }
    throw_type_error(b"Atomics operation requires an integer typed array");
}

fn atomics_wait_notify_view_arg(value: f64) -> AtomicView {
    let js = JSValue::from_bits(value.to_bits());
    if !js.is_pointer() {
        throw_type_error(b"Atomics wait/notify requires an Int32Array or BigInt64Array");
    }
    let raw = clean_ta_ptr(js.as_pointer::<TypedArrayHeader>()) as usize;
    if raw == 0 {
        throw_type_error(b"Atomics wait/notify requires an Int32Array or BigInt64Array");
    }
    match lookup_typed_array_kind(raw) {
        Some(kind @ (KIND_INT32 | KIND_BIGINT64)) => AtomicView::TypedArray {
            ptr: raw as *mut TypedArrayHeader,
            kind,
        },
        _ => throw_type_error(b"Atomics wait/notify requires an Int32Array or BigInt64Array"),
    }
}

fn atomics_to_index(index: f64, length: i32) -> i32 {
    // ECMA-262 ToIndex(index): ToNumber(index) → ToIntegerOrInfinity → range
    // check. `js_number_coerce` is the full ToNumber — it runs an object's
    // `Symbol.toPrimitive`/`valueOf`/`toString` (so the harness's
    // `{ valueOf: () => 125 }` indices actually evaluate) and throws TypeError
    // on a Symbol or a BigInt. The truncation must
    // happen BEFORE the negativity check so a fractional in-bounds index like
    // `-0.9` maps to +0 (ToIntegerOrInfinity) instead of wrongly throwing.
    let num = crate::builtins::js_number_coerce(index);
    let integer = if num.is_nan() { 0.0 } else { num.trunc() };
    if !(0.0..=9_007_199_254_740_991.0).contains(&integer) {
        throw_range_error(b"Invalid atomic access index");
    }
    if integer >= length as f64 {
        throw_range_error(b"Invalid atomic access index");
    }
    integer as i32
}

/// ToNumber for the integer-view value / count / timeout arguments.
fn number_arg(value: f64) -> f64 {
    crate::builtins::js_number_coerce(value)
}

/// `ToBigInt(value)` for the BigInt-view Atomics arguments. Delegates to the
/// shared TypedArray store coercion, which runs `Symbol.toPrimitive`/`valueOf`/
/// `toString` on objects and throws the spec TypeErrors (Number/undefined/null/
/// Symbol → "Cannot convert … to a BigInt").
fn bigint_value(value: f64) -> f64 {
    crate::typedarray_hook_slots::bigint::to_bigint_for_store(value)
}

/// Low 64 bits of an already-coerced BigInt value (its limb-0 magnitude bits).
fn bigint_limb0(coerced: f64) -> u64 {
    let ptr = JSValue::from_bits(coerced.to_bits()).as_bigint_ptr();
    let ptr = crate::bigint::clean_bigint_ptr(ptr);
    if ptr.is_null() {
        return 0;
    }
    unsafe { (*ptr).limbs[0] }
}

fn bigint_bits(value: f64) -> u64 {
    bigint_limb0(bigint_value(value))
}

fn bigint_result_for_kind(kind: u8, bits: u64) -> f64 {
    let ptr = match kind {
        KIND_BIGINT64 => crate::bigint_hooks::js_bigint_from_i64(bits as i64),
        KIND_BIGUINT64 => crate::bigint_hooks::js_bigint_from_u64(bits),
        _ => crate::bigint_hooks::js_bigint_from_i64(bits as i64),
    };
    f64::from_bits(JSValue::bigint_ptr(ptr).bits())
}

fn slot(view: f64, index: f64) -> (AtomicView, i32) {
    let view = atomics_view_arg(view);
    let idx = atomics_to_index(index, view.checked_length());
    (view, idx)
}

fn wait_notify_slot(view: f64, index: f64) -> (AtomicView, i32) {
    let view = atomics_wait_notify_view_arg(view);
    let idx = atomics_to_index(index, view.checked_length());
    (view, idx)
}

fn wait_async_result(async_value: bool, value: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let obj = crate::object::js_object_alloc(0, 2);
    let obj_handle = scope.root_raw_mut_ptr(obj);
    let value_handle = scope.root_nanbox_f64(value);

    let async_key = object_key(b"async");
    let async_key_handle = scope.root_string_ptr(async_key);
    crate::object::js_object_set_field_by_name(
        obj_handle.get_raw_mut_ptr(),
        async_key_handle.get_raw_const_ptr(),
        nanbox_bool(async_value),
    );

    let value_key = object_key(b"value");
    let value_key_handle = scope.root_string_ptr(value_key);
    crate::object::js_object_set_field_by_name(
        obj_handle.get_raw_mut_ptr(),
        value_key_handle.get_raw_const_ptr(),
        value_handle.get_nanbox_f64(),
    );

    crate::value::js_nanbox_pointer(
        obj_handle.get_raw_mut_ptr::<crate::object::ObjectHeader>() as i64
    )
}

/// ToIntegerOrInfinity of an Atomics value operand: NaN is 0, -0 is +0,
/// infinities are kept (`Atomics.store` returns the integer it was given).
fn integer_operand(value: f64) -> f64 {
    let n = number_arg(value);
    if n.is_nan() {
        0.0
    } else {
        n.trunc() + 0.0
    }
}

/// The low 32 bits of an integer operand's two's-complement value; the atomic
/// instruction truncates further to the element width.
fn integer_bits(n: f64) -> u64 {
    if n.is_finite() {
        n.rem_euclid(4_294_967_296.0) as u64
    } else {
        0
    }
}

/// A coerced operand: the raw bits to apply, and the value `Atomics.store`
/// returns (the integer, or the BigInt itself).
#[derive(Clone, Copy)]
struct Operand {
    bits: u64,
    value: f64,
}

const NO_OPERAND: Operand = Operand {
    bits: 0,
    value: 0.0,
};

fn coerce_operand(bigint: bool, value: f64) -> Operand {
    if bigint {
        let coerced = bigint_value(value);
        Operand {
            bits: bigint_limb0(coerced),
            value: coerced,
        }
    } else {
        let n = integer_operand(value);
        Operand {
            bits: integer_bits(n),
            value: n,
        }
    }
}

/// The element's previous raw bits as the JS value Atomics returns.
fn previous_value(kind: u8, bits: u64) -> f64 {
    match kind {
        KIND_INT8 => bits as u8 as i8 as f64,
        KIND_UINT8 => bits as u8 as f64,
        KIND_INT16 => bits as u16 as i16 as f64,
        KIND_UINT16 => bits as u16 as f64,
        KIND_INT32 => bits as u32 as i32 as f64,
        KIND_UINT32 => bits as u32 as f64,
        _ => bigint_result_for_kind(kind, bits),
    }
}

/// The all-Number case of [`atomic_op`]: the operands convert without user
/// code, so the extent check and the instruction need one resolution of the
/// view inside a single `no_gc` scope.
fn atomic_op_numbers(view: &AtomicView, index: f64, op: Op, a: f64, b: f64) -> f64 {
    let kind = view.kind();
    let (mut x, mut y) = (NO_OPERAND, NO_OPERAND);
    if op != Op::Load {
        x = coerce_operand(false, a);
    }
    if op == Op::CompareExchange {
        y = coerce_operand(false, b);
    }
    revalidate_native_view(view.value());
    let size = elem_size_for_kind(kind);
    let previous =
        match atomics_cell::apply_number_index(view.value(), index, size, op, x.bits, y.bits) {
            Ok(previous) => previous,
            Err(Fail::Detached) => throw_type_error(DETACHED),
            Err(Fail::BadIndex | Fail::Range | Fail::Misaligned) => {
                throw_range_error(b"Invalid atomic access index")
            }
        };
    if op == Op::Store {
        return x.value;
    }
    previous_value(kind, previous)
}

/// Every integer Atomics operation. Order follows the spec: validate the
/// view and the index, coerce the operands (user code that may detach, resize
/// or move the buffer), then resolve the element again from the rooted view
/// and run the atomic instruction with nothing in between. `view`, `a` and
/// `b` are rooted across the coercions that can run user code; when the
/// index and every operand are already Numbers no coercion runs user code or
/// allocates, so nothing needs a root.
fn atomic_op(view: f64, index: f64, op: Op, a: f64, b: f64) -> f64 {
    let is_number = |v: f64| JSValue::from_bits(v.to_bits()).is_number();
    let plain = is_number(index)
        && (op == Op::Load || (is_number(a) && (op != Op::CompareExchange || is_number(b))));
    let scope = (!plain).then(crate::gc::RuntimeHandleScope::new);
    let roots = scope.as_ref().map(|scope| {
        [
            scope.root_nanbox_f64(view),
            scope.root_nanbox_f64(a),
            scope.root_nanbox_f64(b),
        ]
    });
    let reread = |slot: usize, original: f64| {
        roots
            .as_ref()
            .map_or(original, |roots| roots[slot].get_nanbox_f64())
    };
    if plain {
        let checked = atomics_view_arg(view);
        // A BigInt view's operand conversion throws, and that must follow the
        // index check; the general path below keeps that order.
        if !checked.is_bigint() || op == Op::Load {
            return atomic_op_numbers(&checked, index, op, a, b);
        }
    }
    let (checked, idx) = slot(view, index);
    let kind = checked.kind();
    let bigint = checked.is_bigint();
    let (mut x, mut y) = (NO_OPERAND, NO_OPERAND);
    if op != Op::Load {
        x = coerce_operand(bigint, reread(1, a));
    }
    if op == Op::CompareExchange {
        y = coerce_operand(bigint, reread(2, b));
    }
    let view = reread(0, view);
    revalidate_native_view(view);
    let size = elem_size_for_kind(kind);
    let previous = match atomics_cell::apply(view, idx as usize, size, op, x.bits, y.bits) {
        Ok(previous) => previous,
        // V8 reports an element that a coercion shrank away as a TypeError,
        // like a detach, where ECMA-262 RevalidateAtomicAccess says RangeError.
        Err(Fail::Detached | Fail::Range) => throw_type_error(DETACHED),
        Err(Fail::Misaligned | Fail::BadIndex) => throw_range_error(b"Invalid atomic access index"),
    };
    if op == Op::Store {
        return x.value;
    }
    previous_value(kind, previous)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_atomics_load(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    view: f64,
    index: f64,
) -> f64 {
    atomic_op(view, index, Op::Load, 0.0, 0.0)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_atomics_is_lock_free(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    size: f64,
) -> f64 {
    // ToNumber(size) (runs `valueOf`/`toString`, so `'4'`→4 behaves like Node),
    // then an EXACT membership test over the lock-free element widths. Node/V8
    // compares the raw number, so `4.9` is NOT floored to 4 — it is simply not a
    // valid element width and returns false.
    let n = number_arg(size);
    nanbox_bool(n == 1.0 || n == 2.0 || n == 4.0 || n == 8.0)
}

macro_rules! rmw_export {
    ($name:ident, $op:expr) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn $name(
            _closure: *const ClosureHeader,
            _this: crate::closure::JsThis,
            view: f64,
            index: f64,
            value: f64,
        ) -> f64 {
            atomic_op(view, index, $op, value, 0.0)
        }
    };
}

rmw_export!(js_atomics_store, Op::Store);
rmw_export!(js_atomics_add, Op::Add);
rmw_export!(js_atomics_sub, Op::Sub);
rmw_export!(js_atomics_and, Op::And);
rmw_export!(js_atomics_or, Op::Or);
rmw_export!(js_atomics_xor, Op::Xor);
rmw_export!(js_atomics_exchange, Op::Exchange);

#[unsafe(no_mangle)]
pub extern "C" fn js_atomics_compare_exchange(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    view: f64,
    index: f64,
    expected: f64,
    replacement: f64,
) -> f64 {
    atomic_op(view, index, Op::CompareExchange, expected, replacement)
}

/// The bits `Atomics.wait` compares the slot against: the Int32 conversion
/// of `expected`, or its BigInt64 low bits.
fn expected_bits(kind: u8, expected: f64) -> u64 {
    if kind == KIND_BIGINT64 {
        bigint_bits(expected)
    } else {
        integer_bits(integer_operand(expected))
    }
}

/// Atomic read of the slot at `addr` (a process-lifetime shared store).
fn load_slot_bits(addr: usize, kind: u8) -> u64 {
    // SAFETY: `addr` came from `element_addr` over a live, size-aligned slot.
    unsafe { atomics_cell::apply_raw(addr as *mut u8, elem_size_for_kind(kind), Op::Load, 0, 0) }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_atomics_notify(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    view: f64,
    index: f64,
    count: f64,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let view_root = scope.root_nanbox_f64(view);
    let count_root = scope.root_nanbox_f64(count);
    let (checked, idx) = wait_notify_slot(view, index);
    let kind = checked.kind();
    // Coerce the count for its observable side effects even on a non-shared
    // buffer (spec runs ToIntegerOrInfinity before the shared check returns 0).
    let count = notify_count_arg(count_root.get_nanbox_f64());
    let view = view_root.get_nanbox_f64();
    if !atomics_wait_notify_view_arg(view).has_shared_backing() {
        // A non-shared buffer can have no parked agents — spec returns 0.
        return 0.0;
    }
    let Some(addr) = atomics_cell::element_addr(view, idx as usize, elem_size_for_kind(kind))
    else {
        return 0.0;
    };
    crate::atomics_futex::notify(addr, count) as f64
}

#[unsafe(no_mangle)]
pub extern "C" fn js_atomics_wait(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    view: f64,
    index: f64,
    expected: f64,
    timeout: f64,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let view_root = scope.root_nanbox_f64(view);
    let expected_root = scope.root_nanbox_f64(expected);
    let timeout_root = scope.root_nanbox_f64(timeout);
    // Spec order: validate the view, then the shared-buffer check throws BEFORE
    // ValidateAtomicAccess coerces the index — so a poisoned `valueOf` index on
    // a non-shared view must not run (test262 wait/non-shared-bufferdata-throws).
    let checked = atomics_wait_notify_view_arg(view);
    if !checked.has_shared_backing() {
        throw_type_error(b"Atomics.wait requires a shared typed array");
    }
    let idx = atomics_to_index(index, checked.checked_length());
    let kind = checked.kind();
    let expected = expected_bits(kind, expected_root.get_nanbox_f64());
    let deadline = timeout_to_deadline(number_arg(timeout_root.get_nanbox_f64()));
    let view = view_root.get_nanbox_f64();
    let Some(addr) = atomics_cell::element_addr(view, idx as usize, elem_size_for_kind(kind))
    else {
        return string_value(b"not-equal");
    };

    // The value re-check runs under the wait table's lock (atomic with the
    // enqueue), and every writer's store is a sequentially consistent atomic
    // followed by a `notify` that takes the same lock: the agent either sees
    // the changed value and returns "not-equal", or parks and is woken. A
    // `timeout === 0` poll enqueues then immediately times out →
    // "timed-out". An `undefined`/Infinity timeout blocks until notified.
    let still_equal = || load_slot_bits(addr, kind) == expected;
    match crate::atomics_futex::wait(addr, deadline, still_equal) {
        crate::atomics_futex::WaitOutcome::NotEqual => string_value(b"not-equal"),
        crate::atomics_futex::WaitOutcome::Ok => string_value(b"ok"),
        crate::atomics_futex::WaitOutcome::TimedOut => string_value(b"timed-out"),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_atomics_wait_async(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    view: f64,
    index: f64,
    expected: f64,
    timeout: f64,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let view_root = scope.root_nanbox_f64(view);
    let expected_root = scope.root_nanbox_f64(expected);
    let timeout_root = scope.root_nanbox_f64(timeout);
    let checked = atomics_wait_notify_view_arg(view);
    if !checked.has_shared_backing() {
        throw_type_error(b"Atomics.waitAsync requires a shared typed array");
    }
    let idx = atomics_to_index(index, checked.checked_length());
    let kind = checked.kind();
    let expected = expected_bits(kind, expected_root.get_nanbox_f64());
    let timeout = number_arg(timeout_root.get_nanbox_f64());
    let view = view_root.get_nanbox_f64();
    let addr = atomics_cell::element_addr(view, idx as usize, elem_size_for_kind(kind));
    let still_equal = |addr: usize| load_slot_bits(addr, kind) == expected;
    if addr.is_none_or(|addr| !still_equal(addr)) {
        // Value already differs → synchronous, non-async "not-equal".
        return wait_async_result(false, string_value(b"not-equal"));
    }
    if timeout <= 0.0 {
        // A zero/negative timeout returns synchronously (no promise).
        return wait_async_result(false, string_value(b"timed-out"));
    }

    // The waiter below is a background thread, and WASI cannot spawn
    // one. Fail loudly before any waiter is enqueued rather than panic in the
    // spawn.
    if cfg!(target_os = "wasi") {
        throw_type_error(b"Atomics.waitAsync is not supported on WASI");
    }
    // Matching value + positive (possibly Infinity/NaN) timeout: enqueue a
    // waiter synchronously (atomic with the value check, so a racing `notify`
    // is not lost), then resolve the promise from a background thread when a
    // matching `notify` arrives or the timeout elapses (#4913, Stage 2).
    let handle = addr.and_then(|addr| crate::atomics_futex::enqueue(addr, || still_equal(addr)));
    let Some(handle) = handle else {
        // Value changed at the atomic enqueue point → synchronous "not-equal".
        return wait_async_result(false, string_value(b"not-equal"));
    };

    let deadline = timeout_to_deadline(timeout);
    // Cross-thread variant: referenced only by a raw usize in the pending
    // results queue until drained — must not live in the copying nursery
    // (the from-space flip ignores pins that no scanner reaches).
    // #9552: the cross-thread constructor pins the promise until it settles;
    // this only has to keep the event loop alive until the result lands.
    let promise = crate::promise::js_promise_new_cross_thread();
    crate::thread::thread_job_begin();
    let promise_usize = promise as usize;
    // #6185: the promise belongs to the agent calling `waitAsync`. The futex
    // waiter below owns no heap (it never runs JS), so it cannot infer the
    // right agent from itself — capture it here, on the calling thread.
    let owner_agent = crate::agent::current_agent();
    std::thread::spawn(move || {
        let outcome = crate::atomics_futex::block(handle, deadline);
        let result = match outcome {
            crate::atomics_futex::WaitOutcome::Ok => "ok",
            _ => "timed-out",
        };
        crate::thread::queue_promise_string_result(owner_agent, promise_usize, result);
    });
    wait_async_result(true, crate::value::js_nanbox_pointer(promise as i64))
}

#[cfg(test)]
mod buffer_receiver_tests {
    use super::*;

    fn closure() -> *const ClosureHeader {
        std::ptr::null()
    }

    fn this() -> crate::closure::JsThis {
        crate::closure::JsThis::from_f64(f64::from_bits(crate::value::TAG_UNDEFINED))
    }

    /// node: `Buffer` is a `Uint8Array`, so every integer Atomics operation
    /// accepts it (`Atomics.load(Buffer.from([1, 2]), 1) === 2`).
    #[test]
    fn integer_atomics_accept_a_node_buffer() {
        let _lock = crate::gc::global_side_table_test_lock();
        crate::gc::gc_init();
        let buf = crate::buffer::js_buffer_alloc(4, 0);
        assert!(crate::buffer::is_node_buffer(buf as usize));
        crate::buffer::js_buffer_set(buf, 1, 2);
        let view = crate::value::js_nanbox_pointer(buf as i64);
        let load =
            crate::exception::catch_js_throw(|| js_atomics_load(closure(), this(), view, 1.0));
        assert_eq!(load.ok(), Some(2.0));
        assert_eq!(js_atomics_add(closure(), this(), view, 1.0, 5.0), 2.0);
        assert_eq!(js_atomics_store(closure(), this(), view, 0.0, 7.0), 7.0);
        assert_eq!(crate::buffer::js_buffer_get(buf, 0), 7);
        assert_eq!(crate::buffer::js_buffer_get(buf, 1), 7);
    }
}

#[cfg(test)]
#[path = "atomics_rmw_tests.rs"]
mod rmw_tests;
