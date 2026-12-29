//! What the scans read of a TypeScript module: its code, not its types.

use super::*;

fn scan(src: &str) -> PatchedBuiltins {
    let mut cache = perry_diagnostics::SourceCache::new();
    let parsed = perry_parser::parse_typescript_with_cache(src, "test.ts", &mut cache)
        .unwrap_or_else(|e| panic!("{src}: {e:?}"));
    let mut out = PatchedBuiltins::new();
    scan_module(&parsed.module, &mut out);
    out
}

/// `typed` is `erased` with types in it: the scans see one program.
fn same(typed: &str, erased: &str) {
    let (typed_set, erased_set) = (scan(typed), scan(erased));
    assert_eq!(typed_set, erased_set, "{typed}");
    assert_eq!(typed_set.digest(), erased_set.digest(), "{typed}");
}

/// The scans take `code` for what it is: it changes what they find in `rest`.
fn read(code: &str, rest: &str) {
    assert_ne!(scan(&format!("{code}\n{rest}")), scan(rest), "{code}");
}

/// Names the scans react to: a free holder, a namespace, dynamic code, and
/// a member that writes.
const NAMES: &[&str] = &["q", "Buffer", "Math", "Function", "eval", "globalThis"];

#[test]
fn a_declared_type_is_no_code() {
    for n in NAMES {
        for typed in [
            format!("type T = {{ {n}: number }};"),
            format!("type T = {{ [{n}.a]: number }};"),
            format!("type T = {n};"),
            format!("type T<{n}> = {n}[];"),
            format!("type T = typeof {n};"),
            format!("type T = typeof {n}.a;"),
            format!("type T = import('m').{n};"),
            format!("type T = ({n}: any) => void;"),
            format!("interface T {{ {n}: number; {n}(): void; [{n}: string]: any }}"),
            format!("interface T extends {n} {{ [{n}.a]: number }}"),
            format!("export type T = {n};"),
            format!("export interface T extends {n} {{}}"),
            format!("export default interface T extends {n} {{}}"),
            format!("import type {{ {n} as A }} from 'm';"),
            "import type * as T from 'm';".to_string(),
            format!("export type {{ {n} as A }} from 'm';"),
        ] {
            same(&typed, "");
        }
        same(
            &format!("import {{ type {n} as A, b }} from 'm';"),
            "import { b } from 'm';",
        );
        same(
            &format!("export {{ type {n} as A, b }} from 'm';"),
            "export { b } from 'm';",
        );
    }
}

#[test]
fn a_type_on_code_is_no_code() {
    for n in NAMES {
        for (typed, erased) in [
            (format!("let x: {n};"), "let x;"),
            (format!("let x: typeof {n} = 1;"), "let x = 1;"),
            (
                format!("function f<{n}>(a: {n}, b?: typeof {n}): {n} {{ return a; }}"),
                "function f(a, b) { return a; }",
            ),
            (
                format!("function f(this: {n}, a: any) {{ a.k = 1; }}"),
                "function f(a) { a.k = 1; }",
            ),
            (
                format!("const f = (a: {n}): a is {n} => a;"),
                "const f = (a) => a;",
            ),
            (format!("new C<{n}>(a);"), "new C(a);"),
            (format!("f<{n}>(a);"), "f(a);"),
            (format!("f<typeof {n}>;"), "f;"),
            (format!("f<{n}>`a`;"), "f`a`;"),
            (
                format!("class C<{n}> implements {n}, I<{n}> {{}}"),
                "class C {}",
            ),
            (
                format!("class C extends B<{n}> {{}}"),
                "class C extends B {}",
            ),
            (
                format!("class C {{ [{n}: string]: any; a: {n} = 1; m(b: {n}): {n} {{}} }}"),
                "class C { a = 1; m(b) {} }",
            ),
            (format!("x = a as {n};"), "x = a;"),
            (format!("x = <{n}>a;"), "x = a;"),
            (format!("x = a satisfies {n};"), "x = a;"),
            (
                format!("try {{}} catch (e: {n}) {{}}"),
                "try {} catch (e) {}",
            ),
        ] {
            same(&typed, erased);
        }
    }
}

#[test]
fn the_operand_of_a_type_operator_is_code() {
    for wrap in [
        "(X as T)",
        "(<T>X)",
        "X!",
        "(X satisfies T)",
        "(X as const)",
    ] {
        // Handed on, stored into, stored to.
        let on = |x: &str| wrap.replace('X', x);
        same(&format!("f({});", on("Buffer")), "f(Buffer);");
        same(&format!("{}.a = 1;", on("Buffer")), "Buffer.a = 1;");
        same(&format!("{}.a = 1;", on("Math")), "Math.a = 1;");
        same(
            &format!("Object.assign({}, o);", on("Math")),
            "Object.assign(Math, o);",
        );
        same(
            &format!("f({});", on("(Math.max = g)")),
            "f((Math.max = g));",
        );
        read(&format!("f({});", on("Buffer")), "");
    }
    // A target in parentheses is more than the plain name to the scans.
    same("(Buffer as any) = 1;", "(Buffer) = 1;");
}

#[test]
fn arguments_beside_type_arguments_are_code() {
    same("new C<T>(Buffer);", "new C(Buffer);");
    same("f<T>(Buffer);", "f(Buffer);");
    same("f<T>(Math.max = g);", "f(Math.max = g);");
    read("new C<T>(Buffer);", "new C();");
    read("f<T>(Math);", "");
}

#[test]
fn code_in_typescript_syntax_is_read() {
    let store = "Math.max = g";
    for code in [
        // The class a class extends is an expression.
        format!("class C extends mix({store})<T> {{}}"),
        format!("@dec({store}) class C {{}}"),
        format!("class C {{ @dec({store}) a: T; }}"),
        format!("class C {{ @dec({store}) m() {{}} }}"),
        format!("class C {{ m(@dec({store}) a: T) {{}} }}"),
        format!("class C {{ constructor(private a: T = ({store})) {{}} }}"),
        format!("class C {{ [({store})]: T = 1; }}"),
        format!("class C {{ [({store})]() {{}} }}"),
        format!("class C {{ static {{ {store}; }} }}"),
        format!("enum E {{ A = ({store}) }}"),
        format!("namespace N {{ {store}; }}"),
        format!("namespace N.M {{ export const a = ({store}); }}"),
        format!("export namespace N {{ export function f() {{ {store}; }} }}"),
        format!("export = ({store});"),
    ] {
        assert!(
            scan(&code).contains(&("Math".to_string(), "max".to_string())),
            "{code}"
        );
    }
    // A parameter property is a parameter.
    same(
        "class C { constructor(private Buffer: T) { Buffer.a = 1; } }",
        "class C { constructor(Buffer) { Buffer.a = 1; } }",
    );
    // `typeof` in an expression reads the global, and in a type nothing.
    same("let x: typeof Math.max; f(Math);", "let x; f(Math);");
}

/// `this` is a type in the parameter list, so the calls of a helper name its
/// other parameters by their places without it.
#[test]
fn a_helper_with_a_typed_this_is_followed() {
    let set = scan(
        "import * as fs from 'node:fs';
         function swap(this: any, o: any, k: string) { o[k] = () => 1; }
         swap(fs, 'existsSync');",
    );
    assert!(set.iter().any(|(_, m)| m == "existsSync"), "{set:?}");
}

const AMBIENT: &[&str] = &[
    "declare const X: any;",
    "declare let X: any;",
    "declare var X: any;",
    "declare const a: any, X: any;",
    "declare function X(a: any): any;",
    "declare class X { static a: any; }",
    "declare enum X { A }",
    "declare const enum X { A = 'a' }",
    "declare namespace X { const a: any; }",
    "declare module X { const a: any; }",
    "namespace X { export type A = any; }",
    "namespace X { export namespace B { interface A {} } }",
    "declare global { const X: any; }",
    "declare global { interface Window {} var X: any; namespace X {} }",
    "declare module 'm' { const X: any; export default X; }",
    "import type X from 'm';",
    "import type * as X from 'm';",
    "import type { X } from 'm';",
    "import type { a as X } from 'm';",
    "import { type X } from 'm';",
    "import type X = require('m');",
    "type X = any;",
    "interface X {}",
    "function f(X: any): void; function f() {}",
    "function g() { declare const X: any; }",
];

/// An ambient declaration makes no binding: the name stays the global one.
#[test]
fn an_ambient_declaration_shadows_no_global() {
    for ambient in AMBIENT {
        let ambient = ambient.replace('X', "Buffer");
        for store in [
            "Buffer.byteLength = f;",
            "(Buffer as any).byteLength = f;",
            "const B: any = Buffer; B.byteLength = f;",
            "globalThis.Buffer.byteLength = f;",
        ] {
            let set = scan(&format!("{ambient}\n{store}"));
            assert!(
                static_written_in(&set, "Buffer", "byteLength"),
                "{ambient} {store}: {set:?}"
            );
            assert!(!static_written_in(&set, "Buffer", "from"), "{ambient}");
        }
        for store in ["globalThis.Buffer = f;", "Buffer = f;"] {
            let set = scan(&format!("{ambient}\n{store}"));
            assert!(global_written_in(&set, "Buffer"), "{ambient} {store}");
        }
    }
}

/// A real binding of the name still shadows the global, also beside an
/// ambient one.
#[test]
fn a_real_binding_beside_an_ambient_one_shadows() {
    for ambient in [
        "",
        "declare const Buffer: any;",
        "declare global { var Buffer: any; }",
    ] {
        for local in [
            "function h() { const Buffer: any = {}; Buffer.byteLength = f; }",
            "function h(Buffer: any) { Buffer.byteLength = f; }",
            "{ class Buffer { static byteLength: any; } Buffer.byteLength = f; }",
            "{ let Buffer: any; Buffer = {}; Buffer.byteLength = f; }",
            "namespace N { export const Buffer: any = {}; Buffer.byteLength = f; }",
            "namespace Buffer { export let byteLength: any; } Buffer.byteLength = f;",
            "enum Buffer { byteLength } (Buffer as any).byteLength = f;",
        ] {
            let set = scan(&format!("{ambient}\n{local}"));
            assert!(
                !static_written_in(&set, "Buffer", "byteLength"),
                "{ambient} {local}: {set:?}"
            );
        }
    }
}

/// `declare const process: any` binds no other value to the name.
#[test]
fn an_ambient_process_is_the_global_one() {
    same(
        "declare const process: any; (globalThis as any).process = process;",
        "globalThis.process = process;",
    );
    read("let process: any;", "globalThis.process = process;");
}

/// The value of an ambient enum or constant is the host's, not its text here.
#[test]
fn an_ambient_constant_is_no_known_key() {
    let key = |src: &str| scan(src).contains(&(static_key("Math"), RUN_TIME_KEY.into()));
    for (known, ambient, bare) in [
        (
            "enum E { A = 'max' } Math[E.A] = f;",
            "declare enum E { A = 'max' } Math[E.A] = f;",
            "Math[E.A] = f;",
        ),
        (
            "namespace N { const k = 'max'; Math[k] = f; }",
            "declare namespace N { const k = 'max'; } Math[k] = f;",
            "Math[k] = f;",
        ),
    ] {
        assert!(!key(known), "{known}");
        assert!(key(ambient), "{ambient}");
        same(ambient, bare);
    }
}

/// The compile-time constants keep their declared binding.
#[test]
fn a_compile_time_constant_is_bound() {
    let set = scan("declare const __platform__: number; f(__platform__);");
    assert!(!set.contains(&(STATIC_ESCAPED.into(), "__platform__".into())));
}

#[test]
fn an_overload_or_abstract_member_is_no_code() {
    same(
        "class C { constructor(Buffer: T); constructor() {} [Math.a](): T; [Math.a]() {} }",
        "class C { constructor() {} [Math.a]() {} }",
    );
    same(
        "abstract class C { abstract [Math.a]: T; declare b: T; abstract m(Buffer: T): void; }",
        "class C {}",
    );
}

/// Bodies of a namespace that TypeScript makes no object for.
const TYPE_BODIES: &[&str] = &[
    "",
    "type T = 1;",
    "export type T = number;",
    "export interface I {}",
    "namespace M { type T = 1; }",
    "export namespace M { export type T = 1; }",
    "export namespace M.K { export type T = 1; }",
    "declare namespace M { type T = 1; }",
    "import a = q.c;",
    "import type a = q.c;",
    "import a = q.c; export type T = a;",
];

/// Bodies it makes one for.
const VALUE_BODIES: &[&str] = &[
    "export const a = 1;",
    "f();",
    "enum E { A }",
    "export const enum E { A }",
    "namespace M { export const a = 1; }",
    "export import a = q.c;",
    "export import type a = q.c;",
    "namespace M { export import a = q.c; }",
    "type T = 1; export const a = 1;",
    "export declare const a: number;",
    "declare function g(): void;",
    "declare class C {}",
    "declare enum E { A }",
    "declare namespace M { const a: number; }",
];

#[test]
fn a_namespace_of_types_is_no_declaration() {
    let writes = |src: &str| static_written_in(&scan(src), "Buffer", "byteLength");
    let store = "Buffer.byteLength = f;";
    for body in TYPE_BODIES {
        for head in [
            "namespace Buffer",
            "export namespace Buffer",
            "namespace Buffer.B",
        ] {
            let src = format!("{head} {{ {body} }}");
            assert!(writes(&format!("{src} {store}")), "{src}");
            assert!(writes(&format!("{store} {src}")), "{src}");
        }
    }
    for body in VALUE_BODIES {
        for head in [
            "namespace Buffer",
            "export namespace Buffer",
            "namespace Buffer.B",
        ] {
            let src = format!("{head} {{ {body} }}");
            assert!(!writes(&format!("{src} {store}")), "{src}");
        }
    }
    // The block with code declares the name, whichever comes first.
    let (types, code) = (
        "namespace Buffer { export type T = 1; }",
        "namespace Buffer { export const a = 1; }",
    );
    assert!(!writes(&format!("{types} {code} {store}")));
    assert!(!writes(&format!("{code} {types} {store}")));
    assert!(writes(&format!("{types} {types} {store}")));
}
