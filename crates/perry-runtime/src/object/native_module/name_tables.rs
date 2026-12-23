//! Pure module-name tables for the namespace machinery: callable-property
//! aliases, `assert` instance-module bases, and which namespaces are cached as
//! one object per module. Split out of `object/native_module.rs` to stay under
//! the 2,000-line cap (#10750).

/// Dynamic readers share one alias resolver. Export declarations specialize
/// the same shared declaration with their compile-time names.
pub(crate) fn canonical_native_callable_property<'a>(
    module_name: &str,
    property_name: &'a str,
) -> &'a str {
    perry_dispatch::native_callable_exports::canonical_native_callable_property(
        module_name,
        property_name,
    )
}

pub(crate) fn assert_instance_base_module(module_name: &str) -> Option<&'static str> {
    match module_name {
        "assert.instance" | "assert.instance.skip" => Some("assert"),
        "assert/strict.instance" | "assert/strict.instance.skip" => Some("assert/strict"),
        _ => None,
    }
}

#[inline(never)]
pub(super) fn should_cache_native_module_namespace(module_name: &str) -> bool {
    // A provider-installed namespace has already been returned by the
    // caller. For lazily created ones, share the spelling between the
    // module and its .default alias without merging their identities.
    let base = module_name.strip_suffix(".default");
    match base.unwrap_or(module_name) {
        "async_hooks"
        | "constants"
        | "cluster"
        | "dgram"
        | "ffi"
        | "inspector"
        | "inspector/promises"
        | "node-pty"
        | "bun-pty"
        | "os"
        | "path"
        | "path.posix"
        | "path.win32"
        | "punycode"
        | "querystring"
        | "repl"
        | "sea"
        | "sqlite"
        | "process"
        | "url"
        | "util" => true,
        "dns" | "dns/promises" | "child_process" | "perf_hooks" => base.is_some(),
        "assert/strict"
            | "bun"
            | "bun.ant"
            // #5263: cache the top-level namespace objects whose dynamic
            // member access is now allowed by default. A stable (cached)
            // namespace object means a user-set symbol property
            // (`fs[Symbol.for('graceful-fs.queue')] = queue`, keyed by object
            // pointer in `SYMBOL_PROPERTIES`) round-trips on reads — otherwise
            // each `NativeModuleRef` mints a fresh object and the write is lost.
            // String-keyed writes already persist via the module-keyed
            // `NATIVE_NAMESPACE_PROP_OVERRIDES` side-table. These are pure
            // tag+name holders (all real dispatch keys off the module name, not
            // object state), so caching only affects object identity.
            | "fs"
            // #10428: one object per module, so `require('node:http') === require('http')`.
            | "http"
            | "https"
            | "http2"
            | "net"
            | "events"
            | "fs.constants"
            | "inspector.Network"
            | "module"
            | "punycode.ucs2"
            | "process.namespace"
            | "util.types"
            | "readline/promises"
            | "stream/promises"
            | "stream/consumers"
            | "stream/web"
            | "timers/promises"
            | "vm"
            // Descriptor values and ordinary reads share the same constants object.
            | "zlib.constants"
            | "crypto.webcrypto"
            | "crypto.subtle"
        => base.is_none(),
        _ => false,
    }
}
