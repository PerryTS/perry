//! The scope of a class member body whose class has several evaluations.
//!
//! A call through a function object names the evaluation the body runs in
//! (`<method>__eclo`, `call_at_home`); a direct call of the compiled body names
//! none, and its receiver answers. The two differ only while a member of one
//! evaluation runs on that same instance of another: `b.m()` called inside
//! `A.prototype.run.call(b)`. The body then runs in a second activation that
//! hides the entry of its caller. `PERRY_BORROWED_RECEIVER` stays 0 in a
//! program that never borrows a member, and its test is the whole cost there.

use perry_hir::{Class, Function};

use crate::expr::FnCtx;
use crate::function::LlFunction;
use crate::types::{DOUBLE, I32};

pub(crate) const BORROWED_RECEIVER: &str = "PERRY_BORROWED_RECEIVER";

/// Emit the entry of `method`.
pub(super) fn enter(ctx: &mut FnCtx<'_>, class: &Class, method: &Function) {
    let fresh = |cid: &u32| ctx.program_layouts.fresh_templates.contains(cid);
    if !ctx.class_ids.get(&class.name).is_some_and(fresh)
        || !super::string_pool::method_entries::reads_home(method)
    {
        return;
    }
    // A private name is resolved in its caller's evaluation, whatever `this` is.
    let lexical = u32::from(method.name.contains('#')).to_string();
    let borrowed = ctx.block().load(I32, &format!("@{BORROWED_RECEIVER}"));
    let none = ctx.block().icmp_eq(I32, &borrowed, "0");
    let ask = ctx.new_cold_block("direct_body.ask");
    let again = ctx.new_cold_block("direct_body.again");
    let run = ctx.new_block("direct_body.run");
    let run_label = ctx.block_label(run);
    let (ask_label, again_label) = (ctx.block_label(ask), ctx.block_label(again));
    ctx.block().cond_br(&none, &run_label, &ask_label);

    ctx.current_block = ask;
    let args = [(DOUBLE, "%this_arg"), (I32, lexical.as_str())];
    let entered = ctx.block().call(I32, "js_direct_body_enter", &args);
    let own = ctx.block().icmp_eq(I32, &entered, "0");
    ctx.block().cond_br(&own, &run_label, &again_label);

    // The second activation finds the entry pushed here, which names nothing,
    // and takes the first branch above.
    ctx.current_block = again;
    let name = format!("{}$again", ctx.func.name);
    let (ty, params) = (ctx.func.return_type, ctx.func.params.clone());
    let mut args = vec![(I32, entered.as_str())];
    args.extend(params.iter().map(|(ty, reg)| (*ty, reg.as_str())));
    let result = ctx.block().call(ty, &name, &args);
    ctx.block().ret(ty, &result);
    ctx.current_block = run;
    publish_again(ctx, name);
}

/// `<body>$again(entered, params...)`: a function of its own, since LLVM never
/// inlines a body that calls itself.
fn publish_again(ctx: &mut FnCtx<'_>, name: String) {
    let (ty, params) = (ctx.func.return_type, &ctx.func.params);
    let mut own = vec![(I32, "%entered".to_string())];
    own.extend(params.iter().cloned());
    let mut f = LlFunction::new(name, ty, own);
    f.set_gc_effects(ctx.func.gc_effects());
    f.linkage = "internal".into();
    f.no_inline = true;
    let b = f.create_block("entry");
    let args: Vec<_> = params.iter().map(|(ty, reg)| (*ty, reg.as_str())).collect();
    let result = b.call(ty, &ctx.func.name, &args);
    b.call_void("js_direct_body_leave", &[(I32, "%entered")]);
    b.ret(ty, &result);
    ctx.pending_helpers.push(f);
}
