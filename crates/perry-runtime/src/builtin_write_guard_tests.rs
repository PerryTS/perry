//! The guard refuses the members it was armed with and no other, over every
//! built-in static and global function of the live realm.

use super::*;
use crate::object::descriptors::{js_object_get_own_property_names, own_property, OwnProperty};

extern "C" fn program_body(
    _: *const crate::closure::ClosureHeader,
    _: crate::closure::JsThis,
) -> f64 {
    1.0
}

static PROGRAM: crate::closure::JsFunctionInfo = crate::closure::JsFunctionInfo::of(
    program_body as crate::codegen_abi::JsBody0<crate::closure::ClosureHeader>,
)
.with_flags(crate::codegen_abi::FN_COMPILED_BODY | crate::codegen_abi::FN_PERMANENT_IMAGE);

fn program_function() -> f64 {
    crate::value::js_nanbox_pointer(crate::closure::js_closure_alloc(&PROGRAM, 0) as i64)
}

fn key(name: &str) -> f64 {
    let p = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
    crate::value::js_nanbox_string(p as i64)
}

fn atom_of(name: f64) -> f64 {
    // SAFETY: a live string value.
    f64::from_bits(unsafe { crate::string::property_atom_from_value(name.to_bits()) })
}

/// Does `target[name] = value` with a run-time key (the entry codegen calls)
/// store, rather than throw?
fn stores(target: f64, name: f64, value: f64) -> bool {
    let dir = crate::object::shapes::ordinary_dir_addr();
    crate::exception::catch_js_throw(|| {
        // SAFETY: this agent's directory and live values.
        unsafe {
            crate::object::property_ops::put_value::js_put_value_set_dynamic(
                dir, target, name, value, 1,
            )
        }
    })
    .is_ok()
}

/// A realm of this test's own, on its own thread.
fn in_a_realm(test: impl FnOnce(f64) + Send + 'static) {
    let _lock = crate::gc::global_side_table_test_lock();
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(|| {
            let global = crate::object::js_get_global_this();
            let _no_move = crate::gc::GcSuppressScope::new();
            test(global);
        })
        .unwrap()
        .join()
        .unwrap();
}

/// The own string keys of `holder` whose value (or, on the global, getter) is
/// a function.
fn function_members(holder: f64, global: bool) -> Vec<(String, f64)> {
    let names = pointer(js_object_get_own_property_names(holder)) as *const crate::ArrayHeader;
    (0..crate::array::js_array_length(names))
        .filter_map(|i| {
            let name = crate::array::js_array_get_f64(names, i);
            let held = match unsafe { own_property(holder, name) }? {
                OwnProperty::Data(v, _) | OwnProperty::Public(v) => v,
                // Without a setter every store throws, as in Node (`crypto`).
                OwnProperty::Accessor(get, set, _)
                    if global && crate::closure::is_closure_ptr(pointer(set)) =>
                {
                    get
                }
                OwnProperty::Accessor(..) => return None,
            };
            crate::closure::is_closure_ptr(pointer(held)).then(|| {
                let text = crate::object::property_ops::set::key_to_rust_string(name);
                (text.unwrap_or_default(), name)
            })
        })
        .collect()
}

/// Arm the guard with `members`, one `holder.member` a line.
fn arm(members: String) {
    let members: &'static str = Box::leak(members.into_boxed_str());
    // SAFETY: leaked text.
    unsafe { js_builtin_write_guard_arm(members.as_ptr(), members.len()) };
}

/// The refused stores are the listed members, in both directions: every
/// second built-in static and global function of the live realm is listed.
#[test]
fn exactly_the_members_called_directly_are_refused() {
    in_a_realm(|global| {
        // (line, holder, key, a constructor on the global)
        let mut members = Vec::new();
        for (name, k) in function_members(global, true) {
            let held = unsafe { own_property(global, k) };
            let Some(OwnProperty::Data(ctor, _) | OwnProperty::Public(ctor)) = held else {
                members.push((format!(".{name}"), global, k, false));
                continue;
            };
            let is_ctor = crate::object::constructor_identity(ctor).is_some();
            members.push((format!(".{name}"), global, k, is_ctor));
            for (member, k) in function_members(ctor, false) {
                members.push((format!("{name}.{member}"), ctor, k, false));
            }
        }
        assert!(members.len() > 120, "{} members", members.len());
        // The namespace objects hold their functions themselves.
        let statics = members.len();
        for name in ["Math", "JSON", "Reflect", "Atomics"] {
            let Some(OwnProperty::Data(space, _) | OwnProperty::Public(space)) =
                (unsafe { own_property(global, key(name)) })
            else {
                panic!("{name} is a global");
            };
            for (member, k) in function_members(space, false) {
                members.push((format!("{name}.{member}"), space, k, false));
            }
        }
        assert!(members.len() > statics + 50, "{} members", members.len());
        let listed = |i: usize| i % 2 == 0;
        let lines = members.iter().enumerate().filter(|(i, _)| listed(*i));
        let mut text: String = lines.map(|(_, m)| format!("{}\n", m.0)).collect();
        text.push_str("Float64Array.of\n");
        arm(text);
        let f = program_function();
        let array = unsafe { own_property(global, key("Float64Array")) };
        let Some(OwnProperty::Data(array, _) | OwnProperty::Public(array)) = array else {
            panic!("Float64Array is a global");
        };
        assert!(!stores(array, key("of"), f), "an inherited static");
        let parent = crate::object::js_object_get_prototype_of(array);
        assert!(!stores(parent, key("of"), f), "the static it inherits");
        // The statics first: a replaced global function is no holder.
        let mut wrong = Vec::new();
        for on_global in [false, true] {
            for (i, (line, holder, k, is_ctor)) in members.iter().enumerate() {
                if line.starts_with('.') == on_global {
                    let refused = !stores(*holder, *k, f);
                    if refused != (listed(i) && !is_ctor) {
                        wrong.push((line.clone(), refused));
                    }
                }
            }
        }
        // `Function.prototype` is read-only.
        wrong.retain(|(line, _)| line != "Function.prototype");
        assert!(wrong.is_empty(), "(member, refused): {wrong:?}");
    });
}

/// A constructor keeps the prototype it inherits a directly called static
/// from; every other relink is made.
#[test]
fn a_relink_that_takes_a_called_static_away_is_refused() {
    in_a_realm(|global| {
        arm("Uint8Array.from\nFloat64Array.BYTES\nArray.from\n".to_string());
        let global_value = |name: &str| match unsafe { own_property(global, key(name)) } {
            Some(OwnProperty::Data(v, _) | OwnProperty::Public(v)) => v,
            _ => panic!("{name} is a global"),
        };
        let other = crate::object::js_object_create(f64::from_bits(crate::value::TAG_NULL));
        let relinks = |target: f64, proto: f64| {
            crate::exception::catch_js_throw(|| {
                crate::object::js_object_set_prototype_of(target, proto)
            })
            .is_ok()
        };
        let bytes = global_value("Uint8Array");
        let parent = crate::object::js_object_get_prototype_of(bytes);
        assert!(!relinks(bytes, other), "an inherited static is called");
        assert!(relinks(bytes, parent), "the same prototype");
        assert!(relinks(global_value("Float64Array"), other));
        assert!(relinks(global_value("Array"), other), "an own static");
        assert!(relinks(program_function(), other));
    });
}

#[test]
fn an_unarmed_guard_and_program_members_store() {
    in_a_realm(|global| {
        let f = program_function();
        let parse_int = key("parseInt");
        assert!(stores(global, key("escape"), f), "unarmed");
        arm(".parseInt\n.escape\n".into());
        assert!(!stores(global, parse_int, f), "armed");
        let Some(OwnProperty::Data(own, _) | OwnProperty::Public(own)) =
            (unsafe { own_property(global, parse_int) })
        else {
            panic!("parseInt is a global");
        };
        assert!(stores(global, parse_int, own), "the value it has");
        assert!(stores(global, key("swGuardNew"), f), "a new member");
        // A member that holds the program's own function is the program's,
        // bound or not.
        let bound = crate::closure::js_closure_alloc(&crate::closure::BOUND_FUNCTION_INFO, 3);
        for i in 0..3 {
            crate::closure::js_closure_set_capture_f64(bound, i, f);
        }
        for held in [f, crate::value::js_nanbox_pointer(bound as i64)] {
            assert!(!is_builtin_function(held));
            assert!(!guards(held));
        }
        assert!(is_builtin_function(own));
    });
}

/// The key test answers from what the string carries: an atom's hash, a key
/// word, a short string's word, else the text. No form misses a member.
#[test]
fn every_form_of_a_member_name_is_found() {
    in_a_realm(|global| {
        arm(".encodeURIComponent\n.atob\n".into());
        for name in ["encodeURIComponent", "atob"] {
            let fresh = key(name);
            let atom = atom_of(fresh);
            let mut forms = vec![fresh, atom, key(name)];
            if name.len() <= crate::value::SHORT_STRING_MAX_LEN {
                let short = crate::value::JSValue::try_short_string(name.as_bytes()).unwrap();
                forms.push(f64::from_bits(short.bits()));
            }
            for form in forms {
                assert!(may_name(form), "{name}");
                assert!(!stores(global, form, program_function()), "{name}");
            }
        }
        for other in ["zz0", "encodeURIComponenT", "swGuardOther", ""] {
            let other = key(other);
            let atom = atom_of(other);
            assert_eq!(may_name(other), may_name(atom));
            assert!(stores(global, other, 1.0));
        }
        assert!(!may_name(1.0));
    });
}

/// A store to `Uint8Array.from` does not change what `Buffer.from` names:
/// `Buffer` has its own; `Float64Array` inherits `%TypedArray%.from`.
#[test]
fn an_own_member_of_the_heir_is_not_inherited() {
    in_a_realm(|global| {
        let ctor = |name: &str| match unsafe { own_property(global, key(name)) } {
            Some(OwnProperty::Data(v, _) | OwnProperty::Public(v)) => v,
            _ => panic!("{name} is a global"),
        };
        let (buffer, bytes) = (ctor("Buffer"), ctor("Uint8Array"));
        arm("Buffer.from\n".into());
        assert!(!stores(buffer, key("from"), program_function()));
        assert!(stores(bytes, key("from"), program_function()));
        arm("Float64Array.of\n".into());
        let typed_array = crate::object::js_object_get_prototype_of(ctor("Float64Array"));
        assert!(!stores(typed_array, key("of"), program_function()));
    });
}
