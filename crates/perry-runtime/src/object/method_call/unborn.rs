//! The chain step of [`chain_read_code`](super::chain_read_code) past a
//! builtin prototype the realm has not born.
//!
//! "Can this read run code?" is a question: it must not birth an intrinsic.
//! A birth allocates and can collect, and a program whose realm does not
//! reach the prototype carries no layout for it (`undefined_runtime_layout`):
//! `getSystemErrorMap().values()` in a program that never names `Map`.
//!
//! Every route to a reference of an intrinsic prototype births it first, so
//! an unborn one is unwritten: its own keys are its declaration's, none of
//! them a program getter, and its [[Prototype]] is the declared one. The walk
//! continues there, at the first prototype the realm has born.

use crate::object::runtime_layouts::{self as rl, declared_key, DeclaredKey, LayoutAtom};
use crate::object::{BuiltinConstructorIdentity as Identity, ObjectHeader};
use std::sync::atomic::Ordering;

/// Where the walk for a name goes on past an unborn builtin prototype.
pub(super) enum Past {
    /// At this born prototype.
    At(f64),
    /// Nowhere: the lookup ends without running program code.
    End,
}

/// Is the prototype of builtin family `identity` unborn?
pub(super) fn is_unborn(identity: Identity) -> bool {
    born(identity).is_none()
}

fn born(identity: Identity) -> Option<usize> {
    let addr = crate::array::intrinsic_prototype_addr_if_bound(identity);
    (addr != 0).then_some(addr)
}

/// Past the unborn prototypes declared by `atoms`, nearest first, whose last
/// one links to `parent` (`%Object.prototype%` when none).
fn past(atoms: &[&[LayoutAtom]], parent: Option<usize>, name: &[u8]) -> Past {
    if atoms
        .iter()
        .any(|atoms| declared_key(atoms, name) != DeclaredKey::Absent)
    {
        return Past::End;
    }
    let object = crate::array::object_prototype_addr_if_resolved();
    match parent.or((object != 0).then_some(object)) {
        Some(addr) => Past::At(crate::value::js_nanbox_pointer(addr as i64)),
        None => Past::End,
    }
}

/// The step past the [[Prototype]] of the cell at `addr` for `name`, when
/// that prototype is an unborn intrinsic. `None` when it is born, when the
/// cell has a [[Prototype]] of its own, when the unborn one declares `name`
/// as an accessor a read may have to run (`f.caller`, `o.__proto__`), and for
/// every kind whose prototype needs no layout of the program: the caller
/// takes the ordinary step.
///
/// Under a host the defaults are the cell's creation realm's, which this
/// thread's words do not describe: it declines there.
///
/// # Safety
/// `addr` is a live heap cell.
pub(super) unsafe fn past_unborn_prototype(addr: usize, name: &[u8]) -> Option<Past> {
    if cfg!(feature = "native-host-objects") {
        return None;
    }
    let kind = crate::value::addr_class::try_read_gc_header(addr)?.obj_type;
    if crate::gc_type_is_object!(kind) {
        return (name != b"__proto__" && on_unborn_object_prototype(addr)).then_some(Past::End);
    }
    if kind == crate::gc::GC_TYPE_CLOSURE {
        // No generator or async function prototype is reachable before
        // `%Function.prototype%` is born: its reflection births both.
        if crate::closure::shape::FUNCTION_PROTOTYPE_PTR.load(Ordering::Acquire) != 0
            || declared_key(rl::FUNCTION_PROTOTYPE::ATOMS, name) == DeclaredKey::Other
            || crate::object::class_value::class_value_id_bits(
                crate::value::js_nanbox_pointer(addr as i64).to_bits(),
            )
            .is_some()
            || crate::object::global_this::is_unborn_lazy_constructor(addr)
            || crate::closure::closure_static_prototype(addr).is_some()
        {
            return None;
        }
        return Some(past(&[rl::FUNCTION_PROTOTYPE::ATOMS], None, name));
    }
    if kind == crate::gc_array_type_pat!() {
        let latched = crate::object::prototype_chain::array_static_proto_recorded();
        return (!latched && is_unborn(Identity::Array))
            .then(|| past(&[rl::ARRAY_PROTOTYPE_NAMED::ATOMS], None, name));
    }
    let typed = crate::typedarray_hook_slots::lookup_typed_array_kind(addr);
    let is_error = kind == crate::gc::GC_TYPE_ERROR;
    if typed.is_none()
        && !is_error
        && kind != crate::gc::GC_TYPE_MAP
        && kind != crate::gc::GC_TYPE_SET
    {
        return None;
    }
    if crate::object::prototype_chain::object_static_prototype(addr).is_some() {
        return None;
    }
    if let Some(kind) = typed {
        if crate::buffer::is_node_buffer(addr)
            || crate::object::typed_array_chain::kind_prototype(kind).is_some()
        {
            return None;
        }
        let own = rl::typed_array_kind_prototype_atoms(kind)?;
        let parent = crate::object::TYPED_ARRAY_INTRINSIC_PROTO_PTR.load(Ordering::Acquire);
        return Some(if parent == 0 {
            past(&[own, rl::TYPED_ARRAY_PROTOTYPE::ATOMS], None, name)
        } else {
            past(&[own], Some(parent as usize), name)
        });
    }
    if is_error {
        let kind = (*(addr as *const crate::error::ErrorHeader)).error_kind;
        if born(crate::object::error_kind_identity(kind)).is_some() {
            return None;
        }
        return Some(match born(Identity::Error) {
            // The own keys of a native error's prototype (ECMA-262 20.5.6.3).
            Some(_) if matches!(name, b"constructor" | b"name" | b"message") => Past::End,
            Some(error) => past(&[], Some(error), name),
            None => past(&[rl::ERROR_PROTOTYPE::ATOMS], None, name),
        });
    }
    let (identity, atoms) = if kind == crate::gc::GC_TYPE_MAP {
        (Identity::Map, rl::MAP_PROTOTYPE::ATOMS)
    } else {
        (Identity::Set, rl::SET_PROTOTYPE::ATOMS)
    };
    is_unborn(identity).then(|| past(&[atoms], None, name))
}

/// Is the [[Prototype]] of the plain ordinary object at `addr` the realm's
/// `%Object.prototype%`, not born yet?
unsafe fn on_unborn_object_prototype(addr: usize) -> bool {
    use crate::object::shapes as s;
    if crate::object::OBJECT_INTRINSIC_PTR.load(Ordering::Acquire) != 0 {
        return false;
    }
    let obj = addr as *const ObjectHeader;
    let default_link =
        s::shape_record_of_receiver((s::object_shape_stamp(obj)).0).is_some_and(|record| {
            record.object_kind().is_ordinary_family()
                && record.weak_collection_brand().is_none()
                && record.proto_id() == s::PROTO_ID_DEFAULT
        });
    default_link
        && ((*obj).class_id == 0 || s::object_is_plain_record(obj))
        && crate::object::prototype_chain::object_static_prototype(addr).is_none()
}
