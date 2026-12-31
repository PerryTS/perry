use super::*;

/// A function object whose shape inherits `name` from `Function.prototype`
/// (no own key of that name, no recorded `[[Prototype]]`) while
/// `Function.prototype` and `%Object.prototype%` are pristine.
#[inline(always)]
pub(in crate::object) unsafe fn function_ok(v: f64, name: &[u8]) -> bool {
    let Some(h) = heap_cell(v) else {
        return false;
    };
    if (*h).obj_type != crate::gc::GC_TYPE_CLOSURE {
        return false;
    }
    let closure = raw(v) as *const crate::closure::ClosureHeader;
    (function_inherits(closure, name)
        || crate::closure::native_constructor::inherits_function(raw(v).cast(), name))
        && pristine(BuiltinProto::Function)
}

/// The lookup half of a named `call` or `apply` site. A described function
/// with neither key continues on the prototype its shape names. Reading
/// the live data slot here captures the callee before its arguments run.
///
/// A leaf that names no thread-local: the site passes the agent's
/// directory and its intrinsic `Function.prototype` slot (`proto`), and the
/// key's colour and slot as one word (`member` = colour << 32 | slot), so
/// every argument stays in a register. The key itself is only the
/// decline's: the site passes the address of its key's handle (`key`, a
/// link-time constant), and [`function_member_decline`] takes the entry's
/// first four arguments in the same registers, so a decline is a jump.
///
/// The member is read first: it needs only `dir`, `proto` and `member`, and
/// the last two are dead after it, so the receiver's tests run in the
/// registers they free while the decline's arguments stay where the caller
/// put them (no frame, no spill). Every read is pure, so the order is
/// unobservable; the answer is the member only when both halves admit it.
///
/// # Safety
/// As for [`super::js_bm_lookup`]. `key` is the site key's string handle
/// (it holds the key atom); `proto` is this agent's intrinsic slot of
/// `BuiltinProto::Function`. The emitted colour and slot describe the key
/// in this image.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_function_member_lookup(
    dir: *const u8,
    recv: f64,
    key: *const u64,
    method_id: i64,
    member: u64,
    proto: *const crate::ObjectHeader,
) -> f64 {
    if member != perry_abi::FUNCTION_MEMBER_NO_COLOUR
        && let Some(value) = crate::object::shapes::coloured_intrinsic_member(
            dir,
            proto,
            (member >> 32) as u32,
            member as u32,
        )
        && inherits_function_members(dir, recv)
    {
        return value;
    }
    function_member_decline(dir, recv, key, method_id)
}

/// [`js_function_member_lookup`]'s decline: the site key's atom (the
/// handle's word, the value the site would have loaded) and its hash (the
/// atom's recorded hash, else the FNV-1a of its text: the hash codegen
/// emits for a site key). A function that inherits the key from the
/// pristine `Function.prototype` (a native constructor among them) answers
/// the prototype's slot ([`function_member_slot`]); any other receiver
/// takes the method lookup, and a by-name answer is replaced by the spec
/// read: a `call`/`apply` site always holds the VALUE it read (ECMA-262
/// 13.3.6.1), which its call half calls.
#[cold]
#[inline(never)]
unsafe extern "C-unwind" fn function_member_decline(
    dir: *const u8,
    recv: f64,
    key: *const u64,
    method_id: i64,
) -> f64 {
    let key_bits = *key;
    let mut scratch = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    let name: &[u8] = if crate::value::is_heap_string_bits(key_bits) {
        let s = (key_bits & POINTER_MASK) as *const crate::StringHeader;
        std::slice::from_raw_parts(crate::string::string_data(s), (*s).byte_len as usize)
    } else {
        match crate::string::perry_string_ref_from_dispatch_id(method_id, &mut scratch) {
            Some(name) => std::slice::from_raw_parts(name.ptr, name.len),
            None => &[],
        }
    };
    if let Some(value) = function_member_slot(recv, name) {
        return value;
    }
    let hash = if crate::value::is_heap_string_bits(key_bits)
        && crate::string::is_property_atom((key_bits & POINTER_MASK) as *const crate::StringHeader)
    {
        crate::string::property_atom_hash((key_bits & POINTER_MASK) as *const crate::StringHeader)
    } else {
        crate::object::key_bytes_hash(name.as_ptr(), name.len())
    };
    let value = super::super::method_call::js_method_lookup(dir, recv, key_bits, hash, method_id);
    match value.to_bits() {
        super::super::method_call::METHOD_CALL_BY_NAME
        | super::super::method_call::METHOD_CALL_BY_NAME_DIRECT => {
            super::super::method_call::spec_get_value(recv, name)
        }
        _ => value,
    }
}

/// Is `recv` a function whose shape (in `dir`) is a function layout whose
/// `[[Prototype]]` is %Function.prototype% and which has no own key of
/// `Function.prototype`'s methods? The record is the closure's own: a
/// keyed Function shape lists its keys (`f.call = g` clears the no-method
/// bit), an async or generator family names its kind's prototype, a
/// re-prototyped function or a class is on a dictionary layout (not a
/// function layout). No closure carries `FUNCTION_DIFFERS_LAYOUT_WORD`
/// (DESIGN_FR U3 option B is not wired); a lane that writes it must decline
/// it here, since its row bits name the family record.
#[inline(always)]
unsafe fn inherits_function_members(dir: *const u8, recv: f64) -> bool {
    let Some(header) = heap_cell(recv) else {
        return false;
    };
    if (*header).obj_type != crate::gc::GC_TYPE_CLOSURE {
        return false;
    }
    let word = (*raw(recv).cast::<crate::closure::ClosureHeader>())
        .shape_id
        .0;
    crate::object::shapes::function_receiver_record_in(dir, word).is_some_and(|record| {
        record.object_kind().is_function_layout()
            && record.proto_id() == crate::closure::shape::INTRINSIC_SERIAL_FUNCTION
            && record.proves_no_function_method_keys()
    })
}

/// Does function `closure` inherit `name` from `Function.prototype`, directly
/// or through its kind's unwritten intrinsic prototype (an async, generator
/// or async-generator function without an own `name`: its kind's prototype
/// defines none of `Function.prototype`'s methods)? The shape is asked once;
/// its answer, the kind, decides.
#[inline(always)]
unsafe fn function_inherits(closure: *const crate::closure::ClosureHeader, name: &[u8]) -> bool {
    use crate::closure::shape::FunctionProtoKind;
    if crate::closure::shape::is_plain_base_shape((*closure).shape_id) {
        return true;
    }
    match crate::closure::shape::function_shape_kind_lacking(closure, name) {
        Some(FunctionProtoKind::Function) => true,
        Some(kind) => super::super::global_this::function_kind_prototype_unwritten(kind),
        None => {
            !matches!(name, b"bind" | b"call" | b"apply")
                && crate::closure::shape::function_shape_inherits_from_function_prototype(
                    closure, name,
                )
        }
    }
}

/// `f.call` / `f.apply` / `f.bind` on a function that inherits the key from
/// the pristine `Function.prototype`, directly, through its kind's unwritten
/// prototype, or as a sealed native constructor: the prototype's own slot,
/// read before the arguments run. An argument that shadows the key
/// afterwards does not change the value read. `None` for any other receiver
/// or key.
#[inline(always)]
pub(super) unsafe fn function_member_slot(recv: f64, name: &[u8]) -> Option<f64> {
    // The static FUNCTION_PROTOTYPE layout's apply/bind/call positions.
    let slot = match name {
        b"apply" => perry_abi::FUNCTION_PROTO_APPLY_SLOT,
        b"bind" => perry_abi::FUNCTION_PROTO_BIND_SLOT,
        b"call" => perry_abi::FUNCTION_PROTO_CALL_SLOT,
        _ => return None,
    };
    let header = heap_cell(recv)?;
    if (*header).obj_type != crate::gc::GC_TYPE_CLOSURE {
        return None;
    }
    let closure = raw(recv) as *const crate::closure::ClosureHeader;
    if !(function_inherits(closure, name)
        || crate::closure::native_constructor::inherits_function(closure, name))
        || !pristine(BuiltinProto::Function)
    {
        return None;
    }
    // The realm's `Function.prototype`, born now when no code has named it
    // yet: a function's [[Prototype]] exists as soon as the function does.
    // The intrinsic slot names the static stand-in until the realm is sealed,
    // and the stand-in has no fields. Nothing is held across the birth.
    let proto = crate::closure::shape::function_prototype_ptr_materialized()
        as *const crate::object::ObjectHeader;
    if proto.is_null() {
        return None;
    }
    // Pristine: the prototype holds its static layout, whose apply, bind and
    // call are inline data slots holding the realm's own functions (pointer
    // words, never an I32 lane), so the slot's word is the value.
    debug_assert!(slot < crate::object::object_live_slot_count(proto.cast()));
    let fields = (proto as *const u8).add(std::mem::size_of::<crate::ObjectHeader>()) as *const u64;
    Some(f64::from_bits(*fields.add(slot as usize)))
}

/// Is `value` the realm's own function whose body is `body` (the function
/// record's code identity: `Function.prototype.call` or `.apply`)?
#[inline(always)]
pub(crate) unsafe fn is_intrinsic_body(value: f64, body: *const u8) -> bool {
    let Some(h) = heap_cell(value) else {
        return false;
    };
    if (*h).obj_type != crate::gc::GC_TYPE_CLOSURE {
        return false;
    }
    let closure = raw(value) as *const crate::closure::ClosureHeader;
    (*closure)
        .info
        .as_ref()
        .is_some_and(|info| std::ptr::eq(info.code, body))
}

/// Does `f.call(...)` enter `body` and nothing else: `f` is the function whose
/// body is `body`, and the `call` it reads is the realm's own? A leaf: nothing
/// is allocated and no program code runs, except for the realm's
/// `Function.prototype` at its first naming.
pub(crate) unsafe fn call_enters(f: f64, body: *const u8) -> bool {
    is_intrinsic_body(f, body)
        && function_member_slot(f, b"call").is_some_and(|call| {
            is_intrinsic_body(
                call,
                super::super::global_this::js_function_prototype_call_body as *const u8,
            )
        })
}

/// `Function.prototype.call` with `f` as its receiver and `args` = `this`,
/// rest (20.2.3.3): Call(f, args[0], args[1..]). The receiver is called
/// through its own [[Call]]: a compiled or builtin body is entered with the
/// arguments padded, the realm's `hasOwnProperty` is its entry, and every
/// other function (bound, a native constructor, a class constructor, whose
/// code throws) takes the explicit-`this` call. A callable Proxy runs its
/// `apply` trap; a value that is not callable is the intrinsic's TypeError.
/// Nothing is kept.
#[inline(never)]
pub(in crate::object) unsafe fn function_call(f: f64, args: &[f64]) -> f64 {
    let this = args.first().copied().unwrap_or(UNDEFINED);
    let rest = args.get(1..).unwrap_or(&[]);
    if heap_cell(f).is_some_and(|h| (*h).obj_type == crate::gc::GC_TYPE_CLOSURE) {
        if let Some(value) = enter_call(f, args) {
            return value;
        }
        if let Some(value) = super::super::global_this::has_own_property_call(f, args) {
            return value;
        }
        return super::super::native_call_method::call_function_with_explicit_this(f, this, rest);
    }
    if crate::proxy_hooks::proxy_is_proxy(f) == 1 {
        if !crate::proxy::is_callable_function(f) {
            super::super::native_call_method::throw_fn_proto_not_callable_on("call", f);
        }
        return crate::proxy_hooks::call_proxy_value_with_this(f, this, rest);
    }
    if super::super::native_call_method::fn_proto_receiver_not_callable(f) {
        super::super::native_call_method::throw_fn_proto_not_callable_on("call", f);
    }
    // A callable the intrinsic models alone (a native function handle, a
    // class reference): its body.
    super::super::global_this::function_call_unmodelled(f, args)
}

/// `Function.prototype.apply` with `f` as its receiver (20.2.3.1):
/// Call(f, this, CreateListFromArrayLike(list)), a nullish list giving no
/// arguments. A builtin body takes its native apply; a compiled body enters
/// directly with a real Array or an `arguments` object as the list; any other
/// function builds the list (`length` and each index by [[Get]]: a hole reads
/// `undefined`, a getter runs, a non-object list is a TypeError) and takes the
/// explicit-`this` call. A Proxy runs its `apply` trap.
#[inline(never)]
pub(in crate::object) unsafe fn function_apply(f: f64, this: f64, list: f64) -> f64 {
    let closure = heap_cell(f).is_some_and(|h| (*h).obj_type == crate::gc::GC_TYPE_CLOSURE);
    if closure && let Some(value) = enter_apply(f, this, list) {
        return value;
    }
    if let Some(value) = crate::closure::try_native_apply(f, this, list) {
        return value;
    }
    if closure {
        let pair = [this, list];
        if let Some(value) = super::super::native_call_method::compiled_target_call(
            true,
            f,
            pair.as_ptr(),
            pair.len(),
        ) {
            return value;
        }
        let (f, this, args) = super::super::native_call_method::apply_argument_list(f, this, list);
        return super::super::native_call_method::call_function_with_explicit_this(f, this, &args);
    }
    if crate::proxy_hooks::proxy_is_proxy(f) == 1 {
        return super::super::global_this::function_apply_proxy(f, this, list);
    }
    if super::super::native_call_method::fn_proto_receiver_not_callable(f) {
        super::super::native_call_method::throw_fn_proto_not_callable_on("apply", f);
    }
    super::super::global_this::function_apply_unmodelled(f, this, list)
}

/// `Call(f, args[0], args[1..])` straight into `f`'s body: `f` (a closure
/// cell) has a body the dispatcher enters without classification (compiled,
/// or a real non-constructor builtin), takes the explicit receiver unchanged
/// and keeps no re-bindable `this` capture
/// ([`compiled_target::receiver_passes_unchanged`]). The arguments are padded
/// to the body's parameters. `None`: [`function_call`]'s general arms.
///
/// [`compiled_target::receiver_passes_unchanged`]: super::super::native_call_method::compiled_target
#[inline(always)]
unsafe fn enter_call(f: f64, args: &[f64]) -> Option<f64> {
    let closure = raw(f) as *const crate::closure::ClosureHeader;
    let info = (*closure).info.as_ref()?;
    let this = args.first().copied().unwrap_or(UNDEFINED);
    if !super::super::native_call_method::compiled_target::receiver_passes_unchanged(
        f, closure, info, this,
    ) {
        return None;
    }
    let (rest, n) = if args.len() > 1 {
        (args.as_ptr().add(1), args.len() - 1)
    } else {
        (std::ptr::null(), 0)
    };
    Some(
        super::super::native_call_method::compiled_target::enter_compiled_body(
            closure,
            info,
            crate::closure::JsThis::from_f64(this),
            rest,
            n,
        ),
    )
}

/// `Call(f, this, list)` straight into `f`'s compiled body when reading the
/// list runs no code and nothing collects before the entry: `list` is
/// `null`/`undefined` (no arguments), a born `arguments` object, or a packed
/// ordinary Array whose values the body takes in registers (no rest
/// parameter, at most six of each), read in place. `None`:
/// [`function_apply`]'s general arms.
#[inline(always)]
unsafe fn enter_apply(f: f64, this: f64, list: f64) -> Option<f64> {
    let closure = raw(f) as *const crate::closure::ClosureHeader;
    let info = (*closure).info.as_ref()?;
    if info.flags & crate::codegen_abi::FN_COMPILED_BODY == 0
        || !super::super::native_call_method::compiled_target::receiver_passes_unchanged(
            f, closure, info, this,
        )
    {
        return None;
    }
    let bits = list.to_bits();
    let values: &[f64] = if bits == TAG_UNDEFINED || bits == crate::value::TAG_NULL {
        &[]
    } else if bits & !POINTER_MASK != crate::value::POINTER_TAG {
        return None;
    } else if info.flags & crate::closure::FN_REST_MASK == 0
        && info.params <= 6
        && let Some(values) = crate::closure::packed_apply_slice(list, 6)
    {
        values
    } else {
        crate::object::arguments_object_born_slice((bits & POINTER_MASK) as *const _)?
    };
    Some(
        super::super::native_call_method::compiled_target::enter_compiled_body(
            closure,
            info,
            crate::closure::JsThis::from_f64(this),
            values.as_ptr(),
            values.len(),
        ),
    )
}

/// The call half of `f.call(args..)`: `value` is what the site's lookup
/// read before the arguments. The realm's own `call` (its code identity) is
/// [`function_call`]; any other value is called with `f` as `this`, and a
/// value that is not callable throws the site's TypeError (`text`).
#[inline(always)]
unsafe fn call_value(value: f64, f: f64, args: &[f64], text: *const std::ffi::c_char) -> f64 {
    if is_intrinsic_body(
        value,
        super::super::global_this::js_function_prototype_call_body as *const u8,
    ) {
        return function_call(f, args);
    }
    other_value_call(value, f, args, text)
}

/// The call half of `f.apply(args..)`: the realm's own `apply` is
/// [`function_apply`] on the first two arguments (absent ones `undefined`,
/// further ones ignored); any other value is called with all of them.
#[inline(always)]
unsafe fn apply_value(value: f64, f: f64, args: &[f64], text: *const std::ffi::c_char) -> f64 {
    if is_intrinsic_body(
        value,
        super::super::global_this::function_prototype_apply_thunk as *const u8,
    ) {
        return function_apply(
            f,
            args.first().copied().unwrap_or(UNDEFINED),
            args.get(1).copied().unwrap_or(UNDEFINED),
        );
    }
    other_value_call(value, f, args, text)
}

/// A value other than the realm's own `call`/`apply`: an own or replaced
/// member, a getter's or a trap's answer. Called with `f` as `this`; not
/// callable (`undefined`, a number, an object) is the site's TypeError.
#[cold]
#[inline(never)]
unsafe fn other_value_call(value: f64, f: f64, args: &[f64], text: *const std::ffi::c_char) -> f64 {
    super::super::method_call::js_method_call_split_text(
        value,
        0,
        f,
        0,
        args.as_ptr(),
        args.len(),
        text,
    )
}

/// `argc` values at `args` (null when there are none).
#[inline(always)]
unsafe fn args_slice<'a>(args: *const f64, argc: usize) -> &'a [f64] {
    if args.is_null() || argc == 0 {
        &[]
    } else {
        std::slice::from_raw_parts(args, argc)
    }
}

/// `f.call(..)` with 0 arguments: [`call_value`].
///
/// # Safety
/// `value` and `f` are live values; `text` is null or a static NUL-terminated
/// string.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_call_value0(
    value: f64,
    f: f64,
    text: *const std::ffi::c_char,
) -> f64 {
    call_value(value, f, &[], text)
}

/// `f.call(..)` with 1 argument: [`call_value`].
///
/// # Safety
/// `value` and `f` are live values; `text` is null or a static NUL-terminated
/// string.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_call_value1(
    value: f64,
    f: f64,
    a0: f64,
    text: *const std::ffi::c_char,
) -> f64 {
    call_value(value, f, &[a0], text)
}

/// `f.call(..)` with 2 arguments: [`call_value`].
///
/// # Safety
/// `value` and `f` are live values; `text` is null or a static NUL-terminated
/// string.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_call_value2(
    value: f64,
    f: f64,
    a0: f64,
    a1: f64,
    text: *const std::ffi::c_char,
) -> f64 {
    call_value(value, f, &[a0, a1], text)
}

/// `f.call(..)` with 3 arguments: [`call_value`].
///
/// # Safety
/// `value` and `f` are live values; `text` is null or a static NUL-terminated
/// string.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_call_value3(
    value: f64,
    f: f64,
    a0: f64,
    a1: f64,
    a2: f64,
    text: *const std::ffi::c_char,
) -> f64 {
    call_value(value, f, &[a0, a1, a2], text)
}

/// `f.call(..)` with 4 arguments: [`call_value`].
///
/// # Safety
/// `value` and `f` are live values; `text` is null or a static NUL-terminated
/// string.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_call_value4(
    value: f64,
    f: f64,
    a0: f64,
    a1: f64,
    a2: f64,
    a3: f64,
    text: *const std::ffi::c_char,
) -> f64 {
    call_value(value, f, &[a0, a1, a2, a3], text)
}

/// `f.apply(..)` with 0 arguments: [`apply_value`].
///
/// # Safety
/// `value` and `f` are live values; `text` is null or a static NUL-terminated
/// string.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_apply_value0(
    value: f64,
    f: f64,
    text: *const std::ffi::c_char,
) -> f64 {
    apply_value(value, f, &[], text)
}

/// `f.apply(..)` with 1 argument: [`apply_value`].
///
/// # Safety
/// `value` and `f` are live values; `text` is null or a static NUL-terminated
/// string.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_apply_value1(
    value: f64,
    f: f64,
    a0: f64,
    text: *const std::ffi::c_char,
) -> f64 {
    apply_value(value, f, &[a0], text)
}

/// `f.apply(..)` with 2 arguments: [`apply_value`].
///
/// # Safety
/// `value` and `f` are live values; `text` is null or a static NUL-terminated
/// string.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_apply_value2(
    value: f64,
    f: f64,
    a0: f64,
    a1: f64,
    text: *const std::ffi::c_char,
) -> f64 {
    apply_value(value, f, &[a0, a1], text)
}

/// [`js_call_value0`] past four arguments: `args` holds `argc` values.
///
/// # Safety
/// As [`js_call_value0`]; `args` holds `argc` values.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_call_value_n(
    value: f64,
    f: f64,
    args: *const f64,
    argc: usize,
    text: *const std::ffi::c_char,
) -> f64 {
    call_value(value, f, args_slice(args, argc), text)
}

/// [`js_apply_value0`] past two arguments: `args` holds `argc` values.
///
/// # Safety
/// As [`js_apply_value0`]; `args` holds `argc` values.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_apply_value_n(
    value: f64,
    f: f64,
    args: *const f64,
    argc: usize,
    text: *const std::ffi::c_char,
) -> f64 {
    apply_value(value, f, args_slice(args, argc), text)
}

/// `f.call(..)` with 0 arguments at a site whose facts prove the member is the
/// realm's own `call` (NativeMember): no lookup, no value test; `f` is still
/// called through its own [[Call]] ([`function_call`]).
///
/// # Safety
/// `f` and the arguments are live values.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_function_call0(f: f64) -> f64 {
    function_call(f, &[])
}

/// `f.call(..)` with 1 argument at a site whose facts prove the member is the
/// realm's own `call` (NativeMember): no lookup, no value test; `f` is still
/// called through its own [[Call]] ([`function_call`]).
///
/// # Safety
/// `f` and the arguments are live values.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_function_call1(f: f64, a0: f64) -> f64 {
    function_call(f, &[a0])
}

/// `f.call(..)` with 2 arguments at a site whose facts prove the member is the
/// realm's own `call` (NativeMember): no lookup, no value test; `f` is still
/// called through its own [[Call]] ([`function_call`]).
///
/// # Safety
/// `f` and the arguments are live values.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_function_call2(f: f64, a0: f64, a1: f64) -> f64 {
    function_call(f, &[a0, a1])
}

/// `f.call(..)` with 3 arguments at a site whose facts prove the member is the
/// realm's own `call` (NativeMember): no lookup, no value test; `f` is still
/// called through its own [[Call]] ([`function_call`]).
///
/// # Safety
/// `f` and the arguments are live values.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_function_call3(f: f64, a0: f64, a1: f64, a2: f64) -> f64 {
    function_call(f, &[a0, a1, a2])
}

/// `f.call(..)` with 4 arguments at a site whose facts prove the member is the
/// realm's own `call` (NativeMember): no lookup, no value test; `f` is still
/// called through its own [[Call]] ([`function_call`]).
///
/// # Safety
/// `f` and the arguments are live values.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_function_call4(
    f: f64,
    a0: f64,
    a1: f64,
    a2: f64,
    a3: f64,
) -> f64 {
    function_call(f, &[a0, a1, a2, a3])
}

/// [`js_function_call0`] past four arguments.
///
/// # Safety
/// `f` is a live value; `args` holds `argc` values.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_function_call_n(f: f64, args: *const f64, argc: usize) -> f64 {
    function_call(f, args_slice(args, argc))
}

/// `f.apply(this, list)` at a site whose facts prove the member is the
/// realm's own `apply` (NativeMember): [`function_apply`].
///
/// # Safety
/// `f`, `this` and `list` are live values.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_function_apply(f: f64, this: f64, list: f64) -> f64 {
    function_apply(f, this, list)
}

/// The fused `f.call(args..)` site, taken when no argument can observe when
/// the member is read (`args_may_observe_lookup`): ONE call that reads the
/// member and calls it. A function whose own record proves it inherits
/// `call` from %Function.prototype% (function layout, that prototype, no
/// own `call`/`apply`/`bind`: [`inherits_function_members`]) reads the
/// realm's own `call`, which the lock (DEC 250) keeps there: no slot read,
/// no value test, and `f` is entered directly ([`enter_call`]) or through
/// [`function_call`]. Any other receiver reads the member as the split
/// site's lookup does and calls the value ([`member_decline`]).
#[inline(always)]
unsafe fn member_call(
    dir: *const u8,
    f: f64,
    args: &[f64],
    key: *const u64,
    method_id: i64,
    text: *const std::ffi::c_char,
) -> f64 {
    if inherits_function_members(dir, f) {
        if let Some(value) = enter_call(f, args) {
            return value;
        }
        return function_call(f, args);
    }
    member_decline(dir, f, args, key, method_id, text, false)
}

/// The fused `f.apply(this, list)` site: [`member_call`] with the realm's
/// own `apply` ([`enter_apply`], else [`function_apply`]); absent arguments
/// are `undefined`, further ones were evaluated and are ignored.
#[inline(always)]
unsafe fn member_apply(
    dir: *const u8,
    f: f64,
    args: &[f64],
    key: *const u64,
    method_id: i64,
    text: *const std::ffi::c_char,
) -> f64 {
    if inherits_function_members(dir, f) {
        let this = args.first().copied().unwrap_or(UNDEFINED);
        let list = args.get(1).copied().unwrap_or(UNDEFINED);
        if let Some(value) = enter_apply(f, this, list) {
            return value;
        }
        return function_apply(f, this, list);
    }
    member_decline(dir, f, args, key, method_id, text, true)
}

/// A fused site's receiver that is not a plain function: the member read of
/// the split site's lookup ([`js_function_member_lookup`]'s decline: a
/// getter, a Proxy trap or a nullish receiver's TypeError runs now; the
/// arguments ran no code, so the later read is unobservable), then its call
/// half. The receiver and the arguments are held across the read.
#[cold]
#[inline(never)]
unsafe fn member_decline(
    dir: *const u8,
    f: f64,
    args: &[f64],
    key: *const u64,
    method_id: i64,
    text: *const std::ffi::c_char,
    apply: bool,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let recv = scope.root_nanbox_f64(f);
    let held = scope.root_nanbox_f64_slice(args);
    let value = function_member_decline(dir, f, key, method_id);
    let f = recv.get_nanbox_f64();
    let args: Vec<f64> = held.iter().map(|h| h.get_nanbox_f64()).collect();
    if apply {
        apply_value(value, f, &args, text)
    } else {
        call_value(value, f, &args, text)
    }
}

/// The fused `f.call(..)` site with 0 arguments: [`member_call`].
///
/// # Safety
/// `dir` is this agent's directory; `f` and the arguments are live values;
/// `key` is the site key's string handle; `text` is null or a static
/// NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_call_member0(
    dir: *const u8,
    f: f64,
    key: *const u64,
    method_id: i64,
    text: *const std::ffi::c_char,
) -> f64 {
    member_call(dir, f, &[], key, method_id, text)
}

/// The fused `f.call(..)` site with 1 argument: [`member_call`].
///
/// # Safety
/// `dir` is this agent's directory; `f` and the arguments are live values;
/// `key` is the site key's string handle; `text` is null or a static
/// NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_call_member1(
    dir: *const u8,
    f: f64,
    a0: f64,
    key: *const u64,
    method_id: i64,
    text: *const std::ffi::c_char,
) -> f64 {
    member_call(dir, f, &[a0], key, method_id, text)
}

/// The fused `f.call(..)` site with 2 arguments: [`member_call`].
///
/// # Safety
/// `dir` is this agent's directory; `f` and the arguments are live values;
/// `key` is the site key's string handle; `text` is null or a static
/// NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_call_member2(
    dir: *const u8,
    f: f64,
    a0: f64,
    a1: f64,
    key: *const u64,
    method_id: i64,
    text: *const std::ffi::c_char,
) -> f64 {
    member_call(dir, f, &[a0, a1], key, method_id, text)
}

/// The fused `f.call(..)` site with 3 arguments: [`member_call`].
///
/// # Safety
/// `dir` is this agent's directory; `f` and the arguments are live values;
/// `key` is the site key's string handle; `text` is null or a static
/// NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_call_member3(
    dir: *const u8,
    f: f64,
    a0: f64,
    a1: f64,
    a2: f64,
    key: *const u64,
    method_id: i64,
    text: *const std::ffi::c_char,
) -> f64 {
    member_call(dir, f, &[a0, a1, a2], key, method_id, text)
}

/// The fused `f.call(..)` site with 4 arguments: [`member_call`].
///
/// # Safety
/// `dir` is this agent's directory; `f` and the arguments are live values;
/// `key` is the site key's string handle; `text` is null or a static
/// NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_call_member4(
    dir: *const u8,
    f: f64,
    a0: f64,
    a1: f64,
    a2: f64,
    a3: f64,
    key: *const u64,
    method_id: i64,
    text: *const std::ffi::c_char,
) -> f64 {
    member_call(dir, f, &[a0, a1, a2, a3], key, method_id, text)
}

/// The fused `f.apply(..)` site with 0 arguments: [`member_apply`].
///
/// # Safety
/// `dir` is this agent's directory; `f` and the arguments are live values;
/// `key` is the site key's string handle; `text` is null or a static
/// NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_apply_member0(
    dir: *const u8,
    f: f64,
    key: *const u64,
    method_id: i64,
    text: *const std::ffi::c_char,
) -> f64 {
    member_apply(dir, f, &[], key, method_id, text)
}

/// The fused `f.apply(..)` site with 1 argument: [`member_apply`].
///
/// # Safety
/// `dir` is this agent's directory; `f` and the arguments are live values;
/// `key` is the site key's string handle; `text` is null or a static
/// NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_apply_member1(
    dir: *const u8,
    f: f64,
    a0: f64,
    key: *const u64,
    method_id: i64,
    text: *const std::ffi::c_char,
) -> f64 {
    member_apply(dir, f, &[a0], key, method_id, text)
}

/// The fused `f.apply(..)` site with 2 arguments: [`member_apply`].
///
/// # Safety
/// `dir` is this agent's directory; `f` and the arguments are live values;
/// `key` is the site key's string handle; `text` is null or a static
/// NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_apply_member2(
    dir: *const u8,
    f: f64,
    a0: f64,
    a1: f64,
    key: *const u64,
    method_id: i64,
    text: *const std::ffi::c_char,
) -> f64 {
    member_apply(dir, f, &[a0, a1], key, method_id, text)
}

/// [`js_call_member0`] past four arguments: `args` holds `argc` values.
///
/// # Safety
/// As [`js_call_member0`]; `args` holds `argc` values.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_call_member_n(
    dir: *const u8,
    f: f64,
    args: *const f64,
    argc: usize,
    key: *const u64,
    method_id: i64,
    text: *const std::ffi::c_char,
) -> f64 {
    member_call(dir, f, args_slice(args, argc), key, method_id, text)
}

/// [`js_apply_member0`] past two arguments: `args` holds `argc` values.
///
/// # Safety
/// As [`js_apply_member0`]; `args` holds `argc` values.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_apply_member_n(
    dir: *const u8,
    f: f64,
    args: *const f64,
    argc: usize,
    key: *const u64,
    method_id: i64,
    text: *const std::ffi::c_char,
) -> f64 {
    member_apply(dir, f, args_slice(args, argc), key, method_id, text)
}

/// `PERRY_VERIFY_FACTS=1` at a site whose facts prove its `call` (`apply`
/// when `apply` is non-zero) member: is the value the site read the realm's
/// own? Non-zero when it is.
///
/// # Safety
/// `value` is a live value.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_function_member_is_intrinsic(value: f64, apply: i32) -> i32 {
    let body = if apply != 0 {
        super::super::global_this::function_prototype_apply_thunk as *const u8
    } else {
        super::super::global_this::js_function_prototype_call_body as *const u8
    };
    i32::from(is_intrinsic_body(value, body))
}
