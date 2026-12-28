//! R-EXPORTS-KEY. A bundler helper shares its exports literal template
//! across callbacks. A read gets its module identity from its receiver's
//! unique definition, never from that template or the key alone.
//!
//! Under P-CALLS every entry into a callback is a direct call in module
//! init or in another callback of the same helper. A partial result can
//! therefore reach the receiver only through a cycle back to the caller
//! (G), or a throw caught by a once body (T). Once those are excluded,
//! every top-level store before the first possible return (S) has run.
//! The solve checks that the store succeeds and the key survives.

mod capture;
use perry_hir::walker::walk_expr_children;
use perry_hir::{Expr, LogicalOp, Module, Stmt};

use crate::pts::{FxHashMap, FxHashSet};

use super::once::{Once, Refs};
use perry_hir::tdz_check::{for_each_module_stmt_list, for_each_stmt_shallow, for_each_stmts_expr};

/// The ties of one module.
#[derive(Default)]
pub(crate) struct ModuleExports {
    /// Tie locals: `L` -> index into `keys`.
    locals: FxHashMap<u32, usize>,
    cells: FxHashMap<u32, usize>,
    /// Inline ties `require_x().K`: the call expression (by address, as
    /// `Gen::lit_births`) -> index into `keys`.
    calls: FxHashMap<usize, usize>,
    /// S(C_x) per tied callback.
    keys: Vec<FxHashSet<String>>,
    /// Empty literal sites of matched helpers, by expression as in `Gen::lit_births`.
    pub literals: FxHashSet<usize>,
}

impl ModuleExports {
    /// Does the read of `key` on `object` find `key` present?
    pub(crate) fn tied(&self, object: &Expr, key: &str) -> bool {
        let i = match object {
            Expr::LocalGet(l) => self.locals.get(l),
            Expr::IndexGet { .. } => capture::cell_read(object).and_then(|id| self.cells.get(&id)),
            Expr::Call { .. } => self.calls.get(&(object as *const Expr as usize)),
            _ => None,
        };
        i.is_some_and(|&i| self.keys[i].contains(key))
    }
}

/// A require call `require_x()` in the body of once body `body`.
struct Site {
    req: u32,
    body: u32,
    in_try: bool,
    at: usize,
}

/// The body id of `<init>` in `G_top`.
const INIT: u32 = u32::MAX;

fn addr(e: &Expr) -> usize {
    e as *const Expr as usize
}

fn receiver(e: &Expr) -> &Expr {
    if let Expr::NativeMethodCall {
        module,
        method,
        object: None,
        args,
        ..
    } = e
    {
        if module == "__perry_runtime" && method == "requireObjectCoercible" {
            if let Some(first) = args.first() {
                return first;
            }
        }
    }
    e
}

pub(super) fn module_exports(
    module: &Module,
    once: &FxHashMap<u32, Once>,
    refs: &Refs,
    wrappers: &FxHashMap<u32, usize>,
    guard: bool,
) -> ModuleExports {
    let mut out = ModuleExports::default();
    if wrappers.is_empty() || !once.values().any(|o| *o == Once::AtMost) {
        return out;
    }
    let mut scoped_eval = false;
    perry_hir::tdz_check::for_each_module_expr(module, &mut |e| {
        scoped_eval |= matches!(e, Expr::ExternFuncRef { name, .. } if name == "js_eval_in_scope");
    });
    if scoped_eval {
        return out;
    }
    let mut shapes = crate::ctor_phase::plain_shapes(&module.classes);
    for class in &module.classes {
        if !class.is_literal_shape() {
            shapes.remove(&class.name);
        }
    }
    let mut helpers = FxHashMap::default();
    let exported_names: FxHashSet<_> = module
        .exports
        .iter()
        .filter_map(|x| match x {
            perry_hir::Export::Named { local, .. } => Some(local.as_str()),
            _ => None,
        })
        .collect();
    let mut exported = FxHashSet::default();
    let mut defs = FxHashMap::default();
    let mut ambiguous = FxHashSet::default();
    // A hoisted declaration may appear twice, first with undefined.
    // Count only nontrivial definitions, including assignment-form hoists.
    let mut define = |id: u32, e: &Expr, assignment: bool| {
        if refs.opaque.contains(&id)
            || refs.writes.get(&id).copied().unwrap_or(0) != u32::from(assignment)
            || defs.insert(id, addr(receiver(e))).is_some()
        {
            ambiguous.insert(id);
        }
    };
    for_each_module_stmt_list(module, &mut |list| {
        for s in list {
            let mut s = s;
            while let Stmt::Labeled { body, .. } = s {
                s = body;
            }
            if let Stmt::For { init: Some(i), .. } = s {
                s = i;
            }
            let Stmt::Let { id, name, init, .. } = s else {
                continue;
            };
            if exported_names.contains(name.as_str()) {
                exported.insert(*id);
            }
            let Some(e) = init else { continue };
            if wrappers.contains_key(id) {
                if let Some((at, g, lit)) = exports_wrapper(e, refs, &shapes) {
                    if wrappers[id] == at {
                        helpers.insert(*id, (at, g, lit));
                    }
                }
            }
            if !matches!(e, Expr::Undefined) {
                define(*id, e, false);
            }
        }
    });
    if helpers.is_empty() {
        return out;
    }
    let mut calls = FxHashMap::default();
    for_each_stmts_expr(&module.init, &mut |e| match e {
        Expr::LocalSet(id, v) if refs.lets.contains_key(id) => define(*id, v, true),
        Expr::Call { .. } => {
            calls.insert(addr(e), e);
        }
        _ => {}
    });
    defs.retain(|id, _| !ambiguous.contains(id));
    // The guard parameter must start empty. A supplied module object
    // could bypass the callback on the first invocation.
    let mut reqs = FxHashMap::default();
    for (&id, ptr) in &defs {
        let Some(Expr::Call { callee, args, .. }) = calls.get(ptr).copied() else {
            continue;
        };
        let Expr::LocalGet(w) = callee.as_ref() else {
            continue;
        };
        let Some(&(at, g, lit)) = helpers.get(w) else {
            continue;
        };
        if g.is_some_and(|i| args.get(i).is_some_and(|v| !matches!(v, Expr::Undefined))) {
            continue;
        }
        if let Some(c @ Expr::Closure { func_id, .. }) = args.get(at) {
            if once.get(func_id) == Some(&Once::AtMost) {
                reqs.insert(id, (*w, c));
                out.literals.insert(lit);
            }
        }
    }
    if reqs.is_empty() {
        return out;
    }
    // The once bodies of `G_top` and the require calls in each.
    let mut sites: Vec<Site> = Vec::new();
    let mut good: FxHashMap<u32, u32> = FxHashMap::default();
    let mut bodies = vec![(INIT, None, &module.init[..])];
    for (w, c) in reqs.values() {
        if let Expr::Closure { func_id, body, .. } = c {
            bodies.push((*func_id, Some(*w), &body[..]));
        }
    }
    for &(b, helper, stmts) in &bodies {
        walk_body(stmts, false, &mut |e, in_try| {
            if let Expr::Call { callee, args, .. } = e {
                if let (Expr::LocalGet(r), true) = (callee.as_ref(), args.is_empty()) {
                    if reqs
                        .get(r)
                        .is_some_and(|(w, _)| helper.is_none_or(|h| h == *w))
                    {
                        *good.entry(*r).or_default() += 1;
                        sites.push(Site {
                            req: *r,
                            body: b,
                            in_try,
                            at: e as *const Expr as usize,
                        });
                    }
                }
            }
        });
    }
    // P-CALLS and (T), per helper.
    let mut off: FxHashSet<u32> = FxHashSet::default();
    for (r, (w, _)) in &reqs {
        if exported.contains(r)
            || refs.reads.get(r).copied().unwrap_or(0) != good.get(r).copied().unwrap_or(0)
        {
            off.insert(*w);
        }
    }
    for s in &sites {
        if s.in_try {
            off.insert(reqs[&s.req].0);
        }
    }
    // `G_top`: body -> the callbacks its require calls start.
    let cb_of = |r: u32| match reqs[&r].1 {
        Expr::Closure { func_id, .. } => *func_id,
        _ => unreachable!(),
    };
    let mut edges: FxHashMap<u32, Vec<u32>> = FxHashMap::default();
    for s in &sites {
        edges.entry(s.body).or_default().push(cb_of(s.req));
    }
    let reaches = |from: u32, to: u32| {
        let mut seen: FxHashSet<u32> = FxHashSet::default();
        let mut work = vec![from];
        while let Some(b) = work.pop() {
            if b == to {
                return true;
            }
            if seen.insert(b) {
                work.extend(edges.get(&b).into_iter().flatten().copied());
            }
        }
        false
    };
    // S(C) per callback, and the sites that tie.
    let mut key_index: FxHashMap<u32, usize> = FxHashMap::default();
    let mut site_tie: FxHashMap<usize, usize> = FxHashMap::default();
    for s in &sites {
        let (w, c) = reqs[&s.req];
        if off.contains(&w) {
            continue;
        }
        let x = cb_of(s.req);
        if guard && (s.body == x || reaches(x, s.body)) {
            continue;
        }
        let i = match key_index.get(&x) {
            Some(&i) => i,
            None => {
                let keys = stored_keys(c, &refs);
                out.keys.push(keys);
                let i = out.keys.len() - 1;
                key_index.insert(x, i);
                i
            }
        };
        site_tie.insert(s.at, i);
    }
    for (id, ptr) in defs {
        if let Some(&i) = site_tie.get(&ptr) {
            out.locals.insert(id, i);
        }
    }
    out.calls = site_tie;
    capture::captures(module, refs, &mut out);
    out
}

/// The callback position, optional guard parameter position and exports
/// literal site of an ONCE wrapper.
fn exports_wrapper(
    w: &Expr,
    refs: &Refs,
    shapes: &std::collections::BTreeMap<String, Vec<String>>,
) -> Option<(usize, Option<usize>, usize)> {
    let Expr::Closure {
        params,
        body,
        is_async: false,
        is_generator: false,
        ..
    } = w
    else {
        return None;
    };
    if params
        .iter()
        .any(|p| p.default.is_some() || p.is_rest || p.arguments_object.is_some())
    {
        return None;
    }
    let (local, inner) = match body.as_slice() {
        [Stmt::Return(Some(inner), _)] => (None, inner),
        [
            Stmt::Let {
                id,
                init: None | Some(Expr::Undefined),
                ..
            },
            Stmt::Return(Some(inner), _),
        ] => (Some(*id), inner),
        _ => return None,
    };
    let Expr::Closure {
        params: ip,
        body: ib,
        is_async: false,
        is_generator: false,
        ..
    } = inner
    else {
        return None;
    };
    let ([], [Stmt::Return(Some(Expr::Sequence(seq)), _)]) = (ip.as_slice(), ib.as_slice()) else {
        return None;
    };
    let [
        Expr::Logical {
            op: LogicalOp::Or,
            left,
            right,
            ..
        },
        Expr::PropertyGet {
            object: ret,
            property: ret_key,
            ..
        },
    ] = seq.as_slice()
    else {
        return None;
    };
    let Expr::LocalGet(g) = left.as_ref() else {
        return None;
    };
    // bun: `cb(..)`; rolldown: `(cb(..), cb = null)`.
    let call = match right.as_ref() {
        c @ Expr::Call { .. } => c,
        Expr::Sequence(es) => match es.as_slice() {
            [c @ Expr::Call { .. }, Expr::LocalSet(n, v)] if matches!(v.as_ref(), Expr::Null) => {
                let Expr::Call { callee, .. } = c else {
                    return None;
                };
                if !matches!(callee.as_ref(), Expr::LocalGet(cb) if cb == n) {
                    return None;
                }
                c
            }
            _ => return None,
        },
        _ => return None,
    };
    let Expr::Call { callee, args, .. } = call else {
        return None;
    };
    let Expr::LocalGet(cb) = callee.as_ref() else {
        return None;
    };
    let at = params.iter().position(|p| p.id == *cb)?;
    let guard = params.iter().position(|p| p.id == *g);
    if (guard.is_none() && local != Some(*g)) || g == cb {
        return None;
    }

    let (first, rest) = args.split_first()?;
    if !matches!(rest, [Expr::LocalGet(m)] if m==g) {
        return None;
    }
    let Expr::PropertyGet {
        object: set,
        property,
        ..
    } = first
    else {
        return None;
    };
    let Expr::LocalSet(g2, lit) = set.as_ref() else {
        return None;
    };
    if g2 != g
        || property != "exports"
        || !matches!(ret.as_ref(), Expr::LocalGet(r) if r == g)
        || ret_key != "exports"
        || refs.writes.get(g).copied() != Some(1)
    {
        return None;
    }
    if let Expr::Object(fields) = lit.as_ref() {
        let [(k, e @ Expr::Object(keys))] = fields.as_slice() else {
            return None;
        };
        return (k == "exports" && keys.is_empty()).then_some((at, guard, addr(e)));
    }
    let Expr::New {
        class_name: outer,
        args: oargs,
        ..
    } = lit.as_ref()
    else {
        return None;
    };
    let [
        Expr::New {
            class_name: inner_shape,
            args: eargs,
            ..
        },
    ] = oargs.as_slice()
    else {
        return None;
    };
    let shape_is = |name: &str, keys: &[&str]| {
        shapes
            .get(name)
            .is_some_and(|k| k.iter().map(String::as_str).eq(keys.iter().copied()))
    };
    (eargs.is_empty() && shape_is(outer, &["exports"]) && shape_is(inner_shape, &[])).then_some((
        at,
        guard,
        addr(&oargs[0]),
    ))
}

/// S(C): the keys callback `c` stores on its first parameter at its own top
/// level before any `return`.
fn stored_keys(c: &Expr, refs: &Refs) -> FxHashSet<String> {
    let mut out = FxHashSet::default();
    let Expr::Closure { params, body, .. } = c else {
        return out;
    };
    let Some(p0) = params.first() else {
        return out;
    };
    // The parameter is the exports object for the whole body: never
    // written, no `arguments` object (a mapped one aliases it), and the
    // `module` parameter (whose `exports` may be replaced) never read.
    if params
        .iter()
        .any(|p| p.arguments_object.is_some() || p.is_rest || p.default.is_some())
        || refs.opaque.contains(&p0.id)
        || refs.lets.contains_key(&p0.id)
        || refs.writes.get(&p0.id).copied().unwrap_or(0) != 0
        || params
            .get(1)
            .is_some_and(|m| refs.reads.get(&m.id).copied().unwrap_or(0) != 0)
    {
        return out;
    }
    let exports = p0.id;
    for s in body {
        let mut returns = false;
        for_each_stmt_shallow(std::slice::from_ref(s), &mut |stmt| {
            returns |= matches!(stmt, Stmt::Return(..))
        });
        if returns {
            break;
        }
        if let Stmt::Expr(e) = s {
            collect_stores(e, exports, &mut out);
        }
    }
    out
}

/// The keys an expression statement surely stores on `p` when it completes:
/// `p.K = v` (and the stores in `v`'s spine).
fn collect_stores(e: &Expr, p: u32, out: &mut FxHashSet<String>) {
    match e {
        Expr::PropertySet {
            object,
            property,
            value,
            ..
        } if matches!(object.as_ref(), Expr::LocalGet(o) if *o == p) => {
            if property != "__proto__" {
                out.insert(property.clone());
            }
            collect_stores(value, p, out);
        }
        Expr::PutValueSet {
            target,
            key,
            value,
            receiver,
            ..
        } if matches!(target.as_ref(), Expr::LocalGet(o) if *o == p)
            && matches!(receiver.as_ref(), Expr::LocalGet(o) if *o == p) =>
        {
            if let Expr::String(k) = key.as_ref() {
                if k != "__proto__" {
                    out.insert(k.clone());
                }
            }
            collect_stores(value, p, out);
        }
        _ => {}
    }
}

/// Every expression of a body that runs while the body runs (not inside a
/// nested closure), with whether it lies inside a `try` statement.
fn walk_body<'a>(stmts: &'a [Stmt], in_try: bool, f: &mut dyn FnMut(&'a Expr, bool)) {
    for s in stmts {
        walk_stmt(s, in_try, f);
    }
}

fn walk_stmt<'a>(s: &'a Stmt, in_try: bool, f: &mut dyn FnMut(&'a Expr, bool)) {
    match s {
        Stmt::Let { init: Some(e), .. }
        | Stmt::Expr(e)
        | Stmt::Throw(e)
        | Stmt::Return(Some(e), _) => walk_expr(e, in_try, f),
        Stmt::If {
            condition,
            then_branch,
            else_branch,
        } => {
            walk_expr(condition, in_try, f);
            walk_body(then_branch, in_try, f);
            if let Some(e) = else_branch {
                walk_body(e, in_try, f);
            }
        }
        Stmt::While { condition, body } | Stmt::DoWhile { body, condition } => {
            walk_expr(condition, in_try, f);
            walk_body(body, in_try, f);
        }
        Stmt::For {
            init,
            condition,
            update,
            body,
        } => {
            if let Some(i) = init {
                walk_stmt(i, in_try, f);
            }
            if let Some(c) = condition {
                walk_expr(c, in_try, f);
            }
            if let Some(u) = update {
                walk_expr(u, in_try, f);
            }
            walk_body(body, in_try, f);
        }
        Stmt::Labeled { body, .. } => walk_stmt(body, in_try, f),
        Stmt::Try {
            body,
            catch,
            finally,
            ..
        } => {
            walk_body(body, true, f);
            if let Some(c) = catch {
                walk_body(&c.body, true, f);
            }
            if let Some(fin) = finally {
                walk_body(fin, true, f);
            }
        }
        Stmt::Switch {
            discriminant,
            cases,
            ..
        } => {
            walk_expr(discriminant, in_try, f);
            for c in cases {
                if let Some(t) = &c.test {
                    walk_expr(t, in_try, f);
                }
                walk_body(&c.body, in_try, f);
            }
        }
        _ => {}
    }
}

fn walk_expr<'a>(e: &'a Expr, in_try: bool, f: &mut dyn FnMut(&'a Expr, bool)) {
    f(e, in_try);
    // A closure's body and parameter defaults run when it is called.
    if matches!(e, Expr::Closure { .. } | Expr::ClassExprFresh { .. }) {
        return;
    }
    walk_expr_children(e, &mut |c| walk_expr(c, in_try, f));
}
