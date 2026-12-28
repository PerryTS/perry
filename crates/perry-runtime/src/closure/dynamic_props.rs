//! A function object's own properties, `this`-rebind/unbind helpers, and the
//! closure kind predicate.
//!
//! Own properties live IN the function object (D1, the every-receiver-shape
//! lane): `ClosureHeader::props` points at a runtime-internal null-prototype
//! `ObjectHeader` (the "bag", `closure::props`) whose keys and slots are the
//! function's own string-keyed data properties, in ordinary creation order.
//! The bag is a traced child edge of the closure, so it moves and dies with
//! it; own values, deleted markers, prototypes and native function-reference
//! lifetime all follow ordinary owned edges. There is no closure-address table.

use super::*;
/// Record that `key` was `delete`d off the closure at `ptr` — the #3655
/// marker for a SYNTHESIZED own property (`name`, `length`, `prototype`, a
/// builtin static) that has no stored value to drop. Kept in the bag's
/// internal state record (`closure::props`).
pub fn closure_mark_key_deleted(ptr: usize, key: &str) {
    if ptr == 0 || !is_closure_ptr(ptr) {
        return;
    }
    unsafe {
        super::props::state_mark_deleted(ptr, key);
        // Recording the intrinsic deletion may have materialized its bag.
        // The bag must reflect the deletion before any own-value reader runs.
        super::props::bag_remove(ptr, key);
    };
    super::shape::note_function_own_state_changed(ptr);
}

/// True if `key` was previously `delete`d off the closure at `ptr`.
pub fn closure_is_key_deleted(ptr: usize, key: &str) -> bool {
    if ptr == 0 || !is_closure_ptr(ptr) {
        return false;
    }
    unsafe { super::props::state_is_deleted(ptr, key) }
}

/// True if `prop` is an OWN dynamic property of the closure at `ptr` (does NOT
/// walk the static-prototype chain, unlike `closure_get_dynamic_prop`). Used
/// by `hasOwnProperty`/`getOwnPropertyNames` to report own user props and the
/// constructor `prototype` slot without inheriting from a set prototype.
#[inline(never)]
pub fn closure_has_own_dynamic_prop(ptr: usize, prop: &str) -> bool {
    // Presence is not a read: an unborn lazy constructor (no bag yet) owns its
    // declared statics without a birth (`props::is_declared_static`; its
    // birth installs each of them). Every other key and closure answers
    // through the one out-of-line own-value read, which births.
    // One call per caller, as before the declared statics (it called the
    // out-of-line read): no inlined copy of the closure test per call site.
    if ptr != 0
        && is_closure_ptr(ptr)
        && unsafe { !super::props::has_store(ptr) }
        && unsafe { super::props::is_declared_static(ptr, prop.as_bytes()) }
    {
        return true;
    }
    closure_get_own_dynamic_prop(ptr, prop).is_some()
}

/// Record `Object.setPrototypeOf(closure_ptr, proto)`. `proto_bits` is the
/// NaN-box bits of the prototype object (POINTER-tagged). Idempotent overwrite.
///
/// #36 / #321: effect's `Context.Tag(id)` wires `Object.setPrototypeOf(TagClass,
/// TagProto)`; recording the link lets string- and symbol-keyed reads on the
/// closure walk to the proto's own properties. The link lives in the bag's
/// internal state record, a traced edge of the closure.
pub fn closure_set_static_prototype(closure_ptr: usize, proto_bits: u64) {
    if closure_ptr == 0 || !is_closure_ptr(closure_ptr) {
        return;
    }
    if unsafe { super::shape::is_class_info((*(closure_ptr as *const ClosureHeader)).info) } {
        unsafe {
            crate::object::class_value::constructor_parent_store(
                closure_ptr as *mut ClosureHeader,
                proto_bits,
            );
        }
        return;
    }
    // A sealed runtime holder (a typed-array constructor's own keys) answers
    // for the whole function: `Get(C, @@species)` walks on through this link,
    // so relinking the function marks its holder as written.
    // SAFETY: a live closure cell (checked above); a null holder is a no-op.
    unsafe {
        crate::object::builtin_proto::note_write(
            super::props::bag_of(closure_ptr),
            crate::object::builtin_proto::Mutation::Relink,
            "closure_set_static_prototype",
        )
    };
    // A described function names the link on its shape; a dictionary one
    // (or a link with no stable identity) keeps it in its own record.
    if unsafe { super::shape::closure_link_on_shape(closure_ptr, proto_bits) } {
        return;
    }
    // Into FunctionDictionary first: it moves a link the described shape
    // named into the record, which this link then replaces.
    super::shape::note_function_own_state_changed(closure_ptr);
    unsafe { super::props::state_set_prototype(closure_ptr, proto_bits) };
}

/// Look up the static prototype object bits recorded for a closure, if any.
pub fn closure_static_prototype(closure_ptr: usize) -> Option<u64> {
    if closure_ptr == 0 || !is_closure_ptr(closure_ptr) {
        return None;
    }
    closure_static_prototype_proven(closure_ptr)
}

/// Does function `closure_ptr`'s [[Prototype]] chain end in `null` through
/// functions only? Each link is the function's own record (its shape's link,
/// or a class constructor's parent capture), so a function relinked to `null`,
/// or one whose parent function was, inherits nothing. A chain that reaches
/// an object that is not a function answers `false`: that object's [[Get]]
/// decides.
pub(crate) fn closure_chain_ends_in_null(closure_ptr: usize) -> bool {
    let mut cur = closure_ptr;
    // Bounded like `closure_proto_chain_get`: guards an accidental cycle.
    for _ in 0..8 {
        match closure_static_prototype(cur) {
            Some(crate::value::TAG_NULL) => return true,
            Some(bits) if bits & !crate::value::POINTER_MASK == crate::value::POINTER_TAG => {
                let next = (bits & crate::value::POINTER_MASK) as usize;
                if next == cur || !is_closure_ptr(next) {
                    return false;
                }
                cur = next;
            }
            _ => return false,
        }
    }
    false
}

/// [`closure_static_prototype`] of a proven, live closure cell.
pub(crate) fn closure_static_prototype_proven(closure_ptr: usize) -> Option<u64> {
    if unsafe { super::shape::is_class_info((*(closure_ptr as *const ClosureHeader)).info) } {
        return Some(unsafe {
            crate::object::class_value::constructor_parent_bits(closure_ptr as *mut ClosureHeader)
        });
    }
    // A described shape is the record of the link; FunctionDictionary keeps
    // it in the function's own record ("ask the object").
    let closure = closure_ptr as *const ClosureHeader;
    unsafe {
        if (*closure).shape_id != super::shape::function_dictionary_shape() {
            return super::shape::described_link_bits(closure);
        }
        super::props::state_prototype(closure_ptr)
    }
}

/// Is `ptr` a live function object (`GC_TYPE_CLOSURE` cell)? Safe for an
/// ARBITRARY word: it proves ownership before trusting any header byte.
///
/// The address must first be proven to belong to readable GC storage:
/// arena-page membership for arena cells, or an exact tracked-allocation hit
/// for malloc-backed cells. Only then may the payload shape word be read.
///
/// Two terms, cheapest and most selective after ownership:
///
/// 1. the word at +4 is an exotic-band ShapeId. Every closure is born with one
///    (`closure::shape`), and shape rule 3 keeps every non-object kind's +4
///    below the ShapeId range, while an `ObjectHeader`'s +4 is an ordinary- or
///    dictionary-band id — so arrays, strings, Maps, plain objects and class
///    instances all fail here with one load, the job the old "CLOS" magic did;
/// 2. the authoritative kind byte says CLOSURE and the cell is not an
///    evacuated stub. The general tracked resolver's range search measured
///    17% of a `fn.length` read, which is why the arena case does not take it.
pub fn is_closure_ptr(ptr: usize) -> bool {
    // Reject the native / Web-Fetch small-handle band (see `value::addr_class`)
    // and anything outside the platform heap range BEFORE the +4 load: fetch
    // handles, proxy ids and mis-boxed words are not heap addresses.
    if crate::value::addr_class::is_handle_band(ptr) {
        return false;
    }
    if !crate::value::addr_class::is_valid_obj_ptr(ptr as *const u8) {
        return false;
    }
    if !ptr.is_multiple_of(std::mem::align_of::<ClosureHeader>()) {
        return false;
    }
    let in_arena = !matches!(
        crate::arena::classify_heap_generation(ptr),
        crate::arena::HeapGeneration::Unknown
    );
    let tracked_header = if in_arena {
        None
    } else {
        // SAFETY: the tracked-header reader checks for an exact allocation
        // before returning a header pointer.
        unsafe { crate::value::addr_class::try_read_tracked_gc_header(ptr) }
    };
    if !in_arena && tracked_header.is_none() {
        return false;
    }

    // Ownership above is the proof that this payload byte is readable.
    let shape = unsafe { *((ptr as *const u8).add(super::CLOSURE_SHAPE_OFFSET) as *const u32) };
    if !crate::object::shapes::is_exotic_layout_word(shape) {
        return false;
    }
    let header = match tracked_header {
        Some(header) => unsafe { header.as_ref() },
        // The owned arena page above already proves the header readable.
        None => unsafe { &*crate::gc::header_from_trusted_user_ptr(ptr as *const u8) },
    };
    let (obj_type, gc_flags) = (header.obj_type, header.gc_flags);
    obj_type == crate::gc::GC_TYPE_CLOSURE && gc_flags & crate::gc::GC_FLAG_FORWARDED == 0
}

/// [`is_closure_ptr`] for a NaN-boxed value. A `POINTER_TAG` word names a
/// GC-headed object (honest pointers), so the header type byte decides; raw
/// untagged words keep the allocator proof.
#[inline]
pub fn is_closure_bits(bits: u64) -> bool {
    if let Some(header) = crate::value::addr_class::pointer_value_header(bits) {
        return header.obj_type == crate::gc::GC_TYPE_CLOSURE
            && header.gc_flags & crate::gc::GC_FLAG_FORWARDED == 0;
    }
    bits >> 48 == 0 && is_closure_ptr(bits as usize)
}

/// C-ABI predicate: returns 1 when `value_bits` (a NaN-boxed JSValue passed as
/// raw bits) is a callback — a `POINTER_TAG` value that names a closure or a
/// Proxy around a function, see [`super::extract_closure_ptr`] — and 0 for objects, arrays, strings, numbers, and
/// everything else. Exposed for external wrapper crates that link the runtime
/// only by C ABI (e.g. perry-ext-http's `parse_listen_args`, #2041),
/// which need to tell a callback argument apart from an options-object
/// argument without a Cargo dependency on perry-runtime.
#[unsafe(no_mangle)]
pub extern "C" fn js_value_is_closure(value_bits: i64) -> i32 {
    const POINTER_TAG: u64 = 0x7FFD_0000_0000_0000;
    const POINTER_MASK: u64 = 0x0000_FFFF_FFFF_FFFF;
    let bits = value_bits as u64;
    if (bits & !POINTER_MASK) != POINTER_TAG {
        return 0;
    }
    i32::from(!super::extract_closure_ptr(f64::from_bits(bits)).is_null())
}

/// Get a dynamic property stored on a closure.
/// Returns TAG_UNDEFINED if not found.
pub fn closure_get_dynamic_prop(ptr: usize, prop: &str) -> f64 {
    closure_get_dynamic_prop_keyed(ptr, prop, std::ptr::null())
}

/// [`closure_get_dynamic_prop`] with the caller's key header, when it has one
/// (`key` may be null): a class constructor's read then builds no key string.
pub(crate) fn closure_get_dynamic_prop_keyed(
    ptr: usize,
    prop: &str,
    key: *const crate::StringHeader,
) -> f64 {
    if !is_closure_ptr(ptr) {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }

    // An unborn lazy builtin family answers `prototype` by being born (F2).
    if prop == "prototype" {
        // SAFETY: `ptr` is a proven, live closure cell.
        unsafe { crate::object::birth_unborn_family_of(ptr) };
    }

    // `PerformanceObserver.supportedEntryTypes` is a built-in static accessor:
    // reflection reads its descriptor below, while ordinary property reads
    // must invoke it and receive a fresh frozen array. Native-module class
    // exports otherwise store only ordinary dynamic data properties, so keep
    // this constructor-specific accessor at the common closure read seam.
    if prop == "supportedEntryTypes" {
        let value = crate::value::js_nanbox_pointer(ptr as i64);
        if unsafe { crate::object::bound_native_callable_module_and_method(value) }.is_some_and(
            |(module, method)| module == "perf_hooks" && method == "PerformanceObserver",
        ) {
            return crate::perf_hook_slots::perf_supported_entry_types_value();
        }
    }

    // A closure on its base Function shape has no accessor and no deleted
    // key: every funnel that installs either moves it to FunctionDictionary
    // (`closure::shape`). So the shape answers those two side-table probes.
    let on_base = unsafe { super::shape::closure_on_base_shape(ptr as *const ClosureHeader) };
    if on_base {
        // fall through to the data lookups below
    } else if super::shape::is_class_info(unsafe { (*(ptr as *const ClosureHeader)).info }) {
        // A class constructor: its class lookup (statics, the parent chain,
        // `name`/`length`/`prototype`, Function.prototype) — never the plain
        // function fallbacks below.
        return crate::object::class_value::class_static_read(ptr, prop, key);
    } else if let Some(acc) = crate::object::get_accessor_descriptor(ptr, prop) {
        if acc.get == 0 {
            return f64::from_bits(crate::value::TAG_UNDEFINED);
        }
        let closure =
            (acc.get & crate::value::POINTER_MASK) as *const crate::closure::ClosureHeader;
        if closure.is_null() {
            return f64::from_bits(crate::value::TAG_UNDEFINED);
        }
        let receiver = crate::object::field_get_set::accessor_receiver_override_take()
            .unwrap_or_else(|| crate::value::js_nanbox_pointer(ptr as i64));
        #[cfg(feature = "native-host-objects")]
        if crate::gc::host_active() {
            let value = unsafe { crate::object::invoke_accessor_getter(acc.get, receiver).bits() };
            return f64::from_bits(value);
        }
        return crate::closure::js_closure_call0(
            closure,
            crate::closure::JsThis::from_f64(receiver),
        );
    }

    if let Some(val) = closure_get_own_dynamic_prop(ptr, prop) {
        return val;
    }
    // A generator function owns `prototype` (ECMA-262 27.3.4.3), made on
    // first read: answer it before any inherited walk, which would reach
    // `%GeneratorFunction.prototype%.prototype` (#17242).
    if prop == "prototype"
        && unsafe { super::props::closure_has_generator_body(ptr as *const ClosureHeader) }
        && (on_base || !closure_is_key_deleted(ptr, "prototype"))
    {
        // Making it can collect and move the function: nothing reads `ptr` after.
        return crate::object::generator_function_prototype_of(ptr)
            .unwrap_or(f64::from_bits(crate::value::TAG_UNDEFINED));
    }
    // #11175: resolve these inherited values from the actual prototype,
    // including explicit null/custom chains. Do this before the legacy walk
    // so an inherited getter returning undefined is not invoked twice.
    if matches!(prop, "call" | "apply" | "bind") {
        let method = crate::object::reified_function_method_name(prop).unwrap();
        let receiver = crate::value::js_nanbox_pointer(ptr as i64);
        return unsafe { crate::closure::reify_function_method_value(receiver, method) };
    }
    // Function length is an own intrinsic property.
    if prop == "length" && (on_base || !closure_is_key_deleted(ptr, "length")) {
        let value = crate::value::js_nanbox_pointer(ptr as i64);
        if let Some(arity) = unsafe { crate::object::bound_native_callable_value_arity(value) } {
            return arity as f64;
        }
        if let Some(length) = crate::object::builtin_closure_length(ptr) {
            return length as f64;
        }
        return crate::closure::closure_length(ptr as *const ClosureHeader).unwrap_or(0) as f64;
    }
    // #10084: a `Function.prototype.bind` result's `.name` is built lazily —
    // `js_function_bind` skips the "bound " + target-name string allocation
    // on every call and only snapshots the raw target-name value (capture
    // slot 3). Synthesize and cache the real string here, on first read, so
    // every other reader of a closure's `.name` (ordinary property-get below,
    // `Object.getOwnPropertyDescriptor`, a chained `.bind()`'s own read of an
    // already-bound target) gets it for free through this one seam. Once
    // cached, the `closure_props` lookup above intercepts before this runs
    // again.
    if prop == "name" && (on_base || !closure_is_key_deleted(ptr, "name")) {
        let func_ptr = unsafe { (*(ptr as *const ClosureHeader)).code() };
        if func_ptr == crate::closure::BOUND_FUNCTION_FUNC_PTR {
            return unsafe { crate::closure::bound_function_lazy_name(ptr) };
        }
    }
    // An unmaterialized intrinsic name is still an OWN data property.
    // Resolve its birth value before any inherited property lookup; once a
    // bag key exists, its value (including undefined) already won above.
    if prop == "name" && crate::object::has_own_helpers::closure_own_key_present(ptr, prop) {
        // A compiled body's name is an image string: its own value, no copy.
        if let Some(image) =
            unsafe { crate::builtins::function_name_image((*(ptr as *const ClosureHeader)).info) }
        {
            return crate::value::js_nanbox_string(image as i64);
        }
        let name =
            unsafe { crate::builtins::function_name_for_closure(ptr as *const ClosureHeader) }
                .unwrap_or_default();
        let name = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
        return crate::value::js_nanbox_string(name as i64);
    }
    // #36 / #321: own prop miss on a closure with a recorded [[Prototype]]
    // (`Object.setPrototypeOf(closure, protoObj)`): that chain's [[Get]], out
    // of line ([`closure_proto_chain_get`]), so this read's common path does
    // not carry the walk. An unborn lazy builtin constructor links to its
    // parent in its birth.
    // SAFETY: `ptr` is a proven, live closure cell.
    unsafe { crate::object::birth_unborn_family_of(ptr) };
    if let Some(proto_bits) = closure_static_prototype(ptr) {
        if prop == "__proto__" {
            if let Some(v) = inherited_dunder_proto(proto_bits) {
                return v;
            }
        }
        if let Some(v) = closure_proto_chain_get(ptr, proto_bits, prop, key) {
            return v;
        }
    }
    // #3655 + spec: a DELETED own `name`/`length` is not an own property any
    // more, so the read continues on the prototype — `Function.prototype`
    // itself has own `name` ("") and `length` (0).
    if matches!(prop, "name" | "length") && !on_base && closure_is_key_deleted(ptr, prop) {
        let proto = crate::value::js_nanbox_get_pointer(
            crate::object::class_value::base_function_prototype(Some(ptr)),
        ) as usize;
        if proto != 0 && proto != ptr {
            let key_hdr = crate::string::js_string_from_bytes(prop.as_ptr(), prop.len() as u32);
            let v = crate::object::js_object_get_field_by_name(
                proto as *const crate::object::ObjectHeader,
                key_hdr as *const crate::StringHeader,
            );
            return f64::from_bits(v.bits());
        }
    }
    // Every function's [[Prototype]] is %Function.prototype% — an expando
    // installed there (`Function.prototype.property = 12`), or a property
    // installed via `Object.defineProperty(Function.prototype, k, {...})`,
    // must be readable through any closure (`fn.property`, `boundFn.property`,
    // `Function.indicator`).
    let receiver = f64::from_bits(crate::value::js_nanbox_pointer(ptr as i64).to_bits());
    // An async or generator function's [[Prototype]] is its kind's intrinsic:
    // the read is that object's [[Get]].
    if kind_prototype_continues(ptr, prop) {
        return kind_prototype_get(ptr, prop, receiver);
    }
    function_prototype_inherited_get(ptr, prop, receiver)
        .unwrap_or(f64::from_bits(crate::value::TAG_UNDEFINED))
}

/// Does the read of `prop`, which `ptr`'s own lookup missed, continue at its
/// body kind's intrinsic prototype (`%AsyncFunction.prototype%`,
/// `%GeneratorFunction.prototype%`, `%AsyncGeneratorFunction.prototype%`)?
/// The body's flags name the kind; whether a realm object is born yet never
/// decides it. `prototype` continues for a body whose family lists none (an
/// async one); a generator's is its own, made by the caller. `name`,
/// `length`, `caller` and `arguments` are answered by the function arms.
fn kind_prototype_continues(ptr: usize, prop: &str) -> bool {
    // SAFETY: the caller proved `ptr` a live closure cell.
    let flags = match unsafe { (*(ptr as *const ClosureHeader)).info.as_ref() } {
        Some(info) => info.flags,
        None => return false,
    };
    if flags & (crate::closure::FN_ASYNC | crate::closure::FN_GENERATOR) == 0 {
        return false;
    }
    match prop {
        "prototype" => {
            flags & (crate::closure::FN_GENERATOR | crate::closure::FN_ASYNC_GENERATOR) == 0
        }
        "name" | "length" | "caller" | "arguments" => false,
        _ => crate::object::reified_function_method_name(prop).is_none(),
    }
}

/// `OrdinaryGet(prop, receiver)` on the kind intrinsic of `ptr`
/// ([`kind_prototype_continues`]), building it on the program's first
/// observation. The build allocates: the key is interned before it (`prop`
/// may borrow a heap string) and the function, the key and the receiver are
/// rooted across it. The answer is the whole read: nothing reads `ptr` or
/// `prop` after it.
#[cold]
#[inline(never)]
fn kind_prototype_get(ptr: usize, prop: &str, receiver: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(receiver);
    let function = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(ptr as i64));
    let key = scope.root_nanbox_f64(crate::value::js_nanbox_string(
        crate::string::canonical_key(prop.as_bytes()) as i64,
    ));
    let ptr = (function.get_nanbox_u64() & crate::value::POINTER_MASK) as usize;
    let Some(kind_proto) = crate::object::generator_function_proto_of(ptr) else {
        debug_assert!(false, "an async or generator body has a kind prototype");
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    };
    crate::proxy::js_reflect_get(kind_proto, key.get_nanbox_f64(), receiver.get_nanbox_f64())
}

/// The [[Get]] of `prop` on a function whose own lookup missed and whose
/// [[Prototype]] is the recorded `proto_bits` (`Object.setPrototypeOf(fn,
/// proto)`; effect's `TagClass._op`, chalk's styles, ArkType's callable class
/// instances): `Some` is the read's value, `None` leaves the function-object
/// fallbacks of [`closure_get_dynamic_prop_keyed`] (a chain of functions that
/// ends without a recorded prototype, a self link, a cycle bound).
///
/// An ordinary object hop is that object's `OrdinaryGet(key, Receiver)` with
/// the function as `Receiver`, and its answer is final: a data `null` or
/// `undefined` is the value (the object's chain, not `%Function.prototype%`,
/// is what follows). The layouts answer it first in one walk
/// (`runtime_read_site::get_with_receiver`: data, or the getter called on the
/// function); the complete read stays for what they decline.
///
/// Out of line and cold: only a function given a recorded prototype reaches
/// it, so the keyed read's common path does not carry the walk.
#[cold]
#[optimize(size)]
#[inline(never)]
/// `__proto__` on a function whose [[Prototype]] link is `link`: when no
/// level of the chain owns the key, it is `Object.prototype`'s accessor over
/// the receiver, so it answers `link` itself (`undefined` past a null link,
/// where no accessor is inherited). `None` when a level owns `__proto__`: the
/// chain read resolves that property.
fn inherited_dunder_proto(link: u64) -> Option<f64> {
    let scope = crate::gc::RuntimeHandleScope::new();
    let link = scope.root_nanbox_f64(f64::from_bits(link));
    let cur = scope.root_nanbox_f64(link.get_nanbox_f64());
    let key = scope.root_nanbox_f64(crate::value::js_nanbox_string(
        crate::string::js_string_from_bytes(b"__proto__".as_ptr(), 9) as i64,
    ));
    for _ in 0..64usize {
        let bits = cur.get_nanbox_f64().to_bits();
        if bits == crate::value::TAG_NULL {
            return Some(f64::from_bits(crate::value::TAG_UNDEFINED));
        }
        let addr = crate::value::js_nanbox_get_pointer(f64::from_bits(bits)) as usize;
        if addr == 0 || addr == crate::array::object_prototype_addr() {
            break;
        }
        let owns = crate::object::js_object_has_own(cur.get_nanbox_f64(), key.get_nanbox_f64());
        if owns.to_bits() == crate::value::TAG_TRUE {
            return None;
        }
        cur.set_nanbox_f64(crate::object::js_object_get_prototype_of(
            cur.get_nanbox_f64(),
        ));
    }
    Some(link.get_nanbox_f64())
}

fn closure_proto_chain_get(
    ptr: usize,
    proto_bits: u64,
    prop: &str,
    key: *const crate::StringHeader,
) -> Option<f64> {
    let mut cur = ptr;
    let mut proto_bits = proto_bits;
    // Bounded depth guards against an accidental cycle.
    for depth in 0..8usize {
        if depth > 0 {
            proto_bits = closure_static_prototype(cur)?;
        }
        // A null link ends the chain: the read's answer is `undefined`, not
        // `%Function.prototype%`'s.
        if proto_bits == crate::value::TAG_NULL {
            return Some(f64::from_bits(crate::value::TAG_UNDEFINED));
        }
        let proto_f64 = f64::from_bits(proto_bits);
        let proto_ptr = crate::value::js_nanbox_get_pointer(proto_f64) as usize;
        if proto_ptr == 0 || proto_ptr == cur {
            return None;
        }
        // The proto may itself be a closure (rare) or a regular object. For a
        // regular object, read the named field via the field getter; for a
        // closure, recurse via its own props. Distinguish by CLOSURE_MAGIC.
        if is_closure_ptr(proto_ptr) {
            // #5039: the proto may carry accessor properties — chalk's style
            // proto is `Object.defineProperties(() => {}, styles)` where every
            // style is `{ get() {...} }`. Invoke the getter with the ORIGINAL
            // receiver (`ptr`, not the proto) so chalk's
            // `Object.defineProperty(this, styleName, {value: builder})`
            // caches the builder on the chalk instance, and nested builders
            // chain their stylers off the right `this`.
            if let Some(acc) = crate::object::get_accessor_descriptor(proto_ptr, prop) {
                if acc.get == 0 {
                    return Some(f64::from_bits(crate::value::TAG_UNDEFINED));
                }
                let this_scope = crate::gc::RuntimeHandleScope::new(); // #9445
                let receiver = this_scope.root_nanbox_f64(
                    crate::object::field_get_set::accessor_receiver_override_take()
                        .unwrap_or_else(|| crate::value::js_nanbox_pointer(ptr as i64)),
                );
                #[cfg(feature = "native-host-objects")]
                if crate::gc::host_active() {
                    let value = unsafe {
                        crate::object::invoke_accessor_getter(acc.get, receiver.get_nanbox_f64())
                            .bits()
                    };
                    return Some(f64::from_bits(value));
                }
                let getter_bits = clone_closure_rebind_this(acc.get, receiver.get_nanbox_f64());
                let getter = (getter_bits & crate::value::POINTER_MASK)
                    as *const crate::closure::ClosureHeader;
                if getter.is_null() {
                    return Some(f64::from_bits(crate::value::TAG_UNDEFINED));
                }
                return Some(crate::closure::js_closure_call0(
                    getter,
                    crate::closure::JsThis::from_f64(receiver.get_nanbox_f64()),
                ));
            }
            if let Some(p) = closure_get_own_dynamic_prop(proto_ptr, prop) {
                return Some(p);
            }
            cur = proto_ptr;
            continue;
        }
        // Every arm of an object hop consumes the caller's receiver: the
        // getter that answers runs on it, not on the proto that holds it.
        let this_scope = crate::gc::RuntimeHandleScope::new(); // #9445
        let receiver = this_scope.root_nanbox_f64(
            crate::object::field_get_set::accessor_receiver_override_take()
                .unwrap_or_else(|| crate::value::js_nanbox_pointer(ptr as i64)),
        );
        if let Some(obj) =
            crate::object::field_get_set::runtime_read_site::object_receiver(proto_f64)
        {
            // SAFETY: a live ordinary object above the handle band; the
            // receiver is rooted in `this_scope`.
            if let Some(v) = unsafe {
                crate::object::field_get_set::runtime_read_site::get_with_receiver(
                    obj,
                    prop.as_bytes(),
                    key,
                    receiver.get_nanbox_f64(),
                )
            } {
                return Some(v);
            }
        }
        // #5039: an accessor on the proto object must run with the ORIGINAL
        // closure as receiver, not the proto. chalk's style getters live on
        // `createChalk.prototype` and cache the built style via
        // `Object.defineProperty(this, styleName, {value: builder})` — with
        // `this` = proto that's a TypeError (redefining the non-configurable
        // accessor) instead of an own-property cache on the chalk instance.
        if let Some(acc) = crate::object::get_accessor_descriptor(proto_ptr, prop) {
            if acc.get == 0 {
                return Some(f64::from_bits(crate::value::TAG_UNDEFINED));
            }
            #[cfg(feature = "native-host-objects")]
            if crate::gc::host_active() {
                let value = unsafe {
                    crate::object::invoke_accessor_getter(acc.get, receiver.get_nanbox_f64()).bits()
                };
                return Some(f64::from_bits(value));
            }
            let getter_bits = clone_closure_rebind_this(acc.get, receiver.get_nanbox_f64());
            let getter =
                (getter_bits & crate::value::POINTER_MASK) as *const crate::closure::ClosureHeader;
            if getter.is_null() {
                return Some(f64::from_bits(crate::value::TAG_UNDEFINED));
            }
            return Some(crate::closure::js_closure_call0(
                getter,
                crate::closure::JsThis::from_f64(receiver.get_nanbox_f64()),
            ));
        }
        // The proto object's [[Get]](key, Receiver) with the ORIGINAL closure
        // as receiver: an accessor further up its chain runs on the closure
        // too, not on the proto that holds the chain (ArkType's `rawIn`, a
        // getter two levels up). The thread's canonical interned header: one
        // stable key identity, no allocation per read.
        let key_hdr = crate::string::canonical_key(prop.as_bytes());
        return Some(crate::proxy::js_reflect_get(
            proto_f64,
            crate::value::js_nanbox_string(key_hdr as i64),
            receiver.get_nanbox_f64(),
        ));
    }
    None
}

/// Build the realm global that holds %Function.prototype% (its first
/// inherited read), keeping the reading function and receiver alive across
/// the allocation. Returns both, re-read.
#[cold]
#[optimize(size)]
#[inline(never)]
fn cold_materialize_function_prototype(self_ptr: usize, receiver: f64) -> (usize, f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver_root = scope.root_nanbox_f64(receiver);
    let self_root = (self_ptr != 0)
        .then(|| scope.root_nanbox_f64(crate::value::js_nanbox_pointer(self_ptr as i64)));
    let _ = super::shape::function_prototype_ptr_materialized();
    (
        self_root.map_or(0, |r| {
            (r.get_nanbox_u64() & crate::value::POINTER_MASK) as usize
        }),
        receiver_root.get_nanbox_f64(),
    )
}

/// `[[Get]]` of `prop` on the real `%Function.prototype%` object, for a
/// function-object receiver whose own/static lookup already missed — a
/// user method or expando (`Function.prototype.myHelper = fn`) or a
/// `defineProperty` data/accessor property. An accessor's getter runs with
/// `receiver` as `this`. `self_ptr` is the receiver's heap pointer, or 0 for
/// a receiver with none (a ClassRef constructor, #11492), and only guards
/// against Function.prototype reading itself. `None` means nothing is
/// installed there, so the caller keeps its own miss result.
pub(crate) fn function_prototype_inherited_get(
    self_ptr: usize,
    prop: &str,
    receiver: f64,
) -> Option<f64> {
    // `call` / `apply` / `bind` read as values reify on the receiver
    // (`reify_function_method_value`), never here.
    if crate::object::reified_function_method_name(prop).is_some() {
        return None;
    }
    // A read needs %Function.prototype% itself: build the realm global that
    // holds it when this is the program's first inherited read (the set
    // side's descriptor probe must not, so the shared target answers 0).
    let (self_ptr, receiver) = if crate::array::function_prototype_addr() == 0
        && !matches!(
            prop,
            "prototype" | "name" | "length" | "caller" | "arguments"
        )
        && crate::object::class_value::host_function_prototype(self_ptr).is_none()
    {
        cold_materialize_function_prototype(self_ptr, receiver)
    } else {
        (self_ptr, receiver)
    };
    let proto_ptr = function_prototype_fallback_target(self_ptr, prop)?;
    // A defineProperty accessor on Function.prototype
    // (`{ get: () => 12 }`) is invoked with the reading
    // function as receiver.
    if let Some(acc) = crate::object::get_accessor_descriptor(proto_ptr, prop) {
        if acc.get != 0 {
            #[cfg(feature = "native-host-objects")]
            if crate::gc::host_active() {
                let value =
                    unsafe { crate::object::invoke_accessor_getter(acc.get, receiver).bits() };
                return Some(f64::from_bits(value));
            }
            let getter =
                (acc.get & crate::value::POINTER_MASK) as *const crate::closure::ClosureHeader;
            if !getter.is_null() {
                return Some(crate::closure::js_closure_call0(
                    getter,
                    crate::closure::JsThis::from_f64(receiver),
                ));
            }
        }
        return Some(f64::from_bits(crate::value::TAG_UNDEFINED));
    }
    // The thread's canonical interned header: no allocation per read,
    // and one stable key identity, so the read below can be served by
    // (and prime) the inherited-read cache instead of minting a fresh
    // key string that no cache entry can ever match again.
    let key_hdr = crate::string::canonical_key(prop.as_bytes());
    // An accessor further up (`%Object.prototype%.__proto__`, a user getter
    // on Object.prototype) is inherited by the reading function: its getter
    // runs with `receiver` as `this`, not with %Function.prototype%.
    let prev = crate::object::field_get_set::accessor_receiver_override_begin(receiver);
    let v = crate::object::js_object_get_field_by_name(
        proto_ptr as *const crate::object::ObjectHeader,
        key_hdr as *const crate::StringHeader,
    );
    crate::object::field_get_set::accessor_receiver_override_end(prev);
    if v.is_undefined() {
        None
    } else {
        Some(f64::from_bits(v.bits()))
    }
}

/// Resolve the real, mutable `%Function.prototype%` object pointer for a
/// closure-receiver fallback (GET or SET), or `None` if `prop` doesn't
/// qualify — a synthesized own slot (`prototype`, `name`, `length`, the
/// `caller` / `arguments` poison pill) or Function.prototype itself. Every
/// other member (`constructor`, `call`, `toString`, and `valueOf` / `toLocaleString` /
/// `isPrototypeOf` inherited from `%Object.prototype%`) is read off the real
/// prototype like any property. Shared by
/// [`closure_get_dynamic_prop`]'s expando/defineProperty walk and the
/// closure SET path in `object::field_set_by_name`, so
/// `Object.defineProperty(Function.prototype, k, {get,set})` round-trips
/// through `boundFn.k = v` the same way it does through `boundFn.k`.
/// The intrinsic is published at realm bootstrap. Warm resolution is a root
/// load; cold bootstrap reads only the constructor's `prototype` property,
/// which this fallback excludes, so it cannot reenter the fallback.
pub(crate) fn function_prototype_fallback_target(ptr: usize, prop: &str) -> Option<usize> {
    if matches!(
        prop,
        "prototype" | "name" | "length" | "caller" | "arguments"
    ) {
        return None;
    }
    // THIS realm's %Function.prototype% (the memoized intrinsic), not whatever
    // `globalThis.Function` names now. It is 0 while the realm global has not
    // been built: %Function.prototype% does not exist yet, so no descriptor
    // can sit on it — and asking must not build the realm global (defining a
    // static on %Object% or a class function object would otherwise do so).
    let proto_ptr = match crate::object::class_value::host_function_prototype(ptr) {
        Some(proto) => crate::value::js_nanbox_get_pointer(proto) as usize,
        None => crate::array::function_prototype_addr(),
    };
    if proto_ptr == 0 || proto_ptr == ptr || is_closure_ptr(proto_ptr) {
        return None;
    }
    Some(proto_ptr)
}

/// SET-side analog of `closure_get_dynamic_prop`'s inherited-accessor read:
/// if `prop` resolves to a descriptor installed on the real
/// `%Function.prototype%` object (`Object.defineProperty(Function.prototype,
/// k, {...})`), apply spec `[[Set]]` semantics for it and report the write
/// handled — an ACCESSOR invokes its setter (if any) with `receiver` as
/// `this`; a non-writable DATA property blocks the write (matches the
/// silent-no-op convention this file already uses for a non-writable OWN
/// attrs record, just above this function's callers). Returns `false` when
/// there's no inherited descriptor at all, or it's a writable DATA property —
/// an ordinary `[[Set]]` on those creates a new OWN property on the receiver,
/// which the caller's existing own-dynamic-prop fallback already does
/// correctly. `ptr` is the closure being checked against (used only to
/// reject the Function.prototype self-reference); `receiver` is the spec
/// `[[Set]]` receiver — ordinarily the same object, but callers reached via
/// `Reflect.set(target, k, v, R)` pass a distinct `R`.
pub(crate) fn closure_set_via_function_prototype_descriptor(
    ptr: usize,
    prop: &str,
    value: f64,
    receiver: f64,
) -> bool {
    // Constructor inheritance is stored on the closure's actual prototype.
    // A writable own data property shadows descriptors further up the chain.
    let mut cur = ptr;
    for _ in 0..128 {
        let Some(bits) = closure_static_prototype(cur) else {
            break;
        };
        let next = crate::value::js_nanbox_get_pointer(f64::from_bits(bits)) as usize;
        if next == 0 || next == cur {
            break;
        }
        if let Some(handled) = set_via_own_descriptor(next, prop, value, receiver) {
            return handled;
        }
        if !is_closure_ptr(next) {
            return false;
        }
        cur = next;
    }
    let Some(proto_ptr) = function_prototype_fallback_target(ptr, prop) else {
        return false;
    };
    set_via_own_descriptor(proto_ptr, prop, value, receiver).unwrap_or(false)
}

fn set_via_own_descriptor(ptr: usize, prop: &str, value: f64, receiver: f64) -> Option<bool> {
    if let Some(acc) = crate::object::get_accessor_descriptor(ptr, prop) {
        if acc.set == 0 {
            crate::collection_iter::throw_type_error(&format!(
                "Cannot set property {prop} of #<Function> which has only a getter"
            ));
        }
        unsafe { crate::object::invoke_accessor_setter(acc.set, receiver, value) };
        return Some(true);
    }
    if let Some(attrs) = crate::object::get_property_attrs(ptr, prop) {
        return Some(!attrs.writable());
    }
    if is_closure_ptr(ptr) && closure_has_own_dynamic_prop(ptr, prop) {
        return Some(false);
    }
    None
}

/// Set a dynamic property on a closure (an own data property in its bag).
/// A non-closure `ptr` is ignored.
pub fn closure_set_dynamic_prop(ptr: usize, prop: &str, value: f64) {
    if ptr == 0 || !is_closure_ptr(ptr) {
        return;
    }
    unsafe { super::props::bag_set(ptr, prop, value) };
    // #3655: re-defining a previously deleted slot makes it present again.
    unsafe { super::props::state_clear_deleted(ptr, prop) };
    super::shape::refresh_closure_shape(ptr);
}

/// Define an own data value, preserving its current attributes. The caller
/// has validated the descriptor; a configurable read-only key can be replaced.
pub fn closure_define_dynamic_prop(ptr: usize, prop: &str, value: f64) {
    if !is_closure_ptr(ptr) {
        return;
    }
    unsafe {
        super::props::bag_define_value(ptr, prop, value);
        super::props::state_clear_deleted(ptr, prop);
    }
    super::shape::refresh_closure_shape(ptr);
}

/// Define an own data property with its value and attributes in one step
/// (`props::bag_define_data_with_attrs`): the builtin-install form of a
/// validated [[DefineOwnProperty]]. One shape refresh.
pub(crate) fn closure_define_data_with_attrs(
    ptr: usize,
    prop: &str,
    value: f64,
    attrs: crate::object::PropertyAttrs,
) {
    closure_define_data_with_attrs_bytes(ptr, prop.as_bytes(), value, attrs)
}

pub(crate) fn closure_define_data_with_attrs_bytes(
    ptr: usize,
    prop: &[u8],
    value: f64,
    attrs: crate::object::PropertyAttrs,
) {
    if !is_closure_ptr(ptr) {
        return;
    }
    crate::object::prop_plan::prop_plan_epoch_bump_for_owner(ptr);
    unsafe {
        super::props::bag_define_data_with_attrs_bytes(ptr, prop, value, attrs.bits);
        super::props::state_clear_deleted_bytes(ptr, prop);
    }
    super::shape::refresh_closure_shape(ptr);
}

/// A function's first own data properties, defined at once: its bag is born
/// holding `entries` in one shape (`props::bag_born_with`). False, with
/// nothing done, when the function already has own properties; the caller
/// then sets them one at a time ([`closure_set_dynamic_prop`]).
pub fn closure_define_first_props(ptr: usize, entries: &[(&str, f64)]) -> bool {
    closure_define_first_props_with_attrs(ptr, entries, &[])
}

/// A fresh function's bag born whole on its runtime layout (`bag`, from
/// `perry_build_runtime_record`, holding the intrinsic `length` and `name`
/// first): installed, and the closure's shape names its keys. False, with
/// nothing done, when the function already has a bag.
pub(crate) fn closure_install_born_bag(ptr: usize, bag: *mut crate::object::ObjectHeader) -> bool {
    if ptr == 0 || !is_closure_ptr(ptr) {
        return false;
    }
    // SAFETY: `ptr` is a live closure cell and `bag` a live ordinary object.
    unsafe {
        if !super::props::bag_of(ptr).is_null() {
            return false;
        }
        super::props::install_bag(ptr, bag);
    }
    super::shape::refresh_closure_shape(ptr);
    true
}

/// Birth the function bag with the final attributes as well as its values.
pub(crate) fn closure_define_first_props_with_attrs(
    ptr: usize,
    entries: &[(&str, f64)],
    attrs: &[u8],
) -> bool {
    if ptr == 0 || !is_closure_ptr(ptr) {
        return false;
    }
    if !unsafe { super::props::bag_born_with_attrs(ptr, entries, attrs) } {
        return false;
    }
    super::shape::refresh_closure_shape(ptr);
    true
}

/// Read an OWN dynamic property without any prototype/builtin fallback.
/// Used by `bind` to honor an `Object.defineProperty(fn, "length", …)`
/// override before falling back to the registered declared length.
pub fn closure_get_own_dynamic_prop(ptr: usize, prop: &str) -> Option<f64> {
    if ptr == 0 || !is_closure_ptr(ptr) {
        return None;
    }
    unsafe { super::props::bag_get(ptr, prop.as_bytes()) }
}

/// #3655: remove an OWN user dynamic property from a closure (used by
/// `delete fn.userProp`). Returns true if a property was actually removed.
/// Built-in synthesized slots (`name`/`length`/`prototype`) are handled by
/// `closure_mark_key_deleted` instead, since they have no stored value.
pub fn closure_delete_own_dynamic_prop(ptr: usize, prop: &str) -> bool {
    if ptr == 0 || !is_closure_ptr(ptr) {
        return false;
    }
    let removed = unsafe { super::props::bag_remove(ptr, prop) };
    super::shape::refresh_closure_shape(ptr);
    removed
}

/// Snapshot every dynamic property on a closure as `(name, value)` pairs in
/// ECMA-262 own-key order: integer indices ascending, then other strings in
/// property-creation order. Used by all function-object enumeration paths and
/// by `format_jsvalue` to emit `[Function: f] { ownProp: value }`. See #1203
/// and #9148.
pub fn closure_dynamic_props_snapshot(ptr: usize) -> Vec<(String, f64)> {
    if ptr == 0 || !is_closure_ptr(ptr) {
        return Vec::new();
    }
    unsafe { super::props::bag_snapshot(ptr) }
}

#[cfg(test)]
mod tests_1802 {
    use super::*;

    static SIDE_TABLE_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// Poison-tolerant acquisition: one test's assert failure must read as
    /// ONE failure, not cascade `PoisonError` panics into every sibling that
    /// serializes on this lock (#6965 — the observed second failure). The
    /// guarded data is `()`, so poison carries no corruption to tolerate.
    fn side_table_test_lock() -> std::sync::MutexGuard<'static, ()> {
        SIDE_TABLE_TEST_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    #[test]
    fn dyn_prop_get_ignores_non_closure_receivers() {
        // CLOSURE_PROPS is PROCESS-global; the gc test guards' state reset
        // (`test_clear_closure_side_tables`) clears it from parallel test
        // threads, wiping this test's parked entry mid-assertion. Serialize
        // against those guards, THEN against this module's own tests.
        let _global = crate::gc::global_side_table_test_lock();
        let _guard = side_table_test_lock();
        let obj = crate::object::js_object_alloc(0, 0) as usize;

        assert_eq!(
            closure_get_dynamic_prop(obj, "payload").to_bits(),
            crate::value::TAG_UNDEFINED,
            "ordinary objects must not enter closure-only Function.prototype fallback"
        );
    }

    /// #4740: `is_closure_ptr` must NOT dereference an address in the
    /// `[0x10000, HANDLE_BAND_MAX)` native-handle band. Web Fetch response handles
    /// (`0x40000+`), node:http / axios / fastify ids live there and are not
    /// real pointers — probing `*(ptr + 12)` for `CLOSURE_MAGIC` on one reads
    /// a tiny unmapped address (the reported `0x4000c`) and SIGSEGVs on the
    /// IC-miss property-lookup path. With the floor at `HANDLE_BAND_MAX` the probe is
    /// skipped and these return `false` without touching memory. Complements
    /// the #4739 own-field-probe integration repro with a direct unit assertion
    /// on the predicate's floor.
    #[test]
    fn small_handle_band_is_not_a_closure_ptr() {
        // These would have dereferenced 0x4000c / 0x40014 / 0xF000c under the
        // old 0x10000 floor; under the fix they short-circuit to false.
        for handle in [0x10000usize, 0x40000, 0x40008, 0x4_0000, 0xF_0000, 0xF_FFF8] {
            assert!(
                !is_closure_ptr(handle),
                "is_closure_ptr({handle:#x}) must be false (small-handle band) \
                 without dereferencing the handle as a pointer",
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn inaccessible_heap_range_word_is_rejected_before_shape_read() {
        use std::ptr;

        let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) as usize };
        let mapping = unsafe {
            libc::mmap(
                ptr::null_mut(),
                page,
                libc::PROT_NONE,
                libc::MAP_PRIVATE | libc::MAP_ANON,
                -1,
                0,
            )
        };
        assert_ne!(mapping, libc::MAP_FAILED, "mmap failed");
        struct Mapping(*mut libc::c_void, usize);
        impl Drop for Mapping {
            fn drop(&mut self) {
                unsafe { libc::munmap(self.0, self.1) };
            }
        }
        let _mapping = Mapping(mapping, page);
        // Payload begins immediately after the GC header, so the old
        // payload-minus-header probe and the +4 shape read both hit PROT_NONE.
        let ptr = mapping as usize + crate::gc::GC_HEADER_SIZE;
        assert!(crate::value::addr_class::is_above_handle_band(ptr));
        assert!(ptr.is_multiple_of(std::mem::align_of::<ClosureHeader>()));
        assert!(crate::value::addr_class::is_valid_obj_ptr(mapping.cast()));
        assert_eq!(
            crate::arena::classify_heap_generation(ptr),
            crate::arena::HeapGeneration::Unknown
        );
        assert!(unsafe { crate::value::addr_class::try_read_tracked_gc_header(ptr) }.is_none());

        assert!(!is_closure_ptr(ptr));
    }

    /// A managed cell's GC kind must outrank a +4 word that merely looks like
    /// a Function ShapeId (forged into an ErrorHeader's `error_kind` here).
    #[test]
    fn managed_error_with_a_function_shape_word_is_not_a_closure() {
        unsafe {
            let message = crate::string::js_string_from_bytes(b"survives".as_ptr(), 8);
            let error = crate::error::js_error_new_with_message(message);
            // GC_STORE_AUDIT(POINTER_FREE): writes the u32 magic constant into
            // an ErrorHeader's padding on purpose, so the assertion below proves
            // the GC kind outranks look-alike bytes. No heap pointer is stored,
            // so there is nothing for a barrier to track.
            let word = (error as *mut u8).add(super::super::CLOSURE_SHAPE_OFFSET) as *mut u32;
            let saved = word.read();
            word.write(
                super::super::shape::function_base_shape(
                    super::super::shape::FunctionProtoKind::Function,
                )
                .0,
            );

            assert!(!is_closure_ptr(error as usize));
            // GC_STORE_AUDIT(POINTER_FREE): restores the scalar error_kind word.
            word.write(saved);
            assert_eq!((*error).message, message);

            let key = crate::string::js_string_from_bytes(b"message".as_ptr(), 7);
            let value = crate::object::js_object_get_field_by_name(error.cast(), key);
            assert_eq!(
                value.bits() & crate::value::POINTER_MASK,
                message as usize as u64,
                "property lookup must reach Error handling, not the closure path",
            );
        }
    }
}

/// `header` carries `CAPTURES_THIS_FLAG`. An arrow never does: its captured
/// `this` is lexical, so codegen births it without the flag and no reader of
/// the flag asks whether the body is an arrow.
///
/// # Safety
/// `header` is a live closure cell.
#[inline(always)]
pub(crate) unsafe fn debug_assert_flagged_is_no_arrow(header: *const ClosureHeader) {
    debug_assert!(
        !crate::closure::closure_is_arrow(header),
        "an arrow was born with CAPTURES_THIS_FLAG"
    );
}

/// Does `header`'s body read `this` from its reserved last capture slot, so
/// that calling it with a receiver other than the one captured needs
/// [`clone_closure_rebind_this`]? When this is false the body binds `this`
/// from the call's receiver parameter (or lexically, or never reads it), and
/// a call through the closure ABI with the receiver as `this` is the whole
/// [[Call]].
///
/// # Safety
/// `header` passed `is_closure_ptr`.
#[inline]
pub(crate) unsafe fn closure_reads_this_from_capture(header: *const ClosureHeader) -> bool {
    let raw_count = (*header).capture_count;
    // No CAPTURES_THIS_FLAG: no rebind needed. An arrow is born without it
    // even when its last capture slot holds its lexical `this`: that slot must
    // NEVER be overwritten with a call-time receiver (proxy handler, getter
    // receiver, method-call object, ...) (#wall11).
    if raw_count & CAPTURES_THIS_FLAG == 0 {
        return false;
    }
    debug_assert_flagged_is_no_arrow(header);
    // Generator state-machine step closures (`next`/`return`/`throw`) capture
    // the generator BODY's `this` lexically — it is fixed at generator
    // creation and must NOT be re-bound by `.call`/method dispatch. The
    // `yield* gen` desugar calls `next.call(iter, v)`; rebinding here would
    // clobber the captured body-`this` with the iterator object. The flag is
    // stamped on the closure header (per-closure, no global table) by
    // `js_generator_attach_prototype` when it wires the generator instance.
    if raw_count & NO_THIS_REBIND_FLAG != 0 {
        return false;
    }
    real_capture_count(raw_count) != 0
}

/// Issue #450: clone an accessor closure (from `Object.defineProperty(obj, k, { get, set })`)
/// and patch its reserved `this` slot with `recv_box` (the NaN-boxed target object pointer).
///
/// The user's descriptor object literal's `{ get() {...}, set() {...} }` methods are codegen'd
/// with `captures_this: true` — at object-literal construction the codegen patches their
/// reserved `this` slot to point to the *descriptor* object. But spec says the getter/setter
/// runs with `this === obj` (the property access target, NOT the descriptor). So we clone
/// the closure once at defineProperty time and rebind `this` to `obj`. The original
/// descriptor closure is untouched (in case the user reuses it).
///
/// `closure_bits` is the NaN-boxed closure value (POINTER_TAG | ptr); `recv_box` is the
/// NaN-boxed target receiver (POINTER_TAG | obj). Returns the new closure as NaN-boxed bits,
/// or returns `closure_bits` unchanged if the input isn't a CAPTURES_THIS closure.
///
/// Reserved `this` slot index is `auto_captures.len()` per the codegen convention
/// (`crates/perry-codegen/src/expr.rs::lower_object_literal` and
/// `crates/perry-runtime/src/symbol.rs::js_object_set_symbol_method` — both use the LAST
/// capture slot, i.e. `real_count - 1`, as the `this` slot for `captures_this` closures).
pub(crate) fn clone_closure_rebind_this(closure_bits: u64, recv_box: f64) -> u64 {
    let tag = closure_bits & 0xFFFF_0000_0000_0000;
    if tag != 0x7FFD_0000_0000_0000 {
        return closure_bits;
    }
    let ptr = (closure_bits & 0x0000_FFFF_FFFF_FFFF) as usize;
    // Validate the payload is a real heap closure BEFORE any header read.
    // `is_closure_ptr` rejects the native/fetch/proxy small-handle band, any
    // address outside the platform heap range, misaligned pointers, AND
    // confirms CLOSURE_MAGIC — so a mis-boxed POINTER_TAG value (a fetch handle,
    // or an `i32 << 32` style value above the band) can't SIGSEGV the probe
    // (#4740, #wall2). This subsumes the old hand-rolled band + magic checks.
    if !is_closure_ptr(ptr) {
        return closure_bits;
    }
    unsafe {
        let header = ptr as *const ClosureHeader;
        if !closure_reads_this_from_capture(header) {
            return closure_bits;
        }
        let raw_count = (*header).capture_count;
        let count = real_capture_count(raw_count) as usize;
        // Allocate a fresh closure of the same body + capture_count (preserving the flag).
        let scope = crate::gc::RuntimeHandleScope::new();
        let closure_handle = scope.root_nanbox_u64(closure_bits);
        let recv_handle = scope.root_nanbox_f64(recv_box);
        let new_closure = js_closure_alloc((*header).info, raw_count);
        let source_bits = closure_handle.get_nanbox_u64();
        let source_ptr = (source_bits & 0x0000_FFFF_FFFF_FFFF) as usize;
        if !closure_kind_probe(source_ptr) {
            return source_bits;
        }
        let src_captures = closure_capture_slots_mut(source_ptr as *mut ClosureHeader);
        let dst_captures = closure_capture_slots_mut(new_closure);
        // Copy every capture verbatim, then overwrite the `this` slot (last) with recv_box.
        // GC_STORE_AUDIT(BARRIERED): rebound closure captures are followed by layout/barrier rebuild.
        for i in 0..count {
            *dst_captures.add(i) = *src_captures.add(i);
        }
        let this_slot = count - 1;
        // GC_STORE_AUDIT(BARRIERED): rebound this capture is included in the layout/barrier rebuild.
        *dst_captures.add(this_slot) = recv_handle.get_nanbox_f64().to_bits();
        rebuild_closure_layout_and_barriers(new_closure, count);
        let new_ptr = new_closure as u64;
        0x7FFD_0000_0000_0000 | (new_ptr & 0x0000_FFFF_FFFF_FFFF)
    }
}

#[cfg(test)]
mod differs_word_tests {
    use super::*;

    extern "C" fn empty_body(_closure: *const ClosureHeader, _this: crate::closure::JsThis) -> f64 {
        f64::from_bits(crate::value::TAG_UNDEFINED)
    }

    /// DESIGN_FR U3 option B: a closure carrying the "may differ" word is
    /// still a closure to every word pre-check, and no layout id names it.
    #[test]
    fn a_differs_word_keeps_the_closure_a_closure() {
        let _global = crate::gc::global_side_table_test_lock();
        let _no_move = crate::gc::GcSuppressScope::new();
        let c =
            crate::closure::js_closure_alloc(crate::fn_info!(empty_body, 0; with_declared(0)), 0);
        let word = unsafe { (c as *mut u8).add(super::super::CLOSURE_SHAPE_OFFSET) as *mut u32 };
        let family = unsafe { *word };
        assert!(
            perry_abi::is_function_family_word(family),
            "premise: {family:#x}"
        );
        let differs = perry_abi::function_differs_word(family);
        assert!(perry_abi::is_function_differs_word(differs));
        unsafe { *word = differs };
        assert!(
            is_closure_ptr(c as usize),
            "{differs:#x} must stay a closure word"
        );
        assert_eq!(
            crate::object::layout_desc::layout_id_of_word(differs),
            differs
        );
        assert!(!crate::object::shapes::is_site_matchable_layout_word(
            differs
        ));
        unsafe { *word = family };
    }
}
