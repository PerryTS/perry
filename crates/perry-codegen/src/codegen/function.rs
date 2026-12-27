//! User-function compilation. Split out of `codegen.rs` (now
//! `codegen/mod.rs`). Behavior is unchanged — this only contains
//! `compile_function`.

use std::collections::{HashMap, HashSet};

use anyhow::{Context, Result, anyhow};
use perry_hir::Function;

use crate::expr::FnCtx;
use crate::module::LlModule;
use crate::native_value::{
    AliasState, BufferIndexUnit, BufferViewPointerState, BufferViewSlot, LengthSource,
};
use crate::stmt;
use crate::strings::StringPool;
use crate::types::{DOUBLE, I1, I32, I64, LlvmType, PTR};

use super::helpers::precise_root_analysis_enabled;
use super::helpers::{INLINE_HOT_SMALL_MIN, inline_hot_small_enabled, inline_hot_small_size_cap};
use super::opts::CrossModuleCtx;
use super::spec_abi::{
    SpecFnPlan, spec_function_name, spec_rep_llvm_ty, spec_ta_kind_class_name,
    spec_ta_kind_elem_width,
};
use super::typed_abi::{
    TypedFunctionTrampolineKind, TypedParamRep, emit_typed_arg_guard, emit_typed_arg_to_raw,
    generic_function_body_name, lower_typed_f64_body, lower_typed_i1_body, lower_typed_i32_body,
    lower_typed_string_body, typed_f64_function_name, typed_i1_function_name,
    typed_i32_function_name, typed_param_reps_for_params, typed_string_function_name,
};
use super::typed_entry::{EntryArgGuard, emit_tiered_entry_dispatch, typed_entry_arg_guard};

/// Internal body name for a self-recursive allocator whose arena-state pointer
/// is threaded through recursive calls (#8591).
pub(crate) fn arena_threaded_function_body_name(public_name: &str) -> String {
    format!("{public_name}.__arena")
}

fn emit_public_arena_threaded_wrapper(
    llmod: &mut LlModule,
    f: &Function,
    public_name: &str,
    body_name: &str,
) {
    let params: Vec<(LlvmType, String)> = f
        .params
        .iter()
        .map(|p| (DOUBLE, format!("%arg{}", p.id)))
        .collect();
    let mut call_args: Vec<(LlvmType, String)> = params.clone();
    let direct_tls = crate::expr::agent_ptr::executable_tls(&llmod.target_triple);
    let wrapper = llmod.define_function(public_name, DOUBLE, params);
    wrapper.force_inline = true;
    wrapper.create_block("entry");
    let arena_state = if direct_tls {
        wrapper.entry_materialized_tls_address("PERRY_INLINE_ARENA_STATE")
    } else {
        wrapper
            .block_mut(0)
            .unwrap()
            .call(PTR, "js_inline_arena_state", &[])
    };
    let entry = wrapper.block_mut(0).unwrap();
    call_args.push((PTR, arena_state));
    let call_args: Vec<(LlvmType, &str)> = call_args
        .iter()
        .map(|(ty, value)| (*ty, value.as_str()))
        .collect();
    let value = entry.call(DOUBLE, body_name, &call_args);
    entry.ret(DOUBLE, &value);
}

/// Compile the internal typed-f64 clone for a conservatively eligible user
/// function. `compile_function` emits both the public JSValue trampoline and
/// the internal generic fallback body; guarded direct FuncRef sites can still
/// call this clone directly.
pub(super) fn compile_typed_f64_function(
    llmod: &mut LlModule,
    f: &Function,
    func_names: &HashMap<u32, String>,
) -> Result<()> {
    let generic_name = func_names
        .get(&f.id)
        .cloned()
        .ok_or_else(|| anyhow!("function name not resolved for {}", f.name))?;
    let llvm_name = typed_f64_function_name(&generic_name);
    let param_reps = typed_param_reps_for_params(&f.params)
        .ok_or_else(|| anyhow!("typed-f64 function '{}' has unsupported parameter", f.name))?;
    let params: Vec<(LlvmType, String)> = f
        .params
        .iter()
        .zip(param_reps.iter())
        .map(|(p, rep)| (rep.llvm_ty(), format!("%arg{}", p.id)))
        .collect();
    let lf = llmod.define_function(&llvm_name, DOUBLE, params);
    lf.linkage = "internal".to_string();
    lf.force_inline = true;
    let _ = lf.create_block("entry");
    let _verify_body = crate::verify_facts::body_scope(&lf.name);
    crate::verify_facts::raw_body_entry(lf, f.id);

    let value = {
        let blk = lf.block_mut(0).unwrap();
        lower_typed_f64_body(blk, &f.params, &f.body)?
    };
    lf.block_mut(0).unwrap().ret(DOUBLE, &value);
    Ok(())
}

/// Compile the internal typed-i32 clone for a conservatively eligible user
/// function. The public JSValue trampoline guards/unboxes Int32-compatible
/// arguments, calls this raw clone, and boxes the i32 result at the ABI edge.
pub(super) fn compile_typed_i32_function(
    llmod: &mut LlModule,
    f: &Function,
    func_names: &HashMap<u32, String>,
) -> Result<()> {
    let generic_name = func_names
        .get(&f.id)
        .cloned()
        .ok_or_else(|| anyhow!("function name not resolved for {}", f.name))?;
    let llvm_name = typed_i32_function_name(&generic_name);
    let param_reps = typed_param_reps_for_params(&f.params)
        .ok_or_else(|| anyhow!("typed-i32 function '{}' has unsupported parameter", f.name))?;
    let params: Vec<(LlvmType, String)> = f
        .params
        .iter()
        .zip(param_reps.iter())
        .map(|(p, rep)| (rep.llvm_ty(), format!("%arg{}", p.id)))
        .collect();
    let lf = llmod.define_function(&llvm_name, I32, params);
    lf.linkage = "internal".to_string();
    lf.force_inline = true;
    let _ = lf.create_block("entry");
    let _verify_body = crate::verify_facts::body_scope(&lf.name);
    crate::verify_facts::raw_body_entry(lf, f.id);

    let value = {
        let blk = lf.block_mut(0).unwrap();
        lower_typed_i32_body(blk, &f.params, &f.body)?
    };
    lf.block_mut(0).unwrap().ret(I32, &value);
    Ok(())
}

/// Compile the internal typed-i1 clone for a conservatively eligible user
/// function. `compile_function` emits both the public JSValue trampoline and
/// the internal generic fallback body; guarded direct FuncRef sites can still
/// call this clone directly.
pub(super) fn compile_typed_i1_function(
    llmod: &mut LlModule,
    f: &Function,
    func_names: &HashMap<u32, String>,
) -> Result<()> {
    let generic_name = func_names
        .get(&f.id)
        .cloned()
        .ok_or_else(|| anyhow!("function name not resolved for {}", f.name))?;
    let llvm_name = typed_i1_function_name(&generic_name);
    let param_reps = typed_param_reps_for_params(&f.params)
        .ok_or_else(|| anyhow!("typed-i1 function '{}' has unsupported parameter", f.name))?;
    let params: Vec<(LlvmType, String)> = f
        .params
        .iter()
        .zip(param_reps.iter())
        .map(|(p, rep)| (rep.llvm_ty(), format!("%arg{}", p.id)))
        .collect();
    let lf = llmod.define_function(&llvm_name, I1, params);
    lf.linkage = "internal".to_string();
    lf.force_inline = true;
    let _ = lf.create_block("entry");
    let _verify_body = crate::verify_facts::body_scope(&lf.name);
    crate::verify_facts::raw_body_entry(lf, f.id);

    let value = {
        let blk = lf.block_mut(0).unwrap();
        lower_typed_i1_body(blk, &f.params, &f.body)?
    };
    lf.block_mut(0).unwrap().ret(I1, &value);
    Ok(())
}

/// Compile the internal typed-string clone for a conservatively eligible user
/// function. The clone passes raw `StringHeader*` handles as i64 and leaves
/// boxing to the public JSValue trampoline.
pub(super) fn compile_typed_string_function(
    llmod: &mut LlModule,
    f: &Function,
    func_names: &HashMap<u32, String>,
) -> Result<()> {
    let generic_name = func_names
        .get(&f.id)
        .cloned()
        .ok_or_else(|| anyhow!("function name not resolved for {}", f.name))?;
    let llvm_name = typed_string_function_name(&generic_name);
    let param_reps = typed_param_reps_for_params(&f.params).ok_or_else(|| {
        anyhow!(
            "typed-string function '{}' has unsupported parameter",
            f.name
        )
    })?;
    let params: Vec<(LlvmType, String)> = f
        .params
        .iter()
        .zip(param_reps.iter())
        .map(|(p, rep)| (rep.llvm_ty(), format!("%arg{}", p.id)))
        .collect();
    let lf = llmod.define_function(&llvm_name, I64, params);
    lf.linkage = "internal".to_string();
    lf.force_inline = true;
    let _ = lf.create_block("entry");
    let _verify_body = crate::verify_facts::body_scope(&lf.name);
    crate::verify_facts::raw_body_entry(lf, f.id);

    let value = {
        let blk = lf.block_mut(0).unwrap();
        lower_typed_string_body(blk, &f.params, &f.body)?
    };
    lf.block_mut(0).unwrap().ret(I64, &value);
    Ok(())
}

fn emit_typed_public_trampoline_fast_value(
    blk: &mut crate::block::LlBlock,
    kind: TypedFunctionTrampolineKind,
    typed_name: &str,
    arg_names: &[String],
    arg_reps: &[TypedParamRep],
) -> String {
    match kind {
        TypedFunctionTrampolineKind::F64 => {
            let raw_args: Vec<String> = arg_names
                .iter()
                .zip(arg_reps.iter())
                .map(|(arg, rep)| emit_typed_arg_to_raw(blk, *rep, arg))
                .collect();
            let typed_args: Vec<(LlvmType, &str)> = raw_args
                .iter()
                .zip(arg_reps.iter())
                .map(|(arg, rep)| (rep.llvm_ty(), arg.as_str()))
                .collect();
            blk.call(DOUBLE, typed_name, &typed_args)
        }
        TypedFunctionTrampolineKind::I32 => {
            let raw_args: Vec<String> = arg_names
                .iter()
                .zip(arg_reps.iter())
                .map(|(arg, rep)| emit_typed_arg_to_raw(blk, *rep, arg))
                .collect();
            let typed_args: Vec<(LlvmType, &str)> = raw_args
                .iter()
                .zip(arg_reps.iter())
                .map(|(arg, rep)| (rep.llvm_ty(), arg.as_str()))
                .collect();
            let raw_i32 = blk.call(I32, typed_name, &typed_args);
            crate::expr::i32_to_nanbox(blk, &raw_i32)
        }
        TypedFunctionTrampolineKind::I1 => {
            let raw_args: Vec<String> = arg_names
                .iter()
                .zip(arg_reps.iter())
                .map(|(arg, rep)| emit_typed_arg_to_raw(blk, *rep, arg))
                .collect();
            let typed_args: Vec<(LlvmType, &str)> = raw_args
                .iter()
                .zip(arg_reps.iter())
                .map(|(arg, rep)| (rep.llvm_ty(), arg.as_str()))
                .collect();
            let typed_i1 = blk.call(I1, typed_name, &typed_args);
            let typed_i32 = blk.zext(I1, &typed_i1, I32);
            crate::expr::i32_bool_to_nanbox(blk, &typed_i32)
        }
        TypedFunctionTrampolineKind::StringRef => {
            let raw_args: Vec<String> = arg_names
                .iter()
                .zip(arg_reps.iter())
                .map(|(arg, rep)| emit_typed_arg_to_raw(blk, *rep, arg))
                .collect();
            let typed_args: Vec<(LlvmType, &str)> = raw_args
                .iter()
                .zip(arg_reps.iter())
                .map(|(arg, rep)| (rep.llvm_ty(), arg.as_str()))
                .collect();
            let raw_string = blk.call(I64, typed_name, &typed_args);
            blk.call(DOUBLE, "js_nanbox_string", &[(I64, &raw_string)])
        }
    }
}

fn emit_public_typed_function_trampoline(
    llmod: &mut LlModule,
    f: &Function,
    public_name: &str,
    generic_body_name: &str,
    kind: TypedFunctionTrampolineKind,
) {
    let typed_name = match kind {
        TypedFunctionTrampolineKind::F64 => typed_f64_function_name(public_name),
        TypedFunctionTrampolineKind::I32 => typed_i32_function_name(public_name),
        TypedFunctionTrampolineKind::I1 => typed_i1_function_name(public_name),
        TypedFunctionTrampolineKind::StringRef => typed_string_function_name(public_name),
    };
    let arg_reps = match kind {
        TypedFunctionTrampolineKind::F64 => typed_param_reps_for_params(&f.params)
            .unwrap_or_else(|| vec![TypedParamRep::F64; f.params.len()]),
        TypedFunctionTrampolineKind::I32 => typed_param_reps_for_params(&f.params)
            .unwrap_or_else(|| vec![TypedParamRep::I32; f.params.len()]),
        TypedFunctionTrampolineKind::I1 => typed_param_reps_for_params(&f.params)
            .unwrap_or_else(|| vec![TypedParamRep::I1; f.params.len()]),
        TypedFunctionTrampolineKind::StringRef => typed_param_reps_for_params(&f.params)
            .unwrap_or_else(|| vec![TypedParamRep::StringRef; f.params.len()]),
    };
    let params: Vec<(LlvmType, String)> = f
        .params
        .iter()
        .map(|p| (DOUBLE, format!("%arg{}", p.id)))
        .collect();
    let arg_names: Vec<String> = f.params.iter().map(|p| format!("%arg{}", p.id)).collect();
    let wf = llmod.define_function(public_name, DOUBLE, params);
    let _ = wf.create_block("entry");

    let guards: Vec<EntryArgGuard> = {
        let blk = wf.block_mut(0).unwrap();
        arg_names
            .iter()
            .zip(arg_reps.iter())
            .map(|(arg, rep)| typed_entry_arg_guard(blk, *rep, arg))
            .collect()
    };
    let call_args: Vec<(LlvmType, String)> =
        arg_names.iter().map(|arg| (DOUBLE, arg.clone())).collect();
    emit_tiered_entry_dispatch(
        wf,
        "typed_public",
        &arg_names,
        &guards,
        None,
        &mut |blk, values| {
            emit_typed_public_trampoline_fast_value(blk, kind, &typed_name, values, &arg_reps)
        },
        &mut |blk| {
            let args: Vec<(LlvmType, &str)> =
                call_args.iter().map(|(ty, a)| (*ty, a.as_str())).collect();
            blk.call(DOUBLE, generic_body_name, &args)
        },
    );
}

/// Upper 32 bits of this module's typed-feedback site ids (see
/// `FnCtx::typed_feedback_site_id`), which differ between two otherwise
/// identical bodies only by their local site counter.
fn spec_site_hash(module_prefix: &str) -> u64 {
    let mut h = 0x811c9dc5u32;
    for b in module_prefix.bytes() {
        h ^= b as u32;
        h = h.wrapping_mul(0x0100_0193);
    }
    (h & 0x7fff_ffff) as u64
}

/// Whether a declaration-guarded clone lowered to the same code as the generic
/// body, i.e. no parameter proof its public guard establishes was consumed.
///
/// Such a guard is pure cost: `js_param_type_guard` re-parses its descriptor
/// and walks the value on every call (O(elements) for arrays), then routes to
/// one of two identical bodies. Only all-boxed plans are compared — a raw
/// representation changes the ABI and is a use of the proof by itself. The
/// comparison is textual after renaming what necessarily differs between two
/// separately lowered copies: the symbol name and define attributes, inline
/// cache globals and feedback site ids (renumbered in order of appearance).
fn spec_clone_consumes_no_proof(
    llmod: &LlModule,
    public_name: &str,
    generic_name: &str,
    plan: &SpecFnPlan,
    site_hash: &u64,
) -> bool {
    if !plan
        .reps
        .iter()
        .all(|rep| matches!(rep, crate::collectors::SpecParamRep::Boxed))
    {
        return false;
    }
    let spec_name = spec_function_name(public_name, &plan.reps);
    let (Some(spec), Some(generic)) = (
        llmod.function_named(&spec_name),
        llmod.function_named(generic_name),
    ) else {
        return false;
    };
    let spec_ir = normalize_clone_ir(&spec.to_ir(), *site_hash);
    let generic_ir = normalize_clone_ir(&generic.to_ir(), *site_hash);
    spec_ir == generic_ir
}

/// Per-site global families: each lowered copy of a body mints its own
/// instance, so two identical bodies differ only in these names.
const PER_SITE_GLOBAL_PREFIXES: &[&str] = &[
    "@perry_ic_",
    "@perry_concat_site_",
    "@perry_regexp_site_",
    "@perry_typed_feedback_",
    "@perry_literal_",
    "@perry_const_arr_",
    "@perry_typed_parse_keys_",
    "@perry_typed_shape_mask_",
];

/// Canonical text for [`spec_clone_consumes_no_proof`]: drop the `define`
/// header line, rename per-site globals and feedback site ids by first
/// appearance. Every other token — callees, module globals, constants, block
/// labels — must match exactly.
fn normalize_clone_ir(ir: &str, site_hash: u64) -> String {
    let mut out = String::with_capacity(ir.len());
    let mut names: HashMap<String, usize> = HashMap::new();
    for line in ir.lines().skip(1) {
        let mut rest = line;
        loop {
            let next = PER_SITE_GLOBAL_PREFIXES
                .iter()
                .filter_map(|prefix| rest.find(prefix))
                .min();
            let Some(pos) = next else {
                out.push_str(rest);
                break;
            };
            out.push_str(&rest[..pos]);
            let tail = &rest[pos..];
            let end = tail[1..]
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '$' || c == '.'))
                .map_or(tail.len(), |e| e + 1);
            let fresh = names.len();
            let id = *names.entry(tail[..end].to_string()).or_insert(fresh);
            out.push_str(&format!("@SITEGLOBAL{id}"));
            rest = &tail[end..];
        }
        out.push('\n');
    }
    // Site ids are the only integer literals carrying this module's hash in
    // their upper 32 bits.
    let mut site_ids: HashMap<u64, usize> = HashMap::new();
    let mut normalized = String::with_capacity(out.len());
    let bytes = out.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let prev_is_word = i > 0
            && (bytes[i - 1].is_ascii_alphanumeric()
                || matches!(bytes[i - 1], b'%' | b'_' | b'.' | b'@' | b'$'));
        if bytes[i].is_ascii_digit() && !prev_is_word {
            let mut j = i;
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
            let digits = &out[i..j];
            match digits.parse::<u64>() {
                Ok(value) if site_hash != 0 && value >> 32 == site_hash => {
                    let fresh = site_ids.len();
                    let id = *site_ids.entry(value).or_insert(fresh);
                    normalized.push_str(&format!("SITE{id}"));
                }
                _ => normalized.push_str(digits),
            }
            i = j;
        } else {
            let ch_len = out[i..].chars().next().map_or(1, char::len_utf8);
            normalized.push_str(&out[i..i + ch_len]);
            i += ch_len;
        }
    }
    normalized
}

/// Public entry that forwards every call to the generic body.
fn emit_public_forwarder(
    llmod: &mut LlModule,
    f: &Function,
    public_name: &str,
    generic_body_name: &str,
) {
    let params: Vec<(LlvmType, String)> = f
        .params
        .iter()
        .map(|p| (DOUBLE, format!("%arg{}", p.id)))
        .collect();
    let wf = llmod.define_function(public_name, DOUBLE, params);
    let _ = wf.create_block("entry");
    let args: Vec<(LlvmType, String)> = f
        .params
        .iter()
        .map(|p| (DOUBLE, format!("%arg{}", p.id)))
        .collect();
    let call_args: Vec<(LlvmType, &str)> = args.iter().map(|(ty, a)| (*ty, a.as_str())).collect();
    let blk = wf.block_mut(0).unwrap();
    let value = blk.call(DOUBLE, generic_body_name, &call_args);
    blk.ret(DOUBLE, &value);
}

/// Public JSValue entry for a declaration-guarded full-body clone. Unknown
/// and indirect callers always land here; the unchanged generic body is a
/// separate internal fallback. Proven same-module call sites bypass this
/// wrapper and call the specialized symbol directly.
fn emit_public_spec_function_trampoline(
    llmod: &mut LlModule,
    f: &Function,
    public_name: &str,
    generic_body_name: &str,
    plan: &SpecFnPlan,
) {
    let params: Vec<(LlvmType, String)> = f
        .params
        .iter()
        .map(|p| (DOUBLE, format!("%arg{}", p.id)))
        .collect();
    let arg_names: Vec<String> = f.params.iter().map(|p| format!("%arg{}", p.id)).collect();
    let spec_name = spec_function_name(public_name, &plan.reps);
    // A small specialized clone flattens into its callers before statepoint
    // rewriting, guard included, the way a method's guarded trampoline does
    // (`method_trampolines.rs`): the clone's real IR size decides. Before,
    // only method trampolines were admitted, so a one-line function such as
    // the chess engine's `onBoard(sq)`, called with an unproven argument,
    // stayed an out-of-line call to this trampoline, a tag test, a second
    // call and a boxed-boolean return: 7.8% of its search.
    // `PERRY_SPEC_INLINE=0` keeps every function trampoline out of line.
    let statements = f.body.len();
    let admit = std::env::var("PERRY_SPEC_INLINE").as_deref() != Ok("0")
        && !f.is_async
        && !f.is_generator
        && !f.was_plain_async;
    let callable_worker = llmod.callable_worker;
    let preinline = admit
        && !callable_worker
        && llmod
            .function_estimated_ir_bytes(&spec_name)
            .is_some_and(|ir_bytes| {
                super::helpers::guarded_specialization_admits_preinline(ir_bytes, statements)
            });
    let wf = llmod.define_function(public_name, DOUBLE, params);
    // This is deliberately an optimization boundary. Inlining a routing
    // diamond into generic callers duplicates both the specialized and
    // fallback call graphs and recreates the issue's performance cliff.
    // An admitted small clone is the exception above.
    wf.no_inline = true;
    wf.pre_statepoint_inline = preinline;
    wf.frame_gated_preinline = true;
    if admit && callable_worker {
        wf.defer_body_preinline(statements, spec_name.clone());
    }
    let _ = wf.create_block("entry");

    let guards: Vec<EntryArgGuard> = {
        let blk = wf.block_mut(0).unwrap();
        arg_names
            .iter()
            .zip(plan.reps.iter())
            .zip(plan.guards.iter())
            .map(|((arg, rep), descriptor)| {
                let mut guard = EntryArgGuard::default();
                let mut exact: Vec<String> = Vec::new();
                match rep {
                    crate::collectors::SpecParamRep::I32 => {
                        exact.push(emit_typed_arg_guard(blk, TypedParamRep::I32, arg))
                    }
                    crate::collectors::SpecParamRep::F64 => guard.number = true,
                    crate::collectors::SpecParamRep::Boxed
                    | crate::collectors::SpecParamRep::NumberArray => {}
                    // Only a static plan has this slot (`int_arg::raise`).
                    crate::collectors::SpecParamRep::IntOrUndefined { .. } => {
                        exact.push("false".to_string())
                    }
                    // Guarded plans never carry TaPtr: its raw pointer contract is
                    // admitted only by construction at a direct call site.
                    crate::collectors::SpecParamRep::TaPtr { .. } => {
                        exact.push("false".to_string())
                    }
                }
                if let Some(descriptor) = descriptor {
                    match super::param_guard::scalar_descriptor_rep(&descriptor.descriptor) {
                        // A Number proof: plain doubles in tier 1; an int32 box
                        // reaches the clone converted to the equal double, so a
                        // body that consumes the proof never sees a tagged box.
                        Some(TypedParamRep::F64) => guard.number = true,
                        // (#8079) Scalar proof: the typed-abi leaf guard decides
                        // the exact same predicate without the interpretive
                        // validator's per-call descriptor parse + state init.
                        Some(rep) => exact.push(emit_typed_arg_guard(blk, rep, arg)),
                        None => {
                            let raw = blk.call(
                                I32,
                                "js_param_type_guard",
                                &[
                                    (DOUBLE, arg.as_str()),
                                    (PTR, &format!("@{}", descriptor.descriptor_name)),
                                    (I32, &descriptor.descriptor.len().to_string()),
                                ],
                            );
                            exact.push(blk.icmp_ne(I32, &raw, "0"));
                        }
                    }
                }
                guard.exact = exact.into_iter().reduce(|prev, ok| blk.and(I1, &prev, &ok));
                guard
            })
            .collect()
    };

    let fallback_args: Vec<String> = arg_names.clone();
    let reps = plan.reps.clone();
    emit_tiered_entry_dispatch(
        wf,
        "spec_public",
        &arg_names,
        &guards,
        None,
        &mut |blk, values| {
            let raw_args: Vec<(LlvmType, String)> = values
                .iter()
                .zip(reps.iter())
                .map(|(value, rep)| match rep {
                    crate::collectors::SpecParamRep::Boxed
                    | crate::collectors::SpecParamRep::NumberArray
                    | crate::collectors::SpecParamRep::F64 => (DOUBLE, value.clone()),
                    crate::collectors::SpecParamRep::I32 => {
                        (I32, emit_typed_arg_to_raw(blk, TypedParamRep::I32, value))
                    }
                    crate::collectors::SpecParamRep::IntOrUndefined { .. } => {
                        (I64, super::int_arg::encode(blk, value))
                    }
                    crate::collectors::SpecParamRep::TaPtr { .. } => {
                        let bits = blk.bitcast_double_to_i64(value);
                        (I64, blk.and(I64, &bits, crate::nanbox::POINTER_MASK_I64))
                    }
                })
                .collect();
            let fast_args: Vec<(LlvmType, &str)> = raw_args
                .iter()
                .map(|(ty, arg)| (*ty, arg.as_str()))
                .collect();
            blk.call(DOUBLE, &spec_name, &fast_args)
        },
        &mut |blk| {
            let args: Vec<(LlvmType, &str)> = fallback_args
                .iter()
                .map(|arg| (DOUBLE, arg.as_str()))
                .collect();
            blk.call(DOUBLE, generic_body_name, &args)
        },
    );
}

/// Compile a single user function into the module.
pub(super) fn compile_function(
    llmod: &mut LlModule,
    f: &Function,
    func_names: &HashMap<u32, String>,
    strings: &mut StringPool,
    classes: &HashMap<String, &perry_hir::Class>,
    methods: &HashMap<(String, String), String>,
    module_globals: &HashMap<u32, String>,
    module_global_types: &HashMap<u32, perry_hir::types::Type>,
    import_function_prefixes: &HashMap<String, String>,
    enums: &crate::EnumTable,
    static_field_globals: &HashMap<(String, String), String>,
    class_ids: &HashMap<String, u32>,
    func_signatures: &HashMap<u32, (usize, bool, bool)>,
    func_synthetic_arguments: &std::collections::HashSet<u32>,
    module_boxed_vars: &std::collections::HashSet<u32>,
    closure_rest_params: &HashMap<u32, usize>,
    cross_module: &CrossModuleCtx,
    typed_public_trampoline: Option<TypedFunctionTrampolineKind>,
    spec_entry: Option<&SpecFnPlan>,
) -> Result<()> {
    let public_llvm_name = func_names
        .get(&f.id)
        .cloned()
        .ok_or_else(|| anyhow!("function name not resolved for {}", f.name))?;
    // P2: a typed function's public symbol is its boxed entry (§3.3); its
    // one body is `F$sig`, compiled through the spec path below.
    if spec_entry.is_none() && typed_public_trampoline.is_none() {
        if let Some(plan) = cross_module
            .spec_abi_functions
            .get(&f.id)
            .filter(|plan| plan.signature.is_some())
        {
            super::signature_entry::emit_boxed_entry(llmod, f, &public_llvm_name, plan);
            apply_boxed_entry_inline_attrs(llmod, f, &public_llvm_name, plan, cross_module);
            return Ok(());
        }
    }
    let guarded_public_plan = if typed_public_trampoline.is_none() && spec_entry.is_none() {
        cross_module
            .spec_abi_functions
            .get(&f.id)
            .filter(|plan| matches!(plan.dispatch, crate::codegen::SpecDispatch::Guarded))
            .cloned()
    } else {
        None
    };
    let arena_threaded = super::helpers::inline_arena_enabled()
        && typed_public_trampoline.is_none()
        && guarded_public_plan.is_none()
        && spec_entry.is_none()
        && !f.is_async
        && !f.is_generator
        && !f.was_plain_async
        && cross_module.arena_threaded_functions.contains(&f.id);
    let llvm_name = if arena_threaded {
        arena_threaded_function_body_name(&public_llvm_name)
    } else if let Some(plan) = spec_entry {
        // Spec entries are an ADDITIONAL internal symbol next to the ordinary
        // public body — never combined with the typed_abi trampoline scheme
        // (mutual exclusion is enforced at plan selection).
        debug_assert!(typed_public_trampoline.is_none());
        debug_assert_eq!(plan.reps.len(), f.params.len());
        super::spec_abi::spec_entry_name(&public_llvm_name, plan)
    } else if typed_public_trampoline.is_some() || guarded_public_plan.is_some() {
        generic_function_body_name(&public_llvm_name)
    } else {
        public_llvm_name.clone()
    };
    // A separate raw return ABI is admitted only for a closed pure body.
    // The full IEEE body remains below, including its public entry guards.
    let integer_contract = if spec_entry.is_some_and(|plan| {
        plan.signature.is_none()
            && plan
                .reps
                .iter()
                .all(|r| matches!(r, crate::collectors::SpecParamRep::Boxed))
    }) && super::checked_integer::eligible(f, &llmod.target_triple)
    {
        super::integer_contract::prove(f)
    } else {
        None
    };
    if let Some(contract) = integer_contract {
        super::checked_integer::emit(llmod, f, &llvm_name, contract);
    }
    // This-as-a-parameter: a body that reads its dynamic `this` binds it at
    // entry into a rooted `this` slot. The ordinary public body becomes a
    // receiver-taking body (`perry_fn_*$this`, leading `i64 %js_this`) behind
    // a public forwarder that passes `undefined` — what every direct call
    // binds — and the value wrapper passes the receiver it was given. A
    // specialized entry is only ever called directly, so it binds
    // `undefined`. (This-reading functions get no typed clone, spec plan or
    // arena threading, so the other variants never meet this.)
    let reads_this = cross_module.funcs_reading_dynamic_this.contains(&f.id);
    let receiver_body = reads_this && spec_entry.is_none();
    debug_assert!(
        !receiver_body
            || (typed_public_trampoline.is_none()
                && guarded_public_plan.is_none()
                && !arena_threaded),
        "a this-reading function has no public variant but the plain body"
    );
    // R-ARGC: the body takes the argument count in its trailing slot, behind
    // a public adapter for callers that hold a bundle. Its value wrapper's
    // entry and the direct calls of this module pass the count. No typed,
    // specialized or arena-threaded variant admits an `arguments` function.
    let counts_arguments =
        spec_entry.is_none() && cross_module.funcs_counting_arguments.contains(&f.id);
    debug_assert!(
        !counts_arguments
            || (typed_public_trampoline.is_none()
                && guarded_public_plan.is_none()
                && !arena_threaded),
        "an argument-counting function has no public variant but the plain body"
    );
    let counted_function;
    let f = if counts_arguments {
        let mut counted = f.clone();
        counted.params = super::arguments::count_params(&f.params);
        counted_function = counted;
        &counted_function
    } else {
        f
    };
    let llvm_name = if receiver_body {
        crate::expr::body_call::receiver_body_name(&public_llvm_name)
    } else if counts_arguments {
        super::arguments::arguments_length_method_name(&public_llvm_name)
    } else {
        llvm_name
    };

    // Phase A assumes all user-function params are `double`. Parameter
    // registers are named `%arg{LocalId}` so the body can store them into
    // alloca slots keyed by the same HIR LocalId. Specialized entries
    // (representation-selection Phase 2) instead type each parameter register
    // by its rep — raw i32, raw f64, or raw typed-array header pointer (i64).
    let mut params: Vec<(LlvmType, String)> = match spec_entry {
        // P2: `F$sig`'s registers take the signature's representations.
        Some(SpecFnPlan {
            signature: Some(sig),
            reps,
            ..
        }) => f
            .params
            .iter()
            .zip(sig.params.iter().zip(reps))
            .map(|(p, (rep, spec))| {
                let ty = match spec {
                    crate::collectors::SpecParamRep::IntOrUndefined { .. } => I64,
                    _ => super::signature_entry::sig_llvm_ty(*rep),
                };
                (ty, format!("%arg{}", p.id))
            })
            .collect(),
        Some(plan) => f
            .params
            .iter()
            .zip(plan.reps.iter())
            .map(|(p, rep)| (spec_rep_llvm_ty(*rep), format!("%arg{}", p.id)))
            .collect(),
        None => f
            .params
            .iter()
            .map(|p| (DOUBLE, format!("%arg{}", p.id)))
            .collect(),
    };
    if arena_threaded {
        params.push((PTR, "%perry_arena_state".to_string()));
    }
    if receiver_body {
        params.insert(0, (I64, crate::expr::body_call::JS_BODY_THIS.to_string()));
    }

    let ic_base = llmod.ic_counter;
    let buffer_alias_scopes = llmod.buffer_alias_scope_allocator();
    let sig_return = spec_entry
        .and_then(|plan| plan.signature.as_ref())
        .map(|sig| sig.ret);
    let sig_return_zero_tol = spec_entry
        .and_then(|plan| plan.signature.as_ref())
        .is_some_and(|sig| sig.ret_zero_tol);
    // VR-3b: a record result is written to the caller's result
    // words (`record_sig::RESULT_PARAM`); the value returned is its presence.
    let sig_record_return = spec_entry
        .and_then(|plan| plan.record.as_ref())
        .and_then(|r| r.ret);
    if sig_record_return.is_some() {
        params.push((PTR, super::record_sig::RESULT_PARAM.to_string()));
    }
    let lf = llmod.define_function(
        &llvm_name,
        super::signature_entry::sig_llvm_ty(sig_return.unwrap_or(super::FactsRep::Boxed)),
        params,
    );
    let entry_outline_chunk = super::entry_outline::is_entry_chunk(f);
    // #8595: these functions exist specifically to bound backend work. Letting
    // the ordinary or pre-statepoint inliner fold them back into module init
    // would recreate the single giant function before RS4GC/ISel/regalloc.
    // A split region (`split_regions`) exists for the same reason: folding it
    // back into its parent would rebuild the giant function.
    let split_region = super::split_regions::is_region_function(f) && spec_entry.is_none();
    lf.no_inline = entry_outline_chunk || split_region;
    let specialized_entry = spec_entry.is_some();
    // P2 (CWN 11-09): `F$sig` where main had no spec clone replaces the body
    // main's direct sites entered, the public body: it takes its attributes
    // (and not a spec clone's early-inline admission, below).
    let sig_as_public = spec_entry.is_some_and(|plan| {
        plan.signature.is_some()
            && matches!(
                plan.sig_public,
                super::spec_abi::MainPublic::Body | super::spec_abi::MainPublic::TypedTrampoline
            )
    });
    if !specialized_entry || sig_as_public {
        apply_public_inline_attrs(lf, f, cross_module);
    }
    if typed_public_trampoline.is_some()
        || guarded_public_plan.is_some()
        || spec_entry.is_some()
        || arena_threaded
        || receiver_body
    {
        // The count body of a function that does not read `this` stays external
        // like the public symbol it replaces: an internal single-caller body is
        // inlined into its caller and its `Error.stack` frame would vanish.
        lf.linkage = "internal".to_string();
    }
    if counts_arguments && !receiver_body {
        keep_counted_frame(lf);
    }

    // Gen-GC Phase A sub-phase 3a: opt-in shadow-frame emission
    // for user functions. Pointer-typed param + local slots are
    // assigned pre-lowering via `collect_pointer_typed_locals`;
    // the frame is sized to hold all of them. Sub-phase 3b emits
    // the slot-set calls at Let/LocalSet sites to actually
    // populate the frame with live values; today the slots stay
    // zero (the tracer doesn't consume them yet — Phase A ship
    // criterion is "shadow stack is built but not yet consumed").
    // #10663: decided before any statement is lowered.
    crate::codegen::helpers::decide_straight_line_store_outline(lf, &f.body);
    let mut shadow_slot_map = if precise_root_analysis_enabled() {
        let flat_const_ids: std::collections::HashSet<u32> =
            cross_module.flat_const_arrays.keys().copied().collect();
        let m = crate::scope_env::compact_root_slots(
            cross_module
                .closure_writes
                .pointer_locals(&f.params, &f.body, &flat_const_ids),
            &cross_module.scope_map,
        );
        // Root the entry `this` slot of a this-reading body.
        let this_root_slots = usize::from(reads_this);
        lf.enable_shadow_frame((m.len() + this_root_slots) as u32);
        m
    } else {
        std::collections::HashMap::new()
    };
    // #7834: record the raw admission, before the `inline_hint` window narrows
    // it. `lower_call/new_alloc.rs` uses this to decide the inline-bump
    // allocation, which wants "is this code hot" and not "may LLVM's inline
    // threshold move" — an `alwaysinline` callee is excluded from the latter
    // and is the hottest possible case for the former.
    lf.hot_loop_callee = cross_module.hot_loop_callees.contains(&f.id);
    // #7871: the allocator's hotness set. Set from the same well-ordered point
    // as `hot_loop_callee` (before the entry block exists and before any
    // expression is lowered), for the same reason.
    lf.alloc_hot = cross_module.alloc_hot_functions.contains(&f.id);
    let _ = lf.create_block("entry");
    let _verify_body = crate::verify_facts::body_scope(&lf.name);
    crate::verify_facts::raw_body_entry(lf, f.id);
    let _cold = crate::verify_facts::cold_body(f.id);

    let mut boxed_vars = module_boxed_vars.clone();
    super::arguments::add_arguments_mapped_boxes(&f.params, Some(&f.body), &mut boxed_vars);

    // Store each param into an alloca slot, collecting LocalId → slot
    // mappings. We release the &mut LlBlock at scope end before handing
    // the function over to the FnCtx lowering pass.
    //
    // Specialized entries bind per-rep:
    //  - `I32` → straight into a canonical i32 slot (Phase 1 `SlotRep`
    //    mechanism; the raw `%arg` i32 stores with ZERO conversions and no
    //    double slot / no shadow binding — a number is never a GC root).
    //    Plan selection guarantees the param is never reassigned and never
    //    closure-referenced, so the canonical slot is trivially sound.
    //  - `TaPtr` → NaN-box the raw header pointer ONCE into the ordinary
    //    boxed double slot (all generic body paths stay correct). No callee
    //    shadow binding is emitted — see the arm below: every route into this
    //    entry is a Tier-A call whose argument is the caller's proven,
    //    never-reassigned ROOTED binding, which keeps the header live for the
    //    whole call.
    //  - `Boxed`/`F64` → exactly today's binding (a raw f64 IS its box).
    let region_number_params: HashSet<u32> = if split_region {
        super::split_regions::region_number_params(f)
    } else {
        HashSet::new()
    };
    // Parameters the whole-program facts prove Number on every entry take the
    // same once-at-entry conversion as a region's Number parameters.
    let facts_number_params = super::facts_number_locals::facts_number_params(
        &cross_module.wpfacts,
        &f.params,
        &f.body,
        &boxed_vars,
    );
    // The ones the body also writes: proven `let`s, added to that set below.
    let facts_number_written_params = super::facts_number_locals::facts_number_written_params(
        &cross_module.wpfacts,
        &f.params,
        &f.body,
        &boxed_vars,
        f.is_async
            || f.is_generator
            || f.was_plain_async
            || cross_module.local_generator_funcs.contains(&f.id)
            || cross_module.async_step_closures.contains(&f.id),
    );
    let mut spec_i32_param_slots: HashMap<u32, String> = HashMap::new();
    let mut bound_param_slots: HashSet<u32> = HashSet::new();
    // Each parameter's alloca, bound as a root below once the Number-local
    // proof has pruned `shadow_slot_map`.
    let mut param_roots: Vec<(u32, String)> = Vec::new();
    let locals: HashMap<u32, String> = {
        let blk = lf.block_mut(0).unwrap();
        let mut map = HashMap::new();
        for (idx, p) in f.params.iter().enumerate() {
            let mut arg_name = format!("%arg{}", p.id);
            // P2: an I32 register the body writes binds as today's double.
            if spec_entry
                .and_then(|plan| plan.signature.as_ref())
                .is_some_and(|sig| sig.params[idx] == super::FactsRep::I32)
                && !matches!(
                    spec_entry.map(|plan| plan.reps[idx]),
                    Some(crate::collectors::SpecParamRep::I32)
                )
            {
                arg_name = blk.sitofp(I32, &arg_name, DOUBLE);
            }
            match spec_entry.map(|plan| plan.reps[idx]) {
                Some(crate::collectors::SpecParamRep::I32) => {
                    if crate::expr::canonical_i32_locals_enabled() {
                        let slot = blk.alloca(I32);
                        blk.store(I32, &arg_name, &slot);
                        spec_i32_param_slots.insert(p.id, slot);
                    } else {
                        // Phase-1 kill switch: keep the boxed protocol; one
                        // conversion at entry instead of one per call site.
                        let as_f64 = blk.sitofp(I32, &arg_name, DOUBLE);
                        let slot = blk.alloca(DOUBLE);
                        blk.store(DOUBLE, &as_f64, &slot);
                        map.insert(p.id, slot);
                    }
                    continue;
                }
                Some(crate::collectors::SpecParamRep::TaPtr { .. }) => {
                    let boxed = crate::expr::nanbox_pointer_inline(blk, &arg_name);
                    let slot = blk.alloca(DOUBLE);
                    blk.store(DOUBLE, &boxed, &slot);
                    // Keep the exact owner in the callee even when its only
                    // later use is the cached interior pointer. A caller's
                    // binding may be dead after passing this argument.
                    #[cfg(test)]
                    let omit_owner =
                        std::env::var("PERRY_B4_SABOTAGE").ok().as_deref() == Some("spec_owner");
                    #[cfg(not(test))]
                    let omit_owner = false;
                    if !omit_owner {
                        param_roots.push((p.id, slot.clone()));
                    }
                    map.insert(p.id, slot);
                    continue;
                }
                Some(crate::collectors::SpecParamRep::IntOrUndefined { .. }) => {
                    // An integer or `undefined`: no root, so the body's
                    // integer copy folds onto the register.
                    arg_name = super::int_arg::decode(blk, &arg_name);
                    if !boxed_vars.contains(&p.id) {
                        let slot = blk.alloca(DOUBLE);
                        blk.store(DOUBLE, &arg_name, &slot);
                        map.insert(p.id, slot);
                        continue;
                    }
                }
                _ => {}
            }
            let slot = super::arguments::store_param_slot(
                blk,
                p,
                &boxed_vars,
                &cross_module.scope_map,
                &arg_name,
            );
            param_roots.push((p.id, slot.clone()));
            map.insert(p.id, slot);
        }
        map
    };
    // The entry `this` slot: the receiver parameter (or `undefined` for a
    // directly-called specialized entry), stored before the body's first
    // safepoint and bound so a moving collection rewrites it. A sloppy body
    // coerces it in place once the parameters are bound (below).
    let this_stack: Vec<String> = if reads_this {
        let this_shadow_slot_idx = shadow_slot_map.len() as u32;
        let blk = lf.block_mut(0).unwrap();
        let this_slot = blk.alloca(DOUBLE);
        let receiver = if receiver_body {
            blk.bitcast_i64_to_double(crate::expr::body_call::JS_BODY_THIS)
        } else {
            crate::nanbox::double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED))
        };
        blk.store(DOUBLE, &receiver, &this_slot);
        if precise_root_analysis_enabled() {
            blk.call_void(
                "js_shadow_slot_bind",
                &[(I32, &this_shadow_slot_idx.to_string()), (PTR, &this_slot)],
            );
        }
        vec![this_slot]
    } else {
        Vec::new()
    };

    // Param types feed local_types so type-aware dispatch (e.g. string
    // concat detection on a `: string` parameter) works inside the body.
    // Also seed with module global types so functions that access module
    // globals see the correct declared types (e.g., Named("Editor")).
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
    // Specialized entry: stamp the proven reps over the (usually `Any`)
    // declared types BEFORE the native-fact collectors run, so every type
    // predicate (int-valued locals, typed-array receiver classification,
    // integer index proofs) sees the by-construction proof. Sound because
    // plan selection demoted any reassigned/closure-referenced param to
    // `Boxed` — a stamped param provably holds this rep for the whole body.
    if let Some(plan) = spec_entry {
        for ((p, rep), guard) in f
            .params
            .iter()
            .zip(plan.reps.iter())
            .zip(plan.guards.iter())
        {
            if let Some(guard) = guard {
                local_types.insert(p.id, guard.proof.clone());
                continue;
            }
            match rep {
                crate::collectors::SpecParamRep::I32 => {
                    local_types.insert(p.id, perry_hir::types::Type::Int32);
                }
                crate::collectors::SpecParamRep::TaPtr { kind, .. } => {
                    if let Some(class) = spec_ta_kind_class_name(*kind) {
                        local_types.insert(p.id, perry_hir::types::Type::Named(class.to_string()));
                    }
                }
                crate::collectors::SpecParamRep::Boxed
                | crate::collectors::SpecParamRep::NumberArray
                | crate::collectors::SpecParamRep::IntOrUndefined { .. }
                | crate::collectors::SpecParamRep::F64 => {}
            }
        }
    }

    // Pre-walk: which locals need to be boxed? A local is boxed when
    // it's captured by a closure AND written by someone (either the
    // enclosing function or inside a closure). Box-backing lets multiple
    // closures share the same mutable cell — critical for the common
    // `let x = 0; return { get: () => x, set: (n) => x = n }` pattern.
    // Pre-walk: which locals are provably integer-valued? Used by
    // `BinaryOp::Mod` to emit integer modulo instead of libm `fmod()`.
    let clamp_fn_ids: std::collections::HashSet<u32> = cross_module
        .clamp3_functions
        .union(&cross_module.clamp_u8_functions)
        .chain(cross_module.returns_int_functions.iter())
        .copied()
        .collect();
    let flat_const_ids: std::collections::HashSet<u32> =
        cross_module.flat_const_arrays.keys().copied().collect();
    // Spec-entry TaPtr params carry pre-pass-proven constant element counts —
    // feed them to the fact collectors (in-bounds proofs for the wrap-i32
    // additive admission).
    let spec_ta_lens: HashMap<u32, i64> = spec_entry
        .map(|plan| {
            f.params
                .iter()
                .zip(plan.reps.iter())
                .filter_map(|(p, rep)| match rep {
                    crate::collectors::SpecParamRep::TaPtr {
                        const_len: Some(len),
                        ..
                    } => Some((p.id, *len)),
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default();
    // #13740: every TaPtr param, whatever its `const_len`. The #8619 Number-
    // or-`undefined` read proof rests on the binding proof behind `TaPtr`
    // (numeric kind, non-view, never reassigned, sealed), not on the length.
    let spec_ta_params: HashSet<u32> = spec_entry
        .map(|plan| {
            f.params
                .iter()
                .zip(plan.reps.iter())
                .filter_map(|(p, rep)| {
                    matches!(rep, crate::collectors::SpecParamRep::TaPtr { .. }).then_some(p.id)
                })
                .collect()
        })
        .unwrap_or_default();
    let spec_i32_params: HashSet<u32> = spec_entry
        .map(|plan| {
            f.params
                .iter()
                .zip(plan.reps.iter())
                .filter_map(|(p, rep)| {
                    matches!(rep, crate::collectors::SpecParamRep::I32).then_some(p.id)
                })
                .collect()
        })
        .unwrap_or_default();
    // A specialized body may consume parameter type evidence only when its
    // entry contract established it. Raw reps are proven by construction;
    // ordinary boxed params are proven by `js_param_type_guard` on the sole
    // direct route to this clone. The public body still starts with an empty
    // map and therefore remains the conservative fallback for annotation lies.
    let mut spec_param_proofs: HashMap<u32, perry_hir::types::Type> = spec_entry
        .map(|plan| {
            f.params
                .iter()
                .zip(plan.reps.iter())
                .zip(plan.guards.iter())
                .filter_map(|((param, rep), guard)| {
                    let proof = match (guard, rep) {
                        (Some(guard), _) => guard.proof.clone(),
                        (None, crate::collectors::SpecParamRep::I32) => {
                            perry_hir::types::Type::Int32
                        }
                        (None, crate::collectors::SpecParamRep::F64) => {
                            perry_hir::types::Type::Number
                        }
                        (None, crate::collectors::SpecParamRep::TaPtr { kind, .. }) => {
                            perry_hir::types::Type::Named(
                                spec_ta_kind_class_name(*kind)?.to_string(),
                            )
                        }
                        (
                            None,
                            crate::collectors::SpecParamRep::Boxed
                            | crate::collectors::SpecParamRep::IntOrUndefined { .. }
                            | crate::collectors::SpecParamRep::NumberArray,
                        ) => return None,
                    };
                    Some((param.id, proof))
                })
                .collect()
        })
        .unwrap_or_default();
    // A split region's parameters carry the types its only caller proved at
    // the call (`split_regions`): its one body is typed by them.
    if split_region {
        spec_param_proofs.extend(super::split_regions::region_param_proofs(f));
    }
    let spec_bool_params: HashSet<u32> = spec_param_proofs
        .iter()
        .filter_map(|(id, ty)| matches!(ty, perry_hir::types::Type::Boolean).then_some(*id))
        .collect();
    let spec_numeric_params: HashSet<u32> = spec_param_proofs
        .iter()
        .filter_map(|(id, ty)| {
            matches!(
                ty,
                perry_hir::types::Type::Number | perry_hir::types::Type::Int32
            )
            .then_some(*id)
        })
        .collect();
    let spec_number_array_params: HashSet<u32> = spec_param_proofs
        .iter()
        .filter_map(|(id, ty)| {
            matches!(ty, perry_hir::types::Type::Array(element)
                if matches!(element.as_ref(), perry_hir::types::Type::Number | perry_hir::types::Type::Int32))
            .then_some(*id)
        })
        .collect();
    // Unlike source annotations, these proofs are backed by the public
    // wrapper's `js_param_type_guard`.  The guarded-array seed collector may
    // therefore trust that an element is Number-or-undefined in this clone.
    // `--opt-report` (#6952): attribute every representation decision the
    // collectors below make to this function. No-op when the report is off.
    //
    // #7170 R0: this is the only region opener holding both the `FuncId` and
    // `ModuleDispatchFacts`, so it is the only one that can say whether this
    // body's `return new C(...)` sites are already served by #7107's
    // return-shape mechanism. Read by nothing but the report.
    let _life_scope = crate::collectors::life_census::compiling(Some(f.id));
    let _opt_report_scope = crate::opt_report::enter_function_region(
        &f.name,
        cross_module
            .module_dispatch
            .return_shape_class(f.id)
            .is_some(),
    );
    // A typed function's `$sig` body is its only body; any other spec entry
    // is a clone beside the generic body.
    crate::opt_report::mark_specialized(spec_entry.is_some_and(|p| p.signature.is_none()));
    // Lets the whole-program interval proof shows hold only int32 values.
    let facts_int32_lets = super::facts_int32_locals::lets(
        &cross_module.wpfacts,
        &f.body,
        &boxed_vars,
        module_globals,
    );
    let mut native_facts = crate::collectors::collect_native_region_fact_graph_with_spec_params(
        &f.body,
        &f.params,
        &flat_const_ids,
        &clamp_fn_ids,
        &cross_module.clamp3_functions,
        &boxed_vars,
        module_globals,
        // #6369: declared types of module-scope bindings this body reads through.
        &local_types,
        classes,
        &cross_module.compile_time_constants,
        &cross_module.module_dispatch,
        &spec_ta_lens,
        &spec_ta_params,
        &spec_i32_params,
        &spec_numeric_params,
        &spec_number_array_params,
        // #9363: module-scope bindings whose CONSTRUCTION (not annotation)
        // proves a numeric typed-array/Uint8Array kind, so `g[i]` off one is
        // Number-or-`undefined` exactly as a body-local `const` view is.
        &cross_module.module_global_proven_types,
        &facts_int32_lets,
    );
    crate::collectors::bigint64_locals::refine(
        &mut native_facts,
        &f.body,
        &f.params,
        &cross_module.wpfacts,
    );

    // Closed World 5d: the body's typed locals under this variant's entry
    // proofs (the spec clone's guarded parameters that are never rebound).
    let mut code_unit_locals = std::collections::HashSet::new();
    let mut body_entry_proofs = crate::collectors::typed_locals::stable_param_proofs(
        &spec_param_proofs,
        &f.body,
        &boxed_vars,
    );
    // A region's Number parameters were normalized to plain doubles at entry
    // (above), so unlike a spec clone's they are Numbers by construction
    // while never rebound.
    if split_region {
        let rebound = crate::collectors::reassigned_locals(&f.body);
        for id in &region_number_params {
            if !boxed_vars.contains(id)
                && !rebound.contains(id)
                && !crate::collectors::has_any_mutation(&f.body, *id)
            {
                body_entry_proofs.insert(*id, perry_hir::types::Type::Number);
            }
        }
    }
    // Admission already excluded rebound and mutated parameters. A spec
    // clone's own proof (an `Int32` lane) is the stronger fact and stays.
    for id in &facts_number_params {
        body_entry_proofs
            .entry(*id)
            .or_insert(perry_hir::types::Type::Number);
    }
    let typed_locals = crate::collectors::typed_locals::apply(
        &f.body,
        &body_entry_proofs,
        &outer_proofs,
        &boxed_vars,
        module_globals,
        &mut native_facts.representation.number_by_construction_locals,
        &mut code_unit_locals,
    );
    let mut facts_number_lets = super::facts_number_locals::facts_number_lets(
        &cross_module.wpfacts,
        &f.body,
        &boxed_vars,
        module_globals,
    );
    // A written Number parameter is a proven `let`; the parameters are bound
    // as roots only after the drop below, so it never owns a root slot.
    facts_number_lets.extend(facts_number_written_params.iter().copied());
    // A Number-by-construction local cannot ever hold a GC pointer, so it
    // must not pay the root-slot protocol on every assignment.  The shadow
    // map is initially conservative because it is built before the
    // specialization-aware fact graph: an `any` local initialized from a
    // guarded numeric array (and then updated only by numeric expressions)
    // therefore receives a slot even though the later whole-write proof has
    // established that every one of its values is either a Number or the
    // non-pointer `undefined` seed.  Drop those redundant entries before
    // statement lowering.  `enable_shadow_frame` deliberately retains the
    // original upper-bound size, so the remaining preassigned slot indices
    // stay valid even when filtering leaves holes.
    shadow_slot_map.retain(|id, _| {
        boxed_vars.contains(id) || !native_facts.number_by_construction_locals().contains(id)
    });
    // A facts-proven Number `let` never holds a pointer either.
    shadow_slot_map.retain(|id, _| !facts_number_lets.contains(id));
    // R-NUM-UNDEF-LOCAL: nor does a Number-or-`undefined` `let`.
    let number_or_undefined_lets = super::facts_number_locals::number_or_undefined_lets(
        &cross_module.wpfacts,
        &f.body,
        &boxed_vars,
        module_globals,
    );
    shadow_slot_map.retain(|id, _| !number_or_undefined_lets.contains(id));
    // A parameter the entry contract proved Number holds a plain double for
    // the whole body when the body never rebinds or mutates it, exactly as in
    // a typed closure body (`codegen/closure.rs`, Closed World 5d): it owns no
    // root slot. Parameters are bound only after both drops. A bound Number
    // parameter made every read of it a root reload through the launder, and
    // kept its double in an integer register across each call of a recursion.
    if !spec_param_proofs.is_empty() {
        let rebound = crate::collectors::reassigned_locals(&f.body);
        let number_params: HashSet<u32> =
            crate::collectors::typed_locals::number_proof_params(&spec_param_proofs)
                .filter(|id| {
                    !boxed_vars.contains(id)
                        && !rebound.contains(id)
                        && !crate::collectors::has_any_mutation(&f.body, *id)
                })
                .collect();
        shadow_slot_map.retain(|id, _| !number_params.contains(id));
    }
    {
        let blk = lf.block_mut(0).unwrap();
        for (id, slot) in &param_roots {
            if let Some(slot_idx) = shadow_slot_map.get(id).copied() {
                bound_param_slots.insert(slot_idx);
                blk.call_void(
                    "js_shadow_slot_bind",
                    &[(I32, &slot_idx.to_string()), (PTR, slot)],
                );
            }
        }
    }
    // A parameter cell allocation can collect, and after a tail call nothing
    // but these bound slots roots the arguments (`inprocess::tail_calls`).
    let entry_param_cells = super::arguments::box_rooted_parameter_slots(
        lf,
        &f.params,
        &boxed_vars,
        &cross_module.scope_map,
        &locals,
    );
    let shadow_slot_clears_after_stmt = crate::collectors::collect_shadow_slot_clear_points(
        &f.body,
        &shadow_slot_map,
        &cross_module.scope_map,
    );

    if let Some(plan) = spec_entry {
        // `--opt-report` (#6952): the spec-ABI win, recorded at the same site
        // as the PERRY_REPSEL_DEBUG line so the two cannot diverge.
        crate::opt_report::select_spec_entry(f, plan);
        if std::env::var("PERRY_REPSEL_DEBUG").as_deref() == Ok("1") {
            eprintln!(
                "repsel: spec entry '{}' tuple=[{}] [{}]",
                f.name,
                plan.reps
                    .iter()
                    .map(|r| r.label())
                    .collect::<Vec<_>>()
                    .join(","),
                strings.module_prefix()
            );
        }
    }
    // Representation selection is allowed in plain synchronous function bodies
    // only. Async / generator / `was_plain_async` bodies route locals through
    // shared cells (the async-to-generator transform), which the canonical
    // model must not touch. #7128: one derivation for all three
    // representations, each reading its OWN env knob — see
    // `expr::repsel_gates`.
    let repsel_flags =
        crate::expr::RepselContextFlags::for_body(f.is_async, f.is_generator, f.was_plain_async);
    let repsel_allows = repsel_flags.allows_canonical_i32;
    let repsel_str_allows = repsel_flags.allows_canonical_str;
    // #7106: when the context forbids selection for a STRUCTURAL reason, the
    // `Stmt::Let` site still reports one denial per would-be-eligible local, so
    // "async bodies are excluded" is a counted rule rather than a silent zero.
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

    let arena_state_slot = if arena_threaded {
        let slot = lf.alloca_entry(PTR);
        lf.entry_allocas_push_store(PTR, "%perry_arena_state", &slot);
        Some(slot)
    } else {
        None
    };

    // R-NUM-CELL: generator and async bodies keep their cells generic
    // (their locals may live in resumable state).
    let facts_number_cells = if f.is_async || f.is_generator {
        HashSet::new()
    } else {
        super::facts_number_locals::facts_number_cells(
            &cross_module.wpfacts,
            boxed_vars.iter().copied(),
            [],
            &f.body,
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
        declared_flags: Default::default(),
        program_has_worker: cross_module.program_has_worker,
        program_has_tla: cross_module.program_has_tla,
        program_may_register_loader_hooks: cross_module.program_may_register_loader_hooks,
        performance_now_is_clock: cross_module.performance_now_is_clock,
        process_stdio_unlinked: cross_module.process_stdio_unlinked,
        program_has_thread_agents: cross_module.program_has_thread_agents,
        func: lf.owning_js_frame(),
        module_slug: crate::expr::native_region_slug(strings.module_prefix()),
        source_function: f.name.clone(),
        source_function_slug: crate::expr::native_region_slug(&f.name),
        active_region_id: None,
        byte_view_fallback_loop: false,
        native_facts: &native_facts,
        locals,
        local_types,
        proven_local_types: spec_param_proofs,
        typed_locals,
        code_unit_locals,
        confined_arrays: &cross_module.definite_init.confined,
        var_proof_scopes: &cross_module.var_proof_scopes,
        confined_array_read: false,
        guarded_discriminant_aliases: HashMap::new(),
        module_global_proven_types: &cross_module.module_global_proven_types,
        module_global_transfers: &cross_module.module_global_transfers,
        reassigned_locals: crate::collectors::reassigned_locals_and_globals(
            &f.body,
            cross_module
                .module_dispatch
                .globals_written_by_functions(module_globals),
        ),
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
        wpfacts_this: this_stack
            .last()
            .map(|s| vec![(s.clone(), f.id)])
            .unwrap_or_default(),
        this_stack,
        super_called_stack: Vec::new(),
        shared_super_scope_active: false,
        lexical_this_uses_derived_binding: None,
        inline_ctor_return: Vec::new(),
        recv_run: None,
        recv_run_store_member: false,
        fn_ctor_run: None,
        new_target_stack: Vec::new(),
        class_stack: Vec::new(),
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
        closure_captures: HashMap::new(),
        current_closure_ptr: None,
        current_closure_slot: None,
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
        boxed_vars,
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
        integer_locals: native_facts.integer_locals(),
        int_valued_i64_locals: native_facts.int_valued_i64_locals(),
        not_bigint_locals: native_facts.not_bigint_locals(),
        number_by_construction_locals: native_facts.number_by_construction_locals(),
        facts_number_locals: &facts_number_lets,
        facts_number_cells: &facts_number_cells,
        facts_int32_locals: &facts_int32_lets,
        unsigned_i32_locals: native_facts.unsigned_i32_locals(),
        shadow_slot_map,
        persistent_shadow_slots: std::collections::HashSet::new(),
        declared_only_numeric_locals: std::collections::HashSet::new(),
        shadow_slot_clears_after_stmt,
        shadow_slots_bound: bound_param_slots,
        temp_roots: crate::rooting::TempRootPool::default(),
        scoped_temp_roots: Vec::new(),
        arena_state_slot,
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
        // Specialized entries seed the canonical-i32 registry with their raw
        // i32 params (empty otherwise — identical to the pre-phase behavior).
        i64_local_slots: std::collections::HashMap::new(),
        u8_lane_locals: std::collections::HashMap::new(),
        iom: crate::expr::int_or_miss::State::with_registers(
            spec_entry
                .map(|plan| super::int_arg::registers(f, plan))
                .unwrap_or_default(),
        ),
        u8_lane_let: None,
        u8_miss_arm: None,
        exact_lane_locals: std::collections::HashMap::new(),
        local_slot_reps: spec_i32_param_slots
            .keys()
            .map(|id| (*id, crate::expr::SlotRep::I32))
            .collect(),
        i32_counter_slots: spec_i32_param_slots,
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
        spec_i32_params: spec_i32_params.clone(),
        spec_bool_params,
        sig_return: None,
        sig_return_zero_tol: false,
        sig_record_return: None,
        typed_methods: &cross_module.typed_methods,
        typed_element_locals: HashSet::new(),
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
        closure_signatures: &cross_module.closure_signatures,
        typed_i32_closures: &cross_module.typed_i32_closures,
        typed_i1_closures: &cross_module.typed_i1_closures,
        typed_i1_closure_param_reps: &cross_module.typed_i1_closure_param_reps,
        typed_string_closures: &cross_module.typed_string_closures,
        typed_closure_capture_reps: &cross_module.typed_closure_capture_reps,
        was_unrolled: f.was_unrolled,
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
        int32_shadow_plan: crate::expr::int32_shadow::plan(&f.body),
        int32_shadows: std::collections::HashMap::new(),
        number_shadow_plan: crate::expr::number_shadow::plan(&f.body),
        number_shadows: std::collections::HashMap::new(),
        int_twins: crate::expr::int_twin::Twins::of(&f.body),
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

    if let Some(plan) = spec_entry.filter(|plan| plan.signature.is_some()) {
        ctx.sig_return = sig_return;
        ctx.sig_return_zero_tol = sig_return_zero_tol;
        ctx.sig_record_return = sig_record_return;
        ctx.nonnegative_integer_locals
            .extend(super::signature_entry::nonnegative_params(f, plan));
        ctx.int_range_facts
            .extend(super::signature_entry::param_range_facts(f, plan));
    }
    let wrapper_name = format!("__perry_wrap_{}", public_llvm_name);
    if perry_hir::analysis::body_reads_new_target(&f.body) {
        let constructible = !f.is_async && !f.is_generator;
        let published = constructible.then_some(wrapper_name.as_str());
        crate::codegen::new_target::bind_own(&mut ctx, published);
    }
    super::arguments::materialize_arguments_object(
        &mut ctx,
        &f.params,
        Some(&f.body),
        super::arguments::ArgumentsCallee::FunctionWrapper(&wrapper_name),
    );
    for p in &f.params {
        crate::expr::int32_shadow::materialize(&mut ctx, p.id)?;
    }
    if reads_this && !f.is_strict {
        let slot = ctx.this_stack[0].clone();
        crate::expr::body_call::emit_sloppy_receiver_coercion(&mut ctx, &slot);
    }

    // Buffer parameters retain exact receiver/owner starts and resolve the
    // same common-cell preheader as typed parameters. Numeric reads recheck
    // bounds and named-property authority before their single element load.
    for p in &f.params {
        if !matches!(&p.ty, perry_hir::types::Type::Named(n) if n == "Buffer")
            || ctx.boxed_vars.contains(&p.id)
            || crate::collectors::has_any_mutation(&f.body, p.id)
        {
            continue;
        }
        if let Some(slot) = ctx.locals.get(&p.id).cloned() {
            let value = ctx.block().load(DOUBLE, &slot);
            crate::expr::byte_cell::materialize_param(
                &mut ctx,
                p.id,
                &value,
                &[crate::runtime_abi::GC_TYPE_BUFFER],
            );
        }
    }

    // Representation-selection Phase 2: bind each `TaPtr` param as a PROVEN
    // BufferViewSlot with the data pointer hoisted ONCE at entry (modeled on
    // the Buffer-param hoist above). The call-site pre-pass proved a fresh
    // non-view construction, so kind/data/length are fixed for the array's
    // lifetime: element accesses lower through the strong bare-load machinery
    // (`ta_int_elem_load_is_i32_provable`, `lower_typed_array_load`, the
    // proven-view checked tier) with bounds checks against the entry length —
    // and NEVER through the per-site guarded fast paths (`ta_param_f64_read`
    // skips receivers with a registered view slot). The callee binds the
    // exact owner and keeps that binding live after its safepoints; the hoisted
    // data pointer stays valid because the HEADER itself never moves —
    // `typed_array_alloc` allocates header + inline payload in the OLD arena
    // (`arena_alloc_gc_old`, `GC_FLAG_TENURED`), which the nursery copying
    // minor never relocates, and old-page defrag skips its type
    // (`BYTE_CELLS_MOVE`, asserted in `spec_abi.rs`). Note the reason is
    // header residency, not "storage is non-movable": the value in `%arg` is
    // the header, and hoisting data+length reads THROUGH it (#6981). The
    // data pointer and length stay valid only because every call site passes
    // a SEALED binding and this param is itself sealed in the body
    // (`spec_abi_sites::buffer_exposed_bindings`): construction alone does
    // not keep them, since `array.buffer.transfer()` detaches the store.
    if let Some(plan) = spec_entry {
        for (p, rep) in f.params.iter().zip(plan.reps.iter()) {
            let crate::collectors::SpecParamRep::TaPtr { kind, const_len } = rep else {
                continue;
            };
            let Some((elem, width)) = spec_ta_kind_elem_width(*kind) else {
                continue;
            };
            let Some(param_slot) = ctx.locals.get(&p.id).cloned() else {
                continue;
            };
            ctx.block().emit_raw(format!(
                "; bytes.spec.owner.root owner={}",
                param_slot.trim_start_matches('%')
            ));
            ctx.receiver_descriptors
                .retain_byte_owner(param_slot.clone(), param_slot.clone());
            ctx.block().retain_byte_owner_root_slot(&param_slot);
            let arg_val = ctx.block().load(DOUBLE, &param_slot);
            let (length, data_ptr) = crate::expr::byte_cell::spec_param_storage(&mut ctx, &arg_val);
            let data_slot = ctx.func.alloca_entry(PTR);
            ctx.block().store(PTR, &data_ptr, &data_slot);
            // The sealed call-site/body proof excludes detach, resize and
            // rebinding. Hoist the actual length alongside data, rather than
            // repeatedly reading an aliasable owner header inside the loop.
            let length_slot = ctx.func.alloca_entry(I32);
            ctx.block().store(I32, &length, &length_slot);
            #[cfg(test)]
            let length_slot =
                if std::env::var("PERRY_B4_SABOTAGE").ok().as_deref() == Some("spec_extent") {
                    let raw = crate::expr::unbox_to_i64(ctx.block(), &arg_val);
                    ctx.block().inttoptr(I64, &raw)
                } else {
                    length_slot
                };
            ctx.block().emit_raw(format!(
                "; bytes.spec.extent.hoist data={} length={}",
                data_slot.trim_start_matches('%'),
                length_slot.trim_start_matches('%')
            ));
            let scope_idx = ctx.buffer_alias_scopes.allocate();
            ctx.buffer_data_slots
                .insert(p.id, (data_slot.clone(), scope_idx));
            ctx.receiver_descriptors.materialize_buffer_view(
                p.id,
                BufferViewSlot {
                    data_slot,
                    length_slot: Some(length_slot),
                    scope_idx: Some(scope_idx),
                    elem,
                    element_width_bytes: width,
                    index_unit: BufferIndexUnit::Element,
                    view_byte_offset: Some(0),
                    length_offset_from_data: 0,
                    // Distinct `TaPtr` args are distinct fresh allocations
                    // (the Tier A call-site match rejects duplicate locals),
                    // so pairwise noalias holds by construction.
                    alias: AliasState::NoAliasProven,
                    length_source: Some(match const_len {
                        Some(len) => LengthSource::Constant(*len),
                        None => LengthSource::Unknown,
                    }),
                    native_owned: None,
                    pointer_state: BufferViewPointerState::Stable,
                    storage_inline_proven: true,
                    inline_until_exposed: false,
                    // Every call site passes a sealed binding.
                    length_fixed: true,
                },
            );
        }
    }

    // #9060 follow-up: resolve loop-called immutable callee bindings once at
    // entry (parameters only here — the plain-function path has no module-wide
    // reassignment oracle in scope for captures/globals). Skipped for async
    // bodies: their entry SSA values do not survive the CPS rewrite.
    if !f.is_async {
        let param_ids: std::collections::HashSet<u32> = f.params.iter().map(|p| p.id).collect();
        super::helpers::emit_callee_binding_resolutions(
            &mut ctx, &f.body, &param_ids, None, false,
        )?;
    }

    // Stable byte parameters indexed in loops resolve their backing once. This proof
    // never treats an owning buffer's +8 byte payload as a pointer, and does
    // not cache length across detach or resize. Async/generator continuations
    // and mutable/mapped parameters need their per-access receiver guards.
    if !f
        .params
        .iter()
        .any(|param| param.arguments_object.is_some())
        && !f.is_async
        && !f.is_generator
        && !f.was_plain_async
        && !ctx.disable_buffer_fast_path
    {
        for param in &f.params {
            if ctx.boxed_vars.contains(&param.id) || ctx.reassigned_locals.contains(&param.id) {
                continue;
            }
            let object = perry_hir::Expr::LocalGet(param.id);
            crate::lower_call::dataview_intrinsic::install_param_proof(&mut ctx, &f.body, param.id);
            if crate::expr::u8_buffer_read::loop_param_is_accessed(&f.body, param.id) {
                if let Some(kind) = crate::expr::ta_element_read::receiver_kind(&ctx, &object) {
                    if let Some(slot) = ctx.locals.get(&param.id).cloned() {
                        let boxed = ctx.block().load(DOUBLE, &slot);
                        crate::expr::ta_element_read::materialize_param(
                            &mut ctx, param.id, &boxed, kind,
                        );
                    }
                }
            }
            if !crate::expr::u8_buffer_read::u8_buffer_receiver_eligible(&ctx, &object)
                || !crate::expr::u8_buffer_read::byte_view_param_is_used(&f.body, param.id)
            {
                continue;
            }
            if let Some(slot) = ctx.locals.get(&param.id).cloned() {
                let boxed = ctx.block().load(DOUBLE, &slot);
                crate::expr::u8_buffer_read::materialize_byte_view_param(
                    &mut ctx, param.id, &boxed,
                );
            }
        }
    }

    if let Some(contract) = integer_contract {
        super::checked_integer::dispatch(&mut ctx, f, &llvm_name, contract)?;
    }

    // #10812: throw a catchable RangeError before the native stack runs out.
    crate::expr::numeric_order::parameters_ready(&mut ctx, &f.params);
    let stack_guard_site = crate::expr::stack_guard::emit_stack_guard(&mut ctx);
    crate::expr::agent_ptr::begin_activation(&mut ctx);
    super::facts_number_locals::emit_param_witnesses(
        &mut ctx,
        &facts_number_params,
        &facts_number_written_params,
    );
    super::facts_rep::bind_params(&mut ctx, &facts_number_params, &facts_number_written_params);
    // R-TA-HOLD: never in a body that is suspended and resumed mid-loop.
    let resumable = f.is_async
        || f.is_generator
        || ctx.local_generator_funcs.contains(&f.id)
        || ctx.async_step_closures.contains(&f.id);
    crate::expr::ta_hold::install(&mut ctx, &f.params, &f.body, resumable);
    if f.is_async {
        stmt::lower_async_rejecting_top_level_stmts(&mut ctx, &f.body)
            .with_context(|| format!("lowering async body of '{}'", f.name))?;
    } else {
        stmt::lower_top_level_stmts(&mut ctx, &f.body)
            .with_context(|| format!("lowering body of '{}'", f.name))?;
    }
    debug_assert_eq!(
        ctx.leaf_checked_copy_depth, 0,
        "a checked loop copy was left open"
    );

    // A function that falls off the end without an explicit `return`
    // returns `undefined` in JS — emit the NaN-boxed TAG_UNDEFINED
    // value so the LLVM verifier has a terminator AND user code that
    // does `f() === undefined` / `f() !== undefined` observes the
    // correct value. For async functions, wrap undefined in a
    // resolved promise so callers can await the result.
    if !ctx.block().is_terminated() {
        if let Some(r) = ctx.sig_record_return {
            // A completion without `return` is the absent record.
            super::record_sig::lower_return(&mut ctx, r, None)?;
        }
    }
    if !ctx.block().is_terminated() && ctx.sig_return == Some(super::FactsRep::I32) {
        // P2: the facts prove an I32 entry never completes normally.
        let undef = crate::nanbox::double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
        super::signature_entry::witness_return(&mut ctx, super::FactsRep::I32, &undef);
        ctx.block().unreachable();
    }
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
    let site_hash = spec_site_hash(ctx.strings.module_prefix());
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
    drop(ctx); // releases &mut LlFunction borrow on llmod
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
    // A specialized clone whose lowered body is small flattens into its
    // direct callers (and its guarded trampoline) before statepoint
    // rewriting, as an exact-receiver method clone does (`method.rs`). The
    // budget is the clone's real IR size. `PERRY_SPEC_INLINE=0` keeps the
    // clone out of line.
    if spec_entry.is_some()
        && !sig_as_public
        && !f.is_async
        && !f.is_generator
        && !f.was_plain_async
        && std::env::var("PERRY_SPEC_INLINE").as_deref() != Ok("0")
    {
        let callable_worker = llmod.callable_worker;
        if let Some(lowered) = llmod.function_named_mut(&llvm_name) {
            if !lowered.is_preserve_none() {
                lowered.frame_gated_preinline = true;
                if callable_worker {
                    lowered.defer_self_preinline(f.body.len());
                } else if super::helpers::guarded_specialization_admits_preinline(
                    lowered.estimated_ir_bytes(),
                    f.body.len(),
                ) {
                    lowered.pre_statepoint_inline = true;
                    // Under the physical-site growth bound with the other
                    // guarded bodies (`preinline_growth`).
                    lowered.guarded_preinline = true;
                }
            }
        }
    }
    if let Some(kind) = typed_public_trampoline {
        emit_public_typed_function_trampoline(llmod, f, &public_llvm_name, &llvm_name, kind);
    } else if let Some(plan) = guarded_public_plan.as_ref() {
        if spec_clone_consumes_no_proof(llmod, &public_llvm_name, &llvm_name, plan, &site_hash) {
            // The guard would decide between two identical bodies: take the
            // generic body unconditionally and skip the per-call validation.
            emit_public_forwarder(llmod, f, &public_llvm_name, &llvm_name);
            // The forwarder and the generic body it reaches flatten into
            // their callers on the same budget a specialized clone gets: this
            // is the same small leaf, it only proved nothing worth a clone
            // (`sign(c: Color)` on a string-literal union).
            if !crate::stmt::this_field_fast_off()
                && !f.is_async
                && !f.is_generator
                && !f.was_plain_async
                && std::env::var("PERRY_SPEC_INLINE").as_deref() != Ok("0")
                && !llmod.callable_worker
            {
                let admits = llmod
                    .function_estimated_ir_bytes(&llvm_name)
                    .is_some_and(|bytes| {
                        super::helpers::guarded_specialization_admits_preinline(bytes, f.body.len())
                    });
                if admits {
                    for name in [&llvm_name, &public_llvm_name] {
                        if let Some(lowered) = llmod.function_named_mut(name) {
                            if !lowered.is_preserve_none() {
                                lowered.pre_statepoint_inline = true;
                                lowered.frame_gated_preinline = true;
                            }
                        }
                    }
                }
            }
        } else {
            emit_public_spec_function_trampoline(llmod, f, &public_llvm_name, &llvm_name, plan);
        }
    } else if arena_threaded {
        emit_public_arena_threaded_wrapper(llmod, f, &public_llvm_name, &llvm_name);
    } else if receiver_body && counts_arguments {
        let counted = super::arguments::arguments_length_method_name(&public_llvm_name);
        emit_public_receiverless_forwarder(llmod, f, &counted, &llvm_name);
        if let Some(forwarder) = llmod.function_named_mut(&counted) {
            keep_counted_frame(forwarder);
        }
        emit_public_bundle_adapter(llmod, f, &public_llvm_name, &counted);
    } else if receiver_body {
        emit_public_receiverless_forwarder(llmod, f, &public_llvm_name, &llvm_name);
    } else if counts_arguments {
        emit_public_bundle_adapter(llmod, f, &public_llvm_name, &llvm_name);
    }
    Ok(())
}

/// P2 (CWN 11-09): a typed function's boxed entry takes the attributes of
/// the public symbol main emitted (`plan.sig_public`): the guarded
/// trampoline's (`emit_public_spec_function_trampoline`: an optimization
/// boundary, admitted to the early inliner by the size of the body it
/// enters, here `F$sig`), the typed_abi trampoline's (none), or the public
/// body's (`apply_public_inline_attrs`).
fn apply_boxed_entry_inline_attrs(
    llmod: &mut LlModule,
    f: &Function,
    public_name: &str,
    plan: &SpecFnPlan,
    cross_module: &CrossModuleCtx,
) {
    use super::spec_abi::MainPublic;
    let sig_name = super::spec_abi::spec_entry_name(public_name, plan);
    let statements = f.body.len();
    let admit = std::env::var("PERRY_SPEC_INLINE").as_deref() != Ok("0")
        && !f.is_async
        && !f.is_generator
        && !f.was_plain_async;
    let callable_worker = llmod.callable_worker;
    let preinline = admit
        && !callable_worker
        && llmod
            .function_estimated_ir_bytes(&sig_name)
            .is_some_and(|ir_bytes| {
                super::helpers::guarded_specialization_admits_preinline(ir_bytes, statements)
            });
    let Some(entry) = llmod.function_named_mut(public_name) else {
        return;
    };
    match plan.sig_public {
        MainPublic::GuardedSpec => {
            entry.no_inline = true;
            entry.pre_statepoint_inline = preinline;
            entry.frame_gated_preinline = true;
            if admit && callable_worker {
                entry.defer_body_preinline(statements, sig_name);
            }
        }
        MainPublic::TypedTrampoline => {}
        MainPublic::Body | MainPublic::SpecBody => {
            apply_public_inline_attrs(entry, f, cross_module)
        }
    }
}

/// The inline attributes of `f`'s public body. Backend-bounding chunks and
/// split regions never inline (#8595). P2 (CWN 11-09): a typed function's
/// boxed entry is that public symbol and takes the same attributes.
///
/// Small leaf functions (≤ 8 statements) get alwaysinline so LLVM
/// exposes their operations to the caller's optimizer context — critical
/// for vectorizing clamp helpers and similar patterns. Excluded:
/// async/generator functions, AND functions rewritten by the
/// async-to-generator pre-pass (was_plain_async=true). Inlining the
/// rewritten wrapper into its caller breaks GC-root coverage of the
/// step closure's iter capture, hanging async chains (issue #447).
/// Inline-hot-small (PERRY_INLINE_HOT_SMALL, default ON): bias — do not
/// force — LLVM toward inlining a *small* function that has a *hot* (in-loop)
/// call site. `inlinehint` only raises LLVM's inline threshold for this
/// callee; its `-O3` growth budget still refuses cold/oversized inlines, so
/// cold utility functions never bloat the binary (that is the anti-bloat
/// property, proved by the binary-size gate). We skip `alwaysinline`
/// functions (the hint would be redundant) and async/generator forms.
/// Try-containing functions are ordinary inline candidates: invoke-based EH needs no
/// noinline (#7302).
pub(super) fn apply_public_inline_attrs(
    lf: &mut crate::function::LlFunction,
    f: &Function,
    cross_module: &CrossModuleCtx,
) {
    let entry_outline_chunk = super::entry_outline::is_entry_chunk(f);
    let split_region = super::split_regions::is_region_function(f);
    lf.no_inline = entry_outline_chunk || split_region;
    let plain = !entry_outline_chunk
        && !split_region
        && !f.is_async
        && !f.is_generator
        && !f.was_plain_async;
    if plain && f.body.len() <= 8 {
        lf.force_inline = true;
    }
    if plain
        && !lf.force_inline
        && inline_hot_small_enabled()
        && (INLINE_HOT_SMALL_MIN..=inline_hot_small_size_cap()).contains(&f.body.len())
        && cross_module.hot_loop_callees.contains(&f.id)
    {
        lf.inline_hint = true;
    }
}

/// A counted body is called with a constant count, which lets the inliner fold
/// its branches and drop its `Error.stack` frame; the public symbol it replaces
/// kept the frame. `closed_targets::apply` keeps it a call unless the body is
/// frame-silent, the rule a size-admitted specialized clone already follows.
fn keep_counted_frame(lf: &mut crate::function::LlFunction) {
    lf.frame_gated_inline = true;
}

/// The public `perry_fn_*` symbol of a this-reading function: every direct
/// call binds no receiver, so it forwards to the receiver-taking body with
/// `undefined`.
fn emit_public_receiverless_forwarder(
    llmod: &mut LlModule,
    f: &Function,
    public_name: &str,
    receiver_body_name: &str,
) {
    let params: Vec<(LlvmType, String)> = f
        .params
        .iter()
        .map(|p| (DOUBLE, format!("%arg{}", p.id)))
        .collect();
    let wf = llmod.define_function(public_name, DOUBLE, params.clone());
    wf.force_inline = true;
    let _ = wf.create_block("entry");
    let mut call_args: Vec<(LlvmType, &str)> =
        vec![(I64, crate::expr::body_call::JS_THIS_UNDEFINED)];
    call_args.extend(params.iter().map(|(ty, a)| (*ty, a.as_str())));
    let blk = wf.block_mut(0).unwrap();
    let value = blk.call(DOUBLE, receiver_body_name, &call_args);
    blk.ret(DOUBLE, &value);
}

/// R-ARGC: the public `perry_fn_*` symbol of an argument-counting function.
/// A caller that only knows the public ABI (another module, a spread call)
/// passes the argument bundle; the body wants its length. The length read
/// can collect, so the arguments cross it in rooted slots.
fn emit_public_bundle_adapter(
    llmod: &mut LlModule,
    f: &Function,
    public_name: &str,
    counted_body: &str,
) {
    let names: Vec<String> = f.params.iter().map(|p| format!("%arg{}", p.id)).collect();
    let params = names.iter().map(|n| (DOUBLE, n.clone())).collect();
    let wf = llmod.define_function(public_name, DOUBLE, params);
    wf.enable_shadow_frame(names.len() as u32);
    let _ = wf.create_block("entry");
    let slots: Vec<String> = names
        .iter()
        .enumerate()
        .map(|(i, name)| crate::call_entry::bind(wf, i, DOUBLE, name))
        .collect();
    let (bundle, declared) = slots.split_last().expect("a counting function has a slot");
    let blk = wf.block_mut(0).unwrap();
    let bundle = blk.load(DOUBLE, bundle);
    let bundle = blk.bitcast_double_to_i64(&bundle);
    let count = blk.call(I32, "js_array_length", &[(I64, &bundle)]);
    let count = blk.uitofp(I32, &count, DOUBLE);
    let mut values: Vec<String> = declared.iter().map(|s| blk.load(DOUBLE, s)).collect();
    values.push(count);
    let args: Vec<(LlvmType, &str)> = values.iter().map(|v| (DOUBLE, v.as_str())).collect();
    let value = blk.call(DOUBLE, counted_body, &args);
    blk.ret(DOUBLE, &value);
}
