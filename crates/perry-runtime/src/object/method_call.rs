//! A method call `recv.m(args)` (object model step 5, phase 2,
//! OBJECT_MODEL_2026-10-13.md §3.7): a [[Get]] of `m` and a call with `recv`
//! as `this`. Nothing here holds site state.
//!
//! The emitted site (perry-codegen `expr/method_site.rs`) asks the
//! unknown-receiver probe (`layout_probe.rs`) for the key, own then along the
//! prototype chain, and calls a plain function value it answers with the
//! receiver as `this` (`js_closure_call{N}`). Everything the probe declines
//! (an accessor, a Proxy, an exotic receiver, a primitive, a missing method)
//! and a value the site does not call itself takes [`js_method_call_slow`]:
//! the universal by-name dispatcher.
//!
//! A call whose arguments can observe WHEN the method is read (#11910,
//! ECMA-262 13.3.6.1) reads it first: [`js_method_lookup`] answers the
//! method value, or one of the by-name answers ([`METHOD_CALL_BY_NAME`],
//! [`METHOD_CALL_BY_NAME_DIRECT`]) for a receiver whose read nothing can
//! observe, and [`js_method_call_split`] makes the call after the arguments.
use crate::object::{BuiltinConstructorIdentity as Identity, ObjectHeader};

mod unborn;

/// "Dispatch by name after the arguments": no JS value has this pattern
/// (`TAG_HOLE`).
pub const METHOD_CALL_BY_NAME: u64 = crate::codegen_abi::METHOD_SITE_BY_NAME;
const _: () = assert!(METHOD_CALL_BY_NAME == crate::value::TAG_HOLE);
/// "Dispatch by name after the arguments, through the universal dispatcher".
pub const METHOD_CALL_BY_NAME_DIRECT: u64 = crate::codegen_abi::METHOD_SITE_BY_NAME_DIRECT;
const _: () = assert!(
    METHOD_CALL_BY_NAME_DIRECT & !0xFF == crate::value::TAG_HOLE & !0xFF
        && METHOD_CALL_BY_NAME_DIRECT != crate::value::TAG_HOLE
        && METHOD_CALL_BY_NAME_DIRECT != crate::value::TAG_TDZ
        && METHOD_CALL_BY_NAME_DIRECT > crate::value::TAG_TRUE
);
const METHOD_SITE_BY_NAME: u64 = METHOD_CALL_BY_NAME;
const METHOD_SITE_BY_NAME_DIRECT: u64 = METHOD_CALL_BY_NAME_DIRECT;

/// The emitted fused receiver test: a POINTER-tagged value whose payload is
/// above the native-handle band, i.e. a heap object.
#[inline(always)]
fn is_site_receiver(recv: f64) -> bool {
    const BIAS: u64 = crate::value::POINTER_TAG | perry_abi::RECEIVER_HANDLE_FLOOR as u64;
    const SPAN: u64 = (1u64 << 48) - perry_abi::RECEIVER_HANDLE_FLOOR as u64;
    recv.to_bits().wrapping_sub(BIAS) < SPAN
}

/// A method site's call whenever the site did not call the probe's answer
/// itself: the universal by-name dispatch. `key_bits` is the site's key atom
/// (the probe verify mode checks a held answer against it).
///
/// # Safety
/// `args_ptr` holds `argc` values.
#[unsafe(no_mangle)]
#[inline(never)]
pub unsafe extern "C-unwind" fn js_method_call_slow(
    site_id: u64,
    recv: f64,
    key_bits: u64,
    method_id: i64,
    args_ptr: *const f64,
    argc: usize,
) -> f64 {
    js_method_call_slow_text(
        site_id,
        recv,
        key_bits,
        method_id,
        args_ptr,
        argc,
        std::ptr::null(),
    )
}

crate::cteval!(dispatch);
/// [`js_method_call_slow`] for a call site that names its callee:
/// `callee_text` is null or a static NUL-terminated string the not-a-function
/// TypeError prints in place of the bare method name.
///
/// # Safety
/// As [`js_method_call_slow`].
#[unsafe(no_mangle)]
#[inline(never)]
pub unsafe extern "C-unwind" fn js_method_call_slow_text(
    site_id: u64,
    recv: f64,
    key_bits: u64,
    method_id: i64,
    args_ptr: *const f64,
    argc: usize,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    if is_site_receiver(recv) {
        let addr = (recv.to_bits() & crate::value::POINTER_MASK) as usize;
        super::layout_probe::verify::check(addr, key_bits);
        // Diagnostics: explain a probe decline (not a value the site chose
        // not to call itself).
        if super::layout_probe::diag_enabled()
            && crate::value::is_heap_string_bits(key_bits)
            && super::layout_probe::perry_probe_get_value(
                super::shapes::ordinary_dir_addr(),
                recv.to_bits(),
                key_bits,
                crate::object::key_bytes_hash(
                    crate::string::string_data(
                        (key_bits & crate::value::POINTER_MASK) as *const crate::StringHeader,
                    ),
                    (*((key_bits & crate::value::POINTER_MASK) as *const crate::StringHeader))
                        .byte_len as usize,
                ),
            )
            .to_bits()
                == crate::value::TAG_HOLE
        {
            super::layout_probe::diag_explain(
                addr as i64,
                (key_bits & crate::value::POINTER_MASK) as *const crate::StringHeader,
            );
        }
        if let Some(h) = crate::value::addr_class::try_read_gc_header(addr)
            && crate::gc_type_is_object!(h.obj_type)
            && crate::native_class_ids::is_native_payload_class_id(
                (*(addr as *const ObjectHeader)).class_id,
            )
        {
            let mut scratch = [0u8; crate::value::SHORT_STRING_MAX_LEN];
            if let Some(name_ref) =
                crate::string::perry_string_ref_from_dispatch_id(method_id, &mut scratch)
            {
                let name = std::slice::from_raw_parts(name_ref.ptr, name_ref.len);
                if let Some(result) = crate::native_payload::try_payload_method_fast_dispatch(
                    recv, name, args_ptr, argc,
                ) {
                    return result;
                }
            }
        }
    }
    let unborn = super::layout_probe::family_of(recv)
        .filter(|&family| super::layout_probe::family_prototype(family, false) == 0);
    let result = crate::typed_feedback::guards::native_call_method_at_site_by_id(
        site_id,
        recv,
        method_id,
        args_ptr,
        argc,
        callee_text,
    );
    match unborn {
        Some(family) => birth_after(result, family),
        None => result,
    }
}

/// The calls that the dispatcher answers for want of a prototype before one is
/// born. The birth of `%Array.prototype%` or `%String.prototype%`, which define
/// their methods one by one, takes as long as some two thousand such calls: a
/// program that makes a few keeps the dispatcher.
const CALLS_BEFORE_BIRTH: u32 = 1024;

crate::perry_thread_local! {
    static CALLS_WITHOUT_PROTOTYPE: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// Counts a call that the dispatcher answered with `result` because `family`'s
/// prototype is not born, and births it when such calls go on: the probe then
/// finds the methods of the values that follow.
#[cold]
#[inline(never)]
fn birth_after(result: f64, family: super::builtin_proto::BuiltinProto) -> f64 {
    let calls = CALLS_WITHOUT_PROTOTYPE.with(|calls| {
        let count = calls.get().saturating_add(1);
        calls.set(count);
        count
    });
    if calls < CALLS_BEFORE_BIRTH {
        return result;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let result = scope.root_nanbox_f64(result);
    super::layout_probe::family_prototype(family, true);
    result.get_nanbox_f64()
}

crate::cteval!(dispatch);
/// The lookup half of a split method call (#11910): the probe's answer for
/// an ordinary receiver when it is a function value, else the one [[Get]]
/// that can run code now (a getter, a Proxy trap, a nullish receiver's
/// TypeError), or a by-name answer when nothing can observe the read.
///
/// # Safety
/// `dir` is this agent's ordinary directory or `PERRY_EMPTY_SHAPE_DIR`;
/// `key_bits`/`hash` are the site's key atom and its hash.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_method_lookup(
    dir: *const u8,
    recv: f64,
    key_bits: u64,
    hash: u64,
    method_id: i64,
) -> f64 {
    if is_site_receiver(recv) {
        let biased =
            (recv.to_bits() & crate::value::POINTER_MASK) - perry_abi::RECEIVER_HANDLE_FLOOR as u64;
        let obj = ((recv.to_bits() & crate::value::POINTER_MASK) as usize) as *const ObjectHeader;
        if super::layout_desc::methods::may_have_methods((*obj).parent_class_id) {
            let family = super::layout_desc::methods::perry_probe_family_method(
                dir,
                biased as i64,
                key_bits,
                hash,
                u32::MAX,
            );
            if family != 0 {
                return f64::from_bits(crate::value::POINTER_TAG | family as u64);
            }
        }
        let v = super::layout_probe::perry_probe_get_value(dir, recv.to_bits(), key_bits, hash);
        let vb = v.to_bits();
        if vb != crate::value::TAG_HOLE
            && vb & !crate::value::POINTER_MASK == crate::value::POINTER_TAG
            && crate::closure::is_closure_ptr((vb & crate::value::POINTER_MASK) as usize)
        {
            return v;
        }
        super::layout_probe::verify::check(
            (recv.to_bits() & crate::value::POINTER_MASK) as usize,
            key_bits,
        );
    }
    prepare(recv, method_id)
}

/// The lookup half of a method call that has no method site (a computed key,
/// a Proxy receiver, a patched builtin name, the spread forms): `id` is a
/// static dispatch id or a key value. See [`prepare`].
///
/// # Safety
/// `id` is a dispatch id or a NaN-boxed key.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_method_prepare(recv: f64, id: i64) -> f64 {
    let answer = builtin_before_arguments(prepare(recv, id), recv, id);
    // The by-name half of a site that gives the key as a value looks the
    // method up again.
    if answer.to_bits() == METHOD_SITE_BY_NAME_DIRECT
        && crate::value::JSValue::from_bits(id as u64).is_any_string()
        && cell_kind(recv)
    {
        let mut scratch = [0u8; crate::value::SHORT_STRING_MAX_LEN];
        if let Some(name) = crate::string::perry_string_ref_from_dispatch_id(id, &mut scratch) {
            let method = spec_get(recv, std::slice::from_raw_parts(name.ptr, name.len));
            if member_value_is_callable(method) {
                return method;
            }
        }
    }
    answer
}

/// Is `recv` a native cell: an array, a buffer, a collection, not an ordinary
/// object, a function or a Proxy?
unsafe fn cell_kind(recv: f64) -> bool {
    crate::value::addr_class::pointer_value_header(recv.to_bits())
        .is_some_and(|header| is_cell_type(header.obj_type))
}

const _: () = assert!(crate::gc::GC_TYPE_DATE_CELL == crate::codegen_abi::GC_TYPE_DATE_CELL);

fn is_cell_type(obj_type: u8) -> bool {
    crate::gc_type_is_not_object!(obj_type)
        && obj_type != crate::gc::GC_TYPE_CLOSURE
        && obj_type != crate::gc::GC_TYPE_PROXY
}

/// A lookup's answer for a site whose by-name call half looks the method up
/// again after the arguments: the builtin of a typed array on its declared
/// chain is handed over as the function it is, so that an argument that
/// replaces the method does not change which function runs.
///
/// # Safety
/// `answer` is what [`prepare`] just answered for `recv` and `method_id`.
#[inline]
pub(super) unsafe fn builtin_before_arguments(answer: f64, recv: f64, method_id: i64) -> f64 {
    if answer.to_bits() != METHOD_SITE_BY_NAME_DIRECT {
        return answer;
    }
    super::typed_array_chain::written::declared_builtin_value(recv, method_id).unwrap_or(answer)
}

/// [`js_method_lookup`] past the probe: the method value to call after the
/// arguments, or one of the by-name answers when the read cannot be observed
/// and the receiver keeps its by-name dispatch after the arguments:
///
/// * an ordinary object performs its one [[Get]] here (any getter or trap on
///   its chain runs now) and hands back a plain closure as the value, so an
///   argument that reassigns `o.m` cannot change which function runs; any
///   other value is called by name unless the read ran code, in which case
///   the value itself is returned;
/// * a native cell (a collection, an array, a buffer) has its methods
///   answered by name; the one read the dispatcher performs that can run
///   code is the receiver's OWN accessor, which is answered here. A typed
///   array or Buffer whose prototype chain is written, or which holds the name
///   itself, has its one [[Get]] here
///   (`typed_array_chain::written::lookup_before_arguments`);
/// * a primitive's chain is its wrapper prototype and `Object.prototype`:
///   their shapes say whether either holds the key as an accessor.
#[inline(never)]
unsafe fn prepare(recv: f64, method_id: i64) -> f64 {
    let direct = f64::from_bits(METHOD_SITE_BY_NAME_DIRECT);
    let bits = recv.to_bits();
    let nullish = bits == crate::value::TAG_UNDEFINED || bits == crate::value::TAG_NULL;
    // A native id (Web Fetch) is an object receiver with no header, and a
    // Proxy's header names no own storage: both take the full walk below.
    let is_pointer = bits & !crate::value::POINTER_MASK == crate::value::POINTER_TAG
        || bits & crate::value::TAG_MASK == crate::value::HANDLE_TAG;
    let addr = (bits & crate::value::POINTER_MASK) as usize;
    // One header read classifies a heap receiver; only an ordinary object
    // or a function object needs more than the accessor facts below.
    let header = crate::value::addr_class::pointer_value_header(bits);
    // A pre-growth alias the program still holds (an array's forwarding
    // stub) is answered from the live head: growth carried the descriptor
    // bit to its header and re-keyed the array's own properties to it.
    let (header, addr) = match header {
        Some(h)
            if h.gc_flags & crate::gc::GC_FLAG_FORWARDED != 0
                && crate::gc_type_is_array!(h.obj_type) =>
        {
            let live =
                crate::array::clean_arr_ptr(addr as *const crate::array::ArrayHeader) as usize;
            if live != 0 && live != addr {
                (crate::value::addr_class::try_read_gc_header(live), live)
            } else {
                (Some(h), addr)
            }
        }
        h => (h, addr),
    };
    let kind = header.map(|h| {
        if h.gc_flags & crate::gc::GC_FLAG_FORWARDED != 0 {
            u8::MAX
        } else {
            h.obj_type
        }
    });
    let cell = kind.is_some_and(|t| t != u8::MAX && is_cell_type(t));
    let mut scratch = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    let Some(name_ref) = crate::string::perry_string_ref_from_dispatch_id(method_id, &mut scratch)
    else {
        return prepare_value_key(recv, f64::from_bits(method_id as u64));
    };
    let name = std::slice::from_raw_parts(name_ref.ptr, name_ref.len);
    if !is_pointer {
        return if nullish || primitive_chain_has_accessor(recv, name) {
            spec_get(recv, name)
        } else {
            direct
        };
    }
    match kind {
        Some(crate::gc::GC_TYPE_OBJECT) => prepare_ordinary(recv, addr, name),
        // A function method is read before its arguments can change it.
        Some(crate::gc::GC_TYPE_CLOSURE) => spec_get(recv, name),
        // No such cell holds a name or a chain of its own, and no builtin
        // prototype was written. An array answers from its own header, a byte
        // cell from its bag, and a Symbol has the accessor `description`.
        Some(t)
            if cell
                && crate::gc_type_is_not_array!(t)
                && t != crate::gc::GC_TYPE_SYMBOL
                && !crate::gc::is_byte_family_type(t)
                && !super::own_override::cells_may_hold_names() =>
        {
            direct
        }
        _ if cell => {
            // An array owns properties beyond its elements only in its named
            // layout (`ArrayHeader.named`, carried by growth; a pre-growth
            // alias was resolved to the live head above).
            let own = if kind == Some(crate::gc_array_type_pat!())
                && !crate::array::array_has_named_properties_resolved(
                    addr as *const crate::array::ArrayHeader,
                ) {
                None
            } else {
                own_getter_value(addr, recv, name)
            };
            use super::typed_array_chain::written::{Lookup, lookup_before_arguments};
            match own {
                Some(value) => value,
                None if let Some(lookup) = lookup_before_arguments(recv, name) => match lookup {
                    Lookup::Method(method) => method,
                    Lookup::Declared => direct,
                },
                None if cell_chain_has_accessor(recv, kind, name) => spec_get(recv, name),
                None if cell_may_hold_names(recv) => own_method_of_cell(recv, name),
                None => direct,
            }
        }
        // A Proxy, a native handle or a forwarded alias: the full walk (rare).
        _ => {
            if lookup_is_observable(recv, name) {
                spec_get(recv, name)
            } else if has_native_payload(recv) {
                own_method_of_cell(recv, name)
            } else {
                direct
            }
        }
    }
}

/// The key half of a computed-key method call whose method is read before
/// its arguments (`recv[key](args)`, #11910). GetValue (ECMA-262 6.2.5.5)
/// throws for a nullish receiver BEFORE it performs ToPropertyKey, and both
/// come before the [[Get]] and the arguments (13.3.6.1). A string, a Symbol
/// and a Number are answered as they are (converting a Number runs no code,
/// and the dispatcher keeps its element read for it); any other key is
/// converted here, once: [`js_method_prepare`] and the by-name dispatch after
/// the arguments both take this answer, so a key's `Symbol.toPrimitive` or
/// `toString` never runs a second time.
///
/// # Safety
/// `recv` and `key` are JS values.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_method_key(recv: f64, key: f64) -> f64 {
    let bits = recv.to_bits();
    if bits == crate::value::TAG_UNDEFINED || bits == crate::value::TAG_NULL {
        throw_nullish_key(bits == crate::value::TAG_NULL, key);
    }
    let k = crate::value::JSValue::from_bits(key.to_bits());
    if k.is_any_string() || k.is_number() || crate::symbol::js_is_symbol(key) != 0 {
        return key;
    }
    crate::object::js_to_property_key(key)
}

/// A nullish receiver's TypeError for a key that is not converted first
/// (V8's wording: `#<Object>` for an object key, no conversion runs).
unsafe fn throw_nullish_key(is_null: bool, key: f64) -> ! {
    let k = crate::value::JSValue::from_bits(key.to_bits());
    let text: *const crate::StringHeader = if crate::symbol::js_is_symbol(key) != 0 {
        crate::symbol::js_symbol_to_string(key) as *const crate::StringHeader
    } else if k.is_any_string() || !k.is_pointer() {
        crate::value::js_jsvalue_to_string(key)
    } else {
        std::ptr::null()
    };
    let (ptr, len) = if text.is_null() {
        (b"#<Object>".as_ptr(), 9)
    } else {
        (crate::string::string_data(text), (*text).byte_len as usize)
    };
    crate::error::js_throw_type_error_property_access(is_null as u32, ptr, len)
}

/// [`prepare`] for a key that is a JS value but not a string: a Symbol or a
/// Number ([`js_method_key`] converted any other key). Its [[Get]] runs here,
/// before the arguments, and the value it answers is called after them, so
/// an argument that reassigns `recv[key]` cannot change which function runs.
/// The by-name dispatch after the arguments keeps only what it reaches with
/// no [[Get]] and no program code: a primitive receiver's methods,
/// `arguments[Symbol.iterator]` and a numerically named class method (by the
/// string path, as for `recv["3"](...)`).
unsafe fn prepare_value_key(recv: f64, key: f64) -> f64 {
    let direct = f64::from_bits(METHOD_SITE_BY_NAME_DIRECT);
    let bits = recv.to_bits();
    if bits == crate::value::TAG_UNDEFINED || bits == crate::value::TAG_NULL {
        throw_nullish_key(bits == crate::value::TAG_NULL, key);
    }
    let proxy = crate::proxy_hooks::proxy_is_proxy(recv) != 0;
    let object = proxy
        || bits & !crate::value::POINTER_MASK == crate::value::POINTER_TAG
        || bits & crate::value::TAG_MASK == crate::value::HANDLE_TAG;
    if !object || crate::symbol::js_is_symbol(recv) != 0 {
        return direct;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let recv_h = scope.root_nanbox_f64(recv);
    let key_h = scope.root_nanbox_f64(key);
    let not_a_value = |v: f64| {
        let b = v.to_bits();
        if b == METHOD_SITE_BY_NAME || b == METHOD_SITE_BY_NAME_DIRECT {
            f64::from_bits(crate::value::TAG_UNDEFINED)
        } else {
            v
        }
    };
    if crate::symbol::js_is_symbol(key) != 0 {
        // A Proxy's get trap, an accessor's getter: the full [[Get]].
        let value = not_a_value(crate::symbol::js_object_get_symbol_property(recv, key));
        if value.to_bits() == crate::value::TAG_UNDEFINED && !proxy {
            let recv = recv_h.get_nanbox_f64();
            let obj = (recv.to_bits() & crate::value::POINTER_MASK) as *const ObjectHeader;
            if recv.to_bits() & !crate::value::POINTER_MASK == crate::value::POINTER_TAG
                && !obj.is_null()
                && crate::object::is_arguments_object(obj)
                && is_iterator_symbol(key_h.get_nanbox_f64())
            {
                return direct;
            }
        }
        return value;
    }
    let raw = key;
    if !proxy && !raw.is_nan() {
        let receiver = crate::value::addr_class::number_receiver_for_dispatch(recv);
        let field = not_a_value(crate::object::js_object_get_index_polymorphic(
            receiver.to_bits() as i64,
            raw,
        ));
        let fb = field.to_bits();
        if fb != crate::value::TAG_UNDEFINED && fb != crate::value::TAG_NULL {
            return field;
        }
        // An array's element read is its whole [[Get]]: calling the missing
        // element throws after the arguments.
        let recv = recv_h.get_nanbox_f64();
        let rb = recv.to_bits();
        if rb & !crate::value::POINTER_MASK == crate::value::POINTER_TAG
            && crate::value::addr_class::try_read_gc_header(
                (rb & crate::value::POINTER_MASK) as usize,
            )
            .is_some_and(|h| crate::gc_type_is_array!(h.obj_type))
        {
            return field;
        }
        if index_read_ran_code(recv, key_h.get_nanbox_f64()) {
            return field;
        }
    }
    // A Proxy (its trap gets the key's string) or a key the element read did
    // not answer: the string path, as for `recv["1.5"](...)`.
    let property_key =
        scope.root_nanbox_f64(crate::object::js_to_property_key(key_h.get_nanbox_f64()));
    prepare(
        recv_h.get_nanbox_f64(),
        property_key.get_nanbox_f64().to_bits() as i64,
    )
}

/// Did the element read of the Number `key` on `recv` run a getter or a trap?
/// Its answer is then the member's value, a nullish one included: the string
/// path would run that code a second time.
pub(crate) unsafe fn index_read_ran_code(recv: f64, key: f64) -> bool {
    let scope = crate::gc::RuntimeHandleScope::new();
    let recv = scope.root_nanbox_f64(recv);
    let name = crate::value::JSValue::from_bits(crate::object::js_to_property_key(key).to_bits());
    let mut scratch = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    crate::string::js_string_key_bytes(name, &mut scratch)
        .is_some_and(|name| member_read_runs_code(recv.get_nanbox_f64(), name))
}

/// The program code a member call's [[Get]] can run.
pub(crate) enum ReadCode {
    /// The receiver's own getter: the lookup ends there (ECMA-262 10.1.8.1),
    /// so its call is the whole [[Get]]. Valid until the next allocation.
    OwnGetter(*const crate::closure::ClosureHeader),
    /// A getter or a trap further up, or an own accessor without a getter.
    Chain,
}

/// Can the [[Get]] of a member call's `name` on `recv` run program code (a
/// getter, a Proxy trap)? The by-name dispatcher asks this for a call that had
/// no lookup of its own ([`js_method_lookup`]): such a read is performed once
/// ([`member_read_value`]) and its value is what the call calls, `undefined`
/// included (ECMA-262 13.3.6.1). A nullish receiver keeps the dispatcher's own
/// TypeError.
pub(crate) unsafe fn member_read_code(recv: f64, name: &[u8]) -> Option<ReadCode> {
    let bits = recv.to_bits();
    if bits == crate::value::TAG_UNDEFINED || bits == crate::value::TAG_NULL {
        return None;
    }
    if bits & !crate::value::POINTER_MASK != crate::value::POINTER_TAG
        && bits & crate::value::TAG_MASK != crate::value::HANDLE_TAG
    {
        return primitive_chain_has_accessor(recv, name).then_some(ReadCode::Chain);
    }
    match crate::value::addr_class::pointer_value_header(bits) {
        Some(h)
            if h.gc_flags & crate::gc::GC_FLAG_FORWARDED == 0
                && crate::gc_type_is_not_object!(h.obj_type)
                && h.obj_type != crate::gc::GC_TYPE_CLOSURE
                && h.obj_type != crate::gc::GC_TYPE_PROXY =>
        {
            let addr = addr_of(recv);
            let owns_names = h.obj_type != crate::gc_array_type_pat!()
                || crate::array::array_has_named_properties_resolved(
                    addr as *const crate::array::ArrayHeader,
                );
            if owns_names
                && let Some(acc) =
                    super::descriptor_state::get_accessor_descriptor_bytes(addr, name)
            {
                return Some(own_accessor_code(&acc));
            }
            cell_chain_has_accessor(recv, Some(h.obj_type), name).then_some(ReadCode::Chain)
        }
        _ => chain_read_code(recv, name),
    }
}

/// [`member_read_code`] as a question.
pub(crate) unsafe fn member_read_runs_code(recv: f64, name: &[u8]) -> bool {
    member_read_code(recv, name).is_some()
}

fn own_accessor_code(acc: &super::AccessorDescriptor) -> ReadCode {
    let getter = (acc.get & crate::value::POINTER_MASK) as *const crate::closure::ClosureHeader;
    if getter.is_null() {
        ReadCode::Chain
    } else {
        ReadCode::OwnGetter(getter)
    }
}

/// The one [[Get]] of a member call whose read runs `code`
/// ([`member_read_code`], asked just before).
pub(crate) unsafe fn member_read_value(recv: f64, name: &[u8], code: ReadCode) -> f64 {
    match code {
        ReadCode::OwnGetter(getter) => {
            crate::closure::js_closure_call0(getter, crate::closure::JsThis::from_f64(recv))
        }
        ReadCode::Chain => spec_get(recv, name),
    }
}

/// IsCallable of a member's value for the call that follows its [[Get]]
/// (13.3.6.2 step 4). `%Function.prototype%` and a class object keep the value
/// call's own arms (the class throws its own TypeError).
pub(crate) unsafe fn member_value_is_callable(value: f64) -> bool {
    let bits = value.to_bits();
    if bits == 0 || bits == crate::value::TAG_UNDEFINED || bits == crate::value::TAG_NULL {
        return false;
    }
    if crate::closure::is_primitive_never_callable(bits) {
        return false;
    }
    bits & !crate::value::POINTER_MASK != crate::value::POINTER_TAG
        || super::value_is_callable(value)
        || callable_without_function_header(value)
}

unsafe fn callable_without_function_header(value: f64) -> bool {
    #[cfg(any(test, all(target_os = "wasi", target_env = "p1")))]
    if crate::web_ffi::members::is_function(value) {
        return true;
    }
    crate::proxy_hooks::proxy_wraps_callable(value)
        || super::is_function_prototype_object_value(value)
        || super::is_class_object_value(value)
}

/// Is `key` the well-known `Symbol.iterator`?
unsafe fn is_iterator_symbol(key: f64) -> bool {
    let wk = crate::symbol::well_known_symbol("iterator");
    !wk.is_null() && {
        let wk_f64 = f64::from_bits(crate::value::JSValue::pointer(wk as *const u8).bits());
        crate::symbol::sym_key_from_f64(key) == crate::symbol::sym_key_from_f64(wk_f64)
    }
}

/// The call half of a split method call: `value` is what
/// [`js_method_lookup`] returned. Either by-name answer dispatches through
/// the universal dispatcher; any other value is the method itself, called
/// with `recv` as `this`.
///
/// # Safety
/// `args_ptr` holds `argc` values.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_method_call_split(
    value: f64,
    site_id: u64,
    recv: f64,
    method_id: i64,
    args_ptr: *const f64,
    argc: usize,
) -> f64 {
    js_method_call_split_text(
        value,
        site_id,
        recv,
        method_id,
        args_ptr,
        argc,
        std::ptr::null(),
    )
}

crate::cteval!(dispatch);
/// [`js_method_call_split`] for a call site that names its callee:
/// `callee_text` is null or a static NUL-terminated string the not-a-function
/// TypeError prints in place of the bare method name.
///
/// # Safety
/// As [`js_method_call_split`].
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_method_call_split_text(
    value: f64,
    site_id: u64,
    recv: f64,
    method_id: i64,
    args_ptr: *const f64,
    argc: usize,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    match value.to_bits() {
        by_name @ (METHOD_SITE_BY_NAME | METHOD_SITE_BY_NAME_DIRECT) => {
            let args = if argc == 0 {
                &[][..]
            } else {
                std::slice::from_raw_parts(args_ptr, argc)
            };
            if let Some(result) = call_replaced_method(recv, method_id, args, callee_text) {
                return result;
            }
            if by_name == METHOD_SITE_BY_NAME_DIRECT
                && let Some(result) = super::typed_array_chain::written::looked_up_builtin_call(
                    recv, method_id, args_ptr, argc,
                )
            {
                return result;
            }
            crate::typed_feedback::guards::native_call_method_at_site_by_id(
                site_id,
                recv,
                method_id,
                args_ptr,
                argc,
                callee_text,
            )
        }
        _ => js_method_call_value_text(value, recv, args_ptr, argc, callee_text),
    }
}

/// [`js_method_call_value`] for a call site that names its callee:
/// `callee_text` is null or a static NUL-terminated string the not-a-function
/// TypeError prints.
///
/// # Safety
/// As [`js_method_call_value`].
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_method_call_value_text(
    value: f64,
    recv: f64,
    args_ptr: *const f64,
    argc: usize,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    match value.to_bits() {
        // Without a text, `js_method_call_value` keeps the untexted entry's message.
        crate::value::TAG_UNDEFINED | crate::value::TAG_NULL | 0 if !callee_text.is_null() => {
            crate::closure::throw_not_callable_named(callee_text)
        }
        // A primitive the read answered (`Object.name` is a string) is not
        // callable either (13.3.6.2 step 4): the site's text names it.
        bits if !callee_text.is_null() && crate::closure::is_primitive_never_callable(bits) => {
            crate::closure::throw_not_callable_named(callee_text)
        }
        _ => {
            if !callee_text.is_null() {
                throw_unless_object_callable(value, callee_text);
            }
            js_method_call_value(value, recv, args_ptr, argc)
        }
    }
}

/// An object, an array, a Symbol or a Proxy of no function is not callable
/// (ECMA-262 7.2.3): the site's text names it. A function value leaves on its
/// header word; `%Function.prototype%` and a class object keep the value
/// call's own arms.
#[inline(always)]
pub(crate) unsafe fn throw_unless_object_callable(
    value: f64,
    callee_text: *const std::ffi::c_char,
) {
    if value.to_bits() & !crate::value::POINTER_MASK == crate::value::POINTER_TAG
        && !super::value_is_callable(value)
    {
        throw_unless_other_callable(value, callee_text);
    }
}

#[cold]
#[inline(never)]
unsafe fn throw_unless_other_callable(value: f64, callee_text: *const std::ffi::c_char) {
    if !callable_without_function_header(value) {
        crate::closure::throw_not_callable_named(callee_text);
    }
}

/// Does a native cell's chain hold `name` as an accessor the dispatcher would
/// run? An array's chain is `Array.prototype` (whose shape pins its own
/// [[Prototype]]) and `Object.prototype`, unless some array has had its
/// prototype replaced; any other cell kind is answered for `Object.prototype`
/// and, only when that holds the key as an accessor or the cell has a
/// [[Prototype]] of its own, by the full walk.
unsafe fn cell_chain_has_accessor(recv: f64, kind: Option<u8>, name: &[u8]) -> bool {
    let object = crate::array::object_prototype_addr_if_resolved();
    // A Symbol's chain starts at `Symbol.prototype`.
    if kind == Some(crate::gc::GC_TYPE_SYMBOL) {
        // `description` is the unborn one's accessor: its read settles it.
        if name != b"description" && unborn::is_unborn(Identity::Symbol) {
            return past_unborn_family_has_accessor(recv, object, name);
        }
        return lookup_is_observable(recv, name);
    }
    if object == 0 {
        let own_chain = if kind == Some(crate::gc_array_type_pat!()) {
            super::prototype_chain::array_static_proto_recorded()
        } else {
            super::prototype_chain::object_static_prototype(addr_of(recv)).is_some()
        };
        return (own_chain || !unborn_builtin_chain_lacks_accessor(name))
            && lookup_is_observable(recv, name);
    }
    if kind == Some(crate::gc_array_type_pat!()) {
        // An array whose [[Prototype]] was replaced sets the process latch.
        if super::prototype_chain::array_static_proto_recorded() {
            return lookup_is_observable(recv, name);
        }
        let array = crate::array::array_prototype_addr_if_resolved();
        if array == 0 {
            return past_unborn_family_has_accessor(recv, object, name);
        }
        return match builtin_prototype_has_accessor(array, object, name) {
            Some(held) => {
                held || super::key_attrs::object_key_is_accessor(
                    object as *const ObjectHeader,
                    name,
                )
            }
            None => lookup_is_observable(recv, name),
        };
    }
    // A cell with a [[Prototype]] of its own has a chain of its own.
    (super::key_attrs::object_key_is_accessor(object as *const ObjectHeader, name)
        || super::prototype_chain::object_static_prototype(addr_of(recv)).is_some())
        && lookup_is_observable(recv, name)
}

/// Is `name` no accessor of a builtin prototype chain because the realm's
/// `%Object.prototype%` is unborn? Every builtin prototype is born after it
/// (its [[Prototype]]), so none of them has been written, and
/// `%Object.prototype%`'s one accessor is `__proto__`. The walk would birth
/// the chain only to say so, and a birth can collect.
fn unborn_builtin_chain_lacks_accessor(name: &[u8]) -> bool {
    super::OBJECT_INTRINSIC_PTR.load(std::sync::atomic::Ordering::Acquire) == 0
        && name != b"__proto__"
}

/// The answer for `recv` whose builtin prototype is unborn, so unwritten
/// (`object` is `%Object.prototype%`, 0 while unborn too): an accessor there
/// ends the lookup unless the unborn prototype declares the name, which the full walk
/// (its [[Get]] births the prototype next) settles.
unsafe fn past_unborn_family_has_accessor(recv: f64, object: usize, name: &[u8]) -> bool {
    let inherited = if object == 0 {
        !unborn_builtin_chain_lacks_accessor(name)
    } else {
        super::key_attrs::object_key_is_accessor(object as *const ObjectHeader, name)
    };
    inherited && lookup_is_observable(recv, name)
}

/// Does the builtin prototype `proto` (`Array.prototype`, a primitive's
/// wrapper prototype, `%Function.prototype%`) hold `name` as an accessor,
/// given that its own [[Prototype]] is the realm's `Object.prototype`
/// (`object`)? `None` when that link is not known (the caller walks):
///
/// * an ordinary object answers from its shape: the link it pins is the realm
///   default, or a recorded link naming `object`, and its key summary holds
///   the accessor bit;
/// * an array exotic (`Array.prototype` is one) inherits the realm default
///   unless the array-prototype latch is set (checked by the caller); its
///   named-property holder shape answers whether `name` is an accessor.
unsafe fn builtin_prototype_has_accessor(proto: usize, object: usize, name: &[u8]) -> Option<bool> {
    if proto == 0 {
        return None;
    }
    match crate::value::addr_class::try_read_gc_header(proto) {
        Some(h) if h.gc_flags & crate::gc::GC_FLAG_FORWARDED != 0 => None,
        Some(h) if crate::gc_type_is_object!(h.obj_type) => {
            let p = proto as *const ObjectHeader;
            let linked = match super::method_site::read_holder::admitted_proto_id(p) {
                Some(super::shapes::PROTO_ID_DEFAULT) => true,
                Some(_) => {
                    let (_, word) = super::method_site::read_holder::stated_link(p);
                    word & !crate::value::POINTER_MASK == crate::value::POINTER_TAG
                        && (word & crate::value::POINTER_MASK) as usize == object
                }
                None => false,
            };
            linked.then(|| super::key_attrs::object_key_is_accessor(p, name))
        }
        Some(h)
            if crate::gc_type_is_array!(h.obj_type)
                && !super::prototype_chain::array_static_proto_recorded() =>
        {
            Some(super::descriptor_state::owner_key_is_accessor(proto, name))
        }
        _ => None,
    }
}

/// [`prepare`] for a heap object whose header says object.
unsafe fn prepare_ordinary(recv: f64, addr: usize, name: &[u8]) -> f64 {
    let by_name = f64::from_bits(METHOD_SITE_BY_NAME);
    // Namespace objects, class objects, dictionaries and other exotic readers
    // keep their dispatcher; only an observable read is performed here.
    if !plain_ordinary(addr) {
        let held = lists_own_keys(addr) && own_data_key(addr as *const ObjectHeader, name);
        return if held || lookup_is_observable(recv, name) {
            spec_get(recv, name)
        } else if has_native_payload(recv) {
            own_method_of_cell(recv, name)
        } else {
            by_name
        };
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let recv_h = scope.root_nanbox_f64(recv);
    // The one [[Get]]: a getter or a Proxy trap on the chain runs here,
    // before the arguments.
    let value = spec_get(recv_h.get_nanbox_f64(), name);
    let vb = value.to_bits();
    if vb & !crate::value::POINTER_MASK == crate::value::POINTER_TAG
        && crate::closure::is_closure_ptr((vb & crate::value::POINTER_MASK) as usize)
    {
        return value;
    }
    // An own data property is the method that was read, callable or not.
    let recv = recv_h.get_nanbox_f64();
    let obj = addr_of(recv) as *const ObjectHeader;
    // A classless ordinary record has no virtual class methods. Its [[Get]]
    // above is the selected value, including undefined after a delete and a
    // non-callable own primitive. Preserve it through the arguments so the
    // value-call path raises TypeError instead of trying name dispatch again.
    if (*obj).class_id == 0 {
        return value;
    }
    if own_data_key(obj, name) {
        return value;
    }
    // Anything else (an inherited intrinsic, a missing method) is answered
    // by name after the arguments, with the dispatcher's own TypeError for a
    // missing one. That re-reads the key, so a read that ran code keeps the
    // value it produced. So does a weak collection: its by-name answer stands
    // for the builtin.
    if lookup_is_observable(recv, name) || crate::object::weak_wrapper_class_id(recv).is_some() {
        value
    } else {
        by_name
    }
}

/// A heap object whose own keys and attributes its layout (or its overflow)
/// states: not a namespace, class object, `Object.prototype`, URL, element
/// store or other exotic reader, which keep their dispatcher.
unsafe fn plain_ordinary(addr: usize) -> bool {
    if !lists_own_keys(addr) {
        return false;
    }
    let obj = addr as *mut ObjectHeader;
    let obj_type = (*crate::gc::header_from_trusted_user_ptr(obj.cast())).obj_type;
    let meta = crate::meta_read!(crate::meta_obj_from_type!(obj, obj_type));
    meta.is_null()
        || ((*meta).elements == 0
            && (*meta).flags & super::OBJECT_META_FLAG_EXOTIC_READ_RECEIVER == 0)
}

/// Does the layout of the object (or its overflow) list the names that a
/// program put on it? A Blob or a String object does, and is exotic to read.
unsafe fn lists_own_keys(addr: usize) -> bool {
    if !crate::value::addr_class::is_above_handle_band(addr) {
        return false;
    }
    let Some(header) = crate::value::addr_class::try_read_gc_header(addr) else {
        return false;
    };
    if crate::object_lacks_meta_word!(header.obj_type)
        || header.gc_flags & crate::gc::GC_FLAG_FORWARDED != 0
        || header._reserved & crate::gc::OBJ_FLAG_TYPED_ARRAY_PROTO != 0
    {
        return false;
    }
    let obj = addr as *const ObjectHeader;
    if !super::object_is_regular(obj)
        || (*obj).class_id == super::native_module::NATIVE_MODULE_CLASS_ID
        || super::class_registry::is_class_object_ptr(obj.cast())
        || crate::array::object_prototype_addr_matches(addr)
        || ((*obj).class_id == 0
            && crate::object::url_layout::is_url_object_shape(obj as *mut ObjectHeader))
    {
        return false;
    }
    true
}

fn addr_of(v: f64) -> usize {
    (v.to_bits() & crate::value::POINTER_MASK) as usize
}

/// Does the ordinary object `obj`'s shape list `name` as an own DATA key?
unsafe fn own_data_key(obj: *const ObjectHeader, name: &[u8]) -> bool {
    own_key_is_accessor(obj, name) == Some(false)
}

/// `None`: the ordinary object `obj` does not hold `name` itself.
unsafe fn own_key_is_accessor(obj: *const ObjectHeader, name: &[u8]) -> Option<bool> {
    // An object with an overflow lists every own key, and its attributes,
    // there (object model step 4).
    let table = super::overflow::table(obj);
    if !table.is_null() {
        return super::overflow::find_bytes(table, name).map(|i| {
            super::overflow::entry_attrs(table.cast(), i) & super::key_attrs::ENTRY_ACCESSOR != 0
        });
    }
    let shape = super::shapes::object_shape_descriptor(obj)?;
    let keys = shape.keys as usize as *const crate::array::ArrayHeader;
    if keys.is_null() {
        return None;
    }
    super::keys_find_slot_by_bytes_resolved(shape.keys_view(), shape.logical_key_count, name)
        .map(|slot| super::key_attrs::key_is_accessor_at(keys, slot))
}

/// The receiver's OWN accessor for `name`, run now with the receiver as
/// `this`: the one read of a native cell the by-name dispatcher performs that
/// can run code (`native_call_method`'s accessor arm, gated alike). `None`
/// when the cell has no such getter.
unsafe fn own_getter_value(addr: usize, recv: f64, name: &[u8]) -> Option<f64> {
    let key = std::str::from_utf8(name).ok()?;
    let acc = super::descriptor_state::get_accessor_descriptor(addr, key)?;
    let getter = (acc.get & crate::value::POINTER_MASK) as *const crate::closure::ClosureHeader;
    if acc.get == 0 || getter.is_null() {
        return None;
    }
    Some(crate::closure::js_closure_call0(
        getter,
        crate::closure::JsThis::from_f64(recv),
    ))
}

/// Can the native cell `recv` (an array, a buffer, a collection) hold a named
/// property or a [[Prototype]] of its own? So may an object with a native
/// payload. `false` for any other object, a function, a Proxy and a primitive.
#[inline]
unsafe fn cell_may_hold_names(recv: f64) -> bool {
    let bits = recv.to_bits();
    let Some(header) = crate::value::addr_class::pointer_value_header(bits) else {
        return has_native_payload(recv);
    };
    if crate::gc_type_is_array!(header.obj_type) {
        let array = crate::array::clean_arr_ptr(addr_of(recv) as *const crate::array::ArrayHeader);
        return !array.is_null()
            && (crate::array::array_has_named_properties_resolved(array)
                || crate::value::addr_class::honest_header(array as usize)._reserved
                    & crate::gc::GC_ARRAY_CUSTOM_PROTO
                    != 0);
    }
    if crate::buffer::header::ByteCell::admit(addr_of(recv)).is_some() {
        return !crate::buffer::store::bag(addr_of(recv)).is_null()
            || view_hands_over(addr_of(recv));
    }
    (super::own_override::cells_may_hold_names() && cell_kind(recv)) || has_native_payload(recv)
}

/// `(recv holds name itself, Get(proto(recv), name))` for a native cell.
unsafe fn own_and_inherited(recv: f64, name: &[u8]) -> (bool, f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let recv = scope.root_nanbox_f64(recv);
    let key = crate::value::js_nanbox_string(crate::string::canonical_key(name) as i64);
    let held = super::object_ops::has_own::js_object_has_own(recv.get_nanbox_f64(), key);
    if held.to_bits() != crate::value::TAG_TRUE {
        return (false, f64::from_bits(crate::value::TAG_UNDEFINED));
    }
    let proto = super::object_ops::js_object_get_prototype_of(recv.get_nanbox_f64());
    if !crate::value::JSValue::from_bits(proto.to_bits()).is_pointer() {
        return (true, f64::from_bits(crate::value::TAG_UNDEFINED));
    }
    (true, spec_get(proto, name))
}

/// Is the byte cell at `addr` one whose prototype alone does not say, after the
/// arguments, which function was read before them: a DataView, whose prototype a
/// program can write at any time, or a Node Buffer whose prototype is written?
/// A typed array's chain is `typed_array_chain::written`'s.
unsafe fn view_hands_over(addr: usize) -> bool {
    use super::builtin_proto::{BuiltinProto, prototype_unwritten};
    crate::buffer::is_data_view(addr)
        || (!prototype_unwritten(BuiltinProto::Buffer) && crate::buffer::is_node_buffer(addr))
}

/// The realm's prototype of `recv`'s kind, whatever its [[Prototype]] is now:
/// the holder of the method that a by-name answer stands for. `None` for a
/// value whose methods another dispatcher answers.
unsafe fn kind_prototype(recv: f64) -> Option<f64> {
    use crate::typedarray_hook_slots::{lookup_typed_array_kind, name_for_kind};
    let addr = addr_of(recv);
    let header = crate::value::addr_class::pointer_value_header(recv.to_bits())?;
    let name = if crate::gc::is_byte_family_type(header.obj_type) {
        if crate::buffer::is_node_buffer(addr) {
            "Buffer"
        } else if crate::buffer::is_data_view(addr) {
            "DataView"
        } else if crate::buffer::is_array_buffer(addr) {
            "ArrayBuffer"
        } else if crate::buffer::is_shared_array_buffer(addr) {
            "SharedArrayBuffer"
        } else {
            name_for_kind(lookup_typed_array_kind(addr)?)
        }
    } else {
        match crate::object::weak_wrapper_class_id(recv) {
            Some(crate::weakref::CLASS_ID_WEAKMAP) => "WeakMap",
            Some(crate::weakref::CLASS_ID_WEAKSET) => "WeakSet",
            Some(_) => return None,
            None => {
                let family = super::layout_probe::family_of(recv)?;
                super::builtin_proto::BuiltinProto::ALL[family as usize].1
            }
        }
    };
    let proto = crate::object::builtin_prototype_value(name);
    crate::value::JSValue::from_bits(proto.to_bits())
        .is_pointer()
        .then_some(proto)
}

/// [`prepare`] for a native cell that can hold names or a [[Prototype]]: a
/// method that is not its kind's builtin is the value to call. The builtin,
/// held or inherited, keeps the by-name dispatch.
#[cold]
unsafe fn own_method_of_cell(recv: f64, name: &[u8]) -> f64 {
    let direct = f64::from_bits(METHOD_SITE_BY_NAME_DIRECT);
    let scope = crate::gc::RuntimeHandleScope::new();
    let recv = scope.root_nanbox_f64(recv);
    let name = crate::string::OwnedStringBytes::copy_from_slice(name);
    let bits = recv.get_nanbox_u64();
    if crate::value::addr_class::pointer_value_header(bits)
        .is_some_and(|header| crate::gc::is_byte_family_type(header.obj_type))
        && view_hands_over((bits & crate::value::POINTER_MASK) as usize)
    {
        let method = spec_get(recv.get_nanbox_f64(), name.as_bytes());
        return if method.to_bits() == crate::value::TAG_UNDEFINED {
            direct
        } else {
            method
        };
    }
    let (held, inherited) = own_and_inherited(recv.get_nanbox_f64(), name.as_bytes());
    let builtin = match kind_prototype(recv.get_nanbox_f64()) {
        Some(proto) => spec_get(proto, name.as_bytes()),
        None if held => inherited,
        None => return direct,
    };
    let builtin = scope.root_nanbox_f64(builtin);
    let method = spec_get(recv.get_nanbox_f64(), name.as_bytes());
    if method.to_bits() == builtin.get_nanbox_f64().to_bits() {
        direct
    } else {
        method
    }
}

/// Is `recv` a native handle (a Blob) that holds names, or an object whose
/// methods its native payload answers (a database)? The names that a program
/// put on it are found as a cell's are.
unsafe fn has_native_payload(recv: f64) -> bool {
    let value = crate::value::JSValue::from_bits(recv.to_bits());
    if value.is_handle() {
        return super::handle_expando::handle_expando_has_any(value.as_handle() as i64);
    }
    crate::value::addr_class::pointer_value_header(recv.to_bits())
        .is_some_and(|header| crate::gc_type_is_object!(header.obj_type))
        && crate::native_class_ids::is_native_payload_class_id(
            (*(addr_of(recv) as *const ObjectHeader)).class_id,
        )
}

/// Does the ordinary object `recv` hold `name` itself? `false` for an object
/// with a dispatcher for its own names ([`lists_own_keys`]) and for any other
/// value.
unsafe fn object_holds_name(recv: f64, name: &[u8]) -> bool {
    let addr = addr_of(recv);
    crate::value::addr_class::pointer_value_header(recv.to_bits())
        .is_some_and(|header| crate::gc_type_is_object!(header.obj_type))
        && lists_own_keys(addr)
        && own_key_is_accessor(addr as *const ObjectHeader, name).is_some()
}

/// The call of a method that was read by name before its arguments, on a
/// receiver that holds the name itself or has another [[Prototype]] now: an
/// argument did that ([`prepare`] answers a method that is not the builtin), so
/// the builtin of its kind is the one that was read, and a missing one throws.
/// `None`: nothing changed.
///
/// # Safety
/// `args` are live at the call; `callee_text` is null or NUL-terminated.
#[inline]
pub(super) unsafe fn call_replaced_method(
    recv: f64,
    method_id: i64,
    args: &[f64],
    callee_text: *const std::ffi::c_char,
) -> Option<f64> {
    let mut scratch = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    let name = crate::string::perry_string_ref_from_dispatch_id(method_id, &mut scratch)?;
    let name = std::slice::from_raw_parts(name.ptr, name.len);
    if !cell_may_hold_names(recv)
        && !object_holds_name(recv, name)
        && crate::object::weak_wrapper_class_id(recv).is_none()
    {
        return None;
    }
    call_inherited_method(recv, name, args, callee_text)
}

#[cold]
#[inline(never)]
unsafe fn call_inherited_method(
    recv: f64,
    name: &[u8],
    args: &[f64],
    callee_text: *const std::ffi::c_char,
) -> Option<f64> {
    // An element of an array or a buffer is no property that was added.
    if name.first().is_some_and(u8::is_ascii_digit) {
        return None;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let recv = scope.root_nanbox_f64(recv);
    let args = scope.root_args(args);
    let name = crate::string::OwnedStringBytes::copy_from_slice(name);
    // A Buffer whose prototype was written before the lookup had its method
    // handed over: an argument wrote this one.
    let addr = addr_of(recv.get_nanbox_f64());
    if crate::value::JSValue::from_bits(recv.get_nanbox_u64()).is_pointer()
        && crate::buffer::is_node_buffer(addr)
        && view_hands_over(addr)
        && let Ok(text) = std::str::from_utf8(name.as_bytes())
        && let Some(result) = crate::typedarray_hook_slots::uint8_codec()(addr, text, args, false)
    {
        return Some(result);
    }
    let (held, inherited) = own_and_inherited(recv.get_nanbox_f64(), name.as_bytes());
    let inherited = scope.root_nanbox_f64(inherited);
    let method = match kind_prototype(recv.get_nanbox_f64()) {
        Some(proto) => {
            let proto = scope.root_nanbox_f64(proto);
            let linked = super::object_ops::get_prototype_of_resolved(recv.get_nanbox_f64());
            if !held && linked.to_bits() == proto.get_nanbox_f64().to_bits() {
                return None;
            }
            spec_get(proto.get_nanbox_f64(), name.as_bytes())
        }
        None if held => inherited.get_nanbox_f64(),
        None => return None,
    };
    let args = args.to_vec();
    Some(js_method_call_value_text(
        method,
        recv.get_nanbox_f64(),
        args.as_ptr(),
        args.len(),
        callee_text,
    ))
}

/// Does a primitive's chain hold `name` as an accessor? The chain is its
/// wrapper prototype, whose shape pins its own [[Prototype]], and then
/// `Object.prototype`; each shape's summary answers a prototype with no
/// accessor in one load. Symbols, bigints, an unbuilt realm and a wrapper
/// prototype that no longer inherits from the realm default take the full
/// walk.
unsafe fn primitive_chain_has_accessor(recv: f64, name: &[u8]) -> bool {
    let object = crate::array::object_prototype_addr_if_resolved();
    if object == 0 {
        return !unborn_builtin_chain_lacks_accessor(name) && lookup_is_observable(recv, name);
    }
    let wrapper = crate::array::primitive_wrapper_prototype_addr_if_resolved(recv);
    if wrapper == 0
        && (!crate::value::JSValue::from_bits(recv.to_bits()).is_bigint()
            || unborn::is_unborn(Identity::BigInt))
    {
        return past_unborn_family_has_accessor(recv, object, name);
    }
    match builtin_prototype_has_accessor(wrapper, object, name) {
        Some(held) => {
            held || super::key_attrs::object_key_is_accessor(object as *const ObjectHeader, name)
        }
        None => lookup_is_observable(recv, name),
    }
}

/// Call the value [`js_method_lookup`] returned with `recv` as `this`:
/// an object-literal method's baked `this` capture is rebound to the receiver
/// first (#6475), exactly as the by-name dispatcher does. Only that rebind
/// allocates, so only then are the arguments copied and rooted across it.
///
/// # Safety
/// `args_ptr` holds `argc` values.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_method_call_value(
    func: f64,
    recv: f64,
    args_ptr: *const f64,
    argc: usize,
) -> f64 {
    // The value a getter or a trap returned is called as is: a nullish one
    // is not callable (the generic value call would answer `undefined`).
    let fb = func.to_bits();
    if fb == 0 || fb == crate::value::TAG_UNDEFINED || fb == crate::value::TAG_NULL {
        crate::closure::throw_not_callable();
    }
    let fptr = (fb & crate::value::POINTER_MASK) as usize;
    let rebinds = fb & !crate::value::POINTER_MASK == crate::value::POINTER_TAG
        && crate::closure::is_closure_bits(fb)
        && crate::closure::closure_reads_this_from_capture(
            fptr as *const crate::closure::ClosureHeader,
        );
    if !rebinds {
        return crate::closure::native_call_value_this(
            func,
            crate::closure::JsThis::from_f64(recv),
            args_ptr,
            argc,
        );
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let recv_h = scope.root_nanbox_f64(recv);
    let original: Vec<f64> = if argc > 0 && !args_ptr.is_null() {
        std::slice::from_raw_parts(args_ptr, argc).to_vec()
    } else {
        Vec::new()
    };
    let arg_handles = scope.root_nanbox_f64_slice(&original);
    let bound = crate::closure::clone_closure_rebind_this(fb, recv_h.get_nanbox_f64());
    let args = crate::gc::RuntimeHandleScope::refreshed_nanbox_f64_slice(&arg_handles);
    let this = recv_h.get_nanbox_f64();
    crate::closure::native_call_value_this(
        f64::from_bits(bound),
        crate::closure::JsThis::from_f64(this),
        args.as_ptr(),
        args.len(),
    )
}

/// What the shapes of `recv` find under the property atom `key`, or a hole.
///
/// # Safety
/// `recv` is a live value and `key` a STRING-tagged property atom.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_native_row_member(recv: f64, key: u64) -> f64 {
    crate::object::layout_probe::native_row::member_value(recv, key)
}
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_ROW_MEMBER: unsafe extern "C" fn(f64, u64) -> f64 = js_native_row_member;

/// The member `name` called on a receiver that a native row does not take: a
/// function [`js_native_row_member`] found is called as a method site calls
/// it, everything else by name.
///
/// # Safety
/// `args_ptr` holds `argc` values.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_native_row_member_call(
    recv: f64,
    member: f64,
    name: *const i8,
    name_len: usize,
    args_ptr: *const f64,
    argc: usize,
) -> f64 {
    let value = crate::value::JSValue::from_bits(member.to_bits());
    if value.is_pointer() && crate::closure::is_closure_ptr(value.as_pointer::<u8>() as usize) {
        return js_method_call_value(member, recv, args_ptr, argc);
    }
    super::js_native_call_method(recv, name, name_len, args_ptr, argc)
}
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_ROW_MEMBER_CALL: unsafe extern "C-unwind" fn(
    f64,
    f64,
    *const i8,
    usize,
    *const f64,
    usize,
) -> f64 = js_native_row_member_call;

/// [`js_method_call_value`] for a spread call: `args` is the array the
/// caller bundled every argument into.
///
/// # Safety
/// `args` is null or a live array.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_method_call_value_apply(func: f64, recv: f64, args: i64) -> f64 {
    js_method_call_value_apply_text(func, recv, args, std::ptr::null())
}

/// [`js_method_call_value_apply`] for a call site that names its callee, as
/// [`js_method_call_value_text`] does.
///
/// # Safety
/// As [`js_method_call_value_apply`].
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_method_call_value_apply_text(
    func: f64,
    recv: f64,
    args: i64,
    callee_text: *const std::ffi::c_char,
) -> f64 {
    let arr = args as *const crate::array::ArrayHeader;
    let len = if arr.is_null() {
        0
    } else {
        crate::array::js_array_length(arr) as usize
    };
    let buf: crate::gc::HeldValues = (0..len)
        .map(|i| crate::array::js_array_get_f64(arr, i as u32))
        .collect();
    js_method_call_value_text(func, recv, buf.as_ptr(), buf.len(), callee_text)
}

/// Can reading `name` off `recv` run code or throw? A nullish receiver throws,
/// a Proxy anywhere on the chain traps, and an accessor anywhere on the chain
/// runs its getter. Each holder shape answers whether the key is an accessor.
pub(crate) unsafe fn lookup_is_observable(recv: f64, name: &[u8]) -> bool {
    let bits = recv.to_bits();
    if bits == crate::value::TAG_UNDEFINED || bits == crate::value::TAG_NULL {
        return true;
    }
    chain_read_code(recv, name).is_some()
}

/// The walk of [`lookup_is_observable`] for a receiver that is not nullish,
/// with what it met.
unsafe fn chain_read_code(recv: f64, name: &[u8]) -> Option<ReadCode> {
    let is_pointer = |b: u64| b & !crate::value::POINTER_MASK == crate::value::POINTER_TAG;
    let name_str = std::str::from_utf8(name).ok();
    let mut cur = recv;
    // A prototype chain is acyclic; the bound only guards a corrupt one.
    for _ in 0..256 {
        // Deferred namespaces perform module evaluation as part of [[Get]].
        // Resolve the callee before arguments and keep the original receiver
        // for the existing value-call path, rather than late by-name dispatch.
        if super::deferred_namespace::is_deferred(cur) {
            return Some(ReadCode::Chain);
        }
        let b = cur.to_bits();
        if is_pointer(b) {
            let addr = (b & crate::value::POINTER_MASK) as usize;
            // A Proxy's [[Get]] is a trap: always observable.
            if crate::value::addr_class::is_proxy_cell(addr) {
                return Some(ReadCode::Chain);
            }
            // Every cell kind answers: an ordinary object from its shape's
            // summary and keys, any other cell (an array exotic prototype, a
            // collection) from its own property holder's shape.
            if crate::value::addr_class::is_above_handle_band(addr) {
                match name_str {
                    Some(n) => {
                        if let Some(acc) = super::descriptor_state::get_accessor_descriptor(addr, n)
                        {
                            return Some(if b == recv.to_bits() {
                                own_accessor_code(&acc)
                            } else {
                                ReadCode::Chain
                            });
                        }
                    }
                    None => return Some(ReadCode::Chain),
                }
                // An unborn builtin prototype holds no program code, and the
                // step below would birth it.
                match unborn::past_unborn_prototype(addr, name) {
                    Some(unborn::Past::At(proto)) => {
                        cur = proto;
                        continue;
                    }
                    Some(unborn::Past::End) => return None,
                    None => {}
                }
            }
        }
        // The internal read: `js_object_get_prototype_of` is the user-facing
        // one and publishes an exposed iterator prototype (#10086).
        let proto = if crate::value::JSValue::from_bits(b).is_handle() {
            crate::object::object_ops::handle_prototype(
                b & crate::value::POINTER_MASK,
                crate::object::class_handles::PrototypeRead::MethodCall,
            )
        } else {
            crate::object::object_ops::get_prototype_of_resolved(cur)
        };
        let pb = proto.to_bits();
        if pb == crate::value::TAG_NULL || pb == crate::value::TAG_UNDEFINED || pb == b {
            return None;
        }
        cur = proto;
    }
    None
}

/// [`spec_get`] for the builtin-prototype generic path
/// (`builtin_proto::redirect_call`).
pub(crate) unsafe fn spec_get_value(recv: f64, name: &[u8]) -> f64 {
    spec_get(recv, name)
}

/// The spec [[Get]] of `name` on `recv`: runs a getter (with `recv` as
/// `this`), a Proxy trap, or throws for a nullish receiver.
unsafe fn spec_get(recv: f64, name: &[u8]) -> f64 {
    // A nullish receiver throws node's TypeError before any argument runs.
    match recv.to_bits() {
        crate::value::TAG_NULL => {
            crate::error::js_throw_type_error_property_access(1, name.as_ptr(), name.len())
        }
        crate::value::TAG_UNDEFINED => {
            crate::error::js_throw_type_error_property_access(0, name.as_ptr(), name.len())
        }
        _ => {}
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let recv_h = scope.root_nanbox_f64(recv);
    // The canonical interned key: no allocation per read.
    let key = crate::string::canonical_key(name);
    let key_h = scope.root_nanbox_f64(crate::value::js_nanbox_string(key as i64));
    // `recv` is a value: a Number with clear top 16 bits is no handle.
    let value =
        crate::object::field_get_set::get_field_by_name_of_value(recv_h.get_nanbox_f64(), key);
    if value.to_bits() == METHOD_SITE_BY_NAME || value.to_bits() == METHOD_SITE_BY_NAME_DIRECT {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    if value.to_bits() == crate::value::TAG_UNDEFINED
        && !undefined_was_read(recv_h.get_nanbox_f64(), name, key_h.get_nanbox_f64())
    {
        // Each read may have collected: re-read the rooted receiver and key.
        let key = || {
            (key_h.get_nanbox_u64() & crate::value::POINTER_MASK)
                as *const crate::string::StringHeader
        };
        if let Some(inherited) = function_receiver_inherited_get(recv_h.get_nanbox_f64(), key()) {
            return inherited;
        }
        if let Some(inherited) = weak_receiver_inherited_get(recv_h.get_nanbox_f64(), key()) {
            return inherited;
        }
        if let Some(inherited) = native_receiver_inherited_get(recv_h.get_nanbox_f64(), key()) {
            return inherited;
        }
    }
    value
}

/// Is the `undefined` that the generic get answered for the function or weak
/// wrapper `recv` the property's VALUE rather than its absence? It is when
/// `recv` owns `name` (`f.call = undefined`: [[Get]] ends at an own key,
/// ECMA-262 10.1.8.1 step 2), and when a getter or a trap on the chain
/// produced it: the inherited reads below would run that code a second time.
/// `false` for any other receiver: the generic get reads the whole chain of a
/// primitive, which those reads decline, so the chain is read once.
unsafe fn undefined_was_read(recv: f64, name: &[u8], key: f64) -> bool {
    if recv.to_bits() & !crate::value::POINTER_MASK != crate::value::POINTER_TAG {
        return false;
    }
    let addr = addr_of(recv);
    let owned = if crate::closure::is_closure_ptr(addr) {
        std::str::from_utf8(name)
            .is_ok_and(|name| super::has_own_helpers::closure_own_key_present(addr, name))
    } else if crate::object::weak_wrapper_class_id(recv).is_some() {
        super::object_ops::own_property_present(
            addr as *mut ObjectHeader,
            addr_of(key) as *const crate::StringHeader,
        )
    } else {
        return false;
    };
    owned || lookup_is_observable(recv, name)
}

/// The generic field get answers a NaN-boxed WeakMap / WeakSet / WeakRef /
/// FinalizationRegistry receiver's inherited methods with `undefined`: its
/// weak-wrapper arms resolve the prototype thunks for an untagged receiver
/// word only. A miss there made [`spec_get`]'s caller
/// (`builtin_proto::select_and_call`, the generic arm of a folded `Map`
/// site given a WeakMap behind `Map<K, V>`) throw `value is not a function`
/// where node calls `WeakMap.prototype.get`.
///
/// Resolve the name off the wrapper's REAL `[[Prototype]]` (a replaced one
/// too; `null` finds nothing), as [`function_receiver_inherited_get`] does
/// for a function. `None` for any receiver that is no weak wrapper.
unsafe fn weak_receiver_inherited_get(
    recv: f64,
    key: *const crate::string::StringHeader,
) -> Option<f64> {
    crate::object::weak_wrapper_class_id(recv)?;
    prototype_get(recv, key)
}

/// The generic field get answers a native handle (a `Response`, a `FormData`)
/// with its family's own members only: what
/// `%Object.prototype%` gives it (`toLocaleString`, `hasOwnProperty`) reads
/// as absent. `None` for any other receiver.
unsafe fn native_receiver_inherited_get(
    recv: f64,
    key: *const crate::string::StringHeader,
) -> Option<f64> {
    if !crate::value::JSValue::from_bits(recv.to_bits()).is_handle() {
        return None;
    }
    prototype_get(recv, key)
}

/// [[Get]] of `key` on the prototype of `recv`, with `recv` as the getter's
/// `this`. `None` when there is no prototype.
unsafe fn prototype_get(recv: f64, key: *const crate::string::StringHeader) -> Option<f64> {
    let scope = crate::gc::RuntimeHandleScope::new();
    let recv = scope.root_nanbox_f64(recv);
    let key = scope.root_nanbox_f64(crate::value::js_nanbox_string(key as i64));
    let proto = scope.root_nanbox_f64(crate::object::js_object_get_prototype_of(
        recv.get_nanbox_f64(),
    ));
    if proto.get_nanbox_f64().to_bits() == crate::value::TAG_NULL {
        return None;
    }
    Some(crate::proxy::js_reflect_get(
        proto.get_nanbox_f64(),
        key.get_nanbox_f64(),
        recv.get_nanbox_f64(),
    ))
}

/// The generic field get is not a faithful `[[Get]]` for a FUNCTION receiver:
/// `%Function.prototype%`'s method surface (`call`/`apply`/`bind`/`toString`/
/// `valueOf`/…) is answered by dedicated dispatch, so the closure arms of
/// `js_object_get_field_by_name_f64` report every one of those names absent.
/// [`spec_get`]'s caller (`builtin_proto::redirect_call`) reads that absence
/// as "not callable" and throws, where `#11915`'s predecessor fell through to
/// the by-name dispatcher — so a program that replaces
/// `Function.prototype.toString` made `fn.toString()` throw
/// `TypeError: value is not a function` (`globals/function-tostring-override`,
/// #9202).
///
/// Resolve the name off the receiver's REAL `[[Prototype]]`, the same `Get`
/// `closure::reify_function_method_value` already performs for
/// `call`/`apply`/`bind`: a replaced slot is the value the call runs, a
/// deleted one stays absent, and a detached function
/// (`Object.setPrototypeOf(fn, null)`) still finds nothing. `None` for any
/// receiver that is not a function, so no other family's path changes.
unsafe fn function_receiver_inherited_get(
    recv: f64,
    key: *const crate::string::StringHeader,
) -> Option<f64> {
    let jsval = crate::value::JSValue::from_bits(recv.to_bits());
    if !jsval.is_pointer() {
        return None;
    }
    if !crate::closure::is_closure_ptr(jsval.as_pointer::<u8>() as usize) {
        return None;
    }
    // `js_object_get_prototype_of` answers `null` for a detached function, and
    // the closure's recorded static prototype otherwise.
    // It can build the function kind's intrinsic, and collect.
    let scope = crate::gc::RuntimeHandleScope::new();
    let recv = scope.root_nanbox_f64(recv);
    let key = scope.root_nanbox_f64(crate::value::js_nanbox_string(key as i64));
    let proto = crate::object::js_object_get_prototype_of(recv.get_nanbox_f64());
    if proto.to_bits() == crate::value::TAG_NULL {
        return None;
    }
    Some(crate::proxy::js_reflect_get(
        proto,
        key.get_nanbox_f64(),
        recv.get_nanbox_f64(),
    ))
}

/// The compiler's unpatched `slice` site, after its String arm declined.
/// Arguments must be order-free and `argc <= 2`. The receiver's existing
/// Array shape proves no own `slice` or custom prototype; every other case
/// retains the ordinary dispatcher in this one shared operation helper.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C-unwind" fn js_array_slice_method(
    recv: f64,
    start: f64,
    end: f64,
    argc: usize,
) -> f64 {
    // #11915: the direct body only while `%Array.prototype%` is pristine.
    if is_site_receiver(recv)
        && crate::object::builtin_proto::pristine(crate::object::builtin_proto::BuiltinProto::Array)
    {
        let addr = (recv.to_bits() & crate::value::POINTER_MASK) as usize;
        if crate::value::addr_class::try_read_gc_header(addr)
            .is_some_and(|h| crate::gc_type_is_array!(h.obj_type))
        {
            let array = crate::array::clean_arr_ptr(addr as *const crate::array::ArrayHeader);
            if !array.is_null() && crate::array::array_has_plain_shape_resolved(array) {
                let result = crate::array::js_array_slice_values(array, start, end);
                return crate::value::js_nanbox_pointer(result as i64);
            }
            if !array.is_null() && !crate::array::array_property_bag_resolved(array).is_null() {
                return slice_named_array(recv, start, end, argc);
            }
        }
    }
    slice_by_name(recv, start, end, argc)
}

/// [`js_array_slice_method`] on an array with a named layout: the direct body
/// when that layout proves the array owns no `slice`.
#[inline(never)]
unsafe fn slice_named_array(recv: f64, start: f64, end: f64, argc: usize) -> f64 {
    // The first use of the atom allocates it.
    let scope = crate::gc::RuntimeHandleScope::new();
    let [recv, start, end] = [recv, start, end].map(|v| scope.root_nanbox_f64(v));
    let key = crate::JSValue::string_ptr(crate::string::static_key_atom(b"slice")).bits();
    let (start, end) = (start.get_nanbox_f64(), end.get_nanbox_f64());
    match super::builtin_method::array_recv(recv.get_nanbox_f64(), key) {
        Some(live) => {
            let array = (live.to_bits() & crate::value::POINTER_MASK) as usize;
            let result = crate::array::js_array_slice_values(array as *const _, start, end);
            crate::value::js_nanbox_pointer(result as i64)
        }
        None => slice_by_name(recv.get_nanbox_f64(), start, end, argc),
    }
}

/// [`js_array_slice_method`]'s ordinary dispatcher.
unsafe fn slice_by_name(recv: f64, start: f64, end: f64, argc: usize) -> f64 {
    let args = [start, end];
    if !crate::object::builtin_proto::receiver_pristine(recv)
        && let Some(value) =
            crate::object::builtin_proto::redirect_call(recv, b"slice", args.as_ptr(), argc)
    {
        return value;
    }
    crate::object::js_native_call_method(recv, b"slice".as_ptr().cast(), 5, args.as_ptr(), argc)
}
