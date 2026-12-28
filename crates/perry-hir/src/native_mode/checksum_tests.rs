//! `crc32c` of the memory package.

use super::debug_tests::debug;
use super::lower_tests::{lower, refuses, text};

const IMPORT: &str = "import { crc32c } from \"@perryts/native\"\n";

#[test]
fn a_checksum_is_one_call_with_a_range() {
    let body = format!(
        "{IMPORT}export function f(crc: u32, a: Uint8Array, from: u32, to: u32): u32 {{
           return crc32c(crc, a, from, to)
         }}"
    );
    let text = text(&body);
    assert_eq!(text.matches("Crc32c").count(), 1, "{text}");
    assert!(!text.contains("F64") && !text.contains("Require"), "{text}");
    assert!(lower(&body).has_crc32c);
    assert!(!lower("export function f(a: u32): u32 { return a }").has_crc32c);
}

#[test]
fn a_debug_build_checks_the_range_and_the_memory() {
    let module = debug(
        "import { crc32c } from \"@perryts/native\"
         export function f(a: Uint8Array, from: u32, to: u32): u32 { return crc32c(0, a, from, to) }",
    );
    let text = format!("{:?}", module.functions);
    for check in ["Index(", "Fits(", "CheckMemory"] {
        assert!(text.contains(check), "{check}: {text}");
    }
}

#[test]
fn a_checksum_takes_bytes_and_a_range() {
    let f = |params: &str, call: &str| {
        format!("{IMPORT}export function f({params}): u32 {{ return {call} }}")
    };
    let bytes = "`crc32c` takes a `Uint8Array`, not";
    refuses(&f("a: Uint32Array", "crc32c(0, a, 0, 4)"), bytes);
    refuses(&f("a: Int8Array", "crc32c(0, a, 0, 4)"), bytes);
    refuses(&f("a: u32", "crc32c(0, a, 0, 4)"), bytes);
    let arguments = "`crc32c` does not take these arguments";
    refuses(&f("a: Uint8Array", "crc32c(0, a)"), arguments);
    refuses(&f("a: Uint8Array", "crc32c(0, a, 0, 4, 5)"), arguments);
}
