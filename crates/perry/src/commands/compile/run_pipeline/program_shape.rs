//! The collected program's shape: the entry, init order, deferred readiness,
//! worker and thread-agent use, and native provider installs.

use super::*;

/// The entry, init order and thread shape of the collected program.
pub(super) struct ProgramShape {
    pub(super) entry_path: PathBuf,
    pub(super) deferred_readiness: HashMap<PathBuf, Vec<String>>,
    pub(super) program_has_worker: bool,
    pub(super) program_has_thread_agents: bool,
    pub(super) thread_literal_module_prefixes: Vec<String>,
    pub(super) non_entry_module_names: Vec<String>,
    pub(super) native_provider_installs: Vec<String>,
}

pub(super) fn analyze(
    args: &CompileArgs,
    ctx: &mut CompilationContext,
    format: OutputFormat,
    verbose: u8,
) -> Result<ProgramShape> {
    // Get canonical path of entry module
    let entry_path = args
        .input
        .canonicalize()
        .unwrap_or_else(|_| args.input.clone());

    classify_eager_modules(ctx, &entry_path);
    let deferred_paths: Vec<PathBuf> = ctx.native_modules.keys().cloned().collect();
    let mut deferred_readiness = std::collections::HashMap::new();
    for path in deferred_paths {
        let requested = super::super::init_order::direct_requested_module_dependencies(ctx, &path)
            .into_iter()
            .filter_map(|p| {
                ctx.native_modules
                    .get(&p)
                    .map(|m| perry_codegen::symbol_names::module_prefix(&m.name))
            })
            .collect::<Vec<_>>();
        deferred_readiness.insert(path.clone(), requested);
    }

    let sanitize_name = perry_codegen::symbol_names::module_prefix;

    // #10399: whole-program Worker detection, before ANY module codegen runs.
    //
    // A `worker_threads` worker is a real OS thread sharing this address
    // space, but Node and bun give each worker its own copy of the module
    // graph. Perry's module-init once-guard and module-global slots are
    // process-wide by default, so without this a worker skips init entirely
    // (the main thread already set the flag) and then reads objects owned by
    // the main thread's thread-local arena. Setting this makes codegen emit
    // those globals thread-local so each thread instantiates its own graph.
    //
    // Conservative on purpose: any `new Worker(...)` site counts, resolved or
    // not, and so does a worker entry named only by a URL literal (a program
    // that starts its Workers through the namespace value has no `new Worker`
    // site at all). CommonJS and namespace constructors can lower to
    // NewDynamic instead, so any worker_threads use must count too. Programs
    // without worker_threads use keep process-wide globals.
    // A precompiled native Web Worker image runs once per worker agent, so its
    // module state takes the same per-thread lowering as a Worker program.
    let program_has_worker = args.native_host.native_worker_image
        || ctx.uses_worker_threads
        || !ctx.worker_url_entries.is_empty()
        || ctx.native_modules.values().any(|hir_module| {
            let mut found = false;
            perry_hir::for_each_worker_new(hir_module, &mut |_expr| {
                found = true;
            });
            found
        });
    // Immutable module-global leaves (perry-codegen codegen/global_transfer.rs)
    // must be published by producer modules that never launch an agent
    // themselves, so the decision is whole-program, like the Worker flag.
    let program_has_thread_agents = ctx.native_modules.values().any(|module| {
        let mut found = false;
        perry_hir::for_each_module_expr(module, &mut |expr| {
            if matches!(expr, perry_hir::Expr::NativeMethodCall { module, method, .. }
                if module == "perry/thread"
                    && matches!(method.as_str(), "spawn" | "parallelMap" | "parallelFilter"))
            {
                found = true;
            }
        });
        found
    });
    if program_has_thread_agents {
        let wasm = args
            .target
            .as_deref()
            .is_some_and(|t| t.starts_with("wasm") || t.starts_with("wasi"));
        super::super::thread_reach::check(ctx, wasm)?;
    }
    let thread_literal_module_prefixes: Vec<String> = if program_has_thread_agents {
        let mut prefixes: Vec<_> = ctx
            .native_modules
            .values()
            .map(|module| sanitize_name(&module.name))
            .collect();
        // Match prepare_module's actual entry path and codegen's sanitized
        // HIR identity. Entry need not sort first, and may have no launches.
        let owner = ctx
            .native_modules
            .get(&entry_path)
            .map(|module| sanitize_name(&module.name))
            .ok_or_else(|| anyhow!("thread literal callback entry is not a native module"))?;
        prefixes.sort();
        prefixes.dedup();
        prefixes.retain(|prefix| prefix != &owner);
        prefixes.insert(0, owner);
        prefixes
    } else {
        Vec::new()
    };
    // Object model step 3: prototype slots written once are constants.
    let proto_census = super::super::foreign_native_census::census(ctx).into_owned();
    super::super::foreign_native_census::report(&proto_census);
    perry_codegen::set_program_proto_census(Some(proto_census));
    perry_codegen::set_program_growing_strings_off(
        super::super::foreign_native_census::may_decode_values(ctx),
    );
    // Object model §3.6: the program's export facts (constant keys, literal
    // keys) that prototype images in importing modules read.
    {
        let modules: Vec<(String, &perry_hir::Module)> = ctx
            .native_modules
            .iter()
            .map(|(path, hir)| (path.to_string_lossy().to_string(), hir))
            .collect();
        perry_codegen::set_program_proto_exports(Some(perry_codegen::program_proto_exports(
            &modules,
        )));
    }
    // A class field whose computed key names a string constant is that named
    // field (one key list for every consumer of class keys).
    for hir_module in ctx.native_modules.values_mut() {
        perry_codegen::name_computed_class_fields(hir_module);
    }
    // #11394: every method name the program writes onto a builtin prototype;
    // codegen routes those calls through a lookup-first runtime entry.
    for site in &ctx.patched_builtins.dynamic_code_reach.sites {
        perry_parser::say!(
            "perry: dynamic code {site}: interpreted code writes no builtin or program prototype member and withholds no whole-program fact (owner rule 2026-11-29)"
        );
    }
    perry_codegen::set_program_patched_proto_methods(perry_hir::patched_prototype_methods(
        &ctx.patched_builtins,
    ));
    // The compile's one routing decision: codegen emits a wrapper's install
    // hook and calls only for modules it routes to that wrapper, exactly the
    // wrappers the linker links. A module it leaves without any provider is a
    // compile error, not a call that fails at run time.
    optimized_libs::check_native_providers(ctx)?;
    perry_codegen::set_program_native_routing(ctx.native_routing.clone());
    if program_has_worker && verbose > 0 {
        eprintln!(
            "  #10399: program constructs a worker_threads Worker — \
             module-init guards and module-global slots are thread-local"
        );
    }

    let non_entry_module_names: Vec<String> =
        topo_sort_non_entry_modules(ctx, &entry_path, format, verbose);
    // #10428/#10429: every program module the routing decision serves from a
    // wrapper with an install hook (net, http/https/http2 normally; only net
    // with PERRY_DISABLE_WELL_KNOWN=1) gets that hook called from the entry
    // prologue, so the wrapper's export dispatcher is live for module objects
    // the runtime creates itself (a CommonJS `require('net')` goes through
    // `createRequire`, not codegen). A `tls` import counts as `net`
    // (`well_known_iteration_set`): `tls.connect` is perry-ext-net's.
    // A `child_process` import links perry-ext-net without calling its hook
    // here: the runtime installs it at the first pipe socket.
    let program_modules = optimized_libs::program_module_set(ctx);
    let mut native_provider_installs: Vec<String> = ctx
        .native_routing
        .wrapper_install_hooks(program_modules.iter().map(String::as_str));
    // `net`'s hook is `node:net` alone; a program that reaches TLS also
    // registers perry-ext-net's `tls.connect` and its sockets' TLS members,
    // so a net-only program links no TLS.
    if native_provider_installs
        .iter()
        .any(|hook| hook == "js_ext_net_nm_install")
        && optimized_libs::reaches_tls(ctx)
    {
        native_provider_installs.push("js_ext_net_tls_install".to_string());
    }
    // A program that names `dns` arms the router for the lookup/resolve
    // exports a CommonJS `require('node:dns')` reaches through the dynamic
    // native module dispatch (`js_dns_install_exports`); one that does not
    // keeps those FFIs, and the host resolver behind them, out of the link.
    if ctx.uses_dns {
        native_provider_installs.push("js_dns_install_exports".to_string());
    }
    // #11616: only the direct `process.getBuiltinModule(id)` call reaches the
    // devirt entry that arms the install-all hooks. Reached any other way — a
    // `const proc = process` alias, `process?.getBuiltinModule?.(id)` — the
    // returned module's methods had no dispatch and all returned undefined.
    // The feature scan sees every spelling, and interpreted source may hold any,
    // so arm the hooks up front.
    let resolves_builtins_at_run_time = optimized_libs::resolves_builtins_at_run_time(ctx);
    if !resolves_builtins_at_run_time
        && (ctx.uses_dynamic_native_constants
            || ctx.native_addons_reach(perry_runtime_manifest::NodeApiReach::World))
    {
        native_provider_installs.push("js_nm_install_all_constants".to_string());
    }
    // The same holds for node:module's loaders: only the direct
    // `createRequire(url)` call reaches the entry that arms the hooks.
    if resolves_builtins_at_run_time || ctx.loads_builtins_by_value {
        native_provider_installs.push("js_nm_enable_install_all".to_string());
        native_provider_installs.push("js_node_submod_enable_install_all".to_string());
    }
    Ok(ProgramShape {
        entry_path,
        deferred_readiness,
        program_has_worker,
        program_has_thread_agents,
        thread_literal_module_prefixes,
        non_entry_module_names,
        native_provider_installs,
    })
}
