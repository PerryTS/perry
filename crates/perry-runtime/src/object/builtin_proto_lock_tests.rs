//! The lock of a runtime built-in prototype (`lock_builtin_prototype`) holds
//! before the family's first instance: a value store of an image member is
//! the lock's `TypeError` and leaves the member in place.

use super::*;

fn string(name: &str) -> *const crate::StringHeader {
    crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32)
}

fn get(target: f64, name: &str) -> f64 {
    // SAFETY: a live object value.
    unsafe { crate::object::method_call::spec_get_value(target, name.as_bytes()) }
}

/// The text of the error `exception` (a thrown `TypeError`).
fn thrown_message(exception: f64) -> String {
    let err = crate::value::js_nanbox_get_pointer(exception) as *const crate::error::ErrorHeader;
    assert!(!err.is_null(), "a thrown value must be an error pointer");
    // SAFETY: a live error and its message string.
    unsafe {
        let message = (*err).message;
        if message.is_null() {
            return String::new();
        }
        let data = crate::string::string_data(message);
        String::from_utf8_lossy(std::slice::from_raw_parts(
            data,
            (*message).byte_len as usize,
        ))
        .into_owned()
    }
}

/// Runs `body` in a fresh realm.
fn in_realm(body: impl FnOnce() + Send + 'static) {
    let _lock = crate::gc::global_side_table_test_lock();
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(|| {
            crate::object::js_get_global_this();
            body();
        })
        .unwrap()
        .join()
        .unwrap();
}

/// `holder.prototype.member = 1` on a family nothing has instantiated:
/// refused with the lock's message, the image member unchanged. Returns
/// false when this build does not carry the family.
fn store_refused_before_any_instance(holder: &'static str, member: &'static str) -> bool {
    let proto = crate::object::builtin_prototype_value(holder);
    if !crate::value::JSValue::from_bits(proto.to_bits()).is_pointer() {
        return false;
    }
    let obj = crate::value::js_nanbox_get_pointer(proto) as *mut ObjectHeader;
    // SAFETY: the live, born prototype.
    let meta = unsafe { crate::meta_read!(crate::meta_obj_runtime_born!(obj)) };
    assert!(
        !meta.is_null()
            && unsafe { (*meta).flags } & crate::object::OBJECT_META_FLAG_IS_PROTOTYPE != 0,
        "{holder}.prototype: locked, hence marked, with no instance"
    );
    let before = get(proto, member).to_bits();
    // An absent member would make the store an add, which the lock allows.
    assert!(
        !crate::value::JSValue::from_bits(before).is_undefined(),
        "{holder}.prototype.{member} is an image member"
    );
    let thrown = crate::exception::catch_js_throw(|| {
        crate::object::js_object_set_field_by_name(obj, string(member), 1.0)
    })
    .expect_err("a value store of an image member of a locked prototype is refused");
    assert_eq!(
        thrown_message(thrown),
        format!(
            "Cannot replace built-in member {holder}.prototype.{member}: built-in objects are read-only in a compiled program (adding a new member is allowed)"
        ),
    );
    assert_eq!(
        get(proto, member).to_bits(),
        before,
        "{holder}.prototype.{member} unchanged"
    );
    true
}

#[test]
fn a_locked_family_refuses_a_value_store_before_its_first_instance() {
    in_realm(|| {
        assert!(
            store_refused_before_any_instance("Uint8Array", "toBase64"),
            "Uint8Array is a runtime family"
        );
        // A handle family: its instances never link an ordinary object to the
        // prototype, so only the lock's own mark makes the hook see it. Its
        // operations come from perry-stdlib (`fetch_prototypes`): without
        // them `append` is no member of the prototype.
        if crate::object::fetch_prototypes::provider_linked() {
            store_refused_before_any_instance("FormData", "append");
        }
    });
}

fn is_object(v: f64) -> bool {
    crate::value::JSValue::from_bits(v.to_bits()).is_pointer()
}

/// `Intl.DurationFormat`'s methods declare `member = replaceable`: the store
/// lands. `Intl.ListFormat`'s do not: the lock refuses it.
#[test]
fn a_replaceable_method_takes_the_store_and_its_neighbour_refuses_it() {
    in_realm(|| {
        let intl = get(crate::object::js_get_global_this(), "Intl");
        assert!(is_object(intl), "Intl is a namespace of the realm");
        let store = |service: &str| {
            let proto = get(get(intl, service), "prototype");
            assert!(is_object(proto), "{service}");
            let obj = crate::value::js_nanbox_get_pointer(proto) as *mut ObjectHeader;
            let thrown = crate::exception::catch_js_throw(|| {
                crate::object::js_object_set_field_by_name(obj, string("format"), 1.0)
            });
            (thrown.is_ok(), get(proto, "format"))
        };
        assert_eq!(store("DurationFormat"), (true, 1.0));
        let (stored, held) = store("ListFormat");
        assert!(!stored && is_object(held), "ListFormat.format unchanged");
    });
}

/// `Object.defineProperty(proto, name, { value: 7, configurable: true })`.
fn define(proto: f64, name: &str) -> Result<f64, f64> {
    let bag = crate::object::js_object_alloc(0, 2);
    crate::object::js_object_set_field_by_name(bag, string("value"), 7.0);
    let yes = f64::from_bits(crate::value::TAG_TRUE);
    crate::object::js_object_set_field_by_name(bag, string("configurable"), yes);
    let key = crate::value::js_nanbox_string(string(name) as i64);
    let bag = crate::value::js_nanbox_pointer(bag as i64);
    crate::exception::catch_js_throw(|| crate::object::js_object_define_property(proto, key, bag))
}

/// `%TypedArray%.prototype` is read by the kinds that honor a replaced member:
/// open. `Uint8Array.prototype`'s own members are answered by name: refused,
/// while its relink is honored.
#[test]
fn the_shared_typed_array_prototype_is_open_and_the_byte_members_are_not() {
    in_realm(|| {
        let kind = crate::object::builtin_prototype_value("Uint8Array");
        assert!(is_object(kind));
        let proto = crate::object::js_object_get_prototype_of(kind);
        for name in ["fill", "buffer", "length"] {
            assert!(define(proto, name).is_ok(), "{name}");
            assert_eq!(get(proto, name), 7.0, "{name}");
        }
        let thrown = define(kind, "toBase64").expect_err("answered by name");
        assert!(
            thrown_message(thrown)
                .starts_with("Cannot redefine built-in member Uint8Array.prototype.toBase64:")
        );
        let relink = crate::exception::catch_js_throw(|| {
            crate::object::js_object_set_prototype_of(kind, proto)
        });
        assert!(relink.is_ok(), "a relink is honored");
    });
}

/// The installers lock exactly what the rows declare: every prototype a row
/// with `lock` names carries that lock, and the positions of the members the
/// rows call replaceable; no other constructor's declaration has one.
#[test]
fn the_built_prototypes_carry_the_lock_their_rows_declare() {
    use crate::object::global_this::phase_rows::PROTOTYPE_LOCKS;
    in_realm(|| {
        let global = crate::object::js_get_global_this();
        for (ctor, lock) in PROTOTYPE_LOCKS {
            let proto = match ctor.split_once('.') {
                Some((namespace, name)) => get(get(get(global, namespace), name), "prototype"),
                None => crate::object::builtin_prototype_value(ctor),
            };
            if !is_object(proto) {
                // Not a family of this build.
                continue;
            }
            let obj = crate::value::js_nanbox_get_pointer(proto) as *mut ObjectHeader;
            // SAFETY: the live, born prototype.
            let flags = unsafe { (*crate::meta_read!(crate::meta_obj_runtime_born!(obj))).flags };
            assert_eq!(
                locked_runtime_reads(sealed_family(flags)),
                Some(lock.reads),
                "{ctor}"
            );
            assert_eq!(
                (flags >> crate::object::meta_flags::OBJECT_META_REPLACEABLE_SHIFT).count_ones(),
                lock.replaceable.len() as u32,
                "{ctor}"
            );
        }
        let replaceable: Vec<_> = PROTOTYPE_LOCKS
            .iter()
            .filter(|(_, lock)| !lock.replaceable.is_empty())
            .map(|(ctor, lock)| (*ctor, lock.replaceable))
            .collect();
        assert_eq!(
            replaceable,
            [
                ("Crypto", &["subtle"][..]),
                (
                    "Intl.DurationFormat",
                    &["format", "formatToParts", "resolvedOptions"][..]
                ),
            ]
        );
    });
}
