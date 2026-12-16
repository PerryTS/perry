//! `hoist_classes` top-level-binding scanner regression — split out of
//! `tests.rs`, which had crossed the 2000-line size gate.

use super::super::hoist_classes::extract_top_level_class_decls;

#[test]
fn regex_quote_before_local_superclass_keeps_class_in_cjs_iife() {
    // @smithy/core's serde CJS emit contains this sequence. The quote inside
    // the regex is not a string delimiter; treating it as one desynchronized
    // the top-level-binding scanner, hid `ReadableStreamRef`, and hoisted only
    // `ChecksumStream` ahead of the CommonJS IIFE.
    let src = r#"const splitHeader = (value) => {
    return value.replace(/\\"/g, '"');
};
const ReadableStreamRef = typeof ReadableStream === "function"
    ? ReadableStream
    : function () {};
class ChecksumStream extends ReadableStreamRef {}
module.exports = { ChecksumStream };
"#;

    let (blocks, hoisted_names, rest) = extract_top_level_class_decls(src);
    assert!(
        !hoisted_names.iter().any(|name| name == "ChecksumStream"),
        "a class depending on a CJS-local superclass must not hoist; hoisted block:\n{blocks}"
    );
    assert!(
        rest.contains("class ChecksumStream extends ReadableStreamRef"),
        "the class declaration must remain at its source position inside the factory"
    );
}

#[test]
fn multiline_var_declarator_keeps_dependent_class_in_cjs_iife() {
    // @redis/client declares its transpiled private-field helpers as one long
    // comma-separated `var` statement. The later helpers start on new lines;
    // missing them here hoists RedisClient out of the CommonJS factory and
    // severs the class methods' captures of those helper functions.
    let src = r#"var _RedisClient_instances, _a,
    _RedisClient_options,
    _RedisClient_isolationPool,
    _RedisClient_init;
class RedisClient {
    connect() { return _RedisClient_isolationPool(this); }
}
_RedisClient_isolationPool = function _RedisClient_isolationPool() {};
module.exports = { RedisClient };
"#;

    let (blocks, hoisted_names, rest) = extract_top_level_class_decls(src);
    assert!(
        !hoisted_names.iter().any(|name| name == "RedisClient"),
        "a class depending on a continued CJS-local declaration must not hoist; hoisted block:\n{blocks}"
    );
    assert!(
        rest.contains("class RedisClient"),
        "the dependent class must remain inside the CommonJS factory"
    );
}

#[test]
fn a_rebound_parent_keeps_its_subclasses_after_the_write() {
    let source = r#"class P {}
P = class Replacement {};
class K extends P {}
class D extends K {}
module.exports = D;
"#;
    let (_, names, rest) = extract_top_level_class_decls(source);
    assert!(!names.iter().any(|name| name == "K" || name == "D"));
    assert!(rest.contains("P = class Replacement {};\nclass K extends P {}\nclass D extends K {}"));
}
