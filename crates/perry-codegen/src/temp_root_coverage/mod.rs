//! The #6951 temp-root emission contract, in the per-PR `cargo-test` gate
//! (#6988), asserted in a form both lowerings satisfy (#7503).
//!
//! # Why it moved here
//!
//! This contract used to live only in `tests/temp_root_argument_temporaries.rs`.
//! Integration suites under `crates/*/tests/*.rs` run nightly/at-tag, not
//! per-PR (#5960), so the assertions pinning the rooting emission contract were
//! CI-invisible on exactly the PRs most likely to break them — and the failure
//! mode is silent: a lowering that goes back to threading a value through an
//! SSA register produces correct output under the default configuration,
//! because the conservative native-stack scan pins it by accident, and diverges
//! only under `PERRY_CONSERVATIVE_STACK_SCAN=off` or an evacuating minor.
//!
//! #6983 declined the move because the assertions needed ~90 lines of
//! `entry_opts()` / `module_with_init()` harness and doing that for three tests
//! was not worth it. Doing it once for the family is, and #7653's
//! `native_root_coverage` had meanwhile established the shape: an in-crate
//! `#[cfg(test)]` module that compiles hand-built HIR with `emit_ir_only`.
//!
//! # What is asserted, and why not the old spelling
//!
//! Until #7487 the contract was three runtime calls and these tests asserted
//! the calls: `ir.contains("call i32 @js_gc_temp_root_push")`. #7487 re-lowered
//! temps onto pooled frame allocas, so those calls survive only on an FFI
//! fallback arm neither shipped lowering takes. Ten assertions in this family
//! failed and eight `!ir.contains(…)` negatives became true of every program in
//! the language — the contract had no working coverage in either direction
//! (#7503).
//!
//! Every assertion here goes through [`crate::testing::temp_slots`], which
//! names the VALUE: this producer's result went into a rooted slot, and this
//! consuming call read its operand back OUT of that slot. That is strictly
//! stronger than the call-existence check it replaces, and it is
//! lowering-independent — so each test runs **unpinned under both lowerings**
//! rather than picking one.

use crate::testing::temp_slots::{
    assert_no_temp_rooting, assert_rooted_across, first_call_result, slot_holding, slot_traffic,
    SlotEvent,
};
use crate::testing::NativeRootsPin;
use crate::{compile_module, AppMetadata, CompileOptions};
use perry_hir::{Expr, Module, ModuleInitKind, Stmt};

mod builtin_ctor;
mod call_callee;
mod dispatch_receiver;
mod operands;
mod set_receiver;

pub(crate) fn entry_opts() -> CompileOptions {
    CompileOptions {
        namespace_self_import: false,
        static_shape_ids: Vec::new(),
        program_layout_ordinals: Default::default(),
        program_class_shape_ids: Default::default(),
        program_facts: proven_console_facts(),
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
        imported_enums: Vec::new(),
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
        fp_contract_mode: crate::FpContractMode::Off,
        app_metadata: AppMetadata::default(),
        namespace_entries: Vec::new(),
        dynamic_import_path_to_prefix: std::collections::HashMap::new(),
        deferred_module_prefixes: Default::default(),
        module_init_deps: Vec::new(),
        module_deferred_init_deps: Vec::new(),
        module_deferred_readiness: Vec::new(),
        program_has_tla: false,
        program_may_register_loader_hooks: false,
        performance_now_is_clock: false,
        process_stdio_unlinked: false,
        module_graph_has_tla: false,
        is_dynamic_import_target: false,
        namespace_adopts_cjs_exports: false,
        debug_locations: false,
        module_source: None,
        debug_source_line_offset: 0,
    }
}

pub(crate) fn module_with_init(name: &str, init: Vec<Stmt>) -> Module {
    Module {
        native_class_image: None,
        native_module_facts: None,
        browser_code_type: None,
        native_script_completion_local: None,
        native_function_sources: std::collections::HashMap::new(),
        native_function_kinds: std::collections::HashMap::new(),
        byte_offset: 0,
        name: name.to_string(),
        imports: Vec::new(),
        requested_modules: Vec::new(),
        locally_redeclared_imports: Vec::new(),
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
        init,
        classic_for_lexical_bindings: std::collections::HashSet::new(),
        exported_native_instances: Vec::new(),
        exported_func_return_native_instances: Vec::new(),
        exported_objects: Vec::new(),
        exported_functions: Vec::new(),
        widgets: Vec::new(),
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
    }
}

/// The `main` body a module-init fixture compiles into.
pub(crate) fn main_ir_for(name: &str, init: Vec<Stmt>) -> String {
    main_ir_with(name, init, entry_opts())
}

/// [`main_ir_for`] for a lowering only `target` takes.
pub(crate) fn main_ir_for_target(name: &str, init: Vec<Stmt>, target: &str) -> String {
    let mut opts = entry_opts();
    opts.target = Some(target.to_string());
    main_ir_with(name, init, opts)
}

fn main_ir_with(name: &str, init: Vec<Stmt>, opts: CompileOptions) -> String {
    let bytes = compile_module(&module_with_init(name, init), opts)
        .unwrap_or_else(|e| panic!("codegen failed for {name}: {e}"));
    let ir = String::from_utf8(bytes).expect("LLVM IR should be UTF-8");
    crate::testing::root_slots::function_slice(&ir, "main").to_string()
}

/// Run `body` once under each shipped root lowering.
///
/// Every claim in this module is about the emission contract, not about how a
/// slot is spelled, so stating it once per lowering is the honest form. It also
/// means a a platform-rooting test and CI assert the same thing — the
/// divergence #7493 spent a week diagnosing.
pub(crate) fn under_both_lowerings(mut body: impl FnMut(&str)) {
    {
        let _pin = NativeRootsPin::native();
        body("native roots");
    }
    {
        let _pin = NativeRootsPin::shadow();
        body("shadow stack");
    }
}

/// The callee offset of the fixtures' console calls ([`console_log`]).
pub(crate) const PROVEN_CONSOLE_SITE: u32 = 7;

/// Facts that prove the console call at [`PROVEN_CONSOLE_SITE`] reads the
/// native member, so it binds the runtime's console intrinsic (an unproven
/// site reads `console.<m>` and calls it instead).
pub(crate) fn proven_console_facts() -> crate::ProgramFactsView {
    crate::ProgramFactsView {
        elision: std::sync::Arc::new(crate::ElisionFacts {
            native_member_calls: [PROVEN_CONSOLE_SITE].into_iter().collect(),
            ..Default::default()
        }),
        ..Default::default()
    }
}

/// `console.log(a, b, …)` — the shape in the #6951 repro, at a site the
/// facts prove native ([`proven_console_facts`]).
pub(crate) fn console_log(args: Vec<Expr>) -> Stmt {
    Stmt::Expr(Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::PropertyGet {
            byte_end: 0,
            object: Box::new(Expr::GlobalGet(0)),
            property: "log".to_string(),
            byte_offset: PROVEN_CONSOLE_SITE,
        }),
        args,
        type_args: Vec::new(),
        byte_offset: PROVEN_CONSOLE_SITE,
        callee_text: None,
    })
}

/// An allocating argument: an object literal is a collection point, which is
/// all `expr_may_trigger_gc` needs to see.
pub(crate) fn allocating() -> Expr {
    Expr::Object(Vec::new())
}

// ---------------------------------------------------------------------------
// The argument accumulator (#6951, #6972)
// ---------------------------------------------------------------------------

/// The argument accumulator of a variadic call must live in a rooted slot, and
/// every use of it must be re-read from that slot.
///
/// Pre-fix the sequence was `js_array_alloc` → N × `js_array_push_f64` with the
/// accumulator threaded through an SSA register across each argument's
/// evaluation. That register held the ONLY reference to everything pushed so
/// far, so an allocating later argument swept the half-built array and the next
/// push landed in recycled memory — `console.log("label", churn())` lost its
/// label with no crash and no diagnostic.
///
/// Sabotage: `testing::temp_slots`'s own
/// `an_unrooted_accumulator_is_caught` / `rooted_but_not_re_read_is_caught`
/// plant both halves of the pre-fix shape and confirm this assertion rejects
/// them. Removing the store-back at the emission site fails the write-back
/// clause below in this test directly.
#[test]
fn console_argument_accumulator_is_rooted_re_read_and_written_back() {
    under_both_lowerings(|lowering| {
        let ir = main_ir_for(
            "console_accumulator.ts",
            vec![console_log(vec![
                Expr::String("label".to_string()),
                allocating(),
            ])],
        );

        let alloc = first_call_result(&ir, "js_array_alloc")
            .unwrap_or_else(|| panic!("{lowering}: no argument array was allocated:\n{ir}"));
        assert_rooted_across(&ir, &alloc, "js_array_push_f64", lowering);

        // `js_array_push_f64` may REALLOCATE, so the returned pointer has to go
        // back into the slot — otherwise the root protects the old buffer and
        // the consuming call reads a freed one. This is the clause the FFI
        // spelling expressed as `js_array_push_f64_temp_rooted`.
        let slot = slot_holding(&ir, &alloc).expect("assert_rooted_across just found it");
        let push = first_call_result(&ir, "js_array_push_f64")
            .unwrap_or_else(|| panic!("{lowering}: no push:\n{ir}"));
        // Through `slot_holding`, not an exact register compare: the store-back
        // is allowed the same one boxing step every other clause here tolerates,
        // so an exact match would fail on a lowering that boxes the push result
        // while the contract still holds (#7675 review).
        assert_eq!(
            slot_holding(&ir, &push).as_deref(),
            Some(slot.as_str()),
            "{lowering}: the reallocated array {push} must be written BACK into \
             {slot}; rooting only the pre-push pointer protects the wrong \
             allocation (#6951):\n{ir}"
        );

        // …and the consumer reads the slot, not any push's register.
        assert_rooted_across(&ir, &push, "js_console_log_spread", lowering);

        // Released after the consuming call returns, not before.
        let events = &slot_traffic(&ir)[&slot];
        let consume = ir
            .lines()
            .position(|line| line.contains("@js_console_log_spread("))
            .expect("the consumer was just asserted about");
        assert!(
            events
                .iter()
                .any(|e| matches!(e, SlotEvent::Clear { line } if *line > consume)),
            "{lowering}: the temp root must be released AFTER the consumer runs \
             (#6951):\n{ir}"
        );
    });
}

/// The gate: rooting is emitted only when something that follows can collect.
///
/// An array literal of plain literals has no allocation between its elements'
/// evaluation and the array's construction, so it must emit exactly the IR it
/// emitted before #6951 — no slot traffic, no cost.
///
/// This is one of the eight negatives that #7503 found VACUOUS: it asserted
/// `!ir.contains("call i32 @js_gc_temp_root_push")`, which since #7487 holds
/// for every program in the language. Its non-vacuity is now proved by its own
/// twin below, which must go the other way.
#[test]
fn a_non_allocating_element_list_pays_for_no_temp_root() {
    under_both_lowerings(|lowering| {
        let ir = main_ir_for(
            "array_literal_no_gc.ts",
            vec![Stmt::Expr(Expr::Array(
                vec![
                    Expr::String("a".to_string()),
                    Expr::String("b".to_string()),
                    Expr::Number(1.0),
                ],
                None,
            ))],
        );
        assert_no_temp_rooting(&ir, lowering);
    });
}

/// …and it IS emitted when an earlier element is a heap value and a later one
/// allocates: that value sits in an SSA register across the allocation, which
/// is not a root.
///
/// Structurally identical to the test above but for one element's kind, so the
/// pair is a differential: a compiler that roots nothing fails here, and one
/// that roots everything fails there.
#[test]
fn an_array_literal_roots_elements_before_an_allocating_element() {
    under_both_lowerings(|lowering| {
        let ir = main_ir_for(
            "array_literal_gc.ts",
            // Element 0 is itself a heap value (a literal would be skipped: it
            // loads from a module global that is already a registered GC root).
            vec![Stmt::Expr(Expr::Array(
                vec![allocating(), allocating()],
                None,
            ))],
        );
        assert!(
            !crate::testing::temp_slots::temp_root_slots(&ir).is_empty(),
            "{lowering}: an array literal with an allocating later element must \
             root the heap elements already evaluated (#6951):\n{ir}"
        );
    });
}

// ---------------------------------------------------------------------------
// The unproven console call (#GCWMC)
// ---------------------------------------------------------------------------

/// A console call the facts do NOT prove native: same callee shape as
/// [`console_log`], at an offset `proven_console_facts` does not list, so it
/// lowers through `builtin_proto::emit_namespace_generic_call` (read
/// `globalThis.console`, read its member, call it).
fn unproven_console_log(args: Vec<Expr>) -> Stmt {
    const UNPROVEN_CONSOLE_SITE: u32 = PROVEN_CONSOLE_SITE + 2;
    Stmt::Expr(Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::PropertyGet {
            byte_end: 0,
            object: Box::new(Expr::GlobalGet(0)),
            property: "log".to_string(),
            byte_offset: UNPROVEN_CONSOLE_SITE,
        }),
        args,
        type_args: Vec::new(),
        byte_offset: UNPROVEN_CONSOLE_SITE,
        callee_text: None,
    })
}

/// The namespace value and the member read from it are live across every
/// argument of an unproven console call: both must sit in rooted slots, and
/// `js_method_call_value` must read its callee and `this` back out of them.
///
/// Pre-fix both were `double` SSA registers (not statepoint roots) from the
/// member read to the call, so a moving minor inside an allocating argument
/// left the call naming the from-space `console.log` closure: SIGSEGV in
/// `js_method_call_value` (test_gap_gc_worker_message_clone_rooting on the
/// loop_polls arm). Sabotage: lowering the arguments with the SSA callee and
/// namespace fails both `assert_rooted_across` clauses below.
#[test]
fn an_unproven_console_call_roots_its_namespace_and_callee_across_the_arguments() {
    under_both_lowerings(|lowering| {
        let ir = main_ir_for(
            "console_unproven.ts",
            vec![unproven_console_log(vec![
                Expr::String("label".to_string()),
                allocating(),
            ])],
        );
        let ns = first_call_result(&ir, "js_builtin_namespace_value")
            .unwrap_or_else(|| panic!("{lowering}: the site did not read the namespace:\n{ir}"));
        let callee = first_call_result(&ir, "js_builtin_namespace_member")
            .unwrap_or_else(|| panic!("{lowering}: the site did not read the member:\n{ir}"));
        assert_rooted_across(&ir, &ns, "js_builtin_namespace_member", lowering);
        assert_rooted_across(&ir, &callee, "js_method_call_value", lowering);
        assert_rooted_across(&ir, &ns, "js_method_call_value", lowering);
    });
}

/// …and the callee pays for no slot when no argument can collect: the
/// differential twin of the test above (only the arguments' kind differs).
#[test]
fn an_unproven_console_call_with_inert_arguments_roots_no_callee() {
    under_both_lowerings(|lowering| {
        let ir = main_ir_for(
            "console_unproven_inert.ts",
            vec![unproven_console_log(vec![
                Expr::String("label".to_string()),
                Expr::Number(1.0),
            ])],
        );
        let callee = first_call_result(&ir, "js_builtin_namespace_member")
            .unwrap_or_else(|| panic!("{lowering}: the site did not read the member:\n{ir}"));
        assert!(
            slot_holding(&ir, &callee).is_none(),
            "{lowering}: no argument can collect, so the callee {callee} needs no \
             rooted slot:\n{ir}"
        );
    });
}
