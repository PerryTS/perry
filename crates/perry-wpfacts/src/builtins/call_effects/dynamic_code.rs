//! Effects of interpreted code: eval, the Function constructor and async
//! hooks.

use crate::builtins::*;

/// E14: interpreted code may run; it can patch `Object.prototype`.
pub fn set_dyn_eval(m: &mut Model, why: &str) {
    interpreted_code_runs(m);
    if m.dyn_eval.is_none() {
        m.dyn_eval = Some(why.to_string());
        drain_ns_pair_replay(m);
        // Interpreted code may call async_hooks.createHook itself.
        async_hook_may_run(m, why);
        m.rel(|| format!("dyneval {}", why.replace(' ', "\\s")));
        if m.explain {
            eprintln!("perry: wpfacts explain: dynamic code reachable: {why}");
        }
        // The global object: `interpreted_code_runs` (code runs only with
        // a linked interpreter; without one the Function constructor
        // throws).
    }
}

/// An async_hooks hook may be enabled: a reached call may be the native
/// `createHook` (its token is a callee there), or interpreted code may run
/// (DECISIONS 150). A reached call of the native `executionAsyncResource`
/// hands the program the current resource as an unknown value: the same. Each value declared `async_resource`, made before or
/// after in the solve, goes to the hook's `init`.
pub fn async_hook_may_run(m: &mut Model, why: &str) {
    if m.async_hooks.is_some() {
        return;
    }
    m.async_hooks = Some(why.to_string());
    m.rel(|| format!("asynchook {}", why.replace(' ', "\\s")));
    for (n, name) in std::mem::take(&mut m.async_resources) {
        async_resource(m, n, name);
    }
}

/// `async_resource(slot)` of native `name`: the runtime gives the slot's
/// values to `init` of every enabled hook (unknown code), so they escape
/// while a hook may be enabled; until then they wait for one.
pub fn async_resource(m: &mut Model, n: NodeId, name: &'static str) {
    let Some(why) = m.async_hooks.clone() else {
        m.async_resources.push((n, name));
        return;
    };
    let r = m.reason(&format!(
        "{name} hands its resource to async_hooks init ({why})"
    ));
    m.sink_node(n, r);
}

/// The generic arm of a namespace pair skips the original member
/// (`Model::call_tok`); interpreted code that may run replaces the member
/// where no solve sees it, so the call's result is unknown code's.
pub(crate) fn interp_replaced_pair_call(m: &mut Model, call: CallId) {
    m.with_native(call, |m, call| {
        unknown_method(m, call, "namespace member replaced by interpreted code")
    });
}

/// Gives the queued namespace-pair calls (`Model::ns_pair_replay`) their
/// unknown result once `Model::interp_reachable` holds. Every transition
/// that can make it hold calls this: the interpreter running, `dyn_eval`
/// being set, and a call of ⊤ (`top_calls`).
pub(crate) fn drain_ns_pair_replay(m: &mut Model) {
    if m.interp_reachable() {
        for call in std::mem::take(&mut m.ns_pair_replay) {
            interp_replaced_pair_call(m, call);
        }
    }
}

/// DECISIONS 235: interpreted code may run, from a real eval-like source
/// site or a solved call or construct that may be the Function constructor
/// (a ⊤ callee, the constructor token, the constructor given to unknown
/// code). With the interpreter linked it reads any global and writes the program's (E20;
/// the prototype-write guard does not cover it) and catches what compiled
/// code throws into its `try`. Without it the Function constructor throws.
pub fn interpreted_code_runs(m: &mut Model) {
    if !m.interp_linked || m.interp_runs {
        return;
    }
    m.interp_runs = true;
    // It reaches `module.syncBuiltinESMExports` by name.
    crate::builtins::esm_sync_may_run(m);
    drain_ns_pair_replay(m);
    // It holds the global object (`Function('return this')()`, `this` of
    // indirect eval) and gives it to compiled code as ⊤: a store into ⊤ may
    // write any global and any built-in object (`global_in_top`).
    note_global_in_top(m);
    // It reads any built-in object's program fields by name (rule R1).
    m.builtin_fields_interp();
    // It writes the program's globals, never a realm-declared one: those are
    // the global object's builtin members (owner rule 2026-11-29), which it
    // neither rebinds, defines nor deletes (`PROGRAM_GLOBAL_KEY`).
    let gt = m.tok(crate::model::TokKind::Builtin(BuiltinNs::GlobalThis));
    let pk = m.atom(crate::PROGRAM_GLOBAL_KEY);
    note_native_write(m, gt, Some(Key::Named(pk)), "interpreted code may run");
    let r = m.reason("thrown where interpreted code can catch it");
    let thrown = m.thrown;
    // It throws what it holds too.
    m.add_top(thrown, |_| "thrown by interpreted code".into());
    m.add_prim(thrown, prim::ALL);
    m.thrown_reason = Some(r);
    m.sink_node(thrown, r);
    // THROW-EXTENT: the throws of the extent nodes complete in their
    // regions now that interpreted code may be below them
    // (`Model::extent_region`).
    for (e, region) in std::mem::take(&mut m.extent_pending) {
        m.edge(e, region);
    }
}

/// Without the interpreter linked (`Model::interp_linked`: the driver's
/// link decision, the one that installs the runtime's `dyn-eval`), a call or
/// construct of the Function-constructor token runs no program code, so it
/// gives nothing to unknown code. The Function constructor converts every
/// argument to a string first (`toString`/`valueOf` run: the ToPrimitive
/// protocol), then throws a TypeError (perry-runtime
/// `js_function_ctor_from_strings_impl`). The constructors of the other
/// function kinds (`dynamic_function_ctor`) run nothing and return
/// `undefined`, or under `new` an object of the runtime's. Six arguments or
/// a spread may be the runtime's depd `wrapfunction` shape, which returns a
/// runtime-made function: that call runs code (true), as does any call with
/// the interpreter linked. `skip`: leading arguments that are not the
/// constructor's (`Function.call`'s `this`).
pub(crate) fn function_ctor_runs_code(
    m: &mut Model,
    call: CallId,
    skip: usize,
    construct: bool,
) -> bool {
    let c = &m.calls[call as usize];
    if m.interp_linked || !c.spread.is_empty() || c.args.len().saturating_sub(skip) == 6 {
        return true;
    }
    m.diagnostic_builtin(call, |_| {
        "Function constructor without an interpreter".into()
    });
    source_text_args(m, call, skip);
    let c = m.calls[call as usize].clone();
    if construct {
        m.add_top(c.ret, |_| "result: new of a function constructor".into());
    }
    m.add_prim(c.ret, prim::UNDEF);
    false
}

/// The Function constructor's arguments are source text: it converts each
/// one to a string (7.1.17 ToString, ToPrimitive first: the argument's own
/// `@@toPrimitive`, `toString` or `valueOf` runs) before it does anything
/// else. `skip`: leading arguments that are not the constructor's.
fn source_text_args(m: &mut Model, call: CallId, skip: usize) {
    let c = m.calls[call as usize].clone();
    let r = m.reason("ToPrimitive");
    for &a in c.args_from(skip).iter() {
        m.cons(
            a,
            Cons::Implicit {
                reason: r,
                proto: Protocol::ToPrimitive,
                region: m.thrown,
            },
        );
    }
}

/// Rule DYN-SRC (ECMA-262 20.2.1.1.1 CreateDynamicFunction; DECISIONS
/// 150/235): with the interpreter linked, a call or `new` of the Function
/// constructor converts each argument to a string (`source_text_args`),
/// parses the text and makes a function of interpreted code. That function
/// holds the text, never an argument value, and the constructor runs none of
/// it: the arguments meet only the ToPrimitive protocol, as without the
/// interpreter, and are given to no unknown code. The result is the new
/// function, a value of interpreted code (⊤: a call of it hands it that
/// call's arguments); the parse may throw a SyntaxError. From here on
/// interpreted code may run (`set_dyn_eval`). A spread argument list runs
/// the iterator protocol first: it keeps the unknown-method model, as does
/// the rule's switch off (`Model::dyn_src`). `skip`: leading arguments that
/// are not the constructor's (`Function.call`'s `this`, which it ignores).
pub(crate) fn dynamic_function(m: &mut Model, call: CallId, skip: usize, why: &str) -> bool {
    if !m.dyn_src || !m.calls[call as usize].spread.is_empty() {
        return false;
    }
    set_dyn_eval(m, why);
    source_text_args(m, call, skip);
    let (ret, region) = {
        let c = &m.calls[call as usize];
        (c.ret, c.region)
    };
    m.add_top(ret, |_| {
        "a function of interpreted code the Function constructor made".into()
    });
    let err = m.runtime_error();
    m.add_tok(region, err);
    true
}

/// Rule DYN-SRC for an indirect eval (19.2.1.1 PerformEval): an argument
/// that is not a string is the result, unchanged, and no code runs; a string
/// is run as global code. The argument is given to no unknown code either
/// way: the result is the argument's values beside whatever the global code
/// completes with (⊤), and what that code throws it throws through `thrown`
/// (`interpreted_code_runs`). A spread argument list keeps the
/// unknown-method model.
pub(crate) fn indirect_eval(m: &mut Model, call: CallId) -> bool {
    if !m.dyn_src || !m.calls[call as usize].spread.is_empty() {
        return false;
    }
    set_dyn_eval(m, "E14 indirect eval call");
    let c = m.calls[call as usize].clone();
    if let Some(&a) = c.args.first() {
        m.edge(a, c.ret);
    }
    m.add_top(c.ret, |_| {
        "E14 indirect eval: the completion of interpreted code".into()
    });
    m.add_prim(c.ret, prim::ALL);
    true
}

/// Is `t` a constructor that makes a function of source text (ECMA-262
/// 20.2.1.1.1 CreateDynamicFunction): `%Function%` (20.2.1.1), or a realm
/// constructor declared with `%Function%` as its [[Prototype]]
/// (`%AsyncFunction%` 27.7.1.1, `%GeneratorFunction%` 27.3.1.1,
/// `%AsyncGeneratorFunction%` 27.4.1.1: each "is a subclass of Function"
/// and runs the same steps with another kind)?
pub(crate) fn dynamic_function_ctor(m: &Model, t: Tok) -> bool {
    use perry_hir::realm_manifest::RealmKind;
    match &m.toks[t as usize] {
        TokKind::Builtin(ns) => *ns == BuiltinNs::Function,
        TokKind::BuiltinFn(Native::Member { identity, .. }) => members::realm_entry(identity)
            .is_some_and(|e| e.kind == RealmKind::Constructor && e.proto == Some("Function")),
        _ => false,
    }
}

/// A call (`construct`: `new`) of a [`dynamic_function_ctor`]: the source
/// text runs (rule DYN-SRC), or without the interpreter nothing does.
pub(crate) fn function_ctor_call(m: &mut Model, call: CallId, construct: bool) {
    let why = match construct {
        true => "E14 new Function(...)",
        false => "E14 Function(...) call",
    };
    if !function_ctor_runs_code(m, call, 0, construct) {
        return;
    }
    if !dynamic_function(m, call, 0, why) {
        set_dyn_eval(m, why);
        unknown_method(m, call, "E14 dynamic code");
    }
}
