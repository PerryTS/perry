//! A statement that stands in a comment, a string or a template literal is
//! text: it names no export, and the wrap changes nothing in it.

use std::path::PathBuf;

use super::super::extract_exports::{
    extract_exports_from_source, extract_initial_object_exports,
    extract_named_exports_from_require, extract_object_literal_exports_from_require,
    extract_single_module_exports_assignment, module_exports_is_opaque, module_reexport_specs,
};
use super::super::extract_requires::extract_require_aliases_with_ranges;
use super::super::wrap::wrap_commonjs;

const TEXT: &str = "const q = require('./q');
module.exports = Other;
module.exports = require('./q');
module.exports = { a, b: 1 };
exports.c = 1;
exports['d'] = 1;
exports.e = require('./q');
Object.defineProperty(exports, 'f', { value: 1 });
__export(src_exports, { g: () => g });
class Other { }";

#[test]
fn a_scan_reads_the_code_alone() {
    let string = TEXT.replace('\'', "\"").replace('\n', "\\\n");
    for text in [
        format!("/*\n{TEXT}\n*/"),
        format!("f(`\n{TEXT}\n`);"),
        format!("f('\\\n{string}');"),
    ] {
        let source = format!("{text}\nconst real = require('./real');\nexports.real = 1;\n");
        assert_eq!(extract_exports_from_source(&source), ["real"], "{source}");
        assert_eq!(extract_initial_object_exports(&source), ["real"]);
        assert_eq!(extract_single_module_exports_assignment(&source), None);
        assert!(!module_exports_is_opaque(&source));
        assert!(module_reexport_specs(&source).is_empty());
        assert!(extract_named_exports_from_require(&source).is_empty());
        assert!(extract_object_literal_exports_from_require(&source).is_empty());
        let aliases = extract_require_aliases_with_ranges(&source);
        assert_eq!(aliases.len(), 1, "{source}");
        assert_eq!(aliases[0].0, "real");
        let wrapped = wrap_commonjs(&source, &PathBuf::from("/tmp/text/m.js"));
        assert!(wrapped.contains(&text), "{wrapped}");
    }
}

#[test]
fn the_same_statements_in_code_are_found() {
    let exports = extract_exports_from_source(TEXT);
    for name in ["a", "b", "c", "d", "e", "f", "g"] {
        assert!(exports.iter().any(|export| export == name), "{name}");
    }
    assert_eq!(module_reexport_specs(TEXT), ["./q"]);
    assert_eq!(extract_require_aliases_with_ranges(TEXT).len(), 1);
}
