//! LLVM Code Generation for Perry
//!
//! Produces textual LLVM IR (`.ll`) from Perry's HIR, then shells out to
//! `clang -c` to build an object file linked against `libperry_runtime.a`.
//! This is Perry's sole native code generation backend (since v0.5.0).
#![deny(unsafe_op_in_unsafe_fn)]

/// The Android API level Perry compiles and links for (the NDK `<triple><api>`
/// spelling, the versioned LLVM triple, the app templates' `minSdk`). 29
/// (Android 10) is the first with native ELF thread-locals; below it LLVM and
/// rustc lower every thread-local through `__emutls_get_address`.
#[macro_export]
macro_rules! android_api_level {
    () => {
        "29"
    };
}

/// A try-lowerer called at a fall-back point: `try_lower!(ctx, f(ctx, ..))`.
///
/// A try-lowerer answers `Ok(None)` for "no native form, use the generic
/// lowering", and its caller then lowers the same expression again. So a
/// `None` comes back before anything is emitted: an operand emitted and then
/// abandoned runs its side effects twice (`s[p++] << k` advanced `p` by 2,
/// #16715). A compiler built with debug assertions checks that a `None` left
/// the function as it found it (blocks, current block, instructions in it)
/// and panics with the call otherwise. A release build compiles the plain
/// call.
#[macro_export]
macro_rules! try_lower {
    ($ctx:expr, $call:expr) => {{
        #[cfg(debug_assertions)]
        let __emission_mark = $ctx.emission_mark();
        let __result = $call;
        #[cfg(debug_assertions)]
        if let Ok(None) = &__result {
            $ctx.assert_nothing_emitted(__emission_mark, stringify!($call));
        }
        __result
    }};
}

mod array_storage;
pub mod block;
pub(crate) mod boxed_vars;
pub(crate) mod builtin_proto;
mod call_entry;
pub(crate) mod closure_births;
pub mod codegen;
pub(crate) mod collection_record;
pub(crate) mod collectors;
pub(crate) mod view_record;
pub use collectors::life_census::enabled as life_census_enabled;
pub(crate) mod concat_site_cache;
pub mod debug_info;
pub mod debug_units;
#[cfg(feature = "llvm-inprocess")]
pub(crate) mod dialect;
pub(crate) mod eh_mode;
pub mod expr;
pub mod ext_registry;
pub mod facts_consumed;
pub mod fallback_diag;
pub(crate) mod fn_info;
pub(crate) mod fn_record;
pub mod function;
pub mod function_order;
pub(crate) mod function_spool;
pub(crate) mod gc_call_effects;
pub mod verify_facts;
/// DECISIONS 217 switch: `--allow-computed-proto-writes`.
pub mod proto_guard_flag {
    /// The environment form of `--allow-computed-proto-writes` (a build-cache
    /// input: `compile_env`).
    pub const ENV: &str = "PERRY_ALLOW_COMPUTED_PROTO_WRITES";

    /// The user turned the computed-key `__proto__` assumption off: no
    /// runtime guard, and the facts keep the Node treatment of a computed or
    /// copied key `"__proto__"`.
    pub fn allowed() -> bool {
        matches!(
            std::env::var(ENV).as_deref(),
            Ok("1") | Ok("on") | Ok("true")
        )
    }
}
pub use gc_call_effects::GcEffects;
pub mod gc_map;
#[cfg(feature = "llvm-inprocess")]
pub mod inprocess;
pub mod inst;
pub(crate) mod layout_desc;
pub mod layout_families;
pub mod layout_ordinals;
pub use layout_ordinals::ProgramLayoutOrdinals;
pub(crate) mod method_site;
pub(crate) mod proto_constants;
pub(crate) mod quiet;
pub use layout_desc::array_families::assign_birth_layouts;
pub use layout_families::ProgramLayouts;
pub use proto_constants::MAX_OTHER_MODULE_CLASSES;
#[cfg(test)]
mod app_identity_tests;
#[cfg(all(test, feature = "llvm-inprocess"))]
mod effect_discipline_tests;
pub mod linker;
pub(crate) mod loop_purity;
pub(crate) mod lower_array_method;
pub(crate) mod lower_call;
pub(crate) mod lower_conditional;
pub(crate) mod lower_string_concat;
pub(crate) mod lower_string_method;
/// #463/#512 dispatch-table/manifest drift check — see the module docs
/// for why this moved here from an integration test (#10668's 15-row
/// drift, which nothing caught until it surfaced on an unrelated PR).
#[cfg(test)]
mod manifest_consistency;
pub mod module;
pub mod nanbox;
#[cfg(feature = "llvm-inprocess")]
pub mod native_emit;
pub mod native_mode;
/// Coverage for the native-roots (RS4GC statepoint) lowering that ships —
/// #7502. Test-only; see the module docs for what it asserts and why the
/// shadow-pinned suites are not a substitute.
///
/// Gated on `llvm-inprocess` as well as `test`: two of its three vantages run
/// the statepoint rewrite and emit assembly through that pipeline, so under
/// `--no-default-features` (the text path, kept for bisection) there is nothing
/// for it to assert against.
#[cfg(all(test, feature = "llvm-inprocess"))]
mod native_root_coverage;
pub(crate) mod native_value;
/// The runtime layout facts generated code bakes in (`perry-abi`).
pub(crate) use perry_abi as runtime_abi;
mod native_export_value;
pub mod native_routing;
pub(crate) mod nm_install;
pub mod providers;
pub use native_routing::{
    NativeProvider, NativeRouting, program_native_routing_key, set_program_native_routing,
};
pub mod opt_report;
pub mod read_log;

mod program_names;
pub(crate) use program_names::EnumTable;
pub use program_names::{ImportedEnums, TypeAliases};
pub(crate) mod root_reload;
pub mod rooting;
pub mod runtime_decls;
pub mod scope_env;
pub mod statepoint_report;
pub(crate) mod stmt;
pub mod strings;
pub mod stubs;
pub mod target_layout;
/// The #6951 temp-root emission contract, asserted in the per-PR `cargo-test`
/// gate rather than in the nightly-only integration tier (#6988), and against
/// the pooled lowering #7487 actually emits rather than the FFI spelling it
/// replaced (#7503).
#[cfg(test)]
mod temp_root_coverage;
/// Test-support surface — compiled only under `cfg(test)` or the `testing`
/// cargo feature (which nothing but this crate's own `[dev-dependencies]`
/// enables). See the module docs for why it is a feature and not a
/// `#[doc(hidden)] pub`.
#[cfg(any(test, feature = "testing"))]
pub mod testing;
pub(crate) mod type_analysis;
pub(crate) mod type_analysis_class_fields;
pub(crate) mod type_analysis_facts;
pub(crate) mod type_analysis_net;
pub mod typed_feedback_profile;
pub(crate) mod typed_shape;
pub mod types;
pub mod unit_cache;
pub(crate) mod unknown_ui_calls;
// VR-3a: record bindings as their fields, before lowering.
mod value_records;
#[cfg(feature = "target-wasi")]
pub mod wasi_toolchain;
#[cfg(feature = "target-wasi")]
mod wasm32;
pub mod web_ffi;
pub mod workers;

/// ONCHANGE3: the driver names a proven method body only when codegen would call it directly.
pub use codegen::fresh_class_templates::accessor_needs_evaluation;
pub use codegen::helpers::body_has_fixed_generator_state;
pub use codegen::platform_number;
pub use codegen::thread_refused_variables;
pub use codegen::{
    AccessorKind, AppMetadata, BirthProto, BirthShape, ClassMethodCall, CompileOptions,
    ConstFnBirth, ConstructorContracts, CtorAbi, DefinedClassShape, DirectAbi, ElisionFacts,
    ExportReceiver, ExportedObjectLiteralCapability, FactsArrRep, FactsBody, FactsClass,
    FactsElemRep, FactsElementRead, FactsEnc, FactsField, FactsFieldReadCall, FactsIndexedOwner,
    FactsNumericExpr, FactsNumericFunction, FactsRecRep, FactsRecordBirth, FactsRecordFn,
    FactsRecordLanes, FactsRecordLayout, FactsRecv, FactsRep, FactsResume, FactsSignature,
    FpContractMode, ImportedClass, ImportedObjectLiteral, ImportedObjectLiteralMethod, ModuleBirth,
    NamespaceEntry, NamespaceEntryKind, ObjectLiteralMethodCandidate, ProgramClassShapeIds,
    ProgramFactsView, ResolvedConstructorContracts, STATIC_SEED_FORMAT, TARGET_NAMES, TypedMasks,
    UnlistedField, assign_sparse_static_shape_ids, assign_static_shape_ids, cjs_class_ref_key,
    cjs_class_ref_namespace, compile_module, compile_module_owned, context_free_ctor_abi,
    context_free_ctor_param_count, decode_static_seed, encode_static_seed, imported_append_key,
    module_birth_shapes, namespace_member_class_key, namespace_member_func_key,
    namespace_member_var_key, resolve_target_triple, take_module_static_seeds, target_os_of,
    user_function_symbol,
};
// Whether the stacks of a target list the frames of copied loop helpers.
pub use codegen::copied_frames_named;
pub use codegen::{JobProgress, phase_lines, with_job_progress};

// The `.next/server/**` predicate the driver and the entry seed share.
pub use codegen::is_nextjs_runtime_module;
// #10399: worker entries supplied by the driver before module codegen.
pub use codegen::{set_worker_entries, worker_entries};
pub use collectors::{CjsPreambleCensus, exported_append_targets};
// #10073: proper tail calls (`--platform bun`), set by the driver.
pub use function::{
    program_growing_strings_off, program_proper_tail_calls, set_program_growing_strings_off,
    set_program_proper_tail_calls,
};
// Function layout from a recorded first-execution order, set by the driver.
pub use function_order::{
    FunctionLayout, FunctionOrder, program_function_layout, program_function_layout_key,
    set_program_function_layout,
};
// #9843: the segment-view for-of matcher's counter. Exported so the
// driver can run it at the HIR-trace point — after every transform, on
// exactly the statements codegen consumes — instead of only inside a
// codegen run, which a 10 MB bundle does not reach in a usable time.
pub use collectors::segview::{
    SegViewDiag, segview_diag_enabled, segview_lowering_enabled, segview_rewrite_module,
};
// Object model step 3: the program-wide prototype-write census.
pub use expr::array_proto_guard::{program_array_chain_facts_key, set_program_array_chain_facts};
pub use layout_desc::create_families::{
    name_computed_class_fields, program_proto_exports, program_proto_exports_key,
    set_program_proto_exports,
};
pub use proto_constants::{
    ClassShadowWrites, ProgramShadowWrites, set_program_proto_census, set_program_shadow_writes,
};
// #11394: whole-program set of methods written onto a builtin prototype.
pub use lower_call::property_get::patched_proto::{
    program_patched_proto_methods, set_program_patched_proto_methods,
};

/// Return the guarded proven-`this` method-clone capabilities a native module
/// may safely publish to importing codegen units. The first map contains all
/// eligible methods; the second is the profitable subset for class-ID dispatch
/// towers, whose extra receiver-shape recheck is not free.
pub fn exported_proven_this_method_capabilities(
    hir: &perry_hir::Module,
) -> (
    std::collections::HashMap<String, Vec<String>>,
    std::collections::HashMap<String, Vec<String>>,
) {
    collectors::exportable_proven_this_method_capabilities(hir)
}

/// Producer contents and static-key writes, harvested by the same final-literal visitor.
pub fn exported_object_literal_method_facts(
    hir: &perry_hir::Module,
) -> (
    std::collections::HashMap<String, ExportedObjectLiteralCapability>,
    Vec<(String, String)>,
) {
    collectors::object_literal_facts(hir)
}

/// Return whether an instance method may publish the additive direct-call ABI
/// whose synthetic `arguments` slot carries only the actual argument count.
/// The compile driver uses the same producer-side proof when building import
/// metadata, so consumers never infer this capability from an incomplete
/// class stub.
pub fn method_supports_arguments_length_direct_abi(method: &perry_hir::Function) -> bool {
    codegen::arguments::method_supports_arguments_length_direct_abi(method)
}

/// The shadow-stack field offsets generated code bakes into its inline root
/// stores (#7088).
///
/// Exported so `perry`'s `shadow_layout_contract` test can compare them with
/// `perry-runtime`'s copy. `perry-codegen` does not depend on `perry-runtime`,
/// so nothing else can catch the two drifting apart — and drift is silent:
/// the emitted code would store live GC roots through the wrong offset rather
/// than fail to build.
pub mod expr_shadow_layout {
    pub use crate::expr::shadow_inline::{
        SHADOW_ENTRY_META_OFFSET, SHADOW_ENTRY_SHIFT, SHADOW_ENTRY_SIZE, SHADOW_SLOT_ACTIVE_BIT,
        SHADOW_STACK_HEADER_SLOTS, SHADOW_STATE_CAP_OFFSET, SHADOW_STATE_FRAME_TOP_OFFSET,
        SHADOW_STATE_LEN_OFFSET, SHADOW_STATE_PTR_OFFSET,
    };
}

/// One row of the native-module dispatch table, projected to just
/// the manifest-relevant fields (module / method / has_receiver /
/// class_filter / arg-kind summary / return-kind summary). Exposed so
/// `perry-api-manifest`'s consistency test can walk the dispatch table
/// and assert every row has a counterpart entry in `API_MANIFEST` —
/// drift between the two would otherwise let an unimplemented-API
/// check (#463) miss a real implementation.
///
/// Arg / return *kinds* are reported as opaque strings (`"NA_STR"`,
/// `"NR_GCPTR"`, ...) so the consistency test can compare against the
/// manifest's `params` / `returns` types without `perry-api-manifest`
/// having to depend on `perry-codegen`'s internal enums (#512).
pub struct NativeMethodRef {
    /// Module specifier (e.g. `"crypto"`, `"mysql2/promise"`).
    pub module: &'static str,
    /// True for instance methods (`db.query(...)`); false for
    /// receiver-less calls (`crypto.randomUUID()`).
    pub has_receiver: bool,
    /// Method name on the module.
    pub method: &'static str,
    /// Optional class filter. `Some("Pool")` matches only entries
    /// constructed via that class.
    pub class_filter: Option<&'static str>,
    /// Per-arg coercion kinds, in declaration order. Each element is
    /// one of `"NA_F64"`, `"NA_STR"`, `"NA_PTR"`, `"NA_JSV"`,
    /// `"NA_VARARGS"`, `"NA_JSON"`. Used by `perry-api-manifest`'s
    /// param-count drift test (#512).
    pub arg_kinds: &'static [&'static str],
    /// Return-kind tag. Pointer-boxed results explicitly distinguish
    /// `"NR_GCPTR"`, `"NR_NULLABLE_GCPTR"`, `"NR_HANDLE_ID"` and
    /// `"NR_REFERENCE"` (either of an address and an id); the
    /// existing `"NR_PROMISE"`, `"NR_STR"`, `"NR_F64"`,
    /// `"NR_I32"`, and `"NR_VOID"` tags are unchanged.
    pub ret_kind: &'static str,
}

/// Walk every entry in the native-module dispatch table.
/// `perry-api-manifest`'s consistency test consumes this to verify
/// the manifest is in sync with the dispatch table. Stable iteration
/// order — declaration order in `lower_call.rs::NATIVE_MODULE_TABLE`.
pub fn iter_native_method_signatures() -> impl Iterator<Item = NativeMethodRef> {
    lower_call::iter_native_module_table().map(
        |(module, has_receiver, method, class_filter, arg_kinds, ret_kind)| NativeMethodRef {
            module,
            has_receiver,
            method,
            class_filter,
            arg_kinds,
            ret_kind,
        },
    )
}

/// #7139 template-change canary: does `hir` carry a `Ptr<Shape>` §5.2 module
/// barrier (`collectors::ModuleDispatchFacts::shape_barrier_sites`)?
///
/// Public **solely** so the `perry` crate's `cjs_wrap` tests can assert that
/// the CommonJS preamble they emit is still recognised as module scaffolding
/// by `collectors::cjs_scaffolding` — the recogniser is here, the template is
/// there, and only `perry` can see both. That coupling is otherwise silent:
/// a template edit would not break anything, it would just quietly re-arm the
/// barrier for 100 % of CommonJS modules and evaporate the #7139 win with no
/// symptom. Same shape as [`iter_native_method_signatures`], which exists for
/// `perry-api-manifest`'s consistency test.
///
/// Not part of any codegen contract; nothing in the compile pipeline calls it.
pub fn module_has_ptr_shape_barrier(hir: &perry_hir::Module) -> bool {
    collectors::collect_module_dispatch_facts(hir).has_shape_barrier_sites()
}

/// Whether `hir` may call a builtin that bakes `AppMetadata`'s version, build
/// number or bundle id into the module's object (`lower_call/extern_func.rs`,
/// `native_ui_widgets_branch.rs`). Matches by name alone, so it over-reports.
pub fn module_reads_app_identity(hir: &perry_hir::Module) -> bool {
    const NAMES: [&str; 3] = ["getAppVersion", "getAppBuildNumber", "getBundleId"];
    let mut reads = false;
    perry_hir::for_each_module_expr(hir, &mut |e| match e {
        perry_hir::Expr::ExternFuncRef { name, .. }
        | perry_hir::Expr::NativeMethodCall { method: name, .. } => {
            reads |= NAMES.contains(&name.as_str());
        }
        _ => {}
    });
    reads
}

/// #7170 R2 whole-program pre-pass: exported native function name -> fresh
/// anonymous-record class returned by that function's final HIR.
///
/// Public only for the `perry` compile driver, which resolves these source
/// facts through imports/re-exports before modules are code-generated in
/// parallel. Consumers should treat absence as "no proof".
pub fn module_exported_return_shapes(
    hir: &perry_hir::Module,
) -> std::collections::HashMap<String, String> {
    collectors::collect_exported_return_shapes(hir)
}

/// #7152 template-change canary: what the `Ptr<Shape>` report suppresses in
/// `hir` as Perry's own `cjs_wrap` scaffolding.
///
/// Public for exactly the reason [`module_has_ptr_shape_barrier`] is, and with
/// the same failure mode: rename `__cjs_module`, drop the
/// `var module = __cjs_module` alias, or change the `{ exports: {} }` literal,
/// and `collectors::cjs_scaffolding`'s recogniser stops firing. Nothing breaks
/// — the report just goes back to attributing Perry's scaffolding to the
/// user's code, in every CommonJS module, with no symptom.
///
/// Not part of any codegen contract; nothing in the compile pipeline calls it.
pub fn cjs_preamble_census(hir: &perry_hir::Module) -> CjsPreambleCensus {
    collectors::cjs_preamble_census(hir)
}

/// #9412 template-change canary: the local name `cjs_wrap` binds its synthetic
/// `createRequire` import to.
///
/// [`crate::collectors::is_cjs_wrapped_module`] keys the CommonJS-entry
/// recognition on this name, and the entry codegen keys the
/// `process.nextTick`-vs-microtask ordering on that. The `perry` crate's
/// template canary asserts the wrap still emits it, so a template edit fails a
/// test rather than silently putting every CommonJS entry back on ES-module
/// tick ordering.
pub fn cjs_wrap_create_require_local() -> &'static str {
    collectors::CJS_WRAP_CREATE_REQUIRE_LOCAL
}

/// #9412: is `hir` the output of `cjs_wrap`'s CommonJS-to-ESM rewrite?
///
/// Public for the `perry` crate's template canary, alongside
/// [`cjs_wrap_create_require_local`]. The compile pipeline reaches the same
/// predicate through `collectors::is_cjs_wrapped_module`.
pub fn module_is_cjs_wrapped(hir: &perry_hir::Module) -> bool {
    collectors::is_cjs_wrapped_module(hir)
}

#[cfg(test)]
mod receiver_call_effect_tests;

#[cfg(test)]
mod stubs_tests;

mod array_record_stack;
mod lower_array_record_length;

/// Canonical linker symbol constructors for JavaScript names.
pub mod symbol_names;

/// Build-time runtime facts; WRT3a does not use them in emission.
pub mod realm_manifest {
    pub use perry_realm_table::{REALM, REALM_MANIFEST_VERSION};

    #[test]
    fn temporal_reach_closes_the_generated_family_without_selecting_top() {
        let mut reach = perry_hir::realm_reach::RealmReach::default();
        reach.names.insert("Temporal".into());
        reach.close(REALM);
        assert!(!reach.is_full());
        for name in [
            "Temporal.Duration.prototype.years.<get>",
            "Temporal.ZonedDateTime.prototype.toString",
            "Temporal.Now.instant",
        ] {
            assert!(reach.names.contains(name), "missing {name}");
        }
        assert!(reach.names.len() < REALM.len());
    }
}

/// Compiler-only cell selection and layout facts for the program realm.
pub mod realm_plan;
