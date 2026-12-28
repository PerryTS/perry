//! Feature gates that read the `Debug` text of a module's lowered HIR.

/// `Bun.serve(...)`, or `serve(...)` imported from "bun" (#16579). The static
/// call lowers to `NativeMethodCall { module: "bun", class_name: None,
/// object: None, method: "serve", .. }`, verbatim from `--print-hir`.
pub(super) fn debug_hir_uses_bun_serve(hir_debug: &str) -> bool {
    hir_debug.contains(r#"module: "bun", class_name: None, object: None, method: "serve""#)
}

pub(super) fn debug_hir_uses_regex(hir_debug: &str) -> bool {
    hir_debug.contains("RegExp") // RegExp / RegExpDynamic / RegExpEscape / RegExpExec{Index,Groups}
        || hir_debug.contains("StringMatch") // dedicated .match / .matchAll variants
        // Covers both `PathMatchesGlob` and
        // `PathWin32 { method: MatchesGlob, ... }`.
        || hir_debug.contains("MatchesGlob")
        // Dynamic sub-namespace dispatch keeps the method name in a
        // runtime-dispatch expression, but its Debug representation is not
        // guaranteed to be a plain `method: "..."` field. Match the API name
        // itself: a false positive only links the optional engine, whereas a
        // false negative makes `matchesGlob` silently return false.
        || hir_debug.contains("matchesGlob")
        || hir_debug.contains("property: \"glob\"")
        || hir_debug.contains("property: \"globSync\"")
        || hir_debug.contains("method: \"Glob\"")
}

/// zlib per-codec cherry-pick (stdlib cherry-pick): a `node:zlib` import
/// only selects the gzip/deflate base (`compression-gzip`); the Brotli and
/// zstd backends are linked when a matching API token appears anywhere in
/// the lowered HIR. Method calls surface as `method: "brotliCompressSync"`
/// / `NativeMethodCall { … }` tokens, factory calls as
/// `createBrotliCompress` / `createZstdDecompress`, constants as
/// `BROTLI_*` / `ZSTD_*` property reads. A bare substring match
/// over-includes (a user identifier containing "brotli" links the codec —
/// a size, not a correctness, cost); the rule is zero false negatives for
/// statically-lowered call sites. Fully dynamic access (`zlib[name]`) is
/// covered by the deferred-dynamic-code fallback in
/// `build_optimized_libs`, which enables the full `compression` umbrella.
pub(super) fn debug_hir_uses_zlib_brotli(hir_debug: &str) -> bool {
    hir_debug.contains("rotli") || hir_debug.contains("BROTLI")
}

/// See [`debug_hir_uses_zlib_brotli`] — same contract for the zstd family.
pub(super) fn debug_hir_uses_zlib_zstd(hir_debug: &str) -> bool {
    hir_debug.contains("zstd") || hir_debug.contains("Zstd") || hir_debug.contains("ZSTD")
}

/// WHATWG compression streams → the `streams-brotli` codec. Unlike
/// [`debug_hir_uses_zlib_brotli`] this CANNOT key on "brotli": the format is
/// a runtime argument (`new CompressionStream(fmt)`), and a format read from a
/// variable leaves no literal in the HIR. So any reference to either
/// constructor enables the codec. Direct construction lowers to
/// `New { class_name: "CompressionStream", .. }`; an alias
/// (`const C = CompressionStream`) to `PropertyGet { property:
/// "CompressionStream", .. }` — the name survives both. Checked separately
/// because "DecompressionStream" does not contain "CompressionStream" (the
/// `c` is lowercase). A fully computed global name is not seen; that case
/// fails loudly at construction in perry-stdlib rather than silently.
pub(super) fn debug_hir_uses_web_compression_stream(hir_debug: &str) -> bool {
    hir_debug.contains("CompressionStream") || hir_debug.contains("DecompressionStream")
}

pub(super) fn debug_hir_uses_get_builtin_module(hir_debug: &str) -> bool {
    hir_debug.contains("property: \"getBuiltinModule\"")
        || (hir_debug.contains("module: \"process\"")
            && hir_debug.contains("method: \"getBuiltinModule\""))
}

pub(super) fn debug_hir_uses_string_normalization(hir_debug: &str) -> bool {
    // `localeCompare` has several static/dynamic HIR spellings. A bare match
    // deliberately over-includes the tables for a same-named user identifier;
    // feature detection permits size-only false positives, not false negatives.
    // Intl.Collator uses the same normalization tables for canonical
    // equivalence and locale-primary weights.
    hir_debug.contains("property: \"normalize\"")
        || hir_debug.contains("localeCompare")
        || hir_debug.contains("property: \"Collator\"")
}

/// `perry-runtime/url-engine` gate. Despite the name it is not only the host
/// parser: `String(url)`, JSON and the setter paths recognize a URL object only
/// under it, so it is needed wherever a URL object can exist.
pub(super) fn debug_hir_uses_url_engine(hir_debug: &str) -> bool {
    // Dedicated `Url*` HIR variants (static `URL` / `URLSearchParams` /
    // `URLPattern` lowering) and statically lowered `node:url` calls.
    hir_debug.contains("UrlNew")
        || hir_debug.contains("UrlParse")
        || hir_debug.contains("UrlCanParse")
        || hir_debug.contains("UrlPattern")
        || hir_debug.contains("UrlGet")
        || hir_debug.contains("UrlSet")
        || hir_debug.contains("UrlInstance")
        || hir_debug.contains("UrlSearchParams")
        || hir_debug.contains("module: \"url\"")
        // #11121: the URL family used as a VALUE, e.g. `new ns.URL(u)` on a
        // `require("node:url")` namespace, which lowers to a plain
        // `PropertyGet { property: "URL" }` + dynamic construct and carries
        // none of the tokens above. The leading quote keeps `baseUrl` /
        // `imageUrl` identifiers out (same token the `global-url` gate uses).
        || hir_debug.contains("\"URL")
        // A CommonJS `require("node:url")` / `require("url")` resolves the
        // namespace at run time; its members are then reached dynamically.
        || hir_debug.contains("String(\"node:url\")")
        || hir_debug.contains("String(\"url\")")
        // A default or namespace import (`import url from "node:url"`) reaches
        // helpers through that object, so no `module: "url"` marker survives
        // (#12864 follow-up: `url.domainToASCII` alone linked no engine).
        || hir_debug.contains("NativeModuleRef(\"url\")")
        // A TypeScript `require("node:url")` keeps no specifier in the HIR, so
        // the factory name is the only surviving signal (#11560).
        || hir_debug.contains("pathToFileURL")
        // node:module's createRequire accepts file URLs without a named URL
        // constructor; its native installer reaches the URL value operations.
        || hir_debug.contains(r#"module: "module""#)
        || hir_debug.contains(r#"NativeModuleRef("module")"#)
        || hir_debug.contains(r#"String("node:module")"#)
        || hir_debug.contains(r#"String("module")"#)
}

/// Whether `hir_debug` names the global `name` of the fetch surface. A class,
/// function or import of the module that binds the name is what the name
/// means there. A type that an import or declaration of the module names,
/// and a member `fetch` of an object of the program, are not the global either.
/// In a module that names the global object, each can be a member of it.
pub(super) fn names_fetch_global(module: &perry_hir::Module, hir_debug: &str, name: &str) -> bool {
    let quoted = format!("\"{name}\"");
    let count = |form: String| hir_debug.matches(&form).count();
    // `this` is the global object in a sloppy function.
    let names_global_object = [
        "GlobalThisExpr",
        "\"globalThis\"",
        "\"global\"",
        "\"self\"",
        "\"window\"",
        "is_strict: false",
    ]
    .iter()
    .any(|form| hir_debug.contains(form));
    if names_global_object {
        return hir_debug.contains(&quoted);
    }
    let imports = |as_value: bool| {
        module.imports.iter().any(|import| {
            !import.is_native
                && !(as_value && import.type_only)
                && import.specifiers.iter().any(|specifier| {
                    use perry_hir::ImportSpecifier::{Default, Named, Namespace};
                    let (Named { local, .. } | Default { local } | Namespace { local }) = specifier;
                    local == name
                })
        })
    };
    if imports(true)
        || module.classes.iter().any(|class| class.name == name)
        || module
            .functions
            .iter()
            .any(|function| function.name == name)
    {
        return false;
    }
    let mut not_the_global = 0;
    if imports(false)
        || module
            .interfaces
            .iter()
            .any(|interface| interface.name == name)
        || module.type_aliases.iter().any(|alias| alias.name == name)
    {
        not_the_global += count(format!("Named({quoted})"));
    }
    if name == "fetch" {
        not_the_global += count(format!("property: {quoted}"))
            - count(format!("object: GlobalGet(0), property: {quoted}"))
            + count(format!("name: {quoted}"))
            - count(format!("ExternFuncRef {{ name: {quoted}"))
            + count(format!("({quoted}, "));
    }
    count(quoted) > not_the_global
}

/// The Debug text of every piece of lowered code in `hir_module`: module
/// init, top-level functions, AND class bodies (methods, accessors, static
/// blocks, field initializers), which live under `classes`.
pub(super) fn module_hir_debug(hir_module: &perry_hir::Module) -> String {
    format!(
        "{:?}{:?}{:?}",
        &hir_module.init, &hir_module.functions, &hir_module.classes
    )
}
