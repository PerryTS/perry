//! P2: one representation-typed
//! signature per function, and the call sites that use it.
//!
//! `Signature` is a per-function view of the one representation fact
//! (`bindings::rep_of` over the audited NUM declarations, REVIEW-p3 R2):
//!
//! - `params[i]`: `rep_of` of parameter i's entry node (its local: for a
//!   defaulted parameter the post-default value, `params_inner`), the very
//!   `BindingFacts::rep` P1 gives that local (instance copies flow into it);
//! - `ret`: `rep_of` of the result node joined over the copies (implicit
//!   `undefined` completion is in it, so such a function is Boxed);
//! - `this_class`: the one class every copy's `this` holds, when it holds
//!   nothing else (E2): only then may a typed body assume that layout.
//!
//! `typed_calls` are the call sites a typed entry serves (§2, E3): at every
//! copy of the caller the callee is exactly one body F (a direct call whose
//! callee node holds only F's function tokens, or a method call whose verdict
//! is T0 with `target_fns == [F]`), the call does not spread, and its offset
//! is not 0.
//!
//! E3 (CWN 11-09): the HIR calls gen walks under one key are copies of one
//! source call when they share its span (`offset..end`): the body walked
//! twice (a for…of's counted and IteratorRecord arms), or a callee the
//! inliner copied into several callers. The site is joined over them: every
//! copy must resolve to F, and every copy's arguments must hold F's
//! signature (`refusal`). Calls of different spans under one key are distinct
//! calls and refuse.

use crate::bindings::{Enc, ModuleBindings, Rep};
use crate::derive::{SiteFacts, Verdict};
use crate::r#gen::Gen;
use crate::model::{NodeId, TOP, TokKind};
use crate::owner_writes::OwnerWrites;

/// One call site as gen walks it (`Gen::call_sites_at`).
#[derive(Clone, Debug)]
pub(crate) struct CallSiteRec {
    pub module: u32,
    pub offset: u32,
    /// The end of the span the key names (a method call's member, else the
    /// call): with `offset`, the source call this HIR call is a copy of.
    pub end: u32,
    /// The argument nodes of this copy.
    pub args: Vec<NodeId>,
    pub spread: bool,
    /// A direct call's callee node; `None` for a method call.
    pub callee: Option<NodeId>,
    /// The solver's call (`Model::calls`) this copy made.
    pub call: crate::model::CallId,
}

/// A function's typed signature (module docs).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Signature {
    pub params: Vec<Rep>,
    /// Each parameter's int interval, from the same entry node (T1).
    pub ranges: Vec<Option<(i64, i64)>>,
    pub ret: Rep,
    /// The class id of the one class `this` holds (E2).
    pub this_class: Option<u32>,
    /// Check mode (VFZERO1): per parameter, its I32 binding is tolerated
    /// (`BindingFacts::zero_tol`: it may hold a `-0` no use observes), so
    /// the slot witness admits `-0` there; empty in a normal build.
    pub zero_tol: Vec<bool>,
    /// Check mode: the I32 result is tolerated (the body's or an
    /// instance's result node).
    pub ret_zero_tol: bool,
}

impl Signature {
    /// A signature that changes nothing: every slot's encoding is Boxed
    /// (an `Arr` slot holds the Boxed word, DESIGN-p4l1 §4.4) and there is
    /// no layout.
    pub fn is_boxed(&self) -> bool {
        self.ret.encoding() == Enc::Boxed
            && self.this_class.is_none()
            && self.params.iter().all(|r| r.encoding() == Enc::Boxed)
    }

    /// A parameter or the result is a value record.
    pub fn has_record(&self) -> bool {
        self.params
            .iter()
            .chain(std::iter::once(&self.ret))
            .any(|r| matches!(r, Rep::Record(_)))
    }
}

/// `PERRY_FACTS_TYPED_SIGNATURES=0` exports no signature and no typed call.
pub fn enabled() -> bool {
    perry_hir::fact_flags::switch_on("PERRY_FACTS_TYPED_SIGNATURES")
}

fn is_literal(e: &perry_hir::Expr) -> bool {
    use perry_hir::Expr;
    matches!(
        e,
        Expr::Number(_) | Expr::Integer(_) | Expr::Bool(_) | Expr::Null | Expr::String(_)
    )
}

/// The HIR body of `(module, func_id)`.
fn hir_fn<'a>(g: &'a Gen<'_>, mi: u32, id: u32) -> Option<&'a perry_hir::Function> {
    let (_, m) = g.modules.get(mi as usize)?;
    m.classes
        .iter()
        .flat_map(|c| c.methods.iter().chain(c.static_methods.iter()))
        .chain(m.functions.iter())
        .find(|f| f.id == id)
}

/// A body a signature types: a function or class method, or a closure
/// (R-CLOSURE-SIG: a closure's parameters and result have the same facts a
/// function's have, so it gets the same signature).
#[derive(Clone, Copy)]
struct SigBody<'a> {
    params: &'a [perry_hir::Param],
    body: &'a [perry_hir::Stmt],
    is_async: bool,
    is_generator: bool,
    closure: bool,
}

impl<'a> SigBody<'a> {
    fn of_fn(f: &'a perry_hir::Function) -> Self {
        SigBody {
            params: &f.params,
            body: &f.body,
            is_async: f.is_async,
            is_generator: f.is_generator,
            closure: false,
        }
    }
}

/// The body of `(module, func_id)`: a function or method, else the closure
/// the module emits under that id.
fn sig_body<'a>(g: &'a Gen<'_>, mi: u32, id: u32) -> Option<SigBody<'a>> {
    if let Some(f) = hir_fn(g, mi, id) {
        return Some(SigBody::of_fn(f));
    }
    match g.emitted_closure(mi, id)? {
        perry_hir::Expr::Closure {
            params,
            body,
            is_async,
            is_generator,
            ..
        } => Some(SigBody {
            params,
            body,
            is_async: *is_async,
            is_generator: *is_generator,
            closure: true,
        }),
        _ => None,
    }
}

/// Whether `f` may get a typed signature at all (§1 exclusions). Direct
/// `eval` needs no rule here: it writes the caller's locals as ⊤, so their
/// parameters are Boxed (REVIEW-p2, checked).
fn excluded(f: SigBody<'_>) -> bool {
    // A generator the transform lowered no longer says `is_generator`; its
    // body returns the generator object it links to the function's
    // `prototype`.
    let lowered_generator = f.body.iter().any(|s| {
        matches!(
            s,
            perry_hir::Stmt::Return(Some(perry_hir::Expr::LinkGeneratorPrototype { .. }), _)
        )
    });
    f.is_async
        || f.is_generator
        || lowered_generator
        || f.params
            .iter()
            .any(|p| p.is_rest || p.arguments_object.is_some())
}

/// Fill `ModuleBindings::signatures` and `ModuleBindings::typed_calls`.
/// `sabotage`: the negative controls `signature` / `signature-escape` claim
/// I32 for every F64 parameter of a function with a typed call;
/// `signature-range` claims `[0, 127]` for a negative I32 interval.
pub(crate) fn collect(
    g: &Gen<'_>,
    sites: &[SiteFacts],
    bindings: &mut [ModuleBindings],
    sabotage: Option<&str>,
    mut probe: Option<&mut Vec<String>>,
) {
    let m = &g.m;
    if m.aborted {
        return;
    }
    let all = |n: NodeId| -> Vec<NodeId> {
        std::iter::once(n)
            .chain(g.copies.of(n).iter().copied())
            .collect()
    };
    // A node the solve did not create (`NO_NODE`, a unit's missing
    // interface term) is no fact: Boxed.
    let live = |n: NodeId| (n as usize) < m.nodes.len();
    let w = &OwnerWrites::new(m);
    let rep1 = |n: NodeId| -> Rep {
        if live(n) {
            crate::bindings::rep_of_node(g, w, n)
        } else {
            Rep::Boxed
        }
    };
    let rep_at = |n: NodeId| -> Rep {
        all(n)
            .into_iter()
            .map(rep1)
            .reduce(Rep::join)
            .unwrap_or(Rep::Boxed)
    };
    let binding_nodes = crate::bindings::BindingNodes::new(m);
    let insts_of = InstsOf::new(m);
    // The function token's body index of every function.
    let mut sigs: std::collections::BTreeMap<(u32, u32), Signature> = Default::default();
    // Each typed body's literal defaults (§4.1): the caller applies them.
    let mut defaults: std::collections::HashMap<(u32, u32), Vec<Option<f64>>> = Default::default();
    for (fx, f) in m.funcs.iter().enumerate() {
        if f.func_id == u32::MAX {
            continue;
        }
        if m.derive_over() {
            return;
        }
        let Some(hir) = sig_body(g, f.module, f.func_id) else {
            continue;
        };
        if excluded(hir) || f.has_arguments {
            continue;
        }
        let mut params = Vec::with_capacity(hir.params.len());
        let mut ranges = Vec::with_capacity(hir.params.len());
        let mut zero_tol = Vec::new();
        // E1: a literal default is applied outside the body only when no
        // earlier parameter has a non-literal default.
        let mut earlier_nonliteral = false;
        for p in hir.params {
            // The parameter local's own fact, exactly P1's
            // `BindingFacts`: the binding over its nodes
            // (`BindingNodes`). The callers' arguments flow into the shared
            // node; a literal the body assigns to the parameter is in the
            // instance copies only.
            let local = g.mods[f.module as usize]
                .locals
                .get(&p.id)
                .copied()
                .filter(|&n| live(n))
                .map(|n| crate::bindings::facts_of_binding(g, w, &binding_nodes, n));
            let rep = match &p.default {
                Some(d) if !is_literal(d) || earlier_nonliteral => {
                    earlier_nonliteral |= !is_literal(d);
                    Rep::Boxed
                }
                // A Number parameter is an integer exactly when its web is
                // (`int_webs`): the body and its typed entry share one answer.
                _ => match local.as_ref().map_or(Rep::Boxed, |b| b.rep) {
                    own @ (Rep::F64 | Rep::I32) => bindings
                        .get(f.module as usize)
                        .and_then(|mb| mb.locals.iter().find(|(id, _)| *id == p.id))
                        .map(|(_, b)| b.rep)
                        // An I64 member arrives as its double (the body
                        // converts it once at entry).
                        .map(|r| if r == Rep::I64 { Rep::F64 } else { r })
                        .filter(|r| matches!(r, Rep::F64 | Rep::I32))
                        .unwrap_or(own),
                    own => own,
                },
            };
            ranges.push(match (rep, &local) {
                (Rep::I32, Some(b)) => b.int_range,
                _ => None,
            });
            if m.zs_record {
                zero_tol.push(matches!((rep, &local), (Rep::I32, Some(b)) if b.zero_tol));
            }
            params.push(rep);
        }
        // VR-3b: a Record slot exists only with record
        // signatures on, and only in a function's signature (a closure's
        // calls pass no record).
        if !m.record_signatures || hir.closure {
            for p in &mut params {
                if matches!(p, Rep::Record(_)) {
                    *p = Rep::Boxed;
                }
            }
        }
        // Rule R-RET-OWN: a run that yields only its call's own arguments has
        // an empty rest; `f.ret` holds them.
        let own_only = |n: crate::model::NodeId| {
            !f.ret_own.is_empty()
                && (n == crate::model::NO_NODE || {
                    let nd = &m.nodes[n as usize];
                    nd.prim == 0 && nd.pts.to_sorted().is_empty()
                })
        };
        let mut ret = rep_at(f.ret);
        let mut this_nodes = vec![f.this];
        for it in insts_of.of(fx) {
            if !own_only(it.ret) {
                ret = Rep::join(ret, rep1(it.ret));
            }
            this_nodes.push(it.this);
        }
        if (!m.record_signatures || hir.closure) && matches!(ret, Rep::Record(_)) {
            ret = Rep::Boxed;
        }
        // A closure's entry takes no class layout for `this`.
        let this_class = if hir.closure {
            None
        } else {
            one_class(g, w, &this_nodes)
        };
        let ret_zero_tol = m.zs_record
            && matches!(ret, Rep::I32)
            && std::iter::once(f.ret)
                .chain(insts_of.of(fx).map(|it| it.ret))
                .any(|n| n != crate::model::NO_NODE && m.nodes[n as usize].zs_tol());
        let sig = Signature {
            params,
            ranges,
            ret,
            this_class,
            zero_tol,
            ret_zero_tol,
        };
        if !sig.is_boxed() {
            defaults.insert((f.module, f.func_id), literal_defaults(hir.params));
            sigs.insert((f.module, f.func_id), sig);
        }
    }
    // Typed call sites (§2, E3).
    let targets = call_targets(g, sites);
    // VR-3b: a Record slot is the callee's ABI, so every call
    // that enters the body by a source call site must be one of its typed
    // calls, in the body's own module (codegen's typed calls are
    // same-module). A function with a site that is not keeps its Record
    // slots Boxed: its callers pass a materialized copy (§4.2) and its body
    // reads the copy key by key.
    let mut demoted: std::collections::BTreeSet<(u32, u32)> = Default::default();
    for (key, (t, recs)) in &targets {
        let Some(sig) = sigs.get(t) else { continue };
        if sig.has_record()
            && (key.0 != t.0
                || recs
                    .iter()
                    .any(|r| refusal(g, w, &all, sig, &defaults[t], &r.args).is_some()))
        {
            demoted.insert(*t);
        }
    }
    for t in &demoted {
        let sig = sigs.get_mut(t).expect("a demoted signature");
        for p in sig.params.iter_mut().chain(std::iter::once(&mut sig.ret)) {
            if matches!(p, Rep::Record(_)) {
                *p = Rep::Boxed;
            }
        }
        if sig.is_boxed() {
            sigs.remove(t);
        }
        if let Some(mb) = bindings.get_mut(t.0 as usize) {
            mb.record_demoted.push(t.1);
        }
    }
    let mut typed: Vec<((u32, u32), (u32, u32))> = Vec::new();
    for (key, (t, recs)) in resolve(g, sites) {
        let why = match t {
            Err(why) => Some(why.to_string()),
            Ok(t) => match sigs.get(&t) {
                None => None,
                Some(sig) => {
                    let lits = &defaults[&t];
                    let refused = recs
                        .iter()
                        .find_map(|r| refusal(g, w, &all, sig, lits, &r.args));
                    if refused.is_none() {
                        typed.push((key, t));
                    }
                    refused.map(|(i, why)| format!("argument-{i}-{why}"))
                }
            },
        };
        // The probe: each call that resolves to a body with a signature, and
        // each call a method site names candidates for but that does not
        // resolve to one body.
        if let Some(out) = probe.as_deref_mut() {
            let name = |(mi, id): (u32, u32)| {
                hir_fn(g, mi, id).map_or_else(|| format!("{mi}:{id}"), |f| f.name.clone())
            };
            let (mi, offset) = key;
            match (t, why) {
                (Ok(t), None) if sigs.contains_key(&t) => out.push(format!(
                    "# typed_call module={mi} call={offset} callee={} typed=1",
                    name(t)
                )),
                (Ok(t), Some(why)) => out.push(format!(
                    "# typed_call module={mi} call={offset} callee={} typed=0 why={why}",
                    name(t)
                )),
                (Err(_), Some(why)) => {
                    let mut names: Vec<String> = sites
                        .iter()
                        .filter(|s| s.is_call && (s.module, s.byte_offset) == key)
                        .flat_map(|s| s.target_fns.iter().map(|t| name(*t)))
                        .collect();
                    names.sort();
                    names.dedup();
                    if !names.is_empty() {
                        out.push(format!(
                            "# typed_call module={mi} call={offset} callee={} typed=0 why={why}",
                            names.join("|")
                        ));
                    }
                }
                _ => {}
            }
        }
    }
    if matches!(sabotage, Some("signature") | Some("signature-escape")) {
        let has_site: std::collections::HashSet<(u32, u32)> =
            typed.iter().map(|(_, t)| *t).collect();
        for (k, sig) in sigs.iter_mut() {
            if has_site.contains(k) {
                for p in &mut sig.params {
                    if *p == Rep::F64 {
                        *p = Rep::I32;
                    }
                }
            }
        }
    }
    if sabotage == Some("signature-range") {
        // T1's negative control: claim `[0, 127]` for an I32 parameter some
        // caller passes a negative value.
        for sig in sigs.values_mut() {
            for r in sig.ranges.iter_mut().flatten() {
                if r.0 < 0 {
                    *r = (0, 127);
                }
            }
        }
    }
    for ((mi, id), sig) in sigs {
        if let Some(mb) = bindings.get_mut(mi as usize) {
            mb.signatures.push((id, sig));
        }
    }
    for ((mi, offset), t) in typed {
        if let Some(mb) = bindings.get_mut(mi as usize) {
            mb.typed_calls.push((offset, t));
        }
    }
    for mb in bindings.iter_mut() {
        mb.signatures.sort_by_key(|(id, _)| *id);
        mb.typed_calls.sort_by_key(|(o, _)| *o);
    }
}

/// The summary instances of each function, in instance order.
struct InstsOf<'m> {
    insts: &'m [crate::summary::Inst],
    of: crate::pts::FxHashMap<crate::model::FnIdx, Vec<u32>>,
}

impl<'m> InstsOf<'m> {
    fn new(m: &'m crate::model::Model) -> Self {
        let insts = &m.sum.insts;
        let mut of: crate::pts::FxHashMap<_, Vec<u32>> = Default::default();
        for (i, it) in insts.iter().enumerate() {
            of.entry(it.f).or_default().push(i as u32);
        }
        InstsOf { insts, of }
    }

    fn of(&self, f: usize) -> impl Iterator<Item = &'m crate::summary::Inst> + '_ {
        let of = self.of.get(&(f as crate::model::FnIdx)).into_iter();
        of.flatten().map(|&i| &self.insts[i as usize])
    }
}

/// What the integer webs (`int_webs`) know of a call before any signature
/// exists: per source call `(module, offset)`, its one body
/// (`call_targets`), and the interval of that body's result when a signature
/// would return it as an int32 (`collect`'s `ret`: the result node, its
/// copies and the instances' results).
pub(crate) fn call_borders(g: &Gen<'_>, sites: &[SiteFacts]) -> crate::int_webs::Borders {
    let m = &g.m;
    let live = |n: NodeId| (n as usize) < m.nodes.len();
    let w = &OwnerWrites::new(m);
    let insts_of = InstsOf::new(m);
    let mut ret: std::collections::HashMap<(u32, u32), Option<(i64, i64)>> = Default::default();
    for (fx, f) in m.funcs.iter().enumerate() {
        if f.func_id == u32::MAX {
            continue;
        }
        let Some(hir) = sig_body(g, f.module, f.func_id) else {
            continue;
        };
        if excluded(hir) || f.has_arguments {
            continue;
        }
        let nodes: Vec<NodeId> = std::iter::once(f.ret)
            .chain(g.copies.of(f.ret).iter().copied())
            .chain(insts_of.of(fx).map(|it| it.ret))
            .filter(|&n| {
                // Rule R-RET-OWN: an empty rest beside own arguments.
                f.ret_own.is_empty()
                    || n == f.ret
                    || n != crate::model::NO_NODE
                        && (m.nodes[n as usize].prim != 0
                            || !m.nodes[n as usize].pts.to_sorted().is_empty())
            })
            .collect();
        if !nodes.iter().all(|&n| live(n)) {
            continue;
        }
        if nodes
            .iter()
            .map(|&n| crate::bindings::rep_of_node(g, w, n))
            .reduce(Rep::join)
            != Some(Rep::I32)
        {
            continue;
        }
        let range = crate::bindings::int_range_of_nodes(g, w, &nodes)
            .unwrap_or((i64::from(i32::MIN), i64::from(i32::MAX)));
        ret.insert((f.module, f.func_id), Some(range));
    }
    call_targets(g, sites)
        .into_iter()
        .map(|(key, (t, _))| (key, (t, ret.get(&t).copied().flatten())))
        .collect()
}

type SitesByCallee<'g> = std::collections::BTreeMap<(u32, u32), ((u32, u32), Vec<&'g CallSiteRec>)>;

/// The call sites a typed entry can serve before any signature is known
/// (§2, E3): per source call `(module, offset)`, the one body every copy
/// resolves to, with the copies. A call at offset 0, a spread call, copies of
/// different spans or kinds, or a callee holding anything else is absent.
pub(crate) fn call_targets<'g>(g: &'g Gen<'_>, sites: &[SiteFacts]) -> SitesByCallee<'g> {
    resolve(g, sites)
        .into_iter()
        .filter_map(|(key, (t, recs))| Some((key, (t.ok()?, recs))))
        .collect()
}

/// A source call's one body, or why it has none (`target_of`).
type Target = Result<(u32, u32), &'static str>;

/// Every source call gen walked, keyed `(module, offset)`: its target
/// (`target_of`) and its copies.
fn resolve<'g>(
    g: &'g Gen<'_>,
    sites: &[SiteFacts],
) -> std::collections::BTreeMap<(u32, u32), (Target, Vec<&'g CallSiteRec>)> {
    let all = |n: NodeId| -> Vec<NodeId> {
        std::iter::once(n)
            .chain(g.copies.of(n).iter().copied())
            .collect()
    };
    let mut by_key: std::collections::BTreeMap<(u32, u32), Vec<&CallSiteRec>> = Default::default();
    for r in &g.call_sites_at {
        by_key.entry((r.module, r.offset)).or_default().push(r);
    }
    let method_target: std::collections::HashMap<(u32, u32), Option<(u32, u32)>> = {
        let mut out: std::collections::HashMap<(u32, u32), Option<(u32, u32)>> = Default::default();
        for s in sites.iter().filter(|s| s.is_call) {
            let one = (matches!(s.verdict, Verdict::T0Mono | Verdict::T0Set)
                && s.target_fns.len() == 1)
                .then(|| s.target_fns[0]);
            let e = out.entry((s.module, s.byte_offset)).or_insert(one);
            if *e != one {
                *e = None;
            }
        }
        out
    };
    by_key
        .into_iter()
        .map(|((mi, offset), recs)| {
            let t = target_of(g, &all, &method_target, mi, offset, &recs);
            ((mi, offset), (t, recs))
        })
        .collect()
}

/// The one body the source call `(mi, offset)` (its copies `recs`) resolves
/// to (§2, E3), or why it has none (the `# typed_call` probe's `why`).
fn target_of(
    g: &Gen<'_>,
    all: &dyn Fn(NodeId) -> Vec<NodeId>,
    method_target: &std::collections::HashMap<(u32, u32), Option<(u32, u32)>>,
    mi: u32,
    offset: u32,
    recs: &[&CallSiteRec],
) -> Result<(u32, u32), &'static str> {
    let live = |n: NodeId| (n as usize) < g.m.nodes.len();
    if recs.iter().any(|r| r.spread) {
        return Err("spread");
    }
    // E3: the key names one source call; its copies share its span.
    let end = recs[0].end;
    if recs.iter().any(|r| r.end != end) {
        return Err("distinct-calls-share-the-key");
    }
    // Every copy is a call of the same kind.
    let direct = recs[0].callee.is_some();
    if recs.iter().any(|r| r.callee.is_some() != direct) {
        return Err("mixed-call-kinds");
    }
    if direct {
        // Every copy (and every instance copy of its callee node) holds
        // exactly one body, the same one; a missing node refuses.
        let mut one: Option<(u32, u32)> = None;
        for r in recs {
            for c in all(r.callee.expect("a direct call")) {
                match live(c).then(|| single_body(g, c)).flatten() {
                    Some(b) if one.is_none_or(|o| o == b) => one = Some(b),
                    _ => return Err("callee-not-one-body"),
                }
            }
        }
        one.ok_or("callee-not-one-body")
    } else {
        match method_target.get(&(mi, offset)) {
            Some(Some(t)) => Ok(*t),
            Some(None) => Err("method-not-one-target"),
            None => Err("no-method-site"),
        }
    }
}

/// Whether `(module, func_id)` may have a typed signature at all (§1): not a
/// generator or async function, no rest parameter, no `arguments`.
pub(crate) fn may_type(g: &Gen<'_>, f: &crate::model::FuncInfo) -> bool {
    match hir_fn(g, f.module, f.func_id) {
        Some(hir) => !excluded(SigBody::of_fn(hir)) && !f.has_arguments,
        None => false,
    }
}

/// Each parameter's literal default when the caller applies it (§4.1, E1):
/// a literal default with no earlier non-literal one.
fn literal_defaults(params: &[perry_hir::Param]) -> Vec<Option<f64>> {
    let mut earlier_nonliteral = false;
    params
        .iter()
        .map(|p| match &p.default {
            Some(d) if !is_literal(d) || earlier_nonliteral => {
                earlier_nonliteral |= !is_literal(d);
                None
            }
            Some(perry_hir::Expr::Number(n)) => Some(*n),
            Some(perry_hir::Expr::Integer(i)) => Some(*i as f64),
            _ => None,
        })
        .collect()
}

/// E3: one copy's arguments hold `sig` (what the codegen site witness
/// checks): each argument the caller passes in an F64 slot holds only
/// Numbers, and in an I32 slot only integers inside the parameter's
/// interval, joined over the argument node's instance copies; an omitted or
/// `undefined` argument of a literal-defaulted parameter is that literal.
/// An omitted argument of any other non-Boxed parameter refuses.
/// The result is the first parameter whose argument does not hold `sig`, with
/// the reason (the `# typed_call` probe's `why`); `None` when every one does.
fn refusal(
    g: &Gen<'_>,
    w: &OwnerWrites<'_>,
    all: &dyn Fn(NodeId) -> Vec<NodeId>,
    sig: &Signature,
    lits: &[Option<f64>],
    args: &[NodeId],
) -> Option<(usize, &'static str)> {
    use crate::model::prim;
    // The int interval of the values joined so far: `None` before the
    // first value, `Some(None)` once one value is no int.
    fn join_range(acc: &mut Option<Option<(i64, i64)>>, r: Option<(i64, i64)>) {
        *acc = Some(match (*acc, r) {
            (None, r) => r,
            (Some(Some((a, b))), Some((c, d))) => Some((a.min(c), b.max(d))),
            _ => None,
        });
    }
    let lit_range = |v: f64| {
        (v.fract() == 0.0 && !(v == 0.0 && v.is_sign_negative())).then_some((v as i64, v as i64))
    };
    sig.params.iter().enumerate().find_map(|(i, &rep)| {
        // A Record slot's arguments are the parameter node's own values:
        // tokens of its one template (and `undefined`).
        if matches!(rep.encoding(), Enc::Boxed | Enc::Record) {
            return None;
        }
        let lit = lits.get(i).copied().flatten();
        let mut acc: Option<Option<(i64, i64)>> = None;
        match args.get(i) {
            None => match lit {
                Some(v) => join_range(&mut acc, lit_range(v)),
                None => return Some((i, "omitted")),
            },
            Some(&a) => {
                for n in all(a) {
                    if (n as usize) >= g.m.nodes.len() {
                        return Some((i, "no-node"));
                    }
                    let b = crate::bindings::facts_of_node(g, w, n);
                    let mut prims = b.prims;
                    if let Some(v) = lit.filter(|_| prims & prim::UNDEF != 0) {
                        prims &= !prim::UNDEF;
                        join_range(&mut acc, lit_range(v));
                    }
                    if b.other || !b.class_ids.is_empty() || prims & !prim::NUM != 0 {
                        return Some((i, "not-a-number"));
                    }
                    if prims != 0 {
                        join_range(&mut acc, b.int_range);
                    }
                }
            }
        }
        match (rep, acc) {
            (Rep::I32, Some(r)) => {
                let (lo, hi) = sig.ranges[i].unwrap_or((i64::from(i32::MIN), i64::from(i32::MAX)));
                (!r.is_some_and(|(a, b)| a >= lo && b <= hi)).then_some((i, "outside-the-interval"))
            }
            _ => None,
        }
    })
}

/// The one body `(module, func_id)` node `n` holds when it holds only
/// function tokens of that body (any closure context) and no primitive.
fn single_body(g: &Gen<'_>, n: NodeId) -> Option<(u32, u32)> {
    let m = &g.m;
    let node = &m.nodes[n as usize];
    if node.prim != 0 || node.pts.is_empty() || node.pts.contains_tok(TOP) {
        return None;
    }
    let mut one: Option<(u32, u32)> = None;
    for t in node.pts.to_sorted() {
        let TokKind::Func(fx, _) = m.toks[t as usize] else {
            return None;
        };
        let f = &m.funcs[fx as usize];
        // A generator object is no function (`derive::callee::callee_set`).
        if f.gen_step() && !m.gencallee_sabotage {
            return None;
        }
        let b = (f.module, f.func_id);
        if one.replace(b).is_some_and(|o| o != b) {
            return None;
        }
    }
    one
}

/// The one class every node holds when they hold instances of it and
/// nothing else (E2).
fn one_class(g: &Gen<'_>, w: &OwnerWrites<'_>, nodes: &[NodeId]) -> Option<u32> {
    let mut one: Option<u32> = None;
    for &n in nodes {
        if (n as usize) >= g.m.nodes.len() {
            return None;
        }
        let b = crate::bindings::facts_of_node(g, w, n);
        if b.other || b.prims != 0 || b.class_ids.len() != 1 {
            return None;
        }
        if one
            .replace(b.class_ids[0])
            .is_some_and(|c| c != b.class_ids[0])
        {
            return None;
        }
    }
    one
}
