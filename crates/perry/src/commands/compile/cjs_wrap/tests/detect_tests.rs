//! `is_commonjs` detection tests: plain CJS/ESM classification, masking of
//! strings/templates/regexes, and the #851 / #5498 hybrid-module cases.
//! Split out of `cjs_wrap/tests.rs` to stay under the 2,000-line cap (#10750).

use super::super::detect::is_commonjs_file;
use super::{PathBuf, is_commonjs, wrap_commonjs};

#[test]
fn detects_module_exports_assignment() {
    assert!(is_commonjs("module.exports = function() {};"));
}

#[test]
fn detects_exports_dot_pattern() {
    assert!(is_commonjs("exports.foo = 1;"));
}

#[test]
fn detects_require_without_import() {
    assert!(is_commonjs("var x = require('foo');"));
}

#[test]
fn does_not_detect_pure_esm() {
    assert!(!is_commonjs("import x from 'foo'; export const y = 1;"));
}

/// `import(...)` is an expression, so a statement that starts with one says
/// nothing about the module format; `import` declarations do.
#[test]
fn a_statement_that_starts_with_an_import_call_is_no_es_module_syntax() {
    for call in [
        "import('./a.mjs')",
        "import (\n'./a.mjs')",
        "import\t('./a.mjs')",
    ] {
        assert!(
            is_commonjs(&format!("exports.a = 1;\n{call}.then(f);")),
            "{call}"
        );
        assert!(
            !is_commonjs(&format!("{call};\nexport const a = 1;")),
            "{call}"
        );
    }
    for declaration in [
        "import './a.mjs';",
        "import{a}from'./a.mjs';",
        "import * as a from './a.mjs';",
    ] {
        assert!(
            !is_commonjs(&format!("{declaration}\nexports.a = 1;")),
            "{declaration}"
        );
    }
}

#[test]
fn require_only_file_with_import_word_in_comment_is_cjs() {
    // Next.js `setup-node-env.external.js`: pure side-effect requires,
    // but the header comment contains the word "import". The comment
    // must not flip classification to ESM.
    let src = r#"// This is a minimal import that initializes the node environment
"use strict";
if (process.env.NEXT_RUNTIME !== 'edge') {
    require('next/dist/server/node-environment');
}
"#;
    assert!(
        is_commonjs(src),
        "comment text must not defeat require( arm"
    );
}

#[test]
fn template_literal_esm_codegen_is_still_cjs() {
    // next/dist/build/utils.js writes an ESM server.js via a template
    // literal whose column-0 `import path from 'node:path'` line must
    // not flip this CJS file to the ESM pipeline.
    let src = "\"use strict\";\nObject.defineProperty(exports, \"__esModule\", { value: true });\nexports.write = function() {\n  return `performance.mark('next-start');\nimport path from 'node:path'\nimport module from 'node:module'\n`;\n};\n";
    assert!(
        is_commonjs(src),
        "template-literal import must not defeat CJS detection"
    );
}

#[test]
fn nested_template_interpolation_stays_masked() {
    // next/dist/build/utils.js shape: an outer template whose `${…}`
    // interpolation contains NESTED templates with column-0 `import`
    // lines. The whole construct must stay masked as string content.
    let src = "\"use strict\";\nexports.write = (m) => {\n  return `${m ? `x\nimport path from 'node:path'\n` : `const path = require('path')`}\nrest`;\n};\n";
    assert!(
        is_commonjs(src),
        "nested template import lines must not defeat CJS detection"
    );
}

#[test]
fn regex_with_quote_does_not_mask_trailing_module_exports() {
    // comment-json's bundle shape: regex literals containing quotes
    // followed by the real `module.exports=` tail. The stripper must
    // track regex literals or the tail is masked as string content.
    let src = "const e = s.split(/['\"]/);\nvar i = make();\nmodule.exports = i;\n";
    assert!(
        is_commonjs(src),
        "regex with quote must not hide module.exports"
    );
}

#[test]
fn require_in_string_only_is_not_cjs() {
    // `require(` appearing only inside a string literal is not evidence
    // of CommonJS.
    let src = "const msg = \"call require('x') yourself\";\nconsole.log(msg);\n";
    assert!(!is_commonjs(src));
}

#[test]
fn empty_file_is_cjs() {
    // Marker packages (react's `client-only`) ship a 0-byte index.js;
    // its default import must resolve to the wrap's empty exports
    // object, so empty/whitespace-only sources count as CommonJS.
    assert!(is_commonjs(""));
    assert!(is_commonjs("  \n\t\n"));
}

#[test]
fn issue_851_rollup_hybrid_esm_with_inner_cjs_is_esm() {
    // Rollup-bundled output (vitest's `dist/chunks/*.js` shape):
    // top-level ESM `import` + inlined CJS body in a nested IIFE.
    // Such files MUST be treated as ESM — wrapping them moves the
    // `import` inside the IIFE and SWC errors `ImportExportInScript`.
    let src = r#"import { foo } from 'bar';
function helper() {
  (function (module, exports$1) {
    module.exports = factory();
  })(this, function() { return {}; });
}
export const baz = helper();
"#;
    assert!(
        !is_commonjs(src),
        "rollup hybrid ESM/CJS file must be classified as ESM"
    );
}

#[test]
fn issue_851_top_level_export_wins_over_cjs_tokens() {
    // Even with `module.exports` and `exports.` patterns inside
    // function bodies, a top-level `export` makes this ESM.
    let src = r#"export { x } from './x';
function inner() {
  module.exports = 1;
  exports.foo = 2;
}
"#;
    assert!(!is_commonjs(src));
}

#[test]
fn issue_851_export_star_is_esm() {
    // `export *` is a valid top-level ESM form.
    let src = "export * from './re';\nfunction inner() { module.exports = 1; }\n";
    assert!(!is_commonjs(src));
}

#[test]
fn issue_851_does_not_match_exports_dot_as_export_keyword() {
    // Make sure `exports.foo = …` at the top level is NOT mistakenly
    // matched as `export` (the keyword check must reject identifier
    // continuation `s`).
    let src = "exports.foo = 1;\n";
    assert!(is_commonjs(src));
}

#[test]
fn issue_851_does_not_match_importmap_identifier() {
    // `importMap = …` is a plain identifier write, not an import
    // statement; it must not flip ESM detection.
    let src = "var importMap = {};\nmodule.exports = importMap;\n";
    assert!(is_commonjs(src));
}

#[test]
fn issue_851_indented_import_is_ignored() {
    // An `import` keyword inside a function body (indented) must
    // not classify the file as ESM.
    let src = r#"function inner() {
    import('./x'); // dynamic import inside a function — not top-level
}
module.exports = inner;
"#;
    assert!(is_commonjs(src));
}

#[test]
fn a_top_level_import_call_leaves_the_format_to_the_declaration() {
    let src = "import('./x');\nfunction f(module) { module.exports = 1; }\n";
    assert!(is_commonjs_file(src, std::path::Path::new("a.cjs")));
    assert!(!is_commonjs_file(src, std::path::Path::new("a.mjs")));
    // Undeclared: Node takes a top-level `await` for ES module syntax.
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("package.json"), "{}").unwrap();
    let undeclared = dir.path().join("a.js");
    assert!(is_commonjs_file(src, &undeclared));
    let awaits = format!("{src}await 1;\n");
    assert!(!is_commonjs_file(&awaits, &undeclared));
    let nested = format!("{src}async function g() {{ await 1; }}\n");
    assert!(is_commonjs_file(&nested, &undeclared));
}

#[test]
fn issue_5498_minified_mid_line_import_is_esm() {
    // esbuild ESM bundles (the OpenAI Codex CLI) are minified: every
    // top-level statement is joined onto one giant line, so the real
    // `import{createRequire …}from"module"` lands mid-line, after a `;`
    // that terminates the prior statement — never at a line start. A
    // line-based scan misses it and the file was misclassified as CJS.
    let src = "var a=Object.create;var Ke=(e=>typeof require<\"u\")(function(){});\
                   import{createRequire as NDe}from\"module\";var b=1;";
    assert!(
        !is_commonjs(src),
        "minified bundle with a mid-line top-level import must be ESM"
    );
}

#[test]
fn issue_5498_esbuild_cjs_shims_do_not_force_cjs() {
    // The Codex bundle inlines CJS deps, so esbuild emits its
    // `__commonJS`/`createRequire`/`require(` helper machinery alongside a
    // genuine top-level `import`. The top-level import must win — the
    // helper tokens are just identifiers in nested bodies.
    let src = "#!/usr/bin/env node\n\
                   import{createRequire as NDe}from\"module\";\
                   var __require=NDe(import.meta.url);\
                   var __commonJS=(cb,mod)=>function(){return mod||(0,cb[__getOwnPropNames(cb)[0]])((mod={exports:{}}).exports,mod),mod.exports};\
                   var x=__commonJS({\"a.js\"(exports,module){module.exports=require(\"fs\")}});";
    assert!(
        !is_commonjs(src),
        "esbuild ESM bundle with CJS helper shims must be classified as ESM"
    );
}

#[test]
fn issue_5498_shebang_cjs_wraps_and_parses() {
    // A genuine CommonJS file carrying a leading shebang (CLI entry point)
    // must still wrap cleanly: the `#!` is neutralized to a `//` line
    // comment in place so it does not land mid-template as an illegal
    // token. Without the fix SWC errors `ExpectedIdent` on the buried `#`.
    let src = "#!/usr/bin/env node\nmodule.exports = function greet(n) { return n; };\n";
    assert!(is_commonjs(src));
    let wrapped = wrap_commonjs(src, &PathBuf::from("/tmp/cli/index.js"));
    assert!(
        !wrapped.contains("#!"),
        "shebang must be neutralized, got:\n{}",
        wrapped
    );
    assert!(
        perry_parser::parse_typescript(&wrapped, "cli/index.js").is_ok(),
        "wrapped shebang module must parse, got:\n{}",
        wrapped
    );
}

/// A package directory whose manifest has the given `"type"`.
fn package(kind: Option<&str>) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let manifest = match kind {
        Some(kind) => format!(r#"{{"name":"p","type":"{kind}"}}"#),
        None => r#"{"name":"p"}"#.to_string(),
    };
    std::fs::write(dir.path().join("package.json"), manifest).unwrap();
    dir
}

#[test]
fn a_value_read_of_exports_or_module_is_commonjs_unless_declared_esm() {
    let plain = package(None);
    let commonjs = package(Some("commonjs"));
    let esm = package(Some("module"));
    for source in [
        // @protobufjs/base64: an alias of the binding, no `exports.` token.
        "\"use strict\";\nvar base64 = exports;\nbase64.length = function (s) { return s.length; };\n",
        "var m = module; m.id;",
        "(function (f) { if (typeof exports === \"object\") f(exports); else f(this.X = {}); })(function (e) { e.n = 1; });",
        // An `await` inside a function is not module syntax.
        "var e = exports; e.f = async function () { await 1; }; e.g = async () => { for await (const x of []) x; };",
    ] {
        assert!(
            is_commonjs_file(source, &plain.path().join("a.js")),
            "{source}"
        );
        assert!(
            is_commonjs_file(source, &commonjs.path().join("a.js")),
            "{source}"
        );
        assert!(
            is_commonjs_file(source, &esm.path().join("a.cjs")),
            "{source}"
        );
        assert!(
            !is_commonjs_file(source, &esm.path().join("a.js")),
            "{source}"
        );
        assert!(
            !is_commonjs_file(source, &plain.path().join("a.mjs")),
            "{source}"
        );
    }
}

/// `return` outside a function has a meaning only in a CommonJS body.
#[test]
fn a_return_outside_a_function_selects_commonjs() {
    let plain = package(None);
    let esm = package(Some("module"));
    for source in [
        "console.log(1);\nreturn;\nconsole.log(2);",
        "if (process.argv.length) { return; }\nconsole.log(1);",
    ] {
        assert!(
            is_commonjs_file(source, &plain.path().join("a.js")),
            "{source}"
        );
        assert!(
            is_commonjs_file(source, &esm.path().join("a.cjs")),
            "{source}"
        );
        assert!(
            !is_commonjs_file(source, &esm.path().join("a.js")),
            "{source}"
        );
    }
    for source in [
        "function f() { return 1; }\nconsole.log(f());",
        "const s = \"return\"; console.log(s);",
    ] {
        assert!(
            !is_commonjs_file(source, &plain.path().join("a.js")),
            "{source}"
        );
    }
}

#[test]
fn module_syntax_and_other_names_do_not_select_commonjs() {
    let plain = package(None);
    for source in [
        "var o = { exports: 1, module() { return 2; } }; o?.exports;",
        "declare module \"x\" { const y: number; }\nconsole.log(1);",
        "module Foo { const y = 1; }",
        "const s = \"exports\"; // module\nconsole.log(s);",
        "const module = {}; const k = 'x'; module[k] = 1;",
        "export const e = typeof exports;",
        "const u = import.meta.url; typeof module;",
        "if (typeof module) { await 1; }",
        "for await (const x of []) { typeof exports; }",
    ] {
        assert!(
            !is_commonjs_file(source, &plain.path().join("a.ts")),
            "{source}"
        );
    }
}

#[test]
fn a_top_level_return_is_commonjs_unless_declared_esm() {
    let plain = package(None);
    let esm = package(Some("module"));
    for source in [
        "var q = 1; if (q) return;",
        "for (const x of [1]) { try { return x; } finally {} }",
        "var q = 1; if (q) /'/.test('y'); return;",
    ] {
        assert!(
            is_commonjs_file(source, &plain.path().join("a.js")),
            "{source}"
        );
        assert!(
            is_commonjs_file(source, &esm.path().join("a.cjs")),
            "{source}"
        );
        assert!(
            !is_commonjs_file(source, &esm.path().join("a.js")),
            "{source}"
        );
        assert!(
            !is_commonjs_file(source, &plain.path().join("a.mjs")),
            "{source}"
        );
    }
    for source in [
        "function f() { return 1; } class C { m() { return 2; } }",
        "const f = () => { return 1; }; // return",
        "export const a = 1; if (a) return;",
        "return (",
    ] {
        assert!(
            !is_commonjs_file(source, &plain.path().join("a.js")),
            "{source}"
        );
    }
}

/// A file that is CommonJS only because of its top-level `this`.
#[test]
fn a_top_level_this_is_commonjs_in_a_declared_or_installed_file() {
    let dir = tempfile::tempdir().unwrap();
    let installed = dir.path().join("node_modules/old/index.js");
    let source = "(function () { this.lib = 1; }).call(this);";
    assert!(is_commonjs_file(source, &dir.path().join("a.cjs")));
    assert!(is_commonjs_file(source, &installed));
    assert!(!is_commonjs_file(source, &dir.path().join("a.js")));
    assert!(!is_commonjs_file(source, &dir.path().join("a.mjs")));
    assert!(!is_commonjs_file(
        "(function () { this.lib = 1; })();",
        &installed
    ));
    // The text searches lose the `export` behind this regular expression.
    let helpers = "var __assign = (this && this.__assign) || Object.assign;\n\
                   export function quoted(s) { return s; }\n";
    let hidden = helpers.replace("export", "if (__assign) /'/.test('x');\nexport");
    for esm in [helpers, &hidden] {
        assert!(!is_commonjs_file(esm, &installed), "{esm}");
    }
    assert!(!is_commonjs_file("/'/.test(this); await 1;", &installed));
    assert!(!is_commonjs_file(
        "/'/.test(this); import.meta.url;",
        &installed
    ));
    assert!(!is_commonjs_file(
        "export const a = 1; (() => this)();",
        &installed
    ));
}
