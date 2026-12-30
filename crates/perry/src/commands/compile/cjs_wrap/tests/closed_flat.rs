//! R-CJS-FLAT: in a CommonJS-closed program an eligible module is emitted
//! flat (no factory); an ineligible one keeps the factory text unchanged.
use super::super::detect::is_commonjs_file;
use super::super::wrap::wrap_commonjs_with_addon_paths;
use std::path::{Path, PathBuf};

fn wrap(source: &str, path: &Path, closed_program: bool) -> String {
    wrap_commonjs_with_addon_paths(
        source,
        path,
        crate::commands::compile::cjs_wrap::WrapOptions {
            closed_program,
            ..Default::default()
        },
        &mut Vec::new(),
        None,
    )
    .0
}

fn lowers(wrapped: &str, path: &Path) {
    let ast = perry_parser::parse_typescript(wrapped, "m.cjs").unwrap();
    perry_hir::lower_module(&ast, "m", &path.to_string_lossy()).unwrap();
}

const DELTABLUE_SHAPED: &str = r#"'use strict';
const som = require('./som');
const K = 3;
class Sym { constructor(v) { this.v = v; } }
const REQUIRED = new Sym(0);
let made = 0;
function make() { made += 1; return made; }
class Strength { constructor(s) { this.s = s; } weaker() { return this.s.v > REQUIRED.v + K; } }
class Plan extends som.Vector { size() { return K; } }
class Lit { k() { return K; } }
exports.Lit = Lit;
exports.newInstance = () => new Strength(REQUIRED);
exports.count = () => make();
"#;

#[test]
fn a_closed_eligible_module_is_emitted_without_a_factory() {
    let path = PathBuf::from("/tmp/c3/deltablue.cjs");
    let wrapped = wrap(DELTABLUE_SHAPED, &path, true);
    assert!(!wrapped.contains("__perry_cjs_factory"), "{wrapped}");
    assert!(!wrapped.contains("const _cjs = (function()"), "{wrapped}");
    assert!(
        wrapped.contains("const _cjs = __cjs_module.exports;"),
        "{wrapped}"
    );
    assert!(wrapped.contains("export default _cjs;"), "{wrapped}");
    // The body's bindings are module bindings: every snapshot is aliased.
    assert!(
        wrapped.contains("const __cjsexp_newInstance = _cjs.newInstance;"),
        "{wrapped}"
    );
    assert!(!wrapped.contains("export const newInstance ="), "{wrapped}");
    // `Lit` hoists in the factory form through the module-scope copy of `K`
    // (R-LITCONST); flat, there is no copy (the original is in scope), and
    // the class keeps its direct export from its module-scope declaration.
    assert!(!wrapped.contains("const K = 3;\nclass Lit"), "{wrapped}");
    assert!(wrapped.contains("export { Lit };"), "{wrapped}");
    assert!(!wrapped.contains("__cjsexp_Lit"), "{wrapped}");
    let factory = wrap(DELTABLUE_SHAPED, &path, false);
    assert!(factory.contains("export { Lit };"), "{factory}");
    lowers(&wrapped, &path);
}

#[test]
fn an_open_program_keeps_the_factory_text() {
    let path = PathBuf::from("/tmp/c3/deltablue.cjs");
    let open = wrap(DELTABLUE_SHAPED, &path, false);
    assert!(open.contains("function __perry_cjs_factory()"), "{open}");
    assert_eq!(
        open,
        super::super::wrap::wrap_commonjs(DELTABLUE_SHAPED, &path)
    );
}

#[test]
fn an_ineligible_module_keeps_the_factory_text() {
    let path = PathBuf::from("/tmp/c3/inel.cjs");
    for (rule, source) in [
        (
            "E1 top-level return",
            "const a = 1;\nif (a) return;\nexports.a = a;\n",
        ),
        (
            "E1 braced top-level return",
            "if (process.env.SKIP) { return; }\nmodule.exports = 1;\n",
        ),
        (
            "E1 return in a top-level loop",
            "for (const k of []) { try { return; } finally {} }\nexports.a = 1;\n",
        ),
        ("E2 this", "const self = this;\nexports.a = self;\n"),
        ("E2 arguments", "exports.n = arguments.length;\n"),
        ("E2 arrow this", "const f = () => this;\nexports.f = f;\n"),
        (
            "E2 extends this",
            "class A extends (this.B || Object) {}\nexports.A = A;\n",
        ),
        (
            "E2 computed key",
            "class A { [this.k]() { return 1; } }\nexports.A = A;\n",
        ),
        ("E3 _cjs", "const _cjs = 1;\nexports.a = _cjs;\n"),
        (
            "E3 snapshot alias",
            "var __cjsexp_a = 1;\nexports.a = __cjsexp_a;\n",
        ),
        (
            "E3 wrapper name",
            "function __perry_cjs_open() { return 1; }\nexports.a = __perry_cjs_open;\n",
        ),
    ] {
        let closed = wrap(source, &path, true);
        let open = wrap(source, &path, false);
        assert_eq!(
            closed, open,
            "{rule}: the closed wrap must be the factory text"
        );
        assert!(
            closed.contains("function __perry_cjs_factory()"),
            "{rule}:\n{closed}"
        );
    }
}

#[test]
fn receivers_inside_functions_and_classes_are_eligible() {
    let path = PathBuf::from("/tmp/c3/fns.cjs");
    let source = "function f() { return this && arguments.length && new.target; }\nclass A { m() { return this; } static s = this; }\nexports.o = { g() { return this; } };\nexports.f = f;\nexports.A = A;\n";
    let wrapped = wrap(source, &path, true);
    assert!(!wrapped.contains("__perry_cjs_factory"), "{wrapped}");
    lowers(&wrapped, &path);
}

#[test]
fn a_flat_module_keeps_rule_cjs_end() {
    let path = PathBuf::from("/tmp/c3/end.cjs");
    let source = "'use strict'\nconst a = 1\nmodule.exports = { a, b: 'x' }\n";
    let wrapped = wrap(source, &path, true);
    assert!(!wrapped.contains("__perry_cjs_factory"), "{wrapped}");
    let end = wrapped.find("const __perry_cjs_end = (").expect(&wrapped);
    let record = wrapped
        .find("__perry_cjs_record = __cjs_module;")
        .expect(&wrapped);
    assert!(
        end < record,
        "the prelude runs before the record's birth:\n{wrapped}"
    );
    lowers(&wrapped, &path);
}

#[test]
fn receivers_of_class_fields_and_static_blocks_are_eligible() {
    let path = PathBuf::from("/tmp/c3/fields.cjs");
    let source =
        "class A { f = this; static { this.made = 1; } static s = () => this; }\nexports.A = A;\n";
    let wrapped = wrap(source, &path, true);
    assert!(!wrapped.contains("__perry_cjs_factory"), "{wrapped}");
    lowers(&wrapped, &path);
}

#[test]
fn arguments_in_a_top_level_arrow_keeps_the_factory() {
    let path = PathBuf::from("/tmp/c3/arrow.cjs");
    let source = "const n = () => arguments.length;\nexports.n = n;\n";
    assert_eq!(wrap(source, &path, true), wrap(source, &path, false));
}

/// Body declarations that meet the preamble's own module-scope names
/// (`module`, `exports`, `require`, `__filename`, ...) or globals. The
/// preamble shares the body's scope in both forms, so such a body means the
/// same flat; the ones that rebind `module` or `require`, or read the
/// record, are census
/// capability uses, so their program is never closed and they never reach
/// the flat form.
#[test]
fn bodies_rebinding_wrapper_names() {
    let path = PathBuf::from("/tmp/c3/names.cjs");
    let uses = |source: &str| {
        let ast = perry_parser::parse_typescript(source, "m.cjs").unwrap();
        super::super::run_once_syntax::module_capability_uses(&ast)
    };
    for source in [
        "var module = { exports: {} };\nexports.a = 1;\n",
        "function require(n) { return n; }\nexports.a = 1;\n",
        "exports.main = require.main === module;\n",
    ] {
        assert!(uses(source) > 0, "an open program:\n{source}");
    }
    for source in [
        "var exports = {};\nexports.a = 1;\n",
        "var exports = module.exports = {};\nexports.a = 1;\n",
        "var __filename = 'x', __dirname = 'y';\nexports.a = __filename + __dirname;\n",
        "function Promise(v) { this.v = v; }\nexports.p = new Promise(1);\n",
        "{ function inBlock() { return 1; } }\nif (1) { function inIf() { return 2; } }\nexports.a = typeof inBlock + typeof inIf;\n",
        "function helper(x) { return x * 2; }\nclass A { m() { return helper(1); } }\nexports.A = A;\n",
        "var top = 5;\nexports.top = top;\n",
    ] {
        assert_eq!(uses(source), 0, "a closed program:\n{source}");
        let wrapped = wrap(source, &path, true);
        assert!(
            !wrapped.contains("__perry_cjs_factory"),
            "{source}\n{wrapped}"
        );
        lowers(&wrapped, &path);
    }
}

/// CLASSEXT1: a subclass of a reassigned class stays in the body after the
/// write in both forms, and neither class is exported as a binding.
#[test]
fn a_rebound_extends_parent_is_snapshotted_flat() {
    let path = PathBuf::from("/tmp/c3/rebound.cjs");
    let source = "class P {}\nP = class Replacement {};\nclass K extends P {}\nexports.K = K;\nexports.P = P;\n";
    let wrapped = wrap(source, &path, true);
    assert!(!wrapped.contains("__perry_cjs_factory"), "{wrapped}");
    assert!(
        wrapped.contains("P = class Replacement {};\nclass K extends P {}"),
        "{wrapped}"
    );
    assert!(
        !wrapped.contains("export { P }") && !wrapped.contains("export { K }"),
        "{wrapped}"
    );
    assert!(wrapped.contains("const __cjsexp_P = _cjs.P;"), "{wrapped}");
    lowers(&wrapped, &path);
}

/// The import takes a name the source does not hold, so the body's own `_req_0`
/// neither hides it nor stops the flat form.
#[test]
fn an_import_takes_a_name_the_body_does_not_use() {
    let source = "const { sep } = require('node:path');\nvar _req_0 = 2, _lazyreq_4;\nexports.a = _req_0 + sep;\n";
    let path = PathBuf::from("/tmp/c3/names.cjs");
    let closed = wrap(source, &path, true);
    assert!(
        closed.contains("import _req_1 from 'node:path';"),
        "{closed}"
    );
    assert!(!closed.contains("__perry_cjs_factory"), "{closed}");
    for (names, import) in [
        ("var _req_0, _req_\\u0031 = 2;", "_req_2"),
        ("// _req_4294967295\nvar _req_4294967296 = 2;", "_req_0"),
        ("var _req_1 = 2, _lazyreq_0;", "_req_2"),
    ] {
        let source =
            format!("const {{ sep }} = require('node:path');\n{names}\nexports.a = sep;\n");
        let closed = wrap(&source, &path, true);
        let import = format!("import {import} from 'node:path';");
        assert!(closed.contains(&import), "{names}: {closed}");
    }
}

/// A `var` keeps the parameter of Node's module wrapper, so a body that can
/// read `var __dirname` before it writes it runs in a function that has it.
#[test]
fn a_redeclared_path_binding_keeps_the_wrapper_parameter() {
    let path = PathBuf::from("/tmp/c3/paths.cjs");
    let open = "((module, exports, require, __dirname, __filename) => {";
    for body in [
        "var __dirname = typeof __dirname !== 'undefined' ? __dirname : 'x';",
        "use(__filename); var __filename = 1;",
        "if (use) { var __dirname; }",
        "for (var __filename of []) ;",
        "var { a: __dirname = 1 } = {};",
        "f(); var __dirname = 1; function f() { return __dirname; }",
        "var __filename;",
    ] {
        assert!(is_commonjs_file(body, &path), "{body}");
        for closed in [true, false] {
            let wrapped = wrap(body, &path, closed);
            assert!(wrapped.contains(open), "{body}\n{wrapped}");
        }
    }
    for body in [
        "var __dirname = 'x'; use(__dirname);",
        "use(__dirname);",
        "function f() { var __dirname; }",
        "{ let __dirname = 1; }",
        "var a = { __dirname: 1 }, b = a.__dirname;",
    ] {
        assert!(!is_commonjs_file(body, &path), "{body}");
        assert!(!wrap(body, &path, true).contains(open), "{body}");
    }
}

/// A class moved out of the module's body names one that stays in it by its
/// name. Every form of the wrapper has to keep that class visible.
#[test]
fn a_moved_class_finds_the_ones_that_stay_in_every_form() {
    const FACTORY: &str = "function __perry_cjs_factory()";
    const ARROW: &str = "((module, exports, require) => {";
    const PATHS: &str = "((module, exports, require, __dirname, __filename) => {";
    // The end of a comment before `class` keeps the class where it is.
    let classes = "class Cache { constructor() { this.head = new Node(1); } }\n\
                   /** A node.\n */ class Node { constructor(v) { this.v = v; } }\n";
    let path = PathBuf::from("/tmp/c3/cache.cjs");
    for (rest, closed, forms) in [
        ("exports.Cache = Cache;", true, [false, false, false]),
        ("exports.Cache = Cache;", false, [true, false, false]),
        (
            "exports.Cache = Cache;\nif (stop) return;",
            false,
            [true, true, false],
        ),
        (
            "exports.Cache = Cache;\nif (stop) return;",
            true,
            [true, true, false],
        ),
        (
            "exports.Cache = Cache;\nvar __filename;",
            true,
            [true, false, true],
        ),
        ("module.exports = Cache;", false, [true, false, false]),
        (
            "let n = 0;\nclass Main { m() { return n; } }\nmodule.exports = Main;",
            false,
            [false; 3],
        ),
    ] {
        let wrapped = wrap(&format!("{classes}{rest}\n"), &path, closed);
        let found = [FACTORY, ARROW, PATHS].map(|form| wrapped.contains(form));
        assert_eq!(found, forms, "{wrapped}");
        let ast = perry_parser::parse_typescript(&wrapped, "m.cjs").unwrap();
        let hir = perry_hir::lower_module(&ast, "m", &path.to_string_lossy()).unwrap();
        let cache = hir.classes.iter().find(|class| class.name == "Cache");
        let cache = format!("{:?}", cache.expect("the class is lowered"));
        assert!(
            cache.contains(r#"class_name: "Node""#),
            "{wrapped}\n{cache}"
        );
        assert!(!cache.contains("unresolved"), "{wrapped}\n{cache}");
    }
}

/// Node calls the module function on `module.exports`: a file that reads that
/// `this` gets a binding of it, in both forms. No other file does.
#[test]
fn a_top_level_this_is_the_module_exports() {
    let path = PathBuf::from("/tmp/c3/this.cjs");
    let binds = |wrapped: &str| wrapped.contains("const __perry_cjs_this = __cjs_module.exports;");
    for source in [
        "this.a = 1;\nexports.b = 2;\n",
        "'use strict';\nconst set = () => { this.a = 1; };\nset();\nexports.b = 2;\n",
        "(function (root, factory) { factory(root); })(this, function (e) { e.a = 1; });\nexports.b = 2;\n",
        "(function () { this.a = 1; }).call(this);\nexports.b = 2;\n",
        "const top = this;\nclass C { m() { return top; } }\nmodule.exports = C;\n",
        "this.a = 1;\nif (this.a) return;\nexports.b = 2;\n",
        "this.k = 'm';\nclass C { [this.k]() { return 1; } }\nexports.C = C;\n",
        "exports.o = { get [this]() { return 1; } };\n",
        "var __rest = (this && this.__other) || 1;\nexports.b = 2;\n",
        "var __rest = (this && this.__rest) || this;\nexports.b = 2;\n",
        "var __proto__ = (this && this.__proto__) || 1;\nexports.b = 2;\n",
        "var toString = (this && this.toString) || 1;\nexports.b = 2;\n",
        "exports.__rest = 1;\nvar __rest = (this && this.__rest) || 2;\n",
    ] {
        for closed in [false, true] {
            let wrapped = wrap(source, &path, closed);
            assert!(binds(&wrapped), "{source}\n{wrapped}");
            // Nothing that reads the binding stands before it.
            let at = wrapped.find("const __perry_cjs_this").unwrap();
            assert!(!wrapped[..at].contains("class C"), "{source}\n{wrapped}");
            lowers(&wrapped, &path);
        }
    }
    for source in [
        "exports.f = function () { return this; };\n",
        "class C { x = this; m() { return () => this; } }\nexports.C = C;\n",
        "exports.o = { get a() { return this; }, m() { return this; } };\n",
        "// this\nexports.s = 'this';\n",
        // TypeScript's helpers ask `module.exports` for a helper it cannot
        // have yet.
        "'use strict';\nvar __rest = (this && this.__rest) || function (s, e) { return this; };\nexports.r = __rest;\n",
        "var rest = (this && this.rest) || function (s, e) { return this; };\nexports.r = rest;\n",
    ] {
        for closed in [false, true] {
            assert!(!binds(&wrap(source, &path, closed)), "{source}");
        }
    }
}
