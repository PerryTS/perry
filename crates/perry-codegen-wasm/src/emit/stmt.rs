//! Statement emission: `FuncEmitCtx::emit_stmt` and the free `has_return` helper.

use super::*;

impl<'a> FuncEmitCtx<'a> {
    fn emit_guarded_body(
        &mut self,
        func: &mut Function,
        body: &[Stmt],
        finally: Option<FinallyTarget>,
        returning: bool,
    ) {
        self.emit_frame_begin(func, 0);
        self.emit_memcall_void(func, "try_start", 0);
        func.instruction(&Instruction::Block(wasm_encoder::BlockType::Empty));
        self.block_depth += 1;
        self.exception_handlers
            .push((self.block_depth, self.frame_bytes(), finally));
        for stmt in body {
            self.emit_stmt(func, stmt, returning);
        }
        self.exception_handlers.pop();
        self.block_depth -= 1;
        func.instruction(&Instruction::End);
        self.emit_frame_begin(func, 0);
        self.emit_memcall_void(func, "try_end", 0);
    }

    fn emit_exit_scopes(&mut self, func: &mut Function, target: u32) -> bool {
        let handlers = self.exception_handlers.clone();
        let mut routed = false;
        while self
            .exception_handlers
            .last()
            .is_some_and(|(depth, _, _)| *depth > target)
        {
            let (_, _, finally) = self.exception_handlers.pop().unwrap();
            func.instruction(&Instruction::Call(self.rt().try_end));
            if let Some(finally) = finally {
                let kind = if target == 0 {
                    1
                } else {
                    let jumps = &mut self.finalizer_jumps[finally.id];
                    let index = jumps
                        .iter()
                        .position(|&depth| depth == target)
                        .unwrap_or_else(|| {
                            jumps.push(target);
                            jumps.len() - 1
                        });
                    index as i32 + 2
                };
                func.instruction(&Instruction::I32Const(kind));
                func.instruction(&Instruction::LocalSet(self.temp_local_i32));
                func.instruction(&Instruction::Br(self.block_depth - finally.depth));
                routed = true;
                break;
            }
        }
        self.exception_handlers = handlers;
        routed
    }

    fn emit_return_completion(&mut self, func: &mut Function) {
        if !self.emit_exit_scopes(func, 0) {
            if self.returns_value {
                func.instruction(&Instruction::LocalGet(self.temp_result_local));
            }
            func.instruction(&Instruction::Return);
        }
    }

    fn emit_jump_completion(&mut self, func: &mut Function, target: u32) {
        func.instruction(&Instruction::I64Const(TAG_UNDEFINED as i64));
        func.instruction(&Instruction::LocalSet(self.temp_result_local));
        if !self.emit_exit_scopes(func, target) {
            func.instruction(&Instruction::Br(self.block_depth - target));
        }
    }

    fn emit_finally_dispatch(&mut self, func: &mut Function, id: usize) {
        func.instruction(&Instruction::LocalGet(self.temp_local_i32));
        func.instruction(&Instruction::I32Const(1));
        func.instruction(&Instruction::I32Eq);
        func.instruction(&Instruction::If(wasm_encoder::BlockType::Empty));
        self.block_depth += 1;
        self.emit_return_completion(func);
        self.block_depth -= 1;
        func.instruction(&Instruction::End);
        for (index, target) in self.finalizer_jumps[id].clone().into_iter().enumerate() {
            func.instruction(&Instruction::LocalGet(self.temp_local_i32));
            func.instruction(&Instruction::I32Const(index as i32 + 2));
            func.instruction(&Instruction::I32Eq);
            func.instruction(&Instruction::If(wasm_encoder::BlockType::Empty));
            self.block_depth += 1;
            self.emit_jump_completion(func, target);
            self.block_depth -= 1;
            func.instruction(&Instruction::End);
        }
    }

    fn emit_finally(&mut self, func: &mut Function, body: &[Stmt], returning: bool) {
        // Keep both presence and payload on the operand stack: nullish throws are valid.
        func.instruction(&Instruction::Call(self.rt().has_exception));
        self.emit_frame_begin(func, 0);
        self.emit_memcall(func, "get_exception", 0);
        self.emit_guarded_body(func, body, None, returning);
        func.instruction(&Instruction::LocalSet(self.temp_store_local));
        func.instruction(&Instruction::Call(self.rt().has_exception));
        func.instruction(&Instruction::I32Eqz);
        func.instruction(&Instruction::I32And);
        func.instruction(&Instruction::If(wasm_encoder::BlockType::Empty));
        self.block_depth += 1;
        self.emit_frame_begin(func, 1);
        self.emit_slot_addr(func, 0);
        func.instruction(&Instruction::LocalGet(self.temp_store_local));
        func.instruction(&Instruction::I64Store(wasm_encoder::MemArg {
            offset: 0,
            align: 3,
            memory_index: 0,
        }));
        self.emit_memcall_void(func, "throw_value", 1);
        self.block_depth -= 1;
        func.instruction(&Instruction::End);
    }

    pub(super) fn emit_stmt(&mut self, func: &mut Function, stmt: &Stmt, in_returning_func: bool) {
        self.returns_value = in_returning_func;
        match stmt {
            Stmt::Let { id, name, init, .. } => {
                if let Some(init_expr) = init {
                    self.emit_expr(func, init_expr);
                } else if name == "__platform__" {
                    // `declare const __platform__` keeps an initializer-less `Let`
                    // (perry-hir `lower::ambient`); the target supplies its value.
                    func.instruction(&f64_const(WEB_PLATFORM_ID));
                    func.instruction(&Instruction::I64ReinterpretF64);
                } else {
                    // Default: undefined
                    func.instruction(&Instruction::I64Const(TAG_UNDEFINED as i64));
                }
                // Check module_let_globals FIRST (top-level Let → WASM global), then local_map
                if let Some(&gidx) = self
                    .emitter
                    .module_let_globals
                    .get(&(self.emitter.current_mod_idx, *id))
                {
                    func.instruction(&Instruction::GlobalSet(gidx));
                } else if let Some(&idx) = self.local_map.get(id) {
                    if !self.is_boxed(id) {
                        func.instruction(&Instruction::LocalSet(idx));
                    } else if self.preallocated.contains(id) {
                        // `box_init`, not `box_set`: the declaration ends a dead zone
                        // that an assignment would throw in.
                        self.emit_box_init(func, idx);
                        func.instruction(&Instruction::Drop);
                    } else {
                        self.emit_box_call(func, "box_new");
                        func.instruction(&Instruction::LocalSet(idx));
                    }
                } else {
                    func.instruction(&Instruction::Drop);
                }
            }
            Stmt::Expr(expr) => {
                self.emit_expr(func, expr);
                func.instruction(&Instruction::Drop);
            }
            Stmt::Return(expr, _) => {
                if let Some(expr) = expr {
                    self.emit_expr(func, expr);
                } else {
                    func.instruction(&Instruction::I64Const(TAG_UNDEFINED as i64));
                }
                func.instruction(&Instruction::LocalSet(self.temp_result_local));
                self.emit_return_completion(func);
            }
            Stmt::If {
                condition,
                then_branch,
                else_branch,
            } => {
                // Convert to i32 boolean via is_truthy
                self.emit_frame_begin(func, 1);
                self.emit_store_arg(func, 0, condition);
                self.emit_memcall_i32(func, "is_truthy", 1);
                func.instruction(&Instruction::If(wasm_encoder::BlockType::Empty));
                self.block_depth += 1;
                for s in then_branch {
                    self.emit_stmt(func, s, in_returning_func);
                }
                if let Some(else_stmts) = else_branch {
                    func.instruction(&Instruction::Else);
                    for s in else_stmts {
                        self.emit_stmt(func, s, in_returning_func);
                    }
                }
                self.block_depth -= 1;
                func.instruction(&Instruction::End);
            }
            Stmt::While { condition, body } => {
                // block $break
                //   loop $continue
                //     <condition>
                //     is_truthy
                //     i32.eqz
                //     br_if $break (1)
                //     <body>
                //     br $continue (0)
                //   end
                // end
                func.instruction(&Instruction::Block(wasm_encoder::BlockType::Empty));
                self.block_depth += 1;
                let break_depth = self.block_depth;
                self.break_depth.push(break_depth);

                func.instruction(&Instruction::Loop(wasm_encoder::BlockType::Empty));
                self.block_depth += 1;
                let continue_depth = self.block_depth;
                self.loop_depth.push(continue_depth);

                let label_pushed = if let Some(lbl) = self.pending_label.take() {
                    self.label_stack.push((lbl, break_depth, continue_depth));
                    true
                } else {
                    false
                };

                self.emit_frame_begin(func, 1);
                self.emit_store_arg(func, 0, condition);
                self.emit_memcall_i32(func, "is_truthy", 1);
                func.instruction(&Instruction::I32Eqz);
                func.instruction(&Instruction::BrIf(1)); // break to outer block

                for s in body {
                    self.emit_stmt(func, s, in_returning_func);
                }

                func.instruction(&Instruction::Br(0)); // continue (loop back)
                self.block_depth -= 1;
                func.instruction(&Instruction::End); // end loop

                if label_pushed {
                    self.label_stack.pop();
                }
                self.loop_depth.pop();
                self.break_depth.pop();
                self.block_depth -= 1;
                func.instruction(&Instruction::End); // end block
            }
            Stmt::DoWhile { body, condition } => {
                // block $break
                //   loop $continue
                //     <body>
                //     <condition>
                //     is_truthy
                //     br_if $continue (0) — loop back if truthy
                //   end
                // end
                func.instruction(&Instruction::Block(wasm_encoder::BlockType::Empty));
                self.block_depth += 1;
                let break_depth = self.block_depth;
                self.break_depth.push(break_depth);

                func.instruction(&Instruction::Loop(wasm_encoder::BlockType::Empty));
                self.block_depth += 1;
                let continue_depth = self.block_depth;
                self.loop_depth.push(continue_depth);

                let label_pushed = if let Some(lbl) = self.pending_label.take() {
                    self.label_stack.push((lbl, break_depth, continue_depth));
                    true
                } else {
                    false
                };

                for s in body {
                    self.emit_stmt(func, s, in_returning_func);
                }

                self.emit_frame_begin(func, 1);
                self.emit_store_arg(func, 0, condition);
                self.emit_memcall_i32(func, "is_truthy", 1);
                func.instruction(&Instruction::BrIf(0)); // loop back if truthy

                self.block_depth -= 1;
                func.instruction(&Instruction::End); // end loop

                if label_pushed {
                    self.label_stack.pop();
                }
                self.loop_depth.pop();
                self.break_depth.pop();
                self.block_depth -= 1;
                func.instruction(&Instruction::End); // end block
            }
            Stmt::Labeled { label, body } => {
                // Set the pending label and compile the body statement.
                // The inner loop will consume it and register in label_stack.
                self.pending_label = Some(label.clone());
                self.emit_stmt(func, body, in_returning_func);
                // If the body wasn't a loop, the pending label is stale; drop it.
                self.pending_label = None;
            }
            Stmt::For {
                init,
                condition,
                update,
                body,
            } => {
                // The cursor loop runs inside a `catch` and a `finally` that release its
                // cursor; the flag lets the wrapped copy of this loop through on the way back.
                if !std::mem::take(&mut self.cursor_loop_wrapped) {
                    let release = |threw| {
                        condition
                            .as_ref()
                            .and_then(|c| collection_cursor_release(c, threw))
                    };
                    if let (Some((step, on_throw)), Some((_, on_exit))) =
                        (release(true), release(false))
                    {
                        self.cursor_loop_wrapped = true;
                        // The step local is dead once the loop ends, so it holds the error.
                        let wrapped = Stmt::Try {
                            // Built by codegen after facts: no fact keys this wrapper.
                            byte_offset: 0,
                            body: vec![stmt.clone()],
                            catch: Some(perry_hir::CatchClause {
                                param: Some((step, String::new())),
                                body: vec![Stmt::Expr(on_throw), Stmt::Throw(Expr::LocalGet(step))],
                            }),
                            finally: Some(vec![Stmt::Expr(on_exit)]),
                            forof_completion: None,
                        };
                        self.emit_stmt(func, &wrapped, in_returning_func);
                        return;
                    }
                }
                // <init>
                // block $break
                //   loop $loop_top
                //     <condition>
                //     is_truthy ; i32.eqz ; br_if $break   (rel=1, loop is directly inside block)
                //     block $body_end                       ← continue targets this block's exit
                //       <body>                             ← continue: br(rel) exits $body_end
                //     end                                  ← fall through to update
                //     <update> ; drop
                //     br 0                                 ← restart $loop_top (rel=0)
                //   end
                // end
                //
                // Wrapping the body in $body_end ensures `continue` falls through to
                // the update expression before restarting, fixing the iterator-stuck
                // bug when `continue` fires inside an if/else chain (issue #137).
                if let Some(init_stmt) = init {
                    self.emit_stmt(func, init_stmt, in_returning_func);
                }

                func.instruction(&Instruction::Block(wasm_encoder::BlockType::Empty));
                self.block_depth += 1;
                let break_d = self.block_depth;
                self.break_depth.push(break_d);

                func.instruction(&Instruction::Loop(wasm_encoder::BlockType::Empty));
                self.block_depth += 1;
                // block_depth is now the loop's depth; Br(0) here restarts the loop.

                if let Some(cond) = condition {
                    self.emit_frame_begin(func, 1);
                    self.emit_store_arg(func, 0, cond);
                    self.emit_memcall_i32(func, "is_truthy", 1);
                    func.instruction(&Instruction::I32Eqz);
                    // loop is directly inside block, so break is always 1 level up
                    func.instruction(&Instruction::BrIf(1));
                }

                // Inner block: continue targets this block's exit, then update runs.
                func.instruction(&Instruction::Block(wasm_encoder::BlockType::Empty));
                self.block_depth += 1;
                let continue_d = self.block_depth;
                self.loop_depth.push(continue_d);

                let label_pushed = if let Some(lbl) = self.pending_label.take() {
                    self.label_stack.push((lbl, break_d, continue_d));
                    true
                } else {
                    false
                };

                for s in body {
                    self.emit_stmt(func, s, in_returning_func);
                }

                // Close inner body block; continue lands here, then falls to update.
                if label_pushed {
                    self.label_stack.pop();
                }
                self.loop_depth.pop();
                self.block_depth -= 1;
                func.instruction(&Instruction::End);

                if let Some(upd) = update {
                    self.emit_expr(func, upd);
                    func.instruction(&Instruction::Drop);
                }

                // Restart loop (block_depth == loop's depth, so rel=0).
                func.instruction(&Instruction::Br(0));
                self.block_depth -= 1;
                func.instruction(&Instruction::End);

                self.break_depth.pop();
                self.block_depth -= 1;
                func.instruction(&Instruction::End);
            }
            Stmt::Break => {
                // Branch out to the enclosing loop's break block. Must compute
                // relative depth from break_depth/block_depth — a hardcoded Br(1)
                // miscounts when the break is nested inside an if/switch/try
                // (each pushes block_depth without a matching break_depth), which
                // in the worst case turns `break` into `continue` and hangs.
                if let Some(&target) = self.break_depth.last() {
                    self.emit_jump_completion(func, target);
                } else {
                    func.instruction(&Instruction::Br(1));
                }
            }
            Stmt::Continue => {
                if let Some(&target) = self.loop_depth.last() {
                    self.emit_jump_completion(func, target);
                } else {
                    func.instruction(&Instruction::Br(0));
                }
            }
            Stmt::LabeledBreak(label) => {
                // Find the label in the stack and compute the relative depth.
                if let Some(&(_, break_d, _)) =
                    self.label_stack.iter().rev().find(|(l, _, _)| l == label)
                {
                    self.emit_jump_completion(func, break_d);
                }
            }
            Stmt::LabeledContinue(label) => {
                if let Some(&(_, _, continue_d)) =
                    self.label_stack.iter().rev().find(|(l, _, _)| l == label)
                {
                    self.emit_jump_completion(func, continue_d);
                }
            }
            Stmt::Throw(expr) => {
                self.emit_frame_begin(func, 1);
                self.emit_store_arg(func, 0, expr);
                self.emit_memcall_void(func, "throw_value", 1);
                self.emit_exception_guard(func);
            }
            Stmt::Try {
                body,
                catch,
                finally,
                ..
            } => {
                let target = finally.as_ref().map(|_| {
                    func.instruction(&Instruction::Block(wasm_encoder::BlockType::Empty));
                    self.block_depth += 1;
                    let id = self.finalizer_jumps.len();
                    self.finalizer_jumps.push(Vec::new());
                    FinallyTarget {
                        depth: self.block_depth,
                        id,
                    }
                });
                self.emit_guarded_body(func, body, target, in_returning_func);
                if let Some(catch_clause) = catch {
                    func.instruction(&Instruction::Call(self.rt().has_exception));
                    func.instruction(&Instruction::If(wasm_encoder::BlockType::Empty));
                    self.block_depth += 1;
                    self.emit_frame_begin(func, 0);
                    self.emit_memcall(func, "get_exception", 0);
                    if let Some((param_id, _)) = &catch_clause.param {
                        let key = (self.emitter.current_mod_idx, *param_id);
                        // A Set/Map cursor loop's step local holds its error; at module
                        // level that local is a WASM global (`collection_cursor_release`).
                        if self.emitter.module_let_globals.contains_key(&key) {
                            self.emit_local_tee(func, param_id);
                            func.instruction(&Instruction::Drop);
                        } else if let Some(&idx) = self.local_map.get(param_id) {
                            if self.is_boxed(param_id) {
                                self.emit_box_call(func, "box_new");
                            }
                            func.instruction(&Instruction::LocalSet(idx));
                        } else {
                            func.instruction(&Instruction::Drop);
                        }
                    } else {
                        func.instruction(&Instruction::Drop);
                    }
                    self.emit_guarded_body(func, &catch_clause.body, target, in_returning_func);
                    self.block_depth -= 1;
                    func.instruction(&Instruction::End);
                }
                if let (Some(body), Some(target)) = (finally, target) {
                    func.instruction(&Instruction::I32Const(0));
                    func.instruction(&Instruction::LocalSet(self.temp_local_i32));
                    func.instruction(&Instruction::I64Const(TAG_UNDEFINED as i64));
                    func.instruction(&Instruction::LocalSet(self.temp_result_local));
                    self.block_depth -= 1;
                    func.instruction(&Instruction::End);
                    // Nested cleanup may reuse scratch locals; save this completion on the stack.
                    func.instruction(&Instruction::LocalGet(self.temp_local_i32));
                    func.instruction(&Instruction::LocalGet(self.temp_result_local));
                    self.emit_finally(func, body, in_returning_func);
                    self.emit_exception_guard(func);
                    func.instruction(&Instruction::LocalSet(self.temp_result_local));
                    func.instruction(&Instruction::LocalSet(self.temp_local_i32));
                    self.emit_finally_dispatch(func, target.id);
                } else {
                    self.emit_exception_guard(func);
                }
            }
            Stmt::Switch {
                discriminant,
                cases,
                ..
            } => {
                // Compile switch as cascading if/else blocks
                // Strategy: store discriminant in a local-like pattern, compare each case
                // Since we can't easily allocate a local here, we use nested blocks + br_table approach
                // Simpler approach: nested if/else with js_strict_eq

                // Outer block for break
                func.instruction(&Instruction::Block(wasm_encoder::BlockType::Empty));
                self.block_depth += 1;
                self.break_depth.push(self.block_depth);

                // We need to evaluate discriminant once. Without scratch locals,
                // we'll re-evaluate it for each case (works if it's a simple expression).
                // For complex discriminants, this could cause issues but handles most cases.

                let mut has_matched = false;
                for case in cases {
                    if let Some(test) = &case.test {
                        // case <test>:
                        self.emit_frame_begin(func, 2);
                        self.emit_store_arg(func, 0, discriminant);
                        self.emit_store_arg(func, 1, test);
                        self.emit_memcall_i32(func, "js_strict_eq", 2);
                        func.instruction(&Instruction::If(wasm_encoder::BlockType::Empty));
                        self.block_depth += 1;
                        for s in &case.body {
                            self.emit_stmt(func, s, in_returning_func);
                        }
                        self.block_depth -= 1;
                        func.instruction(&Instruction::End);
                    } else {
                        // default:
                        for s in &case.body {
                            self.emit_stmt(func, s, in_returning_func);
                        }
                        has_matched = true;
                    }
                }
                let _ = has_matched;

                self.break_depth.pop();
                self.block_depth -= 1;
                func.instruction(&Instruction::End);
            }
            // A closure created before its captured binding's `Let` runs shares the cell
            // made here, and the `Let` fills it. A TDZ cell holds the binding's name in
            // its dead zone, where `box_get` / `box_set` throw a ReferenceError.
            Stmt::PreallocateBoxes(ids) | Stmt::PreallocateTdzBoxes(ids) => {
                let tdz = matches!(stmt, Stmt::PreallocateTdzBoxes(_));
                for id in ids {
                    if let Some(&idx) = self.local_map.get(id).filter(|_| self.is_boxed(id)) {
                        let name = self
                            .emitter
                            .tdz_names
                            .get(&(self.emitter.current_mod_idx, *id))
                            .filter(|_| tdz);
                        match name.and_then(|n| self.emitter.string_map.get(n.as_str())) {
                            Some(&key_id) => {
                                let name_bits = (STRING_TAG << 48) | (key_id as u64);
                                func.instruction(&Instruction::I64Const(name_bits as i64));
                                self.emit_box_call(func, "box_new_tdz");
                            }
                            None => {
                                func.instruction(&Instruction::I64Const(TAG_UNDEFINED as i64));
                                self.emit_box_call(func, "box_new");
                            }
                        }
                        func.instruction(&Instruction::LocalSet(idx));
                        self.preallocated.insert(*id);
                    }
                }
            }
            Stmt::ReleaseBoxes(_) => {}
        }
    }
}

/// A Set/Map `for...of` cursor loop (`map_set_delete_safe_for_of` in perry-hir) owns a
/// host cursor; this is the call that releases it, built from the loop's condition
/// `nx = js_*_cursor_next(coll, idx, ep); ...`, with the step local `nx`. The emitters run
/// it in a `catch` (`threw`) and a `finally` around the loop, so a `break`, `return` or
/// `throw` closes the iterator and cannot leave the cursor behind.
pub(super) fn collection_cursor_release(condition: &Expr, threw: bool) -> Option<(LocalId, Expr)> {
    // `it !== undefined ? <step the iterator> : <step the cursor>` (`collection_walk`).
    let cursor = match condition {
        Expr::Conditional { else_expr, .. } => else_expr.as_ref(),
        other => other,
    };
    let Expr::Sequence(steps) = cursor else {
        return None;
    };
    let Some(Expr::LocalSet(step, next)) = steps.first() else {
        return None;
    };
    let Expr::Call { callee, args, .. } = next.as_ref() else {
        return None;
    };
    let Expr::ExternFuncRef { name, .. } = callee.as_ref() else {
        return None;
    };
    let [coll, _, ep] = args.as_slice() else {
        return None;
    };
    let release = Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::ExternFuncRef {
            name: "js_collection_cursor_release".to_string(),
            param_types: Vec::new(),
            return_type: perry_hir::types::Type::Number,
        }),
        args: vec![coll.clone(), ep.clone(), Expr::Bool(threw)],
        type_args: Vec::new(),
        byte_offset: 0,
        callee_text: None,
    };
    matches!(name.as_str(), "js_set_cursor_next" | "js_map_cursor_next").then_some((*step, release))
}

/// Check if a statement or its children contain a return statement
pub(super) fn has_return(stmt: &Stmt) -> bool {
    match stmt {
        Stmt::Return(_, _) => true,
        Stmt::If {
            then_branch,
            else_branch,
            ..
        } => {
            then_branch.iter().any(has_return)
                || else_branch
                    .as_ref()
                    .is_some_and(|eb| eb.iter().any(has_return))
        }
        Stmt::While { body, .. } | Stmt::DoWhile { body, .. } => body.iter().any(has_return),
        Stmt::For { init, body, .. } => {
            init.as_ref().is_some_and(|b| has_return(b.as_ref())) || body.iter().any(has_return)
        }
        Stmt::Labeled { body, .. } => has_return(body.as_ref()),
        Stmt::Try {
            body,
            catch,
            finally,
            ..
        } => {
            body.iter().any(has_return)
                || catch
                    .as_ref()
                    .is_some_and(|c| c.body.iter().any(has_return))
                || finally.as_deref().is_some_and(|f| f.iter().any(has_return))
        }
        Stmt::Switch { cases, .. } => cases.iter().any(|c| c.body.iter().any(has_return)),
        _ => false,
    }
}
