//! #7622 — the same HIR module must emit byte-identical LLVM IR every time.
//!
//! Two emission sites read their order straight out of a `std::collections`
//! hash map. Rust's default hasher is seeded per `RandomState`, so the order
//! was a fresh permutation on every compile: the same source, compiled twice by
//! the same `perry` binary, produced different `.ll`.
//!
//! * **Function-name registration** (`codegen/artifacts.rs`). Every inline
//!   closure carrying a HIR display name mints a rodata constant through
//!   `add_string_constant` — whose `@.str.N` counter numbers in first-use order
//!   — and appends one relative descriptor to the function-name batch table.
//!   Iterating `hir.closure_display_names` permuted both. (#7038 fixed the
//!   identical defect in the `closure_source_text` loop directly below it and
//!   left this one standing.)
//! * **The dynamic method-dispatch tower**
//!   (`lower_call/property_get/dynamic_dispatch.rs`). Every class implementing
//!   the called property becomes one `icmp`-guarded case block; iterating
//!   `ctx.class_ids` permuted the arms, so consecutive call sites named
//!   different `perry_method_*` callees run to run.
//!
//! That is not cosmetic. It defeats the byte-level IR A/B that the #7615
//! rooting-migration slices offer as their correctness evidence (three of nine
//! apparent diffs in #7620 were this, not the change), and the `.perry-cache`
//! object cache keys on a DETERMINISTIC fingerprint — so a cache hit and a
//! rebuild can legitimately hold different bytes for the same inputs.
//!
//! ## Why these tests are not vacuous
//!
//! Each case builds its `Module` FRESH for every compile. That matters: the
//! offending maps live in the HIR, so compiling one long-lived `Module` twice
//! would iterate the very same `RandomState` twice and pass no matter what.
//! `N = 16` entries makes a chance-ordered agreement a 1-in-16! event.
//!
//! Each case also asserts its subject was LIVE before it judges order — the
//! registration count, and the tower arm count. A fixture that stopped emitting
//! the construct under test would otherwise go green having proven nothing.
//!
//! Sabotage-verified: reverting either sort in isolation turns exactly that
//! shape's `…_are_emitted_in_…_order` and `…_is_run_to_run_deterministic`
//! tests red, and leaves the other shape's green.
//!
//! ## What is NOT covered here, and why
//!
//! The same commit sorts two further hash-order reads that this file does not
//! test, because no fixture was found that makes them emit anything:
//!
//! * the **virtual-override tower** (`vdispatch.*`, the sibling of the tower
//!   above, in the same file, over the same map). `vdispatch` blocks appear in
//!   ZERO of 41 sampled program cases — every receiver-typed call
//!   measured is claimed first by `method_override.rs`'s `method_direct` shape
//!   guard. A green test over a fixture that emits no arms would assert
//!   nothing, which is worse than no test, so there is none.
//! * `method_registry.rs`'s `class_table` walk, whose `insert` (last wins) and
//!   `entry().or_insert_with` (first wins) tie-breaks only diverge when two
//!   distinct `&Class` contend for one registry key.
//!
//! Both are mechanical siblings of the defects that ARE covered — and #7622
//! exists precisely because #7038 fixed one such loop and left its neighbour —
//! so they are sorted, and labelled untested rather than left implied.

use crate::{AppMetadata, CompileOptions, compile_module};
use perry_hir::types::Type;
use perry_hir::{Class, Expr, Function, Module, ModuleInitKind, Param, Stmt};

/// Enough entries that an accidentally-sorted hash order is not a plausible
/// explanation for a green run.
const N: u32 = 16;

fn ir_opts() -> CompileOptions {
    CompileOptions {
        namespace_self_import: false,
        static_shape_ids: Vec::new(),
        program_layout_ordinals: Default::default(),
        program_class_shape_ids: Default::default(),
        program_facts: Default::default(),
        program_layouts: Default::default(),
        gc_effects: Default::default(),
        target: None,
        is_entry_module: false,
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

fn empty_module(name: &str) -> Module {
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
        gen_param_prologue_len: std::collections::HashMap::new(),
        class_family_syntax: None,
    }
}

fn ir(module: &Module) -> String {
    String::from_utf8(compile_module(module, ir_opts()).expect("codegen should succeed"))
        .expect("LLVM IR should be UTF-8")
}

/// [`ir`] with the static prototype shapes a whole-program compile assigns:
/// a class-dispatch case is compiled only for a class whose prototype chain
/// those shapes name.
fn ir_static(module: &Module) -> String {
    let mut opts = ir_opts();
    let births = crate::module_birth_shapes(module, opts.clone()).expect("birth shapes");
    opts.static_shape_ids = crate::assign_static_shape_ids(births.iter().map(|b| &b.shape))
        .into_iter()
        .collect();
    String::from_utf8(compile_module(module, opts).expect("codegen should succeed"))
        .expect("LLVM IR should be UTF-8")
}

fn ir_for_output_type(module: &Module, output_type: &str) -> String {
    ir_for_image(module, output_type, false)
}

fn ir_for_image(module: &Module, output_type: &str, unloadable_image: bool) -> String {
    let mut opts = ir_opts();
    opts.output_type = output_type.to_string();
    opts.unloadable_image = unloadable_image;
    String::from_utf8(compile_module(module, opts).expect("codegen should succeed"))
        .expect("LLVM IR should be UTF-8")
}

// ---------------------------------------------------------------------------
// Shape 1: function-name descriptor table / `@.str.N`
// ---------------------------------------------------------------------------

/// `let _fK = () => {}` for `K` in `0..N`, each carrying a HIR display name.
///
/// The `_` prefix is load-bearing: the top-level `let`-bound arm of the
/// display-name collection skips underscore names outright, so every entry
/// falls through to the arm that reads `hir.closure_display_names` — the one
/// under test.
fn closure_display_module() -> Module {
    let mut m = empty_module("emission_order_names.ts");
    for k in 0..N {
        let func_id = 100 + k;
        m.init.push(Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: 900 + k,
            name: format!("_f{:02}", k),
            ty: Type::Any,
            mutable: false,
            init: Some(Expr::Closure {
                type_params: Vec::new(),
                byte_offset: 0,
                func_id,
                params: Vec::new(),
                return_type: Type::Void,
                body: Vec::new(),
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
        m.closure_display_names
            .insert(func_id, format!("name{:02}", k));
    }
    m
}

/// The display-name index of every closure's metadata record
/// (`crate::fn_record`), in emission order (the order of the owner's ordinals).
/// A closure's symbol ends with its display name; the fixture's indices rise
/// with its FuncIds.
fn registered_closure_ids(ir: &str) -> Vec<u32> {
    ir.lines()
        .filter(|line| line.starts_with("@perry_closure_") && line.contains("$fnrec = "))
        .flat_map(|line| line.split("ptrtoint (ptr @perry_closure_").skip(1).take(1))
        .filter_map(|entry| {
            let symbol = entry.split(" to i64)").next()?;
            symbol
                .strip_suffix("$info")?
                .rsplit("..name")
                .next()?
                .parse::<u32>()
                .ok()
        })
        .collect()
}

#[test]
fn closure_display_names_are_emitted_in_func_id_order() {
    // `$fnrec` has this plain spelling only on ELF.
    let mut opts = ir_opts();
    opts.target = Some("x86_64-unknown-linux-gnu".to_string());
    let llvm = String::from_utf8(compile_module(&closure_display_module(), opts).unwrap()).unwrap();
    let ids = registered_closure_ids(&llvm);
    // Liveness: the construct under test was actually emitted.
    assert_eq!(
        ids.len(),
        N as usize,
        "expected one function-name descriptor per closure display name; \
         the fixture stopped exercising the emission path"
    );
    let mut sorted = ids.clone();
    sorted.sort_unstable();
    assert_eq!(
        ids, sorted,
        "function-name descriptors must be emitted in FuncId order, not \
         `hir.closure_display_names` hash order (#7622)"
    );
}

#[test]
fn closure_display_name_emission_is_run_to_run_deterministic() {
    // A FRESH module per compile — same content, a different `RandomState` for
    // its `closure_display_names` map. Reusing one module would re-iterate the
    // same map and pass unconditionally.
    let first = ir(&closure_display_module());
    let second = ir(&closure_display_module());
    assert!(
        first.contains("call void @js_register_function_metadata("),
        "liveness: fixture emitted no function-name registrations"
    );
    assert_eq!(
        first, second,
        "two compiles of the same module must emit byte-identical IR (#7622)"
    );
}

// ---------------------------------------------------------------------------
// Shape 2: the class-id dispatch tower
// ---------------------------------------------------------------------------

fn method_fn(id: u32, name: &str) -> Function {
    Function {
        byte_offset: 0,
        id,
        name: name.to_string(),
        type_params: Vec::new(),
        params: Vec::new(),
        return_type: Type::Number,
        body: vec![Stmt::Return(Some(Expr::Number(1.0)), 0)],
        is_async: false,
        is_generator: false,
        is_strict: true,
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
        is_exported: false,
        captures: Vec::new(),
        decorators: Vec::new(),
    }
}

fn plain_class(id: u32, name: &str, method: Function) -> Class {
    Class {
        id,
        name: name.to_string(),
        type_params: Vec::new(),
        extends: None,
        extends_name: None,
        native_extends: None,
        extends_expr: None,
        heritage_lexically_shadowed: false,
        fields: Vec::new(),
        constructor: None,
        methods: vec![method],
        getters: Vec::new(),
        setters: Vec::new(),
        static_accessor_names: Vec::new(),
        static_accessor_fn_ids: Vec::new(),
        static_fields: Vec::new(),
        static_methods: Vec::new(),
        computed_members: Vec::new(),
        decorators: Vec::new(),
        is_exported: false,
        aliases: Vec::new(),
        is_nested: false,
        decl_stmt: None,
        alloc_width_hint: 0,
        specialized_from: None,
    }
}

/// `N` classes that all declare `m()`, plus `function callm(o: any) { o.m(); }`.
///
/// `o` is an `any`-typed parameter, so `receiver_class_name` cannot name a
/// class and the call lowers through the dynamic-dispatch tower — one
/// `icmp`-guarded case per implementing class.
///
/// Class ids run OPPOSITE to class names on purpose: `C00` gets id `N`, `C15`
/// gets id 1. The emission order under test is by class id, and with ids
/// assigned in name order the two are indistinguishable — a sort keyed on the
/// class NAME would satisfy the assertion just as well, so the test would not
/// pin the property it claims. Reversed, only a class-id sort produces the
/// expected sequence.
fn dispatch_tower_module() -> Module {
    let mut m = empty_module("emission_order_tower.ts");
    for k in 0..N {
        m.classes.push(plain_class(
            N - k,
            &format!("C{:02}", k),
            method_fn(200 + k, "m"),
        ));
    }
    m.functions.push(Function {
        byte_offset: 0,
        id: 700,
        name: "callm".to_string(),
        type_params: Vec::new(),
        params: vec![Param {
            byte_offset: 0,
            id: 701,
            name: "o".to_string(),
            ty: Type::Any,
            default: None,
            decorators: Vec::new(),
            is_rest: false,
            optional: false,
            arguments_object: None,
        }],
        return_type: Type::Void,
        body: vec![Stmt::Expr(Expr::Call {
            byte_end: 0,
            callee: Box::new(Expr::PropertyGet {
                byte_end: 0,
                object: Box::new(Expr::LocalGet(701)),
                property: "m".to_string(),
                byte_offset: 0,
            }),
            args: Vec::new(),
            type_args: Vec::new(),
            byte_offset: 0,
            callee_text: None,
        })],
        is_async: false,
        is_generator: false,
        is_strict: true,
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
        is_exported: false,
        captures: Vec::new(),
        decorators: Vec::new(),
    });
    m
}

/// The class name of every `call … @perry_method_*__m(...)` inside the body of
/// `callm` — i.e. the dispatch tower's arm order.
///
/// Scoped to that one function on purpose. Codegen also emits a per-class
/// closure-call wrapper (`artifacts.rs`, one `call @perry_method_…__m` each),
/// and those walk the `hir.classes` Vec, so they are already ordered and would
/// mask the tower's order if folded into the same list.
fn tower_arm_classes(ir: &str) -> Vec<String> {
    let mut in_callm = false;
    let mut out = Vec::new();
    for l in ir.lines() {
        if l.starts_with("define ") {
            in_callm = l.contains("callm");
            continue;
        }
        if !in_callm || !l.contains("call") || !l.contains("@perry_method_") {
            continue;
        }
        let Some(at) = l.find("@perry_method_") else {
            continue;
        };
        let rest = &l[at..];
        let Some(end) = rest.find('(') else { continue };
        // `@perry_method_<modprefix>__<Class>__m`
        let Some(class) = rest[..end]
            .strip_suffix("__m")
            .and_then(|s| s.rsplit("__").next())
        else {
            continue;
        };
        if class.starts_with('C') {
            out.push(class.to_string());
        }
    }
    out
}

#[test]
fn dispatch_tower_arms_are_emitted_in_class_id_order() {
    let arms = tower_arm_classes(&ir_static(&dispatch_tower_module()));
    // Liveness: the tower was actually emitted, with one arm per class. Without
    // this the test would pass on a fixture that stopped producing a tower at
    // all (e.g. if the receiver ever became statically typed).
    assert_eq!(
        arms.len(),
        N as usize,
        "expected one dispatch-tower arm per implementing class, got {:?}",
        arms
    );
    // Spelled out rather than derived by sorting `arms` itself: `C{:02}` runs
    // opposite to the class ids, so this sequence is satisfied ONLY by a
    // class-id ordering. A name-keyed sort — or `arms.sort()` compared against
    // itself — would accept the reverse and prove nothing.
    let expected: Vec<String> = (0..N).rev().map(|k| format!("C{:02}", k)).collect();
    assert_eq!(
        arms, expected,
        "dispatch-tower arms must be emitted in class-id order, not \
         `ctx.class_ids` hash order (#7622)"
    );
}

#[test]
fn dispatch_tower_emission_is_run_to_run_deterministic() {
    let first = ir(&dispatch_tower_module());
    let second = ir(&dispatch_tower_module());
    assert!(
        first.contains("@perry_method_"),
        "liveness: fixture emitted no class methods"
    );
    assert_eq!(
        first, second,
        "two compiles of the same module must emit byte-identical IR (#7622)"
    );
}

/// A compile's output depends only on its own inputs. Compiles of different
/// output kinds (executable, dylib, executable with ConstFn shapes disabled)
/// run concurrently and each must still equal its serial reference. Before
/// the ConstFn knob and the TLS model became per-compile facts, a compile
/// read them from process-wide state another test was flipping, and a body
/// info's `FN_PERMANENT_IMAGE` bit (bit 12 of the flags word) flipped about
/// once in two thousand suite runs.
#[test]
fn concurrent_compiles_of_different_output_kinds_are_deterministic() {
    let kinds: [(&str, bool); 3] = [
        ("executable", false),
        ("dylib", false),
        ("executable", true),
    ];
    let compile = |(output, constfn_off): (&str, bool)| {
        let mut opts = ir_opts();
        opts.target = Some("x86_64-unknown-linux-gnu".to_string());
        opts.output_type = output.to_string();
        opts.disable_constfn_shapes = constfn_off;
        String::from_utf8(compile_module(&dispatch_tower_module(), opts).expect("codegen"))
            .expect("LLVM IR should be UTF-8")
    };
    let reference: Vec<String> = kinds.iter().map(|k| compile(*k)).collect();
    // Liveness: the kinds must really emit different IR, or a mixed-up
    // result could never be observed.
    let permanent_infos = |ir: &str| {
        ir.lines()
            .filter(|line| line.contains("$info = "))
            .filter_map(|line| {
                line.split("{ ptr @")
                    .nth(1)?
                    .split(", i32 ")
                    .nth(1)?
                    .split(',')
                    .next()?
                    .parse::<u32>()
                    .ok()
            })
            .filter(|flags| flags & crate::runtime_abi::FN_PERMANENT_IMAGE != 0)
            .count()
    };
    assert!(
        permanent_infos(&reference[0]) > 0,
        "an executable marks permanent bodies"
    );
    assert_eq!(
        permanent_infos(&reference[1]),
        0,
        "a dylib marks no permanent body"
    );
    assert_eq!(
        permanent_infos(&reference[2]),
        0,
        "disabled ConstFn marks no permanent body"
    );
    std::thread::scope(|scope| {
        let handles: Vec<_> = kinds
            .iter()
            .enumerate()
            .map(|(i, kind)| {
                let reference = &reference[i];
                scope.spawn(move || {
                    for round in 0..24 {
                        assert!(
                            compile(*kind) == *reference,
                            "{kind:?} round {round}: a concurrent compile of another \
                             output kind changed this compile's IR"
                        );
                    }
                })
            })
            .collect();
        for handle in handles {
            handle.join().expect("compile thread");
        }
    });
}

/// #9188 follow-up: the borrowing (`_static`) registration spelling lends the
/// registry a `@.str.N` constant in THIS image's rodata, and neither registry
/// has an unregister path. That is sound only while the image stays mapped.
///
/// An executable qualifies, and so does a staticlib: its host links it into
/// the host's own image, which stays mapped. A `dylib` does not: perry
/// compiles TypeScript to a plugin (`codegen/entry.rs` emits its
/// `perry_plugin_abi_version` / `plugin_activate` shim) and
/// `perry_plugin_unload` ends in `dlclose`, which unmaps that rodata
/// underneath the borrowed entries — after which the next `fn.name` /
/// `fn.toString()` / stack frame that resolved one would read unmapped
/// memory, or, since the registries are address-keyed, whatever image was
/// later mapped over the same range. A staticlib whose host can be unloaded
/// says so with `--unloadable-image` and copies like a dylib.
///
/// So the spelling must follow the image's lifetime, in BOTH directions:
/// losing the permanent `_static` silently restores the startup copy of every
/// name and source (MEM1: ~17.6 MB in a large staticlib app), and losing the
/// unloadable copy reintroduces the use-after-free.
#[test]
fn registration_spelling_follows_image_lifetime() {
    let module = closure_display_module();

    for permanent in ["executable", "staticlib"] {
        let ir = ir_for_output_type(&module, permanent);
        let calls: Vec<_> = ir
            .lines()
            .filter(|line| line.contains("call void @js_register_function_metadata("))
            .collect();
        assert_eq!(calls.len(), 1, "one owner per image");
        assert!(
            calls[0].contains(", i32 1)"),
            "{permanent} outlives its own registry and must keep the borrow"
        );
    }
    for (output, unloadable_flag) in [("dylib", false), ("staticlib", true)] {
        let ir = ir_for_image(&module, output, unloadable_flag);
        let unloadable = if unloadable_flag {
            "unloadable staticlib"
        } else {
            output
        };
        let calls: Vec<_> = ir
            .lines()
            .filter(|line| line.contains("call void @js_register_function_metadata("))
            .collect();
        assert_eq!(calls.len(), 1, "one owner per image");
        assert!(
            calls[0].contains(", i32 0)"),
            "{unloadable} must copy at the owner boundary"
        );
        assert!(!ir.contains("@js_register_function_name"));
        assert!(!ir.contains("@js_register_function_source"));
    }
}

/// Exercise the real string-pool emitter, including class/method source,
/// nonzero UTF-8 byte offsets, explicit lengths, registration order and both
/// lifetime contracts. The padding crosses the production matcher's threshold.
#[test]
fn retained_source_ranges_preserve_registrations_and_ownership() {
    let inner = "function inner() { return 1; }";
    let method = "m() { return 1; }";
    let class = format!("class C {{ {method} }}");
    let outer = format!(
        "function outer() {{ /*__retained_source_parent__{}\0*/ {inner} {class} }}",
        "世界".repeat(700)
    );
    let make_module = || {
        let mut module = empty_module("retained_source_ranges.ts");
        module.functions.push(method_fn(100, "outer"));
        module.functions.push(method_fn(101, "inner"));
        module
            .classes
            .push(plain_class(3, "C", method_fn(200, "m")));
        for (id, source, flag) in [
            (100, outer.as_str(), true),
            (101, inner, false),
            (200, method, false),
        ] {
            module.closure_source_text.insert(
                id,
                perry_hir::FunctionSourceMetadata {
                    source_span: None,
                    text: source.into(),
                    is_non_strict_ordinary: flag,
                },
            );
        }
        module.class_source_text.insert(3, class.clone().into());
        module
    };
    for (output_type, unloadable) in [
        ("executable", false),
        ("dylib", false),
        ("staticlib", false),
        ("staticlib", true),
    ] {
        let permanent = output_type != "dylib" && !unloadable;
        let emitted = ir_for_image(&make_module(), output_type, unloadable);
        assert_eq!(
            emitted,
            ir_for_image(&make_module(), output_type, unloadable),
            "deterministic source globals and registrations"
        );
        let source_globals: Vec<_> = emitted
            .lines()
            .filter(|line| line.starts_with('@') && line.contains(".perry.retained_source ="))
            .collect();
        assert_eq!(
            source_globals.len(),
            1,
            "legacy raw text must share one physical module blob"
        );
        assert!(
            source_globals[0].contains("perry_src"),
            "retained text must live outside the ordinary literal section"
        );
        let base = source_globals[0].split_whitespace().next().unwrap();
        let raw_blob = if permanent {
            format!("{inner}{method}{class}")
        } else {
            outer.clone()
        };
        assert!(!emitted.contains("@js_register_function_source"));
        let owner = emitted
            .lines()
            .find(|line| line.contains("call void @js_register_function_metadata("))
            .unwrap();
        assert!(owner.contains(if permanent { ", i32 1)" } else { ", i32 0)" }));
        for (symbol, source) in [
            (
                "__perry_wrap_perry_fn_retained_source_ranges_ts__outer$info",
                outer.as_str(),
            ),
            (
                "__perry_wrap_perry_fn_retained_source_ranges_ts__inner$info",
                inner,
            ),
            ("perry_method_retained_source_ranges_ts__C__m$info", method),
        ] {
            let info = emitted
                .lines()
                .find(|line| {
                    line.split_once(" = ")
                        .is_some_and(|(lhs, _)| lhs.strip_prefix('@') == Some(symbol))
                })
                .expect("every source including raw methods owns an info");
            assert!(info.contains("ptrtoint"), "relative source: {info}");
            assert!(
                info.contains(&format!("ptr null, i32 {}, i16", source.len())),
                "source length: {info}"
            );
            assert!(
                info.contains("{ ptr, i32, i32 } { ptr @__perry_function_metadata_"),
                "explicit owner and ordinal: {info}"
            );
            let source_pool =
                if permanent && source.len() > perry_abi::RETAINED_SOURCE_RAW_MAX_BYTES {
                    ".perry.retained_source.deflate"
                } else {
                    ".perry.retained_source"
                };
            assert!(info.contains(source_pool), "source pool: {info}");
            if source_pool.ends_with("deflate") {
                continue;
            }
            let source_offset = raw_blob.find(source).unwrap();
            let pointer = format!("{base}${}", symbol.strip_suffix("$info").unwrap());
            assert!(
                info.contains(&format!("ptr {pointer} to i64")),
                "range symbol: {info}"
            );
            assert!(
                emitted.contains(&format!(
                    "{pointer} = private alias [0 x i8], getelementptr (i8, ptr {base}, i64 {source_offset})\n"
                )),
                "range offset of {symbol}"
            );
        }
        // #11501: class source follows the same output-kind spelling as
        // function source — borrowed by a permanent image, copied by one
        // `dlclose` can unmap.
        let class_register = if permanent {
            "js_register_class_source_static"
        } else {
            "js_register_class_source"
        };
        let class_calls: Vec<_> = emitted
            .lines()
            .filter(|line| line.contains("call void @js_register_class_source"))
            .collect();
        assert_eq!(class_calls.len(), 1);
        assert!(
            class_calls[0].contains(&format!("@{class_register}(")),
            "{output_type} (unloadable: {unloadable}) registered class source with the wrong ownership \
             contract: {}",
            class_calls[0]
        );
        let class_offset = raw_blob.find(class.as_str()).unwrap();
        let class_pointer = format!("{base}$class.3");
        assert!(
            emitted.contains(&format!(
                "{class_pointer} = private alias [0 x i8], getelementptr (i8, ptr {base}, i64 {class_offset})\n"
            )),
            "class registration must name the retained source slice"
        );
        assert!(
            class_calls[0].contains(&format!(
                "(i32 3, ptr {}, i32 {})",
                class_pointer,
                class.len()
            )),
            "class source range/length changed: {}",
            class_calls[0]
        );
    }
}

/// The raw cutoff is on a function's own source length: 512 bytes stay raw,
/// 513 go to the frames, and in a debug build (a process of its own: the level
/// is read from the environment) nothing does.
#[test]
fn retained_source_raw_cutoff_is_the_functions_own_length() {
    const CHILD: &str = "PERRY_TEST_DEBUG_SOURCE_CHILD";
    let debug = std::env::var_os(CHILD).is_some();
    if !debug {
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "retained_source_raw_cutoff_is_the_functions_own_length",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .env("PERRY_LL_OPT_LEVEL", "0")
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&child.stdout);
        assert!(
            child.status.success() && text.contains("1 passed"),
            "{text}{}",
            String::from_utf8_lossy(&child.stderr)
        );
    }
    let pad = |n: usize| format!("function f() {{ /*{}*/ }}", "x".repeat(n - 21));
    let (short, long) = (
        pad(perry_abi::RETAINED_SOURCE_RAW_MAX_BYTES),
        pad(perry_abi::RETAINED_SOURCE_RAW_MAX_BYTES + 1),
    );
    assert_eq!((short.len(), long.len()), (512, 513));
    let mut module = empty_module("retained_source_cutoff.ts");
    module.functions.push(method_fn(100, "short"));
    module.functions.push(method_fn(101, "long"));
    for (id, source) in [(100, short.as_str()), (101, long.as_str())] {
        module.closure_source_text.insert(
            id,
            perry_hir::FunctionSourceMetadata {
                source_span: None,
                text: source.into(),
                is_non_strict_ordinary: false,
            },
        );
    }
    let emitted = ir_for_output_type(&module, "executable");
    let info = |symbol: &str| {
        emitted
            .lines()
            .find(|line| {
                line.split_once(" = ")
                    .is_some_and(|(lhs, _)| lhs.ends_with(symbol))
            })
            .expect("info definition")
            .to_owned()
    };
    let raw = info("__short$info");
    let framed = info("__long$info");
    assert!(
        raw.contains(".perry.retained_source$") && raw.contains("i32 512, i16"),
        "{raw}"
    );
    let pool = match debug {
        true => ".perry.retained_source$",
        false => ".perry.retained_source.deflate$",
    };
    assert!(
        framed.contains(pool) && framed.contains("i32 513, i16"),
        "{framed}"
    );
    assert_eq!(emitted.contains(".retained_source.deflate"), !debug);
}

/// #10574 Part 2: `--function-source=header` must drop the body and keep the
/// name plus parameter names, which is what name-extraction and DI consume.
#[test]
fn header_mode_replaces_bodies_with_a_di_header() {
    let _guard = super::function_source_header::override_function_source_header_mode(true);
    let mut module = empty_module("function_source_header.ts");
    let mut foo = method_fn(100, "foo");
    foo.params = vec![
        Param {
            byte_offset: 0,
            id: 1,
            name: "a".to_string(),
            ty: Type::Any,
            default: None,
            decorators: Vec::new(),
            is_rest: false,
            optional: false,
            arguments_object: None,
        },
        Param {
            byte_offset: 0,
            id: 2,
            name: "b".to_string(),
            ty: Type::Any,
            default: None,
            decorators: Vec::new(),
            is_rest: false,
            optional: false,
            arguments_object: None,
        },
    ];
    module.functions.push(foo);
    module.closure_source_text.insert(
        100,
        perry_hir::FunctionSourceMetadata {
            source_span: None,
            text: "function foo(a, b) {\n  return 'DISTINCTIVE_BODY_10574';\n}".into(),
            is_non_strict_ordinary: true,
        },
    );
    module
        .classes
        .push(plain_class(3, "Envelope", method_fn(200, "m")));
    module.closure_source_text.insert(
        200,
        perry_hir::FunctionSourceMetadata {
            source_span: None,
            text: "m() { return 'METHOD_BODY_10574'; }".into(),
            is_non_strict_ordinary: false,
        },
    );
    module.class_source_text.insert(
        3,
        "class Envelope { m() { return 'METHOD_BODY_10574'; } }".into(),
    );
    let emitted = ir(&module);
    assert!(
        !emitted.contains("DISTINCTIVE_BODY_10574"),
        "header mode must not retain the function body"
    );
    assert!(
        !emitted.contains("METHOD_BODY_10574"),
        "header mode must not retain method or class bodies"
    );
    assert!(
        emitted.contains("source elided"),
        "header mode must emit the elided-source stand-in"
    );
    assert!(
        emitted.contains("function foo(a, b)"),
        "header must keep the name and parameter names"
    );
    assert!(
        emitted.contains("class Envelope"),
        "class toString header must keep the class name"
    );
}

#[test]
fn comdat_function_names_reference_images_without_local_aliases() {
    let mut opts = ir_opts();
    opts.target = Some("x86_64-unknown-linux-gnu".to_string());
    let llvm = String::from_utf8(compile_module(&closure_display_module(), opts).unwrap()).unwrap();
    assert!(!llvm.contains(" = internal alias i8, getelementptr"));
    let record = llvm
        .lines()
        .find(|line| line.contains("$fnrec = "))
        .expect("a body publishing an info has a metadata record");
    assert!(
        record.contains("$info to i64)"),
        "the record references the canonical info, not a second name snapshot"
    );
    let info = llvm.lines().find(|line| line.contains("$info =") && line.contains("ptrtoint (ptr getelementptr (i8, ptr getelementptr (i8, ptr @perry_image_literal_")).expect("function info name points directly at its COMDAT image");
    assert!(info.contains("i64 20)"));
}

/// MEM2 PR-M: image literals follow the image lifetime too. A permanent image
/// (executable, staticlib) names its literals as image strings and registers
/// none of them per agent: the runtime atom table is born holding every image
/// string, so a host that creates the same names before the module starts
/// still finds the image as their atom. An image that can go away (dylib,
/// `--unloadable-image` staticlib) has no image literals: its pool literals
/// are the agent atoms `js_string_pool_atom` finds or makes.
///
/// The key records are read through their section's bounds, never by name, so
/// the link must keep them all: `llvm.used` says so in the object, and Mach-O
/// also marks the section `no_dead_strip`.
#[test]
fn image_literals_follow_image_lifetime() {
    let module = closure_display_module();
    let cases = [
        ("executable", false),
        ("staticlib", false),
        ("dylib", false),
        ("staticlib", true),
    ];
    for (target, (output, unloadable)) in crate::testing::NATIVE_TARGETS
        .into_iter()
        .flat_map(|target| cases.map(|case| (target, case)))
    {
        let mut opts = ir_opts();
        opts.target = Some(target.to_string());
        opts.output_type = output.to_string();
        opts.unloadable_image = unloadable;
        let ir = String::from_utf8(compile_module(&module, opts).unwrap()).unwrap();
        let what = format!("{target} {output} unloadable={unloadable}");
        let section = if target.contains("apple") {
            "__DATA,__perry_keys,regular,no_dead_strip"
        } else {
            "perry_keys"
        };
        let permanent = CompileOptions::image_is_permanent(output, unloadable);
        assert_eq!(
            ir.contains("@perry_image_literal_0_6e616d653030 = weak_odr constant"),
            permanent,
            "{what}: image literal of the display name"
        );
        assert_eq!(
            ir.contains(&format!("@perry_key_0_6e616d653030 = weak_odr global ptr getelementptr (i8, ptr @perry_image_literal_0_6e616d653030, i64 8), section \"{section}\"")),
            permanent,
            "{what}: key record of the display name"
        );
        assert_eq!(
            ir.lines().any(|line| line.starts_with("@llvm.used = ")
                && line.contains("ptr @perry_key_0_6e616d653030")),
            permanent,
            "{what}: the link keeps the key record"
        );
        assert!(!ir.contains("perry_property_atoms_"), "{what}");
        assert!(!ir.contains("@js_string_register_property_atoms"), "{what}");
    }
}
