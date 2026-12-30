//! Summarization: indexing, slicing, planning and building the summaries.

use super::body::{BodyCall, BodyCons, BodyInput, CallOperand, Operand, encode_body};
use super::*;

mod ret_sum;
use ret_sum::ret_sum_param;

/// Index of the constraints and calls that mention owned nodes.
struct Index {
    preds: FxHashMap<NodeId, Vec<NodeId>>,
    /// node -> (holder, cons index) for constraints with it as a field.
    refs: FxHashMap<NodeId, Vec<(NodeId, u32)>>,
    /// call -> (holder, cons index) for constraints naming it.
    call_refs: FxHashMap<CallId, Vec<(NodeId, u32)>>,
    /// node -> calls with it as an operand (this/args/spread/ret).
    calls_of: FxHashMap<NodeId, Vec<CallId>>,
    /// Calls some constraint names (a rule runs them). A call no
    /// constraint names is never run: an operation's record (a typed
    /// array construct, `typed_array_new`) whose steps are the solver
    /// calls and constraints it made, each run by its own rule.
    named: FxHashSet<CallId>,
}

fn build_index(m: &Model) -> Index {
    let owned = |x: NodeId| {
        x != NO_NODE && (x as usize) < m.node_fn.len() && m.node_fn[x as usize] != NO_FN
    };
    let mut ix = Index {
        preds: FxHashMap::default(),
        refs: FxHashMap::default(),
        call_refs: FxHashMap::default(),
        calls_of: FxHashMap::default(),
        named: FxHashSet::default(),
    };
    for (c, cs) in m.calls.iter().enumerate() {
        for x in call_nodes(cs) {
            if owned(x) {
                let v = ix.calls_of.entry(x).or_default();
                if v.last() != Some(&(c as CallId)) {
                    v.push(c as CallId);
                }
            }
        }
    }
    for (a, node) in m.nodes.iter().enumerate() {
        let a = a as NodeId;
        for &b in node.succ.iter() {
            if owned(b) {
                ix.preds.entry(b).or_default().push(a);
            }
        }
        for (i, c) in node.cons.iter().enumerate() {
            let (ns, ks) = cons_fields(c);
            for x in ns {
                if owned(x) {
                    ix.refs.entry(x).or_default().push((a, i as u32));
                }
            }
            for k in ks {
                ix.named.insert(k);
                let cs = &m.calls[k as usize];
                if call_nodes(cs).into_iter().any(owned) {
                    ix.call_refs.entry(k).or_default().push((a, i as u32));
                }
            }
        }
    }
    ix
}

/// Lexical nesting of closures.
struct Lex {
    parent: Vec<FnIdx>,
    depth: Vec<u32>,
    children: Vec<Vec<FnIdx>>,
}

impl Lex {
    fn new(m: &Model) -> Lex {
        let parent: Vec<FnIdx> = m.funcs.iter().map(|f| f.parent).collect();
        let mut depth = vec![0u32; parent.len()];
        let mut children = vec![Vec::new(); parent.len()];
        // A closure is registered while its parent's body is walked, so the
        // parent's index is smaller.
        for f in 0..parent.len() {
            let p = parent[f];
            if p != NO_FN {
                debug_assert!((p as usize) < f);
                depth[f] = depth[p as usize] + 1;
                children[p as usize].push(f as FnIdx);
            }
        }
        Lex {
            parent,
            depth,
            children,
        }
    }

    /// `a` lexically encloses `g` (strictly).
    fn encloses(&self, a: FnIdx, g: FnIdx) -> bool {
        let mut p = self.parent[g as usize];
        while p != NO_FN {
            if p == a {
                return true;
            }
            p = self.parent[p as usize];
        }
        false
    }
}

/// What call `k` gives the body: its result and, for a returned call, the
/// control nodes of the arguments its callee hands back
/// (`CallSite::own_to`): whether it does is the call's answer too.
fn call_results(m: &Model, k: CallId) -> impl Iterator<Item = NodeId> + '_ {
    let cs = &m.calls[k as usize];
    let to = cs
        .own_to
        .iter()
        .flat_map(|to| to.iter().flat_map(|t| [t.1, t.2]));
    std::iter::once(cs.ret).chain(to)
}

/// The parameter-derived nodes of `f`: what its parameters, its `this`, the
/// closure values in `roots` and the outer terms in `through` (walked, not
/// members) reach by copy, every field of a rule on such a node, and the
/// results of calls with such an operand. Only nodes `f` owns and no
/// unsummarizable function captured.
///
/// A DEADARM guard (one an arm's `live` node holds or fills,
/// `Model::arm_live`) is control, not data: it adds only its `dst`, once
/// its `from` or its holder is derived, never its holder's or `from`'s
/// other fields. An arm whose test (or enclosing arm) is derived then has
/// a `live` node per run, and its gated reads of shared sources are per
/// run too (`from` stays shared): a run whose own test never selects the
/// arm reads nothing there (ECMA-262 14.6.2, per call). A get trap's
/// `if (typeof key === "symbol") return v;` returns `v` only from the runs
/// of a key that may be a Symbol (rule PXGET).
fn slice(
    m: &Model,
    ix: &Index,
    f: FnIdx,
    roots: &[NodeId],
    through: &[NodeId],
    pinned: &FxHashSet<NodeId>,
) -> Vec<NodeId> {
    let fi = &m.funcs[f as usize];
    let ok = |y: NodeId| {
        y != NO_NODE && m.node_fn[y as usize] == f && y != fi.args_all && !pinned.contains(&y)
    };
    let dead_arm = |h: NodeId, c: &Cons| match c {
        Cons::Guard { from, dst, .. } => {
            (m.arm_live.contains(&h) || m.arm_live.contains(dst)).then_some((*from, *dst))
        }
        _ => None,
    };
    let mut seen: FxHashSet<NodeId> = FxHashSet::default();
    let mut d = Vec::new();
    let mut work: Vec<NodeId> = through.to_vec();
    let this = (!fi.lexical_this).then_some(fi.this);
    for &p in fi
        .params
        .iter()
        .chain(this.iter())
        .chain(fi.rest.iter())
        .chain(roots)
    {
        if ok(p) && seen.insert(p) {
            d.push(p);
            work.push(p);
        }
    }
    let mut i = 0;
    while i < work.len() {
        let x = work[i];
        i += 1;
        let mut add = |y: NodeId, d: &mut Vec<NodeId>, work: &mut Vec<NodeId>| {
            if ok(y) && seen.insert(y) {
                d.push(y);
                work.push(y);
            }
        };
        let node = &m.nodes[x as usize];
        for &y in node.succ.iter() {
            add(y, &mut d, &mut work);
        }
        for c in node.cons.iter() {
            if let Some((_, dst)) = dead_arm(x, c) {
                add(dst, &mut d, &mut work);
                continue;
            }
            let (ns, ks) = cons_fields(c);
            for y in ns {
                add(y, &mut d, &mut work);
            }
            for k in ks {
                for y in call_results(m, k) {
                    add(y, &mut d, &mut work);
                }
            }
        }
        if let Some(rs) = ix.refs.get(&x) {
            for &(h, ci) in rs {
                let c = &m.nodes[h as usize].cons[ci as usize];
                if let Some((from, dst)) = dead_arm(h, c) {
                    if from == x {
                        add(dst, &mut d, &mut work);
                    }
                    continue;
                }
                let (ns, ks) = cons_fields(c);
                for y in ns {
                    add(y, &mut d, &mut work);
                }
                for k in ks {
                    for y in call_results(m, k) {
                        add(y, &mut d, &mut work);
                    }
                }
            }
        }
        if let Some(cs) = ix.calls_of.get(&x) {
            for &k in cs {
                for y in call_results(m, k) {
                    add(y, &mut d, &mut work);
                }
            }
        }
    }
    d
}

struct Entries {
    cons: Vec<(NodeId, u32)>,
    calls: Vec<CallId>,
}

/// Key, field node, writers, generation prims, generation tokens.
type OwnField = (Key, NodeId, Vec<NodeId>, u16, Vec<Tok>);

/// A literal a body births at generation: its template token, the body's
/// nodes holding it, and its own field nodes with what generation wrote
/// into them directly.
struct Birth {
    tok: Tok,
    tm: TmplId,
    holders: Vec<NodeId>,
    /// (key, field node, writers, generation prims, generation tokens).
    fields: Vec<OwnField>,
    own: Vec<NodeId>,
    /// The birth rules naming the template token (`cons_toks`:
    /// the view whose [[ViewedArrayBuffer]] a constructor argument gives,
    /// the buffer it allocates): (holder, index). Each run's copy acts on
    /// the run's own object (`fill_instance`).
    named: Vec<(NodeId, u32)>,
}

/// A load on the instance regenerates each derived view from that
/// instance's fields. The template's view must never supply a shared
/// input to a different invocation (in particular, a rest spread).
fn derived_views(m: &Model, t: Tok) -> impl Iterator<Item = NodeId> + '_ {
    [&m.all_fields, &m.num_fields, &m.proto_node, &m.named_any]
        .into_iter()
        .filter_map(move |map| map.get(&t).copied())
}

fn views_are_local(
    m: &Model,
    t: Tok,
    preds: &FxHashMap<NodeId, Vec<NodeId>>,
    is_own: impl Fn(NodeId) -> bool,
) -> bool {
    derived_views(m, t).all(|n| preds.get(&n).is_none_or(|v| v.iter().copied().all(&is_own)))
}

#[test]
fn an_external_input_to_the_numeric_view_prevents_a_local_birth() {
    let mut m = Model::default();
    let (array, element, indices, external) = (1, 2, 3, 4);
    m.num_fields.insert(array, indices);
    let mut preds = FxHashMap::default();
    preds.insert(indices, vec![element]);
    let owned = |n| n == element || n == indices;
    assert!(views_are_local(&m, array, &preds, owned));
    preds.get_mut(&indices).unwrap().push(external);
    assert!(!views_are_local(&m, array, &preds, owned));
}

/// Literals each function births whose template token only its own body
/// holds, with fields only generation's direct writes fill: per instance.
fn literal_births(m: &Model, cand: &[bool]) -> FxHashMap<FnIdx, Vec<Birth>> {
    // A named-key lookup on a token makes that token's holder sets (the
    // pass and stop nodes of `Model::holders`, keyed by (token, key)):
    // its own lookup cache, which every born token makes for itself on
    // its own first lookup of the key (an instance's copy of the load
    // walks from its own token). They hold the token without being a
    // holder of it.
    let mut lookup_own: FxHashMap<NodeId, Tok> = FxHashMap::default();
    for (&(t, _), &(p, s)) in &m.holder_nodes {
        lookup_own.insert(p, t);
        lookup_own.insert(s, t);
    }
    // What `%Array.prototype.values%`, the own `@@iterator` of an
    // `arguments` object (10.4.4.6 step 7), reads of it beside its indices:
    // LengthOfArrayLike, made once per (receiver, method)
    // (`Model::array_like_this`). It is the token's own in the same way: a
    // born token's iteration makes it for that token.
    let mut length_read: FxHashSet<NodeId> = FxHashSet::default();
    if let Some(&values) = m.atom_index.get("values") {
        for (&(t, a), &r) in &m.array_like_this {
            if a == values && m.is_args(t) {
                lookup_own.insert(r, t);
                length_read.insert(r);
            }
        }
    }
    let mut holders: FxHashMap<Tok, Vec<NodeId>> = FxHashMap::default();
    for (n, node) in m.nodes.iter().enumerate() {
        if node.pts.is_empty() {
            continue;
        }
        for t in node.pts.to_sorted() {
            if let TokKind::Obj(tm, NO_CTX) = m.toks[t as usize]
                && m.tmpl_fn.contains_key(&tm)
                && lookup_own.get(&(n as NodeId)) != Some(&t)
            {
                holders.entry(t).or_default().push(n as NodeId);
            }
        }
    }
    // The rules that name a candidate token as an operand, wherever their
    // holder is: `new Uint8Array(64)` names its view and buffer on the
    // argument node, a constant outside every slice.
    let mut named: FxHashMap<Tok, Vec<(NodeId, u32)>> = FxHashMap::default();
    if !m.birth_toks_off {
        for (n, node) in m.nodes.iter().enumerate() {
            for (i, c) in node.cons.iter().enumerate() {
                for t in cons_toks(c) {
                    if holders.contains_key(&t) {
                        let v = named.entry(t).or_default();
                        if !v.contains(&(n as NodeId, i as u32)) {
                            v.push((n as NodeId, i as u32));
                        }
                    }
                }
            }
        }
    }
    let mut fields_of: FxHashMap<Tok, Vec<(Key, NodeId)>> = FxHashMap::default();
    for (&(t, a), &n) in &m.fields {
        if holders.contains_key(&t) {
            fields_of.entry(t).or_default().push((Key::Named(a), n));
        }
    }
    for (&t, &n) in &m.field_any {
        if holders.contains_key(&t) {
            fields_of.entry(t).or_default().push((Key::any(), n));
        }
    }
    let mut own_of: FxHashMap<NodeId, Tok> = FxHashMap::default();
    for (&t, v) in &fields_of {
        for &(_, n) in v {
            own_of.insert(n, t);
        }
    }
    for t in holders.keys() {
        for n in derived_views(m, *t) {
            own_of.insert(n, *t);
        }
    }
    for (&n, &t) in &lookup_own {
        if holders.contains_key(&t) {
            own_of.insert(n, t);
        }
    }
    // The nodes each token owns: `own_of` read by token.
    let mut own_by: FxHashMap<Tok, Vec<NodeId>> = FxHashMap::default();
    for (&n, &t) in &own_of {
        own_by.entry(t).or_default().push(n);
    }
    let mut preds: FxHashMap<NodeId, Vec<NodeId>> = FxHashMap::default();
    for (a, node) in m.nodes.iter().enumerate() {
        for &b in node.succ.iter() {
            if own_of.contains_key(&b) {
                preds.entry(b).or_default().push(a as NodeId);
            }
        }
    }
    let copied_args: FxHashSet<TmplId> = m.args_copies.values().copied().collect();
    let mut out: FxHashMap<FnIdx, Vec<Birth>> = FxHashMap::default();
    let mut ts: Vec<Tok> = holders.keys().copied().collect();
    ts.sort_unstable();
    for t in ts {
        let TokKind::Obj(tm, _) = m.toks[t as usize] else {
            continue;
        };
        let f = m.tmpl_fn[&tm];
        if !cand[f as usize] {
            continue;
        }
        // A JSON position class (`solve/json_pos.rs`) makes its children by
        // token when a field node is made; a born token has no class.
        if m.json_pos.contains_key(&t) {
            continue;
        }
        // What every call passes reaches the `arguments` object through
        // `args_all`; a run binds its own call's arguments instead.
        let args_all = m.funcs[f as usize].args_all;
        let hs = &holders[&t];
        if hs.iter().any(|&h| m.node_fn[h as usize] != f) {
            continue;
        }
        let mut own: Vec<NodeId> = own_by.get(&t).cloned().unwrap_or_default();
        own.sort_unstable();
        let is_own = |n: NodeId| own_of.get(&n) == Some(&t);
        // An array's named-key node (`named_any`) has no birth key: a born
        // token makes its own, empty, so the template's may hold nothing
        // (no writer, checked below). The prototype node's chain closure and
        // its values under a key (`cv_of`; and the raise of the code they
        // may run) are the token's own lookup cache, which every born token
        // makes for itself on its first lookup (`Model::cp`): no effect of
        // the body.
        let pn = m.proto_node.get(&t).copied();
        // The holder sets' steps along the chain and the visits of what
        // they find (`Model::holder_walk`) are that lookup cache's too.
        let mine = |x: &NodeId| lookup_own.get(x) == Some(&t);
        let cache = |n: NodeId, c: &Cons| {
            (Some(n) == pn
                && match c {
                    Cons::ProtoClosure { .. } | Cons::Raise { .. } | Cons::HandRaise { .. } => true,
                    Cons::ChainUnion { of, .. } => *of == t,
                    Cons::HolderStep { pass, stop, .. } => mine(pass) && mine(stop),
                    _ => false,
                })
                || (length_read.contains(&n)
                    && matches!(
                        c,
                        Cons::Load { .. } | Cons::Raise { .. } | Cons::HandRaise { .. }
                    ))
                || (mine(&n)
                    && matches!(c, Cons::VisitHolders { origin, .. } | Cons::VisitStop { origin, .. } if *origin == t))
        };
        // A method the body calls on the literal (`params.shift()`): its
        // field node binds `this` to the literal and runs per (call,
        // receiver) for this body's calls only (`Model::bind_via`), with
        // the raise of the code it may run. A born token's own field binds
        // the instance's copy of the call the same way on its own lookup:
        // the binding is the token's, no effect of the body. Only a rest
        // array (8.6.3: a fresh array per call) is born so: any other
        // literal whose methods its body calls keeps the merged token, as
        // its born tokens' method runs would birth again from born tokens.
        // Rule R-FROM-ARGS: an `Array.from(arguments)` copy is such a fresh
        // array, and so is the `arguments` object it copies (10.4.4.6: a
        // fresh object per call, `call_filled`), whose iteration
        // (%Array.prototype.values%, bound to it) is the body's call: both
        // are born per run, so the copy pairs with its own run's object.
        let rest = m.rest_param_tmpls.contains(&tm)
            || m.args_copies.contains_key(&tm)
            || (m.call_filled(tm) && copied_args.contains(&tm));
        let bound = |n: NodeId, c: &Cons| match c {
            Cons::ThisTo { origin } => *origin == t,
            Cons::BuiltinCallee => m.callee_sites.get(&n).is_some_and(|v| {
                v.iter()
                    .all(|&(k, o)| o == t && m.node_fn[m.calls[k as usize].ret as usize] == f)
            }),
            _ => false,
        };
        let own_cons = |n: NodeId| {
            let cs = &m.nodes[n as usize].cons;
            let binds = rest
                && cs.iter().any(|c| bound(n, c))
                && cs.iter().all(|c| {
                    bound(n, c) || matches!(c, Cons::Raise { .. } | Cons::HandRaise { .. })
                });
            binds || cs.iter().all(|c| cache(n, c))
        };
        let mut ok = own.iter().all(|&n| own_cons(n));
        let mut fields: Vec<OwnField> = Vec::new();
        let mut fl = fields_of.get(&t).cloned().unwrap_or_default();
        fl.sort_unstable_by_key(|x| x.1);
        for (k, n) in fl {
            let mut ws = Vec::new();
            // The tokens generation put into the field itself, not through
            // a writer: the nested objects and arrays of a `JSON.parse`
            // result (`Model::json_inner`). A born token starts with them
            // as it starts with the generation prims; a writer's tokens
            // reach it along the writer's own edge.
            let mut direct = m.nodes[n as usize].pts.to_sorted();
            for &p in preds.get(&n).map(|v| v.as_slice()).unwrap_or(&[]) {
                direct.retain(|&x| !m.nodes[p as usize].pts.contains_tok(x));
                if is_own(p) || p == args_all {
                    continue;
                }
                let pf = m.node_fn[p as usize];
                if pf != f && pf != NO_FN {
                    ok = false;
                }
                ws.push(p);
            }
            // A closure of this body is a token per run (`Summary::closures`):
            // the template's is no value of a born token's field.
            ok &= !direct.iter().any(
                |&x| matches!(m.toks[x as usize], TokKind::Func(g, _) if m.funcs[g as usize].parent == f),
            );
            fields.push((k, n, ws, m.nodes[n as usize].prim, direct));
        }
        // Only the template's own nodes reach its other nodes.
        ok &= views_are_local(m, t, &preds, is_own);
        if ok {
            out.entry(f).or_default().push(Birth {
                tok: t,
                tm,
                holders: hs.clone(),
                fields,
                own,
                named: named.remove(&t).unwrap_or_default(),
            });
        }
    }
    out
}

/// Slices, outer terms and entries of every summarizable function under
/// one set of pinned (shared) captured nodes.
struct Plan {
    slices: FxHashMap<FnIdx, Vec<NodeId>>,
    /// Slice node -> its function, live (not refused) functions only.
    dof: FxHashMap<NodeId, FnIdx>,
    outer: FxHashMap<FnIdx, Vec<NodeId>>,
    refused: FxHashSet<FnIdx>,
    why: FxHashMap<FnIdx, String>,
    entries: FxHashMap<FnIdx, Entries>,
    /// Rule FN-SIBLING-SITE: slice nodes only R-FN-BIRTH's capture-free
    /// closure values reach.
    bare_only: FxHashSet<NodeId>,
}

/// The bodies indexing an object by one of their own parameters (`o[p]`,
/// `o[p](..)`): the bodies a run may key by that parameter's value
/// (`num_key_param`, `keyed_param`).
fn key_indexed_bodies(m: &Model) -> FxHashSet<FnIdx> {
    let mut out = FxHashSet::default();
    for node in &m.nodes {
        for c in node.cons.iter() {
            let (Cons::IdxLoad { idx, .. }
            | Cons::IdxOwnLoad { idx, .. }
            | Cons::IdxMCall { idx, .. }) = c
            else {
                continue;
            };
            let f = m.node_fn.get(*idx as usize).copied().unwrap_or(NO_FN);
            if f != NO_FN && m.funcs[f as usize].params.contains(idx) {
                out.insert(f);
            }
        }
    }
    out
}

/// Rule KEYBIRTH: the callee holders of the births of `f` outside slice
/// `dset` (`new`, a literal's shape included) whose object reaches by copy
/// a node of the slice (`r[t] = a`: the store under the key) or an operand
/// (`this`, an argument) of a call a node of the slice names (its callee,
/// its receiver or its key).
fn key_birth_roots(
    m: &Model,
    ix: &Index,
    f: FnIdx,
    dset: &FxHashSet<NodeId>,
    pinned: &FxHashSet<NodeId>,
) -> Vec<NodeId> {
    let mine = |x: NodeId| {
        x != NO_NODE
            && (x as usize) < m.node_fn.len()
            && m.node_fn[x as usize] == f
            && !pinned.contains(&x)
    };
    let own = |x: NodeId| mine(x) && !dset.contains(&x);
    let mut under: Vec<CallId> = Vec::new();
    for &x in dset {
        for c in m.nodes[x as usize].cons.iter() {
            under.extend(cons_fields(c).1);
        }
        for &(h, ci) in ix.refs.get(&x).map(|v| v.as_slice()).unwrap_or(&[]) {
            under.extend(cons_fields(&m.nodes[h as usize].cons[ci as usize]).1);
        }
    }
    under.sort_unstable();
    under.dedup();
    let mut work: Vec<NodeId> = Vec::new();
    for k in under {
        let cs = &m.calls[k as usize];
        work.extend(cs.args.iter().chain(&cs.spread).copied());
        for operand in &cs.ordered_spreads {
            work.push(operand.source);
            work.extend(operand.literal.iter().flatten().copied());
        }
        if let ThisArg::Node(x) = cs.this {
            work.push(x);
        }
    }
    for &x in dset {
        work.extend(ix.preds.get(&x).map(|v| v.as_slice()).unwrap_or(&[]));
    }
    work.retain(|&x| mine(x));
    let mut out = Vec::new();
    let mut seen: FxHashSet<NodeId> = FxHashSet::default();
    while let Some(y) = work.pop() {
        if !seen.insert(y) {
            continue;
        }
        for &b in ix.calls_of.get(&y).map(|v| v.as_slice()).unwrap_or(&[]) {
            if m.calls[b as usize].ret != y {
                continue;
            }
            for &(h, ci) in ix.call_refs.get(&b).map(|v| v.as_slice()).unwrap_or(&[]) {
                if own(h)
                    && matches!(
                        m.nodes[h as usize].cons[ci as usize],
                        Cons::New { .. } | Cons::NewViewSpecies { .. }
                    )
                {
                    out.push(h);
                }
            }
        }
        for &p in ix.preds.get(&y).map(|v| v.as_slice()).unwrap_or(&[]) {
            if own(p) {
                work.push(p);
            }
        }
    }
    out
}

/// Where node `y` sits for the summary of `f`.
#[derive(Clone, Copy, PartialEq)]
enum Role {
    Own,
    /// A slice of a closure nested in `f`: that closure's summary owns it.
    Inner,
    /// An outer term of `f`: an enclosing slice's node `f` captured.
    Outer,
    Abs,
    Other(FnIdx),
}

fn role(
    lex: &Lex,
    dof: &FxHashMap<NodeId, FnIdx>,
    outer: &FxHashSet<NodeId>,
    f: FnIdx,
    y: NodeId,
) -> Role {
    match dof.get(&y) {
        None => Role::Abs,
        Some(&a) if a == f => Role::Own,
        Some(&a) if lex.encloses(f, a) => Role::Inner,
        Some(_) if outer.contains(&y) => Role::Outer,
        Some(&a) => Role::Other(a),
    }
}

/// A rule touching `f`'s slice: `Ok(true)` it is `f`'s, `Ok(false)` a nested
/// closure's (the innermost slice it touches owns it), `Err(a)` it also
/// touches an unrelated slice of `a`.
fn disposition(
    m: &Model,
    lex: &Lex,
    dof: &FxHashMap<NodeId, FnIdx>,
    outer: &FxHashSet<NodeId>,
    f: FnIdx,
    h: NodeId,
    c: &Cons,
) -> Result<bool, FnIdx> {
    let (ns, ks) = cons_fields(c);
    let mut nodes: Vec<NodeId> = std::iter::once(h).chain(ns).collect();
    for k in ks {
        nodes.extend(call_nodes(&m.calls[k as usize]));
    }
    let roles: Vec<Role> = nodes.iter().map(|&y| role(lex, dof, outer, f, y)).collect();
    if roles.contains(&Role::Inner) {
        return Ok(false);
    }
    for r in roles {
        if let Role::Other(a) = r {
            return Err(a);
        }
    }
    Ok(true)
}

/// `f`'s result is a closure it creates over its own frame, through
/// copies: the closure value of a child that captures one of `f`'s own
/// nodes reaches `f`'s result along `f`'s copy edges (`returns_own_closure`
/// read on the model, before any slice exists).
fn results_in_own_closure(
    m: &Model,
    ix: &Index,
    lex: &Lex,
    capt: &FxHashMap<FnIdx, Vec<NodeId>>,
    cvs: &FxHashMap<FnIdx, Vec<NodeId>>,
    f: FnIdx,
) -> bool {
    let ret = m.funcs[f as usize].rest_ret();
    if ret == NO_NODE {
        return false;
    }
    let mut seen: FxHashSet<NodeId> = FxHashSet::default();
    let mut work: Vec<NodeId> = Vec::new();
    for &g in &lex.children[f as usize] {
        let own = capt
            .get(&g)
            .is_some_and(|v| v.iter().any(|&x| m.node_fn[x as usize] == f));
        if !own {
            continue;
        }
        for &cv in cvs.get(&g).map(|v| v.as_slice()).unwrap_or(&[]) {
            if seen.insert(cv) {
                work.push(cv);
            }
        }
    }
    while let Some(x) = work.pop() {
        if x == ret {
            return true;
        }
        for &y in &m.nodes[x as usize].succ {
            if m.node_fn[y as usize] == f && seen.insert(y) {
                work.push(y);
            }
        }
        // A copy an arm of a conditional makes (`if (c) fn = a; else fn =
        // b;`, `c ? a : b`) is a guard, not an edge, and a copy all the
        // same: the value reaches the target in the runs that take the arm
        // (ECMA-262 14.6.2, 13.14.1). A maker whose closures are all made
        // or chosen in arms is a maker.
        if m.arm_copy_off {
            continue;
        }
        let own = m.nodes[x as usize].cons.iter();
        let named = ix
            .refs
            .get(&x)
            .into_iter()
            .flatten()
            .map(|&(h, i)| &m.nodes[h as usize].cons[i as usize]);
        for c in own.chain(named) {
            if let Cons::Guard { from, dst, .. } | Cons::Meet { arg: from, dst, .. } = c
                && *from == x
                && m.node_fn[*dst as usize] == f
                && seen.insert(*dst)
            {
                work.push(*dst);
            }
        }
    }
    false
}

/// The function whose region grows, and what the walk may read.
struct GrowIn<'a> {
    lex: &'a Lex,
    f: FnIdx,
    capt: &'a FxHashMap<FnIdx, Vec<NodeId>>,
    cvs: &'a FxHashMap<FnIdx, Vec<NodeId>>,
    all: &'a FxHashMap<NodeId, FnIdx>,
    keyed: &'a FxHashSet<FnIdx>,
    pinned: &'a FxHashSet<NodeId>,
}

/// One function's slice from `roots`: grown by the closure values of its
/// children with an outer term in it, and (`bare`, rule R-FN-BIRTH) of every
/// child, and by KEYBIRTH roots, until none is new.
fn grow(
    m: &Model,
    ix: &Index,
    GrowIn {
        lex,
        f,
        capt,
        cvs,
        all,
        keyed,
        pinned,
    }: GrowIn<'_>,
    through: &[NodeId],
    mut roots: Vec<NodeId>,
    bare: bool,
) -> Vec<NodeId> {
    loop {
        let d = slice(m, ix, f, &roots, through, pinned);
        let dset: FxHashSet<NodeId> = d.iter().copied().collect();
        // A closure with an outer term in this slice (or one this
        // function carries) is a value of the slice: each instance
        // makes its own. Rule R-FN-BIRTH: so is every nested function
        // value, captures or not: each evaluation of a function
        // expression or declaration makes a new function object with
        // its own properties and own `.prototype` (ECMA-262 15.2.4,
        // 15.2.5 -> 10.2.3 OrdinaryFunctionCreate, 10.2.5
        // MakeConstructor).
        let mut more = false;
        for &g in &lex.children[f as usize] {
            let has_outer = capt
                .get(&g)
                .is_some_and(|v| v.iter().any(|x| dset.contains(x) || all.contains_key(x)));
            if !has_outer && !bare {
                continue;
            }
            for &cv in cvs.get(&g).map(|v| v.as_slice()).unwrap_or(&[]) {
                if !roots.contains(&cv) {
                    roots.push(cv);
                    more = true;
                }
            }
        }
        // Rule KEYBIRTH: what a body keyed by a parameter (its runs per
        // key value: REQLIT, M3) births and hands to a call its key
        // selects (`e[t](a, a.exports, req)`: a call a slice node names)
        // is a value of the slice: each run births its own, as each call
        // of the body makes a fresh one, and its own callee fills it.
        if keyed.contains(&f) {
            for h in key_birth_roots(m, ix, f, &dset, pinned) {
                if !roots.contains(&h) {
                    roots.push(h);
                    more = true;
                }
            }
        }
        if !more {
            break d;
        }
    }
}

/// The candidates and what is known of them.
struct PlanIn<'a> {
    cand: &'a [bool],
    cvs: &'a FxHashMap<FnIdx, Vec<NodeId>>,
    caps: &'a [(NodeId, Vec<FnIdx>)],
    births: &'a FxHashMap<FnIdx, Vec<Birth>>,
    pinned: &'a FxHashSet<NodeId>,
}

fn plan(
    m: &Model,
    ix: &Index,
    lex: &Lex,
    PlanIn {
        cand,
        cvs,
        caps,
        births,
        pinned,
    }: PlanIn<'_>,
) -> Plan {
    // Captured nodes each function carries (its own captures and those of
    // closures nested in it), owned by an enclosing function.
    let mut capt: FxHashMap<FnIdx, Vec<NodeId>> = FxHashMap::default();
    for (x, chain) in caps {
        if pinned.contains(x) {
            continue;
        }
        for &p in chain {
            capt.entry(p).or_default().push(*x);
        }
    }
    for v in capt.values_mut() {
        v.sort_unstable();
        v.dedup();
    }
    let none: Vec<NodeId> = Vec::new();
    let keyed = key_indexed_bodies(m);
    // 1. Slices, enclosing functions first (outer terms are their nodes).
    let mut order: Vec<FnIdx> = (0..m.funcs.len() as FnIdx)
        .filter(|&f| cand[f as usize])
        .collect();
    order.sort_by_key(|&f| (lex.depth[f as usize], f));
    let mut slices: FxHashMap<FnIdx, Vec<NodeId>> = FxHashMap::default();
    let mut all_dof: FxHashMap<NodeId, FnIdx> = FxHashMap::default();
    // Rule FN-SIBLING-SITE: the slices without R-FN-BIRTH's capture-free
    // roots, and the slice nodes only those roots reach.
    let mut all_nb: FxHashMap<NodeId, FnIdx> = FxHashMap::default();
    let mut bare_only: FxHashSet<NodeId> = FxHashSet::default();
    for &f in &order {
        let through: Vec<NodeId> = capt
            .get(&f)
            .unwrap_or(&none)
            .iter()
            .copied()
            .filter(|x| all_dof.contains_key(x))
            .collect();
        // A body with no interface term is never instanced (module and
        // initializer bodies run once, unattributed): it keeps no slice.
        // A body whose nested closure captures an enclosing slice's node
        // has one: each instance makes that closure from its own context,
        // even when none of its own nodes derives from the capture
        // (`() => () => x`; before design §14.2 rule 1, the arrow's
        // captured `this` gave it a slice by accident).
        let carries = lex.children[f as usize].iter().any(|g| {
            capt.get(g)
                .is_some_and(|v| v.iter().any(|x| all_dof.contains_key(x)))
        });
        // Rule R-ENV-RUN: what a closure captures from the frame of a
        // closure maker is a value of the slice, whatever initializes it
        // (`let c;`, `let c = 0`) and whoever writes it. Each call of the
        // maker has its own environment record, so its own binding
        // (ECMA-262 10.2.1.1 PrepareForOrdinaryCall step 7, 9.1.2.4
        // NewFunctionEnvironment): the closures of one run share it, those
        // of another run do not see it. It is an interface term of its own:
        // a maker without a parameter or a `this` (`() => { let c; .. }`)
        // has runs too.
        let maker = results_in_own_closure(m, ix, lex, &capt, cvs, f);
        let env: Vec<NodeId> = caps
            .iter()
            .filter(|_| maker && !m.env_run_off)
            .map(|&(x, _)| x)
            .filter(|x| m.node_fn[*x as usize] == f && !pinned.contains(x))
            .collect();
        if !carries && env.is_empty() && slice(m, ix, f, &[], &through, pinned).is_empty() {
            continue;
        }
        // A literal this body births is a value of the slice.
        let mut roots: Vec<NodeId> = Vec::new();
        for b in births.get(&f).map(|v| v.as_slice()).unwrap_or(&[]) {
            if !b.holders.iter().any(|x| pinned.contains(x)) {
                roots.extend(b.holders.iter().copied());
            }
        }
        // What a closure captures from this frame and a call here
        // initializes (`const map = new Map()` in memoizeOne) is a value of
        // the slice too: each instance makes its own, as it births its own
        // literals. The call joins the slice through its callee holder, so
        // every instance runs its own copy and births under its own lexical
        // context (rule C, design §10).
        // This is a closure maker's body only: its runs are the ones rule C
        // splits per call site. Any other body runs once per program site
        // already (kind 0) or once for all; an own copy there only doubles
        // its closures (the instance's and the shared body's), and a reader
        // that is not per instance (a method of a class the body declares)
        // then calls both copies, which merges what the runs kept apart
        // (awfy cd.js, a CJS module body: RLC6).
        roots.extend(env.iter().copied());
        for (x, _) in caps.iter().filter(|_| maker) {
            if m.node_fn[*x as usize] != f || pinned.contains(x) {
                continue;
            }
            for &y in ix.preds.get(x).map(|v| v.as_slice()).unwrap_or(&[]) {
                for &k in ix.calls_of.get(&y).map(|v| v.as_slice()).unwrap_or(&[]) {
                    if m.calls[k as usize].ret != y {
                        continue;
                    }
                    for &(h, _) in ix.call_refs.get(&k).map(|v| v.as_slice()).unwrap_or(&[]) {
                        if m.node_fn[h as usize] == f {
                            roots.push(h);
                        }
                    }
                }
            }
        }
        // The active function object of a body with outer terms carries
        // the environment of the run: a value of the slice.
        if !through.is_empty() {
            roots.extend(m.active_fn.get(&f).into_iter().flatten().copied());
        }
        // Rule M1: what a clause of the body's switch on a parameter makes
        // is a value of the slice: each run of one string constant has its
        // own copy of the clauses it reaches (`Summary::switch`).
        if m.switch_runs.contains_key(&f) {
            let own = |x: NodeId| {
                (x as usize) < m.node_fn.len() && m.node_fn[x as usize] == f && !pinned.contains(&x)
            };
            let mut more: Vec<NodeId> = Vec::new();
            more.extend(m.cons_reach.keys().map(|&(h, _)| h));
            more.extend(m.edge_reach.keys().flat_map(|&(a, b)| [a, b]));
            more.extend(m.call_reach.keys().map(|&k| m.calls[k as usize].ret));
            more.retain(|&x| own(x));
            more.sort_unstable();
            more.dedup();
            roots.extend(more);
        }
        let roots0 = if m.fnbirth_off {
            Vec::new()
        } else {
            roots.clone()
        };
        let d = grow(
            m,
            ix,
            GrowIn {
                lex,
                f,
                capt: &capt,
                cvs,
                all: &all_dof,
                keyed: &keyed,
                pinned,
            },
            &through,
            roots,
            !m.fnbirth_off,
        );
        // Rule FN-SIBLING-SITE: the slice as it is without R-FN-BIRTH's
        // capture-free roots (the slice of every closure without outer
        // terms in it, `!has_outer`). A node only those roots reach holds,
        // of this slice's values, only function objects of capture-free
        // children: their runs read nothing of this run (no term of its
        // frame), so a call on such a node keeps the per-site run a plain
        // call has (NESTED-SITE-RUN, SHARED-SITE-RUN), as before the rule.
        if !m.fnbirth_off {
            let through_nb: Vec<NodeId> = capt
                .get(&f)
                .unwrap_or(&none)
                .iter()
                .copied()
                .filter(|x| all_nb.contains_key(x))
                .collect();
            let carries_nb = lex.children[f as usize].iter().any(|g| {
                capt.get(g)
                    .is_some_and(|v| v.iter().any(|x| all_nb.contains_key(x)))
            });
            let d_nb = if !carries_nb
                && env.is_empty()
                && slice(m, ix, f, &[], &through_nb, pinned).is_empty()
            {
                Vec::new()
            } else {
                grow(
                    m,
                    ix,
                    GrowIn {
                        lex,
                        f,
                        capt: &capt,
                        cvs,
                        all: &all_nb,
                        keyed: &keyed,
                        pinned,
                    },
                    &through_nb,
                    roots0,
                    false,
                )
            };
            let nb: FxHashSet<NodeId> = d_nb.iter().copied().collect();
            for &x in &d_nb {
                all_nb.insert(x, f);
            }
            bare_only.extend(d.iter().copied().filter(|x| !nb.contains(x)));
        }
        if !d.is_empty() {
            for &x in &d {
                all_dof.insert(x, f);
            }
            slices.insert(f, d);
        }
    }
    let mut fs: Vec<FnIdx> = slices.keys().copied().collect();
    fs.sort_unstable();
    // 2. Entries; refusals until none are new (a refused function's slice
    //    is plain nodes for every other summary).
    let mut refused: FxHashSet<FnIdx> = FxHashSet::default();
    let mut why: FxHashMap<FnIdx, String> = FxHashMap::default();
    // The computed stores into each object node (`Cons::StoreIndexed` on
    // the key, by its `o`): the hole marks they derive on the object
    // (`IndexHole`, `IndexKept`) are relays a run rebuilds from its own
    // copy of the store.
    let mut indexed_into: FxHashMap<NodeId, Vec<(NodeId, u32)>> = FxHashMap::default();
    for (x, nd) in m.nodes.iter().enumerate() {
        for (i, c) in nd.cons.iter().enumerate() {
            if let Cons::StoreIndexed { o, .. } = *c {
                indexed_into
                    .entry(o)
                    .or_default()
                    .push((x as NodeId, i as u32));
            }
        }
    }
    loop {
        let mut dof: FxHashMap<NodeId, FnIdx> = FxHashMap::default();
        for &f in &fs {
            if !refused.contains(&f) {
                for &x in &slices[&f] {
                    dof.insert(x, f);
                }
            }
        }
        let mut outer: FxHashMap<FnIdx, Vec<NodeId>> = FxHashMap::default();
        for &f in &fs {
            if refused.contains(&f) {
                continue;
            }
            let v: Vec<NodeId> = capt
                .get(&f)
                .unwrap_or(&none)
                .iter()
                .copied()
                .filter(|x| dof.get(x).is_some_and(|&o| o != f && lex.encloses(o, f)))
                .collect();
            outer.insert(f, v);
        }
        let mut entries: FxHashMap<FnIdx, Entries> = FxHashMap::default();
        let mut bad_now: FxHashSet<FnIdx> = FxHashSet::default();
        for &f in &fs {
            if refused.contains(&f) {
                continue;
            }
            let d = &slices[&f];
            let oset: FxHashSet<NodeId> = outer[&f].iter().copied().collect();
            let mut bad = false;
            let note = |w: String, bad: &mut bool, why: &mut FxHashMap<FnIdx, String>| {
                *bad = true;
                why.entry(f).or_insert(w);
            };
            let mut cons: Vec<(NodeId, u32)> = Vec::new();
            let mut cons_seen: FxHashSet<(NodeId, u32)> = FxHashSet::default();
            let mut calls: Vec<CallId> = Vec::new();
            let mut calls_seen: FxHashSet<CallId> = FxHashSet::default();
            let mut run_calls: FxHashSet<CallId> = FxHashSet::default();
            let mut inner_calls: FxHashSet<CallId> = FxHashSet::default();
            let mut consider = |h: NodeId,
                                i: u32,
                                held: bool,
                                bad: &mut bool,
                                why: &mut FxHashMap<FnIdx, String>,
                                bad_now: &mut FxHashSet<FnIdx>,
                                cons: &mut Vec<(NodeId, u32)>| {
                let c = &m.nodes[h as usize].cons[i as usize];
                if !held && !gen_kind(c) {
                    return;
                }
                match disposition(m, lex, &dof, &oset, f, h, c) {
                    // SITEW: eager generation may already have applied
                    // Accessor to the template closure. Its derived install
                    // carries that template token. Replay the generating
                    // constraint instead, with each run's own closure and
                    // holder. Both endpoints must belong to this slice.
                    Ok(true)
                        if matches!(*c, Cons::AccessorInstall { key, setter, from, .. }
                        if dof.get(&from) == Some(&f)
                        && dof.get(&h) == Some(&f)
                        && m.nodes[from as usize].cons.iter().any(|rule| {
                            matches!(*rule, Cons::Accessor { holder, key: k, setter: s }
                                if holder == h && k == key && s == setter)
                        })) => {}
                    // A hole mark the body's own computed store derived on
                    // its object: each run's copy of that store derives it
                    // on the run's copy of the object from the run's own key
                    // (`Cons::StoreIndexed` in `solve/apply/keyed/indexed.rs`).
                    Ok(true)
                        if matches!(
                            c,
                            Cons::IndexHole | Cons::IndexHoleIn { .. } | Cons::IndexKept
                        ) && indexed_into.get(&h).is_some_and(|v| {
                            v.iter().any(|&(x, j)| {
                                let sc = &m.nodes[x as usize].cons[j as usize];
                                disposition(m, lex, &dof, &oset, f, x, sc) == Ok(true)
                            })
                        }) => {}
                    Ok(true) => {
                        if !gen_kind(c) {
                            *bad = true;
                            why.entry(f).or_insert_with(|| {
                                format!("solver rule {} on {}", c.kind_name(), m.labels[h as usize])
                            });
                        }
                        if cons_seen.insert((h, i)) {
                            cons.push((h, i));
                        }
                        let (_, ks) = cons_fields(c);
                        run_calls.extend(ks);
                    }
                    Ok(false) => {
                        let (_, ks) = cons_fields(c);
                        inner_calls.extend(ks);
                    }
                    Err(a) => {
                        *bad = true;
                        why.entry(f)
                            .or_insert_with(|| "touches another summarized slice".into());
                        bad_now.insert(a);
                    }
                }
            };
            for &x in d {
                for i in 0..m.nodes[x as usize].cons.len() {
                    consider(
                        x,
                        i as u32,
                        true,
                        &mut bad,
                        &mut why,
                        &mut bad_now,
                        &mut cons,
                    );
                }
                if let Some(rs) = ix.refs.get(&x) {
                    for &(h, i) in rs {
                        if dof.get(&h) == Some(&f) {
                            continue;
                        }
                        consider(h, i, false, &mut bad, &mut why, &mut bad_now, &mut cons);
                    }
                }
                let node = &m.nodes[x as usize];
                let preds = ix.preds.get(&x).map(|v| v.as_slice()).unwrap_or(&[]);
                for &y in node.succ.iter().chain(preds) {
                    if let Role::Other(a) = role(lex, &dof, &oset, f, y) {
                        note(
                            "touches another summarized slice".into(),
                            &mut bad,
                            &mut why,
                        );
                        bad_now.insert(a);
                    }
                }
                if let Some(cs) = ix.calls_of.get(&x) {
                    for &k in cs {
                        if calls_seen.insert(k) {
                            calls.push(k);
                        }
                        if let Some(rs) = ix.call_refs.get(&k) {
                            for &(h, i) in rs {
                                if dof.get(&h) == Some(&f) {
                                    continue;
                                }
                                consider(h, i, false, &mut bad, &mut why, &mut bad_now, &mut cons);
                            }
                        }
                    }
                }
            }
            for &(h, i) in &cons {
                let (_, ks) = cons_fields(&m.nodes[h as usize].cons[i as usize]);
                for k in ks {
                    if calls_seen.insert(k) {
                        calls.push(k);
                    }
                }
            }
            // A call only a nested closure's rule runs is that closure's.
            calls.retain(|k| run_calls.contains(k) || !inner_calls.contains(k));
            for &k in &calls {
                for y in call_nodes(&m.calls[k as usize]) {
                    if let Role::Other(a) = role(lex, &dof, &oset, f, y) {
                        note(
                            "touches another summarized slice".into(),
                            &mut bad,
                            &mut why,
                        );
                        bad_now.insert(a);
                    }
                }
                if !run_calls.contains(&k) && ix.named.contains(&k) {
                    note(format!("call {k} run by no rule"), &mut bad, &mut why);
                }
            }
            if bad {
                bad_now.insert(f);
            }
            entries.insert(f, Entries { cons, calls });
        }
        let before = refused.len();
        for f in bad_now {
            if slices.contains_key(&f) {
                refused.insert(f);
            }
        }
        if refused.len() == before {
            return Plan {
                slices,
                dof,
                outer,
                refused,
                why,
                entries,
                bare_only,
            };
        }
    }
}

/// Builds every summary and marks the observation layer. Returns the
/// observation nodes that are plain callee holders still (rule
/// FN-SIBLING-SITE): slice nodes only R-FN-BIRTH's capture-free closure
/// values reach, outside every literal born per instance, and the DEADARM
/// gate copies of plain callee holders (rule R-GATE-CALLEE).
pub(super) fn build_summaries(m: &mut Model) -> FxHashSet<NodeId> {
    if m.map_obj_keys {
        m.sum.key_params = super::key_runs::key_params(m);
    }
    let ix = build_index(m);
    let lex = Lex::new(m);
    let cand: Vec<bool> = m
        .funcs
        .iter()
        .map(|fi| !fi.no_summary && fi.arguments_per_run())
        .collect();
    // Closure values: the generation node holding a closure's token in its
    // parent's body.
    let mut cvs: FxHashMap<FnIdx, Vec<NodeId>> = FxHashMap::default();
    for n in 0..m.nodes.len() {
        let o = m.node_fn[n];
        if o == NO_FN || m.nodes[n].pts.is_empty() {
            continue;
        }
        for t in m.nodes[n].pts.to_sorted() {
            if let TokKind::Func(g, _) = m.toks[t as usize]
                && lex.parent[g as usize] == o
            {
                cvs.entry(g).or_default().push(n as NodeId);
            }
        }
    }
    let births = literal_births(m, &cand);
    // Capture chains: the capturing function up to (not including) the
    // node's owner. A node whose chain leaves the owner's nesting, or runs
    // through a function that cannot be summarized, stays shared.
    let mut capv: Vec<(NodeId, FnIdx)> = m.captures.iter().copied().collect();
    capv.sort_unstable();
    let mut caps: Vec<(NodeId, Vec<FnIdx>)> = Vec::new();
    let mut pinned: FxHashSet<NodeId> = FxHashSet::default();
    for (x, h) in capv {
        let o = m.node_fn[x as usize];
        if o == NO_FN {
            continue;
        }
        let mut chain = Vec::new();
        let mut p = h;
        let mut nested = true;
        while p != o {
            if p == NO_FN {
                nested = false;
                break;
            }
            chain.push(p);
            p = lex.parent[p as usize];
        }
        if !nested || chain.iter().any(|&p| !cand[p as usize]) {
            pinned.insert(x);
        }
        caps.push((x, chain));
    }
    // A captured node whose chain holds a refused function stays shared
    // too (that function's rules run in the shared body): re-plan.
    let mut rounds = 0;
    let pl = loop {
        rounds += 1;
        let pl = plan(
            m,
            &ix,
            &lex,
            PlanIn {
                cand: &cand,
                cvs: &cvs,
                caps: &caps,
                births: &births,
                pinned: &pinned,
            },
        );
        let mut add = Vec::new();
        for (x, chain) in &caps {
            if pinned.contains(x) || !pl.dof.contains_key(x) {
                continue;
            }
            let h = chain.first().copied();
            let broken = chain
                .iter()
                .any(|&p| pl.refused.contains(&p) || (Some(p) != h && !pl.slices.contains_key(&p)));
            if broken {
                add.push(*x);
            }
        }
        if add.is_empty() {
            break pl;
        }
        pinned.extend(add);
    };
    let Plan {
        slices,
        dof,
        outer,
        refused,
        why,
        entries,
        mut bare_only,
    } = pl;
    let mut fs: Vec<FnIdx> = slices.keys().copied().collect();
    fs.sort_unstable();
    // 3. Summaries.
    let mut nsum = 0usize;
    let mut size = 0usize;
    let mut nouter = 0usize;
    let mut nclos = 0usize;
    let mut obs_toks: Vec<(Tok, Vec<NodeId>)> = Vec::new();
    for &f in &fs {
        if refused.contains(&f) {
            continue;
        }
        let (input, observations) = batch_body_input(
            m,
            f,
            BodyPlan {
                slices: &slices,
                outer: &outer,
                entries: &entries,
                births: &births,
                lex: &lex,
                ix: &ix,
                dof: &dof,
                cvs: &cvs,
                refused: &refused,
            },
        );
        let s = encode_body(input, &m.binding_reads, !m.arm_copy_off);
        obs_toks.extend(observations);
        let e = &entries[&f];
        let of = &outer[&f];
        size += s.edges.len() + s.cons.len() + s.calls.len() + s.seeds.len();
        nsum += 1;
        nouter += s.outer.len();
        nclos += s.closures.len();
        for &k in &e.calls {
            m.sum.templates.insert(k);
        }
        if !of.is_empty() {
            m.sum.outer_of.insert(f, of.clone());
        }
        m.sum.of.insert(f, Rc::new(s));
    }
    // 3b. Composition over the static call graph, callee SCCs first.
    let obs_of = |g: FnIdx, m: &Model| -> Vec<NodeId> {
        m.funcs[g as usize]
            .params
            .iter()
            .chain(std::iter::once(&m.funcs[g as usize].this))
            .map(|&p| if dof.get(&p) == Some(&g) { p } else { NO_NODE })
            .collect()
    };
    let (ncomposed, nsccs) = compose(m, &obs_of);
    // The parameter bindings of every function: an edge into one is a call
    // passing an argument (rule M3, `keyed_param`).
    let param_nodes: FxHashSet<NodeId> = m
        .funcs
        .iter()
        .flat_map(|g| g.params.iter().copied())
        .collect();
    // Rule R-ARGS-KEY: the summarized functions whose `arguments` object
    // holds argument i at index i alone (rule ARGS-POS, `args_exact_tmpls`):
    // unmapped (strict code, ECMA-262 10.4.4.6), or mapped with no formal
    // to alias (10.4.4.7 maps the indices below the formals' count only).
    // Only a function's OWN object: an arrow has none (10.2.11 step 15), its
    // `arguments` is the enclosing function's, captured, which
    // `args_index_reads` refuses.
    let args_fn: FxHashMap<FnIdx, NodeId> = if !m.argskey_off {
        m.sum
            .of
            .keys()
            .filter_map(|&f| {
                let fi = &m.funcs[f as usize];
                let (a, strict) = fi.arguments?;
                (strict || fi.params.is_empty()).then_some((f, a))
            })
            .collect()
    } else {
        Default::default()
    };
    for (f, s) in m.sum.of.iter_mut() {
        let s = Rc::make_mut(s);
        bind_written_params(s);
        s.rel = relative_params(s);
        s.called = called_param(s);
        s.switch = switch_param(s, m.switch_runs.get(f));
        // Rule M3: a parameter used only as a computed key runs per string
        // value, as a switch parameter does, with no clauses to select.
        let mut m3 = None;
        if s.switch.is_none() && s.called.is_none() {
            // Rule R-ARGS-KEY: a constant-index read `arguments[j]` of an
            // index-exact `arguments` object that nothing writes or lets out
            // is argument j for the whole run (10.4.4.6 step 6 creates index
            // j from argumentsList[j]), so rule M3 / KEY-ARG keys the run by
            // it exactly as by parameter j (Effect's method-called
            // `Context.Reference`: `init(arguments[0], arguments[1])`).
            let areads = match args_fn.get(f) {
                Some(&a) => args_index_reads(s, a, &m.atoms, &m.nodes, &m.labels),
                None => Vec::new(),
            };
            if let Some((j, k, gated)) = keyed_param(s, &param_nodes, &areads, &m.own_flow) {
                s.switch = Some((j, Vec::new()));
                m3 = Some((k, gated));
            }
        }
        // Rule REQLIT: a parameter used as a computed key runs per Number
        // literal (`Summary::numkey`).
        if s.switch.is_none() && s.called.is_none() {
            s.numkey = num_key_param(s);
            // Rule R-KEY-RESULT: a parameter that becomes part of the
            // returned text runs per argument text. A body keyed by a
            // Number of another parameter keeps that key.
            if m.ret_key_sabotage != RetKeySabotage::Off
                && let Some(j) = ret_sum_param(s, &m.funcs[*f as usize], m.ret_key_sabotage)
                && s.numkey.is_none_or(|i| i == j)
            {
                s.switch = Some((j, Vec::new()));
                s.ret_key = s.numkey.take().is_none();
            }
        }
        let keyed = match &s.switch {
            Some((j, labels)) if labels.is_empty() && s.called.is_none() => Some(*j),
            _ => s.numkey,
        }
        .filter(|_| !s.ret_key);
        match m3 {
            // Rule M3's copies (`keyed_param`), the gated ones apart.
            Some((k, gated)) => {
                for (x, g) in k.into_iter().zip(gated) {
                    match g {
                        true => s.key_gated.push(x),
                        false => s.key_copies.push(x),
                    }
                }
            }
            None => {
                s.key_copies = keyed.map_or(Vec::new(), |j| param_copies(s, s.params[j as usize]))
            }
        }
        if s.switch.is_none() {
            s.edge_reach = Default::default();
            s.cons_reach = Vec::new();
            s.call_reach = Vec::new();
        }
    }
    let size_after: usize = m
        .sum
        .of
        .values()
        .map(|s| s.edges.len() + s.cons.len() + s.calls.len() + s.seeds.len())
        .sum();
    // 4. Observation layer: the slice nodes of summarized functions, and the
    //    nodes of literal template tokens born per instance.
    let nlit = obs_toks.len();
    bare_only.retain(|x| dof.contains_key(x));
    for (t, own) in obs_toks {
        m.obs_toks.insert(t);
        for n in own {
            bare_only.remove(&n);
            m.nodes[n as usize].obs = true;
        }
    }
    for &f in &fs {
        if refused.contains(&f) {
            continue;
        }
        for &x in &slices[&f] {
            m.nodes[x as usize].obs = true;
        }
    }
    for &f in &fs {
        if refused.contains(&f) {
            continue;
        }
        for &x in &slices[&f] {
            let keep: Vec<bool> = {
                let node = &m.nodes[x as usize];
                node.succ.iter().map(|&y| m.nodes[y as usize].obs).collect()
            };
            m.prune_successors(x, &keep);
        }
    }
    if m.explain {
        let mut v: Vec<_> = refused.iter().copied().collect();
        v.sort_unstable();
        for f in v {
            let w = why
                .get(&f)
                .map_or("touched by another summarized slice", |s| s.as_str());
            eprintln!(
                "perry: wpfacts explain: summary refused {}: {w}",
                m.funcs[f as usize].name
            );
        }
    }
    m.sum.stats = format!(
        "summaries {} of {} candidates ({} refused), size {}, outer terms {}, closure values {}, literal births {}, shared captures {}, plans {}, composed {} calls over {} SCCs, size {}",
        nsum,
        fs.len(),
        refused.len(),
        size,
        nouter,
        nclos,
        nlit,
        pinned.len(),
        rounds,
        ncomposed,
        nsccs,
        size_after
    );
    let mut plain = bare_only;
    if !m.gate_callee_off {
        add_gate_callees(m, &mut plain);
    }
    plain
}

/// Rule R-GATE-CALLEE (ECMA-262 14.6.2: an `if` runs the arm its test
/// selects; 13.3.6.1 EvaluateCall: the callee is what the reference holds
/// then). A read of a name inside an arm is a gate copy (`Gen::live_gate`),
/// a slice node because the arm's `live` node is per run; its values are its
/// source's. If the source, followed through the gate copies, is a plain
/// callee holder (no observation node, or one in `plain`), the call names
/// the same functions in every run that reaches the arm: it is a site of its
/// caller's run, as the call outside the arm is. The cells the callee reads
/// are named by the function object (10.2.1.1 PrepareForOrdinaryCall), not
/// by the call. A gate copy of a parameter stays keyed as the parameter is.
fn add_gate_callees(m: &Model, plain: &mut FxHashSet<NodeId>) {
    let mut gates: Vec<NodeId> = Vec::new();
    for (&g, src) in &m.gate_src {
        if src.live.is_none() || !m.nodes[g as usize].obs {
            continue;
        }
        let mut s = src.from;
        while let Some(x) = m.gate_src.get(&s) {
            debug_assert!(x.from < s, "a gate copy is made after its source");
            s = x.from;
        }
        if !m.nodes[s as usize].obs || plain.contains(&s) {
            gates.push(g);
        }
    }
    plain.extend(gates);
}

/// A parameter the body writes (`x = x.parent`, a default value, a
/// destructuring) gets a binding of its own: a fresh slot the calls write,
/// which holds the argument marker and feeds the variable. The variable
/// then holds the marker and what the body put there (`x.parent`) as tokens
/// of one family, each the caller's at the result (DECISIONS 44 (b)),
/// instead of the parameter node's marker standing for both.
fn bind_written_params(s: &mut Summary) {
    let written = written_slots(s);
    for i in 0..s.params.len() {
        let p = s.params[i];
        if is_slot(p) && written.contains(&p) {
            let b = SLOT | s.nslots;
            s.nslots += 1;
            s.orig.push(NO_NODE);
            s.edges.push((b, p));
            s.params[i] = b;
        }
    }
}

/// Per parameter of summary `s`: a slot only the calls write (DECISIONS 44
/// (b)); after `bind_written_params` every slot parameter is one. A
/// parameter that is not a slot (a captured parameter's node) is not.
/// The first parameter the body only calls: no edge, rule, call result or
/// seed writes it (`rel`: never assigned; a body with `arguments` has no
/// summary, a direct eval writes its locals), it carries only the rules of
/// a plain call of it (`Cons::Call`: it is the callee; `Cons::Raise`: where
/// what that call throws goes) and is no operand of anything
/// else: never copied, stored, passed on, returned or captured. The run's
/// result then depends on which function the call passes and on nothing
/// else of that argument (`Model::called_val`).
/// Rule M1: the switch generation found on parameter `j`
/// (`Model::switch_runs`) when the parameter is a slot nothing of the body
/// writes (`rel`) and no other interface term, and the body has no called
/// parameter (one value per run).
fn switch_param(
    s: &Summary,
    w: Option<&(u32, Vec<Option<crate::model::Atom>>)>,
) -> Option<(u32, Vec<Option<crate::model::Atom>>)> {
    let (j, labels) = w?;
    let p = *s.params.get(*j as usize)?;
    let alone = s
        .params
        .iter()
        .enumerate()
        .all(|(i, &q)| i == *j as usize || q != p);
    (s.called.is_none()
        && is_slot(p)
        && s.rel.get(*j as usize).is_some_and(|&r| r)
        && alone
        && !s.seeds.iter().any(|(sl, ..)| SLOT | *sl == p)
        && ![s.ret, s.this, s.rest].contains(&p))
    .then(|| (*j, labels.clone()))
}

/// Rule M3: a parameter the body uses only as the key of computed reads
/// and stores (`IdxLoad`, `StoreIndexed`), as call arguments and as a
/// receiver of reads and method calls, never written, stored, returned or
/// captured: what each run reads or writes
/// depends on that key's string alone (ECMA-262 7.1.19 ToPropertyKey, 10.2.1
/// binding; an argument passes the string itself). GLTFLoader
/// `GLTFRegistry.get(key)`, `add(key, object)`; three.js `Cache.get(key)`,
/// `add(key, file)` (`isBlobURL(key)`).
/// Rule REQLIT (`Summary::numkey`): the first parameter that is the key
/// node itself of a computed read or store of the body, never written
/// (`rel`), no other parameter's binding and not the result, `this` or the
/// rest. Any other use of it is exact in a run of one Number: the run's
/// parameter holds that Number alone.
fn num_key_param(s: &Summary) -> Option<u32> {
    (0..s.params.len())
        .find(|&j| {
            let p = s.params[j];
            is_slot(p)
                && s.rel.get(j).is_some_and(|&r| r)
                && ![s.ret, s.this, s.rest].contains(&p)
                && !s.params.iter().enumerate().any(|(i, &q)| i != j && q == p)
                && s.cons.iter().any(|(h, c)| match c {
                    Cons::IdxLoad { idx, .. } | Cons::IdxOwnLoad { idx, .. } => *idx == p,
                    Cons::StoreIndexed { .. } => *h == p,
                    _ => false,
                })
        })
        .map(|j| j as u32)
}

/// Rule REQLIT (`Summary::key_copies`): parameter slot `p` and the local
/// slots only the set writes, transitively (no parameter, result, `this`
/// or rest).
fn param_copies(s: &Summary, p: NodeId) -> Vec<NodeId> {
    let mut k = vec![p];
    let mut i = 0;
    while i < k.len() {
        let x = k[i];
        i += 1;
        for &(a, b) in &s.edges {
            if a != x
                || k.contains(&b)
                || !is_slot(b)
                || s.params.contains(&b)
                || [s.ret, s.this, s.rest].contains(&b)
                || s.edges.iter().any(|&(c, d)| d == b && !k.contains(&c))
            {
                continue;
            }
            k.push(b);
        }
    }
    k
}

fn keyed_param(
    s: &Summary,
    param_nodes: &FxHashSet<NodeId>,
    areads: &[(u32, NodeId, usize)],
    own_flow: &FxHashSet<NodeId>,
) -> Option<(u32, Vec<NodeId>, Vec<bool>)> {
    // Rule R-RET-OWN: a rule that hands the key back to the caller
    // (`return g(key)`) is no other use of it. The run's parameter holds the
    // one key, and so does what the call gets back (ECMA-262 10.2.1.3).
    let handed = |c: &Cons| {
        let (Cons::Guard { dst, .. } | Cons::Meet { dst, .. }) = c else {
            return false;
        };
        is_slot(*dst)
            && s.orig
                .get((*dst & !SLOT) as usize)
                .is_some_and(|o| own_flow.contains(o))
    };
    // The parameter and the locals only it writes (the body's binding of
    // the parameter is a copy of it): each is a key and nothing else.
    // `gated[i]`: copy `k[i]` holds the key through an `if` arm's gate.
    let copies_of = |p: NodeId| -> Option<(Vec<NodeId>, Vec<bool>)> {
        let mut k = vec![p];
        let mut gated = vec![false];
        let mut i = 0;
        while i < k.len() {
            let x = k[i];
            let gx = gated[i];
            i += 1;
            for &(a, b) in &s.edges {
                if a != x || k.contains(&b) {
                    continue;
                }
                // A known callee's parameter: the call passes the string.
                if !is_slot(b) && param_nodes.contains(&b) {
                    continue;
                }
                if !is_slot(b)
                    || s.params.contains(&b)
                    || [s.ret, s.this, s.rest].contains(&b)
                    || s.edges.iter().any(|&(c, d)| d == b && !k.contains(&c))
                {
                    return None;
                }
                k.push(b);
                gated.push(gx);
            }
            // DEADARM: a read of the key inside an `if` arm is the arm's
            // gate (`Gen::live_gate`, ECMA-262 14.6.2): `Cons::Guard` passes
            // the key's values once the arm can run, nothing before. Its
            // node, written by nothing else, holds the key alone (ncc's
            // `finally { if (i) delete r[t] }`).
            for (_, c) in &s.cons {
                let Cons::Guard { from, dst, .. } = c else {
                    continue;
                };
                if *from != x || k.contains(dst) || handed(c) {
                    continue;
                }
                if !is_slot(*dst)
                    || s.params.contains(dst)
                    || [s.ret, s.this, s.rest].contains(dst)
                    || s.edges.iter().any(|&(_, d)| d == *dst)
                {
                    return None;
                }
                k.push(*dst);
                gated.push(true);
            }
        }
        Some((k, gated))
    };
    let param_ok = |j: usize| -> bool {
        let p = s.params[j];
        is_slot(p)
            && s.rel[j]
            && ![s.ret, s.this, s.rest].contains(&p)
            && !s.params.iter().enumerate().any(|(i, &q)| i != j && q == p)
    };
    // `skip`: the cons that writes `p` (the `arguments[j]` read), else MAX.
    let only_keyed = |p: NodeId, skip: usize| -> Option<(Vec<NodeId>, Vec<bool>)> {
        let (k, gated) = copies_of(p)?;
        if s.seeds.iter().any(|(sl, ..)| k.contains(&(SLOT | *sl)))
            || s.closures.iter().any(|(sl, _, terms, _)| {
                k.contains(&(SLOT | *sl)) || terms.iter().any(|t| k.contains(t))
            })
            || s.births.iter().any(|&(sl, _)| k.contains(&(SLOT | sl)))
        {
            return None;
        }
        let mut keyed = false;
        for (ci, (h, c)) in s.cons.iter().enumerate() {
            if ci == skip || handed(c) && !k.contains(h) {
                continue;
            }
            if k.contains(h) {
                match c {
                    Cons::StoreIndexed { .. } => keyed = true,
                    // ToPropertyKeys ToPrimitive: a runs key is one string.
                    Cons::Implicit {
                        proto: crate::model::Protocol::ToPrimitive,
                        ..
                    } => {}
                    Cons::Raise { .. } | Cons::HandRaise { .. } => {}
                    // The key as a receiver (`key.slice(i)`, `key.length`;
                    // three.js `isBlobURL(key)` composed into Cache.get/add):
                    // the read binds `this` to the same value and changes
                    // nothing of it (ECMA-262 7.3.2 GetV, 10.2.1), so the
                    // run's key is still that one value at every use. The
                    // call's result and operands are checked below.
                    Cons::MCall { .. } => {}
                    Cons::Load { dst, .. } | Cons::ExportsLoad { dst, .. } if !k.contains(dst) => {}
                    // `delete o[key]` (ncc's require drops the cache record
                    // of a factory that throws): it reads the key,
                    // ToPropertyKey, and deletes the one property that names
                    // (ECMA-262 13.5.1.2, 10.1.10); the key keeps its one
                    // value (DEL-KEY: by name under the run's key,
                    // `delete_keyed`).
                    Cons::DeleteKeyed { o, .. } if !k.contains(o) => {}
                    _ => return None,
                }
            } else if super::map::cons_fields(c).0.iter().any(|x| k.contains(x)) {
                match c {
                    Cons::IdxLoad { idx, dst, .. } if k.contains(idx) && !k.contains(dst) => {
                        keyed = true
                    }
                    // `o[key](...)` (ncc's `e[t](o, o.exports, require)`, the
                    // factory of module `t`): the call's callee is the read of
                    // that one key, ToPropertyKey of the key's one value
                    // (ECMA-262 13.3.2.1, 7.1.19), so it calls one method.
                    Cons::IdxMCall { idx, .. } if k.contains(idx) => keyed = true,
                    // The same delete's Proxy side (rule PXINV): the trap
                    // gets the key by value.
                    Cons::DeleteIdx { idx, .. } if k.contains(idx) => {}
                    // The gate of a copy (`copies_of`).
                    Cons::Guard { from, dst, .. } if k.contains(from) && k.contains(dst) => {}
                    _ => return None,
                }
            }
        }
        // An argument or receiver is passed by value (ECMA-262 10.2.1): a
        // key the run passes on is still that one value, the callee binds
        // its own copy. A spread, the call's result or its region is not a
        // key.
        for (_, cs) in &s.calls {
            if cs.spread.iter().any(|x| k.contains(x))
                || cs
                    .spread_pos
                    .is_some_and(|sp| k.contains(&sp.src) || k.contains(&sp.joined))
                || k.contains(&cs.ret)
                || k.contains(&cs.region)
            {
                return None;
            }
        }
        // Rule KEY-ARG (SKINBLD1): a key the body passes on unchanged as an
        // argument (`getDependencies( type ) { this.cache.get( type ) }`)
        // is that one value in the callee too (10.2.1), so the run is keyed
        // by it as the callee's is: a run per key entry (`called_val`,
        // `switch_vals`), finite (the entries are the program's literals
        // and the shapes made from them), and an argument that gains an
        // entry binds that entry's run as well (`settle_val_runs`).
        (keyed
            || s.calls
                .iter()
                .any(|(_, cs)| cs.args.iter().any(|x| k.contains(x))))
        .then_some((k, gated))
    };
    (0..s.params.len())
        .find_map(|j| {
            param_ok(j)
                .then(|| only_keyed(s.params[j], usize::MAX))
                .flatten()
                .map(|(k, g)| (j as u32, k, g))
        })
        // Rule R-ARGS-KEY: the slot an `arguments[j]` read writes is argument
        // j, keyed as parameter j would be. Only past the formals (j >= their
        // count: no parameter binding shares index j, mapped or not), and
        // only a slot that read alone writes (no edge, seed or other cons
        // into it: `only_keyed` refuses any other writer of the copies).
        .or_else(|| {
            areads.iter().find_map(|&(j, p, ci)| {
                let ok = is_slot(p)
                    && j as usize >= s.params.len()
                    && !s.params.contains(&p)
                    && ![s.ret, s.this, s.rest].contains(&p)
                    && !s.edges.iter().any(|&(_, d)| d == p)
                    && !s.seeds.iter().any(|(sl, ..)| SLOT | *sl == p);
                ok.then(|| only_keyed(p, ci))
                    .flatten()
                    .map(|(k, g)| (j, k, g))
            })
        })
}

/// Rule R-ARGS-KEY: the constant-index reads `arguments[j]` of the
/// function's own index-exact `arguments` object (local `a`) when the object
/// and its local copies are only read: (j, the read's dst slot, the read's
/// cons). Empty when anything stores into the object, passes it to a call
/// (incl. as receiver or spread), returns it, makes it `this`, or captures
/// it (an arrow or nested function sees the same object): then any read of
/// it may see another value, and the run is not keyed by it.
fn args_index_reads(
    s: &Summary,
    a: NodeId,
    atoms: &[String],
    nodes: &[crate::model::Node],
    labels: &crate::model::Labels,
) -> Vec<(u32, NodeId, usize)> {
    let ix = |x: NodeId| (x != NO_NODE && x & SLOT != 0).then_some((x & !SLOT) as usize);
    let Some(sl) = s.orig.iter().position(|&o| o == a) else {
        return Vec::new();
    };
    let root = SLOT | sl as u32;
    let mut set = vec![root];
    let mut i = 0;
    while i < set.len() {
        let x = set[i];
        i += 1;
        for &(e1, e2) in &s.edges {
            if e1 != x || set.contains(&e2) {
                continue;
            }
            if ix(e2).is_none()
                || s.params.contains(&e2)
                || [s.ret, s.this].contains(&e2)
                || s.edges
                    .iter()
                    .any(|&(c, d)| d == e2 && c != x && !set.contains(&c))
            {
                return Vec::new(); // copy edge
            }
            set.push(e2);
        }
    }
    if s.edges.iter().any(|&(c, d)| d == root && !set.contains(&c)) {
        return Vec::new(); // edge into arguments
    }
    if set.contains(&s.ret) || set.contains(&s.this) {
        return Vec::new(); // returned / this
    }
    if s.closures
        .iter()
        .any(|(c, _, terms, _)| set.contains(&(SLOT | *c)) || terms.iter().any(|t| set.contains(t)))
    {
        return Vec::new(); // captured
    }
    for (_, cs) in &s.calls {
        if matches!(cs.this, ThisArg::Node(x) if set.contains(&x))
            || cs.args.iter().chain(&cs.spread).any(|x| set.contains(x))
            || set.contains(&cs.ret)
        {
            return Vec::new(); // passed to a call
        }
    }
    let lit = |n: NodeId| -> Option<u32> {
        let n = match ix(n) {
            Some(i) => *s.orig.get(i)?,
            None => n,
        };
        if n == NO_NODE {
            return None;
        }
        let nd = &nodes[n as usize];
        (labels[n as usize] == "NUMLIT"
            && nd.range().lo == nd.range().hi
            && (0..=u32::MAX as i64).contains(&{ nd.range().lo }))
        .then_some(nd.range().lo as u32)
    };
    let mut reads = Vec::new();
    for (ci, (h, c)) in s.cons.iter().enumerate() {
        if set.contains(h) {
            match c {
                Cons::Load { key, dst, .. } | Cons::ExportsLoad { key, dst, .. }
                    if !set.contains(dst) =>
                {
                    if let crate::model::Key::Named(at) = key {
                        let t = &atoms[*at as usize];
                        if let Ok(j) = t.parse::<u32>()
                            && j.to_string() == *t
                        {
                            reads.push((j, *dst, ci));
                        }
                    }
                }
                Cons::IdxLoad { idx, dst, .. } if !set.contains(dst) && !set.contains(idx) => {
                    if let Some(j) = lit(*idx) {
                        reads.push((j, *dst, ci));
                    }
                }
                // The birth's own fields (10.4.4.6 steps 6-8: the elements,
                // `length`, @@iterator) are the argumentsList itself.
                Cons::Raise { .. } | Cons::HandRaise { .. } | Cons::BirthField { .. } => {}
                // A store, delete, call or any other use of the object.
                _ => return Vec::new(),
            }
        } else if super::map::cons_fields(c).0.iter().any(|x| set.contains(x)) {
            // The object as any other operand (a stored value, a key).
            return Vec::new();
        }
    }
    reads.sort();
    reads
}

fn called_param(s: &Summary) -> Option<u32> {
    let only_called = |j: usize| {
        let p = s.params[j];
        if !s.rel[j] || [s.ret, s.this, s.rest].contains(&p) {
            return false;
        }
        if s.params.iter().enumerate().any(|(i, &q)| i != j && q == p)
            || s.edges.iter().any(|&(a, b)| a == p || b == p)
            || s.seeds.iter().any(|(sl, ..)| SLOT | *sl == p)
            || s.closures
                .iter()
                .any(|(sl, _, terms, _)| SLOT | *sl == p || terms.contains(&p))
            || s.births.iter().any(|&(sl, _)| SLOT | sl == p)
        {
            return false;
        }
        let mut called = false;
        for (h, c) in &s.cons {
            if *h == p {
                // The call of it, and where what it throws goes.
                match c {
                    Cons::Call { .. } => called = true,
                    Cons::Raise { .. } | Cons::HandRaise { .. } => {}
                    _ => return false,
                }
            } else if super::map::cons_fields(c).0.contains(&p) {
                return false;
            }
        }
        for (_, cs) in &s.calls {
            let mut seen = false;
            super::map::map_call(cs, |x| {
                seen |= x == p;
                x
            });
            if seen {
                return false;
            }
        }
        called
    };
    (0..s.params.len())
        .find(|&j| only_called(j))
        .map(|j| j as u32)
}

fn relative_params(s: &Summary) -> Vec<bool> {
    let written = written_slots(s);
    s.params
        .iter()
        .map(|&p| is_slot(p) && !written.contains(&p))
        .collect()
}

/// The slots some edge, rule term, call result or seeded token names as a
/// destination: they may hold a value that no call passed.
fn written_slots(s: &Summary) -> FxHashSet<NodeId> {
    let mut written: FxHashSet<NodeId> = FxHashSet::default();
    for &(_, b) in &s.edges {
        written.insert(b);
    }
    for (h, c) in &s.cons {
        let (ns, _) = cons_fields(c);
        written.extend(ns.into_iter().filter(|x| x != h));
    }
    for (_, cs) in &s.calls {
        written.insert(cs.ret);
    }
    for (sl, toks, ..) in &s.seeds {
        if !toks.is_empty() {
            written.insert(SLOT | sl);
        }
    }
    written
}

/// Compatibility view of the existing whole-program plan. This is not a
/// body-local planner: refusals, capture ownership and solved seed snapshots
/// remain batch decisions until owned body generation replaces this adapter.
struct BodyPlan<'a> {
    slices: &'a FxHashMap<FnIdx, Vec<NodeId>>,
    outer: &'a FxHashMap<FnIdx, Vec<NodeId>>,
    entries: &'a FxHashMap<FnIdx, Entries>,
    births: &'a FxHashMap<FnIdx, Vec<Birth>>,
    lex: &'a Lex,
    ix: &'a Index,
    dof: &'a FxHashMap<NodeId, FnIdx>,
    cvs: &'a FxHashMap<FnIdx, Vec<NodeId>>,
    refused: &'a FxHashSet<FnIdx>,
}

fn batch_body_input(m: &Model, f: FnIdx, p: BodyPlan<'_>) -> (BodyInput, Vec<(Tok, Vec<NodeId>)>) {
    let BodyPlan {
        slices,
        outer,
        entries,
        births,
        lex,
        ix,
        dof,
        cvs,
        refused,
    } = p;
    let mut obs_toks = Vec::new();
    let d = &slices[&f];
    let of = &outer[&f];
    let oset: FxHashSet<NodeId> = of.iter().copied().collect();
    let e = &entries[&f];
    let mut slot: FxHashMap<NodeId, u32> = FxHashMap::default();
    for (i, &x) in d.iter().chain(of.iter()).enumerate() {
        slot.insert(x, i as u32);
    }
    let enc = |x: NodeId| match slot.get(&x) {
        Some(&i) if i < d.len() as u32 => Operand::Slot(i),
        Some(&i) => Operand::Environment(i - d.len() as u32),
        None => Operand::Absolute(x),
    };
    let mut callix: FxHashMap<CallId, u32> = FxHashMap::default();
    let mut s = BodyInput::new(d, of);
    // Rule M1: a body with a switch on a parameter keeps the reach masks.
    let sw = m.switch_runs.contains_key(&f);
    let er = |a: NodeId, b: NodeId| m.edge_reach.get(&(a, b)).copied().unwrap_or(REACH_ALL);
    for (i, &k) in e.calls.iter().enumerate() {
        callix.insert(k, i as u32);
        s.calls
            .push((k, BodyCall::capture(&m.calls[k as usize], enc)));
        if sw {
            s.call_reach
                .push(m.call_reach.get(&k).copied().unwrap_or(REACH_ALL));
        }
    }
    let kenc = |k: CallId| match callix.get(&k) {
        Some(&i) => CallOperand::Template(i),
        None => CallOperand::Absolute(k),
    };
    // Closures born in this body with outer terms, and its literals:
    // per instance. Their generation tokens stay on the observation
    // nodes (seeds never copy them: they reached slots by
    // generation's online copies).
    let mut strip: FxHashSet<Tok> = FxHashSet::default();
    // The template token's own nodes: observation, never an instance's.
    // The template keeps its birth state; the shared slot also observes
    // every instance's token (R-OBS-BIRTH, `fill.rs`).
    let mut lit_own: FxHashSet<NodeId> = FxHashSet::default();
    let dset: FxHashSet<NodeId> = d.iter().copied().collect();
    let in_body: FxHashSet<(NodeId, u32)> = e.cons.iter().copied().collect();
    let mut birth_rules: Vec<(NodeId, u32)> = Vec::new();
    for b in births.get(&f).map(|v| v.as_slice()).unwrap_or(&[]) {
        if !b.holders.iter().all(|x| dset.contains(x)) {
            continue;
        }
        // A rule naming the literal outside the body's rules (its holder
        // outside the slice) is replayed by each run on the run's object.
        // One the body cannot carry keeps the literal merged: its template
        // token for every run, which every such rule acts on.
        let mut rules: Vec<(NodeId, u32)> = Vec::new();
        let mut whole = true;
        for &(h, i) in &b.named {
            if in_body.contains(&(h, i)) || birth_rules.contains(&(h, i)) {
                continue;
            }
            let c = &m.nodes[h as usize].cons[i as usize];
            if !gen_kind(c) || disposition(m, lex, dof, &oset, f, h, c) != Ok(true) {
                whole = false;
                break;
            }
            rules.push((h, i));
        }
        if !whole {
            continue;
        }
        birth_rules.extend(rules);
        strip.insert(b.tok);
        lit_own.extend(b.own.iter().copied());
        obs_toks.push((b.tok, b.own.clone()));
        let roots: Vec<NodeId> = b
            .holders
            .iter()
            .copied()
            .filter(|&h| {
                !ix.preds
                    .get(&h)
                    .is_some_and(|ps| ps.iter().any(|p| b.holders.contains(p)))
            })
            .collect();
        for &h in &roots {
            s.births.push((slot[&h], b.tm));
        }
        for (k, field, ws, prim, direct) in &b.fields {
            let mut srcs: Vec<Operand> = ws.iter().map(|&w| enc(w)).collect();
            // What a call of the body made in the template run is that run's
            // object (as for the slice's seeds below).
            let toks: Vec<Tok> = direct
                .iter()
                .copied()
                .filter(|&t| !matches!(m.toks[t as usize], TokKind::Obj(_, c) if callix.contains_key(&c)))
                .collect();
            if *prim != 0 || !toks.is_empty() {
                let sl = s.orig.len() as u32;
                s.orig.push(NO_NODE);
                // Keep the string component of the generation value with
                // its primitive mask. This slot has no observation node:
                // each run writes to its own born object, never back to
                // the template field. Later writes have their own edges.
                let strs = m.nodes[*field as usize].strs;
                s.seeds.push((sl, toks, *prim, false, strs));
                srcs.push(Operand::Slot(sl));
            }
            for &h in &roots {
                for &src in &srcs {
                    s.cons.push((enc(h), BodyCons::birth_field(*k, src, b.tm)));
                    // A birth's field stands at the literal holding it.
                    if let Some(st) = m.stop_top.as_ref() {
                        s.cons_pos.push(st.pos_of(h));
                    }
                }
            }
        }
    }
    for &g in &lex.children[f as usize] {
        // Rule R-FN-BIRTH: a nested function without outer terms is still a
        // new object per run of this body (ECMA-262 10.2.3
        // OrdinaryFunctionCreate): it gets its token per run like a closure
        // over this frame (`CAP_OWN`, no terms), not the template token
        // `Func(g, NO_CTX)` shared by every run. Its code stays one `g`.
        let og: &[NodeId] = match outer.get(&g) {
            Some(og) => og,
            None if !m.fnbirth_off => &[],
            None => continue,
        };
        if refused.contains(&g) {
            continue;
        }
        let bare = og.is_empty();
        let skip = if bare {
            m.fnbirth_off
        } else {
            !slices.contains_key(&g)
        };
        if skip {
            continue;
        }
        // What the closure captures, by where its terms live here
        // (design §14.2): a slot of this frame, only outer terms, or
        // neither (shared or module nodes).
        let terms: Vec<Operand> = og.iter().map(|&x| enc(x)).collect();
        let own = terms.iter().any(|&x| matches!(x, Operand::Slot(_)));
        let cap = if own || bare {
            CAP_OWN
        } else if terms.iter().any(|&x| matches!(x, Operand::Environment(_))) {
            CAP_OUTER
        } else {
            CAP_NONE
        };
        for &cv in cvs.get(&g).map(|v| v.as_slice()).unwrap_or(&[]) {
            if let Some(&sl) = slot.get(&cv) {
                s.closures.push((sl, g, terms.clone(), cap));
                strip.insert(m.funcs[g as usize].token);
            }
        }
    }
    let active = m.active_fn.get(&f).map_or(&[][..], |v| v.as_slice());
    for &x in active {
        if let Some(&sl) = slot.get(&x) {
            s.closures.push((sl, f, Vec::new(), CAP_ACTIVE));
        }
    }
    for &x in d {
        let node = &m.nodes[x as usize];
        // A token one of this body's own calls made in the template run
        // (born with that call as its context: `Model::birth_ctx` before
        // the summaries) is that run's object, never an instance's: each
        // instance's copy of the call makes its own (ECMA-262 27.2.4.1
        // step 1: every evaluation of Promise.all makes a new Array).
        let toks: Vec<Tok> = node
            .pts
            .to_sorted()
            .into_iter()
            .filter(|t| !strip.contains(t) && !active.contains(&x))
            .filter(
                |&t| !matches!(m.toks[t as usize], TokKind::Obj(_, c) if callix.contains_key(&c)),
            )
            .collect();
        if !toks.is_empty() || node.prim != 0 || node.own_refuted() {
            s.seeds
                .push((slot[&x], toks, node.prim, node.own_refuted(), STRS_NONE));
        }
        for &y in node.succ.iter() {
            if !lit_own.contains(&y) && role(lex, dof, &oset, f, y) != Role::Inner {
                s.edges.push((enc(x), enc(y)));
                if sw {
                    s.edge_reach.push(er(x, y));
                }
            }
        }
        if let Some(ps) = ix.preds.get(&x) {
            for &p in ps.iter().filter(|p| !lit_own.contains(p)) {
                match role(lex, dof, &oset, f, p) {
                    Role::Own | Role::Inner | Role::Other(_) => {}
                    Role::Outer => s.edges.push((enc(p), enc(x))),
                    Role::Abs => s.edges.push((Operand::Absolute(p), enc(x))),
                }
                if sw && s.edge_reach.len() < s.edges.len() {
                    s.edge_reach.push(er(p, x));
                }
            }
        }
    }
    if sw {
        s.cons_reach.resize(s.cons.len(), REACH_ALL);
    }
    for &(h, i) in &e.cons {
        let c = &m.nodes[h as usize].cons[i as usize];
        s.cons.push((enc(h), BodyCons::capture(c, enc, kenc)));
        if let Some(st) = m.stop_top.as_ref() {
            s.cons_pos.push(st.origins.rule_pos(h, i));
        }
        if sw {
            s.cons_reach
                .push(m.cons_reach.get(&(h, i)).copied().unwrap_or(REACH_ALL));
        }
    }
    for &(h, i) in &birth_rules {
        let c = &m.nodes[h as usize].cons[i as usize];
        s.cons.push((enc(h), BodyCons::capture(c, enc, kenc)));
        if let Some(st) = m.stop_top.as_ref() {
            s.cons_pos.push(st.origins.rule_pos(h, i));
        }
        if sw {
            s.cons_reach
                .push(m.cons_reach.get(&(h, i)).copied().unwrap_or(REACH_ALL));
        }
    }
    s.params = m.funcs[f as usize].params.iter().map(|&p| enc(p)).collect();
    s.ret = enc(m.funcs[f as usize].rest_ret());
    s.own = m.funcs[f as usize]
        .ret_own
        .iter()
        .flat_map(|&(_, l, p)| [l, p])
        .map(&enc)
        .collect();
    // A run's fresh rest array, or its `arguments` object (no rest beside
    // it, `arguments_per_run`): both take the run's own call arguments.
    let fi = &m.funcs[f as usize];
    if let Some(r) = fi.rest.or(fi.arguments.map(|a| a.0)) {
        s.rest = enc(r);
        if matches!(s.rest, Operand::Absolute(_)) {
            s.rest = Operand::Absolute(NO_NODE);
        }
    }
    s.this = if m.funcs[f as usize].lexical_this {
        Operand::Absolute(NO_NODE)
    } else {
        enc(m.funcs[f as usize].this)
    };
    if matches!(s.this, Operand::Absolute(_)) {
        s.this = Operand::Absolute(NO_NODE);
    }
    (s, obs_toks)
}
