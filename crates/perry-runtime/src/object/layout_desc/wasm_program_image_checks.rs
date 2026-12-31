//! Linked wasm checks: bounds, weak atom identity and the agent's intern table.
use super::*;

pub(super) fn check_atoms() {
    let mut checked = 0;
    // The fixture's temporary heap input exists only to probe the real
    // intern entry point; no collection may run with that raw input live.
    let _no_gc = crate::gc::GcSuppressScope::new();
    unsafe {
        for atom in records::<StaticAtom>(atom_bounds()) {
            let Some(bytes) = atom_bytes(atom) else {
                continue;
            };
            if bytes.is_empty() {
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
            let mut copies = 0;
            let mut colours = 0;
            for other in records::<StaticAtom>(atom_bounds()) {
                if atom_bytes(other) != Some(bytes) {
                    continue;
                }
                match (*other)._pad {
                    [_, 0, 0] => copies += 1,
                    [1, 1, 0] => colours += 1,
                    flags => panic!("invalid atom flags {flags:?} for {bytes:?}"),
                }
            }
            assert!(colours <= 1, "duplicate colour record for {bytes:?}");
            // None beside a colour record: no site of the program names the key, or the
            // runtime declares it and has its record in its own list.
            assert!(
                copies <= 1,
                "weak_odr atom must have one program address: {copies} of {bytes:?}"
            );
            for other in image_atoms() {
                assert!(
                    atom_bytes(other) != Some(bytes) || (*other).string == (*atom).string,
                    "the records of a name must share one string: {bytes:?}"
                );
            }
            if bytes == b"wrt2cSharedKey" {
                eprintln!(
                    "wasm atom coalescing: wrt2cSharedKey atom={:p} string={:p} intern={:p} copies={copies}",
                    atom,
                    (*atom).string,
                    interned
                );
            }
            checked += 1;
        }
    }
    eprintln!("wasm program image atoms: {checked} intern lookups passed");
    super::literal_birth::check_image_indices();
}
