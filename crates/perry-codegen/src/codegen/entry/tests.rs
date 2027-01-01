use crate::{AppMetadata, CompileOptions, compile_module};
use perry_hir::{Expr, Module, ModuleInitKind, Stmt, types::Type};

fn entry_opts(output_type: &str) -> CompileOptions {
    CompileOptions {
        namespace_self_import: false,
        static_shape_ids: Vec::new(),
        program_layout_ordinals: Default::default(),
        program_class_shape_ids: Default::default(),
        program_facts: Default::default(),
        program_layouts: Default::default(),
        gc_effects: Default::default(),
        target: None,
        is_entry_module: true,
        non_entry_module_prefixes: Vec::new(),
        thread_literal_module_prefixes: Vec::new(),
        nextjs_path_init_modules: Vec::new(),
        lazy_path_init_modules: Vec::new(),
        import_function_prefixes: std::collections::HashMap::new(),
        import_function_ffi_aliases: std::collections::HashMap::new(),
        import_function_origin_names: std::collections::HashMap::new(),
        import_function_v8_specifiers: std::collections::HashMap::new(),
        import_function_node_submodule: std::collections::HashMap::new(),
        namespace_node_submodules: std::collections::HashMap::new(),
        namespace_v8_specifiers: std::collections::HashMap::new(),
        namespace_member_prefixes: std::collections::HashMap::new(),
        namespace_member_origin_names: std::collections::HashMap::new(),
        emit_ir_only: true,
        verify_native_regions: false,
        disable_buffer_fast_path: false,
        namespace_imports: Vec::new(),
        namespace_source_prefixes: Default::default(),
        deferred_namespace_imports: Default::default(),
        namespace_member_nested: Vec::new(),
        cjs_interop_namespaces: Vec::new(),
        constructor_param_counts: Default::default(),
        imported_classes: Vec::new(),
        object_literal_method_candidates: std::sync::Arc::default(),
        imported_enums: Default::default(),
        type_aliases: Default::default(),
        imported_func_param_counts: std::collections::HashMap::new(),
        imported_func_has_rest: std::collections::HashSet::new(),
        imported_func_synthetic_arguments: std::collections::HashSet::new(),
        imported_func_rest_and_arguments: std::collections::HashSet::new(),
        imported_func_receivers: std::collections::HashMap::new(),
        imported_func_return_types: std::collections::HashMap::new(),
        imported_vars: std::collections::HashSet::new(),
        output_type: output_type.to_string(),
        disable_constfn_shapes: false,
        unloadable_image: false,
        program_has_worker: false,
        program_has_thread_agents: false,
        needs_stdlib: false,
        program_is_synchronous: false,
        needs_ui: false,
        needs_geisterhand: false,
        geisterhand_port: 7676,
        enabled_features: Vec::new(),
        native_module_init_names: Vec::new(),
        js_module_specifiers: Vec::new(),
        bundled_extensions: Vec::new(),
        native_library_functions: Vec::new(),
        i18n_table: None,
        fast_math: false,
        fp_contract_mode: crate::FpContractMode::Off,
        app_metadata: AppMetadata::default(),
        namespace_entries: Vec::new(),
        dynamic_import_path_to_prefix: std::collections::HashMap::new(),
        deferred_module_prefixes: Default::default(),
        module_init_deps: Vec::new(),
        module_requests: Vec::new(),
        module_deferred_readiness: Vec::new(),
        program_has_tla: false,
        program_may_register_loader_hooks: false,
        performance_now_is_clock: false.into(),
        process_stdio_unlinked: false.into(),
        module_graph_has_tla: false,
        is_dynamic_import_target: false,
        is_import_call_target: false,
        namespace_adopts_cjs_exports: false,
        debug_locations: false,
        module_source: None,
        debug_source_line_offset: 0,
    }
}

fn empty_module() -> Module {
    Module {
        native_class_image: None,
        native_module_facts: None,
        native_mode: None,
        browser_code_type: None,
        native_script_completion_local: None,
        native_function_sources: std::collections::HashMap::new(),
        native_function_kinds: std::collections::HashMap::new(),
        byte_offset: 0,
        name: "gc_exit_teardown.ts".to_string(),
        imports: Vec::new(),
        requested_modules: Vec::new(),
        locally_redeclared_imports: Vec::new(),
        type_exports: Vec::new(),
        type_augmentations: Vec::new(),
        imported_globals: Vec::new(),
        exports: Vec::new(),
        classes: Vec::new(),
        interfaces: Vec::new(),
        type_aliases: Vec::new(),
        enums: Vec::new(),
        globals: Vec::new(),
        functions: Vec::new(),
        script_global_functions: Vec::new(),
        references_global_this: false,
        annexb_global_undefined_names: Vec::new(),
        init_is_strict: false,
        init: Vec::new(),
        classic_for_lexical_bindings: std::collections::HashSet::new(),
        module_lexical_ids: Default::default(),
        exported_native_instances: Vec::new(),
        exported_func_return_native_instances: Vec::new(),
        exported_objects: Vec::new(),
        exported_functions: Vec::new(),
        widgets: Vec::new(),
        tools: Vec::new(),
        uses_fetch: false,
        uses_webassembly: false,
        extern_funcs: Vec::new(),
        init_was_unrolled: false,
        has_top_level_await: false,
        async_init_function: None,
        init_kind: ModuleInitKind::Eager,
        async_step_closures: std::collections::HashSet::new(),
        closure_display_names: std::collections::HashMap::new(),
        class_display_names: std::collections::HashMap::new(),
        non_constructor_funcs: Default::default(),
        closure_source_text: std::collections::HashMap::new(),
        class_source_text: std::collections::HashMap::new(),
        async_generator_funcs: std::collections::HashSet::new(),
        local_source_spans: std::collections::HashMap::new(),
        mixed_class_locals: std::collections::HashSet::new(),
        gen_param_prologue_len: std::collections::HashMap::new(),
        class_family_syntax: None,
    }
}

#[test]
fn staticlib_entry_retains_embedded_asset_registration_member() {
    let ir = emitted_ir("staticlib");
    assert!(ir.contains("declare void @perry_embedded_assets_link_anchor()"));
    assert!(ir.contains("call void @perry_embedded_assets_link_anchor()"));
}

#[test]
fn staticlib_entry_retains_feature_installer_member() {
    let anchor = crate::stubs::FEATURE_INSTALLS_LINK_ANCHOR;
    let ir = emitted_ir("staticlib");
    assert!(ir.contains(&format!("declare void @{anchor}()")));
    assert!(ir.contains(&format!("call void @{anchor}()")));
    assert!(!emitted_ir("dylib").contains(anchor));
}

#[test]
fn wasi_staticlib_entry_does_not_reference_native_embedded_asset_anchor() {
    assert!(!super::staticlib_asset_anchor_enabled(
        "staticlib",
        "wasm32-wasip1"
    ));
    assert!(super::staticlib_asset_anchor_enabled(
        "staticlib",
        "aarch64-apple-macosx"
    ));
    assert!(!super::staticlib_asset_anchor_enabled(
        "dylib",
        "aarch64-apple-macosx"
    ));
}

fn emitted_ir(output_type: &str) -> String {
    String::from_utf8(compile_module(&empty_module(), entry_opts(output_type)).unwrap())
        .expect("LLVM IR should be UTF-8")
}

fn emitted_process_entry_ir(output_type: &str) -> String {
    let mut opts = entry_opts(output_type);
    opts.app_metadata.entry_source_path = Some("/tmp/perry/repro.ts".to_string());
    String::from_utf8(compile_module(&empty_module(), opts).unwrap())
        .expect("LLVM IR should be UTF-8")
}

fn emitted_path_init_ir(output_type: &str) -> String {
    let mut opts = entry_opts(output_type);
    opts.non_entry_module_prefixes = vec!["lazy_chunk_js".to_string()];
    std::sync::Arc::make_mut(&mut opts.deferred_module_prefixes)
        .insert("lazy_chunk_js".to_string());
    opts.nextjs_path_init_modules = vec![(
        "/fixture/.next/server/chunks/lazy.js".to_string(),
        "lazy_chunk_js".to_string(),
    )];
    String::from_utf8(compile_module(&empty_module(), opts).unwrap())
        .expect("LLVM IR should be UTF-8")
}

fn nextjs_emitted_ir(output_type: &str) -> String {
    let mut opts = entry_opts(output_type);
    opts.non_entry_module_prefixes
        .push("eager_route".to_string());
    opts.nextjs_path_init_modules.push((
        "/fixture/.next/server/chunks/300.js".to_string(),
        "next_chunk_300".to_string(),
    ));
    String::from_utf8(compile_module(&empty_module(), opts).unwrap())
        .expect("LLVM IR should be UTF-8")
}

/// The collector reads the frame of `main` while the event loop runs, so the
/// program body needs a frame of its own. A program without a loop does not.
#[test]
fn the_body_of_a_program_with_an_event_loop_has_its_own_frame() {
    let mut module = empty_module();
    module.init.push(Stmt::Expr(Expr::ProcessUptime));
    for synchronous in [false, true] {
        let mut opts = entry_opts("executable");
        opts.program_is_synchronous = synchronous;
        let ir = String::from_utf8(compile_module(&module, opts).unwrap()).unwrap();
        let main = &ir[ir.find("define i32 @main(").expect("main")..];
        let main = &main[..main.find("\n}").unwrap()];
        assert_eq!(main.contains("__init_body()"), !synchronous, "{main}");
        assert_eq!(main.contains("js_process_uptime("), synchronous, "{main}");
        assert!(ir.contains("call double @js_process_uptime("), "{ir}");
        let body = ir
            .lines()
            .find(|line| line.starts_with("define ") && line.contains("__init_body("));
        assert_eq!(
            body.map(|line| line.contains(" noinline")),
            (!synchronous).then_some(true)
        );
    }
}

#[test]
fn executable_exit_releases_collection_side_allocations_last() {
    let ir = emitted_ir("executable");
    let exit_start = ir
        .find("\nevent_loop.exit.")
        .map(|offset| offset + 1)
        .unwrap_or_else(|| panic!("missing event-loop exit block in emitted IR:\n{ir}"));
    let exit_block = &ir[exit_start..];

    let finalization = exit_block
        .find("call void @js_process_run_finalization_exit()")
        .expect("exit finalization call should be emitted");
    let trace_flush = exit_block
        .find("call void @js_trace_events_flush_output()")
        .expect("trace output flush should be emitted");
    let rejections = exit_block
        .find("call void @js_promise_report_unhandled_rejections()")
        .expect("unhandled-rejection report should be emitted");
    let release = exit_block
        .find("call void @js_gc_release_current_thread_collection_side_allocations()")
        .expect("collection side-allocation release should be emitted");
    // The exit code is now the process's pending exit code (#6671), so the
    // return operand is an SSA value (`ret i32 %N`), not the literal
    // `ret i32 0`. Match the return generically — this assertion only pins the
    // *ordering* (release before return), not the exit-code value.
    let ret = exit_block
        .find("ret i32 ")
        .expect("exit return should be emitted");

    assert!(finalization < trace_flush);
    assert!(trace_flush < rejections);
    assert!(rejections < release);
    assert!(release < ret);

    let host_start = ir
        .find("\nevent_loop.host_return.")
        .map(|offset| offset + 1)
        .expect("missing host-return block");
    let host_end = ir[host_start..]
        .find("\nevent_loop.body.")
        .map(|offset| host_start + offset)
        .expect("missing event-loop body block");
    assert!(
        !ir[host_start..host_end]
            .contains("js_gc_release_current_thread_collection_side_allocations"),
        "host-driven return must not run process-exit cleanup"
    );
}

/// #9403: the generated epilogue must EMIT the `exit` event, and must emit it
/// where a listener's synchronous work still lands but its asynchronous work
/// cannot run. Perry emitted `beforeExit` here and nothing else, so every
/// `process.on("exit", …)` listener in every compiled program was dead code.
#[test]
fn executable_exit_block_emits_the_process_exit_event() {
    let ir = emitted_ir("executable");
    let exit_start = ir
        .find("\nevent_loop.exit.")
        .map(|offset| offset + 1)
        .unwrap_or_else(|| panic!("missing event-loop exit block in emitted IR:\n{ir}"));
    let exit_len = ir[exit_start..]
        .find("\n}")
        .expect("exit block should end with the function's closing brace");
    let exit_block = &ir[exit_start..exit_start + exit_len];

    let before_exit = exit_block
        .find("call void @js_process_emit_before_exit_pending()")
        .expect("beforeExit should be emitted with the pending exit code");
    let pump = exit_block
        .find("call i32 @js_promise_run_before_exit_checkpoint()")
        .expect("the post-beforeExit drain should be emitted");
    let exit_event = exit_block
        .find("call void @js_process_run_exit_sequence()")
        .expect("the exit event should be emitted");
    let finalization = exit_block
        .find("call void @js_process_run_finalization_exit()")
        .expect("exit finalization call should be emitted");
    let promise_jobs = exit_block
        .find("call i32 @js_promise_run_promise_jobs()")
        .expect("the post-exit microtask checkpoint should be emitted");

    // Node order: beforeExit (and the loop turn it may schedule) strictly
    // before exit.
    assert!(
        before_exit < pump,
        "beforeExit must precede its drain\n{exit_block}"
    );
    assert!(
        pump < exit_event,
        "the exit event must come after beforeExit and its drain\n{exit_block}"
    );
    let after_checkpoint = &exit_block[pump..exit_event];
    assert!(
        after_checkpoint.contains("br i1") && after_checkpoint.contains("%event_loop.header."),
        "work scheduled by beforeExit must be able to return to the event loop\n{after_checkpoint}"
    );
    assert!(
        exit_event < finalization,
        "user exit listeners run before the finalization-registry callbacks\n{exit_block}"
    );
    assert!(
        finalization < promise_jobs,
        "the microtask checkpoint is the last thing after the exit work\n{exit_block}"
    );

    // The sync-only contract, pinned structurally: after the exit emit nothing
    // may give the timer queues (or the nextTick queue) another turn, so a
    // `setTimeout`/`setImmediate`/`nextTick` scheduled by an exit listener can
    // never run. `js_promise_run_promise_jobs` is PromiseJobsOnly by
    // construction and is the only pump allowed past this point.
    let after_exit = &exit_block[exit_event..];
    for resurrecting in [
        "js_promise_run_microtasks_event_loop",
        "js_promise_run_microtasks(",
        "js_timer_tick",
        "js_interval_timer_tick",
        "js_callback_timer_tick",
        "js_event_loop_due_phases",
        "js_event_loop_poll_phases",
        "js_wait_for_event",
        "js_run_stdlib_pump",
    ] {
        assert!(
            !after_exit.contains(resurrecting),
            "{resurrecting} after the exit emit would let an exit listener's async work run\n{after_exit}"
        );
    }

    // The old literal-`0` beforeExit emit is gone: Node passes the pending
    // `process.exitCode`, so `process.exitCode = 5` must reach the listener.
    assert!(
        !exit_block.contains("@js_process_emit_before_exit(double"),
        "beforeExit must no longer be emitted with a constant code\n{exit_block}"
    );
}

/// `event_pump::web_loop` asserts the phase order inside the two halves.
#[test]
fn event_loop_body_is_the_shared_turn() {
    let ir = emitted_ir("executable");
    let body_start = ir
        .find("\nevent_loop.body.")
        .map(|offset| offset + 1)
        .unwrap_or_else(|| panic!("missing event-loop body block in emitted IR:\n{ir}"));
    let body_len = ir[body_start..]
        .find("\nevent_loop.exit")
        .expect("the iteration blocks should be followed by the exit block");
    let body = &ir[body_start..body_start + body_len];
    let at = |call: &str| {
        body.find(call)
            .unwrap_or_else(|| panic!("the body never calls {call}\n{body}"))
    };
    let due = at("call void @js_event_loop_due_phases()");
    let live = at("@js_timer_has_pending()");
    let poll = at("call void @js_event_loop_poll_phases(i32 %");
    assert!(due < live && live < poll, "out of order\n{body}");

    // The legacy composite ticks would run the check phase ahead of the poll
    // phase again; the phase-ordered body must not emit them.
    for redundant_call in [
        "call i32 @js_timer_tick()",
        "call i32 @js_timer_tick_if_refed()",
        "call i32 @js_callback_timer_tick()",
        "call i32 @js_interval_timer_tick()",
    ] {
        assert!(
            !ir.contains(redundant_call),
            "{redundant_call} runs the phases out of order\n{ir}"
        );
    }
}

/// #9441: the body's park must be guarded by a re-check of the SAME liveness
/// question the header asks, so the iteration that consumed the last event
/// source does not sleep on an answer already known.
///
/// This is the mechanism assertion. On unfixed `origin/main` the body ended in
/// an unconditional `call void @js_wait_for_event()` and the ~1 s idle tail was
/// visible only on a stopwatch; here it is structural.
#[test]
fn event_loop_body_rechecks_liveness_before_parking() {
    let ir = emitted_ir("executable");

    let body_start = ir
        .find("\nevent_loop.body.")
        .map(|offset| offset + 1)
        .unwrap_or_else(|| panic!("missing event-loop body block in emitted IR:\n{ir}"));
    let body_len = ir[body_start..]
        .find("\nevent_loop.")
        .expect("the body block should be followed by another event_loop block");
    let body_block = &ir[body_start..body_start + body_len];
    assert!(
        !body_block.contains("js_wait_for_event"),
        "the body must hand off to the liveness re-check, not park unconditionally\n{body_block}"
    );
    assert!(
        body_block.contains("br label %event_loop.body_check"),
        "the body must branch to the post-body liveness re-check\n{body_block}"
    );

    let check_start = ir
        .find("\nevent_loop.body_check.")
        .map(|offset| offset + 1)
        .unwrap_or_else(|| panic!("missing event_loop.body_check block:\n{ir}"));
    let check_len = ir[check_start..]
        .find("\nevent_loop.")
        .expect("body_check should be followed by another event_loop block");
    let check_block = &ir[check_start..check_start + check_len];

    // Every arm the header consults must be re-asked here, or a source the
    // re-check cannot see would make the loop spin instead of park.
    for arm in [
        "js_timer_has_pending",
        "js_callback_timer_has_pending",
        "js_interval_timer_has_pending",
        "js_stdlib_has_active_handles",
        "js_bun_ffi_has_active_threadsafe_callbacks",
        "js_microtasks_pending",
    ] {
        assert!(
            check_block.contains(arm),
            "the post-body re-check must consult {arm} exactly as the header does\n{check_block}"
        );
    }
    // A constant would park a dead loop for a second or spin a live one.
    assert!(
        check_block.contains("call void @js_event_loop_poll_phases(i32 %"),
        "the poll phase must get the re-check's answer\n{check_block}"
    );
}

#[test]
fn dylib_entry_does_not_release_process_owned_collection_storage() {
    let ir = emitted_ir("dylib");
    assert!(
        !ir.contains("call void @js_gc_release_current_thread_collection_side_allocations()"),
        "a library return is not a process-exit boundary"
    );
}

#[test]
fn executable_seeds_process_argv_script_path_but_dylib_does_not() {
    let executable_ir = emitted_process_entry_ir("executable");
    assert!(
        executable_ir.contains("call void @js_set_process_entry_path("),
        "executable entry must seed process.argv[1]\n{executable_ir}"
    );
    assert!(
        executable_ir.contains("/tmp/perry/repro.ts"),
        "executable entry must embed the canonical source path\n{executable_ir}"
    );

    let dylib_ir = emitted_process_entry_ir("dylib");
    assert!(
        !dylib_ir.contains("call void @js_set_process_entry_path("),
        "a library initializer must not replace its host process argv\n{dylib_ir}"
    );
}

/// The C `main`'s argc/argv reach the runtime before anything reads argv.
/// Without them a `--target linux --libc musl` executable reads
/// `process.argv` as `[]`: Rust's `std::env::args` is empty on musl without
/// `lang_start`. wasm keeps `main()` (renamed to `__main_void`), and a
/// library has no argv to hand over.
#[test]
fn executable_main_hands_argc_argv_to_the_runtime_first() {
    for target in [
        None,
        Some("x86_64-unknown-linux-musl"),
        Some("aarch64-unknown-linux-musl"),
        Some("x86_64-unknown-linux-gnu"),
        Some("arm64-apple-macosx15.0.0"),
    ] {
        let mut opts = entry_opts("executable");
        opts.target = target.map(str::to_string);
        let ir = String::from_utf8(compile_module(&empty_module(), opts).unwrap()).unwrap();
        let main = crate::testing::root_slots::function_slice(&ir, "main");
        assert!(
            main.starts_with("define i32 @main(i32 %argc, ptr %argv)"),
            "{target:?}: main must take argc/argv\n{main}"
        );
        let handed = main
            .find("call void @js_set_process_args(i32 %argc, ptr %argv)")
            .unwrap_or_else(|| panic!("{target:?}: main must hand argc/argv over\n{main}"));
        let gc_init = main.find("call void @js_gc_init_with_layouts(").unwrap();
        assert!(
            handed < gc_init,
            "{target:?}: argv must be set before js_gc_init_with_layouts reads it\n{main}"
        );
    }

    for wasm in [
        "wasm32-wasip1",
        "wasm32-unknown-wasip2",
        "wasm32-unknown-unknown",
    ] {
        assert!(!super::main_takes_argv("main", wasm), "{wasm}");
    }
    assert!(!super::main_takes_argv(
        "_perry_user_main",
        "arm64-apple-ios17.0"
    ));

    // Apple mobile entries may be renamed at link time (`__perry_user_main`,
    // `_perry_main_init`, arm64_32 `ld -r -alias`) and called with no
    // arguments, so they keep the zero-argument ABI and forward nothing.
    for apple in [
        "arm64-apple-ios17.0",
        "arm64-apple-ios17.0-simulator",
        "arm64-apple-tvos17.0",
        "arm64-apple-xros1.0",
        "arm64-apple-watchos10.0",
        "arm64-apple-watchos10.0-simulator",
    ] {
        assert!(!super::main_takes_argv("main", apple), "{apple}");
        let mut opts = entry_opts("executable");
        opts.target = Some(apple.to_string());
        let ir = String::from_utf8(compile_module(&empty_module(), opts).unwrap()).unwrap();
        let main = crate::testing::root_slots::function_slice(&ir, "main");
        assert!(
            main.starts_with("define i32 @main()"),
            "{apple}: renamed entry must keep main()\n{main}"
        );
        assert!(
            !main.contains("call void @js_set_process_args("),
            "{apple}: must not forward argc/argv\n{main}"
        );
    }
    // arm64_32 (the `ld -r -alias` path) is refused by the backend (#11378),
    // so only its signature choice can be checked.
    assert!(!super::main_takes_argv(
        "main",
        "arm64_32-apple-watchos10.0"
    ));

    let dylib = emitted_ir("dylib");
    assert!(
        !dylib.contains("call void @js_set_process_args("),
        "{dylib}"
    );
}

/// Android's JNI bridge and HarmonyOS's NAPI shim declare `main() -> i32` and
/// call it with no arguments, so an `(argc, argv)` entry would read whatever
/// the argument registers hold.
#[test]
fn library_hosted_main_keeps_the_zero_argument_entry() {
    for target in [
        "aarch64-unknown-linux-android24",
        "x86_64-unknown-linux-android24",
        "aarch64-unknown-linux-ohos",
    ] {
        assert!(!super::main_takes_argv("main", target), "{target}");
        let mut opts = entry_opts("executable");
        opts.target = Some(target.to_string());
        let ir = String::from_utf8(compile_module(&empty_module(), opts).unwrap()).unwrap();
        let main = crate::testing::root_slots::function_slice(&ir, "main");
        assert!(
            main.starts_with("define i32 @main()"),
            "{target}: main must take no arguments\n{main}"
        );
        assert!(
            !main.contains("call void @js_set_process_args("),
            "{target}: must not forward argc/argv\n{main}"
        );
    }
}

/// #10428/#10429: every linked provider's install wrapper runs from the entry
/// prologue (executable and dylib alike), BEFORE module initializers — a
/// CommonJS `require('net')` creates its module object at runtime, where no
/// codegen install is emitted. Nothing is emitted when the list is empty.
#[test]
fn entry_prologue_calls_native_provider_installs_before_module_init() {
    for output_type in ["executable", "dylib"] {
        let mut opts = entry_opts(output_type);
        opts.non_entry_module_prefixes = vec!["lib_cjs".to_string()];
        opts.app_metadata.native_provider_installs = vec![
            "js_ext_http_nm_install".to_string(),
            "js_ext_net_nm_install".to_string(),
            "js_ext_zlib_nm_install".to_string(),
        ];
        let ir = String::from_utf8(compile_module(&empty_module(), opts).unwrap()).unwrap();
        let http = ir.find("call void @js_ext_http_nm_install()");
        let net = ir.find("call void @js_ext_net_nm_install()");
        let zlib = ir.find("call void @js_ext_zlib_nm_install()");
        let init = ir
            .find("call void @lib_cjs__init()")
            .unwrap_or_else(|| panic!("{output_type}: module init not called\n{ir}"));
        assert!(
            http.is_some() && net.is_some() && zlib.is_some(),
            "{output_type}: missing installs\n{ir}"
        );
        assert!(
            net.unwrap() < init && zlib.unwrap() < init,
            "{output_type}: install after module init\n{ir}"
        );
    }
    let ir = emitted_ir("executable");
    assert!(!ir.contains("call void @js_ext_net_nm_install()"), "{ir}");
    assert!(!ir.contains("call void @js_ext_http_nm_install()"), "{ir}");
}

#[test]
fn executable_and_app_dylib_both_register_lazy_path_initializers() {
    for output_type in ["executable", "dylib"] {
        let ir = emitted_path_init_ir(output_type);
        let entry_symbol = if output_type == "dylib" {
            "define void @perry_module_init()"
        } else {
            "define i32 @main("
        };
        assert!(ir.contains(entry_symbol), "missing {entry_symbol}\n{ir}");
        assert!(
            ir.contains("call void @js_register_path_module_table("),
            "{output_type} entry omitted the provider-visible lazy path registration\n{ir}"
        );
        assert!(
            ir.contains("ptr @lazy_chunk_js__init }"),
            "{output_type} entry did not register the generated init function\n{ir}"
        );
        assert!(
            !ir.contains("call void @lazy_chunk_js__init()"),
            "path-only module must remain cold at {output_type} startup\n{ir}"
        );
    }
}

#[test]
fn module_init_body_runs_through_native_exception_boundary() {
    let mut opts = entry_opts("executable");
    opts.is_entry_module = false;
    let ir = String::from_utf8(compile_module(&empty_module(), opts).unwrap())
        .expect("LLVM IR should be UTF-8");

    assert!(
        ir.contains("call void @js_run_module_init_catching("),
        "module init must cache an escaping CJS partial-export failure before rethrowing\n{ir}"
    );
    assert!(
        ir.contains("__init_body to i64)"),
        "the exception boundary must receive the generated module body address\n{ir}"
    );
    assert!(
        !ir.contains("call void @gc_exit_teardown_ts__init_body()"),
        "the generated wrapper must not bypass the exception boundary\n{ir}"
    );
}

#[test]
fn dylib_entry_registers_nextjs_runtime_paths() {
    let ir = nextjs_emitted_ir("dylib");
    assert!(
        ir.contains("call void @js_globalthis_seed_async_local_storage()"),
        "a Next dylib must seed AsyncLocalStorage before module init"
    );
    assert!(
        ir.contains("call void @js_register_path_module_table("),
        "a Next dylib must register deferred .next/server modules"
    );
    assert!(
        ir.contains("ptr @next_chunk_300__init }"),
        "the path registry must point at the generated chunk init"
    );
    let path_registration = ir
        .find("call void @js_register_path_module_table(")
        .expect("missing path registration");
    let eager_init = ir
        .find("call void @eager_route__init()")
        .expect("missing eager module init");
    assert!(
        path_registration < eager_init,
        "computed chunk requires can run during eager webpack module init"
    );
}

/// A program whose path-init list holds only `perry.compilePackages` modules
/// (the auto default compiles every installed package) and whose `import()`
/// targets are lazy path anchors has no Next.js server module: it keeps its
/// path registrations but gets no `globalThis.AsyncLocalStorage` seed, which
/// would diverge from node and build the whole realm at startup.
#[test]
fn compile_package_and_dynamic_import_paths_do_not_seed_async_local_storage() {
    for output_type in ["executable", "dylib"] {
        let mut opts = entry_opts(output_type);
        opts.non_entry_module_prefixes = vec!["pkg_index_js".to_string(), "ui_ts".to_string()];
        std::sync::Arc::make_mut(&mut opts.deferred_module_prefixes).insert("ui_ts".to_string());
        opts.nextjs_path_init_modules = vec![(
            "/fixture/node_modules/tui/dist/index.js".to_string(),
            "pkg_index_js".to_string(),
        )];
        opts.lazy_path_init_modules = vec![("/fixture/src/ui.ts".to_string(), "ui_ts".to_string())];
        let ir = String::from_utf8(compile_module(&empty_module(), opts).unwrap())
            .expect("LLVM IR should be UTF-8");
        assert!(
            !ir.contains("call void @js_globalthis_seed_async_local_storage()"),
            "{output_type}: a program without a .next/server module must not seed AsyncLocalStorage\n{ir}"
        );
        assert!(
            ir.contains("ptr @pkg_index_js__init }"),
            "{output_type}: the compile-package module keeps its path registration\n{ir}"
        );
        assert!(
            ir.contains("ptr @ui_ts__init }"),
            "{output_type}: the dynamic-import target keeps its path row\n{ir}"
        );
    }
}

/// R-MODULE-INDEX: the eager and on-demand path modules are ONE constant table,
/// rows sorted by path bytes and one row per path, handed over in one call; no
/// per-module registration call and no lazy registrar remain.
#[test]
fn path_modules_are_one_sorted_deduplicated_table() {
    let mut opts = entry_opts("executable");
    opts.non_entry_module_prefixes =
        vec!["b_js".to_string(), "a_js".to_string(), "c_js".to_string()];
    for prefix in &opts.non_entry_module_prefixes.clone() {
        std::sync::Arc::make_mut(&mut opts.deferred_module_prefixes).insert(prefix.clone());
    }
    opts.nextjs_path_init_modules = vec![
        ("/fixture/b.js".to_string(), "b_js".to_string()),
        ("/fixture/a.js".to_string(), "a_js".to_string()),
    ];
    opts.lazy_path_init_modules = vec![
        ("/fixture/c.js".to_string(), "c_js".to_string()),
        ("/fixture/a.js".to_string(), "a_js".to_string()),
    ];
    let ir = String::from_utf8(compile_module(&empty_module(), opts).unwrap())
        .expect("LLVM IR should be UTF-8");
    assert_eq!(
        ir.matches("call void @js_register_path_module_table(")
            .count(),
        1,
        "{ir}"
    );
    assert!(!ir.contains("js_register_path_init"), "{ir}");
    assert!(!ir.contains("__perry_lazy_path_inits"), "{ir}");
    let table = ir
        .lines()
        .find(|line| line.contains("__perry_path_module_table = private constant"))
        .unwrap_or_else(|| panic!("missing module table\n{ir}"));
    assert!(table.contains("[3 x { ptr, i64, ptr }]"), "{table}");
    let a = table.find("ptr @a_js__init").expect("row a");
    let b = table.find("ptr @b_js__init").expect("row b");
    let c = table.find("ptr @c_js__init").expect("row c");
    assert!(a < b && b < c, "rows sorted by path: {table}");
    assert!(
        ir.contains(", i64 3)"),
        "the call passes the row count\n{ir}"
    );
}

#[test]
fn unknown_function_fallback_is_module_scoped() {
    let ir = emitted_ir("dylib");
    assert!(
        ir.contains("@__perry_wrap_perry_unknown_func_gc_exit_teardown_ts("),
        "the fallback wrapper must be unique after codegen-unit promotion"
    );
    assert!(
        !ir.contains("@__perry_wrap_perry_unknown_func("),
        "the old process-global fallback collides across split modules"
    );
}

#[test]
fn dylib_closures_keep_native_roots() {
    // #8081: the runtime rebuilds its stack-map index at module init and
    // discovers compact GC maps in every loaded image, so a dlopen'ed app
    // dylib keeps the same native-root lowering as an executable. Demoting
    // dylibs to shadow frames would leave the provider gate exercising a
    // lowering production never ships.
    let _native = crate::codegen::helpers::NativeRootsPin::scan();
    let mut module = empty_module();
    module.init.push(Stmt::Let {
        lexical: false,
        byte_offset: 0,
        id: 0,
        name: "parse_query".to_string(),
        ty: Type::Any,
        mutable: false,
        init: Some(Expr::Closure {
            type_params: Vec::new(),
            byte_offset: 0,
            func_id: 1,
            params: Vec::new(),
            return_type: Type::Any,
            body: vec![
                Stmt::Let {
                    lexical: false,
                    byte_offset: 0,
                    id: 2,
                    name: "result".to_string(),
                    ty: Type::Array(Box::new(Type::Any)),
                    mutable: true,
                    init: Some(Expr::Array(Vec::new(), None)),
                },
                Stmt::Return(Some(Expr::LocalGet(2)), 0),
            ],
            captures: Vec::new(),
            mutable_captures: Vec::new(),
            captures_this: false,
            captures_new_target: false,
            construct_only: false,
            enclosing_class: None,
            is_arrow: true,
            is_async: false,
            is_generator: false,
            is_strict: true,
        }),
    });

    let ir = String::from_utf8(compile_module(&module, entry_opts("dylib")).unwrap())
        .expect("LLVM IR should be UTF-8");
    let closure = ir
        .split("define ")
        .find(|body| body.starts_with("double @perry_closure_") && body.contains("__1("))
        .unwrap_or_else(|| panic!("missing closure body in dylib IR:\n{ir}"));
    assert!(
        closure.contains("\"perry-inline-carrier\""),
        "dylib closure must keep the scan lowering:\n{closure}"
    );
    assert!(
        !closure.contains("call ptr @js_shadow_frame_enter(i32 "),
        "dylib roots must not be demoted to the shadow stack:\n{closure}"
    );
}

/// #10360: `--platform bun` seeds `__perry_runtime.setBunPlatform()` into
/// module init; it must lower to the runtime flag setter, which the fetch
/// Response paths read to follow Bun's null-body-status leniency.
#[test]
fn set_bun_platform_marker_lowers_to_the_runtime_flag_setter() {
    let mut module = empty_module();
    module.init = vec![Stmt::Expr(Expr::NativeMethodCall {
        byte_offset: 0,
        module: "__perry_runtime".to_string(),
        class_name: None,
        object: None,
        method: "setBunPlatform".to_string(),
        args: Vec::new(),
    })];
    let ir = String::from_utf8(compile_module(&module, entry_opts("executable")).unwrap())
        .expect("LLVM IR should be UTF-8");
    assert!(
        ir.contains("call void @js_set_bun_platform()"),
        "expected the Bun platform marker call in module init:\n{ir}"
    );
    // Control: the default (node) platform never emits the call.
    assert!(!emitted_ir("executable").contains("call void @js_set_bun_platform"));
}

#[test]
fn eager_literal_pools_precede_all_bodies_but_deferred_pools_stay_lazy() {
    let mut opts = entry_opts("executable");
    opts.non_entry_module_prefixes = vec!["first_ts".into(), "later_ts".into(), "lazy_ts".into()];
    std::sync::Arc::make_mut(&mut opts.deferred_module_prefixes).insert("lazy_ts".into());
    let ir = String::from_utf8(compile_module(&empty_module(), opts).unwrap()).unwrap();
    let first_body = ir.find("call void @first_ts__init()").unwrap();
    let later_body = ir.find("call void @later_ts__init()").unwrap();
    let first_pool = ir
        .find("ptr @__perry_prepare_literals_first_ts to i64")
        .unwrap();
    let later_pool = ir
        .find("ptr @__perry_prepare_literals_later_ts to i64")
        .unwrap();
    assert!(first_pool < first_body && later_pool < first_body && first_body < later_body);
    assert!(!ir.contains("ptr @__perry_prepare_literals_lazy_ts to i64"));
    assert!(!ir.contains("call void @lazy_ts__init()"));
}

#[test]
fn deferred_namespace_creation_is_cached_rooted_and_does_not_evaluate() {
    let mut opts = entry_opts("executable");
    opts.is_entry_module = false;
    opts.is_dynamic_import_target = true;
    let ir = String::from_utf8(compile_module(&empty_module(), opts).unwrap()).unwrap();
    let getter = ir
        .split("define ")
        .find(|body| body.contains("__deferred_namespace()"))
        .expect("deferred namespace getter");
    assert!(getter.contains("call void @js_gc_register_global_root"));
    assert!(getter.contains("call double @js_create_deferred_namespace"));
    assert!(
        !getter.contains("__init()"),
        "constructing the identity must not evaluate"
    );
    let evaluator = ir
        .split("define ")
        .find(|body| body.contains("__deferred_evaluate()"))
        .expect("deferred evaluator");
    assert!(evaluator.contains("__init()"));
    assert!(evaluator.contains("@js_deferred_namespace_not_ready"));
    assert!(evaluator.contains("__deferred_ready"));
}

#[test]
fn a_deferred_namespace_of_a_tla_program_evaluates_through_the_module_record() {
    let mut opts = entry_opts("executable");
    opts.is_entry_module = false;
    opts.is_dynamic_import_target = true;
    opts.program_has_tla = true;
    let ir = String::from_utf8(compile_module(&empty_module(), opts).unwrap()).unwrap();
    let evaluator = ir
        .split("define ")
        .find(|body| body.contains("__deferred_evaluate()"))
        .expect("deferred evaluator");
    assert!(evaluator.contains("__async_record()"));
    assert!(evaluator.contains("call double @js_async_module_deferred_evaluate("));
    assert!(!ir.contains("__deferred_ready"), "no guard byte exists");
}

#[test]
fn a_module_namespace_is_built_once_without_its_body() {
    // #11826: a static namespace read in an import cycle runs before the
    // module's body; it builds the namespace and evaluates nothing.
    let mut opts = entry_opts("executable");
    opts.is_entry_module = false;
    opts.is_dynamic_import_target = true;
    let ir = String::from_utf8(compile_module(&empty_module(), opts).unwrap()).unwrap();
    let defined = |suffix: &str| {
        ir.split("define ")
            .find(|body| body.lines().next().is_some_and(|h| h.contains(suffix)))
            .unwrap_or_else(|| panic!("{suffix}:\n{ir}"))
    };
    let populate = defined("__ns_populate()");
    assert!(populate.contains("@__perry_ns_built_"), "once: {populate}");
    assert!(populate.contains("@js_create_namespace"), "{populate}");
    assert!(
        !populate.contains("__init()"),
        "evaluates nothing: {populate}"
    );
    let body = defined("__init_body()");
    assert!(
        body.contains("__ns_populate()"),
        "the init tail builds it: {body}"
    );
    assert!(!body.contains("@js_create_namespace"), "{body}");
}

/// The function whose header holds `suffix`, in `ir`.
fn defined<'a>(ir: &'a str, suffix: &str) -> &'a str {
    ir.split("define ")
        .find(|body| body.lines().next().is_some_and(|h| h.contains(suffix)))
        .unwrap_or_else(|| panic!("{suffix}:\n{ir}"))
}

#[test]
fn an_import_call_target_builds_its_namespace_before_its_dependencies() {
    // The `import()` can run in a dependency's body or in the module's own.
    for kind in [
        perry_hir::ModuleInitKind::Eager,
        perry_hir::ModuleInitKind::Deferred,
    ] {
        let mut hir = empty_module();
        hir.init_kind = kind;
        let mut opts = entry_opts("executable");
        opts.is_entry_module = false;
        opts.is_dynamic_import_target = true;
        opts.is_import_call_target = true;
        opts.module_init_deps = vec!["dep_ts".into()];
        let ir = String::from_utf8(compile_module(&hir, opts).unwrap()).unwrap();
        let build = match kind {
            perry_hir::ModuleInitKind::Eager => "__ns_populate()",
            _ => "__ns_build()",
        };
        let evaluate = defined(&ir, "__init_evaluate()");
        let built = evaluate.find(build).expect("the namespace is built");
        assert!(
            built < evaluate.find("@dep_ts__init()").unwrap(),
            "{evaluate}"
        );
        let builder = defined(&ir, build);
        assert!(
            builder.contains("@js_create_namespace") && !builder.contains("__init()"),
            "{builder}"
        );
        assert!(!defined(&ir, "__init_body()").contains(build), "once: {ir}");
    }
}

#[test]
fn a_namespace_built_before_its_module_runs_makes_no_class() {
    // A class function takes its parent when it is made: here the `extends`
    // clause has not run, so the entry reads the class when it is read.
    for ahead in [true, false] {
        let mut opts = entry_opts("executable");
        opts.is_entry_module = false;
        opts.is_dynamic_import_target = true;
        opts.is_import_call_target = ahead;
        opts.namespace_entries = vec![crate::NamespaceEntry {
            name: "C".into(),
            kind: crate::NamespaceEntryKind::LocalClass { class_id: 7 },
        }];
        let ir = String::from_utf8(compile_module(&empty_module(), opts).unwrap()).unwrap();
        let class = "@js_class_value(i32 7)";
        let builder = defined(&ir, "__ns_populate()");
        assert_eq!(!builder.contains(class), ahead, "{builder}");
        if ahead {
            let getter = defined(&ir, "@__perry_ns_get_");
            assert!(getter.contains(class), "{getter}");
        }
    }
}

#[test]
fn an_entry_that_an_import_call_names_builds_its_namespace_before_its_dependencies() {
    let mut opts = entry_opts("executable");
    opts.is_dynamic_import_target = true;
    opts.is_import_call_target = true;
    opts.non_entry_module_prefixes = vec!["dep_ts".into()];
    let ir = String::from_utf8(compile_module(&empty_module(), opts).unwrap()).unwrap();
    let main = defined(&ir, "@main(");
    let built = main
        .find("__ns_populate()")
        .expect("the namespace is built");
    assert!(built < main.find("@dep_ts__init()").unwrap(), "{main}");
    assert!(!main.contains("@js_create_namespace"), "once: {main}");
}

#[test]
fn a_reexported_namespace_entry_reads_its_source_when_read() {
    // #11826: an import cycle can build this namespace before `x_ts`'s; the
    // `export * as X` entry is a live accessor, never a snapshot of it.
    let mut opts = entry_opts("executable");
    opts.is_entry_module = false;
    opts.namespace_entries = vec![crate::NamespaceEntry {
        name: "X".into(),
        kind: crate::NamespaceEntryKind::NestedNamespace {
            source_prefix: "x_ts".into(),
        },
    }];
    let ir = String::from_utf8(compile_module(&empty_module(), opts).unwrap()).unwrap();
    let defined = |suffix: &str| {
        ir.split("define ")
            .find(|body| body.lines().next().is_some_and(|h| h.contains(suffix)))
            .unwrap_or_else(|| panic!("{suffix}:\n{ir}"))
    };
    let getter = defined("__0(");
    assert!(
        getter.contains("call void @x_ts__ns_populate()")
            && getter.contains("load double, ptr @__perry_ns_x_ts"),
        "{getter}"
    );
    let populate = defined("__ns_populate()");
    assert!(
        !populate.contains("@__perry_ns_x_ts"),
        "no snapshot: {populate}"
    );
}

#[test]
fn module_stack_identity_is_static_without_startup_registration() {
    let mut opts = entry_opts("executable");
    opts.target = Some("x86_64-unknown-linux-gnu".into());
    opts.app_metadata.module_source_path = Some("/app/main.mts".into());
    let ir = String::from_utf8(compile_module(&empty_module(), opts).unwrap()).unwrap();
    assert!(ir.contains("__init_body$info ="), "{ir}");
    assert!(ir.contains("__init_body$fnrec ="), "{ir}");
    assert!(ir.contains("file:///app/main.mts"), "{ir}");
    let header = ir
        .lines()
        .find(|line| line.starts_with("define ") && line.contains("__init_body("))
        .unwrap();
    assert!(header.contains("section \"perry_js_text\""), "{header}");
    assert!(
        !ir.contains("call void @js_register_function_metadata"),
        "{ir}"
    );
}

/// #17245: the runtime cannot bind the static record bounds on Mach-O, so a
/// module that publishes no callable keeps its registration there, or its
/// frame renders as `at <anonymous>`.
#[test]
fn module_stack_identity_registers_on_mach_o() {
    let mut opts = entry_opts("executable");
    opts.target = Some("aarch64-apple-darwin".into());
    opts.app_metadata.module_source_path = Some("/app/main.mts".into());
    let ir = String::from_utf8(compile_module(&empty_module(), opts).unwrap()).unwrap();
    assert!(ir.contains("file:///app/main.mts"), "{ir}");
    assert!(
        ir.contains("call void @js_register_function_metadata"),
        "{ir}"
    );
}

/// The link drops a function record with its body on every target: no record
/// is `@llvm.used`, which would make each one a root of the link (wasm:
/// `inprocess::function_layout` has the body name its record instead).
#[test]
fn no_function_record_is_a_link_root() {
    let used = |target: &str| {
        let mut opts = entry_opts("executable");
        opts.target = Some(target.into());
        opts.app_metadata.module_source_path = Some("/app/main.mts".into());
        let ir = String::from_utf8(compile_module(&empty_module(), opts).unwrap()).unwrap();
        assert!(ir.contains("$fnrec = "), "{ir}");
        ir.lines()
            .find(|line| line.starts_with("@llvm.used = "))
            .is_some_and(|line| line.contains("$fnrec"))
    };
    #[cfg(feature = "target-wasi")]
    assert!(!used("wasm32-unknown-wasip1"));
    assert!(!used("x86_64-unknown-linux-gnu"));
}

#[test]
fn dependency_stack_identity_belongs_to_the_source_body() {
    let mut opts = entry_opts("executable");
    opts.is_entry_module = false;
    opts.target = Some("x86_64-unknown-linux-gnu".into());
    opts.app_metadata.module_source_path = Some("/app/dependency.mts".into());
    let ir = String::from_utf8(compile_module(&empty_module(), opts).unwrap()).unwrap();
    assert!(ir.contains("__init_body$info ="), "{ir}");
    assert!(!ir.contains("__init_body$info = external constant"), "{ir}");
    assert!(!ir.contains("__init_evaluate$info ="), "{ir}");
    assert!(
        !ir.contains("call void @js_register_function_metadata"),
        "{ir}"
    );
}

#[test]
fn no_tla_program_emits_no_async_evaluation_path() {
    let ir = emitted_ir("executable");
    assert!(!ir.contains("js_async_module_"));
    assert!(!ir.contains("__async_record"));
    assert!(!ir.contains("__perry_async_module_"));
}

/// The IR of an entry with one dependency, `dep`.
fn entry_ir(output_type: &str, set: impl FnOnce(&mut CompileOptions)) -> String {
    let mut opts = entry_opts(output_type);
    opts.non_entry_module_prefixes = vec!["dep".to_string()];
    set(&mut opts);
    let module = empty_module();
    String::from_utf8(crate::compile_module(&module, opts).unwrap()).unwrap()
}

#[test]
fn a_program_that_may_take_an_uncaught_error_evaluates_under_a_trap() {
    let function = |ir: &str, name: &str| {
        let start = ir.find(&format!("@{name}(")).expect(name);
        let start = ir[..start].rfind("define ").expect(name);
        ir[start..start + ir[start..].find("\n}").unwrap()].to_string()
    };
    let ir = entry_ir("executable", |opts| {
        opts.app_metadata.may_take_uncaught = true;
    });
    let main = function(&ir, "main");
    assert!(main.contains("call void @js_run_entry("), "{main}");
    assert!(!main.contains("call void @dep__init()"), "{main}");
    // The dependencies are part of the entry's own guarded evaluation.
    let body = |name: &str| {
        let start = ir.find(&format!("{name}()")).expect(name);
        &ir[start..start + ir[start..].find("\n}").unwrap()]
    };
    let start = body("__entry_start");
    let started = start
        .find("store i8 1, ptr @__perry_init_done_")
        .expect(start);
    let evaluated = start.find("call void @js_run_module_init_guarded(");
    assert!(started < evaluated.expect(start), "{start}");
    let evaluate = body("__entry_evaluate");
    assert!(evaluate.contains("call void @dep__init()"), "{evaluate}");
    // The report is a queued job: a synchronous program needs the loop for it.
    for (takes, loops) in [(false, false), (true, true)] {
        let ir = entry_ir("executable", |opts| {
            opts.app_metadata.may_take_uncaught = takes;
            opts.program_is_synchronous = true;
        });
        let main = function(&ir, "main");
        assert_eq!(main.contains("event_loop"), loops, "{main}");
    }
    // The jobs an ES module entry has queued run before its error is reported.
    for (esm, synchronous, trapped) in [
        (true, false, true),
        (true, true, false),
        (false, false, false),
    ] {
        let ir = entry_ir("executable", |opts| {
            opts.app_metadata.entry_declared_esm = Some(esm);
            opts.program_is_synchronous = synchronous;
        });
        assert_eq!(ir.contains("call void @js_run_entry("), trapped, "{ir}");
    }
    // The async records of a top-level-await program hold its errors.
    for (takes, run) in [
        (false, "call void @js_async_module_entry("),
        (true, "call void @js_async_module_entry_reporting("),
    ] {
        let ir = entry_ir("executable", |opts| {
            opts.app_metadata.may_take_uncaught = takes;
            opts.program_has_tla = true;
        });
        assert!(function(&ir, "main").contains(run), "{run}");
        assert!(!ir.contains("__entry_evaluate"), "{run}");
    }
    // A library has no loop that would run the report, so its error leaves the
    // initializer at once.
    for (output, start, reports) in [
        ("executable", "main", true),
        ("dylib", "perry_module_init", false),
    ] {
        let ir = entry_ir(output, |opts| {
            opts.app_metadata.entry_declared_esm = Some(true);
            opts.program_has_tla = true;
        });
        let start = function(&ir, start);
        let reporting = start.contains("call void @js_async_module_entry_reporting(");
        assert_eq!(reporting, reports, "{start}");
    }
    for output in ["executable", "dylib"] {
        let ir = entry_ir(output, |opts| {
            opts.app_metadata.may_take_uncaught = output == "dylib";
        });
        assert!(!ir.contains("call void @js_run_entry("), "{output}");
        assert!(!ir.contains("__entry_evaluate"), "{output}");
    }
}

#[test]
fn tla_program_emits_record_owned_dependency_visitor_in_source_order() {
    let mut opts = entry_opts("executable");
    opts.program_has_tla = true;
    opts.module_init_deps = vec!["second".into()];
    opts.module_requests = vec![("first".into(), true), ("second".into(), false)];
    let ir = String::from_utf8(compile_module(&empty_module(), opts).unwrap()).unwrap();
    let start = ir
        .find("__async_dependencies(i64 %module, i64 %requests)")
        .unwrap();
    let requests: Vec<&str> = ir[start..]
        .lines()
        .take_while(|line| *line != "}")
        .filter(|line| line.contains("call "))
        .collect();
    let [first, defers, second, evaluates] = requests[..] else {
        panic!("{requests:?}");
    };
    assert!(first.contains("call i64 @first__async_record()"));
    assert!(defers.contains("@js_async_module_request(i64 %requests") && defers.contains("i32 1)"));
    assert!(second.contains("call i64 @second__async_record()"));
    assert!(evaluates.contains("i32 0)"));
    assert!(ir.contains("call void @js_async_module_entry"));
    assert!(ir.contains("internal global [15 x i64] zeroinitializer"));
}

/// `--native-worker-image`: a browser Script compiled with the Worker program
/// lowering keeps the host's `perry_module_eval_v2` entry ABI, while its
/// module state (literal guard, string pools) is per agent, so several
/// instances run on several host threads at once. Any other browser image
/// with Worker lowering is still refused.
#[cfg(feature = "native-frontend-host")]
#[test]
fn native_worker_image_is_a_browser_script_with_agent_local_state() {
    let mut module = empty_module();
    module.name = "perry_worker_0123456789abcdef.js".to_string();
    module.browser_code_type = Some(perry_hir::BrowserCodeType::Script);
    let mut opts = entry_opts("staticlib");
    opts.program_has_worker = true;
    let ir = String::from_utf8(compile_module(&module, opts).expect("worker image compiles"))
        .expect("LLVM IR should be UTF-8");
    assert!(ir.contains("define double @perry_module_eval_v2("), "{ir}");
    assert!(
        ir.lines()
            .any(|line| line.starts_with("@__perry_literals_ready_")
                && line.contains("thread_local global")),
        "literal preparation must be agent-local:\n{ir}"
    );
    assert!(!ir.contains("call void @js_worker_threads_register_entry"));
    // The application image owns the link's one feature-installs anchor.
    assert!(
        !ir.contains(crate::stubs::FEATURE_INSTALLS_LINK_ANCHOR),
        "{ir}"
    );

    let mut module_goal = empty_module();
    module_goal.browser_code_type = Some(perry_hir::BrowserCodeType::Module);
    let mut opts = entry_opts("staticlib");
    opts.program_has_worker = true;
    let error = compile_module(&module_goal, opts).expect_err("a worker browser Module is refused");
    assert!(
        format!("{error:#}").contains("worker/top-level-await/dynamic-import"),
        "{error:#}"
    );
}

/// A module that folded reads of imported `const`s asks, before it is marked
/// as running, whether their modules have finished. Any other module gets no
/// check.
#[test]
fn the_start_of_a_module_with_folded_imports_checks_their_modules() {
    for target in crate::testing::NATIVE_TARGETS {
        folded_imports_are_checked_at_the_start(target);
    }
}

fn folded_imports_are_checked_at_the_start(target: &str) {
    let ir_of = |has_tla: bool, has_worker: bool, owners: &[(&str, &str)]| {
        let mut opts = entry_opts("executable");
        opts.target = Some(target.to_string());
        opts.is_entry_module = false;
        opts.program_has_tla = has_tla;
        opts.program_has_worker = has_worker;
        opts.app_metadata.imported_const_owners = owners
            .iter()
            .map(|(owner, name)| (owner.to_string(), name.to_string()))
            .collect();
        String::from_utf8(compile_module(&empty_module(), opts).unwrap()).unwrap()
    };
    let body_of = |ir: &str, name: &str| -> String {
        let start = ir
            .match_indices(name)
            .map(|(at, _)| ir[..at].rfind('\n').unwrap() + 1)
            .find(|line| ir[*line..].starts_with("define"))
            .unwrap_or_else(|| panic!("no definition of {name}\n{ir}"));
        ir[start..start + ir[start..].find("\n}").unwrap()].to_string()
    };
    assert!(!ir_of(false, false, &[]).contains("__import_const_owners"));

    let owners = [("keys_ts", "KEY"), ("more_ts", "MORE")];
    let ir = ir_of(false, false, &owners);
    assert!(ir.contains("@__perry_init_done_keys_ts = external global i64"));
    let check = body_of(&ir, "__import_const_owners()");
    for owner in ["keys_ts", "more_ts"] {
        assert!(check.contains(&format!("load i8, ptr @__perry_init_done_{owner}")));
    }
    assert_eq!(check.matches("@js_throw_reference_error_tdz").count(), 2);
    let start = body_of(&ir, "__init()");
    let call = start.find("__import_const_owners()").unwrap();
    assert!(call < start.find("store i8 1").unwrap(), "{start}");

    let ir = ir_of(false, true, &owners[..1]);
    // With a Worker every agent evaluates the graph, so the state is the
    // thread's own. The declaration has the model of the owner's definition
    // (this module defines its own state the same way): local-exec in an ELF
    // executable; Mach-O has one model, the thread-local variable descriptor.
    let tls = if target.contains("apple") {
        "thread_local"
    } else {
        "thread_local(localexec)"
    };
    for state in [
        format!("@__perry_init_done_keys_ts = external {tls} global i64\n"),
        format!("_ts = {tls} global i64 0\n"),
    ] {
        assert!(ir.contains(&state), "{target}: {state}{ir}");
    }

    let ir = ir_of(true, false, &owners[..1]);
    let check = body_of(&ir, "__import_const_owners()");
    assert!(
        check.contains("call i64 @keys_ts__async_record()"),
        "{check}"
    );
    // The status is read where the runtime declares it, on every target.
    let offset = perry_abi::ASYNC_MODULE_STATUS_OFFSET;
    assert!(check.contains(&format!(", {offset}\n")), "{check}");
    let evaluated = perry_abi::ASYNC_MODULE_EVALUATED;
    assert!(check.contains(&format!(", {evaluated}\n")), "{check}");
    assert!(body_of(&ir, "__init_body()").contains("__import_const_owners()"));
}

/// The rule of `perry.permissions` is set before any module runs, and a
/// program without one says nothing about it.
#[test]
fn the_text_rule_is_installed_only_where_there_is_one() {
    let ir = |text_rule: Option<&str>| {
        let mut opts = entry_opts("executable");
        opts.non_entry_module_prefixes = vec!["lib_cjs".to_string()];
        opts.app_metadata.text_rule = text_rule.map(str::to_string);
        String::from_utf8(compile_module(&empty_module(), opts).unwrap()).unwrap()
    };
    assert!(!ir(None).contains("call void @js_text_rule_install("));
    for texts in ["", "1 + 1\0(function(){\nreturn 1\n})"] {
        let ir = ir(Some(texts));
        let install = ir
            .find("call void @js_text_rule_install(")
            .expect("installed");
        assert!(install < ir.find("call void @lib_cjs__init()").unwrap());
    }
}

/// A linked native library can call `setenv`, which no kept answer of
/// `process.env` sees.
#[test]
fn a_program_with_native_libraries_keeps_no_environment_reads() {
    let call = "call void @js_process_note_foreign_code()";
    assert!(!entry_ir("executable", |_| {}).contains(call));
    let ir = entry_ir("executable", |opts| {
        opts.native_library_functions = vec![(
            "native_setenv".to_string(),
            Vec::new(),
            perry_api_manifest::NativeAbiType::Void,
        )];
    });
    assert!(ir.contains(call));
}
