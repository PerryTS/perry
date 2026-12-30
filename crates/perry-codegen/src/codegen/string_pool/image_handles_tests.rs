use super::emit_string_pool;
use crate::codegen::string_pool::StringPoolInputs;
use crate::module::LlModule;
use crate::strings::StringPool;
use std::collections::{HashMap, HashSet};

fn emitted(target: &str, agent_strings_tls: bool) -> String {
    emitted_for_output(target, agent_strings_tls, "executable")
}

fn emitted_for_output(target: &str, agent_strings_tls: bool, output: &str) -> String {
    let mut strings = StringPool::with_prefix("probe".into());
    strings.intern("literal");
    if output != "executable" {
        strings.intern("globalThis");
    }
    let mut module = LlModule::new(target);
    emit_string_pool(
        &mut module,
        &strings,
        "probe",
        StringPoolInputs {
            agent_strings_tls,
            permanent_image: output != "dylib",
            seed_image: false,
            class_keys_init_data: &[],
            class_header_image_inits: &HashMap::new(),
            class_birth_reps: &HashMap::new(),
            class_ids: &HashMap::new(),
            classes: &HashMap::<String, &perry_hir::Class>::new(),
            module_classes: &[],
            hir_module: &perry_hir::Module::new("probe.ts"),
            layouts: &crate::layout_families::ProgramLayouts::default(),
            class_display_names: &HashMap::new(),
            class_source_text: &HashMap::new(),
            ctor_arity_overrides: &HashMap::new(),
            imported_class_ctors: &HashMap::new(),
            closure_rest_params: &HashMap::new(),
            closure_arities: &HashMap::new(),
            closure_lengths: &HashMap::new(),
            closure_arrow_functions: &HashSet::new(),
            trusted_box_closures: &HashMap::new(),
            versioned_loop_callbacks: &HashSet::new(),
            user_fn_wrapper_rest: &[],
            closure_synthetic_arguments: &HashSet::new(),
            user_fn_wrapper_synthetic_arguments: &HashSet::new(),
            closure_rest_and_arguments: &HashSet::new(),
            user_fn_wrapper_rest_and_arguments: &HashSet::new(),
            user_fn_wrapper_arity: &[],
            user_fn_wrapper_length: &[],
            user_fn_wrapper_strict: &HashSet::new(),
            user_fn_display_names: &[],
            user_fn_source: &[],
            fresh_class_templates: &HashSet::new(),
            module_roots: &super::ModuleRoots::new(
                "probe",
                &HashMap::new(),
                &HashMap::new(),
                &HashMap::new(),
                &HashMap::new(),
            ),
        },
    );
    module.to_ir()
}

#[test]
fn executable_image_handles_are_boxed_at_runtime_for_relocation_limited_targets() {
    for target in [
        "arm64-apple-macosx15.0.0",
        "x86_64-apple-darwin",
        "aarch64-apple-ios-simulator",
        "arm64-apple-tvos",
        "arm64-apple-watchos",
        "arm64-apple-xros",
        "wasm32-wasip2",
        "wasm32-unknown-unknown",
    ] {
        let ir = emitted(target, false);
        assert!(
            ir.contains("@perry_image_literal_0_6c69746572616c = weak_odr constant"),
            "{target}\n{ir}"
        );
        assert!(
            ir.contains(&format!("@{} = internal global double 0.0", handle())),
            "{target}\n{ir}"
        );
        assert!(
            ir.contains("getelementptr i8, ptr @perry_image_literal_0_6c69746572616c, i64 8"),
            "{target}"
        );
        assert!(ir.contains("call double @js_nanbox_string(i64"), "{target}");
        assert!(ir.contains("store double %"), "{target}");
        assert!(
            ir.contains("@__perry_agent_strings_ready_probe = internal global i8 0"),
            "{target}"
        );
        assert!(
            ir.contains("call void @__perry_agent_strings_probe_chunk0()"),
            "{target}"
        );
        assert!(
            !ir.contains("add (i64 ptrtoint"),
            "{target} emitted a tagged pointer relocation"
        );
        assert!(!ir.contains("js_string_pool_atom"), "{target}");
    }

    let linux = emitted("aarch64-unknown-linux-gnu", false);
    assert!(linux.contains(&format!(
        "@{} = internal externally_initialized constant double bitcast",
        handle()
    )));
    assert!(linux.contains("add (i64 ptrtoint"));
    assert!(linux.contains("@perry_image_literal_0_6c69746572616c = weak_odr constant"));
    assert!(!linux.contains("js_nanbox_string"));
    // Image literals register nothing per agent: the agent's atom table is
    // born holding every image string. Where the handle is a link-time
    // constant nothing is boxed or stored at run time either.
    assert!(!linux.contains("perry_property_atoms_"), "{linux}");
    assert!(
        !linux.contains("js_string_register_property_atoms"),
        "{linux}"
    );
    assert!(!linux.contains("call void @js_gc_register_global_root("));
    assert!(!linux.contains("call i64 @js_string_pool_atom("));
}

#[test]
fn runtime_boxed_image_handles_are_shared_and_the_ready_guard_follows_agent_tls_mode() {
    let single_agent = emitted("arm64-apple-macosx15.0.0", false);
    assert!(single_agent.contains(&format!("@{} = internal global double 0.0", handle())));
    assert!(single_agent.contains("@__perry_agent_strings_ready_probe = internal global i8 0"));

    let worker_agent = emitted("arm64-apple-macosx15.0.0", true);
    assert!(
        worker_agent.contains(&format!("@{} = internal global double 0.0", handle())),
        "a literal of the image has the same handle in every agent\n{worker_agent}"
    );
    assert!(
        worker_agent
            .contains("@__perry_agent_strings_ready_probe = internal thread_local global i8 0")
    );
    // One agent stores the shared words, the others wait until it has.
    assert!(!single_agent.contains("__perry_shared_strings_state_probe"));
    let prepare = &worker_agent[worker_agent
        .find("define void @__perry_prepare_agent_strings_probe(")
        .unwrap()..];
    let prepare = &prepare[..prepare.find("\n}").unwrap()];
    let at = |text: &str| {
        prepare
            .find(text)
            .unwrap_or_else(|| panic!("{text}\n{prepare}"))
    };
    let state = "ptr @__perry_shared_strings_state_probe";
    let claim = at(&format!("cmpxchg {state}, i8 0, i8 1 acquire acquire"));
    let store = at("call void @__perry_agent_strings_probe_chunk0()");
    let publish = at(&format!("store atomic i8 2, {state} release"));
    assert!(claim < store && store < publish, "{prepare}");
    at(&format!("load atomic i8, {state} acquire"));
    at("call i32 @sched_yield()");
    assert!(
        !emitted("aarch64-unknown-linux-gnu", true).contains("__perry_shared_strings_state_probe"),
        "a link-time constant is stored by nobody"
    );
}

#[test]
fn native_managed_pool_handles_register_boxed_roots_before_the_next_allocation() {
    // Only an image that can be unmapped keeps pool handles: a permanent
    // staticlib takes image literals (`image_literals_follow_image_lifetime`).
    let output = "dylib";
    for tls in [false, true] {
        let ir = emitted_for_output("x86_64-pc-windows-msvc", tls, output);
        let start = ir
            .find("define void @__perry_agent_strings_probe_chunk0(")
            .unwrap();
        let body = &ir[start..];
        let body = &body[..body.find("\n}").unwrap()];
        assert_eq!(body.matches("call i64 @js_string_pool_atom(").count(), 2);
        let registrations: Vec<_> = body
            .match_indices("call void @js_gc_register_global_root(")
            .map(|(at, _)| at)
            .collect();
        if cfg!(feature = "native-frontend-host") {
            assert_eq!(registrations.len(), 2, "{output} tls={tls}\n{body}");
            let mut previous = 0;
            for (index, registration) in registrations.into_iter().enumerate() {
                let region = &body[previous..registration];
                assert_eq!(region.matches("call i64 @js_string_pool_atom(").count(), 1);
                let boxed = region.find("call double @js_nanbox_string(i64").unwrap();
                let store = region
                    .find(&format!(", ptr @probe_.str.{index}.handle"))
                    .unwrap();
                let address = region
                    .find(&format!("ptrtoint ptr @probe_.str.{index}.handle to i64"))
                    .unwrap();
                assert!(boxed < store && store < address);
                previous = registration;
            }
        } else {
            assert!(
                registrations.is_empty(),
                "standalone lifetime contract changed"
            );
        }
    }
    for target in ["x86_64-pc-windows-msvc", "arm64-apple-macosx15.0.0"] {
        let ir = emitted(target, false);
        assert!(
            !ir.contains("call void @js_gc_register_global_root("),
            "genuine image leaves must remain unrooted: {target}"
        );
    }
}

/// The handle global of the fixture's literal.
fn handle() -> String {
    let mut pool = crate::strings::StringPool::with_prefix("probe".to_string());
    let idx = pool.intern("literal");
    pool.entry(idx).handle_global.clone()
}
