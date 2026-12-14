use super::*;

/// A phase list: its names, their joined string and its membership test.
type PhaseList = (&'static [&'static str], &'static str, fn(&str) -> bool);

const LISTS: [PhaseList; 3] = [
    (REALM_REST_GLOBALS, REALM_REST_NAMES, realm_rest_global),
    (REALM_VALUE_GLOBALS, REALM_VALUE_NAMES, realm_value_global),
    (REALM_CORE_GLOBALS, REALM_CORE_NAMES, realm_core_global),
];

#[test]
fn the_phase_lists_partition_the_declared_keys() {
    for key in REALM_GLOBAL_KEYS {
        let owners = LISTS.iter().filter(|(_, _, member)| member(key)).count();
        assert_eq!(owners, 1, "{key}");
    }
    let listed: usize = LISTS.iter().map(|(list, _, _)| list.len()).sum();
    assert_eq!(listed, REALM_GLOBAL_KEYS.len());
}

#[test]
fn each_list_agrees_with_its_joined_names_and_its_membership_test() {
    for (list, joined, member) in LISTS {
        let mut names = alloc::string::String::new();
        for name in list {
            assert!(member(name), "{name}");
            names.push_str(name);
            names.push(' ');
        }
        assert_eq!(joined, names);
        assert!(!member("") && !member("NotAGlobal"));
    }
}

#[test]
fn a_global_position_is_its_declaration_index() {
    for (i, key) in REALM_GLOBAL_KEYS.iter().enumerate() {
        assert_eq!(realm_global_position(key), Some(i as u32));
    }
    assert_eq!(realm_global_position("Arr"), None);
    assert_eq!(realm_global_position("Arrays"), None);
    assert_eq!(realm_global_position("array"), None);
}

#[test]
fn only_core_and_rest_names_are_data_globals() {
    assert_eq!(realm_data_global("Array"), realm_global_position("Array"));
    assert_eq!(realm_data_global("Date"), realm_global_position("Date"));
    assert_eq!(realm_data_global("globalThis"), None);
    assert_eq!(realm_data_global("crypto"), None);
    assert_eq!(realm_data_global("NotAGlobal"), None);
}
