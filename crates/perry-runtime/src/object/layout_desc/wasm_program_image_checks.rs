//! Linked wasm checks: bounds, atom records and the agent's intern table.
use super::atom_record_rule::{Record, check_name, missing_record};
use super::*;
use std::collections::BTreeMap;

pub(super) fn check_atoms() {
    let mut checked = 0;
    // The fixture's temporary heap input exists only to probe the real
    // intern entry point; no collection may run with that raw input live.
    let _no_gc = crate::gc::GcSuppressScope::new();
    let mut names = BTreeMap::<&[u8], [Vec<Record>; 2]>::new();
    unsafe {
        let section = records::<StaticAtom>(atom_bounds()).count();
        for (at, atom) in image_atoms().enumerate() {
            let listed = at >= section;
            let Some(bytes) = atom_bytes(atom) else {
                continue;
            };
            let colour = match (*atom)._pad {
                [_, 0, 0] => false,
                [1, 1, 0] => true,
                flags => panic!("invalid atom flags {flags:?} for {bytes:?}"),
            };
            let hash = crate::object::runtime_layouts::atom_hash(bytes);
            assert_eq!(
                (*atom).hash,
                hash,
                "the record of {bytes:?} is another name's"
            );
            names.entry(bytes).or_default()[usize::from(listed)].push(Record {
                colour,
                at: atom as usize,
                string: (*atom).string as usize,
            });
            if listed || bytes.is_empty() {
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
            if bytes == b"wrt2cSharedKey" && !colour {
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
    for (name, [section, list]) in &names {
        if let Err(fault) = check_name(section, list) {
            panic!("atom {:?}: {fault}", String::from_utf8_lossy(name));
        }
    }
    eprintln!("wasm program image atoms: {checked} intern lookups passed");
    // A colour record alone is what a name has that no site and no layout names.
    let strings = names.iter().filter_map(|(name, found)| {
        let record = found.iter().flatten().find(|record| !record.colour)?;
        Some((*name, record.string))
    });
    check_layout_keys(&strings.collect());
    super::literal_birth::check_image_indices();
}

/// Every string key of a linked layout has its record in the image. A program
/// without the runtime's object part links no list and looks no name up.
fn check_layout_keys(strings: &BTreeMap<&[u8], usize>) {
    if crate::object_value_doors::RUNTIME_ATOMS.get().is_none() {
        return;
    }
    let mut checked = 0;
    for desc in super::literal_birth::image_descriptors() {
        let d = unsafe { &*desc };
        if d.key_count == 0 {
            continue;
        }
        let keys = unsafe { std::slice::from_raw_parts(d.keys, d.key_count as usize) };
        // An empty record gives no name and the string 0, which no record has.
        let named = keys
            .iter()
            .map(|key| key.atom)
            .filter(|atom| unsafe { (**atom).kind == crate::codegen_abi::ATOM_KIND_STRING })
            .map(|atom| unsafe { (atom_bytes(atom).unwrap_or(b""), (*atom).string as usize) });
        if let Some((name, string)) = missing_record(named, strings) {
            panic!(
                "no atom record in the image for layout key {:?}, string {string:#x}",
                String::from_utf8_lossy(name)
            );
        }
        checked += keys.len();
    }
    eprintln!("wasm layout keys: {checked} atom records found");
}
