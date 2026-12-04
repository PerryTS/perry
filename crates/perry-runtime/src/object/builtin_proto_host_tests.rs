use super::*;
use crate::object::builtin_proto::pristine;

/// Restores this thread's intrinsic slots and publication state when a test
/// ends: the slots are per agent, and other tests on the thread read them.
struct SlotGuard {
    slots: Vec<*const ObjectHeader>,
}

impl SlotGuard {
    fn new() -> Self {
        reset_host_realm_pristine_for_test();
        SlotGuard {
            slots: (0..FAMILIES)
                .map(crate::agent_ptrs::intrinsic_proto)
                .collect(),
        }
    }
}

impl Drop for SlotGuard {
    fn drop(&mut self) {
        for (family, &slot) in self.slots.iter().enumerate() {
            crate::agent_ptrs::publish_intrinsic_proto(family, slot);
        }
        reset_host_realm_pristine_for_test();
    }
}

/// A fresh ordinary object standing in for a realm prototype.
unsafe fn realm_proto() -> *mut ObjectHeader {
    let proto = crate::object::js_object_alloc(0, 2);
    let key = crate::string::js_string_from_bytes(b"k".as_ptr(), 1);
    crate::object::js_object_set_field_by_name(proto, key, 1.0);
    proto
}

fn word(obj: *mut ObjectHeader) -> u64 {
    crate::value::js_nanbox_pointer(obj as i64).to_bits()
}

unsafe fn s(text: &str) -> f64 {
    let p = crate::string::js_string_from_bytes(text.as_ptr(), text.len() as u32);
    f64::from_bits(crate::value::JSValue::string_ptr(p).bits())
}

/// The message of the `TypeError` a program write threw.
unsafe fn thrown_message(exception: f64) -> String {
    let err = crate::value::js_nanbox_get_pointer(exception) as *const crate::error::ErrorHeader;
    assert!(!err.is_null(), "a thrown value must be an error pointer");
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

/// A program store `obj[key] = value`; the thrown message if refused.
unsafe fn program_store(obj: *mut ObjectHeader, key: &[u8], value: f64) -> Result<(), String> {
    let key = crate::string::js_string_from_bytes(key.as_ptr(), key.len() as u32);
    crate::exception::catch_js_throw(|| crate::object::js_object_set_field_by_name(obj, key, value))
        .map(|_| ())
        .map_err(|thrown| thrown_message(thrown))
}

#[test]
fn publishing_marks_the_realm_prototypes_and_withdraws_absent_families() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    let _slots = SlotGuard::new();
    unsafe {
        let object = realm_proto();
        let string = realm_proto();
        let mut words = [0u64; FAMILIES];
        words[BuiltinProto::Object as usize] = word(object);
        words[BuiltinProto::String as usize] = word(string);
        assert_eq!(
            perry_host_realm_publish_pristine_v1(words.as_ptr(), FAMILIES as u32),
            1
        );
        assert_eq!(host_realm_pristine_state(), 1);
        assert!(
            pristine(BuiltinProto::String),
            "the realm's String.prototype, unmodified"
        );
        assert!(pristine(BuiltinProto::Object));
        assert!(
            !pristine(BuiltinProto::Map),
            "a family the host did not supply is withdrawn"
        );
        assert_eq!(
            crate::agent_ptrs::intrinsic_proto(BuiltinProto::String as usize),
            string as *const _
        );
        // DEC 250: the published prototype is a sealed intrinsic like the
        // agent's own. The program's store into an image member is refused
        // before anything changes, so the fact stands.
        let key = crate::string::js_string_from_bytes(b"k".as_ptr(), 1);
        assert_eq!(
            program_store(string, b"k", 7.0),
            Err("Cannot replace built-in member String.prototype.k: built-in objects are read-only in a compiled program (adding a new member is allowed)".into())
        );
        assert_eq!(
            crate::object::js_object_get_field_by_name_f64(string, key),
            1.0
        );
        assert!(
            pristine(BuiltinProto::String),
            "a refused write changes nothing"
        );
        // An added member is admitted: it withdraws the fact at once.
        assert_eq!(program_store(string, b"p", 7.0), Ok(()));
        assert!(
            !pristine(BuiltinProto::String),
            "the add withdrew the fact at once"
        );
        assert!(pristine(BuiltinProto::Object), "only its own family");
        assert_eq!(program_store(string, b"p", 1.0), Ok(()));
        assert!(!pristine(BuiltinProto::String), "set-only: never reopened");
    }
}

/// DEC 250 on the published prototypes: relinking `%String.prototype%` is
/// refused and changes nothing; the admitted `constructor` write on
/// `%Object.prototype%` withdraws String too, since `%Object.prototype%` is on
/// every family's chain; adding any other key to it is refused.
#[test]
fn an_object_prototype_relink_or_write_is_refused_and_constructor_withdraws_string_too() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    let _slots = SlotGuard::new();
    unsafe {
        let object = realm_proto();
        let string = realm_proto();
        let mut words = [0u64; FAMILIES];
        words[BuiltinProto::Object as usize] = word(object);
        words[BuiltinProto::String as usize] = word(string);
        assert_eq!(
            perry_host_realm_publish_pristine_v1(words.as_ptr(), FAMILIES as u32),
            1
        );
        assert!(pristine(BuiltinProto::String));
        let thrown = crate::exception::catch_js_throw(|| {
            crate::object::js_object_set_prototype_of(
                crate::value::js_nanbox_pointer(string as i64),
                f64::from_bits(crate::value::TAG_NULL),
            )
        })
        .expect_err("a program relink of String.prototype is refused");
        assert_eq!(
            thrown_message(thrown),
            "Cannot change the prototype of built-in String.prototype: built-in objects are read-only in a compiled program"
        );
        assert!(
            pristine(BuiltinProto::String),
            "a refused relink changes nothing"
        );
        assert_eq!(program_store(object, b"constructor", 1.0), Ok(()));
        assert!(!pristine(BuiltinProto::Object));
        assert!(
            !pristine(BuiltinProto::String),
            "Object.prototype is on every family's chain"
        );
        // Object.prototype gains no key, written or not.
        assert_eq!(
            program_store(object, b"charCodeAt", 1.0),
            Err("Cannot add member Object.prototype.charCodeAt: built-in objects are read-only in a compiled program".into())
        );
        let key = crate::string::js_string_from_bytes(b"charCodeAt".as_ptr(), 10);
        assert_eq!(
            crate::object::js_object_get_field_by_name_f64(object, key).to_bits(),
            crate::value::TAG_UNDEFINED,
            "the refused add left no member"
        );
    }
}

#[test]
fn a_second_realm_on_the_thread_withdraws_every_family_for_good() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    let _slots = SlotGuard::new();
    unsafe {
        let mut words = [0u64; FAMILIES];
        words[BuiltinProto::Object as usize] = word(realm_proto());
        words[BuiltinProto::String as usize] = word(realm_proto());
        assert_eq!(
            perry_host_realm_publish_pristine_v1(words.as_ptr(), FAMILIES as u32),
            1
        );
        assert!(pristine(BuiltinProto::String));
        let mut second = [0u64; FAMILIES];
        second[BuiltinProto::Object as usize] = word(realm_proto());
        second[BuiltinProto::String as usize] = word(realm_proto());
        assert_eq!(
            perry_host_realm_publish_pristine_v1(second.as_ptr(), FAMILIES as u32),
            2
        );
        assert_eq!(host_realm_pristine_state(), 2);
        for (family, _) in BuiltinProto::ALL {
            assert!(!pristine(family), "{family:?}");
        }
        assert_eq!(
            perry_host_realm_publish_pristine_v1(words.as_ptr(), FAMILIES as u32),
            2,
            "never reopened"
        );
        assert!(!pristine(BuiltinProto::String));
        assert_eq!(
            perry_host_realm_publish_pristine_v1(words.as_ptr(), 3),
            0,
            "wrong family count"
        );
    }
}

#[test]
fn the_host_withdrawal_patches_every_slot() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    let _slots = SlotGuard::new();
    unsafe {
        let mut words = [0u64; FAMILIES];
        words[BuiltinProto::Object as usize] = word(realm_proto());
        words[BuiltinProto::String as usize] = word(realm_proto());
        assert_eq!(
            perry_host_realm_publish_pristine_v1(words.as_ptr(), FAMILIES as u32),
            1
        );
        perry_host_realm_withdraw_pristine_v1();
        assert_eq!(host_realm_pristine_state(), 2);
        assert!(!pristine(BuiltinProto::String));
    }
}

/// The coordinator's case under DEC 250: a fast-path call, then the program
/// tries to patch `String.prototype.charCodeAt`; the patch is refused before
/// anything changes, so the fact stands and the next call runs the builtin.
/// The agent's own String.prototype stands in for the realm's here, since the
/// generic `[[Get]]` of a primitive resolves through it without a host.
#[test]
fn a_patch_after_a_fast_path_call_is_refused_and_the_next_call_runs_the_builtin() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    let _slots = SlotGuard::new();
    let scope = crate::gc::RuntimeHandleScope::new();
    unsafe {
        let string_proto = crate::object::builtin_prototype_value("String");
        let object_proto = crate::object::builtin_prototype_value("Object");
        assert_eq!(
            string_proto.to_bits() & !crate::value::POINTER_MASK,
            crate::value::POINTER_TAG,
            "premise: the agent has a String.prototype object"
        );
        let mut words = [0u64; FAMILIES];
        words[BuiltinProto::Object as usize] = object_proto.to_bits();
        words[BuiltinProto::String as usize] = string_proto.to_bits();
        assert_eq!(
            perry_host_realm_publish_pristine_v1(words.as_ptr(), FAMILIES as u32),
            1
        );
        let abc = scope.root_nanbox_f64(s("abc"));
        assert!(
            pristine(BuiltinProto::String),
            "premise: the fast path is taken"
        );
        assert_eq!(
            crate::object::builtin_proto_entries::js_string_m_charCodeAt1(
                abc.get_nanbox_f64(),
                1.0
            ),
            98.0
        );

        let proto = (string_proto.to_bits() & crate::value::POINTER_MASK) as *mut ObjectHeader;
        assert_eq!(
            program_store(proto, b"charCodeAt", 1.0),
            Err("Cannot replace built-in member String.prototype.charCodeAt: built-in objects are read-only in a compiled program (adding a new member is allowed)".into())
        );
        assert!(
            pristine(BuiltinProto::String),
            "the refused patch changed nothing"
        );
        assert_eq!(
            crate::object::builtin_proto_entries::js_string_m_charCodeAt1(
                abc.get_nanbox_f64(),
                1.0
            ),
            98.0,
            "the next call runs the builtin"
        );
    }
}

/// The host builds its prototypes outside `as_builtin_definition`, so adding a
/// builtin name may have shadowed the word before publication; publication
/// (before any author code) starts it unshadowed, as runtime-populated
/// prototypes do at birth.
#[test]
fn publication_clears_a_shadow_bit_left_by_the_hosts_construction() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    let _slots = SlotGuard::new();
    unsafe {
        let object = realm_proto();
        let string = realm_proto();
        crate::object::shadow::set_bit(string);
        assert!(
            crate::object::layout_desc::word_is_shadowed((*string).parent_class_id),
            "premise"
        );
        let mut words = [0u64; FAMILIES];
        words[BuiltinProto::Object as usize] = word(object);
        words[BuiltinProto::String as usize] = word(string);
        assert_eq!(
            perry_host_realm_publish_pristine_v1(words.as_ptr(), FAMILIES as u32),
            1
        );
        assert!(!crate::object::layout_desc::word_is_shadowed(
            (*string).parent_class_id
        ));
        assert!(pristine(BuiltinProto::String));
    }
}

#[test]
fn an_ecma262_only_realm_publishes_its_families_and_withdraws_the_rest() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    let _slots = SlotGuard::new();
    unsafe {
        let string = realm_proto();
        let mut words = [0u64; BuiltinProto::REALM_INTRINSICS];
        words[BuiltinProto::String as usize] = word(string);
        assert_eq!(
            perry_host_realm_publish_pristine_v1(words.as_ptr(), 0),
            0,
            "invalid count"
        );
        assert_eq!(host_realm_pristine_state(), 0);
        assert_eq!(
            perry_host_realm_publish_pristine_v1(
                words.as_ptr(),
                BuiltinProto::REALM_INTRINSICS as u32
            ),
            1
        );
        assert!(pristine(BuiltinProto::String));
        assert!(
            !pristine(BuiltinProto::Buffer),
            "a family past count is withdrawn"
        );
        assert_eq!(
            crate::agent_ptrs::intrinsic_proto(BuiltinProto::String as usize),
            string as *const _
        );
    }
}
