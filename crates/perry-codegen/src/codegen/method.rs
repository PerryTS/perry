//! Class-method and static-method compilation. Split out of
//! `codegen.rs` (now `codegen/mod.rs`).

use crate::codegen::function::FnTables;
use crate::codegen::method_trampolines::GuardedReceiver;
use crate::codegen::param_registers::{
    array_handle_register, param_position, param_register, raw_index_register,
};
use crate::collectors::hir_facts::RegionFactInputs;
use std::collections::{HashMap, HashSet};

use anyhow::{Context, Result, anyhow};
use perry_hir::Function;

use crate::expr::FnCtx;
use crate::module::LlModule;
use crate::stmt;
use crate::strings::StringPool;
use crate::types::{DOUBLE, I1, I32, I64, LlvmType, PTR};

use super::helpers::{node_stream_parent_kind, scoped_static_method_name};
use super::method_trampolines::{
    emit_guarded_nonnegative_index, emit_guarded_undefined, emit_public_generic, emit_public_typed,
    guarded_falsy_field_default_name, guarded_undefined_name,
};
use super::opts::CrossModuleCtx;

#[path = "method_typed.rs"]
mod typed;

#[path = "method_static.rs"]
pub(crate) mod static_method;
use super::typed_abi::{
    TypedFunctionTrampolineKind, TypedReceiverMethodInfo, generic_method_body_name,
    lower_typed_f64_body, lower_typed_f64_receiver_body, lower_typed_i1_body, lower_typed_i32_body,
    lower_typed_string_body, typed_f64_method_name, typed_f64_receiver_method_name,
    typed_i1_method_name, typed_i32_method_name, typed_param_reps_for_params,
    typed_string_method_name,
};
pub(super) use static_method::compile_static_method;
pub(super) use typed::{
    compile_typed_f64_method, compile_typed_f64_receiver_method, compile_typed_i1_method,
    compile_typed_i32_method, compile_typed_string_method,
};

struct LoweredFnArtifacts {
    ic_globals: Vec<String>,
    typed_parse_rodata: Vec<String>,
    birth_table_end: u32,
    pending_helpers: Vec<crate::function::LlFunction>,
    pending_declares: Vec<(String, LlvmType, Vec<LlvmType>)>,
    buffer_alias_scopes: crate::module::BufferAliasScopes,
    native_rep_records: Vec<crate::native_value::NativeRepRecord>,
}

/// Detach everything a function body accumulated before releasing its borrow
/// of the module-owned LLVM function.
fn take_lowered_fn_artifacts(ctx: &mut FnCtx<'_>) -> LoweredFnArtifacts {
    LoweredFnArtifacts {
        ic_globals: std::mem::take(&mut ctx.ic_globals),
        typed_parse_rodata: std::mem::take(&mut ctx.typed_parse_rodata),
        birth_table_end: ctx.birth_table_counter,
        pending_helpers: std::mem::take(&mut ctx.pending_helpers),
        pending_declares: std::mem::take(&mut ctx.pending_declares),
        buffer_alias_scopes: std::mem::take(&mut ctx.buffer_alias_scopes),
        native_rep_records: std::mem::take(&mut ctx.native_rep_records),
    }
}

/// Publish the module-level artifacts emitted while lowering one function.
/// Every exit after body lowering must go through this path: the function IR
/// already references these names.
fn publish_lowered_fn_artifacts(llmod: &mut LlModule, artifacts: LoweredFnArtifacts) {
    llmod.birth_table_counter = artifacts.birth_table_end;
    llmod.commit_buffer_alias_scopes(artifacts.buffer_alias_scopes);
    llmod.publish_native_rep_records(artifacts.native_rep_records);
    for helper in artifacts.pending_helpers {
        llmod.add_outlined_helper(helper);
    }
    for (name, ret, params) in artifacts.pending_declares {
        llmod.declare_function(&name, ret, &params);
    }
    for ic_name in artifacts.ic_globals {
        llmod.add_site_global(crate::expr::inline_cache_global_definition(&ic_name));
    }
    for raw in artifacts.typed_parse_rodata {
        llmod.add_site_global(raw);
    }
}

/// The node-stream base a no-own-ctor class initializes through a runtime
/// helper instead of a parent constructor symbol.
fn builtin_stream_parent_runtime(class: &perry_hir::Class) -> Option<&'static str> {
    match class.extends_name.as_deref() {
        Some("Writable") => Some("js_node_stream_writable_subclass_init"),
        Some("Duplex") => Some("js_node_stream_duplex_subclass_init"),
        Some("Transform") => Some("js_node_stream_transform_subclass_init"),
        Some("PassThrough") => Some("js_node_stream_passthrough_subclass_init"),
        _ => None,
    }
}

/// The ancestor a no-own-ctor class's synthesized `super(...args)` reaches:
/// the nearest one with a local constructor body or an imported constructor
/// symbol, walking past constructor-free local classes (an empty class
/// implicitly forwards to its own super), and stopping at a dynamic heritage
/// edge or at a name that is not a local class.
fn synthesized_super_parent(ctx: &FnCtx<'_>, class: &perry_hir::Class) -> Option<String> {
    if builtin_stream_parent_runtime(class).is_some() {
        return None;
    }
    let mut effective_parent: Option<&str> = class.extends_name.as_deref();
    while let Some(pname) = effective_parent {
        let Some(pc) = ctx.classes.get(pname).copied() else {
            break;
        };
        let has_local_body = pc.constructor.is_some();
        let has_imported_ctor = ctx
            .imported_class_ctors
            .get(pname)
            .map(|ctor| ctor.stops_constructor_walk())
            .unwrap_or(false);
        if has_local_body || has_imported_ctor {
            break;
        }
        if pc.extends_expr.is_some() && !crate::expr::super_constructor::static_parent_edge(ctx, pc)
        {
            break;
        }
        effective_parent = pc.extends_name.as_deref();
    }
    effective_parent.map(str::to_string)
}

/// Which of a method's bodies is compiled.
pub(crate) struct MethodVariant<'a> {
    pub(crate) typed_public_trampoline: Option<TypedFunctionTrampolineKind>,
    pub(crate) force_generic_body: bool,
    pub(crate) proven_this: Option<crate::collectors::PtrShapeLocal>,
    pub(crate) nonnegative_index_params: Option<&'a [u32]>,
    pub(crate) fast_array_handle_clone: bool,
    pub(crate) ptr_array_cache_clone: bool,
    pub(crate) guarded_undefined_clone: bool,
    pub(crate) pshape_arg_clone: bool,
    pub(crate) generator_owner: bool,
}

/// Compile a class instance method as a top-level LLVM function with the
/// signature `perry_method_<class>_<name>(this_box: double, args: double…)
/// -> double`. The first parameter (`this`) is stored in a slot whose
/// pointer is pushed onto `this_stack`, then `class_stack` is set so
/// inner `Expr::This` and `super` work correctly.
pub(super) fn compile_method(
    llmod: &mut LlModule,
    class: &perry_hir::Class,
    method: &Function,
    FnTables {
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
        module_boxed_vars,
        closure_rest_params,
        cross_module,
    }: FnTables<'_>,
    MethodVariant {
        typed_public_trampoline,
        force_generic_body,
        proven_this,
        nonnegative_index_params,
        fast_array_handle_clone,
        ptr_array_cache_clone,
        guarded_undefined_clone,
        pshape_arg_clone,
        generator_owner,
    }: MethodVariant<'_>,
    sig: Option<&super::signature_entry::TypedMethod>,
) -> Result<()> {
    let public_llvm_name = methods
        .get(&(class.name.clone(), method.name.clone()))
        .cloned()
        .ok_or_else(|| {
            anyhow!(
                "method '{}::{}' missing from registry",
                class.name,
                method.name
            )
        })?;
    let arguments_length_clone = method.params.last().is_some_and(|param| {
        matches!(
            &param.ty,
            perry_hir::types::Type::Named(name)
                if name == super::arguments::SYNTHETIC_ARGUMENTS_LENGTH_TYPE
        )
    });
    // A wide literal shape has no constructor function (nor clones of one).
    if super::literal_constructor::try_compile(class, method) {
        return Ok(());
    }
    // Representation-selection Phase 5a: the proven-`this` clone is a SECOND,
    // additive body compiled from the same HIR through the same statement
    // lowerer. It never replaces the public symbol and never participates in
    // the typed-trampoline / generic-body split — those are emitted by the
    // primary (`proven_this: None`) invocation for this same method.
    let is_pshape_clone = proven_this.is_some() && !pshape_arg_clone;
    let is_index_clone = nonnegative_index_params.is_some();
    let guarded_index_family = !is_index_clone
        && force_generic_body
        && cross_module
            .nonnegative_index_methods
            .contains_key(&(class.name.clone(), method.name.clone()));
    let pshape_arg_plan = pshape_arg_clone
        .then(|| {
            cross_module
                .pshape_arg_methods
                .get(&(class.name.clone(), method.name.clone()))
        })
        .flatten();
    let guarded_undefined_param =
        (!arguments_length_clone && !is_index_clone && !ptr_array_cache_clone && !pshape_arg_clone)
            .then(|| {
                cross_module
                    .guarded_undefined_method_params
                    .get(&(class.name.clone(), method.name.clone()))
                    .copied()
            })
            .flatten();
    let guarded_falsy_field_default = cross_module
        .guarded_falsy_field_default_methods
        .get(&(class.name.clone(), method.name.clone()))
        .copied();
    let guarded_clone_param = guarded_undefined_param
        .or_else(|| guarded_falsy_field_default.map(|candidate| candidate.param_index));
    let fast_array_param_ids = if fast_array_handle_clone {
        crate::codegen::typed_abi::nonnegative_index_fast_array_params(
            method,
            nonnegative_index_params.expect("fast-array clone has index parameters"),
        )
    } else {
        Vec::new()
    };
    debug_assert!(!fast_array_handle_clone || is_index_clone);
    debug_assert!(!fast_array_handle_clone || !is_pshape_clone);
    debug_assert!(!fast_array_handle_clone || !fast_array_param_ids.is_empty());
    debug_assert!(!ptr_array_cache_clone || is_pshape_clone);
    debug_assert!(!guarded_undefined_clone || guarded_clone_param.is_some());
    debug_assert!(
        !guarded_undefined_clone || !is_index_clone || guarded_falsy_field_default.is_some()
    );
    debug_assert!(!guarded_undefined_clone || !ptr_array_cache_clone);
    debug_assert!(!pshape_arg_clone || pshape_arg_plan.is_some());
    debug_assert!(!pshape_arg_clone || !is_index_clone);
    debug_assert!(!pshape_arg_clone || !ptr_array_cache_clone);
    debug_assert!(!pshape_arg_clone || typed_public_trampoline.is_none());
    debug_assert!(!pshape_arg_clone || !force_generic_body);
    let family_name = if arguments_length_clone {
        super::arguments::arguments_length_method_name(&public_llvm_name)
    } else if pshape_arg_clone {
        crate::collectors::pshape_args_method_name(&public_llvm_name)
    } else if ptr_array_cache_clone {
        crate::collectors::ptr_array_cache_method_name(&public_llvm_name)
    } else if is_pshape_clone {
        crate::collectors::pshape_method_name(&public_llvm_name)
    } else {
        public_llvm_name.clone()
    };
    let llvm_name = if generator_owner {
        super::helpers::generator_method_owner_name(&public_llvm_name)
    } else if arguments_length_clone {
        family_name.clone()
    } else if fast_array_handle_clone {
        crate::codegen::nonnegative_index_fast_array_method_name(
            &public_llvm_name,
            nonnegative_index_params.expect("fast-array clone has index parameters"),
        )
    } else if let Some(params) = nonnegative_index_params {
        let index_name = crate::codegen::nonnegative_index_method_name(&family_name, params);
        if guarded_undefined_clone && guarded_falsy_field_default.is_some() {
            guarded_falsy_field_default_name(
                &index_name,
                guarded_clone_param.expect("falsy-default clone parameter"),
            )
        } else {
            index_name
        }
    } else if guarded_undefined_clone {
        guarded_undefined_name(
            &family_name,
            guarded_undefined_param.expect("undefined clone parameter"),
        )
    } else if guarded_undefined_param.is_some() || guarded_index_family {
        generic_method_body_name(&family_name)
    } else if ptr_array_cache_clone || is_pshape_clone || pshape_arg_clone {
        family_name.clone()
    } else if typed_public_trampoline.is_some() || force_generic_body {
        generic_method_body_name(&public_llvm_name)
    } else {
        public_llvm_name.clone()
    };

    // An indexed clone's index parameters are non-negative i32 values on
    // every route (`index_entry::clone_args`): they arrive raw.
    // Exactly the clone named `nonnegative_index_method_name`: the
    // fast-array and false-default variants keep their own names and ABI.
    let raw_index_entry = is_index_clone
        && !fast_array_handle_clone
        && !(guarded_undefined_clone && guarded_falsy_field_default.is_some())
        && !generator_owner
        && super::index_entry::raw_i32_enabled();
    let raw_index_param_ids: HashSet<u32> = match sig {
        // P2: `M$sig`'s I32 registers are raw i32.
        Some(tm) => super::signature_entry::raw_i32_params(method, &tm.plan),
        None => nonnegative_index_params
            .filter(|_| raw_index_entry)
            .unwrap_or_default()
            .iter()
            .copied()
            .collect(),
    };
    let llvm_name = match sig {
        Some(_) => format!("{public_llvm_name}$sig"),
        None => llvm_name,
    };

    // Build the param list: (this, arg0, arg1, ...). All are doubles except
    // an indexed clone's raw i32 index parameters.
    let mut params: Vec<(LlvmType, String)> =
        Vec::with_capacity(method.params.len() + 1 + fast_array_param_ids.len());
    if generator_owner {
        params.push((I64, "%generator_owner".into()));
    }
    params.push((DOUBLE, "%this_arg".to_string()));
    for (position, p) in method.params.iter().enumerate() {
        if raw_index_param_ids.contains(&p.id) {
            params.push((I32, raw_index_register(position)));
        } else {
            params.push((DOUBLE, param_register(position)));
        }
    }
    for id in &fast_array_param_ids {
        let position = param_position(&method.params, *id);
        params.push((I64, array_handle_register(position)));
    }

    let birth_table_base = llmod.birth_table_counter;
    let buffer_alias_scopes = llmod.buffer_alias_scope_allocator();
    let lowered_function_index = llmod.function_count();
    let llvm_name = if raw_index_entry {
        // The double-ABI symbol every other route names becomes the adapter.
        super::index_entry::emit_double_adapter(llmod, &llvm_name, method, &raw_index_param_ids)
    } else {
        llvm_name
    };
    let sig_return = sig.and_then(|tm| tm.plan.signature.as_ref()).map(|s| s.ret);
    let sig_return_zero_tol = sig
        .and_then(|tm| tm.plan.signature.as_ref())
        .is_some_and(|s| s.ret_zero_tol);
    // VR-3b: a record result is written to the caller's result
    // words (`record_sig::RESULT_PARAM`); the value returned is its presence.
    let sig_record_return = sig
        .and_then(|tm| tm.plan.record.as_ref())
        .and_then(|r| r.ret);
    if sig_record_return.is_some() {
        params.push((
            crate::types::PTR,
            super::record_sig::RESULT_PARAM.to_string(),
        ));
    }
    let lf = llmod.define_function(
        &llvm_name,
        super::signature_entry::sig_llvm_ty(sig_return.unwrap_or(super::FactsRep::Boxed)),
        params,
    );
    if sig.is_some() {
        lf.linkage = "internal".to_string();
    }
    // Plain `$pshape` clones are producer-published capabilities and need
    // external linkage for guarded calls from importing modules. The stricter
    // array-cache clone remains module-local: only containment-proven locals
    // in this module may select it. An exact-undefined candidate names this
    // body `$pshape$generic` (or `$undefN`) and publishes a separate guarded
    // `$pshape` wrapper, so its implementation bodies also remain private.
    if ptr_array_cache_clone
        || is_index_clone
        || typed_public_trampoline.is_some()
        || force_generic_body
        || guarded_undefined_param.is_some()
        || (guarded_undefined_clone && guarded_falsy_field_default.is_some())
        || pshape_arg_clone
    {
        lf.linkage = "internal".to_string();
    }
    super::helpers::apply_pshape_inline_policy(lf, method, is_pshape_clone || pshape_arg_clone);
    // P2 (CWN 11-09): `M$sig` subsuming main's index clone inherits its
    // admission, and so takes no other admission below.
    let index_admitted = is_index_clone || sig.is_some_and(|tm| tm.index_admission);
    if index_admitted {
        lf.pre_statepoint_inline = true;
    }
    // #8872: methods participate in the same allocation-hot analysis as
    // functions and closures.  This must be set before the entry block exists
    // because `lower_call/new_alloc.rs` consults it while lowering each `new`
    // site.  Previously `collect_alloc_hot_functions` could discover a method
    // FuncId, but method codegen silently discarded the result, leaving tiny
    // cross-module allocation kernels on the outlined runtime allocator.
    lf.alloc_hot = cross_module.alloc_hot_functions.contains(&method.id);

    // A false-field-default clone is entered only after its public wrapper
    // proved the omitted argument, exact receiver layout, and live false slot.
    // Remove exactly the corresponding synthetic default prologue; all other
    // parameter defaults retain their source order and effects.
    let specialized_body = guarded_falsy_field_default
        .filter(|_| guarded_undefined_clone)
        .map(|candidate| {
            method
                .body
                .iter()
                .enumerate()
                .filter(|(index, _)| *index != candidate.prologue_stmt_index)
                .map(|(_, stmt)| stmt.clone())
                .collect::<Vec<_>>()
        });
    let method_body = specialized_body.as_deref().unwrap_or(&method.body);

    // gh #6206 / #6081: methods were compiled WITHOUT a shadow frame — same
    // exact-roots liveness hole as closures (see compile_closure). One extra
    // slot roots the receiver (`this` is a pointer value reachable from
    // nothing else when the caller holds it only in a register temp).
    // #10663: decided before any statement is lowered.
    crate::codegen::helpers::decide_straight_line_store_outline(lf, method_body);
    let mut shadow_slot_map = if super::helpers::precise_root_analysis_enabled() {
        let flat_const_ids: std::collections::HashSet<u32> =
            cross_module.flat_const_arrays.keys().copied().collect();
        let m = crate::scope_env::compact_root_slots(
            cross_module.closure_writes.pointer_locals(
                &method.params,
                method_body,
                &flat_const_ids,
            ),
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
    crate::verify_facts::raw_body_entry(lf, method.id);
    let _cold = crate::verify_facts::cold_body(lf, method.id);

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

    let mut method_boxed_vars = module_boxed_vars.clone();
    super::arguments::add_arguments_mapped_boxes(
        &method.params,
        Some(method_body),
        &mut method_boxed_vars,
    );

    // Allocate slots for `this` and each parameter; pre-populate with
    // the incoming values.
    // P2: `M$sig`'s unwritten I32 parameters take the index clone's i32 slot
    // (the `$idx` raw body, generalised); only those whose interval has
    // `lo >= 0` are non-negative (T1).
    let index_param_ids: HashSet<u32> = match sig {
        Some(tm) => super::signature_entry::slot_i32_params(method, &tm.plan),
        None => nonnegative_index_params
            .unwrap_or_default()
            .iter()
            .copied()
            .collect(),
    };
    let nonnegative_param_ids: HashSet<u32> = match sig {
        Some(tm) => super::signature_entry::nonnegative_params(method, &tm.plan),
        None => index_param_ids.clone(),
    };
    let mut index_i32_param_slots: HashMap<u32, String> = HashMap::new();
    // Parameters the whole-program facts prove Number on every entry hold
    // their plain double for the whole body and own no root slot.
    let facts_number_params = super::facts_number_locals::facts_number_params(
        &cross_module.wpfacts,
        &method.params,
        method_body,
        &method_boxed_vars,
    );
    // The ones the body also writes: proven `let`s, added to that set below.
    let facts_number_written_params = super::facts_number_locals::facts_number_written_params(
        &cross_module.wpfacts,
        &method.params,
        method_body,
        &method_boxed_vars,
        method.is_async || method.is_generator || method.was_plain_async || generator_owner,
    );
    let (this_slot, locals): (String, HashMap<u32, String>) = {
        let blk = lf.block_mut(0).unwrap();
        let this_slot = blk.alloca(DOUBLE);
        blk.store(DOUBLE, "%this_arg", &this_slot);
        if super::helpers::precise_root_analysis_enabled() {
            blk.call_void(
                "js_shadow_slot_bind",
                &[(I32, &this_shadow_slot_idx.to_string()), (PTR, &this_slot)],
            );
        }
        let mut map = HashMap::new();
        for (position, p) in method.params.iter().enumerate() {
            let raw_index = raw_index_param_ids.contains(&p.id);
            let arg_name = if raw_index {
                // The double view of the raw index: the same Number, in its
                // canonical (plain double) encoding.
                blk.sitofp(I32, &raw_index_register(position), DOUBLE)
            } else {
                param_register(position)
            };
            let number =
                facts_number_params.contains(&p.id) || facts_number_written_params.contains(&p.id);
            let slot = super::arguments::store_param_slot(
                blk,
                p,
                &method_boxed_vars,
                &cross_module.scope_map,
                &arg_name,
            );
            if number {
                shadow_slot_map.remove(&p.id);
            } else if let Some(slot_idx) = shadow_slot_map.get(&p.id).copied() {
                blk.call_void(
                    "js_shadow_slot_bind",
                    &[(I32, &slot_idx.to_string()), (PTR, &slot)],
                );
            }
            map.insert(p.id, slot);
            if index_param_ids.contains(&p.id) {
                // Every route proved the signed-i32 value class before this
                // body. A raw parameter is that value; otherwise every route
                // passes an exact int32 double, which the shared
                // already-guarded conversion reads with one `fptosi`.
                let raw_i32 = if raw_index {
                    raw_index_register(position)
                } else {
                    super::typed_abi::emit_typed_i32_raw_assuming_guarded(blk, &arg_name)
                };
                let i32_slot = blk.alloca(I32);
                blk.store(I32, &raw_i32, &i32_slot);
                index_i32_param_slots.insert(p.id, i32_slot);
            }
        }
        (this_slot, map)
    };
    let entry_param_cells = super::arguments::box_rooted_parameter_slots(
        lf,
        &method.params,
        &method_boxed_vars,
        &cross_module.scope_map,
        &locals,
    );

    let mut local_types: HashMap<u32, perry_hir::types::Type> = module_global_types
        .iter()
        .map(|(k, v)| (*k, v.clone()))
        .collect();
    for p in &method.params {
        local_types.insert(p.id, p.ty.clone());
    }
    // The body's one seed set (`typed_locals::outer_proofs`); no captures.
    let outer_proofs = crate::collectors::typed_locals::outer_proofs(
        None,
        &cross_module.definite_init,
        Some(method.id),
    );
    crate::collectors::typed_locals::seed_local_types(&outer_proofs, &mut local_types);
    if let Some(index) = guarded_clone_param.filter(|_| guarded_undefined_clone) {
        local_types.insert(method.params[index].id, perry_hir::types::Type::Void);
    }

    let clamp_fn_ids: std::collections::HashSet<u32> = cross_module
        .clamp3_functions
        .union(&cross_module.clamp_u8_functions)
        .chain(cross_module.returns_int_functions.iter())
        .copied()
        .collect();
    let flat_const_ids: std::collections::HashSet<u32> =
        cross_module.flat_const_arrays.keys().copied().collect();
    // `--opt-report` (#6952) attribution scope; no-op when off.
    let _life_scope = crate::collectors::life_census::compiling(Some(method.id));
    let _opt_report_scope = crate::opt_report::enter_method_region(
        &format!("{}.{}", class.name, method.name),
        cross_module
            .module_dispatch
            .return_shape_method_class(&class.name, &method.name, method.id)
            .is_some(),
    );
    // Lets the whole-program interval proof shows hold only int32 values.
    let facts_int32_lets = super::facts_int32_locals::lets(
        &cross_module.wpfacts,
        method_body,
        &method_boxed_vars,
        module_globals,
    );
    let mut native_facts = crate::collectors::collect_native_region_fact_graph(
        method_body,
        &[],
        RegionFactInputs {
            flat_const_ids: &flat_const_ids,
            clamp_fn_ids: &clamp_fn_ids,
            arg_dependent_clamp_fn_ids: &cross_module.clamp3_functions,
            boxed_vars: &method_boxed_vars,
            module_globals,
            // #6369: declared types of module-scope bindings this body reads through.
            binding_types: &local_types,
            classes,
            compile_time_constants: &cross_module.compile_time_constants,
            module_dispatch: &cross_module.module_dispatch,
            // #9363: a method body reads the same module-scope views.
            module_global_proven_types: &cross_module.module_global_proven_types,
            proven_int32: &facts_int32_lets,
        },
    );
    crate::collectors::bigint64_locals::refine(
        &mut native_facts,
        method_body,
        &[],
        &cross_module.wpfacts,
    );
    // Closed World 5d: the body's typed locals; the only entry proofs are the
    // facts-proven Number parameters.
    let mut code_unit_locals = std::collections::HashSet::new();
    let facts_number_proofs: HashMap<u32, perry_hir::types::Type> = facts_number_params
        .iter()
        .map(|id| (*id, perry_hir::types::Type::Number))
        .collect();
    let typed_locals = crate::collectors::typed_locals::apply(
        method_body,
        &facts_number_proofs,
        &outer_proofs,
        &method_boxed_vars,
        module_globals,
        &mut native_facts.representation.number_by_construction_locals,
        &mut code_unit_locals,
    );
    let mut facts_number_lets = super::facts_number_locals::facts_number_lets(
        &cross_module.wpfacts,
        method_body,
        &method_boxed_vars,
        module_globals,
    );
    // A written Number parameter is a proven `let` (its root was never bound).
    facts_number_lets.extend(facts_number_written_params.iter().copied());
    super::helpers::drop_number_local_root_slots(&mut shadow_slot_map, &facts_number_lets);
    super::helpers::drop_number_local_root_slots(
        &mut shadow_slot_map,
        native_facts.number_by_construction_locals(),
    );
    let shadow_slot_clears_after_stmt = crate::collectors::collect_shadow_slot_clear_points(
        method_body,
        &shadow_slot_map,
        &cross_module.scope_map,
    );
    let mut index_clone_integer_locals = native_facts.integer_locals().clone();
    index_clone_integer_locals.extend(index_param_ids.iter().copied());
    let index_param_proofs: HashMap<u32, perry_hir::types::Type> = index_param_ids
        .iter()
        .copied()
        .map(|id| (id, perry_hir::types::Type::Int32))
        .collect();

    // Representation-selection context gates (see codegen/function.rs).
    let repsel_flags = crate::expr::RepselContextFlags::for_body(
        method.is_async,
        method.is_generator,
        method.was_plain_async,
    );
    let repsel_allows = repsel_flags.allows_canonical_i32;
    let repsel_str_allows = repsel_flags.allows_canonical_str;
    // #7106: report the structural context exclusion at the `Stmt::Let` site.
    let repsel_context_denial = repsel_flags.canonical_denial;
    let report_denial = repsel_flags.report_denial();
    let repsel_closure_refs = if repsel_allows || repsel_str_allows || report_denial {
        crate::expr::collect_closure_referenced_locals(method_body)
    } else {
        std::collections::HashSet::new()
    };
    let repsel_str_ineligible = if repsel_str_allows || report_denial {
        crate::expr::collect_canonical_str_ineligible_locals(method_body)
    } else {
        std::collections::HashSet::new()
    };

    let mut guarded_param_proofs = index_param_proofs;
    if let Some(index) = guarded_clone_param.filter(|_| guarded_undefined_clone) {
        guarded_param_proofs.insert(method.params[index].id, perry_hir::types::Type::Void);
    }
    if let Some(plan) = pshape_arg_plan {
        // Unlike a source annotation, this overlay is backed by the exact
        // class+shape guard that exclusively routes into `$pshape_args`.
        // Supplying it to property dispatch lets an unannotated (`Any`) JS
        // parameter resolve the declared field before the Ptr<Shape> overlay
        // removes that field access's ordinary IC diamond.
        guarded_param_proofs.extend(plan.args.iter().map(|arg| {
            (
                arg.param_id,
                perry_hir::types::Type::Named(arg.fact.class_name.clone()),
            )
        }));
    }
    let mut reassigned_locals = crate::collectors::reassigned_locals(method_body);
    if let Some(index) = guarded_clone_param.filter(|_| guarded_undefined_clone) {
        // Candidate discovery already rejected every user-authored write and
        // closure capture.  The remaining assignment is TypeScript's lowered
        // optional-parameter prologue (`undefined = undefined`), which cannot
        // invalidate the wrapper's exact-value proof.
        reassigned_locals.remove(&method.params[index].id);
    }
    // R-NUM-CELL (`codegen/facts_number_locals.rs`).
    let facts_number_cells = if method.is_async || method.is_generator {
        HashSet::new()
    } else {
        super::facts_number_locals::facts_number_cells(
            &cross_module.wpfacts,
            method_boxed_vars.iter().copied(),
            [],
            &method.body,
            &cross_module.defaulted_params,
            module_globals,
            &cross_module.scope_map,
        )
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
        source_function: format!("{}.{}", class.name, method.name),
        source_function_slug: crate::expr::native_region_slug(&format!(
            "{}.{}",
            class.name, method.name
        )),
        active_region_id: None,
        byte_view_fallback_loop: false,
        native_facts: &native_facts,
        locals,
        local_types,
        proven_local_types: guarded_param_proofs,
        typed_locals,
        code_unit_locals,
        confined_arrays: &cross_module.definite_init.confined,
        var_proof_scopes: &cross_module.var_proof_scopes,
        confined_array_read: false,
        guarded_discriminant_aliases: std::collections::HashMap::new(),
        module_global_proven_types: &cross_module.module_global_proven_types,
        module_global_transfers: &cross_module.module_global_transfers,
        reassigned_locals,
        index_alias_writers: crate::collectors::spec_abi_sites::index_alias_writers(
            &method.body,
            &method.params,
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
        wpfacts_this: vec![(this_slot.clone(), method.id)],
        this_stack: vec![this_slot],
        super_called_stack: Vec::new(),
        shared_super_scope_active: false,
        lexical_this_uses_derived_binding: None,
        inline_ctor_return: Vec::new(),
        recv_run: None,
        recv_run_store_member: false,
        fn_ctor_run: None,
        new_target_stack: Vec::new(),
        class_stack: vec![class.name.clone()],
        in_static_member: false,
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
        is_async_fn: method.is_async,
        is_strict_fn: true,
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
        boxed_vars: method_boxed_vars,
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
        integer_locals: &index_clone_integer_locals,
        int_valued_i64_locals: native_facts.int_valued_i64_locals(),
        not_bigint_locals: native_facts.not_bigint_locals(),
        number_by_construction_locals: native_facts.number_by_construction_locals(),
        facts_number_locals: &facts_number_lets,
        facts_number_cells: &facts_number_cells,
        facts_int32_locals: &facts_int32_lets,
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
        i32_counter_slots: index_i32_param_slots,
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
            Some(method.id),
        ),
        spec_i32_params: index_param_ids.clone(),
        spec_bool_params: std::collections::HashSet::new(),
        sig_return,
        sig_return_zero_tol,
        sig_record_return,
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
        utf16_cursors: crate::collectors::utf16_cursor_bindings(&method.params, method_body)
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
        trusted_array_param_handles: fast_array_param_ids
            .iter()
            .copied()
            .map(|id| {
                let position = param_position(&method.params, id);
                (id, array_handle_register(position))
            })
            .collect(),
        versioned_indexed_loop_facts: Vec::new(),
        in_rare_loop_copy: false,
        stable_packed_loop_facts: Vec::new(),
        pshape_tower_routable: &cross_module.pshape_tower_routable,
        proven_this,
        guarded_this_class: None,
        proven_shape_params: pshape_arg_plan
            .map(|plan| {
                plan.args
                    .iter()
                    .map(|arg| (arg.param_id, arg.fact.clone()))
                    .collect()
            })
            .unwrap_or_default(),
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
        was_unrolled: method.was_unrolled,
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
        int32_shadow_plan: crate::expr::int32_shadow::plan(method_body),
        int32_shadows: std::collections::HashMap::new(),
        number_shadow_plan: std::collections::HashSet::new(),
        number_shadows: std::collections::HashMap::new(),
        int_twins: crate::expr::int_twin::Twins::of(method_body),
        var_heads: Default::default(),
        int_range_facts: match sig {
            Some(tm) => super::signature_entry::param_range_facts(method, &tm.plan),
            None => Vec::new(),
        },
        next_loop_proof_scope_id: 0,
        nonnegative_integer_locals: nonnegative_param_ids,
        nonnegative_integer_starts: HashSet::new(),
        elided_arguments: HashMap::new(),
        native_rep_records: Vec::new(),
        known_noalias_buffer_locals: native_facts.known_noalias_buffer_locals(),
        sealed_buffer_locals: native_facts.sealed_buffer_locals(),
        late_exposed_buffer_locals: native_facts.late_exposed_buffer_locals(),
        buffer_alias_scopes,
    };

    // Resolve each immutable callback parameter/arity once, before the method
    // body. The runtime answers null unless the actual value is a closure
    // whose declared/rest shape can use this exact call ABI. Exact immutable
    // aliases (`const cb = callback`) reuse the same answer: every successful
    // read has that identity by construction, while a pre-initialisation read
    // throws during `LocalGet` lowering before dispatch is reached.
    let hoisted_callback_calls = crate::collectors::collect_hoisted_callback_calls(method);
    let callback_keys: std::collections::BTreeSet<(u32, usize)> = hoisted_callback_calls
        .iter()
        .map(|call| (call.source_param, call.arity))
        .collect();
    let mut resolved_callback_ptrs = HashMap::new();
    let mut resolved_versioned_callback_ptrs = HashMap::new();
    for (source_param, arity) in callback_keys {
        let Some(source_slot) = ctx.locals.get(&source_param).cloned() else {
            continue;
        };
        let source_box = ctx.block().load(DOUBLE, &source_slot);
        let source_handle = crate::expr::unbox_pointer_or_null(ctx.block(), &source_box);
        let fn_ptr = ctx.block().call(
            PTR,
            "js_closure_resolve_plain_direct_call",
            &[(I64, &source_handle), (I32, &arity.to_string())],
        );
        resolved_callback_ptrs.insert((source_param, arity), fn_ptr);
        let versioned_fn_ptr = ctx.block().call(
            PTR,
            "js_closure_resolve_versioned_loop_direct_call",
            &[(I64, &source_handle), (I32, &arity.to_string())],
        );
        resolved_versioned_callback_ptrs.insert((source_param, arity), versioned_fn_ptr);
    }
    for call in hoisted_callback_calls {
        let Some(fn_ptr) = resolved_callback_ptrs
            .get(&(call.source_param, call.arity))
            .cloned()
        else {
            continue;
        };
        ctx.resolved_plain_callback_targets
            .insert((call.callee_local, call.arity), fn_ptr);
        if let Some(versioned_fn_ptr) = resolved_versioned_callback_ptrs
            .get(&(call.source_param, call.arity))
            .cloned()
        {
            ctx.resolved_versioned_loop_callback_targets
                .insert((call.callee_local, call.arity), versioned_fn_ptr);
        }
    }

    // A standalone constructor reads its target from the runtime cell.
    if method.name != format!("{}_constructor", class.name)
        && perry_hir::analysis::body_reads_new_target(method_body)
    {
        crate::codegen::new_target::bind_own(&mut ctx, None);
    }
    super::arguments::materialize_arguments_object(
        &mut ctx,
        &method.params,
        Some(method_body),
        super::arguments::ArgumentsCallee::Undefined,
        None,
    );
    for p in &method.params {
        crate::expr::int32_shadow::materialize(&mut ctx, p.id)?;
    }

    // Constructors emitted as standalone cross-module LLVM functions (named
    // `<prefix>__<class>_constructor`) must bake the field initializers into
    // their body. At the `new ImportedClass(...)` call site, `lower_new`
    // applies initializers against the imported class stub — which has none
    // — so without this, imported classes construct with all fields left
    // as uninitialized register values (read as NaN-boxed undefined).
    if method.name == format!("{}_default_fields", class.name) {
        crate::lower_call::apply_field_initializers_recursive(
            &mut ctx,
            &class.name,
            crate::lower_call::FieldInitMode::SelfOnly,
        )?;
    }
    let is_constructor_method = method.name == format!("{}_constructor", class.name);
    if is_constructor_method {
        ctx.ctor_receiver = ctx
            .this_stack
            .first()
            .map(|slot| (slot.clone(), class.name.clone()));
        let live_super = crate::expr::super_constructor::requires_live(&ctx, class);
        // #9043: a default-derived chain can reach a dynamic parent through a
        // constructor-free static ancestor (`Leaf -> Mid -> <captured Base>`).
        // Keep the owner of that dynamic edge so this standalone Leaf symbol
        // dispatches through Mid's registered parent, just like direct `new`.
        let dynamic_parent_owner =
            crate::lower_call::default_ctor_dynamic_parent_owner(&ctx, class);
        if class.extends.is_some()
            || class.extends_name.is_some()
            || class.native_extends.is_some()
            || class.extends_expr.is_some()
        {
            // #8648: only a closure in this body can need the RUNTIME cell.
            // An arrow compiles as its own LLVM function and reaches the
            // binding through `js_derived_super_bind_current` /
            // `js_derived_this_check_current`, which read the thread-local
            // stack this push maintains. With no closure here, nothing can
            // perform that lookup, and `bind_derived_this_after_super` uses
            // the local alloca directly -- so the push/pop pair is a
            // thread-local round trip per construction for a cell no one
            // reads. Measured: 1.89x on a two-class `new B(x, y)` loop,
            // 3.14x on `shapes.ts`.
            if crate::collectors::body_contains_closure(method_body) {
                crate::expr::this_super_call::push_shared_super_called_slot(&mut ctx);
                ctx.shared_super_scope_active = true;
            } else {
                crate::expr::this_super_call::push_super_called_slot(&mut ctx);
            }
        }
        // Stage field initializers around the parent body chain so leaf
        // fields can read state set by parent body (Refs #420):
        //   - has extends: apply only ancestors here; self-fields apply
        //     later (after super() in own-body case, after explicit parent
        //     ctor call in no-own-body case).
        //   - no extends: apply all (= just self) here.
        // A no-own-ctor class with a PURELY dynamic parent (`extends_expr`,
        // no `extends_name`) now emits a synthesized dynamic super below —
        // stage its self fields AFTER that call (tail SelfOnly), like any
        // other heritage class, instead of applying them twice.
        // The runtime parent constructor initializes everything above its
        // dynamic edge. Classes from that edge's owner through this leaf are
        // derived and must wait until the synthesized super call below.
        // #11120: a no-own-ctor class whose synthesized `super(...args)` calls
        // a LOCAL ancestor's standalone constructor symbol (below) stages
        // nothing here. That constructor installs the field initializers of
        // every class from the root through itself, so staging the root as
        // well ran it twice ("Cannot initialize a private field twice" for a
        // `#field`); the classes after it are installed by the tail below.
        let local_parent_ctor = if class.constructor.is_none() && dynamic_parent_owner.is_none() {
            synthesized_super_parent(&ctx, class).filter(|parent| {
                !matches!(parent.as_str(), "Readable" | "PassThrough")
                    && ctx
                        .classes
                        .get(parent.as_str())
                        .is_some_and(|pc| pc.constructor.is_some())
            })
        } else {
            None
        };
        // An imported ancestor's symbol installs the fields of its whole chain
        // too, so the classes below it are the ones left for the tail.
        let imported_parent_ctor = synthesized_super_parent(&ctx, class)
            .filter(|_| class.constructor.is_none() && dynamic_parent_owner.is_none())
            .filter(|parent| ctx.imported_class_ctors.contains_key(parent));
        if !live_super
            && dynamic_parent_owner.is_none()
            && local_parent_ctor.is_none()
            && imported_parent_ctor.is_none()
        {
            let init_mode = if class.extends_name.is_some() {
                crate::lower_call::FieldInitMode::AncestorsOnly
            } else if class.extends_expr.is_some() {
                // Dynamic parent (`class X extends someExpr`) with an OWN
                // ctor: the body's `super()` lowering stages the self fields
                // after the parent returns (spec order). Staging `All` here
                // ran every initializer TWICE — silent double side effects
                // for public fields, and a thrown "initialize twice" for
                // private ones (pi's startup died on the mixin pattern).
                // The static ancestor chain of a purely dynamic parent is
                // empty, so AncestorsOnly stages nothing, which is correct:
                // everything above the edge belongs to the runtime parent
                // constructor.
                crate::lower_call::FieldInitMode::AncestorsOnly
            } else {
                crate::lower_call::FieldInitMode::All
            };
            crate::lower_call::apply_field_initializers_recursive(&mut ctx, &class.name, init_mode)
                .with_context(|| {
                    format!(
                        "applying field initializers for '{}' constructor",
                        class.name
                    )
                })?;
        }
        // Refs #420: when a class has no own constructor but extends a parent
        // that DOES have a body, JS spec requires a default ctor that calls
        // `super(...args)` — implicit forward. perry's standalone ctor for
        // such a class previously emitted only field initializers, so the
        // parent's ctor body (e.g. ColumnBuilder's `this.config = {...}`)
        // never ran when called via the cross-module dispatch path. Inject a
        // call to the parent's standalone ctor symbol here, forwarding all
        // args. The walk skips empty-bodied parents (matching the JS spec
        // chain semantics).
        if class.constructor.is_none() && live_super {
            let forwarded: Vec<perry_hir::Expr> = method
                .params
                .iter()
                .filter(|p| !perry_hir::cap_fields::is_cap_field_name(&p.name))
                .map(|p| perry_hir::Expr::LocalGet(p.id))
                .collect();
            let list = crate::expr::super_constructor::forwarded_list(&ctx, class, &method.params);
            crate::expr::checked_super::default_call(&mut ctx, class, &forwarded, list)?;
        }
        if class.constructor.is_none()
            && !live_super
            && (class.extends_name.is_some() || class.extends_expr.is_some())
        {
            let builtin_parent_runtime = builtin_stream_parent_runtime(class);
            let effective_parent_owned = synthesized_super_parent(&ctx, class);
            let effective_parent: Option<&str> = effective_parent_owned.as_deref();
            // Wall 51: a class with a DYNAMIC parent (`extends_expr`, e.g.
            // `class X extends _mod.Parent {}`) must route its synthesized
            // super through the runtime dynamic-parent dispatcher below
            // (`js_fetch_or_value_super` keyed on the decl-time-registered parent
            // value), NOT this inline static-symbol call — the parent's
            // standalone ctor symbol lives under a different module prefix and
            // the static call would target the wrong/empty symbol, so the parent
            // ctor never ran and inherited fields stayed undefined. Skip the
            // inline path for dynamic-parent classes.
            if let Some(pname) = effective_parent.filter(|_| dynamic_parent_owner.is_none()) {
                let pname_owned = pname.to_string();
                let node_stream_kind = if matches!(pname_owned.as_str(), "Readable" | "PassThrough")
                {
                    node_stream_parent_kind(ctx.classes, class)
                } else {
                    None
                };
                if let Some(kind) = node_stream_kind {
                    let undef_lit =
                        crate::nanbox::double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
                    let opts_box = method
                        .params
                        .first()
                        .and_then(|param| ctx.locals.get(&param.id).cloned())
                        .map(|slot| ctx.block().load(DOUBLE, &slot))
                        .unwrap_or_else(|| undef_lit.clone());
                    let this_box = match ctx.this_stack.last().cloned() {
                        Some(slot) => ctx.block().load(DOUBLE, &slot),
                        None => undef_lit.clone(),
                    };
                    let runtime_fn = match kind {
                        "readable" => "js_node_stream_readable_subclass_init",
                        "duplex" => "js_node_stream_duplex_subclass_init",
                        "transform" => "js_node_stream_transform_subclass_init",
                        "passthrough" => "js_node_stream_passthrough_subclass_init",
                        _ => unreachable!("node stream parent kind {}", kind),
                    };
                    ctx.block().call(
                        DOUBLE,
                        runtime_fn,
                        &[(DOUBLE, &this_box), (DOUBLE, &opts_box)],
                    );
                } else {
                    // Resolve the standalone-ctor symbol name. Prefer the
                    // local class table (same module) for an inline call;
                    // fall back to imported_class_ctors for cross-module.
                    let (ctor_sym, param_count) = if let Some(pclass) =
                        ctx.classes.get(&pname_owned).copied()
                    {
                        if pclass.constructor.is_some() {
                            // Local class with own ctor — use the per-module-prefix
                            // standalone symbol, same one compile_method emits.
                            let module_prefix = ctx.strings.module_prefix().to_string();
                            let sym =
                                crate::symbol_names::constructor(&module_prefix, &pname_owned);
                            let pcount = pclass
                                .constructor
                                .as_ref()
                                .map(|c| c.params.len())
                                .unwrap_or(0);
                            (sym, pcount)
                        } else if let Some(ctor) =
                            ctx.imported_class_ctors.get(&pname_owned).cloned()
                        {
                            (ctor.symbol, ctor.param_count)
                        } else {
                            // The walk stops at a class without a constructor
                            // only at a dynamic edge, which has its own arm.
                            anyhow::bail!(
                                "default constructor of '{}' has no parent constructor to call: '{pname_owned}'",
                                class.name
                            );
                        }
                    } else if let Some(ctor) = ctx.imported_class_ctors.get(&pname_owned).cloned() {
                        (ctor.symbol, ctor.param_count)
                    } else {
                        // #6469: the walk terminated at a native Error-family
                        // base with no callable ctor symbol — `class X extends
                        // Error {}` with no own ctor anywhere (effect's
                        // `makeException` shape). The static-`new` path bakes
                        // the spec default Error-init at the call site (#573,
                        // `lower_call/new.rs`); this standalone ctor is the
                        // only body the DYNAMIC construct replay runs, so
                        // without the same init `new <classValue>("msg")`
                        // produced a message-less instance and every effect
                        // error printed "An error has occurred". Delegate to a
                        // runtime helper (rather than open-coding like the
                        // static arm) because the forwarding params here are
                        // undefined-padded — the helper applies the spec's
                        // "If message is not undefined" guard so an absent arg
                        // doesn't shadow `Error.prototype.message` with an own
                        // undefined.
                        if matches!(
                            pname_owned.as_str(),
                            "Error"
                                | "TypeError"
                                | "RangeError"
                                | "ReferenceError"
                                | "SyntaxError"
                                | "URIError"
                                | "EvalError"
                                | "AggregateError"
                        ) {
                            let undef_lit = crate::nanbox::double_literal(f64::from_bits(
                                crate::nanbox::TAG_UNDEFINED,
                            ));
                            let msg_box = method
                                .params
                                .first()
                                .and_then(|p| ctx.locals.get(&p.id).cloned())
                                .map(|slot| ctx.block().load(DOUBLE, &slot))
                                .unwrap_or_else(|| undef_lit.clone());
                            let options_box = method
                                .params
                                .get(1)
                                .and_then(|p| ctx.locals.get(&p.id).cloned())
                                .map(|slot| ctx.block().load(DOUBLE, &slot))
                                .unwrap_or_else(|| undef_lit.clone());
                            let this_box = ctx
                                .this_stack
                                .last()
                                .cloned()
                                .map(|slot| ctx.block().load(DOUBLE, &slot))
                                .unwrap_or_else(|| undef_lit.clone());
                            let blk = ctx.block();
                            blk.call_void(
                                "js_error_subclass_default_init_with_options",
                                &[
                                    (DOUBLE, &this_box),
                                    (DOUBLE, &msg_box),
                                    (DOUBLE, &options_box),
                                ],
                            );
                        }
                        ("".to_string(), 0)
                    };
                    if !ctor_sym.is_empty() {
                        let undef_lit = crate::nanbox::double_literal(f64::from_bits(
                            crate::nanbox::TAG_UNDEFINED,
                        ));
                        // Forward this method's params, padding with undefined if
                        // the parent expects more.
                        let mut forwarded: Vec<String> = Vec::with_capacity(param_count);
                        for (i, p) in method.params.iter().enumerate() {
                            if i >= param_count {
                                break;
                            }
                            let slot = ctx.locals.get(&p.id).cloned();
                            if let Some(slot) = slot {
                                forwarded.push(ctx.block().load(DOUBLE, &slot));
                            } else {
                                forwarded.push(undef_lit.clone());
                            }
                        }
                        while forwarded.len() < param_count {
                            forwarded.push(undef_lit.clone());
                        }
                        // Load `this` from the this_stack.
                        let this_slot = ctx.this_stack.last().cloned();
                        let this_box = if let Some(ref slot) = this_slot {
                            ctx.block().load(DOUBLE, slot)
                        } else {
                            undef_lit.clone()
                        };
                        let ctor_param_types: Vec<crate::types::LlvmType> = std::iter::once(DOUBLE)
                            .chain(forwarded.iter().map(|_| DOUBLE))
                            .collect();
                        let mut ctor_args: Vec<(crate::types::LlvmType, &str)> =
                            Vec::with_capacity(1 + forwarded.len());
                        ctor_args.push((DOUBLE, &this_box));
                        for la in &forwarded {
                            ctor_args.push((DOUBLE, la.as_str()));
                        }
                        // Synthesized default-ctor forwarding to an imported parent
                        // ctor: discard the return (parent override does not
                        // replace `this`). Declared DOUBLE to match the symbol's
                        // real signature (see codegen/mod.rs).
                        ctx.pending_declares
                            .push((ctor_sym.clone(), DOUBLE, ctor_param_types));
                        let parent_result = ctx.block().call(DOUBLE, &ctor_sym, &ctor_args);
                        if let Some(this_slot) = this_slot {
                            let current_this = ctx.block().load(DOUBLE, &this_slot);
                            let bound_this = ctx.block().call(
                                DOUBLE,
                                "js_ctor_return_override",
                                &[
                                    (DOUBLE, &current_this),
                                    (DOUBLE, &parent_result),
                                    (crate::types::I32, "0"),
                                ],
                            );
                            ctx.block().store(DOUBLE, &bound_this, &this_slot);
                        }
                    }
                }
            }
            if let Some(runtime_fn) = builtin_parent_runtime {
                let undef_lit =
                    crate::nanbox::double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
                let opts = method
                    .params
                    .first()
                    .and_then(|param| ctx.locals.get(&param.id).cloned())
                    .map(|slot| ctx.block().load(DOUBLE, &slot))
                    .unwrap_or_else(|| undef_lit.clone());
                let this_box = ctx
                    .this_stack
                    .last()
                    .cloned()
                    .map(|slot| ctx.block().load(DOUBLE, &slot))
                    .unwrap_or_else(|| undef_lit.clone());
                ctx.block()
                    .call(DOUBLE, runtime_fn, &[(DOUBLE, &this_box), (DOUBLE, &opts)]);
            }

            // Wall 51: a no-own-ctor class with a DYNAMIC / cross-module parent
            // (`class X extends _mod.Parent {}`, captured as `extends_expr`) that
            // the inline walk above could NOT resolve to a local/imported ctor
            // symbol (the auto-optimize / standalone build compiles each nested
            // module with the parent absent from `ctx.classes` /
            // `imported_class_ctors`, resolving it purely as a runtime dynamic
            // parent). Without an emitted super-call the parent ctor never runs
            // and inherited `this.<field> = …` writes are lost — Next.js route
            // matchers (`class PagesRouteMatcher extends _mod.RouteMatcher {}`)
            // left every `this.definition` undefined, so `matcher.definition
            // .pathname` threw. Forward this synthesized ctor's params to the
            // runtime dynamic-parent super dispatcher, mirroring the explicit
            // `Expr::SuperCall` dynamic-parent path in `expr/this_super_call.rs`.
            let parent_is_uncallable_builtin = dynamic_parent_owner
                .as_deref()
                .and_then(|owner| ctx.classes.get(owner).copied())
                .and_then(|owner| owner.extends_name.as_deref())
                .map(crate::expr::is_other_builtin_constructor_name)
                .unwrap_or(false)
                && dynamic_parent_owner
                    .as_deref()
                    .and_then(|owner| ctx.classes.get(owner).copied())
                    .and_then(|owner| owner.extends_name.as_deref())
                    != Some("SharedArrayBuffer");
            if builtin_parent_runtime.is_none()
                && dynamic_parent_owner.is_some()
                && !parent_is_uncallable_builtin
                && let Some(cid) = dynamic_parent_owner
                    .as_deref()
                    .and_then(|owner| ctx.class_ids.get(owner))
                    .copied()
                    .filter(|c| *c != 0)
            {
                let undef_lit =
                    crate::nanbox::double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
                let mut lowered_args: Vec<String> = Vec::with_capacity(method.params.len());
                for p in &method.params {
                    if let Some(slot) = ctx.locals.get(&p.id).cloned() {
                        lowered_args.push(ctx.block().load(DOUBLE, &slot));
                    } else {
                        lowered_args.push(undef_lit.clone());
                    }
                }
                let parent_val = ctx.block().call(
                    DOUBLE,
                    "js_get_dynamic_parent_value",
                    &[(crate::types::I32, &cid.to_string())],
                );
                let (args_ptr, args_len) = if lowered_args.is_empty() {
                    ("null".to_string(), "0".to_string())
                } else {
                    let buf_reg = ctx.func.alloca_entry_array(DOUBLE, lowered_args.len());
                    for (i, a_val) in lowered_args.iter().enumerate() {
                        let slot = ctx
                            .block()
                            .gep(DOUBLE, &buf_reg, &[(I64, &format!("{}", i))]);
                        ctx.block().store(DOUBLE, a_val, &slot);
                    }
                    let ptr_reg = ctx.block().next_reg();
                    ctx.block().emit_raw(format!(
                        "{} = getelementptr [{} x double], ptr {}, i64 0, i64 0",
                        ptr_reg,
                        lowered_args.len(),
                        buf_reg
                    ));
                    (ptr_reg, lowered_args.len().to_string())
                };
                let this_box = match ctx.this_stack.last().cloned() {
                    Some(slot) => ctx.block().load(DOUBLE, &slot),
                    None => undef_lit.clone(),
                };
                let nt_save = crate::rooting::new_target_save_for_super(&mut ctx);
                let construct_site = crate::expr::new_dynamic::construct_site(&mut ctx);
                let parent_result = ctx.block().call(
                    DOUBLE,
                    "js_class_value_super_construct_site",
                    &[
                        (DOUBLE, &parent_val),
                        (DOUBLE, &this_box),
                        (crate::types::PTR, &args_ptr),
                        (I64, &args_len),
                        (crate::types::PTR, &construct_site),
                    ],
                );
                if let Some(save) = nt_save.as_ref() {
                    crate::rooting::new_target_restore(&mut ctx, save);
                }
                if let Some(this_slot) = ctx.this_stack.last().cloned() {
                    let current_this = ctx.block().load(DOUBLE, &this_slot);
                    let bound_this = ctx.block().call(
                        DOUBLE,
                        "js_ctor_return_override",
                        &[
                            (DOUBLE, &current_this),
                            (DOUBLE, &parent_result),
                            (crate::types::I32, "0"),
                        ],
                    );
                    ctx.block().store(DOUBLE, &bound_this, &this_slot);
                }
            }

            // #11193: the implicit `super(...args)` of a no-own-ctor class whose
            // ctor-less chain ends at an exotic built-in (`class R extends
            // RegExp {}`) is the built-in's own Construct with this class as
            // newTarget — exactly what the inline `new R()` lowering and an
            // explicit `super()` emit (`js_builtin_subclass_construct`). This
            // standalone symbol is the body every dynamic construct replays
            // (`new (R as any)(…)`, `Reflect.construct`, and a species
            // `Construct` such as RegExp `split`), and it skipped the base as an
            // uncallable builtin, so those got a plain object with no
            // `[[RegExpMatcher]]` / buffer / typed-array slots.
            if builtin_parent_runtime.is_none()
                && local_parent_ctor.is_none()
                && let Some(base) = crate::lower_call::exotic_builtin_base_in_chain(&ctx, class)
            {
                let base = base.to_string();
                let undef_lit =
                    crate::nanbox::double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
                let mut forwarded: Vec<String> = Vec::with_capacity(method.params.len());
                for fp in &method.params {
                    match ctx.locals.get(&fp.id).cloned() {
                        Some(slot) => {
                            let loaded = ctx.block().load(DOUBLE, &slot);
                            forwarded.push(loaded);
                        }
                        None => forwarded.push(undef_lit.clone()),
                    }
                }
                let (args_ptr, args_len) = if forwarded.is_empty() {
                    ("null".to_string(), "0".to_string())
                } else {
                    let buf = ctx.func.alloca_entry_array(DOUBLE, forwarded.len());
                    for (index, value) in forwarded.iter().enumerate() {
                        let slot = ctx.block().gep(DOUBLE, &buf, &[(I64, &index.to_string())]);
                        ctx.block().store(DOUBLE, value, &slot);
                    }
                    let ptr = ctx.block().next_reg();
                    ctx.block().emit_raw(format!(
                        "{} = getelementptr [{} x double], ptr {}, i64 0, i64 0",
                        ptr,
                        forwarded.len(),
                        buf
                    ));
                    (ptr, forwarded.len().to_string())
                };
                let class_id = ctx
                    .class_ids
                    .get(&class.name)
                    .copied()
                    .unwrap_or(0)
                    .to_string();
                let name_idx = ctx.strings.intern(&base);
                let entry = ctx.strings.entry(name_idx);
                let name_bytes = format!("@{}", entry.bytes_global);
                let name_len = entry.byte_len.to_string();
                let constructed = ctx.block().call(
                    DOUBLE,
                    "js_builtin_subclass_construct",
                    &[
                        (crate::types::I32, &class_id),
                        (crate::types::PTR, &name_bytes),
                        (I64, &name_len),
                        (crate::types::PTR, &args_ptr),
                        (I64, &args_len),
                    ],
                );
                if let Some(this_slot) = ctx.this_stack.last().cloned() {
                    ctx.block().store(DOUBLE, &constructed, &this_slot);
                }
            }

            // #10300: a no-own-ctor class whose chain reaches one of the native
            // bases perry stamps onto the INSTANCE (`EventEmitter`, `Map`/`Set`,
            // `Event`/`CustomEvent`, `AsyncLocalStorage`, ...) gets that surface
            // from the inline `new` lowering
            // (`native_instance_base_in_chain` in lower_call/new.rs). This
            // STANDALONE `<class>_constructor` symbol never emitted it — and it
            // is the body every CROSS-MODULE `new` and every dynamic construct
            // replay runs. So `export class KeyHandler extends EventEmitter {}`
            // constructed from another module came back bare and
            // `handler.on("keypress", ...)` threw "on is not a function"
            // (@opentui/core's `InternalKeyHandler`, reached from opencode's
            // TUI). Same walk, same helper, same spec position: after the
            // implicit `super(...args)`, before this class's own field
            // initializers.
            //
            // No double-init: the inline path only routes a class through this
            // symbol when it has its OWN constructor (`force_ctor_call`), and
            // the walk stops at any ancestor that owns construction, so exactly
            // one emitter of the base init exists per construction.
            //
            // `Array` is deliberately excluded: its base init reads the
            // forwarded value as a LENGTH, and this synthesized symbol's
            // params are compiler-generated `__forward_arg<i>` slots padded by
            // the caller — nothing a `new Sub()` site actually wrote. Feeding
            // them to `js_array_subclass_init_args` turned `new Sub()` into a
            // 9-element array. The inline `new` path keeps owning Array.
            if let Some(base) = crate::lower_call::native_instance_base_in_chain(&ctx, class)
                .filter(|base| !matches!(base, crate::lower_call::NativeInstanceBase::Array))
            {
                let undef_lit =
                    crate::nanbox::double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
                let this_box = match ctx.this_stack.last().cloned() {
                    Some(slot) => ctx.block().load(DOUBLE, &slot),
                    None => undef_lit.clone(),
                };
                // The implicit derived ctor is `constructor(...args) {
                // super(...args) }`, so forward this synthesized symbol's params
                // just as the inline path forwards the call site's arguments.
                let mut forwarded: Vec<String> = Vec::with_capacity(method.params.len());
                for fp in &method.params {
                    match ctx.locals.get(&fp.id).cloned() {
                        Some(slot) => {
                            let loaded = ctx.block().load(DOUBLE, &slot);
                            forwarded.push(loaded);
                        }
                        None => forwarded.push(undef_lit.clone()),
                    }
                }
                crate::lower_call::emit_native_instance_base_init(
                    &mut ctx, base, &this_box, &forwarded,
                );
            }

            // The synthesized default derived constructor has now completed
            // its implicit `super(...arguments)` path.  Publish that fact to
            // both this standalone function and any arrow closures before
            // evaluating the class's own instance fields.
            crate::expr::this_super_call::bind_derived_this_after_super(&mut ctx)?;

            // Apply self field initializers AFTER the parent body chain has
            // run, so they can read state set by the parent body (e.g. drizzle's
            // PgText.enumValues = this.config.enumValues — this.config is set
            // in Column body via super-chain). Refs #420.
            // #11120: after a LOCAL ancestor's constructor symbol ran, every
            // class below it is still uninstalled — ctor-less intermediates
            // included.
            let post_init_mode = match (
                dynamic_parent_owner,
                local_parent_ctor.or(imported_parent_ctor),
            ) {
                (Some(owner), _) => crate::lower_call::FieldInitMode::FromInclusive(owner),
                (None, Some(parent)) => {
                    crate::lower_call::FieldInitMode::BetweenExclusiveTo(parent)
                }
                // No constructor above: only the root's fields are staged.
                (None, None) => crate::lower_call::FieldInitMode::AfterRoot,
            };
            crate::lower_call::apply_field_initializers_recursive(
                &mut ctx,
                &class.name,
                post_init_mode,
            )
            .with_context(|| {
                format!(
                    "applying self field initializers for '{}' constructor",
                    class.name
                )
            })?;
        }
    }

    // ECMAScript TDZ-on-`this`: a DERIVED constructor whose body never calls
    // `super()` leaves `this` uninitialized, so the implicit `return this`
    // throws ReferenceError. The inline `new` path enforces this in
    // `lower_new`; mirror it here for the standalone constructor-symbol path
    // — the DEFAULT when `force_ctor_call` routes `new C(...)` through the
    // shared `<class>_constructor` symbol instead of inlining. Without this,
    // `class A extends Array { constructor() {} }; new A()` constructs
    // silently instead of throwing. The predicate combination matches the
    // inline path verbatim (closure-`super()` suppresses; a value-bearing
    // `return` takes the return-override path).
    // Refs class/subclass/builtin-objects/*/super-must-be-called.
    let ctor_no_super_throw = is_constructor_method
        && (class.extends.is_some()
            || class.extends_name.is_some()
            || class.native_extends.is_some()
            || class.extends_expr.is_some())
        && class.constructor.as_ref().is_some_and(|ctor| {
            !crate::lower_call::ctor_body_calls_super(&ctor.body)
                && !crate::lower_call::ctor_body_closure_calls_super(&ctor.body)
                && !crate::lower_call::ctor_body_has_value_return(&ctor.body)
        });
    // Standalone constructor symbols use the same internal completion slot as
    // an inlined `new`: every explicit/bare return funnels to one block, where
    // constructor return-override semantics are applied against the CURRENT
    // `this` binding. This matters for a derived `super()` whose base returns
    // a replacement object — an implicit/bare return must publish that object
    // to the caller, not `undefined` (which would make the caller retain its
    // original pre-super allocation).
    let standalone_ctor_return = if is_constructor_method && !ctor_no_super_throw {
        let result_slot = ctx.func.alloca_entry(DOUBLE);
        let undef = crate::nanbox::double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
        ctx.block().store(DOUBLE, &undef, &result_slot);
        let after_idx = ctx.new_block("standalone.ctor.return.after");
        let target = crate::expr::InlineCtorReturn {
            result_slot,
            after_label: ctx.block_label(after_idx),
            is_derived: class.extends.is_some()
                || class.extends_name.is_some()
                || class.native_extends.is_some()
                || class.extends_expr.is_some(),
            family_run: None,
            this_replaced: false,
            bind_watch: None,
        };
        ctx.inline_ctor_return.push(target.clone());
        Some((target, after_idx))
    } else {
        None
    };
    // #10812: throw a catchable RangeError before the native stack runs out.
    crate::expr::numeric_order::parameters_ready(&mut ctx, &method.params);
    let stack_guard_site = crate::expr::stack_guard::emit_stack_guard(&mut ctx);
    crate::expr::agent_ptr::begin_activation(&mut ctx);
    if !is_constructor_method {
        super::direct_body::enter(&mut ctx, class, method);
    }
    super::facts_number_locals::emit_param_witnesses(
        &mut ctx,
        &facts_number_params,
        &facts_number_written_params,
    );
    super::facts_rep::bind_params(&mut ctx, &facts_number_params, &facts_number_written_params);
    if !method.is_async && !method.is_generator {
        ctx.method_home_local = crate::expr::super_method::elided_method_home(&ctx, method_body);
    }
    // R-TA-HOLD: never in an async/generator method or its generator owner.
    let resumable = method.is_async || method.is_generator || generator_owner;
    crate::expr::ta_hold::install(&mut ctx, &method.params, method_body, resumable);
    if ctor_no_super_throw {
        ctx.block()
            .call(DOUBLE, "js_throw_reference_error_this_before_super", &[]);
        ctx.block().unreachable();
    } else if method.is_async {
        stmt::lower_async_rejecting_stmts(&mut ctx, method_body).with_context(|| {
            format!(
                "lowering async body of method '{}::{}'",
                class.name, method.name
            )
        })?;
    } else {
        // N2: the held suffix of a plain method body (`stmt::fn_base`).
        if !is_constructor_method && !method.is_generator {
            stmt::fn_base::plan(&mut ctx, method_body);
        }
        stmt::lower_stmts(&mut ctx, method_body).with_context(|| {
            format!("lowering body of method '{}::{}'", class.name, method.name)
        })?;
        stmt::fn_base::finish(&mut ctx);
    }
    debug_assert_eq!(
        ctx.leaf_checked_copy_depth, 0,
        "a checked loop copy was left open"
    );

    // #8648: pre-#8630 this symbol ended in `ret undefined`, and every caller
    // maps `undefined` onto its own receiver. Returning `this` instead flipped
    // the callers' `js_ctor_return_override` check from never-taken to
    // always-taken — a cross-crate call that runs the typed-array, buffer,
    // callable, Proxy, arguments and array probes before answering "yes, an
    // object" and handing back the value the caller already held. Publish only
    // when a replacement `this` can actually exist.
    let publishes_this = standalone_ctor_return.is_some()
        && (crate::expr::super_constructor::requires_live(&ctx, class)
            || crate::lower_call::ctor_chain_can_replace_this(ctx.classes, &class.name));
    if let Some((target, after_idx)) = standalone_ctor_return.as_ref() {
        let _ = ctx
            .inline_ctor_return
            .pop()
            .expect("standalone constructor return target");
        if !ctx.block().is_terminated() {
            ctx.block().br(&target.after_label);
        }
        ctx.current_block = *after_idx;
        if target.is_derived {
            crate::expr::this_super_call::load_completed_this(&mut ctx);
            let raw = ctx.block().load(DOUBLE, &target.result_slot);
            let binding = ctx.super_called_stack.last().cloned();
            crate::lower_call::check_derived_completion(&mut ctx, class, binding, &raw);
        }
        crate::verify_facts::life_measure::ctor_return(&mut ctx, &target.result_slot)?;
    }

    if !ctx.block().is_terminated()
        && let Some(r) = ctx.sig_record_return
    {
        // A completion without `return` is the absent record.
        super::record_sig::lower_return(&mut ctx, r, None)?;
    }
    if !ctx.block().is_terminated() && ctx.sig_return == Some(super::FactsRep::I32) {
        // P2: the facts prove an I32 entry never completes normally.
        let undef = crate::nanbox::double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
        super::signature_entry::witness_return(&mut ctx, super::FactsRep::I32, &undef);
        ctx.block().unreachable();
    }
    if !ctx.block().is_terminated() {
        let undef = crate::nanbox::double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
        let return_value =
            if let Some((target, _)) = standalone_ctor_return.as_ref().filter(|_| publishes_this) {
                let raw = ctx.block().load(DOUBLE, &target.result_slot);
                let this_value = ctx
                    .this_stack
                    .last()
                    .cloned()
                    .map(|slot| ctx.block().load(DOUBLE, &slot))
                    .unwrap_or_else(|| undef.clone());
                crate::lower_call::emit_ctor_return_override(
                    &mut ctx,
                    &this_value,
                    &raw,
                    target.is_derived,
                )
            } else {
                undef.clone()
            };
        if ctx.shared_super_scope_active {
            ctx.block().call_void("js_derived_super_scope_pop", &[]);
        }
        if method.is_async {
            let handle = ctx
                .block()
                .call(I64, "js_promise_resolved", &[(DOUBLE, &undef)]);
            let boxed = crate::expr::nanbox_pointer_inline_pub(ctx.block(), &handle);
            ctx.block().ret(DOUBLE, &boxed);
        } else {
            ctx.block().ret(DOUBLE, &return_value);
        }
    }
    crate::expr::agent_ptr::finish_activation(&mut ctx);
    crate::expr::stack_guard::finish_stack_guard(&mut ctx, stack_guard_site);
    crate::expr::ta_hold::prove_regions(&mut ctx)?;
    crate::expr::ta_resolve::prove_uses(&mut ctx)?;
    let artifacts = take_lowered_fn_artifacts(&mut ctx);
    drop(ctx);

    // Under native roots, ordinary `force_inline` is intentionally only an
    // LLVM hint: running the inliner after statepoint rewriting duplicates
    // relocation scaffolding.  Exact-receiver leaves are different.  Once the
    // body has actually been lowered, admit only compact bodies to the early
    // inliner so direct method chains can flatten without guessing from HIR
    // statement count.  Indexed clones are already admitted above and
    // pshape-argument clones do not carry an exact receiver proof.
    if is_pshape_clone && !index_admitted && !method.is_async && !method.is_generator {
        let callable_worker = llmod.callable_worker;
        let lowered = llmod
            .function_mut(lowered_function_index)
            .expect("just-lowered method function");
        if callable_worker {
            lowered.defer_self_preinline(method.body.len());
        } else if super::helpers::guarded_specialization_admits_preinline(
            lowered.estimated_ir_bytes(),
            method.body.len(),
        ) {
            lowered.pre_statepoint_inline = true;
            lowered.guarded_preinline = true;
        }
    }
    // The primary body of an ordinary method joins the early inliner when the
    // facts close a call site over it (`closed_targets`) and it fits the same
    // budget. Clones and wrappers are excluded; async and generator bodies
    // are state machines.
    if !is_pshape_clone
        && !index_admitted
        && !arguments_length_clone
        && !ptr_array_cache_clone
        && !guarded_undefined_clone
        && !pshape_arg_clone
        && !generator_owner
        && !method.is_async
        && !method.is_generator
        && !method.was_plain_async
    {
        let callable_worker = llmod.callable_worker;
        let lowered = llmod
            .function_mut(lowered_function_index)
            .expect("just-lowered method function");
        if callable_worker {
            lowered.defer_self_closed_target(method.body.len());
        } else {
            lowered.closed_target_preinline =
                super::helpers::guarded_specialization_admits_preinline(
                    lowered.estimated_ir_bytes(),
                    method.body.len(),
                );
        }
    }
    publish_lowered_fn_artifacts(llmod, artifacts);
    // The Phase 5a and nonnegative-index clones are purely additive: the
    // public symbol (and its trampoline/forwarder, if any) belongs to the
    // primary invocation. Emitting it again here would define that symbol
    // twice.
    if let Some(param_index) = guarded_undefined_param.filter(|_| !guarded_undefined_clone) {
        emit_guarded_undefined(llmod, method, &family_name, &llvm_name, param_index);
    } else if !arguments_length_clone
        && !is_index_clone
        && !guarded_undefined_clone
        && !pshape_arg_clone
        && !ptr_array_cache_clone
    {
        if let Some(kind) = typed_public_trampoline {
            emit_public_typed(llmod, method, &public_llvm_name, &llvm_name, kind);
        } else if force_generic_body {
            if let Some(params) = cross_module
                .nonnegative_index_methods
                .get(&(class.name.clone(), method.name.clone()))
            {
                let wrapper_name = if is_pshape_clone {
                    &family_name
                } else {
                    &public_llvm_name
                };
                let expected_class_id = *class_ids
                    .get(&class.name)
                    .expect("method class has a runtime class id");
                let keys_global = cross_module
                    .class_keys_globals
                    .get(&class.name)
                    .expect("method class has a canonical keys global");
                let falsy_default = (!is_pshape_clone)
                    .then_some(guarded_falsy_field_default.as_ref())
                    .flatten();
                emit_guarded_nonnegative_index(
                    llmod,
                    method,
                    wrapper_name,
                    &llvm_name,
                    params,
                    GuardedReceiver {
                        expected_class_id,
                        expected_keys_global: keys_global,
                    },
                    falsy_default,
                );
            } else {
                emit_public_generic(llmod, method, &public_llvm_name, &llvm_name);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lowered_function_artifacts_are_published_as_one_unit() {
        let mut llmod = LlModule::new(crate::codegen::default_target_triple());
        llmod.birth_table_counter = 3;
        let mut scopes = llmod.buffer_alias_scope_allocator();
        let first = scopes.allocate();
        let second = scopes.allocate();
        assert_eq!(second, first + 3, "a scope owns three metadata ids");

        publish_lowered_fn_artifacts(
            &mut llmod,
            LoweredFnArtifacts {
                ic_globals: vec!["perry_ic_9890".to_string()],
                typed_parse_rodata: vec![
                    "@issue_9890_rodata = private constant i64 9890".to_string(),
                ],
                birth_table_end: 11,
                pending_helpers: vec![],
                pending_declares: vec![("js_issue_9890".to_string(), DOUBLE, vec![I64])],
                buffer_alias_scopes: scopes,
                native_rep_records: Vec::new(),
            },
        );

        assert_eq!(llmod.birth_table_counter, 11);
        assert_eq!(llmod.buffer_alias_scopes(), &[first, second]);
        assert_eq!(llmod.allocate_metadata_id(), second + 3);
        let ir = llmod.to_ir();
        assert!(ir.contains("@perry_ic_9890 ="), "{ir}");
        assert!(
            ir.contains("@issue_9890_rodata = private constant i64 9890"),
            "{ir}"
        );
        assert!(llmod.is_declared("js_issue_9890"));
    }
}
