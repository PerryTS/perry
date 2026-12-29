//! `recv.name(args)` on a typed array or a Node `Buffer` once a prototype of
//! its chain has been written: which member `Get(recv, name)` selects, read
//! from the chain's shapes, and its call.
//!
//! State: the layout words of the kind prototype and of
//! `%TypedArray%.prototype` ([`super::on_declared_layout`]), which every add,
//! delete, redefine, relink and value write moves, and for a Buffer the
//! written bit of `Buffer.prototype`.
//!
//! The selected member is called as itself. Only the builtin function OF THIS
//! NAME may continue as the by-name body, which is the same code; another
//! builtin under the name (`p.reverse = p.sort`) may not.

use super::*;
use crate::gc::{RootedArgs, RuntimeHandleScope};
use crate::object::builtin_proto::{BuiltinProto, prototype_unwritten};
use crate::object::method_call::{js_method_call_value, member_value_is_callable, spec_get_value};
use crate::object::native_call_method::class_holder::{MethodKey, is_non_property_member_name};
use crate::object::native_call_method::throw_member_not_a_function;
use crate::object::typed_array_proto_thunks::builtin_method_code;
use crate::value::{TAG_NULL, TAG_UNDEFINED};

/// A data member the chain's shapes answer.
enum Member {
    /// The own data value of the first holder. Not rooted: valid until the
    /// next allocation.
    Data(u64),
    /// No object of the chain has the key.
    Absent,
    /// The shapes do not decide it (an accessor, an unborn or a foreign
    /// object on the chain): the complete `Get` does.
    Read,
}

/// The declared layout word of each element kind's prototype.
const KIND_WORDS: [u32; 12] = {
    let mut words = [0; 12];
    let mut kind = 0;
    while kind < words.len() {
        words[kind] =
            crate::object::runtime_layouts::typed_array_kind_prototype_word(kind as u8).unwrap();
        kind += 1;
    }
    words
};

/// Whether the prototype chain of typed-array kind `kind` is no longer as
/// declared: its born kind prototype or the born `%TypedArray%.prototype` is
/// off its declared layout. An unborn prototype holds its declaration.
///
/// # Safety
/// The realm's intrinsic prototypes, when bound, are live.
#[inline(always)]
pub(in crate::object) unsafe fn chain_written(kind: u8) -> bool {
    use crate::object::runtime_layouts::TYPED_ARRAY_PROTOTYPE;
    #[cfg(test)]
    if decl_call_sabotaged("unwritten") {
        return false;
    }
    let (kind_proto, shared) = cells::chain(kind);
    (kind_proto != 0 && !on_declared_layout(kind_proto, KIND_WORDS[kind as usize]))
        || (shared != 0 && !on_declared_layout(shared, TYPED_ARRAY_PROTOTYPE::WORD))
}

/// Native host objects have a realm's intrinsics of their own, which the
/// by-name tower reads first.
#[inline(always)]
fn host_realm() -> bool {
    #[cfg(feature = "native-host-objects")]
    return crate::gc::host_active();
    #[cfg(not(feature = "native-host-objects"))]
    false
}

/// `(address, kind)` of `value` when it is a typed array or a Node `Buffer`.
///
/// # Safety
/// `value` is any NaN-boxed value.
#[inline(always)]
unsafe fn view_receiver(value: f64) -> Option<(usize, u8)> {
    let bits = value.to_bits();
    if bits & !POINTER_MASK != POINTER_TAG {
        return None;
    }
    let addr = (bits & POINTER_MASK) as usize;
    Some((addr, view_kind(addr)?))
}

/// The element kind of the typed array or Node `Buffer` at `addr`: a Buffer's
/// chain runs through `Uint8Array.prototype`. `None` for every other cell.
fn view_kind(addr: usize) -> Option<u8> {
    crate::typedarray_hook_slots::lookup_typed_array_kind(addr)
        .or_else(|| crate::buffer::is_node_buffer(addr).then_some(crate::typedarray::KIND_UINT8))
}

/// Is `name` a member `Buffer.prototype` itself declares, on a Node `Buffer`?
/// `buffer_dispatch::dispatch_written_buffer_lookup` answers those.
fn buffer_answers(buffer: bool, name: &str) -> bool {
    buffer && crate::object::native_module::callable_exports::is_buffer_prototype_member(name)
}

/// The code of the builtin that kind `kind`'s chain declares under `name` and
/// that the by-name body stands for.
fn declared_code(kind: u8, name: &str) -> Option<*const u8> {
    builtin_method_code(name, kind == crate::typedarray::KIND_UINT8)
}

/// Is `value` the builtin function the chain declares under `name`?
unsafe fn is_builtin_of(value: u64, kind: u8, name: &str) -> bool {
    if value & !POINTER_MASK != POINTER_TAG {
        return false;
    }
    let addr = (value & POINTER_MASK) as usize;
    if !crate::closure::is_closure_ptr(addr) {
        return false;
    }
    #[cfg(test)]
    if decl_call_sabotaged("any-builtin") {
        return crate::object::builtin_proto::is_builtin_method(f64::from_bits(value));
    }
    crate::closure::closure_info(addr as *const crate::closure::ClosureHeader)
        .is_some_and(|info| declared_code(kind, name) == Some(info.code))
}

/// `name` on the chain of kind `kind` (from `Buffer.prototype` for a Node
/// `Buffer`), one shape probe per object. Only the intrinsic prototypes are
/// read this way; anything else linked into the chain answers
/// [`Member::Read`]. Allocation-free.
unsafe fn chain_member(kind: u8, buffer: bool, name: &[u8]) -> Member {
    let object_proto = crate::array::object_prototype_addr_if_resolved();
    let (Some(kind_proto), Some(ta_proto)) = (kind_prototype(kind), typed_array_prototype()) else {
        return Member::Read;
    };
    if object_proto == 0 {
        return Member::Read;
    }
    let mut obj = kind_proto;
    if buffer && !prototype_unwritten(BuiltinProto::Buffer) {
        obj = (crate::object::builtin_prototype_value("Buffer").to_bits() & POINTER_MASK) as usize;
    }
    loop {
        #[cfg(test)]
        let skipped = (obj == kind_proto && decl_call_sabotaged("skip-kind"))
            || (obj == ta_proto && decl_call_sabotaged("skip-shared"));
        #[cfg(not(test))]
        let skipped = false;
        if !skipped {
            match own_data(obj, name) {
                Some(Some(value)) => return Member::Data(value),
                Some(None) => {}
                None => return Member::Read,
            }
        }
        if obj == object_proto {
            return Member::Absent;
        }
        let Some(link) = prototype_link(obj) else {
            return Member::Read;
        };
        if link == TAG_NULL {
            return Member::Absent;
        }
        // The intrinsics in their declared order: a chain that runs any other
        // way (a cycle through a foreign object included) is the `Get`'s.
        let next = (link & POINTER_MASK) as usize;
        let in_order = next == object_proto
            || (next == ta_proto && obj != ta_proto)
            || (next == kind_proto && obj != ta_proto && obj != kind_proto);
        if link & !POINTER_MASK != POINTER_TAG || !in_order {
            return Member::Read;
        }
        obj = next;
    }
}

/// The builtin body the by-name dispatcher runs for `name`; `None` when it
/// has none. The caller roots the receiver.
///
/// # Safety
/// `addr` is a live typed array or Buffer.
pub(super) unsafe fn builtin_body(addr: usize, name: &str, args: RootedArgs<'_>) -> Option<f64> {
    if crate::buffer::is_registered_buffer(addr) {
        crate::typedarray_hook_slots::buffer_dispatch()(addr, name, args)
    } else {
        crate::typedarray_hook_slots::dispatch_typed_array_method(
            addr as *mut TypedArrayHeader,
            name,
            args,
        )
    }
}

/// `Call(Get(recv, name), recv, args)` for the typed array or Buffer `recv` at
/// `addr` whose chain, or own property bag, no longer lets the name alone
/// decide. `own` says that the receiver's own properties take part. `None`:
/// the caller's by-name path answers (the member is the builtin of this name
/// without a body here, or no one declares or holds the name).
///
/// # Safety
/// `recv` and `args` are live at the call.
#[cold]
#[inline(never)]
unsafe fn written_call(
    recv: f64,
    addr: usize,
    kind: u8,
    own: bool,
    key: &MethodKey<'_>,
    name: &str,
    args: &[f64],
) -> Option<f64> {
    let buffer = crate::buffer::is_node_buffer(addr);
    if host_realm() || is_non_property_member_name(name.as_bytes()) || buffer_answers(buffer, name)
    {
        return None;
    }
    // `addr` stays valid: no byte cell moves, and `recv` is rooted here.
    let scope = RuntimeHandleScope::new();
    let recv = scope.root_nanbox_f64(recv);
    let _buffer = unsafe { scope.hold_buffer(args.as_ptr(), args.len()) };
    let args = scope.root_args(args);
    let member = if own {
        Member::Read
    } else {
        chain_member(kind, buffer, name.as_bytes())
    };
    // The name can be a heap string's bytes, and a getter can collect.
    let kept;
    let (name, selected) = match member {
        Member::Data(value) => (name, value),
        Member::Absent if declared_code(kind, name).is_none() => return None,
        Member::Absent => (name, TAG_UNDEFINED),
        Member::Read => {
            kept = crate::string::OwnedStringBytes::copy_from_slice(name.as_bytes());
            let name = std::str::from_utf8_unchecked(kept.as_bytes());
            let value = spec_get_value(recv.get_nanbox_f64(), name.as_bytes());
            (name, value.to_bits())
        }
    };
    if is_builtin_of(selected, kind, name) {
        return builtin_body(addr, name, args);
    }
    let method = scope.root_nanbox_f64(f64::from_bits(selected));
    if !member_value_is_callable(method.get_nanbox_f64()) {
        throw_member_not_a_function(key, "", name);
    }
    let args = args.to_vec();
    Some(js_method_call_value(
        method.get_nanbox_f64(),
        recv.get_nanbox_f64(),
        args.as_ptr(),
        args.len(),
    ))
}

/// The by-name tower's call on a bag-less typed array ([`written_call`]) when
/// its chain is written; `None` from two compares otherwise.
///
/// # Safety
/// As [`super::try_declared_chain_call`].
#[inline(always)]
pub(super) unsafe fn bagless_call(
    recv: f64,
    addr: usize,
    kind: u8,
    key: &MethodKey<'_>,
    name: &str,
    args: &[f64],
) -> Option<f64> {
    if !chain_written(kind) {
        return None;
    }
    written_call(recv, addr, kind, false, key, name, args)
}

/// The tower's call on a typed array with a property bag or on a Node Buffer,
/// once the tower has asked for a user method of the receiver's own: `None`
/// while the chain is as declared and the receiver holds neither `name` nor a
/// `[[Prototype]]` of its own (`held`).
///
/// # Safety
/// `recv` is the live byte cell at `addr`; `args` reads the call's arguments
/// from their roots.
pub(in crate::object) unsafe fn bagged_call(
    recv: f64,
    addr: usize,
    held: OwnState,
    key: &MethodKey<'_>,
    name: &str,
    args: impl FnOnce() -> Vec<f64>,
) -> Option<f64> {
    let kind = view_kind(addr)?;
    let own = held.relinked || held.name;
    if !own && !receiver_chain_written(addr, kind) {
        return None;
    }
    written_call(recv, addr, kind, own, key, name, &args())
}

/// What the by-name tower asks of its receiver before its own-member probes.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::object) enum ViewState {
    /// No byte cell.
    NoView,
    /// A typed array or a Node Buffer whose prototype chain is as declared and
    /// which has neither the name nor a `[[Prototype]]` of its own: the
    /// builtin of the name, or whatever the caller does without one.
    Declared,
    /// Any other byte cell.
    Ask,
}

/// The [`ViewState`] of `recv` for a call of `name`. Every own property,
/// accessor and `[[Prototype]]` of a byte cell lives in its one property bag,
/// so a bag whose shape lacks both keys is the whole answer.
///
/// # Safety
/// `recv` is any NaN-boxed value.
pub(in crate::object) unsafe fn view_state(recv: f64, name: &str) -> ViewState {
    use crate::buffer::store::{PROTOTYPE_KEY, bag, bag_lacks_each};
    let bits = recv.to_bits();
    if bits & !POINTER_MASK != POINTER_TAG {
        return ViewState::NoView;
    }
    let addr = (bits & POINTER_MASK) as usize;
    let Some(cell) = crate::buffer::header::ByteCell::admit(addr) else {
        return ViewState::NoView;
    };
    let buffer =
        cell.obj_type() & !crate::codegen_abi::BYTES_TYPE_VIEW == crate::gc::GC_TYPE_BUFFER;
    let kind = if buffer {
        crate::typedarray::KIND_UINT8
    } else if let Some(array) = crate::byte_cell_support::TypedArrayCell::of_cell(cell) {
        array.kind()
    } else {
        return ViewState::Ask;
    };
    if chain_written(kind) || (buffer && !prototype_unwritten(BuiltinProto::Buffer)) {
        return ViewState::Ask;
    }
    let bag = bag(addr);
    let bare = bag.is_null() || bag_lacks_each(bag, [name.as_bytes(), PROTOTYPE_KEY.as_bytes()]);
    #[cfg(test)]
    let bare = bare || decl_call_sabotaged("skip-own");
    if bare {
        ViewState::Declared
    } else {
        ViewState::Ask
    }
}

/// What a byte cell's property bag holds for a method call.
#[derive(Clone, Copy)]
pub(in crate::object) struct OwnState {
    /// The method's name, as a value.
    name: bool,
    /// A `[[Prototype]]` of its own.
    pub(in crate::object) relinked: bool,
}

/// The [`OwnState`] of the cell at `addr` for `name`: one walk of its bag's
/// key list when it has neither.
///
/// # Safety
/// `addr` is a live byte cell.
#[inline(never)]
pub(in crate::object) unsafe fn own_state(addr: usize, name: &str) -> OwnState {
    use crate::buffer::store::{PROTOTYPE_KEY, bag, bag_holds, bag_lacks_each};
    let bag = bag(addr);
    let keys = [name.as_bytes(), PROTOTYPE_KEY.as_bytes()];
    let [name, relinked] = if bag.is_null() || bag_lacks_each(bag, keys) {
        [false; 2]
    } else {
        keys.map(|key| bag_holds(bag, key))
    };
    OwnState { name, relinked }
}

/// [`chain_written`], with `Buffer.prototype` in front for a Node Buffer.
#[inline(always)]
unsafe fn receiver_chain_written(addr: usize, kind: u8) -> bool {
    chain_written(kind)
        || (!prototype_unwritten(BuiltinProto::Buffer) && crate::buffer::is_node_buffer(addr))
}

/// What the lookup half of a method call knows before the arguments run.
pub(in crate::object) enum Lookup {
    /// The method `Get` selected, to be called after the arguments.
    Method(f64),
    /// The builtin of this name, on a chain nothing has written: the call half
    /// runs its body ([`looked_up_builtin_call`]) or takes the function
    /// ([`declared_builtin_value`]). Nothing was allocated and no code ran.
    Declared,
}

/// `Get(recv, name)` of a method call whose arguments can run code, performed
/// before them (ECMA-262 13.3.6.1), for a typed array or a Node Buffer whose
/// own accessors the caller has answered. `None`: any other receiver, a member
/// `Buffer.prototype` declares, or a name no one declares or holds.
///
/// # Safety
/// `recv` is any NaN-boxed value; `name` is valid until the next allocation.
pub(in crate::object) unsafe fn lookup_before_arguments(recv: f64, name: &[u8]) -> Option<Lookup> {
    let (addr, kind) = view_receiver(recv)?;
    let name = std::str::from_utf8(name).ok()?;
    let buffer = crate::buffer::is_node_buffer(addr);
    if host_realm() || is_non_property_member_name(name.as_bytes()) || buffer_answers(buffer, name)
    {
        return None;
    }
    let held = own_state(addr, name);
    let own = held.relinked || held.name;
    if !own && !receiver_chain_written(addr, kind) {
        return declared_code(kind, name).map(|_| Lookup::Declared);
    }
    let member = if own {
        Member::Read
    } else {
        chain_member(kind, buffer, name.as_bytes())
    };
    let selected = match member {
        Member::Data(value) => f64::from_bits(value),
        Member::Absent if declared_code(kind, name).is_none() => return None,
        Member::Absent => f64::from_bits(TAG_UNDEFINED),
        Member::Read => spec_get_value(recv, name.as_bytes()),
    };
    Some(Lookup::Method(selected))
}

/// The text a call site's dispatch id names. A heap key's bytes are valid until
/// the next allocation.
unsafe fn dispatch_name(
    method_id: i64,
    scratch: &mut [u8; crate::value::SHORT_STRING_MAX_LEN],
) -> Option<&str> {
    let name = crate::string::perry_string_ref_from_dispatch_id(method_id, scratch)?;
    std::str::from_utf8(std::slice::from_raw_parts(name.ptr, name.len)).ok()
}

/// The builtin `name` of `%TypedArray%.prototype` from its declared slot, for
/// a born prototype on its declared layout, whose slots hold their birth
/// fills. `None` when it is unborn, or declares no such method.
///
/// # Safety
/// No prototype of the chain is written, with nothing run since.
unsafe fn declared_slot(kind: u8, name: &str) -> Option<f64> {
    use crate::object::runtime_layouts::TYPED_ARRAY_PROTOTYPE;
    let position = crate::object::typed_array_proto_thunks::method_position(name)?;
    let (_, shared) = cells::chain(kind);
    if shared == 0 || !on_declared_layout(shared, TYPED_ARRAY_PROTOTYPE::WORD) {
        return None;
    }
    let slot = (*(*TYPED_ARRAY_PROTOTYPE::desc()).keys.add(position as usize)).slot as usize;
    let value = *crate::meta_slots_of!(crate::meta_obj_runtime_born!(shared as *mut ObjectHeader))
        .add(slot);
    debug_assert!(is_builtin_of(value, kind, name));
    Some(f64::from_bits(value))
}

/// The function a [`Lookup::Declared`] answer stands for, read before the
/// arguments: for a call site whose call half dispatches by name with a lookup
/// of its own, which an argument could change. `None` for a receiver or a name
/// that never answers `Declared`.
///
/// # Safety
/// `recv` is the value [`lookup_before_arguments`] was asked for, with nothing
/// run since.
pub(in crate::object) unsafe fn declared_builtin_value(recv: f64, method_id: i64) -> Option<f64> {
    let (addr, kind) = view_receiver(recv)?;
    let mut scratch = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    let name = dispatch_name(method_id, &mut scratch)?;
    if host_realm() || buffer_answers(crate::buffer::is_node_buffer(addr), name) {
        return None;
    }
    if let Some(value) = declared_slot(kind, name) {
        return Some(value);
    }
    declared_code(kind, name)?;
    Some(match chain_member(kind, false, name.as_bytes()) {
        Member::Data(value) => f64::from_bits(value),
        _ => spec_get_value(recv, name.as_bytes()),
    })
}

/// The call half of a [`Lookup::Declared`] answer: the builtin's body, without
/// asking the chain again, since an argument may have written it after the
/// lookup. `None` for a receiver or a name that never answers `Declared`.
///
/// # Safety
/// `recv` and the `argc` values at `args_ptr` are live at the call.
#[inline]
pub(in crate::object) unsafe fn looked_up_builtin_call(
    recv: f64,
    method_id: i64,
    args_ptr: *const f64,
    argc: usize,
) -> Option<f64> {
    let (addr, kind) = view_receiver(recv)?;
    #[cfg(test)]
    if decl_call_sabotaged("ask-again") {
        return None;
    }
    let mut scratch = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    let name = dispatch_name(method_id, &mut scratch)?;
    if host_realm()
        || declared_code(kind, name).is_none()
        || buffer_answers(crate::buffer::is_node_buffer(addr), name)
    {
        return None;
    }
    let scope = RuntimeHandleScope::new();
    let _receiver = scope.root_nanbox_f64(recv);
    let _buffer = unsafe { scope.hold_buffer(args_ptr, argc) };
    builtin_body(addr, name, scope.root_args_raw(args_ptr, argc))
}
