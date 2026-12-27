use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use perry_parser::defines::Defines;

use super::super::super::DefineValue;
use super::{BranchDefines, BranchEnv};

const USER: &str = "/app/src/index.js";

/// The dead specifiers of `source`, sorted and joined.
fn dead_with(source: &str, defines: BranchDefines) -> String {
    let branches = BranchEnv {
        defines,
        platform: Some("linux"),
    };
    let sites = super::super::deferred_require_specs_for_path(
        source,
        Path::new(USER),
        Some(&branches),
        &mut Vec::new(),
        None,
    );
    let mut specs: Vec<_> = sites.dead.into_iter().collect();
    specs.sort();
    specs.join(" ")
}

/// [`dead_with`] the `--define` arguments `define`.
fn dead(source: &str, define: &[&str]) -> String {
    let values: BTreeMap<_, _> = define
        .iter()
        .map(|define| define.split_once('=').unwrap())
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect();
    let defines = Defines::parse(&values).unwrap();
    dead_with(
        source,
        BranchDefines {
            expressions: Some(&defines),
            literals: None,
        },
    )
}

const PRODUCTION: &str = "process.env.NODE_ENV=\"production\"";
const OFF: &str = "process.env.OFF=false";

const SELECTOR: &str = r#"
if (process.env.NODE_ENV === 'development') {
  if (process.env.FLAG) module.exports = require('dev-flag');
  else module.exports = require('dev');
} else {
  if (process.env.FLAG) { module.exports = require('prod-flag'); }
  else { module.exports = require('prod'); }
}"#;

#[test]
fn a_selector_keeps_one_target_when_every_variable_is_defined() {
    assert_eq!(
        dead(SELECTOR, &[PRODUCTION, "process.env.FLAG=undefined"]),
        "dev dev-flag prod-flag"
    );
    assert_eq!(
        dead(SELECTOR, &[PRODUCTION, "process.env.FLAG=\"1\""]),
        "dev dev-flag prod"
    );
    assert_eq!(dead(SELECTOR, &[PRODUCTION]), "dev dev-flag");
}

#[test]
fn a_variable_no_define_sets_is_a_run_time_value() {
    for source in [
        SELECTOR,
        "if (process.env.FLAG) require('a'); else require('b');",
        "if (process.env.FLAG === undefined) require('a'); else require('b');",
        "if (flag) require('a'); else require('b');",
        "if (process.env[flag]) require('a'); else require('b');",
        "if (typeof process !== 'undefined' && process.env.FLAG) require('a');",
    ] {
        assert_eq!(dead(source, &[]), "", "{source}");
        assert_eq!(dead(source, &["OTHER=1"]), "", "{source}");
    }
}

#[test]
fn operators_and_nesting() {
    let define = ["process.env.A=\"a\"", OFF];
    for (source, expected) in [
        (
            "if (process.env.A !== 'a') require('x'); else if (process.env.A == 'b') require('y'); else require('z');",
            "x y",
        ),
        (
            "if (!process.env.OFF) require('x'); else { if (other) require('y'); }",
            "y",
        ),
        (
            "if (process.env.OFF || process.env['A'] === 'b') require('x');",
            "x",
        ),
        (
            "if (process.env.OFF && other) require('x'); else require('y');",
            "x",
        ),
        (
            "process.env.OFF && require('x'); process.env.A || require('y'); process.env.A && require('z');",
            "x y",
        ),
        (
            "const m = (process.env.A === 'a') ? require('x') : require('y');",
            "y",
        ),
        (
            "function f() { if (process.env.OFF) { return () => require('x'); } }",
            "x",
        ),
        (
            "if (process.platform === 'win32') require('x'); else require('y');",
            "x",
        ),
        ("if (process.env.OFF ?? true) require('x');", "x"),
        (
            "if (process.env.OFF) { try { require('x'); } catch {} }",
            "x",
        ),
    ] {
        assert_eq!(dead(source, &define), expected, "{source}");
    }
}

/// The test at run time reads the define, so the define decides here too.
#[test]
fn every_kind_of_define_decides_as_the_compiled_test_does() {
    let platform = "if (process.platform === 'win32') require('win'); else require('other');";
    assert_eq!(dead(platform, &[]), "win");
    assert_eq!(dead(platform, &["process.platform=\"win32\""]), "other");
    assert_eq!(dead(platform, &["process.platform=globalThis.HOST"]), "");
    for define in [
        "process.env={\"NODE_ENV\":\"development\"}",
        "process.env.NODE_ENV=globalThis.MODE",
        "process=globalThis.host",
    ] {
        assert_eq!(dead(SELECTOR, &[define]), "", "{define}");
    }
    let constant = "if (DEV) require('dev'); else require('prod');";
    assert_eq!(dead(constant, &["DEV=false"]), "dev");
}

#[test]
fn package_literals_decide_what_no_expression_define_replaced() {
    let literals = HashMap::from([(
        "process.env.NODE_ENV".to_string(),
        DefineValue::Str("production".to_string()),
    )]);
    let defines = BranchDefines {
        expressions: None,
        literals: Some(&literals),
    };
    assert_eq!(dead_with(SELECTOR, defines), "dev dev-flag");
}

#[test]
fn a_module_that_can_name_the_file_another_way_keeps_it() {
    let head = "if (process.env.OFF) require('./x.js');\n";
    assert_eq!(dead(head, &[OFF]), "./x.js");
    for rest in [
        "exports.later = () => require('./x.js');",
        "`${require('./x.js').w}`;",
        "require(/* keep */ './x.js');",
        "['./x.js'].map((p) => require(p));",
        "const r = require; r('./x.js');",
        "require?.('./x.js');",
        "require.resolve('./x.js');",
        "module.require('./x.js');",
        "module['require']('./x.js');",
        "const { require: r } = module; r('./x.js');",
        "const m = module; m[name]('./x.js');",
        "require('module').createRequire(__filename)('./x.js');",
        "process.mainModule.require('./x.js');",
        "eval(\"require('./x.js')\");",
        "(function (require) { require('./x.js'); })(require);",
    ] {
        assert_eq!(dead(&format!("{head}{rest}"), &[OFF]), "", "{rest}");
    }
    for rest in [
        "module.exports = { a: require('./y.js') };",
        "if (typeof require === 'function' && typeof module === 'object') f();",
        "exports.cwd = process.cwd();",
    ] {
        assert_eq!(dead(&format!("{head}{rest}"), &[OFF]), "./x.js", "{rest}");
    }
}

#[test]
fn a_module_that_changes_what_the_test_reads_keeps_every_file() {
    let test = "if (process.platform === 'win32') require('win');";
    for change in [
        "process.platform = 'win32';",
        "process.env = {};",
        "delete process['platform'];",
        "delete process.env;",
        "class undefined {}",
        "function undefined() {}",
        "globalThis.process = other;",
        "Object.defineProperty(process, 'platform', { value: 'win32' });",
        "var process = other;",
        "function f(process) {}",
    ] {
        assert_eq!(dead(&format!("{change}\n{test}"), &[]), "", "{change}");
    }
    assert_eq!(dead(&format!("process.env.A = '1';\n{test}"), &[]), "win");
}

#[test]
fn a_dead_call_throws_without_the_wrappers_require() {
    let source = "if (process.platform === 'none') module.exports = require('gone');";
    let wrapped = super::super::wrap_commonjs(source, Path::new(USER));
    assert!(!wrapped.contains("require('gone')"), "{wrapped}");
    assert!(
        wrapped.contains("module.exports = __perry_cjs_dead_require(\"gone\")"),
        "{wrapped}"
    );
    assert!(
        wrapped.contains("function __perry_cjs_dead_require(specifier)"),
        "{wrapped}"
    );
    assert!(
        !super::super::wrap_commonjs("require('a');", Path::new(USER)).contains("dead_require")
    );
}

#[test]
fn a_name_whose_first_require_is_dead_is_still_exported() {
    let source = "if (process.platform === 'none') {\n  exports.value = require('./dev.js');\n} else {\n  exports.value = require('./prod.js');\n}\n";
    let wrapped = super::super::wrap_commonjs(source, Path::new(USER));
    assert!(wrapped.contains("__perry_cjs_dead_require(\"./dev.js\")"));
    assert_eq!(wrapped.matches("_cjs.value;").count(), 1, "{wrapped}");
}

#[test]
fn a_dead_call_keeps_its_line_count() {
    let source = "if (process.platform === 'none') require(\n  'gone'\n);\n";
    let wrapped = super::super::wrap_commonjs(source, Path::new(USER));
    assert!(
        wrapped.contains("__perry_cjs_dead_require(\"gone\"\n\n);"),
        "{wrapped}"
    );
}
