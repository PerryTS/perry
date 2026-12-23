//! Ordinary process metadata; whole existing value constructors.
use super::*;
use crate::closure::{ClosureHeader, JsThis};
use crate::value::JSValue;

pub(crate) fn process_release_value() -> f64 {
    crate::realm_decl! { record obj, RECORD_Q457_0; realm { process.release, kind = namespace, members = { name = "node", attrs = writable | enumerable | configurable; sourceUrl = "", attrs = writable | enumerable | configurable; headersUrl = "", attrs = writable | enumerable | configurable; }; "node:process.release", kind = namespace, members = { name = "node", attrs = writable | enumerable | configurable; sourceUrl = "", attrs = writable | enumerable | configurable; headersUrl = "", attrs = writable | enumerable | configurable; }; } };
    obj.set(
        0,
        JSValue::from_bits((module_string_value("node")).to_bits()),
    );
    obj.set(1, JSValue::from_bits((module_string_value("")).to_bits()));
    obj.set(2, JSValue::from_bits((module_string_value("")).to_bits()));
    #[cfg(windows)]
    obj.set(3, JSValue::from_bits((module_string_value("")).to_bits()));
    module_object_value(obj.finish())
}

pub(crate) fn process_features_value() -> f64 {
    crate::realm_decl! { record obj, RECORD_Q458_0; realm { process.features, kind = namespace, members = { inspector = false, attrs = writable | enumerable | configurable; debug = false, attrs = writable | enumerable | configurable; uv = true, attrs = writable | enumerable | configurable; ipv6 = true, attrs = writable | enumerable | configurable; tls_alpn = true, attrs = writable | enumerable | configurable; tls_sni = true, attrs = writable | enumerable | configurable; tls_ocsp = true, attrs = writable | enumerable | configurable; tls = true, attrs = writable | enumerable | configurable; openssl_is_boringssl = false, attrs = writable | enumerable | configurable; cached_builtins = false, attrs = writable | enumerable | configurable; require_module = false, attrs = writable | enumerable | configurable; quic = false, attrs = writable | enumerable | configurable; typescript = "transform", attrs = writable | enumerable | configurable; }; "node:process.features", kind = namespace, members = { inspector = false, attrs = writable | enumerable | configurable; debug = false, attrs = writable | enumerable | configurable; uv = true, attrs = writable | enumerable | configurable; ipv6 = true, attrs = writable | enumerable | configurable; tls_alpn = true, attrs = writable | enumerable | configurable; tls_sni = true, attrs = writable | enumerable | configurable; tls_ocsp = true, attrs = writable | enumerable | configurable; tls = true, attrs = writable | enumerable | configurable; openssl_is_boringssl = false, attrs = writable | enumerable | configurable; cached_builtins = false, attrs = writable | enumerable | configurable; require_module = false, attrs = writable | enumerable | configurable; quic = false, attrs = writable | enumerable | configurable; typescript = "transform", attrs = writable | enumerable | configurable; }; } };
    obj.set(0, JSValue::from_bits((bool_value(false)).to_bits()));
    obj.set(1, JSValue::from_bits((bool_value(false)).to_bits()));
    obj.set(2, JSValue::from_bits((bool_value(true)).to_bits()));
    obj.set(3, JSValue::from_bits((bool_value(true)).to_bits()));
    obj.set(4, JSValue::from_bits((bool_value(true)).to_bits()));
    obj.set(5, JSValue::from_bits((bool_value(true)).to_bits()));
    obj.set(6, JSValue::from_bits((bool_value(true)).to_bits()));
    obj.set(7, JSValue::from_bits((bool_value(true)).to_bits()));
    obj.set(8, JSValue::from_bits((bool_value(false)).to_bits()));
    obj.set(9, JSValue::from_bits((bool_value(false)).to_bits()));
    obj.set(10, JSValue::from_bits((bool_value(false)).to_bits()));
    obj.set(11, JSValue::from_bits((bool_value(false)).to_bits()));
    obj.set(
        12,
        JSValue::from_bits((module_string_value("transform")).to_bits()),
    );
    module_object_value(obj.finish())
}

pub(crate) fn process_config_value() -> f64 {
    crate::realm_decl! { record config, RECORD_Q468_0; realm { process.config, kind = namespace, members = { variables, attrs = writable | enumerable | configurable; target_defaults, attrs = writable | enumerable | configurable; }; "node:process.config", kind = namespace, members = { variables, attrs = writable | enumerable | configurable; target_defaults, attrs = writable | enumerable | configurable; }; } };
    crate::realm_decl! { record variables, RECORD_Q468_1; realm { process.config.variables, kind = namespace, members = { target_arch = "x64", attrs = writable | enumerable | configurable; host_arch = "x64", attrs = writable | enumerable | configurable; node_module_version = 141.0, attrs = writable | enumerable | configurable; node_shared_openssl = false, attrs = writable | enumerable | configurable; node_use_openssl = true, attrs = writable | enumerable | configurable; node_use_node_code_cache = false, attrs = writable | enumerable | configurable; node_use_node_snapshot = false, attrs = writable | enumerable | configurable; v8_enable_i18n_support = 1.0, attrs = writable | enumerable | configurable; v8_enable_pointer_compression = 0.0, attrs = writable | enumerable | configurable; uv_parent_path = "", attrs = writable | enumerable | configurable; }; "node:process.config.variables", kind = namespace, members = { target_arch = "x64", attrs = writable | enumerable | configurable; host_arch = "x64", attrs = writable | enumerable | configurable; node_module_version = 141.0, attrs = writable | enumerable | configurable; node_shared_openssl = false, attrs = writable | enumerable | configurable; node_use_openssl = true, attrs = writable | enumerable | configurable; node_use_node_code_cache = false, attrs = writable | enumerable | configurable; node_use_node_snapshot = false, attrs = writable | enumerable | configurable; v8_enable_i18n_support = 1.0, attrs = writable | enumerable | configurable; v8_enable_pointer_compression = 0.0, attrs = writable | enumerable | configurable; uv_parent_path = "", attrs = writable | enumerable | configurable; }; } };
    crate::realm_decl! { record target_defaults, RECORD_Q468_2; realm { process.config.target_defaults, kind = namespace, members = { cflags, attrs = writable | enumerable | configurable; conditions, attrs = writable | enumerable | configurable; defines, attrs = writable | enumerable | configurable; include_dirs, attrs = writable | enumerable | configurable; libraries, attrs = writable | enumerable | configurable; default_configuration = "Release", attrs = writable | enumerable | configurable; configurations, attrs = writable | enumerable | configurable; }; "node:process.config.target_defaults", kind = namespace, members = { cflags, attrs = writable | enumerable | configurable; conditions, attrs = writable | enumerable | configurable; defines, attrs = writable | enumerable | configurable; include_dirs, attrs = writable | enumerable | configurable; libraries, attrs = writable | enumerable | configurable; default_configuration = "Release", attrs = writable | enumerable | configurable; configurations, attrs = writable | enumerable | configurable; }; } };
    crate::realm_decl! { record configurations, RECORD_Q468_3; realm { process.config.target_defaults.configurations, kind = namespace, members = { Release, attrs = writable | enumerable | configurable; }; "node:process.config.target_defaults.configurations", kind = namespace, members = { Release, attrs = writable | enumerable | configurable; }; } };

    variables.set(
        0,
        JSValue::from_bits((module_string_value(node_arch_name())).to_bits()),
    );
    variables.set(
        1,
        JSValue::from_bits((module_string_value(node_arch_name())).to_bits()),
    );
    variables.set(2, JSValue::from_bits((141.0f64).to_bits()));
    variables.set(3, JSValue::from_bits((bool_value(false)).to_bits()));
    variables.set(4, JSValue::from_bits((bool_value(true)).to_bits()));
    variables.set(5, JSValue::from_bits((bool_value(false)).to_bits()));
    variables.set(6, JSValue::from_bits((bool_value(false)).to_bits()));
    variables.set(7, JSValue::from_bits((1.0f64).to_bits()));
    variables.set(8, JSValue::from_bits((0.0f64).to_bits()));
    variables.set(9, JSValue::from_bits((module_string_value("")).to_bits()));

    target_defaults.set(0, JSValue::from_bits((crate::realm_decl! { birth module_array_value(&[]); realm { process.config.target_defaults.cflags; "node:process.config.target_defaults.cflags"; } }).to_bits()));
    target_defaults.set(1, JSValue::from_bits((crate::realm_decl! { birth module_array_value(&[]); realm { process.config.target_defaults.conditions; "node:process.config.target_defaults.conditions"; } }).to_bits()));
    target_defaults.set(2, JSValue::from_bits((crate::realm_decl! { birth module_array_value(&[]); realm { process.config.target_defaults.defines; "node:process.config.target_defaults.defines"; } }).to_bits()));
    target_defaults.set(3, JSValue::from_bits((crate::realm_decl! { birth module_array_value(&[]); realm { process.config.target_defaults.include_dirs; "node:process.config.target_defaults.include_dirs"; } }).to_bits()));
    target_defaults.set(4, JSValue::from_bits((crate::realm_decl! { birth module_array_value(&[]); realm { process.config.target_defaults.libraries; "node:process.config.target_defaults.libraries"; } }).to_bits()));
    target_defaults.set(
        5,
        JSValue::from_bits((module_string_value("Release")).to_bits()),
    );
    configurations.set(
        0,
        JSValue::from_bits(
            (module_object_value(unsafe {
                crate::realm_decl! { birth crate::object::runtime_layouts::RECORD_PCHECKED031::build_record(&mut []); realm { process.config.target_defaults.configurations.Release, kind = namespace, members = { }; "node:process.config.target_defaults.configurations.Release", kind = namespace, members = { }; } }
            }))
            .to_bits(),
        ),
    );
    target_defaults.set(
        6,
        JSValue::from_bits((module_object_value(configurations.finish())).to_bits()),
    );

    config.set(
        0,
        JSValue::from_bits((module_object_value(variables.finish())).to_bits()),
    );
    config.set(
        1,
        JSValue::from_bits((module_object_value(target_defaults.finish())).to_bits()),
    );
    module_object_value(config.finish())
}

pub(crate) fn process_allowed_flags_value() -> f64 {
    // Node 26.12.1's NODE_OPTIONS flags, repeated aliases included, in the
    // forEach order of its Linux build. Node keeps them in a
    // `std::unordered_map`, so another C++ library lists them differently;
    // the realm image holds one order for every target.
    const FLAGS: &[&str] = &[
        "--allow-addons",
        "--no-allow-addons",
        "--experimental-package-map",
        "--allow-fs-read",
        "--experimental-abortcontroller",
        "--experimental-report",
        "--experimental-modules",
        "--force-context-aware",
        "--no-force-context-aware",
        "--max-semi-space-size",
        "--perf-prof-unwinding-info",
        "--http-parser",
        "--experimental-fetch",
        "--experimental-quic",
        "--disable-sigusr1",
        "--no-disable-sigusr1",
        "--allow-wasi",
        "--no-allow-wasi",
        "--input-type",
        "--jitless",
        "--experimental-sqlite",
        "--no-experimental-sqlite",
        "--allow-inspector",
        "--no-allow-inspector",
        "--experimental-web-worker",
        "--no-experimental-web-worker",
        "--experimental-addon-modules",
        "--no-experimental-addon-modules",
        "--test-coverage-functions",
        "--expose-gc",
        "--experimental-loader",
        "--allow-net",
        "--no-allow-net",
        "--experimental-require-module",
        "--no-experimental-require-module",
        "--watch",
        "--no-watch",
        "--bench-reporter",
        "--preserve-symlinks-main",
        "--no-preserve-symlinks-main",
        "--allow-fs-write",
        "--allow-child-process",
        "--no-allow-child-process",
        "--allow-ffi",
        "--no-allow-ffi",
        "--permission-audit",
        "--no-permission-audit",
        "--trace-require-module",
        "--experimental-import-meta-resolve",
        "--no-experimental-import-meta-resolve",
        "--allow-worker",
        "--no-allow-worker",
        "--experimental-vm-modules",
        "--no-experimental-vm-modules",
        "--experimental-ffi",
        "--no-experimental-ffi",
        "--experimental-wasi-unstable-preview1",
        "--test-randomize",
        "--no-test-randomize",
        "--test-coverage-include",
        "--test-coverage-exclude",
        "--inspect-publish-uid",
        "--inspect-brk",
        "--no-inspect-brk",
        "--inspect-port",
        "--trace-exit",
        "--no-trace-exit",
        "--experimental-top-level-await",
        "--report-on-signal",
        "--no-report-on-signal",
        "--cpu-prof-dir",
        "--experimental-json-modules",
        "--enable-etw-stack-walking",
        "--max-old-space-size",
        "--perf-basic-prof",
        "--inspect-wait",
        "--no-inspect-wait",
        "--perf-prof",
        "--track-heap-objects",
        "--no-track-heap-objects",
        "--max-heap-size",
        "--worker-snapshot",
        "--no-worker-snapshot",
        "--experimental-dtls",
        "--watch-path",
        "--max-old-space-size-percentage",
        "--extra-info-on-fatal-exception",
        "--no-extra-info-on-fatal-exception",
        "--stack-trace-limit",
        "--network-family-autoselection",
        "--no-network-family-autoselection",
        "--report-signal",
        "--abort-on-uncaught-exception",
        "--test-random-seed",
        "--tls-min-v1.0",
        "--no-tls-min-v1.0",
        "--interpreted-frames-native-stack",
        "--inspect",
        "--no-inspect",
        "--report-uncaught-exception",
        "--no-report-uncaught-exception",
        "--cpu-prof-name",
        "--tls-min-v1.2",
        "--no-tls-min-v1.2",
        "--experimental-import-text",
        "--no-experimental-import-text",
        "--trace-promises",
        "--no-trace-promises",
        "--tls-keylog",
        "--async-context-frame",
        "--no-async-context-frame",
        "--experimental-shadow-realm",
        "--no-experimental-shadow-realm",
        "--experimental-print-required-tla",
        "--no-experimental-print-required-tla",
        "--use-system-ca",
        "--no-use-system-ca",
        "--warnings",
        "--no-warnings",
        "--perf-basic-prof-only-functions",
        "--tls-max-v1.3",
        "--no-tls-max-v1.3",
        "--experimental-repl-await",
        "--no-experimental-repl-await",
        "--test-coverage-include-all",
        "--no-test-coverage-include-all",
        "--trace-env-native-stack",
        "--no-trace-env-native-stack",
        "--report-exclude-network",
        "--no-report-exclude-network",
        "--heap-prof-dir",
        "--allow-fs-vfs",
        "--no-allow-fs-vfs",
        "--bench-samples",
        "--test-coverage-lines",
        "--bench-name-pattern",
        "--disallow-code-generation-from-strings",
        "--title",
        "--use-largepages",
        "--import",
        "--localstorage-file",
        "--trace-sigint",
        "--no-trace-sigint",
        "--experimental-bench",
        "--no-experimental-bench",
        "--secure-heap-min",
        "--enable-fips-indicator-events",
        "--no-enable-fips-indicator-events",
        "--allow-openssl-store",
        "--no-allow-openssl-store",
        "--redirect-warnings",
        "--max-http-header-size",
        "--test-name-pattern",
        "--test-isolation",
        "--entry-url",
        "--no-entry-url",
        "--test-rerun-failures",
        "--trace-env",
        "--no-trace-env",
        "--openssl-shared-config",
        "--no-openssl-shared-config",
        "--heap-prof-interval",
        "--cpu-prof-interval",
        "--disable-proto",
        "--cpu-prof",
        "--no-cpu-prof",
        "--zero-fill-buffers",
        "--no-zero-fill-buffers",
        "--experimental-global-webcrypto",
        "--trace-event-categories",
        "--force-fips",
        "--no-force-fips",
        "--trace-sync-io",
        "--no-trace-sync-io",
        "--report-compact",
        "--no-report-compact",
        "--debug-arraybuffer-allocations",
        "--no-debug-arraybuffer-allocations",
        "--addons",
        "--no-addons",
        "--node-memory-debug",
        "--experimental-specifier-resolution",
        "--test-reporter-destination",
        "--trace-event-file-pattern",
        "--trace-env-js-stack",
        "--no-trace-env-js-stack",
        "--disable-wasm-trap-handler",
        "--no-disable-wasm-trap-handler",
        "--snapshot-blob",
        "--unhandled-rejections",
        "--test-coverage-branches",
        "--network-family-autoselection-attempt-timeout",
        "--report-dir",
        "--tls-min-v1.3",
        "--no-tls-min-v1.3",
        "--experimental-websocket",
        "--no-experimental-websocket",
        "--enable-fips",
        "--no-enable-fips",
        "--test-global-setup",
        "--report-on-fatalerror",
        "--no-report-on-fatalerror",
        "--diagnostic-dir",
        "--trace-uncaught",
        "--no-trace-uncaught",
        "--openssl-config",
        "--bench-warmup",
        "--enable-source-maps",
        "--no-enable-source-maps",
        "--report-filename",
        "--tls-cipher-list",
        "--experimental-wasm-modules",
        "--use-openssl-ca",
        "--no-use-openssl-ca",
        "--experimental-worker",
        "--use-bundled-ca",
        "--no-use-bundled-ca",
        "--test-shard",
        "--tls-min-v1.1",
        "--no-tls-min-v1.1",
        "--experimental-global-navigator",
        "--no-experimental-global-navigator",
        "--heap-prof",
        "--no-heap-prof",
        "--node-snapshot",
        "--no-node-snapshot",
        "--icu-data-dir",
        "--frozen-intrinsics",
        "--no-frozen-intrinsics",
        "--heap-prof-name",
        "--preserve-symlinks",
        "--no-preserve-symlinks",
        "--secure-heap",
        "--test-reporter",
        "--experimental-eventsource",
        "--no-experimental-eventsource",
        "--use-env-proxy",
        "--no-use-env-proxy",
        "--test-skip-pattern",
        "--force-node-api-uncaught-exceptions-policy",
        "--no-force-node-api-uncaught-exceptions-policy",
        "--deprecation",
        "--no-deprecation",
        "--global-search-paths",
        "--no-global-search-paths",
        "--watch-kill-signal",
        "--trace-warnings",
        "--no-trace-warnings",
        "--insecure-http-parser",
        "--no-insecure-http-parser",
        "--watch-preserve-output",
        "--no-watch-preserve-output",
        "--bench-isolation",
        "--disable-warning",
        "--heapsnapshot-near-heap-limit",
        "--heapsnapshot-signal",
        "--openssl-legacy-provider",
        "--no-openssl-legacy-provider",
        "--v8-pool-size",
        "--experimental-webstorage",
        "--no-experimental-webstorage",
        "--experimental-vfs",
        "--no-experimental-vfs",
        "--report-exclude-env",
        "--no-report-exclude-env",
        "--experimental-global-customevent",
        "--bench-reporter-destination",
        "--force-async-hooks-checks",
        "--no-force-async-hooks-checks",
        "--strip-types",
        "--no-strip-types",
        "--pending-deprecation",
        "--no-pending-deprecation",
        "--dns-result-order",
        "--test-only",
        "--no-test-only",
        "--require-module",
        "--no-require-module",
        "--experimental-stream-iter",
        "--no-experimental-stream-iter",
        "--conditions",
        "--experimental-detect-module",
        "--no-experimental-detect-module",
        "--throw-deprecation",
        "--no-throw-deprecation",
        "--trace-deprecation",
        "--no-trace-deprecation",
        "--verify-base-objects",
        "--no-verify-base-objects",
        "--require",
        "--napi-modules",
        "--trace-tls",
        "--no-trace-tls",
        "--permission",
        "--no-permission",
        "--tls-max-v1.2",
        "--no-tls-max-v1.2",
        "--enable-network-family-autoselection",
        "--force-fips",
        "--report-directory",
        "--es-module-specifier-resolution",
        "--inspect",
        "--loader",
        "--debug-port",
        "--experimental-test-isolation",
        "--inspect-brk",
        "-r",
        "--trace-events-enabled",
        "--experimental-strip-types",
        "-C",
        "--prof-process",
        "--inspect-wait",
        "--webstorage",
    ];
    // The inherited Set slots are empty. Node keeps the full list and
    // the insertion-ordered iteration Set on the instance's symbol.
    let scope = crate::gc::RuntimeHandleScope::new();
    let entries = scope.root_nanbox_f64(crate::realm_decl! { birth module_set_value(FLAGS); realm { "%NodeEnvironmentFlagEntries%"; } });
    let array = scope.root_nanbox_f64(module_array_value(FLAGS));
    allowed_flags_set(entries.get_nanbox_f64(), array.get_nanbox_f64())
}

crate::realm_decl! { info crate::fn_info!(export static ALLOWED_FLAGS_CONSTRUCTOR_INFO = crate::process::metadata_values::allowed_flags_constructor, 1; with_declared(1), with_length(1)); realm { "node:process.NodeEnvironmentFlagsSet", kind = constructor, extends = Set, integrity = frozen; } }
crate::realm_decl! { info crate::fn_info!(export static ALLOWED_FLAGS_ADD_INFO = crate::process::metadata_values::allowed_flags_add, 0; with_declared(0), with_length(0), with_flags(crate::closure::FN_NON_CONSTRUCTOR)); realm { "node:process.NodeEnvironmentFlagsSet.prototype.add"; } }
crate::realm_decl! { info crate::fn_info!(export static ALLOWED_FLAGS_DELETE_INFO = crate::process::metadata_values::allowed_flags_delete, 0; with_declared(0), with_length(0), with_flags(crate::closure::FN_NON_CONSTRUCTOR)); realm { "node:process.NodeEnvironmentFlagsSet.prototype.delete"; } }
crate::realm_decl! { info crate::fn_info!(export static ALLOWED_FLAGS_CLEAR_INFO = crate::process::metadata_values::allowed_flags_clear, 0; with_declared(0), with_length(0), with_flags(crate::closure::FN_NON_CONSTRUCTOR)); realm { "node:process.NodeEnvironmentFlagsSet.prototype.clear"; } }
crate::realm_decl! { info crate::fn_info!(export static ALLOWED_FLAGS_HAS_INFO = crate::process::metadata_values::allowed_flags_has, 1; with_declared(1), with_length(1), with_flags(crate::closure::FN_NON_CONSTRUCTOR)); realm { "node:process.NodeEnvironmentFlagsSet.prototype.has"; } }
crate::realm_decl! { info crate::fn_info!(export static ALLOWED_FLAGS_ENTRIES_INFO = crate::process::metadata_values::allowed_flags_entries, 0; with_declared(0), with_length(0), with_flags(crate::closure::FN_NON_CONSTRUCTOR)); realm { "node:process.NodeEnvironmentFlagsSet.prototype.entries"; } }
crate::realm_decl! { info crate::fn_info!(export static ALLOWED_FLAGS_FOREACH_INFO = crate::process::metadata_values::allowed_flags_foreach, 2; with_declared(1), with_length(1), with_flags(crate::closure::FN_NON_CONSTRUCTOR)); realm { "node:process.NodeEnvironmentFlagsSet.prototype.forEach"; } }
crate::realm_decl! { info crate::fn_info!(export static ALLOWED_FLAGS_SIZE_INFO = crate::process::metadata_values::allowed_flags_size, 0; with_declared(0), with_length(0), with_flags(crate::closure::FN_NON_CONSTRUCTOR)); realm { "node:process.NodeEnvironmentFlagsSet.prototype.size.<get>", effects = { returns(prim(num)) }; } }
crate::realm_decl! { info crate::fn_info!(export static ALLOWED_FLAGS_VALUES_INFO = crate::process::metadata_values::allowed_flags_values, 0; with_declared(0), with_length(0), with_flags(crate::closure::FN_NON_CONSTRUCTOR)); realm { "node:process.NodeEnvironmentFlagsSet.prototype.values"; } }

fn flags_symbol() -> f64 {
    use crate::object::runtime_layouts as rl;
    rl::runtime_symbol_value(&rl::NP_SYMBOL_FLAGS_INTERNAL)
}

fn flag_data(set: f64, array: f64, entries: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let set = scope.root_nanbox_f64(set);
    let array = scope.root_nanbox_f64(array);
    let entries = scope.root_nanbox_f64(entries);
    let data = scope.root_raw_mut_ptr(crate::object::js_object_alloc(0, 0));
    module_set_field_rooted(&data, "array", array.get_nanbox_f64());
    module_set_field_rooted(&data, "set", entries.get_nanbox_f64());
    let symbol = flags_symbol();
    unsafe {
        crate::symbol::define_symbol_data_property(
            set.get_nanbox_f64(),
            symbol,
            data.with_mut_ptr(module_object_value),
        );
    }
}

fn allowed_flags_set(entries: f64, array: f64) -> f64 {
    use crate::object::{self, PropertyAttrs};
    let scope = crate::gc::RuntimeHandleScope::new();
    let entries = scope.root_nanbox_f64(entries);
    let array = scope.root_nanbox_f64(array);
    const EMPTY: &[&str] = &[];
    let set = scope.root_nanbox_f64(crate::realm_decl! { birth module_set_value(EMPTY); realm { process.allowedNodeEnvironmentFlags, prototype = "node:process.NodeEnvironmentFlagsSet.prototype", integrity = frozen; "node:process.allowedNodeEnvironmentFlags", prototype = "node:process.NodeEnvironmentFlagsSet.prototype", integrity = frozen; } });
    let proto = scope.root_raw_mut_ptr(
        crate::realm_decl! { birth crate::object::object_alloc_prototype_old(0, 0); realm {
            "node:process.NodeEnvironmentFlagsSet.prototype", extends = Set.prototype, integrity = frozen, members = {
                constructor; add; delete; clear; has; entries; forEach;
                size = accessor(get = "node:process.NodeEnvironmentFlagsSet.prototype.size.<get>");
                values; keys = ref("node:process.NodeEnvironmentFlagsSet.prototype.values");
                [Symbol.iterator] = ref("node:process.NodeEnvironmentFlagsSet.prototype.values");
            };
        } },
    );
    let parent = object::builtin_prototype_value("Set");
    object::js_object_set_prototype_of(proto.with_mut_ptr(module_object_value), parent);
    let ctor = scope.root_nanbox_f64(module_function1(
        "NodeEnvironmentFlagsSet",
        &ALLOWED_FLAGS_CONSTRUCTOR_INFO,
        1,
    ));
    let base = object::builtin_constructor_value("Set");
    object::js_object_set_prototype_of(ctor.get_nanbox_f64(), base);
    let define = |target: f64, name: &str, value: f64| {
        let target = scope.root_nanbox_f64(target);
        let value = scope.root_nanbox_f64(value);
        let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
        object::define_builtin_data_property(
            crate::value::js_nanbox_get_pointer(target.get_nanbox_f64())
                as *mut object::ObjectHeader,
            key,
            value.get_nanbox_f64(),
            name.to_owned(),
            PropertyAttrs::new(false, false, false),
        );
    };
    define(
        ctor.get_nanbox_f64(),
        "prototype",
        proto.with_mut_ptr(module_object_value),
    );
    object::js_object_freeze(ctor.get_nanbox_f64());
    let member =
        |key: &str, value: f64| define(proto.with_mut_ptr(module_object_value), key, value);
    member("constructor", ctor.get_nanbox_f64());
    for (name, info, length) in [
        ("add", &ALLOWED_FLAGS_ADD_INFO, 0),
        ("delete", &ALLOWED_FLAGS_DELETE_INFO, 0),
        ("clear", &ALLOWED_FLAGS_CLEAR_INFO, 0),
    ] {
        member(name, module_function1(name, info, length));
    }
    // Bare names are looked up against Node's list even on a borrowed
    // method. A dashed lookup below consults the receiver's array instead.
    let has = scope.root_raw_mut_ptr(crate::closure::js_closure_alloc(&ALLOWED_FLAGS_HAS_INFO, 1));
    has.with_mut_ptr(|p| {
        crate::closure::js_closure_set_capture_f64(p, 0, entries.get_nanbox_f64())
    });
    has.with_mut_ptr(|p| {
        crate::object::native_module::set_bound_native_closure_metadata(p, "has", 1)
    });
    member(
        "has",
        has.with_mut_ptr(|p: *mut ClosureHeader| crate::value::js_nanbox_pointer(p as i64)),
    );
    for (name, info, length) in [
        ("entries", &ALLOWED_FLAGS_ENTRIES_INFO, 0),
        ("forEach", &ALLOWED_FLAGS_FOREACH_INFO, 1),
    ] {
        member(name, module_function1(name, info, length));
    }
    let size = module_function1("get size", &ALLOWED_FLAGS_SIZE_INFO, 0);
    proto.with_mut_ptr(|p| unsafe {
        object::install_builtin_accessor(p, "size", size.to_bits(), 0)
    });
    let values = scope.root_nanbox_f64(module_function1("values", &ALLOWED_FLAGS_VALUES_INFO, 0));
    member("values", values.get_nanbox_f64());
    member("keys", values.get_nanbox_f64());
    let iterator = crate::symbol::js_symbol_well_known_iterator();
    unsafe {
        crate::symbol::define_symbol_data_property(
            proto.with_mut_ptr(module_object_value),
            iterator,
            values.get_nanbox_f64(),
        );
        proto.with_mut_ptr(|p: *mut object::ObjectHeader| {
            crate::symbol::set_symbol_property_attrs(
                p as usize,
                crate::symbol::sym_key_from_f64(iterator),
                PropertyAttrs::new(false, false, false),
            )
        });
    }
    object::js_object_freeze(proto.with_mut_ptr(module_object_value));
    object::js_object_set_prototype_of(
        set.get_nanbox_f64(),
        proto.with_mut_ptr(module_object_value),
    );
    flag_data(
        set.get_nanbox_f64(),
        array.get_nanbox_f64(),
        entries.get_nanbox_f64(),
    );
    object::js_object_freeze(set.get_nanbox_f64());
    set.get_nanbox_f64()
}

extern "C" fn allowed_flags_constructor(c: *const ClosureHeader, _this: JsThis, array: f64) -> f64 {
    let target = crate::object::this_binding::own_new_target(c);
    if target.to_bits() == crate::value::TAG_UNDEFINED {
        module_throw_plain_type_error(
            "Class constructor NodeEnvironmentFlagsSet cannot be invoked without 'new'",
        );
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let array = scope.root_nanbox_f64(array);
    let proto = scope.root_nanbox_f64(crate::object::js_function_prototype_value_for_read(target));
    let set = scope.root_nanbox_f64(module_set_value(&[]));
    let entries = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(
        crate::set::js_set_from_iterable(array.get_nanbox_f64()) as i64,
    ));
    crate::object::js_object_set_prototype_of(set.get_nanbox_f64(), proto.get_nanbox_f64());
    flag_data(
        set.get_nanbox_f64(),
        array.get_nanbox_f64(),
        entries.get_nanbox_f64(),
    );
    set.get_nanbox_f64()
}

extern "C" fn allowed_flags_add(_: *const ClosureHeader, this: JsThis) -> f64 {
    this.as_f64()
}
extern "C" fn allowed_flags_delete(_: *const ClosureHeader, _: JsThis) -> f64 {
    f64::from_bits(crate::value::TAG_FALSE)
}
extern "C" fn allowed_flags_clear(_: *const ClosureHeader, _: JsThis) -> f64 {
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

// Node counts the option list before Set insertion coalesces aliases.
fn flags_field(this: JsThis, name: &str) -> f64 {
    let v = JSValue::from_bits(this.as_f64().to_bits());
    if v.is_undefined() || v.is_null() {
        throw_flags_receiver_error(this.as_f64());
    }
    let symbol = flags_symbol();
    let data = unsafe { crate::symbol::js_object_get_symbol_property(this.as_f64(), symbol) };
    if !JSValue::from_bits(data.to_bits()).is_pointer() {
        throw_flags_receiver_error(this.as_f64());
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let data = scope.root_nanbox_f64(data);
    let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
    crate::object::field_get_set::ic_miss::js_object_get_field_by_name_boxed(
        data.get_nanbox_f64(),
        key,
    )
}

fn flags_array(this: JsThis) -> f64 {
    let array = flags_field(this, "array");
    if !crate::array::is_array_value_bits(array.to_bits()) {
        module_throw_plain_type_error("Invalid flag list");
    }
    array
}

extern "C" fn allowed_flags_size(_: *const ClosureHeader, this: JsThis) -> f64 {
    crate::array::js_array_length(JSValue::from_bits(flags_array(this).to_bits()).as_pointer())
        as f64
}

extern "C" fn allowed_flags_foreach(
    _: *const ClosureHeader,
    this: JsThis,
    cb: f64,
    this_arg: f64,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let owner = scope.root_nanbox_f64(this.as_f64());
    let cb = scope.root_nanbox_f64(cb);
    let arg = scope.root_nanbox_f64(this_arg);
    let array = scope.root_nanbox_f64(flags_array(this));
    let ptr =
        || JSValue::from_bits(array.get_nanbox_u64()).as_pointer::<crate::array::ArrayHeader>();
    for i in 0..crate::array::js_array_length(ptr()) {
        let v = crate::array::js_array_get_f64(ptr(), i);
        let args = [v, v, owner.get_nanbox_f64()];
        unsafe {
            crate::closure::native_call_value_this(
                cb.get_nanbox_f64(),
                JsThis::from_f64(arg.get_nanbox_f64()),
                args.as_ptr(),
                args.len(),
            );
        }
    }
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

extern "C" fn allowed_flags_values(_: *const ClosureHeader, this: JsThis) -> f64 {
    let set = flags_entries(this);
    crate::value::js_nanbox_pointer(crate::collection_iter_object::js_set_values_iter_obj(
        JSValue::from_bits(set.to_bits()).as_pointer(),
    ))
}

extern "C" fn allowed_flags_entries(_: *const ClosureHeader, this: JsThis) -> f64 {
    let set = flags_entries(this);
    crate::value::js_nanbox_pointer(crate::collection_iter_object::js_set_entries_iter_obj(
        JSValue::from_bits(set.to_bits()).as_pointer(),
    ))
}

/// The members a key stands for in `NodeEnvironmentFlagsSet.prototype.has`
/// (lib/internal/process/per_thread.js): underscores read as dashes; a key
/// with a leading dash is looked up as it is, less a trailing `=value`; a key
/// without one names a flag by its bare name, so it stands for the `--` and
/// the `-` spelling.
fn allowed_flags_lookups(key: &str) -> Vec<String> {
    let key = key.replace('_', "-");
    if key.starts_with('-') {
        // `/=.*$/`: the first `=` whose rest holds no line terminator.
        let cut = key
            .match_indices('=')
            .map(|(i, _)| i)
            .find(|&i| !key[i..].contains(['\n', '\r', '\u{2028}', '\u{2029}']));
        return vec![match cut {
            Some(i) => key[..i].to_string(),
            None => key,
        }];
    }
    vec![format!("--{key}"), format!("-{key}")]
}

fn flags_entries(this: JsThis) -> f64 {
    let entries = flags_field(this, "set");
    let value = JSValue::from_bits(entries.to_bits());
    if !value.is_pointer() || crate::set::resolve_set_receiver(value.as_pointer()).is_null() {
        module_throw_plain_type_error("Invalid flag iterator");
    }
    entries
}

extern "C" fn allowed_flags_has(closure: *const ClosureHeader, this: JsThis, key: f64) -> f64 {
    let hit = module_value_to_string(key).is_some_and(|key| {
        let scope = crate::gc::RuntimeHandleScope::new();
        let dashed = key.starts_with(['-', '_']);
        let list = scope.root_nanbox_f64(if dashed {
            flags_array(this)
        } else {
            crate::closure::js_closure_get_capture_f64(closure, 0)
        });
        allowed_flags_lookups(&key).iter().any(|name| {
            let name = module_string_value(name);
            let value = JSValue::from_bits(list.get_nanbox_u64());
            if dashed {
                crate::array::js_array_includes_jsvalue(value.as_pointer(), name, 0., 0) != 0
            } else {
                crate::set::js_set_has(value.as_pointer(), name) != 0
            }
        })
    });
    f64::from_bits(if hit {
        crate::value::TAG_TRUE
    } else {
        crate::value::TAG_FALSE
    })
}

/// Node's own message: `this[kInternal].array` read off a receiver without the
/// store.
fn throw_flags_receiver_error(this: f64) -> ! {
    let jv = crate::value::JSValue::from_bits(this.to_bits());
    let message = if jv.is_undefined() || jv.is_null() {
        let what = if jv.is_null() { "null" } else { "undefined" };
        format!("Cannot read properties of {what} (reading 'Symbol(internal properties)')")
    } else {
        "Cannot read properties of undefined (reading 'array')".to_string()
    };
    crate::object::object_ops::throw_object_type_error(message.as_bytes())
}

#[cfg(test)]
mod realm_storage_tests {
    include!(concat!(env!("OUT_DIR"), "/realm_set_storage_test.rs"));
}

#[cfg(test)]
mod node_release_tests {
    use crate::value::JSValue;

    fn text(value: f64) -> String {
        let mut scratch = [0u8; crate::value::SHORT_STRING_MAX_LEN];
        let (pointer, length) =
            crate::string::str_bytes_from_jsvalue(value, &mut scratch).expect("a string");
        let bytes = if length == 0 {
            &[][..]
        } else {
            unsafe { std::slice::from_raw_parts(pointer, length as usize) }
        };
        String::from_utf8(bytes.to_vec()).unwrap()
    }

    fn field(object: f64, name: &str) -> f64 {
        let pointer =
            (object.to_bits() & crate::value::POINTER_MASK) as *const crate::object::ObjectHeader;
        let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
        crate::object::js_object_get_field_by_name_f64(pointer, key)
    }

    /// `process.version`, `process.versions` and `process.release` describe
    /// one Node 24 release.
    #[test]
    fn process_version_versions_and_release_agree_on_node_24() {
        let version = text(f64::from_bits(
            JSValue::string_ptr(crate::os::js_process_version()).bits(),
        ));
        assert!(version.starts_with("v24."), "{version}");
        let versions = crate::os::js_process_versions();
        assert_eq!(text(field(versions, "node")), version[1..]);
        assert_eq!(text(field(versions, "modules")), "137");
        assert_eq!(
            text(field(versions, "napi")),
            perry_abi::node_release::NAPI_VERSION.to_string()
        );
        assert!(text(field(versions, "v8")).starts_with("13.6."));
        let release = super::process_release_value();
        assert_eq!(text(field(release, "name")), "node");
    }
}

#[cfg(test)]
mod allowed_flags_lookup_tests {
    use super::allowed_flags_lookups;

    #[test]
    fn a_key_stands_for_the_members_node_looks_up() {
        assert_eq!(allowed_flags_lookups("inspect"), ["--inspect", "-inspect"]);
        assert_eq!(
            allowed_flags_lookups("inspect_brk"),
            ["--inspect-brk", "-inspect-brk"]
        );
        assert_eq!(allowed_flags_lookups("r"), ["--r", "-r"]);
        assert_eq!(allowed_flags_lookups("--inspect_brk"), ["--inspect-brk"]);
        assert_eq!(allowed_flags_lookups("_r"), ["-r"]);
        assert_eq!(allowed_flags_lookups("-r=x"), ["-r"]);
        assert_eq!(
            allowed_flags_lookups("--max_old_space_size=1=2"),
            ["--max-old-space-size"]
        );
        assert_eq!(allowed_flags_lookups("--inspect=a\nb"), ["--inspect=a\nb"]);
        // A value is stripped only from a dashed key.
        assert_eq!(
            allowed_flags_lookups("inspect=1"),
            ["--inspect=1", "-inspect=1"]
        );
    }
}
