//! A literal `require` of a compiled CommonJS module is a static edge
//! (design CJS_LINK 2026-10-26 §2.2, §7).
use super::wrap::{wrap_commonjs, wrap_commonjs_for_target};

fn wrapped(source: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("x.cjs"), "module.exports = { value: 1 };").unwrap();
    std::fs::write(dir.path().join("esm.mjs"), "export const value = 1;").unwrap();
    let result = wrap_commonjs(source, &dir.path().join("entry.cjs"));
    perry_parser::parse_typescript(&result, "wrapped.ts").expect("wrapper parses");
    result
}

#[test]
fn a_literal_require_in_the_body_is_the_edge_not_a_call_of_require() {
    let source = wrapped("const a = 1;\nconsole.log(require('./x.cjs').value);\n");
    assert!(
        source.contains("console.log(__perry_require_static_0().value);"),
        "{source}"
    );
    assert!(
        source.contains("import { __perry_cjs_record as __perry_cjs_rec_0 } from"),
        "{source}"
    );
    assert!(
        source.contains("export var __perry_cjs_record;"),
        "{source}"
    );
    // The `require` function's arm is the same edge, for `require` as a value.
    assert!(
        source.contains("case \"./x.cjs\": return __perry_require_static_0();"),
        "{source}"
    );
}

#[test]
fn a_shadowed_require_is_left_alone() {
    let source =
        wrapped("function f(require) { return require('./x.cjs'); }\nmodule.exports = f;\n");
    assert!(
        source.contains("function f(require) { return require('./x.cjs'); }"),
        "{source}"
    );
    let source = wrapped(
        "function g() { const require = h; return require('./x.cjs'); }\nrequire('./x.cjs');\n",
    );
    assert!(source.contains("return require('./x.cjs'); }"), "{source}");
    assert!(source.contains("\n__perry_require_static_0();"), "{source}");
    // Bound at module scope: no call is the wrapper's.
    let source = wrapped("var require = h;\nrequire('./x.cjs');\n");
    assert!(source.contains("\nrequire('./x.cjs');"), "{source}");
}

#[test]
fn a_computed_specifier_keeps_the_require_function() {
    let source = wrapped("const name = './x.cjs';\nmodule.exports = require(name);\n");
    assert!(
        source.contains("module.exports = require(name);"),
        "{source}"
    );
    assert!(
        source.contains("return __perry_cjs_require_computed(specifier, "),
        "{source}"
    );
}

#[test]
fn an_es_module_target_is_not_an_edge() {
    let source = wrapped("module.exports = require('./esm.mjs');\n");
    assert!(!source.contains("__perry_require_static_"), "{source}");
    assert!(
        source.contains("module.exports = require('./esm.mjs');"),
        "{source}"
    );
}

/// #15749: an unconditional `require()` of an ES module still evaluates it at
/// the call. Its import is the deferred `_lazyreq_N` binding, never an adopted
/// alias import that would make the target Eager.
#[test]
fn an_unconditional_require_of_an_es_module_is_deferred_to_the_call() {
    let source = wrapped(
        "console.log('before');\nconst ns = require('./esm.mjs');\nconsole.log(ns.value);\n",
    );
    assert!(source.contains("import * as _lazyreq_0 from "), "{source}");
    assert!(!source.contains("import ns from "), "{source}");
    assert!(
        source.contains("const ns = require('./esm.mjs');"),
        "{source}"
    );
    assert!(source.contains("__perry_cjs_require_deferred("), "{source}");
}

/// A polyfill has no CommonJS marker, so it is no static edge. An ordinary
/// import would run it before the first line of its requirer.
#[test]
fn an_unconditional_require_of_a_file_without_exports_is_deferred_to_the_call() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["set.cjs", "set.js", "set.ts"] {
        std::fs::write(dir.path().join(name), "globalThis.order = 'set';").unwrap();
        for call in ["require('./NAME');", "const x = require('./NAME');"] {
            let source = format!("console.log('before');\n{}\n", call.replace("NAME", name));
            let wrapped = wrap_commonjs(&source, &dir.path().join("entry.cjs"));
            assert!(
                wrapped.contains("import _lazyreq_0 from "),
                "{name}: {wrapped}"
            );
            assert!(!wrapped.contains("import x from "), "{name}: {wrapped}");
        }
    }
}

#[test]
fn an_unconditional_require_of_an_absolute_es_module_path_is_deferred() {
    let dir = tempfile::tempdir().unwrap();
    let esm = dir.path().join("esm.mjs");
    std::fs::write(&esm, "export const value = 1;").unwrap();
    let source = format!(
        "console.log('before');\nconst ns = require({:?});\nconsole.log(ns.value);\n",
        esm.to_str().unwrap()
    );
    let wrapped = wrap_commonjs(&source, &dir.path().join("entry.cjs"));
    assert!(
        wrapped.contains("import * as _lazyreq_0 from "),
        "{wrapped}"
    );
    assert!(!wrapped.contains("import ns from "), "{wrapped}");
}

/// `require()` of an ES module is its namespace wherever the call is: its
/// default export alone would lose the named ones.
#[test]
fn a_deferred_require_of_an_es_module_binds_its_namespace() {
    let dir = tempfile::tempdir().unwrap();
    let package = dir.path().join("node_modules/pkg");
    std::fs::create_dir_all(&package).unwrap();
    std::fs::write(
        package.join("package.json"),
        r#"{"name":"pkg","exports":{"require":"./r.mjs","import":"./i.mjs"}}"#,
    )
    .unwrap();
    let esm = "export const value = 1; export default function f() {}";
    for file in ["r.mjs", "i.mjs"] {
        std::fs::write(package.join(file), esm).unwrap();
    }
    std::fs::write(dir.path().join("esm.mjs"), esm).unwrap();
    std::fs::write(dir.path().join("data.json"), "{}").unwrap();
    let entry = dir.path().join("entry.cjs");
    let packages = std::collections::HashSet::from(["*".to_string()]);
    let import_of = |source: &str| {
        let wrapped = wrap_commonjs_for_target(source, &entry, None, false, Some(&packages));
        let line = wrapped.lines().find(|l| l.contains("_lazyreq_0 from "));
        line.unwrap_or_else(|| panic!("{wrapped}")).to_string()
    };
    for (call, target) in [
        ("require('./esm.mjs')", "esm.mjs"),
        ("require('pkg')", "r.mjs"),
    ] {
        for source in [
            format!("function f() {{ return {call}; }}\nf();\n"),
            format!("let m; try {{ m = {call}; }} catch {{}}\n"),
            format!("if (process.argv[2]) {{ {call}; }}\n"),
        ] {
            let import = import_of(&source);
            assert!(
                import.starts_with("import * as _lazyreq_0 from ") && import.contains(target),
                "{source}: {import}"
            );
        }
    }
    // No other file has a namespace of its own: JSON stays a default import.
    let import = import_of("function f() { return require('./data.json'); }\nf();\n");
    assert!(import.starts_with("import _lazyreq_0 from "), "{import}");
}

#[test]
fn an_adopted_alias_declaration_becomes_its_edge_statement() {
    // The alias binding is the hoisted import; the target still evaluates
    // where the declaration ran, after the statement before it.
    let source =
        wrapped("console.log('before');\nconst x = require('./x.cjs');\nconsole.log(x.value);\n");
    let before = source.find("console.log('before');").unwrap();
    let edge = source
        .find("\n__perry_require_static_0();")
        .expect("edge statement");
    assert!(before < edge, "{source}");
    assert!(
        !source.contains("const x = require('./x.cjs');"),
        "{source}"
    );
}

#[test]
fn registry_publication_is_only_for_a_program_that_is_not_closed() {
    let source = wrapped("module.exports = 1;\n");
    for call in [
        "__perry_register_path_module_partial(",
        "__perry_link_path_module_parent(",
        "__perry_register_path_module(",
    ] {
        let at = source
            .find(call)
            .unwrap_or_else(|| panic!("{call}: {source}"));
        let open = source[..at]
            .rfind("if (__perry_cjs_open()) {")
            .expect("open arm");
        assert!(
            !source[open..at].contains('}'),
            "{call} outside the open arm:\n{source}"
        );
    }
}

#[test]
fn an_open_edge_links_each_record_once() {
    // CJL2: in a program that is not closed the link flag says the edge
    // linked the record it found, one byte test per call after the first.
    // A module that cannot require by a computed path pushes without a scan;
    // its reload is the program's one loader (`loader()`), called with the
    // literal path (the new record's parent, the facts' path node), and it
    // links the new record through the scan.
    let source = wrapped("const x = require('./x.cjs');\nmodule.exports = x.value;\n");
    assert!(
        source.contains("if (__perry_cjs_lk_0 === false) { __perry_cjs_lk_0 = true; if (cached.parent === undefined) cached.parent = __perry_cjs_record; __perry_cjs_record.children.push(cached); }"),
        "{source}"
    );
    assert!(
        source.contains("if (fresh !== undefined) { __perry_cjs_lk_0 = true; __perry_cjs_link(__perry_cjs_record, fresh); }"),
        "{source}"
    );
    assert!(
        !source.contains("__perry_cjs_link(__perry_cjs_record, cached)"),
        "{source}"
    );
    assert!(
        source.contains("__perry_cjs_set_pending(__perry_cjs_record);\n            let required;\n            try { required = __perry_cjs_loader()("),
        "{source}"
    );
    // A module that can require by a computed path scans on its first link
    // of a cached record: the runtime loader may have linked it already.
    let source = wrapped(
        "const x = require('./x.cjs');\nconst r = require;\nmodule.exports = [x.value, r];\n",
    );
    assert!(
        source.contains("if (__perry_cjs_lk_0 === false) { __perry_cjs_lk_0 = true; __perry_cjs_link(__perry_cjs_record, cached); }"),
        "{source}"
    );
}

#[test]
fn two_specifiers_of_one_target_are_one_edge() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("y.js"), "module.exports = { value: 1 };").unwrap();
    let source = wrap_commonjs(
        "const a = require('./y');\nconst b = require('./y.js');\nmodule.exports = a === b;\n",
        &dir.path().join("entry.cjs"),
    );
    assert!(
        source.contains("function __perry_require_static_0()"),
        "{source}"
    );
    assert!(
        !source.contains("function __perry_require_static_1()"),
        "{source}"
    );
    assert!(source.contains("let __perry_cjs_lk_0 = false;"), "{source}");
    assert!(!source.contains("__perry_cjs_lk_1"), "{source}");
    assert!(
        source.contains("case \"./y.js\": return __perry_require_static_0();"),
        "{source}"
    );
}

#[test]
fn a_literal_builtin_require_in_the_body_reads_its_binding() {
    // CJL2: the `require` function's builtin arm hands the namespace out as
    // a value, which links the builtin's whole surface (1.06 MB for `fs`); a
    // closed program never calls that function, so the body reads the
    // binding and the arm exists only where the program is not closed.
    let source = wrapped(
        "const fs = require('fs');\nfunction read(p) { return require('fs').readFileSync(p); }\nmodule.exports = read;\n",
    );
    assert!(source.contains("return fs.readFileSync(p); }"), "{source}");
    assert!(
        source.contains("case 'fs': if (__perry_cjs_open()) { return fs; } throw"),
        "{source}"
    );
    // A call inside a scope that binds the local again keeps the function
    // and its unconditional arm.
    let source = wrapped(
        "const fs = require('fs');\nfunction g() { const fs = require('fs'); return fs; }\nmodule.exports = [fs, g];\n",
    );
    assert!(
        source.contains("{ const fs = require('fs'); return fs; }"),
        "{source}"
    );
    assert!(
        source.contains("        case 'fs': { return fs; }\n"),
        "{source}"
    );
    // A destructuring pattern keeps the call and the arm: the native value
    // path it would lower through is not relinkable as a class parent.
    let source = wrapped(
        "const { EventEmitter } = require('node:events');\nclass Bus extends EventEmitter {}\nmodule.exports = Bus;\n",
    );
    assert!(
        source.contains("const { EventEmitter } = require('node:events');"),
        "{source}"
    );
    assert!(
        source.contains("        case 'node:events': { return _req_0; }\n"),
        "{source}"
    );
}

/// The `require` function is one switch on the specifier, each case leaving and
/// the computed loader its default: a call with one literal specifier then runs
/// its own case alone (wpfacts rule M1, ECMA-262 14.12.4), not every arm and
/// the computed fallback (an `if` chain is live in every run).
#[test]
fn the_require_function_switches_on_the_specifier() {
    let source = wrapped(
        "const { EventEmitter } = require('node:events');\nconst x = require('./x.cjs');\nmodule.exports = [EventEmitter, x];\n",
    );
    let start = source
        .find("function require(specifier) {")
        .expect("require function");
    let end = start
        + source[start..]
            .find("const __perry_cjs_resolve")
            .expect("resolve after require");
    let body = &source[start..end];
    assert!(body.contains("switch (specifier) {"), "{body}");
    assert!(
        body.contains("case 'node:events': { return _req_0; }"),
        "{body}"
    );
    assert!(
        body.contains("case \"./x.cjs\": return __perry_require_static_"),
        "{body}"
    );
    assert!(body.contains("default:"), "{body}");
    // Only the empty-specifier check tests it outside the switch.
    assert_eq!(body.matches("if (specifier ===").count(), 1, "{body}");
    let after_default = &body[body.find("default:").unwrap()..];
    assert!(
        after_default.contains("__perry_cjs_require_computed(specifier"),
        "{body}"
    );
}
