//! Constraint generation, part 1c: walking statements.

use super::*;
use crate::r#gen::webs::{Role, Site};

impl<'a> Gen<'a> {
    // ---------------------------------------------------------- statements

    pub(crate) fn stmts(&mut self, fx: &Fx, ss: &[Stmt]) {
        // ONCHANGE3 rule A: the born-with runs of this list (`born_with.rs`).
        for r in crate::born_with::runs(ss) {
            let e = self.local(fx.module, r.e);
            let news = r.news.iter().map(|&x| self.local(fx.module, x)).collect();
            let calls = r
                .calls
                .iter()
                .map(|(o, k, on_e)| (*o, self.m.atom(k), *on_e))
                .collect();
            let module = fx.module;
            self.m.born_recs.push(crate::born_with::BornRec {
                module,
                e,
                news,
                calls,
            });
        }
        let mut pushed = 0;
        let mut i = 0;
        // A local derived below a guarded counter in this block
        // (`gen/in_bounds.rs`) is one until the block ends.
        let derived = self.in_bounds.derived.len();
        // Rule R-DEAD-REGION (B): the arm the statements from here on run in.
        // After an `if` whose one branch always leaves, the rest of the list
        // runs only when the test selects the other branch.
        let mut cur = fx.clone();
        while i < ss.len() {
            if let Some(value) = for_of_binding(&ss[i..]) {
                // `value = arrayRecordForValue(…); state = n; let s = value`:
                // the binding reads the value just written, not every write
                // of the value local (its `undefined` initializer and
                // release, the step's output).
                let Stmt::Expr(set) = &ss[i] else {
                    unreachable!()
                };
                let prev = std::mem::replace(&mut self.m.cur_fn, cur.f);
                let n = self.expr(&cur, set);
                self.m.cur_fn = prev;
                self.stmt(&cur, &ss[i + 1]);
                self.for_binding = Some((cur.module, value, n));
                self.stmt(&cur, &ss[i + 2]);
                self.for_binding = None;
                i += 3;
                continue;
            }
            self.last_local_set = None;
            let da = self.def_assign_begin(&cur, &ss[i]);
            let exit_arm = self.exit_arm_begin(&cur, &ss[i]);
            // Rule STMT-COMMA: the narrowings of a statement-level comma
            // expression's leading writes outlive the statement.
            let seq = std::mem::replace(&mut self.stmt_seq, stmt_comma(&ss[i]));
            let kept = std::mem::take(&mut self.stmt_seq_kept);
            self.last_if_test = None;
            self.last_loop_test = None;
            self.stmt(&cur, &ss[i]);
            let (exit_written, exit_cells) = self.exit_arm_end(exit_arm);
            let loop_test = self.last_loop_test.take();
            pushed += std::mem::replace(&mut self.stmt_seq_kept, kept);
            self.stmt_seq = seq;
            pushed += self.narrow_assigned(&cur, &ss[i]);
            pushed += self.def_assign_end(&cur, &ss[i], da);
            // Rule ASSERT-CALL: a call of an asserting function narrows its
            // local arguments for what follows (`narrow_asserts`).
            if let Stmt::Expr(e) = &ss[i] {
                pushed += self.narrow_asserts(&cur, e);
            }
            // An `if` whose one branch always leaves: what follows runs
            // under the other outcome of its test (`narrow_guard`).
            if let Stmt::If {
                condition,
                then_branch,
                else_branch,
            } = &ss[i]
            {
                let else_exits = else_branch.as_deref().is_some_and(narrow::always_exits);
                // Rule ALIAS-GUARD: what the test implies of `v` it implies
                // of `x` for a `let v = x` right before it, `v` a binding
                // only this body's text writes (`narrow_scope_covers`).
                let scope = match &self.narrow_scope {
                    Some((_, ls)) if self.narrow_scope_covers(cur.f) => Some(ls),
                    _ => None,
                };
                let sabotage = self.alias_write_sabotage;
                // Rule R-DIFF-CLIP: and of `x` for a `let v = d - x` there.
                let run_sabotage = self.diff_clip_sabotage == narrow::DiffSab::Run;
                let own = |v| sabotage || scope.is_some_and(|ls| ls.contains(&v));
                let (aliases, diffs) = narrow::guard_aliases(ss, i, &own, run_sabotage);
                self.guard_aliases = aliases;
                self.guard_diffs.clear();
                for (v, d, x, j) in diffs {
                    let webs = match &ss[j] {
                        Stmt::Let { init: Some(e), .. } => {
                            self.webs_read_in(cur.module, e).into_iter().collect()
                        }
                        _ => Vec::new(),
                    };
                    self.guard_diffs.push((v, d, x, webs));
                }
                // Rule EXIT-ARM: the arm that does not leave has run by
                // now; a local it may write holds the test's value or one
                // of its writes (`exit_arm_begin`).
                self.exit_arm_written = exit_written;
                self.exit_arm_cells = exit_cells;
                if narrow::always_exits(then_branch) && !else_exits {
                    pushed += self.narrow_guard(&cur, condition, false);
                    // Rule R-GUARD-BACKEDGE: the back edge carries the
                    // narrowed value (`webs::guard_pi`).
                    if else_branch.is_none() {
                        self.guard_pi(&cur, condition);
                    }
                } else if else_exits && !narrow::always_exits(then_branch) {
                    pushed += self.narrow_guard(&cur, condition, true);
                }
                self.exit_arm_written.clear();
                self.exit_arm_cells = None;
                self.guard_aliases.clear();
                self.guard_diffs.clear();
                // Rule R-DEAD-REGION (B): a list is entered only at its start
                // (labels jump to enclosing statements; switch cases and the
                // try, catch and finally blocks are lists of their own), so
                // the rest after an `if` whose one branch always leaves runs
                // only when the test selects the other branch: it takes that
                // branch's `live` (`arm_live`, chained through `cur.live`).
                // Only `live`, not `guard` (rule R2's presence-gated
                // reads): `live` alone says whether the rest runs. A
                // plain-async step arm keeps `live`, as in `if_stmt`; both
                // branches leaving changes nothing. Only a context-free test
                // (`bool_value::context_free`): after a test of a parameter,
                // a local or a closure variable the rest stays ungated, so a
                // rest is never dead in one run or closure context and live
                // in another, and its reads keep the body's own nodes (a
                // per-run gate on them merged keyed require runs and
                // per-context births).
                let then_exits = narrow::always_exits(then_branch);
                if let Some((t, then_test, else_test, special)) = self.last_if_test.take()
                    && !special
                    && then_exits != else_exits
                    && i + 1 < ss.len()
                    && crate::r#gen::bool_value::context_free(condition)
                {
                    let sel = if then_exits { else_test } else { then_test };
                    let live = self.arm_live(&cur, t, sel);
                    cur = Fx { live, ..cur };
                }
            }
            // Rule R-LOOP-EXIT (ECMA-262 14.7.3.2 `while`, 14.7.2.2
            // `do`-`while`, 14.7.4.2 `for`): a loop completes normally only
            // when its test yields a falsy value, or by a `break` out of
            // it. Leaving by `return`, `throw` or a `continue` to an outer
            // loop never reaches the statements after it. So after a loop
            // with no `break` out of it (`narrow::breaks_out`: any labeled
            // `break` counts) the rest of the list runs only once its test
            // can be falsy (`arm_live` of the test node, selecting FALSY).
            // A list is entered only at its start (as for rule B above).
            // Only the rest's `return`s are gated (`Fx::ret_live`), as a
            // DEADARM arm gates its returns whatever its test reads: the
            // rest's reads and writes keep the body's own nodes, so a rest
            // dead in one run or closure context is never split from one
            // live in another.
            if let Some(t) = loop_test
                && i + 1 < ss.len()
                && let Some(body) = loop_body(&ss[i])
                && !narrow::breaks_out(body)
            {
                let ret_live = self.loop_exit_live(&cur, t);
                cur = Fx { ret_live, ..cur };
            }
            i += 1;
        }
        self.in_bounds.derived.truncate(derived);
        self.narrow_pop(pushed);
    }

    /// An `if` statement whose test is `condition` (`Stmt::If`; under rule
    /// IF-COMMA the last element of a comma test).
    fn if_stmt(
        &mut self,
        fx: &Fx,
        condition: &Expr,
        then_branch: &[Stmt],
        else_branch: Option<&[Stmt]>,
    ) {
        let plan = self.own_guard_plan(condition, Region::Stmts(then_branch));
        let (t, then_test, else_test) = self.guard_test(fx, condition);
        let own = self.own_guard_arm(plan, t);
        // `if (__step_is_error)` / `if (IterResultGetDone)`: plain-async
        // step arms keep the enclosing arm's `live` (not gated).
        let special = matches!(condition, Expr::IterResultGetDone)
            || matches!(condition, Expr::LocalGet(id) if self.step.by_flag.contains_key(&(fx.module, *id)));
        let then_live = if special {
            fx.live
        } else {
            self.arm_live(fx, t, then_test)
        };
        let then_fx = Fx {
            guard: Some((t, then_test)),
            live: then_live,
            ..fx.clone()
        };
        // A branch that always leaves: its writes reach only where
        // it jumps to (`narrow_leave`).
        let pre = self.narrow_snapshot();
        // The else branch runs instead of this one: it starts from here
        // (`narrow_arm_start`), and after the `if` a narrowing is written
        // when either branch wrote it (`narrow_arms_join`).
        let start = self.narrow_written_all();
        let k = self.narrow_guard(fx, condition, true);
        // `if (__step_is_error)`: a plain-async step's error arm.
        let arm = match condition {
            Expr::LocalGet(id) => self.step.by_flag.get(&(fx.module, *id)).copied(),
            _ => None,
        };
        if let Some(v) = arm {
            self.step.arms.push((fx.module, v, true));
        }
        // `if (IterResultGetDone)`: the plain-async step's resolve
        // arm, entered only after a `return` wrote the slot.
        let done_arm =
            matches!(condition, Expr::IterResultGetDone).then(|| self.iter_done_arm.replace(fx.f));
        self.stmts(&then_fx, then_branch);
        if let Some(p) = done_arm {
            self.iter_done_arm = p;
        }
        if arm.is_some() {
            self.step.arms.pop();
        }
        self.narrow_pop(k);
        self.narrow_leave(then_branch, pre);
        let after_then = self.narrow_written_all();
        self.own_guard_done(own);
        if let Some(e) = else_branch {
            self.narrow_arm_start(&start);
            let else_live = if special {
                fx.live
            } else {
                self.arm_live(fx, t, else_test)
            };
            let else_fx = Fx {
                guard: Some((t, else_test)),
                live: else_live,
                ..fx.clone()
            };
            let pre = self.narrow_snapshot();
            let k = self.narrow_guard(fx, condition, false);
            // The `else` of `if (__step_is_error)`: a normal resume.
            if let Some(v) = arm {
                self.step.arms.push((fx.module, v, false));
            }
            self.stmts(&else_fx, e);
            if arm.is_some() {
                self.step.arms.pop();
            }
            self.narrow_pop(k);
            self.narrow_leave(e, pre);
        }
        let after_else = if else_branch.is_some() {
            self.narrow_written_all()
        } else {
            start
        };
        self.narrow_arms_join(&[after_then, after_else]);
        self.last_if_test = Some((t, then_test, else_test, special));
    }

    pub(crate) fn stmt(&mut self, fx: &Fx, s: &Stmt) {
        if let Some((array, counter)) = guarded_for_of_walk(s) {
            self.for_of_walks.insert((fx.module, array, counter));
        }
        let prev = std::mem::replace(&mut self.m.cur_fn, fx.f);
        let first = self
            .m
            .proto_first_stmts
            .get(&(s as *const Stmt as usize))
            .copied();
        let prev_first = std::mem::replace(&mut self.m.proto_first_cur, first);
        // A declaration's own operations stand at the declaration.
        let kind0 =
            self.m.stop_top.as_mut().map(|st| {
                std::mem::replace(&mut st.gen_kind, crate::topstop::variant(s, "Stmt::"))
            });
        let pos0 = match s {
            Stmt::Let { id, .. } if self.m.stop_top.is_some() => self.modules[fx.module as usize]
                .1
                .local_source_spans
                .get(id)
                .map(|sp| {
                    std::mem::replace(
                        &mut self.m.stop_top.as_mut().unwrap().gen_pos,
                        (fx.module, sp.start),
                    )
                }),
            Stmt::Let { .. } => None,
            _ => match (
                self.m.stop_top.as_mut(),
                s.byte_offset().filter(|&o| o != 0),
            ) {
                (Some(st), Some(o)) => Some(std::mem::replace(&mut st.gen_pos, (fx.module, o))),
                _ => None,
            },
        };
        self.stmt_inner(fx, s);
        if let Some(p0) = pos0 {
            self.m.stop_top.as_mut().unwrap().gen_pos = p0;
        }
        if let (Some(k0), Some(st)) = (kind0, self.m.stop_top.as_mut()) {
            st.gen_kind = k0;
        }
        self.m.proto_first_cur = prev_first;
        self.m.cur_fn = prev;
    }

    /// Per unit: a module-scope TS enum's object (`let E = { … }`, the
    /// lowering of `enum E`) is named `<module>:enum E`, the same in every
    /// unit (a site number is not), so another unit can name its contract
    /// (§18.2). An enum name is one module-scope binding.
    pub(super) fn name_enum_object(&mut self, mi: u32, s: &Stmt) {
        let Stmt::Let {
            name,
            init: Some(e),
            ..
        } = s
        else {
            return;
        };
        if self.view.is_none()
            || !self.modules[mi as usize]
                .1
                .enums
                .iter()
                .any(|x| &x.name == name)
        {
            return;
        }
        let Some(&(tm, _)) = self.lit_births.get(&(e as *const perry_hir::Expr as usize)) else {
            return;
        };
        let display = format!("{}:enum {name}", self.mods[mi as usize].path_short());
        let t = &mut self.m.tmpls[tm as usize];
        if let TmplKind::Lit { enum_image, .. } = &mut t.kind {
            *enum_image = true;
            t.display = display;
        }
    }

    fn stmt_inner(&mut self, fx: &Fx, s: &Stmt) {
        match s {
            Stmt::Let {
                id,
                name,
                init,
                ty,
                mutable,
                ..
            } => {
                self.webs_note(fx.module, Site::stmt(s), Role::Def, *id);
                let n = self.local(fx.module, *id);
                if let (
                    false,
                    Some(
                        perry_hir::Expr::IndexGet { object, index, .. }
                        | perry_hir::Expr::RegionOut { object, index, .. },
                    ),
                ) = (*mutable, init)
                {
                    if let perry_hir::Expr::LocalGet(k) = index.as_ref() {
                        self.same_key_reads
                            .insert((fx.module, *id), (*k, object.as_ref().clone(), fx.f));
                    }
                }
                // Rule RP2 through a record's mode local (`perry-hir`
                // `IteratorRecord`: `const use = arrayRecordNeedsIterator(s = s)`).
                if let (false, Some(e)) = (*mutable, init) {
                    if let Some(s) = super::narrow::needs_iterator_source(e) {
                        self.needs_iter_locals.insert((fx.module, *id), s);
                    }
                }
                if [
                    "__forof_lit_src_",
                    "__forof_lit_arr_",
                    "__iterator_record_",
                    "__arr_",
                ]
                .iter()
                .any(|p| name.starts_with(p))
                {
                    self.m.for_of_relays.insert(n);
                }
                if matches!(init, Some(perry_hir::Expr::Array(x, _)) if x.is_empty()) {
                    self.direct_arr = Some(crate::records::ArrBirth::Local(fx.module, *id));
                }
                if !*mutable && init.is_some() {
                    self.initialized_consts.insert((fx.module, *id));
                }
                if matches!(ty, perry_hir::types::Type::Array(_)) {
                    self.cell_locals.insert((fx.module, *id));
                }
                if let Some(init) = init {
                    self.note_class_home(fx.module, *id, init);
                }
                let list_tmpl = self.m.tmpls.len() as TmplId;
                // Rule R-VAR-INIT (`webs::var_init_dead`): a `var`'s
                // `undefined` before its first assignment that no read
                // observes is not a value of the binding.
                let var_dead = self.var_init_dead(fx.module, Site::stmt(s));
                match init {
                    Some(_) | None if var_dead => {}
                    Some(e) => {
                        let v = self.expr_zs(fx, e);
                        // Rule WEB: into the def's web (`gen/webs.rs`).
                        for d in self.local_decl_def(fx.module, Site::stmt(s), *id) {
                            self.m.edge(v, d);
                        }
                        // Rule SF-PAIR (`Gen::symbol_for_pair`): what the
                        // generic arm of a `Symbol.for` pair returns is the
                        // local's generic node (the whole value when the
                        // pair was not walked as one call).
                        if self.m.ns_pairs
                            && crate::r#gen::define_keys::symbol_pair_key(e).is_some()
                        {
                            let g = self.last_ns_generic.unwrap_or(v);
                            let s = self.sf_pair_node(fx.module, *id);
                            self.m.edge(g, s);
                        }
                        // A `var` redeclared with an initializer writes the
                        // same local: it ends every narrowing of it.
                        self.narrowed_write(fx.module, *id, v);
                        // The local's node takes the value unguarded, and so
                        // does its version (`narrow_assigned`).
                        self.last_local_set = Some((fx.module, *id, v, None));
                        self.last_local_set_web = self.def_web(fx.module, Site::stmt(s), *id);
                    }
                    None => {
                        for d in self.local_decl_def(fx.module, Site::stmt(s), *id) {
                            self.m.add_prim(d, prim::UNDEF);
                        }
                    }
                }
                self.in_bounds_let(fx, *id, init.as_ref());
                // `let id = []`: a list birth (`list_caps`). The empty literal
                // bore one template, the first made since the statement began.
                if matches!(init, Some(perry_hir::Expr::Array(x, _)) if x.is_empty())
                    && self.m.tmpls.len() as TmplId > list_tmpl
                {
                    self.list_birth(fx.module, *id, list_tmpl);
                }
                self.direct_arr = None;
                // FVA 4.3b / E1: the keys local of a for-in, and the source of
                // a for-of over `Object.keys(o)` / `getOwnPropertyNames(o)`
                // written in the loop head (a fresh Array no other code sees;
                // the counted walk binds exactly its elements, `for_of_walk`).
                use crate::model::KeyList;
                // The namespace pair `NamespacePatched(Object) ? Object.keys(o)
                // : <intrinsic>` is one call of the realm's own member while
                // its generic arm yields nothing (`namespace_pair`): its keys
                // are `o`'s; what a replaced member returns runs the body with
                // every key (`Gen::keys_generic`, `for_in_body`).
                let generic = self.last_ns_generic.take();
                let (kinit, generic) = match init {
                    Some(perry_hir::Expr::Conditional {
                        condition,
                        else_expr,
                        ..
                    }) if self.m.ns_pairs
                        && matches!(condition.as_ref(), perry_hir::Expr::NamespacePatched(ns) if ns == "Object")
                        && generic.is_some() =>
                    {
                        (Some(else_expr.as_ref()), generic)
                    }
                    _ => (init.as_ref(), None),
                };
                let keys_src = match kinit {
                    Some(perry_hir::Expr::ForInKeys(o)) => Some((o, KeyList::ForIn)),
                    Some(perry_hir::Expr::ObjectKeys(o))
                        if name.starts_with("__forof_lit_src_") =>
                    {
                        Some((o, KeyList::OwnKeys))
                    }
                    Some(perry_hir::Expr::ObjectGetOwnPropertyNames(o))
                        if name.starts_with("__forof_lit_src_") =>
                    {
                        Some((o, KeyList::OwnNames))
                    }
                    _ => None,
                };
                if let Some((o, list)) = keys_src {
                    if let perry_hir::Expr::LocalGet(obj) = o.as_ref() {
                        let site = crate::r#gen::webs::Site::expr(o);
                        let web = self.web_of_use(fx.module, site, *obj);
                        self.for_in_keys_of.insert(
                            (fx.module, *id),
                            crate::r#gen::for_in::KeysOf {
                                obj: *obj,
                                web,
                                list,
                            },
                        );
                        if let Some(g) = generic {
                            self.keys_generic.insert((fx.module, *id), g);
                        }
                    }
                }
                if let (Some(perry_hir::Expr::LocalGet(src)), true) =
                    (kinit, name.starts_with("__forof_lit_arr_"))
                {
                    if let Some(&v) = self.for_in_keys_of.get(&(fx.module, *src)) {
                        self.for_in_keys_of.insert((fx.module, *id), v);
                    }
                    if let Some(&g) = self.keys_generic.get(&(fx.module, *src)) {
                        self.keys_generic.insert((fx.module, *id), g);
                    }
                }
                // `__forin_obj = (e1, …, s)` copies `s` too: a comma
                // expression's value is its last operand's (ECMA-262 13.16.1).
                let copied = match init {
                    Some(perry_hir::Expr::Sequence(es)) if name.starts_with("__forin_obj_") => {
                        es.last()
                    }
                    i => i.as_ref(),
                };
                if let Some(perry_hir::Expr::LocalGet(src)) = copied {
                    self.local_copies.insert((fx.module, *id), *src);
                }
                if name.starts_with("__forin_obj_") {
                    if let Some(p) = init.as_ref().and_then(super::for_in::subj_path) {
                        self.for_in_paths.insert((fx.module, *id), p);
                    }
                }
            }
            Stmt::Expr(e) => {
                let _ = self.expr_zs(fx, e);
            }
            Stmt::Return(e, _) => {
                // Rule R-BARE-RETURN (ECMA-262 14.10.1): `return;` returns
                // `undefined` exactly as `return undefined;` does, so it
                // passes the same DEADARM gate: a bare return in an arm that
                // never runs adds nothing to the result.
                let v = match e {
                    Some(e) => self.expr_zs(fx, e),
                    None => self.prim_node(prim::UNDEF),
                };
                let v = self.live_gate(fx, v);
                let v = self.ret_gate(fx, v);
                self.m.edge(v, fx.ret);
            }
            Stmt::If {
                condition,
                then_branch,
                else_branch,
            } => {
                // Rule IF-COMMA: `if ((a, b)) S else T` is `a; if (b) S else
                // T` (ECMA-262 14.6.2: the test is evaluated once, before
                // either branch; 13.16.1: the comma operator evaluates its
                // left operand, then its right one, and yields the right
                // one's value). So a direct write `x = v` among the leading
                // elements is what both branches read until the next write
                // of `x` on the way, exactly as for a statement `x = v;`
                // before the `if` (`narrow_assigned_expr`); the narrowings
                // end with the `if`. The branches are gated on the last
                // element. `PERRY_FACTS_IF_COMMA=0` turns it off.
                let (last, lead): (&Expr, &[Expr]) = match condition {
                    Expr::Sequence(es) if es.len() > 1 && if_comma_on() => {
                        es.split_last().expect("two elements")
                    }
                    _ => (condition, &[]),
                };
                let mut pushed = 0;
                for x in lead {
                    self.last_local_set = None;
                    let _ = self.expr_zs(fx, x);
                    pushed += self.narrow_assigned_expr(fx, x);
                }
                // Rule IF-ASSIGN: `if ((x = v)) S else T` is `x = v; if (x)
                // S else T` (ECMA-262 14.6.2: the test is evaluated once,
                // before either branch; 13.15.2: an assignment stores `v`
                // in `x` and yields `v`, so the test's value is what `x`
                // now holds). So the write is what both branches read until
                // the next write of `x` on the way, as for IF-COMMA's leading
                // elements; the branches are gated on a read of `x`.
                // `PERRY_FACTS_IF_ASSIGN=0` turns it off.
                match last {
                    Expr::LocalSet(l, _) if if_assign_on() => {
                        self.last_local_set = None;
                        let _ = self.expr_zs(fx, last);
                        pushed += self.narrow_assigned_expr(fx, last);
                        let test = Expr::LocalGet(*l);
                        let use_site = Site::expr(&test);
                        self.webs_use_of_def(fx.module, use_site, Site::expr(last), *l);
                        self.if_stmt(fx, &test, then_branch, else_branch.as_deref());
                        self.webs_drop_use(use_site);
                    }
                    _ => self.if_stmt(fx, last, then_branch, else_branch.as_deref()),
                }
                self.narrow_pop(pushed);
            }
            Stmt::While { condition, body } => {
                self.narrow_enter_loop(s);
                self.loop_depth += 1;
                self.jumps += 1;
                let t = self.expr_zs(fx, condition);
                let k = self.narrow_guard(fx, condition, true);
                self.stmts(fx, body);
                self.narrow_pop(k);
                self.jumps -= 1;
                self.loop_depth -= 1;
                self.last_loop_test = Some(t);
            }
            Stmt::DoWhile { body, condition } => {
                self.narrow_enter_loop(s);
                self.loop_depth += 1;
                self.jumps += 1;
                let t = self.expr_zs(fx, condition);
                self.stmts(fx, body);
                self.jumps -= 1;
                self.loop_depth -= 1;
                self.last_loop_test = Some(t);
            }
            Stmt::For {
                init,
                condition,
                update,
                body,
            } => {
                self.narrow_enter_loop(s);
                self.last_local_set = None;
                if let Some(i) = init {
                    self.stmt(fx, i);
                }
                // The init's write (rule FOR-ASSIGN, `narrow_for`).
                let init_set = self.last_local_set;
                self.loop_depth += 1;
                self.jumps += 1;
                // 14.7.4.2 ForBodyEvaluation: without a test the loop ends
                // only by a jump; its test node is then `true`'s.
                let t = match condition {
                    Some(c) => self.expr_zs(fx, c),
                    None => self.prim_node(prim::TRUE),
                };
                // The update runs after the body: it reads the end node.
                let counter = self.narrow_for(
                    fx,
                    init.as_deref(),
                    init_set,
                    condition.as_ref(),
                    update.as_ref(),
                    body,
                );
                // `for (init; c; u) B` is `init; while (c) { B; u }`: B and
                // u see `c` true, as a `while` body does. The counter
                // `narrow_for` narrows keeps its ranges alone.
                let narrowed = counter.is_some();
                let k = match condition {
                    Some(c) => self.narrow_guard_skip(fx, c, true, counter),
                    None => 0,
                };
                let pushed = k + usize::from(narrowed);
                self.narrow_in_update(pushed, true);
                if let Some(u) = update {
                    let _ = self.expr_zs(fx, u);
                }
                self.narrow_in_update(pushed, false);
                let scope = self.enum_scope(fx, body);
                let scoped = scope.is_some();
                if let Some(s) = scope {
                    self.for_in_reads.push(s);
                }
                match self.for_in_of(fx, body) {
                    Some(f) => self.for_in_body(fx, &f),
                    None => self.stmts(fx, body),
                }
                if scoped {
                    self.for_in_reads.pop();
                }
                self.narrow_pop(k);
                if narrowed {
                    self.narrow_end();
                }
                self.jumps -= 1;
                self.loop_depth -= 1;
                self.last_loop_test = Some(t);
            }
            Stmt::Labeled { body, .. } => self.stmt(fx, body),
            Stmt::Break
            | Stmt::Continue
            | Stmt::LabeledBreak(_)
            | Stmt::LabeledContinue(_)
            | Stmt::PreallocateBoxes(_)
            | Stmt::ReleaseBoxes(_) => {}
            Stmt::PreallocateTdzBoxes(ids) => {
                for id in ids {
                    let n = self.dead_zone(fx.module, *id);
                    self.m.add_prim(n, prim::UNDEF);
                }
            }
            Stmt::Throw(e) => {
                let v = self.expr(fx, e);
                // DEADARM-CALL (ECMA-262 14.14): thrown once the arm can run.
                let v = self.callee_gate(fx, v);
                let r = self.region();
                self.m.edge(v, r);
            }
            Stmt::Try {
                body,
                catch,
                finally,
                ..
            } => {
                // The try body is a throw region of its own; its catch and
                // finally run in the enclosing one.
                let rt = self.m.node_l("RAISE-try");
                let outer = std::mem::replace(&mut self.m.gen_region, Some(rt));
                self.tries += 1;
                self.stmts(fx, body);
                self.m.gen_region = outer;
                if let Some(c) = catch {
                    if let Some((id, _)) = &c.param {
                        self.webs_note(fx.module, Site::catch(c), Role::Def, *id);
                        for n in self.local_decl_def(fx.module, Site::catch(c), *id) {
                            self.m.edge(rt, n);
                            self.m.edge(self.m.caught, n);
                        }
                    }
                    self.stmts(fx, &c.body);
                } else {
                    let r = self.region();
                    self.m.edge(rt, r);
                }
                if let Some(f) = finally {
                    self.stmts(fx, f);
                }
                self.tries -= 1;
            }
            Stmt::Switch {
                discriminant,
                cases,
                byte_offset,
            } => {
                let d = self.expr_zs(fx, discriminant);
                // `===` against case values: no coercion, identity.
                self.jumps += 1;
                self.m.identity(d, IdentityRoute::Switch);
                self.switch_total(fx, s, cases, d);
                // Rule M1: a switch outside every loop, try and other switch
                // of the body (blocks and `if` around it only), switching on
                // a parameter (its own node: no default value, no
                // `arguments` object, never assigned: no `=` or `++` of it)
                // with string-literal case tests only.
                // Per clause, the runs that reach it: the run entering at
                // clause j runs j and each next clause while the one before
                // may complete normally (ECMA-262 14.12.4: fallthrough; the
                // default clause is entered when no case test is equal).
                let f = self.m.cur_fn;
                // `jumps` counts this switch itself.
                let top = self.jumps == 1 && self.tries == 0 && self.m.clause.is_none();
                let param = match discriminant {
                    Expr::LocalGet(id)
                        if top
                            && f != NO_FN
                            && cases.len() < 64
                            && !self.m.funcs[f as usize].has_arguments
                            && !self.m.switch_runs.contains_key(&f)
                            && !self.written_locals(fx.module).contains(id) =>
                    {
                        let pn = self.local(fx.module, *id);
                        self.m.funcs[f as usize]
                            .params
                            .iter()
                            .position(|&q| q == pn)
                    }
                    _ => None,
                };
                let mut labels: Vec<Option<crate::model::Atom>> = Vec::new();
                let mut masks: Vec<u64> = Vec::new();
                if param.is_some() {
                    for c in cases.iter() {
                        match &c.test {
                            None => labels.push(None),
                            Some(Expr::String(t)) => labels.push(Some(self.m.atom(t))),
                            Some(_) => {
                                labels.clear();
                                break;
                            }
                        }
                    }
                }
                if labels.len() == cases.len()
                    && !cases.is_empty()
                    && labels.iter().filter(|l| l.is_none()).count() <= 1
                {
                    if let Some(j) = param {
                        let ends = |c: &perry_hir::SwitchCase| {
                            matches!(
                                c.body.last(),
                                Some(
                                    Stmt::Break
                                        | Stmt::Continue
                                        | Stmt::LabeledBreak(_)
                                        | Stmt::LabeledContinue(_)
                                        | Stmt::Return(_, _)
                                        | Stmt::Throw(_)
                                )
                            )
                        };
                        for i in 0..cases.len() {
                            let mut m = 0u64;
                            let mut k = i;
                            loop {
                                m |= 1 << k;
                                if k == 0 || ends(&cases[k - 1]) {
                                    break;
                                }
                                k -= 1;
                            }
                            masks.push(m);
                        }
                        self.m.switch_runs.insert(f, (j as u32, labels));
                    }
                }
                // A case is entered by the dispatch (the state after the
                // discriminant) or by falling through from the one before
                // it; one that ends in `break`, `return` or `throw` hands
                // its writes to the code after the `switch` only. Only when
                // no case test can write (a literal or a local read).
                let excl = cases.iter().all(|c| {
                    c.test.as_ref().is_none_or(|t| {
                        matches!(
                            t,
                            Expr::Integer(_)
                                | Expr::Number(_)
                                | Expr::String(_)
                                | Expr::Bool(_)
                                | Expr::Null
                                | Expr::Undefined
                                | Expr::LocalGet(_)
                        )
                    })
                });
                let start = self.narrow_written_all();
                let mut ends: Vec<Vec<bool>> = vec![start.clone()];
                let mut prev: Option<Vec<bool>> = None;
                for (i, c) in cases.iter().enumerate() {
                    if excl {
                        let mut entry = start.clone();
                        if let Some(p) = &prev {
                            for (e, w) in entry.iter_mut().zip(p) {
                                *e |= *w;
                            }
                        }
                        self.narrow_arm_start(&entry);
                    }
                    if let Some(t) = &c.test {
                        let tv = self.expr_zs(fx, t);
                        self.m.identity(tv, IdentityRoute::Switch);
                        // N1: a case test is the strict equality it means.
                        self.equality_demand(discriminant, t, d, tv);
                    }
                    let clause = self.m.clause;
                    if let Some(&m) = masks.get(i) {
                        self.m.clause = Some((f, m));
                    }
                    // Rule G3: a clause only literal tests select narrows
                    // the host of the discriminant (`Gen::case_narrow`).
                    let g3 = self.case_narrow(fx, discriminant, cases, i, *byte_offset);
                    self.stmts(fx, &c.body);
                    self.narrow_pop(g3);
                    self.m.clause = clause;
                    let end = self.narrow_written_all();
                    prev = (!narrow::always_exits(&c.body)).then(|| end.clone());
                    ends.push(end);
                }
                if excl {
                    self.narrow_arms_join(&ends);
                }
                self.jumps -= 1;
            }
        }
    }
}

impl<'a> Gen<'a> {
    /// Rule R-SWITCH-TOTAL: `s` is the `switch` the body being walked
    /// completes only by leaving unmatched (`Gen::total_switch`), `d` its
    /// discriminant's value (evaluated once, ECMA-262 14.12.4). The body's
    /// result gains `undefined` from the values of `d` that are strictly
    /// equal to no case literal (`Cons::PrimNoneOf`), not from the body.
    /// The rule stands on a node of this body with the body's own result
    /// as its target, so a summary instance copies the two together: a
    /// discriminant that is another body's node (a captured local, a
    /// module binding) is read into a node of this one first.
    fn switch_total(&mut self, fx: &Fx, s: &Stmt, cases: &[perry_hir::SwitchCase], d: NodeId) {
        if !self
            .total_switch
            .is_some_and(|(w, _)| w == s as *const Stmt as usize)
        {
            return;
        }
        let mut kinds = 0u16;
        let mut atoms: Vec<crate::model::Atom> = Vec::new();
        for c in cases {
            match &c.test {
                Some(Expr::Undefined) => kinds |= prim::UNDEF,
                Some(Expr::Null) => kinds |= prim::NULL,
                Some(Expr::Bool(true)) => kinds |= prim::TRUE,
                Some(Expr::Bool(false)) => kinds |= prim::FALSE,
                Some(Expr::String(t)) => match self.m.str_const_atom(t) {
                    Some(a) => atoms.push(a),
                    None => return,
                },
                _ => return,
            }
        }
        atoms.sort_unstable();
        atoms.dedup();
        let strs = self.m.str_set(&atoms);
        if crate::model::strs_unrestricted(strs) {
            return;
        }
        let read = if self.m.node_fn[d as usize] == fx.f {
            d
        } else {
            let read = self.tmp("switch-total");
            self.m.edge(d, read);
            read
        };
        debug_assert_eq!(
            self.m.node_fn[read as usize], fx.f,
            "R-SWITCH-TOTAL: the rule node must belong to the body whose result it feeds"
        );
        self.m.cons(
            read,
            Cons::PrimNoneOf {
                kinds,
                strs,
                dst: fx.ret,
            },
        );
        self.m.switch_totals.push((fx.module, fx.f, fx.ret));
        self.total_switch = self.total_switch.map(|(w, _)| (w, true));
    }
}

/// The counted walk of a for-of source that is an ordinary array
/// (`perry_hir::lower::for_of_guard`): `for (let __forof_lit_k_N = 0;
/// __forof_lit_k_N < a.length; __forof_lit_k_N++) { const x =
/// a[__forof_lit_k_N]; body }`, where nothing in the body writes the
/// counter or the array binding. Its array and counter locals. The whole
/// shape is checked, not only the temp's name, because the binding read is
/// then taken to lie below the length.
fn for_of_walk(s: &Stmt) -> Option<(u32, u32)> {
    let Stmt::For {
        init: Some(init),
        condition: Some(condition),
        update: Some(update),
        body,
    } = s
    else {
        return None;
    };
    let Stmt::Let {
        id: k,
        name,
        init: Some(Expr::Integer(0)),
        ..
    } = init.as_ref()
    else {
        return None;
    };
    let k = *k;
    if !name.starts_with("__forof_lit_k_") {
        return None;
    }
    let Some(Stmt::Let {
        init: Some(Expr::IndexGet { object, index, .. } | Expr::RegionOut { object, index, .. }),
        ..
    }) = body.first()
    else {
        return None;
    };
    let (Expr::LocalGet(a), Expr::LocalGet(i)) = (object.as_ref(), index.as_ref()) else {
        return None;
    };
    let a = *a;
    if *i != k {
        return None;
    }
    let bounded = matches!(condition, Expr::Compare {
        op: perry_hir::CompareOp::Lt,
        left,
        right, ..
    } if matches!(left.as_ref(), Expr::LocalGet(l) if *l == k)
        && matches!(right.as_ref(), Expr::PropertyGet { object, property, .. }
            if property == "length" && matches!(object.as_ref(), Expr::LocalGet(o) if *o == a)));
    let stepped = matches!(update, Expr::Update {
        id,
        op: perry_hir::UpdateOp::Increment,
        ..
    } if *id == k);
    let untouched = !body
        .iter()
        .any(|s| perry_hir::walker::stmt_any_expr(s, &mut |e| writes_local(e, k, a)));
    (bounded && stepped && untouched).then_some((a, k))
}

/// The proven arm of a for-of over a source that is not a literal
/// (`perry_hir::lower::for_of_guard::source_for_of`):
/// `if (arrayRecordNeedsIterator(t) === false) { [const a = t;] walk }`.
/// The runtime test holds only for an ordinary Array whose iteration
/// members nobody replaced, so inside the arm `a` is an Array and the walk's
/// element is what iterating it yields. A loop of the walk's shape outside
/// that arm (over an array-like, say) is not a walk.
fn guarded_for_of_walk(s: &Stmt) -> Option<(u32, u32)> {
    let Stmt::If {
        condition:
            Expr::Compare {
                op: perry_hir::CompareOp::Eq,
                left,
                right,
                ..
            },
        then_branch,
        ..
    } = s
    else {
        return None;
    };
    let Expr::NativeMethodCall {
        module,
        method,
        args,
        object: None,
        ..
    } = left.as_ref()
    else {
        return None;
    };
    let (Some(Expr::LocalGet(t)), Expr::Bool(false)) = (args.first(), right.as_ref()) else {
        return None;
    };
    if module != "__perry_runtime" || method != "arrayRecordNeedsIterator" {
        return None;
    }
    let (array, walk) = match then_branch.as_slice() {
        [walk] => (*t, walk),
        [
            Stmt::Let {
                id,
                init: Some(Expr::LocalGet(src)),
                ..
            },
            walk,
        ] if src == t => (*id, walk),
        _ => return None,
    };
    for_of_walk(walk).filter(|(a, _)| *a == array)
}

/// `e` writes local `k` or `a`, or holds a closure that may (a mutable
/// capture of either).
fn writes_local(e: &Expr, k: u32, a: u32) -> bool {
    match e {
        Expr::LocalSet(id, _) | Expr::Update { id, .. } if *id == k || *id == a => true,
        Expr::Closure {
            mutable_captures, ..
        } if mutable_captures.iter().any(|id| *id == k || *id == a) => true,
        _ => {
            let mut hit = false;
            perry_hir::walker::walk_expr_children(e, &mut |c| hit = hit || writes_local(c, k, a));
            hit
        }
    }
}

/// The head of a for-of body as HIR lowers it (`IteratorRecord::drive`,
/// the shape codegen's `record_binding_prefix` reads): `value =
/// arrayRecordForValue(mode, value, element); state = n; let s = value`.
/// The value local.
fn for_of_binding(ss: &[Stmt]) -> Option<u32> {
    let [
        Stmt::Expr(Expr::LocalSet(value, read)),
        Stmt::Expr(Expr::LocalSet(state, n)),
        Stmt::Let {
            init: Some(Expr::LocalGet(bound)),
            ..
        },
        ..,
    ] = ss
    else {
        return None;
    };
    let Expr::NativeMethodCall {
        module,
        method,
        args,
        ..
    } = read.as_ref()
    else {
        return None;
    };
    let ok = module == "__perry_runtime"
        && method == "arrayRecordForValue"
        && matches!(args.get(1), Some(Expr::LocalGet(v)) if v == value)
        && matches!(n.as_ref(), Expr::Number(_))
        && state != value
        && bound == value;
    ok.then_some(*value)
}

/// Rule STMT-COMMA: the comma expression that is the whole expression of
/// statement `s` (an expression statement, or a declaration's initializer:
/// the lowered head of a `for-in`/`for-of` binds its object this way).
/// ECMA-262 13.16.1: the comma operator evaluates its left operand, then
/// its right one; 14.2.2: the next statement of the list runs only after
/// `s` completes normally, so after every element ran. A direct write
/// `x = v` among the leading elements is then what the statements after
/// `s` read until the next write of `x` on the way, exactly as after a
/// statement `x = v;` (`narrow_assigned`), and as rule IF-COMMA gives the
/// branches of an `if` test. `PERRY_FACTS_STMT_COMMA=0` turns it off.
fn stmt_comma(s: &Stmt) -> Option<*const Expr> {
    let e = match s {
        Stmt::Expr(e) => e,
        Stmt::Let { init: Some(e), .. } => e,
        _ => return None,
    };
    (matches!(e, Expr::Sequence(es) if es.len() > 1) && stmt_comma_on()).then_some(e as *const Expr)
}

fn stmt_comma_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("PERRY_FACTS_STMT_COMMA").as_deref() != Ok("0"))
}

/// `PERRY_FACTS_IF_COMMA=0`: a comma test of an `if` is walked as one
/// expression, its writes not read by the branches (rule IF-COMMA off).
fn if_comma_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("PERRY_FACTS_IF_COMMA").as_deref() != Ok("0"))
}

/// `PERRY_FACTS_IF_ASSIGN=0`: an assignment test of an `if` is walked as one
/// expression, its write not read by the branches (rule IF-ASSIGN off).
fn if_assign_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("PERRY_FACTS_IF_ASSIGN").as_deref() != Ok("0"))
}

/// The body of a `while`, `do`-`while` or `for` statement `s`, through its
/// labels (rule R-LOOP-EXIT).
fn loop_body(s: &Stmt) -> Option<&[Stmt]> {
    match s {
        Stmt::While { body, .. } | Stmt::DoWhile { body, .. } | Stmt::For { body, .. } => {
            Some(body)
        }
        Stmt::Labeled { body, .. } => loop_body(body),
        _ => None,
    }
}
