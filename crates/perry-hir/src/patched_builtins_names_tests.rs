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
            format!(
                "function f() {{ const B: any = Buffer; B.byteLength = 1; }} function g() {{ {other} }}"
            ),
            format!(
                "function g() {{ {other} }} function f() {{ const B: any = Buffer; B.byteLength = 1; }}"
            ),
            format!("{other} function f() {{ const B: any = Buffer; B.byteLength = 1; }}"),
            format!(
                "{other} function f() {{ const {{ Buffer: B }} = globalThis; B.byteLength = 1; }}"
            ),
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
            format!(
                "function f() {{ const {name}: any = Buffer; Object.assign({name}, {{ byteLength: 1 }}); }}"
            ),
            format!(
                "const k = 'byteLength'; function f() {{ const {name}: any = Buffer; {name}[k] = 1; }}"
            ),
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

/// Does the program see `swap(1, fs)` replace `fs.existsSync`?
fn helper_writes(helper: &str) -> bool {
    let src = format!("import fs from \"node:fs\"; {helper} swap(1, fs);");
    has(&scan(&src), "node:fs", "existsSync")
}

#[test]
fn a_var_of_a_parameters_name_is_the_parameter() {
    for body in [
        "var o: any; o.existsSync = 1;",
        "o.existsSync = 1; var o: any;",
        "if (a) { for (var o: any; ; ) {} } o.existsSync = 1;",
        "for (var o of a) {} o.existsSync = 1;",
        "var { o } = a; o.existsSync = 1;",
        "try {} catch { var [o]: any = a; } o.existsSync = 1;",
        "var o: any; const p = o; p.existsSync = 1;",
        "var o: any; { let o: any = 1; } o.existsSync = 1;",
    ] {
        for helper in [
            format!("function swap(a: any, o: any) {{ {body} }}"),
            format!("function swap(a: any, o: any, d: any = 1) {{ {body} }}"),
            format!("function swap(a: any, o: any, d: any = () => o) {{ {body} }}"),
            format!("function swap(a: any, o: any = {{}}) {{ {body} }}"),
            format!("const swap = (a: any, o: any) => {{ {body} }};"),
        ] {
            assert!(helper_writes(&helper), "{helper}");
        }
    }
    // Another value from the start, and a name of an inner function.
    for body in [
        "function o() {} o.existsSync = 1;",
        "var o: any; function o() {} o.existsSync = 1;",
        "(() => { var o: any = {}; o.existsSync = 1; })();",
    ] {
        let helper = format!("function swap(a: any, o: any) {{ {body} }}");
        assert!(!helper_writes(&helper), "{helper}");
    }
    is_bound(&[
        "function f($: any) { var $: any; REF }",
        "function f($: any, a: any = (() => { REF })()) { var $: any; }",
    ]);
    let src = "function f(B: any) { var B: any = Buffer; B.byteLength = 1; }";
    assert!(writes_buffer(src));
}

#[test]
fn a_function_in_a_block_leaves_the_parameter_of_its_name() {
    for params in ["a, o", "a, o, d = 1"] {
        let src = sloppy(&format!(
            "const fs = require(\"node:fs\"); function swap({params}) {{ {{ function o() {{}} }} o.existsSync = 1; }} swap(1, fs);"
        ));
        assert!(has(&scan(&src), "node:fs", "existsSync"), "{src}");
    }
    is_bound(&[&sloppy("function f($) { { function $() {} } REF }")]);
}

#[test]
fn an_exported_name_is_seen_in_every_block_of_the_namespace() {
    for (one, other) in [
        (
            "namespace N { export const B: any = Buffer; }",
            "namespace N { B.byteLength = 1; }",
        ),
        (
            "export namespace N { export let B: any = Buffer; }",
            "export namespace N { function f() { B.byteLength = 1; } }",
        ),
        (
            "namespace N { export const { Buffer: B } = globalThis; }",
            "namespace N { B.byteLength = 1; }",
        ),
        (
            "namespace A.C { export const B: any = Buffer; }",
            "namespace A.C { B.byteLength = 1; }",
        ),
        (
            "namespace A.C { export const B: any = Buffer; }",
            "namespace A { export namespace C { B.byteLength = 1; } }",
        ),
        (
            "namespace A { export const B: any = Buffer; }",
            "namespace A.C { B.byteLength = 1; }",
        ),
    ] {
        for src in [format!("{one} {other}"), format!("{other} {one}")] {
            assert!(writes_buffer(&src), "{src}");
        }
        let src = format!("const B: any = URL; {one} {other}");
        assert!(writes_buffer(&src), "{src}");
    }
    is_bound(&[
        "namespace N { export const $: any = 1; } namespace N { REF }",
        "namespace N { REF export const b = 1; } namespace N { export class $ {} }",
        "namespace N { export function $() {} } namespace N { REF }",
        "namespace N { export enum $ { A } } namespace N { REF }",
        "namespace N { export namespace $ { export const a = 1; } } namespace N { REF }",
        "namespace N { export const [a, $]: any = x; } namespace N { REF }",
    ]);
    is_global(&[
        "namespace N { const $: any = 1; export const a = $; } namespace N { REF }",
        "namespace N { export const $: any = 1; } namespace M { REF }",
        "namespace N { export const $: any = 1; } REF",
        "namespace N { export const a = () => { const $: any = 1; }; } namespace N { REF }",
        "namespace N { export declare const $: any; } namespace N { REF }",
        "namespace N { namespace M { export const $: any = 1; } } namespace N { export namespace M { REF } }",
    ]);
    // A type or a value, which `m.c` decides.
    is_unknown(&["import m from 'm'; namespace N { export import $ = m.c; } namespace N { REF }"]);
}

#[test]
fn a_member_is_a_name_in_every_declaration_of_the_enum() {
    let run_time = |src: &str| has(&scan(src), &static_key("Buffer"), RUN_TIME_KEY);
    for enums in [
        "enum K { A = 'byteLength', B = A }",
        "enum K { A = 'byteLength' } enum K { B = A }",
        "enum K { 'A' = 'byteLength' } enum K { B = `${A}` }",
        "enum K { A = 'byte' } enum K { B = A + 'Length' }",
        "namespace N { export enum K { A = 'byteLength' } } namespace N { export enum K { B = A } }",
    ] {
        for outer in ["", "const A = 'zzz';"] {
            let key = match enums.starts_with("namespace") {
                true => "namespace N { Buffer[K.B] = 1; }",
                false => "Buffer[K.B] = 1;",
            };
            let src = format!("{outer} {enums} {key}");
            assert!(writes_buffer(&src) && !run_time(&src), "{src}");
            assert!(!has(&scan(&src), &static_key("Buffer"), "zzz"), "{src}");
        }
    }
    // The value of `A` is not known where `B` takes it.
    for enums in [
        "enum K { A = f(), B = A }",
        "enum K { B = A, A = 'byteLength' }",
        "enum K { B = A } enum K { A = 'byteLength' }",
    ] {
        let src = format!("const A = 'zzz'; {enums} Buffer[K.B] = 1;");
        assert!(run_time(&src), "{src}");
    }
    let src = "const A = 'byteLength'; enum L { A = 'zzz' } enum K { B = A } Buffer[K.B] = 1;";
    assert!(writes_buffer(src));
}

#[test]
fn a_namespace_of_types_hides_nothing() {
    is_global(&[
        "namespace $ { export type T = number; } REF",
        "namespace $ { interface I { a: number } export type T = I; } REF",
        "namespace $ {} REF",
        "namespace $.A { export type T = number; } REF",
        "namespace N { export namespace $ { export type T = number; } } namespace N { REF }",
    ]);
    // TypeScript makes an object for one with an ambient value.
    is_bound(&["namespace $ { export declare const a: number; } REF"]);
}

#[test]
fn a_name_of_many_functions_is_told_apart() {
    let bound: String = (0..3000)
        .map(|i| format!("function f{i}(B: any) {{ return (e: any) => e + B; }}"))
        .collect();
    let src = format!("{bound} function g() {{ const B: any = Buffer; B.byteLength = 1; }}");
    assert!(writes_buffer(&src));
    let src = format!("{bound} function g(B: any) {{ B.byteLength = 1; }}");
    assert!(!writes_buffer(&src));
}

#[test]
fn a_name_without_a_position_may_be_the_global() {
    let mut cache = perry_diagnostics::SourceCache::new();
    let src = "const Buffer = 1;";
    let parsed = perry_parser::parse_typescript_with_cache(src, "test.ts", &mut cache).unwrap();
    let names = Names::of(&parsed.module, false);
    for name in ["Buffer", "URL"] {
        let id = ast::Ident::new_no_ctxt(name.into(), swc_common::DUMMY_SP);
        assert!(names.may_be_global(&id), "{name}");
        assert!(!names.is_global(&id), "{name}");
        assert!(names.binding(&id).is_none(), "{name}");
    }
}

fn hands_on(src: &str, holder: &str) -> bool {
    has(&scan(src), STATIC_ESCAPED, holder)
}

#[test]
fn an_alias_the_scan_does_not_follow_is_handed_on() {
    for src in [
        "const A: any = Buffer; const B: any = A;",
        "const A: any = globalThis.Buffer; let B: any = A as any;",
        "const { Buffer: A } = globalThis; const B: any = A;",
        "const g: any = globalThis; const B: any = g.Buffer; const C = B;",
        "var B: any = Buffer; var B: any = URL;",
        "var B: any = Buffer; var B: any = Math;",
        "var B: any = Buffer; var B: any = Array.prototype;",
        "var B: any = Buffer; var B: any = globalThis;",
        "var B: any = Buffer; var B: any = require('fs');",
        "var { Buffer: B } = globalThis; var B: any = URL;",
    ] {
        assert!(hands_on(src, "Buffer"), "{src}");
    }
    assert!(hands_on(
        "var P: any = process; var P: any = require('fs');",
        "process"
    ));
    assert!(hands_on(
        "const g = globalThis; const h = g;",
        GLOBAL_HOLDER
    ));
    for src in [
        "const B: any = Buffer; B.byteLength = 1;",
        "const B: any = globalThis.Buffer; B.byteLength = 1;",
        "const { Buffer: B } = globalThis; B.byteLength = 1;",
        "const B: any = globalThis.console; B.log = 1;",
        "const P: any = process; P.cwd = 1;",
        "import proc from 'node:process'; const P: any = process; P.cwd = 1;",
        "const g: any = globalThis; const B: any = Buffer; g.Buffer.byteLength = 1;",
        "const A: any = Buffer; function f() { const A = 1; const B = A; }",
    ] {
        for holder in ["Buffer", "console", "process", GLOBAL_HOLDER] {
            assert!(!hands_on(src, holder), "{src}");
        }
    }
}

#[test]
fn an_exported_alias_is_handed_on() {
    for src in [
        "export const B: any = Buffer;",
        "export let a = 1, B: any = globalThis.Buffer;",
        "export const { Buffer: B } = globalThis;",
        "const B: any = Buffer; export { B };",
        "const B: any = Buffer; export { B as default };",
        "const B: any = Buffer; export default B;",
        "namespace N { export const B: any = Buffer; }",
        "export namespace N.M { export const B: any = Buffer; }",
    ] {
        assert!(hands_on(src, "Buffer"), "{src}");
    }
    assert!(hands_on("export const g = globalThis;", GLOBAL_HOLDER));
    assert!(hands_on(
        "const g = globalThis; export { g };",
        GLOBAL_HOLDER
    ));
    for src in [
        "export const f = () => { const B: any = Buffer; B.byteLength = 1; };",
        "export function f() { const B: any = Buffer; B.byteLength = 1; }",
        "const B: any = Buffer; export { B } from 'm';",
        "const B: any = Buffer; export type { B };",
        "const B: any = Buffer; export const a = B.length;",
        "namespace N { const B: any = Buffer; }",
    ] {
        assert!(!hands_on(src, "Buffer"), "{src}");
    }
}

/// `import B = X` is the `var B = X` the lowering makes of it.
#[test]
fn an_import_alias_is_followed() {
    for src in [
        "import B = Buffer; B.byteLength = 1;",
        "import B = globalThis.Buffer; B.byteLength = 1;",
        "import B = Buffer; (B as any).byteLength = 1;",
        "B.byteLength = 1; import B = Buffer;",
        "import B = Buffer; function f() { B.byteLength = 1; }",
        "import g = globalThis; g.Buffer.byteLength = 1;",
        "namespace N { import B = Buffer; B.byteLength = 1; }",
    ] {
        assert!(writes_buffer(src), "{src}");
        assert!(!hands_on(src, "Buffer"), "{src}");
    }
    for src in [
        "import B = Buffer; function f(B: any) { B.byteLength = 1; }",
        "import type B = Buffer; B.byteLength = 1;",
        "import * as M from 'm'; import B = M.Buffer; B.byteLength = 1;",
        "import B = require('m'); B.byteLength = 1;",
    ] {
        assert!(!writes_buffer(src), "{src}");
        assert!(!hands_on(src, "Buffer"), "{src}");
    }
}

/// Each reader of values takes the alias for that `var`.
#[test]
fn an_import_alias_is_the_var_it_declares() {
    for (alias, var, rest) in [
        ("import M = Math;", "var M = Math;", "M.abs = f;"),
        (
            "import P = Array.prototype;",
            "var P = Array.prototype;",
            "P.at = f;",
        ),
        (
            "import g = globalThis;",
            "var g = globalThis;",
            "g.parseInt = f;",
        ),
        ("import g = globalThis;", "var g = globalThis;", "g[k] = f;"),
        (
            "import d = Object.defineProperty;",
            "var d = Object.defineProperty;",
            "d(Buffer, 'a', v);",
        ),
        ("import p = process;", "var p = process;", "p.cwd = f;"),
        (
            "import B = Buffer; import C = B;",
            "var B = Buffer; var C = B;",
            "C.byteLength = f;",
        ),
        (
            "export import B = Buffer;",
            "export var B = Buffer;",
            "B.byteLength = f;",
        ),
        (
            "export import g = globalThis;",
            "export var g = globalThis;",
            "",
        ),
    ] {
        let (a, v) = (
            scan(&format!("{alias} {rest}")),
            scan(&format!("{var} {rest}")),
        );
        // The name may also be a global one, so the alias can only have more.
        let missing: Vec<_> = v.iter().filter(|e| !a.contains(e)).collect();
        assert!(missing.is_empty(), "{alias} {rest}: {missing:?}");
        assert!(
            v.static_unresolved.iter().all(|m| named_anywhere(&a, m)),
            "{alias} {rest}"
        );
        assert_ne!(a, scan(rest), "{alias} {rest}");
    }
    assert!(hands_on(
        "import B = Buffer; import C = B; C.byteLength = 1;",
        "Buffer"
    ));
    assert!(hands_on("export import B = Buffer;", "Buffer"));
    assert!(hands_on("import B = Buffer; export { B };", "Buffer"));
}

/// A member of a node module, under a name of its own.
#[test]
fn an_import_alias_of_a_node_namespace_is_followed() {
    let writes = |src: &str| {
        let set = scan(src);
        set.iter()
            .any(|(ns, member)| ns.starts_with("node:path") && member.ends_with("join"))
    };
    let import = "import * as path from 'node:path';";
    assert!(writes(&format!(
        "{import} const p: any = path.posix; p.join = f;"
    )));
    assert!(writes(&format!(
        "{import} import p = path.posix; p.join = f;"
    )));
    assert!(!writes(&format!(
        "{import} import type p = path.posix; p.join = f;"
    )));
}
