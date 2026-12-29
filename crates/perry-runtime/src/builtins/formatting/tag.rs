//! The `Symbol.toStringTag` that `util.inspect` prints beside a class name.

use super::settings::InspectSettingsGuard;
use super::{inspect_settings, jsvalue_string_content};
use crate::object::ObjectHeader;

/// Whether neither `object` nor its prototypes hold `symbol`, for the two
/// common receivers: a plain object, and an instance of a compiled class whose
/// prototypes exist. `false` where only a full read can tell. Runs nothing.
unsafe fn lacks_symbol(object: *const ObjectHeader, symbol: usize) -> bool {
    use crate::object::{prototype_chain, shaped_symbols, shapes};
    let root = prototype_chain::realm_default_prototype_addr(object as usize);
    if root == 0
        || shapes::object_prototype_word(object) != 0
        || shaped_symbols::position(object, symbol).is_some()
    {
        return false;
    }
    let class_id = crate::object::member_class_id((*object).class_id);
    let value = crate::value::js_nanbox_pointer(object as i64);
    if crate::object::web_builtin_to_string_tag(value).is_some() {
        return false;
    }
    let mut holder = if shapes::object_is_plain_record(object) {
        root
    } else if shapes::receiver_has_class_identity(object)
        && !crate::object::is_class_object_ptr(object.cast())
        && crate::object::class_prototype_object(class_id).is_null()
    {
        crate::object::class_decl_prototype_object(class_id) as usize
    } else {
        return false;
    };
    for _ in 0..32 {
        let is_object = crate::value::addr_class::try_read_gc_header(holder)
            .is_some_and(|header| crate::gc_type_is_object!(header.obj_type));
        if !is_object {
            return false;
        }
        let prototype = holder as *const ObjectHeader;
        if shaped_symbols::position(prototype, symbol).is_some() {
            return false;
        }
        if holder == root {
            return true;
        }
        holder = match shapes::object_prototype_word(prototype) {
            0 => root,
            link => crate::value::js_nanbox_get_pointer(f64::from_bits(link)) as usize,
        };
    }
    false
}

/// `object[Symbol.toStringTag]` when Node prints it: a string that is not
/// empty and not already listed as a property. A getter can run and move the
/// object.
pub(super) unsafe fn shown_tag(object: &mut *const ObjectHeader) -> Option<String> {
    let class_id = crate::object::member_class_id((**object).class_id);
    if class_id == crate::object::MODULE_NAMESPACE_CLASS_ID
        || class_id == crate::object::native_module::NATIVE_MODULE_CLASS_ID
    {
        return None;
    }
    // No object can have the key before the symbol exists.
    let symbol = crate::symbol::well_known_symbol_if_cached("toStringTag");
    if symbol.is_null() {
        return None;
    }
    if lacks_symbol(*object, symbol as usize) {
        return None;
    }
    let symbol = crate::value::js_nanbox_pointer(symbol as i64);
    let scope = crate::gc::RuntimeHandleScope::new();
    let holder = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(*object as i64));
    // Node ignores what a getter throws.
    let tag = crate::exception::catch_js_throw(|| {
        let _own_settings = InspectSettingsGuard::for_program_code();
        crate::symbol::js_object_get_symbol_property(holder.get_nanbox_f64(), symbol)
    });
    let tag = tag.ok().filter(|tag| crate::validators::is_string(*tag));
    let tag = tag.and_then(jsvalue_string_content);
    let is_listed = |object: f64| {
        let has_own = crate::object::js_object_has_own(object, symbol);
        crate::value::js_is_truthy(has_own) != 0
            && (inspect_settings().show_hidden
                || crate::object::own_property_is_enumerable(object, symbol))
    };
    let tag = tag.filter(|tag| !tag.is_empty() && !is_listed(holder.get_nanbox_f64()));
    *object = crate::value::js_nanbox_get_pointer(holder.get_nanbox_f64()) as *const _;
    tag
}

/// Whether `object`, which no class of the program made, is an instance of the
/// global class that `tag` names.
pub(super) unsafe fn is_own_class(object: &mut *const ObjectHeader, tag: &str) -> bool {
    // `Intl` holds its classes itself.
    if !crate::object::is_global_this_builtin_constructor_name(tag) {
        return tag.starts_with("Intl.");
    }
    // The constructor can be made here, which moves the object.
    let scope = crate::gc::RuntimeHandleScope::new();
    let holder = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(*object as i64));
    let constructor = crate::object::builtin_constructor_value(tag);
    *object = crate::value::js_nanbox_get_pointer(holder.get_nanbox_f64()) as *const _;
    crate::object::instanceof::ordinary_has_instance_prototype_walk(
        holder.get_nanbox_f64(),
        constructor,
    )
}

/// Node's `getPrefix`: a tag that ends in the constructor's name stands for it.
pub(super) fn prefix(constructor: &str, tag: &str) -> String {
    let name = match tag.rfind('.') {
        Some(dot) if dot > 0 => &tag[dot + 1..],
        _ => tag,
    };
    if name == constructor {
        tag.to_string()
    } else {
        format!("{constructor} [{tag}]")
    }
}

#[cfg(test)]
mod tests {
    use super::prefix;

    #[test]
    fn a_tag_that_names_the_constructor_replaces_it() {
        assert_eq!(prefix("Thing", "Thing"), "Thing");
        assert_eq!(prefix("Thing", "lib.Thing"), "lib.Thing");
        assert_eq!(prefix("Thing", "other"), "Thing [other]");
        assert_eq!(prefix("Thing", ".Thing"), "Thing [.Thing]");
    }
}
