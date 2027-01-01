use super::wrapper_libs::resolve_prebuilt_ext_libs;
use super::*;

use crate::OutputFormat;
use crate::commands::stdlib_features::compute_required_features;

use super::super::dynamic_code::DynamicGroup;
use super::super::{CompilationContext, find_perry_workspace_root, rust_target_triple};

// The env guard now lives at crate root so tests OUTSIDE this module — which
// read `PATH` while these tests swap it — can take the same lock.
use crate::test_env_lock::env_lock;

fn set_env_var(key: &str, value: Option<&str>) {
    match value {
        Some(value) => unsafe { std::env::set_var(key, value) },
        None => unsafe { std::env::remove_var(key) },
    }
}

#[test]
fn missing_ext_archive_names_emitted_symbols_and_their_providers() {
    let emitted = BTreeSet::from([
        "js_bun_tcp_nm_install".to_string(),
        "js_ext_http_nm_install".to_string(),
        "js_bun_transpiler_create".to_string(),
    ]);
    let archive = |name: &str| {
        let triple = rust_target_triple(None);
        super::super::well_known::ext_staticlib_filename(name, triple)
    };
    let definitions = HashSet::new();
    let missing = missing_ext_archive_diagnostics(&emitted, &definitions, &[], None);
    assert_eq!(missing.len(), 2);
    assert!(missing.iter().any(|line| {
        line.contains("js_bun_tcp_nm_install")
            && line.contains(&archive("perry_stdlib"))
            && line.contains("cargo build --release -p perry-stdlib-static")
    }));
    assert!(missing.iter().any(|line| {
        line.contains("js_bun_transpiler_create")
            && line.contains(&archive("perry_ext_bun"))
            && line.contains("cargo build --release -p perry-ext-bun")
    }));

    let resolved = [PathBuf::from("/archive").join(archive("perry_ext_bun"))];
    let definitions = HashSet::from(["js_bun_tcp_nm_install", "js_ext_http_nm_install"]);
    assert!(missing_ext_archive_diagnostics(&emitted, &definitions, &resolved, None).is_empty());
}

#[test]
fn web_streams_remain_bundled_when_well_known_wrappers_are_enabled() {
    let _guard = env_lock();
    let old_disable_well_known = std::env::var("PERRY_DISABLE_WELL_KNOWN").ok();
    set_env_var("PERRY_DISABLE_WELL_KNOWN", None);
    let routing = native_routing();
    set_env_var(
        "PERRY_DISABLE_WELL_KNOWN",
        old_disable_well_known.as_deref(),
    );

    assert_eq!(routing.wrapper("streams"), None);
    assert!(!routing.unprovided("streams"));
    assert!(
        crate::commands::stdlib_features::module_to_features("streams")
            .contains(&"bundled-streams")
    );
}

/// The emitted-FFI → link derivation resolves to real well-known bindings.
/// The codegen prefix net routes `js_bun_transpiler_*` to these
/// binding keys; each must exist in the shipped `well_known_bindings.toml`
/// and map to its `perry-ext-*` crate, or the driver's routing loop would
/// silently drop the flip.
#[test]
fn ext_prefix_binding_keys_resolve_to_wrapper_crates() {
    {
        let (key, krate) = ("perry/bun-transpiler", "perry-ext-bun");
        let binding = super::super::well_known::lookup_well_known(key)
            .unwrap_or_else(|| panic!("`{key}` must be a well-known binding"));
        assert_eq!(binding.krate, krate, "binding `{key}` routes to `{krate}`");
    }
}

#[test]
fn external_net_transport_keeps_tls_provider_without_bundled_net() {
    let mut features = std::collections::BTreeSet::from(["bundled-net", "tls"]);
    super::driver::finalize_tls_transport_features(&mut features, true, true, true);
    assert_eq!(
        features,
        std::collections::BTreeSet::from(["external-net-tls"]),
        "external net/http must keep TLS preflight without duplicate bundled-net symbols"
    );
}

#[test]
fn external_net_transport_without_tls_links_no_tls_provider() {
    let mut features = std::collections::BTreeSet::from(["bundled-net", "tls"]);
    super::driver::finalize_tls_transport_features(&mut features, false, true, false);
    assert!(
        features.is_empty(),
        "a net or child_process program must not install the TLS adapters: {features:?}"
    );
}

#[test]
fn direct_tls_without_external_transport_keeps_legacy_umbrella() {
    let mut features = std::collections::BTreeSet::new();
    super::driver::finalize_tls_transport_features(&mut features, true, false, true);
    assert_eq!(features, std::collections::BTreeSet::from(["tls"]));
}

#[test]
fn child_process_links_net_without_calling_its_install_hook() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut ctx = CompilationContext::new(dir.path().to_path_buf());
    assert!(!well_known_iteration_set(&ctx).contains("net"));
    ctx.uses_child_process = true;
    assert!(
        well_known_iteration_set(&ctx).contains("net"),
        "a child's stdio pipes are net sockets, so net is linked"
    );
    assert!(
        !program_module_set(&ctx).contains("net"),
        "the entry does not install net: the runtime does at the first pipe socket"
    );
}

#[test]
fn builtin_fetch_usage_does_not_synthesize_well_known_fetch() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut ctx = CompilationContext::new(dir.path().to_path_buf());
    ctx.uses_fetch = true;

    let modules = well_known_iteration_set(&ctx);

    assert!(
        !modules.contains("fetch"),
        "built-in Web Fetch should stay on perry-stdlib so erased-type dispatch shares the constructor registry"
    );
}

#[test]
fn node_test_usage_enables_mod_node_test_cross_feature() {
    // The `node:test` runner is the only retainer of the JSON serializer in an
    // otherwise plain program (`test::snapshot::assert_snapshot` calls
    // `js_json_stringify_full`), so it sits behind `mod-node-test`. Codegen
    // emits a direct `js_node_submod_install_test` call for any program that
    // imports it, so the gate MUST be on whenever that call is emitted or the
    // link dies with an undefined symbol.
    let dir = tempfile::tempdir().expect("tempdir");
    let empty_features: std::collections::BTreeSet<&'static str> =
        std::collections::BTreeSet::new();

    let mut with_test = CompilationContext::new(dir.path().to_path_buf());
    with_test.uses_node_test = true;
    let cross_on = auto_optimized_cross_features(&with_test, &empty_features, &[]);
    assert!(
        cross_on.iter().any(|f| f == "perry-runtime/mod-node-test"),
        "node:test usage should enable mod-node-test, got {cross_on:?}"
    );
    assert!(
        cross_on.iter().any(|f| f == "perry-runtime/proxy"),
        "mock.property returns a Proxy, got {cross_on:?}"
    );

    let without = CompilationContext::new(dir.path().to_path_buf());
    let cross_off = auto_optimized_cross_features(&without, &empty_features, &[]);
    assert!(
        !cross_off.iter().any(|f| f == "perry-runtime/mod-node-test"),
        "no node:test usage should leave mod-node-test off, got {cross_off:?}"
    );

    // `process.getBuiltinModule("node:test")` resolves at runtime, so the
    // runner has to be present even though no import statement names it.
    let mut dynamic = CompilationContext::new(dir.path().to_path_buf());
    dynamic.uses_get_builtin_module = true;
    let cross_dynamic = auto_optimized_cross_features(&dynamic, &empty_features, &[]);
    assert!(
        cross_dynamic
            .iter()
            .any(|f| f == "perry-runtime/mod-node-test"),
        "getBuiltinModule should enable mod-node-test, got {cross_dynamic:?}"
    );
}

#[test]
fn http2_import_enables_http2_constants_cross_feature() {
    // #6468: importing `node:http2` records "http2" in `native_module_imports`,
    // which must flip on `perry-runtime/mod-http2-constants` so the constant
    // tables (`node_http2_constants`) are linked. A program that never imports
    // it must leave the feature off so the tables dead-strip.
    let dir = tempfile::tempdir().expect("tempdir");
    let empty_features: std::collections::BTreeSet<&'static str> =
        std::collections::BTreeSet::new();

    let mut with_http2 = CompilationContext::new(dir.path().to_path_buf());
    with_http2.native_module_imports.insert("http2".to_string());
    let cross_on = auto_optimized_cross_features(&with_http2, &empty_features, &[]);
    assert!(
        cross_on
            .iter()
            .any(|f| f == "perry-runtime/mod-http2-constants"),
        "http2 import should enable mod-http2-constants, got {cross_on:?}"
    );

    let without = CompilationContext::new(dir.path().to_path_buf());
    let cross_off = auto_optimized_cross_features(&without, &empty_features, &[]);
    assert!(
        !cross_off
            .iter()
            .any(|f| f == "perry-runtime/mod-http2-constants"),
        "no http2 import should leave mod-http2-constants off, got {cross_off:?}"
    );

    let mut dynamic = CompilationContext::new(dir.path().to_path_buf());
    dynamic.uses_get_builtin_module = true;
    let dynamic_features = auto_optimized_cross_features(&dynamic, &empty_features, &[]);
    assert!(
        dynamic_features
            .iter()
            .any(|f| f == "perry-runtime/mod-http2-constants"),
        "getBuiltinModule should enable mod-http2-constants, got {dynamic_features:?}"
    );
}

#[test]
fn forced_well_known_env_extends_iteration_set() {
    let _guard = env_lock();
    let old_force_well_known = std::env::var("PERRY_FORCE_WELL_KNOWN").ok();

    set_env_var(
        "PERRY_FORCE_WELL_KNOWN",
        Some("http, node:net perry/websocket definitely-not-real"),
    );
    let ctx = CompilationContext::new(std::env::current_dir().expect("cwd"));
    let modules = well_known_iteration_set(&ctx);

    set_env_var("PERRY_FORCE_WELL_KNOWN", old_force_well_known.as_deref());

    assert!(modules.contains("http"));
    assert!(modules.contains("net"));
    assert!(modules.contains("perry/websocket"));
    assert!(!modules.contains("node:net"));
    assert!(!modules.contains("definitely-not-real"));
}

#[test]
fn prebuilt_well_known_archives_resolve_through_perry_lib_dir() {
    let _guard = env_lock();
    let old_lib_dir = std::env::var("PERRY_LIB_DIR").ok();
    let old_runtime_dir = std::env::var("PERRY_RUNTIME_DIR").ok();
    let old_disable_well_known = std::env::var("PERRY_DISABLE_WELL_KNOWN").ok();

    let dir = tempfile::tempdir().expect("tempdir");
    let binding = super::super::well_known::lookup_well_known("perry/bun-transpiler")
        .expect("a binding with an archive of its own");
    let archive = dir
        .path()
        .join(super::super::well_known::ext_staticlib_filename(
            &binding.archive,
            rust_target_triple(None),
        ));
    std::fs::write(&archive, b"!<arch>\n").expect("write fake archive");

    set_env_var(
        "PERRY_LIB_DIR",
        Some(dir.path().to_str().expect("utf8 temp path")),
    );
    set_env_var("PERRY_RUNTIME_DIR", None);
    set_env_var("PERRY_DISABLE_WELL_KNOWN", None);

    let mut ctx = CompilationContext::new(dir.path().to_path_buf());
    ctx.native_module_imports
        .insert("perry/bun-transpiler".to_string());
    let libs = resolve_prebuilt_ext_libs(&routed_modules(&ctx), None, OutputFormat::Json);

    set_env_var("PERRY_LIB_DIR", old_lib_dir.as_deref());
    set_env_var("PERRY_RUNTIME_DIR", old_runtime_dir.as_deref());
    set_env_var(
        "PERRY_DISABLE_WELL_KNOWN",
        old_disable_well_known.as_deref(),
    );

    assert!(
        libs.contains(&archive),
        "expected the well-known libs to include {archive:?}, got {libs:?}"
    );
}

/// tokio lane L4: a `tls` import routes `net` — the TLS client and every
/// client TLSSocket method are perry-ext-net's, and bundled `net` is gone.
#[test]
fn tls_import_routes_net_wrapper() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut ctx = CompilationContext::new(dir.path().to_path_buf());
    ctx.native_module_imports.insert("node:tls".to_string());
    // `well_known_iteration_set` reads PERRY_FORCE_WELL_KNOWN, which other
    // tests in this binary mutate; hold the env lock across the read.
    let _guard = env_lock();
    assert!(well_known_iteration_set(&ctx).contains("net"));
}

/// An `https` socket is a perry-ext-net TLSSocket: the entry installs `net`,
/// whose hook arms the TLS members (`authorized`, `isSessionReused`).
#[test]
fn https_import_installs_net() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut ctx = CompilationContext::new(dir.path().to_path_buf());
    ctx.native_module_imports.insert("node:https".to_string());
    let _guard = env_lock();
    assert!(program_module_set(&ctx).contains("net"));
}

/// tokio lane L4: perry-stdlib's bundled `net` / `ws` copies are deleted, so
/// PERRY_DISABLE_WELL_KNOWN=1 must still route those two wrappers (there is
/// no copy to revert to; the stdlib archive holds them) while every other binding keeps
/// reverting to perry-stdlib (`events` has no wrapper at all: #10508).
#[test]
fn disabled_flip_still_routes_sole_provider_wrappers() {
    let _guard = env_lock();
    let saved: Vec<_> = [
        "PERRY_LIB_DIR",
        "PERRY_RUNTIME_DIR",
        "PERRY_DISABLE_WELL_KNOWN",
    ]
    .iter()
    .map(|k| (*k, std::env::var(k).ok()))
    .collect();

    let dir = tempfile::tempdir().expect("tempdir");
    set_env_var("PERRY_LIB_DIR", dir.path().to_str());
    set_env_var("PERRY_RUNTIME_DIR", None);
    set_env_var("PERRY_DISABLE_WELL_KNOWN", Some("1"));

    let mut ctx = CompilationContext::new(dir.path().to_path_buf());
    for module in ["net", "perry/websocket", "events"] {
        ctx.native_module_imports.insert(module.to_string());
    }
    let routed = super::routed_modules(&ctx);
    let libs = resolve_prebuilt_ext_libs(&routed, None, OutputFormat::Json);

    for (key, value) in &saved {
        set_env_var(key, value.as_deref());
    }

    assert!(libs.is_empty(), "{libs:?}");
    assert_eq!(
        routed,
        std::collections::BTreeSet::from(["net".to_string(), "perry/websocket".to_string()])
    );
    assert!(super::wrapper_is_sole_provider("node:net"));
    assert!(!super::wrapper_is_sole_provider("tls"));
}

/// Regression: the auto-optimize rebuild must always include
/// `perry-runtime/keepalive-anchors` in the cross-feature set. #6917 gated
/// the `#[used]` keepalive anchors behind the feature and only enabled it for
/// the bitcode-LTO path, under the assumption that the classic link path
/// "keeps every reachable runtime symbol via real undefined references from
/// the program's objects." That assumption is wrong: `#[unsafe(no_mangle)] pub extern
/// "C" fn` symbols that are only called from codegen (not from within the
/// perry-runtime crate) are dead-code-eliminated during staticlib archive
/// creation when no `#[used]` anchor pins them. The resulting
/// `libperry_runtime.a` is missing core symbols (`js_box_release`,
/// `js_bool_box_release`, `js_closure_set_box_capture_ptr`,
/// `js_link_path_module_parent`) and programs whose codegen emits calls to
/// them fail to link with "Undefined symbols for architecture arm64."
#[test]
fn auto_optimize_always_includes_keepalive_anchors() {
    let dir = tempfile::tempdir().expect("tempdir");
    let empty_features: std::collections::BTreeSet<&'static str> =
        std::collections::BTreeSet::new();
    let ctx = CompilationContext::new(dir.path().to_path_buf());
    let cross = auto_optimized_cross_features(&ctx, &empty_features, &[]);
    assert!(
        cross.iter().any(|f| f == "perry-runtime/keepalive-anchors"),
        "auto_optimized_cross_features must always include \
         perry-runtime/keepalive-anchors so codegen-only #[unsafe(no_mangle)] symbols \
         survive into the staticlib archive, got {cross:?}"
    );
}

#[test]
fn bun_usage_enables_cli_utility_runtime_pack() {
    let dir = tempfile::tempdir().expect("tempdir");
    let empty_features: std::collections::BTreeSet<&'static str> =
        std::collections::BTreeSet::new();
    let mut imported = CompilationContext::new(dir.path().to_path_buf());
    imported.native_module_imports.insert("bun".to_string());
    let imported_features = auto_optimized_cross_features(&imported, &empty_features, &[]);
    assert!(
        imported_features
            .iter()
            .any(|feature| feature == "perry-runtime/bun-cli-utils"),
        "a bun import must retain #9600's runtime backends: {imported_features:?}"
    );

    let mut platform = CompilationContext::new(dir.path().to_path_buf());
    platform.bun_platform = true;
    let platform_features = auto_optimized_cross_features(&platform, &empty_features, &[]);
    assert!(
        platform_features
            .iter()
            .any(|feature| feature == "perry-runtime/bun-cli-utils"),
        "--platform bun must retain #9600's runtime backends: {platform_features:?}"
    );
}

/// The prebuilt stdlib carries the `external-*` adapters (#10466): an `http`
/// import installs the ones a routed perry-ext-http needs, links the prebuilt
/// wrapper, and builds nothing.
#[test]
fn http_import_installs_the_external_adapters_of_the_prebuilt_stdlib() {
    let _guard = env_lock();
    let saved: Vec<_> = [
        "PERRY_LIB_DIR",
        "PERRY_RUNTIME_DIR",
        "PERRY_DISABLE_WELL_KNOWN",
    ]
    .iter()
    .map(|k| (*k, std::env::var(k).ok()))
    .collect();
    let dir = tempfile::tempdir().expect("tempdir");
    set_env_var("PERRY_LIB_DIR", dir.path().to_str());
    set_env_var("PERRY_RUNTIME_DIR", None);
    set_env_var("PERRY_DISABLE_WELL_KNOWN", None);
    let mut ctx = CompilationContext::new(dir.path().to_path_buf());
    ctx.native_module_imports.insert("http".to_string());
    let libs = build_optimized_libs(&ctx, None, &[], OutputFormat::Json, 0);
    for (key, value) in &saved {
        set_env_var(key, value.as_deref());
    }

    let crate::commands::stdlib_installs::FeatureInstalls::Selected(installs) =
        &libs.stdlib_installs
    else {
        panic!("a prebuilt link selects its stdlib installs");
    };
    for adapter in [
        "external-http-client-pump",
        "external-http-server-pump",
        "external-net-tls",
    ] {
        assert!(installs.contains(adapter), "{adapter}: {installs:?}");
    }
    // The wrappers are in the stdlib archive: no other one joins the link.
    assert!(
        libs.well_known_libs.is_empty(),
        "{:?}",
        libs.well_known_libs
    );
}

#[test]
fn a_prebuilt_link_keeps_the_value_groups() {
    let _guard = env_lock();
    let dir = tempfile::tempdir().expect("tempdir");
    let ctx = CompilationContext::new(dir.path().to_path_buf());
    let libs = build_optimized_libs(&ctx, None, &[], OutputFormat::Json, 0);
    let crate::commands::stdlib_installs::FeatureInstalls::Selected(installs) =
        &libs.runtime_installs
    else {
        panic!("a prebuilt link selects its runtime installs");
    };
    for group in [
        "byte-dispatch",
        "promise-api",
        "iterator-helpers",
        "string-dispatch",
        "collection-dispatch",
        "object-statics",
        "object-values",
        "native-globals",
    ] {
        assert!(installs.contains(group), "{group}: {installs:?}");
    }
}

/// Regression: a program that references `WebAssembly.*` must get the
/// `perry-runtime/wasm-host` cross feature so the runtime archive carries
/// `js_webassembly_*` symbol definitions. Without it the link fails with
/// `_js_webassembly_module_new` undefined (issue #76).
#[test]
fn wasm_usage_enables_wasm_host_cross_feature() {
    let workspace_root = find_perry_workspace_root().expect("workspace root");
    let mut ctx = CompilationContext::new(workspace_root);
    ctx.needs_wasm_runtime = true;

    let features = compute_required_features(
        &ctx.native_module_imports,
        ctx.uses_fetch,
        ctx.uses_crypto_builtins,
    );
    let cross = auto_optimized_cross_features(&ctx, &features, &[]);
    assert!(
        cross.iter().any(|f| f == "perry-runtime/wasm-host"),
        "needs_wasm_runtime=true must add perry-runtime/wasm-host to the \
         cross-feature set so the runtime archive defines js_webassembly_* \
         symbols; got: {cross:?}"
    );
}

/// Regression: a program that does NOT reference `WebAssembly.*` must NOT
/// get the `perry-runtime/wasm-host` cross feature — non-wasm programs
/// don't pay for wasmi (the feature is deliberately kept out of `default`).
#[test]
fn non_wasm_usage_does_not_enable_wasm_host_cross_feature() {
    let workspace_root = find_perry_workspace_root().expect("workspace root");
    let ctx = CompilationContext::new(workspace_root);

    let features = compute_required_features(
        &ctx.native_module_imports,
        ctx.uses_fetch,
        ctx.uses_crypto_builtins,
    );
    let cross = auto_optimized_cross_features(&ctx, &features, &[]);
    assert!(
        !cross.iter().any(|f| f == "perry-runtime/wasm-host"),
        "needs_wasm_runtime=false must NOT add perry-runtime/wasm-host — \
         non-wasm programs must not link the wasmi host; got: {cross:?}"
    );
}

#[test]
fn intl_namespace_usage_installs_the_locale_canonicalizer() {
    if ran_in_isolated_child("intl_namespace_usage_installs_the_locale_canonicalizer") {
        return;
    }
    let workspace_root = find_perry_workspace_root().expect("workspace root");
    let empty_features = std::collections::BTreeSet::new();
    let has_locale = |ctx: &CompilationContext| {
        auto_optimized_cross_features(ctx, &empty_features, &[])
            .iter()
            .any(|f| f == "perry-runtime/intl-locale")
    };
    let mut intl = CompilationContext::new(workspace_root.clone());
    intl.uses_intl_namespace = true;
    assert!(
        has_locale(&intl),
        "an Intl constructor canonicalizes its locales"
    );
    assert!(!has_locale(&CompilationContext::new(workspace_root)));
}

#[test]
fn gc_instrument_knobs_match_the_runtime() {
    // The compiler decides whether to link the instruments; the runtime aborts
    // when a knob it cannot serve is set. Both must name the same knobs.
    let root = super::super::find_perry_workspace_root().unwrap();
    let src =
        std::fs::read_to_string(root.join("crates/perry-runtime/src/gc/instruments.rs")).unwrap();
    let start = src.find("INSTRUMENT_KNOBS: &[&str] = &[").unwrap();
    let end = start + src[start..].find("];").unwrap();
    let runtime: Vec<&str> = src[start..end].split('"').skip(1).step_by(2).collect();
    assert_eq!(runtime, super::features::GC_INSTRUMENT_KNOBS);
}

#[test]
fn hot_diag_knobs_match_the_runtime() {
    // #10572: same pairing as the GC instruments, for `hot_diag`'s probes.
    let root = super::super::find_perry_workspace_root().unwrap();
    let src = std::fs::read_to_string(root.join("crates/perry-runtime/src/hot_diag.rs")).unwrap();
    let start = src.find("HOT_DIAG_KNOBS: &[&str] = &[").unwrap();
    let end = start + src[start..].find("];").unwrap();
    let runtime: Vec<&str> = src[start..end].split('"').skip(1).step_by(2).collect();
    assert_eq!(runtime, super::features::HOT_DIAG_KNOBS);
}

/// Decision 69: codegen and the linker read ONE routing decision. For each
/// representative import, in both modes and with the flip on and off, the
/// install symbol codegen emits for the module's namespace, the entry
/// prologue's wrapper hooks and the wrapper calls codegen may emit must name
/// exactly the wrapper archives the linker links: auto mode links the
/// archives of `routed_modules` (driver.rs), no-auto mode what
/// `resolve_prebuilt_ext_libs` finds for them.
#[test]
fn codegen_install_symbols_match_the_linked_wrappers() {
    let _guard = env_lock();
    let saved: Vec<_> = [
        "PERRY_LIB_DIR",
        "PERRY_RUNTIME_DIR",
        "PERRY_DISABLE_WELL_KNOWN",
        "PERRY_NO_AUTO_OPTIMIZE",
        "PERRY_FORCE_WELL_KNOWN",
    ]
    .iter()
    .map(|k| (*k, std::env::var(k).ok()))
    .collect();

    let modules = ["http", "node:https", "net", "zlib", "perry/websocket"];
    let dir = tempfile::tempdir().expect("tempdir");
    for module in modules {
        let binding = super::super::well_known::lookup_well_known(module).expect("binding");
        assert!(binding.in_stdlib_archive(), "{module}");
    }
    set_env_var("PERRY_LIB_DIR", dir.path().to_str());
    set_env_var("PERRY_RUNTIME_DIR", None);
    set_env_var("PERRY_FORCE_WELL_KNOWN", None);

    // Wrapper symbols codegen emits for each module beyond its install.
    let wrapper_calls = [
        ("http", "js_node_http_create_server_with_options"),
        ("net", "js_ext_net_nm_install"),
    ];
    let mut rows = Vec::new();
    for no_auto in [false, true] {
        for flip in [true, false] {
            set_env_var("PERRY_NO_AUTO_OPTIMIZE", no_auto.then_some("1"));
            set_env_var("PERRY_DISABLE_WELL_KNOWN", (!flip).then_some("1"));
            let mut ctx = CompilationContext::new(dir.path().to_path_buf());
            for module in modules {
                ctx.native_module_imports.insert(module.to_string());
            }
            let routing = &ctx.native_routing;
            let routed = routed_modules(&ctx);
            // The wrappers the program links, by lib stem: all of these are in
            // the stdlib archive, which every routed program links.
            let linked: std::collections::BTreeSet<String> = routed
                .iter()
                .map(|m| {
                    super::super::well_known::lookup_well_known(m)
                        .unwrap()
                        .lib
                        .clone()
                })
                .collect();
            let lib_of = |m: &str| {
                super::super::well_known::lookup_well_known(m)
                    .unwrap()
                    .lib
                    .clone()
            };
            for module in modules {
                let install = routing.install_symbol(module);
                let hook = perry_codegen::ext_registry::wrapper_install_hook(&lib_of(module));
                if linked.contains(&lib_of(module)) && hook.is_some() {
                    assert_eq!(
                        install, hook,
                        "{module} (no_auto={no_auto}, flip={flip}): its wrapper is linked, \
                         so its namespace must install the wrapper's hook"
                    );
                } else {
                    assert!(
                        install.is_none_or(|s| !s.starts_with("js_ext_")),
                        "{module} (no_auto={no_auto}, flip={flip}): wrapper hook {install:?} \
                         emitted, but the linker links {linked:?}"
                    );
                }
                rows.push(format!("{no_auto} {flip} {module} {install:?}"));
            }
            for (module, symbol) in wrapper_calls {
                assert_eq!(
                    routing.serves(symbol),
                    linked.contains(&lib_of(module)),
                    "{symbol} (no_auto={no_auto}, flip={flip}): linked {linked:?}"
                );
            }
            let hooks = routing
                .wrapper_install_hooks(well_known_iteration_set(&ctx).iter().map(String::as_str));
            let expected_hooks: Vec<String> = linked
                .iter()
                .filter_map(|lib| perry_codegen::ext_registry::wrapper_install_hook(lib))
                .map(str::to_string)
                .collect();
            assert_eq!(hooks, expected_hooks, "no_auto={no_auto}, flip={flip}");
        }
    }

    for (key, value) in &saved {
        set_env_var(key, value.as_deref());
    }

    // The concrete answer, so a change to the decision itself is visible.
    let expect = |no_auto: bool, flip: bool, module: &str| {
        rows.iter()
            .find(|r| r.starts_with(&format!("{no_auto} {flip} {module} ")))
            .unwrap()
            .clone()
    };
    for no_auto in [false, true] {
        assert!(expect(no_auto, true, "http").ends_with("Some(\"js_ext_http_nm_install\")"));
        assert!(expect(no_auto, true, "node:https").ends_with("Some(\"js_ext_http_nm_install\")"));
        assert!(expect(no_auto, false, "http").ends_with("Some(\"js_nm_install_http\")"));
        assert!(expect(no_auto, false, "node:https").ends_with("Some(\"js_nm_install_http\")"));
        for flip in [true, false] {
            assert!(expect(no_auto, flip, "zlib").ends_with("Some(\"js_ext_zlib_nm_install\")"));
            assert!(expect(no_auto, flip, "net").ends_with("Some(\"js_ext_net_nm_install\")"));
            assert!(expect(no_auto, flip, "perry/websocket").ends_with("None"));
        }
    }
}

#[test]
fn missing_http_archive_explains_installed_and_source_options() {
    let emitted = BTreeSet::from(["js_ext_http_nm_install".to_string()]);
    let diagnostics = missing_ext_archive_diagnostics(&emitted, &HashSet::new(), &[], None);
    assert_eq!(diagnostics.len(), 1);
    let message = &diagnostics[0];
    assert!(message.contains("installed Perry"), "{message}");
    assert!(message.contains("matching extension archive"), "{message}");
    assert!(
        message.contains("cargo build --release -p perry-stdlib-static"),
        "{message}"
    );
}

#[test]
fn dynamic_import_options_install_bun_cli_utils() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut with = CompilationContext::new(dir.path().to_path_buf());
    with.uses_dynamic_import_options = true;
    let cross = auto_optimized_cross_features(&with, &std::collections::BTreeSet::new(), &[]);
    assert!(
        cross
            .iter()
            .any(|feature| feature == "perry-runtime/bun-cli-utils")
    );
}

#[test]
fn data_url_dynamic_import_installs_dyn_eval() {
    let dir = tempfile::tempdir().expect("tempdir");
    let empty_features = std::collections::BTreeSet::new();
    let mut with_data_url = CompilationContext::new(dir.path().to_path_buf());
    with_data_url.uses_data_url_dynamic_import = true;
    let cross = auto_optimized_cross_features(&with_data_url, &empty_features, &[]);
    assert!(
        cross.iter().any(|f| f == "perry-runtime/dyn-eval"),
        "data URL modules require the dyn-eval runtime, got {cross:?}"
    );
}

/// Dynamic code installs the `Intl` namespace but not the `Intl.DisplayNames`
/// name tables (about 7 MB): those follow the source text.
#[test]
fn dynamic_code_does_not_install_the_display_name_tables() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut ctx = CompilationContext::new(dir.path().to_path_buf());
    ctx.uses_data_url_dynamic_import = true;
    let selected = |ctx: &CompilationContext, feature: &str| {
        auto_optimized_cross_features(ctx, &BTreeSet::new(), &[])
            .iter()
            .any(|f| f == feature)
    };
    assert!(selected(&ctx, "perry-runtime/dyn-eval"));
    assert!(selected(&ctx, "perry-runtime/intl-namespace"));
    assert!(!selected(&ctx, "perry-runtime/intl-display-names"));
    ctx.uses_intl_display_names = true;
    assert!(selected(&ctx, "perry-runtime/intl-display-names"));
}

/// perry never builds an archive while compiling a program, so the workspace
/// build must produce every archive a program can link: the runtime, the
/// stdlib, the WebAssembly host and every routed wrapper of
/// `well_known_bindings.toml`, in ONE Cargo graph. `default-members` (plain
/// `cargo build`) and the `build-perry` alias (a build that adds packages)
/// are that set.
#[test]
fn default_members_match_the_build_perry_alias() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let Ok(manifest) = std::fs::read_to_string(root.join("Cargo.toml")) else {
        return;
    };
    let Ok(config) = std::fs::read_to_string(root.join(".cargo/config.toml")) else {
        return;
    };
    let manifest: toml::Table = manifest.parse().expect("workspace manifest");
    let config: toml::Table = config.parse().expect("cargo config");
    let members: BTreeSet<String> = manifest["workspace"]["default-members"]
        .as_array()
        .expect("default-members")
        .iter()
        .map(|m| {
            m.as_str()
                .unwrap()
                .trim_start_matches("crates/")
                .to_string()
        })
        .filter(|m| m != "perry-container-compose")
        .collect();
    let alias = config["alias"]["build-perry"].as_array().expect("alias");
    let alias: BTreeSet<String> = alias
        .iter()
        .map(|a| a.as_str().unwrap().to_string())
        .collect::<Vec<_>>()
        .windows(2)
        .filter(|w| w[0] == "-p")
        .map(|w| w[1].clone())
        .collect();
    assert_eq!(
        members, alias,
        "default-members and `cargo build-perry` differ"
    );
    // The instrumented variant builds the same archives, minus the compiler and
    // the WebAssembly host (neither bundles the runtime).
    let instr: BTreeSet<String> = config["alias"]["build-perry-instr"]
        .as_array()
        .expect("instr alias")
        .iter()
        .map(|a| a.as_str().unwrap().to_string())
        .collect::<Vec<_>>()
        .windows(2)
        .filter(|w| w[0] == "-p")
        .map(|w| w[1].clone())
        .collect();
    let mut archives = alias.clone();
    archives.remove("perry");
    archives.remove("perry-wasm-host");
    assert_eq!(
        archives, instr,
        "`cargo build-perry-instr` must build the archives of `cargo build-perry`"
    );
    for required in [
        "perry",
        "perry-runtime-static",
        "perry-stdlib-static",
        "perry-wasm-host",
    ] {
        assert!(
            members.contains(required),
            "{required} missing from default-members"
        );
    }
    let bindings = std::fs::read_to_string(root.join("crates/perry/well_known_bindings.toml"))
        .expect("well_known_bindings.toml");
    let bindings: toml::Table = bindings.parse().expect("bindings");
    let bindings = bindings["bindings"].as_table().expect("[bindings]");
    for binding in bindings.values() {
        // A wrapper in the stdlib archive is built as perry-stdlib-static's
        // dependency (`each_wrapper_is_linked_from_one_archive`).
        if binding.get("archive").is_some() {
            continue;
        }
        if let Some(krate) = binding.get("crate").and_then(|c| c.as_str()) {
            assert!(
                members.contains(krate),
                "routed wrapper {krate} is not built with perry (default-members)"
            );
        }
    }
}

/// The instrumented variant's archives sit beside the default ones as
/// `<name>_instr.<ext>`, runtime, stdlib and wrappers alike, on every OS; the
/// default variant keeps the plain names.
#[test]
fn the_instrumented_variant_names_its_archives_with_an_instr_suffix() {
    use super::features::variant_archive_name_for as name;
    for (default, instr) in [
        ("libperry_runtime.a", "libperry_runtime_instr.a"),
        ("libperry_stdlib.a", "libperry_stdlib_instr.a"),
        ("libperry_ext_http.a", "libperry_ext_http_instr.a"),
        ("perry_runtime.lib", "perry_runtime_instr.lib"),
        ("perry_ext_ws.lib", "perry_ext_ws_instr.lib"),
    ] {
        assert_eq!(name(default, false), default);
        assert_eq!(name(default, true), instr);
    }
    // A name that is not an archive is left alone.
    assert_eq!(name("perry", true), "perry");
}

/// Run this module's test `name` alone in a child test process and report
/// whether this call was the parent (`true`: the child ran it and passed, the
/// caller returns) or the child (`false`: the caller runs the test body).
///
/// Lowering records dynamic-code reach (`perry_hir::has_deferred_dynamic_code_sites`)
/// in process-global state that the driver drains once per compile. Every
/// other test in this binary that lowers a program can leave it set, so a test
/// asserting what a plain program does NOT install must not share their
/// process. The child sees only its own test, without draining anyone's state.
fn ran_in_isolated_child(name: &str) -> bool {
    const CHILD: &str = "PERRY_TEST_ISOLATED_FEATURES_CHILD";
    if std::env::var_os(CHILD).is_some() {
        return false;
    }
    let module = module_path!().split_once("::").unwrap().1;
    let name = format!("{module}::{name}");
    let child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", &name, "--test-threads=1", "--nocapture"])
        .env(CHILD, "1")
        .output()
        .expect("run isolated feature test");
    assert!(
        child.status.success() && String::from_utf8_lossy(&child.stdout).contains("1 passed;"),
        "isolated feature test {name} failed or did not run\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&child.stdout),
        String::from_utf8_lossy(&child.stderr)
    );
    true
}

/// A program with one native addon of the given reach and Node-API imports.
fn addon_context(
    dir: &std::path::Path,
    reach: &[perry_runtime_manifest::NodeApiReach],
    imports: &[&str],
) -> CompilationContext {
    let mut ctx = CompilationContext::new(dir.to_path_buf());
    ctx.native_addons.insert(
        "fixture/addon.node".to_string(),
        crate::commands::compile::NativeAddonModule {
            logical_id: "fixture/addon.node".to_string(),
            package: "fixture".to_string(),
            version: "1.0.0".to_string(),
            source_path: dir.join("addon.node"),
            package_dir: dir.to_path_buf(),
            entry_relative: "addon.node".into(),
            ship_package_payload: true,
            reach: reach.iter().copied().collect(),
            node_api_imports: imports.iter().map(|name| name.to_string()).collect(),
            #[cfg(feature = "target-wasi")]
            wasm_archives: Vec::new(),
        },
    );
    ctx
}

/// Code the whole-program solve does not read can name any member and create
/// a byte cell: the fact removes none of these groups then, and without a
/// fact there is nothing to remove by.
#[test]
fn unseen_code_keeps_byte_cells_and_every_dispatch_group() {
    use crate::commands::stdlib_installs::family_live;
    use perry_runtime_manifest::NodeApiReach;
    use perry_runtime_manifest::families::{RUNTIME_FAMILIES, UNSEEN_CODE_FAMILIES, family_bit};
    use perry_wpfacts::family_reach::{FamilyReach, FamilyVerdict};
    if ran_in_isolated_child("unseen_code_keeps_byte_cells_and_every_dispatch_group") {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let plain = || CompilationContext::new(dir.path().to_path_buf());
    let mut never = perry_wpfacts::ProgramFacts::default();
    never.family_reach = Some(FamilyReach {
        families: RUNTIME_FAMILIES
            .iter()
            .map(|f| FamilyVerdict {
                family: f.id,
                live: false,
                reason: String::new(),
            })
            .collect(),
        ..Default::default()
    });
    let every = UNSEEN_CODE_FAMILIES
        .iter()
        .fold(0, |set, id| set | family_bit(id));
    assert_ne!(every & family_bit("typedarray"), 0);
    assert_ne!(every & family_bit("byte_dispatch"), 0);
    assert_eq!(family_live(Some(&never), &plain()), Some(0));
    let closed = addon_context(dir.path(), &[NodeApiReach::Date], &[]);
    assert_eq!(family_live(Some(&never), &closed), Some(0));

    let open = addon_context(dir.path(), &[NodeApiReach::World], &[]);
    assert_eq!(family_live(Some(&never), &open), Some(every), "open addon");
    let edits: [(&str, fn(&mut CompilationContext)); 4] = [
        ("getBuiltinModule", |ctx| ctx.uses_get_builtin_module = true),
        ("a loader as a value", |ctx| {
            ctx.loads_builtins_by_value = true
        }),
        ("vm", |ctx| {
            ctx.native_module_imports.insert("vm".to_string());
        }),
        ("a data: import", |ctx| {
            ctx.uses_data_url_dynamic_import = true
        }),
    ];
    for (what, edit) in edits {
        let mut ctx = plain();
        edit(&mut ctx);
        assert_eq!(family_live(Some(&never), &ctx), Some(every), "{what}");
        assert_eq!(family_live(None, &ctx), None, "{what}");
    }
    assert_eq!(family_live(None, &plain()), None);
}

/// The host links and exports the Node-API symbols its addons import, and
/// its whole inventory for an open addon (which can look any export up).
#[test]
fn node_api_host_exports_what_its_addons_import() {
    use perry_runtime_manifest::{NodeApiReach, node_api_host_symbols};
    let dir = tempfile::tempdir().unwrap();
    assert!(
        CompilationContext::new(dir.path().to_path_buf())
            .node_api_host_exports()
            .is_empty()
    );
    let closed = addon_context(
        dir.path(),
        &[],
        &["napi_create_int32", "napi_set_named_property"],
    );
    assert_eq!(
        closed.node_api_host_exports(),
        ["napi_create_int32", "napi_set_named_property"]
    );
    let refused = closed.node_api_host_refusals();
    assert_eq!(refused.len() + 2, node_api_host_symbols().count());
    assert!(!refused.contains(&"napi_create_int32"));
    let open = addon_context(dir.path(), &[NodeApiReach::World], &["napi_get_global"]);
    assert_eq!(
        open.node_api_host_exports(),
        node_api_host_symbols().collect::<Vec<_>>()
    );
    assert!(open.node_api_host_refusals().is_empty());
}

#[test]
fn vfs_c_exports_cover_addon_dependencies_without_expanding_node_api() {
    let dir = tempfile::tempdir().unwrap();
    let mut ctx = addon_context(dir.path(), &[], &["napi_create_int32"]);
    assert_eq!(
        ctx.perry_c_host_exports(),
        perry_runtime_manifest::perry_c_host_symbols().collect::<Vec<_>>()
    );
    assert_eq!(ctx.node_api_host_exports(), ["napi_create_int32"]);

    ctx.native_addons.clear();
    assert!(ctx.perry_c_host_exports().is_empty());

    let open = addon_context(
        dir.path(),
        &[perry_runtime_manifest::NodeApiReach::World],
        &[],
    );
    assert_eq!(
        open.perry_c_host_exports(),
        perry_runtime_manifest::perry_c_host_symbols().collect::<Vec<_>>()
    );
}

/// A native addon reaches what its Node-API imports reach. A closed addon
/// links the Node-API host and the subsystems of the values it creates, not
/// every global subsystem; an open one links them all.
#[test]
fn native_addons_install_what_their_imports_reach() {
    if ran_in_isolated_child("native_addons_install_what_their_imports_reach") {
        return;
    }
    use perry_runtime_manifest::NodeApiReach;
    assert!(!perry_hir::has_deferred_dynamic_code_sites());
    let dir = tempfile::tempdir().unwrap();
    let features = BTreeSet::new();
    let with_addon = |reach: &[NodeApiReach]| {
        auto_optimized_cross_features(&addon_context(dir.path(), reach, &[]), &features, &[])
    };
    let has = |cross: &[String], feature: &str| cross.iter().any(|f| f == feature);
    let world = [
        "perry-runtime/temporal",
        "perry-runtime/url-engine",
        "perry-runtime/perf-hooks",
        "perry-runtime/os",
        "perry-runtime/messaging",
        "perry-runtime/event-target",
        "perry-runtime/thread",
        "perry-runtime/async-hooks",
        "perry-runtime/proxy",
        "perry-runtime/proc-ipc",
        "perry-runtime/diagnostics",
        "perry-runtime/global-json",
        "perry-runtime/process-stdio",
    ];
    let values = [
        "perry-runtime/bigint",
        "perry-runtime/date",
        "perry-runtime/typedarray",
    ];
    let closed = with_addon(&[]);
    assert!(has(&closed, "perry-runtime/node-api-host"), "{closed:?}");
    assert!(has(&closed, "perry-runtime/regex-unicode"), "{closed:?}");
    for feature in world.iter().chain(&values) {
        assert!(!has(&closed, feature), "closed addon selected {feature}");
    }
    let dated = with_addon(&[NodeApiReach::Date]);
    assert!(has(&dated, "perry-runtime/date"), "{dated:?}");
    assert!(!has(&dated, "perry-runtime/bigint"), "{dated:?}");
    let open = with_addon(&[NodeApiReach::World]);
    for feature in world.iter().chain(&values) {
        assert!(has(&open, feature), "open addon lacks {feature}: {open:?}");
    }
}

#[test]
fn deserializers_install_regex_without_a_regex_literal() {
    if ran_in_isolated_child("deserializers_install_regex_without_a_regex_literal") {
        return;
    }
    assert!(!perry_hir::has_deferred_dynamic_code_sites());
    let dir = tempfile::tempdir().unwrap();
    let features = BTreeSet::new();
    let plain = CompilationContext::new(dir.path().to_path_buf());
    assert!(
        !auto_optimized_cross_features(&plain, &features, &[])
            .iter()
            .any(|f| f == "perry-runtime/regex-engine")
    );
    for module in ["v8", "worker_threads"] {
        let mut ctx = CompilationContext::new(dir.path().to_path_buf());
        ctx.native_module_imports.insert(module.to_string());
        assert!(
            auto_optimized_cross_features(&ctx, &features, &[])
                .iter()
                .any(|f| f == "perry-runtime/regex-engine")
        );
    }
    let mut ipc = CompilationContext::new(dir.path().to_path_buf());
    ipc.uses_proc_ipc = true;
    assert!(
        auto_optimized_cross_features(&ipc, &features, &[])
            .iter()
            .any(|f| f == "perry-runtime/regex-engine")
    );
}

/// The GC diagnostics (`PERRY_GC_LOG`'s per-collection line, `PERRY_GC_DIAG`,
/// the evacuation verifier) run only in a program whose installer calls
/// `js_runtime_install_diagnostics`. A program selected from its own features
/// (every auto-optimized native link and every WASI link) installs it only when
/// asked: by a diagnostics API in the source, or by one of these knobs set
/// while compiling, as for the instrument knobs. Without the compile-time arm a
/// WASI program run with `PERRY_GC_LOG=1` printed nothing, and the image
/// selftest's moving/full-collection gate could not see its collections.
/// Its "nothing installs" arm reads dynamic-code reach, so it runs alone.
#[test]
fn gc_diagnostic_knobs_set_while_compiling_install_the_gc_diagnostics() {
    if ran_in_isolated_child("gc_diagnostic_knobs_set_while_compiling_install_the_gc_diagnostics") {
        return;
    }
    let _guard = env_lock();
    assert!(!perry_hir::has_deferred_dynamic_code_sites());
    let knobs = [
        "PERRY_GC_DIAG",
        "PERRY_GC_LOG",
        "PERRY_GC_VERIFY_EVACUATION",
    ];
    let saved: Vec<_> = knobs
        .iter()
        .chain(&["PERRY_GC_TRACE"])
        .map(|k| (*k, std::env::var(k).ok()))
        .collect();
    for (knob, _) in &saved {
        set_env_var(knob, None);
    }
    let dir = tempfile::tempdir().expect("tempdir");
    let ctx = CompilationContext::new(dir.path().to_path_buf());
    let installs = || {
        auto_optimized_cross_features(&ctx, &BTreeSet::new(), &[])
            .iter()
            .any(|i| i == "perry-runtime/diagnostics")
    };
    assert!(!installs(), "no knob, no diagnostics API: nothing installs");
    for knob in knobs {
        set_env_var(knob, Some("1"));
        assert!(
            installs(),
            "{knob}=1 while compiling must install the GC diagnostics"
        );
        set_env_var(knob, Some("0"));
        assert!(!installs(), "{knob}=0 is off, as the runtime parses it");
        set_env_var(knob, None);
    }
    for (knob, value) in saved {
        set_env_var(knob, value.as_deref());
    }
}

/// A `net` or `child_process` program links no TLS; a TLS import, the http
/// family, and perry's `upgradeToTLS` on a plain `net` socket each reach it.
#[test]
fn reaches_tls_is_the_tls_family_or_upgrade_to_tls() {
    let dir = tempfile::tempdir().unwrap();
    let program = |modules: &[&str], upgrade: bool| {
        let mut ctx = CompilationContext::new(dir.path().to_path_buf());
        ctx.native_module_imports = modules.iter().map(|m| m.to_string()).collect();
        ctx.uses_upgrade_to_tls = upgrade;
        super::reaches_tls(&ctx)
    };
    assert!(!program(&["net"], false));
    assert!(!program(&["child_process", "events"], false));
    assert!(program(&["net"], true));
    for module in ["tls", "node:https", "http2", "http"] {
        assert!(program(&[module], false), "{module} reaches TLS");
    }
}

#[test]
fn json_install_selection_keeps_native_producers_and_formatting_roots() {
    if ran_in_isolated_child("json_install_selection_keeps_native_producers_and_formatting_roots") {
        return;
    }
    let mut ctx = CompilationContext::new(PathBuf::from("/tmp"));
    let selected =
        |ctx: &CompilationContext| auto_optimized_cross_features(ctx, &BTreeSet::new(), &[]);
    let engine = "perry-runtime/json-engine".to_string();
    let format = "perry-runtime/json-format".to_string();
    assert!(!selected(&ctx).contains(&engine));
    ctx.uses_json_format = true;
    assert!(selected(&ctx).contains(&format));
    assert!(!selected(&ctx).contains(&engine));
    for producer in [
        "tls",
        "http2",
        "stream/consumers",
        "worker_threads",
        "bun",
        "module",
    ] {
        ctx.native_module_imports = BTreeSet::from([producer.to_string()]);
        assert!(selected(&ctx).contains(&engine), "{producer}");
        assert!(
            !selected(&ctx).contains(&format),
            "engine includes formatting"
        );
    }
    // A DOM program produces parsed values only when it says so: the
    // web-runtime closed-DOM proof discharges UI as a producer.
    ctx.native_module_imports.clear();
    ctx.uses_json_format = false;
    ctx.needs_ui = true;
    assert!(selected(&ctx).contains(&engine), "unproven UI stays open");
    ctx.web_dom_is_closed = true;
    assert!(!selected(&ctx).contains(&engine));
    assert!(!selected(&ctx).contains(&format));
    ctx.uses_json_engine = true;
    assert!(selected(&ctx).contains(&engine));
}

/// Whether the closed-DOM proof accepts `source` as the program's only module.
/// No feature detection runs, so a rejection is the walker's own. The State
/// desugar runs as in module collection: it decides the shapes the walk sees.
#[cfg(feature = "target-wasi")]
fn web_dom_proof(source: &str) -> bool {
    let ast = perry_parser::parse_typescript(source, "entry.ts").expect("parse");
    let mut hir = perry_hir::lower_module(&ast, "entry", "/tmp/web-dom/entry.ts").expect("lower");
    perry_transform::state_desugar::run(&mut hir);
    let mut ctx = CompilationContext::new(PathBuf::from("/tmp/web-dom"));
    ctx.native_modules
        .insert(PathBuf::from("/tmp/web-dom/entry.ts"), hir);
    web_dom_is_closed(&ctx)
}

#[cfg(feature = "target-wasi")]
const WEB_DOM_PRELUDE: &str = r##"
import { App, VStack, HStack, Text, Button, State, Spacer, Divider, Toggle, Slider, TextField,
    stateOnChange, stateBindTextNumeric, stateBindVisibility, stateBindTextfield, textSetString,
    textSetColor, textSetFontFamily, textSetFontSize, textSetFontWeight, widgetAddChild,
    widgetSetBackgroundColor, widgetSetBorderColor, widgetSetBorderWidth, setCornerRadius,
    setPadding, widgetSetEdgeInsets, widgetSetEnabled, widgetSetHidden, widgetSetMaxWidth,
    widgetSetOpacity, widgetSetShadow, widgetSetTooltip, Picker, ProgressView, Section, ZStack,
    ScrollView, SecureField, TextArea, ImageSymbol, pickerAddItem, scrollviewSetChild,
    scrollViewSetChild, widgetSetWidth, widgetSetHeight, widgetSetBackgroundGradient,
    buttonSetBordered, textSetDecoration } from "perry/ui";
const count = State(0);
const title = Text("Title");
// A State that no binding consumes is desugared out of the closed shapes.
stateOnChange(count, () => {});
"##;

#[cfg(feature = "target-wasi")]
fn web_dom_fixture(statement: &str) -> String {
    format!(
        "{WEB_DOM_PRELUDE}{statement}\nApp({{ title: \"T\", width: 400, height: 300, body: VStack(8, [title]) }});\n"
    )
}

#[cfg(feature = "target-wasi")]
#[test]
fn web_dom_proof_admits_the_audited_widgets_and_setters() {
    for statement in [
        "const row = HStack(8, [Text(\"a\"), Spacer(), Divider()]);",
        "const t = Toggle(\"On\", (on: boolean) => count.set(on));",
        "const s = Slider(-2, 0, (v: number) => count.set(v));",
        "const f = TextField(\"Note\", (v: string) => textSetString(title, v));",
        "const text = State(\"\"); const f = TextField(\"Note\", (v: string) => text.set(v)); \
         stateBindTextfield(text, f);",
        "const b = Button(\"-\", () => count.set(count.value - 1));",
        "stateOnChange(count, (v: number) => textSetString(title, `n ${v}`));",
        "stateBindTextNumeric(count, title, \"n: \", \"\"); stateBindVisibility(count, title, Text(\"off\"));",
        "textSetFontSize(title, 28); textSetFontWeight(title, 28, 700); \
         textSetFontFamily(title, \"monospaced\"); textSetColor(title, 0.1, 0.1, 0.1, 1.0);",
        "setPadding(title, 20); widgetSetEdgeInsets(title, 1, 2, 3, 4); setCornerRadius(title, 8); \
         widgetSetBackgroundColor(title, 1.0, 1.0, 1.0, 1.0); widgetSetMaxWidth(title, 720);",
        "widgetSetBorderColor(title, 0, 0, 0, 1); widgetSetBorderWidth(title, 2); \
         widgetSetOpacity(title, 0.5); widgetSetEnabled(title, false); widgetSetHidden(title, 1); \
         widgetSetTooltip(title, \"tip\"); widgetSetShadow(title, 0, 0, 0, 0.1, 8, 0, -2);",
        "const box = VStack(4, []); widgetAddChild(box, Text(\"child\"));",
        "const card = VStack(8, [Text(\"h\")], { backgroundColor: { r: 0.9, g: 0.9, b: 0.9, a: 1.0 }, \
         borderRadius: 12, padding: { top: 8, right: 16, bottom: 8, left: 16 }, \
         shadow: { color: { r: 0, g: 0, b: 0, a: 0.1 }, blur: 8, offsetY: -2 } });",
        "const b = Button(\"b\", () => {}, { color: \"#fff\", opacity: 0.5, enabled: true, hidden: false });",
        "const p = Picker((i: number) => count.set(i)); pickerAddItem(p, \"a\");",
        "const box = Section(\"s\"); widgetAddChild(box, ProgressView()); \
         const z = ZStack(); widgetAddChild(z, ImageSymbol(\"star.fill\"));",
        "const s = ScrollView(); scrollviewSetChild(s, Text(\"a\")); scrollViewSetChild(s, Text(\"b\"));",
        "const f = SecureField(\"p\", (v: string) => textSetString(title, v)); \
         const a = TextArea(\"n\", (v: string) => textSetString(title, v));",
        "widgetSetWidth(title, 10); widgetSetHeight(title, 10); textSetDecoration(title, 1); \
         widgetSetBackgroundGradient(title, 0, 0, 0, 1, 1, 1, 1, 1, 90); \
         const b = Button(\"b\", () => {}); buttonSetBordered(b, 1);",
    ] {
        assert!(web_dom_proof(&web_dom_fixture(statement)), "{statement}");
    }
    for example in [
        include_str!("../../../../../../docs/examples/ui/counter.ts"),
        include_str!("../../../../../../docs/examples/ui/styling/counter_card.ts"),
        include_str!("../../../../../../docs/examples/ui/widgets/slider.ts"),
        include_str!("../../../../../../docs/examples/ui/widgets/toggle.ts"),
        include_str!("../../../../../../docs/examples/ui/widgets/textfield.ts"),
        include_str!("../../../../../../docs/examples/ui/layout/max-width.ts"),
        include_str!("../../../../../../docs/examples/ui/widgets/picker.ts"),
        include_str!("../../../../../../docs/examples/ui/widgets/progressview.ts"),
        include_str!("../../../../../../docs/examples/ui/widgets/image_symbol.ts"),
        include_str!("../../../../../../docs/examples/ui/styling/hex_gradient.ts"),
    ] {
        assert!(web_dom_proof(example), "{example}");
    }
}

/// A wrong admission is silent (`JSON.*` returns undefined) or traps (Unicode
/// classes), so anything outside the audited set keeps the program open.
#[cfg(feature = "target-wasi")]
#[test]
fn web_dom_proof_stays_open_outside_the_audited_set() {
    assert!(web_dom_proof(&web_dom_fixture("")), "control");
    for statement in [
        "const b = Button(\"b\", () => { const re = new RegExp(count.value + \"\", \"u\"); });",
        "const f = TextField(\"n\", (v: string) => { new RegExp(v); });",
        "const re = /\\p{Letter}/u;",
        "const f = TextField(\"n\", (v: string) => count.set(JSON.parse(v)));",
        "const t = Toggle(\"t\", (on: boolean) => textSetString(title, JSON.stringify(on)));",
        "const s = Slider(0, 1, (v: number) => textSetString(title, JSON.stringify(v)));",
        "const card = VStack(8, [], { borderRadius: JSON.parse(\"1\") });",
        "const b = Button(\"b\", () => (globalThis as any)[\"JS\" + \"ON\"][\"pa\" + \"rse\"](\"1\"));",
        "const b = Button(\"b\", () => count.set(\"012\"[count.value]));",
        "const f = TextField(\"n\", (v: string) => console.log(v));",
        "const f = TextField(\"n\", (v: string) => count.set(v.length));",
        "const b = Button(\"b\", () => count.set(-count.value));",
        "textSetString(title, -title);",
        "import { widgetSetControlSize } from \"perry/ui\"; widgetSetControlSize(title, 1);",
        "const b = Button(\"b\", () => { eval(\"1\"); });",
    ] {
        assert!(!web_dom_proof(&web_dom_fixture(statement)), "{statement}");
    }
    assert!(
        !web_dom_proof(
            "import { App, Text, ForEach, State } from \"perry/ui\";\n\
             const n = State(1);\n\
             App({ title: \"T\", body: ForEach(n, (i: number) => Text(\"x\")) });"
        ),
        "an unaudited widget"
    );
}

/// An admitted name must lower to a symbol the web build provides: a DOM
/// import or a runtime definition.
#[cfg(feature = "target-wasi")]
#[test]
fn web_dom_names_lower_to_web_symbols() {
    let imports = include_str!("../link/web_dom_imports.txt");
    let runtime = concat!(
        include_str!("../../../../../perry-runtime/src/web_button.rs"),
        include_str!("../../../../../perry-runtime/src/web_state.rs"),
        include_str!("../../../../../perry-runtime/src/web_ui/mod.rs"),
    );
    // Lowered by dedicated codegen arms rather than a dispatch row.
    let special = ["App", "VStack", "HStack", "Button", "State"];
    for name in super::WEB_DOM_CONSTRUCTORS
        .iter()
        .chain(super::WEB_DOM_FUNCTIONS)
    {
        if special.contains(name) {
            continue;
        }
        let symbol = perry_dispatch::perry_ui_lookup(name)
            .unwrap_or_else(|| panic!("{name} has no dispatch row"))
            .runtime;
        assert!(
            imports.lines().any(|line| line == symbol)
                || runtime.contains(&format!("fn {symbol}(")),
            "{name} lowers to {symbol}, which the web build does not provide"
        );
    }
}

#[test]
fn regex_unicode_install_selection_covers_external_producers() {
    if ran_in_isolated_child("regex_unicode_install_selection_covers_external_producers") {
        return;
    }
    let mut ctx = CompilationContext::new(PathBuf::from("/tmp"));
    let selected = |ctx: &CompilationContext| {
        auto_optimized_cross_features(ctx, &BTreeSet::new(), &[])
            .iter()
            .any(|i| i == "perry-runtime/regex-unicode")
    };
    assert!(!selected(&ctx));
    ctx.needs_ui = true;
    assert!(selected(&ctx), "UI without a web-runtime proof stays open");
    #[cfg(feature = "target-wasi")]
    assert!(!web_dom_is_closed(&ctx), "missing HIR cannot prove closure");
    ctx.web_dom_is_closed = true;
    assert!(!selected(&ctx));
    ctx.uses_regex_unicode = true;
    assert!(selected(&ctx));
    ctx.uses_regex_unicode = false;
    ctx.needs_plugins = true;
    assert!(selected(&ctx));
    ctx.needs_plugins = false;
    ctx.uses_worker_threads = true;
    assert!(selected(&ctx));
    ctx.uses_worker_threads = false;
    ctx.uses_get_builtin_module = true;
    assert!(selected(&ctx));
    ctx.uses_get_builtin_module = false;
    ctx.needs_ui = false;
    ctx.web_dom_is_closed = false;
    ctx.uses_regex = true;
    assert!(
        !selected(&ctx),
        "the engine alone does not require membership tables"
    );
    ctx.uses_regex_unicode = true;
    assert!(selected(&ctx));
    ctx.uses_regex_unicode = false;
    for producer in [
        "v8",
        "worker_threads",
        "module",
        "url",
        "fs",
        "fs/promises",
        "path",
        "child_process",
        "vm",
        "test",
        "bun",
    ] {
        ctx.native_module_imports = BTreeSet::from([producer.to_string()]);
        assert!(selected(&ctx), "{producer}");
    }
    // #16109: a built-in that never compiles a pattern does not select the
    // tables on its own, alone or together with others of its kind.
    for closed in ["events", "os", "util", "crypto", "http", "node:events"] {
        ctx.native_module_imports = BTreeSet::from([closed.to_string()]);
        assert!(!selected(&ctx), "{closed}");
    }
    ctx.native_module_imports = BTreeSet::from(["events".to_string(), "path".to_string()]);
    assert!(selected(&ctx), "one open module among closed ones");
    ctx.native_module_imports.clear();
    ctx.uses_proc_ipc = true;
    assert!(selected(&ctx));
    ctx.uses_proc_ipc = false;
    ctx.uses_get_builtin_module = true;
    assert!(selected(&ctx));
}

/// The perry-runtime features `auto_optimized_cross_features` selects, with the
/// GC diagnostic knobs cleared: a runner that sets one keeps `diagnostics`.
fn selected_runtime_features(ctx: &CompilationContext) -> BTreeSet<String> {
    const KNOBS: [&str; 4] = [
        "PERRY_GC_DIAG",
        "PERRY_GC_LOG",
        "PERRY_GC_VERIFY_EVACUATION",
        "PERRY_GC_TRACE",
    ];
    let _guard = env_lock();
    let saved: Vec<_> = KNOBS.iter().map(|k| (*k, std::env::var(k).ok())).collect();
    for knob in KNOBS {
        set_env_var(knob, None);
    }
    let selected = auto_optimized_cross_features(ctx, &BTreeSet::new(), &[]);
    for (knob, value) in saved {
        set_env_var(knob, value.as_deref());
    }
    selected
        .iter()
        .filter_map(|f| f.strip_prefix("perry-runtime/"))
        .map(str::to_string)
        .collect()
}

fn group_features(groups: &[DynamicGroup]) -> BTreeSet<String> {
    groups
        .iter()
        .flat_map(|group| group.runtime_features())
        .map(|feature| feature.to_string())
        .collect()
}

/// A program whose only dynamic code is a deferred data-URL import: it
/// installs the interpreter without touching the process-global site flag.
fn dynamic_code_context(exclude: &[DynamicGroup]) -> CompilationContext {
    let workspace_root = find_perry_workspace_root().expect("workspace root");
    let mut ctx = CompilationContext::new(workspace_root);
    ctx.uses_data_url_dynamic_import = true;
    ctx.dynamic_code_exclude = exclude.iter().copied().collect();
    ctx
}

#[test]
fn dynamic_code_exclude_drops_only_the_named_groups() {
    if ran_in_isolated_child("dynamic_code_exclude_drops_only_the_named_groups") {
        return;
    }
    let all = DynamicGroup::ALL;
    let default = selected_runtime_features(&dynamic_code_context(&[]));
    assert!(
        group_features(&all).is_subset(&default),
        "dynamic code links every group by default: {default:?}"
    );

    let excluded = selected_runtime_features(&dynamic_code_context(&all));
    for feature in group_features(&all) {
        assert!(!excluded.contains(&feature), "{feature} must be left out");
    }
    // What the generated code of ajv and fast-json-stringify needs stays.
    for needed in [
        "dyn-eval",
        "regex-engine",
        "regex-unicode",
        "global-math",
        "global-json",
        "global-reflect",
        "bigint",
    ] {
        assert!(
            excluded.contains(needed),
            "{needed} must stay: {excluded:?}"
        );
    }
    // Everything else the default selection holds stays too.
    let expected: BTreeSet<String> = default.difference(&group_features(&all)).cloned().collect();
    assert_eq!(excluded, expected);

    for group in all {
        let one = selected_runtime_features(&dynamic_code_context(&[group]));
        let dropped: BTreeSet<String> = default.difference(&one).cloned().collect();
        assert_eq!(dropped, group_features(&[group]), "{}", group.name());
    }
}

#[test]
fn dynamic_code_exclude_keeps_static_uses() {
    if ran_in_isolated_child("dynamic_code_exclude_keeps_static_uses") {
        return;
    }
    let all = DynamicGroup::ALL;
    let kept = |configure: &dyn Fn(&mut CompilationContext), features: &[&str]| {
        let mut ctx = dynamic_code_context(&all);
        configure(&mut ctx);
        let selected = selected_runtime_features(&ctx);
        for feature in features {
            assert!(selected.contains(*feature), "{feature}: {selected:?}");
        }
    };
    kept(
        &|c| c.uses_intl_namespace = true,
        &["intl-namespace", "intl-locale"],
    );
    kept(
        &|c| c.uses_intl_display_names = true,
        &["intl-display-names"],
    );
    kept(&|c| c.uses_temporal = true, &["temporal"]);
    kept(&|c| c.uses_diagnostics = true, &["diagnostics"]);
    kept(&|c| c.uses_node_test = true, &["mod-node-test"]);
    kept(&|c| c.uses_url = true, &["url-engine"]);
    kept(&|c| c.uses_proc_ipc = true, &["proc-ipc"]);
    kept(
        &|c| {
            c.native_module_imports.insert("http2".to_string());
        },
        &["mod-http2-constants"],
    );
}

#[test]
fn dynamic_code_exclude_covers_get_builtin_module() {
    if ran_in_isolated_child("dynamic_code_exclude_covers_get_builtin_module") {
        return;
    }
    // Without dynamic code, `getBuiltinModule` alone links the Node-module
    // groups (`Intl` is not a module); excluded, they are left out.
    let link = |exclude: &[DynamicGroup]| {
        let mut ctx = dynamic_code_context(exclude);
        ctx.uses_data_url_dynamic_import = false;
        ctx.uses_get_builtin_module = true;
        selected_runtime_features(&ctx)
    };
    let default = link(&[]);
    let excluded = link(&DynamicGroup::ALL);
    for group in DynamicGroup::ALL {
        let features = group_features(&[group]);
        assert_eq!(
            features.is_subset(&default),
            group.reached_by_builtin_modules(),
            "{}",
            group.name()
        );
        assert!(features.is_disjoint(&excluded), "{}", group.name());
    }
}

#[test]
fn dynamic_code_exclude_covers_run_time_keys_on_date_and_process() {
    if ran_in_isolated_child("dynamic_code_exclude_covers_run_time_keys_on_date_and_process") {
        return;
    }
    // `Date[key]` and `process[key]` can name `toTemporalInstant` and
    // `process.report` without the source spelling either.
    let link = |exclude: &[DynamicGroup]| {
        let mut ctx = dynamic_code_context(exclude);
        ctx.uses_data_url_dynamic_import = false;
        ctx.reached_by_run_time_key.insert(DynamicGroup::Temporal);
        ctx.reached_by_run_time_key
            .insert(DynamicGroup::Diagnostics);
        selected_runtime_features(&ctx)
    };
    let both = group_features(&[DynamicGroup::Temporal, DynamicGroup::Diagnostics]);
    assert!(both.is_subset(&link(&[])));
    let excluded = link(&[DynamicGroup::Temporal, DynamicGroup::Diagnostics]);
    assert!(both.is_disjoint(&excluded), "{excluded:?}");
}

#[test]
fn dynamic_code_exclude_covers_a_global_object_used_by_a_run_time_key() {
    if ran_in_isolated_child("dynamic_code_exclude_covers_a_global_object_used_by_a_run_time_key") {
        return;
    }
    let workspace_root = find_perry_workspace_root().expect("workspace root");
    let escaping = |exclude: &[DynamicGroup]| {
        let mut ctx = CompilationContext::new(workspace_root.clone());
        ctx.global_object_escapes = true;
        ctx.uses_global_math = true;
        ctx.uses_global_json = true;
        ctx.dynamic_code_exclude = exclude.iter().copied().collect();
        selected_runtime_features(&ctx)
    };
    let default = escaping(&[]);
    for feature in [
        "temporal",
        "diagnostics",
        "url-engine",
        "intl-namespace",
        "intl-locale",
    ] {
        assert!(default.contains(feature), "{feature}: {default:?}");
    }
    let excluded = escaping(&DynamicGroup::ALL);
    for feature in [
        "temporal",
        "diagnostics",
        "url-engine",
        "intl-namespace",
        "intl-locale",
    ] {
        assert!(!excluded.contains(feature), "{feature}: {excluded:?}");
    }
    for feature in ["global-math", "global-json"] {
        assert!(excluded.contains(feature), "{feature}: {excluded:?}");
    }
}

#[test]
fn dynamic_code_exclude_covers_the_ipc_channel_of_an_escaped_global_object() {
    if ran_in_isolated_child(
        "dynamic_code_exclude_covers_the_ipc_channel_of_an_escaped_global_object",
    ) {
        return;
    }
    // `globalThis[name]` can reach `process.send`; only that escape is in play.
    let workspace_root = find_perry_workspace_root().expect("workspace root");
    let escaping = |exclude: &[DynamicGroup]| {
        let mut ctx = CompilationContext::new(workspace_root.clone());
        ctx.global_object_escapes = true;
        ctx.dynamic_code_exclude = exclude.iter().copied().collect();
        selected_runtime_features(&ctx)
    };
    assert!(escaping(&[]).contains("proc-ipc"));
    assert!(!escaping(&[DynamicGroup::Ipc]).contains("proc-ipc"));
}

#[test]
fn dynamic_groups_name_runtime_features_with_installs() {
    for group in DynamicGroup::ALL {
        for feature in group.runtime_features() {
            assert!(
                crate::commands::stdlib_installs::RUNTIME_INSTALLS
                    .iter()
                    .any(|(_, features)| features.contains(feature)),
                "{}: `{feature}` has no runtime install",
                group.name()
            );
        }
    }
}

#[test]
fn value_groups_are_left_out_only_when_no_such_value_can_arrive() {
    if ran_in_isolated_child("value_groups_are_left_out_only_when_no_such_value_can_arrive") {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let selects = |feature: &str, edit: fn(&mut CompilationContext)| {
        let mut ctx = CompilationContext::new(dir.path().to_path_buf());
        edit(&mut ctx);
        auto_optimized_cross_features(&ctx, &BTreeSet::new(), &[])
            .iter()
            .any(|f| f == feature)
    };
    for feature in [
        "perry-runtime/byte-dispatch",
        "perry-runtime/promise-api",
        "perry-runtime/iterator-helpers",
        "perry-runtime/string-dispatch",
        "perry-runtime/collection-dispatch",
        "perry-runtime/object-statics",
    ] {
        assert!(!selects(feature, |_| {}), "{feature}");
        assert!(selects(feature, |ctx| ctx.has_opaque_imports = true));
        assert!(selects(feature, |ctx| ctx.uses_fetch = true));
        assert!(selects(feature, |ctx| ctx.needs_ui = true));
    }
    assert!(selects("perry-runtime/native-globals", |_| {}));
    assert!(!selects("perry-runtime/native-globals", |ctx| {
        ctx.web_dom_is_closed = true
    }));
    assert!(selects("perry-runtime/byte-dispatch", |ctx| {
        ctx.uses_typedarray = true
    }));
    assert!(selects("perry-runtime/promise-api", |ctx| {
        ctx.uses_promises = true
    }));
    // `Array[k]` can name `fromAsync`.
    assert!(selects("perry-runtime/promise-api", |ctx| {
        ctx.uses_computed_member_keys = true
    }));
    assert!(selects("perry-runtime/iterator-helpers", |ctx| {
        ctx.uses_iterators = true
    }));
    // `array[k]` can name `values`.
    assert!(selects("perry-runtime/iterator-helpers", |ctx| {
        ctx.uses_computed_member_keys = true
    }));
    assert!(selects("perry-runtime/string-dispatch", |ctx| {
        ctx.uses_string_methods = true
    }));
    assert!(selects("perry-runtime/string-dispatch", |ctx| {
        ctx.uses_computed_member_keys = true
    }));
    // `s[Symbol.iterator]` is a dynamic string method.
    assert!(selects("perry-runtime/string-dispatch", |ctx| {
        ctx.uses_iterators = true
    }));
    assert!(selects("perry-runtime/collection-dispatch", |ctx| {
        ctx.uses_collections = true
    }));
    // `globalThis[k]` can name `Map`.
    assert!(selects("perry-runtime/collection-dispatch", |ctx| {
        ctx.uses_computed_member_keys = true
    }));
    assert!(selects("perry-runtime/object-statics", |ctx| {
        ctx.uses_object_statics = true
    }));
    // `x[k]` can name `constructor`.
    assert!(selects("perry-runtime/object-statics", |ctx| {
        ctx.uses_computed_member_keys = true
    }));
}
