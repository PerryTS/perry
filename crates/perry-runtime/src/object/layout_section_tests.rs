//! Exercise the linked image. Looking only at the declarations cannot catch empty bounds.
use super::*;

// Not in the section on Windows: the first record of an object file decides there
// whether the whole section of that name is writable, so this one could make the
// atoms beside it writable, outside the bounds.
#[cfg(not(target_family = "wasm"))]
#[used(linker)]
#[cfg_attr(target_vendor = "apple", unsafe(link_section = "__DATA,__perry_atoms"))]
#[cfg_attr(
    not(any(target_vendor = "apple", target_os = "windows")),
    unsafe(link_section = "perry_atoms")
)]
static mut WRITABLE_ATOM: StaticAtom = StaticAtom {
    hash: 0x12345678,
    string: std::ptr::null(),
    kind: crate::codegen_abi::ATOM_KIND_BINDING_SYMBOL,
    _pad: [0; 3],
    index: 0,
};

#[test]
#[cfg(not(target_family = "wasm"))]
fn a_runtime_descriptor_is_never_in_the_scanned_section() {
    // A runtime layout is reached through its symbol, never through a
    // position (DESIGN 3.2 item 9): the startup walk must not see it.
    let descriptor = crate::object::runtime_layouts::OBJECT_PROTOTYPE::desc();
    assert!(!descriptor.is_null());
    let matches = image_layouts()
        .filter(|p| p.cast_const() == descriptor)
        .count();
    assert_eq!(
        matches, 0,
        "a runtime descriptor must not be inside the scanned layout section"
    );
}

#[test]
#[cfg(not(target_family = "wasm"))]
fn linked_atom_sections_include_readonly_and_writable_records() {
    let descriptor = crate::object::runtime_layouts::OBJECT_PROTOTYPE::desc();
    unsafe extern "C" {
        #[link_name = "perry_atom_636f6e7374727563746f72"]
        static CONSTRUCTOR_ATOM: StaticAtom;
    }
    // The descriptor may use a const-readable view of the atom's facts.
    // Section enumeration owns the canonical record, not that private view.
    let readonly = std::ptr::addr_of!(CONSTRUCTOR_ATOM);
    assert_eq!(
        unsafe { (*(*(*descriptor).keys).atom).string },
        unsafe { (*readonly).string },
        "descriptor facts must name the canonical image string"
    );
    let atoms: Vec<_> = image_atoms().map(|p| p.cast_const()).collect();
    assert_eq!(atoms.iter().filter(|&&p| p == readonly).count(), 1);
    // Every atom that Perry emits for Windows is read-only.
    let writable = std::ptr::addr_of!(WRITABLE_ATOM);
    let in_section = usize::from(!cfg!(windows));
    assert_eq!(atoms.iter().filter(|&&p| p == writable).count(), in_section);
}

/// The atoms that only the test build declares.
const TEST_ATOMS: &[&str] = &[
    ":coldStore>",
    "first_birth_",
    "holes_",
    "prefixtest_",
    "slotorder_",
];

/// Wasm reads the runtime's atoms from a list, not from the section. An atom
/// missing there would be a property name the agent does not know as an atom.
#[test]
fn runtime_atom_list_is_the_section() {
    use crate::object::runtime_layouts::atom_list::runtime_atoms;
    let listed: std::collections::BTreeSet<_> = runtime_atoms().iter().map(|a| a.0).collect();
    assert_eq!(
        listed.len(),
        runtime_atoms().len(),
        "an atom is listed twice"
    );
    let section: std::collections::BTreeSet<_> = image_atoms().map(|a| a.cast_const()).collect();
    let outside: Vec<_> = listed
        .difference(&section)
        .map(|&atom| unsafe { crate::object::layout_desc::atom_bytes(atom) })
        .map(|text| String::from_utf8_lossy(text.unwrap_or(b"(symbol)")).into_owned())
        .collect();
    assert!(outside.is_empty(), "not in the section: {outside:?}");
    let missing: Vec<_> = section
        .difference(&listed)
        .filter(|&&atom| atom != std::ptr::addr_of!(WRITABLE_ATOM))
        // COFF closes the section with an all-zero marker record.
        .filter(|&&atom| unsafe { (*atom).hash } != 0)
        .map(|&atom| unsafe {
            crate::object::layout_desc::atom_bytes(atom)
                .map(|text| String::from_utf8_lossy(text).into_owned())
                .unwrap_or_else(|| format!("kind {} index {}", (*atom).kind, (*atom).index))
        })
        .filter(|name| !TEST_ATOMS.iter().any(|test| name.contains(test)))
        .collect();
    assert!(
        missing.is_empty(),
        "add to runtime_layouts/atom_list.rs: {missing:?}"
    );
}

/// COFF keeps read-only and writable records apart, also under one section name. The
/// bounds then enclose one of the two sections, and the records of the other are lost.
#[test]
#[cfg(windows)]
fn no_section_is_linked_in_two_parts() {
    use std::io::Read;
    let mut image = [0; 4096];
    std::fs::File::open(std::env::current_exe().unwrap())
        .and_then(|mut file| file.read_exact(&mut image))
        .unwrap();
    let word = |at: usize| usize::from(u16::from_le_bytes([image[at], image[at + 1]]));
    let pe = word(0x3c);
    let table = pe + 24 + word(pe + 20);
    let mut names: Vec<_> = (0..word(pe + 6))
        .map(|i| String::from_utf8_lossy(&image[table + 40 * i..][..8]).into_owned())
        .collect();
    assert!(names.iter().any(|name| name == ".perryat"), "{names:?}");
    names.sort();
    let twice: Vec<_> = names.windows(2).filter(|two| two[0] == two[1]).collect();
    assert!(twice.is_empty(), "linked in two parts: {twice:?}");
}
