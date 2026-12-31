use super::*;
use crate::derive::site::judge::JudgedRead;

pub(in crate::derive) fn site_facts(g: &mut Gen, tfs: &[TemplateFacts]) -> Vec<SiteFacts> {
    // ONCHANGE3 rule A: the born-with keys, before any site reads them.
    let born = crate::born_with::derive(g, tfs);
    g.m.born_with = born;
    let m = &g.m;
    let by_id: crate::pts::FxHashMap<TmplId, &TemplateFacts> =
        tfs.iter().map(|t| (t.id, t)).collect();
    let mut out = Vec::new();
    // The receivers an entry guard `class_id(x) == C` admits: every token
    // of C (GUARDSOUND1). A delete or defineProperty on one instance keeps
    // its class id (no `[[Delete]]` path rewrites it) while it moves or
    // drops the slot, so the guarded judgment takes each instance's own
    // marks (hard, own keys, escape), not the template-wide mark
    // Obj(C, NO_CTX) alone, which carries none of them.
    let mut class_tok: FxHashMap<TmplId, Vec<Tok>> = FxHashMap::default();
    for (i, t) in m.toks.iter().enumerate() {
        if let TokKind::Obj(tm, _) = t {
            class_tok.entry(*tm).or_default().push(i as Tok);
        }
    }
    // One fact per read site: records of the same site (a body walked
    // twice) unite their receivers.
    let mut first: FxHashMap<(u32, u32, u32, bool, bool, Access), usize> = FxHashMap::default();
    let mut groups: Vec<(usize, Vec<u32>, Vec<FnIdx>)> = Vec::new();
    // The functions only the runtime has (a promise's resolvers, a promise
    // capability's executor). Every other function token has a body.
    let runtime: FxHashSet<FnIdx> = m
        .resolvers
        .values()
        .chain(m.executors.values())
        .map(|&t| m.tok_fn(t))
        .collect();
    let all: Vec<&crate::r#gen::ReadSite> =
        g.read_sites.iter().chain(g.store_sites.iter()).collect();
    for (i, s) in all.iter().enumerate() {
        let k = (
            s.module,
            s.byte_offset,
            s.key,
            s.is_call,
            s.value_call,
            s.access,
        );
        match first.get(&k) {
            Some(&gi) => {
                groups[gi].1.push(s.recv);
                groups[gi].2.push(s.func);
            }
            None => {
                first.insert(k, groups.len());
                groups.push((i, vec![s.recv], vec![s.func]));
            }
        }
    }
    // A site in a body the solve runs more than once (a summary instance,
    // a for-in body's run per key) is one operation: its receiver holds
    // what the node of EVERY run holds, the shared body's and each
    // instance's copy (`Inst::fresh`). A run's copy may hold what the shared
    // body never observes (a for-in run's key, FVA 4.3b).
    let copies = &g.copies;
    // The verdict of one site over the receiver nodes `recvs`.
    let verdict_of = |s: &crate::r#gen::ReadSite,
                      recvs: &[u32],
                      set: &element::ReceiverSet,
                      dropped: bool| {
        let toks = &set.toks;
        let prim = set.prims;
        let top_recv = set.top_recv;
        let key = &m.atoms[s.key as usize];
        let (mut receivers, mut top, mut verdict, mut fixed_shape, mut targets) = judge(
            m,
            &by_id,
            &runtime,
            JudgedRead {
                s,
                key,
                toks,
                prim,
                top_recv,
            },
        );
        // Dead needs every value of the sources: a node that left one out
        // (`dropped`) is not empty in the program.
        if verdict == Verdict::Dead && dropped {
            verdict = Verdict::No("dead site (no receiver flows)".into());
        }
        // Throws, a claim naming the TypeError arm of a nullish receiver
        // (`nullish_arms`) and a member claim on a receiver set of
        // primitives only need every value of
        // the sources too: a source that left a value out (`dropped`) holds
        // a set that is not the whole truth.
        let nullish = prim & (crate::model::prim::NULL | crate::model::prim::UNDEF) != 0;
        let only_prims = prim != 0 && toks.is_empty();
        if (verdict == Verdict::Throws
            || ((nullish || only_prims)
                && matches!(
                    verdict,
                    Verdict::NativeMember | Verdict::OwnLength | Verdict::OwnDataOrAbsent
                ))
            || (prim != 0
                && matches!(
                    verdict,
                    Verdict::T0Mono | Verdict::T0Set | Verdict::KnownObjectStore | Verdict::PerKind
                )))
            && dropped
        {
            verdict = Verdict::No("primitive receiver (a source left a value out)".into());
        }
        // Design §11.4: a site whose receiver is the `this` of a method of
        // class C runs, in the typed body behind the entry guard
        // `class_id(this) == C`, on C's instances only: E0 when it is T0
        // over C's layout (the generic body keeps the full site). A
        // parameter typed with a class type is guarded the same way.
        // OWNABS1: a HARD receiver of an OwnDataOrAbsent verdict is one only
        // value-free marks made HARD (`judge` on a layout unstable through
        // HARD marks); the site was refused before that claim, so the guard
        // still judges it: E0 when C's instances are T0 over C's layout.
        let own_hard =
            verdict == Verdict::OwnDataOrAbsent && toks.iter().any(|t| m.hard.contains_key(t));
        if matches!(verdict, Verdict::No(_)) || own_hard {
            let guarded = recvs
                .iter()
                .map(|r| {
                    // DEADARM: a read inside an `if` arm is the arm's gated
                    // copy of the binding (`Gen::region_read`,
                    // `Model::name_of`); the entry guard is the binding's.
                    let r = match m.name_of.get(r) {
                        Some(b) if m.labels[*r as usize] == "live-read" => b,
                        _ => r,
                    };
                    match g.param_guard.get(r) {
                        Some(crate::r#gen::ParamGuard::Class(tm)) => Some(*tm),
                        _ => m.this_class.get(r).copied(),
                    }
                })
                .collect::<Option<Vec<_>>>();
            if let Some(tm) = guarded
                .filter(|g| g.windows(2).all(|w| w[0] == w[1]))
                .and_then(|g| g.first().copied())
                && let Some(its) = class_tok.get(&tm)
            {
                let (r2, _, v2, f2, t2) = judge(
                    m,
                    &by_id,
                    &runtime,
                    JudgedRead {
                        s,
                        key,
                        toks: its,
                        prim: 0,
                        top_recv,
                    },
                );
                if matches!(v2, Verdict::T0Mono | Verdict::T0Set) {
                    if m.stop_top.is_some() {
                        // TOPSTOP2: what the unguarded set held (the
                        // site's `top=1` says only "E0 by the guard").
                        let held: Vec<String> =
                            toks.iter().take(6).map(|&t| m.tok_words(t)).collect();
                        eprintln!(
                            "TOPSTOP e0-guard: {} .{} unguarded top={} {:?}; unguarded receivers [{}] prims {prim:#x}",
                            m.pos_text((s.module, s.byte_offset)),
                            key,
                            top,
                            verdict,
                            held.join("; ")
                        );
                    }
                    (receivers, top, verdict, fixed_shape, targets) =
                        (r2, true, Verdict::E0, f2, t2);
                }
            }
        }
        (
            receivers,
            top,
            verdict,
            fixed_shape,
            targets,
            set.values(m),
            prim,
        )
    };
    let mut ledger_refused: Vec<crate::hold_ledger::Refused> = Vec::new();
    let mut ledger_totals = [[0usize; 3]; 2];
    // `unknown_seeds` list mode: refused sites by the earliest seed among
    // their causes (the ledger's refused set).
    let seeds_on = m.seeds_on();
    let mut seed_reach: Vec<u64> = vec![0; m.seed_cands()];
    let (mut seed_refused, mut seed_untraced) = (0u64, 0u64);
    // Refused sites with no unknown behind them: verdict text -> (count, example).
    let mut seed_plain: Vec<(String, u64, String)> = Vec::new();
    let receivers_of = |recvs: &[u32]| {
        let all = element::with_copies(copies, recvs);
        let dropped = all.iter().any(|&r| m.nodes[r as usize].dropped());
        (receiver_set(m, &all), dropped)
    };
    for (i, recvs, funcs) in &groups {
        if m.derive_over() {
            break;
        }
        let s = all[*i];
        let (set, dropped) = receivers_of(recvs);
        m.charge_derive(recvs.len() + set.toks.len());
        let key = m.atoms[s.key as usize].clone();
        let (receivers, top, verdict, fixed_shape, targets, receiver_values, receiver_prims) =
            verdict_of(s, recvs, &set, dropped);
        if seeds_on
            && (matches!(verdict, Verdict::No(_))
                || (s.access.is_store() && matches!(verdict, Verdict::AddsKey)))
        {
            seed_refused += 1;
            match m.seed_of_site(&set.toks, set.top_recv) {
                Some(c) => seed_reach[c as usize] += 1,
                None => {
                    seed_untraced += 1;
                    let text = match &verdict {
                        Verdict::No(r) => r.as_str(),
                        _ => "store adds a key",
                    };
                    match seed_plain.iter_mut().find(|e| e.0 == text) {
                        Some(e) => e.1 += 1,
                        None => {
                            let path = g.modules.get(s.module as usize).map_or("", |(p, _)| *p);
                            let path = path.rsplit("node_modules/").next().unwrap_or(path);
                            let ex = format!("{path}@{} {key}", s.byte_offset);
                            seed_plain.push((text.to_owned(), 1, ex));
                        }
                    }
                }
            }
        }
        if m.ledger.is_some() {
            let store = s.access.is_store();
            let path = g.modules.get(s.module as usize).map_or("", |(p, _)| *p);
            let part = crate::hold_ledger::part(path);
            ledger_totals[store as usize][part] += 1;
            if matches!(verdict, Verdict::No(_)) || (store && matches!(verdict, Verdict::AddsKey)) {
                let crate::hold_ledger::Blame {
                    roots,
                    full,
                    causes,
                } = crate::hold_ledger::blame(m, &set.toks, set.top_recv);
                // A site no hold explains is named by its own first refusal
                // (its verdict), so the ledger says why it stays.
                let why = roots.is_empty().then(|| {
                    let names: Vec<String> =
                        set.toks.iter().take(6).map(|&t| m.tok_name(t)).collect();
                    let origin = if set.toks.contains(&crate::model::TOP) {
                        m.top_origin(set.top_recv)
                    } else {
                        String::new()
                    };
                    crate::hold_ledger::Unattributed {
                        why: match &verdict {
                            Verdict::No(r) => r.clone(),
                            _ => "store adds a key".to_owned(),
                        },
                        detail: format!(
                            "{path}\t{}\t{key}\t{}\t{}\t{origin}",
                            s.byte_offset,
                            if store { "store" } else { "read" },
                            names.join(" "),
                        ),
                    }
                });
                ledger_refused.push(crate::hold_ledger::Refused {
                    site: format!("{path}\t{}\t{key}\t{}", s.byte_offset, store as u8),
                    roots,
                    full,
                    causes,
                    part,
                    store,
                    why,
                });
            }
        }
        let intrinsic_callee = if s.is_call && !matches!(s.access, Access::Set { .. }) {
            namespace_callee(m, s, &set.toks, set.prims, dropped)
        } else {
            None
        };
        let pure_read = !s.is_call && s.access == Access::Read && {
            pure_read(m, s.key, &set.toks, set.prims, dropped)
        };
        let known_read = (!s.is_call && !s.value_call && s.access == Access::Read)
            .then(|| known_read(m, &by_id, &key, s.key, &set.toks, set.prims, dropped))
            .flatten();
        // MAPMIXED: the Map arm of a call over Maps and ordinary objects.
        let map_arm = s.is_call && !s.value_call && s.access == Access::Read && {
            !dropped
                && super::map_arm::map_arm(m, &by_id, &runtime, s, &key, &set.toks, set.top_recv)
        };
        // Observational only (the facts dump): the verdict of each function
        // copy holding the site (an inlined body is a copy of its own), so a
        // dump compares a copy with the same copy of another run. Never read
        // by a proof or a digest.
        let diagnostic_copies = g.diagnostic.as_ref().map(|_| {
            let mut fs: Vec<FnIdx> = funcs.clone();
            fs.sort_unstable();
            fs.dedup();
            fs.into_iter()
                .map(|f| {
                    let rs: Vec<u32> = recvs
                        .iter()
                        .zip(funcs)
                        .filter(|&(_, &x)| x == f)
                        .map(|(&r, _)| r)
                        .collect();
                    let fi = &m.funcs[f as usize];
                    let path = g.modules.get(fi.module as usize).map_or("", |(p, _)| *p);
                    (format!("{path}:{}:{}", fi.func_id, fi.name), {
                        let (set, dropped) = receivers_of(&rs);
                        verdict_of(s, &rs, &set, dropped).2
                    })
                })
                .collect::<Vec<_>>()
        });
        // ONCHANGE2: a call proven to run one body (T0Mono, or T0Set over
        // several receivers whose callee set is that one body) names the
        // class whose method that body is, so codegen calls it directly.
        let holder_class = match (&verdict, targets.len()) {
            (Verdict::AccessorGet | Verdict::AccessorSet, 1)
            | (Verdict::T0Mono | Verdict::T0Set, 1)
                if s.is_call == matches!(verdict, Verdict::T0Mono | Verdict::T0Set) =>
            {
                targets.keys().next().and_then(|&f| {
                    let tm = *m.this_class.get(&m.funcs[f as usize].this)?;
                    match &m.tmpls[tm as usize].kind {
                        crate::model::TmplKind::Class { class_id, .. } => Some(*class_id),
                        _ => None,
                    }
                })
            }
            _ => None,
        };
        let mut target_fns: Vec<(u32, u32)> = targets
            .keys()
            .map(|&f| (m.funcs[f as usize].module, m.funcs[f as usize].func_id))
            .collect();
        target_fns.sort_unstable();
        target_fns.dedup();
        // ONCHG2: the callee set as bodies called through the function object
        // (13.3.6.2 EvaluateCall: the value the member read gives is the
        // callee; 10.2.1 [[Call]] of an ECMAScript function object runs its
        // body with that object's environment): all or nothing.
        let target_bodies = if matches!(verdict, Verdict::T0Mono | Verdict::T0Set) && s.is_call {
            crate::bindings::bodies_of_fns(m, targets.keys().copied())
        } else {
            Vec::new()
        };
        // Every value of the receiver's sources is one of the objects judged, or
        // the `undefined` / `null` the site tests for.
        let proto_body =
            (target_bodies.len() == 1 && nullish_only(receiver_prims) && !top && !dropped)
                .then(|| super::proto_call::proto_body(m, &by_id, &key, s.key, &set.toks))
                .flatten();
        // R-ABSENT-ARM: a call decided per kind has targets only beside the
        // classes that lack the key, and nothing but class instances, `null`
        // and `undefined` at the receiver.
        let (closed_methods, class_targets, class_absent) = match verdict {
            Verdict::T0Mono | Verdict::T0Set if s.is_call => {
                closed_methods(g, &by_id, &set.toks, &key, s.key)
            }
            Verdict::PerKind if s.is_call && !top && nullish_only(receiver_prims) => {
                match closed_methods(g, &by_id, &set.toks, &key, s.key) {
                    (_, targets, absent) if !absent.is_empty() => (false, targets, absent),
                    _ => (false, Vec::new(), Vec::new()),
                }
            }
            _ => (false, Vec::new(), Vec::new()),
        };
        let mut t: Vec<String> = targets.into_values().collect();
        t.sort();
        t.dedup();
        let mut bodies: Vec<(u32, String)> = funcs
            .iter()
            .map(|&f| {
                let (_, id, name) = m.act_key(f);
                (id, name)
            })
            .collect();
        bodies.sort_unstable();
        bodies.dedup();
        out.push(SiteFacts {
            method_call: None,
            builtin_dispatch: false,
            bodies,
            diagnostic_copies: diagnostic_copies.unwrap_or_default(),
            diagnostic_unit: g.diagnostic.as_ref().map(|_| "<whole>".to_owned()),
            module: s.module,
            byte_offset: s.byte_offset,
            key,
            is_call: s.is_call,
            access: s.access,
            receivers,
            receiver_values,
            receiver_prims,
            top,
            verdict,
            intrinsic_callee,
            pure_read,
            known_read,
            map_arm,
            fixed_shape,
            targets: t,
            target_fns,
            target_bodies,
            proto_body,
            closed_methods,
            class_targets,
            class_absent,
            holder_class,
        });
    }
    if m.ledger.is_some() {
        crate::hold_ledger::write(m, &ledger_refused, ledger_totals);
    }
    if seeds_on {
        m.seeds_report(&seed_reach, seed_refused, seed_untraced, seed_plain);
    }
    out
}

/// No primitive but `null` / `undefined` among the kinds `prims`.
fn nullish_only(prims: u16) -> bool {
    prims & !(crate::model::prim::NULL | crate::model::prim::UNDEF) == 0
}

/// The verdict of one site over receiver tokens `toks` (and primitive kinds
/// `prim`): receivers, ⊤, verdict, fixed shape, the bodies a call runs.
///
/// A call is proven when its lookup is the read rule's (every receiver
/// names the key by one definite data field of its layout, or resolves it
/// on its stable chain) and every value the lookups give, the callee set,
/// is a compiled body. Several bodies are fine: each runs in its own form.
/// A call through a value has the callee node's values as its set.
/// The receivers of an `OwnLength` read: every token an Array exotic
/// (exact_array), every primitive a String, and at least one receiver. A receiver
/// set consisting only of primitives that
/// holds `undefined` and/or `null` beside the primitives `rest`: the
/// operation's own dispatch on the value's kind throws the TypeError for a
/// nullish value (ECMA-262 13.3.2.1, 7.1.18 ToObject) and runs `rest`'s
/// family member for the others. `Some((rest, arms))`: the primitive bits
/// left and the receivers naming the TypeError arms; `None` when no
/// nullish value flows or an object token sits beside it. The sibling arm
/// beside DataView / typed-array objects (R-NULLISH-FAMILY) is checked in
/// `native_member` and `indexed_length`, once the family is known.
pub(in crate::derive) fn nullish_arms(toks: &[Tok], prim: u16) -> Option<(u16, Vec<String>)> {
    use crate::model::prim::{NULL, UNDEF};
    let nn = prim & (NULL | UNDEF);
    if nn == 0 || !toks.is_empty() {
        return None;
    }
    Some((prim & !nn, typeerror_arms(nn)))
}

/// The receivers naming the TypeError arm of each nullish bit in `nn`.
pub(in crate::derive) fn typeerror_arms(nn: u16) -> Vec<String> {
    use crate::model::prim::{NULL, UNDEF};
    let mut arms = Vec::new();
    if nn & UNDEF != 0 {
        arms.push("primitive:undefined (TypeError)".to_string());
    }
    if nn & NULL != 0 {
        arms.push("primitive:null (TypeError)".to_string());
    }
    arms
}
