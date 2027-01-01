//! A program that never installs the JSON engine still parses: the native callers do.

use super::*;

const SCAN: &str = "crate::json::scan_parser_roots_mut";

#[test]
fn the_first_parse_of_a_thread_registers_the_scan_of_the_parser_tables() {
    std::thread::spawn(|| {
        crate::gc::gc_init();
        let scanned = || crate::gc::mutable_root_scanner_names_for_test().contains(&SCAN);
        assert!(!scanned(), "premise: nothing was parsed");
        let text = br#"{"first":[1,{"second":"a string of some length"}]}"#;
        let text = js_string_from_bytes(text.as_ptr(), text.len() as u32);
        unsafe { js_json_parse(text) };
        assert!(
            scanned(),
            "the parser's tables hold cells and nothing scans them"
        );
    })
    .join()
    .unwrap();
}
