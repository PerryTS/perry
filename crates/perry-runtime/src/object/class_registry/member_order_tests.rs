use super::*;
use crate::object::class_image::string_member_order;

#[test]
fn borrowed_order_preserves_partitions_ties_and_exact_bytes() {
    let mut orders = StringMemberOrderTable::new();
    for (class, is_static, name, order) in [
        (19, false, b"z".as_slice(), 7),
        (19, true, b"z".as_slice(), 11),
        (20, false, b"z".as_slice(), 13),
        (19, false, b"".as_slice(), 17),
        (19, false, b"\xed\xa0\x80".as_slice(), 23),
    ] {
        orders.insert((class, is_static, name.to_vec()), order);
    }
    for ((class, is_static, name), order) in &orders {
        assert_eq!(
            string_member_order(&orders, *class, *is_static, name),
            Some(*order)
        );
    }
    assert_eq!(string_member_order(&orders, 19, false, b"missing"), None);
    assert_eq!(string_member_order(&orders, 20, true, b"z"), None);
}

#[test]
fn reflection_order_keeps_definition_order_deletion_and_alias_rules() {
    const CLASS: u32 = 0x7d01_3253;
    {
        let mut guard = CLASS_STRING_MEMBER_ORDERS.write().unwrap();
        let orders = guard.get_or_insert_with(Default::default);
        for (name, instance, static_order) in [
            (b"z".as_slice(), 1, 4),
            (b"a".as_slice(), 2, 1),
            (b"tie".as_slice(), 2, 3),
            (b"@@iterator".as_slice(), 3, 2),
            (b"deleted".as_slice(), u32::MAX, u32::MAX),
        ] {
            orders.insert((CLASS, false, name.to_vec()), instance);
            orders.insert((CLASS, true, name.to_vec()), static_order);
        }
    }
    let input = [
        "unknown",
        "deleted",
        "tie",
        "z",
        "@@asyncIterator",
        "a",
        "z",
        "@@iterator",
    ];
    let mut instance: Vec<Vec<u8>> = input.iter().map(|name| name.as_bytes().to_vec()).collect();
    let mut statics = instance.clone();
    order_class_string_member_names(CLASS, false, &mut instance);
    order_class_string_member_names(CLASS, true, &mut statics);
    assert_eq!(
        instance,
        ["z", "a", "tie", "@@iterator", "unknown"].map(|s| s.as_bytes().to_vec())
    );
    assert_eq!(
        statics,
        ["a", "@@iterator", "tie", "z", "unknown"].map(|s| s.as_bytes().to_vec())
    );
    CLASS_STRING_MEMBER_ORDERS
        .write()
        .unwrap()
        .as_mut()
        .unwrap()
        .retain(|(class, _, _), _| *class != CLASS);
}

/// R-CLASS-RECORD-STATIC: a record answers the registrations module init no
/// longer makes, and a run-time entry (a change) wins over it.
#[test]
fn a_class_record_answers_and_run_time_entries_win() {
    use super::super::declarations::{
        register_class_declaration, ClassDeclaration, ClassMemberDecl, CLASS_DECL_DECLARED,
        CLASS_DECL_RECORD, CLASS_MEMBER_METHOD, CLASS_MEMBER_NAME_UTF8,
    };
    const CID: u32 = 61_907;
    const PLAIN: u32 = 61_908;
    let method = |name: &'static [u8], order: u32, length: i16| ClassMemberDecl {
        name: name.as_ptr(),
        code: std::ptr::null(),
        entry: std::ptr::null(),
        name_len: name.len() as u32,
        definition_order: order,
        param_count: 3,
        kind: CLASS_MEMBER_METHOD,
        flags: CLASS_MEMBER_NAME_UTF8,
        set_length: length,
    };
    // `m` twice: the order is the first definition's, the length the last's.
    let members: &'static [ClassMemberDecl] = Box::leak(Box::new([
        method(b"m", 5, 1),
        method(b"n", 6, 2),
        method(b"m", 9, 3),
    ]));
    let record: &'static ClassDeclaration = Box::leak(Box::new(ClassDeclaration {
        flags: ClassDeclaration::flags_of(members) | CLASS_DECL_DECLARED | CLASS_DECL_RECORD,
        length: 4,
        ..ClassDeclaration::native(members)
    }));
    register_class_declaration(CID, record).expect("record registers");
    // A native declaration with the same members is no record.
    let plain: &'static ClassDeclaration = Box::leak(Box::new(ClassDeclaration::native(members)));
    register_class_declaration(PLAIN, plain).expect("native registers");

    assert!(super::super::registration::is_class_id_registered(CID));
    assert_eq!(super::super::class_meta::class_length_for_id(CID), Some(4));
    assert_eq!(super::super::class_meta::class_length_for_id(PLAIN), None);
    let order = |cid, name: &[u8]| {
        let orders = CLASS_STRING_MEMBER_ORDERS.read().ok();
        super::super::registration::class_string_member_order(
            orders.as_ref().and_then(|g| g.as_ref()),
            cid,
            false,
            name,
        )
    };
    assert_eq!(order(CID, b"m"), Some(5));
    assert_eq!(order(CID, b"n"), Some(6));
    assert_eq!(order(PLAIN, b"m"), None);
    assert_eq!(
        super::super::parent_static::class_method_bind_length_bytes(CID, b"m"),
        Some(3)
    );
    assert_eq!(
        super::super::parent_static::class_method_bind_length_bytes(CID, b"n"),
        Some(2)
    );

    // A later registration merges with the record's order; a retirement then
    // wins, and a re-registration replaces it.
    super::super::registration::record_class_string_member_order(CID, b"n".to_vec(), false, 8);
    assert_eq!(order(CID, b"n"), Some(6));
    super::super::registration::invalidate_class_string_member_order_bytes(CID, b"n", false);
    assert_eq!(order(CID, b"n"), Some(u32::MAX));
    super::super::registration::record_class_string_member_order(CID, b"n".to_vec(), false, 12);
    assert_eq!(order(CID, b"n"), Some(12));
    // A run-time length wins over the record's.
    super::super::class_meta::js_register_class_length(CID, 7);
    assert_eq!(super::super::class_meta::class_length_for_id(CID), Some(7));
}
