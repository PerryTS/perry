//! A name is the global exactly when no enclosing scope of the reference
//! binds it: every reader of the scans, in every kind of scope.

use super::*;

fn scan(src: &str) -> PatchedBuiltins {
    let mut cache = perry_diagnostics::SourceCache::new();
    let parsed = perry_parser::parse_typescript_with_cache(src, "test.ts", &mut cache)
        .unwrap_or_else(|e| panic!("{src}: {e:?}"));
    let mut out = PatchedBuiltins::new();
    scan_module(&parsed.module, &mut out);
    out
}

fn has(set: &PatchedBuiltins, holder: &str, member: &str) -> bool {
    set.contains(&(holder.to_string(), member.to_string()))
}

/// One place that asks whether `name` is the global.
struct Reader {
    name: &'static str,
    /// Code that asks it.
    code: &'static str,
    /// The answer, read off the scan.
    global: fn(&PatchedBuiltins) -> bool,
    /// The answer when the name may or may not be the global.
    unknown: bool,
}

const READERS: &[Reader] = &[
    // `free_holder`
    Reader {
        name: "Buffer",
        code: "Buffer.byteLength = 1;",
        global: |s| has(s, &static_key("Buffer"), "byteLength"),
        unknown: true,
    },
    // `record_ident_target`
    Reader {
        name: "Buffer",
        code: "Buffer = 1;",
        global: |s| has(s, &static_key(GLOBAL_HOLDER), "Buffer"),
        unknown: true,
    },
    // `holder_of`, a holder
    Reader {
        name: "Buffer",
        code: "take(Buffer);",
        global: |s| has(s, STATIC_ESCAPED, "Buffer"),
        unknown: true,
    },
    // `holder_of`, the global object
    Reader {
        name: "globalThis",
        code: "take(globalThis);",
        global: |s| has(s, STATIC_ESCAPED, GLOBAL_HOLDER),
        unknown: true,
    },
    // `binds_global_function`: the builtin hands its `this` on to nothing.
    Reader {
        name: "setTimeout",
        code: "setTimeout.call(globalThis, 1);",
        global: |s| !has(s, STATIC_ESCAPED, GLOBAL_HOLDER),
        unknown: true,
    },
    // The store of the value the slot holds.
    Reader {
        name: "process",
        code: "global.process = process;",
        global: |s| !s.iter().any(|(ns, _)| ns == "node:process"),
        unknown: false,
    },
];

/// `$` is the name and `REF` the code of the reader.
fn ask(program: &str, r: &Reader) -> (String, bool) {
    let src = program.replace("REF", r.code).replace("$", r.name);
    let set = scan(&src);
    (src, (r.global)(&set))
}

fn all(programs: &[&str], global: impl Fn(&Reader) -> bool) {
    for program in programs {
        for r in READERS {
            let (src, found) = ask(program, r);
            assert_eq!(found, global(r), "{src}");
        }
    }
}

fn is_global(programs: &[&str]) {
    all(programs, |_| true);
}

fn is_bound(programs: &[&str]) {
    all(programs, |_| false);
}

fn is_unknown(programs: &[&str]) {
    all(programs, |r| r.unknown);
}

/// A source the compiler wrapped as sloppy CommonJS.
fn sloppy(body: &str) -> String {
    format!(
        "import {{ createRequire as __perry_cjs_create_require }} from \"node:module\"; const m = (function () {{ {body} }})();"
    )
}

#[test]
fn a_declaration_elsewhere_hides_nothing() {
    is_global(&[
        "REF",
        "function f() { const $ = {}; return $; } REF",
        "REF function f() { let $ = {}; return $; }",
        "function f() { const $ = {}; } function g() { REF }",
        "function f() { REF function g() { const $ = {}; } }",
        "function f() { var $ = {}; } REF",
        "function f() { function $() {} } REF",
        "function f() { class $ {} } REF",
        "{ const $ = {}; } REF",
        "REF { let $ = {}; }",
        "if (x) { class $ {} } REF",
        "if (x) { const $ = 1; } else { REF }",
        "function f($: any) {} REF",
        "function f([$]: any, { a: $1 }: any) {} REF",
        "const f = ($: any) => 1; REF",
        "const f = ({ $ }: any) => { }; REF",
        "const o = { m($: any) {}, set s($: any) {} }; REF",
        "class A { constructor(private $: any) {} m($: any) {} } REF",
        "class A { static { const $ = 1; } } REF",
        "class A { static { var $ = 1; } } REF",
        "try {} catch ($) {} REF",
        "try {} catch ({ $ }) {} finally { REF }",
        "try { REF } catch ($) {}",
        "const f = function $() {}; REF",
        "const c = class $ {}; REF",
        "for (const $ of x) {} REF",
        "for (let $ in x) {} REF",
        "for (let $ = 0; ; ) {} REF",
        "switch (x) { case 1: let $ = 1; } REF",
        "function f() { enum $ { A } } REF",
        "namespace A { const $ = 1; export const b = $; } REF",
        "namespace A.B { export const $ = 1; } REF",
        "const { $: b } = x, { c = 1 } = { c: 1 }; REF",
        "const o = { $: 1 }; o.$; REF",
        "$: for (;;) { break $; } REF",
    ]);
}

#[test]
fn a_scope_around_the_reference_hides() {
    is_bound(&[
        "const $: any = {}; REF",
        "REF const $: any = {};",
        "let $: any; function f() { return () => { REF } }",
        "var $: any = {}; REF",
        "function $() {} REF",
        "class $ {} REF",
        "enum $ { A } REF",
        "namespace $ { export const a = 1; } REF",
        "import $ from 'm'; REF",
        "import * as $ from 'm'; REF",
        "import { $ } from 'm'; REF",
        "import { a as $ } from 'm'; function f() { REF }",
        "import $ = require('m'); REF",
        "export const $: any = {}; REF",
        "export default function $() {} REF",
        "export default class $ {} REF",
        "function f() { const $: any = {}; REF }",
        "function f() { const $: any = {}; return () => { if (x) { REF } } }",
        "function f() { REF let $: any; }",
        "{ REF const $: any = {}; }",
        "{ REF class $ {} }",
        "function f($: any) { REF }",
        "function f(a: any, [{ $ = 1 }, ...b]: any) { REF }",
        "function f(...$: any) { REF }",
        "const f = ($: any) => { REF };",
        "const f = async ({ a: { $ } }: any) => { REF };",
        "const o = { m($: any) { REF }, set s($: any) { REF } };",
        "class A { constructor(private $: any) { REF } }",
        "class A { constructor(public $: any = 1) { REF } }",
        "class A { #m($: any) { REF } }",
        "class A { static { const $: any = {}; REF } }",
        "class A { static { REF { var $: any = {}; } } }",
        "try {} catch ($) { REF }",
        "try {} catch ([$]) { { REF } }",
        "const f = function $() { REF };",
        "const c = class $ { m() { REF } };",
        "const c = class $ { static { REF } };",
        "for (const $ of x) { REF }",
        "for (let $ in x) { REF }",
        "for (let $: any = 0; ; ) { REF }",
        "for (const [$] of x) REF",
        "switch (x) { case 1: REF break; default: let $: any; }",
        "namespace A { const $: any = 1; REF export const b = 1; }",
        "namespace A.$ { REF export const b = 1; }",
    ]);
}

#[test]
fn a_var_belongs_to_its_function() {
    is_bound(&[
        "function f() { REF if (x) { for (;;) { var $: any = {}; } } }",
        "function f() { REF for (var $ of x) {} }",
        "function f() { REF for (var $ in x) {} }",
        "function f() { REF for (var $: any = 0; ; ) {} }",
        "function f() { REF try {} catch { var { a: $ } = x; } }",
        "function f() { REF switch (x) { case 1: var [$] = x; } }",
        "function f() { REF l: { var $: any; } }",
        "{ var $: any = {}; } REF",
        "const f = () => { { REF } { var $: any; } };",
        "function f() { REF function $() {} }",
        "function f() { try {} catch ($) { var $: any = 1; } REF }",
    ]);
}

#[test]
fn a_default_does_not_see_the_body() {
    let default = |code: &str| code.trim_end_matches(';').to_string();
    for r in READERS {
        for (src, bound) in [
            ("function f(a: any = (REF)) { var $: any = {}; }", false),
            ("const f = (a: any = (REF)) => { var $: any = {}; };", false),
            ("class A { m(a: any = (REF)) { function $() {} } }", false),
            ("function f(a: any = (REF), $: any) {}", true),
            ("function f(a: any = () => (REF), { $ }: any) {}", true),
        ] {
            let src = src.replace("REF", &default(r.code)).replace("$", r.name);
            assert_eq!((r.global)(&scan(&src)), !bound, "{src}");
        }
    }
}

#[test]
fn a_decorator_sees_what_is_around() {
    for r in READERS {
        let code = r.code.trim_end_matches(';');
        for src in [
            "class A { m(@d(REF) $: any) {} }",
            "class A { constructor(@d(REF) private $: any) {} }",
            "class A { @d(REF) m($: any) {} }",
        ] {
            let src = src.replace("REF", code).replace("$", r.name);
            assert!((r.global)(&scan(&src)), "{src}");
        }
    }
}

#[test]
fn a_function_in_a_block_binds_outside_in_sloppy_code_only() {
    let forms = [
        "function f() { { function $() {} } REF }",
        "function f() { REF if (x) { function $() {} } }",
        "function f() { switch (x) { case 1: function $() {} } REF }",
        "function f() { try {} catch ($) { { function $() {} } } REF }",
    ];
    for f in forms {
        is_bound(&[&sloppy(f)]);
        is_global(&[
            &format!("export {{}}; {f}"),
            &format!("\"use strict\"; {f}"),
            &sloppy(&format!("\"use strict\"; {f}")),
            &sloppy(&f.replace("function f() {", "function f() { \"use strict\";")),
            &sloppy(&format!("class A {{ m() {{ {f} }} }}")),
            // A file that does not say what it is.
            f,
        ]);
    }
    // No `var` of these, whatever the mode.
    for f in [
        "function f() { { async function $() {} } REF }",
        "function f() { { function* $() {} } REF }",
        "function f() { { let $: any; { function $() {} } } REF }",
        "function f() { { l: function $() {} } REF }",
        "function f() { for (let $ of x) { { function $() {} } } REF }",
        "function f() { try {} catch ([$]) { { function $() {} } } REF }",
    ] {
        is_global(&[&sloppy(f)]);
    }
    is_bound(&[
        "{ function $() {} REF }",
        &sloppy("{ REF function $() {} }"),
    ]);
}

#[test]
fn a_name_bound_at_run_time_may_be_the_global() {
    let with = [
        "with (o) { REF }",
        "function f() { const $: any = {}; with (o) { REF } }",
        "function f($: any) { with (o) { (() => { REF })(); } }",
    ];
    let eval = [
        "function f() { var $: any = {}; eval(s); REF }",
        "function f($: any) { { eval(s); } REF }",
        "function f() { const $: any = {}; return () => { (eval)(s); REF } }",
    ];
    for f in with.iter().chain(&eval) {
        is_unknown(&[&sloppy(f)]);
    }
    for f in eval {
        is_unknown(&[f]);
        // Strict code: `eval` has its own scope.
        is_bound(&[&format!("export {{}}; {f}")]);
    }
    is_bound(&[
        &sloppy("with (o) { const $: any = {}; REF }"),
        &sloppy("function g() { eval(s); } function f() { const $: any = {}; REF }"),
        &sloppy("function f() { const $: any = {}; (0, eval)(s); REF }"),
    ]);
    // `B.$` may be a type, and then the import is nothing.
    is_unknown(&["import * as B from 'm'; import $ = B.$; REF"]);
}

fn writes_buffer(src: &str) -> bool {
    has(&scan(src), &static_key("Buffer"), "byteLength")
}

#[test]
fn an_alias_is_the_declaration_not_the_name() {
    for other in [
        "const B = URL;",
        "const B = Math;",
        "const B = Array.prototype;",
        "const B = globalThis;",
        "const B = require('fs');",
        "const { URL: B } = globalThis;",
    ] {
        for src in [
            format!("function f() {{ const B: any = Buffer; B.byteLength = 1; }} function g() {{ {other} }}"),
            format!("function g() {{ {other} }} function f() {{ const B: any = Buffer; B.byteLength = 1; }}"),
            format!("{other} function f() {{ const B: any = Buffer; B.byteLength = 1; }}"),
            format!("{other} function f() {{ const {{ Buffer: B }} = globalThis; B.byteLength = 1; }}"),
        ] {
            assert!(writes_buffer(&src), "{src}");
        }
        let src = format!("const B: any = Buffer; function g() {{ {other} B.byteLength = 1; }}");
        assert!(!writes_buffer(&src), "{src}");
    }
    let src = "function f() { const { Buffer } = require('buffer'); } Buffer.byteLength = 1;";
    assert!(writes_buffer(src));
}

#[test]
fn an_alias_named_like_a_builtin_is_what_it_holds() {
    for name in ["Math", "console", "global", "self", "process", "URL"] {
        for src in [
            format!("function f() {{ const {name}: any = Buffer; {name}.byteLength = 1; }}"),
            format!("function f() {{ const {name}: any = Buffer; Object.assign({name}, {{ byteLength: 1 }}); }}"),
            format!("const k = 'byteLength'; function f() {{ const {name}: any = Buffer; {name}[k] = 1; }}"),
        ] {
            assert!(writes_buffer(&src), "{src}");
        }
    }
}

#[test]
fn an_alias_under_a_run_time_scope_is_both() {
    let set = scan(&sloppy(
        "const URL = Buffer; with (o) { URL.byteLength = 1; take(URL); }",
    ));
    for holder in ["URL", "Buffer"] {
        assert!(has(&set, &static_key(holder), "byteLength"), "{holder}");
        assert!(has(&set, STATIC_ESCAPED, holder), "{holder}");
    }
}

#[test]
fn an_import_under_a_run_time_scope_is_both() {
    let set = scan("import * as fs from \"node:fs\"; import Buffer = fs.x; Buffer.byteLength = 1;");
    assert!(has(&set, &static_key("Buffer"), "byteLength"));
    let set = scan(&sloppy(
        "const Buffer = require(\"fs\"); with (o) { Buffer.byteLength = 1; }",
    ));
    assert!(has(&set, &static_key("Buffer"), "byteLength"));
    assert!(has(&set, "node:fs", "byteLength"));
}

#[test]
fn a_constant_key_is_the_declaration_not_the_name() {
    let run_time = |src: &str| has(&scan(src), &static_key("Buffer"), RUN_TIME_KEY);
    for src in [
        "function a() { const k = 'zzz'; } function put(k: any) { Buffer[k] = 1; }",
        "const k = 'zzz'; function put(k: any) { Buffer[k] = 1; }",
        "function put(k: any) { Buffer[k] = 1; } function a() { const k = 'zzz'; }",
        "const k = 'zzz'; { let k: any = x(); Buffer[k] = 1; }",
        "enum E { k = 'zzz' } function put(E: any) { Buffer[E.k] = 1; }",
    ] {
        assert!(run_time(src), "{src}");
        assert!(!has(&scan(src), &static_key("Buffer"), "zzz"), "{src}");
    }
    for src in [
        "const k = 'byteLength'; function put() { Buffer[k] = 1; }",
        "function a() { const k = 'zzz'; } const k = 'byteLength'; Buffer[k] = 1;",
        "enum E { k = 'byteLength' } function put(k: any) { Buffer[E.k] = 1; }",
    ] {
        assert!(writes_buffer(src) && !run_time(src), "{src}");
        assert!(!has(&scan(src), &static_key("Buffer"), "zzz"), "{src}");
    }
}

#[test]
fn a_helper_parameter_is_the_declaration_not_the_name() {
    let helper = |body: &str| {
        has(
            &scan(&format!(
                "import fs from \"node:fs\"; function swap(a: any, o: any) {{ {body} }} swap(1, fs);"
            )),
            "node:fs",
            "existsSync",
        )
    };
    assert!(helper("{ const o = a.x; } o.existsSync = 1;"));
    assert!(helper("{ const p = a.x; } const p = o; p.existsSync = 1;"));
    assert!(helper("const g = (o: any) => 1; o.existsSync = 1;"));
    assert!(!helper("{ const o: any = {}; o.existsSync = 1; }"));
}

#[test]
fn a_fresh_object_of_the_name_does_not_make_the_global_fresh() {
    let fresh = "function f() { const Q: any = {}; Q.from = 1; }";
    let stored = |src: &str| has(&scan(src), stores::STORED, "from");
    assert!(!stored(fresh));
    assert!(stored(&format!("{fresh} Q.from = 1;")));
}

#[test]
fn a_write_through_an_alias_of_process_is_a_write_to_the_module() {
    let written = |src: &str| has(&scan(src), "node:process", "cwd");
    for src in [
        "const P: any = process; P.cwd = f;",
        "const P = process as any; P.cwd! = f;",
        "const P: any = globalThis.process; P.cwd = f;",
        "const P: any = process; delete P.cwd;",
        "const P: any = process; Object.defineProperty(P, 'cwd', { value: f });",
        "const P: any = process; function put(P: any) { P.x = 1; } P.cwd = f;",
        "import proc from \"node:process\"; const P: any = process; P.cwd = f; proc.cwd();",
    ] {
        assert!(written(src), "{src}");
    }
    for src in [
        "const process: any = Buffer; process.cwd = f;",
        "const P: any = process; function put(P: any) { P.cwd = f; }",
    ] {
        assert!(!written(src), "{src}");
    }
}
