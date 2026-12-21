//! The diagnostic JSONL section: node, site and census records read off a finished solve.
use super::capture::Site;
use super::trace::Cause;
use super::{nums, opt, quote, strings};
use crate::ledger::Unknown;
use crate::model::*;
use crate::r#gen::Gen;
use std::collections::{BTreeMap, BTreeSet};

impl Model {
    /// LEDGER: the first unknown value of operand `n` and why it is
    /// unknown. ⊤ names the seed of its first-arrival path; a contract
    /// function's parameter marker is the unit edge; no value at all is an
    /// unexecuted or dead operand. `None`: every value is known.
    fn diagnostic_unknown(&self, n: NodeId) -> Option<(Result<Unknown, String>, NodeId)> {
        let v = &self.nodes[n as usize];
        if v.pts.contains_tok(TOP) {
            let (root, origin) = self.diagnostic_root(n);
            return Some((crate::ledger::classify(&origin).ok_or(origin), root));
        }
        let toks = v.pts.to_sorted();
        if toks.is_empty() && v.prim == 0 {
            return Some((Ok(Unknown::NoValues), n));
        }
        // An argument marker stands for the parameter markers it reaches
        // (DECISIONS 44).
        let marker = toks.iter().find(|&&t| self.is_marker(t))?;
        let param = self
            .marker_members(*marker)
            .into_iter()
            .find_map(|t| self.param_marker.get(&t).copied());
        Some((
            Ok(match param {
                Some((_, u32::MAX)) => Unknown::UnitEdgeThis,
                Some(_) => Unknown::UnitEdgeParameter,
                None => Unknown::UnitEdgeMarker,
            }),
            n,
        ))
    }

    /// The `causes` field of a site record: one entry per open operand.
    fn diagnostic_causes(&self, roles: &[(&str, Option<NodeId>)]) -> String {
        let mut out = Vec::new();
        for (role, n) in roles {
            let Some(n) = n else {
                continue;
            };
            let Some((cause, root)) = self.diagnostic_unknown(*n) else {
                continue;
            };
            let (cause, origin) = match cause {
                Ok(c) => (c.name(), self.diagnostic_root(root).1),
                Err(origin) => ("unclassified", origin),
            };
            out.push(format!(
                "{{\"role\":{},\"cause\":{},\"root\":{root},\"rootFunction\":{},\"origin\":{}}}",
                quote(role),
                quote(cause),
                opt(self.diagnostic_owner(root)),
                quote(&origin)
            ));
        }
        format!("[{}]", out.join(","))
    }
}

/// A separate JSONL section: legacy S/T/F records and their digests stay untouched.
/// Node/token IDs are local to the enclosing emitting analysis unit.
pub(crate) fn collect(g: &Gen) -> Vec<String> {
    let Some(d) = &g.diagnostic else {
        return Vec::new();
    };
    let m = &g.m;
    let mut out = vec![format!(
        "{{\"record\":\"analysis\",\"aborted\":{},\"work\":{},\"maxWork\":{}}}",
        m.aborted,
        m.work_total(),
        m.max_work
    )];
    let mut nodes = BTreeSet::new();
    let locations: BTreeMap<CallId, &Site> = d
        .sites
        .iter()
        .filter_map(|s| s.call.map(|c| (c, s)))
        .collect();
    for s in &d.sites {
        nodes.extend(
            [s.receiver, s.index, s.callee, Some(s.result)]
                .into_iter()
                .flatten(),
        );
        let call = s.call.map(|c| &m.calls[c as usize]);
        if let Some(c) = call {
            nodes.extend(c.args.iter().chain(&c.spread).copied());
        }
        let raw = s.call.and_then(|c| m.diagnostic.as_ref()?.raw.get(&c));
        let bi = s.call.and_then(|c| m.diagnostic.as_ref()?.builtins.get(&c));
        let causes = m.diagnostic_causes(&[
            ("receiver", s.receiver),
            ("index", s.index),
            ("callee", s.callee),
        ]);
        out.push(format!("{{\"record\":\"site\",\"file\":{},\"function\":{},\"start\":{},\"end\":{},\"kind\":{},\"key\":{},\"origin\":{},\"causes\":{causes},\"receiver\":{},\"index\":{},\"callee\":{},\"result\":{},\"call\":{},\"raw\":{},\"builtins\":{},\"args\":{},\"spread\":{}}}",
            quote(&g.modules[s.module as usize].0),s.function,s.start,s.end,quote(s.kind),quote(&s.key),quote(s.origin),
            opt(s.receiver),opt(s.index),opt(s.callee),s.result,opt(s.call),
            nums(raw.into_iter().flatten()),strings(bi.into_iter().flatten().cloned()),
            nums(call.into_iter().flat_map(|c|c.args.iter())),nums(call.into_iter().flat_map(|c|c.spread.iter()))));
    }
    for (i, f) in m.funcs.iter().enumerate() {
        nodes.extend(f.params.iter().chain([&f.this, &f.ret]));
        let module = g.modules.get(f.module as usize);
        let src = module.and_then(|(_, m)| m.closure_source_text.get(&f.func_id));
        let span = src.and_then(|s| s.source_span).unwrap_or((0, 0));
        let declaration_key = g
            .stand_in_fc
            .get(&f.token)
            .map(|c| c.name.clone())
            .unwrap_or_else(|| crate::fn_contract_name(g, i as FnIdx).0);
        out.push(format!("{{\"record\":\"function\",\"id\":{i},\"hirId\":{},\"declarationKey\":{},\"file\":{},\"name\":{},\"start\":{},\"end\":{},\"params\":{},\"this\":{},\"result\":{},\"rest\":{},\"parent\":{},\"escape\":{}}}",
            f.func_id,quote(&declaration_key),quote(module.map_or("",|(p,_)|*p)),quote(&f.name),span.0,span.1,nums(&f.params),f.this,f.ret,opt(f.rest),opt((f.parent!=NO_FN).then_some(f.parent)),
            quote(m.escaped.get(&f.token).map_or("",|r|&m.reasons[*r as usize]))));
    }
    for (i, t) in m.tmpls.iter().enumerate() {
        let (module, classid) = match &t.kind {
            TmplKind::Class {
                module, class_id, ..
            } => (Some(*module), Some(*class_id)),
            _ => (None, None),
        };
        let source = module
            .and_then(|mi| g.modules.get(mi as usize))
            .and_then(|(_, m)| m.class_source_text.get(&classid?));
        let span = source.map(|s| s.source_range()).unwrap_or(0..0);
        let mut ancestors = Vec::new();
        let mut next = t.parent;
        while let Some(a) = next {
            if ancestors.contains(&a) {
                break;
            }
            ancestors.push(a);
            next = m.tmpls[a as usize].parent;
        }
        out.push(format!("{{\"record\":\"layout\",\"id\":{i},\"name\":{},\"kind\":{},\"file\":{},\"start\":{},\"end\":{},\"parent\":{},\"parentLinks\":{},\"ancestors\":{},\"nativeParent\":{}}}",
            quote(&t.display),quote(&format!("{:?}",t.kind)),quote(module.map_or("",|mi|g.modules[mi as usize].0)),
            if source.is_some(){span.start+1}else{0},if source.is_some(){span.end+1}else{0},opt(t.parent),nums(&t.parent_links),nums(ancestors),quote(&format!("{:?}",t.native_parent))));
    }
    // Fields already reached by the solver, including independent any-key TOP.
    // Reading these maps must never call field()/load_from() and create flow.
    let mut fields: Vec<_> = m
        .fields
        .iter()
        .map(|(&(t, a), &n)| (t, m.atoms[a as usize].clone(), n))
        .collect();
    fields.extend(m.field_any.iter().map(|(&t, &n)| (t, "*".into(), n)));
    fields.sort();
    for (t, key, n) in fields {
        if m.nodes[n as usize].pts.contains_tok(TOP) {
            nodes.insert(n);
            out.push(format!(
                "{{\"record\":\"top-field\",\"token\":{t},\"key\":{},\"node\":{n}}}",
                quote(&key)
            ));
        }
    }
    for (i, t) in m.toks.iter().enumerate() {
        let (kind, layout, function, context) = match t {
            TokKind::Top => ("top", None, None, None),
            TokKind::Obj(l, c) => ("object", Some(*l), None, Some(*c)),
            TokKind::Func(f, c) => ("function", None, Some(*f), Some(*c)),
            TokKind::Bound(_) => ("bound", None, None, None),
            TokKind::Proxy(_) => ("proxy", None, None, None),
            TokKind::ClassObj(l) => ("class", Some(*l), None, None),
            TokKind::Proto(l) => ("prototype", Some(*l), None, None),
            TokKind::Builtin(_) | TokKind::BuiltinFn(_) => ("builtin", None, None, None),
            TokKind::ModNs(_) => ("namespace", None, None, None),
            TokKind::ObjectProto | TokKind::NativeProto(..) => {
                ("native-prototype", None, None, None)
            }
        };
        let bound = if let TokKind::Bound(b) = t {
            let (target, this, args, _) = &m.bound[*b as usize];
            nodes.extend([target, this]);
            nodes.extend(args);
            let origin = m
                .diagnostic
                .as_ref()
                .and_then(|d| d.bound_origins.get(b))
                .and_then(|c| locations.get(c))
                .map_or("null".into(), |s| {
                    format!(
                        "{{\"file\":{},\"start\":{},\"end\":{}}}",
                        quote(g.modules[s.module as usize].0),
                        s.start,
                        s.end
                    )
                });
            format!(
                "{{\"target\":{target},\"this\":{this},\"args\":{},\"origin\":{origin}}}",
                nums(args)
            )
        } else {
            "null".into()
        };
        out.push(format!("{{\"record\":\"token\",\"id\":{i},\"kind\":{},\"name\":{},\"layout\":{},\"function\":{},\"context\":{},\"bound\":{},\"escape\":{},\"marker\":{},\"closedMarker\":{}}}",
            quote(kind),quote(&m.tok_name(i as Tok)),opt(layout),opt(function),opt(context),bound,
            quote(m.escaped.get(&(i as Tok)).map_or("",|r|&m.reasons[*r as usize])), m.is_marker(i as Tok), m.closed_marker(i as Tok)));
    }

    // FCT slice 0: where each token first escaped, every cause of an
    // escape attempt, and every transfer into a body with its cause.
    let cause = |c: &Cause| -> String {
        match c {
            Cause::Fn(f) => format!("{{\"function\":{f}}}"),
            Cause::Tok(t) => format!("{{\"token\":{t}}}"),
            Cause::Unknown => "null".into(),
        }
    };
    let src_call = |c: Option<CallId>| c.map(|c| m.diagnostic_source_call(c).unwrap_or(c));
    // An unknown call's `protocol`: a runtime protocol step the solver runs
    // on a token (`Model::protocol_calls`: ToPrimitive, iteration), one per
    // token and made for no one program call, so its `source` is itself.
    if let Some(d) = m.diagnostic.as_ref() {
        for (c, (n, top)) in &d.unknown_calls {
            let (root, origin) = n.map_or((NO_NODE, String::new()), |n| m.diagnostic_root(n));
            out.push(format!("{{\"record\":\"unknown-call\",\"call\":{c},\"source\":{},\"protocol\":{},\"node\":{},\"top\":{top},\"root\":{root},\"rootFunction\":{},\"label\":{},\"origin\":{}}}",
                opt(src_call(Some(*c))), m.protocol_calls.contains(c), opt(*n), opt(m.diagnostic_owner(root)), quote(n.and_then(|n| m.labels.get(n as usize).copied()).unwrap_or("")), quote(&origin)));
        }
        for (t, e) in &d.esc_first {
            // ROOTS1: an escape whose unknown value came out of an earlier
            // escape names it (`via`); a cause-less one takes it as cause.
            let (via, top) = m.diagnostic_esc_via(*t, e);
            // `op`: the operation the attempt ran in (the former cause).
            let c = via.map_or(e.cause, Cause::Tok);
            out.push(format!("{{\"record\":\"escape-first\",\"token\":{t},\"reason\":{},\"cause\":{},\"call\":{},\"node\":{},\"seq\":{},\"via\":{},\"op\":{},\"top\":{top}}}",
                quote(m.reasons.get(e.reason as usize).map_or("", |s| s)), cause(&c), opt(src_call(e.call)), opt(e.node), opt(e.seq), opt(via), cause(&e.cause)));
        }
        // ROOTS2: each call an escape names, with its source position.
        let mut named: BTreeSet<CallId> = d.unknown_calls.keys().copied().collect();
        for e in d.esc_first.values() {
            named.extend(e.call);
            named.extend(m.reason_calls(e.reason));
        }
        for c in named {
            let s = src_call(Some(c)).unwrap_or(c);
            let (file, start, func) = match locations.get(&s) {
                Some(l) => (
                    quote(g.modules[l.module as usize].0),
                    l.start.to_string(),
                    Some(l.function).filter(|&f| f != NO_FN),
                ),
                None => (
                    "null".to_string(),
                    "null".to_string(),
                    m.calls
                        .get(c as usize)
                        .and_then(|k| m.diagnostic_owner(k.ret)),
                ),
            };
            out.push(format!(
                "{{\"record\":\"call\",\"call\":{c},\"source\":{s},\"file\":{file},\"start\":{start},\"function\":{}}}",
                opt(func)
            ));
        }
        for (f, (ft, r, holder)) in &d.entry_runs {
            out.push(format!("{{\"record\":\"entry-run\",\"function\":{f},\"token\":{ft},\"reason\":{},\"holder\":{}}}",
                quote(m.reasons.get(*r as usize).map_or("", |s| s)), opt(*holder)));
        }
        for (t, (w, n)) in &d.esc_why {
            if let Some(&(f, i)) = m.param_marker.get(t) {
                out.push(format!("{{\"record\":\"param-escape\",\"token\":{t},\"function\":{f},\"index\":{i},\"marker\":{},\"why\":{},\"node\":{}}}",
                    quote(&m.tok_name(*t)), quote(w), opt(*n)));
            }
        }
        for (n, name, i, k) in &d.stand_in_params {
            out.push(format!("{{\"record\":\"stand-in-param\",\"node\":{n},\"callee\":{},\"index\":{i},\"key\":{}}}",
                quote(name), k.as_deref().map_or("null".into(), quote)));
        }
        for (t, c) in &d.esc_causes {
            out.push(format!(
                "{{\"record\":\"escape-cause\",\"token\":{t},\"cause\":{}}}",
                cause(c)
            ));
        }
        for ((f, kind, c), call) in &d.reach {
            out.push(format!(
                "{{\"record\":\"reach\",\"function\":{f},\"kind\":{},\"cause\":{},\"call\":{}}}",
                quote(kind),
                cause(c),
                opt(src_call(*call))
            ));
        }
    }

    // PUB: read existing ownership/member maps, without settling or creating flow.
    for (&t, &(f, index)) in &m.param_marker {
        out.push(format!(
            "{{\"record\":\"parameter-marker\",\"token\":{t},\"function\":{f},\"index\":{index}}}"
        ));
    }
    for (t, _) in m
        .toks
        .iter()
        .enumerate()
        .filter(|(t, _)| m.is_marker(*t as Tok))
    {
        let t = t as Tok;
        let home = m.arg_marker_node.get(&t).copied();
        nodes.extend(home);
        let param = home
            .and_then(|n| m.param_at.get(&n))
            .map_or("null".into(), |(f, i)| format!("[{f},{i}]"));
        let parent = m.path_parent.get(&t).map_or("null".into(), |(p, k)| {
            format!(
                "[{p},{}]",
                k.map_or("null".into(), |a| quote(&m.atoms[a as usize]))
            )
        });
        let keyed = m.keyed_parent.get(&t).map_or("null".into(), |(p, k)| {
            format!("[{p},{}]", quote(&m.atoms[*k as usize]))
        });
        out.push(format!("{{\"record\":\"marker-route\",\"token\":{t},\"bare\":{},\"beside\":{},\"home\":{},\"parameter\":{param},\"members\":{},\"reach\":{},\"reachBase\":{},\"keyedParent\":{keyed},\"pathParent\":{parent}}}",
            m.bare_marker(t),m.beside_values(t),opt(home),nums(m.arg_members.get(&t).into_iter().flatten()),opt(m.marker_reach.get(&t).copied()),opt(m.arg_reach_base.get(&t).copied())));
    }
    for (f, fi) in m.funcs.iter().enumerate() {
        let f = f as FnIdx;
        out.push(format!("{{\"record\":\"parameter-contract\",\"function\":{f},\"closed\":{},\"described\":{},\"closedValues\":{},\"contract\":{},\"foreign\":{}}}",
            m.closed_params.contains_key(&f),m.closed_described.get(&f).map_or("null".into(), |v| format!("{:?}",v)),nums(m.closed_params.get(&f).into_iter().flatten()),m.contract_fns.contains(&f),g.stand_in_fc.contains_key(&fi.token)));
        nodes.extend(m.closed_params.get(&f).into_iter().flatten());
    }
    if let Some(trace) = &m.diagnostic {
        for (&n, (input, why)) in &trace.contract_inputs {
            nodes.insert(n);
            out.push(format!(
                "{{\"record\":\"contract-input\",\"node\":{n},\"description\":{},\"why\":{why}}}",
                quote(input)
            ));
        }
        for (&n, (src, why)) in &trace.pred {
            out.push(format!(
                "{{\"record\":\"top-predecessor\",\"node\":{n},\"source\":{src},\"reason\":{}}}",
                quote(why)
            ));
        }
    }
    for (src, v) in m.nodes.iter().enumerate() {
        if !v.succ.is_empty() {
            out.push(format!(
                "{{\"record\":\"copy-edges\",\"source\":{src},\"targets\":{}}}",
                nums(&v.succ)
            ));
        }
    }
    if let Some(c) = m.diagnostic.as_ref().and_then(|d| d.census.as_ref()) {
        for (n, v) in m.nodes.iter().enumerate() {
            if v.pts.contains_tok(TOP) {
                nodes.insert(n as NodeId);
            }
        }
        out.push(format!(
            "{{\"record\":\"birth-meta\",\"suppressed\":{},\"globalInTop\":{},\"starKey\":{},\"numKey\":{},\"objectProto\":{}}}",
            c.suppressed,m.global_in_top,quote(crate::STAR_KEY),quote(NUM_KEY),opt(m.tok_index.get(&TokKind::ObjectProto).copied())
        ));
        for (id, call) in m.calls.iter().enumerate() {
            out.push(format!("{{\"record\":\"birth-call\",\"id\":{id},\"sourceCall\":{},\"result\":{},\"args\":{}}}", opt(m.diagnostic_source_call(id as CallId)),call.ret,nums(&call.args)));
        }
        for (&inst, &orig) in &m.diagnostic.as_ref().unwrap().inst_orig {
            out.push(format!(
                "{{\"record\":\"birth-edge\",\"source\":{orig},\"target\":{inst}}}"
            ));
        }
        for (n, file, line, why, source, call, escape, owner, gate) in &c.injections {
            out.push(format!("{{\"record\":\"birth-injection\",\"node\":{n},\"injector\":{},\"line\":{line},\"why\":{},\"source\":{source},\"call\":{call},\"escape\":{escape},\"owner\":{owner},\"gate\":{}}}", quote(file),quote(why),birth_gate(m,*gate)));
        }
        for (n, a) in &c.arrivals {
            out.push(format!("{{\"record\":\"birth-arrival\",\"node\":{n},\"seq\":{},\"source\":{},\"cause\":{},\"call\":{},\"parent\":{},\"injected\":{},\"gate\":{}}}",
                a.seq, opt((a.src != NO_NODE).then_some(a.src)), opt((a.cause != NO_NODE).then_some(a.cause)), opt((a.call != u32::MAX).then_some(a.call)),
                opt((a.parent != u32::MAX).then_some(a.parent)), a.injected, birth_gate(m, a.gate)));
        }
        for (a, b) in &c.top_edges {
            out.push(format!(
                "{{\"record\":\"birth-edge\",\"source\":{a},\"target\":{b}}}"
            ));
        }
        for (t, n, call, parent, reason, gate) in &c.escapes {
            out.push(format!("{{\"record\":\"birth-escape\",\"token\":{t},\"source\":{n},\"call\":{call},\"parent\":{parent},\"why\":{},\"gate\":{}}}",quote(&m.reasons[*reason as usize]),birth_gate(m,*gate)));
        }
        for (n, source, call, parent, reason, gate) in &c.sinks {
            out.push(format!("{{\"record\":\"birth-sink\",\"node\":{n},\"source\":{source},\"call\":{call},\"parent\":{parent},\"why\":{},\"gate\":{}}}",quote(&m.reasons[*reason as usize]),birth_gate(m,*gate)));
        }
        for (t, k, n, call, parent, proto) in &c.writes {
            let key = if *k == u32::MAX {
                "null".into()
            } else {
                quote(&m.atoms[*k as usize])
            };
            out.push(format!("{{\"record\":\"birth-write\",\"token\":{t},\"key\":{key},\"source\":{n},\"call\":{call},\"parent\":{parent},\"proto\":{},\"numeric\":{}}}", if *proto == NO_NODE { "null".into() } else { proto.to_string() }, *k != u32::MAX && crate::solve::numeric_key(&m.atoms[*k as usize])));
        }
        let mut opened: Vec<_> = c.openers.iter().collect();
        opened.sort_by_key(|(_, o)| o.seq);
        for (&(t, k), o) in opened {
            let key = if k == u32::MAX {
                "null".into()
            } else {
                quote(&m.atoms[k as usize])
            };
            let (desc, sfn) = m
                .stores
                .get(o.site as usize)
                .map_or((String::new(), u32::MAX), |s| (s.desc.clone(), s.func));
            let fname = |f: u32| {
                m.funcs
                    .get(f as usize)
                    .map_or(String::new(), |f| f.name.clone())
            };
            let (root, rwhy) = match o.recv {
                NO_NODE => (NO_NODE, String::new()),
                r => m.diagnostic_root(r),
            };
            if o.recv != NO_NODE {
                nodes.insert(o.recv);
            }
            out.push(format!("{{\"record\":\"birth-opener\",\"seq\":{},\"holder\":{t},\"holderName\":{},\"key\":{key},\"what\":{},\"site\":{},\"siteDesc\":{},\"siteFunction\":{},\"recv\":{},\"recvRoot\":{},\"recvWhy\":{},\"cause\":{},\"call\":{},\"parent\":{},\"function\":{}}}",
                o.seq, quote(&m.tok_name(t)), quote(&o.what), opt((o.site != u32::MAX).then_some(o.site)), quote(&desc), quote(&fname(sfn)),
                opt((o.recv != NO_NODE).then_some(o.recv)), opt((root != NO_NODE).then_some(root)), quote(&rwhy),
                opt((o.cause != NO_NODE).then_some(o.cause)), opt((o.call != u32::MAX).then_some(o.call)), o.parent, quote(&fname(o.func))));
        }
        for (t, k, call, id) in &c.reads {
            let origin = if *call {
                c.read_origins.get(id).map_or(String::from("null"), |o| {
                    format!("{o},\"originName\":{}", quote(&m.tok_name(*o)))
                })
            } else {
                String::from("null")
            };
            out.push(format!("{{\"record\":\"birth-read\",\"token\":{t},\"key\":{},\"isCall\":{call},\"id\":{id},\"origin\":{origin},\"opWrites\":{},\"numeric\":{},\"isGlobal\":{}}}",quote(&m.atoms[*k as usize]),crate::builtins::census_native_op_writes(m,*t),crate::solve::numeric_key(&m.atoms[*k as usize]),crate::builtins::global_object(m,*t)));
        }
    }
    let roots: Vec<_> = nodes.iter().map(|&n| m.diagnostic_root(n).0).collect();
    nodes.extend(roots);
    for n in nodes {
        let v = &m.nodes[n as usize];
        let toks = v.pts.to_sorted();
        let top = toks.contains(&TOP);
        let marker_top = toks.iter().any(|&t| m.bare_marker(t));
        let mut mask = v.prim as u32;
        for &t in &toks {
            if m.is_marker(t) {
                continue;
            }
            mask |= match m.toks[t as usize] {
                TokKind::Top => 0,
                TokKind::Func(..)
                | TokKind::Bound(_)
                | TokKind::ClassObj(_)
                | TokKind::BuiltinFn(_) => 256,
                TokKind::Builtin(ns)
                    if !matches!(
                        ns,
                        BuiltinNs::Json
                            | BuiltinNs::Math
                            | BuiltinNs::Console
                            | BuiltinNs::Stdout
                            | BuiltinNs::Stderr
                            | BuiltinNs::Stdin
                            | BuiltinNs::ReadlineStdinHandle
                            | BuiltinNs::GlobalThis
                            | BuiltinNs::Process
                            | BuiltinNs::Other
                    ) =>
                {
                    256
                }
                _ => 128,
            };
        }
        let (root, origin) = m.diagnostic_root(n);
        out.push(format!("{{\"record\":\"node\",\"id\":{n},\"primitiveMask\":{},\"kindMask\":{mask},\"top\":{top},\"markerTop\":{marker_top},\"tokens\":{},\"label\":{},\"parameter\":{},\"observation\":{},\"topRoot\":{},\"topBy\":{},\"topOrigin\":{}}}",
            v.prim,nums(toks),quote(m.labels.get(n as usize).copied().unwrap_or("")),v.param(),v.obs,opt(top.then_some(root)),opt(top.then(|| m.diagnostic.as_ref().and_then(|d| d.top_by.get(&root).copied())).flatten()),quote(&if top&&m.explain{m.top_origin(n)}else{origin})));
    }
    out
}

/// The reason an unknown value contract is unknown and the unit that
/// published it, as JSON (`null` when it is known or has no recorded reason).
pub(crate) fn why_json(c: &crate::units::ValueContract) -> String {
    match &c.why.0 {
        Some((r, u)) if c.unknown => format!(
            "{{\"reason\":{},\"unit\":{}}}",
            quote(r),
            u.as_deref().map_or("null".into(), quote)
        ),
        _ => "null".into(),
    }
}

fn birth_gate(m: &Model, gate: Option<(Tok, Atom)>) -> String {
    gate.map_or("null".into(), |(t, a)| {
        format!("{{\"token\":{t},\"key\":{}}}", quote(&m.atoms[a as usize]))
    })
}
