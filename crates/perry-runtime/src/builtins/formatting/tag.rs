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
    if crate::object::host_builtin_to_string_tag(value).is_some() {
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
    // The constructor can be made here, and a Proxy on the prototype chain runs
    // its trap: both can move the object.
    let scope = crate::gc::RuntimeHandleScope::new();
    let holder = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(*object as i64));
    let is_instance = if let Some(kind) = tag.strip_prefix("Intl.") {
        // `Intl` holds its classes itself.
        crate::intl::hooked::is_intl_instance(holder.get_nanbox_f64(), kind)
    } else if crate::object::is_global_this_builtin_constructor_name(tag) {
        let constructor = crate::object::builtin_constructor_value(tag);
        crate::object::instanceof::ordinary_has_instance_prototype_walk(
            holder.get_nanbox_f64(),
            constructor,
        )
    } else {
        false
    };
    *object = crate::value::js_nanbox_get_pointer(holder.get_nanbox_f64()) as *const _;
    is_instance
}

/// Node's `getPrefix`: a tag that ends in the constructor's name stands for it.
pub(super) fn prefix(constructor: &str, tag: &str) -> String {
    sized_prefix(constructor, "", tag)
}

fn sized_prefix(constructor: &str, size: &str, tag: &str) -> String {
    let name = match tag.rfind('.') {
        Some(dot) if dot > 0 => &tag[dot + 1..],
        _ => tag,
    };
    if name == constructor {
        format!("{tag}{size}")
    } else {
        format!("{constructor}{size} [{tag}]")
    }
}

/// Whether the shape of `addr` names a class: an instance of a compiled class
/// records no prototype, also where the cell is a RegExp or holds a Promise.
fn is_class_instance(addr: usize) -> bool {
    // SAFETY: the checked reader takes any word, and its header tells an object.
    unsafe {
        crate::value::addr_class::try_read_gc_header(addr)
            .is_some_and(|header| crate::gc_type_is_object!(header.obj_type))
            && crate::object::shapes::receiver_has_class_identity(addr as *const _)
    }
}

/// What Node prints before the body of `value`, an instance of the built-in
/// class `builtin` or of a subclass: `Table(1) [Map]`. `None` for an instance
/// of `builtin` itself, which needs no search.
pub(super) fn builtin_name(
    value: &crate::gc::RuntimeHandle<'_>,
    builtin: &str,
    size: &str,
) -> Option<String> {
    let addr = crate::value::js_nanbox_get_pointer(value.get_nanbox_f64()) as usize;
    let symbol = crate::symbol::well_known_symbol_if_cached("toStringTag") as usize;
    if !crate::object::prototype_chain::has_recorded_prototype(addr)
        && !is_class_instance(addr)
        && (symbol == 0 || crate::symbol::symbol_property_root_bits(addr, symbol).is_none())
    {
        return None;
    }
    // The prototypes of the built-in classes have their tag once the symbol exists.
    crate::symbol::well_known_symbol("toStringTag");
    let constructor = constructor_name(value, builtin);
    let tag = super::error_stack::shown_tag(value);
    Some(match (constructor, tag) {
        (None, None) => format!("[{builtin}{size}: null prototype]"),
        (None, Some(tag)) => format!("[{builtin}{size}: null prototype] [{tag}]"),
        (Some(name), None) => format!("{name}{size}"),
        (Some(name), Some(tag)) => sized_prefix(&name, size, &tag),
    })
}

/// [`builtin_name`] of a value below the depth shown, which is only named.
pub(super) fn name_past_depth(value: &crate::gc::RuntimeHandle<'_>, builtin: &str) -> String {
    match builtin_name(value, builtin, "") {
        Some(name) if name.starts_with('[') => name,
        name => format!("[{}]", name.as_deref().unwrap_or(builtin)),
    }
}

/// The name of the first constructor with one on the prototype chain of
/// `value`, `builtin` if there is none; `None` without a prototype.
fn constructor_name(value: &crate::gc::RuntimeHandle<'_>, builtin: &str) -> Option<String> {
    let scope = crate::gc::RuntimeHandleScope::new();
    let next = |value: f64| crate::object::js_object_get_prototype_of(value);
    let prototype = scope.root_nanbox_f64(next(value.get_nanbox_f64()));
    let is_object =
        || crate::JSValue::from_bits(prototype.get_nanbox_f64().to_bits()).is_reference();
    if !is_object() {
        return None;
    }
    // A chain through a Proxy may have no end.
    for _ in 0..1000 {
        let holder = prototype.get_nanbox_f64();
        let name = crate::object::property_ops::put_value::inherited_constructor_name(holder);
        if name.is_some() {
            return name;
        }
        prototype.set_nanbox_f64(next(prototype.get_nanbox_f64()));
        if !is_object() {
            break;
        }
    }
    Some(builtin.to_string())
}

#[cfg(test)]
mod tests {
    use super::{is_own_class, prefix};

    extern "C" fn collect_and_return_target(
        _closure: *const crate::closure::ClosureHeader,
        _this: crate::codegen_abi::JsThis,
        target: f64,
    ) -> f64 {
        let scope = crate::gc::RuntimeHandleScope::new();
        let target = scope.root_nanbox_f64(target);
        crate::gc::gc_collect_minor();
        target.get_nanbox_f64()
    }

    /// The `getPrototypeOf` trap of a Proxy on the chain collects.
    #[test]
    fn the_object_is_read_again_after_a_prototype_trap() {
        let check = || {
            let _nursery = crate::gc::CopyingNurseryTestGuard::new(0);
            let _triggers = crate::gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
            crate::gc::gc_init();
            let scope = crate::gc::RuntimeHandleScope::new();
            let new_object = || {
                let object = crate::object::js_object_alloc(0, 1);
                scope.root_nanbox_f64(crate::value::js_nanbox_pointer(object as i64))
            };
            let (target, handler) = (new_object(), new_object());
            let trap = crate::closure::js_closure_alloc(
                crate::fn_info!(collect_and_return_target, 1; with_declared(1)),
                0,
            );
            let trap = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(trap as i64));
            let key = crate::string::js_string_from_bytes(b"getPrototypeOf".as_ptr(), 14);
            crate::object::js_object_set_field_by_name(
                crate::value::js_nanbox_get_pointer(handler.get_nanbox_f64()) as *mut _,
                key,
                trap.get_nanbox_f64(),
            );
            let proxy =
                crate::proxy::js_proxy_new(target.get_nanbox_f64(), handler.get_nanbox_f64());
            let object = scope.root_nanbox_f64(crate::object::js_object_create(proxy));
            let address = || crate::value::js_nanbox_get_pointer(object.get_nanbox_f64()) as usize;
            let before = address();
            let mut read = before as *const crate::object::ObjectHeader;
            // SAFETY: `read` is the live object.
            assert!(!unsafe { is_own_class(&mut read, "Map") });
            assert!(
                crate::gc::kept_in_place(before, address()),
                "page heap: the object must be the same cell after the trap, and a collection must have reached it"
            );
            assert_eq!(read as usize, address());
        };
        let thread = std::thread::Builder::new().stack_size(16 << 20);
        thread.spawn(check).unwrap().join().unwrap();
    }

    #[test]
    fn a_tag_that_names_the_constructor_replaces_it() {
        assert_eq!(prefix("Thing", "Thing"), "Thing");
        assert_eq!(prefix("Thing", "lib.Thing"), "lib.Thing");
        assert_eq!(prefix("Thing", "other"), "Thing [other]");
        assert_eq!(prefix("Thing", ".Thing"), "Thing [.Thing]");
    }
}
