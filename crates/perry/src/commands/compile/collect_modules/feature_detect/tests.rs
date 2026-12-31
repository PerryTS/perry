use super::{
    debug_hir_uses_bun_serve, debug_hir_uses_get_builtin_module, debug_hir_uses_regex,
    debug_hir_uses_string_normalization, debug_hir_uses_web_compression_stream,
    debug_hir_uses_zlib_brotli, debug_hir_uses_zlib_zstd, imports_fs_promises_glob,
};
use perry_hir::{Import, ImportSpecifier, Module, ModuleKind};

#[test]
fn regex_gate_detects_static_and_dynamic_path_matches_glob() {
    assert!(debug_hir_uses_regex(
        r#"PathWin32 { method: MatchesGlob, args: [] }"#
    ));
    assert!(debug_hir_uses_regex(
        r#"NativeMethodCall { module: String("path.win32"), method: String("matchesGlob"), args: [] }"#
    ));
    assert!(debug_hir_uses_regex(
        r#"NativeMethodCall { module: "bun", method: "Glob", args: [] }"#
    ));
}

#[test]
fn bun_serve_gate_detects_only_the_serve_call() {
    // Verbatim from `--print-hir` of `Bun.serve({ .. })` (#16579): such a
    // program is a node:http program for the install hooks.
    assert!(debug_hir_uses_bun_serve(
        r#"NativeMethodCall { module: "bun", class_name: None, object: None, method: "serve", args: [] }"#
    ));
    assert!(!debug_hir_uses_bun_serve(
        r#"NativeMethodCall { module: "bun", class_name: None, object: None, method: "file", args: [] }"#
    ));
}

#[test]
fn zlib_codec_gates_detect_static_and_dynamic_tokens() {
    // Direct native-table lowering.
    assert!(debug_hir_uses_zlib_brotli(
        r#"NativeMethodCall { module: "zlib", method: "brotliCompressSync", args: [] }"#
    ));
    // Factory + constants spellings.
    assert!(debug_hir_uses_zlib_brotli(
        r#"NativeMethodCall { module: "zlib", method: "createBrotliDecompress" }"#
    ));
    assert!(debug_hir_uses_zlib_brotli(
        r#"PropertyGet { property: "BROTLI_PARAM_QUALITY" }"#
    ));
    assert!(debug_hir_uses_zlib_zstd(
        r#"NativeMethodCall { module: "zlib", method: "zstdCompressSync" }"#
    ));
    assert!(debug_hir_uses_zlib_zstd(
        r#"NativeMethodCall { module: "zlib", method: "createZstdCompress" }"#
    ));
    assert!(debug_hir_uses_zlib_zstd(
        r#"PropertyGet { property: "ZSTD_c_compressionLevel" }"#
    ));
    // A gzip-only program keeps both codec gates off — that's the size win.
    let gzip_only =
        r#"NativeMethodCall { module: "zlib", method: "gzipSync" } method: "gunzipSync""#;
    assert!(!debug_hir_uses_zlib_brotli(gzip_only));
    assert!(!debug_hir_uses_zlib_zstd(gzip_only));
}

#[test]
fn web_compression_stream_gate_keys_on_the_constructor_not_the_format() {
    // Strings taken verbatim from `--print-hir` dumps, not guessed.
    // A runtime format: the literal "brotli" appears nowhere, which is
    // exactly what a zlib-style `contains("rotli")` detector would miss.
    let runtime_format = r#"New { class_name: "CompressionStream", args: [LocalGet(0)], type_args: [], byte_offset: 50, cap_args_appended: 0 }"#;
    assert!(!debug_hir_uses_zlib_brotli(runtime_format));
    assert!(debug_hir_uses_web_compression_stream(runtime_format));
    // DecompressionStream is checked on its own: its `c` is lowercase.
    assert!(debug_hir_uses_web_compression_stream(
        r#"New { class_name: "DecompressionStream", args: [String("deflate")] }"#
    ));
    // An alias lowers to a property read on globalThis.
    assert!(debug_hir_uses_web_compression_stream(
        r#"PropertyGet { object: GlobalGet(0), property: "CompressionStream", byte_offset: 0 }"#
    ));
    // A fetch-only program reads a response body but never names either
    // constructor — that is the ~820 KB encoder this gate keeps out.
    let fetch_only = r#"Call { callee: GlobalGet(3) } PropertyGet { property: "text" } PropertyGet { property: "body" }"#;
    assert!(!debug_hir_uses_web_compression_stream(fetch_only));
}

#[test]
fn get_builtin_module_gate_detects_direct_and_extracted_calls() {
    assert!(debug_hir_uses_get_builtin_module(
        r#"NativeMethodCall { module: "process", method: "getBuiltinModule" }"#
    ));
    assert!(debug_hir_uses_get_builtin_module(
        r#"PropertyGet { property: "getBuiltinModule" }"#
    ));
    assert!(!debug_hir_uses_get_builtin_module(
        r#"NativeMethodCall { module: "process", method: "cwd" }"#
    ));
}

#[test]
fn a_computed_key_of_process_may_load_any_builtin() {
    for (source, loads) in [
        (
            "const k = [\"a\"].join(); (process as any)[k](\"x\");",
            true,
        ),
        (
            "export const f = (k: string) => () => [(process as any)[k]];",
            true,
        ),
        ("console.log((process as any)[\"pid\"]);", false),
        (
            "const o: any = {}; export const f = (k: string) => o[k];",
            false,
        ),
    ] {
        let ctx = detect_for_source(source);
        assert_eq!(ctx.uses_get_builtin_module, loads, "{source}");
        assert_eq!(ctx.loads_builtins_by_value, loads, "{source}");
    }
}

#[test]
fn a_kept_result_follows_a_computed_key_of_process() {
    let passes: std::sync::Arc<crate::commands::compile::pass_results::KeptPasses> =
        Default::default();
    let path = std::path::PathBuf::from("/tmp/feature-detect/entry.ts");
    for (key, loads) in [("k", true), ("\"pid\"", false), ("k", true)] {
        let source = format!("const k = [\"a\"].join(); console.log((process as any)[{key}]);");
        let ast = perry_parser::parse_typescript(&source, "entry.ts").expect("parse");
        let module =
            perry_hir::lower_module(&ast, "entry", &path.to_string_lossy()).expect("lower");
        let mut ctx =
            crate::commands::compile::CompilationContext::new(std::path::PathBuf::from("/tmp"));
        ctx.pass_results = Some(passes.clone());
        ctx.native_modules.insert(path.clone(), module);
        super::detect_program_optional_feature_usage(&mut ctx).expect("detect");
        assert_eq!(ctx.uses_get_builtin_module, loads, "{source}");
        assert_eq!(ctx.loads_builtins_by_value, loads, "{source}");
        assert_eq!(ctx.native_module_imports.contains("events"), loads);
    }
}

#[test]
fn string_normalization_gate_covers_normalize_and_locale_compare() {
    assert!(debug_hir_uses_string_normalization(
        r#"PropertyGet { property: "normalize" }"#
    ));
    assert!(debug_hir_uses_string_normalization(
        r#"StringMethod { method: "localeCompare" }"#
    ));
    assert!(debug_hir_uses_string_normalization(
        r#"PropertyGet { property: "Collator" }"#
    ));
    assert!(!debug_hir_uses_string_normalization(
        r#"StringMethod { method: "toLowerCase" }"#
    ));
}

#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn global_math_gate_needs_the_namespace_not_its_name() {
    for source in [
        "const cos = Math.cos; console.log(cos(0));",
        "const m = Math; console.log(m.max(1, 2));",
        "const { imul } = Math; console.log(imul(2, 3));",
        "console.log(Object.keys(Math).length);",
        "console.log((globalThis as any)[\"Math\"].PI);",
        "class C { f() { return Math.f16round; } } console.log(new C().f());",
    ] {
        assert!(detect_for_source(source).uses_global_math, "{source}");
    }
    for source in [
        "console.log(\"Math\");",
        "const name: string = process.argv[2] ?? \"world\"; console.log(`Hello, ${name}!`);",
        "console.log(Math.max(1, 2), Math.cos(0), Math.PI);",
    ] {
        assert!(!detect_for_source(source).uses_global_math, "{source}");
    }
}

#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn native_browser_fetch_family_selects_no_stdlib() {
    for source in [
        "export const F = globalThis.fetch;",
        "export function f(u: string) { return fetch(u); }",
        "export function h() { return new Headers(); }",
        "class C { static make() { return class extends C { r() { return new Response(\"x\"); } }; } } export { C };",
    ] {
        let ast = perry_parser::parse_typescript(source, "entry.ts").expect("parse");
        let hir =
            perry_hir::lower_module(&ast, "entry", "/tmp/feature-detect/entry.ts").expect("lower");
        // Perry's realm (the node/native targets): the fetch family is
        // perry-stdlib's `web-fetch`.
        let perry = detect_for_source(source);
        assert!(perry.uses_fetch && perry.needs_stdlib, "{source}");
        // The native-browser target: the same uses are the host realm's.
        let mut ctx =
            crate::commands::compile::CompilationContext::new(std::path::PathBuf::from("/tmp"));
        ctx.native_browser_code_type = Some(perry_hir::BrowserCodeType::Module);
        super::detect_optional_feature_usage(&mut ctx, &hir);
        assert!(!ctx.uses_fetch && !ctx.needs_stdlib, "{source}");
    }
}

/// A name of the fetch surface that the program binds, a type it declares and
/// a member `fetch` of its own objects select no perry-stdlib; the globals do.
#[test]
fn names_of_the_fetch_surface_select_stdlib_only_as_globals() {
    let selects_stdlib =
        |ctx: crate::commands::compile::CompilationContext| ctx.uses_fetch || ctx.needs_stdlib;
    let selects = |source: &&str| selects_stdlib(detect_for_source(source));
    let selected: Vec<&str> = [
        "class Headers { n = 1 } export const h = new Headers();",
        "import { Headers } from './headers.ts'; export const h = new Headers();",
        "import { Response } from './m.ts'; export const r = new Response('x');",
        "import { Response } from './m.ts'; export function f(x: unknown) { return x instanceof Response; }",
        "import { Request } from './m.ts'; export class R extends Request {}",
        "import { Response } from './m.ts'; export const r = Response.json(1);",
        "import { Response } from './m.ts'; const r = Response.json(1); export { r };",
        "import { Blob, File, FormData } from './m.ts'; export const v = [new Blob([]), new File([], 'a'), new FormData()];",
        "import type { Response } from './m.ts'; export function f(r: Response) { return r.status; }",
        "import type { Response } from './m.ts'; export interface Net { fetch(input: string): Promise<Response>; }",
        "export function f(hal: { net: { fetch(u: string): Promise<unknown> } }) { return hal.net.fetch('u'); }",
        "export const net = { fetch(u: string) { return u; } }; net.fetch('x');",
        "export class Net { fetch(u: string) { return u; } again() { return this.fetch('x'); } }",
        "import { Headers as H } from './m.ts'; export const h = new H();",
        "import { Headers } from 'node-fetch'; export const h = new Headers();",
        "import fetch, { Request as R } from 'node-fetch'; export const r = new R('u');",
        "const fetch = (u: string) => u; export const r = fetch('u');",
        "export function f(Headers: new () => object) { return new Headers(); }",
    ]
    .into_iter()
    .filter(selects)
    .collect();
    let mut missed: Vec<&str> = [
        "fetch('u');",
        "export const f = fetch;",
        "globalThis.fetch('u');",
        "export const h = new Headers();",
        "export function f(x: unknown) { return x instanceof Response; }",
        "export class R extends Request {}",
        "import type { Response } from './m.ts'; export const r = new Response('x');",
        "import { Headers } from './m.ts'; export const h = new globalThis.Headers();",
        "import { Headers } from './m.ts'; const g = globalThis; export const h = new g.Headers();",
        "import { fetch } from 'undici'; fetch('u');",
        "import { Response } from 'undici'; export const r = new Response('x');",
        "declare class Response { constructor(b: string); } export const r = new Response('x');",
        "declare function fetch(u: string): Promise<unknown>; fetch('u');",
        "interface Response { extra: string } export const r = new Response('x');",
        "declare namespace Response { const a: number; } export const r = new Response('x');",
        "declare namespace Response { const a: number; } export function f(x: unknown) { return x instanceof Response; }",
        "namespace Response { export type A = string; } export const r = new Response('x');",
        "declare global { interface Response { extra: string } } export const r = new Response('x');",
        "import H = Headers; export const h = new H();",
        "import { type Response, helper } from './m.ts'; helper(); export const r = new Response('x');",
        "export function make() { class Headers { n = 1 } return new Headers(); } export const h = new Headers();",
        "export function g() { function fetch() {} fetch(); } fetch('u');",
        "export function g(Response: any) { return new Response(); } export const r = new Response('x');",
        "export const h = new frames.Headers();",
        "export const f = Function('return this')().fetch;",
        "export const f = new Function('u', 'return fetch(u)');",
        "const F=fetch;F('u');",
        "const{fetch:f}=globalThis;f('u');",
        "const H=Headers,h=new H;export{h};",
        "var a=globalThis,b=new a.Request('u');export{b};",
        "export const r = (0, fetch)('u');",
        "export const r = Reflect.construct(Response, []);",
        "typeof fetch === 'function' && fetch('u');",
        "export const v = [new Blob([]), new File([], 'a'), new FormData()];",
        "import { Headers } from './m.ts'; export const h = new global.Headers();",
        "export class Net { fetch(u: string) { return global.fetch(u); } }",
        "export const net = { fetch(u: string) { return self.fetch(u); } };",
    ]
    .into_iter()
    .filter(|source| !selects(source))
    .collect();
    let commonjs = "const { Headers } = require('undici'); module.exports = new Headers();";
    if !selects_stdlib(detect_for_commonjs(commonjs)) {
        missed.push(commonjs);
    }
    assert!(
        selected.is_empty() && missed.is_empty(),
        "selected: {selected:#?}\nmissed: {missed:#?}"
    );
}

/// A native-browser program reads every global from the host realm:
/// `new Blob()`, `x instanceof File`, `BroadcastChannel`, `crypto` and the
/// Web Streams constructors select no perry-stdlib feature.
#[test]
fn native_browser_globals_select_no_stdlib() {
    for source in [
        "export function b(d: string) { return new Blob([d]); }",
        "export function f(x: unknown) { return x instanceof Blob || x instanceof File; }",
        "export const c = new BroadcastChannel(\"x\");",
        "export function u() { return crypto.randomUUID(); }",
        "export function z() { return new CompressionStream(\"gzip\"); }",
    ] {
        let ast = perry_parser::parse_typescript(source, "entry.ts").expect("parse");
        let hir =
            perry_hir::lower_module(&ast, "entry", "/tmp/feature-detect/entry.ts").expect("lower");
        let mut ctx =
            crate::commands::compile::CompilationContext::new(std::path::PathBuf::from("/tmp"));
        ctx.native_browser_code_type = Some(perry_hir::BrowserCodeType::Module);
        super::detect_optional_feature_usage(&mut ctx, &hir);
        assert!(
            !ctx.uses_fetch && !ctx.uses_global_webfetch && !ctx.needs_stdlib,
            "{source}"
        );
    }
}

pub(super) fn detect_for_source(source: &str) -> crate::commands::compile::CompilationContext {
    detect_for_file(source, "entry.ts")
}

/// A CommonJS module, wrapped as a compile wraps it.
fn detect_for_commonjs(source: &str) -> crate::commands::compile::CompilationContext {
    let path = std::path::Path::new("/tmp/feature-detect/entry.cjs");
    let wrapped = crate::commands::compile::cjs_wrap::wrap_commonjs(source, path);
    detect_for_file(&wrapped, "entry.cjs")
}

fn detect_for_file(source: &str, file: &str) -> crate::commands::compile::CompilationContext {
    let ast = perry_parser::parse_typescript(source, file).expect("parse");
    let hir = perry_hir::lower_module(&ast, "entry", &format!("/tmp/feature-detect/{file}"))
        .expect("lower");
    let mut ctx =
        crate::commands::compile::CompilationContext::new(std::path::PathBuf::from("/tmp"));
    ctx.realm_reach = perry_hir::realm_reach::scan(&ast, perry_codegen::realm_manifest::REALM);
    super::detect_optional_feature_usage(&mut ctx, &hir);
    ctx
}

#[test]
fn cluster_forks_link_child_stdio() {
    for source in [
        "import * as cluster from 'node:cluster'; cluster.fork();",
        "import { fork } from 'cluster'; fork();",
        "require('node:cluster').fork();",
    ] {
        assert!(detect_for_source(source).uses_child_process, "{source}");
    }
    assert!(!detect_for_source("import type { Worker } from 'node:cluster';").uses_child_process);
}

/// Every way to reach a library member of the global `crypto` object links
/// perry-stdlib's crypto; a program that only wants random bytes does not.
#[test]
fn each_form_of_the_global_crypto_object_selects_crypto() {
    for source in [
        "const c = crypto; c.randomUUID();",
        "const { subtle } = crypto; subtle.digest(\"SHA-256\", new Uint8Array(1));",
        "const { subtle } = globalThis.crypto; subtle.digest(\"SHA-256\", new Uint8Array(1));",
        "const c = globalThis.crypto; export const f = () => c.subtle;",
        "const c = (globalThis as any)[\"crypto\"]; c.randomUUID();",
        "const { crypto: c } = globalThis; c.randomUUID();",
        "const g: any = globalThis; g.crypto.randomUUID();",
        "export class A { id() { const { subtle } = globalThis.crypto; return subtle; } }",
        "export class A { s = crypto.subtle; }",
        "export class A { static s = globalThis.crypto; id() { return A.s.randomUUID(); } }",
        "const c: any = globalThis.crypto; const k = \"subtle\"; console.log(c[k]);",
    ] {
        let ctx = detect_for_source(source);
        assert!(ctx.uses_crypto_builtins && ctx.needs_stdlib, "{source}");
    }
    for source in [
        "const o = { crypto: 1 }; console.log(o.crypto);",
        "const g: any = globalThis; console.log(g.process);",
        "const crypto = { subtle: 1 }; console.log(crypto.subtle);",
        "console.log(\"crypto\", typeof globalThis);",
        "const c = typeof globalThis === \"object\" ? globalThis.crypto : null;\n\
         export const r = () => c!.getRandomValues(new Uint8Array(8));",
    ] {
        assert!(!detect_for_source(source).uses_crypto_builtins, "{source}");
    }
}

/// The read and the member may be in different modules, in either order.
#[test]
fn global_crypto_and_its_member_are_found_across_modules() {
    let read = "export const c: any = globalThis.crypto;";
    let member = "import { c } from \"./c\"; export const s = c.subtle;";
    for order in [[read, member], [member, read]] {
        let mut ctx =
            crate::commands::compile::CompilationContext::new(std::path::PathBuf::from("/tmp"));
        for (source, both) in order.into_iter().zip([false, true]) {
            let ast = perry_parser::parse_typescript(source, "entry.ts").expect("parse");
            let hir = perry_hir::lower_module(&ast, "entry", "/tmp/feature-detect/entry.ts")
                .expect("lower");
            super::detect_optional_feature_usage(&mut ctx, &hir);
            assert_eq!(ctx.uses_crypto_builtins, both, "{source}");
        }
    }
}

/// `memory.buffer` is an ArrayBuffer the program never names.
#[test]
fn a_webassembly_memory_selects_typed_arrays() {
    for source in [
        "console.log(new WebAssembly.Memory({ initial: 1 }).buffer.byteLength);",
        "WebAssembly.instantiate(bytes).then((r) => console.log(r.instance.exports));",
    ] {
        assert!(detect_for_source(source).uses_typedarray, "{source}");
    }
}

/// A `createRequire` specifier selects the byte group as its import does: the
/// module's results are Buffers the program never names.
#[test]
fn a_create_require_of_a_byte_module_selects_typed_arrays() {
    let with = |specifier: &str| {
        detect_for_source(&format!(
            "import {{ createRequire }} from \"node:module\";\n\
             const req = createRequire(import.meta.url);\n\
             console.log(String(req(\"{specifier}\").execSync(\"true\")));"
        ))
        .uses_typedarray
    };
    assert!(with("child_process"));
    assert!(with("node:child_process"));
    assert!(!with("path"));
}

/// `fs` is runtime-only, so no import list names it, yet its Stats hold Dates.
#[test]
fn a_module_whose_results_hold_dates_selects_date() {
    let dates = |source: &str| detect_for_source(source).uses_date;
    for source in [
        "import { statSync } from \"node:fs\"; console.log(statSync(\"/\").mtime);",
        "import { stat } from \"fs/promises\"; stat(\"/\").then((s) => console.log(s));",
        "import { deserialize } from \"node:v8\"; export const d = (b: any) => deserialize(b);",
        "import { createRequire } from \"node:module\";\n\
         console.log(createRequire(import.meta.url)(\"node:fs\").statSync(\"/\"));",
    ] {
        assert!(dates(source), "{source}");
    }
    for source in [
        "import type { Stats } from \"node:fs\"; export const f = (s: Stats) => s.size;",
        "import { join } from \"node:path\"; console.log(join(\"a\", \"b\"));",
    ] {
        assert!(!dates(source), "{source}");
    }
}

/// Each row hands out an object of a class its source never names; without the
/// feature that class is missing at run time.
#[test]
fn a_native_result_selects_the_feature_of_its_class() {
    let events = "perry-runtime/event-target";
    let date = "perry-runtime/date";
    let web_streams = "stream/web";
    for (source, wanted) in [
        (
            "import { createServer } from \"node:http\"; createServer((q: any) => q.signal);",
            events,
        ),
        (
            "import * as https from \"https\"; https.get(\"https://x\");",
            events,
        ),
        (
            "import { createSecureServer } from \"node:http2\"; createSecureServer({});",
            events,
        ),
        ("export * as http from \"node:http\";", events),
        ("export * from \"node:http2\";", events),
        ("export * as crypto from \"node:crypto\";", events),
        (
            "import * as util from \"node:util\"; util.transferableAbortController();",
            events,
        ),
        (
            "import { lstatSync } from \"node:fs\"; lstatSync(\"/\").ctime;",
            date,
        ),
        ("export * as fs from \"node:fs\";", date),
        ("export * from \"fs/promises\";", date),
        (
            "import { deserialize } from \"node:v8\"; deserialize(null as any);",
            date,
        ),
        (
            "import { Readable } from \"node:stream\"; Readable.toWeb(null as any);",
            web_streams,
        ),
        (
            "import { Duplex } from \"node:stream\"; const { toWeb } = Duplex; toWeb;",
            web_streams,
        ),
        (
            "import { openAsBlob } from \"node:fs\"; openAsBlob(\"/\");",
            web_streams,
        ),
    ] {
        let ast = perry_parser::parse_typescript(source, "entry.ts").expect("parse");
        let hir =
            perry_hir::lower_module(&ast, "entry", "/tmp/feature-detect/entry.ts").expect("lower");
        let mut ctx = detect_for_source(source);
        // The walk over the module graph records these.
        for import in &hir.imports {
            if perry_hir::requires_stdlib(&import.source) {
                let bare = import.source.trim_start_matches("node:");
                ctx.native_module_imports.insert(bare.to_string());
            }
        }
        let mut selected = crate::commands::compile::optimized_libs::auto_optimized_cross_features(
            &ctx,
            &Default::default(),
            &[],
        );
        selected.extend(ctx.native_module_imports.iter().cloned());
        assert!(selected.iter().any(|f| f == wanted), "{wanted}: {source}");
    }
}

/// The controller comes from a call that names neither class.
#[test]
fn transferable_abort_controller_selects_the_event_classes() {
    let events = |source: &str| detect_for_source(source).uses_event_target;
    assert!(events(
        "import { transferableAbortController as make } from \"node:util\"; make().abort();"
    ));
    assert!(events(
        "import * as util from \"node:util\"; util.transferableAbortController().abort();"
    ));
    assert!(!events(
        "import { inspect } from \"node:util\"; inspect({});"
    ));
}

#[test]
fn promise_producers_without_a_promise_token_are_detected() {
    let computed =
        detect_for_source(r#"const a: any = Array; a[["from", "Async"].join("")]({ length: 0 });"#);
    assert!(computed.uses_computed_member_keys);
    assert!(detect_for_source("new AsyncDisposableStack().disposeAsync();").uses_promises);
    assert!(
        detect_for_source(r#"import { setTimeout as wait } from "node:timers/promises"; wait(1);"#)
            .uses_promises
    );
    assert!(
        detect_for_source(r#"import { finished } from "stream/promises"; finished(null as any);"#)
            .uses_promises
    );
    assert!(
        !detect_for_source(r#"import { setTimeout } from "node:timers"; setTimeout(() => {}, 1);"#)
            .uses_promises
    );
}

#[test]
fn iterator_objects_are_detected() {
    for source in [
        "[1].values().map((x) => x);",
        "new Map([[1, 2]]).keys();",
        "const e = [1].entries();",
        "const i = [1][Symbol.iterator]();",
        "function* g() { yield 1; } g().take(1);",
        r#"for (const m of "a".matchAll(/a/g)) { console.log(m); }"#,
        "Iterator.from([1]).toArray();",
        "new URLSearchParams(\"a=1\").values();",
    ] {
        assert!(detect_for_source(source).uses_iterators, "{source}");
    }
    assert!(
        !detect_for_source("console.log([1, 2].map((x) => x * 2).filter((x) => x > 2));")
            .uses_iterators
    );
}

#[test]
fn dynamic_string_method_names_are_detected() {
    // Every name the runtime's string dispatch answers, except `toString`
    // and `valueOf`, which `String.prototype` answers by itself.
    let names = "at charAt charCodeAt codePointAt slice match matchAll search concat \
            indexOf includes lastIndexOf startsWith endsWith toUpperCase toLowerCase trim \
            trimStart trimLeft trimEnd trimRight substring substr toLocaleLowerCase \
            toLocaleUpperCase repeat split replace replaceAll padStart padEnd normalize \
            localeCompare isWellFormed toWellFormed big blink bold fixed italics small \
            strike sub sup anchor link fontcolor fontsize";
    for name in names.split_whitespace() {
        for source in [
            format!("function f(s: any) {{ return s.{name}(1); }} f('a');"),
            format!("function f(s: any) {{ return s?.{name}(); }} f('a');"),
            format!("function f(s: any) {{ const m = s.{name}; return m; }} f('a');"),
        ] {
            assert!(detect_for_source(&source).uses_string_methods, "{source}");
        }
    }
    assert!(
        detect_for_source("function f(s: any) { return s[Symbol.iterator](); } f('a');")
            .uses_iterators
    );
    assert!(
        detect_for_source("Object.getOwnPropertyDescriptors(String.prototype);")
            .uses_string_methods
    );
    assert!(
        !detect_for_source(
            "let n = 1; console.log(`Count: ${n}`, n.toString(), [n].map((x) => x));"
        )
        .uses_string_methods
    );
}

#[test]
fn reads_of_the_object_constructor_are_detected() {
    for source in [
        "const O = Object; O.keys({});",
        "const { keys } = Object; keys({});",
        "[{}].map(Object.keys);",
        "class A extends Object {} (A as any).keys({});",
        "(({}) as any).constructor.keys({});",
        "const { constructor: C } = {} as any; C.keys({});",
        "(Object as any).keys = () => []; Object.keys({});",
        "Object.keys({}).concat((Object as any)(1));",
    ] {
        assert!(detect_for_source(source).uses_object_statics, "{source}");
    }
    for source in [
        "console.log(Object.keys({ a: 1 }).length);",
        "console.log(Object.keys({ 'q\\\"}': 1 }).join(','), Object.values([1]));",
        "class P { x = 1; constructor() { this.x = 2; } } new P();",
    ] {
        assert!(!detect_for_source(source).uses_object_statics, "{source}");
    }
}

#[test]
fn collection_producers_are_detected() {
    for source in [
        "new Map();",
        "new Set([1]);",
        "new WeakMap();",
        "new WeakSet();",
        "const M = Map; new M();",
        "class C extends Set {} new C();",
        "Map.groupBy([1], (x) => x);",
        "Reflect.construct(Map, []);",
        "new WeakRef({});",
        "const W = WeakRef; new W({});",
        "new FinalizationRegistry(() => {});",
    ] {
        assert!(detect_for_source(source).uses_collections, "{source}");
    }
    assert!(!detect_for_source("console.log([1].flatMap((x) => [x]));").uses_collections);
}

#[test]
fn bigint_views_select_the_bigint_producer() {
    for source in [
        "const b = new BigUint64Array(new Float64Array([-4]).buffer)[0]; console.log(String(b));",
        "const b = new BigInt64Array(2)[0]; console.log(String(b));",
        "const b = BigUint64Array.from([]); console.log(b.length);",
        "const v = new DataView(new ArrayBuffer(8)); console.log(String(v.getBigUint64(0)));",
        "export const read = (raw: any) => typeof raw.readBigUInt64LE(0);",
        "import { hrtime } from 'node:process'; const k: any = process.argv[2]; console.log(typeof (hrtime as any)[k]());",
    ] {
        assert!(detect_for_source(source).uses_bigint, "{source}");
    }
    assert!(!detect_for_source("console.log(new Float64Array(2)[0]);").uses_bigint);
}

#[test]
fn a_console_read_of_the_global_object_is_no_read_of_another_global() {
    let guarded = "console.log(Math.cos(Number('1')));";
    let mut pairs = perry_hir::PatchedBuiltins::new();
    pairs.namespace_pairs = true;
    perry_hir::set_patched_builtins(std::sync::Arc::new(pairs));
    let ast = perry_parser::parse_typescript(guarded, "entry.ts").expect("parse");
    let hir = perry_hir::lower_module(&ast, "entry", "/tmp/feature-detect/entry.ts");
    let hir = format!("{:?}", hir.expect("lower").init);
    let guarded_uses_proxy = detect_for_source(guarded).uses_proxy;
    perry_hir::clear_patched_builtins();
    assert!(hir.contains("GlobalThisExpr"), "{hir}");
    assert!(!guarded_uses_proxy, "{hir}");
    for other in [
        "console.log(globalThis.self);",
        "const g = globalThis; console.log(g);",
        "console.log((globalThis as any)[String(process.argv[2])]);",
    ] {
        assert!(detect_for_source(other).uses_proxy, "{other}");
    }
}

#[test]
fn the_64_bit_integers_of_perry_native_select_the_bigint_producer() {
    for source in [
        r#"import { u64 } from "perry/native"; console.log(typeof u64(process.argv.length));"#,
        r#"import { i64 as Wide } from "perry/native"; console.log([1].map((n) => Wide(n)));"#,
        r#"import * as native from "perry/native"; console.log(native.u64(1));"#,
        r#"import type { pod, u64 } from "perry/native"; type E = pod<{ at: u64 }>; export function f(e: E) { return e.at; }"#,
    ] {
        assert!(detect_for_source(source).uses_bigint, "{source}");
    }
    let narrow = r#"import { u32 } from "perry/native"; console.log(u32(1));"#;
    assert!(!detect_for_source(narrow).uses_bigint);
}

#[test]
fn emitter_members_do_not_select_process_hooks() {
    for source in [
        r#"import { EventEmitter } from "events"; const e = new EventEmitter(); e.on("x", () => {}); e.emit("x");"#,
        r#"const e = { on() {}, emit() {} }; e.on(); e.emit();"#,
        r#"console.log("stdin", "on", "emit", "kill");"#,
        r#"console.log(process.argv[2], process.env.HOME, process.pid);"#,
        r#"const m = { exports: {} }; process.dlopen(m, "addon.node");"#,
    ] {
        assert!(!detect_for_source(source).uses_os, "{source}");
    }
}

#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn process_objects_and_operations_keep_process_hooks() {
    for source in [
        r#"process.on("beforeExit", () => {});"#,
        r#"const p = process; p.on("beforeExit", () => {});"#,
        r#"const p = process; p[process.argv[2]]("beforeExit", () => {});"#,
        r#"function subscribe(p: any) { p.on("beforeExit", () => {}); } subscribe(process);"#,
        r#"globalThis.process.on("beforeExit", () => {});"#,
        r#"const p = globalThis["process"]; p.on("beforeExit", () => {});"#,
        r#"import p from "node:process"; p.on("beforeExit", () => {});"#,
        r#"import { stdin } from "node:process"; console.log(stdin);"#,
        r#"const callback = () => { const p = process; p.on("beforeExit", () => {}); }; callback();"#,
        r#"class C { subscribe(p: any = process) { p.on("beforeExit", () => {}); } } new C().subscribe();"#,
        r#"console.log(process.stdin, process.stdout, process.stderr);"#,
        r#"const m = { exports: {} }; process.dlopen(m, String(process.stdin));"#,
    ] {
        assert!(detect_for_source(source).uses_os, "{source}");
    }
}

/// `process.report` is reached by a run-time key only through `process`
/// itself: `process[k]`, or `process` used as a value that any code may
/// index. An opaque key on another object in a module that names
/// `process` does not select the diagnostics.
#[test]
fn diagnostics_follow_process_read_by_a_run_time_key() {
    use crate::commands::compile::dynamic_code::DynamicGroup;
    let reached = |source: &str| {
        detect_for_source(source)
            .reached_by_run_time_key
            .contains(&DynamicGroup::Diagnostics)
    };
    for source in [
        "const o: any = { a: 1 }; const k = process.argv[2] ?? \"a\"; console.log(o[k], process.env.HOME, process.platform);",
        "const a: any = [1, 2]; const k: any = process.argv[2]; process.stdout.write(String(a[k]));",
        "function pick(o: any, k: string) { return o[k]; } console.log(pick({ x: 1 }, process.argv[2] ?? \"x\"), process.cwd());",
    ] {
        assert!(!reached(source), "{source}");
    }
    for source in [
        "const k = process.argv[2] ?? \"report\"; console.log(typeof (process as any)[k]);",
        "const p: any = process; const k = process.argv[2] ?? \"report\"; console.log(typeof p[k]);",
        "function pick(o: any, k: string) { return o[k]; } console.log(typeof pick(process, process.argv[2] ?? \"report\"));",
        "import * as proc from \"node:process\"; const k = proc.argv[2] ?? \"report\"; console.log(typeof (proc as any)[k]);",
    ] {
        assert!(reached(source), "{source}");
    }
}

/// `performance.now()` alone names only the clock. Any other use of
/// `performance` or `Performance` can observe or replace the object's
/// members, so it selects the perf_hooks family.
#[test]
fn performance_now_alone_needs_only_the_clock() {
    for source in [
        "console.log(performance.now() >= 0);",
        "const t0 = performance.now(); const f = () => performance.now() - t0; console.log(f() >= 0);",
        "function clock() { return performance.now(); } console.log(clock() >= 0);",
    ] {
        let ctx = detect_for_source(source);
        assert!(ctx.uses_performance_now, "{source}");
        assert!(!ctx.uses_perf_hooks, "{source}");
        assert!(!ctx.uses_thread_codec, "{source}");
    }
    for source in [
        "performance.now = () => 1; console.log(performance.now());",
        "Object.defineProperty(performance, \"now\", { value: () => 1 }); console.log(performance.now());",
        "const p = performance; console.log(p.now());",
        "console.log(performance.timeOrigin > 0, performance.now());",
        "performance.mark(\"a\"); console.log(performance.now());",
        "const clock = performance.now.bind(performance); console.log(clock());",
        "(Performance as any).prototype.now = () => 1; console.log(performance.now());",
        "console.log(performance.now(1));",
        "console.log((globalThis as any)[\"performance\"].now());",
    ] {
        assert!(detect_for_source(source).uses_perf_hooks, "{source}");
    }
}

/// `process.report` named statically selects the diagnostics; a binding
/// that is only called `report` does not.
#[test]
fn diagnostics_follow_process_report_not_a_binding_named_report() {
    for source in [
        "function readPixels(report: string) { return report.slice(1); } console.log(readPixels(\"x1\"), process.argv.length);",
        "const report = { rows: 1 }; console.log(report.rows, process.platform);",
    ] {
        assert!(!detect_for_source(source).uses_diagnostics, "{source}");
    }
    for source in [
        "console.log(typeof process.report.getReport);",
        "console.log(typeof process[\"report\"]);",
        "console.log(typeof (globalThis as any).process.report);",
        "import { report } from \"node:process\"; console.log(typeof report);",
        "import * as proc from \"process\"; console.log(typeof proc.report);",
        "const p: any = process; console.log(typeof p.report);",
    ] {
        assert!(detect_for_source(source).uses_diagnostics, "{source}");
    }
}

/// The copy a pod parameter gets is made by the structured clone codec.
#[test]
fn a_pod_type_selects_the_clone_codec() {
    let source = "import { u32, type pod } from \"perry/native\"; type F = pod<{ n: u32 }>; \
                  function f(v: F) { v.n = u32(2); } const a: F = { n: u32(1) }; f(a);";
    assert!(detect_for_source(source).uses_thread_codec);
}

/// Every spelling through which an `uncaughtException` listener or capture
/// callback can be registered on `process`, and none for other programs.
#[test]
fn a_program_that_may_take_an_uncaught_error_is_detected() {
    for source in [
        "process.on(\"uncaughtException\", () => {});",
        "process.once(\"uncaughtExceptionMonitor\", () => {});",
        "process.setUncaughtExceptionCaptureCallback(() => {});",
        "const p: any = process; p.on(\"uncaughtException\", () => {});",
        "const name = \"uncaught\" + process.argv[2]; process.on(name as any, () => {});",
        "for (const name of process.argv) { process.addListener(name as any, () => {}); }",
        "function f(name: any) { return () => process.prependListener(name, () => {}); } f(1)();",
        "import proc from \"node:process\"; proc.once(proc.argv[2] as any, () => {});",
        "process?.on((process.argv[2] ?? \"uncaughtException\") as any, () => {});",
        "process.on?.(process.argv[2] as any, () => {});",
    ] {
        let ctx = detect_for_source(source);
        assert!(ctx.may_take_uncaught && ctx.uses_os, "{source}");
    }
    for source in [
        "console.log(1);",
        "process.on(\"exit\", () => console.log(process.argv[2]));",
        "import { EventEmitter } from \"node:events\"; const e = new EventEmitter(); e.on(process.argv[2], () => {});",
    ] {
        assert!(!detect_for_source(source).may_take_uncaught, "{source}");
    }
}

#[test]
fn web_transform_constructors_enable_dispatch_before_codegen() {
    for constructor in [
        "CompressionStream",
        "DecompressionStream",
        "TextEncoderStream",
        "TextDecoderStream",
    ] {
        let args = if constructor.contains("Compression") || constructor.contains("Decompression") {
            "\"gzip\""
        } else {
            ""
        };
        for source in [
            format!("const stream = new {constructor}({args});"),
            format!("function make() {{ return new {constructor}({args}); }}"),
            format!("class C {{ make() {{ return new {constructor}({args}); }} }}"),
            format!("const Factory = {constructor}; const stream = new Factory({args});"),
        ] {
            let ctx = detect_for_source(&source);
            assert!(
                ctx.needs_stdlib,
                "dispatcher initialization missing: {source}"
            );
            assert!(
                ctx.native_module_imports.contains("stream/web"),
                "stream feature missing: {source}"
            );
        }
    }
    let control = detect_for_source("class C { make() { return {}; } }");
    assert!(!control.needs_stdlib);
    assert!(!control.native_module_imports.contains("stream/web"));
}

/// #11121: `@redis/client`'s `static parseURL` is the only URL use in its
/// module. A token that exists only inside a class body must still enable
/// the gates, or the dynamic `new ns.URL(u)` dispatcher arm is compiled out.
#[test]
fn url_use_only_inside_a_class_body_enables_the_url_gates() {
    let ctx = detect_for_source(
        r#"
const node_url_1 = require("node:url");
class C {
  static parseURL(url: string) {
    return new node_url_1.URL(url).hostname;
  }
}
"#,
    );
    assert!(ctx.uses_global_url, "global-url must be enabled");
    assert!(ctx.uses_url, "url-engine must be enabled");

    let control = detect_for_source("class C { static f(x: number) { return x + 1; } }\n");
    assert!(!control.uses_global_url && !control.uses_url);
}

/// #11560: `pathToFileURL(p)` returns a WHATWG URL whose `href` is a
/// `URL.prototype` accessor, populated only under `global-url`. A program
/// that reaches URLs only through a `node:url` factory used to leave the
/// feature off, so `pathToFileURL(p).href` read `undefined` and every
/// `import(pathToFileURL(p).href, { with: { type } })` failed.
#[test]
fn node_url_factory_enables_the_global_url_members() {
    for source in [
        "import { pathToFileURL } from \"node:url\";\nconsole.log(pathToFileURL(\"/tmp/x\").href);\n",
        "import * as url from \"url\";\nconsole.log(url.pathToFileURL(\"/tmp/x\").href);\n",
        "const url = require(\"node:url\");\nconsole.log(url.pathToFileURL(\"/tmp/x\").href);\n",
    ] {
        let ctx = detect_for_source(source);
        assert!(ctx.uses_global_url, "global-url must be enabled: {source}");
        assert!(ctx.uses_url, "url-engine must be enabled: {source}");
    }
}

#[test]
fn url_engine_gate_covers_value_form_and_dynamic_require() {
    use super::debug_hir_uses_url_engine as uses;
    assert!(uses(
        r#"PropertyGet { object: LocalGet(25), property: "URL" }"#
    ));
    assert!(uses(r#"PropertyGet { property: "URLSearchParams" }"#));
    assert!(uses(
        r#"Call { callee: LocalGet(6), args: [String("node:url")] }"#
    ));
    assert!(uses(
        r#"Call { callee: LocalGet(6), args: [String("url")] }"#
    ));
    assert!(uses(
        r#"NativeMethodCall { module: "url", method: "fileURLToPath" }"#
    ));
    assert!(!uses(
        r#"Let { name: "baseUrl", init: Some(String("https://x")) }"#
    ));
}

#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn intl_display_names_and_segmenter_gates_cover_computed_keys() {
    for source in [
        "const k = 'DisplayNames'; console.log(new (Intl as any)[k](['en'], { type: 'region' }).of('US'));\n",
        "const C = Reflect.get(Intl, 'DisplayNames'); console.log(new C(['en'], { type: 'region' }).of('US'));\n",
        "const { DisplayNames } = Intl; console.log(new DisplayNames(['en'], { type: 'region' }).of('US'));\n",
        // Deliberate over-approximation: the name alone selects the data.
        "console.log('DisplayNames');\n",
        // The text of a dynamic-code body names it inside a longer string.
        "const l = process.argv[2]; console.log(new Function('return new Intl.DisplayNames([\"' + l + '\"], { type: \"region\" })')());\n",
    ] {
        assert!(
            detect_for_source(source).uses_intl_display_names,
            "{source}"
        );
    }
    let ctx = detect_for_source("const k = 'Segmenter'; console.log(typeof (Intl as any)[k]);\n");
    assert!(ctx.uses_intl_segmenter);
    for source in [
        "console.log('a'.localeCompare('b'));\n",
        "const { Collator } = Intl; console.log(new Collator('es').compare('a', 'b'));\n",
        "const k = 'Collator'; console.log(new (Intl as any)[k]('es').compare('a', 'b'));\n",
    ] {
        assert!(detect_for_source(source).uses_collation, "{source}");
    }
    let ctx = detect_for_source("console.log(new Intl.NumberFormat('en').format(1));\n");
    assert!(!ctx.uses_intl_display_names && !ctx.uses_intl_segmenter && !ctx.uses_collation);
    let ctx =
        detect_for_source("console.log(new Function('a', 'return a + ' + process.argv[2])(1));\n");
    assert!(!ctx.uses_intl_display_names);
}

/// Same corpus for every gate: a class-body-only use of another token-grep
/// gate must be found too.
#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn temporal_use_only_inside_a_class_body_enables_the_gate() {
    let ctx =
        detect_for_source("class C { get now() { return (Temporal as any).Now.instant(); } }\n");
    assert!(ctx.uses_temporal);
}

#[test]
fn fs_promises_glob_gate_uses_import_provenance() {
    let mut module = Module::new("entry.ts");
    module.imports.push(Import {
        source: "node:fs/promises".to_string(),
        specifiers: vec![ImportSpecifier::Named {
            imported: "glob".to_string(),
            local: "findFiles".to_string(),
        }],
        is_native: true,
        module_kind: ModuleKind::NativeCompiled,
        resolved_path: None,
        type_only: false,
        runtime_erased: false,
        is_dynamic: false,
        is_deferred: false,
        is_dynamic_target: false,
        is_deferred_require: false,
        is_adopted_require: false,
    });
    assert!(imports_fs_promises_glob(&module));

    module.imports[0].source = "./util".to_string();
    assert!(
        !imports_fs_promises_glob(&module),
        "an unrelated named glob import must not retain the regex engine"
    );
}
#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn json_format_keeps_namespace_selection_independent() {
    let format = detect_for_source(
        r#"
            class Printer { static print(pattern: string, value: any) {
                console.log(pattern, value);
            } }
            Printer.print(process.argv[2], {x: 1});
        "#,
    );
    assert!(format.uses_json_format);
    assert!(!format.uses_global_json);
    let direct = detect_for_source("console.log(JSON.stringify({x:1}));");
    assert!(direct.uses_json_format);
    assert!(!direct.uses_json_engine);
    assert!(!direct.uses_global_json);
    let namespace = detect_for_source("const j = JSON; console.log(j.stringify({x: 1}));");
    assert!(namespace.uses_global_json);
    let literal = detect_for_source("console.log(\"literal %j\");");
    assert!(!literal.uses_json_format && !literal.uses_global_json);
}
#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn json_parser_selection_covers_producers_and_excludes_serialization() {
    for source in [
        "JSON.stringify({x:1}, null, 2);",
        "JSON.stringify({x:1}, (key, value) => value);",
        "JSON.isRawJSON({});",
    ] {
        let ctx = detect_for_source(source);
        assert!(ctx.uses_json_format, "{source}");
        assert!(!ctx.uses_json_engine && !ctx.uses_global_json, "{source}");
    }
    for source in [
        "JSON.parse('[1]');",
        "JSON.rawJSON('1');",
        "__perry_require_json_disk(process.argv[2]);",
    ] {
        assert!(detect_for_source(source).uses_json_engine, "{source}");
    }
    for source in [
        "JSON[process.argv[2]]('[1]');",
        "const parse = JSON.parse; parse('[1]');",
        "const j = JSON; function f(key) { return j[key]('[1]'); }",
    ] {
        assert!(detect_for_source(source).uses_global_json, "{source}");
    }
}
/// A sloppy function referenced only as a `new` callee gets a fresh
/// `this`, so passing that `this` on does not hand out the global object.
#[test]
fn construct_only_sloppy_this_is_not_the_global() {
    for source in [
        "function Edge(cfg) { this.a = 1; cfg.add(this); } const e = new Edge({ add(o) { console.log(o); } }); console.log(e.a);",
        "function outer(cfg) { function Edge(c) { this.a = 1; c.add(this); } return new Edge(cfg); } console.log(outer({ add(o) { console.log(o); } }));",
        // A parameter that shares the name is another binding.
        "function Edge(cfg) { cfg.add(this); } function mk(Edge) { return Edge({ add() {} }); } new Edge({ add() {} }); mk(process.argv[2]);",
        "function Edge(cfg) { this.a = 1; cfg.add(this); } function mk(c) { return new Edge(c); } console.log(mk({ add() {} }), new Edge({ add() {} }));",
    ] {
        let ctx = detect_for_source(source);
        assert!(
            !ctx.uses_global_reflect && !ctx.uses_global_websocket,
            "{source}"
        );
    }
}
/// Every other way to reach the function leaves its
/// `this` free to be the global object.
#[test]
fn construct_only_sloppy_this_escapes_when_called_otherwise() {
    for source in [
        "function Edge(cfg) { cfg.add(this); } new Edge({ add() {} }); Edge({ add() {} });",
        "function Edge(cfg) { cfg.add(this); } new Edge({ add() {} }); Edge.call(undefined, { add() {} });",
        "function Edge(cfg) { cfg.add(this); } new Edge({ add() {} }); Edge.apply(undefined, [{ add() {} }]);",
        "function Edge(cfg) { cfg.add(this); } new Edge({ add() {} }); const b = Edge.bind(undefined); b({ add() {} });",
        "function Edge(cfg) { cfg.add(this); } new Edge({ add() {} }); module.exports = Edge;",
        "function Edge(cfg) { cfg.add(this); } new Edge({ add() {} }); [{ add() {} }].forEach(Edge);",
        "function Edge(cfg) { cfg.add(this); } new Edge({ add() {} }); const f = Edge; f({ add() {} });",
        "function Edge(cfg) { cfg.add(this); } new Edge({ add() {} }); const g = new Edge({ add() {} }).constructor; g({ add() {} });",
        "function Edge(cfg) { cfg.add(this); } const { \"constructor\": g } = new Edge({ add() {} }); g({ add() {} });",
        "function Edge(cfg) { cfg.add(this); } const { [\"constructor\"]: g } = new Edge({ add() {} }); g({ add() {} });",
        "function Edge(cfg) { cfg.add(this); } const g = Reflect.get(new Edge({ add() {} }), \"constructor\"); g({ add() {} });",
        "function Edge(cfg) { cfg.add(this); } const k = `constructor`; const g = new Edge({ add() {} })[k]; g({ add() {} });",
        "function Edge(cfg) { cfg.add(this); } new Edge({ add() {} }); console.log(eval('Edge')({ add() {} }));",
        "function plain() { return this; } console.log(plain()[process.argv[2]]);",
        "function plain() { return this.process.argv; } console.log(plain());",
        "function plain() { this.console.log('x'); } plain();",
        "function Edge(cfg) { cfg.add(this); } function mk() { { function Edge(c) { c.add(this); } } return Edge({ add() {} }); } mk();",
    ] {
        let ctx = detect_for_source(source);
        assert!(
            ctx.uses_global_reflect && ctx.uses_global_websocket,
            "{source}"
        );
    }
    // The global object itself, by key or as an argument.
    for source in [
        "console.log(globalThis[process.argv[2]]);",
        "function show(g) { console.log(g); } show(globalThis);",
    ] {
        let ctx = detect_for_source(source);
        assert!(
            ctx.uses_global_reflect && ctx.uses_global_websocket,
            "{source}"
        );
    }
}
#[test]
fn a_literal_global_name_through_an_escaped_global_object_is_a_static_use() {
    for source in [
        r#"const g = globalThis; consume(g); console.log(Reflect.get(globalThis, "Temporal"));"#,
        r#"const g = globalThis; consume(g); console.log(g["Temporal"]);"#,
    ] {
        let ctx = detect_for_source(source);
        assert!(ctx.uses_temporal, "{source}");
    }
    for (source, url, intl) in [
        (
            r#"consume(globalThis); console.log(Reflect.get(globalThis, "URL"));"#,
            true,
            false,
        ),
        (
            r#"consume(globalThis); console.log(Reflect.get(globalThis, "URLSearchParams"));"#,
            true,
            false,
        ),
        (
            r#"consume(globalThis); console.log(Reflect.get(globalThis, "Intl"));"#,
            false,
            true,
        ),
    ] {
        let ctx = detect_for_source(source);
        assert_eq!(
            (ctx.uses_url, ctx.uses_intl_namespace),
            (url, intl),
            "{source}"
        );
    }
    // A run-time key stays run-time reach.
    let ctx = detect_for_source(
        "consume(globalThis); console.log(Reflect.get(globalThis, process.argv[2]));",
    );
    assert!(!ctx.uses_temporal && ctx.global_object_escapes);
}

#[test]
fn a_global_object_escape_alone_is_not_a_static_ipc_use() {
    let ctx = detect_for_source("const host = globalThis; console.log(host[process.argv[2]]);");
    assert!(ctx.global_object_escapes && !ctx.uses_proc_ipc);
}

#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn escaped_globals_keep_json_namespace_available() {
    for source in [
        "const host = globalThis; const j = host[process.argv[2]]; console.log(j.stringify({x:1}));",
        "function host() { return this; } const j = host()[process.argv[2]]; console.log(j.stringify({x:1}));",
        "const host = function () { return this; }; console.log(host()[process.argv[2]]);",
    ] {
        let ctx = detect_for_source(source);
        assert!(ctx.uses_global_json, "{source}");
        // The reach the source never names is recorded apart from the
        // static uses, so `perry.dynamicCode.exclude` can leave it out.
        assert!(ctx.global_object_escapes, "{source}");
        // `uses_diagnostics` can still come from a computed member read
        // next to `process`; that one is a static signal.
        assert!(!ctx.uses_temporal, "{source}");
        assert!(!ctx.uses_intl_namespace && !ctx.uses_url, "{source}");
        // Every namespace and web member table is reachable by the key.
        for (on, name) in [
            (ctx.uses_global_math, "math"),
            (ctx.uses_global_reflect, "reflect"),
            (ctx.uses_global_atomics, "atomics"),
            (ctx.uses_global_url, "url"),
            (ctx.uses_global_text, "text"),
            (ctx.uses_global_websocket, "websocket"),
            (ctx.uses_global_webcrypto, "webcrypto"),
            (ctx.uses_global_webfetch, "webfetch"),
        ] {
            assert!(on, "{name}: {source}");
        }
    }
    let control = detect_for_source("console.log(globalThis.Math === Math);");
    assert!(!control.uses_global_reflect && !control.uses_global_websocket);
    assert!(
        detect_for_source(
            "const j = globalThis[process.argv[2]]; console.log(j.stringify({x:1}));"
        )
        .uses_global_json
    );
    assert!(!detect_for_source("const max = Math.max; console.log(max(1,2));").uses_global_json);
    let strict_receiver = detect_for_source(
        "class C { identity() { return this; } } console.log(new C().identity().constructor.name);",
    );
    assert!(!strict_receiver.uses_global_json);
}
#[test]
fn program_feature_detection_retains_imported_enum_producers() {
    use std::path::PathBuf;
    for producer_present in [false, true] {
        let consumer_path = "/tmp/a-consumer.ts";
        let producer_path = "/tmp/z-producer.ts";
        let ast = perry_parser::parse_typescript(
            "import { Priority } from './z-producer'; console.log(new Date(0).getTime()); function read(key: string) { return Priority[key]; }",
            consumer_path,
        ).unwrap();
        let mut consumer = perry_hir::lower_module(&ast, "consumer", consumer_path).unwrap();
        consumer
            .imports
            .iter_mut()
            .find(|i| i.source == "./z-producer")
            .unwrap()
            .resolved_path = Some(producer_path.into());
        let mut ctx = crate::commands::compile::CompilationContext::new(PathBuf::from("/tmp"));
        ctx.native_modules
            .insert(PathBuf::from(consumer_path), consumer);
        if producer_present {
            let ast = perry_parser::parse_typescript(
                "export enum Priority { Low = 0, High = 1 }",
                producer_path,
            )
            .unwrap();
            let producer = perry_hir::lower_module(&ast, "producer", producer_path).unwrap();
            ctx.native_modules
                .insert(PathBuf::from(producer_path), producer);
        }
        super::detect_program_optional_feature_usage(&mut ctx).unwrap();
        assert!(ctx.uses_date);
        assert_eq!(ctx.uses_computed_member_keys, !producer_present);
        assert_eq!(ctx.temporal_reached(), !producer_present);
        assert_eq!(
            ctx.native_modules.len(),
            if producer_present { 2 } else { 1 }
        );
    }
}

/// MATHC4: the runtime features selected through the pre-pick view plus
/// the re-scan of a module whose pick kept generic calls equal the
/// features of the final HIR, and no gate of the final HIR is missing, at both ends of the pick (every pair generic, every
/// pair intrinsic), on the namespace-verdict fixtures.
#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn mathc4_pair_features_equal_the_final_hir() {
    fn flags(ctx: &crate::commands::compile::CompilationContext) -> Vec<(&'static str, bool)> {
        vec![
            ("needs_wasm_runtime", ctx.needs_wasm_runtime),
            ("needs_ui", ctx.needs_ui),
            ("needs_plugins", ctx.needs_plugins),
            ("needs_stdlib", ctx.needs_stdlib),
            ("needs_geisterhand", ctx.needs_geisterhand),
            (
                "uses_data_url_dynamic_import",
                ctx.uses_data_url_dynamic_import,
            ),
            (
                "uses_dynamic_import_options",
                ctx.uses_dynamic_import_options,
            ),
            ("uses_fetch", ctx.uses_fetch),
            ("uses_crypto_builtins", ctx.uses_crypto_builtins),
            ("uses_zlib_brotli", ctx.uses_zlib_brotli),
            ("uses_zlib_zstd", ctx.uses_zlib_zstd),
            (
                "uses_web_compression_stream",
                ctx.uses_web_compression_stream,
            ),
            ("names_serve_member", ctx.names_serve_member),
            ("uses_regex", ctx.uses_regex),
            ("uses_temporal", ctx.uses_temporal),
            ("uses_event_emitter", ctx.uses_event_emitter),
            ("uses_url", ctx.uses_url),
            ("uses_string_normalize", ctx.uses_string_normalize),
            ("uses_collation", ctx.uses_collation),
            ("uses_intl_segmenter", ctx.uses_intl_segmenter),
            ("uses_intl_display_names", ctx.uses_intl_display_names),
            ("uses_intl_namespace", ctx.uses_intl_namespace),
            ("uses_global_math", ctx.uses_global_math),
            ("uses_global_json", ctx.uses_global_json),
            ("uses_json_format", ctx.uses_json_format),
            ("uses_json_engine", ctx.uses_json_engine),
            ("uses_computed_member_keys", ctx.uses_computed_member_keys),
            (
                "uses_date_computed_member_keys",
                ctx.uses_date_computed_member_keys,
            ),
            (
                "uses_file_handle_capability",
                ctx.uses_file_handle_capability,
            ),
            ("uses_bun_file_capability", ctx.uses_bun_file_capability),
            ("uses_turnloop", ctx.uses_turnloop),
            ("uses_bigint", ctx.uses_bigint),
            ("uses_proxy", ctx.uses_proxy),
            ("uses_global_reflect", ctx.uses_global_reflect),
            ("uses_global_atomics", ctx.uses_global_atomics),
            ("uses_global_url", ctx.uses_global_url),
            ("uses_global_text", ctx.uses_global_text),
            ("uses_global_websocket", ctx.uses_global_websocket),
            ("uses_global_webcrypto", ctx.uses_global_webcrypto),
            ("uses_global_webfetch", ctx.uses_global_webfetch),
            ("uses_proc_ipc", ctx.uses_proc_ipc),
            ("uses_intl_locale", ctx.uses_intl_locale),
            ("uses_intl_datetime", ctx.uses_intl_datetime),
            ("uses_diagnostics", ctx.uses_diagnostics),
            ("uses_dgram", ctx.uses_dgram),
            ("uses_child_process", ctx.uses_child_process),
            ("uses_node_test", ctx.uses_node_test),
            ("uses_get_builtin_module", ctx.uses_get_builtin_module),
            ("global_object_escapes", ctx.global_object_escapes),
            ("uses_upgrade_to_tls", ctx.uses_upgrade_to_tls),
            ("uses_dns", ctx.uses_dns),
            ("needs_thread", ctx.needs_thread),
        ]
    }
    fn imports(ctx: &crate::commands::compile::CompilationContext) -> Vec<String> {
        ctx.native_module_imports
            .iter()
            .map(|s| s.to_string())
            .collect()
    }
    let mut set = perry_hir::PatchedBuiltins::default();
    set.namespace_pairs = true;
    perry_hir::set_patched_builtins(std::sync::Arc::new(set));
    for source in [
        include_str!("../../../../../../../tests/parity/language/math/ns-verdict-k-after.ts"),
        include_str!("../../../../../../../tests/parity/language/math/ns-verdict-k-chain.ts"),
        include_str!("../../../../../../../tests/parity/language/math/ns-verdict-k-defprop.ts"),
        include_str!("../../../../../../../tests/parity/language/math/ns-verdict-k-globalkey.ts"),
        include_str!("../../../../../../../tests/parity/language/math/ns-verdict-k-global.ts"),
        include_str!("../../../../../../../tests/parity/language/math/ns-verdict-k-local.ts"),
        include_str!("../../../../../../../tests/parity/language/math/ns-verdict-k-nowrite.ts"),
        include_str!("../../../../../../../tests/parity/language/math/ns-verdict-r-alias.ts"),
        include_str!("../../../../../../../tests/parity/language/math/ns-verdict-r-assign.ts"),
        include_str!("../../../../../../../tests/parity/language/math/ns-verdict-r-computed.ts"),
        include_str!(
            "../../../../../../../tests/parity/language/math/ns-verdict-r-escape-alias.ts"
        ),
        include_str!("../../../../../../../tests/parity/language/math/ns-verdict-r-escape.ts"),
        "console.log(globalThis.JSON.parse(process.argv[2] ?? \"1\"), Reflect.ownKeys(new Proxy({}, {})), Math.cos(0));",
    ] {
        let ast = perry_parser::parse_typescript(source, "entry.ts").expect("parse");
        let lowered =
            perry_hir::lower_module(&ast, "entry", "/tmp/feature-detect/entry.ts").expect("lower");
        assert!(
            super::intrinsic_view(&lowered).is_some(),
            "no pair: {source}"
        );
        let path = std::path::PathBuf::from("/tmp/feature-detect/entry.ts");
        for all_generic in [true, false] {
            let mut ctx =
                crate::commands::compile::CompilationContext::new(std::path::PathBuf::from("/tmp"));
            ctx.native_modules.insert(path.clone(), lowered.clone());
            super::detect_program_optional_feature_usage(&mut ctx).unwrap();
            let module = ctx.native_modules.get_mut(&path).unwrap();
            let kept = if all_generic {
                perry_hir::namespace_pairs::pick_namespace_pair_arms(
                    module,
                    &Default::default(),
                    &Default::default(),
                    &Default::default(),
                    false,
                )
            } else {
                perry_hir::namespace_pairs::take_intrinsic_arms(module);
                0
            };
            assert_eq!(kept > 0, all_generic, "{source}");
            super::detect_kept_generic_calls(
                &mut ctx,
                &if kept > 0 { vec![path.clone()] } else { vec![] },
            )
            .unwrap();
            let mut fin =
                crate::commands::compile::CompilationContext::new(std::path::PathBuf::from("/tmp"));
            fin.native_modules
                .insert(path.clone(), ctx.native_modules[&path].clone());
            super::detect_program_optional_feature_usage(&mut fin).unwrap();
            // No gate the final HIR turns on is missing.
            let dropped: Vec<_> = flags(&ctx)
                .into_iter()
                .zip(flags(&fin))
                .filter(|(a, b)| b.1 && !a.1)
                .collect();
            assert!(
                dropped.is_empty(),
                "all_generic={all_generic}: {dropped:?}: {source}"
            );
            // The runtime features selected are those of the final HIR (a
            // gate the view adds, `uses_json_format` of an intrinsic
            // `JSON.stringify` kept generic, is subsumed by the JSON
            // namespace its generic call selects).
            let none = std::collections::BTreeSet::new();
            let runtime = |c: &crate::commands::compile::CompilationContext| {
                crate::commands::compile::optimized_libs::auto_optimized_cross_features(
                    c,
                    &none,
                    &[],
                )
            };
            assert_eq!(
                runtime(&ctx),
                runtime(&fin),
                "all_generic={all_generic}: {source}"
            );
            assert_eq!(
                imports(&ctx),
                imports(&fin),
                "all_generic={all_generic}: {source}"
            );
        }
    }
    perry_hir::set_patched_builtins(std::sync::Arc::new(perry_hir::PatchedBuiltins::default()));
}

#[test]
fn a_value_exported_from_bun_uses_bun() {
    for (source, uses) in [
        ("export * as runtime from \"bun\";", true),
        ("export * as sqlite from \"bun:sqlite\";", true),
        ("export * from \"bun\";", true),
        ("export { stringWidth } from \"bun\";", true),
        ("import * as bun from \"bun\"; export { bun };", true),
        ("export type * as runtime from \"bun\";", false),
        ("export type * from \"bun\";", false),
        ("export type { BunFile } from \"bun\";", false),
        ("export { type BunFile } from \"bun\";", false),
        ("export * as path from \"node:path\";", false),
        ("export const name = \"bun\";", false),
    ] {
        let ast = perry_parser::parse_typescript(source, "entry.ts").expect("parse");
        let module = perry_hir::lower_module(&ast, "entry", "/tmp/entry.ts").expect("lower");
        assert_eq!(super::module_uses_bun(&module), uses, "{source}");
    }
}
