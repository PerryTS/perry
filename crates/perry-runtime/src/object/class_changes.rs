//! Did the program change a class since its definition?
//!
//! A worker evaluates a class of a function again, so it has the members the
//! class body declares. One that was replaced, deleted or added afterwards, on
//! the class or on its prototype, would silently be the old one there.
//!
//! Nothing here allocates on the heap: the copy to a thread holds raw pointers.

use crate::closure::{ClosureHeader, is_closure_bits};
use crate::object::accessor_pair::{Accessor, own_accessor};
use crate::object::{ObjectHeader, class_registry, field_get_set, key_attrs};
use crate::value::{JSValue, TAG_HOLE};

enum Member {
    Data { bits: u64, enumerable: bool },
    Accessor(Accessor),
}

/// The own string-keyed members of `obj`, without the runtime's and private ones.
unsafe fn members(obj: *const ObjectHeader) -> Vec<(Vec<u8>, Member)> {
    let view = crate::object::object_keys(obj);
    let mut short = [0; crate::value::SHORT_STRING_MAX_LEN];
    let mut found = Vec::new();
    for i in 0..view.count() {
        let keys = view.arr();
        let key = crate::array::js_array_get(keys, i);
        if key.bits() == TAG_HOLE || crate::object::key_view::position_is_hole(obj, view, i) {
            continue;
        }
        let Some(name) = crate::string::js_string_key_bytes(key, &mut short) else {
            continue;
        };
        let entry = key_attrs::keys_entry(keys, i);
        if key_attrs::entry_is_private(entry)
            || name.starts_with(b"#<perry:")
            || name == field_get_set::CTOR_CAPS_KEY
        {
            continue;
        }
        let member = match own_accessor(obj as usize, name) {
            Some(pair) => Member::Accessor(pair),
            None => Member::Data {
                bits: crate::object::js_object_get_key_field(obj, i).bits(),
                enumerable: entry & key_attrs::ENTRY_NON_ENUMERABLE == 0,
            },
        };
        found.push((name.to_vec(), member));
    }
    found
}

/// What a class body gives one own member.
enum Declared {
    /// The entry of its function object.
    Method(Option<usize>),
    /// The compiled getter and setter, 0 for none.
    Accessor(usize, usize),
    Length(u32),
    Name(String),
    Constructor,
}

unsafe fn static_members(class_id: u32) -> Vec<(Vec<u8>, Declared)> {
    let methods = class_registry::class_own_string_member_names(class_id, true);
    let mut declared: Vec<_> = methods
        .into_iter()
        .filter_map(|name| {
            let code = class_registry::class_own_static_method_code_bytes(class_id, &name);
            let member = code.map(|code| Declared::Method(Some(code))).or_else(|| {
                class_registry::class_registered_static_accessor_ptrs_bytes(class_id, &name)
                    .map(|(get, set)| Declared::Accessor(get, set))
            })?;
            Some((name, member))
        })
        .collect();
    let owns = crate::object::class_value::static_member_owns;
    if let Some(length) = class_registry::class_length_for_id(class_id)
        && !owns(class_id, "length")
    {
        declared.push((b"length".to_vec(), Declared::Length(length)));
    }
    if let Some(name) = class_registry::class_name_for_id(class_id)
        && !owns(class_id, "name")
    {
        declared.push((b"name".to_vec(), Declared::Name(name)));
    }
    declared
}

fn prototype_members(class_id: u32) -> Vec<(Vec<u8>, Declared)> {
    let members = class_registry::class_prototype_member_names(class_id);
    let mut declared: Vec<_> = members
        .into_iter()
        .map(|member| {
            let what = if member.accessor {
                let (get, set) = class_registry::class_own_accessor_ptrs_at(class_id, member.at)
                    .unwrap_or_default();
                Declared::Accessor(get, set)
            } else {
                Declared::Method(class_registry::class_method_entry_bytes(
                    class_id,
                    &member.name,
                ))
            };
            (member.name, what)
        })
        .collect();
    // A `constructor()` method of the class body is the class itself.
    declared.retain(|(name, _)| name != b"constructor");
    declared.push((b"constructor".to_vec(), Declared::Constructor));
    declared
}

unsafe fn runs(function: u64, code: usize) -> bool {
    is_closure_bits(function)
        && (*JSValue::from_bits(function).as_pointer::<ClosureHeader>()).info as usize == code
}

/// Is a getter or setter still the compiled `code`?
unsafe fn half(code: usize, compiled: usize, function: u64) -> bool {
    if code == 0 || compiled != 0 {
        return compiled == code && (code != 0 || function == 0);
    }
    is_closure_bits(function)
        && class_registry::class_accessor_source_func_ptr(
            JSValue::from_bits(function).as_pointer::<ClosureHeader>(),
        ) == Some(code)
}

/// `class` is the class object, which `constructor` holds.
unsafe fn unchanged(member: &Member, declared: &Declared, class: u64) -> bool {
    let bits = match (member, declared) {
        (Member::Accessor(pair), Declared::Accessor(get, set)) => {
            return half(*get, pair.raw_get | pair.static_get, pair.get)
                && half(*set, pair.raw_set | pair.static_set, pair.set);
        }
        (Member::Data { bits, .. }, _) => *bits,
        _ => return false,
    };
    match declared {
        Declared::Method(code) => code.is_some_and(|code| runs(bits, code)),
        Declared::Length(length) => {
            let is = crate::object::js_object_is(f64::from_bits(bits), f64::from(*length));
            is.to_bits() == crate::value::TAG_TRUE
        }
        Declared::Name(name) => {
            let mut short = [0; crate::value::SHORT_STRING_MAX_LEN];
            crate::string::js_string_key_bytes(JSValue::from_bits(bits), &mut short)
                == Some(name.as_bytes())
        }
        Declared::Constructor => bits == class,
        Declared::Accessor(..) => false,
    }
}

/// Has the holder of `own` other members than `declared`? `crosses` says which
/// data members reach the worker by their value.
unsafe fn differ(
    own: &[(Vec<u8>, Member)],
    declared: &[(Vec<u8>, Declared)],
    class: u64,
    crosses: impl Fn(&[u8]) -> bool,
) -> bool {
    let kept = own.iter().all(|(name, member)| {
        matches!(
            member,
            Member::Data {
                enumerable: true,
                ..
            }
        ) && crosses(name)
            || declared
                .iter()
                .any(|(known, what)| known == name && unchanged(member, what, class))
    });
    let has = |name: &[u8]| own.iter().any(|(known, _)| known == name);
    !kept || !declared.iter().all(|(name, _)| has(name))
}

/// # Safety
/// `obj` is a live class object of this agent, an evaluation of `class_id`.
#[cold]
#[optimize(size)]
pub(crate) unsafe fn changed(obj: *const ObjectHeader, class_id: u32) -> bool {
    let class = JSValue::pointer(obj.cast()).bits();
    // Before the first read of `C.prototype` nothing can have changed it.
    let prototype = field_get_set::class_object_materialized_prototype(obj);
    differ(&members(obj), &static_members(class_id), class, |_| true)
        || prototype.is_some_and(|prototype| prototype_changed(prototype, class_id, class))
}

unsafe fn prototype_changed(prototype: *const ObjectHeader, class_id: u32, class: u64) -> bool {
    let declared = prototype_members(class_id);
    let own = without_computed(members(prototype), &declared, class_id);
    differ(&own, &declared, class, |_| false)
}

/// The members of a class that may have computed ones, which are known by their
/// key alone: there, an unknown member counts as computed.
fn without_computed(
    mut own: Vec<(Vec<u8>, Member)>,
    declared: &[(Vec<u8>, Declared)],
    class_id: u32,
) -> Vec<(Vec<u8>, Member)> {
    let class = class_registry::declarations::class_declaration(class_id);
    if class.is_some_and(|class| class.has_computed_members()) {
        own.retain(|(name, _)| declared.iter().any(|(known, _)| known == name));
    }
    own
}

/// [`changed`] for the first evaluation of a class of a function, which is the
/// function object of the class. Only its declared static fields cross.
///
/// # Safety
/// `function` is a live class function object of this agent.
#[cold]
#[optimize(size)]
pub(crate) unsafe fn first_evaluation_changed(
    function: *const ClosureHeader,
    class_id: u32,
) -> bool {
    let class = JSValue::pointer(function.cast()).bits();
    let declared = static_members(class_id);
    let own = members(crate::closure::props::bag_of(function as usize));
    let mut own = without_computed(own, &declared, class_id);
    // Neither writable nor configurable.
    own.retain(|(name, _)| name != b"prototype");
    let field = |name: &[u8]| {
        class_registry::inherited_evaluation::is_declared_static_field(class_id, name)
    };
    let prototype = class_registry::class_decl_prototype_object(class_id);
    differ(&own, &declared, class, field)
        || !prototype.is_null() && prototype_changed(prototype, class_id, class)
}
