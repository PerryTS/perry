//! Closure-body compilation. Split out of `codegen.rs` (now
//! `codegen/mod.rs`). Only contains `compile_closure`.

use crate::collectors::hir_facts::RegionFactInputs;
use std::collections::{HashMap, HashSet};

use anyhow::{Context, Result, anyhow};

use crate::collectors::{collect_let_ids, collect_ref_ids_in_stmts};
use crate::expr::FnCtx;
use crate::module::LlModule;
use crate::stmt;
use crate::strings::StringPool;
use crate::types::{DOUBLE, I1, I32, I64, LlvmType, PTR};

pub(crate) use super::closure_captures::emit_typed_capture_guard;
use super::closure_captures::{load_typed_capture, supports as capture_values_supported};
use super::opts::CrossModuleCtx;
use super::typed_abi::{
    TypedFunctionTrampolineKind, TypedParamRep, generic_closure_body_name,
    lower_typed_f64_body_with_seed_locals_and_reps, lower_typed_i1_body_with_seed_locals,
    lower_typed_i32_body_with_seed_locals, lower_typed_string_body_with_seed_locals,
    typed_f64_closure_capture_reps, typed_f64_closure_name, typed_i1_closure_capture_reps,
    typed_i1_closure_name, typed_i32_closure_capture_reps, typed_i32_closure_name,
    typed_param_reps_for_params, typed_string_closure_capture_reps, typed_string_closure_name,
};
use super::typed_entry::{EntryArgGuard, emit_tiered_entry_dispatch, typed_entry_arg_guard};

mod trampoline;
use trampoline::emit_typed_closure_trampoline_fast_value;

fn emit_public_typed_closure_trampoline(
    llmod: &mut LlModule,
    func_id: perry_hir::types::FuncId,
    closure_expr: &perry_hir::Expr,
    module_prefix: &str,
    generic_body_name: &str,
    kind: TypedFunctionTrampolineKind,
    capture_reps: &[TypedParamRep],
) -> Result<()> {
    let params = match closure_expr {
        perry_hir::Expr::Closure { params, .. } => params,
        _ => {
            return Err(anyhow!(
                "emit_public_typed_closure_trampoline: expected Expr::Closure"
            ));
        }
    };
    let public_name = crate::fn_info::closure_body_symbol(module_prefix, func_id);
    let typed_name = match kind {
        TypedFunctionTrampolineKind::F64 => typed_f64_closure_name(&public_name),
        TypedFunctionTrampolineKind::I32 => typed_i32_closure_name(&public_name),
        TypedFunctionTrampolineKind::I1 => typed_i1_closure_name(&public_name),
        TypedFunctionTrampolineKind::StringRef => typed_string_closure_name(&public_name),
    };
    let arg_reps = match kind {
        TypedFunctionTrampolineKind::F64 => typed_param_reps_for_params(params)
            .unwrap_or_else(|| vec![TypedParamRep::F64; params.len()]),
        TypedFunctionTrampolineKind::I32 => typed_param_reps_for_params(params)
            .unwrap_or_else(|| vec![TypedParamRep::I32; params.len()]),
        TypedFunctionTrampolineKind::I1 => typed_param_reps_for_params(params)
            .unwrap_or_else(|| vec![TypedParamRep::I1; params.len()]),
        TypedFunctionTrampolineKind::StringRef => typed_param_reps_for_params(params)
            .unwrap_or_else(|| vec![TypedParamRep::StringRef; params.len()]),
    };
    let raw_captures = matches!(kind, TypedFunctionTrampolineKind::F64)
        && capture_values_supported(params, capture_reps);
    let typed_name = if raw_captures {
        super::closure_captures::name(&typed_name)
    } else {
        typed_name
    };
    let arg_names: Vec<String> = params.iter().map(|p| format!("%arg{}", p.id)).collect();
    let llvm_params = crate::expr::body_call::js_body_params(arg_names.iter().cloned());
    let capture_header = crate::target_layout::closure_header_size_bytes(&llmod.target_triple);
    let preinline =
        raw_captures && super::closure_captures::fits_preinline_budget(llmod, &typed_name);
    let wf = llmod.define_function(&public_name, DOUBLE, llvm_params);
    wf.pre_statepoint_inline = preinline;
    let _ = wf.create_block("entry");

    let (entry_values, guards) = {
        let blk = wf.block_mut(0).unwrap();
        let mut values = arg_names.clone();
        let mut guards: Vec<EntryArgGuard> = arg_names
            .iter()
            .zip(arg_reps.iter())
            .map(|(arg, rep)| typed_entry_arg_guard(blk, *rep, arg))
            .collect();
        // Captures obey the same actual-value admission as arguments. Plain
        // Numbers need only the ordered tier; boxed int32s and numeric NaNs
        // retain the full second tier. No capture annotation is a proof.
        for (idx, rep) in capture_reps.iter().enumerate() {
            let bits = load_entry_capture_word(blk, capture_header, idx);
            let value = blk.bitcast_i64_to_double(&bits);
            guards.push(typed_entry_arg_guard(blk, *rep, &value));
            values.push(value);
        }
        (values, guards)
    };
    emit_tiered_entry_dispatch(
        wf,
        "typed_closure_public",
        &entry_values,
        &guards,
        None,
        &mut |blk, values| {
            emit_typed_closure_trampoline_fast_value(
                blk,
                kind,
                &typed_name,
                &values[..arg_names.len()],
                &arg_reps,
                if raw_captures {
                    &values[arg_names.len()..]
                } else {
                    &[]
                },
            )
        },
        &mut |blk| {
            // The generic body is this entry's own continuation: it gets the
            // receiver this entry was given.
            crate::expr::body_call::emit_js_body_call(
                blk,
                crate::expr::body_call::JsBody::Symbol(generic_body_name),
                crate::expr::body_call::JS_BODY_CALLEE,
                crate::expr::body_call::JS_BODY_THIS,
                &arg_names,
            )
        },
    );
    Ok(())
}

/// R-CLOSURE-SIG: the second symbol of a typed closure. With `typed_body`
/// the body is `C$sig` and this emits the public `C`, the boxed entry the
/// dispatcher and every untyped call enter: it passes its parameters through
/// and returns the result as a JS value. Otherwise the body kept the public
/// name and this emits `C$sig` as a forwarder to it.
fn emit_closure_sig_pair(
    llmod: &mut LlModule,
    public: &str,
    sig: &super::FactsSignature,
    params: &[(LlvmType, String)],
    typed_body: bool,
) {
    let sig_name = super::signature_entry::closure_sig_name(public);
    let ret_ty = super::signature_entry::sig_llvm_ty(sig.ret);
    let (name, callee, ty, callee_ty) = if typed_body {
        (public.to_string(), sig_name, DOUBLE, ret_ty)
    } else {
        (sig_name, public.to_string(), ret_ty, DOUBLE)
    };
    let wf = llmod.define_function(&name, ty, params.to_vec());
    if !typed_body {
        wf.linkage = "internal".to_string();
    }
    let blk = wf.create_block("entry");
    let args: Vec<(LlvmType, &str)> = params.iter().map(|(t, v)| (*t, v.as_str())).collect();
    let value = blk.call(callee_ty, &callee, &args);
    let value = match (sig.ret == super::FactsRep::I32, typed_body) {
        (true, true) => blk.sitofp(I32, &value, DOUBLE),
        (true, false) => blk.fptosi(DOUBLE, &value, I32),
        _ => value,
    };
    blk.ret(ty, &value);
}

/// Capture word `index` of the running closure (`%this_closure`), one inline
/// load at entry. The body's own capture layout puts `index` in range: every
/// closure that reaches this body was born for it with every slot filled
/// (`crate::stmt::binding_cell`).
pub(super) fn load_entry_capture_word(
    blk: &mut crate::block::LlBlock,
    header_size: u64,
    index: usize,
) -> String {
    let offset = header_size + 8 * index as u64;
    let addr = blk.add(I64, "%this_closure", &offset.to_string());
    let ptr = blk.inttoptr(I64, &addr);
    blk.load(I64, &ptr)
}

pub(super) fn compile_typed_string_closure(
    llmod: &mut LlModule,
    func_id: perry_hir::types::FuncId,
    closure_expr: &perry_hir::Expr,
    module_prefix: &str,
    module_local_types: &HashMap<u32, perry_hir::types::Type>,
) -> Result<()> {
    let (params, body) = match closure_expr {
        perry_hir::Expr::Closure { params, body, .. } => (params, body),
        _ => {
            return Err(anyhow!(
                "compile_typed_string_closure: expected Expr::Closure"
            ));
        }
    };

    let generic_name = crate::fn_info::closure_body_symbol(module_prefix, func_id);
    let llvm_name = typed_string_closure_name(&generic_name);
    let mut llvm_params: Vec<(LlvmType, String)> = Vec::with_capacity(params.len() + 1);
    llvm_params.push((I64, "%this_closure".to_string()));
    let param_reps = typed_param_reps_for_params(params).ok_or_else(|| {
        anyhow!(
            "typed-string closure '{}' has unsupported parameter",
            func_id
        )
    })?;
    llvm_params.extend(
        params
            .iter()
            .zip(param_reps.iter())
            .map(|(p, rep)| (rep.llvm_ty(), format!("%arg{}", p.id))),
    );
    let capture_header = crate::target_layout::closure_header_size_bytes(&llmod.target_triple);
    let lf = llmod.define_function(&llvm_name, I64, llvm_params);
    lf.linkage = "internal".to_string();
    lf.force_inline = true;
    let _ = lf.create_block("entry");
    let _verify_body = crate::verify_facts::body_scope(&lf.name);
    crate::verify_facts::raw_body_entry(lf, func_id);

    let value = {
        let blk = lf.block_mut(0).unwrap();
        let mut seed_locals = HashMap::new();
        if let Some(captures) = typed_string_closure_capture_reps(closure_expr, module_local_types)
        {
            for (idx, (id, rep)) in captures.iter().enumerate() {
                seed_locals.insert(*id, load_typed_capture(blk, capture_header, idx, *rep));
            }
        }
        lower_typed_string_body_with_seed_locals(blk, params, body, seed_locals)?
    };
    lf.block_mut(0).unwrap().ret(I64, &value);
    Ok(())
}

pub(super) fn compile_typed_f64_closure(
    llmod: &mut LlModule,
    func_id: perry_hir::types::FuncId,
    closure_expr: &perry_hir::Expr,
    module_prefix: &str,
    module_local_types: &HashMap<u32, perry_hir::types::Type>,
) -> Result<()> {
    let (params, body) = match closure_expr {
        perry_hir::Expr::Closure { params, body, .. } => (params, body),
        _ => return Err(anyhow!("compile_typed_f64_closure: expected Expr::Closure")),
    };

    super::closure_captures::compile(
        llmod,
        func_id,
        closure_expr,
        module_prefix,
        module_local_types,
    )?;
    let generic_name = crate::fn_info::closure_body_symbol(module_prefix, func_id);
    let llvm_name = typed_f64_closure_name(&generic_name);
    let mut llvm_params: Vec<(LlvmType, String)> = Vec::with_capacity(params.len() + 1);
    llvm_params.push((I64, "%this_closure".to_string()));
    let param_reps = typed_param_reps_for_params(params)
        .ok_or_else(|| anyhow!("typed-f64 closure '{}' has unsupported parameter", func_id))?;
    llvm_params.extend(
        params
            .iter()
            .zip(param_reps.iter())
            .map(|(p, rep)| (rep.llvm_ty(), format!("%arg{}", p.id))),
    );
    let capture_header = crate::target_layout::closure_header_size_bytes(&llmod.target_triple);
    let lf = llmod.define_function(&llvm_name, DOUBLE, llvm_params);
    lf.linkage = "internal".to_string();
    lf.force_inline = true;
    let _ = lf.create_block("entry");
    let _verify_body = crate::verify_facts::body_scope(&lf.name);
    crate::verify_facts::raw_body_entry(lf, func_id);

    let value = {
        let blk = lf.block_mut(0).unwrap();
        let mut seed_locals = HashMap::new();
        let mut seed_reps = HashMap::new();
        if let Some(captures) = typed_f64_closure_capture_reps(closure_expr, module_local_types) {
            for (idx, (id, rep)) in captures.iter().enumerate() {
                seed_locals.insert(*id, load_typed_capture(blk, capture_header, idx, *rep));
                seed_reps.insert(*id, *rep);
            }
        }
        lower_typed_f64_body_with_seed_locals_and_reps(blk, params, body, seed_locals, seed_reps)?
    };
    lf.block_mut(0).unwrap().ret(DOUBLE, &value);
    Ok(())
}

pub(super) fn compile_typed_i1_closure(
    llmod: &mut LlModule,
    func_id: perry_hir::types::FuncId,
    closure_expr: &perry_hir::Expr,
    module_prefix: &str,
    module_local_types: &HashMap<u32, perry_hir::types::Type>,
) -> Result<()> {
    let (params, body) = match closure_expr {
        perry_hir::Expr::Closure { params, body, .. } => (params, body),
        _ => return Err(anyhow!("compile_typed_i1_closure: expected Expr::Closure")),
    };

    let generic_name = crate::fn_info::closure_body_symbol(module_prefix, func_id);
    let llvm_name = typed_i1_closure_name(&generic_name);
    let param_reps = typed_param_reps_for_params(params)
        .ok_or_else(|| anyhow!("typed-i1 closure '{}' has unsupported parameter", func_id))?;
    let mut llvm_params: Vec<(LlvmType, String)> = Vec::with_capacity(params.len() + 1);
    llvm_params.push((I64, "%this_closure".to_string()));
    llvm_params.extend(
        params
            .iter()
            .zip(param_reps.iter())
            .map(|(p, rep)| (rep.llvm_ty(), format!("%arg{}", p.id))),
    );
    let capture_header = crate::target_layout::closure_header_size_bytes(&llmod.target_triple);
    let lf = llmod.define_function(&llvm_name, I1, llvm_params);
    lf.linkage = "internal".to_string();
    lf.force_inline = true;
    let _ = lf.create_block("entry");
    let _verify_body = crate::verify_facts::body_scope(&lf.name);
    crate::verify_facts::raw_body_entry(lf, func_id);

    let value = {
        let blk = lf.block_mut(0).unwrap();
        let mut seed_locals = HashMap::new();
        let mut seed_reps = HashMap::new();
        if let Some(captures) = typed_i1_closure_capture_reps(closure_expr, module_local_types) {
            for (idx, (id, rep)) in captures.iter().enumerate() {
                seed_locals.insert(*id, load_typed_capture(blk, capture_header, idx, *rep));
                seed_reps.insert(*id, *rep);
            }
        }
        lower_typed_i1_body_with_seed_locals(blk, params, body, seed_locals, seed_reps)?
    };
    lf.block_mut(0).unwrap().ret(I1, &value);
    Ok(())
}

pub(super) fn compile_typed_i32_closure(
    llmod: &mut LlModule,
    func_id: perry_hir::types::FuncId,
    closure_expr: &perry_hir::Expr,
    module_prefix: &str,
    module_local_types: &HashMap<u32, perry_hir::types::Type>,
) -> Result<()> {
    let (params, body) = match closure_expr {
        perry_hir::Expr::Closure { params, body, .. } => (params, body),
        _ => return Err(anyhow!("compile_typed_i32_closure: expected Expr::Closure")),
    };

    let generic_name = crate::fn_info::closure_body_symbol(module_prefix, func_id);
    let llvm_name = typed_i32_closure_name(&generic_name);
    let mut llvm_params: Vec<(LlvmType, String)> = Vec::with_capacity(params.len() + 1);
    llvm_params.push((I64, "%this_closure".to_string()));
    let param_reps = typed_param_reps_for_params(params)
        .ok_or_else(|| anyhow!("typed-i32 closure '{}' has unsupported parameter", func_id))?;
    llvm_params.extend(
        params
            .iter()
            .zip(param_reps.iter())
            .map(|(p, rep)| (rep.llvm_ty(), format!("%arg{}", p.id))),
    );
    let capture_header = crate::target_layout::closure_header_size_bytes(&llmod.target_triple);
    let lf = llmod.define_function(&llvm_name, I32, llvm_params);
    lf.linkage = "internal".to_string();
    lf.force_inline = true;
    let _ = lf.create_block("entry");
    let _verify_body = crate::verify_facts::body_scope(&lf.name);
    crate::verify_facts::raw_body_entry(lf, func_id);

    let value = {
        let blk = lf.block_mut(0).unwrap();
        let mut seed_locals = HashMap::new();
        if let Some(captures) = typed_i32_closure_capture_reps(closure_expr, module_local_types) {
            for (idx, (id, rep)) in captures.iter().enumerate() {
                seed_locals.insert(*id, load_typed_capture(blk, capture_header, idx, *rep));
            }
        }
        lower_typed_i32_body_with_seed_locals(blk, params, body, seed_locals)?
    };
    lf.block_mut(0).unwrap().ret(I32, &value);
    Ok(())
}

/// Compile a closure body as a top-level LLVM function.
///
/// Signature: the JS body ABI (`expr::body_call::js_body_params`),
/// `double perry_closure_<modprefix>__<func_id>(i64 this_closure, i64
/// js_this, double arg0, double arg1, …)`. The first parameter is the
/// closure pointer (raw i64), the second the receiver bits (still read from
/// the implicit-`this` cell, stage 1); the remaining params are the
/// closure's own declared parameters.
///
/// Inside the body, captured variables (`closure.captures`) are mapped
/// to capture indices and accessed via the runtime
/// `js_closure_get/set_capture_f64(this_closure, idx)` calls. The
/// `closure_captures` field on `FnCtx` carries the LocalId → capture
/// index map; `current_closure_ptr` carries the closure pointer SSA
/// value name.
/// The [`ReturnedCapture`](crate::fn_info::ReturnedCapture) of a closure body
/// that is exactly `return <captured binding>`, decided from the maps the
/// body's own `LocalGet` lowering reads (`expr/literals_vars.rs`): an unboxed
/// capture is the capture word itself; a boxed one is its cell's value, at
/// the binding's scope slot (`scope_env::access::read_bits`) or at a JSValue
/// box's offset 0 (`emit_box_read`). A binding that may still be in its dead
/// zone needs no exclusion: its cell then holds `TAG_TDZ`, which the runtime
/// reader declines, so the call throws as the body would. A compiler-private
/// i32/i1 control cell is not a JSValue cell and gets no fact, nor does a
/// read that marks a sole-owned string held (`expr::string_read_marks_held`):
/// that body is more than its loads.
fn returned_capture(
    ctx: &FnCtx<'_>,
    body: &[perry_hir::Stmt],
) -> Option<crate::fn_info::ReturnedCapture> {
    let [perry_hir::Stmt::Return(Some(perry_hir::Expr::LocalGet(id)), _)] = body else {
        return None;
    };
    let &index = ctx.closure_captures.get(id)?;
    if ctx.pod_records.contains_key(id)
        || ctx.module_globals.contains_key(id)
        || crate::expr::string_read_marks_held(ctx, *id)
    {
        return None;
    }
    if !ctx.boxed_vars.contains(id) {
        return Some(crate::fn_info::ReturnedCapture { index, cell: 0 });
    }
    // R-INT-CELL: an int cell's word is not a value; no fact hands it out.
    if crate::expr::is_compiler_private_async_i32_control_local(ctx, *id)
        || crate::expr::is_compiler_private_async_i1_control_local(ctx, *id)
        || crate::scope_env::int_cell::is_int_cell(ctx, *id)
    {
        return None;
    }
    let offset = crate::scope_env::access::slot(ctx, *id)
        .map_or(0, |slot| crate::scope_env::access::slot_offset(slot.index));
    Some(crate::fn_info::ReturnedCapture {
        index,
        cell: offset + 1,
    })
}

/// The module tables a closure body reads.
pub(crate) struct ClosureTables<'a> {
    pub(crate) func_names: &'a HashMap<u32, String>,
    pub(crate) strings: &'a mut StringPool,
    pub(crate) classes: &'a HashMap<String, &'a perry_hir::Class>,
    pub(crate) methods: &'a HashMap<(String, String), String>,
    pub(crate) module_globals: &'a HashMap<u32, String>,
    pub(crate) import_function_prefixes: &'a HashMap<String, String>,
    pub(crate) enums: &'a crate::EnumTable,
    pub(crate) static_field_globals: &'a HashMap<(String, String), String>,
    pub(crate) class_ids: &'a HashMap<String, u32>,
    pub(crate) func_signatures: &'a HashMap<u32, (usize, bool, bool)>,
    pub(crate) func_synthetic_arguments: &'a std::collections::HashSet<u32>,
    pub(crate) module_prefix: &'a str,
    pub(crate) module_boxed_vars: &'a std::collections::HashSet<u32>,
    /// #6369: receiver-type oracle (module-wide `Stmt::Let` types, unfiltered).
    /// Seeds `FnCtx.local_types` so a binding captured from an enclosing scope
    /// keeps its declared type at its read sites. NOT the typed-ABI capture
    /// map — the typed closure clones take `module_local_types` instead.
    pub(crate) module_receiver_types: &'a HashMap<u32, perry_hir::types::Type>,
    /// Reassignments from every executable body in the module. Captured locals
    /// inherit module-wide receiver types, so their invalidation scope must be
    /// module-wide too.
    pub(crate) module_rebinds: &'a crate::collectors::spec_abi_sites::ModuleRebinds,
    /// Module-wide `immutable binding -> (closure func_id, param count)` facts;
    /// already filtered by the reassignment oracle at the collection site.
    pub(crate) immutable_closure_bindings: &'a HashMap<u32, (u32, usize, bool)>,
    pub(crate) closure_rest_params: &'a HashMap<u32, usize>,
    pub(crate) cross_module: &'a CrossModuleCtx<'a>,
}

pub(super) fn compile_closure(
    llmod: &mut LlModule,
    func_id: perry_hir::types::FuncId,
    closure_expr: &perry_hir::Expr,
    ClosureTables {
        func_names,
        strings,
        classes,
        methods,
        module_globals,
        import_function_prefixes,
        enums,
        static_field_globals,
        class_ids,
        func_signatures,
        func_synthetic_arguments,
        module_prefix,
        module_boxed_vars,
        module_receiver_types,
        module_rebinds,
        immutable_closure_bindings,
        closure_rest_params,
        cross_module,
    }: ClosureTables<'_>,
    trusted_box_captures: bool,
    versioned_loop_callback: bool,
    // A continuation of an async or generator wrapper's body
    // (`LlFunction::continuation`).
    continuation: bool,
) -> Result<()> {
    // Destructure the closure expression. We trust that the caller
    // passes only `Expr::Closure` here (from `collect_closures_*`).
    let (
        params,
        body,
        captures,
        captures_this,
        captures_new_target,
        enclosing_class,
        is_arrow,
        is_async,
        is_generator,
        is_strict,
    ) = match closure_expr {
        perry_hir::Expr::Closure {
            params,
            body,
            captures,
            captures_this,
            captures_new_target,
            enclosing_class,
            is_arrow,
            is_async,
            is_generator,
            is_strict,
            ..
        } => (
            params,
            body,
            captures,
            *captures_this,
            *captures_new_target,
            enclosing_class.clone(),
            *is_arrow,
            *is_async,
            *is_generator,
            *is_strict,
        ),
        _ => return Err(anyhow!("compile_closure: expected Expr::Closure")),
    };
    // R-ARGC: this body takes the argument count in its trailing slot. Its
    // one caller is its generic entry: every direct closure call excludes a
    // body with a rest or `arguments` slot.
    let counted_params;
    let counts_arguments = super::arguments::reads_only_argument_count(params, body);
    let params = if counts_arguments {
        counted_params = super::arguments::count_params(params);
        &counted_params
    } else {
        params
    };

    let private_resume_frame =
        crate::expr::private_resume_frame::is_entry(llmod, module_prefix, func_id);
    let private_async_resume_frame =
        crate::expr::private_resume_frame::is_async_entry(llmod, module_prefix, func_id);
    // A LocalId is module-unique, but a closure can only observe ids referenced
    // or declared in its own body (plus its parameters/capture list). Older
    // code cloned the complete module-wide boxed/type/reassignment tables into
    // every closure's FnCtx. Generated bundles contain thousands of closures,
    // making that O(closures * module locals) in both time and retained memory.
    // Build the precise key set once and project each global oracle through it.
    // A closure region (`split_regions`): its parameter types are what its
    // only caller proved at the call, and it has this one body.
    let region_closure = cross_module.region_closures.contains(&func_id)
        && !trusted_box_captures
        && !versioned_loop_callback;
    let region_proofs: HashMap<u32, perry_hir::types::Type> = if region_closure {
        params
            .iter()
            .filter(|p| {
                matches!(
                    p.ty,
                    perry_hir::types::Type::String
                        | perry_hir::types::Type::Number
                        | perry_hir::types::Type::Boolean
                        | perry_hir::types::Type::Array(_)
                )
            })
            .map(|p| (p.id, p.ty.clone()))
            .collect()
    } else {
        HashMap::new()
    };
    let region_number_params: HashSet<u32> = region_proofs
        .iter()
        .filter(|(_, t)| matches!(t, perry_hir::types::Type::Number))
        .map(|(id, _)| *id)
        .collect();
    let mut closure_referenced_ids: HashSet<u32> = HashSet::new();
    collect_ref_ids_in_stmts(body, &mut closure_referenced_ids);
    let mut closure_declared_ids: HashSet<u32> = HashSet::new();
    collect_let_ids(body, &mut closure_declared_ids);
    let mut closure_relevant_ids = closure_referenced_ids.clone();
    closure_relevant_ids.extend(closure_declared_ids.iter().copied());
    closure_relevant_ids.extend(params.iter().map(|p| p.id));
    closure_relevant_ids.extend(captures.iter().copied());

    let public_llvm_name = if private_resume_frame {
        crate::expr::private_resume_frame::symbol(module_prefix, func_id)
    } else {
        crate::fn_info::closure_body_symbol(module_prefix, func_id)
    };
    if counts_arguments {
        llmod.note_fn_info(&public_llvm_name, |info| info.argument_count = true);
    }
    let typed_public_trampoline = if cross_module.typed_f64_closures.contains(&func_id) {
        Some(TypedFunctionTrampolineKind::F64)
    } else if cross_module.typed_i32_closures.contains(&func_id) {
        Some(TypedFunctionTrampolineKind::I32)
    } else if cross_module.typed_i1_closures.contains(&func_id) {
        Some(TypedFunctionTrampolineKind::I1)
    } else if cross_module.typed_string_closures.contains(&func_id) {
        Some(TypedFunctionTrampolineKind::StringRef)
    } else {
        None
    };
    let ordinary_body_name = if typed_public_trampoline.is_some() {
        generic_closure_body_name(&public_llvm_name)
    } else {
        public_llvm_name.clone()
    };
    // R-CLOSURE-SIG (`signature_entry::select_closures`): the ordinary body
    // is `C$sig`, returning in its signature's representation, behind the
    // boxed public entry emitted below. A body variant that cannot be typed
    // (a resume frame, a continuation) keeps its body and gets a `C$sig`
    // forwarder, so every typed call still links.
    let closure_sig = cross_module
        .closure_signatures
        .get(&func_id)
        .filter(|_| !trusted_box_captures && !versioned_loop_callback);
    let sig_body = closure_sig.filter(|_| {
        typed_public_trampoline.is_none()
            && !private_resume_frame
            && !private_async_resume_frame
            && !continuation
            && !counts_arguments
            && !is_async
            && !is_generator
    });
    let llvm_name = if versioned_loop_callback {
        format!("{ordinary_body_name}$trusted_boxes$versioned_loop")
    } else if trusted_box_captures {
        format!("{ordinary_body_name}$trusted_boxes")
    } else if sig_body.is_some() {
        super::signature_entry::closure_sig_name(&public_llvm_name)
    } else {
        ordinary_body_name
    };

    // Param list: the JS body ABI (`i64 %this_closure, i64 %js_this`), then
    // each param as double. The private versioned-loop clone reuses its
    // proven-unused first callback parameter for the caller's stack context,
    // so its ABI and register footprint stay identical to the ordinary
    // trusted clone.
    let llvm_params = crate::expr::private_resume_frame::abi_params(
        params,
        private_resume_frame,
        private_async_resume_frame,
    );

    let ic_base = llmod.ic_counter;
    let buffer_alias_scopes = llmod.buffer_alias_scope_allocator();
    let closure_function_index = llmod.function_count();
    let entry_params = llvm_params.clone();
    let lf = llmod.define_function(
        &llvm_name,
        super::signature_entry::sig_llvm_ty(sig_body.map_or(super::FactsRep::Boxed, |s| s.ret)),
        llvm_params,
    );
    if sig_body.is_some() {
        lf.linkage = "internal".to_string();
    }
    lf.private_resume_entry = private_resume_frame || private_async_resume_frame;
    lf.continuation = continuation;
    // #7908: closures live outside `hir.functions`, so they do not pass
    // through `codegen/function.rs`, which applies this same collector result
    // to ordinary functions. Without propagating the bit here, bounded
    // indirect-call admission is computed correctly but never reaches
    // `new_site_is_in_loop` while the closure body is emitted.
    lf.alloc_hot = cross_module.alloc_hot_functions.contains(&func_id);
    if typed_public_trampoline.is_some() || trusted_box_captures {
        lf.linkage = "internal".to_string();
    }

    // #10906: a non-arrow closure with its OWN `this` binding (a function
    // expression, or an object-literal method — the closed-shape literal path
    // lowers every method to exactly this) binds the receiver once, at entry, into a rooted
    // `this` slot that every `Expr::This` loads — what OrdinaryCallBindThis does, and what a
    // class method gets from `%this_arg`. The sloppy conversion (nullish ->
    // globalThis, primitive -> wrapper) then also runs once, so `this === this`
    // holds for a primitive receiver instead of boxing a fresh wrapper per read.
    //
    // Async and generator bodies bind it the same way: such a body runs ONCE
    // per call (it returns a promise or a generator object), and the step
    // closures that do run across resumptions capture the receiver lexically
    // (the generator transform sets their `captures_this`). Arrows have
    // lexical `this`, which is `captures_this`'s job.
    let entry_bound_this = !captures_this
        && enclosing_class.is_none()
        && !is_arrow
        && perry_hir::analysis::body_reads_dynamic_this(body);

    // gh #6206 / #6081: closures/arrows compiled WITHOUT a shadow frame left
    // their pointer-typed params/locals invisible to the exact-roots copying
    // minor (production skips the conservative native-stack scan), so an
    // evacuating GC fired mid-body swept values reachable only from the
    // closure's own frame — the referrer then read freed-and-reused memory.
    // Emit the same frame the top-level function path gets (function.rs).
    // #10663: decided before any statement is lowered.
    crate::codegen::helpers::decide_straight_line_store_outline(lf, body);
    let mut shadow_slot_map = if super::helpers::precise_root_analysis_enabled() {
        let flat_const_ids: std::collections::HashSet<u32> =
            cross_module.flat_const_arrays.keys().copied().collect();
        let m = crate::scope_env::compact_root_slots(
            cross_module
                .closure_writes
                .pointer_locals(params, body, &flat_const_ids),
            &cross_module.scope_map,
        );
        // #7208: reserve one slot per CAPTURED `this` / `new.target`, exactly
        // as `codegen/method.rs:316` and `:1344` do with their `+ 1`.
        //
        // Both are `blk.alloca(DOUBLE)` holding a heap receiver for the WHOLE
        // closure body, read by every `ctx.this_stack.last()` consumer. Without
        // a reserved index there is nothing to bind them to, so an evacuating
        // minor neither marked nor rewrote them and every load below a
        // collection point named from-space. The in-tree note further down
        // ("the `this` / `new.target` capture reads ... run in the entry-block
        // prologue, ahead of any statement that could collect") justifies the
        // timing of the READ; it says nothing about the lifetime of the SLOT,
        // which spans the body.
        let capture_root_slots =
            u32::from(captures_this || enclosing_class.is_some() || entry_bound_this)
                + u32::from(captures_new_target);
        lf.enable_shadow_frame(m.len() as u32 + capture_root_slots);
        m
    } else {
        std::collections::HashMap::new()
    };

    let _ = lf.create_block("entry");
    let _verify_body = crate::verify_facts::body_scope(&lf.name);
    crate::verify_facts::raw_body_entry(lf, func_id);
    // The caller of a versioned loop's callback keeps raw handles and relies on
    // the signal its inline arms give before any runtime call.
    let _cold = (!versioned_loop_callback).then(|| crate::verify_facts::cold_body(lf, func_id));

    let versioned_loop_deopt_context = versioned_loop_callback.then(|| {
        let scratch_param = params
            .first()
            .expect("versioned-loop callback selection requires a scratch parameter");
        let scratch_arg = format!("%arg{}", scratch_param.id);
        let blk = lf.block_mut(0).expect("closure body has an entry block");
        let context_bits = blk.bitcast_double_to_i64(&scratch_arg);
        blk.inttoptr(I64, &context_bits)
    });

    let mut closure_boxed_vars: HashSet<u32> = closure_relevant_ids
        .iter()
        .filter(|id| module_boxed_vars.contains(id))
        .flat_map(|id| cross_module.scope_map.with_capture_key(*id))
        .collect();
    super::arguments::add_arguments_mapped_boxes(params, Some(body), &mut closure_boxed_vars);
    // The region proofs that hold for the whole body: the parameter is never
    // rebound (a Number one also normalized at entry, below).
    let mut region_entry_proofs: HashMap<u32, perry_hir::types::Type> = if region_closure {
        let mut m = crate::collectors::typed_locals::stable_param_proofs(
            &region_proofs,
            body,
            &closure_boxed_vars,
        );
        let rebound = crate::collectors::reassigned_locals(body);
        for id in &region_number_params {
            if !closure_boxed_vars.contains(id)
                && !rebound.contains(id)
                && !crate::collectors::has_any_mutation(body, *id)
            {
                m.insert(*id, perry_hir::types::Type::Number);
            }
        }
        m
    } else {
        HashMap::new()
    };

    // R-CLOSURE-SIG parameters: the parameters the whole-program facts prove
    // Number on every entry bind as a function's do (`compile_function`):
    // one raw double for the whole body, witnessed at entry in check mode.
    // A versioned-loop clone's first parameter is its scratch context, and a
    // resume frame's parameters are its frame's.
    let facts_number_params: HashSet<u32> =
        if versioned_loop_callback || private_resume_frame || private_async_resume_frame {
            HashSet::new()
        } else {
            super::facts_number_locals::facts_number_params(
                &cross_module.wpfacts,
                params,
                body,
                &closure_boxed_vars,
            )
        };
    for id in &facts_number_params {
        region_entry_proofs
            .entry(*id)
            .or_insert(perry_hir::types::Type::Number);
    }
    // R-CLOSURE-LETS: the closure's own `let`s take the facts' Number and
    // int32 proofs exactly as a function body's do (`codegen/function.rs`).
    // wpfacts' node for a binding takes every write through the declaring
    // body and every closure capturing it, so a plain local of this body is
    // the same object as a function's. Boxed bindings and the bindings this
    // closure captures keep their cells (R-NUM-CELL); `collect_let_ids`
    // stops at expressions, so a nested closure's `let`s are its own. A
    // versioned-loop clone, a resume frame, a generator wrapper and an async
    // body keep their locals generic (resumable or scratch state).
    let closure_lets_proven = !(versioned_loop_callback
        || private_resume_frame
        || private_async_resume_frame
        || is_async
        || is_generator
        || cross_module.local_generator_funcs.contains(&func_id)
        || cross_module.async_step_closures.contains(&func_id));
    // The Number parameters the body also writes are proven `let`s of it,
    // under the same condition.
    let facts_number_written_params = super::facts_number_locals::facts_number_written_params(
        &cross_module.wpfacts,
        params,
        body,
        &closure_boxed_vars,
        !closure_lets_proven,
    );

    // Allocate slots for the closure's own params (captures don't get
    // alloca slots — they're accessed via the runtime).
    let locals: HashMap<u32, String> = {
        let blk = lf.block_mut(0).unwrap();
        let mut map = HashMap::new();
        let mut number_params: HashSet<u32> = HashSet::new();
        number_params.extend(
            region_entry_proofs
                .iter()
                .filter(|(_, t)| matches!(t, perry_hir::types::Type::Number))
                .map(|(id, _)| *id),
        );
        for p in params {
            let arg_name = crate::expr::private_resume_frame::parameter_value(
                blk,
                params,
                p.id,
                private_resume_frame,
                private_async_resume_frame,
            );
            let slot = super::arguments::store_param_slot(
                blk,
                p,
                &closure_boxed_vars,
                &cross_module.scope_map,
                &arg_name,
            );
            if let Some(slot_idx) = shadow_slot_map.get(&p.id).copied().filter(|_| {
                !number_params.contains(&p.id) && !facts_number_written_params.contains(&p.id)
            }) {
                blk.call_void(
                    "js_shadow_slot_bind",
                    &[(I32, &slot_idx.to_string()), (PTR, &slot)],
                );
            }
            map.insert(p.id, slot);
        }
        map
    };

    // Start with the closure's own params as local_types, then
    // merge in the module-wide map so captured-from-outer ids have
    // their types available inside the body. Without this, closures
    // that capture an array `items` and do `items.length` miss the
    // typed fast path and return undefined.
    let mut local_types: HashMap<u32, perry_hir::types::Type> = params
        .iter()
        .map(|p| {
            (
                p.id,
                if versioned_loop_callback {
                    perry_hir::types::Type::Any
                } else {
                    p.ty.clone()
                },
            )
        })
        .collect();
    for id in &closure_relevant_ids {
        if let Some(ty) = module_receiver_types.get(id) {
            local_types.entry(*id).or_insert_with(|| ty.clone());
        }
    }
    // The body's one seed set: captured-local proofs (5d) met with the
    // definite-assignment facts (`typed_locals::outer_proofs`).
    let outer_proofs = crate::collectors::typed_locals::outer_proofs(
        cross_module.capture_type_proofs.get(&func_id),
        &cross_module.definite_init,
        Some(func_id),
    );
    crate::collectors::typed_locals::seed_local_types(&outer_proofs, &mut local_types);

    // Build the capture map: each captured LocalId gets the index it
    // occupies in the closure's capture array. Identical logic to the
    // `compute_auto_captures` helper used by the closure creation site
    // — they MUST agree on the slot indices, otherwise the body reads
    // captures from the wrong slots. Sorting the auto-detected ids
    // gives deterministic indexing across both call sites.
    //
    // Filter module globals out of the explicit captures list — same
    // reason as in `compute_auto_captures` (closures auto-load module
    // globals through `@perry_global_*`). Without this, the body and
    // creation sites disagree on capture indices and a globalized
    // block-scoped let captured by a closure ends up with a
    // value-instead-of-box-pointer in its capture slot.
    let auto_captures = crate::type_analysis::compute_auto_captures_with_globals(
        params,
        body,
        captures,
        module_globals,
        &cross_module.scope_map,
    );
    let mut closure_captures: HashMap<u32, u32> = auto_captures
        .iter()
        .enumerate()
        .map(|(i, id)| (*id, i as u32))
        .collect();
    // Every member of a captured scope group reads through the group's one
    // capture slot.
    for (i, rep) in auto_captures.iter().enumerate() {
        for member in cross_module.scope_map.members(*rep) {
            closure_captures.insert(*member, i as u32);
        }
    }

    // `this` capture. Object-literal methods get `captures_this=true`
    // AND the creation site (lower_object_literal) patches a reserved
    // capture slot at index `auto_captures.len()` with the containing
    // object pointer. At function entry we read that slot and store it
    // into the `this` alloca so `Expr::This` loads the real receiver.
    //
    // Arrow-in-class leftover path (`enclosing_class.is_some()` without
    // the object-literal patch) keeps the old 0.0 sentinel — reads
    // return a bogus value but don't crash.
    // #7208: the two reserved indices sit immediately above the local slots,
    // mirroring `method.rs`'s single `this_shadow_slot_idx`. Bound INLINE right
    // after each store, in the same entry block, so the store dominates the
    // bind — an entry-setup hoist would make the slot active while the alloca
    // still held stack garbage.
    let capture_root_base = shadow_slot_map.len() as u32;
    let bind_capture_slot = super::helpers::precise_root_analysis_enabled();
    let new_target_stack = if captures_new_target {
        let new_target_cap_idx = auto_captures.len() as u32;
        let blk = lf.block_mut(0).unwrap();
        let slot = blk.alloca(DOUBLE);
        let bits = load_entry_capture_word(
            blk,
            crate::target_layout::closure_header_size_bytes(&cross_module.target_triple),
            new_target_cap_idx as usize,
        );
        let v = blk.bitcast_i64_to_double(&bits);
        blk.store(DOUBLE, &v, &slot);
        if bind_capture_slot {
            blk.call_void(
                "js_shadow_slot_bind",
                &[(I32, &capture_root_base.to_string()), (PTR, &slot)],
            );
        }
        vec![slot]
    } else {
        Vec::new()
    };

    let this_stack = if captures_this || enclosing_class.is_some() || entry_bound_this {
        let this_cap_idx = (auto_captures.len() + usize::from(captures_new_target)) as u32;
        let blk = lf.block_mut(0).unwrap();
        let slot = blk.alloca(DOUBLE);
        if captures_this {
            let bits = load_entry_capture_word(
                blk,
                crate::target_layout::closure_header_size_bytes(&cross_module.target_triple),
                this_cap_idx as usize,
            );
            let v = blk.bitcast_i64_to_double(&bits);
            blk.store(DOUBLE, &v, &slot);
        } else if let Some(class_id) = enclosing_class
            .as_ref()
            .and_then(|class_name| class_ids.get(class_name))
            .copied()
            .filter(|class_id| *class_id != 0)
        {
            // Static field initialization substitutes lexical `this` with the
            // class constructor and then drops the ordinary this-capture slot.
            // `super.x` encodes its receiver implicitly, though, so there is no
            // Expr::This node for that substitution to rewrite. Seed the
            // closure's synthetic this slot with the enclosing ClassRef rather
            // than the old 0.0 sentinel so arrows in static fields retain the
            // class constructor as their SuperProperty receiver.
            let class_ref = crate::expr::emit_class_value(blk, class_id);
            blk.store(DOUBLE, &class_ref, &slot);
        } else if entry_bound_this {
            // The receiver parameter, stored before the body's first
            // safepoint so the bind below makes it a rewritten root; a
            // sloppy body coerces it in place in the prologue.
            let receiver = blk.bitcast_i64_to_double(crate::expr::body_call::JS_BODY_THIS);
            blk.store(DOUBLE, &receiver, &slot);
        } else {
            blk.store(DOUBLE, "0.0", &slot);
        }
        if bind_capture_slot {
            // The `new.target` slot took `capture_root_base` when it existed.
            let idx = capture_root_base + u32::from(captures_new_target);
            blk.call_void(
                "js_shadow_slot_bind",
                &[(I32, &idx.to_string()), (PTR, &slot)],
            );
        }
        vec![slot]
    } else {
        Vec::new()
    };
    let class_stack = match enclosing_class.clone() {
        Some(c) => vec![c],
        None => Vec::new(),
    };

    // Boxed vars inside the closure body: mutable captures from the
    // closure's own let-bindings. We don't add the captured-from-outer
    // ids here because those are already boxed in the outer function;
    // the closure body just sees them via the capture mechanism.
    let clamp_fn_ids: std::collections::HashSet<u32> = cross_module
        .clamp3_functions
        .union(&cross_module.clamp_u8_functions)
        .chain(cross_module.returns_int_functions.iter())
        .copied()
        .collect();
    let flat_const_ids: std::collections::HashSet<u32> =
        cross_module.flat_const_arrays.keys().copied().collect();
    // `--opt-report` (#6952): closures are the position #7034 §8 found most
    // of the guard sites in, so they get their own scope with the source
    // function name when one is known.
    let opt_report_name = func_names
        .get(&func_id)
        .cloned()
        .unwrap_or_else(|| format!("closure#{func_id}"));
    // #7170 R1: a closure CAN carry a return-shape fact now — the CommonJS
    // wrapper's IIFE makes every module-level `function` declaration one — so
    // the served classification has to be told, exactly as
    // `codegen/function.rs` tells it. Read by nothing but the report.
    let _life_scope = crate::collectors::life_census::compiling(Some(func_id));
    let _opt_report_scope = crate::opt_report::enter_closure(
        &opt_report_name,
        func_id,
        cross_module
            .module_dispatch
            .return_shape_class(func_id)
            .is_some(),
    );
    let (mut facts_number_lets, facts_int32_lets, number_or_undefined_lets) = if closure_lets_proven
    {
        let mut number = super::facts_number_locals::facts_number_lets(
            &cross_module.wpfacts,
            body,
            &closure_boxed_vars,
            module_globals,
        );
        let mut int32 = super::facts_int32_locals::lets(
            &cross_module.wpfacts,
            body,
            &closure_boxed_vars,
            module_globals,
        );
        // R-NUM-UNDEF-LOCAL (`facts_number_locals::number_or_undefined_lets`).
        let mut number_or_undefined = super::facts_number_locals::number_or_undefined_lets(
            &cross_module.wpfacts,
            body,
            &closure_boxed_vars,
            module_globals,
        );
        number.retain(|id| !closure_captures.contains_key(id));
        int32.retain(|id| !closure_captures.contains_key(id));
        number_or_undefined.retain(|id| !closure_captures.contains_key(id));
        (number, int32, number_or_undefined)
    } else {
        (HashSet::new(), HashSet::new(), HashSet::new())
    };
    facts_number_lets.extend(facts_number_written_params.iter().copied());
    let mut native_facts = crate::collectors::collect_native_region_fact_graph(
        body,
        &[],
        RegionFactInputs {
            flat_const_ids: &flat_const_ids,
            clamp_fn_ids: &clamp_fn_ids,
            arg_dependent_clamp_fn_ids: &cross_module.clamp3_functions,
            boxed_vars: &closure_boxed_vars,
            module_globals,
            // #6369: declared types of module-scope bindings this closure captures.
            binding_types: &local_types,
            classes,
            compile_time_constants: &cross_module.compile_time_constants,
            module_dispatch: &cross_module.module_dispatch,
            // #9363: a closure body reads the same module-scope views.
            module_global_proven_types: &cross_module.module_global_proven_types,
            proven_int32: &facts_int32_lets,
        },
    );
    crate::collectors::bigint64_locals::refine(&mut native_facts, body, &[], &cross_module.wpfacts);
    if !versioned_loop_callback
        && let Some(callback_shapes) = cross_module.array_callback_shapes.get(&func_id)
    {
        native_facts
            .shape_stability
            .shape_proven_ptr_locals
            .extend(callback_shapes.clone());
    }
    // Closed World 5d: the most fixed type of every body local, by
    // construction under this body's entry proofs (none for a generic
    // body). Number locals join the by-construction set before any root
    // slot is dropped for it.
    let mut code_unit_locals = std::collections::HashSet::new();
    let typed_locals = crate::collectors::typed_locals::apply(
        body,
        &region_entry_proofs,
        &outer_proofs,
        &closure_boxed_vars,
        module_globals,
        &mut native_facts.representation.number_by_construction_locals,
        &mut code_unit_locals,
    );
    super::helpers::drop_number_local_root_slots(
        &mut shadow_slot_map,
        native_facts.number_by_construction_locals(),
    );
    // A facts-proven Number `let` never holds a pointer either, nor does a
    // Number-or-`undefined` one (R-NUM-UNDEF-LOCAL).
    shadow_slot_map
        .retain(|id, _| !facts_number_lets.contains(id) && !number_or_undefined_lets.contains(id));
    let shadow_slot_clears_after_stmt = crate::collectors::collect_shadow_slot_clear_points(
        body,
        &shadow_slot_map,
        &cross_module.scope_map,
    );

    // Representation-selection context gates (see codegen/function.rs).
    // Async-step closures (CPS-rewritten `async` closures — the rewrite clears
    // `is_async`) and generator wrapper funcs route body locals through shared
    // cells, so canonical storage is disallowed there. The closure gate spells
    // its generator/async-step reasons differently from the body gate, so map
    // them onto the same rule names here.
    let repsel_flags = crate::expr::RepselContextFlags::for_body(
        is_async,
        cross_module.local_generator_funcs.contains(&func_id),
        cross_module.async_step_closures.contains(&func_id),
    );
    let repsel_allows = repsel_flags.allows_canonical_i32;
    let repsel_str_allows = repsel_flags.allows_canonical_str;
    // #7106: report the structural context exclusion at the `Stmt::Let` site.
    let repsel_context_denial = repsel_flags.canonical_denial;
    let report_denial = repsel_flags.report_denial();
    let repsel_closure_refs = if repsel_allows || repsel_str_allows || report_denial {
        crate::expr::collect_closure_referenced_locals(body)
    } else {
        std::collections::HashSet::new()
    };
    let repsel_str_ineligible = if repsel_str_allows || report_denial {
        crate::expr::collect_canonical_str_ineligible_locals(body)
    } else {
        std::collections::HashSet::new()
    };

    let mut reassigned_locals: HashSet<u32> = closure_relevant_ids
        .iter()
        .filter(|id| module_rebinds.writes.contains(id))
        .copied()
        .collect();
    reassigned_locals.extend(crate::collectors::reassigned_locals(body));

    // #7055: spill the closure's own `%this_closure` pointer into a
    // shadow-rooted entry alloca and read every capture back through it.
    //
    // `%this_closure` is an LLVM parameter — a register value no root
    // enumeration can see. The shipped moving young collection runs at a loop
    // back-edge poll (`js_gc_loop_safepoint`) with PRECISE roots and no
    // conservative native-stack scan, so a closure relocated while its own body
    // is running leaves that register pointing into from-space. From-space is
    // reset at the end of the same cycle and immediately reused by the mutator,
    // after which `js_closure_get_capture_bits` reads a foreign object's
    // `capture_count`, decides the index is out of range, and returns **0** —
    // turning every later boxed-capture read into `undefined` and every write
    // into a silent no-op. In an `async fn` that swallowed the generator's own
    // `__gen_state` store, so the next `await` resumed into the state it had
    // just finished and one loop iteration ran twice.
    //
    // Rooting it here makes the closure a first-class precise root: the
    // collector rewrites this slot along with every other shadow slot, and
    // `current_closure_ptr_value` reloads from it at each capture access.
    //
    // Only closures that actually read captures pay for it. A capture-less
    // closure (`(a, b) => a - b` handed to `sort`) never emits a
    // `js_closure_get_capture_bits` call in its body, so the pointer is dead on
    // arrival — and reserving a slot there would force a `js_shadow_frame_push`
    // /`pop` pair onto bodies that need no frame at all. The `this` /
    // `new.target` capture reads are exempt for a different reason: they run in
    // the entry-block prologue, ahead of any statement that could collect.
    let current_closure_slot = if closure_captures.is_empty() {
        None
    } else {
        lf.reserve_shadow_slot().map(|idx| {
            let blk = lf.block_mut(0).expect("closure body has an entry block");
            // An `i64` root home holds the raw pointer: the native-root
            // lowering encodes it as a JSValue word at rest and decodes each
            // reload (`function::precise_roots`), so the slot is stored and
            // read raw here, never re-encoded around that lowering.
            let slot = blk.alloca(I64);
            blk.store(I64, "%this_closure", &slot);
            blk.call_void(
                "js_shadow_slot_bind",
                &[(I32, &idx.to_string()), (PTR, &slot)],
            );
            slot
        })
    };
    let step_cells = crate::expr::step_cells::enter(lf, body);

    // The private exact-arrow clone is entered only after the runtime has
    // verified the public closure identity and its compiler-installed raw-box
    // capture mask. Capture slots never change. Load each box pointer once,
    // before user code or a safepoint can relocate the closure, and retain the
    // rooted box pointer for the invocation. This removes the repeated
    // checked closure-capture helper from hot callback bodies without caching
    // the mutable VALUE stored inside the box.
    let trusted_box_capture_ptrs = if trusted_box_captures {
        let boxed_captures: Vec<_> = closure_captures
            .iter()
            .filter(|(id, _)| closure_boxed_vars.contains(id))
            .map(|(id, index)| (*id, *index))
            .collect();
        super::closure_capture_cells::cache_capture_cells(
            lf,
            &boxed_captures,
            &cross_module.scope_map,
            &cross_module.target_triple,
        )
    } else if !is_async
        // Match the repsel context gate: generator wrappers and CPS async-step
        // closures route locals through shared cells, and their entry blocks
        // have re-entry semantics this cache has not been audited against.
        && !cross_module.local_generator_funcs.contains(&func_id)
        && !cross_module.async_step_closures.contains(&func_id)
    {
        // The PUBLIC body's variant of the cache above. Each cached pointer is one load of the capture slot: every closure is
        // born with every cell slot filled (`crate::stmt::binding_cell`), so
        // the layout is the proof and nothing is validated at entry.
        // Admission is deliberately narrow:
        //
        // * only bindings this body NEVER writes;
        // * only bindings read more than once or read inside a loop — each
        //   cached cell costs a root for the whole invocation, which a single
        //   straight-line read does not repay;
        // * not in async bodies — their entry SSA values do not survive a
        //   suspension.
        //
        // The cell CONTENTS are still loaded per use, so a write through any
        // other closure sharing the cell stays visible; only the pointer — and
        // the per-read allocation/type probe — is hoisted to entry.
        let mut boxed_captures: Vec<_> = closure_captures
            .iter()
            .filter(|(id, _)| closure_boxed_vars.contains(id))
            .map(|(id, index)| (*id, *index))
            .collect();
        if !boxed_captures.is_empty() {
            let uses = super::closure_collect::collect_capture_use(
                body,
                boxed_captures.iter().map(|(id, _)| *id),
            );
            boxed_captures.retain(|(id, _)| {
                uses.get(id)
                    .is_some_and(|u| u.writes == 0 && (u.reads >= 2 || u.loop_reads >= 1))
            });
        }
        super::closure_capture_cells::cache_capture_cells(
            lf,
            &boxed_captures,
            &cross_module.scope_map,
            &cross_module.target_triple,
        )
    } else {
        HashMap::new()
    };

    // R-SCOPE-BASE-ROOT: each captured scope group's base comes from a frame
    // root loaded once at entry (as the defining frame reads its own root),
    // not from the capture slot at every access. The capture slot is written
    // once at the closure's birth and rewritten only by the collector, so the
    // root holds the same word; a cell store goes through the object and
    // cannot change it, so LLVM keeps the base, and the cells it reads, across
    // the stores of a body. The gate and the "repays its root" admission are
    // the entry-cell cache's above; a group admits writes, because its cells
    // are loaded and stored per use through the base. A group that cache
    // already roots reuses that root.
    let scope_capture_bases = if !trusted_box_captures
        && !is_async
        && !cross_module.local_generator_funcs.contains(&func_id)
        && !cross_module.async_step_closures.contains(&func_id)
    {
        let scoped: Vec<(u32, u32)> = closure_captures
            .iter()
            .filter(|(id, _)| {
                !module_globals.contains_key(id) && cross_module.scope_map.slot(**id).is_some()
            })
            .map(|(id, index)| (*id, *index))
            .collect();
        let mut bases: HashMap<u32, String> = HashMap::new();
        let mut uses_by_index: std::collections::BTreeMap<u32, (u32, u32)> = Default::default();
        if !scoped.is_empty() {
            let uses =
                super::closure_collect::collect_capture_use(body, scoped.iter().map(|(id, _)| *id));
            for (id, index) in &scoped {
                // Reuse only a rooted base: an unrooted one serves reads
                // today, and writes would go through it here.
                if let Some(cached) = trusted_box_capture_ptrs.get(id).filter(|c| c.rooted) {
                    bases.insert(*index, cached.bits.clone());
                }
                let u = uses.get(id).copied().unwrap_or_default();
                let e = uses_by_index.entry(*index).or_default();
                e.0 += u.reads + u.writes;
                e.1 += u.loop_reads;
            }
        }
        let groups: Vec<u32> = uses_by_index
            .iter()
            .filter(|(index, (accesses, loop_reads))| {
                !bases.contains_key(index) && (*accesses >= 2 || *loop_reads >= 1)
            })
            .map(|(index, _)| *index)
            .collect();
        bases.extend(super::closure_capture_cells::cache_scope_bases(
            lf,
            &groups,
            &cross_module.target_triple,
        ));
        bases
    } else {
        HashMap::new()
    };

    let entry_param_cells = super::arguments::box_rooted_parameter_slots(
        lf,
        params,
        &closure_boxed_vars,
        &cross_module.scope_map,
        &locals,
    );

    let mut fixed_generator_state = false;
    lf.block_mut(0)
        .unwrap()
        .note_fn_info(&public_llvm_name, |facts| {
            fixed_generator_state = facts.fixed_generator_state;
        });

    // R-NUM-CELL (`codegen/facts_number_locals.rs`): the closure's own boxed
    // bindings and the bindings it captures. Generator wrappers, CPS async
    // steps and async bodies keep their cells generic (resumable state).
    let facts_number_cells = if is_async
        || cross_module.local_generator_funcs.contains(&func_id)
        || cross_module.async_step_closures.contains(&func_id)
    {
        HashSet::new()
    } else {
        super::facts_number_locals::facts_number_cells(
            &cross_module.wpfacts,
            closure_boxed_vars.iter().copied(),
            closure_captures.keys().copied(),
            body,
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
        source_function: format!("closure_{}", func_id),
        source_function_slug: crate::expr::native_region_slug(&format!("closure_{}", func_id)),
        active_region_id: None,
        byte_view_fallback_loop: false,
        native_facts: &native_facts,
        locals,
        local_types,
        proven_local_types: region_proofs.clone(),
        typed_locals,
        code_unit_locals,
        confined_arrays: &cross_module.definite_init.confined,
        var_proof_scopes: &cross_module.var_proof_scopes,
        confined_array_read: false,
        guarded_discriminant_aliases: std::collections::HashMap::new(),
        module_global_proven_types: &cross_module.module_global_proven_types,
        module_global_transfers: &cross_module.module_global_transfers,
        thread_readable_globals: &cross_module.thread_readable_globals,
        reassigned_locals,
        index_alias_writers: crate::collectors::spec_abi_sites::index_alias_writers(
            body,
            params,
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
        wpfacts_this: if captures_this {
            this_stack
                .last()
                .map(|s| vec![(s.clone(), func_id)])
                .unwrap_or_default()
        } else {
            Vec::new()
        },
        this_stack,
        new_target_stack,
        class_stack,
        // Closures are compiled from their own HIR node; the enclosing
        // member's staticness is not carried on it, so an arrow inside a
        // static body still lowers `this` as an instance receiver. Tracked
        // separately from #9369, whose fixture family is the static body
        // itself.
        in_static_member: false,
        method_home_local: None,
        super_called_stack: Vec::new(),
        shared_super_scope_active: false,
        // Only an arrow written inside the derived CONSTRUCTOR (directly or
        // through enclosing arrows) shares that constructor's uninitialized
        // `this`. An arrow in a method of the same class has the method's
        // receiver, which is initialized; checking the runtime binding stack
        // there reads whichever derived constructor is running — e.g. a base
        // constructor calling an overridden method (Next.js `NextNodeServer`
        // during `super()`) — and threw "Must call super constructor".
        // The class id names the constructor's activation together with the
        // captured receiver: the runtime stack's top is whichever derived
        // constructor is running, possibly another object's.
        lexical_this_uses_derived_binding: enclosing_class
            .as_ref()
            .filter(|_| captures_this)
            .filter(|name| {
                classes.get(name.as_str()).copied().is_some_and(|class| {
                    (class.extends.is_some()
                        || class.extends_name.is_some()
                        || class.native_extends.is_some()
                        || class.extends_expr.is_some())
                        && class.constructor.as_ref().is_some_and(|ctor| {
                            crate::lower_call::ctor_body_lexically_contains_arrow(
                                &ctor.body, func_id,
                            )
                        })
                })
            })
            .map(|name| class_ids.get(name.as_str()).copied().unwrap_or(0)),
        inline_ctor_return: Vec::new(),
        recv_run: None,
        recv_run_store_member: false,
        fn_ctor_run: None,
        methods,
        module_globals,
        import_function_prefixes,
        import_function_origin_names: &cross_module.import_function_origin_names,
        import_function_v8_specifiers: &cross_module.import_function_v8_specifiers,
        // Issue #841: node:submodule named-import + namespace registries.
        import_function_node_submodule: &cross_module.import_function_node_submodule,
        namespace_node_submodules: &cross_module.namespace_node_submodules,
        namespace_v8_specifiers: &cross_module.namespace_v8_specifiers,
        closure_captures,
        current_closure_ptr: Some("%this_closure".to_string()),
        current_closure_slot,
        step_cells,
        enums,
        // Async closures (arrow functions declared `async () => ...`)
        // must wrap their return values in `js_promise_resolved` so the
        // call site sees a NaN-boxed Promise pointer — same contract as
        // regular async functions. Consumers like the Fastify server
        // runtime inspect the returned value with `js_is_promise` and
        // break if a raw object pointer (or any non-Promise) is handed
        // back. Issue #125.
        is_async_fn: is_async,
        is_strict_fn: is_strict,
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
        boxed_vars: closure_boxed_vars,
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
        guard_free_closure_bindings: std::collections::HashSet::new(),
        local_closure_param_counts: HashMap::new(),
        resolved_plain_callback_targets: HashMap::new(),
        entry_callee_slots: HashMap::new(),
        resolved_versioned_loop_callback_targets: HashMap::new(),
        trusted_box_captures,
        fixed_generator_state,
        private_resume_frame,
        private_async_resume_frame,
        resume_locals: None,
        versioned_loop_deopt_context,
        trusted_box_capture_ptrs,
        scope_capture_bases,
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
            Some(func_id),
        ),
        spec_i32_params: std::collections::HashSet::new(),
        spec_bool_params: std::collections::HashSet::new(),
        sig_return: sig_body.map(|s| s.ret),
        sig_return_zero_tol: sig_body.is_some_and(|s| s.ret_zero_tol),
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
        utf16_cursors: crate::collectors::utf16_cursor_bindings(params, body)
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
        stable_packed_loop_facts: Vec::new(),
        pshape_tower_routable: &cross_module.pshape_tower_routable,
        proven_this: None,
        guarded_this_class: if entry_bound_this {
            cross_module
                .literal_method_home_classes
                .get(&func_id)
                .cloned()
        } else {
            None
        },
        proven_shape_params: std::collections::HashMap::new(),
        typed_i32_methods: &cross_module.typed_i32_methods,
        typed_f64_receiver_methods: &cross_module.typed_f64_receiver_methods,
        typed_i1_methods: &cross_module.typed_i1_methods,
        typed_string_methods: &cross_module.typed_string_methods,
        typed_i1_method_param_reps: &cross_module.typed_i1_method_param_reps,
        typed_f64_closures: &cross_module.typed_f64_closures,
        env_free_closures: &cross_module.env_free_closures,
        closure_object_unread: cross_module.env_free_closures.contains(&func_id),
        closure_signatures: &cross_module.closure_signatures,
        typed_i32_closures: &cross_module.typed_i32_closures,
        typed_i1_closures: &cross_module.typed_i1_closures,
        typed_i1_closure_param_reps: &cross_module.typed_i1_closure_param_reps,
        typed_string_closures: &cross_module.typed_string_closures,
        typed_closure_capture_reps: &cross_module.typed_closure_capture_reps,
        was_unrolled: false,
        ic_site_counter: ic_base,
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

    // An async arrow lowers to a non-arrow step closure that captures the
    // enclosing `new.target`; its own binding would shadow that capture.
    if !is_arrow && !captures_new_target && perry_hir::analysis::body_reads_new_target(body) {
        let constructible = !is_async && !is_generator && !private_resume_frame;
        let published = constructible.then_some(public_llvm_name.as_str());
        crate::codegen::new_target::bind_own(&mut ctx, published);
    }
    super::arguments::materialize_arguments_object(
        &mut ctx,
        params,
        Some(body),
        super::arguments::ArgumentsCallee::CurrentClosure,
    );

    // #10906: the entry `this` slot holds the receiver parameter (stored
    // at entry, above). A sloppy body applies OrdinaryCallBindThis to it here,
    // after every parameter, capture and `arguments` root is bound, because
    // the coercion can allocate a primitive wrapper — and ahead of the first
    // statement. A strict body uses the receiver as passed.
    if entry_bound_this && !is_strict {
        let slot = ctx
            .this_stack
            .last()
            .cloned()
            .expect("entry-bound `this` has a slot");
        crate::expr::body_call::emit_sloppy_receiver_coercion(&mut ctx, &slot);
    }

    // #9060 follow-up: resolve loop-called immutable callee bindings once at
    // entry — parameters, captured bindings, and module globals (the
    // module-wide reassignment oracle is in scope here). `%this_closure` is a
    // live parameter of every closure body, so capture-slot reads are direct.
    // Skipped for async bodies: entry SSA values do not survive the CPS
    // rewrite.
    // #9071 follow-up: a captured or module-global binding that provably holds
    // one specific same-module closure gets the body-local known-func_id
    // treatment — the guarded direct path with compile-time typed-clone
    // selection and a STATIC fast call — exactly as if its `Let` were in this
    // body. Entry resolution below skips these ids: static beats indirect.
    for id in ctx
        .closure_captures
        .keys()
        .chain(ctx.module_globals.keys())
        .copied()
        .collect::<Vec<u32>>()
    {
        if let Some((func_id, param_count, single_binding)) = immutable_closure_bindings.get(&id) {
            ctx.local_closure_func_ids.entry(id).or_insert(*func_id);
            ctx.local_closure_param_counts
                .entry(id)
                .or_insert(*param_count);
            // The single-binding fact holds module-wide, so the identity
            // guard is unnecessary at these call sites — for CAPTURED
            // bindings. A capture of a single-binding closure is boxed by
            // construction when it can be read before its `Let` runs, and the
            // boxed read throws the TDZ error before the dispatch arm is
            // reached. A MODULE GLOBAL has no such protection: code running
            // during module init can call through the binding while the cell
            // still holds the TDZ sentinel, so globals keep the inline
            // identity probe (whose magic check fails on the sentinel and
            // falls back to the full dispatcher's correct error path).
            if *single_binding && ctx.closure_captures.contains_key(&id) {
                ctx.guard_free_closure_bindings.insert(id);
            }
        }
    }
    if !is_async {
        let param_ids: std::collections::HashSet<u32> = params.iter().map(|p| p.id).collect();
        super::helpers::emit_callee_binding_resolutions(
            &mut ctx,
            body,
            &param_ids,
            Some(module_rebinds),
            true,
        )?;
    }

    // #10812: throw a catchable RangeError before the native stack runs out.
    crate::expr::numeric_order::parameters_ready(&mut ctx, params);
    let stack_guard_site = crate::expr::stack_guard::emit_stack_guard(&mut ctx);
    crate::expr::agent_ptr::begin_activation(&mut ctx);
    super::facts_number_locals::emit_param_witnesses(
        &mut ctx,
        &facts_number_params,
        &facts_number_written_params,
    );
    super::facts_rep::bind_params(&mut ctx, &facts_number_params, &facts_number_written_params);
    crate::expr::resume_locals::enter(&mut ctx, params, body)?;
    // R-TA-HOLD: never in a state-machine closure (a generator wrapper's or
    // an async step's body, a continuation, a resume frame): it is suspended
    // and resumed in the middle of a loop, past the region's entry.
    let resumable = is_async
        || is_generator
        || continuation
        || private_resume_frame
        || private_async_resume_frame
        || ctx.local_generator_funcs.contains(&func_id)
        || ctx.async_step_closures.contains(&func_id);
    crate::expr::ta_hold::install(&mut ctx, params, body, resumable);
    if is_async {
        stmt::lower_async_rejecting_stmts(&mut ctx, body)
            .with_context(|| format!("lowering async closure body func_id={}", func_id))?;
    } else {
        stmt::lower_stmts(&mut ctx, body)
            .with_context(|| format!("lowering closure body func_id={}", func_id))?;
    }
    debug_assert_eq!(
        ctx.leaf_checked_copy_depth, 0,
        "a checked loop copy was left open"
    );

    if !ctx.block().is_terminated() && ctx.sig_return == Some(super::FactsRep::I32) {
        // The facts prove an I32 body never completes normally.
        let undef = crate::nanbox::double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
        super::signature_entry::witness_return(&mut ctx, super::FactsRep::I32, &undef);
        ctx.block().unreachable();
    }
    if !ctx.block().is_terminated() {
        let undef = crate::nanbox::double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
        if is_async {
            let handle = ctx
                .block()
                .call(I64, "js_promise_resolved", &[(DOUBLE, &undef)]);
            let boxed = crate::expr::nanbox_pointer_inline_pub(ctx.block(), &handle);
            ctx.block().ret(DOUBLE, &boxed);
        } else {
            crate::expr::resume_locals::write_back(&mut ctx)?;
            ctx.block().ret(DOUBLE, &undef);
        }
    }
    // The public body of a closure that is exactly `return <captured
    // binding>` says so in its info: a read of an accessor whose getter it is
    // loads the binding instead of calling (layout_probe `accessor_answer`).
    let returns_capture = ((llvm_name == public_llvm_name || sig_body.is_some())
        && !trusted_box_captures
        && !versioned_loop_callback
        && typed_public_trampoline.is_none()
        && !private_resume_frame
        && !private_async_resume_frame
        && !is_async
        && !is_generator)
        .then(|| returned_capture(&ctx, body))
        .flatten();
    crate::expr::agent_ptr::finish_activation(&mut ctx);
    crate::expr::stack_guard::finish_stack_guard(&mut ctx, stack_guard_site);
    crate::expr::ta_hold::prove_regions(&mut ctx)?;
    crate::expr::ta_resolve::prove_uses(&mut ctx)?;
    let ic_globals = std::mem::take(&mut ctx.ic_globals);
    let typed_parse_rodata = std::mem::take(&mut ctx.typed_parse_rodata);
    let ic_end = ctx.ic_site_counter;
    let pending = std::mem::take(&mut ctx.pending_declares);
    let helpers = std::mem::take(&mut ctx.pending_helpers);
    let buffer_alias_scopes = std::mem::take(&mut ctx.buffer_alias_scopes);
    let native_rep_records = std::mem::take(&mut ctx.native_rep_records);
    drop(ctx);
    if private_async_resume_frame {
        crate::expr::private_resume_frame::async_adapter(llmod, module_prefix, func_id);
    }
    if let Some(rc) = returns_capture {
        llmod.note_fn_info(&public_llvm_name, |facts| facts.returns_capture = Some(rc));
    }
    llmod.ic_counter = ic_end;
    llmod.commit_buffer_alias_scopes(buffer_alias_scopes);
    llmod.publish_native_rep_records(native_rep_records);
    for helper in helpers {
        llmod.add_outlined_helper(helper);
    }
    for (name, ret, params) in pending {
        llmod.declare_function(&name, ret, &params);
    }
    for ic_name in &ic_globals {
        llmod.add_site_global(crate::expr::inline_cache_global_definition(ic_name));
    }
    for raw in &typed_parse_rodata {
        llmod.add_site_global(raw.clone());
    }
    // R-CLOSURE-INLINE (B): the ordinary body (its `C$sig` when it has one)
    // is a closed target of every guard-free direct call (`closed_targets`):
    // it joins the early inliner when it fits the guarded-specialization IR
    // budget (16 KiB, without the source-small arm) and no call in it can
    // record frames (`closed_targets::apply`). A body that may throw stays a
    // call.
    if !trusted_box_captures
        && !versioned_loop_callback
        && typed_public_trampoline.is_none()
        && !private_resume_frame
        && !private_async_resume_frame
        && !continuation
        && !counts_arguments
        && !is_async
        && !is_generator
        && !params.iter().any(|p| p.arguments_object.is_some())
        && (llvm_name == public_llvm_name || sig_body.is_some())
    {
        // R-INLINE-FRAMES: where the inlined body keeps its frames, its
        // throw arms (blocks ending in `unreachable`) are not hot bytes.
        let chains = super::closed_targets::inline_frames_supported(&llmod.target_triple);
        if let Some(lowered) = llmod.function_mut(closure_function_index) {
            let fits = super::helpers::guarded_specialization_fits_preinline_budget;
            let full = fits(lowered.estimated_ir_bytes());
            let hot = chains && fits(lowered.estimated_hot_ir_bytes());
            lowered.closed_target_preinline = full || hot;
            // Admitted by its hot bytes alone: an R-INLINE-PAYS body.
            lowered.inline_pays = hot && !full;
        }
    }
    // Step 5C: a compact public body that a completed shape's ConstFn lane
    // names is called DIRECTLY by static method lanes; admit it to the early
    // (pre-statepoint) inliner so those calls flatten like a class method's
    // exact-receiver clone. Every other caller reaches it through a code
    // pointer, which the inliner never touches.
    if llvm_name == public_llvm_name
        && typed_public_trampoline.is_none()
        && !trusted_box_captures
        && !is_async
        && !is_generator
        && super::static_shape_ids::body_has_constfn_lane(&llvm_name)
    {
        let callable_worker = llmod.callable_worker;
        if let Some(lowered) = llmod.function_mut(closure_function_index) {
            if callable_worker {
                lowered.defer_self_preinline(body.len());
            } else if super::helpers::guarded_specialization_admits_preinline(
                lowered.estimated_ir_bytes(),
                body.len(),
            ) {
                lowered.pre_statepoint_inline = true;
                lowered.guarded_preinline = true;
            }
        }
    }
    if let Some(sig) = closure_sig {
        emit_closure_sig_pair(
            llmod,
            &public_llvm_name,
            sig,
            &entry_params,
            sig_body.is_some(),
        );
    }
    if !trusted_box_captures && let Some(kind) = typed_public_trampoline {
        let capture_reps = cross_module
            .typed_closure_capture_reps
            .get(&func_id)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        emit_public_typed_closure_trampoline(
            llmod,
            func_id,
            closure_expr,
            module_prefix,
            &llvm_name,
            kind,
            capture_reps,
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
