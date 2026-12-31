//! Static class methods compiled as top-level LLVM functions.
//!
//! Child module of `method.rs`, split out to stay under the 2,000-line file
//! gate; `use super::*` keeps the parent's private helpers reachable.

use super::*;
use crate::collectors::hir_facts::RegionFactInputs;

/// The module tables a static method body reads.
pub(crate) struct StaticMethodTables<'a> {
    pub(crate) func_names: &'a HashMap<u32, String>,
    pub(crate) strings: &'a mut StringPool,
    pub(crate) classes: &'a HashMap<String, &'a perry_hir::Class>,
    pub(crate) methods: &'a HashMap<(String, String), String>,
    pub(crate) module_globals: &'a HashMap<u32, String>,
    pub(crate) module_global_types: &'a HashMap<u32, perry_hir::types::Type>,
    pub(crate) import_function_prefixes: &'a HashMap<String, String>,
    pub(crate) enums: &'a crate::EnumTable,
    pub(crate) static_field_globals: &'a HashMap<(String, String), String>,
    pub(crate) class_ids: &'a HashMap<String, u32>,
    pub(crate) func_signatures: &'a HashMap<u32, (usize, bool, bool)>,
    pub(crate) func_synthetic_arguments: &'a std::collections::HashSet<u32>,
    pub(crate) module_prefix: &'a str,
    pub(crate) module_boxed_vars: &'a std::collections::HashSet<u32>,
    pub(crate) closure_rest_params: &'a HashMap<u32, usize>,
    pub(crate) cross_module: &'a CrossModuleCtx<'a>,
}
use crate::codegen::param_registers::{boxed_params, param_register};

/// Compile a static class method as a top-level LLVM function with
/// no `this` parameter. Mostly identical to `compile_function` but
/// the LLVM symbol name is scoped by module, class id, class name, and
/// method name instead of `perry_fn_<modprefix>__<name>`.
pub(in crate::codegen) fn compile_static_method(
    llmod: &mut LlModule,
    class: &perry_hir::Class,
    f: &Function,
    StaticMethodTables {
        func_names,
        strings,
        classes,
        methods,
        module_globals,
        module_global_types,
        import_function_prefixes,
        enums,
        static_field_globals,
        class_ids,
        func_signatures,
        func_synthetic_arguments,
        module_prefix,
        module_boxed_vars,
        closure_rest_params,
        cross_module,
    }: StaticMethodTables<'_>,
    generator_owner: bool,
) -> Result<()> {
    let llvm_name = scoped_static_method_name(module_prefix, class.id, &class.name, &f.name);
    let class_value_slot = format!("@{llvm_name}__classval");

    let llvm_name = if generator_owner {
        crate::codegen::helpers::generator_method_owner_name(&llvm_name)
    } else {
        llvm_name
    };
    let mut params: Vec<(LlvmType, String)> = boxed_params(f.params.len()).collect();

    if generator_owner {
        params.insert(0, (I64, "%generator_owner".into()));
    }
    let birth_table_base = llmod.birth_table_counter;
    let buffer_alias_scopes = llmod.buffer_alias_scope_allocator();
    // The prologue's cache of this class's function object (see
    // `js_static_this_resolve_class`); thread-local when workers exist, so
    // each agent caches its own.
    if !generator_owner {
        llmod.add_raw_global(format!(
            "{class_value_slot} = private {}global double 0.0, align 8",
            if llmod.slots_per_agent() {
                "thread_local "
            } else {
                ""
            }
        ));
    }
    let lf = llmod.define_function(&llvm_name, DOUBLE, params);

    // gh #6206 / #6081: same shadow-frame emission as compile_method — static
    // method bodies were equally invisible to the exact-roots copying minor.
    // One extra slot roots the resolved receiver: static `this` is usually
    // the class's pinned function object, but `js_static_this_resolve_class` returns a
    // REAL heap receiver for `C.m.call(x)` / `.apply(x)` / inherited `D.m()`
    // dynamic dispatch, and that object may be reachable only from this slot.
    // #10663: decided before any statement is lowered.
    crate::codegen::helpers::decide_straight_line_store_outline(lf, &f.body);
    let mut shadow_slot_map = if crate::codegen::helpers::precise_root_analysis_enabled() {
        let flat_const_ids: std::collections::HashSet<u32> =
            cross_module.flat_const_arrays.keys().copied().collect();
        let m = crate::scope_env::compact_root_slots(
            cross_module
                .closure_writes
                .pointer_locals(&f.params, &f.body, &flat_const_ids),
            &cross_module.scope_map,
        );
        lf.enable_shadow_frame(m.len() as u32 + 1);
        m
    } else {
        std::collections::HashMap::new()
    };
    let this_shadow_slot_idx = shadow_slot_map.len() as u32;

    let _ = lf.create_block("entry");
    let _verify_body = crate::verify_facts::body_scope(&lf.name);
    crate::verify_facts::raw_body_entry(lf, f.id);
    let _cold = crate::verify_facts::cold_body(lf, f.id);

    let current_closure_slot = if generator_owner {
        lf.reserve_shadow_slot().map(|idx| {
            let blk = lf.block_mut(0).unwrap();
            let slot = blk.alloca(I64);
            blk.store(I64, "%generator_owner", &slot);
            blk.call_void(
                "js_shadow_slot_bind",
                &[(I32, &idx.to_string()), (PTR, &slot)],
            );
            slot
        })
    } else {
        None
    };
    let mut static_boxed_vars = module_boxed_vars.clone();
    crate::codegen::arguments::add_arguments_mapped_boxes(
        &f.params,
        Some(&f.body),
        &mut static_boxed_vars,
    );

    // A static method invoked as `C.m()` binds `this` to the class
    // constructor `C`. Use its function object (the same value
    // `Expr::ClassRef` lowers to) stored in a
    // `this` slot so `this.x` / `this.#x()` / `this[k]` inside the body
    // resolve against the class object via the normal dynamic-dispatch
    // path. (Previously `this` fell through to a receiver-less read and came
    // back `undefined`.)
    let class_ref_cid = class_ids.get(&class.name).copied().unwrap_or(class.id);
    let (this_slot, locals): (String, HashMap<u32, String>) = {
        let blk = lf.block_mut(0).unwrap();
        let this_slot = blk.alloca(DOUBLE);
        // Receiver-sensitive `this`: dynamic dispatch paths (inherited
        // `D.m()`, `C.m.call(x)` / `.apply(x)`) arm a one-shot override that
        // this prologue call consumes; direct calls fall back to the lexical
        // class-ref, preserving the prior `this === C` behavior. Needed so
        // static private brand checks (`this.#x` in a static method) see the
        // real receiver (test262 class/elements static-private-*).
        let resolved_this = blk.call(
            DOUBLE,
            "js_static_this_resolve_class",
            &[
                (I32, &(class_ref_cid as i32).to_string()),
                (PTR, &class_value_slot),
            ],
        );
        blk.store(DOUBLE, &resolved_this, &this_slot);
        if crate::codegen::helpers::precise_root_analysis_enabled() {
            blk.call_void(
                "js_shadow_slot_bind",
                &[(I32, &this_shadow_slot_idx.to_string()), (PTR, &this_slot)],
            );
        }
        let mut map = HashMap::new();
        for (position, p) in f.params.iter().enumerate() {
            let arg_name = param_register(position);
            let slot = crate::codegen::arguments::store_param_slot(
                blk,
                p,
                &static_boxed_vars,
                &cross_module.scope_map,
                &arg_name,
            );
            if let Some(slot_idx) = shadow_slot_map.get(&p.id).copied() {
                blk.call_void(
                    "js_shadow_slot_bind",
                    &[(I32, &slot_idx.to_string()), (PTR, &slot)],
                );
            }
            map.insert(p.id, slot);
        }
        (this_slot, map)
    };
    let entry_param_cells = crate::codegen::arguments::box_rooted_parameter_slots(
        lf,
        &f.params,
        &static_boxed_vars,
        &cross_module.scope_map,
        &locals,
    );

    // Seed with module-global declared types (mirrors compile_method /
    // compile_function): static-method bodies read module globals through
    // `@perry_global_*` slots too, and without the types here both the
    // type-aware dispatch sites and the #6185 perry/thread worker-closure
    // check (`hazardous_module_global_ids`) were blind inside static
    // methods. Param types override on collision.
    let mut local_types: HashMap<u32, perry_hir::types::Type> = module_global_types
        .iter()
        .map(|(k, v)| (*k, v.clone()))
        .collect();
    for p in &f.params {
        local_types.insert(p.id, p.ty.clone());
    }
    // The body's one seed set (`typed_locals::outer_proofs`); no captures.
    let outer_proofs = crate::collectors::typed_locals::outer_proofs(
        None,
        &cross_module.definite_init,
        Some(f.id),
    );
    crate::collectors::typed_locals::seed_local_types(&outer_proofs, &mut local_types);

    let clamp_fn_ids: std::collections::HashSet<u32> = cross_module
        .clamp3_functions
        .union(&cross_module.clamp_u8_functions)
        .chain(cross_module.returns_int_functions.iter())
        .copied()
        .collect();
    let flat_const_ids: std::collections::HashSet<u32> =
        cross_module.flat_const_arrays.keys().copied().collect();
    // `--opt-report` (#6952) attribution scope; no-op when off.
    let _life_scope = crate::collectors::life_census::compiling(Some(f.id));
    let _opt_report_scope = crate::opt_report::enter_region(
        &format!("{}.{} (static)", class.name, f.name),
        crate::opt_report::RegionKind::Method,
    );
    let native_facts = crate::collectors::collect_native_region_fact_graph(
        &f.body,
        &[],
        RegionFactInputs {
            flat_const_ids: &flat_const_ids,
            clamp_fn_ids: &clamp_fn_ids,
            arg_dependent_clamp_fn_ids: &cross_module.clamp3_functions,
            boxed_vars: &static_boxed_vars,
            module_globals,
            // #6369: declared types of module-scope bindings this body reads through.
            binding_types: &local_types,
            classes,
            compile_time_constants: &cross_module.compile_time_constants,
            module_dispatch: &cross_module.module_dispatch,
            // #9363: a method body reads the same module-scope views.
            module_global_proven_types: &cross_module.module_global_proven_types,
            proven_int32: crate::codegen::facts_int32_locals::none(),
        },
    );
    crate::codegen::helpers::drop_number_local_root_slots(
        &mut shadow_slot_map,
        native_facts.number_by_construction_locals(),
    );
    let shadow_slot_clears_after_stmt = crate::collectors::collect_shadow_slot_clear_points(
        &f.body,
        &shadow_slot_map,
        &cross_module.scope_map,
    );

    // Representation-selection context gates (see codegen/function.rs).
    let repsel_flags =
        crate::expr::RepselContextFlags::for_body(f.is_async, f.is_generator, f.was_plain_async);
    let repsel_allows = repsel_flags.allows_canonical_i32;
    let repsel_str_allows = repsel_flags.allows_canonical_str;
    // #7106: report the structural context exclusion at the `Stmt::Let` site.
    let repsel_context_denial = repsel_flags.canonical_denial;
    let report_denial = repsel_flags.report_denial();
    let repsel_closure_refs = if repsel_allows || repsel_str_allows || report_denial {
        crate::expr::collect_closure_referenced_locals(&f.body)
    } else {
        std::collections::HashSet::new()
    };
    let repsel_str_ineligible = if repsel_str_allows || report_denial {
        crate::expr::collect_canonical_str_ineligible_locals(&f.body)
    } else {
        std::collections::HashSet::new()
    };

    let mut ctx = FnCtx {
        compound_get: None,
        for_in_facts: Default::default(),
        for_in_snapshots: Default::default(),
        for_in_keys_locals: Default::default(),
        for_in: Default::default(),
        numeric_order_functions: cross_module.numeric_order_functions,
        numeric_order_closures: cross_module.numeric_order_closures,
        initialized_lets: Default::default(),
        program_has_worker: cross_module.program_has_worker,
        program_has_tla: cross_module.program_has_tla,
        program_may_register_loader_hooks: cross_module.program_may_register_loader_hooks,
        performance_now_is_clock: cross_module.performance_now_is_clock,
        process_stdio_unlinked: cross_module.process_stdio_unlinked,
        program_has_thread_agents: cross_module.program_has_thread_agents,
        func: lf.owning_js_frame(),
        module_slug: crate::expr::native_region_slug(strings.module_prefix()),
        source_function: format!("{}.{}", class.name, f.name),
        source_function_slug: crate::expr::native_region_slug(&format!(
            "{}.{}",
            class.name, f.name
        )),
        active_region_id: None,
        byte_view_fallback_loop: false,
        native_facts: &native_facts,
        locals,
        local_types,
        proven_local_types: std::collections::HashMap::new(),
        typed_locals: crate::collectors::typed_locals::outer_only(&outer_proofs),
        code_unit_locals: std::collections::HashSet::new(),
        confined_arrays: &cross_module.definite_init.confined,
        var_proof_scopes: &cross_module.var_proof_scopes,
        confined_array_read: false,
        guarded_discriminant_aliases: std::collections::HashMap::new(),
        module_global_proven_types: &cross_module.module_global_proven_types,
        module_global_transfers: &cross_module.module_global_transfers,
        reassigned_locals: crate::collectors::reassigned_locals(&f.body),
        index_alias_writers: crate::collectors::spec_abi_sites::index_alias_writers(
            &f.body,
            &f.params,
            cross_module
                .module_dispatch
                .globals_written_by_functions(module_globals),
        ),
        const_string_locals: std::collections::HashMap::new(),
        const_number_locals: std::collections::HashMap::new(),
        current_block: 0,
        discard_expr_value: false,
        discard_this_expr: false,
        snap_lowering: Default::default(),
        literal_chunk_fill: false,
        truthy_call_result_requested: false,
        pending_truthy_call_result: None,
        func_names,
        strings,
        loop_targets: Vec::new(),
        label_targets: HashMap::new(),
        pending_labels: Vec::new(),
        region_only_label: None,
        classes,
        class_hierarchy: &cross_module.class_hierarchy,
        wpfacts: cross_module.wpfacts.clone(),
        program_layouts: cross_module.program_layouts.clone(),
        receiver_families: cross_module.receiver_families.clone(),
        wpfacts_sites: 0,
        wpfacts_tested: Vec::new(),
        wpfacts_off: false,
        rest_b1: None,
        rest_counter: Vec::new(),
        inline_new_leaf: Vec::new(),
        ctor_receiver: None,
        ctor_receiver_selector: None,
        wpfacts_this: Vec::new(),
        this_stack: vec![this_slot],
        super_called_stack: Vec::new(),
        shared_super_scope_active: false,
        lexical_this_uses_derived_binding: None,
        inline_ctor_return: Vec::new(),
        recv_run: None,
        recv_run_store_member: false,
        this_run: Default::default(),
        new_target_stack: Vec::new(),
        // A static method's `this` is the class constructor (bound above to
        // the class-ref slot). `class_stack` carries the class name so
        // `super.x` in a static method resolves against the parent's static
        // side, mirroring instance-method setup.
        class_stack: vec![class.name.clone()],
        in_static_member: true,
        method_home_local: None,
        methods,
        module_globals,
        import_function_prefixes,
        import_function_origin_names: &cross_module.import_function_origin_names,
        import_function_v8_specifiers: &cross_module.import_function_v8_specifiers,
        // Issue #841: node:submodule named-import + namespace registries.
        import_function_node_submodule: &cross_module.import_function_node_submodule,
        namespace_node_submodules: &cross_module.namespace_node_submodules,
        namespace_v8_specifiers: &cross_module.namespace_v8_specifiers,
        closure_captures: Default::default(),
        current_closure_ptr: generator_owner.then(|| "%generator_owner".into()),
        current_closure_slot,
        step_cells: None,
        enums,
        is_async_fn: f.is_async,
        is_strict_fn: f.is_strict,
        static_field_globals,
        class_ids,
        class_keys_globals: &cross_module.class_keys_globals,
        class_field_counts: &cross_module.class_field_counts,
        anon_key_adds: &cross_module.anon_key_adds,
        class_init_chains: &cross_module.class_init_chains,
        class_header_image_globals: &cross_module.class_header_images,
        class_birth_reps: &cross_module.class_birth_reps,
        imported_class_ctors: &cross_module.imported_class_ctors,
        func_signatures,
        func_synthetic_arguments,
        func_returns_class: &cross_module.func_returns_class,
        boxed_vars: static_boxed_vars,
        prealloc_boxes: std::collections::HashSet::new(),
        tdz_boxes: std::collections::HashSet::new(),
        compiler_private_async_i32_control_locals: &cross_module
            .compiler_private_async_i32_control_locals,
        compiler_private_async_i1_control_locals: &cross_module
            .compiler_private_async_i1_control_locals,
        scope_map: &cross_module.scope_map,
        string_accumulator_locals: &cross_module.string_accumulator_locals,
        contents_stable_bindings: &cross_module.contents_stable_bindings,
        option_stable_bindings: &cross_module.option_stable_bindings,
        loop_pushed_arrays: &cross_module.loop_pushed_arrays,
        pushed_array_birth: 0,
        non_escaping_read_of: None,
        non_escaping_import: None,
        closure_rest_params,
        local_closure_func_ids: HashMap::new(),
        immutable_closure_bindings: None,
        local_closure_param_counts: HashMap::new(),
        resolved_plain_callback_targets: HashMap::new(),
        entry_callee_slots: HashMap::new(),
        resolved_versioned_loop_callback_targets: HashMap::new(),
        trusted_box_captures: false,
        fixed_generator_state: false,
        private_resume_frame: false,
        private_async_resume_frame: false,
        resume_locals: None,
        versioned_loop_deopt_context: None,
        trusted_box_capture_ptrs: HashMap::new(),
        scope_capture_bases: HashMap::new(),
        ready_cell_roots: crate::stmt::binding_cell::ReadyCellRoots::with_entry_cells(
            entry_param_cells,
        ),
        local_func_ref_ids: HashMap::new(),
        option_object_locals: HashMap::new(),
        object_literal_locals: HashSet::new(),
        constructed_kind_locals: HashMap::new(),
        namespace_imports: &cross_module.namespace_imports,
        namespace_source_prefixes: &cross_module.namespace_source_prefixes,
        deferred_namespace_imports: &cross_module.deferred_namespace_imports,
        namespace_member_prefixes: &cross_module.namespace_member_prefixes,
        namespace_member_nested: &cross_module.namespace_member_nested,
        cjs_interop_namespaces: &cross_module.cjs_interop_namespaces,
        namespace_member_origin_names: &cross_module.namespace_member_origin_names,
        local_async_funcs: &cross_module.local_async_funcs,
        local_generator_funcs: &cross_module.local_generator_funcs,
        fixed_generator_funcs: &cross_module.fixed_generator_funcs,
        async_step_closures: &cross_module.async_step_closures,
        funcs_reading_dynamic_this: &cross_module.funcs_reading_dynamic_this,
        funcs_counting_arguments: &cross_module.funcs_counting_arguments,
        type_aliases: &cross_module.type_aliases,
        imported_func_param_counts: &cross_module.imported_func_param_counts,
        imported_func_has_rest: &cross_module.imported_func_has_rest,
        imported_func_synthetic_arguments: &cross_module.imported_func_synthetic_arguments,
        imported_func_rest_and_arguments: &cross_module.imported_func_rest_and_arguments,
        imported_func_receivers: &cross_module.imported_func_receivers,
        method_param_counts: &cross_module.method_param_counts,
        method_has_rest: &cross_module.method_has_rest,
        method_has_synthetic_arguments: &cross_module.method_has_synthetic_arguments,
        method_arguments_length_only: &cross_module.method_arguments_length_only,
        imported_func_return_types: &cross_module.imported_func_return_types,
        ffi_signatures: &cross_module.ffi_signatures,
        ffi_aliases: &cross_module.ffi_aliases,
        imported_class_sources: &cross_module.imported_class_sources,
        imported_class_original_names: &cross_module.imported_class_original_names,
        interfaces: &cross_module.interfaces,
        try_depth: 0,
        derived_super_closes: Vec::new(),
        pending_declares: Vec::new(),
        pending_helpers: Vec::new(),
        array_record_length_local: None,
        array_stack_records: Default::default(),
        collection_loop: None,
        integer_locals: native_facts.integer_locals(),
        int_valued_i64_locals: native_facts.int_valued_i64_locals(),
        not_bigint_locals: native_facts.not_bigint_locals(),
        number_by_construction_locals: native_facts.number_by_construction_locals(),
        facts_number_locals: crate::codegen::facts_number_locals::none(),
        facts_number_cells: crate::codegen::facts_number_locals::none(),
        facts_int32_locals: crate::codegen::facts_int32_locals::none(),
        unsigned_i32_locals: native_facts.unsigned_i32_locals(),
        // Conservative: treat every slot as possibly-bound (param binds are
        // emitted before FnCtx exists here), so clears never get skipped.
        shadow_slots_bound: shadow_slot_map.values().copied().collect(),
        temp_roots: crate::rooting::TempRootPool::default(),
        scoped_temp_roots: Vec::new(),
        shadow_slot_map,
        persistent_shadow_slots: std::collections::HashSet::new(),
        declared_only_numeric_locals: std::collections::HashSet::new(),
        shadow_slot_clears_after_stmt,
        arena_state_slot: None,
        arena_state_lazy: false,
        agent_block: None,
        class_keys_slots: HashMap::new(),
        class_shape_slots: HashMap::new(),
        class_header_images: HashMap::new(),
        array_length_snapshots: HashMap::new(),
        string_window_array_facts: Vec::new(),
        suppressed_cleared_shadow_slots: std::collections::HashSet::new(),
        region_loops: Vec::new(),
        region_loop_facts: Vec::new(),
        element_shape_loop_facts: Vec::new(),
        i32_counter_slots: HashMap::new(),
        record_packed_admissions: std::collections::HashMap::new(),
        numeric_accumulator_f64_slots: HashMap::new(),
        receiver_descriptors: Default::default(),
        fn_base: Default::default(),
        held_lens: Vec::new(),
        loop_polls: Default::default(),
        poll_stride_counter_slot: None,
        poll_reenter: None,
        nopoll_clone_depth: 0,
        leaf_checked_copy_depth: 0,
        nopoll_typed: Default::default(),
        branch_test: None,
        nopoll_stride: None,
        nopoll_private: None,
        nopoll_resumed_init: None,
        ta_held: Default::default(),
        ta_resolves: Default::default(),
        ta_hold_regions: Vec::new(),
        ta_int_cmp_off: false,
        nopoll_live: Default::default(),
        nopoll_region_sites: Default::default(),
        call_free_tier_loops: 0,
        deferred_integer_update_accumulators: HashSet::new(),
        i64_local_slots: std::collections::HashMap::new(),
        u8_lane_locals: std::collections::HashMap::new(),
        iom: Default::default(),
        u8_lane_let: None,
        u8_miss_arm: None,
        exact_lane_locals: std::collections::HashMap::new(),
        local_slot_reps: HashMap::new(),
        repsel_context_allows_canonical_i32: repsel_allows,
        // #7109 split the FIELD out of `repsel_context_allows_canonical_i32`;
        // #7128 split the VALUE, which is what the knob actually reads. Until
        // then this was still `repsel_allows`, so `PERRY_CANONICAL_I32_LOCALS=0`
        // disabled every Ptr<Shape> consumption in the program.
        repsel_context_allows_ptr_shape: repsel_flags.allows_ptr_shape,
        repsel_ptr_shape_context_denial: repsel_flags.ptr_shape_denial,
        repsel_context_denial,
        repsel_closure_ref_locals: repsel_closure_refs,
        repsel_context_allows_canonical_str: repsel_str_allows,
        repsel_str_ineligible_locals: repsel_str_ineligible,
        spec_abi_functions: &cross_module.spec_abi_functions,
        spec_return_proofs: &cross_module.spec_return_proofs,
        spec_ta_bindings: &cross_module.spec_ta_bindings,
        // Bindings proven at every read of this body (one rule with the
        // pre-pass judge: `spec_abi_sites::ta_ready_at_entry`).
        spec_ta_ready: crate::collectors::spec_abi_sites::ta_ready_at_entry(
            &cross_module.spec_ta_bindings,
            &cross_module.definite_init,
            Some(f.id),
        ),
        spec_i32_params: std::collections::HashSet::new(),
        spec_bool_params: std::collections::HashSet::new(),
        sig_return: None,
        sig_return_zero_tol: false,
        sig_record_return: None,
        typed_methods: &cross_module.typed_methods,
        typed_element_locals: std::collections::HashSet::new(),
        create_families: Default::default(),
        map_kind_arm: false,
        class_guard_window: None,
        map_entry_fusion: Default::default(),
        i1_local_slots: HashMap::new(),
        index_used_locals: native_facts.index_used_locals(),
        strictly_i32_bounded_locals: native_facts.strictly_i32_bounded_locals(),
        i18n: &cross_module.i18n,
        dynamic_import_path_to_prefix: &cross_module.dynamic_import_path_to_prefix,
        local_class_aliases: HashMap::new(),
        local_class_field_aliases: HashMap::new(),
        local_id_to_name: HashMap::new(),
        local_value_aliases: HashMap::new(),
        local_imported_object_aliases: HashMap::new(),
        imported_vars: &cross_module.imported_vars,
        imported_object_literals: &cross_module.imported_object_literals,
        object_literal_method_candidates: &cross_module.object_literal_method_candidates,
        compile_time_constants: native_facts.compile_time_constants(),
        target_triple: &cross_module.target_triple,
        app_metadata: &cross_module.app_metadata,
        scalar_replaced: std::collections::HashMap::new(),
        pod_records: std::collections::HashMap::new(),
        pod_views: std::collections::HashMap::new(),
        scalar_replaced_arrays: std::collections::HashMap::new(),
        scalar_replaced_split_part_lengths: std::collections::HashMap::new(),
        scalar_replaced_uppercase_sources: std::collections::HashMap::new(),
        scalar_slot_shadow_slots: std::collections::HashMap::new(),
        scalar_ctor_target: Vec::new(),
        non_escaping_news: native_facts.non_escaping_news().clone(),
        life_claims: native_facts.life_claims(),
        non_escaping_new_used_fields: native_facts.non_escaping_new_used_fields().clone(),
        non_escaping_arrays: native_facts.non_escaping_arrays().clone(),
        non_escaping_array_used_indices: native_facts.non_escaping_array_used_indices().clone(),
        non_escaping_array_length_only_indices: native_facts
            .non_escaping_array_length_only_indices()
            .clone(),
        fusible_uppercase_locals: native_facts.fusible_uppercase_locals().clone(),
        suffix_cursor_locals: native_facts.suffix_cursor_locals().clone(),
        suffix_cursors: std::collections::HashMap::new(),
        utf16_cursors: crate::collectors::utf16_cursor_bindings(&f.params, &f.body)
            .into_iter()
            .map(|id| (id, None))
            .collect(),
        non_escaping_object_literals: native_facts.non_escaping_object_literals().clone(),
        non_escaping_object_literal_used_fields: native_facts
            .non_escaping_object_literal_used_fields()
            .clone(),
        flat_const_arrays: &cross_module.flat_const_arrays,
        array_row_aliases: HashMap::new(),
        clamp3_functions: &cross_module.clamp3_functions,
        clamp_u8_functions: &cross_module.clamp_u8_functions,
        integer_returning_functions: &cross_module.returns_int_functions,
        i32_identity_functions: &cross_module.i32_identity_functions,
        param_int_ranges: &cross_module.param_int_ranges,
        typed_f64_functions: &cross_module.typed_f64_functions,
        typed_i32_functions: &cross_module.typed_i32_functions,
        typed_string_functions: &cross_module.typed_string_functions,
        typed_i1_functions: &cross_module.typed_i1_functions,
        typed_i1_function_param_reps: &cross_module.typed_i1_function_param_reps,
        typed_f64_methods: &cross_module.typed_f64_methods,
        pshape_methods: &cross_module.pshape_methods,
        pshape_arg_methods: &cross_module.pshape_arg_methods,
        nonnegative_index_methods: &cross_module.nonnegative_index_methods,
        trusted_array_param_handles: HashMap::new(),
        versioned_indexed_loop_facts: Vec::new(),
        in_rare_loop_copy: false,
        stable_packed_loop_facts: Vec::new(),
        pshape_tower_routable: &cross_module.pshape_tower_routable,
        proven_this: None,
        guarded_this_class: None,
        proven_shape_params: std::collections::HashMap::new(),
        typed_i32_methods: &cross_module.typed_i32_methods,
        typed_f64_receiver_methods: &cross_module.typed_f64_receiver_methods,
        typed_i1_methods: &cross_module.typed_i1_methods,
        typed_string_methods: &cross_module.typed_string_methods,
        typed_i1_method_param_reps: &cross_module.typed_i1_method_param_reps,
        typed_f64_closures: &cross_module.typed_f64_closures,
        env_free_closures: &cross_module.env_free_closures,
        closure_object_unread: false,
        closure_signatures: &cross_module.closure_signatures,
        typed_i32_closures: &cross_module.typed_i32_closures,
        typed_i1_closures: &cross_module.typed_i1_closures,
        typed_i1_closure_param_reps: &cross_module.typed_i1_closure_param_reps,
        typed_string_closures: &cross_module.typed_string_closures,
        typed_closure_capture_reps: &cross_module.typed_closure_capture_reps,
        was_unrolled: f.was_unrolled,
        birth_table_counter: birth_table_base,
        ic_globals: Vec::new(),
        born_let: None,
        typed_parse_rodata: Vec::new(),
        buffer_data_slots: HashMap::new(),
        native_arena_owner_aliases: HashMap::new(),
        native_arena_ambiguous_owner_aliases: HashSet::new(),
        disable_buffer_fast_path: cross_module.disable_buffer_fast_path,
        module_has_shape_barrier_sites: cross_module.module_dispatch.has_shape_barrier_sites(),
        min_length_bounds: HashMap::new(),
        bounded_buffer_index_pairs: Vec::new(),
        guarded_buffer_index_pairs: Vec::new(),
        buffer_hazard_reasons: HashMap::new(),
        native_i32_aliases: HashMap::new(),
        int_range_aliases: HashMap::new(),
        int32_shadow_plan: std::collections::HashSet::new(),
        int32_shadows: std::collections::HashMap::new(),
        number_shadow_plan: std::collections::HashSet::new(),
        number_shadows: std::collections::HashMap::new(),
        int_twins: Default::default(),
        var_heads: Default::default(),
        int_range_facts: Vec::new(),
        next_loop_proof_scope_id: 0,
        nonnegative_integer_locals: HashSet::new(),
        nonnegative_integer_starts: HashSet::new(),
        elided_arguments: HashMap::new(),
        native_rep_records: Vec::new(),
        known_noalias_buffer_locals: native_facts.known_noalias_buffer_locals(),
        sealed_buffer_locals: native_facts.sealed_buffer_locals(),
        late_exposed_buffer_locals: native_facts.late_exposed_buffer_locals(),
        buffer_alias_scopes,
    };
    if perry_hir::analysis::body_reads_new_target(&f.body) {
        crate::codegen::new_target::bind_own(&mut ctx, None);
    }
    crate::codegen::arguments::materialize_arguments_object(
        &mut ctx,
        &f.params,
        Some(&f.body),
        crate::codegen::arguments::ArgumentsCallee::Undefined,
        None,
    );
    // #10812: throw a catchable RangeError before the native stack runs out.
    crate::expr::numeric_order::parameters_ready(&mut ctx, &f.params);
    let stack_guard_site = crate::expr::stack_guard::emit_stack_guard(&mut ctx);
    crate::expr::agent_ptr::begin_activation(&mut ctx);
    if !f.is_async && !f.is_generator && !generator_owner {
        ctx.method_home_local = crate::expr::super_method::elided_method_home(&ctx, &f.body);
    }
    if f.is_async {
        stmt::lower_async_rejecting_stmts(&mut ctx, &f.body).with_context(|| {
            format!("lowering async body of static '{}::{}'", class.name, f.name)
        })?;
    } else {
        stmt::lower_stmts(&mut ctx, &f.body)
            .with_context(|| format!("lowering body of static '{}::{}'", class.name, f.name))?;
    }
    debug_assert_eq!(
        ctx.leaf_checked_copy_depth, 0,
        "a checked loop copy was left open"
    );

    if !ctx.block().is_terminated() {
        let undef = crate::nanbox::double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
        if f.is_async {
            let handle = ctx
                .block()
                .call(I64, "js_promise_resolved", &[(DOUBLE, &undef)]);
            let boxed = crate::expr::nanbox_pointer_inline_pub(ctx.block(), &handle);
            ctx.block().ret(DOUBLE, &boxed);
        } else {
            ctx.block().ret(DOUBLE, &undef);
        }
    }
    crate::expr::agent_ptr::finish_activation(&mut ctx);
    crate::expr::stack_guard::finish_stack_guard(&mut ctx, stack_guard_site);
    let artifacts = take_lowered_fn_artifacts(&mut ctx);
    drop(ctx);
    publish_lowered_fn_artifacts(llmod, artifacts);
    Ok(())
}
