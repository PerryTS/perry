//! Ordinary named properties live in the cell's shaped null-prototype bag.
use super::store;

/// `Get(view, prop)` for a key the view does not own: its prototype chain
/// (`Object.setPrototypeOf(ab, p)` with `p[1]`, an index on
/// `%Object.prototype%`), with the view as the receiver; `undefined` for a
/// view whose `[[Prototype]]` is null.
pub fn buffer_inherited_get(addr: usize, prop: &str) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let view = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(addr as i64));
    let proto = scope.root_nanbox_f64(crate::object::js_object_get_prototype_of(
        view.get_nanbox_f64(),
    ));
    if proto.get_nanbox_f64().to_bits() == crate::value::TAG_NULL {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    let key = crate::string::js_string_from_bytes(prop.as_ptr(), prop.len() as u32);
    crate::proxy::js_reflect_get(
        proto.get_nanbox_f64(),
        crate::value::js_nanbox_string(key as i64),
        view.get_nanbox_f64(),
    )
}

/// `HasProperty(view, prop)` for a key the view does not own: its prototype
/// chain.
pub fn buffer_inherited_has(addr: usize, prop: &str) -> bool {
    let scope = crate::gc::RuntimeHandleScope::new();
    let proto = scope.root_nanbox_f64(crate::object::js_object_get_prototype_of(
        crate::value::js_nanbox_pointer(addr as i64),
    ));
    if proto.get_nanbox_f64().to_bits() == crate::value::TAG_NULL {
        return false;
    }
    let key = crate::string::js_string_from_bytes(prop.as_ptr(), prop.len() as u32);
    let has = crate::proxy::js_reflect_has(
        proto.get_nanbox_f64(),
        crate::value::js_nanbox_string(key as i64),
    );
    has.to_bits() == crate::value::TAG_TRUE
}

pub fn buffer_get_own_prop(addr: usize, prop: &str) -> Option<f64> {
    // This public probe also receives addresses released by thread teardown.
    if addr == 0 || !super::header::header_is_owned(addr) {
        return None;
    }
    unsafe { store::bag_get(addr, prop.as_bytes()) }
}

pub fn buffer_define_own_data_prop(addr: usize, prop: &str, value: f64) {
    if addr == 0 {
        return;
    }
    crate::typedarray_named::note_named_mutation(addr, prop.as_bytes());
    unsafe {
        store::bag_set(addr, prop.as_bytes(), value, false);
    }
}

pub fn buffer_set_own_prop(addr: usize, prop: &str, value: f64) {
    if addr == 0 {
        return;
    }
    if let Some(accessor) = crate::object::get_accessor_descriptor(addr, prop) {
        if accessor.set != 0 {
            unsafe {
                crate::object::invoke_accessor_setter(
                    accessor.set,
                    crate::value::js_nanbox_pointer(addr as i64),
                    value,
                );
            }
        }
        return;
    }
    let exists = buffer_has_own_prop(addr, prop);
    if exists && crate::object::get_property_attrs(addr, prop).is_some_and(|a| !a.writable()) {
        return;
    }
    if !exists && unsafe { (*store::header(addr))._reserved & crate::gc::OBJ_FLAG_NO_EXTEND != 0 } {
        return;
    }
    buffer_define_own_data_prop(addr, prop, value);
}

pub fn buffer_read_own_prop(addr: usize, prop: &str) -> Option<f64> {
    if addr == 0 {
        return None;
    }
    if let Some(accessor) = crate::object::get_accessor_descriptor(addr, prop) {
        if accessor.get == 0 {
            return Some(f64::from_bits(crate::value::TAG_UNDEFINED));
        }
        let scope = crate::gc::RuntimeHandleScope::new();
        let receiver = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(addr as i64));
        let getter = scope.root_nanbox_u64(accessor.get);
        let value = unsafe {
            crate::object::invoke_accessor_getter(
                getter.get_nanbox_u64(),
                receiver.get_nanbox_f64(),
            )
        };
        return Some(f64::from_bits(value.bits()));
    }
    buffer_get_own_prop(addr, prop)
}

pub fn buffer_has_own_prop(addr: usize, prop: &str) -> bool {
    if addr == 0 {
        return false;
    }
    unsafe {
        let bag = store::bag(addr);
        store::own_slot(bag, prop.as_bytes()).is_some_and(|slot| {
            crate::object::field_get_set::js_object_get_key_field(bag, slot).bits()
                != crate::value::TAG_HOLE
        })
    }
}

pub fn buffer_own_prop_names(addr: usize) -> Vec<String> {
    if addr == 0 {
        return Vec::new();
    }
    unsafe {
        let bag = store::bag(addr);
        if bag.is_null() {
            return Vec::new();
        }
        let keys = crate::object::object_keys(bag);
        let mut result = Vec::new();
        for i in 0..keys.count() {
            let key = crate::array::js_array_get_f64(keys.arr(), i);
            let mut short = [0; crate::value::SHORT_STRING_MAX_LEN];
            let Some(bytes) = crate::string::js_string_key_bytes(
                crate::value::JSValue::from_bits(key.to_bits()),
                &mut short,
            ) else {
                continue;
            };
            if bytes.first() == Some(&store::ENGINE_KEY_LEAD) {
                continue;
            }
            let live = crate::object::field_get_set::js_object_get_key_field(bag, i);
            if live.bits() == crate::value::TAG_HOLE {
                continue;
            }
            result.push(String::from_utf8_lossy(bytes).into_owned());
        }
        result
    }
}

pub fn buffer_delete_own_prop(addr: usize, prop: &str) -> bool {
    if !buffer_has_own_prop(addr, prop) {
        return false;
    }
    let _suppress = crate::gc::GcSuppressScope::new();
    unsafe {
        let bag = store::bag(addr);
        let key = crate::string::js_string_from_bytes(prop.as_ptr(), prop.len() as u32);
        crate::object::js_object_delete_field(bag, key) != 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A property may have any name: here words that the engine's keys use too,
    /// also after the characters of their lead byte.
    #[test]
    fn a_property_takes_any_name() {
        let _lock = crate::gc::global_side_table_test_lock();
        let _suppress = crate::gc::GcSuppressScope::new();
        let engine = [
            store::ARRAY_BUFFER_KEY,
            store::VIEW_OWNER_KEY,
            store::PIN_OVERFLOW_KEY,
            store::PROTOTYPE_KEY,
        ];
        let mut names = Vec::new();
        for key in engine {
            assert!(std::str::from_utf8(key).is_err(), "{key:?} is text");
            let word = std::str::from_utf8(&key[1..]).unwrap();
            names.push(word.to_string());
            names.push(format!("\u{ff}{word}"));
            names.push(String::from_utf8_lossy(key).into_owned());
            names.push(format!("#<perry:{word}>"));
        }
        let owner = super::super::buffer_alloc(16) as usize;
        let fresh =
            || store::new_view(crate::gc::GC_TYPE_BUFFER_UINT8ARRAY, owner, 0, 16, false) as usize;
        for name in &names {
            // A view without a bag: the property is the first the bag takes.
            let view = fresh();
            buffer_set_own_prop(view, name, 5.0);
            assert_eq!(unsafe { store::owner(view) }, owner, "{name}");
            assert_eq!(buffer_get_own_prop(view, name), Some(5.0), "{name}");
            assert_eq!(buffer_own_prop_names(view), [name.as_str()]);
            assert_eq!(
                crate::object::prototype_chain::object_static_prototype(view),
                None,
                "{name}"
            );
            assert!(buffer_delete_own_prop(view, name), "{name}");
            assert_eq!(unsafe { store::owner(view) }, owner, "{name}");
            assert_eq!(buffer_get_own_prop(view, name), None, "{name}");
            // The owner takes it before its `ArrayBuffer` exists.
            let bytes = super::super::buffer_alloc(8) as usize;
            buffer_set_own_prop(bytes, name, 1.2e-310);
            let alias = store::layout::ensure_buffer_ab_alias(bytes);
            assert_eq!(unsafe { store::owner(alias) }, bytes, "{name}");
            assert_eq!(buffer_get_own_prop(bytes, name), Some(1.2e-310), "{name}");
        }
    }

    /// A name that is not UTF-8 is no property of a byte object.
    #[test]
    fn a_name_that_is_not_utf8_is_no_property() {
        let _lock = crate::gc::global_side_table_test_lock();
        let _suppress = crate::gc::GcSuppressScope::new();
        let undefined = crate::value::TAG_UNDEFINED;
        for key in [
            store::ARRAY_BUFFER_KEY,
            store::VIEW_OWNER_KEY,
            store::PIN_OVERFLOW_KEY,
            store::PROTOTYPE_KEY,
        ] {
            for with_bag in [false, true] {
                let owner = super::super::buffer_alloc(16) as usize;
                let view =
                    store::new_view(crate::gc::GC_TYPE_BUFFER_UINT8ARRAY, owner, 0, 16, false)
                        as usize;
                let alias = store::layout::ensure_buffer_ab_alias(owner);
                if with_bag {
                    buffer_set_own_prop(view, "tag", 1.0);
                }
                for cell in [view, owner] {
                    let target = crate::value::js_nanbox_pointer(cell as i64);
                    let name = crate::string::js_string_from_bytes(key.as_ptr(), key.len() as u32);
                    let name = crate::value::js_nanbox_string(name as i64);
                    crate::object::property_ops::put_value::js_put_value_set(
                        target, name, 1.2e-310, target, 1,
                    );
                    assert!(crate::object::get_property_attrs_bytes(cell, key).is_none());
                    let read = crate::proxy::js_reflect_get(target, name, target);
                    assert_eq!(read.to_bits(), undefined, "{key:?}");
                    assert_eq!(
                        crate::object::prototype_chain::object_static_prototype(cell),
                        None
                    );
                }
                assert_eq!(unsafe { store::owner(view) }, owner);
                assert_eq!(store::layout::ensure_buffer_ab_alias(owner), alias);
            }
        }
    }

    #[test]
    fn a_view_bag_is_born_on_one_shared_layout() {
        let _lock = crate::gc::global_side_table_test_lock();
        let _suppress = crate::gc::GcSuppressScope::new();
        let owner = super::super::buffer_alloc(16) as usize;
        let keys = || unsafe {
            let view =
                store::new_view(crate::gc::GC_TYPE_BUFFER_UINT8ARRAY, owner, 0, 16, false) as usize;
            crate::object::object_keys(store::bag_ensure(view)).arr()
        };
        assert_eq!(keys(), keys());
        let entries = [(store::VIEW_OWNER_KEY, 0.0)];
        let attrs = [crate::object::key_attrs::attr_bits_to_entry(
            crate::object::PropertyAttrs::new(false, false, false).bits,
        )];
        unsafe {
            let bag = store::bag_ensure(store::new_view(
                crate::gc::GC_TYPE_BUFFER_UINT8ARRAY,
                owner,
                0,
                16,
                false,
            ) as usize);
            let proof = crate::object::canonical_keys::SharedLayout::of_receiver(bag).unwrap();
            assert!(
                crate::object::canonical_keys::probe_born_layout(&proof, &entries, &attrs)
                    .is_some(),
                "a repeated birth finds the list without allocating one"
            );
        }
    }

    #[test]
    fn shaped_engine_keys_are_neither_writable_nor_listed() {
        let _lock = crate::gc::global_side_table_test_lock();
        let _suppress = crate::gc::GcSuppressScope::new();
        let owner = super::super::buffer_alloc(16) as usize;
        let view =
            store::new_view(crate::gc::GC_TYPE_BUFFER_UINT8ARRAY, owner, 0, 16, false) as usize;
        buffer_set_own_prop(view, "tag", 1.0);
        let entry = unsafe {
            crate::object::key_attrs::object_key_entry(store::bag(view), store::VIEW_OWNER_KEY)
        };
        assert_eq!(
            entry,
            crate::object::key_attrs::attr_bits_to_entry(
                crate::object::PropertyAttrs::new(false, false, false).bits
            )
        );
        assert_eq!(buffer_own_prop_names(view), ["tag"]);
        assert_eq!(unsafe { store::owner(view) }, owner);
        unsafe {
            store::bag_set(owner, store::PIN_OVERFLOW_KEY, 1.0, true);
            store::bag_set(owner, store::PIN_OVERFLOW_KEY, 2.0, true);
            assert_eq!(store::bag_get(owner, store::PIN_OVERFLOW_KEY), Some(2.0));
        }
    }

    #[test]
    fn making_engine_keys_publicly_mutable_turns_the_invariant_red() {
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "buffer::own_props::tests::shaped_engine_keys_are_neither_writable_nor_listed",
                "--nocapture",
            ])
            .env("PERRY_B4_SABOTAGE", "private_key_descriptor")
            .output()
            .unwrap();
        assert!(String::from_utf8_lossy(&child.stdout).contains("running 1 test"));
        assert!(!child.status.success());
    }

    #[test]
    fn own_property_names_preserve_creation_order() {
        let _lock = crate::gc::global_side_table_test_lock();
        let owner = super::super::buffer_alloc(0) as usize;
        buffer_define_own_data_prop(owner, "second", 2.0);
        buffer_define_own_data_prop(owner, "first", 1.0);
        buffer_define_own_data_prop(owner, "second", 22.0);
        assert_eq!(
            buffer_own_prop_names(owner),
            ["second", "first"],
            "updating a property must keep its original position"
        );

        assert!(buffer_delete_own_prop(owner, "second"));
        buffer_define_own_data_prop(owner, "second", 222.0);
        assert_eq!(
            buffer_own_prop_names(owner),
            ["first", "second"],
            "deleting and recreating a property must append it"
        );
    }
}
