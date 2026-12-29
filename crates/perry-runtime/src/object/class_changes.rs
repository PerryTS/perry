//! Did the program change a class since its definition?
//!
//! A worker evaluates a class of a function again, so it has the members the
//! class body declares. One that was replaced, deleted or added afterwards, on
//! the class or on its prototype, would silently be the old one there.
//!
//! Nothing here allocates on the heap: the copy to a thread holds raw pointers.

use crate::closure::{ClosureHeader, is_closure_bits};
use crate::object::accessor_pair::{Accessor, slot_accessor};
use crate::object::class_registry::declarations;
use crate::object::{ObjectHeader, class_registry, field_get_set, key_attrs};
use crate::value::{JSValue, TAG_HOLE};

#[derive(PartialEq)]
enum Key {
    Name(Vec<u8>),
    Symbol(usize),
}

enum Member {
    Data { bits: u64, enumerable: bool },
    Accessor(Accessor),
}

/// The own members of `obj`, without the runtime's and private ones.
unsafe fn members(obj: *const ObjectHeader) -> Vec<(Key, Member)> {
    let view = crate::object::object_keys(obj);
    let mut short = [0; crate::value::SHORT_STRING_MAX_LEN];
    let mut found = Vec::new();
    for i in 0..view.count() {
        let keys = view.arr();
        let key = crate::array::js_array_get(keys, i);
        if key.bits() == TAG_HOLE || crate::object::key_view::position_is_hole(obj, view, i) {
            continue;
        }
        let entry = key_attrs::keys_entry(keys, i);
        if key_attrs::entry_is_private(entry) {
            continue;
        }
        let key = if key.is_pointer() {
            Key::Symbol(key.as_pointer::<u8>() as usize)
        } else if let Some(name) = crate::string::js_string_key_bytes(key, &mut short) {
            if name.starts_with(b"#<perry:") || name == field_get_set::CTOR_CAPS_KEY {
                continue;
            }
            Key::Name(name.to_vec())
        } else {
            continue;
        };
        let member = if entry & key_attrs::ENTRY_ACCESSOR != 0 {
            Member::Accessor(slot_accessor(obj, i))
        } else {
            Member::Data {
                bits: crate::object::js_object_get_key_field(obj, i).bits(),
                enumerable: entry & key_attrs::ENTRY_NON_ENUMERABLE == 0,
            }
        };
        found.push((key, member));
    }
    found
}

/// What a class body gives one own member.
enum Declared {
    /// The entry of its function object.
    Static(usize),
    /// The compiled body.
    Method(usize),
    /// The compiled getter and setter, 0 for none.
    Accessor(usize, usize),
    Length(u32),
    Name(String),
    Constructor,
}

/// The static members that a class has in every thread. One whose name is
/// computed or a symbol is not among them: a worker does not define it.
unsafe fn static_members(class_id: u32) -> Vec<(Key, Declared)> {
    let methods = class_registry::class_own_string_member_names(class_id, true);
    let mut declared: Vec<_> = methods
        .into_iter()
        .filter_map(|name| {
            let code = class_registry::class_own_static_method_code_bytes(class_id, &name);
            let member = code.map(Declared::Static).or_else(|| {
                class_registry::class_registered_static_accessor_ptrs_bytes(class_id, &name)
                    .map(|(get, set)| Declared::Accessor(get, set))
            })?;
            Some((Key::Name(name), member))
        })
        .collect();
    let owns = crate::object::class_value::static_member_owns;
    if let Some(length) = class_registry::class_length_for_id(class_id)
        && !owns(class_id, "length")
    {
        declared.push((Key::Name(b"length".to_vec()), Declared::Length(length)));
    }
    if let Some(name) = class_registry::class_name_for_id(class_id)
        && !owns(class_id, "name")
    {
        declared.push((Key::Name(b"name".to_vec()), Declared::Name(name)));
    }
    declared
}

/// The key of a member of the class body, `None` for a private one and before
/// the program evaluated its computed name.
unsafe fn declared_key(class_id: u32, member: &declarations::ClassMemberDecl) -> Option<Key> {
    if let Some(symbol) = member.symbol_key() {
        return Some(Key::Symbol(symbol));
    }
    if let Some(name) = member.name_bytes() {
        // A `constructor()` method of the class body is the class itself.
        let hidden = name.starts_with(b"#") || name == b"constructor";
        return (!hidden).then(|| Key::Name(name.to_vec()));
    }
    let key = declarations::computed_key_value(class_id, member.definition_order)?;
    if crate::symbol::js_is_symbol(key) != 0 {
        return Some(Key::Symbol(crate::symbol::sym_key_from_f64(key)));
    }
    let mut short = [0; crate::value::SHORT_STRING_MAX_LEN];
    crate::string::js_string_key_bytes(JSValue::from_bits(key.to_bits()), &mut short)
        .map(|name| Key::Name(name.to_vec()))
}

unsafe fn prototype_members(class_id: u32) -> Vec<(Key, Declared)> {
    let mut declared = vec![(Key::Name(b"constructor".to_vec()), Declared::Constructor)];
    let class = declarations::class_declaration(class_id);
    for member in class.map_or(&[][..], |class| class.members()) {
        let code = member.code as usize;
        let Some(key) = declared_key(class_id, member).filter(|_| code != 0) else {
            continue;
        };
        let at = declared.iter().position(|(known, _)| *known == key);
        // The other half of an accessor stays; any other member is replaced.
        let (get, set) = match at.map(|at| &declared[at].1) {
            Some(Declared::Accessor(get, set)) => (*get, *set),
            _ => (0, 0),
        };
        let what = match member.kind {
            declarations::CLASS_MEMBER_GETTER => Declared::Accessor(code, set),
            declarations::CLASS_MEMBER_SETTER => Declared::Accessor(get, code),
            _ => Declared::Method(code),
        };
        match at {
            Some(at) => declared[at].1 = what,
            None => declared.push((key, what)),
        }
    }
    declared
}

unsafe fn runs(function: u64, code: usize) -> bool {
    is_closure_bits(function)
        && (*JSValue::from_bits(function).as_pointer::<ClosureHeader>()).info as usize == code
}

/// Is `function` the method with this compiled body, and no other evaluation's?
unsafe fn is_method(function: u64, code: usize, class: u64) -> bool {
    let target = crate::object::native_module::class_method_value_target(function);
    if target.is_none_or(|target| target.0 != code) {
        return false;
    }
    let function = JSValue::from_bits(function).as_pointer::<ClosureHeader>();
    let home = crate::closure::js_closure_get_capture_bits(function, 0);
    home == class || !class_registry::is_class_object_value(f64::from_bits(home))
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
        Declared::Static(entry) => runs(bits, *entry),
        Declared::Method(code) => is_method(bits, *code, class),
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
    own: &[(Key, Member)],
    declared: &[(Key, Declared)],
    class: u64,
    crosses: impl Fn(&[u8]) -> bool,
) -> bool {
    let copied = |key: &Key, member: &Member| {
        let plain = matches!(
            member,
            Member::Data {
                enumerable: true,
                ..
            }
        );
        plain && matches!(key, Key::Name(name) if crosses(name))
    };
    let kept = own.iter().all(|(key, member)| {
        copied(key, member)
            || declared
                .iter()
                .any(|(known, what)| known == key && unchanged(member, what, class))
    });
    let has = |key: &Key| own.iter().any(|(known, _)| known == key);
    !kept || !declared.iter().all(|(key, _)| has(key))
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
    differ(&members(prototype), &declared, class, |_| false)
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
    let mut own = members(crate::closure::props::bag_of(function as usize));
    // Neither writable nor configurable.
    own.retain(|(key, _)| !matches!(key, Key::Name(name) if name == b"prototype"));
    let field = |name: &[u8]| {
        class_registry::inherited_evaluation::is_declared_static_field(class_id, name)
    };
    let prototype = class_registry::class_decl_prototype_object(class_id);
    differ(&own, &declared, class, field)
        || !prototype.is_null() && prototype_changed(prototype, class_id, class)
}
