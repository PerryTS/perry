use super::*;
use std::fs;

fn loads(source: &str) -> Loads {
    Loads::of(source, Path::new("/p/file.cjs"))
}

fn any(source: &str) -> bool {
    !loads(source).any.is_empty()
}

/// Files of a project, by path and text.
fn project(files: &[(&str, &str)]) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    for (name, text) in files {
        let file = root.join(name);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }
    (dir, root)
}

/// Is `specifier` of the module `from` cyclic, with every package compiled?
fn is_cyclic(root: &Path, from: &str, specifier: &str) -> bool {
    let listed = HashSet::from(["*".to_string()]);
    let packages = Some(RequirePackages::from(&listed));
    !cyclic_require_specs(&[specifier.to_string()], &root.join(from), packages).is_empty()
}

const BACK: (&str, &str) = ("back.cjs", "const lib = require('./lib.cjs');");

/// Does `lib`, which `back.cjs` requires, have a way back to it?
fn goes_back(lib: &str, more: &[(&str, &str)]) -> bool {
    let mut files = vec![BACK, ("lib.cjs", lib)];
    files.extend(more);
    let (_dir, root) = project(&files);
    is_cyclic(&root, "back.cjs", "./lib.cjs")
}

#[test]
fn a_literal_require_is_an_edge_to_its_file() {
    assert!(goes_back("require('./back.cjs');", &[]));
    assert!(goes_back("function f() { return require('./back'); }", &[]));
    assert!(goes_back("module.require('./back.cjs');", &[]));
    assert!(goes_back("require(`./back.cjs`);", &[]));
    assert!(goes_back("`${require('./back.cjs').x}`;", &[]));
    assert!(goes_back(
        "require('./mid.cjs');",
        &[("mid.cjs", "require('./back.cjs')")]
    ));
    assert!(!goes_back(
        "require('./mid.cjs');",
        &[("mid.cjs", "require('fs')")]
    ));
    assert!(!goes_back("// require('./back.cjs')\nexports.x = 1;", &[]));
    assert!(!goes_back(
        "require('./data.json');",
        &[("data.json", "{}")]
    ));
}

#[test]
fn a_package_name_is_an_edge_to_the_file_it_names() {
    let (_dir, root) = project(&[
        (
            "node_modules/pa/package.json",
            r#"{"name":"pa","main":"a.js"}"#,
        ),
        ("node_modules/pa/a.js", "const b = require('pb');"),
        ("node_modules/pb/package.json", r#"{"name":"pb"}"#),
        ("node_modules/pb/index.js", "const a = require('pa');"),
        ("node_modules/pc/index.js", "const b = require('pb');"),
        ("main.cjs", "const a = require('pa');"),
    ]);
    assert!(is_cyclic(&root, "node_modules/pb/index.js", "pa"));
    assert!(is_cyclic(&root, "node_modules/pa/a.js", "pb"));
    assert!(!is_cyclic(&root, "node_modules/pc/index.js", "pb"));
    assert!(!is_cyclic(&root, "main.cjs", "pa"));
}

#[test]
fn a_subpath_import_is_an_edge() {
    let manifest = (
        "package.json",
        r##"{"name":"p","imports":{"#back":"./back.cjs"}}"##,
    );
    assert!(goes_back("require('#back');", &[manifest]));
}

#[test]
fn an_es_module_has_the_edges_of_its_declarations() {
    for mid in [
        "import './back.cjs';",
        "import b from './back.cjs'; export const x = b;",
        "export * from './back.cjs';",
        "export { x } from './back.cjs';",
    ] {
        assert!(
            goes_back("require('./mid.mjs');", &[("mid.mjs", mid)]),
            "{mid}"
        );
    }
    for mid in [
        "import fs from 'node:fs'; export const x = fs;",
        "export const load = () => import('./back.cjs');",
    ] {
        assert!(
            !goes_back("require('./mid.mjs');", &[("mid.mjs", mid)]),
            "{mid}"
        );
    }
    assert!(goes_back(
        "require('./mid.ts');",
        &[(
            "mid.ts",
            "import b = require('./back.cjs'); export const x = b;"
        )]
    ));
}

#[test]
fn a_computed_specifier_can_be_any_file() {
    for source in [
        "require(name);",
        "require('./' + f);",
        "require(`./${f}.cjs`);",
        "require(require('path').join(__dirname, 'x.cjs'));",
        "require(__dirname + '/' + x);",
        "require(['.', 'x.cjs'].join('/'));",
        "require(...names);",
        "module.require(name);",
        "require(`mod${x}`);",
        "function load(n) { return require?.(n); }",
        "module.exports = n => require(n);",
    ] {
        assert_eq!(loads(source).any, ["a computed `require`"], "{source}");
    }
}

#[test]
fn a_specifier_that_begins_with_a_package_name_needs_that_package() {
    for (source, start) in [
        ("require(`cardinal${x}`);", "cardinal"),
        ("require('@scope/na' + x + '/lib');", "@scope/na"),
        ("require('dayjs/locale/' + x);", "dayjs/locale/"),
    ] {
        let found = loads(source);
        assert_eq!(found.package_starts, [start], "{source}");
        assert!(found.any.is_empty(), "{source}");
    }
    let lib = "require(`cardinal${x}`);";
    assert!(!goes_back(lib, &[]));
    assert!(!goes_back(lib, &[("node_modules/card/index.js", "")]));
    assert!(goes_back(lib, &[("node_modules/cardinal2/index.js", "")]));
    let scoped = "require('@scope/na' + x);";
    assert!(!goes_back(
        scoped,
        &[("node_modules/@scope/other/index.js", "")]
    ));
    assert!(goes_back(
        scoped,
        &[("node_modules/@scope/name/index.js", "")]
    ));
    let inside = "require('dayjs/locale/' + x);";
    assert!(!goes_back(inside, &[]));
    assert!(goes_back(inside, &[("node_modules/dayjs/index.js", "")]));
}

#[test]
fn a_loader_that_leaves_its_call_can_load_any_file() {
    for source in [
        "(r => r('./x.cjs'))(require);",
        "const R = require;",
        "module.exports = { require };",
        "module.exports = require;",
        "const r = typeof require === 'function' && require;",
        "f(module);",
        "const m = ok && module && !module.nodeType && module;",
        "module[name]('./x');",
        "module.constructor._load('./x');",
        "module.parent.require('./x');",
        "const { require: r } = record;",
        "require.main.require('./x');",
        "const main = require.main;",
        "process.mainModule.require('./x');",
        "const { mainModule } = process;",
        "process.getBuiltinModule(name);",
        "process.getBuiltinModule('module');",
        "require.extensions['.x'] = f;",
        "require('module')._load('./x');",
        "const { createRequire } = require('node:module');",
        "tools.createRequire(__filename)('./x');",
        "eval(text);",
        "(0, eval)(text);",
        "new Function(text)();",
        "exports.F = Function;",
        "Function.call(null, text);",
        "require(name); if (",
    ] {
        assert!(any(source), "{source}");
    }
    let module = Loads::of(
        "import { createRequire } from 'node:module'; export {};",
        Path::new("/p/file.mjs"),
    );
    assert!(!module.any.is_empty());
}

#[test]
fn a_loader_that_is_only_examined_loads_nothing() {
    for source in [
        "typeof require === 'function' ? 1 : 2;",
        "if (typeof module !== 'undefined' && module && module.exports) module.exports = f();",
        "if (require.main === module) run();",
        "if (!module.parent) run();",
        "if (process.mainModule === module) run(process.mainModule.filename);",
        "exports.a = [module.id, module.filename, module.loaded, module.children, module.paths];",
        "delete require.cache[require.resolve('./x.cjs')];",
        "exports.name = require.main.filename;",
        "process.getBuiltinModule('fs');",
        "exports.is = f => f instanceof Function && f.call === Function.prototype.call;",
        "function f(module) { return module; }",
        "(function (require, module) { require(name); module[name]; })(a, b);",
        "{ let require = load; require(name); }",
        "exports.later = () => import(name);",
        "/* eval a module */ exports.text = 'require';",
    ] {
        assert_eq!(loads(source).any, [""; 0], "{source}");
    }
}

/// Each source of `none` loads nothing, each of `some` may load any file.
fn harmless_and_not(none: &[&str], some: &[&str]) {
    for source in none {
        assert_eq!(loads(source).any, [""; 0], "{source}");
    }
    for source in some {
        assert!(any(source), "{source}");
    }
}

#[test]
fn a_store_into_a_require_property_loads_nothing() {
    harmless_and_not(
        &[
            "exports.require = '__webpack_require__';",
            "module.exports.require = 'text';",
            "x['require'] = y;",
        ],
        &[
            "x.require('./x.cjs');",
            "exports.load = x.require;",
            "(x.require ||= y)('./x.cjs');",
            "x.require = module.require;",
            "x.require = require;",
            "x.require('./x.cjs').require = y;",
            "module.require = load;",
            "require.main.require = load;",
        ],
    );
}

#[test]
fn a_method_of_function_makes_no_code_unless_called_on_it() {
    harmless_and_not(
        &[
            "const has = Function.call.bind(Object.prototype.hasOwnProperty);",
            "const made = new (Function.bind.apply(Parent, list))();",
            "Function.prototype.apply.call(f, null, list);",
            "Function.prototype.toString.call(f);",
            "exports.call = Function.call;",
            "exports.is = Function.prototype[Symbol.hasInstance];",
            "const Function = require('./Function.js'); Function.convert(x);",
        ],
        &[
            "Function.call(null, text)();",
            "(Function.apply)(null, [text])();",
            "Function?.bind(null, text)()();",
            "Function.call`${text}`;",
            "Function.call.bind(Function)(null, text)();",
            "Function.bind.apply(Function, [null, text])()();",
            "Function.prototype.constructor(text)();",
            "Function.call.constructor(text)();",
            "Function.prototype[name](text)();",
            "Function[name](null, text)();",
            "const Symbol = names; Function.prototype[Symbol.x](text)();",
        ],
    );
}

#[test]
fn code_made_from_literal_text_is_read_like_a_file() {
    harmless_and_not(
        &[
            "new Function('');",
            "new Function;",
            "Function('return this')();",
            "new Function('a', 'b', 'return a + b');",
            "try { const F = Function; new F(''); } catch { }",
        ],
        &[
            "new Function(text);",
            "Function('a', body);",
            "new Function(...texts);",
            "Function('return process.mainModule')().require('./x.cjs');",
            "Function('p', 'n', 'return p.getBuiltinModule(n)');",
            "Function('text', 'return eval(text)');",
            "Function('a = eval(b)', '');",
            "Function('return Function')();",
            "const F = Function; new F(text);",
            "const F = Function; exports.make = F;",
            "const F = Function; exports.x = { F };",
            "const F = Function; F.call(null, text);",
            "let F = Function; F = other; new F('');",
        ],
    );
    for export in [
        "export const F = Function;",
        "const F = Function; export { F };",
    ] {
        let module = Loads::of(export, Path::new("/p/file.mjs"));
        assert_eq!(module.any, ["`Function`"], "{export}");
    }
}

#[test]
fn a_module_variable_that_is_written_first_is_no_record() {
    harmless_and_not(
        &[
            "for (var i = 0; i < l.length; i++) { var module = l[i]; for (var n in module) exports[n] = module[n]; }",
            "var module = f(); g(module); list.map(x => module[x]);",
        ],
        &[
            "g(module); var module = f();",
            "if (x) { var module = f(); } g(module);",
            "var module; g(module);",
            "var module = module || f(); g(module);",
            "use(); var module = f(); function use() { g(module); }",
            "switch (x) { case 1: var module = f(); case 2: g(module); }",
            "var a = g(module), module = f();",
            "var module = f(); module.require('./x.cjs');",
        ],
    );
}

#[test]
fn a_property_defined_on_the_record_does_not_hand_it_on() {
    harmless_and_not(
        &[
            "Object.defineProperty(module, 'exports', { enumerable: true, get: () => made });",
            "Object.defineProperty(module, 'exports', { get() { return made; } });",
            "Object.defineProperty(module, 'exports', { get: make }); function make() { return {}; }",
            "Object.defineProperty(module, 'exports', { value: 1, writable: false });",
        ],
        &[
            "f(Object.defineProperty(module, 'exports', { value: 1 }));",
            "const m = Object.defineProperty(module, 'exports', { value: 1 });",
            "Object.defineProperty(module, 'exports', { value: module });",
            "Object.defineProperty(module, 'exports', { get() { return this; } });",
            "Object.defineProperty(module, 'exports', { get() { return super.valueOf(); } });",
            "Object.defineProperty(module, 'exports', { get: function () { return f(this); } });",
            "Object.defineProperty(module, 'exports', { get: make }); function make() { return this; }",
            "Object.defineProperty(module, 'exports', { get: make }); function make() { } make = other;",
            "Object.defineProperty(module, 'exports', { get: make });",
            "Object.defineProperty(module, 'exports', { ...more });",
            "Object.defineProperty(module, 'exports', { __proto__: more });",
            "Object.defineProperty(module, 'exports', descriptor);",
            "Object.defineProperty(module, name, { value: 1 });",
            "Object.defineProperty(module, 'require', { value: load });",
            "Object.defineProperty(...list, module, 'exports', { value: 1 });",
            "const Object = other; Object.defineProperty(module, 'exports', { value: 1 });",
            "tools.defineProperty(module, 'exports', { value: 1 });",
        ],
    );
}

#[test]
fn the_edges_of_a_third_file_count() {
    let mid = |text| [("mid.cjs", text)];
    let lib = "require('./mid.cjs')('./back.cjs');";
    assert!(goes_back(lib, &mid("module.exports = n => require(n);")));
    assert!(!goes_back(lib, &mid("module.exports = n => n;")));
    let package = "require('load')(__dirname + '/back.cjs');";
    assert!(goes_back(
        package,
        &[(
            "node_modules/load/index.js",
            "module.exports = p => require(p);"
        )]
    ));
}

/// What a build asked to say `back.cjs` is in no cycle does not hold once it is.
#[test]
fn a_file_that_gains_a_way_back_is_asked_about_again() {
    let agree = |files: &[(&str, &str)], change: (&str, &str)| {
        let (_dir, root) = project(files);
        let (cyclic, log) = reads::capture(|| is_cyclic(&root, "back.cjs", "./lib.cjs"));
        assert!(!cyclic);
        let holds = |log: &[reads::Entry]| {
            let mut all = true;
            reads::each(log, &mut HashSet::new(), &mut |entry| {
                if let reads::Entry::File(read) = entry {
                    all &= read.holds();
                }
            });
            all
        };
        assert!(holds(&log));
        let file = root.join(change.0);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, change.1).unwrap();
        holds(&log)
    };
    let mid = ("mid.cjs", "exports.x = 1;");
    let package = ("node_modules/other/index.js", "");
    let lib = ("lib.cjs", "require('./mid.cjs'); require(`cardinal${x}`);");
    let files = [BACK, lib, mid, package];
    assert!(!agree(
        &files,
        ("mid.cjs", "require(['.', 'back.cjs'].join('/'));")
    ));
    assert!(!agree(&files, ("node_modules/cardinal/index.js", "")));
    for unrelated in [
        "unrelated.cjs",
        "node_modules/unrelated/index.js",
        "node_modules/.cache/perry/kept",
    ] {
        assert!(agree(&files, (unrelated, "")), "{unrelated}");
    }
    // The first build makes `node_modules` for its cache.
    let without = [BACK, lib, mid];
    assert!(agree(&without, ("node_modules/.cache/perry/kept", "")));
    assert!(!agree(&without, ("node_modules/cardinal/index.js", "")));
    let lib = ("lib.cjs", "require(`@scope/card${x}`);");
    let files = [BACK, lib, ("node_modules/@scope/other/index.js", "")];
    assert!(agree(
        &files,
        ("node_modules/@scope/unrelated/index.js", "")
    ));
    assert!(!agree(
        &files,
        ("node_modules/@scope/cardinal/index.js", "")
    ));
}

/// The names a module reads are asked about when it runs: the text of the
/// target does not say where the cycle closes.
#[test]
fn a_cycle_without_a_literal_warns_about_what_is_read() {
    let (_dir, root) = project(&[(
        "lib.cjs",
        "exports.a = 1; require(['.', 'back.cjs'].join('/')); exports.b = 2;",
    )]);
    let source = "const lib = require('./lib.cjs'); exports.v = [lib.b, lib.a];";
    let wrapped = super::super::wrap_commonjs(source, &root.join("back.cjs"));
    assert!(
        wrapped.contains(r#"__perry_cjs_warn_missing(record.exports, ["b","a"])"#),
        "{wrapped}"
    );
}

/// Only a target with a way back loses its import, and with it the identity of
/// a class it exports.
#[test]
fn an_alias_outside_a_cycle_stays_an_import() {
    let class = "module.exports = class Base { hi() { return 1; } };";
    let source = "const Base = require('./lib.cjs'); module.exports = () => new Base().hi();";
    let import = "import Base from './lib.cjs';";
    for (text, stays) in [
        (class.to_string(), true),
        (
            format!("{class} require(['.', 'back.cjs'].join('/'));"),
            false,
        ),
    ] {
        let (_dir, root) = project(&[("lib.cjs", &text)]);
        let wrapped = super::super::wrap_commonjs(source, &root.join("back.cjs"));
        assert_eq!(wrapped.contains(import), stays, "{wrapped}");
    }
}
