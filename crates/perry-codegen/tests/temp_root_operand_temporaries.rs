//! #6969 / #6970 / #6971 — operand temporaries beyond the ones #6951 roots (variadic
//! argument accumulators, concat operand pairs, literal element lists). Three sibling
//! lowering paths must not keep operands in bare LLVM SSA registers across a collection
//! point:
//!
//! - **#6970** native collection-method arguments (`m.set(fresh(), churn())`) —
//!   this one *aborted*, inside `js_map_set`, on a key whose header had been
//!   recycled;
//! - **#6969** constructor arguments, held across the instance allocation
//!   (which always collects) as well as across each other;
//! - **#6971** the string-method receiver, and `concat`'s accumulator — a bare
//!   `StringHeader*`, the form only `gc::root_words`' bare case covers.
//!
//! These tests pin the *codegen contract*. The end-to-end proof is the
//! `cons_scan_off` arm (`PERRY_CONSERVATIVE_STACK_SCAN=off`), the only
//! configuration where the bug is observable — every other automatic collection
//! forces a conservative native-stack scan that pins the temporary by accident.
//! Equally important is the negative half: the shapes that were always safe
//! must still emit no rooting calls at all.
//!
//! LOWERING (#7493). Two tests here assert on the SHADOW-STACK spelling of the
//! `this`-slot root (`js_shadow_slot_bind`) and pin `NativeRootsPin::shadow()`;
//! `a_collection_free_construction_emits_no_this_slot_root` needs the pin too, because
//! under the native-roots default its `!contains("@js_shadow_slot_bind")` is true of
//! every program (hazard 4:
//! the gate ran, its subject did not). Every class-key cache also has one
//! function-lifetime bind (#7876); that negative asserts there is exactly that
//! one bind on the legacy allocator. Inline births have no class-key cache,
//! so their inert construction must have zero binds.
//!
//! The rest of this file is lowering-INDEPENDENT and deliberately unpinned.
//!
//! SPELLING (#7503). Temp roots are pooled frame allocas — push is a store, get a load,
//! truncate a slot clear — so `js_gc_temp_root_push` / `_get` / `_set` / `_truncate`
//! survive only on an FFI fallback arm that neither shipped lowering takes, and every
//! `!ir.contains("call i32 @js_gc_temp_root_push")` NEGATIVE holds for every program in
//! the language, rooted or not.
//!
//! Every rooting claim goes through `perry_codegen::testing::temp_slots`,
//! which names the VALUE — this producer's result went into a rooted slot, and
//! this consuming call read it back OUT of that slot — and understands both
//! lowerings' spelling of a slot. That is strictly stronger than the call-
//! existence check it replaces: `contains("…temp_root_push")` only ever proved
//! that SOME call existed SOMEWHERE in the module.
//!
//! The argument-accumulator half of this family lives in
//! `perry_codegen::temp_root_coverage` (#6988), in `src/`, so it runs in
//! the per-PR `cargo-test` gate rather than the nightly-only integration tier.

use perry_codegen::testing::NativeRootsPin;
use perry_codegen::testing::temp_slots::{
    SlotEvent, assert_no_temp_rooting, assert_rooted_across, assert_temp_rooting_count,
    call_operands, derives_from_slot_load, first_call_result, slot_holding, slot_traffic,
    temp_root_slots,
};
use perry_codegen::{AppMetadata, CompileOptions, compile_module};
use perry_hir::{Class, Expr, Module, ModuleInitKind, Stmt};

fn entry_opts() -> CompileOptions {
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
        namespace_source_prefixes: Default::default(),
        namespace_member_origin_names: std::collections::HashMap::new(),
        emit_ir_only: true,
        verify_native_regions: false,
        disable_buffer_fast_path: false,
        namespace_imports: Vec::new(),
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
        app_metadata: AppMetadata::default(),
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
        namespace_adopts_cjs_exports: false,
        debug_locations: false,
        module_source: None,
        debug_source_line_offset: 0,
        ..Default::default()
    }
}

fn module_with_init(name: &str, init: Vec<Stmt>) -> Module {
    Module {
        native_class_image: None,
        native_module_facts: None,
        native_mode: None,
        browser_code_type: None,
        native_script_completion_local: None,
        native_function_sources: std::collections::HashMap::new(),
        native_function_kinds: std::collections::HashMap::new(),
        byte_offset: 0,
        name: name.to_string(),
        imports: Vec::new(),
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
        init,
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
        gen_param_prologue_len: std::collections::HashMap::new(),
        class_family_syntax: None,
        requested_modules: Vec::new(),
        locally_redeclared_imports: Vec::new(),
        type_exports: Vec::new(),
        type_augmentations: Vec::new(),
        imported_globals: Vec::new(),
    }
}

fn ir_for(name: &str, init: Vec<Stmt>) -> String {
    String::from_utf8(compile_module(&module_with_init(name, init), entry_opts()).unwrap())
        .expect("LLVM IR should be UTF-8")
}

/// An allocating operand: an object literal is a collection point, which is all
/// `expr_may_trigger_gc` needs to see.
fn allocating() -> Expr {
    Expr::Object(Vec::new())
}

// Both literal birth entries can collect. Match the actual allocation before
// checking which value is rooted and reloaded across it.
fn is_object_allocation(line: &str) -> bool {
    line.contains("call i64 @js_object_alloc(") || line.contains("call i64 @js_object_alloc_plain(")
}

fn is_empty_object_allocation(line: &str) -> bool {
    line.contains("= call i64 @js_object_alloc(i32 0, i32 0)")
        || line.contains("= call i64 @js_object_alloc_plain(i32 0)")
}

fn object_allocation_count(ir: &str) -> usize {
    ir.lines().filter(|line| is_object_allocation(line)).count()
}

fn first_object_allocation_result(ir: &str) -> Option<String> {
    ir.lines()
        .map(str::trim)
        .filter_map(|line| line.split_once(" = "))
        .find(|(_, def)| def.starts_with("call ") && is_object_allocation(def))
        .map(|(dst, _)| dst.trim().to_string())
}

fn last_object_allocation(ir: &str) -> Option<usize> {
    ir.rfind("call i64 @js_object_alloc(")
        .into_iter()
        .chain(ir.rfind("call i64 @js_object_alloc_plain("))
        .max()
}

#[test]
fn prototype_assignment_receiver_survives_an_allocating_rhs() {
    let ir = ir_for(
        "prototype_store_9365.cts",
        vec![Stmt::Expr(Expr::SetFunctionPrototype {
            func: Box::new(allocating()),
            proto: Box::new(allocating()),
            strict: false,
        })],
    );
    let f = init_ir(&ir);
    assert_eq!(
        f.lines().filter(|line| is_object_allocation(line)).count(),
        2,
        "both operands must allocate exactly once:\n{f}",
    );
    let receiver = first_object_allocation_result(f).expect("receiver allocation");
    assert_rooted_across(f, &receiver, "js_set_prototype_property", "#9365 receiver");
}

// ---------------------------------------------------------------- #6970 ----

/// `m.set(key, value)` where `value` allocates: `key` is finished but lives in
/// an SSA register across `value`'s lowering.
///
/// This is the abort in #6970. `js_map_set` ran with a key pointer whose block
/// the sweep had already returned and `churn` had reused, and the Map's
/// side-allocation owner record no longer matched — `grown Map must retain its
/// side-allocation owner record`, exit 134.
#[test]
fn map_set_key_is_rooted_across_an_allocating_value() {
    let ir = ir_for(
        "map_set_rooted.ts",
        vec![Stmt::Expr(Expr::MapSet {
            map: Box::new(Expr::MapNew),
            key: Box::new(allocating()),
            value: Box::new(allocating()),
        })],
    );

    let f = init_ir(&ir);
    let key = first_object_allocation_result(f)
        .unwrap_or_else(|| panic!("the key must allocate, or this proves nothing:\n{f}"));
    assert_rooted_across(f, &key, "js_map_set", "#6970 map.set key");

    let slot = slot_holding(f, &key).expect("assert_rooted_across just found the slot");
    let consume = f
        .lines()
        .position(|line| line.contains("@js_map_set("))
        .expect("assert_rooted_across just found the call");
    assert!(
        slot_traffic(f)[&slot]
            .iter()
            .any(|e| matches!(e, SlotEvent::Clear { line } if *line > consume)),
        "the release comes AFTER the consuming call, because js_map_set \
         allocates while it reads the key:\n{f}"
    );
}

/// The gate: a `map.set` whose value cannot collect must emit no rooting at all.
#[test]
fn map_set_with_a_non_allocating_value_emits_no_rooting_calls() {
    let ir = ir_for(
        "map_set_no_gc.ts",
        vec![Stmt::Expr(Expr::MapSet {
            map: Box::new(Expr::MapNew),
            key: Box::new(Expr::String("k".to_string())),
            value: Box::new(Expr::Number(1.0)),
        })],
    );

    // #10943 moved this from "none" to "exactly one", deliberately. The
    // own-override guard tests the receiver before it branches — an own
    // `set` beats `Map.prototype.set` — and the receiver stays rooted across
    // that call because the predicate allocates today
    // (`js_string_from_bytes` on its authoritative tier), so it is not a GC
    // leaf and the root is not optional.
    //
    // Measured on the sibling shape (`s.has(2)` in a hot loop, same compiler
    // with the kind in and out of the guard's gate, min of 3, fitted
    // 500k -> 5M): 778.27 vs 778.26 instructions per iteration, +0.01. LLVM
    // hoists the test, the branch and the slot traffic out of the loop, so
    // what this costs is emitted shape, not runtime.
    //
    // #10957 removes it for real by passing the INTERNED KEY instead of
    // (ptr, len): no allocation in the predicate, the GC-leaf claim becomes
    // provable, and this returns to `assert_no_temp_rooting`, which is the
    // stronger claim. Counted rather than dropped in the meantime, so a
    // SECOND slot still reddens.
    assert_temp_rooting_count(
        init_ir(&ir),
        1,
        "#6970 gate: only the own-override test's receiver is rooted here",
    );
}

// ---------------------------------------------------------------- #6971 ----

/// `s.concat(x)` lowers to a fused `js_string_concat_chain` call (#8450): the receiver
/// and every argument are each rooted in their OWN slot, then re-read into a scratch
/// array right before the single chain call. This pins that invariant directly with
/// `assert_rooted_across`.
#[test]
fn concat_accumulator_is_rooted_and_written_back() {
    let ir = ir_for(
        "concat_rooted.ts",
        vec![Stmt::Expr(Expr::Call {
            byte_end: 0,
            callee: Box::new(Expr::PropertyGet {
                byte_end: 0,
                object: Box::new(Expr::Binary {
                    byte_offset: 0,
                    op: perry_hir::BinaryOp::Add,
                    left: Box::new(Expr::String("a".to_string())),
                    right: Box::new(Expr::String("b".to_string())),
                }),
                property: "concat".to_string(),
                byte_offset: 0,
            }),
            // Three arguments: `concat` with at most two goes through the
            // checked entry `js_string_m_concat<n>` (#11915), one call that
            // takes its operands boxed; the fused chain this test pins is
            // the lowering for longer argument lists.
            args: vec![
                allocating(),
                Expr::String("x".to_string()),
                Expr::String("y".to_string()),
            ],
            type_args: Vec::new(),
            byte_offset: 0,
            callee_text: None,
        })],
    );

    let f = init_ir(&ir);
    let arg = first_object_allocation_result(f).unwrap_or_else(|| {
        panic!("the concat argument must allocate, or this proves nothing:\n{f}")
    });
    let slot = slot_holding(f, &arg).unwrap_or_else(|| {
        panic!(
            "the concat argument must be rooted across evaluation of later \
             parts (#6971/#8450):\n{f}"
        )
    });
    let chain_line = f
        .lines()
        .position(|line| line.contains("@js_string_concat_chain("))
        .expect("this test's whole point is a js_string_concat_chain call");
    // #8450 fuses the receiver + args into a scratch array passed by pointer,
    // so the call's own operands are just `(ptr, i32)` — the rooted re-read
    // shows up one level removed, in the `store double %v, ptr %slot` that
    // fills the array. Any of those stored values deriving from a load out of
    // the rooted slot proves the fused call consumes the re-read, not the
    // stale producer register.
    let fed_from_reread = f
        .lines()
        .take(chain_line)
        .filter_map(|line| line.trim().strip_prefix("store double ")?.split(',').next())
        .any(|reg| derives_from_slot_load(f, reg.trim(), 6));
    assert!(
        fed_from_reread,
        "the concat argument (rooted in {slot}) must be re-read before it is \
         stored into the js_string_concat_chain scratch array — otherwise the \
         array holds the stale pre-collection register (#6971/#8450):\n{f}"
    );
}

/// The gate for the whole string-method family: a receiver whose arguments
/// cannot collect must not pay for the dispatch-wide root.
#[test]
fn string_method_with_non_allocating_args_emits_no_rooting_calls() {
    let ir = ir_for(
        "string_method_no_gc.ts",
        vec![Stmt::Expr(Expr::Call {
            byte_end: 0,
            callee: Box::new(Expr::PropertyGet {
                byte_end: 0,
                object: Box::new(Expr::Binary {
                    byte_offset: 0,
                    op: perry_hir::BinaryOp::Add,
                    left: Box::new(Expr::String("a".to_string())),
                    right: Box::new(Expr::String("b".to_string())),
                }),
                property: "slice".to_string(),
                byte_offset: 0,
            }),
            args: vec![Expr::Number(1.0)],
            type_args: Vec::new(),
            byte_offset: 0,
            callee_text: None,
        })],
    );

    assert_no_temp_rooting(
        init_ir(&ir),
        "#6971 gate: a numeric argument cannot collect, so the receiver needs \
         no root",
    );
}

// ---------------------------------------------------------------- #6969 ----

/// A module declaring `class Pair {}` plus a top-level `new Pair(a, b)`.
fn module_with_new(name: &str, args: Vec<Expr>) -> Module {
    let mut module = module_with_init(
        name,
        vec![Stmt::Expr(Expr::New {
            byte_end: 0,
            class_name: "Pair".to_string(),
            args,
            type_args: Vec::new(),
            byte_offset: 0,
            cap_args_appended: 0,
        })],
    );
    module.classes = vec![Class {
        id: 1,
        name: "Pair".to_string(),
        type_params: Vec::new(),
        extends: None,
        extends_name: None,
        native_extends: None,
        extends_expr: None,
        heritage_lexically_shadowed: false,
        fields: Vec::new(),
        constructor: None,
        methods: Vec::new(),
        getters: Vec::new(),
        setters: Vec::new(),
        static_accessor_names: Vec::new(),
        static_accessor_fn_ids: Vec::new(),
        computed_members: Vec::new(),
        static_fields: Vec::new(),
        static_methods: Vec::new(),
        decorators: Vec::new(),
        is_exported: false,
        aliases: Vec::new(),
        is_nested: false,
        decl_stmt: None,
        alloc_width_hint: 0,
        specialized_from: None,
    }];
    module
}

fn ir_for_new(name: &str, args: Vec<Expr>) -> String {
    String::from_utf8(compile_module(&module_with_new(name, args), entry_opts()).unwrap())
        .expect("LLVM IR should be UTF-8")
}

// Class births can be a legacy runtime call or a fast/slow pair merged by
// a phi. Select the completed instance, never an argument object allocation.
fn class_allocation(line: &str) -> bool {
    line.contains("call ")
        && (line.contains("@js_object_alloc_class") || line.contains("@perry_birth_class("))
}

fn instance_result(f: &str) -> String {
    let defs: std::collections::HashMap<_, _> = f
        .lines()
        .filter_map(|l| l.trim().split_once(" = "))
        .collect();
    // Both incoming VALUES must be class births; block labels are not values.
    for (reg, rhs) in &defs {
        if rhs.starts_with("phi i64 ") {
            let incoming: Vec<_> = rhs
                .split('[')
                .skip(1)
                .filter_map(|arm| arm.split_once(',').map(|(v, _)| v.trim()))
                .collect();
            if incoming.len() == 2
                && incoming
                    .iter()
                    .all(|v| defs.get(v).is_some_and(|def| class_allocation(def)))
            {
                return reg.to_string();
            }
        }
    }
    f.lines()
        .find(|l| class_allocation(l))
        .and_then(|l| l.trim().split_once(" = ").map(|(r, _)| r.to_string()))
        .unwrap_or_else(|| panic!("the instance allocation:\n{f}"))
}

/// Constructor arguments are all lowered before the instance is allocated, and
/// the slow allocation can collect — so every heap-valued argument must be
/// rooted, and re-read after the allocation.
///
/// The rooting must also be interleaved with the lowering, not appended after
/// it: argument 0 is live across argument 1's evaluation. Pushing the whole
/// list afterwards is strictly worse than not rooting at all — it publishes an
/// already-dangling pointer to the scanner, which turned the #6969 silent DIFF
/// into a SIGSEGV while this fix was being written.
#[test]
fn constructor_arguments_are_rooted_across_the_instance_allocation() {
    let ir = ir_for_new("ctor_args_rooted.ts", vec![allocating(), allocating()]);

    let f = init_ir(&ir);
    let traffic = slot_traffic(f);

    // Each argument is an object literal, so each lowers to its own
    // `js_object_alloc`; the SECOND one is argument 1's, i.e. the collection
    // point argument 0 has to survive.
    let arg_allocs: Vec<(usize, String)> = f
        .lines()
        .enumerate()
        .filter(|(_, l)| is_object_allocation(l))
        .filter_map(|(i, l)| l.trim().split_once(" = ").map(|(r, _)| (i, r.to_string())))
        .collect();
    assert_eq!(arg_allocs.len(), 2, "both arguments allocate:\n{f}");

    let (arg1_line, _) = &arg_allocs[1];
    let (_, arg0) = &arg_allocs[0];
    let slot = slot_holding(f, arg0)
        .unwrap_or_else(|| panic!("constructor argument 0 ({arg0}) is never rooted (#6969):\n{f}"));
    let arg0_store = traffic[&slot]
        .iter()
        .find_map(|e| match e {
            SlotEvent::Store { line, .. } => Some(*line),
            _ => None,
        })
        .expect("slot_holding just found it");
    assert!(
        arg0_store < *arg1_line,
        "argument 0 must be rooted BEFORE argument 1 is lowered — rooting the \
         whole list after the loop publishes an already-dangling pointer \
         (#6969). Store at {arg0_store}, argument 1 allocates at {arg1_line}:\n{f}"
    );

    // …and every argument is still rooted across the INSTANCE allocation, then
    // re-read below it. The slow birth call is the collecting arm.
    let instance_alloc = f
        .lines()
        .enumerate()
        .filter_map(|(i, l)| class_allocation(l).then_some(i))
        .last()
        .unwrap_or_else(|| panic!("the instance allocation:\n{f}"));
    assert!(
        traffic
            .values()
            .flat_map(|events| events.iter())
            .any(|e| matches!(e, SlotEvent::Load { line, .. } if *line > instance_alloc)),
        "the arguments must be re-read from their slots AFTER the instance \
         allocation — a register held across it names from-space (#6969):\n{f}"
    );
    for (_, arg) in &arg_allocs {
        let slot = slot_holding(f, arg).expect("each constructor argument must be rooted");
        let events = &traffic[&slot];
        assert!(
            events
                .iter()
                .any(|e| matches!(e, SlotEvent::Store { line, .. } if *line < instance_alloc))
                && events
                    .iter()
                    .any(|e| matches!(e, SlotEvent::Load { line, .. } if *line > instance_alloc)),
            "argument {arg} must be stored before and reloaded after the collecting birth:\n{f}"
        );
    }
    // The scope cut comes after the arguments are consumed — per SLOT. A
    // module-wide "last load before any clear" would be answered by an
    // unrelated named local's slot, which is the class of mistake this whole
    // issue is about.
    for slot in temp_root_slots(f) {
        let events = &traffic[&slot];
        let last_load = events
            .iter()
            .filter_map(|e| match e {
                SlotEvent::Load { line, .. } => Some(*line),
                _ => None,
            })
            .max()
            .unwrap_or_else(|| panic!("{slot} was rooted and never read:\n{f}"));
        assert!(
            events
                .iter()
                .any(|e| matches!(e, SlotEvent::Clear { line } if *line > last_load)),
            "{slot}'s scope cut must come after its last read (line {last_load}); \
             releasing early un-roots a value still in use:\n{f}"
        );
    }
}

/// The gate: `new Pair(a, b)` on immediates must emit no rooting.
///
/// A number roots nothing at all, and a string literal is already a registered
/// root, so neither needs a temp-root slot. (The literal is still *re-loaded*
/// after the allocation — see
/// `registered_root_operands_are_reloaded_rather_than_rooted` — but that is a
/// plain load, not a runtime call.)
#[test]
fn constructor_arguments_on_plain_locals_emit_no_rooting_calls() {
    let ir = ir_for_new(
        "ctor_args_locals.ts",
        vec![Expr::Number(1.0), Expr::String("s".to_string())],
    );

    assert_no_temp_rooting(
        init_ir(&ir),
        "#6969 gate: a number and a string literal need no root — the literal \
         is a load from a module global already registered with \
         js_gc_register_global_root",
    );
}

/// An operand that reads a *registered root* is not rooted again — but it must
/// be **re-loaded**, not reused from its pre-collection register.
///
/// A string literal, a module global and a shadow-slotted local are all marked
/// by the collector, so they are never swept. But an evacuating cycle
/// **rewrites their storage**, and the register loaded before the collection
/// still holds the pre-move address. Emitting the load again is correct and
/// costs no runtime call — the same staleness #6981 reports one layer in, for a
/// raw typed-array pointer under the specialized ABI.
#[test]
fn registered_root_operands_are_reloaded_rather_than_rooted() {
    let ir = ir_for_new(
        "ctor_args_reload.ts",
        // More than five ASCII bytes: a shorter literal is its inline string
        // (`short_string::canonical_literal`), an immediate with no handle
        // global to load or re-load.
        vec![Expr::String("literal".to_string()), allocating()],
    );

    let handle_load = "load double, ptr @ctor_args_reload_ts_.str.";
    let loads: Vec<usize> = ir.match_indices(handle_load).map(|(i, _)| i).collect();
    // A string literal is an image constant (`@perry_image_literal_*`, a
    // link-time address that never moves), not a load of a registered handle
    // global: no register holding it can go stale across the allocation, so
    // there is nothing to re-load. The root count below still pins that the
    // literal takes no slot and the allocating operand keeps its one.
    if loads.is_empty() {
        let slots = temp_root_slots(init_ir(&ir));
        assert_eq!(
            slots.len(),
            1,
            "expected exactly the allocating operand's root; the constant \
             literal must not get a slot. Slots: {slots:?}\n{}",
            init_ir(&ir)
        );
        return;
    }
    assert!(
        loads.len() >= 2,
        "the literal operand must be loaded a SECOND time after the instance \
         allocation — reusing the first register leaves it pointing at where \
         the string used to be once evacuation moves it:\n{ir}"
    );

    let alloc = ir
        .lines()
        .scan(0, |offset, line| {
            let start = *offset;
            *offset += line.len() + 1;
            Some((start, line))
        })
        .filter_map(|(offset, line)| class_allocation(line).then_some(offset))
        .last()
        .expect("the instance allocation");
    assert!(
        loads[0] < alloc && loads.iter().any(|&l| l > alloc),
        "one load before the allocation (the original lowering) and one after \
         it (the re-load):\n{ir}"
    );

    // And it must be a re-LOAD, not a temp root: a registered root needs no
    // second liveness mechanism, so this must cost zero slot traffic for it.
    // The allocating operand still gets a real root — so the count is exactly
    // one, and "at most one" would let a regression that roots the literal but
    // stops rooting the object pass.
    let slots = temp_root_slots(init_ir(&ir));
    assert_eq!(
        slots.len(),
        1,
        "expected exactly the allocating operand's root; the literal must not \
         get a slot of its own, and the object must not lose one. Slots: \
         {slots:?}\n{}",
        init_ir(&ir)
    );
}

// ---------------------------------------------------------------- #7114 ----
//
// The other half of the same claim, and the one that was missing. `new C(...)`
// (above) suppressed the string literal AND re-loaded it. `lower_exprs_rooted`
// — the helper behind `lower_operand_pair_rooted`, the array-literal element
// list and the string-concat chain — suppressed it and reused the register.
//
// So `console.log("acc:" + run(1e7))` loaded the literal's handle before the
// call and masked the cached register to a pointer after it. The handle global
// is a registered root that evacuation rewrites, the register is not, and the
// concat read the string's pre-move address: an empty line, exit code 0.

/// An operand that is statically NUMERIC *and* can collect, so `"lit" + it`
/// takes the fused `js_string_concat_value_box` path — the exact expression form
/// #7114 was reported against.
///
/// A non-`Add` `Expr::Binary` is numeric by construction (`is_numeric_expr`),
/// and it is GC-capable whenever an operand is not an inert primitive, which an
/// object literal is not. That is the same pairing as the reported repro, where
/// the sibling was a `number`-returning call whose body allocated.
fn allocating_numeric() -> Expr {
    Expr::Binary {
        byte_offset: 0,
        op: perry_hir::BinaryOp::Sub,
        left: Box::new(allocating()),
        right: Box::new(Expr::Number(0.0)),
    }
}

/// The IR of ONE generated function, sliced out of the module.
///
/// `ir_for` / `ir_for_new` return the **whole module**, and an assertion about
/// instruction ORDER over a whole module is satisfiable by an unrelated
/// function's IR: `ir.find("call i64 @js_object_alloc(")` answers with whichever
/// function happens to come first in the file, not with the operand under test.
/// A test that passes that way has proved nothing, which is exactly what it was
/// written to rule out (raised on #7116).
///
/// Every ordering assertion in the #7114 section goes through here, and pairs
/// the ordering with an exact *count* of the operand-specific opcode inside the
/// slice — order plus count is what makes "this is the operand I meant" a
/// property of the test rather than of the module layout.
fn function_ir<'a>(ir: &'a str, define_prefix: &str) -> &'a str {
    let start = ir
        .find(define_prefix)
        .unwrap_or_else(|| panic!("no `{define_prefix}` in module IR:\n{ir}"));
    let body = &ir[start..];
    let end = body.find("\n}\n").map(|e| e + 2).unwrap_or(body.len());
    &body[..end]
}

/// The function a `module_with_init` / `module_with_new` statement lowers into.
/// Module-level `init` statements are emitted into the entry module's `@main`.
fn init_ir(ir: &str) -> &str {
    function_ir(ir, "define i32 @main(")
}

/// The scoping itself, made falsifiable.
///
/// Everything below rests on `init_ir` genuinely narrowing the search. If it
/// silently returned the whole module the ordering assertions would go back to
/// being satisfiable by an unrelated function's IR and nothing else in this file
/// would notice — so the narrowing is asserted directly: the slice is one
/// function, strictly smaller than the module, and it does NOT reach
/// `__perry_init_strings_*`, which is the other function in these modules that
/// touches the same handle globals.
#[test]
fn init_ir_slices_only_the_function_under_test() {
    let ir = ir_for(
        "scope_check.ts",
        vec![Stmt::Expr(Expr::Binary {
            byte_offset: 0,
            op: perry_hir::BinaryOp::Add,
            left: Box::new(Expr::String("acc:".to_string())),
            right: Box::new(allocating_numeric()),
        })],
    );
    let f = init_ir(&ir);

    assert!(
        f.starts_with("define i32 @main("),
        "the slice must begin at the function it names:\n{f}"
    );
    assert_eq!(
        f.matches("\ndefine ").count(),
        0,
        "and end before the next one — exactly one function in the slice:\n{f}"
    );
    assert!(
        f.len() < ir.len(),
        "a slice the size of the module is not a slice"
    );
    assert!(
        ir.contains("define void @__perry_init_strings_"),
        "precondition: the module really does contain another function that \
         touches the same handle globals, otherwise this test proves nothing"
    );
    assert!(
        !f.contains("__perry_init_strings_scope_check_ts_chunk"),
        "and the slice must not reach it (#7116):\n{f}"
    );
}

/// `"acc:" + <allocating numeric>` — the reported shape.
///
/// The invariant: **no operand register may outlive a collection point.** The
/// literal is not rooted (it does not need to be — it is already a registered
/// root and can never be swept), so the only thing that makes it correct is
/// that its `load` is emitted BELOW the sibling that collects.
#[test]
fn string_literal_concat_operand_is_re_derived_below_the_allocating_sibling() {
    let ir = ir_for(
        "concat_reload.ts",
        vec![Stmt::Expr(Expr::Binary {
            byte_offset: 0,
            op: perry_hir::BinaryOp::Add,
            left: Box::new(Expr::String("acc:".to_string())),
            right: Box::new(allocating_numeric()),
        })],
    );

    // Scoped to @main, so nothing below can be satisfied by another function's
    // IR, and count-anchored, so "the concat" and "the sibling's allocation"
    // are unambiguous rather than "whichever matched first".
    let f = init_ir(&ir);
    let handle = "load double, ptr @concat_reload_ts_.str.";
    // JST slice 3: an ASCII source-literal prefix reaches the runtime as its
    // rodata address and lengths (`js_string_concat_lit_value_box`), a
    // link-time constant. There is no register holding the literal to go
    // stale across the sibling's collection point, so the invariant below
    // holds by construction; assert that form directly.
    if f.contains("call double @js_string_concat_lit_value_box(") {
        assert_eq!(
            f.matches("call double @js_string_concat_lit_value_box(")
                .count(),
            1,
            "exactly one fused string+value concat in @main:\n{f}"
        );
        assert_eq!(object_allocation_count(f), 1, "{f}");
        assert!(
            f.contains(
                "@js_string_concat_lit_value_box(i64 ptrtoint (ptr getelementptr (i8, ptr getelementptr (i8, ptr @perry_image_literal_"
            ),
            "the literal must travel as a constant image address, never a \
             register that a collection could leave stale:\n{f}"
        );
        assert_no_temp_rooting(f, "a constant operand needs no slot");
        return;
    }
    assert_eq!(
        f.matches("call double @js_string_concat_value_box(")
            .count(),
        1,
        "exactly one fused string+value concat in @main:\n{f}"
    );
    assert_eq!(
        object_allocation_count(f),
        1,
        "exactly one allocating sibling in @main:\n{f}"
    );
    assert_eq!(
        f.matches(handle).count(),
        2,
        "the literal's handle must be loaded TWICE in @main: once where the \
         operand is lowered, and once re-derived below the collection point. \
         One load is the #7114 bug; three means something else is re-lowering \
         it:\n{f}"
    );

    let concat = f.find("call double @js_string_concat_value_box(").unwrap();
    let alloc = last_object_allocation(&f[..concat])
        .unwrap_or_else(|| panic!("the sibling must allocate before the concat:\n{f}"));
    let handle_load = f[..concat]
        .rfind(handle)
        .unwrap_or_else(|| panic!("the literal must come from its handle global:\n{f}"));

    assert!(
        handle_load > alloc,
        "#7114: the handle load that feeds the concat must sit BELOW the \
         allocating sibling. Loading it above and masking the cached register \
         below is what made `console.log(\"acc:\" + run(1e7))` print an empty \
         line — the handle global is a registered root that an evacuating \
         cycle REWRITES, and the pre-call register keeps the pre-move \
         address:\n{f}"
    );

    assert_no_temp_rooting(
        f,
        "#7114: a registered root already has liveness; all it was missing is \
         the re-derivation, which is the load that was going to be emitted \
         anyway — so it must cost no slot",
    );
}

/// The gate. Nothing after the literal can collect, so nothing may move, so the
/// register is still the value the call observes — and the IR must have ONE load, no
/// second one.
///
/// Without this half the "fix" could be an unconditional re-load, which would
/// pay for the reported bug on every `"user_" + i` in the codebase.
#[test]
fn string_literal_concat_operand_is_not_re_derived_when_nothing_collects() {
    let ir = ir_for(
        "concat_noreload.ts",
        vec![Stmt::Expr(Expr::Binary {
            byte_offset: 0,
            op: perry_hir::BinaryOp::Add,
            // More than five ASCII bytes, so the literal is the pool's heap
            // string behind its handle global, not an inline immediate.
            left: Box::new(Expr::String("accum:".to_string())),
            right: Box::new(Expr::Compare {
                byte_offset: 0,
                op: perry_hir::CompareOp::Lt,
                left: Box::new(Expr::Number(1.0)),
                right: Box::new(Expr::Number(2.0)),
            }),
        })],
    );

    let f = init_ir(&ir);
    // As in the re-derive test above: an ASCII literal prefix reaches the
    // fused concat as a constant image address. The operand's own lowering
    // leaves one load of the handle, which nothing uses.
    if f.contains("call double @js_string_concat_lit_value_box(") {
        assert!(
            f.contains(
                "@js_string_concat_lit_value_box(i64 ptrtoint (ptr getelementptr (i8, ptr getelementptr (i8, ptr @perry_image_literal_"
            ),
            "the literal travels as a constant image address:\n{f}"
        );
        assert_eq!(
            f.matches("load double, ptr @concat_noreload_ts_.str.")
                .count(),
            1,
            "the literal's handle is not loaded again:\n{f}"
        );
        assert_no_temp_rooting(f, "#7114 gate: nothing collects, so no rooting at all");
        return;
    }
    assert_eq!(
        f.matches("load double, ptr @concat_noreload_ts_.str.")
            .count(),
        1,
        "a comparison over two immediates runs no user code and allocates \
         nothing, so the literal must be loaded exactly once:\n{f}"
    );
    assert_no_temp_rooting(f, "#7114 gate: nothing collects, so no rooting at all");
}

/// The same helper, reached from its other caller: an array literal's element
/// list. `["lit", allocating()]` holds the literal across the element that
/// collects, and the array's own store must receive the re-derived address.
#[test]
fn string_literal_array_element_is_re_derived_below_an_allocating_element() {
    let ir = ir_for(
        "array_reload.ts",
        vec![Stmt::Expr(Expr::Array(
            vec![Expr::String("lit".to_string()), allocating()],
            None,
        ))],
    );

    let f = init_ir(&ir);
    let handle_pat = "load double, ptr @array_reload_ts_.str.";
    assert_eq!(
        object_allocation_count(f),
        1,
        "exactly one allocating element in @main:\n{f}"
    );
    let element_alloc = f
        .lines()
        .position(|l| is_object_allocation(l))
        .expect("just counted it");

    // #7114's invariant admits TWO discharges, and which one a given operand
    // gets is a lowering decision, not part of the contract: re-derive the
    // value from immutable storage below the collection point, or park it in a
    // rooted slot and re-read it from there. Asserting only the first is what
    // made this test fail on a compiler that had switched to the second. What
    // must never happen is the third thing: reusing the pre-collection
    // register.
    let re_derived = f
        .lines()
        .enumerate()
        .any(|(i, l)| i > element_alloc && l.contains(handle_pat));
    let re_read = slot_traffic(f)
        .values()
        .flat_map(|events| events.iter())
        .any(|e| matches!(e, SlotEvent::Load { line, .. } if *line > element_alloc));
    assert!(
        re_derived || re_read,
        "#7114: element 0 must reach the array store either re-derived from its \
         handle global BELOW element 1's allocation, or re-read from a rooted \
         slot below it. Neither happened, so the value stored is the \
         pre-relocation address. Slot traffic: {:#?}\n{f}",
        slot_traffic(f)
    );
}

/// The sibling literal forms, and why the asymmetry in `operand_is_reloadable`
/// is deliberate rather than an oversight (raised on #7116).
///
/// A WTF-8 literal — a lone surrogate — lowers to exactly the same thing as
/// `Expr::String`: one load of a `__perry_init_strings_*` handle global that
/// `js_gc_register_global_root` registered. It is nonetheless **not** in the
/// suppression list, so it takes a real temp root rather than a re-load, and
/// that is strictly stronger: `Root` supplies liveness, a rewritten location
/// and the call-time value on its own.
///
/// The hazard worth gating is not the asymmetry but *half*-closing it. Adding a
/// literal form to `operand_needs_root`'s suppression list without also adding
/// it to `operand_is_reloadable` drops it to `Reuse` — #7114, for that form —
/// and no other test in this file would notice. This one goes red.
///
/// LOWERING (#11593). The two lowerings now discharge that root differently,
/// so each is pinned and asserted on its own:
///
/// - **shadow stack**: the temp root is a bound frame slot the collector
///   rewrites in place — exactly one temp root, stored before the allocating
///   sibling and re-read after it ([`wtf8_literal_operand_is_rooted_under_shadow_lowering`]);
/// - **native roots**: the slot's only heap value is a copy of the handle
///   global, which is immutable after module init and rewritten by the
///   collector, so `precise_roots/remat.rs` stops relocating it and re-reads
///   the global at the use instead
///   ([`wtf8_literal_operand_is_re_derived_under_native_lowering`]). That is
///   #7114's *other* discharge — re-derive from collector-rewritten storage
///   below the collection point — and the native arm asserts it on the value
///   the consuming call receives, not on the absence of a root.
///
/// Both arms still go red on the #7114 shape: the operand's pre-collection
/// register reaching the concat.
#[test]
fn wtf8_literal_operand_is_rooted_under_shadow_lowering() {
    let _pin = NativeRootsPin::shadow();
    let ir = wtf8_operand_ir();

    let f = init_ir(&ir);
    let slots = temp_root_slots(f);
    assert_eq!(
        slots.len(),
        1,
        "exactly one temp root in @main — the WTF-8 operand's. Zero means it \
         was suppressed without a compensating re-derivation (#7114 for \
         lone-surrogate literals); more than one means this assertion is no \
         longer about the operand it names. Slots: {slots:?}\n{f}"
    );
    assert_eq!(
        object_allocation_count(f),
        1,
        "exactly one allocating sibling in @main:\n{f}"
    );

    let alloc = f
        .lines()
        .position(|l| is_object_allocation(l))
        .expect("just counted it");
    let events = &slot_traffic(f)[&slots[0]];
    assert!(
        events
            .iter()
            .any(|e| matches!(e, SlotEvent::Store { line, .. } if *line < alloc)),
        "the WTF-8 literal must reach its slot BEFORE the allocating sibling \
         runs:\n{f}"
    );
    assert!(
        events
            .iter()
            .any(|e| matches!(e, SlotEvent::Load { line, .. } if *line > alloc)),
        "…and be re-read AFTER it. Anything else means the literal is being \
         carried across the collection point in a register, which is #7114 for \
         lone-surrogate literals:\n{f}"
    );
}

/// The native-roots arm of the WTF-8 test above; see its doc comment.
#[test]
fn wtf8_literal_operand_is_re_derived_under_native_lowering() {
    let _pin = NativeRootsPin::native();
    let ir = wtf8_operand_ir();
    let f = init_ir(&ir);

    wtf8_operand_is_re_derived(f).unwrap_or_else(|why| panic!("{why}\n{f}"));

    // The check above must be able to fail. Rewire the concat to consume the
    // operand's FIRST handle load — the one above the collection point — which
    // is precisely the #7114 `Reuse` shape (suppressed, not re-derived).
    let alloc = f
        .lines()
        .position(|l| is_object_allocation(l))
        .expect("the positive check counted it");
    let stale = f
        .lines()
        .take(alloc)
        .filter_map(|l| l.trim().split_once(" = "))
        .find(|(_, rhs)| rhs.starts_with(WTF8_HANDLE_LOAD))
        .map(|(reg, _)| reg.trim().to_string())
        .expect("the operand is lowered (its handle loaded) before the sibling");
    let concat_arg =
        perry_codegen::testing::temp_slots::call_operands(f, "js_string_concat_value_box")
            .and_then(|ops| ops.into_iter().next())
            .expect("the positive check found the concat");
    let sabotaged: String = f
        .lines()
        .map(|l| {
            if l.contains("@js_string_concat_value_box(") {
                l.replacen(&format!("i64 {concat_arg},"), &format!("i64 {stale},"), 1)
            } else {
                l.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    assert_ne!(
        sabotaged, f,
        "the sabotage must actually rewrite the concat"
    );
    assert!(
        wtf8_operand_is_re_derived(&sabotaged).is_err(),
        "the re-derivation check accepted the #7114 shape — it can no longer fail:\n{sabotaged}"
    );
}

/// `"\u{D800}" + <allocating numeric>` in `@main`, under whatever lowering the
/// caller pinned. 0xED 0xA0 0x80 is U+D800 in WTF-8: a lone surrogate, which is
/// what routes a literal to `Expr::WtfString` instead of `Expr::String`.
fn wtf8_operand_ir() -> String {
    ir_for(
        "wtf8_operand.ts",
        vec![Stmt::Expr(Expr::Binary {
            byte_offset: 0,
            op: perry_hir::BinaryOp::Add,
            left: Box::new(Expr::WtfString(vec![0xED, 0xA0, 0x80])),
            right: Box::new(allocating_numeric()),
        })],
    )
}

const WTF8_HANDLE_LOAD: &str = "load double, ptr @wtf8_operand_ts_.str.";

/// `remat.rs`'s `REMAT_MARK` ("this slot holds the backing global's value"),
/// as the `i64` literal the pooled temp slot is stored with.
const REMAT_MARK_I64: i64 = 0x7FFC_0000_0000_4D52_u64 as i64;

/// #7114's re-derivation discharge, checked on the value the concat receives:
///
/// 1. the operand reaches its slot BEFORE the allocating sibling, as the remat
///    marker (not as a register a relocation would have to fix up);
/// 2. every handle-global load the concat's string operand depends on sits
///    BELOW the allocating sibling, and there is at least one — the value is
///    re-read from the collector-rewritten global after the collection point,
///    and no pre-collection register leaks into it.
fn wtf8_operand_is_re_derived(f: &str) -> Result<(), String> {
    if object_allocation_count(f) != 1 {
        return Err("expected exactly one allocating sibling in @main".into());
    }
    if f.matches("@js_string_concat_value_box(").count() != 1 {
        return Err("expected exactly one fused string+value concat in @main".into());
    }
    let lines: Vec<&str> = f.lines().map(str::trim).collect();
    let alloc = lines
        .iter()
        .position(|l| is_object_allocation(l))
        .expect("just counted it");
    let concat = lines
        .iter()
        .position(|l| l.contains("@js_string_concat_value_box("))
        .expect("just counted it");
    if concat < alloc {
        return Err("the concat must consume the operand after the sibling ran".into());
    }

    let marker_store = format!("store double 0x{:016X}, ptr %", REMAT_MARK_I64 as u64);
    if !lines[..alloc].iter().any(|l| l.starts_with(&marker_store)) {
        return Err(format!(
            "the WTF-8 operand must reach its slot as the remat marker \
             ({REMAT_MARK_I64}) before the allocating sibling. No marker store \
             means it was neither rooted nor rematerialized"
        ));
    }
    if !temp_root_slots(f).is_empty() {
        return Err(format!(
            "a rematerialized operand is not a relocated root; unexpected temp \
             roots: {:?}",
            temp_root_slots(f)
        ));
    }

    // Def map, then every value the concat's string operand transitively uses.
    let defs: std::collections::HashMap<&str, (usize, &str)> = lines
        .iter()
        .enumerate()
        .filter_map(|(i, l)| {
            let (reg, rhs) = l.split_once(" = ")?;
            reg.starts_with('%').then_some((reg.trim(), (i, rhs)))
        })
        .collect();
    let arg = perry_codegen::testing::temp_slots::call_operands(f, "js_string_concat_value_box")
        .and_then(|ops| ops.into_iter().next())
        .ok_or("the concat has no string operand")?;
    let mut stack = vec![arg];
    let mut seen = std::collections::HashSet::new();
    let mut handle_loads = Vec::new();
    while let Some(reg) = stack.pop() {
        if !seen.insert(reg.clone()) {
            continue;
        }
        let Some(&(line, rhs)) = defs.get(reg.as_str()) else {
            continue;
        };
        if rhs.starts_with(WTF8_HANDLE_LOAD) {
            handle_loads.push(line);
            continue;
        }
        stack.extend(
            rhs.split(|c: char| !(c.is_alphanumeric() || c == '%' || c == '.' || c == '_'))
                .filter(|w| w.starts_with('%'))
                .map(str::to_string),
        );
    }
    if handle_loads.is_empty() {
        return Err(
            "the concat's string operand does not come from the handle global at \
             all, so nothing re-derives it after the collection point (#7114)"
                .into(),
        );
    }
    if let Some(stale) = handle_loads.iter().find(|&&l| l < alloc) {
        return Err(format!(
            "#7114: the concat's string operand depends on the handle load at \
             line {stale}, ABOVE the allocating sibling (line {alloc}) — a \
             pre-collection register carried across the collection point"
        ));
    }
    Ok(())
}

// ---------------------------------------------------------------- #7154 ----

/// `Pair` with an instance field, so construction runs user code (the field
/// initializer) between the allocation and the value `new` yields.
fn module_with_new_running_ctor(name: &str) -> Module {
    let mut module = module_with_new(name, Vec::new());
    module.classes[0].fields = vec![perry_hir::ClassField {
        byte_offset: 0,
        origin: perry_hir::ClassFieldOrigin::Definition,
        name: "v".to_string(),
        key_expr: None,
        ty: perry_hir::types::Type::Any,
        // An object literal: a real collection point inside the constructor.
        init: Some(Expr::Object(Vec::new())),
        is_private: false,
        is_readonly: false,
        decorators: Vec::new(),
    }];
    module
}

/// #7154, the sibling of #7184: the freshly-allocated instance must be ROOTED
/// across the constructor body and RE-READ afterwards.
///
/// The constructor body allocates, and under `PERRY_GC_MOVING_LOOP_POLLS=1` a
/// back-edge poll inside it drives an evacuating minor. The instance survives —
/// the callee's own `this` shadow slot roots it — which means it *moves*, and
/// the collector rewrites the callee's root but not the caller's SSA register.
/// Everything downstream in the caller (`js_gc_init_typed_shape_layout`, the
/// capture write-back, `js_ctor_return_override`) then names from-space memory,
/// and the override publishes that dead address into the caller's shadow slot:
/// a *rooted* slot holding a dangling pointer, read back later as
/// "TypeError: value is not a function".
///
/// Negative control: drop the `reload_instance` call in `lower_new_impl_inner`
/// and the re-read disappears from between the allocation and the override.
#[test]
fn the_new_instance_is_rooted_across_the_constructor_body() {
    let ir = String::from_utf8(
        compile_module(
            &module_with_new_running_ctor("new_inst_rooted.ts"),
            entry_opts(),
        )
        .unwrap(),
    )
    .expect("LLVM IR should be UTF-8");
    let f = init_ir(&ir);

    // Assertions are on the DEF-USE chain, not on textual order: the override
    // is emitted into the `ctor.return.after` block, which the writer appends
    // below the block that re-reads the root.

    // 1. The allocation's result reaches a rooted slot immediately.
    let inst_reg = instance_result(f);
    assert!(
        slot_holding(f, &inst_reg).is_some(),
        "the instance {inst_reg} must be rooted as soon as it is allocated, \
         before the constructor body runs (#7154). Slot traffic: {:#?}\n{f}",
        slot_traffic(f)
    );

    // 2. The value `js_ctor_return_override` publishes is re-read from that
    //    root, not carried across the constructor in the original register.
    let override_line = f
        .lines()
        .find(|l| l.contains("call double @js_ctor_return_override"))
        .unwrap_or_else(|| panic!("the return-override:\n{f}"));
    let published = override_line
        .split_once("js_ctor_return_override(")
        .expect("argument list")
        .1
        .split(',')
        .next()
        .and_then(|a| a.trim().rsplit_once(' ').map(|(_, r)| r.to_string()))
        .unwrap_or_else(|| panic!("no register operand in `{override_line}`"));
    assert!(
        derives_from_slot_load(f, &published, 8),
        "the instance handed to js_ctor_return_override ({published}) must be \
         re-read from its root after the constructor body — the callee's own \
         `this` slot keeps it alive, so it MOVES, and the caller's register \
         names from-space (#7154):\n{f}"
    );
}

/// The gate: a class with no constructor, no fields and no heritage runs no
/// user code between the allocation and the `new` value, so it must emit no instance
/// root, and no scope marker either.
#[test]
fn a_class_that_runs_no_user_code_emits_no_instance_root() {
    let ir = ir_for_new("new_inst_no_ctor.ts", vec![Expr::Number(1.0)]);
    assert_no_temp_rooting(
        init_ir(&ir),
        "#7154 gate: nothing can collect between the allocation and the `new` \
         value, so rooting the instance would be pure cost",
    );
}

/// #7154 follow-up: the inline-constructor **result slot** must not be seeded
/// with the instance address.
///
/// `ctor_result_slot` is a plain entry alloca — not a shadow slot, not a temp
/// root — so the collector neither marks nor rewrites it. Seeding it with the
/// pre-constructor `obj_box` meant that on fall-through (no explicit `return`)
/// `js_ctor_return_override` received an *object* in `raw` and returned THAT,
/// discarding the re-read instance the reload had just recovered. The
/// dominance fix was defeated at its last instruction, and
/// `the_new_instance_is_rooted_across_the_constructor_body` could not see it:
/// that test walks the FIRST operand, which is the re-read one.
///
/// Negative control: restore the `store double %obj_box, ptr %ctor_result_slot`
/// seed in `lower_new_impl_inner` and this fails.
#[test]
fn the_inline_ctor_result_slot_never_carries_an_instance_address() {
    let ir = String::from_utf8(
        compile_module(
            &module_with_new_running_ctor("new_inst_result_slot.ts"),
            entry_opts(),
        )
        .unwrap(),
    )
    .expect("LLVM IR should be UTF-8");
    let f = init_ir(&ir);

    let override_line = f
        .lines()
        .find(|l| l.contains("call double @js_ctor_return_override"))
        .unwrap_or_else(|| panic!("the return-override:\n{f}"));
    // `call double @js_ctor_return_override(double %a, double %b, i32 N)` —
    // `%b` is `raw`, the value loaded out of the result slot.
    let args = override_line
        .split_once("js_ctor_return_override(")
        .expect("argument list")
        .1;
    let raw_reg = args
        .split(", ")
        .nth(1)
        .and_then(|a| a.trim().strip_prefix("double %"))
        .unwrap_or_else(|| panic!("no `raw` register operand in `{override_line}`"))
        .trim_end_matches(')')
        .to_string();

    let raw_def = f
        .lines()
        .find(|l| l.trim_start().starts_with(&format!("%{raw_reg} = ")))
        .unwrap_or_else(|| panic!("no definition of %{raw_reg} in:\n{f}"))
        .to_string();
    assert!(
        raw_def.contains("load double"),
        "`raw` should be a load from the inline-ctor result slot, got `{raw_def}`:\n{f}"
    );
    let slot = raw_def
        .rsplit_once("ptr ")
        .expect("the slot pointer operand")
        .1
        .trim()
        .to_string();

    // Every store into that slot must be a constant. A register operand means
    // an address the collector cannot rewrite is sitting in unrooted memory
    // across the constructor body.
    for line in f
        .lines()
        .filter(|l| l.trim_end().ends_with(&format!("ptr {slot}")) && l.contains("store "))
    {
        let stored = line
            .split_once("store double ")
            .map(|(_, rest)| rest.split(',').next().unwrap_or("").trim().to_string())
            .unwrap_or_default();
        assert!(
            !stored.starts_with('%'),
            "the inline-ctor result slot is a plain alloca the collector does \
             not rewrite, so it must never be seeded with a heap address — \
             found `{line}` (#7154):\n{f}"
        );
    }
}

/// #7202: the inline-constructor `this` slot must be a **rewritten** root.
///
/// `lower_call/new.rs` allocates `this_slot` with `alloca_entry` and every
/// `this` read inside the inlined body is a `load` from it. A plain
/// `alloca_entry` is neither a shadow slot nor a temp root, so an evacuating
/// minor at a field initializer's back-edge poll neither marks nor rewrites it,
/// and every `this.x = …` after that collection stores into abandoned
/// from-space memory.
///
/// #7192 rooted the instance for the CALLER (`instance_root`, re-read by
/// `reload_instance`) precisely because this window collects — so the object
/// survives and MOVES. That made the caller's copy correct and left this one
/// behind: the same address, taken one line later, that nothing rewrites.
///
/// Binding the alloca is the fix rather than routing `Expr::This` through a
/// temp root, because ~30 readers already `load` from it and
/// `js_shadow_slot_bind` records `slot_ptrs[idx] = alloca`, so evacuation
/// rewrites it in place.
///
/// Negative control: drop the `root_entry_alloca` call in `lower_new_impl_inner`
/// and no bind names the `this` slot.
#[test]
fn the_inline_ctor_this_slot_is_bound_as_a_shadow_slot() {
    let _pin = NativeRootsPin::shadow();
    let ir = new_running_ctor_ir();
    let f = init_ir(&ir);
    assert_inline_instance_homes_bound(f);
    without_inline_this_bind(f);
}

/// The negative control rejected: with the inline `this` bind removed, the
/// instance-home assertion fails.
#[test]
#[should_panic(expected = "it must be bound as a shadow slot (#7202)")]
fn a_missing_inline_this_bind_fails_the_instance_home_assertion() {
    let _pin = NativeRootsPin::shadow();
    let ir = new_running_ctor_ir();
    let f = init_ir(&ir);
    assert_inline_instance_homes_bound(f);
    assert_inline_instance_homes_bound(&without_inline_this_bind(f));
}

fn new_running_ctor_ir() -> String {
    String::from_utf8(
        compile_module(
            &module_with_new_running_ctor("new_inst_this_slot.ts"),
            entry_opts(),
        )
        .unwrap(),
    )
    .expect("LLVM IR should be UTF-8")
}

/// Negative control on real emitted IR: `f` with just the inline `this` bind
/// removed, leaving the pooled temporary and class-key binds intact.
fn without_inline_this_bind(f: &str) -> String {
    let temp = slot_holding(f, &instance_result(f)).expect("positive assertion found a root");
    let homes = instance_homes(f);
    let this_home = homes
        .iter()
        .find(|home| **home != temp)
        .expect("inline this home");
    let broken = f
        .lines()
        .filter(|l| {
            !(l.contains("@js_shadow_slot_bind(")
                && l.trim_end().ends_with(&format!("ptr {this_home})")))
        })
        .collect::<Vec<_>>()
        .join("\n");
    assert_ne!(broken, f, "negative control must remove a live bind");
    broken
}

fn instance_homes(f: &str) -> Vec<String> {
    let instance = instance_result(f);
    let instance_home = slot_holding(f, &instance)
        .unwrap_or_else(|| panic!("the birthed instance {instance} has no root:\n{f}"));
    // Check every home holding this instance, including the separate inline
    // constructor `this` home. Removing that bind must not be masked by the
    // caller's still-bound temporary root.
    let mut homes = vec![instance_home];
    for slot in slot_traffic(f).keys() {
        let isolated = f
            .lines()
            .filter(|l| {
                !l.trim().starts_with("store ")
                    || l.contains(&format!(", ptr {slot},"))
                    || l.trim().ends_with(&format!(", ptr {slot}"))
            })
            .collect::<Vec<_>>()
            .join("\n");
        if slot_holding(&isolated, &instance).is_some() && !homes.contains(slot) {
            homes.push(slot.clone());
        }
    }
    homes
}

fn assert_inline_instance_homes_bound(f: &str) {
    // `this` is read by the field-initializer store; find the slot it loads
    // from by taking the alloca that a `js_shadow_slot_bind` names AND that is
    // stored with a nanboxed instance. Simpler and stronger: assert that every
    // `double` alloca which receives a register store and is later loaded is
    // covered by a bind.
    let bound: std::collections::HashSet<String> = f
        .lines()
        .filter_map(|l| l.split_once("js_shadow_slot_bind(i32 "))
        .filter_map(|(_, rest)| rest.split_once("ptr ").map(|(_, p)| p))
        .map(|p| p.trim().trim_end_matches(')').to_string())
        .collect();
    assert!(
        !bound.is_empty(),
        "expected at least one js_shadow_slot_bind in:\n{f}"
    );

    let homes = instance_homes(f);
    assert!(
        homes.len() >= 2,
        "instance temp and inline `this` homes must be live:\n{f}"
    );
    for this_slot in homes {
        assert!(
            bound.contains(&this_slot),
            "the inline-ctor `this` slot {this_slot} is a plain entry alloca that \
         the collector neither marks nor rewrites, yet it holds the instance \
         across the whole constructor body — it must be bound as a shadow slot \
         (#7202). Bound slots: {bound:?}\n{f}"
        );

        // A bound home must contain a valid non-pointer JSValue before its first
        // bind. The pooled temporary uses +0.0; semantic locals use undefined.
        // Check ordering as well as existence, and prove a missing seed fails.
        let seeded_before_bind = |ir: &str| {
            let first_bind = ir.lines().position(|l| {
                l.contains("@js_shadow_slot_bind(")
                    && l.trim_end().ends_with(&format!("ptr {this_slot})"))
            });
            let seed = ir.lines().position(|l| {
                let l = l.trim();
                (l.starts_with("store double 0.0, ")
                    || l.starts_with("store double 0x7FFC000000000001, "))
                    && l.ends_with(&format!("ptr {this_slot}"))
            });
            matches!((seed, first_bind), (Some(seed), Some(bind)) if seed < bind)
        };
        assert!(
            seeded_before_bind(f),
            "the `this` slot {this_slot} must contain a non-pointer JSValue before \
         its first bind (#7202/#6968):\n{f}"
        );
        let missing_seed = f
            .lines()
            .filter(|l| {
                !((l.trim().starts_with("store double 0.0, ")
                    || l.trim().starts_with("store double 0x7FFC000000000001, "))
                    && l.trim_end().ends_with(&format!("ptr {this_slot}")))
            })
            .collect::<Vec<_>>()
            .join("\n");
        assert_ne!(
            missing_seed, f,
            "the seed negative control must alter the fixture"
        );
        assert!(
            !seeded_before_bind(&missing_seed),
            "the seed check accepted an uninitialized bound home"
        );
    }
}

/// The two per-source entries of `Object.assign`, each with a source that takes
/// it: an object literal's keys are names the compiler read, so it links
/// through `js_object_assign_one_named`; any other source links through
/// `js_object_assign_one`, which first asks the built-in-member write guard
/// (`expr/builtin_write_guard.rs`). Both take `(accumulator, source)` and
/// return the target's post-collection address, so both carry #7200.
fn object_assign_entries() -> [(&'static str, Expr); 2] {
    [
        ("js_object_assign_one_named", Expr::Object(Vec::new())),
        ("js_object_assign_one", Expr::MapNew),
    ]
}

/// `Object.assign(<target>, …sources)` with every source `source`.
fn object_assign_ir(target: Expr, source: &Expr, sources: usize) -> String {
    let module = module_with_init(
        "object_assign_acc.ts",
        vec![Stmt::Expr(Expr::ObjectAssign {
            target: Box::new(target),
            sources: vec![source.clone(); sources],
        })],
    );
    String::from_utf8(compile_module(&module, entry_opts()).unwrap())
        .expect("LLVM IR should be UTF-8")
}

/// The calls to `callee` in `f`, as trimmed lines.
fn calls_to<'a>(f: &'a str, callee: &str) -> Vec<&'a str> {
    let needle = format!("@{callee}(");
    f.lines()
        .map(str::trim)
        .filter(|l| l.contains(&needle))
        .collect()
}

/// A call that may collect: any `call`/`invoke` but an `@llvm.` intrinsic, a
/// `"gc-leaf-function"` call site or inline asm (the predicate RS4GC applies,
/// and `perry_codegen::testing::temp_slots`' own).
fn line_may_collect(line: &str) -> bool {
    let t = line.trim();
    t.split_whitespace()
        .take(4)
        .any(|w| w == "call" || w == "invoke")
        && !t.contains("\"gc-leaf-function\"")
        && !t.contains(" asm ")
        && !t.contains("@llvm.")
}

/// #7200, for every per-source link (`entry`) of an `Object.assign`: the
/// accumulator operand is re-read from its root below the previous link and
/// the previous source's lowering (never carried in a register), and the
/// root is republished after each link with the helper's result (the
/// helper returns the target's POST-collection address).
fn assert_assign_links_reread_and_republished(f: &str, entry: &str, links: usize) {
    let calls = calls_to(f, entry);
    assert_eq!(
        calls.len(),
        links,
        "expected one {entry} per rooted link in:\n{f}"
    );
    for call in &calls {
        // `call double @<entry>(double %acc, double %src)`.
        let acc = call
            .split_once(&format!("@{entry}("))
            .expect("argument list")
            .1
            .split(", ")
            .next()
            .and_then(|a| a.trim().strip_prefix("double "))
            .unwrap_or_else(|| panic!("no accumulator operand in `{call}`"))
            .to_string();
        assert!(
            derives_from_slot_load(f, &acc, 4),
            "the Object.assign accumulator passed to `{call}` must be re-read \
             from its root below the previous source's lowering, not carried \
             in a register (#7200). Slot traffic: {:#?}\n{f}",
            slot_traffic(f)
        );
    }
    // Each link's result goes back into the accumulator's root: one store
    // for the initial accumulator plus one per link, in one slot.
    let republished = temp_root_slots(f).into_iter().any(|slot| {
        slot_traffic(f)[&slot]
            .iter()
            .filter(|e| matches!(e, SlotEvent::Store { .. }))
            .count()
            > links
    });
    assert!(
        republished,
        "each {entry} result must be written back into the \
         accumulator's root (the initial accumulator and {links} link results) — \
         the helper returns the moved target (#7200). Slot traffic: {:#?}\n{f}",
        slot_traffic(f)
    );
}

/// #7200: `Object.assign(t, …sources)` threads its accumulator through a bare
/// SSA register across every source's lowering AND across every
/// `js_object_assign_one` call.
///
/// The helper reads every own key of the source, so an accessor there runs
/// arbitrary user code *inside* the helper — the route #7198 accepted, having
/// declined "a helper's own allocation initiates a moving collection" on
/// evidence. `Expr::Object` roots its accumulator (#6951), and this arm must too.
///
/// The target here is a non-empty literal, so it takes the general lowering
/// (`js_object_assign_validate_target`, then one link per source). An EMPTY
/// literal target takes the fresh-target lowering of #14499, guarded by
/// `the_fresh_object_assign_target_is_born_after_its_first_source_and_rooted_across_the_rest`.
///
/// Negative control: drop the `with_rooted_accumulator` wrapper in the
/// `Expr::ObjectAssign` arm and the accumulator operand stops being a slot
/// load.
#[test]
fn the_object_assign_accumulator_is_rooted_across_each_source() {
    for (entry, source) in object_assign_entries() {
        // Two sources so the accumulator is provably live across a second
        // lowering as well as across the first helper call.
        let target = Expr::Object(vec![("k".to_string(), Expr::Number(1.0))]);
        let ir = object_assign_ir(target, &source, 2);
        let f = init_ir(&ir);
        assert_eq!(
            calls_to(f, "js_object_assign_fresh").len(),
            0,
            "a non-empty target literal is no fresh target:\n{f}"
        );
        let target = first_call_result(f, "js_object_assign_validate_target")
            .unwrap_or_else(|| panic!("the general lowering validates its target:\n{f}"));
        // The validated target is parked before the first source is lowered and
        // re-read for the first link.
        assert_rooted_across(
            f,
            &target,
            entry,
            "Object.assign's validated target across the first source",
        );
        assert_assign_links_reread_and_republished(f, entry, 2);
    }
}

/// #14499: `Object.assign({}, s1, s2, s3)` creates its empty target after
/// `s1` is evaluated (`js_object_assign_fresh(s1)`, born with room for
/// `s1`'s keys). The rooting contract of #7200 for this lowering:
///
/// - nothing is live across `s1`'s lowering (the target does not exist yet),
///   and `s1`'s value reaches `js_object_assign_fresh` with no call that can
///   collect in between; the callee roots it (a runtime handle) before it
///   allocates the target, and roots the target in `js_object_assign_one`
///   before anything that can run code or allocate;
/// - the fresh call's result is the accumulator: parked in a root before
///   `s2` is lowered, re-read for every later link, and republished after
///   each link, exactly as the general lowering's accumulator.
///
/// Negative controls: lower the target before `s1` and the first source is no longer the
/// fresh call's operand; drop the
/// `with_rooted_accumulator` wrapper and the links' accumulator stops being
/// a slot load.
#[test]
fn the_fresh_object_assign_target_is_born_after_its_first_source_and_rooted_across_the_rest() {
    for (entry, source) in object_assign_entries() {
        let ir = object_assign_ir(Expr::Object(Vec::new()), &source, 3);
        let f = init_ir(&ir);
        let fresh = calls_to(f, "js_object_assign_fresh");
        assert_eq!(
            fresh.len(),
            1,
            "an empty target literal is born by the fresh link:\n{f}"
        );
        assert!(
            calls_to(f, "js_object_assign_validate_target").is_empty(),
            "the fresh target is not lowered as an expression of its own:\n{f}"
        );
        assert_first_source_reaches_the_fresh_link_without_a_safepoint(f);
        let acc = first_call_result(f, "js_object_assign_fresh").expect("the fresh link's result");
        assert_rooted_across(
            f,
            &acc,
            entry,
            "the fresh Object.assign target across the second source",
        );
        assert_assign_links_reread_and_republished(f, entry, 2);
    }
}

/// #14499 with one source: `Object.assign({}, s)` is the fresh link alone.
/// No value is live across anything (the source reaches the fresh call
/// with no safepoint between, and its result is the expression's value).
#[test]
fn a_single_source_fresh_object_assign_holds_nothing_across_a_safepoint() {
    for (entry, source) in object_assign_entries() {
        let ir = object_assign_ir(Expr::Object(Vec::new()), &source, 1);
        let f = init_ir(&ir);
        assert_eq!(calls_to(f, "js_object_assign_fresh").len(), 1, "{f}");
        assert!(calls_to(f, entry).is_empty(), "{f}");
        assert_first_source_reaches_the_fresh_link_without_a_safepoint(f);
    }
}

/// The first source's value is produced by a call (its allocation) and
/// reaches `js_object_assign_fresh` in the same block with no call that can
/// collect between the producing call and the fresh call: it needs no root
/// of its own, because the callee roots it before it allocates.
fn assert_first_source_reaches_the_fresh_link_without_a_safepoint(f: &str) {
    let lines: Vec<&str> = f.lines().collect();
    let fresh_at = lines
        .iter()
        .position(|l| l.contains("@js_object_assign_fresh("))
        .expect("the fresh link");
    let operand = call_operands(f, "js_object_assign_fresh")
        .and_then(|ops| ops.into_iter().next())
        .unwrap_or_else(|| panic!("no operand of js_object_assign_fresh:\n{f}"));
    // Walk the operand's defs back (NaN-boxing `or`/`bitcast`) to the call
    // that produced it.
    let def_at = |reg: &str| {
        lines
            .iter()
            .position(|l| l.trim().starts_with(&format!("{reg} = ")))
    };
    let mut reg = operand.clone();
    let mut producer_at = None;
    for _ in 0..6 {
        let Some(at) = def_at(&reg) else { break };
        if line_may_collect(lines[at]) {
            producer_at = Some(at);
            break;
        }
        let Some(next) = lines[at]
            .split_once(" = ")
            .map(|(_, def)| def)
            .and_then(|def| {
                def.split(|c: char| !(c.is_alphanumeric() || c == '%' || c == '.' || c == '_'))
                    .find(|w| w.starts_with('%'))
            })
        else {
            break;
        };
        reg = next.to_string();
    }
    let producer_at = producer_at.unwrap_or_else(|| {
        panic!("the fresh link's operand {operand} is not the first source's own value:\n{f}")
    });
    assert!(producer_at < fresh_at, "{f}");
    let between = &lines[producer_at + 1..fresh_at];
    assert!(
        between
            .iter()
            .all(|l| !line_may_collect(l) && !(l.trim_end().ends_with(':') && !l.starts_with(' '))),
        "the first source's value ({operand}, made at line {producer_at}) must reach \
         js_object_assign_fresh (line {fresh_at}) with no call that can collect and no \
         block boundary in between: it is held in a register only:\n{}\n\n{f}",
        between.join("\n")
    );
}

/// #7201: a `PutValueSet` KEY must be re-derived below the value's evaluation.
///
/// The dynamic-key write IC lowers `k → v → t`. That ordering is what keeps the
/// TARGET safe — the pointer is materialized below everything that can collect
/// — but the same does not hold for the key: "a moved key merely misses by stale bits
/// (identity compare — false negatives only)" is true of the three way-compares and false
/// of everything below them: the miss falls through to `put.dynic.slow`, which
/// hands the same register to `js_put_value_set_dyn_ic`, which DEREFERENCES it
/// as a `StringHeader*`.
///
/// A string-literal key is a load of a `__perry_init_strings_*` handle global —
/// a registered root that evacuation REWRITES — so the register loaded above
/// the value names from-space. `this.viaBlock = churn()` inside a
/// `static { … }` block is the shipped shape.
///
/// Negative control: remove the `guard_store_operand`/`reread_store_operand` pair
/// from the `dyn_inline` arm of `Expr::PutValueSet` and the handle load stops
/// being re-emitted below the call.
#[test]
fn a_put_value_set_key_is_re_derived_below_the_value() {
    let module = module_with_init(
        "put_value_set_key.ts",
        vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 0,
                name: "o".to_string(),
                ty: perry_hir::types::Type::Any,
                init: Some(Expr::Object(Vec::new())),
                mutable: true,
            },
            Stmt::Expr(Expr::PutValueSet {
                target: Box::new(Expr::LocalGet(0)),
                key: Box::new(Expr::String("viaBlock".to_string())),
                // A call: the collection point. `Expr::Object` allocates, and
                // an allocation is a collection point in this model.
                value: Box::new(Expr::Object(Vec::new())),
                receiver: Box::new(Expr::LocalGet(0)),
                strict: true,
                element_offset: 0,
                byte_offset: 0,
                byte_end: 0,
            }),
        ],
    );
    let ir = String::from_utf8(compile_module(&module, entry_opts()).unwrap())
        .expect("LLVM IR should be UTF-8");
    let f = init_ir(&ir);

    let lines: Vec<&str> = f.lines().collect();
    let handle_load_idxs: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter(|(_, l)| l.contains("= load double, ptr @") && l.contains(".handle"))
        .map(|(i, _)| i)
        .collect();
    assert!(
        !handle_load_idxs.is_empty(),
        "expected a string-literal handle load for the key in:\n{f}"
    );
    // The key literal's handle must be loaded AFTER the value's allocation.
    // Before the fix there was exactly one such load and it sat above it.
    let alloc_idx = lines
        .iter()
        .position(|l| is_empty_object_allocation(l))
        .and_then(|first| {
            // the value's allocation is the SECOND `js_object_alloc` (the first
            // is the receiver `o`)
            lines
                .iter()
                .enumerate()
                .skip(first + 1)
                .find(|(_, l)| is_empty_object_allocation(l))
                .map(|(i, _)| i)
        })
        .unwrap_or_else(|| panic!("no value allocation in:\n{f}"));
    assert!(
        handle_load_idxs.iter().any(|i| *i > alloc_idx),
        "the key literal's handle global must be re-loaded BELOW the value's \
         allocation — a register loaded above it names from-space after an \
         evacuating minor, and the dyn-IC slow path dereferences it as a \
         StringHeader* (#7201/#7114). Handle loads at {handle_load_idxs:?}, \
         value allocation at {alloc_idx}:\n{f}"
    );
}

/// The negative half of #7202: a class that runs NO user code during
/// construction must emit no `this`-slot root at all.
///
/// The bind is gated on the same `construction_runs_user_code` predicate that
/// decides the instance needs a temp root — one predicate, one place. A class
/// with no constructor, no fields and no heritage has nothing in the window
/// that can collect, so the slot cannot go stale and the frame must not grow
/// for it.
///
/// Negative control: drop the `instance_root.is_some()` guard around the bind in
/// `lower_new_impl_inner` and this fails.
#[test]
fn a_collection_free_construction_emits_no_this_slot_root() {
    let _pin = NativeRootsPin::shadow();
    // `module_with_new` is the bare `Pair` class: no fields, no ctor, no
    // heritage — the exact shape `construction_runs_user_code` answers `false`
    // for.
    let ir = ir_for_new("new_inst_inert.ts", Vec::new());
    let f = init_ir(&ir);
    assert!(
        f.lines().any(class_allocation),
        "the fixture must actually construct something:\n{f}"
    );
    assert_no_temp_rooting(
        f,
        "#7192: an inert construction runs no user code, so it must emit no \
         instance temp root — the `this`-slot bind is gated on the same \
         predicate",
    );
    // Inline births carry their header image directly and need no mutable
    // class-key cache. The legacy allocator still needs that one cache bind.
    let key_cache_binds = usize::from(!f.contains("@perry_birth_class("));
    assert_eq!(
        f.matches("@js_shadow_slot_bind").count(),
        key_cache_binds,
        "an inert construction needs only the legacy class-key cache root \
         when that allocator is used; it must not grow the shadow frame for \
         a `this` slot that cannot go stale (#7202):\n{f}"
    );
}
