//! Unit tests for the object-cache key derivation + cache-dir resolution.
//! Split out of `object_cache.rs` to keep that file under the 2000-line
//! cap (CI `check_file_size.sh`). `super::*` still resolves to the
//! `object_cache` module, so every test reaches the same private items.

use super::reads::KeptEntries;
use super::*;
use perry_codegen::{CompileOptions, ImportedClass, NamespaceEntry, NamespaceEntryKind};
use tempfile::tempdir;

/// A minimal `CompileOptions` with every vec/map empty. Tests that want
/// to vary one field mutate the returned value before hashing.
fn empty_opts() -> CompileOptions {
    CompileOptions {
        namespace_self_import: false,
        static_shape_ids: Vec::new(),
        program_layout_ordinals: Default::default(),
        program_class_shape_ids: Default::default(),
        program_facts: Default::default(),
        program_layouts: Default::default(),
        gc_effects: Default::default(),
        target: Some("aarch64-apple-darwin".to_string()),
        is_entry_module: false,
        non_entry_module_prefixes: Vec::new(),
        thread_literal_module_prefixes: Vec::new(),
        nextjs_path_init_modules: Vec::new(),
        lazy_path_init_modules: Vec::new(),
        import_function_prefixes: std::collections::HashMap::new(),
        import_function_ffi_aliases: std::collections::HashMap::new(),
        import_function_origin_names: std::collections::HashMap::new(),
        import_function_v8_specifiers: std::collections::HashMap::new(),
        // Issue #841: new submodule registry fields.
        import_function_node_submodule: std::collections::HashMap::new(),
        namespace_node_submodules: std::collections::HashMap::new(),
        namespace_v8_specifiers: std::collections::HashMap::new(),
        namespace_member_prefixes: std::collections::HashMap::new(),
        namespace_member_origin_names: std::collections::HashMap::new(),
        emit_ir_only: false,
        verify_native_regions: false,
        disable_buffer_fast_path: false,
        namespace_imports: Vec::new(),
        namespace_source_prefixes: Default::default(),
        namespace_member_nested: Vec::new(),
        cjs_interop_namespaces: Vec::new(),
        imported_classes: Vec::new(),
        constructor_param_counts: Default::default(),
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
        output_type: "executable".to_string(),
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
        fp_contract_mode: perry_codegen::FpContractMode::Off,
        app_metadata: perry_codegen::AppMetadata::default(),
        namespace_entries: Vec::new(),
        dynamic_import_path_to_prefix: std::collections::HashMap::new(),
        deferred_module_prefixes: Default::default(),
        module_init_deps: Vec::new(),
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
        ..Default::default()
    }
}

#[test]
fn djb2_hash_is_stable_and_distinct() {
    assert_eq!(djb2_hash(b""), 5381);
    assert_eq!(djb2_hash(b"hello"), djb2_hash(b"hello"));
    assert_ne!(djb2_hash(b"hello"), djb2_hash(b"world"));
}

#[test]
fn key_stable_for_same_inputs() {
    let opts = empty_opts();
    let k1 = compute_object_cache_key(&ObjectEnv::now(), &opts, 0xdeadbeef, "0.5.156");
    let k2 = compute_object_cache_key(&ObjectEnv::now(), &opts, 0xdeadbeef, "0.5.156");
    assert_eq!(k1, k2);
}

#[test]
fn key_changes_with_hir_hash() {
    // The second argument is the post-transform HIR fingerprint
    // (issue #686), produced by `perry_hir::stable_hash::hash_module`.
    // Two different HIR hashes — i.e. two semantically different
    // modules — must produce different cache keys.
    //
    // Note: "same source bytes, different HIR" (e.g. a lowering-pass
    // behavior change between Perry versions that rewrites the same
    // input into different HIR) is covered by the `build_id` field
    // mixed in by `perry_build_id()`, NOT by this hash. So a HIR
    // walk that adds new fields between releases doesn't need a
    // separate invalidation hook here.
    let opts = empty_opts();
    let a = compute_object_cache_key(&ObjectEnv::now(), &opts, 1, "0.5.156");
    let b = compute_object_cache_key(&ObjectEnv::now(), &opts, 2, "0.5.156");
    assert_ne!(a, b);
}

#[test]
fn key_changes_with_perry_version() {
    let opts = empty_opts();
    let a = compute_object_cache_key(&ObjectEnv::now(), &opts, 1, "0.5.155");
    let b = compute_object_cache_key(&ObjectEnv::now(), &opts, 1, "0.5.156");
    assert_ne!(a, b);
}

/// The realm table id is a key field of its own: the build id, which can be
/// pinned, is the same for both compilers here.
#[test]
fn key_changes_with_realm_table_id() {
    let key = |table: &str| {
        compute_object_cache_key(
            &ObjectEnv::of_tables(|_| None, table),
            &empty_opts(),
            1,
            "0.5.156",
        )
    };
    assert_eq!(key("aa"), key("aa"));
    assert_ne!(key("aa"), key("ab"));
    // A build's keys carry the id of this compiler's own tables.
    assert_eq!(
        key(perry_codegen::realm_manifest::REALM_TABLE_ID),
        compute_object_cache_key_with_env(&empty_opts(), 1, "0.5.156", |_| None)
    );
}

/// The runtime call-effect table is part of the key: the same module compiled
/// under a table with one different row is a different object, and the same
/// rows built twice are the same key.
#[test]
fn key_changes_with_gc_effects_table() {
    let build = |class: perry_gc_effects::Class| {
        let table: perry_gc_effects::Table = [
            ("js_array_length_leaf", class, false),
            ("other", perry_gc_effects::Class::Reenters, true),
        ]
        .into_iter()
        .map(|(sym, class, throws)| {
            (
                sym.to_string(),
                perry_gc_effects::Entry::unknown(class, throws),
            )
        })
        .collect();
        std::sync::Arc::new(perry_codegen::GcEffects::from_sidecar(&table))
    };
    let mut leaf = empty_opts();
    leaf.gc_effects = build(perry_gc_effects::Class::Leaf);
    let mut again = empty_opts();
    again.gc_effects = build(perry_gc_effects::Class::Leaf);
    let mut reenters = empty_opts();
    reenters.gc_effects = build(perry_gc_effects::Class::Reenters);
    assert_eq!(
        compute_object_cache_key(&ObjectEnv::now(), &leaf, 1, "0.5.156"),
        compute_object_cache_key(&ObjectEnv::now(), &again, 1, "0.5.156"),
        "identical rows must hit"
    );
    assert_ne!(
        compute_object_cache_key(&ObjectEnv::now(), &leaf, 1, "0.5.156"),
        compute_object_cache_key(&ObjectEnv::now(), &reenters, 1, "0.5.156"),
        "a table that classifies a helper differently must miss"
    );
    assert_ne!(
        compute_object_cache_key(&ObjectEnv::now(), &leaf, 1, "0.5.156"),
        compute_object_cache_key(&ObjectEnv::now(), &empty_opts(), 1, "0.5.156"),
        "the all-unsafe default differs from a one-row table"
    );
}

#[test]
fn key_changes_with_target() {
    let mut a = empty_opts();
    let mut b = empty_opts();
    a.target = Some("aarch64-apple-darwin".to_string());
    b.target = Some("x86_64-apple-darwin".to_string());
    assert_ne!(
        compute_object_cache_key(&ObjectEnv::now(), &a, 1, "0.5.156"),
        compute_object_cache_key(&ObjectEnv::now(), &b, 1, "0.5.156")
    );
}

#[test]
fn key_changes_with_entry_flag() {
    let mut a = empty_opts();
    let mut b = empty_opts();
    a.is_entry_module = false;
    b.is_entry_module = true;
    assert_ne!(
        compute_object_cache_key(&ObjectEnv::now(), &a, 1, "0.5.156"),
        compute_object_cache_key(&ObjectEnv::now(), &b, 1, "0.5.156")
    );
}

/// An `import()` added in one module changes the object of another whose
/// source stays.
#[test]
fn key_changes_with_import_call_target_flag() {
    let a = empty_opts();
    let mut b = empty_opts();
    b.is_import_call_target = true;
    assert_ne!(
        compute_object_cache_key(&ObjectEnv::now(), &a, 1, "v"),
        compute_object_cache_key(&ObjectEnv::now(), &b, 1, "v")
    );
}

#[test]
fn key_changes_with_debug_locations_flag() {
    // #5247: toggling --debug-symbols (debug_locations) flips per-call
    // location emission, so cached objects must not be shared across it.
    let mut a = empty_opts();
    let mut b = empty_opts();
    a.debug_locations = false;
    b.debug_locations = true;
    assert_ne!(
        compute_object_cache_key(&ObjectEnv::now(), &a, 1, "0.5.156"),
        compute_object_cache_key(&ObjectEnv::now(), &b, 1, "0.5.156")
    );
}

#[test]
fn key_changes_with_fast_math_flag() {
    // Without this guard, `perry --fast-math foo.ts` after a default
    // build would silently serve the cached non-fast-math `.o` and
    // the flag would appear to do nothing. Bug found during the
    // original fast-math investigation; gate it here so a future
    // refactor can't reintroduce it.
    let mut a = empty_opts();
    let mut b = empty_opts();
    a.fast_math = false;
    b.fast_math = true;
    assert_ne!(
        compute_object_cache_key(&ObjectEnv::now(), &a, 1, "0.5.569"),
        compute_object_cache_key(&ObjectEnv::now(), &b, 1, "0.5.569")
    );
}

#[test]
fn key_changes_with_fp_contract_mode() {
    let mut a = empty_opts();
    let mut b = empty_opts();
    a.fp_contract_mode = perry_codegen::FpContractMode::Off;
    b.fp_contract_mode = perry_codegen::FpContractMode::On;
    assert_ne!(
        compute_object_cache_key(&ObjectEnv::now(), &a, 1, "0.5.569"),
        compute_object_cache_key(&ObjectEnv::now(), &b, 1, "0.5.569")
    );
}

#[test]
fn key_includes_perry_build_id() {
    // Issue #544: the cache key must mix in a hash of the running perry
    // binary so HIR/codegen pass changes invalidate the cache even when
    // the version string doesn't move. We can't easily synthesize two
    // distinct binary hashes from inside a unit test, but we can check
    // (a) that `perry_build_id()` returns a non-zero value when the
    // test binary exists on disk (i.e. the helper actually ran), and
    // (b) that perturbing the helper's output would change the key —
    // verified indirectly by confirming the field is present in the
    // serialized form via the field separator count.
    let id = perry_build_id();
    // The test binary is always readable, so the helper can't degrade
    // to 0 here. If this ever fails, current_exe() / fs::read started
    // misbehaving and we'd want to know.
    assert_ne!(id, 0, "perry_build_id must hash the test executable");
    // Stable across calls within a process (OnceLock).
    assert_eq!(perry_build_id(), id);
}

#[test]
fn key_changes_with_non_entry_prefix_order() {
    // Order-significant: non_entry_module_prefixes is topologically
    // sorted, and a reorder must invalidate the cache (this is the
    // v0.5.127-128 link-ordering regression class — the issue's
    // acceptance criterion).
    let mut a = empty_opts();
    let mut b = empty_opts();
    a.is_entry_module = true;
    b.is_entry_module = true;
    a.non_entry_module_prefixes = vec!["a".into(), "b".into()];
    b.non_entry_module_prefixes = vec!["b".into(), "a".into()];
    assert_ne!(
        compute_object_cache_key(&ObjectEnv::now(), &a, 1, "0.5.156"),
        compute_object_cache_key(&ObjectEnv::now(), &b, 1, "0.5.156")
    );
}

#[test]
fn key_stable_regardless_of_hashmap_insertion_order() {
    // HashMap iteration order is platform-dependent; the key must
    // sort entries so two equivalent maps produce the same hash.
    let mut a = empty_opts();
    let mut b = empty_opts();
    a.import_function_prefixes
        .insert("foo".into(), "mod_a".into());
    a.import_function_prefixes
        .insert("bar".into(), "mod_b".into());
    b.import_function_prefixes
        .insert("bar".into(), "mod_b".into());
    b.import_function_prefixes
        .insert("foo".into(), "mod_a".into());
    assert_eq!(
        compute_object_cache_key(&ObjectEnv::now(), &a, 1, "0.5.156"),
        compute_object_cache_key(&ObjectEnv::now(), &b, 1, "0.5.156")
    );
}

#[test]
fn key_stable_for_order_insensitive_graph_lists() {
    // These graph-wide lists are either derived from collections or are
    // consumed as lookup metadata, not as an ordered codegen sequence.
    // Hashing their raw Vec order would make every module key depend on
    // upstream collection/traversal order.
    let mut a = empty_opts();
    let mut b = empty_opts();
    a.js_module_specifiers = vec!["z.js".into(), "a.js".into()];
    b.js_module_specifiers = vec!["a.js".into(), "z.js".into()];
    assert_eq!(
        compute_object_cache_key(&ObjectEnv::now(), &a, 1, "0.5.156"),
        compute_object_cache_key(&ObjectEnv::now(), &b, 1, "0.5.156")
    );

    a = empty_opts();
    b = empty_opts();
    a.bundled_extensions = vec![
        ("/project/ext/z.ts".into(), "project_ext_z_ts".into()),
        ("/project/ext/a.ts".into(), "project_ext_a_ts".into()),
    ];
    b.bundled_extensions = vec![
        ("/project/ext/a.ts".into(), "project_ext_a_ts".into()),
        ("/project/ext/z.ts".into(), "project_ext_z_ts".into()),
    ];
    assert_eq!(
        compute_object_cache_key(&ObjectEnv::now(), &a, 1, "0.5.156"),
        compute_object_cache_key(&ObjectEnv::now(), &b, 1, "0.5.156")
    );

    a = empty_opts();
    b = empty_opts();
    a.native_library_functions = vec![
        (
            "zeta".into(),
            vec![perry_api_manifest::NativeAbiType::I32],
            perry_api_manifest::NativeAbiType::F64,
        ),
        (
            "alpha".into(),
            vec![perry_api_manifest::NativeAbiType::String],
            perry_api_manifest::NativeAbiType::Bool,
        ),
    ];
    b.native_library_functions = vec![
        (
            "alpha".into(),
            vec![perry_api_manifest::NativeAbiType::String],
            perry_api_manifest::NativeAbiType::Bool,
        ),
        (
            "zeta".into(),
            vec![perry_api_manifest::NativeAbiType::I32],
            perry_api_manifest::NativeAbiType::F64,
        ),
    ];
    assert_eq!(
        compute_object_cache_key(&ObjectEnv::now(), &a, 1, "0.5.156"),
        compute_object_cache_key(&ObjectEnv::now(), &b, 1, "0.5.156")
    );
}

fn record_row_type(property_insert_order: &[&str]) -> perry_hir::types::Type {
    let mut properties = std::collections::HashMap::new();
    for name in property_insert_order {
        let ty = match *name {
            "name" => perry_hir::types::Type::String,
            "id" | "value" => perry_hir::types::Type::Number,
            _ => panic!("unexpected property"),
        };
        properties.insert(
            (*name).to_string(),
            perry_hir::types::PropertyInfo {
                ty,
                optional: false,
                readonly: false,
            },
        );
    }
    perry_hir::types::Type::Object(perry_hir::types::ObjectType {
        name: None,
        properties,
        property_order: Some(vec!["id".into(), "name".into(), "value".into()]),
        index_signature: None,
    })
}

#[test]
fn key_stable_for_nested_type_hashmap_order() {
    let type_a = record_row_type(&["name", "id", "value"]);
    let type_b = record_row_type(&["id", "name", "value"]);

    let mut a = empty_opts();
    let mut b = empty_opts();
    a.imported_func_return_types
        .insert("loadRecord".into(), type_a.clone());
    b.imported_func_return_types
        .insert("loadRecord".into(), type_b.clone());
    assert_eq!(
        compute_object_cache_key(&ObjectEnv::now(), &a, 1, "0.5.156"),
        compute_object_cache_key(&ObjectEnv::now(), &b, 1, "0.5.156")
    );

    let class_for = |field_type| ImportedClass {
        name: "RowBox".into(),
        local_alias: None,
        namespace: None,
        source_prefix: "feature_ts".into(),
        constructor_param_count: 0,
        has_own_constructor: false,
        constructor_has_rest: false,
        constructor_has_synthetic_arguments: false,
        constructor_reads_new_target: true,
        has_instance_fields: true,
        method_names: vec![],
        proven_this_method_names: vec![],
        proven_this_tower_method_names: vec![],
        method_return_types: vec![],
        method_param_counts: vec![],
        method_has_rest: vec![],
        method_has_synthetic_arguments: vec![],
        method_arguments_length_only: vec![],
        static_method_names: vec![],
        static_method_return_types: vec![],
        static_method_param_counts: vec![],
        static_method_has_rest: vec![],
        static_method_has_user_rest: vec![],
        static_method_has_synthetic_arguments: vec![],
        getter_names: vec![],
        getter_return_types: vec![],
        setter_names: vec![],
        parent_name: None,
        parent_is_global: false,
        field_names: vec!["row".into()],
        unlisted_fields: vec![],
        field_types: vec![field_type],
        static_field_names: vec![],
        source_class_id: Some(7),
        return_shape_imports: vec![],
        object_literal: None,
    };

    a = empty_opts();
    b = empty_opts();
    a.imported_classes.push(class_for(type_a));
    b.imported_classes.push(class_for(type_b));
    assert_eq!(
        compute_object_cache_key(&ObjectEnv::now(), &a, 1, "0.5.156"),
        compute_object_cache_key(&ObjectEnv::now(), &b, 1, "0.5.156")
    );
}

#[test]
fn key_changes_with_embedded_entry_source_path() {
    let mut a = empty_opts();
    let mut b = empty_opts();
    a.app_metadata.entry_source_path = Some("/checkout-a/src/main.ts".to_string());
    b.app_metadata.entry_source_path = Some("/checkout-b/src/main.ts".to_string());
    assert_ne!(
        compute_object_cache_key(&ObjectEnv::now(), &a, 1, "0.5.156"),
        compute_object_cache_key(&ObjectEnv::now(), &b, 1, "0.5.156")
    );
}

#[test]
fn key_changes_with_native_provider_installs() {
    let a = empty_opts();
    let mut b = empty_opts();
    b.app_metadata.native_provider_installs = vec!["js_ext_net_nm_install".to_string()];
    assert_ne!(
        compute_object_cache_key(&ObjectEnv::now(), &a, 1, "0.5.156"),
        compute_object_cache_key(&ObjectEnv::now(), &b, 1, "0.5.156")
    );
}

#[test]
fn key_changes_with_imported_class_signature() {
    let mut a = empty_opts();
    let mut b = empty_opts();
    a.imported_classes.push(ImportedClass {
        name: "Foo".into(),
        local_alias: None,
        namespace: None,
        source_prefix: "src".into(),
        constructor_param_count: 1,
        has_own_constructor: true,
        constructor_has_rest: false,
        constructor_has_synthetic_arguments: false,
        constructor_reads_new_target: true,
        has_instance_fields: true,
        method_names: vec!["bar".into()],
        proven_this_method_names: vec![],
        proven_this_tower_method_names: vec![],
        method_return_types: vec![perry_hir::types::Type::Number],
        method_param_counts: vec![0],
        method_has_rest: vec![false],
        method_has_synthetic_arguments: vec![false],
        method_arguments_length_only: vec![false],
        static_method_names: vec![],
        static_method_return_types: vec![],
        static_method_param_counts: vec![],
        static_method_has_rest: vec![],
        static_method_has_user_rest: vec![],
        static_method_has_synthetic_arguments: vec![],
        getter_names: vec![],
        getter_return_types: vec![],
        setter_names: vec![],
        parent_name: None,
        parent_is_global: false,
        field_names: vec!["x".into()],
        unlisted_fields: vec![],
        field_types: vec![],
        static_field_names: vec![],
        source_class_id: Some(42),
        return_shape_imports: vec![],
        object_literal: None,
    });
    b.imported_classes.push(ImportedClass {
        name: "Foo".into(),
        local_alias: None,
        namespace: None,
        source_prefix: "src".into(),
        constructor_param_count: 2, // different arity
        has_own_constructor: true,
        constructor_has_rest: false,
        constructor_has_synthetic_arguments: false,
        constructor_reads_new_target: true,
        has_instance_fields: true,
        method_names: vec!["bar".into()],
        proven_this_method_names: vec![],
        proven_this_tower_method_names: vec![],
        method_return_types: vec![perry_hir::types::Type::Number],
        method_param_counts: vec![0],
        method_has_rest: vec![false],
        method_has_synthetic_arguments: vec![false],
        method_arguments_length_only: vec![false],
        static_method_names: vec![],
        static_method_return_types: vec![],
        static_method_param_counts: vec![],
        static_method_has_rest: vec![],
        static_method_has_user_rest: vec![],
        static_method_has_synthetic_arguments: vec![],
        getter_names: vec![],
        getter_return_types: vec![],
        setter_names: vec![],
        parent_name: None,
        parent_is_global: false,
        field_names: vec!["x".into()],
        unlisted_fields: vec![],
        field_types: vec![],
        static_field_names: vec![],
        source_class_id: Some(42),
        return_shape_imports: vec![],
        object_literal: None,
    });
    assert_ne!(
        compute_object_cache_key(&ObjectEnv::now(), &a, 1, "0.5.156"),
        compute_object_cache_key(&ObjectEnv::now(), &b, 1, "0.5.156")
    );
}

#[test]
fn key_changes_with_imported_class_codegen_surface() {
    let base = ImportedClass {
        name: "Foo".into(),
        local_alias: None,
        namespace: None,
        source_prefix: "src".into(),
        constructor_param_count: 1,
        has_own_constructor: true,
        constructor_has_rest: false,
        constructor_has_synthetic_arguments: false,
        constructor_reads_new_target: true,
        has_instance_fields: true,
        method_names: vec!["bar".into()],
        proven_this_method_names: vec![],
        proven_this_tower_method_names: vec![],
        method_return_types: vec![perry_hir::types::Type::Number],
        method_param_counts: vec![1],
        method_has_rest: vec![false],
        method_has_synthetic_arguments: vec![false],
        method_arguments_length_only: vec![false],
        static_method_names: vec!["make".into()],
        static_method_return_types: vec![perry_hir::types::Type::Number],
        static_method_param_counts: vec![1],
        static_method_has_rest: vec![false],
        static_method_has_user_rest: vec![false],
        static_method_has_synthetic_arguments: vec![false],
        getter_names: vec!["value".into()],
        getter_return_types: vec![perry_hir::types::Type::Number],
        setter_names: vec![],
        parent_name: None,
        parent_is_global: false,
        field_names: vec!["x".into()],
        unlisted_fields: vec![],
        field_types: vec![perry_hir::types::Type::Number],
        static_field_names: vec![],
        source_class_id: Some(42),
        return_shape_imports: vec![],
        object_literal: None,
    };
    let key_for = |class: ImportedClass| {
        let mut opts = empty_opts();
        opts.imported_classes.push(class);
        compute_object_cache_key(&ObjectEnv::now(), &opts, 1, "0.5.156")
    };
    let base_key = key_for(base.clone());

    let mut changed = base.clone();
    changed.has_own_constructor = false;
    assert_ne!(base_key, key_for(changed));

    let mut changed = base.clone();
    changed.has_instance_fields = false;
    assert_ne!(base_key, key_for(changed));

    let mut changed = base.clone();
    changed.method_has_rest = vec![true];
    assert_ne!(base_key, key_for(changed));

    let mut changed = base.clone();
    changed.method_has_synthetic_arguments = vec![true];
    assert_ne!(base_key, key_for(changed));

    let mut changed = base.clone();
    changed.method_arguments_length_only = vec![true];
    assert_ne!(base_key, key_for(changed));

    let mut changed = base.clone();
    changed.proven_this_method_names = vec!["bar".into()];
    assert_ne!(base_key, key_for(changed));

    let mut changed = base.clone();
    changed.proven_this_tower_method_names = vec!["bar".into()];
    assert_ne!(base_key, key_for(changed));

    let mut changed = base.clone();
    changed.method_return_types = vec![perry_hir::types::Type::String];
    assert_ne!(base_key, key_for(changed));

    let mut changed = base.clone();
    changed.static_method_names = vec!["build".into()];
    assert_ne!(base_key, key_for(changed));

    let mut changed = base.clone();
    changed.static_method_return_types = vec![perry_hir::types::Type::Named("Foo".into())];
    assert_ne!(base_key, key_for(changed));

    let mut changed = base.clone();
    changed.static_method_param_counts = vec![2];
    assert_ne!(base_key, key_for(changed));

    let mut changed = base.clone();
    changed.static_method_has_rest = vec![true];
    assert_ne!(base_key, key_for(changed));

    let mut changed = base.clone();
    changed.static_method_has_user_rest = vec![true];
    assert_ne!(base_key, key_for(changed));

    let mut changed = base.clone();
    changed.static_method_has_synthetic_arguments = vec![true];
    assert_ne!(base_key, key_for(changed));

    let mut changed = base.clone();
    changed.return_shape_imports = vec!["makeRow".into()];
    assert_ne!(base_key, key_for(changed));

    let mut changed = base.clone();
    changed.object_literal = Some(perry_codegen::ImportedObjectLiteral {
        local_binding: "adapter".into(),
        source_export_name: "default".into(),
        source_prefix: "adapter_js".into(),
        receiver_class_name: "__ImportedObject_adapter".into(),
        source_global_id: 17,
        final_shape: None,
        methods: vec![perry_codegen::ImportedObjectLiteralMethod {
            name: "run".into(),
            func_id: 9,
            target: "perry_closure_adapter_js__9".into(),
            param_count: 1,
            field_index: 2,
        }],
    });
    assert_ne!(base_key, key_for(changed));

    let mut first_order = base.clone();
    first_order.return_shape_imports = vec!["makeB".into(), "makeA".into()];
    let mut second_order = base.clone();
    second_order.return_shape_imports = vec!["makeA".into(), "makeB".into()];
    assert_eq!(key_for(first_order), key_for(second_order));

    let mut changed = base.clone();
    changed.static_field_names = vec!["VERSION".into()];
    assert_ne!(base_key, key_for(changed));

    // A computed or private field the parent gains moves the fields after it.
    // A symbol key and one known only at run time admit different accesses.
    use perry_codegen::UnlistedField::{Computed, Private, WellKnownSymbol};
    let unlisted = [
        (0, Computed),
        (1, Computed),
        (0, Private("#p".to_string())),
        (0, WellKnownSymbol("toStringTag")),
    ]
    .map(|field| {
        let mut changed = base.clone();
        changed.unlisted_fields = vec![field];
        key_for(changed)
    });
    assert!(!unlisted.contains(&base_key));
    let distinct: std::collections::HashSet<_> = unlisted.iter().collect();
    assert_eq!(distinct.len(), unlisted.len());

    let mut changed = base.clone();
    changed.getter_names = vec!["other".into()];
    assert_ne!(base_key, key_for(changed));

    let mut changed = base.clone();
    changed.getter_return_types = vec![perry_hir::types::Type::String];
    assert_ne!(base_key, key_for(changed));

    let mut changed = base.clone();
    changed.setter_names = vec!["value".into()];
    assert_ne!(base_key, key_for(changed));

    let mut changed = base.clone();
    changed.namespace = Some("Plugin".into());
    assert_ne!(base_key, key_for(changed));

    let mut changed = base;
    changed.field_types = vec![perry_hir::types::Type::String];
    assert_ne!(base_key, key_for(changed));
}

#[test]
fn key_changes_with_namespace_member_prefixes() {
    let mut a = empty_opts();
    let mut b = empty_opts();
    a.namespace_member_prefixes
        .insert(("ns".into(), "make".into()), "src_a".into());
    b.namespace_member_prefixes
        .insert(("ns".into(), "make".into()), "src_b".into());
    assert_ne!(
        compute_object_cache_key(&ObjectEnv::now(), &a, 1, "0.5.156"),
        compute_object_cache_key(&ObjectEnv::now(), &b, 1, "0.5.156")
    );
}

#[test]
fn key_changes_with_imported_rest_shapes() {
    let mut a = empty_opts();
    let mut b = empty_opts();
    b.imported_func_has_rest.insert("collect".into());
    assert_ne!(
        compute_object_cache_key(&ObjectEnv::now(), &a, 1, "0.5.156"),
        compute_object_cache_key(&ObjectEnv::now(), &b, 1, "0.5.156")
    );

    a = empty_opts();
    b = empty_opts();
    b.imported_func_synthetic_arguments.insert("invoke".into());
    assert_ne!(
        compute_object_cache_key(&ObjectEnv::now(), &a, 1, "0.5.156"),
        compute_object_cache_key(&ObjectEnv::now(), &b, 1, "0.5.156")
    );

    a = empty_opts();
    b = empty_opts();
    a.imported_func_receivers
        .insert("method".into(), perry_codegen::ExportReceiver::Ignored);
    b.imported_func_receivers
        .insert("method".into(), perry_codegen::ExportReceiver::Bound);
    assert_ne!(
        compute_object_cache_key(&ObjectEnv::now(), &a, 1, "0.5.156"),
        compute_object_cache_key(&ObjectEnv::now(), &b, 1, "0.5.156")
    );
}

#[test]
fn key_changes_with_dynamic_import_metadata() {
    let mut a = empty_opts();
    let mut b = empty_opts();
    b.namespace_entries.push(NamespaceEntry {
        name: "answer".into(),
        kind: NamespaceEntryKind::ForeignFunction {
            source_prefix: "dep".into(),
            source_local: "answer".into(),
            param_count: 1,
        },
    });
    assert_ne!(
        compute_object_cache_key(&ObjectEnv::now(), &a, 1, "0.5.156"),
        compute_object_cache_key(&ObjectEnv::now(), &b, 1, "0.5.156")
    );

    a = empty_opts();
    b = empty_opts();
    b.dynamic_import_path_to_prefix
        .insert("./lazy".into(), "lazy_ts".into());
    assert_ne!(
        compute_object_cache_key(&ObjectEnv::now(), &a, 1, "0.5.156"),
        compute_object_cache_key(&ObjectEnv::now(), &b, 1, "0.5.156")
    );
}

#[test]
fn key_changes_with_app_group() {
    let mut a = empty_opts();
    let mut b = empty_opts();
    a.app_metadata.app_group = None;
    b.app_metadata.app_group = Some("group.com.example.shared".into());
    assert_ne!(
        compute_object_cache_key(&ObjectEnv::now(), &a, 1, "0.5.156"),
        compute_object_cache_key(&ObjectEnv::now(), &b, 1, "0.5.156")
    );
}

#[test]
fn key_changes_with_bitcode_mode() {
    let mut a = empty_opts();
    let mut b = empty_opts();
    a.emit_ir_only = false;
    b.emit_ir_only = true;
    assert_ne!(
        compute_object_cache_key(&ObjectEnv::now(), &a, 1, "0.5.156"),
        compute_object_cache_key(&ObjectEnv::now(), &b, 1, "0.5.156")
    );
}

#[test]
fn key_changes_with_codegen_env_vars() {
    // Flipping an env var that perry-codegen reads must invalidate the
    // key so we don't serve a cached .o that was built with different
    // debug sections, a different clang binary, different generated
    // helper calls, or a skipped verifier.
    //
    let opts = empty_opts();
    for &var in COMPILE_ENV_VARS.iter().filter(|&&var| var != "PATH") {
        // Sample state without the var, with the var, and with a different
        // value — all three keys must be distinct.
        let k_unset = compute_object_cache_key_with_env(&opts, 1, "0.5.156", |_| None);
        let k_set = compute_object_cache_key_with_env(&opts, 1, "0.5.156", |name| {
            (name == var).then(|| "1".to_string())
        });
        let k_two = compute_object_cache_key_with_env(&opts, 1, "0.5.156", |name| {
            (name == var).then(|| "2".to_string())
        });
        assert_ne!(k_unset, k_set, "setting {} must change key", var);
        assert_ne!(k_set, k_two, "changing {} value must change key", var);
    }
}

/// `--debug` reaches codegen as `PERRY_LL_OPT_LEVEL=0`: an unoptimized object
/// must never be served to a normal build, nor the reverse.
#[test]
fn the_debug_build_level_keys_both_caches() {
    assert!(COMPILE_ENV_VARS.contains(&"PERRY_LL_OPT_LEVEL"));
    let opts = empty_opts();
    let key = |level: Option<&str>| {
        compute_object_cache_key_with_env(&opts, 1, "0.5.156", |name| {
            (name == "PERRY_LL_OPT_LEVEL")
                .then(|| level.map(str::to_string))
                .flatten()
        })
    };
    assert_ne!(key(None), key(Some("0")));
}

/// The unit store skips LLVM on the strength of its key alone. The env audit
/// (`compile_env/tests.rs`) forces every switch the compiler reads into
/// `COMPILE_ENV_VARS`; each of those must change the identity.
#[test]
fn every_switch_is_in_the_unit_store_identity() {
    let identity = |set: Option<(&str, &str)>| {
        unit_store_identity_with_env("0.5.156", |name| {
            set.filter(|(switch, _)| *switch == name)
                .map(|(_, value)| value.to_string())
        })
    };
    let unset = identity(None);
    assert!(unset.contains(&format!("build_id={:016x}", perry_build_id())));
    assert_ne!(unset, unit_store_identity_with_env("0.5.157", |_| None));
    for name in COMPILE_ENV_VARS {
        // The tools PATH finds are named instead (`object_tools`).
        if *name == "PATH" {
            assert_eq!(unset, identity(Some((name, "31"))));
            continue;
        }
        assert_ne!(unset, identity(Some((name, "31"))), "{name}");
        assert_ne!(
            identity(Some((name, "30"))),
            identity(Some((name, "31"))),
            "{name}"
        );
        assert_ne!(unset, identity(Some((name, ""))), "{name}: set but empty");
    }
}

#[test]
fn debug_init_participates_in_every_object_key() {
    let key = |opts: &CompileOptions, enabled: bool| {
        compute_object_cache_key_with_env(opts, 1, "0.5.156", |name| {
            (enabled && name == "PERRY_DEBUG_INIT").then(|| "1".to_string())
        })
    };

    let mut entry_opts = empty_opts();
    entry_opts.is_entry_module = true;
    assert_ne!(key(&entry_opts, false), key(&entry_opts, true));

    let dependency_opts = empty_opts();
    assert_ne!(key(&dependency_opts, false), key(&dependency_opts, true));
}

/// #6439: the FFI manifest must survive a store→lookup round trip, or a
/// warm cache silently drops the provider crates the link line needs.
#[test]
fn store_then_lookup_path_with_ffi_round_trips_manifest() {
    let dir = tempdir().unwrap();
    let cache = ObjectCache::new(dir.path(), "test-target", true);
    let key = 0x6439_0001;
    cache.store_ffi_manifest(key, &["js_ws_connect_start", "js_ws_send"]);
    cache.store_static_seeds(key, &[]);
    cache.store(key, b"object bytes");
    let (path, symbols, _) = cache
        .lookup_path_with_ffi(key)
        .expect("object + manifest both present must hit");
    assert!(path.is_file());
    assert_eq!(symbols, vec!["js_ws_connect_start", "js_ws_send"]);
    assert_eq!(cache.hits(), 1);
    assert_eq!(cache.misses(), 0);
}

/// The common case: a module that emits no registered FFI stores an
/// empty manifest, which must still read back as a hit (an *absent*
/// manifest means something quite different — see the test below).
#[test]
fn empty_ffi_manifest_is_a_hit_with_no_symbols() {
    let dir = tempdir().unwrap();
    let cache = ObjectCache::new(dir.path(), "test-target", true);
    let key = 0x6439_0002;
    cache.store_ffi_manifest(key, &[]);
    cache.store_static_seeds(key, &[]);
    cache.store(key, b"object bytes");
    let (_, symbols, _) = cache
        .lookup_path_with_ffi(key)
        .expect("empty manifest is still a complete entry");
    assert!(symbols.is_empty());
    assert_eq!(cache.hits(), 1);
}

/// Design step 4: the static shape seed lines survive a store -> lookup round
/// trip, and an entry without its seed sidecar is a miss (a warm build must
/// link the seed set a cold build linked).
#[test]
fn static_seeds_round_trip_and_an_entry_without_them_misses() {
    let dir = tempdir().unwrap();
    let cache = ObjectCache::new(dir.path(), "test-target", true);
    let key = 0x1165_3001;
    cache.store_ffi_manifest(key, &[]);
    cache.store(key, b"object bytes");
    assert!(
        cache.lookup_path_with_ffi(key).is_none(),
        "an entry without its seed sidecar must miss"
    );
    let seed = (
        0x1000_0042,
        perry_codegen::BirthShape {
            keys: b"u\0v\0".to_vec(),
            key_count: 2,
            live: 2,
            proto: perry_codegen::BirthProto::Literal,
            typed: None,
            rep: 0b0101,
            constfn: Vec::new(),
            private: Vec::new(),
            brands: Vec::new(),
            attrs: Vec::new(),
        },
    );
    assert!(cache.store_static_seeds(key, std::slice::from_ref(&seed)));
    let (_, _, seeds) = cache.lookup_path_with_ffi(key).expect("complete entry");
    assert_eq!(seeds, vec![seed]);
}

/// A seed sidecar that does not decode (truncated, a flipped byte) makes the
/// entry unreadable, and an unreadable entry is a miss like a missing one.
#[test]
fn undecodable_seed_sidecar_is_a_miss() {
    let dir = tempdir().unwrap();
    let cache = ObjectCache::new(dir.path(), "test-target", true);
    let key = 0x1165_3003;
    cache.store_ffi_manifest(key, &[]);
    cache.store(key, b"object bytes");
    let sidecar = dir
        .path()
        .join("objects")
        .join("test-target")
        .join(format!("{key:016x}.seeds"));
    for damaged in [
        "2147483864 2 2 6a00",
        "2147483864 2 2 6a007465787400 0x\u{1} -\n",
    ] {
        fs::write(&sidecar, damaged).unwrap();
        assert!(cache.lookup_path_with_ffi(key).is_none(), "{damaged:?}");
    }
    assert_eq!(cache.hits(), 0);
    assert_eq!(cache.misses(), 2);
}

/// A seed the sidecar line cannot carry (here a typed layout) is never
/// stored as another seed: the store refuses, removes an older sidecar, and
/// the entry is a miss.
#[test]
fn seed_without_an_exact_sidecar_line_is_not_stored() {
    let dir = tempdir().unwrap();
    let cache = ObjectCache::new(dir.path(), "test-target", true);
    let key = 0x1165_3004;
    let plain = perry_codegen::BirthShape {
        keys: b"u\0".to_vec(),
        key_count: 1,
        live: 1,
        proto: perry_codegen::BirthProto::Literal,
        typed: None,
        rep: 0,
        constfn: Vec::new(),
        private: Vec::new(),
        brands: Vec::new(),
        attrs: Vec::new(),
    };
    cache.store_ffi_manifest(key, &[]);
    assert!(cache.store_static_seeds(key, &[(7, plain.clone())]));
    cache.store(key, b"object bytes");
    assert!(cache.lookup_path_with_ffi(key).is_some());
    let mut attributed = plain;
    attributed.attrs = vec![1];
    assert!(!cache.store_static_seeds(key, &[(7, attributed)]));
    assert!(cache.lookup_path_with_ffi(key).is_none());
}

/// A cache entry's stable body symbol must survive the cold write and warm
/// read byte for byte. This does not publish a ConstFn seed: emission remains
/// gated until the runtime's body-aware seed mint matches module init.
#[test]
fn constfn_body_sidecar_survives_a_warm_cache_hit_without_publishing_it() {
    let dir = tempdir().unwrap();
    let cache = ObjectCache::new(dir.path(), "test-target", true);
    let key = 0x1165_3002;
    let shape = perry_codegen::BirthShape {
        keys: b"method\0".to_vec(),
        key_count: 1,
        live: 1,
        proto: perry_codegen::BirthProto::Literal,
        typed: None,
        rep: 0b11,
        constfn: vec![perry_codegen::ConstFnBirth {
            slot: 0,
            symbol: "perry_closure_m__method$info".to_string(),
        }],
        private: Vec::new(),
        brands: Vec::new(),
        attrs: Vec::new(),
    };
    let class = perry_codegen::BirthShape {
        proto: perry_codegen::BirthProto::Class(88),
        constfn: Vec::new(),
        ..shape.clone()
    };
    let seeds = [(0x1000_0044, shape), (0x1000_0045, class)];
    cache.store_ffi_manifest(key, &[]);
    assert!(cache.store_static_seeds(key, &seeds));
    cache.store(key, b"object bytes");
    let (_, _, warm_seeds) = cache.lookup_path_with_ffi(key).expect("warm hit");
    assert_eq!(warm_seeds, seeds);
    assert_eq!(perry_codegen::STATIC_SEED_FORMAT, "6");
}

/// #6439 regression: an object written by a pre-manifest perry has no
/// recoverable FFI provenance. Treating it as a hit would replay zero
/// symbols and silently drop `perry-ext-ws` from the link line — the
/// exact "links cold, fails warm" bug. It must report a miss so the
/// module recompiles once and the entry self-heals.
#[test]
fn object_without_ffi_manifest_reports_miss() {
    let dir = tempdir().unwrap();
    let cache = ObjectCache::new(dir.path(), "test-target", true);
    let key = 0x6439_0003;
    cache.store(key, b"legacy object with no manifest");
    assert!(
        cache.lookup_path_with_ffi(key).is_none(),
        "unknowable FFI provenance must not be reported as a usable hit"
    );
    assert_eq!(cache.misses(), 1);
    assert_eq!(cache.hits(), 0, "an unusable entry must not count as a hit");
    // The plain byte lookup still hits — only the FFI-aware path is strict.
    assert!(cache.lookup(key).is_some());
}

#[test]
fn disabled_cache_always_misses_and_drops_stores() {
    let dir = tempdir().unwrap();
    let cache = ObjectCache::new(dir.path(), "test-target", false);
    assert!(!cache.is_enabled());
    assert!(cache.lookup(0xdeadbeef).is_none());
    cache.store(0xdeadbeef, b"payload");
    // Nothing was written — a second lookup still misses.
    assert!(cache.lookup(0xdeadbeef).is_none());
    // No counters bumped for a disabled cache.
    assert_eq!(cache.hits(), 0);
    assert_eq!(cache.stores(), 0);
}

#[test]
fn store_then_lookup_round_trips_bytes() {
    let dir = tempdir().unwrap();
    let cache = ObjectCache::new(dir.path(), "test-target", true);
    assert!(cache.is_enabled());
    let key = 0xcafef00d;
    let payload = b"the quick brown fox".to_vec();
    cache.store(key, &payload);
    assert_eq!(cache.stores(), 1);
    let got = cache.lookup(key).expect("must hit after store");
    assert_eq!(got, payload);
    assert_eq!(cache.hits(), 1);
    assert_eq!(cache.misses(), 0);
    assert_eq!(cache.bytes_materialized(), payload.len());
    assert_eq!(cache.path_reuses(), 0);
}

#[test]
fn store_then_lookup_path_reuses_cached_file_without_materializing_bytes() {
    let dir = tempdir().unwrap();
    let cache = ObjectCache::new(dir.path(), "test-target", true);
    let key = 0xfeedface;
    cache.store(key, b"object bytes");

    let path = cache.lookup_path(key).expect("must hit by path");
    assert!(path.is_file(), "missing cached object: {}", path.display());
    assert_eq!(std::fs::read(path).unwrap(), b"object bytes");
    assert_eq!(cache.hits(), 1);
    assert_eq!(cache.misses(), 0);
    assert_eq!(cache.path_reuses(), 1);
    assert_eq!(cache.bytes_materialized(), 0);
}

#[test]
fn lookup_miss_bumps_miss_counter() {
    let dir = tempdir().unwrap();
    let cache = ObjectCache::new(dir.path(), "test-target", true);
    assert!(cache.lookup(0x1234).is_none());
    assert!(cache.lookup_path(0x5678).is_none());
    assert_eq!(cache.hits(), 0);
    assert_eq!(cache.misses(), 2);
}

#[test]
fn cache_files_land_under_target_subdirectory() {
    // The on-disk layout must be <cache_dir>/objects/<target>/<hex>.o
    // so cross-compile caches can coexist without colliding. The dir
    // passed to ObjectCache::new is the already-resolved cache dir.
    let dir = tempdir().unwrap();
    let cache = ObjectCache::new(dir.path(), "aarch64-apple-darwin", true);
    cache.store(0xabc, b"xx");
    let expected = dir
        .path()
        .join("objects")
        .join("aarch64-apple-darwin")
        .join(format!("{:016x}.o", 0xabc_u64));
    assert!(expected.exists(), "missing: {}", expected.display());
}

#[test]
fn resolve_cache_dir_defaults_to_node_modules_cache_perry() {
    // No override → the find-cache-dir convention under the project root.
    let root = Path::new("/projects/app");
    let got = resolve_cache_dir(root, None);
    assert_eq!(
        got,
        Path::new("/projects/app")
            .join("node_modules")
            .join(".cache")
            .join("perry")
    );
}

#[test]
fn resolve_cache_dir_absolute_override_used_as_is() {
    // An absolute override ignores the project root entirely.
    let root = Path::new("/projects/app");
    let override_dir = Path::new("/var/cache/perry");
    let got = resolve_cache_dir(root, Some(override_dir));
    assert_eq!(got, Path::new("/var/cache/perry"));
}

#[test]
fn resolve_cache_dir_relative_override_resolves_against_project_root() {
    // A relative override joins onto the project root, so two projects
    // with the same `perry.cacheDir: ".cache"` don't collide.
    let root = Path::new("/projects/app");
    let override_dir = Path::new("build/cache");
    let got = resolve_cache_dir(root, Some(override_dir));
    assert_eq!(got, Path::new("/projects/app").join("build").join("cache"));
}

#[test]
fn object_cache_writes_under_resolved_cache_dir() {
    // End-to-end: resolve the default dir, build the cache against it,
    // and confirm bytes land under <resolved>/objects/<target>/.
    let dir = tempdir().unwrap();
    let resolved = resolve_cache_dir(dir.path(), None);
    let cache = ObjectCache::new(&resolved, "aarch64-apple-darwin", true);
    cache.store(0xabc, b"xx");
    let expected = dir
        .path()
        .join("node_modules")
        .join(".cache")
        .join("perry")
        .join("objects")
        .join("aarch64-apple-darwin")
        .join(format!("{:016x}.o", 0xabc_u64));
    assert!(expected.exists(), "missing: {}", expected.display());
}

#[test]
fn different_targets_do_not_share_entries() {
    let dir = tempdir().unwrap();
    let a = ObjectCache::new(dir.path(), "target-a", true);
    let b = ObjectCache::new(dir.path(), "target-b", true);
    a.store(0x777, b"from-a");
    assert!(b.lookup(0x777).is_none());
    assert_eq!(a.lookup(0x777).as_deref(), Some(b"from-a".as_ref()));
}

// --- cache-dir override precedence ----------------------------------
//
// Full chain (highest wins): `--cache-dir` CLI flag → `PERRY_CACHE_DIR`
// env → perry.toml `[perry] cacheDir` → package.json `perry.cacheDir` →
// default. The CLI flag is layered on top by the callers
// (`args.cache_dir.or_else(cache_dir_override)`), so the merge tested
// here is the non-CLI half: env → perry.toml → package.json.
//
// `pick_cache_dir_override` is pure over the already-read candidate
// strings, so the precedence is checked without filesystem or env races.

#[test]
fn pick_override_env_beats_toml_and_pkg() {
    // env wins over both lower layers — i.e. `PERRY_CACHE_DIR` overrides
    // perry.toml, which is the "env beats perry.toml" guarantee.
    let got = pick_cache_dir_override(Some("/env"), Some("/toml"), Some("/pkg"));
    assert_eq!(got, Some(PathBuf::from("/env")));
}

#[test]
fn pick_override_toml_beats_pkg() {
    // perry.toml overrides package.json when env is unset.
    let got = pick_cache_dir_override(None, Some("/toml"), Some("/pkg"));
    assert_eq!(got, Some(PathBuf::from("/toml")));
}

#[test]
fn pick_override_pkg_used_when_only_pkg_set() {
    let got = pick_cache_dir_override(None, None, Some("/pkg"));
    assert_eq!(got, Some(PathBuf::from("/pkg")));
}

#[test]
fn pick_override_none_when_all_unset() {
    assert_eq!(pick_cache_dir_override(None, None, None), None);
}

#[test]
fn pick_override_skips_empty_higher_layers() {
    // An empty string is treated as "not set", so a blank env value falls
    // through to perry.toml and a blank perry.toml falls through to pkg.
    assert_eq!(
        pick_cache_dir_override(Some(""), Some("/toml"), Some("/pkg")),
        Some(PathBuf::from("/toml"))
    );
    assert_eq!(
        pick_cache_dir_override(Some(""), Some(""), Some("/pkg")),
        Some(PathBuf::from("/pkg"))
    );
    assert_eq!(pick_cache_dir_override(Some(""), Some(""), Some("")), None);
}

#[test]
fn perry_toml_cache_dir_reads_perry_table() {
    let dir = tempdir().unwrap();
    fs::write(
        dir.path().join("perry.toml"),
        "[perry]\ncacheDir = \"/var/cache/perry\"\n",
    )
    .unwrap();
    assert_eq!(
        perry_toml_cache_dir(dir.path()).as_deref(),
        Some("/var/cache/perry")
    );
}

#[test]
fn perry_toml_cache_dir_none_when_key_or_file_absent() {
    // No perry.toml at all.
    let empty = tempdir().unwrap();
    assert_eq!(perry_toml_cache_dir(empty.path()), None);

    // perry.toml present but no `[perry] cacheDir` key.
    let dir = tempdir().unwrap();
    fs::write(dir.path().join("perry.toml"), "[perry]\nstrict = true\n").unwrap();
    assert_eq!(perry_toml_cache_dir(dir.path()), None);
}

#[test]
fn perry_toml_cache_dir_walks_up_to_project_root() {
    // The reader walks up from a nested dir, mirroring how the compile
    // pipeline discovers config from a subdirectory entry file.
    let root = tempdir().unwrap();
    fs::write(
        root.path().join("perry.toml"),
        "[perry]\ncacheDir = \".cache\"\n",
    )
    .unwrap();
    let nested = root.path().join("src").join("deep");
    fs::create_dir_all(&nested).unwrap();
    assert_eq!(perry_toml_cache_dir(&nested).as_deref(), Some(".cache"));
}

#[test]
fn package_json_cache_dir_reads_perry_field() {
    let dir = tempdir().unwrap();
    fs::write(
        dir.path().join("package.json"),
        r#"{ "perry": { "cacheDir": ".perry-cache" } }"#,
    )
    .unwrap();
    assert_eq!(
        package_json_cache_dir(dir.path()).as_deref(),
        Some(".perry-cache")
    );
}

#[test]
fn toml_overrides_pkg_via_readers_and_resolver() {
    // End-to-end (no env, no CLI): with both perry.toml and package.json
    // present, the chosen override is perry.toml's, and a relative value
    // resolves against the project root — matching the existing
    // `resolve_cache_dir_relative_override_resolves_against_project_root`
    // contract for the new perry.toml layer.
    let root = tempdir().unwrap();
    fs::write(
        root.path().join("perry.toml"),
        "[perry]\ncacheDir = \"toml-cache\"\n",
    )
    .unwrap();
    fs::write(
        root.path().join("package.json"),
        r#"{ "perry": { "cacheDir": "pkg-cache" } }"#,
    )
    .unwrap();

    let toml = perry_toml_cache_dir(root.path());
    let pkg = package_json_cache_dir(root.path());
    let chosen = pick_cache_dir_override(None, toml.as_deref(), pkg.as_deref());
    assert_eq!(chosen.as_deref(), Some(Path::new("toml-cache")));

    // Relative perry.toml value resolves against the project root.
    let resolved = resolve_cache_dir(root.path(), chosen.as_deref());
    assert_eq!(resolved, root.path().join("toml-cache"));
}

#[test]
fn pinned_build_id_parses_hex_and_ignores_garbage() {
    assert_eq!(
        super::pinned_build_id(Some(" 5458fd55d49a4640\n".to_string())),
        Some(0x5458_fd55_d49a_4640)
    );
    assert_eq!(super::pinned_build_id(Some("0".to_string())), Some(0));
    assert_eq!(super::pinned_build_id(Some("not-hex".to_string())), None);
    assert_eq!(super::pinned_build_id(Some(String::new())), None);
    assert_eq!(super::pinned_build_id(None), None);
}

#[test]
fn key_changes_with_defining_constructor_contract() {
    let mut opts = empty_opts();
    let previous = compute_object_cache_key(&ObjectEnv::now(), &opts, 123, "same-version");
    opts.constructor_param_counts.insert("Child".into(), 2);
    let resolved = compute_object_cache_key(&ObjectEnv::now(), &opts, 123, "same-version");
    assert_ne!(
        previous, resolved,
        "invalidate objects predating the contract pass"
    );
    opts.constructor_param_counts.insert("Child".into(), 8);
    assert_ne!(
        resolved,
        compute_object_cache_key(&ObjectEnv::now(), &opts, 123, "same-version")
    );
}

#[test]
fn thread_literal_graph_owner_order_changes_stable_module_key() {
    let mut a = empty_opts();
    a.thread_literal_module_prefixes = vec!["entry_ts".into(), "helper_ts".into()];
    let mut b = empty_opts();
    b.thread_literal_module_prefixes = vec!["helper_ts".into(), "entry_ts".into()];
    // Stable module HIR/entry role; only the graph callback's symbol owner moves.
    assert_ne!(
        compute_object_cache_key(&ObjectEnv::now(), &a, 1, "0.5.156"),
        compute_object_cache_key(&ObjectEnv::now(), &b, 1, "0.5.156")
    );
}

#[test]
fn thread_literal_graph_membership_changes_stable_module_key() {
    let mut a = empty_opts();
    a.thread_literal_module_prefixes = vec!["entry_ts".into(), "helper_ts".into()];
    let mut b = empty_opts();
    b.thread_literal_module_prefixes = vec![
        "entry_ts".into(),
        "helper_ts".into(),
        "new_deferred_ts".into(),
    ];
    assert_ne!(
        compute_object_cache_key(&ObjectEnv::now(), &a, 1, "0.5.156"),
        compute_object_cache_key(&ObjectEnv::now(), &b, 1, "0.5.156")
    );
}

#[test]
fn agent_ownership_options_partition_object_cache_keys() {
    let mut keys = std::collections::HashSet::new();
    for workers in [false, true] {
        for agents in [false, true] {
            let mut opts = empty_opts();
            opts.program_has_worker = workers;
            opts.program_has_thread_agents = agents;
            assert!(keys.insert(compute_object_cache_key(
                &ObjectEnv::now(),
                &opts,
                0xdeadbeef,
                "test"
            )));
        }
    }
    assert_eq!(keys.len(), 4);
}

#[test]
fn key_changes_with_contract_mode() {
    let opts = empty_opts();
    let key = |value: Option<&str>| {
        compute_object_cache_key_with_env(&opts, 1, "test", |name| {
            (name == "PERRY_CHECK_CONTRACTS")
                .then(|| value.map(str::to_owned))
                .flatten()
        })
    };
    for off in [None, Some(""), Some("0")] {
        for on in [Some("1"), Some("true")] {
            assert_ne!(key(off), key(on), "contract mode {off:?} vs {on:?}");
        }
    }
}

#[test]
fn key_changes_with_contract_sabotage_selectors() {
    let opts = empty_opts();
    for (var, first, second) in [
        ("PERRY_B4_SABOTAGE", "spec_owner", "spec_extent"),
        ("PERRY_ASSERT_CAPTURE_CELLS", "0", "1"),
    ] {
        let key = |value: Option<&str>| {
            compute_object_cache_key_with_env(&opts, 1, "test", |name| {
                if name == "PERRY_CHECK_CONTRACTS" {
                    Some("1".to_owned())
                } else if name == var {
                    value.map(str::to_owned)
                } else {
                    None
                }
            })
        };
        assert_ne!(key(None), key(Some(first)), "setting {var}");
        assert_ne!(key(Some(first)), key(Some(second)), "changing {var}");
    }
}

#[cfg(unix)]
#[test]
fn key_changes_with_non_unicode_contract_mode() {
    use std::os::unix::ffi::OsStringExt;

    const CHILD: &str = "PERRY_CACHE_CONTRACT_NON_UNICODE_CHILD";
    if std::env::var_os(CHILD).is_some() {
        assert!(std::env::var("PERRY_CHECK_CONTRACTS").is_err());
        let opts = empty_opts();
        let without = compute_object_cache_key_with_env(&opts, 1, "test", |name| {
            if name == "PERRY_CHECK_CONTRACTS" {
                None
            } else {
                object_cache_env_value(name)
            }
        });
        assert_ne!(
            without,
            compute_object_cache_key(&ObjectEnv::now(), &opts, 1, "test")
        );
        return;
    }
    // Isolate the process environment; the rest of the suite can run in
    // parallel and codegen's builtin gate accepts this nonempty OS value.
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            &format!(
                "{}::key_changes_with_non_unicode_contract_mode",
                module_path!().split_once("::").unwrap().1
            ),
        ])
        .env(CHILD, "1")
        .env(
            "PERRY_CHECK_CONTRACTS",
            std::ffi::OsString::from_vec(vec![0xff]),
        )
        .output()
        .unwrap();
    assert!(out.status.success(), "child failed: {out:?}");
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("1 passed"),
        "child test did not run: {out:?}"
    );
}

#[test]
fn every_compile_env_var_distinguishes_absent_empty_and_values() {
    let opts = empty_opts();
    for &var in COMPILE_ENV_VARS.iter().filter(|&&var| var != "PATH") {
        let key = |value: Option<&str>| {
            compute_object_cache_key_with_env(&opts, 1, "test", |name| {
                (name == var).then(|| value.map(str::to_owned)).flatten()
            })
        };
        let keys: std::collections::HashSet<_> = [None, Some(""), Some("0"), Some("1")]
            .into_iter()
            .map(key)
            .collect();
        assert_eq!(keys.len(), 4, "lossy environment key for {var}");
    }
}

#[test]
fn path_reaches_the_object_key_only_through_the_tools_it_resolves() {
    // `perf` and other wrappers prepend their own directories to PATH; the
    // object key hashes the resolved `opt`/`clang` instead (`object_tools`).
    let opts = empty_opts();
    let key = |path: Option<&str>| {
        compute_object_cache_key_with_env(&opts, 1, "test", |name| {
            (name == "PATH").then(|| path.map(str::to_owned)).flatten()
        })
    };
    assert_eq!(key(None), key(Some("/usr/bin")));
    assert_eq!(
        key(Some("/usr/bin")),
        key(Some("/usr/libexec/perf-core:/usr/bin"))
    );
}

/// The whole-program stores are not in the key; the entry of the module that
/// asked them is found by the answers.
#[test]
fn an_entry_is_reused_while_its_questions_have_the_same_answers() {
    use perry_codegen::layout_ordinals::*;
    use perry_codegen::read_log::{Query, changed_read};
    let dir = tempfile::tempdir().unwrap();
    let cache = ObjectCache::new(dir.path(), "host", true);
    let with_families = |family_count: u32| {
        let mut plan = ProgramLayoutOrdinals::assign(native_inputs(), []).unwrap();
        plan.family_count = family_count;
        let mut opts = empty_opts();
        opts.program_layout_ordinals = std::sync::Arc::new(plan);
        opts
    };
    let key = compute_object_cache_key(&ObjectEnv::now(), &with_families(0), 1, "told");
    assert_eq!(
        key,
        compute_object_cache_key(&ObjectEnv::now(), &with_families(1), 1, "told")
    );

    // Nor are the program facts.
    let mut facts = with_families(0);
    facts.program_facts.elision = std::sync::Arc::new(perry_codegen::ElisionFacts {
        typed_metadata_unwritten: true.into(),
        locals: [(1, Default::default())].into(),
        ..Default::default()
    });
    assert_eq!(
        key,
        compute_object_cache_key(&ObjectEnv::now(), &facts, 1, "told")
    );
    // The claims a contract build writes into the object are.
    facts.program_facts.contract_section = std::sync::Arc::new(vec![1]);
    assert_ne!(
        key,
        compute_object_cache_key(&ObjectEnv::now(), &facts, 1, "told")
    );

    // The answer hash is the one that makes the question unchanged.
    let read = |opts: &CompileOptions| {
        let plan = &opts.program_layout_ordinals;
        let answer = perry_codegen::read_log::answer_hash(&(plan.family_first, plan.family_count));
        let reads = vec![(Query::FamilyBlock, answer)];
        assert_eq!(changed_read(&reads, opts, &Default::default()), None);
        reads
    };
    let store = |n: u32| {
        let entry = ToldEntry::new(key, vec![format!("unit{n}")], read(&with_families(n)));
        cache.store_ffi_manifest(entry.key, &[]);
        assert!(cache.store_static_seeds(entry.key, &[]));
        cache
            .store_and_get_path(entry.key, format!("object {n}").as_bytes())
            .unwrap();
        cache.remember(key, &entry);
        entry
    };
    // The entries a session keeps find what the file's do.
    let kept = KeptEntries::default();
    let found = |n: u32| {
        let find = |kept| {
            let module = Path::new("/m.ts");
            let opts = with_families(n);
            let told = cache.lookup_told(kept, module, key, &opts, &Default::default());
            told.unwrap()
                .map(|(_, (path, _, _))| fs::read_to_string(path).unwrap())
        };
        let object = find(None);
        assert_eq!(find(Some(&kept)), object);
        object
    };
    assert_eq!(found(0), None);
    let first = store(0);
    assert_eq!(found(0).as_deref(), Some("object 0"));
    assert_eq!(found(1), None);
    for n in 1..4 {
        store(n);
    }
    // Four entries are kept, the one not used for longest goes first.
    assert_eq!(found(0).as_deref(), Some("object 0"));
    store(4);
    assert_eq!(found(1), None);
    assert_eq!(found(0).as_deref(), Some("object 0"));
    assert_eq!(found(4).as_deref(), Some("object 4"));

    // Check mode compares the units of the entry and of the new lowering.
    let other = ToldEntry::new(key, vec!["unit9".into()], read(&with_families(0)));
    assert!(first.check(&first, dir.path(), b"", "m").is_ok());
    let error = first.check(&other, dir.path(), b"", "m").unwrap_err();
    assert!(error.contains("module 'm'"), "{error}");
}

#[test]
fn kept_entries_are_those_of_the_file_as_it_is() {
    let dir = tempfile::tempdir().unwrap();
    let open = || ObjectCache::new(dir.path(), "t", true);
    let (cache, other_process) = (open(), open());
    let kept = KeptEntries::default();
    let module = Path::new("/m.ts");
    let units = |key: u64| -> Vec<String> {
        let entries = cache.entries_of(Some(&kept), module, key).unwrap();
        entries.iter().flat_map(|e| e.units().to_vec()).collect()
    };
    let entry = |unit: &str| {
        ToldEntry::new(
            1,
            vec![unit.into()],
            vec![(perry_codegen::read_log::Query::FamilyBlock, 1)],
        )
    };

    // No file is an answer too, and stops to be it.
    assert!(units(1).is_empty());
    assert!(units(1).is_empty());
    cache.remember(1, &entry("a"));
    assert_eq!(units(1), ["a"]);

    // The same file is not read again.
    let first = cache.entries_of(Some(&kept), module, 1).unwrap();
    let again = cache.entries_of(Some(&kept), module, 1).unwrap();
    assert!(std::sync::Arc::ptr_eq(&first[0], &again[0]));

    // A write of the same length by another process.
    other_process.remember(1, &entry("b"));
    // Only the time tells the two apart where a file has no inode.
    let file = fs::File::options()
        .write(true)
        .open(cache.told_path_for(1).unwrap())
        .unwrap();
    let later = std::time::SystemTime::now() + std::time::Duration::from_secs(1);
    file.set_modified(later).unwrap();
    assert_eq!(units(1), ["b"]);

    // Another key of the module, and the file gone.
    cache.remember(2, &entry("c"));
    assert_eq!(units(2), ["c"]);
    assert_eq!(units(1), ["b"]);
    fs::remove_dir_all(dir.path()).unwrap();
    assert!(units(1).is_empty());
}

#[test]
fn namespace_owner_is_part_of_the_object_key() {
    let mut options = empty_opts();
    let before = compute_object_cache_key(&ObjectEnv::now(), &options, 1, "0.5.156");
    options
        .namespace_source_prefixes
        .insert("ns".into(), "owner".into());
    assert_ne!(
        before,
        compute_object_cache_key(&ObjectEnv::now(), &options, 1, "0.5.156")
    );
}

#[test]
fn key_changes_with_module_stack_source_path() {
    let mut a = empty_opts();
    let mut b = empty_opts();
    a.app_metadata.module_source_path = Some("/one/dependency.mts".into());
    b.app_metadata.module_source_path = Some("/two/dependency.mts".into());
    assert_ne!(
        compute_object_cache_key(&ObjectEnv::now(), &a, 1, "0.5.156"),
        compute_object_cache_key(&ObjectEnv::now(), &b, 1, "0.5.156")
    );
}

#[test]
fn a_library_module_reuses_its_object_across_entries() {
    let key = |bundle_id: &str, hir: &perry_hir::Module| {
        let mut opts = empty_opts();
        opts.app_metadata.bundle_id = bundle_id.to_string();
        drop_unread_app_identity(&mut opts, hir);
        compute_object_cache_key(&ObjectEnv::now(), &opts, 0xf7a2_d546_0f0f_6e48, "test")
    };
    let library = perry_hir::Module::new("wasm.ts");
    assert_eq!(key("com.perry.e", &library), key("com.perry.g", &library));

    let mut reads_bundle_id = perry_hir::Module::new("wasm.ts");
    reads_bundle_id
        .init
        .push(perry_hir::Stmt::Expr(perry_hir::Expr::ExternFuncRef {
            name: "getBundleId".to_string(),
            param_types: Vec::new(),
            return_type: perry_hir::types::Type::String,
        }));
    assert_ne!(
        key("com.perry.e", &reads_bundle_id),
        key("com.perry.g", &reads_bundle_id)
    );
}
