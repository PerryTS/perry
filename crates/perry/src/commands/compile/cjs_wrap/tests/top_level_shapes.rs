//! `TopLevel`: a class keeps its place in the factory whatever way the source
//! writes the binding it reads.

use std::path::Path;

use super::super::TopLevel;
use super::super::hoist_classes::{
    extract_top_level_class_decls, rewrite_module_exports_class_expression,
};
use super::super::wrap::wrap_commonjs;

const READER: &str = "class K { static make() { return table } }\nmodule.exports = K;\n";

fn hoists(declaration: &str) -> bool {
    let source = format!("{declaration}\n{READER}");
    TopLevel::of(&source, Path::new("m.cjs")).expect("the source parses");
    let (_, names, _) = extract_top_level_class_decls(&source);
    names.iter().any(|name| name == "K")
}

#[test]
fn a_class_that_reads_a_binding_of_the_factory_stays_in_it() {
    for declaration in [
        "f(); const table = { v: 1 };",
        "f(); let table = f();",
        "f(); var table = f();",
        "var a = 1, table = f();",
        "var a = 1,\n  b = [a, 2],\n  table = f();",
        "if (a) { f() } const table = f();",
        "/* a */ const table = f();",
        "/*\n */ const /* b */ table = f();",
        "const\n  table = f();",
        "const { table } = f();",
        "const { a: { b: table = 1 } } = f();",
        "const { a, ...table } = f();",
        "const { ['a' + b]: [, table] } = f();",
        "const [a, [table]] = f();",
        "const [...table] = f();",
        "var r = /[}'\"`]/; const table = f();",
        "var r = a /g; const table = f() /g;",
        "var t = `${`}`}`; const table = f();",
        "f()\nconst table = f()",
        "f();\r\nvar a; const table = f();\r",
        "if (a) { var table = 1 }",
        "for (var table = 0; table < 2; table++) ;",
        "for (var table of f()) ;",
        "for (var { table } of f()) ;",
        "while (a) var table = 1;",
        "try { f() } catch (e) { var table = e }",
        "switch (a) { case 1: var table = 1 }",
        "lab: { var table = 1; break lab }",
        "{ function table() {} }",
        "f(); function table() { return a } var a;",
        "function\ntable() { return a } var a;",
        "f(); async function* table() { return a } var a;",
        "function table() { return 1 }\nfunction table() { return 2 }",
        "f(); class table { static x() { return a } } var a;",
        "class  table { m() { return a } } var a;",
        "class table\n{ m() { return a } }\nvar a;",
    ] {
        assert!(!hoists(declaration), "{declaration}");
    }
}

#[test]
fn a_name_that_only_looks_like_a_declaration_binds_nothing() {
    for declaration in [
        "",
        "// const table = 1;",
        "/*\nconst table = 1;\n*/",
        "f(`\nconst table = 1;\n`);",
        "f('var table');",
        "f(/var table/);",
        "f(function () {\nvar table = 1;\n});",
        "f(() => {\nconst table = 1;\n});",
        "{ let table = 1; }",
        "f({ table: 1, m() { var table } });",
        "const { table: other } = f();",
        "f(); class table {}",
    ] {
        assert!(hoists(declaration), "{declaration}");
    }
}

#[test]
fn a_spread_reads_its_operand() {
    let source = "const items = f();\nclass K { m() { return [...items] } }\n";
    assert!(extract_top_level_class_decls(source).1.is_empty());
    let source = "const items = f();\nclass K { m() { return this.items } }\n";
    assert_eq!(extract_top_level_class_decls(source).1, ["K"]);
}

/// A name the class binds itself is not the factory's.
#[test]
fn a_reference_is_read_with_its_scope() {
    for (member, stays) in [
        ("m(i) { return i }", false),
        ("m() { for (let i = 0; i < 2; i++) ; }", false),
        ("m() { try { f() } catch (i) { return i } }", false),
        ("m() { { var i = 1 } return i }", false),
        ("m() { return { i: 1 }.i }", false),
        ("m() { return function i() { return i } }", false),
        ("m({ i }) { return () => i }", false),
        ("i() { return this.i } get [`i`]() {}", false),
        ("m() { i: for (;;) break i }", false),
        ("m() { return 'i' + /i/.source /* i */ }", false),
        ("m() { return i }", true),
        ("m() { return { i } }", true),
        ("m({ i: { a } }) { return () => a + i }", true),
        ("m(a = i) { var i }", true),
        ("m() { { let i } return i }", true),
        ("m() { { function i() {} } return i }", true),
        ("[i]() {}", true),
        ("m() { return `${i}` }", true),
        ("m() { [i] = [1] }", true),
        ("static { i++ }", true),
    ] {
        let source = format!("for (var i = 0; i < 2; i++) ;\nclass K {{ {member} }}\n");
        let hoisted = extract_top_level_class_decls(&source).1;
        assert_eq!(hoisted.is_empty(), stays, "{member}");
    }
}

#[test]
fn a_helper_that_is_used_as_a_value_or_assigned_stays() {
    for (use_, stays) in [
        ("h()", false),
        ("new h()", false),
        ("function o(h) { h.x = h }", false),
        ("h.cache = {}", true),
        ("f(h)", true),
        ("h = f", true),
        ("(h) = f", true),
        ("[h] = f()", true),
        ("for (h of []) ;", true),
    ] {
        let source =
            format!("{use_};\nfunction h() {{ return 1 }}\nclass K {{ m() {{ return h() }} }}\n");
        assert_eq!(
            extract_top_level_class_decls(&source).1.is_empty(),
            stays,
            "{use_}"
        );
    }
}

#[test]
fn a_helper_hoists_with_the_helpers_and_classes_it_reads() {
    let class = "class K { m() { return h() } }";
    for (helpers, copied) in [
        ("function h() { return g() }\nfunction g() { return 1 }", 2),
        ("f(); function h() { return new Q() }\nclass Q {}", 1),
        (
            "function h(n) { return n ? h(n - 1) : g() }\nfunction g() { return h() }",
            2,
        ),
        (
            "function h() { return g() }\nfunction g() { return a }\nvar a;",
            0,
        ),
        (
            "function h() { return g() }\nfunction g() { return 1 }\nf(g);",
            0,
        ),
    ] {
        let (block, names, _) = extract_top_level_class_decls(&format!("{helpers}\n{class}\n"));
        assert_eq!(
            names.iter().any(|name| name == "K"),
            copied > 0,
            "{helpers}"
        );
        assert_eq!(block.matches("function").count(), copied, "{block}");
    }
}

#[test]
fn a_class_hoists_with_a_require_alias_that_is_an_import() {
    let hoists = |source: &str| {
        let wrapped = wrap_commonjs(source, Path::new("/tmp/alias/m.js"));
        wrapped.find("class K").unwrap() < wrapped.find("const _cjs = (function()").unwrap()
    };
    let class = "class K { m() { return util } }\nexports.K = K;\n";
    for (alias, hoisted) in [
        ("const util = require('util');", true),
        ("{\nvar util = require('util');\n}", true),
        ("if (globalThis.x) {\nvar util = require('util');\n}", false),
        ("let util = require('util');\nutil = 1;", false),
        ("const util = require('util').types;", false),
        (
            "const util = 5 + Number(2);\nfunction f() {\nconst util = require('util');\n}\nrequire('util');",
            false,
        ),
    ] {
        assert_eq!(hoists(&format!("{alias}\n{class}")), hoisted, "{alias}");
    }
    // Only the import binding itself is live: a second alias of a module that
    // runs at its first `require` is a local of the factory.
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("dep.cjs"), "exports.v = 1;\n").unwrap();
    let source = "const a = require('./dep.cjs');\nconst b = require('./dep.cjs');\nclass A { m() { return a } }\nclass B { m() { return b } }\nexports.A = A;\nexports.B = B;\n";
    let wrapped = wrap_commonjs(source, &dir.path().join("m.cjs"));
    let factory = wrapped.find("const _cjs = (function()").unwrap();
    assert!(wrapped.find("class A").unwrap() < factory, "{wrapped}");
    assert!(wrapped.find("class B").unwrap() > factory, "{wrapped}");
    assert!(wrapped.find("const b = ").unwrap() > factory, "{wrapped}");
    assert!(!hoists(
        "const util = require('util');\nclass K extends util.X {}\nexports.K = K;\n"
    ));
}

#[test]
fn the_statements_around_a_hoisted_class_stay_apart() {
    let (_, names, rest) = extract_top_level_class_decls("f\nclass K {}\n(g)()\n");
    assert_eq!(
        (names.as_slice(), rest.as_str()),
        (&["K".to_string()][..], "f\n;         \n(g)()\n")
    );
}

#[test]
fn only_a_class_of_the_top_level_hoists() {
    for source in [
        "const t = `\nclass K { m() {} }\n`;\n",
        "function mk(n) {\nclass K { m() { return n } }\nreturn K;\n}\n",
        "{\nclass K {}\n}\n",
        "/*\nclass K {}\n*/\n",
    ] {
        let (block, names, rest) = extract_top_level_class_decls(source);
        assert!(names.is_empty() && block.is_empty(), "{source}");
        assert_eq!(rest, source);
    }
}

#[test]
fn a_hoisted_class_ends_where_the_parser_ends_it() {
    let class =
        "class K { m() { return `${`}`}{${f((x) => { return `}` })}` + /[}`'\"]/.source } }";
    let source = format!("{class}\nmodule.exports = K;\n");
    let (block, names, rest) = extract_top_level_class_decls(&source);
    assert_eq!(
        (block.as_str(), names.as_slice()),
        (class, &["K".to_string()][..])
    );
    assert_eq!(
        rest.trim(),
        format!(";{}\nmodule.exports = K;", " ".repeat(class.len() - 1))
    );
}

#[test]
fn a_child_of_a_class_that_stays_stays() {
    let source = "f(); class P { static v() { return a } } var a;\nclass K extends P {}\n";
    assert!(extract_top_level_class_decls(source).1.is_empty());
}

#[test]
fn a_source_that_does_not_parse_keeps_every_class() {
    let source = "const = ;\nclass K {}\n";
    assert!(TopLevel::of(source, Path::new("m.cjs")).is_none());
    let (_, names, rest) = extract_top_level_class_decls(source);
    assert!(names.is_empty());
    assert_eq!(rest, source);
}

fn default_class_rewritten(source: &str) -> Option<String> {
    let top = TopLevel::of(source, Path::new("m.cjs")).expect("the source parses");
    rewrite_module_exports_class_expression(source, &top)
}

#[test]
fn a_default_class_becomes_a_declaration_where_its_statement_ends() {
    let body = "{ m() { return `${`}`}{` + /[}`'\"]/.source } }";
    for (source, rewritten) in [
        (
            format!("module.exports = class A {body};\nf();\n"),
            format!("class A {body}\nmodule.exports = A;\nf();\n"),
        ),
        (
            format!("f(); module.exports = class extends P {body}\n"),
            format!(
                "f(); class __perry_cjs_default__ extends P {body}\nmodule.exports = __perry_cjs_default__;\n"
            ),
        ),
        (
            "module['exports'] = class A { me() { return A } };".to_string(),
            "class A { me() { return A } }\nmodule.exports = A;".to_string(),
        ),
    ] {
        assert_eq!(
            default_class_rewritten(&source).as_deref(),
            Some(&*rewritten),
            "{source}"
        );
    }
}

#[test]
fn text_and_names_with_another_meaning_are_not_rewritten() {
    for source in [
        "const t = `\nmodule.exports = class { }\n`;",
        "/*\nmodule.exports = class { }\n*/",
        "function f() {\nmodule.exports = class { }\n}",
        "module.exports = class A {};\nmodule.exports = f();",
        "const A = 1;\nmodule.exports = class A {};",
        "module.exports = class Map {};\nmodule.exports.m = new Map();",
        "module.exports = class Base extends Base {};",
        "module.exports = classify({});",
    ] {
        assert_eq!(default_class_rewritten(source), None, "{source}");
    }
}

#[test]
fn a_class_whose_definition_runs_code_stays() {
    for (class, stays) in [
        (
            "class K { static a = 1; static b = -(2 * 3) + 'x'; static c; #d = f(); e = f() }",
            false,
        ),
        (
            "class K { static a = { x: [1, null], [`y`]: /z/, m() {} }; static b = () => f() }",
            false,
        ),
        (
            "class K { static a = new Map(); static b = Symbol('b'); static #c = N }",
            false,
        ),
        (
            "class K { static a = P; static b = undefined; static {} }",
            false,
        ),
        (
            "class K extends P { static m() { return f() } get [Symbol.toStringTag]() {} }",
            false,
        ),
        ("class K extends Error { ['a' + 1]() {} }", false),
        ("class K { static I = new K(); constructor() {} }", false),
        ("class K { static I = new V(1, [2]) }", false),
        (
            "class K { static I = new K(); constructor() { f() } }",
            true,
        ),
        ("class K { static I = new K(); a = f() }", true),
        ("class K { static I = new W(1) }", true),
        ("class K { static I = new V(f()) }", true),
        ("class K { static a = globalThis.x }", true),
        ("class K { static a = f() }", true),
        ("class K { static a = [...'ab'] }", true),
        ("class K { static a = Q }", true),
        ("class K { static { globalThis.x = 1 } }", true),
        ("class K { static #a = new Date() }", true),
        ("class K { [globalThis.x]() {} }", true),
        ("class K extends globalThis.X {}", true),
        ("class K extends Implicit {}", true),
    ] {
        let source = format!(
            "globalThis.x = 1;\nconst N = 1;\nclass P {{}}\nclass V {{ #c = 0; d = N; constructor(a, b) {{ this.a = a; this.b = b }} }}\nclass W {{ constructor(a) {{ this.a = a }} set a(v) {{ f(v) }} }}\n{class}\nclass Q {{}}\n"
        );
        let hoisted = extract_top_level_class_decls(&source).1;
        assert_eq!(!hoisted.iter().any(|name| name == "K"), stays, "{class}");
    }
}
