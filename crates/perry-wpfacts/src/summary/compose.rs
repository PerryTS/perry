use super::*;

/// The summarized functions a summary's call `i` reaches through a callee
/// node that is not a slot: `(i, functions)` for its own calls.
pub(super) fn static_callees(m: &Model, s: &Summary) -> Vec<(usize, Vec<FnIdx>)> {
    let mut out: Vec<(usize, Vec<FnIdx>)> = Vec::new();
    for (h, c) in &s.cons {
        let Cons::Call { call } = *c else { continue };
        if call == NO_NODE || call & CALL == 0 || is_slot(*h) || *h == NO_NODE {
            continue;
        }
        let mut gs: Vec<FnIdx> = m.nodes[*h as usize]
            .pts
            .to_sorted()
            .into_iter()
            .filter_map(|t| match m.toks[t as usize] {
                // A closure with outer terms is bound per context, never
                // expanded into a caller.
                TokKind::Func(g, _) if m.sum.of.get(&g).is_some_and(|s| s.outer.is_empty()) => {
                    Some(g)
                }
                _ => None,
            })
            .collect();
        gs.sort_unstable();
        gs.dedup();
        if !gs.is_empty() {
            out.push(((call & !CALL) as usize, gs));
        }
    }
    out.sort_unstable();
    out
}

/// Expand every call to a summarized function outside the caller's SCC
/// into the caller's summary (design CW2 3.2), one level (design §14.3):
/// the callee's own body, before its composition. The static calls inside
/// it are copied as calls its caller's instances bind: below a site's own
/// callee, the shape is the context, not the call string.
/// Returns (expanded calls, SCCs).
pub(super) fn compose(
    m: &mut Model,
    obs_of: &dyn Fn(FnIdx, &Model) -> Vec<NodeId>,
) -> (usize, usize) {
    let mut fs: Vec<FnIdx> = m.sum.of.keys().copied().collect();
    fs.sort_unstable();
    let direct: FxHashMap<FnIdx, Vec<(usize, Vec<FnIdx>)>> = fs
        .iter()
        .map(|&f| (f, static_callees(m, &m.sum.of[&f])))
        .collect();
    // Tarjan, iterative.
    let mut index: FxHashMap<FnIdx, u32> = FxHashMap::default();
    let mut low: FxHashMap<FnIdx, u32> = FxHashMap::default();
    let mut on: FxHashSet<FnIdx> = FxHashSet::default();
    let mut stack: Vec<FnIdx> = Vec::new();
    let mut order: Vec<Vec<FnIdx>> = Vec::new();
    let mut next = 0u32;
    for &root in &fs {
        if index.contains_key(&root) {
            continue;
        }
        let succ = |f: FnIdx| -> Vec<FnIdx> {
            let mut v: Vec<FnIdx> = direct[&f]
                .iter()
                .flat_map(|(_, gs)| gs.iter().copied())
                .collect();
            v.sort_unstable();
            v.dedup();
            v
        };
        let mut work: Vec<(FnIdx, Vec<FnIdx>, usize)> = vec![(root, succ(root), 0)];
        index.insert(root, next);
        low.insert(root, next);
        next += 1;
        stack.push(root);
        on.insert(root);
        while let Some((f, ss, i)) = work.last_mut() {
            let f = *f;
            if *i < ss.len() {
                let g = ss[*i];
                *i += 1;
                if let std::collections::hash_map::Entry::Vacant(e) = index.entry(g) {
                    e.insert(next);
                    low.insert(g, next);
                    next += 1;
                    stack.push(g);
                    on.insert(g);
                    let sg = succ(g);
                    work.push((g, sg, 0));
                } else if on.contains(&g) {
                    let l = low[&f].min(index[&g]);
                    low.insert(f, l);
                }
                continue;
            }
            work.pop();
            if let Some((p, _, _)) = work.last() {
                let l = low[p].min(low[&f]);
                low.insert(*p, l);
            }
            if low[&f] == index[&f] {
                let mut c = Vec::new();
                loop {
                    let x = stack.pop().unwrap();
                    on.remove(&x);
                    c.push(x);
                    if x == f {
                        break;
                    }
                }
                c.sort_unstable();
                order.push(c);
            }
        }
    }
    for (i, c) in order.iter().enumerate() {
        for &f in c {
            m.sum.scc.insert(f, i as u32);
        }
    }
    let own_of: FxHashMap<FnIdx, Rc<Summary>> = m.sum.of.clone();
    let mut n = 0usize;
    for c in &order {
        for &f in c {
            let mut s: Summary = (*m.sum.of[&f]).clone();
            let mut any = false;
            for (ci, gs) in &direct[&f] {
                for &g in gs {
                    if m.sum.scc[&g] == m.sum.scc[&f] {
                        continue;
                    }
                    // A mixed list needs the iterator and length facts of this
                    // instance. Keep the call for its ordinary per-run binding.
                    if s.calls[*ci].1.has_shifted_args() {
                        continue;
                    }
                    s.expanded.push((*ci as u32, g));
                    let sg = own_of[&g].clone();
                    let caps: Vec<Option<NodeId>> = (0..m.funcs[g as usize].params.len())
                        .map(|i| m.capture_param(g, i))
                        .collect();
                    // `arguments` takes every argument, a rest array those
                    // after the parameters.
                    let has_arguments = m.funcs[g as usize].has_arguments;
                    let first = if has_arguments { 0 } else { sg.params.len() };
                    let rest_store = (sg.rest != NO_NODE).then(|| {
                        let site = m.anon_store_site();
                        m.rest_bind_sites.insert(site);
                        (site, first)
                    });
                    // Rule R-REST-LEN: the expanded call's count.
                    let rest_len = m.rest_len_of_call(s.calls[*ci].0 as usize, sg.params.len());
                    // With no spread argument, argument `i` is the rest
                    // array's index `i - n` (`Model::rest_elem_node`); rule
                    // ARGS-POS: an `arguments` object that is the run's rest
                    // node holds argument `i` at index `i` (10.4.4.6 /
                    // 10.4.4.7 CreateDataProperty).
                    let call = &s.calls[*ci].1;
                    let rest_is_args = m.funcs[g as usize]
                        .arguments
                        .is_some_and(|a| m.funcs[g as usize].rest == Some(a.0));
                    let exact = !has_arguments || rest_is_args;
                    // Rule SPREAD-POS (`Model::spread_pos_bind`): the one
                    // spread's positional reads, under the constant index
                    // of each parameter after the plain arguments.
                    let spread_pos =
                        call.spread_pos
                            .filter(|_| call.spread.len() == 1)
                            .map(|args| {
                                let lits = (0..sg.params.len().saturating_sub(args.fixed as usize))
                                    .map(|k| m.index_literal(k as u32))
                                    .collect::<Vec<_>>();
                                let rest = (sg.rest != NO_NODE
                                    && !has_arguments
                                    && m.rest_spread_applies(&args, sg.params.len()))
                                .then(|| {
                                    let any = crate::solve::rest_spread_any_off(m);
                                    let site = (!any).then(|| {
                                        let site = m.anon_store_site();
                                        m.rest_spread_sites.insert(site);
                                        site
                                    });
                                    (site, sg.params.len() as i32 - args.fixed as i32)
                                });
                                SpreadPos { args, lits, rest }
                            });
                    let call = &s.calls[*ci].1;
                    let rest_pos = spread_pos.as_ref().is_some_and(|p| p.rest.is_some());
                    let slot_keys: Vec<Key> = match (call.spread.is_empty() && exact) || rest_pos {
                        true => (first..call.args.len().max(first))
                            .map(|i| {
                                Key::Named(m.internal_atom(&format!("[[Index{}]]", i - first)))
                            })
                            .collect(),
                        false => Vec::new(),
                    };
                    let elem = m.elem_key();
                    // Rule R-RET-OWN (`gen/ret_own.rs`): the expanded call
                    // gets its own arguments back beside `g`'s rest.
                    let gi = &m.funcs[g as usize];
                    let own = gi.ret_own.clone();
                    let foreign = gi.foreign_params;
                    let sabotage = m.retown_sabotage;
                    // The call's own wiring stands at the call.
                    let ret = m.calls[s.calls[*ci].0 as usize].ret;
                    let at = m.stop_top.as_ref().map(|st| st.pos_of(ret));
                    expand(
                        &mut s,
                        *ci,
                        &sg,
                        CalleeShape {
                            gobs: &obs_of(g, m),
                            caps: &caps,
                            rest_store,
                            rest_len,
                            elem,
                            slot_keys: &slot_keys,
                        },
                        (&own, foreign, sabotage),
                        at,
                        spread_pos.as_ref(),
                    );
                    any = true;
                    n += 1;
                }
            }
            if any {
                compress(&mut s, &m.binding_reads);
                m.sum.of.insert(f, Rc::new(s));
            }
        }
    }
    m.sum.ncomposed = n;
    (n, order.len())
}

/// Rule SPREAD-POS: a call's one spread, after `fixed` plain arguments:
/// the internal keys of its `spread-args` token and the constant index key
/// node of each parameter after the plain ones (`Model::index_literal`).
pub(super) struct SpreadPos {
    args: crate::model::SpreadPosArgs,
    lits: Vec<NodeId>,
    /// Rule R-SPREAD-REST (`Model::rest_spread_bind`): the spread binds the
    /// callee's rest array by position: the site of the store into its
    /// elements (`Model::rest_spread_sites`; none under the negative
    /// control) and `d`, the named parameters minus the plain arguments.
    rest: Option<(Option<SiteId>, i32)>,
}

/// What the call binds of the callee's summary.
pub(super) struct CalleeShape<'a> {
    pub(super) gobs: &'a [NodeId],
    pub(super) caps: &'a [Option<NodeId>],
    pub(super) rest_store: Option<(SiteId, usize)>,
    pub(super) rest_len: (i64, i64),
    pub(super) elem: Key,
    pub(super) slot_keys: &'a [Key],
}

/// Copy `g`'s summary into `s` over fresh slots and wire call `ci`'s
/// operands to it the way a binding would: arguments into the parameters
/// (and into `g`'s observation parameters `gobs`), missing ones undefined,
/// spread elements into every parameter, `g`'s result into the call's.
/// A hidden capture parameter (`caps`) takes its class environment slot,
/// not the call's argument (DECISIONS 117, 127). A spread entry is the
/// List CreateListFromIterable built (13.3.8.1): it is read at its
/// elements (`elem`), never at a member of a prototype chain; a rest
/// array stores its arguments at `elem` too. `own`: `g`'s
/// own-argument positions, whether something else writes its parameters,
/// and the wrong-fact control (rule R-RET-OWN, `Model::own_into`).
pub(super) fn expand(
    s: &mut Summary,
    ci: usize,
    g: &Summary,
    CalleeShape {
        gobs,
        caps,
        rest_store,
        rest_len,
        elem,
        slot_keys,
    }: CalleeShape<'_>,
    own: (&[(u32, NodeId, NodeId)], bool, bool),
    at: Option<(u32, u32)>,
    spread_pos: Option<&SpreadPos>,
) {
    let off = s.nslots;
    let coff = s.calls.len() as u32;
    // Rule M1: what the expansion copies runs where call `ci` does.
    let reach = s.call_reach.get(ci).copied().unwrap_or(REACH_ALL);
    let e0 = s.edges.len();
    let tr = |x: NodeId| {
        if is_slot(x) {
            SLOT | (off + (x & !SLOT))
        } else {
            x
        }
    };
    let kr = |k: CallId| {
        if k != NO_NODE && k & CALL != 0 {
            CALL | (coff + (k & !CALL))
        } else {
            k
        }
    };
    s.nslots += g.nslots;
    s.orig.extend_from_slice(&g.orig);
    for (i, t, p, refuted, strs) in &g.seeds {
        s.seeds.push((off + i, t.clone(), *p, *refuted, *strs));
    }
    for &(a, b) in &g.edges {
        s.edges.push((tr(a), tr(b)));
    }
    let c0 = s.cons.len();
    for (h, c) in &g.cons {
        s.cons.push((tr(*h), map_cons(c, tr, kr)));
    }
    if let Some(at) = at {
        s.cons_pos.resize(c0, at);
        s.cons_pos
            .extend((0..g.cons.len()).map(|i| g.cons_pos.get(i).copied().unwrap_or(at)));
    }
    for (t, cs) in &g.calls {
        s.calls.push((*t, map_call(cs, tr)));
    }
    for (c, h, terms, cap) in &g.closures {
        s.closures
            .push((off + c, *h, terms.iter().map(|&x| tr(x)).collect(), *cap));
    }
    for &(i, h) in &g.expanded {
        s.expanded.push((coff + i, h));
    }
    for &(b, tm) in &g.births {
        s.births.push((off + b, tm));
    }
    let call = s.calls[ci].1.clone();
    let fresh = |s: &mut Summary| {
        let i = s.nslots;
        s.nslots += 1;
        s.orig.push(NO_NODE);
        SLOT | i
    };
    let dsts: Vec<Vec<NodeId>> = (0..g.params.len())
        .map(|i| {
            [tr(g.params[i]), gobs.get(i).copied().unwrap_or(NO_NODE)]
                .into_iter()
                .filter(|&d| d != NO_NODE)
                .collect()
        })
        .collect();
    let mut undef = NO_NODE;
    for (i, ds) in dsts.iter().enumerate() {
        for &d in ds {
            if let Some(env) = caps.get(i).copied().flatten() {
                s.edges.push((env, d));
            } else if i < call.args.len() {
                if call.args[i] != NO_NODE {
                    s.edges.push((call.args[i], d));
                }
            } else {
                if undef == NO_NODE {
                    undef = fresh(s);
                    s.seeds
                        .push((undef & !SLOT, Vec::new(), prim::UNDEF, false, STRS_NONE));
                }
                s.edges.push((undef, d));
            }
        }
    }
    // The callee run's fresh rest array takes this call's arguments after
    // the parameters and its spread elements (8.6.3 BindingRestElement).
    let rest = rest_store.map(|(site, first)| (tr(g.rest), elem, site, first));
    if let Some((r, key, site, first)) = rest {
        s.cons.push((
            r,
            Cons::RestLen {
                lo: rest_len.0,
                hi: rest_len.1,
            },
        ));
        for i in first..call.args.len() {
            if call.args[i] != NO_NODE {
                let key = slot_keys.get(i - first).copied().unwrap_or(key);
                s.cons.push((
                    r,
                    Cons::Store {
                        key,
                        src: call.args[i],
                        site,
                        region: call.region,
                    },
                ));
            }
        }
    }
    for &sp in &call.spread {
        let elems = fresh(s);
        s.cons.push((
            sp,
            Cons::Load {
                key: elem,
                dst: elems,
                region: call.region,
            },
        ));
        // Rule R-SPREAD-REST: a positional spread's values enter the
        // elements by the store that moves none.
        let rest_pos = spread_pos.and_then(|p| p.rest);
        let elems_site = match (rest, rest_pos) {
            (Some((.., site, _)), None) => Some(site),
            (Some(_), Some((site, _))) => site,
            (None, _) => None,
        };
        if let (Some((r, key, ..)), Some(site)) = (rest, elems_site) {
            s.cons.push((
                r,
                Cons::Store {
                    key,
                    src: elems,
                    site,
                    region: call.region,
                },
            ));
        }
        let Some(sp_pos) = spread_pos else {
            for (i, ds) in dsts.iter().enumerate() {
                if caps.get(i).copied().flatten().is_some() {
                    continue;
                }
                for &d in ds {
                    s.edges.push((elems, d));
                }
            }
            continue;
        };
        // Rule SPREAD-POS (`Model::spread_pos_bind`): the call's own List
        // binds by position from the call's nodes, any other token the join.
        let fixed = sp_pos.args.fixed;
        let other = fresh(s);
        s.cons.push((
            sp,
            Cons::SpreadForeign {
                tm: sp_pos.args.tm,
                dst: other,
            },
        ));
        let other_elems = fresh(s);
        s.cons.push((
            other,
            Cons::Load {
                key: elem,
                dst: other_elems,
                region: call.region,
            },
        ));
        let (joined, src) = (sp_pos.args.joined, sp_pos.args.src);
        // Rule R-SPREAD-REST: the rest array's index slots take the
        // spread's positions (`solve/rest_spread.rs`).
        if let (Some((r, ..)), Some((_, d))) = (rest, rest_pos) {
            s.cons.push((
                r,
                Cons::RestSpread {
                    src,
                    joined,
                    foreign: other_elems,
                    d,
                    region: call.region,
                },
            ));
        }
        for (i, ds) in dsts.iter().enumerate() {
            if caps.get(i).copied().flatten().is_some() {
                continue;
            }
            let lit = (i as u32)
                .checked_sub(fixed)
                .and_then(|k| sp_pos.lits.get(k as usize).copied());
            for &d in ds {
                s.edges.push((other_elems, d));
                if let Some(idx) = lit {
                    s.edges.push((joined, d));
                    s.cons.push((
                        src,
                        Cons::IdxLoad {
                            idx,
                            dst: d,
                            shape: 0,
                            enumerable: false,
                            kept: false,
                            conv: false,
                            region: call.region,
                        },
                    ));
                }
            }
        }
    }
    let tdsts: Vec<NodeId> = [
        tr(g.this),
        gobs.get(g.params.len()).copied().unwrap_or(NO_NODE),
    ]
    .into_iter()
    .filter(|&d| d != NO_NODE)
    .collect();
    if !tdsts.is_empty() {
        let src = match call.this {
            ThisArg::Node(n) => n,
            ThisArg::Tok(x) => {
                let n = fresh(s);
                s.seeds.push((n & !SLOT, vec![x], 0, false, STRS_NONE));
                n
            }
            ThisArg::Undef => {
                let n = fresh(s);
                s.seeds
                    .push((n & !SLOT, Vec::new(), prim::UNDEF, false, STRS_NONE));
                n
            }
        };
        for d in tdsts {
            s.edges.push((src, d));
        }
    }
    let r = tr(g.ret);
    let (own, foreign, sabotage) = own;
    for (&(i, ..), run) in own.iter().zip(g.own.as_chunks::<2>().0) {
        let (i, live, part) = (i as usize, tr(run[0]), tr(run[1]));
        let cap = caps.get(i).copied().flatten();
        let to = call
            .own_to
            .as_ref()
            .and_then(|to| to.iter().find(|t| t.0 as usize == i))
            .filter(|_| !foreign && cap.is_none());
        if let Some(&(_, t, p)) = to {
            s.edges.push((live, t));
            s.edges.push((part, p));
            continue;
        }
        if call.ret == NO_NODE {
            continue;
        }
        let term = g.params.get(i).map_or(NO_NODE, |&p| tr(p));
        let from = if let Some(n) = cap {
            n
        } else if foreign || !call.spread.is_empty() {
            term
        } else if let Some(&a) = call.args.get(i) {
            a
        } else if call.arg_list != crate::model::ArgList::Complete {
            term
        } else {
            if undef == NO_NODE {
                undef = fresh(s);
                s.seeds
                    .push((undef & !SLOT, Vec::new(), prim::UNDEF, false, STRS_NONE));
            }
            undef
        };
        if from != NO_NODE {
            s.cons.push((
                live,
                Cons::Guard {
                    test: crate::model::guard::NOT_UNDEF,
                    from,
                    dst: call.ret,
                },
            ));
            s.cons.push((
                part,
                Cons::Meet {
                    arg: from,
                    part,
                    dst: call.ret,
                },
            ));
        }
    }
    if call.ret != NO_NODE && r != NO_NODE && !(sabotage && !own.is_empty()) {
        s.edges.push((r, call.ret));
    }
    if let Some(at) = at {
        s.cons_pos.resize(s.cons.len(), at);
    }
    if !s.cons_reach.is_empty() || !s.call_reach.is_empty() {
        s.cons_reach.resize(s.cons.len(), reach);
        s.call_reach.resize(s.calls.len(), reach);
        if reach != REACH_ALL {
            let had: FxHashSet<(NodeId, NodeId)> = s.edges[..e0].iter().copied().collect();
            for k in e0..s.edges.len() {
                let e = s.edges[k];
                match s.edge_reach.get_mut(&e) {
                    Some(m) => *m |= reach,
                    None if !had.contains(&e) => {
                        s.edge_reach.insert(e, reach);
                    }
                    None => {}
                }
            }
        }
    }
}
