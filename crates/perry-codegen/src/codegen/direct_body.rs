//! The scope of a class member body whose class has several evaluations.
//!
//! A call through a function object names the evaluation the body runs in
//! (`<method>__eclo`, `call_at_home`); a direct call of the compiled body names
//! none, and its receiver answers. The two differ only while a member of one
//! evaluation runs on that same instance of another: `b.m()` called inside
//! `A.prototype.run.call(b)`. The body then hides the entry of its caller for
//! as long as it runs. `PERRY_BORROWED_RECEIVER` stays 0 in a program that
//! never borrows a member, and its test is the whole cost there.

use perry_hir::{Class, Function, Stmt};

use crate::expr::FnCtx;
use crate::types::{DOUBLE, I32, VOID};

pub(crate) const BORROWED_RECEIVER: &str = "PERRY_BORROWED_RECEIVER";
const LEAVE: &str = "perry_direct_body_leave";

/// A `try` in the body catches in the frame that owns the entry, so the body
/// must not share that frame with its caller.
fn has_try(body: &[Stmt]) -> bool {
    body.iter().any(|stmt| match stmt {
        Stmt::Try { .. } => true,
        Stmt::If {
            then_branch,
            else_branch,
            ..
        } => has_try(then_branch) || else_branch.as_deref().is_some_and(has_try),
        Stmt::While { body, .. } | Stmt::DoWhile { body, .. } | Stmt::For { body, .. } => {
            has_try(body)
        }
        Stmt::Labeled { body, .. } => has_try(std::slice::from_ref(body.as_ref())),
        Stmt::Switch { cases, .. } => cases.iter().any(|case| has_try(&case.body)),
        _ => false,
    })
}

/// Emit the entry of `method`; every `ret` leaves again. Returns whether the
/// body must keep its own frame.
pub(super) fn enter(ctx: &mut FnCtx<'_>, class: &Class, method: &Function) -> bool {
    let fresh = |cid: &u32| ctx.program_layouts.fresh_templates.contains(cid);
    if !ctx.class_ids.get(&class.name).is_some_and(fresh)
        || !super::string_pool::method_entries::reads_home(method)
    {
        return false;
    }
    let own_frame = has_try(&method.body);
    // A private name is resolved in its caller's evaluation, whatever `this` is.
    let lexical = method.name.contains('#');
    let flags = u32::from(lexical) | u32::from(own_frame) << 1;
    let slot = ctx.func.alloca_entry(I32);
    ctx.block().store(I32, "0", &slot);
    let this = ctx
        .this_stack
        .last()
        .cloned()
        .expect("a method has a receiver");
    let borrowed = ctx.block().load(I32, &format!("@{BORROWED_RECEIVER}"));
    let none = ctx.block().icmp_eq(I32, &borrowed, "0");
    let ask = ctx.new_cold_block("direct_body.ask");
    let run = ctx.new_block("direct_body.run");
    let (ask_label, run_label) = (ctx.block_label(ask), ctx.block_label(run));
    ctx.block().cond_br(&none, &run_label, &ask_label);
    ctx.current_block = ask;
    let this = ctx.block().load(DOUBLE, &this);
    let entered = ctx.block().call(
        I32,
        "js_direct_body_enter",
        &[(DOUBLE, &this), (I32, &flags.to_string())],
    );
    ctx.block().store(I32, &entered, &slot);
    ctx.block().br(&run_label);
    ctx.current_block = run;
    ctx.func.add_pre_return_call_with(LEAVE, slot);
    publish_leave(ctx);
    own_frame
}

fn publish_leave(ctx: &mut FnCtx<'_>) {
    if ctx.pending_helpers.iter().any(|f| f.name == LEAVE) {
        return;
    }
    let entered = vec![(I32, "%entered".to_string())];
    let mut f = crate::function::LlFunction::new(LEAVE, VOID, entered);
    f.set_gc_effects(ctx.func.gc_effects());
    f.linkage = "linkonce_odr".into();
    f.pre_statepoint_inline = true;
    let _ = f.create_block("entry");
    let leave = f.create_cold_block("leave").label.clone();
    let done = f.create_block("done").label.clone();
    let b = f.block_mut(0).expect("the entry block");
    let none = b.icmp_eq(I32, "%entered", "0");
    b.cond_br(&none, &done, &leave);
    let b = f.block_mut(1).expect("the leave block");
    b.call_void("js_direct_body_leave", &[(I32, "%entered")]);
    b.br(&done);
    f.block_mut(2).expect("the last block").ret_void();
    ctx.pending_helpers.push(f);
}
