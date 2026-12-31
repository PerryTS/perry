use super::*;
use crate::codegen::param_registers::{boxed_params, param_register};

/// P2 (CWN 11-09): a typed function's boxed entry takes the attributes of
/// the public symbol main emitted (`plan.sig_public`): the guarded
/// trampoline's (`emit_public_spec_function_trampoline`: an optimization
/// boundary, admitted to the early inliner by the size of the body it
/// enters, here `F$sig`), the typed_abi trampoline's (none), or the public
/// body's (`apply_public_inline_attrs`).
pub(super) fn apply_boxed_entry_inline_attrs(
    llmod: &mut LlModule,
    f: &Function,
    public_name: &str,
    plan: &SpecFnPlan,
    cross_module: &CrossModuleCtx,
) {
    use super::super::spec_abi::MainPublic;
    let sig_name = super::super::spec_abi::spec_entry_name(public_name, plan);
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
                super::super::helpers::guarded_specialization_admits_preinline(ir_bytes, statements)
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
pub(in super::super) fn apply_public_inline_attrs(
    lf: &mut crate::function::LlFunction,
    f: &Function,
    cross_module: &CrossModuleCtx,
) {
    let entry_outline_chunk = super::super::entry_outline::is_entry_chunk(f);
    let split_region = super::super::split_regions::is_region_function(f);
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
pub(super) fn keep_counted_frame(lf: &mut crate::function::LlFunction) {
    lf.frame_gated_inline = true;
}

/// The public `perry_fn_*` symbol of a this-reading function: every direct
/// call binds no receiver, so it forwards to the receiver-taking body with
/// `undefined`.
pub(super) fn emit_public_receiverless_forwarder(
    llmod: &mut LlModule,
    f: &Function,
    public_name: &str,
    receiver_body_name: &str,
) {
    let params: Vec<(LlvmType, String)> = boxed_params(f.params.len()).collect();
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

/// R-ARGC, R-ARGV: the public `perry_fn_*` symbol of a function whose body
/// takes no bundle. A caller that only knows the public ABI (another module, a
/// spread call) passes the argument bundle; the body wants its length, or that
/// and the leading elements. The bundle read can collect, so the arguments
/// cross it in rooted slots.
pub(super) fn emit_public_bundle_adapter(
    llmod: &mut LlModule,
    f: &Function,
    public_name: &str,
    counted_body: &str,
    slot: Option<crate::codegen::arguments::ArgumentSlot>,
) {
    let names: Vec<String> = (0..f.params.len()).map(param_register).collect();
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
    let width = crate::codegen::arguments::value_roots(slot);
    let buffer = (width > 0).then(|| wf.alloca_entry_array(DOUBLE, width as usize + 1));
    let blk = wf.block_mut(0).unwrap();
    let bundle = blk.load(DOUBLE, bundle);
    let trailing = if let Some(buffer) = buffer {
        blk.call_void(
            "js_arguments_bundle_values",
            &[(DOUBLE, &bundle), (I32, &width.to_string()), (PTR, &buffer)],
        );
        crate::codegen::arguments::argument_values_slot(blk, &buffer)
    } else {
        let bundle = blk.bitcast_double_to_i64(&bundle);
        let count = blk.call(I32, "js_array_length", &[(I64, &bundle)]);
        blk.uitofp(I32, &count, DOUBLE)
    };
    let mut values: Vec<String> = declared.iter().map(|s| blk.load(DOUBLE, s)).collect();
    values.push(trailing);
    let args: Vec<(LlvmType, &str)> = values.iter().map(|v| (DOUBLE, v.as_str())).collect();
    let value = blk.call(DOUBLE, counted_body, &args);
    blk.ret(DOUBLE, &value);
}
