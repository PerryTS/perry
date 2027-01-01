//! `Stmt::Try` lowering — LLVM `invoke`/`landingpad` exception handling
//! (#7302), one shape on every target.
//!
//! The CFG pattern:
//!   1. Branch into the try body. No handler is registered anywhere on
//!      entry or exit (ehfree slice 1). While the body lowers, its
//!      landing-pad label is the active EH scope: every potentially-throwing
//!      call the body emits becomes an `invoke` unwinding there
//!      (`LlBlock::eh_invoke_suffix`).
//!   2. Entering a handler scope reads the runtime-handle stack's height
//!      (`js_eh_handle_height`, one call). The landing pad's first call is
//!      `js_eh_pad_enter(llvm.stacksave(), handle height)`: the runtime pops
//!      the managed-stack entries of every frame the throw abandoned (frame
//!      marks below this frame's stack pointer; see perry-runtime
//!      `exception/marks.rs`) and truncates the runtime-handle stack to the
//!      height the scope read (handles are pushed far more often than a
//!      `try` is entered, so they carry no mark). Brackets this frame opened
//!      inside the region are closed by action pads (`stmt::eh_actions`). On
//!      shadow-stack targets the function's own shadow frame is made the top
//!      frame again (`LlFunction` rewrites the pad, as it rewrites `ret`).
//!   3. The landing pad funnels into the catch entry, which runs
//!      `js_catch_enter` (`js_get_exception` + `js_clear_exception`) and
//!      binds the catch parameter.
//!   4. Catch/finally bodies lower under the *enclosing* scope, so a throw
//!      escaping them wires to the outer handler — or leaves the function
//!      when there is none. Re-raise sites (`js_throw` after a finally copy)
//!      go through the same call chokepoint and pick up the correct edge
//!      automatically.
//!
//! WASI uses scoped wasm exception pads and a frame-owned depth checkpoint.
//! Its handlers restore the checkpoint before catchret enters ordinary JS CFG;
//! native action pads and stack-mark restoration remain unchanged.
//!
//! History: until #7302 this was setjmp/longjmp-based, which required
//! `returns_twice` + `noinline` on every try-containing function plus a
//! volatile-promotion pass over try-mutated allocas (#6385), and made
//! precise moving-GC roots unsound in try functions (a longjmp could skip a
//! statepoint relocation write-back — the motivating defect, #7174).

use super::*;
use crate::block::EhScope;
use crate::types::{I64, PTR};

/// Lexical wasm handlers have no registration to pop; native pads likewise.
pub(crate) fn emit_try_end(_ctx: &mut FnCtx<'_>) {}

/// The first instructions of every Perry landing pad after its
/// `landingpad`: `js_eh_pad_enter(llvm.stacksave(), handle_height)` restores
/// the runtime's managed stacks to this frame. The unwinder installed this
/// frame's stack pointer, so `stacksave` names exactly the catching frame;
/// `handle_height` is the scope's [`EhScope::handle_height`].
pub(crate) fn emit_pad_enter(blk: &mut crate::block::LlBlock, handle_height: &str) {
    let sp = blk.call(PTR, "llvm.stacksave.p0", &[]);
    blk.call_void("js_eh_pad_enter", &[(PTR, &sp), (I64, handle_height)]);
}

/// Raise `val` at the current block and terminate it.
///
/// When the innermost EH scope is one of this function's own (a `try`, the
/// async rejection boundary, or an action scope inside one), the handler is
/// known where the throw is written, and no frame lies between them: the
/// throw makes the value pending (`js_throw_local`), restores the managed
/// stacks exactly as the scope's landing pad does, and branches to the block
/// that pad continues at. Nothing is searched and nothing is unwound.
///
/// Otherwise the handler, if any, belongs to a caller: `js_throw` transports
/// the value there.
pub(crate) fn emit_throw(ctx: &mut FnCtx<'_>, val: &str) {
    let own = ctx
        .func
        .innermost_eh_scope()
        .and_then(|scope| Some((scope.after_pad?, scope.handle_height?)));
    let blk = ctx.block();
    match own {
        Some((after_pad, handle_height)) => {
            blk.call_void("js_throw_local", &[(DOUBLE, val)]);
            emit_pad_enter(blk, &handle_height);
            blk.br(&after_pad);
        }
        None => {
            blk.call_void("js_throw", &[(DOUBLE, val)]);
            blk.unreachable();
        }
    }
}

/// The runtime-handle stack's height for a handler scope about to be
/// entered at the current block: one `js_eh_handle_height` call.
///
/// Everything above it when a pad of the scope runs was pushed after the
/// scope was entered: by frames the throw abandoned, or by this frame's own
/// `new.target` bracket around a call or an inlined constructor body inside
/// the scope, which the throw left as well. Every pad is reached only
/// through a call inside its scope, which the read dominates. Generator and
/// async resumes are separate activations, and a `try` never spans a resume
/// point (the generator linearizer turns a `try` that contains a `yield`
/// into a dispatch-loop `try` that every resume enters). An enclosing
/// scope's value is not reused: an inlined constructor body can open a
/// bracket between the two entries.
fn scope_handle_height(ctx: &mut FnCtx<'_>) -> String {
    // A private resume reads it once at entry (expr/resume_locals.rs).
    if let Some(height) = crate::expr::resume_locals::cached_eh_height(ctx) {
        return height;
    }
    ctx.block().call(I64, "js_eh_handle_height", &[])
}

/// Materialize the unwind-target block that funnels the exception into
/// `exc_label`. Returns the handler's EH scope (its pad, and `exc_label` as the
/// block an inner action scope continues at); the caller pushes it around the
/// protected body.
///
/// One shape on every native target: a single landing-pad block —
/// `landingpad {ptr,i32} catch ptr null` → `js_eh_pad_enter(sp)` →
/// `br %exc_label`. The pair is ignored; the thrown value is read back from
/// the runtime's rooted TLS slot via `js_get_exception`.
///
/// windows-msvc uses this shape too, not a SEH one (`catchswitch` / `catchpad`): LLVM's
/// `rewrite-statepoints-for-gc` does not support funclet EH and crashes outright on
/// `catchswitch`/`catchpad` (#7354), so SEH is incompatible with precise moving-GC
/// roots. The Itanium shape gives Windows the same precise roots every other target gets.
///
/// This is sound on COFF because the personality is Perry's own, not a
/// recognized MSVC one: LLVM therefore classifies the function as non-funclet
/// EH and emits `.seh_handler perry_eh_personality, @unwind, @except` plus an
/// Itanium-format `GCC_except_table` in `.xdata` — the same LSDA the
/// ELF/Mach-O path already parses. The x64 unwinder calls whatever handler
/// `.xdata` names, so a custom personality is a first-class citizen there.
///
/// The restore of the runtime's managed state runs at the pad
/// (`js_eh_pad_enter`), which is sound because no code runs between the
/// raise and the first pad: the unwinder skips Rust cleanups (the runtime is
/// built panic=abort with forced unwind tables; see `perry-runtime/src/eh.rs`).
///
/// Also used by the async rejection boundary in `stmt/mod.rs`
/// (`lower_async_rejecting_stmts_inner`) — same dispatch, different
/// exception continuation.
pub(super) fn emit_eh_dispatch(
    ctx: &mut FnCtx<'_>,
    exc_label: &str,
    normal_label: &str,
) -> EhScope {
    if ctx.target_triple.starts_with("wasm32") {
        return super::wasm_eh::emit_dispatch(ctx, exc_label, normal_label);
    }
    // One personality for every pad; runtime traps are landing pads too
    // (perry-runtime `exception::trap`), so the unwinder stops at whichever
    // handler is innermost.
    ctx.func.personality = Some("perry_eh_personality");

    let lpad_idx = ctx.new_block("eh.lpad");
    let lpad_label = ctx.block_label(lpad_idx);

    let handle_height = scope_handle_height(ctx);
    ctx.block().br(normal_label);

    let saved = ctx.current_block;
    ctx.current_block = lpad_idx;
    let lp = ctx.block().next_reg();
    ctx.block()
        .emit_raw(format!("{} = landingpad {{ ptr, i32 }} catch ptr null", lp));
    emit_pad_enter(ctx.block(), &handle_height);
    ctx.block().br(exc_label);
    ctx.current_block = saved;
    EhScope {
        handle_height: Some(handle_height),
        ..EhScope::handler(lpad_label, Some(exc_label.to_string()))
    }
}

/// Hold a pending throw in a root slot of the frame while the finally body
/// runs. The body is user code: it can collect, which moves the thrown object,
/// and its own handlers reuse the runtime's exception slot. The register that
/// carried the value into the body is therefore dead; [`reload_pending`] reads
/// the value back.
///
/// Each `try` reserves its own slot, so a `try` nested in the finally body
/// leaves this one alone. The slot is part of the frame, not a stack push: a
/// finally body that completes abruptly just never reads it, on any edge.
fn root_pending(ctx: &mut FnCtx<'_>, value: &str) -> String {
    let index = ctx
        .func
        .reserve_shadow_slot()
        .expect("a function that lowers statements requests its root frame first");
    let slot = ctx.func.alloca_entry(DOUBLE);
    ctx.block().store(DOUBLE, value, &slot);
    crate::expr::shadow_slot::emit_shadow_slot_bind_ptr(ctx, index, &slot);
    slot
}

/// The pending throw after the finally body, read from its slot; the slot is
/// cleared so that it keeps nothing alive for the rest of the frame.
fn reload_pending(ctx: &mut FnCtx<'_>, slot: &str) -> String {
    let value = ctx.block().load(DOUBLE, slot);
    ctx.block().store(DOUBLE, "0.0", slot);
    value
}

fn iterator_cleanup_expr(expr: &perry_hir::Expr) -> bool {
    use perry_hir::Expr;
    match expr {
        Expr::Call { callee, .. } | Expr::RegionCall { callee, .. } => {
            matches!(&**callee, Expr::ExternFuncRef { name, .. } if name == "js_iterator_close_on_throw")
        }
        Expr::NativeMethodCall {
            module,
            class_name: None,
            object: None,
            method,
            args,
            ..
        } => {
            module == "__perry_runtime"
                && (method == "iteratorCloseOnThrow"
                    || (method == "arrayRecordClose"
                        && matches!(args.last(), Some(Expr::Bool(true)))))
        }
        Expr::Conditional {
            then_expr,
            else_expr,
            ..
        } => iterator_cleanup_expr(then_expr) && iterator_cleanup_expr(else_expr),
        _ => false,
    }
}

fn iterator_cleanup_body(body: &[perry_hir::Stmt]) -> bool {
    body.iter().any(|s| match s {
        perry_hir::Stmt::Throw(expr) | perry_hir::Stmt::Expr(expr) => iterator_cleanup_expr(expr),
        perry_hir::Stmt::If {
            then_branch,
            else_branch,
            ..
        } => {
            iterator_cleanup_body(then_branch)
                || else_branch
                    .as_ref()
                    .is_some_and(|s| iterator_cleanup_body(s))
        }
        _ => false,
    })
}

fn unregistered_iterator_cleanup(target: &str, catch: Option<&perry_hir::CatchClause>) -> bool {
    target.starts_with("x86_64")
        && target.ends_with("-linux-gnu")
        && catch
            .and_then(|c| c.param.as_ref())
            .is_some_and(|(_, name)| name.starts_with("__forof_err_"))
        && catch.is_some_and(|c| iterator_cleanup_body(&c.body))
}

/// Keeps every local the `try` writes out of SSA form on wasm32. Promotion puts
/// its phi in the `catchswitch` block, where LLVM's InstCombine crashes when it
/// inverts one. A single volatile load blocks promotion of the whole alloca.
fn pin_locals_in_memory(
    ctx: &mut FnCtx<'_>,
    body: &[perry_hir::Stmt],
    catch: Option<&perry_hir::CatchClause>,
    finally: Option<&[perry_hir::Stmt]>,
) {
    let mut written = std::collections::HashSet::new();
    crate::collectors::collect_written_locals(body, &mut written);
    if let Some(clause) = catch {
        crate::collectors::collect_written_locals(&clause.body, &mut written);
    }
    crate::collectors::collect_written_locals(finally.unwrap_or_default(), &mut written);
    let mut written: Vec<u32> = written.into_iter().collect();
    written.sort_unstable();
    for id in written {
        if let Some(slot) = ctx.locals.get(&id).cloned() {
            ctx.block().load_volatile(DOUBLE, &slot);
        }
    }
}

pub(crate) fn lower_try(
    ctx: &mut FnCtx<'_>,
    body: &[perry_hir::Stmt],
    catch: Option<&perry_hir::CatchClause>,
    finally: Option<&[perry_hir::Stmt]>,
    byte_offset: u32,
) -> Result<()> {
    // An iterator-cleanup `try` (linux x86_64) catches only to close the
    // iterator and rethrow: its catch reads no frame state, so it does not
    // count as a handler of this function for the fast-tier gates
    // (`ctx.try_depth`), and its catch+finally pair may be outlined
    // (`arrayRecordAbrupt`).
    let registered = !unregistered_iterator_cleanup(ctx.target_triple, catch);
    let try_body_idx = ctx.new_block("try.body");
    let catch_idx = ctx.new_block("try.catch");
    let finally_idx = ctx.new_block("try.finally");

    let try_body_label = ctx.block_label(try_body_idx);
    let catch_label = ctx.block_label(catch_idx);
    let finally_label = ctx.block_label(finally_idx);

    // LIFE I1: the activation depth the handler restores (measure knob only).
    let life_depth = crate::verify_facts::life_measure::try_depth(ctx);
    // --- current block: enter body; landing pad → catch ---
    let scope = emit_eh_dispatch(ctx, &catch_label, &try_body_label);

    // --- try body (scope active) ---
    ctx.current_block = try_body_idx;
    // Count scopes whose normal exits run the existing completion cleanup.
    // Lexical wasm handlers require no dynamic registration or pop.
    let counted = registered;
    ctx.try_depth += usize::from(counted);
    ctx.func.push_eh_scope_entry(scope);
    let homes_before = ctx.func.record_payload_homes.len();
    let walks_before = ctx.func.walks.begun();
    lower_stmts(ctx, body)?;
    ctx.func.pop_eh_scope();
    ctx.try_depth -= usize::from(counted);
    if !ctx.block().is_terminated() {
        emit_try_end(ctx);
        ctx.block().br(&finally_label);
    }

    // --- catch (reached only through the landing pad) ---
    ctx.current_block = catch_idx;
    if ctx.target_triple.starts_with("wasm32") {
        pin_locals_in_memory(ctx, body, catch, finally);
    }
    // A throw left the record loops of this body without their release. The
    // cleanup handler of a loop is not such an exit: its record was entered
    // before its `try`, and it still reads the payload to close it.
    let mut left = ctx.func.record_payload_homes[homes_before..].to_vec();
    left.sort_unstable();
    left.dedup();
    for home in &left {
        crate::array_record_stack::clear_home(ctx, home);
    }
    super::walk_end::caught(ctx, walks_before);
    let outlined = catch
        .zip(finally)
        .filter(|_| !registered)
        .and_then(|(c, f)| crate::lower_conditional::array_record::abrupt_args(c, f));
    if let Some(args) = outlined {
        lower_expr(
            ctx,
            &perry_hir::Expr::NativeMethodCall {
                byte_offset,
                module: "__perry_runtime".into(),
                class_name: None,
                object: None,
                method: "arrayRecordAbrupt".into(),
                args,
            },
        )?;
    } else if let Some(clause) = catch {
        // Before the exception is taken: the runtime's slot roots it.
        crate::verify_facts::life_measure::caught(ctx, &life_depth);
        let exc = ctx.block().call(DOUBLE, "js_catch_enter", &[]);
        // Bind the catch param (if any) to the exception value.
        if let Some((id, _name)) = &clause.param {
            // Slot lives in the entry block — a closure inside the catch
            // body may capture the exception binding and get called from a
            // sibling branch that the catch block doesn't dominate.
            //
            // #7209: the shadow-slot BIND must follow the store — after
            // js_clear_exception this alloca is the only root keeping the
            // exception alive, and an entry-hoisted bind would hand the
            // root-word decoder uninitialized stack bytes on the
            // non-throwing path.
            let slot = ctx.func.alloca_entry(DOUBLE);
            ctx.locals.insert(*id, slot.clone());
            ctx.block().store(DOUBLE, &exc, &slot);
            crate::expr::emit_shadow_slot_bind_for_local(ctx, *id);
            // A captured-and-mutated catch parameter lives in its own box
            // (it never joins a scope group): every read, write and capture
            // of it goes through the cell in this root. Box the exception
            // here, once per entry into the catch, as a boxed parameter is
            // boxed at function entry. The value stays rooted in the slot
            // and js_box_alloc_bits roots its seed across the allocation.
            if ctx.boxed_vars.contains(id) && !ctx.module_globals.contains_key(id) {
                let bits = ctx.block().bitcast_double_to_i64(&exc);
                let cell = super::boxed_frame_release::mint_frame_cell(
                    ctx,
                    &slot,
                    "js_box_alloc_bits",
                    &[(I64, &bits)],
                );
                super::record_boxed_slot_js_value_bits(ctx, *id, &cell, "catch_param.box_ptr_slot");
            }
        }
        if let Some(f) = finally {
            // Per spec TryStatement : try Block Catch Finally — a throw
            // escaping the CATCH body must still run the finally, whose own
            // abrupt completion (throw) replaces the pending one. Protect
            // the catch body with its own handler; its landing pad runs a
            // dedicated copy of the finally body, then re-raises the
            // catch's exception (unless the finally itself terminated
            // abruptly — its terminator stands).
            // Refs test262 S12.14_A7_T2/T3, S12.14_A13_T3.
            let cbody_idx = ctx.new_block("try.catch.body");
            let cfail_idx = ctx.new_block("try.catch.fail");
            let cbody_label = ctx.block_label(cbody_idx);
            let cfail_label = ctx.block_label(cfail_idx);
            let cfail_scope = emit_eh_dispatch(ctx, &cfail_label, &cbody_label);

            ctx.current_block = cbody_idx;
            ctx.try_depth += 1;
            ctx.func.push_eh_scope_entry(cfail_scope);
            lower_stmts(ctx, &clause.body)?;
            ctx.func.pop_eh_scope();
            ctx.try_depth -= 1;
            if !ctx.block().is_terminated() {
                emit_try_end(ctx);
                ctx.block().br(&finally_label);
            }

            ctx.current_block = cfail_idx;
            emit_try_end(ctx);
            let exc2 = ctx.block().call(DOUBLE, "js_get_exception", &[]);
            let pending = root_pending(ctx, &exc2);
            lower_stmts(ctx, f)?;
            if !ctx.block().is_terminated() {
                let exc2 = reload_pending(ctx, &pending);
                emit_throw(ctx, &exc2);
            }
        } else {
            lower_stmts(ctx, &clause.body)?;
            if !ctx.block().is_terminated() {
                ctx.block().br(&finally_label);
            }
        }
    } else {
        // No catch clause: `try { ... } finally { ... }`. ECMAScript
        // requires the finally to run and then the ORIGINAL exception to
        // RE-PROPAGATE — it must NOT be swallowed (issue #37: effect's
        // `internalCall` "forced" path). Capture the pending exception
        // BEFORE running finally (the finally body may touch exception
        // state), run a dedicated copy of the finally body on this
        // exception path, then re-raise via js_throw — unless the finally
        // itself completed abruptly (a `return`/`throw` inside finally
        // overrides the pending exception, per spec).
        emit_try_end(ctx);
        // Before the pending exception is read: it is still the runtime's.
        crate::verify_facts::life_measure::caught(ctx, &life_depth);
        let exc = ctx.block().call(DOUBLE, "js_get_exception", &[]);
        let pending = root_pending(ctx, &exc);
        if let Some(f) = finally {
            lower_stmts(ctx, f)?;
        }
        if !ctx.block().is_terminated() {
            let exc = reload_pending(ctx, &pending);
            emit_throw(ctx, &exc);
        }
    }

    // --- finally / merge (normal-completion path) ---
    ctx.current_block = finally_idx;
    if let Some(f) = finally {
        lower_stmts(ctx, f)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn array_record_cleanup_has_no_normal_path_savepoint() {
        use perry_hir::{Expr, Stmt};
        let close = |method: &str, args| Expr::NativeMethodCall {
            byte_offset: 0,
            module: "__perry_runtime".into(),
            class_name: None,
            object: None,
            method: method.into(),
            args,
        };
        let expr = Expr::Conditional {
            byte_offset: 0,
            condition: Box::new(Expr::Bool(false)),
            then_expr: Box::new(close("iteratorCloseOnThrow", vec![])),
            else_expr: Box::new(close(
                "arrayRecordClose",
                vec![
                    Expr::Undefined,
                    Expr::Integer(0),
                    Expr::Bool(false),
                    Expr::Undefined,
                    Expr::Bool(true),
                ],
            )),
        };
        let catch = perry_hir::CatchClause {
            param: Some((1, "__forof_err_1".into())),
            body: vec![Stmt::Throw(expr)],
        };
        assert!(unregistered_iterator_cleanup(
            "x86_64-unknown-linux-gnu",
            Some(&catch)
        ));
        assert!(
            !iterator_cleanup_expr(&close("arrayRecordClose", vec![Expr::Bool(false)])),
            "normal close must not be mistaken for exception cleanup"
        );
    }

    #[test]
    fn iterator_cleanup_has_no_normal_path_savepoint() {
        let mut catch = perry_hir::CatchClause {
            param: Some((1, "__forof_err_1".into())),
            body: vec![perry_hir::Stmt::Throw(perry_hir::Expr::Call {
                byte_end: 0,
                callee: Box::new(perry_hir::Expr::ExternFuncRef {
                    name: "js_iterator_close_on_throw".into(),
                    param_types: vec![perry_hir::types::Type::Any; 3],
                    return_type: perry_hir::types::Type::Any,
                }),
                args: vec![],
                type_args: vec![],
                byte_offset: 0,
                callee_text: None,
            })],
        };
        assert!(unregistered_iterator_cleanup(
            "x86_64-unknown-linux-gnu",
            Some(&catch)
        ));
        assert!(!unregistered_iterator_cleanup(
            "aarch64-apple-darwin",
            Some(&catch)
        ));
        catch.param.as_mut().unwrap().1 = "user_catch".into();
        assert!(!unregistered_iterator_cleanup(
            "x86_64-unknown-linux-gnu",
            Some(&catch)
        ));
        catch.param.as_mut().unwrap().1 = "__forof_err_1".into();
        catch.body.clear();
        assert!(!unregistered_iterator_cleanup(
            "x86_64-unknown-linux-gnu",
            Some(&catch)
        ));
    }
    #[test]
    fn iterator_cleanup_ir_keeps_unwind_edge_without_hot_push_or_pop() {
        let _pin = crate::codegen::helpers::NativeRootsPin::scan();
        let mut module = perry_hir::Module::new("iterret_cleanup");
        module.init.push(perry_hir::Stmt::Try {
            byte_offset: 0,
            body: vec![perry_hir::Stmt::Throw(perry_hir::Expr::Number(42.0))],
            catch: Some(perry_hir::CatchClause {
                param: Some((1, "__forof_err_1".into())),
                body: vec![perry_hir::Stmt::Throw(perry_hir::Expr::NativeMethodCall {
                    byte_offset: 0,
                    module: "__perry_runtime".into(),
                    class_name: None,
                    object: None,
                    method: "iteratorCloseOnThrow".into(),
                    args: vec![
                        perry_hir::Expr::Undefined,
                        perry_hir::Expr::Bool(false),
                        perry_hir::Expr::LocalGet(1),
                    ],
                })],
            }),
            finally: None,
            forof_completion: None,
        });
        let opts = crate::CompileOptions {
            emit_ir_only: true,
            is_entry_module: true,
            program_is_synchronous: true,
            target: Some("x86_64-unknown-linux-gnu".into()),
            ..Default::default()
        };
        let ir = String::from_utf8(crate::compile_module(&module, opts).unwrap()).unwrap();
        let main = ir
            .split("define i32 @main(")
            .nth(1)
            .unwrap()
            .split(
                "
}
",
            )
            .next()
            .unwrap();
        assert!(main.contains("landingpad"));
        // The body throw is this frame own: it branches into the cleanup.
        assert!(main.contains("@js_throw_local(double"));
        assert!(main.contains("@js_iterator_close_on_throw"));
        assert!(!main.contains("@js_eh_try_push"));
        assert!(!main.contains("@js_try_end"));
    }

    /// A `throw` under a handler of its own function is a branch to that
    /// handler: the value is made pending, the managed stacks are restored as
    /// the handler's pad restores them, and control continues where the pad
    /// continues. A `throw` with no handler in its function is transported.
    #[test]
    fn a_throw_under_its_own_handler_branches_to_it() {
        let _pin = crate::codegen::helpers::NativeRootsPin::scan();
        let mut module = perry_hir::Module::new("local_throw");
        module.init.push(perry_hir::Stmt::Try {
            byte_offset: 0,
            body: vec![perry_hir::Stmt::Throw(perry_hir::Expr::Number(42.0))],
            catch: Some(perry_hir::CatchClause {
                param: Some((1, "e".into())),
                body: vec![],
            }),
            finally: None,
            forof_completion: None,
        });
        module
            .init
            .push(perry_hir::Stmt::Throw(perry_hir::Expr::Number(7.0)));
        for target in ["x86_64-unknown-linux-gnu", "aarch64-apple-darwin"] {
            let opts = crate::CompileOptions {
                emit_ir_only: true,
                is_entry_module: true,
                program_is_synchronous: true,
                target: Some(target.into()),
                ..Default::default()
            };
            let ir = String::from_utf8(crate::compile_module(&module, opts).unwrap()).unwrap();
            let main = ir
                .split("define i32 @main(")
                .nth(1)
                .unwrap()
                .split("\n}\n")
                .next()
                .unwrap();
            // The throw inside the `try`: pending, restore, branch.
            assert_eq!(
                main.matches("@js_throw_local(double").count(),
                1,
                "{target}: {main}"
            );
            let local = main.split("@js_throw_local(double").nth(1).unwrap();
            let enter = local
                .find("call void @js_eh_pad_enter(ptr")
                .unwrap_or_else(|| panic!("{target}: the local throw restores the stacks: {main}"));
            let branch = local
                .find("br label %")
                .unwrap_or_else(|| panic!("{target}: the local throw branches: {main}"));
            assert!(enter < branch, "{target}: {main}");
            let dest = local[branch + "br label %".len()..]
                .lines()
                .next()
                .unwrap()
                .trim();
            let catch_entry = main
                .split(&format!("\n{dest}:"))
                .nth(1)
                .unwrap_or_else(|| panic!("{target}: no block {dest}: {main}"));
            let catch_entry = catch_entry.split("\n\n").next().unwrap();
            assert!(
                catch_entry.contains("@js_catch_enter"),
                "{target}: the local throw lands in the catch entry: {main}"
            );
            // The throw after the `try` has no handler here: transported.
            assert_eq!(
                main.matches("@js_throw(double").count(),
                1,
                "{target}: {main}"
            );
            assert!(!main.contains("invoke void @js_throw"), "{target}: {main}");
        }
    }

    /// ehfree slice 1: an ordinary `try`/`catch` records nothing on entry or
    /// exit; its landing pad's first call restores the managed stacks to the
    /// catching frame (`js_eh_pad_enter(llvm.stacksave())`), and the catch
    /// entry only takes the exception.
    #[test]
    fn try_entry_is_free_and_the_pad_restores_by_stack_pointer() {
        let _pin = crate::codegen::helpers::NativeRootsPin::scan();
        let mut module = perry_hir::Module::new("free_try");
        module.init.push(perry_hir::Stmt::Try {
            byte_offset: 0,
            body: vec![perry_hir::Stmt::Throw(perry_hir::Expr::Number(42.0))],
            catch: Some(perry_hir::CatchClause {
                param: Some((1, "e".into())),
                body: vec![],
            }),
            finally: None,
            forof_completion: None,
        });
        for target in ["x86_64-unknown-linux-gnu", "aarch64-apple-darwin"] {
            let opts = crate::CompileOptions {
                emit_ir_only: true,
                is_entry_module: true,
                program_is_synchronous: true,
                target: Some(target.into()),
                ..Default::default()
            };
            let ir = String::from_utf8(crate::compile_module(&module, opts).unwrap()).unwrap();
            let main = ir
                .split("define i32 @main(")
                .nth(1)
                .unwrap()
                .split("\n}\n")
                .next()
                .unwrap();
            assert!(!main.contains("@js_eh_try_push"), "{target}: {main}");
            assert!(!main.contains("@js_try_end"), "{target}: {main}");
            let pad = main
                .split("landingpad")
                .nth(1)
                .unwrap_or_else(|| panic!("{target}: no landing pad: {main}"));
            let save = pad.find("@llvm.stacksave.p0()").expect("pad reads its sp");
            let enter = pad
                .find("call void @js_eh_pad_enter(ptr")
                .expect("pad restores the managed stacks");
            assert!(save < enter, "{target}: {pad}");
            assert!(main.contains("@js_catch_enter"), "{target}");
        }
    }

    /// A throw held across a `finally` body is rethrown from its root slot,
    /// read after the body: the body can collect and move the thrown object.
    /// Each `try` has a slot of its own.
    #[test]
    fn a_pending_throw_is_reloaded_from_its_root_after_the_finally() {
        use perry_hir::{Expr, Stmt};
        let _pin = crate::codegen::helpers::NativeRootsPin::scan();
        let user_code = || {
            Stmt::Expr(Expr::NativeMethodCall {
                byte_offset: 0,
                module: "__perry_runtime".into(),
                class_name: None,
                object: None,
                method: "iteratorCloseIfNotDone".into(),
                args: vec![Expr::Undefined, Expr::Bool(false)],
            })
        };
        let try_finally = |body: Vec<Stmt>, catch: bool| Stmt::Try {
            byte_offset: 0,
            body,
            catch: catch.then(|| perry_hir::CatchClause {
                param: None,
                body: vec![user_code()],
            }),
            finally: Some(vec![user_code()]),
            forof_completion: None,
        };
        for (stmt, rethrows) in [
            (try_finally(vec![user_code()], false), 1),
            (try_finally(vec![user_code()], true), 1),
            (
                try_finally(vec![try_finally(vec![user_code()], false)], false),
                2,
            ),
        ] {
            let mut module = perry_hir::Module::new("finally_root");
            module.init.push(stmt);
            let opts = crate::CompileOptions {
                emit_ir_only: true,
                is_entry_module: true,
                program_is_synchronous: true,
                target: Some("x86_64-unknown-linux-gnu".into()),
                ..Default::default()
            };
            let ir = String::from_utf8(crate::compile_module(&module, opts).unwrap()).unwrap();
            let main = ir
                .split("define i32 @main(")
                .nth(1)
                .unwrap()
                .split("\n}\n")
                .next()
                .unwrap();
            let lines: Vec<&str> = main.lines().map(str::trim).collect();
            let mut slots = std::collections::HashSet::new();
            for (at, line) in lines.iter().enumerate() {
                let Some(rest) = line
                    .split_once("@js_throw(double ")
                    .or_else(|| line.split_once("@js_throw_local(double "))
                else {
                    continue;
                };
                // Follow the operand back to where it is read from memory.
                let mut value = rest.1.split([')', ',']).next().unwrap().to_string();
                let (loaded_at, slot) = loop {
                    let def = format!("{value} = ");
                    let i = lines
                        .iter()
                        .position(|l| l.starts_with(&def))
                        .unwrap_or_else(|| panic!("no definition of {value}: {main}"));
                    let rhs = &lines[i][def.len()..];
                    if let Some((_, slot)) =
                        rhs.split_once(", ptr ").filter(|_| rhs.starts_with("load"))
                    {
                        break (i, slot.split(',').next().unwrap().to_string());
                    }
                    let operand = rhs
                        .split([' ', '(', ')', ','])
                        .find(|word| word.starts_with('%'))
                        .unwrap_or_else(|| panic!("the throw's operand is no reload: {rhs}"));
                    value = operand.to_string();
                };
                let body_call = lines[..at]
                    .iter()
                    .rposition(|l| l.contains("@js_iterator_close_if_not_done("))
                    .expect("the finally body runs before the rethrow");
                assert!(loaded_at > body_call, "reload after the body: {main}");
                assert!(
                    lines
                        .iter()
                        .any(|l| l.starts_with(&format!("{slot} = alloca i64"))),
                    "{slot} is a root slot: {main}"
                );
                slots.insert(slot);
            }
            assert_eq!(slots.len(), rethrows, "one slot per try: {main}");
        }
    }
}
