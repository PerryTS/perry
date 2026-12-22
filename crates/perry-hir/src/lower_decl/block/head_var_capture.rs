//! Which `var` bindings declared in a loop head (`for (var i = ..; ..)`,
//! `for (var v of ..)`, `for (var k in ..)`, destructuring heads) a closure can
//! capture BEFORE the head writes them again.
//!
//! A `var` is one binding of its function. A closure that captures it must see
//! every later write, so such a binding lives in one cell made at function
//! entry (`PreallocateBoxes`), as the binding of a `var` statement captured by
//! a closure already does. A loop head writes its binding each time the loop
//! runs it. A closure needs the cell exactly when one of those writes can run
//! after the closure was created; otherwise its snapshot is the final value.
//!
//! In a function body (no `goto`), control reaches a loop statement `L` again
//! after a point `p` only if `p` comes before the end of `L` in source order
//! (before `L`, in its head, or in its body: the back edge), or `p` is inside a
//! loop that also contains `L` (that loop's back edge). Every other edge goes
//! forward: `break`, a labeled `continue` (to a loop containing both), a
//! `switch` fall-through, a thrown exception (to a `catch` / `finally` after
//! the `try` block), a generator or async resume (it continues where it
//! stopped). A function declaration is created at entry, before every write.
//! Another call of the function makes another binding, so it never counts.
//!
//! So a head `var` named `n` gets the cell when a closure that reads `n` (or
//! holds a direct `eval`) is a function declaration, is created before the end
//! of the head's loop, or is created inside a loop that contains that loop.
//! The position of a closure is the start of the innermost simple statement,
//! or loop, branch or switch expression, that holds it. The scan is name-based
//! like `closure_ident_scan`: it can only give more cells, never fewer.

use std::collections::HashSet;
use swc_common::Spanned;
use swc_ecma_ast as ast;

use super::closure_ident_scan::{cic_expr, cic_pat, cic_stmt, reads_class};

type Span = (u32, u32);

struct Capture {
    /// Created at function entry (a function declaration).
    hoisted: bool,
    lo: u32,
    /// The loops of this function that contain the closure.
    loops: Vec<Span>,
    names: HashSet<String>,
}

#[derive(Default)]
struct Scan {
    loops: Vec<Span>,
    captures: Vec<Capture>,
    /// Each loop with a `var` head and the names that head binds.
    heads: Vec<(Span, Vec<String>)>,
}

impl Scan {
    fn capture(&mut self, lo: u32, hoisted: bool, names: HashSet<String>) {
        if !names.is_empty() {
            self.captures.push(Capture {
                hoisted,
                lo,
                loops: self.loops.clone(),
                names,
            });
        }
    }

    fn expr(&mut self, e: &ast::Expr) {
        let mut names = HashSet::new();
        cic_expr(e, false, &mut names);
        self.capture(e.span().lo.0, false, names);
    }

    fn leaf(&mut self, s: &ast::Stmt) {
        let mut names = HashSet::new();
        cic_stmt(s, false, &mut names);
        self.capture(s.span().lo.0, false, names);
    }

    fn var_head(&mut self, span: Span, decl: &ast::VarDecl) {
        if decl.kind == ast::VarDeclKind::Var {
            let mut names = Vec::new();
            for d in &decl.decls {
                pat_names(&d.name, &mut names);
            }
            self.heads.push((span, names));
        }
        // Initializers and pattern defaults run in the head, inside the loop.
        for d in &decl.decls {
            if let Some(init) = &d.init {
                self.expr(init);
            }
            let mut names = HashSet::new();
            cic_pat(&d.name, &mut names);
            self.capture(d.span.lo.0, false, names);
        }
    }

    fn stmts(&mut self, stmts: &[ast::Stmt]) {
        for s in stmts {
            self.stmt(s);
        }
    }

    fn stmt(&mut self, s: &ast::Stmt) {
        use ast::Stmt::*;
        let span = (s.span().lo.0, s.span().hi.0);
        match s {
            Block(b) => self.stmts(&b.stmts),
            If(i) => {
                self.expr(&i.test);
                self.stmt(&i.cons);
                if let Some(a) = &i.alt {
                    self.stmt(a);
                }
            }
            Labeled(l) => self.stmt(&l.body),
            With(w) => {
                self.expr(&w.obj);
                self.stmt(&w.body);
            }
            Try(t) => {
                self.stmts(&t.block.stmts);
                if let Some(h) = &t.handler {
                    self.stmts(&h.body.stmts);
                }
                if let Some(f) = &t.finalizer {
                    self.stmts(&f.stmts);
                }
            }
            Switch(sw) => {
                self.expr(&sw.discriminant);
                for c in &sw.cases {
                    if let Some(t) = &c.test {
                        self.expr(t);
                    }
                    self.stmts(&c.cons);
                }
            }
            While(w) => {
                self.loops.push(span);
                self.expr(&w.test);
                self.stmt(&w.body);
                self.loops.pop();
            }
            DoWhile(w) => {
                self.loops.push(span);
                self.stmt(&w.body);
                self.expr(&w.test);
                self.loops.pop();
            }
            For(f) => {
                self.loops.push(span);
                match &f.init {
                    Some(ast::VarDeclOrExpr::VarDecl(d)) => self.var_head(span, d),
                    Some(ast::VarDeclOrExpr::Expr(e)) => self.expr(e),
                    None => {}
                }
                if let Some(t) = &f.test {
                    self.expr(t);
                }
                if let Some(u) = &f.update {
                    self.expr(u);
                }
                self.stmt(&f.body);
                self.loops.pop();
            }
            ForIn(f) => self.for_in_of(span, &f.left, &f.right, &f.body),
            ForOf(f) => self.for_in_of(span, &f.left, &f.right, &f.body),
            // A hoisted function declaration: what it reads, its own
            // declarations excluded (the shadowing rule of `cic_stmt`).
            Decl(ast::Decl::Fn(_)) => {
                let mut names = HashSet::new();
                cic_stmt(s, false, &mut names);
                self.capture(span.0, true, names);
            }
            _ => self.leaf(s),
        }
    }

    fn for_in_of(&mut self, span: Span, left: &ast::ForHead, right: &ast::Expr, body: &ast::Stmt) {
        self.loops.push(span);
        match left {
            ast::ForHead::VarDecl(d) => self.var_head(span, d),
            ast::ForHead::Pat(p) => {
                let mut names = HashSet::new();
                cic_pat(p, &mut names);
                self.capture(span.0, false, names);
            }
            _ => {}
        }
        self.expr(right);
        self.stmt(body);
        self.loops.pop();
    }
}

fn pat_names(p: &ast::Pat, out: &mut Vec<String>) {
    match p {
        ast::Pat::Ident(i) => out.push(i.id.sym.to_string()),
        ast::Pat::Array(a) => a.elems.iter().flatten().for_each(|e| pat_names(e, out)),
        ast::Pat::Object(o) => {
            for prop in &o.props {
                match prop {
                    ast::ObjectPatProp::KeyValue(kv) => pat_names(&kv.value, out),
                    ast::ObjectPatProp::Assign(a) => out.push(a.key.sym.to_string()),
                    ast::ObjectPatProp::Rest(r) => pat_names(&r.arg, out),
                }
            }
        }
        ast::Pat::Assign(a) => pat_names(&a.left, out),
        ast::Pat::Rest(r) => pat_names(&r.arg, out),
        _ => {}
    }
}

/// The names of the loop-head `var` bindings of the function body `stmts` that
/// a closure can capture before the head writes them again (module docs).
pub(super) fn head_vars_written_after_capture(stmts: &[ast::Stmt]) -> HashSet<String> {
    let mut scan = Scan::default();
    scan.stmts(stmts);
    let mut out = HashSet::new();
    for ((lo, hi), names) in &scan.heads {
        for name in names {
            if out.contains(name) {
                continue;
            }
            let reached = scan.captures.iter().any(|c| {
                reads_class(&c.names, name)
                    && (c.hoisted
                        || c.lo < *hi
                        || c.loops.iter().any(|(elo, ehi)| elo <= lo && hi <= ehi))
            });
            if reached {
                out.insert(name.clone());
            }
        }
    }
    out
}
