//! Where each binding of a function is declared, for `shared_mutable_capture`:
//! which ids name one binding, and which are declared or declared again after a
//! class captured them.

use std::collections::{HashMap, HashSet};

use crate::ir::*;
use crate::types::LocalId;
use crate::walker::walk_expr_children;

use super::shared_mutable_capture::forwarded_captures;

/// Drop every id that does not denote exactly ONE binding in the region.
///
/// LocalIds restart per closure scope (#5143 family): inside a CJS module
/// wrapper the whole module body is ONE function whose nested closures reuse
/// low numeric ids constantly. Rewriting `LocalGet(id)` by number is only
/// sound when exactly one binding with that number exists in the region —
/// otherwise an unrelated same-numbered local in a sibling closure would be
/// index-rewritten (`local[0]` on a non-array → `undefined`), which 500'd
/// every route of the Next.js standalone server (#6089). An ambiguous id is
/// skipped: its capture stays a split cell (the safer outcome)
/// instead of corrupting unrelated code.
pub(super) fn retain_unambiguous(ids: &mut HashSet<LocalId>, census: &DeclCensus) {
    if std::env::var("PERRY_5951_TRACE").as_deref() == Ok("1") {
        let dropped: Vec<LocalId> = ids
            .iter()
            .copied()
            .filter(|id| !census.is_one_binding(*id))
            .collect();
        if !dropped.is_empty() {
            eprintln!("[5951] skipped ambiguous ids {dropped:?}");
        }
    }
    ids.retain(|id| census.is_one_binding(*id));
}

/// One declaration of a `LocalId` inside a detection region.
#[derive(Debug)]
pub(super) struct DeclSite {
    /// Closure scope the declaration lives in (0 = the region's own body).
    scope: u32,
    name: String,
    /// A parameter, or a `Let` that is a direct statement of its scope's body
    /// outside any loop: it runs once, before every later site of that scope.
    dominating: bool,
}

/// Every declaration of every id in a region (params, `Let`s, nested closure
/// params and bodies), in execution order, plus the `var` re-declarations that
/// are real writes to a class-captured binding.
#[derive(Default, Debug)]
pub(super) struct DeclCensus {
    pub(super) sites: HashMap<LocalId, Vec<DeclSite>>,
    /// Ids re-declared (`var x = v` after the body-entry `var` slot) at a point
    /// where a class has ALREADY captured the binding, or inside a loop that
    /// can re-run the declaration after a capture. Those declarations are
    /// assignments to a captured binding, exactly like `x = v`.
    pub(super) late_redeclared: HashSet<LocalId>,
    /// Ids whose declaration stands after a class or a nested function's class
    /// that captured them, or in an earlier case of its `switch`: the capture
    /// can run before the binding has its value.
    pub(super) late_declared: HashSet<LocalId>,
}

impl DeclCensus {
    /// `constructed` are the class expressions constructed where they stand:
    /// the construction captures.
    pub(super) fn of_body(params: &[Param], body: &[Stmt], constructed: HashSet<String>) -> Self {
        let mut census = DeclCensus::default();
        let mut walker = CensusWalker::new(&mut census);
        walker.constructed = constructed;
        let scope = walker.open_scope();
        walker.params(params, scope);
        walker.stmts(body, scope, 0, true);
        census
    }

    /// Is `id` what a class member holds a capture of its own class in?
    pub(super) fn is_capture_holder(&self, id: LocalId) -> bool {
        self.sites.get(&id).is_some_and(|sites| {
            sites
                .iter()
                .any(|site| crate::cap_fields::is_cap_field_name(&site.name))
        })
    }

    /// Is `id` exactly one binding in this region?
    ///
    /// A single declaration trivially is. Several are one binding only when
    /// they all sit in the SAME closure scope under the SAME name and the first
    /// dominates the rest. That is the shape of a `var`: lowering declares it at
    /// body entry (`predefine_var_bindings_in_function_body`) or reuses a
    /// same-named parameter, and every `var x = v` statement re-declares the
    /// same id (#10485/#10489). Treating those as distinct bindings left every
    /// `var` captured by a class on the value-snapshot path, so class members
    /// never saw later writes and their own writes were lost. Declarations of
    /// one id in different closure scopes stay ambiguous (#6089).
    pub(super) fn is_one_binding(&self, id: LocalId) -> bool {
        match self.sites.get(&id).map(Vec::as_slice) {
            None | Some([]) => false,
            Some([_]) => true,
            Some([first, rest @ ..]) => {
                first.dominating
                    && rest
                        .iter()
                        .all(|site| site.scope == first.scope && site.name == first.name)
            }
        }
    }
}

/// Execution-order walk that fills a [`DeclCensus`]. Closure bodies open a new
/// scope with a fresh loop depth: each closure invocation gets its own
/// bindings, so an enclosing loop does not re-run a closure-local declaration.
pub(super) struct CensusWalker<'a> {
    census: &'a mut DeclCensus,
    next_scope: u32,
    /// Ids captured by a class registration or construction seen so far.
    captured: HashSet<LocalId>,
    constructed: HashSet<String>,
    /// Ids declared in the cases before the current one: this one can be
    /// entered without them.
    skippable: Vec<LocalId>,
}

impl<'a> CensusWalker<'a> {
    pub(super) fn new(census: &'a mut DeclCensus) -> Self {
        CensusWalker {
            census,
            next_scope: 0,
            captured: HashSet::new(),
            constructed: HashSet::new(),
            skippable: Vec::new(),
        }
    }

    pub(super) fn open_scope(&mut self) -> u32 {
        let scope = self.next_scope;
        self.next_scope += 1;
        scope
    }

    fn declare(&mut self, id: LocalId, name: &str, scope: u32, dominating: bool) {
        self.census.sites.entry(id).or_default().push(DeclSite {
            scope,
            name: name.to_string(),
            dominating,
        });
    }

    pub(super) fn params(&mut self, params: &[Param], scope: u32) {
        for p in params {
            if let Some(default) = &p.default {
                self.expr(default, scope, 0);
            }
            self.declare(p.id, &p.name, scope, true);
        }
    }

    pub(super) fn stmts(&mut self, stmts: &[Stmt], scope: u32, loop_depth: u32, top: bool) {
        for s in stmts {
            self.stmt(s, scope, loop_depth, top);
        }
    }

    fn stmt(&mut self, stmt: &Stmt, scope: u32, loop_depth: u32, top: bool) {
        match stmt {
            Stmt::Let { id, name, init, .. } => {
                if let Some(e) = init {
                    self.expr(e, scope, loop_depth);
                }
                let redeclaration = self.census.sites.contains_key(id);
                if !redeclaration && self.captured.contains(id) {
                    self.census.late_declared.insert(*id);
                }
                if redeclaration && init.is_some() && (loop_depth > 0 || self.captured.contains(id))
                {
                    self.census.late_redeclared.insert(*id);
                }
                self.declare(*id, name, scope, top && loop_depth == 0);
            }
            Stmt::Expr(e) | Stmt::Throw(e) | Stmt::Return(Some(e), _) => {
                self.expr(e, scope, loop_depth)
            }
            Stmt::If {
                condition,
                then_branch,
                else_branch,
            } => {
                self.expr(condition, scope, loop_depth);
                self.stmts(then_branch, scope, loop_depth, false);
                if let Some(e) = else_branch {
                    self.stmts(e, scope, loop_depth, false);
                }
            }
            Stmt::While { condition, body } | Stmt::DoWhile { body, condition } => {
                self.expr(condition, scope, loop_depth + 1);
                self.stmts(body, scope, loop_depth + 1, false);
            }
            Stmt::For {
                init,
                condition,
                update,
                body,
            } => {
                if let Some(i) = init {
                    self.stmt(i, scope, loop_depth, false);
                }
                if let Some(c) = condition {
                    self.expr(c, scope, loop_depth + 1);
                }
                self.stmts(body, scope, loop_depth + 1, false);
                if let Some(u) = update {
                    self.expr(u, scope, loop_depth + 1);
                }
            }
            Stmt::Labeled { body, .. } => self.stmt(body, scope, loop_depth, false),
            Stmt::Try {
                body,
                catch,
                finally,
                ..
            } => {
                self.stmts(body, scope, loop_depth, false);
                if let Some(c) = catch {
                    let mut body = c.body.as_slice();
                    // The declaration of the parameter: a `var` of its name can
                    // only stand in the rest of the body.
                    if let [
                        Stmt::Let {
                            id,
                            name,
                            init: Some(Expr::LocalGet(caught)),
                            ..
                        },
                        rest @ ..,
                    ] = body
                    {
                        if c.param.as_ref().is_some_and(|(param, _)| param == caught) {
                            self.declare(*id, name, scope, true);
                            body = rest;
                        }
                    }
                    self.stmts(body, scope, loop_depth, false);
                }
                if let Some(fin) = finally {
                    self.stmts(fin, scope, loop_depth, false);
                }
            }
            Stmt::Switch {
                discriminant,
                cases,
                ..
            } => {
                self.expr(discriminant, scope, loop_depth);
                let outer = self.skippable.len();
                for case in cases {
                    if let Some(t) = &case.test {
                        self.expr(t, scope, loop_depth);
                    }
                    // A `var` has its value from the start of the function.
                    let declared = case.body.iter().filter_map(|s| match s {
                        Stmt::Let { id, .. } if !self.census.sites.contains_key(id) => Some(*id),
                        _ => None,
                    });
                    let declared: Vec<LocalId> = declared.collect();
                    self.stmts(&case.body, scope, loop_depth, false);
                    self.skippable.extend(declared);
                }
                self.skippable.truncate(outer);
            }
            Stmt::Return(None, _)
            | Stmt::Break
            | Stmt::Continue
            | Stmt::LabeledBreak(_)
            | Stmt::LabeledContinue(_)
            | Stmt::PreallocateBoxes(_)
            | Stmt::PreallocateTdzBoxes(_)
            | Stmt::ReleaseBoxes(_) => {}
        }
    }

    pub(super) fn expr(&mut self, expr: &Expr, scope: u32, loop_depth: u32) {
        match expr {
            Expr::Closure { params, body, .. } => {
                let inner = self.open_scope();
                self.params(params, inner);
                self.stmts(body, inner, 0, true);
                return;
            }
            Expr::RegisterClassCaptures { captures, .. }
            | Expr::ClassExprFresh {
                captured_args: captures,
                ..
            } => {
                for capture in captures {
                    if let Expr::LocalGet(id) = capture {
                        self.captured.insert(*id);
                        if self.skippable.contains(id) {
                            self.census.late_declared.insert(*id);
                        }
                    }
                }
            }
            Expr::New { class_name, .. } if self.constructed.contains(class_name) => {
                self.captured.extend(forwarded_captures(expr))
            }
            _ => {}
        }
        walk_expr_children(expr, &mut |e| self.expr(e, scope, loop_depth));
    }
}
