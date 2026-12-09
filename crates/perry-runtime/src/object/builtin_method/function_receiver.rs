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
    if let Some(value) = crate::object::shapes::coloured_intrinsic_member(
        dir,
        proto,
        (member >> 32) as u32,
        member as u32,
    ) && inherits_function_members(dir, recv)
    {
        return value;
    }
    function_member_decline(dir, recv, key, method_id)
}

/// [`js_function_member_lookup`]'s decline: the site key's atom (the
/// handle's word, the value the site would have loaded) and its hash (the
/// atom's recorded hash, else the FNV-1a of its text: the hash codegen
/// emits for a site key), then [`super::js_bm_lookup`] as for any function
/// family site.
#[cold]
#[inline(never)]
unsafe extern "C-unwind" fn function_member_decline(
    dir: *const u8,
    recv: f64,
    key: *const u64,
    method_id: i64,
) -> f64 {
    let key_bits = *key;
    let hash = if key_bits & !POINTER_MASK == crate::value::STRING_TAG {
        let s = (key_bits & POINTER_MASK) as *const crate::StringHeader;
        if crate::string::is_property_atom(s) {
            crate::string::property_atom_hash(s)
        } else {
            crate::object::key_bytes_hash(crate::string::string_data(s), (*s).byte_len as usize)
        }
    } else {
        let mut scratch = [0u8; crate::value::SHORT_STRING_MAX_LEN];
        crate::string::perry_string_ref_from_dispatch_id(method_id, &mut scratch)
            .map_or(0, |name| crate::object::key_bytes_hash(name.ptr, name.len))
    };
    super::js_bm_lookup(dir, recv, key_bits, hash, method_id, super::FAMILY_FUNCTION)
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

/// A sealed native constructor's inherited intrinsic is captured before
/// argument evaluation. Arguments can relink the constructor or shadow the
/// method afterwards; the call still uses the value read here.
#[inline(always)]
pub(super) unsafe fn lookup_value(recv: f64, name: &[u8], direct: f64) -> Option<f64> {
    let header = heap_cell(recv)?;
    if (*header).obj_type != crate::gc::GC_TYPE_CLOSURE {
        return None;
    }
    let closure = raw(recv) as *const crate::closure::ClosureHeader;
    // Preserve the ordinary function lookup's existing direct answer. Only
    // the native proof needs to retain a concrete intrinsic across arguments.
    if function_inherits(closure, name) {
        if !pristine(BuiltinProto::Function) {
            return None;
        }
        // `f.call` / `f.apply` is read once, before the arguments, and the
        // value read is called: the answer is the realm's own `call` or
        // `apply` (the pristine prototype's slot), whose body the call half
        // enters directly. An argument that shadows the key afterwards does
        // not change the value read.
        if name != b"call" && name != b"apply" {
            return Some(direct);
        }
    } else if !crate::closure::native_constructor::inherits_function(closure, name)
        || !pristine(BuiltinProto::Function)
    {
        return None;
    }
    // The static FUNCTION_PROTOTYPE layout's apply/bind/call positions.
    let slot = match name {
        b"apply" => perry_abi::FUNCTION_PROTO_APPLY_SLOT,
        b"bind" => perry_abi::FUNCTION_PROTO_BIND_SLOT,
        b"call" => perry_abi::FUNCTION_PROTO_CALL_SLOT,
        _ => return None,
    };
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

/// `recv.call(args…)` on a function `function_ok` admitted (its shape
/// inherits `call` from the pristine `Function.prototype`, so the method is
/// the realm's own): the realm's `hasOwnProperty` target is that body with
/// `this = a0`, a compiled body is entered directly, anything else takes the
/// intrinsic's explicit-`this` call. Nothing is kept.
#[inline(never)]
pub(super) unsafe fn function_call(recv: f64, args: &[f64]) -> f64 {
    if let Some(value) = super::super::global_this::has_own_property_call(recv, args) {
        return value;
    }
    if let Some(value) = super::super::native_call_method::compiled_target_call(
        false,
        recv,
        args.as_ptr(),
        args.len(),
    ) {
        return value;
    }
    let this = args.first().copied().unwrap_or(UNDEFINED);
    super::super::native_call_method::call_function_with_explicit_this(
        recv,
        this,
        args.get(1..).unwrap_or(&[]),
    )
}
