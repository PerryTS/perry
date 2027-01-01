use super::image_checks::*;
use super::*;
use crate::string::StringHeader;

#[test]
fn tracked_classifier_accepts_image_heap_and_malloc_strings() {
    admits_image_heap_and_malloc_strings();
}

#[test]
fn tracked_classifier_rejects_null_forged_and_image_edge_addresses() {
    rejects_null_forged_and_image_edge_addresses();
}

#[test]
fn section_bounds_hold_the_in_section_image() {
    section_holds_the_in_section_image();
}

#[test]
fn counterfeit_images_are_rejected_in_data_stack_and_heap() {
    rejects_counterfeits_in_data_stack_and_heap();
}

/// The layout codegen emits (`string_pool/image.rs`): payload padded to 8,
/// then the atom hash. The runtime's own images share it. Every validator
/// must admit it; a size check that forgets the hash trailer rejects every
/// program literal (`path.join("a", "b")` threw ERR_INVALID_ARG_TYPE).
#[test]
fn image_size_covers_the_atom_hash_trailer() {
    assert_eq!(std::mem::size_of::<Image>(), 48);
    assert_eq!(crate::string::image_string_gc_size(7), 48);
    assert_eq!(crate::string::image_string_gc_size(0), 40);
    let _scope = crate::gc::GcSuppressScope::new();
    unsafe {
        let runtime = crate::object::runtime_layouts::test_image_string();
        assert!(try_read_string_header(runtime).is_some(), "runtime image");
        assert!(
            try_read_string_header(&IMAGE.string).is_some(),
            "fixture image"
        );
    }
}

#[test]
fn native_string_validators_use_canonical_classifier() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let output = crate::test_support::python_command()
        .arg(root.join("scripts/check/string_validator_inventory.py"))
        .output()
        .expect("source invariant requires Python 3");
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn string_classifier_checks_type_layout_and_empty_singleton() {
    let _scope = crate::gc::GcSuppressScope::new();
    unsafe {
        assert!(try_read_string_header(&IMAGE.string).is_some());
        assert!(try_read_string_header(crate::string::js_get_empty_string()).is_some());
        assert!(try_read_string_header(std::ptr::null()).is_none());
        let object = crate::object::js_object_alloc(0, 0);
        assert!(try_read_string_header(object.cast()).is_none());
        let string = crate::string::js_string_from_bytes(b"valid".as_ptr(), 5);
        let saved = (*string).capacity;
        (*string).capacity = u32::MAX;
        assert!(try_read_string_header(string).is_none());
        (*string).capacity = saved;
        assert!(try_read_string_header(string).is_some());
    }
}

pub(super) fn image_string() -> *const StringHeader {
    &IMAGE.string
}

/// The image strings that only the test build declares.
const TEST_STRINGS: &[&str] = &[];

/// An image string is marked as the one atom of its text. Without a record that the
/// atom table reads, a text made at run time gets a second atom, and the property
/// that this string names is not found. A record outside the bounds of its section
/// is no record.
#[test]
#[cfg(not(target_family = "wasm"))]
fn every_image_string_is_the_atom_of_its_text() {
    crate::test_support::bootstrap_test_thread();
    let (start, end) = super::image::bounds();
    let mut read = 0;
    let mut lost = Vec::new();
    for addr in (start + GC_HEADER_SIZE..end).step_by(8) {
        // SAFETY: `header` checks the bounds and the header before the text is read.
        let text = unsafe {
            if super::image::header(addr).is_none() {
                continue;
            }
            let string = addr as *const StringHeader;
            std::slice::from_raw_parts(
                crate::string::string_data(string),
                (*string).byte_len as usize,
            )
        };
        read += 1;
        let hash = crate::object::runtime_layouts::atom_hash(text);
        let atom = crate::string::atom_lookup(text, hash).map(|atom| atom as usize);
        let name = String::from_utf8_lossy(text);
        if atom != Some(addr) && !TEST_STRINGS.contains(&&*name) {
            lost.push(name);
        }
    }
    assert!(read > 500, "only {read} image strings read");
    assert!(lost.is_empty(), "no atom record in the section: {lost:?}");
}
