//! Linked wasm checks: bounds, atom records and the agent's intern table.
use super::atom_record_rule::{Place, check_name, missing_record};
use super::*;
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn check_atoms() {
    let mut checked = 0;
    // The fixture's temporary heap input exists only to probe the real
    // intern entry point; no collection may run with that raw input live.
    let _no_gc = crate::gc::GcSuppressScope::new();
    let (start, end) = atom_bounds();
    let mut names = BTreeMap::<&[u8], Vec<(Place, usize)>>::new();
    unsafe {
        for atom in image_atoms() {
            let Some(bytes) = atom_bytes(atom).filter(|bytes| !bytes.is_empty()) else {
                continue;
            };
            let place = match (*atom)._pad {
                _ if !(start..end).contains(&(atom as usize)) => Place::Runtime,
                [_, 0, 0] => Place::Site,
                [1, 1, 0] => Place::Colour,
                flags => panic!("invalid atom flags {flags:?} for {bytes:?}"),
            };
            let records = names.entry(bytes).or_default();
            records.push((place, (*atom).string as usize));
            if place == Place::Runtime {
                continue;
            }
            assert!(crate::string::is_image_string((*atom).string));
            // Longer keys are imageable, but are outside the runtime intern
            // table's existing eligibility contract.
            if bytes.len() > crate::string::INTERN_MAX_BYTE_LEN as usize {
                continue;
            }
            let heap = crate::string::js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32);
            let interned = crate::string::js_string_intern(heap, (*atom).hash);
            assert_eq!(
                interned,
                (*atom).string,
                "program image atom must be the intern table's answer"
            );
            if bytes == b"wrt2cSharedKey" && place == Place::Site {
                eprintln!(
                    "wasm atom coalescing: wrt2cSharedKey atom={:p} string={:p} intern={:p}",
                    atom,
                    (*atom).string,
                    interned
                );
            }
            checked += 1;
        }
    }
    for (name, records) in &names {
        if let Err(fault) = check_name(records) {
            panic!("atom {:?}: {fault}", String::from_utf8_lossy(name));
        }
    }
    eprintln!("wasm program image atoms: {checked} intern lookups passed");
    check_layout_keys();
    super::literal_birth::check_image_indices();
}

/// Every atom a linked layout's key points at is a record of the image. A program
/// without the runtime's object part links no list and looks no name up.
fn check_layout_keys() {
    if crate::object_value_doors::RUNTIME_ATOMS.get().is_none() {
        return;
    }
    let records: BTreeSet<usize> = image_atoms().map(|atom| atom as usize).collect();
    let mut keys = 0;
    for desc in super::literal_birth::image_descriptors() {
        let d = unsafe { &*desc };
        if d.key_count == 0 {
            continue;
        }
        let named = unsafe { std::slice::from_raw_parts(d.keys, d.key_count as usize) };
        if let Some(atom) = missing_record(named.iter().map(|key| key.atom as usize), &records) {
            let name = unsafe { atom_bytes(atom as *const StaticAtom) }.unwrap_or_default();
            panic!(
                "layout key without an atom record in the image: {:?} at {atom:#x}",
                String::from_utf8_lossy(name)
            );
        }
        keys += named.len();
    }
    eprintln!("wasm layout keys: {keys} atom records found");
}
