//! #15209: a named import of a name a bundled shim does not implement takes
//! the same #463 gate as the member form, instead of binding `undefined`.

#![cfg(test)]

use crate::Module;
use perry_diagnostics::SourceCache;

fn hir(src: &str) -> String {
    let src = src.to_string();
    let module: Module = std::thread::Builder::new()
        .stack_size(32 * 1024 * 1024)
        .spawn(move || {
            let mut cache = SourceCache::new();
            let parsed =
                perry_parser::parse_typescript_with_cache(&src, "shim_named.ts", &mut cache)
                    .expect("parse should succeed");
            crate::lower_module(&parsed.module, "test", "shim_named.ts")
                .expect("lower should succeed")
        })
        .expect("spawn lower thread")
        .join()
        .expect("lower thread panicked");
    format!("{module:?}")
}

#[test]
fn unimplemented_shim_named_import_is_gated_like_the_member_form() {
    let named = hir("import { fetchText } from \"node-fetch\"; console.log(fetchText(\"x\"));");
    assert!(
        named.contains("node-fetch.fetchText is not implemented in Perry"),
        "the named form must lower to the #463 deferred throw: {named}"
    );
    let member = hir("import fetch from \"node-fetch\"; console.log(fetch.fetchText(\"x\"));");
    assert!(
        member.contains("node-fetch.fetchText is not implemented in Perry"),
        "the member form is the reference: {member}"
    );
}

#[test]
fn implemented_and_type_only_shim_imports_are_not_gated() {
    let h = hir("import { Headers } from \"node-fetch\"; console.log(new Headers());");
    assert!(
        !h.contains("is not implemented in Perry"),
        "an implemented export must bind normally: {h}"
    );
    let h = hir("import { fetchText } from \"node-fetch\"; const n: number = 1; console.log(n);");
    assert!(
        !h.contains("is not implemented in Perry"),
        "an unused specifier must not be gated: {h}"
    );
}
